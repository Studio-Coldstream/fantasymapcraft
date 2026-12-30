//! Brush recipes: the closed, versioned term set of CONCEPT §2.2 (four parts: hand, dynamics, body
//! and edge, with the optional lattice and deposit), as packs write them (architecture §6.5).
//!
//! The term set is closed: a recipe names only the terms below, and a file that names another is
//! refused. It is versioned by [`Recipe::format`], not by `#[non_exhaustive]`: a stored recipe says
//! which term set it was written in, and this build reads only [`RECIPE_FORMAT`]. Not in this term
//! set (v1, D22): wet-wash terms (rim, pooling, granulation), whole-stroke inputs such as
//! `Progress`, the `emit` stamps of scatter and line brushes, and body `satellites`.
//!
//! Static validation only ([`Recipe::validate`]): value ranges, the lattice rule and the lattice
//! pitch and cell budget of CONCEPT B.3. Nothing here evaluates a brush. Every constrained part of a
//! recipe has its own `validate`, which reading it runs, so no part is read unchecked on its own
//! either; lists are read up to their caps only.

use fantasymapcraft_base::{Mu, QUANTA_PER_MU};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::BrushId;
use crate::BrushModelError;
use crate::check::{bounded_list, checked_enum, count, int, positive, range, stored_struct};

/// The recipe term-set version this build reads and writes.
pub const RECIPE_FORMAT: u32 = 1;

/// The longest length a recipe may state, in screen pixels.
pub const MAX_LENGTH_PX: f64 = 4096.0;
/// The longest length a recipe may state, in map units.
pub const MAX_LENGTH_MU: f64 = 1_048_576.0;
/// The most dynamics maps a recipe may have.
pub const MAX_DYNAMICS: u64 = 16;
/// The most edge or deposit terms a recipe may have, each.
pub const MAX_TERMS: u64 = 8;
/// The most points a [`Curve`] may have (CONCEPT §2.2).
pub const MAX_CURVE_POINTS: u64 = 8;
/// The most tone levels a deposit may have.
pub const MAX_LEVELS: u64 = 8;
/// The finest lattice a recipe may ask for, in cells across the brush.
pub const MAX_CELLS_ACROSS: u16 = 1024;
/// The largest `budget.max_cells` a recipe may state.
pub const MAX_CELLS: u64 = 1 << 24;
/// The narrowest elliptical nib: aspect `q = minor ÷ major` (CONCEPT B.6, `q_min`).
pub const MIN_NIB_ASPECT: f64 = 1.0 / 16.0;
/// The reference stroke of the cell budget (B.3) is straight and this many reference diameters long.
pub const REFERENCE_STROKE_DIAMETERS: i64 = 32;
/// The view scale (map units per screen pixel) at which pack validation measures a recipe whose
/// size is in screen pixels.
pub const REFERENCE_DRAW_SCALE: f64 = 1.0;

bounded_list!(max_dynamics, "dynamics", MAX_DYNAMICS);
bounded_list!(max_edge, "edge", MAX_TERMS);
bounded_list!(max_deposit_terms, "deposit.terms", MAX_TERMS);
bounded_list!(max_levels, "deposit.levels", MAX_LEVELS);
bounded_list!(max_curve_points, "curve", MAX_CURVE_POINTS);

stored_struct! {
    /// A brush recipe (CONCEPT §2.2).
    #[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Recipe via RawRecipe = "RawRecipe" + JsonSchema, checked |r| r.validate();
    {
        /// The term-set version the recipe is written in; [`RECIPE_FORMAT`].
        pub format: u32,
        pub id: BrushId,
        /// The recipe's own version, which ribbons name in their [`crate::BrushRef`].
        pub version: u32,
        /// English name: the translation key (AGENTS.md rule 16). 1 to 64 characters.
        pub name: String,
        pub kind: Kind,
        pub hand: Hand,
        /// At most [`MAX_DYNAMICS`].
        #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_dynamics")]
        pub dynamics: Vec<Map>,
        pub body: Body,
        /// At most [`MAX_TERMS`].
        #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_edge")]
        pub edge: Vec<EdgeTerm>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub lattice: Option<Lattice>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub deposit: Option<Deposit>,
        pub compose: Compose,
        pub budget: Budget,
    }
}

