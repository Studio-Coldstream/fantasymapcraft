//! Trees and rocks on Battle maps (D338): placed as a World map's are, sized by the drawings in cells, on open ground.

use fantasymapcraft_base::Explain as _;
use fantasymapcraft_doc::{CoreKind, Map, Payload};
use fantasymapcraft_engine::Session;
use fantasymapcraft_pack::{Pack, PackLimits};

use super::*;
use crate::battle::battle;
use crate::rooms::rect;

/// A cell, in map units.
const CELL: f64 = 64.0;
/// How far the test's tree and rock reach from their middles, in map units: their drawings' corners.
const CROWN: f64 = 1.75 * CELL;
const ROCK: f64 = 0.75 * CELL;

/// A round drawing `reach` quanta of its box from its middle, `by` to the right and down of it, as a part in `role`.
fn round(role: &str, kind: &str, reach: f64, by: i64) -> String {
    let at = |i: i32| {
        let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(f64::from(i) / 16.0);
        format!("[{}, {}]", 16384 + by + (reach * cos) as i64, 16384 + by + (reach * sin) as i64)
    };
    let ring: Vec<String> = (0..16).map(|i| at((24 - i) % 16)).collect();
    format!("\n[[parts]]\nrole = \"{role}\"\nkind = \"{kind}\"\n\n[[parts.fill]]\nouter = [{}]\n", ring.join(", "))
}

/// A symbol `reach` map units large, drawn in `role` and `crown` over its shadow, which falls to the right and below it.
fn grown(id: &str, slot: &str, reach: f64, roles: [&str; 2]) -> String {
    let r = reach / CELL * 4096.0;
    let (lo, hi) = (16384 - r as i64, 16384 + r as i64 + 2048);
    format!(
        "id = \"{id}\"\nmode = \"battle\"\nslot = \"{slot}\"\nweight = 1\nview = \"top_down\"\nsize = [32768, 32768]\nanchor = [16384, 16384]\ndefault_size = 8192\n\n[footprint]\nouter = [[{lo}, {lo}], [{lo}, {hi}], [{hi}, {hi}], [{hi}, {lo}]]\n{}{}{}",
        round("shadow", "shade", r, 2048),
        round(roles[0], "fill", r, 0),
        round(roles[1], "fill", r * 0.7, 0),
    )
}

/// A pack with a tree, a rock and a crate.
pub(crate) fn wood_pack() -> Pack {
    let manifest = "format = 1\nid = \"woods\"\nversion = 1\nname = \"Woods\"\nlicence = \"CC0-1.0\"\nmodes = [\"battle\"]\narea_slots = [\"prop.crate\", \"terrain.rocks\", \"tree.broadleaf\"]\n";
    let (tree, rock) = (grown("oak.1", "tree.broadleaf", CROWN, ["green", "wood"]), grown("rocks.1", "terrain.rocks", ROCK, ["joint", "stone"]));
    let files: [(&str, &[u8]); 5] = [
        ("pack.toml", manifest.as_bytes()),
        ("palettes/stone-and-timber.toml", include_bytes!("../../../../packs/battle-stone-and-timber/palettes/stone-and-timber.toml")),
        ("symbols/crate.1.toml", include_bytes!("../../../../packs/battle-stone-and-timber/symbols/crate.1.toml")),
        ("symbols/oak.1.toml", tree.as_bytes()),
        ("symbols/rocks.1.toml", rock.as_bytes()),
    ];
    Pack::load(&files, &PackLimits::default()).unwrap()
}

fn run(s: &mut Session, tool: &str, p: Value) -> Outcome {
    let r = fantasymapcraft_tools::registry().unwrap();
    call(&r, s, tool, p.clone()).unwrap_or_else(|e| panic!("{tool} {p}: {}", e.error.message().english()))
}

/// Where the symbols of `core` stand, in map units, in order.
fn stand(map: &Map, core: CoreKind) -> Vec<[f64; 2]> {
    let ids = map.layer(core).into_iter().flat_map(|c| c.nodes.iter().flat_map(|n| n.objects().iter()));
    let mut out: Vec<[f64; 2]> = ids
        .filter_map(|&id| match map.object(id)?.payload() {
            Payload::Instance { xform, placement, .. } if !placement.tombstone => Some([xform.x as f64 / 1024.0, xform.y as f64 / 1024.0]),
            _ => None,
        })
        .collect();
    out.sort_by(|a, b| a.partial_cmp(b).unwrap());
    out
}

