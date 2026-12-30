//! Shore character (CO2 plan §2.2): the `shores` pack's three tips, Beach, Ragged and Rocky, are
//! `land-rough`'s recipe with only its one rough edge term changed. On the same stored body, each
//! tip's rough edge is measured against that body by two relations:
//!
//! - **stray**: how far the coast wanders from the body on average, the area between the detailed
//!   outline and the body (their exclusive or) over the body's perimeter;
//! - **crinkle**: how much longer the detailed coast is than the body's, its perimeter over the
//!   body's, less one.
//!
//! The tips' terms are the values `crates/engine/src/looks.rs` ships in `shores` 1, written out
//! again here (this crate is below the engine); `engine/it::looks::every_tip_is_land_rough_but_for_its_edge`
//! checks that the shipped terms equal these. The body is this binary's `land_rough` helper's, not
//! the shipped recipe's: only the edge terms are compared here.

use std::collections::BTreeMap;

use fantasymapcraft_base::{Limits, Mu, ObjectId, Seed};
use fantasymapcraft_brush::{BodyBudget, ribbon_body};
use fantasymapcraft_brush_model::recipe::{EdgeTerm, Length, RoughStyle};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Entry, Mode, Outline, Overrides, Owner, Painted, PolygonEntry, Recipe, TipRun, Tips};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, Polygon, Ring, boolean};
use fantasymapcraft_region::{Detailed, EdgeBudget, EdgeStyle, Lod, RegionBudget, derive, edge_styles, stack_apply};

use crate::{Q, knots, land_rough, ribbon};

/// `land-rough` with its rough term replaced: amplitude and scale in pixels.
fn tip(amp: f64, scale: f64, octaves: u8, style: RoughStyle) -> Recipe {
    Recipe { edge: vec![EdgeTerm::Rough { amp: Length::Px(amp), scale: Length::Px(scale), octaves, style }], ..land_rough() }
}

fn beach() -> Recipe {
    tip(3.0, 64.0, 3, RoughStyle::Smooth)
}

fn ragged() -> Recipe {
    tip(4.0, 24.0, 4, RoughStyle::Ragged)
}

/// `land-rough`'s own term.
fn rocky() -> Recipe {
    land_rough()
}

/// A long land stroke's body (quanta; draw scale 1 map unit per pixel) and the outline it stores.
fn body() -> (MultiPolygon, Outline) {
    let path: Vec<(i64, i64)> = (0..=12).map(|i| (i * 60 * Q, if i % 2 == 0 { 0 } else { 70 * Q })).collect();
    let recipe = land_rough();
    let body =
        ribbon_body(&ribbon(knots(&path, |_| 50_000), 1.0, Device::Pen), &recipe, Mu(0.0), None, &Limits::default(), &BodyBudget::of(&recipe.budget)).unwrap();
    let outline = stack_apply(&Outline::default(), &body, Mode::Add, ObjectId::from_raw(1).unwrap(), &Limits::default(), &RegionBudget::default()).unwrap();
    (body, outline.outline)
}

fn perimeter(region: &MultiPolygon) -> f64 {
    let length = |a: fantasymapcraft_geom::GridPoint, b: fantasymapcraft_geom::GridPoint| {
        let (dx, dy) = ((a.x - b.x) as f64, (a.y - b.y) as f64);
        (dx * dx + dy * dy).sqrt()
    };
    region.rings().flat_map(|r| r.edges()).map(|(a, b)| length(a, b)).sum()
}

fn area(region: &MultiPolygon) -> f64 {
    region.rings().map(|r| r.twice_area() as f64 / 2.0).sum::<f64>().abs()
}

/// `(stray, crinkle)` of `recipe`'s edge on `body`: stray in pixels (map units).
fn measure(recipe: &Recipe, body: &MultiPolygon, outline: &Outline) -> (f64, f64) {
    let style = EdgeStyle::of(recipe, Seed(7), 1.0, &Overrides::default()).unwrap();
    let styles: BTreeMap<Owner, EdgeStyle> = outline.owners().map(|o| (o, style)).collect();
    let detailed = derive(outline, &styles, Lod::FULL, &Limits::default(), &EdgeBudget::default(), None).unwrap();
    assert!(!detailed.stats.stored_fallback && detailed.stats.rings_kept == 0, "the edge kept its detail");
    let coast = detailed.region_in(None);
    let between = boolean(&coast, body, BoolOp::Xor, &Limits::default(), &BooleanBudget::default()).unwrap();
    let (p, q) = (perimeter(body), perimeter(&coast));
    (area(&between) / p / Q as f64, q / p - 1.0)
}

