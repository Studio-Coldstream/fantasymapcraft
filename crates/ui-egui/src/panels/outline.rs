//! The Outline to land tool of the Land tab (R5 V8e, 03b §21): a shape drawn on the map becomes
//! land with a natural coast, shown before it is kept.
//!
//! The shape is drawn as the other step tools' are ([`crate::canvas::steps`]): a drag, or points by
//! click or Space. From three points on, the map shows the coast `land.outline` makes of them
//! ([`crate::app::propose`]), and follows each point and setting; the shape's own sides are then thin dashes, left out
//! along the coast ([`crate::app::propose::Proposal::sides`]), and its points handles. The context bar has what is
//! made (land, or a lake in it), then land's shore (beach, mixed or rocky) or a lake's bank (smooth, uneven or ragged), how far the coast may
//! wander from the shape (a lake's bank as its size asks, until a wander is chosen), and the seed; only Try another, or
//! a typed seed, changes the seed. Keep (Enter) runs the command once with the stamp of what is shown,
//! one undo step, and the tool stays in hand for the next shape; Discard (Escape), or another tool,
//! changes nothing.

use egui::{RichText, Ui};
use fantasymapcraft_doc::CoreKind;
use serde_json::{Value, json};

use super::form;
use super::start::{Seeded, seed_error, seed_field};
use crate::app::propose::{Ask, Proposal};
use crate::app::{Editor, Focus, next_seed};
use crate::canvas::steps::StepsKind;
use crate::i18n::{tr, trf, trn};
use crate::theme::Tokens;

/// Whether the window offers its Lake: Lake in the Water tab, and Make: Lake in Outline to land. Off: the tool is on hold and may be worked over
/// (the owner, D378); lakes are made with the Eraser in the Land tab. `land.outline` makes them as before, and those on a map are as they were.
pub(crate) const LAKE_TOOL: bool = false;

/// The least and the most the coast may wander from the shape, in map units.
const WANDER: std::ops::RangeInclusive<f64> = 1.0..=200.0;
/// How far a coast wanders until another wander is chosen, and a lake's bank before there is a shape.
const USUAL: f64 = 12.0;
/// How far a lake's bank wanders until another wander is chosen: a share of the lake's area over its perimeter, which
/// for a round one is half its radius: about an eighth of its width.
const LAKE_SHARE: f64 = 0.5;

/// The wander a lake round `points` starts with, as its size asks: in steps, so a point moved a little keeps the bank.
fn lake_wander(points: &[[f64; 2]]) -> f64 {
    let sides = || points.iter().zip(points.iter().cycle().skip(1));
    let area = sides().map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f64>().abs() / 2.0;
    let round: f64 = sides().map(|(a, b)| ((b[0] - a[0]) * (b[0] - a[0]) + (b[1] - a[1]) * (b[1] - a[1])).sqrt()).sum();
    if points.len() < 3 || round <= 0.0 {
        return USUAL;
    }
    let wander = LAKE_SHARE * area / round;
    let step = if wander < 10.0 { 1.0 } else { 5.0 };
    ((wander / step).round() * step).clamp(*WANDER.start(), *WANDER.end())
}

/// How much of the coast is rock rather than beach; or a lake on the land, whose bank is a [`Bank`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shore {
    Beach,
    Mixed,
    Rocky,
    Lake,
}

impl Editor {
    /// Whether the outline tool taken in the tab `core` is Lake.
    pub(crate) fn outlines_lakes(&self, core: Option<CoreKind>) -> bool {
        self.lake_tool && core == Some(CoreKind::WorldWater)
    }

    /// Offers the Lake tool though it is on hold ([`LAKE_TOOL`]), for the tests of it.
    #[doc(hidden)]
    pub fn offer_lake_tool(&mut self) {
        self.lake_tool = true;
    }

    /// Whether the outline tool in hand makes a lake.
    pub fn outlining_lake(&self) -> bool {
        self.steps.active == Some(StepsKind::Outline) && self.outline_is_lake()
    }

    /// Whether the outline tool makes a lake, in hand or not.
    pub(crate) fn outline_is_lake(&self) -> bool {
        self.outline.as_ref().is_some_and(|o| o.shore == Shore::Lake)
    }
}

impl Outlined {
    /// A lake when `water`; otherwise land with the shore last chosen for land.
    pub(crate) fn for_water(&mut self, water: bool) {
        if water {
            self.shore = Shore::Lake;
        } else if self.shore == Shore::Lake {
            self.shore = self.land;
        }
    }
}

