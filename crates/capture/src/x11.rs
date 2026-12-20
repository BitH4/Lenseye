use super::{Area, CaptureError, Frame, Target};
use image::RgbImage;
use memmap2::Mmap;
use std::{fs::File, time::Instant};
use x11rb::{
    connection::Connection,
    protocol::{
        randr::ConnectionExt as _,
        shm::ConnectionExt as _,
        xproto::{ConnectionExt as _, ImageFormat, ImageOrder, VisualClass},
    },
    rust_connection::RustConnection,
};

pub struct Screen {
    conn: RustConnection,
    screen: usize,
    pub desktop: Area,
    pub monitors: Vec<Area>,
    pub randr: bool,
    pub shm: bool,
}

impl Screen {
    /// Consulta la geometría al iniciar cada captura para no reutilizar monitores desconectados.
    pub fn connect() -> Result<Self, CaptureError> {
        let (conn, screen) = x11rb::connect(None)?;
        let root = &conn.setup().roots[screen];
        let desktop = Area {
            x: 0,
            y: 0,
            width: root.width_in_pixels,
            height: root.height_in_pixels,
        };
        let randr = conn
            .randr_query_version(1, 5)
            .ok()
            .and_then(|c| c.reply().ok());
        let shm = conn
            .shm_query_version()
            .ok()
            .and_then(|c| c.reply().ok())
            .is_some_and(|r| (r.major_version, r.minor_version) >= (1, 2));
        let mut monitors = vec![];
        if randr
            .as_ref()
            .is_some_and(|v| (v.major_version, v.minor_version) >= (1, 5))
        {
            monitors = conn
                .randr_get_monitors(root.root, true)?
                .reply()?
                .monitors
                .into_iter()
                .map(|m| Area {
                    x: m.x,
                    y: m.y,
                    width: m.width,
                    height: m.height,
                })
                .collect();
        } else if randr.is_some()
            && let Ok(resources) = conn.randr_get_screen_resources_current(root.root)?.reply()
        {
            for crtc in resources.crtcs {
                let m = conn
                    .randr_get_crtc_info(crtc, resources.config_timestamp)?
                    .reply()?;
                if m.width > 0 && m.height > 0 {
                    monitors.push(Area {
                        x: m.x,
                        y: m.y,
                        width: m.width,
                        height: m.height,
                    });
                }
            }
        }
        if monitors.is_empty() {
            monitors.push(desktop)
        }
        Ok(Self {
            conn,
            screen,
            desktop,
            monitors,
            randr: randr.is_some(),
            shm,
        })
    }

    pub fn capture(&self, target: Target, prefer_shm: bool) -> Result<Frame, CaptureError> {
        let start = Instant::now();
        let setup = self.conn.setup();
        let root = &setup.roots[self.screen];
        let monitor = match target {
            Target::Cursor => {
                let p = self.conn.query_pointer(root.root)?.reply()?;
                self.monitors
                    .iter()
                    .position(|m| {
                        (0..m.width as i32).contains(&(p.root_x as i32 - m.x as i32))
                            && (0..m.height as i32).contains(&(p.root_y as i32 - m.y as i32))
                    })
                    .or(Some(0))
            }
            Target::Monitor(i) => Some(i),
            _ => None,
        };
        let area = match (target, monitor) {
            (_, Some(i)) => *self.monitors.get(i).ok_or(CaptureError::Geometry)?,
            (Target::Region(r), _) => r,
            _ => self.desktop,
        };
        let Area {
            x,
            y,
            width,
            height,
        } = area;
        if x < 0
            || y < 0
            || width == 0
            || height == 0
            || x as u32 + width as u32 > self.desktop.width.into()
            || y as u32 + height as u32 > self.desktop.height.into()
            || u32::from(width) * u32::from(height) > 64_000_000
        {
            return Err(CaptureError::Geometry);
        }
        let fmt = setup
            .pixmap_formats
            .iter()
            .find(|f| f.depth == root.root_depth)
            .ok_or(CaptureError::Format)?;
        let visual = root
            .allowed_depths
            .iter()
            .flat_map(|d| &d.visuals)
            .find(|v| v.visual_id == root.root_visual && v.class == VisualClass::TRUE_COLOR)
            .ok_or(CaptureError::Format)?;
        let pad = fmt.scanline_pad as usize;
        if pad == 0 {
            return Err(CaptureError::Format);
        }
        let layout = Layout {
            stride: (width as usize * fmt.bits_per_pixel as usize).div_ceil(pad) * pad / 8,
            bpp: fmt.bits_per_pixel as usize / 8,
            little: setup.image_byte_order == ImageOrder::LSB_FIRST,
            masks: [visual.red_mask, visual.green_mask, visual.blue_mask],
        };
        let shared = if prefer_shm && self.shm {
            self.shared(area, layout.stride * height as usize)
        } else {
            None
        };
        let via_shm = shared.is_some();
        let fallback;
        let buffer = match shared.as_deref() {
            Some(data) => data,
            None => {
                fallback = self
                    .conn
                    .get_image(
                        ImageFormat::Z_PIXMAP,
                        root.root,
                        x,
                        y,
                        width,
                        height,
                        u32::MAX,
                    )?
                    .reply()?
                    .data;
                &fallback
            }
        };
        tracing::info!(us = start.elapsed().as_micros(), via_shm, "captura X11");
        let start = Instant::now();
        let pixels = layout.convert(width, height, buffer)?;
        tracing::info!(us = start.elapsed().as_micros(), "conversión RGB");
        Ok(Frame {
            pixels,
            monitor: monitor.map(|_| area),
        })
    }

