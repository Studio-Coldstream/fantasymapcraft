//! The hostile-input sweep of recovery: a segment, `HEAD` and a checkpoint, each cut at every
//! length and damaged in many ways.

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_base::io::{DirCap, Name};
use fantasymapcraft_journal::{JournalError, Position, SegmentRef, Seq, open};

use crate::toy::Toy;
use crate::{Rng, Session, new_fs, owned, recover_from, recovered, reopen, toy};

/// Recovery of a damaged segment never panics or hangs, and returns only a prefix of the groups
/// the segment held, whole: damage is never taken for a record, and nothing after it is read.
#[test]
fn recovery_of_a_damaged_segment_returns_a_prefix_of_its_groups() {
    let (_fs, dir) = new_fs();
    let mut rng = Rng(5);
    let mut s = Session::create(&dir);
    for _ in 0..4 {
        s.commit_some(&mut rng, 3).unwrap();
    }
    let segment = s.writer.segment();
    let mut seed = Vec::new();
    dir.open_read(&segment.name).unwrap().read_to_end(&mut seed).unwrap();
    let whole = recovered(&recover_from(&dir, std::slice::from_ref(&segment), Position::ORIGIN));
    assert_eq!(whole, s.sent, "the undamaged seed recovers every group");

    hammer(&HammerConfig::new("journal segment", 2000), &seed, move |bytes| {
        let (fs, dir) = new_fs();
        let name = Name::new("seg-hostile.fmj").unwrap();
        fs.plant("recovery", &name, bytes);
        let recovery = recover_from(&dir, &[SegmentRef { name, first: Seq::ZERO.next().unwrap(), last: None }], Position::ORIGIN);
        let got = recovered(&recovery);
        assert!(got.len() <= whole.len() && got == whole[..got.len()], "only a prefix of the groups, whole");
    });
}

/// Opening a folder whose `HEAD` or checkpoint is damaged never panics or hangs: it reads the map
/// `HEAD` describes, whole, or refuses it as damaged; damage is never taken for a `HEAD`.
#[test]
fn opening_a_folder_with_a_damaged_head_or_checkpoint_reads_it_whole_or_refuses_it() {
    let (_fs, dir) = new_fs();
    let mut rng = Rng(6);
    let mut s = Session::create(&dir);
    s.commit_some(&mut rng, 3).unwrap();
    let acked = s.sent.clone();
    s.writer.checkpoint(s.writer.durable(), &toy(&acked)).unwrap();
    s.commit_some(&mut rng, 3).unwrap();
    let whole = reopen(&dir).unwrap();
    let files = [Name::new("HEAD").unwrap(), whole.head.checkpoint.clone()];
    for file in files {
        let mut seed = Vec::new();
        dir.open_read(&file).unwrap().read_to_end(&mut seed).unwrap();
        let (base, whole) = (dir.clone(), whole.clone());
        hammer(&HammerConfig::new("journal HEAD and checkpoint", 1000), &seed, move |bytes| {
            let (fs, dir) = new_fs();
            for entry in base.list().unwrap() {
                let mut content = Vec::new();
                base.open_read(&entry.name).unwrap().read_to_end(&mut content).unwrap();
                fs.plant("recovery", &entry.name, if entry.name == file { bytes } else { &content });
            }
            match open(&owned(&dir)) {
                Ok(Some(opened)) => assert_eq!(opened, whole, "a HEAD and checkpoint that read are the ones written"),
                Ok(None) => panic!("HEAD is there"),
                Err(e) => assert!(matches!(e, JournalError::Damaged { .. }), "{e:?}"),
            }
        });
    }
}

/// The books under the same sweep: a segment of ledger entries, seals and tombstones, damaged,
/// recovers a prefix of its groups, whole; a checkpoint carrying a ledger and unfinished inputs,
/// damaged, opens as written or is refused as damaged.
#[test]
fn damaged_books_are_read_whole_or_refused() {
    let (_fs, dir) = new_fs();
    let mut rng = Rng(8);
    let mut toy = Toy::create(dir.clone()).unwrap();
    for _ in 0..6 {
        toy.step(&mut rng).unwrap();
    }
    toy.checkpoint().unwrap();
    for _ in 0..6 {
        toy.step(&mut rng).unwrap();
    }
    let whole = reopen(&dir).unwrap();
    assert!(!whole.books.ledger().is_empty(), "the seed has ledger entries");

    let segment = toy.writer.segment();
    let mut seed = Vec::new();
    dir.open_read(&segment.name).unwrap().read_to_end(&mut seed).unwrap();
    let from = Position { seq: Seq::new(segment.first.get() - 1), tx_floor: None };
    let groups = recover_from(&dir, std::slice::from_ref(&segment), from).groups;
    assert!(groups.iter().any(|g| g.records[0].kind.is_reserved()), "the segment holds the books' records");
    hammer(&HammerConfig::new("journal segment with books", 2000), &seed, move |bytes| {
        let (fs, dir) = new_fs();
        let name = Name::new("seg-hostile.fmj").unwrap();
        fs.plant("recovery", &name, bytes);
        let got = recover_from(&dir, &[SegmentRef { name, first: segment.first, last: None }], from).groups;
        assert!(got.len() <= groups.len() && got == groups[..got.len()], "only a prefix of the groups, whole");
    });

    let mut seed = Vec::new();
    dir.open_read(&whole.head.checkpoint).unwrap().read_to_end(&mut seed).unwrap();
    let base = dir.clone();
    hammer(&HammerConfig::new("journal checkpoint with books", 1000), &seed, move |bytes| {
        let (fs, dir) = new_fs();
        for entry in base.list().unwrap() {
            let mut content = Vec::new();
            base.open_read(&entry.name).unwrap().read_to_end(&mut content).unwrap();
            fs.plant("recovery", &entry.name, if entry.name == whole.head.checkpoint { bytes } else { &content });
        }
        match open(&owned(&dir)) {
            Ok(Some(opened)) => assert_eq!(opened, whole, "a checkpoint that reads is the one written"),
            Ok(None) => panic!("HEAD is there"),
            Err(e) => assert!(matches!(e, JournalError::Damaged { .. }), "{e:?}"),
        }
    });
}
