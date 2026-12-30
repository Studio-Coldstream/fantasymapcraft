//! Surfaces: flat areas of ground: of a town (R6 C2), a square, a garden, a field, water, a quay; of a Battle
//! map (R7 B1), flagstone, planks, dirt, grass, water, a pit, a cave, and outdoors (D338) bog, bare stone, a mass of
//! rock and deep water. Their edge is hard, but for the kinds that may fade ([`SurfaceKind::may_fade`]). What each
//! looks like (its colour, its edge, a field's furrows, how a square opens into the streets) is
//! derived from its kind and the look.
//!
//! **Not a painted region.** A painted region in the ground layer is land, with a coast and what
//! follows from one; a surface only lies on the ground, so it is a payload of its own. The order
//! of a layer's objects is the drawing order: a later surface covers an earlier one.

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{MultiPolygon, Ring};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::check::{count, region_within, stored_struct};
use crate::{DocError, FloorKind, MapKind};

/// The widest fade, in quanta: one usual cell of a Battle map.
pub const MAX_SURFACE_SOFTNESS: u32 = 64 << 10;
/// The most vertices of a surface's area.
pub const MAX_SURFACE_VERTICES: u64 = 1 << 16;

// Serde for the area: written as any region, read within [`MAX_SURFACE_VERTICES`].
region_within!(area_shape, super::MAX_SURFACE_VERTICES);

/// What a surface is: each on the kinds of map [`SurfaceKind::is_of`] says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(description = "What a surface is.")]
pub enum SurfaceKind {
    /// An open square or yard, of the streets' paving: streets open into it.
    Square,
    /// A garden, a green or a park.
    Garden,
    /// A ploughed or sown field.
    Field,
    /// A harbour, a pond or a wide river; on a Battle map, a pool, a moat or a stream.
    Water,
    /// A paved landing beside water.
    Quay,
    /// A Battle map's paved ground.
    Flagstone,
    /// A Battle map's boarded ground: a deck, a stage, a raised floor.
    Planks,
    /// A Battle map's bare ground.
    Dirt,
    /// A Battle map's grown ground.
    Grass,
    /// A hole in a Battle map's ground or floor.
    Pit,
    /// A hollow in a Battle map's rock, whose edge is a wall of rock that blocks sight (R7 B10).
    Cave,
    /// A Battle map's wet ground, with small pools and reeds: walked in, not water.
    Bog,
    /// A Battle map's bare rock underfoot.
    Stone,
    /// A mass of rock that rises from a Battle map's ground, a boundary: nothing but a drawing, so it blocks no sight.
    Rock,
    /// Water of a Battle map too deep to wade: drawn over the water it lies in, without a bank of its own.
    DeepWater,
}

impl SurfaceKind {
    /// Whether a map of `kind` may hold it.
    pub fn is_of(self, kind: MapKind) -> bool {
        match self {
            SurfaceKind::Square | SurfaceKind::Garden | SurfaceKind::Field | SurfaceKind::Quay => kind == MapKind::City,
            SurfaceKind::Water => kind != MapKind::World,
            SurfaceKind::Flagstone
            | SurfaceKind::Planks
            | SurfaceKind::Dirt
            | SurfaceKind::Grass
            | SurfaceKind::Pit
            | SurfaceKind::Cave
            | SurfaceKind::Bog
            | SurfaceKind::Stone
            | SurfaceKind::Rock
            | SurfaceKind::DeepWater => kind == MapKind::Battle,
        }
    }

    /// Whether its edge may fade: grown and bare ground, and deep water into the water round it.
    pub fn may_fade(self) -> bool {
        matches!(self, SurfaceKind::Dirt | SurfaceKind::Grass | SurfaceKind::Bog | SurfaceKind::Stone | SurfaceKind::DeepWater)
    }

    /// Whether the core layer `core` may hold it: one of a map that has it; on a Battle map a cave only in Ground, what lies
    /// outdoors only under the rooms, and in the layers of water and of rock nothing else. Where each goes by itself: [`home`].
    pub fn lies_in(self, core: crate::CoreKind) -> bool {
        use crate::CoreKind::{BattleFloors, BattleTerrain, BattleWater};
        self.is_of(core.map_kind())
            && match core {
                BattleWater => matches!(self, SurfaceKind::Water | SurfaceKind::DeepWater),
                BattleTerrain => self == SurfaceKind::Rock,
                BattleFloors => self != SurfaceKind::Cave && !outdoors(self),
                _ => true,
            }
    }

