//! The chain (CONCEPT §2.2, §2.3): the flattened spine with the brush's radius and outputs at
//! every point. Its segments are the tapered capsules whose union is the stroke's body.
//!
//! **Lengths.** Every recipe length in pixels (size, end taper) is converted once with the
//! ribbon's `draw_scale` (`Length::to_mu`): a pixel length is fixed on the map when the stroke
//! starts. Nothing here reads a per-sample view scale, so zooming during a stroke never changes
//! its width, and a restyle later reproduces the body from the stored knots alone.
//!
//! **The radius at a point** is `½ · size · size_scale · max(min_size_ratio, S · T)`, where
//! `size_scale` is the stroke's override (1 when absent), `S` the dynamics' `Size` output and `T`
//! the end taper.
//!
//! **The end taper** is applied to the *current* end of the chain, so a growing stroke always ends
//! tapered: with `d` the distance from the end along the stroke (the difference of the stored
//! material coordinate `u`, so it does not depend on how the spine was flattened) and `ℓ` the
//! recipe's `end_taper.length`, `T = d ÷ ℓ` for `d < ℓ` and 1 otherwise. The taper never takes the
//! stroke below the recipe's smallest size (`size × min_size_ratio`, the thinnest part the recipe
//! allows, on which the lattice pitch rests).
//!
//! **The caller's out-taper** ([`OutTaper`]) is the Hand's taper for mouse and touch strokes, whose
//! knots keep their untapered pressure: within its length of the current end, the pressure read by
//! the dynamics is multiplied by the caller's factor for the distance from the end.
//!
//! **Provisional segments.** A segment can still change while the stroke grows if it lies in the
//! spine's provisional last span or within a taper's length of the current end. The others are
//! [`Chain::stable_segments`], always a prefix of the chain.

use fantasymapcraft_base::{Mu, QUANTA_PER_MU, canon};
use fantasymapcraft_brush_model::recipe::Nib;
use fantasymapcraft_brush_model::{BrushModelError, Overrides, Recipe};
use fantasymapcraft_geom::GridPoint;

use crate::dynamics::{Dynamics, Inputs};
use crate::spine::{Spine, SpinePoint};
use crate::{BrushError, TaperedSeg};

/// The pointer speed, in screen pixels per second at the ribbon's draw scale, that the `Speed`
/// input reads as 1; slower speeds are their fraction of it.
pub const SPEED_FULL_PX_PER_S: f64 = 4096.0;

/// A point of the chain: the spine point, the brush's outputs there and the nib's radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChainVertex {
    pub pos: GridPoint,
    /// The material coordinate, in quanta.
    pub u: f64,
    /// Milliseconds since the ribbon's first knot.
    pub t_ms: f64,
    /// The stored pressure, 0 to 1, before any out-taper.
    pub pressure: f64,
    /// Pointer speed in quanta per second.
    pub speed: f64,
    /// The size as a fraction of the brush's size, after the taper: `max(min_size_ratio, S · T)`.
    pub size: f64,
    /// The dynamics' `Load` output, 0 to 1.
    pub load: f64,
    /// The dynamics' `Roughness` output, 0 to 1.
    pub roughness: f64,
    /// The nib's radius in quanta.
    pub radius: f64,
}

/// A stroke's chain. One vertex is a tap: a disc.
#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    pub vertices: Vec<ChainVertex>,
    /// How many leading segments no longer change as the stroke grows; the rest are provisional.
    pub stable_segments: usize,
}

/// A segment of a chain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    /// The tapered capsule, in quanta.
    pub capsule: TaperedSeg,
    /// The material coordinate at its two ends, in quanta.
    pub u: [f64; 2],
    /// Whether it can still change as the stroke grows.
    pub provisional: bool,
}

impl Chain {
    /// The segments in order: later segments win ties for the deepest pass (CONCEPT B.6).
    pub fn segments(&self) -> impl Iterator<Item = Segment> + '_ {
        self.vertices.windows(2).enumerate().filter_map(|(i, w)| {
            let [a, b] = *w else { return None };
            let capsule = TaperedSeg { a: [a.pos.x as f64, a.pos.y as f64], b: [b.pos.x as f64, b.pos.y as f64], r0: a.radius, r1: b.radius };
            Some(Segment { capsule, u: [a.u, b.u], provisional: i >= self.stable_segments })
        })
    }
}

/// The Hand's out-taper for mouse and touch strokes, applied by distance from the current end.
#[derive(Clone, Copy)]
pub struct OutTaper<'a> {
    /// How far from the end the taper reaches, in map units; beyond it the factor is 1.
    pub length: Mu,
    /// The factor on pressure, 0 to 1, at a distance from the end in map units (below `length`).
    /// It must be pure: the same distance always gives the same factor.
    pub factor: &'a dyn Fn(Mu) -> f64,
}

/// A brush recipe made ready for one ribbon: its dynamics, and its lengths fixed on the map by the
/// ribbon's draw scale.
#[derive(Clone, Debug, PartialEq)]
pub struct Evaluator {
    dynamics: Dynamics,
    tolerance: Mu,
    /// Half the brush's size, in quanta, with the stroke's size override.
    half_size: f64,
    min_size_ratio: f64,
    /// The end taper's length in quanta.
    taper: f64,
    /// The speed, in quanta per second, that the `Speed` input reads as 1.
    speed_full: f64,
}

