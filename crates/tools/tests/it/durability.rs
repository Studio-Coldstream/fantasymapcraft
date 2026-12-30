use super::*;
use fantasymapcraft_base::{ObjectId, WallClock, io::OwnedDir};
use fantasymapcraft_doc::{Bookkeeping, ObjectContent};
use fantasymapcraft_engine::{DurableOptions, EDIT_HEADER};
use fantasymapcraft_format::parts::stored_len;
use fantasymapcraft_format::patch::MAX_PATCH_BYTES;
use fantasymapcraft_format::{Build, Patch, Stamp};
use fantasymapcraft_testkit::memfs::MemFs;
use std::sync::Arc;

#[derive(Debug)]
struct Clock;
impl WallClock for Clock {
    fn unix_ms(&self) -> i64 {
        0
    }
}
pub(super) fn options() -> DurableOptions {
    DurableOptions::new(Stamp::new("tools-test", 0, 0).unwrap(), Arc::new(Clock))
}
pub(super) fn owned(fs: &MemFs) -> OwnedDir {
    OwnedDir::new(Box::new(fs.dir("recovery")))
}

// A long crenellated coast, generated here. Ring canonicalization is handled by geom;
// the resulting own polygon and spans are serialized in brush-model's documented wire format.
fn coast(vertices: usize) -> (Session, u64) {
    let (s, ids) = coasts(&[vertices]);
    (s, ids[0])
}

/// A session with one coast object of each of `sizes` vertices (each painted over a square of its
/// own, keeping its ids), in order.
fn coasts(sizes: &[usize]) -> (Session, Vec<u64>) {
    let mut s = session();
    let ids: Vec<u64> = (0..sizes.len()).map(|k| fill(&mut s, json!([[[20 * k, 0], [20 * k + 10, 0], [20 * k + 10, 10], [20 * k, 10]]]))).collect();
    let mut map = s.map().unwrap().clone();
    for (&id, &vertices) in ids.iter().zip(sizes) {
        let mut value = serde_json::to_value(map.object(ObjectId::from_raw(id).unwrap()).unwrap().content()).unwrap();
        let mut points = vec![
            fantasymapcraft_geom::GridPoint::new(0, 0),
            fantasymapcraft_geom::GridPoint::new(1_000_000, 0),
            fantasymapcraft_geom::GridPoint::new(1_000_000, 1_000_000),
        ];
        for i in (0..vertices).rev() {
            points.push(fantasymapcraft_geom::GridPoint::new(i as i64 * 3, 900_000 + (i % 2) as i64 * 1000));
        }
        let ring = fantasymapcraft_geom::Ring::new(points, &fantasymapcraft_base::Limits::default()).unwrap();
        let polygon = fantasymapcraft_geom::Polygon::new(ring, []);
        let points = polygon.outer().points().iter().map(|p| json!([p.x, p.y])).collect::<Vec<_>>();
        let painted = &mut value["payload"]["painted"]["painted"];
        let owner = painted["outline"]["spans"][0][0]["owner"].clone();
        let region = json!([{"outer":points,"holes":[]}]);
        painted["entries"][0]["polygon"]["body"] = region.clone();
        painted["outline"]["region"] = region;
        painted["outline"]["spans"] =
            json!([points.iter().enumerate().map(|(i, p)| json!({"from":p,"owner":owner,"segment":i,"t":[0.0,1.0]})).collect::<Vec<_>>()]);
        let content: ObjectContent = serde_json::from_value(value).unwrap();
        map = map.with_object(ObjectId::from_raw(id).unwrap(), content, &mut Bookkeeping::default()).unwrap();
    }
    (Session::with_map(map, None).unwrap(), ids)
}
/// What the undo of deleting `ids` costs against the edit limit, by the exact journal codec: the
/// patches History writes for it (`format::diff` back from the map without them), each as its
/// records (`stored_len`), and the header every edit is counted with.
fn undo_cost(s: &Session, ids: &[u64]) -> usize {
    let map = s.map().unwrap();
    let without = ids.iter().fold(map.clone(), |m, &id| m.without_object(ObjectId::from_raw(id).unwrap()).unwrap());
    let patches = fantasymapcraft_format::diff(&without, map).unwrap();
    assert!(patches.iter().any(|p| matches!(p, Patch::Locked { .. })), "the undo unlocks and locks again");
    patches.iter().map(|p| stored_len(p.encode(Build::CURRENT).unwrap().len(), MAX_PATCH_BYTES)).sum::<usize>() + EDIT_HEADER
}
fn size(s: &mut Session, id: u64) -> usize {
    call(&fantasymapcraft_tools::registry().unwrap(), s, "object.describe", json!({"id":id})).unwrap().value["restore_bytes"].as_u64().unwrap() as usize
}
/// An object whose restore would pass the session's edit limit is refused before anything is
/// staged or written, saying both sizes. The limit is one record here, so the object stays small
/// enough to build; the default, a journal group's payload, is checked the same way.
#[test]
fn deleting_an_object_too_large_to_restore_is_refused_before_it_is_journalled() {
    let (s, id) = coast(180_000);
    let mut s = s.with_edit_limit(MAX_PATCH_BYTES).unwrap();
    let bytes = size(&mut s, id);
    assert!(bytes > MAX_PATCH_BYTES);
    let fs = MemFs::new();
    s.attach(owned(&fs), options()).unwrap();
    let before = hash(&s);
    let ops = fs.ops();
    let r = fantasymapcraft_tools::registry().unwrap();
    for caller in [Caller::Ui, Caller::Cli, Caller::Mcp, Caller::Agent] {
        let error = r.invoke(&mut s, "object.delete", json!({"ids":[id]}), &Authority::without_files(caller), &CancelToken::new(), &NoProgress).unwrap_err();
        use fantasymapcraft_base::Explain;
        let message = error.error.message().english();
        assert!(message.contains(&bytes.to_string()) && message.contains(&MAX_PATCH_BYTES.to_string()));
        assert_eq!(hash(&s), before);
        assert_eq!(s.pending().count(), 0, "oversized deletion must not enter the pending queue");
        assert_eq!(fs.ops(), ops, "refusal must not touch the recovery folder");
    }
}
// No undo or redo before the restart, so only the deletion's own journal write can carry it.
#[test]
fn a_deletion_alone_recovers_from_the_recovery_folder() {
    let (mut s, id) = coast(130_000);
    let fs = MemFs::new();
    s.attach(owned(&fs), options()).unwrap();
    let before = hash(&s);
    call(&fantasymapcraft_tools::registry().unwrap(), &mut s, "object.delete", json!({"ids":[id]})).unwrap();
    let deleted = hash(&s);
    assert_ne!(deleted, before);
    drop(s);
    fs.reboot();
    let (recovered, _) = Session::recover(owned(&fs), None, options()).unwrap();
    assert_eq!(hash(&recovered), deleted);
}
#[test]
fn a_deleted_object_and_its_undo_recover_from_the_recovery_folder() {
    let (mut s, id) = coast(130_000);
    let bytes = size(&mut s, id);
    assert!(bytes < MAX_PATCH_BYTES && bytes > MAX_PATCH_BYTES * 3 / 4, "near one record: {bytes}");
    // Cross-check the advertised count with the exact journal patch codec, over what the undo
    // writes.
    assert_eq!(undo_cost(&s, &[id]), bytes);
    let fs = MemFs::new();
    s.attach(owned(&fs), options()).unwrap();
    let before = hash(&s);
    let r = fantasymapcraft_tools::registry().unwrap();
    call(&r, &mut s, "object.delete", json!({"ids":[id]})).unwrap();
    let deleted = hash(&s);
    assert_ne!(deleted, before);
    // Undo before killing, then redo: history is process-local; recovery must not need it.
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    drop(s);
    fs.reboot();
    let (recovered, _) = Session::recover(owned(&fs), None, options()).unwrap();
    assert_eq!(hash(&recovered), deleted);
    drop(recovered);
    // A separate interrupted session ends immediately after undo, leaving only the folder.
    let (mut s, id) = coast(130_000);
    let fs = MemFs::new();
    s.attach(owned(&fs), options()).unwrap();
    let before = hash(&s);
    call(&r, &mut s, "object.delete", json!({"ids":[id]})).unwrap();
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    drop(s);
    fs.reboot();
    let (s, _) = Session::recover(owned(&fs), None, options()).unwrap();
    assert_eq!(hash(&s), before);
}

