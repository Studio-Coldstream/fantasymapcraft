//! Rooms of a Battle map as things of their own (D334): what they are called, why one cannot be selected, how they are shown while they
//! are moved, and the handles that move the walls of one.
//!
//! - **What a click takes** is a room ([`super::select`]); again on a wall of it, that wall; a wall that stands on its own at once.
//! - **A move** shows the room where it would go, as `battle.move_rooms` would leave it (`tools::room_carry::shown`), and what stands in
//!   it with it. Where it cannot go it is drawn dotted, with why beside it.
//! - **The handles** of one room stand on the box round it, along its walls: a side's moves the walls on that side, a corner's those on
//!   both. They go by the grid's steps. By keyboard Properties has the room's width and height.
//!
//! Everything is kept by the plan's ids; `battle.move_rooms`, `battle.copy_rooms`, `battle.resize_room` and `battle.delete` do the work.

use std::collections::BTreeSet;

use egui::{CursorIcon, Pos2, Rect, Sense, Ui, UiBuilder};
use fantasymapcraft_base::{Explain, Message, ObjectId};
use fantasymapcraft_doc::{CoreKind, FloorKind, Map, Payload, WallMaterial};
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_tools::interact::overlay::{Handle, HandleId, HandleKind, HandleState, Overlay, Shape, Style, Tag};
use fantasymapcraft_tools::room_carry::{Going, Shown, shown};
use fantasymapcraft_tools::rooms;

use super::overlay::{self, OnScreen};
use super::steps::{Snapper, size_words};
use crate::i18n::{message, tr, trf};

/// A box's upper left and lower right corner, in map units.
pub type Corners = [[f64; 2]; 2];

/// How long a side of the box is on screen, in points, for a handle of its own between those of its corners.
const SIDE_PT: f64 = 3.0 * overlay::HIT_PX as f64;

/// The handles, clockwise from the upper left: which side of the box each moves, across and down (-1 the lower, 1 the higher).
const HANDLES: [[i8; 2]; 8] = [[-1, -1], [0, -1], [1, -1], [1, 0], [1, 1], [0, 1], [-1, 1], [-1, 0]];

/// Whether object `id` is a plan with rooms, which are selected in place of it.
pub(super) fn has_rooms(map: &Map, id: ObjectId) -> bool {
    matches!(map.object(id).map(|o| o.payload()), Some(Payload::WallPlan(p)) if !p.rooms.is_empty())
}

/// The cells of a map unit.
fn per_mu(map: &Map) -> f64 {
    fantasymapcraft_base::QUANTA_PER_MU as f64 / map.cell_side() as f64
}

/// What a floor is called.
pub(crate) fn floor_word(floor: FloorKind) -> &'static str {
    match floor {
        FloorKind::Flagstone => tr("flagstone"),
        FloorKind::Planks => tr("planks"),
        FloorKind::Dirt => tr("earth"),
        FloorKind::Grass => tr("grass"),
    }
}

/// A room as said and shown: "Room, flagstone, 4 by 3 cells".
pub(crate) fn room_label(map: &Map, id: u64) -> String {
    room_label_in(map, &rooms::seen(map).unwrap_or_default(), id)
}

/// [`room_label`], of the plan as `view` sees it.
pub(crate) fn room_label_in(map: &Map, view: &rooms::Seen, id: u64) -> String {
    let floor = rooms::plan_of(map).and_then(|p| p.rooms.iter().find(|r| r.id == id)).map(|r| r.floor);
    let size = view.room_box(id);
    match floor.zip(size) {
        Some((floor, size)) => trf("Room, {floor}, {size}", &[("floor", floor_word(floor)), ("size", &size_of(map, view, id, size))]),
        None => trf("room {id}", &[("id", &id.to_string())]),
    }
}

