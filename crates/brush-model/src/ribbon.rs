//! Strokes: the input a stroke is made from ([`StrokeInput`]) and what is stored ([`Ribbon`], its
//! linked [`Part`]s and [`Knot`]s) (CONCEPT §2.1, §2.11).

use fantasymapcraft_base::limits::MAX_EXTENT_MU_CEILING;
use fantasymapcraft_base::units::QUANTA_PER_MU;
use fantasymapcraft_base::{Limits, Mu, ObjectId, Quanta, Sample, Seed};
use fantasymapcraft_geom::GridPoint;
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

use crate::BrushModelError;
use crate::check::{bounded_list, count, int, positive, range, stored_struct, widest_limits};
use crate::recipe::Curve;

/// The most knots in one part of a ribbon (CONCEPT §2.1: the 64 KB bound applies per part).
pub const MAX_KNOTS_PER_PART: u64 = 2048;
/// The most linked parts in one ribbon.
pub const MAX_PARTS: u64 = 64;
/// The most samples in one [`StrokeInput`].
pub const MAX_SAMPLES: u64 = 1 << 17;
/// Tilt is stored in 1/65,536 turn; a quarter turn (lying flat) is this many.
pub const TILT_QUARTER_TURN: i16 = 16384;

/// A brush id as packs name it: 1 to 64 bytes of `a-z`, `0-9`, `.`, `_` and `-`.
#[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, JsonSchema)]
#[serde(transparent)]
pub struct BrushId(#[schemars(regex(pattern = "^[a-z0-9._-]{1,64}$"))] String);

impl BrushId {
    pub fn new(id: impl Into<String>) -> Result<Self, BrushModelError> {
        let id = id.into();
        let ok = (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b));
        if ok { Ok(Self(id)) } else { Err(BrushModelError::BadBrushId) }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for BrushId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::new(String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

/// The brush a stroke was painted with: a recipe and its version.
#[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrushRef {
    pub id: BrushId,
    pub version: u32,
}

/// What drew a stroke. `Synthetic` strokes come from a path and a seeded hand model (§2.1).
#[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Device {
    Pen,
    Mouse,
    Touch,
    Synthetic,
}

/// Whether a stack entry adds to its target or removes from it (CONCEPT §2.5, B.4).
#[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Add,
    Remove,
}

bounded_list!(max_samples, "samples", MAX_SAMPLES);
bounded_list!(max_knots, "parts.knots", MAX_KNOTS_PER_PART);
bounded_list!(max_parts, "parts", MAX_PARTS);

stored_struct! {
    /// A stroke's samples, calibrated, in map units with `y` down: the input of `brush.stroke`
    /// (CONCEPT §2.11).
    #[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct StrokeInput via RawStrokeInput = "RawStrokeInput", checked |s| s.validate(&widest_limits());
    {
        pub device: Device,
        /// 1 to [`MAX_SAMPLES`] samples, times never decreasing (a repeated time keeps the last
        /// sample).
        #[serde(deserialize_with = "max_samples")]
        pub samples: Vec<Sample>,
    }
}

impl StrokeInput {
    /// Checks the sample count, every sample's values ([`Sample::check`]), that every position is
    /// on the map and that times never go back: what is checked before any work (CONCEPT G2).
    pub fn validate(&self, limits: &Limits) -> Result<(), BrushModelError> {
        count("samples", self.samples.len(), 1, MAX_SAMPLES)?;
        for s in &self.samples {
            s.check()?;
            for v in [s.x, s.y] {
                let q = Mu(v).to_quanta().ok_or(BrushModelError::OutOfRange { field: "samples.position" })?;
                limits.check_coordinate(q).map_err(|e| BrushModelError::Geom(e.into()))?;
            }
        }
        if self.samples.windows(2).all(|w| matches!(w, [a, b] if a.t_ms <= b.t_ms)) {
            Ok(())
        } else {
            Err(BrushModelError::NotIncreasing { field: "samples.t_ms" })
        }
    }
}

