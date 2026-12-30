//! The in-memory file system's crash model and its faults.

use fantasymapcraft_base::io::{DirCap, IoRefusal, RefusalKind};
use fantasymapcraft_testkit::memfs::{Fault, MemDir, MemFs, Outcome, SECTOR};

use crate::{durable_file, name, names, read};

#[test]
fn synced_data_and_names_survive_a_crash_and_nothing_else_does() {
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut seg = dir.create_new(&name("seg")).unwrap();
    seg.write_all(b"synced").unwrap();
    seg.sync_data().unwrap();
    dir.sync().unwrap();
    seg.write_all(b" unsynced").unwrap();
    let mut orphan = dir.create_new(&name("orphan")).unwrap();
    orphan.write_all(b"data").unwrap();
    orphan.sync_all().unwrap(); // the content is durable, its name is not
    assert_eq!(read(&dir, "seg").unwrap(), b"synced unsynced", "readers see what was written");

    fs.reboot();
    assert_eq!(read(&dir, "seg").unwrap(), b"synced");
    assert_eq!(read(&dir, "orphan"), None, "a create without a directory sync is lost");
    assert!(seg.write_all(b"more").is_err(), "a handle from before the crash is stale");
}

#[test]
fn renames_and_removes_are_lost_without_a_directory_sync() {
    let fs = MemFs::new();
    let dir = fs.dir("d");
    for synced in [false, true] {
        durable_file(&dir, "target", b"old");
        durable_file(&dir, "temp", b"new");
        durable_file(&dir, "retired", b"x");
        dir.replace(&name("temp"), &name("target")).unwrap();
        dir.remove(&name("retired")).unwrap();
        if synced {
            dir.sync().unwrap();
        }
        fs.reboot();
        if synced {
            assert_eq!(read(&dir, "target").unwrap(), b"new");
            assert_eq!(names(&dir), ["target"]);
        } else {
            assert_eq!(read(&dir, "target").unwrap(), b"old", "an un-synced rename is undone");
            assert_eq!(names(&dir), ["retired", "target", "temp"], "an un-synced remove is undone");
            for n in ["target", "temp", "retired"] {
                dir.remove(&name(n)).unwrap();
            }
            dir.sync().unwrap();
        }
    }
}

#[test]
fn every_injected_fault_fails_its_operation() {
    type Action = fn(&MemDir) -> Result<(), IoRefusal>;
    let write: Action = |d| d.open_append(&name("f"))?.write_all(b"bytes");
    let sync_file: Action = |d| {
        let mut s = d.open_append(&name("f"))?;
        s.write_all(b"bytes")?;
        s.sync_data()
    };
    let cases: [(Fault, Action); 9] = [
        (Fault::Crash, |d| d.list().map(drop)),
        (Fault::TornWrite { keep: 2 }, write),
        (Fault::TornWriteRanges { ranges: vec![1..2, 3..4] }, write),
        (Fault::PartialWrite { keep: 2 }, write),
        (Fault::DiskFull, write),
        (Fault::DiskFull, |d| d.create_new(&name("g")).map(drop)),
        (Fault::SyncFails, sync_file),
        (Fault::SyncFails, |d| d.sync()),
        (Fault::RenameFails, |d| d.replace(&name("f"), &name("h"))),
    ];
    for (fault, action) in cases {
        let fs = MemFs::new();
        let dir = fs.dir("d");
        durable_file(&dir, "f", b"");
        fs.inject(fs.ops(), fault.clone());
        assert!(action(&dir).is_err(), "{fault:?} must surface as an error");
        assert_eq!(fs.fired().into_iter().map(|(_, f)| f).collect::<Vec<_>>(), std::slice::from_ref(&fault), "{fault:?} fired once");
        let crashes = matches!(fault, Fault::Crash | Fault::TornWrite { .. } | Fault::TornWriteRanges { .. });
        assert_eq!(fs.is_crashed(), crashes, "{fault:?}");
        assert_eq!(dir.list().is_err(), crashes, "{fault:?}: after a crash every operation fails until reboot, otherwise none");
    }
}

