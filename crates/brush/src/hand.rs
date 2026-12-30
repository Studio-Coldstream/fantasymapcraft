//! The adapter between a brush recipe and the Hand (`stroke`), shared by the engine and the feel
//! rig (CONCEPT §2.7; P1 plan §3.8).
//!
//! - **Recipe → Hand.** [`hand_override`] turns a recipe's `hand` into the Hand's
//!   [`HandOverride`], which `stroke`'s [`DeviceDefaults::resolve`] lays over the device's row.
//!   - `dejitter`, `stabiliser` and `prediction_ms` are set **exactly where the recipe writes
//!     them**: an absent field leaves every device its own default (a pen keeps its light
//!     de-jitter and no string, a mouse its medium de-jitter and string), as the development
//!     recipes do; a written one is set for every device, whatever its value.
//!   - `mouse` (the tapers) is always set: only mouse and touch strokes read it.
//!   - `tuning` is never set: recipes have no tuning; the feel rig changes it on the override.
//! - **Mouse pressure.** [`speed_to_pressure`]: the recipe's `mouse.speed_to_pressure` curve
//!   through [`MonotoneCurve`], read at the speed **in screen pixels per second divided by
//!   [`SPEED_FULL_PX_PER_S`]** (the speed the chain's `Speed` input reads as 1); faster than that
//!   reads the curve's last point.
//! - **A set width.** A recipe whose curve is constant ([`speed_sets_pressure`] is false) gives a
//!   mouse stroke the same pressure at every speed, so only the tapers change its size: the
//!   development pack's land draws so (D60). Callers that tune the curve (the feel rig) leave such
//!   a recipe's curve as it is, so they draw it as the engine does.
//! - **Mouse tapers**, in screen pixels: a `Px` length as it is, a `MapUnits` length divided by
//!   the ribbon's draw scale (its first sample's), at most [`MAX_TAPER_PX`]. The in-taper is the
//!   Hand's (written into knots); the out-taper is [`MouseOutTaper`], the evaluator's
//!   [`OutTaper`] for mouse and touch ribbons, of `taper_out_factor` over the same length in map
//!   units (the pixel length times the draw scale).
//! - **Knots.** [`knot`] and [`hand_knot`] convert `stroke`'s [`HandKnot`] and `brush-model`'s
//!   [`Knot`] field by field: same fields, same units, no loss.
//!
//! Every constant the mouse path uses is a `stroke` constant or a field of the recipe or of
//! [`HandOverride`]: nothing here is fixed that first touch might tune (D48).

use fantasymapcraft_base::{Explain, Limits, Message, Mu};
use fantasymapcraft_brush_model::recipe::{self, Length};
use fantasymapcraft_brush_model::{Device as ModelDevice, Knot};
use fantasymapcraft_stroke::{
    Device, DeviceDefaults, Hand, HandError, HandKnot, HandOverride, HandParams, MAX_TAPER_PX, MouseTaper, SpeedToPressure, Stabiliser, taper_out_factor,
};

use crate::{BrushError, MonotoneCurve, OutTaper, SPEED_FULL_PX_PER_S};

/// `brush-model`'s device as the Hand's.
pub fn device(d: ModelDevice) -> Device {
    match d {
        ModelDevice::Pen => Device::Pen,
        ModelDevice::Mouse => Device::Mouse,
        ModelDevice::Touch => Device::Touch,
        ModelDevice::Synthetic => Device::Synthetic,
    }
}

/// The Hand's device as `brush-model`'s.
pub fn model_device(d: Device) -> ModelDevice {
    match d {
        Device::Pen => ModelDevice::Pen,
        Device::Mouse => ModelDevice::Mouse,
        Device::Touch => ModelDevice::Touch,
        Device::Synthetic => ModelDevice::Synthetic,
    }
}

/// A recipe's stabiliser as the Hand's (the same three shapes).
pub fn stabiliser(s: recipe::Stabiliser) -> Stabiliser {
    match s {
        recipe::Stabiliser::None => Stabiliser::None,
        recipe::Stabiliser::Pulled { px } => Stabiliser::Pulled { px },
        recipe::Stabiliser::Adaptive { strength } => Stabiliser::Adaptive { strength },
    }
}

/// A taper length in screen pixels: `Px` as it is, `MapUnits` over `draw_scale`; at most
/// [`MAX_TAPER_PX`], and 0 for anything that is not a finite, non-negative number.
pub fn taper_px(length: Length, draw_scale: f64) -> f64 {
    let px = match length {
        Length::Px(v) => v,
        Length::MapUnits(v) => v / draw_scale,
    };
    if px.is_finite() && px >= 0.0 { px.min(MAX_TAPER_PX) } else { 0.0 }
}

/// The recipe's Hand settings as the Hand's override, by the rule of the [module](self) docs,
/// for a ribbon drawn at `draw_scale`.
pub fn hand_override(hand: &recipe::Hand, draw_scale: f64) -> HandOverride {
    HandOverride {
        dejitter: hand.dejitter,
        stabiliser: hand.stabiliser.map(stabiliser),
        prediction_ms: hand.prediction_ms,
        mouse: Some(MouseTaper { in_px: taper_px(hand.mouse.taper_in, draw_scale), out_px: taper_px(hand.mouse.taper_out, draw_scale) }),
        tuning: None,
    }
}

