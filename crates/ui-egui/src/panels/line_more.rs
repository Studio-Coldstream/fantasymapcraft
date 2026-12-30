//! What the selected rivers and roads have beside its width, in Properties: the width of a river's banks, and the size of the bridges a
//! road makes by itself where it crosses rivers (`route.restyle`'s `bank` and `bridges`). Each is one choice of a few, one
//! undo step; a value none of them is, given by a command, is a choice of its own, marked, with its number.

use egui::Ui;
use fantasymapcraft_base::ObjectId;
use fantasymapcraft_doc::{LineShape, Map, Payload};
use fantasymapcraft_tools::{line_restyle, river};
use serde_json::{Value, json};

use super::form;
use super::line_width::{alike, how_many_of, said_for};
use crate::app::{Editor, Focus};
use crate::i18n::{tr, trf};
use crate::theme::Tokens;

/// The widths of a river's banks that are offered, as shares of a usual river's, by the names they are shown by.
const BANKS: [(&str, f64); 3] = [("None", 0.0), ("Thin", river::THIN_BANK), ("Wide", 0.18)];
/// The sizes of a road's own bridges that are offered, times as they are made; 0 none.
const BRIDGES: [(&str, f64); 4] = [("None", 0.0), ("Usual", 1.0), ("Larger", 2.0), ("Largest", 3.0)];

/// A number as it is said: with no more decimals than it needs, two at most.
fn plain(v: f64) -> String {
    format!("{}", (v * 100.0).round() / 100.0)
}

/// The rivers and the roads among some lines, with what their choices are now.
#[derive(Default)]
struct More {
    rivers: Vec<ObjectId>,
    /// The width of their banks, none for the look's.
    banks: Vec<Option<f64>>,
    /// The World map's roads and trails, which make bridges.
    roads: Vec<ObjectId>,
    /// How large each road's are, times as made, and whether some of them have a size of their own.
    bridges: Vec<(f64, bool)>,
}

impl More {
    fn of(map: &Map, ids: &[ObjectId]) -> More {
        let mut more = More::default();
        for id in ids {
            let Some(Payload::Line(line)) = map.object(*id).map(|o| o.payload()) else { continue };
            match &line.shape {
                LineShape::River { preset, .. } => {
                    more.rivers.push(*id);
                    more.banks.push(preset.bank_mu);
                }
                LineShape::Route { class, .. } if line_restyle::makes_bridges(map.kind(), *class) => {
                    let own = line.bridges.as_ref();
                    more.roads.push(*id);
                    more.bridges.push((own.and_then(|b| b.size).unwrap_or(1.0), own.is_some_and(|b| !b.over.is_empty())));
                }
                LineShape::Route { .. } => {}
            }
        }
        more
    }
}

impl Editor {
    /// One choice of `choices` in a row called `name`, `now` marked: a choice of its own, called `own`, where it is none of them;
    /// none where the lines differ (`None`), which the label says; `note`: for how many. What was chosen.
    fn line_choice(
        &mut self,
        ui: &mut Ui,
        t: &Tokens,
        (words, note, editable): ([&'static str; 3], Option<String>, bool),
        choices: &[(f64, &str)],
        (now, own): (Option<f64>, &str),
    ) -> Option<f64> {
        let [name, noun, about] = words;
        let marked = now.unwrap_or(f64::MIN);
        let mut chosen = marked;
        let mut choices = choices.to_vec();
        if now.is_some() && !choices.iter().any(|c| c.0 == marked) {
            choices.push((marked, own));
        }
        let strip = |ui: &mut Ui| form::strip(ui, t, (name, noun), Some(about), &choices, &mut chosen, false);
        let line = form::Row { label: tr(name), how: now.is_none().then(|| tr("mixed")), note: note.as_deref(), ..Default::default() };
        if form::row(ui, t, line, |ui, _| ui.add_enabled_ui(editable, strip).inner) {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        (chosen != marked).then_some(chosen)
    }

    /// The banks of the rivers, and the bridges of the World map's roads and trails, among `ids`: a choice for all of each.
    pub(super) fn line_more_rows(&mut self, ui: &mut Ui, t: &Tokens, ids: &[ObjectId]) {
        let Some(map) = self.session.view().0 else { return };
        let more = More::of(map, ids);
        let usual = river::usual_width(map);
        let locked = |ids: &[ObjectId]| ids.iter().any(|id| crate::canvas::points::is_object_locked(map, *id));
        let (banks_editable, bridges_editable) = (!locked(&more.rivers), !locked(&more.roads));
        let mut call: Option<(&[ObjectId], Value, String)> = None;
        if !more.rivers.is_empty() {
            // Rounded to what is written, so what a choice gave is that choice again.
            let width = |share: f64| (share * usual * 100.0).round() / 100.0;
            let mut choices = vec![(f64::NEG_INFINITY, tr("As the look has them"))];
            choices.extend(BANKS.map(|(name, share)| (width(share), tr(name))));
            let now = alike(more.banks.iter().map(|b| b.unwrap_or(f64::NEG_INFINITY)));
            let own = trf("Own ({n} map units)", &[("n", &plain(now.unwrap_or(0.0)))]);
            let about = "How wide the line along both sides of the river is.";
            let note = (more.rivers.len() < ids.len()).then(|| how_many_of(more.rivers.len(), 0));
            if let Some(to) = self.line_choice(ui, t, (["Banks", "width of the banks", about], note, banks_editable), &choices, (now, &own)) {
                let bank = if to.is_finite() { json!(to) } else { json!("look") };
                let name = choices.iter().find(|c| c.0 == to).map_or("", |c| c.1);
                let said = said_for(&trf("Width of the banks: {how}.", &[("how", name)]), more.rivers.len(), 0);
                call = Some((&more.rivers, json!({ "bank": bank }), said));
            }
        }
        if !more.roads.is_empty() {
            let choices = BRIDGES.map(|(name, size)| (size, tr(name)));
            // One of the choices is marked only where it is so of every river's.
            let apart = more.bridges.iter().any(|(_, apart)| *apart);
            let size = alike(more.bridges.iter().map(|(size, _)| *size)).filter(|_| !apart);
            let own = if apart { tr("Not all alike").to_owned() } else { trf("Own ({n} times as made)", &[("n", &plain(size.unwrap_or(1.0)))]) };
            let now = if apart && more.roads.len() == 1 { Some(f64::NEG_INFINITY) } else { size };
            let about = "The bridges the road makes by itself where it crosses rivers. None: it runs on over the water, with no ford.";
            let note = (more.roads.len() < ids.len()).then(|| how_many_of(0, more.roads.len()));
            if let Some(to) = self.line_choice(ui, t, (["Bridges", "bridges", about], note, bridges_editable), &choices, (now, &own)) {
                let size = if to == 0.0 { json!("none") } else { json!(to) };
                let name = choices.iter().find(|c| c.0 == to).map_or("", |c| c.1);
                let said = said_for(&trf("Bridges: {how}.", &[("how", name)]), 0, more.roads.len());
                call = Some((&more.roads, json!({ "bridges": size }), said));
            }
        }
        if let Some((ids, params, said)) = call
            && self.edit_many("route.restyle", ids, &params)
        {
            self.acted_edit(said);
        }
    }
}
