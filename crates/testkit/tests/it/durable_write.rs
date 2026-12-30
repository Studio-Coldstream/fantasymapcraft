//! `base::io::write_durable` and `OwnedDir::sweep_temporaries` on the in-memory file system.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use fantasymapcraft_base::blake3;
use fantasymapcraft_base::io::{
    Access, DirCap, Doubt, Entry, FileId, FileStamp, Found, IoRefusal, Name, OwnedDir, RefusalKind, ReplaceTarget, Sink, Source, TempName, remove_looked_at,
    was_called, write_durable, write_durable_over, write_durable_over_with,
};
use fantasymapcraft_testkit::memfs::{Fault, MemDir, MemFs, Outcome};

use crate::{name, names, read};

/// Every kind of fault, each tried at every step of a durable write.
fn faults() -> Vec<Fault> {
    vec![
        Fault::Crash,
        Fault::TornWrite { keep: 5 },
        Fault::TornWriteRanges { ranges: vec![2..4, 9..12] },
        Fault::PartialWrite { keep: 5 },
        Fault::SyncFails,
        Fault::RenameFails,
        Fault::DiskFull,
    ]
}

/// The number of operations one `write_durable` of `HEAD` takes, after a first one.
fn steps(old: &[u8], new: &[u8]) -> u64 {
    let fs = MemFs::new();
    let dir = fs.dir("d");
    write_durable(&dir, &name("HEAD"), old).unwrap();
    let start = fs.ops();
    write_durable(&dir, &name("HEAD"), new).unwrap();
    fs.ops() - start
}

/// The durable write's contract under every fault at every one of its steps, after a crash with
/// each outcome:
///
/// - `Ok` means the new content is durable;
/// - `DurabilityUnknown` means readers saw the new content, any other error the old one;
/// - after a reboot the file holds the old or the new content, never a mix;
/// - in the recovery folder, which the app owns, the sweep removes what was left.
#[test]
fn durable_write_leaves_old_or_new_content_after_a_fault_at_any_step() {
    let (old, new) = (b"old content".as_slice(), b"the new, longer content".as_slice());
    let setup = || {
        let fs = MemFs::new();
        let dir = fs.dir("recovery");
        write_durable(&dir, &name("HEAD"), old).unwrap();
        (fs, dir)
    };
    let steps = steps(old, new);
    let faults = faults();
    let mut fired = Vec::new();
    let mut unknown = 0;
    for step in 0..steps {
        for (i, fault) in faults.iter().enumerate() {
            for outcome in [Outcome::LoseUnsynced, Outcome::Seeded(step * 31 + i as u64)] {
                let case = format!("{fault:?} at step {step}, {outcome:?}");
                let (fs, dir) = setup();
                fs.inject(fs.ops() + step, fault.clone());
                let result = write_durable(&dir, &name("HEAD"), new);
                assert!(fs.fired().is_empty() || result.is_err(), "{case}: reported as success");
                fired.extend(fs.fired().into_iter().map(|(_, f)| f));
                if !fs.is_crashed() {
                    let published = result.as_ref().map_or_else(|e| e.kind() == RefusalKind::DurabilityUnknown, |_| true);
                    assert_eq!(read(&dir, "HEAD").unwrap(), if published { new } else { old }, "{case}: {result:?}");
                }
                unknown += usize::from(result.as_ref().is_err_and(|e| e.kind() == RefusalKind::DurabilityUnknown));

                fs.reboot_with(outcome);
                let after = read(&dir, "HEAD").unwrap();
                if result.is_ok() {
                    assert_eq!(after, new, "{case}: Ok but not durable");
                } else {
                    assert!(after == old || after == new, "{case}: a mix of versions: {after:?}");
                }
                let owned = OwnedDir::new(Box::new(dir.clone()));
                owned.sweep_temporaries().unwrap();
                owned.dir().sync().unwrap();
                write_durable(&dir, &name("HEAD"), old).unwrap();
                assert_eq!(names(&dir), ["HEAD"], "{case}: the owner's sweep removed the leftovers");
            }
        }
    }
    for fault in faults {
        assert!(fired.contains(&fault), "{fault:?} never fired: the sweep does not reach it");
    }
    assert!(unknown > 0, "a failure after the replace is reported as DurabilityUnknown");
}

