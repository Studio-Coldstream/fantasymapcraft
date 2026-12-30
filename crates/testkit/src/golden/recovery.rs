//! The recovery folders a final version of the format is remembered by: what a program that was cut off in the middle of its work left on
//! the disk, a checkpoint with the edits after it and strokes that were drawn and not yet in the map. Every later program must bring the
//! same map out of them (docs/map-format.md §5.1), and its own reader of patches is tried on them ([`holds`]).
//!
//! A session of commands makes each, as the maps' do, with three steps of its own: `{"keep": true}`, from where on what is done is kept in
//! the folder (what came before is its checkpoint); `{"save": true}`, the map saved to a file; and `{"stroke": …}`, one drawn and left.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::io::{DirCap, Name, OwnedDir, ReplaceTarget};
use fantasymapcraft_base::{ObjectId, Sample, WallClock};
use fantasymapcraft_brush_model::BrushRef;
use fantasymapcraft_derive::{CancelToken, NoProgress, Pixels};
use fantasymapcraft_doc::{CoreKind, PaintedKind};
use fantasymapcraft_engine::{Authority, Caller, DurableOptions, Recovered, Session, Settled, StrokeSession, StrokeStart, StrokeTarget};
use fantasymapcraft_format::parts::Assembler;
use fantasymapcraft_format::{Build, Patch, RecoveryTarget, StrokeRecovery};
use fantasymapcraft_journal::Kind;
use fantasymapcraft_tools::packs::host_look;
use serde_json::Value;

use super::{hash, stamp};
use crate::memfs::{MemDir, MemFs};
use crate::reference::filled;

/// The files of a recovery folder, by their names.
pub type Files = BTreeMap<String, Vec<u8>>;

/// What is known of a folder, from when it was written.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kept {
    /// Its files' BLAKE3.
    pub files: BTreeMap<String, String>,
    /// The map that comes out of it.
    pub map: Shown,
    /// The strokes offered with it, drawn and not in the map: the map's semantic hash after each is restored, one after another.
    pub strokes: Vec<String>,
    /// The map with all of them; none where none waits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restored: Option<Shown>,
}

/// What is known of a map: its semantic hash, its id floor, and the BLAKE3 of the plain JSON of what it reads as and of its picture.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shown {
    pub map: String,
    pub id_floor: u64,
    pub reads: String,
    pub picture: String,
}

impl Shown {
    /// Of `state`, where `reads` and `picture` are its own or the ones that were kept of it.
    pub fn of(state: &State, reads: &str, picture: &[u8]) -> Shown {
        Shown { map: state.map.clone(), id_floor: state.id_floor, reads: hash(reads.as_bytes()), picture: hash(picture) }
    }
}

/// A map as it is now: what [`Shown`] tells of, itself.
pub struct State {
    pub map: String,
    pub id_floor: u64,
    pub reads: String,
    pub picture: Pixels,
}

impl State {
    /// Of `s`, saved and read back.
    fn of(name: &str, s: &mut Session) -> Result<State, String> {
        let bytes = super::saved(s)?;
        let opened = super::opened(&bytes)?;
        let (map, id_floor) = (opened.map.semantic_hash().to_string(), opened.floors.id_floor);
        let picture = super::pictures(name, opened.map)?.into_iter().next().ok_or("no picture")?;
        Ok(State { map, id_floor, reads: super::reads(&bytes)?, picture })
    }
}

/// What this program brings out of a folder.
pub struct Outcome {
    pub map: State,
    pub strokes: Vec<String>,
    pub restored: Option<State>,
}

impl Outcome {
    /// The maps there are of it: the one that comes out, and the one with the strokes.
    pub fn maps(&self) -> impl Iterator<Item = &State> {
        std::iter::once(&self.map).chain(&self.restored)
    }
}

/// Recovers the map from a fresh copy of `files`, the folder `name`, and restores each stroke that waits, in the order they were drawn.
pub fn outcome(name: &str, files: &Files) -> Result<Outcome, String> {
    let (mut s, recovered) = recovered(files)?;
    let map = State::of(name, &mut s)?;
    let mut strokes = Vec::new();
    for tx in recovered.strokes {
        let admitted = s.restore_stroke(tx, &Authority::without_files(Caller::Ui)).map_err(|e| format!("a stroke is not restored: {e:?}"))?;
        let settled = s.settle();
        if !settled.iter().any(|one| matches!(one, Settled::Committed(c) if c.tx == admitted.tx)) {
            return Err(format!("a stroke that was restored is not in the map: {settled:?}"));
        }
        strokes.push(s.map().ok_or("no map")?.semantic_hash().to_string());
    }
    let restored = if strokes.is_empty() { None } else { Some(State::of(name, &mut s)?) };
    Ok(Outcome { map, strokes, restored })
}

/// The files kept beside the folder `path`: what its map reads as and its picture, and the same with the strokes restored.
pub fn beside(path: &str) -> [[String; 2]; 2] {
    ["", "-restored"].map(|which| [format!("{path}{which}.json"), format!("{path}{which}.png")])
}

