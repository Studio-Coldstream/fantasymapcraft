//! The app's settings in the editor: read at launch from the app's data folder, followed every frame (the View menu and a
//! connected program change them by the same command, `settings.set`), and written when they change.

use std::path::Path;
use std::time::Duration;

use fantasymapcraft_base::Explain;
use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_engine::Call;
use fantasymapcraft_engine::settings::{AppSettings, Appearance};
use fantasymapcraft_platform::settings::{LoadReport, Location, SettingsStore};
use serde_json::{Value, json};

use super::{Editor, RecoveryFolders};
use crate::i18n::{message, tr, trf};

/// What of the settings is in their file, and the looks drawn now.
pub(crate) struct Kept {
    written: AppSettings,
    /// When the last write failed, on the host's clock: the next is tried [`AGAIN`] later, and when the editor closes.
    failed: Option<Duration>,
    drawn: Option<(Appearance, Option<bool>)>,
    /// Whether the system is dark, where the host knows better than the window ([`Editor::set_system_theme`]).
    system: Option<SystemTheme>,
}

/// How long after a write that failed the next is tried.
const AGAIN: Duration = Duration::from_secs(10);

/// The settings of an editor without a data folder: in a browser the site's storage keeps them, elsewhere no file does.
pub(super) fn without_a_folder() -> (SettingsStore<AppSettings>, LoadReport) {
    #[cfg(target_arch = "wasm32")]
    let at = Location::Site;
    #[cfg(not(target_arch = "wasm32"))]
    let at = Location::Memory;
    SettingsStore::open(at)
}

fn open(app: Option<&dyn RecoveryFolders>) -> (SettingsStore<AppSettings>, LoadReport) {
    app.map_or_else(without_a_folder, |app| app.settings())
}

/// Whether the system is light or dark; `None` where it does not say.
pub type SystemTheme = Box<dyn Fn(&egui::Context) -> Option<egui::Theme>>;

impl Kept {
    /// Reads the settings into the registry: with what to say where their file had something wrong.
    pub fn load(app: Option<&dyn RecoveryFolders>, registry: &fantasymapcraft_engine::Registry) -> (Self, Option<String>) {
        let (store, report) = open(app);
        registry.settings().start(store.get().clone());
        crate::i18n::speak(crate::i18n::chosen(store.get().general.language));
        registry.settings().keep(store.is_persistent() && !store.is_read_only());
        let mut wrong = Vec::new();
        if let Some(moved) = &report.broken_moved_to {
            wrong.push(trf("Your settings could not be read, so the usual ones are used. The file was kept: {path}", &[("path", &shown(moved))]));
        }
        if !report.section_errors.is_empty() {
            let names: Vec<&str> = report.section_errors.iter().map(|e| e.section.as_str()).collect();
            wrong.push(trf("Some of your settings could not be read, so the usual ones are used for: {names}", &[("names", &names.join(", "))]));
        }
        wrong.extend(report.read_only.as_ref().map(|why| cannot_keep(&why.to_string())));
        (Self { written: store.get().clone(), failed: None, drawn: None, system: None }, (!wrong.is_empty()).then(|| wrong.join(" ")))
    }
}

fn shown(path: &Path) -> String {
    path.display().to_string()
}

fn cannot_keep(why: &str) -> String {
    trf("Your settings cannot be saved, so a change holds until you close the app: {why}", &[("why", why)])
}

impl Editor {
    /// Gives the editor a way to learn whether the system is light or dark, asked every frame (so it may not wait), where the
    /// window library does not know: Linux desktops. It repaints the window itself when that changes.
    pub fn set_system_theme(&mut self, ask: SystemTheme) {
        self.kept.system = Some(ask);
    }

    /// How the editor looks and moves now.
    pub(crate) fn appearance(&self) -> Appearance {
        self.registry.settings().get().appearance
    }

    /// Changes one setting, as any program that connects does.
    pub(crate) fn set_setting(&mut self, key: &str, value: Value) {
        let authority = self.authority();
        let cancel = CancelToken::new();
        let call = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
        let registry = self.registry.clone();
        if let Err(r) = registry.admit(&mut self.session, "settings.set", json!({ "key": key, "value": value }), &call) {
            self.warn(message(&r.message()));
        }
    }

    /// Draws the editor by its settings, says what changed and writes it. At the start of every frame.
    pub(crate) fn follow_settings(&mut self, ctx: &egui::Context) {
        let now = self.registry.settings().get();
        let lang = crate::i18n::chosen(now.general.language);
        if lang != crate::i18n::lang() {
            crate::i18n::speak(lang);
            // It was said in the language before.
            self.said = None;
        }
        let look = now.appearance;
        let system = self.kept.system.as_ref().and_then(|ask| ask(ctx)).or_else(|| ctx.system_theme()).map(|t| t == egui::Theme::Dark);
        if self.kept.drawn != Some((look, system)) {
            crate::theme::show(ctx, &look, system);
            // The system's own change needs no saying: it is not of the editor alone.
            if let Some((before, _)) = self.kept.drawn.replace((look, system)).filter(|(before, _)| *before != look) {
                let mut said = Vec::new();
                if before.theme != look.theme {
                    said.push(trf("Theme: {theme}", &[("theme", tr(look.theme.english()))]));
                    if look.theme == crate::theme::ThemeKind::System && system.is_none() {
                        said.push(tr("Your system does not say whether it is light or dark, so the light theme is used").to_owned());
                    }
                }
                if before.text_size != look.text_size {
                    said.push(trf("Text size: {percent} %", &[("percent", &look.text_size.to_string())]));
                }
                if before.less_motion != look.less_motion {
                    said.push(if look.less_motion { tr("Less motion: on") } else { tr("Less motion: off") }.to_owned());
                }
                self.say(said.join(". "));
            }
        }
        if now != self.kept.written && self.kept.failed.is_none_or(|at| self.host.monotonic.now().saturating_sub(at) >= AGAIN) {
            self.write_settings();
        }
    }

    /// Writes what changed here into the settings' file as it is now: another window may have changed other settings.
    pub(crate) fn write_settings(&mut self) {
        let now = self.registry.settings().get();
        if now == self.kept.written {
            return;
        }
        let (mut store, _) = open(self.host.app.as_deref());
        if !store.is_persistent() {
            self.kept.written = now;
            return;
        }
        let merged = now.changes_since(&self.kept.written, store.get());
        store.set(merged);
        match store.flush() {
            Ok(()) => {
                self.kept.written = now;
                self.kept.failed = None;
                self.registry.settings().keep(true);
            }
            Err(why) => {
                // Said once: the next tries are of the same change.
                if self.kept.failed.replace(self.host.monotonic.now()).is_none() {
                    self.warn(cannot_keep(&why.to_string()));
                }
                self.registry.settings().keep(false);
            }
        }
    }
}
