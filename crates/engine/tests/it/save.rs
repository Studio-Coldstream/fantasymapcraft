//! `map.save`: what it writes, what it will not write over, and what a failing disk leaves.

use std::sync::Arc;

use fantasymapcraft_base::io::{
    Access, Authority as Files, AuthorityKind, DirCap, Found, IoRefusal, Name, OwnedDir, PathRequest, ReplaceTarget, Sink, Source, TempName,
};
use fantasymapcraft_base::{Explain, WallClock};
use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_doc::{Bookkeeping, Map, MapKind, MapMeta};
use fantasymapcraft_engine::tools::save::Saving;
use fantasymapcraft_engine::{Authority, Caller, LOCK_NAME, Session};
use fantasymapcraft_format::BundleLimits;
use fantasymapcraft_testkit::memfs::{Fault, MemFs, Outcome};
use serde_json::{Value, json};

use crate::{new_map, registry, world_session};

/// One folder of files, whose requests are names in it.
struct Folder(MemFs);

impl Files for Folder {
    fn describe(&self) -> AuthorityKind {
        AuthorityKind::User
    }
    fn open_read(&self, req: &PathRequest) -> Result<Box<dyn Source>, IoRefusal> {
        self.0.dir("out").open_read(&Name::new(req.as_str())?)
    }
    fn replace_target(&self, req: &PathRequest) -> Result<ReplaceTarget, IoRefusal> {
        Ok(ReplaceTarget { dir: Box::new(self.0.dir("out")), name: Name::new(req.as_str())? })
    }
}

#[derive(Debug)]
struct Still;

impl WallClock for Still {
    fn unix_ms(&self) -> i64 {
        1_800_000_000_000
    }
}

fn able(session: Session, fs: &MemFs) -> Session {
    let fs = fs.clone();
    session.with_saving(Saving { app: "test".into(), clock: Arc::new(Still), folders: Arc::new(move |id| Ok(OwnedDir::new(Box::new(fs.dir(id.as_str()))))) })
}

fn save(s: &mut Session, fs: &MemFs, params: Value) -> Result<Value, String> {
    let authority = Authority::with_files(Caller::Mcp, Arc::new(Folder(fs.clone())));
    let out = registry().invoke(s, "map.save", params, &authority, &CancelToken::new(), &NoProgress);
    out.map(|o| o.value).map_err(|e| e.message().english())
}

