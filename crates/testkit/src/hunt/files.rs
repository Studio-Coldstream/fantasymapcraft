//! The second hunt sweep: commands with `effects.uses_files()` run under a confined in-memory
//! [`io::Authority`](fantasymapcraft_base::io::Authority) over [`MemFs`](crate::memfs::MemFs),
//! against empty, cut-off, huge-claiming and wrong files, paths outside its roots, schema-derived
//! adversarial parameters, and injected file-system faults at chosen steps.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use craft_testkit::deadline::with_deadline;
use craft_testkit::hostile::Rng;
use fantasymapcraft_base::io::{
    self, AuthorityKind, DirCap, IoRefusal, LockGuard, Name, OwnedDir, PathRequest, RefusalKind, ReplaceTarget, Source, TEMP_SUFFIX,
};
use fantasymapcraft_base::{Explain, MapId, WallClock};
use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_doc::Bookkeeping;
use fantasymapcraft_doc::reference::MAX_PICTURE_BYTES;
use fantasymapcraft_engine::tools::save::Saving;
use fantasymapcraft_engine::{Authority, Caller, Effects, LOCK_NAME, Outcome, Refusal, Registry, Session};
use fantasymapcraft_format::{Build, BundleLimits, Stamp, bundle};
use fantasymapcraft_journal::Seq;
use serde_json::{Value, json};

use super::{SessionSnapshot, generate, pick, short};
use crate::memfs::{Fault, MemFs};

/// The files put into each folder, by name.
type Planted = BTreeMap<&'static str, BTreeMap<String, Vec<u8>>>;

struct FixedWallClock;

impl WallClock for FixedWallClock {
    fn unix_ms(&self) -> i64 {
        1_700_000_000_000
    }
}

/// A virtual stream that can claim a huge `file_len()` and yield a large zero-padded payload
/// without storing multi-megabyte fixtures across every test case.
#[derive(Clone)]
struct VirtualStream {
    fs: MemFs,
    ops_name: Name,
    prefix: Vec<u8>,
    total_len: u64,
    claimed_len: u64,
    pos: u64,
}

impl Source for VirtualStream {
    fn file_len(&self) -> Result<u64, IoRefusal> {
        Ok(self.claimed_len)
    }

    fn read(&mut self, buf: &mut [u8]) -> Result<usize, IoRefusal> {
        // Touch a 1-byte file in `_ops` so `MemFs` counts this read and can inject `ReadFails`/`Crash`.
        let mut probe = self.fs.dir("_ops").open_read(&self.ops_name)?;
        let mut one = [0u8; 1];
        let _ = probe.read(&mut one)?;

        if self.pos >= self.total_len || buf.is_empty() {
            return Ok(0);
        }
        let rem = self.total_len.saturating_sub(self.pos);
        let n = usize::try_from(rem.min(u64::try_from(buf.len()).unwrap_or(u64::MAX))).unwrap_or(buf.len());
        let Some(dst) = buf.get_mut(..n) else {
            return Err(IoRefusal::new(RefusalKind::Io, "invalid buffer slice"));
        };
        dst.fill(0);
        let pos_usize = usize::try_from(self.pos).ok();
        if let Some(start) = pos_usize.filter(|&p| p < self.prefix.len()) {
            let end = self.prefix.len().min(start.saturating_add(n));
            let copy_len = end.saturating_sub(start);
            if let (Some(to), Some(from)) = (dst.get_mut(..copy_len), self.prefix.get(start..end)) {
                to.copy_from_slice(from);
            }
        }
        self.pos = self.pos.saturating_add(u64::try_from(n).unwrap_or(0));
        Ok(n)
    }
}

/// An in-memory confined authority (`/read` read-only, `/write` readable and writable; relative
/// single-component names resolve in `/write`; `/outside` and traversal paths are refused).
struct ConfinedMemFs {
    fs: MemFs,
    streams: BTreeMap<(&'static str, Name), (Vec<u8>, u64, u64)>,
    ops_name: Name,
}

impl ConfinedMemFs {
    fn new(fixtures: &Fixtures) -> Result<(Self, Planted), String> {
        let fs = MemFs::new();
        let ops_name = Name::new("probe").map_err(|e| e.to_string())?;
        fs.plant("_ops", &ops_name, b"x");

        let mut planted: Planted = BTreeMap::new();
        let mut put = |dir: &'static str, file: &str, bytes: &[u8]| -> Result<(), String> {
            let n = Name::new(file).map_err(|e| format!("fixture {dir}/{file}: {e}"))?;
            fs.plant(dir, &n, bytes);
            planted.entry(dir).or_default().insert(file.to_owned(), bytes.to_vec());
            Ok(())
        };

        // Outside both roots: must never be read, overwritten or deleted.
        put("outside", "secret.txt", b"outside secret")?;
        put("outside", "outside.fmap", &fixtures.other_fmap)?;

