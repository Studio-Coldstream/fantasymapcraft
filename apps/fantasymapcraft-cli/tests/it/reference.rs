//! The reference World map (R5 AU2, exit check E6.5): an agent makes a finished map from nothing,
//! with every World command, over one MCP session, and exports it.
//!
//! The session is `testkit::reference`'s, as is the dungeon's (R7's exit check).
//! With `FMC_SPECIMENS` naming a folder, what it exports is copied there to be looked at.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_doc::{MapKind, semantic_hash};
use fantasymapcraft_engine::{Authority, Caller, Effects, Session};
use fantasymapcraft_testkit::reference::{Draft, dungeon_steps, filled, steps};
use serde_json::{Value, json};

use crate::{Mcp, Scratch, decode_png};

/// World commands the session does not use, each with why.
const LEFT_OUT: [(&str, &str); 4] = [
    ("brush.discard", "only for a stroke a crash left open"),
    ("brush.restore", "only for a stroke a crash left open"),
    ("settings.set", "changes the app, not the map"),
    ("symbol.renew", "only for a map made with an earlier version of a pack: undone and redone in tools' packs.rs"),
];

/// The session `steps` with an agent: what each step with a name gave, and the notices of its exports.
fn through_mcp(agent: &mut Mcp, steps: &[Value]) -> (BTreeMap<String, Value>, Vec<String>) {
    let mut results = BTreeMap::new();
    let mut notices = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        let tool = step["tool"].as_str().unwrap();
        let (err, out) = agent.call(&tool.replace(['.', '_'], "-"), filled(&step["args"], &results).unwrap());
        assert!(!err, "step {i}, {tool}: {out}");
        if tool.starts_with("export.") {
            notices.extend(out["notices"].as_array().unwrap().iter().map(|n| n.as_str().unwrap().to_owned()));
        }
        if let Some(name) = step["as"].as_str() {
            results.insert(name.to_owned(), out["result"].clone());
        }
    }
    (results, notices)
}

/// Asserts that every core layer of the agent's map but those in `empty` has something on it, then ends the agent.
fn every_layer_is_used(mut agent: Mcp, empty: &[&str]) {
    let (_, map) = agent.call("map-describe", json!({}));
    for layer in map["result"]["layers"].as_array().unwrap().iter().filter(|l| !empty.contains(&l["id"].as_str().unwrap())) {
        let objects: u64 = layer["nodes"].as_array().unwrap().iter().filter_map(|n| n["objects"].as_u64()).sum();
        assert!(objects > 0, "{layer}");
    }
    let _ = agent.child.kill();
    let _ = agent.child.wait();
}

/// Copies `files` to the folder `FMC_SPECIMENS` names, if it does.
fn keep(files: &[std::path::PathBuf]) {
    if let Some(specimens) = std::env::var_os("FMC_SPECIMENS") {
        for file in files {
            std::fs::copy(file, Path::new(&specimens).join(file.file_name().unwrap())).unwrap();
        }
    }
}

#[test]
fn the_reference_world_map_is_built_through_mcp_alone() {
    let steps = steps().unwrap();
    let used: BTreeSet<&str> = steps.iter().map(|s| s["tool"].as_str().unwrap()).collect();
    let registry = fantasymapcraft_tools::registry().unwrap();
    for spec in registry.all().filter(|s| s.modes.contains(MapKind::World)) {
        let left_out = LEFT_OUT.iter().any(|(id, _)| *id == spec.id);
        assert!(used.contains(spec.id) != left_out, "{}: every World command is in the session, or in LEFT_OUT with why", spec.id);
    }

    let s = Scratch::new("reference");
    let mut agent = Mcp::start(&s, &s.w(""), &s.w(""));
    let (results, mut notices) = through_mcp(&mut agent, &steps);

    assert!(!results["released"]["released"].as_array().unwrap().is_empty(), "the tree moved by hand went back to its fill");
    // Nothing is left out of the exports but the sheet's textures (R4) and, in a build without
    // the label fonts, the names.
    let no_fonts = option_env!("CRAFT_FONTS_DIR").is_none();
    notices.retain(|n| !(n.starts_with("The paper's ") && !n.contains("frame") || no_fonts && n.contains("fonts for labels are not available")));
    assert!(notices.is_empty(), "{notices:?}");
    // Every core layer of the map but its sheet has something on it.
    every_layer_is_used(agent, &["world.paper"]);

    let (png, svg, pdf) = (s.w("reference-world.png"), s.w("reference-world.svg"), s.w("reference-world.pdf"));
    // The whole square map, and the rolls beyond it (D330).
    let (wide, high) = decode_png(&png);
    assert!(wide == 2048 && high > wide, "{wide} by {high}");
    let drawing = std::fs::read_to_string(&svg).unwrap();
    assert!(drawing.contains("<svg") && drawing.trim_end().ends_with("</svg>"));
    assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF-"));
    let fmap = s.w("reference-world.fmap");
    let (code, saved) = s.run(&["run", "map.describe", "--map", fmap.to_str().unwrap()]);
    assert!(code == 0 && saved["result"]["semantic_hash"] == results["map_now"]["semantic_hash"], "the file is the map: {saved}");
    keep(&[png, svg, pdf]);
}

