//! The window, opened again with the same editor when its graphics device is lost (#323; what the editor does about it is
//! `ui-egui`'s `lost`).
//!
//! eframe opens a window with one device and cannot give it another, so the window ends and [`run`] opens the next one: on the
//! graphics card again, after losses close together ([`Recovery`]) with a software device, and where wgpu opens no window with
//! OpenGL. While none can be opened (a driver being replaced) it is tried for [`PATIENCE`]; then the map is closed as it is,
//! its file untouched, its edits kept for the next start, and that is said. A try that never returns is ended from outside of it
//! ([`crate::deadline`]).
//!
//! **A loss while a frame is drawn.** egui-wgpu panics when the device goes between the end of the editor's frame and its own
//! uploads (`egui_wgpu::Renderer::update_buffers`). The editor is no part of that, so that one panic, known by its words, is caught
//! here and the window opened again as after any loss; any other, one from work on the editor or one without a loss ends the program as
//! ever ([`Kept::goes_on`]). On Linux
//! winit's event loop does not hear of a panic that went through it, and gives the next window it is asked for the last one's
//! end instead ([`Kept::unwound`]), so that one is asked for twice; should the loop only wait, the recovery's deadline ends the
//! program ([`crate::deadline`]).

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup};
use egui::{Pos2, Vec2, ViewportBuilder, ViewportCommand};
use fantasymapcraft_base::Clock as _;
use fantasymapcraft_platform::SystemClock;
use fantasymapcraft_ui_egui::Editor;
use fantasymapcraft_ui_egui::canvas::gpu::GpuHost;
use fantasymapcraft_ui_egui::lost::{Gpu, NoWindow, Recovery, hold_frames, let_go};

use crate::deadline::{Recoveries, awake_for};
use crate::drill::Drill;
use crate::note::Note;

/// How long a window that cannot be opened is tried again, and how long is waited between.
const PATIENCE: Duration = Duration::from_secs(30);
const PAUSE: Duration = Duration::from_secs(1);
/// How long a recovery may take in all, the last try with it, before the program is ended from outside of it.
const LIMIT: Duration = Duration::from_secs(45);
/// More windows than [`MOST`] ended so within [`WHILE`] are no use to anybody.
const MOST: usize = 8;
const WHILE: Duration = Duration::from_secs(60);

/// How the panic begins that `egui_wgpu::Renderer::update_buffers` ends a frame with when the device is gone.
const NO_ROOM_TO_DRAW: &str = "Failed to create staging buffer for ";

/// What a window is drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum With {
    /// wgpu, on the adapter it chooses.
    Card,
    /// wgpu, on an adapter that is the processor.
    Software,
    OpenGl,
}

/// How a window ended, or that it did not open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ended {
    /// It was open, and its device was lost (or eframe ended it by an error).
    Lost,
    NotOpened,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    Open(With),
    /// The same, after a pause.
    Wait(With),
    GiveUp,
}

/// Which window to open after the last one.
#[derive(Debug, Default)]
struct Windows {
    recovery: Recovery,
    lost: VecDeque<Duration>,
    /// Since when none could be opened.
    none_since: Option<Duration>,
}

impl Windows {
    /// After `last` ended so at `now`.
    fn after(&mut self, last: With, ended: Ended, now: Duration) -> Next {
        if ended == Ended::Lost {
            self.none_since = None;
            self.lost.push_back(now);
            while self.lost.front().is_some_and(|first| now.saturating_sub(*first) > WHILE) {
                self.lost.pop_front();
            }
            if self.lost.len() > MOST {
                return Next::GiveUp;
            }
            self.recovery.lost(now);
            return Next::Open(self.wgpu());
        }
        let since = *self.none_since.get_or_insert(now);
        match last {
            With::Card | With::Software => Next::Open(With::OpenGl),
            With::OpenGl if now.saturating_sub(since) >= PATIENCE => Next::GiveUp,
            With::OpenGl => Next::Wait(self.wgpu()),
        }
    }

    fn wgpu(&self) -> With {
        if self.recovery.software() { With::Software } else { With::Card }
    }
}

/// Where the window is and how large, for the next one: in points, as egui has them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Place {
    /// As it is neither maximised nor on the whole screen.
    size: Option<Vec2>,
    at: Option<Pos2>,
    maximised: bool,
    whole_screen: bool,
}

