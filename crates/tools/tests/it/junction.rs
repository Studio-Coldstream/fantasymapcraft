//! Road networks (R5 LI5a): roads that join stay joined when edited, a crossroads moves as one,
//! deleting a lane leaves the rest whole, and no command leaves the network broken. Every road
//! here is generated for these tests.

use super::*;
use fantasymapcraft_base::{Explain, ObjectId, QUANTA_PER_MU, WallClock, io::OwnedDir};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, LayerTarget, Line, Map, ObjectContent, Payload};
use fantasymapcraft_engine::{DurableOptions, ParamType, ToolError};
use fantasymapcraft_format::Stamp;
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_testkit::memfs::MemFs;
use fantasymapcraft_tools::junction::{Find, JoinRoads, MoveJunction};
use std::sync::Arc;

const Q: i64 = QUANTA_PER_MU;

fn registry() -> Registry {
    fantasymapcraft_tools::registry().unwrap()
}

fn ok(s: &mut Session, name: &str, params: Value) -> Value {
    call(&registry(), s, name, params.clone()).unwrap_or_else(|e| panic!("{name} {params}: {}", e.message().english())).value
}

fn refused(s: &mut Session, name: &str, params: Value) -> String {
    let before = hash(s);
    let e = call(&registry(), s, name, params.clone()).err().unwrap_or_else(|| panic!("{name} {params} was not refused"));
    assert_eq!(hash(s), before, "{name} {params} changed the map");
    e.message().english()
}

/// Draws a road along `steps` with `ends`, and returns its id.
fn road(s: &mut Session, steps: Value, ends: Value) -> u64 {
    ok(s, "route.draw", json!({"class":"road","steps":steps,"ends":ends}))["ids"]["object"].as_u64().unwrap()
}

fn oid(raw: u64) -> ObjectId {
    ObjectId::from_raw(raw).unwrap()
}

fn line_in(map: &Map, raw: u64) -> Line {
    match map.object(oid(raw)).map(|o| o.payload()) {
        Some(Payload::Line(l)) => l.clone(),
        other => panic!("{raw} is not a line: {other:?}"),
    }
}

fn line(s: &Session, raw: u64) -> Line {
    line_in(s.map().unwrap(), raw)
}

/// Every junction of the map, by id, with its point.
fn junctions(s: &Session) -> Vec<(u64, GridPoint)> {
    s.map().unwrap().objects().iter().filter_map(|o| if let Payload::Junction(j) = o.payload() { Some((o.id().raw(), j.at)) } else { None }).collect()
}

fn p(x: f64, y: f64) -> GridPoint {
    GridPoint::new((x * Q as f64) as i64, (y * Q as f64) as i64)
}

/// The network invariant holds.
fn whole(s: &Session) {
    s.map().unwrap().check_network().unwrap_or_else(|e| panic!("the network is broken: {}", e.message().english()));
}

/// The junction the step meets, if any.
fn tag(l: &Line, step: usize) -> Option<u64> {
    l.junction_at(step as u32).map(ObjectId::raw)
}

#[test]
fn a_road_drawn_to_end_on_another_joins_it_and_one_past_the_reach_does_not() {
    let mut s = session();
    let main = road(&mut s, json!([[0, 0], [100, 0]]), json!({}));
    // Within the road's own half-width (3.2 map units) a snap with no reach joins it, as a T.
    let t = road(&mut s, json!([[50, 40], [50, 2]]), json!({"last":{"snap":{}}}));
    let (lt, lm) = (line(&s, t), line(&s, main));
    let [(j, at)] = junctions(&s)[..] else { panic!("one junction: {:?}", junctions(&s)) };
    assert_eq!(at, p(50.0, 0.0), "the end joined at its projection onto the road");
    assert_eq!((lt.steps[1], tag(&lt, 1)), (at, Some(j)), "the end moved onto the junction");
    assert_eq!((lm.steps.len(), lm.steps[1], tag(&lm, 1)), (3, at, Some(j)), "the through road gained the junction's step");
    // Past the reach, the end stays where it was drawn, free.
    let free = road(&mut s, json!([[60, 40], [60, 5]]), json!({"last":{"snap":{"reach":2}}}));
    assert_eq!((line(&s, free).steps[1], line(&s, free).junctions.len()), (p(60.0, 5.0), 0));
    assert_eq!(junctions(&s).len(), 1);
    // A larger reach joins it; an explicit road or junction out of reach is refused by name.
    road(&mut s, json!([[70, 40], [70, 5]]), json!({"last":{"snap":{"reach":6}}}));
    assert_eq!(junctions(&s).len(), 2);
    let says = refused(&mut s, "route.draw", json!({"class":"road","steps":[[80,40],[80,5]],"ends":{"last":{"route":{"id":main,"reach":2}}}}));
    assert!(says.contains("within reach"), "{says}");
    let says = refused(&mut s, "route.draw", json!({"class":"road","steps":[[50,40],[52,5]],"ends":{"last":{"junction":{"id":j,"reach":1}}}}));
    assert!(says.contains("past its reach"), "{says}");
    // An existing junction within reach comes before a nearer point of a road.
    road(&mut s, json!([[40, -30], [50.6, -0.1]]), json!({"last":{"snap":{"reach":1}}}));
    assert_eq!(junctions(&s).len(), 2, "it joined the junction, not the road beside it");
    whole(&s);
}

