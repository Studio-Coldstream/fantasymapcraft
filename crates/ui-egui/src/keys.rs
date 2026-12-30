//! Keyboard shortcuts, through `craft-keymap`: the catalog of what the editor binds, with its
//! default chords, and dispatch of a frame's key presses (03-editor §5, §7). The commands here are
//! the editor's own (menus, sheets, layers); each that changes the map runs a registered command.
//!
//! Keys local to the canvas while it has focus are read by the canvas itself: arrows move the
//! cursor; Alt+arrows nudge the selection through the keymap (Shift for a larger step); with
//! placed symbols selected, R and Shift R turn them and + and − resize them (R5 V5b2,
//! [`crate::canvas::transform`]). The selection's keys (the nudge and turn/resize bindings)
//! are also read there, on the same path, while a row of the tree of Layers has the keyboard
//! (#655): not while a text field has it, and the tree's plain arrows stay the tree's. With
//! Select (`V`, D157) a click or Space at the cursor selects and Escape clears, Enter
//! places a selection polygon's point at the cursor, Ctrl Enter closes it and Backspace takes a
//! point back ([`crate::canvas::select`]; Ctrl A, select all in the layer, is in the keymap); with
//! an armed symbol, click or Space places at the cursor and Escape ends; with
//! the polygon tool Space places a point, Backspace takes the
//! last one back, Enter fills and Escape cancels; with a brush Space puts it down at the cursor and
//! lifts it, the arrows paint while it is down, Enter lifts it and Escape cancels the stroke (with
//! no stroke, Escape puts the brush away and Select is in hand). Plain letters and brackets (`V`,
//! `B`, `[`, `]`) are held back while a text field has the keyboard. The brush picker opens by
//! Shift F10 here and by the context-menu key, which the keymap does not name
//! ([`crate::canvas::picker`]). Tab from the canvas walks the map's objects as nodes; on one, Space
//! selects only it, Shift Space or Ctrl Space (the Ctrl key, also on macOS) adds or removes it and Escape goes back
//! to the canvas (R5 V2e, `canvas::nodes`).
//!
//! The selection's actions (R5 V2f, [`crate::app`]'s `actions`): F2 renames (opens Properties at
//! the name), Ctrl C copies, Ctrl V pastes, Ctrl D duplicates, Ctrl G groups (R5 V3f) and Delete
//! deletes. None of them runs
//! while a text field has the keyboard ([`SELECTION_KEYS`]): the field keeps those keys, whatever
//! the keymap's typing rule would let through (it lets command chords and function keys through).
//! On the desktop egui-winit sends Copy and Paste events for Ctrl C and Ctrl V, and a Paste only
//! when the system clipboard holds text, so a copy also puts the objects' names there. The editor
//! decides the rest by the `gate` it passes to [`Keys::dispatch`]: Copy only with objects selected
//! and no label text selected (else egui copies that text), Paste only of what its Copy wrote.
//!
//! In the Layers panel (R5 V3e, `panels::layers`), while a row of its tree has the keyboard,
//! F2 renames that row in place, Delete removes it, and Ctrl Shift ↑ ↓ (`layers.move_up`,
//! `layers.move_down`, sent only then) move it among its siblings; the tree reads its own arrows,
//! Home, End, Enter and Space. The selection's nudge and turn/resize keys act on the map's
//! selection from the row as on the canvas (#655, above); Delete stays the row's, so deleting
//! the selection from the tree is the row's object or layer, not the selection's.
//!
//! Chords are shown and said only through [`Keys::chord`], [`Keys::hint`] and [`Keys::button`]:
//! shown as the platform writes them where the installed fonts have every glyph (macOS's `⌘`
//! needs craft-fonts), in words otherwise (`Cmd+Shift+S`), and always read in words by a screen
//! reader, as its accessible description.

use craft_keymap::egui::Dispatcher;
use craft_keymap::{Active, Bindable, Binding, Chord, Key, Keymap, Platform, Scope, Scopes, Trigger};

/// Second chords, which work as the command's own but are not shown: what redoes in other programs.
const ALSO: &[(&str, &str)] = &[("edit.redo", "Cmd+Y")];

