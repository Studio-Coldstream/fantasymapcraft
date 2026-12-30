//! Point-by-point canvas tools (D166 J5, R5 V6a; D166 J4): `land.fill_polygon` (Land),
//! `land.outline` (Land, shown before it is kept: [`crate::panels::outline`]), `route.draw` (Places),
//! `river.draw` (Water), `realm.draw` (Realms), `scatter.fill` (Terrain), `surface.draw` (a City
//! map's Ground, Water and Streets, a Battle map's Ground and Floors) and `surface.pier` (a City map's Water: a pier from the shore out,
//! its first point on the bank and its last its head).
//!
//! Each tool shares one gesture on the canvas: click places a point, `Space` places one at the
//! keyboard cursor, `Backspace` removes the last point, double-click or `Enter` finishes the shape
//! (one registered command, one undo step; AGENTS.md rule 14), and `Escape` cancels. `Fill`, Road,
//! River, Realm and Area also accept freehand drags on the canvas (#658): a drag finishes on release, or
//! extends the points clicked before it (but for `Fill`). The live line or lasso drawn while placing is an
//! overlay only, never a document change.

use egui::{Color32, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use fantasymapcraft_derive::build::FALLBACK_REALMS;
use fantasymapcraft_doc::{CoreKind, LookOverrides, MapKind, SurfaceKind};
use fantasymapcraft_pack::{Colour, Look, Pack, Paint, Role};

use crate::i18n::{tr, trf};
use crate::panels::kind_pictures::{About, AboutOf, SIZE, Shown};
use crate::theme::Tokens;

/// Snap reach in screen points sent as `{"snap": {"reach": …}}` for `route.draw` ends, converted
/// to map units at the canvas's current zoom (see `fantasymapcraft_tools::line::Snap::reach`).
pub const SNAP_PT: f64 = 10.0;

/// The eight World realm colour roles (`realm_1` to `realm_8`).
pub const REALM_ROLES: [Role; 8] = [Role::Realm1, Role::Realm2, Role::Realm3, Role::Realm4, Role::Realm5, Role::Realm6, Role::Realm7, Role::Realm8];

/// How wide the Pier tool builds, and how long a head across its end (0: none), in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PierSettings {
    pub width: f64,
    pub head: f64,
}

impl Default for PierSettings {
    fn default() -> Self {
        Self { width: fantasymapcraft_tools::surface::pier::DEFAULT_WIDTH_M, head: 0.0 }
    }
}

impl PierSettings {
    /// `surface.pier`'s parameters for `steps`: a head shorter than the pier is as wide, as the
    /// command asks.
    pub fn params(&self, steps: Vec<serde_json::Value>) -> serde_json::Value {
        let mut p = serde_json::json!({ "steps": steps, "width": self.width });
        if self.head > 0.0 {
            p["head"] = serde_json::json!(self.head.max(self.width));
        }
        p
    }
}

/// Which point-by-point tool is active on the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepsKind {
    LandPolygon,
    Outline,
    Road,
    River,
    Realm,
    Fill,
    /// An area of ground: a town's square, garden, field, water or quay; a Battle map's flagstone, planks, dirt, grass,
    /// water or pit.
    Area,
    /// Houses along a street that is there ([`crate::app::houses`]): no points are placed.
    Houses,
    /// A town wall, open or round the town ([`Steps::wall_open`]): its towers and gates come with it.
    Wall,
    /// A pier from the shore out into a town's water.
    Pier,
    /// A Battle map's room by its corners, with its floor and walls ([`crate::app::battle`]).
    Room,
    /// A Battle map's freestanding wall.
    BattleWall,
    /// A door, window, arch or the like put on a Battle map's wall where it is clicked: no points are placed.
    Opening,
    /// A Battle map's room, freestanding wall or opening deleted where it is clicked: no points are placed.
    Erase,
    /// Two of a Battle map's rooms joined, chosen by a click or by Tab and Enter: no points are placed.
    Join,
    /// A shape cut out of a Battle map's room, by its corners.
    Cut,
    /// A Battle map's room split in two by a line across it.
    Split,
    /// Gives a Battle map's wall another material, or a room another floor, what a click finds (R7 B2).
    Restyle,
    /// A table put on a Battle map with its chairs where it is clicked (R7 B5): no points are placed.
    Table,
    /// A cave dug in a Battle map's rock, or filled in, round an outline (R7 B10).
    Cave,
    /// The same along a line, as wide as the bar says.
    Tunnel,
    /// Says how long a way is, or how large the area it goes round; it draws nothing (N-W-12, N-B-10).
    Measure,
    /// The area Generate keeps its land to (N-W-17): it draws nothing, and ends back in Generate ([`crate::panels::generate`]).
    LandArea,
}

