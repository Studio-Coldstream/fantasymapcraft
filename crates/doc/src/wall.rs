//! Town walls (R6 C5, HP-09): a wall's line, how thick it is, how far apart its towers stand and
//! which drawings its towers and gates are, and the wall's ground as it stands.
//!
//! **What it is drawn from.** The line runs straight from step to step, and on from the last to the
//! first when it is `closed`. Its towers and gates are symbols of their own ([`crate::Payload::Instance`])
//! that name the wall and a slot, as a fill's symbols name their fill; `city` (layer 4) works them out from
//! the wall, the streets that cross it and the water, and `tools` keeps them up to date. So is the
//! wall's `body`: its ground cut at every gate and at the water, which is drawn as it is stored. A
//! reader draws it and MUST NOT work it out again. It is empty until it is first worked out.
//!
//! **Keys.** Each step has a key of its own, unique on the wall and kept when the step moves, so its
//! towers keep their ids. They are the wall's own, apart from the streets'.
//!
//! **It lies in the Walls layer**, with its towers and gates: locking, hiding or fading that layer is
//! about all of them.

use std::collections::BTreeSet;

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Ring};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::DocError;
use crate::check::{bounded_list, bounded_point_list, count, range, region_within, serialize_points, stored_struct};
use crate::houses::MAX_ROW_LENGTH_MU;
use crate::line::MAX_LINE_STEPS;
use crate::object::SymbolChoice;

/// The most steps of a wall, as of a line.
pub const MAX_WALL_STEPS: u64 = MAX_LINE_STEPS;
/// The most vertices of a wall's body.
pub const MAX_WALL_VERTICES: u64 = 1 << 18;
/// The greatest thickness of a wall, in map units (`city::MAX_LENGTH_MU`).
pub const MAX_WALL_WIDTH_MU: f64 = MAX_ROW_LENGTH_MU;
/// The greatest distance between two towers, in map units (twice `city::MAX_LENGTH_MU`).
pub const MAX_TOWER_SPACING_MU: f64 = 2.0 * MAX_ROW_LENGTH_MU;

bounded_point_list!(wall_steps, "wall steps", MAX_WALL_STEPS);
bounded_list!(wall_keys, "wall step keys", MAX_WALL_STEPS);
region_within!(body_shape, super::MAX_WALL_VERTICES);

stored_struct! {
    /// A town wall (see the [module](self) docs).
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct TownWall via RawTownWall = "RawTownWall", checked |w| w.validate();
    {
        /// 2 to [`MAX_WALL_STEPS`] points, at least two of them distinct (three for a closed wall), inside the
        /// map's limits.
        #[serde(serialize_with = "serialize_points", deserialize_with = "wall_steps")]
        #[schemars(with = "Vec<fantasymapcraft_brush_model::outline::Position>", length(min = 2, max = MAX_WALL_STEPS))]
        pub steps: Vec<GridPoint>,
        /// One for each step, in their order, each at least 1 and no two the same.
        #[serde(deserialize_with = "wall_keys")]
        #[schemars(length(min = 2, max = MAX_WALL_STEPS), inner(range(min = 1)))]
        pub keys: Vec<u32>,
        /// Whether it runs on from its last step to its first.
        pub closed: bool,
        /// How thick it is, in map units, more than 0 and at most [`MAX_WALL_WIDTH_MU`].
        #[schemars(range(max = MAX_WALL_WIDTH_MU), extend("exclusiveMinimum" = 0))]
        pub width_mu: f64,
        /// The most between the middles of two neighbouring towers, in map units, more than 0 and at most
        /// [`MAX_TOWER_SPACING_MU`].
        #[schemars(range(max = MAX_TOWER_SPACING_MU), extend("exclusiveMinimum" = 0))]
        pub spacing_mu: f64,
        /// The drawing of its towers.
        pub tower: SymbolChoice,
        /// The drawing of its gates, as wide as each street needs.
        pub gate: SymbolChoice,
        /// Its ground as it stands, cut at the gates and the water: at most [`MAX_WALL_VERTICES`]
        /// vertices, read against that budget; empty until it is worked out.
        #[serde(with = "body_shape")]
        #[schemars(with = "fantasymapcraft_brush_model::outline::Region")]
        pub body: MultiPolygon,
    }
}

impl TownWall {
    /// Checks all but the coordinates, which the payload checks against the map's limits
    /// ([`TownWall::check_limits`]).
    pub fn validate(&self) -> Result<(), DocError> {
        count("wall steps", self.steps.len(), 2, MAX_WALL_STEPS)?;
        let distinct: BTreeSet<(i64, i64)> = self.steps.iter().map(|p| (p.x, p.y)).collect();
        if distinct.len() < if self.closed { 3 } else { 2 } {
            return Err(DocError::OutOfRange { field: "wall steps" });
        }
        let keys: BTreeSet<u32> = self.keys.iter().copied().collect();
        if self.keys.len() != self.steps.len() || keys.len() != self.keys.len() || keys.contains(&0) {
            return Err(DocError::OutOfRange { field: "wall step keys" });
        }
        if self.width_mu <= 0.0 {
            return Err(DocError::OutOfRange { field: "wall width" });
        }
        range("wall width", self.width_mu, 0.0, MAX_WALL_WIDTH_MU)?;
        if self.spacing_mu <= 0.0 {
            return Err(DocError::OutOfRange { field: "tower spacing" });
        }
        range("tower spacing", self.spacing_mu, 0.0, MAX_TOWER_SPACING_MU)?;
        count("wall body vertices", self.body.rings().map(|r| r.points().len()).sum(), 0, MAX_WALL_VERTICES)?;
        Ok(())
    }

    /// Checks the steps and the body against the map's limits.
    pub fn check_limits(&self, limits: &Limits) -> Result<(), DocError> {
        self.steps.iter().try_for_each(|p| p.check(limits))?;
        self.body.rings().flat_map(Ring::points).try_for_each(|p| p.check(limits))?;
        Ok(())
    }
}