/// What a brush paints (CONCEPT §2.5, "Kinds of target").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Region,
    Mark,
    Line,
    Scatter,
    Modulate,
}

stored_struct! {
    /// How a gesture is conditioned into knots (the Hand, CONCEPT §2.7).
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Hand via RawHand = "RawHand" + JsonSchema, checked |h| h.validate();
    {
        /// 0 (none) to 1. Absent: each device keeps its own default; present: set for every
        /// device a recipe may tune.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub dejitter: Option<f64>,
        /// Absent: each device keeps its own default.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub stabiliser: Option<Stabiliser>,
        /// 0 to 100 ms. Absent: each device keeps its own default.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub prediction_ms: Option<u32>,
        pub mouse: MouseHand,
    }
}

/// How the pointer is steadied.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Stabiliser {
    None,
    /// A string pulled behind the pointer, `px` screen pixels long (more than 0, up to 256).
    Pulled {
        px: f64,
    },
    /// 0 to 1.
    Adaptive {
        strength: f64,
    },
}

checked_enum!(Stabiliser via StabiliserShadow = "Stabiliser", checked |s| s.validate(); {
    None,
    Pulled { px: f64 },
    Adaptive { strength: f64 },
});

stored_struct! {
    /// What a mouse, which has no pressure, is given instead.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct MouseHand via RawMouseHand = "RawMouseHand" + JsonSchema, checked |m| m.validate();
    {
        pub speed_to_pressure: Curve,
        pub taper_in: Length,
        pub taper_out: Length,
    }
}

stored_struct! {
    /// One dynamics term: `input → curve → output` (CONCEPT §2.2). Every input is prefix-stable.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Map via RawMap = "RawMap" + JsonSchema, checked |m| m.curve.validate();
    {
        pub input: Input,
        pub output: Output,
        pub curve: Curve,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    Pressure,
    Speed,
    TiltAltitude,
    TiltAzimuth,
    Direction,
    Twist,
    /// The material coordinate `u`, in map units.
    Distance,
    /// Seeded, per knot.
    Random,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Output {
    Size,
    Load,
    NibAngle,
    Roughness,
    Softness,
    Scatter,
}

stored_struct! {
    /// A monotone piecewise cubic through 2 to 8 points `[x, y]` in the unit
    /// square, `x` strictly increasing and `y` monotone (never falling, or never rising). Evaluated
    /// by the brush engine's own code, never here.
    #[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[schemars(!try_from)]
    pub struct Curve via RawCurve = "RawCurve" + JsonSchema, checked |c| c.validate();
    {
        #[serde(deserialize_with = "max_curve_points")]
        #[schemars(length(min = 2, max = MAX_CURVE_POINTS), inner(inner(range(min = 0.0, max = 1.0))))]
        pub points: Vec<[f64; 2]>,
    }
}

stored_struct! {
    /// The region a stroke covers: a nib swept along the spine (CONCEPT §2.2, B.1).
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Body via RawBody = "RawBody" + JsonSchema, checked |b| b.validate();
    {
        pub nib: Nib,
        /// The diameter at full size: the reference diameter `d_ref` of the lattice pitch (B.3).
        pub size: Length,
        /// The smallest size dynamics can reach, as a fraction of `size`: more than 0, up to 1.
        pub min_size_ratio: f64,
        pub end_taper: EndTaper,
    }
}

/// The shape of the nib.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Nib {
    Round,
    /// `aspect` is minor ÷ major, [`MIN_NIB_ASPECT`] to 1; `angle` is fixed, in turns, 0 up to 1.
    Ellipse {
        aspect: f64,
        angle: f64,
    },
}

checked_enum!(Nib via NibShadow = "Nib", checked |n| n.validate(); {
    Round,
    Ellipse { aspect: f64, angle: f64 },
});

/// The taper applied to the current end of the stroke (the one bounded whole-stroke effect).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EndTaper {
    /// 0 for none.
    pub length: Length,
}