/// One editor command a chord can run: its id, its English label and its default chord.
const CATALOG: &[(&str, &str, &str)] = &[
    ("file.new", "New map", "Cmd+N"),
    ("file.open", "Open map", "Cmd+O"),
    ("file.close", "Close map", "Cmd+W"),
    ("file.save", "Save", "Cmd+S"),
    ("file.save_as", "Save as", "Cmd+Shift+S"),
    ("file.export", "Export", "Cmd+E"),
    ("edit.undo", "Undo", "Cmd+Z"),
    ("edit.redo", "Redo", "Cmd+Shift+Z"),
    ("edit.commands", "Search", "Cmd+K"),
    ("edit.all_commands", "All commands", ""),
    ("edit.select_all", "Select all in the layer", "Cmd+A"),
    ("edit.select_like", "Select all like this", "A"),
    ("edit.select_none", "Select none", "Shift+A"),
    ("edit.copy", "Copy", "Cmd+C"),
    ("edit.paste", "Paste", "Cmd+V"),
    ("edit.duplicate", "Duplicate", "Cmd+D"),
    ("edit.delete", "Delete", "Delete"),
    ("edit.rename", "Rename", "F2"),
    ("edit.group", "Group", "Cmd+G"),
    ("edit.arrangements", "Arrangements", "Cmd+Shift+A"),
    ("edit.points", "Edit points", "E"),
    ("layers.move_up", "Move layer up", "Cmd+Shift+Up"),
    ("layers.move_down", "Move layer down", "Cmd+Shift+Down"),
    ("view.history", "History", "Cmd+H"),
    ("view.zoom_in", "Zoom in", "Cmd+="),
    ("view.zoom_out", "Zoom out", "Cmd+-"),
    ("view.fit", "Fit the map", "Cmd+0"),
    ("view.hide_panels", "Hide panels", "Cmd+."),
    ("view.dim_layers", "Dim other layers", "Cmd+Shift+D"),
    ("view.peek_roll", "Look under the rolled paper", "Cmd+Shift+L"),
    ("view.snap", "Snap to grid", "Shift+G"),
    ("view.shortcuts", "Keyboard shortcuts", "F1"),
    ("layer.next", "Next layer", "Cmd+PageDown"),
    ("layer.previous", "Previous layer", "Cmd+PageUp"),
    ("layer.1", "Layer 1", "Alt+1"),
    ("layer.2", "Layer 2", "Alt+2"),
    ("layer.3", "Layer 3", "Alt+3"),
    ("layer.4", "Layer 4", "Alt+4"),
    ("layer.5", "Layer 5", "Alt+5"),
    ("layer.6", "Layer 6", "Alt+6"),
    ("layer.7", "Layer 7", "Alt+7"),
    ("layer.8", "Layer 8", "Alt+8"),
    ("layer.0", "Grid (Battle maps)", "Alt+0"),
    ("focus.menus", "Menus", "F10"),
    ("focus.next_region", "Next region", "F6"),
    ("focus.previous_region", "Previous region", "Shift+F6"),
    ("tool.select", "Select", "V"),
    ("tool.land_brush", "Land brush", "B"),
    ("tool.eraser", "Eraser", "X"),
    ("tool.generate", "Generate", "G"),
    ("tool.outline", "Outline to land", "O"),
    ("brush.smaller", "Smaller brush", "["),
    ("brush.bigger", "Bigger brush", "]"),
    ("brush.picker", "Brushes, or the menu at the cursor", "Shift+F10"),
    ("canvas.nudge_left", "Move selection left", "Alt+Left"),
    ("canvas.nudge_left_fast", "Move selection left farther", "Alt+Shift+Left"),
    ("canvas.nudge_right", "Move selection right", "Alt+Right"),
    ("canvas.nudge_right_fast", "Move selection right farther", "Alt+Shift+Right"),
    ("canvas.nudge_up", "Move selection up", "Alt+Up"),
    ("canvas.nudge_up_fast", "Move selection up farther", "Alt+Shift+Up"),
    ("canvas.nudge_down", "Move selection down", "Alt+Down"),
    ("canvas.nudge_down_fast", "Move selection down farther", "Alt+Shift+Down"),
    ("canvas.turn_clockwise", "Turn selection clockwise", "R"),
    ("canvas.turn_anticlockwise", "Turn selection anticlockwise", "Shift+R"),
    ("canvas.size_up", "Make selection bigger", "+"),
    ("canvas.size_down", "Make selection smaller", "-"),
];

