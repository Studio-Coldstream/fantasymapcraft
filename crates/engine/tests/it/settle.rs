//! Settling through the engine (P1b-T4; D22, CONCEPT B.5): `painted.settle` as a deep job (one
//! transaction and one undo step, progress and Cancel, its reservation), the automatic settle at the
//! stack's budget, the depth warning, and locks (D54).

use fantasymapcraft_base::{Explain, Limits, Mu, ObjectId, Seed};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Outline, Painted, PolygonEntry};
use fantasymapcraft_derive::{Budget, CancelToken, NoProgress, Work};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, MapKind, ObjectContent, PaintedKind, Payload};
use fantasymapcraft_engine::looks::{development, development_pack};
use fantasymapcraft_engine::{Admission, Authority, Call, Caller, EntryContext, Registry, Session, TxState, WorkBudget, brush_recipe, settle_stack};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, MultiPolygon};
use fantasymapcraft_region::{RegionBudget, stack_apply};
use serde_json::{Value, json};

use crate::edit::{crossing_strokes, dev_session, hook_registry, land_line, painted};
use crate::{add, call, new_map};

fn hash(s: &Session) -> String {
    s.map().unwrap().semantic_hash().to_string()
}

fn admit(r: &Registry, s: &mut Session, name: &str, params: Value) -> Result<fantasymapcraft_base::TxId, fantasymapcraft_engine::Refusal> {
    let (authority, go) = (Authority::without_files(Caller::Ui), CancelToken::new());
    let call = Call { invocation: None, authority: &authority, cancel: &go, progress: &NoProgress };
    match r.admit(s, name, params, &call)? {
        Admission::Pending { admitted, .. } => Ok(admitted.tx),
        Admission::Done(o) => panic!("not pending: {:?}", o.value),
    }
}

/// A land object of crossing strokes and `more` strokes over them: its id.
fn deep_stack(r: &Registry, s: &mut Session, more: usize) -> ObjectId {
    let id = crossing_strokes(r, s);
    for k in 0..more {
        let y = 250.0 + 9.0 * k as f64;
        call(r, s, "brush.stroke", land_line(Some(id), if k % 3 == 2 { "remove" } else { "add" }, (290.0, y), (1.5, 0.4), 50)).unwrap();
    }
    id
}

/// `painted.settle` settles all but `keep_latest` strokes as one transaction and one undo step: the
/// latest strokes left as they were, the settled ones gone into a base with runs, the stored coast's
/// vertices kept; undo gives the object before by hash, redo the settled one by hash without folding
/// again.
#[test]
fn painted_settle_settles_all_but_the_latest_as_one_undo_step_and_undoes_by_hash() {
    let r = hook_registry();
    let mut s = dev_session();
    let id = deep_stack(&r, &mut s, 6);
    let before = painted(&s, id);
    let (unsettled, steps) = (hash(&s), s.history().len());
    let out = call(&r, &mut s, "painted.settle", json!({ "object": id.raw(), "keep_latest": 4 })).unwrap();
    let n = before.entries.len();
    assert_eq!((out.value["asked"].as_u64(), out.value["settled"].as_u64()), (Some(n as u64 - 4), Some(n as u64 - 4)), "{}", out.value);
    assert_eq!(out.value["written_whole"], json!(false));
    let said: Vec<String> = out.notices.iter().map(|m| m.english()).collect();
    assert!(said.iter().any(|m| m.contains("were settled") && m.contains(&format!("object {}", id.raw()))), "announced, naming the object: {said:?}");
    let after = painted(&s, id);
    let ids = |p: &Painted| p.entries.iter().map(Entry::id).collect::<Vec<_>>();
    assert_eq!(ids(&after), ids(&before)[n - 4..], "the latest four left as they were");
    assert!(after.entries[..] == before.entries[n - 4..], "the strokes left are unchanged");
    let base = after.base.as_ref().expect("a base");
    assert!(!base.runs.is_empty() && base.runs.iter().all(|run| ids(&before)[..n - 4].contains(&run.id)), "runs of the settled strokes");
    assert!(after.outline.to_region() == before.outline.to_region(), "the stored coast's vertices are kept");
    assert_eq!(s.history().len(), steps + 1, "one undo step");
    let settled = hash(&s);
    assert_ne!(settled, unsettled);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert!(painted(&s, id) == before && hash(&s) == unsettled, "undo gives the object before");
    let folds = s.work_trace().inline;
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(hash(&s), settled, "redo gives the settled object");
    assert_eq!(s.work_trace().inline, folds, "redo folds nothing");
}