/// How much of a lake's bank is ragged rather than smooth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bank {
    Smooth,
    Uneven,
    Ragged,
}

impl Bank {
    const ALL: [Bank; 3] = [Bank::Smooth, Bank::Uneven, Bank::Ragged];

    fn name(self) -> &'static str {
        match self {
            Bank::Smooth => "Smooth",
            Bank::Uneven => "Uneven",
            Bank::Ragged => "Ragged",
        }
    }

    /// `land.outline`'s `rockiness` with `lake`: the share of the bank that is ragged.
    fn rockiness(self) -> f64 {
        match self {
            Bank::Smooth => 0.0,
            Bank::Uneven => 0.5,
            Bank::Ragged => 1.0,
        }
    }
}

impl Shore {
    /// Those of land.
    const LAND: [Shore; 3] = [Shore::Beach, Shore::Mixed, Shore::Rocky];

    fn name(self) -> &'static str {
        match self {
            Shore::Beach => "Beach",
            Shore::Mixed => "Mixed",
            Shore::Rocky => "Rocky",
            Shore::Lake => "Lake",
        }
    }

    /// `land.outline`'s `rockiness`: the share of the coast that is rock; Mixed is the command's own. A lake's is its `bank`'s.
    fn rockiness(self, bank: Bank) -> f64 {
        match self {
            Shore::Beach => 0.0,
            Shore::Lake => bank.rockiness(),
            Shore::Mixed => 0.4,
            Shore::Rocky => 1.0,
        }
    }
}

/// The tool's settings, kept between uses.
#[derive(Clone, Debug)]
pub(crate) struct Outlined {
    shore: Shore,
    /// The shore last chosen for land, for land again after a lake.
    land: Shore,
    /// A lake's bank.
    bank: Bank,
    /// The wander of land's coast.
    wander: f64,
    /// The wander chosen for a lake's bank; `None` until one is: it then follows the lake's size.
    lake_wander: Option<f64>,
    seed: u64,
    typed: Seeded,
    /// The shape and settings Enter was pressed for while they were still being made.
    awaited: Option<Value>,
}

impl Outlined {
    pub(crate) fn new(seed: u64) -> Outlined {
        Outlined {
            shore: Shore::Mixed,
            land: Shore::Mixed,
            bank: Bank::Smooth,
            wander: USUAL,
            lake_wander: None,
            seed,
            typed: Seeded::new(seed),
            awaited: None,
        }
    }

    /// How far the coast or bank of the shape `points` may wander from it.
    fn wander(&self, points: &[[f64; 2]]) -> f64 {
        if self.shore == Shore::Lake { self.lake_wander.unwrap_or_else(|| lake_wander(points)) } else { self.wander }
    }

    /// Whether Enter was pressed for `params` while they were still being made.
    pub(super) fn awaits(&self, params: &Value) -> bool {
        self.awaited.as_ref() == Some(params)
    }

    fn next_seed(&mut self) {
        self.seed = next_seed(self.seed);
        self.typed = Seeded::new(self.seed);
    }
}

impl Editor {
    /// What the tool proposes on the map as it is drawn now: from three points on.
    pub(super) fn outline_ask(&self) -> Option<Ask> {
        let o = self.outline.as_ref().filter(|_| self.steps.active == Some(StepsKind::Outline) && !self.setting())?;
        if self.steps.points.len() < StepsKind::Outline.min_points() {
            return None;
        }
        let (map, view) = self.session.drawn_view();
        let mut params = json!({ "sketch": self.steps.points, "band": o.wander(&self.steps.points), "rockiness": o.shore.rockiness(o.bank), "lake": o.shore == Shore::Lake, "seed": o.seed });
        let map = map?;
        let core = if o.shore == Shore::Lake { CoreKind::WorldWater } else { CoreKind::WorldLand };
        if let Some(own) = self.own_layer_on(map, core) {
            params["layer"] = json!(own);
        }
        Some(Ask { tool: StepsKind::Outline.tool_id(), params, view, bound: super::generate::bound(map, 4), quick: true })
    }

