//! FantasyMapCraft `text` (layer 4, rank 40): names on the map (HP-07; N-W-13, N-S-11). Fonts
//! come in as bytes; text is shaped, laid out at a point or along a curve, and leaves the crate as
//! glyph polygons on the grid, the same bits on every target (architecture §10.4 Q5; plan E5.4).
//!
//! - [`Face`], [`FontSet`]: faces parsed from bytes, and a style's fallback chain;
//! - [`layout`]: one label: its lines shaped (bidi runs, a face per grapheme, HarfRust), placed at
//!   an [`Anchor::Point`] or [`Anchor::RotatedPoint`], or along an [`Anchor::Curve`] cluster by cluster, each cluster rigid and
//!   never split, with its glyph outlines, footprint and halo on the grid;
//! - [`LayoutWarning`]: what the user must be told (missing glyphs, a curve too tight, overflow,
//!   a flip), never dropped (rule 15); [`TextError`]: why there is no layout;
//! - [`TextStyle`], [`TextBudget`]: every setting and bound, checked before work.
//!
//! Pure functions of their inputs: no document, no commands, no I/O, no font discovery (TE2 and
//! TE3 bring labels into `derive` and the commands). Arithmetic after shaping is IEEE
//! `+ − × ÷ sqrt` in a fixed order, with `base::canon` trigonometry for point turns; shaping and outlines are in font units, which are the font's
//! own integers.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod curve;
mod error;
mod font;
mod layout;
mod outline;
mod shape;

use fantasymapcraft_base::Mu;
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};

pub use error::{LayoutWarning, TextError};
pub use font::{Face, FontSet, MAX_FACES, MAX_FONT_BYTES};
pub use layout::layout;
pub use outline::MAX_OUTLINE_ELEMENTS;

/// The smallest and largest em size, in map units.
pub const MIN_SIZE_MU: f64 = 0.01;
pub const MAX_SIZE_MU: f64 = 10_000.0;
/// Letter spacing, in ems added after each cluster.
pub const MIN_TRACKING: f64 = -0.5;
pub const MAX_TRACKING: f64 = 2.0;
/// Baseline to baseline, in ems.
pub const MIN_LEADING: f64 = 0.5;
pub const MAX_LEADING: f64 = 4.0;
/// The most letters are thickened, in ems.
pub const MAX_WEIGHT: f64 = 0.2;
/// The widest halo, in ems.
pub const MAX_HALO: f64 = 0.5;
/// How far a label may sit off its curve, in ems either side.
pub const MAX_OFFSET: f64 = 8.0;
/// The bound on a curve (HP-07 §3.3's τ), in ems: every cluster's baseline lies within it of the
/// curve, or the layout reports [`LayoutWarning::TooTight`].
pub const BOUND_EM: f64 = 0.1;
/// The tightest radius of curvature a cluster may sit on without a warning, in ems: tighter, and
/// letters' tops crowd or splay by more than half their height.
pub const MIN_RADIUS_EM: f64 = 1.5;

/// Ceilings of [`TextBudget`]'s fields, whatever a caller sets.
pub const MAX_TEXT_BYTES: usize = 1 << 14;
pub const MAX_LINES: usize = 256;
pub const MAX_CLUSTERS: usize = 1 << 13;
pub const MAX_CURVE_POINTS: usize = 1 << 16;

/// Where each line sits along its anchor: from the anchor's start, centred on it, or ending at
/// it. At a point, the start is the left for every script; along a curve, the curve's start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    Centre,
    End,
}

/// How a label's text is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    /// The em size in map units (labels scale with the map; HP-07 D-s).
    pub size: Mu,
    /// Letter spacing in ems after each cluster (not inside scripts whose letters join).
    pub tracking: f64,
    /// Baseline to baseline, in ems.
    pub leading: f64,
    pub align: Align,
    /// How much thicker than their face's the letters' strokes are, in ems; 0 as the face draws them.
    pub weight: f64,
    /// Halo width in ems; 0 for none.
    pub halo: f64,
}

impl TextStyle {
    /// Each setting within its range, or the refusal naming it.
    pub fn check(&self) -> Result<(), TextError> {
        error::within("size", self.size.0, MIN_SIZE_MU, MAX_SIZE_MU)?;
        error::within("tracking", self.tracking, MIN_TRACKING, MAX_TRACKING)?;
        error::within("leading", self.leading, MIN_LEADING, MAX_LEADING)?;
        error::within("weight", self.weight, 0.0, MAX_WEIGHT)?;
        error::within("halo", self.halo, 0.0, MAX_HALO)?;
        Ok(())
    }
}

