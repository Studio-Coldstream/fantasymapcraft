//! The editor's anatomy (03-editor §4), at skeleton fidelity: the title bar with the menus, the
//! context bar, the canvas, one right sheet at a time, the status line (a live region), the layer
//! tabs and the tool tray. Panels read the session and call [`Editor`]'s methods; none changes
//! the map itself (AGENTS.md rule 14).
//!
//! Keyboard (03-editor §7, rule 21): every control is an egui widget that takes focus; the tabs are
//! a tab list (arrow keys move between them, Home and End go to the first and last); shortcuts
//! come from [`crate::keys`]; F6 cycles the canvas, the open sheet, the tabs and the tray; moving
//! focus requests egui's focus, never only a highlight.

use egui::emath::GuiRounding as _;
use egui::{Align, Layout, RichText, Ui};
use fantasymapcraft_doc::CoreKind;
use fantasymapcraft_engine::Area;
use serde_json::json;

use crate::app::parts::within;
use crate::app::{Editor, Focus, FramePart, Sheet, english};
use crate::canvas::biome::Paint;
use crate::canvas::brush::{Brush, Shore};
use crate::canvas::erase::What;
use crate::canvas::steps::{self, StepsKind, StepsView};
use crate::i18n::{message, tr, tr_text, trf};
use crate::icons;
use crate::panels::kind_pictures::About;
use crate::theme::{self, BARS, CONTEXT_BAR, SHEET, SHEET_EDGE, STATUS, TABS, TITLE_BAR, TRAY, ThemeKind, Tokens};
use crate::threads;

mod arrangements;
pub(crate) mod colours;
mod command;
mod commands;
pub(crate) mod corners;
pub(crate) mod downloads;
pub(crate) mod dress;
mod export;
pub(crate) mod finish;
pub(crate) mod form;
pub(crate) mod generate;
pub(crate) mod help;
pub(crate) mod history;
pub(crate) mod kind_pictures;
pub(crate) mod layers;
pub(crate) mod library;
mod line_more;
pub(crate) mod line_width;
pub(crate) mod look;
pub(crate) mod menu_bar;
pub(crate) mod mix;
mod older;
pub(crate) mod outline;
pub(crate) mod own_colour;
pub mod packages;
pub(crate) mod palette;
mod paper;
mod parts;
mod prompts;
pub(crate) use prompts::time_of_day;
pub(crate) mod properties;
pub(crate) mod reference;
pub(crate) mod rooms;
pub(crate) mod search;
mod shortcuts;
pub(crate) mod start;
mod status;
pub(crate) use status::NoticeList;
pub(crate) mod title;
mod tool_words;
pub(crate) mod travel_grid;
mod update;
pub use update::MENDS;
mod whole;

/// The primary command area whose tools a core layer's tray offers.
pub fn area_of(core: CoreKind) -> Option<Area> {
    match core {
        CoreKind::WorldPaper | CoreKind::CityPaper => Some(Area::Paper),
        CoreKind::WorldLand => Some(Area::Land),
        CoreKind::WorldWater | CoreKind::WorldTerrain | CoreKind::WorldPlaces | CoreKind::WorldFinish => Some(Area::Symbol),
        CoreKind::CityGround | CoreKind::CityWater | CoreKind::CityStreets | CoreKind::CityWalls | CoreKind::CityBuildings | CoreKind::CityFinish => {
            Some(Area::Symbol)
        }
        // Every Battle layer with a tab but Notes, which is written on, places its pack's pieces.
        CoreKind::BattleWater => Some(Area::Surface),
        CoreKind::BattleGround | CoreKind::BattleTerrain | CoreKind::BattleFloors | CoreKind::BattleWalls | CoreKind::BattleProps | CoreKind::BattleTrees => {
            Some(Area::Symbol)
        }
        CoreKind::WorldRealms => Some(Area::Realm),
        CoreKind::WorldNames | CoreKind::CityNames | CoreKind::BattleNotes => Some(Area::Label),
        _ => None,
    }
}

/// How the tabs stand in the row there is for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TabForm {
    /// With their pictures.
    Full,
    /// Closer, without them.
    Close,
    /// So, and those with nothing in them by their names alone.
    Short,
    /// Their names alone.
    Bare,
}

/// What a layer's tab shows, and what is told of it.
struct TabShown {
    name: &'static str,
    /// Nothing is on it, and that it is empty is all it says.
    none: bool,
    empty: bool,
    /// How many things, or the word for none.
    state: String,
    /// Something is proposed there, which is not on the map yet: said where the pictures are, and told always.
    proposed: bool,
    /// The sheet the Paper layer is.
    sheet: Option<String>,
    told: String,
    visible: bool,
    locked: bool,
    dot: bool,
}

impl TabShown {
    /// Whether it has a mark at its end.
    fn marked(&self) -> bool {
        self.dot || self.locked || !self.visible
    }

    /// Its words in `form`.
    fn words(&self, form: TabForm) -> String {
        let state = match (&self.sheet, form) {
            (_, TabForm::Bare) => "",
            // Where there is nothing, the sign that it is hidden or locked says more than that.
            _ if self.none && self.marked() => "",
            (_, TabForm::Short) if self.empty => "",
            (Some(sheet), TabForm::Full) => sheet,
            (_, TabForm::Full) if self.proposed => tr("proposed"),
            _ => &self.state,
        };
        if state.is_empty() { self.name.to_owned() } else { format!("{}  {state}", self.name) }
    }
}

/// The most things a tab counts.
const MOST_COUNTED: usize = 999;
/// The room at a tab's end for the dot of what is selected, or for the sign that the layer is hidden or locked.
const TAB_MARK: f32 = 15.0;

/// How wide the tab of `core`, called `name`, is in `form`, its picture aside, whatever is on the layer: with room for the longest that a tab there
/// says, one of `sheets` on Paper.
fn tab_width(ui: &Ui, form: TabForm, core: CoreKind, name: &str, sheets: &[String]) -> f32 {
    /// The widest a sheet's name may make it, in points; a longer one is cut short.
    const SHEET: f32 = 120.0;
    let counted = format!("{MOST_COUNTED}+");
    // What a mark stands beside, and the words it stands in the place of.
    let (mut beside, mut alone) = (vec![counted.as_str()], Vec::new());
    match form {
        TabForm::Bare => beside.clear(),
        TabForm::Full if core.is_paper() => beside = sheets.iter().map(String::as_str).collect(),
        _ => {}
    }
    if form != TabForm::Bare && !core.is_paper() {
        if form != TabForm::Short {
            alone.push(tr("empty"));
        }
        if core == CoreKind::BattleGround {
            alone.extend([tr("grass"), tr("rock")]);
        }
        if form == TabForm::Full
            && matches!(core, CoreKind::WorldLand | CoreKind::WorldWater | CoreKind::WorldTerrain | CoreKind::WorldPlaces | CoreKind::WorldNames)
        {
            beside.push(tr("proposed"));
        }
    }
    let words = |words: &[&str]| words.iter().map(|word| text_width(ui, format!("  {word}")).min(SHEET)).fold(0.0, f32::max);
    // The gap before the mark, and the rounding of each part.
    let marked = words(&beside) + ui.spacing().icon_spacing + TAB_MARK;
    (text_width(ui, name) + marked.max(words(&alone)) + 2.0 * ui.spacing().button_padding.x + 2.0).ceil()
}

/// The most frames a second the editor asks for, with a frame cap, for work that draws no stroke.
pub const BACKGROUND_HZ: f64 = 60.0;

/// How long the next frame waits, in milliseconds, for a frame begun at `start_ms` and ending at
/// `now_ms` with frame cap `cap` (decision C6): `None`, at once, with no cap (vsync paces frames)
/// or when the cap's interval has passed; otherwise the rest of the interval, the cap's while
/// strokes are drawn (`drawing`), at most [`BACKGROUND_HZ`]'s for other work.
pub fn frame_wait(cap: Option<f64>, drawing: bool, start_ms: f64, now_ms: f64) -> Option<f64> {
    let cap = cap?;
    let hz = if drawing { cap } else { cap.min(BACKGROUND_HZ) };
    let wait = start_ms + 1000.0 / hz - now_ms;
    (wait > 0.0).then_some(wait)
}

/// How wide a window's context bar is, on a map of a kind, for its tool with the most settings (Forests brush, Houses, Area) to
/// have them all: `one` row's worth, drawn close, and with the usual room between its controls (`wide`). A narrower window
/// has two rows whatever the tool, so nothing is left out and the canvas keeps its place from one tool to the next. With
/// large text, as much wider.
struct BarWidths {
    one: f32,
    wide: f32,
}

fn bar_widths(kind: Option<fantasymapcraft_doc::MapKind>) -> BarWidths {
    use fantasymapcraft_doc::MapKind;
    match kind {
        Some(MapKind::City) => BarWidths { one: 1510.0, wide: 1920.0 },
        Some(MapKind::Battle) => BarWidths { one: 1460.0, wide: 1920.0 },
        Some(MapKind::World) | None => BarWidths { one: 1460.0, wide: 1700.0 },
    }
}

/// The least room a text of the context bar is cut short to.
const LEAST_TEXT: f32 = 48.0;
/// The Roughness slider's width on the context bar.
const ROUGHNESS_SLIDER: f32 = 96.0;
/// A brush's icon on the context bar.
const BRUSH_ICON: f32 = 20.0;

/// The Density slider's width on the context bar.
const DENSITY_SLIDER: f32 = 72.0;
/// The brush size's slider there, which spans a thousandfold and more.
const SIZE_SLIDER: f32 = 84.0;
/// The widest a brush's size gets there, for the room its field has.
const WIDEST_SIZE: &str = "8888";

/// Where wet stroke `tx` is in `session` (C8: from the session's own states, no engine query): a
/// sealed stroke whose stored result is computed is in the newest view; one still evaluating, or
/// the open one, is in no view yet.
fn wet_state(session: &fantasymapcraft_engine::Session, tx: fantasymapcraft_base::TxId) -> crate::canvas::wet::StrokeState {
    use crate::canvas::wet::StrokeState;
    use fantasymapcraft_engine::TxState;
    match session.state(tx) {
        Some(TxState::Open) => StrokeState::Waiting,
        Some(TxState::Sealed) if session.is_evaluating(tx) => StrokeState::Waiting,
        Some(TxState::Sealed | TxState::Committing) => StrokeState::Applied,
        // Settled too long ago to tell: committed long since.
        Some(TxState::Committed) | None => StrokeState::Committed,
        Some(TxState::Cancelled | TxState::Failed | TxState::InDoubt) => StrokeState::Gone,
    }
}

/// How many cells a Battle map is across and down.
pub(crate) fn map_cells(map: &fantasymapcraft_doc::Map) -> String {
    let (e, side) = (map.meta().extent, map.cell_side().max(1));
    // From the line at or before its start to the one at or past its end, as an export takes whole cells.
    let cells = |a: i64, b: i64| (-(-b).div_euclid(side) - a.div_euclid(side)).to_string();
    trf("{w} × {h} cells", &[("w", &cells(e.min().x, e.max().x)), ("h", &cells(e.min().y, e.max().y))])
}

/// What a layer's tab says is in it, `n` things, as All layers counts them ([`layers::on_layer`]); what a Battle map lies on, on its Ground.
/// Of the Paper layer nothing: its sheet is told apart ([`Editor::paper_word`]).
fn layer_state(map: &fantasymapcraft_doc::Map, core: CoreKind, n: usize) -> String {
    match n {
        0 if core.is_paper() => String::new(),
        0 if core == CoreKind::BattleGround && crate::app::on_grass(map) => tr("grass").to_owned(),
        0 if core == CoreKind::BattleGround && map.settings().ground.is_some() => tr("rock").to_owned(),
        0 => tr("empty").to_owned(),
        n => n.to_string(),
    }
}

impl Editor {
    /// Draws the editor into `ui` (the whole window) and runs what its input asks for.
    pub fn ui(&mut self, ui: &mut Ui) {
        self.keys.follow_system(ui.ctx());
        // In a browser: what the frames before asked for, done between them.
        threads::take_turn();
        self.canvas.pin_lists();
        if let Some(parts) = self.parts.clone() {
            // Set each frame, so a map adopted since is watched too.
            self.session.watch_phases(Some(std::sync::Arc::<crate::app::parts::FrameParts>::clone(&parts)));
            parts.begin();
            self.frame(ui);
            parts.end();
        } else {
            self.frame(ui);
        }
        self.offer_lists();
        if let Some(told) = self.graphics_told.take() {
            // Beside what this same frame said of a failure, which would not be told again.
            match self.said.clone().filter(|(_, bad)| *bad) {
                Some((failed, _)) => self.warn(format!("{failed} {told}")),
                None => self.say(told),
            }
            ui.ctx().request_repaint();
        }
        if self.closed {
            self.write_settings();
        }
        if threads::waiting() {
            ui.ctx().request_repaint();
        }
    }

    /// The start screen's picture, the probes of recent files and a proposal, which the canvas's allowance leaves out.
    fn beside_canvas(&self) -> u64 {
        self.picture.counted_bytes().saturating_add(self.recent_probe_bytes()).saturating_add(self.proposals.counted_bytes())
    }

    /// The end of a frame: the tile lane's lists may take what it leaves, which is less than the canvas's allowance by all that was
    /// given out since that was set ([`crate::canvas::Canvas::offer_lists`], #1053).
    fn offer_lists(&mut self) {
        let grown = self.session.memory().surfaces.saturating_sub(self.canvas.allowance_surfaces);
        let beside = self.beside_canvas().saturating_sub(self.picture.counted);
        let since = self.reserved_out().saturating_add(grown).saturating_add(beside);
        let allowance = if self.canvas.allowance_reserved.is_some() { self.canvas.allowance_base.0.saturating_sub(since) } else { self.canvas.allowance() };
        self.canvas.offer_lists(allowance);
    }

