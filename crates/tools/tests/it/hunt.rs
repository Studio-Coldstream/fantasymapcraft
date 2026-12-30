use super::*;
use std::time::Duration;
pub fn valid_cases() -> Vec<(&'static str, Value)> {
    let ring = serde_json::json!([[0.0, 0.0], [10.0, 0.0], [0.0, 10.0]]);
    let stroke = serde_json::json!({
        "new": { "kind": "mark_group", "core": "world.land" },
        "brush": { "id": "solid-rough", "version": 1 },
        "mode": "add",
        "input": { "device": "mouse", "samples": [{ "t_ms": 0.0, "x": 1.0, "y": 1.0, "scale": 0.5 }, { "t_ms": 16.0, "x": 9.0, "y": 4.0, "scale": 0.5 }] },
    });
    vec![
        // No stroke is offered in these sessions: a restore or discard is refused, by its run.
        ("brush.discard", serde_json::json!({ "tx": 1 })),
        ("brush.list", serde_json::json!({})),
        ("brush.preview", stroke.clone()),
        ("brush.recovered", serde_json::json!({})),
        ("brush.restore", serde_json::json!({ "tx": 1 })),
        ("brush.stroke", stroke),
        ("battle.describe", serde_json::json!({ "at": [10, 10] })),
        ("battle.cave", serde_json::json!({ "tunnel": [[0, 0], [128, 0]], "width": 1, "seed": 1 })),
        ("export.again", serde_json::json!({})),
        ("export.glb", serde_json::json!({ "out": "map.glb", "width": 64 })),
        ("export.pdf", serde_json::json!({ "out": "map.pdf" })),
        ("export.png", serde_json::json!({ "out": "map.png", "width": 256 })),
        ("export.svg", serde_json::json!({ "out": "map.svg", "area": { "x0": 0, "y0": 0, "x1": 10, "y1": 10 } })),
        ("export.vtt", serde_json::json!({ "out": "map.uvtt", "px_per_cell": 8, "area": { "x0": 0, "y0": 0, "x1": 10, "y1": 10 } })),
        ("export.vtt_preview", serde_json::json!({ "area": { "x0": 0, "y0": 0, "x1": 10, "y1": 10 }, "secret_doors": "door" })),
        ("history.redo", serde_json::json!({})),
        ("history.redo_to", serde_json::json!({ "command": 2 })),
        ("history.undo", serde_json::json!({})),
        ("history.undo_to", serde_json::json!({ "command": 2 })),
        ("land.fill_polygon", serde_json::json!({ "rings": [ring] })),
        ("layer.add", serde_json::json!({ "core": "world.land", "name": "Islands" })),
        ("layer.move", serde_json::json!({ "layer": 3, "to": 1 })),
        ("layer.remove", serde_json::json!({ "layer": 7 })),
        ("layer.set_locked", serde_json::json!({ "layer": 3, "on": true })),
        ("layer.set_size_multiplier", serde_json::json!({ "layer": 3, "multiplier": 2.0 })),
        ("layer.set_opacity", serde_json::json!({ "layer": 3, "opacity": 50 })),
        ("layer.set_visible", serde_json::json!({ "core": "world.water", "on": false })),
        ("map.describe", serde_json::json!({})),
        ("map.measure", serde_json::json!({ "steps": [[0, 0], [30, 40], [0, 40]], "closed": true })),
        ("map.new", serde_json::json!({ "kind": "world" })),
        ("map.set_content_scale", serde_json::json!({ "scale": 40.0 })),
        ("map.set_distance", serde_json::json!({ "unit": "miles", "per_mu": 0.5 })),
        ("map.set_scale", serde_json::json!({ "map_scale": 2.0, "symbol_scale": 10.0 })),
        ("look.apply", serde_json::json!({ "pack": "world-parchment", "look": "parchment" })),
        ("look.colours", serde_json::json!({})),
        ("look.drop_colour", serde_json::json!({ "name": "Moss" })),
        ("look.keep_colour", serde_json::json!({ "name": "Moss", "colour": "#6d7c49" })),
        ("look.list", serde_json::json!({})),
        ("look.outline", serde_json::json!({ "style": "names.water", "halo": "thin" })),
        ("look.palette", serde_json::json!({})),
        ("look.recolour", serde_json::json!({ "role": "ground", "colour": "#d0c090" })),
        ("look.text_styles", serde_json::json!({})),
        ("map.save", serde_json::json!({ "out": "map.fmap", "replace": true })),
        ("map.set_title", serde_json::json!({ "title": "Isles" })),
        ("paper.adjust", serde_json::json!({ "age": 0.7, "edge_wear": 0.4, "stains": 0.2, "fold_cols": 2, "seed": 9 })),
        ("paper.adjust_reference", serde_json::json!({ "x": 4.0, "y": 5.0, "width": 60.0, "rotation": -30.0, "opacity": 40, "locked": true })),
        ("paper.place_marks", serde_json::json!({ "over_all": true, "visible": false })),
        ("paper.place_reference", serde_json::json!({ "path": "sketch.png" })),
        ("paper.remove_reference", serde_json::json!({})),
        ("paper.roll", serde_json::json!({ "edges": ["top", "bottom"], "turns": 1.2, "flare": [0.3, 0.1] })),
        ("paper.list", serde_json::json!({})),
        ("paper.set", serde_json::json!({ "pack": "test-engine", "preset": "rough" })),
        ("render.preview", serde_json::json!({ "max_side": 16 })),
        ("settings.set", serde_json::json!({ "key": "appearance.less_motion", "value": true })),
    ]
}

