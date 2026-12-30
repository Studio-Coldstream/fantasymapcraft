//! The Help menu and its windows (D352): the manual and the project's pages in the system's browser, a problem reported with what is needed filled in,
//! where to support the developer (D367), the licences and what the program is.
//!
//! The windows are questions of the editor's ([`Prompt::Help`]): over the map and over the start screen alike, the keyboard stays in them, Escape
//! closes them and the menu has it back. Every address is one of [`about`]'s, and the program opens no other. Where no browser opens it is shown, to
//! be copied.

use std::ops::Range;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use egui::{Id, Key, RichText, Ui, Vec2};
use fantasymapcraft_platform::about;

use crate::app::{Editor, Prompt};
use crate::i18n::{tr, trf};
use crate::theme::{QUESTION_TITLE_GAP, Tokens};

/// Opens a page in the system's browser; what came of it arrives once it is known.
pub type Browser = Box<dyn FnMut(&str) -> Receiver<Result<(), String>>>;

/// After this long a page counts as opened: a browser that stays in the foreground tells only as it ends. That it failed after all is still heard.
const OPENING: Duration = Duration::from_secs(10);
/// How wide the windows are, in lines of the body text; the notices need more.
const WIDE: f32 = 30.0;
const WIDER: f32 = 50.0;

/// The entries of the menu besides Keyboard shortcuts, as Search finds them: the command, its name, and what else it is found by.
pub(crate) const ENTRIES: [(&str, &str, &str); 8] = [
    ("help.manual", "Manual (in your browser)", "help wiki guide"),
    ("view.shortcuts", "Keyboard shortcuts", "help keys"),
    ("help.project", "Project page on GitHub", "help source code repository website"),
    ("help.report", "Report a problem", "help bug issue feedback"),
    ("help.update", "Update Software", "help new version upgrade"),
    ("help.support", "Support Development", "help donate coffee thanks"),
    ("help.licences", "Licences", "help license copyright notices credits"),
    ("help.about", "About FantasyMapCraft", "help version"),
];

/// A window of the menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelpPage {
    About,
    Licences,
    Report,
    /// The keyboard's commands, where there is no side panel to show them in.
    Shortcuts,
    /// No browser opened this address; with the text that was to be filled in there.
    Address(String, Option<String>),
}

/// What is read of the licences.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Part {
    #[default]
    Short,
    Mit,
    Apache,
    Notices,
}

/// A long text and where its lines are, broken so that none is longer than there is room for; only those in sight are laid out.
struct Lines {
    text: String,
    at: Vec<Range<usize>>,
    /// The letters of a line at most.
    columns: usize,
}

impl Lines {
    fn of(text: String) -> Lines {
        Lines { text, at: Vec::new(), columns: 0 }
    }

    /// Breaks the lines anew where there is room for `columns` letters now, between words where it can. A line of prose that is too long goes on in the
    /// one after it, as they were one sentence.
    fn fit(&mut self, columns: usize) {
        let columns = columns.max(8);
        if self.columns == columns {
            return;
        }
        self.columns = columns;
        self.at.clear();
        let mut lines = self.text.split_inclusive('\n').peekable();
        let mut from = 0;
        while let Some(whole) = lines.next() {
            let start = from;
            from += whole.len();
            let mut last = whole.trim_end();
            let mut end = start + last.len();
            if is_rule(last) {
                // As long as there is room.
                self.at.push(start..end.min(start + columns));
                continue;
            }
            if last.chars().count() > columns {
                while let Some(next) = lines.next_if(|next| goes_on(last, next.trim_end())) {
                    last = next.trim_end();
                    end = from + last.len();
                    from += next.len();
                }
            }
            let mut rest = self.text.get(start..end).unwrap_or_default();
            // Where the first letter past the room begins.
            while let Some((past, _)) = rest.char_indices().nth(columns) {
                let begins = end - rest.len();
                let head = rest.get(..past).unwrap_or_default();
                let cut = head.rfind(char::is_whitespace).filter(|cut| !head.get(..*cut).unwrap_or_default().trim().is_empty()).unwrap_or(past);
                self.at.push(begins..begins + cut);
                rest = rest.get(cut..).unwrap_or_default().trim_start();
            }
            if !rest.is_empty() || start == end {
                self.at.push(end - rest.len()..end);
            }
        }
    }

