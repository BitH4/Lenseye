//! Verificación local de glifos ambiguos sin corregir palabras ni repetir el OCR.
use image::GrayImage;
use lenseye_core::{Rect, Transform, Unit};

pub(super) fn refine(gray: &GrayImage, map: Transform, units: &mut [Unit]) {
    for i in 0..units.len() {
        let unit = &units[i];
        let symbol = unit.text.as_str();
        if !matches!(symbol, "o" | "a" | "é" | "6" | "g" | "1" | "A" | "l") {
            continue;
        }
        if symbol == "l"
            && !(i >= 2
                && units[i - 2].text == "-"
                && units[i - 1].text.starts_with(char::is_alphabetic)
                && units[i - 2].path.word == unit.path.word)
        {
            continue;
        }
        if matches!(symbol, "1" | "A")
            && !units.get(i + 1).is_some_and(|next| {
                next.path.word == unit.path.word && matches!(next.text.as_str(), "n" | "r" | "t")
            })
        {
            continue;
        }
        if symbol == "6"
            && !units[..i].last().is_some_and(|prev| {
                prev.path.word == unit.path.word && prev.text.ends_with(char::is_alphabetic)
            })
        {
            continue;
        }
        if let Some(corrected) = verify(gray, map, unit.bounds, symbol) {
            units[i].text = corrected.into();
        }
    }
}

fn verify(gray: &GrayImage, map: Transform, r: Rect, symbol: &str) -> Option<&'static str> {
    let (x, y) = map.inverse((r.x, r.y));
    let (w, h) = (
        (r.w / map.scale).round() as usize,
        (r.h / map.scale).round() as usize,
    );
    if !(4..=48).contains(&w) || !(8..=72).contains(&h) || w >= h {
        return None;
    }
    let (x, y) = (x.round() as u32, y.round() as u32);
    if x + w as u32 > gray.width() || y + h as u32 > gray.height() {
        return None;
    }
    let pixel = |col: usize, row: usize| gray[(x + col as u32, y + row as u32)][0];
    let (mut min, mut max) = (255, 0);
    for row in 0..h {
        for col in 0..w {
            let v = pixel(col, row);
            min = min.min(v);
            max = max.max(v);
        }
    }
    if max - min < 48 {
        return None;
    }
    let mid = min.midpoint(max);
    // La captura puede mezclar terminales oscuras y ventanas claras.
    let dark_corners = [
        pixel(0, 0),
        pixel(w - 1, 0),
        pixel(0, h - 1),
        pixel(w - 1, h - 1),
    ]
    .into_iter()
    .filter(|&v| v < mid)
    .count();
    let dark_background =
        dark_corners > 2 || (dark_corners == 2 && x > 0 && gray[(x - 1, y)][0] < mid);
    // Un bit por columna, de izquierda a derecha. Trabajamos en las
    // coordenadas del OCR, también con regiones recortadas y ampliadas.
    let mut rows = [0u64; 72];
    for (row, mask) in rows[..h].iter_mut().enumerate() {
        for col in 0..w {
            if (pixel(col, row) < mid) != dark_background {
                *mask |= 1 << col;
            }
        }
    }
    let rows = &rows[..h];
    let start = rows.iter().position(|&r| r != 0)?;
    let end = rows.iter().rposition(|&r| r != 0)?;
    let rows = &rows[start..=end];
    if rows.len() < 8 {
        return None;
    }
    classify(rows, w, symbol)
}

