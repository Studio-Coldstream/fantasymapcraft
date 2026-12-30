//! History: undo and redo as transactions, their order with pending edits, their patches, and the
//! memory ledger that drops steps.

use craft_testkit::hostile::Rng;
use fantasymapcraft_base::{Explain, ObjectId, TxId};
use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_doc::{Bookkeeping, Map};
use fantasymapcraft_engine::{
    Admission, Authority, Call, Caller, Committed, DropReason, MemoryLimits, Refusal, Registry, Session, Settled, ToolError, TxState,
};
use serde_json::{Value, json};

use crate::{admit, call, registry, world_session};

fn hash(map: Option<&Map>) -> String {
    map.unwrap().semantic_hash().to_string()
}

/// A convex polygon of `n` points at (`x`, `y`), a parabola closed by a straight edge: a large
/// object for the ledger to see.
fn disc(x: f64, y: f64, n: usize) -> Value {
    let ring: Vec<[f64; 2]> = (0..n)
        .map(|i| {
            let t = -60.0 + 120.0 * i as f64 / (n - 1) as f64;
            [x + t, y + t * t / 15.0]
        })
        .collect();
    json!({ "rings": [ring] })
}

/// A fresh World map made by `map.new`, so history starts empty.
fn fresh(r: &Registry) -> Session {
    let mut s = Session::new().with_look(crate::look(crate::WORLD_LOOK));
    call(r, &mut s, "map.new", json!({ "kind": "world" })).unwrap();
    s
}

/// Admits `name` and settles: the commit of this call, if it made one, and every settlement.
fn step(r: &Registry, session: &mut Session, name: &str, params: Value) -> Result<Vec<Settled>, Refusal> {
    let (authority, cancel) = (Authority::without_files(Caller::Ui), CancelToken::new());
    match r.admit(session, name, params, &Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress })? {
        Admission::Done(_) => Ok(Vec::new()),
        Admission::Pending { .. } => Ok(session.settle()),
    }
}

fn committed(settled: &[Settled]) -> Vec<&Committed> {
    settled.iter().filter_map(|s| if let Settled::Committed(c) = s { Some(c) } else { None }).collect()
}

#[test]
fn undo_then_redo_restores_each_exact_semantic_hash() {
    let r = registry();
    let (mut session, _) = world_session();
    let edits = [
        ("layer.add", json!({ "core": "world.land", "name": "Isles" })),
        ("land.fill_polygon", json!({ "rings": [[[10.0, 10.0], [40.0, 10.0], [40.0, 40.0]]] })),
        ("layer.set_visible", json!({ "core": "world.water", "on": false })),
        ("layer.remove", json!({ "layer": crate::EXTRA_LAYER })),
        ("paper.set", json!({ "pack": "test-engine", "preset": "rough" })),
        ("layer.set_locked", json!({ "core": "world.land", "on": true })),
    ];
    let mut hashes = vec![hash(session.map())];
    for (id, p) in &edits {
        call(&r, &mut session, id, p.clone()).unwrap();
        hashes.push(hash(session.map()));
    }
    for want in hashes.iter().rev().skip(1) {
        let out = call(&r, &mut session, "history.undo", json!({})).unwrap();
        assert_eq!(out.value["state"], "committed");
        assert_eq!(out.value["saved"], false, "nothing is saved to disk yet");
        assert!(out.notices.iter().any(|n| n.english().contains("not saved")));
        assert_eq!(&hash(session.map()), want);
    }
    assert_eq!(call(&r, &mut session, "history.undo", json!({})).unwrap_err().error, ToolError::NothingToUndo);
    for want in hashes.iter().skip(1) {
        call(&r, &mut session, "history.redo", json!({})).unwrap();
        assert_eq!(&hash(session.map()), want);
    }
    assert_eq!(call(&r, &mut session, "history.redo", json!({})).unwrap_err().error, ToolError::NothingToRedo);
}