impl StepsKind {
    /// The registered command this tool runs when finished.
    pub fn tool_id(self) -> &'static str {
        match self {
            StepsKind::LandPolygon => "land.fill_polygon",
            StepsKind::Outline => "land.outline",
            StepsKind::Road => "route.draw",
            StepsKind::River => "river.draw",
            StepsKind::Realm => "realm.draw",
            StepsKind::Fill => "scatter.fill",
            StepsKind::Area => "surface.draw",
            StepsKind::Houses => "houses.row",
            StepsKind::Wall => "walls.draw",
            StepsKind::Pier => "surface.pier",
            StepsKind::Room => "battle.room",
            StepsKind::BattleWall => "battle.wall",
            StepsKind::Opening => "battle.opening",
            StepsKind::Erase => "battle.delete",
            StepsKind::Join => "battle.merge",
            StepsKind::Cut => "battle.cut",
            StepsKind::Split => "battle.split",
            StepsKind::Restyle => "battle.restyle",
            StepsKind::Table => "symbol.table_set",
            StepsKind::Cave | StepsKind::Tunnel => "battle.cave",
            StepsKind::Measure => "map.measure",
            StepsKind::LandArea => "world.generate",
        }
    }

    /// Maps a registered command id to its steps tool, if it uses one.
    pub fn of_tool(id: &str) -> Option<StepsKind> {
        match id {
            "land.fill_polygon" => Some(StepsKind::LandPolygon),
            "land.outline" => Some(StepsKind::Outline),
            "route.draw" => Some(StepsKind::Road),
            "river.draw" => Some(StepsKind::River),
            "realm.draw" => Some(StepsKind::Realm),
            "scatter.fill" => Some(StepsKind::Fill),
            "surface.draw" => Some(StepsKind::Area),
            "houses.row" => Some(StepsKind::Houses),
            "walls.draw" => Some(StepsKind::Wall),
            "surface.pier" => Some(StepsKind::Pier),
            "battle.room" => Some(StepsKind::Room),
            "battle.wall" => Some(StepsKind::BattleWall),
            "battle.opening" => Some(StepsKind::Opening),
            "battle.delete" => Some(StepsKind::Erase),
            "battle.merge" => Some(StepsKind::Join),
            "battle.cut" => Some(StepsKind::Cut),
            "battle.split" => Some(StepsKind::Split),
            "battle.restyle" => Some(StepsKind::Restyle),
            "symbol.table_set" => Some(StepsKind::Table),
            "battle.cave" => Some(StepsKind::Cave),
            "map.measure" => Some(StepsKind::Measure),
            _ => None,
        }
    }

    /// English display name (translation key).
    pub fn name(self) -> &'static str {
        match self {
            StepsKind::LandPolygon => "Land by points",
            StepsKind::Outline => "Outline to land",
            StepsKind::Road => "Road",
            StepsKind::River => "River by points",
            StepsKind::Realm => "Realm",
            StepsKind::Fill => "Fill with symbols",
            StepsKind::Area => "Area",
            StepsKind::Houses => "Houses",
            StepsKind::Wall => "Wall",
            StepsKind::Pier => "Pier",
            StepsKind::Room => "Room",
            StepsKind::BattleWall => "Wall",
            StepsKind::Opening => "Door or window",
            StepsKind::Erase => "Delete",
            StepsKind::Join => "Join",
            StepsKind::Cut => "Cut",
            StepsKind::Split => "Split",
            StepsKind::Restyle => "Restyle",
            StepsKind::Table => "Table with chairs",
            StepsKind::Cave => "Cave",
            StepsKind::Tunnel => "Tunnel",
            StepsKind::Measure => "Measure",
            StepsKind::LandArea => "Area for land",
        }
    }

    /// Whether a click or Space acts at once, placing no point to finish later.
    pub fn acts_at_once(self) -> bool {
        matches!(self, StepsKind::Houses | StepsKind::Opening | StepsKind::Erase | StepsKind::Join | StepsKind::Restyle | StepsKind::Table)
    }

    /// Whether it puts its points on a Battle map's lattice ([`crate::app::battle`]).
    pub fn on_plan(self) -> bool {
        matches!(
            self,
            StepsKind::Area
                | StepsKind::Room
                | StepsKind::BattleWall
                | StepsKind::Opening
                | StepsKind::Erase
                | StepsKind::Join
                | StepsKind::Cut
                | StepsKind::Split
                | StepsKind::Restyle
                | StepsKind::Table
                | StepsKind::Cave
                | StepsKind::Tunnel
                | StepsKind::Measure
        )
    }

    /// Whether its points become a Battle map's walls, or the edge of an area there, which stand on the plan's own fine points at least.
    pub fn on_fine_points(self) -> bool {
        matches!(self, StepsKind::Area | StepsKind::Room | StepsKind::BattleWall | StepsKind::Opening | StepsKind::Cut | StepsKind::Split)
    }

    /// Minimum points required to commit a shape.
    pub fn min_points(self) -> usize {
        match self {
            StepsKind::LandPolygon
            | StepsKind::Outline
            | StepsKind::Realm
            | StepsKind::Fill
            | StepsKind::Area
            | StepsKind::Room
            | StepsKind::Cut
            | StepsKind::Cave
            | StepsKind::LandArea => 3,
            StepsKind::Road
            | StepsKind::River
            | StepsKind::Wall
            | StepsKind::Pier
            | StepsKind::BattleWall
            | StepsKind::Split
            | StepsKind::Tunnel
            | StepsKind::Measure => 2,
            StepsKind::Houses | StepsKind::Opening | StepsKind::Erase | StepsKind::Join | StepsKind::Restyle | StepsKind::Table => 1,
        }
    }

    /// Whether the tool draws a closed polygon rather than an open polyline.
    pub fn closed(self) -> bool {
        matches!(
            self,
            StepsKind::LandPolygon
                | StepsKind::Outline
                | StepsKind::Realm
                | StepsKind::Fill
                | StepsKind::Area
                | StepsKind::Room
                | StepsKind::Cut
                | StepsKind::Cave
                | StepsKind::LandArea
        )
    }

    /// Whether a primary drag on the canvas draws a freehand path.
    pub fn accepts_lasso(self) -> bool {
        matches!(
            self,
            StepsKind::Outline
                | StepsKind::Fill
                | StepsKind::Road
                | StepsKind::River
                | StepsKind::Realm
                | StepsKind::Area
                | StepsKind::Houses
                | StepsKind::Cave
                | StepsKind::Tunnel
                | StepsKind::Measure
                | StepsKind::LandArea
        )
    }

    /// Label of the context bar's finish button (English translation key).
    pub fn finish_label(self) -> &'static str {
        match self {
            StepsKind::LandPolygon | StepsKind::Fill => "Fill",
            StepsKind::Outline => "Keep",
            StepsKind::Road
            | StepsKind::River
            | StepsKind::Realm
            | StepsKind::Area
            | StepsKind::Houses
            | StepsKind::Wall
            | StepsKind::Pier
            | StepsKind::Room
            | StepsKind::BattleWall
            | StepsKind::Opening
            | StepsKind::Erase
            | StepsKind::Join
            | StepsKind::Cut
            | StepsKind::Split
            | StepsKind::Restyle
            | StepsKind::Table
            | StepsKind::Cave
            | StepsKind::Tunnel
            | StepsKind::Measure
            | StepsKind::LandArea => "Finish",
        }
    }

    /// Whether finishing it draws something; Measure only says how far or how large, and an area for land is Generate's.
    pub fn draws(self) -> bool {
        !matches!(self, StepsKind::Measure | StepsKind::LandArea)
    }

    /// Target core layer this tool draws into on a map of `kind`, `area` the layer an area goes into.
    /// Measure, which draws nothing ([`StepsKind::draws`]), has the area's.
    /// The land and realm tools are only offered on World maps.
    pub fn target_core(self, kind: MapKind, area: CoreKind) -> CoreKind {
        match self {
            StepsKind::Area | StepsKind::Measure => area,
            StepsKind::Houses => CoreKind::CityBuildings,
            StepsKind::Wall => CoreKind::CityWalls,
            StepsKind::Pier => CoreKind::CityWater,
            StepsKind::Room
            | StepsKind::BattleWall
            | StepsKind::Opening
            | StepsKind::Erase
            | StepsKind::Join
            | StepsKind::Cut
            | StepsKind::Split
            | StepsKind::Restyle => CoreKind::BattleWalls,
            StepsKind::Road if kind == MapKind::City => CoreKind::CityStreets,
            StepsKind::River if kind == MapKind::City => CoreKind::CityWater,
            StepsKind::Fill if kind == MapKind::City => CoreKind::CityGround,
            StepsKind::Fill if kind == MapKind::Battle => CoreKind::BattleProps,
            StepsKind::Table => CoreKind::BattleProps,
            StepsKind::Cave | StepsKind::Tunnel => CoreKind::BattleGround,
            StepsKind::LandPolygon | StepsKind::Outline | StepsKind::LandArea => CoreKind::WorldLand,
            StepsKind::Road => CoreKind::WorldPlaces,
            StepsKind::River => CoreKind::WorldWater,
            StepsKind::Realm => CoreKind::WorldRealms,
            StepsKind::Fill => CoreKind::WorldTerrain,
        }
    }

    /// Refusal message when the user tries to finish with fewer than [`StepsKind::min_points`].
    pub fn too_few_message(self) -> &'static str {
        match self {
            StepsKind::LandPolygon => "Place at least 3 points to fill a polygon.",
            StepsKind::Outline => "Draw a shape, or place at least 3 points, to make land of it.",
            StepsKind::Road => "Place at least 2 points to draw a route.",
            StepsKind::River => "Place at least 2 points to draw a river.",
            StepsKind::Realm => "Place at least 3 points to draw a realm.",
            StepsKind::Fill => "Place at least 3 points to fill an area.",
            StepsKind::Area => "Place at least 3 points to draw an area.",
            StepsKind::Houses => "Click a street, or drag along it, to line it with houses.",
            StepsKind::Wall => "Place at least 2 points to draw a wall, or 3 for one round the town.",
            StepsKind::Pier => "Place a point on the shore and one out in the water to build a pier.",
            StepsKind::Room => "Place at least 3 corners to draw a room.",
            StepsKind::BattleWall => "Place at least 2 points to draw a wall.",
            StepsKind::Opening => "Click a wall, or press Space at the cursor on one, to put a door or window in it. It faces the side you click.",
            StepsKind::Erase => "Click a room, a freestanding wall or an opening, or press Space at the cursor on one, to delete it.",
            StepsKind::Join => "Click two rooms that share a wall, or Tab to each and press Enter, to join them.",
            StepsKind::Cut => "Place at least 3 corners of the shape to cut out of a room.",
            StepsKind::Split => "Place at least 2 points of a line across a room to split it.",
            StepsKind::Table => "Click where the table stands, or press Space at the cursor.",
            StepsKind::Cave => "Place at least 3 points round the cave.",
            StepsKind::Tunnel => "Place at least 2 points along the tunnel.",
            StepsKind::LandArea => "Place at least 3 points round the area.",
            StepsKind::Measure => "Place at least 2 points to measure between, or 3 round an area.",
            StepsKind::Restyle => "Click a wall, or inside a room, or press Space at the cursor on one, to give it what the bar says.",
        }
    }

    /// How to draw, then how to finish and leave the tool: what the context bar and the status line show, where
    /// a longer text is cut short ([`StepsKind::activation_hint`] is the whole of it).
    pub fn short_hint(self) -> &'static str {
        match self {
            StepsKind::LandPolygon => "Click points. Enter fills, Escape cancels.",
            StepsKind::Outline => "Draw a shape. Then Enter keeps it, Escape discards it.",
            StepsKind::Fill => "Lasso, or click points. Enter fills, Escape cancels.",
            StepsKind::Road | StepsKind::River | StepsKind::Realm | StepsKind::Area | StepsKind::Cave | StepsKind::Tunnel => {
                "Drag, or click points. Enter finishes, Escape cancels."
            }
            StepsKind::Wall | StepsKind::Pier | StepsKind::Room | StepsKind::BattleWall | StepsKind::Cut | StepsKind::Split => {
                "Click points. Enter finishes, Escape cancels."
            }
            StepsKind::Houses => "Click a street, or drag along part of it. Escape ends.",
            StepsKind::Opening => "Click a wall, on the side it should face. Escape ends.",
            StepsKind::Erase => "Click what to delete. Escape ends.",
            StepsKind::Join => "Click two rooms that share a wall. Escape ends.",
            StepsKind::Table => "Click where the table stands. Escape ends.",
            StepsKind::Restyle => "Click a wall, or inside a room. Escape ends.",
            StepsKind::Measure => "Click points, or drag. Enter says it all, Escape ends.",
            StepsKind::LandArea => "Drag, or click points. Enter finishes, Escape goes back.",
        }
    }

    /// Hint announced on activation.
    pub fn activation_hint(self) -> &'static str {
        match self {
            StepsKind::LandPolygon => {
                "Land by points: click on the map, or press Space at the cursor, to place points; double-click or Enter fills, Escape cancels."
            }
            StepsKind::Outline => {
                "Outline to land: drag a shape, or click or Space to place points; the map shows the land it makes. Enter keeps it, Escape discards it; shore and wander are on the context bar (F6), the seed in Properties."
            }
            StepsKind::Road => {
                "Road: drag to draw and release to finish; or click or Space to place points, then Enter or double-click to finish. A drag adds to placed points; Escape cancels."
            }
            StepsKind::River => {
                "River by points: drag to draw and release to finish; or click or Space to place points, then Enter or double-click to finish. A drag adds to placed points; Escape cancels."
            }
            StepsKind::Realm => {
                "Realm: drag to draw and release to finish; or click or Space to place points, then Enter or double-click to finish. A drag adds to placed points; Escape cancels."
            }
            StepsKind::Fill => {
                "Fill with symbols: choose symbols in the Symbols sheet, then drag a lasso on the map or place points with click or Space and press Enter; Escape ends."
            }
            StepsKind::Area => {
                "Area: choose a square, garden, field, water or quay on the context bar (F6); drag round it and release to finish; or click or Space to place points, then Enter or double-click to finish. Escape cancels."
            }
            StepsKind::Houses => {
                "Houses: click a street, or Space at the cursor, to line it with houses; drag along it for a part of it; sides, sizes, spacing and front yards are on the context bar (F6). Escape ends."
            }
            StepsKind::Wall => {
                "Wall: click or Space to place its corners, then Enter or double-click to finish; Round the town is on the context bar (F6). Towers and gates come with it, a gate wherever a street crosses. Escape cancels."
            }
            StepsKind::Pier => {
                "Pier: click or Space on the shore, then out in the water (more points bend it); Enter or double-click builds it. Its width and a head across its end are on the context bar (F6). Escape cancels."
            }
            StepsKind::Room => {
                "Room: click or Space to place its corners, on half cells unless the context bar (F6) says cells, quarters or eighths; arrows move the cursor a step at a time. Enter or double-click draws it with its floor and walls. Escape cancels."
            }
            StepsKind::BattleWall => {
                "Wall: click or Space to place its points, on half cells unless the context bar (F6) says cells, quarters or eighths; Enter or double-click builds it. It divides no room. Escape cancels."
            }
            StepsKind::Opening => {
                "Door or window: click a wall, or Space at the cursor on one, to put it there, facing the side you click; choose a door, window, arch or another on the context bar (F6). Alt and an arrow along the wall slides the last one placed, across it turns it. Escape ends."
            }
            StepsKind::Erase => {
                "Delete: click a room, a freestanding wall or an opening, or Space at the cursor on one, to delete it; one undo brings it back. Escape ends."
            }
            StepsKind::Join => {
                "Join: click a room, or Tab to it and press Enter, then do the same on a room that shares a wall with it; the wall between them goes, with any door in it. One undo brings it back. Escape ends."
            }
            StepsKind::Cut => {
                "Cut: click or Space to place the corners of the shape to take out of a room, on half cells unless the context bar (F6) says cells, quarters or eighths; Enter or double-click cuts it, with new walls along the cut. Escape cancels."
            }
            StepsKind::Split => {
                "Split: click or Space to place the points of a line across a room, from wall to wall; Enter or double-click splits the room in two along it. Escape cancels."
            }
            StepsKind::Cave => {
                "Cave: drag round it and release to dig it; or click or Space to place points, then Enter or double-click to finish. Its edge turns to rough rock, and it joins the caves it meets. A tunnel, how rough, and filling rock in again are on the context bar (F6). Escape cancels."
            }
            StepsKind::Tunnel => {
                "Tunnel: drag along it and release to dig it; or click or Space to place points, then Enter or double-click to finish. Its width is on the context bar (F6). Escape cancels."
            }
            StepsKind::LandArea => {
                "Area for land: drag round it and release; or click or Space to place points, then Enter or double-click to finish. Generate then makes land only inside it. Escape goes back to Generate."
            }
            StepsKind::Measure => {
                "Measure: click or Space to place points, or drag along a way; the length is said and shown as you go, and Enter says all of it. Round an area is on the context bar (F6). It changes nothing on the map. Escape ends."
            }
            StepsKind::Table => {
                "Table with chairs: click, or Space at the cursor, to put a long table there with its chairs; how many chairs and which way it stands are on the context bar (F6). Each piece can be moved or deleted on its own afterwards. Escape ends."
            }
            StepsKind::Restyle => {
                "Restyle: choose stone or timber and a floor on the context bar (F6); click a wall, or Space at the cursor on one, to make that wall of it; inside a room to give the room that floor. One undo brings it back. Escape ends."
            }
        }
    }

    /// Spoken activation hint for [`StepsKind::Fill`] when the Symbols sheet is not opened (e.g.
    /// because History stays open beside the canvas).
    pub(crate) fn fill_activation_hint_without_sheet() -> &'static str {
        "Fill with symbols: choose symbols with Symbols… on the context bar (F6), then drag a lasso on the map or place points with click or Space and press Enter; Escape ends."
    }
}

