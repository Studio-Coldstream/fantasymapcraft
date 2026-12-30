//! The Palette sheet (#787, D251): the colours the map is drawn in, the colours you keep with
//! the map, and the balanced colours, as swatches with their names. Choosing a map colour shows its
//! value; a typed `#rrggbb` or the colour picker gives the map its own colour for it
//! (`look.recolour`, one undo step), and "Reset to the look" takes it back. Everything drawn in the
//! colour follows. "Save to my colours" keeps a map colour or one of the balanced ones as one of yours
//! (`look.keep_colour`); one of yours can be renamed, changed or removed (`look.drop_colour`), and
//! a change to one that something is painted in asks each time whether that follows (D251 2a).
//!
//! A swatch is a radio button: the arrow keys move along a group, and what is chosen is said and
//! named in words below, so colour is never the only signal. The picker is Properties'
//! ([`super::colours`]); the map shows a colour once it is kept, by Done, Enter, a click elsewhere
//! or leaving the sheet, and Escape or Cancel drops it.

use egui::{Color32, RichText, Ui};
use fantasymapcraft_derive::pack::{Colour, Role};
use fantasymapcraft_derive::{BALANCED_MIX, MapColour};
use fantasymapcraft_doc::{LookOverrides, Map, MapKind, OwnColour};
use serde_json::json;

use super::colours::{Picked, hex, parse, role_name};
use crate::app::{Editor, Focus};
use crate::i18n::{message, tr, trf, trn};
use crate::theme::Tokens;
use fantasymapcraft_base::message::Message;

/// Swatches in a row, and the side of one, in points.
const ACROSS: usize = 4;
const SIDE: f32 = 30.0;

/// A colour on the sheet: one of the map's, by role, one of yours or one of the mix, by place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    Map(Role),
    Yours(usize),
    Mix(usize),
}

/// One swatch: what it is, its name and its colour.
struct Swatch {
    pick: Pick,
    label: String,
    colour: Option<Colour>,
}

/// The sheet's state while the app runs.
#[derive(Default)]
pub(crate) struct PaletteSheet {
    chosen: Option<Pick>,
    /// The colour being picked, and the one it had.
    picking: Option<(Pick, Colour, Colour)>,
    /// The value typed, while its field has the keyboard.
    typed: Option<(Pick, String)>,
    /// A name being typed for one of yours.
    naming: Option<(usize, String)>,
    /// A change to one of yours that waits for the answer to whether what is painted in it
    /// follows: which, its new colour, and how many objects are painted in it.
    asking: Option<(usize, Colour, usize, usize)>,
    /// The swatch that takes the keyboard when it is next drawn.
    focus: Option<Pick>,
    /// Gives the keyboard back to the Change button, or to the question's first answer.
    to_change: bool,
    to_answer: bool,
}

/// What `role` is called on a map of `kind`.
pub(super) fn name(role: Role, kind: MapKind) -> String {
    match role {
        Role::Ground if kind == MapKind::World => tr("Land").to_owned(),
        r if fantasymapcraft_tools::biome::BIOMES.iter().any(|(b, _)| *b == r) => tr(crate::canvas::biome::Paint::Biome(r).name()).to_owned(),
        r => role_name(r),
    }
}

/// The group a map colour is shown in.
fn group(role: Role) -> usize {
    let id = role.as_str();
    if id.starts_with("realm_") {
        1
    } else if id.starts_with("biome_") {
        2
    } else {
        0
    }
}

/// Whether the sheet shows `role` among the map's colours, not a realm's or a kind of land's.
pub(super) fn is_the_maps(role: Role) -> bool {
    group(role) == 0
}

fn opaque([r, g, b]: [u8; 3]) -> Colour {
    Colour([r, g, b, u8::MAX])
}

/// What a follow of `rgb` would repaint on `map` (its objects and the map's own colours, as one),
/// and how many objects a lock keeps as they are.
fn painted_in(map: &Map, rgb: [u8; 3]) -> (usize, usize) {
    let (free, locked) = fantasymapcraft_tools::palette::painted(map, rgb);
    let rgba = opaque(rgb).0;
    (free.len() + usize::from(map.look().overrides.colours.iter().any(|c| c.rgba == rgba)), locked)
}

