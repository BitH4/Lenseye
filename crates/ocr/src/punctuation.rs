//! Recupera puntuación técnica solo cuando hay trazos en la región reconocida.
use image::GrayImage;
use lenseye_core::{Rect, Transform, Unit};

pub(super) fn refine(gray: &GrayImage, map: Transform, units: &mut Vec<Unit>) {
    let mut joins = Vec::new();
    for i in 0..units.len() {
        if matches!(units[i].text.as_str(), "‘" | "’") && straight_quote(gray, map, units[i].bounds)
        {
            units[i].text = "'".into();
        }
        if i > 0
            && units[i - 1].path.line == units[i].path.line
            && let Some(bounds) = underscore(gray, map, &units[i - 1], &units[i])
        {
            joins.push((i, bounds));
        }
    }
    if !joins.is_empty() {
        let mut output = Vec::with_capacity(units.len() + joins.len());
        let mut removed = 0;
        let mut joins = joins.into_iter().peekable();
        for (i, mut unit) in units.drain(..).enumerate() {
            if let Some((_, bounds)) = joins.next_if(|(at, _)| *at == i) {
                removed += 1;
                let mut join = unit.clone();
                join.path.word -= removed;
                join.bounds = bounds;
                join.text = "_".into();
                join.spaces_before = 0;
                output.push(join);
                unit.spaces_before = 0;
            }
            unit.path.word -= removed;
            output.push(unit);
        }
        *units = output;
    }
    let mut i = 0;
    while i < units.len() {
        if (i == 0 || units[i - 1].path.line != units[i].path.line)
            && let Some((count, ticks)) = fence(gray, map, &units[i..])
        {
            let mut tick = units[i].clone();
            tick.path = units[i + count].path;
            tick.spaces_before = 0;
            tick.text = "`".into();
            units.splice(
                i..i + count,
                ticks.map(|bounds| Unit {
                    bounds,
                    ..tick.clone()
                }),
            );
            recover_close(gray, map, units, i, ticks);
        }
        i += 1;
    }
}

fn straight_quote(gray: &GrayImage, map: Transform, r: Rect) -> bool {
    let (x, y) = map.inverse(r.center());
    let (x, y) = (x as u32, y as u32);
    let w = (r.w / map.scale).ceil() as u32;
    let h = (r.h / map.scale).floor() as u32;
    if !(3..=32).contains(&h) || w * 2 > h || x < w || x + w >= gray.width() {
        return false;
    }
    let bg = gray[(x - w, y)][0].midpoint(gray[(x + w, y)][0]);
    (y - h / 2..y + h / 2).all(|row| gray[(x, row)][0].abs_diff(bg) > 48)
}

// Un hueco de una celda entre identificadores puede contener una raya muy fina
// bajo la línea base. Exige contraste a ambos lados y a lo ancho de la celda.
fn underscore(gray: &GrayImage, map: Transform, a: &Unit, b: &Unit) -> Option<Rect> {
    if a.path.word + 1 != b.path.word
        || !a.text.ends_with(char::is_alphanumeric)
        || !b.text.starts_with(char::is_alphanumeric)
    {
        return None;
    }
    let (a, b) = (a.bounds, b.bounds);
    let gap = b.x - a.x - a.w;
    let h = a.h.max(b.h);
    if !(0.55 * h..=1.65 * h).contains(&gap) || !(6.0..=64.).contains(&h) {
        return None;
    }
    let baseline = (a.y + a.h).min(b.y + b.h);
    let (left, top) = map.inverse((a.x + a.w + gap * 0.16, baseline + h * 0.06));
    let (right, bottom) = map.inverse((b.x - gap * 0.16, baseline + h * 0.45));
    let (x, end) = (left.round() as u32, right.round() as u32);
    let dy = (h * 0.18 / map.scale).ceil() as u32;
    if end <= x + 3 || end > gray.width() || top < dy as f64 || bottom as u32 + dy >= gray.height()
    {
        return None;
    }
    for y in top.ceil() as u32..=bottom as u32 {
        let contrast = |col| {
            let pixel = |row| i16::from(gray[(col, row)][0]);
            let center = pixel(y);
            (center - pixel(y - dy), center - pixel(y + dy))
        };
        let sign = contrast(x.midpoint(end)).0.signum();
        let ink = |col| {
            let (above, below) = contrast(col);
            above * sign >= 32 && below * sign >= 32
        };
        let before = map.inverse(a.center()).0 as u32;
        let after = map.inverse(b.center()).0 as u32;
        if sign != 0 && (x..end).all(ink) && !(ink(before) && ink(after)) {
            return Some(map.map(Rect::between((left, y as f64), (right, (y + 1) as f64))));
        }
    }
    None
}