    /// The floor a room may have that is the same ground, if there is one.
    pub fn floor(self) -> Option<FloorKind> {
        match self {
            SurfaceKind::Flagstone => Some(FloorKind::Flagstone),
            SurfaceKind::Planks => Some(FloorKind::Planks),
            SurfaceKind::Dirt => Some(FloorKind::Dirt),
            SurfaceKind::Grass => Some(FloorKind::Grass),
            _ => None,
        }
    }
}

stored_struct! {
    /// A flat area of ground (see the [module](self) docs).
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Surface via RawSurface = "RawSurface", checked |s| s.validate();
    {
        pub kind: SurfaceKind,
        /// A thing of a pack it is drawn as; `kind` decides what it does, and is drawn where that cannot be.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub drawn_as: Option<crate::PackItemRef>,
        /// How far past the area its colour fades out, in quanta: 0 (a hard edge, and left out) to 65,536; 0 for
        /// a kind that may not fade. What asks what lies where asks the area, without the fade.
        #[serde(default, skip_serializing_if = "hard")]
        #[schemars(range(min = 0, max = MAX_SURFACE_SOFTNESS))]
        pub softness: u32,
        /// Canonical, not empty, at most [`MAX_SURFACE_VERTICES`] vertices, read against that
        /// budget.
        #[serde(with = "area_shape")]
        #[schemars(with = "fantasymapcraft_brush_model::outline::Region", extend("minItems" = 1))]
        pub area: MultiPolygon,
        /// Of rock alone: the water of a Battle map's Water layer runs through it, so it is seen without what the water covers and is whole
        /// again once that is gone. Left out when false: such rock, as maps had it before, covers the water that lies under it.
        #[serde(default, skip_serializing_if = "covers")]
        pub water_through: bool,
    }
}

/// The core layer an area of `kind` goes into by itself: of a town, or for a kind only a Battle map has of that; `map` tells water's. On a
/// Battle map one drawn wholly inside rooms may go on their floor instead.
pub fn home(kind: SurfaceKind, map: MapKind) -> crate::CoreKind {
    use crate::CoreKind as C;
    match kind {
        SurfaceKind::Square => C::CityStreets,
        SurfaceKind::Garden | SurfaceKind::Field => C::CityGround,
        SurfaceKind::Water if map == MapKind::Battle => C::BattleWater,
        SurfaceKind::Water | SurfaceKind::Quay => C::CityWater,
        SurfaceKind::DeepWater => C::BattleWater,
        SurfaceKind::Rock => C::BattleTerrain,
        SurfaceKind::Flagstone
        | SurfaceKind::Planks
        | SurfaceKind::Dirt
        | SurfaceKind::Grass
        | SurfaceKind::Pit
        | SurfaceKind::Cave
        | SurfaceKind::Bog
        | SurfaceKind::Stone => C::BattleGround,
    }
}

/// Whether a Battle map has `kind` only outdoors, under its rooms: bog, bare stone, rock and deep water.
pub fn outdoors(kind: SurfaceKind) -> bool {
    matches!(kind, SurfaceKind::Bog | SurfaceKind::Stone | SurfaceKind::Rock | SurfaceKind::DeepWater)
}

/// Whether a softness is none, which a file leaves out.
fn hard(softness: &u32) -> bool {
    *softness == 0
}

fn covers(water_through: &bool) -> bool {
    !*water_through
}

impl Surface {
    /// An area of `kind` with a hard edge.
    pub fn new(kind: SurfaceKind, area: MultiPolygon) -> Surface {
        Surface { drawn_as: None, kind, softness: 0, area, water_through: false }
    }

    /// Checks the softness and the area's size; its coordinates are checked against the map's limits by the
    /// payload ([`Surface::check_limits`]).
    pub fn validate(&self) -> Result<(), DocError> {
        if self.area.is_empty() {
            return Err(DocError::OutOfRange { field: "surface area" });
        }
        if self.softness > if self.kind.may_fade() { MAX_SURFACE_SOFTNESS } else { 0 } {
            return Err(DocError::OutOfRange { field: "surface softness" });
        }
        if self.water_through && self.kind != SurfaceKind::Rock {
            return Err(DocError::OutOfRange { field: "surface water_through" });
        }
        count("surface vertices", self.area.rings().map(|r| r.points().len()).sum(), 3, MAX_SURFACE_VERTICES)
    }

    /// Checks the area against the map's limits.
    pub fn check_limits(&self, limits: &Limits) -> Result<(), DocError> {
        self.area.rings().flat_map(Ring::points).try_for_each(|p| p.check(limits))?;
        Ok(())
    }
}
