//! E2.2: outline to land makes one region per closed sketch, the same land for the same sketch,
//! settings and seed, and ordinary land the eraser cuts.
use super::*;
use crate::world::{body, ids, painted};
use fantasymapcraft_base::units::Mu;
use fantasymapcraft_brush_model::{BrushRef, EntryContent, Tips};
use fantasymapcraft_geom::{GridPoint, MultiPolygon};
use fantasymapcraft_tools::preview::land_digest;
use fantasymapcraft_worldgen::outline::OutlineParams;
use fantasymapcraft_worldgen::{Shore, outline_to_land};

fn sketch() -> Value {
    json!({"sketch":[[-200,-150],[180,-170],[220,40],[60,190],[-190,140]],"band":12,"seed":9})
}

#[test]
fn outline_to_land_makes_land_the_eraser_cuts() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let count = |s: &Session| s.map().unwrap().objects().len();
    let n = count(&s);
    let (object, entry) = ids(&call(&r, &mut s, "land.outline", sketch()).unwrap());
    assert_eq!(count(&s), n + 1, "one closed sketch, one region");
    assert_eq!(body(&s, object, entry).polygons().len(), 1, "one landmass");
    let area = |s: &Session| painted(s, object).outline.to_region().twice_area();
    let whole = area(&s);
    assert!(whole > 0);
    // The eraser across the middle of it.
    let samples: Vec<Value> = (0..60).map(|i| json!({"t_ms": 8.0 * i as f64, "x": -250.0 + 8.0 * i as f64, "y": 0.0, "scale": 1.0})).collect();
    let erase = json!({"target":object,"brush":{"id":"land-rough","version":1},"mode":"remove","input":{"device":"mouse","samples":samples}});
    call(&r, &mut s, "brush.stroke", erase).unwrap();
    let cut = area(&s);
    assert!(cut < whole && cut > 0, "the eraser cut the land: {cut} of {whole}");
    assert!(s.map().unwrap().validate().is_ok());

    // The same sketch, settings and seed give the same land in another session.
    let mut other = session();
    let (o, e) = ids(&call(&r, &mut other, "land.outline", sketch()).unwrap());
    assert_eq!(land_digest(&body(&other, o, e)), land_digest(&body(&s, object, entry)));
}

#[test]
fn outline_to_land_is_one_undo_step_and_its_preview_is_what_is_kept() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let before = hash(&s);
    let shown = call(&r, &mut s, "land.outline_preview", sketch()).unwrap().value;
    let mut keep = sketch();
    keep["stamp"] = shown["stamp"].clone();
    let (object, entry) = ids(&call(&r, &mut s, "land.outline", keep).unwrap());
    assert_eq!(land_digest(&body(&s, object, entry)), shown["land"]["digest"].as_str().unwrap());
    let after = hash(&s);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
    assert!(s.map().unwrap().records().is_empty());
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(hash(&s), after);
}