// Tres trazos altos, equidistantes y descendentes hacia la derecha, seguidos
// de la etiqueta del lenguaje. Se usa su propia imagen para buscar el cierre.
fn fence(gray: &GrayImage, map: Transform, line: &[Unit]) -> Option<(usize, [Rect; 3])> {
    // Tesseract puede dividir tres acentos en dos o cuatro signos distintos.
    // Vuelve a segmentar la tinta, sin basarte en el número de cajas OCR.
    let count = line
        .iter()
        .take(6)
        .position(|u| u.text.starts_with(char::is_alphabetic))?;
    let first = line[0].bounds;
    let label = line[count].bounds;
    let pitch = (label.x - first.x) / 3.;
    if count == 0
        || line[count].path.line != line[0].path.line
        || !(4.0..=48.).contains(&pitch)
        || !(0.4..=1.4).contains(&(pitch / label.h))
        || (first.y - label.y).abs() > label.h * 0.4
        || line[..count].iter().any(|u| u.bounds.h > label.h * 0.55)
    {
        return None;
    }
    let (left, top) = map.inverse((first.x, first.y));
    let (right, bottom) = map.inverse((label.x - 0.15 * pitch, label.y + label.h * 0.5));
    let (left, top) = (
        (left as u32).saturating_sub(1),
        (top as u32).saturating_sub(1),
    );
    let (right, bottom) = (right as u32, bottom as u32);
    if right <= left || bottom <= top || right > gray.width() || bottom >= gray.height() {
        return None;
    }
    let bg = gray[(left, bottom)][0];
    let ink = |x, y| gray[(x, y)][0].abs_diff(bg) > 48;
    let mut cols = (left..right)
        .filter(|&x| (top..bottom).any(|y| ink(x, y)))
        .peekable();
    let mut ticks = [first; 3];
    for tick in &mut ticks {
        let x = cols.next()?;
        let mut end = x + 1;
        while cols.next_if_eq(&end).is_some() {
            end += 1;
        }
        let mut rows = (top..bottom).filter(|&y| (x..end).any(|col| ink(col, y)));
        let y = rows.next()?;
        let last = rows.next_back()?;
        if end - x < 2 || !ink(x, y) || !ink(end - 1, last) || ink(end - 1, y) || ink(x, last) {
            return None;
        }
        *tick = map.map(Rect::between(
            (x as f64, y as f64),
            (end as f64, (last + 1) as f64),
        ));
    }
    let aligned = ticks.iter().enumerate().all(|(i, r)| {
        (r.x - first.x - i as f64 * pitch).abs() < 0.22 * pitch
            && (r.y - first.y).abs() < 0.2 * pitch
            && r.w < 0.7 * pitch
            && r.h < 0.6 * pitch
    });
    (aligned && cols.next().is_none()).then_some((count, ticks))
}

