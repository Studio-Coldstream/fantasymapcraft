//! The paper singleton and the map settings tied to it (architecture §2.5; D17, D17a, D19, D20,
//! D22, D23, D25).
//!
//! The paper is **parameters, not geometry**: its outline, wear and roll are derived (by `paper`,
//! layer 4) from the preset, the parameters, the seed, the surface and the recipe version, which
//! is stored so old papers keep their look. Nothing here renders. Battle maps have no paper.
//!
//! **Status: provisional.** The parameter set and its ranges are P0c's reading of §2.5 and D20,
//! D23, D25; the paper spikes may change them before format 1.

use fantasymapcraft_base::{ObjectId, Seed};
use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::check::{bounded_list, bounded_str, int, range, stored_struct, text};
use crate::{DocError, MapKind, RefId};

/// The most fold lines across or down a sheet.
pub const MAX_FOLDS: u8 = 16;

/// Something a pack defines, by pack and id: a paper preset or a frame.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PackItemRef {
    pub pack: RefId,
    pub id: RefId,
}

stored_struct! {
    /// Fold lines: `cols` across and `rows` down, each at most [`MAX_FOLDS`].
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Folds via RawFolds = "RawFolds", checked |f| f.validate();
    {
        #[schemars(range(min = 0, max = MAX_FOLDS))]
        pub cols: u8,
        #[schemars(range(min = 0, max = MAX_FOLDS))]
        pub rows: u8,
    }
}

impl Folds {
    pub fn validate(&self) -> Result<(), DocError> {
        int("paper.folds", self.cols.into(), 0, MAX_FOLDS.into())?;
        int("paper.folds", self.rows.into(), 0, MAX_FOLDS.into())
    }
}

stored_struct! {
    /// The paper's look parameters, each 0 to 1 (none to most).
    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct PaperParams via RawPaperParams = "RawPaperParams", checked |p| p.validate();
    {
        #[schemars(range(min = 0.0, max = 1.0))]
        pub age: f64,
        #[schemars(range(min = 0.0, max = 1.0))]
        pub edge_jaggedness: f64,
        #[schemars(range(min = 0.0, max = 1.0))]
        pub edge_wear: f64,
        #[schemars(range(min = 0.0, max = 1.0))]
        pub stains: f64,
        #[schemars(range(min = 0.0, max = 1.0))]
        pub foxing: f64,
        pub folds: Folds,
        #[schemars(range(min = 0.0, max = 1.0))]
        pub burn: f64,
        #[schemars(range(min = 0.0, max = 1.0))]
        pub tint: f64,
        #[schemars(range(min = 0.0, max = 1.0))]
        pub grain: f64,
    }
}

impl PaperParams {
    pub fn validate(&self) -> Result<(), DocError> {
        let unit = [
            ("paper.age", self.age),
            ("paper.edge_jaggedness", self.edge_jaggedness),
            ("paper.edge_wear", self.edge_wear),
            ("paper.stains", self.stains),
            ("paper.foxing", self.foxing),
            ("paper.burn", self.burn),
            ("paper.tint", self.tint),
            ("paper.grain", self.grain),
        ];
        for (field, v) in unit {
            range(field, v, 0.0, 1.0)?;
        }
        self.folds.validate()
    }
}

/// Which edges of the sheet roll (D23); at least one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RollEdges {
    pub top: bool,
    pub bottom: bool,
    pub left: bool,
    pub right: bool,
}

stored_struct! {
    /// The rolled sheet (D20, D23, D25): a developable surface the paper and the map on it are
    /// shown on, never applied to the stored map.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct RollSurface via RawRollSurface = "RawRollSurface", checked |r| r.validate();
    {
        /// Rotations of the roll, 0.4 to 1.6 (D23).
        #[schemars(range(min = 0.4, max = 1.6))]
        pub turns: f64,
        /// 0 (hard-rolled) to 1 (loose).
        #[schemars(range(min = 0.0, max = 1.0))]
        pub looseness: f64,
        /// −1 to 1: the roll narrows toward one end.
        #[schemars(range(min = -1.0, max = 1.0))]
        pub taper: f64,
        /// −1 to 1: the roll's axis leans off the edge.
        #[schemars(range(min = -1.0, max = 1.0))]
        pub skew: f64,
        /// 0 to 1.
        #[schemars(range(min = 0.0, max = 1.0))]
        pub waviness: f64,
        pub edges: RollEdges,
        /// 0 to 1.
        #[schemars(range(min = 0.0, max = 1.0))]
        pub corner_curl: f64,
        /// How much wider than the middle each free end opens, 0 to 1, per end (D25).
        #[schemars(inner(range(min = 0.0, max = 1.0)))]
        pub end_flare: [f64; 2],
        pub seed: Seed,
        /// The whole map lies on the flat part, and the rolls are more paper of the same sheet beyond it (D330); else the map
        /// runs into them. Written only when `true`.
        #[serde(default, skip_serializing_if = "is_false", deserialize_with = "only_true")]
        #[schemars(extend("const" = true))]
        pub whole_map: bool,
    }
}