/// A save into a user's folder (a [`ReplaceTarget`], which offers no sweep) never touches a file it
/// did not create, even one with a reserved name, whatever fails and whatever survives the crash.
#[test]
fn a_save_never_touches_files_it_did_not_create() {
    let (old, new) = (b"old content".as_slice(), b"the new, longer content".as_slice());
    let theirs = [name("HEAD.123.fmc-tmp"), name("HEAD.0.fmc-tmp"), name("HEAD.1.fmc-tmp")];
    for step in 0..steps(old, new) {
        for (i, fault) in faults().into_iter().enumerate() {
            let fs = MemFs::new();
            let save = ReplaceTarget { dir: Box::new(fs.dir("documents")), name: name("HEAD") };
            for n in &theirs {
                fs.plant("documents", n, b"not ours");
            }
            assert_eq!(save.dir.create_new(&theirs[0]).err().map(|e| e.kind()), Some(RefusalKind::Denied), "reserved names are refused");
            save.write_durable(old).unwrap();
            fs.inject(fs.ops() + step, fault.clone());
            let _ = save.write_durable(new);
            fs.reboot_with(Outcome::Seeded(step * 7 + i as u64));
            let _ = save.write_durable(new);
            for n in &theirs {
                assert_eq!(read(save.dir.as_ref(), n.as_str()).unwrap(), b"not ours", "{fault:?} at step {step}: {n} was touched");
            }
        }
    }
}

/// A [`DirCap`] that runs a second `write_durable` of `HEAD` in the middle of the first, right after
/// the first created its temporary file.
struct Interleaved {
    inner: MemDir,
    other: &'static [u8],
    started: AtomicBool,
    other_result: OnceLock<Result<(), IoRefusal>>,
}

impl DirCap for Interleaved {
    fn list(&self) -> Result<Vec<Entry>, IoRefusal> {
        self.inner.list()
    }
    fn open_read(&self, name: &Name) -> Result<Box<dyn Source>, IoRefusal> {
        self.inner.open_read(name)
    }
    fn create_new(&self, n: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        self.inner.create_new(n)
    }
    fn create_temporary(&self, temp: &TempName) -> Result<Box<dyn Sink>, IoRefusal> {
        let sink = self.inner.create_temporary(temp)?;
        if !self.started.swap(true, Ordering::SeqCst) {
            let _ = self.other_result.set(write_durable(&self.inner, &name("HEAD"), self.other).map(drop));
        }
        Ok(sink)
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
    fn remove(&self, name: &Name) -> Result<(), IoRefusal> {
        self.inner.remove(name)
    }
    fn sync(&self) -> Result<(), IoRefusal> {
        self.inner.sync()
    }
}

#[test]
fn overlapping_durable_writes_each_publish_only_their_own_file() {
    let fs = MemFs::new();
    let dir = Interleaved { inner: fs.dir("d"), other: b"second writer", started: AtomicBool::new(false), other_result: OnceLock::new() };
    let first = b"first writer, longer content";
    write_durable(&dir, &name("HEAD"), first).unwrap();
    assert_eq!(dir.other_result.get(), Some(&Ok(())), "the overlapping write succeeded too");
    assert_eq!(read(&dir, "HEAD").unwrap(), first, "the last rename published its own content");
    fs.reboot();
    assert_eq!(read(&dir, "HEAD").unwrap(), first);
    assert_eq!(names(&dir), ["HEAD"]);
}

/// What a file system has to put a file in place with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Has {
    /// A swap and a rename to a free name.
    Swap,
    /// A step that takes a file aside and a rename to a free name, as on Windows.
    Aside,
    /// Only the rename that replaces.
    Nothing,
}

/// A [`DirCap`] in which another program puts a file at `HEAD` at one moment of a write: when its temporary file is made, or
/// right before the `at`th step to put it in place; or, `into`, writes into the file that is there. From the `shut`th step on, the
/// folder lets nothing be renamed.
struct Meddled {
    inner: MemDir,
    has: Has,
    into: bool,
    at: Option<u32>,
    shut: Option<u32>,
    /// No free name can be given to a file, as while a scanner holds it on Windows; a rename that replaces still works.
    held: bool,
    /// A file that was taken aside cannot be removed, as when a scanner has it open on Windows.
    stuck: bool,
    /// The files whose removal was asked for.
    removed: std::sync::RwLock<Vec<Name>>,
    seen: std::sync::atomic::AtomicU32,
}

const THEIRS: &[u8] = b"somebody else's";

impl Meddled {
    fn new(inner: MemDir, has: Has, at: Option<u32>) -> Meddled {
        Meddled { inner, has, into: false, at, shut: None, held: false, stuck: false, removed: Default::default(), seen: Default::default() }
    }
    fn meddle(&self) {
        if self.into {
            // Through a handle on that very file, wherever it is by now.
            let file = self.inner.open_append(&name("HEAD")).or_else(|_| self.inner.open_append(&name("HEAD (replaced)")));
            file.and_then(|mut f| f.write_all(THEIRS)).unwrap();
        } else {
            self.inner.fs().plant("d", &name("HEAD"), THEIRS);
        }
    }
    fn step(&self) -> Result<(), IoRefusal> {
        let n = self.seen.fetch_add(1, Ordering::SeqCst);
        if self.at == Some(n) {
            self.meddle();
        }
        if self.shut.is_some_and(|shut| n >= shut) { Err(IoRefusal::new(RefusalKind::Denied, "read-only folder")) } else { Ok(()) }
    }
}