    fn line(&self, n: usize) -> String {
        self.at.get(n).and_then(|at| self.text.get(at.clone())).unwrap_or_default().replace("\r\n", " ").replace('\n', " ")
    }
}

/// Whether `line` is a rule, one sign over and over.
fn is_rule(line: &str) -> bool {
    line.len() > 8 && line.as_bytes().first().is_some_and(|first| !first.is_ascii_alphanumeric() && line.bytes().all(|b| b == *first))
}

/// Whether the prose of `line` goes on in `next`: a full line, and after it one that begins as text does, no entry ("Licence: …") or item.
fn goes_on(line: &str, next: &str) -> bool {
    let entry = next.split_once(':').is_some_and(|(name, _)| name.len() < 20 && !name.contains(' '));
    line.len() >= 60 && !entry && !is_rule(next) && next.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '(' | '"'))
}

struct Opening {
    address: String,
    /// What is filled in on the page, and shown with its plain address if it does not open.
    text: Option<String>,
    answer: Receiver<Result<(), String>>,
    since: Duration,
    /// It was said to be open.
    told: bool,
    /// It failed, which waits to be told until no question is in the way.
    failed: bool,
}

#[derive(Default)]
pub(crate) struct Help {
    browser: Option<Browser>,
    opening: Option<Opening>,
    part: Part,
    /// The licence text or the notices being read, with which part it is.
    lines: Option<(Part, Lines)>,
    /// What is said of the program and the computer, worked out as its window opens.
    details: String,
    logo: Option<egui::TextureHandle>,
    /// A window was closed: the menu's name in the bar has the keyboard again. The frame after, as this one is still the window's.
    pub(super) back: bool,
}

impl Editor {
    /// Gives the editor the system's browser. Without one an address is shown instead.
    pub fn set_browser(&mut self, browser: Browser) {
        self.help.browser = Some(browser);
    }

    /// Does the menu's command `id`; whether it is one.
    pub(crate) fn help_command(&mut self, id: &str) -> bool {
        match id {
            "help.manual" => self.open_address(about::MANUAL.to_owned(), None),
            "help.project" => self.open_address(about::PROJECT.to_owned(), None),
            "help.support" => self.open_address(about::SUPPORT.to_owned(), None),
            "help.report" => self.open_help(HelpPage::Report),
            "help.licences" => self.open_help(HelpPage::Licences),
            "help.about" => self.open_help(HelpPage::About),
            _ => return false,
        }
        true
    }

    pub(crate) fn open_help(&mut self, page: HelpPage) {
        if matches!(self.prompt, Some(ref p) if !matches!(p, Prompt::Help(_))) {
            return;
        }
        match page {
            HelpPage::About | HelpPage::Report => self.help.details = self.details(),
            HelpPage::Licences => self.help.part = Part::Short,
            HelpPage::Shortcuts | HelpPage::Address(..) => {}
        }
        self.copying.told = None;
        self.prompt = Some(Prompt::Help(page));
    }

    /// Closes the window open, if one is of this menu.
    pub(crate) fn close_help(&mut self, ctx: &egui::Context) {
        if self.prompt.take_if(|p| matches!(p, Prompt::Help(_) | Prompt::Update)).is_some() {
            self.help.lines = None;
            self.help.back = true;
            ctx.request_repaint();
        }
    }

