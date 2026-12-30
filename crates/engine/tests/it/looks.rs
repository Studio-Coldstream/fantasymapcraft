//! Brushes found one way (CO2 plan §2.1, `pack::resolve_brush`) by every consumer: strokes, the
//! scheduler's looks and the export path (`render.preview` draws as exports do). A later pack at
//! the right version is found, a stack may mix packs, and a saved map reopened beside a pack that
//! defines one of its brushes differently draws those strokes plain, says so and refuses new ones,
//! until that pack is removed. The built-in `shores` pack's tips (CO2 plan §2.2) store what
//! `land-rough` stores and cost no more than a quarter more to roughen (§7).
//!
//! The brush and pack texts below are our own, written for these tests.

use fantasymapcraft_base::{Explain, ObjectId};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Mode};
use fantasymapcraft_doc::{Bookkeeping, MapKind, PaintedKind, Payload};
use fantasymapcraft_engine::looks::{development, development_pack, shores_pack};
use fantasymapcraft_engine::{Authority, Caller, Drawing, Registry, Session, Settled, StrokeSession, StrokeStart, StrokeTarget};
use fantasymapcraft_format::{Build, BundleLimits, Stamp, bundle};
use fantasymapcraft_geom::MultiPolygon;
use fantasymapcraft_pack::{Pack, PackLimits};
use serde_json::{Value, json};

use crate::edit::{land_line, painted};
use crate::schedule::until_idle_pub;
use crate::{call, registry, test_pack, world_session};

/// A land brush of our own with `id` and `version`, its rough edge `amp` pixels high.
pub(crate) fn land_brush(id: &str, version: u32, amp: f64) -> String {
    format!(
        r#"format = 1
id = "{id}"
version = {version}
name = "Test land"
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
rough = {{ amp = {{ px = {amp:.1} }}, scale = {{ px = 28.0 }}, octaves = 4, style = "ragged" }}

[budget]
max_vertices_per_mu = 65536
max_cells = 1
max_instances = 0
"#
    )
}

/// A mark brush of our own with `id`.
pub(crate) fn mark_brush(id: &str) -> String {
    format!(
        r#"format = 1
id = "{id}"
version = 1
name = "Test marks"
kind = "mark"
compose = "layer"

[hand]

[hand.mouse]
speed_to_pressure = {{ points = [[0.0, 1.0], [1.0, 0.5]] }}
taper_in = {{ px = 24.0 }}
taper_out = {{ px = 24.0 }}

[body]
nib = "round"
size = {{ px = 8.0 }}
min_size_ratio = 0.3
end_taper = {{ length = {{ px = 12.0 }} }}

[[edge]]
rough = {{ amp = {{ px = 0.8 }}, scale = {{ px = 6.0 }}, octaves = 3, style = "ragged" }}

[lattice]
cells_across = 6

[deposit]
levels = [{{ threshold = 0.1, tone = 1.0 }}]

[budget]
max_vertices_per_mu = 65536
max_cells = 4096
max_instances = 0
"#
    )
}

/// A pack `id` of our own holding `brushes` (file id, text).
pub(crate) fn brush_pack(id: &str, brushes: &[(&str, String)]) -> Pack {
    let manifest = format!("format = 1\nid = \"{id}\"\nversion = 1\nname = \"Test brushes\"\nlicence = \"MIT OR Apache-2.0\"\nmodes = [\"world\"]\n");
    let paths: Vec<String> = brushes.iter().map(|(b, _)| format!("brushes/{b}.toml")).collect();
    let mut files: Vec<(&str, &[u8])> = vec![("pack.toml", manifest.as_bytes())];
    files.extend(paths.iter().zip(brushes).map(|(p, (_, text))| (p.as_str(), text.as_bytes())));
    Pack::load(&files, &PackLimits::default()).unwrap()
}

