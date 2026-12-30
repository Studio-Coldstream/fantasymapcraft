//! The first-touch tuning knobs (P1 plan §3.1, in its order), their defaults, their checks and how
//! they reach the Hand, the recipes and the raster brush.
//!
//! - **Mouse speed → pressure**: the curve's points, and the speed that reads as full. The rig
//!   hands the curve `speed ÷ full_speed_px_per_s` (screen pixels per second): the recipes' own
//!   map, `brush::hand::speed_to_pressure`, divides by `brush::SPEED_FULL_PX_PER_S` (4,096, a
//!   placeholder), which stays unchanged and is still what the chain's `Speed` input reads (no
//!   development recipe uses that input). The default is that constant, so the default feel is the
//!   recipes'. A recipe that draws at a set width (`brush::hand::speed_sets_pressure` is false:
//!   Land-rough, D60) keeps its own constant curve, as the engine draws it; the knob tunes the
//!   others.
//! - **Mouse tapers** in and out, in screen pixels (the recipes' `hand.mouse` tapers).
//! - **Per recipe**: body size, `min_size_ratio` and the end taper's length, in screen pixels.
//! - **The pulled string** (0 is none), **de-jitter** (the strength, whose presets are light 0.2
//!   and medium 0.5, and the 1€ filter's minimum cutoff and beta at strength 1, so the effective
//!   minimum cutoff is `min_cutoff_hz ÷ strength`), and **prediction** in milliseconds (the Hand
//!   predicts at most one frame, `Tuning::frame_ms`, whatever this says).
//! - **The raster brush**: spacing (a fraction of the dab's diameter), hardness (1 is a hard edge
//!   with a one-pixel ramp) and the opacity-from-pressure curve.
//!
//! The string, de-jitter strength and prediction apply to mouse and touch strokes; a pen keeps its
//! device defaults for them (light de-jitter, no string). The tapers are read by mouse and touch
//! strokes only, as the Hand does. The 1€ filter's cutoff and beta apply to every device.
//! Changes apply from the next stroke; every recording carries the knobs it was drawn with.

use std::collections::BTreeMap;

use fantasymapcraft_brush::hand as adapter;
use fantasymapcraft_brush::{MonotoneCurve, SPEED_FULL_PX_PER_S};
use fantasymapcraft_brush_model::Recipe;
use fantasymapcraft_brush_model::recipe::{Curve, Length, MouseHand};
use fantasymapcraft_stroke::{
    DEJITTER_LIGHT, DEJITTER_MEDIUM, Device, HandParams, MAX_PREDICTION_MS, MAX_STRING_PX, MOUSE_STRING_PX, MOUSE_TAPER_PX, ONE_FRAME_MS, SpeedToPressure,
    Stabiliser, Tuning,
};
use serde::{Deserialize, Serialize};

use crate::say;

/// The version of the knob set; a saved file or recording of another version is refused.
pub const KNOBS_VERSION: u32 = 1;
/// The fastest speed that may read as full, in screen pixels per second.
pub const MAX_FULL_SPEED: f64 = 1.0e6;

/// A recipe's body, as the rig lets it be tuned.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeKnobs {
    /// The diameter at full size, in screen pixels.
    pub size_px: f64,
    pub min_size_ratio: f64,
    /// The end taper's length, in screen pixels.
    pub end_taper_px: f64,
}

/// The raster dab brush's knobs (K11).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RasterKnobs {
    /// The distance between dabs, as a fraction of the dab's diameter (0.01 to 4).
    pub spacing: f64,
    /// 0 (a ramp as wide as the radius) to 1 (a hard edge with a one-pixel ramp).
    pub hardness: f64,
    /// Pressure (0 to 1) to a dab's opacity, as a monotone curve's points.
    pub opacity: Vec<[f64; 2]>,
}

/// Every knob (see the [module](self) docs).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Knobs {
    pub version: u32,
    /// The mouse's speed → pressure curve, input 0 to 1 of the full speed.
    pub speed_to_pressure: Vec<[f64; 2]>,
    /// The speed, in screen pixels per second, the curve reads as 1.
    pub full_speed_px_per_s: f64,
    pub taper_in_px: f64,
    pub taper_out_px: f64,
    /// By recipe id.
    pub recipes: BTreeMap<String, RecipeKnobs>,
    /// The pulled string's length in screen pixels; 0 is none.
    pub string_px: f64,
    /// The de-jitter strength: 0 (none), or 0.001 to 1.
    pub dejitter: f64,
    pub min_cutoff_hz: f64,
    pub beta: f64,
    pub prediction_ms: u32,
    pub raster: RasterKnobs,
}

/// A recipe length in screen pixels; a map-unit length (no development recipe has one) at one map
/// unit per pixel.
fn px(l: Length) -> f64 {
    match l {
        Length::Px(v) | Length::MapUnits(v) => v,
    }
}

impl Knobs {
    /// The defaults: the recipes' own values and `stroke`'s device defaults, so the rig starts with
    /// the feel the recipes and the Hand give today.
    pub fn defaults(recipes: &[Recipe]) -> Knobs {
        let tuning = Tuning::default();
        let first = recipes.first();
        let curve = first.map_or_else(|| vec![[0.0, 1.0], [1.0, 0.5]], |r| r.hand.mouse.speed_to_pressure.points.clone());
        let taper = |f: fn(&MouseHand) -> Length| first.map_or(MOUSE_TAPER_PX, |r| px(f(&r.hand.mouse)));
        Knobs {
            version: KNOBS_VERSION,
            speed_to_pressure: curve,
            full_speed_px_per_s: SPEED_FULL_PX_PER_S,
            taper_in_px: taper(|m| m.taper_in),
            taper_out_px: taper(|m| m.taper_out),
            recipes: recipes.iter().map(|r| (r.id.as_str().to_owned(), RecipeKnobs::of(r))).collect(),
            string_px: MOUSE_STRING_PX,
            dejitter: DEJITTER_MEDIUM,
            min_cutoff_hz: tuning.min_cutoff_hz,
            beta: tuning.beta,
            prediction_ms: ONE_FRAME_MS,
            raster: RasterKnobs { spacing: 0.15, hardness: 1.0, opacity: vec![[0.0, 1.0], [1.0, 1.0]] },
        }
    }

