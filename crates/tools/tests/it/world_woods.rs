//! New World woods use their kinds' feet; existing woods retain their stored spacing.
use super::*;
use crate::scatter::{instances, rect};
use fantasymapcraft_base::{Explain as _, ObjectId};
use fantasymapcraft_doc::{Bookkeeping, LoadedMap, Payload};

pub(crate) fn old_spacing(pack: &fantasymapcraft_pack::Pack, slot: &str) -> f64 {
    pack.symbols()
        .filter(|s| s.slot().as_str() == slot)
        .map(|s| {
            let a = s.anchor();
            let factor = s.info().default_size as f64 / s.size().x.max(1) as f64 / 1024.0;
            2.0 * s
                .footprint()
                .rings()
                .flat_map(|r| r.points())
                .map(|p| {
                    let (dx, dy) = ((p.x - a.x) as f64, (p.y - a.y) as f64);
                    (dx * dx + dy * dy).sqrt() * factor
                })
                .fold(0.0, f64::max)
        })
        .fold(0.0, f64::max)
}
fn run(r: &Registry, s: &mut Session, tool: &str, p: Value) -> Outcome {
    call(r, s, tool, p).unwrap_or_else(|e| panic!("{tool}: {e:?}"))
}
fn area(s: &Session, fill: u64) -> &fantasymapcraft_doc::FillArea {
    match s.map().unwrap().object(ObjectId::from_raw(fill).unwrap()).unwrap().payload() {
        Payload::FillArea(a) => a,
        _ => panic!("fill"),
    }
}
#[test]
fn new_world_woods_are_denser_by_their_own_feet_and_slender_trees_stay() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let packs = fantasymapcraft_tools::packs::host_packs().unwrap();
    for (pack, look) in [("world-parchment", "parchment"), ("world-pencil", "graphite"), ("world-pencil", "ink"), ("world-marker", "black")] {
        let p = packs.iter().find(|p| p.manifest().id.as_str() == pack).unwrap();
        for slot in ["tree.broadleaf", "tree.broadleaf.open", "tree.conifer", "tree.conifer.slender", "tree.pine", "tree.bare"] {
            let old = old_spacing(p, slot);
            if old == 0.0 {
                continue;
            }
            for size in [0.6, 1.4] {
                let mut s = Session::new().with_packs(packs.clone());
                run(&r, &mut s, "map.new", json!({"kind":"world","seed":3}));
                run(&r, &mut s, "look.apply", json!({"pack":pack,"look":look}));
                from_pack(&mut s, pack);
                run(&r, &mut s, "map.set_content_scale", json!({"scale":1}));
                let ask = json!({"polygon":[rect(-12.0,-12.0,12.0,12.0)],"mix":[{"slot":slot}],"size":[size,size],"keep_on_land":false,"seed":4});
                let mut filled = |extra: Value| {
                    let mut ask = ask.clone();
                    ask.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
                    run(&r, &mut s, "scatter.fill", ask).value["fill"].as_u64().unwrap()
                };
                let (legacy, full, half) = (filled(json!({"spacing":old*size})), filled(json!({})), filled(json!({"density":0.5})));
                let n = |id| instances(&s, id).len();
                if slot == "tree.conifer.slender" {
                    assert_eq!(instances(&s, legacy).values().collect::<Vec<_>>(), instances(&s, full).values().collect::<Vec<_>>());
                } else {
                    assert!(n(full) > n(legacy), "{pack} {look} {slot} {size}: {} vs {}", n(full), n(legacy));
                    assert!(area(&s, full).spacing_mu < area(&s, legacy).spacing_mu);
                }
                assert!(n(half) < n(full) && n(half) > n(full) / 3, "half density remains a wood");
                let id = ObjectId::from_raw(full).unwrap();
                let shown = fantasymapcraft_tools::scatter::density_of(s.map().unwrap(), s.packs(), id).unwrap();
                let thinned = fantasymapcraft_tools::scatter::density_of(s.map().unwrap(), s.packs(), ObjectId::from_raw(half).unwrap()).unwrap();
                assert!(thinned < shown && thinned > shown / 3.0);
                // A pre-change wood, reopened and rederived, retains every slot and transform and its serialized numbers.
                let before = instances(&s, legacy);
                let recipe = area(&s, legacy).clone();
                let bytes = serde_json::to_vec(s.map().unwrap()).unwrap();
                let map = serde_json::from_slice::<LoadedMap>(&bytes).unwrap().into_map(&mut Bookkeeping::default()).unwrap();
                assert_eq!(bytes, serde_json::to_vec(&map).unwrap());
                let mut reopened = Session::with_map(map, None).unwrap().with_packs(packs.clone());
                run(&r, &mut reopened, "scatter.rederive", json!({"fill":legacy}));
                assert_eq!(before, instances(&reopened, legacy));
                assert_eq!(&recipe, area(&reopened, legacy));
                run(&r, &mut reopened, "scatter.update", json!({"fill":legacy,"seed":9}));
                assert_eq!(recipe.spacing_mu, area(&reopened, legacy).spacing_mu);
                run(&r, &mut reopened, "scatter.update", json!({"fill":legacy,"seed":4}));
                let by_slot = |all: std::collections::BTreeMap<_, (_, _, _)>| {
                    all.into_values().map(|(slot, xform, placement)| (slot, (xform, placement))).collect::<std::collections::BTreeMap<_, _>>()
                };
                assert!(by_slot(before) == by_slot(instances(&reopened, legacy)), "shuffle back restores the places");
            }
        }
    }
}