impl Default for TextStyle {
    fn default() -> Self {
        Self { size: Mu(10.0), tracking: 0.0, leading: 1.2, align: Align::Centre, weight: 0.0, halo: 0.0 }
    }
}

/// What a label is laid out on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Anchor<'a> {
    /// Straight lines, the block centred on the point vertically and placed by [`Align`].
    Point(GridPoint),
    /// A point block rotated clockwise about `pivot`, in turns. `point` includes its offset.
    RotatedPoint { point: GridPoint, pivot: GridPoint, turns: f64 },
    /// Along a polyline (a curve flattened on the grid; callers flatten with `geom`), the first
    /// line on it raised by `offset` ems and later lines below. A curve that runs right to left is
    /// followed the other way, so the label reads upright ([`LayoutWarning::Flipped`]); with `flip` one
    /// that runs left to right is, so the label reads the other way, upside down.
    Curve { points: &'a [GridPoint], offset: f64, flip: bool },
}

/// The bounds a call is checked against before it does any work. Every count is clamped to the
/// crate's ceilings ([`MAX_TEXT_BYTES`], [`MAX_LINES`], [`MAX_CLUSTERS`], [`MAX_CURVE_POINTS`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextBudget {
    /// Most bytes of text in one label.
    pub max_text_bytes: usize,
    /// Most lines in one label.
    pub max_lines: usize,
    /// Most clusters in one label, counted after shaping (and four glyphs per cluster on average).
    pub max_clusters: usize,
    /// Most points in a label's curve.
    pub max_curve_points: usize,
    /// How closely flattened glyph curves follow the font's, in ems.
    pub tolerance_em: f64,
    /// The booleans that resolve each glyph, the footprint and the halo.
    pub boolean: BooleanBudget,
}

impl Default for TextBudget {
    fn default() -> Self {
        Self { max_text_bytes: 1024, max_lines: 16, max_clusters: 512, max_curve_points: 4096, tolerance_em: 0.004, boolean: BooleanBudget::default() }
    }
}

/// The finest and coarsest flattening tolerance, in ems.
pub const MIN_TOLERANCE_EM: f64 = 0.0005;
pub const MAX_TOLERANCE_EM: f64 = 0.1;

impl TextBudget {
    pub(crate) fn text_bytes(&self) -> usize {
        self.max_text_bytes.min(MAX_TEXT_BYTES)
    }
    pub(crate) fn lines(&self) -> usize {
        self.max_lines.min(MAX_LINES)
    }
    pub(crate) fn clusters(&self) -> usize {
        self.max_clusters.min(MAX_CLUSTERS)
    }
    pub(crate) fn curve_points(&self) -> usize {
        self.max_curve_points.min(MAX_CURVE_POINTS)
    }
}

/// One cluster as placed: the unit that never splits, drawn rigidly by one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedCluster {
    /// Which line of the label (0 first).
    pub line: usize,
    /// Bytes of the label's text it draws.
    pub text: std::ops::Range<usize>,
    /// Its run is right to left.
    pub rtl: bool,
    /// Index of its face in the set.
    pub face: usize,
    /// Its glyphs, indices into [`Layout::glyphs`].
    pub glyphs: std::ops::Range<usize>,
    /// Where its baseline starts (its left as it reads upright) and ends, in map units: the frame
    /// every glyph of the cluster is placed by.
    pub start: [f64; 2],
    pub end: [f64; 2],
    /// Its advance along the baseline, tracking included, in map units.
    pub advance: Mu,
    /// A glyph of it is the face's missing glyph.
    pub missing: bool,
}

/// One glyph, its outline on the grid.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedGlyph {
    /// Index into [`Layout::clusters`].
    pub cluster: usize,
    pub face: usize,
    /// The face's glyph id (0 is its missing glyph).
    pub id: u32,
    pub outline: MultiPolygon,
}

/// A label laid out. Derived, never stored: the same inputs give the same layout, bit for bit.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// Clusters line by line, each line left to right as it reads upright.
    pub clusters: Vec<PlacedCluster>,
    pub glyphs: Vec<PlacedGlyph>,
    /// Every glyph's outline together.
    pub ink: MultiPolygon,
    /// The label's footprint: a box per cluster in its frame (ascender to descender over its
    /// advance, widened to any ink that reaches past them, grown by the weight and the halo), for collisions and
    /// knock-outs. It holds the halo and the ink.
    pub footprint: MultiPolygon,
    /// The footprint's bounds (none for a label that draws nothing).
    pub bounds: Option<GridRect>,
    /// The halo: the ink grown by the style's halo width (none without one).
    pub halo: Option<MultiPolygon>,
    /// The bound every cluster's baseline keeps to its curve (BOUND_EM of the size).
    pub bound: Mu,
    pub warnings: Vec<LayoutWarning>,
}
