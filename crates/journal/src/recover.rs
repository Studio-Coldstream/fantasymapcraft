//! Recovery of segment records into an ordered stream of whole groups (§3.5 "Recovery", step 2).

use fantasymapcraft_base::io::{Name, OwnedDir, RefusalKind};

use crate::JournalError;
use crate::ledger::Effect;
use crate::record::{FrameReader, Header, Kind, MAX_GROUP_BYTES, Torn, is_other_version, session_floor};
use crate::segment::SegmentRef;
use crate::seq::{Position, Seq, TxId};
use crate::writer::GroupSpan;

/// A recovered record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub seq: Seq,
    pub kind: Kind,
    pub payload: Vec<u8>,
}

/// A recovered group: every record of it, whole, in `Seq` order, the journal's own records of the
/// books (a ledger entry first, or a sealed input or tombstone alone) included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveredGroup {
    pub tx: Option<TxId>,
    /// Never empty.
    pub records: Vec<Record>,
}

impl RecoveredGroup {
    /// The caller's records: what replay applies. The journal's own records, of reserved kinds,
    /// are its books ([`crate::Opened::books`]).
    pub fn app_records(&self) -> impl Iterator<Item = &Record> {
        self.records.iter().filter(|r| !r.kind.is_reserved())
    }

    pub fn span(&self) -> GroupSpan {
        let seq = |r: Option<&Record>| r.map_or(Seq::ZERO, |r| r.seq);
        GroupSpan { tx: self.tx, first: seq(self.records.first()), last: seq(self.records.last()) }
    }
}

/// Where and why recovery stopped reading. Everything after the stop, in that segment and the
/// segments after it, is neither read nor returned: replay never continues past a gap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// Every segment was read: the active one to its end, each sealed one through its `last`.
    End,
    /// A torn or corrupt record, or a group cut off before its last record. `valid_len` is the
    /// length of the segment's prefix of whole groups that recovery kept.
    Torn { segment: Name, valid_len: u64, why: Torn },
    /// A whole record, or a segment, does not carry the next `Seq` (invariant B: corruption).
    Gap { segment: Name, expected: Seq, found: Seq },
    /// A sealed segment ends cleanly before its `last` record.
    Short { segment: Name, last: Seq, found: Seq },
    /// A listed segment does not exist.
    Missing { segment: Name },
    /// A listed segment was written by another version of the record format: it starts with that
    /// version's magic, `magic`. Nothing of it is read (§3.5 "Other journals").
    OtherVersion { segment: Name, magic: [u8; 4] },
}

/// The result of recovery: the groups to replay, in order, and where reading stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recovery {
    /// The callers' whole groups after the starting position, in `Seq` order.
    pub groups: Vec<RecoveredGroup>,
    /// The `Seq`s of the session headers after the starting position. With [`Recovery::groups`]
    /// they and [`Recovery::commits`] cover every `Seq` from the starting position to
    /// [`Recovery::last`], without a gap.
    pub sessions: Vec<Seq>,
    /// The `Seq`s of the commit marks after the starting position: where each group commit began.
    pub commits: Vec<Seq>,
    pub stop: Stop,
    last: Seq,
    tx_floor: Option<TxId>,
}

impl Recovery {
    /// The last `Seq` recovered (the starting position's if nothing follows it).
    pub fn last(&self) -> Seq {
        self.last
    }

    /// The `TxId` floor: the highest of the starting position's floor, every session header's
    /// floor and every whole record's `TxId` that recovery read, including records of groups it
    /// dropped as incomplete.
    pub fn tx_floor(&self) -> Option<TxId> {
        self.tx_floor
    }

    /// The groups of the last group commit that recovery read (§3.5 recovery step 4, "possibly
    /// unconfirmed"): those after the last commit mark. Every earlier group was acknowledged before
    /// that commit began (a writer commits again only after a commit succeeded, or after a restart
    /// that resolved and reported the failed one), so a group that is durable but was never
    /// acknowledged is always one of these. The list can be longer than that: it names the last
    /// commit's groups even when they were acknowledged, also after a restart reported them, or in a
    /// later session that has committed nothing yet. Empty when no commit mark follows the
    /// starting position: every group replayed then was acknowledged before a checkpoint at or
    /// after its commit mark.
    pub fn unconfirmed(&self) -> &[RecoveredGroup] {
        let Some(mark) = self.commits.last() else {
            return &[];
        };
        let first = self.groups.partition_point(|g| g.span().first < *mark);
        self.groups.get(first..).unwrap_or_default()
    }

