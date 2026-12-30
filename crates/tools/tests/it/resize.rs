//! `object.transform` of what is no symbol and no name: land, lines, areas and all of a map together.

use std::collections::BTreeMap;

use fantasymapcraft_base::{Explain, Limits, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_brush_model::{Owner, Painted};
use fantasymapcraft_doc::{Decoration, LineShape, Payload};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};

use super::*;
use crate::facing::town;

struct T {
    r: Registry,
    s: Session,
}

impl T {
    fn on(s: Session) -> T {
        T { r: fantasymapcraft_tools::registry().unwrap(), s }
    }

    fn run(&mut self, tool: &str, p: Value) -> Outcome {
        call(&self.r, &mut self.s, tool, p.clone()).unwrap_or_else(|e| panic!("{tool} {p}: {}", e.message().english()))
    }

    fn made(&mut self, tool: &str, p: Value) -> u64 {
        let out = self.run(tool, p).value;
        ["object", "wall"].iter().find_map(|k| out["ids"][k].as_u64().or_else(|| out[k].as_u64())).unwrap_or_else(|| panic!("{tool}: {out}"))
    }

    fn of(&self, id: u64) -> &Payload {
        self.s.map().unwrap().object(ObjectId::from_raw(id).unwrap()).unwrap().payload()
    }

    fn land(&self, id: u64) -> Painted {
        let Payload::Painted { painted, .. } = self.of(id) else { panic!("expected land") };
        painted.clone()
    }
}

const Q: f64 = QUANTA_PER_MU as f64;

fn area(r: &MultiPolygon) -> f64 {
    r.twice_area() as f64 / 2.0 / Q / Q
}

fn middle(b: GridRect) -> [f64; 2] {
    [(b.min().x + b.max().x) as f64 / 2.0 / Q, (b.min().y + b.max().y) as f64 / 2.0 / Q]
}

/// Where `p` lies after a quarter turn clockwise and a doubling about the origin.
fn quarter_doubled(p: GridPoint) -> GridPoint {
    GridPoint::new(-2 * p.y, 2 * p.x)
}

/// Land of strokes, some taking away, over a fill: every point of its coast goes where the turn and the size put it, and each piece of it
/// keeps its brush, seed and roughness, which are in map units, so the coast is as rough as it was. The strokes are part of the land
/// then. One undo brings them back, and the land is painted on as any.
#[test]
fn land_is_turned_and_resized_with_its_coast_as_it_was_drawn() {
    let mut t = T::on(symbol_session());
    let land = t.made("land.fill_polygon", json!({"rings":[[[-60, -40], [70, -50], [60, 60], [0, 20], [-50, 50]]]}));
    let stroke = |mode: &str, y: f64, roughness: f64| {
        let samples: Vec<Value> = (0..30).map(|i| json!({"t_ms":8.0 * i as f64,"x":-90.0 + 6.0 * i as f64,"y":y + i as f64 / 3.0,"scale":0.2})).collect();
        json!({"brush":{"id":"land-rough","version":1},"mode":mode,"target":land,"roughness":roughness,"input":{"device":"mouse","samples":samples}})
    };
    t.run("brush.stroke", stroke("add", -20.0, 2.0));
    t.run("brush.stroke", stroke("remove", 10.0, 0.5));
    let (was, start) = (t.land(land), hash(&t.s));
    assert_eq!(was.entries.len(), 3);

    t.run("object.transform", json!({"ids":[land],"rotate_by":90,"scale_by":2,"about":[0, 0]}));
    let now = t.land(land);
    let there = hash(&t.s);
    let carried: Vec<Vec<GridPoint>> = was.outline.rings().map(|r| r.points().map(quarter_doubled).collect()).collect();
    let carried = MultiPolygon::from_loops(&carried, &Limits::default(), &fantasymapcraft_geom::BooleanBudget::default()).unwrap();
    assert!(now.outline.to_region() == carried);
    assert!(now.entries.is_empty());
    let runs: BTreeMap<ObjectId, _> = now.base.iter().flat_map(|b| &b.runs).map(|r| (r.id, r.to_content())).collect();
    for entry in &was.entries {
        let run = &runs[&entry.id()];
        match entry.content() {
            fantasymapcraft_brush_model::EntryContent::Ribbon(r) => {
                assert_eq!((&run.brush, run.seed, run.overrides.roughness), (&r.brush, r.seed, r.overrides.roughness));
                assert_eq!(run.settled.as_ref().and_then(|s| s.draw_scale), Some(r.draw_scale));
            }
            fantasymapcraft_brush_model::EntryContent::Polygon(p) => assert_eq!((&run.brush, run.seed), (&p.brush, p.seed)),
        }
    }
    // Each piece is whose it was.
    let owners = |p: &Painted, to: &dyn Fn(GridPoint) -> GridPoint| -> BTreeMap<GridPoint, ObjectId> {
        p.outline.rings().flat_map(|r| r.spans()).map(|s| (to(s.from), s.interval.owner.id())).collect()
    };
    let (before, after) = (owners(&was, &quarter_doubled), owners(&now, &|p| p));
    assert!(before.len() > 50 && before == after, "{} pieces, then {}", before.len(), after.len());
    assert!(now.outline.rings().flat_map(|r| r.spans()).all(|s| matches!(s.interval.owner, Owner::BaseRun(_))));

    t.run("history.undo", json!({}));
    assert_eq!((hash(&t.s), t.land(land) == was), (start, true));
    t.run("history.redo", json!({}));
    assert_eq!(hash(&t.s), there);
    t.run("brush.stroke", stroke("remove", -60.0, 1.0));
    assert!(area(&t.land(land).outline.to_region()) < area(&carried));

    // At any angle and size, about its own middle, it is as large as it should be, and as often as it is asked.
    for (degrees, factor) in [(33.0, 0.31), (-71.5, 2.7), (200.0, 0.05), (1.0, 13.0)] {
        let was = t.land(land).outline.to_region();
        t.run("object.transform", json!({"ids":[land],"rotate_by":degrees,"scale_by":factor}));
        let now = t.land(land).outline.to_region();
        let share = area(&now) / area(&was) / factor / factor;
        assert!((share - 1.0).abs() < 0.01, "{degrees} and {factor}: {share}");
        let (a, b) = (middle(was.bounds().unwrap()), middle(now.bounds().unwrap()));
        let wide = (was.bounds().unwrap().max().x - was.bounds().unwrap().min().x) as f64 / Q;
        assert!((a[0] - b[0]).abs().max((a[1] - b[1]).abs()) < wide * factor.max(1.0), "{a:?} then {b:?}");
    }
}