/// Route class picked on the Road tool's context bar (`route.draw`'s `class`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RoadClass {
    #[default]
    Road,
    Trail,
    SeaRoute,
    MainStreet,
    Street,
    Alley,
}

impl RoadClass {
    /// The classes the Road (on a City map, Street) tool offers.
    pub fn offered(kind: MapKind) -> &'static [RoadClass] {
        match kind {
            MapKind::City => &[RoadClass::MainStreet, RoadClass::Street, RoadClass::Alley, RoadClass::Trail],
            MapKind::World | MapKind::Battle => &[RoadClass::Road, RoadClass::Trail, RoadClass::SeaRoute],
        }
    }

    /// The class the tool starts with.
    pub fn usual(kind: MapKind) -> RoadClass {
        if kind == MapKind::City { RoadClass::Street } else { RoadClass::Road }
    }

    /// Converts a stored document [`fantasymapcraft_doc::RouteClass`] into a [`RoadClass`].
    pub fn from_stored(class: fantasymapcraft_doc::RouteClass) -> RoadClass {
        match class {
            fantasymapcraft_doc::RouteClass::Road => RoadClass::Road,
            fantasymapcraft_doc::RouteClass::Trail => RoadClass::Trail,
            fantasymapcraft_doc::RouteClass::SeaRoute => RoadClass::SeaRoute,
            fantasymapcraft_doc::RouteClass::MainStreet => RoadClass::MainStreet,
            fantasymapcraft_doc::RouteClass::Street => RoadClass::Street,
            fantasymapcraft_doc::RouteClass::Alley => RoadClass::Alley,
        }
    }

    /// The class as the document stores it.
    pub fn stored(self) -> fantasymapcraft_doc::RouteClass {
        match self {
            RoadClass::Road => fantasymapcraft_doc::RouteClass::Road,
            RoadClass::Trail => fantasymapcraft_doc::RouteClass::Trail,
            RoadClass::SeaRoute => fantasymapcraft_doc::RouteClass::SeaRoute,
            RoadClass::MainStreet => fantasymapcraft_doc::RouteClass::MainStreet,
            RoadClass::Street => fantasymapcraft_doc::RouteClass::Street,
            RoadClass::Alley => fantasymapcraft_doc::RouteClass::Alley,
        }
    }

    /// Parameter value sent to `route.draw` and `route.edit`.
    pub fn as_param(self) -> &'static str {
        match self {
            RoadClass::Road => "road",
            RoadClass::Trail => "trail",
            RoadClass::SeaRoute => "sea_route",
            RoadClass::MainStreet => "main_street",
            RoadClass::Street => "street",
            RoadClass::Alley => "alley",
        }
    }

    /// Visible English label (translation key).
    pub fn label(self) -> &'static str {
        match self {
            RoadClass::Road => "Road",
            RoadClass::Trail => "Trail",
            RoadClass::SeaRoute => "Sea route",
            RoadClass::MainStreet => "Main street",
            RoadClass::Street => "Street",
            RoadClass::Alley => "Alley",
        }
    }
}

