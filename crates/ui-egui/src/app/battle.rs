//! A Battle map's room, wall, opening and delete tools (R7 B0), each through its registered command (`tools`'
//! `rooms`, AGENTS.md rule 14), one undo step each.
//!
//! - **Room** (`battle.room`) and **Wall** (`battle.wall`) are steps tools: a click or Space at the keyboard cursor
//!   places a point, Enter or a double-click draws. While either is in hand the arrows move the keyboard cursor one step of the lattice,
//!   Shift four.
//! - **A rectangle** (D334) is what Room draws unless Corners is chosen on the bar, and Area too: a drag from corner to corner
//!   ([`crate::canvas`]'s `rectangle`), or two corners by click or Space.
//! - **Snap to grid** (D339) is one switch at the end of the tabs, with what it goes by beside it: half cells, or cell corners, quarters or
//!   eighths of a cell (D263 1a). It holds for all these tools, and for props placed and moved. Off, a prop goes where it is put, and a
//!   room's corner to the nearest sixteenth of a cell, as finely as a plan stores it. Ctrl held (Cmd on a Mac) turns it round.
//! - **Door or window** (`battle.opening`) puts the kind chosen on the context bar on the wall nearest a click or Space,
//!   centred there on the lattice, as wide as its drawing (a cell, an arch or portcullis a cell and a half, a double
//!   door two), facing the side of the wall the click is on ([`steps::OpeningAim`], which the canvas shows before the click). Alt and an
//!   arrow along its wall, or the bar's Slide buttons, slide the one placed last a step (`battle.slide`); an arrow across the wall turns it
//!   to face that way (`battle.set_opening`).
//! - **Delete** (`battle.delete`) deletes what a click or Space finds: an opening, else a freestanding wall, else the
//!   room it is in.
//! - **Restyle** (`battle.restyle`, B2) gives the wall a click or Space is on the bar's material, or the room it is in the
//!   bar's floor, and with a choice on the bar that material all round it.
//! - **Table with chairs** (`symbol.table_set`, B5) puts a table where a click or Space is, as many chairs as the bar
//!   says, across the page or up and down it.
//! - **Join** (`battle.merge`, B8) joins two rooms chosen by a click or Space in each, or by Tab to each room's node
//!   on the canvas and Enter; **Cut** (`battle.cut`) takes the shape its corners make out of the room it reaches
//!   into, as Room places them; **Split** (`battle.split`) splits the room a line of two or more points crosses. A
//!   shape or line that reaches into no room, or into more than one, is said, and nothing changes.
//!
//! Each result is said in the live region; a click that finds nothing to work on is said as a warning.

use egui::Ui;
use fantasymapcraft_doc::{CoreKind, MapKind};
use fantasymapcraft_tools::rooms::{self, Floor, Found, Kind, Material};
use serde_json::{Value, json};

use super::{Editor, Focus};
use crate::canvas::steps::{self, BattleTools, RoomMark, StepsKind};
use crate::i18n::{tr, trf, trn};
use crate::panels::form::{self, Act, Folds};
use crate::panels::{bar_group, bar_label, controls_width};
use crate::theme::Tokens;

/// The floors a room may have, in the order the bar offers them.
pub(crate) const FLOORS: [(Floor, &str); 4] = [(Floor::Flagstone, "Flagstone"), (Floor::Planks, "Planks"), (Floor::Dirt, "Earth"), (Floor::Grass, "Grass")];
/// What walls may be built of.
pub(crate) const MATERIALS: [(Material, &str); 2] = [(Material::Stone, "Stone"), (Material::Timber, "Timber")];
/// The openings, in the order the bar offers them.
const KINDS: [(Kind, &str); 6] = [
    (Kind::Door, "Door"),
    (Kind::DoubleDoor, "Double door"),
    (Kind::SecretDoor, "Secret door"),
    (Kind::Window, "Window"),
    (Kind::Arch, "Arch"),
    (Kind::Portcullis, "Portcullis"),
];

pub(crate) fn floor_param(f: Floor) -> &'static str {
    match f {
        Floor::Flagstone => "flagstone",
        Floor::Planks => "planks",
        Floor::Dirt => "dirt",
        Floor::Grass => "grass",
    }
}

pub(crate) fn material_param(m: Material) -> &'static str {
    match m {
        Material::Stone => "stone",
        Material::Timber => "timber",
    }
}

fn kind_param(k: Kind) -> &'static str {
    match k {
        Kind::Door => "door",
        Kind::DoubleDoor => "double_door",
        Kind::SecretDoor => "secret_door",
        Kind::Window => "window",
        Kind::Arch => "arch",
        Kind::Portcullis => "portcullis",
    }
}

/// An opening's kind as `tools` takes it, from the plan's.
fn kind_from(k: fantasymapcraft_doc::OpeningKind) -> Kind {
    use fantasymapcraft_doc::OpeningKind as K;
    match k {
        K::Door => Kind::Door,
        K::DoubleDoor => Kind::DoubleDoor,
        K::SecretDoor => Kind::SecretDoor,
        K::Window => Kind::Window,
        K::Arch => Kind::Arch,
        K::Portcullis => Kind::Portcullis,
    }
}

/// The states an opening may be in, in the order Properties offers them, with their parameter.
const STATES: [(fantasymapcraft_doc::OpeningState, &str, &str); 3] = [
    (fantasymapcraft_doc::OpeningState::Closed, "Shut", "closed"),
    (fantasymapcraft_doc::OpeningState::Open, "Open", "open"),
    (fantasymapcraft_doc::OpeningState::Locked, "Locked", "locked"),
];

/// How rough a cave's edge may be, in percent.
const EDGES: [(u32, &str); 3] = [(20, "Worn"), (50, "Rough"), (100, "Jagged")];
/// How many chairs a table gets, and how it stands.
const CHAIRS: [(Option<u32>, &str); 3] = [(None, "By chance"), (Some(4), "Four"), (Some(6), "Six")];
const WAYS: [(bool, &str); 2] = [(false, "Across"), (true, "Up and down")];

/// What is said of a choice made on the bar or in Properties, each of them made here.
impl BattleTools {
    fn set_floor(&mut self, floor: Floor) -> String {
        self.floor = floor;
        trf("Floor: {floor}.", &[("floor", named(&FLOORS, floor))])
    }

    fn set_material(&mut self, material: Material) -> String {
        self.material = material;
        trf("Walls of {material}.", &[("material", named(&MATERIALS, material))])
    }

    fn set_kind(&mut self, kind: Kind) -> String {
        self.opening = kind;
        tr(match kind {
            Kind::Door => "Puts a door.",
            Kind::DoubleDoor => "Puts a double door.",
            Kind::SecretDoor => "Puts a secret door.",
            Kind::Window => "Puts a window.",
            Kind::Arch => "Puts an arch.",
            Kind::Portcullis => "Puts a portcullis.",
        })
        .to_owned()
    }

    fn set_chairs(&mut self, chairs: Option<u32>) -> String {
        self.chairs = chairs;
        chairs.map_or_else(|| tr("Four chairs, or now and then six.").to_owned(), |n| trn("{n} chair.", "{n} chairs.", u64::from(n)))
    }

    fn set_upright(&mut self, upright: bool) -> String {
        self.upright = upright;
        tr(if upright { "The table stands up and down the page." } else { "The table stands across the page." }).to_owned()
    }
}

