//! Map kinds, core layers and the user layers and groups inside them (architecture §2.2; D4, D13,
//! D18, D21).
//!
//! A map's core layers are fixed by its kind ([`MapKind::core_kinds`]), bottom to top, each with a
//! stable id (`world.land`) and an English name that is a translation key. Inside each core layer
//! are user layers and groups, at least one user layer, and the user layer new content goes into
//! (`insert_into`).
//!
//! **The tree is flat**: a core layer's nodes are one list, bottom to top, each naming its parent
//! group (or none, for the core layer itself). A parent comes before its children, and what is in a
//! group follows it directly, with nothing else between ([`CoreLayer::check_groups`]; #175). Groups
//! nest at most [`MAX_GROUP_DEPTH`] deep. A flat list reads without recursion, so no input can
//! nest the reader deeper than the schema.
//!
//! These types are not read or written on their own: a map writes its layer tree without the
//! objects, and each object names its user layer ([`crate::map`]), so a map cannot place more
//! objects than it has.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use fantasymapcraft_base::ObjectId;
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::check::{bounded_list, bounded_str, bounded_text, count, int, text};
use crate::{DocError, LayerId};

/// The most user layers and groups in one core layer.
pub const MAX_LAYER_NODES: u64 = 1024;
/// The deepest groups nest: a user layer inside this many groups at most.
pub const MAX_GROUP_DEPTH: u64 = 8;
/// The longest layer, group or object name, in bytes.
pub const MAX_NAME: u64 = 256;
/// The most objects in a map.
pub const MAX_OBJECTS: u64 = 1 << 20;
/// A user layer's or group's opacity when it is fully opaque, in percent (the most it can be).
pub const FULL_OPACITY: u8 = 100;

bounded_list!(max_nodes, "layer nodes", MAX_LAYER_NODES);
bounded_str!(name_str, "name", MAX_NAME);

/// The three modes' map kinds (D4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MapKind {
    World,
    City,
    Battle,
}

impl MapKind {
    /// The core layers of this kind, bottom to top (architecture §2.2; D21): those every map has ([`MapKind::first_core_kinds`]), and
    /// later ones, which a map has once an edit needed them ([`CoreKind::is_later`]).
    pub fn core_kinds(self) -> &'static [CoreKind] {
        use CoreKind::*;
        match self {
            MapKind::World => &[WorldPaper, WorldLand, WorldWater, WorldTerrain, WorldPlaces, WorldRealms, WorldNames, WorldFinish],
            MapKind::City => &[CityPaper, CityGround, CityWater, CityStreets, CityWalls, CityBuildings, CityNames, CityFinish],
            MapKind::Battle => {
                &[BattleGround, BattleWater, BattleTerrain, BattleFloors, BattleWalls, BattleOpenings, BattleProps, BattleTrees, BattleNotes, BattleGrid]
            }
        }
    }

    /// The core layers a map of this kind is made with, for ever: a journal begins with the making of its map and numbers its layers anew
    /// when it is replayed, so with another one every id after them would name something else (docs/map-format.md §4.5).
    pub fn first_core_kinds(self) -> &'static [CoreKind] {
        use CoreKind::*;
        match self {
            MapKind::World | MapKind::City => self.core_kinds(),
            MapKind::Battle => &[BattleGround, BattleFloors, BattleWalls, BattleOpenings, BattleProps, BattleNotes, BattleGrid],
        }
    }

    /// Whether maps of this kind have paper (World and City; §2.5).
    pub fn has_paper(self) -> bool {
        !matches!(self, MapKind::Battle)
    }

    /// The English name, a translation key.
    pub fn english(self) -> &'static str {
        match self {
            MapKind::World => "World",
            MapKind::City => "City",
            MapKind::Battle => "Battle",
        }
    }
}

