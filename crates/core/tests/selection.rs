use textlens_core::*;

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