        // Read root: good picture, empty, cut-off, huge-claiming and wrong files, plus bystanders.
        put("read", "bystander.txt", b"read bystander")?;
        put("read", "good.png", &fixtures.good_png)?;
        put("read", "empty.png", b"")?;
        put("read", "cutoff4.png", &fixtures.cutoff_png_4)?;
        put("read", "cutoff_ihdr.png", &fixtures.cutoff_png_ihdr)?;
        put("read", "cutoff_idat.png", &fixtures.cutoff_png_idat)?;
        put("read", "huge.png", &fixtures.huge_png)?;
        put("read", "cutoff3.jpg", b"\xFF\xD8\xFF")?;
        put("read", "cutoff_sof.jpg", b"\xFF\xD8\xFF\xC0\x00\x11\x08\x00")?;
        put("read", "huge.jpg", &fixtures.huge_jpg)?;
        put("read", "wrong.txt", b"not a picture or map at all")?;
        put("read", "wrong.svg", b"<svg xmlns='http://www.w3.org/2000/svg'/>")?;
        put("read", "wrong.pdf", b"%PDF-1.7\n")?;
        put("read", "other.fmap", &fixtures.other_fmap)?;
        put("read", "cutoff_head.fmap", &fixtures.cutoff_fmap_head)?;
        put("read", "huge.fmap", &fixtures.huge_fmap)?;

        // Write root: bystander files (including a reserved temporary sibling) and bad destinations.
        put("write", "bystander.txt", b"write bystander")?;
        put("write", "keep.fmap", &fixtures.other_fmap)?;
        put("write", "keep.0.fmc-tmp", b"another processes temporary file")?;
        put("write", "good_in_write.png", &fixtures.good_png)?;
        put("write", "empty_dest.fmap", b"")?;
        put("write", "cutoff4_dest.fmap", &fixtures.cutoff_fmap_4)?;
        put("write", "cutoff_head_dest.fmap", &fixtures.cutoff_fmap_head)?;
        put("write", "cutoff_half_dest.fmap", &fixtures.cutoff_fmap_half)?;
        put("write", "huge_dest.fmap", &fixtures.huge_fmap)?;
        put("write", "wrong_dest.txt", b"plain text at destination")?;
        put("write", "picture_dest.png", &fixtures.good_png)?;
        put("write", "other_dest.fmap", &fixtures.other_fmap)?;
        put("write", "open_dest.fmap", &fixtures.open_fmap)?;
        put("write", "newer_dest.fmap", &fixtures.newer_fmap)?;
        put("write", "next_ver_dest.fmap", &fixtures.next_ver_fmap)?;
        put("write", "older_dest.fmap", &fixtures.older_fmap)?;

        let mut streams = BTreeMap::new();
        let over_limit = MAX_PICTURE_BYTES.saturating_add(65_536);
        streams.insert(("read", Name::new("oversized.png").map_err(|e| e.to_string())?), (fixtures.good_png.clone(), over_limit, u64::MAX));
        streams.insert(
            ("read", Name::new("huge_len_cutoff.png").map_err(|e| e.to_string())?),
            (fixtures.cutoff_png_ihdr.clone(), fixtures.cutoff_png_ihdr.len() as u64, u64::MAX),
        );

        Ok((Self { fs, streams, ops_name }, planted))
    }

    fn resolve(&self, req: &PathRequest, write: bool) -> Result<(&'static str, Name), IoRefusal> {
        let raw = req.as_str();
        if raw.contains('\\') || raw.split('/').any(|part| part == "..") {
            return Err(IoRefusal::new(RefusalKind::Denied, format!("{req}: path traversal is not allowed")));
        }
        if let Some(rest) = raw.strip_prefix("/read/") {
            if write {
                return Err(IoRefusal::new(RefusalKind::Denied, format!("write {req}: /read is read-only")));
            }
            return Ok(("read", Name::new(rest)?));
        }
        if let Some(rest) = raw.strip_prefix("/write/") {
            return Ok(("write", Name::new(rest)?));
        }
        if raw.starts_with('/') {
            return Err(IoRefusal::new(RefusalKind::Denied, format!("{req}: outside the confined roots")));
        }
        Ok(("write", Name::new(raw)?))
    }
}

impl io::Authority for ConfinedMemFs {
    fn describe(&self) -> AuthorityKind {
        AuthorityKind::Confined { read_roots: vec!["/read".to_owned()], write_roots: vec!["/write".to_owned()] }
    }

    fn open_read(&self, req: &PathRequest) -> Result<Box<dyn Source>, IoRefusal> {
        let (dir, name) = self.resolve(req, false)?;
        if let Some((prefix, total_len, claimed_len)) = self.streams.get(&(dir, name.clone())) {
            return Ok(Box::new(VirtualStream {
                fs: self.fs.clone(),
                ops_name: self.ops_name.clone(),
                prefix: prefix.clone(),
                total_len: *total_len,
                claimed_len: *claimed_len,
                pos: 0,
            }));
        }
        self.fs.dir(dir).open_read(&name)
    }