    /// The shape's sides to draw while the map shows the land made of it: those away from its coast, or all of them while
    /// the shape is ahead of the map; `None` while the map shows nothing of it.
    pub(super) fn outline_sides(&self) -> Option<Vec<[[f64; 2]; 2]>> {
        let ask = self.outline_ask()?;
        if !self.candidate_drawn() {
            return None;
        }
        let points = &self.steps.points;
        let all = || points.iter().zip(points.iter().cycle().skip(1)).map(|(a, b)| [*a, *b]).collect();
        Some(self.proposals.of(&ask).map_or_else(all, |made| made.sides.clone()))
    }

    /// "9 points · mixed shore", and what the command noted.
    pub(super) fn outline_readout(&self, made: &Proposal) -> Option<String> {
        let o = self.outline.as_ref()?;
        let n = self.steps.points.len() as u64;
        let head = match o.shore {
            Shore::Beach => trn("{n} point · beach shore", "{n} points · beach shore", n),
            Shore::Mixed => trn("{n} point · mixed shore", "{n} points · mixed shore", n),
            Shore::Rocky => trn("{n} point · rocky shore", "{n} points · rocky shore", n),
            Shore::Lake => match o.bank {
                Bank::Smooth => trn("{n} point · smooth bank", "{n} points · smooth bank", n),
                Bank::Uneven => trn("{n} point · uneven bank", "{n} points · uneven bank", n),
                Bank::Ragged => trn("{n} point · ragged bank", "{n} points · ragged bank", n),
            },
        };
        Some(crate::app::preview::with_notes(head, &made.notes))
    }

    /// Keep: `land.outline` with the shape, the settings and the stamp of the land shown, one undo step; the tool
    /// stays in hand for the next shape. Asked while it is still being made, it waits: it is kept as the map shows it
    /// ([`Self::keep_awaited`]).
    pub(crate) fn keep_outline(&mut self) {
        let Some(ask) = self.outline_ask() else { return };
        if let Some(why) = self.proposals.failure(&ask).map(str::to_owned) {
            return self.warn(trf("Nothing to keep: {why}", &[("why", &why)]));
        }
        let Some(params) = self.proposal_shown(&ask) else {
            if let Some(o) = &mut self.outline {
                o.awaited = Some(ask.params);
            }
            return self.say_that_keep_waits();
        };
        let made = self.proposal_readout(&ask);
        self.put_outline(params, made);
    }

    /// Keeps the shape asked for by `params`, and leaves the tool ready for the next one; what it made is said with `made`.
    fn put_outline(&mut self, params: Value, made: Option<String>) {
        let lake = params["lake"] == true;
        if let Some(o) = &mut self.outline {
            o.awaited = None;
        }
        // Whichever way it is kept; the outline stays.
        if self.refused_there(if lake { CoreKind::WorldWater } else { CoreKind::WorldLand }, false) {
            return;
        }
        if self.edit(StepsKind::Outline.tool_id(), params).is_none() {
            return;
        }
        self.steps.points.clear();
        if let Some(o) = &mut self.outline {
            // Another coast for the next shape.
            o.next_seed();
        }
        let said = match (made, lake) {
            (Some(made), true) => trf("Lake kept: {what}. Select it to give it a colour of its own.", &[("what", made.trim_end_matches('.'))]),
            (Some(made), false) => trf("Land kept: {what}. It is ordinary land to paint and erase.", &[("what", made.trim_end_matches('.'))]),
            (None, true) => tr("Lake kept. Select it to give it a colour of its own.").to_owned(),
            (None, false) => tr("Land kept. It is ordinary land to paint and erase.").to_owned(),
        };
        self.say_edit(said);
    }

    /// Once a frame: the shape Enter was pressed for is kept once the map shows it. Another shape or setting since, or none,
    /// is not what was asked for.
    pub(super) fn keep_awaited(&mut self) {
        let Some(awaited) = self.outline.as_ref().and_then(|o| o.awaited.clone()) else { return };
        let ask = self.outline_ask().filter(|ask| ask.params == awaited);
        if ask.as_ref().is_some_and(|ask| self.proposal_shown(ask).is_none() && self.proposals.failure(ask).is_none()) {
            return;
        }
        if let Some(o) = &mut self.outline {
            o.awaited = None;
        }
        if ask.is_some() {
            self.keep_outline();
        }
    }

