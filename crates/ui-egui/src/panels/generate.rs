//! The Generate tool of the Land tab (R5 V8d, 03b §20): a whole world proposed on the map, kept only
//! if the user likes it.
//!
//! The settings are the start screen's, in the tool's sheet; the map shows the land they make, with
//! its coast, before anything is kept ([`crate::app::propose`]). A changed setting keeps the seed;
//! only Try another, or a typed seed, changes it. Keep (Enter on the map) runs `world.generate` once
//! with exactly those settings, one undo step; Discard (Escape) puts the tool away and changes
//! nothing. On a map that has generated land already, the sheet says whether the new land takes its
//! place (what was painted stays, the command's `replace`) or is added to it, and the map shows
//! which.
//!
//! The land is for the whole map, or only inside an area: one drawn (a steps tool,
//! [`StepsKind::LandArea`], that ends back here), or the realm, colour or land that was selected when
//! the tool was taken.
//!
//! The tool is in hand while its sheet is open and no other tool was taken since, as the Reference
//! picture's is.

use egui::{RichText, Ui};
use fantasymapcraft_doc::{CoreKind, Map, MapKind, PaintedKind, Payload};
use fantasymapcraft_tools::dress::ByHand;
use serde_json::{Value, json};

use super::start::{Seeded, land_settings, seed_error};
use crate::app::propose::{Ask, Came, Proposal};
use crate::app::{Editor, Focus, Sheet, StartGenerated, StartLand, next_seed};
use crate::canvas::steps::StepsKind;
use crate::i18n::{message, tr, trf};
use crate::theme::Tokens;

const TOOL: &str = "world.generate";

/// The tool's settings, kept between uses.
#[derive(Clone, Debug)]
pub(crate) struct Generate {
    pub(crate) land: StartGenerated,
    seed: Seeded,
    /// Whether the new land takes the place of the land generated last, on a map that has some; `None` until the user says so: it does
    /// while it is certain that nobody changed that by hand.
    replace: Option<bool>,
    place: Place,
    /// The area drawn last, in map units.
    drawn: Vec<[f64; 2]>,
    /// The object whose area is offered, and its name.
    within: Option<(u64, String)>,
}

/// Where the land goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Place {
    #[default]
    Map,
    Drawn,
    Object,
}

/// The words of a [`Editor::proposal_bar`].
pub(super) struct Words {
    pub(super) title: &'static str,
    /// What Keep and Try another do.
    pub(super) keep: &'static str,
    pub(super) another: &'static str,
    /// What is said while nothing is shown yet.
    pub(super) making: &'static str,
    /// What is made is told in the tool's panel, not on the bar.
    pub(super) told_in_panel: bool,
}

/// What was clicked on a [`Editor::proposal_bar`].
pub(super) enum Choice {
    Keep,
    Another,
    Discard,
}

/// `world.generate`'s parameters.
fn params(g: &Generate, replace: bool) -> Value {
    let land = &g.land;
    let mut params = json!({
        "land_share": land.land_share, "roughness": land.roughness, "landmasses": land.landmasses,
        "size_spread": land.size_spread, "detail": land.detail, "seed": land.land_seed, "replace": replace,
    });
    match (g.place, &g.within) {
        (Place::Drawn, _) => params["polygon"] = json!([g.drawn]),
        (Place::Object, Some((id, _))) => params["object"] = json!(id),
        _ => {}
    }
    params
}

/// What the generator takes at its most on `map` at `detail`.
pub(super) fn bound(map: &Map, detail: u32) -> u64 {
    let extent = map.meta().extent;
    let (min, max) = (extent.min(), extent.max());
    let half = (max.x - min.x).min(max.y - min.y) / (2 * fantasymapcraft_base::QUANTA_PER_MU);
    crate::app::preview::land_bound(detail, u64::try_from(half).unwrap_or(0))
}

/// "3 landmasses · 38 % land", and what the command noted.
fn readout(g: &Generate, made: &Proposal) -> String {
    let report = |name: &str| made.value.get("report").and_then(|r| r.get(name));
    let n = report("landmasses").and_then(Value::as_u64).unwrap_or(0);
    let share = report("land_share").and_then(Value::as_f64).unwrap_or(0.0);
    let head = if g.place == Place::Map {
        crate::app::preview::land_readout(n, share)
    } else {
        message(
            &fantasymapcraft_base::message::Message::plural(
                "{n} landmass · land on {share} % of the area",
                "{n} landmasses · land on {share} % of the area",
                n,
            )
            .with("share", format!("{:.0}", share * 100.0)),
        )
    };
    crate::app::preview::with_notes(head, &made.notes)
}