/// The commands of the catalog, by id, with their English labels, in its order.
pub fn listed() -> impl Iterator<Item = (&'static str, &'static str)> {
    CATALOG.iter().map(|(id, label, _)| (*id, *label))
}

/// The commands a text field with the keyboard keeps the keys of: they never run then.
pub const SELECTION_KEYS: &[&str] = &["edit.copy", "edit.delete", "edit.duplicate", "edit.group", "edit.paste", "edit.rename"];

/// The presses of the keys that move the selection, right and down positive: those of the plain keys and those of the farther ones.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Nudge {
    pub slow: [f64; 2],
    pub fast: [f64; 2],
}

impl Nudge {
    pub fn is_none(&self) -> bool {
        *self == Nudge::default()
    }

    /// How many steps they are together, a farther one worth `far`.
    pub fn steps(&self, far: f64) -> [f64; 2] {
        [self.slow[0] + far * self.fast[0], self.slow[1] + far * self.fast[1]]
    }

    /// These and then `more`.
    pub fn and(self, more: Nudge) -> Nudge {
        let sum = |a: [f64; 2], b: [f64; 2]| [a[0] + b[0], a[1] + b[1]];
        Nudge { slow: sum(self.slow, more.slow), fast: sum(self.fast, more.fast) }
    }
}

/// The editor's keymap and the dispatcher that reads presses against it.
pub struct Keys {
    keymap: Keymap,
    dispatcher: Dispatcher,
    canvas_dispatcher: Dispatcher,
    field_dispatcher: Dispatcher,
}

impl Keys {
    pub fn new(platform: Platform) -> Keys {
        let catalog = CATALOG
            .iter()
            .map(|(id, label, chord)| {
                let also = ALSO.iter().filter(|(of, _)| of == id).map(|(_, chord)| chord);
                std::iter::once(chord)
                    .chain(also)
                    .filter_map(|chord| Binding::parse(chord).ok())
                    .fold(Bindable::new(*id, *label, Scope::app()), Bindable::with_default)
            })
            .collect();
        // The clipboard chords reach the keymap outside text fields (R5 V2f): the desktop sends
        // egui's Copy and Paste events for them, not their key presses.
        Keys {
            keymap: Keymap::new(catalog, Scopes::new(), platform),
            dispatcher: Dispatcher::new().with_clipboard_events(true),
            canvas_dispatcher: Dispatcher::new().with_repeat(true),
            field_dispatcher: Dispatcher::new(),
        }
    }

    /// The keys for the system `ctx` runs on: in a page, the browser's.
    pub fn of(ctx: &egui::Context) -> Keys {
        Keys::new(craft_keymap::egui::platform(ctx))
    }

    /// Makes these the keys for the system `ctx` runs on, where they are another's: the editor is made before it has a context.
    pub fn follow_system(&mut self, ctx: &egui::Context) {
        if craft_keymap::egui::platform(ctx) != self.keymap.platform() {
            *self = Keys::of(ctx);
        }
    }

    /// Whether a page keeps `event` from its browser, which would do something of its own with it as well: bookmark the page on
    /// Ctrl D, open its help on F1. Not the plain clipboard chords, whose events the browser sends only if it gets them, and not
    /// what may type a character while a text field has the keyboard (`typing`; Option 1 on a Mac).
    pub fn held_from_browser(&self, event: &egui::Event, typing: bool) -> bool {
        let egui::Event::Key { key, modifiers, pressed: true, .. } = event else { return false };
        let clipboard = modifiers.command && !modifiers.shift && !modifiers.alt && matches!(key, egui::Key::C | egui::Key::V | egui::Key::X);
        !clipboard
            && CATALOG.iter().flat_map(|(id, ..)| self.keymap.bindings(&(*id).into())).map(|b| b.trigger).any(|t| {
                let types = !(t.chord.mods.cmd || t.chord.mods.ctrl || t.chord.is_function_key());
                !(types && (typing || !t.chord.mods.alt)) && craft_keymap::egui::matches(&t.chord, *key, modifiers, self.keymap.platform())
            })
    }