    fn frame(&mut self, ui: &mut Ui) {
        // The frame builds no list and renders no tile: the tile lane does (counted if it did).
        let _frame = crate::canvas::on_frame();
        let ctx = ui.ctx().clone();
        if self.frame_cap_hz.is_some() {
            self.frame_start_ms = self.host.monotonic.now().as_secs_f64() * 1000.0;
        }
        if ctx.data(|d| d.get_temp::<Tokens>(egui::Id::unique("fantasymapcraft-theme"))).is_none() {
            // Ctrl + and − zoom the map; the text's size is chosen in the View menu.
            ctx.options_mut(|o| o.zoom_with_keyboard = false);
        }
        note_pointer(&ctx);
        library::name_symbols_on(self.kind().unwrap_or(fantasymapcraft_doc::MapKind::World));
        self.follow_settings(&ctx);
        self.canvas.select.finish_chord = self.keys.written(&ctx, "Cmd+Enter").map(|(_, said)| said).unwrap_or_default();
        icons::install(&ctx);
        self.settle();
        // A save or close said to wait for the engine's batches goes on once that was drawn.
        self.go_on_after_wait();
        // A quit asked during a Start's setup goes on once it has ended (R5 V8a).
        if self.quit_after_setup() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.poll_recent_probes(&ctx);
        self.packages_dropped(&ctx);
        self.packages_frame(&ctx);
        self.poll_recovery(&ctx);
        self.poll_file_writes(&ctx);
        self.poll_job();
        self.poll_agents();
        self.poll_library(&ctx);
        self.propose_frame(&ctx);
        // Box workers handed over by a canvas reset are let go as they exit.
        self.retired.retain(crate::canvas::select::Boxing::running);
        self.props.acted = false;
        // The start screen (R5 V8b): over an open map it hides the bars and the sheet, and only
        // New map and Open reach the keymap, so no editor key reaches the map behind it.
        let screen = self.screen_shown();
        // The start screen's picture goes with the screen (R5 V8c); a worker still running is kept,
        // and counted, until it exits.
        if !screen {
            self.picture.release();
            if self.picture.busy() {
                self.poll_picture(&ctx);
            }
        }
        self.search_pre_frame(&ctx);
        self.escape_dragged_row(&ctx);
        self.arrange_next(&ctx);
        self.copied_out(&ctx);
        self.poll_updates(&ctx);
        self.poll_browser(&ctx);
        if self.prompt.is_none() {
            // Copy takes the keys only for objects, never from a label's selected text; Paste only
            // what this editor's Copy wrote (another program's text is not an object paste).
            let objects = (!self.canvas.select.is_empty() || self.canvas.select.holding_click())
                && !ctx.plugin::<egui::text_selection::LabelSelectionState>().lock().has_selection();
            let written = self.clipboard.as_ref().map(|c| c.written.clone());
            // Ctrl Shift ↑ ↓ move a row of the tree of Layers, and only while one has the keyboard.
            let tree = self.tree_has_keyboard();
            let searching = self.search.is_some();
            // A command the screen holds back is said, once per press (rule 15); a chord typed into
            // a field stays the field's, unsaid.
            let (blocked, typing) = (std::cell::Cell::new(false), ctx.text_edit_focused());
            let gate = |id: &str, pasted: Option<&str>| match id {
                _ if screen => {
                    let ok = matches!(id, "file.new" | "file.open" | "focus.menus" | "view.shortcuts");
                    blocked.set(blocked.get() || (!ok && !typing));
                    ok
                }
                _ if searching => id == "edit.commands",
                "layers.move_up" | "layers.move_down" => tree,
                "edit.copy" => objects,
                "edit.paste" => pasted.is_none_or(|p| written.as_deref() == Some(p.replace("\r\n", "\n").as_str())),
                _ => true,
            };
            for command in self.keys.dispatch(&ctx, gate) {
                self.command(&command);
            }
            if blocked.get() {
                self.refuse_on_screen();
            }
        }
        // A copy's names on the system clipboard, so the desktop sends Ctrl V as a Paste (R5 V2f).
        if let Some(text) = self.clipboard.as_mut().and_then(|c| c.system.take()) {
            ctx.copy_text(text);
        }
        self.canvas.region_focus = None;

        egui::Panel::top("title-bar").exact_size(TITLE_BAR).show(ui, |ui| self.title_bar(ui));
        // A command run from the title bar may have shown or let go of the screen.
        let screen = self.screen_shown();
        let map_open = self.session.map().is_some();
        if map_open && !self.panels_hidden && !screen {
            let hold_rows = self.painting.is_open() || self.canvas.has_active_gesture() || ui.input(|i| i.pointer.any_down() || i.pointer.any_released());
            // Rows past a bar's first don't squeeze the map: in a low window, or with large text, the bar scrolls to them.
            let mut spare = (ctx.content_rect().height() * BARS - TITLE_BAR - CONTEXT_BAR - TRAY - TABS - STATUS).max(0.0);
            // In a low window the second row stays the map's until a tool needs it.
            let scale = (ui.text_style_height(&egui::TextStyle::Body) / 18.0).max(1.0);
            let second = context_row_step(ui);
            // What the bar has beside the button of Layers, which stands at its end with that of Properties.
            let wide = ctx.content_rect().width() - controls_width(ui, &[tr("Layers ›")]);
            let two = wide < bar_widths(self.kind()).one * scale && spare >= 2.0 * second;
            let mut room = |height: f32, row: f32| {
                let shown = height.min(row + spare);
                spare -= shown - row;
                shown
            };
            let least = CONTEXT_BAR + if two { second } else { 0.0 };
            let height = self.context_bar_height.max(least);
            let shown = room(height, CONTEXT_BAR);
            ctx.data_mut(|d| d.insert_temp(two_rows_id(), two));
            let needed = egui::Panel::top("context-bar").exact_size(shown).show(ui, |ui| self.bar_beside_the_panels(ui, shown, height)).inner.max(least);
            // Held, a frame with input asks for the next one, which may end the hold: none while
            // the pointer rests (#674).
            if (needed - height).abs() > 0.5 && (!hold_rows || ui.input(|i| !i.events.is_empty())) {
                if !hold_rows {
                    self.context_bar_height = needed;
                }
                ui.ctx().request_repaint();
            }
            let height = self.tray_height.max(TRAY);
            let shown = room(height, TRAY);
            let needed =
                egui::Panel::bottom("tool-tray").exact_size(shown).show(ui, |ui| rows(ui, "tool-tray", shown, height, |ui, frame| self.tray(ui, frame))).inner;
            if (needed - height).abs() > 0.5 && !hold_rows {
                self.tray_height = needed;
                // Another layer's tools are laid out again in this frame, so none is seen, or clicked, where it was.
                if self.tray_of != self.active_core() {
                    ui.ctx().request_discard("the tool tray's rows");
                }
                ui.ctx().request_repaint();
            }
            self.tray_of = self.active_core();
            egui::Panel::bottom("layer-tabs").exact_size(TABS).show(ui, |ui| self.tabs(ui));
        }
        let around = egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin::symmetric(8, 0));
        egui::Panel::bottom("status-line").exact_size(STATUS).frame(around).show(ui, |ui| self.status_line(ui));
        self.update_note_ui(ui);
        self.lacking_note_ui(ui);
        self.check_drafts();
        // A sheet left for another layer is drawn once more without the keyboard, which is how its fields keep what was typed.
        self.sheet_left = self.sheet_left.take().filter(|_| !screen && map_open);
        let left = self.sheet_left.clone().map(|s| {
            let focus = self.focus.take();
            if let Some(field) = focus.as_ref().and(ctx.memory(|m| m.focused())) {
                ctx.memory_mut(|m| m.surrender_focus(field));
            }
            (self.sheet.replace(s), focus, self.said_seq)
        });
        let entered = left.as_ref().and_then(|_| self.said.clone());
        self.note_tool();
        let sheet = self.sheet.is_some() && !screen;
        self.canvas.beside = 0.0;
        if sheet {
            let t = Tokens::get(&ctx);
            // Never narrower than `SHEET`, and the canvas keeps at least half the window beside it
            // (a window too narrow for both keeps the sheet's least width, as far as it goes).
            let least = SHEET.min(ui.available_width());
            let most = (ui.available_width() / 2.0).max(least);
            let width = self.sheet_width.unwrap_or(least).clamp(least, most);
            self.canvas.beside = width;
            let frame = egui::Frame::new().fill(t.card).inner_margin(theme::SHEET_MARGIN).stroke(egui::Stroke::new(1.0, t.card_border));
            // With hardly any room, as in a low window with large text, its edge goes no lower than what it is beside.
            let clip = ui.clip_rect();
            ui.set_clip_rect(clip.intersect(ui.available_rect_before_wrap().expand(1.0)));
            egui::Panel::right("sheet").exact_size(width).resizable(false).frame(frame).show(ui, |ui| {
                self.sheet_edge(ui, &t, ui.max_rect() + frame.total_margin(), width, (least, most));
                self.sheet_ui(ui);
            });
            ui.set_clip_rect(clip);
        }
        if let Some((sheet, focus, seq)) = left {
            (self.sheet, self.focus, self.sheet_left) = (sheet, focus, None);
            // What was kept is told before where the person went, so both are heard.
            if self.said_seq != seq
                && let (Some((kept, bad)), Some((then, worse))) = (self.said.clone(), entered)
            {
                self.set_said(format!("{kept} {then}"), bad || worse);
            }
            ctx.request_repaint();
        }
        if self.sheet.is_none() {
            self.sheet_seen = None;
        }
        self.settle_properties();
        self.settle_parts();
        self.canvas.search_open = self.search.is_some();
        // The canvas is another widget to egui once the sheet beside it is gone: what a control of the sheet closed it
        // for is given the keyboard in the next frame, as it is laid out then.
        let later = if sheet && self.sheet.is_none() { self.focus.take() } else { None };
        egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| self.central(ui));
        if later.is_some() && self.focus.is_none() {
            self.focus = later;
            ctx.request_repaint();
        }
        self.settle_left(&ctx);
        if !self.screen_shown() {
            self.picker_ui(&ctx);
            self.menu_ui(&ctx);
            self.search_ui(&ctx);
        }
        self.settle_crop(&ctx);
        self.prompts(&ctx);
        theme::ring_field(&ctx);
        crate::typing::after(&ctx);
        if let Some(why) = form::refused(&ctx) {
            self.warn(why);
        }
        self.open_started_with();
        self.say_label_note();
        self.say_steps_note();
        self.shown();
        self.withdrew = false;
        self.send_write(ctx.input(|i| i.time));
        // Work under way asks for the next frame: strokes drawing or drying, tiles to draw, edits
        // to commit, an export.
        let drawing = self.painting.is_open() || self.canvas.wants_frame;
        // While the disk is slow nothing but its answer is waited for there.
        let saving = !self.pending.is_empty() || self.disk.busy() || self.session.pending().any(|(_, s)| s != fantasymapcraft_engine::TxState::Open);
        if drawing
            || self.canvas.working
            || !self.retired.is_empty()
            || self.beside.running()
            || saving && !self.disk.slow
            || self.job.is_some()
            || self.agents.busy()
            || self.picture.busy()
            || self.library.working()
            || self.engine.busy()
        {
            self.repaint(&ctx, drawing);
        } else if saving {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    /// Asks for the next frame within the frame cap (decision C6): at once with no cap (vsync
    /// paces the frames); otherwise no sooner than the cap allows after this frame began, and at
    /// most [`BACKGROUND_HZ`] a second for work that draws no stroke (an export, a commit), so the
    /// editor never redraws as fast as the GPU allows.
    fn repaint(&self, ctx: &egui::Context, drawing: bool) {
        let now = self.frame_cap_hz.map_or(0.0, |_| self.host.monotonic.now().as_secs_f64() * 1000.0);
        match frame_wait(self.frame_cap_hz, drawing, self.frame_start_ms, now) {
            Some(ms) => ctx.request_repaint_after(std::time::Duration::from_secs_f64(ms / 1000.0)),
            None => ctx.request_repaint(),
        }
    }

    /// Takes a focus request for `f`: true once, on the frame it is due.
    pub(crate) fn take_focus(&mut self, f: Focus) -> bool {
        if self.focus == Some(f) {
            self.focus = None;
            return true;
        }
        false
    }

    fn title_bar(&mut self, ui: &mut Ui) {
        // The menus and the title take what the actions on the right leave. Both are laid out as they are read, so Tab and
        // a screen reader go through them in that order.
        let mut actions = vec![tr("Search"), tr("Undo"), tr("Redo"), tr("Export")];
        if title_has_history(ui) {
            actions.push(tr("History"));
        }
        actions.extend(self.automation_label());
        let actions = controls_width(ui, &actions) - ui.spacing().item_spacing.x;
        // The menus, the line after them, some of the map's name and all of its save state.
        // Without a map the program's name stands there, which gives way to nothing.
        let some = |title| text_width(ui, title).min(ui.spacing().interact_size.x);
        let name = self.session.map().and(self.shown_title()).map_or_else(|| text_width(ui, tr("FantasyMapCraft")), some);
        let gaps = 4.0 * ui.spacing().item_spacing.x + name;
        let need = menus_width(ui) + gaps + self.title_state_width(ui) + actions;
        let mut parts = |ui: &mut Ui| {
            let whole = egui::Rect::from_min_size(ui.max_rect().min, egui::vec2(need.max(ui.available_width()), ui.available_height()));
            let split = whole.right() - actions;
            // The same controls scrolled or not, so the one with the keyboard keeps it.
            let part = |id: &str, rect: egui::Rect| {
                egui::UiBuilder::new().scope_id(egui::Id::unique(("title bar", id))).max_rect(rect).layout(Layout::left_to_right(Align::Center))
            };
            ui.scope_builder(part("left", whole.with_max_x(split)), |ui| self.title_left(ui));
            ui.scope_builder(part("actions", whole.with_min_x(split)), |ui| self.title_actions(ui));
        };
        if need <= ui.available_width() {
            return parts(ui);
        }
        // Where not even that fits (large text, a small window) the bar scrolls sideways, and only there.
        egui::ScrollArea::horizontal().id_salt("title-bar").show(ui, |ui| {
            let keyboard = FocusInView::before(ui);
            parts(ui);
            keyboard.keep(ui, true);
        });
    }

    /// How wide the save state and its actions are in the title bar.
    fn title_state_width(&mut self, ui: &Ui) -> f32 {
        let Some(state) = self.title_state() else { return 0.0 };
        let actions: Vec<&str> = state.actions.iter().map(|a| a.label()).collect();
        let words = text_width(ui, &state.text) + self.changed_width(ui) + ui.spacing().item_spacing.x;
        words + if self.screen_shown() { 0.0 } else { controls_width(ui, &actions) }
    }

    /// How wide the word that the map's file was changed elsewhere is in the title bar, where it is there.
    fn changed_width(&self, ui: &Ui) -> f32 {
        let sign = ui.text_style_height(&egui::TextStyle::Body);
        if self.changed_elsewhere() { sign + text_width(ui, tr("Changed elsewhere")) + 2.0 * ui.spacing().item_spacing.x } else { 0.0 }
    }

    /// What the title bar calls automation, while it is on.
    fn automation_label(&self) -> Option<&'static str> {
        self.automation_on().then(|| if self.automation_clients().is_empty() { tr("Automation on") } else { tr("Automation connected") })
    }

    /// How a program is connected, for one who has never done it: what an assistant takes in its settings, and the command for a terminal.
    fn connect_ui(&mut self, ui: &mut Ui, t: &Tokens) {
        let (Some(settings), Some(line)) = (self.automation_settings(), self.automation_line()) else { return };
        let framed = |words: &str| egui::Button::new(RichText::new(words).color(t.text)).fill(t.raised).stroke(egui::Stroke::new(1.0, t.field_border));
        ui.horizontal(|ui| {
            ui.label("1.");
            if ui.add(framed(tr("Copy this for your assistant"))).on_hover_text(RichText::new(&settings).monospace().small()).clicked() {
                self.copy_out(ui.ctx(), settings.clone(), tr("Copied. Add it in your assistant's settings, as an MCP server."));
            }
        });
        ui.label(tr("2. Add it in your assistant's settings, as an MCP server."));
        ui.label(tr("3. Put your own folder where it says FOLDER: one it may read from, and one it may write to."));
        ui.add_space(4.0);
        ui.label(
            RichText::new(if cfg!(windows) { tr("Or as a command in PowerShell:") } else { tr("Or as a command in a terminal:") }).color(t.text_dim).small(),
        );
        ui.add(egui::Label::new(RichText::new(&line).monospace().small().color(t.text_dim)).wrap());
        if ui.add(framed(tr("Copy the command")).small()).clicked() {
            self.copy_out(ui.ctx(), line, tr("Copied the command that connects a program."));
        }
    }

    /// While automation is on, the title bar says so, and who is connected with which folders.
    fn automation_ui(&mut self, ui: &mut Ui) {
        let Some(text) = self.automation_label() else { return };
        let clients = self.automation_clients();
        let t = Tokens::get(ui.ctx());
        let (r, _) = egui::containers::menu::MenuButton::from_button(egui::Button::new(text)).config(theme::menus()).ui(ui, |ui| {
            ui.set_max_width(360.0);
            // A menu spreads its lines over its width: these are read, not chosen.
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                for c in &clients {
                    let words = if c.name.is_empty() { tr("A program is connected.").to_owned() } else { trf("{program} is connected.", &[("program", &c.name)]) };
                    ui.label(RichText::new(words).strong());
                    ui.label(trf("Reads files in {folders}", &[("folders", &c.read_roots.join(", "))]));
                    ui.label(trf("Writes files in {folders}", &[("folders", &c.write_roots.join(", "))]));
                }
                if clients.is_empty() {
                    ui.label(RichText::new(tr("No program is connected.")).strong());
                    self.connect_ui(ui, &t);
                }
                let may = if clients.is_empty() {
                    tr("A connected program can change the open map and how this window looks. It cannot open, save or close maps, undo your work or unlock it.")
                } else if clients.len() > 1 {
                    tr("They can change the open map and how this window looks. They cannot open, save or close maps, undo your work or unlock it.")
                } else {
                    tr("It can change the open map and how this window looks. It cannot open, save or close maps, undo your work or unlock it.")
                };
                ui.add_space(4.0);
                ui.label(may);
            });
            if self.session.map().is_some() && !self.screen_shown() {
                ui.separator();
                let about = tr("Automation cannot change, move, delete or unlock anything that is on the map now, painted land and ground colours too. It can still add things, over them too, and change the look of the whole map. Locked woods do not clear a path for new roads. Undo takes the lock away.");
                if self.locked_for_automation() {
                    if ui.button(tr("Unlock it again")).on_hover_text(tr("Unlocks what was locked here.")).clicked() {
                        ui.close();
                        self.unlock_after_automation();
                    }
                } else if ui.button(tr("Lock what is on the map now")).on_hover_text(about).clicked() {
                    ui.close();
                    self.lock_for_automation();
                }
            }
            ui.separator();
            if ui.button(tr("Stop automation")).clicked() {
                ui.close();
                self.stop_automation();
            }
        });
        // Ringed over its edge: an edge of its own would make it wider than the bar reckons with.
        ui.painter().rect_stroke(r.rect, t.r(), egui::Stroke::new(1.5, t.accent), egui::StrokeKind::Inside);
        ui.ctx().accesskit_node_builder(r.id, |n| n.set_live(egui::accesskit::Live::Polite));
    }

    fn title_actions(&mut self, ui: &mut Ui) {
        // Over the start screen the map behind is left as it is (R5 V8b).
        let map = self.session.map().is_some() && !self.screen_shown();
        let search_open = self.search.is_some();
        let search = self.keys.hint(panel_button(ui, tr("Search"), search_open, false, map), "edit.commands");
        search.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, map, search_open, tr("Search map and commands")));
        self.search_anchor = Some(search.rect);
        if search.clicked() {
            if search_open {
                self.close_search(ui.ctx(), true);
            } else {
                self.open_search();
            }
        }
        if title_has_history(ui) && panel_button(ui, tr("History"), self.sheet == Some(Sheet::History), false, map).clicked() {
            self.command("view.history");
        }
        let [undo, redo] = [false, true].map(|redo| self.takes_next(redo));
        let r = ui.add_enabled(map, egui::Button::new(tr("Undo")));
        if self.keys.hint_of(r, "edit.undo", undo.as_ref().map(|u| u.said.as_str())).clicked() {
            self.undo();
        }
        let r = ui.add_enabled(map, egui::Button::new(tr("Redo")));
        if self.keys.hint_of(r, "edit.redo", redo.as_ref().map(|r| r.said.as_str())).clicked() {
            self.redo();
        }
        if self.keys.hint(ui.add_enabled(map, egui::Button::new(tr("Export"))), "file.export").clicked() {
            self.open_sheet(Sheet::Export);
        }
        self.automation_ui(ui);
    }

    fn title_menus(&mut self, ui: &mut Ui, bar: &mut menu_bar::Menus) {
        // Over the start screen only New map, Open, Quit, the theme and Help (R5 V8b).
        let screen = self.screen_shown();
        let map = self.session.map().is_some() && !screen;
        let file = menu_bar::menu(ui, bar, tr("File"), |ui| {
            for (id, label, enabled) in [
                ("file.new", "New map…", true),
                ("file.open", "Open map…", true),
                ("file.close", "Close", map),
                ("file.save", "Save", map),
                ("file.save_as", "Save as…", map),
                ("file.export", "Export…", map),
            ] {
                if self.menu_item(ui, id, label, enabled) {
                    ui.close();
                }
            }
            ui.separator();
            if self.menu_item(ui, "file.packages", "Asset packages…", true) {
                ui.close();
            }
            if self.may_automate() {
                ui.separator();
                let on = self.automation_on();
                let r = ui.button(if on { tr("Stop automation") } else { tr("Let automation connect") });
                let r = if on { r } else { r.on_hover_text(Editor::automation_allows()) };
                if !on {
                    ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(Editor::automation_allows()));
                }
                if r.clicked() {
                    ui.close();
                    if on { self.stop_automation() } else { self.start_automation(ui.ctx()) }
                }
            }
            if !crate::app::IN_A_PAGE {
                ui.separator();
                if ui.button(tr("Quit")).clicked() {
                    ui.close();
                    if self.request_quit() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
        });
        if self.take_focus(Focus::Menus) {
            file.request_focus();
        }
        menu_bar::menu(ui, bar, tr("Edit"), |ui| {
            let (undo, redo) =
                (self.session.history().undo_steps().next().is_some() || !self.pending.is_empty(), self.session.history().redo_steps().next().is_some());
            let layer = self.active_core().map(|core| tr(core.english_name())).filter(|_| map);
            let all = layer.map_or_else(|| tr("Select all in the layer").to_owned(), |layer| trf("Select all in {layer}", &[("layer", layer)]));
            let like = self.like_words();
            for (id, label, enabled) in [
                ("edit.undo", tr("Undo"), map && undo),
                ("edit.redo", tr("Redo"), map && redo),
                ("edit.select_all", &all, map),
                ("edit.select_like", &like, map && !self.canvas.select.is_empty()),
                ("edit.select_none", tr("Select none"), map && !self.canvas.select.is_empty()),
                ("edit.crop", tr("Crop to the map…"), map),
                ("tool.eraser", tr("Eraser"), map && self.eraser_here().is_some()),
                ("edit.arrangements", tr("Arrangements…"), map),
                ("edit.commands", tr("Search…"), !screen),
                ("edit.all_commands", tr("All commands…"), !screen),
            ] {
                let r = self.keys.button(ui, enabled, RichText::new(label), id);
                let takes = match id {
                    "edit.undo" => self.takes_next(false),
                    "edit.redo" => self.takes_next(true),
                    _ => None,
                };
                let r = match takes {
                    Some(takes) => self.keys.hint_of(r, id, Some(&takes.said)),
                    None => r,
                };
                if r.clicked() {
                    self.command(id);
                    ui.close();
                }
            }
        });
        menu_bar::menu(ui, bar, tr("View"), |ui| {
            for (id, label) in [
                ("view.history", "History"),
                ("view.zoom_in", "Zoom in"),
                ("view.zoom_out", "Zoom out"),
                ("view.fit", "Fit the map"),
                ("view.hide_panels", "Hide panels"),
            ] {
                if self.menu_item(ui, id, label, map || (id == "view.history" && !screen)) {
                    ui.close();
                }
            }
            if theme::menu_choice(ui, self.layers.dim, map, false, tr("Dim other layers")).clicked() {
                self.command("view.dim_layers");
                ui.close();
            }
            if theme::menu_choice(ui, self.peeks(), map && self.paper_hides(), false, tr("Look under the rolled paper")).clicked() {
                self.command("view.peek_roll");
                ui.close();
            }
            if theme::menu_choice(ui, self.snap_to_grid(), map && self.kind() == Some(fantasymapcraft_doc::MapKind::Battle), false, tr("Snap to grid"))
                .clicked()
            {
                self.command("view.snap");
                ui.close();
            }
            ui.separator();
            let looks = self.appearance();
            for kind in ThemeKind::ALL {
                if theme::menu_choice(ui, looks.theme == kind, true, true, tr(kind.english())).clicked() {
                    self.set_setting("appearance.theme", serde_json::json!(kind));
                    ui.close();
                }
            }
            ui.separator();
            if theme::menu_choice(ui, looks.less_motion, true, false, tr("Less motion")).clicked() {
                self.set_setting("appearance.less_motion", serde_json::json!(!looks.less_motion));
                ui.close();
            }
            let languages = crate::i18n::offered();
            if !languages.is_empty() {
                let now = self.registry.settings().get().general.language;
                ui.menu_button(tr("Language"), |ui| {
                    for (language, name) in languages {
                        if theme::menu_choice(ui, now == language, true, true, tr(name)).clicked() {
                            self.set_setting("general.language", serde_json::json!(language));
                            ui.close();
                        }
                    }
                });
            }
            ui.menu_button(tr("Text size"), |ui| {
                for percent in theme::TEXT_SIZES {
                    let label = trf("{percent} %", &[("percent", &percent.to_string())]);
                    if theme::menu_choice(ui, looks.text_size == percent, true, true, &label).clicked() {
                        self.set_setting("appearance.text_size", serde_json::json!(percent));
                        ui.close();
                    }
                }
            });
        });
        let help = menu_bar::menu(ui, bar, tr("Help"), |ui| self.help_menu(ui));
        if std::mem::take(&mut self.help.back) {
            help.request_focus();
        }
    }

    fn title_left(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        let mut bar = std::mem::take(&mut self.menu_bar);
        menu_bar::show(ui, &mut bar, &menu_names(), |ui, bar| self.title_menus(ui, bar));
        self.menu_bar = bar;
        ui.separator();
        if let (Some(map), Some(title)) = (self.session.map(), self.shown_title()) {
            let kind = map.kind().english();
            // The save state is always readable: the kind, then the file, then the name's end, give way to it.
            let title = RichText::new(title).strong();
            let file = self.file_beside_title();
            let beside = [file.as_deref(), Some(tr(kind))].map(|text| text.map(|text| RichText::new(text).color(t.text_dim)));
            let width = |text: &RichText| {
                let text = egui::WidgetText::from(text.clone());
                text.into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body).size().x + ui.spacing().item_spacing.x
            };
            let mut room = ui.available_width() - self.title_state_width(ui) - width(&title);
            let whole = room >= 0.0;
            let shown = beside.map(|text| {
                text.filter(|text| {
                    room -= width(text);
                    room >= 0.0
                })
            });
            ui.scope(|ui| {
                let most = ui.available_width() - self.title_state_width(ui);
                ui.set_max_width(if whole { ui.available_width() } else { most.max(ui.spacing().interact_size.x) });
                ui.add(egui::Label::new(title).truncate());
            });
            for text in shown.into_iter().flatten() {
                ui.label(text);
            }
            self.save_state_ui(ui, &t);
        } else {
            ui.label(RichText::new(tr("FantasyMapCraft")).strong());
        }
    }

    /// What the title bar says about saving (D170) and its actions. The words carry the state
    /// (never colour alone); the label is a live region, polite for a change and assertive for a
    /// failure (rule 21), and its tooltip names the file or explains recovery.
    fn save_state_ui(&mut self, ui: &mut Ui, t: &Tokens) {
        let Some(mut state) = self.title_state() else { return };
        // Over the start screen the map behind is left as it is: its state is shown, not its actions.
        if self.screen_shown() {
            state.actions.clear();
        }
        let colour = if state.bad {
            t.danger
        } else if state.text == tr("Saving…") || state.text == tr("Making your map…") || state.text == tr("Edited, not saved") || state.text == tr("Not saved")
        {
            t.pending
        } else {
            t.success
        };
        // The actions keep their room: the words are cut short before them (the tooltip and the
        // accessible name keep the whole text).
        let spacing = ui.spacing().item_spacing.x + 2.0 * ui.spacing().button_padding.x;
        let font = egui::TextStyle::Button.resolve(ui.style());
        let actions: f32 = state.actions.iter().map(|a| ui.painter().layout_no_wrap(a.label().to_owned(), font.clone(), t.text).size().x + spacing).sum();
        let room = actions + self.changed_width(ui);
        let r = ui
            .scope(|ui| {
                ui.set_max_width((ui.available_width() - room).max(0.0));
                ui.add(egui::Label::new(RichText::new(&state.text).color(colour)).truncate())
            })
            .inner;
        let live = if state.bad { egui::accesskit::Live::Assertive } else { egui::accesskit::Live::Polite };
        ui.ctx().accesskit_node_builder(r.id, |n| n.set_live(live));
        if let Some(tip) = &state.tip {
            ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(tip.as_str()));
        }
        r.on_hover_text(state.tip.clone().unwrap_or_else(|| state.text.clone()));
        if self.changed_elsewhere() {
            // Beside the state for as long as nothing was done about it; the message line told of it when it was found.
            warning_sign(ui, t.pending);
            let tip = tr("Another program or computer changed this map's file. Save asks what to do.");
            let r = ui.label(RichText::new(tr("Changed elsewhere")).color(t.pending));
            ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(tip));
            r.on_hover_text(tip);
        }
        for action in state.actions {
            if ui.button(action.label()).clicked() {
                use crate::app::TitleAction;
                match action {
                    TitleAction::Retry => self.retry_file(),
                    // The journal's Retry (row 1, R5 V3d): decides the edit in doubt.
                    TitleAction::Resolve => self.resolve_journal(),
                    TitleAction::SaveElsewhere | TitleAction::SaveAs => self.save(true),
                }
            }
        }
    }

    /// A menu entry for an editor command, with its shortcut; whether it ran.
    fn menu_item(&mut self, ui: &mut Ui, id: &str, label: &'static str, enabled: bool) -> bool {
        if self.keys.button(ui, enabled, RichText::new(tr(label)), id).clicked() {
            self.command(id);
            return true;
        }
        false
    }

    /// The context bar with the buttons of the side panel, Layers and Properties, at the right end of its first row. They are no part of
    /// what the bar holds: that wraps beside them, its later rows under them, and changes with the tool; they stay where they are, right
    /// over the panel they open. Only where they would take near half of the bar (large text in a small window) they come last in it.
    fn bar_beside_the_panels(&mut self, ui: &mut Ui, shown: f32, height: f32) -> f32 {
        /// What any of the bar's controls that stand together fit in.
        const LATER_ROW: f32 = 300.0;
        let whole = ui.max_rect();
        let wide = side_buttons_width(ui);
        if wide > 0.42 * whole.width() {
            ui.data_mut(|d| d.insert_temp(first_row_id(), FirstRow { ends: whole.right(), whole: whole.right(), with_buttons: true }));
            return rows(ui, "context-bar", shown, height, |ui, frame| self.context_bar(ui, frame));
        }
        let row = CONTEXT_BAR - (shown - whole.height()).max(0.0);
        let buttons = egui::Rect::from_min_max(egui::pos2(whole.right() - wide, whole.top()), egui::pos2(whole.right(), whole.top() + row));
        let ends = buttons.left() - ui.spacing().item_spacing.x;
        // Where the bar scrolls, its later rows end there too: its scroll bar stands beside the buttons, not under them.
        // But for the narrowest windows, where a row beside the buttons is too short for some of the bar's controls.
        let later = if height > shown && ends - whole.left() >= LATER_ROW { ends } else { whole.right() };
        ui.data_mut(|d| d.insert_temp(first_row_id(), FirstRow { ends, whole: later, with_buttons: false }));
        let bar = egui::UiBuilder::new().max_rect(whole.with_max_x(ends));
        let needed = ui.scope_builder(bar, |ui| rows(ui, "context-bar", shown, height, |ui, frame| self.context_bar(ui, frame))).inner;
        let at = egui::UiBuilder::new().scope_id(egui::Id::unique("side panel buttons")).max_rect(buttons).layout(Layout::left_to_right(Align::Center));
        ui.scope_builder(at, |ui| self.side_buttons(ui));
        needed
    }

    /// The context bar; returns the height its rows need, which depends on the width and what it
    /// shows, never on the height it was given.
    fn context_bar(&mut self, ui: &mut Ui, frame: f32) -> f32 {
        let t = Tokens::get(ui.ctx());
        let row_step = context_row_step(ui);
        let panel = ui.max_rect();
        // A row has what the panel's `frame` leaves of the bar's height, as it had before the bar
        // wrapped.
        let row_height = CONTEXT_BAR - frame;
        let layout = Layout::left_to_right(Align::Center).with_main_wrap(true);
        let bar = ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), row_height), layout, |ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            ui.spacing_mut().item_spacing.y = row_step - row_height;
            let end = panel.left() + later_row(ui);
            ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                n.set_role(egui::accesskit::Role::Toolbar);
                n.set_label(tr("Context bar"));
                // The bar's own rectangle, whatever its controls take.
                let (min, max) = (panel.min, egui::pos2(end, panel.bottom()));
                n.set_bounds(egui::accesskit::Rect { x0: min.x.into(), y0: min.y.into(), x1: max.x.into(), y1: max.y.into() });
            });
            let core = self.active_core();
            let tight = ui.available_width() + controls_width(ui, &[tr("Properties ›")]) < bar_widths(self.kind()).wide;
            if tight {
                (ui.spacing_mut().item_spacing.x, ui.spacing_mut().button_padding.x) = CLOSE;
            }
            // The opacity of the layer new content goes into (R5 V3f, Q7).
            if self.steps.active.is_none_or(StepsKind::draws) {
                self.context_opacity(ui, tight);
            }
            if self.steps.active == Some(StepsKind::Outline) {
                self.outline_bar(ui);
            } else if let Some(kind) = self.steps.active {
                let focus = self.take_focus(Focus::ContextBar);
                let mut bar_focused = false;
                ui.label(RichText::new(self.steps_name(kind)).strong());
                let into = self
                    .session
                    .view()
                    .0
                    .filter(|_| kind.draws())
                    .and_then(|m| m.layer(if self.outlining_lake() { CoreKind::WorldWater } else { self.drawn_core(kind, m.kind()) }))
                    // Rooms, walls and houses are of the tab, not of a layer of one's own.
                    .map(|c| match kind {
                        StepsKind::Room | StepsKind::BattleWall | StepsKind::Opening | StepsKind::Cut | StepsKind::Split | StepsKind::Houses => tr(c.kind.english_name()).to_owned(),
                        _ => self.worked_name(c.kind),
                    });
                if let Some(into) = into {
                    // Inside a room an area drawn on the Ground tab goes on its floor (`surface.draw`).
                    let auto = kind == StepsKind::Area && self.area_core() == CoreKind::BattleGround;
                    // A room's floor goes into the one, its walls into the other.
                    let into = if kind == StepsKind::Room { trf("{floors} and {walls}", &[("floors", tr("Floors")), ("walls", &into)]) } else { into };
                    into_label(ui, &t, &into, |into| {
                        trf(if auto { "Into: {layer}, or Floors inside a room" } else { "Into: {layer}" }, &[("layer", into)])
                    });
                    if matches!(kind, StepsKind::Room | StepsKind::BattleWall | StepsKind::Opening | StepsKind::Table | StepsKind::Cave | StepsKind::Tunnel) {
                        bar_group(ui, 0.0);
                    }
                } else {
                    ui.skip_ahead_auto_ids(1);
                }
                let mut focus_given = false;
                let rect = self.draws_rect();
                match kind {
                    StepsKind::Road => {
                        let mut class = self.road_class();
                        let kind = self.kind().unwrap_or(fantasymapcraft_doc::MapKind::World);
                        let (said, focused) = steps::road_class_picker(ui, &t, kind, &mut class, focus, &mut |ui, class| self.picture_of_road(ui, class));
                        if said.is_some() {
                            self.steps.road_class = class;
                        }
                        bar_focused |= focused;
                        focus_given = true;
                        if let Some(said) = said {
                            self.say(said);
                        }
                        bar_focused |= self.line_width_bar(ui, false, false);
                    }
                    StepsKind::River => {
                        bar_focused |= self.line_width_bar(ui, true, focus);
                        focus_given = true;
                    }
                    StepsKind::Realm => {
                        let swatches = steps::realm_palette_swatches(self.session.look(), &self.map_changes(), self.session.packs());
                        let (said, focused) = steps::realm_colour_picker(ui, &t, &swatches, &mut self.steps.realm_colour, focus);
                        bar_focused |= focused;
                        focus_given = true;
                        if let Some(said) = said {
                            self.say(said);
                        }
                    }
                    StepsKind::Fill => {
                        let none = self.kind().is_none_or(|k| !library::has_area_slot(&self.asked_packs(), library::mode_of(k)));
                        let summary = if none {
                            RichText::new(tr("No package here has symbols for filling areas.")).color(t.text_dim)
                        } else if self.steps.mix.is_empty() {
                            RichText::new(tr("No symbols chosen")).color(t.text_dim)
                        } else {
                            RichText::new(mix::summary(&self.steps.mix)).color(t.text)
                        };
                        bar_wrapped_label(ui, summary);
                        let open = self.sheet == Some(Sheet::Symbols);
                        let pick = panel_button(ui, tr("Symbols…"), open, false, true);
                        if focus && !focus_given {
                            pick.request_focus();
                            focus_given = true;
                        }
                        bar_focused |= pick.has_focus();
                        if pick.clicked() {
                            if open {
                                self.close_sheet();
                            } else {
                                self.open_sheet(Sheet::Symbols);
                            }
                        }
                        // How to use the tool gives way to its numbers, and where a row is full they go on in the next.
                        bar_focused |= self.fill_density_number(ui, Some(DENSITY_SLIDER));
                        bar_focused |= self.next_size_bar(ui);
                    }
                    StepsKind::Area => {
                        let map = self.kind().unwrap_or(fantasymapcraft_doc::MapKind::City);
                        let shapes = map == fantasymapcraft_doc::MapKind::Battle && !self.draws_pool();
                        if shapes {
                            bar_focused |= self.shape_picker(ui, &t, focus);
                        }
                        let (said, focused) = steps::area_picker(ui, &t, map, &mut self.steps, (focus && !shapes, rect));
                        bar_focused |= focused;
                        focus_given = true;
                        if let Some(said) = said {
                            self.say(said);
                        }
                        if self.draws_pool() {
                            // Its edge is the Water brush's.
                            bar_group(ui, controls_width(ui, &[tr("Roughness"), "100 %"]) + layers::TIGHT_RAIL);
                            bar_focused |= self.biome_roughness(ui, Some(layers::TIGHT_RAIL));
                        }
                    }
                    StepsKind::Houses => {
                        bar_focused |= self.houses_bar(ui, &t, focus);
                        focus_given = true;
                    }
                    StepsKind::Pier => {
                        bar_focused |= self.pier_bar(ui, focus);
                        focus_given = true;
                    }
                    StepsKind::Wall => {
                        let mut round = !self.steps.wall_open;
                        let r = ui.checkbox(&mut round, tr("Round the town"));
                        let r = r.on_hover_text(tr("Closes the wall from its last point back to its first. Off, the wall ends at both ends."));
                        if focus && !focus_given {
                            r.request_focus();
                            focus_given = true;
                        }
                        bar_focused |= r.has_focus();
                        if r.changed() {
                            self.steps.wall_open = !round;
                            self.say(tr(if round { "The wall goes round the town." } else { "The wall is open at its ends." }));
                        }
                    }
                    StepsKind::Room
                    | StepsKind::BattleWall
                    | StepsKind::Opening
                    | StepsKind::Erase
                    | StepsKind::Join
                    | StepsKind::Cut
                    | StepsKind::Split
                    | StepsKind::Restyle
                    | StepsKind::Cave
                    | StepsKind::Tunnel
                    | StepsKind::Table => {
                        let (focused, given) = self.battle_bar(ui, &t, kind, focus);
                        bar_focused |= focused;
                        focus_given |= given;
                    }
                    StepsKind::Measure => {
                        let (focused, given) = self.measure_bar(ui, focus);
                        bar_focused |= focused;
                        focus_given |= given;
                    }
                    StepsKind::LandPolygon | StepsKind::Outline | StepsKind::LandArea => {}
                }
                if !kind.acts_at_once() && !rect {
                    let n = self.steps.points.len();
                    let can_finish = n >= self.steps.least_points();
                    let count = trf(if can_finish { "{n} points; Enter finishes" } else if n == 1 { "{n} point" } else { "{n} points" }, &[("n", &n.to_string())]);
                    // The count has its room from the first point on, as wide as it gets (or what its
                    // row has left beside the buttons, cut short there, whole on
                    // hover): nothing after it moves as points come, so the rows, the buttons and the
                    // canvas hold still under the next click (#674).
                    let longest = text_width(ui, trf("{n} points; Enter finishes", &[("n", &n.max(888).to_string())]));
                    let least = text_width(ui, trf("{n} points", &[("n", &n.max(888).to_string())]));
                    // Finish, Remove last point and Put away stay together, the count beside them.
                    let ends = controls_width(ui, &[tr(kind.finish_label()), tr("Remove last point"), tr("Put away")]);
                    if least > ui.max_rect().width() {
                        bar_wrapped_label(ui, count);
                    } else {
                        wrap_if_needed(ui, least + ends);
                        let after = ends + self.about_room(ui);
                        let room = longest.min(ui.available_size_before_wrap().x - after - NAME_GAP).max(least);
                        name_gap(ui);
                        ui.allocate_ui_with_layout(egui::vec2(room, ui.spacing().interact_size.y), Layout::left_to_right(Align::Center), |ui| {
                            ui.set_min_width(room);
                            ui.add(egui::Label::new(count).truncate())
                        });
                    }
                    wrap_if_needed(ui, ends);
                    let finish = ui.add_enabled(can_finish, egui::Button::new(tr(kind.finish_label()))).on_hover_text(tr("Enter on the map"));
                    if focus && !focus_given && can_finish {
                        finish.request_focus();
                        focus_given = true;
                    }
                    bar_focused |= finish.has_focus();
                    if finish.clicked() {
                        self.finish_steps();
                    }
                    let remove = ui.add_enabled(!self.steps.points.is_empty(), egui::Button::new(tr("Remove last point")));
                    if focus && !focus_given && !self.steps.points.is_empty() {
                        remove.request_focus();
                        focus_given = true;
                    }
                    bar_focused |= remove.has_focus();
                    if remove.clicked() {
                        self.remove_steps_point();
                    }
                }
                bar_group(ui, controls_width(ui, &[tr("Put away")]));
                let done = put_away(ui, tr("Puts the tool away; points not finished are dropped. Escape on the map does the same."));
                if focus && !focus_given {
                    done.request_focus();
                }
                bar_focused |= done.has_focus();
                if done.clicked() {
                    self.cancel_steps();
                }
                if bar_focused {
                    self.canvas.region_focus = Some(Focus::ContextBar);
                }
                let hint = if rect {
                    tr("Drag from corner to corner, with Shift for a square; or click two corners, or Space at each. Escape cancels.")
                } else if kind == StepsKind::Fill {
                    tr("Drag to lasso an area, or click or Space for points and Enter to fill; Backspace removes; Escape cancels.")
                } else if kind == StepsKind::Houses {
                    tr("Click a street for all of it, or drag along a part of it; Space at the cursor; Escape ends.")
                } else if kind == StepsKind::Opening {
                    tr("Click a wall, on the side it is to face, or Space at the cursor; Alt and an arrow slides or turns the last one; Escape ends.")
                } else if kind == StepsKind::Erase {
                    tr("Click what to delete, or Space at the cursor; one undo brings it back; Escape ends.")
                } else if kind == StepsKind::Join {
                    tr("Click two rooms, or Tab to each and press Enter, to join them; Escape ends.")
                } else if kind == StepsKind::Table {
                    tr("Click where the table stands, or Space at the cursor; Escape ends.")
                } else if kind == StepsKind::Restyle {
                    tr("Click a wall for its material, or inside a room for its floor; Space at the cursor; Escape ends.")
                } else if kind == StepsKind::Measure {
                    tr("Click or Space for points, or drag along a way; Enter says it and the next point starts anew; Backspace removes; Escape ends.")
                } else if kind == StepsKind::LandArea {
                    tr("Drag round the area, or place points by click or Space; Enter ends; Escape goes back.")
                } else if kind.accepts_lasso() {
                    tr("Drag to draw, or click or Space to place a point; double-click or Enter ends; Backspace removes; Escape cancels.")
                } else {
                    tr("Click or Space to place a point; double-click or Enter ends; Backspace removes; Escape cancels.")
                };
                // What is measured takes the hint's place, last, so the buttons hold still as it changes.
                let room = self.about_room(ui);
                match self.measuring() {
                    Some(measured) => drop(bar_text(ui, RichText::new(measured).strong(), room)),
                    None => self.bar_hint(ui, tr(self.steps_hint(kind)), t.text_dim, hint, room),
                }
            } else if let Some(brush) = self.painting.brush.filter(|b| b.sprays()) {
                self.spray_bar(ui, brush);
            } else if let Some(brush) = self.painting.brush.filter(|b| b.washes() && *b != Brush::Biome) {
                self.wash_bar(ui, brush);
            } else if self.painting.brush == Some(Brush::Biome) {
                self.biome_bar(ui, Brush::Biome);
            } else if let Some(eraser) = self.painting.brush.filter(|b| b.is_eraser()) {
                self.eraser_bar(ui, eraser);
            } else if let Some(brush) = self.painting.brush {
                self.brush_bar(ui, brush);
            } else if let Some(slot) = self.placing.clone() {
                let label = library::slot_label(&slot);
                bar_wrapped_label(ui, RichText::new(trf("Place: {symbol}", &[("symbol", &label)])).strong());
                if let Some(kind) = self.kind() {
                    let target = self.symbol_core(&slot, kind);
                    into_label(ui, &t, &self.worked_name(target), |layer| trf("Into: {layer}", &[("layer", layer)]));
                }
                if self.can_face_street() {
                    let mut face = self.face_street;
                    let r = ui.checkbox(&mut face, tr("Face the nearest street"));
                    if r.on_hover_text(tr("Turns the building's front to the street beside it and stands it at the street's edge.")).changed() {
                        self.face_street = face;
                    }
                }
                self.next_size_bar(ui);
                self.next_colour_menu(ui, &t, tr("Colour"));
                if put_away(ui, tr("Puts the symbol away. Escape on the map does the same.")).clicked() {
                    self.disarm_symbol();
                }
                let hint = tr(crate::app::PLACE_HINT);
                self.bar_hint(ui, hint, t.text_dim, hint, self.about_room(ui));
            } else if self.labeling.is_some() {
                self.label_bar(ui);
            } else if self.generating() {
                self.generate_bar(ui);
            } else if self.dressing() {
                self.dress_bar(ui);
            } else if self.tracing() {
                self.reference_bar(ui, &t);
            } else if self.select_in_hand() {
                // Select in hand: its shape switch (Q2, V2d).
                let focus = self.take_focus(Focus::ContextBar);
                let (said, focused) = self.canvas.select.bar(ui, &t, focus);
                if focused {
                    self.canvas.region_focus = Some(Focus::ContextBar);
                }
                if let Some(said) = said {
                    self.say(said);
                }
                let hint = match self.canvas.select.rooms().len() {
                    0 => self.canvas.select.settings.mode.hint(&self.canvas.select.finish_chord),
                    1 if self.canvas.select.ids().is_empty() => tr("Drag the room to move it. Drag a square to resize it.").to_owned(),
                    _ => tr("Drag one of them to move them all.").to_owned(),
                };
                self.bar_hint(ui, &hint, t.text_dim, &hint, self.about_room(ui));
            } else if let Some(core) = core {
                bar_wrapped_label(ui, RichText::new(trf("{layer} layer", &[("layer", tr(core.english_name()))])).strong());
                let hint = match core {
                    CoreKind::WorldPaper | CoreKind::CityPaper => tr("Choose the paper the map is drawn on with Set paper below."),
                    CoreKind::WorldLand => {
                        tr("Paint land with the Land brush (B) and take it away with the Eraser (X) for sea, bays and lakes, or fill land by placing the points of a polygon.")
                    }
                    CoreKind::WorldWater => {
                        tr("Draw a river with Paint river, or place its points with River by points, or choose a symbol from Symbols below.")
                    }
                    CoreKind::CityWater => tr("Draw a river by placing points with River by points, or choose a symbol from Symbols below."),
                    CoreKind::WorldTerrain => {
                        tr("Spray mountains, hills, trees or chosen symbols with the brushes, place one from Symbols, or fill an area with Fill with symbols.")
                    }
                    CoreKind::WorldFinish | CoreKind::CityFinish => tr("Place a compass or other symbol from Symbols, or add a scale bar and a frame below."),
                    CoreKind::WorldPlaces => tr("Draw a road, trail or sea route with Road, or choose a symbol from Symbols below."),
                    CoreKind::CityGround => tr("Spray trees with the Forests brush, place one from Symbols, or fill an area with Fill with symbols."),
                    CoreKind::CityStreets => tr("Draw a street by placing its points with Street below."),
                    CoreKind::CityWalls => {
                        tr("Draw a town wall with Wall below: its towers and gates come with it. Or place a piece of wall, a tower or a gate from Symbols.")
                    }
                    CoreKind::CityBuildings => tr("Line streets with Houses below, or place a church, a hall or a single house from Symbols."),
                    CoreKind::WorldRealms => tr("Draw a realm by placing the points of a polygon with Realm below."),
                    CoreKind::WorldNames | CoreKind::CityNames => tr("Name a place with Name below: click where the name goes and type it."),
                    CoreKind::BattleNotes => {
                        tr("Number every room with Number rooms below, or write a note or a number with Note: click where it goes and type it.")
                    }
                    CoreKind::BattleGround => tr("Paint grass, earth, bog or stone with the Ground brush, dig a cave with Cave, or draw paving with Area below."),
                    CoreKind::BattleWater => tr("Paint a stream with the Water brush, or draw a pool with Pool below."),
                    CoreKind::BattleTerrain => tr("Paint a cliff with the Cliff brush, spray rocks with the Rocks brush, or place them and what grows low below."),
                    CoreKind::BattleFloors => tr("Draw a room with Room below, or an area of floor with Area."),
                    CoreKind::BattleWalls => tr("Draw a room or a wall below, and put doors and windows in walls with Door or window."),
                    CoreKind::BattleProps => tr("Place furniture and things from Symbols, or a table with its chairs with Table below."),
                    CoreKind::BattleTrees => tr("Spray trees with the Forests brush, place one from Symbols, or fill an area with Fill with symbols."),
                    _ => tr("This layer has no tools yet."),
                };
                bar_text(ui, RichText::new(hint).color(t.text_dim), self.about_room(ui));
            }
            // The selection's summary (R5 V2f).
            self.context_properties(ui);
            if first_row(ui).is_none_or(|r| r.with_buttons) {
                let wide = side_buttons_width(ui);
                wrap_if_needed(ui, wide);
                ui.add_space((ui.available_size_before_wrap().x - wide).max(0.0));
                self.side_buttons(ui);
            }
            // The last row's foot, however tall its rows and however they were wrapped.
            ui.cursor().bottom()
        });
        (bar.inner - panel.top()).max(row_height) + frame
    }

    fn tabs(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        let cores = self.cores();
        let n = cores.len();
        let Some(map) = self.session.view().0.cloned() else { return };
        // Objects as the Layers panel counts them: a fill's tombstones left out.
        let counts = self.object_counts();
        // Each tab's picture of its layer alone (R5 V3g), the map's shape, at most twice as wide as
        // high; blank while none is drawn and for a layer with nothing drawn.
        let e = map.meta().extent;
        let (w, h) = ((e.max().x - e.min().x) as f32, (e.max().y - e.min().y).max(1) as f32);
        let picture = egui::vec2((crate::theme::LAYER_PICTURE * w / h).min(2.0 * crate::theme::LAYER_PICTURE), crate::theme::LAYER_PICTURE);
        // Tabs past the window's edge are scrolled to, by the wheel too.
        ui.style_mut().always_scroll_the_only_direction = true;
        let strip = |e: &mut Self, ui: &mut Ui| {
            let focus = FocusInView::before(ui);
            let mut shown_tabs = Vec::with_capacity(n);
            for core in &cores {
                let layer = map.layer(*core);
                let live = layer.map_or(0, |l| l.nodes.iter().filter_map(|n| counts.get(&n.id)).sum());
                let (objects, holds) = layers::on_layer(&map, *core, live);
                let (visible, locked) = layer.map_or((true, false), |l| (l.visible, l.locked));
                let name = tr(core.english_name());
                let state = layer_state(&map, *core, objects);
                // The tab shows a bare number; its name says of what.
                let mut told = if objects > 0 { holds } else { state.clone() };
                let state = if objects > MOST_COUNTED { format!("{MOST_COUNTED}+") } else { state };
                // The Paper layer has its sheet, not objects: named where there is the room, as the pictures are.
                let sheet = if core.is_paper() { e.paper_word() } else { None };
                if let Some(sheet) = &sheet {
                    told = if objects == 0 { sheet.clone() } else { format!("{sheet} · {told}") };
                }
                let proposed = e.proposals.made().is_some_and(|(ask, _)| match ask.tool {
                    dress::TOOL => matches!(core, CoreKind::WorldWater | CoreKind::WorldTerrain | CoreKind::WorldPlaces | CoreKind::WorldNames),
                    // A name being typed is in its field: nothing waits to be kept.
                    "label.add" => false,
                    _ if ask.params["lake"] == true => *core == CoreKind::WorldWater,
                    _ => *core == CoreKind::WorldLand,
                });
                if proposed {
                    told = tr("proposed").to_owned();
                }
                for (on, word) in [(locked, tr("locked")), (!visible, tr("hidden"))] {
                    if on {
                        told.push_str(&format!("{}{word}", if told.is_empty() { "" } else { " · " }));
                    }
                }
                // A dot on the tabs holding selected objects (Q3): a glyph, and said in the name.
                let dot = e.canvas.select.touched().iter().any(|c| crate::app::tab_of(*c) == Some(*core));
                if dot {
                    told.push_str(&format!(", {}", tr("holds selected objects")));
                }
                shown_tabs.push(TabShown {
                    name,
                    none: objects == 0 && !core.is_paper() && !proposed,
                    empty: objects == 0 && state == tr("empty"),
                    proposed,
                    state,
                    sheet,
                    told,
                    visible,
                    locked,
                    dot,
                });
            }
            // Which form they have, and how wide each is, goes by the window's width and their names, never by what is on them: else they
            // would jump as something is made or moved.
            let room = ui.available_width();
            let sheets: Vec<String> = e.papers.iter().map(|(_, name)| tr_text(name)).collect();
            let mut set = None;
            for form in [TabForm::Full, TabForm::Close, TabForm::Short, TabForm::Bare] {
                // All eight with nothing on them fit a window 900 points wide.
                (ui.spacing_mut().item_spacing.x, ui.spacing_mut().button_padding.x) = if form == TabForm::Full { (4.0, 4.0) } else { (2.0, 3.0) };
                let slots: Vec<f32> = cores.iter().zip(&shown_tabs).map(|(core, tab)| tab_width(ui, form, *core, tab.name, &sheets)).collect();
                let between = if form == TabForm::Full { text_width(ui, "›") } else { 6.0 } + 2.0 * ui.spacing().item_spacing.x;
                let left = (room - slots.iter().sum::<f32>() - between * (n - 1) as f32) / n as f32;
                // The pictures are somewhat smaller before they go.
                let wide = if form == TabForm::Full { (left - ui.spacing().item_spacing.x).min(picture.x) } else { 0.0 };
                if form == TabForm::Bare || (if form == TabForm::Full { wide >= 0.6 * picture.x } else { left >= 0.0 }) {
                    set = Some((form, slots, wide));
                    break;
                }
            }
            let Some((form, slots, wide)) = set else { return };
            let full = form == TabForm::Full;
            let picture = egui::vec2(wide, picture.y);
            let high = if full { picture.y + 2.0 * ui.spacing().button_padding.y } else { 0.0 }.max(ui.spacing().interact_size.y);
            for (i, ((core, tab), slot)) in cores.iter().zip(shown_tabs).zip(slots).enumerate() {
                if i > 0 && full {
                    ui.label(RichText::new("›").color(t.text_dim));
                } else if i > 0 {
                    ui.separator();
                }
                let (shown, marked) = (tab.words(form), !tab.none || tab.marked());
                let TabShown { name, told, visible, locked, dot, .. } = tab;
                let active = i == e.layer;
                let text = if active { RichText::new(shown).strong().color(t.on_accent) } else { RichText::new(shown) };
                let shown: egui::Atom<'_> = match e.canvas.layer_picture(*core) {
                    Some(tex) => egui::Image::new(tex).fit_to_exact_size(picture).into(),
                    None => egui::Atom::custom(egui::IdSalt::new(("layer picture", i)), picture),
                };
                // The room at its end is a mark's.
                let mark = egui::Atom::custom(egui::IdSalt::new(("layer mark", i)), egui::vec2(if marked { TAB_MARK } else { 0.0 }, 1.0));
                let button = if full { egui::Button::selectable(active, (shown, text, mark)) } else { egui::Button::selectable(active, (text, mark)) };
                let size = egui::vec2(slot + if full { picture.x + ui.spacing().item_spacing.x } else { 0.0 }, high);
                // By its layer, whatever is drawn between the tabs: the keyboard stays on it.
                let r = fixed(ui, &format!("layer tab {}", core.id()), |ui| {
                    // The name stands still too, as the count beside it changes.
                    let flush = Layout::top_down_justified(Align::LEFT);
                    ui.allocate_ui_with_layout(size, flush, |ui| ui.add(button.truncate().min_size(size))).inner
                });
                let at = egui::pos2(r.rect.right() - ui.spacing().button_padding.x - TAB_MARK / 2.0, r.rect.center().y);
                let ink = if active { t.on_accent } else { t.text };
                // What is selected is neither hidden nor locked, so one place is enough.
                if dot {
                    ui.painter().circle_filled(at, 2.5, ink);
                } else if !visible {
                    layers::eye(ui.painter(), at, false, ink);
                } else if locked {
                    layers::padlock(ui.painter(), at, true, ink);
                }
                let place = [("name", name), ("i", &*(i + 1).to_string()), ("n", &*n.to_string()), ("state", &*told)];
                let described = if told.is_empty() { trf("{name}, layer {i} of {n}", &place[..3]) } else { trf("{name}, layer {i} of {n}, {state}", &place) };
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, active, &described));
                // What the number is of.
                let r = if told.is_empty() { r } else { r.on_hover_text(&told) };
                if active {
                    // The active tab is raised, bold and barred on top: not colour alone.
                    ui.painter().hline(r.rect.x_range(), r.rect.top(), egui::Stroke::new(3.0, t.marker));
                    if e.tab_shown != Some(*core) {
                        e.tab_shown = Some(*core);
                        r.scroll_to_me(None);
                    }
                }
                if e.take_focus(Focus::Tab(i)) {
                    r.request_focus();
                }
                if r.has_focus() {
                    e.canvas.region_focus = Some(Focus::Tab(e.layer));
                    let (left, right, home, end) = ui.input(|i| {
                        (
                            i.key_pressed(egui::Key::ArrowLeft),
                            i.key_pressed(egui::Key::ArrowRight),
                            i.key_pressed(egui::Key::Home),
                            i.key_pressed(egui::Key::End),
                        )
                    });
                    let to = if right {
                        Some((i + 1).min(n - 1))
                    } else if left {
                        Some(i.saturating_sub(1))
                    } else if home {
                        Some(0)
                    } else if end {
                        Some(n - 1)
                    } else {
                        None
                    };
                    if let Some(to) = to.filter(|to| *to != i) {
                        // The tab list moves the layer and keeps focus on the tabs.
                        e.enter_layer(to, Focus::Tab(to));
                    }
                }
                if r.clicked() {
                    e.enter_layer(i, Focus::Tab(i));
                }
                let id = core.id();
                r.context_menu(|ui| {
                    if ui.button(if visible { tr("Hide") } else { tr("Show") }).clicked() {
                        e.run("layer.set_visible", json!({ "core": id, "on": !visible }));
                        ui.close();
                    }
                    if ui.button(if locked { tr("Unlock") } else { tr("Lock") }).clicked() {
                        e.run("layer.set_locked", json!({ "core": id, "on": !locked }));
                        ui.close();
                    }
                });
            }
            focus.keep(ui, true);
        };
        ui.horizontal_centered(|ui| {
            // On a Battle map Snap to grid stands at the row's end, in reach as the tabs scroll.
            let snap = map.kind() == fantasymapcraft_doc::MapKind::Battle;
            let step = tr(self.steps.battle.lattice.label());
            // The tick, the list's arrow, and the line before them.
            let gaps = 2.0 * (ui.spacing().icon_width + ui.spacing().icon_spacing) + 6.0 + 2.0 * ui.spacing().item_spacing.x;
            let grid = text_width(ui, tr("Grid")) + ui.spacing().icon_width + ui.spacing().icon_spacing + ui.spacing().item_spacing.x;
            let beside = if snap { grid + text_width(ui, tr("Snap to grid")) + controls_width(ui, &[step]) + gaps } else { 0.0 };
            let room = (ui.available_width() - beside).max(0.0);
            egui::ScrollArea::horizontal().auto_shrink(false).max_width(room).show(ui, |ui| ui.horizontal_centered(|ui| strip(self, ui)));
            if snap {
                ui.separator();
                self.grid_switch(ui, &map);
                self.snap_switch(ui, &t);
            }
        });
    }

    /// The name of the sheet the map is drawn on, as the Paper sheet has it; `None` without one.
    fn paper_word(&self) -> Option<String> {
        let preset = &self.session.view().0?.paper()?.preset;
        Some(self.paper_name(preset.pack.as_str(), preset.id.as_str()))
    }

    /// The tray's tools for the active layer: registered commands for [`area_of`] that belong in
    /// the tray (not those that change an object already made: a label's edit, move and restyle
    /// run from Properties and the canvas), followed by any layer-owned steps tool.
    pub fn tray_tools(&self) -> Vec<&'static str> {
        self.active_core().map(|core| self.tools_of(core)).unwrap_or_default()
    }

    /// [`Editor::tray_tools`] of layer `core`.
    /// Whether symbols are placed from the tab `core`.
    pub(crate) fn places_symbols(&self, core: CoreKind) -> bool {
        self.tools_of(core).contains(&"symbol.place")
    }

    fn tools_of(&self, core: CoreKind) -> Vec<&'static str> {
        let Some(area) = area_of(core) else { return Vec::new() };
        let mut tools: Vec<&'static str> = self
            .registry
            .in_area(area)
            // Names are found room for, and some other things done, on some kinds of map only.
            .filter(|s| self.kind().is_some_and(|k| s.modes.contains(k)))
            .filter(|s| {
                !matches!(
                    s.id,
                    "symbol.swap"
                        | "symbol.list"
                        | "symbol.used"
                        // The status line offers it, where it does something.
                        | "symbol.renew"
                        | "realm.merge"
                        | "realm.split"
                        | "label.edit"
                        | "label.move"
                        | "label.restyle"
                        | "look.outline"
                        // The Paper sheet's Wear, Roll and Marks show them.
                        | "paper.list"
                        | "paper.adjust"
                        | "paper.place_marks"
                        | "paper.roll"
                        | "paper.adjust_reference"
                        | "paper.remove_reference"
                        // Outline to land shows it.
                        | "land.outline_preview"
                        // A brush does it.
                        | "surface.paint"
                        // Only a Battle map's Props has it, below.
                        | "symbol.table_set"
                )
            })
            .map(|s| s.id)
            .collect();
        // The paper itself comes before a picture laid on it, and adding a name before moving them.
        tools.sort_by_key(|id| matches!(*id, "paper.place_reference" | "label.arrange"));
        let extra = match core {
            CoreKind::WorldPaper | CoreKind::CityPaper => Some("look.apply"),
            CoreKind::WorldLand => Some("world.generate"),
            CoreKind::WorldWater | CoreKind::CityWater => Some("river.draw"),
            CoreKind::WorldTerrain | CoreKind::CityGround | CoreKind::BattleTerrain | CoreKind::BattleProps | CoreKind::BattleTrees => Some("scatter.fill"),
            CoreKind::WorldPlaces | CoreKind::CityStreets => Some("route.draw"),
            CoreKind::WorldFinish | CoreKind::CityFinish => Some("finish.scale_bar"),
            CoreKind::CityWalls => Some("walls.draw"),
            _ => None,
        };
        // A Battle map's rooms (R7 B0): Floors draws them, Walls the same with walls and what goes in them. What is done with a room there
        // is, is on its Properties and its menu (D334): moved, copied, joined, cut, split, restyled, deleted.
        let plan: &[&str] = match core {
            CoreKind::BattleGround => &["battle.cave"],
            CoreKind::BattleFloors => &["battle.room"],
            CoreKind::BattleWalls => &["battle.room", "battle.wall", "battle.opening"],
            CoreKind::BattleProps => &["symbol.table_set"],
            CoreKind::BattleNotes => &["battle.number_rooms", "symbol.place"],
            _ => &[],
        };
        let dress = (core == CoreKind::WorldLand).then_some("world.dress");
        let title = matches!(core, CoreKind::WorldFinish | CoreKind::CityFinish).then_some("finish.title");
        let cells = (core == CoreKind::WorldFinish).then_some("finish.travel_grid");
        // A lake is outlined as land is, in the Water layer, where that tool is offered.
        let lake = self.outlines_lakes(Some(core)).then_some("land.outline");
        // The paper layer has both the look and the map's own colours.
        let palette = matches!(core, CoreKind::WorldPaper | CoreKind::CityPaper).then_some("look.recolour");
        for id in plan.iter().copied().chain(extra).chain(palette).chain(dress).chain(title).chain(cells).chain(lake) {
            if let Some(id) = self.registry.get(id).map(|s| s.id)
                && !tools.contains(&id)
            {
                tools.push(id);
            }
        }
        // Rock is painted.
        if core.accepts(fantasymapcraft_doc::PayloadKind::Surface) && !matches!(core, CoreKind::BattleTerrain | CoreKind::BattleWater) {
            tools.extend(self.registry.get(StepsKind::Area.tool_id()).map(|s| s.id));
        }
        if core == CoreKind::CityWater {
            tools.extend(self.registry.get(StepsKind::Pier.tool_id()).map(|s| s.id));
        }
        if Self::builds_houses(core) {
            tools.extend(self.registry.get(StepsKind::Houses.tool_id()).map(|s| s.id));
        }
        // Symbols in one place in every layer: after its own tools, last before Measure.
        tools.sort_by_key(|id| *id == "symbol.place");
        tools
    }

    /// The tray's brushes for the active layer: the Land, Sea and Biome brushes on the land layer, the
    /// River brush on the water layer, the spray brushes on the terrain layer. Brushes of one entry ([`Brush::entry`])
    /// have one there, and the context bar switches between them.
    pub fn tray_brushes(&self) -> Vec<Brush> {
        self.layer_brushes().into_iter().filter(|b| b.entry() == *b).collect()
    }

    /// Whether the active layer has brushes that paint.
    pub(crate) fn has_brushes(&self) -> bool {
        self.layer_brushes().iter().any(|b| *b != Brush::Eraser)
    }

    /// Every brush of the active layer.
    pub(crate) fn layer_brushes(&self) -> Vec<Brush> {
        let Some(core) = self.active_core() else { return Vec::new() };
        // A kind only where the bar offers it.
        Brush::ALL.into_iter().filter(|b| b.is_for(core) && (b.entry() == *b || self.has_kinds(*b))).collect()
    }

    /// The context bar with a brush in hand: its icon and name, what it does, its size, for Land and Sea the shore their
    /// strokes leave (R5 CO2 a5; F6 reaches it) and how rough it is (D235), and Put away: in the order Properties has them.
    /// What does not fit goes on in another row; nothing loses its name.
    fn brush_bar(&mut self, ui: &mut Ui, brush: Brush) {
        let t = Tokens::get(ui.ctx());
        let shores = (brush != Brush::River).then(|| Shore::ALL.map(|(shore, name)| (shore, tr(name))));
        let focus = shores.is_some() && self.take_focus(Focus::ContextBar);
        let mut focused = false;
        let mut controls = self.size_group_width(ui, SIZE_SLIDER) + controls_width(ui, &[tr("Put away")]);
        if brush == Brush::River {
            controls += controls_width(ui, &[tr("One width all along")]) + ui.spacing().icon_width;
        }
        if let Some(shores) = &shores {
            controls += controls_width(ui, &shores.map(|s| s.1)) + controls_width(ui, &[tr("Shore:"), tr("Roughness"), "400 %"]);
            controls += ROUGHNESS_SLIDER + 2.0 * (6.0 + ui.spacing().item_spacing.x);
        }
        brush_heading(ui, &t, brush);
        self.worked_label(ui, &t, brush);
        // What it does has only the room the hint leaves, or none: the hint says how to use it, the tray what it does.
        let hint = tr(brush.short_hint());
        let summary = tr(brush.summary());
        let room = ui.available_size_before_wrap().x - controls - text_width(ui, hint) - 2.0 * ui.spacing().item_spacing.x;
        if room >= text_width(ui, summary) {
            bar_text(ui, RichText::new(summary).color(t.text_dim), controls);
        } else {
            ui.skip_ahead_auto_ids(1);
        }
        focused |= self.size_group(ui, SIZE_SLIDER);
        if let Some(shores) = &shores {
            focused |= self.shore_group(ui, &t, shores, focus);
        }
        if brush == Brush::River {
            bar_group(ui, controls_width(ui, &[tr("One width all along")]) + ui.spacing().icon_width);
            focused |= self.even_on_bar(ui);
        }
        bar_group(ui, controls_width(ui, &[tr("Put away")]));
        let done = put_away(ui, tr("Puts the brush away."));
        focused |= done.has_focus();
        if done.clicked() {
            self.drop_brush();
            self.say(trf("{brush} put away.", &[("brush", tr(brush.name()))]));
        }
        if focused {
            self.canvas.region_focus = Some(Focus::ContextBar);
        }
        let how = match brush {
            Brush::River => "Drag either way between the land and the sea, or inland, or Space at the cursor; [ and ] mouth width; Escape cancels a stroke.",
            _ => "Drag to paint, or Space at the cursor; [ and ] size; Escape cancels a stroke.",
        };
        let properties = self.about_room(ui);
        self.bar_hint(ui, hint, t.text_dim, &format!("{summary} {}", tr(how)), properties);
    }

    /// The shore the Land brush and the land's Eraser leave, and how rough it is, on the bar; whether one has the keyboard.
    fn shore_group(&mut self, ui: &mut Ui, t: &Tokens, shores: &[(Shore, &str)], focus: bool) -> bool {
        let names: Vec<&str> = shores.iter().map(|s| s.1).collect();
        bar_group(ui, controls_width(ui, &[tr("Shore:")]) + controls_width(ui, &names));
        name_gap(ui);
        ui.label(tr("Shore:"));
        let (chosen, has) = steps::choices(ui, t, tr("Shore"), tr("shore"), shores, self.painting.shore, focus);
        if let Some(shore) = chosen {
            self.painting.shore = shore;
            self.say(tr(shore.summary()).to_owned());
        }
        has | self.roughness_slider(ui, true)
    }

    /// The Pier tool's bar: how wide the pier is and how long a head across its end (0: none), each a
    /// slider in metres that the keyboard steps and the screen reader names. Whether one has the keyboard.
    fn pier_bar(&mut self, ui: &mut Ui, focus: bool) -> bool {
        use fantasymapcraft_tools::surface::pier::{MAX_HEAD_M, WIDTH_M};
        let mut focused = false;
        let mut pier = self.steps.pier;
        wrap_if_needed(ui, DENSITY_SLIDER + controls_width(ui, &["40 m", tr("Pier width")]));
        let saved_slider = ui.spacing().slider_width;
        ui.spacing_mut().slider_width = DENSITY_SLIDER;
        let width = bar_slider(ui, tr("Pier width"), true, egui::Slider::new(&mut pier.width, WIDTH_M.0..=WIDTH_M.1).step_by(0.5).suffix(" m"));
        let width = width.on_hover_text(tr("How wide the pier is."));
        wrap_if_needed(ui, DENSITY_SLIDER + controls_width(ui, &["200 m", tr("Platform at its end")]));
        let head = bar_slider(ui, tr("Platform at its end"), true, egui::Slider::new(&mut pier.head, 0.0..=MAX_HEAD_M).step_by(1.0).suffix(" m"));
        let head = head.on_hover_text(tr("A head across the pier's end, as long as this: 0 builds none. It is never shorter than the pier is wide."));
        ui.spacing_mut().slider_width = saved_slider;
        if focus {
            width.request_focus();
        }
        focused |= width.has_focus() || head.has_focus();
        self.steps.pier = pier;
        // Said once it settles: on release, or at each key step.
        if width.drag_stopped() || width.changed() && !width.dragged() {
            self.say(trf("Pier width {n} metres.", &[("n", &format!("{:.1}", pier.width))]));
        }
        if head.drag_stopped() || head.changed() && !head.dragged() {
            self.say(if pier.head > 0.0 {
                trf("Platform at its end: {n} m.", &[("n", &format!("{:.0}", pier.head))])
            } else {
                tr("No head across its end.").to_owned()
            });
        }
        focused
    }

    /// The size of the brush in hand, a slider `rail` long and its number, and Keep size on screen, on one row of the context
    /// bar, apart from what is before them. Whether one has the keyboard.
    fn size_group(&mut self, ui: &mut Ui, rail: f32) -> bool {
        let focus = self.painting.brush == Some(Brush::River) && self.take_focus(Focus::ContextBar);
        bar_group(ui, self.size_group_width(ui, rail));
        name_gap(ui);
        let t = Tokens::get(ui.ctx());
        let sized = ui.horizontal(|ui| {
            // A brush that cannot be used says so in place of its size.
            if self.brush_width().is_some() {
                ui.label(self.size_name());
            }
            let room = bar_room(ui, rail, WIDEST_SIZE);
            self.brush_size_amount(ui, &t, room).is_some_and(|r| {
                if focus {
                    r.request_focus();
                }
                r.has_focus() || focus
            })
        });
        let keep = self.keep_size_box(ui);
        sized.inner || keep.has_focus()
    }

    /// How wide that is.
    fn size_group_width(&self, ui: &Ui, rail: f32) -> f32 {
        let gap = ui.spacing().item_spacing.x;
        let keep = ui.spacing().icon_width + ui.spacing().icon_spacing + text_width(ui, tr("Keep size on screen"));
        let size = if self.brush_width().is_some() {
            let room = bar_room(ui, rail, WIDEST_SIZE);
            text_width(ui, self.size_name()) + gap + room.rail + room.gap + room.field
        } else {
            text_width(ui, self.size_readout())
        };
        size + gap + keep + 2.0 * NAME_GAP
    }

    /// The settings of `brush` in Properties: whatever its bar has, in sections. Whether its size is shown to be set, their first
    /// control.
    fn brush_settings(&mut self, ui: &mut Ui, t: &Tokens, brush: Brush) -> bool {
        use form::{Folds, Row, row, section};
        let sized = self.brush_width().is_some();
        let mut focused = false;
        section(ui, t, ("brush", tr("Brush")), Folds::Open, None, |ui| {
            let keys = ["brush.smaller", "brush.bigger"].map(|c| self.keys.chord(ui.ctx(), c).unwrap_or_default());
            let note = if self.size_set_by_recipe() {
                tr(crate::canvas::brush::FIXED).to_owned()
            } else {
                trf("{unit} · keys {smaller} and {bigger}", &[("unit", self.measured_in().1), ("smaller", &keys[0]), ("bigger", &keys[1])])
            };
            let line = Row { label: self.size_name(), note: sized.then_some(note.as_str()), ..Row::default() };
            row(ui, t, line, |ui, _| {
                let first = sized && self.take_focus(Focus::SheetStart);
                let room = form::Room::of(ui);
                let r = self.brush_size_amount(ui, t, room);
                if let Some(r) = &r {
                    if first {
                        r.request_focus();
                    }
                    focused |= r.has_focus();
                }
            });
            row(ui, t, "", |ui, _| focused |= self.keep_size_box(ui).has_focus());
        });
        // Greyed while the brush erases, and said why.
        let edge = |used: &'static str, now: Option<Paint>| if now.is_none() { tr(NO_EDGE) } else { used };
        if brush.washes() && brush != Brush::Biome {
            let (title, label) = wash_words(brush);
            section(ui, t, ("biome", title), Folds::Open, None, |ui| {
                if has_paints(brush) {
                    row(ui, t, label, |ui, _| focused |= self.wash_choice(ui, t, brush, false, None));
                }
                let note = erase_note(self.erase_words(brush).1);
                row(ui, t, Row { note: Some(&note), ..Default::default() }, |ui, _| focused |= self.wash_eraser(ui, t, brush).has_focus());
                if fades(brush) {
                    row(
                        ui,
                        t,
                        Row {
                            label: tr("Soft edge"),
                            note: Some(edge(tr("In percent of a cell."), self.painting.biome.wash(brush).what)),
                            ..Default::default()
                        },
                        |ui, _| focused |= self.biome_softness(ui, brush, None),
                    );
                }
                row(ui, t, tr("Roughness"), |ui, _| focused |= self.biome_roughness(ui, None));
            });
        } else if brush.washes() {
            let (title, label) = wash_words(brush);
            section(ui, t, ("biome", title), Folds::Open, None, |ui| {
                row(ui, t, label, |ui, _| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.y = SWATCH_GAP;
                        focused |= self.biome_picker(ui, t, brush, false, true);
                    });
                });
                let note = erase_note(self.erase_words(brush).1);
                row(ui, t, Row { note: Some(&note), ..Default::default() }, |ui, _| focused |= self.wash_eraser(ui, t, brush).has_focus());
                if fades(brush) {
                    row(
                        ui,
                        t,
                        Row { label: tr("Soft edge"), note: Some(edge(tr("In map units."), self.painting.biome.wash(brush).what)), ..Default::default() },
                        |ui, _| focused |= self.biome_softness(ui, brush, None),
                    );
                }
                row(ui, t, tr("Roughness"), |ui, _| focused |= self.biome_roughness(ui, None));
            });
        } else if brush.is_eraser() {
            section(ui, t, ("eraser", tr("Eraser")), Folds::Open, None, |ui| {
                if let Some(into) = self.erased_in_one() {
                    form::value(ui, t, tr("Layer"), Some(&into));
                }
                if let Some(none) = self.nothing_to_erase() {
                    form::words(ui, t, &none);
                    return;
                }
                let mut what = self.painting.erase.what;
                let named: Vec<(What, String)> = self.erasable().into_iter().map(|w| (w, self.erased_name(w))).collect();
                let all: Vec<(What, &str)> = named.iter().map(|(w, name)| (*w, name.as_str())).collect();
                if let [(_, only)] = all.as_slice() {
                    // Nothing to choose, so nothing that looks like a choice.
                    form::value(ui, t, tr("Rubs out"), Some(only));
                } else {
                    row(ui, t, tr("Rubs out"), |ui, _| focused |= form::strip(ui, t, ("Rubs out", "rubbed out"), None, &all, &mut what, false));
                }
                self.choose_erased(what);
                if what == What::Ground {
                    row(ui, t, tr("Roughness"), |ui, _| focused |= self.biome_roughness(ui, None));
                }
                form::words(
                    ui,
                    t,
                    match self.painting.erase.what {
                        What::Land if self.erased_in_one().is_some() => {
                            tr("From every piece of land it crosses on this layer. What is locked and other layers stay.")
                        }
                        What::Land => tr("From every piece of land it crosses. Locked and hidden ones stay."),
                        What::Ground if self.cell_mu().is_some() => tr(self.erase_words(self.wash_in_hand()).1),
                        What::Ground if self.erased_in_one().is_some() => tr(self.erase_words(Brush::Biome).1),
                        What::Ground => tr("What the Ground colour brush painted. Locked colours stay, and so does the land."),
                        _ if self.cell_mu().is_some() => tr("Symbols of this layer alone. Locked and hidden ones stay."),
                        _ => tr(
                            "Symbols of this layer alone. Locked and hidden ones stay, and so do roads, rivers and names: click one with Select and press Delete.",
                        ),
                    },
                );
            });
        } else if brush.sprays() {
            section(ui, t, ("new symbols", tr("New symbols")), Folds::Open, None, |ui| {
                if let Some(into) = self.spray_into() {
                    form::value(ui, t, tr("Layer"), Some(&into));
                }
                if brush == Brush::Scatter {
                    row(ui, t, tr("Symbols"), |ui, _| {
                        let mix = self.spray_mix(brush);
                        let shown = if mix.is_ok() { mix::summary(&self.steps.mix) } else { tr("No symbols chosen").to_owned() };
                        ui.add(egui::Label::new(shown).wrap());
                        let r = ui.button(tr("Choose…"));
                        ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(tr("Choose… symbols")));
                        focused |= r.has_focus();
                        if r.clicked() {
                            self.open_sheet(Sheet::Symbols);
                        }
                    });
                } else if let Err(why) = self.spray_mix(brush) {
                    form::words(ui, t, &why);
                }
                if brush != Brush::Scatter
                    && !self.has_kinds(brush)
                    && let Ok(mix) = self.spray_mix(brush)
                {
                    let names: Vec<String> = mix.iter().map(|s| library::slot_label(s)).collect();
                    form::value(ui, t, tr("Mix"), Some(&names.join(", ")));
                }
                row(ui, t, tr("Density"), |ui, _| focused |= self.spray_density_number(ui, None).has_focus());
                self.next_size_setting(ui, t);
                if self.has_kinds(brush) {
                    row(ui, t, tr("Kind"), |ui, _| focused |= self.kind_choice(ui, t, brush, None));
                }
                focused |= self.next_colour_setting(ui, t);
                row(ui, t, "", |ui, _| focused |= self.keep_on_land_box(ui).has_focus());
            });
        }
        if brush == Brush::Land || brush == Brush::Sea && self.painting.erase.what == What::Land {
            section(ui, t, ("shore", tr("Shore")), Folds::Open, None, |ui| {
                let shores = Shore::ALL.map(|(shore, name)| (shore, tr(name)));
                let mut shore = self.painting.shore;
                row(ui, t, tr("Kind"), |ui, _| focused |= form::strip(ui, t, ("Kind", "shore"), None, &shores, &mut shore, false));
                if shore != self.painting.shore {
                    self.painting.shore = shore;
                    self.say(tr(shore.summary()).to_owned());
                }
                row(ui, t, tr("Roughness"), |ui, _| focused |= self.roughness_slider(ui, false));
            });
        }
        if focused {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        sized && !form::folded(ui.ctx(), "brush")
    }

    /// The colour what is placed next is painted in, as a row of Properties; whether it has the keyboard.
    pub(crate) fn next_colour_setting(&mut self, ui: &mut Ui, t: &Tokens) -> bool {
        form::row(ui, t, tr("Colour"), |ui, _| self.next_colour_menu(ui, t, tr("Choose…")))
    }

    /// "Into: Paths" for a brush whose tab has several layers: as painted, and whole.
    fn worked_into(&self, brush: Brush) -> Option<[String; 2]> {
        let layer = self.worked_of_several(brush.core())?;
        Some([crate::app::worked::short(&layer), layer].map(|layer| trf("Into: {layer}", &[("layer", &layer)])))
    }

    /// That, after the brush's name on the bar.
    fn worked_label(&self, ui: &mut Ui, t: &Tokens, brush: Brush) {
        if let Some([painted, whole]) = self.worked_into(brush) {
            let r = ui.label(RichText::new(&painted).color(t.text_dim));
            whole_name(ui, r, &painted, &whole);
        } else {
            // Its place kept, so a layer coming or going never takes the keyboard from a control.
            ui.skip_ahead_auto_ids(1);
        }
    }

    /// The user layer a spray brush places into, when the terrain layer has more than one to choose from.
    fn spray_into(&self) -> Option<String> {
        self.worked_of_several(self.spray_core())
    }

    /// Whether `brush` has another kind to choose here: one of a map's kind that no pack has drawings for is not asked about.
    pub(crate) fn has_kinds(&self, brush: Brush) -> bool {
        !brush.kinds().is_empty()
            && (self.kind() == Some(fantasymapcraft_doc::MapKind::World) || brush.kinds().iter().any(|(kind, _)| self.spray_unavailable(*kind).is_none()))
    }

    /// How densely the spray brushes spray, on the bar with a slider `rail` long, or in Properties' column.
    pub(crate) fn spray_density_number(&mut self, ui: &mut Ui, rail: Option<f32>) -> egui::Response {
        let mut percent = (self.spray_density() * 100.0).round();
        let density = density_value(rail.unwrap_or_default()).show_in(ui, rail.is_some(), true, &mut percent);
        if density.changed() {
            self.set_spray_density(percent / 100.0);
        }
        // Said once it settles: on release, or at each key step.
        if density.drag_stopped() || density.changed() && !density.dragged() {
            self.say(density_said(percent));
        }
        density
    }

    /// Whether the spray brushes keep on land.
    pub(crate) fn keep_on_land_box(&mut self, ui: &mut Ui) -> egui::Response {
        use fantasymapcraft_doc::MapKind;
        let mut keep = self.painting.spray.keep_on_land;
        let kind = self.kind();
        let about = match kind {
            Some(MapKind::Battle) => "On open ground alone: clear of rooms, laid floors, water, pits and rock.",
            Some(MapKind::City) => {
                "Clear of streets, houses and other buildings, walls and water. With this off, a tree may lie under a street or a house. No house moves for it."
            }
            _ => "On land, and clear of roads, water, settlements, landmarks and names. What stands there stays where it is.",
        };
        let r = ui.checkbox(&mut keep, self.keep_on_land_name()).on_hover_text(tr(about));
        if r.changed() {
            self.painting.spray.keep_on_land = keep;
            self.say(tr(match (kind, keep) {
                (Some(MapKind::Battle), true) => "Keep clear of rooms and water: on.",
                (Some(MapKind::Battle), false) => "Keep clear of rooms and water: off.",
                (Some(MapKind::City), true) => "Keep clear of streets and houses: on, and clear of walls and water.",
                (Some(MapKind::City), false) => "Keep clear of streets and houses: off. What lands under them is hidden there, and no house moves.",
                (_, true) => "Keep on land: on, and clear of roads, water, settlements, landmarks and names.",
                (_, false) => "Keep on land: off.",
            }));
        }
        r
    }

    /// What that is called here: a town and a dungeon have no land to keep to.
    fn keep_on_land_name(&self) -> &'static str {
        use fantasymapcraft_doc::MapKind;
        match self.kind() {
            Some(MapKind::Battle) => tr("Keep clear of rooms and water"),
            Some(MapKind::City) => tr("Keep clear of streets and houses"),
            _ => tr("Keep on land"),
        }
    }

    /// How densely Fill with symbols fills, as [`Editor::spray_density_number`] is shown; whether it has the keyboard.
    pub(crate) fn fill_density_number(&mut self, ui: &mut Ui, rail: Option<f32>) -> bool {
        let mut percent = (self.steps.fill_density.unwrap_or(1.0) * 100.0).round();
        let density = density_value(rail.unwrap_or_default()).show_in(ui, rail.is_some(), true, &mut percent);
        if density.changed() {
            self.steps.fill_density = Some(percent / 100.0).filter(|d| *d < 1.0);
        }
        if density.drag_stopped() || density.changed() && !density.dragged() {
            self.say(density_said(percent));
        }
        density.has_focus()
    }

    /// How rough the shore the Land and Sea brushes leave is (D235), in percent of the shore's own:
    /// 0 smooth, past 100 with deeper, sharper bays and headlands. Each stroke keeps its own. On the bar (`barred`), or in
    /// Properties' column. Whether it has the keyboard.
    fn roughness_slider(&mut self, ui: &mut Ui, barred: bool) -> bool {
        let mut percent = (self.painting.roughness * 100.0).round();
        let range = 0.0..=crate::canvas::brush::MAX_ROUGHNESS * 100.0;
        let about = tr("How rough the shore is: 0 % smooth, 100 % as the shore has it, more with deeper, sharper bays and headlands.");
        let value = BarValue { name: tr("Roughness"), about, range, step: 10.0, suffix: " %", unit: "%", rail: ROUGHNESS_SLIDER, widest: "400 %" };
        let slider = value.show_in(ui, barred, true, &mut percent);
        if slider.changed() {
            self.painting.roughness = percent / 100.0;
        }
        // Said once it settles: on release, or at each key step.
        if slider.drag_stopped() || slider.changed() && !slider.dragged() {
            self.say(trf("Roughness {n} %.", &[("n", &format!("{percent:.0}"))]));
        }
        slider.has_focus()
    }

    /// The context bar with the Biome brush in hand (R5 BI1c): the size, its colours and Erase as swatches
    /// (a radio group, the chosen one named beside it), the soft edge,
    /// how rough the edge is and Put away. F6 reaches it, at the colour chosen. Its groups are divided as every tool's are. Where they do not
    /// all fit ([`BiomeForm`]) the size first has a shorter slider and then the edge's two numbers none, so it is
    /// one row in the app's own window.
    fn biome_bar(&mut self, ui: &mut Ui, brush: Brush) {
        let t = Tokens::get(ui.ctx());
        let focus = self.take_focus(Focus::ContextBar);
        let colours = self.biome_choices(brush);
        let longest = colours.iter().map(|c| text_width(ui, c.1)).fold(0.0, f32::max);
        let form = self.biome_form(ui, brush, longest);
        let spacing = ui.spacing_mut();
        (spacing.item_spacing.x, spacing.button_padding.x) = form.spacing((spacing.item_spacing.x, spacing.button_padding.x));
        brush_heading(ui, &t, brush);
        self.worked_label(ui, &t, brush);
        let mut focused = self.size_group(ui, form.size_rail());
        bar_group(ui, biome_swatches_width(ui, colours.len()) + longest);
        // In the middle of its row, also where it begins one.
        focused |= ui.horizontal(|ui| self.biome_picker(ui, &t, brush, focus, false)).inner;
        // The chosen one's name beside them, in a width of its own so nothing moves as it changes.
        ui.add_space(SWATCH_GAP);
        ui.allocate_ui_with_layout(egui::vec2(longest, ui.spacing().interact_size.y), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_width(longest);
            // While it erases none is chosen.
            let name = self.painting.biome.wash(brush).what.map_or("", |what| tr(what.name()));
            ui.label(RichText::new(name).strong());
        });
        bar_group(ui, controls_width(ui, &[tr(self.erase_words(brush).0)]));
        let r = self.wash_eraser(ui, &t, brush);
        if focus && self.painting.biome.wash(brush).what.is_none() {
            r.request_focus();
        }
        focused |= r.has_focus();
        let rail = if form == BiomeForm::Closest { 0.0 } else { layers::TIGHT_RAIL };
        let need = biome_edge_width(ui, brush, rail);
        bar_group(ui, need);
        if fades(brush) {
            focused |= self.biome_softness(ui, brush, Some(rail));
        }
        focused |= self.biome_roughness(ui, Some(rail));
        bar_group(ui, controls_width(ui, &[tr("Put away")]));
        let done = put_away(ui, tr("Puts the brush away."));
        focused |= done.has_focus();
        if done.clicked() {
            self.drop_brush();
            self.say(trf("{brush} put away.", &[("brush", tr(brush.name()))]));
        }
        if focused {
            self.canvas.region_focus = Some(Focus::ContextBar);
        }
    }

    /// The context bar with a Battle map's Ground, Water or Cliff brush in hand: the size, what it paints by name, its own Erase, the edge, and
    /// Put away. F6 reaches it, at what is chosen. On two rows of a small window the edge's numbers go without their sliders, where they
    /// would not fit with them.
    fn wash_bar(&mut self, ui: &mut Ui, brush: Brush) {
        let t = Tokens::get(ui.ctx());
        let focus = self.take_focus(Focus::ContextBar);
        brush_heading(ui, &t, brush);
        self.worked_label(ui, &t, brush);
        let mut focused = self.size_group(ui, SIZE_SLIDER);
        let choices = self.biome_choices(brush);
        let many = if has_paints(brush) { choices.len() } else { 0 };
        let picture = kind_pictures::SIZE.x + ui.spacing().icon_spacing;
        let names: Vec<&str> = choices.iter().take(many).map(|c| c.1).collect();
        let erase = controls_width(ui, &[tr(self.erase_words(brush).0)]);
        let ends = controls_width(ui, &[tr("Put away")]);
        let divider = 6.0 + 2.0 * ui.spacing().item_spacing.x;
        let need = controls_width(ui, &names) + many as f32 * picture;
        // On what is left of this row, or on the next.
        let all = |rail: f32, ui: &Ui| need + erase + biome_edge_width(ui, brush, rail) + ends + 3.0 * divider;
        let two = ui.data(|d| d.get_temp::<bool>(two_rows_id())).unwrap_or(false);
        let room = if two { later_row(ui) } else { ui.available_size_before_wrap().x };
        let rail = if all(layers::TIGHT_RAIL, ui) <= room { layers::TIGHT_RAIL } else { 0.0 };
        if two && all(rail, ui) > ui.available_size_before_wrap().x {
            wrap_if_needed(ui, f32::INFINITY);
        } else {
            bar_group(ui, need.max(erase));
        }
        if many > 0 {
            focused |= self.wash_choice(ui, &t, brush, focus, Some(()));
            bar_group(ui, erase);
        }
        let r = self.wash_eraser(ui, &t, brush);
        if focus && (many == 0 || self.painting.biome.wash(brush).what.is_none()) {
            r.request_focus();
        }
        focused |= r.has_focus();
        bar_group(ui, biome_edge_width(ui, brush, rail));
        if fades(brush) {
            focused |= self.biome_softness(ui, brush, Some(rail));
        }
        focused |= self.biome_roughness(ui, Some(rail));
        bar_group(ui, ends);
        focused = self.wash_put_away(ui, brush) || focused;
        if focused {
            self.canvas.region_focus = Some(Focus::ContextBar);
        }
    }

    fn wash_put_away(&mut self, ui: &mut Ui, brush: Brush) -> bool {
        let done = put_away(ui, tr("Puts the brush away."));
        let focused = done.has_focus();
        if done.clicked() {
            self.drop_brush();
            self.say(trf("{brush} put away.", &[("brush", tr(brush.name()))]));
        }
        focused
    }

    /// What `brush` paints, each by its name with its colour before it: on the `bar`, or joined in Properties. Whether one has the keyboard.
    fn wash_choice(&mut self, ui: &mut Ui, t: &Tokens, brush: Brush, focus: bool, bar: Option<()>) -> bool {
        let choices = self.biome_choices(brush);
        let all: Vec<(Option<Paint>, &str)> = choices.iter().map(|c| (Some(c.0), c.1)).collect();
        let was = self.painting.biome.wash(brush).what;
        let mut about = |_: &Ui, what: Option<Paint>| {
            let colour = choices.iter().find(|c| Some(c.0) == what).map(|c| c.2);
            kind_pictures::About { picture: colour.map(kind_pictures::Shown::plain), told: None, missing: false, beside: true }
        };
        let words = wash_words(brush).1;
        let what = wash_words(brush).0.to_lowercase();
        let (chosen, focused) = if bar.is_some() {
            steps::told_choices(ui, t, (words, &what), &all, was, focus, Some(&mut about))
        } else {
            let mut now = was;
            let noun = if brush == Brush::Water { "water" } else { "ground" };
            let focused =
                form::told_strip(ui, t, (if brush == Brush::Water { "Depth" } else { "What" }, noun), (None, Some(&mut about)), &all, &mut now, focus);
            (Some(now).filter(|now| *now != was), focused)
        };
        if let Some(what) = chosen {
            self.set_wash(brush, what);
        }
        focused
    }

    /// `brush`'s own Erase, on until it is pressed again or something to paint is chosen.
    fn wash_eraser(&mut self, ui: &mut Ui, t: &Tokens, brush: Brush) -> egui::Response {
        let (name, told) = self.erase_words(brush);
        let wash = *self.painting.biome.wash(brush);
        let on = wash.what.is_none();
        let words = RichText::new(tr(name)).color(if on { t.on_accent } else { t.text });
        let r = ui.add(egui::Button::new(words).selected(on)).on_hover_text(tr(told));
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), on, tr(name)));
        ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(tr(told)));
        if r.clicked() {
            self.set_wash(brush, on.then_some(wash.last));
        }
        r
    }

    /// What there is to paint with `brush`: each thing, its name and how the map draws it.
    fn biome_choices(&self, brush: Brush) -> Vec<(Paint, &'static str, fantasymapcraft_pack::Colour)> {
        crate::canvas::biome::paints(brush).into_iter().map(|what| (what, tr(what.name()), self.wash_colour(Some(what)))).collect()
    }

    /// [`biome_swatches`] for the Biome brush, on the bar or, larger and in `rows`, in Properties; whether one has the keyboard.
    fn biome_picker(&mut self, ui: &mut Ui, t: &Tokens, brush: Brush, focus: bool, rows: bool) -> bool {
        let was = self.painting.biome.wash(brush).what;
        let mut what = was;
        let focused = biome_swatches(ui, t, brush, &self.biome_choices(brush), &mut what, focus, rows);
        if what != was {
            self.set_wash(brush, what);
        }
        focused
    }

    /// How wide the Biome brush's edge fades, on the bar with a slider `rail` long, or in Properties' column. Erasing has none of its
    /// own: each biome keeps its. Whether it has the keyboard.
    fn biome_softness(&mut self, ui: &mut Ui, brush: Brush, rail: Option<f32>) -> bool {
        let wash = *self.painting.biome.wash(brush);
        // In percent of a cell on a Battle map.
        let cell = self.cell_mu();
        let one = cell.map_or(1.0, |cell| cell / 100.0);
        let mut softness = wash.softness / one;
        let about = match (wash.what, cell) {
            (None, _) => tr(NO_EDGE),
            (Some(_), _) if !wash.may_fade() => tr("What it paints has a hard edge."),
            (Some(_), Some(_)) => tr("How wide the edge fades, in percent of a cell."),
            (Some(_), None) => tr("How wide the edge fades, in map units."),
        };
        let range = 0.0..=(crate::canvas::biome::MAX_SOFTNESS_MU / one).min(if cell.is_some() { 100.0 } else { f64::INFINITY });
        let (suffix, unit, widest) = if cell.is_some() { (" %", "%", "100 %") } else { ("", tr("map units"), "64") };
        let value = BarValue { name: tr("Soft edge"), about, range, step: 1.0, suffix, unit, rail: rail.unwrap_or_default(), widest };
        let edge = value.show_in(ui, rail.is_some(), wash.may_fade(), &mut softness);
        if edge.changed() {
            self.painting.biome.wash_mut(brush).softness = softness * one;
        }
        // Said once it settles: on release, or at each key step.
        if edge.drag_stopped() || edge.changed() && !edge.dragged() {
            let n = format!("{softness:.0}");
            self.say(if cell.is_some() { trf("Soft edge {n} % of a cell.", &[("n", &n)]) } else { trf("Soft edge {n} map units.", &[("n", &n)]) });
        }
        edge.has_focus()
    }

    /// How far its edge wanders, shown likewise.
    fn biome_roughness(&mut self, ui: &mut Ui, rail: Option<f32>) -> bool {
        let brush = self.wash_in_hand();
        let mut rough = (self.painting.biome.wash(brush).roughness * 100.0).round();
        let about = tr("How far the edge wanders from the brush's circle: 0 % keeps it round. A wide soft edge hides the finest of it.");
        let value =
            BarValue { name: tr("Roughness"), about, range: 0.0..=100.0, step: 1.0, suffix: " %", unit: "%", rail: rail.unwrap_or_default(), widest: "100 %" };
        let edge = value.show_in(ui, rail.is_some(), true, &mut rough);
        if edge.changed() {
            self.painting.biome.wash_mut(brush).roughness = rough / 100.0;
        }
        if edge.drag_stopped() || edge.changed() && !edge.dragged() {
            self.say(trf("Roughness {n} %.", &[("n", &format!("{rough:.0}"))]));
        }
        edge.has_focus()
    }

    /// The widest form of the Biome brush's bar whose groups fit the rows there are, from here on: `longest` is the widest
    /// colour's name.
    fn biome_form(&self, ui: &Ui, brush: Brush, longest: f32) -> BiomeForm {
        let many = crate::canvas::biome::paints(brush).len();
        let two = ui.data(|d| d.get_temp::<bool>(two_rows_id())).unwrap_or(false);
        let now = (ui.spacing().item_spacing.x, ui.spacing().button_padding.x);
        let fits = |form: BiomeForm| {
            let (gap, padding) = form.spacing(now);
            let label = |text: &str| text_width(ui, text) + gap + NAME_GAP;
            let button = |text: &str| text_width(ui, text) + 2.0 * padding + gap;
            let rail = if form == BiomeForm::Closest { 0.0 } else { layers::TIGHT_RAIL + gap };
            let number = |widest: &str| rail + button(widest) + FIELD_EDGE;
            let size = form.size_rail() + button(WIDEST_SIZE) + FIELD_EDGE + gap;
            let keep = ui.spacing().icon_width + ui.spacing().icon_spacing + text_width(ui, tr("Keep size on screen")) + gap;
            let swatches = biome_swatches_width(ui, many);
            let groups = [
                BRUSH_ICON + gap + label(tr(brush.name())) + self.worked_into(brush).map_or(0.0, |[into, _]| text_width(ui, &into) + gap),
                label(self.size_name()) + size + keep,
                swatches + longest + gap,
                button(tr(self.erase_words(brush).0)),
                if fades(brush) { label(tr("Soft edge")) + number("64") } else { 0.0 } + label(tr("Roughness")) + number("100 %"),
                button(tr("Put away")),
            ];
            let (mut rows, mut left) = (if two { 2 } else { 1 }, ui.available_size_before_wrap().x);
            groups.iter().all(|&group| {
                // With the divider before it.
                let group = group + gap + 6.0;
                if group > left {
                    (rows, left) = (rows - 1, later_row(ui));
                }
                left -= group;
                rows > 0
            })
        };
        [BiomeForm::Whole, BiomeForm::Close, BiomeForm::ShortSize, BiomeForm::ShortClosest].into_iter().find(|f| fits(*f)).unwrap_or(BiomeForm::Closest)
    }

    /// What kind of mountains, hills or trees `brush` sprays: one of its tray entry's, the usual among them. A radio group, named beside
    /// it, on the bar in the bar's `form` (a list where there is no room for that) or as a strip in Properties; its place stays whichever is chosen. Whether it has
    /// the keyboard.
    fn kind_choice(&mut self, ui: &mut Ui, t: &Tokens, brush: Brush, bar: Option<SprayForm>) -> bool {
        let all: Vec<(Brush, &str)> = brush.every_kind().map(|(kind, name)| (kind, tr(name))).collect();
        let mut about = |ui: &Ui, kind: Brush| {
            // A kind no loaded pack has cannot be chosen, and says why.
            let missing = self.spray_unavailable(kind);
            About {
                picture: Some(self.picture_of_brush(ui, kind)),
                missing: missing.is_some(),
                told: Some(missing.unwrap_or_else(|| tr(kind.summary()).to_owned())),
                beside: bar.is_none_or(|form| form.pictures || form.list),
            }
        };
        let (chosen, focused) = if bar.is_some_and(|form| form.list) {
            let name = all.iter().find(|(kind, _)| *kind == brush).map_or("", |(_, name)| name);
            let mut chosen = None;
            let shown = egui::ComboBox::from_id_salt("kind").selected_text(name).show_ui(ui, |ui| {
                for (kind, name) in &all {
                    let (told, on) = (about(ui, *kind), *kind == brush);
                    let words = RichText::new(*name).color(if on { t.on_accent } else { t.text });
                    let r = ui.add_enabled(on || !told.missing, told.button(words).selected(on).frame_when_inactive(on));
                    if told.tell(r, name).clicked() {
                        chosen = Some(*kind).filter(|kind| *kind != brush);
                    }
                }
            });
            let r = shown.response;
            ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(trf("Kind: {kind}", &[("kind", name)])));
            (chosen, r.has_focus())
        } else if bar.is_some() {
            steps::told_choices(ui, t, (tr("Kind"), tr("kind")), &all, brush, false, Some(&mut about))
        } else {
            let mut now = brush;
            let has = form::told_strip(ui, t, ("Kind", "kind"), (None, Some(&mut about)), &all, &mut now, false);
            (Some(now).filter(|now| *now != brush), has)
        };
        if let Some(kind) = chosen {
            self.switch_kind(kind);
            // Chosen with the pointer, the map is what comes next; by keyboard the choice keeps it.
            if by_pointer(ui.ctx()) {
                self.focus = Some(Focus::Canvas);
            }
        }
        focused
    }

    /// How wide each part of a spray brush's bar is after its heading, in order: those that stay together on a row are one.
    fn spray_groups(&self, ui: &Ui, brush: Brush, form: SprayForm) -> Vec<f32> {
        let gap = ui.spacing().item_spacing.x;
        let mut groups = Vec::new();
        if self.has_kinds(brush) {
            let picture = if form.pictures { kind_pictures::SIZE.x + ui.spacing().icon_spacing } else { 0.0 };
            let each = brush.every_kind().map(|(_, name)| controls_width(ui, &[tr(name)]) + picture);
            let kinds: f32 = if form.list { each.fold(0.0, f32::max) + ui.spacing().icon_width + ui.spacing().icon_spacing } else { each.sum() };
            groups.push(text_width(ui, tr("Kind:")) + NAME_GAP + gap + kinds);
        }
        let size = self.next_size_width(ui, &crate::app::sizes::Of::Brush(brush));
        groups.extend([self.size_group_width(ui, form.size), density_value(form.density).width(ui), size].map(|width| width + 9.0 + gap));
        groups.extend([controls_width(ui, &["__ Colour"]), controls_width(ui, &[self.keep_on_land_name()]) + gap]);
        groups.push(controls_width(ui, &[tr("Put away")]) + 9.0 + gap);
        groups
    }

    /// The widest form of a spray brush's bar that fits the rows there are, `taken` of the first being used: first the size has a
    /// shorter slider, then the density, then everything stands closer, then the kinds have no pictures, then the density no slider, and last
    /// the kinds are a list.
    fn spray_form(&self, ui: &mut Ui, brush: Brush, taken: f32) -> SprayForm {
        let two = ui.data(|d| d.get_temp::<bool>(two_rows_id())).unwrap_or(false);
        let was = (ui.spacing().item_spacing.x, ui.spacing().button_padding.x);
        let whole = SprayForm { size: SIZE_SLIDER, density: DENSITY_SLIDER, pictures: true, list: false, closest: false };
        let short = SprayForm { size: layers::TIGHT_RAIL, ..whole };
        let both = SprayForm { density: layers::TIGHT_RAIL, ..short };
        let close = SprayForm { closest: true, ..both };
        let named = SprayForm { pictures: false, ..close };
        let number = SprayForm { density: 0.0, ..named };
        let last = SprayForm { list: true, ..number };
        let fits = |ui: &mut Ui, form: SprayForm| {
            if form.closest {
                (ui.spacing_mut().item_spacing.x, ui.spacing_mut().button_padding.x) = CLOSEST;
            }
            let (mut rows, mut left) = (if two { 2 } else { 1 }, ui.available_size_before_wrap().x - taken);
            let all = self.spray_groups(ui, brush, form).into_iter().all(|group| {
                if group > left {
                    (rows, left) = (rows - 1, later_row(ui));
                }
                left -= group;
                rows > 0
            });
            (ui.spacing_mut().item_spacing.x, ui.spacing_mut().button_padding.x) = was;
            all
        };
        [whole, short, both, close, named, number].into_iter().find(|form| fits(ui, *form)).unwrap_or(last)
    }

    /// The context bar with the eraser in hand: its size, what it rubs out, one of the kinds the layer has or everything (a strip; a list
    /// where the rows have no room for that), and Put away. F6 reaches it, at what is chosen.
    fn eraser_bar(&mut self, ui: &mut Ui, eraser: Brush) {
        let t = Tokens::get(ui.ctx());
        let focus = self.take_focus(Focus::ContextBar);
        brush_heading(ui, &t, eraser);
        if let Some(name) = self.erased_in_one() {
            let [painted, whole] = [crate::app::worked::short(&name), name].map(|name| trf("In: {layer}", &[("layer", &name)]));
            if let Some(r) = bar_text(ui, RichText::new(&painted).color(t.text_dim), self.size_group_width(ui, SIZE_SLIDER)) {
                whole_name(ui, r, &painted, &whole);
            }
        } else {
            ui.skip_ahead_auto_ids(1);
        }
        let mut focused = self.size_group(ui, SIZE_SLIDER);
        if let Some(none) = self.nothing_to_erase() {
            let words = trf("No symbols in {layer}", &[("layer", &self.active_core().map_or_else(String::new, |c| tr(c.english_name()).to_owned()))]);
            bar_group(ui, text_width(ui, &words));
            ui.label(RichText::new(words).color(t.text_dim)).on_hover_text(none);
            bar_group(ui, controls_width(ui, &[tr("Put away")]));
            return self.spray_put_away(ui, eraser, focused);
        }
        let named: Vec<(What, String)> = self.erasable().into_iter().map(|w| (w, self.erased_name(w))).collect();
        let all: Vec<(What, &str)> = named.iter().map(|(w, name)| (*w, name.as_str())).collect();
        let now = self.painting.erase.what;
        let now_named = self.erased_name(now);
        let strip = controls_width(ui, &all.iter().map(|(_, name)| *name).collect::<Vec<_>>());
        let need = text_width(ui, tr("Rubs out:")) + ui.spacing().item_spacing.x + NAME_GAP + strip;
        let ends = controls_width(ui, &[tr("Put away")]) + 2.0 * (6.0 + ui.spacing().item_spacing.x);
        // On one row with the rest, or on two of the narrow window's.
        let two = ui.data(|d| d.get_temp::<bool>(two_rows_id())).unwrap_or(false);
        let fits = need + ends <= if two { later_row(ui) } else { ui.available_size_before_wrap().x };
        bar_group(ui, if fits { need } else { controls_width(ui, &[tr("Rubs out:"), &now_named, "__"]) });
        name_gap(ui);
        ui.label(tr("Rubs out:"));
        let mut chosen = None;
        if let [(_, only)] = all.as_slice() {
            ui.label(*only);
        } else if fits {
            let (made, has) = steps::choices(ui, &t, tr("Rubs out"), tr("rubbed out"), &all, now, focus);
            chosen = made;
            focused |= has;
        } else {
            let shown = egui::ComboBox::from_id_salt("rubs out").selected_text(now_named.as_str()).show_ui(ui, |ui| {
                for (what, name) in &all {
                    if ui.selectable_label(*what == now, *name).clicked() {
                        chosen = Some(*what);
                    }
                }
            });
            let r = shown.response;
            ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(trf("Rubs out: {what}", &[("what", &now_named)])));
            if focus {
                r.request_focus();
            }
            focused |= r.has_focus();
        }
        if let Some(what) = chosen {
            self.choose_erased(what);
        }
        match self.painting.erase.what {
            What::Land => focused |= self.shore_group(ui, &t, &Shore::ALL.map(|(shore, name)| (shore, tr(name))), false),
            What::Ground => {
                bar_group(ui, controls_width(ui, &[tr("Roughness"), "100 %"]) + layers::TIGHT_RAIL);
                focused |= self.biome_roughness(ui, Some(layers::TIGHT_RAIL));
            }
            _ => {}
        }
        bar_group(ui, controls_width(ui, &[tr("Put away")]));
        self.spray_put_away(ui, eraser, focused);
        let hint = tr(eraser.short_hint());
        let more = self.how_to_erase();
        self.bar_hint(ui, hint, t.text_dim, &more, self.about_room(ui));
    }

    /// The context bar with a spray brush in hand (R5 V5b1; mockups 03 and 08): its icon and name,
    /// the user layer it places into (when there are several), the kinds of Mountains,
    /// Hills and Forests ([`Brush::every_kind`]), Scatter's mix (a button opening Symbols) or why there is
    /// none, the size, the
    /// density, Keep on land and Put away. With four kinds to choose from it stays on its one row in the app's own window. F6 reaches it (the density first).
    fn spray_bar(&mut self, ui: &mut Ui, brush: Brush) {
        let t = Tokens::get(ui.ctx());
        let focus = self.take_focus(Focus::ContextBar);
        let mut focused = false;
        let kinds = if self.has_kinds(brush) { brush.kinds() } else { &[] };
        brush_heading(ui, &t, brush);
        // The user layer it places into, when the terrain layer has more than one to choose from.
        let into = self.spray_into().map(|layer| [crate::app::worked::short(&layer), layer].map(|layer| trf("Into: {layer}", &[("layer", &layer)])));
        // The layer's name, cut short where it is long, is worth more than the sliders' length.
        let named = into.as_ref().map_or(0.0, |[name, _]| text_width(ui, name).min(3.0 * LEAST_TEXT) + ui.spacing().item_spacing.x);
        let mixed = if brush == Brush::Scatter { controls_width(ui, &[tr("No symbols chosen")]) } else { 0.0 };
        let form = self.spray_form(ui, brush, named + mixed);
        if form.closest {
            (ui.spacing_mut().item_spacing.x, ui.spacing_mut().button_padding.x) = CLOSEST;
        }
        let controls: f32 = self.spray_groups(ui, brush, form).iter().sum();
        if let Some([painted, whole]) = into {
            if let Some(r) = bar_text(ui, RichText::new(&painted).color(t.text_dim), controls) {
                whole_name(ui, r, &painted, &whole);
            }
        } else {
            // Its place kept, so a layer coming or going never takes the keyboard from a control.
            ui.skip_ahead_auto_ids(1);
        }
        if !kinds.is_empty() {
            name_gap(ui);
            ui.label(tr("Kind:"));
            focused |= self.kind_choice(ui, &t, brush, Some(form));
        }
        match self.spray_mix(brush) {
            // The other brushes' names say what they spray, and the status line names each symbol.
            Ok(mix) if kinds.is_empty() => {
                // The first symbol and how many more; all of them on hover and in the description.
                let names: Vec<String> = mix.iter().map(|s| library::slot_label(s)).collect();
                let all = if brush == Brush::Scatter { mix::summary(&self.steps.mix) } else { names.join(", ") };
                let all = trf("Mix: {names}", &[("names", &all)]);
                let shown = match names.len() {
                    0 | 1 => all.clone(),
                    n => trf("Mix: {first} and {n} more", &[("first", &names[0]), ("n", &(n - 1).to_string())]),
                };
                if brush == Brush::Scatter {
                    // Scatter's mix is chosen in Symbols: the mix opens and closes it.
                    let open = self.sheet == Some(Sheet::Symbols);
                    // The names while they fit, else how many there are; never a word cut short.
                    let count = trf("Mix ({n})", &[("n", &self.steps.mix.len().to_string())]);
                    let least = controls_width(ui, &[&count]);
                    let room = (ui.available_width() - controls).max(least);
                    let shown = [all.clone(), shown].into_iter().find(|text| controls_width(ui, &[text]) <= room).unwrap_or(count);
                    wrap_if_needed(ui, least);
                    let pick = ui
                        .scope_builder(egui::UiBuilder::new().scope_id(egui::Id::unique("scatter-mix")).layout(Layout::left_to_right(Align::Center)), |ui| {
                            ui.set_max_width(room);
                            ui.add(panel_toggle(&t, shown.as_str(), open, false).truncate())
                        })
                        .inner
                        .on_hover_text(&all);
                    pick.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, &shown));
                    ui.ctx().accesskit_node_builder(pick.id, |n| n.set_description(format!("{all}. {}", tr("Opens Symbols to choose them."))));
                    focused |= pick.has_focus();
                    if pick.clicked() {
                        if open {
                            self.close_sheet();
                        } else {
                            self.open_sheet(Sheet::Symbols);
                        }
                    }
                } else if let Some(r) = {
                    // Where the bar goes on in another row anyway, the mix is whole.
                    let left = ui.available_size_before_wrap().x;
                    // Cut short rather than send the size, which would fit beside it, to the next row.
                    let size = self.size_group_width(ui, form.size) + 9.0;
                    let room = if left >= controls { left - controls } else { left - size };
                    // Never a name cut short: how many there are, where the names have not the room.
                    let count = message(&fantasymapcraft_base::Message::plural("Mix: {n} kind", "Mix: {n} kinds", names.len() as u64));
                    let shown = if text_width(ui, &shown) <= room { shown } else { count };
                    if left >= controls {
                        bar_text(ui, RichText::new(shown), controls)
                    } else if left >= size + 2.0 * LEAST_TEXT {
                        bar_text(ui, RichText::new(shown), size)
                    } else {
                        name_gap(ui);
                        Some(bar_wrapped_label(ui, RichText::new(shown)))
                    }
                } {
                    let r = r.on_hover_text(&all);
                    ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(all));
                }
            }
            Ok(_) => {}
            // What there is, as Fill with symbols says it; the status line says what to do.
            Err(why) if brush == Brush::Scatter => drop(bar_wrapped_label(ui, RichText::new(tr("No symbols chosen")).color(t.text_dim)).on_hover_text(why)),
            Err(why) => drop(bar_text(ui, RichText::new(why).color(t.text_dim), controls)),
        }
        focused |= self.size_group(ui, form.size);
        bar_group(ui, density_value(form.density).width(ui));
        let density = self.spray_density_number(ui, Some(form.density));
        if focus {
            density.request_focus();
        }
        focused |= density.has_focus();
        bar_group(ui, self.next_size_width(ui, &crate::app::sizes::Of::Brush(brush)));
        focused |= self.next_size_bar(ui);
        focused |= self.next_colour_menu(ui, &t, tr("Colour"));
        focused |= self.keep_on_land_box(ui).has_focus();
        bar_group(ui, controls_width(ui, &[tr("Put away")]));
        self.spray_put_away(ui, brush, focused);
    }

    /// Put away at the end of a spray brush's settings, of which one has the keyboard if `focused`.
    fn spray_put_away(&mut self, ui: &mut Ui, brush: Brush, mut focused: bool) {
        let done = put_away(ui, tr("Puts the brush away."));
        focused |= done.has_focus();
        if done.clicked() {
            self.drop_brush();
            self.say(trf("{brush} put away.", &[("brush", tr(brush.name()))]));
        }
        if focused {
            self.canvas.region_focus = Some(Focus::ContextBar);
        }
    }

    /// How many rows the tools of the layer that needs the most take in `room` points, `icon` beside a brush's name: every layer has
    /// as many, so the canvas and the tabs keep their places from one to the next.
    fn tray_rows(&self, ui: &Ui, room: f32, icon: f32, short: bool) -> usize {
        let rows = |core: CoreKind| {
            let brush = |b: &Brush| tray_width(ui, tray_word(b.command(), tr(b.name()), short), icon);
            let (brushes, eraser) = eraser_apart(Brush::ALL.into_iter().filter(|b| b.is_for(core) && b.entry() == *b));
            let ids = self.tools_of(core);
            let last = eraser_place(&ids);
            // In the order they are drawn, as that says where a row ends.
            let mut tools: Vec<f32> = brushes.iter().map(brush).collect();
            for (i, id) in ids.iter().enumerate() {
                if i == last {
                    tools.extend(eraser.iter().map(brush));
                }
                let Some(spec) = self.registry.get(id) else { continue };
                let label = self.tool_words_in(Some(core), id).map_or(tr(spec.title), |(label, _)| label);
                tools.push(tray_width(ui, tray_word(id, label, short), 0.0));
            }
            if last == ids.len() {
                tools.extend(eraser.iter().map(brush));
            }
            let measure = std::iter::once(tray_width(ui, tr("Measure"), 0.0));
            let gap = ui.spacing().item_spacing.x;
            let apart = |w: f32| w + gap;
            let (rows, _) = tools
                .into_iter()
                .chain(measure)
                .map(apart)
                .fold((1, 0.0), |(rows, x), w| if x > 0.0 && x + w - gap > room { (rows + 1, w) } else { (rows, x + w) });
            rows
        };
        self.cores().into_iter().map(rows).max().unwrap_or(1)
    }

    /// The zoom controls keep their place at the right; tools that don't fit beside them go on to another row
    /// (#715). Returns the height its rows take.
    fn tray(&mut self, ui: &mut Ui, frame: f32) -> f32 {
        let t = Tokens::get(ui.ctx());
        let whole = ui.max_rect();
        let zoom = format!("{:.0} %", self.canvas.zoom_percent());
        let sign = theme::TARGET + ui.spacing().item_spacing.x;
        let beside = controls_width(ui, &[tr("Hide panels"), tr("Fit"), &zoom]) + ["+", "−"].iter().map(|s| controls_width(ui, &[s]).max(sign)).sum::<f32>();
        // Rows past the panel's height, while it is held, don't move the panels beside it.
        ui.advance_cursor_after_rect(whole);
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(whole));
        // With text so large that the zoom controls take half the width, they get a row of their own.
        let own_row = beside > whole.width() / 2.0;
        let row = egui::vec2(whole.width() - if own_row { 0.0 } else { beside }, TRAY - frame);
        let (step, layout) = (context_row_step(ui), Layout::left_to_right(Align::Center).with_main_wrap(true));
        // Select and Pan, then the layer's tools beside them: rows of those past the first begin under the first of them.
        let view = egui::vec2(row.x, row.y);
        let left = ui.allocate_ui_with_layout(view, Layout::left_to_right(Align::Center), |ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            self.view_tools(ui);
            bar_separator(ui);
            ui.min_rect().right() + ui.spacing().item_spacing.x
        });
        // A row is no higher than the step to the next, and its middle is the panel's: rows that overlapped were taken for one by egui where a row
        // began with a longer word than all of the row before, and each after it was twice as high.
        let high = step.min(row.y);
        let above = (row.y - high) / 2.0;
        let tools_at = egui::Rect::from_min_size(egui::pos2(left.inner, whole.top() + above), egui::vec2((whole.left() + row.x - left.inner).max(0.0), high));
        // With text so large that the zoom controls stand under the tools, room for other layers' tools would push them out of sight.
        let icon = 24.0 + ui.spacing().icon_spacing;
        let wide = if own_row { 1 } else { self.tray_rows(ui, tools_at.width(), icon, false) };
        // Where they need another row they stand closer, if that saves one.
        let was = (ui.spacing().item_spacing.x, ui.spacing().button_padding.x);
        (ui.spacing_mut().item_spacing.x, ui.spacing_mut().button_padding.x) = CLOSE;
        let closer = if wide > 1 { self.tray_rows(ui, tools_at.width(), icon, false) } else { wide };
        // And if that is not enough, with shorter words where those save one.
        let shorter = if closer > 1 { self.tray_rows(ui, tools_at.width(), icon, true) } else { closer };
        (ui.spacing_mut().item_spacing.x, ui.spacing_mut().button_padding.x) = was;
        let short = shorter < closer;
        let (close, most) = (short || closer < wide, shorter.min(closer).min(wide));
        let rows = ui.scope_builder(egui::UiBuilder::new().max_rect(tools_at).layout(layout), |ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            ui.spacing_mut().item_spacing.y = step - high;
            if close {
                (ui.spacing_mut().item_spacing.x, ui.spacing_mut().button_padding.x) = CLOSE;
            }
            let tools = self.tray_tools();
            let (brushes, eraser) = eraser_apart(self.tray_brushes());
            // A spray brush without symbols of its kind is greyed out, saying why (rule 15); the
            // tray's keyboard entry (Alt+number, F6) is its first entry that can be taken.
            let unavailable: Vec<Option<String>> = brushes.iter().map(|b| self.spray_unavailable(*b)).collect();
            let first = first_takeable(&unavailable);
            for (i, (brush, unavailable)) in brushes.iter().zip(unavailable).enumerate() {
                self.tray_brush(ui, *brush, unavailable, (i == first, short));
            }
            let last = eraser_place(&tools);
            for (i, id) in tools.iter().enumerate() {
                if i == last {
                    eraser.iter().for_each(|brush| self.tray_brush(ui, *brush, None, (false, false)));
                }
                let i = i + brushes.len();
                let Some(spec) = self.registry.get(id).copied() else { continue };
                let (label, does) = self.tool_words(id).unwrap_or_else(|| (tr(spec.title), tr(spec.beginner)));
                let mut label = label.to_owned();
                if !spec.status.is_ready() {
                    label = format!("{label} ({})", tr("not finished"));
                }
                let in_hand = self.steps.active.is_some_and(|k| k.tool_id() == *id)
                    || self.tracing() && *id == "paper.place_reference"
                    || self.generating() && *id == "world.generate"
                    || self.dressing() && *id == "world.dress"
                    || self.placing.is_some() && *id == "symbol.place"
                    || self.labeling.is_some() && *id == "label.add";
                // Its panel is open while another tool, or Select, is in hand.
                let open = !in_hand
                    && match *id {
                        "paper.set" => self.sheet == Some(Sheet::Paper),
                        "look.apply" => self.sheet == Some(Sheet::Look),
                        "look.recolour" => self.sheet == Some(Sheet::Palette),
                        "finish.scale_bar" => self.sheet == Some(Sheet::Finish),
                        "finish.title" => self.sheet == Some(Sheet::Title),
                        "finish.travel_grid" => self.sheet == Some(Sheet::TravelGrid),
                        "symbol.place" => self.sheet == Some(Sheet::Symbols) && !self.mixing(),
                        _ => false,
                    };
                // In the window's words, or the command's plain line: its summary is written for programs and the command line.
                let mut hover = does.to_owned();
                if let Some(note) = spec.status.note() {
                    hover = format!("{hover}\n{}", trf("Not finished: {what}", &[("what", &english(&note))]));
                }
                let shown = tray_word(id, &label, short);
                let size = egui::vec2(tray_width(ui, shown, 0.0), 0.0);
                let button = if open { panel_toggle(&t, shown, true, true) } else { tray_button(&t, shown, in_hand) }.min_size(size);
                let r = ui.add(button).on_hover_text(&hover);
                // A tool of the toolbar: its name starts with its label (rule 21), then what it is; described by what it
                // does.
                let named = match spec.status.note() {
                    Some(note) => format!("{label}, {}, {}", tr("tool"), trf("not finished: {what}", &[("what", &english(&note))])),
                    None => format!("{label}, {}", tr("tool")),
                };
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, in_hand || open, &named));
                ui.ctx().accesskit_node_builder(r.id, |n| tool_words::describe(n, does, id));
                if i == first && self.take_focus(Focus::FirstTool) {
                    r.request_focus();
                }
                if r.has_focus() {
                    self.canvas.region_focus = Some(Focus::FirstTool);
                }
                if r.clicked() {
                    spend_press(ui);
                    self.activate_tool(id);
                }
            }
            if last == tools.len() {
                eraser.iter().for_each(|brush| self.tray_brush(ui, *brush, None, (false, false)));
            }
            self.measure_tool(ui);
            ui.min_rect().bottom()
        });
        let bottom = (rows.inner + above - whole.top()).max(row.y + (most - 1) as f32 * step);
        let right = if own_row {
            egui::Rect::from_min_size(egui::pos2(whole.left(), whole.top() + bottom), row)
        } else {
            // On the first row's line, however many rows of tools there are.
            egui::Rect::from_min_max(egui::pos2(whole.right() - beside, whole.top()), egui::pos2(whole.right(), whole.top() + row.y))
        };
        // Laid out as they are read, against the right edge: their width has a gap past the last, and a button's margins
        // round the percentage, which is not one.
        let right = right.with_min_x((right.right() - beside + ui.spacing().item_spacing.x + 2.0 * ui.spacing().button_padding.x).max(right.left()));
        let zooms = ui.scope_builder(egui::UiBuilder::new().max_rect(right).layout(Layout::left_to_right(Align::Center)), |ui| {
            // Named by the sign shown, then what it does (rule 21), as the start screen's are.
            let out = ui.add(small_button("−")).on_hover_text(tr("Zoom out"));
            out.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("−, {}", tr("zoom out"))));
            if out.clicked() {
                self.canvas.zoom_by(0.5);
            }
            ui.label(zoom);
            let closer = ui.add(small_button("+")).on_hover_text(tr("Zoom in"));
            closer.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("+, {}", tr("zoom in"))));
            if closer.clicked() {
                self.canvas.zoom_by(2.0);
            }
            if ui.button(tr("Fit")).clicked() {
                self.canvas.refit();
            }
            if self.keys.hint(ui.button(tr("Hide panels")), "view.hide_panels").clicked() {
                self.panels_hidden = true;
            }
        });
        bottom + frame + if own_row { zooms.response.rect.height().max(row.y) } else { 0.0 }
    }

    /// `brush`'s button in the tray, greyed out for the reason `unavailable`; the `first` one takes the keyboard as the tray does.
    /// `short`: by a shorter word.
    fn tray_brush(&mut self, ui: &mut Ui, brush: Brush, unavailable: Option<String>, (first, short): (bool, bool)) {
        let on = self.painting.brush.is_some_and(|b| b.entry() == brush);
        let t = Tokens::get(ui.ctx());
        let label = tr(brush.name());
        let ink = if on {
            t.on_accent
        } else if unavailable.is_some() {
            t.text_dim
        } else {
            t.text
        };
        let image = icons::image(ui.ctx(), brush.icon(), 24.0).tint(ink);
        // The label in the selected colour too: egui's button keeps its own text colour (contrast, rule 21).
        let word = tray_word(brush.command(), label, short);
        let size = egui::vec2(tray_width(ui, word, 24.0 + ui.spacing().icon_spacing), 0.0);
        let text = RichText::new(word).color(ink);
        let r = ui.add_enabled(unavailable.is_none(), egui::Button::image_and_text(image, text).selected(on).min_size(size));
        let r = match &unavailable {
            Some(why) => r.on_disabled_hover_text(why),
            None if brush.is_eraser() => self.keys.hint(r.on_hover_text(tr(brush.summary())), "tool.eraser"),
            None => r.on_hover_text(tr(brush.summary())),
        };
        // A brush of the toolbar: named by its label, then what it is; described by what it does, or why it
        // cannot be taken (rule 21; the tray's invariant 1).
        let named = format!("{label}, {}", tr("tool"));
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, unavailable.is_none(), on, &named));
        let does = unavailable.as_deref().unwrap_or(tr(brush.summary()));
        ui.ctx().accesskit_node_builder(r.id, |n| tool_words::describe(n, does, brush.command()));
        if first && self.take_focus(Focus::FirstTool) {
            r.request_focus();
        }
        if r.has_focus() {
            self.canvas.region_focus = Some(Focus::FirstTool);
        }
        if r.clicked() {
            spend_press(ui);
            self.choose_brush(brush);
        }
    }

    /// Select and Pan, first in every layer's tray (D157): the editor's own tools, which run no
    /// command (so their names say what they do, not ", tool").
    fn view_tools(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        let free = self.painting.brush.is_none()
            && !self.steps.is_active()
            && self.placing.is_none()
            && self.labeling.is_none()
            && !self.tracing()
            && !self.proposing();
        let select = free && !self.canvas.pan;
        let image = icons::image(ui.ctx(), "select", 24.0).tint(if select { t.on_accent } else { t.text });
        let text = RichText::new(tr("Select")).color(if select { t.on_accent } else { t.text });
        let r = self.keys.hint(ui.add(egui::Button::image_and_text(image, text).selected(select)), "tool.select");
        let named = format!("{}, {}", tr("Select"), tr("selects objects on the map"));
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, select, &named));
        if r.has_focus() {
            self.canvas.region_focus = Some(Focus::FirstTool);
        }
        if r.clicked() {
            self.choose_select();
        }
        let pan = free && self.canvas.pan;
        let image = icons::image(ui.ctx(), "pan", 24.0).tint(if pan { t.on_accent } else { t.text });
        let text = RichText::new(tr("Pan")).color(if pan { t.on_accent } else { t.text });
        let r = ui.add(egui::Button::image_and_text(image, text).selected(pan));
        let named = format!("{}, {}", tr("Pan"), tr("moves the view"));
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, pan, &named));
        if r.has_focus() {
            self.canvas.region_focus = Some(Focus::FirstTool);
        }
        if r.clicked() {
            self.choose_pan();
        }
    }

    /// Measure, last in every layer's tray: the layer's own tools come first, where a narrow window
    /// or large text shows only some.
    fn measure_tool(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        let measure = self.steps.active == Some(StepsKind::Measure);
        let size = egui::vec2(tray_width(ui, tr("Measure"), 0.0), 0.0);
        let r = ui.add(tray_button(&t, tr("Measure"), measure).min_size(size));
        let named = format!("{}, {}", tr("Measure"), tr("says how far or how large"));
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, measure, &named));
        if r.has_focus() {
            self.canvas.region_focus = Some(Focus::FirstTool);
        }
        if r.clicked() {
            spend_press(ui);
            self.activate_steps(StepsKind::Measure);
        }
    }

    /// What the status line and the canvas's name say while a Land or Sea brush is in hand in a
    /// look whose land has a coast table (R5 CO1b B2 steps 5a-ii and 5b, rule 15): on the GPU
    /// path a coast within the guard is treated live under the pen and nothing is said; past it
    /// (`canvas::live_admits`) the ripples follow when the pen lifts; on new land or the CPU path
    /// they are redrawn when it lifts; where the canvas cannot take the old ones away under the
    /// stroke (a translucent layer, land in another layer:
    /// [`crate::canvas::Canvas::coast_shows_through`]), it says they may show through. Why a
    /// stroke drawn got no live coast after all comes after.
    fn coast_at_pen_up(&self) -> Option<String> {
        let land = fantasymapcraft_pack::StyleKey::new(fantasymapcraft_doc::CoreKind::WorldLand.id()).ok();
        // The map on the canvas, in its own look.
        let drawn = self.session.drawn_view().0;
        let look = self.session.look_for(drawn)?;
        let painting = self.stroke_of().is_some_and(|b| matches!(b, Brush::Land | Brush::Sea))
            && land.and_then(|k| look.styles.get(&k)).is_some_and(|s| s.coast.is_some());
        if !painting {
            return None;
        }
        let verdict = match drawn {
            Some(map) => self.canvas.live_verdict(map, look),
            None => crate::canvas::LiveVerdict::PenUp,
        };
        let said = [crate::canvas::live_said(verdict), self.canvas.live_note()];
        let said: Vec<&str> = said.into_iter().flatten().collect();
        (!said.is_empty()).then(|| said.join(" "))
    }

    fn central(&mut self, ui: &mut Ui) {
        // The start screen: with no map open, or over the open map (R5 V8b).
        if self.screen_shown() {
            self.start(ui);
            // Over an open map, the picture is counted with the caches, beside the canvas's (R5 V8c;
            // history, surfaces and jobs do not yield to it: #369).
            if self.session.map().is_some() {
                self.session.set_cache_bytes(self.cached_bytes());
            }
            return;
        }
        // The view as drawn: a pen put down stages nothing, so no tile is drawn again for it (UT3).
        let (Some(map), view) = self.session.drawn_view() else { return self.start(ui) };
        // That view's own look: a newer one may have another.
        let Some(look) = self.session.look_for(Some(map)).cloned() else { return self.start(ui) };
        let map = map.clone();
        let newest = self.session.view().1;
        let kind = tr(map.kind().english());
        let land: usize = map.layers().iter().map(|c| c.nodes.iter().map(|n| n.objects().len()).sum::<usize>()).sum();
        let points = self.steps.active.map(|_| self.steps.points.len());
        let mut label = format!(
            "{}: {}, {}",
            tr("Map canvas"),
            trf("{kind}, {objects}", &[("kind", kind), ("objects", &layers::objects_text(land))]),
            self.canvas.describe(points)
        );
        if let Some(kind) = self.steps.active {
            label = format!("{label}, {}", self.steps_name(kind));
            if kind == StepsKind::Area {
                label = format!("{label}, {}", self.steps.area_name(self.area_kind()));
            }
            if kind == StepsKind::Fill {
                if self.steps.mix.is_empty() {
                    label = format!("{label}, {}", tr("no symbols chosen"));
                } else {
                    label = format!("{label}, {}", trf("symbols: {names}", &[("names", &mix::summary(&self.steps.mix))]));
                }
            }
        }
        let selected = self.canvas.select.len();
        if selected > 0 {
            label = format!("{label}, {}", trf("{n} selected", &[("n", &crate::i18n::integer(selected as u64))]));
        }
        let placed = self.canvas.select.polygon().len();
        if placed > 0 {
            label = format!(
                "{label}, {}",
                trf(if placed == 1 { "selection polygon of {n} point" } else { "selection polygon of {n} points" }, &[("n", &placed.to_string())])
            );
        }
        if let Some(slot) = &self.placing {
            let target = self.symbol_core(slot, map.kind());
            let name = library::slot_label(slot);
            label = format!("{label}, {}", trf("placing {symbol} into {layer}", &[("symbol", &name), ("layer", &self.worked_name(target))]));
            if let Some(why) = self.place_blocked() {
                label = format!("{label}. {why}");
            }
        }
        let brush = self.painting.brush.map(|b| {
            let mut readout = format!("{} · {} · {}", tr(b.name()), self.size_readout(), tr("[ ] size"));
            if b.washes() {
                readout = format!("{} · {} · {} · {}", tr(b.name()), tr(self.painting.biome.wash(b).what_name()), self.size_readout(), tr("[ ] size"));
            }
            if b.is_eraser() {
                readout = format!("{} · {} · {} · {}", tr(b.name()), self.erased_name(self.painting.erase.what), self.size_readout(), tr("[ ] size"));
            }
            // With several layers on the tab, the one it works in is worth more here than how the size is changed.
            let what = if b.is_eraser() {
                self.erased_in_one().map(|layer| {
                    format!("{} · {}", self.erased_name(self.painting.erase.what), trf("in {layer}", &[("layer", &crate::app::worked::short(&layer))]))
                })
            } else {
                let core = if b.sprays() { self.spray_core() } else { b.core() };
                let wash = self.painting.biome.wash(b).what.filter(|_| b.washes()).map(|what| format!("{} · ", tr(what.name()).to_lowercase()));
                let how = if b.washes() && self.painting.biome.wash(b).what.is_none() { "erases in {layer}" } else { "into {layer}" };
                self.worked_of_several(core).map(|layer| wash.unwrap_or_default() + &trf(how, &[("layer", &crate::app::worked::short(&layer))]))
            };
            if let Some(what) = what {
                readout = format!("{} · {what} · {}", tr(b.name()), self.size_short());
            }
            if let Some(n) = self.painting.erase.marked() {
                readout = format!("{readout} · {}", message(&fantasymapcraft_base::Message::plural("{n} to erase", "{n} to erase", n as u64)));
            }
            if let Some(n) = self.painting.spray.shown() {
                readout = format!("{readout} · {}", message(&fantasymapcraft_base::Message::plural("{n} to place", "{n} to place", n as u64)));
            }
            (self.footprint_width().unwrap_or(0.0) / 2.0, readout)
        });
        // On the CPU path the name says so and how strokes show, as the status line does (E1.7,
        // rule 15); on the GPU path the device is left to the status line, not read at each focus.
        let route = self.canvas.route();
        let simplified =
            self.canvas.simplified.as_ref().map(|why| trf("Simplified: {why}, so strokes show as their part of the map is drawn.", &[("why", why)]));
        match (&brush, route.is_gpu()) {
            (Some((_, readout)), true) if self.painting.brush == Some(Brush::River) => {
                label = format!("{label}, {readout}, {}", tr("the river is drawn when the pen lifts"));
            }
            (Some((_, readout)), true) if self.washes() => {
                label = format!("{label}, {readout}, {}", tr("the stroke shows faintly under the pen"));
            }
            (Some((_, readout)), true) if self.painting.brush == Some(Brush::Eraser) => {
                label = format!("{label}, {readout}, {}", tr("what goes is marked with a cross until the pen lifts"));
            }
            (Some((_, readout)), true) if self.painting.brush.is_some_and(Brush::sprays) => {
                label = format!("{label}, {readout}, {}", tr("what the stroke places shows faintly until the pen lifts"));
            }
            (Some((_, readout)), true) => {
                // Rule 15: a simplified frame draws no wet stroke, and the name says so.
                let strokes = simplified.clone().unwrap_or_else(|| tr("strokes show wet under the pen").to_owned());
                label = format!("{label}, {readout}, {strokes}");
            }
            (Some((_, readout)), false) => label = format!("{label}, {readout}. {}", route.sentence(false)),
            (None, false) => label = format!("{label}. {}", route.sentence(false)),
            (None, true) => {}
        }
        if let Some(said) = self.coast_at_pen_up() {
            label = then(label, &said);
        }
        for note in self.canvas.coast_notes(&map) {
            label = then(label, &note);
        }
        let own = self.session.view().0.and_then(|map| self.own_layer_on(map, CoreKind::WorldLand));
        self.canvas.own_land = own.map(|own| (own, self.painting.brush == Some(Brush::Sea)));
        self.canvas.sight = self.sighted().filter(|_| self.export.vtt.show);
        if self.canvas.sight.is_some() {
            label = then(label, tr("what a virtual tabletop will see is marked"));
        }
        let focus = self.take_focus(Focus::Canvas);
        let steps_pts = self.steps.active.map(|k| (self.steps.points.clone(), k));
        // The start screen's picture, while its worker runs past the screen, stays counted:
        // the tiles' allowance is measured again when it changes (R5 V8c).
        let picture = self.beside_canvas();
        if picture != self.picture.counted {
            self.picture.counted = picture;
            self.canvas.allowance_for = None;
        }
        // Both before the allowances are set, which leave out what they reserve; what the Biome brush gives back is counted with
        // the canvas by then.
        self.settle_biomes(ui.ctx(), view);
        self.start_hit_index(&map, view, &look);
        self.canvas.set_map_bytes(self.session.memory().committed);
        let reserved = self.reserved_out();
        if self.canvas.allowance_for != Some(newest) {
            // What the budget leaves beside what the session holds, measured when the view
            // changes; kept with the engine's reservations at that measurement added back, so
            // the allowances follow them below.
            self.session.set_cache_bytes(0);
            let allowance = self.session.cache_allowance().saturating_sub(picture);
            // The GPU's textures (D135): never evicted, so they are sized first, from what the
            // budget leaves beside everything but the caches.
            let surfaces = self.session.surface_allowance();
            self.canvas.allowance_base = (allowance.saturating_add(reserved), surfaces.saturating_add(reserved));
            self.canvas.allowance_reserved = None;
            self.canvas.allowance_surfaces = self.session.memory().surfaces;
            self.canvas.allowance_for = Some(newest);
        }
        let stored = self.session.stored_result_room();
        if self.canvas.allowance_reserved != Some((reserved, stored)) {
            // The engine's batches out, and the pieces beside the frames, reserve room the caches and surfaces leave to them (a
            // measurement counts it with the scheduler's): the allowances shrink as the
            // reservations grow and come back as they are released, between measurements too
            // (#328 PR 3a fix round 1).
            self.canvas.allowance_reserved = Some((reserved, stored));
            let (caches, surfaces) = self.canvas.allowance_base;
            self.canvas.set_allowance(caches.saturating_sub(reserved));
            // An atlas cannot be evicted like CPU tiles: shrink it to leave one stored result's
            // room, even before a worker can reserve that room (#327).
            self.canvas.set_surface_allowance(surfaces.saturating_sub(reserved).saturating_sub(stored));
        }
        let packs = self.session.packs().to_vec();
        let path = self.painting.path.clone();
        let river = self.painting.brush == Some(crate::canvas::brush::Brush::River);
        let sprays = self.painting.brush.is_some_and(|b| b.sprays() || b == Brush::Eraser);
        let biome = self.washes();
        self.settle_spray(view);
        let spray_ghosts = self.spray_ghosts_to_draw();
        let ghosts_generation = self.painting.spray.ghosts_generation;
        let marks = self.erase_marks();
        let kept = self.kept_radius();
        let view_of = brush.as_ref().map(|(radius, readout)| crate::canvas::BrushView {
            radius: *radius,
            kept: kept.as_ref().map(|f| f as &dyn Fn(f64, f64) -> f64),
            readout: (!self.painting.stroked).then_some(readout.as_str()),
            path: &path,
            wet: !river && !sprays && !biome,
            ghosts: &spray_ghosts,
            ghosts_generation,
            marks: &marks,
            rubs: self.painting.brush.is_some_and(Brush::is_eraser),
        });
        self.update_ghost();
        self.update_draft_drawing();
        self.update_lift();
        // A move given up is no news once the next is under way.
        if self.canvas.select.moving_by().is_some() && self.said() == Some(tr("Move cancelled: the objects stay where they were.")) {
            self.set_said(String::new(), false);
        }
        self.canvas.set_dim(self.dim());
        self.update_candidate();
        if self.sheet != Some(Sheet::Reference) {
            self.canvas.reference.opacity = None;
        }
        if self.sheet != Some(Sheet::Palette) {
            self.keep_map_colour();
        }
        if self.sheet != Some(Sheet::Paper) {
            self.paper_held = None;
        }
        self.canvas.transform.sized = self.props.sizing.as_ref().map(crate::app::draft::Sizing::resize);
        let house_edges = self.house_edges();
        let join_rooms = self.join_rooms();
        let land_area = self.land_area();
        // Held, the key turns the snapping round for as long as it is.
        self.steps.battle.turned = ui.input(|i| i.modifiers.command);
        // A tool whose layer is locked or hidden draws nothing: a press says why.
        let blocked = self.steps_blocked();
        let rect = self.snapper().filter(|_| self.draws_rect() && blocked.is_none());
        let lasso = rect.is_none() && blocked.is_none();
        let tool_view = if let Some((points, kind)) = &steps_pts {
            crate::canvas::ToolView::Steps(StepsView {
                points,
                closed: self.steps.closing(),
                accepts_lasso: kind.accepts_lasso() && lasso,
                extends_lasso: kind.accepts_lasso() && lasso && !matches!(kind, StepsKind::Fill | StepsKind::Houses),
                movable: matches!(
                    kind,
                    StepsKind::LandArea | StepsKind::Measure | StepsKind::Outline | StepsKind::Room | StepsKind::BattleWall | StepsKind::Cut | StepsKind::Split
                ) && rect.is_none(),
                sides: if *kind == StepsKind::Outline { self.outline_sides() } else { None },
                rooms: if *kind == StepsKind::Join { &join_rooms } else { &[] },
                edges: (*kind == StepsKind::Houses).then_some(&house_edges),
                rect,
                opening: self.snapper().filter(|_| *kind == StepsKind::Opening && blocked.is_none()).map(|s| (self.opening_cells(), s)),
            })
        } else if let Some(b) = view_of {
            crate::canvas::ToolView::Brush(b)
        } else if let Some(l) = self.labeling.as_ref().filter(|_| self.placing.is_none()) {
            crate::canvas::ToolView::Label(&l.line)
        } else if self.placing.is_some() {
            crate::canvas::ToolView::Place(self.ghost.as_ref().and_then(|(_, g)| g.as_ref()), self.ghost_to)
        } else if self.proposing() {
            crate::canvas::ToolView::Proposal(&land_area)
        } else if self.tracing() {
            crate::canvas::ToolView::Reference
        } else {
            crate::canvas::ToolView::None
        };
        let (host_gpu, moment) = (self.host.gpu.clone(), self.moment());
        let fonts = self.session.fonts().unwrap_or_else(|_| fantasymapcraft_derive::Fonts::none());
        let scene = crate::canvas::Scene { map: &map, view, look: &look, packs: &packs, fonts, gpu: host_gpu.as_ref() };
        // A click prefers the active layer's objects where they are seen (D159, D343).
        self.canvas.select.layer = self.active_core();
        // How long a view has waited for its coast treatments is read on the host's clock.
        self.canvas.clock = Some(std::sync::Arc::clone(&self.host.monotonic));
        self.canvas.parts.clone_from(&self.parts);
        // Properties is about what is selected, so the keys that move, turn and size it work from its buttons too.
        self.canvas.layers_focused = self.tree_has_keyboard() || self.sheet == Some(Sheet::Properties);
        // An undo since the last frame that did not come through `edit` (the redo list grew) ends a
        // live coast before its hand-off too.
        self.canvas.live_note_history(self.session.history().redo_steps().count());
        let part = within(self.parts.as_ref(), FramePart::Canvas);
        self.canvas.lattice = self.cursor_step();
        self.canvas.select.snapper = self.snapper().filter(|s| s.lattice.is_some());
        self.canvas.select.room_snapper = self.snapper();
        // Clicks that wait are for the map they were made on.
        self.canvas.select.now(moment);
        let mut events = self.canvas.show(ui, scene, tool_view, &label, focus, &mut self.keys);
        // What was chosen from a menu, say, gives way to the drawing too.
        if !events.pens.is_empty() || events.point.is_some() || events.place.is_some() || events.lasso.is_some() {
            self.canvas.select.chosen_now = false;
        }
        drop(part);
        if let Some(why) = blocked.filter(|_| self.canvas.lead().is_some() && ui.input(|i| i.pointer.primary_pressed())) {
            self.warn(why);
        }
        self.size_at_fit();
        if self.follow_zoom() {
            // The readouts above were drawn with the size before the zoom.
            ui.ctx().request_repaint();
        }
        // A coast treatment newly refused is said once, politely (rule 21), and so is a live
        // coast refused under a stroke.
        let mut refused = self.canvas.take_coast_refusals();
        refused.extend(self.canvas.take_live_fresh());
        if !refused.is_empty() {
            self.say(refused.join(" "));
        }
        // While a Start sets up the map, the canvas pans and zooms but edits nothing (R5 V8a).
        if self.setting() {
            if !events.pens.is_empty()
                || events.point.is_some()
                || events.lasso.is_some()
                || events.rect.is_some()
                || events.place.is_some()
                || events.finish
                || events.picker.is_some()
                || !events.point_actions.is_empty()
                || events.enter_points
            {
                self.refuse_while_setting();
            }
            events.pens.clear();
            events.point = None;
            events.lasso = None;
            events.rect = None;
            events.place = None;
            events.finish = false;
            events.picker = None;
            events.point_actions.clear();
            events.enter_points = false;
        }
        // A box released: on the committed view, its check runs on a worker reading the map the
        // session pins for it, so the memory ledger counts that snapshot until the worker exits.
        if self.canvas.select.wants_box() {
            let (committed, elsewhere, session) = (self.session.committed_view(), self.retired.len(), &mut self.session);
            let mut pin = || {
                let pinned = session.pin(fantasymapcraft_engine::Keys::NONE);
                (pinned, session.memory().committed)
            };
            events.said.extend(self.canvas.select.start_box(&scene, committed, elsewhere, &mut pin));
        }
        let part = within(self.parts.as_ref(), FramePart::Strokes);
        self.paint(&events.pens);
        drop(part);
        // The GPU canvas is composited after the frame's strokes are fed, so the wet stroke is this
        // frame's; each wet stroke's place in the session decides which tiles show it dry.
        let session = &self.session;
        let state = |tx| wet_state(session, tx);
        let part = within(self.parts.as_ref(), FramePart::Canvas);
        self.canvas.finish(ui, scene, &state);
        drop(part);
        self.session.set_cache_bytes(self.cached_bytes());
        let surfaces = self.canvas.surface_bytes();
        if surfaces != self.session.memory().surfaces {
            // What the GPU holds changed (the target or the atlas made): the caches' allowance is
            // measured again on the next frame.
            self.session.set_surface_bytes(surfaces);
            self.canvas.allowance_for = None;
        }
        // What an undo took out of the selection is kept until it has happened (#669).
        if let Some(p) = self.pending.iter().rfind(|p| crate::app::moves_history(p.tool)) {
            self.canvas.select.hold_dropped(p.tx);
        }
        // Only after this paint applied the current stored-result allowance, fed this
        // frame's pen and reported the surfaces. A smaller report clears the scheduler's
        // blocked fact: another pick must fail before an inline evaluation is allowed.
        if !self.pending.iter().any(|p| p.shown == 0) && self.canvas.allowance_reserved == Some((self.reserved_out(), self.session.stored_result_room())) {
            self.take_blocked_result();
            let settled = self.session.commit_ready_with_fallback();
            let settled = self.setup_settled(settled);
            self.outcomes(settled);
        }
        if events.focused {
            self.canvas.region_focus = Some(Focus::Canvas);
        }
        self.empty_sea_card(ui, &map);
        if let Some(at) = events.picker {
            self.ask_menu(Some(at));
        }
        // What selecting said, and the layer a click entered (D21), said after it.
        // An action's own words this frame stand: what is gone is said on the next.
        let lost = if self.props.acted { None } else { self.lost_layers(false) };
        let mut said = events.said.iter().cloned().chain(lost).collect::<Vec<_>>().join(" ");
        // Only while "Switch layer when I select something" is on (D21, the Layers panel).
        if let Some(core) = events.enter.filter(|_| self.layers.switch_on_select)
            && let Some(i) = self.tab_with(core)
            && i != self.layer
        {
            self.enter_layer_for_selection(i, Focus::Canvas);
            if events.node {
                // Entered from an object node (R5 V2e): the node keeps the keyboard.
                self.focus = None;
            }
            if let Some(entered) = self.said() {
                said = format!("{said} {entered}");
            }
        }
        // An action of Properties said what it did this frame (R5 V2f): the pruning it caused would
        // name the same objects again.
        if !said.is_empty() && !self.props.acted {
            self.say_from_canvas(said);
        }
        if self.canvas.select.take_called_off() {
            self.say_called_off(tr("The map changed before what you clicked was found, so nothing was done: click again."));
        }
        self.do_due();
        self.answer_menu();
        if events.escape {
            if let Some(brush) = self.painting.brush {
                self.drop_brush();
                self.leave_sheet_tool();
                self.focus = Some(Focus::Canvas);
                self.say(trf("{brush} put away: Select is in hand.", &[("brush", tr(brush.name()))]));
            } else if self.placing.is_some() {
                self.disarm_symbol();
            } else if self.labeling.is_some() && !self.drop_label_line() {
                self.put_label_tool_away();
            } else if self.proposing() {
                self.discard_proposal();
            } else if self.tracing() {
                self.choose_select();
            }
        }
        if let Some(p) = events.place {
            if self.labeling.is_some() {
                self.end_label_line(p);
            } else {
                self.place_armed_symbol(p);
            }
        }
        if let Some((what, by)) = events.move_objects {
            if what.rooms.is_empty() { self.move_objects(what.ids, by, events.nudge) } else { self.move_rooms(&what, by, events.nudge) }
        }
        if let Some((room, to)) = events.resize_room {
            self.resize_room(room, to);
        }
        if let Some(commit) = events.transform {
            self.transform_symbols(&commit);
        }
        if let Some(commit) = events.reference {
            self.place_reference_at(commit);
        }
        if let Some(pts) = events.lasso {
            if self.labeling.is_some() {
                self.open_label_line(pts);
            } else {
                self.finish_fill_lasso(pts);
            }
        }
        if let Some(corners) = events.rect {
            self.finish_rect(corners);
        }
        // A double-click on a street means it once: its second click would say that it is done already.
        let twice = events.finish && self.steps.active == Some(StepsKind::Houses);
        if let Some(p) = events.point.filter(|_| !twice) {
            if self.labeling.is_some() {
                self.add_label_point(p);
            } else {
                self.add_steps_point(p);
            }
        }
        if let Some((i, at)) = events.move_point {
            self.move_steps_point(i, at);
        }
        // Alt and an arrow slide the door or window placed last along its wall (R7 B0), or turn it to face across it.
        if events.focused && self.steps.active == Some(StepsKind::Opening) {
            let by = ui.input(|i| {
                let mut by = [0.0f64; 2];
                for (key, to) in [
                    (egui::Key::ArrowLeft, [-1.0, 0.0]),
                    (egui::Key::ArrowRight, [1.0, 0.0]),
                    (egui::Key::ArrowUp, [0.0, -1.0]),
                    (egui::Key::ArrowDown, [0.0, 1.0]),
                ] {
                    if i.modifiers.alt && i.key_pressed(key) {
                        by = [by[0] + to[0], by[1] + to[1]];
                    }
                }
                by
            });
            if by != [0.0, 0.0] {
                self.slide_opening_by(by);
            }
        }
        if let Some(i) = events.remove_at {
            self.remove_steps_point_at(i);
        }
        // An opening reached by keyboard: selected alone; its arrows, or the canvas's with it selected, slide it (R7).
        if let Some((plan, id)) = events.pick_opening
            && let Some(map) = self.session.view().0
        {
            let said = self.canvas.select.select_opening(map, plan, id);
            self.say(said);
        }
        if let Some((plan, id, toggle)) = events.choose_room
            && let Some(map) = self.session.view().0
        {
            let said = self.canvas.select.pick_room(map, plan, id, toggle);
            self.say(said);
        }
        if let Some((plan, id, by)) = events.slide_opening {
            self.slide_picked(plan, id, by);
        }
        if let Some(room) = events.pick_room {
            self.join_pick(room);
        }
        if events.remove_point {
            if self.labeling.is_some() {
                self.remove_label_point();
            } else {
                self.remove_steps_point();
            }
        }
        if events.finish && self.generating() {
            self.keep_generated();
        } else if events.finish && self.dressing() {
            self.keep_dressing();
        } else if events.finish {
            self.finish_steps();
        }
        if events.cancel {
            self.cancel_steps();
        }
        if events.enter_points {
            self.enter_point_editing();
        }
        for action in events.point_actions {
            self.apply_point_action(action);
        }
        // The label being typed, over the canvas where it goes.
        self.label_field(ui, events.focused);
    }

    /// The empty map's card (03b §26, R5 V8c): on a World map with nothing on any layer, a card at
    /// the top of the canvas, inside it, names its first tools, the Land brush (B) and Generate (G), and takes one; it
    /// goes once anything is on the map or the brush is in hand, and while a Start sets the map
    /// up. It takes the pointer only over itself.
    fn empty_sea_card(&mut self, ui: &mut Ui, map: &fantasymapcraft_doc::Map) {
        let anything = map.layers().iter().any(|l| l.nodes.iter().any(|n| !n.objects().is_empty()));
        if map.kind() != fantasymapcraft_doc::MapKind::World
            || anything
            || self.setting()
            || self.painting.brush.is_some()
            || self.placing.is_some()
            || self.labeling.is_some()
            || self.steps.is_active()
            || self.proposing()
        {
            return;
        }
        let t = Tokens::get(ui.ctx());
        let canvas = ui.max_rect();
        let at = canvas.center_top() + egui::vec2(0.0, ui.spacing().item_spacing.y * 2.0);
        let margin = ui.spacing().window_margin;
        let (mut take, mut generate) = (false, false);
        let area = egui::Area::new(egui::Id::unique("empty-sea-card")).pivot(egui::Align2::CENTER_TOP).fixed_pos(at).constrain_to(canvas);
        area.show(ui.ctx(), |ui| {
            egui::Frame::new().fill(t.card).stroke(egui::Stroke::new(1.0, t.card_border)).corner_radius(t.r()).inner_margin(margin).show(ui, |ui| {
                ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                    n.set_role(egui::accesskit::Role::Group);
                    n.set_label(tr("Empty sea: nothing is painted yet. Paint land with the Land brush (B), or Generate (G) land to start from."));
                });
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("Empty sea: nothing is painted yet.")).color(t.text));
                    let r = ui.add(egui::Button::new(RichText::new(tr("Land brush (B)")).color(t.on_accent)).fill(t.accent));
                    ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(tr("Takes the Land brush to paint land on the sea.")));
                    take = r.clicked();
                    let r = ui.button(tr("Generate (G)"));
                    ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(tr("Shows land made for the whole map, to keep or discard.")));
                    generate = r.clicked();
                });
            });
        });
        if take {
            self.choose_brush(Brush::Land);
        } else if generate {
            self.take_generate_tool();
        }
    }

    /// The sheet's `title` and Close, first in every sheet: drawn above the part that scrolls ([`Editor::sheet_ui`]), so
    /// they are always in sight. Close.
    fn sheet_header(&mut self, ui: &mut Ui, title: &str) -> egui::Response {
        let (rect, clip) = self.sheet_head;
        let mut head = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
        head.set_clip_rect(clip);
        // A title too long for one line beside Close takes more.
        let words = (rect.width() - controls_width(&head, &[tr("Close")])).max(0.0);
        let high = head.scope(|ui| {
            ui.set_max_width(words);
            ui.add(egui::Label::new(RichText::new(title).heading()).wrap()).rect.height()
        });
        sheet_head_needs(ui, high.inner);
        let close = head.with_layout(Layout::right_to_left(Align::Center), |ui| ui.button(tr("Close"))).inner;
        if close.clicked() {
            self.close_sheet();
        }
        close
    }

    /// The sheet's left edge (#652): dragged, or focused and moved by the arrow keys (Home and End:
    /// the least and the greatest), it makes the sheet, now at `panel` and `width` wide, from
    /// `least` ([`SHEET`], if there is the room) to `most` wide. The width stays while the app runs. A splitter in the accessibility tree, in the
    /// margin, so it covers neither the sheet's controls nor the map.
    fn sheet_edge(&mut self, ui: &mut Ui, t: &Tokens, panel: egui::Rect, width: f32, (least, most): (f32, f32)) {
        use egui::accesskit::{Action, ActionData, Orientation, Role};
        const STEP: f32 = 20.0;
        let rect = panel.with_max_x(panel.left() + SHEET_EDGE);
        let edge = ui.interact(rect, egui::Id::unique("sheet-edge"), egui::Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        let mut to = width;
        if edge.drag_started() {
            ui.data_mut(|d| d.insert_temp(edge.id, width));
        }
        if edge.dragged()
            && let (Some(began), Some(by)) = (ui.data(|d| d.get_temp::<f32>(edge.id)), edge.total_drag_delta())
        {
            to = began - by.x;
        }
        if edge.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(edge.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: false, escape: false, tab: false })
            });
            ui.input(|i| {
                let presses = |key| i.num_presses(key) as f32;
                to += (presses(egui::Key::ArrowLeft) - presses(egui::Key::ArrowRight)) * STEP;
                if i.key_pressed(egui::Key::Home) {
                    to = least;
                }
                if i.key_pressed(egui::Key::End) {
                    to = most;
                }
            });
        }
        ui.input(|i| {
            let asked = |action| i.num_accesskit_action_requests(edge.id, action) as f32;
            to += (asked(Action::Increment) - asked(Action::Decrement)) * STEP;
            for request in i.accesskit_action_requests(edge.id, Action::SetValue) {
                if let Some(ActionData::NumericValue(v)) = request.data {
                    to = v as f32;
                }
            }
        });
        let to = to.clamp(least, most);
        if to != width {
            self.sheet_width = Some(to);
            ui.ctx().request_repaint();
        }
        ui.ctx().accesskit_node_builder(edge.id, |n| {
            n.set_role(Role::Splitter);
            n.set_orientation(Orientation::Vertical);
            n.set_label(tr("Width of the side panel"));
            n.set_description(tr("Drag, or use the left and right arrow keys; Home makes it narrowest, End widest."));
            n.set_numeric_value(f64::from(to));
            n.set_min_numeric_value(f64::from(least));
            n.set_max_numeric_value(f64::from(most));
            n.set_numeric_value_step(f64::from(STEP));
            for action in [Action::Increment, Action::Decrement, Action::SetValue] {
                n.add_action(action);
            }
        });
        // A grip at the edge's middle shows it can be dragged; the whole edge is lit under the
        // pointer and, thicker, with the keyboard.
        let x = panel.left() + 4.0;
        let grip = egui::Rangef::point(rect.center().y).expand(18.0);
        ui.painter().vline(x, grip, egui::Stroke::new(3.0, t.field_border));
        if edge.has_focus() || edge.hovered() || edge.dragged() {
            ui.painter().vline(x, rect.y_range(), egui::Stroke::new(if edge.has_focus() { 4.0 } else { 2.0 }, t.accent));
        }
    }

    fn sheet_ui(&mut self, ui: &mut Ui) {
        let Some(sheet) = self.sheet.clone() else { return };
        // Each sheet has its own place: a command's form does not open as far down as the list it was chosen from.
        // The scroll bar has room of its own beside the sheet's controls, never over them.
        let scroll = &mut ui.spacing_mut().scroll;
        scroll.floating_allocated_width = scroll.bar_width;
        // Nor is anything in sight faded at the edges: a choice there would look switched off. The bar says that there is more.
        scroll.fade.strength = 0.0;
        let height = sheet_head_height(ui);
        let (_, head) = ui.allocate_space(egui::vec2(ui.available_width(), height));
        self.sheet_head = (head, ui.clip_rect());
        ui.separator();
        // Properties keeps what it is about in sight above the part of it that scrolls, Layers what is done with its rows below that.
        if sheet == Sheet::Properties {
            return self.properties_sheet(ui);
        }
        match sheet {
            Sheet::Layers => return self.layers_sheet(ui),
            // As Palette does what is done with the chosen colour.
            Sheet::Palette => return self.palette_sheet(ui),
            _ => {}
        }
        self.sheet_scroll(ui, &sheet.clone(), |e, ui| match sheet {
            Sheet::History => e.history_sheet(ui),
            Sheet::Look => e.look_sheet(ui),
            Sheet::Paper => e.paper_sheet(ui),
            Sheet::Finish => e.finish_sheet(ui),
            Sheet::Title => e.title_sheet(ui),
            Sheet::TravelGrid => e.travel_grid_sheet(ui),
            Sheet::Reference => e.reference_sheet(ui),
            Sheet::Generate => e.generate_sheet(ui),
            Sheet::Dress => e.dress_sheet(ui),
            Sheet::Export => e.export_sheet(ui),
            Sheet::Command(id) => e.command_sheet(ui, id),
            Sheet::Commands => e.commands_sheet(ui),
            Sheet::Properties | Sheet::Layers | Sheet::Palette => {}
            Sheet::Symbols => e.symbols_sheet(ui),
            Sheet::Shortcuts => e.shortcuts_sheet(ui),
            Sheet::Arrangements => e.arrangements_sheet(ui),
        });
    }

    /// A sheet of a `list`, which scrolls, and a `foot` that stays in sight right below it; in a window too low for both, all of it scrolls.
    fn sheet_with_foot(&mut self, ui: &mut Ui, sheet: &Sheet, list: impl FnOnce(&mut Self, &mut Ui), foot: impl FnOnce(&mut Self, &mut Ui)) {
        /// The line between them and the room round it.
        const LINE: f32 = 12.0;
        let t = Tokens::get(ui.ctx());
        let room = ui.available_rect_before_wrap();
        // As high as it was drawn last.
        let id = egui::Id::unique(("foot of a sheet", format!("{sheet:?}")));
        let had = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
        // The same controls whichever way they stand, so the keyboard stays on one.
        let (of_list, of_foot) = (ui.scope_id(), id.with("controls"));
        let high = if had > 0.6 * room.height() {
            let mut high = had;
            self.sheet_scroll(ui, sheet, |e, ui| {
                list(e, ui);
                ui.separator();
                high = LINE + ui.scope_builder(egui::UiBuilder::new().scope_id(of_foot), |ui| foot(e, ui)).response.rect.height();
            });
            high
        } else {
            let most = room.bottom() - had;
            let mut above = ui.new_child(egui::UiBuilder::new().scope_id(of_list).max_rect(room.with_max_y(most)));
            self.sheet_scroll(&mut above, sheet, list);
            let end = above.min_rect().bottom().min(most);
            ui.painter().hline(room.x_range(), end + LINE / 3.0, egui::Stroke::new(1.0, t.card_border));
            let mut below = ui.new_child(egui::UiBuilder::new().scope_id(of_foot).max_rect(room.with_min_y(end + LINE * 2.0 / 3.0)));
            foot(self, &mut below);
            ui.allocate_rect(room, egui::Sense::hover());
            LINE + below.min_rect().height()
        };
        if (high - had).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(id, high));
            ui.ctx().request_discard("what stands below a sheet's list");
        }
    }

    /// The part of the sheet `sheet` that scrolls, which `add` draws; how far down it is.
    fn sheet_scroll(&mut self, ui: &mut Ui, sheet: &Sheet, add: impl FnOnce(&mut Self, &mut Ui)) -> f32 {
        let mut area = egui::ScrollArea::vertical().id_salt(format!("{sheet:?}"));
        // A sheet opens at its top.
        if self.sheet_seen.as_ref() != Some(sheet) {
            area = area.vertical_scroll_offset(0.0);
            self.sheet_seen = Some(sheet.clone());
        }
        // As wide as its room, its bar beside what is in it.
        let area = area.auto_shrink([false, true]).show(ui, |ui| {
            let focus = FocusInView::before(ui);
            add(self, ui);
            focus.keep(ui, false);
        });
        area.state.clamped_offset().y
    }

    /// The first control of a sheet takes focus when the sheet opens.
    fn sheet_first(&mut self, ui: &mut Ui, r: &egui::Response) {
        if self.take_focus(Focus::SheetStart) {
            r.request_focus();
        }
        if r.has_focus() {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        let _ = ui;
    }
}