/// `world_session`'s map in the development look with `packs` loaded.
fn session_with(packs: Vec<Pack>) -> Session {
    let (s, _) = world_session();
    s.with_look(development(MapKind::World).unwrap()).with_packs(packs)
}

fn object_of(out: &fantasymapcraft_engine::Outcome) -> ObjectId {
    ObjectId::from_raw(out.value["ids"]["object"].as_u64().unwrap()).unwrap()
}

/// `land_line` with brush `id` at `version`.
fn line_with(brush: (&str, u32), target: Option<ObjectId>, from: (f64, f64)) -> Value {
    let mut p = land_line(target, "add", from, (1.5, 0.2), 60);
    p["brush"] = json!({ "id": brush.0, "version": brush.1 });
    p
}

/// A mark stroke with brush `id` on `target` (or a new mark group) from `from`.
fn marks_with(id: &str, target: Option<ObjectId>, from: (f64, f64)) -> Value {
    let mut p = line_with((id, 1), target, from);
    if target.is_none() {
        p["new"] = json!({ "kind": "mark_group", "core": "world.land" });
    }
    p
}

/// The stored outline of land object `id`, and the edge the scheduler drew it with.
fn stored_and_drawn(s: &mut Session, id: ObjectId) -> (MultiPolygon, MultiPolygon) {
    until_idle_pub(s);
    let stored = match s.map().unwrap().object(id).unwrap().payload() {
        Payload::Painted { kind: PaintedKind::Region, painted } => painted.outline.to_region(),
        _ => panic!("not land"),
    };
    match &s.look_of(id).unwrap().drawing {
        Drawing::Region { detailed, .. } => (stored, detailed.region_in(None)),
        other => panic!("{other:?}"),
    }
}

/// `render.preview`'s pixels and notices, as an export draws the map.
fn preview(r: &Registry, s: &mut Session) -> (Vec<u8>, Vec<String>) {
    let out = call(r, s, "render.preview", json!({ "max_side": 256 })).unwrap();
    let pixels = out.image.unwrap().into_rgba();
    (pixels, out.notices.iter().map(|m| m.english()).collect())
}

fn said_plain(notices: &[String]) -> bool {
    notices.iter().any(|n| n.contains("not in the loaded packages") || n.contains("differently"))
}

/// The first-id-then-version bug: a pack earlier in the load order holding `land-rough` at another
/// version hid the development pack's version 1 from strokes and the scheduler. Each finds it now.
#[test]
fn a_later_pack_at_the_right_version_is_found_by_strokes_and_the_scheduler() {
    let older = brush_pack("older", &[("land-rough", land_brush("land-rough", 2, 9.0))]);
    let r = registry();
    let mut s = session_with(vec![test_pack(), older, development_pack().unwrap()]);
    let out = call(&r, &mut s, "brush.stroke", line_with(("land-rough", 1), None, (300.0, 300.0))).unwrap();
    let id = object_of(&out);
    let (stored, drawn) = stored_and_drawn(&mut s, id);
    assert_ne!(stored, drawn, "the look's edge is rough: the scheduler found version 1");
    let (_, notices) = preview(&r, &mut s);
    assert!(!said_plain(&notices), "{notices:?}");
}