/// E2.6: land painted, a lake painted inside it with the Sea brush's mode (`remove`), and an island
/// painted inside the lake: drawn (the CPU picture a PNG export writes) the lake is the colour of
/// the open sea and the island the colour of the land around the lake, and `object.at` agrees.
#[test]
fn a_lake_and_its_island_draw_as_sea_and_land() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    // A straight stroke from `x0` to `x1` along y = 0, drawn at `scale` map units per pixel (the
    // land brush's 40 px are 40 × `scale` map units wide).
    let stroke = |x0: f64, x1: f64, scale: f64, mode: &str, target: Option<u64>| {
        let samples: Vec<Value> =
            (0..=20).map(|i| json!({"t_ms": 8.0 * f64::from(i), "x": x0 + (x1 - x0) * f64::from(i) / 20.0, "y": 0.0, "scale": scale})).collect();
        let mut p = json!({"brush":{"id":"land-rough","version":1},"mode":mode,"input":{"device":"mouse","samples":samples}});
        match target {
            Some(id) => p["target"] = json!(id),
            None => p["new"] = json!({"kind":"region","core":"world.land"}),
        }
        p
    };
    // A paper, so the sea is drawn (a hole cut wrongly through the paper would show).
    call(&r, &mut s, "paper.set", json!({"pack": fantasymapcraft_engine::looks::DEVELOPMENT_PACK, "preset": "plain"})).unwrap();
    let land = call(&r, &mut s, "brush.stroke", stroke(-200.0, 200.0, 5.0, "add", None)).unwrap().value["ids"]["object"].as_u64().unwrap();
    call(&r, &mut s, "brush.stroke", stroke(-40.0, 40.0, 2.5, "remove", Some(land))).unwrap();
    call(&r, &mut s, "brush.stroke", stroke(-5.0, 5.0, 0.75, "add", Some(land))).unwrap();

    // 512 pixels across map units −320 to 320: 1.25 map units a pixel.
    let out = call(&r, &mut s, "render.preview", json!({"area":{"x0":-320,"y0":-320,"x1":320,"y1":320},"max_side":512})).unwrap();
    let image = out.image.unwrap();
    let px = |x: f64, y: f64| -> [u8; 4] {
        let i = (((y + 320.0) / 1.25) as usize * 512 + ((x + 320.0) / 1.25) as usize) * 4;
        image.rgba()[i..i + 4].try_into().unwrap()
    };
    let (island, lake, mainland, sea) = ((0.0, 0.0), (55.0, 0.0), (200.0, 0.0), (0.0, 280.0));
    let p = |(x, y): (f64, f64)| px(x, y);
    assert!(p(sea)[3] > 0, "the sea is drawn: the paper");
    assert_ne!(p(mainland), p(sea), "land and sea are drawn apart");
    assert_eq!(p(lake), p(sea), "the lake is drawn as the open sea is, not as land");
    assert_eq!(p(island), p(mainland), "the island is land");

    let at = |s: &mut Session, (x, y): (f64, f64)| {
        call(&r, s, "object.at", json!({"x":x,"y":y})).unwrap().value["objects"].as_array().unwrap().iter().filter_map(|o| o["id"].as_u64()).collect::<Vec<_>>()
    };
    assert_eq!(at(&mut s, mainland), vec![land]);
    assert_eq!(at(&mut s, island), vec![land]);
    assert!(at(&mut s, lake).is_empty(), "nothing at the lake");
}

// ---- shore tips (R5 CO2a a4) ------------------------------------------------------------------

/// A world map in a session with the hosts' packs (World Parchment, the development packs and the
/// `shores` tips).
fn host_session() -> Session {
    let mut s = Session::new().with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&fantasymapcraft_tools::registry().unwrap(), &mut s, "map.new", json!({"kind":"world"})).unwrap();
    s
}

/// An island sketch long enough for several beach and rocky runs.
fn island() -> Value {
    json!({"sketch":[[-300,-200],[-50,-260],[260,-190],[320,40],[150,240],[-120,210],[-310,60]],"band":12,"rockiness":0.5,"seed":21})
}

/// The tips of polygon entry `entry` of `object`, and its body.
fn tipped(s: &Session, object: u64, entry: u64) -> (MultiPolygon, Option<Tips>) {
    painted(s, object)
        .entries
        .iter()
        .find_map(|e| match &**e {
            EntryContent::Polygon(p) if p.id.raw() == entry => Some((p.body.clone(), p.tips.clone())),
            _ => None,
        })
        .unwrap()
}

fn brush(id: &str) -> BrushRef {
    BrushRef { id: fantasymapcraft_brush_model::BrushId::new(id).unwrap(), version: 1 }
}

/// Every segment of the stored land takes the tip of the WG2 run its points came from: each step of
/// a run's stretch (found here the shorter way round its ring between the two vertices) has its
/// run's tip, Beach for beach and Rocky for rocky, and no step is left unresolved; a segment no
/// stretch names (a blend between runs, an inlet) has the tip of the named segment nearer along its
/// ring (a tie to the one before). On an island, and on a figure of eight whose sketch crosses
/// itself, two landmasses whose segments are counted on across their rings.
#[test]
fn outline_to_land_gives_beach_runs_the_beach_tip_and_rocky_runs_the_rocky_tip() {
    let eight = json!({"sketch":[[-400,-150],[0,150],[400,-150],[400,150],[0,-150],[-400,150]],"band":10,"rockiness":0.5,"seed":4});
    for (p, rings) in [(island(), 1), (eight, 2)] {
        each_segment_takes_its_runs_tip(p, rings);
    }
}

