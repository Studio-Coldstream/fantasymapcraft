//! The selection's actions (R5 V2f; the V2 brief C8–C11): rename, lock, duplicate, delete, copy and
//! paste, from the Properties sheet and the keys (F2, Ctrl C, Ctrl V, Ctrl D, Delete). Each runs
//! one registered command (`object.rename`, `object.set_locked`, `object.duplicate`,
//! `object.delete`), so each is one undo step and the CLI and MCP can do the same; none edits the
//! map another way (rule 14).
//!
//! **The clipboard** (C8, N-S-35) is the copied ids with the id of the map they were copied from, and the objects
//! themselves as `object.copy` gives them. In that map a paste duplicates each object as it is at paste time
//! into its own layer, moved by a small offset that grows with each paste of the same copy, selects
//! the copies, and names the objects deleted since the copy, which it skips. Replacing
//! the map (new, open, recover, close) drops the ids; a paste then places the objects as they were copied
//! (`object.paste`): in the middle of the view of another map, beside where they were in the same map opened again.
//! What cannot be copied is left out of the copy and named. Ctrl D selects its
//! copies too, so pressing it again copies the copies. Ctrl C also puts the objects' names on
//! the system clipboard: the desktop sends a Paste for Ctrl V only when it holds text.
//!
//! A locked object is never selected, so Lock locks the selection, which then leaves it; a deletion
//! empties it. Each says what it did in place of the canvas's pruning, which would name the same
//! objects again.
//!
//! **Group** (R5 V3f; Ctrl G, the Layers panel's button and Properties'; E1.3, D54) sends the
//! selected objects `layer.group` takes ([`fantasymapcraft_tools::layer::groupable`], the one list)
//! and names those it left out (painted land, water and marks, fills, junctions, the frame); past
//! the command's limit of objects it sends nothing and says the limit. The
//! command makes one group per core layer they are in, named after the first of them, and keeps
//! each object's id, so the selection stays as it was.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::{Explain, MapId, Message, ObjectId};
use fantasymapcraft_doc::{CoreKind, CoreLayer, LayerId, LayerNode, LineShape, Map, Payload};
use fantasymapcraft_engine::Admission;
use fantasymapcraft_tools::copy_paste::UNJOINED;
use serde_json::{Value, json};

use super::{Editor, Focus, Sheet};
use crate::canvas::points::PointAction;
use crate::canvas::select::Then;
use crate::canvas::steps::RoadClass;
use crate::i18n::{message, tr, trf, trn};

/// How far a copy lands from its original, in screen points at the view's zoom.
const OFFSET_POINTS: f64 = 16.0;
/// How many objects an announcement names before "and n more".
const NAMED: usize = 3;

/// What Ctrl C copied.
#[derive(Clone, Debug)]
pub(crate) struct Clipboard {
    map: MapId,
    /// The objects, with their names as copied (to name the ones deleted since).
    ids: Vec<(ObjectId, String)>,
    /// Rooms copied, as `battle.take_rooms` gave them, with what stood in them and was copied along.
    rooms: Option<Value>,
    /// The objects themselves, as `object.copy` gave them.
    arrangement: Value,
    /// How many times it was pasted: each paste lands one offset further.
    pastes: u32,
    /// The names to put on the system clipboard, once.
    pub(crate) system: Option<String>,
    /// What the copy put on the system clipboard: a Paste event with other text is not ours.
    pub(crate) written: String,
}

impl Clipboard {
    /// The map was replaced: the ids are no longer its, and a paste places the arrangement.
    pub(crate) fn forget(&mut self) {
        self.ids.clear();
        (self.system, self.pastes) = (None, 0);
    }
}

/// The selection, taken out of its map.
pub(super) struct Copied {
    /// What was copied, with its names, in the selection's order.
    named: Vec<(ObjectId, String)>,
    pub(super) arrangement: Value,
    /// What of it was left behind, said.
    pub(super) left: Option<String>,
}

/// The Properties sheet's typed text, kept while a field has the keyboard.
#[derive(Clone, Debug, Default)]
pub(crate) struct PropsForm {
    /// The selection and view the text was taken from.
    pub(crate) of: Option<(Vec<ObjectId>, fantasymapcraft_derive::ViewId)>,
    pub(crate) name: String,
    pub(crate) name_loaded: String,
    /// A label's text, typed (D166 J7b).
    pub(crate) text: String,
    pub(crate) x: String,
    pub(crate) y: String,
    /// The position as it was taken from the map.
    pub(crate) at_loaded: [String; 2],
    /// The map and symbol scales being dragged or typed in the Symbols sheet, shown on the map
    /// and not sent yet (D217, [`super::draft::ScaleDraft`]).
    pub(crate) scaling: Option<super::draft::ScaleDraft>,
    /// The scale field whose typed number was refused by Enter: it takes the keyboard back on
    /// the next frame, once egui has let go of the refused text, so it shows the old number.
    pub(crate) scale_refocus: Option<egui::Id>,
    /// A control another one leads to: its sheet opens what holds it, and it takes the keyboard.
    pub(crate) lead: Option<Lead>,
    /// The scale change was dropped (Undo, a change from elsewhere, Escape): the drag or held
    /// arrow key that made it changes nothing more until it is let go (#660 review).
    pub(crate) scale_dropped: bool,
    /// The size being dragged or typed, shown on the map and not sent yet (#651).
    pub(crate) sizing: Option<super::draft::Sizing>,
    /// The width a road or river is being dragged to, not sent yet.
    pub(crate) widening: Option<crate::panels::line_width::Widening>,
    /// The width being dragged was dropped: the drag of it ends.
    pub(crate) width_dropped: bool,
    /// A change shown on the map was left by a press there, and waits for the canvas to take it.
    pub(crate) left: bool,
    /// The size being changed was dropped for a change from elsewhere: a drag of it ends.
    pub(crate) size_dropped: bool,
    /// The size's typed text is no size: said when the field lets go of it.
    pub(crate) size_bad: bool,
    /// The selected symbols' colour roles with their hex values, typed (R5 SC5, #786).
    pub(crate) colours: Vec<(fantasymapcraft_derive::pack::Role, String)>,
    /// The selection's colour rows, worked out once a selection and view ([`Editor::colour_rows`]).
    pub(crate) rows: Option<crate::panels::colours::RowsOf>,
    /// The colour being picked (its picker is open) or typed, shown on the map and not sent yet
    /// (#651).
    pub(crate) colouring: Option<super::draft::Colouring>,
    /// The open picker had the keyboard last frame: it is left when another control takes it.
    pub(crate) picker_focused: bool,
    /// The colour field to give the keyboard next frame: its reset button, which had it, is
    /// disabled once the role is the look's again.
    pub(crate) focus_colour: Option<fantasymapcraft_derive::pack::Role>,
    /// The picker just opened: its first slider takes the keyboard next frame.
    pub(crate) focus_picker: bool,
    /// A swatch of the open picker was clicked in this frame.
    pub(crate) took: bool,
    /// The field that had the keyboard last frame: its text is kept, and committed to the object it
    /// was taken from when the field lets go or is no longer shown.
    pub(crate) editing: Option<Field>,
    /// What is told of the rooms selected, and the size one of them is being dragged to, in cells, not sent yet.
    pub(crate) rooms: crate::panels::rooms::Told,
    pub(crate) room_size: Option<(u64, [f64; 2])>,
    /// Set by an action that said what it did this frame: the canvas's pruning, which would say
    /// the same objects left the selection, stays quiet that frame.
    pub(crate) acted: bool,
}

