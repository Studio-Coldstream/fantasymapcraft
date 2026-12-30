//! Map files that no save of ours writes and every later version must read: one that says what is so without being said, and those where
//! every number, text and list is as small or as large as it may be. Each is another golden map, changed place by place wherever the
//! program takes the change, so what of it is there is for [`Coverage`] to tell, and what is not must be in [`LEFT_OUT`].

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::{entries, opened, with_document};
use crate::coverage::{Coverage, End, Limit, Spot, limit, usual};

/// The schema of a map file.
const SCHEMA: &str = include_str!("../../../../docs/map-format.schema.json");

/// The ends that no golden map reaches, each named as [`Coverage::all`] does but for its value, and why not. A later version may not refuse them
/// either; here only docs/map-format.md says so.
pub const LEFT_OUT: [(&str, &[&str]); 7] = [
    (
        "so long that one map with it would be tens of megabytes, or take a computer minutes",
        &[
            "Base.runs at its greatest",
            "Document.objects at its greatest",
            "GenerationRecord.outputs at its greatest",
            "Outline.spans at its greatest",
            "Outline.spans[] at its greatest",
            "Painted.entries at its greatest",
            "Polygon.holes at its greatest",
            "Polygon.holes[] at its greatest",
            "Polygon.outer at its greatest",
            "ReferencePicture.file at its greatest",
            "Region at its greatest",
            "Tips.runs at its greatest",
        ],
    ),
    (
        "as long as the steps of its road, which are at their greatest in a road without them",
        &["Line.junctions at its greatest", "StreetHouses.keys at its greatest", "StreetHouses.rows at its greatest"],
    ),
    (
        "a wall plan is walls that meet: one that large would have to be drawn",
        &[
            "PlanOpening.at at its greatest",
            "PlanOpening.width at its greatest",
            "PlanWall.a[] at its greatest",
            "PlanWall.a[] at its least",
            "PlanWall.b[] at its greatest",
            "PlanWall.b[] at its least",
            "PlanWall.right at its least",
            "WallPlan.cell_log2 at its greatest",
            "WallPlan.next_room at its least",
            "WallPlan.next_wall at its least",
            "WallPlan.openings at its greatest",
            "WallPlan.rooms at its greatest",
            "WallPlan.walls at its greatest",
        ],
    ),
    (
        "a place in another list, which is not that long, or a key in it, which is never 0",
        &[
            "HouseRow.between[] at its greatest",
            "HouseRow.between[] at its least",
            "SettledRun.segments at its least",
            "StepJunction.step at its greatest",
            "StepJunction.step at its least",
            "TipRun.first_segment at its greatest",
        ],
    ),
    (
        "what else must be so keeps it from that end: a kind of map has its core layers, a picture is more than a letter, a grid is moved by less than a cell",
        &["Document.layers at its greatest", "ReferencePicture.file at its least", "TravelGrid.offset_mu[] at its greatest"],
    ),
    (
        "what a program says of itself and of its journal, in a file that no map changes",
        &[
            "Meta.app_version at its greatest",
            "Meta.app_version at its least",
            "Meta.id_floor at its greatest",
            "Meta.id_floor at its least",
            "Meta.seq_high_water at its greatest",
            "Meta.seq_high_water at its least",
            "Meta.version at its least",
        ],
    ),
    ("a map one unit wide has nothing in it to read", &["Limits.max_extent_mu at its least"]),
];

/// Whether [`LEFT_OUT`] has `what`, as [`Coverage::all`] names it.
pub fn left_out(what: &str) -> bool {
    LEFT_OUT.iter().any(|(_, ends)| ends.iter().any(|end| what.strip_prefix(end).is_some_and(|value| value.starts_with(", "))))
}

/// The longest list or text that is made: what may be longer is for a computer with the time.
const LONGEST: usize = 4096;

/// Where the ids of layers that are made begin: past all that a small map has.
const FRESH: usize = 1 << 40;

/// How many places are tried for each thing.
const TRIES: usize = 7;

/// One value put in one place; `what` it is there for.
#[derive(Clone)]
struct Change {
    what: String,
    pointer: String,
    to: Value,
}

