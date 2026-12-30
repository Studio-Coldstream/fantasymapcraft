//! The Keyboard shortcuts sheet (Help, F1): what the keymap binds, from its own catalog, and the keys the canvas reads itself.

use egui::{RichText, Ui};

use crate::app::Editor;
use crate::i18n::{tr, trf};
use crate::theme::Tokens;

/// The sheet's parts: a heading, and what the ids of the commands under it start with.
const PARTS: [(&str, &[&str]); 7] = [
    ("File", &["file."]),
    ("Edit", &["edit."]),
    ("View", &["view."]),
    ("Layers", &["layer.", "layers."]),
    ("Go to", &["focus."]),
    ("Tools and brushes", &["tool.", "brush."]),
    ("On the map", &["canvas."]),
];

/// The keys the canvas reads itself while it has the keyboard, and what they do; the arrows, a line of their own, come first.
const ON_THE_MAP: [(&str, &str); 7] = [
    ("Space", "Do what a click does: place a point, or put a brush down and lift it"),
    ("Backspace", "Take the last point back"),
    ("Enter", "Finish what is being drawn; with Select, place a corner round what to select"),
    ("Cmd+Enter", "Select what is inside the corners placed"),
    ("Escape", "Cancel what is being drawn, or put the tool away"),
    ("Tab", "Go through the objects of the layer that are in view"),
    ("Shift+Space", "Add the object with the keyboard to the selection, or take it out"),
];

/// One line of the sheet: what is done, by which keys, and how the keys are read out.
struct Line {
    what: String,
    shown: String,
    said: String,
}

impl Editor {
    fn shortcut_lines(&self, ui: &Ui, prefixes: &[&str]) -> Vec<Line> {
        let keys = |id: &str| self.keys.chord(ui.ctx(), id).zip(self.keys.chord_words(id));
        let mut lines = Vec::new();
        for (id, label) in crate::keys::listed().filter(|(id, _)| prefixes.iter().any(|p| id.starts_with(p))) {
            // The eight tabs have a key each: one line for them all.
            let line = match id.strip_prefix("layer.").and_then(|n| n.parse::<u8>().ok()) {
                Some(1) => keys("layer.1").zip(keys("layer.8")).map(|((first, first_said), (last, last_said))| {
                    let both = |a: &str, b: &str| trf("{first} to {last}", &[("first", a), ("last", b)]);
                    Line { what: tr("The first to the eighth tab").to_owned(), shown: both(&first, &last), said: both(&first_said, &last_said) }
                }),
                Some(9 | 0) if self.on_battle_map() => keys(id).map(|(shown, said)| Line { what: tr(label).to_owned(), shown, said }),
                Some(_) => None,
                None => keys(id).map(|(shown, said)| Line { what: tr(label).to_owned(), shown, said }),
            };
            lines.extend(line);
        }
        if prefixes.contains(&"canvas.") {
            let arrows = tr("Arrows").to_owned();
            lines.push(Line { what: tr("Move the cursor; with Shift, farther").to_owned(), shown: arrows.clone(), said: arrows });
            let keys = |chord: &str| self.keys.written(ui.ctx(), chord);
            lines.extend(ON_THE_MAP.iter().filter_map(|(chord, what)| keys(chord).map(|(shown, said)| Line { what: tr(what).to_owned(), shown, said })));
        }
        lines
    }

    pub(super) fn shortcuts_sheet(&mut self, ui: &mut Ui) {
        self.sheet_header(ui, tr("Keyboard shortcuts"));
        self.shortcut_list(ui, true);
    }

    /// The list itself, in the sheet or in a window of its own.
    pub(super) fn shortcut_list(&mut self, ui: &mut Ui, sheet: bool) {
        let t = Tokens::get(ui.ctx());
        let id = egui::Id::unique("shortcut-list");
        // The margin keeps the frame drawn with the keyboard off the words.
        // In a window the scroll bar is right beside them.
        let margin = egui::Margin { right: if sheet { 6 } else { 16 }, ..egui::Margin::same(6) };
        let list = egui::Frame::new().inner_margin(margin).show(ui, |ui| {
            for (heading, prefixes) in PARTS {
                ui.add_space(10.0);
                let size = 1.2 * ui.text_style_height(&egui::TextStyle::Body);
                let r = ui.label(RichText::new(tr(heading)).heading().size(size));
                ui.ctx().accesskit_node_builder(r.id, |n| n.set_role(egui::accesskit::Role::Heading));
                ui.separator();
                for line in self.shortcut_lines(ui, prefixes) {
                    ui.horizontal_top(|ui| {
                        // The keys keep to the right; what they do wraps in the rest.
                        let keys =
                            egui::WidgetText::from(line.shown.as_str()).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body);
                        let room = (ui.available_width() - keys.size().x - 2.0 * ui.spacing().item_spacing.x).max(ui.available_width() / 3.0);
                        ui.allocate_ui(egui::vec2(room, 0.0), |ui| {
                            ui.set_min_width(room);
                            ui.add(egui::Label::new(line.what).wrap());
                        });
                        let r = ui.label(RichText::new(line.shown).color(t.text_dim));
                        ui.ctx().accesskit_node_builder(r.id, |n| n.set_value(line.said));
                    });
                }
            }
        });
        // Nothing in the list takes the keyboard, so the part of it in sight does: the arrows and Page Up and Down scroll it.
        // A little less than what is in sight, so that the sheet need not scroll to show it all (`FocusInView`).
        let r = ui.interact(list.response.rect.intersect(ui.clip_rect().shrink(4.0)), id, egui::Sense::focusable_noninteractive());
        if sheet {
            self.sheet_first(ui, &r);
        }
        ui.ctx().accesskit_node_builder(id, |n| {
            n.set_role(egui::accesskit::Role::Group);
            n.set_label(tr("Keyboard shortcuts"));
            n.set_description(tr("The arrows and Page Up and Page Down scroll the list."));
        });
        if r.has_focus() {
            ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { vertical_arrows: true, ..Default::default() }));
            let (line, page) = (ui.text_style_height(&egui::TextStyle::Body) * 2.0, ui.clip_rect().height() * 0.8);
            let pressed = |key| ui.input(|i| i.num_presses(key)) as f32;
            let by = line * (pressed(egui::Key::ArrowUp) - pressed(egui::Key::ArrowDown)) + page * (pressed(egui::Key::PageUp) - pressed(egui::Key::PageDown));
            if by != 0.0 {
                ui.scroll_with_delta_animation(egui::vec2(0.0, by), egui::style::ScrollAnimation::none());
            }
            ui.painter().rect_stroke(r.rect.shrink(1.0), 2.0, egui::Stroke::new(2.0, t.accent), egui::StrokeKind::Inside);
        }
    }
}