/// Whether room `id` fills the box round it.
fn is_box(view: &rooms::Seen, id: u64) -> bool {
    let Some([lo, hi]) = view.room_box(id) else { return true };
    let on = |k: usize, a: &[f64; 2], b: &[f64; 2]| a[k] == b[k] && (a[k] == lo[k] || a[k] == hi[k]);
    view.rooms.iter().find(|(r, _)| *r == id).is_none_or(|(_, walls)| walls.iter().all(|(a, b)| on(0, a, b) || on(1, a, b)))
}

/// How large room `id` is with the box `b` round it: of one that does not fill its box, overall.
fn size_of(map: &Map, view: &rooms::Seen, id: u64, b: Corners) -> String {
    let size = size_words(cells(map, b));
    if is_box(view, id) { size } else { trf("{size} overall", &[("size", &size)]) }
}

/// How many cells the box `b` (map units) is across and down.
pub(crate) fn cells(map: &Map, [a, b]: Corners) -> [f64; 2] {
    [(b[0] - a[0]).abs() * per_mu(map), (b[1] - a[1]).abs() * per_mu(map)]
}

/// A wall as said and shown: "Wall, stone, 4 cells long".
pub(crate) fn wall_label(map: &Map, id: u64) -> String {
    let stored = rooms::plan_of(map).and_then(|p| p.walls.iter().find(|w| w.id == id));
    let long = rooms::seen(map).and_then(|s| s.walls.iter().find(|w| w.id == id).map(|w| w.length()));
    let Some((wall, long)) = stored.zip(long) else { return trf("wall {id}", &[("id", &id.to_string())]) };
    let of = match wall.material {
        WallMaterial::Stone => tr("stone"),
        WallMaterial::Timber => tr("timber"),
    };
    let n = super::steps::in_cells(long * per_mu(map));
    trf(if n == "1" { "Wall, {material}, {n} cell long" } else { "Wall, {material}, {n} cells long" }, &[("material", of), ("n", &n)])
}

/// `rooms` together: the one by [`room_label`], several by how many.
pub(crate) fn rooms_label(map: &Map, rooms: &[u64]) -> String {
    match rooms {
        [one] => room_label(map, *one),
        several => message(&Message::plural("{n} room", "{n} rooms", several.len() as u64)),
    }
}

/// Why the rooms and walls of plan object `plan` cannot be selected or edited now, if they cannot.
pub(crate) fn plan_blocked(map: &Map, plan: ObjectId) -> Option<&'static str> {
    let at = super::select::places(map, &BTreeSet::from([plan]));
    let ours = rooms::plan_object(map) == Some(plan);
    let (Some(object), Some((core, node)), true) = (map.object(plan), at.get(&plan), ours) else {
        return Some(tr("it is no longer on the map"));
    };
    if object.locked() || core.is_locked(node.id) {
        Some(tr("its layer was locked"))
    } else if !super::select::shown(core, node) {
        Some(tr("its layer was hidden"))
    } else {
        None
    }
}

/// [`plan_blocked`], or that room (`room`) or wall `id` is gone.
pub(crate) fn part_blocked(map: &Map, plan: ObjectId, room: bool, id: u64) -> Option<&'static str> {
    let there = rooms::plan_of(map).is_some_and(|p| if room { p.rooms.iter().any(|r| r.id == id) } else { p.walls.iter().any(|w| w.id == id) });
    if there { plan_blocked(map, plan) } else { Some(tr("it is no longer on the map")) }
}

/// The core layers whose tab a room is of: its floor's and its walls'.
pub(super) fn of_rooms(core: CoreKind) -> bool {
    matches!(core, CoreKind::BattleFloors | CoreKind::BattleWalls)
}

/// What rooms would be somewhere else, worked out once for each place.
#[derive(Default)]
pub(super) struct Tried {
    key: Option<(u64, Vec<u64>, Going, bool)>,
    found: Option<Result<Shown, String>>,
}

impl Tried {
    /// Why the last place asked for was refused.
    pub(super) fn refused(&self) -> Option<&str> {
        self.found.as_ref()?.as_ref().err().map(String::as_str)
    }

