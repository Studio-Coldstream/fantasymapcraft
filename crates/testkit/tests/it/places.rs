//! The places of a town's things (docs/map-format.md, "City placement keys"): the kinds there are, and none other, open. A later version may
//! give another kind a meaning only because no map from before can have it.

use std::collections::BTreeMap;

use fantasymapcraft_base::io::{DirCap, OwnedDir};
use fantasymapcraft_doc::{Bookkeeping, ObjectContent, Payload};
use fantasymapcraft_format::bundle;
use fantasymapcraft_format::zip::{self, Entry};
use fantasymapcraft_format::{Build, BundleLimits, Patch};
use fantasymapcraft_journal::{Group, Kind, Writer};
use fantasymapcraft_testkit::golden::{self, entries, recovery, with_document};
use serde_json::{Value, json};

const HALF: u32 = 1 << 31;

/// A place, as `[cell[0], cell[1], ordinal]`, in something of each kind, and whether there is such a place.
type Place = ([i64; 2], u32, bool);

const WALL: &[Place] = &[
    ([7, 0], 0, true),
    ([7, 1], HALF - 1, true),
    ([-7, 2], 5, true),
    ([5, 1], HALF, true),
    ([5, 0], u32::MAX, true),
    ([7, 0], 1, false),
    ([7, 3], 0, false),
    ([7, -1], 0, false),
    ([0, 0], HALF, false),
];
const STREET: &[Place] =
    &[([7, 0], 0, true), ([-7, 3], HALF - 1, true), ([7, 4], 0, false), ([7, -1], 0, false), ([7, 1], HALF, false), ([7, 1], u32::MAX, false)];
const QUARTER: &[Place] = &[
    ([7, 3], 0, true),
    ([7, 4], 0, true),
    ([-7, 11], HALF - 1, true),
    ([-90, 90], HALF, true),
    ([7, 12], 0, false),
    ([7, -1], 0, false),
    ([7, 1], HALF + 1, false),
    ([7, 5], u32::MAX, false),
];
/// A wood counts its places in its own way.
const WOOD: &[Place] = &[([7, 12], 0, true), ([-7, -1], u32::MAX, true)];

/// The commands of the golden map `name` that are commands of the program.
fn commands(name: &str) -> Vec<Value> {
    golden::sessions().unwrap().remove(name).unwrap().into_iter().filter(|c| c.get("tool").is_some()).collect()
}

/// Of a `document`, by the kind of the owner, where in it a first thing is that names one.
fn owned(document: &Value) -> BTreeMap<String, usize> {
    let objects = document["objects"].as_array().unwrap();
    let kind = |id: &Value| objects.iter().find(|o| o["id"] == *id).and_then(|o| o["content"]["payload"].as_object()?.keys().next().cloned());
    let owners = objects.iter().enumerate().filter_map(|(i, o)| Some((kind(&o["content"]["payload"]["instance"]["area"][0])?, i)));
    owners.rev().collect()
}

/// What a refusal calls the owner of the `kind`.
fn called(kind: &str) -> &'static str {
    match kind {
        "wall" => "town wall",
        "line" => "street",
        _ => "quarter",
    }
}

#[test]
fn a_place_in_a_town_of_a_kind_that_is_not_known_is_refused_with_plain_words() {
    let mut tried = 0;
    for (name, kinds) in [("city", &[("wall", WALL), ("line", STREET), ("quarter", QUARTER)][..]), ("battle-more", &[("fill_area", WOOD)][..])] {
        let bytes = golden::written(&commands(name)).unwrap();
        let [meta, document] = entries(&bytes).unwrap();
        let document: Value = serde_json::from_str(&document).unwrap();
        let owned = owned(&document);
        for (kind, places) in kinds {
            let at = owned[*kind];
            let mut other = document.clone();
            other["objects"][at]["content"]["payload"]["instance"]["area"][0] = document["objects"][at]["id"].clone();
            assert!(with_document(&bytes, &other).err().unwrap().contains("UnknownPlace"), "{kind}: a thing of a symbol");
            for (cell, ordinal, there) in *places {
                let mut changed = document.clone();
                changed["objects"][at]["content"]["payload"]["instance"]["area"][1] = json!({ "cell": cell, "ordinal": ordinal });
                let text = changed.to_string();
                let parts = [Entry::stored("mimetype", bundle::MIMETYPE.as_bytes()), Entry::stored("meta.json", meta.as_bytes())];
                let file = zip::write(&[parts.as_slice(), &[Entry::deflated("document.json", text.as_bytes())]].concat(), &BundleLimits::default()).unwrap();
                let read = bundle::read(&file, &BundleLimits::default(), Build::CURRENT, &mut Bookkeeping::default());
                assert_eq!(read.is_ok(), *there, "{kind} {cell:?} {ordinal}: {:?}", read.as_ref().err());
                assert_eq!(with_document(&bytes, &changed).is_ok(), *there, "{kind} {cell:?} {ordinal}: what is not read is not written");
                if !there {
                    let said = read.err().unwrap().to_string();
                    assert!(said.contains(called(kind)) && said.contains("does not know"), "{said}");
                }
                tried += 1;
            }
        }
    }
    assert!(tried > 20);
}

/// The same of a journal: an edit that put a thing in such a place is not replayed, and the folder is left as it is.
#[test]
fn a_journal_with_a_place_that_is_not_known_is_refused_and_kept() {
    let mut commands = commands("city-more");
    commands.push(json!({ "keep": true }));
    let files = recovery::written(&commands).unwrap();
    let recover = |cell: [i32; 2], ordinal: u32| {
        let (_disk, dir) = recovery::planted(&files).unwrap();
        let (s, _) = recovery::recovered_in(&dir).unwrap();
        let map = s.map().unwrap().clone();
        drop(s);
        let of_a_wall = |c: &ObjectContent| matches!(&c.payload, Payload::Instance { area: Some((of, _)), .. } if matches!(map.object(*of).map(|o| o.payload()), Some(Payload::Wall(_))));
        let tower = map.objects().iter().find(|o| of_a_wall(o.content())).unwrap();
        let mut content = tower.content().clone();
        if let Payload::Instance { area: Some((_, slot)), .. } = &mut content.payload {
            (slot.cell, slot.ordinal) = (cell, ordinal);
        }
        let folder = || OwnedDir::new(Box::new(dir.clone()));
        let opened = fantasymapcraft_journal::open(&folder()).unwrap().unwrap();
        let mut writer = Writer::start(folder(), &opened).unwrap();
        let header = json!({ "tool": "walls.edit", "tx": 9000, "delivered": 0, "at": 0 }).to_string().into_bytes();
        let patch = Patch::ObjectReplace { id: tower.id(), content }.encode(Build::CURRENT).unwrap();
        writer.submit(Group::new(None).record(Kind::app(Kind::FIRST_APP).unwrap(), header).record(Kind::app(Kind::FIRST_APP + 1).unwrap(), patch)).unwrap();
        writer.commit().unwrap();
        drop(writer);
        let kept = |dir: &dyn DirCap| crate::names(dir).into_iter().map(|n| (n.clone(), crate::read(dir, &n))).collect::<Vec<_>>();
        let before = kept(&dir);
        let out = recovery::recovered_in(&dir).map(drop);
        assert!(out.is_ok() || kept(&dir) == before, "the folder is as it was");
        out
    };
    recover([7, 1], 3).unwrap();
    let said = recover([7, 3], 0).unwrap_err();
    assert!(said.contains("town wall"), "{said}");
}