/// B.5.3 through the command: a stack whose stored coast is not where its oldest strokes' fold puts
/// it (one fill's piece shifted by 24 quanta, past the check's tolerance) settles the next smaller
/// prefix, and the result says how many, that it is fewer, and which prefix was refused; a stack
/// whose every candidate is refused settles nothing and says why, changing nothing.
#[test]
fn a_refused_sliver_prefix_settles_a_smaller_one_and_the_result_says_how_many() {
    const Q: i64 = 1024;
    let limits = Limits::default();
    let square = |x: i64, y: i64, w: i64| {
        let ring = [(x, y), (x + w, y), (x + w, y + w), (x, y + w)].map(|(x, y)| GridPoint::new(x, y)).to_vec();
        MultiPolygon::from_loops(&[ring], &limits, &BooleanBudget::default()).unwrap()
    };
    let session = |stored: &[MultiPolygon], bodies: &[MultiPolygon]| {
        let mut bk = Bookkeeping::default();
        let map = new_map(MapKind::World, &mut bk);
        let ids: Vec<ObjectId> = bodies.iter().map(|_| bk.ids.allocate().unwrap()).collect();
        let mut outline = Outline::empty();
        for (i, b) in stored.iter().enumerate() {
            outline = stack_apply(&outline, b, Mode::Add, ids[i], &limits, &RegionBudget::default()).unwrap().outline;
        }
        let entries = bodies
            .iter()
            .zip(&ids)
            .map(|(b, &id)| {
                Entry::polygon(PolygonEntry {
                    id,
                    brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
                    seed: Seed(3),
                    mode: Mode::Add,
                    body: b.clone(),
                    tips: None,
                })
                .unwrap()
            })
            .collect();
        let content = ObjectContent::new("Isles", Payload::Painted { kind: PaintedKind::Region, painted: Painted { base: None, entries, outline } });
        let (map, id) = add(&map, CoreKind::WorldLand, content, &mut bk);
        (Session::with_map(map, Some(development(MapKind::World).unwrap())).unwrap().with_packs([development_pack().unwrap()]), id)
    };
    let stored = [square(0, 0, 100 * Q), square(60 * Q, 60 * Q, 80 * Q), square(80 * Q + 24, -20 * Q, 50 * Q), square(400 * Q, 0, 50 * Q)];
    let mut bodies = stored.to_vec();
    bodies[2] = square(80 * Q, -20 * Q, 50 * Q);
    let r = hook_registry();
    let (mut s, id) = session(&stored, &bodies);
    let out = call(&r, &mut s, "painted.settle", json!({ "object": id.raw(), "keep_latest": 1 })).unwrap();
    let v = &out.value;
    assert_eq!((v["asked"].as_u64(), v["settled"].as_u64(), &v["fewer"]), (Some(3), Some(2), &json!(true)), "{v}");
    assert!(v["refused"].as_array().is_some_and(|r| !r.is_empty() && r.iter().all(|r| r["prefix"] == json!(3))), "{v}");
    let said: Vec<String> = out.notices.iter().map(|m| m.english()).collect();
    assert!(said.iter().any(|m| m.contains("Only 2 of the 3")), "the result says why fewer: {said:?}");
    assert_eq!(painted(&s, id).entries.len(), 2);
    // Only the shifted fill and the far one: every candidate holds the shifted fill.
    let (mut lone, lone_id) = session(&stored[2..], &bodies[2..]);
    let before = hash(&lone);
    let refused = call(&r, &mut lone, "painted.settle", json!({ "object": lone_id.raw(), "keep_latest": 1 })).unwrap_err();
    assert!(refused.message().english().contains("could not be settled"), "{refused:?}");
    assert_eq!(hash(&lone), before, "a refused settle changed the map");
}

