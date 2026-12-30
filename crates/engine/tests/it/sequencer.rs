//! The transaction sequencer: admission order, speculative views, rebase on withdrawal and
//! failure, tags, pins, re-keyed ids, retries and seeds.

use craft_testkit::hostile::Rng;
use fantasymapcraft_base::{CommandId, InvocationId, ObjectId, Seed, TxId};
use fantasymapcraft_brush_model::{EntryContent, Owner};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, Payload};
use fantasymapcraft_engine::session::{MAX_PENDING, MAX_UNREPORTED};
use fantasymapcraft_engine::{InvocationStatus, Key, Keys, Publication, Session, Settled, ToolError, TxState};
use fantasymapcraft_format::Patch;
use serde_json::{Value, json};

use crate::{WORLD_LOOK, admit, admit_as, call, look, registry, submit, world_session};

fn hash(map: Option<&Map>) -> String {
    map.unwrap().semantic_hash().to_string()
}

fn tx_of(v: &Value) -> TxId {
    TxId::new(v["tx"].as_u64().unwrap()).unwrap()
}

fn fill(x: f64, y: f64) -> Value {
    json!({ "rings": [[[x, y], [x + 8.0, y], [x + 8.0, y + 8.0], [x, y + 8.0]]] })
}

/// The entry of the land object `id` in `map`, and the owners of its outline.
fn entry_of(map: &Map, id: ObjectId) -> (ObjectId, Seed, Vec<Owner>) {
    let Payload::Painted { painted, .. } = &map.object(id).unwrap().content().payload else { panic!("not painted") };
    let EntryContent::Polygon(e) = &*painted.entries[0] else { panic!("not a polygon entry") };
    (e.id, e.seed, painted.outline.owners().collect())
}

#[test]
fn pending_edits_stack_as_views_and_commit_in_admission_order() {
    let r = registry();
    let (mut session, map) = world_session();
    let edits = [
        ("layer.add", json!({ "core": "world.land", "name": "Isles" })),
        ("layer.set_visible", json!({ "core": "world.water", "on": false })),
        ("paper.set", json!({ "pack": "test-engine", "preset": "rough" })),
    ];
    let txs: Vec<TxId> = edits.iter().map(|(id, p)| tx_of(&admit(&r, &mut session, id, p.clone()).unwrap().value)).collect();
    assert!(txs.windows(2).all(|w| w[0] < w[1]), "TxIds follow admission");
    assert!(session.pending().all(|(_, s)| s == TxState::Sealed));
    assert_eq!(hash(session.map()), map.semantic_hash().to_string(), "nothing pending is in the committed map");

    // The newest view is the edits applied in order, as serial commits give it; queries read it.
    let mut serial = world_session().0;
    for (id, p) in &edits {
        call(&r, &mut serial, id, p.clone()).unwrap();
    }
    let view = hash(session.view().0);
    assert_eq!(view, hash(serial.map()));
    assert_eq!(call(&r, &mut session.clone(), "map.describe", json!({})).unwrap().value["semantic_hash"], view.as_str());

    // Commits follow admission, with consecutive command ids, and publish that same view.
    let settled = session.settle();
    let order: Vec<TxId> = settled.iter().map(Settled::tx).collect();
    assert_eq!(order, txs);
    let commands: Vec<u64> = settled.iter().map(|s| if let Settled::Committed(c) = s { c.command.get() } else { panic!("{s:?}") }).collect();
    assert!(commands.windows(2).all(|w| w[1] == w[0] + 1));
    assert_eq!(hash(session.map()), view);
    assert!(txs.iter().all(|t| session.state(*t) == Some(TxState::Committed)));
}