/// A length on screen (constant at every zoom, fixed on the map by the stroke's draw scale) or on
/// the map. Never negative; where a length must be positive, the term holding it says so.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Length {
    /// Screen pixels, 0 to [`MAX_LENGTH_PX`].
    Px(f64),
    /// Map units, 0 to [`MAX_LENGTH_MU`].
    MapUnits(f64),
}

checked_enum!(Length via LengthShadow = "Length", checked |l| l.validate("length"); {
    Px(f64),
    MapUnits(f64),
});

/// One edge-program term, applied to an outline per owning run (CONCEPT §2.6).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum EdgeTerm {
    /// `octaves` 1 to 8; `scale` positive.
    Rough { amp: Length, scale: Length, octaves: u8, style: RoughStyle },
    /// `width` positive; `bands` 1 to 16; `falloff` more than 0, up to 16.
    Feather { width: Length, bands: u8, falloff: f64 },
}

checked_enum!(EdgeTerm via EdgeTermShadow = "EdgeTerm", checked |t| t.validate(); {
    Rough { amp: Length, scale: Length, octaves: u8, style: RoughStyle },
    Feather { width: Length, bands: u8, falloff: f64 },
});

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoughStyle {
    Smooth,
    Ragged,
    Rocky,
}

stored_struct! {
    /// The sampling lattice of textured brushes (CONCEPT B.3).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Lattice via RawLattice = "RawLattice" + JsonSchema, checked |l| l.validate();
    {
        /// 1 to [`MAX_CELLS_ACROSS`].
        pub cells_across: u16,
    }
}

stored_struct! {
    /// The interior ink of a textured brush.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Deposit via RawDeposit = "RawDeposit" + JsonSchema, checked |d| d.validate();
    {
        /// At most [`MAX_TERMS`].
        #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_deposit_terms")]
        pub terms: Vec<DepositTerm>,
        /// 1 to [`MAX_LEVELS`] levels, thresholds strictly increasing.
        #[serde(deserialize_with = "max_levels")]
        pub levels: Vec<Level>,
    }
}

/// One deposit term.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum DepositTerm {
    /// `count` 1 to 256; `wander` 0 to 1.
    Bristles { count: u16, wander: f64 },
    /// The brush empties over this physical length (prefix-stable); positive.
    RunDry { length: Length },
    /// `strength` 0 to 1; `scale` positive.
    Tooth { strength: f64, scale: Length },
}

checked_enum!(DepositTerm via DepositTermShadow = "DepositTerm", checked |t| t.validate(); {
    Bristles { count: u16, wander: f64 },
    RunDry { length: Length },
    Tooth { strength: f64, scale: Length },
});