fn trees(s: &Session) -> Vec<[f64; 2]> {
    stand(s.map().unwrap(), CoreKind::BattleTrees)
}

fn far(a: [f64; 2], b: [f64; 2]) -> f64 {
    let (x, y) = (a[0] - b[0], a[1] - b[1]);
    (x * x + y * y).sqrt()
}

/// How far `p` is from the box `[x0, y0, x1, y1]`: 0 in it.
fn off(p: [f64; 2], b: [f64; 4]) -> f64 {
    let out = |v: f64, lo: f64, hi: f64| (lo - v).max(v - hi).max(0.0);
    far([out(p[0], b[0], b[2]), out(p[1], b[1], b[3])], [0.0; 2])
}

/// Whether `p` is in the box `b` and farther than `by` from its sides.
fn within(p: [f64; 2], b: [f64; 4], by: f64) -> bool {
    p[0] > b[0] + by && p[0] < b[2] - by && p[1] > b[1] + by && p[1] < b[3] - by
}

fn r4(b: [f64; 4]) -> Value {
    rect(b[0], b[1], b[2], b[3])
}

const WOOD: [f64; 4] = [-1536.0, -1024.0, 1536.0, 1024.0];

fn wood(s: &mut Session) -> u64 {
    run(s, "scatter.fill", json!({"lasso":r4(WOOD),"mix":[{"slot":"tree.broadleaf"}],"seed":7})).value["fill"].as_u64().unwrap()
}

/// What is placed goes to the layer of its kind, by whatever command and however it is named, and the eraser finds it there.
#[test]
fn trees_and_rocks_go_to_their_own_layers() {
    let mut s = battle(vec![wood_pack()], 2048);
    let kinds = |s: &Session| {
        let map = s.map().unwrap();
        [CoreKind::BattleTrees, CoreKind::BattleTerrain, CoreKind::BattleProps].map(|c| !stand(map, c).is_empty())
    };
    let samples = json!([{"t_ms":0,"x":0,"y":0},{"t_ms":100,"x":900,"y":0}]);
    let spray = |mix: Value| json!({"samples":samples,"device":"synthetic","mix":mix,"seed":1});
    let fill = |mix: Value| json!({"lasso":r4([0.0, 0.0, 900.0, 900.0]),"mix":mix,"seed":1});
    let (tree, rock, box_) = (json!({"slot":"tree.broadleaf"}), json!({"slot":"terrain.rocks"}), json!({"slot":"prop.crate"}));
    let (in_trees, in_terrain, in_props) = ([true, false, false], [false, true, false], [false, false, true]);
    for (tool, p, where_) in [
        ("symbol.place", json!({"slot":"tree.broadleaf","x":0,"y":0,"seed":1}), in_trees),
        ("symbol.place", json!({"item":"rocks.1","x":0,"y":0}), in_terrain),
        ("scatter.fill", fill(json!([tree])), in_trees),
        ("scatter.fill", fill(json!([{"item":"rocks.1"}])), in_terrain),
        ("scatter.fill", fill(json!([box_])), in_props),
        ("scatter.spray", spray(json!([rock, tree])), in_trees),
        ("scatter.spray", spray(json!([rock, box_])), in_terrain),
        ("scatter.spray", spray(json!([{"item":"oak.1"}])), in_trees),
    ] {
        run(&mut s, tool, p.clone());
        assert_eq!(kinds(&s), where_, "{tool} {p}");
        run(&mut s, "history.undo", json!({}));
        assert_eq!(kinds(&s), [false; 3]);
    }
    wood(&mut s);
    let before = trees(&s).len();
    run(&mut s, "object.erase", json!({"path":[[0, 0]],"radius":400,"slots":["tree.broadleaf"]}));
    let left = trees(&s);
    assert!(left.len() < before && !left.is_empty() && left.iter().all(|p| far(*p, [0.0; 2]) > 400.0));
}

/// A wood one can walk in: its crowns lie over one another a little, and there is more than a figure's width between any two trunks.
#[test]
fn crowns_meet_and_there_is_room_between_the_trunks() {
    let mut s = battle(vec![wood_pack()], 2048);
    wood(&mut s);
    let all = trees(&s);
    assert!(all.len() > 40);
    let nearest = |i: usize| all.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, q)| far(all[i], *q)).fold(f64::MAX, f64::min);
    let near: Vec<f64> = (0..all.len()).map(nearest).collect();
    assert!(near.iter().all(|d| *d > 1.5 * CELL), "{:?}", near.iter().copied().fold(f64::MAX, f64::min));
    assert!(near.iter().filter(|d| **d < 2.0 * CROWN).count() > near.len() / 2, "most crowns meet another");
}