/// All of a map in one selection goes round one point as one drawing does: land, a lake, lines that meet, areas, a fill with its symbols,
/// a symbol and a name; and one undo takes it back. A river keeps its bends in proportion, and how wide lines are only where that is asked.
#[test]
fn everything_selected_turns_and_grows_as_one_drawing() {
    let mut t = T::on(symbol_session());
    let square = |x: f64, y: f64, r: f64| json!([[x - r, y - r], [x + r, y - r], [x + r, y + r], [x - r, y + r]]);
    let land = t.made("land.fill_polygon", json!({"rings":[square(0.0, 0.0, 200.0)]}));
    let lake = t.made("land.outline", json!({"sketch":square(-60.0, 20.0, 30.0),"band":4,"seed":3,"lake":true}));
    let river = t.made("river.draw", json!({"steps":[[100, -90], [120, 0], [90, 90]],"seed":4}));
    let road = t.made("route.draw", json!({"class":"road","steps":[[-150, -100], [150, -110]]}));
    let branch = t.made("route.draw", json!({"class":"trail","steps":[[0, 60], [0, -104]],"ends":{"last":{"snap":{}}}}));
    let realm = t.made("realm.draw", json!({"name":"A","colour":"realm_2","rings":[square(20.0, 30.0, 50.0)]}));
    let fill = t.run("scatter.fill", crate::scatter::forest(json!([square(-100.0, 120.0, 30.0)]), 9)).value["fill"].as_u64().unwrap();
    let symbol = place(&mut t.s, json!({"slot":"terrain.mountain","x":60,"y":-20}));
    let name = t.made("label.add", json!({"text":"Here","style":"names.default","anchor":{"point":[20, 90]}}));
    let ids = [land, lake, river, road, branch, realm, fill, symbol, name];

    // Something of each that lies on it, in map units.
    let marks = |t: &T| -> Vec<[f64; 2]> {
        let mu = |p: GridPoint| [p.x as f64 / Q, p.y as f64 / Q];
        let trees = crate::scatter::instances(&t.s, fill);
        let of = |id: &u64| match t.of(*id) {
            Payload::Painted { painted, .. } => middle(painted.outline.bounds().unwrap()),
            Payload::Line(l) => mu(l.steps[1]),
            Payload::Realm(r) => middle(r.intent.bounds().unwrap()),
            Payload::FillArea(f) => middle(f.shape.bounds().unwrap()),
            Payload::Instance { xform, .. } => mu(xform.point()),
            Payload::Label(l) => mu(l.anchor.points()[0]),
            other => panic!("{other:?}"),
        };
        ids.iter().map(of).chain(trees.values().map(|x| mu(x.1.point()))).collect()
    };
    let widths = |t: &T| {
        let of = |id: u64| match t.of(id) {
            Payload::Line(l) => match &l.shape {
                LineShape::River { preset, .. } => [preset.mouth_width_mu, preset.wavelength_mu],
                LineShape::Route { style, .. } => [style.casing_mu, style.fill_mu],
            },
            _ => panic!("expected a line"),
        };
        [of(river), of(road)]
    };
    let (was, wide, start) = (marks(&t), widths(&t), hash(&t.s));
    assert!(was.len() > ids.len() + 10, "with the fill's symbols: {}", was.len());
    for asked in [false, true] {
        t.run("object.transform", json!({"ids":ids,"rotate_by":90,"scale_by":0.5,"about":[10, 0],"line_widths":asked}));
        let now = marks(&t);
        assert_eq!(now.len(), was.len());
        for (a, b) in was.iter().zip(&now) {
            let to = [10.0 - a[1] / 2.0, (a[0] - 10.0) / 2.0];
            assert!((to[0] - b[0]).abs().max((to[1] - b[1]).abs()) < 0.01, "{a:?} to {to:?}, not {b:?}");
        }
        let [[mouth, bend], [casing, inner]] = widths(&t);
        assert_eq!(bend, wide[0][1] / 2.0);
        let grown = if asked { 0.5 } else { 1.0 };
        assert_eq!([mouth, casing, inner], [wide[0][0] * grown, wide[1][0] * grown, wide[1][1] * grown]);
        t.run("history.undo", json!({}));
        assert_eq!(hash(&t.s), start, "one step");
    }

    // Any of it locked, or carried off the map, and nothing is changed.
    let far = json!({"ids":ids,"scale_by":4000,"about":[0, 0]});
    assert!(call(&t.r, &mut t.s, "object.transform", far).is_err());
    assert_eq!(hash(&t.s), start);
    t.run("object.set_locked", json!({"ids":[realm],"locked":true}));
    let locked = hash(&t.s);
    let why = call(&t.r, &mut t.s, "object.transform", json!({"ids":ids,"scale_by":2,"about":[0, 0]})).unwrap_err().message().english();
    assert!(why.contains("locked"), "{why}");
    assert_eq!(hash(&t.s), locked);
}

