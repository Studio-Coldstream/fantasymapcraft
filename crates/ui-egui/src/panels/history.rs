//! The History sheet: committed, pending and undone steps, each with what it changed and who made it. Those made for one request of an
//! automation client are one line that opens to its steps: undone together, or from the last back, one at a time. The same thing done again
//! and again is one line with a count.
//!
//! A line chosen (a click, or Enter with the keyboard on it) shows what it is about on the map. The list is one stop of Tab; the arrows go
//! through it, Right opens a request and Left closes it. Its lines are worked out when History changes, not each frame, and only those of a
//! request that is open.

use std::collections::BTreeSet;
use std::rc::Rc;

use egui::{Id, Pos2, Rect, RichText, Sense, Stroke, Ui, UiBuilder, Vec2};
use fantasymapcraft_base::{Message, ObjectId, TxId};
use fantasymapcraft_engine::tools::history::UNDO_TO;
use fantasymapcraft_engine::{Caller, History, Step, TxState};
use serde_json::json;

use crate::app::step_told::{Steps, program};
use crate::app::{Editor, Focus, together};
use crate::i18n::{message, tr, trf};
use crate::theme::Tokens;

/// How high a line is, in points.
const ROW: f32 = 24.0;
/// The room above and below what a request's line says: its name, and below that who made it and how much it is.
const REQUEST: f32 = 3.0;
/// How far a request's steps are set in.
const INDENT: f32 = 18.0;

/// Who an origin is, for History (§4.4: automation is labelled as such).
fn origin(caller: Caller) -> &'static str {
    match caller {
        Caller::Ui => tr("You"),
        Caller::Cli => tr("Command line"),
        Caller::Mcp | Caller::Agent => tr("Automation"),
    }
}

/// What the sheet keeps from one frame to the next.
#[derive(Default)]
pub(crate) struct Listed {
    /// The requests that are open.
    open: BTreeSet<u64>,
    /// The line that is the list's stop of Tab.
    current: Option<Line>,
    lines: Option<(Seen, Rc<Vec<Row>>)>,
    /// What an undo and a redo take next, with what that was worked out from.
    takes: [Option<(Before, Option<Rc<Takes>>)>; 2],
}

/// What the lines were made from: History as it is, which requests are open and the language.
type Seen = (u64, BTreeSet<u64>, craft_i18n::Lang);

/// What an undo or a redo goes by: History as it is, the edit that waits last, a change not kept yet and the language.
type Before = (u64, Option<TxId>, bool, craft_i18n::Lang);

/// A line: the steps of a request made after each other, or those of a person that are told the same, each by the first of them. A request that
/// another came into is more than one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Line {
    Request(u64),
    Steps(u64),
}

struct Row {
    line: Line,
    /// What was done, or what a request asked for.
    text: String,
    /// Who did it and, for a request, how much of it is done.
    who: Option<String>,
    steps: Option<String>,
    /// It is undone, all of it.
    undone: bool,
    within: bool,
    /// For a request's line: which it is and whether it is open.
    open: Option<(u64, bool)>,
    /// What it is about, and what is said of that.
    about: Vec<ObjectId>,
    words: String,
    /// How many steps are told by it.
    times: u64,
    /// After the last line of a request that can be undone: how that is done.
    undo: Option<Undo>,
}

impl Row {
    /// The whole of it, read and shown on hover.
    fn whole(&self) -> String {
        [Some(&self.text), self.who.as_ref(), self.steps.as_ref()].into_iter().flatten().cloned().collect::<Vec<_>>().join(" · ")
    }
}

struct Undo {
    first: u64,
    title: String,
    /// Its steps that can be undone.
    steps: u64,
    /// The steps made after it.
    later: usize,
    /// Its last step, which can be undone alone where nothing was done after it.
    last: Option<String>,
}

/// What an undo or a redo takes, said before it is pressed.
pub(crate) struct Takes {
    /// How many steps of a request it takes, where one comes next.
    request: Option<u64>,
    pub(crate) said: String,
}

/// A step and whether it is done, not undone.
type Placed<'a> = (&'a Step, bool);

fn number(steps: u64) -> String {
    message(&Message::plural("{n} step", "{n} steps", steps))
}