/// Rocky strays further from the body than Beach and makes a longer coast of it. Ragged sits where
/// its values put it: it strays further than Beach but less than Rocky, and for how far it strays
/// its coast is longer than Rocky's (finer notches, not bigger crags).
#[test]
fn a_rocky_tip_is_rougher_than_a_beach_tip_on_the_same_body() {
    let (body, outline) = body();
    let [beach, ragged, rocky] = [beach(), ragged(), rocky()].map(|t| measure(&t, &body, &outline));
    let said = format!("(stray px, crinkle): Beach {beach:?}, Ragged {ragged:?}, Rocky {rocky:?}");
    assert!(rocky.0 > beach.0 && rocky.1 > beach.1, "Rocky is rougher than Beach: {said}");
    assert!(beach.0 < ragged.0 && ragged.0 < rocky.0, "Ragged strays between them: {said}");
    assert!(ragged.1 / ragged.0 > rocky.1 / rocky.0, "Ragged crinkles more for how far it strays: {said}");
}

/// A stroke's roughness makes the coast stray further and crinkle more over its whole range, past
/// the shore's own too (where the slope limit of the shore's own would stop both), without more
/// samples; 0 is the body itself.
#[test]
fn a_shore_strays_further_and_crinkles_more_the_stronger_its_roughness() {
    let (body, outline) = body();
    let own = perimeter(&body);
    for recipe in [beach(), ragged(), rocky()] {
        let edge = |roughness: f64| {
            let style = EdgeStyle::of(&recipe, Seed(7), 1.0, &Overrides { roughness: Some(roughness), ..Overrides::default() }).unwrap();
            let styles: BTreeMap<Owner, EdgeStyle> = outline.owners().map(|o| (o, style)).collect();
            let detailed = derive(&outline, &styles, Lod::FULL, &Limits::default(), &EdgeBudget::default(), None).unwrap();
            assert!(!detailed.stats.stored_fallback && detailed.stats.rings_kept == 0, "the edge kept its detail");
            let between = boolean(&detailed.region_in(None), &body, BoolOp::Xor, &Limits::default(), &BooleanBudget::default()).unwrap();
            (area(&between), perimeter(&detailed.region_in(None)), detailed.stats.samples)
        };
        assert_eq!(edge(0.0).0, 0.0, "smooth");
        let of = [0.5, 1.0, 2.0, 3.0, 4.0].map(edge);
        assert!(of.windows(2).all(|w| w[0].0 * 1.2 < w[1].0), "strays: {:?}: {of:?}", recipe.edge);
        // A beach stays soft: its coast hardly lengthens.
        let soft = recipe.edge == beach().edge;
        assert!(soft || of.windows(2).skip(1).all(|w| (w[0].1 / own - 1.0) * 1.3 < w[1].1 / own - 1.0), "crinkles: {:?}: {of:?}", recipe.edge);
        assert!(of[2..].iter().all(|o| o.2 <= of[1].2), "samples: {:?}: {of:?}", recipe.edge);
    }
}

// Tips on polygon entries (R5 CO2a a3) -----------------------------------------------------------

/// The recipes tips name: `land-beach` and `land-rocky` (this file's Beach and Rocky), and the
/// tests' `land_rough` under its own id.
pub struct Shores {
    beach: Recipe,
    rocky: Recipe,
    land: Recipe,
    swell: Recipe,
}

impl Shores {
    pub fn new() -> Shores {
        let named = |r: Recipe, id: &str| Recipe { id: BrushId::new(id).unwrap(), ..r };
        // A tip whose edge the rough edge refuses: roughness driven by pressure, which changes
        // along a stroke and so has no one value along a fill's edge.
        let swell = Recipe {
            dynamics: vec![crate::map(
                fantasymapcraft_brush_model::recipe::Input::Pressure,
                fantasymapcraft_brush_model::recipe::Output::Roughness,
                &[[0.0, 0.5], [1.0, 1.0]],
            )],
            ..named(rocky(), "land-swell")
        };
        Shores { beach: named(beach(), "land-beach"), rocky: named(rocky(), "land-rocky"), land: land_rough(), swell }
    }

