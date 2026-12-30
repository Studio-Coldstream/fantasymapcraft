//! The "Title box" sheet of the Finish tab (N-W-22): the map's title on a panel (`finish.title`),
//! the line under it, its border, its size, its text style, the weight, colour and outline of its letters and the colour of its
//! box, each change one command and one undo step. The text, the line and the size are applied together, by Enter, their button or as the
//! panel is left ([`Editor::settle_parts`]); every choice and colour below them at once.
//!
//! The fields follow the map and keep what is typed as the "Scale bar and frame" sheet's do
//! ([`super::finish`]): with no box yet, the title is the map's own, to be changed before it is
//! added; empty for a map not named yet.
//!
//! Its sections are rows of the settings panel's grid ([`super::form`]), and Properties shows the same ones while the box is selected.

use egui::Ui;
use fantasymapcraft_base::{Explain, ObjectId};
use fantasymapcraft_doc::{Map, PackItemRef, TitleBorder, TitleOutline};
use fantasymapcraft_pack::{Colour, Look, Pack};
use serde_json::{Value, json};

use super::colours::hex;
use super::finish::{Call, Fielded, Part, Takes, Typed, field, lost, remove, share};
use super::form::{self, Folds};
use super::own_colour::{self, Whose};
use super::properties::{LETTERS, mu_text};
use crate::app::{Editor, Focus};
use crate::i18n::{tr, trf};
use crate::theme::Tokens;

/// The title box the map has, as the sheet shows it.
struct Stored {
    id: ObjectId,
    text: String,
    subtitle: String,
    border: TitleBorder,
    drawn_as: Option<PackItemRef>,
    size: f64,
    style: String,
    weight: Option<f64>,
    colour: Option<Colour>,
    outline: Option<TitleOutline>,
    panel: Option<Colour>,
    /// The ink its style gives its letters, and the light it puts them on.
    look: [Option<Colour>; 2],
}

impl Stored {
    fn of(map: &Map, look: Option<&Look>, packs: &[std::sync::Arc<Pack>]) -> Option<Stored> {
        fantasymapcraft_tools::finish::title(map).map(|(id, t)| Stored {
            id,
            text: t.text.clone(),
            subtitle: t.subtitle.clone().unwrap_or_default(),
            border: t.border,
            drawn_as: t.drawn_as.clone(),
            size: t.size(),
            style: t.style.as_str().to_owned(),
            weight: t.weight,
            colour: t.colour.map(Colour),
            outline: t.outline,
            panel: t.panel.map(Colour),
            look: look.map(|l| fantasymapcraft_tools::label::style_colours(map, l, packs, &t.style)).unwrap_or_default(),
        })
    }
}

impl Stored {
    /// The colour a new outline of its letters has when none is given, as `finish.title` picks it.
    fn outline_as_made(&self) -> Colour {
        let ink = self.look[0].unwrap_or(Colour([0, 0, 0, u8::MAX]));
        let panel = self.panel.or(self.look[1]).unwrap_or(Colour([u8::MAX; 4]));
        let apart = |c| fantasymapcraft_derive::build::contrast(self.colour.unwrap_or(ink), c);
        if apart(ink) >= apart(panel) { ink } else { panel }
    }
}

/// The sheet's fields as typed, and whether the keyboard goes to what replaced the control it was
/// on.
#[derive(Clone, Debug, Default)]
pub(crate) struct TitleForm {
    text: Typed,
    subtitle: Typed,
    size: Typed,
    refocus: bool,
    /// The title box they were typed for.
    of: Option<ObjectId>,
}

impl TitleForm {
    /// The text, the line and the size as typed, for the box there is.
    fn typed(&self) -> Call {
        let mut params = serde_json::Map::new();
        params.extend(self.text.edited().map(|s| ("text".to_owned(), json!(s))));
        params.extend(self.subtitle.edited().map(|s| ("subtitle".to_owned(), json!(s))));
        params.extend(self.size.edited().map(|n| ("size".to_owned(), share(n))));
        ("finish.title", Value::Object(params), super::finish::said_with(tr("Title box changed."), &[("Size: {n}.", &self.size)]))
    }

