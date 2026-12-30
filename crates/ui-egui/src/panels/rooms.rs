//! What Properties shows of rooms of a Battle map, and of one wall of it (D334): how large a room is, its floor and its walls, whether what
//! stands in it goes with it, and what is done with it. Each choice is one command and one undo step.

use egui::Ui;
use fantasymapcraft_doc::{FloorKind, Map, WallMaterial};
use fantasymapcraft_tools::rooms;
use fantasymapcraft_tools::rooms::{Floor, Material};
use serde_json::json;

use super::form::{self, Act, Folds};
use super::properties::{About, Where};
use crate::app::battle::{FLOORS, MATERIALS, floor_param, material_param};
use crate::app::{Editor, Focus};
use crate::canvas::rooms::{Corners, cells, rooms_label, wall_label};
use crate::canvas::steps::{StepsKind, in_cells};
use crate::i18n::{message, tr, trf, trn};
use crate::theme::Tokens;

/// What is told of the rooms Properties is about, worked out once for each.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Told {
    of: Option<(u64, Vec<u64>)>,
    openings: usize,
    things: usize,
}

fn floor_of(floor: FloorKind) -> Floor {
    match floor {
        FloorKind::Flagstone => Floor::Flagstone,
        FloorKind::Planks => Floor::Planks,
        FloorKind::Dirt => Floor::Dirt,
        FloorKind::Grass => Floor::Grass,
    }
}

fn material_of(material: WallMaterial) -> Material {
    match material {
        WallMaterial::Stone => Material::Stone,
        WallMaterial::Timber => Material::Timber,
    }
}

/// What all of `each` are, when they are alike.
fn alike<T: PartialEq + Copy>(mut each: impl Iterator<Item = T>) -> Option<T> {
    let first = each.next()?;
    each.all(|e| e == first).then_some(first)
}

fn counted(one: &'static str, many: &'static str, n: usize) -> String {
    message(&fantasymapcraft_base::Message::plural(one, many, n as u64))
}

impl Editor {
    /// The rooms selected, or the wall, in a few words, as the context bar has them; `None` with neither, or set aside for a tool.
    pub(super) fn rooms_words(&self) -> Option<String> {
        let map = self.session.view().0.filter(|_| !self.sets_selection_aside())?;
        if let Some((_, wall)) = self.canvas.select.wall() {
            return Some(wall_label(map, wall));
        }
        let what = self.canvas.select.chosen();
        match (what.rooms.is_empty(), what.ids.is_empty()) {
            (true, _) => None,
            (false, true) => Some(rooms_label(map, &what.rooms)),
            (false, false) => Some(trn("{n} selected", "{n} selected", self.canvas.select.len() as u64)),
        }
    }

    /// The rooms selected, or the wall, in place of objects: what Properties says of them; `None` with neither, or set aside for a tool.
    pub(super) fn about_rooms(&mut self) -> Option<About> {
        if self.sets_selection_aside() {
            return None;
        }
        let map = self.session.view().0?.clone();
        if let Some((_, wall)) = self.canvas.select.wall() {
            let free = rooms::plan_of(&map).is_some_and(|p| p.walls.iter().any(|w| w.id == wall && w.free));
            let line = if free { tr("Stands on its own · Walls layer") } else { tr("Holds up a room · Escape goes back to it") };
            return Some(About { title: wall_label(&map, wall), line: Some(Where::new(line)), like: false });
        }
        let what = self.canvas.select.chosen();
        if what.rooms.is_empty() {
            return None;
        }
        let told = self.told_of(&map, &what.rooms);
        let mut line = vec![counted("{n} door or window", "{n} doors and windows", told.openings)];
        line.push(counted("{n} thing stands in it", "{n} things stand in it", told.things));
        if !what.ids.is_empty() {
            line.insert(0, counted("and {n} object more", "and {n} objects more", what.ids.len()));
        }
        Some(About { title: rooms_label(&map, &what.rooms), line: Some(Where::new(line.join(" · "))), like: false })
    }

    fn told_of(&mut self, map: &Map, of: &[u64]) -> Told {
        let key = (self.session.view().1.0, of.to_vec());
        if self.props.rooms.of.as_ref() != Some(&key) {
            let plan = rooms::plan_of(map);
            let theirs = |side: Option<u64>| side.is_some_and(|r| of.contains(&r));
            let hosts = |p: &fantasymapcraft_doc::WallPlan, wall: u64| p.walls.iter().any(|w| w.id == wall && (theirs(w.left) || theirs(w.right)));
            let openings = plan.map_or(0, |p| p.openings.iter().filter(|o| hosts(p, o.host)).count());
            let here = fantasymapcraft_tools::room_carry::Going::By([0.0; 2]);
            let things = fantasymapcraft_tools::room_carry::shown(map, of, here, true).map_or(0, |s| s.along.len() + s.locked);
            self.props.rooms = Told { of: Some(key), openings, things };
        }
        self.props.rooms.clone()
    }

