//! Rows of houses along a street (R6 C4, HP-09): what a street keeps of them ([`StreetHouses`], a
//! route's [`crate::Line::houses`]).
//!
//! The houses are symbols of their own ([`crate::Payload::Instance`]) that name the street and a
//! slot, as a fill's symbols name their fill; a street keeps what they are laid from: a key for
//! each of its steps, and its rows, each on one side, whole or between two steps. `city` (layer 4)
//! lays the houses, and knows nothing of `doc`'s lines; `tools` converts between them.
//!
//! **Keys.** A house's slot names the step it is counted from by its key, so a step keeps its key
//! when it moves and a new step takes a new one, unique over the map's streets. The commands that
//! edit steps keep them; a map does not check that two streets share none. A street that a quarter
//! ([`crate::quarter`]) lines has keys too, and no rows.
//!
//! **Added after format 0's first lines.** Left out when a street has no rows, so maps and patches
//! written before it keep their bytes and their semantic hash.

use std::collections::BTreeMap;

use fantasymapcraft_base::Seed;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::DocError;
use crate::check::{bounded_list, count, range, stored_struct};
use crate::line::MAX_LINE_STEPS;
use crate::object::{MAX_MIX, MixItem};

/// The most rows a street keeps: one on each side of every stretch between two steps.
pub const MAX_ROWS: u64 = 2 * (MAX_LINE_STEPS - 1);
/// The greatest set-back, stagger, gap and yard of a row, in map units (`city::MAX_LENGTH_MU`).
pub const MAX_ROW_LENGTH_MU: f64 = 4096.0;

bounded_list!(step_keys, "street step keys", MAX_LINE_STEPS);
bounded_list!(street_rows, "street rows", MAX_ROWS);
bounded_list!(row_mix, "house kinds", MAX_MIX);

/// The side of a street, walking along its steps, as the map is seen (`y` down).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StreetSide {
    Left,
    Right,
}

stored_struct! {
    /// How a row's houses stand (`city::RowStyle`).
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct HouseStyle via RawHouseStyle = "RawHouseStyle", checked |s| s.validate();
    {
        /// The kinds of house and how often each stands: 1 to [`MAX_MIX`].
        #[serde(deserialize_with = "row_mix")]
        #[schemars(length(min = 1, max = MAX_MIX))]
        pub mix: Vec<MixItem>,
        /// From the street's edge to the fronts, in map units, 0 to [`MAX_ROW_LENGTH_MU`], as are the
        /// lengths below.
        #[schemars(range(min = 0.0, max = MAX_ROW_LENGTH_MU))]
        pub set_back_mu: f64,
        /// Fronts stand back by up to this much more.
        #[schemars(range(min = 0.0, max = MAX_ROW_LENGTH_MU))]
        pub stagger_mu: f64,
        /// The least and the greatest gap between neighbours.
        #[schemars(inner(range(min = 0.0, max = MAX_ROW_LENGTH_MU)))]
        pub gap_mu: [f64; 2],
        /// The share of houses that stand back behind a front yard, 0 to 1, and how deep one is at the
        /// least and at the most.
        #[schemars(range(min = 0.0, max = 1.0))]
        pub yards: f64,
        #[schemars(inner(range(min = 0.0, max = MAX_ROW_LENGTH_MU)))]
        pub yard_mu: [f64; 2],
        /// The share of places that hold a house, 0 to 1.
        #[schemars(range(min = 0.0, max = 1.0))]
        pub density: f64,
        /// How much neighbours differ in kind and size, 0 to 1.
        #[schemars(range(min = 0.0, max = 1.0))]
        pub variety: f64,
        pub seed: Seed,
        /// Whether the houses stand wall to wall, as a terrace (#871): each takes ground as wide as its walls,
        /// its drawing's shadow falling on its neighbour, and the fronts stand on one line (no stagger). Added after
        /// the other fields: left out when off, so rows and quarters stored before it keep their bytes and their hash.
        #[serde(default, skip_serializing_if = "is_false")]
        pub terraced: bool,
    }
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl HouseStyle {
    pub fn validate(&self) -> Result<(), DocError> {
        count("house kinds", self.mix.len(), 1, MAX_MIX)?;
        self.mix.iter().try_for_each(MixItem::validate_plain)?;
        range("house set-back", self.set_back_mu, 0.0, MAX_ROW_LENGTH_MU)?;
        range("house stagger", self.stagger_mu, 0.0, MAX_ROW_LENGTH_MU)?;
        for (field, [least, most]) in [("house gap", self.gap_mu), ("front yard", self.yard_mu)] {
            range(field, least, 0.0, MAX_ROW_LENGTH_MU)?;
            range(field, most, least, MAX_ROW_LENGTH_MU)?;
        }
        range("front yards", self.yards, 0.0, 1.0)?;
        range("house density", self.density, 0.0, 1.0)?;
        range("house variety", self.variety, 0.0, 1.0)
    }
}

/// A row: one side of the street, whole or from one of its steps to another.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HouseRow {
    pub side: StreetSide,
    /// The keys of its first and last step, in the order of the steps; the whole street without.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub between: Option<[u32; 2]>,
    pub style: HouseStyle,
}

/// A street's rows of houses and the keys of its steps (see the [module](self) docs).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StreetHouses {
    /// One for each step, in their order, each at least 1 and no two the same.
    #[serde(deserialize_with = "step_keys")]
    #[schemars(length(max = MAX_LINE_STEPS), inner(range(min = 1)))]
    pub keys: Vec<u32>,
    /// None where only a quarter's houses are counted from the street.
    #[serde(deserialize_with = "street_rows")]
    #[schemars(length(max = MAX_ROWS))]
    pub rows: Vec<HouseRow>,
}

impl StreetHouses {
    /// Checks the keys against the number of steps, and every row against the keys.
    pub fn validate(&self, steps: usize) -> Result<(), DocError> {
        // Where each key is.
        let keys: BTreeMap<u32, usize> = self.keys.iter().enumerate().map(|(i, k)| (*k, i)).collect();
        if self.keys.len() != steps || keys.len() != steps || keys.contains_key(&0) {
            return Err(DocError::OutOfRange { field: "street step keys" });
        }
        count("street rows", self.rows.len(), 0, MAX_ROWS)?;
        for row in &self.rows {
            row.style.validate()?;
            if let Some(ends) = row.between {
                let [first, last] = ends.map(|k| keys.get(&k));
                if !matches!((first, last), (Some(a), Some(b)) if a < b) {
                    return Err(DocError::OutOfRange { field: "street row ends" });
                }
            }
        }
        Ok(())
    }
}