    /// The commands this frame's presses run, in order; a text field with focus keeps its keys,
    /// [`SELECTION_KEYS`] among them (any other focused widget does not, so `B` and the brackets
    /// work from the tray and the canvas), but for Undo and Redo while nothing is typed in it: they are
    /// the map's then ([`crate::typing`]). `gate` decides the rest, by command id and a Paste
    /// event's text; what it declines stays in egui's input for its widgets.
    pub fn dispatch(&mut self, ctx: &egui::Context, gate: impl Fn(&str, Option<&str>) -> bool) -> Vec<String> {
        let typing = ctx.text_edit_focused();
        let active = Active { panel: None, contexts: &[], typing };
        let (keymap, dispatcher) = (&self.keymap, &mut self.dispatcher);
        let accept = |h: &craft_keymap::egui::Hit| {
            let id = h.command.id.as_str();
            !id.starts_with("canvas.") && !(typing && SELECTION_KEYS.contains(&id)) && gate(id, h.pasted.as_deref())
        };
        let mut hits = ctx.input_mut(|i| dispatcher.dispatch_filtered(i, keymap, &active, accept));
        let (undo, redo) = (crate::typing::untouched(ctx), crate::typing::never_touched(ctx));
        if undo {
            let accept = |h: &craft_keymap::egui::Hit| match h.command.id.as_str() {
                id @ "edit.undo" => gate(id, None),
                id @ "edit.redo" => redo && gate(id, None),
                _ => false,
            };
            let active = Active { typing: false, ..active };
            hits.extend(ctx.input_mut(|i| self.field_dispatcher.dispatch_filtered(i, keymap, &active, accept)));
        }
        hits.into_iter().map(|h| h.command.id).collect()
    }

    /// Canvas-local, rebindable selection nudges. Repeats sum and held bindings delay commit.
    pub fn canvas_nudge(&mut self, ctx: &egui::Context) -> (Nudge, bool) {
        let active = Active { panel: None, contexts: &[], typing: false };
        let hits = ctx.input_mut(|i| self.canvas_dispatcher.dispatch_filtered(i, &self.keymap, &active, |h| h.command.id.starts_with("canvas.nudge_")));
        let mut nudge = Nudge::default();
        for hit in hits {
            let id = hit.command.id.as_str();
            let delta = if id.ends_with("_fast") { &mut nudge.fast } else { &mut nudge.slow };
            if id.contains("left") {
                delta[0] -= 1.0;
            }
            if id.contains("right") {
                delta[0] += 1.0;
            }
            if id.contains("up") {
                delta[1] -= 1.0;
            }
            if id.contains("down") {
                delta[1] += 1.0;
            }
        }
        (nudge, self.canvas_nudge_held(ctx))
    }

    /// Whether a canvas nudge key is down now, without dispatching: the canvas reads it on frames
    /// where the nudge itself cannot run (no focus, nothing selected), so a key let go there is
    /// still seen to be let go (#613).
    pub fn canvas_nudge_held(&self, ctx: &egui::Context) -> bool {
        CATALOG
            .iter()
            .filter(|(id, _, _)| id.starts_with("canvas.nudge_"))
            .filter_map(|(id, _, _)| self.trigger(id))
            .any(|t| ctx.input(|i| i.key_down(t.chord.key.to_egui())))
    }

    /// Canvas-local, rebindable turns and resizes of the selected symbols (R5 V5b2,
    /// `canvas::transform`): the turn steps (clockwise positive) and size steps (bigger positive)
    /// pressed this frame, repeats included, and whether one of their keys is still held.
    pub fn canvas_transform(&mut self, ctx: &egui::Context) -> (i32, i32, bool) {
        const IDS: [&str; 4] = ["canvas.turn_clockwise", "canvas.turn_anticlockwise", "canvas.size_up", "canvas.size_down"];
        let active = Active { panel: None, contexts: &[], typing: false };
        let hits = ctx.input_mut(|i| self.canvas_dispatcher.dispatch_filtered(i, &self.keymap, &active, |h| IDS.contains(&h.command.id.as_str())));
        let (mut turns, mut sizes) = (0, 0);
        for hit in hits {
            match hit.command.id.as_str() {
                "canvas.turn_clockwise" => turns += 1,
                "canvas.turn_anticlockwise" => turns -= 1,
                "canvas.size_up" => sizes += 1,
                _ => sizes -= 1,
            }
        }
        (turns, sizes, self.canvas_transform_held(ctx))
    }

