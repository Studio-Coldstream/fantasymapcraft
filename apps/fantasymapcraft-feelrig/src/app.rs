//! The window: eframe on wgpu, the rig on eframe's device, the canvas drawn from the rig's
//! offscreen target by a paint callback in egui's pass (`ui-egui`'s `canvas::present`, decision
//! C4: the editor's own), the status line, the
//! key list (`F1`) and the tuning panel (`F2`).
//!
//! **Per frame**: the panels are laid out first, then the canvas's pointer events are read and
//! stamped (input stage A), drained into the rig, drawn, and the rig's composite submitted, then
//! egui draws. While a stroke is open the window repaints continuously, capped at
//! `--frame-cap-hz`; otherwise it waits for input (and polls while strokes dry).
//!
//! Unshipped: English only, no translation, keyboard basics (AGENTS.md rules 16 and 21 are
//! SHOULDs this rig departs from).

use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use eframe::egui_wgpu;
use egui::{Key, Modifiers, PointerButton, Pos2, Rect, Stroke, Vec2};
use fantasymapcraft_base::Clock as _;
use fantasymapcraft_gpu::Gpu;
use fantasymapcraft_platform::SystemClock;
use fantasymapcraft_ui_egui::canvas::present::{CanvasCallback, Presenter};
use feelrig::input::{PointerEvent, TouchPhase};
use feelrig::knobs::{Knobs, RecipeKnobs};
use feelrig::live::Live;
use feelrig::present::{PresentChoice, offered_from_error, refusal};
use feelrig::record::Recording;
use feelrig::trace::{FrameLine, Header, Line, NOTE, TRACE_VERSION};
use feelrig::view::{MapRect, View, ZOOM_ONE};
use feelrig::{Rig, RigConfig, Side};

use crate::files;

/// The map the rig paints on, in map units: one raster texel per map unit.
const MAP: MapRect = MapRect { width: 3072, height: 2048 };

/// The window's options (the flags).
#[derive(Clone, Debug)]
pub struct Options {
    pub present: PresentChoice,
    pub present_given: bool,
    pub frame_latency: u32,
    pub frame_cap_hz: Option<f64>,
    pub cap_given: bool,
    pub trace: bool,
    pub record: bool,
    pub out_dir: PathBuf,
    pub wayland: bool,
}

/// Opens the window and runs it until it closes.
pub fn run(opts: Options) -> ExitCode {
    // egui's low-latency configuration, with the chosen present mode and frame latency.
    let surface = egui_wgpu::SurfaceConfig { present_mode: opts.present.wgpu(), desired_maximum_frame_latency: Some(opts.frame_latency) };
    let wgpu_options = egui_wgpu::WgpuConfiguration { surface, ..Default::default() };
    let native = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        wgpu_options,
        viewport: egui::ViewportBuilder::default().with_title("FantasyMapCraft feel rig").with_inner_size([1400.0, 900.0]).with_min_inner_size([640.0, 480.0]),
        ..Default::default()
    };
    let present = opts.present;
    let result = eframe::run_native("FantasyMapCraft feel rig", native, Box::new(move |cc| Ok(Box::new(App::new(cc, opts)?))));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let text = e.to_string();
            if let Some(offered) = offered_from_error(&text) {
                eprintln!("fantasymapcraft-feelrig: {}", refusal(present, &offered));
            } else if matches!(e, eframe::Error::Wgpu(_)) {
                eprintln!("fantasymapcraft-feelrig: the GPU renderer (wgpu) could not start, and the rig has no OpenGL path: {text}");
            } else {
                eprintln!("fantasymapcraft-feelrig: {text}");
            }
            ExitCode::from(1)
        }
    }
}

struct Trace {
    path: PathBuf,
    file: std::io::BufWriter<std::fs::File>,
}

struct App {
    rig: Rig,
    live: Live,
    clock: SystemClock,
    opts: Options,
    render_state: egui_wgpu::RenderState,
    defaults: Knobs,
    edit: Knobs,
    knob_error: Option<String>,
    panel: bool,
    keys: bool,
    recording: Option<PathBuf>,
    saved_strokes: usize,
    trace: Option<Trace>,
    frame: u64,
    status: String,
    last_frame_ms: f64,
    pan: Option<Pos2>,
    pan_rest: Vec2,
}