/// A control that a button or the canvas's menu leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lead {
    /// The map's Symbol scale, in Symbols.
    SymbolScale,
    /// In Properties: a name's text, the size of what is selected, the width of a road or river.
    Text,
    Size,
    Width,
}

impl PropsForm {
    /// Whether `to` is led to now; once.
    pub(crate) fn led_to(&mut self, to: Lead) -> bool {
        self.lead.take_if(|lead| *lead == to).is_some()
    }
}

/// A field of Properties that takes typing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Field {
    Name,
    Position,
    /// A label's text.
    Text,
    /// The selected symbols' colour for one role, as hex (R5 SC5, #786).
    Colour(fantasymapcraft_derive::pack::Role),
}

/// "“A”, “B” and “C”", "“A”, “B”, “C” and 3 more": each name quoted, since a name says its kind
/// after a comma ("Ash Fell, symbol").
fn listed(names: &[String], total: usize) -> String {
    let quoted: Vec<String> = names.iter().take(NAMED).map(|n| format!("“{n}”")).collect();
    let more = total.saturating_sub(NAMED);
    match (quoted.split_last(), more) {
        (None, _) => String::new(),
        (Some((last, [])), 0) => last.clone(),
        (Some((last, rest)), 0) => trf("{some} and {last}", &[("some", &rest.join(", ")), ("last", last)]),
        _ => message(&Message::plural("{names} and {n} more", "{names} and {n} more", more as u64).with("names", quoted.join(", "))),
    }
}

/// Whether `node` is shown: its core layer, it and every group it is in visible and above 0 %.
pub(crate) fn shown(core: &CoreLayer, node: &LayerNode) -> bool {
    let mut at = Some(node);
    for _ in 0..=core.nodes.len() {
        match at {
            Some(n) if !n.visible || n.opacity == 0 => return false,
            Some(n) => at = n.parent.and_then(|p| core.node(p)),
            None => return core.visible,
        }
    }
    false
}

/// Each of `ids` still on `map`: whether it is locked (itself, or a layer, group or core layer it
/// is in) and whether its layer is hidden.
pub(super) fn standing(map: &Map, ids: &[ObjectId]) -> BTreeMap<ObjectId, (bool, bool)> {
    let wanted: BTreeSet<ObjectId> = ids.iter().copied().collect();
    let mut found = BTreeMap::new();
    for core in map.layers() {
        for node in &core.nodes {
            for o in node.objects().iter().filter(|o| wanted.contains(o)) {
                let locked = map.object(*o).is_some_and(|x| x.locked()) || core.is_locked(node.id);
                found.insert(*o, (locked, !shown(core, node)));
            }
        }
    }
    found
}

/// The objects a command's result lists as `of`.
pub(crate) fn ids_of(value: &Value, of: &str) -> Vec<ObjectId> {
    value[of].as_array().into_iter().flatten().filter_map(Value::as_u64).filter_map(ObjectId::from_raw).collect()
}

/// Where copies land and what is selected, singular or plural.
fn copies_selected(n: usize) -> String {
    crate::i18n::message(&fantasymapcraft_base::Message::plural("The copy is selected.", "The copies are selected.", n as u64))
}

/// The core layer each of `ids` is in on `map`, in one walk of the layers.
pub(crate) fn cores_of(map: &Map, ids: &[ObjectId]) -> Vec<(ObjectId, CoreKind)> {
    holders(map, ids).into_iter().map(|(id, core, _)| (id, core)).collect()
}

/// As [`cores_of`], with the layer in it.
pub(crate) fn holders(map: &Map, ids: &[ObjectId]) -> Vec<(ObjectId, CoreKind, LayerId)> {
    let wanted: BTreeSet<ObjectId> = ids.iter().copied().collect();
    let mut found = Vec::with_capacity(ids.len());
    for core in map.layers() {
        for node in &core.nodes {
            found.extend(node.objects().iter().filter(|o| wanted.contains(o)).map(|o| (*o, core.kind, node.id)));
        }
    }
    found
}

/// An object as said: "Ash Fell, symbol".
fn named(map: &Map, id: ObjectId) -> String {
    let core = cores_of(map, &[id]).first().map(|c| c.1);
    crate::canvas::select::label(map, id, core)
}

/// Labels in selection order, using a core lookup shared by the action.
fn names_of(map: &Map, ids: &[ObjectId], cores: &BTreeMap<ObjectId, CoreKind>) -> Vec<String> {
    ids.iter().map(|id| crate::canvas::select::label(map, *id, cores.get(id).copied())).collect()
}

/// Only the names an announcement says; the total still includes the whole selection. Where those would be one name over again, how many
/// there are instead ([`counted_ids`]).
fn listed_ids(map: &Map, ids: &[ObjectId], cores: &BTreeMap<ObjectId, CoreKind>) -> String {
    let names = names_of(map, &ids[..ids.len().min(NAMED)], cores);
    match names.split_first() {
        Some((first, rest)) if !rest.is_empty() && rest.iter().all(|n| n == first) => counted_ids(map, ids, cores),
        _ => listed(&names, ids.len()),
    }
}

