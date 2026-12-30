//! The status line: what was said last, or how the tool in hand is used, has the room first. The standing notices (how the
//! canvas draws, what is not drawn as asked) are beside it while all of them fit whole; else one button counts them and
//! opens the list, whose entries take the keyboard. Their text is in the accessibility tree either way.

use egui::containers::menu::MenuButton;
use egui::{Align, Layout, PopupCloseBehavior, RichText, Ui};
use fantasymapcraft_base::{Message, ObjectId};

use crate::app::Editor;
use crate::i18n::{message, tr, tr_text, trf, without_hashes};
use crate::theme::{self, Tokens};

use super::{FocusInView, LEAST_TEXT, controls_width, text_width};

/// What stands until its cause goes.
struct Notice {
    /// What it is about, the same while it stands, whatever stands beside it.
    key: String,
    /// The whole of it, a file's exact version included.
    text: String,
    /// Something is not as the person asked.
    warning: bool,
    /// The object it is about, for the way to it.
    object: Option<ObjectId>,
    /// It is about symbols drawn anew, which the map can be told to keep so (`symbol.renew`).
    renew: bool,
    /// It is about filled areas that can be arranged again: the words of its button.
    arrange: Option<&'static str>,
}

/// The list of notices, while it is open: it stays until it is dismissed, whatever comes and goes.
#[derive(Default)]
pub(crate) struct NoticeList {
    open: bool,
    /// The entry that has the keyboard, and its place.
    focused: Option<(String, usize)>,
    /// The object of the notice whose "Show it" was taken, until it is shown.
    show: Option<ObjectId>,
    /// The drawings of now were asked to be kept.
    renew: bool,
    /// The filled areas were asked to be arranged.
    arrange: bool,
    /// The symbols of the map drawn shown by the drawings that took the place of theirs: how many, and their slots
    /// ([`Editor::redrawn`]). For which map, and how many packs.
    redrawn: Option<((fantasymapcraft_derive::ViewId, usize), u64, Vec<String>)>,
}

/// The exact versions of files `text` names (`sha256.` and hexadecimal digits).
fn versions(text: &str) -> Vec<&str> {
    let words = text.split_whitespace().map(|w| w.trim_end_matches(['.', ',', ';', ':']));
    let mut found: Vec<&str> = words.filter(|w| w.starts_with("sha256.")).collect();
    found.dedup();
    found
}

/// How many notices and warnings there are: the button's words.
fn count(notices: &[Notice]) -> String {
    let warnings = notices.iter().filter(|n| n.warning).count();
    let told = notices.len() - warnings;
    let mut parts = Vec::new();
    if warnings > 0 {
        parts.push(message(&Message::plural("{n} warning", "{n} warnings", warnings as u64)));
    }
    if told > 0 || warnings == 0 {
        parts.push(message(&Message::plural("{n} notice", "{n} notices", told as u64)));
    }
    parts.join(" · ")
}

/// A text of the line in the accessibility tree only, where `at` is drawn: there is no room to draw it.
fn unseen(ui: &Ui, at: egui::Rect, id: impl std::hash::Hash + std::fmt::Debug, text: &str) {
    let r = ui.interact(at, ui.unique_id().with(id), egui::Sense::hover());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
}

