//! Checkpoint content through the journal (§3.5): a map is created with its bundle as checkpoint
//! 0, edits are journalled as patches under invocations, a checkpoint is taken part way, and a
//! later session loads that checkpoint and replays the patches after it to the same content, with
//! every invocation still in the ledger.

use fantasymapcraft_base::io::OwnedDir;
use fantasymapcraft_doc::{Bookkeeping, Map};
use fantasymapcraft_format::bundle;
use fantasymapcraft_format::{Build, BundleLimits, Patch};
use fantasymapcraft_journal::{Group, Invocation, InvocationId, InvocationStatus, Kind, Position, Seq, TxIds, Writer, open};
use fantasymapcraft_testkit::memfs::{MemDir, MemFs};

use crate::{bundle_bytes, patch::edits};

fn owned(dir: &MemDir) -> OwnedDir {
    OwnedDir::new(Box::new(dir.clone()))
}

#[test]
fn a_checkpoint_and_the_patches_after_it_recover_the_same_map_and_ledger() {
    let mut bk = Bookkeeping::default();
    let edits = edits(&mut bk);
    let (created, _) = &edits[0];
    let fs = MemFs::new();
    let dir = fs.dir("recovery");

    // Created: checkpoint 0 is the new map's bundle. Bookkeeping as it was right after creation.
    let mut at_create = Bookkeeping::default();
    let replayed = edits[0].1.apply(None, &mut at_create).unwrap();
    assert_eq!(replayed.semantic_hash(), created.semantic_hash());
    let mut writer = Writer::create(owned(&dir), &bundle_bytes(&replayed, &at_create, 0), Position::ORIGIN).unwrap();

    // Each later edit is a group: its invocation and its patch.
    let kind = Kind::app(Kind::FIRST_APP).unwrap();
    let mut txs = TxIds::default();
    let mut session = at_create;
    let mut current: Map = replayed;
    let mut ids = Vec::new();
    let half = edits.len() / 2;
    for (i, (expected, patch)) in edits.iter().enumerate().skip(1) {
        let id = InvocationId::new(format!("edit-{i}").into_bytes()).unwrap();
        let bytes = patch.encode(Build::Development).unwrap();
        let group = Group::new(Some(txs.admit().unwrap())).record(kind, bytes);
        writer.invoke(Invocation { id: id.clone(), fingerprint: vec![i as u8], outcome: b"ok".to_vec() }, group).unwrap();
        writer.commit().unwrap();
        ids.push(id);
        current = patch.apply(Some(&current), &mut session).unwrap();
        assert_eq!(current.semantic_hash(), expected.semantic_hash());
        if i == half {
            // Rotation: the checkpoint is the map at the watermark, with its floors.
            let watermark = writer.durable();
            let payload = bundle::write(&current, &session, watermark, &crate::stamp(), &BundleLimits::default(), Build::Development).unwrap();
            writer.checkpoint(watermark, &payload).unwrap();
        }
    }
    drop(writer);

    // A later session: load the checkpoint, replay what follows it.
    let opened = open(&owned(&dir)).unwrap().expect("a map is in the folder");
    let mut recovered_bk = Bookkeeping::default();
    let loaded = bundle::read(&opened.checkpoint.payload, &BundleLimits::default(), Build::Development, &mut recovered_bk).unwrap();
    assert_eq!(loaded.floors.seq_high_water, opened.checkpoint.at.seq, "the checkpoint's high water is its watermark");
    assert!(loaded.floors.seq_high_water > Seq::ZERO);
    let mut map = loaded.map;
    for group in &opened.recovery.groups {
        for record in group.app_records() {
            map = Patch::decode(&record.payload, Build::Development).unwrap().apply(Some(&map), &mut recovered_bk).unwrap();
        }
    }
    assert_eq!(map.semantic_hash(), current.semantic_hash(), "checkpoint plus replay is the map");
    for id in &ids {
        assert!(matches!(opened.books.ledger().status(id), InvocationStatus::Committed(_)), "{id} is still known as committed");
    }
}
