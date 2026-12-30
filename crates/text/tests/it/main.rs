//! Behaviour tests. The faces are craft-fonts' stand-ins (OFL-1.1, compiled in from craft-fonts
//! by its `embed` features; no font file is in this repository); every text, curve and seed here
//! is written for these tests.
mod hostile;
mod path;
mod shape;

use std::sync::{Arc, OnceLock};

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_text::{Align, Anchor, Face, FontSet, Layout, TextBudget, TextStyle, layout};

pub const Q: i64 = 1024;

/// The compiled-in bytes of a craft-fonts face.
pub fn font_bytes(family: &str, style: &str) -> &'static [u8] {
    let font = craft_fonts::LATIN_FONTS
        .iter()
        .chain(craft_fonts::FONTS)
        .find(|f| f.family == family && f.style == style)
        .unwrap_or_else(|| panic!("craft-fonts has no {family} {style}"));
    craft_fonts::embedded(font).unwrap()
}

/// The `(offset, length)` of table `tag` in a face's sfnt directory (for corrupting a copy of
/// the bytes at runtime; no damaged fixture is committed).
pub fn table_range(bytes: &[u8], tag: &[u8; 4]) -> (usize, usize) {
    let num = u16::from_be_bytes([bytes[4], bytes[5]]) as usize;
    for i in 0..num {
        let at = 12 + i * 16;
        if &bytes[at..at + 4] == tag {
            let u32_at = |o: usize| u32::from_be_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]) as usize;
            return (u32_at(at + 8), u32_at(at + 12));
        }
    }
    panic!("no {tag:?} table");
}

/// Latin (Source Serif 4), then Hebrew, Arabic and Devanagari.
pub fn fonts() -> FontSet {
    static SET: OnceLock<FontSet> = OnceLock::new();
    SET.get_or_init(|| {
        let faces = [("Source Serif 4", "Regular"), ("Noto Sans Hebrew", "Regular"), ("Noto Sans Arabic", "Regular"), ("Noto Sans Devanagari", "Regular")]
            .map(|(family, style)| Arc::new(Face::from_static(font_bytes(family, style), 0).unwrap()));
        FontSet::new(faces.into()).unwrap()
    })
    .clone()
}

pub fn style(size: f64) -> TextStyle {
    TextStyle { size: Mu(size), align: Align::Centre, ..TextStyle::default() }
}

pub fn at(text: &str, style: &TextStyle) -> Layout {
    layout(text, style, &fonts(), &Anchor::Point(GridPoint::new(0, 0)), &Limits::default(), &TextBudget::default()).unwrap()
}

pub fn along(text: &str, style: &TextStyle, points: &[GridPoint]) -> Layout {
    layout(text, style, &fonts(), &Anchor::Curve { points, offset: 0.0, flip: false }, &Limits::default(), &TextBudget::default()).unwrap()
}

/// A small deterministic stream for test inputs (SplitMix64).
pub struct Stream(u64);

impl Stream {
    pub fn new(seed: u64) -> Self {
        Stream(seed)
    }
    pub fn word(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// A number in `[lo, hi)`.
    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * ((self.word() >> 11) as f64 / (1u64 << 53) as f64)
    }
}

pub fn grid(x: f64, y: f64) -> GridPoint {
    GridPoint::new((x * Q as f64).round() as i64, (y * Q as f64).round() as i64)
}

/// An arc of `radius` map units round `(cx, cy)` from turn `from` to turn `to`, flattened finely,
/// as the map sees it (y down).
pub fn arc(cx: f64, cy: f64, radius: f64, from: f64, to: f64) -> Vec<GridPoint> {
    let n = 400;
    (0..=n)
        .map(|i| {
            let t = from + (to - from) * i as f64 / n as f64;
            let (sin, cos) = canon_sin_cos(t);
            grid(cx + radius * cos, cy + radius * sin)
        })
        .collect()
}

/// The distance from `p` to the polyline `points`, in map units.
pub fn distance_to(p: [f64; 2], points: &[GridPoint]) -> f64 {
    let mu = |g: &GridPoint| [g.x as f64 / Q as f64, g.y as f64 / Q as f64];
    points
        .windows(2)
        .map(|w| {
            let (a, b) = (mu(&w[0]), mu(&w[1]));
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len2 = dx * dx + dy * dy;
            let t = if len2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
            let (x, y) = (a[0] + t * dx - p[0], a[1] + t * dy - p[1]);
            (x * x + y * y).sqrt()
        })
        .fold(f64::INFINITY, f64::min)
}