/// [`outline_to_land_gives_beach_runs_the_beach_tip_and_rocky_runs_the_rocky_tip`] for one sketch
/// (rockiness 0.5, detail 4, one inlet), whose land has at least `rings` rings.
fn each_segment_takes_its_runs_tip(p: Value, at_least: usize) {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = host_session();
    let (object, entry) = ids(&call(&r, &mut s, "land.outline", p.clone()).unwrap());
    let (body, tips) = tipped(&s, object, entry);
    let tips = tips.expect("outline to land gives the land tips");
    // WG2's coast for the same sketch, settings and seed is the stored land.
    let sketch: Vec<GridPoint> =
        p["sketch"].as_array().unwrap().iter().map(|v| GridPoint::from_mu(Mu(v[0].as_f64().unwrap()), Mu(v[1].as_f64().unwrap())).unwrap()).collect();
    let band = p["band"].as_f64().unwrap();
    let params = OutlineParams { band: Mu(band), rockiness: 0.5, detail: 4, inlets: 1, mouths: Vec::new() };
    let coast = outline_to_land(&sketch, &params, fantasymapcraft_base::Seed(p["seed"].as_u64().unwrap()), &fantasymapcraft_base::Limits::default()).unwrap();
    assert_eq!(coast.land, body, "the stored body is WG2's land");
    assert!(body.rings().count() >= at_least, "{} rings", body.rings().count());
    // Every step of every stretch was found on the land: none was left to the gaps.
    assert_eq!(fantasymapcraft_tools::land::tips::shores(&coast, 0.5).unresolved, 0, "every stretch step resolves to segments");

    let rings: Vec<&[GridPoint]> = body.rings().map(|r| r.points()).collect();
    let starts: Vec<usize> = rings.iter().scan(0, |at, r| Some(std::mem::replace(at, *at + r.len()))).collect();
    let tip = |g: usize| tips.run_at(g as u32).unwrap().brush.clone();
    let (beach, rocky) = (brush("land-beach"), brush("land-rocky"));
    let mut named: Vec<Option<Shore>> = vec![None; rings.iter().map(|r| r.len()).sum()];
    for run in &coast.runs {
        for w in run.coast.windows(2) {
            let (q, p) = (w[0], w[1]);
            let (ring, i, j) = rings
                .iter()
                .enumerate()
                .find_map(|(k, r)| Some((k, r.iter().position(|&v| v == q)?, r.iter().position(|&v| v == p)?)))
                .expect("a stretch's points are vertices of one ring");
            let n = rings[ring].len();
            let (first, count) = if (j + n - i) % n <= (i + n - j) % n { (i, (j + n - i) % n) } else { (j, (i + n - j) % n) };
            for k in 0..count {
                named[starts[ring] + (first + k) % n] = Some(run.shore);
            }
        }
    }
    let want = |shore: Shore| if shore == Shore::Beach { beach.clone() } else { rocky.clone() };
    for (g, shore) in named.iter().enumerate() {
        if let Some(shore) = shore {
            assert_eq!(tip(g), want(*shore), "segment {g} lies on a {shore:?} stretch");
        }
    }
    assert!(named.contains(&Some(Shore::Beach)) && named.contains(&Some(Shore::Rocky)), "the island has both kinds of stretch");

    // The rest, by the length along the ring to the named segment either side. This restates
    // `tips::fill_gaps`' rule (walked here from each segment, there once round each gap); a ring no
    // stretch reaches takes one tip throughout (which one: `tools/lib::land::tips::tests`).
    let mut blends = 0;
    for (ring, points) in rings.iter().enumerate() {
        let n = points.len();
        let at = |k: usize| starts[ring] + k % n;
        if (0..n).all(|k| named[at(k)].is_none()) {
            assert!((0..n).all(|k| tip(at(k)) == tip(at(0))), "ring {ring}, which no stretch reaches, has one tip");
            continue;
        }
        let len = |k: usize| {
            let (a, b) = (points[k % n], points[(k + 1) % n]);
            let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
            (dx * dx + dy * dy).sqrt()
        };
        for k in 0..n {
            if named[at(k)].is_some() {
                continue;
            }
            blends += 1;
            let (mut back, mut d_back) = (k, len(k) / 2.0);
            while named[at(back + n - 1)].is_none() {
                back = (back + n - 1) % n;
                d_back += len(back);
            }
            let (mut ahead, mut d_ahead) = (k, len(k) / 2.0);
            while named[at(ahead + 1)].is_none() {
                ahead = (ahead + 1) % n;
                d_ahead += len(ahead);
            }
            let nearer = if d_back <= d_ahead { named[at(back + n - 1)] } else { named[at(ahead + 1)] };
            assert_eq!(tip(at(k)), want(nearer.unwrap()), "segment {} goes to the nearer run", at(k));
        }
    }
    assert!(blends > 0, "the land has blends between its runs");
}