/// The button that counts `notices`, and the list it opens: each whole, one Tab stop each, the exact version of a file it
/// names on a line of its own. The first `said` of them the line's live region says already.
fn show_list(ui: &mut Ui, t: &Tokens, notices: &[Notice], said: usize, list: &mut NoticeList) {
    let ink = if notices.iter().any(|n| n.warning) { t.pending } else { t.text };
    let button = egui::Button::new(RichText::new(count(notices)).color(ink));
    let config = theme::menus().close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    let (mut focused, mut show, mut renew, mut arrange) = (None, None, false, false);
    // Where the keyboard goes when the entry that has it is gone: the one in its place, or the last.
    let gone = list.focused.as_ref().filter(|(key, _)| list.open && !notices.iter().any(|n| n.key == *key));
    let heir = gone.and_then(|(_, at)| notices.get(*at).or(notices.last())).map(|n| n.key.as_str());
    let orphaned = gone.is_some() && heir.is_none();
    let (r, shown) = MenuButton::from_button(button).config(config).ui(ui, |ui| {
        let room = ui.ctx().content_rect();
        ui.set_max_width((room.width() - 32.0).clamp(1.0, 420.0));
        egui::ScrollArea::vertical().max_height(room.height() / 2.0).show(ui, |ui| {
            let keyboard = FocusInView::before(ui);
            // A menu spreads its lines over its width: these are read, not chosen.
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                if notices.is_empty() {
                    ui.label(tr("Nothing to tell now."));
                }
                for (i, n) in notices.iter().enumerate() {
                    let mut text = without_hashes(&n.text);
                    let versions = versions(&n.text).join(", ");
                    if !versions.is_empty() {
                        text = format!("{text}\n{}", trf("Exact version: {version}", &[("version", &versions)]));
                    }
                    let text = RichText::new(text).color(if n.warning { t.pending } else { t.text });
                    let label = egui::Label::new(text).wrap().sense(egui::Sense::focusable_noninteractive());
                    let r = ui.scope_builder(egui::UiBuilder::new().scope_id(egui::Id::unique(("notice", &n.key))), |ui| ui.add(label)).inner;
                    if heir == Some(n.key.as_str()) {
                        r.request_focus();
                    }
                    if let Some(object) = n.object {
                        // A button among the lines, as a menu's own are not drawn.
                        let button =
                            egui::Button::new(RichText::new(tr("Show it")).color(t.text)).fill(t.raised).stroke(egui::Stroke::new(1.0, t.field_border));
                        let button = ui.add(button).on_hover_text(tr("Selects it on the map and brings it into view."));
                        if button.clicked() {
                            show = Some(object);
                            ui.close();
                        }
                    }
                    if n.renew {
                        let button = egui::Button::new(RichText::new(tr("Use the drawings of now")).color(t.text))
                            .fill(t.raised)
                            .stroke(egui::Stroke::new(1.0, t.field_border));
                        let button =
                            ui.add(button).on_hover_text(tr("The map then names these symbols as they are drawn now. Undo brings the old names back."));
                        if button.clicked() {
                            renew = true;
                            ui.close();
                        }
                    }
                    if let Some(words) = n.arrange {
                        let button = egui::Button::new(RichText::new(words).color(t.text)).fill(t.raised).stroke(egui::Stroke::new(1.0, t.field_border));
                        if ui.add(button).on_hover_text(tr("It makes way again for what is by it now, and goes on doing so. One undo takes it back.")).clicked()
                        {
                            arrange = true;
                            ui.close();
                        }
                    }
                    if r.has_focus() {
                        focused = Some((n.key.clone(), i));
                        ui.painter().rect_stroke(r.rect, 0.0, egui::Stroke::new(2.0, t.accent), egui::StrokeKind::Outside);
                    }
                }
            });
            keyboard.keep(ui, false);
        });
    });
    if orphaned {
        r.request_focus();
    }
    let open = shown.is_some() && show.is_none() && !renew && !arrange;
    *list = NoticeList { open, focused, show, renew, arrange, redrawn: list.redrawn.take() };
    ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(tr("Lists what stands to be known of the map and the canvas.")));
    // Told once in the accessibility tree: in the list while that is open, else here; what the pointer brings up is for the eye alone.
    if open {
        return;
    }
    for n in notices.iter().skip(said) {
        unseen(ui, r.rect, &n.key, &n.text);
    }
    let all = notices.iter().map(|n| without_hashes(&n.text)).collect::<Vec<_>>().join("\n");
    r.on_hover_ui(|ui| {
        let shown = egui::WidgetText::from(all).into_galley(ui, Some(egui::TextWrapMode::Wrap), ui.spacing().tooltip_width, egui::TextStyle::Body);
        let (rect, _) = ui.allocate_exact_size(shown.size(), egui::Sense::hover());
        ui.painter().galley(rect.min, shown, t.text);
    });
}