    /// The recipe `b` names, if it is one of these.
    pub fn recipe(&self, b: &BrushRef) -> Option<&Recipe> {
        [&self.beach, &self.rocky, &self.land, &self.swell].into_iter().find(|r| r.id == b.id && r.version == b.version)
    }
}

pub fn tip_ref(id: &str) -> BrushRef {
    BrushRef { id: BrushId::new(id).unwrap(), version: 1 }
}

/// A long six-sided coast (quanta; a map unit a pixel at draw scale 1): two long sides bent a
/// little at their middles, so the ring has six source segments, each over a thousand pixels.
pub fn long_coast() -> MultiPolygon {
    let points = [(0, 0), (1500, -60), (3000, 0), (3000, 600), (1500, 660), (0, 600)].map(|(x, y)| GridPoint::new(x * Q, y * Q));
    MultiPolygon::new([Polygon::new(Ring::new(points, &Limits::default()).unwrap(), [])])
}

/// The tip table with Rocky from segment 0 and Beach from segment 3: half the coast each.
pub fn rocky_then_beach() -> Tips {
    Tips {
        moved: [0; 2],
        draw_scale: 1.0,
        runs: vec![TipRun { first_segment: 0, brush: tip_ref("land-rocky") }, TipRun { first_segment: 3, brush: tip_ref("land-beach") }],
    }
}

/// A polygon fill of `body` owned by `id` with `tips`, and the stack of it alone.
pub fn tipped_stack(id: ObjectId, body: &MultiPolygon, tips: Option<Tips>) -> Painted {
    let fill = PolygonEntry { id, brush: tip_ref("land-fill"), seed: Seed(7), mode: Mode::Add, body: body.clone(), tips };
    let outline = stack_apply(&Outline::default(), body, Mode::Add, id, &Limits::default(), &RegionBudget::default()).unwrap().outline;
    Painted { base: None, entries: vec![Entry::polygon(fill).unwrap()], outline }
}

/// The derived edge of `painted` with the recipes `shores` gives (the fill's own brush is not
/// one: a polygon fill is never drawn with it).
pub fn derived_with(painted: &Painted, shores: &Shores) -> Detailed {
    let (styles, unstyled) = edge_styles(painted, |b| shores.recipe(b)).unwrap();
    assert_eq!(unstyled, Default::default(), "every tip is found and drawn");
    derive(&painted.outline, &styles, Lod::FULL, &Limits::default(), &EdgeBudget::default(), None).unwrap()
}

/// How far the detailed coast `coast` strays from `body`, on average, along the body's source
/// segments of each run of `tips` (pixels): each detailed vertex is put on the body edge nearest
/// it, and vertices within `corner` pixels of a body vertex (where runs meet and cross-fade, and
/// corners bend the normals) are left out.
pub fn strays(coast: &MultiPolygon, body: &MultiPolygon, tips: &Tips, corner: f64) -> Vec<f64> {
    let edges: Vec<(GridPoint, GridPoint)> = body.rings().flat_map(|r| r.edges()).collect();
    let mut sums = vec![(0.0, 0usize); tips.runs.len()];
    let q = Q as f64;
    for p in coast.rings().flat_map(|r| r.points().iter().copied()) {
        let x = [p.x as f64, p.y as f64];
        let near_corner = edges.iter().any(|(a, _)| {
            let (dx, dy) = (a.x as f64 - x[0], a.y as f64 - x[1]);
            (dx * dx + dy * dy).sqrt() < corner * q
        });
        if near_corner {
            continue;
        }
        let (k, d) = edges
            .iter()
            .enumerate()
            .map(|(k, &(a, b))| (k, crate::settle::segment_distance(x, a, b)))
            .fold((0, f64::INFINITY), |m, n| if n.1 < m.1 { n } else { m });
        let run = tips.runs.partition_point(|r| r.first_segment as usize <= k) - 1;
        sums[run].0 += d / q;
        sums[run].1 += 1;
    }
    sums.iter().map(|&(sum, n)| if n > 0 { sum / n as f64 } else { f64::NAN }).collect()
}

