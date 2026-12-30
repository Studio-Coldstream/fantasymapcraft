//! Input samples (architecture §7.1): one type for pen, mouse and touch input, used by the UI, the
//! stroke recorder, CLI and MCP input and the tests.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::message::{Explain, Message};

/// One input sample, read strictly: an unknown field (a misspelt `pressure`) is refused, not
/// dropped. Its position is in map units and `scale` is the view scale when it was taken
/// (map units per screen pixel), because a stroke's tolerance and the Hand's dynamics depend on
/// how far the view was zoomed at each sample.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    /// Milliseconds since the origin of the [`crate::Clock`] that stamped it.
    pub t_ms: f64,
    /// Position in map units.
    pub x: f64,
    pub y: f64,
    /// Map units per screen pixel at this sample; positive.
    pub scale: f64,
    /// Pen pressure, 0 to 1, where the device reports it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressure: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt: Option<Tilt>,
    /// Rotation of the pen about its own axis, in turns, from 0 up to (not including) 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub twist: Option<f32>,
    pub tool: Tool,
}

/// Pen tilt from vertical along the screen's x and y axes, in turns (−0.25 to 0.25; a quarter turn
/// lies flat).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tilt {
    pub x: f32,
    pub y: f32,
}

/// What produced the sample.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tool {
    Mouse,
    Pen,
    /// The eraser end of a pen.
    Eraser,
    Touch,
}

/// Why a sample was refused.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadSample {
    /// The time, position or scale is not finite, or the scale is not positive.
    NotFinite,
    /// Pressure, tilt or twist is outside its range.
    OutOfRange,
}

impl Sample {
    /// `Ok` if every value is finite and in range: what input is checked against before any work
    /// (CONCEPT G2).
    pub fn check(&self) -> Result<(), BadSample> {
        let finite = [self.t_ms, self.x, self.y, self.scale].iter().all(|v| v.is_finite());
        if !finite || self.scale <= 0.0 {
            return Err(BadSample::NotFinite);
        }
        let unit = |v: f32| (0.0..=1.0).contains(&v);
        let tilt = |v: f32| (-0.25..=0.25).contains(&v);
        let ok = self.pressure.is_none_or(unit) && self.twist.is_none_or(|v| (0.0..1.0).contains(&v)) && self.tilt.is_none_or(|t| tilt(t.x) && tilt(t.y));
        if ok { Ok(()) } else { Err(BadSample::OutOfRange) }
    }
}

impl Explain for BadSample {
    fn message(&self) -> Message {
        match self {
            BadSample::NotFinite => Message::new("An input sample has a time, position or zoom that is not a finite number."),
            BadSample::OutOfRange => Message::new("An input sample has a pressure, tilt or twist outside its range."),
        }
    }
}

impl fmt::Display for BadSample {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for BadSample {}