#[test]
fn snapping_picks_the_same_target_whatever_order_the_routes_were_drawn_in() {
    // Within reach of the end: a point inside one road's segment (nearer) and the end step of
    // another (farther); and, nearer still, a road in a hidden layer and a locked one. The end step
    // wins by its kind, drawn in either order.
    let roads = [json!([[-20, 1], [20, 1]]), json!([[1.5, 0], [1.5, -20]]), json!([[-20, 0.3], [20, 0.3]]), json!([[-20, -0.2], [20, -0.2]])];
    let mut found = Vec::new();
    for order in [[0, 1, 2, 3], [3, 2, 1, 0], [1, 3, 0, 2]] {
        let mut s = session();
        let r = registry();
        let hidden = ok(&mut s, "layer.add", json!({"core":"world.places","name":"Hidden"}))["ids"]["layer"].as_u64().unwrap();
        let mut ids = [0u64; 4];
        for &i in &order {
            let mut params = json!({"class":"road","steps":roads[i]});
            if i == 2 {
                params["layer"] = json!(hidden);
            }
            ids[i] = ok(&mut s, "route.draw", params)["ids"]["object"].as_u64().unwrap();
        }
        call(&r, &mut s, "layer.set_visible", json!({"layer":hidden,"on":false})).unwrap();
        let map = s.map().unwrap();
        let mut locked = map.object(oid(ids[3])).unwrap().content().clone();
        locked.locked = true;
        let map = map.with_object(oid(ids[3]), locked, &mut Bookkeeping::default()).unwrap();
        let mut s = Session::with_map(map, None).unwrap();
        let t = road(&mut s, json!([[0, 20], [0, 0]]), json!({"last":{"snap":{"reach":3}}}));
        let joined = line(&s, t).steps[1];
        let which = ids.iter().position(|&i| line(&s, i).junctions.len() == 1).unwrap();
        found.push((which, joined));
        whole(&s);
    }
    assert_eq!(found[0], (1, p(1.5, 0.0)), "the end step of the second road");
    assert!(found.iter().all(|f| *f == found[0]), "{found:?}");
}

#[test]
fn find_returns_what_drawing_there_would_join() {
    let mut s = session();
    // This reach fixture is specified on the legacy control polygon.
    let a = ok(&mut s, "route.draw", json!({"class":"road","curve":"straight","steps":[[0,0],[40,0],[40,40]]}))["ids"]["object"].as_u64().unwrap();
    road(&mut s, json!([[20, 30], [20, 0.2]]), json!({"last":{"route":{"id":a}}}));
    ok(&mut s, "route.draw", json!({"class":"trail","steps":[[-10, 10], [10, 10], [30, 25]]}));
    let mut probes = 0;
    for (x, y) in [(20.0, 1.0), (40.0, 41.0), (0.5, 0.5), (10.0, 10.4), (30.0, 24.0), (25.0, 5.0), (39.0, 20.0), (-10.0, 9.0), (100.0, 100.0)] {
        for reach in [0.5, 2.0, 6.0] {
            let hit = ok(&mut s, "junction.find", json!({"at":[x, y],"reach":reach}))["found"].clone();
            let mut drawn = s.clone();
            let before = junctions(&drawn).len();
            let t = road(&mut drawn, json!([[x + 200.0, y + 200.0], [x, y]]), json!({"last":{"snap":{"reach":reach}}}));
            let l = line(&drawn, t);
            match hit["kind"].as_str() {
                None => assert!(l.junctions.is_empty() && l.steps[1] == p(x, y), "({x}, {y}) {reach}: found nothing, but drawing joined"),
                Some(kind) => {
                    probes += 1;
                    let at =
                        GridPoint::from_mu(fantasymapcraft_base::Mu(hit["at"][0].as_f64().unwrap()), fantasymapcraft_base::Mu(hit["at"][1].as_f64().unwrap()))
                            .unwrap();
                    assert_eq!(l.steps[1], at, "({x}, {y}) {reach}: the end went elsewhere than found");
                    let j = tag(&l, 1).unwrap();
                    match kind {
                        "junction" => assert_eq!(Some(j), hit["junction"].as_u64(), "({x}, {y})"),
                        "step" => assert_eq!(tag(&line(&drawn, hit["route"].as_u64().unwrap()), hit["step"].as_u64().unwrap() as usize), Some(j)),
                        _ => assert_eq!(tag(&line(&drawn, hit["route"].as_u64().unwrap()), hit["segment"].as_u64().unwrap() as usize + 1), Some(j)),
                    }
                    assert_eq!(junctions(&drawn).len(), before + usize::from(kind != "junction"));
                }
            }
        }
    }
    assert!(probes > 10, "the probes found little: {probes}");
}

/// A route as `lines` draws it, with the budget the commands build with.
fn drawn_route(l: &Line) -> fantasymapcraft_lines::Route {
    let fantasymapcraft_doc::LineShape::Route { style, .. } = &l.shape else { panic!("not a route") };
    let style = fantasymapcraft_derive::build::route_style(style);
    fantasymapcraft_lines::route(&l.steps, &style, &Default::default(), &fantasymapcraft_tools::line::budget()).unwrap()
}

#[test]
fn a_t_join_adds_one_step_and_changes_only_that_segments_dashes() {
    let mut s = session();
    let trail =
        ok(&mut s, "route.draw", json!({"class":"trail","curve":"straight","steps":[[0, 0], [30, 0], [60, 20], [90, 20]]}))["ids"]["object"].as_u64().unwrap();
    let before = line(&s, trail);
    road(&mut s, json!([[45, 40], [45, 11]]), json!({"last":{"route":{"id":trail,"reach":2}}}));
    let after = line(&s, trail);
    assert_eq!(after.steps.len(), before.steps.len() + 1, "one step");
    let added = after.steps.iter().position(|q| !before.steps.contains(q)).unwrap();
    assert_eq!(added, 2, "into the segment the end met");
    assert_eq!([&after.steps[..2], &after.steps[3..]].concat(), before.steps, "every other step kept");
    // The new step lies on the old segment, up to the grid's rounding.
    let (a, b, n) = (before.steps[1], before.steps[2], after.steps[2]);
    let cross = (i128::from(b.x - a.x) * i128::from(n.y - a.y) - i128::from(b.y - a.y) * i128::from(n.x - a.x)).abs() as f64;
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let length = (dx * dx + dy * dy).sqrt();
    assert!(cross / length <= 1.0, "off its segment");
    // Only that segment's dashes are laid again.
    let (old, new) = (drawn_route(&before), drawn_route(&after));
    let key = |d: &fantasymapcraft_lines::Dash, shift: bool| (if shift && d.segment > 1 { d.segment - 1 } else { d.segment }, d.from, d.to);
    let kept = |r: &fantasymapcraft_lines::Route, shift: bool| -> Vec<_> {
        r.dashes.iter().filter(|d| if shift { !(1..=2).contains(&d.segment) } else { d.segment != 1 }).map(|d| key(d, shift)).collect()
    };
    assert_eq!(kept(&old, false), kept(&new, true), "a dash of another segment changed");
    assert_ne!(old.dashes.iter().filter(|d| d.segment == 1).count(), 0);
    whole(&s);
}

