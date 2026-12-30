//! `fantasymapcraft`: the desktop app. The editor (`ui-egui`) in an eframe window, with the
//! system's file dialogs (rfd) opening files under the user's authority, the app-private recovery
//! folders (the same durability as the CLI: every edit saved there before it shows as done, the
//! map offered for recovery at the next start if the app dies), your maps folder beside them
//! (D161: a new map's file, with no dialog; the dialogs open there), and the close barrier when
//! the window closes.
//!
//! The dialogs are modal and run on the frame (rfd's synchronous dialogs): the window waits while
//! one is open. rfd's synchronous dialogs say only "nothing chosen"; that one could not open (a Linux
//! system without a file chooser) only its log tells, so [`Unopened`] listens there; a chosen path that is not Unicode is refused with a message. Files are
//! written in the map format, which release builds refuse while it is a draft (architecture §6.0).
//!
//! **Renderer.** The window draws with wgpu, and the canvas with it on the same device (the GPU
//! canvas, `ui-egui`'s `canvas::gpu`, given eframe's device as a `GpuHost`). When wgpu cannot start
//! (no adapter), the window starts again with OpenGL (glow) and says so; the canvas is then drawn
//! on the CPU (§5.2's fallback), and the editor's status line says so too.
//!
//! **Present mode** (decision C6, the feel rig's defaults, spike S-pen): on native Wayland `Fifo`
//! (every surface offers it, and Wayland surfaces offer only it and `Mailbox`); elsewhere (X11,
//! Windows, macOS) `AutoNoVsync`, which wgpu resolves to the lowest-latency mode the surface
//! offers (`Immediate`, then `Mailbox`, then `Fifo`), with the editor's frame cap
//! ([`FRAME_CAP_HZ`] while strokes are drawn, 60 for other work), so the window never redraws as
//! fast as the GPU allows. A frame latency of 1 either way. Both modes are offered by every
//! surface, so the configuration cannot be refused for its mode.

// A released app is its window: Windows opens no console beside it.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod again;
mod deadline;
mod downloads;
mod drill;
mod keys;
mod note;
#[cfg(target_os = "linux")]
mod signed;

use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Receiver;

use fantasymapcraft_engine::{AgentCall, AgentClient};
use fantasymapcraft_mcp::window::Window;
use fantasymapcraft_platform::authority::{AppPrivate, ConfinedAuthority, UserAuthority};
use fantasymapcraft_platform::{SystemClock, SystemWallClock};
use fantasymapcraft_ui_egui::canvas::gpu::GpuHost;
use fantasymapcraft_ui_egui::i18n::tr;
use fantasymapcraft_ui_egui::{Automation, Choice, Dialogs, Editor, ExportFormat, Host, RecoveryFolders};

mod updates;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The app's id where the desktop looks it up: the name of its `.desktop` file (`packaging/env.sh` has it too).
const APP_ID: &str = "studio.coldstream.fantasymapcraft";

const USAGE: &str = "FantasyMapCraft, the fantasy map maker.

usage: fantasymapcraft [MAP]

  MAP         a map file (.fmap) to open
  --version   the version
  --help      this text

Maps can be made and changed without a window by fantasymapcraft-cli.";

/// Followed by some words: they are shown in a dialog, and nothing else is done. For this program alone ([`again`]).
const TELL: &str = "--tell";

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    Window(Option<String>),
    /// The version that replaced this one did not start (`updates/linux/unpacked.rs`); its own script asks this and no person, so the usage does not tell it.
    PutBack,
    Say(String),
    Tell(String),
}

/// Reads the command line (without the program's name). A window holds one map, so it takes one file.
fn asked(args: impl Iterator<Item = std::ffi::OsString>) -> Result<Asked, String> {
    let mut map = None;
    let mut options = true;
    let mut args = args;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some(TELL) if options => return Ok(Asked::Tell(args.next().and_then(|words| words.into_string().ok()).unwrap_or_default())),
            Some("--") if options => options = false,
            Some("--help" | "-h") if options => return Ok(Asked::Say(USAGE.to_owned())),
            Some("--put-back") if options => return Ok(Asked::PutBack),
            Some("--version" | "-V") if options => return Ok(Asked::Say(format!("fantasymapcraft {}", fantasymapcraft_platform::about::version(VERSION)))),
            Some(o) if options && o.starts_with('-') => return Err(format!("there is no option {o}")),
            _ if map.is_some() => return Err("a window holds one map: name one file".to_owned()),
            _ => {
                let path = std::path::absolute(&arg).map_err(|e| format!("{}: {e}", arg.display()))?;
                map = Some(path.to_str().ok_or_else(|| format!("{} is not a Unicode path, which the editor cannot use yet", path.display()))?.to_owned());
            }
        }
    }
    Ok(Asked::Window(map))
}

