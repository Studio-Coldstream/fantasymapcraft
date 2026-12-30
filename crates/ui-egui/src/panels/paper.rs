//! The Paper sheet: the built-in paper presets, and the paper's Wear (D239; mockup 07): a slider
//! and a typed value (a percent, or a count of fold lines) for each setting, held as they move and
//! sent as one `paper.adjust` step when the pointer or the arrow key lets go. Its Roll (D239 RP3b):
//! a box for each edge that rolls, and once one does, the roll's shape, set as the wear is, each
//! one `paper.roll` step.

use egui::{RichText, Ui};
use fantasymapcraft_doc::paper::MAX_FOLDS;
use fantasymapcraft_doc::{MapKind, PaperMarks, PaperSheet, RollEdges};
use serde_json::json;

use crate::app::{Editor, Focus};
use crate::i18n::{tr, tr_text, trf};
use crate::panels::form;
use crate::theme::Tokens;

/// The Wear settings: `paper.adjust`'s parameter, the label, the slider's accessible name (which
/// starts with the label, rule 21), what is said when it is set, and its scale. A sheet whose
/// recipe does not draw one still keeps it, and the map says it is not drawn.
type Setting = (&'static str, &'static str, &'static str, &'static str, Scale);

const WEAR: [Setting; 10] = [
    ("age", "Age", "Age of the paper", "Paper age at {n} %.", Scale::Percent),
    ("edge_jaggedness", "Edge raggedness", "Edge raggedness of the paper", "Paper edge raggedness at {n} %.", Scale::Percent),
    ("edge_wear", "Edge wear", "Edge wear of the paper: nicks, tears and lost corners", "Paper edge wear at {n} %.", Scale::Percent),
    ("tint", "Tint", "Tint of the paper, from fresh cream to old brown", "Paper tint at {n} %.", Scale::Percent),
    ("stains", "Stains", "Stains on the paper: tide marks and cup rings", "Paper stains at {n} %.", Scale::Percent),
    ("foxing", "Spots", "Spots on the paper, small and brown", "Paper spots at {n} %.", Scale::Percent),
    ("burn", "Burn", "Burn along the paper's edge, in charred stretches", "Paper burn at {n} %.", Scale::Percent),
    ("grain", "Grain", "Grain of the paper's surface", "Paper grain at {n} %.", Scale::Percent),
    ("fold_cols", "Folds across", "Folds across the paper", "Folds across the paper: {n}.", Scale::Folds),
    ("fold_rows", "Folds down", "Folds down the paper", "Folds down the paper: {n}.", Scale::Folds),
];

/// The roll's shape, as the Wear settings are, sent as `paper.roll`'s parameter (the two ends'
/// flare as its `flare` pair).
const ROLL: [Setting; 7] = [
    ("turns", "Turns", "Turns of the roll", "Roll turns at {n}.", Scale::Turns),
    ("looseness", "Looseness", "Looseness of the roll, from tight to loose", "Roll looseness at {n} %.", Scale::Percent),
    ("taper", "Taper", "Taper of the roll toward one end", "Roll taper at {n} %.", Scale::Signed),
    ("skew", "Lean", "Lean of the roll off its edge", "Roll lean at {n} %.", Scale::Signed),
    ("waviness", "Waves", "Waves along the roll", "Roll waves at {n} %.", Scale::Percent),
    ("flare_first", "Flare at the first end", "Flare at the first end of the roll", "Roll flare at its first end at {n} %.", Scale::Percent),
    ("flare_last", "Flare at the last end", "Flare at the last end of the roll", "Roll flare at its last end at {n} %.", Scale::Percent),
];

/// The edges that roll: `paper.roll`'s name, the box's label, and what is said when it rolls and
/// when it is laid flat.
const EDGES: [(&str, &str, &str, &str); 4] = [
    ("top", "Roll the top edge", "The top edge rolls.", "The top edge lies flat."),
    ("bottom", "Roll the bottom edge", "The bottom edge rolls.", "The bottom edge lies flat."),
    ("left", "Roll the left edge", "The left edge rolls.", "The left edge lies flat."),
    ("right", "Roll the right edge", "The right edge rolls.", "The right edge lies flat."),
];

