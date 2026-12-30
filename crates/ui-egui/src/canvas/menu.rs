//! The menu a right-click opens, whatever tool is in hand (by keyboard the context-menu key, and Shift F10 but with a brush in hand, for
//! the object that has the keyboard, else at the keyboard cursor): what can be
//! done with the object under the pointer, the one a click there would select, or on empty ground what the tool offers: the
//! active layer's brushes ([`super::picker`]), else its points and Put away, Paste and Select all.
//!
//! The object is selected as the menu opens, so it is seen which one is meant and every entry goes for it; one of several selected
//! keeps them all. The tool stays in hand until an entry needs Select. Where no hit index serves the view (a brush in hand builds
//! none), one is asked for and the menu opens once it is there; a press or Escape before that calls it off.
//!
//! **What it names is what it acts on.** It holds the objects it was opened for ([`crate::app::shown`]). It closes, saying so, once
//! one of them has changed or gone, and an entry is done with them alone, whatever is selected by then. The map's keys stop at it:
//! those of an entry do that entry, those that would change the map, the selection or the tool do nothing until it is closed.
//!
//! Up and Down go round the entries, Enter does one, Escape closes and gives the keyboard back; a press elsewhere closes it too.

use egui::{Id, Pos2, RichText};
use fantasymapcraft_base::ObjectId;
use fantasymapcraft_derive::ViewId;
use fantasymapcraft_doc::{CoreKind, Map, Payload};

use super::brush::Brush;
use super::select::{Under, label};
use crate::app::shown::{Became, Moment, Shown};
use crate::app::to_layer::To;
use crate::app::{Editor, Focus, Lead};
use crate::i18n::{tr, trf};
use crate::panels::rooms::RoomAct;
use crate::theme::Tokens;

/// How wide it is within its margin, in points.
const WIDTH: f32 = 264.0;
/// The room round what it is about that it keeps clear of, for the marks round it.
const CLEAR: f32 = 14.0;
/// The largest thing it opens beside, in points: beside a larger one it would be far from where it was asked for.
const LARGEST: f32 = 240.0;

/// What an entry does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Do {
    EnterLayer(usize),
    Points,
    /// Properties, at the control led to.
    Set(Lead),
    /// Another drawing of the symbol's kind.
    Swap(ObjectId),
    /// A tool of the active layer.
    Tool(&'static str),
    Properties,
    Duplicate,
    Delete,
    Like,
    /// The layers it can go to, as a menu in this one's place.
    Layers,
    ToLayer(To),
    /// Something of the room selected.
    Room(crate::panels::rooms::RoomAct),
    /// The tool that puts doors and windows in walls.
    Opening,
    Unlock(ObjectId),
    Brushes,
    Finish,
    RemovePoint,
    PutAway,
    Eraser,
    Paste,
    SelectAll,
}

impl Do {
    /// Whether it is done with the objects the menu is about, as the selection.
    fn takes_the_selection(self) -> bool {
        matches!(self, Do::Points | Do::Set(_) | Do::Properties | Do::Duplicate | Do::Delete | Do::Like | Do::Layers | Do::ToLayer(_) | Do::Room(_))
    }
}

/// An entry: its words, the command whose keys stand at its end, and what it does. A rule stands before the first of a group.
struct Entry {
    words: String,
    keys: Option<&'static str>,
    what: Do,
    rule: bool,
}

impl Entry {
    fn new(words: impl Into<String>, keys: Option<&'static str>, what: Do) -> Entry {
        Entry { words: words.into(), keys, what, rule: false }
    }
}

/// The open menu.
pub(crate) struct Menu {
    at: Pos2,
    /// What it is for: "Trail, road · Places".
    title: String,
    /// The objects it is about, as they were when it opened; none on empty ground.
    about: Shown,
    /// The rooms of the Battle map's plan it is about too.
    rooms: Vec<u64>,
    /// Whether it is about the wall of the plan selected alone.
    of_wall: bool,
    /// Those rooms, or that wall, as they were when it opened.
    part: Option<PartOf>,
    /// The map they were last looked at on ([`Editor::became_of`]).
    view: ViewId,
    entries: Vec<Entry>,
    entered: bool,
    /// What had the keyboard before.
    return_to: Option<Id>,
    said: Option<String>,
}