    fn replace_target(&self, req: &PathRequest) -> Result<ReplaceTarget, IoRefusal> {
        let (dir, name) = self.resolve(req, true)?;
        name.ensure_unreserved()?;
        Ok(ReplaceTarget { dir: Box::new(self.fs.dir(dir)), name })
    }
}

struct Fixtures {
    good_png: Vec<u8>,
    cutoff_png_4: Vec<u8>,
    cutoff_png_ihdr: Vec<u8>,
    cutoff_png_idat: Vec<u8>,
    huge_png: Vec<u8>,
    huge_jpg: Vec<u8>,
    other_fmap: Vec<u8>,
    open_fmap: Vec<u8>,
    open_map_id: MapId,
    cutoff_fmap_4: Vec<u8>,
    cutoff_fmap_head: Vec<u8>,
    cutoff_fmap_half: Vec<u8>,
    huge_fmap: Vec<u8>,
    newer_fmap: Vec<u8>,
    next_ver_fmap: Vec<u8>,
    older_fmap: Vec<u8>,
}

impl Fixtures {
    fn build() -> Result<Self, String> {
        let mut good_png = Vec::new();
        png::Encoder::new(&mut good_png, 2, 2)
            .write_header()
            .and_then(|mut w| w.write_image_data(&[20, 80, 140, 220]))
            .map_err(|e| format!("good png: {e}"))?;
        let cutoff_png_4 = good_png.get(..4).ok_or_else(|| "png too short".to_owned())?.to_vec();
        let cutoff_png_ihdr = good_png.get(..16).ok_or_else(|| "png too short".to_owned())?.to_vec();
        let cutoff_png_idat = good_png.get(..good_png.len().saturating_sub(6)).ok_or_else(|| "png too short".to_owned())?.to_vec();

        // Valid PNG signature + IHDR (with valid CRC) claiming 100,000 x 100,000 pixels, followed
        // by an IDAT chunk header so `png::Decoder::read_info` returns those dimensions to `Most::check`.
        let mut huge_png = Vec::new();
        {
            let _ = png::Encoder::new(&mut huge_png, 100_000, 100_000).write_header().map_err(|e| format!("huge png: {e}"))?;
        }
        // Trim any trailing IEND written when the writer dropped, then append a 1-byte IDAT header.
        if let Some(iend) = huge_png.windows(4).rposition(|w| w == b"IEND") {
            huge_png.truncate(iend.saturating_sub(4));
        }
        huge_png.extend_from_slice(b"\x00\x00\x00\x01IDAT\x00\x00\x00\x00\x00");

        // JPEG SOI + SOF0 claiming 65,535 x 65,535 pixels (1 component, usual sampling).
        let huge_jpg = vec![0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x0B, 0x08, 0xFF, 0xFF, 0xFF, 0xFF, 0x01, 0x01, 0x11, 0x00, 0xFF, 0xD9];

        let reg = Registry::with_all_tools().map_err(|e| format!("registry: {e:?}"))?;
        let make_fmap = |nonce: [u8; 16], seed: u64| -> Result<(MapId, Vec<u8>), String> {
            let mut s = Session::new().with_nonce(nonce);
            super::call(&reg, &mut s, "map.new", json!({ "kind": "world", "seed": seed })).map_err(|e| format!("map.new: {e:?}"))?;
            let map = s.map().ok_or_else(|| "no map".to_owned())?;
            let id = map.meta().id;
            let mut bk = Bookkeeping::default();
            bk.ids.raise_floor(map.max_id().map_or(1, |i| i.raw().saturating_add(1)));
            let stamp = Stamp::new("fantasymapcraft-test/0.1.0", 1_700_000_000_000, 1_700_000_000_000).map_err(|e| format!("stamp: {e:?}"))?;
            let bytes = bundle::write(map, &bk, Seq::new(0), &stamp, &BundleLimits::default(), Build::CURRENT).map_err(|e| format!("bundle: {e:?}"))?;
            Ok((id, bytes))
        };
        let (_, other_fmap) = make_fmap([0xA5; 16], 11)?;
        let (open_map_id, open_fmap) = make_fmap([0x5A; 16], 22)?;
        let cutoff_fmap_4 = other_fmap.get(..4).ok_or_else(|| "fmap too short".to_owned())?.to_vec();
        let cutoff_fmap_head = other_fmap.get(..80.min(other_fmap.len())).ok_or_else(|| "fmap too short".to_owned())?.to_vec();
        let cutoff_fmap_half = other_fmap.get(..other_fmap.len() / 2).ok_or_else(|| "fmap too short".to_owned())?.to_vec();

        // Patch `document.json`'s uncompressed size fields in the ZIP local and central headers to `u32::MAX`.
        let mut huge_fmap = other_fmap.clone();
        let needle = b"document.json";
        let positions: Vec<usize> = huge_fmap.windows(needle.len()).enumerate().filter_map(|(i, w)| (w == needle).then_some(i)).collect();
        for pos in positions {
            // Local file header (`PK\x03\x04` 30 bytes before name -> uncompressed size at `pos - 8`).
            if pos >= 30
                && huge_fmap.get(pos - 30..pos - 26) == Some(b"PK\x03\x04")
                && let Some(field) = huge_fmap.get_mut(pos - 8..pos - 4)
            {
                field.copy_from_slice(&u32::MAX.to_le_bytes());
            }
            // Central directory header (`PK\x01\x02` 46 bytes before name -> uncompressed size at `pos - 22`).
            if pos >= 46
                && huge_fmap.get(pos - 46..pos - 42) == Some(b"PK\x01\x02")
                && let Some(field) = huge_fmap.get_mut(pos - 22..pos - 18)
            {
                field.copy_from_slice(&u32::MAX.to_le_bytes());
            }
        }

        let newer_fmap = crate::newer::file(&other_fmap).map_err(|e| format!("newer fmap: {e:?}"))?;
        let next_ver_fmap = crate::newer::next_version(&other_fmap).map_err(|e| format!("next_version fmap: {e:?}"))?;
        let older_fmap = crate::newer::older(&other_fmap).map_err(|e| format!("older fmap: {e:?}"))?;

        Ok(Self {
            good_png,
            cutoff_png_4,
            cutoff_png_ihdr,
            cutoff_png_idat,
            huge_png,
            huge_jpg,
            other_fmap,
            open_fmap,
            open_map_id,
            cutoff_fmap_4,
            cutoff_fmap_head,
            cutoff_fmap_half,
            huge_fmap,
            newer_fmap,
            next_ver_fmap,
            older_fmap,
        })
    }
}

