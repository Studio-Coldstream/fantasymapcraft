//! Labels: text placed on the map at a point or along a curve (architecture §2.3; HP-07; N-W-13,
//! N-S-11), stored as intent. Shaping, the path, glyph outlines and the halo are derived (`text`,
//! TE1; `derive`, TE2), never stored.
//!
//! A label names its text style by [`RefId`] (styles live in the look; `pack` resolves them, as
//! for symbols, r5-plan §3.5). Anchors bound to another object (a river's course, a realm's
//! middle) are not here yet.

use fantasymapcraft_base::{Limits, ObjectId};
use fantasymapcraft_geom::GridPoint;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::check::{bounded_point_list, bounded_str, count, point, range, serialize_points, stored_struct, text};
use crate::{DocError, RefId};

/// The longest label text, in bytes.
pub const MAX_LABEL_TEXT: u64 = 1024;
/// The most points of a label's curve.
pub const MAX_CURVE_POINTS: u64 = 4096;
/// The least and most a label's size is scaled from its style's.
pub const MIN_SIZE_SCALE: f64 = 1.0 / 16.0;
pub const MAX_SIZE_SCALE: f64 = 16.0;
/// The least and most extra letter spacing, in ems.
pub const MIN_LETTER_SPACING: f64 = -0.5;
pub const MAX_LETTER_SPACING: f64 = 4.0;
/// The most a label's letters are thickened, in ems.
pub const MAX_LETTER_WEIGHT: f64 = 0.2;
/// The narrowest and the widest halo a label may ask for, in ems.
pub const MIN_LABEL_HALO: f64 = 0.005;
pub const MAX_LABEL_HALO: f64 = 0.5;
/// The furthest a label is set off its point or curve, in map units, either way.
pub const MAX_LABEL_OFFSET_MU: f64 = 10_000.0;

bounded_str!(label_text, "label text", MAX_LABEL_TEXT);
bounded_point_list!(curve_points, "label curve", MAX_CURVE_POINTS);

/// Where a label sits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum LabelAnchor {
    /// At a point, turned by [`LabelOverrides::rotation`].
    Point(
        #[serde(with = "point")]
        #[schemars(with = "fantasymapcraft_brush_model::outline::Position")]
        GridPoint,
    ),
    /// Along a curve the user drew, through these points (2 to [`MAX_CURVE_POINTS`], at least two
    /// distinct; smoothed when it is laid out). Text reads along it from the first point, and
    /// flips when that would put it upside down.
    Curve(
        #[serde(serialize_with = "serialize_points", deserialize_with = "curve_points")]
        #[schemars(with = "Vec<fantasymapcraft_brush_model::outline::Position>", length(min = 2, max = MAX_CURVE_POINTS))]
        Vec<GridPoint>,
    ),
}

impl LabelAnchor {
    /// The anchor's points.
    pub fn points(&self) -> &[GridPoint] {
        match self {
            LabelAnchor::Point(p) => std::slice::from_ref(p),
            LabelAnchor::Curve(c) => c,
        }
    }
}

/// How a label's lines line up with its anchor: at its start, centred on it, or at its end
/// (along a curve, where on the curve the text sits).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Start,
    #[default]
    Centre,
    End,
}

