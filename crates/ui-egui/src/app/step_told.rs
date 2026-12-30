//! What a step of History did, in words: "Move Kilefair, windmill", "Delete 3 pines"; and its things shown on the map.
//!
//! Worked out from the step when it is first shown or said, from the maps before it and after it, and kept: a long history is asked once. What a
//! step is about are the objects its command names or made ([`Step::named`]); where it names none, what it changed.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use fantasymapcraft_base::{Message, ObjectId};
use fantasymapcraft_doc::{CoreKind, Map, MapKind, Object, PaintedKind, Payload, SymbolChoice};
use fantasymapcraft_engine::tx::{AgentRequest, Key};
use fantasymapcraft_engine::{History, Step};
use fantasymapcraft_tools::object::is_tombstone;

use super::Editor;
use super::actions::cores_of;
use crate::canvas::select::{KeptOut, Select, counted_things, selectable};
use crate::i18n::{object_name, tr, trf};

/// A step in words, and what it is about.
#[derive(Debug, Default)]
pub(crate) struct Told {
    pub(crate) words: String,
    pub(crate) ids: Vec<ObjectId>,
}

/// The steps told so far, by the first and the last command of each, in the language they were told in; and the time each request without a name was first heard of.
#[derive(Debug)]
pub(crate) struct Steps {
    told: BTreeMap<(u64, u64), Rc<Told>>,
    language: craft_i18n::Lang,
    unnamed: BTreeMap<u64, String>,
}

impl Default for Steps {
    fn default() -> Self {
        Steps { told: BTreeMap::new(), language: crate::i18n::lang(), unnamed: BTreeMap::new() }
    }
}

/// The core layer of object `id` as far as its words need it: whether an area of paint is land or water, and a text a name or a note.
fn core_of(map: &Map, id: ObjectId, o: &Object) -> CoreKind {
    match (o.payload(), map.kind()) {
        (Payload::Painted { kind: PaintedKind::Region, .. }, _) => cores_of(map, &[id]).first().map_or(CoreKind::WorldLand, |c| c.1),
        (_, MapKind::Battle) => CoreKind::BattleNotes,
        (_, MapKind::City) => CoreKind::CityNames,
        (_, MapKind::World) => CoreKind::WorldNames,
    }
}

/// One thing by its name, and what it is where the name does not say it: "Kilefair, windmill", "Bush", "Great south forest".
fn one(map: &Map, id: ObjectId, o: &Object) -> String {
    let name = object_name(o);
    let kind = match o.payload() {
        Payload::FillArea(_) => return name,
        Payload::Instance { choice: SymbolChoice::Slot { slot, .. }, .. } => crate::panels::library::slot_label(slot.as_str()).to_lowercase(),
        _ => Select::kind_word(o, Some(core_of(map, id, o))).to_owned(),
    };
    if name.is_empty() {
        kind
    } else if name.eq_ignore_ascii_case(&kind) {
        name
    } else {
        trf("{name}, {kind}", &[("name", &name), ("kind", &kind)])
    }
}

/// What a step that names no object changed, without what a fill it changed has in it.
fn changed(step: &Step) -> Vec<ObjectId> {
    let (before, after) = (step.before(), step.after());
    let touched = step.touched.iter().filter_map(|key| if let Key::Object(id) = key { Some(*id) } else { None });
    let all: Vec<ObjectId> = touched.filter(|id| before.object(*id) != after.object(*id)).collect();
    let of_fill = |id: &ObjectId| {
        let owner = |map: &Map| map.object(*id).and_then(|o| fantasymapcraft_tools::object::fill_owner(map, o));
        owner(after).or_else(|| owner(before)).is_some_and(|fill| all.binary_search(&fill).is_ok())
    };
    all.iter().copied().filter(|id| !of_fill(id)).collect()
}

