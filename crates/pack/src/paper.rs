//! Paper presets (`papers/<id>.toml`): the parameters a map's paper sheet starts with (architecture
//! §2.5, D20, D23, D25).
//!
//! These mirror the fields and ranges the document stores for its sheet (`doc::PaperParams`,
//! `doc::RollSurface`) as pack-side data, without depending on `doc`: the engine copies a preset
//! into the map, where the document checks it again. The roll's seed is the map's, so a preset has
//! none. **Provisional**, as the document's are: the paper spikes may change them before format 1.

use serde::{Deserialize, Serialize};

use crate::check::{bounded_str, int, name, range, stored_struct};
use crate::{ItemId, PackError};

/// The most fold lines across or down a sheet (the document's `MAX_FOLDS`).
pub const MAX_FOLDS: u8 = 16;

stored_struct! {
    /// Fold lines: `cols` across and `rows` down, each at most [`MAX_FOLDS`].
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Folds via RawFolds = "RawFolds", checked |f| f.validate();
    {
        pub cols: u8,
        pub rows: u8,
    }
}

impl Folds {
    pub fn validate(&self) -> Result<(), PackError> {
        int("paper.folds", self.cols.into(), 0, MAX_FOLDS.into())?;
        int("paper.folds", self.rows.into(), 0, MAX_FOLDS.into())
    }
}

stored_struct! {
    /// The paper's look parameters, each 0 to 1 (none to most).
    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct PaperParams via RawPaperParams = "RawPaperParams", checked |p| p.validate();
    {
        pub age: f64,
        pub edge_jaggedness: f64,
        pub edge_wear: f64,
        pub stains: f64,
        pub foxing: f64,
        pub folds: Folds,
        pub burn: f64,
        pub tint: f64,
        pub grain: f64,
    }
}

impl PaperParams {
    pub fn validate(&self) -> Result<(), PackError> {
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

/// Which edges of the sheet roll (D23); at least one (checked by [`RollPreset`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RollEdges {
    #[serde(default)]
    pub top: bool,
    #[serde(default)]
    pub bottom: bool,
    #[serde(default)]
    pub left: bool,
    #[serde(default)]
    pub right: bool,
}

stored_struct! {
    /// A rolled sheet's parameters (D20, D23, D25), without the seed.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct RollPreset via RawRollPreset = "RawRollPreset", checked |r| r.validate();
    {
        /// Rotations of the roll, 0.4 to 1.6 (D23).
        pub turns: f64,
        /// 0 (hard-rolled) to 1 (loose).
        pub looseness: f64,
        /// −1 to 1: the roll narrows toward one end.
        pub taper: f64,
        /// −1 to 1: the roll's axis leans off the edge.
        pub skew: f64,
        /// 0 to 1.
        pub waviness: f64,
        pub edges: RollEdges,
        /// 0 to 1.
        pub corner_curl: f64,
        /// How much wider than the middle each free end opens, 0 to 1, per end (D25).
        pub end_flare: [f64; 2],
    }
}

impl RollPreset {
    pub fn validate(&self) -> Result<(), PackError> {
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
        if top || bottom || left || right { Ok(()) } else { Err(PackError::OutOfRange { field: "roll.edges" }) }
    }
}

bounded_str!(max_name, "name", 256);

stored_struct! {
    /// A paper preset (`papers/<id>.toml`).
    #[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct PaperPreset via RawPaperPreset = "RawPaperPreset", checked |p| p.validate();
    {
        pub id: ItemId,
        /// English name: the translation key. 1 to 64 characters.
        #[serde(deserialize_with = "max_name")]
        pub name: String,
        /// The version of the paper recipe that derives the sheet, from 1.
        pub recipe_version: u32,
        pub params: PaperParams,
        /// A rolled sheet; none for a flat one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub roll: Option<RollPreset>,
    }
}

impl PaperPreset {
    pub fn validate(&self) -> Result<(), PackError> {
        name("name", &self.name)?;
        int("recipe_version", self.recipe_version.into(), 1, u32::MAX.into())?;
        self.params.validate()?;
        self.roll.as_ref().map_or(Ok(()), RollPreset::validate)
    }
}