/// TL1's prerequisite (P1b-D3a): a coast whose restore is past one journal record is deleted, and
/// the deletion undone, redone and undone again, each through one group whose patch crosses
/// several records; the folder alone recovers the last, also after a crash that tears the group
/// of an undo, which recovers to the deletion before it.
#[test]
fn a_coast_past_one_record_is_deleted_and_restored_through_multi_record_groups() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let (mut s, id) = coast(180_000);
    let bytes = size(&mut s, id);
    assert!(bytes > MAX_PATCH_BYTES, "the restore is past one record: {bytes}");
    assert_eq!(call(&r, &mut s, "object.describe", json!({"id":id})).unwrap().value["deletable"], true);
    let fs = MemFs::new();
    s.attach(owned(&fs), options()).unwrap();
    let before = hash(&s);
    call(&r, &mut s, "object.delete", json!({"ids":[id]})).unwrap();
    let deleted = hash(&s);
    assert_ne!(deleted, before);
    for (step, expected) in [("history.undo", before), ("history.redo", deleted), ("history.undo", before)] {
        let out = call(&r, &mut s, step, json!({})).unwrap();
        assert_eq!(out.value["saved"], true, "{step} is durable");
        assert_eq!(hash(&s), expected, "{step}");
    }
    drop(s);
    fs.reboot();
    let (mut s, _) = Session::recover(owned(&fs), None, options()).unwrap();
    assert_eq!(hash(&s), before, "the folder alone gives the coast back");
    // Deleted again, then an undo torn inside its first part: the group is dropped whole.
    call(&r, &mut s, "object.delete", json!({"ids":[id]})).unwrap();
    assert_eq!(hash(&s), deleted);
    fs.inject(fs.ops(), fantasymapcraft_testkit::memfs::Fault::TornWrite { keep: MAX_PATCH_BYTES / 2 });
    assert!(call(&r, &mut s, "history.undo", json!({})).is_err(), "the torn undo is not acknowledged");
    drop(s);
    fs.reboot();
    let (s, _) = Session::recover(owned(&fs), None, options()).unwrap();
    assert_eq!(hash(&s), deleted, "a torn group recovers to the group before it");
}

/// A batch's undo is one group, so its restores count together: objects each deletable alone are
/// refused together when their restores pass the limit, before anything is staged or written,
/// and each alone is still deleted.
#[test]
fn a_batch_whose_restores_together_pass_the_limit_is_refused_before_it_is_staged() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let (s, ids) = coasts(&[20_000, 20_000]);
    let probe = size(&mut s.clone(), ids[0]);
    let mut s = s.with_edit_limit(probe * 3 / 2).unwrap();
    for &id in &ids {
        assert_eq!(call(&r, &mut s, "object.describe", json!({"id":id})).unwrap().value["deletable"], true, "each alone is deletable");
    }
    let fs = MemFs::new();
    s.attach(owned(&fs), options()).unwrap();
    let (before, ops) = (hash(&s), fs.ops());
    let error = call(&r, &mut s, "object.delete", json!({"ids":ids})).unwrap_err();
    use fantasymapcraft_base::Explain;
    assert!(error.error.message().english().contains("together"), "{:?}", error.error);
    assert_eq!((hash(&s), s.pending().count(), fs.ops()), (before, 0, ops), "nothing staged or written");
    call(&r, &mut s, "object.delete", json!({"ids":[ids[0]]})).unwrap();
    call(&r, &mut s, "object.delete", json!({"ids":[ids[1]]})).unwrap();
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before, "each undone");
}