    /// Opens `address`, one of the project's, in the system's browser: the page for a report with `text` filled in.
    pub(super) fn open_address(&mut self, address: String, text: Option<String>) {
        if !about::is_ours(&address) {
            return;
        }
        let Some(browser) = &mut self.help.browser else { return self.not_opened(address, text) };
        self.help.opening = Some(Opening { answer: browser(&address), address, text, since: self.host.monotonic.now(), told: false, failed: false });
        self.say(tr("Opening the page in your browser…"));
    }

    /// Shows an address that no browser opened: that of a report without its text, which is no address to read, and the text beside it.
    fn not_opened(&mut self, address: String, text: Option<String>) {
        let address = if text.is_some() { about::NEW_ISSUE.to_owned() } else { address };
        self.open_help(HelpPage::Address(address, text));
    }

    /// Hears whether the page opened: called each frame.
    pub(crate) fn poll_browser(&mut self, ctx: &egui::Context) {
        let Some(opening) = &mut self.help.opening else { return };
        // Asked only while something is being opened: a frame does not read the clock for nothing.
        let now = self.host.monotonic.now();
        let opened = match opening.answer.try_recv() {
            Ok(said) => {
                opening.failed = said.is_err();
                !opening.failed
            }
            Err(TryRecvError::Disconnected) if !opening.failed => {
                opening.failed = true;
                false
            }
            Err(_) => false,
        };
        let late = now.saturating_sub(opening.since) >= OPENING;
        let says = !opening.failed && !opening.told && (opened || late);
        opening.told |= late;
        // Often while it is new, then as often as a page that did not open after all may be waited for.
        let again = if opening.failed || late { OPENING } else { Duration::from_millis(100) };
        if says && self.said() == Some(tr("Opening the page in your browser…")) {
            self.say(tr("The page was handed to your browser."));
        }
        if opened {
            self.help.opening = None;
        } else if self.help.opening.as_ref().is_some_and(|opening| opening.failed) && matches!(self.prompt, None | Some(Prompt::Help(_))) {
            let Some(opening) = self.help.opening.take() else { return };
            self.warn(tr("No browser opened the page."));
            self.not_opened(opening.address, opening.text);
        } else {
            ctx.request_repaint_after(again);
        }
    }

    /// The program and the computer, for a report: its version, the system and what draws, all of parts that are known here ([`about::system`],
    /// `Caps::kind`), so nothing somebody called their computer. Nothing of the map, no name of a file, a folder or a person.
    /// Always in English, for those who read it.
    fn details(&self) -> String {
        let graphics = match (&self.host.gpu, self.canvas.route().is_gpu()) {
            (Some(gpu), true) => gpu.gpu.caps().kind().to_owned(),
            (Some(gpu), false) => format!("{}, not used", gpu.gpu.caps().kind()),
            (None, _) => "none".to_owned(),
        };
        format!("Version: FantasyMapCraft {}\nSystem: {}\nGraphics: {graphics}", about::version(self.host.version), about::system())
    }

    /// What the page for a report is filled in with.
    fn report(&self) -> String {
        format!("What did you do, and what happened?\n\nWhat did you expect instead?\n\n{}", self.help.details)
    }