/// What of a Battle map's plan a menu is about.
struct PartOf {
    /// The plan, for whether it can still be edited.
    plan: Shown,
    rooms: Vec<u64>,
    wall: Option<u64>,
    /// They as they were, without the rest of the plan.
    was: fantasymapcraft_doc::WallPlan,
}

/// A menu asked for: where on the map, and where on screen.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Asked {
    pub map: [f64; 2],
    pub at: Pos2,
    /// The object that has the keyboard, whatever lies over it there.
    pub object: Option<ObjectId>,
    /// The map it was asked on: what lies there after an undo or another program's edit is not what was pointed at.
    pub moment: Moment,
}

/// Where a menu asked for at `at` opens to leave `thing` seen on the canvas `within`: to its right, else to its left; where `at` is when
/// it has room at neither side or is too large.
fn beside(thing: egui::Rect, at: Pos2, within: egui::Rect) -> Pos2 {
    let wide = WIDTH + 18.0;
    if thing.width().max(thing.height()) > LARGEST || !thing.contains(at) {
        at
    } else if thing.right() + wide <= within.right() {
        Pos2::new(thing.right(), at.y)
    } else if thing.left() - wide >= within.left() {
        Pos2::new(thing.left() - wide, at.y)
    } else {
        at
    }
}

/// The object `id` as a menu is told of it.
fn under_keyboard(map: &Map, id: ObjectId) -> Under {
    let core = crate::app::cores_of(map, &[id]).into_iter().next().map(|(_, core)| core);
    Under::Object((id, core, super::points::is_object_locked(map, id)))
}

impl Editor {
    /// Asks for the menu at `at` on screen, or by keyboard (`None`) at the keyboard cursor.
    pub(crate) fn ask_menu(&mut self, at: Option<Pos2>) {
        if self.session.map().is_none() {
            return;
        }
        self.search = None;
        self.canvas.select.set_preview(None);
        self.canvas.menu = None;
        let by_keyboard = at.is_none();
        let map = at.map_or(self.canvas.cursor, |p| self.canvas.on_screen().map(p));
        let at = at.unwrap_or_else(|| self.canvas.screen_of(self.canvas.cursor));
        let object = self.canvas.nodes.focus.map(|(id, _)| id).filter(|_| by_keyboard);
        self.canvas.asked = Some(Asked { map, at, object, moment: self.moment() });
    }