/// `want`, or `want 2`, `want 3`… whichever no colour of `yours` has.
fn free_name(yours: &[OwnColour], want: &str) -> String {
    let want: String = want.chars().take(OwnColour::MAX_NAME_CHARS - 4).collect();
    (1..).map(|n| if n == 1 { want.clone() } else { format!("{want} {n}") }).find(|n| !yours.iter().any(|c| c.is_named(n))).unwrap_or(want)
}

impl Editor {
    /// The map's own changes to its look's colours.
    pub(crate) fn map_changes(&self) -> LookOverrides {
        self.session.view().0.map(|m| m.look().overrides.clone()).unwrap_or_default()
    }

    /// The colours kept with the map.
    pub(crate) fn own_colours(&self) -> Vec<OwnColour> {
        self.session.view().0.map(|m| m.settings().own_colours().to_vec()).unwrap_or_default()
    }

    /// Keeps a colour the picker still holds: its sheet or its picker was left.
    pub(crate) fn keep_map_colour(&mut self) {
        self.palette.typed = None;
        if let Some((pick, colour, was)) = self.palette.picking.take()
            && colour != was
        {
            self.set_colour(pick, colour);
        }
    }

    /// Gives `pick` the colour `colour`: the map's own for a role; for one of yours, at once when
    /// nothing is painted in it, else after asking whether that follows.
    fn set_colour(&mut self, pick: Pick, colour: Colour) {
        match pick {
            Pick::Map(role) => self.recolour_map(Some(role), Some(colour)),
            Pick::Yours(i) => {
                let Some(c) = self.own_colours().get(i).cloned() else { return };
                let (n, locked) = self.session.view().0.map_or((0, 0), |m| painted_in(m, c.rgb));
                if n == 0 {
                    self.keep_own(&c.name, colour, Some(&c.name), false);
                } else {
                    self.palette.asking = Some((i, colour, n, locked));
                    self.palette.to_answer = true;
                    self.say(message(
                        &Message::plural(
                            "{n} thing is painted in “{name}”. Repaint it in the new colour too?",
                            "{n} things are painted in “{name}”. Repaint them in the new colour too?",
                            n as u64,
                        )
                        .with("name", c.name.clone()),
                    ));
                }
            }
            Pick::Mix(_) => {}
        }
    }

    /// `look.keep_colour`: keeps `colour` as `name`, changing the colour named `was` if given.
    fn keep_own(&mut self, name: &str, colour: Colour, was: Option<&str>, follow: bool) {
        let mut params = json!({ "name": name, "colour": hex(Colour([colour.0[0], colour.0[1], colour.0[2], u8::MAX])) });
        if let Some(was) = was {
            params["was"] = json!(was);
            params["follow"] = json!(follow);
        }
        if let Some(out) = self.edit("look.keep_colour", params) {
            let n = out["repainted"].as_u64().unwrap_or(0) + u64::from(out["map_colours_repainted"] == json!(true));
            self.say_edit(match was {
                None => trf("“{name}” is kept in your colours.", &[("name", name)]),
                Some(_) if follow => message(
                    &Message::plural(
                        "“{name}” is now {colour}, and so is the {n} thing painted in it.",
                        "“{name}” is now {colour}, and so are the {n} things painted in it.",
                        n,
                    )
                    .with("name", name)
                    .with("colour", hex(colour)),
                ),
                Some(_) => trf("“{name}” is now {colour}; what is painted in the old colour stays.", &[("name", name), ("colour", &hex(colour))]),
            });
        }
    }