/// Each brush is resolved on its own, so one stack (and one mark group) may mix brushes of two
/// packs: every stroke is drawn with its brush, in the scheduler's looks and the export path alike.
#[test]
fn a_mixed_pack_stack_draws_every_stroke_rough() {
    let extra = || brush_pack("extra", &[("land-alt", land_brush("land-alt", 1, 6.0)), ("marks-alt", mark_brush("marks-alt"))]);
    let r = registry();
    let mut s = session_with(vec![test_pack(), development_pack().unwrap(), extra()]);
    let out = call(&r, &mut s, "brush.stroke", line_with(("land-rough", 1), None, (300.0, 300.0))).unwrap();
    let land = object_of(&out);
    call(&r, &mut s, "brush.stroke", line_with(("land-alt", 1), Some(land), (300.0, 420.0))).unwrap();
    let out = call(&r, &mut s, "brush.stroke", marks_with("dry", None, (100.0, 600.0))).unwrap();
    let marks = object_of(&out);
    call(&r, &mut s, "brush.stroke", marks_with("marks-alt", Some(marks), (100.0, 700.0))).unwrap();

    let (stored, drawn) = stored_and_drawn(&mut s, land);
    assert_ne!(stored, drawn, "the land is drawn rough");
    // Both mark strokes are inked: ink reaches each stroke's row.
    let Drawing::Ink { paths, .. } = &s.look_of(marks).unwrap().drawing else { panic!("marks not inked") };
    let rows: Vec<(i64, i64)> = paths.iter().filter_map(|p| p.shape.bounds()).map(|b| (b.min().y, b.max().y)).collect();
    let near = |y: f64| rows.iter().any(|&(lo, hi)| lo <= ((y + 6.0) * 1024.0) as i64 && hi >= ((y - 6.0) * 1024.0) as i64);
    assert!(near(600.0) && near(700.0), "both strokes are inked: {rows:?}");

    let (mixed, notices) = preview(&r, &mut s);
    assert!(!said_plain(&notices), "every brush is drawn: {notices:?}");
    // Without the second pack its strokes are drawn plain (and said so): the export drew them.
    let bytes = bundle::write(
        s.map().unwrap(),
        &Bookkeeping::default(),
        fantasymapcraft_journal::Seq::ZERO,
        &Stamp::new("test", 0, 0).unwrap(),
        &BundleLimits::default(),
        Build::CURRENT,
    )
    .unwrap();
    let mut without = Session::from_bundle(&bytes, Some(development(MapKind::World).unwrap()), &BundleLimits::default())
        .unwrap()
        .with_packs([test_pack(), development_pack().unwrap()]);
    let (plain, notices) = preview(&r, &mut without);
    assert!(said_plain(&notices), "{notices:?}");
    assert_ne!(mixed, plain, "the second pack's strokes were drawn with their brushes");
}

/// A saved map whose land is painted with the development pack's `land-rough`, which it does not
/// pin, reopened beside a pack that defines `land-rough` version 1 differently (CO2 plan §2.1's
/// stated limit): its land is drawn plain and said so, new strokes with that brush are refused
/// with the reason (commands and a pen-down alike); reopened with that pack removed it draws as
/// before, bit for bit. Nothing stored changes.
#[test]
fn a_saved_map_reopened_beside_a_conflicting_pack_draws_plain_says_so_and_refuses_those_strokes() {
    let r = registry();
    let mut s = session_with(vec![test_pack(), development_pack().unwrap()]);
    let out = call(&r, &mut s, "brush.stroke", line_with(("land-rough", 1), None, (300.0, 300.0))).unwrap();
    let land = object_of(&out);
    let (stored, drawn) = stored_and_drawn(&mut s, land);
    assert_ne!(stored, drawn);
    let (before, notices) = preview(&r, &mut s);
    assert!(!said_plain(&notices), "{notices:?}");
    let saved = bundle::write(
        s.map().unwrap(),
        &Bookkeeping::default(),
        fantasymapcraft_journal::Seq::ZERO,
        &Stamp::new("test", 0, 0).unwrap(),
        &BundleLimits::default(),
        Build::CURRENT,
    )
    .unwrap();
    let reopen =
        |packs: Vec<Pack>| Session::from_bundle(&saved, Some(development(MapKind::World).unwrap()), &BundleLimits::default()).unwrap().with_packs(packs);
    let hash = s.map().unwrap().semantic_hash();

    // Beside a rival `land-rough` 1, loaded after the development pack (load order never decides).
    let rival = brush_pack("rival", &[("land-rough", land_brush("land-rough", 1, 9.0))]);
    let mut beside = reopen(vec![test_pack(), development_pack().unwrap(), rival]);
    let (stored, drawn) = stored_and_drawn(&mut beside, land);
    assert_eq!(stored, drawn, "the scheduler draws the land plain");
    let (pixels, notices) = preview(&r, &mut beside);
    assert!(notices.iter().any(|n| n.contains("land-rough 1") && n.contains("differently")), "said: {notices:?}");
    assert_ne!(pixels, before, "the export draws it plain");
    let refused = call(&r, &mut beside, "brush.stroke", line_with(("land-rough", 1), Some(land), (300.0, 420.0))).unwrap_err();
    let said = refused.error.message().english();
    assert!(said.contains("land-rough") && said.contains("differently") && said.contains("rival 1"), "{said}");
    let start = StrokeStart {
        target: StrokeTarget::Object(land),
        brush: BrushRef { id: BrushId::new("land-rough").unwrap(), version: 1 },
        mode: Mode::Add,
        device: Device::Mouse,
        seed: None,
        roughness: None,
    };
    let Err(pen_down) = StrokeSession::begin(&mut beside, start, &Authority::without_files(Caller::Ui)) else { panic!("a pen-down is refused") };
    assert!(pen_down.message().english().contains("differently"));
    assert_eq!(beside.map().unwrap().semantic_hash(), hash, "nothing stored changed");

    // With the rival removed it draws as before.
    let mut after = reopen(vec![test_pack(), development_pack().unwrap()]);
    let (stored, drawn) = stored_and_drawn(&mut after, land);
    assert_ne!(stored, drawn);
    let (pixels, notices) = preview(&r, &mut after);
    assert!(!said_plain(&notices), "{notices:?}");
    assert_eq!(pixels, before, "drawn as before, bit for bit");
    assert!(call(&r, &mut after, "brush.stroke", line_with(("land-rough", 1), Some(land), (300.0, 420.0))).is_ok());
}