fn sheet_head_id() -> egui::Id {
    egui::Id::unique("height of a sheet's head")
}

/// How high a sheet's head is: one line, or what was in it last where that took more lines. The switch of Properties and Layers is a
/// little higher than a line, which the room under the head takes.
fn sheet_head_height(ui: &Ui) -> f32 {
    let line = ui.text_style_height(&egui::TextStyle::Heading).max(ui.spacing().interact_size.y);
    ui.data(|d| d.get_temp::<f32>(sheet_head_id())).filter(|had| *had > 1.25 * line).unwrap_or(line)
}

/// What is in a sheet's head is `high`: where the head was made for another height, the frame is laid out again.
pub(super) fn sheet_head_needs(ui: &Ui, high: f32) {
    let had = sheet_head_height(ui);
    ui.data_mut(|d| d.insert_temp(sheet_head_id(), high));
    if (sheet_head_height(ui) - had).abs() > 0.5 {
        ui.ctx().request_discard("the height of a sheet's head");
    }
}

/// One row's pitch on the context bar, scaled with its text.
fn context_row_step(ui: &Ui) -> f32 {
    44.0 * (ui.text_style_height(&egui::TextStyle::Body) / 18.0).max(1.0) + ui.spacing().item_spacing.y
}

/// Whether the title bar has History. In a narrow window, or with large text, only the View menu does: the map's name and
/// its save state need the room.
fn title_has_history(ui: &Ui) -> bool {
    ui.ctx().content_rect().width() >= theme::NARROW
}