    /// Keeps `colour` among yours under `want`, or a free name like it.
    pub(super) fn keep_new(&mut self, want: &str, colour: Colour) {
        let yours = self.own_colours();
        if yours.len() as u64 >= OwnColour::MAX {
            self.warn(tr("The palette keeps at most 64 colours; remove one first."));
            return;
        }
        let name = free_name(&yours, want);
        self.keep_own(&name, colour, None, false);
        // From the sheet, the new colour is chosen and takes the keyboard; a picker still open
        // keeps what it is picking for.
        if self.palette.picking.is_none() && self.sheet == Some(super::Sheet::Palette) && self.own_colours().len() > yours.len() {
            self.palette.chosen = Some(Pick::Yours(yours.len()));
            self.palette.focus = self.palette.chosen;
        }
    }

    /// `look.recolour`: the map's own `colour` for `role`, or back to the look (every role without one).
    pub(super) fn recolour_map(&mut self, role: Option<Role>, colour: Option<Colour>) {
        let Some(kind) = self.kind() else { return };
        let params = match (role, colour) {
            (Some(role), Some(c)) => json!({ "role": role.as_str(), "colour": hex(c) }),
            (Some(role), None) => json!({ "role": role.as_str(), "reset": true }),
            (None, _) => json!({ "reset": true }),
        };
        if self.edit("look.recolour", params).is_some() {
            self.say_edit(match (role.map(|r| name(r, kind)), colour) {
                (Some(n), Some(c)) => trf("{name} is now {colour} on the whole map.", &[("name", &n), ("colour", &hex(c))]),
                (Some(n), None) => trf("{name} is back to the look's colour.", &[("name", &n)]),
                (None, _) => tr("Every colour of the map is back to the look's.").to_owned(),
            });
        }
    }

    pub(super) fn palette_sheet(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        self.sheet_header(ui, tr("Palette"));
        let (Some(kind), Some(look)) = (self.kind(), self.session.look()) else {
            ui.label(RichText::new(tr("Open a map to see its colours.")).color(t.text_dim));
            return;
        };
        let colours = fantasymapcraft_derive::map_colours(self.session.packs(), look, &self.map_changes());
        let yours = self.own_colours();
        let mut groups: Vec<(String, Vec<Swatch>)> = Vec::new();
        for (g, title) in [(0, tr("The map's colours")), (1, tr("Realms")), (2, tr("Kinds of land"))] {
            let list: Vec<Swatch> = colours
                .iter()
                .filter(|c| group(c.role) == g)
                .map(|c| Swatch { pick: Pick::Map(c.role), label: name(c.role, kind), colour: c.shown() })
                .collect();
            groups.push((title.to_owned(), list));
        }
        let own = yours.iter().enumerate().map(|(i, c)| Swatch { pick: Pick::Yours(i), label: c.name.clone(), colour: Some(opaque(c.rgb)) });
        groups.push((tr("Your colours").to_owned(), own.collect()));
        let mix = BALANCED_MIX.iter().enumerate().map(|(i, (n, rgb))| Swatch { pick: Pick::Mix(i), label: tr(n).to_owned(), colour: Some(opaque(*rgb)) });
        groups.push((tr("Balanced colours").to_owned(), mix.collect()));
        let all: Vec<&Swatch> = groups.iter().flat_map(|(_, g)| g).collect();
        let Some(chosen) = self.palette.chosen.and_then(|p| all.iter().find(|s| s.pick == p)).or(all.first()).map(|s| (s.pick, s.label.clone(), s.colour))
        else {
            return;
        };
        let list = |e: &mut Self, ui: &mut Ui| e.palette_groups(ui, &t, &groups, chosen.0);
        let foot = |e: &mut Self, ui: &mut Ui| {
            let (pick, label, now) = (chosen.0, chosen.1.as_str(), chosen.2.unwrap_or(Colour([0, 0, 0, 255])));
            let c = match pick {
                Pick::Map(role) => colours.iter().find(|c| c.role == role).copied(),
                _ => None,
            };
            e.chosen_colour(ui, &t, pick, label, now, c);
            let any = colours.iter().any(|c| c.own.is_some());
            let all = ui.add_enabled(any, egui::Button::new(tr("Reset all colours to the look"))).on_disabled_hover_text(tr("All of them are from the look."));
            if all.clicked() {
                e.palette.picking = None;
                e.recolour_map(None, None);
            }
        };
        // What is done with the chosen colour stays in sight below all of them.
        self.sheet_with_foot(ui, &crate::app::Sheet::Palette, list, foot);
    }