/// `history.undo_to` and `history.redo_to`: the steps between the map and the one named, as one
/// change, leave History as that many undos or redos would.
#[test]
fn several_steps_are_undone_and_redone_at_once() {
    let r = registry();
    let (mut session, _) = world_session();
    let mut hashes = vec![hash(session.map())];
    let mut commands = Vec::new();
    for name in ["Isles", "Skerries", "Holms", "Reefs"] {
        let out = call(&r, &mut session, "layer.add", json!({ "core": "world.land", "name": name })).unwrap();
        commands.push(out.value["command"].as_u64().unwrap());
        hashes.push(hash(session.map()));
    }
    let to = |s: &mut Session, id: &str, step: usize| call(&r, s, id, json!({ "command": commands[step] }));
    let out = to(&mut session, "history.undo_to", 1).unwrap();
    assert_eq!((&out.value["undone"], &out.value["steps"]), (&json!("Add layer"), &json!(3)));
    assert_eq!(hash(session.map()), hashes[1]);
    // Only what is there can be gone to, and a refusal changes nothing.
    assert!(to(&mut session, "history.undo_to", 3).is_err() && to(&mut session, "history.redo_to", 0).is_err());
    assert!(call(&r, &mut session, "history.undo_to", json!({ "command": 0 })).is_err());
    assert_eq!(hash(session.map()), hashes[1]);
    // One step at a time from there, then the rest at once.
    call(&r, &mut session, "history.redo", json!({})).unwrap();
    assert_eq!(hash(session.map()), hashes[2]);
    to(&mut session, "history.redo_to", 3).unwrap();
    assert_eq!(hash(session.map()), hashes[4]);
    for want in hashes.iter().rev().skip(1) {
        call(&r, &mut session, "history.undo", json!({})).unwrap();
        assert_eq!(&hash(session.map()), want);
    }
}

/// With an edit pending, several steps are not undone: the caller has not seen it yet.
#[test]
fn several_steps_wait_for_a_pending_edit() {
    let r = registry();
    let (mut session, _) = world_session();
    let out = call(&r, &mut session, "layer.add", json!({ "core": "world.land", "name": "Isles" })).unwrap();
    let pending = admit(&r, &mut session, "layer.add", json!({ "core": "world.land", "name": "Holms" })).unwrap();
    let refused = call(&r, &mut session, "history.undo_to", json!({ "command": out.value["command"] })).unwrap_err();
    assert_eq!(refused.error, ToolError::StillSaving);
    assert!(session.pending().any(|(tx, _)| tx == pending.tx), "the edit still waits");
}

#[test]
fn undo_withdraws_the_newest_sealed_edit_before_any_step() {
    let r = registry();
    let (mut session, _) = world_session();
    call(&r, &mut session, "layer.set_visible", json!({ "core": "world.water", "on": false })).unwrap();
    let committed = hash(session.map());
    let t1 = admit(&r, &mut session, "layer.add", json!({ "core": "world.land", "name": "Isles" })).unwrap();
    let after_t1 = hash(session.view().0);
    let t2 = admit(&r, &mut session, "land.fill_polygon", json!({ "rings": [[[10.0, 10.0], [40.0, 10.0], [40.0, 40.0]]] })).unwrap();

    let out = call(&r, &mut session, "history.undo", json!({})).unwrap();
    assert_eq!(out.value["withdrawn"], t2.tx.get());
    assert_eq!(session.state(t2.tx), Some(TxState::Cancelled));
    assert_eq!(hash(session.view().0), after_t1, "the views beneath are untouched");
    assert_eq!(call(&r, &mut session, "history.redo", json!({})).unwrap_err().error, ToolError::RedoWaits, "pending edits come first");

    call(&r, &mut session, "history.undo", json!({})).unwrap();
    assert_eq!(session.state(t1.tx), Some(TxState::Cancelled));
    assert!(session.settle().is_empty(), "a withdrawal is not a failure to report");
    assert_eq!(hash(session.map()), committed);
    // A withdrawn edit cannot be redone (its input is gone); the committed step is next to undo.
    call(&r, &mut session, "history.undo", json!({})).unwrap();
    assert_ne!(hash(session.map()), committed);
    call(&r, &mut session, "history.redo", json!({})).unwrap();
    assert_eq!(hash(session.map()), committed, "redo brings back the committed step, not a withdrawn edit");
    assert_eq!(call(&r, &mut session, "history.redo", json!({})).unwrap_err().error, ToolError::NothingToRedo);
}

