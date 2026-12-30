//! The Hand's parameters and the defaults of each device (CONCEPT §2.7, the D-s table).
//!
//! **Precedence.** [`DeviceDefaults::for_device`] gives the device's row of the table.
//! [`DeviceDefaults::resolve`] lays a brush's [`HandOverride`] over it: a field the brush sets wins
//! over the device default, a field it leaves out keeps the default. `Synthetic` is the exception:
//! an agent's samples are never de-jittered, stabilised or predicted, whatever the brush says, so
//! that a path given exactly is drawn exactly.

use serde::{Deserialize, Serialize};

use crate::error::HandError;

/// The least de-jitter strength above 0 (which is none). The cutoff is divided by the strength, so
/// a strength nearer 0 would send the cutoff past what an `f64` holds.
pub const MIN_DEJITTER: f64 = 1.0e-3;
/// "Light" de-jitter (the pen default): the 1€ filter's minimum cutoff is `1 / 0.2 = 5 Hz`.
pub const DEJITTER_LIGHT: f64 = 0.2;
/// "Medium" de-jitter (the mouse and touch default): a minimum cutoff of `1 / 0.5 = 2 Hz`.
pub const DEJITTER_MEDIUM: f64 = 0.5;
/// The mouse's "short" pulled string, in screen pixels.
pub const MOUSE_STRING_PX: f64 = 6.0;
/// The mouse and touch default in- and out-taper, in screen pixels.
pub const MOUSE_TAPER_PX: f64 = 24.0;
/// One frame, in milliseconds: the default prediction and its default cap.
pub const ONE_FRAME_MS: u32 = 16;

/// The longest pulled string, in screen pixels (as `brush-model`'s `Stabiliser::Pulled`).
pub const MAX_STRING_PX: f64 = 256.0;
/// The largest `prediction_ms` (as `brush-model`'s `Hand`).
pub const MAX_PREDICTION_MS: u32 = 100;
/// The longest taper, in screen pixels.
pub const MAX_TAPER_PX: f64 = 4096.0;
/// The longest frame [`Tuning::frame_ms`] may name, in milliseconds.
pub const MAX_FRAME_MS: f64 = 16.0;

/// The range of [`Tuning::min_cutoff_hz`] and [`Tuning::d_cutoff_hz`], in Hz. The lower bound keeps
/// every time constant at most `1 / (2π × 0.01) ≈ 16 s`, so with a time step of at least
/// [`crate::MIN_DT_MS`] the smoothing factor stays above zero (the tip always moves towards the
/// pen) and the lag reported in milliseconds stays finite.
pub const MIN_CUTOFF_HZ: f64 = 0.01;
pub const MAX_CUTOFF_HZ: f64 = 1000.0;
/// The largest [`Tuning::beta`].
pub const MAX_BETA: f64 = 1000.0;
/// The range of [`Tuning::spacing_px`], in screen pixels.
pub const MIN_SPACING_PX: f64 = 1.0 / 64.0;
pub const MAX_SPACING_PX: f64 = 1024.0;
/// The largest [`Tuning::adaptive_tau_ms`], in milliseconds.
pub const MAX_ADAPTIVE_TAU_MS: f64 = 10_000.0;
/// The range of [`Tuning::adaptive_ref_speed`], in screen pixels per second.
pub const MIN_ADAPTIVE_REF_SPEED: f64 = 1.0;
pub const MAX_ADAPTIVE_REF_SPEED: f64 = 1.0e6;
/// The shortest frame [`Tuning::frame_ms`] may name, in milliseconds.
pub const MIN_FRAME_MS: f64 = 0.125;

/// What kind of device drew the stroke (mirrors `brush-model`'s `Device`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Device {
    Pen,
    Mouse,
    Touch,
    /// An agent or a generated path: no filtering, pressure as given.
    Synthetic,
}

impl Device {
    pub const ALL: [Device; 4] = [Device::Pen, Device::Mouse, Device::Touch, Device::Synthetic];
}

/// How the de-jittered pointer is steadied. Both are causal: nothing waits for a later sample.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Stabiliser {
    None,
    /// A string `px` screen pixels long (more than 0, up to [`MAX_STRING_PX`]) pulled behind the
    /// pointer: the tip moves only when the string is taut.
    Pulled {
        px: f64,
    },
    /// An exponential pull, 0 (none) to 1, whose time constant shortens as the pointer speeds up
    /// ([`Tuning::adaptive_tau_ms`], [`Tuning::adaptive_ref_speed`]).
    Adaptive {
        strength: f64,
    },
}