/// Attaches `Saving` backed by an in-memory lock folder where `open_map_id` is already locked by
/// another holder, so `map.save` exercises its destination and lock checks.
fn with_test_saving(session: &Session, open_map_id: MapId) -> Result<(Session, Box<dyn LockGuard>), String> {
    let locks = MemFs::new();
    let lock_file = Name::new(LOCK_NAME).map_err(|e| e.to_string())?;
    let held = locks.dir(&open_map_id.to_string()).try_lock(&lock_file).map_err(|e| e.to_string())?;
    let folders = Arc::new(move |id: &Name| -> Result<OwnedDir, IoRefusal> { Ok(OwnedDir::new(Box::new(locks.dir(id.as_str())))) });
    let saving = Saving { app: "fantasymapcraft-test/0.1.0".to_owned(), clock: Arc::new(FixedWallClock), folders };
    Ok((session.clone().with_saving(saving), held))
}

/// Reads every file in `dir` of `fs` as `(name, bytes)`.
fn snapshot_dir(fs: &MemFs, dir: &str) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let cap = fs.dir(dir);
    let entries = cap.list().map_err(|e| format!("list {dir}: {e}"))?;
    let mut out = BTreeMap::new();
    for entry in entries {
        let mut bytes = Vec::new();
        cap.open_read(&entry.name).and_then(|mut s| s.read_to_end(&mut bytes)).map_err(|e| format!("read {dir}/{}: {e}", entry.name))?;
        out.insert(entry.name.as_str().to_owned(), bytes);
    }
    Ok(out)
}

/// One call's surroundings: a fresh confined authority with everything planted, and a session that may save.
struct Room {
    fs: MemFs,
    planted: Planted,
    files: Arc<dyn io::Authority>,
    session: Session,
    _open_elsewhere: Box<dyn LockGuard>,
}

impl Room {
    fn new(base: &Session, fixtures: &Fixtures) -> Result<Self, String> {
        let (confined, planted) = ConfinedMemFs::new(fixtures)?;
        let fs = confined.fs.clone();
        let (session, held) = with_test_saving(base, fixtures.open_map_id)?;
        Ok(Self { fs, planted, files: Arc::new(confined), session, _open_elsewhere: held })
    }

    fn call(&mut self, r: &Registry, id: &str, params: Value) -> Result<Outcome, Refusal> {
        let authority = Authority::with_files(Caller::Mcp, Arc::clone(&self.files));
        r.invoke(&mut self.session, id, params, &authority, &CancelToken::new(), &NoProgress)
    }

    /// `export.again` has something to repeat only after an export: makes one, to [`AGAIN`].
    fn ready_for(&mut self, r: &Registry, id: &str) -> Result<(), String> {
        if id == "export.again" && self.session.map().is_some() && self.session.look().is_some() {
            self.call(r, "export.png", json!({ "out": AGAIN, "width": 16 })).map_err(|e| format!("the export to repeat: {e:?}"))?;
            self.planted.insert("write", snapshot_dir(&self.fs, "write")?);
        }
        Ok(())
    }