/// `true`, the one value written: a map says nothing of what is not so.
fn only_true<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    if bool::deserialize(d)? { Ok(true) } else { Err(serde::de::Error::custom("is `true` or left out")) }
}

impl RollSurface {
    pub fn validate(&self) -> Result<(), DocError> {
        range("roll.turns", self.turns, 0.4, 1.6)?;
        range("roll.looseness", self.looseness, 0.0, 1.0)?;
        range("roll.taper", self.taper, -1.0, 1.0)?;
        range("roll.skew", self.skew, -1.0, 1.0)?;
        range("roll.waviness", self.waviness, 0.0, 1.0)?;
        range("roll.corner_curl", self.corner_curl, 0.0, 1.0)?;
        for f in self.end_flare {
            range("roll.end_flare", f, 0.0, 1.0)?;
        }
        let RollEdges { top, bottom, left, right } = self.edges;
        if top || bottom || left || right { Ok(()) } else { Err(DocError::OutOfRange { field: "roll.edges" }) }
    }
}

stored_struct! {
    /// The map's one sheet of paper (§2.5).
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct PaperSheet via RawPaperSheet = "RawPaperSheet", checked |p| p.validate();
    {
        /// From the map's id allocator.
        pub id: ObjectId,
        pub preset: PackItemRef,
        /// The version of the paper recipe that derives the sheet; old versions stay evaluable.
        pub recipe_version: u32,
        pub params: PaperParams,
        pub seed: Seed,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub surface: Option<RollSurface>,
    }
}

impl PaperSheet {
    /// Checks the parameters and the surface.
    pub fn validate(&self) -> Result<(), DocError> {
        self.params.validate()?;
        self.surface.as_ref().map_or(Ok(()), RollSurface::validate)
    }
}

bounded_str!(distance_unit, "distance.unit", MapDistance::MAX_UNIT_BYTES);

stored_struct! {
    /// What one map unit measures in real-world distance (R5 EX3), used by scale bars.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct MapDistance via RawMapDistance = "RawMapDistance", checked |d| d.validate();
    {
        /// The user-supplied unit name ("miles", "km", "leagues", "days on foot"): 1 to 24
        /// characters after trimming, no control characters or line breaks, not only spaces.
        #[serde(deserialize_with = "distance_unit")]
        #[schemars(length(min = 1, max = MapDistance::MAX_UNIT_BYTES))]
        pub unit: String,
        /// How many of `unit` one map unit measures: finite, from
        /// [`MapSettings::DISTANCE_PER_MU_MIN`] to [`MapSettings::DISTANCE_PER_MU_MAX`].
        #[schemars(range(min = MapSettings::DISTANCE_PER_MU_MIN, max = MapSettings::DISTANCE_PER_MU_MAX))]
        pub per_mu: f64,
    }
}

/// A map's distance as it is stored: the value itself, not that it is shared.
mod shared_distance {
    use super::{Arc, MapDistance};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(distance: &Option<Arc<MapDistance>>, s: S) -> Result<S::Ok, S::Error> {
        distance.as_deref().serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Arc<MapDistance>>, D::Error> {
        Ok(Option::<MapDistance>::deserialize(d)?.map(Arc::new))
    }
}

impl MapDistance {
    /// The longest unit name in characters after trimming.
    pub const MAX_UNIT_CHARS: usize = 24;
    /// Raw byte cap before validation, bounding untrusted input while allowing 24 4-byte characters.
    pub const MAX_UNIT_BYTES: u64 = 256;