/// The recipe's mouse speed-to-pressure map, for [`Hand::with_speed_to_pressure`]: speed in
/// screen pixels per second, over [`SPEED_FULL_PX_PER_S`], through the curve.
pub fn speed_to_pressure(hand: &recipe::Hand) -> Result<SpeedToPressure, BrushError> {
    let curve = MonotoneCurve::new(&hand.mouse.speed_to_pressure)?;
    Ok(Box::new(move |px_per_s: f64| curve.eval(px_per_s / SPEED_FULL_PX_PER_S)))
}

/// Whether a mouse's speed changes the pressure of strokes painted with `hand`: false when its
/// speed-to-pressure curve is constant, a set width (see the [module](self) docs).
pub fn speed_sets_pressure(hand: &recipe::Hand) -> bool {
    let points = &hand.mouse.speed_to_pressure.points;
    points.iter().any(|p| points.first().is_some_and(|f| f[1] != p[1]))
}

/// Why a Hand could not be made for a recipe.
#[derive(Clone, Debug, PartialEq)]
pub enum HandSetup {
    /// The speed-to-pressure curve is not usable.
    Curve(BrushError),
    /// The resolved parameters are outside their ranges.
    Hand(HandError),
}

impl Explain for HandSetup {
    fn message(&self) -> Message {
        match self {
            HandSetup::Curve(e) => e.message(),
            HandSetup::Hand(e) => e.message(),
        }
    }
}

/// The Hand parameters a stroke of `device` with `recipe`'s hand, drawn at `draw_scale`, uses:
/// the device's defaults with the recipe's override laid over them (`overrides` lets the caller,
/// such as the feel rig, change the override first).
pub fn hand_params(hand: &recipe::Hand, device: Device, draw_scale: f64, overrides: impl FnOnce(&mut HandOverride)) -> HandParams {
    let mut o = hand_override(hand, draw_scale);
    overrides(&mut o);
    DeviceDefaults::resolve(device, &o)
}

/// A Hand for one stroke of `device` painted with `hand`, drawn at `draw_scale`, on a map with
/// `limits`, from `params` ([`hand_params`]) and the recipe's speed-to-pressure map.
pub fn new_hand(hand: &recipe::Hand, params: HandParams, device: Device, limits: Limits) -> Result<Hand, HandSetup> {
    let map = speed_to_pressure(hand).map_err(HandSetup::Curve)?;
    Ok(Hand::new(params, device).map_err(HandSetup::Hand)?.with_limits(limits).with_speed_to_pressure(map))
}

/// The Hand's knot as a ribbon's: the same fields in the same units.
pub fn knot(k: HandKnot) -> Knot {
    let HandKnot { x, y, u, dt_ms, pressure, tilt_x, tilt_y, twist, speed } = k;
    Knot { x, y, u, dt_ms, pressure, tilt_x, tilt_y, twist, speed }
}

/// A ribbon's knot as the Hand's: the inverse of [`knot`].
pub fn hand_knot(k: Knot) -> HandKnot {
    let Knot { x, y, u, dt_ms, pressure, tilt_x, tilt_y, twist, speed } = k;
    HandKnot { x, y, u, dt_ms, pressure, tilt_x, tilt_y, twist, speed }
}

/// The Hand's out-taper of a mouse or touch ribbon, as the evaluator applies it at the ribbon's
/// current end ([`OutTaper`]).
pub struct MouseOutTaper {
    length: Mu,
    factor: Box<dyn Fn(Mu) -> f64 + Send + Sync>,
}

impl MouseOutTaper {
    /// The out-taper of a ribbon of `device` drawn at `draw_scale` with `params`; `None` for a pen
    /// or an agent, and for a length of 0.
    pub fn new(params: &HandParams, device: Device, draw_scale: f64) -> Option<MouseOutTaper> {
        if !matches!(device, Device::Mouse | Device::Touch) {
            return None;
        }
        let length = params.mouse.out_px * draw_scale;
        (length.is_finite() && length > 0.0).then(|| MouseOutTaper { length: Mu(length), factor: Box::new(move |d: Mu| taper_out_factor(d.0, length)) })
    }

    /// The out-taper of a stored `ribbon` painted with `recipe`, from the two alone (the recipe's
    /// hand over the device's defaults, at the ribbon's draw scale), as the engine applies it.
    pub fn of_ribbon(recipe: &recipe::Recipe, ribbon: &fantasymapcraft_brush_model::Ribbon) -> Option<MouseOutTaper> {
        let d = device(ribbon.device);
        Self::new(&hand_params(&recipe.hand, d, ribbon.draw_scale, |_| {}), d, ribbon.draw_scale)
    }

    /// Its length in map units.
    pub fn length(&self) -> Mu {
        self.length
    }