    /// Opens the menu asked for once what is under it is known.
    pub(crate) fn answer_menu(&mut self) {
        let Some(asked) = self.canvas.asked else { return };
        if asked.moment != self.moment() {
            self.canvas.asked = None;
            return self.say_called_off(tr("The map changed before the menu could open: click again."));
        }
        let on = self.canvas.on_screen();
        let Some(map) = self.session.drawn_view().0.cloned() else { return };
        let named = asked.object.filter(|id| map.object(*id).is_some());
        let (mut room, mut wall) = (None, None);
        let under = match named.map_or_else(|| self.canvas.select.under(&map, asked.map, &on), |id| under_keyboard(&map, id)) {
            Under::Waits => return,
            Under::Nothing => None,
            Under::Object(hit) => Some(hit),
            Under::Room(hit) => {
                room = Some(hit);
                None
            }
            Under::Wall(hit) => {
                wall = Some(hit);
                None
            }
        };
        self.canvas.asked = None;
        // What had the keyboard before a picker that was open stays what gets it back.
        let mut about = Vec::new();
        let before =
            if under.is_none() && room.or(wall).is_none() && self.has_brushes() { None } else { self.canvas.picker.take().and_then(|p| p.return_to.flatten()) };
        let (mut rooms, mut of_wall) = (Vec::new(), false);
        let (title, entries) = match under {
            None if let Some((plan, id, locked)) = room => {
                let named = self.room_entries(&map, plan, id, locked);
                if !locked {
                    let chosen = self.canvas.select.chosen();
                    (about, rooms) = (chosen.ids, chosen.rooms);
                }
                named
            }
            None if let Some((plan, id, locked)) = wall => {
                of_wall = !locked;
                self.wall_entries(&map, plan, id, locked)
            }
            Some((id, core, locked)) => {
                let named = self.object_entries(&map, id, core, locked);
                // One of several selected is about them all, as its title says.
                (about, rooms) = if self.canvas.select.contains(id) {
                    let chosen = self.canvas.select.chosen();
                    (chosen.ids, chosen.rooms)
                } else {
                    (vec![id], Vec::new())
                };
                named
            }
            None if self.has_brushes() && !self.steps.is_active() && self.placing.is_none() && self.labeling.is_none() => {
                return self.open_picker(Some(asked.at));
            }
            None => (self.tool_title(), self.tool_entries()),
        };
        // It never opens to offer nothing: the status line says what a click does instead.
        if entries.is_empty() {
            let words = match self.active_core() {
                Some(core) if self.select_in_hand() => trf(
                    "Nothing to do here in the {layer} layer. {hint}",
                    &[("layer", tr(core.english_name())), ("hint", &self.canvas.select.settings.mode.hint(&self.canvas.select.finish_chord))],
                ),
                _ => tr("Nothing to do here.").to_owned(),
            };
            return self.say(words);
        }
        let said = trf("Menu: {title}. The arrows choose, Enter does it, Escape closes.", &[("title", &title)]);
        // Beside what it is about, so that is seen while one chooses.
        let at = self
            .canvas
            .select
            .box_round(&about)
            .map_or(asked.at, |b| beside(self.canvas.on_screen().screen_rect(b).expand(CLEAR), asked.at, self.canvas.on_screen().rect));
        let about = self.shown_on(&map, about);
        let part = room.or(wall).filter(|(.., locked)| !locked).and_then(|(plan, id, _)| {
            let (rooms, wall) = (rooms.clone(), of_wall.then_some(id));
            let was = fantasymapcraft_tools::room_carry::part(&map, &rooms, wall)?;
            Some(PartOf { plan: self.shown_on(&map, [plan]), rooms, wall, was })
        });
        self.canvas.menu =
            Some(Menu { at, title, about, rooms, of_wall, part, view: ViewId(0), entries, entered: false, return_to: before, said: Some(said.clone()) });
        self.say(said);
    }

    /// Room `id` of the plan `plan` as a menu has it.
    fn room_entries(&mut self, map: &Map, plan: ObjectId, id: u64, locked: bool) -> (String, Vec<Entry>) {
        let mut title = super::rooms::room_label(map, id);
        let mut entries = Vec::new();
        if locked {
            title = trf("{name}, locked", &[("name", &title)]);
            // The rooms and walls are locked together where they are one object locked by itself.
            if map.object(plan).is_some_and(|o| o.locked()) {
                entries.push(Entry::new(tr("Unlock"), None, Do::Unlock(plan)));
            }
        } else {
            if !self.canvas.select.rooms().contains(&id) {
                self.canvas.select.pick_room(map, plan, id, false);
            }
            let several = self.canvas.select.len();
            if several > 1 {
                title = trf("{n} selected objects", &[("n", &crate::i18n::integer(several as u64))]);
            }
            entries.push(Entry::new(tr("Properties"), None, Do::Properties));
            entries.push(Entry::new(tr("Duplicate"), Some("edit.duplicate"), Do::Duplicate));
            entries.push(Entry::new(tr("Move to layer…"), None, Do::Layers));
            if several == 1 {
                entries.push(Entry { rule: true, ..Entry::new(tr("Join with another room…"), None, Do::Room(RoomAct::Join)) });
                entries.push(Entry::new(tr("Cut a shape out…"), None, Do::Room(RoomAct::Cut)));
                entries.push(Entry::new(tr("Split in two…"), None, Do::Room(RoomAct::Split)));
            }
            entries.push(Entry { rule: true, ..Entry::new(self.canvas.select.like_words(map), Some("edit.select_like"), Do::Like) });
            entries.push(Entry { rule: true, ..Entry::new(tr("Delete"), Some("edit.delete"), Do::Delete) });
        }
        self.end_with_tool(&mut entries);
        (title, entries)
    }