    /// The swatches in their groups, `chosen` among them.
    fn palette_groups(&mut self, ui: &mut Ui, t: &Tokens, groups: &[(String, Vec<Swatch>)], chosen: Pick) {
        ui.label(RichText::new(tr("Change one and everything drawn in it follows. Symbols with a colour of their own keep it.")).color(t.text_dim));
        let mut first = true;
        for (title, list) in groups {
            if list.is_empty() && title != tr("Your colours") {
                continue;
            }
            ui.add_space(6.0);
            ui.label(RichText::new(title).strong());
            if list.is_empty() {
                ui.label(RichText::new(tr("None yet: choose a colour above or a balanced colour below, then Save to my colours.")).color(t.text_dim));
                continue;
            }
            self.swatches(ui, t, (title, first), list, chosen);
            first = false;
        }
    }

    /// One group of swatches, the chosen one ringed.
    fn swatches(&mut self, ui: &mut Ui, t: &Tokens, (title, first): (&str, bool), group: &[Swatch], chosen: Pick) {
        use egui::Key;
        let step = ui.input(|i| {
            [(Key::ArrowLeft, -1isize), (Key::ArrowRight, 1), (Key::ArrowUp, -(ACROSS as isize)), (Key::ArrowDown, ACROSS as isize)]
                .into_iter()
                .find(|(k, _)| i.key_pressed(*k))
                .map(|(_, by)| by)
        });
        let (mut ids, mut pick, mut to) = (Vec::with_capacity(group.len()), None, None);
        let width = ((ui.available_width() - ui.spacing().item_spacing.x * (ACROSS - 1) as f32) / ACROSS as f32).max(SIDE);
        let mut font = egui::TextStyle::Body.resolve(ui.style());
        font.size *= 0.85;
        ui.scope(|ui| {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                n.set_role(egui::accesskit::Role::RadioGroup);
                n.set_label(title);
            });
            for (row, swatches) in group.chunks(ACROSS).enumerate() {
                ui.horizontal_top(|ui| {
                    for (col, s) in swatches.iter().enumerate() {
                        let (i, on) = (row * ACROSS + col, s.pick == chosen);
                        let text = ui.painter().layout(s.label.clone(), font.clone(), t.text, width - 4.0);
                        let (rect, r) = ui.allocate_exact_size(egui::vec2(width, SIDE + text.size().y + 10.0), egui::Sense::click());
                        let r = r.on_hover_text(&s.label);
                        let p = ui.painter();
                        if on || r.has_focus() || r.hovered() {
                            let ring = if r.has_focus() { egui::Stroke::new(3.0, t.accent) } else { egui::Stroke::new(if on { 2.0 } else { 1.0 }, t.accent) };
                            p.rect_stroke(rect, t.r(), ring, egui::StrokeKind::Inside);
                        }
                        let fill = s.colour.map_or(Color32::TRANSPARENT, |c| Color32::from_rgba_unmultiplied(c.0[0], c.0[1], c.0[2], c.0[3]));
                        let square = egui::Rect::from_min_size(egui::pos2(rect.center().x - SIDE / 2.0, rect.min.y + 4.0), egui::Vec2::splat(SIDE));
                        p.rect(square, t.radius, fill, egui::Stroke::new(1.0, t.field_border), egui::StrokeKind::Inside);
                        p.galley(egui::pos2(rect.center().x - text.size().x / 2.0, square.max.y + 3.0), text, t.text);
                        let named = trf("{name}, {colour}", &[("name", &s.label), ("colour", &s.colour.map(hex).unwrap_or_default())]);
                        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, &named));
                        ui.ctx().accesskit_node_builder(r.id, |n| {
                            n.set_position_in_set(i + 1);
                            n.set_size_of_set(group.len());
                        });
                        if first && i == 0 {
                            self.sheet_first(ui, &r);
                        }
                        if self.palette.focus == Some(s.pick) {
                            self.palette.focus = None;
                            r.request_focus();
                            ui.scroll_to_rect(rect, None);
                        }
                        if r.has_focus() {
                            self.canvas.region_focus = Some(Focus::SheetStart);
                            ui.memory_mut(|m| {
                                m.set_focus_lock_filter(r.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: false, tab: false })
                            });
                            to = step.and_then(|by| i.checked_add_signed(by)).filter(|&j| j < group.len());
                        }
                        if r.clicked() {
                            pick = Some(i);
                        }
                        ids.push(r.id);
                    }
                });
            }
        });
        if let Some(id) = to.and_then(|i| ids.get(i)) {
            ui.memory_mut(|m| m.request_focus(*id));
        }
        if let Some(s) = to.or(pick).and_then(|i| group.get(i))
            && s.pick != chosen
        {
            self.keep_map_colour();
            self.palette.naming = None;
            self.palette.asking = None;
            self.palette.chosen = Some(s.pick);
            self.say(trf("{name}, {colour}.", &[("name", &s.label), ("colour", &s.colour.map(hex).unwrap_or_default())]));
        }
    }

    /// The chosen colour: its value, whose it is, and what changes it.
    fn chosen_colour(&mut self, ui: &mut Ui, t: &Tokens, pick: Pick, label: &str, now: Colour, map: Option<MapColour>) {
        let state = match (pick, map) {
            (Pick::Map(_), Some(c)) if c.own.is_some() => tr("Own colour"),
            (Pick::Map(_), _) => tr("from the look"),
            (Pick::Yours(_), _) => tr("Kept with the map"),
            (Pick::Mix(_), _) => tr("One of the balanced colours"),
        };
        // Escape is the picker's wherever the keyboard is.
        if self.palette.picking.is_some() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.palette.picking = None;
            self.palette.to_change = true;
            self.say(tr("The old colour is back."));
        }
        let mut opened = false;
        let controls = ui.vertical(|ui| {
            ui.horizontal_wrapped(|ui| {
                let title = ui.label(RichText::new(label).strong());
                let mut text = match (&self.palette.typed, &self.palette.picking) {
                    (Some((p, text)), _) if *p == pick => text.clone(),
                    (_, Some((_, colour, _))) => hex(*colour),
                    _ => hex(now),
                };
                let editable = !matches!(pick, Pick::Mix(_));
                let field = ui.add_enabled(editable, crate::theme::text_field(&mut text).desired_width(super::form::hex_width(ui))).labelled_by(title.id);
                let how = match pick {
                    Pick::Map(_) => tr("Type #rrggbb; Enter gives the whole map this colour, Escape puts it back."),
                    Pick::Yours(_) => tr("Type #rrggbb; Enter changes this colour of yours, Escape puts it back."),
                    Pick::Mix(_) => tr("The balanced colours stay as they are; save one to yours to change it."),
                };
                ui.ctx().accesskit_node_builder(field.id, |n| n.set_description(trf("{state}. {how}", &[("state", state), ("how", how)])));
                if field.has_focus() {
                    self.canvas.region_focus = Some(Focus::SheetStart);
                }
                if field.changed() {
                    self.palette.picking = None;
                    self.palette.typed = Some((pick, text.clone()));
                }
                if field.lost_focus() && self.palette.typed.take().is_some() && !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    match parse(&text).filter(|c| c.0[3] == u8::MAX) {
                        Some(colour) if colour != now => self.set_colour(pick, colour),
                        Some(_) => {}
                        None => self.warn(tr("A colour is written #rrggbb, such as #8a5a2b; it was put back.")),
                    }
                }
                ui.label(RichText::new(state).color(t.text_dim));
            });
            if let Pick::Yours(i) = pick {
                self.own_name_row(ui, i, label, now);
            }
            ui.horizontal_wrapped(|ui| {
                let open = self.palette.picking.is_some();
                if !matches!(pick, Pick::Mix(_)) {
                    let change = ui.add(egui::Button::new(tr("Change…")).selected(open));
                    let named = trf("Change… the colour of {name}", &[("name", label)]);
                    ui.ctx().accesskit_node_builder(change.id, |n| {
                        n.set_label(named);
                        n.set_expanded(open);
                    });
                    if std::mem::take(&mut self.palette.to_change) {
                        change.request_focus();
                    }
                    if change.clicked() {
                        if open {
                            self.keep_map_colour();
                        } else {
                            self.palette.asking = None;
                            self.palette.picking = Some((pick, now, now));
                            self.props.focus_picker = true;
                            opened = true;
                        }
                    }
                }
                match pick {
                    Pick::Map(role) => {
                        let own = map.is_some_and(|c| c.own.is_some());
                        let reset = ui.add_enabled(own || open, egui::Button::new(tr("Reset to the look")));
                        ui.ctx().accesskit_node_builder(reset.id, |n| n.set_label(trf("Reset to the look: {role}", &[("role", label)])));
                        if reset.clicked() {
                            self.palette.picking = None;
                            if own {
                                self.recolour_map(Some(role), None);
                                self.palette.to_change = true;
                            }
                        }
                        self.keep_button(ui, label, now);
                    }
                    Pick::Mix(_) => self.keep_button(ui, label, now),
                    Pick::Yours(_) => {
                        let remove = ui.button(tr("Remove"));
                        ui.ctx().accesskit_node_builder(remove.id, |n| n.set_label(trf("Remove {name} from your colours", &[("name", label)])));
                        if remove.clicked() {
                            self.palette.picking = None;
                            if self.edit("look.drop_colour", json!({ "name": label })).is_some() {
                                self.say_edit(trf("“{name}” is no longer in your colours; what is painted in it keeps the colour.", &[("name", label)]));
                                // The keyboard goes to the colour before it, or the first left, or the mix.
                                let left = self.own_colours().len();
                                let next = if let Pick::Yours(i) = pick { i.min(left).checked_sub(1).or((left > 0).then_some(0)) } else { None };
                                self.palette.chosen = Some(next.map_or(Pick::Mix(0), Pick::Yours));
                                self.palette.asking = None;
                                self.palette.focus = self.palette.chosen;
                            }
                        }
                    }
                }
            });
            if let (Pick::Yours(i), Some((asked, colour, n, locked))) = (pick, self.palette.asking)
                && asked == i
            {
                self.follow_question(ui, t, label, colour, n, locked);
            }
        });
        // Drawn from the next frame on: the Enter that opened it would keep it at once.
        let Some((which, mut colour, was)) = self.palette.picking.filter(|_| !opened) else { return };
        let opening = self.props.focus_picker;
        let (did, rect, _) = self.picker(ui, t, label, &mut colour, false);
        self.palette.picking = Some((which, colour, was));
        if opening {
            ui.scroll_to_rect(rect, None);
        }
        let pressed = ui.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None });
        let outside = pressed.is_some_and(|at| !rect.contains(at) && !controls.response.rect.contains(at));
        match did {
            Picked::Done => {
                self.keep_map_colour();
                self.palette.to_change = true;
            }
            Picked::Cancel => {
                self.palette.picking = None;
                self.palette.to_change = true;
            }
            Picked::Open if outside => self.keep_map_colour(),
            Picked::Open => {}
        }
    }

    /// "Save to my colours": the chosen colour among yours, under its name.
    fn keep_button(&mut self, ui: &mut Ui, label: &str, now: Colour) {
        let keep = ui.button(tr("Save to my colours"));
        ui.ctx().accesskit_node_builder(keep.id, |n| n.set_label(trf("Save to my colours: {name}", &[("name", label)])));
        if keep.clicked() {
            self.keep_map_colour();
            self.keep_new(label, now);
        }
    }

    /// The name of one of yours, renamed by typing and Enter.
    fn own_name_row(&mut self, ui: &mut Ui, i: usize, label: &str, now: Colour) {
        ui.horizontal_wrapped(|ui| {
            let title = ui.label(tr("Name"));
            let mut text = match &self.palette.naming {
                Some((at, text)) if *at == i => text.clone(),
                _ => label.to_owned(),
            };
            let field = ui.add(crate::theme::text_field(&mut text).desired_width(super::form::hex_width(ui) * 2.0)).labelled_by(title.id);
            if field.has_focus() {
                self.canvas.region_focus = Some(Focus::SheetStart);
            }
            if field.changed() {
                self.palette.naming = Some((i, text.clone()));
            }
            if field.lost_focus() && self.palette.naming.take().is_some() && !ui.input(|k| k.key_pressed(egui::Key::Escape)) {
                let new = text.trim();
                if !new.is_empty() && new != label {
                    if self.edit("look.keep_colour", json!({ "name": new, "colour": hex(now), "was": label })).is_some() {
                        self.say_edit(trf("“{old}” is now called “{name}”.", &[("old", label), ("name", new)]));
                    }
                } else if new.is_empty() {
                    self.warn(tr("A colour needs a name; the old one was put back."));
                }
            }
        });
    }

    /// D251 2a: whether what is painted in one of yours follows its change, asked each time.
    fn follow_question(&mut self, ui: &mut Ui, t: &Tokens, label: &str, colour: Colour, n: usize, locked: usize) {
        ui.add_space(4.0);
        if locked > 0 {
            ui.label(RichText::new(trn("{n} locked one keeps the old colour.", "{n} locked ones keep the old colour.", locked as u64)).color(t.text_dim));
        }
        ui.label(
            RichText::new(message(
                &Message::plural(
                    "{n} thing is painted in “{name}”. Repaint it in {colour} too?",
                    "{n} things are painted in “{name}”. Repaint them in {colour} too?",
                    n as u64,
                )
                .with("name", label)
                .with("colour", hex(colour)),
            ))
            .color(t.text),
        );
        ui.horizontal_wrapped(|ui| {
            let yes = ui.button(if n == 1 { tr("Repaint it") } else { tr("Repaint them") });
            if std::mem::take(&mut self.palette.to_answer) {
                yes.request_focus();
            }
            let no = ui.button(if n == 1 { tr("Leave it as it is") } else { tr("Leave them as they are") });
            let cancel = ui.button(tr("Cancel"));
            for r in [&yes, &no, &cancel] {
                if r.has_focus() {
                    self.canvas.region_focus = Some(Focus::SheetStart);
                }
            }
            let answer = if yes.clicked() {
                Some(true)
            } else if no.clicked() {
                Some(false)
            } else {
                None
            };
            if let Some(follow) = answer {
                self.palette.asking = None;
                self.keep_own(label, colour, Some(label), follow);
                self.palette.to_change = true;
            } else if cancel.clicked() || ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                self.palette.asking = None;
                self.palette.to_change = true;
                self.say(tr("Nothing changed."));
            }
        });
    }
}