/// What a core layer can take (§2.2): checked by every edit and when a map is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum PayloadKind {
    /// A painted region: land, water, ground (membership by latest wins).
    PaintedRegion,
    /// A group of painted marks: ink, wear, hatching (erase-then-compose).
    PaintedMarks,
    /// A placed symbol: a mountain, a tree, a ship, a town mark ([`crate::Payload::Instance`]).
    Instance,
    /// An area filled with symbols, which its instances name ([`crate::Payload::FillArea`]).
    FillArea,
    /// A river, road, trail or sea route ([`crate::Payload::Line`]).
    Line,
    /// Text at a point or along a curve ([`crate::Payload::Label`]).
    Label,
    /// A named area of land ([`crate::Payload::Realm`]).
    Realm,
    /// A scale bar, frame, key of places or title box ([`crate::Payload::Decoration`]).
    Decoration,
    /// A road junction ([`crate::Payload::Junction`]): only in the layers that take routes.
    Junction,
    /// A soft-edged area of ground colour ([`crate::Payload::Biome`]): only in the World land layer.
    Biome,
    /// A flat area of ground, such as a square or a field ([`crate::Payload::Surface`]):
    /// only in a City map's ground, water and street layers and a Battle map's ground, water, terrain and floors.
    Surface,
    /// A part of a town that fills itself ([`crate::Payload::Quarter`]): only in the Buildings layer,
    /// with what stands in it.
    Quarter,
    /// A town wall ([`crate::Payload::Wall`]): only in the Walls layer, with its towers and gates.
    Wall,
    /// A Battle map's wall plan ([`crate::Payload::WallPlan`]): only in its Walls layer.
    WallPlan,
}

impl PayloadKind {
    /// The English name, a translation key.
    pub fn english(self) -> &'static str {
        match self {
            PayloadKind::PaintedRegion => "painted areas",
            PayloadKind::PaintedMarks => "painted marks",
            PayloadKind::Instance => "placed symbols",
            PayloadKind::FillArea => "fill areas",
            PayloadKind::Line => "rivers and roads",
            PayloadKind::Label => "labels",
            PayloadKind::Realm => "realms",
            PayloadKind::Decoration => "decorations",
            PayloadKind::Junction => "junctions",
            PayloadKind::Biome => "biomes",
            PayloadKind::Surface => "areas of ground",
            PayloadKind::Quarter => "quarters",
            PayloadKind::Wall => "town walls",
            PayloadKind::WallPlan => "wall plans",
        }
    }
}

macro_rules! core_kinds {
    ($( $variant:ident = $id:literal, $name:literal, $map:ident, regions: $regions:literal, marks: $marks:literal, symbols: $symbols:literal, fills: $fills:literal, lines: $lines:literal, labels: $labels:literal, realms: $realms:literal, decorations: $decorations:literal; )*) => {
        /// A core layer, by its stable id. The set a map has is fixed by its kind.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum CoreKind { $( $variant ),* }

        impl CoreKind {
            /// Every core kind, of every map kind.
            pub const ALL: &'static [CoreKind] = &[$( CoreKind::$variant ),*];

            /// The stable id, as stored and as tools and agents name it (`world.land`).
            pub fn id(self) -> &'static str {
                match self { $( CoreKind::$variant => $id ),* }
            }

            /// The English name, a translation key.
            pub fn english_name(self) -> &'static str {
                match self { $( CoreKind::$variant => $name ),* }
            }

            /// The map kind this core layer belongs to.
            pub fn map_kind(self) -> MapKind {
                match self { $( CoreKind::$variant => MapKind::$map ),* }
            }

            /// Whether this layer takes content of `kind` (provisional: the table below is
            /// architecture §2.2's reading for P0c's painting and R5's symbols, fill areas, lines,
            /// labels, realms and decorations; R5 LI5a's junctions, in the road layers only,
            /// [`CoreKind::takes_routes`]). A layer that takes fill areas takes the symbols they
            /// place.
            pub fn accepts(self, kind: PayloadKind) -> bool {
                match (self, kind) {
                    $( (CoreKind::$variant, PayloadKind::PaintedRegion) => $regions, )*
                    $( (CoreKind::$variant, PayloadKind::PaintedMarks) => $marks, )*
                    $( (CoreKind::$variant, PayloadKind::Instance) => $symbols, )*
                    $( (CoreKind::$variant, PayloadKind::FillArea) => $fills, )*
                    $( (CoreKind::$variant, PayloadKind::Line) => $lines, )*
                    $( (CoreKind::$variant, PayloadKind::Label) => $labels, )*
                    $( (CoreKind::$variant, PayloadKind::Realm) => $realms, )*
                    $( (CoreKind::$variant, PayloadKind::Decoration) => $decorations, )*
                    (core, PayloadKind::Junction) => core.takes_routes(),
                    (core, PayloadKind::Biome) => core == CoreKind::WorldLand,
                    (core, PayloadKind::Surface) => matches!(
                        core,
                        CoreKind::CityGround
                            | CoreKind::CityWater
                            | CoreKind::CityStreets
                            | CoreKind::BattleGround
                            | CoreKind::BattleWater
                            | CoreKind::BattleTerrain
                            | CoreKind::BattleFloors
                    ),
                    (core, PayloadKind::Quarter) => core == CoreKind::CityBuildings,
                    (core, PayloadKind::Wall) => core == CoreKind::CityWalls,
                    (core, PayloadKind::WallPlan) => core == CoreKind::BattleWalls,
                }
            }

            /// The core kind with this stable id.
            pub fn from_id(id: &str) -> Option<CoreKind> {
                match id { $( $id => Some(CoreKind::$variant), )* _ => None }
            }
        }
    };
}

