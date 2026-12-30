//! The Dress tool of the Land tab (N-W-24, R5.7): rivers, mountains, hills, forests, settlements,
//! names and roads proposed on the map's land, kept only if the user likes them.
//!
//! As Generate ([`super::generate`]): the settings are in the tool's sheet, the map shows what they
//! make before anything is kept, only Try another or a typed seed changes the seed, Keep (Enter)
//! runs `world.dress` once with the stamp of what is shown, one undo step, and Discard (Escape)
//! changes nothing. On a map dressed already the sheet says whether the new dressing takes the last
//! one's place or is added to it.

use egui::{RichText, Ui};
use fantasymapcraft_doc::MapKind;
use fantasymapcraft_tools::dress::{ByHand, MAX_RIVERS, MAX_TOWNS, NameFormsParam, NameLanguage, NameLengthParam, RoadAmount, is_dressed, usual};
use serde_json::{Value, json};

use super::generate::{Choice, Words};
use super::start::{Seeded, seed_error, seed_row, slider};
use crate::app::propose::{Ask, Proposal};
use crate::app::{Editor, Focus, Sheet, next_seed};
use crate::i18n::{message, tr, trf};
use crate::theme::Tokens;

pub(super) const TOOL: &str = "world.dress";

/// The most bytes a dressing's worker takes besides a copy of the map. Its grid does not grow with the map and one
/// dressing places at most `object::MAX_CLEARED` symbols: near that many, on the generator's finest coast, the CLI's
/// whole process peaked 12 MiB above making the land alone; three dressings
/// over twelve such lands, 28 MiB. Over twice that.
const BOUND: u64 = 64 << 20;

/// The tool's settings, kept between uses: the shares in hundredths of the land.
#[derive(Clone, Debug)]
pub(crate) struct Dressing {
    rivers: u32,
    mountains: u32,
    hills: u32,
    forests: u32,
    /// The most settlements, and whether places are named.
    towns: u32,
    names: bool,
    /// The language names are made in (`None`: the look's), how long they run and how often they
    /// take an ending or a descriptive form.
    language: Option<NameLanguage>,
    name_length: NameLengthParam,
    name_forms: NameFormsParam,
    /// How many roads join the settlements.
    roads: RoadAmount,
    seed: u64,
    typed: Seeded,
    /// Whether the new dressing takes the last one's place, on a map that has one; `None` until the user says so: it does while it is
    /// certain that nobody changed that by hand.
    replace: Option<bool>,
    /// What the panel told last of what the map shows, while the tool is in hand.
    told: Option<String>,
}

impl Dressing {
    /// The command's own settings, with `seed`.
    fn new(seed: u64) -> Dressing {
        let (usual, percent) = (usual(), |share: f64| (share * 100.0).round() as u32);
        Dressing {
            rivers: usual.rivers,
            mountains: percent(usual.mountains),
            hills: percent(usual.hills),
            forests: percent(usual.forests),
            towns: usual.towns,
            names: usual.names.is_some(),
            language: None,
            name_length: NameLengthParam::default(),
            name_forms: NameFormsParam::default(),
            roads: RoadAmount::of(usual.roads),
            seed,
            typed: Seeded::new(seed),
            replace: None,
            told: None,
        }
    }

    fn next_seed(&mut self) {
        self.seed = next_seed(self.seed);
        self.typed = Seeded::new(self.seed);
    }

    fn params(&self, replace: bool) -> Value {
        let share = |percent: u32| f64::from(percent) / 100.0;
        let mut params = json!({
            "rivers": self.rivers, "mountains": share(self.mountains), "hills": share(self.hills),
            "forests": share(self.forests), "towns": self.towns, "names": self.names, "roads": self.roads, "seed": self.seed, "replace": replace,
            "name_length": self.name_length, "name_forms": self.name_forms,
        });
        if let (Some(language), Some(object)) = (self.language, params.as_object_mut()) {
            object.insert("language".into(), json!(language));
        }
        params
    }
}

impl Editor {
    /// Whether the Dress tool is in hand.
    pub(crate) fn dressing(&self) -> bool {
        self.sheet_tool(&Sheet::Dress)
    }

    /// Takes the Dress tool: every other tool goes, its sheet opens and the map has the keyboard.
    pub(crate) fn take_dress_tool(&mut self) {
        if self.kind() != Some(MapKind::World) {
            return self.say(tr("Only World maps can be decorated."));
        }
        if !self.clear_hand() {
            return;
        }
        let seed = self.session.map().map_or(0, |m| m.meta().seed.0);
        // Its settings, Replace among them, stay as the user left them for the session.
        self.dress.get_or_insert_with(|| Dressing::new(next_seed(seed))).told = None;
        self.open_sheet(Sheet::Dress);
        self.focus = Some(Focus::Canvas);
        let short = tr("Decorate: set it up in the side panel. Enter keeps, Escape discards.");
        self.say_hint(short.to_owned(), tr("Decorate: the map shows the rivers, mountains, forests, towns, names and roads these settings make. Enter keeps them, Escape discards them; the settings are in the side panel (F6)."));
    }