fn font_of(ui: &Ui) -> egui::FontId {
    egui::TextStyle::Button.resolve(ui.style())
}

impl Editor {
    /// The context bar's Colour menu for what is placed or sprayed next (#787, D251 3a): the
    /// look's colours, or one of yours or of the mix, painted as each new symbol's main colour
    /// (its foliage, roofs or body). Whether it has the keyboard.
    pub(super) fn next_colour_menu(&mut self, ui: &mut Ui, t: &Tokens, word: &str) -> bool {
        // A painted square beside a name: the name says the colour, the square shows it.
        let paint = |ui: &Ui, rect: egui::Rect, c: Option<Colour>| {
            let fill = c.map_or(Color32::TRANSPARENT, |c| Color32::from_rgb(c.0[0], c.0[1], c.0[2]));
            ui.painter().rect(rect, 2.0, fill, egui::Stroke::new(1.0, t.field_border), egui::StrokeKind::Inside);
        };
        // On the bar's button a disc, which no check box beside it is like; half and half for the look's own colours.
        let disc = |ui: &Ui, rect: egui::Rect, c: Option<Colour>| {
            let (at, r) = (rect.center(), rect.width() / 2.0);
            let half = ui.painter().with_clip_rect(rect.with_max_x(at.x).intersect(ui.clip_rect()));
            match c {
                Some(c) => drop(ui.painter().circle_filled(at, r, Color32::from_rgb(c.0[0], c.0[1], c.0[2]))),
                None => {
                    ui.painter().circle_filled(at, r, t.raised);
                    half.circle_filled(at, r, t.text_dim);
                }
            }
            ui.painter().circle_stroke(at, r, egui::Stroke::new(1.0, t.text_dim));
        };
        let square = |ui: &mut Ui, c: Option<Colour>| {
            let side = ui.text_style_height(&egui::TextStyle::Button);
            let (rect, _) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
            paint(ui, rect, c);
        };
        let Some(of) = self.sized_in_hand() else { return false };
        let now = self.next_colour(&of).cloned();
        let shown = now.as_ref().map_or_else(|| tr("the look's").to_owned(), |(n, _)| n.clone());
        let title = trf("Colour: {name}", &[("name", &shown)]);
        let choices: Vec<(String, Colour)> = self
            .own_colours()
            .iter()
            .map(|c| (c.name.clone(), opaque(c.rgb)))
            .chain(BALANCED_MIX.iter().map(|(n, rgb)| (tr(n).to_owned(), opaque(*rgb))))
            .collect();
        let mut chosen = None;
        // With a colour of its own the brush says which, where the row has the room, and its button is ringed either way.
        let own = now.is_some();
        let named = trf("{word}: {name}", &[("word", word.trim_end_matches('…')), ("name", &shown)]);
        let room = ui.available_size_before_wrap().x - super::controls_width(ui, &["__", tr("Put away")]);
        let word = if own && super::text_width(ui, &named) <= room { named.as_str() } else { word };
        // The disc is part of the button, so it does not look like a control of its own.
        let wide = ui.painter().layout_no_wrap(word.to_owned(), font_of(ui), t.text).size().x;
        let side = ui.text_style_height(&egui::TextStyle::Button);
        super::wrap_if_needed(ui, side + ui.spacing().item_spacing.x + wide + 2.0 * ui.spacing().button_padding.x);
        let atoms = (egui::Atom::custom(egui::IdSalt::new("next colour"), egui::vec2(side, side)), word);
        let menu = ui.menu_button(atoms, |ui| {
            if ui.add(egui::Button::new(tr("The look's colours")).selected(now.is_none())).clicked() {
                chosen = Some(None);
                ui.close();
            }
            ui.separator();
            for (name, c) in &choices {
                let on = now.as_ref().is_some_and(|(n, k)| n == name && k == c);
                let r = ui.horizontal(|ui| {
                    square(ui, Some(*c));
                    ui.add(egui::Button::new(name.as_str()).selected(on))
                });
                let r = r.inner;
                let named = trf("{name}, {colour}", &[("name", name), ("colour", &hex(*c))]);
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &named));
                if r.clicked() {
                    chosen = Some(Some((name.clone(), *c)));
                    ui.close();
                }
            }
        });
        // The button shows the disc, painted in the room it keeps for it, and `word`; the name says which.
        let button = menu.response.rect;
        let at = egui::pos2(button.left() + ui.spacing().button_padding.x, button.center().y - side / 2.0);
        if own {
            ui.painter().rect_stroke(button, t.r(), egui::Stroke::new(1.5, t.accent), egui::StrokeKind::Inside);
        }
        disc(ui, egui::Rect::from_min_size(at, egui::vec2(side, side)), now.as_ref().map(|(_, c)| *c));
        let named = trf("{word}, {name}: what is placed next with this tool is painted in it", &[("word", word), ("name", &shown)]);
        let response = menu.response.on_hover_text(&title);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &named));
        if let Some(next) = chosen {
            self.say(match &next {
                Some((n, _)) => trf("What you place next with this tool is painted {name}.", &[("name", n)]),
                None => tr("What you place next with this tool takes the look's colours.").to_owned(),
            });
            self.set_next_colour(&of, next);
        }
        response.has_focus()
    }
}