/// The frame cap while strokes are drawn, without vsync (the feel rig's default).
const FRAME_CAP_HZ: f64 = 240.0;

/// Whether the window is on native Wayland (not X11 through XWayland): the feel rig's rule.
fn native_wayland() -> bool {
    cfg!(all(unix, not(target_os = "macos")))
        && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
        && std::env::var("WINIT_UNIX_BACKEND").as_deref() != Ok("x11")
}

/// What the window's own libraries tell nobody but the log.
///
/// - Whether a dialog could not open. On Linux rfd asks the desktop's portal and then zenity, and logs an error from this
///   module once neither is there; its answer is the same as for a dialog that was cancelled. A chooser that is there and
///   stops by itself still reads as cancelled: rfd tells nobody.
/// - Whether the system's clipboard took a text. egui-winit is handed it and only logs that the system did not ([`NOT_COPIED`]). What it logs of
///   pasting, of the text selected (PRIMARY) and of anything else is not counted.
struct Told {
    unopened: AtomicBool,
    /// The window goes by Wayland, whose clipboard is its own connection's.
    wayland: AtomicBool,
    /// The clipboard of the other systems could not be reached as the window was made: egui-winit keeps what is copied to itself then, and says
    /// nothing more.
    no_arboard: AtomicBool,
    not_copied: AtomicU64,
}

const DIALOGS_LOG: &str = "rfd::backend::xdg_desktop_portal";
const CLIPBOARD_LOG: &str = "egui_winit::clipboard";
const WINDOW_LOG: &str = "egui_winit";
/// How everything begins that egui-winit logs, by module, when a text to copy did not reach the system: all the ways out of its `copy_text_output`
/// and `Clipboard::set_text`, as read at the version the test below names. The last is said of a picture too, which this app copies none of; it counts, as the
/// two cannot be told apart.
const NOT_COPIED: [(&str, &str); 7] = [
    (WINDOW_LOG, "winit Wayland clipboard copy claim failed ("),
    (WINDOW_LOG, "winit Wayland clipboard copy claim rejected the output origin ("),
    (WINDOW_LOG, "winit Wayland clipboard origin is unavailable; copy was not claimed"),
    (WINDOW_LOG, "winit Wayland clipboard is unavailable; copy was not claimed"),
    (CLIPBOARD_LOG, "winit Wayland clipboard is unavailable; text was not stored"),
    (CLIPBOARD_LOG, "Wayland copy/cut error: "),
    (CLIPBOARD_LOG, "arboard copy/cut error: "),
];
const NO_ARBOARD: &str = "Failed to initialize arboard clipboard: ";
static TOLD: Told = Told::new();

impl Told {
    const fn new() -> Told {
        Told { unopened: AtomicBool::new(false), wayland: AtomicBool::new(false), no_arboard: AtomicBool::new(false), not_copied: AtomicU64::new(0) }
    }

    /// A window is about to be made, which has a clipboard of its own: what was said of an earlier one's is not of this.
    fn new_window(&self) {
        self.no_arboard.store(false, Ordering::Relaxed);
    }

    /// How often a text was not copied, or `None` where there is no clipboard to reach.
    fn clipboard(&self) -> Option<u64> {
        let none = self.no_arboard.load(Ordering::Relaxed) && !self.wayland.load(Ordering::Relaxed);
        (!none).then(|| self.not_copied.load(Ordering::Relaxed))
    }
}