    /// What the tool proposes on the map as it is drawn now.
    pub(super) fn dress_ask(&self) -> Option<Ask> {
        let d = self.dress.as_ref().filter(|_| self.dressing() && !self.setting())?;
        let (map, view) = self.session.drawn_view();
        Some(Ask { tool: TOOL, params: d.params(self.replaces_dressing(d) && is_dressed(map?)), view, bound: BOUND, quick: false })
    }

    /// Whether what Decorate shows takes the place of what it made last.
    fn replaces_dressing(&self, d: &Dressing) -> bool {
        d.replace.unwrap_or_else(|| self.by_hand(TOOL) == ByHand { changed: 0, certain: true })
    }

    /// Independent count-neutral fields for the five quantities, and the command's notices.
    pub(super) fn dress_readout(&self, made: &Proposal) -> Option<String> {
        let count = |key: &str| crate::i18n::integer(made.value.get(key).and_then(Value::as_array).map_or(0, Vec::len) as u64);
        let (rivers, towns, names, roads) = (count("rivers"), count("towns"), count("names"), count("roads"));
        let placed = crate::i18n::integer(made.value.get("placed").and_then(Value::as_u64).unwrap_or(0));
        let head = trf(
            "Rivers: {rivers} · Symbols: {placed} · Settlements: {towns} · Names: {names} · Roads: {roads}.",
            &[("rivers", &rivers), ("placed", &placed), ("towns", &towns), ("names", &names), ("roads", &roads)],
        );
        Some(std::iter::once(head).chain(made.notes.iter().cloned()).collect::<Vec<_>>().join(" "))
    }

    /// Keep: `world.dress` with the settings and the stamp of what is shown, one undo step. What is still being made is waited
    /// for, and kept once the map shows it.
    pub(crate) fn keep_dressing(&mut self) {
        let Some(ask) = self.dress_ask() else { return };
        if let Some(why) = self.proposals.failure(&ask).map(str::to_owned) {
            return self.warn(trf("Nothing to keep: {why}", &[("why", &why)]));
        }
        let (Some(made), Some(params)) = (self.proposal_readout(&ask), self.proposal_shown(&ask)) else {
            return self.keep_when_shown(&ask);
        };
        if self.edit(ask.tool, params).is_none() {
            return;
        }
        if let Some(d) = &mut self.dress {
            // The next time the tool is taken it shows something else, not what was kept.
            d.next_seed();
            // And takes the place of it, unless it is changed by hand first.
            d.replace = None;
        }
        self.close_sheet();
        self.focus = Some(Focus::Canvas);
        self.say_edit(trf(
            "Decoration kept: {what}. They are ordinary rivers, fills, symbols, names and roads to change and erase.",
            &[("what", made.trim_end_matches('.'))],
        ));
    }

    /// The context bar with the tool in hand.
    pub(super) fn dress_bar(&mut self, ui: &mut Ui) {
        let ask = self.dress_ask();
        let words = Words {
            title: tr("Decorate world"),
            keep: tr("Keeps what is shown, as one step to undo. Enter on the map does the same."),
            another: tr("Another seed: the same settings, placed otherwise."),
            making: tr("Decorating the land…"),
            told_in_panel: true,
        };
        match self.proposal_bar(ui, ask.as_ref(), &words) {
            Some(Choice::Keep) => self.keep_dressing(),
            Some(Choice::Another) => {
                let Some(d) = &mut self.dress else { return };
                d.next_seed();
                self.say(tr("Another seed: the same settings, placed otherwise."));
            }
            Some(Choice::Discard) => self.discard_proposal(),
            None => {}
        }
    }

