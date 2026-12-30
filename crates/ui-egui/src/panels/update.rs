//! The window of Update Software (Help) and its two entries in that menu ([`crate::app::updates`]).
//!
//! It closes at any time and what is under way goes on: opened again it shows how far that is.

use egui::{RichText, Ui};
use fantasymapcraft_platform::about;

use crate::app::updates::{UpdateState, Way, told};
use crate::app::{Editor, HelpPage, NewVersion, NotInstalled, Prompt};
use crate::i18n::{tr, trf};
use crate::theme::{self, QUESTION_PADDING, QUESTION_TITLE_GAP, Tokens};

/// How wide the window is, in lines of the body text.
const WIDE: f32 = 26.0;
/// How high what is new is shown at most, in lines; the rest of it scrolls.
const NOTES: f32 = 12.0;
/// And at least, however little room there is.
const NOTES_LEAST: f32 = 2.0;

/// What puts right an installation of a `.deb` that was broken off, whatever it was at: the package as root summed and kept it, installed once more. Typed
/// into a terminal, so in no language.
pub const MENDS: &str = "sudo dpkg --refuse-downgrade -i /var/cache/fantasymapcraft-update/package.deb";

/// What a button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Do {
    Install,
    Look,
    Page,
    Report,
    /// Copies the line that mends what was left half installed.
    Mend,
    Skip,
    Stop,
    Restart,
    Close,
}