impl Place {
    fn note(&mut self, ctx: &egui::Context) {
        ctx.input(|i| {
            let v = i.viewport();
            (self.maximised, self.whole_screen) = (v.maximized == Some(true), v.fullscreen == Some(true));
            if !self.maximised && !self.whole_screen && v.minimized != Some(true) {
                self.size = Some(v.inner_rect.map_or(i.viewport_rect().size(), |r| r.size()));
                self.at = v.outer_rect.map(|r| r.min);
            }
        });
    }

    fn of(self, mut window: ViewportBuilder) -> ViewportBuilder {
        if let Some(size) = self.size {
            window = window.with_inner_size(size);
        }
        if let Some(at) = self.at {
            window = window.with_position(at);
        }
        // Said only where it is so: a window told "not maximised" is another thing to some window managers.
        if self.maximised {
            window = window.with_maximized(true);
        }
        if self.whole_screen {
            window = window.with_fullscreen(true);
        }
        window
    }
}

/// What outlives a window.
#[derive(Default)]
struct Kept {
    editor: RefCell<Option<Editor>>,
    ctx: RefCell<Option<egui::Context>>,
    /// The window's device, where it has one of wgpu's.
    gpu: RefCell<Option<Gpu>>,
    place: Cell<Place>,
    /// Something is at work that may change the editor ([`Kept::at_work`]): what panics now may have left it half changed.
    at_work: Cell<bool>,
    /// The last window ended by a panic, and none has been asked for since.
    unwound: Cell<bool>,
    recoveries: Recoveries,
    /// What the next start finds, should this program end before its window is back.
    note: RefCell<Option<Note>>,
    drill: RefCell<Drill>,
}

impl Kept {
    /// Whatever may change the editor is done in here. A panic out of it leaves the mark, and the program ends by it.
    fn at_work<R>(&self, work: impl FnOnce() -> R) -> R {
        self.at_work.set(true);
        let done = work();
        self.at_work.set(false);
        done
    }

    /// Whether the window may be opened again after `panic`: egui-wgpu's own words for a device that went while it drew, from outside
    /// anything that changes the editor, and the device is lost. Any other panic ends the program.
    fn goes_on(&self, panic: &(dyn Any + Send)) -> bool {
        panic.downcast_ref::<String>().is_some_and(|said| said.starts_with(NO_ROOM_TO_DRAW)) && !self.at_work.get() && self.lost()
    }

    /// The window of `editor` is lost, or was: from now on one has to come back within [`LIMIT`], whatever keeps it.
    fn recover(&self, editor: Option<&Editor>) {
        if self.recoveries.under_way() {
            return;
        }
        let map = editor.map_or(NoWindow::NoMap, Editor::if_no_window_comes);
        *self.note.borrow_mut() = crate::data_folder().and_then(|data| Note::write(&data, map));
        // The words now: the thread that says them does not know the user's language.
        let words = map.as_it_ends();
        self.recoveries.watch(|| awake_for(LIMIT), move || end(words));
    }

    /// A window is open again.
    fn recovered(&self) {
        self.recoveries.over();
        if let Some(note) = self.note.borrow_mut().take() {
            note.take_back();
        }
    }

    /// The last window's device goes, and all that was made with it, before another is asked for, however that window ended: two at work at
    /// once ended a test program on Windows (#53). It may wait for its driver, so a recovery is under way by now ([`Kept::recover`]).
    fn let_device_go(&self) {
        *self.gpu.borrow_mut() = None;
        let ctx = self.ctx.borrow().clone();
        if let Some(ctx) = ctx {
            hold_frames(&ctx, None);
            self.drill.borrow().after(&ctx, None);
        }
        // Last, with none of egui's locks held: the end of a device may ask for a frame.
        if let Some(editor) = self.editor.borrow_mut().as_mut() {
            self.at_work(|| editor.graphics_gone());
        }
    }

    /// Whether the window's device is lost, asked of it.
    fn lost(&self) -> bool {
        self.gpu.borrow().as_ref().is_some_and(|gpu| {
            gpu.health().probe(gpu.device());
            gpu.health().device_lost()
        })
    }
}

struct App {
    kept: Rc<Kept>,
    /// The window was opened again, and has drawn no frame.
    fresh: bool,
    /// How many frames this window was asked for with a device that is there. Each but the last was drawn and handed to the screen.
    frames: u32,
}

/// So many of them, and the program has shown that it works ([`crate::updates::first_pictures`]).
const PICTURES: u32 = 10;

