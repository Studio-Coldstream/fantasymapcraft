//! The hand kit (R4 plan §3.2): what every symbol of a theme shares, so a look reads as one
//! family, and the primitives generators draw with.
//!
//! A [`Hand`] is a theme's drawing character as numbers: the pen's weight, how much its width
//! swells and thins, how far it strays from its path, how it tapers, the hatching's lean and
//! spacing, the stipple's density, where the light comes from (the upper left) and the view. The
//! primitives take a hand and a generator's seeded [`Stream`](crate::rng::Stream), and return
//! canonical `geom` regions in a symbol's box:
//!
//! - [`pen::pen_line`]: a pen line that thickens and thins along a path, tapering at its ends;
//! - [`hatch::hatch`]: clusters of short strokes along a guide line, down its fall line;
//! - [`stipple::stipple`]: seeded Poisson-disc dots inside a region;
//! - [`crown::crown`]: a scalloped crown, the union of discs through `geom::boolean`, and
//!   [`crown::shade`], its crescents of shade away from the light;
//! - [`ridge::ridgeline`]: a ridgeline by midpoint displacement;
//! - [`roof::hip_roof`]: a hip roof's faces and lines from a rectangular footprint;
//! - [`ring::ring`]: a ring drawn with the pen, with gaps.
//!
//! **Arithmetic** (R4 plan §3.2, CONCEPT B.6): only `+ − × ÷ √`, `floor` and `ceil`, angles
//! through `base::canon::canon_sin_cos` (in turns), curves and discs through `geom`'s canonical
//! flattening, points rounded to the grid by `base::canon::to_grid` and regions through `geom`'s
//! integer booleans, so a hand draws the same bytes on every target. No platform trigonometry,
//! exponentials or powers: `packtool/it::scan` fails on any in this folder or `src/gen/`.
//!
//! Coordinates are grid quanta (1/1024 map unit), `x` right and `y` down, as in a symbol's box.

pub mod crown;
pub mod hatch;
pub mod pen;
pub mod ridge;
pub mod ring;
pub mod roof;
pub mod stipple;

use std::fmt;

use fantasymapcraft_base::canon::{canon_sin_cos, to_grid};
use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GeomError, GridPoint, MultiPolygon, boolean};
use fantasymapcraft_pack::View;
use serde::{Deserialize, Serialize};

use crate::rng::Stream;

/// A theme's hand (see the [module](self) docs). Lengths are in quanta unless said. It is part
/// of a generator's parameters, so it is written in parameter snapshots ([`crate::snapshot`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hand {
    /// The pen's full width where it presses hardest.
    pub weight: f64,
    /// How much the pen's width swells and thins along a line, as a share of its weight: 0 (an
    /// even line) to below 1.
    pub variation: f64,
    /// How far the pen strays sideways from its path, at most.
    pub wobble: f64,
    /// The distance over which the width and the wobble change: shorter is shakier.
    pub wavelength: f64,
    /// The share of a line's length, at each end, over which the pen thins to a point: 0 (blunt
    /// ends) to 0.5.
    pub taper: f64,
    /// How far hatch strokes lean from the fall line, in turns: −0.25 to 0.25.
    pub hatch_angle: f64,
    /// The distance between hatch strokes within a cluster.
    pub hatch_spacing: f64,
    /// The stipple's density, as the least distance between two dots' centres.
    pub stipple: f64,
    /// The direction the light comes from (towards it); the upper left by default. Any length
    /// but zero.
    pub light: [f64; 2],
    /// How symbols in this hand are seen.
    pub view: View,
    /// The pen's sampling step along a line.
    pub step: f64,
    /// The flattening tolerance of curves and discs, in map units.
    pub tolerance: f64,
}

impl Default for Hand {
    fn default() -> Hand {
        Hand {
            weight: 320.0,
            variation: 0.35,
            wobble: 72.0,
            wavelength: 3072.0,
            taper: 0.3,
            hatch_angle: 0.02,
            hatch_spacing: 448.0,
            stipple: 448.0,
            light: [-1.0, -1.0],
            view: View::Oblique,
            step: 128.0,
            tolerance: 0.02,
        }
    }
}

