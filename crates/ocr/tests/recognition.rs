use cairo::{Context, Format, ImageSurface};
use image::{Rgb, RgbImage};
use std::sync::atomic::AtomicBool;
use textlens_core::{CopyFormat, Rect};
use textlens_ocr::{OcrEngine, OcrError, Profile, Tesseract};

fn render(text: &str, background: f64, ink: f64) -> RgbImage {
    let mut surface = ImageSurface::create(Format::Rgb24, 900, 120).unwrap();
    let c = Context::new(&surface).unwrap();
    c.set_source_rgb(background, background, background);
    c.paint().unwrap();
    c.set_source_rgb(ink, ink, ink);
    c.select_font_face(
        "DejaVu Sans Mono",
        cairo::FontSlant::Normal,
        cairo::FontWeight::Normal,
    );
    c.set_font_size(32.);
    c.move_to(50., 75.);
    c.show_text(text).unwrap();
    drop(c);
    let data = surface.data().unwrap();
    RgbImage::from_fn(900, 120, |x, y| {
        Rgb([data[((y * 900 + x) * 4 + 1) as usize]; 3])
    })
}

#[test]
fn bilingual_region_and_cancel() {
    let mut engine = Tesseract::new("spa+eng").unwrap();
    let frame = render("Hola mundo Hello world", 1., 0.);
    let region = Rect::between((32., 25.), (630., 100.));
    let doc = engine
        .recognize(
            &frame,
            Some(region),
            Profile::Balanced,
            &AtomicBool::new(false),
        )
        .unwrap();
    assert_eq!(
        doc.all().text(&doc, CopyFormat::Raw),
        "Hola mundo Hello world"
    );
    assert_eq!(doc.units().len(), 19);
    assert!(
        doc.units()
            .iter()
            .all(|u| region.contains(u.bounds.center()))
    );
    assert!(matches!(
        engine.recognize(&frame, None, Profile::Fast, &AtomicBool::new(true)),
        Err(OcrError::Cancelled)
    ));
}

#[test]
fn terminal_and_blank() {
    let mut engine = Tesseract::new("eng").unwrap();
    for (label, bg, fg) in [
        ("ping 192.168.1.1", 0., 1.),
        ("Hello world", 0.8, 0.45),
        ("", 1., 0.),
    ] {
        let doc = engine
            .recognize(
                &render(label, bg, fg),
                None,
                Profile::Code,
                &AtomicBool::new(false),
            )
            .unwrap();
        assert_eq!(doc.all().text(&doc, CopyFormat::Raw), label);
    }
}