#[test]
fn moving_a_junction_moves_every_step_that_meets_there_in_every_layer_and_no_other() {
    let mut s = session();
    let other = ok(&mut s, "layer.add", json!({"core":"world.places","name":"Lanes"}))["ids"]["layer"].as_u64().unwrap();
    let main = road(&mut s, json!([[0, 0], [50, 0], [100, 0]]), json!({}));
    let t = road(&mut s, json!([[50, 40], [50, 0.3]]), json!({"last":{"snap":{}}}));
    let [(j, _)] = junctions(&s)[..] else { panic!() };
    let lane =
        ok(&mut s, "route.draw", json!({"class":"trail","steps":[[50, -40], [50, -0.2]],"layer":other,"ends":{"last":{"junction":{"id":j}}}}))["ids"]["object"]
            .as_u64()
            .unwrap();
    let apart = road(&mut s, json!([[0, 30], [100, 30]]), json!({}));
    let lines_before: Vec<Line> = [main, t, lane, apart].iter().map(|&r| line(&s, r)).collect();
    let before = hash(&s);
    let moved = ok(&mut s, "junction.move", json!({"id":j,"at":[52, 3]}));
    let to = p(52.0, 3.0);
    assert_eq!(junctions(&s), vec![(j, to)]);
    let mut routes: Vec<u64> = moved["routes"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
    routes.sort_unstable();
    assert_eq!(routes, vec![main, t, lane]);
    for (&r, was) in [main, t, lane, apart].iter().zip(&lines_before) {
        let now = line(&s, r);
        for (i, (a, b)) in was.steps.iter().zip(&now.steps).enumerate() {
            if tag(was, i) == Some(j) {
                assert_eq!(*b, to, "road {r} step {i} stayed behind");
            } else {
                assert_eq!(a, b, "road {r} step {i} moved but does not meet the junction");
            }
        }
        assert_eq!(was.junctions, now.junctions);
    }
    whole(&s);
    ok(&mut s, "history.undo", json!({}));
    assert_eq!(hash(&s), before, "one undo step");
}

#[test]
fn detaching_and_step_edits_keep_every_other_tag_on_its_step() {
    let mut s = session();
    let main = road(&mut s, json!([[0, 0], [20, 0], [40, 0], [60, 0], [80, 0]]), json!({}));
    let a = road(&mut s, json!([[20, 30], [20, 0.2]]), json!({"last":{"snap":{}}}));
    let b = road(&mut s, json!([[60, 30], [60, 0.2]]), json!({"last":{"snap":{}}}));
    let c = road(&mut s, json!([[60, -30], [60, -0.2]]), json!({"last":{"snap":{}}}));
    let [(ja, pa), (jb, pb)] = junctions(&s)[..] else { panic!("{:?}", junctions(&s)) };
    let at = |l: &Line, j: u64| l.junctions.iter().find(|t| t.node.raw() == j).map(|t| l.steps[t.step as usize]);
    // Inserting and deleting other steps keeps each junction on its step.
    ok(&mut s, "route.edit", json!({"id":main,"steps":[{"insert":{"at":0,"x":-20,"y":0}},{"delete":{"index":3}},{"insert":{"at":4,"x":70,"y":1}}]}));
    let l = line(&s, main);
    assert_eq!((at(&l, ja), at(&l, jb)), (Some(pa), Some(pb)), "{l:?}");
    whole(&s);
    // Moving a step that meets a junction detaches it: one left with two steps (b, c) stays, one
    // left with one step goes and its last tag is dropped, and no step of another road moves.
    let a_steps = line(&s, a).steps;
    let ia = l.junctions.iter().find(|t| t.node.raw() == ja).unwrap().step;
    ok(&mut s, "route.edit", json!({"id":main,"steps":[{"move":{"index":ia,"x":20,"y":2}}]}));
    assert_eq!(junctions(&s).iter().map(|j| j.0).collect::<Vec<_>>(), vec![jb], "the junction left with one step went");
    assert_eq!((line(&s, a).steps, line(&s, a).junctions.len()), (a_steps, 0));
    let ib = line(&s, main).junctions[0].step;
    ok(&mut s, "route.edit", json!({"id":main,"steps":[{"move":{"index":ib,"x":61,"y":0}}]}));
    assert_eq!(junctions(&s).len(), 1, "b and c still meet there");
    assert!(line(&s, main).junctions.is_empty());
    // Setting an end free detaches it too.
    ok(&mut s, "route.edit", json!({"id":c,"ends":{"last":"free"}}));
    assert!(junctions(&s).is_empty() && line(&s, b).junctions.is_empty() && line(&s, c).junctions.is_empty());
    // An end given a target again joins it again.
    ok(&mut s, "route.edit", json!({"id":c,"ends":{"last":{"route":{"id":b,"reach":1}}}}));
    assert_eq!(junctions(&s).len(), 1);
    whole(&s);
}

#[test]
fn deleting_a_road_keeps_the_rest_of_the_network_and_moves_no_step() {
    let mut s = session();
    let main = road(&mut s, json!([[0, 0], [100, 0]]), json!({}));
    let north = road(&mut s, json!([[50, 40], [50, 0.2]]), json!({"last":{"snap":{}}}));
    let [(j, _)] = junctions(&s)[..] else { panic!() };
    let south = road(&mut s, json!([[50, -40], [50, -0.2]]), json!({"last":{"junction":{"id":j}}}));
    let steps = |s: &Session| [main, north, south].map(|r| s.map().unwrap().object(oid(r)).map(|_| line(s, r).steps));
    let before = steps(&s);
    // Three roads meet: deleting one leaves two, and the junction stays.
    ok(&mut s, "object.delete", json!({"ids":[south]}));
    assert_eq!(junctions(&s).len(), 1, "a junction left with two roads stays");
    assert_eq!(&steps(&s)[..2], &before[..2], "no step moved");
    whole(&s);
    // Deleting the next leaves one: the junction goes and the last tag is dropped, in place.
    ok(&mut s, "object.delete", json!({"ids":[north]}));
    assert!(junctions(&s).is_empty() && line(&s, main).junctions.is_empty());
    assert_eq!(steps(&s)[0], before[0]);
    whole(&s);
    // Deleting a junction, or dissolving it, drops every tag to it on the same terms.
    for command in ["object.delete", "junction.dissolve"] {
        let mut s = s.clone();
        let t = road(&mut s, json!([[30, 40], [30, 0.2]]), json!({"last":{"snap":{}}}));
        let [(j, _)] = junctions(&s)[..] else { panic!() };
        let main_steps = line(&s, main).steps;
        let params = if command == "object.delete" { json!({"ids":[j]}) } else { json!({"id":j}) };
        ok(&mut s, command, params);
        assert!(junctions(&s).is_empty() && line(&s, main).junctions.is_empty() && line(&s, t).junctions.is_empty(), "{command}");
        assert_eq!(line(&s, main).steps, main_steps, "{command} moved a step");
        whole(&s);
    }
}

/// A small deterministic stream (SplitMix64) for the sweep.
struct Stream(u64);

impl Stream {
    fn word(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.word() % n.max(1) as u64) as usize
    }
    /// A coordinate on a coarse grid, so roads meet, cross and land on each other's steps.
    fn coord(&mut self) -> f64 {
        (self.below(9) as f64) * 10.0 + if self.below(3) == 0 { 0.4 } else { 0.0 }
    }
}

