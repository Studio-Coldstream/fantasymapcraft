//! The prompts that ask before the editor goes on: recovering a map, closing one without a file, replacing a file nobody was
//! asked about yet, and what to do with a map file changed elsewhere.

use egui::{RichText, Ui};

use fantasymapcraft_base::Message;
use fantasymapcraft_doc::MapKind;

use crate::app::{After, ChangedChoice, CloseChoice, Editor, Out, Prompt, RecoverEntry};
use crate::i18n::{message, tr, trc, trf};
use crate::theme::{QUESTION_PADDING, QUESTION_TITLE_GAP, Tokens};

/// How far the ways a question lists with what each does are from one another, in points.
const BETWEEN_WAYS: f32 = 14.0;

/// How high the text that was not copied is shown at most, in points; the rest of it scrolls.
const NOT_COPIED: f32 = 260.0;

/// The time of day `at`, marked as UTC where the time here is not known.
fn clock_time(at: jiff::civil::DateTime, known: bool) -> String {
    let time = format!("{:02}:{:02}", at.hour(), at.minute());
    if known { time } else { trf("{time} UTC", &[("time", &time)]) }
}

/// The time of day at `ms`, `ahead` seconds ahead of UTC where that is known.
pub(crate) fn time_of_day(ms: i64, ahead: Option<i32>) -> String {
    let offset = ahead.and_then(|s| jiff::tz::Offset::from_seconds(s).ok());
    let at = jiff::Timestamp::from_millisecond(ms).unwrap_or_default();
    clock_time(offset.unwrap_or(jiff::tz::Offset::UTC).to_datetime(at), offset.is_some())
}

/// How long before `now` something was, in whole minutes, hours or days: two at least. The last hours with the time of day too,
/// so that two of them can be compared; a time still ahead, by another clock or before this one was set back, as its date.
/// `ahead` is how many seconds the clock on the wall is ahead of UTC at a time, where that is known.
fn ago(now: i64, ms: i64, ahead: impl Fn(i64) -> Option<i32>) -> String {
    let wall = |ms: i64| {
        let offset = ahead(ms).and_then(|s| jiff::tz::Offset::from_seconds(s).ok());
        let at = jiff::Timestamp::from_millisecond(ms).ok()?;
        Some((offset.unwrap_or(jiff::tz::Offset::UTC).to_datetime(at), offset.is_some()))
    };
    let minutes = now.saturating_sub(ms) / 60_000;
    let long = match minutes {
        ..2 => tr("just now").to_owned(),
        m @ 2..120 => message(&Message::plural("{n} minute ago", "{n} minutes ago", m as u64)),
        m @ 120..2_880 => message(&Message::plural("{n} hour ago", "{n} hours ago", (m / 60) as u64)),
        m => message(&Message::plural("{n} day ago", "{n} days ago", (m / 1_440) as u64)),
    };
    if ms <= now && minutes >= 120 {
        return long;
    }
    let Some((at, known)) = wall(ms) else { return if ms > now { tr("at a time ahead of this computer's clock").to_owned() } else { long } };
    let time = clock_time(at, known);
    if ms <= now {
        return trf("{ago}, {time}", &[("ago", &long), ("time", &time)]);
    }
    let (day, year) = (at.day().to_string(), at.year().to_string());
    let of = [("day", day.as_str()), ("month", month(at.month())), ("year", year.as_str()), ("time", time.as_str())];
    if wall(now).is_some_and(|(today, _)| today.year() == at.year()) { trf("{day} {month} {time}", &of) } else { trf("{day} {month} {year} {time}", &of) }
}

/// The month numbered `n` from 1, as in a date.
fn month(n: i8) -> &'static str {
    match n {
        1 => trc("date-month", "January"),
        2 => trc("date-month", "February"),
        3 => trc("date-month", "March"),
        4 => trc("date-month", "April"),
        5 => trc("date-month", "May"),
        6 => trc("date-month", "June"),
        7 => trc("date-month", "July"),
        8 => trc("date-month", "August"),
        9 => trc("date-month", "September"),
        10 => trc("date-month", "October"),
        11 => trc("date-month", "November"),
        _ => trc("date-month", "December"),
    }
}