    /// What moving or resizing `rooms` would make of them, or why it is refused. `generation` is of what is selected and the map under
    /// it, `contents` whether what stands in them goes along.
    pub(super) fn at(&mut self, map: &Map, generation: u64, rooms: &[u64], to: Going, contents: bool) -> &Result<Shown, String> {
        if !self.key.as_ref().is_some_and(|(g, r, t, c)| *g == generation && r == rooms && *t == to && *c == contents) {
            self.found = None;
            self.key = Some((generation, rooms.to_vec(), to, contents));
        }
        self.found.get_or_insert_with(|| shown(map, rooms, to, contents).map_err(|e| crate::i18n::message_about(&e.message(), map)))
    }
}

/// The shapes that show the rooms marked by `marks`, `by` quanta away, in `style`.
pub(super) fn shapes<'a>(marks: impl IntoIterator<Item = &'a std::sync::Arc<fantasymapcraft_geom::MultiPolygon>>, by: GridPoint, style: Style) -> Vec<Shape> {
    let at = |p: &GridPoint| GridPoint::new(p.x.saturating_add(by.x), p.y.saturating_add(by.y));
    marks.into_iter().flat_map(|m| m.rings()).map(|r| Shape { ring: r.points().iter().map(at).collect(), closed: true, style }).collect()
}

/// A drag of a handle under way: which, where it was pressed and where it is (map units).
#[derive(Clone, Copy, Debug)]
struct Drag {
    handle: usize,
    from: [f64; 2],
    to: [f64; 2],
}

/// The handles of the one room selected.
#[derive(Default)]
pub struct RoomBox {
    /// The room, its plan and the box round it.
    room: Option<(ObjectId, u64, Corners)>,
    key: Option<(u64, u64)>,
    snapper: Option<Snapper>,
    drag: Option<Drag>,
    /// A size being set in Properties, shown here and sent by it.
    pub(crate) asked: Option<Corners>,
    hovered: Option<usize>,
    /// The handles drawn last frame: which, and where they are taken hold of.
    last: Vec<(usize, Rect)>,
    tried: Tried,
    readout: Option<String>,
}

impl RoomBox {
    /// The room with handles this frame: `room`, of plan `plan`, `None` where there is none. A drag of another is dropped, said.
    pub(super) fn update(&mut self, map: &Map, room: Option<(ObjectId, u64)>, key: (u64, u64), snapper: Option<Snapper>) -> Option<String> {
        self.snapper = snapper;
        if self.key != Some(key) || self.room.map(|(p, r, _)| (p, r)) != room {
            self.room = room.and_then(|(plan, room)| Some((plan, room, rooms::seen(map)?.room_box(room)?)));
            self.key = Some(key);
            (self.hovered, self.asked) = (None, None);
            if self.drag.take().is_some() {
                return Some(tr("Resize cancelled: the selection or the map changed.").to_owned());
            }
        }
        None
    }

    pub(super) fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Whether another size of the room is shown, with a tag of its own.
    pub(super) fn sizing(&self) -> bool {
        self.dragging() || self.asked.is_some()
    }

    /// The size under way, as shown (tests).
    pub fn readout(&self) -> Option<&str> {
        self.readout.as_deref()
    }

    /// Where the handles were drawn, on screen (tests).
    pub fn handles(&self) -> Vec<Pos2> {
        self.last.iter().map(|(_, r)| r.center()).collect()
    }

    /// Escape: a drag under way goes; what it says.
    pub(super) fn cancel(&mut self) -> Option<String> {
        self.drag.take().map(|_| tr("Resize cancelled: the room stays as it was.").to_owned())
    }