    pub fn validate(&self) -> Result<(), DocError> {
        text("distance.unit", &self.unit, Self::MAX_UNIT_BYTES)?;
        if self.unit.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')) {
            return Err(DocError::BadText { field: "distance.unit" });
        }
        let chars = self.unit.trim().chars().count();
        if chars == 0 || chars > Self::MAX_UNIT_CHARS {
            return Err(DocError::BadText { field: "distance.unit" });
        }
        range("distance.per_mu", self.per_mu, MapSettings::DISTANCE_PER_MU_MIN, MapSettings::DISTANCE_PER_MU_MAX)
    }
}

/// Map-wide settings (§2.1).
///
/// **Two scale numbers (D217, #660).** `map_scale` (the user's "Map scale", 1 when absent) sizes
/// symbols and names together; `symbol_scale` (the user's "Symbol scale") sizes symbols only:
///
/// - symbol factor (before layer, group and the object's own): `map_scale × symbol_scale`;
/// - name factor: `map_scale × name calibration`, where the calibration is `content_scale / 24`
///   (`content_scale` D181's one number, kept as the anchor) or 1 without one. The symbol scale
///   never moves a name.
///
/// How stored maps read as the two numbers, so every one looks exactly as before:
///
/// - no `content_scale` (before D181): map scale 1, symbol scale 1 (symbols ×1, names ×1);
/// - `content_scale = S`: map scale 1, symbol scale `S` (symbols ×S, names ×S/24, the
///   calibration above) — the stored symbol scale is absent and falls back to `S`;
/// - a new City or Battle map: `content_scale = scale_for_extent(kind, extent)` as D181 wrote it, both new fields
///   absent, so it reads map scale 1 and symbol scale `scale_for_extent(kind, extent)`: 20 for
///   a City map (R6), whose houses are drawn to its size and whose names, calibrated by the same
///   number, are 5/6 of their written size; 64 for a Battle map (R7 B5), its
///   default cell in map units, at every extent;
/// - a new World map stores both numbers: `symbol_scale = scale_for_extent(kind, extent)`, 28 at a 2048-unit
///   extent, and `content_scale = names_for_extent(kind, extent)`, 16 there, for its names alone. These are the
///   sizes people who drew maps by hand made everything (D217 left the default to that test). A World map made
///   before has one number for both, 40 at that extent, and draws as it did ([`MapSettings::fitted`] tells
///   them apart, for what is first placed on each).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MapSettings {
    /// Clip content to the paper's outline at composite and export time (D17a); on by default.
    pub clip_to_paper: bool,
    /// D181's one number, kept as the name calibration's anchor (`S / 24`, or 1 when absent) and
    /// as the symbol scale's fallback for maps written before the two numbers (see the type
    /// docs). `map.set_content_scale` still sets it, with its present meaning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = MapSettings::SCALE_MIN, max = MapSettings::SCALE_MAX))]
    #[schemars(description = "The size that names and symbols were given at the start: names are drawn at a 24th of it.")]
    pub content_scale: Option<f64>,
    /// "Map scale" (D217): sizes symbols and names together; 1 when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = MapSettings::SCALE_MIN, max = MapSettings::SCALE_MAX))]
    pub map_scale: Option<f64>,
    /// "Symbol scale" (D217): sizes symbols only; falls back to `content_scale` (or 1) when
    /// absent, as the type docs say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = MapSettings::SCALE_MIN, max = MapSettings::SYMBOL_SCALE_MAX))]
    pub symbol_scale: Option<f64>,
    /// Real-world distance per map unit (R5 EX3), for scale bars; absent until set.
    /// Shared between a map's versions, so each counts it once ([`crate::memory`]).
    #[serde(default, skip_serializing_if = "Option::is_none", with = "shared_distance")]
    #[schemars(with = "Option<MapDistance>")]
    pub distance: Option<Arc<MapDistance>>,
    /// Where the paper's marks (stains, foxing, char) are drawn and whether they are shown
    /// (D240); above the paper and shown when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper_marks: Option<PaperMarks>,
    /// What covers a map's open ground, under everything in its Ground layer: a City map's grass (R6 C10), a Battle
    /// map's stone (D263 6a); the paper is bare when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<GroundCover>,
    /// A thing of a pack the open ground is drawn as; `ground` is drawn where that cannot be.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground_drawn_as: Option<PackItemRef>,
    /// The user's own colours (#787), in the order they were kept: at most
    /// [`OwnColour::MAX`], names unique. Shared between a map's versions, as `distance` is.
    #[serde(default, skip_serializing_if = "no_colours", with = "shared_colours")]
    #[schemars(with = "Option<Vec<OwnColour>>", length(max = OwnColour::MAX))]
    pub colours: Option<Arc<Vec<OwnColour>>>,
    /// That a town's houses are *settled* (R6): what laying out all of its rows and quarters gives, so the next edit may lay out
    /// only what stands about it. The number is the farthest, in quanta, that any building's drawing reached from its anchor
    /// when that was so (a building deleted since is grown by it). Set by every whole plan of the houses and kept (at the most
    /// of the two reaches) by one made about an edit; cleared by a step that left the houses as they were (a lock, the work's
    /// budget, a failure). Absent, as in maps stored before it, the next plan lays out the whole town. Bookkeeping, not
    /// content: not in the semantic hash, as a settled town's plan about an edit is its whole plan; left out when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub houses_settled: Option<u64>,
    /// What a settled town lacked when its houses were laid out, as a digest: drawings it is built from or keeps off whose packs were
    /// not here. While the same is lacking the next edit may still lay out only what stands about it; once that changes, it lays
    /// out the whole town. Set and cleared with [`Self::houses_settled`]. Bookkeeping as that is: not in the semantic hash; left out
    /// when nothing was lacking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub houses_lacking: Option<u64>,
    /// Whether a Battle map's symbols are sized in its grid's cells (R7 B5): set by `map.new` on a Battle map
    /// made since, so a stored grid's cell scales its symbols ([`crate::Map::effective_scale`]). A map without it,
    /// every Battle map made before B5 among them, draws as it did whatever grid it stores. Absent when false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub cell_sized: bool,
    /// Whether a Battle map's larger outcrops of rock are drawn with height on top (D347): set by `map.new` on a Battle map made since. A
    /// map without it, every one made before, draws all its rocks as it did, also those painted later. Absent when false; it says nothing
    /// on a map of another kind.
    #[serde(default, skip_serializing_if = "is_false")]
    pub raised_rocks: bool,
    /// Squares or hexes over a World map's page, to count a journey by (N-W-16); none when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub travel_grid: Option<crate::TravelGrid>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