stored_struct! {
    /// What one label changes from its style; `None` keeps the style's value.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct LabelOverrides via RawLabelOverrides = "RawLabelOverrides", checked |o| o.validate();
    {
        /// The style's size times this, [`MIN_SIZE_SCALE`] to [`MAX_SIZE_SCALE`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(range(min = MIN_SIZE_SCALE, max = MAX_SIZE_SCALE))]
        pub size_scale: Option<f64>,
        /// Clockwise point-label turn in `object::ROTATION_STEPS` per turn; curves turn their points instead.
        #[serde(default, skip_serializing_if = "is_zero_rotation")]
        pub rotation: u16,
        /// Letter spacing in ems, [`MIN_LETTER_SPACING`] to [`MAX_LETTER_SPACING`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(range(min = MIN_LETTER_SPACING, max = MAX_LETTER_SPACING))]
        pub letter_spacing: Option<f64>,
        /// How much thicker than their face's the letters' strokes are, in ems, 0 to [`MAX_LETTER_WEIGHT`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(range(min = 0.0, max = MAX_LETTER_WEIGHT))]
        pub weight: Option<f64>,
        /// Drawn without its style's halo, so on whatever lies beneath.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub bare: bool,
        /// How wide its halo is, in ems, [`MIN_LABEL_HALO`] to [`MAX_LABEL_HALO`]; its style's when `None`. Not with `bare`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(range(min = MIN_LABEL_HALO, max = MAX_LABEL_HALO))]
        pub halo: Option<f64>,
        /// The colour of its halo, sRGB with straight alpha, 8 bits a channel; its style's when `None`. Not with `bare`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub halo_colour: Option<[u8; 4]>,
        /// How far the text is set off its point or curve, in map units, at most
        /// [`MAX_LABEL_OFFSET_MU`] either way. Positive is above the text as it reads: up from a
        /// point; along a curve, to the left looking the way the label reads, which for a curve
        /// drawn right to left (followed the other way so the label reads upright) is to the right
        /// of its stored points.
        #[serde(default)]
        #[schemars(range(min = -MAX_LABEL_OFFSET_MU, max = MAX_LABEL_OFFSET_MU))]
        pub offset_mu: f64,
        /// Read the other way along the curve than upright reading would choose.
        #[serde(default)]
        pub flip: bool,
    }
}

fn is_zero_rotation(rotation: &u16) -> bool {
    *rotation == 0
}

impl LabelOverrides {
    pub fn validate(&self) -> Result<(), DocError> {
        if let Some(s) = self.size_scale {
            range("label size", s, MIN_SIZE_SCALE, MAX_SIZE_SCALE)?;
        }
        if let Some(s) = self.letter_spacing {
            range("label letter spacing", s, MIN_LETTER_SPACING, MAX_LETTER_SPACING)?;
        }
        if let Some(w) = self.weight {
            range("label letter weight", w, 0.0, MAX_LETTER_WEIGHT)?;
        }
        if self.bare && (self.halo.is_some() || self.halo_colour.is_some()) {
            return Err(DocError::OutOfRange { field: "label halo" });
        }
        if let Some(h) = self.halo {
            range("label halo", h, MIN_LABEL_HALO, MAX_LABEL_HALO)?;
        }
        range("label offset", self.offset_mu, -MAX_LABEL_OFFSET_MU, MAX_LABEL_OFFSET_MU)
    }
}

stored_struct! {
    /// A label (see the [module](self) docs).
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Label via RawLabel = "RawLabel", checked |l| l.validate();
    {
        /// 1 to [`MAX_LABEL_TEXT`] bytes of any script; line breaks (`\n`) are its only control
        /// characters.
        #[serde(deserialize_with = "label_text")]
        #[schemars(length(min = 1, max = MAX_LABEL_TEXT))]
        pub text: String,
        /// The text style, in the look.
        pub style: RefId,
        pub anchor: LabelAnchor,
        #[serde(default)]
        pub align: Align,
        #[serde(default)]
        pub overrides: LabelOverrides,
        /// The object it names, when a pointer line runs from it to that object (R6 C8): drawn
        /// where the label stands away from it. A reference the map does not check; one to an object
        /// the map no longer has draws no line.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub leader: Option<ObjectId>,
    }
}

impl Label {
    /// Checks the text, the anchor's point count and the overrides; the anchor's coordinates are
    /// checked against the map's limits by the payload ([`Label::check_limits`]).
    pub fn validate(&self) -> Result<(), DocError> {
        text("label text", &self.text, MAX_LABEL_TEXT)?;
        if self.text.is_empty() {
            return Err(DocError::BadText { field: "label text" });
        }
        if self.text.chars().any(|c| c.is_control() && c != '\n') {
            return Err(DocError::BadText { field: "label text" });
        }
        if let LabelAnchor::Curve(points) = &self.anchor {
            if self.overrides.rotation != 0 {
                return Err(DocError::OutOfRange { field: "curve label rotation" });
            }
            count("label curve", points.len(), 2, MAX_CURVE_POINTS)?;
            let first = points.first().copied();
            if !points.iter().any(|p| Some(*p) != first) {
                return Err(DocError::OutOfRange { field: "label curve" });
            }
        }
        self.overrides.validate()
    }

    /// Checks the anchor against the map's limits.
    pub fn check_limits(&self, limits: &Limits) -> Result<(), DocError> {
        self.anchor.points().iter().try_for_each(|p| p.check(limits))?;
        Ok(())
    }
}