/// The menu bar's menus.
fn menu_names() -> [&'static str; 4] {
    [tr("File"), tr("Edit"), tr("View"), tr("Help")]
}

/// How wide the title bar's menus are.
fn menus_width(ui: &Ui) -> f32 {
    menu_bar::width(ui, &menu_names())
}

/// A bar's rows, which need `height` (the panel's frame included), in a panel `shown` points high: scrolled where that is
/// less, so the rest can be reached. `add` gets what the panel's frame takes of the height, and gives the height its rows
/// need now. Its controls are the same ones scrolled or not (the id is `id`'s), so the one with the keyboard keeps it.
fn rows(ui: &mut Ui, id: &str, shown: f32, height: f32, add: impl FnOnce(&mut Ui, f32) -> f32) -> f32 {
    let frame = (shown - ui.max_rect().height()).max(0.0);
    let same = egui::UiBuilder::new().scope_id(egui::Id::unique(("rows", id)));
    if height <= shown {
        return ui.scope_builder(same, |ui| add(ui, frame)).inner;
    }
    // One row is lower than the least height a scroll area takes by itself.
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .min_scrolled_height(0.0)
        .show(ui, |ui| {
            let (_, rect) = ui.allocate_space(egui::vec2(ui.available_width(), height - frame));
            let mut content = ui.new_child(same.max_rect(rect));
            let focus = FocusInView::before(ui);
            let needed = add(&mut content, frame);
            // All it drew can be scrolled to, past the height it was given too.
            ui.advance_cursor_after_rect(content.min_rect());
            focus.keep(ui, false);
            needed
        })
        .inner
}