core_kinds! {
    WorldPaper = "world.paper", "Paper", World, regions: false, marks: true, symbols: false, fills: false, lines: false, labels: false, realms: false, decorations: false;
    WorldLand = "world.land", "Land", World, regions: true, marks: true, symbols: false, fills: false, lines: false, labels: false, realms: false, decorations: false;
    WorldWater = "world.water", "Water", World, regions: true, marks: true, symbols: true, fills: true, lines: true, labels: false, realms: false, decorations: false;
    WorldTerrain = "world.terrain", "Terrain", World, regions: true, marks: true, symbols: true, fills: true, lines: false, labels: false, realms: false, decorations: false;
    WorldPlaces = "world.places", "Places", World, regions: false, marks: true, symbols: true, fills: false, lines: true, labels: false, realms: false, decorations: false;
    WorldRealms = "world.realms", "Realms", World, regions: true, marks: true, symbols: false, fills: false, lines: false, labels: false, realms: true, decorations: false;
    WorldNames = "world.names", "Names", World, regions: false, marks: false, symbols: false, fills: false, lines: false, labels: true, realms: false, decorations: false;
    WorldFinish = "world.finish", "Finish", World, regions: false, marks: true, symbols: true, fills: false, lines: false, labels: false, realms: false, decorations: true;
    CityPaper = "city.paper", "Paper", City, regions: false, marks: true, symbols: false, fills: false, lines: false, labels: false, realms: false, decorations: false;
    CityGround = "city.ground", "Ground", City, regions: true, marks: true, symbols: true, fills: true, lines: false, labels: false, realms: false, decorations: false;
    CityWater = "city.water", "Water", City, regions: true, marks: true, symbols: true, fills: true, lines: true, labels: false, realms: false, decorations: false;
    CityStreets = "city.streets", "Streets", City, regions: false, marks: true, symbols: true, fills: false, lines: true, labels: false, realms: false, decorations: false;
    CityWalls = "city.walls", "Walls", City, regions: false, marks: true, symbols: true, fills: false, lines: false, labels: false, realms: false, decorations: false;
    CityBuildings = "city.buildings", "Buildings", City, regions: false, marks: true, symbols: true, fills: true, lines: false, labels: false, realms: false, decorations: false;
    CityNames = "city.names", "Names", City, regions: false, marks: false, symbols: false, fills: false, lines: false, labels: true, realms: false, decorations: false;
    CityFinish = "city.finish", "Finish", City, regions: false, marks: true, symbols: true, fills: false, lines: false, labels: false, realms: false, decorations: true;
    BattleGround = "battle.ground", "Ground", Battle, regions: true, marks: true, symbols: true, fills: true, lines: false, labels: false, realms: false, decorations: false;
    BattleWater = "battle.water", "Water", Battle, regions: false, marks: false, symbols: false, fills: false, lines: false, labels: false, realms: false, decorations: false;
    BattleTerrain = "battle.terrain", "Terrain", Battle, regions: false, marks: false, symbols: true, fills: true, lines: false, labels: false, realms: false, decorations: false;
    BattleFloors = "battle.floors", "Floors", Battle, regions: true, marks: true, symbols: true, fills: true, lines: false, labels: false, realms: false, decorations: false;
    BattleWalls = "battle.walls", "Walls", Battle, regions: false, marks: true, symbols: true, fills: false, lines: false, labels: false, realms: false, decorations: false;
    BattleOpenings = "battle.openings", "Openings", Battle, regions: false, marks: false, symbols: true, fills: false, lines: false, labels: false, realms: false, decorations: false;
    BattleProps = "battle.props", "Props", Battle, regions: false, marks: true, symbols: true, fills: true, lines: false, labels: false, realms: false, decorations: false;
    BattleTrees = "battle.trees", "Trees", Battle, regions: false, marks: false, symbols: true, fills: true, lines: false, labels: false, realms: false, decorations: false;
    BattleNotes = "battle.notes", "Notes", Battle, regions: false, marks: true, symbols: true, fills: false, lines: false, labels: true, realms: false, decorations: false;
    BattleGrid = "battle.grid", "Grid", Battle, regions: false, marks: false, symbols: false, fills: false, lines: false, labels: false, realms: false, decorations: false;
}

