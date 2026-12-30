use super::*;
use fantasymapcraft_base::{Explain, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, LayerTarget, Line, LineEnd, LineShape, LineSide, Payload};
use fantasymapcraft_engine::{ParamType, ToolError};
use fantasymapcraft_tools::river::DrawRiver;

fn line(s: &Session, raw: u64) -> Line {
    match s.map().unwrap().object(ObjectId::from_raw(raw).unwrap()).unwrap().payload() {
        Payload::Line(l) => l.clone(),
        other => panic!("not a line: {other:?}"),
    }
}

fn mouth(l: &Line) -> LineSide {
    match &l.shape {
        LineShape::River { mouth, .. } => *mouth,
        LineShape::Route { .. } => panic!("not a river"),
    }
}

/// A stored river as `lines` builds it.
pub(super) fn river(l: &Line) -> fantasymapcraft_lines::River {
    let LineShape::River { preset, mouth, recipe_version } = &l.shape else { panic!("not a river") };
    let preset = fantasymapcraft_lines::RiverPreset {
        amplitude: fantasymapcraft_base::Mu(preset.amplitude_mu),
        wavelength: fantasymapcraft_base::Mu(preset.wavelength_mu),
        mouth_width: fantasymapcraft_base::Mu(preset.mouth_width_mu),
        taper: preset.taper,
        jaggedness: preset.jaggedness,
        seed: l.seed,
        irregularity: preset.irregularity,
        recipe: *recipe_version,
    };
    let mouth = if *mouth == LineSide::First { fantasymapcraft_lines::Mouth::First } else { fantasymapcraft_lines::Mouth::Last };
    fantasymapcraft_lines::river(&l.steps, mouth, &preset, &Default::default(), &fantasymapcraft_tools::line::budget()).unwrap()
}

/// Draws and returns the new object's id.
fn drawn(r: &Registry, s: &mut Session, name: &str, params: Value) -> u64 {
    call(r, s, name, params).unwrap().value["ids"]["object"].as_u64().unwrap()
}

/// A world map with a land square from (0, 0) to (100, 100).
fn island() -> Session {
    let mut s = session();
    fill(&mut s, json!([[[0, 0], [100, 0], [100, 100], [0, 100]]]));
    s
}

#[test]
fn drawing_a_river_or_route_is_one_undo_step_that_restores_the_semantic_hash() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = island();
    for (name, params) in [
        ("river.draw", json!({"steps":[[50,50],[80,60],[150,50]],"seed":3})),
        ("river.draw", json!({"steps":[[10,10],[40,40]],"preset":{"amplitude":2,"wavelength":10,"mouth_width":1.5,"taper":0.2,"jaggedness":0}})),
        ("route.draw", json!({"class":"road","steps":[[10,10],[50,20],[90,90]]})),
        ("route.draw", json!({"class":"trail","steps":[[20,80],[60,30]]})),
        ("route.draw", json!({"class":"sea_route","steps":[[120,0],[150,90]],"style":{"casing":0,"fill":0,"dash":{"width":0.5,"on":3,"off":2}}})),
    ] {
        let before = hash(&s);
        let done = call(&r, &mut s, name, params.clone()).unwrap();
        // Drawn since LI3: nothing is left to report.
        assert!(!done.notices.iter().any(|m| m.english().contains("not drawn")), "{params} reported {:?}", done.notices);
        let after = hash(&s);
        assert_ne!(after, before, "{params} changed nothing");
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(hash(&s), before, "undoing {params} did not restore the map");
        call(&r, &mut s, "history.redo", json!({})).unwrap();
        assert_eq!(hash(&s), after, "redoing {params} did not give the line back");
    }
    // Each edit and reseed is one undo step too.
    let river = drawn(&r, &mut s, "river.draw", json!({"steps":[[50,50],[150,50]]}));
    let road = drawn(&r, &mut s, "route.draw", json!({"class":"road","steps":[[10,10],[90,90]]}));
    for (name, params) in [
        ("river.edit", json!({"id":river,"steps":[{"insert":{"at":1,"x":90,"y":40}},{"move":{"index":0,"x":45,"y":55}}]})),
        ("river.edit", json!({"id":river,"preset":{"taper":0.9},"name":"Long River"})),
        ("river.reseed", json!({"ids":[river],"seed":77})),
        ("route.edit", json!({"id":road,"steps":[{"delete":{"index":0}},{"insert":{"at":0,"x":5,"y":5}}],"class":"trail"})),
    ] {
        let before = hash(&s);
        call(&r, &mut s, name, params.clone()).unwrap();
        let after = hash(&s);
        assert_ne!(after, before, "{params} changed nothing");
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(hash(&s), before, "undoing {params} did not restore the map");
        call(&r, &mut s, "history.redo", json!({})).unwrap();
        assert_eq!(hash(&s), after, "redoing {params} did not give its result back");
    }
}

