//! Appends read back through recovery, across sessions, and recovery never reading past damage.

use fantasymapcraft_base::io::{DirCap, Name};
use fantasymapcraft_journal::{Position, SegmentRef, Stop};

use crate::{Rng, Session, assert_prefix, new_fs, recover_from, recovered};

#[test]
fn appended_groups_come_back_whole_and_in_order_across_sessions() {
    let (fs, dir) = new_fs();
    let mut rng = Rng(1);
    let mut one = Session::create(&dir);
    for n in 1..=4 {
        one.commit(&mut rng, n).unwrap();
    }
    let seg_one = one.writer.segment();
    let first = recover_from(&dir, std::slice::from_ref(&seg_one), Position::ORIGIN);
    assert_eq!(first.stop, Stop::End);
    assert_prefix(&first, &one.sent, one.sent.len(), "first session");
    assert_eq!(recovered(&first).len(), one.sent.len(), "every group is recovered");

    // A restart: the next session continues the sequence in a new segment, and its admission
    // counter continues above every recovered transaction.
    fs.reboot();
    let (mut two, _) = Session::resume(&dir);
    two.commit(&mut rng, 3).unwrap();
    assert!(two.sent.iter().filter_map(|s| s.span.tx).all(|t| Some(t) > first.tx_floor()), "TxIds never rewind across sessions");
    let segments = two.writer.head().segments;
    assert_eq!((segments[0].first, segments[0].last), (seg_one.first, Some(first.last())), "the first segment is sealed where it ended");
    assert_ne!(segments[0].name, seg_one.name, "as a durable copy, not the file the last session wrote");
    let both = recover_from(&dir, &segments, Position::ORIGIN);
    let all: Vec<_> = one.sent.iter().chain(&two.sent).cloned().collect();
    assert_eq!(both.stop, Stop::End);
    assert_prefix(&both, &all, all.len(), "two sessions");

    // From a watermark (a checkpoint's), only the groups after it.
    let watermark = one.sent[2].span.last;
    let after = recover_from(&dir, &segments, Position { seq: watermark, tx_floor: None });
    assert!(recovered(&after).iter().all(|s| s.span.first > watermark));
    assert_eq!(recovered(&after), all[3..], "the groups after the watermark");
}

/// A damaged record in the middle of a segment ends recovery there, though whole records follow
/// it: replay never continues past a gap.
#[test]
fn recovery_stops_at_damage_and_never_reads_past_it() {
    let (fs, dir) = new_fs();
    let mut rng = Rng(2);
    let mut s = Session::create(&dir);
    let mut ends = Vec::new();
    for _ in 0..3 {
        s.commit(&mut rng, 1).unwrap();
        ends.push(s.writer.segment_len() as usize);
    }
    let seg = s.writer.segment();
    let mut bytes = Vec::new();
    dir.open_read(&seg.name).unwrap().read_to_end(&mut bytes).unwrap();
    // Flip one byte inside the second group's frames; the third stays whole.
    bytes[(ends[0] + ends[1]) / 2] ^= 0x10;
    let damaged_name = Name::new("seg-damaged.fmj").unwrap();
    fs.plant("recovery", &damaged_name, &bytes);
    let damaged = recover_from(&dir, &[SegmentRef { name: damaged_name.clone(), ..seg }], Position::ORIGIN);
    assert_eq!(recovered(&damaged), s.sent[..1], "only the group before the damage");
    let Stop::Torn { segment, valid_len, .. } = damaged.stop else { panic!("{:?}", damaged.stop) };
    assert_eq!(segment, damaged_name);
    // The damage hit the second commit's mark or its group: the kept prefix ends before that group.
    let mark = fantasymapcraft_journal::record::HEADER_LEN + fantasymapcraft_journal::record::TRAILER_LEN;
    assert!((ends[0]..=ends[0] + mark).contains(&(valid_len as usize)), "the kept prefix ends where the damaged commit's group starts: {valid_len}");
}