impl CoreKind {
    /// Whether this is a map kind's road layer: where routes go by default and the only layers
    /// that take junctions (`world.places`, `city.streets`; R5 LI5a).
    pub fn takes_routes(self) -> bool {
        matches!(self, CoreKind::WorldPlaces | CoreKind::CityStreets)
    }

    /// Whether a map has this layer only once an edit needed it (D338): it is made with the others ([`MapKind::first_core_kinds`]), and
    /// one it does not have is empty, shown and not locked.
    pub fn is_later(self) -> bool {
        !self.map_kind().first_core_kinds().contains(&self)
    }

    /// Whether this is a map's paper layer.
    pub fn is_paper(self) -> bool {
        matches!(self, CoreKind::WorldPaper | CoreKind::CityPaper)
    }
}

impl Serialize for CoreKind {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.id())
    }
}

impl JsonSchema for CoreKind {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "CoreLayerName".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let ids: Vec<&str> = CoreKind::ALL.iter().map(|k| k.id()).collect();
        schemars::json_schema!({ "description": "A core layer of a map, by its name.", "type": "string", "enum": ids })
    }
}

impl<'de> Deserialize<'de> for CoreKind {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let id = bounded_text(d, "core layer", 32)?;
        CoreKind::from_id(&id).ok_or_else(|| serde::de::Error::custom(format!("unknown core layer {id:?}")))
    }
}

/// What a node of the layer tree is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeKind {
    /// A user layer, holding objects bottom to top.
    Layer { objects: Vec<ObjectId> },
    /// A group of user layers and groups (the nodes that name it as parent).
    Group,
}

/// A user layer or group inside a core layer.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerNode {
    pub id: LayerId,
    /// The group this node is in; `None` for the core layer itself.
    pub parent: Option<LayerId>,
    /// At most [`MAX_NAME`] bytes.
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    /// In percent, 0 (transparent) to [`FULL_OPACITY`]: applied to the composed layer or group,
    /// never to each object in it (drawn from R5's LO1; stored only until then).
    pub opacity: u8,
    /// Optional size factor, 0.1 to 10; absent means one.
    pub size_multiplier: Option<f64>,
    pub kind: NodeKind,
}

impl LayerNode {
    /// A new, visible, opaque and unlocked user layer with no objects.
    pub fn layer(id: LayerId, parent: Option<LayerId>, name: impl Into<String>) -> Self {
        Self {
            id,
            parent,
            name: name.into(),
            visible: true,
            locked: false,
            opacity: FULL_OPACITY,
            size_multiplier: None,
            kind: NodeKind::Layer { objects: Vec::new() },
        }
    }

