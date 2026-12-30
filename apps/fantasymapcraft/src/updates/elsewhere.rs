//! Where no copy replaces itself yet (docs/releasing.md says what Windows needs for it): the new version is got from its page.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use craft_update::Stop;
use craft_update::release::Release;
use fantasymapcraft_ui_egui::{ByHand, NotInstalled, UpdateState, UpdateWay as Way};

#[derive(Default)]
pub struct Machine(());

pub struct Restart;

impl Restart {
    pub fn start(self) -> Result<(), String> {
        Ok(())
    }
}

impl Machine {
    pub fn way(&self, _: Option<PathBuf>) -> impl FnOnce(&Release) -> (Way, Option<(Restart, String)>) + Send + 'static {
        // A release put over a trial would leave the person without the copy that opens the trial's maps.
        |_| (Way::ByHand(if fantasymapcraft_ui_egui::MAPS_ARE_DRAFTS { ByHand::Draft } else { ByHand::System }), None)
    }

    pub fn install(&self, _: Release, _: &Path, _: Arc<Stop>) -> impl FnOnce(&dyn Fn(UpdateState)) -> Result<(Restart, String), NotInstalled> + Send + 'static {
        |_| Err(NotInstalled::Other("on this system no copy replaces itself yet".to_owned()))
    }

    pub fn may(&self, _: bool) {}

    pub fn close(&self, _: bool) -> bool {
        true
    }
}

/// This program has shown its first pictures. No version is kept beside another here.
pub fn shown(_: PathBuf) {}

/// Where this program lies.
pub fn program() -> Option<&'static Path> {
    static PROGRAM: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    PROGRAM.get_or_init(|| std::env::current_exe().ok()).as_deref()
}

/// No version is kept beside another here.
pub fn put_back(_: &Path) -> Result<String, String> {
    Err("this is not a version that was kept".to_owned())
}
