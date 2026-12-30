//! The Eraser (`object.erase`): a tool of its own in the tray of every layer symbols are placed in, and `X`, which takes it from
//! any tool and goes back to that tool when it is pressed again. It rubs out the symbols it passes over in the active layer: of
//! every kind ([`What::Everything`]), or of one the layer has. Taken with a brush in hand it begins with what that brush makes.
//! What stands decides: a symbol goes when its foot is in the circle.
//!
//! The four symbol brushes have no such switch of their own: with one there would be two erasers, each with its own kinds and its
//! own rule for where it goes on being one, and a brush that takes away looks like one that paints. The Biome brush keeps its
//! Erase, one of its colours: it takes away colour, not things.
//!
//! While the pen is down each frame asks the read-only `object.erase_preview` about the piece of the way added since the last,
//! so what will go is marked with a cross at once however long the stroke and however many symbols the map has. Pen-up sends the
//! whole way as one `object.erase`, one undo step, which takes what is marked and nothing else ([`crate::app::shown`]): what another
//! program put or moved there meanwhile was never marked, and what it changed loses its mark; how many stay so is said. The crosses stay until the tiles show the map without the symbols, as a
//! spray's ghosts do. Roads, rivers and names are never rubbed out: a stroke over them says once how they are removed.
//!
//! What it does is its layer's ([`Brush::eraser_of`]), and its bar has what that needs. In the land layer it is [`Brush::Sea`]: it takes
//! land away ([`What::Land`]) as the Land brush adds it, with a shore and a roughness, or the ground's colours ([`What::Ground`]) as the
//! Biome brush's Erase does ([`Editor::stroke_of`]). Nothing is crossed out there: it goes under the brush. So on a Battle map, where a
//! layer has what is painted on the ground ([`Brush::wash_of`]) and symbols too.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::{Explain, Message, ObjectId};
use fantasymapcraft_derive::ViewId;
use fantasymapcraft_doc::{CoreKind, LayerId, Payload};
use fantasymapcraft_engine::{Admission, Call};
use fantasymapcraft_tools::erase::{MAX_KINDS, MAX_POINTS};
use fantasymapcraft_tools::object::is_tombstone;
use serde_json::{Value, json};

use super::brush::{Brush, Pen};
use super::steps::StepsKind;
use crate::app::shown::Shown;
use crate::app::{Editor, Focus};
use crate::i18n::{message, tr, trf};
use crate::panels::library::{Group, group_of};

/// What it rubs out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum What {
    /// Every symbol of the layer.
    #[default]
    Everything,
    /// Mountains of every kind, and the pieces of ranges.
    Mountains,
    Hills,
    Trees,
    /// Another group of the Symbols sheet.
    Of(Group),
    /// In the land layer: land, from every piece of it.
    Land,
    /// In the land layer: what the Biome brush painted; on a Battle map: what is painted flat on the layer.
    Ground,
}

impl What {
    /// Which kind symbols of `slot` are.
    pub(crate) fn of(slot: &str) -> What {
        let named = |word: &str| slot.split('.').any(|w| w == word);
        match group_of(slot) {
            Group::Trees => What::Trees,
            Group::Terrain if named("mountain") || named("range") => What::Mountains,
            Group::Terrain if named("hill") => What::Hills,
            group => What::Of(group),
        }
    }

    /// What `brush` makes.
    fn made_by(brush: Brush) -> What {
        match brush.entry() {
            Brush::Mountains => What::Mountains,
            Brush::Hills => What::Hills,
            Brush::Forests => What::Trees,
            _ => What::Everything,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            What::Everything => tr("Everything"),
            What::Mountains => tr("Mountains"),
            What::Hills => tr("Hills"),
            What::Trees => tr("Trees"),
            What::Of(Group::Terrain) => tr("Other terrain"),
            What::Of(group) => group.title(),
            What::Land => tr("Land"),
            What::Ground => tr("Ground colour"),
        }
    }