    /// Checks the name's length, the opacity and the object count.
    pub fn validate(&self) -> Result<(), DocError> {
        text("name", &self.name, MAX_NAME)?;
        if let Some(scale) = self.size_multiplier {
            crate::check::range("size_multiplier", scale, 0.1, 10.0)?;
        }
        int("layer opacity", self.opacity.into(), 0, FULL_OPACITY.into())?;
        match &self.kind {
            NodeKind::Layer { objects } => count("layer objects", objects.len(), 0, MAX_OBJECTS),
            NodeKind::Group => Ok(()),
        }
    }

    /// The objects of a user layer; none for a group.
    pub fn objects(&self) -> &[ObjectId] {
        match &self.kind {
            NodeKind::Layer { objects } => objects,
            NodeKind::Group => &[],
        }
    }
}

/// A group whose layers lay apart and were put together ([`crate::Map::with_groups_together`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gathered {
    pub core: CoreKind,
    pub group: LayerId,
    pub name: String,
    /// Whether a drawn layer of the group and a drawn one outside it changed places: where they overlap, the
    /// map is drawn otherwise than before.
    pub seen: bool,
}

/// `i` and the groups it is in, inner first, each by its place in the list; `parent` has each node's own.
fn upwards(parent: &[Option<usize>], i: usize) -> impl Iterator<Item = usize> {
    std::iter::successors(Some(i), |&i| parent.get(i).copied().flatten())
}

/// The nodes that have all that is in them together in `order`.
fn together(order: &[usize], parent: &[Option<usize>]) -> BTreeSet<usize> {
    let mut spans: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
    for (at, &i) in order.iter().enumerate() {
        for node in upwards(parent, i) {
            // Where the first of them is, and how many there are up to here.
            let (_, count) = spans.entry(node).or_insert((at, 0));
            *count += 1;
        }
    }
    let ends: BTreeMap<usize, usize> = order.iter().enumerate().flat_map(|(at, &i)| upwards(parent, i).map(move |node| (node, at))).collect();
    spans.into_iter().filter(|(node, (first, count))| ends.get(node).is_some_and(|last| last + 1 == first + count)).map(|(node, _)| node).collect()
}

/// A core layer: its kind, visibility and lock, its user layers and groups (bottom to top, flat;
/// see the [module](self) docs) and the user layer new content goes into.
#[derive(Clone, Debug, PartialEq)]
pub struct CoreLayer {
    pub kind: CoreKind,
    pub visible: bool,
    pub locked: bool,
    /// 1 to [`MAX_LAYER_NODES`] nodes, at least one a user layer.
    pub nodes: Vec<LayerNode>,
    pub insert_into: LayerId,
}

impl CoreLayer {
    /// The core layer `kind` as a map gets it: one user layer named after it to insert into, shown, and only the paper layer locked (D19).
    pub fn empty(kind: CoreKind, id: LayerId) -> CoreLayer {
        CoreLayer { kind, visible: true, locked: kind.is_paper(), nodes: vec![LayerNode::layer(id, None, kind.english_name())], insert_into: id }
    }

    /// Checks every node, that ids are unique, that each parent is a group listed earlier, the
    /// nesting depth, and that `insert_into` is a user layer of this core layer. That groups are
    /// together is asked for apart ([`CoreLayer::check_groups`]): the steps of one edit pass through
    /// lists where one is not.
    pub fn validate(&self) -> Result<(), DocError> {
        count("layer nodes", self.nodes.len(), 1, MAX_LAYER_NODES)?;
        // Each node's depth: 0 at the core layer, and whether it is a group.
        let mut seen: BTreeMap<LayerId, (u64, bool)> = BTreeMap::new();
        for n in &self.nodes {
            n.validate()?;
            let depth = match n.parent {
                None => 0,
                Some(p) => match seen.get(&p) {
                    None => return Err(DocError::UnknownLayer { id: p }),
                    Some((_, false)) => return Err(DocError::WrongNodeKind { id: p }),
                    // Groups are shallower than the cap (below), so this is at most the cap.
                    Some((d, true)) => d + 1,
                },
            };
            let group = matches!(n.kind, NodeKind::Group);
            if group && depth >= MAX_GROUP_DEPTH {
                return Err(DocError::TooDeep { max: MAX_GROUP_DEPTH });
            }
            if seen.insert(n.id, (depth, group)).is_some() {
                return Err(DocError::DuplicateId { id: n.id.0 });
            }
        }
        match seen.get(&self.insert_into) {
            None => Err(DocError::UnknownLayer { id: self.insert_into }),
            Some((_, true)) => Err(DocError::WrongNodeKind { id: self.insert_into }),
            Some((_, false)) => Ok(()),
        }
    }