/// State of the interactive steps tool: which kind is active, placed points, and tool settings
/// kept across uses.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Steps {
    /// Active steps tool, if any.
    pub active: Option<StepsKind>,
    /// Points placed so far, in map units.
    pub points: Vec<[f64; 2]>,
    /// Route class chosen on the Road context bar (kept between uses); read through
    /// [`Steps::class_on`].
    pub road_class: RoadClass,
    /// How wide the Road and River tools draw (kept between uses).
    pub widths: crate::panels::line_width::LineWidths,
    /// Chosen realm colour index `0..8` (`realm_1` to `realm_8`; kept between uses).
    pub realm_colour: usize,
    /// The mix chosen for `StepsKind::Fill` and the Scatter brush, in the order added (kept between uses): a symbol stands in it
    /// once for each colour it is to have.
    pub mix: Vec<crate::panels::mix::Row>,
    /// How densely Fill with symbols fills, none for all of it (kept between uses).
    pub fill_density: Option<f64>,
    /// Sequence counter mixed into fill seeds so repeated fills use distinct seeds.
    pub fill_seq: u64,
    /// What the Area tool draws (kept between uses); read through [`Steps::area_on`].
    pub area: Option<SurfaceKind>,
    /// The layer whose tab the Area tool was last taken on.
    area_tab: Option<CoreKind>,
    /// Whether an area's edge is a curve through its points (kept between uses).
    pub area_smooth: bool,
    /// What the Houses tool builds (kept between uses).
    pub houses: crate::app::houses::HouseTool,
    /// The landmarks the Houses bar suggested, waiting to be placed or discarded.
    pub landmarks: Option<crate::app::houses::Landmarks>,
    /// Suggest landmarks takes the keyboard when next drawn: the offer was placed or discarded.
    pub landmarks_back: bool,
    /// Whether the Wall tool draws an open wall rather than one round the town (kept between uses).
    pub wall_open: bool,
    /// The Pier tool's width and head (kept between uses).
    pub pier: PierSettings,
    /// The Battle tools' choices (kept between uses).
    pub battle: BattleTools,
    /// Whether Measure goes round an area rather than along a way (kept between uses).
    pub measure_area: bool,
    /// Whether Measure said what its points measure: the next point starts anew.
    pub measured: bool,
    pub(crate) leave_note: Option<(String, bool)>,
}

/// What the Area tool draws on a map of `kind`, on the tab of `core`, in the order it offers them.
pub fn areas(kind: MapKind, core: Option<CoreKind>) -> &'static [SurfaceKind] {
    use SurfaceKind as S;
    match kind {
        MapKind::Battle if core == Some(CoreKind::BattleWater) => &[S::Water, S::DeepWater],
        // What the Ground brush has too, which lies under rooms alone.
        MapKind::Battle if core == Some(CoreKind::BattleGround) => &[S::Flagstone, S::Planks, S::Dirt, S::Grass, S::Water, S::Pit, S::Bog, S::Stone],
        MapKind::Battle => &[S::Flagstone, S::Planks, S::Dirt, S::Grass, S::Water, S::Pit],
        MapKind::City | MapKind::World => &[S::Square, S::Garden, S::Field, S::Water, S::Quay],
    }
}

impl Steps {
    /// The route class the tool draws on a map of `kind`: the chosen one, or the kind's usual one
    /// when the choice was made on another kind of map and is not offered here.
    pub fn class_on(&self, kind: MapKind) -> RoadClass {
        if RoadClass::offered(kind).contains(&self.road_class) { self.road_class } else { RoadClass::usual(kind) }
    }

    /// What an area of `kind` is called where it is chosen: a pool by its depth, as the Water brush has it.
    pub(crate) fn area_name(&self, kind: SurfaceKind) -> &'static str {
        if self.area_tab == Some(CoreKind::BattleWater) {
            return tr(super::biome::Paint::Ground(kind).name());
        }
        tr(fantasymapcraft_tools::surface::kind_name(kind))
    }

    /// What the Area tool draws on a map of `kind`: the chosen one, or the kind's usual one when the choice was made on
    /// another kind of map and is not offered here.
    pub fn area_on(&self, kind: MapKind) -> SurfaceKind {
        let usual = match self.area_tab {
            Some(CoreKind::BattleWater) => SurfaceKind::Water,
            _ if kind == MapKind::Battle => SurfaceKind::Grass,
            _ => SurfaceKind::Square,
        };
        let offered = areas(kind, self.area_tab);
        self.area.filter(|a| a.is_of(kind) && (kind != MapKind::Battle || offered.contains(a))).unwrap_or(usual)
    }

    /// Takes up what layer `core` has for the Area tool, unless what was chosen last goes there or
    /// was chosen there. A Battle map's kinds go into Ground and Floors alike: Floors starts with water when none of
    /// them was chosen yet.
    pub fn area_for(&mut self, core: Option<CoreKind>) {
        if std::mem::replace(&mut self.area_tab, core) == core {
            return;
        }
        if core.is_some_and(|c| c.map_kind() == MapKind::Battle) {
            // A pool's edge is no wall's.
            self.area_smooth |= core == Some(CoreKind::BattleWater);
            if core == Some(CoreKind::BattleFloors) && !self.area.is_some_and(|a| a.is_of(MapKind::Battle)) {
                self.area = Some(SurfaceKind::Water);
            }
            return;
        }
        let home = |kind: &SurfaceKind| Some(fantasymapcraft_doc::surface::home(*kind, MapKind::City)) == core;
        if !self.area.as_ref().is_some_and(home) {
            self.area = areas(MapKind::City, core).iter().copied().find(home).or(self.area);
        }
    }

    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    /// Whether the Fill with symbols tool is active.
    pub fn is_fill(&self) -> bool {
        self.active == Some(StepsKind::Fill)
    }

    /// The least points the active tool finishes with: a wall round the town needs three.
    pub fn least_points(&self) -> usize {
        match self.active {
            Some(StepsKind::Wall) if !self.wall_open => 3,
            Some(StepsKind::Measure) if self.measure_area => 3,
            Some(kind) => kind.min_points(),
            None => 0,
        }
    }

    /// Whether the active tool's points make a closed shape: a polygon's, or a wall's round the town.
    pub fn closing(&self) -> bool {
        self.active.is_some_and(|k| k.closed() || (k == StepsKind::Wall && !self.wall_open) || (k == StepsKind::Measure && self.measure_area))
    }

    /// Starts `kind` with no points placed yet (preserving settings).
    pub fn activate(&mut self, kind: StepsKind) {
        self.active = Some(kind);
        self.points.clear();
        self.measured = false;
        self.battle.joining = None;
    }

    /// Ends the active steps tool and clears placed points (preserving settings).
    pub fn deactivate(&mut self) {
        self.active = None;
        self.points.clear();
        self.measured = false;
        self.battle.joining = None;
    }

    /// The slots chosen for the mix, each once, in the order added.
    pub fn fill_slots(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for slot in self.mix.iter().filter_map(|r| r.slot()) {
            if !out.iter().any(|s| s == slot) {
                out.push(slot.to_owned());
            }
        }
        out
    }

    /// Whether `slot` is currently included in the fill mix.
    pub fn has_fill_slot(&self, slot: &str) -> bool {
        self.mix.iter().any(|r| r.slot() == Some(slot))
    }

    /// Toggles `slot` in the fill mix, removed in every colour it has there: returns `Some(true)` if added, `Some(false)` if
    /// removed, or `None` if adding would exceed `scatter.fill`'s 64-symbol limit.
    pub(crate) fn toggle_fill_slot(&mut self, slot: &str, on: (Option<&fantasymapcraft_doc::Map>, fantasymapcraft_engine::Loaded<'_>)) -> Option<bool> {
        if self.has_fill_slot(slot) {
            self.mix.retain(|r| r.slot() != Some(slot));
            return Some(false);
        }
        if (self.mix.len() as u64) >= fantasymapcraft_doc::object::MAX_MIX {
            return None;
        }
        self.mix.push(crate::panels::mix::Row::of_slot(slot, on)?);
        Some(true)
    }

    /// The chosen mix as `scatter.fill` takes it.
    pub(crate) fn fill_mix(&self) -> Vec<serde_json::Value> {
        self.mix.iter().map(crate::panels::mix::Row::item).collect()
    }

    /// Clears the chosen fill slots.
    pub fn clear_fill_slots(&mut self) {
        self.mix.clear();
    }

    /// The chosen realm colour role (`realm_1` to `realm_8`).
    pub fn realm_role(&self) -> Role {
        REALM_ROLES.get(self.realm_colour).copied().unwrap_or(Role::Realm1)
    }
}

/// What the canvas draws for the active steps tool this frame.
pub struct StepsView<'a> {
    pub points: &'a [[f64; 2]],
    pub closed: bool,
    pub accepts_lasso: bool,
    pub extends_lasso: bool,
    /// Whether a drag from a point moves it ([`super::Events::move_point`]).
    pub movable: bool,
    /// The sides of the shape still to be seen once the map shows what is made of it: thin dashes, in place of the lines
    /// between its points.
    pub sides: Option<Vec<[[f64; 2]; 2]>>,
    /// The edges of the street the Houses tool would work on; `None` for a tool that places points.
    pub edges: Option<&'a [Vec<[f64; 2]>]>,
    /// The rooms Join chooses among, each a node Tab reaches; empty for every other tool.
    pub rooms: &'a [RoomMark],
    /// Set when the tool draws a rectangle by a drag from corner to corner, or by its two corners: where they go.
    pub rect: Option<Snapper>,
    /// Set for Door or window: how many cells wide the one in hand is, and where its points go.
    pub opening: Option<(f64, Snapper)>,
}