/// D66 for a settle: `Sealed` while the scheduler folds, its progress readable while it runs,
/// Cancel withdraws it (never fails it) and changes nothing; withdrawn before it runs, it never
/// applies; run to the end, it waits `Sealed` until it commits.
#[test]
fn a_settle_shows_progress_and_is_withdrawn_by_cancel_with_nothing_changed() {
    let r = hook_registry();
    let mut s = dev_session();
    let id = deep_stack(&r, &mut s, 16);
    let unsettled = hash(&s);
    let settle = json!({ "object": id.raw(), "keep_latest": 2 });
    let budget = WorkBudget { max_jobs: 8, backlog: 64 };
    let mut seen = None;
    for _ in 0..8 {
        let tx = admit(&r, &mut s, "painted.settle", settle.clone()).unwrap();
        assert_eq!(s.state(tx), Some(TxState::Sealed), "admitted, it waits Sealed for its fold");
        let progress = s.edit_progress(tx).expect("a settle waiting for its fold has progress");
        let watching = crate::edit::Watching(std::sync::Arc::clone(&progress), std::sync::RwLock::new(None));
        s.work(&watching, budget).unwrap();
        if let Some(saw) = *watching.1.read().unwrap() {
            assert_eq!(s.state(tx), Some(TxState::Cancelled), "a cancelled fold withdraws its settle");
            seen = Some(saw);
            break;
        }
        assert_eq!(s.state(tx), Some(TxState::Sealed));
        s.withdraw(tx).unwrap();
    }
    let (done, total) = seen.expect("the watcher never saw the fold running");
    assert!(done >= 1 && total > done, "progress while it ran: {done} of {total}");
    assert_eq!(hash(&s), unsettled, "Cancel changed the map");
    let tx = admit(&r, &mut s, "painted.settle", settle.clone()).unwrap();
    let progress = s.edit_progress(tx).unwrap();
    s.withdraw(tx).unwrap();
    assert!(progress.is_cancelled() && s.state(tx) == Some(TxState::Cancelled));
    // The admitting call's own cancel reaches the fold: withdrawn at its commit, nothing changed.
    let (authority, go) = (Authority::without_files(Caller::Mcp), CancelToken::new());
    let call_with = Call { invocation: None, authority: &authority, cancel: &go, progress: &NoProgress };
    let Admission::Pending { admitted, .. } = r.admit(&mut s, "painted.settle", settle.clone(), &call_with).unwrap() else { panic!("not pending") };
    go.cancel();
    s.settle();
    assert_eq!(s.state(admitted.tx), Some(TxState::Cancelled));
    assert_eq!(hash(&s), unsettled, "a cancelled settle changed the map");
    let tx = admit(&r, &mut s, "painted.settle", settle).unwrap();
    s.work(&crate::schedule::Threads3, budget).unwrap();
    assert!(s.edit_progress(tx).is_none() && s.state(tx) == Some(TxState::Sealed), "done, it waits Sealed for its commit");
    s.settle();
    assert_eq!(s.state(tx), Some(TxState::Committed));
    assert_eq!(painted(&s, id).entries.len(), 2);
}

/// A settle's fold is reserved against the room before the scheduler runs it, as a deep edit's
/// replay is: past a room too small, it waits and nothing commits; with room it commits. Given less
/// than its fold holds, it is refused naming working memory, the caller's checkpoints as they were.
#[test]
fn a_settles_fold_is_reserved_against_the_room_and_refused_past_its_reservation() {
    use fantasymapcraft_engine::{MemoryLimits, Settled};
    let r = hook_registry();
    let mut s = dev_session();
    let id = deep_stack(&r, &mut s, 6);
    let roomy = s.memory_limits();
    let tx = admit(&r, &mut s, "painted.settle", json!({ "object": id.raw(), "keep_latest": 2 })).unwrap();
    s.set_memory_limits(MemoryLimits { derived_cap: s.scheduler_charge() + (8 << 10), ..roomy }).unwrap();
    let report = s.work(&crate::schedule::Threads3, WorkBudget::default()).unwrap();
    assert_eq!(report.ran[1], 0, "no fold starts past the room");
    assert!(s.edit_progress(tx).is_some() && s.commit_ready().is_empty(), "it waits, and nothing commits");
    s.set_memory_limits(roomy).unwrap();
    s.work(&crate::schedule::Threads3, WorkBudget::default()).unwrap();
    assert_eq!(s.commit_ready().iter().map(Settled::tx).collect::<Vec<_>>(), vec![tx]);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    // The fold given less than it holds.
    let p = painted(&s, id);
    let limits = s.map().unwrap().meta().limits;
    let packs = s.packs().to_vec();
    let recipes = |b: &BrushRef| brush_recipe(&packs, &[], b);
    let open = EntryContext { recipes: &recipes, min_feature: Mu(0.5), limits, max_bytes: u64::MAX, bounds: 0 };
    let go = CancelToken::new();
    let len = p.entries.len() - 2;
    let mut set = fantasymapcraft_region::Checkpoints::new(&Outline::empty());
    let full = settle_stack(&p, len, &open, &mut set.clone(), &mut Work::new(Budget::default(), &go, &NoProgress)).unwrap();
    assert_eq!(full.report.settled, len);
    let tight = EntryContext { max_bytes: full.edited.peak_bytes - 1, ..open };
    let kept = set.clone();
    let refused = settle_stack(&p, len, &tight, &mut set, &mut Work::new(Budget::default(), &go, &NoProgress)).unwrap_err();
    assert!(refused.message().english().contains("working memory"), "{refused:?}");
    assert!(set.kept().len() == kept.kept().len(), "the caller's checkpoints as they were");
}

