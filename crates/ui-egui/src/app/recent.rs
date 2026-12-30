//! Desktop-local recent maps (D179). No engine, CLI or MCP state is stored here.
//! Reads reject paths over 4 KiB and titles over 1 KiB (UTF-8 bytes).
use super::{Editor, RecoveryFolders};
use crate::i18n::{tr, trf};
use fantasymapcraft_base::io::{PathRequest, RefusalKind};
use fantasymapcraft_platform::maps::RecentMaps;
use serde_json::{Value, json};

const MAX_RECENT: usize = 50;

/// One row of Your maps (#656): the file's name (with its extension, as on disk), where it is,
/// and the title recorded for it when it came from the recent list (`None` for a maps-folder
/// file, whose title is read only when its preview is drawn). The row is labelled by the file
/// name; the recorded title is shown with it in the row's detail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ListedMap {
    pub name: String,
    pub path: String,
    pub title: Option<String>,
}

#[derive(Default)]
pub(crate) struct Recent {
    storage: Option<RecentMaps>,
    entries: Vec<Value>,
    pub notice: Option<String>,
    pub folder_notice: Option<String>,
    missing: Vec<String>,
    pub announced_notice: Option<String>,
    probe: Option<crate::jobs::Worker<(u64, Vec<String>)>>,
    pending: Option<Vec<String>>,
    generation: u64,
    /// Probes started (tests).
    pub(crate) probes_started: u64,
}

impl Recent {
    pub fn load(app: Option<&dyn RecoveryFolders>) -> Self {
        let Some(app) = app else { return Self::default() };
        let storage = match app.recent_maps() {
            Ok(None) => return Self::default(),
            Ok(Some(s)) => s,
            Err(_) => return Self { notice: Some(tr("Recent maps could not be read; the list is empty.").into()), ..Self::default() },
        };
        let bytes = match storage.read() {
            Err(e) if e.kind() == RefusalKind::NotFound => return Self { storage: Some(storage), ..Self::default() },
            other => other.ok(),
        };
        let entries = bytes.and_then(|b| serde_json::from_slice::<Vec<Value>>(&b).ok()).filter(|entries| {
            entries.len() <= MAX_RECENT
                && entries.iter().all(|e| {
                    e["path"].as_str().is_some_and(|p| p.len() <= 4096 && std::path::Path::new(p).is_absolute())
                        && e["title"].as_str().is_some_and(|s| s.len() <= 1024)
                        && e["seen"].as_str().is_some_and(|s| s.parse::<jiff::Timestamp>().is_ok())
                })
        });
        let notice = entries.is_none().then(|| tr("Recent maps could not be read; the list is empty.").to_owned());
        Self { storage: Some(storage), entries: entries.unwrap_or_default(), notice, ..Self::default() }
    }

    fn write(&mut self) {
        let result = serde_json::to_vec(&self.entries).ok().and_then(|b| self.storage.as_ref().map(|s| s.write(&b)));
        if matches!(result, Some(Ok(()))) {
            self.notice = None;
        } else {
            self.notice = Some(tr("Recent maps could not be saved. Your map file is unaffected.").into());
        }
    }
}

impl Editor {
    fn canonical_recent(&self, path: &str) -> String {
        self.host.app.as_ref().and_then(|app| app.canonical_map_path(path).ok()).unwrap_or_else(|| path.to_owned())
    }

    pub(crate) fn remember_map(&mut self) {
        let Some(path) = self.path().map(str::to_owned) else { return };
        let title = self.session.map().map(|m| m.meta().title.clone()).unwrap_or_default();
        self.remember_written_map(&path, &title);
    }

    pub(crate) fn remember_written_map(&mut self, path: &str, title: &str) {
        self.restart_opens(path);
        if self.recent.storage.is_none() {
            return;
        }
        let Some(app) = self.host.app.as_ref() else { return };
        let Ok(path) = app.canonical_map_path(path) else {
            self.recent.notice = Some(tr("Recent maps could not be saved. Your map file is unaffected.").into());
            return;
        };
        let Ok(seen) = jiff::Timestamp::from_millisecond(self.host.clock.unix_ms()) else {
            self.recent.notice = Some(tr("Recent maps could not be saved. Your map file is unaffected.").into());
            return;
        };
        let old = std::mem::take(&mut self.recent.entries);
        self.recent.entries = old.into_iter().filter(|e| e["path"].as_str().is_none_or(|p| p != path)).collect();
        self.recent.entries.insert(0, json!({"path": path, "title": title, "seen": seen.to_string()}));
        self.recent.entries.truncate(MAX_RECENT);
        self.clear_missing_map(&path);
        self.recent.write();
        self.screen.invalidate_maps();
    }

    /// Worker results are cached; unknown paths are shown as present.
    pub(crate) fn recent_probe_bytes(&self) -> u64 {
        // Two bounded batches (running/result and pending), each <= 50 paths of <= 4 KiB,
        // plus Vec/String headers and worker/channel overhead. Keep counting a hung worker.
        if self.recent.probe.is_some() || self.recent.pending.is_some() { 512 * 1024 } else { 0 }
    }