/// What was changed by hand along a street or a wall goes with it though only the street or the wall is named, and one of those that is
/// locked keeps all of it. Roads that meet are moved without a point to turn about.
#[test]
fn what_was_changed_by_hand_goes_with_its_street_or_wall() {
    let mut t = T::on(town());
    let street = t.made("route.draw", json!({"class":"street","curve":"straight","steps":[[-300, 0], [300, 0]]}));
    t.run("houses.row", json!({"street":street,"seed":7}));
    let wall = t.made("walls.draw", json!({"steps":[[-350, -150], [350, -150], [350, 150], [-350, 150]],"closed":true}));
    for owner in [street, wall] {
        let part = |t: &T| {
            let own = |o: &fantasymapcraft_doc::Object| matches!(o.payload(), Payload::Instance { area: Some((of, _)), .. } if of.raw() == owner);
            t.s.map().unwrap().objects().iter().find(|o| own(o)).unwrap().id().raw()
        };
        let id = part(&t);
        t.run("object.move", json!({"ids":[id],"move_by":[2, 3]}));
        let at = |t: &T| {
            let Payload::Instance { xform, .. } = t.of(id) else { panic!() };
            (xform.x, xform.y)
        };
        let (was, start) = (at(&t), hash(&t.s));
        t.run("object.transform", json!({"ids":[owner],"rotate_by":90,"about":[0, 0]}));
        assert_eq!(at(&t), (-was.1, was.0), "of {owner}");
        t.run("history.undo", json!({}));
        t.run("object.set_locked", json!({"ids":[id],"locked":true}));
        let why = call(&t.r, &mut t.s, "object.transform", json!({"ids":[owner],"rotate_by":90,"about":[0, 0]})).unwrap_err().message().english();
        assert!(why.contains(&id.to_string()) && why.contains("locked"), "{why}");
        t.run("history.undo", json!({}));
        assert_eq!(hash(&t.s), start);
    }
    let cross = t.made("route.draw", json!({"class":"street","curve":"straight","steps":[[0, 90], [0, 1]],"ends":{"last":{"snap":{"reach":5}}}}));
    let step = |t: &T| if let Payload::Line(l) = t.of(cross) { *l.steps.last().unwrap() } else { panic!() };
    let was = step(&t);
    assert_eq!(was.y, 0, "it meets the street");
    t.run("object.transform", json!({"ids":[street, cross],"move_by":[10, 0]}));
    assert_eq!(step(&t).x - was.x, 10 * QUANTA_PER_MU);
}