/// Where Door or window puts what is in hand for a point on the canvas, and the way it faces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpeningAim {
    pub wall: u64,
    /// How far along its wall from the wall's start it begins, and its width, in map units.
    pub at: f64,
    pub width: f64,
    /// Its middle on the wall's line, the unit along the wall and the unit across it to the side it faces.
    pub middle: [f64; 2],
    pub along: [f64; 2],
    pub faces: [f64; 2],
}

impl OpeningAim {
    /// For `p` (map units): on the wall nearest it, centred there on the lattice, facing the side `p` is on. On the wall itself, one with a
    /// room on one side only faces the room, so a click on an outer wall does not turn a door out by a hair.
    pub fn at(seen: &fantasymapcraft_tools::rooms::Seen, p: [f64; 2], cells: f64, snapper: Snapper) -> Option<OpeningAim> {
        use fantasymapcraft_doc::WallSide;
        let cell = snapper.side as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64;
        let (wall, t) = seen.wall_near(snapper.at(p), cell / 2.0)?;
        let (len, step) = (wall.length().max(f64::MIN_POSITIVE), snapper.step());
        let width = (cells * cell).min(len);
        let at = (((t - width / 2.0) / step).round() * step).clamp(0.0, (len - width).max(0.0));
        let (off, half) = (wall.off(p), cell * fantasymapcraft_battle::stored::WALL_SUBS as f64 / fantasymapcraft_battle::SUB as f64 / 2.0);
        let left = match (wall.left.is_some(), wall.right.is_some()) {
            (left, right) if left != right && off.abs() <= half => left,
            _ => off >= 0.0,
        };
        let along = [0, 1].map(|k| (wall.b[k] - wall.a[k]) / len);
        let middle = [0, 1].map(|k| wall.a[k] + along[k] * (at + width / 2.0));
        Some(OpeningAim { wall: wall.id, at, width, middle, along, faces: wall.across(if left { WallSide::Left } else { WallSide::Right }) })
    }

    /// A point on the side it faces.
    pub fn toward(&self) -> [f64; 2] {
        [0, 1].map(|k| self.middle[k] + self.faces[k] * self.width / 2.0)
    }
}

/// Where a point of a Battle map's plan goes, and how large a rectangle between two of them is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snapper {
    /// The step points go by; `None` with the snapping off, when they go to the plan's own fine points.
    pub lattice: Option<Lattice>,
    /// A cell's side, in quanta.
    pub side: i64,
}

impl Snapper {
    /// The point nearest `p` (map units).
    pub fn at(&self, p: [f64; 2]) -> [f64; 2] {
        use fantasymapcraft_base::{Mu, Quanta};
        if let Some(lattice) = self.lattice {
            return lattice.point(self.side, p);
        }
        let step = (self.side / fantasymapcraft_battle::SUB).max(1);
        p.map(|v| Mu(v).to_quanta().map_or(v, |q| Quanta((q.0 + step / 2).div_euclid(step) * step).to_mu().0))
    }

    /// How far apart its points are, in map units.
    pub fn step(&self) -> f64 {
        let cell = self.side as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64;
        cell / self.lattice.map_or(fantasymapcraft_battle::SUB as f64, Lattice::per_cell)
    }

    /// The corners of the rectangle from `a` across to `b`, each on its point; a `square` is as wide and as high as the longer way.
    pub fn corners(&self, a: [f64; 2], b: [f64; 2], square: bool) -> [[f64; 2]; 2] {
        let (a, mut b) = (self.at(a), self.at(b));
        if square {
            let by = [b[0] - a[0], b[1] - a[1]];
            let side = by[0].abs().max(by[1].abs());
            b = [a[0] + side.copysign(by[0]), a[1] + side.copysign(by[1])];
        }
        [a, b]
    }

    /// How many cells the rectangle from `a` to `b` is across and down.
    pub fn cells(&self, [a, b]: [[f64; 2]; 2]) -> [f64; 2] {
        let cell = self.side as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64;
        [(b[0] - a[0]).abs() / cell, (b[1] - a[1]).abs() / cell]
    }
}

/// How many cells `n` is, as said: to a hundredth, with no zeros at its end.
pub(crate) fn in_cells(n: f64) -> String {
    let said = format!("{n:.2}");
    said.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The size of a rectangle of `cells` across and down, as it is said and shown.
pub(crate) fn size_words([across, down]: [f64; 2]) -> String {
    trf("{w} by {h} cells", &[("w", &in_cells(across)), ("h", &in_cells(down))])
}

/// A Battle map's room as Join shows it: its id, a point inside it, and whether Join has chosen it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoomMark {
    pub id: u64,
    pub at: [f64; 2],
    pub chosen: bool,
}

/// The id of the room node for room `id` on the canvas `canvas`.
pub(crate) fn room_id(canvas: egui::Id, id: u64) -> egui::Id {
    canvas.with(("battle room", id))
}

/// Resolves the eight realm palette swatches (`realm_1` to `realm_8`) from the active look's
/// palette in `packs` with the map's own `changes` over it, falling back to `derive`'s stand-in colours when a look has no palette.
pub fn realm_palette_swatches(look: Option<&Look>, changes: &LookOverrides, packs: &[std::sync::Arc<Pack>]) -> [(Role, Color32); 8] {
    let palette = look.and_then(|look| fantasymapcraft_derive::look_palette(packs, look, changes));
    let to_c32 = |c: Colour| Color32::from_rgba_unmultiplied(c.0[0], c.0[1], c.0[2], c.0[3]);
    std::array::from_fn(|i| {
        let role = REALM_ROLES[i];
        let colour = palette
            .as_deref()
            .and_then(|pal| match pal.roles.get(&role) {
                Some(Paint::Colour(c)) => Some(to_c32(*c)),
                Some(Paint::Pattern(_)) => pal.print.get(&role).map(|pr| Color32::from_gray(pr.grey)),
                None => None,
            })
            .unwrap_or_else(|| to_c32(FALLBACK_REALMS[i]));
        (role, colour)
    })
}

/// Converts [`SNAP_PT`] screen points to map units at `points_per_unit`, clamped to
/// `fantasymapcraft_tools::junction::MAX_SNAP_MU`.
pub fn snap_reach_mu(points_per_unit: f64) -> f64 {
    if !points_per_unit.is_finite() || points_per_unit <= 0.0 {
        return 0.0;
    }
    (SNAP_PT / points_per_unit).clamp(0.0, fantasymapcraft_tools::junction::MAX_SNAP_MU)
}

/// The id of the active steps tool's point `i` on `canvas`.
pub(super) fn step_id(canvas: egui::Id, i: usize) -> egui::Id {
    canvas.with(("step point", i))
}