    fn shared(&self, r: Area, len: usize) -> Option<Mmap> {
        let conn = &self.conn;
        let id = conn.generate_id().ok()?;
        let fd = conn
            .shm_create_segment(id, len.try_into().ok()?, false)
            .ok()?
            .reply()
            .ok()?
            .shm_fd;
        // El servidor entrega un descriptor anónimo. Desvincula el segmento
        // incluso si GetImage falla; al cerrar la conexión X11 se libera el recurso.
        let root = conn.setup().roots[self.screen].root;
        let reply = conn
            .shm_get_image(
                root,
                r.x,
                r.y,
                r.width,
                r.height,
                u32::MAX,
                ImageFormat::Z_PIXMAP.into(),
                id,
                0,
            )
            .ok()
            .and_then(|cookie| cookie.reply().ok());
        conn.shm_detach(id).ok()?.check().ok()?;
        if reply?.size as usize != len {
            return None;
        }
        let file = File::from(fd);
        if file.metadata().ok()?.len() != len as u64 {
            return None;
        }
        // El servidor ya confirmó Detach. Solo conservamos este descriptor
        // del segmento anónimo, que no se redimensiona ni vuelve a escribir.
        unsafe { Mmap::map(&file).ok() }
    }
}

struct Layout {
    stride: usize,
    bpp: usize,
    little: bool,
    masks: [u32; 3],
}

impl Layout {
    fn convert(&self, width: u16, height: u16, data: &[u8]) -> Result<RgbImage, CaptureError> {
        if !(2..=4).contains(&self.bpp)
            || self.stride < width as usize * self.bpp
            || data.len() < self.stride * height as usize
            || self.masks.contains(&0)
        {
            return Err(CaptureError::Format);
        }
        let size = width as usize * height as usize * 3;
        let mut rgb = Vec::with_capacity(size);
        let bgr = self.little && self.bpp >= 3 && self.masks == [0xff0000, 0xff00, 0xff];
        if bgr && self.bpp == 4 && self.stride == width as usize * 4 {
            // Paso contiguo BGRX→RGB sin comprobar el formato en cada píxel.
            rgb.resize(size, 0);
            for (dst, src) in rgb.chunks_exact_mut(3).zip(data.chunks_exact(4)) {
                dst.copy_from_slice(&[src[2], src[1], src[0]]);
            }
            return RgbImage::from_raw(width.into(), height.into(), rgb)
                .ok_or(CaptureError::Format);
        }
        for row in data.chunks_exact(self.stride).take(height.into()) {
            for px in row.chunks_exact(self.bpp).take(width.into()) {
                if bgr {
                    rgb.extend_from_slice(&[px[2], px[1], px[0]]);
                    continue;
                }
                let mut value = 0;
                for (i, b) in px.iter().enumerate() {
                    let shift = if self.little { i } else { self.bpp - i - 1 };
                    value |= u32::from(*b) << (shift * 8);
                }
                for mask in self.masks {
                    rgb.push((u64::from(value & mask) * 255 / u64::from(mask)) as u8);
                }
            }
        }
        RgbImage::from_raw(width.into(), height.into(), rgb).ok_or(CaptureError::Format)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rgb565_padding_and_byte_order() {
        let layout = Layout {
            stride: 4,
            bpp: 2,
            little: false,
            masks: [0xf800, 0x07e0, 0x1f],
        };
        let frame = layout
            .convert(1, 2, &[0xf8, 0, 0, 0, 0x07, 0xe0, 0, 0])
            .unwrap();
        assert_eq!(frame.as_raw(), &[255, 0, 0, 0, 255, 0]);
        assert!(layout.convert(1, 2, &[0; 7]).is_err());
    }

    #[test]
    #[ignore = "Requiere una pantalla Xvfb estática"]
    fn xvfb() {
        let screen = Screen::connect().unwrap();
        assert!(screen.randr && screen.shm);
        let get = screen.capture(Target::Cursor, false).unwrap();
        let shm = screen.capture(Target::Monitor(0), true).unwrap();
        assert_eq!(get.pixels, shm.pixels);
        assert!(
            screen
                .shared(
                    screen.desktop,
                    screen.desktop.width as usize * screen.desktop.height as usize * 4
                )
                .is_some()
        );
        let region = Area {
            x: 15,
            y: 20,
            width: 127,
            height: 81,
        };
        assert_eq!(
            screen
                .capture(Target::Region(region), false)
                .unwrap()
                .pixels
                .dimensions(),
            (127, 81)
        );
        for shared in [false, true] {
            let start = Instant::now();
            for _ in 0..10 {
                screen.capture(Target::Desktop, shared).unwrap();
            }
            eprintln!("SHM {shared}: {:?}/captura", start.elapsed() / 10);
        }
    }
}