    /// Whether a canvas turn or resize key is down now, without dispatching: the canvas reads it
    /// on frames where the transform keys themselves cannot run (no focus, another tool), so a
    /// key let go there is still seen to be let go (#613).
    pub fn canvas_transform_held(&self, ctx: &egui::Context) -> bool {
        const IDS: [&str; 4] = ["canvas.turn_clockwise", "canvas.turn_anticlockwise", "canvas.size_up", "canvas.size_down"];
        // Plus is typed as Shift and =, which egui may report as either key.
        IDS.iter().filter_map(|id| self.trigger(id)).any(|t| {
            let key = t.chord.key.to_egui();
            ctx.input(|i| i.key_down(key) || (key == egui::Key::Plus && i.key_down(egui::Key::Equals)))
        })
    }

    /// The chord bound to `command` as menus and tooltips show it: as this platform writes it
    /// (`⇧⌘S` on macOS) when the fonts installed on `ctx` have every glyph of it, else in
    /// [`words`](Self::chord_words). Our fonts lack macOS's modifier glyphs until craft-fonts
    /// provides them, and a missing glyph is drawn as a box; with them, the symbols come back.
    pub fn chord(&self, ctx: &egui::Context, command: &str) -> Option<String> {
        Some(self.shown(ctx, self.trigger(command)?))
    }

    /// How `chord`, a key the canvas reads itself, is shown and how it is said, as [`chord`](Self::chord) and
    /// [`chord_words`](Self::chord_words) do for a command's.
    pub fn written(&self, ctx: &egui::Context, chord: &str) -> Option<(String, String)> {
        let trigger = Binding::parse(chord).ok()?.trigger;
        Some((self.shown(ctx, trigger), words(trigger, self.keymap.platform())))
    }

    fn shown(&self, ctx: &egui::Context, trigger: Trigger) -> String {
        let shown = trigger.display(self.keymap.platform());
        let font = ctx.global_style().text_styles.get(&egui::TextStyle::Button).cloned().unwrap_or_default();
        if ctx.fonts_mut(|f| f.has_glyphs(&font, &shown)) { shown } else { words(trigger, self.keymap.platform()) }
    }

    /// The chord bound to `command` in words (`Cmd+Shift+S` on macOS, `Ctrl+Shift+S` elsewhere):
    /// what a screen reader reads and a sentence says.
    pub fn chord_words(&self, command: &str) -> Option<String> {
        self.trigger(command).map(|t| words(t, self.keymap.platform()))
    }

    /// `response` with `command`'s chord as its tooltip, read in words as its accessible
    /// description.
    pub fn hint(&self, response: egui::Response, command: &str) -> egui::Response {
        let (Some(shown), Some(said)) = (self.chord(&response.ctx, command), self.chord_words(command)) else { return response };
        response.ctx.accesskit_node_builder(response.id, |n| n.set_description(said));
        response.on_hover_text(shown)
    }

    /// The same with what the command would do now, `said`, before its chord: a line of its own on hover.
    pub fn hint_of(&self, response: egui::Response, command: &str, said: Option<&str>) -> egui::Response {
        let Some(said) = said else { return self.hint(response, command) };
        let of = |chord: Option<String>, between: &str| std::iter::once(said.to_owned()).chain(chord).collect::<Vec<_>>().join(between);
        let words = of(self.chord_words(command), ". ");
        response.ctx.accesskit_node_builder(response.id, |n| n.set_description(words));
        let shown = of(self.chord(&response.ctx, command), "\n");
        response.on_hover_text(shown)
    }

    /// A button for `command` with its chord at its end (a menu entry, an action in Properties):
    /// named by its text alone, so it is not read as "Delete Delete", the chord in words as its
    /// accessible description.
    pub fn button(&self, ui: &mut egui::Ui, enabled: bool, text: egui::RichText, command: &str) -> egui::Response {
        let shown = self.chord(ui.ctx(), command).unwrap_or_default();
        let label = text.text().to_owned();
        let r = ui.add_enabled(enabled, egui::Button::new(text).shortcut_text(shown));
        let said = self.chord_words(command);
        ui.ctx().accesskit_node_builder(r.id, |n| {
            n.set_label(label);
            if let Some(said) = said {
                n.set_description(said);
            }
        });
        r
    }

