//! Coast treatment and water-line bounds and checked parameters (HP-02; R5 CO1b, D187).
//!
//! `pack` (layer 3) checks a look's `coast` and `water_line` tables through these constructors and
//! `region` (rank 44) derives consequences from them, so every range and relational check lives in
//! one place below both.

use fantasymapcraft_base::{Mu, QUANTA_PER_MU};

use crate::BrushModelError;

/// The farthest a water line or coast treatment line may lie from the land, in map units.
pub const MAX_WATER_DISTANCE_MU: f64 = 64.0;
/// The widest a water line may be, in map units.
pub const MAX_WATER_WIDTH_MU: f64 = 16.0;
/// How far the booleans may move a vertex when they snap a crossing, in quanta: the widest of
/// the region stack's snap tolerances.
pub const SNAP_SLACK: i64 = 8;
/// The farthest a pen may wander, in map units.
pub const MAX_WOBBLE_MU: f64 = 4.0;
/// The thinnest a treatment line may be, in map units: a quantum.
pub const MIN_PEN_WIDTH_MU: f64 = 1.0 / QUANTA_PER_MU as f64;
/// The widest a treatment line may be, in map units.
pub const MAX_PEN_WIDTH_MU: f64 = 4.0;
/// The most of a line a dry pen may leave out.
pub const MAX_BREAKS: f64 = 0.6;
/// The most ripples a treatment draws.
pub const MAX_RIPPLES: u8 = 10;
/// The most shallow bands (a wide biome's fade takes them all, so its steps do not show).
pub const MAX_BANDS: u8 = 24;
/// The most a ripple's spacing may grow from one to the next (a factor).
pub const MAX_GROWTH: f64 = 2.0;
/// The most smoothing, in map units.
pub const MAX_SMOOTHING_MU: f64 = 4.0;
/// How far a line's rounds may lie inside true circles, in map units, at full detail (HP-02's
/// `τ`; zoomed out, at least a quarter of a pixel). The same for every pen, so restyling a line
/// never moves where it runs.
pub const LINE_TOLERANCE_MU: f64 = 0.05;

fn mu(field: &'static str, v: Mu, lo_exclusive: f64, hi: f64) -> Result<f64, BrushModelError> {
    if v.0.is_finite() && v.0 > lo_exclusive && v.0 <= hi { Ok(v.0 * QUANTA_PER_MU as f64) } else { Err(BrushModelError::OutOfRange { field }) }
}

fn share(field: &'static str, v: f64, lo: f64, hi: f64) -> Result<f64, BrushModelError> {
    if v.is_finite() && (lo..=hi).contains(&v) { Ok(v) } else { Err(BrushModelError::OutOfRange { field }) }
}

/// Checked water-line distance and width, in quanta.
pub fn check_water_line(distance: Mu, width: Mu) -> Result<(f64, f64), BrushModelError> {
    let distance = mu("water_line.distance", distance, 0.0, MAX_WATER_DISTANCE_MU)?;
    let width = mu("water_line.width", width, 0.0, MAX_WATER_WIDTH_MU)?;
    Ok((distance, width))
}

/// Checked parameters of a coast treatment pen. Distances in quanta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoastPen {
    width: f64,
    swell: f64,
    wobble: f64,
    breaks: f64,
}

impl CoastPen {
    /// A pen `width` wide whose width varies by up to `swell` of itself (0 to 1), that wanders up
    /// to `wobble` to either side and leaves out about `breaks` of the line (0 to [`MAX_BREAKS`]).
    /// Refused: a width below [`MIN_PEN_WIDTH_MU`] or past [`MAX_PEN_WIDTH_MU`], a wobble below 0
    /// or past [`MAX_WOBBLE_MU`], a swell or breaks out of range, or any of them not a number.
    pub fn new(width: Mu, swell: f64, wobble: Mu, breaks: f64) -> Result<Self, BrushModelError> {
        let out = |field| Err(BrushModelError::OutOfRange { field });
        if !(width.0.is_finite() && (MIN_PEN_WIDTH_MU..=MAX_PEN_WIDTH_MU).contains(&width.0)) {
            return out("pen.width");
        }
        if !(swell.is_finite() && (0.0..=1.0).contains(&swell)) {
            return out("pen.swell");
        }
        if !(wobble.0.is_finite() && (0.0..=MAX_WOBBLE_MU).contains(&wobble.0)) {
            return out("pen.wobble");
        }
        if !(breaks.is_finite() && (0.0..=MAX_BREAKS).contains(&breaks)) {
            return out("pen.breaks");
        }
        let q = QUANTA_PER_MU as f64;
        Ok(Self { width: width.0 * q, swell, wobble: wobble.0 * q, breaks })
    }

    pub fn width(&self) -> f64 {
        self.width
    }

    pub fn swell(&self) -> f64 {
        self.swell
    }

    pub fn wobble(&self) -> f64 {
        self.wobble
    }

    pub fn breaks(&self) -> f64 {
        self.breaks
    }