    pub(super) fn dress_sheet(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        self.sheet_header(ui, tr("Decorate world"));
        let has = self.session.drawn_view().0.is_some_and(is_dressed);
        let Some(mut d) = self.dress.clone() else { return };
        // What the map shows, whole: the bar and the status line have less room.
        // While the next is being made it stays, faint, so that nothing below it moves under the hand.
        let ask = self.dress_ask();
        let made = ask.as_ref().and_then(|ask| self.proposal_readout(ask));
        let ink = if made.is_some() { t.text } else { t.text_dim };
        if made.is_some() {
            d.told = made;
        } else if let Some(why) = ask.and_then(|ask| self.proposals.failure(&ask).map(str::to_owned)) {
            d.told = Some(why);
        }
        let r = ui.label(RichText::new(d.told.as_deref().unwrap_or(tr("Decorating the land…"))).color(ink));
        ui.ctx().accesskit_node_builder(r.id, |n| n.set_live(egui::accesskit::Live::Polite));
        ui.add_space(ui.spacing().item_spacing.y * 2.0);
        if has {
            let mut replace = self.replaces_dressing(&d);
            let r = ui.checkbox(&mut replace, tr("Replace the last decoration"));
            self.sheet_first(ui, &r);
            if r.changed() {
                d.replace = Some(replace);
            }
            let by_hand = self.by_hand(TOOL);
            let changes = |one: &'static str, many: &'static str| message(&fantasymapcraft_base::Message::plural(one, many, by_hand.changed as u64));
            let note = match (replace, by_hand) {
                (true, ByHand { changed: 0, .. }) => {
                    tr("What was decorated last is replaced, with any change you made to it. Everything else stays.").to_owned()
                }
                (true, _) => changes(
                    "What was decorated last is replaced: your {n} change is lost. Everything else stays.",
                    "What was decorated last is replaced: your {n} changes are lost. Everything else stays.",
                ),
                (false, ByHand { changed: 0, certain: false }) if d.replace.is_none() => {
                    tr("What was decorated last stays and the new things are added: since the map was opened again it cannot be told whether you changed any of it. Tick this to replace it instead.").to_owned()
                }
                (false, ByHand { changed: 0, .. }) => {
                    tr("The new things are added to what was decorated last; the symbols there give way to the new rivers.").to_owned()
                }
                (false, _) => changes(
                    "You made {n} change to what was decorated last, so it stays and the new things are added. Tick this to replace it instead: your {n} change is lost.",
                    "You made {n} changes to what was decorated last, so it stays and the new things are added. Tick this to replace it instead: your {n} changes are lost.",
                ),
            };
            ui.label(RichText::new(note).color(t.text_dim));
            ui.add_space(ui.spacing().item_spacing.y * 2.0);
        }
        let first = about(ui, tr("Those that reach the sea; others may join them."), |ui| slider(ui, &t, tr("Rivers"), &mut d.rivers, 0..=MAX_RIVERS, "").0);
        if !has {
            self.sheet_first(ui, &first);
        }
        for (label, share) in [(tr("Mountains"), &mut d.mountains), (tr("Hills"), &mut d.hills), (tr("Forests"), &mut d.forests)] {
            slider(ui, &t, label, share, 0..=100, " %");
        }
        let towns = tr("The most settlements: a few cities, more towns, most of them villages, by water where it can.");
        about(ui, towns, |ui| slider(ui, &t, tr("Towns"), &mut d.towns, 0..=MAX_TOWNS, "").0);
        let shares = tr("Mountains, hills and forests are shares of the land. Rivers and towns are the most there will be. Point at a row for more.");
        ui.label(RichText::new(shares).color(t.text_dim));
        ui.add_space(APART);
        let names = tr("Names the settlements, the greater rivers, ranges, forests and seas.");
        let r = ui.checkbox(&mut d.names, tr("Names")).on_hover_text(names);
        ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(names));
        if d.names {
            names_settings(ui, &mut d, self.session.look());
        }
        ui.add_space(APART);
        let roads =
            tr("A few: trunk roads between the cities and towns, lanes to the villages. Many: neighbours are joined too. Bridges and fords come with them.");
        about(ui, roads, |ui| roads_slider(ui, &t, &mut d.roads));
        ui.add_space(APART);
        let said = seed_row(ui, &mut d.typed, &mut d.seed, tr("Another seed: the same settings, placed otherwise."));
        if let Some(why) = seed_error(&d.typed.text) {
            ui.label(RichText::new(why).color(t.danger));
        }
        ui.label(RichText::new(tr("Moving a slider keeps the seed; only Try another changes it.")).color(t.text_dim));
        ui.add_space(APART);
        ui.label(RichText::new(tr("Keep makes ordinary rivers, fills, symbols, names and roads you can change and erase.")).color(t.text_dim));
        if self.dress.as_ref().is_some_and(|was| was.replace != d.replace || was.params(false) != d.params(false)) {
            ui.ctx().request_repaint();
        }
        self.dress = Some(d);
        if let Some(said) = said {
            self.say(said);
        }
    }
}

/// The room between two groups of rows, past that between the rows of one.
const APART: f32 = 8.0;

/// What `add` adds, a slider with what stands beside it, with `words` about it where the pointer rests on the row, and told of the slider.
fn about(ui: &mut Ui, words: &str, add: impl FnOnce(&mut Ui) -> egui::Response) -> egui::Response {
    let made = ui.scope(add);
    made.response.on_hover_text(words);
    ui.ctx().accesskit_node_builder(made.inner.id, |n| n.set_description(words));
    made.inner
}