/// `steps` in words: one step, or the parts of one a person made, told as the one thing they did, with everything it was done to.
fn told(steps: &[&Step]) -> Told {
    let Some(step) = steps.first() else { return Told::default() };
    // What each is of, as it is after the last of them; what they deleted as it was.
    let mut had: BTreeMap<ObjectId, (usize, &Map, &Object)> = BTreeMap::new();
    for step in steps {
        let ids = if step.named.is_empty() { changed(step) } else { step.named.to_vec() };
        let there = |map: &Map, id: &ObjectId| map.object(*id).is_some_and(|o| !is_tombstone(o));
        let map = if ids.iter().any(|id| there(step.after(), id)) { step.after() } else { step.before() };
        for id in ids {
            if let Some(o) = map.object(id) {
                let order = had.len();
                had.entry(id).and_modify(|had| (had.1, had.2) = (map, o)).or_insert((order, map, o));
            }
        }
    }
    let mut had: Vec<(ObjectId, (usize, &Map, &Object))> = had.into_iter().collect();
    had.sort_by_key(|(_, (order, ..))| *order);
    let what = match had.as_slice() {
        [] => String::new(),
        [(id, (_, map, o))] => one(map, *id, o),
        many => counted_things(many.iter().map(|(id, (_, map, o))| (*o, core_of(map, *id, o)))),
    };
    let name = tr(step.name);
    let what = [("what", what.as_str())];
    let words = match step.tool {
        _ if had.is_empty() => name.to_owned(),
        // What is painted has no name to tell it by.
        "object.erase" => trf("Erase {what}", &what),
        "land.fill_polygon" => tr("Draw land by points").to_owned(),
        "brush.stroke" | "surface.paint" | "biome.paint" | "land.outline" | "battle.cave" => name.to_owned(),
        "object.move" | "label.move" => trf("Move {what}", &what),
        "object.to_layer" => trf("Move {what} to another layer", &what),
        "object.delete" => trf("Delete {what}", &what),
        "object.duplicate" => trf("Duplicate {what}", &what),
        "object.paste" => trf("Paste {what}", &what),
        "object.rename" => trf("Rename {what}", &what),
        "object.set_locked" if had.iter().all(|(_, (.., o))| o.locked()) => trf("Lock {what}", &what),
        "object.set_locked" => trf("Unlock {what}", &what),
        "object.transform" => trf("Turn or resize {what}", &what),
        "object.restyle" => trf("Recolour {what}", &what),
        "symbol.place" => trf("Place {what}", &what),
        "symbol.swap" => trf("Change the picture of {what}", &what),
        "scatter.fill" => trf("Fill {what}", &what),
        "scatter.update" => trf("Change {what}", &what),
        "scatter.rederive" => trf("Arrange {what} again", &what),
        "scatter.spray" => trf("Spray {what}", &what),
        "route.draw" | "river.draw" | "river.brush" | "realm.draw" | "walls.draw" => trf("Draw {what}", &what),
        "route.edit" | "river.edit" => trf("Change the course of {what}", &what),
        "route.restyle" | "label.restyle" => trf("Change the look of {what}", &what),
        "river.reseed" => trf("Give {what} another shape", &what),
        "label.add" => trf("Write {what}", &what),
        "label.edit" => trf("Change {what}", &what),
        _ => trf("{step}: {what}", &[("step", name), what[0]]),
    };
    Told { words, ids: had.into_iter().map(|(id, _)| id).collect() }
}

impl Steps {
    /// `steps` in words, and what they are about: one step, or the parts of one.
    pub(crate) fn told(&mut self, steps: &[&Step]) -> Rc<Told> {
        let language = crate::i18n::lang();
        if self.language != language {
            self.told.clear();
            self.language = language;
        }
        let [first, last] = [steps.first(), steps.last()].map(|s| s.map_or(0, |s| s.command.get()));
        Rc::clone(self.told.entry((first, last)).or_insert_with(|| Rc::new(told(steps))))
    }