fn pointer_id() -> egui::Id {
    egui::Id::unique("fantasymapcraft-by-pointer")
}

/// Keeps, once a frame, whether a press of the pointer or a key was what a person used last.
fn note_pointer(ctx: &egui::Context) {
    let was = by_pointer(ctx);
    let now = ctx.input(|i| {
        i.events.iter().fold(was, |was, event| match event {
            egui::Event::PointerButton { pressed: true, .. } => true,
            egui::Event::Key { pressed: true, .. } | egui::Event::AccessKitActionRequest(_) => false,
            _ => was,
        })
    });
    if now != was {
        ctx.data_mut(|d| d.insert_temp(pointer_id(), now));
    }
}

/// Whether the pointer was pressed after the last key: what it gave the keyboard to needs no ring, which would look like
/// a choice, and is not scrolled to.
pub(crate) fn by_pointer(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(pointer_id())).unwrap_or(false)
}

/// Scrolls to the control of a scroll area's content that has the keyboard: egui does not, and focus is never out of sight
/// (rule 21). [`FocusInView::before`] the content is laid out, [`FocusInView::keep`] after.
pub(crate) struct FocusInView(usize);

impl FocusInView {
    pub fn before(ui: &Ui) -> Self {
        Self(ui.ctx().viewport(|v| v.this_pass.widgets.get_layer(ui.layer_id()).count()))
    }