    /// Checks that what is in a group follows it directly in the list, whatever lies outside it
    /// before or after. Of a list [`CoreLayer::validate`] passes; linear.
    pub fn check_groups(&self) -> Result<(), DocError> {
        // The groups the node before is in, itself if it is one, outermost first.
        let mut open: Vec<LayerId> = Vec::new();
        for n in &self.nodes {
            let depth = match n.parent {
                None => 0,
                Some(p) => open.iter().rposition(|g| *g == p).ok_or(DocError::GroupApart { id: p })? + 1,
            };
            open.truncate(depth);
            if n.kind == NodeKind::Group {
                open.push(n.id);
            }
        }
        Ok(())
    }

    /// Where `id` and all that is in it lie in the list, whose groups are together.
    pub fn block(&self, id: LayerId) -> Option<Range<usize>> {
        let start = self.nodes.iter().position(|n| n.id == id)?;
        let mut within = BTreeSet::from([id]);
        let inside = self.nodes.iter().skip(start + 1).take_while(|n| n.parent.is_some_and(|p| within.contains(&p)) && within.insert(n.id)).count();
        Some(start..start + 1 + inside)
    }

    /// The steps ([`crate::Map::with_node_moved`]: a node and its new position) that move `id`, with all
    /// that is in it, to where `id` is at position `to`: none when it is there. Each step leaves a list
    /// that [`CoreLayer::validate`] passes, the last one whose groups are together, as they are in this one.
    /// Refused where that would put it out of its group or between what is in another
    /// ([`DocError::GroupApart`]), and past the end.
    pub fn block_moves(&self, id: LayerId, to: usize) -> Result<Vec<(LayerId, usize)>, DocError> {
        let unknown = || DocError::UnknownLayer { id };
        let block = self.block(id).ok_or_else(unknown)?;
        let moving = self.nodes.get(block.clone()).ok_or_else(unknown)?;
        let rest = self.nodes.len() - moving.len();
        if to > rest {
            return Err(DocError::OutOfRange { field: "layer position" });
        }
        let parent = moving.first().and_then(|n| n.parent);
        // Among the other nodes: from its group's first place to just past its last.
        let room = match parent {
            None => 0..=rest,
            Some(p) => self.block(p).map(|b| b.start + 1..=b.end - moving.len()).ok_or_else(unknown)?,
        };
        // What would come directly after it is beside it, or past its group.
        let after = self.nodes.get(if to < block.start { to } else { to + moving.len() });
        let apart = match (parent, after.and_then(|n| n.parent)) {
            (Some(p), _) if !room.contains(&to) => Some(p),
            (p, Some(other)) if p != Some(other) && to < *room.end() => Some(other),
            _ => None,
        };
        if let Some(id) = apart {
            return Err(DocError::GroupApart { id });
        }
        let steps = moving.iter().enumerate().map(|(i, n)| (n.id, to + i));
        Ok(match to.cmp(&block.start) {
            std::cmp::Ordering::Equal => Vec::new(),
            // Down, each to just after the one before it; up, the last first, each to just before the one after it.
            std::cmp::Ordering::Less => steps.collect(),
            std::cmp::Ordering::Greater => steps.rev().collect(),
        })
    }