/// `bytes` with every field said that is left out and stands for something.
pub fn said(bytes: &[u8]) -> Result<Vec<u8>, String> {
    // Each place is a thing of its own, for each is to be said.
    changed(
        bytes,
        &|spot| match spot.value {
            None => usual(spot.at, spot.node).map(|_| format!("{} {}", spot.at, spot.pointer)).into_iter().collect(),
            Some(_) => Vec::new(),
        },
        &|spot, _| usual(spot.at, spot.node),
    )
}

/// `bytes` with each number, text and list at its `end`, in one place where it may be.
pub fn stretched(bytes: &[u8], end: End) -> Result<Vec<u8>, String> {
    let ends = |spot: &Spot| limit(spot.kind, spot.node, end).into_iter().filter(|l| !left_out(&end.of(spot.kind, l))).collect::<Vec<_>>();
    // A town wall has a key for each step, so both lists are long at once.
    let wall = |spot: &Spot| spot.at == "TownWall" && end == End::Greatest;
    let of_its_own = |spot: &Spot| wall(spot).then(|| LONG_WALL.to_owned());
    changed(bytes, &|spot| ends(spot).iter().map(|l| format!("{} {l:?}", spot.kind)).chain(of_its_own(spot)).collect(), &|spot, what| {
        if what == LONG_WALL {
            return long_wall(spot.value?);
        }
        ends(spot).iter().find(|l| what.ends_with(&format!(" {l:?}"))).and_then(|l| reached(spot, l))
    })
}

/// What the change that makes a town wall long goes by.
const LONG_WALL: &str = "a long wall";

fn long_wall(wall: &Value) -> Option<Value> {
    let mut wall = wall.clone();
    *wall.get_mut("steps")? = (0..LONGEST).map(|i| another("Line.steps", &[], i)).collect::<Option<_>>()?;
    *wall.get_mut("keys")? = (1..=LONGEST).collect();
    Some(wall)
}

/// `bytes` changed place by place: `things` says what a place may show, by name, and `value` what it is to have for one of them. Each thing is
/// shown once, in the first of its places where the file opens with it.
fn changed(bytes: &[u8], things: &dyn Fn(&Spot) -> Vec<String>, value: &dyn Fn(&Spot, &str) -> Option<Value>) -> Result<Vec<u8>, String> {
    let schema: Value = serde_json::from_str(SCHEMA).map_err(|e| e.to_string())?;
    let coverage = Coverage::new(&schema)?;
    let [_, document] = entries(bytes)?;
    let mut document: Value = serde_json::from_str(&document).map_err(|e| e.to_string())?;
    let takes = |document: &Value| with_document(bytes, document).and_then(|b| opened(&b)).is_ok();
    let mut done: Vec<Change> = Vec::new();
    for round in 0..TRIES {
        // Where each thing that is not there yet is tried now: what is in a place that was changed is left as it is.
        let mut places: BTreeMap<String, Vec<String>> = BTreeMap::new();
        coverage.document(&document, &mut |spot| {
            for what in things(spot) {
                places.entry(what).or_default().push(spot.pointer.to_owned());
            }
        });
        let free = |what: &str, pointer: &str| !done.iter().any(|d| d.what == what || within(&d.pointer, pointer));
        let tried: BTreeSet<(String, String)> =
            places.into_iter().filter_map(|(what, at)| at.into_iter().filter(|p| free(&what, p)).nth(round).map(|p| (p, what))).collect();
        let mut now = Vec::new();
        coverage.document(&document, &mut |spot| {
            for what in things(spot) {
                let key = (spot.pointer.to_owned(), what);
                if tried.contains(&key) {
                    now.extend(value(spot, &key.1).map(|to| Change { what: key.1, pointer: key.0, to }));
                }
            }
        });
        // What holds others comes first, so that what is in it is as it was put there.
        now.sort_by_key(|c| c.pointer.matches('/').count());
        put(&mut document, &now, &takes, &mut done);
    }
    with_document(bytes, &document)
}