impl DirCap for Meddled {
    fn list(&self) -> Result<Vec<Entry>, IoRefusal> {
        self.inner.list()
    }
    fn open_read(&self, name: &Name) -> Result<Box<dyn Source>, IoRefusal> {
        self.inner.open_read(name)
    }
    fn create_new(&self, n: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        self.step()?;
        self.inner.create_new(n)
    }
    fn create_temporary(&self, temp: &TempName) -> Result<Box<dyn Sink>, IoRefusal> {
        if self.at.is_none() {
            self.meddle();
        }
        self.inner.create_temporary(temp)
    }
    fn admit(&self, temp: &TempName, name: &Name) -> Access {
        self.inner.admit(temp, name)
    }
    fn open_append(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        self.inner.open_append(name)
    }
    fn replace(&self, temp: &Name, name: &Name) -> Result<(), IoRefusal> {
        self.step()?;
        self.inner.replace(temp, name)
    }
    fn publish_new(&self, temp: &Name, name: &Name) -> Result<bool, IoRefusal> {
        self.step()?;
        if self.held {
            return Err(IoRefusal::new(RefusalKind::Denied, "a scanner has it open"));
        }
        if self.has == Has::Nothing { Ok(false) } else { self.inner.publish_new(temp, name) }
    }
    fn move_new(&self, from: &Name, to: &Name) -> Result<bool, IoRefusal> {
        self.step()?;
        if self.has == Has::Nothing { Ok(false) } else { self.inner.move_new(from, to) }
    }
    fn exchange(&self, temp: &Name, name: &Name) -> Result<bool, IoRefusal> {
        self.step()?;
        if self.has == Has::Swap { self.inner.exchange(temp, name) } else { Ok(false) }
    }
    fn take_aside(&self, name: &Name, aside: &Name) -> Result<bool, IoRefusal> {
        self.step()?;
        if self.has == Has::Aside { self.inner.take_aside(name, aside) } else { Ok(false) }
    }
    fn mark(&self, name: &Name) -> Result<Option<(FileId, FileStamp)>, IoRefusal> {
        self.step()?;
        self.inner.mark(name)
    }
    fn remove(&self, name: &Name) -> Result<(), IoRefusal> {
        self.removed.write().unwrap().push(name.clone());
        if self.stuck && was_called(name).is_some() {
            return Err(IoRefusal::new(RefusalKind::Denied, "another program has it open"));
        }
        self.inner.remove(name)
    }
    fn sync(&self) -> Result<(), IoRefusal> {
        self.inner.sync()
    }
}