impl Editor {
    /// The menu's entries: the window, and whether the program looks by itself, where this build does.
    pub(super) fn update_menu(&mut self, ui: &mut Ui) {
        if !self.may_update() {
            return;
        }
        ui.separator();
        if self.menu_item(ui, "help.update", "Update Software…", true) {
            ui.close();
        }
        if self.updates_itself() {
            let on = self.registry.settings().get().updates.at_start;
            let r = theme::menu_choice(ui, on, true, false, tr("Look for updates once a day"));
            let sent = tr(
                "Asks GitHub whether there is a newer version. It is told the version you have, and nothing about you or your maps. Off, “To download” in Asset packages also asks before it looks.",
            );
            ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(sent));
            if r.on_hover_text(sent).clicked() {
                self.set_setting("updates.at_start", serde_json::json!(!on));
                ui.close();
            }
        }
    }

    /// The note that the program looks by itself, above the status line until the person lets it go.
    pub(super) fn update_note_ui(&mut self, ui: &mut Ui) {
        if !self.update_note() || self.panels_hidden && !self.screen_shown() {
            return;
        }
        let t = Tokens::get(ui.ctx());
        let frame = egui::Frame::new().fill(t.card).inner_margin(egui::Margin::symmetric(8, 6)).stroke(egui::Stroke::new(1.0, t.card_border));
        egui::Panel::bottom("update-note").resizable(false).frame(frame).show(ui, |ui| {
            let text = tr("Once a day FantasyMapCraft asks GitHub whether there is a newer version. Nothing is installed unless you say yes. You can turn this off in the Help menu.");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let r = ui.button(tr("OK"));
                ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(text));
                if r.clicked() {
                    self.let_update_note_go();
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let r = ui.add(egui::Label::new(text).wrap());
                    ui.ctx().accesskit_node_builder(r.id, |n| n.set_live(egui::accesskit::Live::Polite));
                });
            });
        });
    }

    pub(crate) fn open_update(&mut self) {
        if self.may_update() {
            self.prompt = Some(Prompt::Update);
            self.look_for_update();
        }
    }

    pub(super) fn update_width(ui: &Ui) -> f32 {
        (WIDE * ui.text_style_height(&egui::TextStyle::Body)).min(ui.ctx().content_rect().width() - 64.0)
    }

    pub(super) fn update_window(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        let title = tr("Update Software");
        ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
            n.set_role(egui::accesskit::Role::Dialog);
            n.set_label(title);
            n.set_modal();
        });
        ui.heading(title);
        ui.add_space(QUESTION_TITLE_GAP - ui.spacing().item_spacing.y);
        let state = self.update_state().clone();
        let found = self.update_found();
        let (said, bad) = told(&state, self.host.version);
        ui.horizontal(|ui| {
            if matches!(state, UpdateState::Looking | UpdateState::Checking | UpdateState::Asking | UpdateState::Installing) {
                ui.add(egui::Spinner::new().size(ui.text_style_height(&egui::TextStyle::Body)));
            }
            let text = if bad { RichText::new(&said).color(t.danger) } else { RichText::new(&said) };
            let r = ui.add(egui::Label::new(text).wrap());
            let failed = matches!(state, UpdateState::NotLooked(_) | UpdateState::NotInstalled(_));
            let live = if failed { egui::accesskit::Live::Assertive } else { egui::accesskit::Live::Polite };
            ui.ctx().accesskit_node_builder(r.id, |n| n.set_live(live));
        });
        let detail = match &state {
            UpdateState::NotLooked(why) => why.detail(),
            UpdateState::NotInstalled(why) => why.detail(),
            _ => None,
        };
        if let Some(detail) = detail {
            // In the words of a program, in English: for who asks.
            egui::CollapsingHeader::new(tr("Details")).id_salt(("update details", detail)).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(detail).color(t.text_dim).small()).wrap());
            });
        }
        if matches!(state, UpdateState::NotInstalled(NotInstalled::Halfway(_))) {
            ui.label(tr("Type this line into a terminal. It asks for this computer's password, and installs the new version once more:"));
            ui.add(egui::Label::new(RichText::new(MENDS).monospace()).wrap().selectable(true));
        }
        let mut notes_high = None;
        let buttons: Vec<(Do, &'static str)> = match &state {
            UpdateState::Idle | UpdateState::Looking | UpdateState::Newest => vec![(Do::Close, tr("Close"))],
            UpdateState::NotLooked(_) => vec![(Do::Look, tr("Try again")), (Do::Page, tr("Open the page")), (Do::Close, tr("Close"))],
            UpdateState::Found(new) => {
                notes_high = notes(ui, &t, &new.notes);
                match new.way {
                    Way::Itself { password, bytes } => {
                        let size = if bytes == 0 { String::new() } else { trf("{size} MB are fetched from GitHub.", &[("size", &megabytes(bytes))]) };
                        let asks =
                            if password { tr("Then the system asks for this computer's password, so that the new version may be installed.") } else { "" };
                        let then = if self.session().map().is_some() {
                            tr("After that FantasyMapCraft asks about unsaved work, closes, starts again and opens your map.")
                        } else {
                            tr("After that FantasyMapCraft closes and starts again.")
                        };
                        let all: Vec<&str> = [size.as_str(), asks, then].into_iter().filter(|s| !s.is_empty()).collect();
                        ui.label(all.join(" "));
                        vec![(Do::Install, tr("Update and restart")), (Do::Close, tr("Later")), (Do::Skip, tr("Skip this version"))]
                    }
                    Way::ByHand(why) => {
                        ui.label(why.told());
                        vec![(Do::Page, tr("Open the page")), (Do::Close, tr("Later")), (Do::Skip, tr("Skip this version"))]
                    }
                }
            }
            UpdateState::Fetching { done, total, .. } => {
                progress(ui, *done, *total);
                vec![(Do::Stop, tr("Stop")), (Do::Close, tr("Go on in the background"))]
            }
            UpdateState::Checking => vec![(Do::Close, tr("Go on in the background"))],
            UpdateState::Asking => {
                ui.label(tr("It asks for this computer's password, in a window of its own, and then looks at the file. Nothing is changed yet."));
                vec![(Do::Stop, tr("Stop")), (Do::Close, tr("Go on in the background"))]
            }
            UpdateState::Installing => vec![(Do::Close, tr("Go on in the background"))],
            UpdateState::Ready(_) => vec![(Do::Restart, tr("Restart now")), (Do::Close, tr("Later"))],
            UpdateState::NotInstalled(NotInstalled::NotVouched) => vec![(Do::Report, tr("Report a problem…")), (Do::Close, tr("Close"))],
            // Its page has the file that needs the same password.
            UpdateState::NotInstalled(NotInstalled::Permission) => vec![(Do::Install, tr("Try again")), (Do::Close, tr("Close"))],
            UpdateState::NotInstalled(NotInstalled::Others | NotInstalled::OtherPackages) => vec![(Do::Page, tr("Open the page")), (Do::Close, tr("Close"))],
            UpdateState::NotInstalled(NotInstalled::Halfway(_)) => vec![(Do::Mend, tr("Copy the line")), (Do::Close, tr("Close"))],
            UpdateState::NotInstalled(_) => vec![(Do::Install, tr("Try again")), (Do::Page, tr("Open the page")), (Do::Close, tr("Close"))],
        };
        ui.add_space(QUESTION_TITLE_GAP);
        let mut chosen = ui.input(|i| i.key_pressed(egui::Key::Escape)).then_some(Do::Close);
        ui.horizontal_wrapped(|ui| {
            // Not while the key that opened the window is still down: held, it would press the button too.
            let held = ui.input(|i| i.key_down(egui::Key::Enter) || i.key_down(egui::Key::Space));
            // What most want here. Pressed twice, Enter does not stop what it began, and it opens a page only where there is no other way on.
            let by_hand = matches!(&state, UpdateState::Found(new) if matches!(new.way, Way::ByHand(_)))
                || matches!(&state, UpdateState::NotInstalled(NotInstalled::Others | NotInstalled::OtherPackages));
            let first = buttons.iter().position(|(does, _)| match does {
                Do::Page => by_hand,
                Do::Stop | Do::Report => false,
                _ => true,
            });
            let filled = |label| egui::Button::new(RichText::new(label).color(t.on_accent)).fill(t.accent);
            for (n, (does, label)) in buttons.into_iter().enumerate() {
                // Each its own, so that the keyboard does not stay on what has become another button.
                let button = match does {
                    Do::Install | Do::Restart => filled(label),
                    Do::Page if by_hand => filled(label),
                    _ => egui::Button::new(label),
                };
                let r = ui.push_id((does, label), |ui| ui.add(button.wrap_mode(egui::TextWrapMode::Extend))).inner;
                if Some(n) == first && !held && ui.ctx().memory(|m| m.focused()).is_none() {
                    r.request_focus();
                }
                if r.clicked() {
                    chosen = Some(does);
                }
            }
        });
        if let Some(high) = notes_high {
            let beside = ui.min_rect().height() - high;
            let before = ui.data_mut(|d| std::mem::replace(d.get_temp_mut_or_default::<f32>(beside_notes()), beside));
            if (before - beside).abs() > 0.5 {
                ui.ctx().request_discard("the room of what is new");
            }
        }
        if let Some(does) = chosen {
            self.do_update(ui.ctx(), does, found.as_deref());
        }
    }

    fn do_update(&mut self, ctx: &egui::Context, does: Do, found: Option<&NewVersion>) {
        match does {
            Do::Install => self.install_update(ctx),
            Do::Look => self.look_for_update(),
            Do::Page => {
                self.close_help(ctx);
                self.open_address(found.map_or_else(|| about::RELEASES.to_owned(), |new| new.page.clone()), None);
            }
            Do::Mend => self.copy_out(ctx, MENDS.to_owned(), tr("Copied.")),
            Do::Report => {
                self.prompt = None;
                self.open_help(HelpPage::Report);
            }
            Do::Skip => {
                if let Some(new) = found {
                    self.set_setting("updates.skipped", serde_json::json!(new.version));
                    self.close_help(ctx);
                    self.say(trf("You will not be told of {version} again. Update Software still has it.", &[("version", &new.version)]));
                }
            }
            Do::Stop => self.stop_update(),
            Do::Restart => self.restart_to_update(ctx),
            Do::Close => self.close_help(ctx),
        }
    }
}