impl Editor {
    /// What stands to be known of the canvas (rule 15), the last at the line's right end.
    fn notices(&self) -> Vec<Notice> {
        let mut all = Vec::new();
        let mut add =
            |key: &str, text: String, warning: bool| all.push(Notice { key: key.to_owned(), text, warning, object: None, renew: false, arrange: None });
        // What the coast notes say already is not said twice.
        let coast = self.session.drawn_view().0.map(|map| self.canvas.coast_notes(map)).unwrap_or_default();
        // Nor what is told above this line, of packages that are not here.
        let above = self.lacking_to_tell();
        let rest = self.canvas.notices.iter().filter(|n| n.object.is_none() && !n.lacks.as_ref().is_some_and(|l| above.contains(l)));
        let rest: Vec<String> =
            rest.filter(|n| !coast.contains(&n.text)).map(|n| n.lacks.as_ref().map_or_else(|| n.text.clone(), super::packages::lacks_text)).collect();
        if !rest.is_empty() {
            let mut what = rest.join(" ");
            // Their fonts are missing: the names are not lost, and there is something to do.
            if !versions(&what).is_empty() {
                what = format!("{what} {}", tr("The map keeps them. Another look (Look, in the Paper layer) may have letters that can be drawn here."));
            }
            add("drawn", trf("Not drawn as asked: {what}", &[("what", &what)]), true);
        }
        if self.canvas.over_limit {
            add("room", tr("Part of the map is not drawn: the canvas has reached its memory limit. A smaller window needs less.").to_owned(), true);
        }
        if self.canvas.waits_for_closed {
            add("closed-map", tr("The map waits to be drawn: the one closed before it has not given its memory back yet.").to_owned(), false);
        }
        if self.canvas.list_short {
            add("list-room", tr("Part of the map is not drawn: what is there needs more memory than the canvas has left.").to_owned(), true);
        }
        if let Some(why) = &self.canvas.simplified {
            add("simplified", trf("Simplified: {why}, so strokes show as their part of the map is drawn.", &[("why", why)]), false);
        }
        if let Some(why) = &self.painting.spray.ghosts_failed {
            add("stroke", trf("What the stroke places cannot be shown, so letting go places nothing: {why}", &[("why", why)]), true);
        }
        if let Some(why) = self.canvas.ghosts_failed() {
            add("previews", trf("Previews not drawn: {why}", &[("why", why)]), true);
        }
        if let Some(why) = self.place_blocked() {
            add("locked", why, true);
        }
        // Coast treatments refused, and tiles drawn without one still being worked out (R5 CO1b B2).
        for note in coast {
            add(&note.clone(), note, false);
        }
        // What a wet stroke leaves of the coast's ripples until the pen lifts.
        if let Some(said) = self.coast_at_pen_up() {
            add("coast", said, false);
        }
        if self.canvas.outlines_simplified {
            add("outlines", tr("Outlines simplified: too many points to draw.").to_owned(), false);
        }
        // Why the selection has no turn or resize handles (R5 V5b2).
        if let Some(why) = self.canvas.transform.note().filter(|_| self.select_in_hand() && !self.canvas.transform.waits()) {
            add("handles", why.to_owned(), false);
        }
        if let Some(why) = self.canvas.select.status().filter(|_| self.canvas.select.stopped()) {
            add("select", why, true);
        }
        // D135: how the canvas draws, why on the CPU, and with a brush in hand what it does not show yet (mockup 25).
        add("route", self.canvas.route().sentence(self.painting.brush.is_some()), false);
        // What is about one object leads to it: first, each by itself.
        let of = |t: &crate::canvas::Told| {
            t.object.map(|id| Notice {
                key: format!("object {} {}", id.raw(), t.text),
                text: t.text.clone(),
                warning: true,
                object: Some(id),
                renew: false,
                arrange: None,
            })
        };
        let fills = self.fills_notice().map(|(text, button)| Notice {
            key: "fills".to_owned(),
            text,
            warning: false,
            object: None,
            renew: false,
            arrange: Some(button),
        });
        self.canvas.notices.iter().filter_map(of).chain(self.redrawn()).chain(fills).chain(all).collect()
    }

    /// The symbols shown by the drawings that took the place of theirs, told once with their number on the whole map, whatever
    /// of it is in sight.
    fn redrawn(&self) -> Option<Notice> {
        let (_, count, slots) = self.notice_list.redrawn.as_ref().filter(|(_, count, _)| *count > 0)?;
        let kinds = slots.iter().map(|s| super::library::slot_label(s)).collect();
        let text = message(&fantasymapcraft_derive::redrawn_message(*count, kinds, fantasymapcraft_base::Arg::Text));
        Some(Notice { key: "redrawn".to_owned(), text, warning: false, object: None, renew: true, arrange: None })
    }

    /// Counts them when the map drawn is another than was counted.
    fn count_redrawn(&mut self) {
        let (map, view) = self.session.drawn_view();
        let packs = self.session.packs();
        let of = (view, packs.len());
        if self.notice_list.redrawn.as_ref().is_some_and(|(counted, ..)| *counted == of) {
            return;
        }
        let (Some(map), Some(look)) = (map, self.session.look()) else { return };
        let cancel = fantasymapcraft_derive::CancelToken::new();
        let mut work = fantasymapcraft_derive::Work::new(fantasymapcraft_derive::Budget::default(), &cancel, &fantasymapcraft_derive::NoProgress);
        // A map past the work allowed is told by its list that it cannot be drawn.
        let (count, slots) = fantasymapcraft_derive::redrawn(packs, look, map, &mut work).unwrap_or_default();
        self.notice_list.redrawn = Some((of, count, slots.iter().map(|s| s.as_str().to_owned()).collect()));
    }