/// D54: a settle of an object on a locked layer, or of a locked object, is refused at admission,
/// naming the lock, before its fold is queued; and at staging: one admitted over an unlock still
/// pending is refused when that unlock is withdrawn and it is staged again on the locked layer.
#[test]
fn a_settle_of_a_locked_object_or_layer_is_refused_at_admission_and_at_staging() {
    let r = hook_registry();
    let mut s = dev_session();
    let id = deep_stack(&r, &mut s, 2);
    let settle = json!({ "object": id.raw(), "keep_latest": 2 });
    let unlocked = hash(&s);
    call(&r, &mut s, "layer.set_locked", json!({ "core": "world.land", "on": true })).unwrap();
    let refused = admit(&r, &mut s, "painted.settle", settle.clone()).unwrap_err();
    assert!(refused.message().english().contains("locked"), "{refused:?}");
    // At staging: admitted over a pending unlock, then that unlock withdrawn.
    let unlock = admit(&r, &mut s, "layer.set_locked", json!({ "core": "world.land", "on": false })).unwrap();
    let tx = admit(&r, &mut s, "painted.settle", settle.clone()).unwrap();
    s.withdraw(unlock).unwrap();
    // Its fold is staged on the layer as it now stands, locked.
    s.settle();
    assert_eq!(s.state(tx), Some(TxState::Failed), "staged again on the locked layer");
    assert!(s.failure(tx).is_some_and(|e| e.message().english().contains("locked")), "{:?}", s.failure(tx));
    call(&r, &mut s, "layer.set_locked", json!({ "core": "world.land", "on": false })).unwrap();
    assert_eq!(hash(&s), unlocked, "the refusals changed nothing");
    // A locked object.
    lock_object(&mut s, id);
    let refused = admit(&r, &mut s, "painted.settle", settle).unwrap_err();
    assert!(refused.message().english().contains("locked"), "{refused:?}");
}

/// Locks object `id` in the committed map directly (the engine has no object-lock command).
fn lock_object(s: &mut Session, id: ObjectId) {
    let map = s.map().unwrap().clone();
    let content = ObjectContent { locked: true, ..map.object(id).unwrap().content().clone() };
    let map = map.with_object(id, content, &mut Bookkeeping::default()).unwrap();
    *s = Session::with_map(map, Some(development(MapKind::World).unwrap())).unwrap().with_packs([crate::test_pack(), development_pack().unwrap()]);
}

/// A land object of `n` polygon fills: a large square (shifted by `shift` quanta in the stored
/// coast, so a fold of it disagrees) and `n − 1` copies of a small square far from it, the stored
/// coast their stack's; its session, in the development look and packs, and its id.
fn full_stack(n: usize, shift: i64) -> (Session, ObjectId) {
    let limits = Limits::default();
    let square = |x: i64, y: i64, w: i64| {
        let ring = [(x, y), (x + w, y), (x + w, y + w), (x, y + w)].map(|(x, y)| GridPoint::new(x << 10, y << 10)).to_vec();
        MultiPolygon::from_loops(&[ring], &limits, &BooleanBudget::default()).unwrap()
    };
    let mut bk = Bookkeeping::default();
    let map = new_map(MapKind::World, &mut bk);
    let big = square(0, 0, 200);
    let small = square(400, 400, 20);
    let stored_big = {
        let ring = [(0, 0), (200 << 10, 0), (200 << 10, 200 << 10), (0, 200 << 10)].map(|(x, y)| GridPoint::new(x + shift, y)).to_vec();
        MultiPolygon::from_loops(&[ring], &limits, &BooleanBudget::default()).unwrap()
    };
    let mut entries = Vec::with_capacity(n);
    let mut outline = Outline::empty();
    for k in 0..n {
        let id = bk.ids.allocate().unwrap();
        let (body, stored) = if k == 0 { (&big, &stored_big) } else { (&small, &small) };
        outline = stack_apply(&outline, stored, Mode::Add, id, &limits, &RegionBudget::default()).unwrap().outline;
        let brush = BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 };
        entries.push(Entry::polygon(PolygonEntry { id, brush, seed: Seed(k as u64), mode: Mode::Add, body: body.clone(), tips: None }).unwrap());
    }
    let content = ObjectContent::new("Mainland", Payload::Painted { kind: PaintedKind::Region, painted: Painted { base: None, entries, outline } });
    let (map, id) = add(&map, CoreKind::WorldLand, content, &mut bk);
    (Session::with_map(map, Some(development(MapKind::World).unwrap())).unwrap().with_packs([crate::test_pack(), development_pack().unwrap()]), id)
}

