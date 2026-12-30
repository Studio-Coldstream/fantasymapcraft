//! Which symbols of a pack were drawn anew in the place of the earlier drawings of their ids: `pipelines/redrawn/<pack>.toml`,
//! written by hand.
//!
//! A map can name a symbol by its exact drawing. Once a newer version of the pack draws that symbol otherwise, the map's is shown
//! by the new drawing only where the pack's ledger declares it (`replaces`, `pack::ledger`), and it does so only for the symbols
//! named here: that two drawings have one id says nothing of whether a person who picked the one would take the other. `build`
//! derives the ledger's fields from this file and the history ([`crate::versions`]) and refuses a declaration it does not bear out.
//!
//! ```toml
//! [[redrawn]]
//! version = 11                 # the version that has them drawn anew
//! why = "Walls in the paper's colour (D302)"
//! symbols = ["castle.1", "castle.2"]
//! ```

use fantasymapcraft_pack::{ItemId, Pack, PackId, Symbol};
use serde::Deserialize;

use crate::policy::Repo;
use crate::rules::{Refusal, Rule};

/// The folder of these files.
pub const REDRAWN_DIR: &str = "pipelines/redrawn";
/// The largest of them, in bytes.
const MAX_BYTES: u64 = 256 << 10;
/// How far the box of a replacement and the ground it stands on may be from the earlier one's, about the point it is placed by,
/// as a part of that box's longer side.
const NEAR: f64 = 1.0 / 12.0;

/// The file of `pack`, from the repository root.
pub fn path(pack: &PackId) -> String {
    format!("{REDRAWN_DIR}/{pack}.toml")
}

/// The symbols one version has drawn anew.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anew {
    pub version: u32,
    /// Why, in a line.
    pub why: String,
    /// In byte order, each once.
    pub symbols: Vec<ItemId>,
}

/// A pack's declarations, by version.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Redrawn {
    #[serde(default)]
    pub redrawn: Vec<Anew>,
}

impl Redrawn {
    /// `pack`'s file, or nothing declared where it has none.
    pub fn read(repo: &Repo, pack: &PackId) -> Result<Redrawn, Refusal> {
        // A repository whose policy does not list the folder declares nothing.
        if !repo.policy().input_roots.iter().any(|root| root == REDRAWN_DIR) {
            return Ok(Redrawn::default());
        }
        let path = path(pack);
        let Some(bytes) = repo.read(&path, MAX_BYTES)? else { return Ok(Redrawn::default()) };
        Redrawn::parse(&bytes).map_err(|why| Refusal::new(Rule::Readable, path, why))
    }

    /// Reads and checks a file's bytes.
    pub fn parse(bytes: &[u8]) -> Result<Redrawn, String> {
        let text = std::str::from_utf8(bytes).map_err(|_| "not UTF-8 text".to_owned())?;
        let read: Redrawn = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        if !read.redrawn.windows(2).all(|w| matches!(w, [a, b] if a.version < b.version)) {
            return Err("its versions are not in order, each once".to_owned());
        }
        for anew in &read.redrawn {
            if anew.symbols.is_empty() || !anew.symbols.windows(2).all(|w| matches!(w, [a, b] if a < b)) {
                return Err(format!("version {}: its symbols are not in order, each once, or there are none", anew.version));
            }
            if !(1..=200).contains(&anew.why.chars().count()) || anew.why.chars().any(char::is_control) {
                return Err(format!("version {}: `why` is one line of 1 to 200 characters", anew.version));
            }
        }
        Ok(read)
    }

    /// The versions that had `symbol` drawn anew.
    pub fn steps(&self, symbol: &ItemId) -> Vec<u32> {
        self.redrawn.iter().filter(|a| a.symbols.binary_search(symbol).is_ok()).map(|a| a.version).collect()
    }

    /// What it declares of the pack `now` that cannot be: a version the pack has not come to, a symbol it has not.
    pub fn wrong_for(&self, now: &Pack) -> Vec<String> {
        let mut out = Vec::new();
        for anew in &self.redrawn {
            if anew.version > now.manifest().version {
                out.push(format!("version {} is declared, and the pack is at {}", anew.version, now.manifest().version));
            }
            out.extend(anew.symbols.iter().filter(|s| now.symbol(s).is_none()).map(|s| format!("the pack has no symbol {s}")));
        }
        out
    }
}

/// Whether a map that shows `old` may show `new` in its place: of the same kind and mode, seen from the same side, about as large,
/// and standing on about the same ground.
pub fn alike(old: &Symbol, new: &Symbol) -> Result<(), String> {
    if (old.slot(), old.mode()) != (new.slot(), new.mode()) {
        return Err(format!("it is filed under {}, the earlier one under {}", new.slot(), old.slot()));
    }
    if old.info().view != new.info().view {
        return Err("it is seen from another side".to_owned());
    }
    // The box's and the ground's far corners from the anchor, as large as a map shows them.
    let corners = |s: &Symbol| {
        let k = s.info().default_size as f64 / s.size().x as f64;
        let from = |x: i64, y: i64| [(x - s.anchor().x) as f64 * k, (y - s.anchor().y) as f64 * k];
        let stands = s.footprint().outer().bounds();
        let (box_, ground) = ([from(0, 0), from(s.size().x, s.size().y)], [from(stands.min().x, stands.min().y), from(stands.max().x, stands.max().y)]);
        (box_, ground)
    };
    let ((old_box, old_ground), (new_box, new_ground)) = (corners(old), corners(new));
    let [[x0, y0], [x1, y1]] = old_box;
    let room = NEAR * (x1 - x0).max(y1 - y0);
    let near = |a: [[f64; 2]; 2], b: [[f64; 2]; 2]| a.iter().flatten().zip(b.iter().flatten()).all(|(a, b)| (a - b).abs() <= room);
    if !near(old_box, new_box) {
        return Err("it is not about as large, or not placed by about the same point".to_owned());
    }
    if !near(old_ground, new_ground) {
        return Err("it does not stand on about the same ground".to_owned());
    }
    Ok(())
}