/// One stroke of the brush at its full density closes the crowns: hardly any ground is seen in its middle. At half they still overlap a
/// little and leave room between them, and at less they stand clear of one another.
#[test]
fn a_dense_stroke_closes_the_crowns() {
    let sprayed = |density: f64| {
        let mut s = battle(vec![wood_pack()], 2048);
        let samples = json!([{"t_ms":0,"x":-1200,"y":0},{"t_ms":1000,"x":1200,"y":0}]);
        run(
            &mut s,
            "scatter.spray",
            json!({"samples":samples,"device":"synthetic","mix":[{"slot":"tree.broadleaf"}],"half_width":256,"density":density,"seed":3}),
        );
        trees(&s)
    };
    let covered = |all: &[[f64; 2]]| {
        let places: Vec<[f64; 2]> = (-70..=70).flat_map(|x| (-10..=10).map(move |y| [f64::from(x) * 16.0, f64::from(y) * 16.0])).collect();
        places.iter().filter(|p| all.iter().any(|t| far(*t, **p) < CROWN)).count() as f64 / places.len() as f64
    };
    let nearest = |all: &[[f64; 2]]| {
        let pairs = all.iter().enumerate().flat_map(|(i, a)| all.iter().skip(i + 1).map(move |b| far(*a, *b)));
        pairs.fold(f64::MAX, f64::min)
    };
    let (full, half, thin) = (sprayed(1.0), sprayed(0.5), sprayed(0.3));
    assert!(covered(&full) > 0.97 && covered(&half) < 0.8, "{} {}", covered(&full), covered(&half));
    assert!(full.len() > 2 * half.len() && half.len() > thin.len(), "{} {} {}", full.len(), half.len(), thin.len());
    assert!(nearest(&half) > 1.5 * CROWN && nearest(&thin) >= 1.99 * CROWN, "{} {}", nearest(&half), nearest(&thin));
}

/// Trees keep their crowns off a room with a laid floor, its walls, the way through them, water, a pit and paving, and stand in a courtyard of
/// grass and on an island, unless told otherwise; a stroke does as an area does.
#[test]
fn trees_stand_on_open_ground() {
    let (hall, yard) = ([-1400.0, -900.0, -900.0, -400.0], [-600.0, -900.0, 200.0, -100.0]);
    let (lake, isle, pit, paved) =
        ([300.0, -100.0, 1500.0, 1000.0], [600.0, 200.0, 1200.0, 700.0], [-1400.0, 300.0, -1000.0, 700.0], [-700.0, 300.0, -200.0, 800.0]);
    let mut s = battle(vec![wood_pack()], 2048);
    run(&mut s, "battle.room", json!({"corners":r4(hall),"floor":"flagstone"}));
    // Sixteen steps of the plan a cell.
    let east = crate::rooms::plan(&s).unwrap().walls.iter().find(|w| w.a.x == -225 && w.b.x == -225).unwrap().id;
    run(&mut s, "battle.room", json!({"corners":r4(yard),"floor":"grass"}));
    // Water lies over the ground, so an island is where there is none.
    run(&mut s, "surface.draw", json!({"kind":"water","outline":r4(lake),"holes":[r4(isle)]}));
    run(&mut s, "surface.draw", json!({"kind":"pit","outline":r4(pit)}));
    run(&mut s, "surface.draw", json!({"kind":"flagstone","outline":r4(paved)}));
    run(&mut s, "battle.opening", json!({"wall":east,"at":218,"kind":"door"}));
    let clear = |all: &[[f64; 2]], by: f64| {
        for &p in all {
            assert!([hall, pit, paved].iter().all(|b| off(p, *b) >= by - 1.0), "{p:?} is over what is closed");
            assert!(off(p, lake) >= by - 1.0 || within(p, isle, by - 1.0), "{p:?} is over the water");
            assert!(off(p, yard) >= by - 1.0 || within(p, yard, by - 1.0), "{p:?} is over a wall");
            assert!(off(p, [-964.0, -682.0, -836.0, -618.0]) >= by - 1.0, "{p:?} is in the doorway");
        }
    };
    wood(&mut s);
    let all = trees(&s);
    clear(&all, CROWN);
    assert!(all.iter().any(|p| within(*p, yard, 0.0)) && all.iter().any(|p| within(*p, isle, 0.0)));
    run(&mut s, "history.undo", json!({}));
    // A stroke across all of it.
    let samples: Vec<Value> = (0..=24).map(|i| json!({"t_ms":i * 20,"x":-1500 + 125 * i,"y":if i % 2 == 0 { -800 } else { 900 }})).collect();
    let stroke = |slot: &str, land: Value| {
        let mut p = json!({"samples":samples,"device":"synthetic","mix":[{"slot":slot}],"seed":2});
        if !land.is_null() {
            p["keep_on_land"] = land;
        }
        p
    };
    for (slot, core, by) in [("tree.broadleaf", CoreKind::BattleTrees, CROWN), ("terrain.rocks", CoreKind::BattleTerrain, ROCK)] {
        run(&mut s, "scatter.spray", stroke(slot, Value::Null));
        let sprayed = stand(s.map().unwrap(), core);
        assert!(sprayed.len() > 20, "{slot}: {}", sprayed.len());
        clear(&sprayed, by);
        run(&mut s, "history.undo", json!({}));
    }
    run(&mut s, "scatter.spray", stroke("tree.broadleaf", json!(false)));
    assert!(trees(&s).iter().any(|p| off(*p, lake) == 0.0 && !within(*p, isle, 0.0)), "told to, they stand in water");
}