/// How many `ids` are, in words: "3 bushes", "5 things" where they are of several kinds; one by its name.
pub(super) fn counted_ids(map: &Map, ids: &[ObjectId], cores: &BTreeMap<ObjectId, CoreKind>) -> String {
    match ids {
        [_] => listed(&names_of(map, ids, cores), 1),
        _ => crate::canvas::select::counted(map, ids.iter().filter_map(|id| Some((*id, *cores.get(id)?)))),
    }
}

impl Editor {
    /// The newest view's map (with the edits still pending).
    pub(crate) fn newest(&self) -> Option<Map> {
        self.session.view().0.cloned()
    }

    pub(super) fn raw(ids: &[ObjectId]) -> Vec<u64> {
        ids.iter().map(|i| i.raw()).collect()
    }

    /// The offset a copy is moved by, `n` steps of [`OFFSET_POINTS`] right and down.
    fn copy_offset(&self, n: u32) -> [f64; 2] {
        let (a, b) = (self.canvas.screen_of([0.0, 0.0]), self.canvas.screen_of([1000.0, 0.0]));
        let points_per_mu = f64::from(b.x - a.x) / 1000.0;
        let step = if points_per_mu.is_finite() && points_per_mu > 0.0 { OFFSET_POINTS / points_per_mu } else { OFFSET_POINTS };
        let by = step * f64::from(n.max(1));
        [by, by]
    }

    /// Says `text` for an action, in place of what the canvas's pruning would say this frame.
    fn acted(&mut self, text: String, error: bool) {
        self.props.acted = true;
        if error { self.warn(text) } else { self.say(text) }
    }

    /// As [`Editor::acted`] for what the edit just admitted did ([`Editor::say_edit`]): notices
    /// its commit brings follow it instead of replacing it (#490).
    pub(crate) fn acted_edit(&mut self, text: String) {
        self.props.acted = true;
        self.say_edit(text);
    }

    /// F2: opens Properties, where the name of the one object selected takes the keyboard, or the kind of the door or window.
    pub(crate) fn rename_selection(&mut self) {
        if self.sets_selection_aside() && !(self.canvas.select.is_empty() && self.canvas.select.opening().is_none()) {
            self.choose_select();
        }
        self.open_properties();
        if self.canvas.select.opening().is_some() {
            self.focus = Some(Focus::Name);
        }
        if self.canvas.select.ids().len() == 1 && self.canvas.select.len() == 1 {
            self.focus = Some(Focus::Name);
            self.say(tr("Properties: type the new name and press Enter."));
        }
    }

    /// Opens Properties ("Properties ›"): the sheet's first control takes the keyboard, not the name, which would keep the keys
    /// meant for the map.
    pub(crate) fn open_properties(&mut self) {
        self.open_sheet(Sheet::Properties);
        self.say_properties();
    }

    /// What Properties is about now.
    pub(crate) fn say_properties(&mut self) {
        match self.canvas.select.len() {
            _ if self.sets_selection_aside() => self.say(tr("Properties: the tool's settings.")),
            1 if self.canvas.select.ids().is_empty() => self.say(tr("Properties of the room.")),
            0 if self.canvas.select.opening().is_some() => self.say(tr("Properties: the door or window's kind and state.")),
            0 => self.say(tr("Properties: the tool's settings. Select an object to see its properties.")),
            1 => self.say(tr("Properties of what is selected. F2 goes to its name.")),
            n => self.say(trn("Properties: {n} object. Rename one object at a time.", "Properties: {n} objects. Rename one object at a time.", n as u64)),
        }
    }

    /// Whether `id`, a key for what is selected, waits for the click before it, which waits for the objects to be found. It then
    /// goes for what that click selects ([`Editor::do_due`]); another click or Escape calls it off.
    pub(crate) fn waits_for_click(&mut self, id: &str) -> bool {
        let then = match id {
            "edit.delete" => Then::Delete,
            "edit.duplicate" => Then::Duplicate,
            "edit.copy" => Then::Copy,
            _ => return false,
        };
        if self.point_has_keyboard() || self.tree_has_keyboard() || !self.canvas.select.hold_then(then) {
            return false;
        }
        self.say(match then {
            Then::Delete => tr("Finding what you clicked, then deleting it…"),
            Then::Duplicate => tr("Finding what you clicked, then duplicating it…"),
            _ => tr("Finding what you clicked, then copying it…"),
        });
        true
    }

    /// Does what waited for a click, now that it is made.
    pub(crate) fn do_due(&mut self) {
        // It is for what the click took, and for nothing else.
        match self.canvas.select.take_due(|then| !matches!(then, Then::Move(_))) {
            Some(Then::Delete) => self.delete_selection(),
            Some(Then::Duplicate) => self.duplicate_selection(),
            Some(Then::Copy) => self.copy_selection(),
            Some(Then::Move(_)) | None => {}
        }
    }

    /// Runs `tool` with `params` for `ids`, however many: past what one call takes it is sent in parts, which are undone as one.
    /// Whether nothing was refused; when a part is, those before it are taken back.
    pub(crate) fn edit_many(&mut self, tool: &str, ids: &[ObjectId], params: &Value) -> bool {
        self.edit_parts(tool, ids, params).is_some()
    }

    /// The same, with what each part gave; `None` where one was refused.
    pub(super) fn edit_parts(&mut self, tool: &str, ids: &[ObjectId], params: &Value) -> Option<Vec<Value>> {
        let with = |part: &[ObjectId]| {
            let mut one = params.clone();
            one["ids"] = json!(Self::raw(part));
            one
        };
        if ids.len() <= fantasymapcraft_tools::object::MAX_IDS {
            return self.edit(tool, with(ids)).map(|value| vec![value]);
        }
        self.nudge_run = self.nudge_run.saturating_add(1);
        let authority = self.authority().for_run(self.nudge_run);
        let mut made = Vec::new();
        for part in ids.chunks(fantasymapcraft_tools::object::MAX_IDS) {
            let Some(value) = self.edit_as(&authority, tool, with(part)) else {
                if !made.is_empty() {
                    let why = self.said.clone();
                    self.undo();
                    self.said = why;
                }
                return None;
            };
            made.push(value);
        }
        // The next nudge does not go on from it.
        self.nudge_run = self.nudge_run.saturating_add(1);
        Some(made)
    }

