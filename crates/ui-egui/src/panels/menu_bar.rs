//! The menu bar: File, Edit, View and Help as plain words, each with a menu below it. A click opens
//! one; from an open one a moving pointer and the arrow keys lead to the next. egui's own bar knows
//! no arrow keys, and opens the menu a resting pointer is on over the one the keys chose.

use egui::containers::menu::{MenuBar, MenuConfig, MenuState};
use egui::{FocusDirection, Id, Key, Popup, Pos2, Response, SetOpenCommand, Ui, UiKind, UiStackInfo};

use crate::theme;

/// The room between two menus' names, whose own edges show only under the pointer or when open.
const GAP: f32 = 2.0;

/// The bar's menus as the last frame drew them.
#[derive(Default)]
pub(crate) struct Menus {
    /// Each name's button, from left to right.
    ids: Vec<Id>,
    /// Whether one of them is open, as the frame begins.
    open: bool,
    /// A menu the Down key opened gets the keyboard once it has its size.
    enter: bool,
    /// Where the pointer was when a key chose a menu: it leads to another once it has moved.
    resting: Option<Pos2>,
    /// Right was pressed in this menu: it leads on unless it opened a menu within it.
    right: Option<usize>,
}

/// `Popup::default_response_id`, before there is a response.
fn popup(button: Id) -> Id {
    button.with("popup")
}

impl Menus {
    /// Left and Right go from an open menu to the one beside it, round the ends, and Down opens the
    /// one that has the keyboard. In and out of a menu within a menu the arrows stay egui's.
    fn arrows(&mut self, ui: &Ui) {
        let ctx = ui.ctx();
        // A dialog over the window has the keys.
        if !ctx.memory(|m| m.allows_interaction(ui.layer_id())) {
            (self.enter, self.right) = (false, None);
            return;
        }
        if std::mem::take(&mut self.enter) {
            ctx.memory_mut(|m| m.move_focus(FocusDirection::Down));
            return;
        }
        let open = self.ids.iter().position(|id| Popup::is_id_open(ctx, popup(*id)));
        let within = open.and_then(|i| self.ids.get(i)).is_some_and(|id| MenuState::from_id(ctx, popup(*id), |s| s.open_item.is_some()));
        if let Some(i) = self.right.take()
            && open == Some(i)
            && !within
        {
            self.go((i + 1) % self.ids.len(), ctx);
            return;
        }
        let pressed = [Key::ArrowLeft, Key::ArrowRight, Key::ArrowDown].into_iter().find(|k| ctx.input(|i| i.modifiers.is_none() && i.key_pressed(*k)));
        let Some(key) = pressed else { return };
        let focused = ctx.memory(|m| m.focused());
        let named = self.ids.iter().position(|id| Some(*id) == focused);
        // The keys are the bar's only with the keyboard on a name or in the open menu, or nowhere.
        let layer = focused.and_then(|id| ctx.read_response(id)).map(|r| r.layer_id.id);
        let here = |i: usize| focused.is_none() || named.is_some() || layer.is_some() && layer == self.ids.get(i).map(|id| popup(*id));
        match (key, open) {
            (Key::ArrowLeft, Some(i)) if !within && here(i) => self.go((i + self.ids.len() - 1) % self.ids.len(), ctx),
            (Key::ArrowRight, Some(i)) if !within && here(i) => {
                self.right = Some(i);
                ctx.request_repaint();
            }
            (Key::ArrowDown, None) => {
                if let Some(i) = named {
                    self.enter = true;
                    self.go(i, ctx);
                }
            }
            _ => {}
        }
    }

    /// Opens a menu, with the keyboard on its name.
    fn go(&mut self, i: usize, ctx: &egui::Context) {
        let Some(&id) = self.ids.get(i) else { return };
        self.resting = ctx.input(|i| i.pointer.latest_pos());
        Popup::open_id(ctx, popup(id));
        ctx.memory_mut(|m| {
            m.move_focus(FocusDirection::None);
            m.request_focus(id);
        });
        ctx.request_repaint();
    }
}

/// How wide a bar of menus with these names is.
pub(crate) fn width(ui: &Ui, names: &[&str]) -> f32 {
    let gaps = GAP - ui.spacing().item_spacing.x;
    super::controls_width(ui, names) + gaps * names.len() as f32 - GAP
}

/// Draws the bar, as wide as its `names`; `add` adds a menu for each with [`menu`].
pub(crate) fn show(ui: &mut Ui, menus: &mut Menus, names: &[&str], add: impl FnOnce(&mut Ui, &mut Menus)) {
    let wide = width(ui, names);
    // A menu bar takes all the room it is given.
    ui.allocate_ui_with_layout(egui::vec2(wide, ui.available_height()), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        menus.arrows(ui);
        menus.open = menus.ids.iter().any(|id| Popup::is_id_open(ui.ctx(), popup(*id)));
        menus.ids.clear();
        MenuBar::new().style(theme::bar as fn(&mut egui::Style)).ui(ui, |ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            add(ui, menus);
        });
    });
}

/// What is in the menu `own`: scrolled where it is higher than the window (large text), so that its last entries can be reached.
fn in_the_window(ui: &mut Ui, own: Id, content: impl FnOnce(&mut Ui)) {
    let room = ui.ctx().content_rect().height() - egui::Frame::menu(ui.style()).total_margin().sum().y;
    let id = own.with("height");
    let had = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
    // The same entries scrolled or not, so the one with the keyboard keeps it.
    let same = egui::UiBuilder::new().scope_id(own.with("entries"));
    let high = if had > room {
        ui.spacing_mut().scroll.floating_allocated_width = ui.spacing().scroll.bar_width;
        egui::ScrollArea::vertical()
            .max_height(room)
            .show(ui, |ui| {
                let keyboard = super::FocusInView::before(ui);
                let high = ui.scope_builder(same, content).response.rect.height();
                keyboard.keep(ui, false);
                high
            })
            .inner
    } else {
        ui.scope_builder(same, content).response.rect.height()
    };
    if (high - had).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, high));
        if (high > room) != (had > room) {
            ui.ctx().request_discard("a menu higher than the window");
        }
    }
}

/// A menu of the bar.
pub(crate) fn menu(ui: &mut Ui, menus: &mut Menus, name: &str, content: impl FnOnce(&mut Ui)) -> Response {
    let usual = ui.visuals().widgets.inactive;
    if Popup::is_id_open(ui.ctx(), popup(ui.next_auto_id())) {
        ui.visuals_mut().widgets.inactive = ui.visuals().widgets.open;
    }
    let response = ui.button(name);
    ui.visuals_mut().widgets.inactive = usual;
    let own = Popup::default_response_id(&response);
    let mut below = Popup::menu(&response);
    let led = response.hovered() && !response.clicked() && ui.input(|i| i.pointer.latest_pos()) != menus.resting;
    if led && !Popup::is_id_open(ui.ctx(), own) && menus.open {
        below = below.open_memory(Some(SetOpenCommand::Bool(true)));
    }
    let config = theme::menus();
    let info = UiStackInfo::new(UiKind::Menu).with_tag_value(MenuConfig::MENU_CONFIG_TAG, config.clone());
    below.close_behavior(config.close_behavior).style(config.style).info(info).show(|ui| in_the_window(ui, own, content));
    menus.ids.push(response.id);
    response
}
