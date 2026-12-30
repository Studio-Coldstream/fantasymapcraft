//! Properties' Colours section (R5 SC5, N-S-17's per-instance half): a placed symbol's, road's or river's colour
//! roles, each with the colour it is drawn in, whether that is the look's or its own, a hex field
//! and a colour picker that give it its own colour, and Reset once it has one; then "Reset all to the look".
//! Every change is `object.restyle`, one undo step, said in the live region.
//!
//! Which roles are shown is what the drawing paints the symbol with (`derive::symbol_roles`, `derive::line_roles`), so
//! only colours that show are offered. Colour is never the only signal: each row says "from the
//! look" in words or has Reset in its place, and the hex value is text. The hex field commits when it lets
//! go (Enter, Tab, a click elsewhere; Escape puts it back). The picker is the editor's own, opened
//! below its row by the role's swatch: a slider per channel, moved by arrow keys. The symbol shows
//! the colour on the map as it changes ([`crate::app::draft`], #651), and closing the picker keeps
//! it (one step): Done, Enter, the swatch, another control, a click outside it, another selection
//! or closing Properties; Escape, Cancel and another map put the old colour back. (egui's own picker is not used: its popup draws a copy icon
//! the editor's fonts do not have, and its words are not translated.)
//!
//! **Several symbols** (#786) have the roles any of them paints, each row for those that paint it
//! (it says how many when not all do): one change, one `object.restyle`, one undo step. A role they
//! have in several colours says "mixed" in its label, with an empty field and swatch; its picker opens on the
//! first one's colour and gives none of them a colour until it is moved. With anything but placed
//! symbols, roads and rivers among the selection the section says so instead of offering controls.
//!
//! **A shaded side follows** the main part (a tree's leaves, a mountain's rock) as if the symbol had been placed in the colour,
//! and goes back to the look's with it, unless it was given a colour by itself.
//!
//! **Roads and rivers** (D272) have what they are drawn with: a road's roles are named
//! Surface and Lines and a river's Water and Banks, which says more than the map's own Paper and Ink; a symbol's by what they
//! paint of it ([`super::parts`]). A line shows its
//! colour once it is kept, not while it is picked.

use std::sync::Arc;

use egui::{Color32, RichText, Ui};
use fantasymapcraft_base::ObjectId;
use fantasymapcraft_derive::pack::{Colour, Role};
use fantasymapcraft_derive::{Budget, CancelToken, NoProgress, Paint, SymbolRole, ViewId, Work};
use fantasymapcraft_doc::{Map, Payload};
use serde_json::json;

use crate::app::draft::Colouring;
use crate::app::{Editor, Field, Focus};
use crate::i18n::{message, tr, tr_text, trf};
use crate::panels::form;
use crate::theme::Tokens;