#[test]
fn a_partial_write_on_a_full_disk_leaves_part_of_it_and_the_file_system_up() {
    let fs = MemFs::new();
    let dir = fs.dir("d");
    durable_file(&dir, "seg", b"");
    let mut seg = dir.open_append(&name("seg")).unwrap();
    fs.inject(fs.ops(), Fault::PartialWrite { keep: 3 });
    let frame = b"frame-one";
    assert_eq!(seg.write_all(frame).err().map(|e| e.kind()), Some(RefusalKind::StorageFull));
    // A writer that carries on appends after the partial frame, where recovery would stop.
    seg.write_all(b"frame-two").unwrap();
    let live = read(&dir, "seg").unwrap();
    assert!(live.len() > b"frame-two".len() && live.len() < frame.len() + b"frame-two".len(), "a partial frame precedes the next: {live:?}");
    assert!(!live.starts_with(frame));
    // What was written of the short write is a write like another: a sync that succeeds keeps it.
    seg.sync_data().unwrap();
    fs.reboot();
    assert_eq!(read(&dir, "seg").unwrap(), live, "synced, the partial frame and the next are on the disk");
}

/// A kill test names the operation it stops at by its index, so the ones before it must go through.
#[test]
fn a_fault_waits_for_its_operation() {
    let fs = MemFs::new();
    let dir = fs.dir("d");
    durable_file(&dir, "seg", b"");
    let mut seg = dir.open_append(&name("seg")).unwrap();
    let at = fs.ops() + 2;
    fs.inject(at, Fault::DiskFull);
    seg.write_all(b"one").unwrap();
    seg.write_all(b"two").unwrap();
    assert!(seg.write_all(b"three").is_err());
    assert_eq!(fs.fired(), [(at, Fault::DiskFull)]);
    seg.write_all(b"four").unwrap();
    assert_eq!(read(&dir, "seg").unwrap(), b"onetwofour");
}

/// A crash ends the process that held a lock, so the next one takes it; what is left of the first must not let go of it.
#[test]
fn a_reboot_releases_a_lock_and_its_old_guard_leaves_the_next_holders() {
    let fs = MemFs::new();
    let dir = fs.dir("d");
    let before = dir.try_lock(&name("lock")).unwrap();
    assert_eq!(dir.try_lock(&name("lock")).err().map(|e| e.kind()), Some(RefusalKind::Locked));
    fs.reboot();
    let after = dir.try_lock(&name("lock")).unwrap();
    drop(before);
    assert_eq!(dir.try_lock(&name("lock")).err().map(|e| e.kind()), Some(RefusalKind::Locked), "still the second holder's");
    drop(after);
    assert!(dir.try_lock(&name("lock")).is_ok());
}

#[test]
fn a_torn_write_leaves_a_prefix_or_chosen_ranges_on_disk() {
    let fs = MemFs::new();
    let dir = fs.dir("d");
    durable_file(&dir, "seg", b"head");
    let mut seg = dir.open_append(&name("seg")).unwrap();
    fs.inject(fs.ops(), Fault::TornWrite { keep: 3 });
    assert!(seg.write_all(b"0123456789").is_err());
    fs.reboot();
    let after = read(&dir, "seg").unwrap();
    assert!(after.starts_with(b"head") && after.len() > 4 && after.len() < 14, "a strict prefix of the write survives: {after:?}");

    let mut seg = dir.open_append(&name("seg")).unwrap();
    let base = after.len();
    fs.inject(fs.ops(), Fault::TornWriteRanges { ranges: vec![1..2, 5..7] });
    assert!(seg.write_all(b"abcdefghij").is_err());
    fs.reboot();
    let torn = read(&dir, "seg").unwrap();
    assert_eq!(torn.get(..base), Some(after.as_slice()), "durable bytes are kept");
    let tail = torn.get(base..).unwrap();
    assert_eq!(tail, b"\0b\0\0\0fg", "the chosen bytes of the write, with holes between and before them");
}