    /// Has the map name every symbol as it is drawn now, in one undo step.
    fn keep_redrawn(&mut self) {
        if self.edit("symbol.renew", serde_json::json!({})).is_some() {
            self.say_edit(tr("The map names its symbols as they are drawn now."));
        }
    }

    /// What passes: the object shown by a search (R5 V2g) or under the pointer (R5 V2c), and the map's objects being found.
    fn passing(&self) -> Vec<(String, bool)> {
        let mut all = Vec::new();
        if let Some(status) = self.canvas.select.status().filter(|_| !self.canvas.select.stopped()) {
            all.push((status, true));
        }
        if let Some(waits) = self.canvas.transform.note().filter(|_| self.select_in_hand() && self.canvas.transform.waits()) {
            all.push((waits.to_owned(), true));
        }
        if self.kind() == Some(fantasymapcraft_doc::MapKind::Battle) && !self.snap_to_grid() {
            all.push((tr("Snap to grid is off").to_owned(), false));
        }
        if let Some(shown) = self.canvas.select.preview_text() {
            all.push((trf("{what} — shown, not selected", &[("what", shown)]), false));
        } else if let Some(over) = self.canvas.select.hover_text().filter(|_| self.canvas.menu.is_none() && self.canvas.picker.is_none()) {
            let refused = self.canvas.select.hover_refuses();
            all.push((if refused { over.to_owned() } else { trf("Pointer over: {what}", &[("what", over)]) }, false));
        }
        all
    }

