//! Dynamics (CONCEPT §2.2): `input → curve → output` maps, read by one generic evaluator.
//!
//! **The curve.** A recipe's [`Curve`] is 2 to 8 points with increasing inputs and outputs that
//! run one way. [`MonotoneCurve`] interpolates them with a monotone piecewise-cubic Hermite spline
//! of the Fritsch–Carlson family: the tangents are those of Fritsch and Butland (1984), the
//! weighted harmonic mean of the neighbouring secant slopes at an interior point (zero where a
//! secant is flat), and the three-point end formula limited to the same sign as, and at most three
//! times, the end secant. Such tangents keep each cubic piece monotone, so the curve passes through
//! every point, never overshoots a neighbour and never turns back. Before the first point and
//! after the last the curve holds their outputs. Everything is `+ − × ÷` on `f64` in a fixed order
//! (CONCEPT B.6); each value is clamped between its piece's two outputs, so rounding cannot leave
//! that range either.
//!
//! **Smallest step.** Two neighbouring points must be at least [`MIN_CURVE_STEP`] apart in input
//! (2⁻¹⁶, finer than a knot's stored pressure resolves). A curve with a narrower piece is refused
//! ([`BrushError::CurveTooSteep`]): its slopes need not be representable (a step of 10⁻³¹⁰ makes
//! them infinite and the outputs NaN). With that step, and outputs from 0 to 1, every slope is at
//! most 3·2¹⁶ and every intermediate value is finite, so every accepted curve gives finite,
//! monotone outputs.
//!
//! **The maps.** P1 evaluates the inputs `Pressure` and `Speed` and the outputs `Size`, `Load` and
//! `Roughness`. Every other input (`TiltAltitude`, `TiltAzimuth`, `Direction`, `Twist`,
//! `Distance`, `Random`) and output (`NibAngle`, `Softness`, `Scatter`) is refused by
//! [`Dynamics::new`], never ignored: no P1 brush uses them, and they come with the first brush that
//! does. An output is the product of the curves of every map that drives it, and 1 when none does.

use fantasymapcraft_brush_model::Overrides;
use fantasymapcraft_brush_model::recipe::{Curve, Input, Map, Output};

use crate::BrushError;

/// The smallest step in input between two neighbouring points of a curve that is evaluated: 2⁻¹⁶.
pub const MIN_CURVE_STEP: f64 = 1.0 / 65536.0;

/// A point of the curve with its tangent: `(input, output, slope)`.
type Node = [f64; 3];

/// A recipe curve ready to evaluate (see the [module](self) docs for the interpolation).
#[derive(Clone, Debug, PartialEq)]
pub struct MonotoneCurve {
    nodes: Vec<Node>,
}

/// The slope at an interior point from the secants on its two sides (`h` their input widths).
fn interior_slope(h0: f64, d0: f64, h1: f64, d1: f64) -> f64 {
    if d0 * d1 <= 0.0 {
        return 0.0;
    }
    let (w0, w1) = (2.0 * h1 + h0, h1 + 2.0 * h0);
    (w0 + w1) / (w0 / d0 + w1 / d1)
}

/// The slope at an end point from its secant `d0` and the next one `d1`.
fn end_slope(h0: f64, d0: f64, h1: f64, d1: f64) -> f64 {
    let m = ((2.0 * h0 + h1) * d0 - h0 * d1) / (h0 + h1);
    if m * d0 <= 0.0 {
        0.0
    } else if m.abs() > 3.0 * d0.abs() {
        3.0 * d0
    } else {
        m
    }
}

impl MonotoneCurve {
    /// The evaluator of `curve`, which is validated first ([`Curve::validate`]). Refused as well
    /// when two neighbouring points are less than [`MIN_CURVE_STEP`] apart in input.
    pub fn new(curve: &Curve) -> Result<Self, BrushError> {
        curve.validate()?;
        let p = &curve.points;
        if !p.windows(2).all(|w| matches!(*w, [[x0, _], [x1, _]] if x1 - x0 >= MIN_CURVE_STEP)) {
            return Err(BrushError::CurveTooSteep);
        }
        // (width, secant slope) of each piece; widths are positive (validated).
        let pieces: Vec<[f64; 2]> =
            p.windows(2).filter_map(|w| if let [[x0, y0], [x1, y1]] = *w { Some([x1 - x0, (y1 - y0) / (x1 - x0)]) } else { None }).collect();
        let slope = |i: usize| -> f64 {
            let before = i.checked_sub(1).and_then(|j| pieces.get(j));
            match (before, pieces.get(i)) {
                (Some(&[h0, d0]), Some(&[h1, d1])) => interior_slope(h0, d0, h1, d1),
                // The first point: its own piece and the next, or a straight line when there is one piece.
                (None, Some(&[h0, d0])) => pieces.get(1).map_or(d0, |&[h1, d1]| end_slope(h0, d0, h1, d1)),
                // The last point: its own piece and the one before.
                (Some(&[h0, d0]), None) => i.checked_sub(2).and_then(|j| pieces.get(j)).map_or(d0, |&[h1, d1]| end_slope(h0, d0, h1, d1)),
                (None, None) => 0.0,
            }
        };
        Ok(Self { nodes: p.iter().enumerate().map(|(i, &[x, y])| [x, y, slope(i)]).collect() })
    }