#[test]
fn provisional_ids_are_rekeyed_alike_in_the_outcome_the_patches_and_the_map() {
    let r = registry();
    let (mut session, _) = world_session();
    let pending = admit(&r, &mut session, "land.fill_polygon", fill(16.0, 16.0)).unwrap().value;
    let later = admit(&r, &mut session, "land.fill_polygon", fill(48.0, 48.0)).unwrap().value;
    let object = ObjectId::from_raw(pending["ids"]["object"].as_u64().unwrap()).unwrap();
    let provisional = ObjectId::from_raw(pending["ids"]["entry"].as_u64().unwrap()).unwrap();
    assert!(provisional.is_derived());
    assert_eq!(entry_of(session.view().0.unwrap(), object).0, provisional, "the view holds the provisional id");

    let settled = session.settle();
    let Settled::Committed(c) = &settled[0] else { panic!("{settled:?}") };
    let final_id = ObjectId::from_raw(c.outcome.value["ids"]["entry"].as_u64().unwrap()).unwrap();
    assert_eq!(final_id, ObjectId::derived(object, c.command, 0));
    assert_ne!(final_id, provisional);
    let (in_map, _, owners) = entry_of(session.map().unwrap(), object);
    assert_eq!(in_map, final_id);
    assert!(owners.iter().all(|o| *o == Owner::Entry(final_id)), "the outline is owned by the re-keyed entry");
    let Some(Patch::ObjectInsert { content, .. }) = c.patches.first() else { panic!("{:?}", c.patches) };
    let Payload::Painted { painted, .. } = &content.payload else { panic!() };
    assert_eq!(painted.entries[0].id(), final_id, "the patch the journal gets is re-keyed");
    // The later transaction was rebased onto the re-keyed map, kept its own provisional id, and
    // had it re-keyed by its own commit.
    let Settled::Committed(c2) = &settled[1] else { panic!("{settled:?}") };
    assert_eq!(c2.tx, tx_of(&later));
    let object2 = ObjectId::from_raw(later["ids"]["object"].as_u64().unwrap()).unwrap();
    assert_eq!(entry_of(session.map().unwrap(), object2).0, ObjectId::derived(object2, c2.command, 0));
    assert!(session.map().unwrap().validate().is_ok());
}

#[test]
fn withdrawal_and_failure_change_nothing_committed_and_rebase_what_follows() {
    let r = registry();
    let (mut session, map) = world_session();
    let group = admit(&r, &mut session, "layer.add", json!({ "core": "world.land", "name": "Group", "group": true })).unwrap().value;
    let g = group["ids"]["layer"].as_u64().unwrap();
    let inside = tx_of(&admit(&r, &mut session, "layer.add", json!({ "core": "world.land", "name": "Inner", "parent": g })).unwrap().value);
    let water = admit(&r, &mut session, "layer.set_visible", json!({ "core": "world.water", "on": false })).unwrap();

    // Withdrawing the group fails the layer inside it, which read the land layer it changed; the
    // water edit, which did not, keeps its result on a new base.
    session.withdraw(tx_of(&group)).unwrap();
    assert_eq!(session.state(tx_of(&group)), Some(TxState::Cancelled));
    assert_eq!(session.state(inside), Some(TxState::Failed));
    assert_eq!(session.pending().collect::<Vec<_>>(), [(water.tx, TxState::Sealed)]);
    assert_ne!(session.view().1, water.view, "its view was rebuilt on the new base");
    assert_eq!(hash(session.map()), map.semantic_hash().to_string());
    assert!(matches!(session.withdraw(tx_of(&group)), Err(ToolError::NotPending { .. })));

    // An edit that does not apply fails at admission and changes nothing.
    let failed = admit(&r, &mut session, "layer.remove", json!({ "layer": 3 })).unwrap_err();
    assert!(matches!(failed.error, ToolError::Failed(_)), "{:?}", failed.error);
    assert_eq!(hash(session.map()), map.semantic_hash().to_string());

    // The rebase's failure is reported, with its reason, before the commit that follows it; and
    // stays known by transaction, though no invocation id named it.
    let settled = session.settle();
    assert_eq!(settled.iter().map(Settled::tx).collect::<Vec<_>>(), [inside, water.tx]);
    let Settled::Failed { error, .. } = &settled[0] else { panic!("{settled:?}") };
    assert!(matches!(error, ToolError::Failed(_)), "{error:?}");
    assert_eq!(session.failure(inside), Some(error));
    let Settled::Committed(c) = &settled[1] else { panic!() };
    assert_eq!(c.command, CommandId::new(1).unwrap(), "withdrawn and failed transactions consume no command id");
    assert!(session.settle().is_empty(), "each failure is reported once");
}