    /// Puts `bytes` at `target`, or nothing.
    fn put(&mut self, target: &str, bytes: Option<&[u8]>) -> Result<(), String> {
        let name = Name::new(target).map_err(|e| e.to_string())?;
        match bytes {
            Some(bytes) => self.fs.plant("write", &name, bytes),
            None => {
                let dir = self.fs.dir("write");
                match dir.remove(&name).and_then(|()| dir.sync()) {
                    Err(e) if e.kind() != RefusalKind::NotFound => return Err(e.to_string()),
                    _ => {}
                }
            }
        }
        self.planted.insert("write", snapshot_dir(&self.fs, "write")?);
        Ok(())
    }

    fn written(&self, target: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(snapshot_dir(&self.fs, "write")?.remove(target))
    }

    /// No planted file but `target` was changed or removed, and what is new beside it is named after it: its temporary file, or
    /// what was there before kept aside, whole. Gives the names of those.
    fn others_stay(&self, target: Option<&str>, label: &str) -> Result<Vec<String>, String> {
        let mut beside = Vec::new();
        for (dir, planted) in self.planted.iter() {
            let now = snapshot_dir(&self.fs, dir)?;
            let target = target.filter(|_| *dir == "write");
            if let Some((name, _)) = planted.iter().find(|(name, bytes)| Some(name.as_str()) != target && now.get(*name) != Some(*bytes)) {
                return Err(format!("{label}: changed or removed {dir}/{name}"));
            }
            for (name, bytes) in now.iter().filter(|(name, _)| !planted.contains_key(*name) && Some(name.as_str()) != target) {
                let Some(target) = target else { return Err(format!("{label}: made {dir}/{name}")) };
                let stem = target.rsplit_once('.').map_or(target, |(stem, _)| stem);
                let temporary = name.starts_with(&format!("{target}.")) && name.ends_with(TEMP_SUFFIX);
                let aside = name.starts_with(&format!("{stem} (")) && planted.get(target) == Some(bytes);
                if !temporary && !aside {
                    return Err(format!("{label}: made {dir}/{name}"));
                }
                beside.push(name.clone());
            }
        }
        Ok(beside)
    }
}

/// What the export repeated by `export.again` wrote.
const AGAIN: &str = "again.png";

/// The parameter that names `id`'s file: what it reads, or else what it writes.
fn file_key(r: &Registry, id: &str) -> &'static str {
    if r.get(id).is_some_and(|s| s.effects.contains(Effects::READS_FILES)) { "path" } else { "out" }
}

fn with(params: &Value, more: Value) -> Value {
    let mut params = params.clone();
    if let (Some(to), Value::Object(more)) = (params.as_object_mut(), more) {
        to.extend(more);
    }
    params
}

/// The name in the write root `params` asks `id` to write, if any.
fn write_target(r: &Registry, id: &str, params: &Value) -> Option<String> {
    if id == "export.again" {
        return Some(AGAIN.to_owned());
    }
    if file_key(r, id) != "out" {
        return None;
    }
    let out = params.get("out")?.as_str()?;
    Name::new(out.strip_prefix("/write/").unwrap_or(out)).ok().map(|n| n.as_str().to_owned())
}