fn recover_close(
    gray: &GrayImage,
    map: Transform,
    units: &mut Vec<Unit>,
    start: usize,
    ticks: [Rect; 3],
) {
    let (x, y) = map.inverse((ticks[0].x, ticks[0].y));
    let (x, y) = (x.round() as u32, y.round() as u32);
    let w = ((ticks[2].x + ticks[2].w - ticks[0].x) / map.scale).round() as u32;
    let h = (ticks[0].h / map.scale).round() as u32;
    let pad = 2.min(x).min(y);
    if x + w + pad > gray.width() || y + h + pad > gray.height() {
        return;
    }
    let step = (units[start + 3].bounds.h / map.scale).ceil() as u32;
    let mut next = start + 4;
    for row in y + step * 2..gray.height().saturating_sub(h + pad) {
        let dy = f64::from(row - y) * map.scale;
        let close_y = ticks[0].y + dy;
        while next < units.len() && units[next].bounds.center().1 < close_y - ticks[0].h {
            next += 1;
        }
        if next < units.len()
            && (units[next].path.line == units[next - 1].path.line
                || units[next].bounds.center().1 < close_y + ticks[0].h * 3.)
        {
            continue;
        }
        if ticks.iter().any(|tick| {
            let (col, top) = map.inverse((tick.x, tick.y));
            let (col, top) = (col.round() as u32, top.round() as u32);
            let target = top + (row - y);
            target >= gray.height() || gray[(col, top)][0].abs_diff(gray[(col, target)][0]) > 48
        }) {
            continue;
        }
        let mut error = 0u32;
        for j in 0..h + 2 * pad {
            for i in x - pad..x + w + pad {
                error += u32::from(gray[(i, y + j - pad)][0].abs_diff(gray[(i, row + j - pad)][0]));
            }
        }
        if error > w * h * 16 {
            continue;
        }
        let mut closing = units[start..start + 3].to_vec();
        let previous = units[next - 1].path;
        for tick in &mut closing {
            tick.path = previous;
            tick.path.line += 1;
            tick.path.word += 1;
            tick.bounds.y += dy;
        }
        for u in &mut units[next..] {
            u.path.line += 1;
            u.path.word += 1;
        }
        units.splice(next..next, closing);
        return;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Luma;
    use lenseye_core::{CopyFormat, Document, Path};

    const MAP: Transform = Transform {
        origin: (80., 50.),
        scale: 0.5,
    };
    fn unit(s: &str, word: usize, x: f64, y: f64, w: f64, h: f64) -> Unit {
        Unit {
            path: Path {
                word,
                ..Path::default()
            },
            text: s.into(),
            bounds: MAP.map(Rect { x, y, w, h }),
            confidence: 90.,
            spaces_before: 1,
        }
    }

    #[test]
    fn markdown_fences_require_diagonal_strokes_in_both_positions() {
        let mut gray = GrayImage::new(160, 110);
        let source = vec![
            unit("~", 1, 6., 4., 6., 6.),
            unit("*", 1, 24., 4., 6., 6.),
            unit("~", 1, 42., 4., 3., 6.),
            unit("“", 2, 42., 4., 6., 6.),
            unit("sh", 2, 58., 6., 32., 22.),
        ];
        for (y, expected) in [(4, "```sh"), (88, "```sh\n```")] {
            for x in [6, 24, 42] {
                for i in 0..6 {
                    gray[(x + i, y + i)] = Luma([230]);
                }
            }
            let mut units = source.clone();
            refine(&gray, MAP, &mut units);
            let doc = Document::new(units);
            assert_eq!(doc.all().text(&doc, CopyFormat::Smart), expected);
            assert_eq!(doc.phrase(0).text(&doc, CopyFormat::Smart), "```sh");
            assert_eq!(doc.all().highlights(&doc).count(), expected.lines().count());
        }
        // Un acento agudo en lugar del grave no es un delimitador.
        for i in 0..6 {
            gray[(6 + i, 4 + i)] = Luma([0]);
            gray[(11 - i, 4 + i)] = Luma([230]);
        }
        let mut untouched = source.clone();
        refine(&gray, MAP, &mut untouched);
        assert_eq!(untouched[0].text, "~");
    }

    #[test]
    fn underscore_needs_ink_below_baseline_and_is_not_an_underline() {
        for (range, expected) in [
            (0..0, "file name next"),
            (21..37, "file_name next"),
            (1..60, "file name next"),
        ] {
            let mut gray = GrayImage::new(96, 60);
            for x in range {
                gray[(x, 34)] = Luma([190]);
            }
            let mut units = vec![
                unit("file", 1, 4., 4., 14., 24.),
                unit("name", 2, 40., 4., 14., 24.),
                unit("next", 3, 68., 4., 14., 24.),
            ];
            refine(&gray, MAP, &mut units);
            let doc = Document::new(units);
            assert_eq!(doc.all().text(&doc, CopyFormat::Raw), expected);
            assert_eq!(doc.all().highlights(&doc).count(), 1);
        }
    }
}