    /// Its fields.
    pub(super) fn fields(&mut self) -> Vec<Fielded<'_>> {
        use fantasymapcraft_doc::finish::{MAX_TITLE_SIZE, MIN_TITLE_SIZE};
        vec![
            ("Size of the title box", &mut self.size, Takes::Share([MIN_TITLE_SIZE, MAX_TITLE_SIZE])),
            ("Title", &mut self.text, Takes::Text),
            ("Line under it", &mut self.subtitle, Takes::Text),
        ]
    }

    /// Whether something is typed that the box does not have.
    pub(super) fn any_typed(&self) -> bool {
        self.of.is_some() && [&self.text, &self.subtitle, &self.size].iter().any(|f| f.edited().is_some())
    }

    /// Shows what the map has, but for what is typed. Whether something typed is dropped, as the box it was for is gone.
    fn follow(&mut self, now: Option<&Stored>, map: &str) -> bool {
        let of = now.map(|b| b.id);
        let dropped = lost(self.of, of) && self.any_typed();
        if lost(self.of, of) {
            *self = TitleForm { refocus: self.refocus, ..TitleForm::default() };
        }
        self.of = of;
        self.text.follow(now.map_or(map, |b| &b.text).to_owned());
        self.subtitle.follow(now.map(|b| b.subtitle.clone()).unwrap_or_default());
        self.size.follow(now.map(|b| form::percent(b.size)).unwrap_or_default());
        dropped
    }
}

fn border_name(border: TitleBorder) -> (&'static str, &'static str) {
    match border {
        TitleBorder::Plain => ("One line", "plain"),
        TitleBorder::Double => ("Double line", "double"),
        TitleBorder::Notched => ("Cut corners", "notched"),
        TitleBorder::Banner => ("Banner", "banner"),
    }
}

/// The widths a title's outline is offered in, as `finish.title` names each and as shown, with what it stores. On its panel a title's
/// text style gives it none, so that is the way back to the style too.
const OUTLINES: [(&str, Option<f64>, &str); 3] = [
    ("none", None, "As the style (none)"),
    ("thin", Some(fantasymapcraft_tools::finish::TITLE_THIN), "Thin"),
    ("wide", Some(fantasymapcraft_tools::finish::TITLE_WIDE), "Wide"),
];

