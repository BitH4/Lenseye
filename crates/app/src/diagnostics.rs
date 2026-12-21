use crate::{Config, Request};
use anyhow::Result;
use gtk::cairo::{Context, FontSlant, FontWeight, Format, ImageSurface};
use image::{Rgb, RgbImage};
use serde_json::json;
use std::{
    env, fs, os::unix::fs::FileTypeExt, path::PathBuf, sync::atomic::AtomicBool, time::Instant,
};
use textlens_capture::{wayland, x11::Screen};
use textlens_core::CopyFormat;
use textlens_ocr::{self as ocr, OcrEngine, Tesseract};

fn socket(name: &str) -> bool {
    let Some(dir) = env::var_os("XDG_RUNTIME_DIR") else {
        return false;
    };
    fs::metadata(PathBuf::from(dir).join(name)).is_ok_and(|m| m.file_type().is_socket())
}

pub fn doctor(as_json: bool) -> Result<()> {
    let distribution = fs::read_to_string("/etc/os-release").unwrap_or_default();
    let distro = distribution
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))
        .unwrap_or("Linux")
        .trim_matches('"');
    let x = Screen::connect().ok();
    let wl = socket(&env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into()));
    let screen_cast = wayland::available();
    let shortcuts =
        futures_lite::future::block_on(ashpd::desktop::global_shortcuts::GlobalShortcuts::new())
            .is_ok();
    let languages = ocr::languages();
    let mut issues = Vec::new();
    let mut backend = None;
    match Config::load() {
        Ok(config) => {
            match config.wayland() {
                Ok(true) => {
                    backend = Some("wayland");
                    if !screen_cast {
                        issues.push("Falta el portal ScreenCast".to_string())
                    }
                }
                Ok(false) => {
                    backend = Some("x11");
                    if x.is_none() {
                        issues.push("No se pudo conectar con X11".into())
                    }
                    if let Ok(textlens_capture::Target::Monitor(i)) = config.target()
                        && x.as_ref().is_some_and(|screen| i >= screen.monitors.len())
                    {
                        issues.push("Monitor no disponible".into())
                    }
                }
                Err(e) => issues.push(e.to_string()),
            }
            for name in &config.ocr.languages {
                if !languages.contains(name) {
                    issues.push(format!("Falta el modelo {name}"))
                }
            }
        }
        Err(e) => issues.push(e.to_string()),
    }
    let report = json!({
        "distribution":distro, "session":env::var("XDG_SESSION_TYPE").ok(), "desktop":env::var("XDG_CURRENT_DESKTOP").ok(),
        "x11":x.is_some(), "randr":x.as_ref().is_some_and(|s|s.randr), "mit_shm_1_2":x.as_ref().is_some_and(|s|s.shm),
        "monitors_x11":x.as_ref().map(|s|s.monitors.len()),"wayland_socket":wl,
        "pipewire_socket":socket(&env::var("PIPEWIRE_REMOTE").unwrap_or_else(|_|"pipewire-0".into())),
        "portal_screencast":screen_cast,"portal_global_shortcuts":shortcuts,
        "gtk":format!("{}.{}.{}",gtk::major_version(),gtk::minor_version(),gtk::micro_version()),
        "tesseract":ocr::version(),"languages":languages,"backend":backend,"issues":issues,
    });
    if as_json {
        println!("{}", serde_json::to_string_pretty(&report)?)
    } else if let Some(object) = report.as_object() {
        for (key, value) in object {
            println!("{key}: {value}")
        }
    }
    Ok(())
}

fn sample() -> Result<RgbImage> {
    let mut surface = ImageSurface::create(Format::Rgb24, 1920, 1080)?;
    let c = Context::new(&surface)?;
    c.set_source_rgb(1., 1., 1.);
    c.paint()?;
    c.set_source_rgb(0., 0., 0.);
    c.select_font_face("DejaVu Sans", FontSlant::Normal, FontWeight::Normal);
    c.set_font_size(32.);
    for row in 0..16 {
        c.move_to(120., 100. + row as f64 * 52.);
        c.show_text("TextLens    Buenos días    Hello world    192.168.0.1")?;
    }
    drop(c);
    let bytes = surface.data()?;
    Ok(RgbImage::from_fn(1920, 1080, |x, y| {
        Rgb([bytes[((y * 1920 + x) * 4 + 1) as usize]; 3])
    }))
}

fn rss() -> Option<u64> {
    fs::read_to_string("/proc/self/status")
        .ok()?
        .lines()
        .find_map(|line| {
            line.strip_prefix("VmRSS:")?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        })
}

pub fn benchmark(capture: bool) -> Result<()> {
    crate::runtime::configure_ocr_thread();
    let config = Config::load()?;
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .with_writer(std::io::stderr)
        .init();
    let image = if capture {
        Request {
            config: config.clone(),
            image: None,
            region: false,
            quick: false,
        }
        .frame()?
        .pixels
    } else {
        sample()?
    };
    let start = Instant::now();
    let mut engine = Tesseract::new(&config.ocr.languages.join("+"))?;
    engine.set_preprocessing(config.ocr.preprocessing);
    println!(
        "{}×{} · carga de modelos: {} ms",
        image.width(),
        image.height(),
        start.elapsed().as_millis()
    );
    for label in ["frío", "caliente", "caliente"] {
        let start = Instant::now();
        let cpu = cpu_time::ProcessTime::now();
        let doc = engine.recognize(&image, None, config.ocr.profile, &AtomicBool::new(false))?;
        let elapsed = start.elapsed();
        let cpu_ms = cpu.elapsed().as_millis();
        let select = Instant::now();
        for item in doc.units().iter().take(1000) {
            if let Some(i) = doc.hit(item.bounds.center(), 4.) {
                std::hint::black_box(doc.group(i, false).text(&doc, CopyFormat::Raw));
            }
        }
        let us = select.elapsed().as_micros();
        let count = doc.units().len().min(1000);
        println!(
            "{label} · reconocimiento: {} ms · CPU: {cpu_ms} ms · RSS: {} KiB · {count} selecciones: {us} µs",
            elapsed.as_millis(),
            rss().unwrap_or_default()
        );
    }
    Ok(())
}
