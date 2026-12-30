//! Bounded records (P1b-D3a; plan P1b §1 E11, §3.5): an edit past one journal record is written as
//! the parts of its patches, records of its one group, and replay applies a patch only once its
//! group and its parts are whole. Here a coast past one record commits, undoes and redoes through
//! the journal; a torn multi-record group recovers to the group before it, whatever fails where;
//! and the kill test runs with every patch cut into parts. P1b-D3b replaces the coast's
//! whole-object writes with chunk patches (`PaintedEdit`): every route that changes the coast writes
//! what changed, never the object, and a group's bytes follow the chunks it changed (plan §5's
//! journal bound) on coasts of 15k, 60k and 250k vertices alike.

use fantasymapcraft_base::{Limits, ObjectId, Sample, Seed, Tool};
use fantasymapcraft_brush::IncrementalChain;
use fantasymapcraft_brush_model::Ribbon;
use fantasymapcraft_brush_model::outline::{CompareWork, OutlineChunk, OwnerInterval, RingRun};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Entry, EntryContent, Mode, Outline, Owner, OwnerSpan, Painted, PolygonEntry};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, MapKind, ObjectContent, PaintedKind, Payload};
use fantasymapcraft_engine::looks::{development, development_pack};
use fantasymapcraft_engine::{
    Authority, BrushEvaluator, Caller, DurableOptions, Painting, Session, Settled, StrokeContext, StrokeEvaluator, StrokeSession, StrokeStart, StrokeTarget,
    ToolError,
};
use fantasymapcraft_format::parts::Assembler;
use fantasymapcraft_format::patch::MAX_PATCH_BYTES;
use fantasymapcraft_format::{Build, Patch};
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
use fantasymapcraft_journal::record::{HEADER_LEN, TRAILER_LEN};
use fantasymapcraft_journal::{Kind, MAX_PAYLOAD, open};
use fantasymapcraft_testkit::memfs::{Fault, MemDir, MemFs, Outcome};
use serde_json::{Value, json};
use std::sync::Arc;

use super::{Report, Rig, faulty_script_in_parts, hash, limit, options, owned, run_in_parts, script_ops_in_parts, seeds};
use crate::{add, call, new_map, registry, test_pack};
use craft_testkit::deadline::with_deadline;
use fantasymapcraft_testkit::kill::Rng;
use fantasymapcraft_testkit::kill::memory::random_fault;

/// The engine's record kind of a patch part (`Kind::FIRST_APP + 4`, after the header, the patch,
/// the save mark and the rekeys).
const PART: u8 = Kind::FIRST_APP + 4;

/// Parts of at most this many bytes in the small-part runs: every patch but the smallest crosses
/// several records.
const SMALL_PARTS: usize = 128;

/// A land object whose outline and polygon fill follow a crenellated coast of `vertices` vertices
/// along y = 0, land below it: at 200,000 its object is past one 16 MiB record.
fn coast(bk: &mut Bookkeeping, vertices: i64) -> ObjectContent {
    let mut points = vec![GridPoint::new(-8, -400_000), GridPoint::new(4 * vertices, -400_000)];
    points.extend((0..vertices).rev().map(|i| GridPoint::new(4 * i, (i % 2) * 32)));
    let ring = Ring::new(points, &Limits::default()).unwrap();
    let body = MultiPolygon::new([Polygon::new(ring, [])]);
    let entry = bk.ids.allocate().unwrap();
    let spans = body
        .rings()
        .map(|r| {
            (0..r.points().len())
                .map(|i| OwnerSpan { from: r.points()[i], interval: OwnerInterval { owner: Owner::Entry(entry), segment: i as u32, t: [0.0, 1.0] } })
                .collect()
        })
        .collect();
    let outline = Outline::new(body.clone(), spans).unwrap();
    let fill =
        PolygonEntry { id: entry, brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 }, seed: Seed(9), mode: Mode::Add, body, tips: None };
    let painted = Painted { base: None, entries: vec![Entry::polygon(fill).unwrap()], outline };
    ObjectContent::new("Coast", Payload::Painted { kind: PaintedKind::Region, painted })
}

/// A world map holding one coast past one journal record, with the development brushes, given a
/// recovery folder in `dir` that rotates only past a group's bytes (so its groups stay to be
/// read); and the coast's id.
fn coast_session(dir: &MemDir) -> (Session, ObjectId) {
    let (s, id) = coast_session_of(dir, 200_000);
    let content = s.map().unwrap().object(id).unwrap().content().clone();
    assert!(serde_json::to_vec(&content).unwrap().len() > MAX_PATCH_BYTES, "the coast is past one record");
    (s, id)
}

/// [`coast_session`] with a coast of `vertices` vertices.
fn coast_session_of(dir: &MemDir, vertices: i64) -> (Session, ObjectId) {
    coast_session_with(dir, vertices, DurableOptions { rotate_records: 1 << 20, ..options() })
}

/// [`coast_session_of`] attached with `options`.
fn coast_session_with(dir: &MemDir, vertices: i64, durable: DurableOptions) -> (Session, ObjectId) {
    session_of(dir, &|bk| coast(bk, vertices), durable)
}

/// A world map holding the land `content` makes, with the development brushes, attached to `dir`
/// with `durable`; and the land's id.
fn session_of(dir: &MemDir, content: &dyn Fn(&mut Bookkeeping) -> ObjectContent, durable: DurableOptions) -> (Session, ObjectId) {
    let mut bk = Bookkeeping::default();
    let map = new_map(MapKind::World, &mut bk);
    let content = content(&mut bk);
    let (map, id) = add(&map, CoreKind::WorldLand, content, &mut bk);
    let mut s = Session::with_map(map, Some(development(MapKind::World).unwrap())).unwrap().with_packs([test_pack(), development_pack().unwrap()]);
    s.attach(owned(dir), durable).unwrap();
    (s, id)
}

/// The lake's square and the island's: far from where the strokes fall.
const LAKE: (i64, i64, i64) = (4_000, -300_000, 4_000);
const ISLAND: (i64, i64, i64) = (-1_000_000, -300_000, 8_000);