    pub(super) fn help_menu(&mut self, ui: &mut Ui) {
        let entry = |editor: &mut Editor, ui: &mut Ui, id: &str, label: &'static str| {
            if editor.menu_item(ui, id, label, true) {
                ui.close();
            }
        };
        entry(self, ui, "help.manual", "Manual (in your browser)");
        entry(self, ui, "view.shortcuts", "Keyboard shortcuts…");
        ui.separator();
        entry(self, ui, "help.project", "Project page on GitHub");
        entry(self, ui, "help.report", "Report a problem…");
        self.update_menu(ui);
        ui.separator();
        entry(self, ui, "help.support", "Support Development");
        entry(self, ui, "help.licences", "Licences…");
        entry(self, ui, "help.about", "About FantasyMapCraft…");
    }

    /// How wide the window of `page` is.
    pub(super) fn help_width(ui: &Ui, page: &HelpPage) -> f32 {
        let lines = if *page == HelpPage::Licences { WIDER } else { WIDE };
        (lines * ui.text_style_height(&egui::TextStyle::Body)).min(ui.ctx().content_rect().width() - 64.0)
    }

    /// The window of `page`.
    pub(super) fn help_page(&mut self, ui: &mut Ui, page: &HelpPage) {
        let t = Tokens::get(ui.ctx());
        let title = match page {
            HelpPage::About => tr("About FantasyMapCraft"),
            HelpPage::Licences => tr("Licences"),
            HelpPage::Report => tr("Report a problem"),
            HelpPage::Shortcuts => tr("Keyboard shortcuts"),
            HelpPage::Address(..) => tr("No browser opened the page"),
        };
        ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
            n.set_role(egui::accesskit::Role::Dialog);
            n.set_label(title);
            n.set_modal();
        });
        ui.heading(title);
        ui.add_space(QUESTION_TITLE_GAP - ui.spacing().item_spacing.y);
        // Beside the text there are the title, a row or two of buttons and the window's own margins.
        let beside = 7.0 * ui.spacing().interact_size.y + 2.0 * QUESTION_TITLE_GAP;
        let room = (ui.ctx().content_rect().height() - beside).max(80.0);
        match page {
            HelpPage::About => self.about_text(ui, &t, room),
            HelpPage::Licences => self.licences_text(ui, &t, room),
            HelpPage::Report => self.report_text(ui, &t, room),
            HelpPage::Shortcuts => {
                egui::ScrollArea::vertical().max_height(room).show(ui, |ui| self.shortcut_list(ui, false));
            }
            HelpPage::Address(address, text) => {
                ui.label(if text.is_some() {
                    tr("Paste this address into a browser, and your text into the page that opens.")
                } else {
                    tr("Paste this address into a browser.")
                });
                ui.add_space(4.0);
                shown_text(ui, &t, address, tr("The address"), room);
            }
        }
        ui.add_space(QUESTION_TITLE_GAP);
        self.help_buttons(ui, &t, page);
    }

    fn help_buttons(&mut self, ui: &mut Ui, t: &Tokens, page: &HelpPage) {
        let mut close = ui.input(|i| i.key_pressed(Key::Escape));
        // What Enter does as the window opens: the filled button, or where there is none, closing it.
        let mut first = None;
        ui.horizontal_wrapped(|ui| {
            let filled = |ui: &mut Ui, words: &str| ui.add(egui::Button::new(RichText::new(words).color(t.on_accent)).fill(t.accent));
            match page {
                HelpPage::About => {
                    if ui.button(tr("Copy version details")).on_hover_text(tr("The version, the system and the graphics device, for a report.")).clicked() {
                        self.copy_out(ui.ctx(), self.help.details.clone(), tr("Copied."));
                    }
                    if ui.button(tr("Project page on GitHub")).clicked() {
                        self.close_help(ui.ctx());
                        self.open_address(about::PROJECT.to_owned(), None);
                    }
                    if ui.button(tr("Licences…")).clicked() {
                        self.open_help(HelpPage::Licences);
                    }
                }
                HelpPage::Report => {
                    let open = filled(ui, tr("Open the page"));
                    if open.clicked() {
                        // Closed at once, so nobody opens it twice.
                        let text = self.report();
                        self.close_help(ui.ctx());
                        match about::new_issue(&text) {
                            Some(address) => self.open_address(address, Some(text)),
                            None => self.not_opened(about::NEW_ISSUE.to_owned(), Some(text)),
                        }
                    }
                    first = Some(open);
                    if ui.button(tr("Copy the text")).clicked() {
                        self.copy_out(ui.ctx(), self.report(), tr("Copied the text."));
                    }
                }
                HelpPage::Address(address, text) => {
                    let copy = filled(ui, tr("Copy the address"));
                    if copy.clicked() {
                        self.copy_out(ui.ctx(), address.clone(), tr("Copied the address."));
                    }
                    first = Some(copy);
                    if let Some(text) = text
                        && ui.button(tr("Copy the text")).clicked()
                    {
                        self.copy_out(ui.ctx(), text.clone(), tr("Copied the text."));
                    }
                }
                HelpPage::Licences | HelpPage::Shortcuts => {}
            }
            let r = ui.button(if *page == HelpPage::Report { tr("Cancel") } else { tr("Close") });
            close |= r.clicked();
            // Not while the key that opened the window is still down: held, it would press the button too.
            let held = ui.input(|i| i.key_down(Key::Enter) || i.key_down(Key::Space));
            if !held && ui.ctx().memory(|m| m.focused()).is_none() {
                first.unwrap_or(r).request_focus();
            }
            if let Some((said, went)) = self.copying.told {
                ui.label(RichText::new(said).color(if went { t.text_dim } else { t.danger }));
            }
        });
        if close {
            self.close_help(ui.ctx());
        }
    }

    fn about_text(&mut self, ui: &mut Ui, t: &Tokens, room: f32) {
        let side = 5.0 * ui.text_style_height(&egui::TextStyle::Body);
        if self.help.logo.is_none() {
            let pixels = (side * ui.ctx().pixels_per_point()).round().clamp(32.0, 512.0) as u32;
            self.help.logo = crate::icons::logo(crate::icons::LOGO, pixels).map(|icon| {
                let size = [icon.width as usize, icon.height as usize];
                let image = egui::ColorImage::from_rgba_unmultiplied(size, &icon.rgba);
                ui.ctx().load_texture("fantasymapcraft-logo", image, egui::TextureOptions::LINEAR)
            });
        }
        read_text(ui, t, tr("About FantasyMapCraft"), room, |ui| {
            ui.horizontal_top(|ui| {
                if let Some(logo) = &self.help.logo {
                    let r = ui.image((logo.id(), Vec2::splat(side)));
                    ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(tr("The FantasyMapCraft logo, a brass sextant")));
                }
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new(tr("FantasyMapCraft")).strong());
                    ui.label(trf("Version {version}", &[("version", &about::version(self.host.version))]));
                    ui.label(RichText::new(about::copyright()).color(t.text_dim));
                    ui.label(RichText::new(tr("MIT licence or Apache licence 2.0, whichever you choose.")).color(t.text_dim));
                });
            });
            ui.add_space(QUESTION_TITLE_GAP);
            if fantasymapcraft_format::bundle::DRAFT {
                ui.label(tr("This is an early version: a later one may not open maps you save now."));
                ui.add_space(4.0);
            }
            ui.label(self.canvas.route().sentence(false));
        });
    }

    fn report_text(&mut self, ui: &mut Ui, t: &Tokens, room: f32) {
        let top = ui.cursor().top();
        ui.label(tr(
            "You need a GitHub account for this. “Open the page” gives GitHub the text below, and you answer the questions there. Nothing is published until you send it.",
        ));
        ui.add_space(4.0);
        let after = 2.5 * ui.text_style_height(&egui::TextStyle::Body);
        let room = (room - (ui.cursor().top() - top) - after).max(60.0);
        shown_text(ui, t, &self.report(), tr("What is filled in"), room);
        ui.add_space(4.0);
        ui.label(RichText::new(tr("Not in it: your map, and the name of any file, folder or person.")).color(t.text_dim));
    }

    fn licences_text(&mut self, ui: &mut Ui, t: &Tokens, room: f32) {
        ui.horizontal_wrapped(|ui| {
            for (part, label) in [
                (Part::Short, tr("In short")),
                (Part::Mit, tr("MIT licence")),
                (Part::Apache, tr("Apache licence 2.0")),
                (Part::Notices, tr("Everything in it")),
            ] {
                if ui.selectable_label(self.help.part == part, label).clicked() {
                    self.help.part = part;
                }
            }
        });
        ui.separator();
        // As high for each of them, so the tabs stay where they are.
        let lines = 20.0 * ui.text_style_height(&egui::TextStyle::Body);
        let room = (room - 1.5 * ui.spacing().interact_size.y).clamp(60.0, lines);
        let part = self.help.part;
        if part == Part::Short {
            ui.allocate_ui(egui::vec2(ui.available_width(), room), |ui| {
                ui.set_min_height(room);
                read_text(ui, t, tr("In short"), room, |ui| {
                    ui.label(RichText::new(tr("This is a summary. The full licence texts are what count.")).color(t.text_dim));
                    for paragraph in about::IN_SHORT {
                        ui.add_space(6.0);
                        ui.label(tr(paragraph));
                    }
                });
            });
            return;
        }
        if self.help.lines.as_ref().is_none_or(|(of, _)| *of != part) {
            let text = match part {
                Part::Mit => Some(about::MIT.to_owned()),
                Part::Apache => Some(about::APACHE.to_owned()),
                Part::Short | Part::Notices => about::notices(),
            };
            self.help.lines = text.map(|text| (part, Lines::of(text)));
        }
        let Some((_, lines)) = &mut self.help.lines else {
            ui.label(trf("This build has no notices in it. They are at {address}.", &[("address", about::PROJECT)]));
            return;
        };
        let label = match part {
            Part::Mit => tr("The MIT licence"),
            Part::Apache => tr("The Apache licence 2.0"),
            Part::Short | Part::Notices => tr("The notices of everything in the program"),
        };
        long_text(ui, t, lines, label, (part as u8, room));
    }
}

