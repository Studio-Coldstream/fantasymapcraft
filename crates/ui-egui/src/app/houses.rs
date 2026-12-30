//! The Houses tool (R6 C4): a click on a street of a City map, or Space at the keyboard cursor,
//! lines the whole street with houses; a drag along it lines the part dragged over, which gets a step of the
//! street at either end where there is none. The bar says which sides, what houses, how close and how many front yards, or that the
//! tool takes houses away. Where a click would build is shown along the street before it
//! ([`reach`]). Every change is `houses.row` or `houses.clear` (rule 14).
//!
//! The bar also suggests the town's landmarks (R6 C9): **Suggest landmarks** asks `houses.landmarks_preview`
//! what a town of its size has and says it, with the kinds no pack draws yet; **Place them** keeps exactly that
//! with `houses.landmarks` and its stamp, in one undo step, and **Discard landmarks** drops it. Either gives the
//! keyboard back to Suggest landmarks. An offer is dropped, and said so, when the map changes under it or another
//! map is opened.

use egui::{RichText, Ui};
use fantasymapcraft_doc::CoreKind;
use fantasymapcraft_tools::houses::{Reach, Sides, reach};
use serde_json::{Value, json};

use super::Editor;
use crate::canvas::steps::{StepsKind, choices};
use crate::i18n::{tr, trf};
use crate::panels::{bar_separator, controls_width, text_width, wrap_if_needed};
use crate::theme::Tokens;

/// How far beside a street's edge a click still means it, in map units: a deep house.
const BESIDE_MU: f64 = 30.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HouseSize {
    Small,
    #[default]
    Mixed,
    Large,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Spacing {
    Scattered,
    #[default]
    Close,
    Packed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FrontYards {
    None,
    #[default]
    Some,
    Many,
}

/// What the bar says, kept between uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HouseTool {
    /// Takes houses away instead.
    pub removing: bool,
    /// Only the side of the street that is clicked.
    pub one_side: bool,
    pub size: HouseSize,
    pub spacing: Spacing,
    pub yards: FrontYards,
}

impl HouseTool {
    /// Each setting's name and choice (English keys), for Properties.
    pub(crate) fn shown(self) -> [(&'static str, &'static str); 4] {
        [
            ("Sides", if self.one_side { "This side" } else { "Both sides" }),
            ("Houses", label_of(&SIZES, &self.size)),
            ("Spacing", label_of(&SPACINGS, &self.spacing)),
            ("Front yards", label_of(&YARDS, &self.yards)),
        ]
    }

    /// The style's settings, as `houses.row` takes them; metres are map units of a new City map.
    fn settings(self) -> Value {
        let m = fantasymapcraft_tools::route::MU_PER_M;
        let [small, medium, large] = match self.size {
            HouseSize::Small => [8, 2, 0],
            HouseSize::Mixed => [5, 4, 1],
            HouseSize::Large => [1, 4, 5],
        };
        let mix: Vec<Value> = [("town.house.small", small), ("town.house.medium", medium), ("town.house.large", large)]
            .into_iter()
            .filter(|(_, weight)| *weight > 0)
            .map(|(slot, weight)| json!({ "slot": slot, "weight": weight }))
            .collect();
        let (density, gap) = match self.spacing {
            Spacing::Scattered => (0.55, [2.0 * m, 16.0 * m]),
            Spacing::Close => (0.9, [0.3 * m, 6.0 * m]),
            Spacing::Packed => (1.0, [0.0, 1.5 * m]),
        };
        let yards = match self.yards {
            FrontYards::None => 0.0,
            FrontYards::Some => 0.15,
            FrontYards::Many => 0.6,
        };
        json!({ "mix": mix, "density": density, "gap": gap, "yards": yards })
    }
}

/// The landmarks suggested and not yet placed: what `houses.landmarks` keeps with this stamp.
#[derive(Clone, Debug, PartialEq)]
pub struct Landmarks {
    pub stamp: Value,
    /// Their names, in the order they are placed.
    pub names: Vec<String>,
    /// Place them takes the keyboard when next drawn, as they are offered.
    pub focus: bool,
    /// The view of the map they were suggested on: another view drops them.
    pub view: u64,
}

/// The names in a list `houses.landmarks_preview` gives. They are not translated: each is the English name the
/// building takes on the map once placed (an object's name, the user's text from then on), as `houses.landmarks`
/// gives it.
fn names_in(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array).map(|a| a.iter().filter_map(|l| l.get("name").and_then(Value::as_str)).map(str::to_owned).collect()).unwrap_or_default()
}