/// Whether `p` lies within `reach` map units of the polyline through `steps`.
fn near(p: GridPoint, steps: &[GridPoint], reach: f64) -> bool {
    let mu = |q: GridPoint| (q.x as f64 / Q as f64, q.y as f64 / Q as f64);
    let (px, py) = mu(p);
    steps.windows(2).any(|w| {
        let ((ax, ay), (bx, by)) = (mu(w[0]), mu(w[1]));
        let (dx, dy) = (bx - ax, by - ay);
        let len = dx * dx + dy * dy;
        let t = if len > 0.0 { (((px - ax) * dx + (py - ay) * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
        let (ex, ey) = (px - ax - t * dx, py - ay - t * dy);
        ex * ex + ey * ey <= reach * reach
    })
}

#[test]
fn no_command_leaves_a_dangling_reference_or_a_single_step_junction() {
    sweep(0x5ca1_ab1e);
}

/// The random sweep of road edits from `seed`: no step breaks the network invariant N, a refused
/// step changes nothing, and every kind of edit succeeds at least once.
fn sweep(seed: u64) {
    let r = registry();
    let mut s = session();
    let mut rng = Stream(seed);
    let (mut ran, mut failed) = (0, 0);
    let mut done: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    let mut undone = false;
    let mut moved_joined = false;
    for step in 0..400 {
        let map = s.map().unwrap().clone();
        let roads: Vec<u64> = map.objects().iter().filter(|o| matches!(o.payload(), Payload::Line(_))).map(|o| o.id().raw()).collect();
        let joints: Vec<u64> = junctions(&s).iter().map(|j| j.0).collect();
        let pick = |rng: &mut Stream, v: &[u64]| v.get(rng.below(v.len())).copied().unwrap_or(1);
        let end = |rng: &mut Stream| match rng.below(5) {
            0 => json!({"snap":{"reach":rng.below(8) as f64}}),
            1 => json!({"route":{"id":pick(rng, &roads),"reach":rng.below(12) as f64}}),
            2 => json!({"junction":{"id":pick(rng, &joints),"reach":rng.below(12) as f64}}),
            3 => json!("free"),
            _ => json!({"snap":{}}),
        };
        // Half the time a successful undo is redone at once, so redo has something to do.
        let (name, params) = if undone && rng.below(2) == 0 {
            ("history.redo", json!({}))
        } else {
            match rng.below(12) {
                0..=2 => {
                    let n = 2 + rng.below(3);
                    let steps: Vec<Value> = (0..n).map(|_| json!([rng.coord(), rng.coord()])).collect();
                    ("route.draw", json!({"class":"road","steps":steps,"ends":{"first":end(&mut rng),"last":end(&mut rng)}}))
                }
                3 => {
                    let id = pick(&mut rng, &roads);
                    let len = map.object(oid(id)).map_or(2, |_| line_in(&map, id).steps.len());
                    let edit = match rng.below(3) {
                        0 => json!({"move":{"index":rng.below(len),"x":rng.coord(),"y":rng.coord()}}),
                        1 => json!({"insert":{"at":rng.below(len + 1),"x":rng.coord(),"y":rng.coord()}}),
                        _ => json!({"delete":{"index":rng.below(len)}}),
                    };
                    ("route.edit", json!({"id":id,"steps":[edit]}))
                }
                4 => ("route.edit", json!({"id":pick(&mut rng, &roads),"ends":{"last":end(&mut rng)}})),
                5 => ("junction.move", json!({"id":pick(&mut rng, &joints),"at":[rng.coord(), rng.coord()]})),
                6 => {
                    // Two different roads, joined mostly at a step of one that the other passes within
                    // reach of, so a join is often possible; else at a random point.
                    let a = pick(&mut rng, &roads);
                    let others: Vec<u64> = roads.iter().copied().filter(|&r| r != a).collect();
                    let b = pick(&mut rng, &others);
                    let steps = |id: u64| map.object(oid(id)).map_or_else(Vec::new, |_| line_in(&map, id).steps);
                    let (sa, sb) = (steps(a), steps(b));
                    let meets: Vec<GridPoint> = sb.iter().filter(|&&p| near(p, &sa, 4.0)).chain(sa.iter().filter(|&&p| near(p, &sb, 4.0))).copied().collect();
                    let at = if meets.is_empty() || rng.below(4) == 0 {
                        [rng.coord(), rng.coord()]
                    } else {
                        let p = meets[rng.below(meets.len())];
                        [p.x as f64 / Q as f64, p.y as f64 / Q as f64]
                    };
                    ("junction.join", json!({"routes":[a, b],"at":at,"reach":5}))
                }
                7 => {
                    let of = if rng.below(2) == 0 { &roads } else { &joints };
                    ("object.delete", json!({"ids":[pick(&mut rng, of)]}))
                }
                8 => ("junction.dissolve", json!({"id":pick(&mut rng, &joints)})),
                // A copy of a road, moved along the coarse grid, joins nothing; a junction's is refused (R5 V2a).
                9 => {
                    let of = if rng.below(4) == 0 { &joints } else { &roads };
                    ("object.duplicate", json!({"ids":[pick(&mut rng, of)],"offset":[rng.below(9) as f64 * 10.0 - 40.0, rng.below(9) as f64 * 10.0 - 40.0]}))
                }
                10 => ("object.move", json!({"ids":roads,"offset":[1,2]})),
                _ => (if rng.below(2) == 0 { "history.undo" } else { "history.redo" }, json!({})),
            }
        };
        let before = hash(&s);
        match call(&r, &mut s, name, params.clone()) {
            Ok(_) => {
                if name == "object.move" {
                    for object in map.objects().iter() {
                        if let Payload::Line(was) = object.payload() {
                            let now = line(&s, object.id().raw());
                            assert_eq!(now.steps.len(), was.steps.len());
                            for (a, b) in was.steps.iter().zip(&now.steps) {
                                assert_eq!(*b, GridPoint::new(a.x + Q, a.y + 2 * Q), "step {step}: a road must travel with the network");
                            }
                            moved_joined |= !was.junctions.is_empty();
                        }
                    }
                }
                ran += 1;
                *done.entry(name).or_default() += 1;
                undone = name == "history.undo";
            }
            Err(_) => {
                undone = false;
                failed += 1;
                assert_eq!(hash(&s), before, "step {step}: {name} {params} was refused but changed the map");
            }
        }
        if let Err(e) = s.map().unwrap().check_network() {
            panic!("step {step}: {name} {params} broke the network: {}", e.message().english());
        }
    }
    let joined = s.map().unwrap().objects().iter().filter(|o| matches!(o.payload(), Payload::Line(l) if !l.junctions.is_empty())).count();
    assert!(ran > 150 && failed > 20 && joined > 2, "seed {seed:#x}: the sweep did too little: {ran} ran, {failed} refused, {joined} joined roads");
    assert!(moved_joined, "the sweep must move joined roads");
    assert!(done.contains_key("object.move"), "the sweep must successfully move a network: {done:?}");
    assert_eq!(done.len(), 10, "seed {seed:#x}: every kind of edit succeeded at least once: {done:?}");
}

/// `map` with object `raw` locked.
fn lock(map: &Map, raw: u64) -> Map {
    let mut c: ObjectContent = map.object(oid(raw)).unwrap().content().clone();
    c.locked = true;
    map.with_object(oid(raw), c, &mut Bookkeeping::default()).unwrap()
}

#[test]
fn a_clean_up_that_needs_a_locked_object_refuses_the_whole_command() {
    let mut s = session();
    let lanes = ok(&mut s, "layer.add", json!({"core":"world.places","name":"Lanes"}))["ids"]["layer"].as_u64().unwrap();
    let main = road(&mut s, json!([[0, 0], [100, 0]]), json!({}));
    let lane = ok(&mut s, "route.draw", json!({"class":"road","steps":[[50, 40], [50, 0.2]],"layer":lanes,"ends":{"last":{"snap":{}}}}))["ids"]["object"]
        .as_u64()
        .unwrap();
    let [(j, _)] = junctions(&s)[..] else { panic!() };
    let map = s.map().unwrap().clone();
    let locked_main = lock(&map, main);
    let locked_junction = lock(&map, j);
    let locked_layer = map.with_locked(LayerTarget::Node(map.layer(CoreKind::WorldPlaces).unwrap().insert_into), true).unwrap();
    for (what, map, commands) in [
        (
            "the other road",
            &locked_main,
            vec![
                ("object.delete", json!({"ids":[lane]})),
                ("junction.dissolve", json!({"id":j})),
                ("junction.move", json!({"id":j,"at":[52, 2]})),
                ("route.edit", json!({"id":lane,"ends":{"last":"free"}})),
            ],
        ),
        (
            "the junction",
            &locked_junction,
            vec![("object.delete", json!({"ids":[lane]})), ("route.edit", json!({"id":lane,"steps":[{"move":{"index":1,"x":50,"y":3}}]}))],
        ),
        ("the junction's layer", &locked_layer, vec![("object.delete", json!({"ids":[lane]})), ("junction.move", json!({"id":j,"at":[52, 2]}))]),
    ] {
        for caller in [Caller::Ui, Caller::Cli, Caller::Mcp, Caller::Agent] {
            for (name, params) in &commands {
                let mut s = Session::with_map(map.clone(), None).unwrap();
                let before = hash(&s);
                let e = registry().invoke(&mut s, name, params.clone(), &Authority::without_files(caller), &CancelToken::new(), &NoProgress).unwrap_err();
                assert!(e.message().english().contains("locked"), "{name} with {what} locked: {}", e.message().english());
                assert_eq!(hash(&s), before, "{name} with {what} locked changed the map");
            }
        }
    }
    // Joining an existing junction edits no other object: locked members do not stop it.
    let mut s = Session::with_map(lock(&locked_main, lane), None).unwrap();
    road(&mut s, json!([[50, -40], [50, -0.2]]), json!({"last":{"junction":{"id":j}}}));
    whole(&s);
}

#[test]
fn a_move_or_join_whose_result_fails_the_route_checks_changes_nothing() {
    let mut s = session();
    let main = road(&mut s, json!([[0, 0], [50, 0], [100, 0]]), json!({}));
    let t = road(&mut s, json!([[50, 40], [50, 30], [50, 0.2]]), json!({"last":{"snap":{}}}));
    let [(j, _)] = junctions(&s)[..] else { panic!() };
    // Onto a member's next step: two steps on one point.
    let says = refused(&mut s, "junction.move", json!({"id":j,"at":[50, 30]}));
    assert!(says.contains("same point"), "{says}");
    // So far back along a member that it turns straight back on itself.
    let says = refused(&mut s, "junction.move", json!({"id":j,"at":[50, 60]}));
    assert!(says.contains("straight back"), "{says}");
    // An end joined onto its own next step.
    let says = refused(&mut s, "route.draw", json!({"class":"road","steps":[[50, 0], [50, 0.5]],"ends":{"last":{"junction":{"id":j}}}}));
    assert!(says.contains("next step") || says.contains("same point"), "{says}");
    // Two roads that do not meet near the point.
    let apart = road(&mut s, json!([[0, 50], [100, 50]]), json!({}));
    let says = refused(&mut s, "junction.join", json!({"routes":[main, apart],"at":[50, 25],"reach":5}));
    assert!(says.contains("do not cross"), "{says}");
    // Roads already joined there.
    let says = refused(&mut s, "junction.join", json!({"routes":[main, t],"at":[50, 0],"reach":1}));
    assert!(says.contains("already meet"), "{says}");
    whole(&s);
}

/// Two long roads with every step in reach of the point are too much to pair: the join is refused
/// with what to do about it, and done within a smaller reach.
#[test]
fn a_join_too_crowded_to_search_is_refused_with_what_helps() {
    let mut s = session();
    // Back and forth over a square: one road along its rows, the other up and down between.
    let rows = |i: u32| (if (i / 64).is_multiple_of(2) { i % 64 } else { 63 - i % 64 }, i / 64);
    let a = road(&mut s, json!((0..4095).map(rows).map(|(x, y)| [x, y]).collect::<Vec<_>>()), json!({}));
    let b = road(&mut s, json!((0..4095).map(rows).map(|(x, y)| [f64::from(y) + 0.5, f64::from(x) + 0.5]).collect::<Vec<_>>()), json!({}));
    let says = refused(&mut s, "junction.join", json!({"routes":[a, b],"at":[10.5, 10],"reach":100}));
    assert!(says.contains("smaller reach") && !says.contains("name the road"), "{says}");
    call(&registry(), &mut s, "junction.join", json!({"routes":[a, b],"at":[10.5, 10],"reach":1})).unwrap();
    whole(&s);
}

#[derive(Debug)]
struct Clock;
impl WallClock for Clock {
    fn unix_ms(&self) -> i64 {
        0
    }
}

#[test]
fn network_edits_undo_redo_and_replay_from_the_journal_to_the_same_hash() {
    let fs = MemFs::new();
    let options = || DurableOptions::new(Stamp::new("tools-test", 0, 0).unwrap(), Arc::new(Clock));
    let folder = || OwnedDir::new(Box::new(fs.dir("recovery")));
    let mut s = session();
    s.attach(folder(), options()).unwrap();
    let start = hash(&s);
    let main = road(&mut s, json!([[0, 0], [100, 0]]), json!({}));
    let cross = road(&mut s, json!([[30, -40], [30, 40]]), json!({}));
    let t = road(&mut s, json!([[60, 40], [60, 0.3]]), json!({"last":{"snap":{}}}));
    let [(j, _)] = junctions(&s)[..] else { panic!() };
    let commands = [
        ("route.draw", json!({"class":"trail","steps":[[60, -40], [60, -0.3]],"ends":{"last":{"junction":{"id":j}}}})),
        ("junction.join", json!({"routes":[main, cross],"at":[30.2, 0.1],"reach":1})),
        ("junction.move", json!({"id":j,"at":[62, 1]})),
        ("route.edit", json!({"id":t,"ends":{"last":"free"}})),
        ("object.delete", json!({"ids":[cross]})),
    ];
    let mut hashes = vec![hash(&s)];
    for (name, params) in &commands {
        ok(&mut s, name, params.clone());
        whole(&s);
        hashes.push(hash(&s));
    }
    assert!(hashes.windows(2).all(|w| w[0] != w[1]), "every command changed the map");
    // Every step undoes to the hash before it and redoes to the one after.
    for i in (0..commands.len()).rev() {
        ok(&mut s, "history.undo", json!({}));
        assert_eq!(hash(&s), hashes[i], "undo of {}", commands[i].0);
        whole(&s);
    }
    for (i, h) in hashes.iter().enumerate().skip(1) {
        ok(&mut s, "history.redo", json!({}));
        assert_eq!(&hash(&s), h, "redo of {}", commands[i - 1].0);
    }
    let end = hash(&s);
    drop(s);
    fs.reboot();
    let (recovered, _) = Session::recover(folder(), None, options()).unwrap();
    assert_eq!(hash(&recovered), end, "the journal replays to the same map");
    whole(&recovered);
    assert_ne!(end, start);
}

/// A swap is for symbols alone. A road joined to another is turned and moved with it or not at all, about one point.
#[test]
fn a_swap_refuses_routes_and_a_transform_one_joined_to_another() {
    let mut s = symbol_session();
    let main = road(&mut s, json!([[0, 0], [100, 0]]), json!({}));
    let branch = road(&mut s, json!([[50, 40], [50, 0.2]]), json!({"last":{"snap":{}}}));
    let [(j, _)] = junctions(&s)[..] else { panic!() };
    let start = hash(&s);
    for id in [main, j] {
        assert!(refused(&mut s, "symbol.swap", json!({"ids":[id],"item":"mountain-b"})).contains("not a placed symbol"));
        assert!(refused(&mut s, "object.transform", json!({"ids":[id],"move_by":[1, 1]})).contains("joined"));
    }
    assert!(refused(&mut s, "object.transform", json!({"ids":[main, branch],"rotate_by":90})).contains("`about`"));
    assert_eq!(hash(&s), start);
    ok(&mut s, "object.transform", json!({"ids":[main, branch],"rotate_by":90,"about":[0, 0]}));
    whole(&s);
    let [(same, at)] = junctions(&s)[..] else { panic!() };
    assert!(same == j && at == fantasymapcraft_geom::GridPoint::new(0, 50 * fantasymapcraft_base::QUANTA_PER_MU), "{at:?}");
}

#[test]
fn hostile_junction_values_are_refused_before_any_work() {
    let mut s = session();
    let main = road(&mut s, json!([[0, 0], [100, 0]]), json!({}));
    road(&mut s, json!([[50, 40], [50, 0.2]]), json!({"last":{"snap":{}}}));
    let [(j, _)] = junctions(&s)[..] else { panic!() };
    let river = ok(&mut s, "river.draw", json!({"steps":[[0, 20], [100, 20]]}))["ids"]["object"].as_u64().unwrap();
    // Refused by the parameter checks, before `run`.
    for (name, params) in [
        ("junction.move", json!({"id":0,"at":[1, 1]})),
        ("junction.move", json!({"id":j,"at":[1e300, 1]})),
        ("junction.join", json!({"routes":[main, main],"at":[1, 1]})),
        ("junction.join", json!({"routes":[main, 0],"at":[1, 1]})),
        ("junction.join", json!({"routes":[main, j],"at":[1, 1],"reach":-1})),
        ("junction.join", json!({"routes":[main, j],"at":[1, 1],"reach":1001})),
        ("junction.dissolve", json!({"id":0})),
        ("junction.find", json!({"at":[1, 1],"reach":1e300})),
        ("junction.find", json!({"at":[1, 1],"end":"last"})),
        ("route.draw", json!({"class":"road","steps":[[0, 5], [9, 9]],"ends":{"last":{"snap":{"reach":-0.5}}}})),
        ("route.draw", json!({"class":"road","steps":[[0, 5], [9, 9]],"ends":{"last":{"junction":{"id":0}}}})),
        ("route.edit", json!({"id":main,"ends":{"first":{"route":{"id":j,"reach":5000}}}})),
    ] {
        let e = call(&registry(), &mut s, name, params.clone()).unwrap_err();
        assert!(matches!(e.error, ToolError::BadParams { .. }), "{name} {params} was not refused by its checks: {e:?}");
    }
    // Values JSON cannot carry are refused by the same checks.
    assert!(MoveJunction { id: j, at: [f64::NAN, 0.0] }.check().is_err());
    assert!(JoinRoads { routes: [main, j], at: [0.0, 0.0], reach: Some(f64::INFINITY) }.check().is_err());
    assert!(Find { at: [0.0, 0.0], reach: Some(f64::NAN), route: None, end: None }.check().is_err());
    // Refused by `run`, by name, before anything is staged: the wrong kinds, a river's end.
    for (name, params, says) in [
        ("junction.move", json!({"id":main,"at":[1, 1]}), "not a road junction"),
        ("junction.dissolve", json!({"id":river}), "not a road junction"),
        ("junction.join", json!({"routes":[main, river],"at":[1, 1]}), "not a road"),
        ("route.draw", json!({"class":"road","steps":[[0, 5], [9, 9]],"ends":{"last":{"junction":{"id":main}}}}), "not a road junction"),
        ("route.draw", json!({"class":"road","steps":[[0, 5], [9, 9]],"ends":{"last":{"route":{"id":river}}}}), "not a road"),
        ("route.edit", json!({"id":main,"ends":{"first":{"route":{"id":main}}}}), "itself"),
        ("river.edit", json!({"id":river,"ends":{"first":{"route":{"id":main}}}}), "river"),
        ("route.draw", json!({"class":"road","steps":[[0, 5], [9, 9]],"core":"world.water","ends":{"last":{"snap":{}}}}), "road layer"),
    ] {
        let message = refused(&mut s, name, params.clone());
        assert!(message.contains(says), "{name} {params}: {message}");
    }
}

/// A road and the same road drawn the other way give the same snap point, also where the exact
/// projection lies half a quantum off the grid (#186 review: the absolute point is rounded once).
#[test]
fn a_road_drawn_either_way_gives_the_same_snap_point() {
    let mu = |q: i64| q as f64 / Q as f64;
    // The end's foot on the road is (2.5, 1.5) quanta: (2, 2), half to even.
    let (a, b, end) = ([mu(-2999), mu(-3000)], [mu(3001), mu(3000)], [mu(1), mu(3)]);
    let mut points = Vec::new();
    for steps in [json!([a, b]), json!([b, a])] {
        let mut s = session();
        road(&mut s, steps, json!({}));
        road(&mut s, json!([[mu(1), 40.0], end]), json!({"last":{"snap":{}}}));
        points.extend(junctions(&s).into_iter().map(|(_, at)| at));
    }
    assert_eq!(points, vec![GridPoint::new(2, 2); 2]);
}

/// `junction.join` counts the arms it adds (#186 review): none for a road already there, one for
/// a road's end, two for an interior step or a step put into a segment. At one arm short of the
/// cap an end may join and an interior step is refused by name.
#[test]
fn a_join_at_one_arm_short_of_the_cap_takes_an_end_but_not_a_road_through() {
    use fantasymapcraft_doc::junction::MAX_ARMS;
    let mut s = session();
    let main = road(&mut s, json!([[-50, 0], [50, 0]]), json!({}));
    road(&mut s, json!([[0, 40], [0, 0.2]]), json!({"last":{"snap":{}}}));
    let [(j, _)] = junctions(&s)[..] else { panic!() };
    let arms = |s: &Session| -> u64 {
        let map = s.map().unwrap();
        map.objects()
            .iter()
            .filter_map(|o| if let Payload::Line(l) = o.payload() { Some(l) } else { None })
            .flat_map(|l| l.junctions.iter().filter(|t| t.node.raw() == j).map(|t| fantasymapcraft_doc::junction::arms(t.step, l.steps.len())))
            .sum()
    };
    // Roads through the junction, each two arms, up to one short of the cap.
    let mut k = 1;
    while arms(&s) + 2 < MAX_ARMS {
        let through = road(&mut s, json!([[-50, -k], [50, k]]), json!({}));
        ok(&mut s, "junction.join", json!({"routes":[main, through],"at":[0, 0]}));
        k += 1;
    }
    assert_eq!(arms(&s), MAX_ARMS - 1);
    // A road through the point is refused, naming the cap; a road ending there joins.
    let across = road(&mut s, json!([[-30, 30], [0, 0], [30, 30]]), json!({}));
    let says = refused(&mut s, "junction.join", json!({"routes":[across, main],"at":[0, 0]}));
    assert!(says.contains("arms"), "{says}");
    let end = road(&mut s, json!([[30, 30], [0, 0]]), json!({}));
    ok(&mut s, "junction.join", json!({"routes":[end, main],"at":[0, 0]}));
    assert_eq!(arms(&s), MAX_ARMS);
    whole(&s);
}

#[test]
fn moving_all_joined_roads_carries_the_junction_and_a_partial_move_is_refused() {
    let mut s = session();
    let main = road(&mut s, json!([[0, 0], [100, 0]]), json!({}));
    let branch = road(&mut s, json!([[50, 40], [50, 0]]), json!({"last":{"snap":{}}}));
    let [(junction, at)] = junctions(&s)[..] else { panic!("one junction") };
    let before = hash(&s);
    let refusal = refused(&mut s, "object.move", json!({"ids":[main],"offset":[5,7]}));
    assert!(refusal.contains(&junction.to_string()) && refusal.contains("move a point"), "{refusal}");
    ok(&mut s, "object.move", json!({"ids":[main,branch],"offset":[5,7]}));
    whole(&s);
    let moved = junctions(&s)[0].1;
    assert!(moved.x > at.x && moved.y > at.y);
    assert_eq!(line(&s, main).steps[1], moved);
    assert_eq!(line(&s, branch).steps[1], moved);
    ok(&mut s, "history.undo", json!({}));
    assert_eq!(hash(&s), before);
}

#[test]
fn a_smooth_route_joins_the_drawn_curve_and_ends_exactly_at_its_junction() {
    let mut s = session();
    let main = road(&mut s, json!([[-80, 0], [0, 60], [80, 0]]), json!({}));
    let l = line(&s, main);
    let spans = fantasymapcraft_derive::build::route_spans(&l, &s.map().unwrap().meta().limits, &fantasymapcraft_tools::line::budget()).unwrap();
    let span = &spans[0];
    assert!(span.len() > 2, "the join probe must be on the derived curve");
    let at = span[span.len() / 2];
    let xy = [at.x as f64 / Q as f64, at.y as f64 / Q as f64];
    let branch = road(&mut s, json!([[xy[0] - 30.0, xy[1] + 50.0], [xy[0] - 10.0, xy[1] + 25.0], xy]), json!({"last":{"route":{"id":main,"reach":0.01}}}));
    let [(jid, junction_at)] = junctions(&s)[..] else { panic!("no junction on curve") };
    let branch_line = line(&s, branch);
    let spans = fantasymapcraft_derive::build::route_spans(&branch_line, &s.map().unwrap().meta().limits, &fantasymapcraft_tools::line::budget()).unwrap();
    assert_eq!(spans.last().unwrap().last(), Some(&junction_at));
    assert!(branch_line.junctions.iter().any(|j| j.node.raw() == jid));
    assert!(line(&s, main).steps.contains(&junction_at));
    whole(&s);
}

mod durability {
    use super::*;

    #[test]
    fn a_curve_edit_survives_journal_replay() {
        let fs = MemFs::new();
        let options = || DurableOptions::new(Stamp::new("tools-test", 0, 0).unwrap(), Arc::new(Clock));
        let folder = || OwnedDir::new(Box::new(fs.dir("curve-recovery")));
        let mut s = session();
        s.attach(folder(), options()).unwrap();
        let id = road(&mut s, json!([[-80, 0], [0, 60], [80, 0]]), json!({}));
        ok(&mut s, "route.edit", json!({"id": id,"curve":"straight"}));
        let expected = hash(&s);
        drop(s);
        fs.reboot();
        let (recovered, _) = Session::recover(folder(), None, options()).unwrap();
        assert_eq!(hash(&recovered), expected);
        assert!(matches!(line(&recovered, id).shape, fantasymapcraft_doc::LineShape::Route { curve: Some(fantasymapcraft_doc::RouteCurve::Straight), .. }));
    }
}
