//! FantasyMapCraft `platform` (layer 1): the only crate that talks to the operating system.
//!
//! It will own, with a native and a web implementation selected by target:
//!
//! - the implementations of `base::io`'s `Authority` (the user's, and one confined to the
//!   automation roots), and of `base`'s `Clock` and `Parallel`;
//! - a `sync::Mutex` that times out instead of hanging;
//! - the app folders and the recovery folder, advisory locks, and the durable file and folder
//!   primitives the crash protocol is built on.
//!
//! Every other library crate is kept away from `std::fs`, `std::net`, `std::process` and
//! `std::time` by its `clippy.toml`; this one is not.
//!
//! Status: skeleton. Present: `fs`, the native directory capability, its durability per system
//! (roadmap P0b) and its advisory locks (`File::try_lock`, the recovery folder's one writer);
//! `authority`, the user's and the confined authorities and the app-private recovery folders, with
//! what confinement guarantees on each system; the native wall clock (`SystemWallClock`) and
//! [`SystemClock`], the monotonic clock, on every target; [`tab`], a page's files in a browser; [`maps`]. Parallelism is to
//! come.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

/// Native only: the browser build will back `DirCap` with host-provided storage (architecture §4.2).
#[cfg(any(unix, windows))]
pub mod fs;

/// Whole folders put in one another's place, and the room there is, for the program that replaces itself.
#[cfg(any(unix, windows))]
pub mod folders;

/// A folder a person chose, and the files in it.
#[cfg(any(unix, windows))]
pub mod chosen;

#[cfg(unix)]
mod access;

/// The native file authorities: the user's, the automation roots' and the app's private storage.
#[cfg(any(unix, windows))]
pub mod authority;

/// The app's settings file; in a browser they hold while the page is open.
pub mod settings;

pub mod about;
pub mod browser;
pub mod kept;
pub mod maps;
pub mod tab;

/// The system's wall clock ([`fantasymapcraft_base::WallClock`]), from `SystemTime` natively and `web-time`'s in a browser.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemWallClock;

#[cfg(not(target_arch = "wasm32"))]
use std::time::{Instant, SystemTime, UNIX_EPOCH};
#[cfg(target_arch = "wasm32")]
use web_time::{Instant, SystemTime, UNIX_EPOCH};

/// The system's monotonic clock ([`fantasymapcraft_base::Clock`]): `std::time::Instant` natively and
/// `web-time`'s on wasm, measured from the moment the clock was made. For stamping input samples
/// and timing latency, never for document content.
#[derive(Clone, Copy, Debug)]
pub struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    /// A clock whose origin is now.
    pub fn new() -> Self {
        Self { origin: Instant::now() }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl fantasymapcraft_base::Clock for SystemClock {
    fn now(&self) -> std::time::Duration {
        self.origin.elapsed()
    }
}

impl fantasymapcraft_base::WallClock for SystemWallClock {
    fn unix_ms(&self) -> i64 {
        match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(d) => i64::try_from(d.as_millis()).unwrap_or(i64::MAX),
            Err(e) => i64::try_from(e.duration().as_millis()).map_or(i64::MIN, |ms| -ms),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn find_zone(&self) -> Option<fantasymapcraft_base::Zone> {
        // `jiff` keeps what it found for some minutes: a zone changed meanwhile is found by a later search.
        let zone = jiff::tz::TimeZone::try_system().ok().filter(|zone| !zone.is_unknown())?;
        Some(std::sync::Arc::new(move |unix_ms| Some(zone.to_offset(jiff::Timestamp::from_millisecond(unix_ms).ok()?).seconds())))
    }

    #[cfg(target_arch = "wasm32")]
    fn find_zone(&self) -> Option<fantasymapcraft_base::Zone> {
        Some(std::sync::Arc::new(|unix_ms| {
            // Minutes UTC is ahead of the page's time zone; not a number for a time no date has.
            let behind = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(unix_ms as f64)).get_timezone_offset();
            behind.is_finite().then_some((-behind * 60.0) as i32)
        }))
    }
}

/// An optional OFL label face, compiled in when the build is given CRAFT_FONTS_DIR: the unmodified
/// craft-fonts faces of [`LABEL_FONT_HASHES`], and the faces kept here ([`KEPT_FACES`]).
pub struct LabelFont {
    pub family: &'static str,
    pub style: &'static str,
    pub bytes: &'static [u8],
}
include!(concat!(env!("OUT_DIR"), "/label_fonts.rs"));
// The translations of `i18n/`, each as (locale, "", table), which is how craft-i18n takes them. None where a language has none.
include!(concat!(env!("OUT_DIR"), "/translations.rs"));

mod label_font_hashes;
pub use label_font_hashes::{KEPT_FACES, LABEL_FONT_HASHES};

/// What a look into the recovery folders found, by the folders' names (`AppPrivate::recovery_scan`).
#[derive(Debug, Default)]
pub struct RecoveryScan {
    /// Those that hold a map.
    pub maps: Vec<fantasymapcraft_base::io::Name>,
    /// Those that cannot be looked into, and why.
    pub unavailable: Vec<(fantasymapcraft_base::io::Name, fantasymapcraft_base::io::IoRefusal)>,
}
