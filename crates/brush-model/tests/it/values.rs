//! Round trips, and refusals that hold for values built in code and values read from files alike.

use fantasymapcraft_base::{Limits, Sample, Tool};
use fantasymapcraft_brush_model::recipe::{Curve, Deposit, EdgeTerm, Length, Level, Nib, RoughStyle};
use fantasymapcraft_brush_model::{BrushId, BrushModelError, Device, Entry, EntryContent, Owner, Painted, Recipe, Ribbon, StrokeInput};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{id, ink_mark, land_fill, painted, ribbon};

fn round_trip<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(v: &T) {
    let json = serde_json::to_string(v).unwrap();
    assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), v, "{json}");
}

/// What `validate` refuses, reading refuses too: the written form of a refused value does not
/// come back.
fn refused_both_ways<T: Serialize + DeserializeOwned>(v: &T, validate: impl Fn(&T) -> Result<(), BrushModelError>, what: &str) {
    assert!(validate(v).is_err(), "{what}: accepted in code");
    let json = serde_json::to_string(v).unwrap();
    assert!(serde_json::from_str::<T>(&json).is_err(), "{what}: read back from {json}");
}

fn stroke() -> StrokeInput {
    let s = |t_ms: f64, x: f64| Sample { t_ms, x, y: -3.5, scale: 0.5, pressure: Some(0.5), tilt: None, twist: None, tool: Tool::Pen };
    StrokeInput { device: Device::Pen, samples: vec![s(0.0, 1.0), s(8.0, 2.0), s(8.0, 2.5), s(16.0, 4.0)] }
}

/// Reads `$json` as `$ty` through every public way in: the type's own `deserialize` named directly
/// (which would pick an unchecked inherent function if one existed), `from_str`, and inside a list
/// and an option. Each must refuse.
macro_rules! refused_every_way {
    ($ty:ty, $json:expr) => {{
        let json: String = $json;
        let what = stringify!($ty);
        assert!(<$ty>::deserialize(&mut serde_json::Deserializer::from_str(&json)).is_err(), "{what}::deserialize accepted {json}");
        assert!(serde_json::from_str::<$ty>(&json).is_err(), "from_str::<{what}> accepted {json}");
        assert!(serde_json::from_str::<Vec<$ty>>(&format!("[{json}]")).is_err(), "Vec<{what}> accepted {json}");
        assert!(serde_json::from_str::<Option<$ty>>(&json).is_err(), "Option<{what}> accepted {json}");
    }};
}

#[test]
fn every_stored_type_is_read_only_through_its_checks() {
    use fantasymapcraft_brush_model::{Base, BaseRun, BaseRunContent, Outline, PolygonEntry};
    use serde::Deserialize;

    let mut r = land_fill();
    r.format = 2;
    refused_every_way!(Recipe, text(&r));
    let mut s = stroke();
    s.samples[2].t_ms = 1.0;
    refused_every_way!(StrokeInput, text(&s));
    let mut rb = ribbon(5);
    rb.parts[1].knots[0].u = 1;
    refused_every_way!(Ribbon, text(&rb));
    let mut p = painted();
    let Some(EntryContent::Polygon(fill)) = p.entries.first().map(|e| e.to_content()) else { panic!("the fixture starts with a fill") };
    let mut fill_json = serde_json::to_value(&fill).unwrap();
    fill_json["body"] = serde_json::json!([]);
    refused_every_way!(PolygonEntry, fill_json.to_string());
    // A shared entry or run holds only what its checks passed (P1b-M1a): its constructor
    // refuses what reading refuses, and reading it as a handle refuses too.
    let mut fill_body = fill.clone();
    fill_body.body = fantasymapcraft_geom::MultiPolygon::empty();
    assert!(Entry::polygon(fill_body.clone()).is_err(), "Entry::polygon accepted an empty body");
    let entry_json = serde_json::json!({ "polygon": fill_json }).to_string();
    refused_every_way!(Entry, entry_json.clone());
    refused_every_way!(EntryContent, entry_json);
    let base = p.base.clone().unwrap();
    let mut run = base.runs[0].to_content();
    run.channels[0].samples[0][1] = 4.5;
    assert!(BaseRun::new(run.clone()).is_err(), "BaseRun::new accepted a roughness past its range");
    refused_every_way!(BaseRun, text(&run));
    refused_every_way!(BaseRunContent, text(&run));
    let mut base_json = serde_json::to_value(&base).unwrap();
    base_json["runs"][0] = serde_json::to_value(&run).unwrap();
    refused_every_way!(Base, base_json.to_string());
    let mut outline_json = serde_json::to_value(&p.outline).unwrap();
    outline_json["spans"][0][0]["t"] = serde_json::json!([0.5, 0.5]);
    refused_every_way!(Outline, outline_json.to_string());
    p.entries.clear();
    refused_every_way!(Painted, text(&p));
}