    /// Renames object `id` (`object.rename`); nothing when the name is unchanged.
    pub(crate) fn rename_object(&mut self, id: ObjectId, name: &str) {
        let Some(map) = self.newest() else { return };
        let Some(old) = map.object(id).map(|o| crate::i18n::object_name(o)) else { return };
        if old == name {
            return;
        }
        let was = named(&map, id);
        if self.edit("object.rename", json!({ "id": id.raw(), "name": name })).is_some() {
            self.acted_edit(trf("Renamed “{was}” to “{name}”.", &[("was", &was), ("name", name)]));
        }
    }

    /// Moves symbol `id`'s anchor to `at` (`object.transform`'s `move_to`).
    pub(crate) fn move_symbol(&mut self, id: ObjectId, at: [f64; 2]) {
        let Some(map) = self.newest() else { return };
        let was = named(&map, id);
        if self.edit("object.transform", json!({ "ids": [id.raw()], "move_to": at })).is_some() {
            let (x, y) = (crate::panels::properties::mu_text(at[0]), crate::panels::properties::mu_text(at[1]));
            self.acted_edit(trf("Moved “{was}” to {x}, {y}.", &[("was", &was), ("x", &x), ("y", &y)]));
        }
    }

    /// The transform box's change (R5 V5b2): one `object.transform`, said politely once done.
    pub(crate) fn transform_symbols(&mut self, commit: &crate::canvas::transform::Commit) {
        if self.edit("object.transform", commit.params()).is_some() {
            self.say_edit(commit.said());
        }
    }

    /// Mirrors every selected symbol across its own upright axis (`object.transform`'s `flip`).
    pub(crate) fn mirror_selection(&mut self) {
        let ids: Vec<u64> = self.canvas.select.ids().iter().map(|id| id.raw()).collect();
        if ids.is_empty() {
            return;
        }
        let n = ids.len();
        if self.edit("object.transform", json!({"ids": ids, "flip": "toggle"})).is_some() {
            let said = trn("Mirrored the symbol.", "Mirrored {n} symbols.", n as u64);
            self.props.acted = true;
            self.say_edit(said);
        }
    }

    /// The one object Properties' typed text was taken from.
    pub(crate) fn props_target(&self) -> Option<ObjectId> {
        match self.props.of.as_ref().map(|(ids, _)| ids.as_slice()) {
            Some([id]) => Some(*id),
            _ => None,
        }
    }

    /// The symbols Properties' typed colours are for: those the text was taken from.
    pub(crate) fn colour_targets(&self) -> Vec<ObjectId> {
        self.props.of.as_ref().map(|(ids, _)| ids.clone()).unwrap_or_default()
    }

    /// Commits the typed text to the label it was taken from (`label.edit`; nothing when blank or
    /// unchanged).
    pub(crate) fn commit_text(&mut self) {
        let text = self.props.text.clone();
        if let Some(id) = self.props_target() {
            self.set_label_text(id, &text);
        }
    }

    /// Commits the typed name to the object it was taken from (nothing when empty or unchanged).
    pub(crate) fn commit_name(&mut self) {
        if self.props.name == self.props.name_loaded {
            return;
        }
        let name = self.props.name.trim().to_owned();
        if let Some(id) = self.props_target().filter(|_| !name.is_empty()) {
            self.rename_object(id, &name);
        }
    }

    /// Enter in the name field: commits a name typed, and keeps a name left as it was shown for the
    /// object's own where it only followed the label's text or the fill's symbols (#442; leaving
    /// the field keeps none: [`Editor::commit_name`]). A shown name that means no name of its own
    /// once stored (a label's text "Label") can't be kept: that is said, and nothing is edited.
    pub(crate) fn enter_name(&mut self) {
        let Some((id, map)) = self.props_target().zip(self.newest()) else { return };
        let Some(object) = map.object(id) else { return };
        let shown = crate::i18n::object_name(object);
        if self.props.name == self.props.name_loaded {
            // The text may have changed since the keyboard came here: the name as it is now.
            self.props.name.clone_from(&shown);
            self.props.name_loaded.clone_from(&shown);
        } else if self.props.name.trim() != shown {
            return self.commit_name();
        }
        if fantasymapcraft_tools::object::is_no_name(object.payload(), &shown) {
            return self.say(trf("“{name}” can't be kept as a name: it stands for no name of its own. Type another name.", &[("name", &shown)]));
        }
        if object.name() != shown && self.edit("object.rename", json!({ "id": id.raw(), "name": shown })).is_some() {
            self.acted_edit(trf("Kept the name “{name}”; it no longer changes with what the object shows.", &[("name", &shown)]));
        }
    }

    /// Commits the typed position to the symbol it was taken from (nothing when unchanged); text
    /// that is not two numbers is put back, and said.
    pub(crate) fn commit_position(&mut self) {
        let Some(id) = self.props_target() else { return };
        let Some(at) = self.newest().and_then(|m| crate::panels::properties::anchor_mu(&m, id)) else { return };
        let text = crate::panels::properties::mu_text;
        match (self.props.x.trim().parse::<f64>(), self.props.y.trim().parse::<f64>()) {
            (Ok(x), Ok(y)) if x.is_finite() && y.is_finite() => {
                if text(x) != text(at[0]) || text(y) != text(at[1]) {
                    self.move_symbol(id, [x, y]);
                }
            }
            _ => {
                (self.props.x, self.props.y) = (text(at[0]), text(at[1]));
                self.warn(tr("A position is two numbers in map units; it was put back."));
            }
        }
    }

    /// Locks the selection (`object.set_locked`); locked objects leave it.
    pub(crate) fn lock_selection(&mut self) {
        let ids = self.canvas.select.ids();
        if ids.is_empty() && !self.canvas.select.rooms().is_empty() {
            return self.say(tr("Rooms are locked all together: lock the Walls layer."));
        }
        let Some(map) = self.newest().filter(|_| !ids.is_empty()) else { return self.say(tr("Nothing selected to lock.")) };
        let cores = cores_of(&map, &ids).into_iter().collect();
        let names = listed_ids(&map, &ids, &cores);
        if self.edit("object.set_locked", json!({ "ids": Self::raw(&ids), "locked": true })).is_some() {
            self.acted_edit(trf("Locked {names}: locked objects are not selected.", &[("names", &names)]));
        }
    }

