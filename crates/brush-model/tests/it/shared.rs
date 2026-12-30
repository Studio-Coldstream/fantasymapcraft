//! Shared stack entries and base runs with their content keys (P1b-M1a, #210).

use fantasymapcraft_base::Seed;
use fantasymapcraft_brush_model::{BaseRun, BaseRunContent, ContentKey, Device, Entry, EntryContent, Mode, SettledRun};

use crate::{id, painted, square};

fn hex(k: ContentKey) -> String {
    k.as_bytes().iter().map(|b| format!("{b:02x}")).collect()
}

/// A key is made from what is stored and only from it: equal content made apart, or read back
/// from its bytes, has the key (and equality) of the first, without being the same allocation; a
/// clone is the same allocation; every change to what is stored (an id, a seed, a mode, a brush,
/// a ribbon's device, hand version, lattice pitch and softness, each field of a knot, a part cut
/// elsewhere, an override, `−0` for `+0`, a vertex of a body, a
/// run's channel sample, settled record or overrides) gives a key of its own, none equal to
/// another's. The keys of a fixed fill, ribbon and run are recorded, so they are the same on every
/// target the tests run on (H5): a key from an address, or one left as it was after a change,
/// fails it.
#[test]
fn content_keys_follow_what_is_stored_and_nothing_else() {
    let p = painted();
    let (fill, ribbon, run) = (&p.entries[0], &p.entries[1], &p.base.as_ref().unwrap().runs[0]);
    for e in [fill, ribbon] {
        let again = Entry::new(e.to_content()).unwrap();
        assert!(again == *e && again.key() == e.key() && !Entry::ptr_eq(&again, e), "made again");
        let text = serde_json::to_string(e).unwrap();
        let read: Entry = serde_json::from_str(&text).unwrap();
        assert!(read.key() == e.key() && serde_json::to_string(&read).unwrap() == text, "read back");
        assert!(Entry::ptr_eq(&e.clone(), e), "a clone shares");
        assert!(Entry::ptr_eq(&e.with_id(e.id()), e), "the same id keeps the allocation");
        let moved = e.with_id(id(99));
        assert!(moved != *e && moved.id() == id(99) && moved.with_id(e.id()).key() == e.key(), "another id, and back");
    }
    let again = BaseRun::new(run.to_content()).unwrap();
    assert!(again == *run && !BaseRun::ptr_eq(&again, run));
    let read: BaseRun = serde_json::from_str(&serde_json::to_string(run).unwrap()).unwrap();
    assert_eq!(read.key(), run.key());

    let EntryContent::Ribbon(r) = ribbon.to_content() else { panic!("a ribbon") };
    type Change = Box<dyn Fn(&mut fantasymapcraft_brush_model::Ribbon)>;
    let changes: Vec<(&str, Change)> = vec![
        ("id", Box::new(|r| r.id = id(12))),
        ("seed", Box::new(|r| r.seed = Seed(8))),
        ("mode", Box::new(|r| r.mode = Mode::Remove)),
        ("brush", Box::new(|r| r.brush = crate::brush("land.rough"))),
        ("device", Box::new(|r| r.device = Device::Mouse)),
        ("hand version", Box::new(|r| r.hand_version += 1)),
        ("lattice pitch", Box::new(|r| r.lattice_pitch = 1024)),
        ("draw scale", Box::new(|r| r.draw_scale = 0.75)),
        ("knot x", Box::new(|r| r.parts[0].knots[1].x += 1)),
        ("knot y", Box::new(|r| r.parts[0].knots[1].y += 1)),
        ("knot u", Box::new(|r| r.parts[0].knots[1].u += 1)),
        ("knot dt", Box::new(|r| r.parts[0].knots[1].dt_ms += 1)),
        ("knot pressure", Box::new(|r| r.parts[0].knots[1].pressure += 1)),
        ("knot tilt x", Box::new(|r| r.parts[0].knots[1].tilt_x += 1)),
        ("knot tilt y", Box::new(|r| r.parts[0].knots[1].tilt_y += 1)),
        ("knot twist", Box::new(|r| r.parts[0].knots[1].twist += 1)),
        ("knot speed", Box::new(|r| r.parts[0].knots[1].speed += 1)),
        (
            "a part cut elsewhere",
            Box::new(|r| {
                let k = r.parts[0].knots.pop().unwrap();
                r.parts[1].knots.insert(0, k);
            }),
        ),
        ("size override", Box::new(|r| r.overrides.size_scale = Some(2.0))),
        ("roughness at +0", Box::new(|r| r.overrides.roughness = Some(0.0))),
        ("roughness at −0", Box::new(|r| r.overrides.roughness = Some(-0.0))),
        ("softness", Box::new(|r| r.overrides.softness = Some(0.25))),
    ];
    let mut keys = vec![("as it was", ribbon.key())];
    for (what, change) in &changes {
        let mut c = r.clone();
        change(&mut c);
        let e = Entry::ribbon(c).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert!(e != *ribbon, "{what}: equal to the ribbon before");
        keys.push((what, e.key()));
    }
    let EntryContent::Polygon(mut g) = fill.to_content() else { panic!("a fill") };
    g.body = square(1024, 0, 3071);
    keys.push(("a vertex of the body", Entry::polygon(g.clone()).unwrap().key()));
    // A polygon's head fields change its key as a ribbon's do: id, seed, mode and brush.
    let mut g2 = g.clone();
    g2.body = square(1024, 0, 3072);
    g2.id = id(12);
    keys.push(("a polygon's id", Entry::polygon(g2).unwrap().key()));
    let mut g2 = g.clone();
    g2.body = square(1024, 0, 3072);
    g2.seed = Seed(12);
    keys.push(("a polygon's seed", Entry::polygon(g2).unwrap().key()));
    let mut g2 = g.clone();
    g2.body = square(1024, 0, 3072);
    g2.mode = Mode::Remove;
    keys.push(("a polygon's mode", Entry::polygon(g2).unwrap().key()));
    let mut g2 = g.clone();
    g2.body = square(1024, 0, 3072);
    g2.brush = crate::brush("land.rough");
    keys.push(("a polygon's brush", Entry::polygon(g2).unwrap().key()));
    let mut c: BaseRunContent = run.to_content();
    c.channels[0].samples[1][1] = 0.8;
    keys.push(("a channel sample", BaseRun::new(c).unwrap().key()));
    let mut c = run.to_content();
    c.settled = Some(SettledRun { draw_scale: Some(0.5), segments: 4, tips: None });
    keys.push(("settled", BaseRun::new(c).unwrap().key()));
    let mut c = run.to_content();
    c.overrides.roughness = Some(0.5);
    keys.push(("a run's overrides", BaseRun::new(c).unwrap().key()));
    for (i, (a, ka)) in keys.iter().enumerate() {
        for (b, kb) in &keys[i + 1..] {
            assert_ne!(ka, kb, "{a} and {b} share a key");
        }
    }
    let recorded = [hex(fill.key()), hex(ribbon.key()), hex(run.key())];
    // Recorded at P1b-M1a (Linux x86_64).
    let expected = [
        "8fb328825b5d246af6c2148cbe4c7e9473079c474ef52cadfa479402060d5034",
        "b48c67ce84b757fddb62b9513f5da5e1c06d220429fec24baad4d54325f67136",
        "29a6be03e78a924703878c0e6605b8fca13817944320acbdc4a1c110567685ed",
    ];
    assert_eq!(recorded, expected, "the keys of a fixed fill, ribbon and run, recorded");
}