    /// Properties for the rooms selected.
    pub(super) fn room_properties(&mut self, ui: &mut Ui, t: &Tokens) {
        let Some(map) = self.session.view().0.cloned() else { return };
        let what = self.canvas.select.chosen();
        let Some(plan) = rooms::plan_of(&map) else { return };
        let mut has = false;
        let of = |r: Option<u64>| r.is_some_and(|r| what.rooms.contains(&r));
        let floor = alike(plan.rooms.iter().filter(|r| what.rooms.contains(&r.id)).map(|r| r.floor)).map(floor_of);
        let material = alike(plan.walls.iter().filter(|w| of(w.left) || of(w.right)).map(|w| w.material)).map(material_of);
        let (mut floor_now, mut material_now) = (floor, material);
        let floors = FLOORS.map(|(f, n)| (Some(f), tr(n)));
        let materials = MATERIALS.map(|(m, n)| (Some(m), tr(n)));
        form::section(ui, t, ("shape", tr("Floor and walls")), Folds::Open, None, |ui| {
            has |= form::row(ui, t, tr("Floor"), |ui, _| form::strip(ui, t, ("Floor", "floor"), None, &floors, &mut floor_now, false));
            let about = Some("All the walls round it, those it shares with other rooms too.");
            has |= form::row(ui, t, tr("Walls"), |ui, _| form::strip(ui, t, ("Walls", "walls"), about, &materials, &mut material_now, false));
        });
        if let ([room], true) = (what.rooms.as_slice(), what.ids.is_empty()) {
            has |= self.room_size(ui, t, &map, *room);
        }
        let several = what.rooms.len() > 1;
        form::section(ui, t, ("contents", tr("What stands in it")), Folds::Open, None, |ui| {
            let mut along = !self.canvas.select.settings.leave_contents;
            let words = tr("Goes along when it is moved or copied");
            let r = ui.checkbox(&mut along, words).on_hover_text(tr("Props, areas on the floor and notes. What is locked stays."));
            has |= r.has_focus();
            if r.changed() {
                self.canvas.select.settings.leave_contents = !along;
                self.say(if along { tr("What stands in a room goes along with it.") } else { tr("What stands in a room stays where it is.") });
            }
        });
        let mut acts = vec![(Act::new(tr("Duplicate")).keys("edit.duplicate"), RoomAct::Copy)];
        if !several {
            acts.push((Act::new(tr("Join with another room…")).about(tr("Makes one room of it and another that shares a wall with it.")), RoomAct::Join));
            acts.push((Act::new(tr("Cut a shape out…")).about(tr("Takes a shape out of it.")), RoomAct::Cut));
            acts.push((Act::new(tr("Split in two…")).about(tr("Divides it in two along a line.")), RoomAct::Split));
        }
        acts.push((Act::new(tr("Select all rooms")).keys("edit.select_like"), RoomAct::All));
        let (acts, does): (Vec<Act<'_>>, Vec<RoomAct>) = acts.into_iter().unzip();
        let n = self.canvas.select.len();
        let delete = if n == 1 { tr("Delete").to_owned() } else { trn("Delete {n}", "Delete {n}", n as u64) };
        let delete = Act { ink: Some(t.danger), ..Act::new(delete).keys("edit.delete") };
        let mut act = None;
        form::section(ui, t, ("actions", tr("Actions")), Folds::Never, None, |ui| {
            let (pressed, focused) = form::buttons(ui, &self.keys, &acts);
            ui.add_space(form::GAP);
            let (gone, last) = form::whole(ui, &self.keys, &delete);
            has |= focused || last;
            act = pressed.and_then(|i| does.get(i).copied()).or(gone.then_some(RoomAct::Delete));
        });
        if has {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        // What goes for a whole layer comes last, past what is selected.
        self.properties_node_size(ui, t);
        if let Some(act) = act {
            self.do_with_room(act);
        } else if floor_now != floor || material_now != material {
            let mut params = json!({ "rooms": what.rooms });
            if let Some(floor) = floor_now.filter(|_| floor_now != floor) {
                params["floor"] = json!(floor_param(floor));
            }
            if let Some(material) = material_now.filter(|_| material_now != material) {
                params["material"] = json!(material_param(material));
            }
            if self.edit("battle.restyle", params).is_some()
                && let Some(map) = self.newest()
            {
                self.acted_edit(trf("Now {name}.", &[("name", &rooms_label(&map, &what.rooms))]));
            }
        }
    }

    /// How wide and high room `id` is, in cells: typed, stepped or dragged, its upper left corner staying where it is.
    fn room_size(&mut self, ui: &mut Ui, t: &Tokens, map: &Map, id: u64) -> bool {
        let Some([a, b]) = rooms::seen(map).and_then(|s| s.room_box(id)) else { return false };
        let had = cells(map, [a, b]);
        let step = self.snapper().map_or(1.0, |s| cells(map, [[0.0; 2], [s.step(); 2]])[0]);
        let mut size = self.props.room_size.filter(|(of, _)| *of == id).map_or(had, |(_, size)| size);
        let (mut has, mut done, mut dragged) = (false, false, false);
        let told = |v: f64| counted_cells(v);
        // As far as the page is long.
        let e = map.meta().extent;
        let side = map.cell_side().max(1) as f64;
        let most = ((e.max().x - e.min().x).max(e.max().y - e.min().y) as f64 / side).ceil();
        form::section(ui, t, ("size", tr("Size")), Folds::Open, None, |ui| {
            for (k, name) in [(0, tr("Width")), (1, tr("Height"))] {
                let amount = form::Amount {
                    name,
                    about: tr("In cells, along the middle of its walls. Its upper left corner stays where it is."),
                    range: step..=most.max(had[k]),
                    step: Some(step),
                    shown: &in_cells,
                    told: &told,
                    unit: tr("cells"),
                    mixed: false,
                    enabled: true,
                };
                let scope = ui.make_persistent_id(("room-size", id, k));
                let r = ui
                    .scope_builder(egui::UiBuilder::new().scope_id(scope), |ui| {
                        form::row(ui, t, name, |ui, _| {
                            let room = form::Room::of(ui);
                            form::amount(ui, t, &amount, room, &mut size[k]).response
                        })
                    })
                    .inner;
                has |= r.has_focus();
                dragged |= r.dragged();
                done |= r.drag_stopped() || r.changed() && !r.dragged();
            }
        });
        // A drag's Escape is the size's alone: the canvas would clear the selection by it.
        if (dragged || done) && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            ui.ctx().stop_dragging();
            self.props.room_size = None;
            self.canvas.room_box.asked = None;
            self.say(tr("The size was put back."));
            return has;
        }
        // To the grid's steps, whatever a slider gives.
        let size = size.map(|v| ((v / step).round() * step).max(step));
        let cell = self.cell_mu().unwrap_or(1.0);
        let to: Corners = [a, [a[0] + size[0] * cell, a[1] + size[1] * cell]];
        self.props.room_size = dragged.then_some((id, size));
        self.canvas.room_box.asked = dragged.then_some(to);
        if done && size != had {
            self.resize_room(id, to);
        }
        has
    }

    /// Properties for wall `id`, selected alone.
    pub(super) fn wall_properties(&mut self, ui: &mut Ui, t: &Tokens, id: u64) {
        let Some(map) = self.session.view().0.cloned() else { return };
        let Some(wall) = rooms::plan_of(&map).and_then(|p| p.walls.iter().find(|w| w.id == id)) else { return };
        let had = material_of(wall.material);
        let mut material = had;
        let materials = MATERIALS.map(|(m, n)| (m, tr(n)));
        let mut has = false;
        form::section(ui, t, ("shape", tr("Wall")), Folds::Open, None, |ui| {
            has |= form::row(ui, t, tr("Built of"), |ui, _| form::strip(ui, t, ("Built of", "wall"), None, &materials, &mut material, false));
        });
        let door = Act::new(tr("Put in a door or window")).about(tr("Takes the tool that puts one in a wall."));
        let delete = Act { ink: Some(t.danger), ..Act::new(tr("Delete")).keys("edit.delete") };
        let (mut put, mut gone) = (false, false);
        form::section(ui, t, ("actions", tr("Actions")), Folds::Never, None, |ui| {
            let (pressed, focused) = form::whole(ui, &self.keys, &door);
            (put, has) = (pressed, has | focused);
            // One of a room's goes only with the room.
            if wall.free {
                ui.add_space(form::GAP);
                let (pressed, focused) = form::whole(ui, &self.keys, &delete);
                (gone, has) = (pressed, has | focused);
            }
        });
        if has {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        self.properties_node_size(ui, t);
        if put {
            self.activate_steps(StepsKind::Opening);
        } else if gone {
            self.delete_wall(id);
        } else if material != had && self.edit("battle.restyle", json!({ "wall": id, "material": material_param(material) })).is_some() {
            // Alike now, it may have become one with the wall in line with it, which keeps the lower id.
            if let Some(map) = self.newest().filter(|m| rooms::plan_of(m).is_some_and(|p| p.walls.iter().any(|w| w.id == id))) {
                self.acted_edit(trf("Now {name}.", &[("name", &wall_label(&map, id))]));
            }
        }
    }

    /// Does `act` with the rooms selected.
    pub(crate) fn do_with_room(&mut self, act: RoomAct) {
        let rooms = self.canvas.select.rooms();
        match act {
            RoomAct::Copy => self.duplicate_selection(),
            RoomAct::Delete => self.delete_selection(),
            RoomAct::All => self.select_like(),
            RoomAct::Join => {
                self.activate_steps(StepsKind::Join);
                if let [room] = rooms.as_slice() {
                    self.join_pick(*room);
                }
            }
            RoomAct::Cut => self.activate_steps(StepsKind::Cut),
            RoomAct::Split => self.activate_steps(StepsKind::Split),
        }
    }
}

/// What is done with a room, from Properties and the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RoomAct {
    Copy,
    Join,
    Cut,
    Split,
    All,
    Delete,
}

fn counted_cells(v: f64) -> String {
    let n = in_cells(v);
    trf(if n == "1" { "{n} cell" } else { "{n} cells" }, &[("n", &n)])
}