#[test]
fn the_mouth_is_the_end_at_water_else_the_first_step() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = island();
    // Inland to sea, and sea to inland: the mouth is at the sea, whichever end that is.
    let out = drawn(&r, &mut s, "river.draw", json!({"steps":[[50,50],[150,50]]}));
    assert_eq!((mouth(&line(&s, out)), line(&s, out).ends), (LineSide::Last, [LineEnd::Free, LineEnd::Coast]));
    let back = drawn(&r, &mut s, "river.draw", json!({"steps":[[-40,50],[60,40],[50,50]]}));
    assert_eq!((mouth(&line(&s, back)), line(&s, back).ends), (LineSide::First, [LineEnd::Coast, LineEnd::Free]));
    // Neither end at water: the first step.
    let inland = drawn(&r, &mut s, "river.draw", json!({"steps":[[20,20],[80,80]]}));
    assert_eq!((mouth(&line(&s, inland)), line(&s, inland).ends), (LineSide::First, [LineEnd::Free, LineEnd::Free]));
    // Moving its last step into the sea moves the mouth there; moving the first one about inland
    // keeps it.
    call(&r, &mut s, "river.edit", json!({"id":inland,"steps":[{"move":{"index":1,"x":80,"y":130}}]})).unwrap();
    assert_eq!((mouth(&line(&s, inland)), line(&s, inland).ends), (LineSide::Last, [LineEnd::Free, LineEnd::Coast]));
    call(&r, &mut s, "river.edit", json!({"id":inland,"steps":[{"move":{"index":0,"x":30,"y":20}}]})).unwrap();
    assert_eq!(mouth(&line(&s, inland)), LineSide::Last);
    // A mouth set by hand stays through edits that move no end step.
    call(&r, &mut s, "river.edit", json!({"id":inland,"mouth":"first"})).unwrap();
    call(&r, &mut s, "river.edit", json!({"id":inland,"steps":[{"insert":{"at":1,"x":50,"y":60}}]})).unwrap();
    assert_eq!(mouth(&line(&s, inland)), LineSide::First);
    // A lake: a water region inside the land (a filled square moved to the water layer). An end in
    // it joins it, and is the mouth.
    let mut lakeside = island();
    let small = fill(&mut lakeside, json!([[[60, 60], [90, 60], [90, 90], [60, 90]]]));
    let map = lakeside.map().unwrap();
    let small = ObjectId::from_raw(small).unwrap();
    let content = map.object(small).unwrap().content().clone();
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
    let (map, lake) = map.without_object(small).unwrap().with_new_object(CoreKind::WorldWater, None, content, &mut bk).unwrap();
    let mut s = Session::with_map(map, None).unwrap();
    let to_lake = drawn(&r, &mut s, "river.draw", json!({"steps":[[10,10],[40,40],[75,75]]}));
    assert_eq!((mouth(&line(&s, to_lake)), line(&s, to_lake).ends), (LineSide::Last, [LineEnd::Free, LineEnd::Joins(lake)]));
    // A tributary joined to that river by hand, ending on it: nudging its end along the river
    // keeps the join (and the mouth there); moving it off the river finds what it meets again.
    let centre = river(&line(&s, to_lake)).centreline;
    let on = |i: usize| {
        let q = centre[i];
        [q.x as f64 / QUANTA_PER_MU as f64, q.y as f64 / QUANTA_PER_MU as f64]
    };
    let joined = ObjectId::from_raw(to_lake).unwrap();
    let side = drawn(&r, &mut s, "river.draw", json!({"steps":[[5,40],on(centre.len() / 3)]}));
    call(&r, &mut s, "river.edit", json!({"id":side,"mouth":"last","ends":{"last":{"joins":to_lake}}})).unwrap();
    call(&r, &mut s, "river.edit", json!({"id":side,"steps":[{"move":{"index":1,"x":on(centre.len() / 3 + 1)[0],"y":on(centre.len() / 3 + 1)[1]}}]})).unwrap();
    assert_eq!((mouth(&line(&s, side)), line(&s, side).ends[1]), (LineSide::Last, LineEnd::Joins(joined)), "a nudge along the river dropped the join");
    call(&r, &mut s, "river.edit", json!({"id":side,"steps":[{"move":{"index":1,"x":5,"y":90}}]})).unwrap();
    assert_eq!(line(&s, side).ends[1], LineEnd::Free, "an end moved off the river still joins it");
    // A map with no land has no coast: nothing is at water, and the first step is the mouth.
    let mut bare = session();
    let none = drawn(&r, &mut bare, "river.draw", json!({"steps":[[500,500],[600,500]]}));
    assert_eq!((mouth(&line(&bare, none)), line(&bare, none).ends), (LineSide::First, [LineEnd::Free, LineEnd::Free]));
    // Set by hand, the mouth and ends are kept as given.
    call(&r, &mut bare, "river.edit", json!({"id":none,"mouth":"last","ends":{"first":"coast","last":{"joins":out}}})).unwrap_err();
    call(&r, &mut bare, "river.edit", json!({"id":none,"mouth":"last","ends":{"first":"coast"}})).unwrap();
    assert_eq!((mouth(&line(&bare, none)), line(&bare, none).ends), (LineSide::Last, [LineEnd::Coast, LineEnd::Free]));
}

#[test]
fn an_edit_keeps_the_id_preset_and_seed_unless_it_changes_them() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = island();
    let river = drawn(&r, &mut s, "river.draw", json!({"steps":[[20,50],[60,40],[150,50]],"seed":11}));
    let start = line(&s, river);
    let count = |s: &Session| s.map().unwrap().objects().len();
    let objects = count(&s);
    for edit in [
        json!({"insert":{"at":1,"x":40,"y":60}}),
        json!({"move":{"index":2,"x":70,"y":35}}),
        json!({"delete":{"index":1}}),
        json!({"insert":{"at":3,"x":170,"y":60}}),
    ] {
        let before = line(&s, river);
        call(&r, &mut s, "river.edit", json!({"id":river,"steps":[edit]})).unwrap();
        let after = line(&s, river);
        assert_ne!(after.steps, before.steps, "{edit} did not change the steps");
        assert_eq!((&after.shape, after.seed), (&before.shape, before.seed), "{edit} changed the preset, mouth or seed");
        assert_eq!(count(&s), objects, "{edit} added or removed an object");
    }
    // One setting changes; the others and the seed stay.
    call(&r, &mut s, "river.edit", json!({"id":river,"preset":{"amplitude":7}})).unwrap();
    let (LineShape::River { preset: was, .. }, LineShape::River { preset: now, .. }) = (&start.shape, &line(&s, river).shape) else { panic!("not rivers") };
    assert_ne!(now.amplitude_mu, was.amplitude_mu);
    assert_eq!((now.wavelength_mu, now.mouth_width_mu, now.taper, now.jaggedness), (was.wavelength_mu, was.mouth_width_mu, was.taper, was.jaggedness));
    assert_eq!(line(&s, river).seed, start.seed);
    // A new class brings its look and name where the route still has the old class's (a road made
    // a sea route looks like one); a style or name set by hand stays.
    let road = drawn(&r, &mut s, "route.draw", json!({"class":"road","steps":[[10,10],[90,90]]}));
    let sea = drawn(&r, &mut s, "route.draw", json!({"class":"sea_route","steps":[[10,20],[90,100]]}));
    let look = |s: &Session, id: u64| match line(s, id).shape {
        LineShape::Route { class, style, .. } => (class, style, s.map().unwrap().object(ObjectId::from_raw(id).unwrap()).unwrap().name().to_owned()),
        LineShape::River { .. } => panic!("not a route"),
    };
    let road_look = look(&s, road);
    call(&r, &mut s, "route.edit", json!({"id":road,"class":"sea_route"})).unwrap();
    assert_eq!(look(&s, road), look(&s, sea), "a road made a sea route does not look like one");
    call(&r, &mut s, "route.edit", json!({"id":road,"class":"road"})).unwrap();
    assert_eq!(look(&s, road), road_look, "a sea route made a road again does not look like one");
    call(&r, &mut s, "route.edit", json!({"id":road,"style":{"casing":3,"fill":2},"name":"King's Way"})).unwrap();
    let hand = look(&s, road);
    assert_eq!(hand.0, road_look.0, "changing the style changed the class");
    call(&r, &mut s, "route.edit", json!({"id":road,"class":"trail"})).unwrap();
    let now = look(&s, road);
    assert_ne!(now.0, hand.0);
    assert_eq!((now.1, now.2), (hand.1, hand.2), "a class change dropped a style or name set by hand");
    assert_eq!(line(&s, road).seed, {
        let mut t = s.clone();
        call(&r, &mut t, "route.edit", json!({"id":road,"name":"Old Road"})).unwrap();
        line(&t, road).seed
    });
}