/// A polygon fill's tips roughen each run of its source segments by its own tip: without tips the
/// fill's coast is its body, as before; with Rocky on one half and Beach on the other, both halves
/// stray from the body, the Rocky half further; and each half strays as its tip does on the whole
/// coast: the Rocky half further than the whole coast under Beach does there, the Beach half less
/// than the whole coast under Rocky does there.
#[test]
fn a_polygon_entrys_tips_roughen_each_run_by_its_tip() {
    let (shores, body, owner) = (Shores::new(), long_coast(), ObjectId::from_raw(1).unwrap());
    let plain = derived_with(&tipped_stack(owner, &body, None), &shores);
    assert_eq!(plain.region_in(None), body, "a fill without tips is smooth");

    let tips = rocky_then_beach();
    let corner = 120.0;
    let tipped = strays(&derived_with(&tipped_stack(owner, &body, Some(tips.clone())), &shores).region_in(None), &body, &tips, corner);
    let one = |brush: &str| Tips { moved: [0; 2], draw_scale: 1.0, runs: vec![TipRun { first_segment: 0, brush: tip_ref(brush) }] };
    let whole = |brush: &str| strays(&derived_with(&tipped_stack(owner, &body, Some(one(brush))), &shores).region_in(None), &body, &tips, corner);
    let (all_rocky, all_beach) = (whole("land-rocky"), whole("land-beach"));
    let said = format!("mean stray px (Rocky half, Beach half): tipped {tipped:?}, all Rocky {all_rocky:?}, all Beach {all_beach:?}");
    assert!(tipped[1] > 0.0 && tipped[0] > tipped[1], "both halves rough, the Rocky half rougher: {said}");
    assert!(tipped[0] > all_beach[0], "the Rocky half strays further than Beach would there: {said}");
    assert!(tipped[1] < all_rocky[1], "the Beach half strays less than Rocky would there: {said}");
}

/// Codex review 1 of a3: a tip whose recipe is found but whose edge is refused (here roughness
/// driven by pressure) draws its own run smooth and is noted with its brush and why, while the
/// other run keeps its tip as if alone, on a polygon fill and on the run settling makes of it.
#[test]
fn a_tip_whose_edge_is_refused_draws_its_run_smooth_and_the_others_keep_theirs() {
    use fantasymapcraft_region::{Checkpoints, Flow, StackOp, settle};
    let (shores, body, owner, limits) = (Shores::new(), long_coast(), ObjectId::from_raw(1).unwrap(), Limits::default());
    let tips = Tips {
        moved: [0; 2],
        draw_scale: 1.0,
        runs: vec![TipRun { first_segment: 0, brush: tip_ref("land-rocky") }, TipRun { first_segment: 3, brush: tip_ref("land-swell") }],
    };
    let fill = tipped_stack(owner, &body, Some(tips.clone()));
    let op = StackOp::Body { body: &body, mode: Mode::Add, owner, budget: RegionBudget::default() };
    let mut checkpoints = Checkpoints::new(&Outline::empty());
    checkpoints.appended(&op, &fill.outline);
    let settled = settle(&fill, &[op], 1, &checkpoints, |b| shores.recipe(b), &limits, &mut |_| Flow::Continue).unwrap().painted;
    assert!(settled.entries.is_empty() && settled.base.as_ref().is_some_and(|b| b.runs[0].settled.as_ref().and_then(|r| r.tips.as_ref()) == Some(&tips)));
    let rocky_alone = Tips { moved: [0; 2], draw_scale: 1.0, runs: vec![TipRun { first_segment: 0, brush: tip_ref("land-rocky") }] };
    let rocky_coast = derived_with(&tipped_stack(owner, &body, Some(rocky_alone)), &shores).region_in(None);
    let all_rocky = strays(&rocky_coast, &body, &tips, 120.0);
    let middle = window(&body, 4);
    let within = |m: &MultiPolygon| boolean(m, &middle, BoolOp::Intersection, &limits, &BooleanBudget::default()).unwrap();
    assert_ne!(within(&rocky_coast), within(&body), "a drawn tip there is not the body");
    for (what, painted) in [("a fill", &fill), ("a settled run", &settled)] {
        let (styles, unstyled) = edge_styles(painted, |b| shores.recipe(b)).unwrap();
        assert!(unstyled.missing.is_empty(), "{what}: {unstyled:?}");
        let [refused] = unstyled.refused.as_slice() else { panic!("{what}: the one tip noted once: {unstyled:?}") };
        assert_eq!(refused.brush, tip_ref("land-swell"), "{what}");
        let said = fantasymapcraft_base::Explain::message(refused).english();
        assert!(said.contains("land-swell 1") && said.contains("roughness"), "{what}: the brush and why: {said}");
        let coast = derive(&painted.outline, &styles, Lod::FULL, &limits, &EdgeBudget::default(), None).unwrap().region_in(None);
        // The refused run's middle is the body's there: its smooth edge adds no vertex.
        assert_eq!(within(&coast), within(&body), "{what}: the refused tip's run is smooth");
        let rocky = strays(&coast, &body, &tips, 120.0)[0];
        assert!((rocky - all_rocky[0]).abs() < 1e-9 && rocky > 0.5, "{what}: Rocky's run as if alone: {rocky} px, {} px", all_rocky[0]);
    }
}

