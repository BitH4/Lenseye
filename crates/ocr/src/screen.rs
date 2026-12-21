//! Descarta controles gráficos antes de construir el índice de selección.
use image::RgbImage;
use std::ops::Range;
use textlens_core::{Rect, Unit};

pub(super) struct Word {
    pub range: Range<usize>,
    pub bounds: Rect,
    pub confidence: f32,
    pub line: usize,
}

impl Word {
    fn gap(&self, other: &Self) -> f64 {
        if self.line != other.line {
            return f64::INFINITY;
        }
        let (a, b) = (self.bounds, other.bounds);
        (b.x - a.x - a.w).max(a.x - b.x - b.w) / a.h.min(b.h)
    }

    fn graphic(
        &self,
        symbols: &[Unit],
        prev: Option<&Word>,
        next: Option<&Word>,
        frame: &RgbImage,
    ) -> bool {
        let left = prev.map_or(f64::INFINITY, |w| self.gap(w));
        let right = next.map_or(f64::INFINITY, |w| self.gap(w));
        let isolated = left.min(right) > 0.8;
        let r = self.bounds;
        let aspect = r.w / r.h;
        if isolated
            && self.confidence < 70.
            && aspect > 1.25 * symbols.len() as f64
            && symbols.iter().all(|s| s.text.chars().count() == 1)
            && symbols
                .iter()
                .any(|s| s.text.contains(char::is_alphanumeric))
        {
            return true;
        }
        match symbols {
            [one] if one.text.chars().count() == 1 => {
                // La confianza por símbolo puede superar el 95 % incluso en iconos.
                // Se contrasta la de palabra con el hueco y la altura de sus vecinos.
                let sign = !one.text.starts_with(char::is_alphanumeric);
                let separator = one.text == "|"
                    && [prev, next]
                        .into_iter()
                        .flatten()
                        .any(|adj| self.gap(adj) < 1.5 && r.h > 1.6 * adj.bounds.h);
                let label_icon = left > 0.8
                    && (0.2..1.5).contains(&right)
                    && aspect >= 0.65
                    && next.is_some_and(|label| {
                        label.range.len() >= 3
                            && ((right >= 0.4 && self.confidence < 80.)
                                || (colored(frame, r) && !colored(frame, label.bounds)))
                    });
                (isolated
                    && (self.confidence < 80. || (sign && aspect >= 0.75 && self.confidence < 90.)))
                    || (aspect >= 0.8 && self.confidence < 40. && right > 0.6)
                    || (sign && self.confidence < 50. && left.max(right) > 0.8)
                    || separator
                    || label_icon
            }
            [a, b] if isolated && a.text == b.text => {
                // Algunos pictogramas cuadrados producen dos cifras superpuestas.
                a.bounds.w + b.bounds.w > r.w * 1.3
            }
            _ => false,
        }
    }
}

pub(super) fn clean(frame: &RgbImage, words: &[Word], units: &mut Vec<Unit>) {
    for (i, word) in words.iter().enumerate() {
        let symbols = &mut units[word.range.clone()];
        if word.graphic(symbols, words[..i].last(), words.get(i + 1), frame) {
            for s in symbols {
                s.text.clear();
            }
        } else if let [first, second, _, ..] = symbols {
            trim_icon(frame, word, first, second);
        }
    }
    // Las flechas recorren líneas consecutivas. Conserva los saltos de palabra
    // para que una franja de selección nunca cubra un control descartado.
    let mut previous = None;
    let mut line = 0;
    units.retain_mut(|s| {
        if s.text.is_empty() {
            return false;
        }
        if previous.replace(s.path.line) != Some(s.path.line) {
            line += 1;
        }
        s.path.line = line;
        true
    });
}