/// A deletion and its undo count the same bytes (PR #198's review): with the limit exactly what
/// the undo costs (as `object.describe` reports it for one object), one object or a batch of two
/// (whose undo is one edit, its header and locks counted once) is deleted and the deletion undone,
/// both saved; a byte less refuses the deletion, saying so, before anything is staged or written.
#[test]
fn a_deletion_whose_undo_costs_exactly_the_limit_is_undone_and_a_byte_less_is_refused() {
    let r = fantasymapcraft_tools::registry().unwrap();
    for sizes in [&[20_000][..], &[20_000, 12_000]] {
        let (mut s, ids) = coasts(sizes);
        let undo = undo_cost(&s, &ids);
        if let [id] = ids[..] {
            assert_eq!(size(&mut s, id), undo, "describe reports the undo's cost");
        }
        let mut fit = s.clone().with_edit_limit(undo).unwrap();
        let fs = MemFs::new();
        fit.attach(owned(&fs), options()).unwrap();
        let before = hash(&fit);
        assert_eq!(call(&r, &mut fit, "object.delete", json!({"ids":ids})).unwrap().value["saved"], true, "{sizes:?}");
        assert_ne!(hash(&fit), before);
        assert_eq!(call(&r, &mut fit, "history.undo", json!({})).unwrap().value["saved"], true, "{sizes:?}: the undo fits");
        assert_eq!(hash(&fit), before, "{sizes:?}");
        let mut short = s.with_edit_limit(undo - 1).unwrap();
        let fs = MemFs::new();
        short.attach(owned(&fs), options()).unwrap();
        let (before, ops) = (hash(&short), fs.ops());
        let error = call(&r, &mut short, "object.delete", json!({"ids":ids})).unwrap_err();
        use fantasymapcraft_base::Explain;
        let message = error.error.message().english();
        assert!(message.contains("restore bytes") && message.contains(&(undo - 1).to_string()), "{sizes:?}: {message}");
        assert_eq!((hash(&short), short.pending().count(), fs.ops()), (before, 0, ops), "{sizes:?}: nothing staged or written");
    }
}

/// The edit limit covers everything a combined deletion stages (R5 SC4 with P1b-D3a): a road, the
/// junction it shares, a fill (its tombstone cleared with it) and another fill's live instance (left
/// as a tombstone), deleted together. With the limit at exactly what undoing the whole deletion
/// costs by the exact codec (`format::diff` back, each patch as its records, and the header), the
/// deletion, its undo and its redo all commit, `saved: true`; at one byte less the deletion is
/// refused for the objects together, with nothing staged or written.
#[test]
fn a_combined_deletion_whose_undo_costs_exactly_the_limit_is_undone_and_a_byte_less_is_refused() {
    use crate::scatter::{forest, instances, island, rect};
    let r = fantasymapcraft_tools::registry().unwrap();
    let (mut s, _, _) = island();
    let road = |s: &mut Session, steps: Value, ends: Value| {
        call(&r, s, "route.draw", json!({"class":"road","steps":steps,"ends":ends})).unwrap().value["ids"]["object"].as_u64().unwrap()
    };
    road(&mut s, json!([[10, 20], [150, 20]]), json!({}));
    let north = road(&mut s, json!([[50, 50], [50, 20.2]]), json!({"last":{"snap":{}}}));
    let junction = s.map().unwrap().objects().iter().find(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::Junction(_))).unwrap().id().raw();
    let fill = call(&r, &mut s, "scatter.fill", forest(json!([rect(110.0, 110.0, 190.0, 190.0)]), 4)).unwrap().value["fill"].as_u64().unwrap();
    let other = call(&r, &mut s, "scatter.fill", forest(json!([rect(10.0, 110.0, 50.0, 190.0)]), 5)).unwrap().value["fill"].as_u64().unwrap();
    let tomb = *instances(&s, fill).keys().next().unwrap();
    call(&r, &mut s, "object.delete", json!({"ids":[tomb]})).unwrap();
    let live = *instances(&s, other).keys().next().unwrap();
    let ids = json!({"ids":[fill, north, junction, live]});
    // What the deletion leaves, and what History writes to undo and redo it, by the exact codec.
    let mut done = s.clone();
    let out = call(&r, &mut done, "object.delete", ids.clone()).unwrap();
    assert_eq!((out.value["tombstoned"].clone(), out.value["cleared"].clone()), (json!([live]), json!([tomb])), "{}", out.value);
    let cost = |from: &fantasymapcraft_doc::Map, to: &fantasymapcraft_doc::Map| {
        let patches = fantasymapcraft_format::diff(from, to).unwrap();
        patches.iter().map(|p| stored_len(p.encode(Build::CURRENT).unwrap().len(), MAX_PATCH_BYTES)).sum::<usize>() + EDIT_HEADER
    };
    let (before_map, after_map) = (s.map().unwrap().clone(), done.map().unwrap().clone());
    let (undo, redo) = (cost(&after_map, &before_map), cost(&before_map, &after_map));
    assert!(undo >= redo, "the undo is the larger edit here: {undo} against {redo}");

    let mut fit = s.clone().with_edit_limit(undo).unwrap();
    let fs = MemFs::new();
    fit.attach(owned(&fs), options()).unwrap();
    let before = hash(&fit);
    assert_eq!(call(&r, &mut fit, "object.delete", ids.clone()).unwrap().value["saved"], true);
    assert_eq!(hash(&fit), after_map.semantic_hash());
    assert_eq!(call(&r, &mut fit, "history.undo", json!({})).unwrap().value["saved"], true, "the undo fits");
    assert_eq!(hash(&fit), before);
    assert_eq!(call(&r, &mut fit, "history.redo", json!({})).unwrap().value["saved"], true, "the redo fits");
    assert_eq!(hash(&fit), after_map.semantic_hash());

    let mut short = s.with_edit_limit(undo - 1).unwrap();
    let fs = MemFs::new();
    short.attach(owned(&fs), options()).unwrap();
    let (before, ops) = (hash(&short), fs.ops());
    let error = call(&r, &mut short, "object.delete", ids).unwrap_err();
    use fantasymapcraft_base::Explain;
    let message = error.error.message().english();
    // Refused by the whole deletion's undo, not by one object's restore alone.
    assert!(message.contains("together") && message.contains(&(undo - 1).to_string()), "{message}");
    assert_eq!((hash(&short), short.pending().count(), fs.ops()), (before, 0, ops), "nothing staged or written");
}

