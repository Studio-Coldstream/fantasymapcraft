//! The "Scale bar and frame" sheet of the Finish tab (R5 EX3): what the map measures
//! (`map.set_distance`), its scale bar (`finish.scale_bar`), its frame (`finish.frame`) and, on a
//! City map, its key of places (`finish.place_key`, R6 C8: the places it numbers listed, its heading
//! a field), each change one command and one undo step.
//!
//! The fields show what the map stores. Each is written anew when its own value there changes (an
//! undo, another command) and keeps what is typed until then; another map empties them all. Only
//! what was typed is sent, so a bar whose length is not round keeps it when its boxes change. Enter
//! in a field does what its button does. A refusal is the command's own, in the status line, and
//! leaves what was typed.
//!
//! Each part ([`Part`]) is a section of rows in the settings panel's grid ([`super::form`]), and Properties shows the very same of
//! what is selected: the frame's, the scale bar's with what the map measures, the key's.

use egui::{RichText, Ui};
use fantasymapcraft_base::{Message, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_doc::{FrameStyle, Map};
use serde_json::{Value, json};

use crate::app::Editor;
use crate::i18n::{message, tr, trf};
use crate::panels::form::{self, Folds, Row};
use crate::theme::Tokens;

/// The most places the sheet lists; the key on the map lists them all.
const LISTED: usize = 30;

/// What the map stores that the sheet shows.
struct Stored {
    /// How wide the map is, in what, and how much one map unit measures.
    across: Option<(f64, String, f64)>,
    /// The scale bar, its length in the map's unit and its boxes.
    bar: Option<(ObjectId, f64, u8)>,
    /// The frame, its style (`None` for one this version does not know), its inset and its thickness.
    frame: Option<(ObjectId, Option<FrameStyle>, f64, f64)>,
    /// How large its ornaments are, 1 as the frame asks; `None` where its corners are plain.
    corner_size: Option<f64>,
    /// Whether the frame ends the map, only the paper seen outside it.
    ends: bool,
    /// On a City map: the key of places, its heading and whether it has an order of the user's, and
    /// the places it numbers now, each its name, and how many there are in all.
    key: Option<(Option<KeyShown>, std::sync::Arc<Vec<String>>, usize)>,
}

/// A town's places as the editor shows them (the Finish sheet's list, a name's nearest place),
/// worked out again only when the map's objects, layers or page change, not every frame.
#[derive(Clone, Debug, Default)]
pub(crate) struct PlacesCache {
    /// The map they were worked out from.
    of: Option<Map>,
    /// Every place and its point, in reading order (all of them, not only those a key numbers).
    pub(crate) all: std::sync::Arc<Vec<(ObjectId, fantasymapcraft_geom::GridPoint)>>,
    /// The names of those the key numbers, in number order.
    pub(crate) names: std::sync::Arc<Vec<String>>,
}

impl PlacesCache {
    /// Brings it up to `map`, at no cost when nothing it reads changed.
    pub(crate) fn update(&mut self, map: &Map) {
        let same = self.of.as_ref().is_some_and(|m| {
            m.objects().changed_cost(map.objects()) == 1 && m.shares_layers(map) && m.meta().extent == map.meta().extent && m.kind() == map.kind()
        });
        if same {
            return;
        }
        let order = fantasymapcraft_tools::finish::place_key(map).map(|(_, k)| k.order.clone()).unwrap_or_default();
        let numbered = fantasymapcraft_doc::finish::numbered(map, &order);
        let all = fantasymapcraft_doc::finish::places(map);
        self.all = std::sync::Arc::new(all.into_iter().filter_map(|id| fantasymapcraft_doc::finish::place_point(map, id).map(|p| (id, p))).collect());
        self.names = std::sync::Arc::new(numbered.places.iter().map(|&id| fantasymapcraft_doc::finish::place_name(map, id)).collect());
        self.of = Some(map.clone());
    }
}

/// A key of places as the sheet shows it: its object, its heading and whether it has an order of the
/// user's.
type KeyShown = (ObjectId, String, bool);

impl Stored {
    fn of(map: &Map, places: &PlacesCache) -> Stored {
        let page = map.meta().extent;
        let width = page.max().x.saturating_sub(page.min().x) as f64 / QUANTA_PER_MU as f64;
        let distance = map.settings().distance.as_deref();
        let per_mu = distance.map_or(1.0, |d| d.per_mu);
        Stored {
            across: distance.map(|d| (width * d.per_mu, d.unit.clone(), d.per_mu)),
            bar: fantasymapcraft_tools::finish::scale_bar(map).map(|(id, b)| (id, b.length_mu * per_mu, b.divisions)),
            frame: fantasymapcraft_tools::finish::frame(map).map(|(id, f)| (id, FrameStyle::of(&f.frame), f.inset_mu, f.thickness())),
            corner_size: fantasymapcraft_tools::finish::frame(map).and_then(|(_, f)| f.corners.as_ref()).map(fantasymapcraft_doc::finish::FrameCorners::size),
            ends: fantasymapcraft_tools::finish::frame(map).is_some_and(|(_, f)| f.outside.is_some()),
            key: (map.kind() == fantasymapcraft_doc::MapKind::City).then(|| {
                let key = fantasymapcraft_tools::finish::place_key(map);
                let shown = key.map(|(id, k)| (id, k.title.clone().unwrap_or_default(), !k.order.is_empty()));
                (shown, std::sync::Arc::clone(&places.names), places.all.len())
            }),
        }
    }
}

/// One field: what the map stores as it was last shown, and the text in it.
#[derive(Clone, Debug, Default)]
pub(super) struct Typed {
    shown: String,
    pub(super) text: String,
    /// Whether the keyboard goes to its field.
    go: bool,
}

impl Typed {
    pub(super) fn follow(&mut self, now: String) {
        if self.shown != now {
            *self = Typed { shown: now.clone(), text: now, go: false };
        }
    }

    /// The text, when it is not what the map has.
    pub(super) fn edited(&self) -> Option<&str> {
        (self.text.trim() != self.shown).then_some(self.text.trim())
    }
}

/// The sheet's fields as typed, and where the keyboard goes when the control it was on is gone.
#[derive(Clone, Debug, Default)]
pub(crate) struct FinishForm {
    across: Typed,
    unit: Typed,
    length: Typed,
    boxes: Typed,
    inset: Typed,
    thickness: Typed,
    corner_size: Typed,
    heading: Typed,
    refocus: bool,
    /// The scale bar, the frame and the key they were typed for.
    of: [Option<ObjectId>; 3],
}

/// Whether what was typed for the object `was` has lost it: it is gone, or another stands in its place.
pub(super) fn lost(was: Option<ObjectId>, now: Option<ObjectId>) -> bool {
    was.is_some() && was != now
}

impl FinishForm {
    /// Shows what the map has, but for what is typed. Whether something typed is dropped, as what it was for is gone.
    fn follow(&mut self, now: &Stored) -> bool {
        let of = [now.bar.map(|b| b.0), now.frame.map(|f| f.0), now.key.as_ref().and_then(|(k, ..)| k.as_ref()).map(|k| k.0)];
        let mut dropped = false;
        let [bar, frame, key] = std::mem::replace(&mut self.of, of);
        let mut forget = |lost: bool, fields: &mut [&mut Typed]| {
            for field in fields.iter_mut().filter(|_| lost) {
                dropped |= field.edited().is_some();
                **field = Typed::default();
            }
        };
        forget(lost(bar, of[0]), &mut [&mut self.length, &mut self.boxes]);
        forget(lost(frame, of[1]), &mut [&mut self.inset, &mut self.thickness, &mut self.corner_size]);
        forget(lost(key, of[2]), &mut [&mut self.heading]);
        let (across, unit) = now.across.as_ref().map_or_else(Default::default, |(n, unit, _)| (number(*n), unit.clone()));
        let (length, boxes) = now.bar.map_or_else(Default::default, |(_, n, boxes)| (number(n), boxes.to_string()));
        self.across.follow(across);
        self.unit.follow(unit);
        self.length.follow(length);
        self.boxes.follow(boxes);
        let (inset, thickness) = now.frame.map_or_else(Default::default, |(_, _, inset, thickness)| (number(inset), form::percent(thickness)));
        self.inset.follow(inset);
        self.thickness.follow(thickness);
        self.corner_size.follow(now.corner_size.map(form::percent).unwrap_or_default());
        self.heading.follow(now.key.as_ref().and_then(|(k, ..)| k.as_ref()).map(|(_, title, _)| title.clone()).unwrap_or_default());
        dropped
    }

    fn measure(&self, now: &Stored) -> Call {
        let said = trf("The map is {n} {unit} wide.", &[("n", self.across.text.trim()), ("unit", self.unit.text.trim())]);
        ("map.set_distance", self.distance(now), said)
    }

    fn bar(&self) -> Call {
        let mut params = serde_json::Map::new();
        params.extend(self.length.edited().map(|n| ("distance".to_owned(), typed(n))));
        // With another length the boxes shown are kept, not chosen anew for it.
        params.insert("divisions".to_owned(), whole(&self.boxes.text));
        ("finish.scale_bar", Value::Object(params), tr("Scale bar changed.").to_owned())
    }

    fn frame(&self) -> Call {
        let mut params = serde_json::Map::new();
        params.extend(self.inset.edited().map(|n| ("inset".to_owned(), typed(n))));
        params.extend(self.thickness.edited().map(|n| ("thickness".to_owned(), share(n))));
        params.extend(self.corner_size.edited().map(|n| ("corner_size".to_owned(), share(n))));
        let said = said_with(tr("Frame changed."), &[("Size of the ornaments: {n}.", &self.corner_size), ("Thickness: {n}.", &self.thickness)]);
        ("finish.frame", Value::Object(params), said)
    }

    fn key(&self) -> Call {
        ("finish.place_key", json!({ "title": self.heading.text.trim() }), tr("Key changed.").to_owned())
    }

    /// The fields of `part`.
    fn fields(&mut self, part: Part) -> Vec<Fielded<'_>> {
        use fantasymapcraft_doc::finish as limits;
        match part {
            Part::Measure => vec![("The map's width", &mut self.across, Takes::Number), ("Unit", &mut self.unit, Takes::Text)],
            Part::Bar => vec![("Length of the scale bar", &mut self.length, Takes::Number), ("Boxes", &mut self.boxes, Takes::Whole)],
            Part::Frame => vec![
                ("Size of the ornaments", &mut self.corner_size, Takes::Share([limits::MIN_CORNER_SIZE, limits::MAX_CORNER_SIZE])),
                ("Distance from the edge, in map units", &mut self.inset, Takes::Number),
                ("Thickness", &mut self.thickness, Takes::Share([limits::MIN_FRAME_THICKNESS, limits::MAX_FRAME_THICKNESS])),
            ],
            Part::Key => vec![("Heading", &mut self.heading, Takes::Text)],
            Part::Title => Vec::new(),
        }
    }

    /// What is typed for `part` and not applied yet, on a map that has it.
    fn typed(&self, part: Part, now: &Stored) -> Option<Call> {
        let any = |fields: &[&Typed]| fields.iter().any(|f| f.edited().is_some());
        match part {
            // A width without its unit says nothing yet.
            Part::Measure => {
                let whole = [&self.across, &self.unit].iter().all(|f| !f.text.trim().is_empty());
                (whole && any(&[&self.across, &self.unit])).then(|| self.measure(now))
            }
            Part::Bar => (now.bar.is_some() && any(&[&self.length, &self.boxes])).then(|| self.bar()),
            Part::Frame => (now.frame.is_some() && any(&[&self.inset, &self.thickness, &self.corner_size])).then(|| self.frame()),
            Part::Key => (now.key.as_ref().is_some_and(|k| k.0.is_some()) && any(&[&self.heading])).then(|| self.key()),
            Part::Title => None,
        }
    }

    /// `map.set_distance`'s parameters: a width not typed stays exactly, whatever its last digits.
    fn distance(&self, now: &Stored) -> Value {
        let unit = self.unit.text.trim();
        match &now.across {
            Some((.., per_mu)) if self.across.edited().is_none() => json!({ "per_mu": per_mu, "unit": unit }),
            _ => json!({ "across": typed(&self.across.text), "unit": unit }),
        }
    }
}

