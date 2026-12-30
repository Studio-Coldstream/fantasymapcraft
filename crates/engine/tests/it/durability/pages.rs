//! The recovery folders of a page in a browser (`platform::kept`): closed at any moment, a page leaves the changes it had
//! handed over up to then, and the map recovered from them is the map after the last edit that was all there.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, RwLock};

use fantasymapcraft_base::io::{IoRefusal, Name, RefusalKind};
use fantasymapcraft_engine::{DurableOptions, Session};
use fantasymapcraft_platform::kept::{Change, KeptFile, PageFolders};
use fantasymapcraft_testkit::kill::Rng;
use fantasymapcraft_testkit::memfs::MemFs;
use serde_json::json;

use super::{Hash, edit, hash, options, stamp, target};
use crate::{WORLD_LOOK, look, registry, test_pack};

type Pieces = BTreeMap<(Name, Name), BTreeMap<u32, Vec<u8>>>;
type Handed = Arc<RwLock<Vec<Pieces>>>;

/// What the browser holds after each change it was handed, the first being nothing.
fn browser(found: &Pieces) -> (PageFolders, Handed) {
    let handed = Handed::new(RwLock::new(vec![found.clone()]));
    let kept = handed.clone();
    let files = found.iter().map(|((folder, file), pieces)| KeptFile { folder: folder.clone(), file: file.clone(), pieces: pieces.clone() }).collect();
    let keep = move |changes: &[Change<'_>]| {
        let mut states = kept.write().unwrap();
        let mut now = states.last().unwrap().clone();
        for change in changes {
            match *change {
                Change::Piece { folder, file, number, bytes } => {
                    let before = now.entry((folder.clone(), file.clone())).or_default().insert(number, bytes.to_vec());
                    assert_eq!(before, None, "{file} has one piece {number}");
                }
                Change::Whole { folder, file, bytes } => {
                    now.insert((folder.clone(), file.clone()), BTreeMap::from([(0, bytes.to_vec())]));
                }
                Change::Gone { folder, file } => {
                    now.remove(&(folder.clone(), file.clone()));
                }
            }
        }
        states.push(now);
    };
    (PageFolders::new(files, Arc::new(keep)), handed)
}

fn map_folder() -> Name {
    Name::new("a-map").unwrap()
}

fn recovered(found: &Pieces) -> Option<Session> {
    let (folders, _) = browser(found);
    let name = folders.recoverable().pop()?;
    Some(Session::recover(folders.folder(&name), Some(look(WORLD_LOOK)), options()).unwrap().0.with_packs([test_pack()]))
}

#[test]
fn kill_test_a_page_closed_at_any_moment_leaves_the_map_as_it_was() {
    let r = registry();
    for rotate_records in [options().rotate_records, 3] {
        let (mut rng, mut found) = (Rng(7), Pieces::new());
        let mut edits: Vec<(usize, Hash)> = Vec::new();
        // The second page goes on with what the first left.
        for page in 0..2 {
            let (folders, handed) = browser(&found);
            let options = DurableOptions { rotate_records, ..options() };
            let mut s = if page == 0 {
                let mut s = Session::new().with_look(look(WORLD_LOOK)).with_packs([test_pack()]);
                s.attach(folders.folder(&map_folder()), options).unwrap();
                s
            } else {
                Session::recover(folders.folder(&map_folder()), Some(look(WORLD_LOOK)), options).unwrap().0.with_packs([test_pack()])
            };
            edits.clear();
            edits.push((handed.read().unwrap().len(), hash(&s)));
            while edits.len() < 12 {
                let (name, params) = edit(&mut rng, s.map().is_some());
                if crate::call(&r, &mut s, name, params).is_ok() {
                    edits.push((handed.read().unwrap().len(), hash(&s)));
                }
            }
            let states = handed.read().unwrap().clone();
            assert!(states.len() > edits.len(), "every edit is handed over");
            for (n, state) in states.iter().enumerate() {
                let all_there = edits.iter().rposition(|(changes, _)| *changes <= n + 1);
                let Some(s) = recovered(state) else {
                    assert!(page == 0 && all_there.is_none(), "page {page}, {n} changes: no map is left");
                    continue;
                };
                let from = all_there.unwrap_or(0);
                assert!(edits[from..].iter().take(2).any(|(_, h)| *h == hash(&s)), "page {page}, {n} changes: not the map after edit {from} or the next");
            }
            found = states.last().unwrap().clone();
        }
    }
}

#[test]
fn a_page_whose_storage_is_full_goes_on_and_what_was_kept_before_stays() {
    let r = registry();
    let (folders, handed) = browser(&Pieces::new());
    let mut s = Session::new().with_look(look(WORLD_LOOK)).with_packs([test_pack()]);
    s.attach(folders.folder(&map_folder()), options()).unwrap();
    crate::call(&r, &mut s, "map.new", json!({ "kind": "world" })).unwrap();
    let (before, map) = (handed.read().unwrap().len(), hash(&s));
    folders.stop(IoRefusal::new(RefusalKind::StorageFull, "the browser's storage is full"));
    crate::call(&r, &mut s, "layer.add", json!({ "core": "world.land", "name": "More" })).unwrap();
    assert_ne!(hash(&s), map);
    assert_eq!(handed.read().unwrap().len(), before, "nothing is kept behind what is missing");
    assert_eq!(hash(&recovered(handed.read().unwrap().last().unwrap()).unwrap()), map);
}

/// What a closed map leaves in the browser goes at a later start; a map that is left, and a folder that is held, stay.
#[test]
fn a_page_clears_what_closed_maps_leave_and_nothing_else() {
    let r = registry();
    let (folders, handed) = browser(&Pieces::new());
    let [closed, open] = ["closed", "open"].map(|n| Name::new(n).unwrap());
    let make = |name: &Name| {
        let mut s = Session::new().with_look(look(WORLD_LOOK)).with_packs([test_pack()]);
        s.attach(folders.folder(name), options()).unwrap();
        crate::call(&r, &mut s, "map.new", json!({ "kind": "world" })).unwrap();
        s
    };
    drop(make(&open));
    make(&closed).close(Some(&target(&MemFs::new())), &stamp()).unwrap();
    let kept = || handed.read().unwrap().last().unwrap().keys().map(|(folder, _)| folder.clone()).collect::<BTreeSet<_>>();
    assert!(kept().contains(&closed), "a closed map leaves something");
    let lock = Name::new(fantasymapcraft_engine::LOCK_NAME).unwrap();
    let clear = || folders.clear_spent(&lock, &|dir| fantasymapcraft_engine::folder_is_spent(dir, i64::MAX));
    let held = folders.folder(&closed).dir().try_lock(&lock).unwrap();
    clear();
    assert!(kept().contains(&closed), "it is held");
    drop(held);
    clear();
    assert_eq!(kept(), BTreeSet::from([open]));
    assert!(recovered(handed.read().unwrap().last().unwrap()).is_some());
}