/// The tapers of a mouse or touch stroke, in screen pixels; 0 is none. See [`crate::taper`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MouseTaper {
    /// Written into knots by the Hand (0 to [`MAX_TAPER_PX`]).
    #[serde(rename = "in")]
    pub in_px: f64,
    /// Applied by the evaluator at the ribbon's current end, never written into knots.
    #[serde(rename = "out")]
    pub out_px: f64,
}

impl MouseTaper {
    pub const NONE: MouseTaper = MouseTaper { in_px: 0.0, out_px: 0.0 };
}

/// The constants behind the named strengths, as fields so that the feel rig can change them from
/// the command line. Changing one changes the knots: a shipped change needs a new
/// [`crate::HAND_VERSION`]. Every field has a closed range, checked by [`HandParams::validate`],
/// within which every value the Hand computes or reports is finite.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tuning {
    /// The 1€ filter's minimum cutoff at de-jitter strength 1, in Hz ([`MIN_CUTOFF_HZ`] to
    /// [`MAX_CUTOFF_HZ`]). At strength `s` the cutoff is `(min_cutoff_hz + beta × speed) / s`.
    pub min_cutoff_hz: f64,
    /// The 1€ filter's speed coefficient at strength 1, in Hz per (screen pixel per second); 0 to
    /// [`MAX_BETA`].
    pub beta: f64,
    /// The cutoff of the speed estimate, in Hz ([`MIN_CUTOFF_HZ`] to [`MAX_CUTOFF_HZ`]). The
    /// estimate is also the knots' `speed` and the input of the mouse's speed-to-pressure map.
    pub d_cutoff_hz: f64,
    /// The knot spacing, in screen pixels at the sample's own scale ([`MIN_SPACING_PX`] to
    /// [`MAX_SPACING_PX`]): a knot closer than this to the knot before it stays loose and follows
    /// the pen.
    pub spacing_px: f64,
    /// The adaptive stabiliser's time constant at strength 1 and at rest, in milliseconds; 0 to
    /// [`MAX_ADAPTIVE_TAU_MS`].
    pub adaptive_tau_ms: f64,
    /// The speed, in screen pixels per second, at which the adaptive stabiliser's time constant
    /// has halved ([`MIN_ADAPTIVE_REF_SPEED`] to [`MAX_ADAPTIVE_REF_SPEED`]).
    pub adaptive_ref_speed: f64,
    /// One frame, in milliseconds ([`MIN_FRAME_MS`] to [`MAX_FRAME_MS`]): prediction never reaches
    /// further ahead than this.
    pub frame_ms: f64,
}

impl Default for Tuning {
    fn default() -> Self {
        Self { min_cutoff_hz: 1.0, beta: 0.01, d_cutoff_hz: 4.0, spacing_px: 4.0, adaptive_tau_ms: 100.0, adaptive_ref_speed: 200.0, frame_ms: 16.0 }
    }
}

/// Everything the Hand's result depends on besides the samples and the speed-to-pressure map.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandParams {
    /// The 1€ filter's strength: 0 (none), or [`MIN_DEJITTER`] to 1.
    pub dejitter: f64,
    pub stabiliser: Stabiliser,
    /// How far ahead the tip is predicted, 0 to [`MAX_PREDICTION_MS`]; the Hand uses the lesser
    /// of this and one frame.
    pub prediction_ms: u32,
    /// Used by `Mouse` and `Touch` only.
    pub mouse: MouseTaper,
    #[serde(default)]
    pub tuning: Tuning,
}

/// What a brush's recipe sets of the Hand; `None` keeps the device default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HandOverride {
    pub dejitter: Option<f64>,
    pub stabiliser: Option<Stabiliser>,
    pub prediction_ms: Option<u32>,
    pub mouse: Option<MouseTaper>,
    pub tuning: Option<Tuning>,
}

/// The device defaults of CONCEPT §2.7.
pub struct DeviceDefaults;