impl Generate {
    /// Makes the land there. In an area it is added at first, since the land generated before may lie anywhere.
    fn go_to(&mut self, place: Place) {
        if (self.place == Place::Map) != (place == Place::Map) {
            self.replace = (place != Place::Map).then_some(false);
        }
        self.place = place;
    }

    /// The choice of where, by keyboard as by pointer: whether an area is to be drawn, and the first choice.
    fn place_choice(&mut self, ui: &mut Ui) -> (bool, Option<egui::Response>) {
        let heading = tr("Where to make land");
        let named = ui.label(heading).id;
        let (mut draw, mut first) = (false, None);
        super::dress::group(ui, "generate-place", heading, named, true, |ui| {
            let map = ui.radio(self.place == Place::Map, tr("The whole map"));
            if map.clicked() {
                self.go_to(Place::Map);
            }
            first = Some(map);
            if ui.radio(self.place == Place::Drawn, tr("An area you draw")).clicked() {
                if self.drawn.is_empty() {
                    draw = true;
                } else {
                    self.go_to(Place::Drawn);
                }
            }
            if let Some(name) = self.within.as_ref().map(|(_, name)| name.clone())
                && ui.radio(self.place == Place::Object, trf("Inside {name}", &[("name", &name)])).clicked()
            {
                self.go_to(Place::Object);
            }
        });
        if self.place == Place::Drawn {
            draw |= ui.button(tr("Draw another area")).clicked();
        }
        (draw, first)
    }
}

impl Editor {
    /// Whether the Generate tool is in hand.
    pub(crate) fn generating(&self) -> bool {
        self.sheet_tool(&Sheet::Generate)
    }

    /// Whether a tool is in hand that shows on the map what its settings make: Generate or Dress.
    pub(crate) fn proposing(&self) -> bool {
        self.generating() || self.dressing()
    }

    /// Whether `sheet`'s tool is in hand: its sheet open on a World map and no other tool taken since.
    pub(super) fn sheet_tool(&self, sheet: &Sheet) -> bool {
        self.sheet.as_ref() == Some(sheet)
            && self.kind() == Some(MapKind::World)
            && self.painting.brush.is_none()
            && !self.steps.is_active()
            && self.placing.is_none()
            && self.labeling.is_none()
            && !self.canvas.pan
    }

    /// Takes the Generate tool: every other tool goes, its sheet opens and the map has the keyboard.
    pub(crate) fn take_generate_tool(&mut self) {
        if self.kind() != Some(MapKind::World) {
            return self.say(tr("Land is generated on World maps only."));
        }
        if self.refused_there(CoreKind::WorldLand, false) {
            return;
        }
        let within = self.selected_area();
        if !self.clear_hand() {
            return;
        }
        if self.generate.is_none()
            && let StartLand::Generated(land) = self.start_recipe(MapKind::World).land
        {
            let seed = Seeded::new(land.land_seed);
            self.generate = Some(Generate { land, seed, replace: None, place: Place::Map, drawn: Vec::new(), within: None });
        }
        if let Some(g) = &mut self.generate {
            g.replace = None;
            (g.place, g.drawn, g.within) = (Place::Map, Vec::new(), within);
        }
        self.open_sheet(Sheet::Generate);
        self.focus = Some(Focus::Canvas);
        let short = tr("Generate: set the land up in the side panel. Enter keeps, Escape discards.");
        self.say_hint(
            short.to_owned(),
            tr("Generate: the map shows the land these settings make. Enter keeps it, Escape discards it; the settings are in the side panel (F6)."),
        );
    }

    /// The one object selected and its name, if land can be made in its area.
    fn selected_area(&self) -> Option<(u64, String)> {
        let [id] = self.selection()[..] else { return None };
        let object = self.session.view().0?.object(id)?;
        let area = matches!(object.payload(), Payload::Realm(_) | Payload::Biome(_) | Payload::Painted { kind: PaintedKind::Region, .. });
        area.then(|| (id.raw(), crate::i18n::object_name(object)))
    }