#[test]
fn a_stale_tagged_result_is_dropped_and_a_current_one_applied() {
    let r = registry();
    let (mut session, _) = world_session();
    let first = tx_of(&admit(&r, &mut session, "layer.add", json!({ "core": "world.land", "name": "A" })).unwrap().value);
    let second = tx_of(&admit(&r, &mut session, "layer.set_locked", json!({ "core": "world.water", "on": true })).unwrap().value);
    let stale = session.compute(second).unwrap();
    assert_eq!(stale.tag().tx, second);
    session.withdraw(first).unwrap();
    assert_eq!(session.publish(stale), Publication::Dropped, "its base view changed");
    let current = session.compute(second).unwrap();
    assert_eq!(session.publish(current), Publication::Applied);
    let late = session.compute(second).unwrap();
    session.settle();
    assert_eq!(session.publish(late), Publication::Dropped, "its transaction committed");
    assert!(session.compute(second).is_none());
}

#[test]
fn a_job_is_refused_only_when_what_it_reads_changed() {
    let r = registry();
    let (mut session, _) = world_session();
    let paper = session.pin(Keys::of([Key::Paper]));
    let water = session.pin(Keys::of([Key::Core(CoreKind::WorldWater)]));
    let whole = session.pin(Keys::whole_map());
    assert!(paper.map.is_some());
    call(&r, &mut session, "layer.set_visible", json!({ "core": "world.water", "on": false })).unwrap();
    assert_eq!(session.check_pin(&paper.pin), Ok(()));
    assert_eq!(session.check_pin(&water.pin), Err(ToolError::BaseChanged));
    assert_eq!(session.check_pin(&whole.pin), Err(ToolError::BaseChanged));
    // A pending edit is not a change to the committed map.
    let again = session.pin(Keys::of([Key::Core(CoreKind::WorldWater)]));
    admit(&r, &mut session, "layer.set_visible", json!({ "core": "world.water", "on": true })).unwrap();
    assert_eq!(session.check_pin(&again.pin), Ok(()));
}

