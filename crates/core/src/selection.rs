use super::{Document, Rect, Unit};
use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CopyFormat {
    Raw,
    #[default]
    Smart,
    SingleLine,
    Code,
    Table,
}

#[derive(Clone, Default, Debug, PartialEq)]
pub enum Selection {
    #[default]
    Empty,
    Range {
        anchor: usize,
        focus: usize,
    },
    Rectangle(Rect),
}

impl Selection {
    pub fn range(anchor: usize, focus: usize) -> Self {
        Self::Range { anchor, focus }
    }

    pub fn focus(&self) -> Option<usize> {
        if let Self::Range { focus, .. } = *self {
            Some(focus)
        } else {
            None
        }
    }

    pub fn extend(&self, to: usize) -> Self {
        if let Self::Range { anchor, .. } = *self {
            Self::range(anchor, to)
        } else {
            Self::range(to, to)
        }
    }

    pub fn iter<'a>(&self, doc: &'a Document) -> impl Iterator<Item = &'a Unit> {
        let (slice, rect) = match *self {
            Self::Empty => (&[][..], None),
            Self::Range { anchor, focus } => (
                doc.units.get(doc.range(anchor, focus)).unwrap_or_default(),
                None,
            ),
            Self::Rectangle(r) => (&doc.units[..], Some(r)),
        };
        slice
            .iter()
            .filter(move |u| rect.is_none_or(|r| r.contains(u.bounds.center())))
    }

    pub fn text(&self, doc: &Document, format: CopyFormat) -> String {
        let mut text = String::new();
        let mut previous: Option<&Unit> = None;
        let mut left = f64::INFINITY;
        let mut pitch = 1.;
        if matches!(format, CopyFormat::Code | CopyFormat::Table) {
            let mut widths: Vec<_> = self
                .iter(doc)
                .map(|u| {
                    left = left.min(u.bounds.x);
                    u.bounds.w / u.text.graphemes(true).count().max(1) as f64
                })
                .collect();
            // En una terminal la distancia entre centros estima mejor el avance
            // de la fuente que la anchura de tinta de cada glifo.
            let advances: Vec<_> = self
                .iter(doc)
                .zip(self.iter(doc).skip(1))
                .filter(|(a, b)| a.path.word == b.path.word)
                .map(|(a, b)| b.bounds.center().0 - a.bounds.center().0)
                .filter(|step| *step > 0.)
                .collect();
            if advances.len() >= 4 {
                widths = advances;
            }
            if !widths.is_empty() {
                let mid = widths.len() / 2;
                pitch = widths.select_nth_unstable_by(mid, f64::total_cmp).1.max(1.);
            }
        }
        let mut line_start = 0;
        let mut fenced = false;
        let mut line_y = None;
        let mut spacing = None;
        for unit in self.iter(doc) {
            let new_line = previous.is_none_or(|p| p.path.line != unit.path.line);
            if let Some(p) = previous {
                if new_line {
                    let line = text[line_start..].trim_start();
                    let fence = line.starts_with("```");
                    if fence {
                        fenced = !fenced;
                    }
                    let join = format == CopyFormat::SingleLine
                        || (format == CopyFormat::Smart
                            && !fenced
                            && !fence
                            && !technical(line)
                            && p.path.block == unit.path.block
                            && p.path.paragraph == unit.path.paragraph
                            && !p.text.ends_with(['.', '!', '?', ':', ';', '-'])
                            && unit.text.starts_with(char::is_lowercase));
                    text.push(if join { ' ' } else { '\n' });
                    if fenced
                        && !fence
                        && matches!(format, CopyFormat::Smart | CopyFormat::Code)
                        && let Some(y) = line_y
                    {
                        let pitch = spacing.get_or_insert_with(|| line_spacing(self.iter(doc)));
                        let delta = unit.bounds.center().1 - y;
                        if (1.7..2.3).contains(&(delta / *pitch)) {
                            text.push('\n');
                        }
                    }
                    line_start = text.len();
                } else if p.path.word != unit.path.word {
                    let gap = unit.bounds.x - p.bounds.x - p.bounds.w;
                    match format {
                        CopyFormat::Table if gap > 1.8 * pitch => text.push('\t'),
                        CopyFormat::Code => {
                            let cells = if p.text.graphemes(true).count() == 1
                                && unit.text.graphemes(true).count() == 1
                            {
                                (unit.bounds.center().0 - p.bounds.center().0) / pitch - 1.
                            } else {
                                gap / pitch
                            };
                            spaces(&mut text, (cells.round() as usize).max(unit.spaces_before))
                        }
                        CopyFormat::Raw => spaces(&mut text, unit.spaces_before),
                        _ if unit.spaces_before > 0 => text.push(' '),
                        _ => (),
                    }
                }
            }
            if new_line {
                line_y = Some(unit.bounds.center().1);
            }
            if new_line && format == CopyFormat::Code {
                spaces(&mut text, ((unit.bounds.x - left) / pitch).round() as usize);
            }
            text.push_str(&unit.text);
            previous = Some(unit);
        }
        text
    }
}

// Un comentario o una tubería no deben absorber el siguiente comando aunque
// la selección empiece en medio del bloque y falte el delimitador Markdown.
fn technical(line: &str) -> bool {
    line.starts_with('#')
        || line.contains(" | ")
        || line.contains(" > ")
        || line.contains(" << ")
        || line.ends_with('\\')
}

fn line_spacing<'a>(units: impl Iterator<Item = &'a Unit>) -> f64 {
    let mut previous = None;
    let mut steps = Vec::new();
    for u in units {
        if previous.is_some_and(|(line, _)| line == u.path.line) {
            continue;
        }
        let y = u.bounds.center().1;
        if let Some((_, last)) = previous.replace((u.path.line, y))
            && y > last
        {
            steps.push(y - last);
        }
    }
    let mid = steps.len() / 2;
    if steps.len() < 4 {
        return f64::INFINITY;
    }
    *steps.select_nth_unstable_by(mid, f64::total_cmp).1
}

fn spaces(text: &mut String, n: usize) {
    text.extend(std::iter::repeat_n(' ', n.min(1024)));
}