    pub(super) fn status_line(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        let screen = self.screen_shown();
        ui.horizontal_centered(|ui| {
            // The depth warning's one action (CONCEPT §2.11), first so a long announcement never
            // pushes it out of the window: a button, reachable by Tab, named by its label, that
            // runs `painted.settle` as the engine offered it.
            // Not over the start screen: it would settle the map behind it (R5 V8b).
            if let Some(label) = self.settle_offer.as_ref().map(|o| tr_text(&o.label)).filter(|_| !screen)
                && ui.button(&label).clicked()
            {
                self.take_settle_offer();
            }
            if !screen {
                self.export_failed_button(ui);
            }
            if self.panels_hidden && ui.button(tr("Show panels")).clicked() {
                self.panels_hidden = false;
            }
            self.drop_saved();
            // A tool's hint shows its short form ([`Editor::say_hint`]) and a font its name without its version's digits.
            let (whole, bad) = self.said.clone().unwrap_or_default();
            let text = without_hashes(&whole);
            let short = (self.said_short.0 == self.said_seq && self.said.is_some()).then(|| self.said_short.1.clone());
            let shown = short.unwrap_or_else(|| text.clone());
            let canvas = self.session.map().is_some() && !screen;
            if canvas {
                self.count_redrawn();
            }
            let (mut notices, passing) = if canvas { (self.notices(), self.passing()) } else { (Vec::new(), Vec::new()) };

            // What is said of a changed map file has a button that does something about it, and one that lets the line go.
            let close = tr("Close");
            let way = self.way().filter(|_| !screen).map(crate::app::Way::label);
            // A changed map file matters more than what else is said here: a sign and a colour of its own.
            let warns = matches!(self.way(), Some(crate::app::Way::Ask(_))) && way.is_some();
            let sign = if warns { ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().item_spacing.x } else { 0.0 };
            let ways = way.map_or(0.0, |way| controls_width(ui, &[way, close])) + sign;
            let (room, gap) = (ui.available_width() - ways, ui.spacing().item_spacing.x);
            let wide = text_width(ui, &shown);
            let exact = |s: &str| without_hashes(s) == s;
            let beside: f32 = notices.iter().map(|n| text_width(ui, &n.text) + gap).sum();
            // One that leads to its place is in the list, with the way to it.
            let all_fit = !self.notice_list.open
                && notices.iter().all(|n| n.object.is_none() && !n.renew && n.arrange.is_none())
                && wide + beside <= room
                && exact(&whole)
                && notices.iter().all(|n| exact(&n.text));
            let (mut taken, mut listed) = (beside, 0);
            if !all_fit {
                let open = self.notice_list.open;
                let button = |notices: &[Notice]| if notices.is_empty() && !open { 0.0 } else { controls_width(ui, &[&count(notices)]) };
                taken = button(&notices);
                // What was said is in the list too where the line does not have it whole.
                if wide > room - taken || !exact(&whole) {
                    notices.insert(0, Notice { key: "said".to_owned(), text: whole.clone(), warning: bad, object: None, renew: false, arrange: None });
                    (taken, listed) = (button(&notices), 1);
                }
            }

            if let Some(id) = self.notice_list.show.take() {
                self.show_object(id);
            }
            if std::mem::take(&mut self.notice_list.renew) {
                self.keep_redrawn();
            }
            if std::mem::take(&mut self.notice_list.arrange) {
                self.arrange_fills();
            }

            // What the pointer is over stands whole: what was said gives it room, and has it again once the pointer is elsewhere. It is
            // short of nothing for good: the whole is in its description and under the pointer.
            let over: f32 = passing.iter().map(|(text, _)| text_width(ui, text) + gap).sum();
            // The context bar has the hint where this line does not show the end of it.
            let cut = (wide > room - taken - over).then_some(self.said_seq);
            if self.said_cut != cut {
                self.said_cut = cut;
                ui.ctx().request_repaint();
            }

            if warns {
                super::warning_sign(ui, t.pending);
            }
            let ink = match (bad, warns) {
                (true, _) => t.danger,
                (_, true) => t.pending,
                _ => t.text,
            };
            let own = (room - taken - over).max((room - taken).min(LEAST_TEXT)).max(0.0);
            let r = ui.scope(|ui| {
                ui.set_max_width(own);
                let part = shown != whole;
                let r = ui.add(egui::Label::new(RichText::new(&shown).color(ink)).truncate().show_tooltip_when_elided(!part));
                if part {
                    ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(whole.as_str()));
                    return r.on_hover_text(&whole);
                }
                r
            });
            // A live region: what changed away from focus is read out (rule 21); a failure at
            // once, as the title's does (the V8 brief §2: a failed picture is said assertively).
            let live = if bad { egui::accesskit::Live::Assertive } else { egui::accesskit::Live::Polite };
            ui.ctx().accesskit_node_builder(r.inner.id, |n| {
                n.set_live(live);
                n.set_value(text);
            });
            if let Some(way) = way {
                if ui.button(way).clicked() {
                    self.go_way();
                }
                let r = ui.button(close);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Close this message")));
                if r.clicked() {
                    self.dismiss_way();
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if all_fit {
                    for n in notices.iter().rev() {
                        ui.add(egui::Label::new(RichText::new(&n.text).color(if n.warning { t.pending } else { t.text_dim })).extend());
                    }
                } else if !notices.is_empty() || self.notice_list.open {
                    super::fixed(ui, "notices", |ui| show_list(ui, &t, &notices, listed, &mut self.notice_list));
                }
                for (i, (text, waits)) in passing.iter().enumerate() {
                    if ui.available_width() < LEAST_TEXT {
                        unseen(ui, ui.max_rect(), ("passing", i), text);
                    } else {
                        ui.add(egui::Label::new(RichText::new(text).color(if *waits { t.pending } else { t.text })).truncate());
                    }
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Notice, NoticeList, show_list};
    use crate::theme::Tokens;
    use egui::{Key, Modifiers};
    use egui_kittest::kittest::{NodeT as _, Queryable as _};

    /// The open list: the entry with the keyboard keeps it as one before it goes; when it goes itself the next has it, and
    /// with the last gone the button.
    #[test]
    fn the_keyboard_stays_in_the_list_as_notices_go() {
        let (all, list) = (vec!["one", "two", "three"], NoticeList::default());
        let show = |ui: &mut egui::Ui, (keys, list): &mut (Vec<&str>, NoticeList)| {
            let notices: Vec<Notice> = keys
                .iter()
                .map(|k| Notice { key: (*k).to_owned(), text: format!("Notice {k}"), warning: false, object: None, renew: false, arrange: None })
                .collect();
            show_list(ui, &Tokens::get(ui.ctx()), &notices, notices.len(), list);
        };
        let mut h = egui_kittest::Harness::new_ui_state(show, (all, list));
        h.get_by_label("3 notices").focus();
        h.run_steps(2);
        h.key_press(Key::Enter);
        h.run_steps(3);
        for _ in 0..2 {
            h.key_press_modifiers(Modifiers::NONE, Key::Tab);
            h.run_steps(2);
        }
        let mut left = |keys: Vec<&'static str>| {
            h.state_mut().0 = keys;
            h.run_steps(3);
            let node = h.query_by(|n| n.is_focused()).map(|n| n.accesskit_node().value().or(n.accesskit_node().label()).unwrap_or_default());
            node.unwrap_or_default()
        };
        assert_eq!(left(vec!["one", "two", "three"]), "Notice two");
        assert_eq!(left(vec!["two", "three"]), "Notice two");
        assert_eq!(left(vec!["three"]), "Notice three");
        assert_eq!(left(vec![]), "0 notices");
    }
}