    /// `n` of them.
    fn counted(self, n: u64) -> String {
        message(&match self {
            What::Mountains => Message::plural("{n} mountain", "{n} mountains", n),
            What::Hills => Message::plural("{n} hill", "{n} hills", n),
            What::Trees => Message::plural("{n} tree", "{n} trees", n),
            What::Everything | What::Of(_) | What::Land | What::Ground => Message::plural("{n} symbol", "{n} symbols", n),
        })
    }
}

/// The tool in hand before the eraser, which `X` goes back to.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Before {
    Select,
    Pan,
    Brush(Brush),
    Steps(StepsKind),
    Symbol(String),
    Label,
}

/// The kinds a layer has, each with its slots.
type Kinds = BTreeMap<What, BTreeSet<String>>;

/// The stroke while the pen is down.
#[derive(Debug)]
struct Stroke {
    path: Vec<[f64; 2]>,
    radius: f64,
    layer: LayerId,
    what: What,
    /// The slots of `what`; none: every kind.
    slots: Option<Vec<String>>,
    /// How many points of `path` were asked about.
    asked: usize,
    /// What is marked, as it was then, and where each stands, in map units, in the order they were marked.
    marked: Shown,
    feet: Vec<(ObjectId, [f64; 2])>,
    /// The map last looked at for marks that no longer hold, and how many did not.
    view: ViewId,
    changed: usize,
    /// Whether symbols of other kinds, and roads, rivers or names, were met along the way.
    others: bool,
    lines: bool,
    /// Whether the stroke reached [`MAX_POINTS`] (said once).
    full: bool,
}

/// The eraser's settings and its stroke.
#[derive(Debug)]
pub struct Erasing {
    pub(crate) what: What,
    /// Map units per reference point of the brushes' radius: its own size, whatever theirs are.
    pub(crate) size: f64,
    stroke: Option<Stroke>,
    before: Option<Before>,
    /// Whether it was said how roads, rivers and names are removed.
    told_lines: bool,
    kinds: RefCell<Option<(ViewId, LayerId, Kinds)>>,
}

impl Default for Erasing {
    fn default() -> Erasing {
        Erasing { what: What::default(), size: 1.0, stroke: None, before: None, told_lines: false, kinds: RefCell::new(None) }
    }
}

impl Erasing {
    pub(crate) fn is_open(&self) -> bool {
        self.stroke.is_some()
    }

    pub(crate) fn open_radius(&self) -> Option<f64> {
        self.stroke.as_ref().map(|s| s.radius)
    }

    /// Withdraws the stroke being drawn; whether there was one.
    pub(crate) fn cancel(&mut self) -> bool {
        self.stroke.take().is_some()
    }

    /// It is put away: `X` takes it from the next tool.
    pub(super) fn put_away(&mut self) {
        self.before = None;
    }

    /// How many symbols the stroke would take so far.
    pub fn marked(&self) -> Option<usize> {
        self.stroke.as_ref().map(|s| s.marked.len())
    }

    /// Where they stand.
    pub(crate) fn feet(&self) -> impl Iterator<Item = [f64; 2]> + '_ {
        self.stroke.iter().flat_map(|s| s.feet.iter().map(|(_, foot)| *foot))
    }
}

impl Editor {
    /// What `what` is called here: everything by the layer it is all of, so it is not taken for all that lies under the brush.
    pub(crate) fn erased_name(&self, what: What) -> String {
        match self.erased_layer() {
            Some(_) if what == What::Everything && self.wash_here().is_some() => tr("All symbols").to_owned(),
            Some((layer, _)) if what == What::Everything => trf("All of {layer}", &[("layer", &layer)]),
            _ if what == What::Ground && self.wash_here().is_some() => tr(self.painted_here()).to_owned(),
            _ => what.name().to_owned(),
        }
    }