bounded_str!(colour_name, "colour.name", OwnColour::MAX_NAME_BYTES);

fn no_colours(colours: &Option<Arc<Vec<OwnColour>>>) -> bool {
    colours.as_deref().is_none_or(Vec::is_empty)
}
bounded_list!(max_own_colours, "own colours", OwnColour::MAX);

stored_struct! {
    /// One of the user's own colours, kept with the map under a name (#787): opaque sRGB.
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct OwnColour via RawOwnColour = "RawOwnColour", checked |c| c.validate();
    {
        /// 1 to 32 characters on one line, not only spaces.
        #[serde(deserialize_with = "colour_name")]
        #[schemars(length(min = 1, max = OwnColour::MAX_NAME_BYTES))]
        pub name: String,
        pub rgb: [u8; 3],
    }
}

impl OwnColour {
    /// The most colours a map keeps.
    pub const MAX: u64 = 64;
    /// The longest name, in characters.
    pub const MAX_NAME_CHARS: usize = 32;
    /// Raw byte cap before validation.
    pub const MAX_NAME_BYTES: u64 = 256;

    pub fn validate(&self) -> Result<(), DocError> {
        text("colour.name", &self.name, Self::MAX_NAME_BYTES)?;
        let chars = self.name.trim().chars().count();
        if self.name.chars().any(|c| c.is_control() || invisible(c)) || chars == 0 || chars > Self::MAX_NAME_CHARS {
            return Err(DocError::BadText { field: "colour.name" });
        }
        Ok(())
    }

    /// Whether `name` names this colour: the same letters, whatever their case and the spaces round them.
    pub fn is_named(&self, name: &str) -> bool {
        self.name.trim().to_lowercase() == name.trim().to_lowercase()
    }
}

/// Line breaks and the characters that change how text reads without showing (zero-width, joiners,
/// direction marks and overrides, the byte-order mark, the soft hyphen): a name with one could
/// pass for another.
fn invisible(c: char) -> bool {
    matches!(c, '\u{00ad}' | '\u{061c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206f}' | '\u{feff}')
}