    /// The drawn area the land is kept to, for the canvas to outline; an object's is on the map already.
    pub(super) fn land_area(&self) -> Vec<[f64; 2]> {
        self.generate.as_ref().filter(|g| self.generating() && g.place == Place::Drawn).map(|g| g.drawn.clone()).unwrap_or_default()
    }

    /// The areas of a map that is no longer open.
    pub(crate) fn forget_land_area(&mut self) {
        if let Some(g) = &mut self.generate {
            (g.place, g.drawn, g.within) = (Place::Map, Vec::new(), None);
        }
    }

    /// The area for the land is finished: Generate has it, and its land shows.
    pub(crate) fn area_for_land_drawn(&mut self) {
        let points = std::mem::take(&mut self.steps.points);
        self.steps.deactivate();
        if let Some(g) = &mut self.generate {
            g.drawn = points;
            g.go_to(Place::Drawn);
        }
        self.back_to_generate(tr("Area drawn: land is made only inside it."));
    }

    /// Generate in hand again, as it was, after its area was drawn or not.
    pub(crate) fn back_to_generate(&mut self, said: &str) {
        self.open_sheet(Sheet::Generate);
        self.focus = Some(Focus::Canvas);
        self.say(said);
    }

    /// Puts every other tool away, on the land layer, for Generate or Dress.
    pub(super) fn clear_hand(&mut self) -> bool {
        self.settle_drafts();
        self.drop_brush();
        self.leave_steps();
        self.placing = None;
        if !self.leave_label_tool() {
            return false;
        }
        self.canvas.pan = false;
        self.canvas.points.cancel();
        self.canvas.points.clear_handles();
        if let Some(land) = self.cores().iter().position(|c| *c == CoreKind::WorldLand)
            && land != self.layer
        {
            self.enter_layer(land, Focus::Canvas);
        }
        true
    }

    /// What the tool proposes on the map as it is drawn now.
    fn generate_ask(&self) -> Option<Ask> {
        let g = self.generate.as_ref().filter(|_| self.generating() && !self.setting())?;
        let (map, view) = self.session.drawn_view();
        let map = map?;
        let replace = self.replaces_land(g) && self.replaces_generated(map);
        let mut params = params(g, replace);
        if let Some(own) = self.own_layer_on(map, CoreKind::WorldLand) {
            params["layer"] = json!(own);
        }
        Some(Ask { tool: TOOL, params, view, bound: bound(map, g.land.detail), quick: false })
    }

    /// Whether `map` has generated land that new land may take the place of: with several layers of land, in the one worked in.
    fn replaces_generated(&self, map: &Map) -> bool {
        match self.own_layer_on(map, CoreKind::WorldLand) {
            Some(own) => fantasymapcraft_tools::world::has_generated_land_in(map, own),
            None => fantasymapcraft_tools::world::has_generated_land(map),
        }
    }

    /// Whether what Generate shows takes the place of the land generated last.
    fn replaces_land(&self, g: &Generate) -> bool {
        g.replace.unwrap_or_else(|| self.by_hand(TOOL) == ByHand { changed: 0, certain: true })
    }

    /// What was changed by hand of what `tool` made last ([`Self::look_by_hand`]).
    pub(super) fn by_hand(&self, tool: &'static str) -> ByHand {
        self.made_by_hand.get(tool).map(|(_, by_hand)| *by_hand).unwrap_or_default()
    }

    /// Looks what was changed by hand of what `tool` made last, unless it has for this map.
    pub(super) fn look_by_hand(&mut self, tool: &'static str) {
        let (Some(map), view) = self.session.drawn_view() else { return };
        if self.made_by_hand.get(tool).is_some_and(|(of, _)| *of == view) {
            return;
        }
        let made = self.session.history().undo_steps().rfind(|s| s.tool == tool).map(fantasymapcraft_engine::history::Step::after);
        let by_hand = if tool == TOOL { fantasymapcraft_tools::world::by_hand(map, made) } else { fantasymapcraft_tools::dress::by_hand(map, made) };
        self.made_by_hand.insert(tool, (view, by_hand));
    }