impl Evaluator {
    /// `recipe` as it paints a ribbon drawn at `draw_scale` (map units per screen pixel at its
    /// first sample) with `overrides`, on a map whose smallest feature is `min_feature`.
    ///
    /// Refused before anything is evaluated: a recipe, override or draw scale that is not valid; an
    /// elliptical nib ([`BrushError::UnsupportedNib`]); a dynamics map with an input or output
    /// that is not built yet; a `min_feature` that is not a finite, non-negative number.
    pub fn new(recipe: &Recipe, draw_scale: f64, overrides: &Overrides, min_feature: Mu) -> Result<Self, BrushError> {
        recipe.validate()?;
        if !matches!(recipe.body.nib, Nib::Round) {
            return Err(BrushError::UnsupportedNib);
        }
        let dynamics = Dynamics::new(&recipe.dynamics, overrides)?;
        if !(draw_scale.is_finite() && draw_scale > 0.0) {
            return Err(BrushModelError::OutOfRange { field: "draw_scale" }.into());
        }
        if !(min_feature.0.is_finite() && min_feature.0 >= 0.0) {
            return Err(BrushError::InvalidTolerance);
        }
        let tolerance = Mu(canon::tolerance(draw_scale, min_feature.0));
        // × 1024 is exact (a power of two).
        let quanta = |mu: Mu| mu.0 * QUANTA_PER_MU as f64;
        let half_size = quanta(recipe.body.size.to_mu(draw_scale)) * overrides.size_scale.unwrap_or(1.0) * 0.5;
        let taper = quanta(recipe.body.end_taper.length.to_mu(draw_scale));
        let speed_full = quanta(Mu(SPEED_FULL_PX_PER_S * draw_scale));
        if !(tolerance.0.is_finite() && tolerance.0 > 0.0 && half_size.is_finite() && taper.is_finite() && speed_full.is_finite() && speed_full > 0.0) {
            return Err(BrushModelError::OutOfRange { field: "draw_scale" }.into());
        }
        Ok(Self { dynamics, tolerance, half_size, min_size_ratio: recipe.body.min_size_ratio, taper, speed_full })
    }

    /// The flattening tolerance τ of this stroke: `max(0.25 · draw_scale, min_feature / 4)`.
    pub fn tolerance(&self) -> Mu {
        self.tolerance
    }

    /// The brush's reference diameter on the map, in map units: its size at the ribbon's draw
    /// scale with the stroke's size override.
    pub fn reference_diameter(&self) -> Mu {
        Mu(self.half_size * 2.0 / QUANTA_PER_MU as f64)
    }

    /// The chain of `spine` as it stands: its current end is tapered. `out_taper` is the Hand's
    /// taper for mouse and touch ribbons, `None` for the others.
    ///
    /// Refused when the spine is over its point budget, or the out-taper's length is not finite and
    /// non-negative or its factor returns something that is not a number from 0 to 1.
    pub fn chain(&self, spine: &Spine, out_taper: Option<&OutTaper<'_>>) -> Result<Chain, BrushError> {
        let out_length = out_length(out_taper)?;
        let points = spine.points()?;
        let Some(end) = points.last().map(|p| p.u) else { return Ok(Chain { vertices: Vec::new(), stable_segments: 0 }) };
        let vertex = |p: &SpinePoint| self.vertex(p, end, out_taper, out_length);
        let vertices = points.iter().map(vertex).collect::<Result<Vec<_>, _>>()?;
        // A segment is stable when both its ends are in defined spans and beyond every taper.
        let reach = self.reach(out_length);
        let defined = spine.defined_points().len();
        let stable_segments = points.iter().skip(1).take(defined.saturating_sub(1)).take_while(|p| end - p.u >= reach).count();
        Ok(Chain { vertices, stable_segments })
    }

    /// How far from the current end, in quanta, a point can still change as the stroke grows: the
    /// longer of the end taper and the caller's out-taper (`out_length`, in quanta).
    pub(crate) fn reach(&self, out_length: f64) -> f64 {
        self.taper.max(out_length)
    }

    /// The chain vertex at `p` of a stroke whose current end is at material coordinate `end`.
    pub(crate) fn vertex(&self, p: &SpinePoint, end: f64, out_taper: Option<&OutTaper<'_>>, out_length: f64) -> Result<ChainVertex, BrushError> {
        let from_end = end - p.u;
        let mut pressure = p.pressure;
        if let Some(t) = out_taper
            && from_end < out_length
        {
            let f = (t.factor)(Mu(from_end / QUANTA_PER_MU as f64));
            if !(0.0..=1.0).contains(&f) {
                return Err(BrushError::BadTaper);
            }
            pressure *= f;
        }
        let out = self.dynamics.eval(Inputs { pressure, speed: (p.speed / self.speed_full).min(1.0) });
        let taper = if from_end < self.taper { from_end / self.taper } else { 1.0 };
        let size = (out.size * taper).max(self.min_size_ratio);
        Ok(ChainVertex {
            pos: p.pos,
            u: p.u,
            t_ms: p.t_ms,
            pressure: p.pressure,
            speed: p.speed,
            size,
            load: out.load,
            roughness: out.roughness,
            radius: self.half_size * size,
        })
    }
}

/// The out-taper's length in quanta, 0 without one. Refused when it is not finite and non-negative.
pub(crate) fn out_length(out_taper: Option<&OutTaper<'_>>) -> Result<f64, BrushError> {
    match out_taper {
        Some(t) if t.length.0.is_finite() && t.length.0 >= 0.0 => Ok(t.length.0 * QUANTA_PER_MU as f64),
        Some(_) => Err(BrushError::BadTaper),
        None => Ok(0.0),
    }
}
