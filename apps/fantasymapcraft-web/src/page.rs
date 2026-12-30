//! The editor in the page: it takes the whole window, and the page asks before it is left with edits that were not saved.

use std::cell::{Cell, OnceCell};
use std::rc::Rc;
use std::sync::Arc;

use fantasymapcraft_platform::kept::{PageFolders, site};
use fantasymapcraft_platform::tab::TabFiles;
use fantasymapcraft_platform::{SystemClock, SystemWallClock};
use fantasymapcraft_ui_egui::app::{Editor, Host, RecoveryFolders};
use fantasymapcraft_ui_egui::canvas::gpu::GpuHost;
use fantasymapcraft_ui_egui::keys::Keys;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{BeforeUnloadEvent, HtmlCanvasElement, KeyboardEvent};

use crate::files::{Chosen, For, PageDialogs, page_files};

/// The canvas of `index.html`, and the line that says what is happening while there is no editor.
const CANVAS: &str = "editor";
const STATUS: &str = "status";

fn say(text: &str) {
    if let Some(line) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id(STATUS)) {
        line.set_text_content(Some(text));
    }
}

struct App {
    editor: Editor,
    files: TabFiles,
    chosen: Chosen,
    unsaved: Rc<Cell<bool>>,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        for (what, file) in self.chosen.take() {
            match (what, file) {
                (For::Map, Ok(name)) => {
                    self.editor.open_path(&name);
                    self.files.keep_maps(&[Some(&name), self.editor.path()]);
                }
                (For::Picture, Ok(name)) => self.editor.place_picture(&name),
                (_, Err(why)) => self.editor.could_not_open(&why),
            }
        }
        self.editor.ui(ui);
        self.unsaved.set(self.editor.has_unsaved_edits());
    }
}

fn app(cc: &eframe::CreationContext<'_>, kept: Option<PageFolders>) -> Result<Box<dyn eframe::App>, Box<dyn std::error::Error + Send + Sync>> {
    let (files, chosen) = (page_files(), Chosen::default());
    let host = Host {
        files: Arc::new(files.clone()),
        app: kept.map(|kept| Box::new(kept) as Box<dyn RecoveryFolders>),
        clock: Arc::new(SystemWallClock),
        monotonic: Arc::new(SystemClock::new()),
        nonce: Arc::new(fantasymapcraft_platform::maps::session_nonce),
        version: env!("CARGO_PKG_VERSION"),
        dialogs: Box::new(PageDialogs { files: files.clone(), chosen: Rc::clone(&chosen), ctx: cc.egui_ctx.clone(), reading: None }),
        memory: fantasymapcraft_engine::MemoryLimits::default(),
        gpu: cc.wgpu_render_state.as_ref().map(GpuHost::of_window),
        fonts: fantasymapcraft_ui_egui::host_fonts(),
    };
    let mut editor = Editor::new(host).map_err(|e| format!("FantasyMapCraft could not start: {e}"))?;
    editor.set_browser(Box::new(fantasymapcraft_platform::browser::open));
    let unsaved = Rc::new(Cell::new(false));
    ask_before_leaving(Rc::clone(&unsaved));
    say("");
    Ok(Box::new(App { editor, files, chosen, unsaved }))
}

/// The browser asks before the page is closed or loaded again while `unsaved` is set; what it says is its own.
fn ask_before_leaving(unsaved: Rc<Cell<bool>>) {
    let ask = Closure::<dyn Fn(BeforeUnloadEvent)>::new(move |e: BeforeUnloadEvent| {
        if unsaved.get() {
            e.prevent_default();
            e.set_return_value("unsaved");
        }
    });
    if let Some(window) = web_sys::window() {
        window.set_onbeforeunload(Some(ask.as_ref().unchecked_ref()));
    }
    // It lasts as long as the page.
    ask.forget();
}

/// The editor's options in a page: its chords do not also do what they mean to the browser ([`Keys::held_from_browser`]), once it
/// has the context `ctx` is given.
fn options(ctx: Rc<OnceCell<egui::Context>>) -> eframe::WebOptions {
    // eframe tells what a press is, whatever the keyboard's layout, but holds only a few back itself. So a press to hold is let
    // through to the window, where only this listens for one.
    let (keys, hold) = (OnceCell::new(), Rc::new(Cell::new(false)));
    let held = Rc::clone(&hold);
    let listen = Closure::<dyn Fn(KeyboardEvent)>::new(move |e: KeyboardEvent| {
        if held.take() {
            e.prevent_default();
        }
    });
    if let Some(window) = web_sys::window() {
        window.set_onkeydown(Some(listen.as_ref().unchecked_ref()));
    }
    // It lasts as long as the page.
    listen.forget();
    let should_stop_propagation = Box::new(move |event: &egui::Event| {
        hold.set(ctx.get().is_some_and(|ctx| keys.get_or_init(|| Keys::of(ctx)).held_from_browser(event, ctx.text_edit_focused())));
        !hold.get()
    });
    eframe::WebOptions { should_stop_propagation, ..Default::default() }
}

/// Starts the editor in the page's canvas.
pub fn start() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |why| {
        web_sys::console::error_1(&why.to_string().into());
        say("FantasyMapCraft stopped because of an error in it. Load the page again to go on: it offers the map back if your browser kept it.");
        before(why);
    }));
    let canvas = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id(CANVAS)).and_then(|c| c.dyn_into::<HtmlCanvasElement>().ok());
    let Some(canvas) = canvas else {
        return say("FantasyMapCraft could not start: the page has no canvas for it.");
    };
    wasm_bindgen_futures::spawn_local(async move {
        // Without them the editor says that edits are kept in this page only.
        let kept = site::open().await.inspect_err(|e| web_sys::console::warn_1(&format!("no recovery folders: {}", e.detail()).into())).ok();
        let ctx = Rc::new(OnceCell::new());
        let options = options(Rc::clone(&ctx));
        let made = move |cc: &eframe::CreationContext<'_>| {
            ctx.get_or_init(|| cc.egui_ctx.clone());
            app(cc, kept)
        };
        if let Err(e) = eframe::WebRunner::new().start(canvas, options, Box::new(made)).await {
            web_sys::console::error_1(&e);
            say("FantasyMapCraft could not start in this browser. It needs WebGPU or WebGL 2.");
        }
    });
}