/// The parts of stored values that carry a constraint are checked when read on their own too.
#[test]
fn every_constrained_part_is_read_only_through_its_checks() {
    use fantasymapcraft_brush_model::recipe::{
        Body, Budget, Curve, Deposit, DepositTerm, EdgeTerm, Hand, Lattice, Length, Level, Map, MouseHand, Nib, Stabiliser,
    };
    use fantasymapcraft_brush_model::{Channel, Knot, Overrides, OwnerInterval, Part, SettledRun};
    use serde::Deserialize;

    let curve = r#"{"points":[[0,0],[1,1]]}"#;
    refused_every_way!(Curve, r#"{"points":[]}"#.into());
    refused_every_way!(Curve, r#"{"points":[[0,0],[0.5,1],[1,0]]}"#.into());
    refused_every_way!(Overrides, r#"{"size_scale":1000}"#.into());
    refused_every_way!(Overrides, r#"{"pressure":{"points":[[1,0],[0,1]]}}"#.into());
    let knot = |tilt_x: i32, u: i64| format!(r#"{{"x":0,"y":0,"u":{u},"dt_ms":1,"pressure":0,"tilt_x":{tilt_x},"tilt_y":0,"twist":0,"speed":0}}"#);
    refused_every_way!(Knot, knot(-20000, 0));
    refused_every_way!(Knot, knot(0, -1));
    refused_every_way!(Part, r#"{"knots":[]}"#.into());
    refused_every_way!(Part, format!(r#"{{"knots":[{}]}}"#, knot(20000, 0)));
    refused_every_way!(Channel, r#"{"output":"roughness","samples":[[0.5,0.1],[0.2,0.3]]}"#.into());
    refused_every_way!(SettledRun, r#"{"draw_scale":0,"segments":4}"#.into());
    refused_every_way!(SettledRun, r#"{"segments":0}"#.into());
    refused_every_way!(OwnerInterval, r#"{"owner":{"entry":1},"segment":0,"t":[0.5,0.5]}"#.into());
    refused_every_way!(Length, r#"{"px":-1}"#.into());
    refused_every_way!(Nib, r#"{"ellipse":{"aspect":0,"angle":0}}"#.into());
    refused_every_way!(Stabiliser, r#"{"pulled":{"px":0}}"#.into());
    refused_every_way!(MouseHand, format!(r#"{{"speed_to_pressure":{curve},"taper_in":{{"px":-2}},"taper_out":{{"px":0}}}}"#));
    refused_every_way!(
        Hand,
        format!(
            r#"{{"dejitter":2,"stabiliser":"none","prediction_ms":0,"mouse":{{"speed_to_pressure":{curve},"taper_in":{{"px":0}},"taper_out":{{"px":0}}}}}}"#
        )
    );
    refused_every_way!(Map, r#"{"input":"speed","output":"size","curve":{"points":[[0,0]]}}"#.into());
    refused_every_way!(Body, r#"{"nib":"round","size":{"px":0},"min_size_ratio":0.5,"end_taper":{"length":{"px":0}}}"#.into());
    refused_every_way!(EdgeTerm, r#"{"rough":{"amp":{"px":1},"scale":{"px":1},"octaves":0,"style":"smooth"}}"#.into());
    refused_every_way!(Lattice, r#"{"cells_across":0}"#.into());
    refused_every_way!(DepositTerm, r#"{"tooth":{"strength":2,"scale":{"px":1}}}"#.into());
    refused_every_way!(Level, r#"{"threshold":0,"tone":0.5}"#.into());
    refused_every_way!(Deposit, r#"{"levels":[]}"#.into());
    refused_every_way!(Budget, r#"{"max_vertices_per_mu":0,"max_cells":1,"max_instances":0}"#.into());
    // The hand's prediction and the budget's cell and instance counts, past their bounds.
    refused_every_way!(
        Hand,
        format!(
            r#"{{"dejitter":0,"stabiliser":"none","prediction_ms":101,"mouse":{{"speed_to_pressure":{curve},"taper_in":{{"px":0}},"taper_out":{{"px":0}}}}}}"#
        )
    );
    refused_every_way!(Budget, r#"{"max_vertices_per_mu":1,"max_cells":0,"max_instances":0}"#.into());
    refused_every_way!(Budget, r#"{"max_vertices_per_mu":1,"max_cells":16777217,"max_instances":0}"#.into());
    refused_every_way!(Budget, r#"{"max_vertices_per_mu":1,"max_cells":1,"max_instances":1048577}"#.into());
}

fn text<T: Serialize>(v: &T) -> String {
    serde_json::to_string(v).unwrap()
}

#[test]
fn unknown_fields_inside_samples_are_refused() {
    let json = serde_json::to_value(stroke()).unwrap();
    let mut misspelt = json.clone();
    misspelt["samples"][0]["presssure"] = serde_json::json!(0.8);
    assert!(serde_json::from_value::<StrokeInput>(misspelt).is_err(), "a misspelt field in a sample");
    let mut tilt = json.clone();
    tilt["samples"][0]["tilt"] = serde_json::json!({ "x": 0.1, "y": 0.0, "z": 0.2 });
    assert!(serde_json::from_value::<StrokeInput>(tilt).is_err(), "an unknown field in a tilt");
    let mut ok = json;
    ok["samples"][0]["tilt"] = serde_json::json!({ "x": 0.1, "y": 0.0 });
    assert!(serde_json::from_value::<StrokeInput>(ok).is_ok());
}

#[test]
fn stored_values_round_trip() {
    round_trip(&land_fill());
    round_trip(&ink_mark(8, 1 << 20));
    round_trip(&ribbon(5));
    round_trip(&stroke());
    let p = painted();
    assert!(p.validate(&Limits::default()).is_ok());
    round_trip(&p);
    round_trip(&Painted::default());
}

#[test]
fn recipes_out_of_range_are_refused() {
    let mut bad: Vec<(&str, Recipe)> = Vec::new();
    let mut r = land_fill();
    r.format = 2;
    bad.push(("a newer term-set version", r));
    let mut r = land_fill();
    r.hand.mouse.speed_to_pressure = Curve { points: vec![[0.0, 0.0], [0.6, 0.5], [0.4, 1.0]] };
    bad.push(("a curve going back", r));
    let mut r = land_fill();
    r.hand.mouse.speed_to_pressure = Curve { points: vec![[0.0, 0.0], [0.5, 0.8], [1.0, 0.3]] };
    bad.push(("a curve that rises and falls", r));
    let mut r = land_fill();
    r.hand.mouse.speed_to_pressure = Curve { points: (0..9).map(|i| [f64::from(i) / 8.0, 0.5]).collect() };
    bad.push(("a curve of nine points", r));
    let mut r = land_fill();
    r.body.nib = Nib::Ellipse { aspect: 0.0, angle: 0.0 };
    bad.push(("a nib with no width", r));
    let mut r = land_fill();
    r.body.size = Length::MapUnits(f64::INFINITY);
    bad.push(("an infinite size", r));
    let mut r = land_fill();
    r.body.size = Length::Px(0.0);
    bad.push(("a zero size", r));
    let mut r = land_fill();
    r.edge.push(EdgeTerm::Rough { amp: Length::Px(1.0), scale: Length::Px(1.0), octaves: 0, style: RoughStyle::Smooth });
    bad.push(("rough with no octaves", r));
    let mut r = land_fill();
    r.deposit = Some(Deposit { terms: vec![], levels: vec![Level { threshold: 0.5, tone: 0.5 }] });
    bad.push(("a deposit without a lattice", r));
    let mut r = ink_mark(8, 1 << 20);
    r.lattice = None;
    bad.push(("a rough mark without a lattice", r));
    let mut r = ink_mark(8, 1 << 20);
    r.deposit = Some(Deposit { terms: vec![], levels: vec![Level { threshold: 0.6, tone: 0.2 }, Level { threshold: 0.3, tone: 0.8 }] });
    bad.push(("tone levels out of order", r));
    for (what, r) in &bad {
        refused_both_ways(r, Recipe::validate, what);
    }
}

#[test]
fn recipes_name_only_known_terms_and_ids() {
    let json = serde_json::to_value(land_fill()).unwrap();
    let mut wet = json.clone();
    wet["edge"] = serde_json::json!([{ "rim": { "width": { "px": 2.0 } } }]);
    assert!(serde_json::from_value::<Recipe>(wet).is_err(), "a term outside the set");
    let mut extra = json.clone();
    extra["progress"] = serde_json::json!(1);
    assert!(serde_json::from_value::<Recipe>(extra).is_err(), "an unknown field");
    for bad in ["", "Land", "land fill", &"a".repeat(65)] {
        assert!(BrushId::new(bad).is_err(), "{bad:?}");
        let mut v = json.clone();
        v["id"] = serde_json::json!(bad);
        assert!(serde_json::from_value::<Recipe>(v).is_err(), "{bad:?}");
    }
}

#[test]
fn ribbons_and_strokes_out_of_range_are_refused() {
    let limits = Limits::default();
    let mut bad: Vec<(&str, Ribbon)> = Vec::new();
    let mut r = ribbon(5);
    r.parts[1].knots[0].u = 10;
    bad.push(("u going back across a part", r));
    let mut r = ribbon(5);
    r.parts[0].knots[0].u = -1;
    bad.push(("negative u", r));
    let mut r = ribbon(5);
    r.parts[0].knots[1].x = i64::MAX;
    bad.push(("a knot off the map", r));
    let mut r = ribbon(5);
    r.parts[0].knots[1].tilt_y = i16::MIN;
    bad.push(("tilt past flat", r));
    let mut r = ribbon(5);
    r.parts.push(fantasymapcraft_brush_model::Part { knots: vec![] });
    bad.push(("an empty part", r));
    let mut r = ribbon(5);
    r.parts[1].knots = (0..2049).map(|i| crate::knot(0, 0, 3000 + i)).collect();
    bad.push(("an oversized part", r));
    let mut r = ribbon(5);
    r.draw_scale = 0.0;
    bad.push(("a zero draw scale", r));
    let mut r = ribbon(5);
    r.overrides.size_scale = Some(1000.0);
    bad.push(("a huge size override", r));
    for (what, r) in &bad {
        refused_both_ways(r, |r| r.validate(&limits), what);
    }

    let mut s = stroke();
    s.samples[2].t_ms = 4.0;
    refused_both_ways(&s, |s| s.validate(&limits), "time going back");
    let mut s = stroke();
    s.samples[1].pressure = Some(2.0);
    refused_both_ways(&s, |s| s.validate(&limits), "pressure past 1");
    let mut s = stroke();
    s.samples[1].x = 2e6;
    refused_both_ways(&s, |s| s.validate(&limits), "a sample off the map");
    let mut s = stroke();
    s.samples.clear();
    refused_both_ways(&s, |s| s.validate(&limits), "no samples");
}

#[test]
fn painted_objects_own_every_edge_they_store() {
    let limits = Limits::default();
    let mut p = painted();
    p.entries.retain(|e| !matches!(&**e, EntryContent::Polygon(_)));
    refused_both_ways(&p, |p| p.validate(&limits), "an edge owned by a removed entry");

    let mut p = painted();
    let first = p.entries[0].clone();
    p.entries.push(first);
    refused_both_ways(&p, |p| p.validate(&limits), "two entries with one id");

    // The base's own outline may only be owned by its runs.
    let mut p = painted();
    let base = p.base.as_mut().unwrap();
    base.outline = crate::owned(crate::square(0, 0, 2048), Owner::Entry(id(10)));
    refused_both_ways(&p, |p| p.validate(&limits), "a base edge owned by an entry");

    // A roughness past its range: no run holds it (its constructor refuses it), and no stack is read
    // with it.
    let p = painted();
    let mut run = p.base.as_ref().unwrap().runs[0].to_content();
    run.channels[0].samples[1][1] = 4.5;
    assert!(fantasymapcraft_brush_model::BaseRun::new(run.clone()).is_err(), "a channel value past its range in code");
    let mut json = serde_json::to_value(&p).unwrap();
    json["base"]["runs"][0] = serde_json::to_value(&run).unwrap();
    assert!(serde_json::from_value::<Painted>(json).is_err(), "a channel value past its range read back");

    // A span names an edge of its owner's source boundary: a fill's body, or the base's outline.
    for owner in [Owner::Entry(id(10)), Owner::BaseRun(id(1))] {
        let p = painted();
        let mut spans = p.outline.to_spans();
        let span = spans[0].iter_mut().find(|s| s.interval.owner == owner).unwrap();
        span.interval.segment = 4;
        let p = Painted { outline: fantasymapcraft_brush_model::Outline::new(p.outline.to_region(), spans).unwrap(), ..p };
        assert!(matches!(p.validate(&limits), Err(BrushModelError::UnknownSource { segment: 4, .. })), "{owner:?}");
        refused_both_ways(&p, |p| p.validate(&limits), "a span naming a fifth edge of a square");
    }

    // A run settling made names its entry's body's segments, as many as it recorded (P1b-O6).
    let settled = |segments: u64| {
        let mut p = painted();
        with_run(&mut p, |r| r.settled = Some(fantasymapcraft_brush_model::SettledRun { draw_scale: Some(1.0), segments, tips: None }));
        let mut spans = p.outline.to_spans();
        spans[0].iter_mut().find(|s| s.interval.owner == Owner::BaseRun(id(1))).unwrap().interval.segment = 4;
        Painted { outline: fantasymapcraft_brush_model::Outline::new(p.outline.to_region(), spans).unwrap(), ..p }
    };
    settled(5).validate(&limits).unwrap();
    refused_both_ways(&settled(4), |p| p.validate(&limits), "a settled run's span naming a fifth edge of a four-edge body");
    // The same bound holds in the base's own outline, coast a later entry may hide (review round 1).
    let hidden = |segments: u64| {
        let mut p = painted();
        with_run(&mut p, |r| r.settled = Some(fantasymapcraft_brush_model::SettledRun { draw_scale: None, segments, tips: None }));
        let base = p.base.as_mut().unwrap();
        let mut spans = base.outline.to_spans();
        spans[0][0].interval.segment = 4;
        base.outline = fantasymapcraft_brush_model::Outline::new(base.outline.to_region(), spans).unwrap();
        p
    };
    hidden(5).validate(&limits).unwrap();
    refused_both_ways(&hidden(4), |p| p.validate(&limits), "a settled run's hidden base span naming a fifth edge of a four-edge body");
    // A run without `settled` keeps the old rule: its base spans are not checked.
    let mut p = hidden(5);
    with_run(&mut p, |r| r.settled = None);
    p.validate(&limits).unwrap();
}

/// `p` with its base's first run made again with `change` (a run is immutable, P1b-M1a).
fn with_run(p: &mut Painted, change: impl FnOnce(&mut fantasymapcraft_brush_model::BaseRunContent)) {
    let runs = &mut p.base.as_mut().unwrap().runs;
    let mut run = runs[0].to_content();
    change(&mut run);
    runs[0] = fantasymapcraft_brush_model::BaseRun::new(run).unwrap();
}

/// A shore tip table (R5 CO2a) is checked whole, in code and when read, on a fill and on a
/// settled run alike: refused out of order, overlapping (two runs from one segment), not starting
/// at segment 0, starting a run past its owner's segments, over [`MAX_TIP_RUNS`], empty, with two
/// runs in a row of one brush (one look, two tables), or with a draw scale that is not a finite
/// positive number; and on a settled run with a ribbon's draw scale beside it. What is accepted
/// round-trips; a stack without tips writes no `tips`.
#[test]
fn tip_tables_out_of_order_overlapping_or_out_of_bounds_are_refused() {
    use fantasymapcraft_brush_model::{MAX_TIP_RUNS, PolygonEntry, SettledRun, TipRun, Tips};
    let limits = Limits::default();
    assert!(!serde_json::to_string(&painted()).unwrap().contains("tips"), "no tips, none written");
    let run = |first_segment: u32, name: &str| TipRun { first_segment, brush: crate::brush(name) };
    let ok = Tips { moved: [0; 2], draw_scale: 1.0, runs: vec![run(0, "land-beach"), run(2, "land-rocky"), run(3, "land-beach")] };
    // The fill is a square: four source segments, 0 to 3.
    let EntryContent::Polygon(fill) = painted().entries[0].to_content() else { panic!("a fill") };
    let with_fill_tips = |tips: Tips| {
        let mut p = painted();
        p.entries[0] = Entry::polygon(PolygonEntry { tips: Some(tips), ..fill.clone() }).unwrap();
        p
    };
    let fill_json = |tips: &Tips| {
        let mut json = serde_json::to_value(painted()).unwrap();
        json["entries"][0]["polygon"]["tips"] = serde_json::to_value(tips).unwrap();
        json
    };
    let run_json = |settled: &SettledRun| {
        let mut json = serde_json::to_value(painted()).unwrap();
        json["base"]["runs"][0]["settled"] = serde_json::to_value(settled).unwrap();
        json
    };
    let tipped = with_fill_tips(ok.clone());
    tipped.validate(&limits).unwrap();
    round_trip(&tipped);
    let settled = SettledRun { draw_scale: None, segments: 4, tips: Some(ok.clone()) };
    serde_json::from_value::<Painted>(run_json(&settled)).unwrap();

    let many = Tips {
        moved: [0; 2],
        draw_scale: 1.0,
        runs: (0..=MAX_TIP_RUNS as u32).map(|k| run(k, if k % 2 == 0 { "land-beach" } else { "land-rocky" })).collect(),
    };
    let bad: Vec<(&str, Tips)> = vec![
        ("out of order", Tips { runs: vec![run(0, "land-beach"), run(3, "land-rocky"), run(2, "land-beach")], ..ok.clone() }),
        ("overlapping", Tips { runs: vec![run(0, "land-beach"), run(2, "land-rocky"), run(2, "land-beach")], ..ok.clone() }),
        ("not from segment 0", Tips { runs: vec![run(1, "land-beach"), run(2, "land-rocky")], ..ok.clone() }),
        ("past the body", Tips { runs: vec![run(0, "land-beach"), run(4, "land-rocky")], ..ok.clone() }),
        ("empty", Tips { runs: Vec::new(), ..ok.clone() }),
        ("two runs of one brush in a row", Tips { runs: vec![run(0, "land-beach"), run(2, "land-beach")], ..ok.clone() }),
        ("a draw scale of 0", Tips { draw_scale: 0.0, ..ok.clone() }),
        ("a negative draw scale", Tips { draw_scale: -1.0, ..ok.clone() }),
        ("an infinite draw scale", Tips { draw_scale: f64::INFINITY, ..ok.clone() }),
        ("a draw scale that is not a number", Tips { draw_scale: f64::NAN, ..ok.clone() }),
        ("over the bound", many),
    ];
    for (what, tips) in &bad {
        assert!(tips.validate_within(4).is_err(), "{what}: the table accepted in code");
        assert!(Entry::polygon(PolygonEntry { tips: Some(tips.clone()), ..fill.clone() }).is_err(), "{what}: a fill accepted in code");
        assert!(serde_json::from_value::<Painted>(fill_json(tips)).is_err(), "{what}: a fill read back");
        let run = SettledRun { draw_scale: None, segments: 4, tips: Some(tips.clone()) };
        assert!(run.validate().is_err(), "{what}: a settled run accepted in code");
        assert!(serde_json::from_value::<Painted>(run_json(&run)).is_err(), "{what}: a settled run read back");
    }
    // A settled run's own bound: its segments.
    let short = SettledRun { draw_scale: None, segments: 3, tips: Some(ok.clone()) };
    assert!(short.validate().is_err() && serde_json::from_value::<Painted>(run_json(&short)).is_err(), "a tip past a settled run's segments");
    // A ribbon's run has a draw scale and no tips: never both.
    let both = SettledRun { draw_scale: Some(1.0), segments: 4, tips: Some(ok.clone()) };
    assert!(both.validate().is_err() && serde_json::from_value::<Painted>(run_json(&both)).is_err(), "a settled run with a draw scale and tips");
    // An unknown field in a run is refused.
    let mut json = fill_json(&ok);
    json["entries"][0]["polygon"]["tips"]["runs"][0]["width"] = serde_json::json!(1);
    assert!(serde_json::from_value::<Painted>(json).is_err(), "an unknown field in a tip run");
}