#[test]
fn a_reseed_changes_only_the_seed_and_so_the_meanders() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = island();
    let a = drawn(&r, &mut s, "river.draw", json!({"steps":[[20,50],[60,40],[150,50]],"seed":1}));
    let b = drawn(&r, &mut s, "river.draw", json!({"steps":[[20,20],[150,20]],"seed":1}));
    let before = [line(&s, a), line(&s, b)];
    call(&r, &mut s, "river.reseed", json!({"ids":[a,b]})).unwrap();
    let after = [line(&s, a), line(&s, b)];
    for (was, now) in before.iter().zip(&after) {
        assert_ne!(now.seed, was.seed, "a reseed kept the seed");
        assert_eq!(&Line { seed: was.seed, ..now.clone() }, was, "a reseed changed more than the seed");
        assert_ne!(river(now).centreline, river(was).centreline, "the new seed gave the same meanders");
    }
    // Two rivers reseeded together wind apart.
    assert_ne!(after[0].seed, after[1].seed);
}

#[test]
fn a_locked_line_or_layer_refuses_every_line_command() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = island();
    let river = drawn(&r, &mut s, "river.draw", json!({"steps":[[50,50],[150,50]]}));
    let road = drawn(&r, &mut s, "route.draw", json!({"class":"road","steps":[[10,10],[90,90]]}));
    let lock_object = |map: &fantasymapcraft_doc::Map, raw: u64| {
        let id = ObjectId::from_raw(raw).unwrap();
        let mut content = map.object(id).unwrap().content().clone();
        content.locked = true;
        map.with_object(id, content, &mut Bookkeeping::default()).unwrap()
    };
    for target in ["object", "layer", "core"] {
        let map = s.map().unwrap();
        let map = match target {
            "object" => lock_object(&lock_object(map, river), road),
            "layer" => {
                let water = map.layer(CoreKind::WorldWater).unwrap().insert_into;
                let places = map.layer(CoreKind::WorldPlaces).unwrap().insert_into;
                map.with_locked(LayerTarget::Node(water), true).unwrap().with_locked(LayerTarget::Node(places), true).unwrap()
            }
            _ => map.with_locked(LayerTarget::Core(CoreKind::WorldWater), true).unwrap().with_locked(LayerTarget::Core(CoreKind::WorldPlaces), true).unwrap(),
        };
        let mut commands = vec![
            ("river.edit", json!({"id":river,"steps":[{"move":{"index":0,"x":40,"y":40}}]})),
            ("river.edit", json!({"id":river,"preset":{"taper":0.1}})),
            ("river.reseed", json!({"ids":[river]})),
            ("route.edit", json!({"id":road,"class":"trail"})),
        ];
        if target != "object" {
            commands.push(("river.draw", json!({"steps":[[10,10],[20,20]]})));
            commands.push(("route.draw", json!({"class":"road","steps":[[10,10],[20,20]]})));
        }
        for caller in [Caller::Ui, Caller::Cli, Caller::Mcp, Caller::Agent] {
            for (name, params) in &commands {
                let mut s = Session::with_map(map.clone(), None).unwrap();
                let before = hash(&s);
                let refused = r.invoke(&mut s, name, params.clone(), &Authority::without_files(caller), &CancelToken::new(), &NoProgress).unwrap_err();
                assert!(refused.message().english().contains("locked"), "{name} under a locked {target} was refused without naming the lock");
                assert_eq!(hash(&s), before);
            }
        }
    }
}

