//! Colour roles: what a part of a map paints, named so that any palette of a mode colours any
//! symbol set of the same mode (05-themes §1.3, §1.6).
//!
//! The vocabulary is **fixed per mode** by the pack format: a [`Role`] is one of the names below,
//! and each mode admits its own list ([`Mode::roles`]). A file that names any other role, or a role
//! of another mode, is refused. The lists are drafted from the nine looks of 05-themes §4; a new
//! role is a schema change (a new variant here and in its mode's list), never pack data.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::check::bounded_text;
use crate::{Mode, PackError};

/// The longest role name, in bytes.
pub const MAX_ROLE: u64 = 32;

macro_rules! roles {
    ($( $(#[$attr:meta])* $variant:ident = $name:literal ),* $(,)?) => {
        /// A colour role (see the [module](self) docs): the union of every mode's vocabulary,
        /// written as its snake-case name (`water_ink`, `realm_3`).
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Role { $( $(#[$attr])* $variant ),* }

        impl Role {
            /// Every role, in declaration order.
            pub const ALL: &'static [Role] = &[$( Role::$variant ),*];

            /// The role's name, as files write it.
            pub fn as_str(self) -> &'static str {
                match self { $( Role::$variant => $name ),* }
            }
        }
    };
}

roles! {
    Paper = "paper",
    Ground = "ground",
    Sea = "sea",
    Shade = "shade",
    Forest = "forest",
    ForestShade = "forest_shade",
    Ink = "ink",
    WaterInk = "water_ink",
    Settlement = "settlement",
    Realm1 = "realm_1",
    Realm2 = "realm_2",
    Realm3 = "realm_3",
    Realm4 = "realm_4",
    Realm5 = "realm_5",
    Realm6 = "realm_6",
    Realm7 = "realm_7",
    Realm8 = "realm_8",
    /// Ground colour of a kind of land (R5 BI1), as its seven fellows.
    BiomeGrass = "biome_grass",
    BiomeForest = "biome_forest",
    BiomeFarmland = "biome_farmland",
    BiomeMarsh = "biome_marsh",
    BiomeDesert = "biome_desert",
    BiomeHighland = "biome_highland",
    BiomeTundra = "biome_tundra",
    BiomeWaste = "biome_waste",
    Street = "street",
    RoofTile = "roof_tile",
    RoofSlate = "roof_slate",
    Landmark = "landmark",
    Water = "water",
    Quay = "quay",
    Green = "green",
    Window = "window",
    Surround = "surround",
    Floor = "floor",
    Joint = "joint",
    Planks = "planks",
    Wall = "wall",
    WallCap = "wall_cap",
    WaterEdge = "water_edge",
    Door = "door",
    Metal = "metal",
    Stone = "stone",
    Accent = "accent",
    Grid = "grid",
    /// A prop's wood, a step darker or redder than a timber floor's planks (D125).
    Wood = "wood",
    /// A cast shadow: drawn translucent over whatever it falls on (D125).
    Shadow = "shadow",
}

use Role as R;

const WORLD: &[Role] = &[
    R::Paper,
    R::Ground,
    R::Sea,
    R::Shade,
    R::Forest,
    R::ForestShade,
    R::Ink,
    R::WaterInk,
    R::Settlement,
    R::Realm1,
    R::Realm2,
    R::Realm3,
    R::Realm4,
    R::Realm5,
    R::Realm6,
    R::Realm7,
    R::Realm8,
    R::BiomeGrass,
    R::BiomeForest,
    R::BiomeFarmland,
    R::BiomeMarsh,
    R::BiomeDesert,
    R::BiomeHighland,
    R::BiomeTundra,
    R::BiomeWaste,
];

const CITY: &[Role] = &[R::Ground, R::Street, R::RoofTile, R::RoofSlate, R::Shade, R::Landmark, R::Water, R::Quay, R::Green, R::Ink, R::Window];

const BATTLE: &[Role] = &[
    R::Surround,
    R::Floor,
    R::Joint,
    R::Planks,
    R::Wall,
    R::WallCap,
    R::Water,
    R::WaterEdge,
    R::Door,
    R::Metal,
    R::Stone,
    R::Ink,
    R::Accent,
    R::Grid,
    R::Wood,
    R::Shadow,
    // Grass, as a town's (D314).
    R::Green,
    // The crowns of trees and the leaves of bushes and reeds, seen from above, lit and in shade, as World's (D338).
    R::Forest,
    R::ForestShade,
];

/// The roles drawn translucent by design, the only ones a Battle palette may paint with an alpha:
/// the grid ("present but quiet", 05-themes §4.3) and cast shadows (D125). Every other Battle role
/// is painted opaque; World and City palettes are not held to this.
pub const TRANSLUCENT: &[Role] = &[R::Grid, R::Shadow];

impl Mode {
    /// The roles of this mode whose paint lies over what it falls on, never what a symbol stands on: Battle's
    /// `shadow` (a cast shadow, D125) and City's `shade`, everything in shade hatched over the pieces whose faces it
    /// shades and the ground their shadows fall on (packtool's town generators). A part in any other role stands, whatever
    /// its [`PartKind`](crate::PartKind): a shaded side drawn in its own role (`role = "landmark", kind = "shade"`) is
    /// masonry. World's `shade` is a mountain's side in shade, which stands, so World has none.
    pub fn laid_over(self) -> &'static [Role] {
        match self {
            Mode::World => &[],
            Mode::City => &[R::Shade],
            Mode::Battle => &[R::Shadow],
        }
    }

    /// This mode's colour roles: the only ones its palettes and symbols may name.
    pub fn roles(self) -> &'static [Role] {
        match self {
            Mode::World => WORLD,
            Mode::City => CITY,
            Mode::Battle => BATTLE,
        }
    }
}

impl Role {
    /// The role named `name`, if the pack format has one.
    pub fn parse(name: &str) -> Result<Role, PackError> {
        Role::ALL.iter().copied().find(|r| r.as_str() == name).ok_or(PackError::UnknownRole)
    }

    /// Whether this role is drawn translucent by design ([`TRANSLUCENT`]).
    pub fn is_translucent(self) -> bool {
        TRANSLUCENT.contains(&self)
    }

    /// Whether a map's own colour for this role may be see-through: the roles drawn translucent by design, and `shade`, which
    /// a look may draw as a wash over the ground (World Pencil's).
    pub fn may_be_translucent(self) -> bool {
        self.is_translucent() || self == R::Shade
    }

    /// Whether `mode`'s vocabulary has this role.
    pub fn is_of(self, mode: Mode) -> bool {
        mode.roles().contains(&self)
    }

    /// `Ok` if `mode`'s vocabulary has this role.
    pub(crate) fn check(self, mode: Mode) -> Result<(), PackError> {
        if self.is_of(mode) { Ok(()) } else { Err(PackError::RoleNotInMode { role: self.as_str(), mode: mode.id() }) }
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for Role {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Role {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Role::parse(&bounded_text(d, "role", MAX_ROLE)?).map_err(serde::de::Error::custom)
    }
}
