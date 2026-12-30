//! `label.arrange`: names that cover something find room; the rest stay (D203).
use super::*;
use std::collections::BTreeMap;

use fantasymapcraft_base::{ObjectId, QUANTA_PER_MU};
use fantasymapcraft_derive::{Budget, InOrder, Item, Lod, Partition, View, Work, build_display_list};
use fantasymapcraft_geom::{GridPoint, GridRect};

use super::label::test_fonts;

fn r() -> Registry {
    fantasymapcraft_tools::registry().unwrap()
}

/// The box of what each object draws: names' ink, symbols' boxes.
pub(super) fn boxes(s: &Session) -> BTreeMap<u64, GridRect> {
    let map = s.map().unwrap();
    let cancel = CancelToken::new();
    let built = build_display_list(
        View { id: s.drawn_view().1, map, packs: s.packs(), fonts: s.fonts().unwrap(), workers: &InOrder },
        s.look().unwrap(),
        Lod::FULL,
        map.meta().extent,
        &Partition::none(),
        &mut Work::new(Budget::default(), &cancel, &NoProgress),
    )
    .unwrap()
    .list;
    fn walk(items: &[Item], of: Option<ObjectId>, list: &fantasymapcraft_derive::DisplayList, out: &mut BTreeMap<u64, GridRect>) {
        for item in items {
            let found = match item {
                Item::Group { object, items, .. } => {
                    walk(items, object.or(of), list, out);
                    None
                }
                Item::Glyphs { run } => run.ink().bounds(),
                Item::Instance { symbol, xform, .. } => list.defs().symbol(*symbol).and_then(|d| {
                    let size = d.size();
                    GridRect::bounding([(0, 0), (size.x, 0), (0, size.y), (size.x, size.y)].map(|(x, y)| {
                        let [x, y] = xform.apply(x as f64, y as f64);
                        fantasymapcraft_geom::GridPoint::new(x as i64, y as i64)
                    }))
                }),
                Item::Path { .. } => None,
            };
            if let (Some(id), Some(b)) = (of, found) {
                out.entry(id.raw()).and_modify(|r| *r = r.union(b)).or_insert(b);
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(built.items(), None, &built, &mut out);
    out
}

fn name(s: &mut Session, text: &str, anchor: Value) -> u64 {
    call(&r(), s, "label.add", json!({"text":text,"style":"names.default","anchor":anchor})).unwrap().value["ids"]["object"].as_u64().unwrap()
}

fn town(s: &mut Session, x: f64, y: f64) -> u64 {
    call(&r(), s, "symbol.place", json!({"slot":"terrain.mountain","x":x,"y":y})).unwrap().value["ids"]["object"].as_u64().unwrap()
}

fn arrange(s: &mut Session, params: Value) -> Vec<u64> {
    let out = call(&r(), s, "label.arrange", params).unwrap().value;
    out["moved"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect()
}

/// How far apart two boxes are, in map units.
pub(super) fn apart(a: &GridRect, b: &GridRect) -> f64 {
    let gap = |a0: i64, a1: i64, b0: i64, b1: i64| (b0 - a1).max(a0 - b1).max(0) as f64;
    let (x, y) = (gap(a.min().x, a.max().x, b.min().x, b.max().x), gap(a.min().y, a.max().y, b.min().y, b.max().y));
    (x * x + y * y).sqrt() / QUANTA_PER_MU as f64
}

/// Two names one over the other and a name on its symbol part, in one undo step; a name with nothing
/// under it, a locked one and one along a curve stay; and there is nothing left for a second run.
#[test]
fn names_that_cover_something_find_room_and_the_rest_stay() {
    let mut s = symbol_session().with_fonts(test_fonts());
    let (first, second) = (name(&mut s, "Harrowmere", json!({"point":[-300,-300]})), name(&mut s, "Kelderford", json!({"point":[-290,-296]})));
    let hill = town(&mut s, 300.0, -300.0);
    let on = name(&mut s, "Northwatch", json!({"point":[300,-305]}));
    let clear = name(&mut s, "Southport", json!({"point":[300,300]}));
    let pinned = name(&mut s, "Fenwick", json!({"point":[-300,300]}));
    call(&r(), &mut s, "object.set_locked", json!({"ids":[pinned],"locked":true})).unwrap();
    let over_pinned = name(&mut s, "Hythe", json!({"point":[-296,303]}));
    let curved = name(&mut s, "The Reach", json!({"curve":[[-60,0],[0,10],[60,0]]}));
    let (was, before) = (boxes(&s), hash(&s));
    assert!(apart(&was[&first], &was[&second]) == 0.0 && apart(&was[&hill], &was[&on]) == 0.0 && apart(&was[&pinned], &was[&over_pinned]) == 0.0);

    let moved = arrange(&mut s, json!({}));
    let now = boxes(&s);
    for id in [clear, pinned, curved] {
        assert!(!moved.contains(&id) && was[&id] == now[&id], "{id} stays");
    }
    for (a, b) in [(first, second), (hill, on), (pinned, over_pinned)] {
        assert!(apart(&now[&a], &now[&b]) > 0.0, "{a} and {b} are apart");
    }
    let after = hash(&s);
    assert!(arrange(&mut s, json!({})).is_empty(), "every name has room");
    assert_eq!(hash(&s), after);
    while hash(&s) != before {
        call(&r(), &mut s, "history.undo", json!({})).unwrap();
        assert!([before, after].contains(&hash(&s)), "one step moved them all");
    }
}

/// A name belongs to the symbol it is beside: it leaves the other symbol it covers, and is still
/// nearest to its own.
#[test]
fn a_name_stays_with_its_own_symbol() {
    let mut s = symbol_session().with_fonts(test_fonts());
    let (own, other) = (town(&mut s, 0.0, 0.0), town(&mut s, 60.0, 20.0));
    let at = boxes(&s);
    // On its own symbol, and into the other one.
    let mid = (at[&own].min().x + at[&own].max().x) / 2 / QUANTA_PER_MU;
    let id = name(&mut s, "Northwatch", json!({"point":[mid, 0]}));
    assert!(apart(&boxes(&s)[&id], &at[&own]) == 0.0);
    assert_eq!(arrange(&mut s, json!({"ids":[id]})), [id]);
    let now = boxes(&s)[&id];
    assert!(apart(&now, &at[&own]) > 0.0 && apart(&now, &at[&other]) > 0.0, "it covers neither");
    assert!(apart(&now, &at[&own]) < apart(&now, &at[&other]), "and is its own symbol's still");
}

/// Only the names asked for move, around the others; what cannot be moved is refused, and where
/// there is no room the name stays on the page and is reported.
#[test]
fn only_the_names_asked_for_move_and_never_off_the_page() {
    let mut s = symbol_session().with_fonts(test_fonts());
    let (first, second) = (name(&mut s, "Harrowmere", json!({"point":[0,0]})), name(&mut s, "Kelderford", json!({"point":[4,2]})));
    let hill = town(&mut s, 200.0, 200.0);
    call(&r(), &mut s, "object.set_locked", json!({"ids":[first],"locked":true})).unwrap();
    let before = hash(&s);
    for ids in [json!([first]), json!([hill]), json!([second, second]), json!([]), json!([999_999_999])] {
        assert!(call(&r(), &mut s, "label.arrange", json!({ "ids": ids })).is_err());
        assert_eq!(hash(&s), before);
    }
    call(&r(), &mut s, "object.set_locked", json!({"ids":[first],"locked":false})).unwrap();
    assert_eq!(arrange(&mut s, json!({"ids":[second]})), [second]);
    let curved = name(&mut s, "The Reach", json!({"curve":[[-60,0],[0,10],[60,0]]}));
    let out = call(&r(), &mut s, "label.arrange", json!({"ids":[curved]})).unwrap();
    assert!(out.value["changed"] == false && out.notices.iter().any(|n| n.english().contains("curve")), "{:?}", out.notices);

    // A name in a corner, under names that fill everything within its reach.
    let page = s.map().unwrap().meta().extent;
    let (x, y) = (page.max().x / QUANTA_PER_MU, page.max().y / QUANTA_PER_MU);
    let corner = name(&mut s, "Sarn", json!({"point":[x - 80, y - 40]}));
    for row in 0..14 {
        for column in 0..4 {
            name(&mut s, "Wide Harrowmere", json!({"point":[x - 100 - 200 * column, y - 30 * row]}));
        }
    }
    let out = call(&r(), &mut s, "label.arrange", json!({"ids":[corner]})).unwrap();
    assert!(out.value["crowded"].as_array().unwrap().contains(&json!(corner)), "{}", out.value);
    assert!(out.notices.iter().any(|n| n.english().contains("still")));
    let at = boxes(&s)[&corner];
    assert!(page.contains(at.min()) && page.contains(at.max()));
}

/// A name moves off a world road where it can, across it as along it (the road's casing and fill
/// in its way); one in a locked layer is pinned. Hemmed in by roads, a name stays on one and is not
/// said to cover something: a road is weaker than a symbol.
#[test]
fn a_name_moves_off_a_road_where_it_can_and_a_road_is_no_symbol() {
    let mut s = symbol_session().with_fonts(test_fonts());
    let road = |s: &mut Session, steps: Value| call(&r(), s, "route.draw", json!({"class":"road","steps":steps})).unwrap();
    road(&mut s, json!([[-200, -300], [200, -300]]));
    road(&mut s, json!([[0, 200], [0, 400]]));
    let (along, across) = (name(&mut s, "Harrowmere", json!({"point":[0,-295]})), name(&mut s, "Kelderford", json!({"point":[0,300]})));
    let before = hash(&s);
    call(&r(), &mut s, "layer.set_locked", json!({"core":"world.names","on":true})).unwrap();
    let out = call(&r(), &mut s, "label.arrange", json!({})).unwrap();
    assert!(out.value["changed"] == false && out.notices.iter().any(|n| n.english().contains("no unlocked name")), "{:?}", out.notices);
    call(&r(), &mut s, "layer.set_locked", json!({"core":"world.names","on":false})).unwrap();
    assert_eq!(hash(&s), before);
    let mut moved = arrange(&mut s, json!({}));
    moved.sort_unstable();
    assert_eq!(moved, [along, across]);
    // The roads' bands, as wide as a road's casing at most.
    let q = QUANTA_PER_MU;
    let bands = [
        GridRect::new(GridPoint::new(-204 * q, -304 * q), GridPoint::new(204 * q, -296 * q)),
        GridRect::new(GridPoint::new(-4 * q, 196 * q), GridPoint::new(4 * q, 404 * q)),
    ];
    let now = boxes(&s);
    for id in [along, across] {
        assert!(!bands.iter().any(|b| b.intersects(&now[&id])), "{id} is off the roads");
    }

    // Roads every few units, farther every way than a name may move: it stays on them, said to
    // cover nothing.
    let mut hemmed = symbol_session().with_fonts(test_fonts());
    for k in -70..=70 {
        road(&mut hemmed, json!([[-700, 5 * k], [700, 5 * k]]));
    }
    let lost = name(&mut hemmed, "Kelderford", json!({"point":[0,2]}));
    let out = call(&r(), &mut hemmed, "label.arrange", json!({})).unwrap();
    let crowded: Vec<u64> = out.value["crowded"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
    assert!(out.value["moved"].as_array().unwrap().is_empty() && !crowded.contains(&lost), "{:?}", out.value);
}

/// Hundreds of names, every one on another, with room between the pairs: nearly all find it.
#[test]
fn hundreds_of_names_are_arranged() {
    let mut s = symbol_session().with_fonts(test_fonts());
    for i in 0..168 {
        let (x, y) = (-880 + 160 * (i % 12), -900 + 130 * (i / 12));
        name(&mut s, "Ash", json!({"point":[x, y]}));
        name(&mut s, "Elm", json!({"point":[x + 4, y + 10]}));
    }
    let meet = |s: &Session| {
        let b: Vec<GridRect> = boxes(s).into_values().collect();
        (0..b.len()).filter(|&i| (0..b.len()).any(|j| i != j && b[i].intersects(&b[j]))).count()
    };
    let was = meet(&s);
    arrange(&mut s, json!({}));
    let now = meet(&s);
    assert!(was == 336 && now < was / 4, "{was} names lay on another, {now} do");
}