impl Kept {
    /// Of `files` and what comes `out` of them, with `kept`, the texts and pictures kept beside them; `None` when there are none.
    pub fn of(files: &Files, out: &Outcome, kept: &[(String, Vec<u8>)]) -> Option<Kept> {
        let mut shown = out.maps().zip(kept).map(|(state, (reads, picture))| Shown::of(state, reads, picture));
        Some(Kept {
            files: files.iter().map(|(name, bytes)| (name.clone(), hash(bytes))).collect(),
            map: shown.next()?,
            strokes: out.strokes.clone(),
            restored: shown.next(),
        })
    }
}

/// The list of the folders, by their path in [`super::folder`].
pub const LIST: &str = "recovery.json";

/// The folder `name` as `version` wrote it.
pub fn path(version: u32, name: &str) -> String {
    format!("v{version}/{name}")
}

/// The folders' names and the sessions that make them.
pub fn sessions() -> Result<BTreeMap<String, Vec<Value>>, String> {
    let all = [
        ("recovery-battle", include_str!("../../testdata/golden-sessions/recovery-battle.json")),
        ("recovery-world", include_str!("../../testdata/golden-sessions/recovery-world.json")),
    ];
    all.into_iter().map(|(name, text)| Ok((name.to_owned(), serde_json::from_str(text).map_err(|e| format!("{name}.json: {e}"))?))).collect()
}

/// A wall clock that stands still.
#[derive(Debug)]
struct Still;

impl WallClock for Still {
    fn unix_ms(&self) -> i64 {
        0
    }
}

/// How the folders are kept: `part_bytes` small, so that a larger patch is written in parts, as only a very large one otherwise is.
fn options() -> Result<DurableOptions, String> {
    Ok(DurableOptions { part_bytes: 32 * 1024, ..DurableOptions::new(stamp()?, Arc::new(Still)) })
}

fn owned(dir: &MemDir) -> OwnedDir {
    OwnedDir::new(Box::new(dir.clone()))
}

/// The folder that `commands` leave when the program is cut off after the last of them.
pub fn written(commands: &[Value]) -> Result<Files, String> {
    let at = commands.iter().position(|c| c.get("keep").is_some()).ok_or("no step keeps the map in a folder")?;
    let (before, after) = commands.split_at(at);
    let (mut s, mut results) = if before.is_empty() {
        (loaded(Session::new())?, BTreeMap::new())
    } else {
        let (bytes, results) = super::written_with(before)?;
        (loaded(Session::with_map(super::opened(&bytes)?.map, None).map_err(|e| format!("{e:?}"))?)?, results)
    };
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    s.attach(owned(&dir), options()?).map_err(|e| format!("{e:?}"))?;
    let registry = fantasymapcraft_tools::registry().map_err(|e| format!("{e:?}"))?;
    let files = Authority::with_files(Caller::Mcp, Arc::new(crate::reference::Draft::new()?));
    for step in after.iter().skip(1) {
        let told = |e: &dyn std::fmt::Debug| format!("{step}: {e:?}");
        let step = filled(step, &results)?;
        if step.get("save").is_some() {
            let target = ReplaceTarget { dir: Box::new(fs.dir("user")), name: Name::new("map.fmap").map_err(|e| told(&e))? };
            s.save_to(&target, &stamp()?).map_err(|e| told(&e))?;
        } else if let Some(stroke) = step.get("stroke") {
            leave_stroke(&mut s, stroke)?;
        } else {
            let tool = step["tool"].as_str().ok_or_else(|| format!("no tool: {step}"))?;
            let out = registry.invoke(&mut s, tool, step["args"].clone(), &files, &CancelToken::new(), &NoProgress).map_err(|e| told(&e))?;
            if let Some(name) = step["as"].as_str() {
                results.insert(name.to_owned(), out.value);
            }
        }
    }
    drop(s);
    fs.reboot();
    files_of(&dir)
}

/// The files of `dir`, but for the lock of whoever has it open.
fn files_of(dir: &MemDir) -> Result<Files, String> {
    let mut out = Files::new();
    for entry in dir.list().map_err(|e| format!("{e:?}"))? {
        if entry.name.as_str() != "lock" {
            let mut bytes = Vec::new();
            dir.open_read(&entry.name).and_then(|mut f| f.read_to_end(&mut bytes)).map_err(|e| format!("{e:?}"))?;
            out.insert(entry.name.as_str().to_owned(), bytes);
        }
    }
    Ok(out)
}