/// D22: a stroke that takes a land object to its budget (4,096 strokes) sets off the automatic
/// settle of all but the latest 64, as its own transaction and undo step, announced in the stroke's
/// result (naming the object and how many were settled). Undo undoes the settle alone; undo and
/// redo of the stroke set off nothing; a settle that is refused is said by name, and a stroke past
/// the budget is then refused by name, changing nothing.
#[test]
fn a_stroke_reaching_the_budget_sets_off_an_announced_settle_with_its_own_undo_step() {
    let max = fantasymapcraft_brush_model::painted::MAX_ENTRIES as usize;
    let r = hook_registry();
    let (mut s, id) = full_stack(max - 1, 0);
    let steps = s.history().len();
    let out = call(&r, &mut s, "brush.stroke", land_line(Some(id), "add", (405.0, 405.0), (0.5, 0.0), 20)).unwrap();
    let said: Vec<String> = out.notices.iter().map(|m| m.english()).collect();
    let o = format!("object {}", id.raw());
    assert!(said.iter().any(|m| m.contains("reached the most strokes") && m.contains(&o)), "the stroke says its settle was set off: {said:?}");
    assert!(said.iter().any(|m| m.contains(&format!("{} old strokes", max - 64)) && m.contains(&o)), "and what it settled: {said:?}");
    assert_eq!(out.value["settle_advice"]["automatic"], json!(true), "{}", out.value);
    assert_eq!(painted(&s, id).entries.len(), 64);
    assert!(painted(&s, id).base.is_some());
    assert_eq!(s.history().len(), steps + 2, "the stroke and the settle, a step each");
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(painted(&s, id).entries.len(), max, "undo undoes the settle alone");
    assert_eq!(s.pending().count(), 0, "an undo sets off no settle");
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!((painted(&s, id).entries.len(), s.pending().count()), (max, 0), "a redo to the budget sets off no settle");
    // Past the budget, refused by name, nothing changed.
    let full = hash(&s);
    let refused = call(&r, &mut s, "brush.stroke", land_line(Some(id), "add", (405.0, 405.0), (0.5, 0.0), 20)).unwrap_err();
    assert!(refused.message().english().contains("holds the most strokes"), "{refused:?}");
    assert_eq!(hash(&s), full);
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(painted(&s, id).entries.len(), 64, "redo settles again");
    // A stack whose every candidate the settle-time check refuses: the settle's refusal is said.
    let (mut s, id) = full_stack(max - 1, 24);
    let out = call(&r, &mut s, "brush.stroke", land_line(Some(id), "add", (405.0, 405.0), (0.5, 0.0), 20)).unwrap();
    let said: Vec<String> = out.notices.iter().map(|m| m.english()).collect();
    assert!(said.iter().any(|m| m.contains("could not be settled automatically") && m.contains("could not be settled")), "{said:?}");
    assert_eq!(painted(&s, id).entries.len(), max);
    let refused = call(&r, &mut s, "brush.stroke", land_line(Some(id), "add", (405.0, 405.0), (0.5, 0.0), 20)).unwrap_err();
    assert!(refused.message().english().contains("holds the most strokes"), "{refused:?}");
}