    /// Wall `id` of the plan `plan` as a menu has it.
    fn wall_entries(&mut self, map: &Map, plan: ObjectId, id: u64, locked: bool) -> (String, Vec<Entry>) {
        let mut title = super::rooms::wall_label(map, id);
        let mut entries = Vec::new();
        if locked {
            title = trf("{name}, locked", &[("name", &title)]);
        } else {
            if self.canvas.select.wall() != Some((plan, id)) {
                self.canvas.select.pick_wall(map, plan, id);
            }
            entries.push(Entry::new(tr("Properties"), None, Do::Properties));
            entries.push(Entry::new(tr("Put in a door or window"), None, Do::Opening));
            // One of a room's goes only with the room.
            if fantasymapcraft_tools::rooms::plan_of(map).is_some_and(|p| p.walls.iter().any(|w| w.id == id && w.free)) {
                entries.push(Entry::new(tr("Delete"), Some("edit.delete"), Do::Delete));
            }
        }
        self.end_with_tool(&mut entries);
        (title, entries)
    }

    /// Ends `entries` with what the tool in hand has besides.
    fn end_with_tool(&self, entries: &mut Vec<Entry>) {
        let mut tool = self.tool_entries();
        // What the empty ground offers is not about the thing.
        tool.retain(|e| !matches!(e.what, Do::Tool(_) | Do::Eraser | Do::Paste | Do::SelectAll));
        if let Some(first) = tool.first_mut() {
            first.rule = true;
        }
        entries.extend(tool);
    }

    fn object_entries(&mut self, map: &Map, id: ObjectId, core: Option<CoreKind>, locked: bool) -> (String, Vec<Entry>) {
        let layer = core.map_or("", |c| tr(c.english_name()));
        let place = crate::app::holders(map, &[id]).first().map(|(_, core, layer)| crate::app::to_layer::place_name(map, *core, Some(*layer)));
        let mut title = format!("{} · {}", label(map, id, core), place.unwrap_or_default());
        let mut entries = Vec::new();
        let elsewhere = core.and_then(|core| self.tab_with(core)).filter(|i| *i != self.layer);
        // With “Only the active layer” nothing of another layer is selected: its layer is what can be gone to.
        let kept_out = elsewhere.is_some() && self.canvas.select.settings.only_active;
        if locked {
            title = trf("{name}, locked", &[("name", &title)]);
            if map.object(id).is_some_and(|o| o.locked()) {
                entries.push(Entry::new(tr("Unlock"), None, Do::Unlock(id)));
            }
        } else if !kept_out {
            if !self.canvas.select.contains(id) {
                self.canvas.select.replace(map, &[id]);
            }
            self.canvas.select.chosen_now = true;
            let several = self.canvas.select.len();
            if several > 1 {
                title = trf("{n} selected objects", &[("n", &crate::i18n::integer(several as u64))]);
            }
            // What is most often done with such a thing, first.
            let kind = if several == 1 { map.object(id).map(|o| o.payload()) } else { None };
            match kind {
                Some(Payload::Line(_)) => {
                    entries.push(Entry::new(tr("Edit points"), Some("edit.points"), Do::Points));
                    entries.push(Entry::new(tr("Width…"), None, Do::Set(Lead::Width)));
                }
                Some(Payload::Label(_)) => {
                    entries.push(Entry::new(tr("Change the text…"), None, Do::Set(Lead::Text)));
                    entries.push(Entry::new(tr("Size…"), None, Do::Set(Lead::Size)));
                }
                Some(Payload::Instance { .. }) => {
                    if self.another_drawing(id).is_some() {
                        entries.push(Entry::new(tr("Change the picture"), None, Do::Swap(id)));
                    }
                    entries.push(Entry::new(tr("Size…"), None, Do::Set(Lead::Size)));
                }
                _ => {}
            }
            entries.push(Entry::new(tr("Properties"), None, Do::Properties));
            // The frame, the title box, the scale bar and the key are one of a kind: they are not copied and nothing is like them.
            let one_of_a_kind = matches!(kind, Some(Payload::Decoration(_)));
            if !one_of_a_kind {
                entries.push(Entry::new(tr("Duplicate"), Some("edit.duplicate"), Do::Duplicate));
            }
            if !one_of_a_kind || self.places_for(&self.canvas.select.ids()).is_some() {
                entries.push(Entry::new(tr("Move to layer…"), None, Do::Layers));
            }
            entries.push(Entry::new(tr("Delete"), Some("edit.delete"), Do::Delete));
            if !one_of_a_kind {
                entries.push(Entry { rule: true, ..Entry::new(self.canvas.select.like_words(map), Some("edit.select_like"), Do::Like) });
            }
        }
        if let Some(i) = elsewhere {
            entries.push(Entry::new(trf("Go to the {layer} layer", &[("layer", layer)]), None, Do::EnterLayer(i)));
        }
        let mut tool = self.tool_entries();
        // What the empty ground offers is not about the thing.
        tool.retain(|e| !matches!(e.what, Do::Tool(_) | Do::Eraser | Do::Paste | Do::SelectAll));
        if self.has_brushes() && self.painting.brush.is_some() {
            tool.insert(0, Entry::new(tr("Brushes and size…"), None, Do::Brushes));
        }
        if let Some(first) = tool.first_mut() {
            first.rule = true;
        }
        entries.extend(tool);
        (title, entries)
    }