    /// Scrolls when another control takes the keyboard and when this one's place or the room changes, not when a person
    /// scrolls away from it. `across`: the area scrolls sideways, not down.
    pub fn keep(self, ui: &Ui, across: bool) {
        // Only a control laid out since `before` is the content's: one beside it may lie over its hidden part.
        let inside = |id| ui.ctx().viewport(|v| v.this_pass.widgets.order(id)).is_some_and(|(layer, at)| layer == ui.layer_id() && at >= self.0);
        let focused = ui.memory(|m| m.focused()).filter(|id| inside(*id)).and_then(|id| ui.ctx().read_response(id));
        // Not its width: a number's field makes room for its unit once it has the keyboard, and what was scrolled for it is not seen yet.
        let place = |r: &egui::Response| ((r.rect.min - ui.min_rect().min).round_ui(), r.rect.height().round_ui());
        let now = focused.as_ref().map(|r| (r.id, place(r), (ui.min_rect().size().round_ui(), ui.clip_rect().size().round_ui())));
        // What a press of the pointer gave the keyboard to stays where it lies, until a key is used.
        let by_pointer = by_pointer(ui.ctx());
        let now = (now, by_pointer);
        let key = ui.unique_id().with("focus in view");
        if ui.data_mut(|d| std::mem::replace(d.get_temp_mut_or_default(key), now)) == now || by_pointer {
            return;
        }
        // One that is held in place beside the scrolled part, as a sheet's Close, is in sight.
        let Some(r) = focused.filter(|r| !r.interact_rect.is_positive() || r.interact_rect.intersects(ui.clip_rect())) else { return };
        // Its start wins where it is larger than the room. At once: a click or a key that follows finds it where it is.
        let (to, room) = (r.rect.expand(2.0), ui.clip_rect());
        // A visible control needs no correction. Replacing the widget's scroll request
        // here can move a checkbox between pointer-down and pointer-up and lose its click.
        let visible = if across {
            r.rect.left() >= room.left() && r.rect.right() <= room.right()
        } else {
            r.rect.top() >= room.top() && r.rect.bottom() <= room.bottom()
        };
        if visible {
            return;
        }
        // A widget may already have requested scroll_to_me (tree rows do). Adding a delta
        // would combine both adjustments and retain the widget's animated target. Replace it
        // with one immediate target, keeping the other axis in its current visible range.
        let (target, oversized) = if across {
            (egui::Rect::from_x_y_ranges(to.x_range(), room.y_range()), to.width() > room.width())
        } else {
            (egui::Rect::from_x_y_ranges(room.x_range(), to.y_range()), to.height() > room.height())
        };
        ui.scroll_to_rect_animation(target, oversized.then_some(Align::Min), egui::style::ScrollAnimation::none());
    }
}