/// The trees give way to what is built, dug or paved after them, in its own step, and come back when it goes; each time the wood is what
/// deriving it whole gives.
#[test]
fn a_wood_gives_way_and_comes_back() {
    let mut s = battle(vec![wood_pack()], 2048);
    // A room and a pond there before, so nothing is the first of its kind.
    run(&mut s, "battle.room", json!({"corners":r4([1024.0, 512.0, 1408.0, 896.0]),"floor":"planks"}));
    let fill = wood(&mut s);
    let first = trees(&s);
    let whole = |s: &mut Session, what: &str| {
        let now = trees(s);
        run(s, "scatter.rederive", json!({ "fill": fill }));
        assert_eq!(trees(s), now, "{what}: as the whole wood is");
        run(s, "history.undo", json!({}));
        now
    };
    let hall = [-512.0, -512.0, 128.0, 0.0];
    let room = run(&mut s, "battle.room", json!({"corners":r4(hall),"floor":"flagstone"})).value["room"].as_u64().unwrap();
    let with_room = whole(&mut s, "a room");
    assert!(with_room.iter().all(|p| off(*p, hall) >= CROWN - 1.0) && first.iter().any(|p| off(*p, hall) < CROWN));
    let stood = first.iter().filter(|p| with_room.contains(p)).count();
    assert!(3 * stood > 2 * first.len(), "{stood} of {} stand as they stood", first.len());
    // Laid with grass, it is a courtyard; paved again, a hall.
    run(&mut s, "battle.restyle", json!({"room":room,"floor":"grass"}));
    assert!(whole(&mut s, "a floor of grass").iter().any(|p| within(*p, hall, 0.0)));
    run(&mut s, "history.undo", json!({}));
    assert_eq!(trees(&s), with_room);
    // Larger, by its corner.
    run(&mut s, "battle.move_corner", json!({"from":[128.0, 0.0],"to":[384.0, 256.0]}));
    assert!(whole(&mut s, "a corner moved").iter().all(|p| off(*p, [128.0, 0.0, 200.0, 60.0]) > 0.0));
    let pond = [-1300.0, 200.0, -600.0, 800.0];
    let water = run(&mut s, "surface.draw", json!({"kind":"water","outline":r4(pond)})).value["ids"]["object"].as_u64().unwrap();
    assert!(whole(&mut s, "a pond").iter().all(|p| off(*p, pond) >= CROWN - 1.0));
    let isle = [-1200.0, 300.0, -700.0, 700.0];
    // Water taken away again leaves an island.
    let stroke = json!([{ "t_ms": 0.0, "x": -1000, "y": 500 }, { "t_ms": 90.0, "x": -900, "y": 500 }]);
    run(&mut s, "surface.paint", json!({"erase":true,"core":"battle.water","radius":200,"device":"synthetic","default_scale":1.0,"samples":stroke}));
    assert!(whole(&mut s, "an island").iter().any(|p| within(*p, isle, 0.0)));
    run(&mut s, "object.move", json!({"ids":[water],"dx":200,"dy":0}));
    whole(&mut s, "the pond moved");
    run(&mut s, "object.delete", json!({"ids":[water]}));
    whole(&mut s, "the pond gone");
    // The pond gone and moved, the island, the pond, the corner.
    for _ in 0..5 {
        run(&mut s, "history.undo", json!({}));
    }
    assert_eq!(trees(&s), with_room);
    run(&mut s, "battle.delete", json!({"room":room}));
    assert_eq!(trees(&s), first, "the wood is as it was before the room");
}