    /// The box as the drag under way has it.
    fn now(&self) -> Option<Corners> {
        let (_, _, [mut lo, mut hi]) = self.room?;
        let Some(d) = self.drag else { return self.asked.or(Some([lo, hi])) };
        let moves = HANDLES[d.handle];
        // A side goes to the grid, wherever on it the pointer took hold.
        let step = self.snapper.map_or(0.0, |s| s.step());
        for k in 0..2 {
            let by = d.to[k] - d.from[k];
            let at = |v: f64| {
                let mut p = [0.0; 2];
                p[k] = v + by;
                self.snapper.map_or(v + by, |s| s.at(p)[k])
            };
            if moves[k] < 0 {
                lo[k] = at(lo[k]).min(hi[k] - step);
            } else if moves[k] > 0 {
                hi[k] = at(hi[k]).max(lo[k] + step);
            }
        }
        Some([lo, hi])
    }

    /// Where the handles stand on `on`: those of the corners stand off a small room, so that it can be pressed between them, and the sides
    /// have theirs where there is room.
    fn places(&self, on: &OnScreen) -> Vec<(usize, [f64; 2])> {
        let Some([lo, hi]) = self.now() else { return Vec::new() };
        let long = [0, 1].map(|k| (hi[k] - lo[k]) * on.scale);
        let off = long.map(|side| super::transform::clear_of(side) / on.scale);
        let place = |(i, m): (usize, &[i8; 2])| {
            // A side's handle needs its own side long enough.
            if m[0] == 0 && long[0] < SIDE_PT || m[1] == 0 && long[1] < SIDE_PT {
                return None;
            }
            let at = |k: usize| match m[k] {
                0 => f64::midpoint(lo[k], hi[k]),
                n if n < 0 => lo[k] - off[k],
                _ => hi[k] + off[k],
            };
            Some((i, [at(0), at(1)]))
        };
        HANDLES.iter().enumerate().filter_map(place).collect()
    }

    fn drawn(&self, on: &OnScreen) -> Vec<Handle> {
        let Some((object, ..)) = self.room else { return Vec::new() };
        let held = self.drag.map(|d| d.handle);
        let state = |i: usize| match () {
            () if held == Some(i) => HandleState::Pressed,
            () if self.hovered == Some(i) => HandleState::Hover,
            () => HandleState::Idle,
        };
        let one = |(i, at): (usize, [f64; 2])| {
            let kind = if HANDLES[i].contains(&0) { HandleKind::Side } else { HandleKind::Corner };
            Some(Handle { id: HandleId { object, index: i as u32 }, at: super::transform::grid(at)?, kind, state: state(i) })
        };
        self.places(on).into_iter().filter_map(one).collect()
    }

    /// The pointer on the handles, before Select's own: whether it was used, and the room and its new box when a drag ends that changes it.
    pub(super) fn pointer(&mut self, ui: &Ui, response: &egui::Response, on: &OnScreen) -> (bool, Option<(u64, Corners)>) {
        let Some((_, room, was)) = self.room else { return (false, None) };
        let idle = Overlay { handles: self.drawn(on), ..Overlay::default() };
        let at = |pos: Pos2| match overlay::hit(&idle, on, pos) {
            Some(overlay::Hit::Handle(h)) => usize::try_from(h.index).ok(),
            _ => None,
        };
        if self.drag.is_none() && !response.dragged() {
            self.hovered = response.hover_pos().and_then(at);
        }
        if response.drag_started_by(egui::PointerButton::Primary)
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
            && let Some(handle) = at(origin)
        {
            self.drag = Some(Drag { handle, from: on.map(origin), to: on.map(origin) });
        }
        let mut done = None;
        let used = self.drag.is_some();
        if let Some(d) = &mut self.drag
            && let Some(pos) = response.interact_pointer_pos()
        {
            d.to = on.map(pos);
        }
        if used && response.drag_stopped() {
            done = self.now().filter(|now| *now != was).map(|now| (room, now));
            self.drag = None;
        }
        if let Some(i) = self.drag.map(|d| d.handle).or(self.hovered) {
            ui.ctx().set_cursor_icon(match HANDLES[i] {
                [0, _] => CursorIcon::ResizeVertical,
                [_, 0] => CursorIcon::ResizeHorizontal,
                [a, b] if a == b => CursorIcon::ResizeNwSe,
                _ => CursorIcon::ResizeNeSw,
            });
        }
        (used, done)
    }