/// A map's own colours as they are stored: the list itself, not that it is shared. An empty list
/// reads as none, so it is stored and hashed as none.
mod shared_colours {
    use super::{Arc, OwnColour};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(colours: &Option<Arc<Vec<OwnColour>>>, s: S) -> Result<S::Ok, S::Error> {
        colours.as_deref().serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Arc<Vec<OwnColour>>>, D::Error> {
        #[derive(Deserialize)]
        #[serde(transparent)]
        struct Bounded(#[serde(deserialize_with = "super::max_own_colours")] Vec<OwnColour>);
        Ok(Option::<Bounded>::deserialize(d)?.filter(|b| !b.0.is_empty()).map(|b| Arc::new(b.0)))
    }
}

/// What covers a map's open ground: a town's grass, or the stone round a Battle map's rooms (D263 6a).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GroundCover {
    Grass,
    /// The look's stone, under a Battle map's floors: the rock its rooms are cut from.
    Stone,
}

/// The paper's marks as a layer of their own (D240): stains, foxing and a burnt edge's char,
/// drawn just above the paper (under everything painted on it) or over everything, and shown or
/// hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PaperMarks {
    /// Over everything on the map instead of just above the paper.
    pub over_all: bool,
    pub visible: bool,
}

impl PaperMarks {
    /// Above the paper and shown: a map's marks when it has set none.
    pub const DEFAULT: PaperMarks = PaperMarks { over_all: false, visible: true };
}

impl Default for MapSettings {
    /// Clipping on, and nothing else said.
    fn default() -> Self {
        Self {
            clip_to_paper: true,
            content_scale: None,
            map_scale: None,
            symbol_scale: None,
            distance: None,
            paper_marks: None,
            ground: None,
            ground_drawn_as: None,
            colours: None,
            houses_settled: None,
            houses_lacking: None,
            cell_sized: false,
            raised_rocks: false,
            travel_grid: None,
        }
    }
}

impl MapSettings {
    /// The least of each stored factor.
    pub const SCALE_MIN: f64 = 0.25;
    /// The most of the map scale and of the legacy anchor, and of what a new map's symbols and names start with.
    pub const SCALE_MAX: f64 = 64.0;
    /// The most of the symbol scale: four times the most a new map starts with, so that every map's symbols have room to grow by
    /// themselves, a Battle map's too, which start at 64, a cell's side.
    pub const SYMBOL_SCALE_MAX: f64 = 256.0;
    /// Real-world units per map unit: spans vast realms to battle squares without float underflow or overflow.
    pub const DISTANCE_PER_MU_MIN: f64 = 1e-6;
    /// Real-world units per map unit: spans vast realms to battle squares without float underflow or overflow.
    pub const DISTANCE_PER_MU_MAX: f64 = 1e6;

    pub fn validate(&self) -> Result<(), DocError> {
        for (field, scale, most) in [
            ("content_scale", self.content_scale, Self::SCALE_MAX),
            ("map_scale", self.map_scale, Self::SCALE_MAX),
            ("symbol_scale", self.symbol_scale, Self::SYMBOL_SCALE_MAX),
        ] {
            if let Some(scale) = scale {
                range(field, scale, Self::SCALE_MIN, most)?;
            }
        }
        if let Some(distance) = &self.distance {
            distance.validate()?;
        }
        if let Some(grid) = &self.travel_grid {
            grid.validate()?;
        }
        let colours = self.own_colours();
        if colours.len() as u64 > OwnColour::MAX {
            return Err(DocError::TooMany { field: "own colours", max: OwnColour::MAX });
        }
        for (i, c) in colours.iter().enumerate() {
            c.validate()?;
            if colours.iter().take(i).any(|o| o.is_named(&c.name)) {
                return Err(DocError::BadText { field: "colour.name" });
            }
        }
        Ok(())
    }

    /// The user's own colours, none when absent.
    pub fn own_colours(&self) -> &[OwnColour] {
        self.colours.as_deref().map_or(&[], Vec::as_slice)
    }

    /// Where the paper's marks are drawn and whether they are shown (D240).
    pub fn paper_marks(&self) -> PaperMarks {
        self.paper_marks.unwrap_or(PaperMarks::DEFAULT)
    }

    /// "Map scale" (D217): the factor both symbols and names take from the map; 1 when absent.
    pub fn map_scale(&self) -> f64 {
        self.map_scale.unwrap_or(1.0)
    }

    /// "Symbol scale" (D217): the factor symbols alone take from the map, before the map scale;
    /// the stored value, or `content_scale` (or 1) for a map written before the two numbers.
    pub fn symbol_scale(&self) -> f64 {
        self.symbol_scale.unwrap_or_else(|| self.content_scale.unwrap_or(1.0))
    }

