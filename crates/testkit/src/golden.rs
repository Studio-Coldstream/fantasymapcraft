//! Golden maps (R8 F1d; docs/map-format.md §5.5): what a final version of the map format is remembered by. They are written once, when it is
//! final (`cargo xtask freeze`), kept in `testdata/golden/`, and opened and drawn by every program after it: one that reads one as another
//! map, or draws it in another way, would do the same to its users' maps. While the version is a draft there are none, and the same maps are
//! made anew wherever they are looked at.
//!
//! Each is made by a session of commands kept here (`testdata/reference/` for the three great ones, `testdata/golden-sessions/` for their small
//! companions), so one sees what is in it. A session may have fields that are set as no command sets them, or sets them no more
//! (`{"set": "/paper/recipe_version", "to": 3}`): what older programs wrote, and what another program may write. Between them they show
//! everything the written schema has ([`crate::coverage`]).
//!
//! Beside each file stand its pictures and, as plain JSON, what it must read as (`world.json`): written once and compared ever after, so
//! that no reader is judged by itself. [`crate::golden::recovery`] keeps recovery folders likewise.

pub mod reach;
pub mod recovery;

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use fantasymapcraft_base::io::{DirCap, Name, ReplaceTarget};
use fantasymapcraft_derive::{CancelToken, NoProgress, Pixels};
use fantasymapcraft_doc::{Bookkeeping, LoadedMap, Map};
use fantasymapcraft_engine::{Authority, Caller, Session};
use fantasymapcraft_format::bundle::{self, Opened, Stamp};
use fantasymapcraft_format::zip::{self, Entry};
use fantasymapcraft_format::{Build, BundleLimits};
use fantasymapcraft_pack::Pack;
use fantasymapcraft_tools::packs::{host_look, host_packs};
use serde_json::Value;

use crate::conformance::measure::{MEAN, REGION_PX, TAU_REGION, TILE_PX};
use crate::coverage::End;
use crate::memfs::MemFs;
use crate::parity::{delta_e_map, regions_above, tile_means};
use crate::reference::filled;

/// The longer side of a golden picture, in pixels, and of a companion's.
const SIDE: u32 = 1024;
const SMALL: u32 = 512;

/// The three maps that are drawn large, and close up as well.
const GREAT: [&str; 3] = ["battle", "city", "world"];

/// What some of the maps are rightly told of as they are drawn: what of a sheet its recipe has not (and of any, that a preview draws no rolled
/// edge), ink on the paper, and that things were not sized in cells yet. A picture of which anything else is said lacks something, its names in a build
/// without the fonts say, and is not how the map looks.
const TOLD: [&str; 4] = ["This version cannot draw the ", "The paper's ", "The look has no ink colour for the Paper layer", "so its grid is not drawn"];

/// How long making one map may take.
const TIME: Duration = Duration::from_secs(600);

/// What is known of a golden file, from when it was written.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Golden {
    /// Its map's semantic hash.
    pub map: String,
    /// Its bytes' BLAKE3, so a file written again by a later version is not taken for it.
    pub file: String,
    /// Every counted id in it, owned or named, is below it.
    pub id_floor: u64,
    /// The BLAKE3 of the plain JSON of what it reads as.
    pub reads: String,
    /// The same of its [`pictures`], as PNG files.
    pub pictures: Vec<String>,
    /// The digest of the fonts its pictures were drawn with.
    pub fonts: String,
}

impl Golden {
    pub fn of(bytes: &[u8], reads: &str, pictures: &[Vec<u8>]) -> Result<Golden, String> {
        let opened = opened(bytes)?;
        Ok(Golden {
            map: opened.map.semantic_hash().to_string(),
            file: hash(bytes),
            id_floor: opened.floors.id_floor,
            reads: hash(reads.as_bytes()),
            pictures: pictures.iter().map(|p| hash(p)).collect(),
            fonts: fonts(),
        })
    }
}