    /// How far its ink may reach from the line it follows, in quanta: the wander and half the
    /// widest swell.
    pub fn reach(&self) -> f64 {
        self.wobble + self.width * (1.0 + self.swell) / 2.0
    }
}

/// Checked parameters of ripples stepping out to sea. Distances in quanta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoastRipples {
    count: u8,
    first: f64,
    spacing: f64,
    growth: f64,
    fade: f64,
    pen: CoastPen,
}

impl CoastRipples {
    /// `count` ripples (1 to [`MAX_RIPPLES`]), the first `first` from the coast, then `spacing`
    /// apart, each gap `growth` (1 to [`MAX_GROWTH`]) times the one before, the last drawn at
    /// `1 − fade` (0 to 1) of the first's opacity, all with `pen`. Refused: a value out of its
    /// range; a spacing not beyond twice the pen's reach and the grow's tolerance
    /// ([`LINE_TOLERANCE_MU`]; two ripples could touch); the last ripple past
    /// [`MAX_WATER_DISTANCE_MU`].
    pub fn new(count: u8, first: Mu, spacing: Mu, growth: f64, fade: f64, pen: CoastPen) -> Result<Self, BrushModelError> {
        if !(1..=MAX_RIPPLES).contains(&count) {
            return Err(BrushModelError::OutOfRange { field: "ripples.count" });
        }
        let first = mu("ripples.first", first, 0.0, MAX_WATER_DISTANCE_MU)?;
        let spacing = mu("ripples.spacing", spacing, 0.0, MAX_WATER_DISTANCE_MU)?;
        let growth = share("ripples.growth", growth, 1.0, MAX_GROWTH)?;
        let fade = share("ripples.fade", fade, 0.0, 1.0)?;
        if spacing <= 2.0 * pen.reach() + LINE_TOLERANCE_MU * QUANTA_PER_MU as f64 {
            return Err(BrushModelError::OutOfRange { field: "ripples.spacing" });
        }
        let out = Self { count, first, spacing, growth, fade, pen };
        if out.distances().last().is_some_and(|&d| d > MAX_WATER_DISTANCE_MU * QUANTA_PER_MU as f64) {
            return Err(BrushModelError::OutOfRange { field: "ripples.count" });
        }
        Ok(out)
    }

    pub fn count(&self) -> u8 {
        self.count
    }

    pub fn first(&self) -> f64 {
        self.first
    }

    pub fn spacing(&self) -> f64 {
        self.spacing
    }

    pub fn growth(&self) -> f64 {
        self.growth
    }

    pub fn fade(&self) -> f64 {
        self.fade
    }

    pub fn pen(&self) -> &CoastPen {
        &self.pen
    }

    /// Each ripple's distance from the coast, in quanta.
    pub fn distances(&self) -> Vec<f64> {
        let mut out = Vec::with_capacity(usize::from(self.count));
        let (mut d, mut gap) = (self.first, self.spacing);
        for _ in 0..self.count {
            out.push(d);
            d += gap;
            gap *= self.growth;
        }
        out
    }
}

/// Checked parameters of banded shallows. Distances in quanta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoastShallows {
    distance: f64,
    bands: u8,
    opacity: f64,
}

impl CoastShallows {
    /// `bands` bands (1 to [`MAX_BANDS`]) out to `distance` from the coast (at most
    /// [`MAX_WATER_DISTANCE_MU`]), `opacity` (above 0, at most 1) at the coast.
    pub fn new(distance: Mu, bands: u8, opacity: f64) -> Result<Self, BrushModelError> {
        if !(1..=MAX_BANDS).contains(&bands) {
            return Err(BrushModelError::OutOfRange { field: "shallows.bands" });
        }
        let distance = mu("shallows.distance", distance, 0.0, MAX_WATER_DISTANCE_MU)?;
        if !(opacity.is_finite() && opacity > 0.0 && opacity <= 1.0) {
            return Err(BrushModelError::OutOfRange { field: "shallows.opacity" });
        }
        Ok(Self { distance, bands, opacity })
    }

    pub fn distance(&self) -> f64 {
        self.distance
    }

    pub fn bands(&self) -> u8 {
        self.bands
    }

    pub fn opacity(&self) -> f64 {
        self.opacity
    }

    /// Each band's outer distance from the coast, in quanta, nearest first.
    pub fn distances(&self) -> Vec<f64> {
        (1..=self.bands).map(|k| self.distance * f64::from(k) / f64::from(self.bands)).collect()
    }

    /// The grow's tolerance for the shallows' areas: a sixteenth of a band, at least 16 quanta
    /// and a quarter of a pixel.
    pub fn band_tolerance(&self, px: f64) -> f64 {
        (self.distance / (f64::from(self.bands) * 16.0)).max(px / 4.0).max(16.0)
    }

    /// The opacity the stack of areas reads as in band `k` (0 nearest the coast) of `of` bands.
    pub fn target(&self, k: usize, of: usize) -> f64 {
        self.opacity * (of - k) as f64 / of as f64
    }
}