/// A file that others may write too is written over only while it is what was looked at, and a new name only taken while it is
/// free, whenever somebody else's file gets there; where two write at once, no file of the other's is lost. So it is where files are
/// swapped, and where the old one is taken aside. A file system with neither has one moment of which that is not so, right before
/// the rename.
#[test]
fn a_write_over_a_shared_file_replaces_only_what_was_looked_at() {
    let (old, new) = (b"old content".as_slice(), b"the new, longer content".as_slice());
    let (mut lost, mut aside) = (Vec::new(), 0);
    for has in [Has::Swap, Has::Aside, Has::Nothing] {
        for over in [false, true] {
            let found = if over { Found::File(blake3::hash(old)) } else { Found::Nothing };
            for at in std::iter::once(None).chain((0..8).map(Some)) {
                let case = format!("{has:?}, over a file: {over}, meddled at {at:?}");
                let fs = MemFs::new();
                let dir = Meddled::new(fs.dir("d"), has, at);
                if over {
                    write_durable(&dir.inner, &name("HEAD"), old).unwrap();
                }
                let result = write_durable_over(&dir, &name("HEAD"), found, new);
                let met = at.is_none_or(|at| dir.seen.load(Ordering::SeqCst) > at);
                let head = read(&dir, "HEAD");
                match result {
                    Ok(_) if met => lost.push((has, over, at)),
                    Ok(_) => assert_eq!((head.as_deref(), names(&dir)), (Some(new), vec!["HEAD".to_owned()]), "{case}"),
                    // It came while the old one was aside: that stays there.
                    Err(e) if e.kind() == RefusalKind::InDoubt => {
                        let Some(Doubt::Others { kept, sure: true }) = e.doubt() else { panic!("{case}: {e}") };
                        aside += 1;
                        assert_eq!((head.as_deref(), read(&dir, kept.as_str()).as_deref()), (Some(THEIRS), Some(old)), "{case}");
                        assert!(has == Has::Aside && names(&dir).len() == 2, "{case}: {:?}", names(&dir));
                    }
                    Err(e) => {
                        assert_eq!(e.kind(), if over { RefusalKind::Changed } else { RefusalKind::AlreadyExists }, "{case}");
                        assert_eq!((head.as_deref(), names(&dir)), (Some(THEIRS), vec!["HEAD".to_owned()]), "{case}");
                    }
                }
            }
        }
    }
    assert!(aside > 0, "one came while no file had the name");
    // The moment the module says is left, right before the rename that replaces, and no other: a new name that has to be claimed has it too.
    assert_eq!(lost, [(Has::Nothing, false, Some(3)), (Has::Nothing, true, Some(4))]);
    // Once more while what was not looked at is put back: both their files stay.
    let fs = MemFs::new();
    let dir = Meddled::new(fs.dir("d"), Has::Swap, Some(1));
    write_durable(&dir.inner, &name("HEAD"), b"not looked at").unwrap();
    let refused = write_durable_over(&dir, &name("HEAD"), Found::File(blake3::hash(old)), new).unwrap_err();
    let kept: Vec<Vec<u8>> = names(&dir).iter().map(|n| read(&dir, n).unwrap()).collect();
    assert!(kept.len() == 2 && kept.contains(&THEIRS.to_vec()) && kept.contains(&b"not looked at".to_vec()), "{refused}");
    let Some(Doubt::Others { kept: beside, sure: true }) = refused.doubt() else { panic!("{refused}: {:?}", refused.doubt()) };
    assert_eq!(read(&dir, beside.as_str()).as_deref(), Some(THEIRS), "{refused}");
    // A file taken away is not what was looked at either.
    let empty = MemFs::new().dir("d");
    assert_eq!(write_durable_over(&empty, &name("HEAD"), Found::File(blake3::hash(old)), new).unwrap_err().kind(), RefusalKind::Changed);
    assert!(names(&empty).is_empty());
}

/// A file is removed only while it is what was looked at: somebody else's that comes at any moment is there afterwards, under its
/// name or beside it, which is told.
#[test]
fn a_file_that_comes_while_another_is_removed_stays() {
    let old = b"old content".as_slice();
    for has in [Has::Swap, Has::Aside] {
        for at in [None, Some(0), Some(1)] {
            let dir = Meddled::new(MemFs::new().dir("d"), has, at);
            write_durable(&dir.inner, &name("HEAD"), old).unwrap();
            if at.is_none() {
                dir.meddle();
            }
            let result = remove_looked_at(&dir, &name("HEAD"), blake3::hash(old));
            let met = at.is_none_or(|at| dir.seen.load(Ordering::SeqCst) > at);
            assert_eq!(result.is_err(), met, "{has:?} at {at:?}: {result:?}");
            assert_eq!(names(&dir).iter().any(|n| read(&dir, n).as_deref() == Some(THEIRS)), met, "{has:?} at {at:?}: {:?}", names(&dir));
            assert_eq!(names(&dir).len(), usize::from(met), "{has:?} at {at:?}");
        }
        // One comes while another's is given its name back: both stay.
        let dir = Meddled::new(MemFs::new().dir("d"), has, Some(1));
        write_durable(&dir.inner, &name("HEAD"), b"not looked at").unwrap();
        let refused = remove_looked_at(&dir, &name("HEAD"), blake3::hash(old)).unwrap_err();
        let Some(Doubt::Others { kept, sure: true }) = refused.doubt() else { panic!("{refused}") };
        assert_eq!((read(&dir, "HEAD").as_deref(), read(&dir, kept.as_str()).as_deref()), (Some(THEIRS), Some(b"not looked at".as_slice())));
    }
    let gone = remove_looked_at(&MemFs::new().dir("d"), &name("HEAD"), blake3::hash(old)).unwrap_err();
    assert_eq!(gone.kind(), RefusalKind::NotFound);
}

