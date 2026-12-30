//! Integration tests of `fantasymapcraft-pack` (one binary, AGENTS.md rule 30).
//!
//! The test pack in `tests/packs/basic/` is our own work, written for these tests (provenance in
//! `ATTRIBUTION.md`).

mod borders;
mod brushes;
mod hostile;
mod items;
mod ledger;
mod list;
mod load;
mod look;
mod outside;
mod recipes;
mod resolve;
mod symbol;
mod theme;
mod vocab;
pub const THEME: &[u8] = include_bytes!("../packs/basic/themes/parchment.toml");

use fantasymapcraft_pack::{Pack, PackLimits};

pub const MANIFEST: &[u8] = include_bytes!("../packs/basic/pack.toml");
pub const LOOK: &[u8] = include_bytes!("../packs/basic/looks/parchment.toml");
pub const PRINT_LOOK: &[u8] = include_bytes!("../packs/basic/looks/parchment-print.toml");
pub const PALETTE: &[u8] = include_bytes!("../packs/basic/palettes/parchment.toml");
pub const PRINT_PALETTE: &[u8] = include_bytes!("../packs/basic/palettes/parchment-print.toml");
pub const PAPER: &[u8] = include_bytes!("../packs/basic/papers/parchment.toml");
pub const BRUSH: &[u8] = include_bytes!("../packs/basic/brushes/land.fill.toml");
pub const HILL: &[u8] = include_bytes!("../packs/basic/symbols/hill.toml");
pub const LEDGER: &[u8] = include_bytes!("../packs/basic/ledger.toml");

/// The basic test pack's files, as a bundle decoder hands them over, without its ledger (so a test
/// can change a file and see the check it is about, not the ledger's hash).
pub fn files() -> Vec<(&'static str, &'static [u8])> {
    vec![
        ("pack.toml", MANIFEST),
        ("themes/parchment.toml", THEME),
        ("looks/parchment.toml", LOOK),
        ("looks/parchment-print.toml", PRINT_LOOK),
        ("palettes/parchment.toml", PALETTE),
        ("palettes/parchment-print.toml", PRINT_PALETTE),
        ("papers/parchment.toml", PAPER),
        ("brushes/land.fill.toml", BRUSH),
        ("symbols/hill.toml", HILL),
    ]
}

/// The basic test pack's files with its ledger.
pub fn ledgered() -> Vec<(&'static str, &'static [u8])> {
    let mut f = files();
    f.push(("ledger.toml", LEDGER));
    f
}

pub fn load(files: &[(&str, &[u8])]) -> Result<Pack, fantasymapcraft_pack::PackError> {
    Pack::load(files, &PackLimits::default())
}

pub fn basic() -> Pack {
    load(&files()).unwrap()
}

/// `files` with the file at `path` replaced by `bytes`.
pub fn with<'a>(files: &[(&'a str, &'a [u8])], path: &'a str, bytes: &'a [u8]) -> Vec<(&'a str, &'a [u8])> {
    files.iter().map(|&(p, b)| if p == path { (p, bytes) } else { (p, b) }).collect()
}

/// UTF-8 text of `bytes` with `from` replaced by `to`.
pub fn edit(bytes: &[u8], from: &str, to: &str) -> Vec<u8> {
    let text = std::str::from_utf8(bytes).unwrap();
    assert!(text.contains(from), "{from:?} not in the file");
    text.replacen(from, to, 1).into_bytes()
}