/// The built-in brushes draw as they did when other packs are loaded beside them that define
/// other brushes: a saved map painted with all three development brushes (`land-rough`,
/// `solid-rough`, `dry`) exports the same pixels, bit for bit, reopened with such a pack loaded
/// first. (Before the resolver the export path drew from the first loaded pack with brushes only.)
#[test]
fn built_in_brushes_draw_the_same_beside_packs_of_other_brushes() {
    let r = registry();
    let mut s = session_with(vec![test_pack(), development_pack().unwrap()]);
    let out = call(&r, &mut s, "brush.stroke", line_with(("land-rough", 1), None, (300.0, 300.0))).unwrap();
    let land = object_of(&out);
    call(&r, &mut s, "brush.stroke", line_with(("land-rough", 1), Some(land), (300.0, 420.0))).unwrap();
    let out = call(&r, &mut s, "brush.stroke", marks_with("dry", None, (100.0, 600.0))).unwrap();
    call(&r, &mut s, "brush.stroke", marks_with("solid-rough", Some(object_of(&out)), (100.0, 700.0))).unwrap();
    let (alone, notices) = preview(&r, &mut s);
    assert!(!said_plain(&notices), "{notices:?}");
    let saved = bundle::write(
        s.map().unwrap(),
        &Bookkeeping::default(),
        fantasymapcraft_journal::Seq::ZERO,
        &Stamp::new("test", 0, 0).unwrap(),
        &BundleLimits::default(),
        Build::CURRENT,
    )
    .unwrap();
    let extra = brush_pack("extra", &[("land-alt", land_brush("land-alt", 1, 6.0)), ("marks-alt", mark_brush("marks-alt"))]);
    let mut beside = Session::from_bundle(&saved, Some(development(MapKind::World).unwrap()), &BundleLimits::default()).unwrap().with_packs([
        extra,
        test_pack(),
        development_pack().unwrap(),
    ]);
    let (pixels, notices) = preview(&r, &mut beside);
    assert!(!said_plain(&notices), "{notices:?}");
    assert_eq!(pixels, alone, "bit for bit");
}