    /// What the tool in hand is called, for its menu.
    fn tool_title(&self) -> String {
        if let Some(kind) = self.steps.active {
            return self.steps_name(kind).to_owned();
        }
        if let Some(brush) = self.painting.brush {
            return tr(brush.name()).to_owned();
        }
        if let Some(slot) = &self.placing {
            return trf("Place: {symbol}", &[("symbol", &crate::panels::library::slot_label(slot))]);
        }
        if self.labeling.is_some() {
            return self.label_tool().to_owned();
        }
        self.active_core().map_or_else(String::new, |c| trf("{layer} layer", &[("layer", tr(c.english_name()))]))
    }

    fn tool_entries(&self) -> Vec<Entry> {
        let mut entries = Vec::new();
        if let Some(kind) = self.steps.active {
            if !kind.acts_at_once() && !self.steps.points.is_empty() {
                if self.steps.points.len() >= self.steps.least_points() {
                    entries.push(Entry::new(tr(kind.finish_label()), None, Do::Finish));
                }
                entries.push(Entry::new(tr("Remove last point"), None, Do::RemovePoint));
            }
            entries.push(Entry::new(tr("Put the tool away"), None, Do::PutAway));
        } else if self.placing.is_some() || self.labeling.is_some() || self.painting.brush.is_some() {
            entries.push(Entry::new(tr("Put the tool away"), None, Do::PutAway));
        }
        // With Select in hand, the tools that make something here.
        if self.select_in_hand() {
            for id in self.tray_tools() {
                if let Some(does) = self.tool_does(id) {
                    entries.push(Entry::new(does, None, Do::Tool(id)));
                }
            }
        }
        if let Some(eraser) = self.eraser_here().filter(|b| self.painting.brush != Some(*b)) {
            let does = if eraser == Brush::Sea { tr("Erase land") } else { tr("Erase symbols") };
            entries.push(Entry::new(does, Some("tool.eraser"), Do::Eraser));
        }
        if self.clipboard.is_some() {
            entries.push(Entry::new(tr("Paste"), Some("edit.paste"), Do::Paste));
        }
        let any = self.active_core().and_then(|core| self.session.view().0?.layer(core)).is_some_and(|l| l.nodes.iter().any(|n| !n.objects().is_empty()));
        if any {
            entries.push(Entry::new(tr("Select all in the layer"), Some("edit.select_all"), Do::SelectAll));
        }
        entries
    }

    /// Why what `menu` is about is no longer as it was when it opened: its objects, or its rooms or its wall whatever else of the plan changed.
    fn menu_became(&self, menu: &Menu) -> Option<Became> {
        if let Some(became) = self.became_of(&menu.about) {
            return Some(became);
        }
        let part = menu.part.as_ref()?;
        match self.became_of(&part.plan)? {
            Became::Changed => {
                let now = self.session.view().0.and_then(|map| fantasymapcraft_tools::room_carry::part(map, &part.rooms, part.wall));
                match now {
                    None => Some(Became::Gone),
                    Some(now) => (now != part.was).then_some(Became::Changed),
                }
            }
            became => Some(became),
        }
    }