/// A tip table (R5 CO2a) is part of what an entry or a settled run stores, so it is part of its
/// key; without one the stream is the one before tips. The keys of a fill and of two settled runs
/// without tips are those recorded before tips existed (the fill's at P1b-M1a above, the runs' at
/// 5b3151e1), and every table, and every change to one (its draw scale, a run's first segment,
/// brush id or version, a run more), gives a key of its own, none equal to another's.
#[test]
fn tips_change_the_content_key_and_their_absence_does_not() {
    use fantasymapcraft_brush_model::{BrushRef, TipRun, Tips};
    let p = painted();
    let (fill, run) = (&p.entries[0], &p.base.as_ref().unwrap().runs[0]);
    assert_eq!(hex(fill.key()), "8fb328825b5d246af6c2148cbe4c7e9473079c474ef52cadfa479402060d5034", "a fill without tips, recorded");
    let settled = |draw_scale: Option<f64>, tips: Option<Tips>| {
        let mut c = run.to_content();
        c.channels.clear();
        c.settled = Some(SettledRun { draw_scale, segments: 4, tips });
        BaseRun::new(c).unwrap()
    };
    let recorded = [hex(settled(None, None).key()), hex(settled(Some(0.5), None).key())];
    let expected = ["288a47d3f552dcbb8c6d96ac01e4da058de36d5b9c79aef12a69a900ae9fe584", "6e4b6be26cfa0cb2c6d468637685c076614ea878080cedd057f6159cd8298bf0"];
    assert_eq!(recorded, expected, "settled runs without tips, recorded before tips");

    let run_at = |first_segment: u32, name: &str, version: u32| TipRun { first_segment, brush: BrushRef { version, ..crate::brush(name) } };
    let table = |draw_scale: f64, runs: Vec<TipRun>| Tips { moved: [0; 2], draw_scale, runs };
    let tables = [
        ("one tip", table(1.0, vec![run_at(0, "land-beach", 1)])),
        ("two tips", table(1.0, vec![run_at(0, "land-beach", 1), run_at(2, "land-rocky", 1)])),
        ("another draw scale", table(0.5, vec![run_at(0, "land-beach", 1), run_at(2, "land-rocky", 1)])),
        ("a run starting elsewhere", table(1.0, vec![run_at(0, "land-beach", 1), run_at(3, "land-rocky", 1)])),
        ("another brush", table(1.0, vec![run_at(0, "land-beach", 1), run_at(2, "land-ragged", 1)])),
        ("another version", table(1.0, vec![run_at(0, "land-beach", 1), run_at(2, "land-rocky", 2)])),
        ("a run more", table(1.0, vec![run_at(0, "land-beach", 1), run_at(2, "land-rocky", 1), run_at(3, "land-beach", 1)])),
    ];
    let EntryContent::Polygon(g) = fill.to_content() else { panic!("a fill") };
    let mut keys = vec![("the fill without tips".to_owned(), fill.key()), ("the run without tips".to_owned(), settled(None, None).key())];
    for (what, t) in &tables {
        let tipped = Entry::polygon(fantasymapcraft_brush_model::PolygonEntry { tips: Some(t.clone()), ..g.clone() }).unwrap();
        let read: Entry = serde_json::from_str(&serde_json::to_string(&tipped).unwrap()).unwrap();
        assert_eq!(read.key(), tipped.key(), "{what}: read back");
        keys.push((format!("a fill with {what}"), tipped.key()));
        keys.push((format!("a run with {what}"), settled(None, Some(t.clone())).key()));
    }
    for (i, (a, ka)) in keys.iter().enumerate() {
        for (b, kb) in &keys[i + 1..] {
            assert_ne!(ka, kb, "{a} and {b} share a key");
        }
    }
}