/// How far the file is here: a bar, and in words, which a screen reader is given too.
pub(super) fn progress(ui: &mut Ui, done: u64, total: u64) {
    let words = if total == 0 {
        trf("{done} MB so far", &[("done", &megabytes(done))])
    } else {
        trf("{done} of {total} MB", &[("done", &megabytes(done)), ("total", &megabytes(total))])
    };
    // A share of some megabytes loses nothing one can see as an `f32`.
    let share = if total == 0 { 0.0 } else { (done as f64 / total as f64).clamp(0.0, 1.0) as f32 };
    let r = ui.add(egui::ProgressBar::new(share).desired_height(10.0));
    ui.ctx().accesskit_node_builder(r.id, |n| {
        n.set_role(egui::accesskit::Role::ProgressIndicator);
        n.set_label(tr("Fetched"));
        n.set_value(words.as_str());
    });
    ui.label(words);
}

pub(super) fn megabytes(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / 1e6)
}

/// Where it is remembered how high the window is without what is new.
fn beside_notes() -> egui::Id {
    egui::Id::unique("beside the update notes")
}

/// What is new, as its makers wrote it, to be read: headings stand out, lists have dots, and nothing else of the Markdown is drawn. How high the part
/// of it is that scrolls: it gives way first where the window has little room, so that the buttons stay in it.
fn notes(ui: &mut Ui, t: &Tokens, notes: &str) -> Option<f32> {
    if notes.trim().is_empty() {
        return None;
    }
    ui.add_space(4.0);
    let title = ui.label(RichText::new(tr("What is new")).strong());
    // Nothing in it takes the keyboard, so the whole does: the arrows and Page Up and Down scroll it.
    let id = egui::Id::unique("update notes");
    let line = ui.text_style_height(&egui::TextStyle::Body);
    let frame = egui::Frame::new().fill(t.field).stroke(egui::Stroke::new(1.0, t.card_border)).corner_radius(t.radius).inner_margin(8.0);
    let beside = ui.data(|d| d.get_temp::<f32>(beside_notes())).unwrap_or_default();
    // The window's own margins, and as much again around it.
    let room = ui.ctx().content_rect().height() - 4.0 * QUESTION_PADDING - beside;
    let high = room.clamp(NOTES_LEAST * line, NOTES * line);
    let list = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::ScrollArea::vertical()
            .id_salt("update notes")
            .max_height(high)
            .min_scrolled_height(high.min(64.0))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if ui.memory(|m| m.has_focus(id)) {
                    let page = (high - line).max(line);
                    let steps = [(egui::Key::ArrowDown, -line), (egui::Key::ArrowUp, line), (egui::Key::PageDown, -page), (egui::Key::PageUp, page)];
                    let by: f32 = ui.input(|i| steps.iter().filter(|(key, _)| i.key_pressed(*key)).map(|(_, by)| by).sum());
                    ui.scroll_with_delta(egui::vec2(0.0, by));
                }
                for line in notes.lines() {
                    match line_of(line) {
                        Line::Heading(text) => ui.label(RichText::new(text).strong()),
                        Line::Text(text) => ui.label(text),
                    };
                }
            })
            .inner_rect
            .height()
    });
    let r = ui.interact(list.response.rect, id, egui::Sense::focusable_noninteractive());
    ui.memory_mut(|m| {
        let keys = egui::EventFilter { vertical_arrows: true, ..Default::default() };
        m.set_focus_lock_filter(id, keys);
    });
    ui.ctx().accesskit_node_builder(id, |n| {
        n.set_role(egui::accesskit::Role::Group);
        n.push_labelled_by(title.id.accesskit_id());
    });
    if r.has_focus() {
        ui.painter().rect_stroke(list.response.rect, t.radius, egui::Stroke::new(2.0, t.accent), egui::StrokeKind::Outside);
    }
    Some(list.inner)
}

#[derive(Debug, PartialEq, Eq)]
enum Line {
    Heading(String),
    Text(String),
}

fn line_of(line: &str) -> Line {
    let line = line.trim_end();
    let text = line.trim_start();
    let plain = |text: &str| text.replace("**", "").replace('`', "");
    if let Some(heading) = text.strip_prefix('#') {
        return Line::Heading(plain(heading.trim_start_matches('#').trim_start()));
    }
    let deep = " ".repeat(line.len() - text.len());
    match text.strip_prefix("- ").or_else(|| text.strip_prefix("* ")) {
        Some(item) => Line::Text(format!("{deep}• {}", plain(item))),
        None => Line::Text(format!("{deep}{}", plain(text))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_new_is_read_without_its_markup() {
        assert_eq!(line_of("## Maps"), Line::Heading("Maps".to_owned()));
        assert_eq!(line_of("- **Rivers** take the `width`"), Line::Text("• Rivers take the width".to_owned()));
        assert_eq!(line_of("  * within"), Line::Text("  • within".to_owned()));
        assert_eq!(line_of("2 * 3 is 6"), Line::Text("2 * 3 is 6".to_owned()));
    }
}