#[test]
fn a_retried_invocation_applies_once() {
    let r = registry();
    let (mut session, _) = world_session();
    let id = InvocationId::new("req-1").unwrap();
    let params = json!({ "core": "world.land", "name": "Once" });
    let first = submit(&r, &mut session, &id, "layer.add", params.clone()).unwrap();
    let after = hash(session.map());
    let again = submit(&r, &mut session, &id, "layer.add", params).unwrap();
    assert_eq!(again, first, "the original outcome");
    assert_eq!(hash(session.map()), after, "applied once");
    assert!(matches!(session.invocation_status(&id), InvocationStatus::Committed(_)));
    let other = submit(&r, &mut session, &id, "layer.add", json!({ "core": "world.land", "name": "Twice" })).unwrap_err();
    assert!(matches!(other.error, ToolError::InvocationReused { .. }));

    // A retry while the original is pending attaches to it.
    let pending = InvocationId::new("req-2").unwrap();
    let params = json!({ "core": "world.water", "on": false });
    let admitted = admit_as(&r, &mut session, Some(&pending), "layer.set_visible", params.clone()).unwrap();
    assert_eq!(session.invocation_status(&pending), InvocationStatus::Pending(admitted.tx));
    let out = submit(&r, &mut session, &pending, "layer.set_visible", params).unwrap();
    assert_eq!(tx_of(&out.value), admitted.tx);
    assert_eq!(session.state(TxId::new(admitted.tx.get() + 1).unwrap()), None, "no second transaction");

    // A failed request keeps its failure, even once it would apply: a new id tries again. Its
    // parent group is the next id the session allocates, made after the failure.
    let failing = InvocationId::new("req-3").unwrap();
    let probe = admit(&r, &mut session.clone(), "layer.add", json!({ "core": "world.land", "name": "G", "group": true })).unwrap();
    let parent = probe.value["ids"]["layer"].as_u64().unwrap() + 1;
    let params = json!({ "core": "world.land", "name": "Inner", "parent": parent });
    let failed = submit(&r, &mut session, &failing, "layer.add", params.clone()).unwrap_err();
    assert!(matches!(failed.error, ToolError::Failed(_)), "{:?}", failed.error);
    let made = call(&r, &mut session, "layer.add", json!({ "core": "world.land", "name": "G", "group": true })).unwrap();
    assert_eq!(made.value["ids"]["layer"].as_u64(), Some(parent), "the parent exists now");
    let before = hash(session.map());
    assert_eq!(submit(&r, &mut session, &failing, "layer.add", params.clone()).unwrap_err().error, failed.error);
    assert_eq!(hash(session.map()), before, "nothing applied");
    assert!(submit(&r, &mut session, &InvocationId::new("req-3b").unwrap(), "layer.add", params).is_ok(), "a new id tries again");
    let before = hash(session.map());
    assert_eq!(session.invocation_status(&failing), InvocationStatus::Failed(failed.error));

    // A withdrawn request stays withdrawn.
    let withdrawn = InvocationId::new("req-4").unwrap();
    let params = json!({ "core": "world.land", "name": "Gone" });
    let admitted = admit_as(&r, &mut session, Some(&withdrawn), "layer.add", params.clone()).unwrap();
    session.withdraw(admitted.tx).unwrap();
    let again = submit(&r, &mut session, &withdrawn, "layer.add", params).unwrap_err();
    assert_eq!(again.error, ToolError::Withdrawn { tx: admitted.tx.get() });
    assert_eq!(hash(session.map()), before, "nothing applied");
    assert_eq!(session.invocation_status(&withdrawn), InvocationStatus::Cancelled(admitted.tx));
    assert_eq!(InvocationStatus::Unknown, session.invocation_status(&InvocationId::new("never").unwrap()));
}

#[test]
fn unreported_failures_hold_back_admission_and_are_never_dropped() {
    let r = registry();
    let (mut session, _) = world_session();
    // Each round leaves one failure unreported: a layer inside a group, the group withdrawn.
    let mut failed = Vec::new();
    let refusal = loop {
        let group = match admit(&r, &mut session, "layer.add", json!({ "core": "world.land", "name": "G", "group": true })) {
            Ok(a) => a,
            Err(e) => break e,
        };
        let g = group.value["ids"]["layer"].as_u64().unwrap();
        let child = admit(&r, &mut session, "layer.add", json!({ "core": "world.land", "name": "C", "parent": g }));
        session.withdraw(group.tx).unwrap();
        match child {
            Ok(c) => failed.push(c.tx),
            Err(e) => break e,
        }
    };
    assert!(matches!(refusal.error, ToolError::Unreported { .. }), "{:?}", refusal.error);
    assert!(failed.len() >= MAX_UNREPORTED - 1, "the queue filled: {}", failed.len());
    // Unreported failures and pending edits together stay within the bound: fill it with pending
    // edits, and `invoke` is refused as well.
    let mut waiting = Vec::new();
    while let Ok(a) = admit(&r, &mut session, "layer.set_locked", json!({ "core": "world.water", "on": true })) {
        waiting.push(a.tx);
    }
    assert_eq!(failed.len() + waiting.len(), MAX_UNREPORTED);
    let blocked = call(&r, &mut session, "layer.set_visible", json!({ "core": "world.water", "on": false })).unwrap_err();
    assert!(matches!(blocked.error, ToolError::Unreported { .. }), "{:?}", blocked.error);
    // Settling reports every failure, in order, each with its reason, then the commits; then
    // admission resumes.
    let settled = session.settle();
    assert_eq!(settled.iter().map(Settled::tx).collect::<Vec<_>>(), [failed.clone(), waiting].concat());
    assert!(settled[..failed.len()].iter().all(|s| matches!(s, Settled::Failed { error: ToolError::Failed(_), .. })));
    assert!(call(&r, &mut session, "layer.set_visible", json!({ "core": "world.water", "on": false })).is_ok());
}