/// A colour role's name as the editor shows it: `water_ink` reads "Water ink".
pub(crate) fn role_name(role: Role) -> String {
    let words = role.as_str().replace('_', " ");
    let mut chars = words.chars();
    let english = chars.next().map(|c| c.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default();
    tr_text(&english)
}

/// What a role paints of a road or river.
fn line_role_name(role: Role) -> String {
    match role {
        Role::Paper | Role::Street => tr("Surface").to_owned(),
        Role::Ink => tr("Lines").to_owned(),
        Role::Sea | Role::Water => tr("Water").to_owned(),
        Role::WaterInk => tr("Banks").to_owned(),
        _ => role_name(role),
    }
}

/// Whether `id` is a road, river or lake of `map`.
fn is_line(map: &Map, id: ObjectId) -> bool {
    fantasymapcraft_derive::is_line_or_lake(map, id)
}

/// Whether object `id` has colours to change here: a symbol, a road, a river or a lake.
pub(super) fn coloured(map: &Map, id: ObjectId) -> bool {
    is_line(map, id) || matches!(map.object(id).map(|o| o.payload()), Some(Payload::Instance { placement, .. }) if !placement.tombstone)
}

/// The most objects whose colours are shown, and changed, together.
const MAX_COLOURED: usize = 16_384;

/// `#rrggbb`, or `#rrggbbaa` when not opaque.
pub(crate) fn hex(c: Colour) -> String {
    let [r, g, b, a] = c.0;
    if a == u8::MAX { format!("#{r:02x}{g:02x}{b:02x}") } else { format!("#{r:02x}{g:02x}{b:02x}{a:02x}") }
}

/// A typed colour, with or without its `#`; `None` for text that is not a whole colour.
pub(super) fn parse(text: &str) -> Option<Colour> {
    let text = text.trim();
    if text.starts_with('#') { Colour::parse(text).ok() } else { Colour::parse(&format!("#{text}")).ok() }
}

/// The colour a role is drawn in: its own, else the look's solid colour (a pattern's is its grey).
pub(crate) fn shown(role: &SymbolRole) -> Option<Colour> {
    role.own.or(match role.look {
        Some(Paint::Solid(c)) => Some(c),
        _ => None,
    })
}

/// One colour role of the selected symbols.
#[derive(Clone, Debug)]
pub(crate) struct RoleRow {
    role: Role,
    /// What the part it paints is called, each name once where the symbols' differ.
    name: String,
    /// The symbols that paint with it, each with the colour it is drawn in.
    symbols: Vec<(ObjectId, Option<Colour>)>,
    /// How many of them have their own colour, and how many the look paints.
    own: usize,
    look: usize,
    /// How many of their own colours are those of the mix of the fill they stand in.
    mix: usize,
}

/// The rows of a selection, as it is in a view.
#[derive(Clone, Debug)]
pub(crate) struct RowsOf {
    ids: Vec<ObjectId>,
    view: ViewId,
    rows: Arc<[RoleRow]>,
}

impl RoleRow {
    /// The colour all its symbols are drawn in; `None` when they differ or it is not painted.
    fn shown(&self) -> Option<Colour> {
        let first = self.symbols.first()?.1;
        first.filter(|_| self.symbols.iter().all(|(_, c)| *c == first))
    }

    /// The colour in its field: none when they differ.
    fn text(&self) -> String {
        self.shown().map(hex).unwrap_or_default()
    }

    /// What it is painted on, counted by kind: "9 symbols and 2 rivers".
    fn on(&self, map: &Map) -> String {
        let count = |is: &dyn Fn(&Payload) -> bool| self.symbols.iter().filter(|(id, _)| map.object(*id).is_some_and(|o| is(o.payload()))).count() as u64;
        let line = |river: bool| count(&|p| matches!(p, Payload::Line(l) if matches!(l.shape, fantasymapcraft_doc::LineShape::River { .. }) == river));
        let kinds = [
            (count(&|p| matches!(p, Payload::Instance { .. })), "{n} symbol", "{n} symbols"),
            (line(true), "{n} river", "{n} rivers"),
            (line(false), "{n} road", "{n} roads"),
            (count(&|p| matches!(p, Payload::Painted { .. })), "{n} lake", "{n} lakes"),
        ];
        let words: Vec<String> =
            kinds.into_iter().filter(|(n, ..)| *n > 0).map(|(n, one, many)| message(&fantasymapcraft_base::Message::plural(one, many, n))).collect();
        match words.split_last() {
            Some((last, rest)) if !rest.is_empty() => trf("{some} and {last}", &[("some", &rest.join(", ")), ("last", last)]),
            _ => words.concat(),
        }
    }

    /// Whose colour it is.
    fn whose(&self) -> Whose {
        let n = self.symbols.len();
        let first = self.symbols.first().and_then(|s| s.1);
        if self.symbols.iter().any(|(_, c)| *c != first) || (self.own != 0 && self.own != n) {
            Whose::Mixed
        } else if self.own == n && self.mix == n {
            Whose::Mix
        } else if self.own == n {
            Whose::Own
        } else if self.look == n {
            Whose::Look
        } else {
            Whose::None
        }
    }

    /// The same in words, and what it is on where that is not all of the `of` selected.
    fn state(&self, of: usize, map: &Map) -> String {
        let (state, on) = match self.whose() {
            Whose::Mixed => ("Mixed", "on {what}, mixed"),
            Whose::Mix => ("From its fill's mix", "on {what}, from their fill's mix"),
            Whose::Own => ("Own colour", "on {what}, a colour of their own"),
            Whose::Look => ("From the look", "on {what}, from the look"),
            Whose::None => ("Not painted by the look", "on {what}, not painted by the look"),
        };
        if self.symbols.len() == of { tr(state).to_owned() } else { trf(on, &[("what", &self.on(map))]) }
    }
}

/// Whose colour a role is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Whose {
    Mixed,
    /// Its own, as the mix of its fill has it.
    Mix,
    Own,
    Look,
    None,
}

impl Whose {
    /// Beside the colour; its own has a button there that takes the look's again, and where it is mixed the row's label says so.
    fn shown(self) -> Option<&'static str> {
        match self {
            Whose::Mixed | Whose::Own => None,
            Whose::Mix => Some(tr("from its fill's mix")),
            Whose::Look => Some(tr("from the look")),
            Whose::None => Some(tr("not painted by the look")),
        }
    }
}

/// A colour role's swatch: a button painted in `colour` (none: an empty frame) that opens or closes
/// its picker, named `name` and described by `state`, with its expanded state.
pub(super) fn swatch(ui: &mut Ui, t: &Tokens, colour: Option<Colour>, name: &str, state: &str, open: bool) -> egui::Response {
    let side = ui.spacing().interact_size.y;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(form::SWATCH, side), egui::Sense::click());
    let ring = if response.has_focus() || open { t.accent } else { t.field_border };
    let fill = colour.map_or(Color32::TRANSPARENT, |c| Color32::from_rgba_unmultiplied(c.0[0], c.0[1], c.0[2], c.0[3]));
    ui.painter().rect(rect, t.radius, fill, egui::Stroke::new(if response.has_focus() { 2.0 } else { 1.0 }, ring), egui::StrokeKind::Inside);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name));
    ui.ctx().accesskit_node_builder(response.id, |n| {
        n.set_label(name);
        n.set_description(state);
        n.set_expanded(open);
    });
    response
}

