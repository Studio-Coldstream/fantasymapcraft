//! Realms: named areas of land (architecture §2.3; HP-04, model P; N-W-11), stored as their
//! intent shape. What a realm shows (`intent ∩ land`), its borders and their bands are derived
//! (LI3), so a land edit never needs a realm edit to stay inside land.
//!
//! **The name is the object's** ([`crate::ObjectContent::name`]): one name, shown in the layers
//! and on the map's label, renamed like any object's.

use fantasymapcraft_base::{Limits, ObjectId};
use fantasymapcraft_geom::{MultiPolygon, Ring};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::check::{count, region_within, stored_struct};
use crate::{DocError, RefId};

/// The most vertices of a realm's intent shape.
pub const MAX_REALM_VERTICES: u64 = 1 << 16;

// Serde for the intent shape: written as any region, read within [`MAX_REALM_VERTICES`].
region_within!(intent_shape, super::MAX_REALM_VERTICES);

stored_struct! {
    /// A realm or a province of one (see the [module](self) docs).
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Realm via RawRealm = "RawRealm", checked |r| r.validate();
    {
        /// The colour role it is drawn in, in the look's palette.
        pub colour: RefId,
        /// The realm this one is a province of. A reference the map does not check; the realm
        /// commands (LI2) do, refusing a cycle.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub parent: Option<ObjectId>,
        /// The shape the user drew, which may reach over water: canonical, not empty, at most
        /// [`MAX_REALM_VERTICES`] vertices, read against that budget.
        #[serde(with = "intent_shape")]
        #[schemars(with = "fantasymapcraft_brush_model::outline::Region", extend("minItems" = 1))]
        pub intent: MultiPolygon,
    }
}

impl Realm {
    /// Checks the shape's size; its coordinates are checked against the map's limits by the
    /// payload ([`Realm::check_limits`]).
    pub fn validate(&self) -> Result<(), DocError> {
        if self.intent.is_empty() {
            return Err(DocError::OutOfRange { field: "realm shape" });
        }
        count("realm vertices", self.intent.rings().map(|r| r.points().len()).sum(), 3, MAX_REALM_VERTICES)
    }

    /// Checks the shape against the map's limits.
    pub fn check_limits(&self, limits: &Limits) -> Result<(), DocError> {
        self.intent.rings().flat_map(Ring::points).try_for_each(|p| p.check(limits))?;
        Ok(())
    }
}