/// R7's exit check: rooms, passages and caves with their doors, props and numbers, made through MCP alone with every
/// command only a Battle map has, and exported on its cells as a picture and a virtual tabletop's file, with nothing
/// said of either but what that format cannot hold.
#[test]
fn the_reference_dungeon_is_built_through_mcp_alone() {
    let steps = dungeon_steps().unwrap();
    let used: BTreeSet<&str> = steps.iter().map(|s| s["tool"].as_str().unwrap()).collect();
    let registry = fantasymapcraft_tools::registry().unwrap();
    let only = registry.all().filter(|s| s.modes.contains(MapKind::Battle) && !s.modes.contains(MapKind::World));
    let missing: Vec<&str> = only.map(|s| s.id).filter(|id| !used.contains(id)).collect();
    assert!(missing.is_empty(), "every command only Battle maps have is in the session: {missing:?}");

    let s = Scratch::new("dungeon");
    let mut agent = Mcp::start(&s, &s.w(""), &s.w(""));
    let (_, mut notices) = through_mcp(&mut agent, &steps);
    let no_fonts = option_env!("CRAFT_FONTS_DIR").is_none();
    notices.retain(|n| !(no_fonts && n.contains("fonts for labels are not available")));
    // A window, a portcullis, a secret door, a low screen and painted rock: the picture has them all, the other file not quite.
    let of_format =
        |n: &&String| ["is written as", "is only in the picture", "are only in the picture", "The format has no windows"].iter().any(|s| n.contains(s));
    assert_eq!(notices.iter().filter(of_format).count(), notices.len(), "{notices:?}");
    assert!(!notices.is_empty(), "and that is said");
    every_layer_is_used(agent, &["battle.grid", "battle.openings"]);

    let (png, vtt) = (s.w("reference-dungeon.png"), s.w("reference-dungeon.uvtt"));
    assert_eq!(decode_png(&png), (30 * 70, 20 * 70), "whole cells of 70 pixels");
    let file: Value = serde_json::from_slice(&std::fs::read(&vtt).unwrap()).unwrap();
    assert_eq!(file["resolution"]["map_size"], json!({ "x": 30.0, "y": 20.0 }));
    assert!(file["portals"].as_array().unwrap().len() >= 4 && !file["line_of_sight"].as_array().unwrap().is_empty());
    keep(&[png, vtt]);
}