#[test]
fn a_sync_retried_after_a_failure_does_not_save_what_the_failure_dropped() {
    let fs = MemFs::new();
    let dir = fs.dir("d");
    durable_file(&dir, "seg", b"");
    let mut seg = dir.open_append(&name("seg")).unwrap();
    seg.write_all(b"record").unwrap();
    fs.inject(fs.ops(), Fault::SyncFails);
    assert!(seg.sync_data().is_err());
    seg.sync_data().unwrap(); // reports success, like Linux after a failed fsync
    fs.reboot();
    assert_ne!(read(&dir, "seg").unwrap(), b"record");
}

#[test]
fn a_folder_sync_retried_after_a_failure_does_not_save_what_the_failure_dropped() {
    let fs = MemFs::new();
    let dir = fs.dir("d");
    durable_file(&dir, "HEAD", b"old");
    durable_file(&dir, "next", b"new");
    dir.replace(&name("next"), &name("HEAD")).unwrap();
    fs.inject(fs.ops(), Fault::SyncFails);
    assert!(dir.sync().is_err());
    dir.sync().unwrap(); // reports success
    assert_eq!(read(&dir, "HEAD").unwrap(), b"new", "readers still see the rename");
    fs.reboot();
    assert_eq!(read(&dir, "HEAD").unwrap(), b"old", "the rename the failed sync covered is lost");
}

/// The seeded outcome lets un-synced changes survive or vanish independently, but a rename stays
/// atomic: across seeds, every combination of "rename kept" and "remove kept" occurs, and the
/// renamed file is never under both names or neither.
#[test]
fn seeded_reboots_keep_or_lose_each_unsynced_change_independently() {
    let disk = |seed| {
        let fs = MemFs::new();
        let dir = fs.dir("d");
        durable_file(&dir, "seg", b"a");
        durable_file(&dir, "next", b"new");
        dir.replace(&name("next"), &name("HEAD")).unwrap();
        let mut seg = dir.open_append(&name("seg")).unwrap();
        for _ in 0..4 {
            seg.write_all(&[b'b'; 3 * SECTOR]).unwrap();
        }
        fs.reboot_with(Outcome::Seeded(seed));
        (names(&dir), read(&dir, "seg"))
    };
    assert!((0..8).all(|seed| disk(seed) == disk(seed)), "a seed that failed a kill test fails it again");

    let mut seen = std::collections::BTreeSet::new();
    let mut appended = std::collections::BTreeSet::new();
    for seed in 0..64 {
        let fs = MemFs::new();
        let dir = fs.dir("d");
        durable_file(&dir, "HEAD", b"old");
        durable_file(&dir, "next", b"new");
        durable_file(&dir, "retired", b"x");
        durable_file(&dir, "seg", b"a");
        dir.replace(&name("next"), &name("HEAD")).unwrap();
        dir.remove(&name("retired")).unwrap();
        let tail = [b'b'; 3 * SECTOR];
        dir.open_append(&name("seg")).unwrap().write_all(&tail).unwrap();
        fs.reboot_with(Outcome::Seeded(seed));

        let head = read(&dir, "HEAD").unwrap();
        let next_kept = read(&dir, "next").is_some();
        assert!(head == b"old" || head == b"new");
        assert_eq!(next_kept, head == b"old", "seed {seed}: the renamed file has exactly one name");
        seen.insert((head == b"new", read(&dir, "retired").is_none()));
        let seg = read(&dir, "seg").unwrap();
        let kept = seg.get(1..).unwrap();
        assert!(seg.starts_with(b"a") && kept.len() <= tail.len() && kept.iter().all(|b| *b == b'b' || *b == 0), "seed {seed}: {seg:?}");
        appended.insert(match kept {
            [] => "lost",
            k if k == tail => "whole",
            k if k.iter().all(|b| *b == b'b') => "prefix",
            _ => "holes",
        });
    }
    assert_eq!(seen.len(), 4, "rename and remove survive independently: {seen:?}");
    assert_eq!(appended.len(), 4, "an unsynced append is lost, kept whole, or kept in part: {appended:?}");
}