/// The shadows of a wood lie under all its crowns, whichever tree was placed last, and are one shadow: no darker where two of them fall. In a
/// layer half see-through the same, faded as one; and what stands in a shadow is found there before the tree that casts it.
#[test]
fn the_shadows_of_a_wood_are_one_beneath_its_crowns() {
    let mut s = battle(vec![wood_pack()], 1024);
    run(&mut s, "map.set_ground", json!({"cover":"bare"}));
    let picture = |s: &mut Session| {
        let out = run(s, "render.preview", json!({"area":{"x0":-512,"y0":-512,"x1":512,"y1":512},"max_side":512}));
        let pixels = out.image.unwrap().rgba().to_vec();
        move |x: i64, y: i64| -> [u8; 4] {
            let i = usize::try_from(((y + 512) / 2 * 512 + (x + 512) / 2) * 4).unwrap();
            pixels[i..i + 4].try_into().unwrap()
        }
    };
    let bare = picture(&mut s);
    let place = |s: &mut Session, x: i64, y: i64| {
        run(s, "symbol.place", json!({"slot":"tree.broadleaf","x":x,"y":y,"seed":1,"snap":"off"})).value["ids"]["object"].as_u64().unwrap()
    };
    // One tree, then another whose shadow falls on it.
    let beside = place(&mut s, 150, 150);
    let one = picture(&mut s);
    place(&mut s, 0, 0);
    let two = picture(&mut s);
    assert_ne!(one(95, 95), bare(95, 95), "a crown");
    assert_eq!(two(95, 95), one(95, 95), "no shadow on the crown of the tree beside it");
    run(&mut s, "object.delete", json!({"ids":[beside]}));
    run(&mut s, "history.undo", json!({}));
    for _ in 0..2 {
        run(&mut s, "history.undo", json!({}));
    }
    // Two side by side across the light: their shadows meet on the ground below them.
    place(&mut s, -70, 70);
    place(&mut s, 70, -70);
    let (both, single, open) = ((60, 60), (-38, 202), (400, 400));
    let check = |s: &mut Session| {
        let p = picture(s);
        assert_ne!(p(single.0, single.1), p(open.0, open.1), "a shadow");
        assert_eq!(p(both.0, both.1), p(single.0, single.1), "one shadow, not two");
        p(single.0, single.1)
    };
    let dark = check(&mut s);
    let layer = s.map().unwrap().layer(CoreKind::BattleTrees).unwrap().insert_into.0.raw();
    run(&mut s, "layer.set_opacity", json!({"layer":layer,"opacity":50}));
    assert_ne!(check(&mut s), dark, "fainter");
    let box_ = run(&mut s, "symbol.place", json!({"slot":"prop.crate","x":single.0,"y":single.1,"seed":1,"snap":"off"})).value["ids"]["object"].clone();
    let hit = |s: &mut Session, (x, y): (i64, i64)| run(s, "object.at", json!({"x":x,"y":y})).value["objects"][0].clone();
    assert_eq!(hit(&mut s, (-70, 70))["core"], "battle.trees");
    assert_eq!(hit(&mut s, single)["id"], box_, "what stands in a shadow");
}