/// Runs `steps` on a map of `kind` without a server, each edit undone to the map as it was and redone to the one it
/// made; the commands whose edits changed the map.
fn undone_and_redone(kind: MapKind, steps: &[Value]) -> BTreeSet<String> {
    let registry = fantasymapcraft_tools::registry().unwrap();
    let look = fantasymapcraft_tools::packs::host_look(kind).unwrap();
    let packs = fantasymapcraft_tools::packs::host_packs().unwrap();
    let mut s = Session::new().with_look(look).with_packs(packs).with_fonts(fantasymapcraft_tools::host_fonts());
    let authority = Authority::with_files(Caller::Mcp, Arc::new(Draft::new().unwrap()));
    let run = |s: &mut Session, tool: &str, args: Value| {
        let out = registry.invoke(s, tool, args, &authority, &CancelToken::new(), &NoProgress);
        out.unwrap_or_else(|e| panic!("{tool}: {e:?}")).value
    };
    let hash = |s: &Session| s.map().map(semantic_hash);
    let mut results = BTreeMap::new();
    let mut undone = BTreeSet::new();
    for step in steps {
        let tool = step["tool"].as_str().unwrap();
        let effects = registry.get(tool).unwrap().effects;
        if effects.contains(Effects::WRITES_FILES) || tool.starts_with("history.") {
            continue;
        }
        let (was, steps) = (hash(&s), s.history().undo_steps().count());
        let mut out = run(&mut s, tool, filled(&step["args"], &results).unwrap());
        if let Some(name) = step["as"].as_str() {
            results.insert(name.to_owned(), out.take());
        }
        // Making the map begins its history.
        if tool == "map.new" {
            continue;
        }
        let (made, added) = (hash(&s), s.history().undo_steps().count() - steps);
        assert!(added == 1 || added == 0 && made == was, "{tool}: {added} steps");
        if added == 1 {
            run(&mut s, "history.undo", json!({}));
            assert_eq!(hash(&s), was, "{tool} undone");
            run(&mut s, "history.redo", json!({}));
            assert_eq!(hash(&s), made, "{tool} redone");
        }
        if made != was {
            undone.insert(tool.to_owned());
        }
    }
    undone
}

/// Exit check E1.5 over the same session, without its server: each edit is one undo step that
/// gives back the map as it was, to its semantic hash, and redo the map it made. An edit that
/// changed nothing may make a step (a fill arranged again as it was) or none.
#[test]
fn every_edit_of_the_reference_map_is_undone_and_redone_to_the_same_map() {
    let registry = fantasymapcraft_tools::registry().unwrap();
    let mut undone = undone_and_redone(MapKind::World, &steps().unwrap());
    // Built without fonts, no name is drawn, so none covers anything. The gate's build has them.
    if fantasymapcraft_tools::host_fonts().is_empty() {
        undone.insert("label.arrange".to_owned());
    }
    let edits = registry.all().filter(|t| t.modes.contains(MapKind::World) && t.effects.contains(Effects::EDITS));
    let idle: Vec<&str> = edits.map(|t| t.id).filter(|id| !undone.contains(*id) && !LEFT_OUT.iter().any(|(l, _)| l == id)).collect();
    // The last derives a fill again with nothing around it changed since: the same symbols.
    assert_eq!(
        idle,
        ["history.redo", "history.redo_to", "history.undo", "history.undo_to", "map.new", "scatter.rederive"],
        "edits the session does not show changing the map"
    );
}

/// The same over the dungeon: each of its edits changes the map and is one undo step.
#[test]
fn every_edit_of_the_reference_dungeon_is_undone_and_redone_to_the_same_map() {
    let steps = dungeon_steps().unwrap();
    let registry = fantasymapcraft_tools::registry().unwrap();
    let edits = steps.iter().map(|s| s["tool"].as_str().unwrap()).filter(|id| *id != "map.new" && registry.get(id).unwrap().effects.contains(Effects::EDITS));
    let undone = undone_and_redone(MapKind::Battle, &steps);
    assert_eq!(edits.map(str::to_owned).collect::<BTreeSet<_>>(), undone);
}

fn city_sketch_pack() -> Arc<fantasymapcraft_pack::Pack> {
    let manifest = br#"
format = 1
id = "city-sketch"
version = 1
name = "City Sketch"
licence = "MIT OR Apache-2.0"
modes = ["city"]
"#;
    let look = br##"
id = "sketch"
name = "Sketch"
mode = "city"

[styles."city.paper"]
fill = "#f3eee3"

[styles."city.ground"]
fill = "#eae2d0"
ink = "#2a2520"

[styles."city.water"]
fill = "#8fb0bd"
ink = "#2a2520"

[styles."city.streets"]
fill = "#faf6ee"
ink = "#2a2520"

[styles."city.walls"]
fill = "#cfb385"
ink = "#2a2520"

[styles."city.buildings"]
fill = "#a8543d"
ink = "#2a2520"
"##;
    let files: [(&str, &[u8]); 2] = [("pack.toml", manifest), ("looks/sketch.toml", look)];
    Arc::new(fantasymapcraft_pack::Pack::load(&files, &fantasymapcraft_pack::PackLimits::default()).unwrap())
}