stored_struct! {
    /// One knot: the conditioned input at a point of the spine, quantised (CONCEPT §2.1). Knots
    /// store inputs, not outputs: width, load and nib angle are computed from them by the brush.
    #[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[schemars(!try_from)]
    pub struct Knot via RawKnot = "RawKnot" + JsonSchema, checked |k| k.validate(&widest_limits());
    {
        /// Position on the map grid, in quanta.
        #[schemars(range(min = -crate::outline::MAX_COORDINATE, max = crate::outline::MAX_COORDINATE))]
        pub x: i64,
        #[schemars(range(min = -crate::outline::MAX_COORDINATE, max = crate::outline::MAX_COORDINATE))]
        pub y: i64,
        /// The material coordinate: arc length at drawing time in quanta, never recomputed;
        /// non-negative and never decreasing along the ribbon.
        #[schemars(range(min = 0))]
        pub u: i64,
        /// Milliseconds since the previous knot.
        pub dt_ms: u32,
        /// 0 to 65,535 for pressure 0 to 1.
        pub pressure: u16,
        /// Tilt from vertical in 1/65,536 turn, ±[`TILT_QUARTER_TURN`].
        #[schemars(range(min = -TILT_QUARTER_TURN, max = TILT_QUARTER_TURN))]
        pub tilt_x: i16,
        #[schemars(range(min = -TILT_QUARTER_TURN, max = TILT_QUARTER_TURN))]
        pub tilt_y: i16,
        /// Rotation about the pen's axis in 1/65,536 turn.
        pub twist: u16,
        /// Pointer speed in quanta per second.
        pub speed: u32,
    }
}

impl Knot {
    pub fn pos(&self) -> GridPoint {
        GridPoint::new(self.x, self.y)
    }

    /// Checks that the knot is within `limits`, its tilt no further than flat and its `u` not
    /// negative.
    pub fn validate(&self, limits: &Limits) -> Result<(), BrushModelError> {
        limits.check_coordinate(Quanta(self.x)).and_then(|()| limits.check_coordinate(Quanta(self.y))).map_err(|e| BrushModelError::Geom(e.into()))?;
        let quarter = TILT_QUARTER_TURN.unsigned_abs().into();
        int("knots.tilt", self.tilt_x.unsigned_abs().into(), 0, quarter)?;
        int("knots.tilt", self.tilt_y.unsigned_abs().into(), 0, quarter)?;
        if self.u < 0 { Err(BrushModelError::OutOfRange { field: "knots.u" }) } else { Ok(()) }
    }
}

stored_struct! {
    /// A stored part of a ribbon. Parts are a storage detail: a ribbon's parts are evaluated as
    /// one ribbon, with one body, one `u` axis, one load and one lattice (CONCEPT §2.1, B.4).
    #[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[schemars(!try_from)]
    pub struct Part via RawPart = "RawPart" + JsonSchema, checked |p| p.validate(&widest_limits());
    {
        /// 1 to [`MAX_KNOTS_PER_PART`] knots.
        #[serde(deserialize_with = "max_knots")]
        #[schemars(length(min = 1, max = MAX_KNOTS_PER_PART))]
        pub knots: Vec<Knot>,
    }
}

impl Part {
    /// Checks the knot count and every knot. Whether `u` keeps increasing is the ribbon's check.
    pub fn validate(&self, limits: &Limits) -> Result<(), BrushModelError> {
        count("parts.knots", self.knots.len(), 1, MAX_KNOTS_PER_PART)?;
        self.knots.iter().try_for_each(|k| k.validate(limits))
    }
}

stored_struct! {
    /// Edits after drawing: the live controls (D22). An absent value keeps the brush's own.
    #[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[schemars(!try_from)]
    pub struct Overrides via RawOverrides = "RawOverrides" + JsonSchema, checked |o| o.validate();
    {
        /// A factor on the brush's size, 1/64 to 64.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(range(min = 1.0 / 64.0, max = 64.0))]
        pub size_scale: Option<f64>,
        /// How strong the brush's rough edge is: 0 smooth, 1 as the brush has it, up to
        /// [`MAX_ROUGHNESS`]. Past 1 only a region's edge grows; a mark's counts as 1.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(range(min = 0.0, max = MAX_ROUGHNESS))]
        pub roughness: Option<f64>,
        /// 0 to 1.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(range(min = 0.0, max = 1.0))]
        pub softness: Option<f64>,
        /// The pressure mapping, in place of the brush's pressure curves.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub pressure: Option<Curve>,
        /// How far the stroke was moved since it was drawn, in quanta (R5 CO2b). Its knots are where
        /// it is now; its body is worked out where it was drawn and its edge's noise is read there,
        /// so a move changes neither. At most [`MAX_MOVED`] each way.
        #[serde(default, skip_serializing_if = "stayed")]
        #[schemars(inner(range(min = -MAX_MOVED, max = MAX_MOVED)))]
        pub moved: [i64; 2],
    }
}