/// A removal that cannot be done, or not safely, leaves the file under its name, or says where it is; one cut short by a crash leaves
/// it under its name or under one that tells it, or has removed it.
#[test]
fn a_removal_that_fails_leaves_the_file_where_it_is_found() {
    let old = b"old content".as_slice();
    let looked = blake3::hash(old);
    let with = |dir: Meddled| {
        write_durable(&dir.inner, &name("HEAD"), old).unwrap();
        dir
    };
    // No step that takes it aside, no free name to take it to, and a file that cannot be deleted.
    let none = with(Meddled::new(MemFs::new().dir("d"), Has::Nothing, None));
    let full = with(Meddled::new(MemFs::new().dir("d"), Has::Aside, None));
    for n in std::iter::once(String::new()).chain((2..200).map(|n| n.to_string())) {
        full.inner.fs().plant("d", &name(&format!("HEAD.removed{n}")), THEIRS);
    }
    let stuck = with(Meddled { stuck: true, ..Meddled::new(MemFs::new().dir("d"), Has::Aside, None) });
    for dir in [&none, &full, &stuck] {
        let before = names(dir);
        assert_eq!(remove_looked_at(dir, &name("HEAD"), looked).unwrap_err().kind(), RefusalKind::Denied);
        assert_eq!((read(dir, "HEAD").as_deref(), names(dir)), (Some(old), before));
    }
    // Its name taken before it could have it back.
    let dir = with(Meddled { stuck: true, ..Meddled::new(MemFs::new().dir("d"), Has::Aside, Some(1)) });
    let refused = remove_looked_at(&dir, &name("HEAD"), looked).unwrap_err();
    let Some(Doubt::Others { kept, .. }) = refused.doubt() else { panic!("{refused}") };
    assert_eq!((read(&dir, "HEAD").as_deref(), read(&dir, kept.as_str()).as_deref()), (Some(THEIRS), Some(old)));
    assert_eq!(was_called(kept), Some(name("HEAD")));

    // How many steps it takes, the removal itself the last but one.
    let steps = {
        let fs = MemFs::new();
        let dir = fs.dir("d");
        write_durable(&dir, &name("HEAD"), old).unwrap();
        let before = fs.ops();
        assert!(remove_looked_at(&dir, &name("HEAD"), looked).unwrap());
        fs.ops() - before
    };
    let mut aside = 0;
    for step in 0..steps {
        for outcome in (0..6).map(Outcome::Seeded).chain([Outcome::LoseUnsynced]) {
            let fs = MemFs::new();
            let dir = fs.dir("d");
            write_durable(&dir, &name("HEAD"), old).unwrap();
            fs.inject(fs.ops() + step, Fault::Crash);
            assert!(!matches!(remove_looked_at(&dir, &name("HEAD"), looked), Ok(true)), "cut short at {step}");
            fs.reboot_with(outcome);
            let left = names(&dir);
            match left.as_slice() {
                [] => assert!(step + 1 == steps, "lost at step {step} of {steps}, {outcome:?}"),
                [one] => {
                    aside += usize::from(one != "HEAD");
                    assert!(one == "HEAD" || was_called(&name(one)) == Some(name("HEAD")), "{one}");
                    assert_eq!(read(&dir, one).as_deref(), Some(old));
                }
                more => panic!("{more:?}"),
            }
        }
    }
    assert!(aside > 0, "a crash met it aside");
}

/// What another program writes into the very file that is replaced is never lost, at whatever moment, where files are swapped or
/// taken aside: the write is refused, or the file is kept beside the new one, which is told.
#[test]
fn what_is_written_into_a_file_while_it_is_replaced_is_kept() {
    let (old, new) = (b"old content".as_slice(), b"the new, longer content".as_slice());
    let theirs = [old, THEIRS].concat();
    for has in [Has::Swap, Has::Aside] {
        let mut beside = 0;
        for at in 0..8 {
            let dir = Meddled { into: true, ..Meddled::new(MemFs::new().dir("d"), has, Some(at)) };
            write_durable(&dir.inner, &name("HEAD"), old).unwrap();
            let result = write_durable_over(&dir, &name("HEAD"), Found::File(blake3::hash(old)), new);
            if dir.seen.load(Ordering::SeqCst) <= at {
                result.unwrap();
                assert_eq!((read(&dir, "HEAD").as_deref(), names(&dir).len()), (Some(new), 1), "{has:?} at {at}");
                continue;
            }
            let refused = result.unwrap_err();
            match refused.doubt() {
                None => assert_eq!((read(&dir, "HEAD").unwrap(), names(&dir).len()), (theirs.clone(), 1), "{has:?} at {at}: {refused}"),
                Some(Doubt::NotPutBack { kept, sure: true }) => {
                    beside += 1;
                    assert_eq!((read(&dir, "HEAD").as_deref(), read(&dir, kept.as_str()).unwrap()), (Some(new), theirs.clone()), "{has:?} at {at}");
                    assert_eq!((kept.as_str(), names(&dir).len()), ("HEAD (kept)", 2), "{has:?} at {at}");
                }
                other => panic!("{has:?} at {at}: {other:?}"),
            }
        }
        assert_eq!(beside > 0, has == Has::Aside, "{has:?}");
    }
}