    /// Where the journal stands after recovery: the next session's writer starts here.
    pub fn position(&self) -> Position {
        Position { seq: self.last, tx_floor: self.tx_floor }
    }
}

/// A group being read.
struct Open {
    tx: Option<TxId>,
    count: u32,
    /// Where its first record starts in the segment.
    start: u64,
    /// Its payload bytes so far, at most [`MAX_GROUP_BYTES`].
    bytes: usize,
    records: Vec<Record>,
}

/// Reads `segments`, in order, into the whole groups after `from` (§3.5 recovery step 2): `from`
/// is the checkpoint's position (its watermark and `TxId` floor), [`Position::ORIGIN`] without one.
///
/// It requires contiguous `Seq`s from the first segment on, across segments; the first segment
/// must start at or before `from.seq + 1`, and every segment with a session header. It stops at the
/// first record that is torn or corrupt, at a group whose last record is missing, at a gap and at
/// the end of a sealed segment's `last` record, and reports which ([`Stop`]); it keeps only whole
/// groups. Records at or before `from.seq` are checked but not returned.
///
/// It reads a record at a time and never past the record where it stops, so damage costs no more
/// memory than one bounded record, and a group it has not seen the end of at most
/// [`MAX_GROUP_BYTES`].
///
/// A failure to read a segment is an error; a missing segment is a [`Stop::Missing`].
///
/// **A reader of the segments it is given, not of a folder** (issue #14): it does not read `HEAD`,
/// so it neither checks that `segments` are the ones a current `HEAD` lists nor that they are of
/// this version beyond their magic, and it never writes. Its result is never a basis for writing:
/// a writer continues a folder only from [`crate::open`], which reads `HEAD` first, through
/// [`crate::Writer::start`], which checks that `HEAD` is unchanged before it copies anything.
pub fn recover(dir: &OwnedDir, segments: &[SegmentRef], from: Position) -> Result<Recovery, JournalError> {
    let mut out = Recovery { groups: Vec::new(), sessions: Vec::new(), commits: Vec::new(), stop: Stop::End, last: from.seq, tx_floor: from.tx_floor };
    let Some(after_watermark) = from.seq.next() else {
        return Ok(out);
    };
    let mut expected = segments.first().map_or(after_watermark, |s| s.first.min(after_watermark));
    for segment in segments {
        if segment.first != expected {
            out.stop = Stop::Gap { segment: segment.name.clone(), expected, found: segment.first };
            return Ok(out);
        }
        let mut source = match dir.dir().open_read(&segment.name) {
            Ok(source) => source,
            Err(e) if e.kind() == RefusalKind::NotFound => {
                out.stop = Stop::Missing { segment: segment.name.clone() };
                return Ok(out);
            }
            Err(e) => return Err(e.into()),
        };
        let mut reader = FrameReader::new(source.as_mut());
        match read_segment(&mut out, segment, &mut reader, expected, from.seq)? {
            Ok(next) => expected = next,
            Err(stop) => {
                out.stop = stop;
                return Ok(out);
            }
        }
    }
    Ok(out)
}