    /// Lets go of what was told of steps that are gone from `history`, once those are most of them.
    pub(crate) fn forget(&mut self, history: &History) {
        if self.told.len() > 2 * history.len() + 64 {
            let kept: BTreeSet<u64> = history.undo_steps().chain(history.redo_steps()).map(|s| s.command.get()).collect();
            self.told.retain(|(first, last), _| kept.contains(first) && kept.contains(last));
        }
    }

    /// What `request` is called: as the client named it, or by who made it and when its first command came, `now` where it is new.
    pub(crate) fn request_name(&mut self, request: &AgentRequest, now: &str) -> String {
        if !request.title.is_empty() {
            return request.title.clone();
        }
        let time = self.unnamed.entry(request.id).or_insert_with(|| now.to_owned());
        trf("{program}, {time}", &[("program", program(request)), ("time", time)])
    }
}

/// Who `request` was made by: the program as it calls itself, or that it was one.
pub(crate) fn program(request: &AgentRequest) -> &str {
    if request.client.is_empty() { tr("Automation") } else { &request.client }
}

impl Editor {
    /// The time of day, as a request that came now is told by.
    pub(crate) fn time_now(&self) -> String {
        let now = self.host.clock.unix_ms();
        crate::panels::time_of_day(now, self.ahead_of_utc_s(now))
    }

    /// Shows what a step is about on the map, as far as it is there: selects it, and brings it in sight.
    pub(crate) fn show_told(&mut self, words: &str, ids: &[ObjectId]) {
        let Some(map) = self.session.view().0.cloned() else { return };
        if ids.is_empty() {
            return self.say(trf("{step}: nothing of it to show on the map.", &[("step", words)]));
        }
        let all = selectable(&map, ids);
        let count = |of: fn(KeptOut) -> bool| all.iter().filter(|(_, why)| why.is_some_and(of)).count();
        let (gone, hidden) = (count(|why| why == KeptOut::Gone), count(KeptOut::hidden));
        let locked = count(|why| why != KeptOut::Gone && !why.hidden());
        if gone == ids.len() {
            return self.say(trf("{step}: that is no longer on the map.", &[("step", words)]));
        }
        if !self.select_in_hand() {
            self.choose_select();
        }
        let there: Vec<ObjectId> = all.iter().filter(|(_, why)| why.is_none()).map(|(id, _)| *id).collect();
        if !there.is_empty() {
            self.canvas.select.replace(&map, &there);
            self.canvas.select.chosen_now = true;
        }
        // What is locked is not selected, and is there to be seen.
        let seen: Vec<ObjectId> = all.iter().filter(|(_, why)| why.is_none_or(|w| w != KeptOut::Gone && !w.hidden())).map(|(id, _)| *id).collect();
        if let Some(b) = self.canvas.select.box_round(&seen) {
            self.canvas.bring_in_sight(b);
        }
        let rest = [
            (gone, Message::plural("{n} of {all} is gone.", "{n} of {all} are gone.", gone as u64)),
            (hidden, Message::plural("{n} of {all} is hidden.", "{n} of {all} are hidden.", hidden as u64)),
            (locked, Message::plural("{n} of {all} is locked.", "{n} of {all} are locked.", locked as u64)),
        ];
        let rest = rest.into_iter().filter(|(n, _)| *n > 0).map(|(_, m)| crate::i18n::message(&m.with("all", ids.len() as i64)));
        let shown = match (there.is_empty(), ids.len()) {
            (false, _) => trf("Selected on the map: {step}.", &[("step", words)]),
            (true, 1) if hidden == 1 => return self.say(trf("{step}: that is hidden, so it is not selected.", &[("step", words)])),
            (true, 1) => return self.say(trf("{step}: that is locked, so it is not selected.", &[("step", words)])),
            (true, _) => trf("{step}: none of them can be selected.", &[("step", words)]),
        };
        self.say(std::iter::once(shown).chain(rest).collect::<Vec<_>>().join(" "));
    }

    /// Takes back the last step alone, though it is one of many made for a request.
    pub(crate) fn undo_last_step(&mut self) {
        self.run("history.undo", serde_json::Value::Null);
    }
}