/// Checked parameters of a hatched shore. Distances in quanta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoastHatching {
    near: f64,
    far: f64,
    spacing: f64,
    jitter: f64,
    pen: CoastPen,
}

impl CoastHatching {
    /// Marks across the band from `near` to `far` from the coast, about `spacing` apart, each
    /// shortened by up to `jitter` (0 to 1) of the band's depth, drawn with `pen`. Refused: a
    /// value out of range; `far` not beyond `near` by three pen widths; a spacing less than twice
    /// the pen's reach.
    pub fn new(near: Mu, far: Mu, spacing: Mu, jitter: f64, pen: CoastPen) -> Result<Self, BrushModelError> {
        let near = mu("hatching.near", near, 0.0, MAX_WATER_DISTANCE_MU)?;
        let far = mu("hatching.far", far, 0.0, MAX_WATER_DISTANCE_MU)?;
        let spacing = mu("hatching.spacing", spacing, 0.0, MAX_WATER_DISTANCE_MU)?;
        let jitter = share("hatching.jitter", jitter, 0.0, 1.0)?;
        if far <= near + 3.0 * pen.width() {
            return Err(BrushModelError::OutOfRange { field: "hatching.far" });
        }
        if spacing <= 2.0 * pen.reach() {
            return Err(BrushModelError::OutOfRange { field: "hatching.spacing" });
        }
        Ok(Self { near, far, spacing, jitter, pen })
    }

    pub fn near(&self) -> f64 {
        self.near
    }

    pub fn far(&self) -> f64 {
        self.far
    }

    pub fn spacing(&self) -> f64 {
        self.spacing
    }

    pub fn jitter(&self) -> f64 {
        self.jitter
    }

    pub fn pen(&self) -> &CoastPen {
        &self.pen
    }
}

/// Checked parameters of a whole coast treatment (without a map seed). Distances in quanta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoastParams {
    smoothing: f64,
    ripples: Option<CoastRipples>,
    shallows: Option<CoastShallows>,
    hatching: Option<CoastHatching>,
}

impl CoastParams {
    /// The treatment of `ripples`, `shallows` and `hatching` (at least one), following the coast
    /// smoothed within `smoothing` (0 to [`MAX_SMOOTHING_MU`]). Refused: nothing to draw; a
    /// smoothing out of range; a line whose pen's reach and the smoothing would reach the coast;
    /// a first shallow band no wider than the smoothing and its grow's rounds.
    pub fn new(
        smoothing: Mu,
        ripples: Option<CoastRipples>,
        shallows: Option<CoastShallows>,
        hatching: Option<CoastHatching>,
    ) -> Result<Self, BrushModelError> {
        if ripples.is_none() && shallows.is_none() && hatching.is_none() {
            return Err(BrushModelError::OutOfRange { field: "treatment" });
        }
        if !(smoothing.0.is_finite() && (0.0..=MAX_SMOOTHING_MU).contains(&smoothing.0)) {
            return Err(BrushModelError::OutOfRange { field: "treatment.smoothing" });
        }
        let smoothing = smoothing.0 * QUANTA_PER_MU as f64;
        let clear = |d: f64, pen: &CoastPen| d > pen.reach() + smoothing + pen.width() + SNAP_SLACK as f64;
        if ripples.is_some_and(|r| !clear(r.first, &r.pen)) {
            return Err(BrushModelError::OutOfRange { field: "ripples.first" });
        }
        if hatching.is_some_and(|h| !clear(h.near, &h.pen)) {
            return Err(BrushModelError::OutOfRange { field: "hatching.near" });
        }
        if shallows.is_some_and(|s| s.distance / f64::from(s.bands) <= smoothing + s.band_tolerance(0.0) + SNAP_SLACK as f64) {
            return Err(BrushModelError::OutOfRange { field: "shallows.distance" });
        }
        Ok(Self { smoothing, ripples, shallows, hatching })
    }

    pub fn smoothing(&self) -> f64 {
        self.smoothing
    }

    pub fn ripples(&self) -> Option<&CoastRipples> {
        self.ripples.as_ref()
    }

    pub fn shallows(&self) -> Option<&CoastShallows> {
        self.shallows.as_ref()
    }

    pub fn hatching(&self) -> Option<&CoastHatching> {
        self.hatching.as_ref()
    }

    /// How far anything it draws reaches from the coast, in whole quanta: the farthest line and
    /// its pen's reach, the smoothing and [`SNAP_SLACK`].
    pub fn reach(&self) -> i64 {
        let ripples = self.ripples.map_or(0.0, |r| r.distances().last().copied().unwrap_or(0.0) + r.pen.reach());
        let shallows = self.shallows.map_or(0.0, |s| s.distance);
        let hatching = self.hatching.map_or(0.0, |h| h.far + h.pen.reach());
        (ripples.max(shallows).max(hatching) + self.smoothing).ceil() as i64 + SNAP_SLACK
    }
}