// R5 WG2: a generation journals its land and its record (the records patch), and so does its undo.
#[test]
fn a_generation_and_its_undo_recover_from_the_recovery_folder() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let fs = MemFs::new();
    s.attach(owned(&fs), options()).unwrap();
    let before = hash(&s);
    call(&r, &mut s, "world.generate", crate::world::quick(json!({"seed":1}))).unwrap();
    let generated = hash(&s);
    call(&r, &mut s, "world.generate", crate::world::quick(json!({"seed":2,"replace":true}))).unwrap();
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), generated);
    drop(s);
    fs.reboot();
    let (recovered, _) = Session::recover(owned(&fs), None, options()).unwrap();
    assert_eq!(hash(&recovered), generated);
    assert_eq!(recovered.map().unwrap().records().len(), 1);
    assert_ne!(generated, before);
}

/// The generation script the fault sweep interrupts: two generations, a replacement and its undo,
/// each one journal group holding a `Records` patch.
fn generation_steps() -> [(&'static str, Value); 4] {
    let quick = crate::world::quick;
    [
        ("world.generate", quick(json!({"seed":1,"detail":1}))),
        ("world.generate", quick(json!({"seed":2,"detail":1}))),
        ("world.generate", quick(json!({"seed":3,"detail":1,"replace":true}))),
        ("history.undo", json!({})),
    ]
}

/// A session on a fresh recovery folder, before the script, writing patches past `part_bytes`
/// bytes in parts.
fn generation_rig(part_bytes: usize) -> (Session, MemFs) {
    let mut s = session();
    let fs = MemFs::new();
    s.attach(owned(&fs), DurableOptions { part_bytes, ..options() }).unwrap();
    (s, fs)
}

/// Every record's outputs are entries of land in the map: geometry and records recovered together.
fn records_name_their_land(map: &fantasymapcraft_doc::Map) -> bool {
    let entries: Vec<ObjectId> = map
        .objects()
        .iter()
        .filter_map(|o| match o.payload() {
            fantasymapcraft_doc::Payload::Painted { painted, .. } => Some(painted.entries.iter().map(|e| e.id()).collect::<Vec<_>>()),
            _ => None,
        })
        .flatten()
        .collect();
    map.records().iter().flat_map(|r| &r.outputs).all(|o| entries.contains(o))
}

/// A generation, its replacement and an undo, interrupted at every file operation by every fault,
/// with either reboot model (the seeded one with a crash in the recovery itself), recover to one of
/// the committed states between the last acknowledged step and the one in flight: land and its
/// generation records together, never one without the other.
#[test]
fn generations_interrupted_anywhere_recover_land_and_records_together() {
    generation_sweep(MAX_PATCH_BYTES);
}

/// The same sweep with every patch past a few hundred bytes written in parts: the land's and the
/// records' patches each cross several records of their group, and a tear between any two of
/// them recovers neither alone (P1b-D3a).
#[test]
fn generations_written_in_parts_interrupted_anywhere_recover_land_and_records_together() {
    generation_sweep(512);
}

fn generation_sweep(part_bytes: usize) {
    let end = sweep("generation", &|| generation_rig(part_bytes), &generation_steps(), &|map, what| {
        assert!(records_name_their_land(map), "{what}: a record without its land");
    });
    assert_eq!(end.map().unwrap().records().len(), 2);
}

/// `script` on a session of `rig`, interrupted at every file operation by every fault, with either reboot model, recovers to a committed
/// state between the last acknowledged step and the one in flight, which `check` holds too. The session of the script uninterrupted.
fn sweep(name: &str, rig: &dyn Fn() -> (Session, MemFs), script: &[(&'static str, Value)], check: &dyn Fn(&fantasymapcraft_doc::Map, &str)) -> Session {
    use fantasymapcraft_testkit::memfs::{Fault, Outcome as Reboot};
    let r = fantasymapcraft_tools::registry().unwrap();
    // The committed states, fault-free, and the file operations the script takes.
    let (mut s, fs) = rig();
    let mut states = vec![hash(&s)];
    let start = fs.ops();
    for (name, params) in script {
        call(&r, &mut s, name, params.clone()).unwrap();
        states.push(hash(&s));
    }
    let ops = fs.ops() - start;
    let faults = [Fault::Crash, Fault::TornWrite { keep: 40 }, Fault::SyncFails, Fault::RenameFails, Fault::DiskFull];
    let mut fired = 0;
    for step in 0..ops {
        for fault in &faults {
            for reboot in [Reboot::LoseUnsynced, Reboot::Seeded(step)] {
                let (mut s, fs) = rig();
                fs.inject(fs.ops() + step, fault.clone());
                let (mut acked, mut attempted) = (0, 0);
                for (name, params) in script {
                    attempted += 1;
                    let ok = call(&r, &mut s, name, params.clone()).is_ok();
                    // An edit reported done is acknowledged, whatever fired during it.
                    if ok {
                        acked = attempted;
                    }
                    if !ok || !fs.fired().is_empty() {
                        break;
                    }
                }
                fired += usize::from(!fs.fired().is_empty());
                drop(s);
                fs.reboot_with(reboot);
                if matches!(reboot, Reboot::Seeded(_)) {
                    // A crash in the recovery itself, then a clean one.
                    fs.inject(fs.ops() + step % 5, Fault::Crash);
                    drop(Session::recover(owned(&fs), None, options()));
                    fs.reboot();
                }
                let what = format!("{fault:?} at operation {step}, {reboot:?}");
                let (recovered, _) = Session::recover(owned(&fs), None, options()).unwrap_or_else(|e| panic!("{what}: {e:?}"));
                // (The undo gives the second state back, so a state may match two steps.)
                let at: Vec<usize> = states.iter().enumerate().filter(|(_, h)| **h == hash(&recovered)).map(|(k, _)| k).collect();
                assert!(at.iter().any(|&k| k >= acked && k <= attempted), "{what}: recovered state {at:?}, acknowledged {acked}, attempted {attempted}");
                check(recovered.map().unwrap(), &what);
            }
        }
    }
    eprintln!("{name} fault sweep: {ops} operations × 10, {fired} faults fired");
    assert!(fired > ops as usize, "faults fired in most runs: {fired} of {}", ops * 10);
    s
}

/// A wood deleted, brought back, taken away again and brought back, each step staged as one batch, interrupted anywhere: the folder gives
/// the whole wood or none of it, every tree in its place among those that stayed; in whole records, and in parts of a few hundred bytes.
#[test]
fn a_wood_undone_and_redone_interrupted_anywhere_recovers_whole_or_not_at_all() {
    use fantasymapcraft_doc::{CoreKind, Payload, PlacementOverrides, RefId, SymbolChoice, Xform};
    let tree = |i: i64| {
        let choice = SymbolChoice::Slot { slot: RefId::new("tree.conifer").unwrap(), variant_seed: fantasymapcraft_base::Seed(5) };
        let xform = Xform::at(fantasymapcraft_geom::GridPoint::new(64 * i, 0));
        ObjectContent::new("Tree", Payload::Instance { choice, xform, area: None, placement: PlacementOverrides::default() })
    };
    let mut bk = Bookkeeping::default();
    let map = session().map().unwrap().clone();
    bk.ids.raise_floor(1_000);
    let (map, trees) = map.with_new_objects(CoreKind::WorldTerrain, None, (0..30).map(tree).collect(), &mut bk).unwrap();
    let (map, places) = map.with_new_objects(CoreKind::WorldPlaces, None, (0..10).map(tree).collect(), &mut bk).unwrap();
    let gone: Vec<u64> = trees.iter().chain(&places).enumerate().filter(|(i, _)| i % 3 != 1).map(|(_, id)| id.raw()).collect();
    let whole = map.objects().len();
    let script = [("object.delete", json!({"ids":gone})), ("history.undo", json!({})), ("history.redo", json!({})), ("history.undo", json!({}))];
    for part_bytes in [MAX_PATCH_BYTES, 256] {
        let rig = || {
            let mut s = Session::with_map(map.clone(), None).unwrap();
            let fs = MemFs::new();
            s.attach(owned(&fs), DurableOptions { part_bytes, ..options() }).unwrap();
            (s, fs)
        };
        let end = sweep("wood", &rig, &script, &|map, what| {
            assert!([whole, whole - gone.len()].contains(&map.objects().len()), "{what}: part of the wood");
        });
        assert_eq!(serde_json::to_vec(end.map().unwrap()).unwrap(), serde_json::to_vec(&map).unwrap(), "undone, the map it was");
    }
}

// R5 SC4: a fill, its update and re-derivation, a spray, a tombstone and an undo replay from the
// recovery folder to the same hash, the fill's sources (references) included.
#[test]
fn scatter_edits_and_their_undo_recover_from_the_recovery_folder() {
    use crate::scatter::{forest, island, rect, stroke};
    let r = fantasymapcraft_tools::registry().unwrap();
    let (mut s, land, _) = island();
    let fs = MemFs::new();
    s.attach(owned(&fs), options()).unwrap();
    let mut ask = forest(json!([rect(-20.0, -20.0, 220.0, 220.0)]), 6);
    ask["avoid"] = json!([{"core":"world.places"}]);
    ask["bound"] = json!([{"object":land}]);
    let fill = call(&r, &mut s, "scatter.fill", ask).unwrap().value["fill"].as_u64().unwrap();
    call(&r, &mut s, "scatter.update", json!({"fill":fill,"density":0.7,"seed":3})).unwrap();
    let list = call(&r, &mut s, "object.list", json!({"core":"world.terrain","include_children":true})).unwrap().value;
    let one = list["objects"].as_array().unwrap().iter().map(|o| o["id"].as_u64().unwrap()).find(|&id| id != fill).unwrap();
    call(&r, &mut s, "object.delete", json!({"ids":[one]})).unwrap();
    call(&r, &mut s, "scatter.rederive", json!({"fill":fill})).unwrap();
    call(&r, &mut s, "scatter.update", json!({"fill":fill,"visible":false})).unwrap();
    call(&r, &mut s, "scatter.spray", stroke([10.0, 30.0], [190.0, 150.0], 2)).unwrap();
    let sprayed = hash(&s);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    let restored = hash(&s);
    let instances = crate::scatter::instances(&s, fill);
    call(&r, &mut s, "object.delete", json!({"ids":[fill]})).unwrap();
    assert!(crate::scatter::instances(&s, fill).is_empty());
    let deleted = hash(&s);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), restored);
    assert_eq!(crate::scatter::instances(&s, fill), instances);
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(hash(&s), deleted);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    let undone = hash(&s);
    assert_ne!(undone, sprayed);
    drop(s);
    fs.reboot();
    let (recovered, _) = Session::recover(owned(&fs), None, options()).unwrap();
    assert_eq!(hash(&recovered), undone);
    let Some(fantasymapcraft_doc::Payload::FillArea(area)) = recovered.map().unwrap().object(ObjectId::from_raw(fill).unwrap()).map(|o| o.payload()) else {
        panic!("the fill is recovered")
    };
    assert_eq!(area.sources.len(), 2, "its sources are recovered as references");
    assert!(area.hidden, "the fill's visibility survives journaling and recovery");
    assert_eq!(crate::scatter::instances(&recovered, fill), instances);
}

/// What a settled town lacks is no content of the map, so no hash tells of its loss: the journal, the checkpoint a folder begins with,
/// undo and redo all carry it.
#[test]
fn what_a_town_lacks_is_journalled_checkpointed_and_undone() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let opened = |s: Session, here: bool| {
        s.with_packs(fantasymapcraft_tools::packs::host_packs().unwrap().into_iter().chain(here.then(|| std::sync::Arc::new(crate::houses::two_houses(None)))))
    };
    let mut s = opened(crate::facing::town(), true);
    let street = call(&r, &mut s, "route.draw", json!({"class":"street","curve":"straight","steps":[[-300, 0], [300, 0]]})).unwrap();
    call(&r, &mut s, "houses.row", json!({"street":street.value["ids"]["object"],"seed":3})).unwrap();
    call(&r, &mut s, "symbol.place", json!({"item":"house-medium.2","pack":"test-town","x":100,"y":200})).unwrap();
    let mut s = opened(s, false);
    let fs = MemFs::new();
    s.attach(owned(&fs), options()).unwrap();
    let lacks = |s: &Session| s.map().unwrap().settings().houses_lacking;
    let whole = s.map().unwrap().settings().clone();
    assert!(whole.houses_settled.is_some() && lacks(&s).is_none());
    call(&r, &mut s, "route.draw", json!({"class":"alley","curve":"straight","steps":[[0, 90], [0, 60]]})).unwrap();
    let lacking = s.map().unwrap().settings().clone();
    assert!(lacking.houses_lacking.is_some());
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(s.map().unwrap().settings(), &whole);
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(s.map().unwrap().settings(), &lacking);
    let map = s.map().unwrap().clone();
    drop(s);
    fs.reboot();
    let (recovered, _) = Session::recover(owned(&fs), None, options()).unwrap();
    assert_eq!(recovered.map().unwrap().settings(), &lacking, "from the journal");
    // A folder begun with it: from its first checkpoint alone.
    let fs = MemFs::new();
    let mut s = opened(Session::with_map(map, None).unwrap(), false);
    s.attach(owned(&fs), options()).unwrap();
    drop(s);
    fs.reboot();
    let (recovered, _) = Session::recover(owned(&fs), None, options()).unwrap();
    assert_eq!(recovered.map().unwrap().settings(), &lacking, "from the checkpoint");
}