#[test]
fn a_retried_undo_is_not_applied_twice() {
    let r = registry();
    let (mut session, _) = world_session();
    for name in ["A", "B"] {
        call(&r, &mut session, "layer.add", json!({ "core": "world.land", "name": name })).unwrap();
    }
    let id = fantasymapcraft_base::InvocationId::new("undo-1").unwrap();
    let first = crate::submit(&r, &mut session, &id, "history.undo", json!({})).unwrap();
    let once = hash(session.map());
    let again = crate::submit(&r, &mut session, &id, "history.undo", json!({})).unwrap();
    assert_eq!(first, again);
    assert_eq!(hash(session.map()), once);
    assert_eq!(session.history().undo_steps().count(), 1);
}

#[test]
fn a_new_edit_clears_redo_and_map_new_starts_history() {
    let r = registry();
    let mut session = fresh(&r);
    assert_eq!(call(&r, &mut session, "history.undo", json!({})).unwrap_err().error, ToolError::NothingToUndo, "map.new is not a step");
    call(&r, &mut session, "layer.add", json!({ "core": "world.land", "name": "A" })).unwrap();
    call(&r, &mut session, "history.undo", json!({})).unwrap();
    assert_eq!(session.history().redo_steps().count(), 1);
    call(&r, &mut session, "layer.add", json!({ "core": "world.land", "name": "B" })).unwrap();
    assert_eq!(call(&r, &mut session, "history.redo", json!({})).unwrap_err().error, ToolError::NothingToRedo);
    let step = session.history().undo_steps().last().unwrap();
    assert_eq!((step.name, step.origin.caller), ("Add layer", Caller::Mcp));
}

#[test]
fn retained_bytes_follow_what_history_alone_keeps() {
    let r = registry();
    let mut session = fresh(&r);
    assert_eq!(session.measure_memory().accounts.history, 0, "an empty history keeps nothing");
    let out = call(&r, &mut session, "land.fill_polygon", disc(0.0, 0.0, 4000)).unwrap();
    let id = ObjectId::from_raw(out.value["ids"]["object"].as_u64().unwrap()).unwrap();
    // The object and what only it holds: its node, and its stack's entries (allocations of their
    // own since P1b-M1a).
    let held_object = session.map().unwrap().object(id).unwrap();
    let entries = match held_object.payload() {
        fantasymapcraft_doc::Payload::Painted { painted, .. } => painted.entries.iter().map(|e| e.bytes()).sum::<u64>(),
        _ => 0,
    };
    let object = held_object.heap_bytes() + entries;
    let shared = session.memory().history;
    assert!(shared < object, "a step whose result is the current map shares the object ({shared} vs {object})");

    // Undone, the object lives only in the redo step: history grows by at least its size.
    call(&r, &mut session, "history.undo", json!({})).unwrap();
    let held = session.memory().history;
    assert!(held >= shared + object, "{held} < {shared} + {object}");

    // Under a cap below it, the step goes, announced, and history shrinks to nothing.
    let limits = MemoryLimits { history_cap: object / 2, ..session.memory_limits() };
    let mut session = session.with_memory_limits(limits).unwrap();
    let report = session.measure_memory();
    assert_eq!(report.dropped.len(), 1);
    assert_eq!(report.dropped[0].reason, DropReason::HistoryCap);
    assert!(report.notices()[0].english().contains("Fill land polygon"), "{}", report.notices()[0].english());
    assert!(report.accounts.history < shared + 1, "{} after the drop", report.accounts.history);
    assert_eq!(call(&r, &mut session, "history.redo", json!({})).unwrap_err().error, ToolError::NothingToRedo);
}