// En barras de estado el motor a veces une un icono de color y el valor contiguo.
// Solo se inspeccionan cajas pequeñas sospechosas, en coordenadas de la captura.
fn colored(frame: &RgbImage, r: Rect) -> bool {
    if r.w > 128. || r.h > 128. {
        return false;
    }
    let mut count = 0;
    for y in r.y as u32..((r.y + r.h).ceil() as u32).min(frame.height()) {
        for x in r.x as u32..((r.x + r.w).ceil() as u32).min(frame.width()) {
            let [a, b, c] = frame[(x, y)].0;
            if a.max(b).max(c) - a.min(b).min(c) > 64 {
                count += 1
            }
        }
    }
    count as f64 > r.w * r.h * 0.1
}

fn trim_icon(frame: &RgbImage, word: &Word, first: &mut Unit, second: &mut Unit) {
    let r = first.bounds;
    let wide = r.w > 1.8 * r.h;
    let oversized = wide || r.h > 1.15 * second.bounds.h;
    if ((first.text == "@" && word.confidence < 85.)
        || (oversized && word.confidence < 30. && first.text.starts_with(char::is_numeric)))
        && colored(frame, r)
        && !colored(frame, second.bounds)
    {
        if wide {
            // El icono y el primer dígito comparten caja; conserva el extremo del dígito.
            first.bounds.w = second.bounds.w.min(r.w);
            first.bounds.x = r.x + r.w - first.bounds.w;
        } else {
            first.text.clear();
            second.spaces_before = first.spaces_before;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use textlens_core::{CopyFormat, Document, Path};

    // Simula la salida de Tesseract; su segmentación de iconos varía según el modelo.
    fn document(frame: &RgbImage, tokens: &[(&str, f64, f64, f64, f32)]) -> Document {
        let mut words = vec![];
        let mut units = vec![];
        for (word, &(text, x, w, h, confidence)) in tokens.iter().enumerate() {
            let start = units.len();
            let advance = w / text.chars().count() as f64;
            for (i, c) in text.chars().enumerate() {
                units.push(Unit {
                    path: Path {
                        line: 1,
                        word,
                        ..Path::default()
                    },
                    bounds: Rect {
                        x: x + i as f64 * advance,
                        y: 0.,
                        w: advance,
                        h,
                    },
                    confidence: 99.,
                    text: c.to_string(),
                    spaces_before: usize::from(i == 0),
                });
            }
            words.push(Word {
                range: start..units.len(),
                bounds: Rect { x, y: 0., w, h },
                confidence,
                line: 1,
            });
        }
        clean(frame, &words, &mut units);
        Document::new(units)
    }

    #[test]
    fn status_icons_are_not_selectable_or_copied() {
        let frame = RgbImage::from_fn(160, 30, |x, _| {
            image::Rgb(if (40..50).contains(&x) {
                [240, 100, 120]
            } else {
                [22; 3]
            })
        });
        let doc = document(
            &frame,
            &[
                ("x", 0., 9., 9., 65.),
                ("@OFF", 40., 40., 11., 73.),
                ("|", 84., 3., 26., 95.),
                ("95%", 91., 20., 11., 96.),
                ("a", 145., 9., 13., 58.),
            ],
        );
        for x in [4., 45., 85., 149.] {
            assert_eq!(doc.hit((x, 5.), 4.), None);
        }
        assert_eq!(doc.all().text(&doc, CopyFormat::Raw), "OFF 95%");
        assert_eq!(doc.all().highlights(&doc).count(), 2);
        assert_eq!(doc.phrase(0).text(&doc, CopyFormat::Raw), "OFF");
    }

    #[test]
    fn preserve_short_words_and_operators_in_context() {
        let frame = RgbImage::new(180, 24);
        let doc = document(
            &frame,
            &[
                ("a", 0., 6., 10., 74.),
                ("+", 10., 8., 8., 40.),
                ("b", 22., 6., 10., 68.),
                ("7", 64., 6., 10., 97.),
                ("@user", 110., 45., 12., 70.),
            ],
        );
        assert_eq!(doc.all().text(&doc, CopyFormat::Raw), "a + b 7 @user");
    }
}