    /// Deletes the selection (`object.delete`).
    pub(crate) fn delete_selection(&mut self) {
        // A door, window or arch selected alone goes alone, its wall whole (R7).
        if let Some((plan, id)) = self.canvas.select.opening() {
            return self.delete_opening(plan, id);
        }
        if let Some((_, id)) = self.canvas.select.wall() {
            return self.delete_wall(id);
        }
        if !self.canvas.select.rooms().is_empty() {
            return self.delete_rooms();
        }
        let ids = self.canvas.select.ids();
        let Some(map) = self.newest().filter(|_| !ids.is_empty()) else { return self.say(tr("Nothing selected to delete.")) };
        let cores = cores_of(&map, &ids).into_iter().collect();
        let names = listed_ids(&map, &ids, &cores);
        if self.edit("object.delete", json!({ "ids": Self::raw(&ids) })).is_some() {
            self.acted_edit(trf("Deleted {names}.", &[("names", &names)]));
        }
    }

    /// Duplicates the selection into each object's own layer (`object.duplicate`), one offset away.
    pub(crate) fn duplicate_selection(&mut self) {
        if !self.canvas.select.rooms().is_empty() {
            return self.duplicate_rooms();
        }
        let ids = self.canvas.select.ids();
        if ids.is_empty() {
            return self.say(tr("Nothing selected to duplicate."));
        }
        let Some(map) = self.newest() else { return };
        let cores = cores_of(&map, &ids).into_iter().collect();
        let names = listed_ids(&map, &ids, &cores);
        let offset = self.copy_offset(1);
        if let Some(copies) = self.duplicate(&ids, offset) {
            self.select_copies(&copies);
            let selected = copies_selected(ids.len());
            let head = crate::i18n::message(
                &fantasymapcraft_base::Message::plural(
                    "Duplicated {names} beside the original, in the same layer.",
                    "Duplicated {names}, each beside its original, in the same layer.",
                    ids.len() as u64,
                )
                .with("names", fantasymapcraft_base::Arg::Literal(names)),
            );
            self.acted_edit(format!("{head} {selected}"));
        }
    }

    /// Groups the selection (Ctrl G): `layer.group` with the objects it takes, one group per core
    /// layer they are in, named after the first; says what it grouped and what it left out. The
    /// selection stays as it was, left-out objects too.
    pub(crate) fn group_selection(&mut self) {
        let ids = self.canvas.select.ids();
        let Some(map) = self.newest().filter(|_| !ids.is_empty()) else { return self.say(tr("Nothing selected to group.")) };
        let (taken, left): (Vec<ObjectId>, Vec<ObjectId>) =
            ids.iter().partition(|id| map.object(**id).is_some_and(|o| fantasymapcraft_tools::layer::groupable(o.payload())));
        let cores: BTreeMap<_, _> = cores_of(&map, &ids).into_iter().collect();
        let left_names = listed_ids(&map, &left, &cores);
        let why = tr("painted land, water and marks, fills, junctions and the frame do not go into groups.");
        if taken.is_empty() {
            return self.acted(trf("Nothing grouped: {names} cannot be grouped; {why}", &[("names", &left_names), ("why", why)]), true);
        }
        let most = fantasymapcraft_tools::object::MAX_IDS;
        if taken.len() > most {
            return self.acted(
                message(
                    &Message::plural(
                        "Nothing grouped: Group takes at most {most} objects at a time, and {n} that can be grouped is selected.",
                        "Nothing grouped: Group takes at most {most} objects at a time, and {n} that can be grouped are selected.",
                        taken.len() as u64,
                    )
                    .with("most", fantasymapcraft_base::Arg::Int(most as i64)),
                ),
                true,
            );
        }
        // Legacy stored names may predate command validation. Only the new default must pass;
        // the selected objects keep their names.
        let name = taken
            .iter()
            .filter_map(|i| map.object(*i))
            .map(|o| crate::i18n::object_name(o))
            .map(|n| n.trim().to_owned())
            .find(|n| !n.is_empty())
            .filter(|n| fantasymapcraft_engine::tools::check_name("name", n, true, fantasymapcraft_doc::layer::MAX_NAME).is_ok())
            .unwrap_or_else(|| tr("Group").to_owned());
        if self.edit("layer.group", json!({ "ids": Self::raw(&taken), "name": name })).is_none() {
            return;
        }
        let names = listed_ids(&map, &taken, &cores);
        // The core layers grouped in, top first as the tabs read them right to left.
        let found: BTreeSet<_> = taken.iter().filter_map(|id| cores.get(id)).collect();
        let cores: Vec<&str> = map.layers().iter().rev().filter(|c| found.contains(&c.kind)).map(|c| tr(c.kind.english_name())).collect();
        let mut said = match cores.as_slice() {
            [one] => trf("Grouped {names} into a group “{name}” in “{core}”.", &[("names", &names), ("name", &name), ("core", one)]),
            [rest @ .., last] => trf(
                "Grouped {names} into a group “{name}” in each of {cores} and “{last}”: nothing moves between layers.",
                &[("names", &names), ("name", &name), ("cores", &rest.iter().map(|name| format!("“{name}”")).collect::<Vec<_>>().join(", ")), ("last", last)],
            ),
            [] => trf("Grouped {names} into “{name}”.", &[("names", &names), ("name", &name)]),
        };
        if !left.is_empty() {
            said = format!("{said} {}", trf("Left out {names}: {why}", &[("names", &left_names), ("why", why)]));
        }
        // Each object keeps its id, so the selection stays as it was.
        self.acted_edit(said);
    }

    /// Makes the copies just admitted the selection, on the newest view (which holds them).
    fn select_copies(&mut self, copies: &[ObjectId]) {
        if let Some(map) = self.newest() {
            self.canvas.select.replace(&map, copies);
        }
    }

    /// Runs `object.duplicate`; the copies' ids when it was admitted.
    fn duplicate(&mut self, ids: &[ObjectId], offset: [f64; 2]) -> Option<Vec<ObjectId>> {
        let value = self.edit("object.duplicate", json!({ "ids": Self::raw(ids), "offset": offset }))?;
        Some(ids_of(&value, "copies"))
    }