/// The scheduler's looks follow the packs loaded (CO2 plan §2.1): a pack loaded beside an own pack
/// that defines its land and mark brushes differently makes their looks again, plain and said in
/// the words an export uses: land with a smooth edge, a mark group none of whose strokes' brushes
/// is found refused with why (not drawn as empty ink), and a group with one found inked, plainer,
/// with why. With that pack removed they are drawn with their brushes again.
#[test]
fn scheduler_looks_follow_a_pack_reload_and_say_a_refused_brush() {
    let own = || brush_pack("own", &[("land-own", land_brush("land-own", 1, 6.0)), ("marks-own", mark_brush("marks-own"))]);
    let rival = || {
        brush_pack(
            "rival",
            &[("land-own", land_brush("land-own", 1, 9.0)), ("marks-own", mark_brush("marks-own").replace("size = { px = 8.0 }", "size = { px = 9.0 }"))],
        )
    };
    let r = registry();
    let mut s = session_with(vec![test_pack(), development_pack().unwrap(), own()]);
    let land = object_of(&call(&r, &mut s, "brush.stroke", line_with(("land-own", 1), None, (300.0, 300.0))).unwrap());
    let refused = object_of(&call(&r, &mut s, "brush.stroke", marks_with("marks-own", None, (100.0, 600.0))).unwrap());
    let mixed = object_of(&call(&r, &mut s, "brush.stroke", marks_with("dry", None, (100.0, 800.0))).unwrap());
    call(&r, &mut s, "brush.stroke", marks_with("marks-own", Some(mixed), (100.0, 900.0))).unwrap();
    let (stored, drawn) = stored_and_drawn(&mut s, land);
    assert_ne!(stored, drawn, "drawn rough");
    for id in [land, refused, mixed] {
        assert!(s.look_of(id).unwrap().brushes_refused.is_empty(), "every brush found");
    }
    assert!(matches!(&s.look_of(refused).unwrap().drawing, Drawing::Ink { plain: None, .. }));

    let conflict = |m: &str| m.contains("differently") && m.contains("own 1") && m.contains("rival 1");
    let mut s = s.with_packs([test_pack(), development_pack().unwrap(), own(), rival()]);
    let (stored, drawn) = stored_and_drawn(&mut s, land);
    assert_eq!(stored, drawn, "the land's look is made again, plain");
    let said = &s.look_of(land).unwrap().brushes_refused;
    assert!(said.iter().any(|m| conflict(&m.english())), "and says why: {said:?}");
    match &s.look_of(refused).unwrap().drawing {
        Drawing::Refused { reason } => assert!(conflict(reason), "{reason}"),
        other => panic!("a group with no brush found is refused with why, not {other:?}"),
    }
    match &s.look_of(mixed).unwrap().drawing {
        Drawing::Ink { paths, plain: Some(plain) } => assert!(!paths.is_empty() && conflict(plain), "{plain}"),
        other => panic!("a group with a brush found is inked, plainer, with why: {other:?}"),
    }
    assert!(s.look_of(mixed).unwrap().brushes_refused.iter().any(|m| conflict(&m.english())));

    let mut s = s.with_packs([test_pack(), development_pack().unwrap(), own()]);
    let (stored, drawn) = stored_and_drawn(&mut s, land);
    assert_ne!(stored, drawn, "drawn rough again");
    assert!(matches!(&s.look_of(refused).unwrap().drawing, Drawing::Ink { plain: None, .. }));
}