#[test]
fn hostile_line_values_are_refused_before_any_work() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = island();
    let river = drawn(&r, &mut s, "river.draw", json!({"steps":[[50,50],[150,50]]}));
    let road = drawn(&r, &mut s, "route.draw", json!({"class":"road","steps":[[10,10],[90,90]]}));
    let before = hash(&s);
    let long_name = "n".repeat(257);
    let many: Vec<[f64; 2]> = (0..4097).map(|i| [f64::from(i), 0.0]).collect();
    let edits: Vec<Value> = (0..1025).map(|_| json!({"delete":{"index":0}})).collect();
    // Refused by the parameter checks, before `run`.
    for (name, params) in [
        ("river.draw", json!({"steps":[[0,0]]})),
        ("river.draw", json!({"steps":many})),
        ("river.draw", json!({"steps":[[1e308,0],[0,0]]})),
        ("river.draw", json!({"steps":[[0,0],[10,0]],"preset":{"amplitude":-1,"wavelength":10,"mouth_width":1,"taper":0.5,"jaggedness":0.5}})),
        ("river.draw", json!({"steps":[[0,0],[10,0]],"preset":{"amplitude":1,"wavelength":0,"mouth_width":1,"taper":0.5,"jaggedness":0.5}})),
        ("river.draw", json!({"steps":[[0,0],[10,0]],"preset":{"amplitude":1,"wavelength":10,"mouth_width":1e9,"taper":0.5,"jaggedness":0.5}})),
        ("river.draw", json!({"steps":[[0,0],[10,0]],"preset":{"amplitude":1,"wavelength":10,"mouth_width":1,"taper":2,"jaggedness":0.5}})),
        ("river.draw", json!({"steps":[[0,0],[10,0]],"name":long_name})),
        ("river.edit", json!({"id":river})),
        ("river.edit", json!({"id":river,"steps":edits})),
        ("river.edit", json!({"id":river,"preset":{"jaggedness":-0.5}})),
        (
            "river.draw",
            json!({"steps":[[0,0],[10,0]],"preset":{"amplitude":1,"wavelength":10,"mouth_width":1,"taper":0.5,"jaggedness":0.5,"irregularity":1.5}}),
        ),
        ("river.edit", json!({"id":river,"preset":{"irregularity":-0.5}})),
        ("river.edit", json!({"id":river,"ends":{"first":{"joins":0}}})),
        ("river.edit", json!({"id":0,"name":"x"})),
        ("river.reseed", json!({"ids":[]})),
        ("river.reseed", json!({"ids":[river,river]})),
        ("route.draw", json!({"class":"road","steps":[[0,0],[10,0]],"style":{"casing":-1,"fill":1}})),
        ("route.draw", json!({"class":"road","steps":[[0,0],[10,0]],"style":{"casing":1,"fill":1,"dash":{"width":0.5,"on":0,"off":1}}})),
        ("route.draw", json!({"class":"road","steps":[[0,0],[10,0]],"style":{"casing":1e6,"fill":1}})),
        ("route.edit", json!({"id":road})),
        ("route.edit", json!({"id":road,"width":0})),
        ("route.edit", json!({"id":road,"width":4,"style":{"casing":3,"fill":1}})),
        ("route.edit", json!({"id":road,"steps":[{"move":{"index":0,"x":-1e300,"y":0}}]})),
    ] {
        let refused = call(&r, &mut s, name, params.clone()).unwrap_err();
        assert!(matches!(refused.error, ToolError::BadParams { .. }), "{name} {params} was not refused by its checks: {refused:?}");
    }
    // Values JSON cannot carry are refused by the same checks.
    let nan = DrawRiver {
        steps: vec![[f64::NAN, 0.0], [1.0, 0.0]],
        preset: None,
        seed: None,
        ends: None,
        colours: Default::default(),
        name: None,
        core: None,
        layer: None,
    };
    assert!(nan.check().is_err());
    let preset = fantasymapcraft_tools::river::PresetChange { amplitude: Some(f64::INFINITY), ..Default::default() };
    assert!(DrawRiver { steps: vec![[0.0, 0.0], [1.0, 0.0]], preset: Some(preset), ..nan.clone() }.check().is_err());
    let preset = fantasymapcraft_tools::river::PresetChange { irregularity: Some(f64::NAN), ..Default::default() };
    assert!(DrawRiver { steps: vec![[0.0, 0.0], [1.0, 0.0]], preset: Some(preset), ..nan.clone() }.check().is_err());
    // Refused by `run`, before anything is staged: the wrong kind, steps past the map or the
    // budget, a step index past the end, an end joining itself or a realm, one step left.
    let realm = call(&r, &mut s, "realm.draw", json!({"name":"Avalon","colour":"realm_1","rings":[[[0,0],[50,0],[50,50]]]})).unwrap().value["ids"]["object"]
        .as_u64()
        .unwrap();
    let before_realm = hash(&s);
    assert_ne!(before_realm, before);
    for (name, params) in [
        ("river.edit", json!({"id":road,"preset":{"taper":0.1}})),
        ("route.edit", json!({"id":river,"class":"trail"})),
        ("river.reseed", json!({"ids":[road]})),
        ("river.draw", json!({"steps":[[0,0],[2e6,0]]})),
        ("river.draw", json!({"steps":[[0,0],[0,0]]})),
        ("river.draw", json!({"steps":[[0,0],[50000,0]],"preset":{"amplitude":0.2,"wavelength":1,"mouth_width":1,"taper":0.5,"jaggedness":0.5}})),
        ("river.edit", json!({"id":river,"steps":[{"move":{"index":2,"x":1,"y":1}}]})),
        ("river.edit", json!({"id":river,"steps":[{"delete":{"index":0}}]})),
        ("river.edit", json!({"id":river,"ends":{"last":{"joins":river}}})),
        ("route.edit", json!({"id":road,"ends":{"last":{"joins":realm}}})),
        ("route.draw", json!({"class":"road","steps":[[0,0],[10,0]],"core":"world.terrain"})),
    ] {
        call(&r, &mut s, name, params.clone()).unwrap_err();
        assert_eq!(hash(&s), before_realm, "{name} {params} changed the map");
    }
    // Steps that fall on one grid point, or turn straight back, are refused by name.
    for (name, params, says) in [
        ("river.draw", json!({"steps":[[0,0],[0.0001,0],[10,0]]}), "same point"),
        ("river.draw", json!({"steps":[[0,0],[10,0],[0,0]]}), "straight back"),
        ("route.draw", json!({"class":"trail","steps":[[0,0],[10,0],[5,0]]}), "straight back"),
        ("river.edit", json!({"id":river,"steps":[{"insert":{"at":1,"x":50.0002,"y":50}}]}), "same point"),
        ("route.edit", json!({"id":road,"steps":[{"insert":{"at":2,"x":50,"y":50}}]}), "straight back"),
    ] {
        let refused = call(&r, &mut s, name, params.clone()).unwrap_err();
        assert!(refused.message().english().contains(says), "{name} {params}: {}", refused.message().english());
        assert_eq!(hash(&s), before_realm, "{name} {params} changed the map");
    }
    // Battle maps have no layer for lines, and the commands say so of themselves.
    let mut battle = Session::new();
    call(&r, &mut battle, "map.new", json!({"kind":"battle"})).unwrap();
    for (name, params) in [("river.draw", json!({"steps":[[0,0],[10,0]]})), ("route.draw", json!({"class":"road","steps":[[0,0],[10,0]]}))] {
        let refused = call(&r, &mut battle, name, params).unwrap_err();
        assert!(matches!(refused.error, ToolError::WrongMode { .. }), "{name} on a battle map: {refused:?}");
    }
}

