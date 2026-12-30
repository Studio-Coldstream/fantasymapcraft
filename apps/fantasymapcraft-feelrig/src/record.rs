//! Recordings: every stroke the rig drew, with what it was drawn with, as one versioned JSON file
//! (`target/feelrig/recording-<ms>.json`), read back by `replay` and by issue #44's batching test.
//!
//! A recording holds the map, the stamping method, the knobs, the land's blind A/B mapping (which
//! wet edge the window called A and which B, so a blind answer can be decoded; D60), and per
//! stroke its side, recipe and view, the `brush-model` [`StrokeInput`] (device and samples) and the
//! frame boundaries (how many samples each frame drained). A recording written before the mapping
//! was recorded still reads, without it. Reading is **bounded** (at most [`MAX_BYTES`], [`MAX_STROKES`]
//! strokes, [`MAX_TOTAL_SAMPLES`] samples, and each input within `brush-model`'s limits) and
//! **strict**: another format or version, an unknown field, or frames that do not add up to the
//! samples are refused.

use fantasymapcraft_brush_model::StrokeInput;
use serde::{Deserialize, Serialize};

use crate::input::Stamping;
use crate::knobs::Knobs;
use crate::land::LandWet;
use crate::view::{MapRect, View};
use crate::{RECIPES, Side};

/// The file's format name.
pub const FORMAT: &str = "fantasymapcraft-feelrig-recording";
/// The version this rig writes and reads.
pub const VERSION: u32 = 1;
/// The largest file read, in bytes.
pub const MAX_BYTES: usize = 256 << 20;
/// The most strokes in one recording.
pub const MAX_STROKES: usize = 100_000;
/// The most samples in one recording, over all its strokes.
pub const MAX_TOTAL_SAMPLES: usize = 8 << 20;

/// How a stroke ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrokeEnd {
    /// Pen-up: committed.
    Up,
    /// Esc: dropped.
    Cancelled,
    /// Ended by the rig at the last sample it kept (the queue overflowed or the Hand refused a
    /// sample): committed.
    Cut,
}

/// One stroke.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordedStroke {
    pub side: Side,
    /// A development recipe's id.
    pub recipe: String,
    pub view: View,
    pub input: StrokeInput,
    /// Samples drained per frame, in order; they add up to the input's samples.
    pub frames: Vec<u32>,
    pub end: StrokeEnd,
}

/// A recording (see the [module](self) docs).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recording {
    pub format: String,
    pub version: u32,
    pub stamping: Stamping,
    pub map: MapRect,
    pub knobs: Knobs,
    /// The land's wet edges in the order the window named them: the one shown as A, then B.
    /// `None` in a recording made before the mapping was recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub land_ab: Option<[LandWet; 2]>,
    pub strokes: Vec<RecordedStroke>,
}

/// Only the head, read first, so another version is refused before its fields are.
#[derive(Deserialize)]
struct Head {
    format: String,
    version: u32,
}

impl Recording {
    /// An empty recording of a rig on `map` with `knobs`, whose window names the land's wet edges
    /// `land_ab` (A, then B).
    pub fn new(map: MapRect, knobs: Knobs, land_ab: [LandWet; 2]) -> Recording {
        Recording { format: FORMAT.into(), version: VERSION, stamping: Stamping::FrameSpread, map, knobs, land_ab: Some(land_ab), strokes: Vec::new() }
    }

    /// The wet edge the window called `label` (`A` or `B`, either case) while this was recorded;
    /// refused for another label, and for a recording made before the mapping was recorded.
    pub fn land_variant(&self, label: &str) -> Result<LandWet, String> {
        let i = match label {
            "A" | "a" => 0,
            "B" | "b" => 1,
            _ => return Err(format!("{label} is not A or B")),
        };
        let ab = self.land_ab.ok_or("this recording was made before recordings said which land wet edge was A and which B")?;
        Ok(ab[i])
    }

    /// The recording as JSON.
    pub fn to_json(&self) -> Result<Vec<u8>, String> {
        serde_json::to_vec(self).map_err(|e| format!("the recording could not be written: {e}"))
    }

    /// Reads a recording (see the [module](self) docs).
    pub fn read(bytes: &[u8], recipes: &[fantasymapcraft_brush_model::Recipe]) -> Result<Recording, String> {
        if bytes.len() > MAX_BYTES {
            return Err(format!("the recording is larger than {MAX_BYTES} bytes"));
        }
        let head: Head = serde_json::from_slice(bytes).map_err(|e| format!("not a feel rig recording: {e}"))?;
        if head.format != FORMAT {
            return Err(format!("not a feel rig recording (format \"{}\")", head.format.chars().take(64).collect::<String>()));
        }
        if head.version != VERSION {
            return Err(format!("a recording of version {}; this rig reads version {VERSION}", head.version));
        }
        let r: Recording = serde_json::from_slice(bytes).map_err(|e| format!("the recording is not valid: {e}"))?;
        r.check(recipes)?;
        Ok(r)
    }

    /// The checks beyond the types'.
    pub fn check(&self, recipes: &[fantasymapcraft_brush_model::Recipe]) -> Result<(), String> {
        self.map.validate()?;
        self.knobs.validate(recipes)?;
        if self.strokes.len() > MAX_STROKES {
            return Err(format!("more than {MAX_STROKES} strokes"));
        }
        let mut total = 0usize;
        for (i, s) in self.strokes.iter().enumerate() {
            let n = i + 1;
            if !RECIPES.contains(&s.recipe.as_str()) {
                return Err(format!("stroke {n}: an unknown recipe"));
            }
            s.view.validate().map_err(|e| format!("stroke {n}: {e}"))?;
            total = total.saturating_add(s.input.samples.len());
            if total > MAX_TOTAL_SAMPLES {
                return Err(format!("more than {MAX_TOTAL_SAMPLES} samples"));
            }
            let framed = s.frames.iter().try_fold(0usize, |a, &f| a.checked_add(f as usize));
            if framed != Some(s.input.samples.len()) {
                return Err(format!("stroke {n}: its frames do not add up to its samples"));
            }
        }
        Ok(())
    }
}
