//! Geometría y selección independientes del sistema gráfico y del motor OCR.

mod detect;
mod lines;
mod selection;
pub use detect::{Entity, identify};
pub use selection::{CopyFormat, Selection};

use std::collections::HashMap;
use std::ops::RangeInclusive;

pub type Point = (f64, f64);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn between((x, y): Point, (u, v): Point) -> Self {
        Self {
            x: x.min(u),
            y: y.min(v),
            w: (x - u).abs(),
            h: (y - v).abs(),
        }
    }

    pub fn center(self) -> Point {
        (self.x + self.w / 2., self.y + self.h / 2.)
    }

    pub fn contains(self, (x, y): Point) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }

    fn distance(self, (x, y): Point) -> f64 {
        let dx = x - x.clamp(self.x, self.x + self.w);
        let dy = y - y.clamp(self.y, self.y + self.h);
        dx * dx + 4. * dy * dy
    }

    fn union(self, other: Self) -> Self {
        Self::between(
            (self.x.min(other.x), self.y.min(other.y)),
            (
                (self.x + self.w).max(other.x + other.w),
                (self.y + self.h).max(other.y + other.h),
            ),
        )
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Transform {
    pub origin: Point,
    pub scale: f64,
}

impl Transform {
    /// Centra la captura en el área disponible, incluidas las bandas laterales.
    pub fn fit((w, h): Point, (width, height): Point) -> Self {
        let scale = (width / w).min(height / h);
        Self {
            origin: ((width - w * scale) / 2., (height - h * scale) / 2.),
            scale,
        }
    }

    pub fn inverse(self, (x, y): Point) -> Point {
        (
            (x - self.origin.0) / self.scale,
            (y - self.origin.1) / self.scale,
        )
    }

    pub fn map(self, rect: Rect) -> Rect {
        Rect {
            x: self.origin.0 + rect.x * self.scale,
            y: self.origin.1 + rect.y * self.scale,
            w: rect.w * self.scale,
            h: rect.h * self.scale,
        }
    }
}

/// Identificadores en orden de lectura. Las palabras descartadas dejan huecos.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Path {
    pub block: usize,
    pub paragraph: usize,
    pub line: usize,
    pub word: usize,
}

/// Unidad seleccionable mínima: grafema o palabra si faltan cajas fiables.
#[derive(Debug, Clone)]
pub struct Unit {
    pub path: Path,
    pub bounds: Rect,
    pub text: String,
    pub confidence: f32,
    pub spaces_before: usize,
}

#[derive(Default)]
pub struct Document {
    units: Vec<Unit>,
    rows: HashMap<i32, Vec<usize>>,
    runs: Vec<lines::Run>,
}

const BAND: f64 = 24.;

impl Document {
    /// La posición en el vector identifica cada unidad durante toda la sesión.
    pub fn new(units: Vec<Unit>) -> Self {
        let mut rows = HashMap::<_, Vec<_>>::new();
        for (i, unit) in units.iter().enumerate() {
            let r = unit.bounds;
            for row in (r.y / BAND).floor() as i32..=((r.y + r.h) / BAND).floor() as i32 {
                rows.entry(row).or_default().push(i);
            }
        }
        let runs = lines::runs(&units);
        Self { units, rows, runs }
    }

    pub fn units(&self) -> &[Unit] {
        &self.units
    }

    pub fn hit(&self, point: Point, margin: f64) -> Option<usize> {
        let first = ((point.1 - margin) / BAND).floor() as i32;
        let last = ((point.1 + margin) / BAND).floor() as i32;
        (first..=last)
            .filter_map(|row| self.rows.get(&row))
            .flatten()
            .copied()
            .map(|i| (i, self.units[i].bounds.distance(point)))
            .filter(|(_, d)| *d <= margin * margin)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    pub fn group(&self, index: usize, line: bool) -> Selection {
        let Some(unit) = self.units.get(index) else {
            return Selection::default();
        };
        let matches = |item: &Unit| {
            if line {
                item.path.line == unit.path.line
            } else {
                item.path.word == unit.path.word
            }
        };
        let start = self.units[..index]
            .iter()
            .rposition(|u| !matches(u))
            .map_or(0, |i| i + 1);
        let count = self.units[index..]
            .iter()
            .take_while(|u| matches(u))
            .count();
        Selection::range(start, index + count - 1)
    }

    pub fn adjacent(&self, index: usize, down: bool) -> Option<usize> {
        let unit = self.units.get(index)?;
        let line = unit
            .path
            .line
            .checked_add_signed(if down { 1 } else { -1 })?;
        let x = unit.bounds.center().0;
        self.units
            .iter()
            .enumerate()
            .filter(|(_, u)| u.path.line == line && u.path.block == unit.path.block)
            .min_by_key(|(_, u)| (u.bounds.center().0 - x).abs() as u64)
            .map(|(i, _)| i)
    }

    pub fn search(&self, query: &str) -> Vec<Selection> {
        if query.is_empty() {
            return vec![];
        }
        let mut text = String::new();
        let mut offsets = Vec::new();
        for (i, u) in self.units.iter().enumerate() {
            if i > 0 && u.path.word != self.units[i - 1].path.word {
                text.push(' ');
            }
            offsets.push(text.len());
            text.push_str(&u.text.to_lowercase());
        }
        text.match_indices(&query.to_lowercase())
            .map(|(start, m)| {
                let at = |byte| offsets.partition_point(|&n| n <= byte).saturating_sub(1);
                Selection::range(at(start), at(start + m.len() - 1))
            })
            .collect()
    }

    pub fn all(&self) -> Selection {
        self.units
            .len()
            .checked_sub(1)
            .map_or_else(Selection::default, |last| Selection::range(0, last))
    }

    fn range(&self, a: usize, b: usize) -> RangeInclusive<usize> {
        a.min(b)..=a.max(b).min(self.units.len().saturating_sub(1))
    }
}