/// A row of radio buttons `add` adds, an AccessKit radio group named `heading` and labelled by
/// its heading's label `named`; wrapped onto more lines when `wrap`.
pub(super) fn group(ui: &mut Ui, id: &str, heading: &str, named: egui::Id, wrap: bool, add: impl FnOnce(&mut Ui)) {
    ui.scope_builder(egui::UiBuilder::new().scope_id(ui.make_persistent_id(id)), |ui| {
        let inner = |ui: &mut Ui| {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                n.set_role(egui::accesskit::Role::RadioGroup);
                n.set_label(heading);
                n.push_labelled_by(named.accesskit_id());
            });
            add(ui);
        };
        if wrap {
            ui.horizontal_wrapped(inner);
        } else {
            ui.horizontal(inner);
        }
    });
}

/// The names' language, length and forms, each a row of choices, by keyboard as by pointer.
fn names_settings(ui: &mut Ui, d: &mut Dressing, look: Option<&fantasymapcraft_pack::Look>) {
    let language = |l: NameLanguage| match l {
        NameLanguage::Plain => tr("Plain"),
        NameLanguage::Northern => tr("Northern"),
        NameLanguage::Flowing => tr("Flowing"),
        NameLanguage::Southern => tr("Southern"),
        NameLanguage::OldEnglish => tr("Old English"),
    };
    // Each row a radio group named by its heading, so a screen reader says what the choice is of.
    let heading = tr("Language of the names");
    let named = ui.label(heading).id;
    group(ui, "dress-language", heading, named, true, |ui| {
        let looks = language(NameLanguage::of_look(look));
        ui.radio_value(&mut d.language, None, trf("The look's ({language})", &[("language", looks)]));
        for l in NameLanguage::ALL {
            ui.radio_value(&mut d.language, Some(l), language(l));
        }
    });
    let heading = tr("Length of the names");
    let named = ui.label(heading).id;
    let lengths = [(NameLengthParam::Short, tr("Short")), (NameLengthParam::Medium, tr("Medium")), (NameLengthParam::Long, tr("Long"))];
    joined(ui, "dress-name-length", named, ("Length of the names", "length of the names"), &lengths, &mut d.name_length);
    let heading = tr("Endings and forms such as Port or Green");
    let named = ui.label(heading).id;
    let forms = [(NameFormsParam::Few, tr("Few")), (NameFormsParam::Some, tr("Some")), (NameFormsParam::Many, tr("Many"))];
    joined(ui, "dress-name-forms", named, ("Endings and forms such as Port or Green", "endings and forms"), &forms, &mut d.name_forms);
}

/// A few short `choices` as joined buttons under their heading's label `named`.
fn joined<T: Copy + PartialEq>(ui: &mut Ui, id: &str, named: egui::Id, words: (&'static str, &'static str), choices: &[(T, &str)], now: &mut T) {
    let t = Tokens::get(ui.ctx());
    ui.scope_builder(egui::UiBuilder::new().scope_id(ui.make_persistent_id(id)), |ui| {
        ui.ctx().accesskit_node_builder(ui.unique_id(), |n| n.push_labelled_by(named.accesskit_id()));
        super::form::strip(ui, &t, words, None, choices, now, false);
    });
}

/// The Roads slider: none, few or many, a step each, its name beside it and as its value.
fn roads_slider(ui: &mut Ui, t: &Tokens, roads: &mut RoadAmount) -> egui::Response {
    let name = |r: RoadAmount| match r {
        RoadAmount::None => tr("None"),
        RoadAmount::Few => tr("Few"),
        RoadAmount::Many => tr("Many"),
    };
    let label = tr("Roads");
    let last = RoadAmount::ALL.len() - 1;
    let mut step = RoadAmount::ALL.iter().position(|r| r == roads).unwrap_or(1);
    ui.horizontal(|ui| {
        let l = ui.add_sized([ui.spacing().interact_size.x * 2.2, ui.spacing().interact_size.y], egui::Label::new(label));
        let s = ui
            .scope(|ui| {
                // A rail and a fill 3:1 against the screen (rule 21), as the other sliders.
                ui.visuals_mut().widgets.inactive.bg_fill = t.field_border;
                ui.visuals_mut().selection.bg_fill = t.marker;
                ui.add(egui::Slider::new(&mut step, 0..=last).show_value(false).trailing_fill(true))
            })
            .inner
            .labelled_by(l.id);
        *roads = RoadAmount::ALL.get(step).copied().unwrap_or_default();
        let shown = name(*roads);
        ui.label(shown);
        ui.ctx().accesskit_node_builder(s.id, |b| {
            b.set_label(label);
            b.set_value(shown);
        });
        s
    })
    .inner
}
