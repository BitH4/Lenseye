//! Una sesión ScreenCast por captura. Nunca se solicita una URI de Screenshot.
use crate::Frame;
use ashpd::desktop::{
    PersistMode,
    screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType},
};
use image::RgbImage;
use pipewire::{self as pw, properties::properties, spa};
use spa::{
    param::{
        ParamType,
        format::{FormatProperties as Field, MediaSubtype, MediaType},
        video::{VideoFormat, VideoInfoRaw},
    },
    pod::Pod,
};
use std::{
    cell::RefCell,
    os::fd::OwnedFd,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(thiserror::Error, Debug)]
pub enum PortalError {
    #[error("ScreenCast no disponible, cancelado o denegado: {0}")]
    Portal(#[from] ashpd::Error),
    #[error("No hay una fuente de vídeo autorizada")]
    NoSource,
    #[error("PipeWire: {0}")]
    PipeWire(#[from] pw::Error),
    #[error("No se recibió un frame RGB válido de PipeWire")]
    NoFrame,
}

pub fn available() -> bool {
    futures_lite::future::block_on(async {
        let Ok(portal) = Screencast::new().await else {
            return false;
        };
        portal
            .available_source_types()
            .await
            .is_ok_and(|types| types.intersects(SourceType::MONITOR | SourceType::WINDOW))
    })
}

/// Debe ejecutarse fuera de GTK: el compositor puede pedir confirmación.
pub fn capture() -> Result<Frame, PortalError> {
    futures_lite::future::block_on(async {
        let portal = Screencast::new().await?;
        let sources =
            portal.available_source_types().await? & (SourceType::MONITOR | SourceType::WINDOW);
        if sources.is_empty() {
            return Err(PortalError::NoSource);
        }
        let mut options = SelectSourcesOptions::default()
            .set_multiple(false)
            .set_sources(sources);
        if portal.version() >= 2
            && portal
                .available_cursor_modes()
                .await?
                .contains(CursorMode::HIDDEN)
        {
            options = options.set_cursor_mode(CursorMode::HIDDEN);
        }
        if portal.version() >= 4 {
            options = options.set_persist_mode(PersistMode::DoNot)
        }
        let session = portal.create_session(Default::default()).await?;
        let result = async {
            portal.select_sources(&session, options).await?.response()?;
            let response = portal
                .start(&session, None, Default::default())
                .await?
                .response()?;
            let source = response.streams().first().ok_or(PortalError::NoSource)?;
            let fd = portal
                .open_pipe_wire_remote(&session, Default::default())
                .await?;
            let pixels = receive(fd, source.pipe_wire_node_id())?;
            Ok(Frame {
                pixels,
                monitor: None,
            })
        }
        .await;
        if let Err(e) = session.close().await {
            tracing::warn!(%e,"No se pudo confirmar el cierre del portal")
        }
        result
    })
}

fn receive(fd: OwnedFd, node: u32) -> Result<RgbImage, PortalError> {
    let start = Instant::now();
    pw::init();
    let main = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&main, None)?;
    let core = context.connect_fd_rc(fd, None)?;
    let stream = pw::stream::StreamBox::new(
        &core,
        "TextLens",
        properties! {
            *pw::keys::MEDIA_TYPE=>"Video",
            *pw::keys::MEDIA_CATEGORY=>"Capture",
            *pw::keys::MEDIA_ROLE=>"Screen",
        },
    )?;
    let result = Rc::new(RefCell::new(None));
    let output = result.clone();
    let done = main.clone();
    let failed = main.clone();
    let _listener = stream
        .add_local_listener_with_user_data(VideoInfoRaw::default())
        .state_changed(move |_, _, _, state| {
            if let pw::stream::StreamState::Error(_) = state {
                failed.quit()
            }
        })
        .param_changed(|_, format, id, param| {
            if id == ParamType::Format.as_raw()
                && let Some(pod) = param
                && format.parse(pod).is_err()
            {
                *format = VideoInfoRaw::default();
            }
        })
        .process(move |stream, format| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            let Some(plane) = buffer.datas_mut().first_mut() else {
                return;
            };
            let chunk = plane.chunk();
            if !chunk.flags().is_empty() || chunk.size() == 0 {
                return;
            }
            let (offset, size, stride) = (
                chunk.offset() as usize,
                chunk.size() as usize,
                chunk.stride(),
            );
            let Some(bytes) = plane
                .data()
                .and_then(|data| data.get(offset..offset.saturating_add(size)))
            else {
                return;
            };
            let resolution = format.size();
            if let Some(image) = decode(
                bytes,
                resolution.width,
                resolution.height,
                stride,
                format.format(),
            ) {
                output.replace(Some(image));
                done.quit();
            }
        })
        .register()?;
    // Sin modificadores DMA-BUF: se negocia un único plano accesible por CPU.
    let object = spa::pod::object!(
        spa::utils::SpaTypes::ObjectParamFormat,
        ParamType::EnumFormat,
        spa::pod::property!(Field::MediaType, Id, MediaType::Video),
        spa::pod::property!(Field::MediaSubtype, Id, MediaSubtype::Raw),
        spa::pod::property!(
            Field::VideoFormat,
            Choice,
            Enum,
            Id,
            VideoFormat::BGRx,
            VideoFormat::BGRx,
            VideoFormat::BGRA,
            VideoFormat::RGBx,
            VideoFormat::RGBA,
            VideoFormat::RGB,
            VideoFormat::BGR
        ),
    );
    let bytes = spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &spa::pod::Value::Object(object),
    )
    .map_err(|_| PortalError::NoFrame)?
    .0
    .into_inner();
    let mut params = [Pod::from_bytes(&bytes).ok_or(PortalError::NoFrame)?];
    stream.connect(
        spa::utils::Direction::Input,
        Some(node),
        pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS,
        &mut params,
    )?;
    let timeout = main.clone();
    let timer = main.loop_().add_timer(move |_| timeout.quit());
    timer
        .update_timer(Some(Duration::from_secs(10)), None)
        .into_result()
        .map_err(|_| PortalError::NoFrame)?;
    main.run();
    tracing::info!(ms = start.elapsed().as_millis(), "captura PipeWire");
    result.take().ok_or(PortalError::NoFrame)
}