/// `n` as a person writes it: at most 9 digits that count, so a division's last bits don't show.
pub(super) fn number(n: f64) -> String {
    format!("{n:.8e}").parse().unwrap_or(n).to_string()
}

/// What is typed as JSON: a number when it reads as one, else the text, which the command refuses
/// in its own words.
pub(super) fn typed(text: &str) -> Value {
    let text = text.trim();
    text.parse::<f64>().ok().filter(|n| n.is_finite()).map_or_else(|| json!(text), |n| json!(n))
}

/// A size typed in percent as JSON: the factor a command takes, else the text ([`typed`]).
pub(super) fn share(text: &str) -> Value {
    form::factor(text).map_or_else(|| json!(text), |n| json!(n))
}

/// `what` changed, with what each of the sizes typed became, in percent.
pub(super) fn said_with(what: &str, sizes: &[(&'static str, &Typed)]) -> String {
    sizes
        .iter()
        .filter_map(|(said, size)| Some((said, form::factor(size.edited()?)?)))
        .fold(what.to_owned(), |all, (said, n)| format!("{all} {}", trf(said, &[("n", &form::percent_whole(n))])))
}

/// The sizes these commands take, by the parameter, as factors.
const SHARES: [(&str, &str, [f64; 2]); 3] = [
    ("size", "The size of the title box", [fantasymapcraft_doc::finish::MIN_TITLE_SIZE, fantasymapcraft_doc::finish::MAX_TITLE_SIZE]),
    ("corner_size", "The size of the ornaments", [fantasymapcraft_doc::finish::MIN_CORNER_SIZE, fantasymapcraft_doc::finish::MAX_CORNER_SIZE]),
    ("thickness", "The thickness", [fantasymapcraft_doc::finish::MIN_FRAME_THICKNESS, fantasymapcraft_doc::finish::MAX_FRAME_THICKNESS]),
];

fn style_name(style: FrameStyle) -> (&'static str, &'static str) {
    match style {
        FrameStyle::Plain => ("One line", "plain"),
        FrameStyle::Double => ("Double line", "double"),
        FrameStyle::Checked => ("Boxes", "checked"),
    }
}

/// A part of the sheet, a section of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    /// What the map measures.
    Measure,
    Bar,
    Frame,
    Key,
    /// The title box ([`super::title`]).
    Title,
}

/// What a field takes.
#[derive(Clone, Copy, Debug)]
pub(super) enum Takes {
    Text,
    Number,
    Whole,
    /// A size in percent, from the least to the most, as factors.
    Share([f64; 2]),
}

impl Takes {
    fn fits(self, text: &str) -> bool {
        match self {
            Takes::Text => true,
            Takes::Number => typed(text).is_number(),
            Takes::Whole => whole(text).is_number(),
            Takes::Share([least, most]) => form::factor(text).is_some_and(|n| (least..=most).contains(&n)),
        }
    }
}

/// A field of a part: its label, what is typed in it and what it takes.
pub(super) type Fielded<'a> = (&'static str, &'a mut Typed, Takes);

/// The parts whose fields are on screen, in a sheet or in Properties.
#[derive(Debug, Default)]
pub(crate) struct PartsShown {
    /// The map they are of, and those of the frame before.
    of: Option<fantasymapcraft_base::MapId>,
    before: Vec<Part>,
    now: Vec<Part>,
    /// What was typed and does not fit, as leaving the map found it, for the question before that ("Size of the title box “vast”").
    pub(crate) unfit: Option<String>,
    /// The field it is in, which takes the keyboard when the map is not left after all.
    go: Option<(Part, &'static str)>,
}

/// A change of what finishes the map: the command, what it is given and what is said once it is done.
pub(super) type Call = (&'static str, Value, String);

impl Editor {
    pub(super) fn finish_sheet(&mut self, ui: &mut Ui) {
        let key = self.kind() == Some(fantasymapcraft_doc::MapKind::City);
        self.sheet_header(ui, if key { tr("Scale bar, frame and key") } else { tr("Scale bar and frame") });
        self.finish_parts(ui, &[Part::Measure, Part::Bar, Part::Frame, Part::Key], true);
    }

    /// The sections `parts`, in the tools' own sheet (`own`) or in Properties of what is selected, which takes it away itself.
    pub(super) fn finish_parts(&mut self, ui: &mut Ui, parts: &[Part], own: bool) {
        let t = Tokens::get(ui.ctx());
        if let Some(map) = self.session.view().0 {
            self.places.update(map);
        }
        let Some(now) = self.session.view().0.map(|m| Stored::of(m, &self.places)) else { return };
        if self.finish.follow(&now) {
            self.say_dropped();
        }
        form::begin(ui);
        let mut fields = std::mem::take(&mut self.finish);
        let mut call = None;
        self.parts_shown(parts);
        for (i, part) in parts.iter().enumerate() {
            let (key, title) = match part {
                Part::Measure => ("map measures", tr("What the map measures")),
                Part::Bar => ("scale bar", tr("Scale bar")),
                Part::Frame => ("frame", tr("Frame")),
                Part::Key if now.key.is_none() => continue,
                Part::Key => ("place key", tr("Key of places")),
                Part::Title => continue,
            };
            let rows = |ui: &mut Ui| match part {
                Part::Measure => self.measure_rows(ui, &t, &now, &mut fields),
                Part::Bar => bar_rows(ui, &t, &now, &mut fields, own),
                Part::Frame => self.frame_rows(ui, &t, &now, &mut fields, own),
                Part::Key => key_rows(ui, &t, &now, &mut fields, own),
                Part::Title => None,
            };
            let asked = if own && i == 0 {
                form::first_section(ui, &t, (key, title), Folds::Open, None, rows)
            } else {
                form::section(ui, &t, (key, title), Folds::Open, None, rows)
            };
            call = asked.flatten().or(call);
        }
        self.finish = fields;
        if !self.finish_call(call) {
            self.finish.refocus = false;
        }
    }

    /// Notes that the fields of `parts` are on screen.
    pub(super) fn parts_shown(&mut self, parts: &[Part]) {
        self.finish_shown.now.extend(parts);
    }

    /// After the sheets are drawn: what was typed for a part that is on screen no more, its panel closed or another thing selected, is
    /// applied as by its button, as a name is that is left; refused, the map's own is shown there again.
    pub(super) fn settle_parts(&mut self) {
        let now = std::mem::take(&mut self.finish_shown.now);
        // Over the start screen the map behind is left as it is, and so is what was typed.
        if self.screen_shown() {
            return;
        }
        let of = self.session.view().0.map(|m| m.meta().id);
        let same = std::mem::replace(&mut self.finish_shown.of, of) == of;
        let before = std::mem::replace(&mut self.finish_shown.before, now);
        let gone: Vec<Part> = before.into_iter().filter(|p| same && !self.finish_shown.before.contains(p)).collect();
        for part in gone {
            let call = self.typed_for(part);
            if !self.finish_call(call) {
                (self.finish, self.title) = Default::default();
            }
        }
    }

    /// Before the map is left or written: what is typed for the parts on screen is applied. What does not fit, named with what is typed,
    /// or none: it stays as it is typed, to be put right; or, to be left without (`leaving`), is taken out, and the rest applied.
    pub(crate) fn settle_finishing(&mut self, leaving: bool) -> Option<String> {
        self.finish_shown.go = None;
        let mut unfit: Vec<String> = Vec::new();
        for part in self.finish_shown.before.clone() {
            loop {
                let call = self.typed_for(part);
                if self.finish_call(call) {
                    break;
                }
                let mut fields = if part == Part::Title { self.title.fields() } else { self.finish.fields(part) };
                fields.retain(|(_, typed, _)| typed.edited().is_some());
                // The one that cannot be read or is out of its range, else, refused for another reason, the first typed.
                let at = fields.iter().position(|(_, typed, takes)| !takes.fits(&typed.text)).unwrap_or(0);
                let Some((name, typed, _)) = fields.get_mut(at) else { break };
                unfit.push(trf("{field} “{value}”", &[("field", tr(name)), ("value", typed.text.trim())]));
                if !leaving {
                    self.finish_shown.go = Some((part, name));
                    break;
                }
                typed.text.clone_from(&typed.shown);
            }
        }
        (!unfit.is_empty()).then(|| unfit.join(", "))
    }

    /// The map is not left after all: the field with what does not fit takes the keyboard.
    pub(crate) fn go_to_unfit(&mut self) {
        self.finish_shown.unfit = None;
        let Some((part, name)) = self.finish_shown.go.take() else { return };
        let fields = if part == Part::Title { self.title.fields() } else { self.finish.fields(part) };
        for (_, typed, _) in fields.into_iter().filter(|(field, ..)| *field == name) {
            typed.go = true;
        }
    }

    /// Whether something is typed for a part on screen and not applied yet.
    pub(crate) fn has_finishing(&self) -> bool {
        let Some(now) = self.session.view().0.map(|m| Stored::of(m, &self.places)) else { return false };
        self.finish_shown.before.iter().any(|part| if *part == Part::Title { self.title.any_typed() } else { self.finish.typed(*part, &now).is_some() })
    }

    /// What is typed for `part` and not applied yet, for the very thing it was typed for.
    fn typed_for(&mut self, part: Part) -> Option<Call> {
        if part == Part::Title {
            return self.title_typed();
        }
        let now = self.session.view().0.map(|m| Stored::of(m, &self.places))?;
        if self.finish.follow(&now) {
            self.say_dropped();
        }
        self.finish.typed(part, &now)
    }

    /// Says that what was typed is dropped, as what it was for is gone.
    pub(super) fn say_dropped(&mut self) {
        self.warn(tr("What was typed is dropped: what it was for has been taken away or replaced."));
    }

    /// Runs what was asked and says it when it is done; a refusal is said by the command. Whether nothing was refused.
    pub(super) fn finish_call(&mut self, call: Option<Call>) -> bool {
        let Some((tool, params, said)) = call else { return true };
        if tool == "finish.title" && params.get("text").and_then(serde_json::Value::as_str).is_some_and(|s| s.trim().is_empty()) {
            self.warn(tr("Enter a title in the Title field, then apply it to the title box."));
            return false;
        }
        // Refused here in the panel's own words: the commands speak of factors.
        for (field, name, [least, most]) in SHARES {
            let Some(given) = params.get(field) else { continue };
            if given.as_f64().is_none_or(|n| !(least..=most).contains(&n)) {
                let [least, most] = [least, most].map(|n| (n * 100.0).to_string());
                self.warn(trf("{what} goes from {least} to {most} %.", &[("what", tr(name)), ("least", &least), ("most", &most)]));
                return false;
            }
        }
        match self.edit(tool, params) {
            Some(done) if done["changed"] == false => self.say_edit(tr("Nothing changed: the map has it so already.")),
            Some(_) => self.say_edit(said),
            None => return false,
        }
        true
    }

    fn measure_rows(&mut self, ui: &mut Ui, t: &Tokens, now: &Stored, fields: &mut FinishForm) -> Option<Call> {
        let (first, mut set) = field(ui, tr("The map's width"), &mut fields.across, tr("e.g. 500"));
        self.sheet_first(ui, &first);
        let of = Row { label: tr("Unit"), told: Some(tr("Such as 500 miles. The scale bar's figures follow it.")), ..Row::default() };
        set |= field(ui, of, &mut fields.unit, tr("e.g. miles")).1;
        set |= form::row(ui, t, "", |ui, _| {
            let r = ui.button(tr("Apply both"));
            ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(tr("Apply both: the map's width and its unit")));
            r.clicked()
        });
        set.then(|| fields.measure(now))
    }

    fn frame_rows(&mut self, ui: &mut Ui, t: &Tokens, now: &Stored, fields: &mut FinishForm, own: bool) -> Option<Call> {
        let mut call = None;
        // Its own sheet takes the frame away here; what is selected is deleted as everything is.
        let none = own.then_some((Some(None), tr("None")));
        let styles: Vec<(Option<Option<FrameStyle>>, &str)> =
            none.into_iter().chain(FrameStyle::ALL.map(|style| (Some(Some(style)), tr(style_name(style).0)))).collect();
        // One this version does not know is marked as none of them.
        let had = now.frame.map_or(Some(None), |f| f.1.map(Some));
        let mut style = had;
        form::row(ui, t, tr("Style"), |ui, _| form::strip(ui, t, ("Frame", "frame"), None, &styles, &mut style, false));
        if style != had {
            call = match (style.flatten(), now.frame) {
                (Some(style), had) => {
                    let (name, id) = style_name(style);
                    let new = "Frame: {style}. The map is cut at it; “The map goes on” shows what lies outside.";
                    let said = if had.is_none() { new } else { "Frame: {style}." };
                    Some(("finish.frame", json!({ "style": id }), trf(said, &[("style", tr(name))])))
                }
                (None, Some((id, ..))) => Some(("object.delete", json!({ "ids": [id.raw()] }), tr("Frame removed.").to_owned())),
                (None, None) => None,
            };
        }
        if now.frame.is_none() {
            return call;
        }
        let seen = if now.ends {
            tr("Land, water and names past the frame are hidden.")
        } else {
            tr("Land, water and names past the frame are seen as far as the page's edge.")
        };
        let mut ends = now.ends;
        let both = [(true, tr("Paper only")), (false, tr("The map goes on"))];
        form::row(ui, t, Row { label: tr("Outside the frame"), note: Some(seen), ..Row::default() }, |ui, _| {
            form::strip(ui, t, ("Outside the frame", "outside the frame"), None, &both, &mut ends, false)
        });
        if ends != now.ends {
            let (id, said) = if ends {
                ("paper", tr("The map ends at the frame: only the paper is seen outside it."))
            } else {
                ("map", tr("The map goes on outside the frame."))
            };
            call = Some(("finish.frame", json!({ "outside": id }), said.to_owned()));
        }
        if let Some(map) = self.session.view().0 {
            let corners = fantasymapcraft_tools::finish::frame(map).and_then(|(_, f)| f.corners.as_ref());
            let on = (map, self.session.packs(), self.session.look());
            call = self.corner_pictures.show(ui, t, on, (now.frame.and_then(|f| f.1), corners)).map(|(params, said)| ("finish.frame", params, said)).or(call);
        }
        let mut change = false;
        if now.corner_size.is_some() {
            let of = Row { label: tr("Size of the ornaments"), note: Some(tr("100 % is their usual size on this frame, from 50 to 200 %.")), ..Row::default() };
            change = field(ui, of, &mut fields.corner_size, "").1;
        }
        change |= field(ui, tr("Distance from the edge, in map units"), &mut fields.inset, "").1;
        let thick = tr("100 % is the style's own thickness, from 25 to 800 %. It grows inwards.");
        change |= field(ui, Row { label: tr("Thickness"), note: Some(thick), ..Row::default() }, &mut fields.thickness, "").1;
        change |= form::row(ui, t, "", |ui, _| ui.button(tr("Apply to the frame")).clicked());
        if change { Some(fields.frame()) } else { call }
    }
}

/// A row of a button alone, with what is said under it.
fn note(words: &str) -> Row<'_> {
    Row { note: Some(words), ..Row::default() }
}

fn bar_rows(ui: &mut Ui, t: &Tokens, now: &Stored, fields: &mut FinishForm, own: bool) -> Option<Call> {
    let mut call = None;
    if let Some((id, ..)) = now.bar {
        let unit = now.across.as_ref().map_or_else(|| tr("map units").to_owned(), |(_, unit, _)| unit.clone());
        let (length, mut change) = field(ui, trf("Length in {unit}", &[("unit", &unit)]).as_str(), &mut fields.length, "");
        if std::mem::take(&mut fields.refocus) {
            length.request_focus();
        }
        change |= field(ui, tr("Boxes"), &mut fields.boxes, "").1;
        form::row(ui, t, note(tr("Drag it with Select to move it.")), |ui, _| {
            ui.horizontal_wrapped(|ui| {
                change |= ui.button(tr("Apply to the scale bar")).clicked();
            });
        });
        if own && remove(ui, t, tr("Remove the scale bar")) {
            call = Some(("object.delete", json!({ "ids": [id.raw()] }), tr("Scale bar removed.").to_owned()));
            fields.refocus = true;
        }
        return if change { Some(fields.bar()) } else { call };
    }
    let ready = now.across.is_some();
    let why = tr("Set what the map measures first.");
    let add = form::row(ui, t, if ready { Row::default() } else { note(why) }, |ui, _| {
        ui.add_enabled(ready, egui::Button::new(tr("Add a scale bar"))).on_disabled_hover_text(why)
    });
    if !ready {
        ui.ctx().accesskit_node_builder(add.id, |n| n.set_description(why));
    }
    if std::mem::take(&mut fields.refocus) {
        add.request_focus();
    }
    add.clicked().then(|| {
        fields.refocus = true;
        ("finish.scale_bar", json!({}), tr("Scale bar added.").to_owned())
    })
}

fn key_rows(ui: &mut Ui, t: &Tokens, now: &Stored, fields: &mut FinishForm, own: bool) -> Option<Call> {
    let (key, names, total) = now.key.as_ref()?;
    let mut call = None;
    match key {
        Some((_, _, ordered)) => {
            let mut change = field(ui, tr("Heading"), &mut fields.heading, tr("none")).1;
            form::row(ui, t, "", |ui, _| {
                ui.horizontal_wrapped(|ui| {
                    change |= ui.button(tr("Apply to the key")).clicked();
                    if *ordered && ui.button(tr("Number in reading order")).clicked() {
                        call = Some(("finish.place_key", json!({ "order": [] }), tr("The places are numbered in reading order.").to_owned()));
                    }
                });
            });
            if change {
                call = Some(fields.key());
            }
        }
        None => {
            if form::row(ui, t, "", |ui, _| ui.button(tr("Add a key of places")).clicked()) {
                let said = if *total > names.len() {
                    trf("Key added: {n} of the town's {total} places numbered.", &[("n", &names.len().to_string()), ("total", &total.to_string())])
                } else {
                    trf("Key added: {n} places numbered.", &[("n", &names.len().to_string())])
                };
                call = Some(("finish.place_key", json!({}), said));
            }
        }
    }
    if names.is_empty() {
        let none = tr("No places yet: a building placed on its own, such as a landmark, or a square is numbered as soon as it is on the map.");
        form::note_under(ui, t, none);
    } else if key.is_some() {
        for (i, name) in names.iter().enumerate().take(LISTED) {
            ui.label(format!("{}. {name}", i + 1));
        }
        if *total > LISTED {
            ui.label(RichText::new(trf("and {n} more", &[("n", &(total - LISTED).to_string())])).color(t.text_dim));
        }
        if *total > names.len() {
            let said = trf(
                "The town has {total} places: the key numbers the first {n}, and its panel lists 96, then how many more there are.",
                &[("total", &total.to_string()), ("n", &names.len().to_string())],
            );
            form::note_under(ui, t, &said);
        }
        if let Some((id, ..)) = key.as_ref().filter(|_| own)
            && remove(ui, t, tr("Remove the key"))
        {
            call = Some(("object.delete", json!({ "ids": [id.raw()] }), tr("Key removed.").to_owned()));
            fields.refocus = true;
        }
    } else {
        form::note_under(ui, t, &trf("{n} places to number: buildings standing on their own and squares.", &[("n", &total.to_string())]));
    }
    call
}

/// What the window says of `notice`, one of a command that answered `value`: of names a frame cuts, which and what to do, where a
/// program is told their ids; and of `map`'s things their names.
pub(crate) fn told(notice: &Message, value: &Value, map: Option<&fantasymapcraft_doc::Map>) -> String {
    let (one, several) = fantasymapcraft_tools::finish::CUT_NAMES;
    let cut: Vec<&str> = value["cut"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if cut.is_empty() || ![one, several].contains(&notice.key()) {
        return map.map_or_else(|| message(notice), |map| crate::i18n::message_about(notice, map));
    }
    let count = value["names_cut"].as_u64().map_or(cut.len(), |n| n as usize);
    let mut names = cut.iter().take(NAMED).map(|name| trf("“{name}”", &[("name", name)])).collect::<Vec<_>>().join(", ");
    let more = count.saturating_sub(cut.len().min(NAMED));
    if more > 0 {
        names = trf("{names} and {n} more", &[("names", &names), ("n", &more.to_string())]);
    }
    let said = if count == 1 {
        "The frame cuts {names}. Move the name inwards, or choose “The map goes on”."
    } else {
        "The frame cuts {names}. Move the names inwards, or choose “The map goes on”."
    };
    trf(said, &[("names", &names)])
}

/// How many of the names a frame cuts are told by name.
const NAMED: usize = 3;

/// A whole number typed, for a command that takes only those.
pub(super) fn whole(text: &str) -> Value {
    text.trim().parse::<u64>().map_or_else(|_| typed(text), |n| json!(n))
}

/// What takes a part away, last in its section, apart from what applies what is typed, and marked as Delete is. Whether it is pressed.
pub(super) fn remove(ui: &mut Ui, t: &Tokens, words: &str) -> bool {
    ui.add_space(form::GAP);
    form::row(ui, t, "", |ui, _| ui.button(RichText::new(words).color(t.danger)).clicked())
}

/// A field in the row `of`: its response, and whether Enter was pressed in it.
pub(super) fn field<'a>(ui: &mut Ui, of: impl Into<Row<'a>>, text: &mut Typed, hint: &str) -> (egui::Response, bool) {
    let t = Tokens::get(ui.ctx());
    form::row(ui, &t, of, |ui, label| typed_in(ui, label, text, hint, f32::INFINITY))
}

/// The field itself, `wide` points wide, named by `label`; Escape puts back what the map has.
fn typed_in(ui: &mut Ui, label: egui::Id, typed: &mut Typed, hint: &str, wide: f32) -> (egui::Response, bool) {
    let r = crate::theme::add_field(ui, crate::theme::text_field(&mut typed.text).hint_text(hint).desired_width(wide)).labelled_by(label);
    if r.has_focus() && typed.shown.ends_with('%') {
        form::keep_percent(&mut typed.text);
    }
    if std::mem::take(&mut typed.go) {
        r.request_focus();
    }
    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        typed.text.clone_from(&typed.shown);
    }
    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    (r, enter)
}