    /// What the eraser does now, for the status line: what goes, that no other layer is touched, and the way out.
    pub(crate) fn erase_hint(&self) -> String {
        let what = self.painting.erase.what;
        if let Some(layer) = self.erased_in_one().filter(|_| what == What::Land) {
            return trf("Eraser: takes land away from “{layer}”, other layers stay. Click or drag. Escape cancels.", &[("layer", &layer)]);
        }
        if what == What::Land {
            return tr("Eraser: takes land away, for sea, bays and lakes. Click or drag. Escape cancels.").to_owned();
        }
        if what == What::Ground && self.cell_mu().is_some() {
            return trf("Eraser: takes {what} away, other layers stay. Click or drag. Escape cancels.", &[("what", &tr(self.painted_here()).to_lowercase())]);
        }
        if what == What::Ground {
            return tr("Eraser: takes the ground's colours away, the land stays. Click or drag. Escape cancels.").to_owned();
        }
        let here = match self.erased_layer() {
            Some((layer, _)) if what != What::Everything && what.name() != layer => trf("{what} in {layer}", &[("what", what.name()), ("layer", &layer)]),
            _ => self.erased_name(what),
        };
        trf("Eraser: {what}. What is crossed out goes, other layers stay. Escape cancels.", &[("what", &here)])
    }

    /// The layer the eraser works in: its name, cut short where it is long, and whether there are others beside it to tell it from.
    pub(crate) fn erased_layer(&self) -> Option<(String, bool)> {
        let core = self.active_core()?;
        let several = self.session.view().0?.layer(core).map(crate::app::worked::several)?;
        Some((self.worked_name(core), several))
    }

    /// That name on the bar, in Properties and at the pointer, where there are several.
    pub(crate) fn erased_in_one(&self) -> Option<String> {
        self.erased_layer().filter(|(_, several)| *several).map(|(name, _)| name)
    }

    /// What there is to rub out in that layer: everything, then each kind it has, and the one chosen though none is left.
    pub(crate) fn erasable(&self) -> Vec<What> {
        if self.painting.brush == Some(Brush::Sea) {
            return vec![What::Land, What::Ground];
        }
        let now = self.painting.erase.what;
        let mut all = BTreeSet::from([What::Everything, now]);
        self.with_kinds(|kinds| all.extend(kinds.keys().copied()));
        if self.wash_here().is_some() {
            // Of the symbols there, as one: what is painted is what goes there most.
            all = BTreeSet::from([What::Ground, now]);
            if self.with_kinds(Kinds::is_empty) == Some(false) {
                all.insert(What::Everything);
            }
            return all.into_iter().collect();
        }
        // Of one kind alone, all of the layer and all of that kind are the same.
        if self.with_kinds(|kinds| kinds.len() == 1 && (now == What::Everything || kinds.contains_key(&now))) == Some(true) {
            all = BTreeSet::from([now]);
        }
        all.into_iter().collect()
    }

    /// Why the eraser has nothing to rub out in a layer that holds no symbols, and what to do instead; `None` where it may have.
    pub(crate) fn nothing_to_erase(&self) -> Option<String> {
        let core = self.active_core()?;
        let without = matches!(
            core,
            CoreKind::WorldWater
                | CoreKind::CityWater
                | CoreKind::CityStreets
                | CoreKind::BattleFloors
                | CoreKind::BattleWalls
                | CoreKind::BattleOpenings
                | CoreKind::BattleNotes
        );
        let bare = without && self.painting.brush != Some(Brush::Sea) && self.with_kinds(Kinds::is_empty).unwrap_or(true);
        bare.then(|| {
            trf(
                "The Eraser rubs out symbols, and there are none in {layer}. To take something else away, click it with Select and press Delete.",
                &[("layer", tr(core.english_name()))],
            )
        })
    }