/// The colours `list` as swatches to take at a click, one group of radio buttons called `title`, the arrow keys moving along it:
/// the one taken. The one that is `now` has a tick; the one with the keyboard has a ring outside it once a key is used, as every
/// tile has. With `focus`, the ticked one or the first takes the keyboard.
pub(super) fn colour_strip(ui: &mut Ui, t: &Tokens, title: &str, list: &[(String, [u8; 3])], now: Option<Colour>, focus: bool) -> Option<[u8; 3]> {
    let side = ui.spacing().interact_size.y;
    let step = ui.input(|i| [(egui::Key::ArrowLeft, -1isize), (egui::Key::ArrowRight, 1)].into_iter().find(|(k, _)| i.key_pressed(*k)).map(|(_, by)| by));
    let ticked = list.iter().position(|(_, [r, g, b])| now == Some(Colour([*r, *g, *b, u8::MAX])));
    let by_pointer = super::by_pointer(ui.ctx());
    let (mut ids, mut to, mut taken) = (Vec::with_capacity(list.len()), None, None);
    ui.horizontal_wrapped(|ui| {
        ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
            n.set_role(egui::accesskit::Role::RadioGroup);
            n.set_label(title);
        });
        for (i, (name, rgb)) in list.iter().enumerate() {
            let [r, g, b] = *rgb;
            let on = ticked == Some(i);
            let (rect, take) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click());
            ui.painter().rect(rect, t.radius, Color32::from_rgb(r, g, b), egui::Stroke::new(1.0, t.field_border), egui::StrokeKind::Inside);
            if on {
                tick(ui, rect, *rgb);
            }
            if take.has_focus() && !by_pointer {
                ui.painter().rect_stroke(rect.expand(1.0), t.r(), egui::Stroke::new(2.0, t.text), egui::StrokeKind::Outside);
            }
            let named = trf("{name}, {colour}", &[("name", name), ("colour", &hex(Colour([r, g, b, u8::MAX])))]);
            let take = take.on_hover_text(&named);
            take.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, &named));
            ui.ctx().accesskit_node_builder(take.id, |n| {
                n.set_position_in_set(i + 1);
                n.set_size_of_set(list.len());
            });
            if focus && i == ticked.unwrap_or(0) {
                take.request_focus();
            }
            if take.has_focus() {
                ui.memory_mut(|m| m.set_focus_lock_filter(take.id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
                to = step.and_then(|by| i.checked_add_signed(by));
            }
            if take.clicked() {
                taken = Some(*rgb);
            }
            ids.push(take.id);
        }
    });
    if let Some(id) = to.and_then(|i| ids.get(i)) {
        ui.memory_mut(|m| m.request_focus(*id));
    }
    taken
}

/// A tick on a swatch painted `rgb`, black or white, whichever shows on it.
fn tick(ui: &Ui, rect: egui::Rect, [r, g, b]: [u8; 3]) {
    let light = 299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b) > 140_000;
    let at = |x: f32, y: f32| egui::pos2(rect.left() + x * rect.width(), rect.top() + y * rect.height());
    let line = vec![at(0.24, 0.52), at(0.43, 0.72), at(0.78, 0.3)];
    ui.painter().add(egui::Shape::line(line, egui::Stroke::new(3.0, if light { Color32::BLACK } else { Color32::WHITE })));
}

/// What a colour is called.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Called {
    /// One of the map's.
    Map(String),
    /// One of yours or of the balanced colours.
    Named(String),
    /// Any other.
    Own,
}

impl Called {
    /// What is said once `what` is painted in it.
    pub(super) fn said(&self, what: &str) -> String {
        match self {
            Called::Map(name) => trf("{what} now has the map's colour {colour}.", &[("what", what), ("colour", name)]),
            Called::Named(name) => trf("{what} is now {colour}.", &[("what", what), ("colour", name)]),
            Called::Own => trf("{what} now has a colour of its own.", &[("what", what)]),
        }
    }
}

/// Colours to take, by name, in groups with a title each.
pub(super) type Groups = Vec<(&'static str, Vec<(String, [u8; 3])>)>;

/// What the picker did this frame.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Picked {
    /// Still open.
    Open,
    /// Done or Enter: the colour is kept.
    Done,
    /// Cancel: the old colour is back.
    Cancel,
}

impl Editor {
    /// The colours there are to take: the map's own, those kept with it, and the balanced colours.
    pub(super) fn colour_groups(&self) -> Groups {
        let mut map: Vec<(String, [u8; 3])> = Vec::new();
        if let (Some(kind), Some(look)) = (self.kind(), self.session.look()) {
            for c in fantasymapcraft_derive::map_colours(self.session.packs(), look, &self.map_changes()) {
                if let Some(Colour([r, g, b, u8::MAX])) = c.shown().filter(|_| super::palette::is_the_maps(c.role))
                    && !map.iter().any(|(_, rgb)| *rgb == [r, g, b])
                {
                    map.push((super::palette::name(c.role, kind), [r, g, b]));
                }
            }
        }
        let yours = self.own_colours().into_iter().map(|c| (c.name.clone(), c.rgb)).collect();
        let balanced = fantasymapcraft_derive::BALANCED_MIX.iter().map(|(n, rgb)| (tr(n).to_owned(), *rgb)).collect();
        vec![(tr("The map's colours"), map), (tr("Your colours"), yours), (tr("Balanced colours"), balanced)]
    }