    /// The symbol factor in the size chain before layer and group factors: map scale × symbol
    /// scale. With no map scale set this is D181's `symbol_scale` (S, or 1 for a legacy map).
    pub fn symbol_product(&self) -> f64 {
        self.map_scale() * self.symbol_scale()
    }

    /// The name factor in the size chain before layer and group factors: map scale × the map's
    /// name calibration (`content_scale / 24`, or 1 without one — the existing 56-unit
    /// reference em calibrated once, preserving legacy names). The symbol scale is not in it.
    pub fn name_scale(&self) -> f64 {
        self.map_scale() * self.content_scale.map_or(1.0, |s| s / 24.0)
    }

    /// The symbol scale a new map of `kind` starts with at a 2048-unit extent: a World map's signs
    /// stand for whole towns and ranges, small enough for many of them on a page; a City map's houses are drawn to its size, a town house
    /// about 12 m wide at its 1000 m to 2048 units ([`MapSettings::distance_for`]); a Battle map's
    /// props in cells (R7 B5): the default cell's side in map units ([`crate::map::DEFAULT_CELL_MU`]),
    /// so a pack's Battle size, in 1/1024ths of a cell, is that many cells. A Battle map made before
    /// B5 keeps the scale it stored (40 at 2048 units).
    pub fn scale_of(kind: MapKind) -> f64 {
        match kind {
            MapKind::City => 20.0,
            MapKind::World => 28.0,
            MapKind::Battle => crate::map::DEFAULT_CELL_MU,
        }
    }

    /// Extent calibration: the symbol scale a new map of `kind` starts with at this extent. A City
    /// map's is the same at every extent, as its metre is: a larger one holds more town, not larger
    /// houses; a Battle map's too, as its cell is: a larger one holds more cells.
    pub fn scale_for_extent(kind: MapKind, longer_extent_mu: f64) -> f64 {
        if matches!(kind, MapKind::City | MapKind::Battle) {
            return Self::scale_of(kind);
        }
        (Self::scale_of(kind) * longer_extent_mu / 2048.0).clamp(Self::SCALE_MIN, Self::SCALE_MAX)
    }

    /// The name calibration's anchor a new map of `kind` starts with at this extent (`S`; names are drawn at `S / 24`): a World
    /// map's names are of a size for one place among many, not for the whole page; the other kinds' follow their symbols.
    pub fn names_for_extent(kind: MapKind, longer_extent_mu: f64) -> f64 {
        const WORLD: f64 = 16.0;
        match kind {
            MapKind::World => (WORLD * longer_extent_mu / 2048.0).clamp(Self::SCALE_MIN, Self::SCALE_MAX),
            MapKind::City | MapKind::Battle => Self::scale_for_extent(kind, longer_extent_mu),
        }
    }

    /// The same for a town whose names are to be of one size on its page however wide it is: as [`Self::names_for_extent`] has them
    /// on a City map 1 km across.
    pub fn town_names_for_extent(longer_extent_mu: f64) -> f64 {
        (Self::scale_of(MapKind::City) * longer_extent_mu / 2048.0).clamp(Self::SCALE_MIN, Self::SCALE_MAX)
    }

    /// Whether these are of a World map of this extent that was made with a size for its names and one for its symbols.
    pub fn fitted(&self, kind: MapKind, longer_extent_mu: f64) -> bool {
        kind == MapKind::World && self.symbol_scale.is_some() && self.content_scale == Some(Self::names_for_extent(kind, longer_extent_mu))
    }

    /// The symbol scale such a map had when it was made: what its symbol scale is large or small beside.
    pub fn first_symbol_scale(&self, kind: MapKind, longer_extent_mu: f64) -> f64 {
        if kind != MapKind::World || self.fitted(kind, longer_extent_mu) {
            return Self::scale_for_extent(kind, longer_extent_mu);
        }
        self.content_scale.unwrap_or(1.0)
    }

    /// What a new map of `kind` measures: a City map is 1 km across its 2048 units (the same metre
    /// on a smaller or larger one); the other kinds say nothing until the user does.
    pub fn distance_for(kind: MapKind) -> Option<MapDistance> {
        matches!(kind, MapKind::City).then(|| MapDistance { unit: "m".to_owned(), per_mu: 1000.0 / 2048.0 })
    }
}
