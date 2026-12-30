//! Checkpoints and retirement: retirement of exactly what `HEAD` no longer needs, and a checkpoint
//! behind the acknowledged groups that keeps the whole suffix under every fault.

use fantasymapcraft_base::io::Name;
use fantasymapcraft_journal::{Group, Kind, TxId};
use fantasymapcraft_testkit::memfs::{Fault, MemDir, Outcome};

use crate::{Rng, Session, assert_opened, files_and_named, new_fs, reopen, toy};

/// A watermark inside a group (the writer checks only its range; callers must pass a group
/// end, normally `durable()`): recovery never returns half of the group it straddles. With
/// the whole group's state in the checkpoint payload, the group is the checkpoint's and the
/// groups after it replay whole — applied once, never twice, never in part.
#[test]
fn a_checkpoint_inside_a_group_never_replays_half_of_it() {
    let (_fs, dir) = new_fs();
    let mut s = Session::create(&dir);
    let kind = Kind::app(Kind::FIRST_APP).unwrap();
    let mut make = |tx: u64, payloads: &[&[u8]]| {
        let span = s.writer.submit(payloads.iter().cloned().fold(Group::new(Some(TxId::new(tx).unwrap())), |g, p| g.record(kind, p.to_vec()))).unwrap();
        s.writer.commit().unwrap();
        s.sent.push(crate::Sent { span, records: payloads.iter().map(|p| (kind, p.to_vec())).collect() });
        s.acked = s.sent.len();
        span
    };
    let span1 = make(1, &[b"a", b"b", b"c"]);
    let span2 = make(2, &[b"d", b"e"]);
    let mid = span1.first.next().unwrap();
    assert!(span1.first < mid && mid < span1.last, "the watermark sits inside the first group");

    s.writer.checkpoint(mid, &toy(&s.sent[..1])).unwrap();
    let opened = reopen(&dir).unwrap();
    assert!(opened.is_intact(), "recovery reads everything HEAD lists: {:?}", opened.recovery.stop);
    assert_eq!(opened.head.watermark, mid);
    assert_eq!(crate::untoy(&opened.checkpoint.payload), [span1], "the straddled group is the checkpoint's, whole");
    let replayed = crate::recovered(&opened.recovery);
    assert_eq!(replayed.len(), 1, "and no part of it replays");
    assert_eq!(replayed[0].span, span2, "the next group replays whole");
    assert_eq!(replayed[0].records, s.sent[1].records, "record for record");
}

/// Retirement removes the checkpoints and segments the durable `HEAD` no longer names, spare
/// segment names, old checkpoints and temporary files left by a crash, and nothing else.
#[test]
fn retirement_removes_what_head_no_longer_names_and_nothing_else() {
    let (fs, dir) = new_fs();
    let mut s = Session::create(&dir);
    let first = s.writer.head();
    let leftovers = ["seg-000777.fmj", "seg-000001-3.fmj", "cp-000005-9.fmc", "HEAD.4.fmc-tmp"];
    let foreign = Name::new("lock").unwrap();
    for name in leftovers.iter().map(|n| Name::new(n).unwrap()).chain([foreign.clone()]) {
        fs.plant("recovery", &name, b"left over");
    }
    let mut rng = Rng(8);
    s.commit(&mut rng, 2).unwrap();
    s.writer.rollover().unwrap();
    s.commit(&mut rng, 2).unwrap();
    let state = toy(s.acked());
    s.writer.checkpoint(s.writer.durable(), &state).unwrap();
    fs.reboot();

    let opened = reopen(&dir).unwrap();
    assert_opened(&opened, &s.sent, s.acked, "after the rotation");
    let (files, named) = files_and_named(&dir, &opened);
    assert_eq!(files.iter().filter(|n| **n != foreign).collect::<Vec<_>>(), named.iter().collect::<Vec<_>>(), "only what HEAD names is left");
    assert!(files.contains(&foreign), "a file that is not the journal's is kept");
    assert!(!files.contains(&first.checkpoint), "the replaced checkpoint is retired");
    assert!(!files.contains(&first.segments[0].name), "the segment the checkpoint covers is retired");
}

/// A rotation whose watermark trails the acknowledged groups: the checkpoint is taken at a group
/// boundary inside a sealed segment, with acknowledged groups after it in that segment and in
/// later ones. A fault at every step of the checkpoint, its publication and the retirement after
/// it, with either reboot model, leaves the whole suffix after the watermark recoverable; and the
/// segment that spans the watermark stays listed.
#[test]
fn a_checkpoint_behind_the_acknowledged_groups_keeps_the_whole_suffix() {
    // Groups 0-1 in the first segment, 2-3 in the second, 4 in the third; the watermark ends group 2.
    let setup = |dir: &MemDir| {
        let mut rng = Rng(31);
        let mut s = Session::create(dir);
        s.commit(&mut rng, 2).unwrap();
        s.writer.rollover().unwrap();
        s.commit(&mut rng, 1).unwrap();
        s.commit(&mut rng, 1).unwrap();
        s.writer.rollover().unwrap();
        s.commit(&mut rng, 1).unwrap();
        let watermark = s.sent[2].span.last;
        let state = toy(&s.sent[..3]);
        (s, watermark, state)
    };
    let steps = {
        let (fs, dir) = new_fs();
        let (mut s, watermark, state) = setup(&dir);
        let spanning = s.writer.head().segments[1].clone();
        let before = fs.ops();
        s.writer.checkpoint(watermark, &state).unwrap();
        let after = fs.ops() - before;
        fs.reboot();
        let opened = reopen(&dir).unwrap();
        assert_eq!(opened.head.watermark, watermark);
        assert!(opened.head.segments.iter().any(|g| g.name == spanning.name), "the segment spanning the watermark stays listed");
        assert_opened(&opened, &s.sent, s.acked, "fault-free");
        after
    };
    let faults = [Fault::Crash, Fault::SyncFails, Fault::RenameFails, Fault::DiskFull, Fault::TornWrite { keep: 9 }];
    for step in 0..steps {
        for fault in &faults {
            for outcome in [Outcome::LoseUnsynced, Outcome::Seeded(step)] {
                let case = format!("{fault:?} at checkpoint step {step}, {outcome:?}");
                let (fs, dir) = new_fs();
                let (mut s, watermark, state) = setup(&dir);
                fs.inject(fs.ops() + step, fault.clone());
                if s.writer.checkpoint(watermark, &state).is_err() && !fs.is_crashed() {
                    s.restart().unwrap_or_else(|e| panic!("{case}: the restart publishes a new epoch: {e:?}"));
                }
                fs.reboot_with(outcome);
                let opened = reopen(&dir).expect("HEAD survives");
                let got = assert_opened(&opened, &s.sent, s.acked, &case);
                assert_eq!(got.len(), s.sent.len(), "{case}: every acknowledged group after the watermark is recovered");
            }
        }
    }
}