/// How a setting is shown and sent: a share as a whole percent, a count of fold lines, a share
/// from -1 to 1 as a signed percent, or a roll's turns in tenths.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scale {
    Percent,
    Folds,
    Signed,
    Turns,
}

impl Scale {
    fn range(self) -> std::ops::RangeInclusive<i16> {
        match self {
            Scale::Percent => 0..=100,
            Scale::Folds => 0..=i16::from(MAX_FOLDS),
            Scale::Signed => -100..=100,
            Scale::Turns => 4..=16,
        }
    }

    /// What the command takes for the shown value `v`: a fold count as a whole number.
    fn sent(self, v: i16) -> serde_json::Value {
        match self {
            Scale::Folds => json!(v),
            _ => json!(self.share(v)),
        }
    }

    /// The shown value `v` as the command holds it.
    fn share(self, v: i16) -> f64 {
        match self {
            Scale::Percent | Scale::Signed => f64::from(v) / 100.0,
            Scale::Folds => f64::from(v),
            Scale::Turns => f64::from(v) / 10.0,
        }
    }

    /// The shown value of `x` as the command holds it.
    fn shown(self, x: f64) -> i16 {
        let v = match self {
            Scale::Percent | Scale::Signed => x * 100.0,
            Scale::Folds => x,
            Scale::Turns => x * 10.0,
        };
        let (lo, hi) = (*self.range().start(), *self.range().end());
        if v.is_nan() { lo } else { (v.round() as i16).clamp(lo, hi) }
    }

    /// `v` as said and read out.
    fn text(self, v: i16) -> String {
        match self {
            Scale::Percent | Scale::Signed => format!("{v} %"),
            Scale::Folds => v.to_string(),
            Scale::Turns => format!("{:.1}", f64::from(v) / 10.0),
        }
    }
}