impl eframe::App for App {
    /// Before every frame, and while the window is hidden and has none: it is open, so whatever recovery it came of is over.
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.kept.recoveries.under_way() && !self.kept.lost() {
            self.kept.recovered();
        }
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if std::mem::take(&mut self.fresh) {
            let_go(ctx, raw);
            // The new window's frame follows the theme too, which egui thinks it has told.
            let theme = match ctx.options(|o| o.theme_preference) {
                egui::ThemePreference::Dark => egui::SystemTheme::Dark,
                egui::ThemePreference::Light => egui::SystemTheme::Light,
                egui::ThemePreference::System => egui::SystemTheme::SystemDefault,
            };
            ctx.send_viewport_cmd(ViewportCommand::SetTheme(theme));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.kept.drill.borrow_mut().frame(&ctx, self.kept.gpu.borrow().as_ref());
        let mut place = self.kept.place.get();
        place.note(&ctx);
        self.kept.place.set(place);
        let mut editor = self.kept.editor.borrow_mut();
        let Some(editor) = editor.as_mut() else { return };
        let lost = self.kept.lost();
        self.kept.at_work(|| {
            close_barrier(&ctx, editor, lost);
            // Shown to nobody once the device is lost, but what was typed and drawn meanwhile is kept.
            editor.ui(ui);
        });
        if !lost && self.frames < PICTURES {
            self.frames += 1;
            if self.frames == PICTURES {
                crate::updates::first_pictures();
            }
        }
        if lost || self.kept.lost() {
            // From here on: letting go of what the device made may already wait for its driver.
            self.kept.recover(Some(editor));
            ctx.send_viewport_cmd(ViewportCommand::Close);
            ctx.request_repaint();
        }
    }
}

/// The close barrier: the editor closes the map (asking first when it has no file); the window stays until it has. One that closes
/// for its `lost` device asks nothing and ends nothing: another opens.
fn close_barrier(ctx: &egui::Context, editor: &mut Editor, lost: bool) {
    if !lost && ctx.input(|i| i.viewport().close_requested()) && !editor.request_quit() {
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
    }
}

/// eframe's configuration of wgpu for a window drawn `with` it.
fn wgpu_for(with: With, surface: eframe::egui_wgpu::SurfaceConfig) -> WgpuConfiguration {
    let mut wgpu = WgpuConfiguration { surface, ..Default::default() };
    if with == With::Software
        && let WgpuSetup::CreateNew(new) = &mut wgpu.wgpu_setup
    {
        new.native_adapter_selector = Some(Arc::new(|all, surface| {
            let fits =
                |a: &&eframe::wgpu::Adapter| a.get_info().device_type == eframe::wgpu::DeviceType::Cpu && surface.is_none_or(|s| a.is_surface_supported(s));
            all.iter().find(fits).cloned().ok_or_else(|| "there is no software graphics device".to_owned())
        }));
    }
    wgpu
}

/// Makes the editor for the first window, on its device where it has one of wgpu's.
type Make<'a> = dyn FnMut(&eframe::CreationContext<'_>, Option<GpuHost>) -> Result<Editor, String> + 'a;

/// Opens one window and runs it to its end; whether it was ever open.
fn open(with: With, kept: &Rc<Kept>, make: &mut Make<'_>) -> (bool, eframe::Result) {
    crate::TOLD.new_window();
    kept.let_device_go();
    let refused = kept.drill.borrow().refuses(with);
    if let Some(why) = refused {
        return (false, Err(eframe::Error::AppCreation(why.into())));
    }
    let opened = Rc::new(Cell::new(false));
    let (renderer, surface) = (if with == With::OpenGl { eframe::Renderer::Glow } else { eframe::Renderer::Wgpu }, crate::surface());
    let options = eframe::NativeOptions {
        renderer,
        wgpu_options: wgpu_for(with, surface),
        viewport: kept.place.get().of(crate::window()),
        #[cfg(target_os = "macos")]
        event_loop_builder: Some(Box::new(|builder| {
            use egui_winit::winit::platform::macos::EventLoopBuilderExtMacOS as _;
            // The native menu's Cmd-Q and Dock Quit must ask the same question as the red close button.
            builder.with_close_requested_on_terminate(true);
        })),
        ..Default::default()
    };
    let (kept, open) = (Rc::clone(kept), Rc::clone(&opened));
    let context = kept.ctx.borrow().clone();
    let ran = eframe::run_native_ext(
        "FantasyMapCraft",
        options,
        context,
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            let wake = ctx.clone();
            let gpu = cc.wgpu_render_state.as_ref().map(|state| GpuHost::watched(state, move || wake.request_repaint()));
            let device = gpu.as_ref().map(|g| g.gpu.clone());
            hold_frames(&ctx, device.clone());
            kept.drill.borrow().after(&ctx, device.clone());
            *kept.gpu.borrow_mut() = device;
            let again = kept.editor.borrow().is_some();
            if again {
                kept.at_work(|| {
                    if let Some(editor) = kept.editor.borrow_mut().as_mut() {
                        editor.graphics_changed(&ctx, gpu);
                        crate::follow(editor, cc);
                    }
                });
            } else {
                let editor = kept.at_work(|| make(cc, gpu))?;
                *kept.editor.borrow_mut() = Some(editor);
                *kept.ctx.borrow_mut() = Some(ctx);
            }
            open.set(true);
            kept.unwound.set(false);
            Ok(Box::new(App { kept, fresh: again, frames: 0 }))
        }),
    );
    (opened.get(), ran)
}