impl Editor {
    /// One of `choices` for the title's `named`, in the row `label`; what was chosen.
    fn title_choice<T: Copy + PartialEq>(
        &mut self,
        ui: &mut Ui,
        t: &Tokens,
        (label, named): (&str, (&'static str, &'static str)),
        choices: &[(T, &str)],
        now: T,
    ) -> Option<T> {
        let mut chosen = now;
        if form::row(ui, t, label, |ui, _| form::strip(ui, t, named, None, choices, &mut chosen, false)) {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        (chosen != now).then_some(chosen)
    }

    /// One radio group for built-in and package borders. A stored reference remains selected
    /// when Show hides its package or the drawing is missing; editing text never replaces it.
    fn title_border(&mut self, ui: &mut Ui, t: &Tokens, now: &Stored) -> Option<Call> {
        let map = self.session.view().0?;
        let mut choices: Vec<(Option<PackItemRef>, TitleBorder, String)> =
            TitleBorder::ALL.into_iter().map(|b| (None, b, tr(border_name(b).0).to_owned())).collect();
        let offered = fantasymapcraft_tools::title_borders::offered(map, self.session.loaded())
            .into_iter()
            .map(|row| {
                let reference = row.reference()?;
                let label = trf("{border} ({package})", &[("border", &row.border.name), ("package", &row.pack.manifest().name)]);
                Ok((Some(reference), TitleBorder::Plain, label))
            })
            .collect::<Result<Vec<_>, fantasymapcraft_engine::ToolError>>();
        match offered {
            Ok(offered) => choices.extend(offered),
            Err(why) => {
                self.warn(crate::i18n::message(&why.message()));
                return None;
            }
        }
        let pinned = now.drawn_as.as_ref().and_then(|item| map.packs().iter().find(|p| p.id == item.pack));
        let found = now.drawn_as.as_ref().and_then(|item| {
            pinned
                .and_then(|p| fantasymapcraft_tools::symbol::pack_key(p).ok())
                .zip(fantasymapcraft_pack::ItemId::new(item.id.as_str()).ok())
                .and_then(|(key, id)| fantasymapcraft_pack::border::resolve_border(&key, &id, self.session.packs().iter().map(AsRef::as_ref)))
        });
        let current =
            choices.iter().position(
                |(item, builtin, _)| {
                    if now.drawn_as.is_some() { found.is_some() && *item == now.drawn_as } else { item.is_none() && *builtin == now.border }
                },
            );
        let current = match (current, &now.drawn_as) {
            (Some(i), _) => i,
            (None, Some(item)) => {
                let package = found.map(|(p, _)| p.manifest().name.as_str()).or_else(|| pinned.and_then(|p| p.name.as_deref())).unwrap_or(item.pack.as_str());
                let border = found.map(|(_, b)| b.name.as_str()).unwrap_or(item.id.as_str());
                let label = if found.is_some() {
                    trf("{border} ({package}, current)", &[("border", border), ("package", package)])
                } else {
                    trf("{border} ({package}, missing)", &[("border", border), ("package", package)])
                };
                choices.push((Some(item.clone()), now.border, label));
                choices.len() - 1
            }
            (None, None) => return None,
        };
        let shown: Vec<_> = choices.iter().enumerate().map(|(i, (_, _, name))| (i, name.as_str())).collect();
        let picked = self.title_choice(ui, t, (tr("Border"), ("Border", "border")), &shown, current)?;
        let (reference, builtin, name) = choices.get(picked)?;
        let params = match reference {
            Some(item) => json!({ "drawn_as": item }),
            None => json!({ "border": border_name(*builtin).1 }),
        };
        Some(("finish.title", params, trf("Title box: {border}.", &[("border", name)])))
    }

    /// The row `row` of one of the title's colours, `finish.title`'s `field`; what was changed.
    fn title_colour(
        &mut self,
        ui: &mut Ui,
        t: &Tokens,
        (key, label, name): (&'static str, &str, &str),
        field: &str,
        colours: [Option<Colour>; 2],
    ) -> Option<Call> {
        let [own, from] = colours;
        let row = own_colour::Row { key, label, name, own, from, whose: Whose::Style, back: Some(tr("Back to the style's")), note: None };
        let to = self.own_colour_row(ui, t, &row)?;
        let given = to.map_or_else(|| "style".to_owned(), hex);
        Some(("finish.title", json!({ field: given }), said_of(name, to)))
    }

    /// The style, weight, colour and outline of the title's letters; what was changed.
    fn title_lettering(&mut self, ui: &mut Ui, t: &Tokens, now: &Stored) -> Option<Call> {
        let mut call: Option<Call> = None;
        let styles = self.label_styles();
        let at = styles.iter().position(|(id, _)| *id == now.style);
        let mut shown: Vec<(Option<usize>, &str)> = styles.iter().enumerate().map(|(i, (_, name))| (Some(i), name.as_str())).collect();
        if at.is_none() {
            shown.push((None, tr("Own")));
        }
        if let Some((id, name)) = self.title_choice(ui, t, (tr("Style"), ("Text style", "text style")), &shown, at).flatten().and_then(|i| styles.get(i)) {
            call = Some(("finish.title", json!({ "style": id }), trf("Title box: {style}.", &[("style", name)])));
        }
        // A width that no choice gives, as a command may, is a choice of its own.
        let own = |ems: Option<f64>| trf("Own ({n})", &[("n", &format!("{} %", mu_text(ems.unwrap_or(0.0) * 100.0)))]);
        let named = |choices: &[(&'static str, Option<f64>, &'static str); 3], now: Option<f64>, own: &str| {
            let mut out: Vec<(Option<f64>, String)> = choices.iter().map(|(_, ems, label)| (*ems, tr(label).to_owned())).collect();
            if !out.iter().any(|c| c.0 == now) {
                out.push((now, own.to_owned()));
            }
            out
        };
        let command =
            |choices: &[(&'static str, Option<f64>, &'static str); 3], to| choices.iter().find(|c| c.1 == to).map(|(name, _, label)| (*name, tr(label)));
        let weights = named(&LETTERS, now.weight, &own(now.weight));
        let shown: Vec<_> = weights.iter().map(|(w, label)| (*w, label.as_str())).collect();
        if let Some((name, label)) = self.title_choice(ui, t, (tr("Weight"), ("Weight", "letters")), &shown, now.weight).and_then(|to| command(&LETTERS, to)) {
            call = Some(("finish.title", json!({ "weight": name }), trf("Weight: {weight}.", &[("weight", label)])));
        }
        call = self.title_colour(ui, t, ("title letters", tr("Colour"), tr("Colour of the letters")), "colour", [now.colour, now.look[0]]).or(call);
        let width = now.outline.map(|o| o.width);
        let widths = named(&OUTLINES, width, &own(width));
        let shown: Vec<_> = widths.iter().map(|(w, label)| (*w, label.as_str())).collect();
        let outline = (tr("Outline"), ("Outline of the letters", "outline"));
        if let Some((name, label)) = self.title_choice(ui, t, outline, &shown, width).and_then(|to| command(&OUTLINES, to)) {
            call = Some(("finish.title", json!({ "outline": name }), trf("Outline: {how}.", &[("how", label)])));
        }
        if let Some(outline) = now.outline {
            // The colour a new one has when none is given: the style's ink or the panel's, whichever stands out more against the letters.
            let made = now.outline_as_made();
            let colour = Colour(outline.colour);
            let (label, name) = (tr("Outline colour"), tr("Colour of the outline"));
            let (own, back) = ((colour != made).then_some(colour), Some(tr("Back to the style's")));
            let row = own_colour::Row { key: "title outline", label, name, own, from: Some(made), whose: Whose::Style, back, note: None };
            if let Some(to) = self.own_colour_row(ui, t, &row) {
                call = Some(("finish.title", json!({ "outline_colour": hex(to.unwrap_or(made)) }), said_of(name, to)));
            }
        }
        call
    }

    pub(super) fn title_sheet(&mut self, ui: &mut Ui) {
        self.sheet_header(ui, tr("Title box"));
        self.title_sections(ui, true);
    }

    /// The title box's settings, in its own sheet (`own`), which adds it and takes it away, and in Properties while it is selected.
    pub(super) fn title_sections(&mut self, ui: &mut Ui, own: bool) {
        let t = Tokens::get(ui.ctx());
        let Some((now, text)) =
            self.session.view().0.map(|m| {
                (Stored::of(m, self.session.look(), self.session.packs()), fantasymapcraft_tools::finish::own_title(m).unwrap_or_default().to_owned())
            })
        else {
            return;
        };
        if self.title.follow(now.as_ref(), &text) {
            self.say_dropped();
        }
        self.parts_shown(&[Part::Title]);
        form::begin(ui);
        let mut fields = std::mem::take(&mut self.title);
        let title = tr("Text and size");
        let rows = |ui: &mut Ui| self.title_text(ui, &t, now.as_ref(), &mut fields, own);
        let text = if own {
            form::first_section(ui, &t, ("title text", title), Folds::Open, None, rows)
        } else {
            form::section(ui, &t, ("title text", title), Folds::Open, None, rows)
        };
        let mut call = text.flatten();
        if let Some(now) = &now {
            // From here on each choice is made at once, a step of its own.
            let panel = form::section(ui, &t, ("title panel", tr("Box")), Folds::Open, None, |ui| {
                let border = self.title_border(ui, &t, now);
                if own {
                    self.way_to_packages(ui, &t, &self.borders_not_shown());
                }
                self.title_colour(ui, &t, ("title panel", tr("Colour"), tr("Colour of the box")), "panel", [now.panel, now.look[1]]).or(border)
            });
            call = panel.flatten().or(call);
            call = form::section(ui, &t, ("title letters", tr("Letters")), Folds::Open, None, |ui| self.title_lettering(ui, &t, now)).flatten().or(call);
        }
        self.title = fields;
        if !self.finish_call(call) {
            self.title.refocus = false;
        }
    }

    /// Its words and its size, applied together; with none yet, what adds it.
    fn title_text(&mut self, ui: &mut Ui, t: &Tokens, now: Option<&Stored>, fields: &mut TitleForm, own: bool) -> Option<Call> {
        let (first, mut set) = field(ui, tr("Title"), &mut fields.text, tr("Enter a title"));
        self.sheet_first(ui, &first);
        set |= field(ui, tr("Line under it"), &mut fields.subtitle, tr("none")).1;
        let Some(now) = now else {
            let note = Some(tr("It stands at the top of the map. It keeps its text when the map is renamed."));
            let add = form::row(ui, t, form::Row { note, ..Default::default() }, |ui, _| ui.button(tr("Add a title box")));
            if std::mem::take(&mut fields.refocus) {
                add.request_focus();
            }
            return (add.clicked() || set).then(|| {
                let mut params = serde_json::Map::new();
                params.insert("text".to_owned(), json!(fields.text.text.trim()));
                params.extend(fields.subtitle.edited().map(|s| ("subtitle".to_owned(), json!(s))));
                fields.refocus = true;
                ("finish.title", Value::Object(params), tr("Title box added.").to_owned())
            });
        };
        let note = Some(tr("200 % is twice as large, text and box alike, from 25 to 800 %."));
        set |= field(ui, form::Row { label: tr("Size of the title box"), note, ..Default::default() }, &mut fields.size, "").1;
        let mut call = None;
        form::row(ui, t, form::Row { note: Some(tr("Drag it with Select to move it.")), ..Default::default() }, |ui, _| {
            ui.horizontal_wrapped(|ui| {
                let change = ui.button(tr("Apply to the title box"));
                if std::mem::take(&mut fields.refocus) {
                    change.request_focus();
                }
                set |= change.clicked();
            });
        });
        if own && remove(ui, t, tr("Remove the title box")) {
            call = Some(("object.delete", json!({ "ids": [now.id.raw()] }), tr("Title box removed.").to_owned()));
            fields.refocus = true;
        }
        if set { Some(fields.typed()) } else { call }
    }

    /// What is typed for the title box and not applied yet, where the map has one.
    pub(super) fn title_typed(&mut self) -> Option<Call> {
        let now = self.session.view().0.and_then(|m| Stored::of(m, self.session.look(), self.session.packs()));
        if (now.is_some() || self.title.of.is_some()) && self.title.follow(now.as_ref(), "") {
            self.say_dropped();
        }
        self.title.any_typed().then(|| self.title.typed())
    }
}

/// What is said of the colour `name`, now its own or the style's again.
fn said_of(name: &str, to: Option<Colour>) -> String {
    to.map_or_else(|| trf("{what}: as the style has it.", &[("what", name)]), |c| trf("{what}: {colour}.", &[("what", name), ("colour", &hex(c))]))
}
