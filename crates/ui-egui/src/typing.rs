//! What has been typed in the field that has the keyboard, so Undo in it stays with that text.
//!
//! egui keeps a field's own undo by the field's id. A field that shows whatever is chosen has one id for all of it, so its undo
//! would bring back the text of the object shown before, to be stored as this one's when the field lets go. A field's undo is
//! therefore cleared as it lets the keyboard go, so the next begins with the text it is shown with, whatever is typed in that very
//! frame; as Enter keeps what was typed; and as the program puts other text in it ([`renew`]). While nothing is typed there ([`untouched`]), Undo is the map's.

use egui::Context;
use egui::output::OutputEvent;
use egui::text_edit::TextEditState;

/// The field with the keyboard: its text as it took it, once known, and as typed since.
#[derive(Clone)]
struct Typing {
    field: egui::Id,
    first: Option<String>,
    now: Option<String>,
}

fn key() -> egui::Id {
    egui::Id::unique("typing")
}

fn load(ctx: &Context) -> Option<Typing> {
    ctx.data(|d| d.get_temp(key()))
}

/// The field that has the keyboard.
fn field(ctx: &Context) -> Option<egui::Id> {
    ctx.memory(|m| m.focused()).filter(|_| ctx.text_edit_focused())
}

/// Forgets what `field` has to undo.
fn clear(ctx: &Context, field: egui::Id) {
    if let Some(mut state) = TextEditState::load(ctx, field) {
        state.clear_undoer();
        state.store(ctx, field);
    }
}

/// Begins `field` anew: it has nothing to undo, and what it shows next is what it began with.
fn begin(ctx: &Context, field: egui::Id) {
    clear(ctx, field);
    ctx.data_mut(|d| d.insert_temp(key(), Typing { field, first: None, now: None }));
}

/// The field with the keyboard was given other text by the program, or its text was kept: there is nothing in it to undo.
pub(crate) fn renew(ctx: &Context) {
    if let Some(field) = field(ctx) {
        begin(ctx, field);
    }
}

/// Whether a field has the keyboard and its text is as it was when it took it.
pub(crate) fn untouched(ctx: &Context) -> bool {
    typing(ctx).is_some_and(|t| t.now.is_none() || t.now == t.first)
}

/// Whether a field has the keyboard and nothing was typed in it since: it has nothing to redo either.
pub(crate) fn never_touched(ctx: &Context) -> bool {
    typing(ctx).is_some_and(|t| t.now.is_none())
}

fn typing(ctx: &Context) -> Option<Typing> {
    let field = field(ctx)?;
    load(ctx).filter(|t| t.field == field)
}

/// After a frame's controls: which field has the keyboard now, and what was typed in it.
pub(crate) fn after(ctx: &Context) {
    let now = field(ctx);
    let before = load(ctx);
    // The field that let the keyboard go has nothing to undo when it takes it again.
    if let Some(left) = before.as_ref().filter(|t| Some(t.field) != now) {
        clear(ctx, left.field);
    }
    let Some(field) = now else {
        return ctx.data_mut(|d| d.remove::<Typing>(key()));
    };
    let mut t = before.filter(|t| t.field == field).unwrap_or(Typing { field, first: None, now: None });
    if t.first.is_none() {
        // The field has told its undo of the text it was shown with, before what was typed in this frame: the one thing there.
        let Some(mut undo) = TextEditState::load(ctx, field).map(|s| s.undoer()) else { return };
        t.first = undo.undo(&Default::default()).map(|(_, text)| text.clone());
    }
    let text = |info: &egui::WidgetInfo| info.current_text_value.clone().filter(|_| info.role == egui::Role::TextInput);
    let (typed, gained) = ctx.output(|o| {
        o.events.iter().fold((None, None), |(typed, gained), e| match e {
            OutputEvent::ValueChanged(info) => (text(info).or(typed), gained),
            OutputEvent::FocusGained(info) => (typed, text(info).or(gained)),
            _ => (typed, gained),
        })
    });
    if typed.is_some() {
        t.now = typed;
    } else if t.now.is_none() {
        // A field typed in in the very frame it took the keyboard says only that it took it.
        t.now = gained.filter(|text| t.first.as_ref().is_some_and(|first| first != text));
    }
    // Enter in a field of one line keeps what was typed there; the keyboard may stay.
    let kept = ctx.input(|i| i.key_pressed(egui::Key::Enter)) && !t.now.as_ref().is_some_and(|t| t.contains('\n'));
    if kept {
        return begin(ctx, field);
    }
    ctx.data_mut(|d| d.insert_temp(key(), t));
}
