//! The Label tool (D166 J7b, R5 V7 lean): on the Names layer, or a Battle map's Notes, a click on
//! the map (or Space at the keyboard cursor) opens a text field there, which takes the keyboard;
//! Enter adds what was typed as a label through `label.add` (one undo step), Escape closes the
//! field and adds nothing. A drag draws the line the name follows instead (by keyboard, Enter puts
//! points of it at the cursor and Space ends it there); the field then opens at its middle. Leaving the field another way (Tab, a click elsewhere) adds what was
//! typed, as Properties' name field does, and nothing when nothing was. A name `label.add` refuses
//! stays in its field, which takes the keyboard back, with the warning that says why; letting the
//! tool go stops the switch until the draft is corrected or explicitly discarded. A selected label's text is
//! changed in Properties (`label.edit`) and a drag from it moves the selection (`object.move`). Find room
//! moves the selected names that cover something, or every one with none selected, to where they cover
//! less (`label.arrange`, D203), and keeps the tool in hand. On a City map a click on a street names the
//! street: the name runs along it (`along`), unless "Follow streets" on the bar is off. Every change is a registered command (rule 14).

use egui::{RichText, Ui};
use fantasymapcraft_base::Mu;
use fantasymapcraft_base::ObjectId;
use fantasymapcraft_doc::{Align, CoreKind, Payload};
use fantasymapcraft_geom::GridPoint;
use serde_json::json;

use super::{Editor, Focus};
use crate::i18n::{tr, tr_text, trf, trn};
use crate::panels::form;
use crate::panels::own_colour::{Row, Whose};
use crate::panels::properties::{HALOS, choice_picker, outline_of_style};
use crate::theme::Tokens;

/// The Label tool in hand.
#[derive(Debug, Default)]
pub(crate) struct Labeling {
    /// The label being typed, if a place for one was chosen.
    pub(crate) draft: Option<Draft>,
    /// The text style new labels take, by id; the first the look gives while `None`.
    pub(crate) style: Option<String>,
    /// The outline new labels take, by [`HALOS`]' name; the look's while `None`.
    outline: Option<&'static str>,
    /// The colour of its own that outline has.
    outline_colour: Option<fantasymapcraft_pack::Colour>,
    /// The street under the pointer or the keyboard cursor, that a name put there would run along; with what it was worked out from.
    over: Option<ObjectId>,
    over_of: Option<([f64; 2], fantasymapcraft_derive::ViewId)>,
    /// Where the bar's style choice was last drawn: a press there leaves the name being typed.
    style_choice: Option<egui::Rect>,
    /// Where its outline choice was, and that choice's list while it is open, likewise.
    outline_choice: [Option<egui::Rect>; 2],
    /// Where both are in Properties, while its settings are shown there, likewise.
    in_panel: [Option<egui::Rect>; 2],
    /// The bar and Properties size controls belong to the draft, like its style controls.
    pub(super) size_controls: [Option<(egui::Id, egui::Rect)>; 2],
    /// Why the name being typed could not be shown on the map, once that was said: not said again at every letter.
    pub(crate) unseen: Option<String>,
    /// The points of the next label's line put down by keyboard, in map units.
    pub(crate) line: Vec<[f64; 2]>,
}

/// A label being typed: where it goes (map units) and its text so far.
#[derive(Debug)]
pub(crate) struct Draft {
    /// It was refused before it was known whether it can be shown: that it cannot is not said then, over why it was refused.
    pub(crate) refused: bool,
    /// Its place: on its line, about the middle, when it has one.
    pub(crate) at: [f64; 2],
    /// The line it follows; empty for a label at a point.
    line: Vec<[f64; 2]>,
    /// The street it runs along.
    street: Option<ObjectId>,
    pub(crate) text: String,
    /// The field takes the keyboard on its next frame.
    focus: bool,
    /// The field had the keyboard on the last frame.
    typing: bool,
    /// How far under its place the field stands, in points: under the lowest of what was typed there.
    under: f32,
}

/// The style a street's name takes when none is chosen, in a look that has it.
const STREET_STYLE: &str = "names.small";

/// The point half way along the line through `points` (its first when it has no length).
fn middle(points: &[[f64; 2]]) -> [f64; 2] {
    let length = |a: &[f64; 2], b: &[f64; 2]| ((b[0] - a[0]) * (b[0] - a[0]) + (b[1] - a[1]) * (b[1] - a[1])).sqrt();
    let mut left = points.windows(2).map(|w| length(&w[0], &w[1])).sum::<f64>() / 2.0;
    for w in points.windows(2) {
        let piece = length(&w[0], &w[1]);
        if piece > 0.0 && left <= piece {
            let t = left / piece;
            return [w[0][0] + t * (w[1][0] - w[0][0]), w[0][1] + t * (w[1][1] - w[0][1])];
        }
        left -= piece;
    }
    points.first().copied().unwrap_or_default()
}

/// How the text field was left this frame.
enum Left {
    /// Enter: the label is added.
    Enter,
    /// Escape: nothing is added.
    Escape,
    /// Another way (Tab, a click elsewhere): what was typed is added.
    Away,
}

impl Editor {
    /// The Names core layer of the open map's kind; a Battle map's Notes.
    fn names_core(&self) -> Option<CoreKind> {
        match self.kind()? {
            fantasymapcraft_doc::MapKind::World => Some(CoreKind::WorldNames),
            fantasymapcraft_doc::MapKind::City => Some(CoreKind::CityNames),
            fantasymapcraft_doc::MapKind::Battle => Some(CoreKind::BattleNotes),
        }
    }