    /// What of the selection can be copied, as `object.copy` gives it; else says `none` with nothing selected, or why
    /// not in the words of `refused`.
    pub(super) fn copied(&mut self, none: &str, refused: fn(&str) -> String) -> Option<Copied> {
        let ids = self.canvas.select.ids();
        if !self.canvas.select.rooms().is_empty() {
            self.acted(tr("A room is no part of an arrangement: select only what stands in it.").to_owned(), true);
            return None;
        }
        let Some(map) = self.newest().filter(|_| !ids.is_empty()) else {
            self.say(none);
            return None;
        };
        let cores = cores_of(&map, &ids).into_iter().collect();
        let mut value = match self.admit_as(&self.authority(), "object.copy", json!({ "ids": Self::raw(&ids) })) {
            Ok(Admission::Done(outcome)) => outcome.value,
            Ok(Admission::Pending { .. }) => return None,
            Err(why) => {
                self.acted(refused(&self.told(&why.message())), true);
                return None;
            }
        };
        // In the selection's order.
        let copied: BTreeSet<ObjectId> = ids_of(&value, "copied").into_iter().collect();
        let (ids, left): (Vec<ObjectId>, Vec<ObjectId>) = ids.into_iter().partition(|id| copied.contains(id));
        let named = ids.iter().copied().zip(names_of(&map, &ids, &cores)).collect();
        let mut said = Vec::new();
        if value["unjoined"].as_u64().is_some_and(|n| n > 0) {
            said.push(tr(UNJOINED).to_owned());
        }
        if !left.is_empty() {
            let why = tr("painted land, water and marks, fills, junctions and what a map has one of are not copied.");
            said.push(trf("Left out {names}: {why}", &[("names", &listed_ids(&map, &left, &cores)), ("why", why)]));
        }
        Some(Copied { named, arrangement: value["arrangement"].take(), left: (!said.is_empty()).then(|| said.join(" ")) })
    }

    /// Copies the selection (C8), with its ids and the open map's id.
    pub(crate) fn copy_selection(&mut self) {
        let what = self.canvas.select.chosen();
        if let Some(map) = self.newest().filter(|_| !what.rooms.is_empty()) {
            let written = self.chosen_words(&map, &what.rooms, what.ids.len());
            let with = Self::raw(&what.ids);
            let params = json!({ "rooms": what.rooms, "contents": !self.canvas.select.settings.leave_contents, "with": with });
            let mut out = match self.admit_as(&self.authority(), "battle.take_rooms", params) {
                Ok(Admission::Done(outcome)) => outcome,
                Ok(Admission::Pending { .. }) => return,
                Err(why) => return self.acted(trf("Nothing copied: {why}", &[("why", &self.told(&why.message()))]), true),
            };
            let said = std::iter::once(trf("Copied {names}.", &[("names", &written)])).chain(out.notices.iter().map(crate::i18n::message));
            self.say(said.collect::<Vec<_>>().join(" "));
            let rooms = Some(out.value["kept"].take());
            let (map, system) = (map.meta().id, Some(written.clone()));
            self.clipboard = Some(Clipboard { map, ids: Vec::new(), rooms, arrangement: Value::Null, pastes: 0, system, written });
            return;
        }
        let Some(copied) = self.copied(tr("Nothing selected to copy."), |why| trf("Nothing copied: {why}", &[("why", why)])) else { return };
        let Some(map) = self.newest().map(|m| m.meta().id) else { return };
        let names: Vec<String> = copied.named.iter().map(|n| n.1.clone()).collect();
        let ids: Vec<ObjectId> = copied.named.iter().map(|n| n.0).collect();
        let listed = self.newest().map(|map| listed_ids(&map, &ids, &cores_of(&map, &ids).into_iter().collect())).unwrap_or_default();
        let written = names.join("\n");
        self.clipboard =
            Some(Clipboard { map, ids: copied.named, rooms: None, arrangement: copied.arrangement, pastes: 0, system: Some(written.clone()), written });
        let said = trf("Copied {names}.", &[("names", &listed)]);
        self.say([Some(said), copied.left].into_iter().flatten().collect::<Vec<_>>().join(" "));
    }

    /// Pastes (C8): duplicates what was copied, as it is now, into each object's own layer, and
    /// names those deleted or locked since, which it skips, and those whose layer is hidden now
    /// (their copies are not selected). In another map, or that map opened again, places them as they were copied.
    pub(crate) fn paste(&mut self) {
        let Some(map) = self.newest() else { return };
        let Some(clip) = self.clipboard.clone() else {
            let chord = self.keys.chord_words("edit.copy").unwrap_or_default();
            return self.say(trf("Nothing to paste: select objects and copy them first ({chord}).", &[("chord", &chord)]));
        };
        if let Some(kept) = clip.rooms {
            return self.paste_rooms(kept);
        }
        if clip.map != map.meta().id || clip.ids.is_empty() {
            return self.paste_arrangement(clip, map.meta().id);
        }
        let ids: Vec<ObjectId> = clip.ids.iter().map(|c| c.0).collect();
        let standing = standing(&map, &ids);
        let cores = cores_of(&map, &ids).into_iter().collect();
        let (mut gone, mut locked, mut hidden, mut here) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for (id, name) in &clip.ids {
            match standing.get(id) {
                None => gone.push(name.clone()),
                Some((true, _)) => locked.push(*id),
                Some((false, h)) => {
                    if *h {
                        hidden.push(*id);
                    }
                    here.push(*id);
                }
            }
        }
        let mut skipped = Vec::new();
        if !gone.is_empty() {
            skipped.push(trf("Skipped {names}: deleted since the copy.", &[("names", &listed(&gone, gone.len()))]));
        }
        if !locked.is_empty() {
            skipped.push(trf("Skipped {names}: locked since the copy.", &[("names", &listed_ids(&map, &locked, &cores))]));
        }
        if here.is_empty() {
            return self.acted(format!("{} {}", tr("Nothing pasted."), skipped.join(" ")), true);
        }
        let ids = here;
        let offset = self.copy_offset(clip.pastes.saturating_add(1));
        let Some(copies) = self.duplicate(&ids, offset) else { return };
        self.select_copies(&copies);
        if let Some(c) = &mut self.clipboard {
            c.pastes = c.pastes.saturating_add(1);
        }
        let names = listed_ids(&map, &ids, &cores);
        let head = crate::i18n::message(
            &fantasymapcraft_base::Message::plural(
                "Pasted a copy of {names} beside the original, in the same layer.",
                "Pasted copies of {names}, each beside its original, in the same layer.",
                ids.len() as u64,
            )
            .with("names", fantasymapcraft_base::Arg::Literal(names)),
        );
        // Copies in a hidden layer leave the selection at once (the canvas's pruning, quiet this
        // frame): say so instead.
        let selected = if hidden.is_empty() {
            copies_selected(ids.len())
        } else {
            trf("The copies of {names} are in a hidden layer, so they are not selected.", &[("names", &listed_ids(&map, &hidden, &cores))])
        };
        let said: Vec<String> = [head, selected].into_iter().chain(skipped).collect();
        self.acted_edit(said.join(" "));
    }