impl log::Log for Told {
    fn enabled(&self, about: &log::Metadata<'_>) -> bool {
        match about.target() {
            DIALOGS_LOG => about.level() == log::Level::Error,
            CLIPBOARD_LOG | WINDOW_LOG => about.level() <= log::Level::Warn,
            _ => false,
        }
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let target = record.target();
        if target == DIALOGS_LOG {
            return self.unopened.store(true, Ordering::Relaxed);
        }
        let text = record.args().to_string();
        if target == CLIPBOARD_LOG && text.starts_with(NO_ARBOARD) {
            self.no_arboard.store(true, Ordering::Relaxed);
        } else if NOT_COPIED.iter().any(|(of, begins)| *of == target && text.starts_with(begins)) {
            self.not_copied.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn flush(&self) {}
}

/// The system's file dialogs.
struct SystemDialogs;

fn chosen(path: Option<std::path::PathBuf>) -> Choice {
    let unopened = TOLD.unopened.swap(false, Ordering::Relaxed);
    match path {
        None if unopened => Choice::Failed(tr("no file chooser opened. Is xdg-desktop-portal-gtk or zenity installed?").to_owned()),
        None => Choice::Cancelled,
        Some(p) => match p.to_str() {
            Some(s) => Choice::Chosen(s.to_owned()),
            None => Choice::Failed(format!("{} is not a Unicode path, which the editor cannot use yet: choose another name or folder.", p.display())),
        },
    }
}

/// A map dialog, opening in `start` (your maps folder) when the editor gives one.
fn map_dialog(start: Option<&str>) -> rfd::FileDialog {
    match start {
        Some(folder) => rfd::FileDialog::new().set_directory(folder),
        None => rfd::FileDialog::new(),
    }
}

impl Dialogs for SystemDialogs {
    fn open_map(&mut self, start: Option<&str>) -> Choice {
        chosen(map_dialog(start).add_filter("FantasyMapCraft map", &["fmap"]).pick_file())
    }

    // Saving dialogs have no filter (#785): the system's dialog may refuse a name without the
    // filter's ending ("selection does not match filter"), and the editor completes the ending
    // itself, asking before it replaces a file the completed name finds (#667).
    fn save_map(&mut self, suggested: &str, start: Option<&str>) -> Choice {
        chosen(map_dialog(start).set_file_name(suggested).save_file())
    }

    fn export_to(&mut self, _format: ExportFormat, suggested: &str) -> Choice {
        chosen(rfd::FileDialog::new().set_file_name(suggested).save_file())
    }

    fn open_package(&mut self) -> Choice {
        chosen(rfd::FileDialog::new().add_filter("FantasyMapCraft package", &["fmpack", "FMPACK"]).pick_file())
    }

    fn open_package_folder(&mut self) -> Choice {
        chosen(rfd::FileDialog::new().pick_folder())
    }

    fn open_picture(&mut self) -> Choice {
        chosen(rfd::FileDialog::new().add_filter("PNG, JPEG", &["png", "jpg", "jpeg", "PNG", "JPG", "JPEG"]).pick_file())
    }
}

/// Automation clients on this computer (`fantasymapcraft-cli mcp --connect`), each confined to the
/// folders it was started with and never let into the app's own.
#[derive(Default)]
struct Clients {
    window: Option<Window>,
}

/// The AppImage this program runs from, if it does.
fn app_image() -> Option<std::path::PathBuf> {
    std::env::var_os("APPIMAGE").map(std::path::PathBuf::from).filter(|path| path.is_file())
}

/// What starts this program again: of an AppImage the image, as its parts are gone once this program has ended.
fn this_program() -> std::path::PathBuf {
    // By the name it was started by: under that there is a whole program at every moment, also while an update puts another in its place.
    app_image().or_else(|| updates::program().map(std::path::Path::to_owned)).unwrap_or_else(|| "fantasymapcraft".into())
}

fn data_folder() -> Option<std::path::PathBuf> {
    AppPrivate::default_location().ok().map(|a| a.path().to_owned())
}

impl Automation for Clients {
    fn start(&mut self, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Receiver<AgentCall>, String> {
        let private = data_folder().ok_or("the app's data folder could not be opened")?;
        let confine = Box::new(move |reads: &[std::path::PathBuf], writes: &[std::path::PathBuf]| {
            let files = ConfinedAuthority::new(reads, writes, &[&private]).map_err(|e| e.detail().to_owned())?;
            Ok(Arc::new(files) as Arc<dyn fantasymapcraft_base::io::Authority>)
        });
        let (window, calls) = Window::open(data_folder, confine, wake)?;
        self.window = Some(window);
        Ok(calls)
    }

    fn stop(&mut self) {
        self.window = None;
    }

    fn clients(&self) -> Vec<AgentClient> {
        self.window.as_ref().map(Window::clients).unwrap_or_default()
    }

    /// The command line beside this program, as every package has them; by its name alone where it is not there. An AppImage is one file, whose
    /// parts have a place only while it runs: it starts it by a word of its own (`packaging/linux/AppRun`).
    fn program(&self) -> Vec<String> {
        if let Some(image) = app_image()
            && let Some(image) = image.to_str()
        {
            return vec![image.to_owned(), "--cli".to_owned()];
        }
        let name = format!("fantasymapcraft-cli{}", std::env::consts::EXE_SUFFIX);
        let beside = updates::program().and_then(|exe| Some(exe.parent()?.join(&name)));
        vec![beside.filter(|path| path.is_file()).and_then(|path| path.to_str().map(str::to_owned)).unwrap_or(name)]
    }
}

/// The editor's host, and why it has no data folder if it has none; `gpu` is eframe's wgpu device, `None` under OpenGL.
fn host(gpu: Option<GpuHost>) -> (Host, Option<String>) {
    let (app, none) = match AppPrivate::default_location() {
        Ok(a) => (Some(a), None),
        Err(e) => {
            eprintln!("The app's data folder could not be opened, so edits are kept in memory only: {}", e.detail());
            (None, Some(e.detail().to_owned()))
        }
    };
    let host = Host {
        files: Arc::new(UserAuthority),
        app: app.map(|a| Box::new(a) as Box<dyn RecoveryFolders>),
        clock: Arc::new(SystemWallClock),
        // Stamps brush samples (input stage A): monotonic, from the window's start.
        monotonic: Arc::new(SystemClock::new()),
        nonce: Arc::new(fantasymapcraft_platform::maps::session_nonce),
        version: VERSION,
        dialogs: Box::new(SystemDialogs),
        memory: fantasymapcraft_engine::MemoryLimits::default(),
        gpu,
        fonts: fantasymapcraft_ui_egui::host_fonts(),
    };
    (host, none)
}

/// Whether the desktop is light or dark, asked of it on Linux (its settings portal); the window library knows on the
/// others. `None` where there is nobody to ask.
fn desktop_theme(ctx: &egui::Context) -> Option<fantasymapcraft_ui_egui::SystemTheme> {
    use craft_platform::appearance::{Theme, Watcher, sync_native_window_theme};
    let wake = ctx.clone();
    let watcher = Watcher::start(move || wake.request_repaint())?;
    // So that the first frame has it already: a desktop answers in a few milliseconds, and one that does not is not waited for.
    watcher.wait_first(std::time::Duration::from_millis(100));
    Some(Box::new(move |ctx| {
        let now = watcher.current();
        sync_native_window_theme(ctx, now);
        now.map(|t| if t == Theme::Dark { egui::Theme::Dark } else { egui::Theme::Light })
    }))
}

/// Whether the window that was made goes by Wayland.
fn on_wayland(cc: &eframe::CreationContext<'_>) -> bool {
    use eframe::wgpu::rwh::{HasDisplayHandle as _, RawDisplayHandle};
    cc.display_handle().is_ok_and(|h| matches!(h.as_raw(), RawDisplayHandle::Wayland(_)))
}

/// The window as it is first opened.
fn window() -> egui::ViewportBuilder {
    let window =
        egui::ViewportBuilder::default().with_title("FantasyMapCraft").with_app_id(APP_ID).with_inner_size([1280.0, 820.0]).with_min_inner_size([800.0, 560.0]);
    match fantasymapcraft_ui_egui::icons::window_icon(256) {
        Some(icon) => window.with_icon(icon),
        None => window,
    }
}

/// How wgpu shows its frames (the module's "Present mode").
fn surface() -> eframe::egui_wgpu::SurfaceConfig {
    let present_mode = if native_wayland() { eframe::wgpu::PresentMode::Fifo } else { eframe::wgpu::PresentMode::AutoNoVsync };
    eframe::egui_wgpu::SurfaceConfig { present_mode, desired_maximum_frame_latency: Some(1) }
}

/// Has the editor go by the window that was opened: the first one, or another after it.
fn follow(editor: &mut Editor, cc: &eframe::CreationContext<'_>) {
    // OpenGL presents with vsync; wgpu without it off native Wayland, so the editor caps.
    editor.set_frame_cap((!native_wayland() && cc.wgpu_render_state.is_some()).then_some(FRAME_CAP_HZ));
    TOLD.wayland.store(on_wayland(cc), Ordering::Relaxed);
}

/// Runs the window, opening `map`, and saying that the version `failed` did not start; the editor is made when the window is ready, and is the same in every window after it.
fn run(mut map: Option<String>, mut failed: Option<String>) -> Result<(), again::Stopped> {
    again::run(|cc, gpu| {
        let (host, no_data_folder) = host(gpu);
        let mut editor = Editor::new(host).map_err(|e| format!("FantasyMapCraft could not start: {e}"))?;
        if let Some(why) = no_data_folder {
            editor.no_data_folder(&why);
        }
        follow(&mut editor, cc);
        editor.set_automation(Box::new(Clients::default()));
        editor.set_browser(Box::new(fantasymapcraft_platform::browser::open));
        editor.set_clipboard_watch(Box::new(|| TOLD.clipboard()));
        if let Some(ask) = desktop_theme(&cc.egui_ctx) {
            editor.set_system_theme(ask);
        }
        if let Some(map) = data_folder().and_then(|data| note::left(&data)) {
            editor.last_ended_without_window(map);
        }
        let updates = updates::SelfUpdate::new(data_folder().as_deref());
        editor.set_downloads(Box::new(downloads::Fetcher::new(data_folder().as_deref())));
        let after = updates.after();
        editor.set_updates(Box::new(updates));
        if let Some(version) = after.updated {
            editor.was_updated(version);
        }
        if let Some(version) = failed.take() {
            editor.was_put_back(&version);
        }
        match (map.take(), after.map) {
            (Some(map), _) => editor.start_with(map),
            (None, Some(map)) => editor.start_again_with(map),
            (None, None) => {}
        }
        Ok(editor)
    })
}

/// Says why there is no window: on Windows and macOS in a dialog, as an app started from its icon has no console there;
/// everywhere where there `had_window` been one.
fn stopped(why: &str, had_window: bool) {
    eprintln!("{why}");
    if had_window || cfg!(any(windows, target_os = "macos")) {
        rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("FantasyMapCraft").set_description(why).show();
    }
}

/// Answers on the standard output; in a dialog where there is none, as for a Windows release started from a console.
fn answer(text: &str) {
    #[cfg(windows)]
    if std::os::windows::io::AsRawHandle::as_raw_handle(&std::io::stdout()).is_null() {
        rfd::MessageDialog::new().set_title("FantasyMapCraft").set_description(text).show();
        return;
    }
    println!("{text}");
}

fn main() -> ExitCode {
    // Refused only if a logger is set already, and nothing before this sets one.
    if log::set_logger(&TOLD).is_ok() {
        log::set_max_level(log::LevelFilter::Warn);
    }
    let mut failed = None;
    let map = match asked(std::env::args_os().skip(1)) {
        Ok(Asked::Window(map)) => map,
        Ok(Asked::PutBack) => {
            match data_folder().ok_or_else(|| "the app's data folder is not there".to_owned()).and_then(|data| updates::put_back(&updates::folder(&data))) {
                Ok(version) => {
                    failed = Some(version);
                    None
                }
                Err(why) => {
                    stopped(&format!("The version before could not be put back: {why}."), false);
                    return ExitCode::FAILURE;
                }
            }
        }
        Ok(Asked::Say(text)) => {
            answer(&text);
            return ExitCode::SUCCESS;
        }
        Ok(Asked::Tell(words)) => {
            stopped(&words, true);
            return ExitCode::SUCCESS;
        }
        Err(why) => {
            stopped(&format!("FantasyMapCraft was not started: {why}."), false);
            return ExitCode::from(2);
        }
    };
    // Where it lies, before another version can have its name; put back, it knows already.
    updates::program();
    match run(map, failed) {
        Ok(()) => ExitCode::SUCCESS,
        Err(stop) => {
            stopped(&stop.why, stop.had_window);
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(args: &[&str]) -> Result<Asked, String> {
        asked(args.iter().map(Into::into))
    }

    /// A dialog that could not open is not taken for a cancelled one, nor the next cancelled one for it.
    #[test]
    fn a_dialog_that_could_not_open_is_said_once() {
        use log::Log as _;
        let says = |target: &str| TOLD.log(&log::Record::builder().level(log::Level::Error).target(target).build());
        says("rfd::backend::xdg_desktop_portal::portal");
        assert_eq!(chosen(None), Choice::Cancelled, "the portal is missing, and zenity asked in its place");
        says(DIALOGS_LOG);
        assert!(matches!(chosen(None), Choice::Failed(_)));
        assert_eq!(chosen(None), Choice::Cancelled);
    }

    /// Where what egui-winit logs was read ([`NOT_COPIED`]).
    const READ_AT: &str = "6d518fc799681571963842f95b55a6b68431b15a";

    fn says(told: &Told, target: &str, level: log::Level, text: &str) {
        use log::Log as _;
        told.log(&log::Record::builder().level(level).target(target).args(format_args!("{text}")).build());
    }

    /// A text the system did not take counts, whichever way it was refused; a paste, the text selected or a picture that failed does not, nor what
    /// else the window warns of.
    #[test]
    fn only_a_text_that_was_not_copied_counts() {
        use log::Level::{Error, Warn};
        let told = Told::new();
        for (target, level, text) in [
            (WINDOW_LOG, Warn, "winit Wayland clipboard regular paste failed (1 failures this session): the copy claim failed (timed out)"),
            (WINDOW_LOG, Warn, "winit Wayland clipboard regular paste request failed (2 failures this session): busy"),
            (WINDOW_LOG, Warn, "winit Wayland clipboard is unavailable; ignoring paste request"),
            (WINDOW_LOG, Warn, "winit Wayland clipboard PRIMARY claim failed (3 failures this session): no input"),
            (WINDOW_LOG, Warn, "winit Wayland clipboard PRIMARY claim rejected the output origin (4 failures this session): stale"),
            (WINDOW_LOG, Warn, "winit Wayland clipboard origin is unavailable; PRIMARY was not claimed"),
            (WINDOW_LOG, Warn, "winit Wayland clipboard is unavailable; PRIMARY was not claimed"),
            (WINDOW_LOG, Warn, "winit Wayland clipboard image copy rejected the output origin (5 failures this session): stale"),
            (WINDOW_LOG, Warn, "Invalid IconData: clipboard"),
            (CLIPBOARD_LOG, Error, "arboard paste error: the clipboard is held"),
            (CLIPBOARD_LOG, Error, "arboard primary copy error: the clipboard is held"),
            (CLIPBOARD_LOG, Error, "Wayland PRIMARY copy error: no seat"),
            (CLIPBOARD_LOG, Error, "winit Wayland clipboard is unavailable; PRIMARY text was not stored"),
            ("wgpu_hal", Error, "arboard copy/cut error: of another"),
        ] {
            says(&told, target, level, text);
            assert_eq!(told.clipboard(), Some(0), "{text}");
        }
        for (n, (target, begins)) in (1..).zip(NOT_COPIED) {
            says(&told, target, if target == WINDOW_LOG { Warn } else { Error }, &format!("{begins}and so on"));
            assert_eq!(told.clipboard(), Some(n), "{begins}");
        }
    }

    /// A clipboard that could not be reached as the window was made is gone for that window, and not where the window has another, or for the next.
    #[test]
    fn a_clipboard_that_did_not_start_is_gone_only_for_a_window_that_goes_by_it() {
        let told = Told::new();
        says(&told, CLIPBOARD_LOG, log::Level::Warn, "Failed to initialize arboard clipboard: no display");
        assert_eq!(told.clipboard(), None);
        told.wayland.store(true, Ordering::Relaxed);
        assert_eq!(told.clipboard(), Some(0), "the window's own connection takes what is copied");
        told.wayland.store(false, Ordering::Relaxed);
        told.new_window();
        assert_eq!(told.clipboard(), Some(0));
    }

    /// The words above are egui-winit's of one version: at another they are to be read again, for one that changed would have a text said to be
    /// copied that is not.
    #[test]
    fn what_egui_winit_logs_was_read_at_the_version_used() {
        let used = include_str!("../../../Cargo.toml").lines().find(|l| l.starts_with("egui-winit = { git")).unwrap();
        assert!(used.contains(READ_AT), "read `copy_text_output` and `Clipboard::set_text` there again, for NOT_COPIED and NO_ARBOARD: {used}");
    }

    #[test]
    fn a_file_is_opened_from_where_the_app_was_started_and_a_mistake_is_said() {
        let here = std::env::current_dir().unwrap();
        let map = |name: &str| Ok(Asked::Window(Some(here.join(name).to_str().unwrap().to_owned())));
        assert_eq!(of(&[]), Ok(Asked::Window(None)));
        assert_eq!(of(&["isle.fmap"]), map("isle.fmap"));
        assert_eq!(of(&["--", "-isle.fmap"]), map("-isle.fmap"));
        assert!(matches!(of(&["--version"]), Ok(Asked::Say(s)) if s.contains(VERSION)));
        for wrong in [&["--maps"][..], &["a.fmap", "b.fmap"]] {
            assert!(of(wrong).is_err(), "{wrong:?}");
        }
    }
}