    /// What `c` is called.
    pub(super) fn called(&self, c: Colour) -> Called {
        let groups = self.colour_groups();
        let found = groups.iter().enumerate().find_map(|(g, (_, list))| {
            let (name, _) = list.iter().find(|(_, [r, g, b])| c.0 == [*r, *g, *b, u8::MAX])?;
            Some(if g == 0 { Called::Map(name.clone()) } else { Called::Named(name.clone()) })
        });
        found.unwrap_or(Called::Own)
    }

    /// What the part of the road, river or symbol `id`, which paints `all`, that `role` paints is called.
    fn part_of(&self, id: ObjectId, role: &SymbolRole, all: &[SymbolRole]) -> String {
        let Some(map) = self.session.view().0 else { return role_name(role.role) };
        match map.object(id).map(|o| o.payload()) {
            Some(Payload::Instance { choice, .. }) => {
                let slot = fantasymapcraft_tools::symbol::slot_of_choice(self.session.packs(), choice);
                slot.map_or_else(|_| role_name(role.role), |slot| super::parts::part_name(slot.as_str(), role, all))
            }
            _ => line_role_name(role.role),
        }
    }

    /// The colour roles of the placed symbol, road or river `id` as it is drawn, or `None` for anything else (or
    /// a symbol whose pack is not loaded).
    pub(crate) fn symbol_colours(&self, id: ObjectId) -> Option<Vec<SymbolRole>> {
        let map = self.session.view().0?;
        let object = map.object(id)?;
        let look = self.session.look()?;
        if is_line(map, id) {
            return fantasymapcraft_derive::line_roles(look, map, id);
        }
        let Payload::Instance { choice, placement, .. } = object.payload() else { return None };
        if placement.tombstone {
            return None;
        }
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        fantasymapcraft_derive::symbol_roles(self.session.packs(), look, Some(map), choice, &object.content().style, &mut work).ok().flatten()
    }

    /// What painting `role` of `choice`, whose own colours are `style`, in `to` makes of its shaded side
    /// ([`fantasymapcraft_derive::shaded_sides`]).
    pub(crate) fn shaded_sides(
        &self,
        choice: &fantasymapcraft_doc::SymbolChoice,
        style: &fantasymapcraft_doc::StyleOverrides,
        role: Role,
        to: Option<Colour>,
    ) -> Vec<(Role, Option<Colour>)> {
        let Some(look) = self.session.look() else { return Vec::new() };
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let map = self.session.view().0;
        fantasymapcraft_derive::shaded_sides(self.session.packs(), look, map, (choice, style), (role, to), &mut work).unwrap_or_default()
    }

    /// Reloads the typed hex values from the selection (when no field has the keyboard).
    pub(crate) fn load_colours(&mut self, ids: &[ObjectId]) {
        self.props.colours = self.colour_rows(ids).iter().map(|r| (r.role, r.text())).collect();
    }

    /// The colour roles of the placed symbols `ids`, in the mode's order: those any of them paints.
    /// None past what one command takes. Worked out once for a selection and view, not every frame.
    fn colour_rows(&mut self, ids: &[ObjectId]) -> Arc<[RoleRow]> {
        let view = self.session.view().1;
        if let Some(known) = self.props.rows.as_ref().filter(|r| r.view == view && r.ids == ids) {
            return Arc::clone(&known.rows);
        }
        let mut rows: Vec<RoleRow> = Vec::new();
        for id in ids.iter().filter(|_| ids.len() <= MAX_COLOURED) {
            let object = self.session.view().0.and_then(|map| map.object(*id).filter(|o| fantasymapcraft_tools::scatter::wears_its_mix(map, o)));
            let mixed = object.is_some();
            let all = self.symbol_colours(*id).unwrap_or_default();
            for r in &all {
                let part = self.part_of(*id, r, &all);
                let i = rows.iter().position(|row| row.role == r.role).unwrap_or_else(|| {
                    rows.push(RoleRow { role: r.role, name: String::new(), symbols: Vec::new(), own: 0, look: 0, mix: 0 });
                    rows.len() - 1
                });
                if let Some(row) = rows.get_mut(i) {
                    if !row.name.split(", ").any(|n| n == part) {
                        row.name = if row.name.is_empty() { part } else { format!("{}, {part}", row.name) };
                    }
                    row.symbols.push((*id, shown(r)));
                    row.own += usize::from(r.own.is_some());
                    row.look += usize::from(r.look.is_some());
                    row.mix += usize::from(mixed && r.own.is_some());
                }
            }
        }
        if let Some(look) = self.session.look() {
            // Those of symbols first, then those of roads and rivers alone.
            let map = self.session.view().0;
            let of_lines = |row: &RoleRow| map.is_some_and(|m| row.symbols.iter().all(|(id, _)| is_line(m, *id)));
            // Among symbols what the thing is made of first, then its outline, and its shadow last.
            let last = |row: &RoleRow| [tr("Shading"), tr("Outline"), tr("Shadow")].iter().position(|name| row.name.starts_with(name)).map_or(0, |i| i + 1);
            rows.sort_by_key(|row| (of_lines(row), last(row), look.mode.roles().iter().position(|r| *r == row.role)));
        }
        let rows: Arc<[RoleRow]> = rows.into();
        self.props.rows = Some(RowsOf { ids: ids.to_vec(), view, rows: Arc::clone(&rows) });
        rows
    }