/// Every editing command that works on a City map, run on a representative town (streets, a square,
/// rows of houses changed by hand, a quarter, a wall with gates, landmarks, names), changes the map
/// in one undo step, is undone back to the map before it, and is redone back to the map it made.
#[test]
fn every_edit_of_a_city_map_is_undone_and_redone_to_the_same_map() {
    let registry = fantasymapcraft_tools::registry().unwrap();
    let look = fantasymapcraft_tools::packs::host_look(MapKind::City).unwrap();
    let mut packs: Vec<Arc<fantasymapcraft_pack::Pack>> = fantasymapcraft_tools::packs::host_packs().unwrap().into_iter().collect();
    packs.push(city_sketch_pack());
    let mut s = Session::new().with_look(look).with_packs(packs).with_fonts(fantasymapcraft_tools::host_fonts());
    let authority = Authority::with_files(Caller::Mcp, Arc::new(Draft::new().unwrap()));
    let run = |s: &mut Session, tool: &str, args: Value| {
        registry.invoke(s, tool, args, &authority, &CancelToken::new(), &NoProgress).unwrap_or_else(|e| panic!("{tool}: {e:?}")).value
    };
    let hash = |s: &Session| s.map().map(semantic_hash);
    let mut undone = BTreeSet::new();

    run(&mut s, "map.new", json!({ "kind": "city", "seed": 7, "title": "Draft Town" }));

    let edit = |s: &mut Session, undone: &mut BTreeSet<String>, tool: &str, args: Value| -> Value {
        let (was, before_steps) = (hash(s), s.history().undo_steps().count());
        let out = run(s, tool, args.clone());
        let (made, added) = (hash(s), s.history().undo_steps().count() - before_steps);
        if tool == "label.arrange" && fantasymapcraft_tools::host_fonts().is_empty() {
            assert!(added == 0 && made == was, "{tool}: {added} steps");
            return out;
        }
        assert_eq!(added, 1, "{tool} {args}: expected 1 undo step, got {added}");
        assert_ne!(made, was, "{tool} {args}: did not change the City map");
        run(s, "history.undo", json!({}));
        assert_eq!(hash(s), was, "{tool} undone");
        assert_eq!(s.history().undo_steps().count(), before_steps, "{tool} undo step count");
        run(s, "history.redo", json!({}));
        assert_eq!(hash(s), made, "{tool} redone");
        assert_eq!(s.history().undo_steps().count(), before_steps + 1, "{tool} redo step count");
        undone.insert(tool.to_owned());
        out
    };

    // Map settings, ground, look, palette and paper.
    edit(&mut s, &mut undone, "map.set_title", json!({ "title": "Ashby Cross" }));
    edit(&mut s, &mut undone, "map.set_ground", json!({ "cover": "bare" }));
    edit(&mut s, &mut undone, "map.set_ground", json!({ "cover": "grass" }));
    edit(&mut s, &mut undone, "look.apply", json!({ "pack": "city-sketch", "look": "sketch" }));
    edit(&mut s, &mut undone, "look.apply", json!({ "pack": "city-market-town", "look": "market-town" }));
    edit(&mut s, &mut undone, "look.recolour", json!({ "role": "water", "colour": "#8eb2c0" }));
    edit(&mut s, &mut undone, "look.keep_colour", json!({ "name": "Brick", "colour": "#8b4232" }));
    edit(&mut s, &mut undone, "look.keep_colour", json!({ "name": "Spare", "colour": "#486d8c" }));
    edit(&mut s, &mut undone, "look.drop_colour", json!({ "name": "Spare" }));
    edit(&mut s, &mut undone, "paper.set", json!({ "pack": "basics", "preset": "aged", "seed": 9 }));
    edit(&mut s, &mut undone, "paper.adjust", json!({ "age": 0.65, "edge_wear": 0.45 }));
    edit(&mut s, &mut undone, "paper.place_marks", json!({ "over_all": true }));
    edit(&mut s, &mut undone, "paper.roll", json!({ "edges": ["top", "bottom"], "turns": 1.0, "looseness": 0.4 }));
    edit(&mut s, &mut undone, "paper.place_reference", json!({ "path": "town-sketch.png" }));
    edit(&mut s, &mut undone, "paper.adjust_reference", json!({ "opacity": 35, "rotation": 5.0 }));
    edit(&mut s, &mut undone, "paper.remove_reference", json!({}));
    edit(&mut s, &mut undone, "map.set_distance", json!({ "unit": "yards", "across": 800.0 }));
    edit(&mut s, &mut undone, "map.set_content_scale", json!({ "scale": 34.0 }));
    edit(&mut s, &mut undone, "map.set_scale", json!({ "map_scale": 0.9, "symbol_scale": 38.0 }));

    // Canal, stream, painted pond and pier.
    edit(&mut s, &mut undone, "surface.draw", json!({ "kind": "water", "outline": [[-420, 150], [420, 150], [420, 185], [-420, 185]] }));
    let stream =
        edit(&mut s, &mut undone, "river.draw", json!({ "name": "Millrace", "steps": [[-380, 250], [-240, 220], [-100, 185]], "seed": 5 }))["ids"]["object"]
            .as_u64()
            .unwrap();
    edit(&mut s, &mut undone, "river.edit", json!({ "id": stream, "steps": [{ "insert": { "at": 1, "x": -310, "y": 238 } }] }));
    edit(&mut s, &mut undone, "river.reseed", json!({ "ids": [stream], "seed": 14 }));
    edit(
        &mut s,
        &mut undone,
        "brush.stroke",
        json!({
            "new": { "kind": "region", "core": "city.water" },
            "brush": { "id": "land-rocky", "version": 1 },
            "mode": "add",
            "input": { "device": "synthetic", "samples": [{ "t_ms": 0.0, "x": 310.0, "y": 230.0, "scale": 1.0 }, { "t_ms": 8.0, "x": 360.0, "y": 240.0, "scale": 1.0 }] },
        }),
    );
    edit(&mut s, &mut undone, "surface.pier", json!({ "steps": [[-160, 146], [-160, 174]], "head": 12, "name": "Coal Wharf" }));

    // Streets, square, garden and street junctions.
    let high = edit(
        &mut s,
        &mut undone,
        "route.draw",
        json!({ "class": "main_street", "curve": "straight", "name": "High Street", "steps": [[-320, 0], [0, 0], [320, 0]] }),
    )["ids"]["object"]
        .as_u64()
        .unwrap();
    let _cross = edit(
        &mut s,
        &mut undone,
        "route.draw",
        json!({ "class": "street", "curve": "straight", "name": "Cross Street", "steps": [[0, -300], [0, 0], [0, 260]] }),
    )["ids"]["object"]
        .as_u64()
        .unwrap();
    let lane = edit(
        &mut s,
        &mut undone,
        "route.draw",
        json!({ "class": "alley", "curve": "straight", "name": "South Lane", "steps": [[-220, -130], [0, -130], [220, -130]] }),
    )["ids"]["object"]
        .as_u64()
        .unwrap();
    let spur = edit(&mut s, &mut undone, "route.draw", json!({ "class": "alley", "curve": "straight", "name": "East Lane", "steps": [[210, -80], [210, 80]] }))
        ["ids"]["object"]
        .as_u64()
        .unwrap();
    let joined = edit(&mut s, &mut undone, "junction.join", json!({ "routes": [high, spur], "at": [210, 0], "reach": 10 }));
    let junc = joined["junction"].as_u64().unwrap();
    edit(&mut s, &mut undone, "junction.move", json!({ "id": junc, "at": [214, 4] }));
    edit(&mut s, &mut undone, "junction.dissolve", json!({ "id": junc }));
    edit(&mut s, &mut undone, "route.restyle", json!({ "ids": [spur], "class": "street", "width": 110 }));

    let square = edit(
        &mut s,
        &mut undone,
        "surface.draw",
        json!({ "kind": "square", "name": "Market Square", "outline": [[-45, -35], [45, -35], [45, 35], [-45, 35]], "core": "city.ground" }),
    )["ids"]["object"]
        .as_u64()
        .unwrap();
    edit(
        &mut s,
        &mut undone,
        "surface.draw",
        json!({ "kind": "garden", "name": "Abbey Green", "outline": [[70, 30], [180, 30], [180, 110], [70, 110]], "core": "city.ground" }),
    );

    // Rows of houses changed by hand, cleared on a side street, a quarter, a wall with gates, and landmarks.
    let children_of = |s: &Session, owner_id: u64| -> Vec<u64> {
        s.map()
            .unwrap()
            .objects()
            .iter()
            .filter_map(|o| match o.payload() {
                fantasymapcraft_doc::Payload::Instance { area: Some((owner, _)), placement, .. } if owner.raw() == owner_id && !placement.tombstone => {
                    Some(o.id().raw())
                }
                _ => None,
            })
            .collect()
    };
    edit(&mut s, &mut undone, "houses.row", json!({ "street": high, "seed": 3 }));
    let houses = children_of(&s, high);
    assert!(houses.len() >= 4, "expected houses along High Street, got {}", houses.len());
    let (h0, h1, h2, h3) = (houses[0], houses[1], houses[2], houses[3]);
    edit(&mut s, &mut undone, "object.move", json!({ "ids": [h0], "offset": [3.0, -4.0] }));
    edit(&mut s, &mut undone, "object.transform", json!({ "ids": [h1], "rotate_by": 12.0, "scale_by": 1.1, "flip": "toggle" }));
    edit(&mut s, &mut undone, "symbol.swap", json!({ "ids": [h2], "seed": 91 }));
    edit(&mut s, &mut undone, "object.restyle", json!({ "ids": [h2], "role": "roof_tile", "colour": "#8b4232" }));
    edit(&mut s, &mut undone, "object.rename", json!({ "id": h0, "name": "Guildhall" }));
    edit(&mut s, &mut undone, "object.set_locked", json!({ "ids": [h3], "locked": true }));
    edit(&mut s, &mut undone, "houses.row", json!({ "street": high, "side": "left", "density": 0.75, "seed": 6 }));

    edit(&mut s, &mut undone, "houses.row", json!({ "street": spur, "seed": 4 }));
    assert!(!children_of(&s, spur).is_empty());
    edit(&mut s, &mut undone, "houses.clear", json!({ "street": spur }));

    let ward = edit(
        &mut s,
        &mut undone,
        "houses.quarter",
        json!({ "outline": [[-240, -260], [240, -260], [240, -45], [-240, -45]], "name": "South Ward", "seed": 2, "backs": 0.6, "trees": 0.5 }),
    )["quarter"]
        .as_u64()
        .unwrap();
    edit(&mut s, &mut undone, "houses.quarter", json!({ "quarter": ward, "density": 0.75, "seed": 5 }));

    let wall_out =
        edit(&mut s, &mut undone, "walls.draw", json!({ "steps": [[-280, -280], [280, -280], [280, 125], [-280, 125]], "closed": true, "name": "Town Wall" }));
    let wall = wall_out["wall"].as_u64().unwrap();
    let wall_parts = children_of(&s, wall);
    assert!(wall_parts.len() >= 5, "closed wall crossing streets must place towers and gates: {wall_out}");
    edit(&mut s, &mut undone, "walls.edit", json!({ "wall": wall, "spacing": 110.0, "width": 5.0 }));

    let standalone =
        |s: &Session| s.map().unwrap().objects().iter().filter(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::Instance { area: None, .. })).count();
    let standalone_before = standalone(&s);
    edit(&mut s, &mut undone, "houses.landmarks", json!({ "seed": 1 }));
    assert!(standalone(&s) > standalone_before, "town landmarks placed");
    edit(&mut s, &mut undone, "route.edit", json!({ "id": lane, "steps": [{ "move": { "index": 1, "x": 0, "y": -118 } }] }));

    // Placed symbols, park fill & spray, rederive after a frozen street cut, copy/paste/crop/erase.
    let church =
        edit(&mut s, &mut undone, "symbol.place", json!({ "slot": "town.church", "x": -145, "y": 65, "face_street": true }))["ids"]["object"].as_u64().unwrap();
    let park = edit(
        &mut s,
        &mut undone,
        "scatter.fill",
        json!({
            "name": "Abbey Trees",
            "polygon": [[[70, 30], [180, 30], [180, 110], [70, 110]]],
            "mix": [{ "slot": "town.tree" }],
            "spacing": 0.45,
            "seed": 4,
        }),
    )["ids"]["object"]
        .as_u64()
        .unwrap();
    edit(&mut s, &mut undone, "scatter.update", json!({ "fill": park, "density": 0.95, "seed": 8 }));
    edit(&mut s, &mut undone, "scatter.unlink", json!({ "fill": park, "role": "avoid", "of": { "core": "city.water" } }));
    edit(&mut s, &mut undone, "scatter.link", json!({ "fill": park, "role": "avoid", "of": { "core": "city.water" } }));
    edit(&mut s, &mut undone, "scatter.adapt", json!({ "fills": [park], "on": false }));
    edit(&mut s, &mut undone, "route.draw", json!({ "class": "alley", "curve": "straight", "steps": [[60, 70], [190, 70]] }));
    edit(&mut s, &mut undone, "scatter.rederive", json!({ "fill": park }));
    edit(&mut s, &mut undone, "scatter.adapt", json!({ "fills": [park], "on": true }));

    let one_tree = children_of(&s, park)[0];
    edit(&mut s, &mut undone, "object.move", json!({ "ids": [one_tree], "offset": [4.0, -3.0] }));
    edit(&mut s, &mut undone, "scatter.release", json!({ "fill": park }));

    edit(
        &mut s,
        &mut undone,
        "scatter.spray",
        json!({
            "device": "synthetic",
            "default_scale": 1.0,
            "half_width": 25.0,
            "samples": [{ "t_ms": 0.0, "x": -260.0, "y": 210.0, "scale": 1.0 }, { "t_ms": 8.0, "x": -120.0, "y": 210.0, "scale": 1.0 }, { "t_ms": 16.0, "x": 20.0, "y": 210.0, "scale": 1.0 }],
            "mix": [{ "slot": "town.tree" }],
            "core": "city.ground",
            "spacing": 0.7,
            "seed": 12,
        }),
    );
    edit(&mut s, &mut undone, "object.erase", json!({ "path": [[-260, 210], [20, 210]], "radius": 35.0, "slots": ["town.tree"] }));

    let dup = edit(&mut s, &mut undone, "object.duplicate", json!({ "ids": [church], "offset": [-45.0, 0.0] }));
    let dup_id = dup["copies"][0].as_u64().unwrap();
    edit(&mut s, &mut undone, "object.delete", json!({ "ids": [dup_id] }));
    let copied = run(&mut s, "object.copy", json!({ "ids": [church] }))["arrangement"].clone();
    edit(&mut s, &mut undone, "object.paste", json!({ "arrangement": copied, "at": [3000.0, -200.0] }));
    edit(&mut s, &mut undone, "map.crop", json!({}));

    // Names, finishes and layer management.
    let n_square =
        edit(&mut s, &mut undone, "label.add", json!({ "text": "Market Square", "style": "names.default", "anchor": { "point": [0, 5] } }))["ids"]["object"]
            .as_u64()
            .unwrap();
    let _n_crowd = edit(&mut s, &mut undone, "label.add", json!({ "text": "Old Cross", "style": "names.default", "anchor": { "point": [2, 6] } }));
    let n_church = edit(
        &mut s,
        &mut undone,
        "label.add",
        json!({ "text": "St Anne", "style": "names.small", "anchor": { "point": [-195, 105] }, "leader": church }),
    )["ids"]["object"]
        .as_u64()
        .unwrap();
    let n_ward = edit(
        &mut s,
        &mut undone,
        "label.add",
        json!({ "text": "South Ward", "style": "names.region", "anchor": { "curve": [[-180, -155], [0, -165], [180, -155]] } }),
    )["ids"]["object"]
        .as_u64()
        .unwrap();
    edit(&mut s, &mut undone, "label.edit", json!({ "id": n_square, "text": "Great Market" }));
    edit(&mut s, &mut undone, "label.move", json!({ "id": n_ward, "anchor": { "curve": [[-180, -160], [0, -172], [180, -160]] } }));
    edit(&mut s, &mut undone, "label.restyle", json!({ "id": n_church, "style": "names.default" }));
    edit(&mut s, &mut undone, "look.outline", json!({ "style": "names.default", "halo": "thin" }));
    edit(&mut s, &mut undone, "label.arrange", json!({}));

    edit(&mut s, &mut undone, "finish.frame", json!({ "style": "checked", "inset": 24.0 }));
    edit(&mut s, &mut undone, "finish.scale_bar", json!({ "x": -180.0, "y": 360.0, "distance": 200.0, "divisions": 4, "style": "names.small" }));
    edit(&mut s, &mut undone, "finish.title", json!({ "text": "Ashby Cross", "subtitle": "by the canal", "x": 0.0, "y": -380.0, "size": 0.7 }));
    edit(&mut s, &mut undone, "finish.place_key", json!({ "title": "Places", "x": -480.0, "y": -320.0, "order": [square, church] }));

    let chapels = edit(&mut s, &mut undone, "symbol.place", json!({ "slot": "town.church", "x": -230, "y": 65 }))["ids"]["object"].as_u64().unwrap();
    edit(&mut s, &mut undone, "layer.group", json!({ "ids": [church, chapels], "name": "Churches" }));
    let notes = edit(&mut s, &mut undone, "layer.add", json!({ "core": "city.names", "name": "Notes" }))["ids"]["layer"].as_u64().unwrap();
    edit(&mut s, &mut undone, "object.to_layer", json!({ "ids": [n_church], "layer": notes }));
    edit(&mut s, &mut undone, "layer.rename", json!({ "layer": notes, "name": "Town notes" }));
    edit(&mut s, &mut undone, "layer.set_opacity", json!({ "layer": notes, "opacity": 70 }));
    edit(&mut s, &mut undone, "layer.set_size_multiplier", json!({ "layer": notes, "multiplier": 1.15 }));
    let scratch = edit(&mut s, &mut undone, "layer.add", json!({ "core": "city.names", "name": "Scratch" }))["ids"]["layer"].as_u64().unwrap();
    edit(&mut s, &mut undone, "layer.reorder", json!({ "layer": scratch, "sibling": notes, "place": "below" }));
    edit(&mut s, &mut undone, "layer.move", json!({ "layer": scratch, "to": 0 }));
    edit(&mut s, &mut undone, "layer.set_visible", json!({ "layer": scratch, "on": false }));
    let before_remove = hash(&s);
    let remove_cmd = edit(&mut s, &mut undone, "layer.remove", json!({ "layer": scratch }))["command"].as_u64().unwrap();
    let lock_cmd = edit(&mut s, &mut undone, "layer.set_locked", json!({ "core": "city.walls", "on": true }))["command"].as_u64().unwrap();

    // Multi-step history commands (`history.undo_to` and `history.redo_to`) across two town edits.
    let final_hash = hash(&s);
    run(&mut s, "history.undo_to", json!({ "command": remove_cmd }));
    assert_eq!(hash(&s), before_remove, "history.undo_to restored the town before layer.remove");
    run(&mut s, "history.redo_to", json!({ "command": lock_cmd }));
    assert_eq!(hash(&s), final_hash, "history.redo_to restored the finished town");

    if fantasymapcraft_tools::host_fonts().is_empty() {
        undone.insert("label.arrange".to_owned());
    }

    // Every core layer of the town except its paper sheet holds content.
    let described = run(&mut s, "map.describe", json!({}));
    for layer in described["layers"].as_array().unwrap().iter().filter(|l| l["id"] != "city.paper") {
        let count: u64 = layer["nodes"].as_array().unwrap().iter().filter_map(|n| n["objects"].as_u64()).sum();
        assert!(count > 0, "empty City core layer: {layer}");
    }

    let edits = registry.all().filter(|t| t.modes.contains(MapKind::City) && t.effects.contains(Effects::EDITS));
    let missing: Vec<&str> = edits.map(|t| t.id).filter(|id| !undone.contains(*id) && !LEFT_OUT.iter().any(|(l, _)| l == id)).collect();
    assert_eq!(
        missing,
        ["history.redo", "history.redo_to", "history.undo", "history.undo_to", "map.new"],
        "every editing command that works in City must be undone and redone whole"
    );
}