/// The room between a text and its scroll bar.
const BESIDE_BAR: f32 = 14.0;

/// `text`, called `label`, to be read and copied: beside a line, as a quotation is, and not in the edge of a field, as nobody writes in it.
fn shown_text(ui: &mut Ui, t: &Tokens, text: &str, label: &str, room: f32) {
    const PADDING: f32 = 8.0;
    let quoted = egui::Frame::new().inner_margin(PADDING).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        read_text(ui, t, label, room - 2.0 * PADDING, |ui| {
            let r = ui.add(egui::Label::new(text).wrap().selectable(true));
            // A plain label is named by its text alone.
            ui.ctx().accesskit_node_builder(r.id, |n| {
                n.set_role(egui::accesskit::Role::Blockquote);
                n.set_label(label);
            });
        });
    });
    let rect = quoted.response.rect;
    ui.painter().vline(rect.left() + 1.5, rect.y_range(), egui::Stroke::new(3.0, t.accent));
}

/// What `add` shows, called `label`: where it is more than has room, the keyboard scrolls it.
fn read_text(ui: &mut Ui, t: &Tokens, label: &str, room: f32, add: impl FnOnce(&mut Ui)) {
    let id = Id::unique(("help-read", label));
    // The bar at the edge, whatever the text's width is.
    egui::ScrollArea::vertical().id_salt(id).max_height(room).auto_shrink([false, true]).show(ui, |ui| {
        ui.set_max_width(ui.available_width() - BESIDE_BAR);
        add(ui);
        let high = ui.min_rect().height();
        if high > room + 1.0 {
            scrolled_by_keys(ui, t, id, label, high);
        }
    });
}