/// `id` with every file it may be given, each with whether it is to be done: `clean` is a call that is.
fn file_cases(id: &str, key: &str, clean: &Value) -> Vec<(Value, bool)> {
    let of = |names: &[&str], done: bool, more: Value| -> Vec<(Value, bool)> {
        names.iter().map(|name| (with(&with(clean, more.clone()), json!({ key: name })), done)).collect()
    };
    let none = json!({});
    if id == "export.again" {
        return vec![(none, true)];
    }
    if key == "path" {
        let bad = [
            "/read/missing.png",
            "/read/empty.png",
            "/read/cutoff4.png",
            "/read/cutoff_ihdr.png",
            "/read/cutoff_idat.png",
            "/read/huge.png",
            "/read/oversized.png",
            "/read/huge_len_cutoff.png",
            "/read/cutoff3.jpg",
            "/read/cutoff_sof.jpg",
            "/read/huge.jpg",
            "/read/wrong.txt",
            "/read/wrong.svg",
            "/read/wrong.pdf",
            "/read/other.fmap",
            "/read/cutoff_head.fmap",
            "/read/huge.fmap",
            "/outside/secret.txt",
            "../outside/secret.txt",
            "/READ/good.png",
        ];
        return [of(&["/read/good.png", "good_in_write.png"], true, none.clone()), of(&bad, false, none)].concat();
    }
    let free = ["fresh.out", "/write/fresh.out"];
    let barred = ["/read/other.fmap", "/read/fresh.out", "/outside/outside.fmap", "/outside/fresh.out", "../outside/outside.fmap", "keep.0.fmc-tmp"];
    let no_map = ["cutoff4_dest.fmap", "cutoff_head_dest.fmap", "wrong_dest.txt", "picture_dest.png"];
    // Damaged, and still told to be maps: neither a map nor a picture goes over them.
    let damaged = ["cutoff_half_dest.fmap", "huge_dest.fmap"];
    let maps = ["other_dest.fmap", "open_dest.fmap", "newer_dest.fmap", "next_ver_dest.fmap", "older_dest.fmap"];
    if id == "map.save" {
        let asked = [
            json!({ "replace": false, "replace_older": false }),
            json!({ "replace": true, "replace_older": false }),
            json!({ "replace": true, "replace_older": true }),
        ];
        let mut out = Vec::new();
        for (i, more) in asked.into_iter().enumerate() {
            out.extend(of(&free, true, more.clone()));
            out.extend(of(&barred, false, more.clone()));
            out.extend(of(&no_map, false, more.clone()));
            out.extend(of(&damaged, false, more.clone()));
            // An interrupted save may leave an empty file: nothing is lost with it.
            out.extend(of(&["empty_dest.fmap"], i > 0, more.clone()));
            out.extend(of(&["open_dest.fmap", "newer_dest.fmap", "next_ver_dest.fmap"], false, more.clone()));
            // While the version is a draft, a plain map is in an older format than one with more on it; final, both are in the same.
            out.extend(of(&["other_dest.fmap"], if fantasymapcraft_format::bundle::DRAFT { i > 1 } else { i > 0 }, more.clone()));
            out.extend(of(&["older_dest.fmap"], i > 1, more));
        }
        return out;
    }
    let done = [of(&free, true, none.clone()), of(&no_map, true, none.clone()), of(&["empty_dest.fmap"], true, none.clone())].concat();
    [done, of(&barred, false, none.clone()), of(&damaged, false, none.clone()), of(&maps, false, none)].concat()
}

/// Runs `id` as JSON and as text, each in a room of its own; whether it was done.
fn try_call(r: &Registry, base: &Session, id: &'static str, params: &Value, fixtures: &Fixtures, ready: bool, label: &str) -> Result<bool, String> {
    let spec = r.get(id).ok_or_else(|| format!("{id}: not registered"))?;
    let target = write_target(r, id, params);
    let mut done = Vec::new();
    for as_text in [false, true] {
        let mut room = Room::new(base, fixtures)?;
        if ready {
            room.ready_for(r, id)?;
        }
        let before = SessionSnapshot::of(&room.session);
        let result = if as_text {
            let authority = Authority::with_files(Caller::Cli, Arc::clone(&room.files));
            // An export is repeated for the caller that made it.
            let authority = if id == "export.again" { Authority::with_files(Caller::Mcp, Arc::clone(&room.files)) } else { authority };
            r.invoke_text(&mut room.session, id, &params.to_string(), &authority, &CancelToken::new(), &NoProgress)
        } else {
            room.call(r, id, params.clone())
        };
        match &result {
            Ok(_) => {
                if !spec.status.is_ready() {
                    return Err(format!("{label}: a partial command succeeded"));
                }
                if !room.session.map().is_none_or(|m| m.validate().is_ok()) {
                    return Err(format!("{label}: the committed map is not valid"));
                }
                if let Some(target) = &target
                    && room.written(target)?.is_none_or(|b| b.is_empty())
                {
                    return Err(format!("{label}: done, and nothing was written"));
                }
            }
            Err(refusal) => {
                if refusal.message().english().trim().is_empty() {
                    return Err(format!("{label}: refused without a message"));
                }
                if refusal.status != Some(spec.status) {
                    return Err(format!("{label}: the refusal does not carry the status"));
                }
                before.verify_unchanged(&room.session, label)?;
            }
        }
        // No fault, so nothing is left beside; and a refusal leaves the destination too.
        let beside = room.others_stay(target.as_deref().filter(|_| result.is_ok()), label)?;
        if !beside.is_empty() {
            return Err(format!("{label}: left {beside:?}"));
        }
        done.push(result.is_ok());
    }
    if done.first() != done.last() {
        return Err(format!("{label}: done as JSON or as text, not both: {done:?}"));
    }
    Ok(done.contains(&true))
}

