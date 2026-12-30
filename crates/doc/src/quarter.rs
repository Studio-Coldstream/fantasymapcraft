//! Quarters: parts of a town that fill themselves (R6 C7, HP-09): an area, and how the houses, the
//! buildings behind them and the trees in it stand.
//!
//! A quarter draws nothing of its own. What fills it are symbols ([`crate::Payload::Instance`]) that name the
//! quarter and a slot, as a fill's symbols name their fill; `city` (layer 4) works them out and `tools` keeps them
//! up to date. The colours its buildings take are the quarter's own [`crate::ObjectContent::style`], its name is the
//! object's.
//!
//! **It lies in the Buildings layer**, with what it makes: locking, hiding or fading that layer is
//! about both, and a quarter is no ground that anything could be told apart on.

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{MultiPolygon, Ring};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::DocError;
use crate::check::{bounded_list, count, range, region_within, stored_struct};
use crate::houses::{HouseStyle, MAX_ROW_LENGTH_MU};
use crate::object::{MAX_MIX, MixItem};

/// The most vertices of a quarter's area.
pub const MAX_QUARTER_VERTICES: u64 = 1 << 16;

// Serde for the area: written as any region, read within [`MAX_QUARTER_VERTICES`].
region_within!(area_shape, super::MAX_QUARTER_VERTICES);
bounded_list!(back_mix, "back building kinds", MAX_MIX);
bounded_list!(tree_mix, "tree kinds", MAX_MIX);

/// The buildings in the yards behind a quarter's houses (`city::BackStyle`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BackBuildings {
    /// Their kinds and how often each stands; none without any.
    #[serde(deserialize_with = "back_mix")]
    #[schemars(length(max = MAX_MIX))]
    pub mix: Vec<MixItem>,
    /// The least and the greatest depth of the yard before one, in map units, 0 to [`MAX_ROW_LENGTH_MU`].
    #[schemars(inner(range(min = 0.0, max = MAX_ROW_LENGTH_MU)))]
    pub yard_mu: [f64; 2],
    /// How full the insides of the blocks are, 0 to 1.
    #[schemars(range(min = 0.0, max = 1.0))]
    pub full: f64,
}

/// The trees in what is left of a quarter's blocks (`city::TreeStyle`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuarterTrees {
    /// Their kinds and how often each stands; none without any.
    #[serde(deserialize_with = "tree_mix")]
    #[schemars(length(max = MAX_MIX))]
    pub mix: Vec<MixItem>,
    /// The share of places that hold one, 0 to 1.
    #[schemars(range(min = 0.0, max = 1.0))]
    pub share: f64,
}

stored_struct! {
    /// A part of a town that fills itself (see the [module](self) docs).
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Quarter via RawQuarter = "RawQuarter", checked |q| q.validate();
    {
        /// Canonical, not empty, at most [`MAX_QUARTER_VERTICES`] vertices, read against that budget.
        #[serde(with = "area_shape")]
        #[schemars(with = "fantasymapcraft_brush_model::outline::Region", extend("minItems" = 1))]
        pub area: MultiPolygon,
        /// How the houses along its streets stand, where a street has no row of its own.
        pub style: HouseStyle,
        pub backs: BackBuildings,
        pub trees: QuarterTrees,
    }
}

impl Quarter {
    /// Checks all but the area's coordinates, which the payload checks against the map's limits
    /// ([`Quarter::check_limits`]).
    pub fn validate(&self) -> Result<(), DocError> {
        if self.area.is_empty() {
            return Err(DocError::OutOfRange { field: "quarter area" });
        }
        count("quarter vertices", self.area.rings().map(|r| r.points().len()).sum(), 3, MAX_QUARTER_VERTICES)?;
        self.style.validate()?;
        let BackBuildings { mix, yard_mu: [least, most], full } = &self.backs;
        count("back building kinds", mix.len(), 0, MAX_MIX)?;
        range("back yard", *least, 0.0, MAX_ROW_LENGTH_MU)?;
        range("back yard", *most, *least, MAX_ROW_LENGTH_MU)?;
        range("back buildings", *full, 0.0, 1.0)?;
        count("tree kinds", self.trees.mix.len(), 0, MAX_MIX)?;
        range("trees", self.trees.share, 0.0, 1.0)?;
        mix.iter().chain(&self.trees.mix).try_for_each(MixItem::validate_plain)
    }

    /// Checks the area against the map's limits.
    pub fn check_limits(&self, limits: &Limits) -> Result<(), DocError> {
        self.area.rings().flat_map(Ring::points).try_for_each(|p| p.check(limits))?;
        Ok(())
    }
}
