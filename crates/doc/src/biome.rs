//! Biomes: soft-edged areas of ground colour (R5 BI1; HP-03; N-W-07), stored as their core shape.
//! What a biome shows (the core and a fade around it, cut to the land) is derived, so a land edit
//! never needs a biome edit to stay inside land.
//!
//! **Not a painted region.** Every painted region in the land layer *is* land (the coast, what
//! rivers and realms are cut to); a biome only colours land, so it is a payload of its own. The
//! order of a layer's objects is the drawing order: a later biome fades over an earlier one.

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{MultiPolygon, Ring};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::check::{count, region_within, stored_struct};
use crate::{DocError, RefId};

/// The most vertices of a biome's area.
pub const MAX_BIOME_VERTICES: u64 = 1 << 16;
/// The widest fade, in quanta (64 map units).
pub const MAX_SOFTNESS: u32 = 64 << 10;

// Serde for the area: written as any region, read within [`MAX_BIOME_VERTICES`].
region_within!(area_shape, super::MAX_BIOME_VERTICES);

stored_struct! {
    /// A soft-edged area of ground colour (see the [module](self) docs).
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Biome via RawBiome = "RawBiome", checked |b| b.validate();
    {
        /// The colour role it is drawn in, in the look's palette.
        pub colour: RefId,
        /// How far past the area the colour fades out, in quanta: 0 (a hard edge) to
        /// [`MAX_SOFTNESS`].
        #[schemars(range(min = 0, max = MAX_SOFTNESS))]
        pub softness: u32,
        /// Where the colour is full, which may reach over water: canonical, not empty, at most
        /// [`MAX_BIOME_VERTICES`] vertices, read against that budget.
        #[serde(with = "area_shape")]
        #[schemars(with = "fantasymapcraft_brush_model::outline::Region", extend("minItems" = 1))]
        pub area: MultiPolygon,
    }
}

impl Biome {
    /// Checks the softness and the area's size; its coordinates are checked against the map's
    /// limits by the payload ([`Biome::check_limits`]).
    pub fn validate(&self) -> Result<(), DocError> {
        if self.area.is_empty() {
            return Err(DocError::OutOfRange { field: "biome area" });
        }
        if self.softness > MAX_SOFTNESS {
            return Err(DocError::OutOfRange { field: "biome softness" });
        }
        count("biome vertices", self.area.rings().map(|r| r.points().len()).sum(), 3, MAX_BIOME_VERTICES)
    }

    /// Checks the area against the map's limits.
    pub fn check_limits(&self, limits: &Limits) -> Result<(), DocError> {
        self.area.rings().flat_map(Ring::points).try_for_each(|p| p.check(limits))?;
        Ok(())
    }
}