    /// Places what was copied from a map no longer open: in the middle of the view, or in the same map opened again
    /// beside where it was.
    fn paste_arrangement(&mut self, clip: Clipboard, open: MapId) {
        let again = clip.map == open;
        let at = |i: usize| clip.arrangement["at"][i].as_f64().unwrap_or_default();
        let (from, by) = if again { ([at(0), at(1)], clip.pastes.saturating_add(1)) } else { (self.canvas.middle(), clip.pastes) };
        let Some((names, selected)) = self.place_arrangement(clip.arrangement, from, by) else { return };
        if let Some(c) = &mut self.clipboard {
            c.pastes = c.pastes.saturating_add(1);
        }
        let head = if again {
            trf("Pasted {names} beside where they were.", &[("names", &names)])
        } else {
            trf("Pasted {names} in the middle of the view.", &[("names", &names)])
        };
        self.acted_edit(format!("{head} {selected}"));
    }

    /// Places `arrangement` with its middle at `at`, `by` offsets further, and selects what was placed: its names, and
    /// what to say of the selection. It goes into the layers worked in.
    pub(super) fn place_arrangement(&mut self, arrangement: Value, at: [f64; 2], by: u32) -> Option<(String, String)> {
        let cores: BTreeSet<CoreKind> = arrangement["things"].as_array().into_iter().flatten().filter_map(|t| CoreKind::from_id(t["core"].as_str()?)).collect();
        if cores.into_iter().any(|core| self.refused_there(core, false)) {
            return None;
        }
        let step = if by == 0 { [0.0, 0.0] } else { self.copy_offset(by) };
        let mut params = json!({ "arrangement": arrangement, "at": [at[0] + step[0], at[1] + step[1]] });
        if let Some(map) = self.session.view().0 {
            params["layers"] = json!(map.layers().iter().filter_map(|c| self.own_layer_on(map, c.kind)).collect::<Vec<_>>());
        }
        let value = self.edit("object.paste", params)?;
        let copies = ids_of(&value, "pasted");
        self.select_copies(&copies);
        let map = self.newest()?;
        let cores = cores_of(&map, &copies).into_iter().collect();
        let names = listed_ids(&map, &copies, &cores);
        let standing = standing(&map, &copies);
        let hidden: Vec<ObjectId> = copies.iter().copied().filter(|id| standing.get(id).is_some_and(|s| s.1)).collect();
        let selected = if hidden.is_empty() {
            copies_selected(copies.len())
        } else {
            trf("The copies of {names} are in a hidden layer, so they are not selected.", &[("names", &listed_ids(&map, &hidden, &cores))])
        };
        Some((names, selected))
    }

    // ---- point editing and route class (D166 J6, R5 V6b) ---------------------------------

    /// Whether a point handle on the canvas currently holds keyboard focus (`Delete` removes that
    /// point rather than the whole selected object).
    pub(crate) fn point_has_keyboard(&self) -> bool {
        self.select_in_hand() && self.canvas.points.focused_point().is_some()
    }

    /// Enters keyboard point editing (`E`, `Enter` on a selected road/river's object node, or
    /// Properties' "Edit points" button) on Point 1 of the single selected road or river.
    pub(crate) fn enter_point_editing(&mut self) {
        let Some(map) = self.newest() else { return };
        let ids = self.canvas.select.ids();
        let [id] = ids.as_slice() else {
            return self.say(tr("Select one road or river to edit its points."));
        };
        let Some(Payload::Line(line)) = map.object(*id).map(|o| o.payload()) else {
            return self.say(tr("Select one road or river to edit its points."));
        };
        self.drop_brush();
        self.leave_steps();
        self.placing = None;
        if !self.leave_label_tool() {
            return;
        }
        self.canvas.pan = false;
        self.canvas.points.enter(*id, 0);
        let name = named(&map, *id);
        let n = line.steps.len() as u64;
        let msg = if crate::canvas::points::is_object_locked(&map, *id) {
            message(
                &Message::plural(
                    "Editing points of “{name}” ({n} point, locked: cannot be edited).",
                    "Editing points of “{name}” ({n} points, locked: cannot be edited).",
                    n,
                )
                .with("name", name),
            )
        } else {
            message(&Message::plural(
                "Editing points of “{name}”: {n} point. Drag one to move it; Tab moves between them, arrows nudge, Insert adds a point, Delete removes, Escape leaves.",
                "Editing points of “{name}”: {n} points. Drag one to move it; Tab moves between them, arrows nudge, Insert adds a point, Delete removes, Escape leaves.", n,
            ).with("name", name))
        };
        self.acted(msg, false);
    }

    /// Deletes the currently focused point handle through `route.edit` or `river.edit`.
    pub(crate) fn delete_focused_point(&mut self) {
        let Some((object, index)) = self.canvas.points.focused_point() else { return };
        self.apply_point_action(PointAction::Delete { object, index });
    }

    /// Which way the river that an edit drew flows, of its outcome `value`: toward the water at one of its ends, whichever was drawn first.
    /// One of the same width all along (`even`) is no wider at its end.
    pub(crate) fn river_flows(value: &Value, even: bool) -> String {
        let as_drawn = value["mouth"] == "last";
        if even {
            return tr(if as_drawn { "It flows the way you drew it." } else { "It flows toward where you began." }).to_owned();
        }
        tr(if as_drawn { "It flows the way you drew it, wider and wider." } else { "It flows toward where you began, and is widest there." }).to_owned()
    }