impl Editor {
    /// When `ms` was by this computer's clock ([`ago`]), and whether that is still ahead.
    fn when(&self, ms: i64) -> (String, bool) {
        let now = self.host.clock.unix_ms();
        (ago(now, ms, |ms| self.ahead_of_utc_s(ms)), ms > now)
    }

    /// Tells a map to recover from the others: by its id while no more is known.
    fn left_map(&self, entry: &RecoverEntry) -> String {
        let Some(map) = &entry.about else { return entry.id.clone() };
        let kind = match map.kind {
            MapKind::World => tr("world"),
            MapKind::City => tr("city"),
            MapKind::Battle => tr("battle map"),
        };
        let title = if map.title.trim().is_empty() { tr("Untitled") } else { map.title.trim() };
        if map.edited_ms <= 0 {
            // Made by a version that did not write the time.
            return format!("{title} ({kind})");
        }
        let (when, _) = self.when(map.edited_ms);
        trf("{title} ({kind}), last edited {when}", &[("title", title), ("kind", kind), ("when", &when)])
    }

    pub(super) fn prompts(&mut self, ctx: &egui::Context) {
        let Some(prompt) = self.prompt.clone() else { return };
        let t = Tokens::get(ctx);
        let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(QUESTION_PADDING);
        let dialog = egui::Modal::new(egui::Id::unique("prompt")).frame(frame).show(ctx, |ui| {
            ui.set_width(match &prompt {
                Prompt::Help(page) => Editor::help_width(ui, page),
                Prompt::Update => Editor::update_width(ui),
                Prompt::Packages => Editor::packages_width(ui),
                _ => 460.0,
            });
            match prompt {
                Prompt::Recover(entries) => {
                    let body = message(&Message::plural(
                        "{n} map was not closed. Recover it with the edits that were kept, skip it to leave it in its recovery folder, or decide later.",
                        "{n} maps were not closed. Recover one with the edits that were kept, skip one to leave it in its recovery folder, or decide later.",
                        entries.len() as u64,
                    ));
                    question(ui, tr("Recover a map?"), &body);
                    for (k, entry) in entries.iter().enumerate() {
                        ui.separator();
                        let map = self.left_map(entry);
                        ui.label(&map);
                        if let Some((path, out)) = &entry.file {
                            let of = [("path", path.as_str())];
                            let why = match out {
                                Out::Gone => trf("It was saved in {path}, which is not there any more.", &of),
                                Out::Changed => trf("It was saved in {path}, which holds something else now.", &of),
                                Out::Unread => trf("It was saved in {path}, which cannot be read now.", &of),
                            };
                            ui.label(format!("{why} {}", tr("Skipped, it is not offered again.")));
                        }
                        if let Some(why) = &entry.failed {
                            ui.label(RichText::new(trf("Could not be recovered: {why}", &[("why", why)])).color(t.danger));
                        }
                        ui.horizontal(|ui| {
                            let r = ui.button(tr("Recover"));
                            let name = trf("Recover, map {map}", &[("map", &map)]);
                            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                            if k == 0 {
                                r.request_focus_once(ui);
                            }
                            if r.clicked() {
                                self.recover(&entry.id);
                            }
                            let r = ui.button(tr("Skip"));
                            let name = trf("Skip, map {map}", &[("map", &map)]);
                            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                            if r.clicked() {
                                self.skip_recovery(&entry.id);
                            }
                        });
                    }
                    ui.separator();
                    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
                    if ui.button(tr("Later")).clicked() || escape {
                        self.prompt = None;
                    }
                }
                Prompt::CloseUnsaved { then } => {
                    // A release build cannot save it (D164), and waiting recovered strokes block
                    // a clean close until restored or discarded: omit Save and focus Cancel.
                    let has_recovered = !self.session.recovered_strokes().is_empty();
                    let unfit = self.finish_shown.unfit.clone();
                    let can_save = !crate::app::CANNOT_SAVE && !has_recovered && unfit.is_none();
                    let has_file = self.file.is_some();
                    let out = self.out_of_file().filter(|_| can_save).map(|(path, out)| (path.to_owned(), out));
                    let title = match out {
                        None => tr("Save changes?"),
                        Some((_, Out::Gone)) => tr("The map's file is gone"),
                        Some((_, Out::Changed)) => tr("The file was changed elsewhere"),
                        Some((_, Out::Unread)) => tr("The map's file cannot be read"),
                    };
                    let body = if let Some((path, out)) = &out {
                        let of = [("path", path.as_str())];
                        match out {
                            Out::Gone => trf("{path} is not there any more: it was deleted, moved or given another name. This may be the only copy of the map. Save it to a file, or close it without?", &of),
                            Out::Changed => trf("Another program or computer has changed {path}, so no file holds the map as it is here. Save it to another file, or close it without?", &of),
                            Out::Unread => trf("{path} cannot be read now, and this map has no recovery folder, so this may be the only copy of it. Save it to another file, or close it without?", &of),
                        }
                    } else if let Some(unfit) = &unfit {
                        trf("{what} does not fit. Go back to it to put it right, or leave the map without saving.", &[("what", unfit)])
                    } else if crate::app::CANNOT_SAVE {
                        tr("This build cannot save maps, so closing this map loses it. Choose Don't save, or Cancel.").to_owned()
                    } else if has_recovered {
                        let commands = tr("All commands");
                        let chord = self.keys.chord_words("edit.commands").unwrap_or_default();
                        let recovered = self.registry.get("brush.recovered").map_or_else(|| tr("Recovered strokes"), |s| tr(s.title));
                        let restore = self.registry.get("brush.restore").map_or_else(|| tr("Restore stroke"), |s| tr(s.title));
                        let discard = self.registry.get("brush.discard").map_or_else(|| tr("Discard stroke"), |s| tr(s.title));
                        trf(
                            "This map still has strokes caught when the editor stopped. Open {commands} ({chord}) to run {recovered}, {restore}, or {discard}, or choose Don't save to drop them.",
                            &[("commands", commands), ("chord", &chord), ("recovered", recovered), ("restore", restore), ("discard", discard)],
                        )
                    } else if has_file {
                        tr("This map has unsaved edits. Save them to its file, or discard them?").to_owned()
                    } else {
                        tr("This map has not been saved to a file yet. Save it to a file, or discard it?").to_owned()
                    };
                    let body = match self.restarts_as() {
                        Some(version) if then == After::Quit => {
                            let why = trf(
                                "FantasyMapCraft {version} is installed and starts once this map is closed. Cancel goes back to the map; the new version is then there at the next start.",
                                &[("version", version)],
                            );
                            format!("{body} {why}")
                        }
                        _ => body,
                    };
                    question(ui, title, &body);
                    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
                    ui.horizontal(|ui| {
                        let mut choice = escape.then_some(CloseChoice::Cancel);
                        if can_save {
                            let r = ui.button(if out.is_some() { tr("Save as…") } else { tr("Save") });
                            r.request_focus_once(ui);
                            if r.clicked() {
                                choice = Some(CloseChoice::Save);
                            }
                        }
                        if ui.button(RichText::new(if out.is_some() { tr("Close without saving") } else { tr("Don't save") }).color(t.danger)).clicked() {
                            choice = Some(CloseChoice::DontSave);
                        }
                        let r = ui.button(if unfit.is_some() { tr("Go back to it") } else { tr("Cancel") });
                        if !can_save {
                            r.request_focus_once(ui);
                        }
                        if r.clicked() {
                            choice = Some(CloseChoice::Cancel);
                        }
                        if let Some(choice) = choice {
                            if choice == CloseChoice::Cancel {
                                self.go_to_unfit();
                            }
                            self.answer_close(choice);
                            if self.closed {
                                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        }
                    });
                }
                Prompt::Kept { .. } => {
                    let body = trf(
                        "It was given to your browser as a download: {path}. Look for it before this map is closed here.",
                        &[("path", self.path().unwrap_or_default())],
                    );
                    question(ui, tr("Was the map kept?"), &body);
                    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
                    ui.horizontal(|ui| {
                        let mut answer = escape.then_some(false);
                        let r = ui.button(tr("Keep it open"));
                        r.request_focus_once(ui);
                        if r.clicked() {
                            answer = Some(false);
                        }
                        if ui.button(tr("I have the file, go on")).clicked() {
                            answer = Some(true);
                        }
                        if let Some(kept) = answer {
                            self.answer_kept(kept);
                        }
                    });
                }
                Prompt::QuitAnyway => {
                    question(ui, tr("Quit anyway?"), &self.quit_anyway_text());
                    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
                    ui.horizontal(|ui| {
                        let mut answer = escape.then_some(false);
                        if ui.button(RichText::new(tr("Quit anyway")).color(t.danger)).clicked() {
                            answer = Some(true);
                        }
                        let r = ui.button(tr("Cancel"));
                        r.request_focus_once(ui);
                        if r.clicked() {
                            answer = Some(false);
                        }
                        if let Some(quit) = answer {
                            self.answer_quit_anyway(quit);
                            if self.closed {
                                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        }
                    });
                }
                Prompt::Changed { path, mine, theirs, saved, .. } => {
                    let edits = self.has_unsaved_edits();
                    let changed = trf("Another program or computer has changed {path} since you opened or saved it here.", &[("path", &path)]);
                    let safe = if edits { tr("Your edits are safe.") } else { tr("You have no unsaved edits here.") };
                    let mut body = format!("{safe} {changed}");
                    if let Some(saved) = saved {
                        // By the clock of the computer that saved it: one that is ahead is told apart, not taken for "just now".
                        let (when, ahead) = self.when(saved);
                        let of = [("when", when.as_str())];
                        let told =
                            trf(if ahead { "That version was saved {when} by that computer's clock." } else { "That version was saved {when}." }, &of);
                        body = format!("{body} {told}");
                    }
                    if let Some(last) = self.session.last_edit_ms().filter(|_| edits) {
                        body = format!("{body} {}", trf("Your last edit here was {when}.", &[("when", &self.when(last).0)]));
                    }
                    let (own, file) = (crate::app::stem(&path), crate::app::file_name(&path));
                    question_naming(ui, tr("The file was changed elsewhere"), &body, &[file]);
                    let mut choice = ui.input(|i| i.key_pressed(egui::Key::Escape)).then_some(ChangedChoice::Cancel);
                    if edits {
                        // Not so of a map without edits: opening the changed file leaves only that.
                        let both = tr("Both versions are kept, whatever you choose.");
                        ui.ctx().accesskit_node_builder(ui.unique_id(), |n| n.set_description(format!("{body} {both}")));
                        ui.add_space(ui.spacing().item_spacing.y);
                        ui.label(RichText::new(both).strong());
                    }
                    // What each does is beside it, for everybody to see.
                    let opens = if edits {
                        trf("Your edits are kept as “{name}”; the changed file stays as it is.", &[("name", &mine)])
                    } else {
                        tr("Shows the map as it was saved there; the changed file stays as it is.").to_owned()
                    };
                    let of = [("own", own), ("name", theirs.as_str())];
                    let here = if edits {
                        trf("Your edits replace “{own}”; the changed version is kept as “{name}”.", &of)
                    } else {
                        trf("This map replaces “{own}”; the changed version is kept as “{name}”.", &of)
                    };
                    let new = tr(if edits { "Your edits go in a new file; the changed file stays." } else { "This map goes in a new file; the changed file stays." });
                    let mut ways = vec![
                        (ChangedChoice::SaveAs, tr("Save as…"), new.to_owned()),
                        (ChangedChoice::Open, tr("Open the changed file"), opens),
                    ];
                    if self.may_save_here() {
                        ways.push((ChangedChoice::SaveHere, tr("Save mine here"), here));
                    }
                    let not = tr(if edits { "Nothing is saved yet; your edits stay open." } else { "Nothing is saved; the map stays open." });
                    ways.push((ChangedChoice::Cancel, tr("Cancel"), not.to_owned()));
                    let ways = ways.into_iter().map(|(way, label, does)| (way, RichText::new(label), does)).collect();
                    choice = ways_on(ui, ways, &[own, &mine, &theirs]).or(choice);
                    if let Some(choice) = choice {
                        self.answer_changed(choice);
                        if self.closed {
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                }
                Prompt::Crop(found) => {
                    use crate::app::crop::Cropping;
                    question(ui, tr("Crop to the map"), &found.told());
                    let something = matches!(&found, Cropping::Found { gone, trimmed, .. } if gone + trimmed > 0);
                    let arrived = std::mem::take(&mut self.crop_found);
                    if let Cropping::Found { stays, .. } = &found {
                        for line in stays {
                            ui.label(RichText::new(line).color(t.text_dim));
                        }
                    }
                    ui.add_space(ui.spacing().item_spacing.y);
                    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
                    ui.horizontal(|ui| {
                        let mut answer = escape.then_some(false);
                        if something {
                            let r = ui.button(tr("Crop"));
                            if arrived {
                                r.request_focus();
                            }
                            r.request_focus_once(ui);
                            if r.clicked() {
                                answer = Some(true);
                            }
                        } else if found == Cropping::Looking {
                            ui.spinner();
                        }
                        let r = ui.button(if something || found == Cropping::Looking { tr("Cancel") } else { tr("Close") });
                        if !something {
                            r.request_focus_once(ui);
                        }
                        if r.clicked() {
                            answer = Some(false);
                        }
                        if let Some(crop) = answer {
                            self.answer_crop(crop);
                        }
                    });
                }
                Prompt::Help(page) => self.help_page(ui, &page),
                Prompt::NotCopied(text) => {
                    question(ui, tr("Could not reach the clipboard"), tr("Select the text and copy it, or write it down."));
                    // To be selected, not changed.
                    let mut shown = text.as_str();
                    egui::ScrollArea::vertical().max_height(NOT_COPIED).show(ui, |ui| {
                        let r = ui.add(egui::TextEdit::multiline(&mut shown).code_editor().desired_width(f32::INFINITY));
                        ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(tr("The text to copy")));
                    });
                    ui.add_space(QUESTION_TITLE_GAP);
                    let r = ui.button(tr("Close"));
                    r.request_focus_once(ui);
                    if r.clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        self.prompt = None;
                    }
                }
                Prompt::Update => self.update_window(ui),
                Prompt::Packages => self.packages_window(ui),
                Prompt::Older(file) => self.older_question(ui, &file, t.danger),
                Prompt::Newer(file) => self.newer_question(ui, &file),
                Prompt::Replace { path, .. } => {
                    let body = trf(
                        "The name had no ending, so it was added, and {path} already exists. Replace that file, or cancel and choose another name?",
                        &[("path", &path)],
                    );
                    question(ui, tr("Replace the file?"), &body);
                    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
                    ui.horizontal(|ui| {
                        let mut answer = escape.then_some(false);
                        if ui.button(RichText::new(tr("Replace")).color(t.danger)).clicked() {
                            answer = Some(true);
                        }
                        let r = ui.button(tr("Cancel"));
                        r.request_focus_once(ui);
                        if r.clicked() {
                            answer = Some(false);
                        }
                        if let Some(replace) = answer {
                            self.answer_replace(replace);
                            if self.closed {
                                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        }
                    });
                }
            }
            (ui.unique_id(), ui.min_rect())
        });
        // Where the dialog is, once that is known.
        let (id, egui::Rect { min, max }) = dialog.inner;
        ctx.accesskit_node_builder(id, |n| {
            n.set_bounds(egui::accesskit::Rect { x0: min.x.into(), y0: min.y.into(), x1: max.x.into(), y1: max.y.into() });
        });
    }
}

/// The words a question begins with, and what a screen reader is told when it opens (rule 21): an alert dialog named by its
/// `title` and described by its `text`. Every question of the editor's goes through it.
fn question(ui: &mut Ui, title: &str, text: &str) {
    question_naming(ui, title, text, &[]);
    // What follows are its buttons, or a list.
    ui.add_space(QUESTION_TITLE_GAP);
}

/// [`question`] whose `text` has the file `names` in it.
pub(super) fn question_naming(ui: &mut Ui, title: &str, text: &str, names: &[&str]) {
    ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
        n.set_role(egui::accesskit::Role::AlertDialog);
        n.set_label(title);
        n.set_description(text);
        n.set_modal();
    });
    ui.heading(title);
    ui.add_space(QUESTION_TITLE_GAP - ui.spacing().item_spacing.y);
    unbroken(ui, text, names);
}

/// `text` as a label whose lines do not break inside one of `names`, where the name itself fits on a line. A screen reader has it
/// with its spaces as they are.
fn unbroken(ui: &mut Ui, text: &str, names: &[&str]) {
    let mut shown = text.to_owned();
    // The longest first: one may be the beginning of another.
    let mut names: Vec<&str> = names.iter().copied().filter(|&n| super::text_width(ui, n) < ui.available_width()).collect();
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    for name in names {
        shown = shown.replace(name, &name.replace(' ', "\u{a0}"));
    }
    let r = ui.label(shown);
    ui.ctx().accesskit_node_builder(r.id, |n| n.set_value(text));
}

/// The ways on from a question: a button for each, all as wide as the widest, and beside it what it does, for everybody to see,
/// with the file `names` in it unbroken. The first has the keyboard. The one chosen.
pub(super) fn ways_on<W: Copy>(ui: &mut Ui, ways: Vec<(W, RichText, String)>, names: &[&str]) -> Option<W> {
    let wide = ways.iter().map(|(_, label, _)| super::controls_width(ui, &[label.text()])).fold(0.0, f32::max);
    let high = ui.spacing().interact_size.y;
    let mut chosen = None;
    for (n, (way, label, does)) in ways.into_iter().enumerate() {
        // Further from the way before it than its own words are from its button.
        ui.add_space(BETWEEN_WAYS - ui.spacing().item_spacing.y);
        ui.horizontal_top(|ui| {
            let size = egui::vec2(wide, high);
            let button = |ui: &mut Ui| ui.add(egui::Button::new(label).min_size(size));
            let r = ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), button).inner;
            ui.ctx().accesskit_node_builder(r.id, |node| node.set_description(does.as_str()));
            if n == 0 {
                r.request_focus_once(ui);
            }
            if r.clicked() {
                chosen = Some(way);
            }
            ui.vertical(|ui| {
                // Its first line beside the button's words.
                ui.add_space((high - ui.text_style_height(&egui::TextStyle::Body)) / 2.0);
                unbroken(ui, &does, names);
            });
        });
    }
    chosen
}

/// Gives a modal's first button focus once, when nothing in the modal has it.
trait FocusOnce {
    fn request_focus_once(&self, ui: &Ui);
}

impl FocusOnce for egui::Response {
    fn request_focus_once(&self, ui: &Ui) {
        if ui.ctx().memory(|m| m.focused()).is_none() {
            self.request_focus();
        }
    }
}