/// The status line's words for a key's outcome.
fn outcome(r: Result<(), String>, ok: &str) -> String {
    r.map_or_else(|e| e, |()| ok.to_owned())
}

fn now_ms(clock: &SystemClock) -> f64 {
    clock.now().as_secs_f64() * 1000.0
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, opts: Options) -> Result<App, String> {
        let rs = cc.wgpu_render_state.clone().ok_or("the window has no wgpu device, and the rig has no OpenGL path")?;
        rs.renderer.write().callback_resources.insert(Presenter::new(&rs.device, rs.target_format));
        let gpu = Gpu::from_host(rs.device.clone(), rs.queue.clone(), &rs.adapter.get_info());
        let recipes = feelrig::development_recipes()?;
        let defaults = Knobs::defaults(&recipes);
        let (knobs, said) = feelrig::settings::load(&opts.out_dir.join("settings.toml"), &recipes);
        let status = said.unwrap_or_default();
        let rig = Rig::new(gpu, RigConfig { map: MAP, view: View::new(800, 600) }, knobs.clone())?;
        let mut app = App {
            rig,
            live: Live::new(),
            clock: SystemClock::new(),
            render_state: rs,
            defaults,
            edit: knobs,
            knob_error: None,
            panel: false,
            keys: false,
            recording: None,
            saved_strokes: 0,
            trace: None,
            frame: 0,
            status,
            last_frame_ms: 0.0,
            pan: None,
            pan_rest: Vec2::ZERO,
            opts: opts.clone(),
        };
        if opts.record {
            app.recording = Some(files::named(&opts.out_dir, "recording", "json"));
        }
        if opts.trace {
            app.toggle_trace();
        }
        Ok(app)
    }

    fn say(&mut self, m: impl Into<String>) {
        self.status = m.into();
    }

    fn toggle_trace(&mut self) {
        if let Some(mut t) = self.trace.take() {
            let _ = t.file.flush();
            self.say(format!("Trace written to {}.", t.path.display()));
            return;
        }
        let path = files::named(&self.opts.out_dir, "trace", "jsonl");
        let opened = std::fs::create_dir_all(&self.opts.out_dir).and_then(|()| std::fs::File::create(&path));
        match opened {
            Ok(f) => {
                let mut t = Trace { path, file: std::io::BufWriter::new(f) };
                let header = Line::Header(Header {
                    version: TRACE_VERSION,
                    stamping: self.live.stamping(),
                    present_mode: self.opts.present.name().into(),
                    frame_latency: self.opts.frame_latency,
                    frame_cap_hz: self.opts.frame_cap_hz,
                    note: NOTE.into(),
                    land_ab: Some(self.rig.land_ab().map(|w| w.name().to_owned())),
                });
                let _ = serde_json::to_writer(&mut t.file, &header).map(|()| t.file.write_all(b"\n"));
                self.say(format!("Tracing to {}.", t.path.display()));
                self.trace = Some(t);
            }
            Err(e) => self.say(format!("The trace could not be opened: {e}")),
        }
    }

    /// Writes the recording when it has new strokes.
    fn save_recording(&mut self) {
        let n = self.rig.recording().strokes.len();
        let Some(path) = &self.recording else { return };
        if n == self.saved_strokes {
            return;
        }
        match self.rig.recording().to_json().and_then(|b| files::write(path, &b)) {
            Ok(()) => self.saved_strokes = n,
            Err(e) => self.status = e,
        }
    }

    fn write_old_recording(&mut self, old: Recording) {
        if let Some(path) = &self.recording {
            if let Err(e) = old.to_json().and_then(|b| files::write(path, &b)) {
                self.status = e;
            }
            self.recording = Some(files::named(&self.opts.out_dir, "recording", "json"));
        }
        self.saved_strokes = 0;
    }

    fn toggle_recording(&mut self) {
        if self.recording.is_some() {
            self.save_recording();
            let path = self.recording.take();
            self.say(format!("Recording stopped{}.", path.map(|p| format!(": {}", p.display())).unwrap_or_default()));
        } else {
            self.rig.restart_recording();
            self.saved_strokes = 0;
            let path = files::named(&self.opts.out_dir, "recording", "json");
            self.say(format!("Recording to {}.", path.display()));
            self.recording = Some(path);
        }
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        let redo = pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
        let undo = pressed(Modifiers::COMMAND, Key::Z);
        let save = pressed(Modifiers::COMMAND, Key::S);
        let tab = pressed(Modifiers::NONE, Key::Tab);
        let keys = [Key::V, Key::R, Key::L, Key::Num1, Key::Num2, Key::Num3, Key::F1, Key::F2, Key::F5, Key::F6, Key::Escape]
            .map(|k| (k, pressed(Modifiers::NONE, k)));
        if redo {
            self.status = outcome(self.rig.redo(), "Redone.");
        }
        if undo {
            self.status = outcome(self.rig.undo(), "Undone.");
        }
        let flip = match self.rig.side() {
            Side::Vector => Side::Raster,
            Side::Raster => Side::Vector,
        };
        for (k, down) in keys {
            if !down {
                continue;
            }
            match k {
                Key::V => self.status = outcome(self.rig.set_side(Side::Vector), "Vector side."),
                Key::R => self.status = outcome(self.rig.set_side(Side::Raster), "Raster side."),
                Key::L => {
                    self.rig.toggle_land_wet();
                    self.status = format!("Land's wet edge {} from the next stroke.", self.rig.land_wet_label());
                }
                Key::Num1 | Key::Num2 | Key::Num3 => {
                    let i = match k {
                        Key::Num1 => 0,
                        Key::Num2 => 1,
                        _ => 2,
                    };
                    self.status = outcome(self.rig.set_recipe(i), "Recipe chosen for the next stroke.");
                }
                Key::F1 => self.keys = !self.keys,
                Key::F2 => self.panel = !self.panel,
                Key::F5 => self.toggle_recording(),
                Key::F6 => self.toggle_trace(),
                Key::Escape if self.rig.stroke_open() || self.live.waiting() => {
                    self.live.cancel(&mut self.rig);
                    self.status = "Stroke cancelled.".into();
                }
                _ => {}
            }
        }
        if tab {
            let r = self.rig.set_side(flip);
            self.status = r.map_or_else(|e| e, |()| format!("{} side.", if flip == Side::Vector { "Vector" } else { "Raster" }));
        }
        if save {
            self.save_png();
        }
    }

    fn save_png(&mut self) {
        let side = self.rig.side();
        let path = files::named(&self.opts.out_dir, &format!("canvas-{}", side.name()), "png");
        let done = self.rig.picture(side).and_then(|p| files::write_png(&path, &p));
        self.status = match done {
            Ok(()) => format!("Saved {}.", path.display()),
            Err(e) => e,
        };
    }

    fn status_line(&self, ui: &mut egui::Ui) {
        let recipe = self.rig.recipe_id();
        let (undo, redo) = self.rig.steps();
        let mut parts = vec![
            format!("{} side", if self.rig.side() == Side::Vector { "Vector" } else { "Raster" }),
            if recipe == "land-rough" {
                format!("recipe {recipe} (land with its rough edge; wet edge {}, L switches)", self.rig.land_wet_label())
            } else {
                format!("recipe {recipe} (body only: edges and textures arrive later)")
            },
        ];
        if self.rig.side() == Side::Raster && self.rig.view().quanta_per_px != ZOOM_ONE {
            parts.push("the raster canvas is resampled at this zoom".into());
        }
        parts.push(format!("zoom {:.3} map units/px", self.rig.view().scale()));
        parts.push(format!("undo {undo} · redo {redo}"));
        let drying = self.rig.drying();
        if drying > 0 {
            parts.push(format!("{drying} drying"));
            if drying >= feelrig::vector::MAX_DRYING {
                parts.push("the next stroke waits for drying".into());
            }
        }
        let window = if self.opts.wayland { "native Wayland" } else { "not Wayland" };
        let chosen = if self.opts.present_given { "" } else { " (default)" };
        parts.push(format!("{window} · present {}{chosen} · latency {}", self.opts.present.name(), self.opts.frame_latency));
        parts.push(if self.recording.is_some() { "recording".into() } else { "not recording".into() });
        if self.trace.is_some() {
            parts.push("tracing".into());
        }
        parts.push("F1 keys".into());
        ui.horizontal_wrapped(|ui| {
            ui.label(parts.join(" · "));
            if !self.status.is_empty() {
                ui.separator();
                ui.label(&self.status);
            }
        });
    }

    fn key_list(&mut self, ctx: &egui::Context) {
        let mut open = self.keys;
        egui::Window::new("Keys").open(&mut open).resizable(false).show(ctx, |ui| {
            for (k, what) in [
                ("V / R / Tab", "vector side / raster side / switch"),
                ("1 / 2 / 3", "solid-rough / dry (body only) / land-rough (land)"),
                ("L", "land's wet edge: A or B, from the next stroke"),
                ("Ctrl+Z / Ctrl+Shift+Z", "undo / redo on the active side"),
                ("Esc", "cancel the stroke under way"),
                ("Wheel / middle drag", "zoom / pan between strokes"),
                ("F1", "this list"),
                ("F2", "the tuning panel"),
                ("F5", "start or stop recording"),
                ("F6", "start or stop the per-frame trace"),
                ("Ctrl+S", "save a PNG of the active canvas"),
            ] {
                ui.horizontal(|ui| {
                    ui.strong(k);
                    ui.label(what);
                });
            }
        });
        self.keys = open;
    }

    /// One number knob with its reset.
    fn number(ui: &mut egui::Ui, label: &str, v: &mut f64, default: f64, range: std::ops::RangeInclusive<f64>, speed: f64) -> bool {
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label(label);
            changed |= ui.add(egui::DragValue::new(v).range(range).speed(speed).max_decimals(4)).changed();
            if ui.small_button("reset").on_hover_text(format!("{default}")).clicked() {
                *v = default;
                changed = true;
            }
        });
        changed
    }

    fn curve(ui: &mut egui::Ui, label: &str, points: &mut Vec<[f64; 2]>, default: &[[f64; 2]]) -> bool {
        let mut changed = false;
        ui.label(label);
        let mut remove = None;
        for (i, p) in points.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                changed |= ui.add(egui::DragValue::new(&mut p[0]).range(0.0..=1.0).speed(0.005).prefix("in ")).changed();
                changed |= ui.add(egui::DragValue::new(&mut p[1]).range(0.0..=1.0).speed(0.005).prefix("out ")).changed();
                if ui.small_button("remove").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove.filter(|_| points.len() > 2) {
            points.remove(i);
            changed = true;
        }
        ui.horizontal(|ui| {
            if ui.small_button("add point").clicked()
                && let [.., a, b] = points[..]
            {
                points.insert(points.len() - 1, [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]);
                changed = true;
            }
            if ui.small_button("reset").clicked() {
                *points = default.to_vec();
                changed = true;
            }
        });
        changed
    }

    fn tuning(&mut self, ui: &mut egui::Ui) {
        let d = self.defaults.clone();
        let mut changed = false;
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Tuning (from the next stroke)");
            ui.label("1. Mouse speed → pressure");
            changed |= Self::curve(ui, "curve (speed as a fraction of full → pressure)", &mut self.edit.speed_to_pressure, &d.speed_to_pressure);
            changed |= Self::number(ui, "full speed (px/s)", &mut self.edit.full_speed_px_per_s, d.full_speed_px_per_s, 1.0..=1.0e6, 10.0);
            ui.small("The rig hands the curve speed ÷ this. brush::SPEED_FULL_PX_PER_S (4,096) stays as it is.");
            if self.rig.recipes().get(self.rig.recipe()).is_some_and(|r| !fantasymapcraft_brush::hand::speed_sets_pressure(&r.hand)) {
                ui.small(format!("Recipe {} draws at a set width: this curve does not change it.", self.rig.recipe_id()));
            }
            ui.separator();
            ui.label("2. Mouse tapers (px)");
            changed |= Self::number(ui, "in", &mut self.edit.taper_in_px, d.taper_in_px, 0.0..=4096.0, 0.5);
            changed |= Self::number(ui, "out", &mut self.edit.taper_out_px, d.taper_out_px, 0.0..=4096.0, 0.5);
            ui.separator();
            let id = self.rig.recipe_id();
            ui.label(format!("3. Recipe {id}"));
            let base = d.recipes.get(id).copied();
            if let (Some(k), Some(b)) = (self.edit.recipes.get_mut(id), base) {
                let RecipeKnobs { size_px, min_size_ratio, end_taper_px } = k;
                changed |= Self::number(ui, "body size (px)", size_px, b.size_px, 0.5..=512.0, 0.1);
                changed |= Self::number(ui, "min_size_ratio", min_size_ratio, b.min_size_ratio, 0.01..=1.0, 0.005);
                changed |= Self::number(ui, "end taper (px)", end_taper_px, b.end_taper_px, 0.0..=512.0, 0.5);
                ui.small(format!(
                    "A mouse tap draws pressure 0 today: a dot at the smallest size, {:.2} px across (#43 decision 3).",
                    *size_px * *min_size_ratio
                ));
            }
            ui.separator();
            ui.label("4. Pulled string");
            changed |= Self::number(ui, "length (px, 0 is none)", &mut self.edit.string_px, d.string_px, 0.0..=256.0, 0.1);
            ui.separator();
            ui.label("5. De-jitter (1€ filter)");
            ui.horizontal(|ui| {
                for (name, v) in Knobs::DEJITTER_PRESETS {
                    if ui.selectable_label(self.edit.dejitter == v, name).clicked() {
                        self.edit.dejitter = v;
                        changed = true;
                    }
                }
            });
            changed |= Self::number(ui, "strength", &mut self.edit.dejitter, d.dejitter, 0.0..=1.0, 0.005);
            changed |= Self::number(ui, "min cutoff (Hz, at strength 1)", &mut self.edit.min_cutoff_hz, d.min_cutoff_hz, 0.01..=1000.0, 0.01);
            changed |= Self::number(ui, "beta", &mut self.edit.beta, d.beta, 0.0..=1000.0, 0.001);
            if self.edit.dejitter > 0.0 {
                ui.small(format!("Effective minimum cutoff {:.2} Hz.", self.edit.min_cutoff_hz / self.edit.dejitter));
            }
            ui.separator();
            ui.label("6. Prediction");
            let mut p = f64::from(self.edit.prediction_ms);
            if Self::number(ui, "ms (at most one frame is used)", &mut p, f64::from(d.prediction_ms), 0.0..=100.0, 0.2) {
                self.edit.prediction_ms = p.round() as u32;
                changed = true;
            }
            ui.separator();
            ui.label("7. Raster brush");
            changed |= Self::number(ui, "spacing (diameters)", &mut self.edit.raster.spacing, d.raster.spacing, 0.01..=4.0, 0.005);
            changed |= Self::number(ui, "hardness", &mut self.edit.raster.hardness, d.raster.hardness, 0.0..=1.0, 0.01);
            changed |= Self::curve(ui, "opacity from pressure", &mut self.edit.raster.opacity, &d.raster.opacity);
            ui.separator();
            ui.label("Shown, not changed");
            match self.rig.lag() {
                Some(l) => ui.label(format!("Hand lag: {:.2} px ({:.2} px de-jitter), {:.1} ms", l.distance_px, l.dejitter_px, l.time_ms)),
                None => ui.label("Hand lag: shown while drawing"),
            };
            if let Some(e) = &self.knob_error {
                ui.colored_label(ui.visuals().error_fg_color, format!("Not applied: {e}"));
            }
            if ui.button("Save").clicked() {
                let path = self.opts.out_dir.join("settings.toml");
                let saved = toml::to_string_pretty(&self.edit).map_err(|e| e.to_string()).and_then(|t| files::write(&path, t.as_bytes()));
                self.status = match saved {
                    Ok(()) => format!("Knobs saved to {}.", path.display()),
                    Err(e) => e,
                };
            }
        });
        if changed {
            self.knob_error = self.rig.set_knobs(self.edit.clone()).err();
        }
    }

    /// The canvas: the rig's target as one image, the map's outline, and the pointer.
    fn canvas(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) -> Option<(Vec<PointerEvent>, Rect, f32)> {
        let rect = ui.max_rect();
        let ppp = ui.ctx().pixels_per_point();
        let (w, h) = (((rect.width() * ppp).round() as u32).max(1), ((rect.height() * ppp).round() as u32).max(1));
        let view = self.rig.view();
        if (w, h) != (view.width, view.height) {
            // Refused while a stroke is open or drying: asked again next frame.
            let _ = self.rig.set_view(View { width: w, height: h, ..view });
        }
        self.register(frame);
        let view = self.rig.view();
        let shown = Rect::from_min_size(rect.min, Vec2::new(view.width as f32, view.height as f32) / ppp);
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(shown, CanvasCallback { rect: shown, warp: None }));
        let to_point = |m: [f64; 2]| {
            let s = view.scale();
            rect.min + Vec2::new(((m[0] / s - view.offset[0] as f64) / f64::from(ppp)) as f32, ((m[1] / s - view.offset[1] as f64) / f64::from(ppp)) as f32)
        };
        let outline = Rect::from_min_max(to_point([0.0, 0.0]), to_point([f64::from(MAP.width), f64::from(MAP.height)]));
        ui.painter().with_clip_rect(rect).rect_stroke(outline, 0.0, Stroke::new(1.0, ui.visuals().weak_text_color()), egui::StrokeKind::Outside);
        let events = ui.ctx().input(|i| i.events.clone());
        let px = |p: Pos2| [f64::from((p.x - rect.min.x) * ppp), f64::from((p.y - rect.min.y) * ppp)];
        let mut out = Vec::new();
        let drawing = self.live.drawing();
        for e in events {
            match e {
                egui::Event::PointerMoved(p) => {
                    if let Some(last) = self.pan {
                        self.pan_by(p - last, ppp);
                        self.pan = Some(p);
                    }
                    out.push(PointerEvent::Moved { pos: px(p) });
                }
                egui::Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, .. } if rect.contains(pos) => {
                    out.push(PointerEvent::Pressed { pos: px(pos) })
                }
                egui::Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, .. } => out.push(PointerEvent::Released { pos: px(pos) }),
                egui::Event::WindowFocused(false) => {
                    self.pan = None;
                    out.push(PointerEvent::FocusLost);
                }
                egui::Event::PointerButton { pos, button: PointerButton::Middle, pressed, .. } => {
                    self.pan = (pressed && !drawing && rect.contains(pos)).then_some(pos);
                    self.pan_rest = Vec2::ZERO;
                }
                egui::Event::MouseWheel { delta, .. } if !drawing => {
                    if let Some(p) = ui.ctx().pointer_hover_pos().filter(|p| rect.contains(*p)) {
                        let steps = if delta.y > 0.0 {
                            1
                        } else if delta.y < 0.0 {
                            -1
                        } else {
                            0
                        };
                        if steps != 0 {
                            let v = self.rig.view();
                            let zoomed = v.zoomed(v.zoom_step(steps), px(p));
                            if let Err(e) = self.rig.set_view(zoomed) {
                                self.status = e;
                            }
                        }
                    }
                }
                egui::Event::Touch { pos, phase, force, .. } if rect.contains(pos) || self.live.drawing() => {
                    let phase = match phase {
                        egui::TouchPhase::Start => TouchPhase::Start,
                        egui::TouchPhase::Move => TouchPhase::Move,
                        egui::TouchPhase::End => TouchPhase::End,
                        egui::TouchPhase::Cancel => TouchPhase::Cancel,
                    };
                    out.push(PointerEvent::Touch { pos: px(pos), phase, force });
                }
                _ => {}
            }
        }
        Some((out, rect, ppp))
    }

    fn pan_by(&mut self, delta: Vec2, ppp: f32) {
        if self.rig.stroke_open() {
            return;
        }
        self.pan_rest += delta * ppp;
        let (dx, dy) = (self.pan_rest.x.trunc(), self.pan_rest.y.trunc());
        self.pan_rest -= Vec2::new(dx, dy);
        let v = self.rig.view();
        let moved = View { offset: [v.offset[0] - dx as i64, v.offset[1] - dy as i64], ..v };
        if let Err(e) = self.rig.set_view(moved) {
            self.status = e;
        }
    }

    /// The rig's target shown by the canvas callback (again when it was made anew).
    fn register(&mut self, _frame: &eframe::Frame) {
        let view = self.rig.view();
        let mut renderer = self.render_state.renderer.write();
        if let Some(canvas) = renderer.callback_resources.get_mut::<Presenter>()
            && canvas.shown() != Some([view.width, view.height])
        {
            canvas.show(&self.render_state.device, self.rig.target());
        }
    }

    /// The next frame (`feelrig::repaint`): while drawing or a water line fades, as the frame cap
    /// allows; while the drier owes answers, every 4 ms; otherwise on input.
    fn schedule(&self, ctx: &egui::Context, frame_start: f64) {
        match feelrig::repaint(&self.rig, self.live.drawing(), self.opts.frame_cap_hz, frame_start, now_ms(&self.clock)) {
            feelrig::Repaint::Now => ctx.request_repaint(),
            feelrig::Repaint::After(ms) => ctx.request_repaint_after(Duration::from_secs_f64(ms / 1000.0)),
            feelrig::Repaint::OnInput => {}
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let frame_start = now_ms(&self.clock);
        let ctx = ui.ctx().clone();
        self.keys(&ctx);
        egui::Panel::bottom("status").show(ui, |ui| self.status_line(ui));
        if self.panel {
            egui::Panel::right("tuning").default_size(340.0).show(ui, |ui| self.tuning(ui));
        }
        if self.keys {
            self.key_list(&ctx);
        }
        let mut drained = None;
        egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| drained = self.canvas(ui, frame));
        let Some((events, _, _)) = drained else { return };
        // Input stage A, as late as the frame allows: stamped at this drain, through the queue,
        // into the rig.
        let drain = now_ms(&self.clock);
        let live = self.live.frame(&mut self.rig, &events, drain);
        self.rig.poll(false);
        let composite_ms = match self.rig.composite() {
            Ok(ms) => ms,
            Err(e) => {
                self.status = e;
                0.0
            }
        };
        let submit = now_ms(&self.clock);
        for m in live.messages.into_iter().chain(self.rig.take_messages()) {
            self.status = m;
        }
        // A stroke drawn with other knobs closed the recording before it: written to its file, and
        // the new one goes to a new file.
        for old in self.rig.take_retired() {
            self.write_old_recording(old);
        }
        if !live.finished.is_empty() || self.rig.recording().strokes.len() != self.saved_strokes {
            self.save_recording();
        }
        self.frame += 1;
        if let Some(t) = &mut self.trace {
            let sum = |f: fn(&feelrig::FrameReport) -> f64| live.reports.iter().map(f).sum::<f64>();
            let lag = live.reports.iter().rev().find_map(|r| r.lag);
            let samples: usize = live.reports.iter().map(|r| r.samples).sum();
            // The worker tail's lag; the displaced comparison has none.
            let tail = live.reports.iter().rev().filter(|r| r.land_wet.is_some_and(feelrig::land::LandWet::uses_worker)).find_map(|r| r.tail_lag);
            let line = FrameLine {
                frame: self.frame,
                stroke: live.reports.iter().find_map(|r| r.stroke),
                side: live.reports.iter().find_map(|r| r.side),
                samples,
                stamping: (samples > 0).then(|| self.live.stamping()),
                sample_to_submit_ms: live.oldest_ms.map(|t| submit - t),
                newest_to_submit_ms: live.newest_ms.map(|t| submit - t),
                lag_px: lag.map(|l| l.distance_px),
                lag_ms: lag.map(|l| l.time_ms),
                stable_segments: live.reports.last().map_or(0, |r| r.stable_segments),
                tail_segments: live.reports.last().map_or(0, |r| r.tail_segments),
                hand_ms: sum(|r| r.hand_ms),
                chain_ms: sum(|r| r.chain_ms),
                draw_ms: sum(|r| r.draw_ms),
                composite_ms,
                drying: self.rig.drying(),
                present_mode: self.opts.present.name().into(),
                frame_latency: self.opts.frame_latency,
                land_wet: live.reports.iter().find_map(|r| r.land_wet).map(|w| w.name().to_owned()),
                tail_lag_frames: tail.map(|l| l.frames),
                tail_lag_ms: tail.map(|l| l.ms),
                tail_compute_ms: live.reports.iter().rev().find_map(|r| r.tail_lag.and_then(|l| l.compute_ms)),
                land_unfactored: tail.map(|l| l.unfactored),
                land_zone_unchecked: tail.map(|l| l.zone_unchecked),
                land_undisplaced: tail.map(|l| l.undisplaced),
            };
            let _ = serde_json::to_writer(&mut t.file, &Line::Frame(line)).map(|()| t.file.write_all(b"\n"));
            if !self.rig.stroke_open() || self.frame.is_multiple_of(120) {
                let _ = t.file.flush();
            }
        }
        self.last_frame_ms = frame_start;
        self.schedule(&ctx, frame_start);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_recording();
        if let Some(mut t) = self.trace.take() {
            let _ = t.file.flush();
        }
    }
}