/// Adaptive fills (R5 AD1a): a road and a river that re-arrange a forest, a switch off and on,
/// and the undo of the last, recover from the recovery folder to the same map: the
/// trees moved are stored with the edit that moved them, and replayed, never derived again.
#[test]
fn adapting_edits_and_their_undo_recover_to_the_same_hash() {
    use crate::scatter::{island, rect};
    let r = fantasymapcraft_tools::registry().unwrap();
    let (mut s, _, _) = island();
    let fs = MemFs::new();
    s.attach(owned(&fs), options()).unwrap();
    let ask = json!({"polygon":[rect(0.0, 0.0, 200.0, 200.0)],"mix":[{"slot":"terrain.mountain"}],"spacing":8,"seed":3});
    let fill = call(&r, &mut s, "scatter.fill", ask).unwrap().value["fill"].as_u64().unwrap();
    let out = call(&r, &mut s, "route.draw", json!({"class":"road","steps":[[10,150],[190,150]]})).unwrap();
    assert!(out.value["adapted"].is_array(), "{}", out.value);
    call(&r, &mut s, "river.draw", json!({"steps":[[150,10],[150,190]],"seed":2})).unwrap();
    call(&r, &mut s, "scatter.adapt", json!({"fills":[fill],"on":false})).unwrap();
    call(&r, &mut s, "scatter.adapt", json!({"fills":[fill],"on":true})).unwrap();
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    let undone = hash(&s);
    drop(s);
    fs.reboot();
    let (recovered, _) = Session::recover(owned(&fs), None, options()).unwrap();
    assert_eq!(hash(&recovered), undone);
}

