//! Parameter snapshots (R4 plan §3.3): the parameters a theme gives a slot's generator, resolved
//! into one immutable record named by its SHA-256, `pipelines/snapshots/<sha256>.toml`. A
//! generated file's record names the snapshot, never the editable theme, so approved art still
//! rebuilds after its theme changes. A palette snapshot is the same record for the transform
//! `palette.srgb` (its id in `generator`): the theme's mode and `[palette]` table
//! (`palette::snapshot`), which a derived Colour palette names as its pipeline input.
//!
//! A snapshot is the generator's id and version and its `params` table, written one way: keys in
//! byte order at every depth, numbers as TOML writes them (integers as integers, floats in their
//! shortest form, which reads back to the same bits). [`Snapshot::read`] refuses any other
//! spelling of the same parameters, a non-finite number, a key naming an image model's input
//! (rule 5) and a file past [`MAX_SNAPSHOT_BYTES`], before anything is drawn from it; each
//! generator then checks its own parameters' ranges (`reference::Params::check`).

use fantasymapcraft_pack::Sha256;
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::generators::Slot;
use crate::rules::{Rule, origin, sorted};

/// Where snapshots are kept, from the repository root.
pub const SNAPSHOTS_DIR: &str = "pipelines/snapshots";

/// The largest snapshot file, in bytes.
pub const MAX_SNAPSHOT_BYTES: u64 = 64 << 10;

/// A parameter snapshot (see the [module](self) docs).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub generator: String,
    pub version: u32,
    pub params: toml::Table,
}

impl Snapshot {
    /// The snapshot of `slot`'s parameters for its generator.
    pub fn of(slot: &Slot) -> Result<Snapshot, Error> {
        Ok(Snapshot { generator: slot.generator.id.to_owned(), version: slot.generator.version, params: slot.params()? })
    }

    /// Its one spelling.
    pub fn to_bytes(&self) -> Result<Vec<u8>, Error> {
        let toml::Value::Table(params) = sorted(toml::Value::Table(self.params.clone())) else {
            return Err(Error::Encode("a snapshot's parameters are not a table".into()));
        };
        let canonical = Snapshot { params, ..self.clone() };
        toml::to_string(&canonical).map(String::into_bytes).map_err(|e| Error::Encode(format!("a snapshot could not be written: {e}")))
    }

    /// The SHA-256 of [`Snapshot::to_bytes`]: its name and what records cite.
    pub fn sha256(&self) -> Result<Sha256, Error> {
        Ok(Sha256::of(&self.to_bytes()?))
    }

    /// A snapshot file's path from the repository root.
    pub fn path(sha256: &Sha256) -> String {
        format!("{SNAPSHOTS_DIR}/{sha256}.toml")
    }

    /// Reads a snapshot file (see the [module](self) docs for what is refused).
    pub fn read(bytes: &[u8]) -> Result<Snapshot, Error> {
        let bad = |why: String| Error::Snapshot(format!("a parameter snapshot is refused: {why}"));
        if bytes.len() as u64 > MAX_SNAPSHOT_BYTES {
            return Err(bad(format!("more than {MAX_SNAPSHOT_BYTES} bytes")));
        }
        let text = std::str::from_utf8(bytes).map_err(|_| bad("not UTF-8 text".into()))?;
        let table: toml::Table = toml::from_str(text).map_err(|e| bad(e.message().to_owned()))?;
        let value = toml::Value::Table(table);
        let mut refusals = Vec::new();
        origin(&value, "snapshot", false, &mut refusals);
        if let Some(r) = refusals.first() {
            return Err(bad(if r.rule == Rule::Origin { format!("rule 5: {}", r.detail) } else { r.detail.clone() }));
        }
        if !finite(&value) {
            return Err(bad("a number is not finite".into()));
        }
        let snapshot: Snapshot = value.try_into().map_err(|e: toml::de::Error| bad(e.message().to_owned()))?;
        if snapshot.version == 0 || fantasymapcraft_pack::ItemId::new(snapshot.generator.as_str()).is_err() {
            return Err(bad("the generator is not an id with a version from 1".into()));
        }
        if snapshot.to_bytes()? != bytes {
            return Err(bad("not written in its one spelling (keys sorted, as `gen` writes it)".into()));
        }
        Ok(snapshot)
    }
}

/// Whether every float in `value` is finite (its depth is bounded by the origin scan before).
fn finite(value: &toml::Value) -> bool {
    match value {
        toml::Value::Float(f) => f.is_finite(),
        toml::Value::Table(t) => t.values().all(finite),
        toml::Value::Array(a) => a.iter().all(finite),
        _ => true,
    }
}