/// Why there is no window, or none any more.
pub struct Stopped {
    pub why: String,
    /// There was one: whoever worked in it is to see why it is gone.
    pub had_window: bool,
}

/// Ends the program, whatever its window's thread hangs in, and leaves it to a program of its own to say so: a dialog on macOS belongs to that
/// thread, and one of ours would keep the maps' folders from the next start until it is read.
fn end(words: &'static str) -> ! {
    eprintln!("{words}");
    if let Err(e) = std::process::Command::new(crate::this_program()).args([crate::TELL, words]).spawn() {
        eprintln!("Nobody could be told: {e}");
    }
    std::process::exit(101)
}

/// Runs the window, and the next one after a device lost, until the user closes it. `make` makes the editor when the first
/// opens.
pub fn run(mut make: impl FnMut(&eframe::CreationContext<'_>, Option<GpuHost>) -> Result<Editor, String>) -> Result<(), Stopped> {
    let (kept, clock) = (Rc::new(Kept::default()), SystemClock::new());
    let mut windows = Windows::default();
    let mut with = With::Card;
    loop {
        let ran = catch_unwind(AssertUnwindSafe(|| open(with, &kept, &mut make)));
        let (opened, ran) = match ran {
            Ok(ran) => ran,
            Err(panic) if kept.goes_on(panic.as_ref()) => {
                kept.unwound.set(true);
                kept.recover(kept.editor.borrow().as_ref());
                (true, Ok(()))
            }
            Err(panic) => resume_unwind(panic),
        };
        let lost = kept.lost();
        let begun = kept.editor.borrow().as_ref().map(Editor::is_closed);
        if !opened && ran.is_ok() && kept.unwound.replace(false) {
            // The deadline goes on. The end of the window before, told once more.
            continue;
        }
        let ended = match (begun, &ran) {
            // Closed by the user, whatever the device did: the real end, and no window is left, so a newer version that waited for it starts.
            (Some(true), _) => {
                kept.recovered();
                if let Some(editor) = kept.editor.borrow_mut().as_mut() {
                    editor.ends();
                }
                return Ok(());
            }
            (_, Ok(())) if opened && !lost => return Ok(()),
            // The first window: OpenGL where wgpu does not start, and no waiting.
            (None, Err(e @ eframe::Error::Wgpu(_))) if with == With::Card => {
                eprintln!("The GPU renderer (wgpu) could not start ({e}); starting with OpenGL instead.");
                with = With::OpenGl;
                continue;
            }
            // The desktop is gone, and not the device: no window comes after that. The edits are in the recovery folder.
            (None, Err(e)) | (_, Err(e @ eframe::Error::WinitEventLoop(_))) => {
                kept.recoveries.over();
                return Err(Stopped { why: format!("FantasyMapCraft stopped: {e}"), had_window: false });
            }
            (None, Ok(())) => return Ok(()),
            _ if opened => Ended::Lost,
            _ => Ended::NotOpened,
        };
        // For a window that ended in an error, or by the panic, too.
        kept.recover(kept.editor.borrow().as_ref());
        let why = ran.err().map_or_else(|| "the graphics device was lost".to_owned(), |e| e.to_string());
        // Once for each time, not for every try.
        if ended == Ended::Lost || windows.none_since.is_none() {
            eprintln!("The window ended ({with:?}: {why}); it is opened again.");
        }
        with = match windows.after(with, ended, clock.now()) {
            Next::Open(with) => with,
            Next::Wait(with) => {
                std::thread::sleep(PAUSE);
                with
            }
            Next::GiveUp => {
                kept.recoveries.over();
                // Left where it is, for the next start.
                kept.note.borrow_mut().take();
                let why = kept.editor.borrow_mut().as_mut().map(Editor::leave_without_window).unwrap_or_default();
                return Err(Stopped { why, had_window: true });
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_ui_egui::{UpdateState, Updates};

    use super::*;

    const S: Duration = Duration::from_secs(1);

    /// A device of a test's own, `wake` told as [`GpuHost::watched`] has it, and the turn it is used in: two at once ended a test program on Windows (#53). (An
    /// `RwLock`, as in `ui-egui`'s `turns`: `std::sync::Mutex` is banned here and `platform::sync::Mutex` does not exist yet.)
    fn own_gpu(wake: impl Fn() + Send + Sync + 'static) -> (std::sync::RwLockWriteGuard<'static, ()>, Gpu) {
        use fantasymapcraft_ui_egui::lost::AdapterChoice;
        static TURN: std::sync::RwLock<()> = std::sync::RwLock::new(());
        let turn = TURN.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        // `FMC_GPU_ADAPTER=any`: as the other tests that draw.
        let choice = if std::env::var("FMC_GPU_ADAPTER").as_deref() == Ok("any") { AdapterChoice::Any } else { AdapterChoice::Software };
        (turn, Gpu::headless(choice).unwrap().watched(wake))
    }

    /// An editor on the system's own files, without a folder of the app's.
    fn editor(gpu: Option<GpuHost>) -> Editor {
        Editor::new(fantasymapcraft_ui_egui::Host {
            files: Arc::new(fantasymapcraft_platform::authority::UserAuthority),
            app: None,
            clock: Arc::new(fantasymapcraft_platform::SystemWallClock),
            monotonic: Arc::new(SystemClock::new()),
            nonce: Arc::new(fantasymapcraft_platform::maps::session_nonce),
            version: "0.0.0",
            dialogs: Box::new(crate::SystemDialogs),
            memory: fantasymapcraft_engine::MemoryLimits::default(),
            gpu,
            fonts: fantasymapcraft_ui_egui::host_fonts(),
        })
        .unwrap()
    }

    /// When another window is asked for, nothing holds the lost one's device any more, whose canvas showed a map: not the program, nor the editor, nor
    /// what egui keeps of ours. What a device tells of its errors lives as long as anything made with it, so that is what is looked for.
    #[cfg(debug_assertions)]
    #[test]
    fn gpu_the_lost_device_is_gone_when_the_next_window_is_asked_for() {
        use eframe::egui_wgpu::{Renderer, RendererOptions};
        use fantasymapcraft_ui_egui::canvas::gpu::Present;
        let of_the_device = Arc::new(());
        let (held, wake) = (Arc::downgrade(&of_the_device), move || drop(Arc::clone(&of_the_device)));
        let (_turn, gpu) = own_gpu(wake);
        let format = eframe::wgpu::TextureFormat::Rgba8Unorm;
        let renderer = Arc::new(egui::mutex::RwLock::new(Renderer::new(gpu.device(), format, RendererOptions::default())));
        let mut editor = editor(Some(GpuHost { gpu: gpu.clone(), present: Some(Present { renderer, format }) }));
        let ctx = egui::Context::default();
        editor.start_map(fantasymapcraft_ui_egui::StartRecipe { land: fantasymapcraft_ui_egui::StartLand::Empty, ..editor.screen_recipe() });
        let clock = SystemClock::new();
        while editor.canvas_picture_complete().is_none() {
            assert!(clock.now() < S * 60, "no picture: {:?}, {:?}", editor.canvas_route(), editor.said());
            ctx.run_ui(egui::RawInput::default(), |ui| editor.ui(ui)).textures_delta.clear();
            std::thread::sleep(S / 1000);
        }
        let map = editor.session().map().unwrap().semantic_hash();
        let kept = Rc::new(Kept {
            editor: RefCell::new(Some(editor)),
            ctx: RefCell::new(Some(ctx.clone())),
            gpu: RefCell::new(Some(gpu.clone())),
            drill: RefCell::new(Drill::that_opens_nothing()),
            ..Kept::default()
        });
        hold_frames(&ctx, Some(gpu.clone()));
        kept.drill.borrow().after(&ctx, Some(gpu.clone()));
        gpu.device().destroy();
        drop(gpu);
        assert!(held.upgrade().is_some());

        let (opened, ran) = open(With::Card, &kept, &mut |_, _| Err("there is an editor".to_owned()));
        assert!(!opened && ran.is_err());
        assert!(held.upgrade().is_none(), "something holds the lost device");
        assert_eq!(kept.editor.borrow().as_ref().unwrap().session().map().unwrap().semantic_hash(), map);
    }

    /// The panic is made by egui-wgpu itself, drawing with a device that is gone: were its words others in a newer version, the window would not
    /// be opened again.
    #[test]
    fn gpu_only_the_panic_of_the_drawing_on_a_lost_device_is_gone_on_from() {
        use eframe::egui_wgpu::{Renderer, RendererOptions, ScreenDescriptor};
        let (_turn, gpu) = own_gpu(|| {});
        let (device, queue) = (gpu.device().clone(), gpu.queue().clone());
        let mut drawing = Renderer::new(&device, eframe::wgpu::TextureFormat::Rgba8Unorm, RendererOptions::default());
        let shape = egui::epaint::Mesh { indices: vec![0, 1, 2], vertices: vec![egui::epaint::Vertex::default(); 3], ..Default::default() };
        let shapes = [egui::ClippedPrimitive { clip_rect: egui::Rect::EVERYTHING, primitive: egui::epaint::Primitive::Mesh(shape) }];
        let mut draw = || {
            let mut encoder = device.create_command_encoder(&Default::default());
            drawing.update_buffers(&device, &queue, &mut encoder, &shapes, &ScreenDescriptor { size_in_pixels: [8, 8], pixels_per_point: 1.0 });
            queue.submit([encoder.finish()]);
        };
        draw();
        let kept = Kept { gpu: RefCell::new(Some(gpu)), ..Kept::default() };
        let words = || Box::new(format!("{NO_ROOM_TO_DRAW}index data")) as Box<dyn Any + Send>;
        assert!(!kept.goes_on(words().as_ref()), "the device is there");

        device.destroy();
        let panic = catch_unwind(AssertUnwindSafe(draw)).expect_err("egui-wgpu draws with a lost device now: the program need catch nothing");
        // wgpu tells of the loss once the device has done what it was at.
        assert!((0..60_000).any(|_| {
            std::thread::sleep(Duration::from_millis(1));
            kept.lost()
        }));
        assert!(kept.goes_on(panic.as_ref()));
        assert!(!kept.goes_on(&"called `Option::unwrap()` on a `None` value".to_owned()), "a panic of ours beside the loss");
        // Work on the editor that ended in a panic: what it left is not gone on with, whatever the words.
        let broken = catch_unwind(AssertUnwindSafe(|| kept.at_work(|| resume_unwind(words())))).expect_err("a panic");
        assert!(!kept.goes_on(broken.as_ref()));
    }

    #[test]
    fn the_card_is_tried_again_until_it_is_lost_again_and_again() {
        let mut w = Windows::default();
        assert_eq!(w.after(With::Card, Ended::Lost, S), Next::Open(With::Card));
        assert_eq!(w.after(With::Card, Ended::Lost, S * 2), Next::Open(With::Card));
        assert_eq!(w.after(With::Card, Ended::Lost, S * 3), Next::Open(With::Software));
        assert_eq!(w.after(With::Software, Ended::NotOpened, S * 4), Next::Open(With::OpenGl));
        // Far apart they are nobody's fault.
        let mut w = Windows::default();
        assert!((1..30).all(|day| w.after(With::Card, Ended::Lost, S * 86_400 * day) == Next::Open(With::Card)));
    }

    #[test]
    fn a_window_that_does_not_open_is_waited_for_and_then_given_up() {
        let mut w = Windows::default();
        let (mut now, mut with, mut waited) = (S, With::Card, 0);
        assert_eq!(w.after(with, Ended::Lost, now), Next::Open(With::Card));
        loop {
            match w.after(with, Ended::NotOpened, now) {
                Next::Open(next) => with = next,
                Next::Wait(next) => (with, now, waited) = (next, now + PAUSE, waited + 1),
                Next::GiveUp => break,
            }
            assert!(now < PATIENCE * 2, "never given up");
        }
        assert!(waited > 1 && with == With::OpenGl);
        // One that opened after all counts anew.
        let mut w = Windows::default();
        w.after(With::OpenGl, Ended::NotOpened, S);
        assert_eq!(w.after(With::Card, Ended::Lost, PATIENCE), Next::Open(With::Card));
        assert_eq!(w.after(With::OpenGl, Ended::NotOpened, PATIENCE * 2), Next::Wait(With::Card));
    }

    #[test]
    fn windows_that_end_as_soon_as_they_open_come_to_an_end() {
        let mut w = Windows::default();
        assert!((1..100).any(|n| w.after(With::Software, Ended::Lost, S * n / 10) == Next::GiveUp));
    }

    /// What an editor's updater was asked for.
    #[derive(Clone, Default)]
    struct Asked(Rc<RefCell<Vec<&'static str>>>);

    type Wake = Arc<dyn Fn() + Send + Sync>;

    impl Updates for Asked {
        fn looks_by_itself(&self) -> bool {
            false
        }
        fn kept(&self) -> fantasymapcraft_ui_egui::Kept {
            Default::default()
        }
        fn keep(&mut self, _: &mut dyn FnMut(fantasymapcraft_ui_egui::Kept) -> fantasymapcraft_ui_egui::Kept) -> bool {
            true
        }
        fn closing(&mut self, _: bool) -> bool {
            true
        }
        fn look(&mut self, _: Wake) {
            self.0.borrow_mut().push("look");
        }
        fn state(&mut self) -> UpdateState {
            UpdateState::Ready("9.0.0".to_owned())
        }
        fn found(&self) -> Option<Arc<fantasymapcraft_ui_egui::NewVersion>> {
            None
        }
        fn install(&mut self, _: Wake) {
            self.0.borrow_mut().push("install");
        }
        fn may_install(&mut self, _: bool) {}
        fn stop(&mut self) {}
        fn leave(&mut self) {}
        fn restart(&mut self, _: Option<&str>) {
            self.0.borrow_mut().push("restart");
        }
    }

    /// A frame in which the window closes: for its lost device the editor hears nothing of it, neither quits nor asks nor looks at the map's file, and
    /// whatever a newer version waits for has not come. The same close without a loss is the person's.
    #[test]
    fn a_window_that_closes_for_its_lost_device_does_not_quit() {
        let mut editor = editor(None);
        let asked = Asked::default();
        editor.set_updates(Box::new(asked.clone()));
        let frame = |editor: &mut Editor, lost: bool| {
            let ctx = egui::Context::default();
            let mut raw = egui::RawInput::default();
            raw.viewports.insert(egui::ViewportId::ROOT, egui::ViewportInfo { events: vec![egui::ViewportEvent::Close], ..Default::default() });
            ctx.run_ui(raw, |ui| close_barrier(ui.ctx(), editor, lost)).textures_delta.clear();
        };
        let said = editor.said().map(str::to_owned);
        frame(&mut editor, true);
        assert!(!editor.is_closed() && editor.said().map(str::to_owned) == said);
        frame(&mut editor, false);
        assert!(editor.is_closed());
        assert!(asked.0.borrow().is_empty(), "nothing starts while there is a window");
    }

    /// Its place on the screen is kept from before it was maximised, so it can be made smaller again to what it was.
    #[test]
    fn the_next_window_is_where_the_last_one_was() {
        let ctx = egui::Context::default();
        let at = |rect: egui::Rect, maximised: bool, place: &mut Place| {
            let mut raw = egui::RawInput::default();
            raw.viewports.insert(
                egui::ViewportId::ROOT,
                egui::ViewportInfo { inner_rect: Some(rect), outer_rect: Some(rect.expand(8.0)), maximized: Some(maximised), ..Default::default() },
            );
            ctx.run_ui(raw, |ui| place.note(ui.ctx())).textures_delta.clear();
        };
        let mut place = Place::default();
        let small = egui::Rect::from_min_size(Pos2::new(300.0, 200.0), Vec2::new(900.0, 700.0));
        at(small, false, &mut place);
        let next = place.of(ViewportBuilder::default());
        assert_eq!((next.inner_size, next.position, next.maximized), (Some(small.size()), Some(small.expand(8.0).min), None));
        at(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0)), true, &mut place);
        let next = place.of(ViewportBuilder::default());
        assert_eq!((next.inner_size, next.position, next.maximized), (Some(small.size()), Some(small.expand(8.0).min), Some(true)));
    }
}