/// Edits waiting to commit are bounded: one more is refused, saying how many can wait, and is taken once they are settled.
#[test]
fn an_edit_past_the_most_that_can_wait_is_refused_as_busy() {
    let r = registry();
    let (mut session, _) = world_session();
    let lock = |session: &mut Session, on: bool| admit(&r, session, "layer.set_locked", json!({ "core": "world.water", "on": on }));
    for k in 0..MAX_PENDING {
        lock(&mut session, k % 2 == 0).unwrap();
    }
    let refused = lock(&mut session, true).unwrap_err();
    assert!(matches!(refused.error, ToolError::Busy { max } if max as usize == MAX_PENDING), "{:?}", refused.error);
    let settled = session.settle();
    assert_eq!(settled.iter().filter(|s| matches!(s, Settled::Committed(_))).count(), MAX_PENDING, "nothing that waited is lost");
    lock(&mut session, true).unwrap();
}

#[test]
fn an_invoked_edit_leaves_earlier_failures_for_settle_to_report() {
    let r = registry();
    let (mut session, _) = world_session();
    let group = admit(&r, &mut session, "layer.add", json!({ "core": "world.land", "name": "G", "group": true })).unwrap();
    let g = group.value["ids"]["layer"].as_u64().unwrap();
    let child = admit(&r, &mut session, "layer.add", json!({ "core": "world.land", "name": "C", "parent": g })).unwrap();
    session.withdraw(group.tx).unwrap();
    assert!(call(&r, &mut session, "layer.set_visible", json!({ "core": "world.water", "on": false })).is_ok());
    let settled = session.settle();
    assert_eq!(settled.iter().map(Settled::tx).collect::<Vec<_>>(), [child.tx], "the child's failure waited for settle");
}

#[test]
fn the_ledger_never_forgets_a_pending_invocation() {
    let r = registry();
    let mut session = world_session().0.with_invocation_capacity(3);
    let held = InvocationId::new("held").unwrap();
    let params = json!({ "core": "world.land", "name": "Held" });
    let admitted = admit_as(&r, &mut session, Some(&held), "layer.add", params.clone()).unwrap();
    // Far more settled requests than the ledger holds: the oldest settled ones are dropped.
    for n in 0..20 {
        let id = InvocationId::new(format!("fail-{n}")).unwrap();
        submit(&r, &mut session, &id, "layer.remove", json!({ "layer": 3 })).unwrap_err();
    }
    assert_eq!(session.invocation_status(&InvocationId::new("fail-0").unwrap()), InvocationStatus::Unknown);
    assert_eq!(session.invocation_status(&held), InvocationStatus::Pending(admitted.tx));
    let layers = |s: &Session| s.map().unwrap().layer(CoreKind::WorldLand).unwrap().nodes.len();
    let before = layers(&session);
    let out = submit(&r, &mut session, &held, "layer.add", params).unwrap();
    assert_eq!(tx_of(&out.value), admitted.tx, "the retry attached to the original");
    assert_eq!(layers(&session), before + 1, "applied once");

    // When every entry is pending, a new named request is refused before it is admitted; one
    // without an id is not tracked, so it still runs.
    let mut full = world_session().0.with_invocation_capacity(2);
    for n in 0..2 {
        let id = InvocationId::new(format!("p-{n}")).unwrap();
        admit_as(&r, &mut full, Some(&id), "layer.set_visible", json!({ "core": "world.water", "on": n == 0 })).unwrap();
    }
    let third = admit_as(&r, &mut full, Some(&InvocationId::new("p-2").unwrap()), "layer.add", json!({ "core": "world.land", "name": "X" }));
    assert!(matches!(third.unwrap_err().error, ToolError::LedgerFull { max: 2 }));
    assert!(admit(&r, &mut full, "layer.add", json!({ "core": "world.land", "name": "X" })).is_ok());
    assert_eq!(full.pending().count(), 3);
}

