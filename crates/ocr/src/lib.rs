//! Reconocimiento local. Cada hilo conserva su propia instancia de Tesseract.

mod glyphs;
mod native;
mod punctuation;
mod screen;
use image::{GrayImage, RgbImage, imageops};
use lenseye_core::{Document, Rect, Transform};
pub use native::{Tesseract, version};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::atomic::AtomicBool, time::Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    Fast,
    #[default]
    Balanced,
    Accurate,
    Code,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Preprocessing {
    #[default]
    Auto,
    Grayscale,
    Invert,
    Adaptive,
    Denoise,
}

#[derive(thiserror::Error, Debug)]
pub enum OcrError {
    #[error(
        "Modelo OCR no disponible: {0}. Comprueba TESSDATA_PREFIX o instala tesseract-ocr-<idioma>"
    )]
    Model(String),
    #[error("Tesseract no pudo reconocer la imagen")]
    Failed,
    #[error("Dimensiones de imagen o región no válidas")]
    Dimensions,
    #[error("Reconocimiento cancelado")]
    Cancelled,
}

pub fn data_dir() -> Option<PathBuf> {
    std::env::var_os("TESSDATA_PREFIX")
        .map(PathBuf::from)
        .or_else(|| {
            [
                "/usr/share/tesseract-ocr/5/tessdata",
                "/usr/share/tessdata",
                "/usr/share/tesseract/tessdata",
                "/usr/local/share/tessdata",
            ]
            .into_iter()
            .map(PathBuf::from)
            .find(|p| p.is_dir())
        })
}

pub fn languages() -> Vec<String> {
    let mut models = Vec::new();
    if let Some(dir) = data_dir()
        && let Ok(entries) = dir.read_dir()
    {
        for entry in entries.flatten() {
            if let Some(name) = entry
                .file_name()
                .to_str()
                .and_then(|s| s.strip_suffix(".traineddata"))
                && !matches!(name, "osd" | "equ")
            {
                models.push(name.into());
            }
        }
    }
    models.sort();
    models
}

pub trait OcrEngine {
    fn recognize(
        &mut self,
        frame: &RgbImage,
        region: Option<Rect>,
        profile: Profile,
        cancel: &AtomicBool,
    ) -> Result<Document, OcrError>;
}

fn prepare(
    frame: &RgbImage,
    region: Option<Rect>,
    profile: Profile,
    filter: Preprocessing,
) -> Result<(GrayImage, Transform), OcrError> {
    let start = Instant::now();
    let (width, height) = frame.dimensions();
    let r = region.unwrap_or(Rect {
        x: 0.,
        y: 0.,
        w: width as f64,
        h: height as f64,
    });
    let (x, y) = (r.x.floor() as u32, r.y.floor() as u32);
    let w = width.min((r.x + r.w).ceil() as u32).saturating_sub(x);
    let h = height.min((r.y + r.h).ceil() as u32).saturating_sub(y);
    let area = u64::from(w) * u64::from(h);
    if w < 2 || h < 2 || area > 64_000_000 {
        return Err(OcrError::Dimensions);
    }
    let crop = imageops::crop_imm(frame, x, y, w, h);
    let mut gray = imageops::grayscale(&*crop);
    if filter == Preprocessing::Invert {
        imageops::invert(&mut gray);
    } else if filter != Preprocessing::Grayscale
        && (profile != Profile::Fast || filter != Preprocessing::Auto)
    {
        let (mut min, mut max, mut sum) = (255, 0, 0u64);
        for &v in gray.as_raw() {
            min = min.min(v);
            max = max.max(v);
            sum += u64::from(v);
        }
        if sum < area * 118 {
            imageops::invert(&mut gray);
            (min, max) = (255 - max, 255 - min);
        }
        if (8..150).contains(&(max - min)) {
            for v in gray.as_mut() {
                *v = (u16::from(*v - min) * 255 / u16::from(max - min)) as u8;
            }
        }
    }
    // Limita el coste de sobremuestreo en escritorios de gran tamaño.
    let scale = match profile {
        Profile::Fast => 1,
        Profile::Accurate if area <= 1_500_000 => 3,
        Profile::Accurate | Profile::Code if area <= 5_000_000 => 2,
        Profile::Balanced if area <= 700_000 => 2,
        _ => 1,
    };
    if scale > 1 {
        gray = imageops::resize(
            &gray,
            w * scale,
            h * scale,
            imageops::FilterType::CatmullRom,
        );
    }
    // El suavizado es explícito: los trazos finos pueden perder contraste.
    if filter == Preprocessing::Denoise {
        gray = imageops::blur(&gray, 0.65);
    }
    tracing::info!(ms = start.elapsed().as_millis(), "preprocesamiento");
    Ok((
        gray,
        Transform {
            origin: (x as f64, y as f64),
            scale: 1. / scale as f64,
        },
    ))
}

#[test]
fn preserve_polarity_on_request() {
    let frame = RgbImage::from_pixel(32, 16, image::Rgb([10; 3]));
    for (filter, value) in [
        (Preprocessing::Invert, 245),
        (Preprocessing::Grayscale, 10),
        (Preprocessing::Auto, 245),
    ] {
        let (gray, map) = prepare(&frame, None, Profile::Balanced, filter).unwrap();
        assert_eq!(gray[(10, 10)].0[0], value);
        assert_eq!(map.scale, 0.5);
    }
}