/// A stroke restored after a road edit whose forest took ids (R5 AD1a): the edit takes no id of
/// its own, so only its dependents' block lies past the ids the stroke reserved when it was drawn.
/// That block counts in the journal's replay floor, so the stroke takes new ids, and the next
/// recovery replays everything.
#[test]
fn a_stroke_overtaken_by_a_forest_rearranged_by_an_edit_taking_no_ids_is_restored_and_recovered() {
    use crate::scatter::{island, rect};
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Mode};
    use fantasymapcraft_engine::{StrokeSession, StrokeStart, StrokeTarget};
    let r = fantasymapcraft_tools::registry().unwrap();
    let (mut s, _, _) = island();
    let fs = MemFs::new();
    s.attach(owned(&fs), options()).unwrap();
    let ask = json!({"polygon":[rect(0.0, 0.0, 200.0, 200.0)],"mix":[{"slot":"terrain.mountain"}],"spacing":8,"seed":5});
    let fill = call(&r, &mut s, "scatter.fill", ask).unwrap().value["fill"].as_u64().unwrap();
    let road = call(&r, &mut s, "route.draw", json!({"class":"road","steps":[[10,150],[100,150],[190,150]]})).unwrap().value["ids"]["object"].as_u64().unwrap();
    // New land drawn far away, sealed and never committed: the crash catches it.
    let start = StrokeStart {
        target: StrokeTarget::New { kind: fantasymapcraft_doc::PaintedKind::Region, core: fantasymapcraft_doc::CoreKind::WorldLand, layer: None },
        brush: BrushRef { id: BrushId::new("land-rough").unwrap(), version: 1 },
        mode: Mode::Add,
        device: Device::Mouse,
        seed: None,
        roughness: None,
    };
    let ui = Authority::without_files(Caller::Ui);
    let mut stroke = StrokeSession::begin(&mut s, start, &ui).unwrap();
    let samples: Vec<fantasymapcraft_base::Sample> = (0..40)
        .map(|i| fantasymapcraft_base::Sample {
            t_ms: 8.0 * f64::from(i),
            x: 400.0 + 1.5 * f64::from(i),
            y: 400.0,
            scale: 0.5,
            pressure: None,
            tilt: None,
            twist: None,
            tool: fantasymapcraft_base::Tool::Mouse,
        })
        .collect();
    stroke.push(&mut s, &samples).unwrap();
    stroke.seal(&mut s).unwrap();
    drop(s);
    fs.reboot();
    let (s, rec) = Session::recover(owned(&fs), None, options()).unwrap();
    assert_eq!(rec.strokes.len(), 1, "the stroke is offered");
    let packs = [fantasymapcraft_engine::looks::development_pack().unwrap(), fantasymapcraft_tools::packs::dev_world_pack().unwrap()];
    let mut s = s.with_packs(packs).with_dependents(fantasymapcraft_tools::scatter::adapt::dependents());
    // The road bent away: the forest fills where it was, with its dependents' ids.
    let out = call(&r, &mut s, "route.edit", json!({"id":road,"steps":[{"move":{"index":1,"x":100,"y":185}}]})).unwrap().value;
    let created = out["adapted"].as_array().unwrap().iter().find(|a| a["fill"] == json!(fill)).unwrap()["created"].as_u64().unwrap();
    assert!(created > 0, "{out}");
    s.restore_stroke(rec.strokes[0], &ui).unwrap();
    assert!(s.settle().iter().all(|x| matches!(x, fantasymapcraft_engine::Settled::Committed(_))));
    let h = hash(&s);
    drop(s);
    fs.reboot();
    let (recovered, rec) = Session::recover(owned(&fs), None, options()).unwrap();
    assert!(hash(&recovered) == h && rec.strokes.is_empty(), "the restored stroke and the forest it overtook recover");
}

