//! The app's settings file: `config.toml` in the app's data folder, read and written by `craft-settings` (a file that cannot
//! be read is set aside and never stops the app; a write is atomic and leaves a backup; a person's own comments stay). In a
//! browser the same text is kept in the site's own storage.

pub use craft_settings::{LoadReport, Settings};
#[cfg(not(target_arch = "wasm32"))]
pub use craft_settings::{Location, SettingsStore};
#[cfg(target_arch = "wasm32")]
pub use page::{Location, SettingsStore};

#[cfg(any(unix, windows))]
impl crate::authority::AppPrivate {
    /// The settings, with what was wrong in their file.
    pub fn settings<T: Settings>(&self) -> (SettingsStore<T>, LoadReport) {
        SettingsStore::open_at(self.path())
    }
}

/// What of `craft_settings`' store the editor uses, over the browser's storage for the site: the crate has none for a page.
#[cfg(target_arch = "wasm32")]
mod page {
    use craft_settings::{DocumentMut, LoadReport, ReadOnlyReason, Settings, SettingsError, Source, document};

    /// Where the settings are kept.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Location {
        /// Nowhere: they hold while the page is open.
        Memory,
        /// In the site's storage.
        Site,
    }

    fn storage() -> Result<web_sys::Storage, std::io::Error> {
        web_sys::window().and_then(|w| w.local_storage().ok().flatten()).ok_or_else(|| std::io::Error::other("the browser gives this page no storage"))
    }

    /// The settings and where they are kept.
    pub struct SettingsStore<T> {
        kept: bool,
        read_only: Option<String>,
        doc: DocumentMut,
        value: T,
    }

    impl<T: Settings> SettingsStore<T> {
        fn key() -> String {
            format!("{}/config.toml", T::APP_ID)
        }

        /// Opens the settings kept at `location`; never fails: what was wrong is in the report.
        pub fn open(location: Location) -> (Self, LoadReport) {
            let mut report = LoadReport {
                dir: None,
                rule: String::new(),
                source: Source::Defaults,
                broken_moved_to: None,
                section_errors: Vec::new(),
                migrated_from: None,
                read_only: None,
            };
            let mut store = Self { kept: location == Location::Site, read_only: None, doc: document::new_document(T::SCHEMA_VERSION), value: T::default() };
            if store.kept {
                match storage() {
                    Ok(site) => {
                        if let Some(text) = site.get_item(&Self::key()).ok().flatten() {
                            store.read(&text, &site, &mut report);
                        }
                    }
                    Err(e) => report.read_only = Some(ReadOnlyReason::DirUnavailable(e)),
                }
            }
            store.read_only = report.read_only.as_ref().map(ToString::to_string);
            (store, report)
        }

        fn read(&mut self, text: &str, site: &web_sys::Storage, report: &mut LoadReport) {
            let Ok(mut doc) = document::parse(text) else {
                let aside = format!("{}.broken", Self::key());
                match site.set_item(&aside, text) {
                    Ok(()) => report.broken_moved_to = Some(aside.into()),
                    Err(_) => report.read_only = Some(ReadOnlyReason::CannotMoveAside(std::io::Error::other("the browser's storage is full"))),
                }
                return;
            };
            let from = document::schema_version(&doc).unwrap_or(T::SCHEMA_VERSION);
            if from > T::SCHEMA_VERSION {
                report.read_only = Some(ReadOnlyReason::NewerSchema { file: from, app: T::SCHEMA_VERSION });
            }
            for step in from..T::SCHEMA_VERSION {
                if let Err(e) = T::migrate(step, &mut doc) {
                    report.read_only = Some(ReadOnlyReason::Migration(e));
                    return;
                }
                report.migrated_from = Some(from);
            }
            let (value, errors) = document::deserialize_sections::<T>(&doc);
            (self.value, self.doc) = (value, doc);
            report.section_errors = errors;
            report.source = Source::File;
        }

        pub fn get(&self) -> &T {
            &self.value
        }

        pub fn set(&mut self, value: T) {
            self.value = value;
        }

        pub fn is_persistent(&self) -> bool {
            self.kept
        }

        pub fn is_read_only(&self) -> bool {
            self.read_only.is_some()
        }

        /// Writes them, keeping what this version does not know.
        pub fn flush(&mut self) -> Result<(), SettingsError> {
            if let Some(why) = &self.read_only {
                return Err(SettingsError::ReadOnly(why.clone()));
            }
            if !self.kept {
                return Ok(());
            }
            document::merge_into(&mut self.doc, &self.value).map_err(|e| SettingsError::Serialize(e.to_string()))?;
            document::set_schema_version(&mut self.doc, T::SCHEMA_VERSION);
            storage()?.set_item(&Self::key(), &document::render(&self.doc)).map_err(|_| std::io::Error::other("the browser's storage is full"))?;
            Ok(())
        }
    }
}