impl super::Canvas {
    /// The active steps tool's points as controls of their own, after the canvas in Tab's order: arrows move the one
    /// with the keyboard (Shift: farther), Backspace takes it out, Enter finishes the shape, Escape goes back to the
    /// canvas. The pointer drags them on the canvas itself.
    /// Join's rooms as nodes Tab reaches, after the canvas: each named for its room, chosen or not; Enter or Space on
    /// one chooses it ([`super::Events::pick_room`]), Escape gives the keyboard back to the canvas.
    pub(super) fn room_nodes(&mut self, ui: &mut Ui, canvas: &egui::Response, rooms: &[RoomMark], events: &mut super::Events) {
        let n = rooms.len();
        for (i, room) in rooms.iter().enumerate() {
            let hit = egui::Rect::from_center_size(self.to_screen(self.rect, room.at), egui::Vec2::splat(2.0 * super::STEP_REACH_PT));
            let r = ui.interact(hit, room_id(canvas.id, room.id), egui::Sense::focusable_noninteractive());
            let name = trf("Room {id}", &[("id", &room.id.to_string())]);
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, room.chosen, &name));
            ui.ctx().accesskit_node_builder(r.id, |b| {
                b.set_position_in_set(i + 1);
                b.set_size_of_set(n);
                b.set_description(tr("Enter or Space chooses it to join; Tab goes to the next room, Escape goes back to the map."));
            });
            if !r.has_focus() {
                continue;
            }
            (events.focused, self.focused) = (true, true);
            ui.memory_mut(|m| m.set_focus_lock_filter(r.id, egui::EventFilter { horizontal_arrows: false, vertical_arrows: false, escape: true, tab: false }));
            if !self.rect.shrink(24.0).contains(self.to_screen(self.rect, room.at)) {
                self.center = room.at;
                self.snap();
            }
            self.cursor = room.at;
            let (pick, back) = ui.input(|i| (i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Space), i.key_pressed(egui::Key::Escape)));
            if pick {
                events.pick_room = Some(room.id);
            }
            if back {
                canvas.request_focus();
            }
        }
    }

    pub(super) fn step_nodes(&mut self, ui: &mut Ui, canvas: &egui::Response, points: &[[f64; 2]], extent: [f64; 4], events: &mut super::Events) {
        let n = points.len();
        let mut focused = None;
        for (i, p) in points.iter().enumerate() {
            let hit = egui::Rect::from_center_size(self.to_screen(self.rect, *p), egui::Vec2::splat(2.0 * super::STEP_REACH_PT));
            let r = ui.interact(hit, step_id(canvas.id, i), egui::Sense::focusable_noninteractive());
            let name = trf("Point {i} of {n}", &[("i", &(i + 1).to_string()), ("n", &n.to_string())]);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
            let at = trf("{x}, {y}", &[("x", &format!("{:.0}", p[0])), ("y", &format!("{:.0}", p[1]))]);
            ui.ctx().accesskit_node_builder(r.id, |b| {
                b.set_value(at);
                b.set_position_in_set(i + 1);
                b.set_size_of_set(n);
                b.set_description(tr("Arrows move it, Tab goes to the next, Backspace removes it, Enter keeps the shape, Escape goes back to the map."));
            });
            if r.has_focus() {
                focused = Some((i, *p));
            }
        }
        let Some((i, p)) = focused else { return };
        (events.focused, self.focused) = (true, true);
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(step_id(canvas.id, i), egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: true, tab: false })
        });
        if !self.rect.shrink(24.0).contains(self.to_screen(self.rect, p)) {
            self.center = p;
            self.snap();
        }
        self.cursor = p;
        // On a lattice (a Battle plan's) a handle moves a lattice step, as the cursor does, so the app's snap to it
        // never rounds the move back at any zoom.
        let step = self.lattice.unwrap_or(16.0 / self.shown_scale);
        let (mut to, mut back, mut remove, mut finish) = (p, false, false, false);
        ui.input(|input| {
            let step = match (input.modifiers.shift, self.lattice) {
                (false, _) => step,
                (true, None) => 8.0 * step,
                (true, Some(_)) => 4.0 * step,
            };
            let pressed = |key| f64::from(u8::from(input.key_pressed(key)));
            if !input.modifiers.alt {
                to[0] += step * (pressed(egui::Key::ArrowRight) - pressed(egui::Key::ArrowLeft));
                to[1] += step * (pressed(egui::Key::ArrowDown) - pressed(egui::Key::ArrowUp));
            }
            back = input.key_pressed(egui::Key::Escape);
            remove = input.key_pressed(egui::Key::Backspace);
            finish = input.key_pressed(egui::Key::Enter);
        });
        if to != p {
            events.move_point = Some((i, [to[0].clamp(extent[0], extent[2]), to[1].clamp(extent[1], extent[3])]));
        }
        if remove {
            events.remove_at = Some(i);
        }
        events.finish |= finish;
        // The last point's control goes with it.
        if remove && n > 1 {
            ui.memory_mut(|m| m.request_focus(step_id(canvas.id, i.min(n - 2))));
        } else if back || finish || remove {
            canvas.request_focus();
        }
    }
}

/// Draws the Route class radio group (`Road`, `Trail`, `Sea route`) on the context bar, each with a piece of its line.
/// Returns `(announcement, any_focused)`.
pub(crate) fn road_class_picker(
    ui: &mut Ui,
    t: &Tokens,
    kind: MapKind,
    current: &mut RoadClass,
    focus: bool,
    picture: &mut dyn FnMut(&Ui, RoadClass) -> Shown,
) -> (Option<String>, bool) {
    // A route of a class this kind does not offer (made by a command) still shows its own.
    let other = (!RoadClass::offered(kind).contains(current)).then_some(*current);
    let all: Vec<(RoadClass, &str)> = RoadClass::offered(kind).iter().copied().chain(other).map(|c| (c, tr(c.label()))).collect();
    let mut about = |ui: &Ui, class| About { picture: Some(picture(ui, class)), told: None, missing: false, beside: true };
    let (chosen, focused) = told_choices(ui, t, (tr("Kind"), tr("kind")), &all, *current, focus, Some(&mut about));
    let said = chosen.map(|class| {
        *current = class;
        trf("Kind: {class}.", &[("class", tr(class.label()))])
    });
    (said, focused)
}

/// Draws the Area tool's two choices on the context bar: what it draws and how its edge runs.
/// Returns `(announcement, any_focused)`.
/// A `rect`angle's edge is straight, so that is not asked.
pub fn area_picker(ui: &mut Ui, t: &Tokens, map: MapKind, steps: &mut Steps, (focus, rect): (bool, bool)) -> (Option<String>, bool) {
    let kinds: Vec<(SurfaceKind, &str)> = areas(map, steps.area_tab).iter().map(|&k| (k, steps.area_name(k))).collect();
    let pool = steps.area_tab == Some(CoreKind::BattleWater);
    let words = if pool { (tr("Depth"), tr("water")) } else { (tr("Kind of area"), tr("kind of area")) };
    let (kind, kind_focused) = choices(ui, t, words.0, words.1, &kinds, steps.area_on(map), focus);
    let mut said = kind.map(|kind| {
        steps.area = Some(kind);
        let name = steps.area_name(kind);
        if pool { trf("Depth: {depth}.", &[("depth", name)]) } else { trf("Kind of area: {kind}.", &[("kind", name)]) }
    });
    ui.separator();
    if rect {
        return (said, kind_focused);
    }
    let edges = [(false, tr("Straight")), (true, tr("Smooth"))];
    let (edge, edge_focused) = choices(ui, t, tr("Edge"), tr("edge"), &edges, steps.area_smooth, false);
    if let Some(smooth) = edge {
        steps.area_smooth = smooth;
        said = Some(trf("Edge: {edge}.", &[("edge", tr(if smooth { "Smooth" } else { "Straight" }))]));
    }
    (said, kind_focused || edge_focused)
}

/// A row of choices on the context bar, a radio group named `group`; each is named by its label and `what`. Arrows
/// move the choice. Returns another choice made, and whether one has the keyboard.
pub(crate) fn choices<T: Copy + PartialEq>(ui: &mut Ui, t: &Tokens, group: &str, what: &str, all: &[(T, &str)], current: T, focus: bool) -> (Option<T>, bool) {
    told_choices(ui, t, (group, what), all, current, focus, None)
}

/// [`choices`], each with what `about` says of it: a picture before its name, and whether it can be chosen.
pub(crate) fn told_choices<T: Copy + PartialEq>(
    ui: &mut Ui,
    t: &Tokens,
    (group, what): (&str, &str),
    all: &[(T, &str)],
    current: T,
    focus: bool,
    mut about: Option<AboutOf<'_, T>>,
) -> (Option<T>, bool) {
    let about: Vec<Option<About>> = all.iter().map(|(choice, _)| about.as_mut().map(|of| of(ui, *choice))).collect();
    let open = |i: usize| all.get(i).is_some_and(|(choice, _)| *choice == current) || !matches!(about.get(i), Some(Some(About { missing: true, .. })));
    let mut focused = false;
    let step = ui.input(|i| match (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight)) {
        (true, false) => -1isize,
        (false, true) => 1isize,
        _ => 0,
    });
    let mut clicked = None;
    let mut arrow_to = None;
    let mut ids = vec![egui::Id::NULL; all.len()];
    let beside = if about.iter().flatten().any(|a| a.beside) { SIZE.x + ui.spacing().icon_spacing } else { 0.0 };
    let around = 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x + beside;
    let need: f32 = all
        .iter()
        .map(|(_, label)| {
            egui::WidgetText::from(*label).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Button).size().x + around
        })
        .sum();
    crate::panels::wrap_if_needed(ui, need);
    // In the middle of its row, also where it begins one; wider than a row it goes on in the next.
    let begins = ui.cursor().left() <= ui.max_rect().left() + 1.0 && need <= ui.available_width();
    let layout = if begins { egui::Layout::left_to_right(egui::Align::Center) } else { *ui.layout() };
    let line = ui.spacing().interact_size.y;
    let draw = |ui: &mut Ui| {
        ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
            n.set_role(egui::accesskit::Role::RadioGroup);
            n.set_label(group);
        });
        for (i, (choice, label)) in all.iter().enumerate() {
            let on = current == *choice;
            let ink = if on { t.on_accent } else { t.text };
            let words = RichText::new(*label).color(ink);
            let r = match &about[i] {
                Some(about) => about.tell(ui.add_enabled(open(i), about.button(words).selected(on)), label),
                None => ui.add(egui::Button::new(words).selected(on)),
            };
            let named = format!("{label}, {what}");
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, open(i), on, &named));
            ui.ctx().accesskit_node_builder(r.id, |n| {
                n.set_position_in_set(i + 1);
                n.set_size_of_set(all.len());
            });
            ids[i] = r.id;
            if on && focus {
                r.request_focus();
            }
            if r.has_focus() {
                focused = true;
                ui.memory_mut(|m| {
                    m.set_focus_lock_filter(r.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: false, escape: false, tab: false })
                });
                if step != 0 {
                    // Past those that cannot be chosen.
                    let after = (1..all.len()).filter_map(|n| i.checked_add_signed(step * isize::try_from(n).unwrap_or(0)));
                    arrow_to = after.take_while(|&j| j < all.len()).find(|&j| open(j)).or(arrow_to);
                }
            }
            if r.clicked() {
                clicked = Some(i);
            }
        }
    };
    if begins {
        ui.allocate_ui_with_layout(egui::vec2(need, line), layout, draw);
    } else {
        ui.scope(draw);
    }
    if let Some(next) = arrow_to {
        ui.memory_mut(|m| m.request_focus(ids[next]));
    }
    let chosen = arrow_to.or(clicked).and_then(|i| all.get(i)).map(|(c, _)| *c).filter(|c| *c != current);
    (chosen, focused)
}