fn classify(rows: &[u64], w: usize, symbol: &str) -> Option<&'static str> {
    let center = 1u64 << (w / 2);
    let sides = |row: u64| row & (center - 1) != 0 && row & center == 0 && row > center;
    let h = rows.len();
    match symbol {
        "o" | "a" | "é" | "6" => {
            // Acento agudo separado y centro hueco: una «é» tiene barra horizontal.
            let gap = rows.iter().position(|&row| row == 0)?;
            let accent = &rows[..gap];
            let skip = rows[gap..].iter().position(|&r| r != 0)?;
            let body = &rows[gap + skip..];
            let n = body.len();
            let acute = (2..=h / 3).contains(&gap)
                && n >= 6
                && n * 2 >= h
                && accent[0].trailing_zeros() > accent[gap - 1].trailing_zeros()
                && accent.iter().all(|r| r.count_ones() as usize <= w / 2);
            if symbol == "a" {
                return (acute
                    && body[0] & center != 0
                    && body[n / 3..=n * 2 / 3].iter().any(|r| r & center != 0)
                    && body[n * 2 / 3..].iter().copied().any(sides))
                .then_some("á");
            }
            (acute
                && body[n / 3..=n * 2 / 3].iter().copied().all(sides)
                && body[0] & center != 0
                && body[n - 1] & center != 0)
                .then_some("ó")
        }
        "l" => {
            // Un «1» monoespaciado tiene bandera izquierda y una base bilateral.
            let stem = rows[h / 3..h * 2 / 3].iter().fold(0, |a, b| a | b);
            let base = rows[h - 1];
            (stem & center != 0
                && stem.count_ones() as usize <= w / 2
                && rows[0].trailing_zeros() + 2 <= stem.trailing_zeros()
                && base.trailing_zeros() + 2 <= stem.trailing_zeros()
                && base.leading_zeros() + 2 <= stem.leading_zeros()
                && base.count_ones() as usize * 4 >= w * 3)
                .then_some("1")
        }
        "g" => {
            // El descendente de «q» es un asta derecha, no el gancho de «g».
            let tail = &rows[h - h / 5..];
            (h >= 10
                && sides(rows[h / 3])
                && rows[h / 2..h - h / 5].iter().any(|row| row & center != 0)
                && tail
                    .iter()
                    .all(|&row| row.trailing_zeros() as usize > w / 2)
                && tail.iter().fold(u64::MAX, |a, b| a & b) != 0)
                .then_some("q")
        }
        "1" | "A" => {
            // Una barra inversa atraviesa la caja en diagonal sin travesaños.
            (rows[0] < center
                && rows[h - 1] > center
                && rows
                    .iter()
                    .all(|row| *row != 0 && row.count_ones() as usize <= w / 2)
                && rows
                    .windows(2)
                    .all(|pair| pair[0].trailing_zeros() <= pair[1].trailing_zeros()))
            .then_some("\\")
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Luma;
    use lenseye_core::Path;

    #[test]
    fn distinguish_digit_and_lowercase_l_by_their_base() {
        assert_eq!(
            classify(&[15, 15, 12, 12, 12, 12, 12, 63], 6, "l"),
            Some("1")
        );
        assert_eq!(classify(&[15, 15, 12, 12, 12, 12, 12, 56], 6, "l"), None);
    }

    #[test]
    fn verify_pixels_in_scaled_region() {
        let map = Transform {
            origin: (110., 55.),
            scale: 0.5,
        };
        // Filas de seis píxeles de una terminal: ó, é, q, g y una barra inversa.
        let acute = [8, 4, 0, 30, 51, 33, 33, 33, 51, 30];
        let e = [8, 4, 0, 30, 51, 33, 63, 1, 51, 30];
        let q = [62, 51, 49, 49, 49, 51, 62, 48, 48, 48];
        let g = [62, 51, 49, 49, 49, 51, 62, 48, 49, 30];
        let slash = [1, 2, 2, 6, 4, 12, 8, 24, 16, 48];
        for (rows, read, expected) in [
            (acute, "é", "ó"),
            (acute, "o", "ó"),
            ([8, 4, 0, 30, 32, 62, 33, 33, 49, 46], "a", "á"),
            ([0, 0, 0, 30, 32, 62, 33, 33, 49, 46], "a", "a"),
            (e, "é", "é"),
            (q, "g", "q"),
            (g, "g", "g"),
            (slash, "1", "\\"),
            ([0, 0, 0, 30, 51, 33, 33, 33, 51, 30], "o", "o"),
        ] {
            for bg in [0u8, 255] {
                let gray = GrayImage::from_fn(12, 15, |x, y| {
                    let ink = (3..9).contains(&x)
                        && (1..11).contains(&y)
                        && rows[y as usize - 1] & (1 << (x - 3)) != 0;
                    Luma([if ink { 255 - bg } else { bg }])
                });
                let unit = |text: &str| Unit {
                    path: Path::default(),
                    text: text.into(),
                    bounds: map.map(Rect::between((3., 1.), (9., 11.))),
                    confidence: 98.,
                    spaces_before: 0,
                };
                let mut units = [unit(read), unit("n")];
                refine(&gray, map, &mut units);
                assert_eq!(units[0].text, expected);
            }
        }
    }
}