    /// The handles, and the room as a drag of one would leave it, with its size or why it cannot be so.
    pub(super) fn overlay(&mut self, map: &Map, on: &OnScreen) -> Option<Overlay> {
        let o = self.shown(map, on);
        let hit = |h: &Handle| Some((usize::try_from(h.id.index).ok()?, overlay::handle_hit_rect(on, h)));
        self.last = o.iter().flat_map(|o| &o.handles).filter_map(hit).collect();
        o
    }

    fn shown(&mut self, map: &Map, on: &OnScreen) -> Option<Overlay> {
        self.readout = None;
        let (_, room, was) = self.room?;
        let mut o = Overlay { handles: self.drawn(on), ..Overlay::default() };
        // The box itself, where the room does not fill it: its handles are on something then.
        if let Some([a, b]) = self.now().filter(|_| !rooms::seen(map).is_none_or(|view| is_box(&view, room))) {
            let ring = [a, [b[0], a[1]], b, [a[0], b[1]]].into_iter().filter_map(super::transform::grid).collect();
            o.shapes.push(Shape { ring, closed: true, style: Style::Thin });
        }
        let Some(now) = self.now().filter(|now| *now != was) else { return Some(o) };
        let generation = self.key.map_or(0, |(g, _)| g);
        let mut warns = false;
        let text = match self.tried.at(map, generation, &[room], Going::Box(now), false) {
            Ok(shown) => {
                o.shapes.extend(shapes(&shown.mark, GridPoint::new(0, 0), Style::Marquee));
                size_of(map, &rooms::seen(map).unwrap_or_default(), room, now)
            }
            Err(why) => {
                let [a, b] = now;
                let ring = [a, [b[0], a[1]], b, [a[0], b[1]]].into_iter().filter_map(super::transform::grid).collect();
                o.shapes.push(Shape { ring, closed: true, style: Style::LeftOut });
                warns = true;
                why.clone()
            }
        };
        if let Some(anchor) = super::transform::grid(self.drag.map_or(now[1], |d| d.to)) {
            let words = Message::new("{what}").with("what", text.clone());
            o.tags.push(if warns { Tag::warning(anchor, words) } else { Tag::at(anchor, words) });
        }
        self.readout = Some(text);
        Some(o)
    }

    /// The handles as AccessKit nodes under the canvas, drawn things that promise no action.
    pub(super) fn nodes(&self, ui: &mut Ui, canvas: &egui::Response, rect: Rect) {
        if self.room.is_none() || self.last.is_empty() {
            return;
        }
        let group = ui.new_child(UiBuilder::new().id_salt("room handles").max_rect(rect).accessibility_parent(canvas.id));
        ui.ctx().accesskit_node_builder(group.unique_id(), |b| {
            b.set_role(egui::accesskit::Role::Group);
            b.set_label(tr("Handles of the room's walls"));
        });
        for (n, (i, hit)) in self.last.iter().enumerate() {
            let id = canvas.id.with(("room handle", i));
            let name = match HANDLES[*i] {
                [-1, -1] => tr("Upper left corner"),
                [0, -1] => tr("Upper side"),
                [1, -1] => tr("Upper right corner"),
                [1, 0] => tr("Right side"),
                [1, 1] => tr("Lower right corner"),
                [0, _] => tr("Lower side"),
                [_, 0] => tr("Left side"),
                _ => tr("Lower left corner"),
            };
            let r = group.interact(hit.intersect(rect), id, Sense::hover());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::GraphicsObject, true, name));
            ui.ctx().accesskit_node_builder(id, |b| {
                b.set_description(tr("Drag to move the walls on this side. Properties has the room's width and height."));
                b.set_position_in_set(n + 1);
                b.set_size_of_set(self.last.len());
            });
        }
    }
}