    /// A colour begun for `role` of the symbols `selected`, on `colour`.
    fn colouring(&self, selected: Vec<ObjectId>, row: &RoleRow, colour: Colour, typed: bool) -> Colouring {
        let (objects, had): (Vec<ObjectId>, _) = row.symbols.iter().copied().unzip();
        let (map, view) = self.session.view();
        let lines = map.is_some_and(|m| objects.iter().any(|id| is_line(m, *id)));
        Colouring { selected, objects, role: row.role, had, colour, chosen: typed, asked: false, typed, lines, view }
    }

    /// Takes the colour typed for `role`, for the symbols the text was taken from: shown on the map
    /// once it is a whole colour, and not the one they all have.
    fn type_colour(&mut self, role: Role, text: &str) {
        // A picker still open is left for the field.
        if self.props.colouring.as_ref().is_some_and(|c| !c.typed) {
            self.settle_drafts();
        }
        self.props.colouring = None;
        let selected = self.colour_targets();
        let rows = self.colour_rows(&selected);
        let Some(row) = rows.iter().find(|r| r.role == role) else { return };
        if let Some(colour) = parse(text).filter(|c| Some(*c) != row.shown()) {
            self.props.colouring = Some(self.colouring(selected, row, colour, true));
        }
    }

    /// The field of `role` was let go, its text taken already ([`Self::type_colour`]): text that is
    /// not a colour is put back, and said.
    pub(crate) fn put_back_bad_colour(&mut self, role: Role) {
        let ids = self.colour_targets();
        let Some(text) = self.props.colours.iter().find(|(r, _)| *r == role).map(|(_, t)| t.trim().to_owned()) else { return };
        let rows = self.colour_rows(&ids);
        let Some(row) = rows.iter().find(|r| r.role == role) else { return };
        if parse(&text).is_none() && text != row.text() {
            self.load_colours(&ids);
            self.warn(tr("A colour is written #rrggbb, such as #8a5a2b; it was put back."));
        }
    }