/// Draws the Realm palette colour radio group (`1` to `8`, from the active look's palette) on the
/// context bar. Each swatch shows both its palette colour and its number so colour is never the
/// only signal (AGENTS.md rule 21). Returns `(announcement, any_focused)`.
pub fn realm_colour_picker(ui: &mut Ui, t: &Tokens, swatches: &[(Role, Color32); 8], current: &mut usize, focus: bool) -> (Option<String>, bool) {
    let mut said = None;
    let mut focused = false;
    let step = ui.input(|i| match (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight)) {
        (true, false) => -1isize,
        (false, true) => 1isize,
        _ => 0,
    });
    let mut clicked = None;
    let mut arrow_to = None;
    let mut ids = [egui::Id::NULL; 8];
    let font = egui::TextStyle::Button.resolve(ui.style());
    let need = swatches.len() as f32 * (34.0 + ui.spacing().item_spacing.x);
    crate::panels::wrap_if_needed(ui, need);
    ui.scope(|ui| {
        ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
            n.set_role(egui::accesskit::Role::RadioGroup);
            n.set_label(tr("Realm colour"));
        });
        for (i, &(role, swatch)) in swatches.iter().enumerate() {
            let on = *current == i;
            let num = (i + 1).to_string();
            let (rect, r) = ui.allocate_exact_size(Vec2::new(34.0, 24.0), Sense::click());
            let bg = if on {
                t.accent
            } else if r.hovered() {
                t.hover
            } else {
                t.raised
            };
            let border = if r.has_focus() || on { Stroke::new(2.0, t.marker) } else { Stroke::new(1.0, t.field_border) };
            let p = ui.painter();
            p.rect(rect, t.r(), bg, border, egui::StrokeKind::Inside);
            let box_rect = Rect::from_min_size(Pos2::new(rect.min.x + 5.0, rect.center().y - 6.0), Vec2::splat(12.0));
            p.rect(box_rect, 2.0, swatch, Stroke::new(1.0, t.field_border), egui::StrokeKind::Inside);
            let ink = if on { t.on_accent } else { t.text };
            p.text(Pos2::new(box_rect.max.x + 4.0, rect.center().y), egui::Align2::LEFT_CENTER, &num, font.clone(), ink);
            let named = trf("{n}, realm colour", &[("n", &num)]);
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, &named));
            ui.ctx().accesskit_node_builder(r.id, |n| {
                n.set_position_in_set(i + 1);
                n.set_size_of_set(swatches.len());
            });
            let r = r.on_hover_text(trf("Realm colour {n} ({role})", &[("n", &num), ("role", role.as_str())]));
            ids[i] = r.id;
            if on && focus {
                r.request_focus();
            }
            if r.has_focus() {
                focused = true;
                ui.memory_mut(|m| {
                    m.set_focus_lock_filter(r.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: false, escape: false, tab: false })
                });
                if step != 0
                    && let Some(next) = i.checked_add_signed(step).filter(|&j| j < swatches.len())
                {
                    arrow_to = Some(next);
                }
            }
            if r.clicked() {
                clicked = Some(i);
            }
        }
    });
    if let Some(next) = arrow_to {
        ui.memory_mut(|m| m.request_focus(ids[next]));
        if next != *current {
            *current = next;
            said = Some(trf("Realm colour {n}.", &[("n", &(next + 1).to_string())]));
        }
    } else if let Some(idx) = clicked
        && idx != *current
    {
        *current = idx;
        said = Some(trf("Realm colour {n}.", &[("n", &(idx + 1).to_string())]));
    }
    (said, focused)
}

/// Whether the points lie on one line, or in one place, and so enclose nothing.
pub(crate) fn in_line(points: &[[f64; 2]]) -> bool {
    let Some(a) = points.first() else { return true };
    let from = |p: &[f64; 2]| [p[0] - a[0], p[1] - a[1]];
    let squared = |p: [f64; 2]| p[0] * p[0] + p[1] * p[1];
    let far = points.iter().map(from).fold([0.0, 0.0], |far, p| if squared(p) > squared(far) { p } else { far });
    // Nearer the line than a step of the grid points are stored on: a thin shape is a shape.
    let near = squared(far) / (1024.0 * 1024.0);
    points.iter().map(from).map(|p| far[0] * p[1] - far[1] * p[0]).all(|cross| cross * cross < near || cross == 0.0)
}

/// Trim a closing crossing only when both the discarded prefix and tail fit
/// within the click reach. Other self intersections still reach the command.
pub(crate) fn trim_closing_overshoot(points: &mut Vec<[f64; 2]>, reach: f64) {
    if points.len() < 4 {
        return;
    }
    let distance = |p: [f64; 2], q: [f64; 2]| {
        let dx = p[0] - q[0];
        let dy = p[1] - q[1];
        (dx * dx + dy * dy).sqrt()
    };
    let cross = |u: [f64; 2], v: [f64; 2]| u[0] * v[1] - u[1] * v[0];
    let mut tail = 0.0;
    for i in (2..points.len() - 1).rev() {
        if tail > reach {
            break;
        }
        let c = points[i];
        let d = points[i + 1];
        let cd = [d[0] - c[0], d[1] - c[1]];
        let mut prefix = 0.0;
        for j in 0..i - 1 {
            if prefix > reach {
                break;
            }
            let a = points[j];
            let b = points[j + 1];
            let ab = [b[0] - a[0], b[1] - a[1]];
            let den = cross(ab, cd);
            if den.abs() > f64::EPSILON {
                let ac = [c[0] - a[0], c[1] - a[1]];
                let t = cross(ac, cd) / den;
                let u = cross(ac, ab) / den;
                if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
                    let hit = [a[0] + t * ab[0], a[1] + t * ab[1]];
                    if prefix + distance(a, hit) <= reach && tail + distance(d, hit) <= reach {
                        points.truncate(i + 1);
                        points.drain(..=j);
                        points.insert(0, hit);
                        return;
                    }
                }
            }
            prefix += distance(a, b);
        }
        tail += distance(c, d);
    }
}

/// Keep endpoints and bends, with every omitted point within `tolerance` of its segment.
/// Iterative subdivision bounds stack use even for a long, jagged path.
pub(crate) fn thin_path(points: &[[f64; 2]], tolerance: f64) -> Vec<[f64; 2]> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let mut pending = vec![(0, points.len() - 1)];
    while let Some((first, last)) = pending.pop() {
        let a = points[first];
        let b = points[last];
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let length2 = dx * dx + dy * dy;
        let mut farthest = None;
        let mut distance2 = tolerance * tolerance;
        for (i, p) in points.iter().enumerate().take(last).skip(first + 1) {
            let t = if length2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / length2).clamp(0.0, 1.0) } else { 0.0 };
            let x = p[0] - a[0] - t * dx;
            let y = p[1] - a[1] - t * dy;
            let d = x * x + y * y;
            if d > distance2 {
                distance2 = d;
                farthest = Some(i);
            }
        }
        if let Some(i) = farthest {
            keep[i] = true;
            pending.push((first, i));
            pending.push((i, last));
        }
    }
    points.iter().zip(keep).filter_map(|(p, keep)| keep.then_some(*p)).collect()
}

#[cfg(test)]
mod drag_tests {
    use super::{in_line, thin_path};

    /// A long, thin shape encloses something; points on a slanted line, or back and forth on it, do not.
    #[test]
    fn only_points_on_one_line_enclose_nothing() {
        assert!(!in_line(&[[0.0, 0.0], [10_000.0, 0.0], [10_000.0, 5.0], [0.0, 5.0]]));
        assert!(in_line(&[[-70.1, 30.3], [70.1, -30.3], [0.0, 0.0], [35.05, -15.15]]));
        assert!(in_line(&[[3.0, 4.0]; 3]));
    }