/// Makes what is in sight of a scrolled text a stop of Tab, called `label`: the arrows, Page Up and Down, Home and End go through the whole of it, `all`
/// points high.
fn scrolled_by_keys(ui: &mut Ui, t: &Tokens, id: Id, label: &str, all: f32) {
    let r = ui.interact(ui.clip_rect().shrink(2.0), id, egui::Sense::focusable_noninteractive());
    ui.ctx().accesskit_node_builder(id, |n| {
        n.set_role(egui::accesskit::Role::Group);
        n.set_label(label);
        n.set_description(tr("The arrows, Page Up, Page Down, Home and End scroll the text."));
    });
    if !r.has_focus() {
        return;
    }
    let arrows = egui::EventFilter { vertical_arrows: true, ..Default::default() };
    ui.memory_mut(|m| m.set_focus_lock_filter(id, arrows));
    let pressed = |key| ui.input(|i| i.num_presses(key)) as f32;
    let (line, page) = (3.0 * ui.text_style_height(&egui::TextStyle::Body), 0.8 * ui.clip_rect().height());
    let down = line * (pressed(Key::ArrowDown) - pressed(Key::ArrowUp))
        + page * (pressed(Key::PageDown) - pressed(Key::PageUp))
        + all * (pressed(Key::End) - pressed(Key::Home));
    if down != 0.0 {
        ui.scroll_with_delta_animation(Vec2::new(0.0, -down), egui::style::ScrollAnimation::none());
    }
    ui.painter().rect_stroke(r.rect.shrink(1.0), 2.0, egui::Stroke::new(2.0, t.accent), egui::StrokeKind::Inside);
}