/// Reads one segment's whole groups into `out`, starting at `expected`; returns the `Seq` the next
/// segment must start at, or why reading stops.
fn read_segment(
    out: &mut Recovery,
    segment: &SegmentRef,
    reader: &mut FrameReader<'_>,
    mut expected: Seq,
    watermark: Seq,
) -> Result<Result<Seq, Stop>, JournalError> {
    let name = &segment.name;
    let torn = |at: u64, why: Torn| Stop::Torn { segment: name.clone(), valid_len: at, why };
    let mut open: Option<Open> = None;
    loop {
        if segment.last.is_some_and(|last| expected > last) {
            // A sealed segment, read through its last record; what follows is not read.
            return Ok(match open {
                Some(group) => Err(torn(group.start, Torn::IncompleteGroup)),
                None => Ok(expected),
            });
        }
        let at = reader.offset();
        let group_start = open.as_ref().map_or(at, |g| g.start);
        let header = match reader.header()? {
            None => {
                return Ok(match (open, segment.last) {
                    (Some(group), _) => Err(torn(group.start, Torn::IncompleteGroup)),
                    (None, Some(last)) => Err(Stop::Short { segment: name.clone(), last, found: Seq::new(expected.get().saturating_sub(1)) }),
                    (None, None) => Ok(expected),
                });
            }
            Some(Err(Torn::BadMagic)) if at == 0 && is_other_version(&reader.magic()) => {
                return Ok(Err(Stop::OtherVersion { segment: name.clone(), magic: reader.magic() }));
            }
            Some(Err(why)) => return Ok(Err(torn(group_start, why))),
            Some(Ok(header)) => header,
        };
        // Bound the group before reading the payload, so a group never ends holds no more than this.
        let held = open.as_ref().map_or(0, |g| g.bytes);
        if held.saturating_add(header.len) > MAX_GROUP_BYTES {
            return Ok(Err(torn(group_start, Torn::BadGroup)));
        }
        let payload = match reader.payload(&header)? {
            Ok(payload) => payload,
            Err(why) => return Ok(Err(torn(group_start, why))),
        };
        // The record is whole: what it says is what was written.
        if header.seq != expected {
            return Ok(Err(Stop::Gap { segment: name.clone(), expected, found: header.seq }));
        }
        out.tx_floor = out.tx_floor.max(header.tx);
        let Some(next) = header.seq.next() else {
            return Ok(Err(torn(group_start, Torn::BadGroup)));
        };
        if (at == 0) != (header.kind == Kind::SESSION) {
            return Ok(Err(torn(group_start, Torn::BadSession)));
        }
        if header.kind == Kind::SESSION {
            match session_floor(&header, &payload) {
                Ok(floor) => out.tx_floor = out.tx_floor.max(floor),
                Err(why) => return Ok(Err(torn(at, why))),
            }
            expected = next;
            out.last = out.last.max(header.seq);
            if header.seq > watermark {
                out.sessions.push(header.seq);
            }
            continue;
        }
        // A commit mark's shape was checked with its header.
        if header.kind == Kind::COMMIT && open.is_none() {
            expected = next;
            out.last = out.last.max(header.seq);
            if header.seq > watermark {
                out.commits.push(header.seq);
            }
            continue;
        }
        let Some(mut group) = join(open.take(), &header, at) else {
            return Ok(Err(torn(group_start, if header.index == 0 { Torn::IncompleteGroup } else { Torn::BadGroup })));
        };
        group.bytes += payload.len();
        group.records.push(Record { seq: header.seq, kind: header.kind, payload });
        expected = next;
        if usize::try_from(group.count).is_ok_and(|count| group.records.len() == count) {
            let first = group.records.first().map_or(header.seq, |r| r.seq);
            let whole = RecoveredGroup { tx: group.tx, records: group.records };
            // The books' records were written by the journal itself: one out of place or malformed
            // is damage, and stops recovery like a torn record.
            if let Err(why) = Effect::of(&whole) {
                return Ok(Err(torn(group.start, why)));
            }
            out.last = out.last.max(header.seq);
            if first > watermark {
                out.groups.push(whole);
            }
        } else {
            open = Some(group);
        }
    }
}