    fn trigger(&self, command: &str) -> Option<Trigger> {
        self.keymap.bindings(&command.into()).into_iter().next().map(|b| b.trigger)
    }
}

/// `trigger` in words: off macOS as the platform writes it; on macOS its modifiers named (Cmd,
/// Ctrl, Option, Shift) and its key by the name on a Mac's keycap (`Forward Delete`, not `⌦`).
fn words(trigger: Trigger, platform: Platform) -> String {
    if !platform.is_mac() {
        return trigger.display(platform);
    }
    let Chord { mods, key } = trigger.chord;
    let named = [(mods.cmd, "Cmd+"), (mods.ctrl, "Ctrl+"), (mods.alt, "Option+"), (mods.shift, "Shift+")];
    let mut one: String = named.iter().filter(|m| m.0).map(|m| m.1).collect();
    // A Mac names some keys otherwise (its Delete is Backspace); for the rest, a plain chord as
    // Windows writes it is the key's name alone.
    let mac = match key {
        Key::Delete => Some("Forward Delete"),
        Key::Backspace => Some("Delete"),
        Key::Enter => Some("Return"),
        Key::Escape => Some("Esc"),
        Key::Up => Some("Up Arrow"),
        Key::Down => Some("Down Arrow"),
        Key::Left => Some("Left Arrow"),
        Key::Right => Some("Right Arrow"),
        _ => None,
    };
    one.push_str(&mac.map_or_else(|| Chord::plain(key).display(Platform::Windows), str::to_owned));
    if trigger.double { format!("{one} {one}") } else { one }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    /// A page keeps the editor's chords from the browser, but not the clipboard's, what types, or what is the browser's alone.
    #[test]
    fn a_page_keeps_the_editors_chords_from_its_browser_and_leaves_it_the_rest() {
        use egui::{Key, Modifiers};
        let keys = Keys::new(Platform::Linux);
        let held = |key, modifiers, typing| keys.held_from_browser(&press(key, modifiers), typing);
        let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
        for (key, modifiers) in [(Key::D, ctrl), (Key::K, ctrl), (Key::F1, Modifiers::NONE), (Key::F10, Modifiers::SHIFT)] {
            assert!(held(key, modifiers, false) && held(key, modifiers, true), "{key:?}");
        }
        assert!(held(Key::Num1, Modifiers::ALT, false) && !held(Key::Num1, Modifiers::ALT, true), "it may type");
        for (key, modifiers) in [(Key::C, ctrl), (Key::V, ctrl), (Key::X, ctrl), (Key::R, ctrl), (Key::F5, Modifiers::NONE), (Key::B, Modifiers::NONE)] {
            assert!(!held(key, modifiers, false), "{key:?}");
        }
    }

    /// The keys are the browser's system's, which the program was not built for.
    #[test]
    fn keys_follow_the_system_of_the_page() {
        let ctx = egui::Context::default();
        ctx.set_os(egui::os::OperatingSystem::Mac);
        let mut keys = Keys::new(Platform::Linux);
        keys.follow_system(&ctx);
        assert_eq!(keys.chord_words("file.save").as_deref(), Some("Cmd+S"));
    }

    /// The text `chord` and `chord_words` give for every binding, on every platform, has a glyph
    /// for each character in the fonts the editor installs (egui's, none of its own yet): macOS's
    /// `⌘` and its kin, which they lack, come out in words.
    #[test]
    fn every_chord_text_on_every_platform_is_drawable_with_the_installed_fonts() {
        let ctx = egui::Context::default();
        // One pass loads the fonts; its font atlas is not painted here.
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        let font = ctx.global_style().text_styles[&egui::TextStyle::Button].clone();
        for platform in [Platform::Mac, Platform::Windows, Platform::Linux] {
            let keys = Keys::new(platform);
            for (id, _, _) in CATALOG {
                for text in [keys.chord(&ctx, id), keys.chord_words(id)].into_iter().flatten() {
                    let missing: Vec<char> = text.chars().filter(|c| !ctx.fonts_mut(|f| f.has_glyph(&font, *c))).collect();
                    assert!(missing.is_empty(), "{id} on {platform:?}: {text:?} has no glyph for {missing:?}");
                }
            }
        }
    }
}