    pub(crate) fn poll_recent_probes(&mut self, ctx: &egui::Context) {
        if let Some(answer) = self.recent.probe.as_ref().and_then(crate::jobs::Worker::poll) {
            self.recent.probe = None;
            if let Ok((generation, missing)) = answer
                && generation == self.recent.generation
            {
                self.recent.missing =
                    missing.into_iter().filter(|p| self.path() != Some(p.as_str()) && self.picture.file_answer(p) != super::preview::Answer::Shown).collect();
            }
            ctx.request_repaint();
        }
        if self.host.memory.budget < 512 * 1024 {
            self.recent.pending = None;
            return;
        }
        if self.recent.probe.is_none()
            && let Some(paths) = self.recent.pending.take()
            && !paths.is_empty()
        {
            let files = self.host.files.clone();
            let generation = self.recent.generation;
            match crate::jobs::Worker::start_waking("recent map probes", ctx.clone(), move |cancel| {
                let mut missing = Vec::new();
                for path in paths {
                    if cancel.is_cancelled() {
                        break;
                    }
                    if PathRequest::new(&path).and_then(|r| files.open_read(&r)).is_err_and(|e| e.kind() == RefusalKind::NotFound) {
                        missing.push(path);
                    }
                }
                (generation, missing)
            }) {
                Ok(worker) => {
                    self.recent.probes_started += 1;
                    self.recent.probe = Some(worker);
                }
                Err(why) => self.warn(why),
            }
        }
        // No timed repaint while a probe runs (#438): start_waking asks for a frame after the
        // worker hands its result back (or ends without one), and that frame takes it above.
        // A probe stuck on a dead disk therefore asks for nothing until it answers.
    }

    pub(crate) fn clear_missing_map(&mut self, path: &str) {
        self.recent.missing.retain(|p| p != path);
    }

    /// Reads the last completed probe batch.
    pub(crate) fn map_missing(&self, path: &str) -> bool {
        self.recent.missing.iter().any(|p| p == path)
    }

    pub(crate) fn is_recent_map(&self, path: &str) -> bool {
        self.recent.entries.iter().any(|e| e["path"].as_str() == Some(path))
    }

    pub(crate) fn remove_recent_map(&mut self, path: &str) {
        if !self.map_missing(path) {
            return;
        }
        let next = self.screen.listed.as_ref().and_then(|r| r.as_ref().ok()).and_then(|rows| {
            let index = rows.iter().position(|row| row.path == path)?;
            rows.get(index + 1).or_else(|| index.checked_sub(1).and_then(|i| rows.get(i))).map(|row| row.path.clone())
        });
        self.recent.entries.retain(|e| e["path"].as_str() != Some(path));
        self.recent.write();
        self.screen.invalidate_maps();
        self.screen.focus_recent(next);
        self.say(tr("Missing map removed from the recent list."));
    }

    pub(crate) fn listed_maps(&mut self) -> Result<Vec<ListedMap>, String> {
        self.recent.missing.clear();
        self.recent.generation = self.recent.generation.wrapping_add(1);
        if let Some(worker) = &self.recent.probe {
            worker.cancel();
        }
        let probe_paths: Vec<String> =
            self.recent.entries.iter().filter_map(|e| e["path"].as_str()).filter(|p| p.len() <= 4096).take(MAX_RECENT).map(str::to_owned).collect();
        // Nothing to probe: no worker starts for an empty list (#438).
        self.recent.pending = (!probe_paths.is_empty()).then_some(probe_paths);
        let mut rows = Vec::new();
        let mut paths = Vec::new();
        for entry in &self.recent.entries {
            if let Some(path) = entry["path"].as_str() {
                let canonical = path.to_owned();
                if paths.contains(&canonical) {
                    continue;
                }
                paths.push(canonical);
                // #656: the row is labelled by the file's own name, never by the recorded title:
                // a map saved as `UT5.fmap` with the default title was listed as "Untitled".
                // The title is kept for the row's detail, where it shows when it differs from
                // the file name and is not the default.
                let name = std::path::Path::new(path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| fantasymapcraft_platform::maps::display_map_path(path));
                let title = entry["title"].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
                rows.push(ListedMap { name, path: path.to_owned(), title });
            }
        }
        let maps = match &self.maps {
            Some(Ok(maps)) => maps.listed(),
            Some(Err(why)) => Err(trf("Your maps folder could not be opened: {why}", &[("why", why)])),
            None if super::IN_A_PAGE => Err(tr("Maps you save go where your browser puts downloads. Choose Open a map to go on with one.").into()),
            None => Err(tr("This editor has no data folder, so it has no maps folder to list.").into()),
        };
        self.recent.folder_notice = maps.as_ref().err().cloned();
        match maps {
            Ok(maps) => {
                for (name, path) in maps {
                    let canonical = self.canonical_recent(&path);
                    if !paths.contains(&canonical) {
                        paths.push(canonical);
                        rows.push(ListedMap { name, path, title: None });
                    }
                }
            }
            Err(why) if rows.is_empty() => return Err(why),
            Err(_) => {}
        }
        Ok(rows)
    }
}
