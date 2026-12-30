//! Dependents through the journal (R5 AD1a): what they wrote is in the edit's group, so recovery
//! replays stored patches only; their fixed block of ids, used or not, never breaks a replay; and
//! a plan is made once per transaction, reused when a rotation prepares its commit again.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use fantasymapcraft_doc::Map;
use fantasymapcraft_engine::{DurableOptions, Session, Settled};
use fantasymapcraft_journal::open;
use fantasymapcraft_testkit::memfs::MemFs;
use serde_json::json;

use super::{hash, options, owned};
use crate::{Followers, WORLD_LOOK, admit, call, followed, following_session, look, registry, test_pack};

fn land(x: f64) -> serde_json::Value {
    json!({ "rings": [[[x, 600.0], [x + 20.0, 600.0], [x + 20.0, 620.0], [x, 620.0]]] })
}

fn spawned(map: &Map) -> Vec<u64> {
    let mut v: Vec<u64> = map.objects().iter().filter(|o| o.name() == "spawned").map(|o| o.id().raw()).collect();
    v.sort();
    v
}

fn follows(map: &Map) -> bool {
    map.objects().iter().any(|o| o.name() == followed(map))
}

/// P2-3: the plan made when the commit is first prepared (`begin_commit`) is the one written
/// when a rotation between it and the write prepares the commit again under another command id:
/// planned once, and recovered as committed.
#[test]
fn a_plan_is_made_once_and_reused_when_a_rotation_prepares_the_commit_again() {
    let r = registry();
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let followers = Arc::new(Followers { spawn: 2, ..Followers::default() });
    let mut s = following_session(Arc::clone(&followers));
    s.attach(owned(&dir), DurableOptions { rotate_records: 1, ..options() }).unwrap();
    call(&r, &mut s, "land.fill_polygon", land(600.0)).unwrap();
    let watermark = open(&owned(&dir)).unwrap().unwrap().head.watermark;
    let tx = admit(&r, &mut s, "land.fill_polygon", land(700.0)).unwrap().tx;
    assert_eq!(s.begin_commit(), Some(tx));
    let Some(Settled::Committed(c)) = s.commit_next() else { panic!("it commits") };
    assert_eq!(c.tx, tx);
    assert!(open(&owned(&dir)).unwrap().unwrap().head.watermark > watermark, "the journal rotated between preparing and writing");
    assert_eq!(followers.plans.load(Ordering::SeqCst), 2, "one plan per commit, reused when prepared again");
    let map = s.map().unwrap();
    assert!(follows(map) && spawned(map).len() == 4);
    let h = hash(&s);
    drop(s);
    fs.reboot();
    let (s, _) = Session::recover(owned(&dir), Some(look(WORLD_LOOK)), options()).unwrap();
    assert_eq!(hash(&s), h, "stored patches only: the same map");
}

/// The fixed block of dependent ids every edit reserves, mostly unused, never breaks a replay:
/// edits that use some of it, none of it, or have no dependent due, a crash, a recovery, more
/// edits (their ids past every one written), another crash and recovery give the same maps.
#[test]
fn unused_dependent_ids_are_skipped_and_the_folder_replays_after_a_crash() {
    let r = registry();
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let followers = Arc::new(Followers { spawn: 1, ..Followers::default() });
    let mut s = following_session(Arc::clone(&followers));
    s.attach(owned(&dir), options()).unwrap();
    for i in 0..3 {
        call(&r, &mut s, "land.fill_polygon", land(600.0 + 40.0 * f64::from(i))).unwrap();
        call(&r, &mut s, "layer.set_visible", json!({ "core": "world.water", "on": i % 2 == 0 })).unwrap();
    }
    let before = spawned(s.map().unwrap());
    assert_eq!(before.len(), 3);
    assert!(before.windows(2).all(|w| w[1] - w[0] > fantasymapcraft_engine::DEPENDENT_IDS), "each edit's block is its own: {before:?}");
    let h = hash(&s);
    drop(s);
    fs.reboot();
    let (s, _) = Session::recover(owned(&dir), Some(look(WORLD_LOOK)), options()).unwrap();
    assert_eq!(hash(&s), h);
    let mut s = s.with_packs([test_pack()]).with_dependents(followers);
    call(&r, &mut s, "land.fill_polygon", land(800.0)).unwrap();
    let after = spawned(s.map().unwrap());
    assert!(after.len() == 4 && after.last() > before.last(), "{after:?}");
    assert!(follows(s.map().unwrap()));
    let h = hash(&s);
    drop(s);
    fs.reboot();
    let (s, _) = Session::recover(owned(&dir), Some(look(WORLD_LOOK)), options()).unwrap();
    assert_eq!(hash(&s), h);
}