/// A pack loaded between a stroke's seal and its commit that defines its brush differently: the
/// stroke is not committed under either recipe (load order never decides), it fails with the
/// reason, and the map is as before it.
#[test]
fn a_conflicting_pack_loaded_between_seal_and_commit_fails_the_stroke_with_the_reason() {
    let own = || brush_pack("own", &[("land-own", land_brush("land-own", 1, 6.0))]);
    let mut s = session_with(vec![test_pack(), development_pack().unwrap(), own()]);
    let before = s.map().unwrap().semantic_hash();
    let start = StrokeStart {
        target: StrokeTarget::New { kind: fantasymapcraft_doc::PaintedKind::Region, core: fantasymapcraft_doc::CoreKind::WorldLand, layer: None },
        brush: BrushRef { id: BrushId::new("land-own").unwrap(), version: 1 },
        mode: Mode::Add,
        device: Device::Mouse,
        seed: None,
        roughness: None,
    };
    let ui = Authority::without_files(Caller::Ui);
    let mut stroke = StrokeSession::begin(&mut s, start, &ui).unwrap();
    let samples: Vec<fantasymapcraft_base::Sample> = (0..30)
        .map(|i| fantasymapcraft_base::Sample {
            t_ms: 8.0 * i as f64,
            x: 300.0 + 2.0 * i as f64,
            y: 300.0,
            scale: 0.5,
            pressure: None,
            tilt: None,
            twist: None,
            tool: fantasymapcraft_base::Tool::Mouse,
        })
        .collect();
    stroke.push(&mut s, &samples).unwrap();
    let tx = stroke.tx();
    stroke.seal(&mut s).unwrap();

    let rival = brush_pack("rival", &[("land-own", land_brush("land-own", 1, 9.0))]);
    let mut s = s.with_packs([test_pack(), development_pack().unwrap(), own(), rival]);
    let settled = s.settle();
    let failed = settled.iter().find_map(|x| match x {
        Settled::Failed { tx: t, error } if *t == tx => Some(error.message().english()),
        _ => None,
    });
    let Some(why) = failed else { panic!("the stroke is not failed: {settled:?}") };
    assert!(why.contains("differently") && why.contains("rival 1"), "{why}");
    assert_eq!(s.map().unwrap().semantic_hash(), before, "nothing of it is applied");
}

/// Each `shores` tip is `land-rough` (the development pack's, as shipped) but for its one rough edge
/// term: kind, compose, hand, dynamics, body, lattice, deposit and budget alike, parsed from the
/// packs, with only id, version and name its own; `land-rocky` keeps `land-rough`'s term too. And the
/// shipped terms are the ones `region/it::character` writes out again (that crate is below the
/// engine, so it cannot read the pack): a retune here must update it there.
#[test]
fn every_tip_is_land_rough_but_for_its_edge() {
    use fantasymapcraft_brush_model::recipe::{EdgeTerm, Length, RoughStyle};
    let development = development_pack().unwrap();
    let rough = development.brush("land-rough").unwrap();
    let shores = shores_pack().unwrap();
    let term = |amp: f64, scale: f64, octaves: u8, style: RoughStyle| vec![EdgeTerm::Rough { amp: Length::Px(amp), scale: Length::Px(scale), octaves, style }];
    // `region/it::character`'s `beach`, `ragged` and `rocky` (its `land_rough` helper's term).
    for (id, edge) in [
        ("land-beach", term(3.0, 64.0, 3, RoughStyle::Smooth)),
        ("land-ragged", term(4.0, 24.0, 4, RoughStyle::Ragged)),
        ("land-rocky", term(4.0, 28.0, 4, RoughStyle::Rocky)),
    ] {
        let tip = shores.brush(id).unwrap();
        assert_eq!(tip.edge, edge, "{id}'s edge term is the one region/it::character measures");
        let mut as_rough = tip.clone();
        as_rough.id = rough.id.clone();
        as_rough.version = rough.version;
        as_rough.name = rough.name.clone();
        if id != "land-rocky" {
            as_rough.edge = rough.edge.clone();
        }
        assert_eq!(&as_rough, rough, "{id} is land-rough but for its edge (land-rocky not even that)");
    }
}

/// The `shores` tips and `land-rough`, in that order.
const TIPS: [&str; 4] = ["land-beach", "land-ragged", "land-rocky", "land-rough"];