/// `shores` draws the stretches with other tips: Ragged for the beaches here, `land-rough` for the
/// rocky stretches, on a map from development that names its pack; the record names the tips' packs. A new map is refused that tip,
/// and any map one that no loaded pack has, by name, and nothing is stored. The draw scale follows the band.
#[test]
fn the_shores_parameter_uses_other_tips_and_an_unknown_one_is_refused_with_nothing_stored() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut new = host_session();
    let mut p = island();
    p["shores"] = json!({"beach":{"id":"land-ragged","version":1},"rocky":{"id":"land-rough","version":1}});
    let refusal = call(&r, &mut new, "land.outline", p.clone()).unwrap_err();
    assert!(format!("{:?}", refusal.error).contains("from development") && new.map().unwrap().objects().is_empty(), "{refusal:?}");
    let mut s = crate::look::from_development(new);
    let (object, entry) = ids(&call(&r, &mut s, "land.outline", p.clone()).unwrap());
    let tips = tipped(&s, object, entry).1.unwrap();
    let used: std::collections::BTreeSet<String> = tips.runs.iter().map(|t| t.brush.id.as_str().to_owned()).collect();
    assert_eq!(used, ["land-ragged", "land-rough"].map(str::to_owned).into(), "the tips asked for, and only them");
    let record = s.map().unwrap().records().last().unwrap().clone();
    let packs: Vec<&str> = record.packs.iter().map(|k| k.id.as_str()).collect();
    assert_eq!(packs, ["development", "shores"], "the record names the packs the tips came from");
    assert!(record.params.iter().any(|q| q.name.as_str() == "tips" && q.value == tips.runs.len() as f64));

    let before = hash(&s);
    for unknown in [json!({"beach":{"id":"land-nowhere","version":1}}), json!({"rocky":{"id":"land-rocky","version":9}})] {
        let mut p = island();
        p["shores"] = unknown;
        let refusal = call(&r, &mut s, "land.outline", p).unwrap_err();
        assert!(format!("{:?}", refusal.error).contains("no loaded package"), "{refusal:?}");
        assert_eq!(hash(&s), before, "nothing is stored");
    }

    // Twice the band, twice the draw scale.
    let mut wide = island();
    wide["band"] = json!(24);
    let (o, e) = ids(&call(&r, &mut s, "land.outline", wide).unwrap());
    let scale = |t: &Tips| t.draw_scale;
    assert_eq!(scale(&tipped(&s, o, e).1.unwrap()), 2.0 * scale(&tips));
}

/// A tipped outline to land is one undo step: undo takes the land and its record away, and redo
/// gives back the entry with its tips, to the same semantic hash.
#[test]
fn a_tipped_outline_to_land_undoes_and_redoes_with_its_tips() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = host_session();
    let before = hash(&s);
    let (object, entry) = ids(&call(&r, &mut s, "land.outline", island()).unwrap());
    let tips = tipped(&s, object, entry).1;
    assert!(tips.is_some());
    let after = hash(&s);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
    assert!(s.map().unwrap().records().is_empty());
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(hash(&s), after);
    assert_eq!(tipped(&s, object, entry).1, tips, "redo gives back the tips");
}

/// The notices a result carries, in English.
fn notices(out: &fantasymapcraft_engine::Outcome) -> Vec<String> {
    out.notices.iter().map(|n| n.english()).collect()
}

/// Without the `shores` pack the default tips do not resolve: the land is stored smooth, both
/// notices say why, and the record names no pack and no tip runs. A beach tip `shores` chose, which
/// does resolve, is said to be dropped too.
#[test]
fn without_the_default_tips_the_land_is_smooth_and_says_so() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut bare = session();
    let out = call(&r, &mut bare, "land.outline", island()).unwrap();
    let (object, entry) = ids(&out);
    assert!(out.value["tips"].is_null() && tipped(&bare, object, entry).1.is_none());
    let said = notices(&out);
    assert!(said.contains(&"The shore tip land-beach version 1 is in no loaded package.".to_owned()), "{said:?}");
    assert!(said.contains(&"Shore tips are not drawn: the coast is drawn smooth.".to_owned()), "{said:?}");
    let record = bare.map().unwrap().records().last().unwrap().clone();
    assert!(record.packs.is_empty(), "{:?}", record.packs);
    assert!(record.params.iter().any(|q| q.name.as_str() == "tips" && q.value == 0.0));

    // The development pack has `land-rough`, not `land-rocky`: a beach tip chosen from it is dropped.
    let mut dev = Session::new().with_packs([fantasymapcraft_engine::looks::development_pack().unwrap()]);
    call(&r, &mut dev, "map.new", json!({"kind":"world"})).unwrap();
    let mut p = island();
    p["shores"] = json!({"beach":{"id":"land-rough","version":1}});
    let out = call(&r, &mut dev, "land.outline", p).unwrap();
    assert!(out.value["tips"].is_null());
    let said = notices(&out);
    assert!(said.contains(&"The shore tip land-rocky version 1 is in no loaded package.".to_owned()), "{said:?}");
    assert!(said.contains(&"The chosen shore tip land-rough version 1 is not drawn either.".to_owned()), "{said:?}");
}