/// R5 V3a (E1.6): groupings, objects moved between layers through the journal, and the undo of
/// the last recover from the recovery folder to the same map, the first group in it.
#[test]
fn a_group_and_its_undo_recover_from_the_recovery_folder() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let fs = MemFs::new();
    s.attach(owned(&fs), options()).unwrap();
    let a = call(&r, &mut s, "layer.add", json!({"core":"world.places","name":"A"})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let road = |s: &mut Session, y: f64| {
        call(&r, s, "route.draw", json!({"class":"road","steps":[[0, y],[50, y]],"layer":a})).unwrap().value["ids"]["object"].as_u64().unwrap()
    };
    let (one, two) = (road(&mut s, 10.0), road(&mut s, 20.0));
    let peak = place(&mut s, json!({"slot":"terrain.mountain","x":5,"y":5}));
    let made = call(&r, &mut s, "layer.group", json!({"ids":[one, peak],"name":"Kept"})).unwrap().value;
    let grouped = hash(&s);
    call(&r, &mut s, "layer.group", json!({"ids":[two],"name":"Undone"})).unwrap();
    assert_ne!(hash(&s), grouped);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), grouped);
    drop(s);
    fs.reboot();
    let (recovered, _) = Session::recover(owned(&fs), None, options()).unwrap();
    assert_eq!(hash(&recovered), grouped, "{made}");
    let group = made["groups"][0]["group"].as_u64().unwrap();
    assert!(recovered.map().unwrap().layers().iter().flat_map(|c| &c.nodes).any(|n| n.id.0.raw() == group && n.name == "Kept"));
}

/// The seeds to run: `FMC_KILL_SEED` alone, `FMC_KILL_SEEDS` of them, or `default`; and whether the run is the full
/// default one, whose coverage is asserted.
fn kill_seeds(default: u64) -> (Vec<u64>, bool) {
    let var = |name: &str| std::env::var(name).ok().map(|v| v.parse::<u64>().unwrap_or_else(|e| panic!("{name}={v}: {e}")));
    match (var("FMC_KILL_SEED"), var("FMC_KILL_SEEDS")) {
        (Some(seed), _) => (vec![seed], false),
        (None, Some(n)) => ((0..n).collect(), n >= default),
        (None, None) => ((0..default).collect(), true),
    }
}

#[derive(Debug, Default)]
struct BattleReport {
    kills: usize,
    faults: usize,
    edits: usize,
    undos: usize,
    redos: usize,
    unconfirmed: usize,
    /// Joins and cuts acknowledged, and those of them that took an opening with a wall.
    joins: usize,
    cuts: usize,
    took_openings: usize,
}