/// Trees in another layer have one shadow too, beneath the first of them there: over what lay there before it, a table say, and under what
/// came after, in every part of the map alike; what stands in it is found before the tree. What is no tree keeps its shadow.
#[test]
fn trees_among_props_and_rocks_have_one_shadow_beneath_them() {
    // Two map units a pixel, whatever the area.
    let picture = |s: &mut Session, [x0, y0, side]: [i64; 3]| {
        let out = run(s, "render.preview", json!({"area":{"x0":x0,"y0":y0,"x1":x0 + side,"y1":y0 + side},"max_side":side / 2}));
        let pixels = out.image.unwrap().rgba().to_vec();
        move |x: i64, y: i64| -> [u8; 4] {
            let i = usize::try_from(((y - y0) / 2 * (side / 2) + (x - x0) / 2) * 4).unwrap();
            pixels[i..i + 4].try_into().unwrap()
        }
    };
    const ALL: [i64; 3] = [-1024, -1024, 2048];
    for core in ["battle.props", "battle.terrain"] {
        let mut s = battle(vec![wood_pack()], 1024);
        run(&mut s, "map.set_ground", json!({"cover":"bare"}));
        let place = |s: &mut Session, slot: &str, x: i64, y: i64| {
            run(s, "symbol.place", json!({"slot":slot,"x":x,"y":y,"seed":1,"snap":"off","core":core})).value["ids"]["object"].as_u64().unwrap()
        };
        let hit = |s: &mut Session, x: i64, y: i64| run(s, "object.at", json!({"x":x,"y":y})).value["objects"].clone();
        let (single, both) = ((-38, 202), (60, 60));
        // A crate there before the trees, in what will be one's shadow.
        let old = place(&mut s, "prop.crate", single.0, single.1);
        let crate_ = picture(&mut s, ALL)(single.0, single.1);
        assert_eq!(hit(&mut s, single.0, single.1)[0]["id"], json!(old));
        place(&mut s, "tree.broadleaf", -70, 70);
        let there = hit(&mut s, single.0, single.1);
        assert_eq!(there[0]["id"], json!(old), "{core}: what stands in a shadow is found before the later tree that casts it: {there}");
        assert_ne!(picture(&mut s, ALL)(single.0, single.1), crate_, "{core}: the shadow falls on what was there");
        place(&mut s, "tree.broadleaf", 70, -70);
        let p = picture(&mut s, ALL);
        let across = (202, -38);
        assert_ne!(p(across.0, across.1), p(400, 400), "{core}: a shadow");
        assert_eq!(p(both.0, both.1), p(across.0, across.1), "{core}: one shadow, not two");
        // Beside a tree there already, no shadow on its crown.
        let one = p(-70, 70);
        let west = place(&mut s, "tree.broadleaf", -220, -80);
        assert_eq!(
            picture(&mut s, ALL)(-125, 15),
            {
                let q = p(-125, 15);
                assert_ne!(q, p(400, 400));
                q
            },
            "{core}: a crown is not darkened"
        );
        assert_eq!(picture(&mut s, ALL)(-70, 70), one);
        run(&mut s, "object.delete", json!({"ids":[west]}));
        // A crate that came after the first of them stands over the shadow of a later one, also in a picture without that first.
        place(&mut s, "prop.crate", 700 + 32, 700 + 132);
        let new = picture(&mut s, ALL)(732, 832);
        place(&mut s, "tree.broadleaf", 700, 700);
        for area in [ALL, [512, 512, 512]] {
            assert_eq!(picture(&mut s, area)(732, 832), new, "{core}: {area:?}");
        }
    }
}

/// Two layers of trees are two shadows, one over the other; a group round them fades both together, and a layer in it once more: each opacity
/// counts once.
#[test]
fn two_layers_of_trees_cast_two_shadows() {
    let mut s = battle(vec![wood_pack()], 1024);
    run(&mut s, "map.set_ground", json!({"cover":"bare"}));
    let add = |s: &mut Session, p: Value| run(s, "layer.add", p).value["ids"]["layer"].as_u64().unwrap();
    let group = add(&mut s, json!({"core":"battle.trees","name":"Woods","group":true}));
    let layers = ["Near", "Far"].map(|name| add(&mut s, json!({"core":"battle.trees","name":name,"parent":group})));
    for (layer, [x, y]) in layers.into_iter().zip([[-70, 70], [70, -70]]) {
        run(&mut s, "symbol.place", json!({"slot":"tree.broadleaf","x":x,"y":y,"seed":1,"snap":"off","core":"battle.trees","layer":layer}));
    }
    // How much of the ground is hidden: nothing lies there but shadows. In both, and in that of the first
    // and the second alone, from the picture's corner.
    let dark = |s: &mut Session| {
        let out = run(s, "render.preview", json!({"area":{"x0":-512,"y0":-512,"x1":512,"y1":512},"max_side":512}));
        let image = out.image.unwrap();
        [(572, 572), (474, 714), (714, 474)].map(|(x, y)| f64::from(image.rgba()[(y / 2 * 512 + x / 2) * 4 + 3]) / 255.0)
    };
    let both = |a: f64, b: f64| 1.0 - (1.0 - a) * (1.0 - b);
    let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01);
    let [two, one, other] = dark(&mut s);
    assert!(one > 0.1 && near([two, one, 0.0], [both(one, one), other, 0.0]), "{two} of {one} and {other}");
    run(&mut s, "layer.set_opacity", json!({"layer":group,"opacity":50}));
    let faded = dark(&mut s);
    assert!(near(faded, [two / 2.0, one / 2.0, one / 2.0]), "the group: {faded:?}");
    run(&mut s, "layer.set_opacity", json!({"layer":layers[0],"opacity":50}));
    let faded = dark(&mut s);
    assert!(near(faded, [both(one / 2.0, one) / 2.0, one / 4.0, one / 2.0]), "and a layer in it: {faded:?}");
}