    /// As the evaluator takes it.
    pub fn as_out_taper(&self) -> OutTaper<'_> {
        OutTaper { length: self.length, factor: &*self.factor }
    }
}

impl std::fmt::Debug for MouseOutTaper {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MouseOutTaper").field("length", &self.length).finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_brush_model::recipe::{Curve, Hand, MouseHand};
    use fantasymapcraft_stroke::{DEJITTER_LIGHT, DEJITTER_MEDIUM, MOUSE_STRING_PX, ONE_FRAME_MS};

    use super::*;

    /// A recipe hand that inherits every device default.
    fn mouse_row_hand() -> Hand {
        Hand {
            dejitter: None,
            stabiliser: None,
            prediction_ms: None,
            mouse: MouseHand {
                speed_to_pressure: Curve { points: vec![[0.0, 1.0], [1.0, 0.25]] },
                taper_in: Length::Px(30.0),
                taper_out: Length::MapUnits(5.0),
            },
        }
    }

    #[test]
    fn knots_convert_both_ways_without_loss() {
        let k = HandKnot { x: -7, y: 1 << 40, u: 12_345, dt_ms: 17, pressure: 65_535, tilt_x: -16_384, tilt_y: 9, twist: 65_000, speed: u32::MAX };
        assert_eq!(hand_knot(knot(k)), k);
        let m = knot(k);
        assert_eq!(knot(hand_knot(m)), m);
    }

    #[test]
    fn recipe_hand_settings_reach_the_hand_by_the_rule() {
        let hand = mouse_row_hand();
        // Not written: each device keeps its own default; the tapers are the recipe's.
        let pen = hand_params(&hand, Device::Pen, 0.5, |_| {});
        assert_eq!((pen.dejitter, pen.stabiliser), (DEJITTER_LIGHT, Stabiliser::None));
        let mouse = hand_params(&hand, Device::Mouse, 0.5, |_| {});
        assert_eq!((mouse.dejitter, mouse.stabiliser), (DEJITTER_MEDIUM, Stabiliser::Pulled { px: MOUSE_STRING_PX }));
        assert_eq!(mouse.mouse.in_px, 30.0);
        assert_eq!(mouse.mouse.out_px, 5.0 / 0.5, "a map-unit taper is converted with the draw scale");
        // A written value is set for every device but the agent's.
        let tuned = Hand { dejitter: Some(0.9), stabiliser: Some(recipe::Stabiliser::Adaptive { strength: 0.3 }), ..hand };
        for d in [Device::Pen, Device::Mouse, Device::Touch] {
            let p = hand_params(&tuned, d, 0.5, |_| {});
            assert_eq!((p.dejitter, p.stabiliser), (0.9, Stabiliser::Adaptive { strength: 0.3 }), "{d:?}");
        }
        assert_eq!(hand_params(&tuned, Device::Synthetic, 0.5, |_| {}).dejitter, 0.0);
        // The rig can change the override before it is resolved.
        assert_eq!(hand_params(&tuned, Device::Mouse, 0.5, |o| o.dejitter = Some(0.1)).dejitter, 0.1);
    }

    #[test]
    fn a_written_value_applies_even_when_it_equals_a_device_default() {
        // The mouse's own row, written out: a pen gets it too, rather than reading it as "inherit".
        let written = Hand {
            dejitter: Some(DEJITTER_MEDIUM),
            stabiliser: Some(recipe::Stabiliser::Pulled { px: MOUSE_STRING_PX }),
            prediction_ms: Some(ONE_FRAME_MS),
            ..mouse_row_hand()
        };
        let pen = hand_params(&written, Device::Pen, 0.5, |_| {});
        assert_eq!((pen.dejitter, pen.stabiliser), (DEJITTER_MEDIUM, Stabiliser::Pulled { px: MOUSE_STRING_PX }));
    }

    #[test]
    fn mouse_pressure_falls_with_speed_along_the_recipe_curve() {
        let map = speed_to_pressure(&mouse_row_hand()).unwrap();
        let (slow, fast, fastest) = (map(0.0), map(SPEED_FULL_PX_PER_S / 2.0), map(SPEED_FULL_PX_PER_S * 4.0));
        assert!(slow > fast && fast > fastest, "{slow} {fast} {fastest}");
        assert_eq!(fastest, map(SPEED_FULL_PX_PER_S), "past full speed the curve's last point holds");
    }

    #[test]
    fn only_mouse_and_touch_ribbons_have_an_out_taper() {
        let params = hand_params(&mouse_row_hand(), Device::Mouse, 0.5, |_| {});
        assert!(MouseOutTaper::new(&params, Device::Pen, 0.5).is_none() && MouseOutTaper::new(&params, Device::Synthetic, 0.5).is_none());
        let t = MouseOutTaper::new(&params, Device::Touch, 0.5).unwrap();
        let o = t.as_out_taper();
        assert!((o.factor)(Mu(0.0)) < (o.factor)(Mu(o.length.0 / 2.0)) && (o.factor)(o.length) == 1.0);
    }
}