/// One seed of [`kill_test_battle_undo_restores_ids_and_attachments`]: `kills` rounds of up to 16 random Battle
/// edits, undos and redos on a recovery folder that fails once at a random write, then a power cut and recovery.
fn run_battle(seed: u64, kills: usize) -> Result<BattleReport, String> {
    use crate::rooms::{battle_map, plan, rect};
    use fantasymapcraft_testkit::kill::Rng;
    use fantasymapcraft_testkit::kill::memory::random_fault;
    use fantasymapcraft_testkit::memfs::Outcome as Reboot;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut rng = Rng(seed);
    let fs = MemFs::new();
    let mut s = battle_map();
    s.attach(owned(&fs), options()).map_err(|e| format!("attach: {e:?}"))?;
    let mut acked = hash(&s);
    let mut report = BattleReport::default();
    for kill in 0..kills {
        let fired = fs.fired().len();
        fs.inject(fs.ops() + rng.below(40), random_fault(&mut rng));
        let mut in_doubt = acked;
        // The plans before each edit not yet undone, and after each undone one: history is the process's, and
        // starts empty after a recovery.
        let (mut undo, mut redo): (Vec<Option<fantasymapcraft_doc::WallPlan>>, Vec<Option<fantasymapcraft_doc::WallPlan>>) = (Vec::new(), Vec::new());
        for step in 0..16 {
            let before = plan(&s);
            let cell = |rng: &mut Rng| 64.0 * rng.below(8) as f64;
            let wall = |rng: &mut Rng| before.as_ref().and_then(|p| (!p.walls.is_empty()).then(|| p.walls[rng.below(p.walls.len() as u64) as usize].id));
            let room = |rng: &mut Rng| before.as_ref().and_then(|p| (!p.rooms.is_empty()).then(|| p.rooms[rng.below(p.rooms.len() as u64) as usize].id));
            let pick = rng.below(13);
            let (tool, params) = match pick {
                0 | 1 => {
                    let (x, y) = (cell(&mut rng), cell(&mut rng));
                    let (w, h) = (64.0 * (1 + rng.below(3)) as f64, 64.0 * (1 + rng.below(3)) as f64);
                    ("battle.room", json!({"corners":rect(x, y, x + w, y + h)}))
                }
                2 => ("battle.wall", json!({"steps":[[cell(&mut rng), cell(&mut rng)], [cell(&mut rng), cell(&mut rng)]]})),
                3 => match wall(&mut rng) {
                    Some(w) => ("battle.opening", json!({"wall":w,"at":rng.below(128) as f64})),
                    None => continue,
                },
                4 => match (rng.below(3), before.as_ref()) {
                    (0, Some(p)) if !p.rooms.is_empty() => ("battle.delete", json!({"room":p.rooms[rng.below(p.rooms.len() as u64) as usize].id})),
                    (1, Some(p)) if !p.openings.is_empty() => ("battle.delete", json!({"opening":p.openings[rng.below(p.openings.len() as u64) as usize].id})),
                    _ => match wall(&mut rng) {
                        Some(w) => ("battle.delete", json!({"wall":w})),
                        None => continue,
                    },
                },
                // Joining two rooms that share a wall (B8): the walls between them go, with their openings.
                10 => {
                    let shared: Vec<(u64, u64)> = before
                        .iter()
                        .flat_map(|p| p.walls.iter())
                        .filter_map(|w| match (w.left, w.right) {
                            (Some(a), Some(b)) if a != b => Some((a, b)),
                            _ => None,
                        })
                        .collect();
                    if shared.is_empty() {
                        continue;
                    }
                    let (a, b) = shared[rng.below(shared.len() as u64) as usize];
                    ("battle.merge", json!({"room":a,"with":b}))
                }
                11 => match room(&mut rng) {
                    Some(id) => {
                        let (x, y) = (cell(&mut rng), cell(&mut rng));
                        let (w, h) = (64.0 * (1 + rng.below(2)) as f64, 64.0 * (1 + rng.below(2)) as f64);
                        ("battle.cut", json!({"room":id,"outline":rect(x, y, x + w, y + h)}))
                    }
                    None => continue,
                },
                12 => match (rng.below(2), room(&mut rng), before.as_ref()) {
                    (0, Some(id), _) => ("battle.split", json!({"room":id,"line":[[cell(&mut rng), cell(&mut rng)], [cell(&mut rng), cell(&mut rng)]]})),
                    (_, _, Some(p)) if !p.walls.is_empty() => {
                        let w = &p.walls[rng.below(p.walls.len() as u64) as usize];
                        let q = 1024.0 * 16.0 / (1u64 << p.cell_log2) as f64;
                        let to = [w.a.x as f64 / q + 32.0 * (rng.below(3) as f64 - 1.0), w.a.y as f64 / q + 32.0 * (rng.below(3) as f64 - 1.0)];
                        ("battle.move_corner", json!({"from":[w.a.x as f64 / q, w.a.y as f64 / q],"to":to}))
                    }
                    _ => continue,
                },
                5..=7 => ("history.undo", json!({})),
                _ => ("history.redo", json!({})),
            };
            let result = call(&r, &mut s, tool, params.clone());
            in_doubt = s.view().0.map(|m| m.semantic_hash()).unwrap_or(in_doubt);
            if fs.fired().len() > fired {
                break;
            }
            let saved = match &result {
                Ok(o) if o.value["saved"] == true => true,
                Ok(o) => return Err(format!("seed {seed}, kill {kill}, step {step}: {tool} {params} not saved with no fault: {}", o.value)),
                // A refusal with no fault: a room over another, a wall of a room's outline, nothing to undo.
                Err(_) => false,
            };
            if !saved {
                if plan(&s) != before {
                    return Err(format!("seed {seed}, kill {kill}, step {step}: a refused {tool} changed the plan"));
                }
                continue;
            }
            acked = hash(&s);
            let after = plan(&s);
            match tool {
                "history.undo" => {
                    report.undos += 1;
                    if let Some(expected) = undo.pop() {
                        if after != expected {
                            return Err(format!("seed {seed}, kill {kill}, step {step}: an undo did not give back the plan before its edit"));
                        }
                        redo.push(before);
                    }
                }
                "history.redo" => {
                    report.redos += 1;
                    if let Some(expected) = redo.pop() {
                        if after != expected {
                            return Err(format!("seed {seed}, kill {kill}, step {step}: a redo did not give back the plan after its edit"));
                        }
                        undo.push(before);
                    }
                }
                _ => {
                    report.edits += 1;
                    report.joins += usize::from(tool == "battle.merge");
                    report.cuts += usize::from(tool == "battle.cut");
                    let gone = result.as_ref().map(|o| o.value["changes"]["openings_gone"].as_array().map_or(0, Vec::len)).unwrap_or(0);
                    report.took_openings += usize::from(matches!(tool, "battle.merge" | "battle.cut") && gone > 0);
                    undo.push(before);
                    redo.clear();
                }
            }
        }
        report.faults += usize::from(fs.fired().len() > fired);
        drop(s);
        let outcome = if rng.below(2) == 0 { Reboot::LoseUnsynced } else { Reboot::Seeded(rng.next_u64()) };
        fs.reboot_with(outcome);
        report.kills += 1;
        let (recovered, _) = Session::recover(owned(&fs), None, options()).map_err(|e| format!("seed {seed}, kill {kill}: recover: {e:?}"))?;
        let got = hash(&recovered);
        if got != acked && got != in_doubt {
            return Err(format!("seed {seed}, kill {kill}: the recovery is neither the last acknowledged map nor the edit in doubt (FMC_KILL_SEED={seed})"));
        }
        // What was recovered is a plan `battle` takes, whole.
        if let Some(p) = plan(&recovered) {
            fantasymapcraft_battle::stored::read(&p).map_err(|e| format!("seed {seed}, kill {kill}: the recovered plan: {e:?}"))?;
        }
        report.unconfirmed += usize::from(got != acked);
        acked = got;
        s = recovered;
    }
    Ok(report)
}

/// HP-10 rule 9 as a kill-test invariant (R7 §3, B8): through power cuts at random writes, one undo of a Battle edit
/// (drawing and deleting; joining, cutting and splitting rooms and moving a corner) gives back the wall plan before it
/// bit for bit (every wall, room and opening id, every wall's rooms and every opening's wall; a door a join or cut
/// took with its wall), a redo the plan after it, and every recovery is the last acknowledged map or the edit in
/// doubt, whose plan `battle` takes. `FMC_KILL_SEEDS` seeds (4 by default, 1,000 in the gate's durability run), 8
/// kills each; at the default count, faults fired, edits, undos and redos were acknowledged, and joins and cuts, one
/// of which took a door.
#[test]
fn kill_test_battle_undo_restores_ids_and_attachments() {
    let (seeds, coverage) = kill_seeds(4);
    let mut total = BattleReport::default();
    for seed in seeds {
        let report = run_battle(seed, 8).unwrap_or_else(|e| panic!("{e}"));
        total.kills += report.kills;
        total.faults += report.faults;
        total.edits += report.edits;
        total.undos += report.undos;
        total.redos += report.redos;
        total.unconfirmed += report.unconfirmed;
        total.joins += report.joins;
        total.cuts += report.cuts;
        total.took_openings += report.took_openings;
    }
    if coverage {
        assert!(total.faults > 0 && total.edits > 0 && total.undos > 0 && total.redos > 0, "{total:?}");
        assert!(total.joins > 0 && total.cuts > 0 && total.took_openings > 0, "joins and cuts, one taking an opening: {total:?}");
    }
}