    /// A slider per channel (arrow keys move them); whether Enter was pressed on one.
    pub(super) fn sliders(&mut self, ui: &mut Ui, c: &mut Colour) -> bool {
        let mut done = false;
        let channels = [tr("Red"), tr("Green"), tr("Blue")];
        let font = egui::TextStyle::Body.resolve(ui.style());
        // The three sliders begin at one place, beside the longest word.
        let wide = channels.iter().map(|c| ui.painter().layout_no_wrap((*c).to_owned(), font.clone(), Color32::BLACK).size().x).fold(0.0, f32::max);
        for (i, channel) in channels.into_iter().enumerate() {
            ui.horizontal(|ui| {
                let at = ui.cursor().left();
                let label = ui.label(channel);
                ui.add_space((at + wide - label.rect.right()).max(0.0));
                if let Some(v) = c.0.get_mut(i) {
                    let edge = Tokens::get(ui.ctx()).field_border;
                    let slider = ui.scope(|ui| {
                        // A rail from the theme's token, 3:1 against the sheet (rule 21), as the other sliders'.
                        ui.visuals_mut().widgets.inactive.bg_fill = edge;
                        ui.add(egui::Slider::new(v, 0..=u8::MAX))
                    });
                    let slider = slider.inner.labelled_by(label.id);
                    ui.ctx().accesskit_node_builder(slider.id, |n| n.set_value(v.to_string()));
                    if i == 0 && std::mem::take(&mut self.props.focus_picker) {
                        slider.request_focus();
                    }
                    if slider.has_focus() {
                        // The slider keeps the keyboard on Escape, so the section sees it.
                        ui.memory_mut(|m| {
                            m.set_focus_lock_filter(slider.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: true, tab: false })
                        });
                        done |= ui.input(|k| k.key_pressed(egui::Key::Enter));
                    }
                }
            });
        }
        done
    }

    /// The colour `c` as made, shown and in words: a picture called by `name`, no control.
    pub(super) fn made_colour(ui: &mut Ui, t: &Tokens, name: &str, c: Colour) {
        let made = trf("{role}: {colour}", &[("role", name), ("colour", &hex(c))]);
        let side = ui.spacing().interact_size.y;
        let (rect, preview) = ui.allocate_exact_size(egui::vec2(side * 1.5, side), egui::Sense::hover());
        let fill = Color32::from_rgba_unmultiplied(c.0[0], c.0[1], c.0[2], c.0[3]);
        ui.painter().rect(rect, t.radius, fill, egui::Stroke::new(1.0, t.field_border), egui::StrokeKind::Inside);
        preview.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &made));
        ui.label(hex(c));
    }

    /// "Save to my colours": keeps `c` among yours, under `name` or one like it.
    pub(super) fn save_colour_button(&mut self, ui: &mut Ui, name: &str, c: Colour) {
        let save = ui.button(tr("Save to my colours"));
        ui.ctx().accesskit_node_builder(save.id, |n| n.set_label(trf("Save to my colours: {colour}", &[("colour", &hex(c))])));
        if save.clicked() {
            self.keep_new(name, Colour([c.0[0], c.0[1], c.0[2], u8::MAX]));
        }
    }

    /// The sliders, the colour they make, Done, Cancel and "Save to my colours" under `name`.
    fn channels(&mut self, ui: &mut Ui, t: &Tokens, name: &str, c: &mut Colour) -> Picked {
        let mut out = if self.sliders(ui, c) { Picked::Done } else { Picked::Open };
        ui.horizontal_wrapped(|ui| {
            Self::made_colour(ui, t, name, *c);
            for (button, does) in [(tr("Done"), Picked::Done), (tr("Cancel"), Picked::Cancel)] {
                if ui.button(button).clicked() {
                    out = does;
                }
            }
            self.save_colour_button(ui, name, *c);
        });
        out
    }

    /// The open picker of the role `name`: the colours kept with the map and the balanced colours to
    /// take at a click (#787), a slider per channel (arrow keys move them), the colour they make,
    /// Done, Cancel and Save to my colours. With what it did, where it is drawn and whether it has
    /// the keyboard; a swatch clicked sets [`PropsForm::took`](crate::app::PropsForm::took).
    pub(super) fn picker(&mut self, ui: &mut Ui, t: &Tokens, name: &str, c: &mut Colour, shows: bool) -> (Picked, egui::Rect, bool) {
        let mut out = Picked::Open;
        let yours = self.own_colours();
        let drawn = ui.indent(("colour-picker", name), |ui| {
            out = self.channels(ui, t, name, c);
            let how = if shows {
                tr("The map shows the colour as you change it. Done, Enter or a click elsewhere keeps it; Escape puts the old colour back.")
            } else {
                tr("The map shows the colour once it is kept: by Done, Enter or a click elsewhere. Escape puts the old colour back.")
            };
            ui.label(RichText::new(how).color(t.text_dim));
            // Yours and the mix, after the sliders so the keyboard reaches those first: one group,
            // the arrow keys moving along it.
            let mixes =
                yours.iter().map(|o| (o.name.clone(), o.rgb)).chain(fantasymapcraft_derive::BALANCED_MIX.iter().map(|(n, rgb)| (tr(n).to_owned(), *rgb)));
            let title = if yours.is_empty() { tr("Balanced colours") } else { tr("Your colours and balanced colours") };
            ui.label(RichText::new(title).color(t.text_dim));
            let list: Vec<(String, [u8; 3])> = mixes.collect();
            if let Some(rgb) = colour_strip(ui, t, title, &list, Some(*c), false) {
                c.0[..3].copy_from_slice(&rgb);
                self.props.took = true;
            }
        });
        // Any control of it, a slider's number being typed too.
        let rect = drawn.response.rect;
        let keyboard = ui.memory(|m| m.focused());
        let focused = keyboard.and_then(|id| ui.ctx().read_response(id)).is_some_and(|r| rect.contains_rect(r.rect));
        if focused {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        // After a slider is dragged, or its number typed, nothing has the keyboard.
        if out == Picked::Open && keyboard.is_none() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
            out = Picked::Done;
        }
        (out, rect, focused)
    }

    /// `object.restyle` for one role of the symbols, roads and rivers `ids`: their own colour `c`, or the look's (`None`).
    /// Whether it was admitted.
    pub(crate) fn restyle(&mut self, ids: &[ObjectId], role: Role, c: Option<Colour>) -> bool {
        let name = self.colour_rows(ids).iter().find(|r| r.role == role).map_or_else(|| role_name(role), |r| r.name.clone());
        // One symbol is called by its name, and by the part too where that is not the main one.
        let one = match ids {
            [id] => {
                let main = self.symbol_colours(*id).as_deref().and_then(fantasymapcraft_derive::main_role);
                let map = self.session.view().0.filter(|map| !is_line(map, *id));
                let called = map.and_then(|map| map.object(*id)).map(|o| fantasymapcraft_tools::object::resolved_name(o).into_owned());
                called.map(|symbol| if main == Some(role) { symbol } else { trf("{symbol}, {part}", &[("symbol", &symbol), ("part", &name)]) })
            }
            _ => None,
        };
        let one = one.unwrap_or_else(|| name.clone());
        let n = crate::i18n::integer(ids.len() as u64);
        let params = match c {
            Some(c) => json!({"role":role.as_str(),"colour":hex(c),"with_shade":true}),
            None => json!({"role":role.as_str(),"reset":true,"with_shade":true}),
        };
        let kept = self.edit_many("object.restyle", ids, &params);
        if kept {
            self.say_edit(match c.map(|c| self.called(c)) {
                Some(Called::Own) if ids.len() > 1 => trf("{part} now has a colour of its own in {n} selected objects.", &[("part", &name), ("n", &n)]),
                Some(Called::Map(colour) | Called::Named(colour)) if ids.len() > 1 => {
                    trf("{part} is now {colour} in {n} selected objects.", &[("part", &name), ("colour", &colour), ("n", &n)])
                }
                None if ids.len() > 1 => trf("{part} is back to the look's colour in {n} selected objects.", &[("part", &name), ("n", &n)]),
                Some(called) => called.said(&one),
                None => trf("{what} is back to the look's colour.", &[("what", &one)]),
            });
        }
        kept
    }

    /// The Colours section for `ids`, those of the selected objects that have colours ([`coloured`]; see the [module](self)
    /// docs), which are as many as `goes` says; `alone`: of one symbol of a fill, whose own are not the whole's. Whether a field
    /// of it has the keyboard, and which.
    pub(super) fn colours_section(&mut self, ui: &mut Ui, t: &Tokens, ids: &[ObjectId], (goes, title): (&form::For, &str)) -> Option<Field> {
        let map = self.session.view().0?;
        if ids.is_empty() {
            return None;
        }
        let editable = !ids.iter().any(|id| crate::canvas::points::is_object_locked(map, *id));
        let all = map.clone();
        let shown = form::section(ui, t, ("colours", title), form::Folds::Open, Some(goes), |ui| self.colour_controls(ui, t, ids, (&all, editable)));
        if shown.is_none() {
            // Folded away, no field of it takes the keyboard once it is opened again.
            (self.props.focus_colour, self.props.focus_picker) = (None, false);
        }
        shown.flatten()
    }

    fn colour_controls(&mut self, ui: &mut Ui, t: &Tokens, ids: &[ObjectId], (map, editable): (&Map, bool)) -> Option<Field> {
        if ids.len() > MAX_COLOURED {
            let why = trf("Colours can be changed for at most {n} objects at a time.", &[("n", &MAX_COLOURED.to_string())]);
            form::words(ui, t, &why);
            return None;
        }
        let one = ids.len() == 1;
        let rows = self.colour_rows(ids);
        if !editable {
            let why =
                if one { tr("This is locked: unlock it to change its colours.") } else { tr("Some of these are locked: unlock them to change their colours.") };
            form::words(ui, t, why);
        }
        // Escape is the picker's wherever the keyboard is: the canvas would clear the selection by it.
        if self.props.colouring.as_ref().is_some_and(|c| !c.typed) && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.drop_drafts();
            self.say(tr("The old colour is back."));
        }
        let mut editing = None;
        let mut reset_role = None;
        let mut opened = None;
        ui.add_enabled_ui(editable, |ui| {
            for role in rows.iter() {
                let name = role.name.clone();
                let state = role.state(ids.len(), map);
                let state = state.as_str();
                let picking = self.props.colouring.clone().filter(|c| !c.typed && c.selected == ids && c.role == role.role);
                let picked = picking.as_ref().filter(|p| p.chosen).map(|p| p.colour);
                let mut typing = false;
                let whose = role.whose();
                let count = (role.symbols.len() < ids.len()).then(|| role.on(map));
                let line = form::Row { label: &name, how: (whose == Whose::Mixed).then(|| tr("mixed")), told: count.as_deref(), ..form::Row::default() };
                let own_controls = form::row(ui, t, line, |ui, _| {
                    let line = ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = form::NEAR;
                        // The colour picker: a swatch that opens the picker below the row.
                        let picker_name = trf("{role}: pick a colour", &[("role", &name)]);
                        let swatch = swatch(ui, t, picked.or(role.shown()), &picker_name, state, picking.is_some());
                        if swatch.clicked() {
                            opened = Some((role.role, picking.is_none()));
                        }
                        // The hex value, typed.
                        if let Some(slot) = self.props.colours.iter_mut().find(|(r, _)| *r == role.role) {
                            let field = form::hex_field(ui, &mut slot.1, whose == Whose::Mixed);
                            let about = if one {
                                trf("{state}. Type #rrggbb; Enter gives it this colour, Escape puts it back.", &[("state", state)])
                            } else {
                                trf("{state}. Type #rrggbb; Enter gives them this colour, Escape puts theirs back.", &[("state", state)])
                            };
                            ui.ctx().accesskit_node_builder(field.id, |n| {
                                n.set_label(name.as_str());
                                n.set_description(about);
                            });
                            if self.props.focus_colour == Some(role.role) {
                                self.props.focus_colour = None;
                                field.request_focus();
                            }
                            if field.has_focus() {
                                self.canvas.region_focus = Some(Focus::SheetStart);
                                editing = Some(Field::Colour(role.role));
                            }
                            let typed = field.changed().then(|| slot.1.clone());
                            if let Some(text) = typed {
                                typing = true;
                                self.type_colour(role.role, &text);
                            }
                            if field.lost_focus() {
                                let (enter, escape) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
                                if escape {
                                    self.props.colouring = None;
                                    self.load_colours(ids);
                                } else {
                                    self.put_back_bad_colour(role.role);
                                    self.leave_drafts(ui.ctx());
                                }
                                if enter {
                                    // The keyboard stays on the field, so Tab goes on through the row.
                                    self.props.focus_colour = Some(role.role);
                                }
                            }
                        }
                        // Where it is the look's already, that stands in the button's place.
                        if role.own == 0 && picking.is_none() {
                            return ([swatch.rect, egui::Rect::NOTHING], form::beside(ui, t, whose.shown()));
                        }
                        let reset = ui.button(tr("Reset")).on_hover_text(tr("The look's colour again"));
                        ui.ctx().accesskit_node_builder(reset.id, |n| n.set_label(trf("Reset to the look: {role}", &[("role", &name)])));
                        if reset.has_focus() {
                            self.canvas.region_focus = Some(Focus::SheetStart);
                        }
                        if reset.clicked() {
                            reset_role = Some(role);
                            if reset.has_focus() {
                                self.props.focus_colour = Some(role.role);
                            }
                        }
                        ([swatch.rect, reset.rect], whose.shown().filter(|_| whose == Whose::Mix))
                    });
                    let (rects, under) = line.inner;
                    // What it is on, where that is not all, and whose it is where that had no room beside it.
                    let under: Vec<&str> = count.as_deref().into_iter().chain(under).collect();
                    if !under.is_empty() {
                        form::note_under(ui, t, &under.join(" · "));
                    }
                    rects
                });
                // Not when the field has just taken over from it ([`Self::type_colour`]).
                if let Some(mut p) = picking.filter(|_| !typing) {
                    let (was, shows) = (p.colour, p.shows());
                    self.props.took = false;
                    let (did, rect, focused) = self.picker(ui, t, &name, &mut p.colour, shows);
                    // A swatch clicked is chosen also where it is the colour the look gives now.
                    p.asked |= self.props.took && role.own < role.symbols.len();
                    p.chosen |= p.asked || p.colour != was;
                    if let Some(slot) = self.props.colours.iter_mut().find(|(r, _)| *r == role.role) {
                        slot.1 = if p.chosen { hex(p.colour) } else { role.text() };
                    }
                    self.props.colouring = Some(p);
                    // Left by a press outside it (the row's swatch and reset see to it themselves),
                    // or by the keyboard going to another control.
                    let pressed = ui.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None });
                    let outside = pressed.is_some_and(|at| !rect.contains(at) && !own_controls.iter().any(|r| r.contains(at)));
                    let moved = std::mem::replace(&mut self.props.picker_focused, focused) && !focused && ui.memory(|m| m.focused().is_some());
                    match did {
                        Picked::Done => {
                            self.settle_drafts();
                            self.props.focus_colour = Some(role.role);
                        }
                        Picked::Cancel => {
                            self.drop_drafts();
                        }
                        Picked::Open if outside || moved => self.leave_drafts(ui.ctx()),
                        Picked::Open => {}
                    }
                }
            }
            let any_own = rows.iter().any(|r| r.own > 0);
            let all = form::row(ui, t, "", |ui, _| ui.add_enabled(any_own, egui::Button::new(tr("Reset all to the look"))));
            if all.clicked() && self.edit_many("object.restyle", ids, &json!({"reset":true})) {
                if all.has_focus() {
                    self.props.focus_colour = rows.first().map(|r| r.role);
                }
                self.say_edit(if one {
                    tr("Every colour of it is back to the look's.").to_owned()
                } else {
                    trf("Every colour of {n} selected objects is back to the look's.", &[("n", &crate::i18n::integer(ids.len() as u64))])
                });
            }
        });
        if let Some(row) = reset_role {
            // The row's own picker is dropped with it: the look's colour is what is wanted.
            self.drop_drafts();
            if row.own > 0 {
                let has: Vec<ObjectId> = row.symbols.iter().map(|s| s.0).collect();
                self.restyle(&has, row.role, None);
            }
        }
        if let Some((role, open)) = opened {
            // Another picker closes as any control left does; a swatch pressed again closes its own.
            self.settle_drafts();
            if open {
                // Read now: a colour typed and not left yet was kept just above.
                let rows = self.colour_rows(ids);
                if let Some(row) = rows.iter().find(|r| r.role == role) {
                    let from = row.symbols.iter().find_map(|s| s.1).unwrap_or(Colour([0, 0, 0, u8::MAX]));
                    self.props.colouring = Some(self.colouring(ids.to_vec(), row, from, false));
                }
                self.props.focus_picker = true;
                self.props.picker_focused = false;
            }
        }
        editing
    }
}