/// Where the old file is taken aside and nothing can be renamed any more after that, it is told where it is, with no file under the name; and
/// one that can go back goes back.
#[test]
fn a_file_taken_aside_goes_back_or_is_told_where_it_is() {
    let (old, new) = (b"old content".as_slice(), b"the new, longer content".as_slice());
    let mut told = 0;
    for shut in 0..8 {
        let dir = Meddled { shut: Some(shut), ..Meddled::new(MemFs::new().dir("d"), Has::Aside, Some(u32::MAX)) };
        write_durable(&dir.inner, &name("HEAD"), old).unwrap();
        let result = write_durable_over(&dir, &name("HEAD"), Found::File(blake3::hash(old)), new);
        match result.as_ref().map_err(|e| e.doubt()) {
            Ok(_) => assert_eq!(read(&dir, "HEAD").as_deref(), Some(new), "shut at {shut}"),
            Err(None) => assert_eq!((read(&dir, "HEAD").as_deref(), names(&dir).len()), (Some(old), 1), "shut at {shut}: {result:?}"),
            Err(Some(Doubt::Nothing { kept, .. })) => {
                told += 1;
                assert_eq!((read(&dir, "HEAD"), read(&dir, kept.as_str()).as_deref()), (None, Some(old)), "shut at {shut}");
            }
            Err(Some(other)) => panic!("shut at {shut}: {other:?}"),
        }
    }
    assert!(told > 0, "some of the steps are those in which it is aside");
}

/// While the old file is aside and nothing can be given a free name, whatever another program puts under the name at any moment stays, and
/// the old one is where the refusal says. The next save, over what is there then, writes over neither.
#[test]
fn a_file_that_comes_while_the_old_one_cannot_go_back_stays() {
    let (old, new) = (b"old content".as_slice(), b"the new, longer content".as_slice());
    let mut told = 0;
    for at in 3..9 {
        let mut dir = Meddled { held: true, ..Meddled::new(MemFs::new().dir("d"), Has::Aside, Some(at)) };
        write_durable(&dir.inner, &name("HEAD"), old).unwrap();
        let refused = write_durable_over(&dir, &name("HEAD"), Found::File(blake3::hash(old)), new).unwrap_err();
        let came = dir.seen.load(Ordering::SeqCst) > at;
        assert_eq!(read(&dir, "HEAD").as_deref(), came.then_some(THEIRS), "at {at}: {refused}");
        if let Some(Doubt::Nothing { kept, .. } | Doubt::Others { kept, .. }) = refused.doubt() {
            told += 1;
            assert_eq!(read(&dir, kept.as_str()).as_deref(), Some(old), "at {at}: {refused}");
        } else {
            assert!(came, "at {at}: another took its place, or it is told where it is: {refused}");
        }
        let before = names(&dir).len();
        (dir.held, dir.at) = (false, Some(u32::MAX));
        write_durable_over(&dir, &name("HEAD"), if came { Found::File(blake3::hash(THEIRS)) } else { Found::Nothing }, new).unwrap();
        assert_eq!((read(&dir, "HEAD").as_deref(), names(&dir).len()), (Some(new), before + usize::from(!came)), "at {at}");
    }
    assert!(told > 0);
}

