//! A colour a thing may have of its own in place of the look's: a name's outline, a title's letters, their outline and its panel.
//! One row each: its name, a swatch that opens the editor's picker ([`super::colours`]) below it, its value as text (Enter or
//! leaving the field gives it, Escape puts it back) and whose colour it is in words, or Reset, the way back to that, once it is its own.
//! The map shows a colour once it is kept: by Done, Enter, the swatch or a click outside the picker; Escape and Cancel keep the old
//! one.

use egui::Ui;
use fantasymapcraft_pack::Colour;

use super::colours::{Picked, hex, parse, swatch};
use super::form;
use crate::app::{Editor, Focus};
use crate::i18n::{tr, trf};
use crate::theme::Tokens;

/// What of these rows is under way: text being typed, and an open picker with the colour in it, each for the row of a key.
#[derive(Debug, Default)]
pub(crate) struct OwnColours {
    typed: Option<(&'static str, String)>,
    picking: Option<(&'static str, Colour)>,
    /// The swatch of this row takes the keyboard.
    focus: Option<&'static str>,
}

/// Where a colour that is not a thing's own is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Whose {
    Style,
    /// The style's, as this map has it.
    StyleOnMap,
    /// The map's look's.
    Look,
    /// Those selected differ.
    Mixed,
}

impl Whose {
    fn said(self) -> &'static str {
        match self {
            Whose::Style => tr("From the style"),
            Whose::StyleOnMap => tr("From the style on this map"),
            Whose::Look => tr("From the look"),
            Whose::Mixed => tr("Mixed"),
        }
    }

    /// Beside the colour.
    fn shown(self) -> Option<&'static str> {
        match self {
            Whose::Style => Some(tr("from the style")),
            Whose::StyleOnMap => Some(tr("from the style on this map")),
            Whose::Look => Some(tr("from the look")),
            Whose::Mixed => None,
        }
    }
}

/// A row to draw.
pub(crate) struct Row<'a> {
    pub key: &'static str,
    /// As shown before it, and as said with it: "Colour", "Outline colour".
    pub label: &'a str,
    pub name: &'a str,
    /// Its own colour, and the one it has without.
    pub own: Option<Colour>,
    pub from: Option<Colour>,
    /// Whose that one is.
    pub whose: Whose,
    /// What takes that one again; none where there is no other to go back to.
    pub back: Option<&'a str>,
    /// Shown under it.
    pub note: Option<&'a str>,
}

impl Editor {
    /// The row `r`: the colour given (`Some(None)`: none of its own) when it was changed.
    pub(crate) fn own_colour_row(&mut self, ui: &mut Ui, t: &Tokens, r: &Row<'_>) -> Option<Option<Colour>> {
        let now = r.own.or(r.from);
        let mut given = None;
        let state = if r.own.is_some() { tr("Own colour") } else { r.whose.said() };
        let mixed = r.own.is_none() && r.whose == Whose::Mixed;
        let open = self.own_colours_open.picking.filter(|(key, _)| *key == r.key).map(|(_, c)| c);
        let mut opened = false;
        // Escape is the picker's wherever the keyboard is.
        if open.is_some() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.own_colours_open.picking = None;
            self.own_colours_open.focus = Some(r.key);
            self.say(tr("The old colour is back."));
        }
        let line = form::Row { label: r.label, how: mixed.then(|| tr("mixed")), note: r.note, ..Default::default() };
        let controls = form::row(ui, t, line, |ui, _| {
            let line = ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = form::NEAR;
                let square = swatch(ui, t, open.or(now), r.name, state, open.is_some());
                if self.own_colours_open.focus.take_if(|key| *key == r.key).is_some() {
                    square.request_focus();
                }
                if square.clicked() {
                    match open {
                        Some(c) => {
                            given = Some(Some(c));
                            self.own_colours_open.picking = None;
                        }
                        None => {
                            self.own_colours_open.picking = Some((r.key, now.unwrap_or(Colour([128, 128, 128, u8::MAX]))));
                            self.props.focus_picker = true;
                            opened = true;
                        }
                    }
                }
                let mut text = match &self.own_colours_open.typed {
                    Some((key, text)) if *key == r.key => text.clone(),
                    _ => open.or(now).map(hex).unwrap_or_default(),
                };
                let field = form::hex_field(ui, &mut text, mixed);
                let how = tr("Type #rrggbb; Enter gives it this colour, Escape puts it back.");
                ui.ctx().accesskit_node_builder(field.id, |n| {
                    n.set_label(r.name);
                    n.set_description(trf("{state}. {how}", &[("state", state), ("how", how)]));
                });
                if field.has_focus() || square.has_focus() {
                    self.canvas.region_focus = Some(Focus::SheetStart);
                }
                if field.changed() {
                    self.own_colours_open.picking = None;
                    self.own_colours_open.typed = Some((r.key, text.clone()));
                }
                if field.lost_focus()
                    && self.own_colours_open.typed.take_if(|(key, _)| *key == r.key).is_some()
                    && !ui.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    match parse(&text).filter(|c| c.0[3] == u8::MAX) {
                        Some(colour) if Some(colour) != r.own => given = Some(Some(colour)),
                        Some(_) => {}
                        None => self.warn(tr("A colour is written #rrggbb, such as #8a5a2b; it was put back.")),
                    }
                }
                if let (Some(_), Some(words)) = (r.own, r.back) {
                    let back = ui.button(tr("Reset")).on_hover_text(words);
                    ui.ctx().accesskit_node_builder(back.id, |n| n.set_label(trf("Reset {what}: {how}", &[("what", r.name), ("how", words)])));
                    if back.has_focus() {
                        self.canvas.region_focus = Some(Focus::SheetStart);
                    }
                    if back.clicked() {
                        self.own_colours_open.picking = None;
                        given = Some(None);
                    }
                    None
                } else {
                    form::beside(ui, t, r.whose.shown())
                }
            });
            if let Some(under) = line.inner {
                form::note_under(ui, t, under);
            }
            line.response
        });
        // Drawn from the next frame on: the Enter that opened it would keep it at once.
        let Some((_, mut colour)) = self.own_colours_open.picking.filter(|(key, _)| *key == r.key && !opened) else { return given };
        let opening = self.props.focus_picker;
        let (did, rect, _) = self.picker(ui, t, r.name, &mut colour, false);
        if opening {
            ui.scroll_to_rect(rect, None);
        }
        let pressed = ui.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None });
        let outside = pressed.is_some_and(|at| !rect.contains(at) && !controls.rect.contains(at));
        self.own_colours_open.picking = (did == Picked::Open && !outside).then_some((r.key, colour));
        if did == Picked::Done || did == Picked::Open && outside {
            given = (Some(colour) != now).then_some(Some(colour));
        }
        if did != Picked::Open {
            self.own_colours_open.focus = Some(r.key);
        }
        given
    }
}