/// About how wide controls with these texts are on the context bar, with the gaps after them.
pub(crate) fn controls_width(ui: &Ui, texts: &[&str]) -> f32 {
    let around = 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x;
    texts
        .iter()
        .map(|s| egui::WidgetText::from(*s).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Button).size().x + around)
        .sum()
}

/// A button of one sign, as wide as it is high at least ([`crate::theme::TARGET`]).
pub(crate) fn small_button(sign: &str) -> egui::Button<'_> {
    egui::Button::new(sign).min_size(egui::Vec2::splat(crate::theme::TARGET))
}

/// A vertical separator on the context bar whose height matches its row rather than stretching
/// to the panel's remaining height.
pub(crate) fn bar_separator(ui: &mut Ui) {
    let row = ui.cursor().height().min(ui.max_rect().height());
    ui.allocate_ui_with_layout(egui::vec2(0.0, row), Layout::left_to_right(Align::Center), |ui| ui.separator());
}

/// Starts a group of controls that stays on one row: a separator before it, or the next row where `need` does not fit.
pub(crate) fn bar_group(ui: &mut Ui, need: f32) {
    if need + ui.spacing().item_spacing.x + 6.0 > ui.available_size_before_wrap().x {
        ui.skip_ahead_auto_ids(1);
        wrap_if_needed(ui, need);
    } else {
        bar_separator(ui);
    }
}

/// Moves to the next row in a wrapping horizontal layout when `need` does not fit in the
/// remaining width and the cursor is not already at the start of a row; the new row is as tall
/// as the one it follows.
pub(crate) fn wrap_if_needed(ui: &mut Ui, need: f32) {
    if need > ui.available_size_before_wrap().x + 0.5 && ui.cursor().left() > ui.max_rect().left() + 1.0 {
        let row = ui.cursor().height();
        ui.end_row();
        // The context bar's first row ends at the side panel's buttons, those after it do not.
        if let Some(first) = first_row(ui).filter(|r| (ui.max_rect().right() - r.ends).abs() < 0.5) {
            ui.set_max_width(first.whole - ui.cursor().left());
        }
        ui.set_row_height(row);
    }
}

/// How wide `text` is as a label on one line.
/// `r`, painted with a layer's name shortened (`painted`), told with it whole and showing that on hover.
pub(crate) fn whole_name(ui: &Ui, r: egui::Response, painted: &str, whole: &str) -> egui::Response {
    if painted == whole {
        return r;
    }
    ui.ctx().accesskit_node_builder(r.id, |n| if n.role() == egui::accesskit::Role::Label { n.set_value(whole) } else { n.set_label(whole) });
    r.on_hover_text(whole)
}

/// "Into: Paths" on the bar: `words` of the layer `name`, a long one shortened there.
pub(crate) fn into_label(ui: &mut Ui, t: &Tokens, name: &str, words: impl Fn(&str) -> String) {
    let [painted, whole] = [words(&crate::app::worked::short(name)), words(name)];
    let r = bar_wrapped_label(ui, RichText::new(&painted).color(t.text_dim));
    whole_name(ui, r, &painted, &whole);
}

pub(crate) fn text_width(ui: &Ui, text: impl Into<egui::WidgetText>) -> f32 {
    text.into().into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body).size().x
}

/// A label on the context bar: placed on the current row if it fits, else wrapped to the start of
/// the next row and wrapped across its full width if still wider.
pub(crate) fn bar_wrapped_label(ui: &mut Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    let text = text.into();
    let need = text_width(ui, text.clone());
    wrap_if_needed(ui, need);
    name_gap(ui);
    let label = egui::Label::new(text);
    ui.add(if need <= ui.max_rect().width() { label.extend() } else { label.wrap() })
}

/// Controls of the context bar whose ids do not depend on what is drawn before them, so texts cut
/// short or left out never take the keyboard from one of them.
pub(super) fn fixed<R>(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope_builder(egui::UiBuilder::new().scope_id(egui::Id::unique(id)), add).inner
}

/// A brush's icon and name on the context bar. The name says what the icon shows, so the icon is painted only: it has no
/// place in the accessibility tree (#319).
fn brush_heading(ui: &mut Ui, t: &Tokens, brush: Brush) {
    // Its tray entry's name: what is ticked beside it says the rest, and stays under the pointer.
    let name = tr(brush.entry().name());
    wrap_if_needed(ui, BRUSH_ICON + ui.spacing().item_spacing.x + text_width(ui, name));
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(BRUSH_ICON), egui::Sense::hover());
    icons::image(ui.ctx(), brush.icon(), BRUSH_ICON).tint(t.marker).paint_at(ui, rect);
    ui.label(RichText::new(name).strong());
}

/// What the Biome brush's bar has room for: all of it as the bar is spaced; all of it drawn close; a shorter slider for the size;
/// that drawn closest; nor the sliders of its edge's two numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum BiomeForm {
    Whole,
    Close,
    ShortSize,
    ShortClosest,
    Closest,
}

impl BiomeForm {
    /// The room between its controls and beside the words of its buttons, on a bar that has `now`.
    fn spacing(self, now: (f32, f32)) -> (f32, f32) {
        match self {
            BiomeForm::Whole => now,
            BiomeForm::Close | BiomeForm::ShortSize => CLOSE,
            BiomeForm::ShortClosest | BiomeForm::Closest => CLOSEST,
        }
    }

    /// How long the size's slider is.
    fn size_rail(self) -> f32 {
        if self >= BiomeForm::ShortSize { layers::TIGHT_RAIL } else { SIZE_SLIDER }
    }
}

/// The room between the controls of a bar drawn close and beside the words of its buttons, and of one drawn closest.
const CLOSE: (f32, f32) = (3.0, 6.0);
const CLOSEST: (f32, f32) = (2.0, 5.0);

/// How wide the Biome brush's Soft edge and Roughness are with sliders `rail` long, or none at 0.
fn biome_edge_width(ui: &Ui, brush: Brush, rail: f32) -> f32 {
    let gap = ui.spacing().item_spacing.x;
    let widest = if brush == Brush::Biome { "64" } else { "100 %" };
    let of = |name: &str, widest: &str| {
        text_width(ui, name) + gap + NAME_GAP + controls_width(ui, &[widest]) + FIELD_EDGE + if rail > 0.0 { rail + gap } else { 0.0 }
    };
    of(tr("Roughness"), "100 %") + if fades(brush) { of(tr("Soft edge"), widest) } else { 0.0 }
}

