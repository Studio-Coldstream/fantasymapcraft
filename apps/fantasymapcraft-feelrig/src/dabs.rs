//! The raster brush's dab walker: round dabs along a stroke's chain, every `spacing × diameter`.
//!
//! Adapted from storytold/photocraft 0dfd74d, `crates/paint/src/dynamics.rs` (`PathWalker`'s
//! distance spacing: the carried distance to the next dab across segments, the step read from the
//! diameter where the dab falls, a least step and a cap per segment and per stroke; MIT OR
//! Apache-2.0, notices in `third_party/photocraft/`). Changed: the path is a chain of `brush`
//! vertices with a radius and pressure each, interpolated along the segment, instead of pointer
//! samples; no airbrush, speed spacing, pixel grid or direction; the walker is cloned to walk a
//! provisional tail without moving.
//!
//! **The same dabs for any batching.** The walker is fed only vertices that no longer change (the
//! chain's stable vertices, each once, in order); its state is a function of those alone. The
//! provisional tail is walked by a clone that is then dropped.

use fantasymapcraft_base::QUANTA_PER_MU;
use fantasymapcraft_brush::ChainVertex;

/// The least distance between two dabs, in texels.
pub const MIN_STEP: f64 = 0.25;
/// The most dabs one segment gives.
pub const MAX_DABS_PER_SEGMENT: usize = 1 << 16;
/// The most dabs one stroke gives; later ones are not drawn, and the rig says so.
pub const MAX_DABS_PER_STROKE: u64 = 1 << 21;

/// A dab, in texels of the raster canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dab {
    pub x: f64,
    pub y: f64,
    pub radius: f64,
    /// The stored pressure where it falls, 0 to 1 (before the mouse's out-taper, which narrows the
    /// radius instead).
    pub pressure: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Point {
    x: f64,
    y: f64,
    r: f64,
    p: f64,
}

/// A chain vertex in texels, at `texels_per_mu`.
fn point(v: &ChainVertex, texels_per_mu: f64) -> Point {
    let k = texels_per_mu / QUANTA_PER_MU as f64;
    Point { x: v.pos.x as f64 * k, y: v.pos.y as f64 * k, r: v.radius * k, p: v.pressure }
}

/// The walker (see the [module](self) docs).
#[derive(Clone, Debug)]
pub struct DabWalker {
    spacing: f64,
    texels_per_mu: f64,
    last: Option<Point>,
    /// The distance from `last` to the next dab.
    next_at: f64,
    count: u64,
    /// Whether the stroke's cap stopped a dab.
    capped: bool,
}

impl DabWalker {
    /// A walker placing dabs every `spacing` diameters on a canvas of `texels_per_mu`.
    pub fn new(spacing: f64, texels_per_mu: f64) -> DabWalker {
        DabWalker { spacing, texels_per_mu, last: None, next_at: 0.0, count: 0, capped: false }
    }

    /// The dabs given so far.
    pub fn count(&self) -> u64 {
        self.count
    }

    /// Whether [`MAX_DABS_PER_STROKE`] stopped a dab.
    pub fn capped(&self) -> bool {
        self.capped
    }

    fn step(&self, p: &Point) -> f64 {
        (2.0 * p.r * self.spacing).max(MIN_STEP)
    }

    fn emit(&mut self, p: Point, out: &mut Vec<Dab>) {
        if self.count >= MAX_DABS_PER_STROKE {
            self.capped = true;
            return;
        }
        self.count += 1;
        out.push(Dab { x: p.x, y: p.y, radius: p.r, pressure: p.p });
    }

    /// Walks on to vertex `v`, adding the dabs on the way to `out`. The first vertex is a dab.
    pub fn push(&mut self, v: &ChainVertex, out: &mut Vec<Dab>) {
        let p = point(v, self.texels_per_mu);
        let Some(a) = self.last else {
            self.emit(p, out);
            self.next_at = self.step(&p);
            self.last = Some(p);
            return;
        };
        let (dx, dy) = (p.x - a.x, p.y - a.y);
        let len = (dx * dx + dy * dy).sqrt();
        if len > 1e-9 && len.is_finite() {
            let mut emitted = 0;
            while self.next_at <= len && emitted < MAX_DABS_PER_SEGMENT {
                let t = (self.next_at / len).min(1.0);
                let q = Point { x: a.x + dx * t, y: a.y + dy * t, r: a.r + (p.r - a.r) * t, p: a.p + (p.p - a.p) * t };
                self.emit(q, out);
                self.next_at += self.step(&q);
                emitted += 1;
            }
            // Cut short by the cap: spacing starts again at the segment's end.
            self.next_at = if self.next_at <= len { self.step(&p) } else { self.next_at - len };
        }
        self.last = Some(p);
    }
}