/// The strongest [`Overrides::roughness`]: four times the brush's own.
pub const MAX_ROUGHNESS: f64 = 4.0;

/// The furthest anything on a map can have been moved, in quanta: from one side of the widest map
/// to the other.
pub const MAX_MOVED: i64 = 2 * MAX_EXTENT_MU_CEILING * QUANTA_PER_MU;

pub(crate) fn stayed(moved: &[i64; 2]) -> bool {
    *moved == [0; 2]
}

pub(crate) fn check_moved(field: &'static str, moved: [i64; 2]) -> Result<(), BrushModelError> {
    if moved.iter().all(|v| (-MAX_MOVED..=MAX_MOVED).contains(v)) { Ok(()) } else { Err(BrushModelError::OutOfRange { field }) }
}

impl Overrides {
    pub fn validate(&self) -> Result<(), BrushModelError> {
        check_moved("overrides.moved", self.moved)?;
        if let Some(s) = self.size_scale {
            range("overrides.size_scale", s, 1.0 / 64.0, 64.0)?;
        }
        if let Some(r) = self.roughness {
            range("overrides.roughness", r, 0.0, MAX_ROUGHNESS)?;
        }
        if let Some(s) = self.softness {
            range("overrides.softness", s, 0.0, 1.0)?;
        }
        if let Some(c) = &self.pressure {
            c.validate()?;
        }
        Ok(())
    }
}

stored_struct! {
    /// A stroke as stored: knots written by the Hand, and everything its result depends on
    /// (CONCEPT §2.1).
    #[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[schemars(!try_from)]
    pub struct Ribbon via RawRibbon = "RawRibbon" + JsonSchema, checked |r| r.validate(&widest_limits());
    {
        pub id: ObjectId,
        pub brush: BrushRef,
        pub seed: Seed,
        /// The version of the Hand that wrote the knots.
        pub hand_version: u32,
        pub mode: Mode,
        /// Map units per screen pixel at the first sample; sets tolerances. Finite and positive.
        #[schemars(extend("exclusiveMinimum" = 0))]
        pub draw_scale: f64,
        /// The lattice pitch in quanta, fixed when drawn ([`crate::Recipe::lattice_pitch`]); 0
        /// when the brush has no lattice. Size overrides and linked parts do not change it (B.3).
        pub lattice_pitch: u32,
        pub device: Device,
        /// 1 to [`MAX_PARTS`] linked parts: one ribbon.
        #[serde(deserialize_with = "max_parts")]
        #[schemars(length(min = 1, max = MAX_PARTS))]
        pub parts: Vec<Part>,
        #[serde(default, skip_serializing_if = "is_default")]
        pub overrides: Overrides,
    }
}

fn is_default(o: &Overrides) -> bool {
    *o == Overrides::default()
}

impl Ribbon {
    /// Every knot, across the linked parts, in order.
    pub fn knots(&self) -> impl Iterator<Item = &Knot> {
        self.parts.iter().flat_map(|p| &p.knots)
    }

    /// Checks the part and knot counts, that every knot is on the map and in range, that `u`
    /// never decreases across the parts, the draw scale and the overrides.
    /// A moved ribbon's knots must also have been on a map where they were drawn.
    pub fn validate(&self, limits: &Limits) -> Result<(), BrushModelError> {
        positive("draw_scale", self.draw_scale, f64::MAX)?;
        count("parts", self.parts.len(), 1, MAX_PARTS)?;
        for p in &self.parts {
            p.validate(limits)?;
        }
        let mut u = 0;
        for k in self.knots() {
            if k.u < u {
                return Err(BrushModelError::NotIncreasing { field: "knots.u" });
            }
            u = k.u;
        }
        self.overrides.validate()?;
        if !stayed(&self.overrides.moved) {
            let widest = widest_limits();
            self.as_drawn().try_for_each(|k| k.pos().check(&widest))?;
        }
        Ok(())
    }

    /// The knots where they were drawn: where they are, less how far the ribbon was moved since.
    pub fn as_drawn(&self) -> impl Iterator<Item = Knot> {
        let [x, y] = self.overrides.moved;
        self.knots().map(move |k| Knot { x: k.x.saturating_sub(x), y: k.y.saturating_sub(y), ..*k })
    }
}