    /// `f` with the kinds the layer has, found once for each view.
    fn with_kinds<R>(&self, f: impl FnOnce(&Kinds) -> R) -> Option<R> {
        let (map, view) = self.session.view();
        let (map, core) = (map?, self.active_core()?);
        let layers = map.layer(core)?;
        let worked = self.worked.within(layers);
        let mut found = self.painting.erase.kinds.borrow_mut();
        if !found.as_ref().is_some_and(|(v, layer, _)| *v == view && *layer == worked) {
            let mut kinds = Kinds::new();
            for object in layers.node(worked)?.objects().iter().filter_map(|&id| map.object(id)) {
                if let Payload::Instance { choice, .. } = object.payload()
                    && !is_tombstone(object)
                    && let Ok(slot) = fantasymapcraft_tools::symbol::slot_of_choice(self.session.packs(), choice)
                {
                    let slots = kinds.entry(What::of(slot.as_str())).or_default();
                    if !slots.contains(slot.as_str()) {
                        slots.insert(slot.as_str().to_owned());
                    }
                }
            }
            *found = Some((view, worked, kinds));
        }
        found.as_ref().map(|(_, _, kinds)| f(kinds))
    }

    /// Chooses what is rubbed out, and says it.
    pub(crate) fn choose_erased(&mut self, what: What) {
        if self.painting.erase.what != what {
            self.lift_pen();
            self.painting.erase.what = what;
            self.say_hint(self.erase_hint(), self.how_to_erase());
        }
    }

    /// `X`: the eraser from any tool, and that tool again from the eraser.
    pub(crate) fn toggle_eraser(&mut self) {
        if !self.painting.brush.is_some_and(Brush::is_eraser) {
            return self.choose_brush(self.eraser_here().unwrap_or(Brush::Eraser));
        }
        match self.painting.erase.before.take() {
            Some(Before::Brush(brush)) => self.choose_brush(brush),
            Some(Before::Steps(kind)) => self.activate_steps(kind),
            Some(Before::Symbol(slot)) => self.arm_symbol(slot),
            Some(Before::Label) => self.take_label_tool(),
            Some(Before::Pan) => self.choose_pan(),
            Some(Before::Select) | None => self.choose_select(),
        }
    }

    /// The Eraser of the active layer.
    pub(crate) fn eraser_here(&self) -> Option<Brush> {
        self.active_core().and_then(Brush::eraser_of)
    }

    /// The tool `X` goes back to: the one in hand, or with an eraser in hand the one it was taken from.
    fn tool_before(&self) -> Before {
        if self.painting.brush.is_some_and(Brush::is_eraser) {
            self.painting.erase.before.clone().unwrap_or(Before::Select)
        } else if let Some(brush) = self.painting.brush {
            Before::Brush(brush)
        } else if let Some(kind) = self.steps.active {
            Before::Steps(kind)
        } else if let Some(slot) = &self.placing {
            Before::Symbol(slot.clone())
        } else if self.labeling.is_some() {
            Before::Label
        } else if self.canvas.pan {
            Before::Pan
        } else {
            Before::Select
        }
    }

    /// Before `eraser` is taken: what it is to rub out first, by the brush in hand, unless it is in hand itself; and the tool to go back
    /// to, which is given back to it with [`Editor::goes_back_to`] once its layer is entered, as that puts every tool away.
    pub(super) fn before_eraser(&mut self, eraser: Brush) -> Before {
        if self.painting.brush != Some(eraser) {
            self.painting.erase.what = match self.painting.brush {
                Some(Brush::Biome) if eraser == Brush::Sea => What::Ground,
                _ if eraser == Brush::Sea => What::Land,
                Some(brush) if brush.washes() => What::Ground,
                None if self.wash_here().is_some() && self.with_kinds(Kinds::is_empty).unwrap_or(true) => What::Ground,
                Some(brush) => What::made_by(brush),
                None => What::Everything,
            };
        }
        self.tool_before()
    }