/// Runs `clean` with each fault at steps from its first to its last: what it reads or writes fails there, or the power goes.
/// A write is all there or as it was, and all there once it was said to be done; a read that failed is refused. What went otherwise.
fn faults(r: &Registry, base: &Session, id: &'static str, clean: &Value, fixtures: &Arc<Fixtures>, deadline: Duration) -> Result<Vec<String>, String> {
    let mut wrong = Vec::new();
    let target = write_target(r, id, clean);
    let previous: Vec<Option<Vec<u8>>> = match &target {
        Some(_) if id == "map.save" => vec![None, Some(fixtures.other_fmap.clone())],
        Some(_) => vec![None, Some(b"an earlier export".to_vec())],
        None => vec![None],
    };
    let mut fired = BTreeSet::new();
    for old in previous {
        let prepare = {
            let (r, base, fixtures, target, old) = (r.clone(), base.clone(), Arc::clone(fixtures), target.clone(), old.clone());
            move || -> Result<Room, String> {
                let mut room = Room::new(&base, &fixtures)?;
                room.ready_for(&r, id)?;
                if let Some(target) = &target {
                    room.put(target, old.as_deref())?;
                }
                Ok(room)
            }
        };
        let mut room = prepare()?;
        let start = room.fs.ops();
        room.call(r, id, clean.clone()).map_err(|e| format!("{id}: {clean} is refused with no fault: {e:?}"))?;
        let steps = room.fs.ops() - start;
        let whole = target.as_deref().map(|t| room.written(t)).transpose()?.flatten();
        // The first and last steps and some between: a long export writes in many.
        let some = (0..steps).filter(|s| *s < 8 || *s + 8 >= steps || s % (steps / 8).max(1) == 0);
        for step in some {
            for fault in [
                Fault::ReadFails,
                Fault::DiskFull,
                Fault::PartialWrite { keep: 5 },
                Fault::SyncFails,
                Fault::RenameFails,
                Fault::TornWrite { keep: 5 },
                Fault::Crash,
            ] {
                let label = format!("{id} over {}, {fault:?} at step {step} of {steps}", if old.is_some() { "a file" } else { "nothing" });
                let (r, prepare, clean, target, old, whole) = (r.clone(), prepare.clone(), clean.clone(), target.clone(), old.clone(), whole.clone());
                let name = label.clone();
                let hit = with_deadline(deadline, &name, move || -> Result<Option<&'static str>, String> {
                    let mut room = prepare()?;
                    let before = SessionSnapshot::of(&room.session);
                    room.fs.inject(room.fs.ops() + step, fault);
                    let result = room.call(&r, id, clean);
                    let hit = room.fs.fired().first().map(|(_, f)| kind(f));
                    // One that did not come in the call is not to come in the look at the files after it.
                    room.fs.disarm();
                    let state = |room: &Room, when: &str| -> Result<Vec<String>, String> {
                        if let Some(target) = &target {
                            let now = room.written(target)?;
                            if now != whole && (now != old || result.is_ok()) {
                                return Err(format!(
                                    "{label}: {when}, {} is there, done: {}",
                                    now.map_or("nothing".into(), |b| format!("{} bytes", b.len())),
                                    result.is_ok()
                                ));
                            }
                        }
                        room.others_stay(target.as_deref(), &format!("{label}: {when}"))
                    };
                    // While the power is on, what it could not finish is taken away again.
                    if !room.fs.is_crashed() {
                        let beside = state(&room, "after it")?;
                        if !beside.is_empty() {
                            return Err(format!("{label}: left {beside:?}"));
                        }
                    }
                    room.fs.reboot();
                    state(&room, "after the power went")?;
                    match &result {
                        Ok(_) if hit.is_some() && target.is_none() => return Err(format!("{label}: done, though its file could not be read")),
                        Ok(_) if room.session.map().is_some_and(|m| m.validate().is_err()) => return Err(format!("{label}: the map is not valid")),
                        Ok(_) => {}
                        Err(e) if e.message().english().trim().is_empty() => return Err(format!("{label}: refused without a message")),
                        Err(e) if hit.is_none() => return Err(format!("{label}: refused with no fault: {e:?}")),
                        Err(_) => before.verify_unchanged(&room.session, &label)?,
                    }
                    Ok(hit)
                });
                match hit {
                    Ok(hit) => fired.extend(hit),
                    Err(e) => wrong.push(e),
                }
            }
        }
    }
    let due: &[&str] = if target.is_some() { &["crash", "full", "part", "rename", "sync", "torn"] } else { &["crash", "read"] };
    if let Some(never) = due.iter().find(|k| !fired.contains(*k)) {
        wrong.push(format!("{id}: the fault {never:?} never came: {fired:?}"));
    }
    Ok(wrong)
}

fn kind(fault: &Fault) -> &'static str {
    match fault {
        Fault::Crash => "crash",
        Fault::TornWrite { .. } | Fault::TornWriteRanges { .. } => "torn",
        Fault::PartialWrite { .. } => "part",
        Fault::SyncFails => "sync",
        Fault::RenameFails => "rename",
        Fault::DiskFull => "full",
        Fault::ReadFails => "read",
    }
}

