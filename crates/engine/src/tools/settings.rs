//! `settings.set`: one app setting ([`crate::settings`]). Settings are not map content: the change needs no map, is no step
//! in its history, and holds for whatever map is open.

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::ToolError;
use crate::settings::SettingsCell;
use crate::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec};
use crate::tx::{Authority, ReadWriteSet, Tx};

/// The longest setting key, in bytes.
pub const MAX_KEY: usize = 128;

/// The command's id.
pub const SET: &str = "settings.set";

/// Said with a change no host keeps ([`SettingsCell::keep`]).
pub const NOT_KEPT: &str = "This setting holds only until this program ends.";

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: SET,
    title: "Change setting",
    summary: "Changes one app setting, by its dotted key, to a JSON value: appearance.theme (\"system\", \"paper\", \"studio_dark\", \"contrast_light\" or \"contrast_dark\"), appearance.text_size (100, 125, 150, 175 or 200 percent), appearance.less_motion (true or false), general.language (\"system\", \"en\", \"de\", \"es\", \"fi\", \"fr\", \"sv\", \"uk\" or \"zh-hans\", English being shown for one with no translation yet, or \"pseudo\" in a development build), updates.at_start (true or false: whether the desktop app looks for a newer version once a day) or updates.skipped (a version it says no more of, or null).",
    beginner: "Change a preference.",
    area: Area::Settings,
    modes: ModeSet::ALL,
    effects: Effects::SETTINGS,
    params: Params::of::<SetSetting>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps: ReadWriteSet::none,
    run: through_registry,
}];

/// `settings.set`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetSetting {
    /// Lower-case words of letters, digits and `_`, joined by dots; at most 128 bytes.
    pub key: String,
    /// New JSON value for this setting; must match its type and range.
    pub value: Value,
}

impl ParamType for SetSetting {
    fn check(&self) -> Result<(), ToolError> {
        let word_ok = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if self.key.len() > MAX_KEY || !self.key.split('.').all(word_ok) {
            return Err(crate::invalid!("key", "must be lower-case words joined by dots, at most 128 bytes"));
        }
        Ok(())
    }
}

/// The registry runs it on the settings it holds ([`set`]): they are no session's.
fn through_registry(_: &mut Tx<'_>, _: &Authority, _: &Value) -> Result<Outcome, ToolError> {
    Err(ToolError::internal("Settings are changed through the registry."))
}

/// Runs the command, its parameters already checked. As for a query, an invocation id is not recorded: done twice, it
/// leaves what it did once.
pub(crate) fn set(settings: &SettingsCell, params: &Value) -> Result<Outcome, ToolError> {
    let (key, value) = (params["key"].as_str().unwrap_or_default(), &params["value"]);
    let (before, kept) = settings.set(key, value)?;
    let mut outcome = Outcome::value(json!({ "key": key, "value": value, "before": before, "kept": kept }));
    if !kept {
        outcome.notices.push(fantasymapcraft_base::Message::new(NOT_KEPT));
    }
    Ok(outcome)
}
