//! Franjas visuales independientes de la granularidad de selección y copia.
use super::{Document, Rect, Selection, Unit};
use std::ops::Range;

pub(super) struct Run {
    indices: Range<usize>,
    bounds: Rect,
}

pub(super) fn runs(units: &[Unit]) -> Vec<Run> {
    let mut result = Vec::<Run>::new();
    let mut heights = Vec::new();
    let mut start = 0;
    for line in units.chunk_by(|a, b| a.path.line == b.path.line) {
        // Un glifo diminuto (`) o una caja espuria muy alta no deben decidir
        // por sí solos dónde termina una frase.
        heights.clear();
        heights.extend(line.iter().map(|u| u.bounds.h));
        let typical = *heights
            .select_nth_unstable_by(line.len() / 2, f64::total_cmp)
            .1;
        for (offset, unit) in line.iter().enumerate() {
            let i = start + offset;
            if let Some(run) = result.last_mut() {
                let prev = units[i - 1].path;
                let a = run.bounds;
                let b = unit.bounds;
                let gap = (b.x - a.x - a.w).max(a.x - b.x - b.w);
                // Una fila OCR puede incluir controles descartados o columnas sin relación.
                if prev.block == unit.path.block
                    && prev.line == unit.path.line
                    && prev.paragraph == unit.path.paragraph
                    && prev.word.abs_diff(unit.path.word) <= 1
                    && (gap <= 1.65 * a.h.max(b.h).max(typical).min(1.15 * typical)
                        || (prev.word == unit.path.word && unit.text == "`" && gap <= 2.5 * b.w))
                {
                    run.bounds = a.union(b);
                    run.indices.end = i + 1;
                    continue;
                }
            }
            result.push(Run {
                indices: i..i + 1,
                bounds: unit.bounds,
            });
        }
        start += line.len();
    }
    result
}

impl Document {
    /// Selecciona la frase contigua bajo el puntero sin saltar huecos entre columnas.
    pub fn phrase(&self, index: usize) -> Selection {
        let i = self.runs.partition_point(|run| run.indices.end <= index);
        self.runs.get(i).map_or(Selection::Empty, |run| {
            Selection::range(run.indices.start, run.indices.end - 1)
        })
    }
}

impl Selection {
    /// Usa la misma altura para toda la frase, incluso al seleccionar solo minúsculas.
    /// Los extremos horizontales siguen los símbolos realmente seleccionados.
    pub fn highlights(&self, doc: &Document) -> impl Iterator<Item = Rect> {
        let (start, end, clip) = match *self {
            Self::Empty => (0, 0, None),
            Self::Range { anchor, focus } => {
                (anchor.min(focus), anchor.max(focus).saturating_add(1), None)
            }
            Self::Rectangle(r) => (0, doc.units.len(), Some(r)),
        };
        let first = doc.runs.partition_point(|run| run.indices.end <= start);
        doc.runs[first..]
            .iter()
            .take_while(move |run| run.indices.start < end)
            .filter_map(move |run| {
                let a = start.max(run.indices.start);
                let b = end.min(run.indices.end);
                let span = if clip.is_none() && a == run.indices.start && b == run.indices.end {
                    run.bounds
                } else {
                    doc.units[a..b]
                        .iter()
                        .map(|u| u.bounds)
                        .filter(|r| clip.is_none_or(|area| area.contains(r.center())))
                        .reduce(Rect::union)?
                };
                let pad = (run.bounds.h * 0.12).clamp(1., 3.);
                Some(Rect {
                    x: span.x,
                    y: run.bounds.y - pad,
                    w: span.w,
                    h: run.bounds.h + pad * 2.,
                })
            })
    }
}