    #[test]
    fn thinning_keeps_a_bend_and_bounds_omitted_points() {
        let points: Vec<[f64; 2]> = (0..100)
            .map(|i| {
                let x = f64::from(i);
                [x, if i <= 50 { x } else { 100.0 - x } + if i % 2 == 0 { 0.6 } else { -0.6 }]
            })
            .collect();
        let thin = thin_path(&points, 1.5);
        assert!(thin.len() < points.len() / 2);
        assert_eq!(thin.first(), points.first());
        assert_eq!(thin.last(), points.last());
        assert!(thin.iter().any(|p| p[1] > 45.0), "the corner survives");
        for p in points {
            let closest = thin
                .windows(2)
                .map(|pair| {
                    let a = egui::pos2(pair[0][0] as f32, pair[0][1] as f32);
                    let b = egui::pos2(pair[1][0] as f32, pair[1][1] as f32);
                    let p = egui::pos2(p[0] as f32, p[1] as f32);
                    let ab = b - a;
                    let along = ((p - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0);
                    p.distance(a + ab * along)
                })
                .fold(f32::INFINITY, f32::min);
            assert!(closest <= 1.501, "point deviates by {closest}");
        }
    }
}

/// The lattice a Battle map's tools put points on (D263 1a): cell corners, halves, quarters or eighths of a cell. The
/// plan stores sixteenths; eighths are the finest the editor offers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lattice {
    Cells,
    #[default]
    Halves,
    Quarters,
    Eighths,
}

impl Lattice {
    /// Every choice, coarsest first.
    pub const ALL: [Lattice; 4] = [Lattice::Cells, Lattice::Halves, Lattice::Quarters, Lattice::Eighths];

    /// Steps to a cell.
    pub fn per_cell(self) -> f64 {
        match self {
            Lattice::Cells => 1.0,
            Lattice::Halves => 2.0,
            Lattice::Quarters => 4.0,
            Lattice::Eighths => 8.0,
        }
    }

    /// Its name on the context bar.
    pub fn label(self) -> &'static str {
        match self {
            Lattice::Cells => "Cells",
            Lattice::Halves => "Halves",
            Lattice::Quarters => "Quarters",
            Lattice::Eighths => "Eighths",
        }
    }

    /// The snap `symbol.place` takes for it on a Battle map, so a prop snaps to the points a room's do (review of
    /// #896): the nearest point of the lattice of cells (their corners), halves, quarters or eighths.
    pub fn snap(self) -> &'static str {
        match self {
            Lattice::Cells => "corner",
            Lattice::Halves => "half",
            Lattice::Quarters => "quarter",
            Lattice::Eighths => "eighth",
        }
    }

    /// The snap that puts a point on this lattice.
    fn as_snap(self) -> fantasymapcraft_tools::battle::Snap {
        use fantasymapcraft_tools::battle::Snap;
        match self {
            Lattice::Cells => Snap::Corner,
            Lattice::Halves => Snap::Half,
            Lattice::Quarters => Snap::Quarter,
            Lattice::Eighths => Snap::Eighth,
        }
    }

    /// `p` (map units) at the nearest point of the lattice of cells `side` quanta wide, in map units: where a room's
    /// point goes. It is put on the grid and snapped as `symbol.place` puts a prop (`tools::battle::snapped_quanta`),
    /// ties and all, so the two never differ (review of #896); a coordinate off the grid is left as it is.
    pub fn point(self, side: i64, p: [f64; 2]) -> [f64; 2] {
        use fantasymapcraft_base::{Mu, Quanta};
        let one = |v: f64| match Mu(v).to_quanta() {
            Some(q) => Quanta(fantasymapcraft_tools::battle::snapped_quanta(q.0, side, self.as_snap())).to_mu().0,
            None => v,
        };
        [one(p[0]), one(p[1])]
    }

    /// What is said when it is chosen.
    pub fn said(self) -> &'static str {
        match self {
            Lattice::Cells => "Snaps to the corners of cells.",
            Lattice::Halves => "Snaps to half cells.",
            Lattice::Quarters => "Snaps to quarters of a cell.",
            Lattice::Eighths => "Snaps to eighths of a cell.",
        }
    }
}

/// What a Battle map's room, wall and opening tools draw, kept between uses ([`crate::app::battle`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BattleTools {
    /// The lattice points are put on (half cells unless chosen).
    pub lattice: Lattice,
    /// Whether Snap to grid is off: things go where they are put.
    pub loose: bool,
    /// Whether the key that turns the snapping round is held.
    pub turned: bool,
    /// Whether the Room tool goes corner by corner rather than by a rectangle.
    pub room_corners: bool,
    /// The same of the Area tool.
    pub area_corners: bool,
    pub floor: fantasymapcraft_tools::rooms::Floor,
    pub material: fantasymapcraft_tools::rooms::Material,
    /// Whether a freestanding wall blocks sight, light and movement (the command's default); kept as its opposite so
    /// the default is the command's.
    pub open_wall: bool,
    pub opening: fantasymapcraft_tools::rooms::Kind,
    /// The opening placed last, which Alt and an arrow slides.
    pub last: Option<u64>,
    /// The room Join has chosen first, waiting for the room to join it to.
    pub joining: Option<u64>,
    /// How many chairs a table comes with, 4 or 6; by chance when `None`.
    pub chairs: Option<u32>,
    /// Whether a table stands up and down the page, not across it.
    pub upright: bool,
    /// Whether Restyle gives a room the chosen walls all round with its floor.
    pub whole_room: bool,
    /// The Cave tool's choices.
    pub cave: CaveTool,
}

impl BattleTools {
    /// Whether things go by the lattice now.
    pub fn snaps(&self) -> bool {
        self.loose == self.turned
    }

    /// The lattice, while things go by it.
    pub fn step(&self) -> Option<Lattice> {
        self.snaps().then_some(self.lattice)
    }

    /// How `symbol.place` and `symbol.table_set` snap.
    pub fn snap(&self) -> &'static str {
        self.step().map_or("off", Lattice::snap)
    }
}

/// How a cave is dug.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaveTool {
    /// How wide a tunnel is, in cells.
    pub width: u32,
    /// How rough the edge is, in percent.
    pub rough: u32,
    /// Whether rock is put back instead.
    pub fill: bool,
}

impl Default for CaveTool {
    fn default() -> Self {
        Self { width: 2, rough: 50, fill: false }
    }
}

#[cfg(test)]
mod lattice_tests {
    use super::Lattice;

    /// Review of #896: under every lattice choice a prop is placed where a room's point would go, on the cells'
    /// corners for Cells (not their middles), on finer lattices for the others; points off the map's origin and
    /// below it included.
    #[test]
    fn a_prop_and_a_rooms_point_go_to_the_same_place_under_every_lattice() {
        use fantasymapcraft_derive::{CancelToken, NoProgress};
        let registry = fantasymapcraft_tools::registry().unwrap();
        let mut session = fantasymapcraft_engine::Session::new();
        let authority = fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::Caller::Ui);
        registry.invoke(&mut session, "map.new", serde_json::json!({"kind": "battle"}), &authority, &CancelToken::new(), &NoProgress).unwrap();
        let map = session.map().unwrap();
        let q = fantasymapcraft_base::QUANTA_PER_MU as f64;
        let side = map.cell_side();
        let cell = side as f64 / q;
        for lattice in Lattice::ALL {
            let snap: fantasymapcraft_tools::battle::Snap = serde_json::from_value(serde_json::json!(lattice.snap())).unwrap();
            let step = cell / lattice.per_cell();
            // Points between lattice points, and points exactly halfway between two, below the origin as above it
            // (review of #896: a tie rounded away from zero put a room's point a whole cell from a prop's).
            let ties = [[-step / 2.0, 0.0], [step / 2.0, -step / 2.0], [-3.0 * step / 2.0, -5.0 * step / 2.0]];
            for p in [[64.0, 64.0], [70.9, -13.3], [-101.2, 37.7], [5.0, 250.4], [-3.1, -0.4]].into_iter().chain(ties) {
                let room = lattice.point(side, p);
                let at = fantasymapcraft_geom::GridPoint::from_mu(fantasymapcraft_base::Mu(p[0]), fantasymapcraft_base::Mu(p[1])).unwrap();
                let prop = fantasymapcraft_tools::battle::snapped(map, at, snap);
                assert_eq!([prop.x as f64 / q, prop.y as f64 / q], room, "{lattice:?} at {p:?}");
            }
        }
        // A cell corner stays one under Cells: a room's point and a prop alike.
        assert_eq!(Lattice::Cells.point(side, [cell, cell]), [cell, cell]);
    }
}
