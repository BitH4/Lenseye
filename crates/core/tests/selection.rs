use lenseye_core::*;

fn sample() -> Document {
    let unit = |line, word, x, y, text: &str| Unit {
        path: Path {
            block: usize::from(line == 2),
            paragraph: 0,
            line,
            word,
        },
        bounds: Rect {
            x,
            y,
            w: 10.,
            h: 16.,
        },
        text: text.into(),
        confidence: 98.,
        spaces_before: 1,
    };
    Document::new(vec![
        unit(0, 0, 0., 20., "Sí"),
        unit(0, 1, 20., 20., "a\u{301}"),
        unit(0, 1, 30., 20., "b"),
        unit(1, 2, 20., 50., "hola"),
        unit(2, 3, 400., 20., "otra"),
    ])
}

#[test]
fn logical_order_and_graphemes() {
    let d = sample();
    for s in [Selection::range(1, 3), Selection::range(3, 1)] {
        assert_eq!(s.text(&d, CopyFormat::Raw), "a\u{301}b\nhola");
        assert_eq!(s.text(&d, CopyFormat::Smart), "a\u{301}b hola");
    }
    assert_eq!(
        d.all().text(&d, CopyFormat::Smart),
        "Sí a\u{301}b hola\notra"
    );
    assert_eq!(d.search("A\u{301}B"), vec![d.group(2, false)]);
    assert_eq!(d.group(2, true), Selection::range(0, 2));
    assert_eq!(d.adjacent(1, true), Some(3));
    assert_eq!(d.adjacent(3, true), None);
}

#[test]
fn index_and_rectangular_selection() {
    let d = sample();
    assert_eq!(d.hit((31., 34.), 0.), Some(2));
    assert_eq!(d.hit((200., 30.), 8.), None);
    let rect = Selection::Rectangle(Rect::between((30., 70.), (19., 20.)));
    assert_eq!(rect.text(&d, CopyFormat::SingleLine), "a\u{301} hola");
    assert!(
        Selection::range(0, 3)
            .text(&d, CopyFormat::Code)
            .ends_with("\n  hola")
    );
}

#[test]
fn fractional_negative_coordinates() {
    let t = Transform {
        origin: (-1820., -12.),
        scale: 1.25,
    };
    let rect = Rect::between((10., -90.), (400., 12.));
    assert_eq!(t.inverse(t.map(rect).center()), rect.center());
    assert_eq!(Transform::fit((200., 100.), (300., 300.)).origin, (0., 75.));
}

#[test]
fn one_band_per_phrase_even_in_reverse() {
    let mut units = sample().units().to_vec();
    units[1].bounds.y += 5.;
    units[1].bounds.h -= 7.;
    let doc = Document::new(units);
    let phrase = doc.phrase(1);
    assert_eq!(phrase, Selection::range(0, 2));
    let bands: Vec<_> = Selection::range(3, 0).highlights(&doc).collect();
    assert_eq!(bands.len(), 2);
    assert_eq!((bands[0].x, bands[0].w), (0., 40.));
    let partial = Selection::range(1, 1).highlights(&doc).next().unwrap();
    assert_eq!((partial.y, partial.h), (bands[0].y, bands[0].h));
    assert_eq!((partial.x, partial.w), (20., 10.));
    assert_eq!(Selection::Empty.highlights(&doc).count(), 0);
}

#[test]
fn split_distant_controls_on_same_ocr_line() {
    let mut units = sample().units().to_vec();
    units[2].bounds.x = 200.;
    let doc = Document::new(units);
    assert_eq!(doc.phrase(1), Selection::range(0, 1));
    assert_eq!(doc.group(1, true).highlights(&doc).count(), 2);
    let area = Selection::Rectangle(Rect::between((17., 10.), (45., 55.)));
    let band = area.highlights(&doc).next().unwrap();
    assert_eq!((band.x, band.w), (20., 10.));
}

#[test]
fn smart_copy_respects_code_and_resumes_prose_after_closing_fence() {
    let rows = [
        "```sh",
        "# comentario",
        "cat << 'EOF' > out",
        "uno",
        "dos",
        "EOF",
        "",
        "sort out | uniq",
        "```",
        "Una frase",
        "en dos líneas",
    ];
    let doc = Document::new(
        rows.iter()
            .enumerate()
            .filter(|(_, s)| !s.is_empty())
            .map(|(line, s)| Unit {
                text: s.to_string(),
                bounds: Rect {
                    x: 20.,
                    y: line as f64 * 22.,
                    w: 80.,
                    h: 14.,
                },
                path: Path {
                    line,
                    word: line,
                    ..Path::default()
                },
                confidence: 95.,
                spaces_before: 0,
            })
            .collect(),
    );
    assert_eq!(
        doc.all().text(&doc, CopyFormat::Smart),
        rows.join("\n").replace("frase\nen", "frase en")
    );
    assert_eq!(
        Selection::range(1, 3).text(&doc, CopyFormat::Smart),
        "# comentario\ncat << 'EOF' > out\nuno"
    );
    assert!(!doc.all().text(&doc, CopyFormat::SingleLine).contains('\n'));
}

#[test]
fn tall_ocr_outlier_cannot_bridge_menu_gap() {
    let mut units = sample().units()[..3].to_vec();
    units[0].bounds.h = 40.;
    units[2].bounds.x = 61.;
    units[2].path.word = 2;
    let doc = Document::new(units);
    assert_eq!(doc.phrase(1), Selection::range(0, 1));
}