#[test]
fn a_world_woods_edge_follows_the_pen_at_the_new_thickness() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new().with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    run(&r, &mut s, "map.new", json!({"kind":"world"}));
    run(&r, &mut s, "map.set_content_scale", json!({"scale":1}));
    // A bent path: its two long portions have different heights and the edge follows both.
    let samples: Vec<_> =
        (0..101).map(|i| json!({"x":i as f64*0.4-20.0,"y":if i<40 {0.0} else if i>60 {10.0} else {(i-40) as f64/2.0},"t_ms":i*16,"scale":1})).collect();
    let out = run(
        &r,
        &mut s,
        "scatter.spray",
        json!({"device":"pen","samples":samples,"half_width":4,"mix":[{"slot":"tree.broadleaf"}],"keep_on_land":false,"seed":4}),
    );
    let points: Vec<_> = out.value["instances"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| {
            let o = s.map().unwrap().object(ObjectId::from_raw(id.as_u64().unwrap()).unwrap()).unwrap();
            let Payload::Instance { xform, .. } = o.payload() else { panic!("instance") };
            [xform.x as f64 / 1024.0, xform.y as f64 / 1024.0]
        })
        .collect();
    let band = |lo: f64, hi: f64| points.iter().filter(|p| p[0] > lo && p[0] < hi).map(|p| p[1]).collect::<Vec<_>>();
    let (low, high) = (band(-15.0, -8.0), band(8.0, 15.0));
    assert!(low.len() > 10 && high.len() > 10);
    assert!(low.iter().all(|y| y.abs() <= 4.1) && high.iter().all(|y| (*y - 10.0).abs() <= 4.1));
    assert!(high.iter().copied().fold(f64::INFINITY, f64::min) > low.iter().copied().fold(f64::NEG_INFINITY, f64::max));
}

pub(crate) fn from_pack(s: &mut Session, pack: &str) {
    let mut look = s.map().unwrap().look().clone();
    look.filled_from = vec![fantasymapcraft_doc::RefId::new(pack).unwrap()];
    let map = s.map().unwrap().with_look(look, s.map().unwrap().packs().to_vec()).unwrap();
    *s = Session::with_map(map, None).unwrap().with_packs(s.packs().iter().map(|p| p.as_ref().clone())).with_fonts(fantasymapcraft_tools::host_fonts());
}

/// The denser default must refuse an overfull wood atomically and explain the symbol bound.
#[test]
fn a_world_wood_past_the_symbol_limit_is_refused_and_can_be_thinned() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new().with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    run(&r, &mut s, "map.new", json!({"kind":"world"}));
    run(&r, &mut s, "map.set_content_scale", json!({"scale":1}));
    let ask = json!({"polygon":[rect(-80.0,-80.0,80.0,80.0)],"mix":[{"slot":"tree.broadleaf"}],"seed":4,"keep_on_land":false});
    let bytes = serde_json::to_vec(s.map().unwrap()).unwrap();
    let refusal = call(&r, &mut s, "scatter.fill", ask.clone()).unwrap_err();
    let said = refusal.error.message().english();
    assert!(said.contains("symbols") && said.contains(&fantasymapcraft_tools::scatter::MAX_PLACED.to_string()), "{said}");
    assert!(bytes == serde_json::to_vec(s.map().unwrap()).unwrap(), "refusal changes no byte");
    let mut thin = ask;
    thin["density"] = json!(0.4);
    let fill = run(&r, &mut s, "scatter.fill", thin).value["fill"].as_u64().unwrap();
    let count = instances(&s, fill).len();
    assert!(count > 0 && count < fantasymapcraft_tools::scatter::MAX_PLACED);
}