/// Draws a stroke and lifts the pen, and nothing more: it is written down as drawn, and not in the map.
fn leave_stroke(s: &mut Session, stroke: &Value) -> Result<(), String> {
    fn part<T: serde::de::DeserializeOwned>(of: &Value) -> Result<T, String> {
        serde_json::from_value(of.clone()).map_err(|e| format!("{of}: {e}"))
    }
    let object = |of: &Value| of.as_u64().and_then(ObjectId::from_raw).ok_or_else(|| format!("no object: {of}"));
    let target = match (&stroke["target"], stroke["reach"].as_str()) {
        (Value::Null, _) => {
            let kind = if stroke["new"]["kind"] == "region" { PaintedKind::Region } else { PaintedKind::MarkGroup };
            StrokeTarget::New { kind, core: part::<CoreKind>(&stroke["new"]["core"])?, layer: None }
        }
        (id, Some("through")) => StrokeTarget::Through(object(id)?),
        (id, Some("within")) => StrokeTarget::Within(object(id)?),
        (id, _) => StrokeTarget::Object(object(id)?),
    };
    let start = StrokeStart {
        target,
        brush: part::<BrushRef>(&stroke["brush"])?,
        mode: part(&stroke["mode"])?,
        device: part(&stroke["device"])?,
        seed: None,
        roughness: stroke["roughness"].as_f64(),
    };
    let samples = part::<Vec<Sample>>(&stroke["samples"])?;
    let mut drawn = StrokeSession::begin(s, start, &Authority::without_files(Caller::Ui)).map_err(|e| format!("{e:?}"))?;
    drawn.push(s, &samples).map_err(|e| format!("{e:?}"))?;
    drawn.seal(s).map(drop).map_err(|e| format!("{e:?}"))
}

/// A disk with `files` in the folder it gives.
pub fn planted(files: &Files) -> Result<(MemFs, MemDir), String> {
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    for (name, bytes) in files {
        fs.plant("recovery", &Name::new(name).map_err(|e| format!("{name}: {e:?}"))?, bytes);
    }
    Ok((fs, dir))
}

/// The session and the report of a recovery from a fresh copy of `files`.
pub fn recovered(files: &Files) -> Result<(Session, Recovered), String> {
    let (_fs, dir) = planted(files)?;
    recovered_in(&dir)
}

/// The same of the folder `dir`, which is gone on with.
pub fn recovered_in(dir: &MemDir) -> Result<(Session, Recovered), String> {
    let (s, recovered) = Session::recover(owned(dir), None, options()?).map_err(|e| format!("{e:?}"))?;
    s.map().ok_or("a folder without a map")?;
    Ok((loaded(s)?, recovered))
}

/// `s` with what every host gives a session.
fn loaded(s: Session) -> Result<Session, String> {
    let s = match s.map().map(|m| host_look(m.kind())).transpose().map_err(|e| format!("{e:?}"))? {
        Some(look) => s.with_look(look),
        None => s,
    };
    Ok(s.with_packs(super::packs()?).with_fonts(fantasymapcraft_tools::host_fonts()))
}

/// What `files` hold: each kind of patch by its name, `in parts` for one that is written so, and what the strokes that wait are painted on
/// ([`STROKES`]).
pub fn holds(files: &Files) -> Result<BTreeSet<String>, String> {
    let (_fs, dir) = planted(files)?;
    let opened = fantasymapcraft_journal::open(&owned(&dir)).map_err(|e| format!("{e:?}"))?.ok_or("no journal")?;
    let mut out = BTreeSet::new();
    let mut add = |patch: &Patch| {
        let name = serde_json::to_value(patch).ok().and_then(|p| p.as_object()?.keys().next().cloned());
        out.extend(name);
    };
    let (whole, part) = (Kind::FIRST_APP + 1, Kind::FIRST_APP + 4);
    let mut in_parts = false;
    for group in &opened.recovery.groups {
        let mut parts = Assembler::new();
        for record in group.app_records() {
            if record.kind.get() == whole {
                add(&Patch::decode(&record.payload, Build::CURRENT).map_err(|e| format!("{e:?}"))?);
            } else if record.kind.get() == part {
                in_parts = true;
                if let Some(patch) = parts.push(&record.payload, Build::CURRENT).map_err(|e| format!("{e:?}"))? {
                    add(&patch);
                }
            }
        }
    }
    out.extend(in_parts.then(|| "in parts".to_owned()));
    for waits in opened.books.inputs().unfinished() {
        let stroke = StrokeRecovery::decode(&waits.input, Build::CURRENT).map_err(|e| format!("{e:?}"))?;
        let on = match stroke.target {
            RecoveryTarget::New { .. } => 0,
            RecoveryTarget::Object(_) => 1,
            RecoveryTarget::Through(_) => 2,
            RecoveryTarget::Within(_) => 3,
        };
        out.extend(STROKES.get(on).map(|s| (*s).to_owned()));
    }
    Ok(out)
}

/// What a stroke that waits may be painted on.
pub const STROKES: [&str; 4] = ["a stroke that makes an object", "a stroke on an object", "a stroke through all", "a stroke within a layer"];

/// All that [`holds`] may tell: the kinds of patch are those this program says itself that it reads, when it is given another.
pub fn all() -> BTreeSet<String> {
    let Err(said) = serde_json::from_str::<Patch>(r#"{"none": 0}"#) else { return BTreeSet::new() };
    let said = said.to_string();
    let names = said.split_once("expected one of").map_or("", |(_, names)| names);
    names.split('`').skip(1).step_by(2).map(str::to_owned).chain(["in parts"].iter().chain(&STROKES).map(|s| (*s).to_owned())).collect()
}