    /// Does what the menu's entry `what` says, with what the menu names and nothing else.
    fn do_entry(&mut self, what: Do, menu: &Menu) {
        self.focus = Some(Focus::Canvas);
        if let Some(became) = self.menu_became(menu) {
            return self.say_menu_outdated(menu, became);
        }
        let at = menu.at;
        let about = crate::canvas::select::Chosen { ids: menu.about.ids(), rooms: menu.rooms.clone() };
        if what.takes_the_selection() && !menu.of_wall && self.canvas.select.chosen() != about {
            // Selected otherwise since, by a client's edit say.
            let Some(map) = self.session.view().0.cloned() else { return };
            self.canvas.select.select_rooms(&map, &about.rooms, &about.ids);
        }
        match what {
            Do::EnterLayer(i) => self.enter_layer_for_selection(i, Focus::Canvas),
            Do::Points => self.enter_point_editing(),
            Do::Properties => {
                if !self.select_in_hand() {
                    self.choose_select();
                }
                self.open_properties();
            }
            Do::Set(lead) => {
                if !self.select_in_hand() {
                    self.choose_select();
                }
                self.open_properties();
                self.focus = None;
                self.props.lead = Some(lead);
            }
            Do::Swap(id) => self.swap_drawing(id),
            Do::Tool(id) => self.activate_tool(id),
            Do::Duplicate => self.duplicate_selection(),
            Do::Delete => self.delete_selection(),
            Do::Like => {
                // They are seen selected, and what comes next is theirs.
                if !self.select_in_hand() {
                    self.choose_select();
                }
                self.select_like();
            }
            Do::Layers => self.offer_layers(menu),
            Do::ToLayer(to) => self.move_to_layer(&about.ids, to),
            Do::Room(act) => self.do_with_room(act),
            Do::Opening => self.activate_tool("battle.opening"),
            Do::Unlock(id) => {
                if self.edit("object.set_locked", serde_json::json!({ "ids": [id.raw()], "locked": false })).is_some() {
                    self.say_edit(tr("Unlocked: a click selects it again."));
                }
            }
            Do::Brushes => self.open_picker(Some(at)),
            Do::Finish => self.finish_steps(),
            Do::RemovePoint => self.remove_steps_point(),
            Do::PutAway => {
                if self.steps.is_active() {
                    self.cancel_steps();
                } else {
                    self.choose_select();
                }
            }
            Do::Eraser => self.choose_brush(self.eraser_here().unwrap_or(Brush::Eraser)),
            Do::Paste => self.paste(),
            Do::SelectAll => self.select_all(),
        }
    }

    /// The layers that can take what `menu` is about, as a menu where that was; the one all of it is in is not among them.
    fn offer_layers(&mut self, menu: &Menu) {
        let ids = menu.about.ids();
        let Some(places) = self.places_for(&ids) else { return self.say_staying(&ids) };
        let mut entries: Vec<Entry> =
            places.all.into_iter().filter(|p| Some(p.to) != places.now).map(|p| Entry::new(p.name, None, Do::ToLayer(p.to))).collect();
        if let Some(last) = entries.last_mut() {
            last.rule = true;
        }
        let Some(map) = self.session.view().0 else { return };
        let what = match Self::would_go(map, &ids, None) {
            Ok(what) => what,
            Err(why) => return self.warn(why),
        };
        let title = match places.now {
            Some(_) => trf("Move {what} from {here} to", &[("what", &what), ("here", &places.here[1])]),
            None => trf("Move {what} to", &[("what", &what)]),
        };
        let said = trf("Menu: {title}. The arrows choose, Enter does it, Escape closes.", &[("title", &title)]);
        self.canvas.menu = Some(Menu {
            at: menu.at,
            title,
            about: menu.about.clone(),
            rooms: menu.rooms.clone(),
            of_wall: false,
            part: None,
            view: ViewId(0),
            entries,
            entered: false,
            return_to: menu.return_to,
            said: Some(said.clone()),
        });
        self.focus = None;
        self.say(said);
    }