    /// What `ask`'s proposal is, in words, once it is made.
    pub(super) fn proposal_readout(&self, ask: &Ask) -> Option<String> {
        let made = self.proposals.of(ask)?;
        match ask.tool {
            TOOL => self.generate.as_ref().map(|g| readout(g, made)),
            super::dress::TOOL => self.dress_readout(made),
            _ => self.outline_readout(made),
        }
    }

    /// What the tool in hand proposes: this one, Dress or Outline to land.
    fn ask_in_hand(&self) -> Option<Ask> {
        self.generate_ask().or_else(|| self.dress_ask()).or_else(|| self.outline_ask()).or_else(|| self.label_ask())
    }

    /// Once a frame: the proposal of the tool in hand (this one's, Dress's or Outline to land's) brought to its
    /// settings and the map, and what it came to said.
    pub(crate) fn propose_frame(&mut self, ctx: &egui::Context) {
        for tool in [self.generating().then_some(TOOL), self.dressing().then_some(super::dress::TOOL)].into_iter().flatten() {
            self.look_by_hand(tool);
        }
        let ask = self.ask_in_hand();
        let came = self.poll_proposal(ctx, ask.as_ref());
        let Some(ask) = ask else { return self.keep_awaited() };
        if ask.tool == "label.add" {
            match came {
                Some(Came::Made) => {
                    if let Some(l) = &mut self.labeling {
                        l.unseen = None;
                        l.draft.iter_mut().for_each(|d| d.refused = false);
                    }
                    ctx.request_repaint();
                }
                Some(Came::Failed(why)) => {
                    let known = self.labeling.as_mut().is_some_and(|l| {
                        l.draft.as_mut().is_some_and(|d| std::mem::take(&mut d.refused)) | (l.unseen.replace(why.clone()).as_ref() == Some(&why))
                    });
                    if !known {
                        self.warn(trf("What you type cannot be shown on the map yet: {why}", &[("why", &why)]));
                    }
                }
                None => {}
            }
            return;
        }
        let made = self.proposal_readout(&ask);
        match came {
            // Enter was pressed for it while it was being made, and it is told that it will be kept: nothing is asked again.
            Some(Came::Made) if self.outline.as_ref().is_some_and(|o| o.awaits(&ask.params)) || self.keep_waits(&ask) => ctx.request_repaint(),
            Some(Came::Made) => {
                let made = made.unwrap_or_default();
                let what = [("what", made.trim_end_matches('.'))];
                self.say(match ask.tool {
                    // Its panel has the whole of it.
                    super::dress::TOOL => tr("The map shows it. Enter keeps, Escape discards.").to_owned(),
                    _ if ask.params["lake"] == true => trf("Proposed lake: {what}. Enter keeps, Escape discards.", &what),
                    _ => trf("Proposed land: {what}. Enter keeps, Escape discards.", &what),
                });
                ctx.request_repaint();
            }
            Some(Came::Failed(why)) => self.warn(match ask.tool {
                super::dress::TOOL => trf("Nothing to show: {why}", &[("why", &why)]),
                _ if ask.params["lake"] == true => trf("No lake to show: {why}", &[("why", &why)]),
                _ => trf("No land to show: {why}", &[("why", &why)]),
            }),
            None => {}
        }
        if self.keep_answered(&ask) {
            match ask.tool {
                TOOL => self.keep_generated(),
                _ => self.keep_dressing(),
            }
        }
        self.keep_awaited();
    }

    /// Keep: `world.generate` with the settings and the stamp of the land shown, one undo step. Land still
    /// being made is waited for, and kept once the map shows it; land changed since is refused, and shown again.
    pub(crate) fn keep_generated(&mut self) {
        let Some(ask) = self.generate_ask() else { return };
        if self.refused_there(CoreKind::WorldLand, false) {
            return;
        }
        if let Some(why) = self.proposals.failure(&ask).map(str::to_owned) {
            return self.warn(trf("Nothing to keep: {why}", &[("why", &why)]));
        }
        let made = self.proposal_readout(&ask);
        let (Some(made), Some(params)) = (made, self.proposal_shown(&ask)) else {
            return self.keep_when_shown(&ask);
        };
        if self.edit(ask.tool, params).is_none() {
            return;
        }
        if let Some(g) = &mut self.generate {
            // The next time the tool is taken it shows other land, not the land kept.
            g.land.land_seed = next_seed(g.land.land_seed);
            g.seed = Seeded::new(g.land.land_seed);
        }
        self.close_sheet();
        self.focus = Some(Focus::Canvas);
        self.say_edit(trf("Land kept: {what}. It is ordinary land to paint and erase.", &[("what", made.trim_end_matches('.'))]));
    }

