//! What the tool refuses, in words for the person running it.

use std::fmt;

use fantasymapcraft_derive::{DeriveError, RenderError};
use fantasymapcraft_geom::GeomError;
use fantasymapcraft_pack::PackError;
use fantasymapcraft_render::ExportError;

#[derive(Debug)]
pub enum Error {
    /// The command line, in words.
    Usage(String),
    /// A theme the tool does not have.
    UnknownTheme { theme: String },
    /// A slot the theme does not have.
    UnknownSlot { theme: String, slot: String },
    /// A generator's geometry step was refused.
    Geom { generator: &'static str, seed: u64, error: GeomError },
    /// A hand-kit primitive refused a generator's input.
    Hand { generator: &'static str, seed: u64, error: crate::hand::HandError },
    /// A generator made a symbol `pack` refuses.
    Symbol { generator: &'static str, seed: u64, error: PackError },
    /// A candidate file `pack` refuses to read.
    Candidate { path: String, error: PackError },
    /// A symbol or sheet index could not be written as TOML.
    Encode(String),
    /// A sheet cannot draw a candidate.
    Sheet(String),
    /// Building or drawing the sheet's display list was refused.
    Draw(String),
    /// `check` could not run.
    Check(String),
    /// `check` ran and found relations broken (its report, in words).
    Broken(String),
    /// A parameter snapshot, or the parameters in it, refused.
    Snapshot(String),
    /// `accept`, `build` or `check <pack>` refused by the record rules (R4 plan §3.5): what was
    /// asked, then each rule broken with its cause.
    Refused { what: String, refusals: Vec<crate::rules::Refusal> },
    /// A file could not be read or written.
    Io { path: String, detail: String },
    /// The lettering face's cut (`font`) could not be made or was refused.
    Font(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Usage(text) => write!(f, "{text}"),
            Error::UnknownTheme { theme } => {
                write!(
                    f,
                    "no theme `{theme}`: the generator themes are the built-in `reference` and `kit` (theme files hold palettes so far: `check palette THEME`); a built pack is named `packs/<id>`"
                )
            }
            Error::UnknownSlot { theme, slot } => write!(f, "theme `{theme}` has no slot `{slot}`"),
            Error::Geom { generator, seed, error } => write!(f, "generator {generator}, seed {seed}: {error}"),
            Error::Hand { generator, seed, error } => write!(f, "generator {generator}, seed {seed}: {error}"),
            Error::Symbol { generator, seed, error } => write!(f, "generator {generator}, seed {seed} made a symbol pack refuses: {error}"),
            Error::Candidate { path, error } => write!(f, "{path}: {error}"),
            Error::Encode(text) | Error::Font(text) | Error::Sheet(text) | Error::Check(text) | Error::Broken(text) | Error::Snapshot(text) => {
                write!(f, "{text}")
            }
            Error::Refused { what, refusals } => {
                write!(f, "{what}: refused by the record rules (R4 plan §3.5), {} finding(s)", refusals.len())?;
                refusals.iter().try_for_each(|r| write!(f, "\n  {r}"))
            }
            Error::Draw(text) => write!(f, "the sheet could not be drawn: {text}"),
            Error::Io { path, detail } => write!(f, "{path}: {detail}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<DeriveError> for Error {
    fn from(e: DeriveError) -> Error {
        Error::Draw(e.to_string())
    }
}

impl From<RenderError> for Error {
    fn from(e: RenderError) -> Error {
        Error::Draw(e.to_string())
    }
}

impl From<ExportError> for Error {
    fn from(e: ExportError) -> Error {
        Error::Draw(e.to_string())
    }
}