/// The lines of `steps`, in order: the same words after each other are one line, by whom they were made and as far as all or none are undone.
/// The parts of one edit of a person are one step.
fn step_lines(told: &mut Steps, steps: &[Placed<'_>], within: bool, out: &mut Vec<Row>) {
    let from = out.len();
    for part in steps.chunk_by(|a, b| a.1 == b.1 && a.0.origin.request.is_none() && together(a.0, b.0)) {
        let of: Vec<&Step> = part.iter().map(|(s, _)| *s).collect();
        let Some((first, done)) = part.first().copied() else { continue };
        let it = told.told(&of);
        let who = (!within).then(|| origin(first.origin.caller).to_owned());
        let same = |r: &&mut Row| r.words == it.words && r.who == who && r.undone != done;
        if let Some(row) = out.get_mut(from..).and_then(<[Row]>::last_mut).filter(same) {
            row.times += 1;
            let times = message(&Message::plural("{n} time", "{n} times", row.times));
            row.text = trf("{step}, {times}", &[("step", &it.words), ("times", &times)]);
            let had: BTreeSet<ObjectId> = row.about.iter().copied().collect();
            row.about.extend(it.ids.iter().filter(|id| !had.contains(id)));
        } else {
            let (line, about, words) = (Line::Steps(first.command.get()), it.ids.clone(), it.words.clone());
            out.push(Row { line, text: words.clone(), who, steps: None, undone: !done, within, open: None, about, words, times: 1, undo: None });
        }
    }
}

/// The lines of `history`, oldest first, what is undone after what is done; a request is one, whose steps stand below it where it is in `open`.
fn lines(told: &mut Steps, history: &History, open: &BTreeSet<u64>, now: &str) -> Vec<Row> {
    let steps: Vec<Placed<'_>> = history.undo_steps().map(|s| (s, true)).chain(history.redo_steps().map(|s| (s, false))).collect();
    let (mut out, mut alone) = (Vec::new(), Vec::new());
    let mut later = steps.iter().filter(|(_, done)| *done).count();
    for group in steps.chunk_by(|a, b| a.0.origin.request.is_some() && together(a.0, b.0)) {
        let done = group.iter().filter(|(_, done)| *done).count();
        later = later.saturating_sub(done);
        let Some((first, _)) = group.first() else { continue };
        let Some(request) = &first.origin.request else {
            alone.extend_from_slice(group);
            continue;
        };
        step_lines(told, &std::mem::take(&mut alone), false, &mut out);
        let title = told.request_name(request, now);
        let shown = open.contains(&request.id);
        let all = number(group.len() as u64);
        let steps = if done == 0 || done == group.len() { all } else { trf("{n} of {steps}", &[("n", &crate::i18n::integer(done as u64)), ("steps", &all)]) };
        out.push(Row {
            line: Line::Request(first.command.get()),
            text: title.clone(),
            who: Some(program(request).to_owned()),
            steps: Some(steps),
            undone: done == 0,
            within: false,
            open: Some((request.id, shown)),
            about: Vec::new(),
            words: title.clone(),
            times: 1,
            undo: None,
        });
        let from = out.len();
        if shown {
            step_lines(told, group, true, &mut out);
        }
        let last = out.get(from..).and_then(|rows| rows.iter().rfind(|r| !r.undone)).filter(|_| later == 0).map(|row| match row.times {
            1 => row.words.clone(),
            n => trf("{step}, 1 of {n}", &[("step", &row.words), ("n", &crate::i18n::integer(n))]),
        });
        if done > 0
            && let Some(row) = out.last_mut()
        {
            row.undo = Some(Undo { first: first.command.get(), title, steps: done as u64, later, last });
        }
    }
    step_lines(told, &alone, false, &mut out);
    out
}

impl Editor {
    fn history_rows(&mut self) -> Rc<Vec<Row>> {
        let seen: Seen = (self.session.history().version(), self.listed.open.clone(), crate::i18n::lang());
        if let Some((was, rows)) = &self.listed.lines
            && *was == seen
        {
            return Rc::clone(rows);
        }
        let now = self.time_now();
        self.told_steps.forget(self.session.history());
        let rows = Rc::new(lines(&mut self.told_steps, self.session.history(), &self.listed.open, &now));
        self.listed.lines = Some((seen, Rc::clone(&rows)));
        rows
    }

    /// What an undo takes, or a `redo`, as it would be if it were pressed now; none where there is nothing.
    pub(crate) fn takes_next(&mut self, redo: bool) -> Option<Rc<Takes>> {
        let before: Before = (self.session.history().version(), self.pending.last().map(|p| p.tx), !redo && self.drafts_change(), crate::i18n::lang());
        if let Some(Some((was, takes))) = self.listed.takes.get(usize::from(redo))
            && *was == before
        {
            return takes.clone();
        }
        let takes = self.worked_out(redo).map(Rc::new);
        if let Some(kept) = self.listed.takes.get_mut(usize::from(redo)) {
            *kept = Some((before, takes.clone()));
        }
        takes
    }

    fn worked_out(&mut self, redo: bool) -> Option<Takes> {
        let alone = |said: String| Some(Takes { request: None, said });
        if !redo && self.drafts_change() {
            return alone(tr("Undo: the change shown on the map").to_owned());
        }
        if let Some(p) = self.pending.last() {
            return if redo { None } else { alone(trf("Undo: {step}", &[("step", tr(p.title))])) };
        }
        let now = self.time_now();
        let history = self.session.history();
        let (mut undo, mut again) = (history.undo_steps().rev(), history.redo_steps());
        let next: &mut dyn Iterator<Item = &Step> = if redo { &mut again } else { &mut undo };
        let first = next.next()?;
        let mut steps: Vec<&Step> = std::iter::once(first).chain(next.take_while(|s| together(first, s))).collect();
        if !redo {
            steps.reverse();
        }
        let n = steps.len() as u64;
        let request = first.origin.request.as_ref();
        if n > 1
            && let Some(asked) = request
        {
            let title = self.told_steps.request_name(asked, &now);
            let of = [("steps", number(n)), ("request", title)];
            let of = of.each_ref().map(|(name, value)| (*name, value.as_str()));
            let said = if redo {
                trf("Redo {steps} of “{request}”", &of)
            } else {
                trf("Undo {steps} of “{request}”. To take back only the last one, open the request in History.", &of)
            };
            return Some(Takes { request: Some(n), said });
        }
        let words = self.told_steps.told(&steps).words.clone();
        let said = if redo { trf("Redo: {step}", &[("step", &words)]) } else { trf("Undo: {step}", &[("step", &words)]) };
        Some(Takes { request: request.map(|_| n), said })
    }

    pub(super) fn history_sheet(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        self.sheet_header(ui, tr("History"));
        let [undo, redo] = [false, true].map(|redo| self.takes_next(redo));
        ui.horizontal(|ui| {
            // It says how much of a request goes with it.
            let label = undo.as_ref().and_then(|u| u.request).map_or_else(|| tr("Undo").to_owned(), undo_request_words);
            let r = ui.button(label);
            let r = self.keys.hint_of(r, "edit.undo", undo.as_ref().map(|u| u.said.as_str()));
            self.sheet_first(ui, &r);
            if r.clicked() {
                self.undo();
            }
            let r = ui.button(tr("Redo"));
            if self.keys.hint_of(r, "edit.redo", redo.as_ref().map(|r| r.said.as_str())).clicked() {
                self.redo();
            }
        });
        ui.add_space(6.0);
        let rows = self.history_rows();
        if rows.is_empty() && self.pending.is_empty() {
            ui.label(RichText::new(tr("Nothing to undo yet.")).color(t.text_dim));
        }
        if self.listed.current.is_none_or(|line| !rows.iter().any(|r| r.line == line)) {
            self.listed.current = rows.iter().rfind(|r| !r.undone).or(rows.first()).map(|r| r.line);
        }
        let (done, undone) = rows.split_at(rows.iter().position(|r| r.undone && !r.within).unwrap_or(rows.len()));
        self.history_list(ui, &t, done, &rows);
        for p in &self.pending {
            let state = match self.session.state(p.tx) {
                Some(TxState::Committing) => tr("committing"),
                Some(TxState::InDoubt) => tr("in doubt"),
                _ => tr("pending"),
            };
            let text = trf("{step} · {who} · {state}", &[("step", tr(p.title)), ("who", origin(p.caller)), ("state", state)]);
            let r = ui.label(RichText::new(&text).color(t.pending).italics());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ListItem, true, trf("{text}, not saved yet", &[("text", &text)])));
        }
        self.history_list(ui, &t, undone, &rows);
        ui.add_space(8.0);
        ui.label(RichText::new(tr("Click a step to see on the map what it changed. History lasts while the map is open.")).color(t.text_dim).small());
    }

    /// Draws `rows`, some of `all`, and does what is asked of them.
    fn history_list(&mut self, ui: &mut Ui, t: &Tokens, rows: &[Row], all: &[Row]) {
        if rows.is_empty() {
            return;
        }
        let id_of = |line: Line| Id::unique("history").with(line);
        let (mut chosen, mut to, mut undo): (Option<&Row>, Option<Line>, Option<Ask>) = (None, None, None);
        ui.scope_builder(UiBuilder::new().id_salt(("history", rows.first().is_some_and(|r| !r.undone))), |ui| {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                n.set_role(egui::Role::Tree);
                n.set_label(if rows.first().is_some_and(|r| !r.undone) { tr("Steps that can be undone") } else { tr("Steps undone") });
            });
            ui.spacing_mut().item_spacing.y = 0.0;
            for row in rows {
                let current = self.listed.current == Some(row.line);
                let drawn = Drawn::of(ui, t, row);
                let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), drawn.high(row)), Sense::hover());
                let mut sense = Sense::CLICK;
                if current {
                    sense |= Sense::FOCUSABLE;
                }
                let r = ui.interact(rect, id_of(row.line), sense);
                let whole = row.whole();
                let said = if row.undone { trf("{step} · undone", &[("step", &whole)]) } else { trf("{text}, committed", &[("text", &whole)]) };
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TreeItem, true, &said));
                ui.ctx().accesskit_node_builder(r.id, |n| {
                    n.set_level(if row.within { 2 } else { 1 });
                    if let Some((_, open)) = row.open {
                        n.set_expanded(open);
                    }
                });
                if r.clicked() {
                    (chosen, to) = (Some(row), Some(row.line));
                }
                if r.has_focus() {
                    self.canvas.region_focus = Some(Focus::SheetStart);
                    let filter = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
                    ui.memory_mut(|m| m.set_focus_lock_filter(r.id, filter));
                    let pressed = |key| ui.input(|i| i.modifiers.is_none() && i.key_pressed(key));
                    let at = all.iter().position(|o| o.line == row.line).unwrap_or(0);
                    let go = [
                        (egui::Key::ArrowUp, at.saturating_sub(1)),
                        (egui::Key::ArrowDown, at + 1),
                        (egui::Key::Home, 0),
                        (egui::Key::End, all.len().saturating_sub(1)),
                    ];
                    if let Some(next) = go.into_iter().find(|(key, _)| pressed(*key)).and_then(|(_, i)| all.get(i)) {
                        to = Some(next.line);
                    }
                    if pressed(egui::Key::ArrowRight) && row.open.is_some_and(|o| !o.1) || pressed(egui::Key::ArrowLeft) && row.open.is_some_and(|o| o.1) {
                        chosen = Some(row);
                    }
                    if pressed(egui::Key::ArrowLeft) && row.within {
                        to = all.get(..at).and_then(|before| before.iter().rfind(|r| r.open.is_some())).map(|r| r.line);
                    }
                }
                if ui.is_rect_visible(rect) {
                    paint(ui, t, row, &drawn, rect, &r, current);
                }
                r.on_hover_text(whole);
                if let Some(it) = &row.undo {
                    let asked = self.undo_request(ui, t, it);
                    undo = undo.take().or(asked);
                }
            }
        });
        if let Some(line) = to {
            self.listed.current = Some(line);
            ui.memory_mut(|m| m.request_focus(id_of(line)));
            if let Some(r) = ui.ctx().read_response(id_of(line)) {
                ui.scroll_to_rect(r.rect, None);
            }
        }
        if let Some(row) = chosen {
            match row.open {
                Some((id, true)) => {
                    self.listed.open.remove(&id);
                }
                Some((id, false)) => {
                    self.listed.open.insert(id);
                }
                None => self.show_told(&row.words, &row.about),
            }
        }
        match undo {
            Some(Ask::Whole(first)) => self.run(UNDO_TO, json!({ "command": first })),
            Some(Ask::Last) => self.undo_last_step(),
            None => {}
        }
    }

    /// What takes a request back, below it: the whole of it, with what was done after it, which may rest on it; or its last step.
    fn undo_request(&self, ui: &mut Ui, t: &Tokens, it: &Undo) -> Option<Ask> {
        let mut asked = None;
        ui.add_space(2.0);
        let label = if it.later == 0 { undo_request_words(it.steps) } else { tr("Undo back to before this request").to_owned() };
        let ready = self.pending.is_empty();
        ui.push_id(("undo request", it.first), |ui| {
            let mut button = |label: &str, ask: Ask| {
                ui.horizontal(|ui| {
                    ui.add_space(INDENT);
                    let r = ui.add_enabled(ready, egui::Button::new(label).wrap_mode(egui::TextWrapMode::Truncate));
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ready, format!("{label}: {}", it.title)));
                    if r.on_hover_text(label).clicked() {
                        asked = Some(ask);
                    }
                });
                ui.add_space(4.0);
            };
            if let Some(last) = &it.last
                && it.steps > 1
            {
                button(&trf("Undo last step: {step}", &[("step", last)]), Ask::Last);
            }
            button(&label, Ask::Whole(it.first));
            if it.later > 0 {
                let also = message(&Message::plural("Also undoes {n} later step.", "Also undoes {n} later steps.", it.later as u64));
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(INDENT);
                    ui.label(RichText::new(also).color(t.text_dim));
                });
            }
        });
        asked
    }
}