/// A square of 300 pixels about the middle of `body`'s source segment `segment`.
fn window(body: &MultiPolygon, segment: usize) -> MultiPolygon {
    let (a, b) = body.rings().next().unwrap().edges().nth(segment).unwrap();
    let (x, y) = ((a.x + b.x) / 2, (a.y + b.y) / 2);
    let h = 150 * Q;
    let ring = [(x - h, y - h), (x + h, y - h), (x + h, y + h), (x - h, y + h)].map(|(x, y)| GridPoint::new(x, y));
    MultiPolygon::from_loops(&[ring.to_vec()], &Limits::default(), &BooleanBudget::default()).unwrap()
}

/// Sonnet review 1 of a3: runs given straight to the edge (no tip table, whose first run is always
/// at 0) whose first starts past segment 0 draw the segments before it with the first run's style,
/// as `EdgeStyles::at` says, never with another owner's field: the edge is the one drawn with that
/// first run moved to 0.
#[test]
fn segments_before_an_owners_first_run_take_the_first_runs_style() {
    use fantasymapcraft_region::EdgeStyles;
    let limits = Limits::default();
    let square = |x: i64, y: i64| {
        let points = [(x, y), (x + 800, y), (x + 800, y + 800), (x, y + 800)].map(|(x, y)| GridPoint::new(x * Q, y * Q));
        MultiPolygon::new([Polygon::new(Ring::new(points, &limits).unwrap(), [])])
    };
    let (one, two) = (ObjectId::from_raw(1).unwrap(), ObjectId::from_raw(2).unwrap());
    let outline = stack_apply(&Outline::default(), &square(0, 0), Mode::Add, one, &limits, &RegionBudget::default()).unwrap().outline;
    let outline = stack_apply(&outline, &square(400, 300), Mode::Add, two, &limits, &RegionBudget::default()).unwrap().outline;
    let style = |r: Recipe, seed: u64| EdgeStyle::of(&r, Seed(seed), 1.0, &Overrides::default()).unwrap();
    let drawn = |first: u32| {
        let mut styles = EdgeStyles::new();
        styles.insert(Owner::Entry(one), style(rocky(), 1));
        styles.insert_runs(Owner::Entry(two), vec![(first, style(ragged(), 2)), (3, style(beach(), 3))]);
        assert_eq!(styles.at(&Owner::Entry(two), 0), styles.at(&Owner::Entry(two), first), "the style before the first run is the first run's");
        derive(&outline, &styles, Lod::FULL, &limits, &EdgeBudget::default(), None).unwrap().region_in(None)
    };
    assert_eq!(drawn(2), drawn(0), "segments 0 and 1 are drawn as the first run's");
}