    /// A seed that gives symbol `id` another drawing of its kind; none where there is but one.
    fn another_drawing(&self, id: ObjectId) -> Option<u64> {
        use fantasymapcraft_derive::{Budget, CancelToken, NoProgress, Resolved, Resolver, Work};
        use fantasymapcraft_doc::SymbolChoice;
        let map = self.session.view().0?;
        let Payload::Instance { choice, .. } = map.object(id)?.payload() else { return None };
        // As the swap takes it: of a kind its pack keeps for maps that have it, one of what that offers instead.
        let slot = match fantasymapcraft_tools::symbol::instead_of_choice(map, self.session.packs(), choice) {
            Some(instead) => instead,
            None => fantasymapcraft_tools::symbol::slot_of_choice(self.session.packs(), choice).ok()?,
        };
        let slot = fantasymapcraft_tools::symbol::slot_ref(&slot).ok()?;
        let mut resolver = Resolver::of(Some(map), self.session.packs(), self.session.look()?);
        let (cancel, mode) = (CancelToken::new(), crate::panels::library::mode_of(map.kind()));
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let mut drawn = |choice: &SymbolChoice| match resolver.resolve(self.session.packs(), mode, choice, &mut work) {
            Ok(Resolved::Art { symbol, .. }) => Some(symbol.id().clone()),
            _ => None,
        };
        let now = drawn(choice)?;
        let first = self.place_seed();
        let mut seeds = (0..64).map(|n| first.wrapping_add(n));
        seeds.find(|seed| {
            let other = SymbolChoice::Slot { slot: slot.clone(), variant_seed: fantasymapcraft_base::Seed(*seed) };
            drawn(&other).is_some_and(|id| id != now)
        })
    }

    fn swap_drawing(&mut self, id: ObjectId) {
        let Some(seed) = self.another_drawing(id) else { return };
        self.place_seq = self.place_seq.wrapping_add(1);
        if self.edit("symbol.swap", serde_json::json!({ "ids": [id.raw()], "seed": seed })).is_some() {
            self.acted_edit(tr("Another drawing of the same kind.").to_owned());
        }
    }

