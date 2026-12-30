//! The graphics device lost under the window (#323): what the driver takes when it is reset or updated, when the computer
//! sleeps, or when a graphics card goes away.
//!
//! egui-wgpu draws with the one device it opened and has no way to take another, and it panics when it is to draw with
//! one that is gone. So the window is let go and opened again by the program that runs it (the desktop app), with this same
//! editor and this same [`egui::Context`]: the map, its history, the view, the tool and what is typed are where they were.
//!
//! - From the loss until the window has closed, the editor's frames go on and are shown to nobody ([`hold_frames`]).
//! - The old device is let go before the next is asked for ([`Editor::graphics_gone`], [`hold_frames`] with `None`), and what
//!   was made with it is made again ([`Editor::graphics_changed`]).
//! - The pen, the buttons and the keys held down are let go ([`let_go`]): the new window never hears of their release.

use egui::{Context, Event, FullOutput, Modifiers, PointerButton, RawInput};
pub use fantasymapcraft_gpu::{AdapterChoice, Gpu, Recovery};

use crate::app::Editor;
use crate::canvas::gpu::GpuHost;
use crate::i18n::{tr, trf};

/// The last to see a frame before it is drawn: nothing is left in one that the device `0` is no longer there for.
#[derive(Default)]
struct HeldFrames(Option<Gpu>);

impl egui::Plugin for HeldFrames {
    fn debug_name(&self) -> &'static str {
        "frames of a lost graphics device"
    }

    fn output_hook(&mut self, _ctx: &Context, output: &mut FullOutput) {
        let Some(gpu) = &self.0 else { return };
        gpu.health().probe(gpu.device());
        if gpu.health().device_lost() {
            output.shapes.clear();
        }
    }
}

/// From now on, no frame of `ctx` is handed on to be drawn once `gpu` is lost; with `None`, every one is.
pub fn hold_frames(ctx: &Context, gpu: Option<Gpu>) {
    ctx.add_plugin(HeldFrames::default());
    ctx.with_plugin(|held: &mut HeldFrames| held.0 = gpu);
}

/// Before what `raw` tells of: the buttons `ctx` has down are let go where the pointer was last, so a stroke ends there and
/// is kept, and the window lost the keyboard, so no key stays down.
pub fn let_go(ctx: &Context, raw: &mut RawInput) {
    const BUTTONS: [PointerButton; 5] = [PointerButton::Primary, PointerButton::Secondary, PointerButton::Middle, PointerButton::Extra1, PointerButton::Extra2];
    let released = ctx.input(|i| {
        let pos = i.pointer.latest_pos().or(i.pointer.interact_pos()).unwrap_or_default();
        let down = BUTTONS.into_iter().filter(|b| i.pointer.button_down(*b));
        down.map(|button| Event::PointerButton { pos, button, pressed: false, modifiers: Modifiers::NONE }).collect::<Vec<_>>()
    });
    raw.events.splice(0..0, released.into_iter().chain([Event::PointerGone, Event::WindowFocused(false)]));
}

/// What becomes of the map when no window comes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoWindow {
    /// No map was open.
    NoMap,
    /// Every edit is in its recovery folder.
    Kept,
    /// It has no recovery folder: what was not saved is lost.
    NotKept,
}

impl NoWindow {
    const ALL: [NoWindow; 3] = [NoWindow::NoMap, NoWindow::Kept, NoWindow::NotKept];

    /// Its name in the note the next start finds.
    pub fn id(self) -> &'static str {
        match self {
            NoWindow::NoMap => "no-map",
            NoWindow::Kept => "kept",
            NoWindow::NotKept => "not-kept",
        }
    }

    pub fn of(id: &str) -> Option<NoWindow> {
        Self::ALL.into_iter().find(|w| w.id() == id)
    }

    /// Said as the program ends.
    pub fn as_it_ends(self) -> &'static str {
        match self {
            NoWindow::NoMap => tr("FantasyMapCraft has ended, because the graphics device was lost and did not come back."),
            NoWindow::Kept => tr(
                "FantasyMapCraft has ended, because the graphics device was lost and did not come back. Your map is kept: start the program again and choose Recover.",
            ),
            NoWindow::NotKept => tr(
                "FantasyMapCraft has ended, because the graphics device was lost and did not come back. What you had not saved is lost: the map had no recovery folder.",
            ),
        }
    }

    /// Said at the next start.
    fn afterwards(self) -> &'static str {
        match self {
            NoWindow::NoMap => tr("The last session ended because the graphics device did not come back."),
            NoWindow::Kept => tr("The last session ended because the graphics device did not come back. Your map was kept."),
            NoWindow::NotKept => tr("The last session ended because the graphics device did not come back. What was not saved is lost."),
        }
    }
}

impl Editor {
    /// What becomes of the map if no window comes back now.
    pub fn if_no_window_comes(&self) -> NoWindow {
        match self.session().map() {
            None => NoWindow::NoMap,
            Some(_) if self.recovery_keeps() => NoWindow::Kept,
            Some(_) => NoWindow::NotKept,
        }
    }

    /// The last session ended without its window, as it noted: said once the map this one opens is open, with what was said of that.
    pub fn last_ended_without_window(&mut self, map: NoWindow) {
        self.last_end = Some(map.afterwards());
    }

    /// The window has ended with its device lost, and no frame comes before [`Editor::graphics_changed`]: the device and all that was made with it
    /// are let go, so that nothing here holds them when the next one is asked for.
    pub fn graphics_gone(&mut self) {
        self.had_card |= self.host.gpu.take().is_some_and(|host| !host.gpu.caps().is_software());
        self.canvas.graphics_changed();
    }

    /// The window was opened again after its device was lost, on `ctx` as before and with `gpu` (`None`: without one): what
    /// was made with the old device is let go, to be made again as it is needed, and the user is told.
    pub fn graphics_changed(&mut self, ctx: &Context, gpu: Option<GpuHost>) {
        self.graphics_gone();
        let had_card = std::mem::take(&mut self.had_card);
        let started = gpu.as_ref().is_some_and(|g| !g.gpu.caps().is_software() || !had_card);
        self.host.gpu = gpu;
        self.look_pictures = Default::default();
        self.corner_pictures = Default::default();
        self.kind_pictures = Default::default();
        self.library.forget_pictures();
        self.packages_window.forget_pictures();
        // The new window is told its title.
        self.window_title.clear();
        self.picture.forget_picture();
        // The icons, which egui keeps.
        ctx.forget_all_images();
        // The letters are egui's own texture. Asked to draw them otherwise than now (here: as before), it draws them all anew,
        // and hands the whole of them to the new window.
        ctx.set_glyph_rasterizers(Vec::new());
        self.restart_in_the_next_window(ctx);
        self.graphics_told = Some(if started {
            tr("The graphics device was lost and has been started again. Nothing on the map was lost.")
        } else {
            tr("The graphics device was lost, so the map is now drawn without it, which can be slower. Nothing on the map was lost.")
        });
    }

    /// No window can be opened again: closes the map as it is, its file untouched and every edit in its recovery folder. What is
    /// to be said of it.
    pub fn leave_without_window(&mut self) -> String {
        self.leave_updating();
        if self.session().map().is_none() {
            return tr("The graphics device was lost, and no window could be opened again.").to_owned();
        }
        self.quit_keeping_recovery(tr("the graphics device was lost, and no window could be opened again"));
        let said = self.said().unwrap_or_default().to_owned();
        if self.is_closed() { said } else { trf("The graphics device was lost, and no window could be opened again. {said}", &[("said", &said)]) }
    }
}