/// What takes a request back that comes next: how much of it there is to take.
fn undo_request_words(steps: u64) -> String {
    trf("Undo request ({steps})", &[("steps", &number(steps))])
}

enum Ask {
    Whole(u64),
    Last,
}

/// The words of a line as they are drawn: a step's cut short to the row, the whole on hover; a request's name, and below it who made it and how much
/// it is, in as many lines as they need.
struct Drawn {
    left: f32,
    name: std::sync::Arc<egui::Galley>,
    under: Option<std::sync::Arc<egui::Galley>>,
}

impl Drawn {
    fn of(ui: &Ui, t: &Tokens, row: &Row) -> Drawn {
        let ink = if row.undone { t.text_dim } else { t.text };
        let left = if row.within { INDENT + 6.0 } else { 4.0 } + if row.open.is_some() { INDENT - 2.0 } else { 0.0 };
        let room = (ui.available_width() - left - 4.0).max(0.0);
        let struck = |text: RichText| if row.undone { text.strikethrough() } else { text };
        let galley = |text: RichText, wrap| egui::WidgetText::from(text).into_galley(ui, Some(wrap), room, egui::TextStyle::Body);
        if row.open.is_none() {
            return Drawn { left, name: galley(struck(RichText::new(row.whole()).color(ink)), egui::TextWrapMode::Truncate), under: None };
        }
        let mut under = [row.who.as_deref(), row.steps.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        if row.undone {
            under = trf("{step} · undone", &[("step", &under)]);
        }
        Drawn {
            left,
            name: galley(struck(RichText::new(&row.text).color(ink).strong()), egui::TextWrapMode::Wrap),
            under: Some(galley(RichText::new(under).color(t.text_dim).small(), egui::TextWrapMode::Wrap)),
        }
    }

    fn high(&self, row: &Row) -> f32 {
        let words = self.name.size().y + self.under.as_ref().map_or(0.0, |u| u.size().y);
        if row.open.is_some() { words + 2.0 * REQUEST } else { ROW }
    }
}

/// Paints a line; a request's with its arrow.
fn paint(ui: &Ui, t: &Tokens, row: &Row, drawn: &Drawn, rect: Rect, r: &egui::Response, current: bool) {
    let p = ui.painter();
    if r.hovered() || current && r.has_focus() {
        p.rect_filled(rect, 2.0, t.hover);
    }
    if r.has_focus() {
        p.rect_stroke(rect.shrink(1.0), 2.0, Stroke::new(2.0, t.marker), egui::StrokeKind::Inside);
    }
    let ink = if row.undone { t.text_dim } else { t.text };
    let left = rect.left() + drawn.left;
    let name = drawn.name.size().y;
    let Some(under) = &drawn.under else {
        p.galley(Pos2::new(left, rect.center().y - name / 2.0), drawn.name.clone(), ink);
        return;
    };
    let top = rect.top() + REQUEST;
    // Beside the first line of the name.
    let first = drawn.name.rows.first().map_or(name, |r| r.height());
    super::layers::chevron(p, Pos2::new(rect.left() + 10.0, top + first / 2.0), row.open.is_some_and(|o| o.1), ink);
    p.galley(Pos2::new(left, top), drawn.name.clone(), ink);
    p.galley(Pos2::new(left, top + name), under.clone(), t.text_dim);
}