/// The label of `v` in `all`.
fn label_of<'a, T: PartialEq>(all: &[(T, &'a str); 3], v: &T) -> &'a str {
    all.iter().find(|(x, _)| x == v).map_or("", |(_, label)| *label)
}

const SIZES: [(HouseSize, &str); 3] = [(HouseSize::Small, "Small"), (HouseSize::Mixed, "Mixed"), (HouseSize::Large, "Large")];
const SPACINGS: [(Spacing, &str); 3] = [(Spacing::Scattered, "Scattered"), (Spacing::Close, "Close"), (Spacing::Packed, "Packed")];
const YARDS: [(FrontYards, &str); 3] = [(FrontYards::None, "None"), (FrontYards::Some, "Some"), (FrontYards::Many, "Many")];

/// One setting on the bar: its name, then its choices. Returns what to say, and whether one has
/// the keyboard.
fn setting<T: Copy + PartialEq>(
    ui: &mut Ui,
    t: &Tokens,
    name: &'static str,
    what: &'static str,
    all: &[(T, &'static str); 3],
    now: &mut T,
) -> (Option<String>, bool) {
    let shown = all.map(|(v, label)| (v, tr(label)));
    // The name goes to the next row with its choices.
    let labels = shown.map(|(_, label)| label);
    let room = controls_width(ui, &labels) + text_width(ui, tr(name).to_owned()) + 3.0 * ui.spacing().item_spacing.x;
    wrap_if_needed(ui, room);
    bar_separator(ui);
    ui.label(RichText::new(tr(name)).color(t.text_dim));
    let (chosen, focused) = choices(ui, t, tr(name), tr(what), &shown, *now, false);
    let said = chosen.map(|v| {
        *now = v;
        let label = label_of(&shown, &v);
        trf("{setting}: {choice}.", &[("setting", tr(name)), ("choice", label)])
    });
    (said, focused)
}

impl Editor {
    /// The street the Houses tool would change from `at`, or by a drag from `at` to `to`.
    fn house_reach(&self, at: [f64; 2], to: Option<[f64; 2]>) -> Option<Reach> {
        // A hand that shook in a click did not choose a part.
        let to = to.filter(|to| (to[0] - at[0]).abs().max((to[1] - at[1]).abs()) > self.canvas.snap_reach_mu());
        reach(&self.newest()?, at, to, self.steps.houses.one_side, BESIDE_MU.max(self.canvas.snap_reach_mu()), !self.steps.houses.removing)
    }

    /// Where the tool would work under the pointer or the keyboard cursor, for the canvas to show
    /// (and tests).
    pub fn house_edges(&self) -> Vec<Vec<[f64; 2]>> {
        let Some(at) = self.canvas.lead().filter(|_| self.steps.active == Some(StepsKind::Houses)) else { return Vec::new() };
        let found = match self.canvas.drag_from() {
            Some(from) => self.house_reach(from, Some(at)),
            None => self.house_reach(at, None),
        };
        found.map(|r| r.edges).unwrap_or_default()
    }

    /// Lines the street at `at`, or the part of it that a drag from `at` to `to` went along, with
    /// houses, or takes them away.
    pub(crate) fn build_houses(&mut self, at: [f64; 2], to: Option<[f64; 2]>) {
        let Some(Reach { street, side, whole, .. }) = self.house_reach(at, to) else {
            self.warn(tr("No street there: click a street, or just beside it."));
            return;
        };
        let name = self.newest().and_then(|m| m.object(street).map(|o| o.content().name.clone())).filter(|n| !n.is_empty());
        let name = name.unwrap_or_else(|| tr("the street").to_owned());
        let mut params = json!({ "street": street.raw(), "side": match side { Sides::Both => "both", Sides::Left => "left", Sides::Right => "right" } });
        if let Some(to) = to.filter(|_| !whole) {
            params["between"] = json!([at, to]);
            params["exact"] = json!(true);
        }
        if self.steps.houses.removing {
            if self.edit("houses.clear", params).is_some() {
                self.say_edit(trf("Took the houses off {street}.", &[("street", &name)]));
            }
            return;
        }
        if let (Some(p), Value::Object(settings)) = (params.as_object_mut(), self.steps.houses.settings()) {
            p.extend(settings);
        }
        // Along a part, or where the street has just these houses, those that were taken away come back.
        params["rebuild"] = json!(!whole);
        let unchanged = |value: &Value| value.get("changed").and_then(Value::as_bool) == Some(false);
        let mut done = self.edit("houses.row", params.clone());
        if whole && done.as_ref().is_some_and(unchanged) {
            params["rebuild"] = json!(true);
            done = self.edit("houses.row", params);
        }
        if let Some(value) = done {
            if unchanged(&value) {
                self.say(trf("{street} has these houses already.", &[("street", &name)]));
            } else {
                self.say_edit(trf("Lined {street} with houses.", &[("street", &name)]));
            }
        }
    }

    /// The Houses tool's settings on the context bar. Returns whether one has the keyboard.
    pub(crate) fn houses_bar(&mut self, ui: &mut Ui, t: &Tokens, focus: bool) -> bool {
        let mut said = Vec::new();
        let mut tool = self.steps.houses;
        let (act, mut focused) = choices(ui, t, tr("What the tool does"), tr("houses"), &[(false, tr("Build")), (true, tr("Take away"))], tool.removing, focus);
        if let Some(removing) = act {
            tool.removing = removing;
            said.push(tr(if removing { "Click a street to take its houses away." } else { "Click a street to line it with houses." }).to_owned());
        }
        bar_separator(ui);
        let sides = [(false, tr("Both sides")), (true, tr("This side"))];
        let (one, on) = choices(ui, t, tr("Sides"), tr("sides of the street"), &sides, tool.one_side, false);
        focused |= on;
        if let Some(one) = one {
            tool.one_side = one;
            said.push(tr(if one { "Only the side of the street that you click." } else { "Both sides of the street." }).to_owned());
        }
        // Shown while houses are taken away too, so the canvas below holds still; choosing one
        // goes back to building.
        for (text, on) in [
            setting(ui, t, "Houses", "size of the houses", &SIZES, &mut tool.size),
            setting(ui, t, "Spacing", "spacing of the houses", &SPACINGS, &mut tool.spacing),
            setting(ui, t, "Front yards", "front yards", &YARDS, &mut tool.yards),
        ] {
            focused |= on;
            tool.removing &= text.is_none();
            said.extend(text);
        }
        self.steps.houses = tool;
        for text in said {
            self.say(text);
        }
        focused |= self.landmarks_bar(ui, t);
        focused
    }

    /// The town's landmarks on the Houses bar: Suggest, then Place them or Discard landmarks. Returns whether one has
    /// the keyboard.
    fn landmarks_bar(&mut self, ui: &mut Ui, t: &Tokens) -> bool {
        bar_separator(ui);
        // An offer made on another view of the map is not what Place them would place.
        if self.steps.landmarks.as_ref().is_some_and(|o| o.view != self.session.view().1.0) {
            self.steps.landmarks = None;
            self.steps.landmarks_back = false;
            self.say(tr("The map changed, so the suggested landmarks were dropped. Suggest them again."));
        }
        let Some(offer) = self.steps.landmarks.clone() else {
            let hint = tr("Suggests the church, hall and other buildings a town of this size has, and where they stand. Nothing changes until you place them.");
            let r = ui.button(tr("Suggest landmarks")).on_hover_text(hint);
            if std::mem::take(&mut self.steps.landmarks_back) {
                r.request_focus();
            }
            if r.clicked() {
                self.suggest_landmarks();
            }
            return r.has_focus();
        };
        ui.label(RichText::new(trf("Landmarks: {names}", &[("names", &offer.names.join(", "))])).color(t.text_dim));
        let place = ui.add(egui::Button::new(RichText::new(tr("Place them")).color(t.on_accent).strong()).fill(t.accent));
        let discard = ui.button(tr("Discard landmarks"));
        if offer.focus {
            place.request_focus();
            if let Some(o) = self.steps.landmarks.as_mut() {
                o.focus = false;
            }
        }
        let focused = place.has_focus() || discard.has_focus();
        if place.clicked() {
            self.steps.landmarks = None;
            self.steps.landmarks_back = true;
            if self.edit("houses.landmarks", json!({ "stamp": offer.stamp })).is_some() {
                self.say_edit(trf("Placed {names}.", &[("names", &offer.names.join(", "))]));
            }
        } else if discard.clicked() {
            self.steps.landmarks = None;
            self.steps.landmarks_back = true;
            self.say(tr("The landmarks were discarded."));
        }
        focused
    }

    /// Asks `houses.landmarks_preview` what the town would get, says it, and offers to place it.
    pub(crate) fn suggest_landmarks(&mut self) {
        let outcome = match self.admit_as(&self.authority(), "houses.landmarks_preview", json!({})) {
            Ok(fantasymapcraft_engine::Admission::Done(outcome)) => outcome,
            Ok(_) => return,
            Err(r) => {
                self.warn(self.told(&fantasymapcraft_base::Explain::message(&r)));
                return;
            }
        };
        let v = &outcome.value;
        let names = names_in(v.get("landmarks"));
        let houses = v.get("houses").and_then(Value::as_u64).unwrap_or(0).to_string();
        let joined = names.join(", ");
        let args = [("houses", houses.as_str()), ("names", joined.as_str())];
        // Whole sentences, one for each size, so each translates as a whole.
        let head = match (v.get("size").and_then(Value::as_str), names.is_empty()) {
            (Some("city"), true) => trf("Nothing to add for a city of {houses} houses.", &args),
            (Some("town"), true) => trf("Nothing to add for a town of {houses} houses.", &args),
            (_, true) => trf("Nothing to add for a village of {houses} houses.", &args),
            (Some("city"), false) => trf("For a city of {houses} houses: {names}. Place them, or discard them.", &args),
            (Some("town"), false) => trf("For a town of {houses} houses: {names}. Place them, or discard them.", &args),
            (_, false) => trf("For a village of {houses} houses: {names}. Place them, or discard them.", &args),
        };
        let standing = names_in(v.get("standing"));
        let stands = (!standing.is_empty()).then(|| trf("Standing already: {names}.", &[("names", &standing.join(", "))]));
        let said: Vec<String> = std::iter::once(head).chain(stands).chain(outcome.notices.iter().map(|n| self.told(n))).collect();
        let stamp = v.get("stamp").cloned();
        match stamp.filter(|_| !names.is_empty()) {
            Some(stamp) => {
                self.steps.landmarks = Some(Landmarks { stamp, names, focus: true, view: self.session.view().1.0 });
                self.say(said.join(" "));
            }
            // Nothing to place: what could not be is said as a warning (rule 15).
            None if outcome.notices.is_empty() => self.say(said.join(" ")),
            None => self.warn(said.join(" ")),
        }
    }

    /// Whether the tool is offered on layer `core`.
    pub(crate) fn builds_houses(core: CoreKind) -> bool {
        matches!(core, CoreKind::CityBuildings | CoreKind::CityStreets)
    }
}
