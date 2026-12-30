//! Moving a landmass (R5 CO2b, E2.7): the stack there is the one it was here, and so is its
//! detail, settled or not.

use super::*;

/// A step that no noise cell and no cell of an index or a check repeats at.
const BY: GridPoint = GridPoint { x: 300_017, y: -123_457 };
const BACK: GridPoint = GridPoint { x: -BY.x, y: -BY.y };

/// The detailed coast of `p`, whether every sample of it was drawn in full, and (`keeps` false)
/// the one it would have if its strokes had not been told they moved.
fn detail(p: &Painted, keeps: bool) -> (MultiPolygon, bool) {
    let recipe = land();
    let (styles, _) = edge_styles(p, recipes(&recipe)).unwrap();
    let styles: EdgeStyles = styles.iter().map(|(&o, &s)| (o, if keeps { s } else { EdgeStyle { moved: [0; 2], ..s } })).collect();
    let d = derive(&p.outline, &styles, Lod::FULL, &Limits::default(), &EdgeBudget::default(), None).unwrap();
    let s = d.stats;
    let full = s.reduced_cells + s.zeroed_cells + s.verify_zeroed_cells + s.rings_kept == 0 && !s.stored_fallback;
    (d.region_in(None), full)
}

fn between(a: &MultiPolygon, b: &MultiPolygon) -> f64 {
    let apart = fantasymapcraft_geom::boolean(a, b, fantasymapcraft_geom::BoolOp::Xor, &Limits::default(), &BooleanBudget::default()).unwrap();
    apart.twice_area() as f64
}

/// Painting the moved entries again gives the moved outline, spans and all: the strokes' bodies are
/// the ones they had. Moved back, it is the stack it was.
#[test]
fn a_moved_stack_is_the_same_stack_there() {
    let (limits, recipe) = (Limits::default(), land());
    for seed in 0..24 {
        let (painted, _) = Scene::random(seed, 8, 200).painted().unwrap();
        let moved = painted.moved(BY, &limits).unwrap();
        let body = |e: &Entry| match &**e {
            EntryContent::Ribbon(r) => ribbon_entry_body(r, &recipe, Mu(0.0), None, &limits, &BodyBudget::of(&recipe.budget)).unwrap(),
            EntryContent::Polygon(p) => p.body.clone(),
        };
        let again = Scene { bodies: moved.entries.iter().map(body).collect(), entries: moved.entries.clone() };
        assert_eq!(again.painted().unwrap().0, moved, "seed {seed}");
        assert_eq!(moved.moved(BACK, &limits).unwrap(), painted, "seed {seed}");
    }
}

/// A moved coast has the detail it had, vertex for vertex, where all of it could be drawn. Where a
/// coast meets itself its detail is damped by the cells of the map it is in, so there it may
/// differ a little: by far less than if its noise had stayed behind.
#[test]
fn a_moved_coast_of_strokes_keeps_its_detail_settled_or_not() {
    let limits = Limits::default();
    let (mut exact, mut kept, mut left) = (0, 0.0, 0.0);
    for seed in 0..24 {
        let scene = Scene::random(seed, 8, 200);
        let (painted, checkpoints) = scene.painted().unwrap();
        let settled = settle_scene(&scene, &painted, 5, &checkpoints).unwrap().painted;
        for p in [painted, settled] {
            let moved = p.moved(BY, &limits).unwrap();
            let there = |keeps| {
                let (coast, full) = detail(&moved, keeps);
                (coast.moved(BACK, &limits).unwrap(), full)
            };
            let ((here, here_full), (coast, full), (loose, _)) = (detail(&p, true), there(true), there(false));
            if here_full && full {
                assert_eq!(coast, here, "seed {seed}");
                exact += 1;
            }
            kept += between(&coast, &here);
            left += between(&loose, &here);
        }
    }
    assert!(exact > 8, "{exact} coasts drawn in full");
    assert!(kept * 8.0 < left, "{kept} against {left}");
}