    /// Whether labels here are a Battle map's notes and room numbers, not names.
    pub(crate) fn writes_notes(&self) -> bool {
        self.names_core() == Some(CoreKind::BattleNotes)
    }

    /// Numbers the rooms that have no number, in one undo step (`battle.number_rooms`), and says how it went. A note
    /// being typed is added first.
    pub(crate) fn number_rooms(&mut self) {
        if self.labeling.as_ref().is_some_and(|l| l.draft.is_some()) && !self.commit_label_draft() {
            return;
        }
        if self.refused_there(CoreKind::BattleNotes, false) {
            return;
        }
        let mut params = json!({});
        self.name_worked(&mut params, CoreKind::BattleNotes);
        let Some(value) = self.edit("battle.number_rooms", params) else { return };
        let count = |key: &str| value.get(key).and_then(serde_json::Value::as_array).map_or(0, Vec::len);
        let numbered = trn("Numbered 1 room.", "Numbered {n} rooms.", count("numbered") as u64);
        self.say_edit(numbered);
    }

    /// Moves names that cover something to the nearest place where they cover less, in one undo
    /// step, and says how it went: the selected names, or all of them when nothing is selected. A
    /// selection without a name moves none. A name being typed is added first.
    pub(crate) fn find_room(&mut self) {
        if self.labeling.as_ref().is_some_and(|l| l.draft.is_some()) && !self.commit_label_draft() {
            return;
        }
        let Some(map) = self.newest() else { return };
        let is_name = |id: &ObjectId| matches!(map.object(*id).map(|o| o.payload()), Some(Payload::Label(_)));
        let selected = self.canvas.select.ids();
        let names: Vec<ObjectId> = selected.iter().copied().filter(is_name).collect();
        if names.is_empty() && !selected.is_empty() {
            self.warn(tr("No name is selected. Select names, or clear the selection to find room for every name."));
            return;
        }
        let params = if selected.is_empty() { json!({}) } else { json!({ "ids": Self::raw(&names) }) };
        let Some(value) = self.edit("label.arrange", params) else { return };
        let count = |key: &str| value.get(key).and_then(serde_json::Value::as_array).map_or(0, Vec::len);
        let moved = match count("moved") {
            0 => tr("No name needed to move, or none could.").to_owned(),
            n => trn("Moved 1 name to a clearer place.", "Moved {n} names to clearer places.", n as u64),
        };
        self.say_edit(moved);
    }

    /// Takes the Label tool (the Names layer's tray): puts other tools away, gives the canvas the
    /// keyboard and says how to place a label.
    pub(crate) fn take_label_tool(&mut self) {
        // Taken again it stays as it is: a name `label.add` refused keeps its field, which has the keyboard again.
        if self.labeling.is_some() && !self.end_label_draft() {
            return;
        }
        self.drop_brush();
        self.leave_steps();
        self.leave_sheet_tool();
        self.placing = None;
        self.canvas.pan = false;
        self.canvas.points.cancel();
        self.canvas.points.clear_handles();
        self.labeling = self.labeling.take().or_else(|| self.labeled.take()).or_else(|| Some(Labeling::default()));
        self.focus = Some(Focus::Canvas);
        let how = if self.writes_notes() {
            tr("Note: click on the map, or press Space at the cursor, then type the note, or a room's number in its style; Enter adds it, Escape cancels.")
        } else {
            tr(
                "Name: click on the map, or press Space at the cursor, then type the name; Enter adds it, Escape cancels. Drag, or press Enter at points and Space at the last, to draw a line the name follows.",
            )
        };
        self.say_hint(format!("{}: {}", self.label_tool(), self.label_hint()), how);
    }