/// [`write_durable_over`]'s contract under every fault at every one of its steps, after a crash with each outcome: under the
/// name is what was there or the whole new file, never a part of one or an empty one, and `Ok` means that it is durable. Where the old
/// file is taken aside, a crash may leave none under the name: then the old one is beside it, whole.
#[test]
fn a_write_over_a_shared_file_leaves_the_old_or_the_new_after_a_fault_at_any_step() {
    let (old, new) = (b"old content".as_slice(), b"the new, longer content".as_slice());
    let (mut fired, mut cut_short, mut aside) = (Vec::new(), 0, 0);
    for (has, over) in [(Has::Swap, false), (Has::Swap, true), (Has::Aside, true), (Has::Nothing, false), (Has::Nothing, true)] {
        let found = if over { Found::File(blake3::hash(old)) } else { Found::Nothing };
        let before = over.then(|| old.to_vec());
        for step in 0..24 {
            for (i, fault) in faults().into_iter().enumerate() {
                for outcome in [Outcome::LoseUnsynced, Outcome::Seeded(step * 31 + i as u64)] {
                    let case = format!("{fault:?} at step {step}, {outcome:?}, {has:?}, over a file: {over}");
                    let fs = MemFs::new();
                    let dir = Meddled::new(fs.dir("d"), has, Some(u32::MAX));
                    if over {
                        write_durable(&dir, &name("HEAD"), old).unwrap();
                    }
                    fs.inject(fs.ops() + step, fault.clone());
                    let result = write_durable_over(&dir, &name("HEAD"), found, new);
                    fired.extend(fs.fired().into_iter().map(|(_, f)| f));
                    // An empty file is what a claimed name leaves: a write that fails says so.
                    let claimed = (has, over) == (Has::Nothing, false);
                    if !fs.is_crashed()
                        && !fs.fired().is_empty()
                        && let Err(e) = &result
                    {
                        let empty = read(&dir, "HEAD").is_some_and(|left| left.is_empty());
                        assert_eq!(empty, e.detail().contains("an empty file is left as HEAD"), "{case}: {e}");
                    }
                    fs.reboot_with(outcome);
                    let after = read(&dir, "HEAD").filter(|after| {
                        let empty = after.is_empty();
                        cut_short += usize::from(empty);
                        assert!(!empty || claimed, "{case}: an empty file");
                        !empty
                    });
                    if result.is_ok() {
                        assert_eq!(after.as_deref(), Some(new), "{case}");
                    } else if (has, over, &after) == (Has::Aside, true, &None) {
                        aside += 1;
                        assert_eq!(read(&dir, "HEAD (replaced)").as_deref(), Some(old), "{case}");
                    } else {
                        assert!(after == before || after.as_deref() == Some(new), "{case}: {after:?}");
                    }
                }
            }
        }
    }
    for fault in faults() {
        assert!(fired.contains(&fault), "{fault:?} never fired");
    }
    assert!(cut_short > 0, "a crash met a claimed name");
    assert!(aside > 0, "a crash met the old file aside");
}

/// A claimed name whose write fails is left as it is, empty, and not removed: what is there by then may be another program's.
#[test]
fn a_claimed_name_is_not_removed_when_the_write_over_it_fails() {
    // The steps: the exclusive rename there is not, the claim, a look at it, the rename.
    let dir = Meddled { shut: Some(3), ..Meddled::new(MemFs::new().dir("d"), Has::Nothing, Some(u32::MAX)) };
    let refused = write_durable_over(&dir, &name("HEAD"), Found::Nothing, b"new").unwrap_err();
    assert!(refused.kind() == RefusalKind::Denied && refused.detail().contains("an empty file is left as HEAD"), "{refused}");
    assert_eq!((read(&dir, "HEAD"), names(&dir)), (Some(Vec::new()), vec!["HEAD".to_owned()]));
    assert!(!dir.removed.read().unwrap().contains(&name("HEAD")), "nobody can tell whose it is when it goes");
}

/// Content streamed as it is worked out ([`write_durable_over_with`], an export's) is held to the same: another program's file that
/// comes while it is written stays, over a file or over none, on a file system that swaps files and on one that does not; an
/// error of what makes the content is told as itself and leaves what was there.
#[test]
fn a_file_that_comes_while_content_is_streamed_over_a_shared_file_stays() {
    let old = b"old content".as_slice();
    for (over, has) in [Has::Swap, Has::Aside, Has::Nothing].into_iter().flat_map(|has| [(false, has), (true, has)]) {
        let case = format!("over a file: {over}, {has:?}");
        let found = if over { Found::File(blake3::hash(old)) } else { Found::Nothing };
        let start = || {
            let fs = MemFs::new();
            if over {
                fs.plant("d", &name("HEAD"), old);
            }
            // Meddled with by this test alone.
            let dir = Meddled::new(fs.dir("d"), has, Some(u32::MAX));
            (fs, dir)
        };
        let (fs, dir) = start();
        let refused = write_durable_over_with(&dir, &name("HEAD"), found, |sink| {
            sink.write_all(b"the new, ")?;
            fs.plant("d", &name("HEAD"), THEIRS);
            sink.write_all(b"longer content")
        });
        let kind = refused.map_err(|e: IoRefusal| e.kind()).unwrap_err();
        assert!(matches!(kind, RefusalKind::Changed | RefusalKind::AlreadyExists), "{case}: {kind:?}");
        assert_eq!((read(&dir, "HEAD").unwrap().as_slice(), names(&dir)), (THEIRS, vec!["HEAD".to_owned()]), "{case}");

        let (_, dir) = start();
        let failed = write_durable_over_with(&dir, &name("HEAD"), found, |sink| {
            sink.write_all(b"half")?;
            Err(IoRefusal::new(RefusalKind::Denied, "the maker's own"))
        });
        assert_eq!(failed.map_err(|e: IoRefusal| e.kind()), Err(RefusalKind::Denied), "{case}");
        assert_eq!((read(&dir, "HEAD"), names(&dir).len()), (over.then(|| old.to_vec()), usize::from(over)), "{case}");

        let (_, dir) = start();
        write_durable_over_with(&dir, &name("HEAD"), found, |sink| sink.write_all(b"new")).unwrap_or_else(|e: IoRefusal| panic!("{case}: {e}"));
        assert_eq!((read(&dir, "HEAD").unwrap().as_slice(), names(&dir).len()), (b"new".as_slice(), 1), "{case}");
    }
}