#[test]
fn new_rivers_get_the_newest_recipe_and_edits_and_reseeds_keep_a_rivers_recipe() {
    use fantasymapcraft_lines::RECIPE_VERSION;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = island();
    let recipe = |s: &Session, id: u64| match line(s, id).shape {
        LineShape::River { recipe_version, preset, .. } => (recipe_version, preset.irregularity),
        LineShape::Route { .. } => panic!("not a river"),
    };
    // A new river: the newest recipe, the natural irregularity unless given.
    let natural = drawn(&r, &mut s, "river.draw", json!({"steps":[[50,50],[150,50]]}));
    let given = drawn(
        &r,
        &mut s,
        "river.draw",
        json!({"steps":[[50,60],[150,60]],"preset":{"amplitude":2,"wavelength":10,"mouth_width":1.5,"taper":0.2,"jaggedness":0,"irregularity":0.2}}),
    );
    assert_eq!(recipe(&s, natural), (RECIPE_VERSION, fantasymapcraft_tools::river::NATURAL_IRREGULARITY));
    assert_eq!(recipe(&s, given), (RECIPE_VERSION, 0.2));
    // A river stored by recipe 1, as rivers drawn before LI1b were.
    let id = ObjectId::from_raw(natural).unwrap();
    let mut content = s.map().unwrap().object(id).unwrap().content().clone();
    if let Payload::Line(Line { shape: LineShape::River { recipe_version, preset, .. }, .. }) = &mut content.payload {
        *recipe_version = 1;
        preset.irregularity = 0.0;
    }
    let map = s.map().unwrap().with_object(id, content, &mut Bookkeeping::default()).unwrap();
    let mut s = Session::with_map(map, None).unwrap();
    for (name, params) in [
        ("river.edit", json!({"id":natural,"steps":[{"move":{"index":0,"x":45,"y":50}}]})),
        ("river.edit", json!({"id":natural,"preset":{"amplitude":6,"irregularity":0}})),
        ("river.reseed", json!({"ids":[natural, given],"seed":9})),
        ("river.edit", json!({"id":given,"preset":{"irregularity":0.9}})),
    ] {
        call(&r, &mut s, name, params.clone()).unwrap();
        assert_eq!(recipe(&s, natural).0, 1, "{params} changed the old river's recipe");
        assert_eq!(recipe(&s, given).0, RECIPE_VERSION, "{params} changed the new river's recipe");
    }
    assert_eq!(recipe(&s, given).1, 0.9);
    // Recipe 1 has no irregularity: asking for one is refused by name, with nothing changed.
    let before = hash(&s);
    let refused = call(&r, &mut s, "river.edit", json!({"id":natural,"preset":{"irregularity":0.5}})).unwrap_err();
    assert!(refused.message().english().contains("irregularity"), "{}", refused.message().english());
    assert_eq!(hash(&s), before);
}

#[test]
fn new_routes_are_smooth_and_curve_edits_change_drawing_and_undo_to_the_same_hash() {
    use fantasymapcraft_doc::RouteCurve;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    for class in ["road", "trail", "sea_route"] {
        let id = drawn(&r, &mut s, "route.draw", json!({"class": class, "steps": [[-80,0],[0,60],[80,0]]}));
        assert!(matches!(line(&s, id).shape, LineShape::Route { curve: Some(RouteCurve::Smooth), .. }));
        let before = hash(&s);
        let smooth = drawing(&s, id);
        call(&r, &mut s, "route.edit", json!({"id":id,"curve":"straight"})).unwrap();
        assert_ne!(drawing(&s, id), smooth);
        assert_ne!(hash(&s), before);
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(hash(&s), before);
        assert_eq!(drawing(&s, id), smooth);
        // Whole-object movement retains the curve and moves every clicked point.
        let old = line(&s, id);
        call(&r, &mut s, "object.move", json!({"ids":[id],"offset":[10,15]})).unwrap();
        let moved = line(&s, id);
        assert_eq!(moved.shape, old.shape);
        assert!(old.steps.iter().zip(&moved.steps).all(|(a, b)| b.x > a.x && b.y > a.y));
    }
}

fn drawing(s: &Session, id: u64) -> fantasymapcraft_lines::Route {
    let l = line(s, id);
    let LineShape::Route { style, .. } = &l.shape else { panic!() };
    fantasymapcraft_lines::curved_route(
        &l.steps,
        fantasymapcraft_derive::build::route_smooth(&l),
        &fantasymapcraft_derive::build::route_style(style),
        &s.map().unwrap().meta().limits,
        &fantasymapcraft_tools::line::budget(),
    )
    .unwrap()
}

#[test]
fn selection_hits_the_drawn_curve_and_not_the_control_polygon() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let id = drawn(&r, &mut s, "route.draw", json!({"class":"road","steps":[[-100,0],[0,100],[100,0]]}));
    let l = line(&s, id);
    let spans = fantasymapcraft_derive::build::route_spans(&l, &s.map().unwrap().meta().limits, &fantasymapcraft_tools::line::budget()).unwrap();
    let straight = &l.steps[..2];
    let point = spans[0].iter().max_by_key(|&&p| fantasymapcraft_lines::junction::nearest(straight, p).unwrap().d2).unwrap();
    let xy = [point.x as f64 / QUANTA_PER_MU as f64, point.y as f64 / QUANTA_PER_MU as f64];
    let at = call(&r, &mut s, "object.at", json!({"x":xy[0],"y":xy[1],"tolerance_mu":0})).unwrap().value;
    assert!(at.to_string().contains(&format!("\"id\":{id}")), "curve is selectable: {at}");
    call(&r, &mut s, "route.edit", json!({"id":id,"curve":"straight"})).unwrap();
    let at = call(&r, &mut s, "object.at", json!({"x":xy[0],"y":xy[1],"tolerance_mu":0})).unwrap().value;
    assert!(!at.to_string().contains(&format!("\"id\":{id}")), "control polygon should not hit away from its band: {at}");
}