impl Editor {
    pub(super) fn paper_sheet(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        self.sheet_header(ui, tr("Set paper"));
        let paper = self.session.view().0.and_then(|m| m.paper()).cloned();
        let current = paper.as_ref().map(|p| crate::app::packages::paper_key(p.preset.pack.as_str(), p.preset.id.as_str()));
        ui.label(match &paper {
            Some(p) => trf("Current paper: {name}", &[("name", &self.paper_name(p.preset.pack.as_str(), p.preset.id.as_str()))]),
            None => tr("The map has no paper yet.").to_owned(),
        });
        ui.add_space(6.0);
        let papers = self.map_papers();
        let start = self.take_focus(Focus::SheetStart);
        let named: Vec<(Option<usize>, String)> = papers.iter().enumerate().map(|(i, (_, name))| (Some(i), tr_text(name))).collect();
        let choices: Vec<(Option<usize>, &str)> = named.iter().map(|(i, name)| (*i, name.as_str())).collect();
        let had = papers.iter().position(|(id, _)| current.as_deref() == Some(id.as_str()));
        let mut chosen = had;
        // The keyboard starts on the map's own, or on the first where that is none of these.
        if start && had.is_none() {
            self.focus = Some(Focus::SheetStart);
        }
        if super::form::strip(ui, &t, ("Paper", "paper"), None, &choices, &mut chosen, start) {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        if let Some((id, _)) = chosen.filter(|_| chosen != had).and_then(|i| papers.get(i)) {
            self.set_paper(id);
        }
        self.way_to_packages(ui, &t, &self.papers_not_shown());
        let holding = ui.input(|i| i.pointer.any_down() || i.key_down(egui::Key::ArrowLeft) || i.key_down(egui::Key::ArrowRight));
        // A held Roll value is dropped too once the sheet lies flat: its row is gone.
        let gone = |(id, param, _): (fantasymapcraft_base::ObjectId, &str, i16)| {
            paper.as_ref().is_none_or(|p| p.id != id || p.surface.is_none() && ROLL.iter().any(|(r, ..)| *r == param))
        };
        if self.paper_held.is_some_and(gone) {
            self.paper_held = None;
            self.paper_stale = holding;
        }
        if let Some(paper) = paper {
            ui.add_space(10.0);
            ui.label(RichText::new(tr("Wear")).strong());
            let q = &paper.params;
            let shares = [
                ("age", q.age),
                ("edge_jaggedness", q.edge_jaggedness),
                ("edge_wear", q.edge_wear),
                ("tint", q.tint),
                ("stains", q.stains),
                ("foxing", q.foxing),
                ("burn", q.burn),
                ("grain", q.grain),
            ];
            for (param, now) in shares {
                self.paper_wear(ui, paper.id, param, Scale::Percent.shown(now));
            }
            for (param, now) in [("fold_cols", q.folds.cols), ("fold_rows", q.folds.rows)] {
                self.paper_wear(ui, paper.id, param, Scale::Folds.shown(f64::from(now)));
            }
            self.paper_roll(ui, &paper);
            self.paper_marks(ui);
        }
        self.town_ground(ui);
        // Cleared once let go, after the sliders: the release frame's value is ignored too.
        self.paper_stale &= holding;
        ui.add_space(8.0);
        ui.label(
            RichText::new(tr(
                "A rolled sheet is drawn rolled here and in an export of the whole map; an export of a part of it shows the sheet flat. Some wear that older sheets ask for is not drawn; the map says so then.",
            ))
            .color(t.text_dim)
            .small(),
        );
    }

    /// The roll (D239 RP3b): a box for each edge, each a `paper.roll` step, said; once an edge
    /// rolls, the roll's shape.
    fn paper_roll(&mut self, ui: &mut Ui, paper: &PaperSheet) {
        ui.add_space(10.0);
        ui.label(RichText::new(tr("Roll")).strong());
        let edges = paper.surface.as_ref().map(|r| r.edges).unwrap_or_default();
        let on = |e: RollEdges| [e.top, e.bottom, e.left, e.right];
        for (i, (_, label, rolls, flat)) in EDGES.iter().enumerate() {
            let mut now = on(edges);
            if ui.checkbox(&mut now[i], tr(label)).changed() {
                let names: Vec<&str> = EDGES.iter().zip(now).filter_map(|((name, ..), on)| on.then_some(*name)).collect();
                let said = if names.is_empty() {
                    "The paper lies flat."
                } else if now[i] {
                    rolls
                } else {
                    flat
                };
                if self.edit("paper.roll", json!({ "edges": names })).is_some() {
                    self.say_edit(tr(said));
                }
            }
        }
        if let Some(r) = &paper.surface {
            let mut into = !r.whole_map;
            let tick = ui.checkbox(&mut into, tr("The map runs into the rolls"));
            let tick = tick.on_hover_text(tr(
                "Off, the whole map lies flat and the rolls are more paper beyond it. The sheet is then larger, so its stains and tears are in other places.",
            ));
            if tick.changed() && self.edit("paper.roll", json!({ "whole_map": !into })).is_some() {
                self.say_edit(tr(if into { "The map runs into the rolls." } else { "The whole map lies flat between the rolls." }));
            }
            // With the whole map in sight there is nothing to look under.
            let mut peek = self.peeks();
            let look = ui.add_enabled(self.paper_hides(), egui::Checkbox::new(&mut peek, tr("Look under the rolled paper")));
            if look.on_disabled_hover_text(tr("The rolls hide nothing of this map.")).changed() {
                self.command("view.peek_roll");
            }
            let shape = [
                ("turns", r.turns),
                ("looseness", r.looseness),
                ("taper", r.taper),
                ("skew", r.skew),
                ("waviness", r.waviness),
                ("flare_first", r.end_flare[0]),
                ("flare_last", r.end_flare[1]),
            ];
            for (param, now) in shape {
                if let Some(&(.., scale)) = ROLL.iter().find(|(p, ..)| *p == param) {
                    self.paper_wear(ui, paper.id, param, scale.shown(now));
                }
            }
        }
    }

    /// The marks' layer (D240): shown or hidden, and under the map (just above the paper) or over
    /// it, each a `paper.place_marks` step, said.
    fn paper_marks(&mut self, ui: &mut Ui) {
        let marks = self.session.view().0.and_then(|m| m.settings().paper_marks).unwrap_or(PaperMarks::DEFAULT);
        ui.add_space(10.0);
        ui.label(RichText::new(tr("Marks")).strong());
        let mut shown = marks.visible;
        if ui.checkbox(&mut shown, tr("Show the paper's marks")).changed() && self.edit("paper.place_marks", json!({ "visible": shown })).is_some() {
            self.say_edit(tr(if shown { "Paper marks shown." } else { "Paper marks hidden." }));
        }
        let mut over = marks.over_all;
        let where_ = [(false, tr("Under the map")), (true, tr("Over the map"))];
        if super::form::strip(ui, &Tokens::get(ui.ctx()), ("Marks", "marks"), None, &where_, &mut over, false) {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        if over != marks.over_all && self.edit("paper.place_marks", json!({ "over_all": over })).is_some() {
            self.say_edit(if over { tr("Paper marks over the map.") } else { tr("Paper marks under the map.") });
        }
    }

    /// Whether the paper's marks lie over the land too, a tick in the land's Properties: the same setting as Marks above, of the
    /// whole map. None where the map has no paper.
    pub(super) fn paper_shows_through(&mut self, ui: &mut Ui, t: &Tokens) {
        let Some(map) = self.session.view().0.filter(|m| m.paper().is_some()) else { return };
        let marks = map.settings().paper_marks.unwrap_or(PaperMarks::DEFAULT);
        let was = marks.over_all && marks.visible;
        let mut over = was;
        let note = Some(tr("Tick to draw the paper's grain, stains and dark edges over the whole map. Same setting as Over the map in Set paper."));
        let r = form::row(ui, t, form::Row { note, ..Default::default() }, |ui, _| ui.checkbox(&mut over, tr("Paper shows through")));
        if r.has_focus() {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        if over != was {
            let asked = if over { json!({ "over_all": true, "visible": true }) } else { json!({ "over_all": false }) };
            if self.edit("paper.place_marks", asked).is_some() {
                self.say_edit(tr(if over { "Paper marks over the map." } else { "Paper marks under the map." }));
            }
        }
    }

    /// What covers a City map's open ground (R6 C10), a `map.set_ground` step, said.
    fn town_ground(&mut self, ui: &mut Ui) {
        let Some(map) = self.session.view().0.filter(|m| m.kind() == MapKind::City) else { return };
        let mut grass = map.settings().ground.is_some();
        ui.add_space(10.0);
        ui.label(RichText::new(tr("Ground")).strong());
        if ui.checkbox(&mut grass, tr("Grass on the open ground")).changed()
            && self.edit("map.set_ground", json!({ "cover": if grass { "grass" } else { "bare" } })).is_some()
        {
            self.say_edit(tr(if grass { "The open ground is grass." } else { "The open ground is bare paper." }));
        }
    }

    /// One Wear or Roll setting: a slider and a typed value, drawn as they are held and sent as
    /// one `paper.adjust` or `paper.roll` step when the pointer or the arrow key lets go.
    fn paper_wear(&mut self, ui: &mut Ui, sheet: fantasymapcraft_base::ObjectId, param: &'static str, now: i16) {
        let (found, command) = match WEAR.iter().find(|(p, ..)| *p == param) {
            Some(w) => (Some(w), "paper.adjust"),
            None => (ROLL.iter().find(|(p, ..)| *p == param), "paper.roll"),
        };
        let Some(&(_, label, name, said, scale)) = found else { return };
        let t = Tokens::get(ui.ctx());
        let shown = match self.paper_held {
            Some((_, held, v)) if held == param => v,
            _ => now,
        };
        let mut value = shown;
        // Scoped to the paper sheet: text typed for one paper is never kept for another.
        let (slider, typed) = ui
            .push_id(("paper-wear", sheet, param), |ui| {
                super::form::row(ui, &t, tr(label), |ui, _| {
                    ui.horizontal(|ui| {
                        let room = super::form::Room::of(ui);
                        ui.spacing_mut().item_spacing.x = room.gap;
                        ui.spacing_mut().slider_width = room.rail;
                        // A rail and a fill from theme tokens, 3:1 against the sheet (rule 21).
                        ui.visuals_mut().widgets.inactive.bg_fill = t.field_border;
                        ui.visuals_mut().selection.bg_fill = t.marker;
                        let slider = ui.add(egui::Slider::new(&mut value, scale.range()).show_value(false).trailing_fill(true));
                        let typed = egui::DragValue::new(&mut value).range(scale.range()).update_while_editing(false);
                        let typed = match scale {
                            Scale::Percent | Scale::Signed => typed.suffix(" %"),
                            Scale::Folds => typed,
                            Scale::Turns => typed
                                .custom_formatter(|n, _| format!("{:.1}", n / 10.0))
                                .custom_parser(|s| s.trim().replace(',', ".").parse::<f64>().ok().filter(|t| t.is_finite()).map(|t| t * 10.0)),
                        };
                        let unit = if matches!(scale, Scale::Percent | Scale::Signed) { "%" } else { "" };
                        (slider, super::form::number_field(ui, &t, room.field, unit, |ui, _| ui.add(typed)))
                    })
                    .inner
                })
            })
            .inner;
        ui.ctx().accesskit_node_builder(slider.id, |b| {
            b.set_label(tr(name));
            b.set_value(scale.text(value));
        });
        let typed_name = match scale {
            Scale::Percent | Scale::Signed => "{name} in percent",
            Scale::Folds | Scale::Turns => "{name} as a number",
        };
        ui.ctx().accesskit_node_builder(typed.id, |b| b.set_label(trf(typed_name, &[("name", tr(name))])));
        if slider.has_focus() || typed.has_focus() {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        if self.paper_stale {
            return;
        }
        if value != shown {
            self.paper_held = Some((sheet, param, value));
            ui.ctx().request_repaint();
        }
        // Left or Right held on the slider steps it like a drag. Up and Down on the typed percent
        // change only its text, which is sent at Enter (`update_while_editing(false)`).
        let keys = slider.has_focus() && ui.input(|i| i.key_down(egui::Key::ArrowLeft) || i.key_down(egui::Key::ArrowRight));
        if keys || [&slider, &typed].iter().any(|r| r.is_pointer_button_down_on() || r.dragged()) {
            return;
        }
        if let Some((_, held, v)) = self.paper_held
            && held == param
        {
            self.paper_held = None;
            let flare = |end: usize| {
                let ends = self.session.view().0.and_then(|m| m.paper()).and_then(|p| p.surface.as_ref()).map_or([0.0; 2], |r| r.end_flare);
                // The other end as the sheet holds it, not as its row rounds it.
                let mut ends = ends;
                ends[end] = scale.share(v);
                json!({ "flare": ends })
            };
            let params = match param {
                "flare_first" => flare(0),
                "flare_last" => flare(1),
                _ => json!({ param: scale.sent(v) }),
            };
            let n = match scale {
                Scale::Turns => scale.text(v),
                _ => v.to_string(),
            };
            if v != now && self.edit(command, params).is_some() {
                self.say_edit(trf(said, &[("n", &n)]));
            }
        }
    }
}