stored_struct! {
    /// A tone level: ink at least `threshold` (more than 0, up to 1) shows with `tone` (0 to 1).
    #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Level via RawLevel = "RawLevel" + JsonSchema, checked |l| l.validate();
    {
        pub threshold: f64,
        pub tone: f64,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Compose {
    Layer,
    Unite,
}

stored_struct! {
    /// The recipe's budgets (CONCEPT §2.2, §2.11).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Budget via RawBudget = "RawBudget" + JsonSchema, checked |b| b.validate();
    {
        /// 1 to 65,536.
        pub max_vertices_per_mu: u32,
        /// Lattice points over the reference stroke, 1 to [`MAX_CELLS`].
        pub max_cells: u64,
        /// 0 to 2²⁰.
        pub max_instances: u32,
    }
}

impl Length {
    /// Checks that the length is finite, not negative and within its unit's cap.
    pub fn validate(self, field: &'static str) -> Result<(), BrushModelError> {
        match self {
            Length::Px(v) => range(field, v, 0.0, MAX_LENGTH_PX),
            Length::MapUnits(v) => range(field, v, 0.0, MAX_LENGTH_MU),
        }
    }

    fn validate_positive(self, field: &'static str) -> Result<(), BrushModelError> {
        match self {
            Length::Px(v) => positive(field, v, MAX_LENGTH_PX),
            Length::MapUnits(v) => positive(field, v, MAX_LENGTH_MU),
        }
    }

    /// The length in map units at a view scale of `draw_scale` map units per screen pixel.
    pub fn to_mu(self, draw_scale: f64) -> Mu {
        match self {
            Length::Px(v) => Mu(v * draw_scale),
            Length::MapUnits(v) => Mu(v),
        }
    }
}

impl Curve {
    /// Checks the point count, that every point is in the unit square, that `x` increases and
    /// that `y` is monotone.
    pub fn validate(&self) -> Result<(), BrushModelError> {
        const FIELD: &str = "curve";
        count(FIELD, self.points.len(), 2, MAX_CURVE_POINTS)?;
        for &[x, y] in &self.points {
            range(FIELD, x, 0.0, 1.0)?;
            range(FIELD, y, 0.0, 1.0)?;
        }
        if !self.points.windows(2).all(|w| matches!(w, [[a, _], [b, _]] if a < b)) {
            return Err(BrushModelError::NotIncreasing { field: FIELD });
        }
        let rises = self.points.windows(2).all(|w| matches!(w, [[_, a], [_, b]] if a <= b));
        let falls = self.points.windows(2).all(|w| matches!(w, [[_, a], [_, b]] if a >= b));
        if rises || falls { Ok(()) } else { Err(BrushModelError::NotMonotone { field: FIELD }) }
    }
}

/// A reference diameter in quanta, unrounded: finite and from 0 to [`MAX_LENGTH_MU`] map units.
/// `× 1024` is exact (a power of two), so this is the diameter itself on the grid's scale.
fn diameter_quanta(d_ref: Mu) -> Result<f64, BrushModelError> {
    range("lattice reference diameter", d_ref.0, 0.0, MAX_LENGTH_MU)?;
    Ok(d_ref.0 * QUANTA_PER_MU as f64)
}

/// The lattice pitch of CONCEPT B.3, in grid quanta:
/// `h = quantum · max(1, floor(min(d_ref / cells_across, d_min / 2) / quantum))` with
/// `d_min = d_ref · min_size_ratio`. The formula is applied to the diameter as given, with no
/// rounding before its own `floor` (only `×`, `÷` and `floor` on `f64`, CONCEPT B.6), so the pitch
/// never exceeds the bound the formula states.
pub fn lattice_pitch(d_ref: Mu, min_size_ratio: f64, cells_across: u16) -> Result<u32, BrushModelError> {
    range("body.min_size_ratio", min_size_ratio, f64::MIN_POSITIVE, 1.0)?;
    int("lattice.cells_across", cells_across.into(), 1, MAX_CELLS_ACROSS.into())?;
    let d = diameter_quanta(d_ref)?;
    let across = d / f64::from(cells_across);
    let half_min = d_ref.0 * min_size_ratio / 2.0 * QUANTA_PER_MU as f64;
    // At most 2³⁰ quanta, so the conversion is exact.
    let h = across.min(half_min).floor().max(1.0);
    u32::try_from(h as i64).map_err(|_| BrushModelError::OutOfRange { field: "lattice reference diameter" })
}

/// The lattice points (the stored samples of B.3) over the reference stroke for a brush of
/// reference diameter `d_ref` and lattice pitch `pitch` quanta: the points at multiples of `pitch`
/// across the bounds of a straight stroke [`REFERENCE_STROKE_DIAMETERS`] diameters long (its body's
/// bounds, without the halo). A finer pitch never gives fewer.
pub fn reference_cells(d_ref: Mu, pitch: u32) -> Result<u64, BrushModelError> {
    let d = diameter_quanta(d_ref)?;
    let h = f64::from(pitch.max(1));
    let long = d * (REFERENCE_STROKE_DIAMETERS + 1) as f64;
    // Each count is at most 33 · 2³⁰ + 1, exact in f64 and u64.
    let points = |len: f64| (len / h).ceil() as u64 + 1;
    Ok(points(long).saturating_mul(points(d)))
}

impl Recipe {
    /// Whether the brush needs a lattice: rough edges on a mark, or a deposit (CONCEPT B.3).
    pub fn needs_lattice(&self) -> bool {
        let rough = self.edge.iter().any(|t| matches!(t, EdgeTerm::Rough { .. }));
        (self.kind == Kind::Mark && rough) || self.deposit.is_some()
    }

    /// The lattice pitch in quanta that a ribbon drawn at `draw_scale` (map units per screen
    /// pixel at its first sample) stores, or 0 when the brush has no lattice (B.3).
    pub fn lattice_pitch(&self, draw_scale: f64) -> Result<u32, BrushModelError> {
        let Some(lattice) = self.lattice else { return Ok(0) };
        positive("draw_scale", draw_scale, f64::MAX)?;
        lattice_pitch(self.body.size.to_mu(draw_scale), self.body.min_size_ratio, lattice.cells_across)
    }

    /// The lattice points over the reference stroke at [`REFERENCE_DRAW_SCALE`], which
    /// `budget.max_cells` bounds; 0 when the brush has no lattice.
    pub fn reference_cells(&self) -> Result<u64, BrushModelError> {
        if self.lattice.is_none() {
            return Ok(0);
        }
        reference_cells(self.body.size.to_mu(REFERENCE_DRAW_SCALE), self.lattice_pitch(REFERENCE_DRAW_SCALE)?)
    }

    /// Checks every value against its range and the lattice rules of B.3: what pack validation
    /// runs, and what deserialization runs.
    pub fn validate(&self) -> Result<(), BrushModelError> {
        if self.format != RECIPE_FORMAT {
            return Err(BrushModelError::UnknownFormat { found: self.format });
        }
        count("name", self.name.chars().count(), 1, 64)?;
        self.hand.validate()?;
        count("dynamics", self.dynamics.len(), 0, MAX_DYNAMICS)?;
        for m in &self.dynamics {
            m.curve.validate()?;
        }
        self.body.validate()?;
        count("edge", self.edge.len(), 0, MAX_TERMS)?;
        for t in &self.edge {
            t.validate()?;
        }
        if let Some(l) = self.lattice {
            l.validate()?;
        }
        if let Some(d) = &self.deposit {
            d.validate()?;
        }
        self.budget.validate()?;
        if self.needs_lattice() && self.lattice.is_none() {
            return Err(BrushModelError::MissingLattice);
        }
        let cells = self.reference_cells()?;
        if cells > self.budget.max_cells {
            return Err(BrushModelError::OverCellBudget { cells, max_cells: self.budget.max_cells });
        }
        Ok(())
    }
}

impl Hand {
    pub fn validate(&self) -> Result<(), BrushModelError> {
        if let Some(d) = self.dejitter {
            range("hand.dejitter", d, 0.0, 1.0)?;
        }
        if let Some(s) = &self.stabiliser {
            s.validate()?;
        }
        if let Some(p) = self.prediction_ms {
            int("hand.prediction_ms", p.into(), 0, 100)?;
        }
        self.mouse.validate()
    }
}

impl Stabiliser {
    pub fn validate(&self) -> Result<(), BrushModelError> {
        match *self {
            Stabiliser::None => Ok(()),
            Stabiliser::Pulled { px } => positive("hand.stabiliser.pulled.px", px, 256.0),
            Stabiliser::Adaptive { strength } => range("hand.stabiliser.adaptive.strength", strength, 0.0, 1.0),
        }
    }
}

impl MouseHand {
    pub fn validate(&self) -> Result<(), BrushModelError> {
        self.speed_to_pressure.validate()?;
        self.taper_in.validate("hand.mouse.taper_in")?;
        self.taper_out.validate("hand.mouse.taper_out")
    }
}

impl Nib {
    pub fn validate(&self) -> Result<(), BrushModelError> {
        if let Nib::Ellipse { aspect, angle } = *self {
            range("body.nib.aspect", aspect, MIN_NIB_ASPECT, 1.0)?;
            if !(angle.is_finite() && (0.0..1.0).contains(&angle)) {
                return Err(BrushModelError::OutOfRange { field: "body.nib.angle" });
            }
        }
        Ok(())
    }
}

impl Body {
    pub fn validate(&self) -> Result<(), BrushModelError> {
        self.nib.validate()?;
        self.size.validate_positive("body.size")?;
        range("body.min_size_ratio", self.min_size_ratio, f64::MIN_POSITIVE, 1.0)?;
        self.end_taper.length.validate("body.end_taper.length")
    }
}

impl EdgeTerm {
    pub fn validate(&self) -> Result<(), BrushModelError> {
        match *self {
            EdgeTerm::Rough { amp, scale, octaves, style: _ } => {
                amp.validate("edge.rough.amp")?;
                scale.validate_positive("edge.rough.scale")?;
                int("edge.rough.octaves", octaves.into(), 1, 8)
            }
            EdgeTerm::Feather { width, bands, falloff } => {
                width.validate_positive("edge.feather.width")?;
                int("edge.feather.bands", bands.into(), 1, 16)?;
                positive("edge.feather.falloff", falloff, 16.0)
            }
        }
    }
}

impl Lattice {
    pub fn validate(&self) -> Result<(), BrushModelError> {
        int("lattice.cells_across", self.cells_across.into(), 1, MAX_CELLS_ACROSS.into())
    }
}

impl DepositTerm {
    pub fn validate(&self) -> Result<(), BrushModelError> {
        match *self {
            DepositTerm::Bristles { count, wander } => {
                int("deposit.bristles.count", count.into(), 1, 256)?;
                range("deposit.bristles.wander", wander, 0.0, 1.0)
            }
            DepositTerm::RunDry { length } => length.validate_positive("deposit.run_dry.length"),
            DepositTerm::Tooth { strength, scale } => {
                range("deposit.tooth.strength", strength, 0.0, 1.0)?;
                scale.validate_positive("deposit.tooth.scale")
            }
        }
    }
}

impl Level {
    pub fn validate(&self) -> Result<(), BrushModelError> {
        positive("deposit.levels.threshold", self.threshold, 1.0)?;
        range("deposit.levels.tone", self.tone, 0.0, 1.0)
    }
}

impl Deposit {
    pub fn validate(&self) -> Result<(), BrushModelError> {
        count("deposit.terms", self.terms.len(), 0, MAX_TERMS)?;
        for t in &self.terms {
            t.validate()?;
        }
        count("deposit.levels", self.levels.len(), 1, MAX_LEVELS)?;
        for l in &self.levels {
            l.validate()?;
        }
        if self.levels.windows(2).all(|w| matches!(w, [a, b] if a.threshold < b.threshold)) {
            Ok(())
        } else {
            Err(BrushModelError::NotIncreasing { field: "deposit.levels.threshold" })
        }
    }
}

impl Budget {
    pub fn validate(&self) -> Result<(), BrushModelError> {
        int("budget.max_vertices_per_mu", self.max_vertices_per_mu.into(), 1, 1 << 16)?;
        int("budget.max_cells", self.max_cells, 1, MAX_CELLS)?;
        int("budget.max_instances", self.max_instances.into(), 0, 1 << 20)
    }
}