/// A World map with something of every kind, the same with its last steps undone, a town and a dungeon; and calls of every command, each good on
/// one of them.
fn every_kind_of_map() -> (Vec<Session>, Vec<(&'static str, Value)>) {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let id = square(&mut s);
    let symbol = place(&mut s, json!({"slot":"terrain.mountain","x":5,"y":5}));
    let mut undone = s.clone();
    call(&r, &mut undone, "history.undo", json!({})).unwrap();
    call(&r, &mut undone, "history.undo", json!({})).unwrap();
    let new = |s: &mut Session, name: &str, params: Value| call(&r, s, name, params).unwrap().value["ids"]["object"].as_u64().unwrap();
    let river = new(&mut s, "river.draw", json!({"steps":[[5,5],[30,8]],"seed":2}));
    let road = new(&mut s, "route.draw", json!({"class":"road","steps":[[1,1],[9,9]]}));
    // Road networks (R5 LI5a): a road across the first, and one ending on it at a new junction.
    let cross = new(&mut s, "route.draw", json!({"class":"road","steps":[[1,9],[9,1]]}));
    new(&mut s, "route.draw", json!({"class":"road","steps":[[3,20],[3,3.2]],"ends":{"last":{"route":{"id":road,"reach":1}}}}));
    let junction = call(&r, &mut s, "object.list", json!({"core":"world.places"})).unwrap().value["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["kind"] == "junctions")
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let west = new(&mut s, "realm.draw", json!({"name":"West","colour":"realm_1","rings":[[[0,0],[20,0],[20,20],[0,20]]]}));
    let east = new(&mut s, "realm.draw", json!({"name":"East","colour":"realm_2","rings":[[[20,0],[40,0],[40,20],[20,20]]]}));
    let fill = new(&mut s, "scatter.fill", crate::scatter::forest(json!([[[0, 0], [10, 0], [10, 10], [0, 10]]]), 3));
    let spray = crate::scatter::stroke([1.0, 1.0], [9.0, 9.0], 2);
    // A land object of two strokes, for the deep-edit commands and coast queries (P1b-T3).
    let land = |target: Option<u64>, (x, y): (f64, f64), (dx, dy): (f64, f64)| {
        let samples: Vec<Value> = (0..30).map(|i| json!({ "t_ms": 8.0 * i as f64, "x": x + dx * i as f64, "y": y + dy * i as f64, "scale": 0.5 })).collect();
        let mut p = json!({ "brush": { "id": "land-rough", "version": 1 }, "mode": "add", "input": { "device": "mouse", "samples": samples } });
        match target {
            Some(id) => p["target"] = json!(id),
            None => p["new"] = json!({ "kind": "region", "core": "world.land" }),
        }
        p
    };
    let first = call(&r, &mut s, "brush.stroke", land(None, (300.0, 300.0), (1.5, 0.0))).unwrap().value;
    let (coast, under) = (first["ids"]["object"].as_u64().unwrap(), first["stroke"].as_u64().unwrap());
    call(&r, &mut s, "brush.stroke", land(Some(coast), (320.0, 285.0), (0.0, 1.5))).unwrap();
    // R5 V3a: a places layer and a group above the route layer, to rename, reorder and group into.
    let layer = |s: &mut Session, name: &str, group: bool| {
        call(&r, s, "layer.add", json!({"core":"world.places","name":name,"group":group})).unwrap().value["ids"]["layer"].as_u64().unwrap()
    };
    let (upper, folder) = (layer(&mut s, "Upper", false), layer(&mut s, "Folder", true));
    let label = new(&mut s, "label.add", json!({"text":"Harrowmere","style":"names.default","anchor":{"point":[5,5]}}));
    // R5 EX3: a scale bar needs what the map measures.
    call(&r, &mut s, "map.set_distance", json!({"unit":"miles","across":500.0})).unwrap();
    crate::reference::lay(&mut s);
    call(&r, &mut s, "scatter.link", json!({"fill":fill,"role":"avoid","of":{"object":river}})).unwrap();
    // A street lined with houses (R6 C4).
    let mut town = crate::facing::town();
    // On paper, with a colour kept.
    call(&r, &mut town, "paper.set", json!({"pack":"basics","preset":"aged"})).unwrap();
    call(&r, &mut town, "look.keep_colour", json!({"name":"Moss","colour":"#4a6b3a"})).unwrap();
    let lane = crate::facing::street(&mut town, "alley", json!([[-100, 0], [0, 0], [60, 40]]));
    call(&r, &mut town, "houses.row", json!({"street":lane})).unwrap();
    // And a quarter (R6 C7).
    let ward = call(&r, &mut town, "houses.quarter", json!({"outline":[[-100,10],[60,10],[60,90],[-100,90]]})).unwrap().value["quarter"].as_u64().unwrap();
    // And a wall across the lane (R6 C5).
    let wall = call(&r, &mut town, "walls.draw", json!({"steps":[[-50,-80],[-50,80],[-150,80]]})).unwrap().value["wall"].as_u64().unwrap();
    // And a harbour east of it, with a street across on a bridge (R6 C8).
    call(&r, &mut town, "surface.draw", json!({"kind":"water","outline":[[200,-100],[300,-100],[300,100],[200,100]]})).unwrap();
    crate::facing::street(&mut town, "street", json!([[150, -60], [350, -60]]));
    // A Battle map with two rooms sharing a wall, a door on it and a freestanding wall (R7 §3).
    let mut keep = crate::rooms::battle_map();
    call(&r, &mut keep, "battle.room", json!({"corners":crate::rooms::rect(0.0, 0.0, 256.0, 256.0)})).unwrap();
    call(&r, &mut keep, "battle.room", json!({"corners":crate::rooms::rect(256.0, 0.0, 512.0, 256.0)})).unwrap();
    let plan = crate::rooms::plan(&keep).unwrap();
    let shared = plan.walls.iter().find(|w| w.left.is_some() && w.right.is_some()).unwrap().id;
    let free = call(&r, &mut keep, "battle.wall", json!({"steps":[[0, 320], [512, 320]]})).unwrap().value["walls"][0].as_u64().unwrap();
    let door = call(&r, &mut keep, "battle.opening", json!({"wall":shared,"at":64})).unwrap().value["opening"].as_u64().unwrap();
    let kept_rooms = call(&r, &mut keep.clone(), "battle.take_rooms", json!({"rooms":[1]})).unwrap().value["kept"].clone();
    // The same with a look, for what needs its styles.
    let battle = fantasymapcraft_doc::MapKind::Battle;
    let drawn =
        keep.clone().with_look(fantasymapcraft_tools::packs::host_look(battle).unwrap()).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    // And a church and a square, for a key of places to number and a name to point to (R6 C8).
    let church = new(&mut town, "symbol.place", json!({"slot":"town.church","x":-160,"y":-40}));
    let square = new(&mut town, "surface.draw", json!({"kind":"square","outline":[[100,120],[140,120],[140,160],[100,160]]}));
    let arrangement = call(&r, &mut s, "object.copy", json!({"ids":[symbol, river, road, west]})).unwrap().value["arrangement"].clone();
    let mut valid = valid_cases();
    valid.extend([
        ("finish.place_key", json!({})),
        ("finish.place_key", json!({"x":-300,"y":-300,"style":"names.default","title":"Places","order":[square,church]})),
        ("finish.place_key", json!({"title":"","order":[]})),
        ("label.add", json!({"text":"St Anne","style":"names.default","anchor":{"point":[-200,-90]},"leader":church})),
        ("label.edit", json!({"id":label,"leader":symbol})),
        ("label.edit", json!({"id":label,"leader":0})),
        ("label.edit", json!({"id":label,"size":30,"overrides":{"weight":0.04}})),
    ]);
    for title in ["a\nb", "a\u{7}b", "a\u{202e}b", "a\u{2028}b", "a\u{2029}b"] {
        valid.push(("finish.place_key", json!({"title":title})));
    }
    // A pier from the shore, and one refused for each reason: it never reaches the water, starts far out, comes ashore
    // again, or has a head shorter than it is wide.
    for steps in [json!([[180, 0], [250, 0]]), json!([[150, 150], [180, 150]]), json!([[250, 0], [260, 0]]), json!([[180, 40], [320, 40]])] {
        valid.push(("surface.pier", json!({"steps":steps,"width":4,"head":8})));
    }
    valid.push(("surface.pier", json!({"steps":[[180, 0], [250, 0]],"width":4,"head":1})));
    let along = json!([{"t_ms":0,"x":0,"y":5,"scale":0.5},{"t_ms":8,"x":10,"y":5,"scale":0.5}]);
    valid.extend([
        ("biome.paint", json!({"colour":"biome_marsh","radius":3,"softness":1,"device":"synthetic","samples":along.clone()})),
        ("biome.paint", json!({"erase":true,"radius":3,"device":"synthetic","samples":along.clone()})),
        ("finish.frame", json!({"style":"checked","inset":4,"corners":"none"})),
        ("finish.travel_grid", json!({})),
        ("finish.travel_grid", json!({"shape":"hex_flat","size":40,"numbers":true,"opacity":100})),
        ("finish.travel_grid", json!({"shape":"square","distance":25})),
        ("finish.travel_grid", json!({"size":1e-300})),
        ("finish.travel_grid", json!({"remove":true})),
        ("finish.borders", json!({})),
        ("finish.borders", json!({"pack":"basics"})),
        ("finish.title", json!({})),
        ("finish.title", json!({"drawn_as":{"pack":"nobody.here","id":"woven"}})),
        ("finish.title", json!({"text":"Isles","subtitle":"as they were","x":0,"y":-100,"border":"banner","size":0.5,"style":"names.default"})),
        ("finish.title", json!({"text":"a\u{202e}b"})),
        ("finish.scale_bar", json!({"x":0,"y":100,"distance":25,"divisions":5,"style":"names.default"})),
        ("label.add", json!({"text":"Isles","style":"names.default","anchor":{"point":[5,5]}})),
        ("label.arrange", json!({"ids":[label]})),
        ("label.edit", json!({"id":label,"text":"Harrow"})),
        ("label.move", json!({"id":label,"anchor":{"curve":[[0,0],[10,2],[20,0]]}})),
        ("label.restyle", json!({"id":label,"style":"names.default"})),
    ]);
    valid.extend([
        ("stroke.delete", json!({"object":coast,"stroke":under})),
        ("stroke.restyle", json!({"object":coast,"stroke":under,"seed":5,"size_scale":1.5})),
        ("stroke.reshape", json!({"object":coast,"stroke":under,"offset":[2,1]})),
        ("stroke.at", json!({"x":310,"y":300,"reach":20})),
        ("edge.at", json!({"x":310,"y":300,"object":coast,"reach":20})),
        ("painted.budget", json!({"object":coast})),
        ("painted.settle", json!({"object":coast,"keep_latest":1})),
    ]);
    valid.extend([
        ("layer.rename", json!({"layer":folder,"name":"  Borders "})),
        ("layer.move", json!({"layer":upper,"to":0})),
        ("layer.remove", json!({"layer":folder})),
        ("look.apply", json!({"pack":"city-market-town","look":"market-town"})),
        ("paper.set", json!({"pack":"basics","preset":"plain"})),
        ("battle.paste_rooms", json!({"kept":kept_rooms,"offset":[0, 512]})),
        ("scatter.unlink", json!({"fill":fill,"role":"avoid","of":{"object":river}})),
        ("layer.reorder", json!({"layer":upper,"sibling":folder,"place":"above"})),
        ("layer.group", json!({"ids":[symbol, river, road, west],"name":"Kept"})),
        ("object.at", json!({"x":1,"y":1})),
        ("object.list", json!({})),
        ("object.within", json!({"ring":[[-5,-5],[15,-5],[15,15],[-5,15]],"tolerance_mu":1})),
        ("object.within", json!({"box":[-5,-5,45,25],"layers":[3]})),
        ("object.describe", json!({"id":id})),
        ("object.delete", json!({"ids":[id]})),
        ("object.erase", json!({"path":[[5, 5],[6, 5]],"radius":3,"slots":["terrain.mountain"]})),
        ("object.erase_preview", json!({"path":[[5, 5]],"radius":3,"every_kind":true})),
        ("object.rename", json!({"id":symbol,"name":"Grey Peak"})),
        ("object.set_locked", json!({"ids":[symbol,river],"locked":true})),
        ("object.move", json!({"ids":[symbol,river,west],"offset":[2.5,-1]})),
        ("object.to_layer", json!({"ids":[symbol],"layer":upper})),
        ("object.to_layer", json!({"ids":[symbol],"core":"world.places","new":"Kept"})),
        ("object.duplicate", json!({"ids":[symbol,river,road,west],"offset":[2.5,-1]})),
        ("object.move", json!({"ids":[symbol],"move_by":[1,1]})),
        ("object.copy", json!({"ids":[symbol,river,road,west]})),
        ("object.paste", json!({"arrangement":arrangement,"at":[2.5,-1]})),
        ("object.transform", json!({"ids":[symbol],"move_by":[1,-1],"rotate_by":15,"scale_by":2,"flip":"toggle"})),
        ("object.transform", json!({"ids":[symbol],"rotate_by":15,"scale_by":2,"about":[1,-1]})),
        ("object.restyle", json!({"ids":[symbol],"role":"ink","colour":"#803020"})),
        ("object.restyle", json!({"ids":[symbol],"reset":true})),
        ("symbol.place", json!({"slot":"terrain.mountain","x":3,"y":4,"rotation":45,"scale":0.5,"seed":7})),
        ("symbol.swap", json!({"ids":[symbol],"item":"mountain-b"})),
        ("symbol.list", json!({ "slot": "terrain.mountain" })),
        ("symbol.list", json!({ "pack": "dev-world", "picture": false })),
        ("symbol.used", json!({})),
        ("symbol.renew", json!({})),
        ("realm.draw", json!({"name":"North","colour":"realm_3","parent":west,"rings":[[[0,-20],[40,-20],[40,0],[0,0]]]})),
        ("realm.merge", json!({"realm":west,"with":east})),
        ("realm.split", json!({"id":west,"cut":[[10,-5],[12,25]],"name":"Westmarch"})),
        ("river.draw", json!({"steps":[[1,1],[6,2],[12,1]],"preset":{"amplitude":1,"wavelength":5,"mouth_width":0.5,"taper":0.5,"jaggedness":0.2}})),
        ("river.edit", json!({"id":river,"steps":[{"insert":{"at":1,"x":15,"y":9}}],"preset":{"taper":0.9},"mouth":"last","ends":{"first":"coast"}})),
        ("river.reseed", json!({"ids":[river],"seed":9})),
        ("river.brush", json!({"device":"synthetic","samples":[{"t_ms":0,"x":-10,"y":5,"scale":0.5},{"t_ms":8,"x":5,"y":5,"scale":0.5},{"t_ms":16,"x":30,"y":20,"scale":0.5}],"recipe":{"mouth_width":2,"reach":3},"seed":3})),
        ("route.draw", json!({"class":"sea_route","steps":[[0,30],[30,40]],"ends":{"first":{"joins":road}}})),
        ("route.edit", json!({"id":road,"steps":[{"move":{"index":0,"x":2,"y":0}}],"class":"trail","style":{"casing":0,"fill":0.5}})),
        ("route.draw", json!({"class":"trail","steps":[[30,30],[9.3,9]],"ends":{"last":{"snap":{"reach":2}}}})),
        ("route.edit", json!({"id":cross,"ends":{"first":{"junction":{"id":junction,"reach":10}}}})),
        ("route.restyle", json!({"ids":[river,road],"width":150,"class":"trail","even":true,"bank":0.2,"bridges":2})),
        ("junction.dissolve", json!({"id":junction})),
        ("junction.find", json!({"at":[9,9.5],"reach":1,"route":cross,"end":"last"})),
        ("junction.join", json!({"routes":[road,cross],"at":[5,5],"reach":1})),
        ("junction.move", json!({"id":junction,"at":[3,4]})),
        ("surface.draw", json!({"kind":"garden","outline":[[0,0],[30,0],[30,20]],"holes":[[[5,5],[9,5],[9,9]]],"curve":"smooth","name":"Green","layer":4,"core":"city.ground"})),
        ("surface.pier", json!({"steps":[[-10,5],[20,5],[30,12]],"width":3,"head":6,"name":"Long Pier","layer":4})),
        ("houses.row", json!({"street":lane,"side":"left","between":[[-90,0],[20,5]],"mix":[{"slot":"town.house.small","weight":2}],"density":0.5,"variety":0.5,"yards":0.5,"yard_depth":[2,9],"gap":[0,8],"set_back":1,"stagger":2,"seed":4})),
        ("map.set_ground", json!({"cover":"bare"})),
        ("houses.clear", json!({"street":lane,"side":"right"})),
        ("houses.quarter", json!({"outline":[[-100,-10],[60,-10],[60,-90]],"curve":"smooth","name":"Low Town","seed":2})),
        ("houses.quarter", json!({"quarter":ward,"outline":[[-90,10],[60,10],[60,80]],"mix":[{"slot":"town.house.large"}],"density":0.5,"variety":0.2,"yards":0.3,"yard_depth":[1,4],"gap":[0,3],"set_back":1,"stagger":1,"backs":0.8,"back_mix":[{"slot":"town.house.small"}],"back_yard":[1,3],"trees":0.6,"roof":"#804030","seed":9})),
        ("world.dress", json!({"rivers":2,"mountains":0.1,"hills":0.1,"forests":0,"seed":1})),
        ("houses.landmarks_preview", json!({"seed":3})),
        ("houses.landmarks", json!({"seed":2})),
        ("battle.room", json!({"corners":[[0,512],[256,512],[128,768]],"material":"timber","floor":"grass"})),
        ("battle.wall", json!({"steps":[[-64,0],[-64,256],[-128,256]],"material":"stone","blocks":false})),
        ("battle.opening", json!({"wall":shared,"at":16.5,"width":40,"kind":"portcullis","state":"open"})),
        ("battle.opening", json!({"wall":free,"at":1e9,"kind":"window"})),
        ("battle.delete", json!({"wall":free})),
        ("battle.slide", json!({"opening":door,"at":1e9})),
        ("battle.slide", json!({"opening":door,"at":-5})),
        ("battle.set_opening", json!({"opening":door,"kind":"portcullis","state":"locked"})),
        ("battle.set_opening", json!({"opening":door})),
        ("battle.set_opening", json!({"opening":u64::MAX,"state":"open"})),
        ("battle.delete", json!({"opening":door})),
        ("battle.split", json!({"room":1,"line":[[128,-64],[128,320]],"material":"timber"})),
        ("battle.cut", json!({"room":2,"outline":[[384,128],[640,128],[640,384],[384,384]],"material":"stone"})),
        ("battle.move_corner", json!({"from":[0,0],"to":[-64,-32]})),
        ("battle.move_corner", json!({"from":[0,0],"to":[1e9,-1e9]})),
        ("battle.merge", json!({"room":1,"with":2,"floor":"grass"})),
        ("battle.restyle", json!({"wall":free,"material":"timber","blocks":false})),
        ("battle.restyle", json!({"room":1,"floor":"dirt","material":"stone"})),
        ("battle.number_rooms", json!({"start":99999,"renumber":true,"passages":true})),
        ("battle.move_rooms", json!({"rooms":[2],"offset":[256, 64],"with":[]})),
        ("battle.move_rooms", json!({"rooms":[1,2],"offset":[1e9, -1e9],"contents":false})),
        ("battle.copy_rooms", json!({"rooms":[1]})),
        ("battle.copy_rooms", json!({"rooms":[1,2],"offset":[0, 512]})),
        ("battle.copy_rooms", json!({"rooms":[1],"seen":[[0, 0], [1e9, -1e9]]})),
        ("battle.take_rooms", json!({"rooms":[1,2],"with":[99]})),
        ("battle.paste_rooms", json!({"kept":{"version":1,"plan":{"cell_log2":16,"walls":[],"rooms":[],"openings":[]}}})),
        ("battle.paste_rooms", json!({"kept":{"version":2,"plan":null},"offset":[1e9, 0]})),
        ("battle.resize_room", json!({"room":2,"box":[[256, -64], [640, 256]]})),
        ("battle.resize_room", json!({"room":1,"box":[[0, 0], [1e9, 0]]})),
        ("battle.delete", json!({"rooms":[1,2]})),
        ("battle.number_rooms", json!({"start":0})),
        ("battle.number_rooms", json!({"start":1})),
        ("battle.delete", json!({"room":1})),
        // On the Battle session: into layers it gets with them.
        ("symbol.place", json!({"slot":"prop.rubble","core":"battle.trees","x":5,"y":5})),
        ("layer.set_visible", json!({"core":"battle.terrain","on":false})),
        // Into its Ground across rooms, with a hole, and into its Floors, named.
        ("surface.draw", json!({"kind":"water","outline":[[-64,-64],[384,-64],[384,320]],"holes":[[[0,0],[64,0],[64,64]]],"curve":"smooth"})),
        ("surface.draw", json!({"kind":"pit","outline":[[16,16],[80,16],[80,80],[16,80]],"core":"battle.floors","name":"Shaft"})),
        ("surface.paint", json!({"kind":"bog","radius":40,"softness":20,"roughness":0.5,"seed":3,"device":"synthetic","samples":along.clone()})),
        ("surface.paint", json!({"kind":"deep_water","radius":30,"device":"synthetic","samples":along.clone()})),
        ("surface.paint", json!({"erase":true,"radius":30,"device":"synthetic","samples":along.clone()})),
        ("walls.draw", json!({"steps":[[-200,-200],[200,-200],[200,200],[-200,200]],"closed":true,"width":3,"spacing":90,"tower":{"slot":"town.tower"},"gate":{"slot":"town.gate"},"name":"Old Wall"})),
        ("walls.edit", json!({"wall":wall,"steps":[{"insert":{"at":1,"x":-60,"y":0}},{"move":{"index":0,"x":-40,"y":-90}},{"delete":{"index":3}}],"closed":false,"width":4,"spacing":120,"tower":{"slot":"town.tower"},"gate":{"slot":"town.gate"},"name":"West Wall"})),
        ("world.generate", json!({"landmasses":2,"detail":2,"seed":1})),
        ("world.generate", json!({"landmasses":1,"detail":1,"seed":1,"polygon":[[[0,0],[80,0],[80,60],[0,60]]]})),
        ("world.preview", json!({"landmasses":2,"detail":1,"seed":1,"geometry":true})),
        ("land.outline", json!({"sketch":[[0,0],[60,0],[60,40],[0,40]],"band":4,"seed":2})),
        ("scatter.fill", json!({"lasso":[[0,0],[8,0],[8,8],[0,8]],"mix":[{"slot":"terrain.hill","weight":3},{"item":"mountain-b"}],"spacing":3,"density":0.8,"size":[0.5,1.5],"rotation":[-20,20],"flip":true,"edge_falloff":0.4,"avoid":[{"core":"world.water"},{"object":river}],"bound":[{"object":id}],"seed":4,"name":"Peaks"})),
        ("scatter.fill", json!({"object":id,"mix":[{"slot":"terrain.mountain"}],"keep_on_land":true,"core":"world.terrain"})),
        ("scatter.preview", json!({"fill":crate::scatter::forest(json!([[[0, 0], [10, 0], [10, 10], [0, 10]]]), 5),"instances":true})),
        ("scatter.preview", json!({"update":{"fill":fill,"density":0.5}})),
        ("scatter.preview", json!({"rederive":{"fill":fill}})),
        ("scatter.preview", json!({"spray":spray.clone(),"instances":true})),
        ("scatter.update", json!({"fill":fill,"polygon":[[[0,0],[12,0],[12,12],[0,12]]],"mix":[{"slot":"terrain.hill","colours":{"ink":"#8a3b2a"}}],"seed":6,"avoid":[{"layer":3}]})),
        ("scatter.update", json!({"fill":fill,"symbols":[0,0],"weights":[2,1],"colours":[{},{"ink":"#8a3b2a"}]})),
        ("scatter.rederive", json!({"fill":fill})),
        ("scatter.spray", spray),
        ("scatter.adapt", json!({"fills":[fill],"on":false})),
        ("scatter.adapt", json!({"layer":3,"on":true})),
        ("scatter.adapting", json!({"layer":3})),
        ("scatter.link", json!({"fill":fill,"role":"avoid","of":{"core":"world.places"}})),
        ("scatter.unlink", json!({"fill":fill,"role":"avoid","of":{"core":"world.places"}})),
        ("scatter.release", json!({"fill":fill})),
        ("land.outline_preview", json!({"sketch":[[0,0],[60,0],[60,40],[0,40]],"band":4,"mouths":[[30,41]]})),
        // Placed on the Battle session with the set's drawings; refused on the others.
        ("symbol.table_set", json!({"x":2.5,"y":-1,"rotation":30,"chairs":6,"seed":4,"snap":"cell"})),
        ("symbol.place", json!({"slot":"prop.crate","x":3,"y":4,"snap":"half"})),
        ("map.crop", json!({})),
    ]);
    (vec![Session::new(), s, undone, town, crate::battle::battle(vec![crate::battle::set_pack()], 1024), keep, drawn], valid)
}

/// A session, the objects to lock in it, and calls of it.
type Mixed = (Session, Vec<u64>, Vec<(&'static str, Value)>);

/// Calls on what is locked and what is not together, in both orders where the order is given. Each is done where nothing is locked.
fn mixed_target_cases(r: &Registry) -> Vec<Mixed> {
    let new = |s: &mut Session, name: &str, params: Value| call(r, s, name, params).unwrap().value["ids"]["object"].as_u64().unwrap();

    // 1. World map with paired unlocked/locked objects of every kind.
    let mut world = symbol_session();
    let sym_a = place(&mut world, json!({ "slot": "terrain.mountain", "x": 5, "y": 5 }));
    let sym_b = place(&mut world, json!({ "slot": "terrain.mountain", "x": 8, "y": 5 }));
    let riv_a = new(&mut world, "river.draw", json!({ "steps": [[2, 15], [18, 16]], "seed": 2 }));
    let riv_b = new(&mut world, "river.draw", json!({ "steps": [[2, 18], [18, 19]], "seed": 3 }));
    let road_a = new(&mut world, "route.draw", json!({ "class": "road", "steps": [[0, 25], [20, 25]] }));
    let road_b = new(&mut world, "route.draw", json!({ "class": "road", "steps": [[10, 15], [10, 35]] }));
    let road_c = new(&mut world, "route.draw", json!({ "class": "road", "steps": [[40, 50], [60, 50]] }));
    let road_d =
        new(&mut world, "route.draw", json!({ "class": "road", "steps": [[50, 40], [50, 50]], "ends": { "last": { "route": { "id": road_c, "reach": 2 } } } }));
    let junc = call(r, &mut world, "object.list", json!({ "core": "world.places" })).unwrap().value["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["kind"] == "junctions")
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let realm_a = new(&mut world, "realm.draw", json!({ "name": "West", "colour": "realm_1", "rings": [[[0, 0], [20, 0], [20, 20], [0, 20]]] }));
    let realm_b = new(&mut world, "realm.draw", json!({ "name": "East", "colour": "realm_2", "rings": [[[20, 0], [40, 0], [40, 20], [20, 20]]] }));
    let prov_locked =
        new(&mut world, "realm.draw", json!({ "name": "Shire", "colour": "realm_3", "parent": realm_a, "rings": [[[12, 2], [18, 2], [18, 8], [12, 8]]] }));
    new(&mut world, "land.fill_polygon", json!({ "rings": [[[0, 60], [15, 60], [15, 80], [0, 80]]] }));
    let land_b = new(&mut world, "land.fill_polygon", json!({ "rings": [[[14, 60], [30, 60], [30, 80], [14, 80]]] }));
    let fill_a = new(&mut world, "scatter.fill", crate::scatter::forest(json!([[[1, 61], [13, 61], [13, 79], [1, 79]]]), 3));
    let fill_b = new(&mut world, "scatter.fill", crate::scatter::forest(json!([[[16, 61], [29, 61], [29, 79], [16, 79]]]), 4));
    let lbl_a = new(&mut world, "label.add", json!({ "text": "Northhaven", "style": "names.default", "anchor": { "point": [30, 30] } }));
    let lbl_b = new(&mut world, "label.add", json!({ "text": "Southhaven", "style": "names.default", "anchor": { "point": [30, 31] } }));
    call(
        r,
        &mut world,
        "biome.paint",
        json!({ "colour": "biome_marsh", "radius": 3, "softness": 1, "device": "synthetic", "samples": [{ "t_ms": 0, "x": 4, "y": 95, "scale": 0.5 }, { "t_ms": 8, "x": 6, "y": 95, "scale": 0.5 }] }),
    )
    .unwrap();
    let biome_b = call(
        r,
        &mut world,
        "biome.paint",
        json!({ "colour": "biome_grass", "radius": 3, "softness": 1, "device": "synthetic", "samples": [{ "t_ms": 0, "x": 10, "y": 95, "scale": 0.5 }, { "t_ms": 8, "x": 12, "y": 95, "scale": 0.5 }] }),
    )
    .unwrap()
    .value["ids"]["object"]
    .as_u64()
    .unwrap();
    let upper_terrain =
        call(r, &mut world, "layer.add", json!({ "core": "world.terrain", "name": "Upper Terrain" })).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let world_locks = vec![sym_b, riv_b, road_b, road_d, realm_b, prov_locked, fill_b, lbl_b, land_b, biome_b];

    let mut world_calls = Vec::new();
    for pair in [json!([sym_a, sym_b]), json!([sym_b, sym_a])] {
        world_calls.extend([
            ("object.delete", json!({ "ids": pair })),
            ("object.move", json!({ "ids": pair, "offset": [2.0, 1.0] })),
            ("object.duplicate", json!({ "ids": pair, "offset": [2.0, 1.0] })),
            ("object.copy", json!({ "ids": pair })),
            ("object.transform", json!({ "ids": pair, "rotate_by": 15, "scale_by": 1.5 })),
            ("object.transform", json!({ "ids": pair, "rotate_by": 15, "about": [6.0, 5.0] })),
            ("object.restyle", json!({ "ids": pair, "role": "ink", "colour": "#803020" })),
            ("object.restyle", json!({ "ids": pair, "reset": true })),
            ("object.to_layer", json!({ "ids": pair, "layer": upper_terrain })),
            ("object.to_layer", json!({ "ids": pair, "core": "world.terrain", "new": "Mixed" })),
            ("layer.group", json!({ "ids": pair, "name": "Mixed Group" })),
            ("symbol.swap", json!({ "ids": pair, "item": "mountain-b" })),
        ]);
    }
    // A symbol is locked with the fill it is in.
    let of_locked_fill = world.map().unwrap().objects().iter().find_map(|o| match o.payload() {
        fantasymapcraft_doc::Payload::Instance { area: Some((fill, _)), placement, .. } if fill.raw() == fill_b && !placement.tombstone => Some(o.id().raw()),
        _ => None,
    });
    let of_locked_fill = of_locked_fill.unwrap();
    for pair in [json!([sym_a, of_locked_fill]), json!([of_locked_fill, sym_a])] {
        world_calls.extend([
            ("object.delete", json!({ "ids": pair })),
            ("object.move", json!({ "ids": pair, "offset": [2.0, 1.0] })),
            ("object.transform", json!({ "ids": pair, "rotate_by": 15 })),
            ("object.restyle", json!({ "ids": pair, "role": "ink", "colour": "#803020" })),
        ]);
    }
    for pair in [json!([riv_a, riv_b]), json!([riv_b, riv_a])] {
        world_calls.push(("river.reseed", json!({ "ids": pair, "seed": 19 })));
        world_calls.push(("route.restyle", json!({ "ids": pair, "width": 120 })));
    }
    for pair in [json!([road_a, road_b]), json!([road_b, road_a])] {
        world_calls.push(("route.restyle", json!({ "ids": pair, "class": "trail" })));
        world_calls.push(("junction.join", json!({ "routes": pair, "at": [10, 25], "reach": 2 })));
    }
    for pair in [json!([lbl_a, lbl_b]), json!([lbl_b, lbl_a])] {
        world_calls.push(("label.restyle", json!({ "ids": pair, "style": "names.default", "halo": false })));
        world_calls.push(("label.arrange", json!({ "ids": pair })));
    }
    for pair in [json!([fill_a, fill_b]), json!([fill_b, fill_a])] {
        world_calls.push(("scatter.adapt", json!({ "fills": pair, "on": false })));
    }
    world_calls.extend([
        ("junction.move", json!({ "id": junc, "at": [52, 52] })),
        ("junction.dissolve", json!({ "id": junc })),
        ("realm.merge", json!({ "realm": realm_a, "with": realm_b })),
        ("realm.merge", json!({ "realm": realm_b, "with": realm_a })),
        ("realm.split", json!({ "id": realm_a, "cut": [[10, -5], [10, 25]], "name": "East Half" })),
        ("object.erase", json!({ "path": [[3, 5], [10, 5]], "radius": 4, "every_kind": true })),
        (
            "biome.paint",
            json!({ "erase": true, "radius": 4, "device": "synthetic", "samples": [{ "t_ms": 0, "x": 3, "y": 95, "scale": 0.5 }, { "t_ms": 8, "x": 13, "y": 95, "scale": 0.5 }] }),
        ),
        (
            "river.brush",
            json!({ "device": "synthetic", "samples": [{ "t_ms": 0, "x": -10, "y": 70, "scale": 0.5 }, { "t_ms": 8, "x": 15, "y": 70, "scale": 0.5 }, { "t_ms": 16, "x": 25, "y": 70, "scale": 0.5 }], "recipe": { "mouth_width": 6, "reach": 8 }, "seed": 5 }),
        ),
    ]);

    // 2. City map with mixed locked/unlocked houses, wall towers and numbered places.
    let mut town = crate::facing::town();
    let lane = crate::facing::street(&mut town, "street", json!([[-120, 0], [120, 0]]));
    call(r, &mut town, "houses.row", json!({ "street": lane })).unwrap();
    let locked_house = town
        .map()
        .unwrap()
        .objects()
        .iter()
        .find_map(|o| match o.payload() {
            fantasymapcraft_doc::Payload::Instance { area: Some((owner, _)), placement, .. } if owner.raw() == lane && !placement.tombstone => {
                Some(o.id().raw())
            }
            _ => None,
        })
        .unwrap();
    let wall_out = call(r, &mut town, "walls.draw", json!({ "steps": [[-150, -80], [150, -80]], "spacing": 90 })).unwrap().value;
    let wall = wall_out["wall"].as_u64().unwrap();
    let locked_tower = town
        .map()
        .unwrap()
        .objects()
        .iter()
        .find_map(|o| match o.payload() {
            fantasymapcraft_doc::Payload::Instance { area: Some((owner, _)), placement, .. } if owner.raw() == wall && !placement.tombstone => {
                Some(o.id().raw())
            }
            _ => None,
        })
        .unwrap();
    let church_a = new(&mut town, "symbol.place", json!({ "slot": "town.church", "x": -80, "y": 80 }));
    let church_b = new(&mut town, "symbol.place", json!({ "slot": "town.church", "x": 80, "y": 80 }));
    let town_locks = vec![locked_house, locked_tower, church_b];
    let town_calls = vec![
        ("houses.row", json!({ "street": lane, "seed": 9 })),
        ("houses.clear", json!({ "street": lane })),
        ("route.edit", json!({ "id": lane, "steps": [{ "move": { "index": 1, "x": 120, "y": 20 } }] })),
        ("walls.edit", json!({ "wall": wall, "spacing": 120 })),
        ("finish.place_key", json!({ "order": [church_a, church_b] })),
        ("finish.place_key", json!({ "order": [church_b, church_a] })),
        ("object.delete", json!({ "ids": [church_a, church_b] })),
        ("object.delete", json!({ "ids": [church_b, church_a] })),
    ];

    // 3. Battle map with rooms and mixed unlocked/locked carried props.
    let mut keep = crate::battle::battle(vec![crate::battle::set_pack()], 1024);
    call(r, &mut keep, "battle.room", json!({ "corners": crate::rooms::rect(0.0, 0.0, 256.0, 256.0) })).unwrap();
    call(r, &mut keep, "battle.room", json!({ "corners": crate::rooms::rect(256.0, 0.0, 512.0, 256.0) })).unwrap();
    let prop_a = new(&mut keep, "symbol.place", json!({ "slot": "prop.crate", "x": 2, "y": 2 }));
    let prop_b = new(&mut keep, "symbol.place", json!({ "slot": "prop.crate", "x": 3, "y": 2 }));
    let mut keep_calls = Vec::new();
    for pair in [json!([prop_a, prop_b]), json!([prop_b, prop_a])] {
        keep_calls.extend([
            ("battle.move_rooms", json!({ "rooms": [1], "offset": [0, 512], "with": pair })),
            ("battle.copy_rooms", json!({ "rooms": [1], "offset": [0, 512], "with": pair })),
            ("battle.take_rooms", json!({ "rooms": [1], "with": pair })),
            ("battle.delete", json!({ "rooms": [1], "with": pair })),
            ("object.delete", json!({ "ids": pair })),
            ("object.move", json!({ "ids": pair, "offset": [1, 1] })),
        ]);
    }

    vec![(world, world_locks, world_calls), (town, town_locks, town_calls), (keep, vec![prop_b], keep_calls)]
}

/// The calls that change what is locked in some way: history takes a lock itself back, a new map is another map, two unlock.
fn unlocks(command: &str) -> bool {
    command.starts_with("history.") || matches!(command, "map.new" | "object.set_locked" | "layer.set_locked")
}

/// What is locked on `map`, by itself, its layer or its fill: as it is, and the layer it is in.
fn locked_things(map: &fantasymapcraft_doc::Map) -> std::collections::BTreeMap<u64, (fantasymapcraft_doc::ObjectContent, fantasymapcraft_doc::LayerId)> {
    let places: Vec<_> = map.layers().iter().flat_map(|c| c.nodes.iter().flat_map(|n| n.objects().iter().map(|&id| (id, c.is_locked(n.id), n.id)))).collect();
    let by_itself: std::collections::BTreeSet<_> =
        places.iter().filter(|(id, layer, _)| *layer || map.object(*id).unwrap().locked()).map(|(id, _, _)| *id).collect();
    places
        .iter()
        .filter_map(|(id, _, layer)| {
            let o = map.object(*id).unwrap();
            let kept = by_itself.contains(id) || fantasymapcraft_tools::object::fill_owner(map, o).is_some_and(|fill| by_itself.contains(&fill));
            kept.then(|| (id.raw(), (o.content().clone(), *layer)))
        })
        .collect()
}

/// Runs each of `calls` on a copy of `base`: refused, it changes nothing; done, nothing locked before it is other than it was.
/// Which were done.
fn keeps_what_is_locked(r: &Registry, base: &Session, calls: &[(&'static str, Value)], failures: &mut Vec<String>) -> Vec<&'static str> {
    let locked = locked_things(base.map().unwrap());
    assert!(!locked.is_empty());
    let before = fantasymapcraft_testkit::hunt::SessionSnapshot::of(base);
    let mut done = Vec::new();
    for (command, params) in calls.iter().filter(|(command, _)| !unlocks(command)) {
        let mut s = base.clone();
        let label = format!("{command} {params}");
        if call(r, &mut s, command, params.clone()).is_err() {
            failures.extend(before.verify_unchanged(&s, &label).err());
            continue;
        }
        done.push(*command);
        let map = s.map().unwrap();
        let now = locked_things(map);
        let touched: Vec<_> = locked.iter().filter(|(id, was)| now.get(id) != Some(was)).map(|(id, was)| format!("{} ({id})", was.0.name)).collect();
        if !touched.is_empty() {
            failures.push(format!("{label}: {touched:?}"));
        }
    }
    done
}

/// What is locked, by itself or by its layer, is as it was after any command: refused, changing nothing, or done around it, also
/// where only some of what a command is given is locked. So what a person locks is kept from automation, which unlocks nothing.
#[test]
fn no_command_changes_what_is_locked() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let (maps, calls) = every_kind_of_map();
    // What each command is refused for on a map where nothing more is locked; none for one that some call does.
    let mut idle: std::collections::BTreeMap<&str, Vec<String>> = std::collections::BTreeMap::new();
    let mut able = std::collections::BTreeSet::new();
    let (mut done, mut failures) = (std::collections::BTreeSet::new(), Vec::new());
    for base in maps {
        let Some(map) = base.map().cloned() else { continue };
        for (command, params) in &calls {
            match call(&r, &mut base.clone(), command, params.clone()) {
                Ok(_) => _ = able.insert(*command),
                Err(e) => idle.entry(command).or_default().push(format!("{:?}: {}", map.kind(), fantasymapcraft_base::Explain::message(&e).english())),
            }
        }
        let of_fill = |o: &fantasymapcraft_doc::Object| fantasymapcraft_tools::object::fill_owner(&map, o).is_some();
        let ids: Vec<u64> = map.objects().iter().filter(|o| !of_fill(o)).map(|o| o.id().raw()).collect();
        let layers: Vec<&str> = map.layers().iter().filter(|c| c.nodes.iter().any(|n| !n.objects().is_empty())).map(|c| c.kind.id()).collect();
        // All of them, and every other one.
        for (every, from) in [(1, 0), (2, 0), (2, 1)] {
            let some: Vec<u64> = ids.iter().copied().skip(from).step_by(every).collect();
            if !some.is_empty() {
                let mut s = base.clone();
                call(&r, &mut s, "object.set_locked", json!({ "ids": some, "locked": true })).unwrap();
                done.extend(keeps_what_is_locked(&r, &s, &calls, &mut failures));
            }
            let some: Vec<&str> = layers.iter().copied().skip(from).step_by(every).collect();
            if !some.is_empty() {
                let mut s = base.clone();
                for core in some {
                    call(&r, &mut s, "layer.set_locked", json!({ "core": core, "on": true })).unwrap();
                }
                done.extend(keeps_what_is_locked(&r, &s, &calls, &mut failures));
            }
        }
    }
    for (mut s, locks, calls) in mixed_target_cases(&r) {
        for (command, params) in &calls {
            if let Err(e) = call(&r, &mut s.clone(), command, params.clone()) {
                failures.push(format!("{command} {params}: refused with nothing locked: {e:?}"));
            }
        }
        call(&r, &mut s, "object.set_locked", json!({ "ids": locks, "locked": true })).unwrap();
        done.extend(keeps_what_is_locked(&r, &s, &calls, &mut failures));
    }
    assert!(done.len() > 40, "{done:?}");
    assert!(failures.is_empty(), "{failures:#?}");
    // A command that is refused on every map whatever is locked would pass unseen. Two are only for a stroke that a crash left
    // open, and those with files have a sweep of their own.
    let seen = |t: &&fantasymapcraft_engine::ToolSpec| t.effects.contains(fantasymapcraft_engine::Effects::EDITS) && !t.effects.uses_files() && !unlocks(t.id);
    let never = r.all().filter(seen).map(|t| t.id).filter(|id| !able.contains(id) && !matches!(*id, "brush.discard" | "brush.restore"));
    let never: Vec<_> = never.map(|id| (id, idle.remove(id))).collect();
    assert!(never.is_empty(), "edits that no call here can do: {never:#?}");
}

/// A bad file, a full disk or a lost power harms no map and no file, whichever command it meets.
#[test]
fn every_assembled_file_spec_survives_bad_files_and_faults() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let (maps, valid) = every_kind_of_map();
    let survived = fantasymapcraft_testkit::hunt::every_file_spec_survives_bad_files_and_faults(&r, maps, valid, 40, Duration::from_secs(20));
    survived.unwrap_or_else(|wrong| panic!("{wrong}"));
}

#[test]
fn every_assembled_spec_survives_adversarial_parameters_from_its_schema() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let (maps, mut valid) = every_kind_of_map();
    // Keep control-bearing names in the hostile sweep as well as the refusal regression.
    let hostile_names: Vec<_> = valid
        .iter()
        .filter(|(id, _)| {
            matches!(
                *id,
                "layer.add"
                    | "layer.rename"
                    | "layer.group"
                    | "object.rename"
                    | "river.brush"
                    | "river.draw"
                    | "river.edit"
                    | "route.draw"
                    | "route.edit"
                    | "realm.draw"
                    | "realm.split"
                    | "scatter.fill"
                    | "surface.draw"
                    | "surface.pier"
                    | "houses.quarter"
                    | "walls.draw"
                    | "walls.edit"
            )
        })
        .flat_map(|(id, params)| {
            ["a\nb", "a\u{7}b", "a\u{202e}b", "a\u{2028}b", "a\u{2029}b"].map(|name| {
                let mut params = params.clone();
                params["name"] = json!(name);
                (*id, params)
            })
        })
        .collect();
    valid.extend(hostile_names);
    valid.push(("map.set_distance", json!({"unit":"km","across":500.0})));
    valid.push(("map.set_distance", json!({"clear":true})));
    for title in ["a\nb", "a\u{202e}b", "a\u{2028}b", "a\u{2029}b"] {
        valid.push(("map.new", json!({"kind":"world","title":title})));
        valid.push(("map.set_title", json!({"title":title})));
        valid.push(("map.set_distance", json!({"unit":title,"per_mu":1.0})));
    }
    fantasymapcraft_testkit::hunt::every_spec_survives_adversarial_parameters_from_its_schema(&r, maps, valid, 120, Duration::from_secs(20)).unwrap();
}

#[test]
fn name_commands_refuse_controls_without_changing_the_document() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut base = symbol_session();
    let object = place(&mut base, json!({"slot":"terrain.mountain","x":5,"y":5}));
    let layer = call(&r, &mut base, "layer.add", json!({"core":"world.land","name":"Old"})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let river = call(&r, &mut base, "river.draw", json!({"steps":[[0,0],[20,5]]})).unwrap().value["ids"]["object"].as_u64().unwrap();
    let route = call(&r, &mut base, "route.draw", json!({"class":"road","steps":[[0,30],[20,35]]})).unwrap().value["ids"]["object"].as_u64().unwrap();
    let realm =
        call(&r, &mut base, "realm.draw", json!({"name":"Old","colour":"realm_1","rings":[[[0,0],[20,0],[20,20],[0,20]]]})).unwrap().value["ids"]["object"]
            .as_u64()
            .unwrap();
    let cases = [
        ("layer.add", json!({"core":"world.land"})),
        ("layer.add", json!({"core":"world.land","group":true})),
        ("layer.rename", json!({"layer":layer})),
        ("layer.group", json!({"ids":[object]})),
        ("object.rename", json!({"id":object})),
        ("river.draw", json!({"steps":[[0,0],[20,5]]})),
        ("river.edit", json!({"id":river})),
        ("route.draw", json!({"class":"road","steps":[[0,50],[20,55]]})),
        ("route.edit", json!({"id":route})),
        ("realm.draw", json!({"colour":"realm_2","rings":[[[30,0],[50,0],[50,20],[30,20]]]})),
        ("realm.split", json!({"id":realm,"cut":[[10,-5],[10,25]]})),
        ("scatter.fill", crate::scatter::forest(json!([[[0, 0], [10, 0], [10, 10], [0, 10]]]), 3)),
    ];
    for (command, params) in cases {
        for (name, code_point) in [
            ("a\nb", "U+000A"),
            ("a\u{7}b", "U+0007"),
            ("a\u{202e}b", "U+202E"),
            ("\nOld", "U+000A"),
            ("Old\n", "U+000A"),
            ("a\u{85}b", "U+0085"),
            ("a\u{061c}b", "U+061C"),
            ("a\u{200e}b", "U+200E"),
            ("a\u{2069}b", "U+2069"),
            ("a\u{2028}b", "U+2028"),
            ("a\u{2029}b", "U+2029"),
            ("Ålborg 北", ""),
        ] {
            let mut s = base.clone();
            let before = serde_json::to_value(s.map().unwrap()).unwrap();
            let mut params = params.clone();
            params["name"] = json!(name);
            let result = call(&r, &mut s, command, params);
            if name == "Ålborg 北" {
                result.unwrap_or_else(|e| panic!("{command}: {e:?}"));
                assert_ne!(hash(&s), hash(&base));
            } else {
                let error = result.expect_err(command);
                assert!(format!("{error:?}").contains("`name`"), "{command}: {error:?}");
                let kind = if matches!(code_point, "U+2028" | "U+2029") { "line or paragraph separator" } else { "control character" };
                assert!(format!("{error:?}").contains(kind), "{command}: {error:?}");
                assert!(format!("{error:?}").contains(code_point), "{error:?}");
                assert_eq!(serde_json::to_value(s.map().unwrap()).unwrap(), before, "{command}");
            }
        }
    }
}