#[test]
fn over_the_limits_steps_are_dropped_oldest_first_and_each_is_announced() {
    let r = registry();
    // By count: the oldest undo steps go first, each announced by the commit that caused it.
    let limits = MemoryLimits { max_steps: 2, ..MemoryLimits::default() };
    let mut session = fresh(&r).with_memory_limits(limits).unwrap();
    let mut commands = Vec::new();
    for name in ["A", "B", "C", "D"] {
        let settled = step(&r, &mut session, "layer.add", json!({ "core": "world.land", "name": name })).unwrap();
        let c = committed(&settled)[0];
        commands.push(c.command);
        let drops = c.outcome.notices.iter().filter(|n| n.english().contains("Dropped")).count();
        assert_eq!(drops, usize::from(commands.len() > 2), "{name}");
    }
    let kept: Vec<_> = session.history().undo_steps().map(|s| s.command).collect();
    assert_eq!(kept, commands[2..]);

    // By memory: three large fills undone live only in redo; the one furthest from the present
    // goes first, until what is left fits.
    let mut session = fresh(&r);
    let mut object = 0;
    for x in [-500.0, 0.0, 500.0] {
        let out = call(&r, &mut session, "land.fill_polygon", disc(x, 0.0, 4000)).unwrap();
        let id = ObjectId::from_raw(out.value["ids"]["object"].as_u64().unwrap()).unwrap();
        object = crate::object_bytes(session.map().unwrap().object(id).unwrap());
    }
    for _ in 0..3 {
        call(&r, &mut session, "history.undo", json!({})).unwrap();
    }
    let redo: Vec<_> = session.history().redo_steps().map(|s| s.command).collect();
    let limits = MemoryLimits { history_cap: object * 3 / 2, ..session.memory_limits() };
    let mut session = session.with_memory_limits(limits).unwrap();
    let report = session.measure_memory();
    let dropped: Vec<_> = report.dropped.iter().map(|d| d.command).collect();
    assert_eq!(dropped, [redo[2], redo[1]], "furthest from the present first");
    assert!(report.dropped.iter().all(|d| d.reason == DropReason::HistoryCap && d.bytes >= object));
    assert_eq!(report.notices().len(), 2, "each drop is announced");
    assert!(report.accounts.history <= limits.history_cap);
    assert_eq!(session.history().redo_steps().map(|s| s.command).collect::<Vec<_>>(), [redo[0]]);
}

#[test]
fn pending_views_are_never_evicted_and_large_jobs_are_refused_instead() {
    let r = registry();
    let (mut session, _) = world_session();
    call(&r, &mut session, "layer.add", json!({ "core": "world.land", "name": "A" })).unwrap();
    let limits = MemoryLimits { budget: 1, history_cap: 1, ..MemoryLimits::default() };
    let mut session = session.with_memory_limits(limits).unwrap();
    // Edits without provisional ids, so the views do not change when the first commits.
    let txs: Vec<TxId> = (0..3).map(|i| admit(&r, &mut session, "layer.add", json!({ "core": "world.water", "name": format!("P{i}") })).unwrap().tx).collect();
    let newest = hash(session.view().0);
    session.set_cache_bytes(1 << 20);

    let Some(Settled::Committed(c)) = session.commit_next() else { panic!("the first edit commits") };
    assert_eq!(c.tx, txs[0]);
    assert!(c.outcome.notices.iter().any(|n| n.english().contains("Dropped")), "the over-budget drop is announced");
    assert!(session.history().is_empty(), "history goes before anything pending");
    assert_eq!(session.pending().map(|(t, _)| t).collect::<Vec<_>>(), txs[1..]);
    assert_eq!(hash(session.view().0), newest, "the pending views are intact");
    let accounts = session.memory();
    assert!(accounts.speculative > 0 && accounts.history == 0, "{accounts:?}");
    assert_eq!(session.cache_allowance(), 0, "the host evicts every cache");
    assert!(matches!(session.check_job(1), Err(ToolError::OverBudget { .. })));
    assert!(!session.check_job(1).unwrap_err().message().english().is_empty());
    assert_eq!(committed(&session.settle()).len(), 2, "both pending edits still commit");
}