impl Hand {
    /// `Ok` when every parameter is finite and in its range.
    pub fn check(&self) -> Result<(), HandError> {
        let finite = [
            self.weight,
            self.variation,
            self.wobble,
            self.wavelength,
            self.taper,
            self.hatch_angle,
            self.hatch_spacing,
            self.stipple,
            self.light[0],
            self.light[1],
            self.step,
            self.tolerance,
        ]
        .iter()
        .all(|v| v.is_finite());
        let checks: [(bool, &'static str); 10] = [
            (finite, "every number"),
            (self.weight > 0.0, "weight"),
            ((0.0..1.0).contains(&self.variation), "variation"),
            (self.wobble >= 0.0, "wobble"),
            (self.wavelength > 0.0, "wavelength"),
            ((0.0..=0.5).contains(&self.taper), "taper"),
            ((-0.25..=0.25).contains(&self.hatch_angle) && self.hatch_spacing > 0.0, "hatching"),
            (self.stipple > 0.0, "stipple"),
            (unit(self.light).is_some(), "light"),
            (self.step > 0.0 && self.tolerance > 0.0, "step and tolerance"),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, what)) => Err(HandError::Parameter(what)),
            None => Ok(()),
        }
    }

    /// The unit vector towards the light.
    pub fn light(&self) -> Result<V, HandError> {
        unit(self.light).ok_or(HandError::Parameter("light"))
    }

    /// The flattening tolerance.
    pub fn tolerance(&self) -> Mu {
        Mu(self.tolerance)
    }
}

/// Why a primitive drew nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum HandError {
    /// A hand parameter or primitive input is out of range: which.
    Parameter(&'static str),
    /// A path, region or disc was refused by `geom`.
    Geom(GeomError),
    /// A primitive would need more than its budget of samples, knots, cells or dots.
    TooLarge(&'static str),
}

impl From<GeomError> for HandError {
    fn from(e: GeomError) -> HandError {
        HandError::Geom(e)
    }
}

impl fmt::Display for HandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HandError::Parameter(what) => write!(f, "the hand's {what} is out of range"),
            HandError::Geom(e) => write!(f, "{e}"),
            HandError::TooLarge(what) => write!(f, "too many {what} for one primitive"),
        }
    }
}

impl std::error::Error for HandError {}

/// The most samples one pen line takes, or knots one noise holds.
pub const MAX_SAMPLES: usize = 1 << 14;

/// A vector or point in quanta, as `f64`.
pub type V = [f64; 2];

pub(crate) fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1]]
}

pub(crate) fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1]]
}

pub(crate) fn mul(a: V, s: f64) -> V {
    [a[0] * s, a[1] * s]
}

pub(crate) fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

pub(crate) fn length(a: V) -> f64 {
    dot(a, a).sqrt()
}

/// `a` scaled to length 1; `None` when it has no length or is not finite.
pub(crate) fn unit(a: V) -> Option<V> {
    let l = length(a);
    (l.is_finite() && l > 0.0).then(|| [a[0] / l, a[1] / l])
}

/// `a` turned a quarter turn (from `x` towards `y`).
pub(crate) fn perp(a: V) -> V {
    [-a[1], a[0]]
}

/// `a` turned by `turn` turns (from `x` towards `y`), through `canon_sin_cos`.
pub(crate) fn rotate(a: V, turn: f64) -> V {
    let (s, c) = canon_sin_cos(turn);
    [a[0] * c - a[1] * s, a[0] * s + a[1] * c]
}

pub(crate) fn lerp(a: V, b: V, t: f64) -> V {
    add(a, mul(sub(b, a), t))
}

/// A grid point as a vector (exact inside `Limits`).
pub(crate) fn v(p: GridPoint) -> V {
    [p.x as f64, p.y as f64]
}

/// A vector rounded to the grid, half to even.
pub(crate) fn pt(a: V) -> Result<GridPoint, HandError> {
    match (to_grid(a[0]), to_grid(a[1])) {
        (Some(x), Some(y)) => Ok(GridPoint::new(x, y)),
        _ => Err(HandError::Geom(GeomError::NotOnGrid)),
    }
}