    /// The curve's output at `x`. An `x` before the first point, or one that is not a number, gives
    /// the first point's output; one after the last gives the last point's.
    pub fn eval(&self, x: f64) -> f64 {
        let (Some(&[first_x, first_y, _]), Some(&[last_x, last_y, _])) = (self.nodes.first(), self.nodes.last()) else { return 0.0 };
        if x.is_nan() || x <= first_x {
            return first_y;
        }
        if x >= last_x {
            return last_y;
        }
        // The piece whose inputs hold x: the last one that starts at or before it.
        let piece = self.nodes.windows(2).rev().find_map(|w| if let [a, b] = *w { (a[0] <= x).then_some((a, b)) } else { None });
        let Some(([x0, y0, m0], [x1, y1, m1])) = piece else { return first_y };
        let h = x1 - x0;
        let t = (x - x0) / h;
        let s = 1.0 - t;
        let (h00, h10, h01, h11) = ((1.0 + 2.0 * t) * s * s, t * s * s, t * t * (3.0 - 2.0 * t), t * t * (t - 1.0));
        let y = h00 * y0 + h10 * h * m0 + h01 * y1 + h11 * h * m1;
        y.clamp(y0.min(y1), y0.max(y1))
    }
}

/// The inputs of the dynamics at one point of a stroke, each from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inputs {
    /// Pen pressure (a knot's stored pressure ÷ 65,535).
    pub pressure: f64,
    /// Pointer speed as a fraction of [`crate::SPEED_FULL_PX_PER_S`], capped at 1.
    pub speed: f64,
}

/// The outputs of the dynamics at one point of a stroke: factors from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outputs {
    /// A factor on the brush's size, before the end taper and the recipe's smallest size.
    pub size: f64,
    pub load: f64,
    pub roughness: f64,
}

/// A recipe's dynamics maps, checked and ready to evaluate.
#[derive(Clone, Debug, PartialEq)]
pub struct Dynamics {
    maps: Vec<(Input, Output, MonotoneCurve)>,
    roughness: Option<f64>,
}

impl Dynamics {
    /// The evaluator of `maps` with a stroke's `overrides`: the pressure override, when present,
    /// stands in place of the curve of every map that reads pressure, and the roughness override in
    /// place of every map that drives roughness (past 1, which only a region's edge reads, as 1). Refused, before anything is evaluated, when a map
    /// reads an input or drives an output that is not built yet, or a curve is not valid.
    pub fn new(maps: &[Map], overrides: &Overrides) -> Result<Self, BrushError> {
        overrides.validate()?;
        for m in maps {
            if !matches!(m.input, Input::Pressure | Input::Speed) {
                return Err(BrushError::UnsupportedInput(m.input));
            }
            if !matches!(m.output, Output::Size | Output::Load | Output::Roughness) {
                return Err(BrushError::UnsupportedOutput(m.output));
            }
        }
        let pressure = overrides.pressure.as_ref().map(MonotoneCurve::new).transpose()?;
        let maps = maps
            .iter()
            .filter(|m| !(m.output == Output::Roughness && overrides.roughness.is_some()))
            .map(|m| {
                let curve = match (&pressure, m.input) {
                    (Some(p), Input::Pressure) => p.clone(),
                    _ => MonotoneCurve::new(&m.curve)?,
                };
                Ok((m.input, m.output, curve))
            })
            .collect::<Result<Vec<_>, BrushError>>()?;
        Ok(Self { maps, roughness: overrides.roughness.map(|r| r.min(1.0)) })
    }

    /// The outputs for `inputs`.
    pub fn eval(&self, inputs: Inputs) -> Outputs {
        let mut out = Outputs { size: 1.0, load: 1.0, roughness: self.roughness.unwrap_or(1.0) };
        for (input, output, curve) in &self.maps {
            let x = match input {
                Input::Speed => inputs.speed,
                _ => inputs.pressure,
            };
            let y = curve.eval(x);
            match output {
                Output::Size => out.size *= y,
                Output::Load => out.load *= y,
                _ => out.roughness *= y,
            }
        }
        out
    }
}
