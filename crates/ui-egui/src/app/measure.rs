//! Measure (N-W-12, N-B-10): the length of a way and the area inside one, in what the map measures,
//! as `map.measure` gives them. It draws nothing.

use egui::Ui;
use fantasymapcraft_base::{Explain, ObjectId};
use fantasymapcraft_derive::{CancelToken, ViewId};
use fantasymapcraft_doc::Map;
use fantasymapcraft_tools::measure::{self, Scale};

use super::Editor;
use crate::canvas::steps::StepsKind;
use crate::i18n::{message, tr, trf};

/// The map something was measured on: which one is open, and as of which edit.
type On = (u64, ViewId);

/// What Measure measured last, kept so that a frame does not work it out again.
#[derive(Default)]
pub(crate) struct Measured {
    way: Option<Way>,
    /// The realm measured last in Properties, and what was said of it.
    realm: Option<(ObjectId, On, String)>,
}

/// A way or an area, and what was said of it.
struct Way {
    points: Vec<[f64; 2]>,
    round: bool,
    on: On,
    said: String,
}

/// `n` as a person reads it: whole from 100 up, else three digits that count.
fn rounded(n: f64) -> String {
    let digits = if n >= 100.0 {
        0
    } else if n >= 10.0 {
        1
    } else {
        2
    };
    let text = format!("{n:.digits$}");
    if digits == 0 { text } else { text.trim_end_matches('0').trim_end_matches('.').to_owned() }
}

/// A cell's own units in the person's language; one they typed for the map stays as typed.
fn unit_name(unit: &str) -> &str {
    match unit {
        "feet" => tr("feet"),
        "metres" => tr("metres"),
        typed => typed,
    }
}

/// `n` cells and what they stand for.
fn in_cells(n: f64, stands_for: &str) -> String {
    let n = rounded(n);
    let text = if n == "1" { "{cells} cell, {measure}" } else { "{cells} cells, {measure}" };
    trf(text, &[("cells", &n), ("measure", stands_for)])
}

/// `length`, in map units, in what the map measures.
fn length_text(scale: &Scale, length: f64) -> String {
    let unit = scale.unit.as_ref().map(|(unit, per)| trf("{n} {unit}", &[("n", &rounded(length * per)), ("unit", unit_name(unit))]));
    match (unit, scale.cells) {
        (Some(unit), Some(per)) => in_cells(length * per, &unit),
        (Some(unit), None) => unit,
        _ => trf(if rounded(length) == "1" { "{n} map unit" } else { "{n} map units" }, &[("n", &rounded(length))]),
    }
}

/// `area`, in square map units, in what the map measures.
fn area_text(scale: &Scale, area: f64) -> String {
    let unit = scale.unit.as_ref().map(|(unit, per)| trf("{n} square {unit}", &[("n", &rounded(area * per * per)), ("unit", unit_name(unit))]));
    match (unit, scale.cells) {
        (Some(unit), Some(per)) => in_cells(area * per * per, &unit),
        (Some(unit), None) => unit,
        _ => trf(if rounded(area) == "1" { "{n} square map unit" } else { "{n} square map units" }, &[("n", &rounded(area))]),
    }
}

impl Editor {
    /// What Measure's points measure so far; `None` for another tool or before there is a leg.
    pub(crate) fn measuring(&mut self) -> Option<String> {
        if self.steps.active != Some(StepsKind::Measure) || self.steps.points.len() < 2 {
            return None;
        }
        let (map, view) = self.session.view();
        let (map, on, points) = (map?, (self.adoptions, view), &self.steps.points);
        let round = self.steps.measure_area && points.len() > 2;
        if let Some(way) = self.measured.way.as_ref().filter(|w| (w.round, w.on) == (round, on) && w.points == *points) {
            return Some(way.said.clone());
        }
        let said = Self::way_text(map, points, round);
        self.measured.way = Some(Way { points: points.clone(), round, on, said: said.clone() });
        Some(said)
    }

    /// What `points` measure on `map`, along them or `round` them.
    fn way_text(map: &Map, points: &[[f64; 2]], round: bool) -> String {
        let scale = Scale::of(map);
        let length = length_text(&scale, measure::legs(points, round).iter().sum());
        if !round {
            return trf("Length: {length}.", &[("length", &length)]);
        }
        match measure::inside(map, points) {
            Ok(area) => trf("Area: {area}. The way round it: {length}.", &[("area", &area_text(&scale, area)), ("length", &length)]),
            Err(why) => trf("The way round it: {length}. No area: {why}", &[("length", &length), ("why", &message(&why.message()))]),
        }
    }

    /// The context bar's part of Measure: along a way or round an area, and a Battle map's lattice
    /// (what the points measure stands last on it). Whether one has the keyboard, and whether `focus` was given.
    pub(crate) fn measure_bar(&mut self, ui: &mut Ui, focus: bool) -> (bool, bool) {
        let mut area = self.steps.measure_area;
        let r = ui.checkbox(&mut area, tr("Round an area"));
        if focus {
            r.request_focus();
        }
        let focused = r.has_focus();
        if r.changed() {
            self.steps.measure_area = area;
            let how = tr(if area { "Measures round an area, and how large it is." } else { "Measures along a way." });
            let said = self.measuring().map_or_else(|| how.to_owned(), |m| format!("{how} {m}"));
            self.say(said);
        }
        (focused, focus)
    }

    /// A realm's area in Properties, worked out when it is asked for: a large coast takes a moment.
    pub(crate) fn realm_area(&mut self, ui: &mut Ui, id: ObjectId) {
        let (Some(map), view) = self.session.view() else { return };
        let on = (self.adoptions, view);
        if let Some((.., said)) = self.measured.realm.as_ref().filter(|(of, then, _)| (*of, *then) == (id, on)) {
            ui.label(said);
        }
        let r = ui.button(tr("Measure its area")).on_hover_text(tr("How large the realm is on land, without lakes."));
        if !r.clicked() {
            return;
        }
        match measure::realm(&CancelToken::new(), map, id) {
            Ok(Some(area)) => {
                let said = trf("Area on land: {area}", &[("area", &area_text(&Scale::of(map), area))]);
                self.say(said.clone());
                self.measured.realm = Some((id, on, said));
            }
            Ok(None) => {}
            Err(why) => self.warn(trf("The realm could not be measured: {why}", &[("why", &message(&why.message()))])),
        }
    }
}