fn read(fs: &MemFs, name: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    fs.dir("out").open_read(&Name::new(name).unwrap()).ok()?.read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

fn map_in(bytes: &[u8]) -> Map {
    Session::from_bundle(bytes, None, &BundleLimits::default()).unwrap().map().unwrap().clone()
}

/// A session with a map of another id.
fn other_map(fs: &MemFs) -> Session {
    let map = new_map(MapKind::World, &mut Bookkeeping::default());
    let meta = MapMeta { id: fantasymapcraft_base::MapId::from_bytes([9; 16]), ..map.meta().clone() };
    able(Session::with_map(Map::new(meta, &mut Bookkeeping::default()).unwrap(), None).unwrap(), fs)
}

#[test]
fn a_map_is_saved_and_only_a_map_file_is_written_over_and_only_when_asked() {
    let fs = MemFs::new();
    let (s, map) = world_session();
    let mut plain = s.clone();
    assert!(save(&mut plain, &fs, json!({ "out": "a.fmap" })).is_err() && read(&fs, "a.fmap").is_none(), "a host that gives nothing to save with");
    let mut s = able(s, &fs);
    assert_eq!(save(&mut s, &fs, json!({ "out": "a.fmap" })).unwrap()["replaced"], false);
    assert_eq!(map_in(&read(&fs, "a.fmap").unwrap()).semantic_hash(), map.semantic_hash());

    // Another map over it: only when asked, and not while the map there is open elsewhere.
    let mut other = other_map(&fs);
    let first = read(&fs, "a.fmap").unwrap();
    assert!(save(&mut other, &fs, json!({ "out": "a.fmap" })).unwrap_err().contains("`replace`"));
    let open = fs.dir(&map.meta().id.to_string()).try_lock(&Name::new(LOCK_NAME).unwrap()).unwrap();
    assert!(save(&mut other, &fs, json!({ "out": "a.fmap", "replace": true })).unwrap_err().contains("is open in"));
    assert_eq!(read(&fs, "a.fmap").unwrap(), first);
    drop(open);
    assert_eq!(save(&mut other, &fs, json!({ "out": "a.fmap", "replace": true })).unwrap()["replaced"], true);
    assert_eq!(map_in(&read(&fs, "a.fmap").unwrap()).meta().id, other.map().unwrap().meta().id);

    // What is not a map is never replaced.
    fs.plant("out", &Name::new("sketch.png").unwrap(), b"a picture");
    assert!(save(&mut s, &fs, json!({ "out": "sketch.png", "replace": true })).unwrap_err().contains("not a map file"));
    assert_eq!(read(&fs, "sketch.png").unwrap(), b"a picture");
}

#[test]
fn a_save_the_disk_fails_leaves_the_old_file_or_none() {
    for fault in [Fault::DiskFull, Fault::PartialWrite { keep: 10 }, Fault::SyncFails, Fault::RenameFails] {
        for over in [false, true] {
            let mut failed = 0;
            for step in 0..12 {
                let fs = MemFs::new();
                let mut s = able(world_session().0, &fs);
                if over {
                    save(&mut other_map(&fs), &fs, json!({ "out": "a.fmap" })).unwrap();
                }
                let before = read(&fs, "a.fmap");
                fs.inject(fs.ops() + step, fault.clone());
                let saved = save(&mut s, &fs, json!({ "out": "a.fmap", "replace": over }));
                let after = read(&fs, "a.fmap");
                failed += u32::from(saved.is_err());
                // A folder's sync that fails after the rename leaves the new file whole, and is said.
                let whole = after.as_ref().is_some_and(|b| !b.is_empty() && map_in(b).semantic_hash() == s.map().unwrap().semantic_hash());
                assert!(whole || saved.is_err() && after == before, "{fault:?} at {step}, over a file: {over}: {saved:?}");
            }
            assert!(failed > 0, "{fault:?} never met the save");
        }
    }
}

/// That a file holds a copy of the same map proves nothing: an editor may have the map open from that file while this session
/// has it from an older one. Only the session whose recovery folder is locked writes over it.
#[test]
fn a_copy_of_the_same_map_is_not_written_over_while_another_session_has_it_open() {
    let fs = MemFs::new();
    let options = || fantasymapcraft_engine::DurableOptions::new(fantasymapcraft_format::Stamp::new("test", 0, 0).unwrap(), Arc::new(Still));
    let mut editor = able(world_session().0, &fs);
    let id = editor.map().unwrap().meta().id.to_string();
    save(&mut editor, &fs, json!({ "out": "b.fmap" })).unwrap();
    editor.attach(OwnedDir::new(Box::new(fs.dir(&id))), options()).unwrap();
    save(&mut editor, &fs, json!({ "out": "a.fmap" })).unwrap();
    let theirs = read(&fs, "a.fmap").unwrap();
    // A command line's session on the older copy, with no recovery folder of its own.
    let mut cli = able(Session::from_bundle(&read(&fs, "b.fmap").unwrap(), None, &BundleLimits::default()).unwrap(), &fs);
    let refused = save(&mut cli, &fs, json!({ "out": "a.fmap", "replace": true })).unwrap_err();
    assert!(refused.contains("is open in"), "{refused}");
    assert_eq!(read(&fs, "a.fmap").unwrap(), theirs);
    assert!(save(&mut editor, &fs, json!({ "out": "a.fmap" })).is_ok(), "whose lock it is saves on");
    drop(editor);
    assert!(save(&mut cli, &fs, json!({ "out": "a.fmap", "replace": true })).is_ok());
}

/// Killed anywhere, with whatever the disk kept: under the name is the file that was there, or none where there was none, or
/// the whole new one; and the save can be made again.
#[test]
fn kill_test_a_map_saved_by_command_is_there_whole_or_not_at_all() {
    for over in [false, true] {
        let mut killed = 0;
        for step in 0..40 {
            let fs = MemFs::new();
            if over {
                save(&mut other_map(&fs), &fs, json!({ "out": "a.fmap" })).unwrap();
            }
            let before = read(&fs, "a.fmap");
            let mut s = able(world_session().0, &fs);
            fs.inject(fs.ops() + step, Fault::Crash);
            let saved = save(&mut s, &fs, json!({ "out": "a.fmap", "replace": over }));
            killed += u32::from(fs.is_crashed());
            fs.reboot_with(Outcome::Seeded(step));
            let (after, case) = (read(&fs, "a.fmap"), format!("killed at step {step}, over a file: {over}"));
            let new = after.as_ref().filter(|a| Some(*a) != before.as_ref()).map(|bytes| map_in(bytes).semantic_hash());
            assert!(new.is_none_or(|new| new == s.map().unwrap().semantic_hash()), "{case}");
            assert!(new.is_some() || after == before && saved.is_err(), "{case}");
            save(&mut s, &fs, json!({ "out": "a.fmap", "replace": true })).unwrap_or_else(|e| panic!("{case}: again: {e}"));
        }
        assert!(killed > 5, "{killed}");
    }
}

/// A file that this session wrote and another program changed since is its own no longer: refused with the reason, and written
/// over when that is asked.
#[test]
fn a_file_of_this_sessions_changed_elsewhere_is_written_over_only_when_asked() {
    let fs = MemFs::new();
    let mut s = able(world_session().0, &fs);
    save(&mut s, &fs, json!({ "out": "a.fmap" })).unwrap();
    save(&mut s, &fs, json!({ "out": "a.fmap" })).unwrap();
    save(&mut other_map(&fs), &fs, json!({ "out": "b.fmap" })).unwrap();
    let theirs = read(&fs, "b.fmap").unwrap();
    fs.plant("out", &Name::new("a.fmap").unwrap(), &theirs);
    let refused = save(&mut s, &fs, json!({ "out": "a.fmap" })).unwrap_err();
    assert!(refused.contains("changed since this session wrote it") && refused.contains("`replace`"), "{refused}");
    assert_eq!(read(&fs, "a.fmap").unwrap(), theirs);
    save(&mut s, &fs, json!({ "out": "a.fmap", "replace": true })).unwrap();
    assert_eq!(map_in(&read(&fs, "a.fmap").unwrap()).semantic_hash(), s.map().unwrap().semantic_hash());
}

/// Closing a map over what was read of its file: changed meanwhile, the file stays as it is and the recovery folder keeps the map
/// with its edits; killed at any step, the file is the old one or the new one whole, and the edits are in one of the two places.
#[test]
fn kill_test_a_close_over_a_file_changed_meanwhile_loses_neither() {
    let name = || Name::new("a.fmap").unwrap();
    let options = || fantasymapcraft_engine::DurableOptions::new(fantasymapcraft_format::Stamp::new("test", 0, 0).unwrap(), Arc::new(Still));
    let stamp = fantasymapcraft_format::Stamp::new("test", 0, 0).unwrap();
    let recovery = |fs: &MemFs| OwnedDir::new(Box::new(fs.dir("recovery")));
    // An edited map with a recovery folder, whose file was read as it is on the disk.
    let edited = |fs: &MemFs| {
        save(&mut able(world_session().0, fs), fs, json!({ "out": "a.fmap" })).unwrap();
        let bytes = read(fs, "a.fmap").unwrap();
        let mut s = Session::from_bundle(&bytes, None, &BundleLimits::default()).unwrap();
        s.attach(recovery(fs), options()).unwrap();
        let title = json!({ "title": "Edited here" });
        registry().invoke(&mut s, "map.set_title", title, &Authority::without_files(Caller::Cli), &CancelToken::new(), &NoProgress).unwrap();
        (s, Found::File(fantasymapcraft_base::blake3::hash(&bytes)))
    };
    let target = |fs: &MemFs| ReplaceTarget { dir: Box::new(fs.dir("out")), name: name() };

    let fs = MemFs::new();
    let (mut s, found) = edited(&fs);
    let ours = s.map().unwrap().semantic_hash();
    save(&mut other_map(&fs), &fs, json!({ "out": "b.fmap" })).unwrap();
    let theirs = read(&fs, "b.fmap").unwrap();
    fs.plant("out", &name(), &theirs);
    assert!(s.close_over(&target(&fs), &stamp, found).unwrap_err().message().english().contains("left as it is"));
    drop(s);
    assert_eq!(read(&fs, "a.fmap").unwrap(), theirs);
    assert_eq!(Session::recover(recovery(&fs), None, options()).unwrap().0.map().unwrap().semantic_hash(), ours);

    let mut killed = 0;
    for step in 0..60 {
        let fs = MemFs::new();
        let (mut s, found) = edited(&fs);
        let before = read(&fs, "a.fmap");
        fs.inject(fs.ops() + step, Fault::Crash);
        let closed = s.close_over(&target(&fs), &stamp, found);
        drop(s);
        killed += u32::from(fs.is_crashed());
        fs.reboot_with(Outcome::Seeded(step));
        let after = read(&fs, "a.fmap");
        let written = after.as_ref().is_some_and(|b| map_in(b).semantic_hash() == ours);
        assert!(written || after == before && closed.is_err(), "killed at step {step}");
        let kept = Session::recover(recovery(&fs), None, options()).is_ok_and(|(s, _)| s.map().unwrap().semantic_hash() == ours);
        assert!(written || kept, "killed at step {step}: the edits are nowhere");
    }
    assert!(killed > 10, "{killed}");
}

fn put(fs: &MemFs, name: &str, bytes: &[u8]) {
    fs.plant("out", &Name::new(name).unwrap(), bytes);
}

/// A map only a later program reads is not opened, and says why; nothing is written over it, whatever is agreed to.
#[test]
fn a_later_programs_map_is_not_opened_and_never_written_over() {
    use fantasymapcraft_testkit::newer;
    let fs = MemFs::new();
    let mut s = able(world_session().0, &fs);
    save(&mut s, &fs, json!({ "out": "a.fmap" })).unwrap();
    let mine = read(&fs, "a.fmap").unwrap();
    for later in [newer::file(&mine).unwrap(), newer::next_version(&mine).unwrap()] {
        put(&fs, "later.fmap", &later);
        let refused = Session::from_bundle(&later, None, &BundleLimits::default()).map(drop).unwrap_err().message().english();
        assert!(refused.contains("Update the program to open it. The file has not been changed."), "{refused}");
        for flags in [json!({}), json!({ "replace": true }), json!({ "replace": true, "replace_older": true })] {
            let mut params = flags.clone();
            params["out"] = json!("later.fmap");
            let refused = save(&mut s, &fs, params).unwrap_err();
            assert!(refused.contains("“later” was made with a newer FantasyMapCraft (") && refused.contains("give another name"), "{flags}: {refused}");
        }
        assert_eq!(read(&fs, "later.fmap").unwrap(), later);
    }
    assert_eq!(Session::from_bundle(&newer::file(&mine).unwrap(), None, &BundleLimits::default()).map(drop).unwrap_err().message().english(), newer::SAYS);
}

/// An export is no map, so it goes over none: neither a map of this version nor one it cannot read.
#[test]
fn an_export_goes_over_no_map_file() {
    let fs = MemFs::new();
    let mut s = able(world_session().0, &fs);
    save(&mut s, &fs, json!({ "out": "a.fmap" })).unwrap();
    let mine = read(&fs, "a.fmap").unwrap();
    put(&fs, "later.fmap", &fantasymapcraft_testkit::newer::file(&mine).unwrap());
    put(&fs, "old.svg", b"a picture");
    let mut export = |out: &str| {
        let files = Authority::with_files(Caller::Mcp, Arc::new(Folder(fs.clone())));
        registry().invoke(&mut s, "export.svg", json!({ "out": out }), &files, &CancelToken::new(), &NoProgress).map(drop)
    };
    for map in ["a.fmap", "later.fmap"] {
        let before = read(&fs, map);
        assert!(export(map).unwrap_err().message().english().contains("is a map file"), "{map}");
        assert_eq!(read(&fs, map), before);
    }
    export("old.svg").unwrap();
    assert!(read(&fs, "old.svg").unwrap().starts_with(b"<"));
}

/// The folder of [`Folder`], in which another program puts `theirs` under the name `out` once a write has begun: after the
/// destination was looked at, and before the file is there.
struct Arriving {
    fs: MemFs,
    out: &'static str,
    theirs: Vec<u8>,
}

struct ArrivingDir {
    inner: fantasymapcraft_testkit::memfs::MemDir,
    of: Arc<Arriving>,
}

impl Files for ArrivingFiles {
    fn describe(&self) -> AuthorityKind {
        AuthorityKind::User
    }
    fn open_read(&self, req: &PathRequest) -> Result<Box<dyn Source>, IoRefusal> {
        Folder(self.0.fs.clone()).open_read(req)
    }
    fn replace_target(&self, req: &PathRequest) -> Result<ReplaceTarget, IoRefusal> {
        Ok(ReplaceTarget { dir: Box::new(ArrivingDir { inner: self.0.fs.dir("out"), of: self.0.clone() }), name: Name::new(req.as_str())? })
    }
}

struct ArrivingFiles(Arc<Arriving>);

impl DirCap for ArrivingDir {
    fn list(&self) -> Result<Vec<fantasymapcraft_base::io::Entry>, IoRefusal> {
        self.inner.list()
    }
    fn open_read(&self, name: &Name) -> Result<Box<dyn Source>, IoRefusal> {
        self.inner.open_read(name)
    }
    fn create_new(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        self.inner.create_new(name)
    }
    fn create_temporary(&self, temp: &TempName) -> Result<Box<dyn Sink>, IoRefusal> {
        put(&self.of.fs, self.of.out, &self.of.theirs);
        self.inner.create_temporary(temp)
    }
    fn admit(&self, temp: &TempName, name: &Name) -> Access {
        self.inner.admit(temp, name)
    }
    fn open_append(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        self.inner.open_append(name)
    }
    fn replace(&self, temp: &Name, name: &Name) -> Result<(), IoRefusal> {
        self.inner.replace(temp, name)
    }
    fn publish_new(&self, temp: &Name, name: &Name) -> Result<bool, IoRefusal> {
        self.inner.publish_new(temp, name)
    }
    fn exchange(&self, temp: &Name, name: &Name) -> Result<bool, IoRefusal> {
        self.inner.exchange(temp, name)
    }
    fn remove(&self, name: &Name) -> Result<(), IoRefusal> {
        self.inner.remove(name)
    }
    fn sync(&self) -> Result<(), IoRefusal> {
        self.inner.sync()
    }
}

/// A map or a picture written over a file whose rights could not be kept with it says that only its owner can open it now.
#[test]
fn a_file_that_only_its_owner_can_open_now_is_told() {
    let fs = MemFs::new();
    let (mut s, small) = (able(world_session().0, &fs), json!({ "x0": -64, "y0": -64, "x1": 64, "y1": 64 }));
    let authority = Authority::with_files(Caller::Mcp, Arc::new(Folder(fs.clone())));
    for told in [false, true] {
        for (tool, params) in [("map.save", json!({ "out": "a.fmap" })), ("export.png", json!({ "out": "a.png", "width": 64, "area": small }))] {
            let out = registry().invoke(&mut s, tool, params, &authority, &CancelToken::new(), &NoProgress).unwrap();
            assert_eq!(out.notices.iter().any(|n| n.english().contains("only you can open it now")), told, "{tool}: {:?}", out.notices);
        }
        fs.lose_rights();
    }
}

/// A map that another program puts where an export is going, while the export is drawn, stays: for every format, over a picture
/// that was there and over nothing. So does what is there and cannot be read: it is not taken for no map.
#[test]
fn a_map_that_comes_while_an_export_is_drawn_stays() {
    let look = fantasymapcraft_engine::looks::development(MapKind::Battle).unwrap();
    let mut battle = Session::with_map(new_map(MapKind::Battle, &mut Bookkeeping::default()), Some(look)).unwrap();
    let mut world = world_session().0;
    let fs = MemFs::new();
    save(&mut able(world_session().0, &fs), &fs, json!({ "out": "a.fmap" })).unwrap();
    let theirs = read(&fs, "a.fmap").unwrap();
    let small = json!({ "x0": -64, "y0": -64, "x1": 64, "y1": 64 });
    for (tool, mut params) in [
        ("export.png", json!({ "width": 64, "area": small })),
        ("export.svg", json!({ "area": small })),
        ("export.pdf", json!({ "area": small })),
        ("export.glb", json!({ "width": 64, "area": small })),
        ("export.vtt", json!({ "px_per_cell": 8 })),
    ] {
        params["out"] = json!("there");
        let s = if tool == "export.vtt" { &mut battle } else { &mut world };
        let mut export = |files: Arc<dyn Files>| {
            let files = Authority::with_files(Caller::Cli, files);
            registry().invoke(s, tool, params.clone(), &files, &CancelToken::new(), &NoProgress).map(drop).map_err(|e| e.message().english())
        };
        for picture in [None, Some(b"a picture".as_slice())] {
            let case = format!("{tool}, over a picture: {}", picture.is_some());
            let fs = MemFs::new();
            picture.iter().for_each(|bytes| put(&fs, "there", bytes));
            export(Arc::new(Folder(fs.clone()))).unwrap_or_else(|e| panic!("{case}: {e}"));

            let fs = MemFs::new();
            picture.iter().for_each(|bytes| put(&fs, "there", bytes));
            let arriving = Arriving { fs: fs.clone(), out: "there", theirs: theirs.clone() };
            let refused = export(Arc::new(ArrivingFiles(Arc::new(arriving))));
            assert!(refused.is_err(), "{case}");
            assert_eq!(read(&fs, "there").unwrap(), theirs, "{case}: {refused:?}");
            assert_eq!(fs.dir("out").list().unwrap().len(), 1, "{case}: nothing else is left there");
        }
        let fs = MemFs::new();
        put(&fs, "there", &theirs);
        fs.inject(fs.ops(), Fault::ReadFails);
        assert!(export(Arc::new(Folder(fs.clone()))).is_err() && read(&fs, "there").unwrap() == theirs, "{tool}: what cannot be read");
    }
}

/// A map made with an older version and edited: its file stays as it is until that is agreed to in so many words, and a new
/// file is asked for or written. Once written it is this version's, and saved to as any.
#[test]
fn an_older_programs_file_is_replaced_only_when_that_is_said() {
    let fs = MemFs::new();
    save(&mut able(world_session().0, &fs), &fs, json!({ "out": "a.fmap" })).unwrap();
    let older = fantasymapcraft_testkit::newer::older(&read(&fs, "a.fmap").unwrap()).unwrap();
    put(&fs, "older.fmap", &older);
    let edited = || {
        let mut s = able(Session::from_bundle(&read(&fs, "older.fmap").unwrap(), None, &BundleLimits::default()).unwrap(), &fs);
        let title = json!({ "title": "Edited here" });
        registry().invoke(&mut s, "map.set_title", title, &Authority::without_files(Caller::Cli), &CancelToken::new(), &NoProgress).unwrap();
        s
    };
    let title = |name: &str| map_in(&read(&fs, name).unwrap()).meta().title.clone();

    let mut s = edited();
    for flags in [json!({ "out": "older.fmap" }), json!({ "out": "older.fmap", "replace": true })] {
        let refused = save(&mut s, &fs, flags).unwrap_err();
        assert!(refused.contains("name a new file") && refused.contains("`replace_older`"), "both ways on: {refused}");
    }
    save(&mut s, &fs, json!({ "out": "new.fmap" })).unwrap();
    assert_eq!((read(&fs, "older.fmap").unwrap(), title("new.fmap").as_str()), (older.clone(), "Edited here"));
    save(&mut s, &fs, json!({ "out": "new.fmap" })).unwrap();

    let mut s = edited();
    assert_eq!(save(&mut s, &fs, json!({ "out": "older.fmap", "replace_older": true })).unwrap()["replaced"], true);
    assert_eq!(title("older.fmap"), "Edited here");
    save(&mut s, &fs, json!({ "out": "older.fmap" })).unwrap();
}

/// A full or failing disk while an older file is replaced leaves it whole, or the new one whole.
#[test]
fn an_older_file_is_whole_whatever_the_disk_does_while_it_is_replaced() {
    for fault in [Fault::DiskFull, Fault::PartialWrite { keep: 10 }, Fault::SyncFails, Fault::RenameFails] {
        let mut kept = 0;
        for step in 0..12 {
            let fs = MemFs::new();
            save(&mut able(world_session().0, &fs), &fs, json!({ "out": "a.fmap" })).unwrap();
            let older = fantasymapcraft_testkit::newer::older(&read(&fs, "a.fmap").unwrap()).unwrap();
            put(&fs, "a.fmap", &older);
            let mut s = able(Session::from_bundle(&older, None, &BundleLimits::default()).unwrap(), &fs);
            fs.inject(fs.ops() + step, fault.clone());
            let saved = save(&mut s, &fs, json!({ "out": "a.fmap", "replace_older": true }));
            let after = read(&fs, "a.fmap").unwrap();
            kept += u32::from(after == older);
            assert!(after == older && saved.is_err() || map_in(&after).semantic_hash() == s.map().unwrap().semantic_hash(), "{fault:?} at {step}: {saved:?}");
        }
        assert!(kept > 0, "{fault:?} never met the save");
    }
}