/// A wood whose trees are in a pack that is not here waits as it stands while a room is built and a pond dug in it; with the pack here again it
/// keeps off them by the next change near it, as they are then.
#[test]
fn a_wood_without_its_pack_waits_and_then_keeps_off_what_was_built_meanwhile() {
    let mut s = battle(vec![wood_pack()], 2048);
    let fill = wood(&mut s);
    let first = trees(&s);
    let mut s = s.with_packs(Vec::<Pack>::new());
    let (hall, pond) = ([-512.0, -512.0, 128.0, 0.0], [300.0, 100.0, 900.0, 700.0]);
    run(&mut s, "battle.room", json!({"corners":r4(hall),"floor":"flagstone"}));
    run(&mut s, "surface.draw", json!({"kind":"water","outline":r4(pond)}));
    assert_eq!(trees(&s), first, "it waits");
    let mut s = s.with_packs(vec![wood_pack()]);
    run(&mut s, "battle.room", json!({"corners":r4([1024.0, -896.0, 1280.0, -640.0]),"floor":"planks"}));
    let now = trees(&s);
    assert!(now.len() > first.len() / 2 && now.iter().all(|p| off(*p, hall) >= CROWN - 1.0 && off(*p, pond) >= CROWN - 1.0));
    run(&mut s, "scatter.rederive", json!({ "fill": fill }));
    assert_eq!(trees(&s), now, "as the whole wood is");
}

/// Rock and water painted in a wood, each in its own layer, are kept off like water in Ground: the wood gives way in the brush's own step, as
/// deriving it whole would, and comes back with the undo; so do strokes painted after them. A bog and bare stone are ground it stands on.
#[test]
fn a_wood_gives_way_to_rock_and_water_painted_in_it() {
    let mut s = battle(vec![wood_pack()], 2048);
    let fill = wood(&mut s);
    let first = trees(&s);
    let paint = |s: &mut Session, kind: &str, [x, y]: [f64; 2]| {
        let samples = json!([{"t_ms":0,"x":x - 300.0,"y":y},{"t_ms":100,"x":x + 300.0,"y":y}]);
        run(s, "surface.paint", json!({"kind":kind,"radius":150,"softness":0,"roughness":0,"device":"synthetic","samples":samples}));
    };
    // How many stand in the middle of what was painted.
    let on = |all: &[[f64; 2]], [x, y]: [f64; 2], by: f64| all.iter().filter(|p| off(**p, [x - 250.0, y - 60.0, x + 250.0, y + 60.0]) < by).count();
    for (n, (kind, core, open)) in [
        ("rock", CoreKind::BattleTerrain, false),
        ("water", CoreKind::BattleWater, false),
        ("deep_water", CoreKind::BattleWater, false),
        ("bog", CoreKind::BattleGround, true),
        ("stone", CoreKind::BattleGround, true),
    ]
    .into_iter()
    .enumerate()
    {
        let at = [-900.0 + 450.0 * n as f64, -500.0 + 250.0 * n as f64];
        assert!(on(&first, at, 0.1 * CELL) > 0, "{kind}: trees stood there");
        paint(&mut s, kind, at);
        assert!(s.map().unwrap().layer(core).unwrap().nodes.iter().any(|n| !n.objects().is_empty()), "{kind} lies in {}", core.id());
        let now = trees(&s);
        if open {
            assert_eq!(now, first, "{kind} is ground a tree stands on");
        } else {
            assert_eq!(on(&now, at, CROWN), 0, "{kind}: no crown over it");
        }
        run(&mut s, "scatter.rederive", json!({ "fill": fill }));
        assert_eq!(trees(&s), now, "{kind}: as the whole wood is");
        run(&mut s, "history.undo", json!({}));
        if !open {
            let samples = json!([{"t_ms":0,"x":at[0],"y":at[1] - 600.0},{"t_ms":100,"x":at[0],"y":at[1] + 600.0}]);
            run(&mut s, "scatter.spray", json!({"samples":samples,"device":"synthetic","mix":[{"slot":"terrain.rocks"}],"seed":2}));
            let strewn = stand(s.map().unwrap(), CoreKind::BattleTerrain);
            assert!(!strewn.is_empty() && on(&strewn, at, ROCK) == 0, "{kind}: nor a rock of a stroke");
            run(&mut s, "history.undo", json!({}));
        }
        run(&mut s, "history.undo", json!({}));
        assert_eq!(trees(&s), first, "{kind}: undone");
    }
    // Grass painted in a lake lies under the water; an island is where the water is taken away, and the wood comes back to it.
    let spot =
        |radius: i32, kind: &str| json!({"kind":kind,"radius":radius,"softness":0,"roughness":0,"device":"synthetic","samples":[{"t_ms":0,"x":0,"y":0}]});
    let isle = |s: &Session| trees(s).iter().filter(|p| off(**p, [-200.0, -200.0, 200.0, 200.0]) == 0.0).count();
    run(&mut s, "surface.paint", spot(700, "water"));
    assert_eq!(isle(&s), 0);
    run(&mut s, "surface.paint", spot(400, "grass"));
    assert_eq!(isle(&s), 0);
    let taken = json!({"erase":true,"core":"battle.water","radius":400,"device":"synthetic","samples":[{"t_ms":0,"x":0,"y":0}]});
    run(&mut s, "surface.paint", taken);
    assert!(isle(&s) > 0);
}

