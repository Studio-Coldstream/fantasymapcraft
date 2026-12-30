//! `export.vtt` (R7 B9, HP-10 tests 5 and 6): the file read back by a reader of our own, written from the format's public
//! description, whose walls lie on the picture's and whose doors stand in its gaps; what the format cannot say, and
//! wall ends light goes round, are said, by the preview as by the export.

use super::*;
use crate::battle::{Exports, pixels_of};
use crate::rooms::{plan, rect};
use fantasymapcraft_base::Explain;

type P = [f64; 2];

/// A Universal VTT file as the format's description has it, each place in squares.
struct Read {
    size: P,
    px: f64,
    walls: Vec<Vec<P>>,
    portals: Vec<Portal>,
    image: Vec<u8>,
}

struct Portal {
    position: P,
    bounds: [P; 2],
    rotation: f64,
    closed: bool,
}

fn point(v: &Value) -> P {
    assert_eq!(v.as_object().unwrap().len(), 2, "a place is x and y: {v}");
    [v["x"].as_f64().unwrap(), v["y"].as_f64().unwrap()]
}

fn base64(text: &str) -> Vec<u8> {
    assert_eq!(text.len() % 4, 0, "padded");
    let digit = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => panic!("{} is no base64", char::from(c)),
    };
    let digits: Vec<u8> = text.trim_end_matches('=').bytes().map(digit).collect();
    let bits = |q: &[u8]| q.iter().fold(0u32, |v, &d| (v << 6) | u32::from(d)) << (6 * (4 - q.len()));
    digits.chunks(4).flat_map(|q| bits(q).to_be_bytes()[1..q.len()].to_vec()).collect()
}

fn read(bytes: &[u8]) -> Read {
    let v: Value = serde_json::from_slice(bytes).unwrap();
    assert!(v["format"].as_f64().unwrap() > 0.0);
    assert_eq!(point(&v["resolution"]["map_origin"]), [0.0, 0.0]);
    assert!(v["environment"]["baked_lighting"].is_boolean() && v["environment"]["ambient_light"].is_string());
    assert!(v["lights"].as_array().unwrap().is_empty() && v["objects_line_of_sight"].as_array().unwrap().is_empty());
    let lines = v["line_of_sight"].as_array().unwrap();
    let portal = |p: &Value| {
        assert!(p["freestanding"].is_boolean());
        let bounds: Vec<P> = p["bounds"].as_array().unwrap().iter().map(point).collect();
        Portal {
            position: point(&p["position"]),
            bounds: bounds.try_into().unwrap(),
            rotation: p["rotation"].as_f64().unwrap(),
            closed: p["closed"].as_bool().unwrap(),
        }
    };
    Read {
        size: point(&v["resolution"]["map_size"]),
        px: v["resolution"]["pixels_per_grid"].as_u64().unwrap() as f64,
        walls: lines.iter().map(|l| l.as_array().unwrap().iter().map(point).collect()).collect(),
        portals: v["portals"].as_array().unwrap().iter().map(portal).collect(),
        image: base64(v["image"].as_str().unwrap()),
    }
}

/// A room with a door, a window and a secret door, a wall at a slant that meets it, and a low one that blocks nothing.
fn keep() -> Session {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new().with_look(fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::Battle).unwrap());
    call(&r, &mut s, "map.new", json!({"kind": "battle"})).unwrap();
    let mut run = |tool: &str, p: Value| call(&r, &mut s, tool, p.clone()).unwrap_or_else(|e| panic!("{tool} {p}: {}", e.error.message().english()));
    run("battle.room", json!({"corners": rect(0.0, 0.0, 512.0, 384.0), "floor": "flagstone"}));
    run("battle.wall", json!({"steps": [[512.0, 384.0], [832.0, 576.0]]}));
    run("battle.wall", json!({"steps": [[-256.0, 0.0], [-256.0, 256.0]], "blocks": false}));
    let walls = plan(&s).unwrap().walls;
    let mut run = |p: Value| call(&r, &mut s, "battle.opening", p.clone()).unwrap_or_else(|e| panic!("{p}: {}", e.error.message().english()));
    for (wall, kind, state) in [(0, "door", "locked"), (1, "window", "closed"), (2, "secret_door", "closed"), (3, "door", "open")] {
        run(json!({"wall": walls[wall].id, "at": 128.0, "kind": kind, "state": state}));
    }
    s
}

fn export(s: &mut Session, extra: Value) -> (Value, Read) {
    let exports = Exports::new();
    let mut p = json!({"out": "map.uvtt", "px_per_cell": 40});
    p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    let out = exports.run(s, "export.vtt", p).unwrap();
    (out, read(&exports.files.read("map.uvtt")))
}

fn length(a: P, b: P) -> f64 {
    let d = [b[0] - a[0], b[1] - a[1]];
    (d[0] * d[0] + d[1] * d[1]).sqrt()
}