/// A square ring, counter-clockwise (`y` down).
fn square_ring(x: i64, y: i64, s: i64) -> Ring {
    Ring::new([(x, y), (x + s, y), (x + s, y + s), (x, y + s)].map(|(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap()
}

/// [`coast`] with a lake in its land and an island off it, all one polygon fill (for
/// [`MovesTheLake`]).
fn lake_coast(bk: &mut Bookkeeping, vertices: i64) -> ObjectContent {
    let mut content = coast(bk, vertices);
    let Payload::Painted { painted, .. } = &mut content.payload else { unreachable!() };
    let EntryContent::Polygon(mut fill) = painted.entries[0].to_content() else { unreachable!() };
    let coast_ring = fill.body.polygons()[0].outer().clone();
    let body =
        MultiPolygon::new([Polygon::new(coast_ring, [square_ring(LAKE.0, LAKE.1, LAKE.2)]), Polygon::new(square_ring(ISLAND.0, ISLAND.1, ISLAND.2), [])]);
    let owner = Owner::Entry(fill.id);
    let mut segment = 0u32;
    let spans = body
        .rings()
        .map(|r| {
            r.points()
                .iter()
                .map(|&from| {
                    segment += 1;
                    OwnerSpan { from, interval: OwnerInterval { owner, segment: segment - 1, t: [0.0, 1.0] } }
                })
                .collect()
        })
        .collect();
    painted.outline = Outline::new(body.clone(), spans).unwrap();
    fill.body = body;
    painted.entries[0] = Entry::polygon(fill).unwrap();
    content
}

/// `o` with its one lake moved to the other polygon: from the coast to the island, or back to the
/// largest polygon. The same rings, held by both versions, in another order: a change no stroke
/// makes and the delta does not find near what changed, so it is written whole (the known
/// fallback, `brush-model`'s `delta`).
fn lake_moved(o: &Outline) -> Outline {
    let island = GridPoint::new(ISLAND.0, ISLAND.1);
    let rings: Vec<(Ring, Vec<Ring>)> =
        o.polygons().map(|p| (p.outer().to_ring().unwrap(), p.holes().map(|h| h.to_ring().unwrap()).collect::<Vec<_>>())).collect();
    let lake = rings.iter().flat_map(|(_, h)| h).next().unwrap().clone();
    let in_island = rings.iter().any(|(outer, holes)| outer.points()[0] == island && !holes.is_empty());
    let largest = rings.iter().map(|(outer, _)| outer.points().len()).max().unwrap();
    let home = |outer: &Ring| if in_island { outer.points().len() == largest } else { outer.points()[0] == island };
    let mut placed = false;
    let region = MultiPolygon::new(rings.iter().map(|(outer, holes)| {
        let mut holes: Vec<Ring> = holes.iter().filter(|h| **h != lake).cloned().collect();
        if !placed && home(outer) {
            holes.push(lake.clone());
            placed = true;
        }
        Polygon::new(outer.clone(), holes)
    }));
    let spans: std::collections::BTreeMap<GridPoint, Vec<OwnerSpan>> = o.rings().map(|r| (r.first().unwrap(), r.spans().copied().collect())).collect();
    let spans = region.rings().map(|r| spans[&r.points()[0]].clone()).collect();
    Outline::new_sharing(region, spans, o).unwrap()
}

/// The brush's evaluator, but a stroke whose seed is a multiple of 4 moves the land's lake to its
/// other polygon instead ([`lake_moved`]), its ribbon added to the stack: so the kill test writes
/// the whole-object fallback too, as the stroke's commit and in its undo and redo.
#[derive(Debug)]
struct MovesTheLake;

impl StrokeEvaluator for MovesTheLake {
    fn versions(&self) -> Vec<(&'static str, u32)> {
        BrushEvaluator.versions()
    }

    fn wet_chain(&self, cx: &StrokeContext<'_>) -> Result<IncrementalChain, ToolError> {
        BrushEvaluator.wet_chain(cx)
    }

    fn paint(&self, kind: PaintedKind, before: Option<&Painted>, ribbon: Ribbon, cx: &StrokeContext<'_>) -> Result<Painting, ToolError> {
        match before {
            Some(b) if ribbon.seed.0.is_multiple_of(4) => {
                let mut painted = b.clone();
                painted.outline = lake_moved(&b.outline);
                painted.entries.push(Entry::ribbon(ribbon).unwrap());
                Ok(Painting { painted, bounds: None, changed: b.outline.bounds(), body: None })
            }
            _ => BrushEvaluator.paint(kind, before, ribbon, cx),
        }
    }
}

/// A mouse gesture of `n` samples crossing the coast upwards at `x` map units.
fn across(n: usize, x: f64) -> Vec<Sample> {
    (0..n)
        .map(|i| Sample { t_ms: 8.0 * i as f64, x, y: -6.0 + 0.5 * i as f64, scale: 0.5, pressure: None, tilt: None, twist: None, tool: Tool::Mouse })
        .collect()
}

/// `brush.stroke`'s parameters for a land stroke on `target` along `samples`.
fn stroke(target: ObjectId, samples: &[Sample]) -> Value {
    let samples: Vec<Value> = samples.iter().map(|x| json!({ "t_ms": x.t_ms, "x": x.x, "y": x.y, "scale": x.scale })).collect();
    json!({ "target": target.raw(), "brush": { "id": "land-rough", "version": 1 }, "mode": "add", "input": { "device": "mouse", "samples": samples } })
}

/// The engine's record kind of a whole patch (`Kind::FIRST_APP + 1`).
const PATCH: u8 = Kind::FIRST_APP + 1;

/// Each transaction group of the journal in `dir`, in order: its bytes as written (every record's
/// header, payload and trailer), its record count, and its patches, decoded (those in parts
/// assembled).
fn transaction_groups(dir: &MemDir) -> Vec<(usize, usize, Vec<Patch>)> {
    let opened = open(&owned(dir)).unwrap().unwrap();
    opened
        .recovery
        .groups
        .iter()
        .filter(|g| g.tx.is_some() && g.app_records().any(|r| r.kind.get() == PATCH || r.kind.get() == PART))
        .map(|g| {
            let bytes = g.records.iter().map(|r| HEADER_LEN + r.payload.len() + TRAILER_LEN).sum();
            let mut parts = Assembler::new();
            let mut patches = Vec::new();
            for r in g.app_records() {
                match r.kind.get() {
                    PATCH => patches.push(Patch::decode(&r.payload, Build::Development).unwrap()),
                    PART => patches.extend(parts.push(&r.payload, Build::Development).unwrap()),
                    _ => {}
                }
            }
            (bytes, g.records.len(), patches)
        })
        .collect()
}

/// Whether `patches` write `coast` whole.
fn writes_whole(patches: &[Patch], coast: ObjectId) -> bool {
    patches.iter().any(|p| matches!(p, Patch::ObjectReplace { id, .. } | Patch::ObjectRestore { id, .. } | Patch::ObjectInsert { id, .. } if *id == coast))
}

/// Whether `patches` change `coast` by a chunk patch.
fn chunk_patch(patches: &[Patch], coast: ObjectId) -> bool {
    patches.iter().any(|p| matches!(p, Patch::PaintedEdit { id, .. } | Patch::StackEntryEdit { id, .. } | Patch::StackSettle { id, .. } if *id == coast))
}

/// The patches of each group of the journal in `dir` written in parts (at least two part records).
fn parted_groups(dir: &MemDir) -> Vec<Vec<Patch>> {
    let opened = open(&owned(dir)).unwrap().unwrap();
    opened
        .recovery
        .groups
        .iter()
        .filter(|g| g.app_records().filter(|r| r.kind.get() == PART).count() >= 2)
        .map(|g| {
            let mut parts = Assembler::new();
            g.app_records().filter(|r| r.kind.get() == PART).flat_map(|r| parts.push(&r.payload, Build::Development).unwrap()).collect()
        })
        .collect()
}

/// The groups of the journal in `dir` whose patches cross several records, and every group's count.
fn groups_in_parts(dir: &MemDir) -> (usize, usize) {
    let opened = open(&owned(dir)).unwrap().unwrap();
    let parted = opened.recovery.groups.iter().filter(|g| g.app_records().filter(|r| r.kind.get() == PART).count() >= 2).count();
    (parted, opened.recovery.groups.len())
}

/// E11 (commit, undo, redo): a land stroke on a coast past one record commits, inline
/// (`brush.stroke`) and drawn (the scheduler's route), and both undo and redo through the journal;
/// the folder alone recovers the last. Since P1b-D3b every one of those groups writes the coast by
/// a chunk patch, never whole, and fits one record, a twentieth of its limit at most (D3a wrote
/// each whole, in parts of one group), so all of it holds under an edit limit of one record.
#[test]
fn a_coast_larger_than_one_record_commits_undoes_and_redoes_through_the_journal() {
    let r = registry();
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let (s, coast) = coast_session(&dir);
    // Under an edit limit of one record, which the coast alone passes: an edit that wrote it whole,
    // counted at staging, on the worker or at the write, would be refused.
    let mut s = s.with_edit_limit(MAX_PAYLOAD).unwrap();
    let before = hash(&s);
    let out = call(&r, &mut s, "brush.stroke", stroke(coast, &across(30, 10.0))).unwrap();
    assert_eq!((&out.value["changes"][0]["change"], &out.value["saved"]), (&json!("replaced"), &json!(true)), "{}", out.value);
    let inline = hash(&s);
    let start = StrokeStart {
        target: StrokeTarget::Object(coast),
        brush: BrushRef { id: BrushId::new("land-rough").unwrap(), version: 1 },
        mode: Mode::Add,
        device: Device::Mouse,
        seed: None,
        roughness: None,
    };
    let mut drawn = StrokeSession::begin(&mut s, start, &Authority::without_files(Caller::Ui)).unwrap();
    for chunk in across(30, 40.0).chunks(6) {
        drawn.push(&mut s, chunk).unwrap();
    }
    drawn.seal(&mut s).unwrap();
    assert!(matches!(s.settle().as_slice(), [Settled::Committed(_)]), "the drawn stroke commits");
    let both = hash(&s);
    assert!(before != inline && inline != both, "each stroke changed the coast");
    for (step, expected) in [("history.undo", inline), ("history.undo", before), ("history.redo", inline), ("history.redo", both)] {
        let out = call(&r, &mut s, step, json!({})).unwrap();
        assert_eq!(out.value["saved"], true, "{step}");
        assert_eq!(hash(&s), expected, "{step}");
    }
    drop(s);
    fs.reboot();
    let (parted, _) = groups_in_parts(&dir);
    let groups = transaction_groups(&dir);
    let chunked = groups.iter().filter(|(_, _, p)| chunk_patch(p, coast)).count();
    assert!(groups.iter().all(|(_, _, p)| !writes_whole(p, coast)), "a group wrote the coast whole");
    assert!(chunked >= 6, "two strokes, two undos and two redos each wrote a chunk patch: {chunked} of {} groups", groups.len());
    // An undo writes back the vertices its stroke smoothed away (some 5,000 here), a redo and a
    // stroke the few it made; each a small part of one record, the coast being past one.
    assert!(
        parted == 0 && groups.iter().all(|(bytes, _, _)| bytes * 20 < MAX_PAYLOAD),
        "every group far under one record: {:?}",
        groups.iter().map(|g| g.0).collect::<Vec<_>>()
    );
    let (recovered, rec) = Session::recover(owned(&dir), None, options()).unwrap();
    assert_eq!(hash(&recovered), both, "the folder alone gives the last state");
    assert!(!rec.torn_tail);
}

/// E11's torn group: an edit's group crossing several records, torn anywhere (or failing to sync,
/// to rename, for room), recovers to the group before it, never to part of it. Every step of the
/// durability script with every patch in parts of [`SMALL_PARTS`] bytes, including the rotations
/// it runs (faults during the checkpoint's publication) and a crash in the recovery; then the
/// undo of a stroke on the coast, torn inside its chunk patch. (Before P1b-D3b that undo wrote the
/// coast whole and was torn past its first whole 16 MiB part; a group past one record at the
/// journal's own sizes is now a deletion's undo, `tools/it::durability`.)
#[test]
fn a_torn_multi_record_group_recovers_to_the_group_before_it() {
    let faults = [
        Fault::Crash,
        Fault::TornWrite { keep: 40 },
        Fault::TornWrite { keep: 300 },
        Fault::TornWrite { keep: 3000 },
        Fault::SyncFails,
        Fault::RenameFails,
        Fault::DiskFull,
    ];
    // The script, fault-free, cuts its patches into parts and rotates past some of them.
    let mut rig = Rig::in_parts(7, SMALL_PARTS);
    for i in 0..10 {
        if i % 4 == 3 { rig.procedure(6).unwrap() } else { rig.edit().unwrap() }
    }
    drop(rig.session.take());
    let opened = open(&owned(&rig.dir)).unwrap().unwrap();
    assert!(opened.head.watermark.get() > 0, "the script rotated");
    assert!(opened.recovery.groups.iter().any(|g| g.app_records().filter(|r| r.kind.get() == PART).count() >= 2), "its groups cross records");
    let (mut unconfirmed, mut torn) = (0, 0);
    for step in 0..script_ops_in_parts(SMALL_PARTS) {
        for fault in &faults {
            for outcome in [Outcome::LoseUnsynced, Outcome::Seeded(step)] {
                let (u, t) = faulty_script_in_parts(step, fault.clone(), outcome, false, SMALL_PARTS)
                    .unwrap_or_else(|e| panic!("{fault:?} at step {step}, {outcome:?}: {e}"));
                unconfirmed += u;
                torn += usize::from(t);
            }
        }
    }
    assert!(torn > 0 && unconfirmed > 0, "groups were torn and dropped ({torn}), and recoveries kept unconfirmed ones ({unconfirmed})");

    // At the journal's own sizes: the undo of a stroke on the coast, its group (its first write)
    // torn inside its chunk patch.
    let r = registry();
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let (mut s, coast) = coast_session(&dir);
    call(&r, &mut s, "brush.stroke", stroke(coast, &across(30, 10.0))).unwrap();
    let stroked = hash(&s);
    fs.inject(fs.ops(), Fault::TornWrite { keep: 600 });
    assert!(call(&r, &mut s, "history.undo", json!({})).is_err(), "a torn group is not acknowledged");
    drop(s);
    fs.reboot();
    let (recovered, rec) = Session::recover(owned(&dir), None, options()).unwrap();
    assert!(rec.torn_tail, "the torn group was dropped");
    assert_eq!(hash(&recovered), stroked, "recovered to the group before it");
}

/// `kill_test` with every patch in parts of [`SMALL_PARTS`] bytes: groups of many records, torn,
/// synced or not, rotated and recovered at random, each recovery held to the model's checks.
#[test]
fn kill_test_with_patches_in_parts() {
    let (seeds, coverage) = seeds("FMC_KILL_SEEDS", 4);
    let mut total = Report::default();
    for seed in seeds {
        let report = with_deadline(limit(120), &format!("engine kill test in parts, seed {seed}"), move || run_in_parts(seed, 300, 12, SMALL_PARTS))
            .unwrap_or_else(|e| panic!("{e}"));
        total.kills += report.kills;
        total.faults += report.faults;
        total.retried += report.retried;
    }
    eprintln!("engine kill test in parts: {total:?}");
    if coverage {
        assert!(total.faults > 0 && total.retried > 0, "faults fired and recovered invocations were retried: {total:?}");
    }
}

/// Rotation follows the journal's bytes too, not only its records: a few large groups rotate long
/// before their record count would, so a recovery never reads an unbounded tail of large groups.
#[test]
fn a_journal_rotates_past_its_bytes_as_well_as_its_records() {
    let r = registry();
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut s = Session::new().with_look(crate::look(crate::WORLD_LOOK)).with_packs([test_pack()]);
    s.attach(owned(&dir), DurableOptions { rotate_records: 1 << 20, rotate_bytes: 16 * 1024, ..options() }).unwrap();
    call(&r, &mut s, "map.new", json!({ "kind": "world" })).unwrap();
    let watermark = || open(&owned(&dir)).unwrap().unwrap().head.watermark.get();
    let mut rotated = 0;
    for i in 0..40 {
        let before = watermark();
        let (x, d) = (f64::from(i) * 9.0, 8.0);
        call(&r, &mut s, "land.fill_polygon", json!({ "rings": [[[x, 0.0], [x + d, 0.0], [x + d, d], [x, d]]] })).unwrap();
        rotated += usize::from(watermark() > before);
    }
    let (_, groups) = groups_in_parts(&dir);
    assert!(rotated >= 2 && groups < 40, "rotated {rotated} times; {groups} groups follow the checkpoint");
    drop(s);
    fs.reboot();
    let (recovered, _) = Session::recover(owned(&dir), None, options()).unwrap();
    assert_eq!(recovered.map().map(|m| m.objects().len()), Some(40));
}

/// The edit limit holds with or without a recovery folder (PR #198's review): a session with no
/// folder refuses an edit past its limit, here a polygon fill under a one-byte limit, with the same
/// error as a session with one, and changes nothing.
#[test]
fn an_edit_past_the_limit_is_refused_alike_with_or_without_a_recovery_folder() {
    let r = registry();
    let refusal = |attached: bool| {
        let mut bk = Bookkeeping::default();
        let mut s = Session::with_map(new_map(MapKind::World, &mut bk), None).unwrap().with_edit_limit(1).unwrap();
        let fs = MemFs::new();
        if attached {
            s.attach(owned(&fs.dir("recovery")), options()).unwrap();
        }
        let before = hash(&s);
        let e = call(&r, &mut s, "land.fill_polygon", json!({ "rings": [[[0, 0], [64, 0], [0, 64]]] })).unwrap_err();
        assert_eq!((hash(&s), s.pending().count()), (before, 0), "nothing applied (attached: {attached})");
        e.error
    };
    let unattached = refusal(false);
    assert!(fantasymapcraft_base::Explain::message(&unattached).english().contains("too large to store"), "{unattached:?}");
    assert_eq!(unattached, refusal(true), "the same refusal journal or not");
}

/// What `after` holds that `before` does not, as plan §5's journal bound counts it: the bytes of the
/// chunks only `after`'s outline holds, as the stored outline writes them (vertices and their
/// spans), and the references to what both hold (the shared runs of its changed rings, and the
/// rings it adds or drops).
fn changed_chunks(before: &Outline, after: &Outline) -> (usize, usize) {
    let chunk_bytes = |c: &OutlineChunk| {
        let points: Vec<[i64; 2]> = c.points().iter().map(|p| [p.x, p.y]).collect();
        let spans: Vec<Value> = c
            .spans()
            .iter()
            .map(|s| json!({ "from": [s.from.x, s.from.y], "owner": s.interval.owner, "segment": s.interval.segment, "t": s.interval.t }))
            .collect();
        serde_json::to_vec(&json!({ "points": points, "spans": spans })).unwrap().len()
    };
    let mut work = CompareWork::default();
    let c = after.compare(before, &mut work).unwrap();
    let bytes = c.newer_chunks().iter().map(|c| chunk_bytes(c)).sum();
    let mut refs = c.older_rings().len() + c.newer_rings().len();
    for &ring in c.newer_rings() {
        refs += c.runs(ring, &mut work).iter().filter(|r| matches!(r, RingRun::Shared(_))).count();
    }
    (bytes, refs)
}

/// The painted stack of `coast` in `s`'s map.
fn painted_in(s: &Session, coast: ObjectId) -> Painted {
    match s.map().unwrap().object(coast).unwrap().payload() {
        Payload::Painted { painted, .. } => painted.clone(),
        _ => unreachable!(),
    }
}

/// E11's byte bound (plan §5 "Locality of work"): on a fixed footprint, coasts of 15k, 60k and 250k
/// vertices that are the same near where the edits fall, the same strokes (added and taken away,
/// inline and drawn), undos and redos each write a group whose bytes are within the journal bound
/// (at most the bytes of the chunks it changed, plus the entries it appends, plus 4 KiB, plus 64 B
/// per chunk reference and per record); never the coast whole; and *flat*: each edit's group at
/// 250k within 1.25 times its group at 15k plus 4 KiB, and the median within 1.10 times.
#[test]
fn a_groups_bytes_follow_the_chunks_it_changed() {
    let r = registry();
    let mut per_size: Vec<Vec<usize>> = Vec::new();
    for vertices in [15_000i64, 60_000, 250_000] {
        let fs = MemFs::new();
        let dir = fs.dir("recovery");
        let (mut s, coast) = coast_session_of(&dir, vertices);
        let mut bounds = Vec::new();
        let mut step = |s: &mut Session, f: &mut dyn FnMut(&mut Session)| {
            let before = painted_in(s, coast);
            f(s);
            let after = painted_in(s, coast);
            let (chunks, refs) = changed_chunks(&before.outline, &after.outline);
            let keep = before.entries.iter().zip(&after.entries).take_while(|(a, b)| a == b).count();
            let entries: usize = after.entries.get(keep..).unwrap_or_default().iter().map(|e| serde_json::to_vec(e).unwrap().len()).sum();
            bounds.push((chunks, entries, refs));
        };
        for (k, x) in [10.0, 14.0, 18.0, 22.0, 26.0, 30.0].into_iter().enumerate() {
            let mode = if k % 3 == 2 { "remove" } else { "add" };
            step(&mut s, &mut |s| {
                let mut params = stroke(coast, &across(30, x));
                params["mode"] = json!(mode);
                let out = call(&r, s, "brush.stroke", params).unwrap();
                assert_eq!(out.value["saved"], true);
            });
        }
        step(&mut s, &mut |s| {
            let start = StrokeStart {
                target: StrokeTarget::Object(coast),
                brush: BrushRef { id: BrushId::new("land-rough").unwrap(), version: 1 },
                mode: Mode::Add,
                device: Device::Mouse,
                seed: None,
                roughness: None,
            };
            let mut drawn = StrokeSession::begin(s, start, &Authority::without_files(Caller::Ui)).unwrap();
            for chunk in across(30, 34.0).chunks(6) {
                drawn.push(s, chunk).unwrap();
            }
            drawn.seal(s).unwrap();
            assert!(matches!(s.settle().as_slice(), [Settled::Committed(_)]), "the drawn stroke commits");
        });
        for name in ["history.undo", "history.undo", "history.undo", "history.redo", "history.redo"] {
            step(&mut s, &mut |s| assert_eq!(call(&r, s, name, json!({})).unwrap().value["saved"], true, "{name}"));
        }
        drop(s);
        let groups = transaction_groups(&dir);
        assert_eq!(groups.len(), bounds.len(), "{vertices}: one group per edit");
        let mut sizes = Vec::new();
        for (k, ((bytes, records, patches), (chunks, entries, refs))) in groups.iter().zip(&bounds).enumerate() {
            assert!(!writes_whole(patches, coast) && chunk_patch(patches, coast), "{vertices}, edit {k}: the coast by a chunk patch: {patches:?}");
            let bound = chunks + entries + 4096 + 64 * refs + 64 * records;
            assert!(
                *bytes <= bound,
                "{vertices}, edit {k}: {bytes} bytes against the bound {bound} ({chunks} of chunks, {entries} of entries, {refs} references)"
            );
            sizes.push(*bytes);
        }
        per_size.push(sizes);
    }
    let median = |v: &[usize]| {
        let mut v = v.to_vec();
        v.sort_unstable();
        v[v.len() / 2]
    };
    for (large, name) in [(1, "60k"), (2, "250k")] {
        for (k, (a, b)) in per_size[0].iter().zip(&per_size[large]).enumerate() {
            assert!(*b <= a + a / 4 + 4096, "edit {k}: {b} bytes at {name}, {a} at 15k");
        }
        let (a, b) = (median(&per_size[0]), median(&per_size[large]));
        assert!(b * 10 <= a * 11, "median {b} bytes at {name}, {a} at 15k");
    }
}

/// The bytes of the entries `after` holds that `before` does not, as plan §5's journal bound
/// counts them: each entry changed (another under the same id) or appended (an id `before` lacks),
/// never one both hold the same (review of T3, P2: a deep edit's unchanged suffix is not counted).
fn changed_entries(before: &Painted, after: &Painted) -> usize {
    after.entries.iter().filter(|e| !before.entries.iter().any(|b| b == *e)).map(|e| serde_json::to_vec(e).unwrap().len()).sum()
}

/// E11's deep-edit variant (P1b-T3): on a coast past one journal record, strokes under later
/// ones deleted, reshaped and restyled through the commands, then undone and redone, each through
/// the journal under an edit limit of one record. No group writes the coast whole: a deep edit
/// that changes the outline writes a chunk patch (the edited entry, `StackEntryEdit` since D128, and
/// the outline by what changed), one that keeps it the entry alone; each within plan §5's journal
/// bound (the chunks it changed, the entries it writes, 4 KiB, 64 B per chunk reference and per
/// record) and far under one record; and the folder alone recovers the last state.
#[test]
fn a_deep_edit_of_a_large_coast_journals_and_undoes_in_bounded_records() {
    let r = registry();
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let (s, coast) = coast_session(&dir);
    let mut s = s.with_edit_limit(MAX_PAYLOAD).unwrap();
    for x in [10.0, 13.0, 16.0, 19.0, 22.0] {
        assert_eq!(call(&r, &mut s, "brush.stroke", stroke(coast, &across(30, x))).unwrap().value["saved"], true);
    }
    let strokes: Vec<u64> = painted_in(&s, coast).entries.iter().map(|e| e.id().raw()).collect();
    let o = coast.raw();
    let mut bounds = Vec::new();
    let mut hashes = vec![hash(&s)];
    let edits: [(&str, Value); 6] = [
        ("stroke.delete", json!({ "object": o, "stroke": strokes[2] })),
        ("stroke.reshape", json!({ "object": o, "stroke": strokes[1], "offset": [1.5, 0.0] })),
        ("stroke.restyle", json!({ "object": o, "stroke": strokes[3], "seed": 99 })),
        ("history.undo", json!({})),
        ("history.undo", json!({})),
        ("history.redo", json!({})),
    ];
    for (name, params) in edits {
        let before = painted_in(&s, coast);
        let out = call(&r, &mut s, name, params).unwrap();
        assert_eq!(out.value["saved"], true, "{name}: {}", out.value);
        let after = painted_in(&s, coast);
        let (chunks, refs) = changed_chunks(&before.outline, &after.outline);
        bounds.push((name, chunks, changed_entries(&before, &after), refs, before.outline != after.outline));
        hashes.push(hash(&s));
    }
    assert!(hashes.windows(2).all(|w| w[0] != w[1]), "every edit changed the coast");
    drop(s);
    fs.reboot();
    let groups = transaction_groups(&dir);
    let deep = &groups[groups.len() - bounds.len()..];
    for ((bytes, records, patches), (name, chunks, entries, refs, geometry)) in deep.iter().zip(&bounds) {
        assert!(!writes_whole(patches, coast), "{name}: a group wrote the coast whole");
        assert!(!geometry || chunk_patch(patches, coast), "{name}: the outline's change not by a chunk patch: {patches:?}");
        let bound = chunks + entries + 4096 + 64 * refs + 64 * records;
        assert!(*bytes <= bound, "{name}: {bytes} bytes against the bound {bound} ({chunks} of chunks, {entries} of entries, {refs} references)");
        assert!(bytes * 20 < MAX_PAYLOAD, "{name}: {bytes} bytes, past a twentieth of one record");
    }
    let (recovered, _) = Session::recover(owned(&dir), None, options()).unwrap();
    assert_eq!(hash(&recovered), *hashes.last().unwrap(), "the folder alone gives the last state");
}

/// E11's settle variant (P1b-T4, D130): on a coast of 60,000 vertices under 24 long strokes, its
/// oldest strokes (the coast's own fill among them) settled through `painted.settle`, the settle
/// undone and redone, each through the journal under an edit limit of one record, patches cut into
/// parts of 1 MiB. No group writes the coast whole: each writes `StackSettle` (the base's change,
/// the outline's renamed chunks and, for the undo, the strokes put back; never the strokes kept
/// above), within plan §5's journal bound (the chunks it changed, the base's chunks and runs, the
/// entries it writes, 4 KiB, 64 B per chunk reference and per record). The first settle writes the
/// new base whole, past one part, so its group crosses records; the folder alone recovers the last
/// state, and an undo torn inside its group recovers to the group before it.
#[test]
fn settling_a_large_coast_journals_undoes_and_redoes_in_bounded_records() {
    let r = registry();
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let part_bytes = 1 << 20;
    let (s, coast) = coast_session_with(&dir, 60_000, DurableOptions { rotate_records: 1 << 20, part_bytes, ..options() });
    let mut s = s.with_edit_limit(MAX_PAYLOAD).unwrap();
    // Long strokes, so the ones a settle keeps above outweigh the bound's overhead.
    for k in 0..24 {
        let samples: Vec<Sample> = (0..400)
            .map(|i| Sample {
                t_ms: 8.0 * i as f64,
                x: 10.0 + 0.4 * k as f64 + 0.1 * i as f64,
                y: -6.0 + 0.03 * i as f64,
                scale: 0.5,
                pressure: None,
                tilt: None,
                twist: None,
                tool: Tool::Mouse,
            })
            .collect();
        assert_eq!(call(&r, &mut s, "brush.stroke", stroke(coast, &samples)).unwrap().value["saved"], true);
    }
    let empty = Outline::empty();
    let mut bounds = Vec::new();
    let mut hashes = vec![hash(&s)];
    let o = coast.raw();
    for (name, params) in [("painted.settle", json!({ "object": o, "keep_latest": 16 })), ("history.undo", json!({})), ("history.redo", json!({}))] {
        let before = painted_in(&s, coast);
        let out = call(&r, &mut s, name, params).unwrap();
        assert_eq!(out.value["saved"], true, "{name}: {}", out.value);
        let after = painted_in(&s, coast);
        let (chunks, refs) = changed_chunks(&before.outline, &after.outline);
        let base = |p: &Painted| p.base.as_ref().map_or(&empty, |b| &b.outline).clone();
        let (base_chunks, base_refs) = changed_chunks(&base(&before), &base(&after));
        let runs = after.base.as_ref().filter(|_| before.base != after.base).map_or(0, |b| serde_json::to_vec(&b.runs).unwrap().len());
        let kept: usize = after.entries.iter().filter(|e| before.entries.contains(e)).map(|e| serde_json::to_vec(e).unwrap().len()).sum();
        bounds.push((name, chunks + base_chunks + runs, changed_entries(&before, &after), refs + base_refs, kept));
        hashes.push(hash(&s));
    }
    assert!(hashes.windows(2).all(|w| w[0] != w[1]), "every step changed the coast");
    assert_eq!(hashes[3], hashes[1], "redo gives the settled coast");
    // An undo torn inside its group: not acknowledged.
    fs.inject(fs.ops(), Fault::TornWrite { keep: 600 });
    assert!(call(&r, &mut s, "history.undo", json!({})).is_err(), "a torn group is not acknowledged");
    drop(s);
    fs.reboot();
    let groups = transaction_groups(&dir);
    let settles = &groups[groups.len() - bounds.len()..];
    for ((bytes, records, patches), (name, chunks, entries, refs, kept)) in settles.iter().zip(&bounds) {
        assert!(!writes_whole(patches, coast), "{name}: a group wrote the coast whole");
        assert!(patches.iter().any(|p| matches!(p, Patch::StackSettle { id, .. } if *id == coast)), "{name}: not a settle record: {patches:?}");
        let bound = chunks + entries + 4096 + 64 * refs + 64 * records;
        eprintln!(
            "settle variant, {name}: {bytes} bytes in {records} records, bound {bound} ({chunks} of chunks, {entries} of entries, {refs} references; {kept} kept above)"
        );
        assert!(
            *bytes <= bound,
            "{name}: {bytes} bytes against the bound {bound} ({chunks} of chunks, {entries} of entries, {refs} references; {kept} kept above)"
        );
        assert!(bytes + kept > bound, "{name}: the strokes kept above ({kept} bytes) are within the bound's overhead, so this would not see them written");
    }
    assert!(settles[0].1 >= 2, "the first settle's group crosses records: {} records", settles[0].1);
    let (recovered, rec) = Session::recover(owned(&dir), None, options()).unwrap();
    assert!(rec.torn_tail, "the torn group was dropped");
    assert_eq!(hash(&recovered), *hashes.last().unwrap(), "the folder alone gives the last acknowledged state");
}

/// E11's deep-edit variant with a deep, large suffix (review of T3, P2; D128): a stroke restyled
/// under thirty long ones, the restyle undone, another stroke deleted under them, the deletion
/// undone and redone. Each changes one entry (replaced, taken out or put back) and the outline's
/// chunks it changed, so §5's journal bound allows those and the overhead, not the strokes above
/// them: `format`'s `StackEntryEdit`.
#[test]
fn a_deep_edit_under_many_long_strokes_journals_only_the_entry_it_changed() {
    let r = registry();
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let (mut s, coast) = coast_session_of(&dir, 15_000);
    for k in 0..30 {
        let samples: Vec<Sample> = (0..400)
            .map(|i| Sample {
                t_ms: 8.0 * i as f64,
                x: 10.0 + 0.4 * k as f64 + 0.1 * i as f64,
                y: -6.0 + 0.03 * i as f64,
                scale: 0.5,
                pressure: None,
                tilt: None,
                twist: None,
                tool: Tool::Mouse,
            })
            .collect();
        assert_eq!(call(&r, &mut s, "brush.stroke", stroke(coast, &samples)).unwrap().value["saved"], true);
    }
    let first = painted_in(&s, coast);
    let (bottom, second) = (first.entries[1].id().raw(), first.entries[2].id().raw());
    let suffix: usize = first.entries[2..].iter().map(|e| serde_json::to_vec(e).unwrap().len()).sum();
    let mut bounds = Vec::new();
    for (name, params) in [
        ("stroke.restyle", json!({ "object": coast.raw(), "stroke": bottom, "seed": 4242 })),
        ("history.undo", json!({})),
        ("stroke.delete", json!({ "object": coast.raw(), "stroke": second })),
        ("history.undo", json!({})),
        ("history.redo", json!({})),
    ] {
        let before = painted_in(&s, coast);
        let out = call(&r, &mut s, name, params).unwrap();
        if name == "stroke.restyle" {
            assert_eq!(out.value["replayed"], json!(false), "a restyle that keeps the body");
        }
        let after = painted_in(&s, coast);
        assert_ne!(before, after, "{name} changed nothing");
        let (chunks, refs) = changed_chunks(&before.outline, &after.outline);
        bounds.push((name, chunks, changed_entries(&before, &after), refs));
    }
    drop(s);
    fs.reboot();
    let groups = transaction_groups(&dir);
    for ((bytes, records, patches), (name, chunks, entries, refs)) in groups[groups.len() - bounds.len()..].iter().zip(&bounds) {
        assert!(!writes_whole(patches, coast), "{name} wrote the coast whole");
        let bound = chunks + entries + 4096 + 64 * refs + 64 * records;
        assert!(*bytes <= bound, "{name}: {bytes} bytes against the bound {bound} ({chunks} of chunks, {entries} of the one entry changed, {refs} references)");
        assert!(*bytes * 4 < suffix, "{name}: {bytes} bytes, against the {suffix} of the strokes above it");
    }
}

/// What one run of [`kill_test_with_chunk_patches`] did.
#[derive(Debug, Default)]
struct ChunkReport {
    kills: usize,
    faults: usize,
    /// Acknowledged edits that wrote the coast by a chunk patch.
    chunked: usize,
    /// Recoveries that gave the edit in doubt at the kill, not the one acknowledged before it.
    unconfirmed: usize,
    torn: usize,
    /// Groups writing the coast whole (the fallback), seen in the folder at the recoveries.
    whole: usize,
    /// Acknowledged deep edits (a restyle, a delete, a delete's undo) (P1b-T3).
    deep: usize,
    /// Groups holding a `StackEntryEdit` (D128) that a recovery replayed from the folder: all, the
    /// inserts (a delete's undo) among them, those in several records (parts), and those first
    /// after the checkpoint the recovery started from.
    entry_edits: usize,
    replaces: usize,
    inserts: usize,
    entry_edits_in_parts: usize,
    entry_edits_after_checkpoint: usize,
    /// Acknowledged settles (P1b-T4, D130), and groups holding a `StackSettle` that a recovery
    /// replayed: settles, their undos (the strokes put back), and those in several records.
    settles: usize,
    settle_records: usize,
    unsettles: usize,
    settle_records_in_parts: usize,
    /// Recoveries whose first group after their checkpoint is a settle or its undo.
    settle_records_after_checkpoint: usize,
}

/// The deletes one seed of [`kill_test_with_chunk_patches`] runs at most (review of T3, round 4):
/// each replays the stack from its fill, about 0.3 s on the lake coast, so the rest are restyles,
/// which keep the body and replay nothing.
const DEEP_DELETES: usize = 1;

/// The settles one seed runs at most (P1b-T4). A settle folds from the base (the stack is too
/// shallow for a checkpoint below its candidates), about the cost of a delete, so a seed runs a
/// delete (even seeds) or a settle (odd seeds), not both: the per-seed time stays a delete's.
const SETTLES: usize = 1;

/// One seed of [`kill_test_with_chunk_patches`]: strokes added and taken away (inline and drawn),
/// undos and redos on a coast of 3,000 vertices with a lake and an island, a quarter of the
/// strokes moving the lake ([`MovesTheLake`]: the whole-object fallback, in their commits, undos
/// and redos), each acknowledged edit's map kept; `kills` times,
/// a fault armed a few file operations ahead (a crash, a torn write, a failed sync or rename, a full
/// disk), the edits run until it fires, a power cut by either reboot model, and a recovery from
/// the folder alone, which must give the last acknowledged map or, when the edit in doubt at the
/// kill reached the disk, that edit's (the session's own view of it). Rotations every 24 records
/// publish checkpoints among the edits, and on odd seeds every patch is cut into parts of
/// [`SMALL_PARTS`] bytes, chunk patches included. Deep edits among them (P1b-T3, D128): a stroke
/// under others restyled or deleted ([`DEEP_DELETES`] a seed), and a delete undone at once (an
/// insert), each a `StackEntryEdit`; none refused with no fault fired, each leaving the whole stack
/// it must (from the stack before and the command), and each recovery the stack it recovered.
/// Settles among them (P1b-T4, D130): on odd seeds a `painted.settle` of all but the latest two in
/// the delete's place, a `StackSettle` leaving the stack's latest strokes, in a fault-free start
/// (three strokes that keep the lake, the settle, on seeds of 3 mod 4 its undo putting the stack
/// back exactly, then the power cut), so recoveries replay a settle and its undo, each in parts and
/// first after a checkpoint (review of T4, P3).
fn run_chunk_patches(seed: u64, kills: usize) -> Result<ChunkReport, String> {
    let r = registry();
    let mut rng = Rng(seed);
    let part_bytes = if seed % 2 == 1 { SMALL_PARTS } else { options().part_bytes };
    let durable = || DurableOptions { part_bytes, ..options() };
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let (s, coast) = session_of(&dir, &|bk| lake_coast(bk, 3_000), durable());
    let mut session = Some(s.with_stroke_evaluator(Arc::new(MovesTheLake)));
    let mut acked = session.as_ref().and_then(hash);
    // The stack of the last acknowledged map, and of the map in doubt (review of T3, round 4).
    let mut acked_stack = session.as_ref().map(|s| painted_in(s, coast).entries);
    let mut report = ChunkReport::default();
    // The deletes this seed may still run (the gate runs 1,000 seeds).
    let (mut deletes, mut settles) = if seed.is_multiple_of(2) { (DEEP_DELETES, 0) } else { (0, SETTLES) };
    // The seeds that settle start fault-free (review of T4, P3): three strokes, the settle, on seeds
    // of 3 mod 4 its undo, then the power cut. The recovery then replays the settle (first after the
    // attach's checkpoint, in parts), or its undo (first after the checkpoint the settle's records
    // made due before it), and the faults follow.
    let mut script: Vec<u64> = match settles {
        0 => Vec::new(),
        _ if seed % 4 == 3 => vec![0, 0, 0, 11, 12],
        _ => vec![0, 0, 0, 11],
    };
    for kill in 0..kills {
        let mut s = session.take().ok_or("no session")?;
        let fired = fs.fired().len();
        let prologue = !script.is_empty();
        if !prologue {
            fs.inject(fs.ops() + rng.below(160), random_fault(&mut rng));
        }
        let mut in_doubt = acked;
        let mut in_doubt_stack = acked_stack.clone();
        // The stroke the last edit deleted, where it was, and the stack before it, while that edit
        // is the last one.
        let mut deleted: Option<(u64, usize, Vec<Entry>)> = None;
        // The stack before the prologue's settle, for its undo.
        let mut unsettled: Option<Vec<Entry>> = None;
        for _ in 0..12 {
            let before = s.map().map(|m| m.object(coast).map(|o| o.content().clone()));
            let x = 2.0 + rng.below(40) as f64;
            // A delete is undone (an insert) at once.
            let mut pick = if prologue {
                if script.is_empty() {
                    break;
                }
                script.remove(0)
            } else if deleted.is_some() {
                10
            } else {
                rng.below(11)
            };

            // A stroke under the top one, for a deep edit, and its place.
            let stack = painted_in(&s, coast).entries;
            let under = (stack.len() > 2).then(|| {
                let k = 1 + rng.below(stack.len() as u64 - 2) as usize;
                (stack[k].id().raw(), k)
            });
            let undoes = pick == 10 && deleted.is_some();
            if (pick == 9 || pick == 10) && !undoes && deletes == 0 {
                pick = if settles > 0 && stack.len() > 2 { 11 } else { 8 };
            }
            let deep = pick >= 8;
            let new_seed = rng.below(1000);
            // What a deep edit must leave in the stack, from the stack before and the command
            // (not through a patch): the whole stack, every entry.
            let expect: Option<(&str, Vec<Entry>)> = match (pick, under) {
                (10, _) if undoes => deleted.as_ref().map(|(_, _, before)| ("put back", before.clone())),
                (12, _) => unsettled.clone().map(|before| ("unsettled", before)),
                (8, Some((_, k))) => {
                    let mut e = stack.clone();
                    let mut c = e[k].to_content();
                    match &mut c {
                        EntryContent::Ribbon(r) => r.seed = Seed(new_seed),
                        EntryContent::Polygon(p) => p.seed = Seed(new_seed),
                    }
                    e[k] = Entry::new(c).unwrap();
                    Some(("restyled", e))
                }
                (9 | 10, Some((_, k))) => {
                    let mut e = stack.clone();
                    e.remove(k);
                    Some(("deleted", e))
                }
                _ => None,
            };
            let refused = |e: fantasymapcraft_engine::Refusal| format!("{e:?}");
            let result: Result<bool, String> = match pick {
                12 => call(&r, &mut s, "history.undo", json!({})).map(|o| o.value["saved"] == true).map_err(refused),
                11 => {
                    settles -= 1;
                    match call(&r, &mut s, "painted.settle", json!({ "object": coast.raw(), "keep_latest": 2 })) {
                        Ok(o) => {
                            let n = o.value["settled"].as_u64().unwrap_or(0) as usize;
                            let entries = painted_in(&s, coast).entries;
                            if o.value["saved"] == true && entries[..] != stack[n.min(stack.len())..] {
                                return Err(format!("seed {seed}, kill {kill}: the stack is not the one settled ({n} of {})", stack.len()));
                            }
                            report.settles += usize::from(o.value["saved"] == true);
                            Ok(o.value["saved"] == true)
                        }
                        // The settle-time check may refuse a coast the lake-moving strokes stored
                        // otherwise than their fold (B.5.3): said by name, nothing changed.
                        Err(e) if fantasymapcraft_base::Explain::message(&e).english().contains("could not be settled") => Err(format!("{e:?}")),
                        Err(e) if fs.fired().len() > fired => Err(format!("{e:?}")),
                        Err(e) => return Err(format!("seed {seed}, kill {kill}: a settle was refused with no fault: {e:?}")),
                    }
                }
                10 if undoes => call(&r, &mut s, "history.undo", json!({})).map(|o| o.value["saved"] == true).map_err(refused),
                8..=10 if under.is_none() => Err("no stroke under the top".to_owned()),
                8 => call(&r, &mut s, "stroke.restyle", json!({ "object": coast.raw(), "stroke": under.map(|u| u.0), "seed": new_seed }))
                    .map(|o| o.value["saved"] == true)
                    .map_err(refused),
                9 | 10 => {
                    deletes -= 1;
                    call(&r, &mut s, "stroke.delete", json!({ "object": coast.raw(), "stroke": under.map(|u| u.0) }))
                        .map(|o| o.value["saved"] == true)
                        .map_err(refused)
                }
                0..=3 => {
                    let mut params = stroke(coast, &across(24, x));
                    params["mode"] = json!(if rng.below(3) == 0 && !prologue { "remove" } else { "add" });
                    // The prologue's strokes keep the lake where it is (a seed not a multiple of 4).
                    if prologue {
                        params["seed"] = json!(4 * rng.below(1000) + 1);
                    }
                    call(&r, &mut s, "brush.stroke", params).map(|o| o.value["saved"] == true).map_err(refused)
                }
                4 => {
                    let start = StrokeStart {
                        target: StrokeTarget::Object(coast),
                        brush: BrushRef { id: BrushId::new("land-rough").unwrap(), version: 1 },
                        mode: Mode::Add,
                        device: Device::Mouse,
                        seed: None,
                        roughness: None,
                    };
                    let committed = StrokeSession::begin(&mut s, start, &Authority::without_files(Caller::Ui)).and_then(|mut drawn| {
                        for chunk in across(24, x).chunks(6) {
                            drawn.push(&mut s, chunk)?;
                        }
                        drawn.seal(&mut s)
                    });
                    match committed {
                        Ok(_) => match s.settle().as_slice() {
                            [Settled::Committed(c)] => Ok(c.outcome.value["saved"] == true),
                            other => Err(format!("{other:?}")),
                        },
                        Err(e) => Err(format!("{e:?}")),
                    }
                }
                5 | 6 => call(&r, &mut s, "history.undo", json!({})).map(|o| o.value["saved"] == true).map_err(refused),
                _ => call(&r, &mut s, "history.redo", json!({})).map(|o| o.value["saved"] == true).map_err(refused),
            };
            in_doubt = s.view().0.map(|m| m.semantic_hash().0);
            in_doubt_stack = s.view().0.and_then(|m| m.object(coast)).and_then(|o| match o.payload() {
                Payload::Painted { painted, .. } => Some(painted.entries.clone()),
                _ => None,
            });
            if fs.fired().len() > fired {
                break;
            }
            // A deep edit is never refused with no fault fired (review of T3, round 4: nor for its
            // memory).
            if let (Some((what, _)), Err(e)) = (&expect, &result) {
                return Err(format!("seed {seed}, kill {kill}: a deep edit (stroke {what}) was refused with no fault: {e}"));
            }
            let saved = matches!(result, Ok(true));
            unsettled = match pick {
                11 if saved => Some(stack.clone()),
                _ if saved => None,
                _ => unsettled,
            };
            deleted = match (&expect, under) {
                (Some(("deleted", _)), Some((id, k))) if saved => Some((id, k, stack.clone())),
                _ if saved => None,
                _ => deleted,
            };
            if saved && let Some((what, expected)) = &expect {
                let entries = painted_in(&s, coast).entries;
                if entries != *expected {
                    let ids = |e: &[Entry]| e.iter().map(|e| e.id().raw()).collect::<Vec<_>>();
                    return Err(format!("seed {seed}, kill {kill}: the stack is not the one {what}: {:?} against {:?}", ids(&entries), ids(expected)));
                }
            }
            match result {
                Ok(true) => {
                    acked = hash(&s);
                    acked_stack = Some(painted_in(&s, coast).entries);
                    let after = s.map().map(|m| m.object(coast).map(|o| o.content().clone()));
                    report.chunked += usize::from(after != before);
                    report.deep += usize::from(deep && after != before);
                }
                Ok(false) => return Err(format!("seed {seed}, kill {kill}: an edit not saved with no fault")),
                // A refusal with no fault (nothing to undo or redo, a stroke with no effect).
                Err(_) => {}
            }
        }
        report.faults += usize::from(fs.fired().len() > fired);
        drop(s);
        let outcome = if rng.below(2) == 0 { Outcome::LoseUnsynced } else { Outcome::Seeded(rng.next_u64()) };
        fs.reboot_with(outcome);
        report.kills += 1;
        let (recovered, rec) = Session::recover(owned(&dir), Some(development(MapKind::World).unwrap()), durable())
            .map_err(|e| format!("seed {seed}, kill {kill}: recover: {e}"))?;
        report.torn += usize::from(rec.torn_tail);
        let groups = transaction_groups(&dir);
        report.whole += groups.iter().filter(|(_, _, p)| writes_whole(p, coast)).count();
        let entry_edit = |p: &[Patch]| p.iter().any(|p| matches!(p, Patch::StackEntryEdit { id, .. } if *id == coast));
        report.entry_edits += groups.iter().filter(|(_, _, p)| entry_edit(p)).count();
        report.replaces += groups.iter().filter(|(_, _, p)| p.iter().any(|p| matches!(p, Patch::StackEntryEdit { entry: Some(_), insert: false, .. }))).count();
        report.inserts += groups.iter().filter(|(_, _, p)| p.iter().any(|p| matches!(p, Patch::StackEntryEdit { insert: true, .. }))).count();
        report.entry_edits_in_parts += parted_groups(&dir).iter().filter(|p| entry_edit(p)).count();
        report.entry_edits_after_checkpoint += usize::from(groups.first().is_some_and(|(_, _, p)| entry_edit(p)));
        let settle = |p: &[Patch], undo: bool| p.iter().any(|p| matches!(p, Patch::StackSettle { id, settled, .. } if *id == coast && (*settled == 0) == undo));
        report.settle_records += groups.iter().filter(|(_, _, p)| settle(p, false)).count();
        report.unsettles += groups.iter().filter(|(_, _, p)| settle(p, true)).count();
        report.settle_records_in_parts += parted_groups(&dir).iter().filter(|p| settle(p, false) || settle(p, true)).count();
        report.settle_records_after_checkpoint += usize::from(groups.first().is_some_and(|(_, _, p)| settle(p, false) || settle(p, true)));
        let got = hash(&recovered);
        if got != acked && got != in_doubt {
            return Err(format!("seed {seed}, kill {kill}: the recovery is neither the last acknowledged map nor the edit in doubt (FMC_KILL_SEED={seed})"));
        }
        // The recovered stack, entry by entry, is the live one it recovered (review of T3, round 4).
        let stack = Some(painted_in(&recovered, coast).entries);
        if stack != if got == acked { acked_stack.clone() } else { in_doubt_stack } {
            return Err(format!("seed {seed}, kill {kill}: the recovered stack is not the live one it recovered (FMC_KILL_SEED={seed})"));
        }
        acked_stack = stack;
        report.unconfirmed += usize::from(got != acked);
        acked = got;
        session = Some(recovered.with_packs([test_pack(), development_pack().unwrap()]).with_stroke_evaluator(Arc::new(MovesTheLake)));
    }
    Ok(report)
}

/// The kill test of chunk patches (P1b-D3b): [`run_chunk_patches`] over `FMC_KILL_SEEDS` seeds (4 by
/// default, 1,000 in the gate's durability run), 12 kills each; with its coverage asserted at the
/// default count: faults fired, chunk patches were acknowledged, recoveries dropped torn
/// tails, and the whole-object fallback was written; and deep edits' `StackEntryEdit` records
/// (D128) were replayed by recoveries, an insert among them, one in parts and one first after a
/// checkpoint.
#[test]
fn kill_test_with_chunk_patches() {
    let (seeds, coverage) = seeds("FMC_KILL_SEEDS", 4);
    let mut total = ChunkReport::default();
    for seed in seeds {
        let report = with_deadline(limit(120), &format!("engine kill test of chunk patches, seed {seed}"), move || run_chunk_patches(seed, 12))
            .unwrap_or_else(|e| panic!("{e}"));
        total.kills += report.kills;
        total.faults += report.faults;
        total.chunked += report.chunked;
        total.unconfirmed += report.unconfirmed;
        total.torn += report.torn;
        total.whole += report.whole;
        total.deep += report.deep;
        total.entry_edits += report.entry_edits;
        total.replaces += report.replaces;
        total.inserts += report.inserts;
        total.entry_edits_in_parts += report.entry_edits_in_parts;
        total.entry_edits_after_checkpoint += report.entry_edits_after_checkpoint;
        total.settles += report.settles;
        total.settle_records += report.settle_records;
        total.unsettles += report.unsettles;
        total.settle_records_in_parts += report.settle_records_in_parts;
        total.settle_records_after_checkpoint += report.settle_records_after_checkpoint;
    }
    eprintln!("engine kill test of chunk patches: {total:?}");
    if coverage {
        assert!(
            total.faults > 0 && total.chunked > 0 && total.torn > 0 && total.whole > 0,
            "faults fired, chunk patches were acknowledged, torn tails dropped, the whole-object fallback written: {total:?}"
        );
        // P1b-T3 (D128): deep edits acknowledged, and their records replayed by recoveries:
        // replaces and inserts among them, in parts, and first after a checkpoint.
        assert!(
            total.deep > 0
                && total.entry_edits > 0
                && total.replaces > 0
                && total.inserts > 0
                && total.entry_edits_in_parts > 0
                && total.entry_edits_after_checkpoint > 0,
            "stack entry edits crossed recovery, an insert, in parts and after a checkpoint: {total:?}"
        );
        // P1b-T4 (D130; review of T4, P3): settles acknowledged, and their records replayed by
        // recoveries: settles and their undos, in parts, and one first after a checkpoint.
        assert!(
            total.settles > 0
                && total.settle_records > 0
                && total.unsettles > 0
                && total.settle_records_in_parts > 0
                && total.settle_records_after_checkpoint > 0,
            "settles crossed recovery, undone, in parts and after a checkpoint: {total:?}"
        );
    }
}

/// #359: a cheap synthetic coast crossing the old document cap survives detached/attached saves
/// and recovery from a forced checkpoint rotation.
/// Crenellations avoid the measurement map's expensive boolean construction.
#[test]
fn a_map_past_the_old_entry_limit_attaches_saves_and_recovers() {
    let fs = MemFs::new();
    let dir = fs.dir("recovery-large");
    let mut bk = Bookkeeping::default();
    let map = new_map(MapKind::World, &mut bk);
    let content = coast(&mut bk, 360_000);
    let (map, _) = add(&map, CoreKind::WorldLand, content, &mut bk);
    let document = serde_json::to_vec(&map).unwrap();
    assert!(document.len() > 32 << 20, "the regression must cross the former entry cap: {}", document.len());
    drop(document);
    let expected = map.semantic_hash();
    let mut session = Session::with_map(map, None).unwrap();
    // With no recovery folder, saving must use the format defaults too.
    session.save_to(&super::target(&fs), &super::stamp()).unwrap();
    let bytes = super::user_file(&fs).unwrap();
    let file = Session::from_bundle(&bytes, None, &fantasymapcraft_format::BundleLimits::default()).unwrap();
    assert_eq!(file.map().unwrap().semantic_hash(), expected);
    drop(file);
    drop(bytes);

    session.attach(owned(&dir), DurableOptions { rotate_records: 1, ..options() }).unwrap();
    let before = open(&owned(&dir)).unwrap().unwrap().head.watermark;
    call(&registry(), &mut session, "map.set_title", json!({ "title": "Rotated large map" })).unwrap();
    assert!(open(&owned(&dir)).unwrap().unwrap().head.watermark > before, "the large map was checkpointed after the edit");
    let expected = session.map().unwrap().semantic_hash();
    let saved = session.save_to(&super::target(&fs), &super::stamp()).unwrap();
    let bytes = super::user_file(&fs).unwrap();
    let file = Session::from_bundle(&bytes, None, &fantasymapcraft_format::BundleLimits::default()).unwrap();
    assert_eq!(file.map().unwrap().semantic_hash(), expected);
    drop(file);
    drop(bytes);
    drop(session);
    fs.reboot();
    let (recovered, report) = Session::recover(owned(&dir), None, options()).unwrap();
    assert_eq!(recovered.map().unwrap().semantic_hash(), expected);
    assert_eq!(report.saved_at, Some(saved.watermark));
}