#[test]
fn forwarded_style_and_preset_refusals_keep_the_lower_layer_key_and_arguments() {
    use fantasymapcraft_base::Mu;
    use fantasymapcraft_lines::{RiverPreset, RouteStyle};

    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let style = RouteStyle { casing: Mu(-1.0), ..RouteStyle::ROAD };
    let preset = RiverPreset {
        amplitude: Mu(-1.0),
        wavelength: Mu(10.0),
        mouth_width: Mu(1.0),
        taper: 0.5,
        jaggedness: 0.5,
        seed: fantasymapcraft_base::Seed(0),
        irregularity: 0.0,
        recipe: fantasymapcraft_lines::RECIPE_VERSION,
    };
    for (command, params, expected) in [
        ("route.draw", json!({"class":"road","steps":[[0,0],[10,0]],"style":{"casing":-1,"fill":1}}), style.check().unwrap_err().message()),
        (
            "river.draw",
            json!({"steps":[[0,0],[10,0]],"preset":{"amplitude":-1,"wavelength":10,"mouth_width":1,"taper":0.5,"jaggedness":0.5}}),
            preset.check().unwrap_err().message(),
        ),
    ] {
        let refused = call(&r, &mut s, command, params).unwrap_err();
        let ToolError::BadParams { detail } = refused.error else { panic!("{refused:?}") };
        assert_eq!(detail.key(), expected.key(), "{command}");
        assert_eq!(detail.args().collect::<Vec<_>>(), expected.args().collect::<Vec<_>>(), "{command}");
    }
}

/// A road or river drawn with no style of its own keeps its share of a large map, so it does not
/// vanish there. A road drawn when styles did not follow the map (as written for 512 map units)
/// keeps its widths through an edit, and still changes its look with its class.
#[test]
fn roads_and_rivers_with_no_style_are_as_wide_as_suits_the_map() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let widths = |half: u32| {
        let mut s = Session::new();
        call(&r, &mut s, "map.new", json!({"kind":"world","half_extent_mu":half})).unwrap();
        let road = drawn(&r, &mut s, "route.draw", json!({"class":"road","steps":[[10,10],[90,90]]}));
        let river = drawn(&r, &mut s, "river.draw", json!({"steps":[[10,30],[90,110]]}));
        let LineShape::Route { style, .. } = line(&s, road).shape else { panic!("not a route") };
        let LineShape::River { preset, .. } = line(&s, river).shape else { panic!("not a river") };
        (style, [style.casing_mu, style.fill_mu, preset.mouth_width_mu, preset.wavelength_mu, preset.amplitude_mu])
    };
    let ((written, small), (_, large)) = (widths(256), widths(1024));
    for (s, l) in small.iter().zip(large) {
        assert!((l / s - 4.0).abs() < 1e-9, "four times the map, four times as wide: {s} and {l}");
    }

    let mut s = session();
    let old = json!({"casing":written.casing_mu,"fill":written.fill_mu});
    let road = drawn(&r, &mut s, "route.draw", json!({"class":"road","style":old,"steps":[[10,10],[90,90]]}));
    let was = line(&s, road).shape;
    call(&r, &mut s, "route.edit", json!({"id":road,"name":"Old Road","steps":[{"move":{"index":0,"x":12,"y":10}}]})).unwrap();
    assert_eq!(line(&s, road).shape, was, "an edit that leaves the class leaves the widths");
    let sea = drawn(&r, &mut s, "route.draw", json!({"class":"sea_route","steps":[[10,20],[90,100]]}));
    call(&r, &mut s, "route.edit", json!({"id":road,"class":"sea_route"})).unwrap();
    assert_eq!(line(&s, road).shape, line(&s, sea).shape);
}

/// A town's streets are measured as its houses are: as wide on a larger City map, the main street
/// widest; a street made an alley takes the alley's width and name.
#[test]
fn a_towns_streets_keep_their_width_on_a_map_of_any_size() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let width = |s: &Session, id: u64| match s.map().unwrap().object(ObjectId::from_raw(id).unwrap()).unwrap().payload() {
        Payload::Line(Line { shape: LineShape::Route { style, .. }, .. }) => (style.casing_mu, style.fill_mu),
        _ => panic!("not a route"),
    };
    let drawn = |half: u32| {
        let mut s = Session::new();
        call(&r, &mut s, "map.new", json!({"kind":"city","half_extent_mu":half})).unwrap();
        let ids = ["main_street", "street", "alley"]
            .map(|class| call(&r, &mut s, "route.draw", json!({"class":class,"steps":[[0,0],[200,0]]})).unwrap().value["ids"]["object"].as_u64().unwrap());
        (ids.map(|id| width(&s, id)), ids, s)
    };
    let ([main, street, alley], ids, mut s) = drawn(1024);
    assert!(main > street && street > alley && alley.0 > alley.1 && alley.1 > 0.0, "{main:?} {street:?} {alley:?}");
    assert_eq!(drawn(4096).0, [main, street, alley]);
    call(&r, &mut s, "route.edit", json!({"id":ids[1],"class":"alley"})).unwrap();
    assert_eq!(width(&s, ids[1]), alley);
    assert_eq!(s.map().unwrap().object(ObjectId::from_raw(ids[1]).unwrap()).unwrap().content().name, "Alley");
}