/// Why a brush's soft edge is greyed.
const NO_EDGE: &str = "Not used while erasing.";

/// What a brush's own Erase takes away, and why there is the Eraser too, for Properties.
fn erase_note(takes: &'static str) -> String {
    format!("{} {}", tr(takes), tr("Like the Eraser, at this brush's size."))
}

/// Whether the soft edge of what `brush` lays is there to set: a cliff has none and shallow water neither, and deep water keeps the usual one.
fn fades(brush: Brush) -> bool {
    !matches!(brush, Brush::Cliff | Brush::Water)
}

/// Whether `brush` has something to choose: a cliff is one thing.
fn has_paints(brush: Brush) -> bool {
    brush != Brush::Cliff
}

/// What `brush`'s section of Properties is headed, and what what it paints is called there.
fn wash_words(brush: Brush) -> (&'static str, &'static str) {
    match brush {
        Brush::Ground => (tr("Ground"), tr("What")),
        Brush::Water => (tr("Water"), tr("Depth")),
        Brush::Cliff => (tr("Cliff"), tr("What")),
        _ => (tr("Ground colour"), tr("Colour")),
    }
}

/// A biome swatch's size on the context bar.
fn swatch_size(ui: &Ui) -> egui::Vec2 {
    egui::Vec2::splat(ui.spacing().interact_size.y)
}

/// How wide [`biome_swatches`] of `n` things is.
fn biome_swatches_width(ui: &Ui, n: usize) -> f32 {
    n as f32 * (swatch_size(ui).x + SWATCH_GAP) + SWATCH_GAP
}

/// The space between two biome swatches.
const SWATCH_GAP: f32 = 3.0;

/// The Biome brush's colours (role, name and how the map draws it): a radio group moved
/// by the left and right arrows with egui's focus. The chosen swatch has a dot and a thick frame,
/// and its name is said, in its hover text and beside the pointer, so colour is never the only signal (rule 21). Whether it
/// has the keyboard. In `rows` more than four are half in one and half in the next, with the chosen one's name under them.
fn biome_swatches(
    ui: &mut Ui,
    t: &Tokens,
    brush: Brush,
    colours: &[(Paint, &str, fantasymapcraft_pack::Colour)],
    current: &mut Option<Paint>,
    focus: bool,
    rows: bool,
) -> bool {
    let mut focused = false;
    let mut arrow_to = None;
    let mut ids = Vec::with_capacity(colours.len());
    let size = if rows { egui::vec2(form::SWATCH, swatch_size(ui).y) } else { swatch_size(ui) };
    ui.scope(|ui| {
        ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
            n.set_role(egui::accesskit::Role::RadioGroup);
            n.set_label(wash_words(brush).0);
        });
        let gap = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, SWATCH_GAP);
        let was = *current;
        for (i, (choice, name, colour)) in colours.iter().enumerate() {
            let (choice, name) = (Some(*choice), *name);
            let on = was == choice;
            let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
            let [red, green, blue, _] = colour.0;
            let strong = on || r.has_focus();
            let ring = egui::Stroke::new(
                if strong { 2.5 } else { 1.0 },
                if r.has_focus() {
                    t.accent
                } else if on {
                    t.text
                } else {
                    t.field_border
                },
            );
            ui.painter().rect(rect, t.radius, egui::Color32::from_rgb(red, green, blue), ring, egui::StrokeKind::Inside);
            if on {
                ui.painter().circle(rect.center(), 4.0, t.text, egui::Stroke::new(1.5, t.raised));
            }
            let r = r.on_hover_text(name);
            let read = format!("{name}, {}", wash_words(brush).0.to_lowercase());
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), on, &read));
            ui.ctx().accesskit_node_builder(r.id, |n| {
                n.set_position_in_set(i + 1);
                n.set_size_of_set(colours.len());
            });
            ids.push(r.id);
            if on && focus {
                r.request_focus();
            }
            if r.has_focus() {
                focused = true;
                ui.memory_mut(|m| {
                    m.set_focus_lock_filter(r.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: false, escape: false, tab: false })
                });
                let (left, right) = ui.input(|k| (k.key_pressed(egui::Key::ArrowLeft), k.key_pressed(egui::Key::ArrowRight)));
                if left != right {
                    arrow_to = Some((i + if right { 1 } else { colours.len() - 1 }) % colours.len());
                }
            }
            if r.clicked() {
                *current = choice;
            }
            // Half the colours in a row.
            if rows && (i + 1) % if colours.len() > 4 { colours.len().div_ceil(2) } else { colours.len() } == 0 {
                ui.end_row();
            }
        }
        if rows {
            let named = colours.iter().find(|c| Some(c.0) == was).map_or(" ", |c| c.1);
            ui.label(RichText::new(named).small().color(t.text_dim));
        }
        ui.spacing_mut().item_spacing.x = gap;
    });
    if let Some((i, id)) = arrow_to.and_then(|i| Some((i, *ids.get(i)?))) {
        ui.memory_mut(|m| m.request_focus(id));
        *current = colours.get(i).map(|c| c.0);
    }
    focused
}

/// Text on the context bar that gives way to the bar's `controls` (their width): cut short (whole
/// on hover), or left out when hardly any of it would show.
pub(crate) fn bar_text(ui: &mut Ui, text: RichText, controls: f32) -> Option<egui::Response> {
    let room = ui.available_size_before_wrap().x - controls;
    if room < LEAST_TEXT {
        ui.skip_ahead_auto_ids(1);
        return None;
    }
    let width = egui::WidgetText::from(text.clone()).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body).size().x.min(room);
    Some(
        ui.allocate_ui_with_layout(egui::vec2(width, ui.spacing().interact_size.y), Layout::left_to_right(Align::Center), |ui| {
            ui.add(egui::Label::new(text).truncate())
        })
        .inner,
    )
}

impl Editor {
    /// How to use the tool in hand, whole, last on the context bar, while the status line says something else: it says the
    /// same `text` as the tool is taken. Left out where there is no room for all of it beside `controls`; `more` is on
    /// hover and its description.
    pub(crate) fn bar_hint(&self, ui: &mut Ui, text: &str, ink: egui::Color32, more: &str, controls: f32) {
        let wide = text_width(ui, text) + if ui.spacing().item_spacing.x > NAME_GAP { 0.0 } else { NAME_GAP };
        // In a window with two rows for the bar it goes to the second where the first is full, and what follows it with it,
        // shown or not: nothing moves as it comes.
        let second = on_first_of_two_rows(ui);
        let said = self.status_says(text);
        // Where the status line cuts it short it is said here, on a row of its own if need be.
        let cut = !said && self.said_cut == Some(self.said_seq) && self.said.as_ref().is_some_and(|(whole, _)| whole.ends_with(text));
        if (second || cut) && wide > ui.available_size_before_wrap().x - controls {
            wrap_if_needed(ui, f32::INFINITY);
        }
        if said || wide > ui.available_size_before_wrap().x - controls {
            return ui.skip_ahead_auto_ids(1);
        }
        name_gap(ui);
        let r = ui.label(RichText::new(text).color(ink));
        ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(more));
        r.on_hover_text(more);
    }

    /// Whether the status line ends with `hint` now, and shows it whole.
    fn status_says(&self, hint: &str) -> bool {
        if self.said_cut == Some(self.said_seq) {
            return false;
        }
        let short = (self.said_short.0 == self.said_seq).then_some(self.said_short.1.as_str());
        self.said.as_ref().is_some_and(|(said, _)| short.unwrap_or(said).ends_with(hint))
    }
}

/// A warning's sign, a triangle with an exclamation mark, as high as a line of text: it stands beside the words, which say what is
/// the matter.
fn warning_sign(ui: &mut Ui, ink: egui::Color32) {
    let (_, rect) = ui.allocate_space(egui::Vec2::splat(ui.text_style_height(&egui::TextStyle::Body)));
    let at = |x: f32, y: f32| rect.min + egui::vec2(x, y) * rect.size();
    let line = egui::Stroke::new(1.5, ink);
    ui.painter().add(egui::Shape::closed_line(vec![at(0.5, 0.12), at(0.95, 0.88), at(0.05, 0.88)], line));
    ui.painter().line_segment([at(0.5, 0.38), at(0.5, 0.63)], line);
    ui.painter().circle_filled(at(0.5, 0.76), 1.0, ink);
}

/// Where the context bar's first row ends, before the side panel's buttons, and its later ones.
#[derive(Clone, Copy, Debug)]
struct FirstRow {
    ends: f32,
    whole: f32,
    /// Whether the side panel's buttons come last in the bar, not beside it.
    with_buttons: bool,
}

fn first_row_id() -> egui::Id {
    egui::Id::unique("context bar's first row")
}

fn first_row(ui: &Ui) -> Option<FirstRow> {
    ui.data(|d| d.get_temp(first_row_id()))
}

/// How wide a row of the context bar after its first is.
fn later_row(ui: &Ui) -> f32 {
    first_row(ui).map_or(ui.max_rect().right(), |r| r.whole) - ui.max_rect().left()
}

/// A shorter word in the tray for the tool called `label` that runs `id`, the first of its name; its whole name is told and on hover.
fn tray_word<'a>(id: &str, label: &'a str, short: bool) -> &'a str {
    match id {
        "scatter.fill" if short && label == tr("Fill with symbols") => tr("Fill"),
        "scatter.spray" if short && label == tr("Scatter brush") => tr("Scatter"),
        _ => label,
    }
}

/// A choice's name on the bar as Properties has it, where it fits before what there is to choose, `need` wide.
pub(crate) fn bar_label(ui: &mut Ui, t: &Tokens, name: &str, need: f32) {
    if text_width(ui, name) + ui.spacing().item_spacing.x + need <= ui.available_size_before_wrap().x {
        ui.label(RichText::new(name).color(t.text_dim));
    } else {
        ui.skip_ahead_auto_ids(1);
    }
}

/// How wide the side panel's buttons are together.
fn side_buttons_width(ui: &Ui) -> f32 {
    controls_width(ui, &[tr("Layers ›"), tr("Properties ›")]) - ui.spacing().item_spacing.x
}

/// Whether the context bar's next control is on its first row, in a window that gives it two.
pub(crate) fn on_first_of_two_rows(ui: &Ui) -> bool {
    ui.data(|d| d.get_temp::<bool>(two_rows_id())).unwrap_or(false) && ui.cursor().top() < ui.max_rect().top() + 1.0
}

/// The context bar's button that puts the tool in hand away, which every tool has under the same words: what ends the
/// line or keeps the shape being drawn is another button, Finish or Keep.
pub(crate) fn put_away(ui: &mut Ui, about: &str) -> egui::Response {
    let r = ui.button(tr("Put away")).on_hover_text(about);
    ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(about));
    r
}

/// How a spray brush's bar is drawn ([`Editor::spray_form`]): its sliders' lengths, whether its kinds have their pictures or
/// are a list that opens, and whether all of it stands as close as it goes.
#[derive(Clone, Copy, Debug)]
struct SprayForm {
    size: f32,
    density: f32,
    pictures: bool,
    list: bool,
    closest: bool,
}

/// The room before a name on a bar drawn closer, so it is not read with the words before it.
pub(crate) const NAME_GAP: f32 = 3.0;

/// [`NAME_GAP`], but at the start of a row and on a bar with room between its controls.
pub(crate) fn name_gap(ui: &mut Ui) {
    if ui.spacing().item_spacing.x <= NAME_GAP && ui.cursor().left() > ui.max_rect().left() + 1.0 {
        ui.add_space(NAME_GAP);
    }
}

/// A number on the context bar with its name and a slider before it.
struct BarValue {
    name: &'static str,
    /// On hover, and told.
    about: &'static str,
    range: std::ops::RangeInclusive<f64>,
    step: f64,
    suffix: &'static str,
    /// What may be written after it.
    unit: &'static str,
    /// How long the slider is; 0 for the number alone, typed or dragged.
    rail: f32,
    /// The widest the number gets.
    widest: &'static str,
}

/// How densely a brush sprays or an area is filled, in percent, with a slider `rail` long.
fn density_value(rail: f32) -> BarValue {
    let min = crate::canvas::spray::MIN_DENSITY * 100.0;
    BarValue { name: tr("Density"), about: tr("How closely the symbols stand."), range: min..=100.0, step: 5.0, suffix: " %", unit: "%", rail, widest: "100 %" }
}

fn density_said(percent: f64) -> String {
    trf("Density {n} %.", &[("n", &format!("{percent:.0}"))])
}

impl BarValue {
    /// How wide it is on the bar, with the gap after it.
    fn width(&self, ui: &Ui) -> f32 {
        let gap = ui.spacing().item_spacing.x;
        let slid = if self.rail > 0.0 { self.rail + gap } else { 0.0 };
        text_width(ui, self.name) + gap + NAME_GAP + slid + controls_width(ui, &[self.widest]) + FIELD_EDGE
    }

    /// On the bar with its name before it, or (not `barred`) alone in the control column of Properties.
    fn show_in(self, ui: &mut Ui, barred: bool, enabled: bool, value: &mut f64) -> egui::Response {
        let t = Tokens::get(ui.ctx());
        let shown = |v: f64| format!("{v:.0}{}", self.suffix);
        let amount = form::Amount {
            name: self.name,
            about: self.about,
            range: self.range.clone(),
            step: Some(self.step),
            shown: &shown,
            told: &shown,
            unit: self.unit,
            mixed: false,
            enabled,
        };
        if !barred {
            let room = form::Room::of(ui);
            return form::amount(ui, &t, &amount, room, value).response;
        }
        wrap_if_needed(ui, self.width(ui) - ui.spacing().item_spacing.x);
        name_gap(ui);
        // One part of the bar, as any other control is: the ids after it are those they were without the slider.
        ui.horizontal(|ui| {
            ui.add_enabled(enabled, egui::Label::new(self.name));
            let room = bar_room(ui, self.rail, self.widest);
            form::amount(ui, &t, &amount, room, value).response
        })
        .inner
    }
}

/// What a field on the bar has beside its number and padding.
const FIELD_EDGE: f32 = 2.0;

/// The room of a slider `rail` long on the bar and of its number, as wide as `widest`, so nothing after it moves as it changes.
fn bar_room(ui: &Ui, rail: f32, widest: &str) -> form::Room {
    form::Room { rail, field: text_width(ui, widest) + 2.0 * ui.spacing().button_padding.x + FIELD_EDGE, gap: ui.spacing().item_spacing.x }
}

/// Whether the context bar has two rows whatever the tool ([`bar_widths`]).
fn two_rows_id() -> egui::Id {
    egui::Id::unique("fantasymapcraft-two-row-bar")
}

/// A slider of the context bar with its name before it, so the name is not read as the next control's.
fn bar_slider(ui: &mut Ui, name: &str, enabled: bool, slider: egui::Slider<'_>) -> egui::Response {
    name_gap(ui);
    // One part of the bar, as any other control is: the ids after it are those they were without the slider.
    let t = Tokens::get(ui.ctx());
    ui.horizontal(|ui| {
        let label = ui.add_enabled(enabled, egui::Label::new(name));
        // A rail and a fill 3:1 against the bar (rule 21), as the opacity's.
        ui.visuals_mut().widgets.inactive.bg_fill = t.field_border;
        ui.visuals_mut().selection.bg_fill = t.marker;
        ui.add_enabled(enabled, slider.trailing_fill(true)).labelled_by(label.id)
    })
    .inner
}

/// The Enter or Space that pressed a tray's button did that and no more: the map, which has the keyboard at once, would act on it
/// again at its cursor with the tool just taken.
fn spend_press(ui: &Ui) {
    ui.input_mut(|i| [egui::Key::Enter, egui::Key::Space].map(|key| i.consume_key(egui::Modifiers::NONE, key)));
}

/// A layer's tray brushes, and apart from them its eraser where it has no other: the eraser stands right after the brushes, and in a layer
/// without any after what makes something of its own there ([`eraser_place`]).
fn eraser_apart(brushes: impl IntoIterator<Item = Brush>) -> (Vec<Brush>, Vec<Brush>) {
    let brushes: Vec<Brush> = brushes.into_iter().collect();
    if brushes.iter().any(|b| *b != Brush::Eraser) { (brushes, Vec::new()) } else { (Vec::new(), brushes) }
}

/// Before which of `tools` the eraser stands in a layer without brushes: before what every layer has.
fn eraser_place(tools: &[&str]) -> usize {
    tools.iter().position(|id| matches!(*id, "scatter.fill" | "symbol.place")).unwrap_or(tools.len())
}

/// How wide the tray's button for `word` is, with a picture `icon` wide before it: the same whether it is in hand, pointed at or
/// neither, whose frames differ by up to a point, or the row's last button would hop to the next row and back at every frame in a
/// window where it just fits.
fn tray_width(ui: &Ui, word: &str, icon: f32) -> f32 {
    (controls_width(ui, &[word]) - ui.spacing().item_spacing.x + icon).ceil() + 1.0
}

/// A tray tool in words (no icon is drawn for it), framed as the brushes beside it.
fn tray_button<'a>(t: &Tokens, label: &str, on: bool) -> egui::Button<'a> {
    egui::Button::new(RichText::new(label).color(if on { t.on_accent } else { t.text })).selected(on)
}

/// A button that opens and closes a panel: while it is `open` a ring in the marker's colour, not the fill of the tool in
/// hand. `framed`: it has a frame while closed too.
fn panel_toggle<'a>(t: &Tokens, label: impl Into<String>, open: bool, framed: bool) -> egui::Button<'a> {
    let button = egui::Button::new(RichText::new(label).color(t.text));
    if open { button.fill(t.raised).stroke(egui::Stroke::new(2.0, t.marker)) } else { button.frame_when_inactive(framed) }
}

/// [`panel_toggle`], drawn and said to be on or off.
pub(crate) fn panel_button(ui: &mut Ui, label: &str, open: bool, framed: bool, enabled: bool) -> egui::Response {
    let t = Tokens::get(ui.ctx());
    // Greyed out, a label keeps the colour egui gives it.
    let button = if enabled { panel_toggle(&t, label, open, framed) } else { egui::Button::new(label).frame_when_inactive(framed) };
    let r = ui.add_enabled(enabled, button);
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, open, label));
    r
}

/// The tray entry the keyboard enters at (Alt+number, F6), counted over the brushes and then the
/// tools: the first brush that can be taken (`unavailable` says why each cannot), else the first
/// tool, whose index follows the brushes'.
fn first_takeable(unavailable: &[Option<String>]) -> usize {
    unavailable.iter().position(Option::is_none).unwrap_or(unavailable.len())
}

/// `label` followed by `sentence`, the two sentences apart.
fn then(label: String, sentence: &str) -> String {
    if label.ends_with('.') { format!("{label} {sentence}") } else { format!("{label}. {sentence}") }
}

#[cfg(test)]
mod tests {
    use super::{first_takeable, frame_wait};
    use crate::app::{Choice, Dialogs, Editor, ExportFormat, Host, Sheet, StartRecipe};
    use crate::canvas::steps::StepsKind;
    use egui_kittest::kittest::Queryable;
    use fantasymapcraft_base::io::{AuthorityKind, DirCap, FileId, IoRefusal, Name, PathRequest, ReplaceTarget, Source};
    use fantasymapcraft_doc::MapKind;
    use fantasymapcraft_pack::{Pack, PackLimits};
    use fantasymapcraft_platform::{SystemClock, SystemWallClock};
    use fantasymapcraft_testkit::memfs::MemFs;
    use std::sync::Arc;
    use std::time::Duration;

    struct MemoryFiles(MemFs);

    impl fantasymapcraft_base::io::Authority for MemoryFiles {
        fn describe(&self) -> AuthorityKind {
            AuthorityKind::User
        }
        fn open_read(&self, req: &PathRequest) -> Result<Box<dyn Source>, IoRefusal> {
            self.0.dir("maps").open_read(&Name::new(req.as_str())?)
        }
        fn replace_target(&self, req: &PathRequest) -> Result<ReplaceTarget, IoRefusal> {
            Ok(ReplaceTarget { dir: Box::new(self.0.dir("maps")), name: Name::new(req.as_str())? })
        }
        fn identify(&self, req: &PathRequest) -> Result<FileId, IoRefusal> {
            self.open_read(req)?;
            Ok(FileId::new(0, 1))
        }
    }

    struct Dialog;

    impl Dialogs for Dialog {
        fn open_map(&mut self, _: Option<&str>) -> Choice {
            Choice::Cancelled
        }
        fn save_map(&mut self, _: &str, _: Option<&str>) -> Choice {
            Choice::Cancelled
        }
        fn export_to(&mut self, _: ExportFormat, _: &str) -> Choice {
            Choice::Cancelled
        }
        fn open_picture(&mut self) -> Choice {
            Choice::Cancelled
        }
    }

    fn pack_with(manifest: &str, entry: &str, symbol: &[u8]) -> Pack {
        Pack::load(&[("pack.toml", manifest.as_bytes()), (entry, symbol)], &PackLimits::default()).unwrap()
    }

    /// A World editor holding only `pack`, with Fill with symbols active and History (not
    /// Symbols) open beside it, so the context bar's summary is the only place the words are.
    fn fill_editor(pack: Pack) -> Editor {
        let mut editor = Editor::new(Host {
            files: Arc::new(MemoryFiles(MemFs::new())),
            app: None,
            clock: Arc::new(SystemWallClock),
            monotonic: Arc::new(SystemClock::new()),
            nonce: Arc::new(fantasymapcraft_platform::maps::session_nonce),
            version: "test",
            dialogs: Box::new(Dialog),
            memory: Default::default(),
            gpu: None,
            fonts: fantasymapcraft_derive::Fonts::none(),
        })
        .unwrap();
        editor.session = fantasymapcraft_engine::Session::new().with_packs([pack]).with_look(fantasymapcraft_tools::packs::host_look(MapKind::World).unwrap());
        editor
            .registry
            .invoke(
                &mut editor.session,
                "map.new",
                StartRecipe::empty(MapKind::World, None).map_params(),
                &fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::Caller::Ui),
                &fantasymapcraft_derive::CancelToken::new(),
                &fantasymapcraft_derive::NoProgress,
            )
            .unwrap();
        // The parts of adopting a new map this frame needs (adopt itself is files.rs's).
        editor.layer = 1;
        editor.reset_canvas();
        editor.sheet = Some(Sheet::History);
        editor.activate_steps(StepsKind::Fill);
        editor
    }

    fn until_shown(h: &mut egui_kittest::Harness<'_, Editor>, text: &str) -> bool {
        let clock = SystemClock::new();
        let start = fantasymapcraft_base::Clock::now(&clock);
        loop {
            if h.query_by_label(text).is_some() {
                return true;
            }
            if fantasymapcraft_base::Clock::now(&clock).saturating_sub(start) > Duration::from_secs(20) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
            h.step();
        }
    }

    /// #440: the Fill summary says no loaded pack declares area symbols exactly when no slot
    /// can fill an area in the map's mode, the library's rule for offering one.
    /// #675: with a Land recipe that sets its size in map units, the size controls change
    /// nothing, so a bigger or smaller step says why instead of announcing a size.
    #[test]
    fn a_land_brush_sized_in_map_units_says_its_size_cannot_change() {
        const MANIFEST: &str = "format = 1\nid = \"map-units\"\nversion = 1\nname = \"Map units (test)\"\nlicence = \"MIT\"\nmodes = [\"world\"]\n";
        // `land-rocky`'s recipe (`packs/basics/`), its body sized in map units.
        const LAND: &str = r#"
format = 1
id = "land-rocky"
version = 1
name = "Land in map units (test)"
kind = "region"
compose = "unite"
[hand]
[hand.mouse]
speed_to_pressure = { points = [[0.0, 1.0], [1.0, 1.0]] }
taper_in = { px = 24.0 }
taper_out = { px = 24.0 }
[body]
nib = "round"
size = { map_units = 30.0 }
min_size_ratio = 0.25
end_taper = { length = { px = 0.0 } }
[budget]
max_vertices_per_mu = 65536
max_cells = 1
max_instances = 0
"#;
        let pack = Pack::load(&[("pack.toml", MANIFEST.as_bytes()), ("brushes/land-rocky.toml", LAND.as_bytes())], &PackLimits::default()).unwrap();
        let mut editor = fill_editor(pack);
        editor.painting.brush = Some(crate::canvas::brush::Brush::Land);
        editor.painting.sized_at_fit = true;
        let (factor, width) = (editor.painting.factor(), editor.brush_width());
        editor.resize_brush(true);
        let said = editor.said.as_ref().map(|(s, _)| s.clone()).unwrap_or_default();
        assert!(said.contains("cannot be made bigger or smaller"), "{said}");
        assert_eq!((editor.painting.factor(), editor.brush_width()), (factor, width), "nothing changed");
    }

    #[test]
    fn the_fill_summary_says_no_pack_declares_only_when_no_slot_fits_the_mode() {
        const NONE: &str = "No package here has symbols for filling areas.";
        let city = pack_with(
            "format = 1\nid = \"city-only\"\nversion = 1\nname = \"City Only\"\nlicence = \"CC0-1.0\"\nmodes = [\"city\"]\narea_slots = [\"town.tree\"]\n",
            "symbols/tree.1.toml",
            include_bytes!("../../../../packs/city-market-town/symbols/tree.1.toml"),
        );
        let mut h = egui_kittest::Harness::builder().with_size(egui::Vec2::new(1280.0, 820.0)).build_ui_state(|ui, e: &mut Editor| e.ui(ui), fill_editor(city));
        assert!(until_shown(&mut h, NONE), "only a City area slot on a World map: the summary says so; said {:?}", h.state().said());

        let world = pack_with(
            "format = 1\nid = \"world-test\"\nversion = 1\nname = \"World Test\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\"]\narea_slots = [\"terrain.hill\"]\n",
            "symbols/hill-a.toml",
            include_bytes!("../../../../crates/tools/packs/dev-world/symbols/hill-a.toml"),
        );
        let mut h =
            egui_kittest::Harness::builder().with_size(egui::Vec2::new(1280.0, 820.0)).build_ui_state(|ui, e: &mut Editor| e.ui(ui), fill_editor(world));
        assert!(until_shown(&mut h, "No symbols chosen"), "a usable area slot: the summary offers the choice; said {:?}", h.state().said());
        assert!(h.query_by_label(NONE).is_none(), "with a usable area slot the summary does not say no pack declares one");
    }

    /// Rule 21: the keyboard enters the tray at a brush that can be taken, past greyed-out ones;
    /// with none, at the first tool (the tools are counted after the brushes).
    #[test]
    fn alt_4_enters_at_the_first_takeable_entry() {
        let no = || Some("No package here has mountains to spray.".to_owned());
        assert_eq!(first_takeable(&[None, None]), 0);
        assert_eq!(first_takeable(&[no(), None, None]), 1, "a greyed-out brush is passed over");
        assert_eq!(first_takeable(&[no(), no()]), 2, "with none to take, the first tool");
        assert_eq!(first_takeable(&[]), 0, "no brushes: the first tool");
    }

    /// Decision C6: with a cap, the editor never asks for frames faster than it allows, slower
    /// still for work that draws no stroke; with vsync (no cap) it asks at once, and a frame that
    /// took the whole interval asks at once.
    #[test]
    fn the_frame_cap_spaces_frames_and_vsync_does_not() {
        let at = |drawing, took: f64| frame_wait(Some(240.0), drawing, 100.0, 100.0 + took);
        let drawing = at(true, 1.0).expect("a frame that took 1 ms waits");
        assert!(drawing > 0.0 && 1.0 + drawing >= 1000.0 / 240.0 - 1e-9, "no sooner than the cap: {drawing}");
        let other = at(false, 1.0).expect("so does other work");
        assert!(other > drawing, "other work waits longer than drawing: {other} against {drawing}");
        assert_eq!(at(true, 10.0), None, "a frame longer than the interval asks at once");
        assert_eq!(frame_wait(None, true, 100.0, 101.0), None, "vsync paces frames itself");
    }
}