fn lerp(a: P, b: P, t: f64) -> P {
    [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]
}

/// Read back, the file's walls lie along the middle of the walls its picture shows, to half a pixel, cut where its
/// portals stand; a portal's middle and turn are its ends', and a window or an open door lets sight through. A
/// secret door is wall, in the lines and the picture, unless asked for.
#[test]
fn a_tabletop_files_walls_lie_on_its_pictures_and_its_doors_in_their_gaps() {
    let mut s = keep();
    let (_, players) = export(&mut s, json!({}));
    let (_, keeper) = export(&mut s, json!({"secret_doors": "door"}));
    assert_eq!((players.portals.len(), keeper.portals.len()), (3, 4));
    assert_eq!(players.portals.iter().filter(|p| p.closed).count(), 1, "the locked door alone is shut");
    for f in [&players, &keeper] {
        let (pixels, w, h) = pixels_of(f.image.clone());
        assert_eq!([f64::from(w), f64::from(h)], [f.size[0] * f.px, f.size[1] * f.px], "the picture is its squares");
        let at = |p: P| pixels[(p[1] * f.px).floor() as usize * w as usize + (p[0] * f.px).floor() as usize];
        let stone = at(lerp(f.walls[0][0], f.walls[0][1], 0.5));
        // Pixels from `p` along the unit `d` until the wall ends, by tenths.
        let reach = |p: P, d: P| (0..).map(|i| f64::from(i) / 10.0).find(|t| at([p[0] + d[0] * t / f.px, p[1] + d[1] * t / f.px]) != stone).unwrap();
        for l in &f.walls {
            let [a, b] = l[..] else { panic!("a stretch of wall is two points") };
            let long = length(a, b);
            let d = [(b[1] - a[1]) / long, (a[0] - b[0]) / long];
            for t in [0.35, 0.5, 0.65] {
                let p = lerp(a, b, t);
                let (one, other) = (reach(p, d), reach(p, [-d[0], -d[1]]));
                assert!(one > 2.0 && (one - other).abs() <= 1.5, "at {p:?} of {l:?} the wall goes {one} px one way and {other} the other");
            }
        }
        for p in &f.portals {
            let [a, b] = p.bounds;
            assert!((lerp(a, b, 0.5)[0] - p.position[0]).abs() < 1e-9 && (lerp(a, b, 0.5)[1] - p.position[1]).abs() < 1e-9);
            let long = length(a, b);
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(p.rotation / std::f64::consts::TAU);
            assert!((cos * long - (b[0] - a[0])).abs() < 1e-9 && (sin * long - (b[1] - a[1])).abs() < 1e-9, "{} is the turn of {:?}", p.rotation, p.bounds);
            for end in p.bounds {
                assert!(f.walls.iter().flatten().any(|&q| q == end), "a wall runs up to the portal's end {end:?}");
            }
        }
        // The secret door is the portal the players' file has not.
        let hidden = keeper.portals.iter().find(|k| players.portals.iter().all(|p| p.position != k.position)).unwrap();
        let shown = (0..40).any(|i| at(lerp(hidden.bounds[0], hidden.bounds[1], f64::from(i) / 40.0)) != stone);
        assert_eq!(shown, f.portals.len() == 4, "its mark is in the picture only when it is a door");
    }
}

/// A crop's walls are cut at its edge and measured from its corner.
#[test]
fn a_cropped_tabletop_file_keeps_its_walls_inside_its_picture() {
    let mut s = keep();
    let (whole, all) = export(&mut s, json!({}));
    let (out, part) = export(&mut s, json!({"area": {"x0": 100.0, "y0": -100.0, "x1": 700.0, "y1": 450.0}}));
    assert!(part.size[0] < all.size[0] && !part.walls.is_empty() && part.walls.len() < all.walls.len());
    let within = |p: &P| (0.0..=part.size[0]).contains(&p[0]) && (0.0..=part.size[1]).contains(&p[1]);
    assert!(part.walls.iter().flatten().all(within) && part.portals.iter().all(|p| within(&p.position)));
    let side = out["cells"]["side_mu"].as_f64().unwrap();
    let shift = |k: &str| (out["area"][k].as_f64().unwrap() - whole["area"][k].as_f64().unwrap()) / side;
    for p in &part.portals {
        let there = [p.position[0] + shift("x0"), p.position[1] + shift("y0")];
        assert!(all.portals.iter().any(|q| (q.position[0] - there[0]).abs() < 1e-9 && (q.position[1] - there[1]).abs() < 1e-9));
    }
}

