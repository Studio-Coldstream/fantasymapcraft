//! Building display lists: order, culling, reported gaps, determinism, partition; and the list's
//! own checks.

use std::sync::Arc;

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_derive::{
    Budget, CancelToken, Defs, DeriveError, DisplayList, Item, Lod, NoProgress, Notice, Opacity, Paint, Partition, PathStyle, Progress, Role, RunKind, View,
    ViewId, Work, build_display_list,
};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, LayerTarget, Map};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon};
use fantasymapcraft_pack::Colour;

use super::{LOOK, add, build, build_in, extent, look, new_map, region, square, square_ring, with_paper};

/// The drawn content in order, without ids: (core layer, colour, geometry) per path.
fn drawn(items: &[Item]) -> Vec<(Option<CoreKind>, Colour, MultiPolygon)> {
    let mut out = Vec::new();
    let mut stack: Vec<(Option<CoreKind>, std::slice::Iter<'_, Item>)> = vec![(None, items.iter())];
    while let Some((layer, it)) = stack.last_mut() {
        let layer = *layer;
        match it.next() {
            None => {
                stack.pop();
            }
            Some(Item::Path { geom, paint: Paint::Solid(c), .. }) => out.push((layer, *c, (**geom).clone())),
            Some(Item::Group { layer, items, .. }) => stack.push((Some(*layer), items.iter())),
            Some(_) => {}
        }
    }
    out
}

/// The objects drawn, in order.
fn objects(items: &[Item]) -> Vec<ObjectId> {
    let mut out = Vec::new();
    let mut stack = vec![items.iter()];
    while let Some(it) = stack.last_mut() {
        match it.next() {
            None => {
                stack.pop();
            }
            Some(Item::Group { object, items, .. }) => {
                out.extend(*object);
                stack.push(items.iter());
            }
            Some(_) => {}
        }
    }
    out
}

#[test]
fn order_follows_the_layers_not_the_history() {
    let look = look(LOOK);
    // Water first, then land.
    let mut bk = Bookkeeping::default();
    let a = new_map(&mut bk);
    let (a, _) = add(&a, CoreKind::WorldWater, square(&mut bk, 0, 0, 8192), &mut bk);
    let (a, _) = add(&a, CoreKind::WorldLand, square(&mut bk, 4096, 0, 4096), &mut bk);
    // Land first, with a detour: an object added and removed, and the land edited in place.
    let mut bk = Bookkeeping::default();
    let b = new_map(&mut bk);
    let (b, land) = add(&b, CoreKind::WorldLand, square(&mut bk, 0, 0, 1024), &mut bk);
    let (b, gone) = add(&b, CoreKind::WorldLand, square(&mut bk, 100, 100, 512), &mut bk);
    let b = b.without_object(gone).unwrap();
    let (b, _) = add(&b, CoreKind::WorldWater, square(&mut bk, 0, 0, 8192), &mut bk);
    let b = b.with_object(land, square(&mut bk, 4096, 0, 4096), &mut bk).unwrap();

    let (da, db) = (drawn(build(&a, &look).list.items()), drawn(build(&b, &look).list.items()));
    assert_eq!(da, db);
    let layers: Vec<_> = da.iter().map(|(l, ..)| l.unwrap()).collect();
    assert_eq!(
        layers,
        [CoreKind::WorldPaper, CoreKind::WorldLand, CoreKind::WorldWater],
        "sea in paper is below land, which is below water, whatever was painted first"
    );
}

#[test]
fn order_within_a_core_layer_follows_its_user_layers() {
    let look = look(LOOK);
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let (map, upper) = map.with_new_node(CoreKind::WorldLand, None, "Islands", false, &mut bk).unwrap();
    // Painted into the upper user layer first, then into the lower one.
    let (map, top) = map.with_new_object(CoreKind::WorldLand, Some(upper), square(&mut bk, 0, 0, 1024), &mut bk).unwrap();
    let (map, bottom) = add(&map, CoreKind::WorldLand, square(&mut bk, 2048, 0, 1024), &mut bk);
    assert_eq!(objects(build(&map, &look).list.items()), [bottom, top]);

    // Hiding the upper layer hides only its object.
    let hidden = map.with_visible(LayerTarget::Node(upper), false).unwrap();
    assert_eq!(objects(build(&hidden, &look).list.items()), [bottom]);
    let no_land = map.with_visible(LayerTarget::Core(CoreKind::WorldLand), false).unwrap();
    assert!(objects(build(&no_land, &look).list.items()).is_empty());
}

#[test]
fn culling_keeps_everything_that_meets_the_region() {
    let look = look(LOOK);
    let mut bk = Bookkeeping::default();
    let mut map = new_map(&mut bk);
    let mut squares = Vec::new();
    // A grid of squares, some touching each other's corners.
    for i in 0..8i64 {
        for j in 0..8i64 {
            let (x, y, side) = (i * 3000 - 12000, j * 2500 - 10000, 1000 + (i * 7 + j * 13) % 2000);
            let (m, id) = add(&map, CoreKind::WorldLand, square(&mut bk, x, y, side), &mut bk);
            map = m;
            squares.push((id, GridRect::new(GridPoint::new(x, y), GridPoint::new(x + side, y + side))));
        }
    }
    let mut dropped_any = false;
    for k in 0..40i64 {
        let (x, y) = ((k * 1777) % 24000 - 12000, (k * 2311) % 20000 - 10000);
        let region = GridRect::new(GridPoint::new(x, y), GridPoint::new(x + 1 + (k * 509) % 6000, y + (k * 701) % 6000));
        let kept = objects(build_in(&map, &look, region, &Partition::none()).list.items());
        for (id, bounds) in &squares {
            if bounds.intersects(&region) {
                assert!(kept.contains(id), "object {id} meets region {region:?} and must be kept");
            } else {
                dropped_any |= !kept.contains(id);
            }
        }
    }
    assert!(dropped_any, "regions away from objects must cull something");
}

#[test]
fn missing_look_roles_are_reported() {
    let mut bk = Bookkeeping::default();
    let map = with_paper(&new_map(&mut bk), &mut bk);
    let (map, _) = add(&map, CoreKind::WorldWater, square(&mut bk, 0, 0, 1024), &mut bk);
    let full = build(&map, &look(LOOK));
    assert!(!full.notices.iter().any(|n| matches!(n, Notice::MissingRole { .. })));
    // This look has a fill for land only.
    let sparse = look("id = \"sparse\"\nname = \"Sparse\"\nmode = \"world\"\n[styles.\"world.land\"]\nfill = \"#112233\"\n");
    let built = build(&map, &sparse);
    assert!(built.notices.contains(&Notice::MissingRole { layer: CoreKind::WorldWater, role: Role::Fill }));
    // Something is still drawn for them, with the documented fallbacks.
    let colours: Vec<_> = drawn(built.list.items()).into_iter().map(|(l, c, _)| (l.unwrap(), c)).collect();
    assert!(colours.contains(&(CoreKind::WorldWater, Notice::fallback(CoreKind::WorldWater))));
    assert!(built.notices.contains(&Notice::MissingRole { layer: CoreKind::WorldPaper, role: Role::Fill }));
    // Without a paper fill the sheet takes `paper`'s own aged colour (D105); a refused sheet's flat
    // page takes the fallback (`paper::a_refused_sheet_is_the_flat_page_and_is_reported`).
    assert!(colours.iter().any(|&(l, c)| l == CoreKind::WorldPaper && c != Notice::fallback(CoreKind::WorldPaper)));
}

#[test]
fn rebuilding_gives_an_equal_list() {
    let look = look(LOOK);
    let mut bk = Bookkeeping::default();
    let map = with_paper(&new_map(&mut bk), &mut bk);
    let (map, _) = add(&map, CoreKind::WorldLand, square(&mut bk, 0, 0, 4096), &mut bk);
    let (map, _) = add(&map, CoreKind::WorldWater, square(&mut bk, -9000, 0, 4096), &mut bk);
    assert_eq!(build(&map, &look), build(&map, &look));
    // An independent clone of the version builds the same list too.
    let copy: Map = map.clone();
    assert_eq!(build(&copy, &look), build(&map, &look));
}

#[test]
fn partition_gives_targets_runs_of_their_own() {
    let look = look(LOOK);
    let mut bk = Bookkeeping::default();
    let map = with_paper(&new_map(&mut bk), &mut bk);
    let (map, a) = add(&map, CoreKind::WorldLand, square(&mut bk, 0, 0, 1024), &mut bk);
    let (map, x) = add(&map, CoreKind::WorldLand, square(&mut bk, 2048, 0, 1024), &mut bk);
    let (map, b) = add(&map, CoreKind::WorldLand, square(&mut bk, 4096, 0, 1024), &mut bk);
    let whole = build(&map, &look);
    let cut = build_in(&map, &look, extent(), &Partition::at([x]).unwrap());

    // Same content in the same order, only cut.
    assert_eq!(drawn(whole.list.items()), drawn(cut.list.items()));
    assert_eq!(objects(cut.list.items()), [a, x, b]);
    assert_eq!(whole.runs.len(), 1);
    // The runs cover the items in order, the target's run holds only the target.
    let mut next = 0;
    for run in &cut.runs {
        assert_eq!(run.items.start, next);
        next = run.items.end;
    }
    assert_eq!(next, cut.list.items().len());
    let target = cut.runs.iter().find(|r| r.kind == RunKind::Target(x)).unwrap();
    assert_eq!(objects(&cut.list.items()[target.items.clone()]), [x]);
    assert!(cut.runs.len() > whole.runs.len());
}

#[test]
fn a_look_for_another_mode_is_refused() {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let city = look("id = \"town\"\nname = \"Town\"\nmode = \"city\"\n");
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let r = build_display_list(
        View { id: ViewId(1), map: &map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
        &city,
        Lod::FULL,
        extent(),
        &Partition::none(),
        &mut work,
    );
    assert!(matches!(r, Err(DeriveError::WrongLook { .. })));
}

#[test]
fn a_build_over_budget_stops() {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let (map, _) = add(&map, CoreKind::WorldLand, square(&mut bk, 0, 0, 1024), &mut bk);
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::new(3).unwrap(), &cancel, &NoProgress);
    let r = build_display_list(
        View { id: ViewId(1), map: &map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
        &look(LOOK),
        Lod::FULL,
        extent(),
        &Partition::none(),
        &mut work,
    );
    assert!(matches!(r, Err(DeriveError::OverBudget { .. })));
}

#[test]
fn display_lists_refuse_bad_structure() {
    let group = |items| Item::Group { layer: CoreKind::WorldLand, object: None, consequence: false, opacity: Opacity::OPAQUE, clip: None, items };
    let mut deep = Vec::new();
    for _ in 0..64 {
        deep = vec![group(deep)];
    }
    assert!(matches!(DisplayList::new(deep, Defs::default(), ViewId(1), Lod::FULL), Err(DeriveError::TooDeep { .. })));

    // A clip that another list defined.
    let mut other = Defs::default();
    let clip = other.add_clip(Arc::new(MultiPolygon::empty())).unwrap();
    let clipped = Item::Group { layer: CoreKind::WorldLand, object: None, consequence: false, opacity: Opacity::OPAQUE, clip: Some(clip), items: vec![] };
    assert!(matches!(DisplayList::new(vec![clipped], Defs::default(), ViewId(1), Lod::FULL), Err(DeriveError::UnknownRef { .. })));

    let empty = Item::Path { geom: Arc::new(MultiPolygon::empty()), style: PathStyle::Fill, paint: Paint::Solid(Colour([0; 4])) };
    assert!(DisplayList::new(vec![empty], Defs::default(), ViewId(1), Lod::FULL).is_err());
}

#[test]
fn culling_keeps_area_outside_the_outer_ring() {
    // geom does not require holes inside their outer ring: a "hole" far from the outer ring is
    // filled area of its own (non-zero winding), which outer-ring bounds would miss.
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let body = MultiPolygon::new([Polygon::new(square_ring(0, 0, 1024), [square_ring(100_000, 0, 1024)])]);
    let (map, id) = add(&map, CoreKind::WorldLand, region(&mut bk, body), &mut bk);
    let view = GridRect::new(GridPoint::new(100_200, 200), GridPoint::new(100_400, 400));
    assert_eq!(objects(build_in(&map, &look(LOOK), view, &Partition::none()).list.items()), [id]);
    // And a view that meets only an edge of it, by a single point, keeps it too.
    let corner = GridRect::new(GridPoint::new(101_024, 1024), GridPoint::new(102_000, 2000));
    assert_eq!(objects(build_in(&map, &look(LOOK), corner, &Partition::none()).list.items()), [id]);
}

/// Cancels its token at the first progress report.
struct CancelOnReport(CancelToken);

impl Progress for CancelOnReport {
    fn report(&self, _done: u64, _total: u64) {
        self.0.cancel();
    }
}

#[test]
fn cancel_and_budget_stop_builds_that_draw_nothing() {
    let mut bk = Bookkeeping::default();
    let mut map = new_map(&mut bk);
    for i in 0..32 {
        map = add(&map, CoreKind::WorldLand, square(&mut bk, i * 2048, 0, 1024), &mut bk).0;
    }
    // Every object is culled: no item is emitted, yet the work is still metered.
    let far = GridRect::new(GridPoint::new(-900_000, -900_000), GridPoint::new(-899_000, -899_000));
    let view = View { id: ViewId(1), map: &map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder };
    let cancel = CancelToken::new();
    let progress = CancelOnReport(cancel.clone());
    let mut work = Work::new(Budget::default(), &cancel, &progress);
    let r = build_display_list(view, &look(LOOK), Lod::FULL, far, &Partition::none(), &mut work);
    assert_eq!(r, Err(DeriveError::Cancelled));
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::new(64).unwrap(), &cancel, &NoProgress);
    let r = build_display_list(view, &look(LOOK), Lod::FULL, far, &Partition::none(), &mut work);
    assert!(matches!(r, Err(DeriveError::OverBudget { .. })));
}

#[test]
fn refusing_a_deep_list_does_not_overflow_the_stack() {
    // On a small stack, a refused tree 100,000 groups deep must be dropped without recursion
    // (if it were not, the test binary would abort).
    let handle = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(|| {
            let mut deep = Vec::new();
            for _ in 0..100_000 {
                deep = vec![Item::Group { layer: CoreKind::WorldLand, object: None, consequence: false, opacity: Opacity::OPAQUE, clip: None, items: deep }];
            }
            matches!(DisplayList::new(deep, Defs::default(), ViewId(1), Lod::FULL), Err(DeriveError::TooDeep { .. }))
        })
        .unwrap();
    assert!(handle.join().unwrap());
}

#[test]
fn too_many_runs_combine_from_the_lowest_target_up() {
    let look = look(LOOK);
    let mut bk = Bookkeeping::default();
    let mut map = with_paper(&new_map(&mut bk), &mut bk);
    let mut ids = Vec::new();
    for i in 0..64 {
        let (m, id) = add(&map, CoreKind::WorldLand, square(&mut bk, i * 2048, 0, 1024), &mut bk);
        map = m;
        ids.push(id);
    }
    // Every other object a target: 2 × targets + 1 runs, below and above the cap.
    let few = build_in(&map, &look, extent(), &Partition::at(ids.iter().copied().skip(1).step_by(2).take(15)).unwrap());
    assert!(few.runs.len() <= 32);
    assert!(!few.notices.contains(&Notice::RunsCombined));
    assert!(few.runs.iter().all(|r| r.kind != RunKind::Combined));
    let many = build_in(&map, &look, extent(), &Partition::at(ids.iter().copied().skip(1).step_by(2).take(32)).unwrap());
    assert!(many.runs.len() <= 32);
    assert!(many.notices.contains(&Notice::RunsCombined));
    // The order is unchanged, and the combined run reaches the top.
    assert_eq!(objects(many.list.items()), ids);
    assert_eq!(many.runs.last().map(|r| (r.kind, r.items.end)), Some((RunKind::Combined, many.list.items().len())));
}

#[test]
fn flat_region_fills_are_reported() {
    let mut bk = Bookkeeping::default();
    let empty = new_map(&mut bk);
    assert!(build(&empty, &look(LOOK)).notices.is_empty());
    let (map, _) = add(&empty, CoreKind::WorldLand, square(&mut bk, 0, 0, 1024), &mut bk);
    assert!(build(&map, &look(LOOK)).notices.contains(&Notice::FlatRegions { layer: CoreKind::WorldLand }));
}

#[test]
fn a_polygon_with_many_holes_is_charged_as_it_is_read() {
    // One polygon with 5,000 holes: refused under a tiny budget, the work never past it.
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let holes = (0..5000i64).map(|i| square_ring(1000 + (i % 100) * 3000, 1000 + (i / 100) * 3000, 1000));
    let body = MultiPolygon::new([Polygon::new(square_ring(0, 0, 400_000), holes)]);
    let (map, _) = add(&map, CoreKind::WorldLand, region(&mut bk, body), &mut bk);
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::new(100).unwrap(), &cancel, &NoProgress);
    let r = build_display_list(
        View { id: ViewId(1), map: &map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
        &look(LOOK),
        Lod::FULL,
        extent(),
        &Partition::none(),
        &mut work,
    );
    assert!(matches!(r, Err(DeriveError::OverBudget { .. })));
    assert!(work.spent() <= 100);
    // With room, it is drawn (WorldPaper sea and WorldLand).
    assert_eq!(build(&map, &look(LOOK)).list.items().len(), 2);
}

/// Cancels its token when progress reaches the end.
struct CancelAtEnd(CancelToken);

impl Progress for CancelAtEnd {
    fn report(&self, done: u64, total: u64) {
        if done == total {
            self.0.cancel();
        }
    }
}

#[test]
fn cancelling_at_the_last_progress_report_still_cancels() {
    let mut bk = Bookkeeping::default();
    let map = with_paper(&new_map(&mut bk), &mut bk);
    let (map, _) = add(&map, CoreKind::WorldLand, square(&mut bk, 0, 0, 1024), &mut bk);
    let cancel = CancelToken::new();
    let progress = CancelAtEnd(cancel.clone());
    let mut work = Work::new(Budget::default(), &cancel, &progress);
    let r = build_display_list(
        View { id: ViewId(1), map: &map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
        &look(LOOK),
        Lod::FULL,
        extent(),
        &Partition::none(),
        &mut work,
    );
    assert_eq!(r, Err(DeriveError::Cancelled));
}

#[test]
fn region_fills_draw_the_documents_outline() {
    // The document holds the outline in shared chunks (plan P1b O3), so the fill is a copy of it,
    // vertex for vertex, not something derived from it.
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let (map, id) = add(&map, CoreKind::WorldLand, square(&mut bk, 0, 0, 1024), &mut bk);
    let fantasymapcraft_doc::Payload::Painted { painted, .. } = map.object(id).unwrap().payload() else { panic!("a painted object") };
    let stored = painted.outline.to_region();
    let built = build(&map, &look(LOOK));
    let mut drawn = false;
    let mut stack = vec![built.list.items()];
    while let Some(items) = stack.pop() {
        for item in items {
            match item {
                Item::Path { geom, .. } => drawn |= **geom == stored,
                Item::Group { items, .. } => stack.push(items),
                _ => {}
            }
        }
    }
    assert!(drawn);
}

/// A World hill whose parts paint ground and ink.
fn hill() -> Arc<fantasymapcraft_pack::Symbol> {
    let text = r#"
id = "hill"
mode = "world"
slot = "terrain.hill"
weight = 1
view = "oblique"
size = [4096, 2048]
anchor = [2048, 2048]
default_size = 4096
footprint = { outer = [[0, 1024], [0, 2048], [4096, 2048], [4096, 1024]] }

[[parts]]
role = "ground"
kind = "fill"
fill = [{ outer = [[0, 2048], [4096, 2048], [2048, 0]] }]

[[parts]]
role = "ink"
kind = "ink"
line = { points = [[0, 2048], [2048, 0], [4096, 2048]] }
"#;
    Arc::new(fantasymapcraft_pack::read_symbol(text.as_bytes(), &fantasymapcraft_pack::PackLimits::default()).unwrap())
}

/// #151: a symbol or placeholder defined again is the entry already there, however many
/// instances define it (so SVG writes one `<symbol>` and the list one report line for it), and
/// only distinct definitions count towards the cap, past which they are still refused by name.
#[test]
fn equal_symbols_share_one_entry_and_only_distinct_ones_count_to_the_cap() {
    use fantasymapcraft_base::Explain;
    use fantasymapcraft_derive::{Missing, Placeholder};

    let side = GridPoint::new(2048, 2048);
    let ghost = |reference: String| Placeholder::new(side, reference, Missing::NotFound).unwrap();
    let mut defs = Defs::default();
    let art = hill();
    // More instances than the cap of distinct definitions, each defining its symbol anew.
    let mut refs = std::collections::BTreeSet::new();
    for _ in 0..70_000 {
        refs.insert(defs.add_symbol(Arc::new((*art).clone())).unwrap());
        refs.insert(defs.add_placeholder(ghost("lost/hill".into())).unwrap());
    }
    assert_eq!((refs.len(), defs.symbols().len()), (2, 2), "one entry for the symbol, one for its placeholder");
    // Distinct placeholders are entries of their own, to the cap, and refused by name past it.
    let refused = (0..).find_map(|i: u64| defs.add_placeholder(ghost(format!("lost/{i}"))).err()).unwrap();
    match &refused {
        DeriveError::TooMany { field: "defs.symbols", max } => assert_eq!(u64::try_from(defs.symbols().len()).unwrap(), *max),
        other => panic!("expected the symbols' cap, got {other:?}"),
    }
    assert!(refused.message().english().contains("defs.symbols"), "{}", refused.message().english());
    // Still the same entry for a symbol defined before.
    assert!(refs.contains(&defs.add_symbol(art).unwrap()));
}

#[test]
fn hostile_instances_are_refused_by_name_before_drawing() {
    use fantasymapcraft_base::{Explain, Quanta};
    use fantasymapcraft_derive::{MAX_INSTANCE_REACH, MAX_INSTANCE_SCALE, PatternRef, RolePaints, Xform};
    use fantasymapcraft_pack::{Mode, Role};

    let ink = Paint::Solid(Colour([0, 0, 0, 255]));
    let world = Arc::new(RolePaints::new(Mode::World, [(Role::Ground, ink), (Role::Ink, ink)], Quanta(64)).unwrap());
    let refused = |xform: [f64; 6], paints: &Arc<RolePaints>| {
        let mut defs = Defs::default();
        let symbol = defs.add_symbol(hill()).unwrap();
        DisplayList::new(vec![Item::Instance { symbol, xform: Xform::new(xform).unwrap(), paints: paints.clone() }], defs, ViewId(1), Lod::FULL).err()
    };
    assert_eq!(refused([1.0, 0.0, 0.0, 1.0, 5.0, 5.0], &world), None, "an ordinary instance is accepted");
    // Non-finite transforms cannot be made at all.
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(matches!(Xform::new([1.0, 0.0, 0.0, bad, 0.0, 0.0]), Err(DeriveError::OutOfRange { field: "xform" })));
    }
    let huge = MAX_INSTANCE_SCALE * 2.0;
    assert_eq!(refused([huge, 0.0, 0.0, huge, 0.0, 0.0], &world), Some(DeriveError::OutOfRange { field: "instance.scale" }));
    assert_eq!(refused([0.0, -huge, 1.0, 0.0, 0.0, 0.0], &world), Some(DeriveError::OutOfRange { field: "instance.scale" }));
    assert_eq!(refused([1.0, 0.0, 0.0, 1.0, MAX_INSTANCE_REACH * 2.0, 0.0], &world), Some(DeriveError::OutOfRange { field: "instance.position" }));
    // A role the symbol's mode does not have is refused by name when the paints are made.
    let err = RolePaints::new(Mode::World, [(Role::RoofTile, ink)], Quanta(64)).unwrap_err();
    assert!(err.message().english().contains("roof_tile"), "{}", err.message().english());
    // Paints for another mode, a pattern the list does not define, and a line of no width.
    let city = Arc::new(RolePaints::new(Mode::City, [(Role::Ground, ink)], Quanta(64)).unwrap());
    assert_eq!(refused([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], &city), Some(DeriveError::OutOfRange { field: "instance.paints.mode" }));
    // A pattern of another list's defs: the list the instance is in defines none.
    let undefined: PatternRef = Defs::default().add_pattern(dots()).unwrap();
    let patterned = Arc::new(RolePaints::new(Mode::World, [(Role::Ground, Paint::Pattern(undefined))], Quanta(64)).unwrap());
    assert_eq!(refused([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], &patterned), Some(DeriveError::UnknownRef { what: "pattern" }));
    assert!(RolePaints::new(Mode::World, [], Quanta(0)).is_err());
}

/// A pattern of one square dot.
fn dots() -> Arc<fantasymapcraft_derive::Pattern> {
    let dot = MultiPolygon::new([Polygon::new(square_ring(0, 0, 4), [])]);
    Arc::new(fantasymapcraft_derive::Pattern::new(GridPoint::new(8, 8), None, vec![(Arc::new(dot), Colour([0, 0, 0, 255]))]).unwrap())
}

#[test]
fn palettes_paint_roles_with_fallback_and_report_undefined_patterns() {
    use fantasymapcraft_base::Quanta;
    use fantasymapcraft_derive::RolePaints;
    use fantasymapcraft_pack::{ItemId, Mode, PackLimits, Role, read_palette};

    let colours = read_palette(
        b"id = \"night\"\nname = \"Night\"\nmode = \"world\"\n[roles]\nink = \"#101010\"\nforest = \"stipple\"\nsea = \"waves\"\n[print]\nink = { grey = 0 }\nforest = { grey = 0 }\nsea = { grey = 200 }\n",
        &PackLimits::default(),
    )
    .unwrap();
    let symbols = read_palette(
        b"id = \"day\"\nname = \"Day\"\nmode = \"world\"\n[roles]\nink = \"#3b2f22\"\nground = \"#d8c49a\"\n[print]\nink = { grey = 0 }\nground = { grey = 0 }\n",
        &PackLimits::default(),
    )
    .unwrap();
    let mut defs = Defs::default();
    let stipple = defs.add_pattern(dots()).unwrap();
    let (paints, greyed) =
        RolePaints::from_palettes(Mode::World, Some(&colours), Some(&symbols), Quanta(64), |id: &ItemId| (id.as_str() == "stipple").then_some(stipple))
            .unwrap();
    assert_eq!(paints.paint(Role::Ink), Some(Paint::Solid(Colour([0x10, 0x10, 0x10, 255]))), "the colours look's palette wins");
    assert_eq!(paints.paint(Role::Ground), Some(Paint::Solid(Colour([0xd8, 0xc4, 0x9a, 255]))), "a role it lacks comes from the symbols look's");
    assert_eq!(paints.paint(Role::Forest), Some(Paint::Pattern(stipple)));
    assert_eq!(paints.paint(Role::Sea), Some(Paint::Solid(Colour([200, 200, 200, 255]))), "a pattern nobody defines is drawn in its print grey");
    assert_eq!(greyed, [Role::Sea], "and is reported");
    assert_eq!(paints.paint(Role::Shade), None, "a role neither palette paints draws nothing");
}

/// A World print palette as `packtool`'s `palette.print` makes one (our own): every role painted
/// with its print grey, or with its pattern where its print mapping has one.
pub const PRINT_PALETTE: &str = r##"
id = "print"
name = "Print"
mode = "world"

[roles]
paper = "#ffffff"
ground = "#ffffff"
sea = "water-lines"
shade = "#d6d6d6"
forest = "stipple"
forest_shade = "stipple-dense"
ink = "#1a1a1a"
realm_1 = "hatch-left"
realm_2 = "hatch-right"
realm_3 = "#8c8c8c"

[print]
paper = { grey = 255 }
ground = { grey = 255 }
sea = { grey = 240, pattern = "water-lines" }
shade = { grey = 214 }
forest = { grey = 230, pattern = "stipple" }
forest_shade = { grey = 200, pattern = "stipple-dense" }
ink = { grey = 26 }
realm_1 = { grey = 90, pattern = "hatch-left" }
realm_2 = { grey = 150, pattern = "hatch-right" }
realm_3 = { grey = 140 }
"##;

#[test]
fn every_role_of_a_print_palette_resolves_to_its_print_grey() {
    use fantasymapcraft_base::Quanta;
    use fantasymapcraft_derive::{RolePaints, pattern_grey};
    use fantasymapcraft_pack::{Mode, PackLimits, Paint as PackPaint, read_palette};

    let print = read_palette(PRINT_PALETTE.as_bytes(), &PackLimits::default()).unwrap();
    // As derive resolves placed symbols' parts: no pattern is defined yet.
    let (paints, greyed) = RolePaints::from_palettes(Mode::World, Some(&print), None, Quanta(64), |_| None).unwrap();
    for (&role, paint) in &print.roles {
        let grey = print.print(role).unwrap().grey;
        let want = Colour([grey, grey, grey, 255]);
        assert_eq!(paints.paint(role), Some(Paint::Solid(want)), "{} is not drawn in its print grey", role.as_str());
        assert_eq!(pattern_grey(&print, role), Some(want));
        assert_eq!(greyed.contains(&role), matches!(paint, PackPaint::Pattern(_)), "{}: only a pattern's grey is reported", role.as_str());
    }
    assert_eq!(paints.paints().len(), print.roles.len(), "a role the palette does not paint is painted");
}

/// A palette is refused here as `pack` refuses it, however it was made: one loaded and then given
/// an alpha on `wood`, a role drawn opaque (only the grid and the shadow are translucent, D125),
/// is refused naming the role, whether it gives the colours or the symbols.
#[test]
fn a_palette_with_an_alpha_on_an_opaque_role_is_refused() {
    use fantasymapcraft_base::Quanta;
    use fantasymapcraft_derive::{DeriveError, RolePaints};
    use fantasymapcraft_pack::{Mode, PackError, PackLimits, Paint as PackPaint, Role, read_palette};

    let palette = read_palette(
        b"id = \"stone\"\nname = \"Stone\"\nmode = \"battle\"\n[roles]\nfloor = \"#a69e90\"\nwood = \"#8b5c3d\"\nshadow = \"#110c0759\"\n[print]\nfloor = { grey = 200 }\nwood = { grey = 130 }\nshadow = { grey = 110 }\n",
        &PackLimits::default(),
    )
    .unwrap();
    assert!(RolePaints::from_palettes(Mode::Battle, Some(&palette), None, Quanta(64), |_| None).is_ok());
    let mut see_through = palette.clone();
    see_through.roles.insert(Role::Wood, PackPaint::Colour(Colour([0x8b, 0x5c, 0x3d, 0x80])));
    let want = DeriveError::Look(PackError::OpaqueRole { role: "wood" });
    for (colours, symbols) in [(Some(&see_through), None), (Some(&palette), Some(&see_through))] {
        match RolePaints::from_palettes(Mode::Battle, colours, symbols, Quanta(64), |_| None) {
            Err(e) => assert_eq!(e, want),
            Ok(_) => panic!("a palette painting wood with an alpha was used"),
        }
    }
}