/// A land tip with `id` and `version` in a pack `shores` of `pack_version`: another build of the
/// built-in pack.
fn other_shores(pack_version: u32, id: &str, version: u32) -> fantasymapcraft_pack::Pack {
    let manifest = format!("format = 1\nid = \"shores\"\nversion = {pack_version}\nname = \"Shores, another build\"\nlicence = \"MIT\"\nmodes = [\"world\"]\n");
    let brush = format!(
        r#"format = 1
id = "{id}"
version = {version}
name = "Test tip"
kind = "region"
compose = "unite"

[hand]

[hand.mouse]
speed_to_pressure = {{ points = [[0.0, 1.0], [1.0, 1.0]] }}
taper_in = {{ px = 24.0 }}
taper_out = {{ px = 24.0 }}

[body]
nib = "round"
size = {{ px = 40.0 }}
min_size_ratio = 0.25
end_taper = {{ length = {{ px = 0.0 }} }}

[[edge]]
rough = {{ amp = {{ px = 5.0 }}, scale = {{ px = 28.0 }}, octaves = 4, style = "rocky" }}

[budget]
max_vertices_per_mu = 65536
max_cells = 1
max_instances = 0
"#
    );
    let path = format!("brushes/{id}.toml");
    let files: [(&str, &[u8]); 2] = [("pack.toml", manifest.as_bytes()), (path.as_str(), brush.as_bytes())];
    fantasymapcraft_pack::Pack::load(&files, &fantasymapcraft_pack::PackLimits::default()).unwrap()
}

/// A rocky tip from another build of `shores` beside the built-in beach tip: a record names each
/// pack once, so the command is refused by name and nothing is stored.
#[test]
fn tips_from_two_builds_of_one_pack_are_refused_with_nothing_stored() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let packs = fantasymapcraft_tools::packs::host_packs().unwrap().into_iter().chain([std::sync::Arc::new(other_shores(2, "land-rocky", 2))]);
    let mut s = Session::new().with_packs(packs);
    call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    // One from development: a new map takes no tip from `shores`.
    let mut s = crate::look::from_development(s);
    let before = hash(&s);
    let mut p = island();
    p["shores"] = json!({"rocky":{"id":"land-rocky","version":2}});
    let refusal = call(&r, &mut s, "land.outline", p).unwrap_err();
    let why = format!("{:?}", refusal.error);
    assert!(why.contains("two builds of the package {pack}") && why.contains(r#"("pack", Literal("shores"))"#), "{refusal:?}");
    assert_eq!(hash(&s), before, "nothing is stored");
}

/// A lake's bank is smooth unless asked otherwise, and `rockiness` makes it ragged; without it a
/// seed and band draw the lake they drew.
#[test]
fn a_lakes_bank_is_as_ragged_as_asked() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let mut lake = |more: Value| {
        let mut p = json!({"sketch":[[-120,-20],[-30,-90],[90,-60],[130,40],[10,90],[-90,60]],"band":12,"seed":3,"lake":true});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let made = call(&r, &mut s, "land.outline", p.clone()).unwrap().value;
        assert!(made["tips"].is_null(), "a lake has no shore tips");
        p["geometry"] = json!(true);
        let shown = call(&r, &mut s, "land.outline_preview", p).unwrap().value;
        assert_eq!(made["land"], shown["land"]);
        let ring: Vec<[f64; 2]> = serde_json::from_value(shown["geometry"][0].clone()).unwrap();
        let far = |a: [f64; 2], b: [f64; 2]| ((b[0] - a[0]) * (b[0] - a[0]) + (b[1] - a[1]) * (b[1] - a[1])).sqrt();
        let bank: f64 = ring.iter().zip(ring.iter().cycle().skip(1)).map(|(a, b)| far(*a, *b)).sum();
        (made["land"]["digest"].clone(), bank)
    };
    let (plain, smooth) = lake(json!({}));
    assert_eq!(lake(json!({"rockiness":0})).0, plain);
    let ragged = lake(json!({"rockiness":1})).1;
    assert!(ragged > 1.1 * smooth, "{ragged} against {smooth}");
}