#[test]
fn surfaces_are_held_and_never_evicted() {
    let r = registry();
    let mut session = fresh(&r);
    call(&r, &mut session, "land.fill_polygon", disc(0.0, 0.0, 4000)).unwrap();
    call(&r, &mut session, "history.undo", json!({})).unwrap();
    let before = session.measure_memory().accounts;
    assert!(before.history > 0 && before.surfaces == 0 && before.derived == 0, "{before:?}");
    let caches = session.cache_allowance();
    assert_eq!(session.surface_allowance(), caches, "with no surfaces, they may have what the caches may");
    // A report however large does not hide what else is held.
    session.set_surface_bytes(u64::MAX);
    assert_eq!(session.surface_allowance(), caches, "u64::MAX surfaces cannot raise their allowance");

    // Held, and kept by every measurement; the caches give way to them at once, and never the
    // other way round.
    let surfaces = before.history;
    session.set_surface_bytes(surfaces);
    session.set_cache_bytes(caches);
    let held = session.measure_memory().accounts;
    assert_eq!(held.surfaces, surfaces, "a measurement keeps what the host reported");
    assert_eq!(held.held(), before.held() + surfaces);
    assert_eq!(session.cache_allowance(), caches - surfaces, "the caches give way");
    assert_eq!(session.surface_allowance(), caches, "the caches do not take the surfaces' room");

    // Under pressure history gives way to them: a budget that leaves history only half of itself
    // beside the surfaces drops its step for the budget, and keeps the surfaces.
    let others = held.held() - held.history - held.derived;
    let budget = others + held.history / 2;
    let mut session = session.with_memory_limits(MemoryLimits { budget, history_cap: budget, ..MemoryLimits::default() }).unwrap();
    let report = session.measure_memory();
    assert_eq!(report.dropped.iter().map(|d| d.reason).collect::<Vec<_>>(), [DropReason::Budget]);
    assert_eq!(report.accounts.surfaces, surfaces, "the surfaces are never evicted");

    // The edges: a budget that everything else fills leaves them nothing, and one past it nothing
    // either (not a wrapped count); the surfaces past what they may hold stay counted.
    let rest = session.memory().held() - surfaces;
    for budget in [rest, rest - 1] {
        let mut s = session.clone().with_memory_limits(MemoryLimits { budget, history_cap: budget, ..MemoryLimits::default() }).unwrap();
        assert_eq!(s.surface_allowance(), 0, "budget {budget} beside {rest} held");
        assert_eq!(s.measure_memory().accounts.surfaces, surfaces);
    }
    let mut s = session.with_memory_limits(MemoryLimits { budget: rest + 1, history_cap: rest + 1, ..MemoryLimits::default() }).unwrap();
    assert_eq!(s.surface_allowance(), 1, "one byte past what everything else holds");
}

#[test]
fn pinned_snapshots_are_counted_while_held() {
    let r = registry();
    let mut session = fresh(&r);
    call(&r, &mut session, "land.fill_polygon", disc(0.0, 0.0, 2000)).unwrap();
    let pinned = session.pin(fantasymapcraft_engine::Keys::whole_map());
    call(&r, &mut session, "history.undo", json!({})).unwrap();
    // The pin reaches the undone object before history does: history keeps nothing extra.
    let held = session.measure_memory().accounts;
    assert!(held.pinned > 0 && held.history < held.pinned, "{held:?}");
    drop(pinned);
    let released = session.measure_memory().accounts;
    assert_eq!(released.pinned, 0);
    assert!(released.history >= held.pinned, "{released:?}");
}