/// Openings that overlap on a wall leave no wall in either, a crop through a shut door keeps the part inside it, and
/// hidden walls are neither in the picture nor in the lines, said.
#[test]
fn a_tabletop_file_has_no_wall_in_a_gap_no_gap_at_its_edge_and_no_walls_one_cannot_see() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = keep();
    let walls = plan(&s).unwrap().walls;
    for at in [160.0, 176.0] {
        call(&r, &mut s, "battle.opening", json!({"wall": walls[0].id, "at": at, "kind": "arch", "width": if at < 170.0 { 96.0 } else { 16.0 }})).unwrap();
    }
    let (out, file) = export(&mut s, json!({}));
    assert!(out["notices"].to_string().contains("overlap"), "{out}");
    let on_north = |l: &&Vec<P>| l[0][1] == l[1][1] && l[0][1] == file.walls[0][0][1];
    let gaps: Vec<[f64; 2]> = file.portals.iter().filter(|p| p.bounds[0][1] == file.walls[0][0][1]).map(|p| [p.bounds[0][0], p.bounds[1][0]]).collect();
    for l in file.walls.iter().filter(on_north) {
        assert!(l[0][0] < l[1][0], "along its wall: {l:?}");
        assert!(gaps.iter().all(|g| l[1][0] <= g[0] || l[0][0] >= g[1]), "{l:?} is in none of {gaps:?}");
    }
    // A crop whose edge is a quarter into a shut door, which keeps the rest of it.
    let mut s = keep();
    let host = plan(&s).unwrap().openings[0];
    let cell = s.map().unwrap().cell_side() as f64 / 1024.0;
    call(&r, &mut s, "battle.slide", json!({"opening": host.id, "at": 1.75 * cell})).unwrap();
    let (_, part) = export(&mut s, json!({"area": {"x0": 2.0 * cell, "y0": -64.0, "x1": 512.0, "y1": 64.0}}));
    assert!(
        part.portals.iter().any(|p| p.closed && p.bounds[0][0] == 0.0 && p.bounds[1][0] == 0.75),
        "{:?}",
        part.portals.iter().map(|p| p.bounds).collect::<Vec<_>>()
    );

    call(&r, &mut s, "layer.set_visible", json!({"core": "battle.walls", "on": false})).unwrap();
    let (out, file) = export(&mut s, json!({}));
    assert!(file.walls.is_empty() && file.portals.is_empty() && out["notices"].to_string().contains("The walls are hidden"), "{out}");
}

/// Wall ends that let light round are counted and placed, one just short of another wall apart from one that stands
/// free, and what the format cannot say is said, the same by the preview and the export; a map of another kind is
/// refused.
#[test]
fn what_a_tabletop_would_see_wrong_is_said_before_and_after() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = keep();
    let says = |o: &Outcome, t: &str| o.notices.iter().any(|m| m.english().contains(t));
    let before = call(&r, &mut s, "export.vtt_preview", json!({})).unwrap();
    assert_eq!(before.value["loose_ends"].as_array().unwrap().len(), 1, "the slanted wall's far end; the low wall's are no matter");
    assert!(says(&before, "goes round") && !says(&before, "just short"));
    for t in ["no windows", "no locks", "secret door", "does not block"] {
        assert!(says(&before, t), "{t}");
    }
    // A wall that stops a quarter of a cell short of the room's.
    call(&r, &mut s, "battle.wall", json!({"steps": [[256.0, -256.0], [256.0, -16.0]]})).unwrap();
    let after = call(&r, &mut s, "export.vtt_preview", json!({})).unwrap();
    let near: Vec<_> = after.value["loose_ends"].as_array().unwrap().iter().filter(|l| !l["near"].is_null()).collect();
    assert_eq!((near.len(), &near[0]["at"]), (1, &json!([256.0, -16.0])));
    assert!(says(&after, "just short"));
    let (out, file) = export(&mut s, json!({}));
    let told: Vec<&str> = out["notices"].as_array().unwrap().iter().map(|n| n.as_str().unwrap()).collect();
    assert!(after.notices.iter().all(|m| told.contains(&m.english().as_str())), "{told:?}");
    assert_eq!(file.walls.len(), after.value["walls"].as_array().unwrap().len());

    let mut world = session();
    assert!(call(&r, &mut world, "export.vtt_preview", json!({})).is_err());
}

/// D338: rock that is painted looks as if it blocked sight, and does not: said, while it is shown.
#[test]
fn painted_rock_is_said_to_block_no_sight() {
    let mut s = crate::rooms::battle_map();
    let r = fantasymapcraft_tools::registry().unwrap();
    let paint = |kind: &str| json!({ "kind": kind, "radius": 60, "device": "synthetic", "default_scale": 1.0, "samples": [{ "t_ms": 0.0, "x": 0, "y": 0 }] });
    let told =
        |s: &mut Session| call(&r, s, "export.vtt_preview", json!({})).unwrap().notices.iter().any(|m| m.english().contains("do not block sight. Draw a wall"));
    call(&r, &mut s, "surface.paint", paint("stone")).unwrap();
    assert!(!told(&mut s));
    call(&r, &mut s, "surface.paint", paint("rock")).unwrap();
    assert!(told(&mut s));
}