    /// The menu, over the canvas, while it is open.
    pub(crate) fn menu_ui(&mut self, ctx: &egui::Context) {
        if self.canvas.menu.is_none() {
            return;
        }
        if self.session.map().is_none() || self.prompt.is_some() || self.screen_shown() {
            self.canvas.menu = None;
            return;
        }
        // Looked at once for each map there is to see.
        let view = self.session.view().1;
        let became = self.canvas.menu.as_ref().filter(|m| m.view != view).and_then(|m| self.menu_became(m));
        if let Some(menu) = self.canvas.menu.as_mut() {
            menu.view = view;
        }
        if let Some(became) = became
            && let Some(menu) = self.canvas.menu.take()
        {
            self.focus = Some(Focus::Canvas);
            return self.say_menu_outdated(&menu, became);
        }
        let dismissed = std::mem::take(&mut self.canvas.dismissed);
        let escape = !dismissed && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let Some(mut menu) = self.canvas.menu.take() else { return };
        if dismissed || escape {
            match menu.return_to.filter(|_| escape) {
                Some(id) => ctx.memory_mut(|m| m.request_focus(id)),
                None => self.focus = Some(Focus::Canvas),
            }
            return self.menu_closed(&menu);
        }
        let enter = !std::mem::replace(&mut menu.entered, true);
        if enter {
            menu.return_to = menu.return_to.or_else(|| ctx.memory(|m| m.focused()));
        }
        let t = Tokens::get(ctx);
        let (mut chosen, mut ids) = (None, Vec::new());
        // On the canvas: the status line under it says how the menu is used.
        let within = self.canvas.on_screen().rect;
        let area = egui::Area::new(Id::unique("canvas-menu")).order(egui::Order::Foreground).fixed_pos(menu.at).constrain_to(within).show(ctx, |ui| {
            egui::Frame::new().fill(t.raised).stroke(egui::Stroke::new(1.0, t.card_border)).corner_radius(t.radius).inner_margin(8.0).show(ui, |ui| {
                ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                    n.set_role(egui::accesskit::Role::Menu);
                    n.set_label(menu.title.clone());
                });
                ui.set_width(WIDTH);
                // What it is about, not a thing to choose: small and dim, on the far side of a rule.
                ui.add(egui::Label::new(RichText::new(&menu.title).color(t.text_dim).small()).wrap());
                ui.separator();
                ui.spacing_mut().item_spacing.y = 2.0;
                for entry in &menu.entries {
                    if entry.rule {
                        ui.separator();
                    }
                    let keys = entry.keys.and_then(|c| self.keys.chord(ui.ctx(), c)).unwrap_or_default();
                    let button = egui::Button::new(entry.words.as_str()).shortcut_text(RichText::new(&keys).color(t.text_dim)).wrap();
                    let r = ui.add_sized(egui::vec2(ui.available_width(), ui.spacing().interact_size.y), button.frame_when_inactive(false));
                    ui.ctx().accesskit_node_builder(r.id, |n| {
                        n.set_role(egui::accesskit::Role::MenuItem);
                        n.set_label(entry.words.as_str());
                        if !keys.is_empty() {
                            n.set_keyboard_shortcut(keys.as_str());
                        }
                    });
                    if r.has_focus() {
                        ui.painter().rect_stroke(r.rect, t.r(), egui::Stroke::new(2.0, t.marker), egui::StrokeKind::Inside);
                    }
                    if enter && ids.is_empty() {
                        r.request_focus();
                    }
                    ids.push(r.id);
                    if r.clicked() {
                        chosen = Some(entry.what);
                    }
                }
            });
        });
        if let Some(what) = chosen {
            return self.do_entry(what, &menu);
        }
        let outside = ctx.input(|i| i.pointer.any_pressed() && !i.pointer.button_pressed(egui::PointerButton::Secondary)) && !area.response.contains_pointer();
        let focus = ctx.memory(|m| m.focused());
        if outside || !enter && focus.is_some_and(|f| !ids.contains(&f)) {
            return self.menu_closed(&menu);
        }
        if let Some(i) = focus.and_then(|f| ids.iter().position(|id| *id == f)) {
            let filter = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, tab: false, escape: false };
            ctx.memory_mut(|m| m.set_focus_lock_filter(ids[i], filter));
            let [up, down] = [egui::Key::ArrowUp, egui::Key::ArrowDown].map(|k| ctx.input(|i| i.key_pressed(k)));
            if up || down {
                ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
                let to = ids[(i + if down { 1 } else { ids.len() - 1 }) % ids.len()];
                ctx.memory_mut(|m| m.request_focus(to));
            }
        }
        menu.said = self.said.as_ref().map(|(s, _)| s.clone());
        self.canvas.menu = Some(menu);
    }

    fn say_menu_outdated(&mut self, menu: &Menu, became: Became) {
        self.say_called_off(&trf(
            "What the menu was about ({what}) {became}, so it closed and did nothing.",
            &[("what", &menu.title), ("became", became.words())],
        ));
    }

    /// Whether the menu is open and has the key of command `id`: the entry it stands beside is done, and a key that would change the
    /// map, the selection or the tool behind the menu does nothing.
    pub(crate) fn menu_has(&mut self, id: &str) -> bool {
        // The view's, the file's and the ways to another place in the window are not the map's.
        if self.canvas.menu.is_none() || ["view.", "file.", "focus."].iter().any(|p| id.starts_with(p)) {
            return false;
        }
        let Some(menu) = self.canvas.menu.take() else { return false };
        match menu.entries.iter().find(|e| e.keys == Some(id)).map(|e| e.what) {
            Some(what) => self.do_entry(what, &menu),
            None => {
                self.say(tr("The menu is open: choose from it, or press Escape to close it first."));
                self.canvas.menu = Some(menu);
            }
        }
        true
    }

    /// Says that it closed, unless what closed it said something itself.
    fn menu_closed(&mut self, menu: &Menu) {
        if self.said.as_ref().map(|(s, _)| s) == menu.said.as_ref() {
            self.say(tr("Menu closed."));
        }
    }
}