#[test]
fn resolved_seeds_follow_the_map_seed_and_the_transaction() {
    let r = registry();
    let (mut a, map) = world_session();
    let mut b = a.clone();
    let out_a = call(&r, &mut a, "land.fill_polygon", fill(0.0, 0.0)).unwrap().value;
    let out_b = call(&r, &mut b, "land.fill_polygon", fill(40.0, 40.0)).unwrap().value;
    let seed = |v: &Value| Seed(v["seed"].as_u64().unwrap());
    assert_eq!(seed(&out_a), Seed::for_transaction(map.meta().seed, tx_of(&out_a)));
    assert_eq!(seed(&out_a), seed(&out_b), "same map seed and transaction, other parameters");
    let object = ObjectId::from_raw(out_a["ids"]["object"].as_u64().unwrap()).unwrap();
    assert_eq!(entry_of(a.map().unwrap(), object).1, seed(&out_a), "the stored entry has the resolved seed");
    // A later transaction resolves another seed.
    let next = call(&r, &mut a, "land.fill_polygon", fill(0.0, 0.0)).unwrap().value;
    assert_ne!(seed(&next), seed(&out_a));
}

#[test]
fn a_new_map_takes_its_identity_from_the_nonce_and_its_transaction() {
    let r = registry();
    let new = |nonce: [u8; 16], params: Value| {
        let mut s = Session::new().with_look(look(WORLD_LOOK)).with_nonce(nonce);
        let out = call(&r, &mut s, "map.new", params).unwrap();
        (s, out.value)
    };
    let (mut s, out) = new([1; 16], json!({ "kind": "world", "title": "Coast", "seed": 5 }));
    let map = s.map().unwrap();
    assert_eq!((map.meta().seed, map.meta().title.as_str()), (Seed(5), "Coast"));
    assert_eq!(out["seed"], 5);
    assert_eq!(out["ids"][CoreKind::WorldLand.id()].as_u64(), Some(map.layer(CoreKind::WorldLand).unwrap().insert_into.0.raw()));
    assert!(call(&r, &mut s, "render.preview", json!({ "max_side": 8 })).is_ok(), "drawn in the session's look");
    assert_eq!(call(&r, &mut s, "map.new", json!({ "kind": "city" })).unwrap_err().error, ToolError::MapOpen);
    // Without a seed: chosen from the nonce, the same for the same nonce, and returned.
    let (a, out_a) = new([2; 16], json!({ "kind": "battle" }));
    let (b, out_b) = new([2; 16], json!({ "kind": "battle" }));
    let (c, out_c) = new([3; 16], json!({ "kind": "battle" }));
    assert_eq!(out_a["seed"], out_b["seed"]);
    assert_ne!(out_a["seed"], out_c["seed"]);
    assert_eq!(a.map().unwrap().meta().id, b.map().unwrap().meta().id);
    assert_ne!(a.map().unwrap().meta().id, c.map().unwrap().meta().id);
    assert_eq!(out_c["seed"].as_u64(), Some(c.map().unwrap().meta().seed.0));
}

