//! The app's settings ([`AppSettings`]): how a person wants the app to look and work. They belong to the app, not to a map:
//! the registry holds one copy ([`crate::Registry::settings`]) whatever map is open, `settings.set` changes one by its dotted
//! key, and a host that keeps settings between sessions says so and writes them ([`SettingsCell::keep`]). A change is no
//! step in a map's history.

use std::sync::{Arc, PoisonError, RwLock};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::error::ToolError;

/// The colours the editor is drawn in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    /// Paper or Studio dark, as the system is light or dark.
    #[default]
    System,
    /// The mockups' light theme.
    Paper,
    StudioDark,
    /// Black on white, with no greys between.
    ContrastLight,
    /// White on black, with yellow for what is chosen.
    ContrastDark,
}

impl Theme {
    pub const ALL: [Theme; 5] = [Theme::System, Theme::Paper, Theme::StudioDark, Theme::ContrastLight, Theme::ContrastDark];

    /// Its name, in English (a translation key).
    pub fn english(self) -> &'static str {
        match self {
            Theme::System => "Same as the system",
            Theme::Paper => "Paper (light)",
            Theme::StudioDark => "Studio (dark)",
            Theme::ContrastLight => "High contrast (light)",
            Theme::ContrastDark => "High contrast (dark)",
        }
    }

    /// The colours it is on a system that is dark, light or, `None`, does not say: light then.
    pub fn drawn(self, system_dark: Option<bool>) -> Theme {
        match self {
            Theme::System if system_dark == Some(true) => Theme::StudioDark,
            Theme::System => Theme::Paper,
            chosen => chosen,
        }
    }
}

/// The sizes of text, in percent: everything but the map grows with it.
pub const TEXT_SIZES: [u8; 5] = [100, 125, 150, 175, 200];

/// How the editor looks and moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub theme: Theme,
    /// One of [`TEXT_SIZES`].
    #[serde(deserialize_with = "text_size")]
    pub text_size: u8,
    /// Nothing slides, fades or blinks.
    pub less_motion: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Appearance { theme: Theme::default(), text_size: TEXT_SIZES[0], less_motion: false }
    }
}

fn text_size<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let size = u8::deserialize(d)?;
    if TEXT_SIZES.contains(&size) { Ok(size) } else { Err(serde::de::Error::custom("not one of the sizes of text")) }
}

/// The language the editor speaks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    /// The system's, where there is a translation for it; English where there is none.
    #[default]
    System,
    En,
    De,
    Es,
    Fi,
    Fr,
    Sv,
    Uk,
    #[serde(rename = "zh-hans")]
    ZhHans,
    /// English with marks round each text that can be translated, to find the ones that cannot: development builds only
    /// (another build shows English).
    Pseudo,
}

/// What is neither the looks nor a tool's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    pub language: Language,
}

/// Whether the program looks for newer versions of itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Updates {
    /// Once a day, soon after a start; off, nothing is asked before the person asks.
    pub at_start: bool,
    /// The version the person wants to hear no more of.
    pub skipped: Option<String>,
}

impl Default for Updates {
    fn default() -> Self {
        Updates { at_start: true, skipped: None }
    }
}

/// Where the person looks for packages besides the project's own list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Packages {
    /// Addresses as the person gave them. The program goes to each, so only the person adds one, in the window: `settings.set` refuses it
    /// ([`SettingsCell::set_package_addresses`]).
    pub addresses: Vec<String>,
}

/// The most addresses there can be.
pub const MAX_PACKAGE_ADDRESSES: usize = 20;

/// The section `settings.set` does not change.
const BY_HAND: &str = "packages";

/// Every setting. A file's section that cannot be read gives that section's defaults, and what a file has that this version
/// does not know stays in it (`craft-settings`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub appearance: Appearance,
    pub general: General,
    pub updates: Updates,
    pub packages: Packages,
}

impl craft_settings::Settings for AppSettings {
    const APP_ID: &'static str = "fantasymapcraft";
    const SCHEMA_VERSION: u32 = 1;
}