fn decode(
    data: &[u8],
    width: u32,
    height: u32,
    stride: i32,
    format: VideoFormat,
) -> Option<RgbImage> {
    let (bpp, bgr) = match format {
        VideoFormat::RGB => (3, false),
        VideoFormat::BGR => (3, true),
        VideoFormat::BGRx | VideoFormat::BGRA => (4, true),
        VideoFormat::RGBx | VideoFormat::RGBA => (4, false),
        _ => return None,
    };
    let pitch = stride.unsigned_abs() as usize;
    let row = (width as usize).checked_mul(bpp)?;
    let area = width.checked_mul(height)?;
    if area == 0
        || area > 64_000_000
        || pitch < row
        || pitch.checked_mul(height as usize - 1)?.checked_add(row)? > data.len()
    {
        return None;
    }
    let mut rgb = Vec::with_capacity(area as usize * 3);
    for y in 0..height {
        let offset = if stride < 0 { height - 1 - y } else { y } as usize * pitch;
        for px in data[offset..offset + row].chunks_exact(bpp) {
            if bgr {
                rgb.extend_from_slice(&[px[2], px[1], px[0]])
            } else {
                rgb.extend_from_slice(&px[..3])
            }
        }
    }
    RgbImage::from_raw(width, height, rgb)
}

#[test]
fn padded_bottom_up_frame() {
    let pixels = [3, 2, 1, 0, 0, 0, 6, 5, 4, 0];
    let image = decode(&pixels, 1, 2, -6, VideoFormat::BGRx).unwrap();
    assert_eq!(image.as_raw(), &[4, 5, 6, 1, 2, 3]);
    assert!(decode(&pixels, 1, 3, 6, VideoFormat::BGRA).is_none());
    assert!(decode(&pixels, 1, 1, 4, VideoFormat::I420).is_none());
}