/// A long wavy land gesture from `device` with brush `id`, on a new land object: speed and (for a
/// pen) pressure change along it, so the hand's conditioning has something to do.
fn wavy(id: &str, device: &str, n: usize) -> Value {
    let samples: Vec<Value> = (0..n)
        .map(|i| {
            let t = i as f64;
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(t / 90.0);
            let mut sample = json!({ "t_ms": 8.0 * t + 0.02 * t * t, "x": 150.0 + 1.6 * t + 9.0 * cos, "y": 500.0 + 120.0 * sin, "scale": 0.5 });
            if device == "pen" {
                sample["pressure"] = json!(0.4 + 0.5 * (0.5 + 0.5 * sin));
            }
            sample
        })
        .collect();
    json!({ "brush": { "id": id, "version": 1 }, "mode": "add", "seed": 11, "input": { "device": device, "samples": samples }, "new": { "kind": "region", "core": "world.land" } })
}

/// One gesture stroked with each `shores` tip and with `land-rough` stores the same outline, bit for
/// bit, from a mouse and from a pen: the tips share `land-rough`'s hand and body, and differ only in
/// the edge, which is derived, never stored. Each tip is found by the one resolver (`brush.stroke`
/// refuses a brush no loaded pack holds).
#[test]
fn every_tip_stores_the_outline_land_rough_stores() {
    let r = registry();
    for device in ["mouse", "pen"] {
        let stored: Vec<_> = TIPS
            .iter()
            .map(|id| {
                let mut s = session_with(vec![development_pack().unwrap(), shores_pack().unwrap()]);
                let land = object_of(&call(&r, &mut s, "brush.stroke", wavy(id, device, 400)).unwrap());
                painted(&s, land).outline
            })
            .collect();
        assert!(stored[0].to_region().rings().count() > 0, "{device}: land was stored");
        for (id, outline) in TIPS.iter().zip(&stored) {
            assert!(*outline == stored[3], "{device}: {id} stores another outline than land-rough");
        }
    }
}

/// The cost guard (CO2 plan §7): a Beach or Ragged stroke costs no more than 1.25 times the same
/// stroke with `land-rough`, counted as the rough edge's samples (the count its budget bounds and
/// every pass of the derivation follows), and Rocky costs what `land-rough` costs. Timings in
/// release are in the progress fragment; this guards the count.
#[test]
fn a_beach_or_ragged_tip_costs_at_most_a_quarter_more_than_land_rough() {
    let r = registry();
    let samples: Vec<u64> = TIPS
        .iter()
        .map(|id| {
            let mut s = session_with(vec![development_pack().unwrap(), shores_pack().unwrap()]);
            let land = object_of(&call(&r, &mut s, "brush.stroke", wavy(id, "mouse", 1600)).unwrap());
            until_idle_pub(&mut s);
            match &s.look_of(land).unwrap().drawing {
                Drawing::Region { detailed, .. } => {
                    assert!(!detailed.stats.stored_fallback && detailed.stats.samples > 0, "{id} is drawn rough");
                    detailed.stats.samples
                }
                other => panic!("{id}: {other:?}"),
            }
        })
        .collect();
    let rough = samples[3];
    assert_eq!(samples[2], rough, "Rocky is land-rough's edge");
    for (id, n) in TIPS.iter().zip(&samples).take(2) {
        assert!(*n * 4 <= rough * 5, "{id} takes {n} samples, land-rough {rough}: more than 1.25 times");
    }
}