/// Whether the place `inner` is `outer`, or in it.
fn within(inner: &str, outer: &str) -> bool {
    inner.strip_prefix(outer).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Makes `changes` in `document`, all that it `takes`: together, or else each half by itself.
fn put(document: &mut Value, changes: &[Change], takes: &dyn Fn(&Value) -> bool, done: &mut Vec<Change>) {
    let mut now = document.clone();
    if changes.is_empty() {
        return;
    }
    if changes.iter().all(|c| place(&mut now, c)) && takes(&now) {
        *document = now;
        done.extend_from_slice(changes);
    } else if changes.len() > 1 {
        let (first, second) = changes.split_at(changes.len() / 2);
        put(document, first, takes, done);
        put(document, second, takes, done);
    }
}

/// Puts one value in its place; whether there is such a place.
fn place(document: &mut Value, change: &Change) -> bool {
    let Some((holder, field)) = change.pointer.rsplit_once('/') else { return false };
    match document.pointer_mut(holder) {
        Some(Value::Object(o)) => _ = o.insert(field.to_owned(), change.to.clone()),
        Some(Value::Array(a)) => match field.parse::<usize>().ok().and_then(|i| a.get_mut(i)) {
            Some(item) => *item = change.to.clone(),
            None => return false,
        },
        _ => return false,
    }
    true
}

/// What `spot` has, as far as `limit` lets it go. A list is made longer only where its items need not agree with anything else.
fn reached(spot: &Spot, limit: &Limit) -> Option<Value> {
    match limit {
        Limit::Number(n) => Some(if spot.node["type"] == "number" { json!(n.as_f64()?) } else { n.clone() }),
        Limit::Text(n) => (*n <= LONGEST).then(|| json!("n".repeat(*n))),
        Limit::List(n) => {
            let items = spot.value.map_or(Some(&[][..]), |v| v.as_array().map(Vec::as_slice))?;
            if *n <= items.len() {
                return Some(json!(items[..*n]));
            }
            (*n <= LONGEST).then(|| (0..*n).map(|i| another(spot.kind, items, i)).collect::<Option<Vec<_>>>().map(Value::Array))?
        }
    }
}

/// The item `i` of a long list `at` that has these `items` now.
fn another(at: &str, items: &[Value], i: usize) -> Option<Value> {
    let with = |field: &str, to: Value| {
        let mut item = items.first()?.clone();
        *item.get_mut(field)? = to;
        Some(item)
    };
    let kept = items.get(i).cloned();
    match at {
        "BackBuildings.mix" | "Document.records" | "FillArea.mix" | "HouseStyle.mix" | "Part.knots" | "QuarterTrees.mix" => items.first().cloned(),
        "Channel.samples" => Some(json!([i as f64 / 4095.0, 1.0])),
        "CoreLayer.nodes" => kept.or_else(|| with("id", json!(FRESH + i))),
        "Curve.points" => Some(json!([i as f64 / 7.0, i as f64 / 7.0])),
        "Document.packs" => kept.or_else(|| with("id", json!(format!("zz.{i:03}")))),
        "FillArea.sources" => Some(json!({ "role": "avoid", "of": { "object": i + 1 } })),
        "GenerationRecord.packs" => with("id", json!(format!("pack.{i:03}"))),
        "GenerationRecord.params" => with("name", json!(format!("param.{i:03}"))),
        "LabelAnchor.curve.curve" | "Line.steps" => Some(json!([i * 256, i % 2 * 256])),
        "LookOverrides.colours" | "StyleOverrides.colours" => Some(json!({ "role": format!("role.{i:02}"), "rgba": [i, 0, 0, 255] })),
        "LookOverrides.outlines" => with("style", json!(format!("style.{i:02}"))),
        "MapLook.filled_from" => Some(json!(format!("zz.{:03}", i + 200))),
        "MapSettings.colours" => Some(json!({ "name": format!("Colour {i}"), "rgb": [i, 0, 0] })),
        "PlaceKey.order" => Some(json!(i + 1)),
        "Ribbon.parts" => {
            let mut knot = items.first()?["knots"][0].clone();
            *knot.get_mut("u")? = json!(i);
            Some(json!({ "knots": [knot] }))
        }
        "RoadBridges.over" => Some(json!({ "river": i + 1, "size": 1.5 })),
        _ => None,
    }
}