/// What takes no turn or no size of its own is carried and says so; the frame says why it stays; and a typed turn or size, which only
/// symbols and names have, is refused for the others.
#[test]
fn what_stands_upright_is_carried_and_says_so() {
    let mut t = T::on(symbol_session());
    t.run("map.set_distance", json!({"unit":"miles","across":512.0}));
    t.run("finish.scale_bar", json!({"x":100, "y":300, "distance":60}));
    t.run("finish.frame", json!({}));
    let find = |t: &T, wanted: fn(&Decoration) -> bool| {
        let map = t.s.map().unwrap();
        map.objects().iter().find(|o| matches!(o.payload(), Payload::Decoration(d) if wanted(d))).unwrap().id().raw()
    };
    let (bar, frame) = (find(&t, |d| matches!(d, Decoration::ScaleBar(_))), find(&t, |d| matches!(d, Decoration::Frame(_))));
    let at = |t: &T| {
        let Payload::Decoration(Decoration::ScaleBar(b)) = t.of(bar) else { panic!() };
        ([b.at.x as f64 / Q + b.length_mu / 2.0, b.at.y as f64 / Q], b.length_mu)
    };
    let (was, long) = at(&t);
    let out = t.run("object.transform", json!({"ids":[bar],"rotate_by":90,"scale_by":2,"about":[0, 0]}));
    let (now, still) = at(&t);
    assert!((now[0] + 2.0 * was[1]).abs() < 0.1 && (now[1] - 2.0 * was[0]).abs() < 0.1 && long == still, "{was:?} then {now:?}");
    let said: Vec<String> = out.notices.iter().map(|n| n.english()).collect();
    assert!(said.iter().any(|s| s.contains("not turned")) && said.iter().any(|s| s.contains("not resized")), "{said:?}");
    let before = hash(&t.s);
    for p in [
        json!({"ids":[bar, frame],"scale_by":2,"about":[0, 0]}),
        json!({"ids":[bar],"scale_to":2}),
        json!({"ids":[bar],"rotate_to":2}),
        json!({"ids":[bar],"flip":"on"}),
    ] {
        assert!(call(&t.r, &mut t.s, "object.transform", p.clone()).is_err(), "{p}");
    }
    assert_eq!(hash(&t.s), before);
}

/// A town goes with its streets and its wall: turned, it has the houses, towers and gates it had; made half as large, its streets have
/// room for fewer, each as large as it was. Those named with their street are not moved twice.
#[test]
fn a_town_is_laid_out_along_what_is_carried() {
    let mut t = T::on(town());
    let street = t.made("route.draw", json!({"class":"street","curve":"straight","steps":[[-300, 0], [300, 0]]}));
    t.run("houses.row", json!({"street":street,"seed":7}));
    t.made("walls.draw", json!({"steps":[[-350, -150], [350, -150], [350, 150], [-350, 150]],"closed":true}));
    let parts = |t: &T| -> BTreeMap<(u64, String), [f64; 3]> {
        let of = |o: &fantasymapcraft_doc::Object| match o.payload() {
            Payload::Instance { area: Some((owner, slot)), xform, .. } => {
                Some(((owner.raw(), format!("{slot:?}")), [xform.x as f64 / Q, xform.y as f64 / Q, f64::from(xform.scale)]))
            }
            _ => None,
        };
        t.s.map().unwrap().objects().iter().filter_map(|o| of(o)).collect()
    };
    let everything: Vec<u64> = t.s.map().unwrap().objects().iter().map(|o| o.id().raw()).collect();
    let (was, start) = (parts(&t), hash(&t.s));
    assert!(was.len() > 40, "{}", was.len());

    let out = t.run("object.transform", json!({"ids":everything,"rotate_by":90,"about":[0, 0]}));
    assert_eq!(out.value["follow"].as_u64(), u64::try_from(was.len()).ok());
    let turned = parts(&t);
    assert_eq!(turned.len(), was.len());
    for (key, a) in &was {
        let b = turned[key];
        assert!((b[0] + a[1]).abs().max((b[1] - a[0]).abs()) < 0.1 && a[2] == b[2], "{key:?}: {a:?} then {b:?}");
    }
    t.run("history.undo", json!({}));
    assert_eq!(hash(&t.s), start);

    t.run("object.transform", json!({"ids":everything,"scale_by":0.5,"about":[0, 0]}));
    let half = parts(&t);
    assert!(half.len() * 3 < was.len() * 2 && half.len() * 3 > was.len(), "{} of {}", half.len(), was.len());
    assert!(half.values().all(|p| p[0].abs() < 190.0 && p[1].abs() < 100.0));
}