/// `lines`, those in sight, in letters of one width; the arrows, Page Up and Down, Home and End go through them.
fn long_text(ui: &mut Ui, t: &Tokens, lines: &mut Lines, label: &str, (part, room): (u8, f32)) {
    let id = Id::unique(("help-text", part));
    let font = egui::TextStyle::Monospace;
    let (high, wide) = (ui.text_style_height(&font), ui.fonts_mut(|f| f.glyph_width(&font.resolve(ui.style()), 'm')));
    lines.fit(((ui.available_width() - BESIDE_BAR) / wide.max(1.0)).floor() as usize);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        // The whole width and height, whatever is in it.
        let area = egui::ScrollArea::vertical().id_salt(id).max_height(room).min_scrolled_height(room).auto_shrink(false);
        area.show_rows(ui, high, lines.at.len(), |ui, rows| {
            for n in rows {
                ui.add(egui::Label::new(RichText::new(lines.line(n)).text_style(font.clone())).extend());
            }
            scrolled_by_keys(ui, t, id, label, lines.at.len() as f32 * high);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Broken prose reads on; what is a line of its own stays one.
    #[test]
    fn prose_flows_and_entries_do_not() {
        let text = "Permission is hereby granted, free of charge, to any person obtaining a\ncopy of this software, to deal in it.\nLicence: MIT\n";
        let mut lines = Lines::of(text.to_owned());
        lines.fit(50);
        let shown: Vec<String> = (0..lines.at.len()).map(|n| lines.line(n)).collect();
        assert_eq!(
            shown,
            ["Permission is hereby granted, free of charge, to", "any person obtaining a copy of this software, to", "deal in it.", "Licence: MIT"]
        );
        lines.fit(100);
        assert_eq!(lines.at.len(), 3, "with room for them the lines are as they were written");
    }

    /// A long line is broken between words, a word longer than the room within it, a rule cut; no word is lost, and no line is longer than there is room.
    #[test]
    fn a_long_text_is_broken_to_the_room_there_is() {
        let text = "one\r\n\n  two é three four five six\n==============================\nabcdefghijklmnopqrstuvwxyz\nlast";
        let mut lines = Lines::of(text.to_owned());
        for columns in [60, 12, 9] {
            lines.fit(columns);
            let shown: Vec<String> = (0..lines.at.len()).map(|n| lines.line(n)).collect();
            assert!(shown.iter().all(|l| l.chars().count() <= columns), "{shown:?}");
            let words = |of: &str| of.chars().filter(|c| !c.is_whitespace() && *c != '=').collect::<String>();
            assert_eq!(words(&shown.concat()), words(text), "{columns}");
            assert_eq!(shown.iter().filter(|l| l.starts_with('=')).count(), 1);
        }
        assert_eq!(lines.line(999), "");
    }
}