/// Another program's file, which came there after the destination was looked at, is swapped back before the refusal says that it
/// is as it was, and that then holds after a crash too, whatever fails on the way. Where it cannot be swapped back, or that is
/// not sure, the refusal says so and where that file is; it is never lost, after a crash either.
#[test]
fn a_file_that_cannot_be_swapped_back_is_told_and_kept() {
    let new = b"the new, longer content".as_slice();
    let looked_at = Found::File(blake3::hash(b"old content"));
    let (mut as_it_was, mut not_back, mut unsure, mut unknown) = (0, 0, 0, 0);
    for step in 0..24 {
        for (i, fault) in faults().into_iter().chain([Fault::ReadFails]).enumerate() {
            for outcome in [Outcome::LoseUnsynced, Outcome::Seeded(step * 31 + i as u64), Outcome::Seeded(step * 37 + 1009 + i as u64)] {
                let case = format!("{fault:?} at step {step}, {outcome:?}");
                let fs = MemFs::new();
                let dir = fs.dir("d");
                fs.plant("d", &name("HEAD"), THEIRS);
                fs.inject(fs.ops() + step, fault.clone());
                let refused = write_durable_over(&dir, &name("HEAD"), looked_at, new).unwrap_err();
                let holds = |n: &str| read(&dir, n).unwrap_or_default();
                // Not where the fault still waits: it would meet these reads.
                if !fs.fired().is_empty() && !fs.is_crashed() {
                    match refused.doubt() {
                        None => assert_eq!(holds("HEAD"), THEIRS, "{case}: {refused}"),
                        Some(Doubt::NotPutBack { kept, .. }) => assert_eq!((holds("HEAD"), holds(kept.as_str())), (new.to_vec(), THEIRS.to_vec()), "{case}"),
                        Some(Doubt::PutBackUnsure { .. }) => assert_eq!(holds("HEAD"), THEIRS, "{case}"),
                        // Our own new file is never told as somebody else's.
                        Some(Doubt::Unknown { kept, .. }) => {
                            unknown += 1;
                            assert_eq!((holds("HEAD"), holds(kept.as_str())), (THEIRS.to_vec(), new.to_vec()), "{case}");
                        }
                        Some(other) => panic!("{case}: {other:?}"),
                    }
                }
                fs.reboot_with(outcome);
                let head = holds("HEAD");
                assert!(head == THEIRS || head == new, "{case}: {head:?}");
                assert!(names(&dir).iter().any(|n| holds(n) == THEIRS), "{case}: lost, {:?}", names(&dir));
                match (refused.kind(), refused.doubt()) {
                    (RefusalKind::Changed, _) => {
                        as_it_was += 1;
                        assert_eq!(head, THEIRS, "{case}: told as left as it was");
                    }
                    (_, Some(Doubt::NotPutBack { kept, sure: true })) => {
                        not_back += 1;
                        assert!(kept.as_str() == "HEAD (kept)" && holds(kept.as_str()) == THEIRS, "{case}: {kept}");
                    }
                    (_, Some(Doubt::PutBackUnsure { kept })) => {
                        unsure += 1;
                        assert!(head == THEIRS || holds(kept.as_str()) == THEIRS, "{case}");
                    }
                    _ => {}
                }
            }
        }
    }
    assert!(as_it_was > 0 && not_back > 0 && unsure > 0 && unknown > 0, "{as_it_was}, {not_back}, {unsure}, {unknown}");

    // A folder that is read-only by then: it stays under the name it has.
    let fs = MemFs::new();
    let dir = Meddled { shut: Some(1), ..Meddled::new(fs.dir("d"), Has::Swap, None) };
    let refused = write_durable_over(&dir, &name("HEAD"), looked_at, new).unwrap_err();
    let Some(Doubt::NotPutBack { kept, .. }) = refused.doubt() else { panic!("{refused}") };
    assert_eq!((read(&dir, "HEAD").unwrap().as_slice(), read(&dir, kept.as_str()).unwrap().as_slice()), (new, THEIRS));
}