/// What a rock casts lies on the ground beside it, what a tree casts on the rock; and neither shadow is anything to click.
#[test]
fn a_rocks_shadow_lies_beneath_a_trees_and_neither_is_clicked() {
    let mut s = battle(vec![wood_pack()], 1024);
    let id = |out: Outcome| out.value["ids"]["object"].clone();
    let slab = id(run(&mut s, "surface.draw", json!({"kind":"stone","outline":r4([-640.0, -640.0, 640.0, 640.0])})));
    let rock = id(run(&mut s, "surface.draw", json!({"kind":"rock","outline":r4([-256.0, -256.0, 256.0, 256.0])})));
    let top = |s: &mut Session, x: i32, y: i32| run(s, "object.at", json!({"x":x,"y":y})).value["objects"][0]["id"].clone();
    let pixel = |s: &mut Session, x: i32, y: i32| {
        let out = run(s, "render.preview", json!({"area":{"x0":x,"y0":y,"x1":x + 8,"y1":y + 8},"max_side":8}));
        out.image.unwrap().rgba().chunks(4).map(|p| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])).sum::<u32>()
    };
    // Just below the rock, past its face, and far from it.
    assert!(pixel(&mut s, 0, 271) < pixel(&mut s, 0, 500), "the rock's shadow falls on the ground");
    assert_eq!((top(&mut s, 0, 274), top(&mut s, 0, 0)), (slab, rock.clone()));
    // A tree over the rock's corner, whose shadow falls on the rock.
    let bare = pixel(&mut s, 104, 104);
    let tree = id(run(&mut s, "symbol.place", json!({"slot":"tree.broadleaf","x":0,"y":0,"seed":1,"snap":"off"})));
    assert!(pixel(&mut s, 104, 104) < bare, "the tree's shadow falls on the rock");
    assert_eq!((top(&mut s, 104, 104), top(&mut s, 0, 0)), (rock, tree));
}

/// A tabletop's file says that trees and rocks do not block sight, where the map has them; one without says nothing of them, nor one that hides them.
#[test]
fn a_tabletops_file_says_that_trees_and_rocks_do_not_block_sight() {
    let mut s = battle(vec![wood_pack()], 1024);
    let said = |s: &mut Session, what: &str| run(s, "export.vtt_preview", json!({})).notices.iter().filter(|n| n.english().contains(what)).count();
    run(&mut s, "symbol.place", json!({"slot":"prop.crate","x":0,"y":0,"seed":1}));
    assert_eq!((said(&mut s, "Trees"), said(&mut s, "rocks")), (0, 0));
    run(&mut s, "symbol.place", json!({"slot":"tree.broadleaf","x":0,"y":0,"seed":1}));
    assert_eq!((said(&mut s, "Trees"), said(&mut s, "rocks")), (1, 0));
    run(&mut s, "symbol.place", json!({"slot":"terrain.rocks","x":300,"y":0,"seed":1}));
    run(&mut s, "layer.set_visible", json!({"core":"battle.trees","on":false}));
    assert_eq!((said(&mut s, "Trees"), said(&mut s, "rocks")), (0, 1));
}
