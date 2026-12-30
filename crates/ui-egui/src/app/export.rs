//! Exports as jobs off the frame, with progress and cancel.

use fantasymapcraft_base::{Explain, Message};
use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_engine::{Call, Outcome, ToolError};
use serde_json::{Value, json};

use super::{Choice, Editor, ExportFormat};
use crate::i18n::{message, tr, trf};
use crate::jobs::{Done, Job};

/// The current view as an export crop, or why it cannot be one.
enum ViewCrop {
    Ready([String; 4]),
    NotReady,
    OffMap,
    NoMap,
}

impl Editor {
    // ---- jobs -------------------------------------------------------------------------------

    /// Exports the map with the export sheet's choices to a file the user picks.
    pub fn export(&mut self) {
        let format = self.export_format();
        let suggested = self.export_name(format);
        let named = match self.host.dialogs.export_to(format, &suggested) {
            Choice::Chosen(path) => super::names::Named::new(path, format.extension()),
            Choice::Cancelled | Choice::Later => return,
            Choice::Failed(why) => return self.export_refusal(trf("Nothing was exported: {why}", &[("why", &why)])),
        };
        let mut params = json!({ "out": named.path });
        if format == ExportFormat::Vtt {
            let of = self.export.vtt;
            (params["notes"], params["grid"]) = (json!(of.notes), json!(of.grid));
            params["secret_doors"] = json!(if of.secret_doors { "door" } else { "wall" });
        } else {
            (params["text"], params["decorations"]) = (json!(self.export.text), json!(self.export.decorations && !self.on_battle_map()));
        }
        if self.export_by_cell() {
            let Ok(px) = self.export.px_per_cell.trim().parse::<u32>() else {
                return self.export_refusal(tr("The pixels per cell must be a whole number."));
            };
            params["px_per_cell"] = json!(px);
        } else if let Some(preset) = self.export.preset.filter(|_| format.takes_preset()) {
            params["preset"] = json!(preset.name());
            if format == ExportFormat::Png && preset.is_print() {
                let Ok(dpi) = self.export.dpi.trim().parse::<u32>() else {
                    return self.export_refusal(tr("The resolution must be a whole number of dots per inch."));
                };
                params["dpi"] = json!(dpi);
            }
        } else if matches!(format, ExportFormat::Png | ExportFormat::Glb) {
            let Ok(width) = self.export.width.trim().parse::<u32>() else {
                return self.export_refusal(tr("The width must be a whole number of pixels."));
            };
            params["width"] = json!(width);
        }
        if self.export.crop {
            match self.export_crop() {
                Ok([x0, y0, x1, y1]) => params["area"] = json!({"x0": x0, "y0": y0, "x1": x1, "y1": y1}),
                Err(why) => return self.export_refusal(why),
            }
        }
        self.export_named(format.tool(), params, named);
    }