    /// What water the river an edit made or changed joins now, of its outcome `value`, but for what its ends joined before (`had`).
    pub(crate) fn river_joins(&self, value: &Value, had: [Option<ObjectId>; 2]) -> Option<String> {
        let map = self.session.view().0?;
        let joined = |end: usize| value["ends"][end]["joins"].as_u64().and_then(ObjectId::from_raw).filter(|id| had[end] != Some(*id));
        let name = |id: ObjectId| map.object(id).map(|o| crate::i18n::object_name(o));
        let mouth = usize::from(value["mouth"] == "last");
        match (joined(mouth).and_then(name), joined(1 - mouth).and_then(name)) {
            (Some(to), Some(from)) => Some(trf("It begins in {from} and flows into {to}.", &[("from", &from), ("to", &to)])),
            (Some(to), None) => Some(trf("It flows into {to}.", &[("to", &to)])),
            (None, Some(from)) => Some(trf("It begins in {from}.", &[("from", &from)])),
            (None, None) => None,
        }
    }

    /// Runs a point-editing action emitted by the canvas through its registered command
    /// (`route.edit`, `river.edit` or `junction.move`), announcing the change or refusal.
    pub(crate) fn apply_point_action(&mut self, action: PointAction) {
        let Some(map) = self.newest() else { return };
        match action {
            PointAction::Move { object, index, junction, to, dragged } => {
                let Some(Payload::Line(line)) = map.object(object).map(|o| o.payload()) else { return };
                if let Some(jid) = junction {
                    if self.edit("junction.move", json!({ "id": jid.raw(), "at": [to[0], to[1]] })).is_some() {
                        let (x, y) = (crate::panels::properties::mu_text(to[0]), crate::panels::properties::mu_text(to[1]));
                        self.acted_edit(trf("Moved junction to {x}, {y}.", &[("x", &x), ("y", &y)]));
                    }
                    return;
                }
                let tool = match line.shape {
                    LineShape::Route { .. } => "route.edit",
                    LineShape::River { .. } => "river.edit",
                };
                let mut params = json!({ "id": object.raw(), "steps": [{ "move": { "index": index, "x": to[0], "y": to[1] } }] });
                let end = [0, line.steps.len().saturating_sub(1)].iter().position(|end| *end == index as usize);
                if let (LineShape::River { .. }, Some(end), true) = (&line.shape, end, dragged) {
                    params["ends"][["first", "last"][end]] = json!({ "snap": { "reach": self.canvas.snap_reach_mu() } });
                }
                if let Some(value) = self.edit(tool, params) {
                    let had = [0, 1].map(|end| line.ends.get(end).and_then(fantasymapcraft_doc::LineEnd::object));
                    let (x, y) = (crate::panels::properties::mu_text(to[0]), crate::panels::properties::mu_text(to[1]));
                    let (i, n) = ((index + 1).to_string(), line.steps.len().to_string());
                    let moved = trf("Moved point {i} of {n} to {x}, {y}.", &[("i", &i), ("n", &n), ("x", &x), ("y", &y)]);
                    let joined = self.river_joins(&value, had);
                    self.acted_edit([Some(moved), joined].into_iter().flatten().collect::<Vec<_>>().join(" "));
                }
            }
            PointAction::Insert { object, at, pos } => {
                let Some(Payload::Line(line)) = map.object(object).map(|o| o.payload()) else { return };
                let tool = match line.shape {
                    LineShape::Route { .. } => "route.edit",
                    LineShape::River { .. } => "river.edit",
                };
                let params = json!({ "id": object.raw(), "steps": [{ "insert": { "at": at, "x": pos[0], "y": pos[1] } }] });
                if self.edit(tool, params).is_some() {
                    let new_len = line.steps.len() + 1;
                    self.canvas.points.focus_point(object, at);
                    let (i, n) = ((at + 1).to_string(), new_len.to_string());
                    self.acted_edit(trf("Inserted point {i} of {n}.", &[("i", &i), ("n", &n)]));
                }
            }
            PointAction::Delete { object, index } => {
                let Some(Payload::Line(line)) = map.object(object).map(|o| o.payload()) else { return };
                self.canvas.points.cancel();
                if line.steps.len() <= 2 {
                    let msg = match line.shape {
                        LineShape::Route { .. } => tr("Cannot delete point: a road needs at least 2 points."),
                        LineShape::River { .. } => tr("Cannot delete point: a river needs at least 2 points."),
                    };
                    self.acted(msg.to_owned(), true);
                    return;
                }
                let was_junction = line.junction_at(index).is_some();
                let tool = match line.shape {
                    LineShape::Route { .. } => "route.edit",
                    LineShape::River { .. } => "river.edit",
                };
                let params = json!({ "id": object.raw(), "steps": [{ "delete": { "index": index } }] });
                if self.edit(tool, params).is_some() {
                    let new_len = line.steps.len().saturating_sub(1);
                    let next = index.min(new_len.saturating_sub(1) as u32);
                    self.canvas.points.focus_point(object, next);
                    let i = (index + 1).to_string();
                    let msg = if was_junction {
                        message(
                            &Message::plural(
                                "Deleted point {i}: {n} point left. The road left the junction.",
                                "Deleted point {i}: {n} points left. The road left the junction.",
                                new_len as u64,
                            )
                            .with("i", i),
                        )
                    } else {
                        message(&Message::plural("Deleted point {i}: {n} point left.", "Deleted point {i}: {n} points left.", new_len as u64).with("i", i))
                    };
                    self.acted_edit(msg);
                }
            }
        }
    }

    /// Changes route `id`'s class (`Road`, `Trail`, `Sea route`) through `route.edit`.
    pub(crate) fn set_route_curve(&mut self, id: ObjectId, curve: fantasymapcraft_doc::RouteCurve) {
        let (param, label) = match curve {
            fantasymapcraft_doc::RouteCurve::Smooth => ("smooth", "Smooth"),
            fantasymapcraft_doc::RouteCurve::Straight => ("straight", "Straight"),
        };
        if self.edit("route.edit", json!({"id": id.raw(), "curve": param})).is_some() {
            self.acted_edit(trf("Curve changed to {curve}.", &[("curve", tr(label))]));
        }
    }

    pub(crate) fn set_route_class(&mut self, id: ObjectId, class: RoadClass) {
        let Some(map) = self.newest() else { return };
        let was = named(&map, id);
        if self.edit("route.edit", json!({ "id": id.raw(), "class": class.as_param() })).is_some() {
            self.acted_edit(trf("Changed “{was}” to {class}.", &[("was", &was), ("class", tr(class.label()))]));
        }
    }
}