    /// What the tool that writes on the map is called: by what it writes there.
    pub(crate) fn label_tool(&self) -> &'static str {
        if self.writes_notes() { tr("Note") } else { tr("Name") }
    }

    /// How a name or a note is written, for the status line and the context bar.
    fn label_hint(&self) -> &'static str {
        if self.writes_notes() {
            tr("Click or press Space, then type the note. Enter adds it, Escape cancels.")
        } else {
            tr("Click, Space or drag a line, then type. Enter adds it, Escape cancels.")
        }
    }

    /// Puts the Label tool away (Escape on the canvas, Put away): a name being typed is added first.
    pub(crate) fn put_label_tool_away(&mut self) {
        if self.labeling.is_some() {
            if !self.leave_label_tool() {
                return;
            }
            self.focus = Some(Focus::Canvas);
            self.say(trf("{tool} put away: Select is in hand.", &[("tool", self.label_tool())]));
        }
    }

    /// Adds the typed name before leaving the tool. A refused name keeps its field and
    /// keyboard; false means the caller must stop the tool or layer switch.
    pub(crate) fn leave_label_tool(&mut self) -> bool {
        let typed = self.labeling.as_ref().and_then(|l| l.draft.as_ref()).is_some_and(|d| !d.text.trim().is_empty());
        if typed {
            self.said = None;
            if !self.commit_label_draft() {
                // Nothing goes on until it is settled, so it is said how.
                let why = self.said.take().map(|(why, _)| why).unwrap_or_default();
                let stays = if self.writes_notes() {
                    tr("The note stays in its field until then; Escape there throws it away.")
                } else {
                    tr("The name stays in its field until then; Escape there throws it away.")
                };
                self.warn(format!("{why} {stays}").trim_start().to_owned());
                self.label_note = self.said.clone();
                return false;
            }
            self.label_note = self.said.clone();
        }
        if let Some(l) = self.labeling.take() {
            self.labeled = Some(Labeling { style: l.style, outline: l.outline, outline_colour: l.outline_colour, ..Labeling::default() });
        }
        true
    }

    /// At the frame's end: what adding a typed name said when the tool was let go, before what
    /// was said since (a layer entered, a tool taken), so both are heard.
    pub(crate) fn say_label_note(&mut self) {
        let Some((note, bad)) = self.label_note.take() else { return };
        let (text, bad) = match self.said.take() {
            Some((said, worse)) if said != note => (format!("{note} {said}"), bad || worse),
            _ => (note, bad),
        };
        self.set_said(text, bad);
    }

    /// Opens the text field for a label at `at` (map units): a label still being typed elsewhere
    /// is added first, as leaving its field adds it. When that is refused, its field stays open
    /// with its text and the keyboard, and no new one opens.
    pub(crate) fn open_label_draft(&mut self, at: [f64; 2]) {
        self.open_label(at, Vec::new());
        let street = self.street_to_name(at);
        if let Some(draft) = self.labeling.as_mut().and_then(|l| l.draft.as_mut()).filter(|d| street.is_some() && d.at == at && d.text.is_empty()) {
            draft.street = street;
            self.say(tr("Type the street's name, then press Enter to add it along the street; Escape cancels."));
        }
    }

    /// Whether the Label tool can name streets here: on a City map.
    fn names_streets(&self) -> bool {
        self.kind() == Some(fantasymapcraft_doc::MapKind::City)
    }

    /// Finds the street a name put where the pointer or the keyboard cursor is would run along: its name has a style of its own, which is
    /// shown before the click.
    fn look_for_street(&mut self) {
        let of = self.canvas.lead().filter(|_| self.names_streets() && !self.names_level).map(|at| (at, self.session.view().1));
        if self.labeling.as_ref().is_some_and(|l| l.over_of == of) {
            return;
        }
        let over = of.and_then(|(at, _)| self.street_to_name(at));
        if let Some(l) = self.labeling.as_mut() {
            (l.over, l.over_of) = (over, of);
        }
    }

    /// The street at `at` that a name put there runs along.
    fn street_to_name(&self, at: [f64; 2]) -> Option<ObjectId> {
        if !self.names_streets() || self.names_level {
            return None;
        }
        let at = GridPoint::from_mu(Mu(at[0]), Mu(at[1])).ok()?;
        fantasymapcraft_tools::facing::street_at(&self.newest()?, at, self.canvas.snap_reach_mu())
    }

    fn open_label(&mut self, at: [f64; 2], line: Vec<[f64; 2]>) {
        if self.labeling.as_ref().is_some_and(|l| l.draft.is_some()) && !self.commit_label_draft() {
            return;
        }
        if self.names_core().is_some_and(|core| self.refused_there(core, false)) {
            return;
        }
        let Some(labeling) = self.labeling.as_mut() else { return };
        labeling.line.clear();
        let follows = !line.is_empty();
        labeling.draft = Some(Draft { at, line, street: None, text: String::new(), focus: true, refused: false, typing: false, under: 0.0 });
        self.say(if self.writes_notes() {
            tr("Type the note, then press Enter to add it; Escape cancels.")
        } else if follows {
            tr("Type the name that follows the line, then press Enter to add it; Escape cancels.")
        } else {
            tr("Type the name, then press Enter to add it; Escape cancels.")
        });
    }

    /// Opens the text field for a label that follows the line drawn through `points` (a drag's,
    /// in map units), at the line's middle. The hand's wobble goes: what is kept stays within a
    /// few points on screen of what was drawn, and the label smooths it.
    pub(crate) fn open_label_line(&mut self, points: Vec<[f64; 2]>) {
        const WOBBLE_PT: f64 = 4.0;
        let points = crate::canvas::steps::thin_path(&points, WOBBLE_PT * 100.0 / self.canvas.zoom_percent());
        self.open_label(middle(&points), points);
    }

    /// Puts a point of the next label's line at `at` (Enter at the keyboard cursor).
    pub(crate) fn add_label_point(&mut self, at: [f64; 2]) {
        let Some(line) = self.labeling.as_mut().map(|l| &mut l.line) else { return };
        if line.last() == Some(&at) {
            return self.say(tr("The line already has a point here: move the cursor with the arrow keys first."));
        }
        if line.len() + 1 >= fantasymapcraft_doc::label::MAX_CURVE_POINTS as usize {
            return self.warn(tr("The line has as many points as a name takes: press Space to type its name."));
        }
        line.push(at);
        let n = line.len().to_string();
        self.say(trf("Point {n} of the name's line: Enter adds another, Space ends it at the cursor, Backspace takes the last back.", &[("n", &n)]));
    }

    /// Takes back the last point of the next label's line (Backspace).
    pub(crate) fn remove_label_point(&mut self) {
        let Some(line) = self.labeling.as_mut().map(|l| &mut l.line) else { return };
        if line.pop().is_some() {
            let n = line.len() as u64;
            self.say(trn("Took back a point of the name's line: {n} left.", "Took back a point of the name's line: {n} left.", n));
        }
    }

    /// Drops the next label's line if it has points (Escape): whether it had.
    pub(crate) fn drop_label_line(&mut self) -> bool {
        let had = self.labeling.as_mut().is_some_and(|l| !std::mem::take(&mut l.line).is_empty());
        if had {
            self.say(tr("The name's line was dropped."));
        }
        had
    }

    /// A click, or Space at the cursor: the next label's line ends at `at` when it has points,
    /// else the label goes there.
    pub(crate) fn end_label_line(&mut self, at: [f64; 2]) {
        let mut line = self.labeling.as_mut().map(|l| std::mem::take(&mut l.line)).unwrap_or_default();
        if line.last().is_some_and(|last| *last != at) {
            line.push(at);
        }
        if line.len() < 2 { self.open_label_draft(at) } else { self.open_label(middle(&line), line) }
    }

    /// Adds the label being typed through `label.add`, one undo step, in the first text style the
    /// look and packs give; a field left empty adds nothing. The canvas takes the keyboard back.
    /// Returns false on refusal, keeping the typed draft and its warning so saving can stop; the
    /// field then takes the keyboard again ([`Editor::keep_refused_draft`]).
    pub(crate) fn commit_label_draft(&mut self) -> bool {
        // Read while the draft is there: a street's name has a style of its own.
        let style = self.label_style_in_hand().map(|(style, _)| style);
        let size = style.clone().and_then(|style| self.next_factor(&super::sizes::Of::Name(style)));
        let Some(draft) = self.labeling.as_mut().and_then(|l| l.draft.take()) else { return true };
        self.focus = Some(Focus::Canvas);
        let text = draft.text.trim().to_owned();
        if text.is_empty() {
            self.say(tr("Nothing was typed, so nothing was added."));
            return true;
        }
        if self.names_core().is_some_and(|core| self.refused_there(core, false)) {
            self.keep_refused_draft(draft);
            return false;
        }
        let Some(style) = style else {
            self.warn(tr("This map's look has no text style, so nothing can be written on it."));
            self.keep_refused_draft(draft);
            return false;
        };
        let params = self.label_params(&draft, &style, size);
        let core = self.names_core();
        if self.edit("label.add", params).is_some() {
            let hidden = core.is_some_and(|c| self.worked_hidden(c));
            let layer = core.map_or_else(String::new, |c| self.worked_name(c));
            let said = if hidden { "Added “{text}” to {layer}, but the layer is hidden." } else { "Added “{text}” to {layer}." };
            self.say_edit(trf(said, &[("text", &text), ("layer", &layer)]));
            true
        } else {
            let mut draft = draft;
            let along = draft.street.take().is_some();
            self.keep_refused_draft(draft);
            // The street may be gone since: the name goes to the point, as beside a street.
            along && self.commit_label_draft()
        }
    }

    /// One parameter set for the preview and the eventual command, including a street or curve.
    fn label_params(&self, draft: &Draft, style: &str, size: Option<f64>) -> serde_json::Value {
        let anchor = if let Some(street) = draft.street {
            json!({ "along": { "id": street.raw(), "near": draft.at } })
        } else if draft.line.is_empty() {
            json!({ "point": draft.at })
        } else {
            json!({ "curve": draft.line })
        };
        let mut params = json!({ "text": draft.text.trim(), "style": style, "anchor": anchor });
        if let Some(halo) = self.labeling.as_ref().and_then(|l| l.outline).filter(|name| *name != "style") {
            params["overrides"] = json!({ "halo": halo });
        }
        if let Some(colour) = self.next_outline_colour() {
            params["overrides"]["halo_colour"] = json!(crate::panels::colours::hex(colour));
        }
        if let Some(size) = size {
            params["overrides"]["size_scale"] = json!(size);
        }
        if let Some(core) = self.names_core() {
            self.name_worked(&mut params, core);
        }
        params
    }

    /// The name being typed is proposed on a private session, through the same bounded worker
    /// and tile lane as generated land. The live document, history and saved map are untouched.
    pub(crate) fn label_ask(&self) -> Option<super::propose::Ask> {
        let draft = self.labeling.as_ref()?.draft.as_ref().filter(|d| !d.text.trim().is_empty())?;
        let style = self.label_style_in_hand()?.0;
        let size = self.next_factor(&super::sizes::Of::Name(style.clone()));
        Some(super::propose::Ask {
            tool: "label.add",
            params: self.label_params(draft, &style, size),
            view: self.session.drawn_view().1,
            bound: 16 * 1024 * 1024,
            quick: true,
        })
    }

    /// A refused name stays in its field, which takes the keyboard on its next frame (egui's
    /// `request_focus`), not the canvas; the warning that says why stays.
    fn keep_refused_draft(&mut self, mut draft: Draft) {
        draft.focus = true;
        if let Some(labeling) = self.labeling.as_mut() {
            draft.refused = labeling.unseen.is_none();
            labeling.draft = Some(draft);
        }
        self.focus = None;
    }

    /// Ends the label being typed as the user goes on to something else: added when something was
    /// typed, else dropped. False when it was refused, and it stays in its field.
    pub(crate) fn end_label_draft(&mut self) -> bool {
        let Some(draft) = self.labeling.as_ref().and_then(|l| l.draft.as_ref()) else { return true };
        let had_text = !draft.text.trim().is_empty();
        let ended = !had_text || self.commit_label_draft();
        if !had_text && let Some(l) = self.labeling.as_mut() {
            l.draft = None;
        }
        self.focus = None;
        ended
    }

    /// Closes the label being typed and adds nothing (Escape in its field).
    pub(crate) fn cancel_label_draft(&mut self) {
        if self.labeling.as_mut().and_then(|l| l.draft.take()).is_some() {
            self.focus = Some(Focus::Canvas);
            self.say(trf("{tool} cancelled: nothing was added.", &[("tool", self.label_tool())]));
        }
    }

    /// The text field of the label being typed, over the canvas at its place: named by its
    /// visible label, editable, described by what Enter and Escape do (rule 21). Tab leaves it. `on_map`: the canvas has the keyboard.
    pub(crate) fn label_field(&mut self, ui: &Ui, on_map: bool) {
        let Some(at) = self.labeling.as_ref().and_then(|l| l.draft.as_ref()).map(|d| d.at) else { return };
        // Its size or style was set meanwhile, and the keyboard came back to the map, or is nowhere: typing goes on.
        let had = self.labeling.as_mut().and_then(|l| l.draft.as_mut()).is_some_and(|d| std::mem::take(&mut d.typing));
        let back = !had && self.search.is_none() && self.prompt.is_none() && !ui.input(|i| i.pointer.any_down() || i.pointer.any_released());
        if back
            && (on_map || ui.memory(|m| m.focused()).is_none())
            && let Some(draft) = self.labeling.as_mut().and_then(|l| l.draft.as_mut())
        {
            draft.focus = true;
        }
        let t = Tokens::get(ui.ctx());
        let canvas = self.canvas.screen_rect();
        let point = self.canvas.screen_of(at);
        // Where the label goes: a ring, so the place shows by shape as well as colour.
        // Once what is typed is drawn there, that shows it: nothing is laid over it.
        let drawn = self.proposals.made().filter(|(ask, _)| ask.tool == "label.add" && self.candidate_drawn()).and_then(|(_, made)| made.letters);
        let mark = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::unique("label-draft-mark")));
        if drawn.is_none() {
            mark.circle_stroke(point, 5.0, egui::Stroke::new(2.0, t.marker));
        }
        if let Some(d) = self.labeling.as_ref().and_then(|l| l.draft.as_ref()).filter(|d| drawn.is_none() && !d.line.is_empty()) {
            let line = d.line.iter().map(|p| self.canvas.screen_of(*p)).collect();
            mark.with_clip_rect(canvas).add(egui::Shape::line(line, egui::Stroke::new(2.0, t.marker)));
        }
        let margin = ui.spacing().window_margin;
        let mut left = None;
        let notes = self.writes_notes();
        let area_id = egui::Id::unique("label-draft");
        // Under the letters, where there is room; else over them.
        let at = if let Some(b) = drawn {
            let corners = [b.min(), b.max()].map(|p| self.canvas.screen_of([p.to_mu().0.0, p.to_mu().1.0]));
            let (top, bottom) = (corners[0].y.min(corners[1].y), corners[0].y.max(corners[1].y));
            let high = ui.memory(|m| m.area_rect(area_id)).map_or(0.0, |r| r.height());
            let under = self.labeling.as_mut().and_then(|l| l.draft.as_mut()).map_or(bottom, |d| {
                // It does not hop as letters with tails come and go.
                d.under = d.under.max(bottom - point.y);
                point.y + d.under
            });
            egui::pos2(point.x + 8.0, if under + 8.0 + high <= canvas.bottom() { under + 8.0 } else { (top - 8.0 - high).max(canvas.top()) })
        } else {
            point + egui::vec2(8.0, 8.0)
        };
        let area = egui::Area::new(area_id).order(egui::Order::Foreground).fixed_pos(at).constrain_to(canvas);
        area.show(ui.ctx(), |ui| {
            egui::Frame::new().fill(t.card).stroke(egui::Stroke::new(1.0, t.card_border)).corner_radius(t.r()).inner_margin(margin).show(ui, |ui| {
                let Some(draft) = self.labeling.as_mut().and_then(|l| l.draft.as_mut()) else { return };
                ui.horizontal(|ui| {
                    let l = ui.label(RichText::new(if notes { tr("Note") } else { tr("Name") }).color(t.text));
                    let id = egui::Id::unique("label-draft-text");
                    let field = ui.add(crate::theme::text_field(&mut draft.text).id(id).desired_width(180.0)).labelled_by(l.id);
                    ui.ctx().accesskit_node_builder(field.id, |n| n.set_description(tr("Enter adds it; Escape cancels.")));
                    if std::mem::take(&mut draft.focus) {
                        field.request_focus();
                    }
                    draft.typing = field.has_focus();
                    if draft.typing {
                        self.canvas.region_focus = Some(Focus::Canvas);
                    }
                    if field.lost_focus() {
                        let (enter, escape) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
                        left = Some(if escape {
                            Left::Escape
                        } else if enter {
                            Left::Enter
                        } else {
                            Left::Away
                        });
                    }
                });
                ui.label(RichText::new(tr("Enter adds it; Escape cancels.")).color(t.text_dim));
            });
        });
        match left {
            Some(Left::Escape) => self.cancel_label_draft(),
            Some(Left::Enter) => {
                self.commit_label_draft();
            }
            // Search is open over it: the name waits ([`Editor::end_label_draft`] if a result is
            // chosen). A press on the bar's style choice is about this very name: it stays, and
            // its field takes the keyboard back.
            Some(Left::Away) if self.search.is_some() => {}
            Some(Left::Away) if self.choosing_label_size(ui) => {}
            // F6 went to the tool's bar, where the style and the size are this very name's.
            Some(Left::Away) if self.canvas.region_focus == Some(Focus::ContextBar) => {}
            Some(Left::Away) if self.choosing_style(ui) => {
                if let Some(d) = self.labeling.as_mut().and_then(|l| l.draft.as_mut()) {
                    d.focus = true;
                }
            }
            Some(Left::Away) => {
                // Leaving by Tab or a click elsewhere keeps the keyboard where it went, unless the
                // name is refused: then its field takes the keyboard back.
                self.end_label_draft();
            }
            None => {}
        }
    }

    fn choosing_label_size(&self, ui: &Ui) -> bool {
        let Some(labeling) = &self.labeling else { return false };
        labeling.size_controls.iter().flatten().any(|(id, rect)| {
            ui.memory(|m| m.has_focus(*id))
                || ui.input(|i| (i.pointer.any_down() || i.pointer.any_released()) && i.pointer.interact_pos().is_some_and(|p| rect.contains(p)))
        })
    }

    /// Whether the pointer is pressed on the choice of style or outline, on the bar or in Properties.
    fn choosing_style(&self, ui: &Ui) -> bool {
        let choices = self.labeling.as_ref().map(|l| [l.style_choice, l.outline_choice[0], l.outline_choice[1], l.in_panel[0], l.in_panel[1]]);
        let on = |p: egui::Pos2| choices.is_some_and(|c| c.into_iter().flatten().any(|r| r.contains(p)));
        ui.input(|i| (i.pointer.any_down() || i.pointer.any_released()) && i.pointer.interact_pos().is_some_and(on))
    }

    /// The context bar with the Label tool in hand: its name, the layer it adds to, Put away and how
    /// to use it.
    pub(crate) fn label_bar(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        self.look_for_street();
        ui.label(RichText::new(self.label_tool()).strong());
        if let Some(core) = self.names_core() {
            crate::panels::into_label(ui, &t, &self.worked_name(core), |layer| trf("Into: {layer}", &[("layer", layer)]));
        }
        let styles = self.label_styles();
        // Properties, drawn after the bar, says anew where its choices are.
        if let Some(l) = self.labeling.as_mut() {
            l.in_panel = [None; 2];
        }
        let focus = self.take_focus(Focus::ContextBar);
        let mut to_done = false;
        // What follows is for the name written next, not for one that is selected.
        let new = tr(if self.writes_notes() { "New note:" } else { "New name:" });
        let with = if styles.len() > 1 { tr("Style:") } else { tr("Size:") };
        crate::panels::wrap_if_needed(ui, crate::panels::text_width(ui, new) + crate::panels::controls_width(ui, &[with]));
        crate::panels::name_gap(ui);
        ui.label(RichText::new(new).strong());
        if styles.len() > 1 {
            let was = self.label_style_in_hand().map(|(s, _)| s);
            let choices: Vec<(&str, &str)> = styles.iter().map(|(s, name)| (s.as_str(), name.as_str())).collect();
            let mut chosen = was.as_deref().unwrap_or_default();
            let words: Vec<&str> = std::iter::once(tr("Style:")).chain(choices.iter().map(|c| c.1)).collect();
            crate::panels::wrap_if_needed(ui, crate::panels::controls_width(ui, &words));
            crate::panels::name_gap(ui);
            ui.label(tr("Style:"));
            let about = Some(if self.writes_notes() { "How the next note is set." } else { "How the next name is set." });
            let picker = ui.scope(|ui| choice_picker(ui, &t, ("Style", "style"), about, &choices, &mut chosen, focus));
            if picker.inner {
                self.canvas.region_focus = Some(Focus::ContextBar);
            }
            if let Some(l) = self.labeling.as_mut() {
                l.style_choice = Some(picker.response.rect);
            }
            if was.as_deref() != Some(chosen) {
                self.set_next_style(chosen, choices.iter().find(|c| c.0 == chosen).map_or("", |c| c.1));
            }
        } else {
            to_done = focus;
        }
        self.next_size_bar(ui);
        self.name_outline_bar(ui, &t);
        if self.names_streets() {
            let mut follow = !self.names_level;
            let r = ui.checkbox(&mut follow, tr("Follow streets")).on_hover_text(tr("A name put on a street runs along it."));
            if r.has_focus() {
                self.canvas.region_focus = Some(Focus::ContextBar);
            }
            if r.changed() {
                self.names_level = !follow;
                self.say(if follow { tr("A name put on a street runs along it.") } else { tr("Names stay level where you put them, on streets too.") });
            }
        }
        // Apart from the choices before it: it is none of them.
        crate::panels::bar_group(ui, crate::panels::controls_width(ui, &[tr("Put away")]));
        let done = crate::panels::put_away(ui, tr("Puts the tool away; a name being typed is added first. Escape on the map does the same."));
        if to_done {
            done.request_focus();
        }
        if done.has_focus() {
            self.canvas.region_focus = Some(Focus::ContextBar);
        }
        if done.clicked() {
            self.put_label_tool_away();
        }
        let how = self.label_hint();
        self.bar_hint(ui, how, t.text_dim, how, self.about_room(ui));
    }

    /// The outline the next label takes, on the bar's next row where this one is full; the tool's settings in Properties have it too
    /// ([`Editor::name_outline_setting`]).
    fn name_outline_bar(&mut self, ui: &mut Ui, t: &Tokens) {
        let now = self.next_outline();
        let words = self.next_outlines();
        let shown = |name: &str| words.iter().find(|(n, _)| *n == name).map_or("", |(_, label)| label.as_str());
        // The widest of them, so nothing moves with the choice; the box's arrow, and the gaps between the parts.
        let widest = words.iter().map(|(_, label)| crate::panels::controls_width(ui, &[label])).fold(0.0, f32::max);
        let boxed = ui.spacing().icon_width + 4.0 * crate::panels::NAME_GAP;
        let need = crate::panels::text_width(ui, tr("Outline:")) + ui.spacing().item_spacing.x + widest + boxed;
        crate::panels::wrap_if_needed(ui, need);
        crate::panels::name_gap(ui);
        ui.label(tr("Outline:"));
        let mut chosen = now;
        let list = egui::ComboBox::from_id_salt("next_name_outline").selected_text(shown(now)).show_ui(ui, |ui| {
            for (name, ..) in HALOS {
                let on = chosen == name;
                let ink = if on { t.on_accent } else { t.text };
                ui.selectable_value(&mut chosen, name, RichText::new(shown(name)).color(ink));
            }
            ui.min_rect()
        });
        ui.ctx().accesskit_node_builder(list.response.id, |n| {
            n.set_label(tr("Outline"));
            n.set_description(tr("How wide the outline of the next name is."));
        });
        if list.response.has_focus() {
            self.canvas.region_focus = Some(Focus::ContextBar);
        }
        // A press here, or on the list, leaves the name being typed, as one on the style does.
        if let Some(l) = self.labeling.as_mut() {
            l.outline_choice = [Some(list.response.rect), list.inner];
        }
        if chosen != now {
            self.set_next_outline(chosen);
        }
    }

    /// The outline the next label takes, by [`HALOS`]' name.
    fn next_outline(&self) -> &'static str {
        self.labeling.as_ref().and_then(|l| l.outline).unwrap_or("style")
    }

    /// The colour of its own that outline has: none without an outline.
    fn next_outline_colour(&self) -> Option<fantasymapcraft_pack::Colour> {
        self.labeling.as_ref().and_then(|l| l.outline_colour).filter(|_| self.next_outline() != "none")
    }

    /// The outlines the next label can take, by [`HALOS`]' names, as shown: without one of its own, where it has it from.
    fn next_outlines(&self) -> Vec<(&'static str, String)> {
        let style = self.label_style_in_hand().and_then(|(s, _)| fantasymapcraft_doc::RefId::new(&s).ok());
        let from = |map| outline_of_style(map, style.as_slice());
        let from = self.session.view().0.map_or_else(String::new, from);
        HALOS.iter().map(|(name, .., label)| (*name, if *name == "style" { from.clone() } else { tr(label).to_owned() })).collect()
    }

    fn set_next_outline(&mut self, chosen: &'static str) {
        let label = self.next_outlines().into_iter().find(|(name, _)| *name == chosen).map(|(_, label)| label).unwrap_or_default();
        if let Some(l) = self.labeling.as_mut() {
            l.outline = Some(chosen);
            self.say(trf("The next name's outline: {how}.", &[("how", &label)]));
        }
    }

    /// Gives the next label the text style `style`, shown as `name`.
    fn set_next_style(&mut self, style: &str, name: &str) {
        if let Some(l) = self.labeling.as_mut() {
            l.style = Some(style.to_owned());
        }
        let said = if self.writes_notes() { "The next note's style: {style}." } else { "The next name's style: {style}." };
        self.say(trf(said, &[("style", name)]));
    }

    /// The style the next label takes, in the tool's settings in Properties, where there is more than one.
    pub(crate) fn next_style_setting(&mut self, ui: &mut Ui, t: &Tokens) {
        let styles = self.label_styles();
        if styles.len() < 2 {
            return;
        }
        let was = self.label_style_in_hand().map(|(s, _)| s).unwrap_or_default();
        let choices: Vec<(&str, &str)> = styles.iter().map(|(s, name)| (s.as_str(), name.as_str())).collect();
        let mut chosen = was.as_str();
        let about = Some(if self.writes_notes() { "How the next note is set." } else { "How the next name is set." });
        let (focused, rect) = form::row(ui, t, tr("Style"), |ui, _| {
            let r = ui.scope(|ui| form::strip(ui, t, ("Style", "style"), about, &choices, &mut chosen, false));
            (r.inner, r.response.rect)
        });
        if focused {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        if let Some(l) = self.labeling.as_mut() {
            l.in_panel[0] = Some(rect);
        }
        if chosen != was {
            self.set_next_style(chosen, choices.iter().find(|c| c.0 == chosen).map_or("", |c| c.1));
        }
    }

    /// The outline the next label takes, in the tool's settings in Properties.
    pub(crate) fn name_outline_setting(&mut self, ui: &mut Ui, t: &Tokens) {
        let now = self.next_outline();
        let mut chosen = now;
        let words = self.next_outlines();
        let choices: Vec<(&'static str, &str)> = words.iter().map(|(name, label)| (*name, label.as_str())).collect();
        let about = Some("How wide the outline of the next name is.");
        let (focused, rect) = form::row(ui, t, tr("Outline"), |ui, _| {
            let r = ui.scope(|ui| form::strip(ui, t, ("Outline", "outline"), about, &choices, &mut chosen, false));
            (r.inner, r.response.rect)
        });
        if let Some(l) = self.labeling.as_mut() {
            l.in_panel[1] = Some(rect);
        }
        if focused {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        if chosen != now {
            self.set_next_outline(chosen);
            return;
        }
        if now == "none" {
            return;
        }
        let style = self.label_style_in_hand().map(|(s, _)| s);
        let (map, look) = (self.session.view().0, self.session.look());
        let id = style.as_deref().and_then(|s| fantasymapcraft_doc::RefId::new(s).ok());
        let of_map = map.zip(id.as_ref()).and_then(|(m, id)| m.look().overrides.outline_colour(id)).map(fantasymapcraft_pack::Colour);
        let of_look = map.zip(look).zip(id.as_ref()).and_then(|((m, l), id)| fantasymapcraft_tools::label::style_colours(m, l, self.session.packs(), id)[1]);
        let row = Row {
            key: "outline of the next name",
            label: tr("Outline colour"),
            name: tr("Outline colour"),
            own: self.next_outline_colour(),
            from: of_map.or(of_look),
            whose: if of_map.is_some() { Whose::StyleOnMap } else { Whose::Style },
            back: Some(tr("Back to the style's")),
            note: None,
        };
        if let Some(to) = self.own_colour_row(ui, t, &row) {
            if let Some(l) = self.labeling.as_mut() {
                l.outline_colour = to;
            }
            self.say(to.map_or_else(
                || tr("The next name's outline has its style's colour.").to_owned(),
                |c| trf("The next name's outline: {how}.", &[("how", &crate::panels::colours::hex(c))]),
            ));
        }
    }

    /// Changes label `id`'s text (`label.edit`, Properties' Text field); nothing when it is
    /// unchanged or blank.
    pub(crate) fn set_label_text(&mut self, id: ObjectId, text: &str) {
        let text = text.trim();
        let Some(map) = self.session.view().0.cloned() else { return };
        let Some(Payload::Label(label)) = map.object(id).map(|o| o.payload()) else { return };
        if text.is_empty() || label.text == text {
            return;
        }
        let was = label.text.clone();
        if self.edit("label.edit", json!({ "id": id.raw(), "text": text })).is_some() {
            self.props.acted = true;
            self.say_edit(trf("Changed “{was}” to “{text}”.", &[("was", &was), ("text", text)]));
        }
    }

    /// The text styles names may have on this map, each with its name as shown, the plain one
    /// first; two that would be shown by one name say their ids too.
    pub(crate) fn label_styles(&self) -> Vec<(String, String)> {
        let asked = self.session.map().zip(self.session.look());
        let packs = |map, look| fantasymapcraft_derive::map_text_packs(map, self.session.packs(), Some(look));
        let styles = asked.map(|(map, look)| fantasymapcraft_tools::label::styles(look, &packs(map, look))).unwrap_or_default();
        let names: Vec<String> = styles.iter().map(|s| tr_text(&fantasymapcraft_tools::label::style_name(s))).collect();
        let alone = |name: &String| names.iter().filter(|n| *n == name).count() == 1;
        let shown: Vec<String> = names.iter().zip(&styles).map(|(name, id)| if alone(name) { name.clone() } else { format!("{name} ({id})") }).collect();
        styles.into_iter().zip(shown).collect()
    }

    /// The style the next label takes: the one chosen on the bar while the map has it, else the first.
    pub(crate) fn label_style_in_hand(&self) -> Option<(String, String)> {
        let styles = self.label_styles();
        let labeling = self.labeling.as_ref();
        // A street's name is small, unless a style was chosen: the one being typed, or the next where the pointer is.
        let street = labeling.is_some_and(|l| l.draft.as_ref().map_or(l.over, |d| d.street).is_some());
        let chosen = labeling.and_then(|l| l.style.as_deref()).or(street.then_some(STREET_STYLE));
        styles.iter().find(|(s, _)| Some(s.as_str()) == chosen).or(styles.first()).cloned()
    }

    /// The style a name has that is put beside a street, where the one in hand came with the street: a size set for either is the next
    /// name's.
    pub(crate) fn style_beside_street(&self) -> Option<String> {
        let own = self.labeling.as_ref()?.style.is_some();
        let (beside, in_hand) = (self.label_styles().into_iter().next()?.0, self.label_style_in_hand()?.0);
        (!own && beside != in_hand).then_some(beside)
    }

    /// Gives the labels `ids` the text style `style`, shown as `name` (`label.restyle`, Properties' Style).
    pub(crate) fn set_label_style(&mut self, ids: &[ObjectId], style: &str, name: &str) {
        if self.edit_many("label.restyle", ids, &json!({ "style": style })) {
            self.acted_edit(trf("Style changed to {style}.", &[("style", name)]));
        }
    }

    /// Aligns label `id` (`label.edit`, Properties' Alignment).
    pub(crate) fn set_label_align(&mut self, id: ObjectId, align: Align) {
        let (param, label) = match align {
            Align::Start => ("start", "Start"),
            Align::Centre => ("centre", "Centre"),
            Align::End => ("end", "End"),
        };
        if self.edit("label.edit", json!({ "id": id.raw(), "align": param })).is_some() {
            self.acted_edit(trf("Alignment changed to {align}.", &[("align", tr(label))]));
        }
    }

    /// Whose a move is: those of one run of an arrow's presses are undone as one ([`Editor::move_objects`]).
    pub(crate) fn move_authority(&mut self, nudge: Option<bool>) -> fantasymapcraft_engine::Authority {
        let Some(joins) = nudge else { return self.authority() };
        // Only on from the last edit made: not past another's, or after an undo.
        let joins = joins && self.last_run() == Some(self.nudge_run);
        self.nudge_run = self.nudge_run.saturating_add(u64::from(!joins));
        self.authority().for_run(self.nudge_run)
    }

    /// One selection move through the same command used by CLI and MCP; `nudge` is for an
    /// arrow's, and whether it goes on from the last one: those are one run, undone as one.
    pub(crate) fn move_objects(&mut self, ids: Vec<ObjectId>, by: [f64; 2], nudge: Option<bool>) {
        if GridPoint::from_mu(Mu(by[0]), Mu(by[1])).is_ok_and(|p| p == GridPoint::new(0, 0)) {
            return;
        }
        let authority = self.move_authority(nudge);
        if self.edit_as(&authority, "object.move", json!({"ids": ids.iter().map(|id| id.raw()).collect::<Vec<_>>(), "offset": by})).is_some() {
            let said = trn("Moved 1 object.", "Moved {n} objects.", ids.len() as u64);
            self.say_edit(said);
        }
    }
}