/// What `now` is called, of `all`.
fn named<T: Copy + PartialEq>(all: &[(T, &'static str)], now: T) -> &'static str {
    tr(all.iter().find(|(x, _)| *x == now).map_or("", |(_, name)| *name))
}

/// How many cells wide an opening of `k` is: as wide as its drawing in Stone and Timber.
fn cells_wide(k: Kind) -> f64 {
    match k {
        Kind::Door | Kind::SecretDoor | Kind::Window => 1.0,
        Kind::Arch | Kind::Portcullis => 1.5,
        Kind::DoubleDoor => 2.0,
    }
}

/// How wide choices are on the bar with their name before them.
fn labelled(ui: &Ui, name: &str, choices: &[&str]) -> f32 {
    crate::panels::text_width(ui, name) + ui.spacing().item_spacing.x + controls_width(ui, choices)
}

impl Editor {
    /// The side of a Battle map's cell, in map units: its grid's, else the default.
    pub(crate) fn cell_mu(&self) -> Option<f64> {
        let map = self.session.view().0.filter(|m| m.kind() == MapKind::Battle)?;
        Some(map.cell_side() as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64)
    }

    /// The lattice the Battle tool in hand puts its points on, in map units: the context bar's cells, halves, quarters or
    /// eighths.
    pub(crate) fn plan_lattice(&self) -> Option<f64> {
        let kind = self.steps.active.filter(|k| k.on_plan())?;
        let cell = self.cell_mu()?;
        match self.steps.battle.step() {
            Some(lattice) => Some(cell / lattice.per_cell()),
            None => kind.on_fine_points().then_some(cell / fantasymapcraft_battle::SUB as f64),
        }
    }

    /// How far an arrow moves the keyboard's cursor with a Battle tool in hand: a step of the lattice; with the snapping off about as
    /// far as on any map, in whole steps of the plan's fine points.
    pub(crate) fn cursor_step(&self) -> Option<f64> {
        let step = self.plan_lattice()?;
        if self.steps.battle.snaps() {
            return Some(step);
        }
        Some(step * (16.0 / self.canvas.points_per_mu() / step).round().max(1.0))
    }

    /// Where the points of a Battle map's plan go now; `None` on another map.
    pub(crate) fn snapper(&self) -> Option<steps::Snapper> {
        let map = self.session.view().0.filter(|m| m.kind() == MapKind::Battle)?;
        Some(steps::Snapper { lattice: self.steps.battle.step(), side: map.cell_side() })
    }

    /// Whether the tool in hand draws a rectangle from corner to corner: Room and Area, unless their corners are placed one by one.
    pub fn draws_rect(&self) -> bool {
        let b = &self.steps.battle;
        let corners = match self.steps.active {
            Some(StepsKind::Room) => b.room_corners,
            Some(StepsKind::Area) => b.area_corners,
            _ => true,
        };
        !corners && self.kind() == Some(MapKind::Battle) && !self.draws_pool()
    }

    /// Whether the Area tool in hand draws a pool, on the Water tab: a shape sketched or point by point, no rectangle.
    pub(crate) fn draws_pool(&self) -> bool {
        self.steps.active == Some(StepsKind::Area) && self.active_core() == Some(CoreKind::BattleWater)
    }

    /// Draws the room or area from the corner `a` across to `b` (map units): one command, one undo step. A rectangle with no width or
    /// no height is not drawn, said.
    pub(crate) fn finish_rect(&mut self, [a, b]: [[f64; 2]; 2]) {
        if a[0] == b[0] || a[1] == b[1] {
            self.warn(tr("The two corners lie on one line, so there is nothing between them. Go to the corner across."));
            return;
        }
        let (lo, hi) = ([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])]);
        self.steps.points = vec![lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]];
        self.finish_steps();
        // Refused, the reason is said; the next rectangle starts anew.
        self.steps.points.clear();
    }

    /// The size of the rectangle about to be drawn, as it is said; `None` for any other shape.
    pub(crate) fn rect_size(&self) -> Option<String> {
        let [a, _, b, _] = self.steps.points[..] else { return None };
        Some(steps::size_words(self.snapper().filter(|_| self.draws_rect())?.cells([a, b])))
    }

    /// The first corner of a rectangle placed by a click or by Space at `p`: it waits for the other, which the canvas makes the rectangle with.
    pub(crate) fn rect_corner(&mut self, p: [f64; 2]) {
        self.steps.points = vec![p];
        self.say(tr("One corner placed. Click the corner across, or go there and press Space; or drag from corner to corner."));
    }

    /// Whether Snap to grid is on (a Battle map's).
    pub fn snap_to_grid(&self) -> bool {
        !self.steps.battle.loose
    }

    /// Snap to grid on or off, said.
    pub(crate) fn toggle_snap(&mut self) {
        if self.kind() != Some(MapKind::Battle) {
            return self.say(tr("Only a Battle map has a grid to snap to."));
        }
        self.steps.battle.loose = !self.steps.battle.loose;
        let said = if self.steps.battle.loose { "Snap to grid is off: things go where you put them." } else { self.steps.battle.lattice.said() };
        self.say(tr(said));
    }

    /// Whether the grid is seen, beside Snap to grid.
    pub(crate) fn grid_switch(&mut self, ui: &mut Ui, map: &fantasymapcraft_doc::Map) {
        let mut seen = map.layer(CoreKind::BattleGrid).is_some_and(|l| l.visible);
        let told = trf("Shows the grid's lines, on the map and in exports. The map is {cells}.", &[("cells", &crate::panels::map_cells(map))]);
        let r = ui.checkbox(&mut seen, tr("Grid")).on_hover_text(&told);
        ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(told));
        if self.take_focus(Focus::Grid) {
            r.request_focus();
            self.canvas.region_focus = Some(Focus::Tab(self.layer));
        }
        if r.changed() && self.edit("layer.set_visible", json!({ "core": CoreKind::BattleGrid.id(), "on": seen })).is_some() {
            self.say_edit(if seen { tr("The grid is shown.") } else { tr("The grid is hidden, on the map and in exports.") });
        }
    }

    /// Snap to grid, and what to, at the end of the tabs, whatever is in hand. One choice: to choose a step turns it on.
    pub(crate) fn snap_switch(&mut self, ui: &mut Ui, t: &Tokens) {
        let mut on = self.snap_to_grid();
        let key = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };
        let told = trf("Rooms, areas, walls and props go by the step beside it. Hold {key} in a drag to turn it round.", &[("key", key)]);
        let r = self.keys.hint(ui.checkbox(&mut on, tr("Snap to grid")).on_hover_text(told), "view.snap");
        if r.changed() {
            self.toggle_snap();
        }
        let now = self.steps.battle.lattice;
        let mut chosen = None;
        let list = egui::ComboBox::from_id_salt("snap step").width(0.0).selected_text(tr(now.label())).show_ui(ui, |ui| {
            for lattice in steps::Lattice::ALL {
                let on = self.snap_to_grid() && lattice == now;
                let ink = if on { t.on_accent } else { t.text };
                if ui.selectable_label(on, egui::RichText::new(tr(lattice.label())).color(ink)).clicked() {
                    chosen = Some(lattice);
                }
            }
        });
        ui.ctx().accesskit_node_builder(list.response.id, |n| {
            n.set_label(tr("Snap to"));
            n.set_description(tr("What rooms, areas, walls and props go by. A choice turns Snap to grid on."));
        });
        if let Some(lattice) = chosen {
            (self.steps.battle.lattice, self.steps.battle.loose) = (lattice, false);
            self.say(tr(lattice.said()));
        }
    }

    /// `p` at the nearest point of the lattice, when a Battle tool is in hand.
    pub(crate) fn on_lattice(&self, p: [f64; 2]) -> [f64; 2] {
        match (self.plan_lattice(), self.snapper()) {
            (Some(_), Some(snapper)) => snapper.at(p),
            _ => p,
        }
    }

    /// The parameters a Cave or Tunnel finishes with, its points `pts`.
    pub(crate) fn cave_params(&self, kind: StepsKind, pts: Vec<Value>) -> Value {
        let of = self.steps.battle.cave;
        let mut p = json!({ "rough": f64::from(of.rough) / 100.0, "fill": of.fill });
        if kind == StepsKind::Tunnel {
            (p["tunnel"], p["width"]) = (json!(pts), json!(of.width));
        } else {
            p["outline"] = json!(pts);
        }
        p
    }

    /// What is said of a cave `battle.cave` dug or filled in, `value` its result.
    pub(crate) fn cave_dug(&self, kind: StepsKind, value: &Value) -> String {
        tr(match (self.steps.battle.cave.fill, value["new"].as_bool(), kind) {
            (true, ..) => "Filled in with rock.",
            (false, Some(false), _) => "Dug into the cave there.",
            (false, _, StepsKind::Tunnel) => "Dug a tunnel.",
            (false, ..) => "Dug a cave.",
        })
        .to_owned()
    }

    /// The parameters a Room, Wall, Cut or Split finishes with, its points `pts`; `None`, said, when a Cut or Split
    /// reaches into no room or into more than one.
    pub(crate) fn plan_params(&mut self, kind: StepsKind, pts: Vec<Value>) -> Option<Value> {
        let b = &self.steps.battle;
        let material = material_param(b.material);
        Some(match kind {
            StepsKind::Room => json!({ "corners": pts, "material": material, "floor": floor_param(b.floor) }),
            StepsKind::Cut => json!({ "room": self.room_reached(kind)?, "outline": pts, "material": material }),
            StepsKind::Split => json!({ "room": self.room_reached(kind)?, "line": pts, "material": material }),
            _ => json!({ "steps": pts, "material": material, "blocks": !b.open_wall }),
        })
    }

    /// The one room the Cut's shape or the Split's line reaches into; said when there is none or more than one.
    fn room_reached(&mut self, kind: StepsKind) -> Option<u64> {
        let closed = kind == StepsKind::Cut;
        let rooms = self.session.view().0.and_then(rooms::seen).map(|s| s.rooms_reached(&self.steps.points, closed)).unwrap_or_default();
        match rooms[..] {
            [room] => Some(room),
            [] => {
                self.warn(tr(if closed {
                    "The shape reaches into no room: draw it over part of a room to cut that part out."
                } else {
                    "The line crosses no room: draw it across a room, from wall to wall, to split it."
                }));
                None
            }
            _ => {
                let ids = rooms.iter().map(u64::to_string).collect::<Vec<_>>().join(", ");
                self.warn(trf(
                    if closed {
                        "The shape reaches into rooms {ids}: cut one room at a time."
                    } else {
                        "The line crosses rooms {ids}: split one room at a time."
                    },
                    &[("ids", &ids)],
                ));
                None
            }
        }
    }

    /// What is said when a Cut or Split was made, from its result `value`.
    pub(crate) fn plan_cut(&self, kind: StepsKind, value: &Value) -> String {
        let rooms = |key: &str| value["changes"][key].as_array().map(|a| a.iter().filter_map(Value::as_u64).map(|r| r.to_string()).collect::<Vec<_>>());
        let (new, gone) = (rooms("rooms_new").unwrap_or_default(), rooms("rooms_gone").unwrap_or_default());
        match (kind, value["room"].as_u64()) {
            (StepsKind::Split, Some(room)) => trf("Split room {room}; the new room is {new}.", &[("room", &room.to_string()), ("new", &new.join(", "))]),
            (_, None) => trf("Cut away all of room {gone}.", &[("gone", &gone.join(", "))]),
            (_, Some(room)) if new.is_empty() => trf("Cut a shape out of room {room}.", &[("room", &room.to_string())]),
            (_, Some(room)) => {
                trf("Cut a shape out of room {room}, leaving it in pieces; new rooms: {new}.", &[("room", &room.to_string()), ("new", &new.join(", "))])
            }
        }
    }

    /// Join's rooms, for the canvas to show and Tab to reach: each with a point inside it, the one chosen first marked.
    pub(crate) fn join_rooms(&self) -> Vec<RoomMark> {
        if self.steps.active != Some(StepsKind::Join) {
            return Vec::new();
        }
        let Some(seen) = self.session.view().0.and_then(rooms::seen) else { return Vec::new() };
        seen.rooms.iter().filter_map(|(id, _)| Some(RoomMark { id: *id, at: seen.room_mark(*id)?, chosen: self.steps.battle.joining == Some(*id) })).collect()
    }

    /// Join's click or Space at `p` (map units): chooses the room it is in.
    pub(crate) fn join_at(&mut self, p: [f64; 2]) {
        match self.session.view().0.and_then(rooms::seen).and_then(|s| s.room_at(p)) {
            Some(room) => self.join_pick(room),
            None => self.warn(tr("No room there: click inside a room, or Tab to one and press Enter, to choose it.")),
        }
    }

    /// Chooses `room` for Join: the first room chosen waits; a second joins the two, one undo step.
    pub(crate) fn join_pick(&mut self, room: u64) {
        let id = room.to_string();
        match self.steps.battle.joining {
            None => {
                self.steps.battle.joining = Some(room);
                self.say(trf("Room {id} chosen: now choose a room that shares a wall with it.", &[("id", &id)]));
            }
            Some(first) if first == room => {
                self.steps.battle.joining = None;
                self.say(trf("Room {id} is no longer chosen.", &[("id", &id)]));
            }
            Some(first) => {
                if let Some(value) = self.edit("battle.merge", json!({ "room": first, "with": room })) {
                    self.steps.battle.joining = None;
                    // One of the rooms' nodes, which may have had the keyboard, is gone.
                    self.focus = Some(crate::app::Focus::Canvas);
                    let kept = value["room"].as_u64().unwrap_or(first.min(room)).to_string();
                    let floor = serde_json::from_value::<Floor>(value["floor"].clone())
                        .ok()
                        .and_then(|f| FLOORS.iter().find(|(g, _)| *g == f))
                        .map_or("Flagstone", |(_, n)| n);
                    let from = value["floor_from"].as_u64().unwrap_or(first).to_string();
                    self.say_edit(trf(
                        "Joined rooms {a} and {b} into room {kept}, keeping the {floor} floor of room {from}.",
                        &[("a", &first.to_string()), ("b", &id), ("kept", &kept), ("floor", tr(floor)), ("from", &from)],
                    ));
                }
            }
        }
    }

    /// What is said when a Room, of `size` where it is a rectangle, or a Wall was drawn.
    pub(crate) fn plan_drawn(&self, kind: StepsKind, size: Option<&str>) -> String {
        let b = &self.steps.battle;
        let material = tr(MATERIALS.iter().find(|(m, _)| *m == b.material).map_or("Stone", |(_, n)| n));
        match kind {
            StepsKind::Room => {
                let floor = tr(FLOORS.iter().find(|(f, _)| *f == b.floor).map_or("Flagstone", |(_, n)| n));
                if let Some(size) = size {
                    return trf("Drew a room of {size}: {floor} floor, {material} walls.", &[("size", size), ("floor", floor), ("material", material)]);
                }
                trf("Drew a room: {floor} floor, {material} walls.", &[("floor", floor), ("material", material)])
            }
            _ => trf("Drew a {material} wall.", &[("material", material)]),
        }
    }

    /// Puts the chosen opening on the wall nearest `p` (map units), centred there on the lattice, facing the side `p` is on.
    pub(crate) fn put_opening(&mut self, p: [f64; 2]) {
        let Some(snapper) = self.snapper() else { return };
        let Some(seen) = self.session.view().0.and_then(rooms::seen) else {
            self.warn(tr("There is no wall yet: draw a room or a wall, then put a door or window in it."));
            return;
        };
        let Some(aim) = steps::OpeningAim::at(&seen, p, self.opening_cells(), snapper) else {
            self.warn(tr("No wall there: click a wall, or put the cursor on one, to put a door or window in it."));
            return;
        };
        let kind = self.steps.battle.opening;
        let params = json!({ "wall": aim.wall, "at": aim.at, "width": aim.width, "kind": kind_param(kind), "toward": aim.toward() });
        if let Some(value) = self.edit("battle.opening", params) {
            self.steps.battle.last = value.get("opening").and_then(Value::as_u64);
            let said = match kind {
                Kind::Door => "Put a door in wall {wall}.",
                Kind::DoubleDoor => "Put a double door in wall {wall}.",
                Kind::SecretDoor => "Put a secret door in wall {wall}.",
                Kind::Window => "Put a window in wall {wall}.",
                Kind::Arch => "Put an arch in wall {wall}.",
                Kind::Portcullis => "Put a portcullis in wall {wall}.",
            };
            let said = trf(said, &[("wall", &aim.wall.to_string())]);
            let faces = self.steps.battle.last.and_then(|id| self.opening_faces(id)).map(|way| trf("It faces {way}.", &[("way", &way)]));
            self.say_edit([Some(said), faces].into_iter().flatten().collect::<Vec<_>>().join(" "));
        }
    }

    /// The way opening `id` faces, as said.
    fn opening_faces(&self, id: u64) -> Option<String> {
        rooms::seen(&self.newest()?).and_then(|seen| crate::canvas::select::opening_faces_in(&seen, id))
    }

    /// How many cells wide the opening in hand is.
    pub(crate) fn opening_cells(&self) -> f64 {
        cells_wide(self.steps.battle.opening)
    }

    /// The opening placed last, said when there is none or it is gone.
    fn last_opening(&mut self) -> Option<u64> {
        let Some(id) = self.steps.battle.last else {
            self.warn(tr("Put a door or window first: the one placed last is what slides."));
            return None;
        };
        if self.session.view().0.and_then(rooms::seen).and_then(|s| s.opening(id)).is_none() {
            self.steps.battle.last = None;
            self.warn(tr("The door or window placed last is gone."));
            return None;
        }
        Some(id)
    }

    /// Slides the opening placed last one lattice step along its wall: towards its wall's end when `on`, else back
    /// towards its start.
    pub(crate) fn slide_opening(&mut self, on: bool) {
        if let Some(id) = self.last_opening() {
            self.slide_one(id, on);
        }
    }

    /// Slides opening `id` one step of the lattice (the tool's, else the bar's cells, halves, quarters or eighths) along its
    /// wall: towards its wall's end when `on`, else back towards its start.
    pub(crate) fn slide_one(&mut self, id: u64, on: bool) {
        let Some(cell) = self.cell_mu() else { return };
        let lattice = cell / self.steps.battle.step().map_or(fantasymapcraft_battle::SUB as f64, steps::Lattice::per_cell);
        let Some((o, wall)) = self.session.view().0.and_then(rooms::seen).and_then(|s| s.opening(id)) else {
            self.warn(tr("That door or window is gone."));
            return;
        };
        let room = (wall.length() - o.width).max(0.0);
        let at = (o.at + if on { lattice } else { -lattice }).clamp(0.0, room);
        if (at - o.at).abs() < lattice / 4.0 {
            self.say(tr(if on { "It is at the end of its wall." } else { "It is at the start of its wall." }));
            return;
        }
        if self.edit("battle.slide", json!({ "opening": id, "at": at })).is_some() {
            let cells = format!("{:.2}", (at + o.width / 2.0) / cell);
            let cells = cells.trim_end_matches('0').trim_end_matches('.');
            let words = if cells == "1" { "Slid it to {n} cell along wall {wall}." } else { "Slid it to {n} cells along wall {wall}." };
            self.say_edit(trf(words, &[("n", cells), ("wall", &wall.id.to_string())]));
        }
    }

    /// Slides the opening placed last by an arrow `by` (screen directions, `y` down): along its wall the way the
    /// arrow points, or said when the arrow runs across the wall.
    pub(crate) fn slide_opening_by(&mut self, by: [f64; 2]) {
        if let Some(id) = self.last_opening() {
            self.slide_along(id, by);
        }
    }

    /// Slides opening `id` by an arrow `by`, as [`Editor::slide_opening_by`] does the one placed last.
    pub(crate) fn slide_along(&mut self, id: u64, by: [f64; 2]) {
        let Some((o, wall)) = self.session.view().0.and_then(rooms::seen).and_then(|s| s.opening(id)) else {
            self.warn(tr("That door or window is gone."));
            return;
        };
        let len = wall.length().max(f64::MIN_POSITIVE);
        let along = (by[0] * (wall.b[0] - wall.a[0]) + by[1] * (wall.b[1] - wall.a[1])) / len;
        let left = wall.across(fantasymapcraft_doc::WallSide::Left);
        let across = by[0] * left[0] + by[1] * left[1];
        // Whichever way it points more; on a wall that slants by half a right angle Up and Down are across it, so that both can be done.
        let even = (across.abs() - along.abs()).abs() < 1e-6;
        if if even { by[1] != 0.0 } else { across.abs() > along.abs() } {
            if (across > 0.0) == (o.faces == fantasymapcraft_doc::WallSide::Left) {
                self.say(tr("It faces that way already."));
            } else {
                self.turn_opening(id);
            }
            return;
        }
        self.slide_one(id, along > 0.0);
    }

    /// Turns opening `id` to face the other side of its wall (`battle.set_opening`), saying which that is.
    pub(crate) fn turn_opening(&mut self, id: u64) {
        let Some(to) = self.newest().and_then(|m| rooms::seen(&m)).and_then(|s| s.before(id, true)) else {
            self.warn(tr("That door or window is gone."));
            return;
        };
        if self.edit("battle.set_opening", json!({ "opening": id, "toward": to })).is_some()
            && let Some(way) = self.opening_faces(id)
        {
            self.acted_edit(trf("Turned it to face {way}.", &[("way", &way)]));
        }
    }

    /// Whether opening `id` of plan object `plan`, selected alone, may be edited now, checked right before a command
    /// is sent (review of #891: the plan id kept with the selection, the plan's locks and visibility); otherwise it
    /// leaves the selection, said, and nothing is sent.
    fn opening_ready(&mut self, plan: fantasymapcraft_base::ObjectId, id: u64) -> bool {
        let Some(map) = self.newest() else { return false };
        let Some(why) = crate::canvas::select::opening_blocked(&map, plan, id) else { return true };
        let name = crate::canvas::select::opening_label(&map, id);
        self.canvas.select.forget_opening(&map);
        self.warn(trf("{name} left the selection: {why}.", &[("name", &name), ("why", why)]));
        false
    }

    /// Slides opening `id` of plan `plan`, selected alone, by an arrow `by`, as [`Editor::slide_along`] does, once
    /// [`Editor::opening_ready`] says it may.
    pub(crate) fn slide_picked(&mut self, plan: fantasymapcraft_base::ObjectId, id: u64, by: [f64; 2]) {
        if self.opening_ready(plan, id) {
            self.slide_along(id, by);
        }
    }

    /// Changes the selected opening `id`'s kind or state (`battle.set_opening`), said.
    pub(crate) fn set_opening(&mut self, plan: fantasymapcraft_base::ObjectId, id: u64, params: Value) {
        if !self.opening_ready(plan, id) {
            return;
        }
        let mut params = params;
        params["opening"] = json!(id);
        if self.edit("battle.set_opening", params).is_some()
            && let Some(map) = self.newest()
        {
            let name = crate::canvas::select::opening_label(&map, id);
            self.acted_edit(trf("Now {name}.", &[("name", &name)]));
        }
    }

    /// Properties for the opening `id` selected alone (R7): its name, its kind and its state, each a choice changed
    /// through `battle.set_opening` (one undo step), and Delete. F2 gives the keyboard to the kind chosen.
    pub(crate) fn opening_properties(&mut self, ui: &mut Ui, t: &Tokens, plan: fantasymapcraft_base::ObjectId, id: u64) {
        let Some((o, _)) = self.session.view().0.and_then(rooms::seen).and_then(|s| s.opening(id)) else { return };
        // Asked for by F2 the kind is shown, also where it was folded away; any other way in leaves that as it is.
        let asked = self.take_focus(crate::app::Focus::Name);
        if asked {
            form::unfold(ui.ctx(), "shape");
        }
        let focus = asked || !form::folded(ui.ctx(), "shape") && self.take_focus(crate::app::Focus::SheetStart);
        let kinds = KINDS.map(|(k, n)| (k, tr(n)));
        let mut kind = kind_from(o.kind);
        let states = STATES.map(|(s, n, _)| (s, tr(n)));
        let mut state = o.state;
        let faces = self.opening_faces(id);
        let mut has = false;
        form::section(ui, t, ("shape", tr(KINDS.iter().find(|(k, _)| *k == kind).map_or("", |(_, name)| *name))), Folds::Open, None, |ui| {
            has |= form::row(ui, t, tr("Kind"), |ui, _| form::strip(ui, t, ("Kind", "kind"), None, &kinds, &mut kind, focus));
            has |= form::row(ui, t, tr("State"), |ui, _| form::strip(ui, t, ("State", "state"), None, &states, &mut state, false));
            if let Some(way) = &faces {
                form::row(ui, t, tr("Faces"), |ui, _| ui.label(way));
            }
        });
        let turn = Act { about: Some(tr("Faces the other side of its wall. Alt and an arrow across the wall does it too.")), ..Act::new(tr("Turn round")) };
        let delete = Act { ink: Some(t.danger), ..Act::new(tr("Delete")).keys("edit.delete") };
        let acts = form::section(ui, t, ("actions", tr("Actions")), Folds::Never, None, |ui| {
            (form::whole(ui, &self.keys, &turn), form::whole(ui, &self.keys, &delete))
        });
        let ((turned, turn_has), (gone, gone_has)) = acts.unwrap_or_default();
        has |= turn_has || gone_has;
        if has {
            self.canvas.region_focus = Some(crate::app::Focus::SheetStart);
        }
        // What goes for a whole layer comes last, past what is selected.
        self.properties_node_size(ui, t);
        if gone {
            self.delete_opening(plan, id);
            return;
        }
        if turned {
            if self.opening_ready(plan, id) {
                self.turn_opening(id);
            }
        } else if kind != kind_from(o.kind) {
            self.set_opening(plan, id, json!({ "kind": kind_param(kind) }));
        } else if state != o.state
            && let Some((_, _, param)) = STATES.iter().find(|(s, _, _)| *s == state)
        {
            self.set_opening(plan, id, json!({ "state": param }));
        }
    }

    /// Deletes the opening `id` selected alone (`battle.delete`): only it, its wall whole.
    pub(crate) fn delete_opening(&mut self, plan: fantasymapcraft_base::ObjectId, id: u64) {
        if !self.opening_ready(plan, id) {
            return;
        }
        let name = self.newest().map(|m| crate::canvas::select::opening_label(&m, id)).unwrap_or_default();
        if self.edit("battle.delete", json!({ "opening": id })).is_some() {
            if self.steps.battle.last == Some(id) {
                self.steps.battle.last = None;
            }
            // Its node, which may have had the keyboard, is gone.
            self.focus = Some(crate::app::Focus::Canvas);
            self.acted_edit(trf("Deleted {name}.", &[("name", &name)]));
        }
    }

    /// Moves the rooms of `what` by `by` (map units), with what stands in them unless that is off, and its objects with them
    /// (`battle.move_rooms`, one step); `nudge` as [`Editor::move_objects`] has it.
    pub(crate) fn move_rooms(&mut self, what: &crate::canvas::select::Chosen, by: [f64; 2], nudge: Option<bool>) {
        let least = self.snapper().map_or(0.0, |s| steps::Snapper { lattice: None, ..s }.step());
        if by.iter().all(|v| v.abs() * 2.0 < least) {
            return;
        }
        let authority = self.move_authority(nudge);
        let with: Vec<u64> = what.ids.iter().map(|id| id.raw()).collect();
        let params = json!({ "rooms": what.rooms, "offset": by, "contents": !self.canvas.select.settings.leave_contents, "with": with });
        let made = self.edit_as(&authority, "battle.move_rooms", params).is_some();
        // Seen where they go until the tiles have them there; back at once where that was refused.
        self.canvas.lift.take_if(|_| !made);
        if let Some(lift) = &mut self.canvas.lift {
            // One moved on by a key before the map shows it where it was moved to goes on from there.
            lift.by = if lift.made { [lift.by[0] + by[0], lift.by[1] + by[1]] } else { by };
            lift.made = true;
        }
        if made && let Some(map) = self.newest() {
            let name = self.chosen_words(&map, &what.rooms, what.ids.len());
            self.say_edit(trf("Moved {name}.", &[("name", &name)]));
        }
    }

    /// Rooms `rooms` and `others` objects besides, in words.
    pub(crate) fn chosen_words(&self, map: &fantasymapcraft_doc::Map, rooms: &[u64], others: usize) -> String {
        let rooms = crate::canvas::rooms::rooms_label(map, rooms);
        if others == 0 {
            return rooms;
        }
        let more = crate::i18n::message(&fantasymapcraft_base::Message::plural("{n} object", "{n} objects", others as u64));
        trf("{one} and {other}", &[("one", &rooms), ("other", &more)])
    }

    /// Gives room `room` the box `to` (`battle.resize_room`).
    pub(crate) fn resize_room(&mut self, room: u64, to: [[f64; 2]; 2]) {
        if self.edit("battle.resize_room", json!({ "room": room, "box": to })).is_some()
            && let Some(map) = self.newest()
        {
            self.acted_edit(trf("Now {name}.", &[("name", &crate::canvas::rooms::room_label(&map, room))]));
        }
    }

    /// Deletes the selected rooms and objects, in one step (`battle.delete`): what stands in the rooms stays.
    pub(crate) fn delete_rooms(&mut self) {
        let Some(map) = self.newest() else { return };
        let what = self.canvas.select.chosen();
        let name = self.chosen_words(&map, &what.rooms, what.ids.len());
        let with: Vec<u64> = what.ids.iter().map(|id| id.raw()).collect();
        let here = fantasymapcraft_tools::room_carry::Going::By([0.0; 2]);
        let inside = fantasymapcraft_tools::room_carry::shown(&map, &what.rooms, here, true).unwrap_or_default();
        let left = inside.along.iter().filter(|id| !what.ids.contains(id)).count() + inside.locked;
        if self.edit("battle.delete", json!({ "rooms": what.rooms, "with": with })).is_some() {
            self.focus = Some(crate::app::Focus::Canvas);
            let mut said = trf("Deleted {name}.", &[("name", &name)]);
            if left > 0 {
                let stays = fantasymapcraft_base::Message::plural("{n} thing that stood in it stays.", "{n} things that stood in it stay.", left as u64);
                said = format!("{said} {}", crate::i18n::message(&stays));
            }
            self.acted_edit(said);
        }
    }

    /// Deletes wall `id`, selected alone, which only one that stands on its own can be.
    pub(crate) fn delete_wall(&mut self, id: u64) {
        let Some(map) = self.newest() else { return };
        let name = crate::canvas::rooms::wall_label(&map, id);
        if self.session.view().0.and_then(rooms::seen).is_some_and(|s| s.walls.iter().any(|w| w.id == id && !w.free)) {
            return self.warn(trf("{name} holds up a room and goes only with it. Escape goes back to the room, to delete that.", &[("name", &name)]));
        }
        if self.edit("battle.delete", json!({ "wall": id })).is_some() {
            self.focus = Some(crate::app::Focus::Canvas);
            self.acted_edit(trf("Deleted {name}.", &[("name", &name)]));
        }
    }

    /// Pastes rooms as they were when they were copied, `kept` (`battle.paste_rooms`), where they lie on nothing and one sees them.
    pub(crate) fn paste_rooms(&mut self, kept: Value) {
        if self.kind() != Some(MapKind::Battle) {
            return self.warn(tr("Rooms go into a Battle map only."));
        }
        if let Some(value) = self.edit("battle.paste_rooms", json!({ "kept": kept, "seen": self.canvas.seen() })) {
            let rooms: Vec<u64> = value["rooms"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect();
            if let Some(map) = self.newest() {
                let with = crate::app::actions::ids_of(&value, "with");
                self.canvas.select.select_rooms(&map, &rooms, &with);
                self.acted_edit(trf("Pasted {name}: the copy is selected.", &[("name", &self.chosen_words(&map, &rooms, with.len()))]));
            }
        }
    }

    /// Makes another of each selected room beside them, with what stands in them unless that is off, and of the selected objects as far
    /// away (`battle.copy_rooms`); the copies are selected.
    pub(crate) fn duplicate_rooms(&mut self) {
        let what = self.canvas.select.chosen();
        let Some(map) = self.newest() else { return };
        let name = self.chosen_words(&map, &what.rooms, what.ids.len());
        let with: Vec<u64> = what.ids.iter().map(|id| id.raw()).collect();
        let contents = !self.canvas.select.settings.leave_contents;
        let params = json!({ "rooms": what.rooms, "contents": contents, "with": with, "seen": self.canvas.seen() });
        if let Some(value) = self.edit("battle.copy_rooms", params) {
            let rooms: Vec<u64> = value["rooms"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect();
            if let Some(map) = self.newest() {
                self.canvas.select.select_rooms(&map, &rooms, &crate::app::actions::ids_of(&value, "with"));
            }
            self.acted_edit(trf("Duplicated {name}: the copy is selected.", &[("name", &name)]));
        }
    }

    /// Deletes what a click at `p` (map units) finds: an opening, else a freestanding wall, else the room it is in.
    pub(crate) fn erase_at(&mut self, p: [f64; 2]) {
        let Some(cell) = self.cell_mu() else { return };
        let Some(seen) = self.session.view().0.and_then(rooms::seen) else {
            self.warn(tr("There are no rooms or walls to delete yet."));
            return;
        };
        let (params, said) = match seen.found_at(p, cell / 3.0) {
            Some(Found::Opening(id)) => (json!({ "opening": id }), trf("Deleted opening {id}.", &[("id", &id.to_string())])),
            Some(Found::Wall(id)) => (json!({ "wall": id }), trf("Deleted wall {id}.", &[("id", &id.to_string())])),
            Some(Found::Room(id)) => (json!({ "room": id }), trf("Deleted room {id}.", &[("id", &id.to_string())])),
            None => {
                self.warn(tr("Nothing to delete there: click inside a room, on a freestanding wall or on a door or window."));
                return;
            }
        };
        if self.edit("battle.delete", params.clone()).is_some() {
            if params.get("opening").and_then(Value::as_u64) == self.steps.battle.last {
                self.steps.battle.last = None;
            }
            self.say_edit(said);
        }
    }

    /// Puts a table with its chairs at `p` (map units), on the bar's lattice (`symbol.table_set`).
    pub(crate) fn put_table(&mut self, p: [f64; 2]) {
        let b = &self.steps.battle;
        let mut params = json!({ "x": p[0], "y": p[1], "rotation": if b.upright { 90.0 } else { 0.0 }, "snap": b.snap() });
        if let Some(chairs) = b.chairs {
            params["chairs"] = json!(chairs);
        }
        self.name_worked(&mut params, CoreKind::BattleProps);
        if let Some(value) = self.edit("symbol.table_set", params) {
            let chairs = value["chairs"].as_array().map_or(0, Vec::len) as u64;
            self.say_edit(trn("Put a table with {n} chair.", "Put a table with {n} chairs.", chairs));
        }
    }

    /// Gives the wall a click at `p` (map units) is on the bar's material, or the room it is in the bar's floor, with
    /// the material all round it when the bar says so (`battle.restyle`).
    pub(crate) fn restyle_at(&mut self, p: [f64; 2]) {
        let Some(cell) = self.cell_mu() else { return };
        let Some(seen) = self.session.view().0.and_then(rooms::seen) else {
            self.warn(tr("There are no rooms or walls to change yet."));
            return;
        };
        let b = &self.steps.battle;
        let (floor, material, whole) = (b.floor, b.material, b.whole_room);
        let stuff = tr(MATERIALS.iter().find(|(m, _)| *m == material).map_or("Stone", |(_, n)| n));
        let material = material_param(material);
        let (params, said) = if let Some((w, _)) = seen.wall_near(p, cell / 3.0) {
            // Alike now, it may have become one with the wall in line beside it, which keeps the lower id.
            if let Some(value) = self.edit("battle.restyle", json!({ "wall": w.id, "material": material })) {
                let now = value["restyled"][0].as_u64().unwrap_or(w.id);
                let english = if value["changes"]["joined"].as_array().is_some_and(|j| !j.is_empty()) {
                    "It is {material} now, and one with the wall in line with it: wall {id}."
                } else {
                    "Wall {id} is {material} now."
                };
                self.say_edit(trf(english, &[("id", &now.to_string()), ("material", stuff)]));
            }
            return;
        } else if let Some(room) = seen.room_at(p) {
            let name = tr(FLOORS.iter().find(|(f, _)| *f == floor).map_or("Flagstone", |(_, n)| n));
            let mut params = json!({ "room": room, "floor": floor_param(floor) });
            let english = if whole {
                params["material"] = json!(material);
                "Room {id} now: {floor} floor, {material} walls."
            } else {
                "Room {id} now: {floor} floor."
            };
            (params, trf(english, &[("id", &room.to_string()), ("floor", name), ("material", stuff)]))
        } else {
            self.warn(tr("Nothing to change there: click a wall, or inside a room."));
            return;
        };
        if self.edit("battle.restyle", params).is_some() {
            self.say_edit(said);
        }
    }

    /// The Battle tools' context bar: what a room's floor and walls are, a wall's material and whether it blocks, the
    /// opening to put, the lattice, and the Slide buttons. Returns whether a control has the keyboard, and whether
    /// one was given it (`focus`: the bar was just entered).
    pub(crate) fn battle_bar(&mut self, ui: &mut Ui, t: &Tokens, kind: StepsKind, focus: bool) -> (bool, bool) {
        let mut focused = false;
        let mut given = false;
        let mut said = None;
        if kind == StepsKind::Room {
            focused |= self.shape_picker(ui, t, focus);
            given |= focus;
        }
        if matches!(kind, StepsKind::Room | StepsKind::Restyle) {
            let floors = FLOORS.map(|(f, n)| (f, tr(n)));
            bar_label(ui, t, tr("Floor"), controls_width(ui, &floors.map(|(_, name)| name)));
            let (chosen, has) = steps::choices(ui, t, tr("Floor"), tr("floor"), &floors, self.steps.battle.floor, focus && !given);
            given |= focus;
            focused |= has;
            said = chosen.map(|f| self.steps.battle.set_floor(f)).or(said);
            bar_group(ui, labelled(ui, tr("Walls of"), &MATERIALS.map(|(_, name)| tr(name))));
        }
        if matches!(kind, StepsKind::Room | StepsKind::BattleWall | StepsKind::Restyle) {
            let materials = MATERIALS.map(|(m, n)| (m, tr(n)));
            bar_label(ui, t, tr("Walls of"), controls_width(ui, &materials.map(|(_, name)| name)));
            let (chosen, has) = steps::choices(ui, t, tr("Walls of"), tr("walls of"), &materials, self.steps.battle.material, focus && !given);
            given |= focus;
            focused |= has;
            said = chosen.map(|m| self.steps.battle.set_material(m)).or(said);
        }
        if kind == StepsKind::Restyle {
            let r = ui.checkbox(&mut self.steps.battle.whole_room, tr("All walls of a room with its floor"));
            focused |= r.has_focus();
            if r.changed() {
                let on = self.steps.battle.whole_room;
                said = Some(tr(if on { "A room gets the chosen walls all round with its floor." } else { "A room gets the chosen floor only." }).to_owned());
            }
        }
        if kind == StepsKind::BattleWall {
            let mut blocks = !self.steps.battle.open_wall;
            let r = ui.checkbox(&mut blocks, tr("Blocks sight and movement"));
            focused |= r.has_focus();
            if r.changed() {
                self.steps.battle.open_wall = !blocks;
                said = Some(tr(if blocks { "The wall blocks sight and movement." } else { "The wall lets sight and movement through." }).to_owned());
            }
        }
        if kind == StepsKind::Table {
            let counts = CHAIRS.map(|(n, name)| (n, tr(name)));
            bar_label(ui, t, tr("Chairs"), controls_width(ui, &counts.map(|(_, name)| name)));
            let (chosen, has) = steps::choices(ui, t, tr("Chairs"), tr("chairs"), &counts, self.steps.battle.chairs, focus && !given);
            given |= focus;
            focused |= has;
            said = chosen.map(|n| self.steps.battle.set_chairs(n)).or(said);
            let ways = WAYS.map(|(up, name)| (up, tr(name)));
            bar_group(ui, labelled(ui, tr("Table stands"), &ways.map(|(_, name)| name)));
            bar_label(ui, t, tr("Table stands"), controls_width(ui, &ways.map(|(_, name)| name)));
            let (chosen, has) = steps::choices(ui, t, tr("Table stands"), tr("table stands"), &ways, self.steps.battle.upright, false);
            focused |= has;
            said = chosen.map(|up| self.steps.battle.set_upright(up)).or(said);
        }
        if matches!(kind, StepsKind::Cave | StepsKind::Tunnel) {
            let mut pick = |ui: &mut Ui, group: &'static str, what: &'static str, all: &[(u32, &str)], now: u32, focus: bool| {
                let (chosen, has) = steps::choices(ui, t, tr(group), tr(what), all, now, focus);
                focused |= has;
                chosen
            };
            // A choice of shape keeps the points placed.
            let shapes = [(0, tr("Outline")), (1, tr("Tunnel"))];
            if let Some(tunnel) = pick(ui, "Shape", "shape", &shapes, u32::from(kind == StepsKind::Tunnel), focus) {
                self.steps.active = Some(if tunnel == 1 { StepsKind::Tunnel } else { StepsKind::Cave });
                said = Some(tr(if tunnel == 1 { "Digs along a line." } else { "Digs round an outline." }).to_owned());
            }
            given |= focus;
            if kind == StepsKind::Tunnel {
                let widths = [(1, "1"), (2, "2"), (3, "3"), (4, "4")];
                bar_group(ui, controls_width(ui, &widths.map(|(_, name)| name)));
                if let Some(n) = pick(ui, "Cells wide", "cells wide", &widths, self.steps.battle.cave.width, false) {
                    self.steps.battle.cave.width = n;
                    said = Some(trf(if n == 1 { "The tunnel is 1 cell wide." } else { "The tunnel is {n} cells wide." }, &[("n", &n.to_string())]));
                }
            }
            bar_group(ui, controls_width(ui, &EDGES.map(|(_, name)| tr(name))));
            if let Some(n) = pick(ui, "Edge", "edge", &EDGES.map(|(n, name)| (n, tr(name))), self.steps.battle.cave.rough, false) {
                self.steps.battle.cave.rough = n;
                said = Some(trf("Edge: {edge}.", &[("edge", tr(EDGES.iter().find(|(x, _)| *x == n).map_or("", |(_, name)| name)))]));
            }
            let ways = [(0, tr("Dig")), (1, tr("Fill in"))];
            bar_group(ui, controls_width(ui, &ways.map(|(_, name)| name)));
            if let Some(n) = pick(ui, "Rock", "rock", &ways, u32::from(self.steps.battle.cave.fill), false) {
                self.steps.battle.cave.fill = n == 1;
                said = Some(tr(if n == 1 { "Puts rock back into caves." } else { "Digs into the rock." }).to_owned());
            }
        }
        if kind == StepsKind::Opening {
            let kinds = KINDS.map(|(k, n)| (k, tr(n)));
            let (chosen, has) = steps::choices(ui, t, tr("Opening"), tr("opening"), &kinds, self.steps.battle.opening, focus && !given);
            given |= focus;
            focused |= has;
            said = chosen.map(|k| self.steps.battle.set_kind(k)).or(said);
            let has = self.steps.battle.last.is_some();
            let back = ui.add_enabled(has, egui::Button::new(tr("Slide back")));
            let on = ui.add_enabled(has, egui::Button::new(tr("Slide on")));
            let turn = ui.add_enabled(has, egui::Button::new(tr("Turn round")));
            focused |= back.has_focus() || on.has_focus() || turn.has_focus();
            if turn.clicked()
                && let Some(id) = self.last_opening()
            {
                self.turn_opening(id);
            }
            if back.clicked() {
                self.slide_opening(false);
            }
            if on.clicked() {
                self.slide_opening(true);
            }
        }
        if matches!(kind, StepsKind::Cut | StepsKind::Split) {
            let materials = MATERIALS.map(|(m, n)| (m, tr(n)));
            bar_label(ui, t, tr("Walls of"), controls_width(ui, &materials.map(|(_, name)| name)));
            let (chosen, has) = steps::choices(ui, t, tr("Walls of"), tr("walls of"), &materials, self.steps.battle.material, focus && !given);
            given |= focus;
            focused |= has;
            if let Some(m) = chosen {
                self.steps.battle.material = m;
                said = Some(trf("Walls of {material}.", &[("material", tr(MATERIALS.iter().find(|(x, _)| *x == m).map_or("", |(_, n)| n)))]));
            }
        }
        if kind == StepsKind::Join && self.steps.battle.joining.is_some() {
            let r = ui.button(tr("Choose again"));
            focused |= r.has_focus();
            if r.clicked() {
                self.steps.battle.joining = None;
                said = Some(tr("No room is chosen.").to_owned());
            }
        }
        if let Some(said) = said {
            self.say(said);
        }
        (focused, given)
    }

    /// Whether the Room or Area tool in hand draws a rectangle or goes corner by corner; a choice is said, and drops the corners placed.
    /// Returns whether one has the keyboard.
    pub(crate) fn shape_picker(&mut self, ui: &mut Ui, t: &Tokens, focus: bool) -> bool {
        let shapes = [(false, tr("Rectangle")), (true, tr("Corners"))];
        let (chosen, focused) = steps::choices(ui, t, tr("Shape"), tr("shape"), &shapes, !self.draws_rect(), focus);
        // Room's floors stay together with the line before them, or begin the next row.
        let line = 6.0 + ui.spacing().item_spacing.x;
        let next = if self.steps.active == Some(StepsKind::Room) { labelled(ui, tr("Floor"), &FLOORS.map(|(_, name)| tr(name))) + line } else { 0.0 };
        if next > ui.available_size_before_wrap().x {
            ui.skip_ahead_auto_ids(1);
            crate::panels::wrap_if_needed(ui, next);
        } else {
            bar_group(ui, 0.0);
        }
        if let Some(corners) = chosen {
            self.set_corners(corners);
        }
        focused
    }

    /// Goes corner by corner from now on, or draws a rectangle, with the Room or Area tool in hand; the corners placed are dropped.
    fn set_corners(&mut self, corners: bool) {
        let b = &mut self.steps.battle;
        if self.steps.active == Some(StepsKind::Area) {
            b.area_corners = corners;
        } else {
            b.room_corners = corners;
        }
        self.steps.points.clear();
        self.say(tr(if corners { "Goes corner by corner." } else { "Draws a rectangle from corner to corner." }));
    }

    /// What the Room, Door or window and Table tools make next, as rows of Properties: the choices of their bar. `None` for another tool;
    /// else whether one has the keyboard.
    pub(crate) fn plan_settings(&mut self, ui: &mut Ui, t: &Tokens, kind: StepsKind) -> Option<bool> {
        let mut focused = false;
        let mut said = None;
        let mut next = self.steps.battle.clone();
        match kind {
            StepsKind::Room => {
                let shapes = [(false, tr("Rectangle")), (true, tr("Corners"))];
                let mut corners = !self.draws_rect();
                focused |= form::row(ui, t, tr("Shape"), |ui, _| form::strip(ui, t, ("Shape", "shape"), None, &shapes, &mut corners, false));
                if corners == self.draws_rect() {
                    self.set_corners(corners);
                }
                let floors = FLOORS.map(|(f, n)| (f, tr(n)));
                focused |= form::row(ui, t, tr("Floor"), |ui, _| form::strip(ui, t, ("Floor", "floor"), None, &floors, &mut next.floor, false));
                let materials = MATERIALS.map(|(m, n)| (m, tr(n)));
                focused |= form::row(ui, t, tr("Walls of"), |ui, _| form::strip(ui, t, ("Walls of", "walls of"), None, &materials, &mut next.material, false));
                if next.floor != self.steps.battle.floor {
                    said = Some(self.steps.battle.set_floor(next.floor));
                }
                if next.material != self.steps.battle.material {
                    said = Some(self.steps.battle.set_material(next.material));
                }
            }
            StepsKind::Opening => {
                let kinds = KINDS.map(|(k, n)| (k, tr(n)));
                focused |= form::row(ui, t, tr("Opening"), |ui, _| form::strip(ui, t, ("Opening", "opening"), None, &kinds, &mut next.opening, false));
                if next.opening != self.steps.battle.opening {
                    said = Some(self.steps.battle.set_kind(next.opening));
                }
            }
            StepsKind::Table => {
                let counts = CHAIRS.map(|(n, name)| (n, tr(name)));
                focused |= form::row(ui, t, tr("Chairs"), |ui, _| form::strip(ui, t, ("Chairs", "chairs"), None, &counts, &mut next.chairs, false));
                let ways = WAYS.map(|(up, name)| (up, tr(name)));
                focused |=
                    form::row(ui, t, tr("Table stands"), |ui, _| form::strip(ui, t, ("Table stands", "table stands"), None, &ways, &mut next.upright, false));
                if next.chairs != self.steps.battle.chairs {
                    said = Some(self.steps.battle.set_chairs(next.chairs));
                }
                if next.upright != self.steps.battle.upright {
                    said = Some(self.steps.battle.set_upright(next.upright));
                }
            }
            _ => return None,
        }
        if let Some(said) = said {
            self.say(said);
        }
        Some(focused)
    }

    /// The shape Room or Area draws now, as Properties tells it.
    pub(crate) fn shape_now(&self) -> (&'static str, String) {
        (tr("Shape"), tr(if self.draws_rect() { "Rectangle" } else { "Corners" }).to_owned())
    }

    /// What the bar of the Battle map's tool `kind` has chosen, by a heading, for Properties; `None` for one with nothing to choose.
    pub(crate) fn battle_choices(&self, kind: StepsKind) -> Option<(&'static str, Vec<(&'static str, String)>)> {
        fn of<T: Copy + PartialEq>(all: &[(T, &'static str)], now: T) -> String {
            named(all, now).to_owned()
        }
        let b = &self.steps.battle;
        let on = crate::panels::properties::on_off;
        let (floor, walls) = ((tr("Floor"), of(&FLOORS, b.floor)), (tr("Walls of"), of(&MATERIALS, b.material)));
        Some(match kind {
            StepsKind::Room => (tr("New rooms"), vec![self.shape_now(), floor, walls]),
            StepsKind::Cut | StepsKind::Split => (tr("New walls"), vec![walls]),
            StepsKind::BattleWall => (tr("New walls"), vec![walls, (tr("Blocks sight and movement"), on(!b.open_wall))]),
            StepsKind::Restyle => (tr("What it gives"), vec![floor, walls, (tr("All walls of a room with its floor"), on(b.whole_room))]),
            StepsKind::Opening => (tr("New openings"), vec![(tr("Opening"), of(&KINDS, b.opening))]),
            StepsKind::Table => {
                let chairs = b.chairs.map_or_else(|| tr("By chance").to_owned(), |n| n.to_string());
                (tr("New tables"), vec![(tr("Chairs"), chairs), (tr("Table stands"), tr(if b.upright { "Up and down" } else { "Across" }).to_owned())])
            }
            StepsKind::Cave | StepsKind::Tunnel => {
                let tunnel = kind == StepsKind::Tunnel;
                let mut values = vec![(tr("Shape"), tr(if tunnel { "Tunnel" } else { "Outline" }).to_owned())];
                if tunnel {
                    values.push((tr("Cells wide"), b.cave.width.to_string()));
                }
                values.push((tr("Edge"), of(&EDGES, b.cave.rough)));
                values.push((tr("Rock"), tr(if b.cave.fill { "Fill in" } else { "Dig" }).to_owned()));
                (tr("New caves"), values)
            }
            _ => return None,
        })
    }

    /// Whether Properties shows what covers the map's ground: on a Battle map's Ground tab.
    pub(crate) fn has_battle_ground(&self) -> bool {
        self.active_core() == Some(CoreKind::BattleGround)
    }

    /// What a Battle map lies on: the look's stone (D263 6a), grass (D338) or nothing, a `map.set_ground` step, said. `focus` gives it the
    /// keyboard. Whether it has it.
    pub(crate) fn battle_ground(&mut self, ui: &mut Ui, focus: bool) -> bool {
        use fantasymapcraft_doc::GroundCover;
        let lies = self.session.view().0.and_then(|m| m.settings().ground);
        let covers = [(Some(GroundCover::Stone), tr("Rock")), (Some(GroundCover::Grass), tr("Grass")), (None, tr("Nothing"))];
        let about = tr("Under everything drawn. Ground you erase shows it again.");
        let mut chosen = lies;
        let t = crate::theme::Tokens::get(ui.ctx());
        let has = form::strip(ui, &t, ("Lies on", "lies on"), Some(about), &covers, &mut chosen, focus);
        let (cover, said) = match chosen {
            Some(GroundCover::Stone) => ("stone", tr("The map lies on rock.")),
            Some(GroundCover::Grass) => ("grass", tr("The map lies on grass.")),
            None => ("bare", tr("The map lies on nothing.")),
        };
        if chosen != lies && self.edit("map.set_ground", json!({ "cover": cover })).is_some() {
            self.say_edit(said);
        }
        has
    }
}