    /// The de-jitter presets: none, light (the pen's default) and medium (the mouse's).
    pub const DEJITTER_PRESETS: [(&'static str, f64); 3] = [("off", 0.0), ("light", DEJITTER_LIGHT), ("medium", DEJITTER_MEDIUM)];

    /// Every knob checked against its range, with the recipes it tunes: refused with the first
    /// fault, in words.
    pub fn validate(&self, recipes: &[Recipe]) -> Result<(), String> {
        if self.version != KNOBS_VERSION {
            return Err(format!("knobs of version {} (this rig reads version {KNOBS_VERSION})", self.version));
        }
        MonotoneCurve::new(&Curve { points: self.speed_to_pressure.clone() }).map_err(|e| format!("the speed → pressure curve: {}", say(&e)))?;
        if !(self.full_speed_px_per_s.is_finite() && self.full_speed_px_per_s > 0.0 && self.full_speed_px_per_s <= MAX_FULL_SPEED) {
            return Err(format!("the full speed must be above 0 and at most {MAX_FULL_SPEED} px/s"));
        }
        if !(self.string_px.is_finite() && (0.0..=MAX_STRING_PX).contains(&self.string_px)) {
            return Err(format!("the string must be 0 to {MAX_STRING_PX} px"));
        }
        if self.prediction_ms > MAX_PREDICTION_MS {
            return Err(format!("prediction must be at most {MAX_PREDICTION_MS} ms"));
        }
        for r in recipes {
            let tuned = self.tuned(r);
            tuned.validate().map_err(|e| format!("{}: {}", r.id.as_str(), say(&e)))?;
            for d in [Device::Mouse, Device::Pen] {
                self.hand_params(&tuned, d, 1.0).validate().map_err(|e| format!("the Hand ({d:?}): {}", say(&e)))?;
            }
        }
        let k = &self.raster;
        if !(k.spacing.is_finite() && (0.01..=4.0).contains(&k.spacing)) {
            return Err("the raster spacing must be 0.01 to 4 diameters".into());
        }
        if !(k.hardness.is_finite() && (0.0..=1.0).contains(&k.hardness)) {
            return Err("the raster hardness must be 0 to 1".into());
        }
        MonotoneCurve::new(&Curve { points: k.opacity.clone() }).map_err(|e| format!("the raster opacity curve: {}", say(&e)))?;
        Ok(())
    }

    /// `base` with this set's tapers, mouse curve (unless `base` draws at a set width) and body
    /// knobs (when it has knobs for it).
    pub fn tuned(&self, base: &Recipe) -> Recipe {
        let mut r = base.clone();
        let speed_to_pressure =
            if adapter::speed_sets_pressure(&base.hand) { Curve { points: self.speed_to_pressure.clone() } } else { base.hand.mouse.speed_to_pressure.clone() };
        r.hand.mouse = MouseHand { speed_to_pressure, taper_in: Length::Px(self.taper_in_px), taper_out: Length::Px(self.taper_out_px) };
        if let Some(k) = self.recipes.get(base.id.as_str()) {
            r.body.size = Length::Px(k.size_px);
            r.body.min_size_ratio = k.min_size_ratio;
            r.body.end_taper.length = Length::Px(k.end_taper_px);
        }
        r
    }

    /// The Hand's parameters for a stroke of `device` with the tuned `recipe` at `draw_scale`:
    /// `brush::hand`'s precedence, with this set laid over the recipe's override.
    pub fn hand_params(&self, recipe: &Recipe, device: Device, draw_scale: f64) -> HandParams {
        let mouse_like = matches!(device, Device::Mouse | Device::Touch);
        adapter::hand_params(&recipe.hand, device, draw_scale, |o| {
            if mouse_like {
                o.dejitter = Some(self.dejitter);
                o.stabiliser = Some(if self.string_px > 0.0 { Stabiliser::Pulled { px: self.string_px } } else { Stabiliser::None });
                o.prediction_ms = Some(self.prediction_ms);
            }
            o.tuning = Some(Tuning { min_cutoff_hz: self.min_cutoff_hz, beta: self.beta, ..Tuning::default() });
        })
    }

    /// The speed → pressure map the Hand reads for a device without pressure, for a stroke painted
    /// with `tuned` ([`Knobs::tuned`]): its curve, at the speed over this set's full speed.
    pub fn speed_map(&self, tuned: &Recipe) -> Result<SpeedToPressure, String> {
        let curve = MonotoneCurve::new(&tuned.hand.mouse.speed_to_pressure).map_err(|e| say(&e))?;
        let full = self.full_speed_px_per_s;
        Ok(Box::new(move |px_per_s: f64| curve.eval(px_per_s / full)))
    }

    /// The raster brush's opacity for a pressure.
    pub fn opacity_map(&self) -> Result<MonotoneCurve, String> {
        MonotoneCurve::new(&Curve { points: self.raster.opacity.clone() }).map_err(|e| say(&e))
    }
}

impl RecipeKnobs {
    /// A recipe's own values.
    pub fn of(r: &Recipe) -> RecipeKnobs {
        RecipeKnobs { size_px: px(r.body.size), min_size_ratio: r.body.min_size_ratio, end_taper_px: px(r.body.end_taper.length) }
    }
}