/// The group a whole record at offset `at` belongs to: a new one if it is a group's first record
/// and none is open, the open one if it is that group's next record; `None` if it fits neither.
fn join(open: Option<Open>, header: &Header, at: u64) -> Option<Open> {
    match open {
        None if header.index == 0 => Some(Open { tx: header.tx, count: header.count, start: at, bytes: 0, records: Vec::new() }),
        None => None,
        Some(group) => {
            let next = usize::try_from(header.index).is_ok_and(|i| i == group.records.len());
            (header.index != 0 && next && group.tx == header.tx && group.count == header.count).then_some(group)
        }
    }
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_base::io::{Access, DirCap, Entry, IoRefusal, Sink, Source, TempName};
    use fantasymapcraft_testkit::memfs::MemFs;

    use super::*;
    use crate::ledger::{InvocationId, Outcome, invocation_payload, seal_payload};
    use crate::record::tests::frame;
    use crate::record::{HEADER_LEN, session_payload};

    const APP: u8 = Kind::FIRST_APP;

    fn session(seq: u64, floor: u64) -> Vec<u8> {
        frame(Kind::SESSION.get(), seq, 0, 0, 1, &session_payload(Seq::new(seq), TxId::new(floor)))
    }

    fn name(s: &str) -> Name {
        Name::new(s).unwrap()
    }

    /// Recovers planted segments `(name, first, last, bytes)` from the origin.
    fn recover_planted(segments: &[(&str, u64, Option<u64>, Vec<u8>)]) -> Recovery {
        let fs = MemFs::new();
        for (n, _, _, bytes) in segments {
            fs.plant("r", &name(n), bytes);
        }
        let refs: Vec<SegmentRef> =
            segments.iter().map(|(n, first, last, _)| SegmentRef { name: name(n), first: Seq::new(*first), last: last.map(Seq::new) }).collect();
        recover(&OwnedDir::new(Box::new(fs.dir("r"))), &refs, Position::ORIGIN).unwrap()
    }

    fn spans(r: &Recovery) -> Vec<(u64, u64)> {
        r.groups.iter().map(|g| (g.span().first.get(), g.span().last.get())).collect()
    }

    /// Whole records whose checksums match but whose group fields, kind or place are wrong stop
    /// recovery at the group they would join; the whole groups before them are kept.
    #[test]
    fn checksum_valid_records_that_do_not_fit_stop_recovery() {
        const INVOCATION: u8 = Kind::INVOCATION.get();
        const SEALED: u8 = Kind::SEALED_INPUT.get();
        const TERMINAL: u8 = Kind::INPUT_TERMINAL.get();
        const COMMIT: u8 = Kind::COMMIT.get();
        let entry = invocation_payload(&InvocationId::new(*b"i").unwrap(), &[1; 4], &Outcome::of(&[2; 4]));
        let seal = seal_payload(None, b"input");
        let good = [session(1, 0), frame(APP, 2, 1, 0, 1, b"a"), frame(APP, 3, 2, 0, 2, b"b"), frame(APP, 4, 2, 1, 2, b"c")].concat();
        let kept = good.len() as u64;
        let cases = [
            ("a group's later record with no group open", frame(APP, 5, 3, 1, 2, b"x"), Torn::BadGroup),
            ("a new group before the open one ends", [frame(APP, 5, 3, 0, 2, b"x"), frame(APP, 6, 4, 0, 1, b"y")].concat(), Torn::IncompleteGroup),
            ("another transaction's record in a group", [frame(APP, 5, 3, 0, 2, b"x"), frame(APP, 6, 4, 1, 2, b"y")].concat(), Torn::BadGroup),
            ("another count in a group", [frame(APP, 5, 3, 0, 2, b"x"), frame(APP, 6, 3, 1, 3, b"y")].concat(), Torn::BadGroup),
            ("a skipped index in a group", [frame(APP, 5, 3, 0, 3, b"x"), frame(APP, 6, 3, 2, 3, b"y")].concat(), Torn::BadGroup),
            ("an undefined reserved kind", frame(Kind::FIRST_APP - 1, 5, 3, 0, 1, b"x"), Torn::BadKind),
            ("a session header inside a segment", session(5, 0), Torn::BadSession),
            ("a ledger entry after a group's first record", [frame(APP, 5, 3, 0, 2, b"x"), frame(INVOCATION, 6, 3, 1, 2, &entry)].concat(), Torn::BadBooks),
            ("a malformed ledger entry", frame(INVOCATION, 5, 3, 0, 1, &entry[1..]), Torn::BadBooks),
            ("a sealed input in a larger group", [frame(SEALED, 5, 3, 0, 2, &seal), frame(APP, 6, 3, 1, 2, b"y")].concat(), Torn::BadBooks),
            ("a sealed input of no transaction", frame(SEALED, 5, 0, 0, 1, &seal), Torn::BadBooks),
            ("a tombstone of no transaction", frame(TERMINAL, 5, 0, 0, 1, &[0]), Torn::BadBooks),
            ("a tombstone of an unknown kind", frame(TERMINAL, 5, 3, 0, 1, &[7]), Torn::BadBooks),
            ("a commit mark in a transaction", frame(COMMIT, 5, 3, 0, 1, b""), Torn::BadCommit),
            ("a commit mark with a payload", frame(COMMIT, 5, 0, 0, 1, b"x"), Torn::BadCommit),
            ("a commit mark in a larger group", [frame(COMMIT, 5, 0, 0, 2, b""), frame(APP, 6, 0, 1, 2, b"y")].concat(), Torn::BadCommit),
            ("a commit mark inside a group", [frame(APP, 5, 3, 0, 2, b"x"), frame(COMMIT, 6, 0, 0, 1, b"")].concat(), Torn::IncompleteGroup),
        ];
        for (case, tail, why) in cases {
            let r = recover_planted(&[("s", 1, None, [good.clone(), tail].concat())]);
            assert_eq!(spans(&r), [(2, 2), (3, 4)], "{case}: the whole groups before it");
            assert_eq!(r.stop, Stop::Torn { segment: name("s"), valid_len: kept, why }, "{case}");
        }
        let headless = recover_planted(&[("s", 1, None, frame(APP, 1, 1, 0, 1, b"a"))]);
        assert!(headless.groups.is_empty());
        assert_eq!(headless.stop, Stop::Torn { segment: name("s"), valid_len: 0, why: Torn::BadSession }, "a segment must start with a session header");
    }

    /// The groups reported unconfirmed are those after the last commit mark that recovery read
    /// after its starting position, across segments; none when no mark follows that position.
    #[test]
    fn the_unconfirmed_groups_are_those_of_the_last_commit() {
        let mark = |seq: u64| frame(Kind::COMMIT.get(), seq, 0, 0, 1, b"");
        let one = [session(1, 0), mark(2), frame(APP, 3, 1, 0, 1, b"a"), mark(4), frame(APP, 5, 2, 0, 1, b"b"), frame(APP, 6, 3, 0, 2, b"c")].concat();
        let both = [one.clone(), frame(APP, 7, 3, 1, 2, b"d")].concat();
        let r = recover_planted(&[("s", 1, None, both.clone())]);
        let unconfirmed: Vec<_> = r.unconfirmed().iter().map(|g| (g.span().first.get(), g.span().last.get())).collect();
        assert_eq!(unconfirmed, [(5, 5), (6, 7)]);
        // A later segment with no commit yet: the last commit is still the one in the first.
        let r = recover_planted(&[("s", 1, Some(7), both.clone()), ("t", 8, None, session(8, 0))]);
        assert_eq!(r.unconfirmed().len(), 2);
        // A cut group is not reported: it is not recovered.
        assert_eq!(recover_planted(&[("s", 1, None, one)]).unconfirmed().len(), 1);
        // From a starting position after the last mark, nothing is.
        let fs = MemFs::new();
        fs.plant("r", &name("s"), &both);
        let segment = SegmentRef { name: name("s"), first: Seq::new(1), last: None };
        let after = recover(&OwnedDir::new(Box::new(fs.dir("r"))), &[segment], Position { seq: Seq::new(5), tx_floor: None }).unwrap();
        assert_eq!(after.groups.len(), 1);
        assert!(after.unconfirmed().is_empty());
    }

    #[test]
    fn a_gap_a_missing_segment_and_a_short_sealed_segment_stop_recovery() {
        let one = [session(1, 0), frame(APP, 2, 1, 0, 1, b"a")].concat();
        // A Seq skipped inside a segment.
        let skipped = recover_planted(&[("s", 1, None, [one.clone(), frame(APP, 4, 2, 0, 1, b"b")].concat())]);
        assert_eq!(spans(&skipped), [(2, 2)]);
        assert_eq!(skipped.stop, Stop::Gap { segment: name("s"), expected: Seq::new(3), found: Seq::new(4) });
        // A segment that does not continue the sequence; the one after it is not read.
        let later = [session(4, 0), frame(APP, 5, 2, 0, 1, b"b")].concat();
        let apart = recover_planted(&[("s", 1, Some(2), one.clone()), ("t", 4, None, later), ("u", 6, None, session(6, 0))]);
        assert_eq!(spans(&apart), [(2, 2)]);
        assert_eq!(apart.stop, Stop::Gap { segment: name("t"), expected: Seq::new(3), found: Seq::new(4) });
        // A listed segment that is not there.
        let fs = MemFs::new();
        fs.plant("r", &name("s"), &one);
        let refs =
            [SegmentRef { name: name("s"), first: Seq::new(1), last: Some(Seq::new(2)) }, SegmentRef { name: name("gone"), first: Seq::new(3), last: None }];
        let missing = recover(&OwnedDir::new(Box::new(fs.dir("r"))), &refs, Position::ORIGIN).unwrap();
        assert_eq!(spans(&missing), [(2, 2)]);
        assert_eq!(missing.stop, Stop::Missing { segment: name("gone") });
        // A sealed segment that ends before the last record `HEAD` gives it.
        let short = recover_planted(&[("s", 1, Some(5), one)]);
        assert_eq!(spans(&short), [(2, 2)]);
        assert_eq!(short.stop, Stop::Short { segment: name("s"), last: Seq::new(5), found: Seq::new(2) });
    }

    fn denied() -> IoRefusal {
        IoRefusal::new(RefusalKind::Denied, "read only")
    }

    /// One segment whose bytes after `prefix` are endless garbage, served by a source that fails
    /// any read that would go past byte `limit`.
    struct Endless {
        prefix: Vec<u8>,
        limit: usize,
    }

    struct EndlessSource {
        bytes: Vec<u8>,
        limit: usize,
        at: usize,
    }

    impl Source for EndlessSource {
        fn read(&mut self, buf: &mut [u8]) -> Result<usize, IoRefusal> {
            if self.at + buf.len() > self.limit {
                return Err(IoRefusal::new(RefusalKind::Io, format!("read past byte {}", self.limit)));
            }
            for b in buf.iter_mut() {
                *b = self.bytes.get(self.at).copied().unwrap_or(0xA5);
                self.at += 1;
            }
            Ok(buf.len())
        }
    }

    impl DirCap for Endless {
        fn list(&self) -> Result<Vec<Entry>, IoRefusal> {
            Ok(Vec::new())
        }
        fn open_read(&self, _: &Name) -> Result<Box<dyn Source>, IoRefusal> {
            Ok(Box::new(EndlessSource { bytes: self.prefix.clone(), limit: self.limit, at: 0 }))
        }
        fn create_new(&self, _: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
            Err(denied())
        }
        fn create_temporary(&self, _: &TempName) -> Result<Box<dyn Sink>, IoRefusal> {
            Err(denied())
        }
        fn admit(&self, _: &TempName, _: &Name) -> Access {
            Access::AsBefore
        }
        fn open_append(&self, _: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
            Err(denied())
        }
        fn replace(&self, _: &Name, _: &Name) -> Result<(), IoRefusal> {
            Err(denied())
        }
        fn remove(&self, _: &Name) -> Result<(), IoRefusal> {
            Err(denied())
        }
        fn sync(&self) -> Result<(), IoRefusal> {
            Ok(())
        }
    }

    fn recover_endless(prefix: Vec<u8>, limit: usize, last: Option<u64>) -> Result<Recovery, JournalError> {
        let dir = OwnedDir::new(Box::new(Endless { prefix, limit }));
        recover(&dir, &[SegmentRef { name: name("s"), first: Seq::new(1), last: last.map(Seq::new) }], Position::ORIGIN)
    }

    /// A commit mark's header that declares a payload, a transaction or a larger group is refused
    /// as soon as it is read: recovery reads neither the payload it declares nor its checksum.
    #[test]
    fn a_malformed_commit_mark_is_refused_before_its_payload_is_read() {
        const COMMIT: u8 = Kind::COMMIT.get();
        let good = [session(1, 0), frame(APP, 2, 1, 0, 1, b"a")].concat();
        let cases = [
            ("with a payload", frame(COMMIT, 3, 0, 0, 1, &[0; 5000])),
            ("in a transaction", frame(COMMIT, 3, 7, 0, 1, b"")),
            ("first of a larger group", frame(COMMIT, 3, 0, 0, 2, b"")),
            ("a later record of a group", frame(COMMIT, 3, 0, 1, 2, b"")),
        ];
        for (case, mark) in cases {
            let prefix = [good.clone(), mark[..HEADER_LEN].to_vec()].concat();
            let r = recover_endless(prefix, good.len() + HEADER_LEN, None).unwrap_or_else(|e| panic!("a commit mark {case}: read past its header: {e}"));
            assert_eq!(spans(&r), [(2, 2)], "a commit mark {case}");
            assert_eq!(r.stop, Stop::Torn { segment: name("s"), valid_len: good.len() as u64, why: Torn::BadCommit }, "a commit mark {case}");
        }
    }

    /// Recovery reads a record at a time: at an invalid header it stops after reading that header,
    /// and in a sealed segment it stops at the end of the `last` record, however much follows.
    #[test]
    fn recovery_reads_nothing_past_an_invalid_header_or_a_sealed_boundary() {
        let first = [session(1, 0), frame(APP, 2, 1, 0, 1, &[7; 3000])].concat();
        let groups = [first.clone(), frame(APP, 3, 2, 0, 2, &[8; 100]), frame(APP, 4, 2, 1, 2, &[9; 100])].concat();
        let garbage = recover_endless(groups.clone(), groups.len() + HEADER_LEN, None).expect("stops at the first garbage header");
        assert_eq!(spans(&garbage), [(2, 2), (3, 4)]);
        assert!(matches!(garbage.stop, Stop::Torn { valid_len, .. } if valid_len == groups.len() as u64));

        let sealed = recover_endless(groups, first.len(), Some(2)).expect("stops at the sealed boundary");
        assert_eq!(spans(&sealed), [(2, 2)]);
        assert_eq!(sealed.stop, Stop::End);
    }
}