    /// Before another point or shape is drawn: the one Enter was pressed for is kept at once, so the new one is a shape of its
    /// own. It is what would have been shown, as its settings say it whole.
    pub(crate) fn keep_awaited_now(&mut self) {
        let awaited = self.outline.as_mut().and_then(|o| o.awaited.take());
        if let Some(params) = awaited.filter(|params| self.outline_ask().is_some_and(|ask| ask.params == *params)) {
            self.put_outline(params, None);
        }
    }

    /// The context bar with the tool in hand: the shore, a lake's bank, the wander and Try another, then Keep, Remove last point and what
    /// Escape does (Discard while a shape is there, else Put away), then how to end and what is shown. The seed's number is
    /// in Properties ([`Editor::outline_settings`]).
    pub(super) fn outline_bar(&mut self, ui: &mut Ui) {
        let Some(mut o) = self.outline.clone() else { return };
        let t = Tokens::get(ui.ctx());
        let focus = self.take_focus(Focus::ContextBar);
        let lake = o.shore == Shore::Lake;
        // With what is made and a lake's banks most of a narrow bar is taken: the rest is drawn closest and the slider shorter where
        // the row has not the room.
        let mut rail = super::DENSITY_SLIDER;
        let two = ui.data(|d| d.get_temp::<bool>(super::two_rows_id())).unwrap_or(false);
        // How to use and end the tool has to fit beside it, whole.
        let how = super::text_width(ui, tr(StepsKind::Outline.short_hint()));
        if !two && !self.outlines_lakes(self.active_core()) && ui.available_size_before_wrap().x < self.outline_width(ui) + how {
            (ui.spacing_mut().item_spacing.x, ui.spacing_mut().button_padding.x) = super::CLOSEST;
            rail = super::layers::TIGHT_RAIL;
        }
        super::bar_wrapped_label(ui, RichText::new(self.steps_name(StepsKind::Outline)).strong());
        // The Lake tool makes lakes: it has only their bank to choose. Outline to land makes one too, if asked, where lakes are offered.
        let lakes_only = self.outlines_lakes(self.active_core());
        let mut focused = false;
        let mut said = None;
        if self.lake_tool && !lakes_only {
            // What is made first, then the shores of what is chosen.
            let makes = [(false, tr("Land")), (true, tr("Lake"))];
            super::bar_group(ui, super::controls_width(ui, &[tr("Make:")]) + super::controls_width(ui, &makes.map(|m| m.1)));
            ui.label(tr("Make:"));
            let (make, has) = crate::canvas::steps::choices(ui, &t, tr("Make"), tr("what is made"), &makes, lake, focus);
            focused = has;
            said = make.map(|water| {
                o.for_water(water);
                trf("Make: {what}.", &[("what", tr(if water { "Lake" } else { "Land" }))])
            });
        }
        if !lakes_only && o.shore != Shore::Lake {
            let shores = Shore::LAND.map(|s| (s, tr(s.name())));
            super::bar_group(ui, super::controls_width(ui, &[tr("Shore:")]) + super::controls_width(ui, &shores.map(|s| s.1)));
            ui.label(tr("Shore:"));
            let mut about = |_: &Ui, shore: Shore| super::kind_pictures::About {
                picture: None,
                missing: false,
                beside: false,
                told: Some(
                    tr(match shore {
                        Shore::Beach => "Beach: smooth beach stretches.",
                        Shore::Mixed => "Mixed: beach stretches and rocky runs. Land brush's Ragged makes a torn, finely notched edge instead.",
                        Shore::Rocky => "Rocky: rocky runs all along the shore.",
                        Shore::Lake => "Lake: a bank round water on the land.",
                    })
                    .to_owned(),
                ),
            };
            let (shore, has) =
                crate::canvas::steps::told_choices(ui, &t, (tr("Shore"), tr("shore")), &shores, o.shore, focus && !self.lake_tool, Some(&mut about));
            focused |= has;
            if let Some(s) = shore {
                (o.shore, o.land) = (s, s);
                said = Some(trf("Shore: {shore}.", &[("shore", tr(s.name()))]));
            }
        }
        if o.shore == Shore::Lake {
            let banks = Bank::ALL.map(|b| (b, tr(b.name())));
            super::bar_group(ui, super::controls_width(ui, &[tr("Bank:")]) + super::controls_width(ui, &banks.map(|b| b.1)));
            ui.label(tr("Bank:"));
            let (bank, has) = crate::canvas::steps::choices(ui, &t, tr("Bank"), tr("bank"), &banks, o.bank, focus && lakes_only);
            focused |= has;
            if let Some(b) = bank {
                o.bank = b;
                said = Some(trf("Bank: {bank}.", &[("bank", tr(b.name()))]));
            }
        }
        super::bar_group(ui, rail + super::controls_width(ui, &[tr("Wander"), "200"]));
        let label = ui.label(tr("Wander"));
        let mut wander = o.wander(&self.steps.points);
        let was = wander;
        let slider = ui
            .scope(|ui| {
                // A rail and a fill 3:1 against the bar (rule 21).
                ui.visuals_mut().widgets.inactive.bg_fill = t.field_border;
                ui.visuals_mut().selection.bg_fill = t.marker;
                ui.spacing_mut().slider_width = rail;
                ui.add(egui::Slider::new(&mut wander, WANDER).logarithmic(true).fixed_decimals(0).show_value(false).trailing_fill(true))
            })
            .inner
            .labelled_by(label.id);
        let shown = format!("{wander:.0}");
        ui.ctx().accesskit_node_builder(slider.id, |n| {
            n.set_label(tr("Wander"));
            n.set_value(shown);
            n.set_description(tr("How far the coast may stray from the shape, in map units."));
        });
        let typed = ui.scope(|ui| {
            form::as_field(ui, &t);
            ui.add(egui::DragValue::new(&mut wander).range(WANDER).fixed_decimals(0).update_while_editing(false))
        });
        let typed = typed.inner;
        ui.ctx().accesskit_node_builder(typed.id, |n| n.set_label(trf("{label}, typed", &[("label", tr("Wander"))])));
        if wander != was {
            if o.shore == Shore::Lake { o.lake_wander = Some(wander) } else { o.wander = wander }
        }
        super::bar_separator(ui);
        let another = ui.button(tr("Try another"));
        ui.ctx().accesskit_node_builder(another.id, |n| n.set_description(tr("Another seed: the same shape, another coast.")));
        let ends = [tr("Keep"), tr("Remove last point"), if self.steps.points.is_empty() { tr("Put away") } else { tr("Discard") }];
        super::bar_group(ui, super::controls_width(ui, &ends));
        let ask = self.outline_ask();
        let can = ask.is_some();
        let ink = if can { t.on_accent } else { t.text_dim };
        let waits = o.awaited.is_some();
        let (can_keep, ink) = if waits { (false, t.text_dim) } else { (can, ink) };
        let words = if waits { tr("Keeping…") } else { tr("Keep") };
        let keep = ui.add_enabled(can_keep, egui::Button::new(RichText::new(words).color(ink).strong()).fill(if can_keep { t.accent } else { t.raised }));
        ui.ctx().accesskit_node_builder(keep.id, |n| {
            n.set_description(if lake {
                tr("Keeps the lake shown, as one step to undo. Enter on the map does the same.")
            } else {
                tr("Keeps the land shown, as one step to undo. Enter on the map does the same.")
            });
        });
        let keep = keep.on_hover_text(tr("Enter on the map"));
        let remove = ui.add_enabled(!self.steps.points.is_empty(), egui::Button::new(tr("Remove last point")));
        // One button for what Escape does: with a shape drawn the shape goes and the tool stays, else the tool goes.
        let drawn = !self.steps.points.is_empty();
        let away = if drawn {
            let r = ui.button(tr("Discard")).on_hover_text(tr("Escape on the map"));
            ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(tr("Takes away the shape drawn; the tool stays in hand.")));
            r
        } else {
            super::put_away(ui, tr("Puts the tool away. Escape on the map does the same."))
        };
        focused |= [&slider, &typed, &another, &keep, &remove, &away].iter().any(|r| r.has_focus());
        if focused {
            self.canvas.region_focus = Some(Focus::ContextBar);
        }
        let made = ask.as_ref().and_then(|a| self.proposal_readout(a));
        let why = ask.as_ref().and_then(|a| self.proposals.failure(a)).map(str::to_owned);
        let wrong = seed_error(&o.typed.text);
        let room = self.about_room(ui);
        match (wrong, made, why, can) {
            (Some(wrong), ..) => drop(super::bar_text(ui, RichText::new(wrong).color(t.danger), room)),
            (None, Some(_), ..) if waits => {}
            (None, Some(made), ..) => {
                // What it came to is said in the status line, and here on hover.
                let more = trf("{what}. Nothing is kept yet: Enter keeps, Escape discards.", &[("what", made.trim_end_matches('.'))]);
                self.bar_hint(ui, tr("Enter keeps, Escape discards."), t.text, &more, room);
            }
            (None, None, Some(why), _) => {
                let text = trf(if lake { "No lake to show: {why}" } else { "No land to show: {why}" }, &[("why", &why)]);
                super::bar_text(ui, RichText::new(text).color(t.danger), room);
            }
            (None, None, None, true) if waits => {}
            (None, None, None, true) => {
                let text = if lake { tr("Making the lake…") } else { tr("Making the land…") };
                super::bar_text(ui, RichText::new(text).color(t.text_dim), room);
            }
            (None, None, None, false) => {
                let more = tr(
                    "Drag a shape, or click or Space to place points; drag a point to move it. Enter keeps what the map shows, Escape discards it; with nothing drawn, Escape puts the tool away.",
                );
                self.bar_hint(ui, tr(StepsKind::Outline.short_hint()), t.text_dim, more, room);
            }
        }
        if another.clicked() {
            o.next_seed();
            said = Some(tr("Another seed: the same shape, another coast.").to_owned());
        }
        self.outline = Some(o);
        if let Some(said) = said {
            self.say_outline(&said);
        }
        if keep.clicked() {
            self.keep_outline();
            // The button is off until another shape is drawn, and the keys are the map's: Escape puts the tool away. The key that
            // pressed the button is not one of them.
            ui.input_mut(|i| [egui::Key::Enter, egui::Key::Space].map(|key| i.consume_key(egui::Modifiers::NONE, key)));
            self.focus = Some(Focus::Canvas);
        } else if remove.clicked() {
            self.remove_steps_point();
        } else if away.clicked() {
            if drawn { self.cancel_steps() } else { self.choose_select() }
        }
    }

    /// About how wide the bar is on one row, with a lake's banks where lakes are offered.
    fn outline_width(&self, ui: &Ui) -> f32 {
        let own = if self.lake_tool { [tr("Make:"), tr("Bank:")] } else { ["", tr("Shore:")] };
        let labels = [self.steps_name(StepsKind::Outline), own[0], own[1], tr("Wander")];
        let choices = if self.lake_tool {
            [tr("Land"), tr("Lake")].into_iter().chain(Bank::ALL.map(|b| tr(b.name()))).collect::<Vec<_>>()
        } else {
            Shore::LAND.map(|s| tr(s.name())).to_vec()
        };
        let buttons: Vec<&str> = choices.into_iter().chain([tr("Try another"), tr("Keep"), tr("Remove last point"), tr("Put away")]).collect();
        let gap = ui.spacing().item_spacing.x;
        let typed = ui.spacing().interact_size.x + gap;
        labels.map(|l| super::text_width(ui, l) + gap).iter().sum::<f32>()
            + super::controls_width(ui, &buttons)
            + super::DENSITY_SLIDER
            + gap
            + typed
            + 5.0 * (gap + 6.0)
    }

    /// Says `said`; with no shape drawn, what to do next after it, which the bar may have no room for.
    pub(crate) fn say_outline(&mut self, said: &str) {
        let hint = tr(StepsKind::Outline.short_hint());
        if self.steps.points.is_empty() { self.say(format!("{said} {hint}")) } else { self.say(said) }
    }

    /// The tool's seed in Properties, to read, copy or type.
    pub(super) fn outline_settings(&mut self, ui: &mut Ui, t: &Tokens) {
        let Some(mut o) = self.outline.clone() else { return };
        let about = if self.outlining_lake() {
            tr("The same seed and shape make the same shore; Try another on the context bar above (F6) takes a new seed.")
        } else {
            tr("The same seed and shape make the same coast; Try another on the context bar above (F6) takes a new seed.")
        };
        let line = form::Row { label: tr("Seed"), note: Some(about), ..Default::default() };
        let typed = form::row(ui, t, line, |ui, label| {
            let typed = seed_field(ui, label, &mut o.typed, &mut o.seed, ui.available_width() - 2.0 * ui.spacing().button_padding.x);
            if let Some(why) = seed_error(&o.typed.text) {
                ui.label(RichText::new(why).color(t.danger));
            }
            typed
        });
        self.outline = Some(o);
        if let Some(seed) = typed {
            self.say(trf("Seed {seed}.", &[("seed", &seed.to_string())]));
        }
    }
}