/// The depth warning (CONCEPT §2.11): a stroke that leaves a land stack 256 deep or more says so in
/// its result, with the action "Settle all but the latest 64" as `painted.settle`'s call; a stroke
/// that leaves it shallower says nothing; the action, run as given, settles all but 64.
#[test]
fn a_stroke_past_the_depth_warning_offers_settling_all_but_the_latest_64() {
    let r = hook_registry();
    let (mut s, id) = full_stack(254, 0);
    let stroke = || land_line(Some(id), "add", (405.0, 405.0), (0.5, 0.0), 20);
    let quiet = call(&r, &mut s, "brush.stroke", stroke()).unwrap();
    let said = |o: &fantasymapcraft_engine::Outcome| o.notices.iter().map(|m| m.english()).collect::<Vec<_>>();
    assert!(quiet.value.get("settle_advice").is_none() && !said(&quiet).iter().any(|m| m.contains("settle")), "255 strokes: {:?}", said(&quiet));
    let out = call(&r, &mut s, "brush.stroke", stroke()).unwrap();
    let advice = &out.value["settle_advice"];
    assert_eq!((advice["strokes"].as_u64(), &advice["automatic"]), (Some(256), &json!(false)), "{}", out.value);
    assert_eq!(advice["action"]["label"], json!("Settle all but the latest 64"));
    let said = said(&out);
    assert!(said.iter().any(|m| m.contains("many strokes")) && said.iter().any(|m| m.contains("painted.settle")), "{said:?}");
    let action = &advice["action"];
    call(&r, &mut s, action["command"].as_str().unwrap(), action["params"].clone()).unwrap();
    assert_eq!(painted(&s, id).entries.len(), 64);
}

/// P1b-M1a (#210): every version of a land object shares each entry and base run it holds with the
/// version before when their content is the same (one allocation, not only an equal copy), through
/// appended strokes, a deep edit, a settle, its undo and redo, and a stroke after them; the entry a
/// deep edit replaced is the only one made again. A stack copied by its bodies fails it.
#[test]
fn a_version_shares_every_unchanged_entry_and_run_with_the_one_before() {
    use fantasymapcraft_brush_model::BaseRun;
    let r = hook_registry();
    let mut s = dev_session();
    let id = deep_stack(&r, &mut s, 6);
    // What `next` holds made again (equal to one of `prev`'s, not shared with it), and what it
    // holds made new (equal to none of them).
    let compare = |prev: &Painted, next: &Painted| {
        let runs = |p: &Painted| p.base.iter().flat_map(|b| b.runs.clone()).collect::<Vec<BaseRun>>();
        let (old_runs, new_runs) = (runs(prev), runs(next));
        let mut again = 0;
        let mut fresh = 0;
        for e in &next.entries {
            match prev.entries.iter().find(|p| *p == e) {
                Some(p) if !Entry::ptr_eq(p, e) => again += 1,
                Some(_) => {}
                None => fresh += 1,
            }
        }
        for run in &new_runs {
            match old_runs.iter().find(|p| *p == run) {
                Some(p) if !BaseRun::ptr_eq(p, run) => again += 1,
                Some(_) => {}
                None => fresh += 1,
            }
        }
        (again, fresh)
    };
    let mut prev = painted(&s, id);
    let mut step = |s: &mut Session, what: &str, name: &str, params: Value| {
        call(&r, s, name, params).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        let next = painted(s, id);
        let found = compare(&prev, &next);
        prev = next;
        (what.to_owned(), found)
    };
    let mut seen = Vec::new();
    seen.push(step(&mut s, "a stroke", "brush.stroke", land_line(Some(id), "add", (280.0, 320.0), (1.2, 0.3), 40)));
    let under = painted(&s, id).entries[2].id().raw();
    seen.push(step(&mut s, "a deep edit", "stroke.restyle", json!({ "object": id.raw(), "stroke": under, "seed": 4242 })));
    seen.push(step(&mut s, "a settle", "painted.settle", json!({ "object": id.raw(), "keep_latest": 4 })));
    seen.push(step(&mut s, "a stroke over the base", "brush.stroke", land_line(Some(id), "add", (285.0, 310.0), (1.1, 0.5), 40)));
    seen.push(step(&mut s, "an undo", "history.undo", json!({})));
    seen.push(step(&mut s, "an undo of the settle", "history.undo", json!({})));
    seen.push(step(&mut s, "a redo of the settle", "history.redo", json!({})));
    seen.push(step(&mut s, "a redo", "history.redo", json!({})));
    let base = painted(&s, id).base.expect("settled");
    assert!(base.runs.len() >= 2, "the settle made runs: {}", base.runs.len());
    for (what, (again, _)) in &seen {
        assert_eq!(*again, 0, "{what}: {again} entries or runs equal to the version before's but not shared with it ({seen:?})");
    }
    let fresh: Vec<usize> = seen.iter().map(|(_, (_, f))| *f).collect();
    assert_eq!(fresh[0..2], [1, 1], "a stroke adds one entry, a deep edit replaces one ({seen:?})");
}