/// D272: a road given a width is its class's style as much wider, drawn or changed, and keeps the width when its class
/// changes; a new river's settings left out are a natural river's on that map.
#[test]
fn a_road_takes_a_width_and_a_river_the_settings_given() {
    use fantasymapcraft_doc::LineShape;
    use fantasymapcraft_tools::{river, route};
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let shape = |s: &Session, id: u64| {
        let map = s.map().unwrap();
        let Payload::Line(l) = map.object(ObjectId::from_raw(id).unwrap()).unwrap().payload().clone() else { panic!("not a line") };
        l.shape
    };
    let style = |s: &Session, id: u64| {
        let LineShape::Route { style, .. } = shape(s, id) else { panic!("not a route") };
        style
    };
    let steps = json!([[0, 0], [100, 0]]);
    let draw = |s: &mut Session, name: &str, more: Value| {
        let mut params = json!({ "steps": steps });
        params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        call(&r, s, name, params).unwrap().value["ids"]["object"].as_u64().unwrap()
    };
    let (usual, wide) = (draw(&mut s, "route.draw", json!({"class":"road"})), draw(&mut s, "route.draw", json!({"class":"road","width":20})));
    let (a, b) = (style(&s, usual), style(&s, wide));
    let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
    assert!(near(route::width_of(&b), 20.0) && near(b.fill_mu / b.casing_mu, a.fill_mu / a.casing_mu));
    assert!(near(route::width_of(&a), route::usual_width(s.map().unwrap(), fantasymapcraft_doc::RouteClass::Road)));
    call(&r, &mut s, "route.edit", json!({"id":usual,"width":20})).unwrap();
    assert!(near(style(&s, usual).fill_mu, b.fill_mu));
    call(&r, &mut s, "route.edit", json!({"id":wide,"class":"trail"})).unwrap();
    let trail = style(&s, wide);
    assert!(trail.dash.is_some() && near(route::width_of(&trail), 20.0), "a trail as wide as the road was: {trail:?}");

    // The least and the most a width may be suit every class.
    for class in ["road", "trail", "sea_route"] {
        for width in [0.01, 1000.0] {
            let id = draw(&mut s, "route.draw", json!({"class":class,"width":width}));
            assert!(near(route::width_of(&style(&s, id)), width), "{class} {width}");
        }
    }

    let natural = draw(&mut s, "river.draw", json!({}));
    let even = draw(&mut s, "river.draw", json!({"preset":{"taper":-1}}));
    let of = |id: u64| {
        let LineShape::River { preset, .. } = shape(&s, id) else { panic!("not a river") };
        preset
    };
    assert_eq!(of(even), fantasymapcraft_doc::RiverPreset { taper: -1.0, ..of(natural) });
    assert!(near(of(natural).mouth_width_mu, river::usual_width(s.map().unwrap())));
}

#[test]
fn a_rivers_width_is_taken_by_the_name_a_roads_has() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let draw = |s: &mut Session, preset: Value| call(&r, s, "river.draw", json!({"steps":[[0,0],[40,10]],"seed":1,"preset":preset}));
    let mut same = s.clone();
    draw(&mut s, json!({"width":3})).unwrap();
    draw(&mut same, json!({"mouth_width":3})).unwrap();
    assert_eq!(hash(&s), hash(&same));
    assert!(draw(&mut s, json!({"width":3,"mouth_width":3})).is_err());
}

/// A class goes to all the routes among the lines, as `route.edit` gives it to one: the bridges and the width of the class they get, in one
/// undo step; none of them a route, it is refused.
#[test]
fn several_roads_take_one_class_in_one_step() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut together = island();
    let river = drawn(&r, &mut together, "river.draw", json!({ "steps": [[2, 20], [38, 21]] }));
    let road = |s: &mut Session, class: &str, x: f64| drawn(&r, s, "route.draw", json!({ "class": class, "steps": [[x, 2], [x + 1.0, 20], [x, 38]] }));
    let roads = [road(&mut together, "road", 12.0), road(&mut together, "sea_route", 28.0)];
    let mut apart = together.clone();
    let steps = together.history().undo_steps().count();
    let done = call(&r, &mut together, "route.restyle", json!({ "ids": [river, roads[0], roads[1]], "class": "trail" })).unwrap().value;
    assert_eq!((&done["class"], together.history().undo_steps().count()), (&json!(2), steps + 1), "{done}");
    for id in roads {
        call(&r, &mut apart, "route.edit", json!({ "id": id, "class": "trail" })).unwrap();
    }
    assert_eq!(hash(&together), hash(&apart), "each as its own command makes it");
    // A width given with it is the new class's own.
    call(&r, &mut together, "route.restyle", json!({ "ids": roads, "class": "road", "width": 100 })).unwrap();
    let usual = fantasymapcraft_tools::route::usual_width(together.map().unwrap(), fantasymapcraft_doc::RouteClass::Road);
    for id in roads {
        let LineShape::Route { style, .. } = line(&together, id).shape else { panic!("a route") };
        assert!((fantasymapcraft_tools::route::width_of(&style) - usual).abs() < 1e-6 * usual);
    }
    assert!(call(&r, &mut together, "route.restyle", json!({ "ids": [river], "class": "road" })).is_err());
}

/// `route.restyle` gives several rivers and roads what `river.edit` and `route.edit` give one: each setting to those that have it,
/// said to how many, in one undo step, and nothing where one of them is refused.
#[test]
fn several_lines_are_restyled_as_one_by_one_in_one_step() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let lines = |s: &mut Session| {
        let river = |s: &mut Session, y: f64| drawn(&r, s, "river.draw", json!({ "steps": [[2, y], [20, y + 1.0], [38, y]] }));
        let road = |s: &mut Session, class: &str, x: f64| drawn(&r, s, "route.draw", json!({ "class": class, "steps": [[x, 2], [x + 1.0, 20], [x, 38]] }));
        [river(s, 10.0), river(s, 25.0), road(s, "road", 12.0), road(s, "trail", 28.0), road(s, "sea_route", 34.0)]
    };
    let (mut together, mut apart) = (island(), island());
    let ids = lines(&mut together);
    assert_eq!(ids, lines(&mut apart));
    let before = together.map().unwrap().semantic_hash();
    let steps = together.history().undo_steps().count();
    let done = call(&r, &mut together, "route.restyle", json!({ "ids": ids, "width": 150, "even": true, "bank": 0.5, "bridges": 2 })).unwrap().value;
    assert_eq!((&done["width"], &done["even"], &done["bank"], &done["bridges"]), (&json!(5), &json!(2), &json!(2), &json!(2)), "{done}");
    assert_eq!(together.history().undo_steps().count(), steps + 1);

    let map = apart.map().unwrap().clone();
    for (i, id) in ids.iter().enumerate() {
        let of = |class| fantasymapcraft_tools::route::usual_width(&map, class) * 150.0 / 100.0;
        use fantasymapcraft_doc::RouteClass as C;
        match i {
            0 | 1 => {
                let mouth = fantasymapcraft_tools::river::usual_width(&map) * 150.0 / 100.0;
                call(&r, &mut apart, "river.edit", json!({ "id": id, "preset": { "mouth_width": mouth, "taper": -1, "bank": 0.5 } })).unwrap();
            }
            4 => drop(call(&r, &mut apart, "route.edit", json!({ "id": id, "width": of(C::SeaRoute) })).unwrap()),
            _ => {
                let class = if i == 2 { C::Road } else { C::Trail };
                call(&r, &mut apart, "route.edit", json!({ "id": id, "width": of(class), "bridges": [{ "size": 2 }] })).unwrap();
            }
        }
    }
    for id in ids {
        let (a, b) = (line(&together, id), line(&apart, id));
        assert_eq!((a.shape, a.bridges, a.steps), (b.shape, b.bridges, b.steps), "each as its own command makes it");
    }
    call(&r, &mut together, "history.undo", json!({})).unwrap();
    assert_eq!(together.map().unwrap().semantic_hash(), before);

    // A setting none of them has, and one of them locked: refused, and nothing changed.
    for bad in [json!({ "ids": [ids[2]], "bank": 1 }), json!({ "ids": [ids[4], ids[0]], "bridges": 2 }), json!({ "ids": [ids[0], ids[0]], "width": 90 })] {
        assert!(call(&r, &mut together, "route.restyle", bad.clone()).is_err(), "{bad}");
    }
    call(&r, &mut together, "object.set_locked", json!({ "ids": [ids[3]], "locked": true })).unwrap();
    let locked = together.map().unwrap().semantic_hash();
    assert!(call(&r, &mut together, "route.restyle", json!({ "ids": ids, "width": 150 })).is_err());
    assert_eq!(together.map().unwrap().semantic_hash(), locked, "none is changed when one cannot be");
}