impl AppSettings {
    /// These settings with the one at the dotted `key` changed to `value`, and what it was.
    pub fn with(&self, key: &str, value: &Value) -> Result<(AppSettings, Value), ToolError> {
        if key.split('.').next() == Some(BY_HAND) {
            return Err(crate::invalid!("key", "is changed by a person only, in the window of Asset packages"));
        }
        let unreadable = || ToolError::internal("The settings could not be read.");
        let mut all = serde_json::to_value(self).map_err(|_| unreadable())?;
        let at = format!("/{}", key.replace('.', "/"));
        let slot = all.pointer_mut(&at).filter(|v| !v.is_object()).ok_or_else(|| crate::invalid!("key", "is not a setting of this version"))?;
        let before = std::mem::replace(slot, value.clone());
        let after = serde_json::from_value(all).map_err(|_| crate::invalid!("value", "is not one this setting can have"))?;
        Ok((after, before))
    }
}

impl AppSettings {
    /// `onto` with what differs between `before` and these settings: what was changed here, and nothing that was not.
    pub fn changes_since(&self, before: &AppSettings, onto: &AppSettings) -> AppSettings {
        fn put(now: &Value, before: &Value, onto: &mut Value) {
            if let (Value::Object(now), Value::Object(before), Value::Object(onto)) = (now, before, &mut *onto) {
                for (key, value) in now {
                    if let (Some(before), Some(onto)) = (before.get(key), onto.get_mut(key)) {
                        put(value, before, onto);
                    }
                }
            } else if now != before {
                *onto = now.clone();
            }
        }
        let json = |s: &AppSettings| serde_json::to_value(s);
        let (Ok(now), Ok(was), Ok(mut after)) = (json(self), json(before), json(onto)) else { return self.clone() };
        put(&now, &was, &mut after);
        let mut after: AppSettings = serde_json::from_value(after).unwrap_or_else(|_| self.clone());
        // What was added here and what was taken away, beside what another window added.
        let [now, before, theirs] = [self, before, onto].map(|s| &s.packages.addresses);
        let kept = theirs.iter().filter(|a| now.contains(a) || !before.contains(a));
        let added = now.iter().filter(|a| !before.contains(a) && !theirs.contains(a));
        after.packages.addresses = kept.chain(added).cloned().collect();
        after
    }
}

#[derive(Debug, Default)]
struct Held {
    settings: AppSettings,
    kept: bool,
}

/// The app's one copy of its settings: clones share it. The lock is held only to copy or replace the value (a `RwLock`, as
/// `export.again`'s slot).
#[derive(Clone, Debug, Default)]
pub struct SettingsCell(Arc<RwLock<Held>>);

impl SettingsCell {
    pub fn get(&self) -> AppSettings {
        self.0.read().unwrap_or_else(PoisonError::into_inner).settings.clone()
    }

    /// Starts from what a host read.
    pub fn start(&self, settings: AppSettings) {
        self.0.write().unwrap_or_else(PoisonError::into_inner).settings = settings;
    }

    /// Whether a host writes what the settings become: where none does, or it cannot, a change holds until the program
    /// ends, and `settings.set` says so.
    pub fn keep(&self, kept: bool) {
        self.0.write().unwrap_or_else(PoisonError::into_inner).kept = kept;
    }

    /// The addresses the person looks for packages at, as they have them now: for the window alone, no command does this.
    pub fn set_package_addresses(&self, addresses: Vec<String>) {
        self.0.write().unwrap_or_else(PoisonError::into_inner).settings.packages.addresses = addresses;
    }

    /// Changes one setting: what it was, and whether the host keeps it.
    pub(crate) fn set(&self, key: &str, value: &Value) -> Result<(Value, bool), ToolError> {
        let mut held = self.0.write().unwrap_or_else(PoisonError::into_inner);
        let (after, before) = held.settings.with(key, value)?;
        held.settings = after;
        Ok((before, held.kept))
    }
}