/// The digest of the label fonts this program draws with.
pub fn fonts() -> String {
    hex(&fantasymapcraft_tools::host_fonts().digest())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The semantic hash of the map in a file.
pub fn hash_of_map(bytes: &[u8]) -> Result<String, String> {
    Ok(opened(bytes)?.map.semantic_hash().to_string())
}

fn hash(bytes: &[u8]) -> String {
    hex(&fantasymapcraft_base::blake3::hash(bytes))
}

/// The file of the map `name` ([`sessions`]) as `version` wrote it.
pub fn file(version: u32, name: &str) -> String {
    format!("v{version}/{name}.fmap")
}

/// The map a golden file is of, by its name.
pub fn name_of(file: &str) -> &str {
    file.split(['/', '.']).nth(1).unwrap_or(file)
}

/// Whether the map `name` is drawn. One whose every number is as small or as large as it may be need only open, as the map it is.
fn is_drawn(name: &str) -> bool {
    !["-least", "-greatest"].iter().any(|end| name.ends_with(end))
}

/// The files of `file`'s pictures, beside it: the whole map, and of a great one a close-up; none of one that is not drawn.
pub fn picture_files(file: &str) -> Vec<String> {
    if !is_drawn(name_of(file)) {
        return Vec::new();
    }
    let stem = file.trim_end_matches(".fmap");
    let close = GREAT.contains(&name_of(file)).then(|| format!("{stem}-close.png"));
    std::iter::once(format!("{stem}.png")).chain(close).collect()
}

/// The file, beside `file`, of what it reads as.
pub fn reads_file(file: &str) -> String {
    format!("{}.json", file.trim_end_matches(".fmap"))
}

/// The list of the golden files, by their path in [`folder`].
pub const LIST: &str = "maps.json";

/// Where the golden files are: a folder per version of the format.
pub fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata/golden")
}

/// The list `name` ([`LIST`], [`recovery::LIST`]) in `folder` as it is now; empty when there is none.
pub fn list<T: serde::de::DeserializeOwned>(folder: &Path, name: &str) -> Result<BTreeMap<String, T>, String> {
    match std::fs::read(folder.join(name)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{name}: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(format!("{name}: {e}")),
    }
}