/// Roads whose bridges are given a size say why none is drawn, where none is: a narrow river has a ford, and a road by itself crosses nothing. With
/// a bridge there is nothing to say.
#[test]
fn a_road_says_why_it_has_no_bridge() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = crate::river::vale();
    let notices = |s: &mut Session, road: u64| -> Vec<String> {
        let out = call(&r, s, "route.restyle", json!({ "ids": [road], "bridges": 2 })).unwrap();
        out.notices.iter().map(|n| n.english()).filter(|n| n.contains("No bridge")).collect()
    };
    let road = drawn(&r, &mut s, "route.draw", json!({ "class": "road", "steps": [[-300, 0], [300, 0]] }));
    assert!(notices(&mut s, road)[0].contains("no river"));
    let river =
        drawn(&r, &mut s, "river.draw", json!({ "steps": [[0, -300], [0, 300]], "seed": 1, "preset": { "amplitude": 0, "mouth_width": 0.3, "taper": -1 } }));
    assert!(notices(&mut s, road)[0].contains("ford"), "{:?}", notices(&mut s, road));
    call(&r, &mut s, "river.edit", json!({ "id": river, "preset": { "mouth_width": 40 } })).unwrap();
    assert_eq!(notices(&mut s, road), Vec::<String>::new());
}

/// Rivers and roads are told as the commands that change them take them, their steps by the index the step edits count: sent back as it is,
/// it changes nothing, also where an end or a bridge names a river that is gone.
#[test]
fn rivers_and_roads_are_told_as_the_commands_that_change_them_take_them() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = island();
    let main = drawn(&r, &mut s, "river.draw", json!({"steps":[[50,5],[52,50],[50,140]],"seed":3,"name":"Main"}));
    let stream =
        drawn(&r, &mut s, "river.draw", json!({"steps":[[10,30],[30,45],[52,50]],"seed":4,"ends":{"last":{"joins":main}},"preset":{"taper":0.2,"bank":0.5}}));
    let road = drawn(&r, &mut s, "route.draw", json!({"class":"road","steps":[[5,70],[45,72],[95,70]],"bridges":[{"size":2},{"river":main,"size":"none"}]}));
    let trail = json!({"class":"trail","steps":[[45,95],[40,85],[45,72]],"ends":{"last":{"route":{"id":road,"reach":5}}},"curve":"straight"});
    let trail = drawn(&r, &mut s, "route.draw", trail);
    let told = |s: &mut Session, id: u64| call(&r, s, "object.describe", json!({"id":id})).unwrap().value;
    let all = [(main, "river.edit"), (stream, "river.edit"), (road, "route.edit"), (trail, "route.edit")];
    let unchanged = |s: &mut Session| {
        for (id, command) in all {
            if s.map().unwrap().object(ObjectId::from_raw(id).unwrap()).is_none() {
                continue;
            }
            let v = told(s, id);
            tells_all(command, &v["settings"], &["steps", "width"]);
            let before = hash(s);
            call(&r, s, command, v["settings"].clone()).unwrap_or_else(|e| panic!("{command} {}: {}", v["settings"], e.message().english()));
            assert_eq!(hash(s), before, "{command} {}", v["settings"]);
        }
    };
    unchanged(&mut s);
    assert_eq!(told(&mut s, stream)["settings"]["ends"]["last"], json!({"joins":main}));
    assert!(told(&mut s, trail)["settings"]["ends"]["last"]["junction"]["id"].is_u64());
    assert_eq!(told(&mut s, road)["settings"]["bridges"], json!([{"size":2.0}, {"river":main,"size":"none"}]));

    // A step is moved by the index it is told at.
    let steps = told(&mut s, road)["steps"].as_array().unwrap().clone();
    let at = steps.iter().position(|p| *p == json!([95.0, 70.0])).unwrap();
    call(&r, &mut s, "route.edit", json!({"id":road,"steps":[{"move":{"index":at,"x":90,"y":60}}]})).unwrap();
    assert_eq!(told(&mut s, road)["steps"][at], json!([90.0, 60.0]));

    call(&r, &mut s, "object.delete", json!({"ids":[main]})).unwrap();
    unchanged(&mut s);

    // A line of more steps than are told is counted.
    let long: Vec<[f64; 2]> = (0..900).map(|i| [f64::from(i) * 0.1, if i % 2 == 0 { 20.0 } else { 21.0 }]).collect();
    let long = drawn(&r, &mut s, "route.draw", json!({"class":"trail","steps":long}));
    let v = told(&mut s, long);
    assert!(v["left_out"]["steps"] == 900 && v.get("steps").is_none(), "{v}");
}