    /// The crop fields as `x0, y0, x1, y1` in map units, or what is wrong with them.
    fn export_crop(&self) -> Result<[f64; 4], &'static str> {
        let [x, y, w, h] = self.export.area.each_ref().map(|n| n.trim().parse::<f64>());
        let (Ok(x), Ok(y), Ok(w), Ok(h)) = (x, y, w, h) else {
            return Err(tr("The crop needs numbers for X, Y, width and height in map units."));
        };
        let corners = [x, y, x + w, y + h];
        if corners.iter().all(|n| n.is_finite()) { Ok(corners) } else { Err(tr("The crop needs finite numbers in map units.")) }
    }

    /// Whether the map open is a Battle map.
    pub(crate) fn on_battle_map(&self) -> bool {
        self.session.map().is_some_and(|m| m.kind() == fantasymapcraft_doc::MapKind::Battle)
    }

    /// The format chosen, or PNG while a virtual tabletop's is and the map has no walls to write.
    pub(crate) fn export_format(&self) -> ExportFormat {
        if self.export.format == ExportFormat::Vtt && !self.on_battle_map() { ExportFormat::Png } else { self.export.format }
    }

    /// Whether the export is sized in pixels a cell: on a Battle map, chosen in a format that takes it (not a 3D
    /// model) or always for a virtual tabletop. The engine widens the area to whole cells, which the result says.
    pub(crate) fn export_by_cell(&self) -> bool {
        match self.export_format() {
            ExportFormat::Glb => false,
            ExportFormat::Vtt => true,
            _ => self.export.by_cell && self.on_battle_map(),
        }
    }

    /// What a virtual tabletop would see of the map as it is, while the Export sheet offers that: for the sheet to
    /// say and the canvas to draw. Worked out again only when the map or the choices it depends on change.
    pub(crate) fn sighted(&mut self) -> Option<std::sync::Arc<crate::canvas::sight::Seen>> {
        use fantasymapcraft_engine::tools::{MapRect, export::vtt};
        if self.sheet != Some(super::Sheet::Export) || self.export_format() != ExportFormat::Vtt {
            self.sight = None;
            return None;
        }
        // The committed map, which is what an export writes.
        let (map, view) = (self.session.map()?, self.session.committed_view());
        let crop = if self.export.crop { Some(self.export_crop()) } else { None };
        let key = crate::canvas::sight::Key { view, secret_doors: self.export.vtt.secret_doors, crop };
        if self.sight.as_ref().is_none_or(|s| s.key != key) {
            let secret = if key.secret_doors { vtt::SecretDoors::Door } else { vtt::SecretDoors::Wall };
            let asked = crop.transpose().map_err(Message::new);
            let of = asked.and_then(|asked| {
                let seen = vtt::seen(map, asked.map(|[x0, y0, x1, y1]| MapRect { x0, y0, x1, y1 }), secret).map_err(|e| e.message())?;
                let warnings = vtt::warnings(map, &seen.1);
                Ok(crate::canvas::sight::Told { area: seen.0, sight: seen.1, warnings })
            });
            self.sight = Some(std::sync::Arc::new(crate::canvas::sight::Seen { key, of }));
        }
        self.sight.clone()
    }

    /// Nothing was exported, or not all of it: `why`, with what to do, is said at once and stays
    /// at the top of the Export sheet (behind a button of the status line while that is closed)
    /// until the next export starts or the sheet is closed (#650).
    pub(crate) fn export_refusal(&mut self, why: impl Into<String>) {
        let why = why.into();
        self.export.result = None;
        self.export.failed = Some(why.clone());
        self.export.failed_fresh = true;
        self.warn(why);
    }

    /// Says why a choice of the sheet could not be taken; no export failed.
    fn export_note(&mut self, why: impl Into<String>) {
        let why = why.into();
        self.export.result = Some(why.clone());
        self.warn(why);
    }

    /// Why the job called `title` failed and what the user can do about it.
    fn job_failure(&mut self, title: &'static str, error: &ToolError) -> String {
        let failed = |why: &str| trf("{job} failed: {why}", &[("job", tr(title)), ("why", why)]);
        let advice = match error {
            ToolError::OverBudget { needed, .. } => {
                let mb = |bytes: u64| bytes.div_ceil(1_000_000).to_string();
                let free = self.session.cache_allowance();
                return failed(&trf(
                    "it needs about {needed} MB of memory and {free} MB is free, so nothing was written. Export a smaller area (Crop) or another format, or save the map and open it again, which frees what its undo history holds.",
                    &[("needed", &mb(*needed)), ("free", &mb(free))],
                ));
            }
            ToolError::File { .. } => Some(tr("Choose another folder or file name and export again.")),
            ToolError::Failed(_) => Some(tr("Export a smaller area (Crop) or another format.")),
            // The others say what to change.
            _ => None,
        };
        let why = failed(&message(&error.message()));
        advice.map_or(why.clone(), |a| format!("{why} {a}"))
    }

    pub(crate) fn export_current_view(&mut self) {
        match self.view_crop() {
            ViewCrop::Ready(area) => {
                self.export.crop = true;
                self.export.area = area;
                self.export.crop_seeded = true;
                self.say(tr("The export crop now uses the current view."));
            }
            ViewCrop::NotReady => self.export_note(tr("The current view is not ready. Enter a crop in map units.")),
            ViewCrop::OffMap => self.export_note(tr("The current view does not overlap the map. Enter a crop in map units.")),
            ViewCrop::NoMap => {}
        }
    }

    /// Fills the crop fields the first time Crop is shown for the map now open, from the
    /// current view as "Use the current view" does; a view that is not ready or does not
    /// overlap the map fills the whole map's area instead, and says nothing (#629). Fields
    /// filled or typed for a map are never overwritten on it; another map starts unseeded.
    pub(crate) fn seed_export_crop(&mut self) {
        if !self.export.crop || self.export.crop_seeded {
            return;
        }
        let area = match self.view_crop() {
            ViewCrop::Ready(area) => Some(area),
            ViewCrop::NotReady | ViewCrop::OffMap => self.whole_map_area(),
            ViewCrop::NoMap => None,
        };
        if let Some(area) = area {
            self.export.area = area;
            self.export.crop_seeded = true;
        }
    }

    /// The whole map's area as crop fields (X, Y, width, height in map units).
    fn whole_map_area(&self) -> Option<[String; 4]> {
        let map = self.session.map()?;
        let extent = map.meta().extent;
        let (lo_x, lo_y) = extent.min().to_mu();
        let (hi_x, hi_y) = extent.max().to_mu();
        Some([lo_x.0, lo_y.0, hi_x.0 - lo_x.0, hi_y.0 - lo_y.0].map(|n| n.to_string()))
    }

    /// The current view as a crop, clamped to the map: the one path "Use the current view"
    /// and a first Crop both take.
    fn view_crop(&self) -> ViewCrop {
        let Some(map) = self.session.map() else { return ViewCrop::NoMap };
        let extent = map.meta().extent;
        let (lo_x, lo_y) = extent.min().to_mu();
        let (hi_x, hi_y) = extent.max().to_mu();
        let on = self.canvas.on_screen();
        if !on.scale.is_finite() || on.scale <= 0.0 || !on.rect.is_positive() {
            return ViewCrop::NotReady;
        }
        let a = on.map(on.rect.min);
        let b = on.map(on.rect.max);
        let x = a[0].max(lo_x.0);
        let y = a[1].max(lo_y.0);
        let w = b[0].min(hi_x.0) - x;
        let h = b[1].min(hi_y.0) - y;
        if w <= 0.0 || h <= 0.0 {
            return ViewCrop::OffMap;
        }
        ViewCrop::Ready([x, y, w, h].map(|n| n.to_string()))
    }

    /// Starts the job `tool` off the frame: admitted against this session's memory budget, with
    /// the committed map pinned and its working memory reserved here until it finishes; the
    /// thread gets only the pinned map and what the job reads (`Registry::prepare_job`).
    pub(super) fn start_job(&mut self, tool: &'static str, params: Value) {
        if self.job.is_some() {
            return self.export_note(tr("An export is already running: wait for it or cancel it."));
        }
        if self.session.map().is_none() {
            return self.export_refusal(tr("There is no map to export."));
        }
        let title = self.registry.get(tool).map_or(tool, |s| s.title);
        let authority = self.authority();
        let cancel = CancelToken::new();
        let call = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
        self.export.request = Some((tool, params.clone()));
        match self.registry.prepare_job(&mut self.session, tool, params, &call) {
            Ok(prepared) => {
                self.export.result = None;
                self.export.failed = None;
                self.export.job_adoption = self.adoptions;
                self.job = Some(Job::start(prepared, title, authority));
                // The reservation changes what the canvas may keep.
                self.canvas.allowance_for = None;
                self.say(trf("{job} started.", &[("job", tr(title))]));
            }
            Err(r) => {
                let why = self.job_failure(title, &r.error);
                self.export_refusal(why);
            }
        }
    }

    /// What `job` came to, once it has ended. A job that needs more memory than it was given gets
    /// it from the session's budget, once, the canvas's caches given up for it before it runs
    /// again (they are drawn again as the job ends, #650).
    pub(super) fn job_ended(&mut self, job: &mut Job) -> Option<Result<Box<Outcome>, ToolError>> {
        Some(match job.poll()? {
            // By the user, or as its map was replaced or closed (`close_map_inner`).
            Done::NeedsRoom(..) if job.is_cancelled() => Err(ToolError::Cancelled),
            Done::NeedsRoom(prepared, needed) if !job.resumed() => match self.session.widen_job(*prepared, needed) {
                Ok(prepared) => {
                    self.canvas.set_allowance(self.session.cache_allowance());
                    self.canvas.allowance_for = None;
                    job.resume(prepared);
                    return None;
                }
                Err(error) => Err(error),
            },
            Done::NeedsRoom(prepared, needed) => Err(ToolError::OverBudget { needed, budget: prepared.memory().allowance }),
            Done::Finished(outcome) => Ok(outcome),
            Done::Refused(error) => Err(error),
        })
    }

    /// Takes a finished job's result.
    pub(crate) fn poll_job(&mut self) {
        let Some(mut job) = self.job.take() else { return };
        let title = job.title;
        let previous = self.export.job_adoption != self.adoptions || self.session.map().is_none();
        let Some(done) = self.job_ended(&mut job) else {
            self.job = Some(job);
            return;
        };
        self.canvas.allowance_for = None;
        if previous {
            match done {
                Ok(outcome) => {
                    let out = outcome.value.get("out").and_then(Value::as_str).unwrap_or_default();
                    self.say(trf("An export of the previous map finished: {out}.", &[("out", out)]));
                }
                Err(error) => {
                    let why = trf("An export of the previous map failed: {why}", &[("why", &message(&error.message()))]);
                    // Closing the map stopped it: announced, and not a failure to keep showing.
                    if error == ToolError::Cancelled { self.warn(why) } else { self.export_refusal(why) }
                }
            }
            return;
        }
        match done {
            Ok(outcome) => {
                let out = outcome.value.get("out").and_then(Value::as_str).unwrap_or_default().to_owned();
                let notices: Vec<String> = outcome.notices.iter().map(|n| self.told(n)).collect();
                // A browser may give a download another name than the one asked for.
                let head = if self.host.dialogs.written_is_kept() {
                    trf("{job}: written to {out}.", &[("job", tr(title)), ("out", &out)])
                } else {
                    trf("{job}: given to your browser as a download, {out}.", &[("job", tr(title)), ("out", &out)])
                };
                if let Some(format) = outcome.value.get("format").and_then(Value::as_str) {
                    self.export.last = Some((format.to_uppercase(), out));
                }
                let result = std::iter::once(head).chain(notices).collect::<Vec<_>>().join(" ");
                self.export.result = Some(result.clone());
                self.say(result);
            }
            // Asked for, so not a failure.
            Err(ToolError::Cancelled) => {
                let result = trf("{job} was cancelled, so nothing was written.", &[("job", tr(title))]);
                self.export.result = Some(result.clone());
                self.say(result);
            }
            Err(error) => {
                let why = self.job_failure(title, &error);
                self.export_refusal(why);
            }
        }
    }

    /// The latest export job request, including requests refused by the engine (headless tests).
    pub fn export_request(&self) -> Option<(&'static str, &Value)> {
        self.export.request.as_ref().map(|(tool, params)| (*tool, params))
    }

    /// Whether a job is running.
    pub fn job_running(&self) -> bool {
        self.job.is_some()
    }

    /// Waits at most `within` for the job's run under way to end (tests): whether it has. The
    /// next frame takes how it ended.
    #[doc(hidden)]
    pub fn wait_for_job_run(&mut self, within: std::time::Duration) -> bool {
        self.job.as_mut().is_some_and(|job| job.wait(within))
    }
}