/// Codex review 1 of a3: a land whose shore tip's recipe is found but whose edge is refused (here
/// roughness driven by pressure) is still drawn, as a region, that tip's run smooth, and its look
/// says which tip and why, in the words an export's notice uses.
#[test]
fn a_tip_whose_edge_is_refused_is_said_and_the_land_still_drawn() {
    let swell = land_brush("land-beach", 1, 6.0).replacen(
        "[body]",
        "[[dynamics]]\ninput = \"pressure\"\noutput = \"roughness\"\ncurve = { points = [[0.0, 0.5], [1.0, 1.0]] }\n\n[body]",
        1,
    );
    let shores = brush_pack("test-shores", &[("land-beach", swell), ("land-rocky", land_brush("land-rocky", 1, 6.0))]);
    let r = crate::durability::payloads::test_registry();
    let mut s = session_with(vec![test_pack(), development_pack().unwrap(), shores]);
    let land = object_of(&call(&r, &mut s, "land.test_generate_tipped", json!({})).unwrap());
    until_idle_pub(&mut s);
    let look = s.look_of(land).unwrap();
    assert!(matches!(look.drawing, Drawing::Region { .. }), "drawn, not refused: {:?}", look.drawing);
    let said: Vec<String> = look.brushes_refused.iter().map(|m| m.english()).collect();
    assert!(matches!(said.as_slice(), [m] if m.contains("land-beach 1") && m.contains("roughness")), "the tip and why, once: {said:?}");
}

/// A land's held drawing has the water line of the look it was drawn in: a map drawn in another
/// look (R4 K2) has it made again, though nothing on the map changed.
#[test]
fn a_map_drawn_in_another_look_has_its_lands_water_line_made_again() {
    let look = |distance: f64| {
        let mut look = development(MapKind::World).unwrap();
        for style in look.styles.values_mut() {
            if let Some(line) = &mut style.water_line {
                line.distance = distance;
            }
        }
        look
    };
    let r = registry();
    let mut s = session_with(vec![test_pack(), development_pack().unwrap()]).with_look(look(1.5));
    let out = call(&r, &mut s, "brush.stroke", line_with(("land-rough", 1), None, (300.0, 300.0))).unwrap();
    let id = object_of(&out);
    until_idle_pub(&mut s);
    let near = s.look_of(id).unwrap().drawing.clone();
    let mut s = s.with_look(look(4.0));
    until_idle_pub(&mut s);
    assert!(s.look_of(id).unwrap().drawing != near);
}

/// #992: a paper is set on a map whose version of the pack is not loaded: its values are copied from the loaded one, and what
/// the map lists stays.
#[test]
fn a_paper_is_set_on_a_map_from_an_earlier_version_of_its_pack() {
    let newer = |version: u32, age: &str| {
        let manifest = crate::PACK_MANIFEST.replace("version = 1", &format!("version = {version}"));
        let paper = crate::PAPER_PRESET.replace("age = 0.5", age);
        Pack::load(&[("pack.toml", manifest.as_bytes()), ("papers/rough.toml", paper.as_bytes())], &PackLimits::default()).unwrap()
    };
    let (s, map) = world_session();
    let old = test_pack();
    let id = fantasymapcraft_doc::RefId::new(old.manifest().id.as_str()).unwrap();
    let listed = vec![fantasymapcraft_doc::PackRef { id, version: 1, content_hash: old.content_hash(), name: None }];
    let map = map.with_look(map.look().clone(), listed.clone()).unwrap();
    let set = |packs: Vec<Pack>| {
        let mut s = Session::with_map(map.clone(), s.look().cloned()).unwrap().with_packs(packs);
        assert_eq!(call(&registry(), &mut s, "paper.list", json!({})).unwrap().value["papers"].as_array().unwrap().len(), 1);
        call(&registry(), &mut s, "paper.set", json!({ "pack": "test-engine", "preset": "rough", "seed": 1 })).unwrap();
        let now = s.map().unwrap();
        assert_eq!(now.packs(), listed.as_slice());
        now.paper().unwrap().params.age
    };
    let (two, three) = (newer(2, "age = 0.25"), newer(3, "age = 0.75"));
    assert_eq!(set(vec![three.clone(), two.clone()]), three.papers().next().unwrap().params.age, "the newest, whatever the order");
    assert_eq!(set(vec![three, old.clone(), two]), old.papers().next().unwrap().params.age, "the one it lists while that is loaded");
}