impl DeviceDefaults {
    /// The device's row of the table, with "light", "medium", "short" and the tapers made concrete
    /// by this module's constants.
    pub fn for_device(device: Device) -> HandParams {
        let tuning = Tuning::default();
        match device {
            Device::Pen => HandParams { dejitter: DEJITTER_LIGHT, stabiliser: Stabiliser::None, prediction_ms: ONE_FRAME_MS, mouse: MouseTaper::NONE, tuning },
            Device::Mouse => HandParams {
                dejitter: DEJITTER_MEDIUM,
                stabiliser: Stabiliser::Pulled { px: MOUSE_STRING_PX },
                prediction_ms: ONE_FRAME_MS,
                mouse: MouseTaper { in_px: MOUSE_TAPER_PX, out_px: MOUSE_TAPER_PX },
                tuning,
            },
            Device::Touch => HandParams {
                dejitter: DEJITTER_MEDIUM,
                stabiliser: Stabiliser::None,
                prediction_ms: ONE_FRAME_MS,
                mouse: MouseTaper { in_px: MOUSE_TAPER_PX, out_px: MOUSE_TAPER_PX },
                tuning,
            },
            Device::Synthetic => HandParams { dejitter: 0.0, stabiliser: Stabiliser::None, prediction_ms: 0, mouse: MouseTaper::NONE, tuning },
        }
    }

    /// The device's defaults with the brush's settings laid over them (the module's precedence
    /// rule). The result is not yet checked: [`crate::Hand::new`] does that.
    pub fn resolve(device: Device, brush: &HandOverride) -> HandParams {
        let d = Self::for_device(device);
        let tuning = brush.tuning.unwrap_or(d.tuning);
        if device == Device::Synthetic {
            return HandParams { tuning, ..d };
        }
        HandParams {
            dejitter: brush.dejitter.unwrap_or(d.dejitter),
            stabiliser: brush.stabiliser.unwrap_or(d.stabiliser),
            prediction_ms: brush.prediction_ms.unwrap_or(d.prediction_ms),
            mouse: brush.mouse.unwrap_or(d.mouse),
            tuning,
        }
    }
}

fn within(field: &'static str, v: f64, lo: f64, hi: f64) -> Result<(), HandError> {
    if v.is_finite() && (lo..=hi).contains(&v) { Ok(()) } else { Err(HandError::Parameter { field }) }
}

fn positive(field: &'static str, v: f64, hi: f64) -> Result<(), HandError> {
    if v.is_finite() && v > 0.0 && v <= hi { Ok(()) } else { Err(HandError::Parameter { field }) }
}

impl HandParams {
    /// Checks every value against its range.
    pub fn validate(&self) -> Result<(), HandError> {
        if self.dejitter != 0.0 {
            within("dejitter", self.dejitter, MIN_DEJITTER, 1.0)?;
        }
        match self.stabiliser {
            Stabiliser::None => {}
            Stabiliser::Pulled { px } => positive("stabiliser.pulled.px", px, MAX_STRING_PX)?,
            Stabiliser::Adaptive { strength } => within("stabiliser.adaptive.strength", strength, 0.0, 1.0)?,
        }
        if self.prediction_ms > MAX_PREDICTION_MS {
            return Err(HandError::Parameter { field: "prediction_ms" });
        }
        within("mouse.in", self.mouse.in_px, 0.0, MAX_TAPER_PX)?;
        within("mouse.out", self.mouse.out_px, 0.0, MAX_TAPER_PX)?;
        let t = &self.tuning;
        within("tuning.min_cutoff_hz", t.min_cutoff_hz, MIN_CUTOFF_HZ, MAX_CUTOFF_HZ)?;
        within("tuning.beta", t.beta, 0.0, MAX_BETA)?;
        within("tuning.d_cutoff_hz", t.d_cutoff_hz, MIN_CUTOFF_HZ, MAX_CUTOFF_HZ)?;
        within("tuning.spacing_px", t.spacing_px, MIN_SPACING_PX, MAX_SPACING_PX)?;
        within("tuning.adaptive_tau_ms", t.adaptive_tau_ms, 0.0, MAX_ADAPTIVE_TAU_MS)?;
        within("tuning.adaptive_ref_speed", t.adaptive_ref_speed, MIN_ADAPTIVE_REF_SPEED, MAX_ADAPTIVE_REF_SPEED)?;
        within("tuning.frame_ms", t.frame_ms, MIN_FRAME_MS, MAX_FRAME_MS)
    }
}