/// Random edits, undos and redos against a model of two stacks of semantic hashes; every
/// committed patch group, replayed on the starting map like a journal, gives the committed map.
#[test]
fn random_edit_undo_redo_sequences_match_a_model() {
    let r = registry();
    for seed in 0..12u64 {
        let mut rng = Rng(0xd0_0000 + seed);
        let (mut session, start) = world_session();
        let mut bk = Bookkeeping::default();
        bk.ids.raise_floor(start.max_id().unwrap().raw() + 1);
        let mut replayed = start.clone();
        let (mut undo, mut redo): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
        for op in 0..40 {
            let before = hash(session.map());
            let (name, params) = match rng.below(10) {
                0..=2 => ("history.undo", json!({})),
                3 => ("history.redo", json!({})),
                4 => {
                    let core = ["world.land", "world.water"][rng.below(2)];
                    ("layer.add", json!({ "core": core, "name": format!("L{op}"), "group": rng.below(3) == 0 }))
                }
                5 => ("layer.remove", json!({ "layer": 1 + rng.below(40) })),
                6 => ("layer.move", json!({ "layer": 1 + rng.below(40), "to": rng.below(3) })),
                7 => ("layer.set_locked", json!({ "core": "world.land", "on": rng.below(2) == 0 })),
                8 => ("layer.set_visible", json!({ "layer": 1 + rng.below(40), "on": rng.below(2) == 0 })),
                _ => {
                    let (x, y) = (rng.below(100) as f64, rng.below(100) as f64);
                    ("land.fill_polygon", json!({ "rings": [[[x, y], [x + 20.0, y], [x, y + 20.0]]] }))
                }
            };
            let label = format!("seed {seed} op {op}: {name} {params}");
            let result = step(&r, &mut session, name, params);
            let groups: Vec<Committed> = match &result {
                Ok(s) => committed(s).into_iter().cloned().collect(),
                Err(_) => Vec::new(),
            };
            match (name, &result) {
                ("history.undo", Ok(_)) => {
                    assert_eq!(Some(hash(session.map())), undo.pop(), "{label}");
                    redo.push(before);
                }
                ("history.undo", Err(e)) => assert!(undo.is_empty() && e.error == ToolError::NothingToUndo, "{label}: {:?}", e.error),
                ("history.redo", Ok(_)) => {
                    assert_eq!(Some(hash(session.map())), redo.pop(), "{label}");
                    undo.push(before);
                }
                ("history.redo", Err(e)) => assert!(redo.is_empty() && e.error == ToolError::NothingToRedo, "{label}: {:?}", e.error),
                (_, Ok(_)) => {
                    let c = groups.first().unwrap_or_else(|| panic!("{label}: an edit that succeeded committed nothing"));
                    if !c.patches.is_empty() {
                        undo.push(before);
                        redo.clear();
                    }
                }
                (_, Err(_)) => assert_eq!(hash(session.map()), before, "{label}: a refusal changes nothing"),
            }
            for g in &groups {
                for p in &g.patches {
                    replayed = p.apply(Some(&replayed), &mut bk).unwrap_or_else(|e| panic!("{label}: {p:?} does not replay: {e}"));
                }
                assert!(g.moved.is_some() == name.starts_with("history."), "{label}");
            }
            assert_eq!(replayed.semantic_hash(), session.map().unwrap().semantic_hash(), "{label}: the journal replays to the committed map");
            assert_eq!(session.history().undo_steps().count(), undo.len(), "{label}");
            assert_eq!(session.history().redo_steps().count(), redo.len(), "{label}");
        }
    }
}

#[test]
fn an_incomplete_measurement_grants_no_cache_and_admits_no_job() {
    let r = registry();
    let (mut session, _) = world_session();
    call(&r, &mut session, "layer.add", json!({ "core": "world.land", "name": "A" })).unwrap();
    let limits = MemoryLimits { max_visits: 3, ..MemoryLimits::default() };
    let mut session = session.with_memory_limits(limits).unwrap();
    let report = session.measure_memory();
    assert!(!report.complete && !session.memory_known());
    assert!(report.notices().iter().any(|n| n.english().contains("could not be measured")));
    assert!(report.dropped.is_empty(), "nothing is dropped on an incomplete measurement");
    assert_eq!(session.cache_allowance(), 0, "an underestimate grants no cache");
    assert_eq!(session.surface_allowance(), 0, "nor any room for surfaces");
    assert_eq!(session.check_job(1), Err(ToolError::MemoryUnknown));
    // Within its limit again, the same session measures fully and admits the job.
    let limits = MemoryLimits { max_visits: MemoryLimits::default().max_visits, ..limits };
    let mut session = session.with_memory_limits(limits).unwrap();
    assert_eq!(session.check_job(1), Ok(()));
    assert!(session.memory_known() && session.cache_allowance() > 0);
}

#[test]
fn the_cache_allowance_sees_views_admitted_since_the_last_measurement() {
    let r = registry();
    let (mut session, _) = world_session();
    assert!(session.measure_memory().complete);
    let before = session.cache_allowance();
    // A large pending view, with no commit and no job check in between.
    admit(&r, &mut session, "land.fill_polygon", disc(0.0, 0.0, 4000)).unwrap();
    assert!(!session.memory_known(), "an admission makes the last measurement stale");
    let after = session.cache_allowance();
    assert!(after < before, "the allowance leaves room for the pending view: {before} → {after}");
    assert!(session.memory().speculative >= before - after);
}