    /// The brush of the active layer of a Battle map that paints on the ground there.
    fn wash_here(&self) -> Option<Brush> {
        self.active_core().filter(|core| core.map_kind() == fantasymapcraft_doc::MapKind::Battle).and_then(Brush::wash_of)
    }

    /// What is painted on the active layer of a Battle map, a translation key.
    pub(crate) fn painted_here(&self) -> &'static str {
        match self.wash_here() {
            Some(Brush::Water) => "Water",
            Some(Brush::Cliff) => "Cliffs",
            _ => "Ground",
        }
    }

    /// `X` goes back from the eraser to `before`.
    pub(super) fn goes_back_to(&mut self, before: Before) {
        self.painting.erase.before = Some(before);
    }

    /// Takes the eraser from the search, in a layer it works in: the active one, or the first the map has.
    pub(crate) fn take_eraser(&mut self) {
        let before = self.tool_before();
        let here = self.eraser_here().is_some();
        let first = [CoreKind::WorldTerrain, CoreKind::CityGround, CoreKind::BattleProps];
        if !here && let Some(i) = self.cores().iter().position(|core| first.contains(core)) {
            self.enter_layer(i, Focus::Canvas);
        }
        if !self.painting.brush.is_some_and(Brush::is_eraser) {
            self.choose_brush(self.eraser_here().unwrap_or(Brush::Eraser));
        }
        if self.painting.brush.is_some_and(Brush::is_eraser) {
            self.goes_back_to(before);
        }
    }

    /// How it is used, whole.
    pub(crate) fn how_to_erase(&self) -> String {
        let keys = self.keys.chord_words("tool.eraser").unwrap_or_default();
        let how = trf(
            "Eraser ({what}): click or drag over what is to go, or press Space at the cursor to put it down, the arrows to draw and Space or Enter to lift it; [ and ] change the size, F6 reaches what it rubs out, {key} goes back to the tool before.",
            &[("what", &self.erased_name(self.painting.erase.what)), ("key", &keys)],
        );
        if self.painting.erase.what != What::Land {
            return how;
        }
        let of = |layer: String| trf("Takes land away from “{layer}”, other layers stay.", &[("layer", &layer)]);
        let what = self.erased_in_one().map_or_else(|| tr(Brush::Sea.summary()).to_owned(), of);
        format!("{what} {how}")
    }

    /// A frame of the eraser.
    pub(crate) fn draw_erase(&mut self, pens: &[Pen]) {
        for pen in pens {
            match *pen {
                Pen::Down(p) => {
                    self.finish_erase();
                    if self.begin_erase() {
                        self.add_erase_point(p);
                    } else {
                        self.canvas.end_gesture();
                    }
                }
                Pen::Move(p) => self.add_erase_point(p),
                Pen::Up(at) => {
                    if let Some(p) = at {
                        self.add_erase_point(p);
                    }
                    self.finish_erase();
                }
                Pen::Cancel => {
                    if self.painting.erase.cancel() {
                        self.painting.path.clear();
                        self.say(tr("Stroke cancelled."));
                    }
                }
            }
        }
        self.unmark_changed();
        self.mark_erased();
    }

    fn begin_erase(&mut self) -> bool {
        if self.active_core().is_some_and(|core| self.refused_there(core, true)) {
            return false;
        }
        let (map, view) = self.session.view();
        let marked = map.map(|map| self.shown_on(map, [])).unwrap_or_default();
        let Some(layer) = self.active_core().and_then(|core| self.worked_on(map?, core)) else {
            if let Some(none) = self.nothing_to_erase() {
                self.say(none);
            }
            return false;
        };
        let what = self.painting.erase.what;
        let slots = match what {
            What::Everything => None,
            _ => {
                let slots = self.with_kinds(|kinds| kinds.get(&what).cloned()).flatten().unwrap_or_default();
                if slots.is_empty() {
                    self.say(trf("Nothing to rub out: this layer has none of “{what}”.", &[("what", what.name())]));
                    return false;
                }
                // A layer with more kinds of one group than a stroke names does not exist; were there one, a second stroke takes them.
                Some(slots.into_iter().take(MAX_KINDS).collect())
            }
        };
        // Said again as the pen goes down: what was said of the stroke before stands there till then.
        self.say_hint(self.erase_hint(), self.how_to_erase());
        let radius = super::spray::RADIUS_PT * self.painting.erase.size;
        self.painting.path.clear();
        self.painting.erase.stroke = Some(Stroke {
            path: Vec::new(),
            radius,
            layer,
            what,
            slots,
            asked: 0,
            marked,
            feet: Vec::new(),
            view,
            changed: 0,
            others: false,
            lines: false,
            full: false,
        });
        true
    }

    fn add_erase_point(&mut self, p: [f64; 2]) {
        let Some(s) = self.painting.erase.stroke.as_mut() else { return };
        if s.path.last() == Some(&p) {
            return;
        }
        if s.path.len() >= MAX_POINTS {
            if !std::mem::replace(&mut s.full, true) {
                self.warn(tr("This stroke is as long as one can be, so it grows no further: lift the pen, then go on with another."));
            }
            return;
        }
        s.path.push(p);
        self.painting.path.push(p);
    }

    /// The parameters of both commands for `path`.
    fn erase_params(s: &Stroke, path: &[[f64; 2]]) -> Value {
        let mut p = json!({ "path": path, "radius": s.radius, "layer": s.layer.0.raw() });
        match &s.slots {
            Some(slots) => p["slots"] = json!(slots),
            None => p["every_kind"] = json!(true),
        }
        p
    }

    /// Takes the mark off what is no longer as it was when it was marked: moved, changed or gone by an undo or another program.
    fn unmark_changed(&mut self) {
        let (map, view) = self.session.view();
        let Some(s) = self.painting.erase.stroke.as_mut().filter(|s| s.view != view) else { return };
        s.view = view;
        let gone = map.map(|map| s.marked.let_go_changed(map)).unwrap_or_default();
        if !gone.is_empty() {
            s.feet.retain(|(id, _)| !gone.contains(id));
            s.changed += gone.len();
        }
    }

    /// Marks what stands under the part of the way that is new. A refusal (a locked or hidden layer) is said and ends the stroke.
    fn mark_erased(&mut self) {
        let Some(s) = self.painting.erase.stroke.as_ref().filter(|s| s.asked < s.path.len()) else { return };
        // From the last point asked about, so the way between is not left out.
        let params = Self::erase_params(s, &s.path[s.asked.saturating_sub(1)..]);
        let authority = self.authority();
        let cancel = fantasymapcraft_derive::CancelToken::new();
        let call = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &fantasymapcraft_derive::NoProgress };
        let registry = self.registry.clone();
        let found = match registry.admit(&mut self.session, "object.erase_preview", params, &call) {
            Ok(Admission::Done(outcome)) => outcome.value,
            Ok(Admission::Pending { .. }) => return,
            Err(r) => {
                let why = self.told(&r.error.message());
                self.painting.erase.cancel();
                self.painting.path.clear();
                self.canvas.end_gesture();
                self.warn(why);
                return;
            }
        };
        let Some(map) = self.session.view().0 else { return };
        let foot = |id: ObjectId| match map.object(id)?.payload() {
            Payload::Instance { xform, .. } => {
                let (x, y) = xform.point().to_mu();
                Some((id, [x.0, y.0]))
            }
            _ => None,
        };
        let ids = found["would_erase"].as_array().into_iter().flatten().filter_map(Value::as_u64).filter_map(ObjectId::from_raw);
        // What stands beside the page where nothing is drawn is not seen going: it stays.
        let seen = |at: [f64; 2]| self.canvas.select.shows(map, at);
        let new: Vec<_> = ids.filter_map(foot).filter(|(_, at)| seen(*at)).collect();
        let some = |of: &str| found[of].as_u64().is_some_and(|n| n > 0);
        if let Some(s) = self.painting.erase.stroke.as_mut() {
            s.asked = s.path.len();
            let added = s.marked.add(map, new.iter().map(|(id, _)| *id));
            s.feet.extend(new.into_iter().filter(|(id, _)| added.contains(id)));
            s.others |= some("other_kinds");
            s.lines |= some("lines") || some("names");
        }
    }

    /// Pen-up: what is marked goes, in one undo step.
    pub(crate) fn finish_erase(&mut self) {
        self.unmark_changed();
        self.mark_erased();
        let Some(s) = self.painting.erase.stroke.take() else { return };
        if !self.is_map_shown(&s.marked) {
            self.painting.path.clear();
            return self.say_called_off(tr("Another map was opened, so the stroke took nothing."));
        }
        self.painting.path.clear();
        // Said once: from then on it is known.
        let tell = s.lines && !self.painting.erase.told_lines;
        self.painting.erase.told_lines |= s.lines;
        let how = tr("Roads, rivers and names are not rubbed out: with Select (V), click one and press Delete.");
        let more = if tell { format!(" {how}") } else { String::new() };
        let stay = |n: usize| {
            let said = message(&Message::plural(
                "{n} that was marked was changed meanwhile, so it stays.",
                "{n} that were marked were changed meanwhile, so they stay.",
                n as u64,
            ));
            if n > 0 { format!(" {said}") } else { String::new() }
        };
        if s.marked.is_empty() {
            let said = if s.changed > 0 {
                format!("{}{}", tr("Nothing rubbed out."), stay(s.changed))
            } else if s.others {
                trf(
                    "Nothing rubbed out: what stands there is not of “{what}”. “{all}” takes it too.",
                    &[("what", s.what.name()), ("all", &self.erased_name(What::Everything))],
                )
            } else {
                tr("Nothing rubbed out: no symbol of this layer stands there, by its foot.").to_owned()
            };
            return self.say(said + &more);
        }
        // Those marked and no others, whatever stands under the way by now.
        let mut params = Self::erase_params(&s, &s.path);
        params["only"] = json!(s.marked.ids().iter().map(|id| id.raw()).collect::<Vec<_>>());
        let Some(value) = self.edit("object.erase", params) else { return };
        let count = s.what.counted(value["count"].as_u64().unwrap_or(0));
        let stay = stay(s.changed + value["missed"].as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(0));
        if let Some(tx) = self.pending.last().map(|p| p.tx) {
            self.linger_marks(tx, s.feet.into_iter().map(|(_, foot)| foot).collect());
        }
        // What the canvas would say of the same symbols leaving the selection.
        self.acted_edit(trf("Rubbed out {count}.", &[("count", &count)]) + &stay + &more);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::spray::{KINDS, spray_slots};

    /// Whatever a brush sprays, of its usual kind or another, is of the kind the eraser taken from it rubs out; where it sprays several, as the
    /// Rocks brush of a Battle map does, that is everything.
    #[test]
    fn each_kind_a_brush_sprays_is_of_the_kind_the_eraser_takes_from_it() {
        let packs: Vec<_> = fantasymapcraft_tools::packs::host_packs().unwrap().to_vec();
        for brush in KINDS {
            let mode = if brush == Brush::Rocks { fantasymapcraft_pack::Mode::Battle } else { fantasymapcraft_pack::Mode::World };
            let slots = spray_slots(brush, &packs, mode).unwrap();
            let kinds: BTreeSet<What> = slots.iter().map(|slot| What::of(slot)).collect();
            let all = if kinds.len() > 1 { BTreeSet::from([What::Everything]) } else { kinds };
            assert_eq!(all, BTreeSet::from([What::made_by(brush)]), "{brush:?}: {slots:?}");
        }
    }
}