    /// Discard: the tool is put away; nothing was kept.
    pub(crate) fn discard_proposal(&mut self) {
        self.close_sheet();
        self.focus = Some(Focus::Canvas);
        self.say(tr("Discarded: the map is as it was. Select is in hand."));
    }

    fn try_another(&mut self) {
        let Some(g) = &mut self.generate else { return };
        g.land.land_seed = next_seed(g.land.land_seed);
        g.seed = Seeded::new(g.land.land_seed);
        self.say(tr("Another seed: the same settings, other land."));
    }

    /// The context bar with the tool in hand.
    pub(super) fn generate_bar(&mut self, ui: &mut Ui) {
        let ask = self.generate_ask();
        let words = Words {
            title: tr("Generate land"),
            keep: tr("Keeps the land shown, as one step to undo. Enter on the map does the same."),
            another: tr("Another seed: the same settings, other land."),
            making: tr("Making the land…"),
            told_in_panel: false,
        };
        match self.proposal_bar(ui, ask.as_ref(), &words) {
            Some(Choice::Keep) => self.keep_generated(),
            Some(Choice::Another) => self.try_another(),
            Some(Choice::Discard) => self.discard_proposal(),
            None => {}
        }
    }

    /// The context bar of a tool that shows on the map what its settings make: Keep, Try another, Discard, then what
    /// is shown, after them so nothing moves under the pointer as it changes.
    pub(super) fn proposal_bar(&mut self, ui: &mut Ui, ask: Option<&Ask>, words: &Words) -> Option<Choice> {
        let t = Tokens::get(ui.ctx());
        let focus = self.take_focus(Focus::ContextBar);
        let made = ask.and_then(|a| self.proposal_readout(a));
        let why = ask.and_then(|a| self.proposals.failure(a)).map(str::to_owned);
        super::bar_wrapped_label(ui, RichText::new(words.title).strong());
        super::bar_separator(ui);
        super::wrap_if_needed(ui, super::controls_width(ui, &[tr("Keep"), tr("Try another"), tr("Discard")]));
        let waits = ask.is_some_and(|ask| self.keep_waits(ask));
        let keep = if waits {
            ui.add_enabled(false, egui::Button::new(RichText::new(tr("Keeping…")).color(t.text_dim).strong()).fill(t.raised))
        } else {
            ui.add(egui::Button::new(RichText::new(tr("Keep")).color(t.on_accent).strong()).fill(t.accent))
        };
        ui.ctx().accesskit_node_builder(keep.id, |n| n.set_description(words.keep));
        let keep = keep.on_hover_text(tr("Enter on the map"));
        let another = ui.button(tr("Try another"));
        ui.ctx().accesskit_node_builder(another.id, |n| n.set_description(words.another));
        let discard = ui.button(tr("Discard")).on_hover_text(tr("Escape on the map"));
        if focus {
            keep.request_focus();
        }
        if keep.has_focus() || another.has_focus() || discard.has_focus() {
            self.canvas.region_focus = Some(Focus::ContextBar);
        }
        // What a Keep that waits comes to is said once, on the status line.
        if !waits {
            let (text, ink) = match (made, why) {
                (Some(_), _) if words.told_in_panel => (String::new(), t.text),
                (Some(made), _) => (made, t.text),
                (None, Some(why)) => (why, t.danger),
                (None, None) => (words.making.to_owned(), t.text_dim),
            };
            if !text.is_empty() {
                super::bar_wrapped_label(ui, RichText::new(text).color(ink));
            }
            self.bar_hint(ui, tr("Enter keeps, Escape discards."), t.text_dim, tr("Nothing is kept yet. Enter keeps, Escape discards."), 0.0);
        }
        if keep.clicked() {
            Some(Choice::Keep)
        } else if another.clicked() {
            Some(Choice::Another)
        } else {
            discard.clicked().then_some(Choice::Discard)
        }
    }