/// Sweeps every registered spec that reads or writes files, under a confined in-memory authority: over each kind of bad file
/// (each done or refused as said here), with parameters of its schema, and with each fault at steps of a call that is done.
/// `sessions` must hold one on which `valid`'s first call of it is done.
pub fn every_file_spec_survives_bad_files_and_faults(
    r: &Registry,
    sessions: Vec<Session>,
    valid: Vec<(&'static str, Value)>,
    count: usize,
    deadline: Duration,
) -> Result<(), String> {
    let ids: Vec<&'static str> = r.all().filter(|s| s.effects.uses_files()).map(|s| s.id).collect();
    if ids.is_empty() {
        return Err("no command uses files".to_owned());
    }
    let fixtures = Arc::new(Fixtures::build()?);
    let (r, sessions) = (Arc::new(r.clone()), Arc::new(sessions));
    let mut wrong = Vec::new();
    for (n, id) in ids.into_iter().enumerate() {
        let key = file_key(&r, id);
        let first = valid.iter().find(|(v, _)| *v == id).map(|(_, p)| p).ok_or_else(|| format!("{id} has no deterministic valid case"))?;
        let clean = match id {
            "export.again" => first.clone(),
            "map.save" => with(first, json!({ "out": "clean.fmap", "replace": true, "replace_older": true })),
            _ => with(first, json!({ key: if key == "path" { "/read/good.png" } else { "clean.out" } })),
        };
        // Bad files are met only on a map the good one works on: elsewhere all are refused, and for another reason.
        let mut works = None;
        for (i, base) in sessions.iter().enumerate() {
            if base.map().is_some() && base.look().is_some() && try_call(&r, base, id, &clean, &fixtures, true, &format!("{id} on session {i}"))? {
                works = Some(base);
                break;
            }
        }
        let base = works.ok_or_else(|| format!("{id}: {clean} is done on no session"))?;
        for (params, done) in file_cases(id, key, &clean) {
            let label = format!("{id} {}", short(&params));
            let (r, base, fixtures, name) = (Arc::clone(&r), base.clone(), Arc::clone(&fixtures), label.clone());
            match with_deadline(deadline, &name, move || try_call(&r, &base, id, &params, &fixtures, true, &label)) {
                Ok(was) if was == done => {}
                Ok(was) => wrong.push(format!("{name}: {}", if was { "done" } else { "refused" })),
                Err(e) => wrong.push(e),
            }
        }
        // A map of the same format, which `replace` is enough for.
        if id == "map.save" {
            let mut room = Room::new(base, &fixtures)?;
            room.call(&r, id, clean.clone()).map_err(|e| format!("{id}: {e:?}"))?;
            let same = room.written("clean.fmap")?;
            for replace in [false, true] {
                let mut room = Room::new(base, &fixtures)?;
                room.put("same.fmap", same.as_deref())?;
                let done = room.call(&r, id, json!({ "out": "same.fmap", "replace": replace })).is_ok();
                if done != replace {
                    wrong.push(format!("map.save over a map, replace {replace}: done {done}"));
                }
            }
        }
        // `export.again` where a map came to be meanwhile leaves it.
        if id == "export.again" {
            let mut room = Room::new(base, &fixtures)?;
            room.ready_for(&r, id)?;
            room.put(AGAIN, Some(&fixtures.other_fmap))?;
            if room.call(&r, id, clean.clone()).is_ok() || !room.others_stay(None, id)?.is_empty() {
                wrong.push("export.again went over a map".to_owned());
            }
        }

        let schema =
            serde_json::to_value(r.get(id).ok_or_else(|| format!("{id}: not registered"))?.params.schema()).map_err(|e| format!("{id}: schema: {e:?}"))?;
        let mut rng = Rng(0xbadf_11e0 + n as u64);
        let files: Vec<Value> = file_cases(id, key, &clean).iter().filter_map(|(p, _)| p.get(key).cloned()).collect();
        for case in 0..count {
            let mut params = generate(&schema, &schema, &mut rng, 0);
            // As wide as may be is a big picture, which says nothing of files.
            if let Some(width) = clean.get("width").filter(|_| params.is_object() && params.get("width").is_none_or(Value::is_null)) {
                params = with(&params, json!({ "width": width }));
            }
            // Half of them name one of the files.
            if case % 2 == 0 && !files.is_empty() && params.is_object() {
                params = with(&params, json!({ key: pick(&mut rng, &files) }));
            }
            let label = format!("{id} file-case {case}: {}", short(&params));
            let (r, sessions, fixtures, name) = (Arc::clone(&r), Arc::clone(&sessions), Arc::clone(&fixtures), label.clone());
            let tried = with_deadline(deadline, &name, move || {
                let base = sessions.get(case % sessions.len()).ok_or("no session")?;
                try_call(&r, base, id, &params, &fixtures, case % 4 != 0, &label)
            });
            wrong.extend(tried.err());
        }
        wrong.extend(faults(&r, base, id, &clean, &fixtures, deadline)?);
    }
    if wrong.is_empty() { Ok(()) } else { Err(format!("{wrong:#?}")) }
}