/// Makes every golden map and recovery folder of this version that `folder` has not, and its two lists; what was written, a line for each.
/// Nothing that is there is changed: a file that is there and in no list is refused.
pub fn write(folder: &Path) -> Result<Vec<String>, String> {
    let put = |file: &str, bytes: &[u8]| -> Result<(), String> {
        let path = folder.join(file);
        path.parent().map_or(Ok(()), std::fs::create_dir_all).map_err(|e| format!("{file}: {e}"))?;
        let mut out = std::fs::File::create_new(&path).map_err(|e| format!("{file}: {e}"))?;
        out.write_all(bytes).map_err(|e| format!("{file}: {e}"))
    };
    let (mut maps, mut folders, mut said) = (list::<Golden>(folder, LIST)?, list::<recovery::Kept>(folder, recovery::LIST)?, Vec::new());
    for (name, commands) in sessions()? {
        let file = file(bundle::VERSION, &name);
        if maps.contains_key(&file) {
            continue;
        }
        let told = |e: String| format!("{name}: {e}");
        let bytes = written(&commands).map_err(told)?;
        let reads = reads(&bytes).map_err(told)?;
        let shots = pictures(&name, opened(&bytes)?.map).map_err(told)?.iter().map(png).collect::<Result<Vec<_>, _>>()?;
        put(&file, &bytes)?;
        put(&reads_file(&file), reads.as_bytes())?;
        picture_files(&file).iter().zip(&shots).try_for_each(|(file, shot)| put(file, shot))?;
        said.push(format!("{file}: {} bytes", bytes.len()));
        maps.insert(file, Golden::of(&bytes, &reads, &shots)?);
    }
    for (name, commands) in recovery::sessions()? {
        let path = recovery::path(bundle::VERSION, &name);
        if folders.contains_key(&path) {
            continue;
        }
        let files = recovery::written(&commands).map_err(|e| format!("{name}: {e}"))?;
        files.iter().try_for_each(|(file, bytes)| put(&format!("{path}/{file}"), bytes))?;
        said.push(format!("{path}: {} files", files.len()));
        let out = recovery::outcome(&name, &files).map_err(|e| format!("{name}: {e}"))?;
        let kept = out.maps().map(|state| Ok((state.reads.clone(), png(&state.picture)?))).collect::<Result<Vec<_>, String>>()?;
        for (names, (reads, picture)) in recovery::beside(&path).iter().zip(&kept) {
            put(&names[0], reads.as_bytes())?;
            put(&names[1], picture)?;
        }
        let known = recovery::Kept::of(&files, &out, &kept).ok_or("a folder without its map")?;
        folders.insert(path, known);
    }
    let lists = [(LIST, serde_json::to_string_pretty(&maps)), (recovery::LIST, serde_json::to_string_pretty(&folders))];
    for (name, text) in lists {
        std::fs::write(folder.join(name), text.map_err(|e| e.to_string())? + "\n").map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(said)
}

/// The small companions, by their names.
const COMPANIONS: [(&str, &str); 12] = [
    ("battle-drawing-fallbacks", include_str!("../testdata/golden-sessions/battle-drawing-fallbacks.json")),
    ("battle-early", include_str!("../testdata/golden-sessions/battle-early.json")),
    ("battle-more", include_str!("../testdata/golden-sessions/battle-more.json")),
    ("city-more", include_str!("../testdata/golden-sessions/city-more.json")),
    ("world-bare", include_str!("../testdata/golden-sessions/world-bare.json")),
    ("world-early", include_str!("../testdata/golden-sessions/world-early.json")),
    ("world-more", include_str!("../testdata/golden-sessions/world-more.json")),
    ("world-outside", include_str!("../testdata/golden-sessions/world-outside.json")),
    ("world-plain", include_str!("../testdata/golden-sessions/world-plain.json")),
    ("world-title-border", include_str!("../testdata/golden-sessions/world-title-border.json")),
    ("world-title-built-in", include_str!("../testdata/golden-sessions/world-title-built-in.json")),
    ("world-title-lined", include_str!("../testdata/golden-sessions/world-title-lined.json")),
];

/// What is set all over a map by one step that names no place: what is so without being said, and every number, text and list as small or as
/// large as it may be ([`reach`]).
const WHOLE: [&str; 3] = ["said", "least", "greatest"];

/// The maps that is done to, and what is set in them first.
const ALL_OVER: &str = include_str!("../testdata/golden-sessions/whole.json");

/// One sheet of paper, for each version of its recipe but the newest, which the other maps have.
const PAPER: &str = include_str!("../testdata/golden-sessions/paper.json");

/// The maps, by the name of their files, and the sessions that make them.
pub fn sessions() -> Result<BTreeMap<String, Vec<Value>>, String> {
    use crate::reference::{dungeon_steps, steps, town_steps};
    let mut out = BTreeMap::from([("battle".to_owned(), dungeon_steps()?), ("city".to_owned(), town_steps()?), ("world".to_owned(), steps()?)]);
    let read = |name: &str, text: &str| serde_json::from_str::<Vec<Value>>(text).map_err(|e| format!("{name}.json: {e}"));
    for (name, text) in COMPANIONS {
        out.insert(name.to_owned(), read(name, text)?);
    }
    for version in 1..fantasymapcraft_paper::RECIPE.version {
        let mut commands = read("paper", PAPER)?;
        commands.push(serde_json::json!({ "set": "/paper/recipe_version", "to": version }));
        out.insert(format!("paper-{version}"), commands);
    }
    let whole: BTreeMap<String, BTreeMap<String, Vec<Value>>> = serde_json::from_str(ALL_OVER).map_err(|e| format!("whole.json: {e}"))?;
    for (what, first) in whole {
        for (name, first) in first {
            let (_, text) = COMPANIONS.iter().find(|(n, _)| *n == name).ok_or_else(|| format!("no session {name}"))?;
            let commands = read(&name, text)?.into_iter().chain(first).chain([serde_json::json!({ "set": what })]);
            out.insert(name.replace("more", &what), commands.collect());
        }
    }
    Ok(out)
}

/// The session that ran `commands`, of which none sets a field.
pub fn made(commands: &[Value]) -> Result<Session, String> {
    crate::determinism::made(commands, (None, packs()?), BTreeMap::new(), Instant::now() + TIME).map(|(s, _)| s)
}

/// The map file that `commands` make: the session's map as a save writes it. Fields that are set are set in its document, which the commands
/// after them, if any, go on from; those set last are in the file as they are set, whether or not our own writer would write them.
pub fn written(commands: &[Value]) -> Result<Vec<u8>, String> {
    written_with(commands).map(|(bytes, _)| bytes)
}

/// [`written`], with the results its commands named.
fn written_with(commands: &[Value]) -> Result<(Vec<u8>, BTreeMap<String, Value>), String> {
    let is_set = |c: &Value| c.get("set").is_some();
    let (mut map, mut results, mut bytes) = (None, BTreeMap::new(), Vec::new());
    for part in commands.chunk_by(|a, b| !is_set(a) || is_set(b)) {
        let (run, sets) = part.split_at(part.iter().position(is_set).unwrap_or(part.len()));
        let (mut session, now) = crate::determinism::made(run, (map.take(), packs()?), results, Instant::now() + TIME)?;
        results = now;
        bytes = saved(&mut session)?;
        if !sets.is_empty() {
            let (whole, places): (Vec<&Value>, Vec<&Value>) = sets.iter().partition(|s| s["set"].as_str().is_some_and(|s| WHOLE.contains(&s)));
            bytes = with_set(&bytes, &places, &results)?;
            for step in whole {
                bytes = match step["set"].as_str() {
                    Some("least") => reach::stretched(&bytes, End::Least)?,
                    Some("greatest") => reach::stretched(&bytes, End::Greatest)?,
                    _ => reach::said(&bytes)?,
                };
            }
        }
        map = Some(opened(&bytes)?.map);
    }
    Ok((bytes, results))
}

/// The map file `bytes` with the fields that `sets` name set in its document.
fn with_set(bytes: &[u8], sets: &[&Value], results: &BTreeMap<String, Value>) -> Result<Vec<u8>, String> {
    let [_, document] = entries(bytes)?;
    let mut document: Value = serde_json::from_str(&document).map_err(|e| e.to_string())?;
    for step in sets {
        let mut step = filled(step, results)?;
        // The packs of these ids, each as this program has it.
        if let Some(ids) = step["packs"].as_array() {
            step["to"] = ids.iter().map(pack).collect::<Result<_, _>>()?;
        }
        if let Some(id) = step.get("pack") {
            step["to"] = pack(id)?;
        }
        set(&mut document, &step)?;
        if step["set"] == "/packs/-"
            && step.get("pack").is_some()
            && let Some(packs) = document["packs"].as_array_mut()
        {
            packs.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
        }
    }
    with_document(bytes, &document)
}

/// The map file `bytes` with another document. What the file says of itself is of the map as it is now.
pub fn with_document(bytes: &[u8], document: &Value) -> Result<Vec<u8>, String> {
    let (limits, mut bk) = (BundleLimits::default(), Bookkeeping::default());
    let was = bundle::read(bytes, &limits, Build::CURRENT, &mut bk).map_err(|e| format!("{e:?}"))?;
    let map: LoadedMap = serde_json::from_value(document.clone()).map_err(|e| format!("with what is set: {e}"))?;
    let map = map.into_map(&mut bk).map_err(|e| format!("{e:?}"))?;
    let now = bundle::write(&map, &bk, was.floors.seq_high_water, &was.stamp, &limits, Build::CURRENT).map_err(|e| format!("{e:?}"))?;
    let [meta, _] = entries(&now)?;
    let text = document.to_string();
    let entries = [
        Entry::stored("mimetype", bundle::MIMETYPE.as_bytes()),
        Entry::stored("meta.json", meta.as_bytes()),
        Entry::deflated("document.json", text.as_bytes()),
    ];
    zip::write(&entries, &limits).map_err(|e| format!("{e:?}"))
}

/// The packs of others that golden maps take from: their very files, which stay beside the maps for as long as those are kept.
const OUTSIDE: [&[u8]; 2] = [include_bytes!("../testdata/golden-packs/test-pack-1.fmpack"), include_bytes!("../testdata/golden-packs/test-pack-2.fmpack")];

/// The packs golden maps are made and drawn with: this program's own, and those of [`OUTSIDE`].
pub fn packs() -> Result<Vec<Arc<Pack>>, String> {
    let mut packs = host_packs().map_err(|e| format!("{e:?}"))?.to_vec();
    for file in OUTSIDE {
        let pack = fantasymapcraft_format::fmpack::read(file, &fantasymapcraft_pack::PackLimits::default(), &mut || true);
        packs.push(Arc::new(pack.map_err(|e| format!("{e:?}"))?));
    }
    Ok(packs)
}

/// A map's reference to the pack `id` that this program has.
fn pack(id: &Value) -> Result<Value, String> {
    let packs = packs()?;
    let (name, version) = if id.is_object() { (&id["id"], id["version"].as_u64()) } else { (id, None) };
    let pack = packs
        .iter()
        .find(|p| *name == p.manifest().id.as_str() && version.is_none_or(|v| u64::from(p.manifest().version) == v))
        .ok_or_else(|| format!("no pack {id}"))?;
    Ok(serde_json::json!({ "id": name, "version": pack.manifest().version, "content_hash": pack.content_hash() }))
}

/// Sets a field of the document: `{"set": pointer, "to": value}`, or takes it away without `to`; the pointer is from the object `of`, an id,
/// where that is given. `"packs": [ids]` in place of `to` gives the references to those packs.
fn set(document: &mut Value, step: &Value) -> Result<(), String> {
    let missing = || format!("no such place: {step}");
    let from = match &step["of"] {
        Value::Null => document,
        id => document["objects"].as_array_mut().into_iter().flatten().find(|o| o["id"] == *id).ok_or_else(missing)?,
    };
    let (holder, field) = step["set"].as_str().and_then(|p| p.rsplit_once('/')).ok_or_else(missing)?;
    let holder = from.pointer_mut(holder).ok_or_else(missing)?;
    match (holder, step.get("to")) {
        (Value::Object(o), Some(to)) => _ = o.insert(field.to_owned(), to.clone()),
        (Value::Object(o), None) => _ = o.remove(field).ok_or_else(missing)?,
        (Value::Array(a), Some(to)) if field == "-" => a.push(to.clone()),
        (Value::Array(a), to) => {
            let at = field.parse::<usize>().ok().filter(|i| *i < a.len()).ok_or_else(missing)?;
            match to {
                Some(to) => a[at] = to.clone(),
                None => _ = a.remove(at),
            }
        }
        _ => return Err(missing()),
    }
    Ok(())
}

/// The texts of a map file's `meta.json` and `document.json`, read as any ZIP and JSON program reads them.
pub fn entries(bytes: &[u8]) -> Result<[String; 2], String> {
    let entries = zip::read(bytes, &BundleLimits::default()).map_err(|e| format!("{e:?}"))?;
    let text = |i: usize| entries.get(i).and_then(|e| String::from_utf8(e.data.to_vec()).ok()).ok_or_else(|| "not a map file".to_owned());
    Ok([text(1)?, text(2)?])
}

/// What a map file reads as, as plain JSON: its summary and its document, each object on a line of its own.
pub fn reads(bytes: &[u8]) -> Result<String, String> {
    let map = serde_json::to_value(&opened(bytes)?.map).map_err(|e| e.to_string())?;
    let [meta, _] = entries(bytes)?;
    let mut lines = vec![format!("{{\"meta.json\": {meta},"), "\"document.json\": {".to_owned()];
    let fields = map.as_object().ok_or("a map is an object")?;
    for (i, (field, value)) in fields.iter().enumerate() {
        let comma = if i + 1 < fields.len() { "," } else { "" };
        match value.as_array().filter(|a| !a.is_empty()) {
            None => lines.push(format!("\"{field}\": {value}{comma}")),
            Some(items) => {
                lines.push(format!("\"{field}\": ["));
                lines.extend(items.iter().enumerate().map(|(i, item)| format!("{item}{}", if i + 1 < items.len() { "," } else { "" })));
                lines.push(format!("]{comma}"));
            }
        }
    }
    lines.push("}}\n".to_owned());
    Ok(lines.join("\n"))
}

/// What the golden files say wrote them. Their times are nobody's: the same map is the same file.
fn stamp() -> Result<Stamp, String> {
    Stamp::new(concat!("fantasymapcraft/", env!("CARGO_PKG_VERSION")), 0, 0).map_err(|e| format!("{e:?}"))
}

/// `session`'s map as a save writes it.
pub fn saved(session: &mut Session) -> Result<Vec<u8>, String> {
    let dir = MemFs::new().dir("golden");
    let name = Name::new("map.fmap").map_err(|e| format!("{e:?}"))?;
    let target = ReplaceTarget { dir: Box::new(dir.clone()), name: name.clone() };
    session.save_copy_to(&target, &stamp()?).map_err(|e| format!("{e:?}"))?;
    let mut bytes = Vec::new();
    dir.open_read(&name).map_err(|e| format!("{e:?}"))?.read_to_end(&mut bytes).map_err(|e| format!("{e:?}"))?;
    Ok(bytes)
}

/// A map file opened as a user's is.
pub fn opened(bytes: &[u8]) -> Result<Opened, String> {
    bundle::read(bytes, &BundleLimits::default(), Build::CURRENT, &mut Bookkeeping::default()).map_err(|e| format!("{e:?}"))
}

/// Where the close-up of the map `name` is, in map units: its rooms, its streets, its largest town. None of a companion.
fn close(name: &str) -> Option<Value> {
    let [x0, y0, x1, y1] = match name {
        "battle" => [-960.0, -640.0, 320.0, 100.0],
        "city" => [-360.0, -340.0, 400.0, 240.0],
        "world" => [-360.0, -120.0, 440.0, 320.0],
        _ => return None,
    };
    Some(serde_json::json!({ "x0": x0, "y0": y0, "x1": x1, "y1": y1 }))
}

/// `map`, opened from the golden file `name`, as every host draws it ([`pictures_with`]).
pub fn pictures(name: &str, map: Map) -> Result<Vec<Pixels>, String> {
    pictures_with(name, map, packs()?)
}

/// `map` drawn with `packs` loaded: whole, and of a great one a part close up. Refused when a pack it names is not among them in
/// the very version it names. No picture of one that is only read.
pub fn pictures_with(name: &str, map: Map, packs: Vec<Arc<Pack>>) -> Result<Vec<Pixels>, String> {
    if !is_drawn(name) {
        return Ok(Vec::new());
    }
    for p in map.packs() {
        let here = packs.iter().any(|l| l.manifest().id.as_str() == p.id.as_str() && l.manifest().version == p.version && l.content_hash() == p.content_hash);
        if !here {
            return Err(format!("pack {} version {} is no longer shipped as {name} was drawn with it", p.id.as_str(), p.version));
        }
    }
    pictures_now(name, map, packs)
}

/// [`pictures_with`], whatever versions of its packs are among `packs`: for a map of a draft, whose packs have later versions now.
pub fn pictures_now(name: &str, map: Map, packs: Vec<Arc<Pack>>) -> Result<Vec<Pixels>, String> {
    let look = host_look(map.kind()).map_err(|e| format!("{e:?}"))?;
    let registry = fantasymapcraft_tools::registry().map_err(|e| format!("{e:?}"))?;
    let mut s = Session::with_map(map, None).map_err(|e| format!("{e:?}"))?.with_look(look).with_packs(packs).with_fonts(fantasymapcraft_tools::host_fonts());
    let mut drawn = |params: Value| {
        let (authority, cancel) = (Authority::without_files(Caller::Mcp), CancelToken::new());
        let out = registry.invoke(&mut s, "render.preview", params, &authority, &cancel, &NoProgress).map_err(|e| format!("{e:?}"))?;
        if let Some(lacks) = out.notices.iter().map(|n| n.english()).find(|n| !TOLD.iter().any(|t| n.contains(t))) {
            return Err(format!("{name} is not drawn whole: {lacks}"));
        }
        out.image.ok_or_else(|| "no picture".to_owned())
    };
    Ok(match close(name) {
        None => vec![drawn(serde_json::json!({ "max_side": SMALL }))?],
        Some(area) => vec![drawn(serde_json::json!({ "max_side": SIDE }))?, drawn(serde_json::json!({ "max_side": SIDE, "area": area }))?],
    })
}

/// `picture` as a PNG file.
pub fn png(picture: &Pixels) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, picture.width(), picture.height());
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().and_then(|mut w| w.write_image_data(picture.rgba())).map_err(|e| e.to_string())?;
    Ok(out)
}

