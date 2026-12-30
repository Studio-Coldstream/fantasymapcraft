//! Glyph outlines in font units, and placed on the grid. The pen is adapted from
//! storytold/craft-libs @ 2d9d096, `crates/font-catalog/src/outline.rs` (`PathPen`), MIT OR
//! Apache-2.0; see `third_party/vendored.toml`.
//!
//! Changed from upstream: skrifa 0.50's `ScalerFont` (unhinted, in font units) in place of
//! `FontOutline`; the pen keeps the commands as numbers instead of a kurbo path, refuses a segment
//! before a move and stops at [`MAX_OUTLINE_ELEMENTS`] the same way, and a glyph it cannot draw
//! completely is unreadable as a whole (no partial outlines).
//!
//! **On the grid** (architecture §10.4 Q5, plan E5.4). Unhinted outlines in font units are the
//! font's own numbers (TrueType's are integers; CFF's fixed-point values are exact in `f32`). Each
//! control point is moved to the map by the cluster's frame with `+ − ×` only, rounded half to
//! even onto the grid, and the curves are flattened there by `geom`'s canonical flattening, so a
//! glyph's polygon is the same bits on every target before it leaves this crate.

use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_geom::{BooleanBudget, MultiPolygon, loops_from_bezpath};
use kurbo::BezPath;
use skrifa::{DrawMemory, GlyphId, PathSink};

use crate::curve::P;
use crate::error::TextError;
use crate::font::Face;

/// The most path commands one glyph may have; past it the glyph is unreadable.
pub const MAX_OUTLINE_ELEMENTS: usize = 1 << 14;
/// The most steps a curve of an outline is flattened into.
const CURVE_STEPS: u32 = 256;

/// One command of an outline, in font units, y up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum El {
    Move(f32, f32),
    Line(f32, f32),
    Quad(f32, f32, f32, f32),
    Cubic(f32, f32, f32, f32, f32, f32),
    Close,
}

struct Pen {
    els: Vec<El>,
    bad: bool,
}

impl Pen {
    fn push(&mut self, el: El) {
        if self.els.len() >= MAX_OUTLINE_ELEMENTS {
            self.bad = true;
            return;
        }
        if !matches!(el, El::Move(..)) && self.els.is_empty() {
            self.bad = true;
            return;
        }
        self.els.push(el);
    }
}

impl PathSink for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.push(El::Move(x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.push(El::Line(x, y));
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.push(El::Quad(cx0, cy0, x, y));
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.push(El::Cubic(cx0, cy0, cx1, cy1, x, y));
    }
    fn close(&mut self) {
        self.push(El::Close);
    }
}

/// The unhinted outline of `glyph` in font units; `None` when the face cannot draw it completely
/// (no outline table, a damaged program, too many commands, a value that is not finite).
pub(crate) fn outline(face: &Face, glyph: u32) -> Option<Vec<El>> {
    let scaler = face.scaler();
    let Some(outline) = scaler.outline(GlyphId::new(glyph)) else {
        // A glyph the outline table has nothing for (a space) draws nothing, and that is complete;
        // a face with no outline table at all, or a glyph past its count, cannot be drawn.
        return (scaler.outline_source().is_some() && glyph < face.font().num_glyphs()).then(Vec::new);
    };
    let mut pen = Pen { els: Vec::new(), bad: false };
    let drawn = outline.draw(DrawMemory::Scratch, &mut pen);
    let finite = pen.els.iter().all(|el| match *el {
        El::Move(x, y) | El::Line(x, y) => x.is_finite() && y.is_finite(),
        El::Quad(a, b, x, y) => [a, b, x, y].iter().all(|v| v.is_finite()),
        El::Cubic(a, b, c, d, x, y) => [a, b, c, d, x, y].iter().all(|v| v.is_finite()),
        El::Close => true,
    });
    (drawn.is_ok() && !pen.bad && finite).then_some(pen.els)
}

/// A glyph's frame on the map: font unit `(x, y)` (y up) goes to
/// `origin + along · x · scale + up · y · scale`, with `up` the left normal of `along` as the map
/// is seen (y down).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Frame {
    pub origin: P,
    pub along: P,
    pub scale: f64,
}

impl Frame {
    pub fn map(&self, x: f64, y: f64) -> P {
        let (lx, ly) = (x * self.scale, y * self.scale);
        let [ux, uy] = self.along;
        [self.origin[0] + ux * lx + uy * ly, self.origin[1] + uy * lx - ux * ly]
    }
}

/// The outline `els` placed by `frame` (its x shifted by `dx` font units, y by `dy`), as a region
/// on the grid under the non-zero rule, and the points it was flattened into before the boolean
/// resolved them (what it cost, however little survives: a glyph whose curves fold onto
/// themselves resolves to nothing). Refused before flattening when that would pass the budget.
pub(crate) fn place(
    els: &[El],
    frame: &Frame,
    dx: f64,
    dy: f64,
    tolerance: Mu,
    limits: &Limits,
    budget: &BooleanBudget,
) -> Result<(MultiPolygon, usize), TextError> {
    if els.is_empty() {
        return Ok((MultiPolygon::empty(), 0));
    }
    let pt = |x: f32, y: f32| {
        let [mx, my] = frame.map(f64::from(x) + dx, f64::from(y) + dy);
        (mx, my)
    };
    let mut path = BezPath::new();
    for el in els {
        match *el {
            El::Move(x, y) => path.move_to(pt(x, y)),
            El::Line(x, y) => path.line_to(pt(x, y)),
            El::Quad(a, b, x, y) => path.quad_to(pt(a, b), pt(x, y)),
            El::Cubic(a, b, c, d, x, y) => path.curve_to(pt(a, b), pt(c, d), pt(x, y)),
            El::Close => path.close_path(),
        }
    }
    let loops = loops_from_bezpath(&path, tolerance, CURVE_STEPS, limits, budget.max_vertices)?;
    let flattened = loops.iter().map(Vec::len).sum();
    Ok((MultiPolygon::from_loops(&loops, limits, budget)?, flattened))
}