    pub(super) fn generate_sheet(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        self.sheet_header(ui, tr("Generate land"));
        let map = self.session.drawn_view().0;
        let has = map.is_some_and(|map| self.replaces_generated(map));
        let elsewhere = !has && map.is_some_and(fantasymapcraft_tools::world::has_generated_land);
        let settled = !has && map.is_some_and(fantasymapcraft_tools::world::generated_land_is_settled);
        let into = self.worked_of_several(CoreKind::WorldLand);
        let Some(mut g) = self.generate.clone() else { return };
        let was = g.place;
        let (draw, first) = g.place_choice(ui);
        if let Some(first) = &first {
            self.sheet_first(ui, first);
        }
        ui.add_space(ui.spacing().item_spacing.y * 2.0);
        if has {
            let ByHand { changed, certain } = self.by_hand(TOOL);
            let changed = changed > 0;
            let mut replace = self.replaces_land(&g);
            if ui.checkbox(&mut replace, tr("Replace the generated land")).changed() {
                g.replace = Some(replace);
            }
            let note = match (replace, &into) {
                (true, _) if changed => tr("The land generated last is replaced: your changes to it are lost. What you painted and erased stays.").to_owned(),
                (false, _) if changed => {
                    tr("You changed the land generated last, so it stays and the new land is added. Tick this to replace it instead: your changes are lost.")
                        .to_owned()
                }
                (false, _) if !certain && g.replace.is_none() => {
                    tr("The land generated last stays and the new land is added: since the map was opened again it cannot be told whether you changed it. Tick this to replace it instead.").to_owned()
                }
                (true, None) => tr("The new land takes the place of the land generated last; what you painted and erased stays.").to_owned(),
                (true, Some(layer)) => {
                    trf("The new land takes the place of the land generated last in “{layer}”; what you painted and erased stays.", &[("layer", layer)])
                }
                (false, None) => tr("The new land is added to the land that is there.").to_owned(),
                (false, Some(layer)) => trf("The new land is added to “{layer}”.", &[("layer", layer)]),
            };
            ui.label(RichText::new(note).color(t.text_dim));
            ui.add_space(ui.spacing().item_spacing.y * 2.0);
        } else if let Some(layer) = into.filter(|_| elsewhere) {
            let note = trf("The new land is added to “{layer}”: the land generated last lies in another layer, and stays.", &[("layer", &layer)]);
            ui.label(RichText::new(note).color(t.text_dim));
            ui.add_space(ui.spacing().item_spacing.y * 2.0);
        } else if settled {
            let note =
                tr("The land generated last was settled into the land around it, so it can't be replaced: the new land is added to the land that is there.");
            ui.label(RichText::new(note).color(t.text_dim));
            ui.add_space(ui.spacing().item_spacing.y * 2.0);
        }
        let before = g.land.clone();
        let said = land_settings(ui, &t, &mut g.land, &mut g.seed);
        if let Some(why) = seed_error(&g.seed.text) {
            ui.label(RichText::new(why).color(t.danger));
        }
        ui.add_space(ui.spacing().item_spacing.y * 2.0);
        ui.label(RichText::new(tr("Moving a slider keeps the seed; only Try another changes it.")).color(t.text_dim));
        ui.label(RichText::new(tr("Keep makes ordinary land you can paint and erase.")).color(t.text_dim));
        if before != g.land || was != g.place {
            ui.ctx().request_repaint();
        }
        self.generate = Some(g);
        if let Some(said) = said {
            self.say(said);
        }
        if draw {
            self.activate_steps(StepsKind::LandArea);
        }
    }

    /// What the Generate tool or Outline to land shows on the map now, if it does (tests): the land objects' digests.
    #[doc(hidden)]
    pub fn proposed_land(&self) -> Option<Vec<String>> {
        self.proposed_map().map(crate::app::preview::land_digests)
    }

    /// The map as the tool in hand shows it, if it does (tests).
    #[doc(hidden)]
    pub fn proposed_map(&self) -> Option<&Map> {
        self.proposals.of(&self.ask_in_hand()?).map(|p| &p.map)
    }

    /// The land objects' digests on the stored map (tests).
    #[doc(hidden)]
    pub fn stored_land(&self) -> Vec<String> {
        self.session.view().0.map(crate::app::preview::land_digests).unwrap_or_default()
    }
}
