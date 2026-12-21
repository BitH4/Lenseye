//! Descarta controles gráficos antes de construir el índice de selección.
use image::RgbImage;
use lenseye_core::{Rect, Unit};
use std::ops::Range;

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
                // En una terminal los operadores ocupan su propia celda y pueden
                // quedar a más de una altura de tinta de las palabras vecinas.
                if (one.text == "#" && right < 2. && left.is_infinite())
                    || (one.text == "|"
                        && aspect < 0.3
                        && left.max(right) < 1.8
                        && [prev, next]
                            .into_iter()
                            .flatten()
                            .all(|w| r.h < 1.7 * w.bounds.h))
                    || (matches!(one.text.as_str(), "<" | ">" | "=" | "+" | "*")
                        && left.max(right) <= 2.5
                        && left.min(right) <= 1.6
                        && aspect < 1.4)
                {
                    return false;
                }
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
            [a, b]
                if left > 1.3
                    && right < 1.2
                    && self.confidence < 70.
                    && aspect < 1.5
                    && a.text == "["
                    && !b.text.starts_with(char::is_alphanumeric)
                    && b.text != "]" =>
            {
                true
            }
            [a, b] if isolated && a.text == b.text => {
                // Algunos pictogramas cuadrados producen dos cifras superpuestas.
                a.bounds.w + b.bounds.w > r.w * 1.3
            }
            _ => false,
        }
    }
}

// En una barra de navegación se repite el patrón «hueco, pictograma, etiqueta».
// Un solo signo junto a texto también podría ser un operador o una viñeta.
fn icon_label(words: &[Word], i: usize, units: &[Unit]) -> bool {
    let icon = &words[i];
    let Some(label) = words.get(i + 1) else {
        return false;
    };
    let r = icon.bounds;
    let symbols = &units[icon.range.clone()];
    icon.range.len() <= 3
        && label.range.len() >= 3
        && units[label.range.start]
            .text
            .starts_with(char::is_alphabetic)
        && (0.3..=1.8).contains(&(r.w / r.h))
        && (0.25..=1.8).contains(&icon.gap(label))
        && words[..i].last().is_none_or(|w| icon.gap(w) > 1.3)
        && symbols
            .iter()
            .any(|u| u.text.contains(|c: char| !c.is_alphanumeric()))
        && !(symbols.len() == 1 && matches!(symbols[0].text.as_str(), "#" | ">" | "<"))
        && !matches!(symbols, [a,b] if a.text == "[" && b.text == "]")
}

pub(super) fn clean(frame: &RgbImage, words: &[Word], units: &mut Vec<Unit>) {
    let mut icons = vec![false; words.len()];
    let mut first = None;
    for (i, word) in words.iter().enumerate() {
        if i == 0 || words[i - 1].line != word.line {
            first = None;
        }
        if icon_label(words, i, units)
            && let Some(other) = first.replace(i)
        {
            icons[other] = true;
            icons[i] = true;
        }
    }
    for (i, word) in words.iter().enumerate() {
        let symbols = &mut units[word.range.clone()];
        if icons[i] || word.graphic(symbols, words[..i].last(), words.get(i + 1), frame) {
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
    use lenseye_core::{CopyFormat, Document, Path};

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
    fn menu_icons_are_not_part_of_neighboring_labels() {
        let doc = document(
            &RgbImage::new(480, 40),
            &[
                ("[1", 0., 18., 15., 90.),
                ("Wiki", 28., 29., 12., 92.),
                ("©", 87., 16., 17., 81.),
                ("Security", 117., 57., 32., 89.),
                ("and", 179., 24., 12., 97.),
                ("quality", 210., 48., 16., 85.),
                ("[~", 288., 17., 15., 85.),
                ("Insights", 316., 57., 16., 92.),
                ("Settings", 405., 58., 16., 90.),
            ],
        );
        assert_eq!(
            doc.all().text(&doc, CopyFormat::Smart),
            "Wiki Security and quality Insights Settings"
        );
        assert_eq!(
            doc.phrase(6).text(&doc, CopyFormat::Smart),
            "Security and quality"
        );
        assert_eq!(doc.all().highlights(&doc).count(), 4);
        for x in [8., 95., 295., 388.] {
            assert_eq!(doc.hit((x, 6.), 4.), None);
        }
    }

    #[test]
    fn keep_shell_comments_and_redirects_in_wide_cells() {
        let frame = RgbImage::new(280, 24);
        let doc = document(
            &frame,
            &[("#", 0., 9., 12., 48.), ("Comentario", 20., 96., 12., 95.)],
        );
        assert_eq!(doc.all().text(&doc, CopyFormat::Raw), "# Comentario");
        let doc = document(
            &frame,
            &[
                ("'NAME'", 0., 54., 12., 97.),
                (">", 68., 8., 8., 93.),
                ("/tmp/test", 87., 84., 13., 98.),
            ],
        );
        assert_eq!(doc.all().text(&doc, CopyFormat::Raw), "'NAME' > /tmp/test");
        assert_eq!(doc.all().highlights(&doc).count(), 1);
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