/// A change of tip on one owner blends both styles near the junction, fading away from it.
#[test]
fn a_tip_boundary_cross_fades_the_styles_of_one_owner() {
    use fantasymapcraft_region::{boundary_samples, edge_geometry};
    let (shores, body, owner) = (Shores::new(), long_coast(), ObjectId::from_raw(1).unwrap());
    let painted = tipped_stack(owner, &body, Some(rocky_then_beach()));
    let (styles, _) = edge_styles(&painted, |b| shores.recipe(b)).unwrap();
    let samples = boundary_samples(&painted.outline, &styles, Lod::FULL, &EdgeBudget::default()).unwrap();
    let junction = body.rings().next().unwrap().points()[3];
    let mut near: Vec<_> = samples.iter().filter(|s| s.piece[0] == junction).collect();
    near.sort_by(|a, b| a.pos[0].total_cmp(&b.pos[0]).then(a.pos[1].total_cmp(&b.pos[1])));
    assert!(near.len() > 2);
    let mixed = near.iter().find(|s| s.blend[2].1 > 0.0 && s.blend[0].1 < 1.0).expect("the previous tip contributes at the junction");
    assert!(near.iter().any(|s| s.blend[2].1 < mixed.blend[2].1 && s.blend[0].1 > mixed.blend[0].1), "the other tip fades out along the run");
    assert!(mixed.blend.iter().all(|(o, _)| *o == Owner::Entry(owner)), "both styles belong to the same owner");
    let geometry = edge_geometry(&painted.outline, &styles, Lod::FULL, &EdgeBudget::default()).unwrap();
    let ring = geometry.rings.iter().find(|r| r.polygon == mixed.polygon && r.ring == mixed.ring).unwrap();
    let i = ring.pieces.iter().position(|p| [p.a, p.b] == mixed.piece).unwrap();
    let fields = [ring.pieces[i].field, ring.pieces[(i + 1) % ring.pieces.len()].field, ring.pieces[(i + ring.pieces.len() - 1) % ring.pieces.len()].field];
    assert_ne!(fields[0], fields[2], "the previous tip has a distinct field");
    let expected: f64 = fields
        .iter()
        .zip(mixed.blend)
        .map(|(&slot, (_, weight))| {
            let field = &geometry.fields[slot];
            weight * field.amp * field.fractal.at(mixed.pos[0], mixed.pos[1])
        })
        .sum();
    assert!((mixed.raw - expected).abs() < 1e-9, "the mixed sample uses both tips' fields: {} versus {expected}", mixed.raw);
}

/// Returning to a previous style reuses its field rather than allocating one per run.
#[test]
fn repeated_tip_styles_share_a_field() {
    use fantasymapcraft_region::edge_geometry;
    let (shores, body, owner) = (Shores::new(), long_coast(), ObjectId::from_raw(1).unwrap());
    let mut tips = rocky_then_beach();
    tips.runs.push(TipRun { first_segment: 5, brush: tip_ref("land-rocky") });
    let painted = tipped_stack(owner, &body, Some(tips));
    let (styles, _) = edge_styles(&painted, |b| shores.recipe(b)).unwrap();
    let geometry = edge_geometry(&painted.outline, &styles, Lod::FULL, &EdgeBudget::default()).unwrap();
    let pieces = &geometry.rings[0].pieces;
    assert_eq!(pieces[0].field, pieces[5].field, "the Rocky runs share their field");
    assert_ne!(pieces[0].field, pieces[3].field, "Beach has a different field");
    assert!(geometry.fields.len() < styles.run_count(), "fields follow distinct styles, not runs");
    assert!(geometry.fields.len() > styles.len(), "one owner has multiple fields");
}

/// A fill moved with its tips keeps each stretch's detail (R5 CO2b): every vertex of its coast is
/// where it was, as far along. Were its tips not told, its detail would be another.
#[test]
fn a_moved_coast_keeps_its_detail() {
    let (shores, limits) = (Shores::new(), Limits::default());
    let fill = tipped_stack(ObjectId::from_raw(1).unwrap(), &long_coast(), Some(rocky_then_beach()));
    let by = GridPoint::new(300_017, -123_457);
    let coast = |p: &Painted| derived_with(p, &shores).region_in(None);
    let moved = fill.moved(by, &limits).unwrap();
    assert_eq!(coast(&moved), coast(&fill).moved(by, &limits).unwrap());
    let drawn_there = tipped_stack(ObjectId::from_raw(1).unwrap(), &long_coast().moved(by, &limits).unwrap(), Some(rocky_then_beach()));
    assert_ne!(coast(&moved), coast(&drawn_there));
}