/// Whether `now` looks as the PNG file `was` does, by the bounds a wet and a dry stroke are held to (C5): no patch of
/// more than a few pixels of another colour, and no tile that is another colour on the whole. Says where it does not.
pub fn alike(was: &[u8], now: &Pixels) -> Result<(), String> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(was)).read_info().map_err(|e| e.to_string())?;
    let mut rgba = vec![0; reader.output_buffer_size().ok_or("too large a picture")?];
    let info = reader.next_frame(&mut rgba).map_err(|e| e.to_string())?;
    let (w, h) = (info.width, info.height);
    if (w, h) != (now.width(), now.height()) {
        return Err(format!("{w} by {h} pixels, now {} by {}", now.width(), now.height()));
    }
    if rgba == now.rgba() {
        return Ok(());
    }
    let map = delta_e_map(w, h, &rgba, now.rgba()).map_err(|e| format!("{e:?}"))?;
    let patch = regions_above(w, h, &map, TAU_REGION).into_iter().max().unwrap_or(0);
    let tile = tile_means(w, h, &map, TILE_PX).into_iter().fold(0.0, f64::max);
    if patch > REGION_PX || tile > MEAN { Err(format!("a patch of {patch} pixels is another colour, and a tile is {tile:.2} away")) } else { Ok(()) }
}