    /// Puts together what is in each group whose layers lie apart, as they could in a map of a draft of
    /// the format (docs/map-format.md §5.7), and says which those were.
    ///
    /// A group's own keep their order, and so does all else. They go where the fewest pairs of a drawn
    /// layer of the group and a drawn one outside it change places, the highest of such places when there
    /// are several: a pair that changes places may be drawn otherwise ([`Gathered::seen`]).
    pub(crate) fn put_groups_together(&mut self) -> Vec<Gathered> {
        if self.check_groups().is_ok() {
            return Vec::new();
        }
        let at: BTreeMap<LayerId, usize> = self.nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
        // By place in the list as it was: a parent comes before what is in it.
        let parent: Vec<Option<usize>> = self.nodes.iter().map(|n| n.parent.and_then(|p| at.get(&p).copied())).collect();
        let up = |i: usize| upwards(&parent, i);
        let shown = |n: &LayerNode| n.visible && n.opacity > 0;
        let drawn: Vec<bool> = (0..self.nodes.len())
            .map(|i| self.visible && self.nodes.get(i).is_some_and(|n| !n.objects().is_empty()) && up(i).all(|i| self.nodes.get(i).is_some_and(shown)))
            .collect();
        let drawn = |i: usize| drawn.get(i).copied().unwrap_or(false);
        let mut order: Vec<usize> = (0..self.nodes.len()).collect();
        let mut out = Vec::new();
        // What is in a group comes after it, so an inner group is done before the one it is in.
        let groups: Vec<usize> = (0..self.nodes.len()).rev().filter(|&g| self.nodes.get(g).is_some_and(|n| n.kind == NodeKind::Group)).collect();
        for g in groups {
            let own = |i: usize| up(i).any(|i| i == g);
            let (Some(first), Some(last)) = (order.iter().position(|&i| own(i)), order.iter().rposition(|&i| own(i))) else { continue };
            let Some(span) = order.get(first..=last) else { continue };
            let (members, others): (Vec<usize>, Vec<usize>) = span.iter().partition(|&&i| own(i));
            if others.is_empty() {
                continue;
            }
            let whole = together(&order, &parent);
            // The outermost group that lies together and that `i` is in and `g` is not.
            let run = |i: usize| up(i).take_while(|&i| !up(g).any(|a| a == i)).filter(|i| whole.contains(i)).last();
            // Drawn ones of the group beneath and above each of the others.
            let all = members.iter().filter(|&&i| drawn(i)).count();
            let mut beneath = 0;
            let mut sides = Vec::with_capacity(others.len());
            for &i in span {
                if own(i) {
                    beneath += usize::from(drawn(i));
                } else {
                    sides.push(if drawn(i) { (beneath, all - beneath) } else { (0, 0) });
                }
            }
            // Under all the others, then over one more of them at a time.
            let mut changed: usize = sides.iter().map(|(_, above)| above).sum();
            let (mut best, mut fewest) = (0, changed);
            for (i, (beneath, above)) in sides.iter().enumerate() {
                changed = changed - above + beneath;
                let between = others.get(i).zip(others.get(i + 1)).is_some_and(|(&a, &b)| run(a).is_some() && run(a) == run(b));
                if changed <= fewest && !between {
                    (best, fewest) = (i + 1, changed);
                }
            }
            let (under, over) = others.split_at(best);
            let new = [under, members.as_slice(), over].concat();
            order.splice(first..=last, new);
            if let Some(n) = self.nodes.get(g) {
                out.push(Gathered { core: self.kind, group: n.id, name: n.name.clone(), seen: fewest > 0 });
            }
        }
        let mut nodes: Vec<Option<LayerNode>> = std::mem::take(&mut self.nodes).into_iter().map(Some).collect();
        self.nodes = order.iter().filter_map(|&i| nodes.get_mut(i).and_then(Option::take)).collect();
        out.reverse();
        out
    }

    /// The node with this id.
    pub fn node(&self, id: LayerId) -> Option<&LayerNode> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// Whether `id` or a group it is in is locked, or this core layer is.
    pub fn is_locked(&self, id: LayerId) -> bool {
        if self.locked {
            return true;
        }
        let mut at = self.node(id);
        // Parents come before children, so this ends; the bound only keeps it obviously finite.
        for _ in 0..=MAX_GROUP_DEPTH {
            match at {
                None => return false,
                Some(n) if n.locked => return true,
                Some(n) => at = n.parent.and_then(|p| self.node(p)),
            }
        }
        false
    }
}