/// One random step of the interleaving property.
fn random_step(r: &fantasymapcraft_engine::Registry, s: &mut Session, rng: &mut Rng, layers: &mut Vec<u64>, trace: &mut Trace) {
    let cores = ["world.paper", "world.land", "world.water", "world.terrain"];
    let pick_layer =
        |rng: &mut Rng, layers: &[u64]| if layers.is_empty() || rng.below(5) == 0 { 2 + rng.below(9) as u64 } else { layers[rng.below(layers.len())] };
    let edit = match rng.below(12) {
        0 | 1 => ("layer.add", json!({ "core": cores[rng.below(cores.len())], "name": "L", "group": rng.below(3) == 0 })),
        2 => match trace.made_groups.get(rng.below(trace.made_groups.len().max(1))) {
            Some(&(core, g)) => ("layer.add", json!({ "core": core, "name": "In", "parent": g })),
            None => ("layer.add", json!({ "core": "world.land", "name": "In", "parent": pick_layer(rng, layers) })),
        },
        3 => ("layer.remove", json!({ "layer": pick_layer(rng, layers) })),
        4 => ("layer.move", json!({ "layer": pick_layer(rng, layers), "to": rng.below(3) })),
        5 => ("layer.set_locked", json!({ "core": cores[1 + rng.below(3)], "on": rng.below(2) == 0 })),
        6 => ("layer.set_visible", json!({ "layer": pick_layer(rng, layers), "on": rng.below(2) == 0 })),
        7 => ("paper.set", json!({ "pack": "test-engine", "preset": "rough" })),
        _ => {
            let (x, y) = (rng.below(64) as f64, rng.below(64) as f64);
            let mut p = fill(x, y);
            if rng.below(3) == 0 {
                p["layer"] = json!(pick_layer(rng, layers));
            }
            ("land.fill_polygon", p)
        }
    };
    match rng.below(10) {
        0..=5 => {
            if let Ok(a) = admit(r, s, edit.0, edit.1) {
                if let (Some(id), true) = (a.value["ids"]["layer"].as_u64(), a.value["group"] == true) {
                    trace.made_groups.push((a.value["core"].as_str().and_then(|c| cores.iter().find(|k| **k == c)).copied().unwrap_or("world.land"), id));
                }
                layers.extend(a.value["ids"]["layer"].as_u64());
                trace.admitted.push(a.tx);
            }
        }
        6 => {
            let pending: Vec<TxId> = s.pending().map(|(t, _)| t).collect();
            if !pending.is_empty() {
                s.withdraw(pending[rng.below(pending.len())]).unwrap();
                trace.withdrawn += 1;
            }
        }
        7 | 8 => trace.groups.extend(s.commit_next()),
        _ => trace.groups.extend(s.settle()),
    }
}

#[test]
fn random_interleavings_commit_what_replaying_their_patch_groups_gives() {
    let r = registry();
    let (mut withdrawn, mut rebased_away, mut fills) = (0, 0, 0);
    for seed in 0..24u64 {
        let (mut session, start) = world_session();
        let mut rng = Rng(0xc0ff_ee00 + seed);
        let (mut layers, mut trace) = (Vec::new(), Trace::default());
        for _ in 0..60 {
            random_step(&r, &mut session, &mut rng, &mut layers, &mut trace);
        }
        trace.groups.extend(session.settle());
        withdrawn += trace.withdrawn;
        // Admitted, then failed: on a rebase or at commit.
        rebased_away += trace.admitted.iter().filter(|t| session.state(**t) == Some(TxState::Failed)).count();
        // Commits follow admission order, with command ids 1, 2, 3, ...
        let committed: Vec<_> = trace.groups.iter().filter_map(|g| if let Settled::Committed(c) = g { Some(c) } else { None }).collect();
        fills += committed.iter().filter(|c| c.outcome.value["ids"].get("entry").is_some()).count();
        assert!(committed.windows(2).all(|w| w[0].tx < w[1].tx), "seed {seed}: commit order is admission order");
        assert!(committed.iter().enumerate().all(|(i, c)| c.command.get() == i as u64 + 1), "seed {seed}: contiguous command ids");
        // Replaying the committed patch groups on the start map, as the journal will, gives the
        // committed map.
        let mut bk = Bookkeeping::default();
        bk.ids.raise_floor(start.max_id().unwrap().raw() + 1);
        let mut map = start.clone();
        for c in &committed {
            for p in &c.patches {
                map = p.apply(Some(&map), &mut bk).unwrap();
            }
        }
        assert_eq!(map.semantic_hash(), session.map().unwrap().semantic_hash(), "seed {seed}");
        assert!(session.map().unwrap().validate().is_ok());
    }
    // The interleavings reach the paths that matter: withdrawals, transactions that a rebase
    // failed, and re-keyed commits.
    assert!(withdrawn > 0 && rebased_away > 0 && fills > 0, "{withdrawn} withdrawn, {rebased_away} failed after admission, {fills} fills");
}

/// What the random steps did.
#[derive(Default)]
struct Trace {
    admitted: Vec<TxId>,
    made_groups: Vec<(&'static str, u64)>,
    withdrawn: usize,
    groups: Vec<Settled>,
}