/// `n` as a count, refused past [`MAX_SAMPLES`]. `n` is finite and not negative.
pub(crate) fn count(n: f64, what: &'static str) -> Result<usize, HandError> {
    if n.is_finite() && (0.0..=MAX_SAMPLES as f64).contains(&n) { Ok(n as usize) } else { Err(HandError::TooLarge(what)) }
}

/// The region `loops` enclose (non-zero winding), canonical.
pub fn region<L: AsRef<[GridPoint]>>(loops: &[L]) -> Result<MultiPolygon, HandError> {
    Ok(MultiPolygon::from_loops(loops, &Limits::default(), &BooleanBudget::default())?)
}

/// `op` on two regions, canonical.
pub fn combine(a: &MultiPolygon, b: &MultiPolygon, op: BoolOp) -> Result<MultiPolygon, HandError> {
    Ok(boolean(a, b, op, &Limits::default(), &BooleanBudget::default())?)
}

/// The union of `regions`, through `geom::boolean`.
pub fn union_all(regions: impl IntoIterator<Item = MultiPolygon>) -> Result<MultiPolygon, HandError> {
    let mut out = MultiPolygon::empty();
    for r in regions {
        out = if out.is_empty() { r } else { combine(&out, &r, BoolOp::Union)? };
    }
    Ok(out)
}

/// The axis-aligned rectangle from `min` to `max` as a region.
pub fn rect(min: GridPoint, max: GridPoint) -> Result<MultiPolygon, HandError> {
    region(&[[min, GridPoint::new(max.x, min.y), max, GridPoint::new(min.x, max.y)]])
}

/// `region` cut to the box from the origin to `size`, so a symbol never leaves its box.
pub fn clip(region: &MultiPolygon, size: GridPoint) -> Result<MultiPolygon, HandError> {
    combine(region, &rect(GridPoint::new(0, 0), size)?, BoolOp::Intersection)
}

/// Whether `p` lies in `region` or on its boundary: on an edge of any ring, or where the rings'
/// winding numbers sum to other than zero. Exact integer arithmetic.
pub fn covers(region: &MultiPolygon, p: GridPoint) -> bool {
    let mut winding = 0i64;
    for ring in region.rings() {
        for (a, b) in ring.edges() {
            let cross = (i128::from(b.x) - i128::from(a.x)) * (i128::from(p.y) - i128::from(a.y))
                - (i128::from(p.x) - i128::from(a.x)) * (i128::from(b.y) - i128::from(a.y));
            if cross == 0 && (a.x.min(b.x)..=a.x.max(b.x)).contains(&p.x) && (a.y.min(b.y)..=a.y.max(b.y)).contains(&p.y) {
                return true;
            }
            if a.y <= p.y && b.y > p.y && cross > 0 {
                winding += 1;
            } else if a.y > p.y && b.y <= p.y && cross < 0 {
                winding -= 1;
            }
        }
    }
    winding != 0
}

/// Smooth seeded noise along a line: values from −1 to 1 at knots `wavelength` apart, eased
/// between them (`3t² − 2t³`), so the pen's width and wobble change gradually.
pub(crate) struct Noise {
    knots: Vec<f64>,
    wavelength: f64,
}

impl Noise {
    /// Noise over `0..=length`.
    pub(crate) fn new(rng: &mut Stream, length: f64, wavelength: f64) -> Result<Noise, HandError> {
        let n = count((length / wavelength).ceil() + 2.0, "noise knots")?;
        Ok(Noise { knots: (0..n).map(|_| rng.range(-1.0, 1.0)).collect(), wavelength })
    }

    pub(crate) fn at(&self, s: f64) -> f64 {
        let u = (s / self.wavelength).max(0.0);
        let i = u.floor();
        let f = u - i;
        let e = f * f * (3.0 - 2.0 * f);
        let i = i as usize;
        let a = self.knots.get(i).copied().unwrap_or(0.0);
        let b = self.knots.get(i + 1).copied().unwrap_or(a);
        a + (b - a) * e
    }
}
