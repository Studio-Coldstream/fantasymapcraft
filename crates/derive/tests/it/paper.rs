//! The paper sheet drawn (R5 PA2): as `paper` makes it, clipping the map, the look's paper aged by
//! its tint in the paper layer only (D105), what it does not draw reported, a refusal drawn flat, any number of workers.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use fantasymapcraft_base::{Limits, Parallel, Seed};
use fantasymapcraft_derive::{
    Budget, Built, CacheKey, CancelToken, Derivation, DisplayListDerivation, GivenCoasts, InOrder, Item, LeaveOut, ListInput, Lod, NoProgress, Notice, Paint,
    Partition, Role, Sheets, View, ViewId, Work, build_display_list, build_display_list_given, build_display_list_leaving_out,
};
use fantasymapcraft_doc::{
    Bookkeeping, CoreKind, Folds, LayerTarget, Map, MapKind, MapMeta, MapSettings, PackItemRef, PaperParams, PaperSheet, RefId, RollEdges, RollSurface,
};
use fantasymapcraft_geom::{GridRect, MultiPolygon};
use fantasymapcraft_pack::{Colour, ItemId};
use fantasymapcraft_paper::NotDrawn;

use super::{add, extent, look, new_map, square};

/// Jobs in reverse order on this thread.
struct Reversed;

impl Parallel for Reversed {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        (0..n).rev().for_each(job);
    }
}

/// Worker threads taking the next index from a shared counter: the order changes run to run.
struct Threads(usize);

impl Parallel for Threads {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        let next = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..self.0 {
                s.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= n {
                            break;
                        }
                        job(i);
                    }
                });
            }
        });
    }
}

fn sheet(params: PaperParams) -> PaperSheet {
    PaperSheet {
        id: fantasymapcraft_base::ObjectId::from_raw(900).unwrap(),
        preset: PackItemRef { pack: RefId::new("test-derive").unwrap(), id: RefId::new("plain").unwrap() },
        recipe_version: fantasymapcraft_paper::RECIPE.version,
        params,
        seed: Seed(5),
        surface: None,
    }
}

/// The test look's paper fill (`PAPER_ONLY_LOOK` / `LOOK`).
const PAPER_FILL: Colour = Colour([0xf0, 0xe6, 0xd0, 0xff]);

/// A World look with paper and land fills and water ink, but no `world.water` fill, so the paper
/// sheet itself (not an opaque sea replacing it under D166) is drawn in `WorldPaper`.
const PAPER_ONLY_LOOK: &str = r##"
id = "paper_only"
name = "Paper only"
mode = "world"

[styles."world.paper"]
fill = "#f0e6d0"

[styles."world.land"]
fill = "#d8c49a"

[styles."world.water"]
ink = "#3d6470"
"##;

/// Aged and ragged: a long, worn edge and a dark tint.
fn aged() -> PaperParams {
    PaperParams { age: 0.8, edge_jaggedness: 0.7, edge_wear: 0.6, tint: 0.5, ..PaperParams::default() }
}

/// A map with land and water on `paper`.
fn map_on(paper: PaperSheet) -> (Map, Bookkeeping) {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let (map, _) = add(&map, CoreKind::WorldLand, square(&mut bk, -4096, -4096, 8192), &mut bk);
    let (map, _) = add(&map, CoreKind::WorldWater, square(&mut bk, 8192, 0, 4096), &mut bk);
    (map.with_paper(Some(paper)).unwrap(), bk)
}

fn build_with(map: &Map, look_def: &fantasymapcraft_pack::Look, region: fantasymapcraft_geom::GridRect, workers: &dyn Parallel) -> Built {
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    build_display_list(
        View { id: ViewId(1), map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers },
        look_def,
        Lod::FULL,
        region,
        &Partition::none(),
        &mut work,
    )
    .unwrap()
}

fn build_on(map: &Map, workers: &dyn Parallel) -> Built {
    build_with(map, &look(PAPER_ONLY_LOOK), extent(), workers)
}

/// A core group's layer, clip and items.
type Group<'a> = (CoreKind, Option<&'a Arc<MultiPolygon>>, &'a [Item]);

/// Each core group's layer, clip and items.
fn groups(built: &Built) -> Vec<Group<'_>> {
    built
        .list
        .items()
        .iter()
        .map(|item| match item {
            Item::Group { layer, clip, items, .. } => (*layer, clip.and_then(|c| built.list.defs().clip(c)), items.as_slice()),
            other => panic!("a core group was expected, not {other:?}"),
        })
        .collect()
}

/// The paper layer's sheet: its region and colour.
fn drawn_sheet(built: &Built) -> (Arc<MultiPolygon>, Colour) {
    let (_, _, items) = groups(built).into_iter().find(|(l, ..)| *l == CoreKind::WorldPaper).expect("a paper group");
    match items.first() {
        Some(Item::Path { geom, paint: Paint::Solid(c), .. }) => (Arc::clone(geom), *c),
        other => panic!("the sheet was expected first in the paper layer, not {other:?}"),
    }
}

#[test]
fn the_sheet_is_drawn_as_paper_makes_it_and_clips_the_map() {
    for params in [PaperParams::default(), aged()] {
        let paper = sheet(params);
        let made = fantasymapcraft_paper::sheet(&paper, extent(), &Limits::default(), &InOrder).unwrap();
        let (map, _) = map_on(paper);
        let built = build_on(&map, &InOrder);
        let (region, colour) = drawn_sheet(&built);
        assert_eq!(*region, made.outline, "the sheet is paper's trimmed outline, not the page");
        assert_eq!(colour, fantasymapcraft_paper::aged_colour(PAPER_FILL, made.drawn.tint), "and is filled in the look's paper aged by its tint");
        // Every core group is clipped to that very outline: nothing shows past the ragged edge.
        assert!(groups(&built).iter().all(|(_, clip, _)| clip.is_some_and(|c| **c == made.outline)));
        // Without clipping, nothing is clipped, and the sheet is still drawn.
        let unclipped = map.with_settings(MapSettings { clip_to_paper: false, ..map.settings().clone() }).unwrap();
        let built = build_on(&unclipped, &InOrder);
        assert!(groups(&built).iter().all(|(_, clip, _)| clip.is_none()));
        assert_eq!(*drawn_sheet(&built).0, made.outline);
    }
}

/// D105: the look's paper fill is the base colour and the age tint darkens it, channel by channel,
/// as the sheet ages; a fresh sheet keeps the look's colour. A look without one gets `paper`'s own
/// colour, reported.
#[test]
fn the_looks_paper_fill_is_the_base_and_age_darkens_it() {
    let (fresh, _) = map_on(sheet(PaperParams::default()));
    assert_eq!(drawn_sheet(&build_on(&fresh, &InOrder)).1, PAPER_FILL, "a fresh sheet keeps the look's colour");
    let mut last = PAPER_FILL;
    for k in 1..=10 {
        let age = f64::from(k) / 10.0;
        let (map, _) = map_on(sheet(PaperParams { age, tint: 0.1, ..PaperParams::default() }));
        let now = drawn_sheet(&build_on(&map, &InOrder)).1;
        assert!((0..3).all(|i| now.0[i] <= last.0[i]), "age {age}: {now:?} is lighter than {last:?} somewhere");
        last = now;
    }
    assert!((0..3).all(|i| last.0[i] < PAPER_FILL.0[i]), "an old sheet is darker than the look's paper: {last:?}");
    // No paper fill in the look: `paper`'s own colour, and the look's gap is reported.
    let bare = look("id = \"bare\"\nname = \"Bare\"\nmode = \"world\"\n[styles.\"world.land\"]\nfill = \"#112233\"\n");
    let paper = sheet(aged());
    let made = fantasymapcraft_paper::sheet(&paper, extent(), &Limits::default(), &InOrder).unwrap();
    let (map, _) = map_on(paper);
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let view = View { id: ViewId(1), map: &map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &InOrder };
    let built = build_display_list(view, &bare, Lod::FULL, extent(), &Partition::none(), &mut work).unwrap();
    assert_eq!(drawn_sheet(&built).1, made.colour);
    assert!(built.notices.contains(&Notice::MissingRole { layer: CoreKind::WorldPaper, role: Role::Fill }));
}

#[test]
fn changing_the_paper_rederives_only_the_sheet_and_its_clip() {
    let (fresh, _) = map_on(sheet(PaperParams::default()));
    let old = fresh.with_paper(Some(sheet(aged()))).unwrap();
    let (a, b) = (build_on(&fresh, &InOrder), build_on(&old, &InOrder));
    let (ga, gb) = (groups(&a), groups(&b));
    assert_eq!(ga.len(), gb.len());
    for ((la, ca, ia), (lb, cb, ib)) in ga.iter().zip(&gb) {
        assert_eq!(la, lb);
        assert_ne!(ca, cb, "the clip follows the new sheet in {la:?}");
        if *la == CoreKind::WorldPaper {
            assert_ne!(ia, ib, "the sheet is made again");
        } else {
            // The tint and the edge stay in the paper layer: every other layer draws the same.
            assert_eq!(ia, ib, "{la:?} is drawn the same on any paper");
        }
    }
    assert_ne!(drawn_sheet(&a).1, drawn_sheet(&b).1, "the age tint changed");
    // The cached list is a new one: its key names the paper's parameters, not only that it has one.
    let pack = super::pack();
    let look = ItemId::new("plain").unwrap();
    let partition = Partition::none();
    let key = |map: &Map| {
        let input = ListInput {
            view: View { id: ViewId(1), map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &InOrder },
            pack: &pack,
            look: &look,
            lod: Lod::FULL,
            region: extent(),
            partition: &partition,
        };
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        CacheKey::new(&DisplayListDerivation::SPEC, DisplayListDerivation::stamps(&input, &mut work).unwrap()).unwrap()
    };
    assert_ne!(key(&fresh), key(&old));
    assert_eq!(key(&fresh), key(&fresh));
}

#[test]
fn parameters_not_drawn_yet_are_reported() {
    let reported = |paper: PaperSheet| -> Vec<Notice> {
        let (map, _) = map_on(paper);
        build_on(&map, &InOrder).notices.into_iter().filter(|n| matches!(n, Notice::PaperNotDrawn { .. })).collect()
    };
    assert_eq!(reported(sheet(aged())), [], "everything an aged, ragged sheet asks for is drawn");
    let roll = RollSurface {
        turns: 1.0,
        looseness: 0.5,
        taper: 0.0,
        skew: 0.0,
        waviness: 0.2,
        edges: RollEdges { top: true, bottom: false, left: false, right: false },
        corner_curl: 0.1,
        end_flare: [0.1, 0.1],
        seed: Seed(3),
        whole_map: false,
    };
    let one_each: [(PaperSheet, NotDrawn); 6] = [
        // Recipe 1 draws no stains, foxing, burn, folds or grain; later recipes do (`the_paper_marks_…`).
        (PaperSheet { recipe_version: 1, ..sheet(PaperParams { stains: 0.3, ..aged() }) }, NotDrawn::Stains),
        (PaperSheet { recipe_version: 1, ..sheet(PaperParams { foxing: 0.3, ..aged() }) }, NotDrawn::Foxing),
        (PaperSheet { recipe_version: 1, ..sheet(PaperParams { folds: Folds { cols: 2, rows: 0 }, ..aged() }) }, NotDrawn::Folds),
        (PaperSheet { recipe_version: 1, ..sheet(PaperParams { burn: 0.3, ..aged() }) }, NotDrawn::Burn),
        (PaperSheet { recipe_version: 1, ..sheet(PaperParams { grain: 0.3, ..aged() }) }, NotDrawn::Grain),
        (PaperSheet { surface: Some(roll), ..sheet(aged()) }, NotDrawn::Roll),
    ];
    for (paper, what) in one_each {
        // Every parameter `paper` does not draw reaches the list's notices, in `paper`'s words.
        let made = fantasymapcraft_paper::sheet(&paper, extent(), &Limits::default(), &InOrder).unwrap();
        assert_eq!(made.not_drawn, [what]);
        assert_eq!(reported(paper), [Notice::PaperNotDrawn { what }]);
    }
}

/// D330: the sheet of a map that lies whole beside its rolls reaches past the page there and is one sheet in whatever part it is asked
/// for; the map itself ends at its page. Where a map is as large as one may be there is no room: its sheet is flat, so that nothing of it is
/// covered, and that is said, once.
#[test]
fn a_whole_map_ends_at_its_page_and_its_sheet_goes_on() {
    let roll = RollSurface {
        turns: 1.0,
        looseness: 0.5,
        taper: 0.0,
        skew: 0.0,
        waviness: 0.2,
        edges: RollEdges { top: true, bottom: true, left: false, right: false },
        corner_curl: 0.0,
        end_flare: [0.1, 0.1],
        seed: Seed(3),
        whole_map: true,
    };
    let paper = PaperSheet { surface: Some(roll), ..sheet(aged()) };
    let (map, _) = map_on(paper.clone());
    let page = map.meta().extent;
    let beyond = fantasymapcraft_derive::rolled::beyond(&map).unwrap();
    let built = build_on(&map, &InOrder);
    let (region, _) = drawn_sheet(&built);
    let bounds = region.bounds().unwrap();
    let holds = |r: GridRect, of: GridRect| r.min().x <= of.min().x && r.min().y <= of.min().y && r.max().x >= of.max().x && r.max().y >= of.max().y;
    assert!(bounds.min().y < page.min().y && bounds.max().y > page.max().y, "{bounds:?} past {page:?}");
    assert!(holds(beyond.sheet, bounds) && bounds.min().x >= page.min().x && bounds.max().x <= page.max().x);
    for (layer, clip, _) in groups(&built).into_iter().filter(|(l, ..)| *l != CoreKind::WorldPaper) {
        let clip = clip.unwrap().bounds().unwrap();
        assert!(holds(page, clip), "{layer:?} is cut to the page: {clip:?}");
    }
    let mut bk = Bookkeeping::default();
    let most = Limits::default().max_extent_quanta();
    let corner = |v: i64| fantasymapcraft_geom::GridPoint::new(v, v);
    let meta = MapMeta { extent: GridRect::new(corner(-most), corner(most)), ..map.meta().clone() };
    let largest = Map::new(meta, &mut bk).unwrap().with_paper(Some(paper)).unwrap();
    assert!(fantasymapcraft_derive::rolled::beyond(&largest).is_none());
    let said = build_on(&largest, &InOrder).notices;
    assert!(said.contains(&Notice::NoRoomForRolls) && !said.contains(&Notice::PaperNotDrawn { what: NotDrawn::Roll }), "{said:?}");
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::new(1 << 32).unwrap(), &cancel, &NoProgress);
    let rolled = |map: &Map, work: &mut Work| fantasymapcraft_derive::rolled_paper(map, &InOrder, work).unwrap().is_some();
    assert!(rolled(&map, &mut work) && !rolled(&largest, &mut work), "it is not wound up over the map");
    assert!(!built.notices.contains(&Notice::NoRoomForRolls));
}

#[test]
fn a_refused_sheet_is_the_flat_page_and_is_reported() {
    let page = MultiPolygon::from_loops(
        &[vec![
            extent().min(),
            fantasymapcraft_geom::GridPoint::new(extent().max().x, extent().min().y),
            extent().max(),
            fantasymapcraft_geom::GridPoint::new(extent().min().x, extent().max().y),
        ]],
        &Limits::default(),
        &Default::default(),
    )
    .unwrap();
    // A recipe this version cannot draw.
    let (map, _) = map_on(PaperSheet { recipe_version: fantasymapcraft_paper::RECIPE.version + 1, ..sheet(aged()) });
    let built = build_on(&map, &InOrder);
    assert!(built.notices.iter().any(|n| matches!(n, Notice::FlatPaper { .. })), "{:?}", built.notices);
    let (region, colour) = drawn_sheet(&built);
    assert_eq!(*region, page, "the flat page is drawn, never nothing");
    assert_eq!(colour, PAPER_FILL, "in the look's paper fill");
    assert!(groups(&built).iter().all(|(_, clip, _)| clip.is_some_and(|c| **c == page)), "and clips the map");
    // The look gives no paper fill: the fallback, reported.
    let sparse = look("id = \"sparse\"\nname = \"Sparse\"\nmode = \"world\"\n[styles.\"world.land\"]\nfill = \"#112233\"\n");
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let view = View { id: ViewId(1), map: &map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &InOrder };
    let built = build_display_list(view, &sparse, Lod::FULL, extent(), &Partition::none(), &mut work).unwrap();
    assert!(built.notices.contains(&Notice::MissingRole { layer: CoreKind::WorldPaper, role: Role::Fill }));
    assert_eq!(drawn_sheet(&built).1, Notice::fallback(CoreKind::WorldPaper));
    // A page smaller than paper is made for: flat too, reported, never a panic.
    let mut bk = Bookkeeping::default();
    let mut meta = new_map(&mut bk).meta().clone();
    meta.extent = fantasymapcraft_geom::GridRect::new(fantasymapcraft_geom::GridPoint::new(0, 0), fantasymapcraft_geom::GridPoint::new(8 << 10, 64 << 10));
    let tiny = Map::new(meta, &mut bk).unwrap().with_paper(Some(sheet(aged()))).unwrap();
    let built = build_on(&tiny, &InOrder);
    assert!(built.notices.iter().any(|n| matches!(n, Notice::FlatPaper { .. })), "{:?}", built.notices);
}

/// One worker, counting the work it is given: a paper sheet made walks its edge on it.
#[derive(Default)]
struct Counting(AtomicUsize);

impl Parallel for Counting {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        self.0.fetch_add(1, Ordering::Relaxed);
        (0..n).for_each(job);
    }
}

/// #784: builds given one `Sheets` make a sheet once and find it after, a tile of the page as the
/// whole page, and draw what a build that makes its own draws; another paper is made, not found.
#[test]
fn builds_given_sheets_make_the_paper_once_and_draw_the_same_list() {
    let (map, _) = map_on(sheet(PaperParams { stains: 0.5, foxing: 0.4, grain: 0.4, ..aged() }));
    let given = GivenCoasts::new().with_sheets(Arc::new(Sheets::default()));
    let workers = Counting::default();
    let made = || workers.0.load(Ordering::Relaxed);
    let build = |map: &Map, region| {
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let view = View { id: ViewId(1), map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &workers };
        build_display_list_given(view, &look(PAPER_ONLY_LOOK), &given, Lod::FULL, region, &Partition::none(), &mut work).unwrap()
    };
    let first = build(&map, extent());
    let once = made();
    assert!(once > 0, "the first build makes the sheet");
    let page = extent();
    let corner = fantasymapcraft_geom::GridRect::new(
        page.min(),
        fantasymapcraft_geom::GridPoint::new((page.min().x + page.max().x) / 2, (page.min().y + page.max().y) / 2),
    );
    let tile = build(&map, corner);
    assert_eq!(build(&map, extent()), first, "found, the sheet draws the same list");
    assert_eq!(made(), once, "a tile and the page again find the sheet made");
    assert_eq!(first.list, build_with(&map, &look(PAPER_ONLY_LOOK), extent(), &InOrder).list, "as a build that makes its own draws");
    assert_eq!(tile.list, build_with(&map, &look(PAPER_ONLY_LOOK), corner, &InOrder).list, "a tile too");
    let (other, _) = map_on(sheet(PaperParams { stains: 0.2, ..aged() }));
    let _ = build(&other, extent());
    assert!(made() > once, "another paper is made, not found");
}

#[test]
fn one_worker_and_many_give_the_same_list() {
    let (map, _) = map_on(sheet(aged()));
    let one = build_on(&map, &InOrder);
    assert_eq!(build_on(&map, &Reversed), one);
    for _ in 0..4 {
        assert_eq!(build_on(&map, &Threads(4)), one);
    }
}

/// D166: on a World map whose look gives `world.water` a fill, `WorldPaper` draws the sea over the
/// sheet's outline (or the page when there is no paper) in that unaged fill — matching rivers and
/// water-layer regions even on aged paper. An opaque water fill replaces the sheet fill (keeping
/// `MissingRole` reporting); a translucent one draws after the sheet. Hiding Paper removes the sea;
/// an off-page region draws nothing; a look without a water fill and a City map draw only the sheet.
#[test]
fn world_sea_uses_unaged_water_fill_and_hides_with_paper() {
    use fantasymapcraft_derive::PathStyle;
    use fantasymapcraft_doc::{LineEnd, LineSide};
    use fantasymapcraft_geom::{GridPoint, GridRect};

    use super::lines::{groups_of, paths, preset, river};

    let world_look = look(super::lines::LOOK);
    let water_fill = world_look.styles.get(&fantasymapcraft_pack::StyleKey::new("world.water").unwrap()).and_then(|s| s.fill).unwrap();
    // A sheet with no marks (the mottle, recipe 7, follows the age), so the paper group is the sea.
    let paper = PaperSheet { recipe_version: fantasymapcraft_paper::MOTTLE_FROM - 1, ..sheet(aged()) };
    let made = fantasymapcraft_paper::sheet(&paper, extent(), &Limits::default(), &InOrder).unwrap();
    let (map, mut bk) = map_on(paper.clone());
    let (map, river_id) = add(
        &map,
        CoreKind::WorldWater,
        river(
            vec![GridPoint::new(-2048, 0), GridPoint::new(0, 0), GridPoint::new(2048, 0)],
            preset(0.0, 2.0),
            1,
            LineSide::First,
            [LineEnd::Free, LineEnd::Free],
        ),
        &mut bk,
    );

    let built = build_with(&map, &world_look, extent(), &InOrder);
    let (_, _, paper_items) = groups(&built).into_iter().find(|(l, ..)| *l == CoreKind::WorldPaper).expect("a paper group");
    assert_eq!(paper_items.len(), 1, "opaque water fill replaces the sheet fill in WorldPaper");
    let (sea_geom, sea_colour) = match &paper_items[0] {
        Item::Path { geom, paint: Paint::Solid(c), .. } => (Arc::clone(geom), *c),
        other => panic!("sea path expected, not {other:?}"),
    };
    assert_eq!(*sea_geom, made.outline, "sea covers the sheet's trimmed outline");
    assert_eq!(sea_colour, water_fill, "sea uses the unaged world.water fill");
    assert_ne!(sea_colour, fantasymapcraft_paper::aged_colour(water_fill, made.drawn.tint), "sea is not aged by the paper's tint");

    // River fill on aged paper equals the sea fill.
    let river_groups = groups_of(&built, river_id);
    assert_eq!(river_groups.len(), 1, "river is drawn over the land");
    let river_fill = paths(river_groups[0].0)
        .into_iter()
        .find_map(|(_, style, paint)| match (style, paint) {
            (PathStyle::Fill, Paint::Solid(c)) => Some(c),
            _ => None,
        })
        .expect("river body fill");
    assert_eq!(river_fill, sea_colour, "river fill equals the sea fill when the paper is aged");

    // Missing `world.paper` fill is still reported even when an opaque water fill replaces the sheet.
    let no_paper_role = look(
        "id = \"nopr\"\nname = \"NoPaperRole\"\nmode = \"world\"\n[styles.\"world.land\"]\nfill = \"#d8c49a\"\n[styles.\"world.water\"]\nfill = \"#9fb8b0\"\nink = \"#3d6470\"\n",
    );
    let nopr_built = build_with(&map, &no_paper_role, extent(), &InOrder);
    assert!(nopr_built.notices.contains(&Notice::MissingRole { layer: CoreKind::WorldPaper, role: Role::Fill }));
    let (_, _, nopr_items) = groups(&nopr_built).into_iter().find(|(l, ..)| *l == CoreKind::WorldPaper).expect("a paper group");
    assert_eq!(nopr_items.len(), 1, "opaque sea still emits one item");

    // A translucent `world.water` fill draws after the aged sheet so the paper shows through.
    let translucent = look(
        "id = \"sheer\"\nname = \"Sheer\"\nmode = \"world\"\n[styles.\"world.paper\"]\nfill = \"#f0e6d0\"\n[styles.\"world.land\"]\nfill = \"#d8c49a\"\n[styles.\"world.water\"]\nfill = \"#9fb8b080\"\nink = \"#3d6470\"\n",
    );
    let sheer_fill = translucent.styles.get(&fantasymapcraft_pack::StyleKey::new("world.water").unwrap()).and_then(|s| s.fill).unwrap();
    let sheer_built = build_with(&map, &translucent, extent(), &InOrder);
    let (_, _, sheer_items) = groups(&sheer_built).into_iter().find(|(l, ..)| *l == CoreKind::WorldPaper).expect("a paper group");
    assert_eq!(sheer_items.len(), 2, "translucent sea draws after the sheet");
    match (&sheer_items[0], &sheer_items[1]) {
        (Item::Path { geom: g0, paint: Paint::Solid(c0), .. }, Item::Path { geom: g1, paint: Paint::Solid(c1), .. }) => {
            assert_eq!(**g0, made.outline);
            assert_eq!(**g1, made.outline);
            assert_eq!(*c0, fantasymapcraft_paper::aged_colour(PAPER_FILL, made.drawn.tint), "sheet first, aged");
            assert_eq!(*c1, sheer_fill, "translucent sea second, unaged");
        }
        other => panic!("expected sheet then sea, not {other:?}"),
    }

    // Flat fallback sheet (`sheet.aged == None`): sea covers the flat page in unaged water fill.
    let page = MultiPolygon::from_loops(
        &[vec![extent().min(), GridPoint::new(extent().max().x, extent().min().y), extent().max(), GridPoint::new(extent().min().x, extent().max().y)]],
        &Limits::default(),
        &Default::default(),
    )
    .unwrap();
    let refused = map.with_paper(Some(PaperSheet { recipe_version: fantasymapcraft_paper::RECIPE.version + 1, ..paper.clone() })).unwrap();
    let flat_built = build_with(&refused, &world_look, extent(), &InOrder);
    assert!(flat_built.notices.iter().any(|n| matches!(n, Notice::FlatPaper { .. })));
    let (_, _, flat_items) = groups(&flat_built).into_iter().find(|(l, ..)| *l == CoreKind::WorldPaper).expect("flat paper group");
    assert_eq!(flat_items.len(), 1, "opaque sea replaces the flat sheet fill too");
    match &flat_items[0] {
        Item::Path { geom, paint: Paint::Solid(c), .. } => {
            assert_eq!(**geom, page, "flat fallback sea covers the page");
            assert_eq!(*c, water_fill, "flat fallback sea uses unaged water fill");
        }
        other => panic!("sea path expected, not {other:?}"),
    }

    // Hiding Paper removes the sea.
    let hidden = map.with_visible(LayerTarget::Core(CoreKind::WorldPaper), false).unwrap();
    assert!(!groups(&build_with(&hidden, &world_look, extent(), &InOrder)).iter().any(|(l, ..)| *l == CoreKind::WorldPaper), "hiding Paper removes the sea");

    // A look without `world.water` fill draws only the aged sheet and reports no missing water role.
    let land_only = map.with_visible(LayerTarget::Core(CoreKind::WorldWater), false).unwrap();
    let dry_built = build_with(&land_only, &look(PAPER_ONLY_LOOK), extent(), &InOrder);
    let (_, _, dry_items) = groups(&dry_built).into_iter().find(|(l, ..)| *l == CoreKind::WorldPaper).expect("a paper group");
    assert_eq!(dry_items.len(), 1, "without a water fill, only the sheet is drawn");
    assert!(!dry_built.notices.contains(&Notice::MissingRole { layer: CoreKind::WorldWater, role: Role::Fill }));

    // A World map with no paper still draws the sea over the map's page in the unaged water fill,
    // and draws nothing when the view region misses the page.
    let no_paper = map.with_paper(None).unwrap();
    let no_paper_built = build_with(&no_paper, &world_look, extent(), &InOrder);
    let (_, _, np_items) = groups(&no_paper_built).into_iter().find(|(l, ..)| *l == CoreKind::WorldPaper).expect("sea in WorldPaper without paper");
    assert_eq!(np_items.len(), 1, "only the sea item when there is no paper");
    match &np_items[0] {
        Item::Path { geom, paint: Paint::Solid(c), .. } => {
            assert_eq!(**geom, page, "sea without paper covers the map's page");
            assert_eq!(*c, water_fill, "sea without paper uses the unaged water fill");
        }
        other => panic!("sea path expected, not {other:?}"),
    }
    let off_page =
        GridRect::new(GridPoint::new(extent().max().x + 1024, extent().max().y + 1024), GridPoint::new(extent().max().x + 2048, extent().max().y + 2048));
    let off_built = build_with(&no_paper, &world_look, off_page, &InOrder);
    assert!(!groups(&off_built).iter().any(|(l, ..)| *l == CoreKind::WorldPaper), "a no-paper view off the page draws no sea");

    // A City map with paper and a city.water fill draws only the aged sheet (no sea item).
    let mut bk = Bookkeeping::default();
    let city_meta = MapMeta { kind: MapKind::City, ..new_map(&mut bk).meta().clone() };
    let city = Map::new(city_meta, &mut bk).unwrap().with_paper(Some(paper)).unwrap();
    let city_look =
        look("id = \"city\"\nname = \"City\"\nmode = \"city\"\n[styles.\"city.paper\"]\nfill = \"#efe8da\"\n[styles.\"city.water\"]\nfill = \"#a3bcc4\"\n");
    let city_water = city_look.styles.get(&fantasymapcraft_pack::StyleKey::new("city.water").unwrap()).and_then(|s| s.fill).unwrap();
    let city_built = build_with(&city, &city_look, extent(), &InOrder);
    let (_, _, city_items) = groups(&city_built).into_iter().find(|(l, ..)| *l == CoreKind::CityPaper).expect("a city paper group");
    assert_eq!(city_items.len(), 1, "City draws only the sheet, never a sea fill");
    match &city_items[0] {
        Item::Path { paint: Paint::Solid(c), .. } => assert_ne!(*c, city_water, "City paper is not replaced by city.water"),
        other => panic!("sheet path expected, not {other:?}"),
    }

    // With no paper it stands on the look's paper colour, so its thin grass is not see-through.
    let city_built = build_with(&city.with_paper(None).unwrap(), &city_look, extent(), &InOrder);
    let (_, _, city_items) = groups(&city_built).into_iter().find(|(l, ..)| *l == CoreKind::CityPaper).expect("a town without paper has a ground");
    let paper_fill = city_look.styles.get(&fantasymapcraft_pack::StyleKey::new("city.paper").unwrap()).and_then(|s| s.fill).unwrap();
    assert!(
        matches!(city_items, [Item::Path { geom, paint: Paint::Solid(c), .. }] if **geom == page && *c == paper_fill),
        "the page in the look's paper colour: {city_items:?}"
    );
}

/// The paper's seed grains dry marks' ink (D22): a marks map built with brushes under two
/// paper seeds draws different dry ink, while its other (land) groups and a flat list's groups
/// stay the same.
#[test]
fn dry_ink_follows_the_paper_seed_and_flat_groups_do_not() {
    use fantasymapcraft_base::ObjectId;
    use fantasymapcraft_derive::PathStyle;

    use super::lines::{groups_of, paths};
    use super::painted;

    let pack = painted::pack();
    let (base, land, marks) = painted::world(&pack, "dry");
    let seeded = |seed: u64| -> Map { base.with_paper(Some(PaperSheet { seed: Seed(seed), ..sheet(aged()) })).unwrap() };
    let drawn = |built: &Built, id: ObjectId| -> Vec<Vec<(Arc<MultiPolygon>, PathStyle, Paint)>> {
        groups_of(built, id).into_iter().map(|(g, _)| paths(g).into_iter().map(|(geom, s, p)| (Arc::clone(geom), s, p)).collect()).collect()
    };
    let (a_map, b_map) = (seeded(5), seeded(6));
    let (a, b) = (painted::painted(&a_map, &pack, &Partition::none()), painted::painted(&b_map, &pack, &Partition::none()));
    assert!(!drawn(&a, marks).is_empty(), "the marks are not drawn");
    assert_ne!(drawn(&a, marks), drawn(&b, marks), "dry ink does not follow the paper seed");
    assert_eq!(drawn(&a, land), drawn(&b, land), "the land groups follow the paper seed");
    // In a flat list (no brushes, no marks) every group but the paper sheet's is the same.
    let (fa, fb) = (build_on(&a_map, &InOrder), build_on(&b_map, &InOrder));
    let flat = |built: &Built| -> Vec<(CoreKind, Vec<Item>)> {
        groups(built).into_iter().filter(|(l, ..)| *l != CoreKind::WorldPaper).map(|(l, _, items)| (l, items.to_vec())).collect()
    };
    assert!(!flat(&fa).is_empty(), "a flat list draws nothing but paper");
    assert_eq!(flat(&fa), flat(&fb), "flat groups follow the paper seed");
}

/// The steps a build of `map` spends, with room for all of them.
fn spent_on(map: &Map) -> u64 {
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let view = View { id: ViewId(1), map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &InOrder };
    build_display_list(view, &look(PAPER_ONLY_LOOK), Lod::FULL, extent(), &Partition::none(), &mut work).unwrap();
    work.spent()
}

#[test]
fn the_work_of_a_stained_sheet_is_charged_before_it_is_done() {
    // `paper` builds recipe 2's stains, recipe 3's foxing, recipe 4's char, recipe 5's folds and
    // recipe 6's grain, so their work is in the budget: a stained, foxed, burnt, folded or grained sheet spends more than the same sheet clean,
    // and a budget that fits only the clean sheet refuses it rather than doing it uncharged.
    let (plain, _) = map_on(sheet(aged()));
    let plain_spent = spent_on(&plain);
    for marked in [
        PaperParams { stains: 0.6, ..aged() },
        PaperParams { foxing: 0.6, ..aged() },
        PaperParams { burn: 0.6, ..aged() },
        PaperParams { folds: Folds { cols: 2, rows: 1 }, ..aged() },
        PaperParams { grain: 0.6, ..aged() },
    ] {
        let (map, _) = map_on(sheet(marked.clone()));
        let spent = spent_on(&map);
        assert!(spent > plain_spent, "{spent} steps for {marked:?}, {plain_spent} without");
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::new(plain_spent).unwrap(), &cancel, &NoProgress);
        let view = View { id: ViewId(1), map: &map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &InOrder };
        let built = build_display_list(view, &look(PAPER_ONLY_LOOK), Lod::FULL, extent(), &Partition::none(), &mut work);
        assert!(matches!(built, Err(fantasymapcraft_derive::DeriveError::OverBudget { .. })));
    }
}

/// The marks groups inside the paper layer's own group (the first paper group), by clip and items.
fn nested_marks(built: &Built) -> Vec<(Option<Arc<MultiPolygon>>, Vec<Item>)> {
    groups(built)
        .into_iter()
        .find(|(layer, ..)| layer.is_paper())
        .into_iter()
        .flat_map(|(_, _, items)| items.iter())
        .filter_map(|item| match item {
            Item::Group { clip, items, .. } => Some((clip.and_then(|c| built.list.defs().clip(c)).cloned(), items.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn the_paper_marks_are_drawn_above_the_paper_or_over_everything() {
    // D240: the stains, foxing and char are one group, clipped to the sheet and not reported as
    // missing: by default inside the paper layer, above its sheet; over everything, a group of the
    // paper layer after every other; hidden, nowhere; and with the paper layer hidden, nowhere.
    let (map, _) = map_on(sheet(PaperParams { stains: 0.8, foxing: 0.6, burn: 0.6, ..aged() }));
    let with = |over_all, visible| {
        map.with_settings(MapSettings { paper_marks: Some(fantasymapcraft_doc::PaperMarks { over_all, visible }), ..map.settings().clone() }).unwrap()
    };
    let above = build_on(&map, &InOrder);
    assert!(above.notices.iter().all(|n| !matches!(n, Notice::PaperNotDrawn { .. })), "{:?}", above.notices);
    let [(clip, marks)] = nested_marks(&above).try_into().expect("one marks group in the paper layer");
    assert_eq!(clip, Some(drawn_sheet(&above).0), "clipped to the sheet");
    assert!(!marks.is_empty());
    // The paper layer's first item is still the sheet: the marks lie above it.
    let paper_items = groups(&above).into_iter().find(|(l, ..)| l.is_paper()).unwrap().2;
    assert!(matches!(paper_items.first(), Some(Item::Path { .. })) && matches!(paper_items.last(), Some(Item::Group { .. })));

    let over = build_on(&with(true, true), &InOrder);
    assert!(nested_marks(&over).is_empty(), "not in the paper layer as well");
    let (gs_above, gs_over) = (groups(&above), groups(&over));
    assert_eq!(gs_over.len(), gs_above.len() + 1);
    let (layer, _, top_items) = *gs_over.last().unwrap();
    let [Item::Group { clip: inner, items: top_marks, .. }] = top_items else { panic!("one marks group last of all") };
    assert!(layer.is_paper() && inner.and_then(|c| over.list.defs().clip(c)) == clip.as_ref() && *top_marks == marks, "the same marks, last of all");
    // A core group's own clip is only ever the map's clip to paper: with it off, none is clipped,
    // the marks' group included (the canvas masks the land by it).
    let unclipped = with(true, true).with_settings(MapSettings { clip_to_paper: false, ..with(true, true).settings().clone() }).unwrap();
    let built = build_on(&unclipped, &InOrder);
    assert!(groups(&built).iter().all(|(_, clip, _)| clip.is_none()), "no core group is clipped");
    assert_eq!(groups(&built).last().map(|g| g.0), Some(CoreKind::WorldPaper), "the marks are still last");

    for over_all in [false, true] {
        let hidden = build_on(&with(over_all, false), &InOrder);
        assert!(nested_marks(&hidden).is_empty() && groups(&hidden).len() == gs_above.len(), "hidden marks are drawn nowhere");
    }
    let paper_hidden = with(true, true).with_visible(LayerTarget::Core(CoreKind::WorldPaper), false).unwrap();
    assert!(groups(&build_on(&paper_hidden, &InOrder)).iter().all(|(l, ..)| !l.is_paper()), "hiding the paper hides its marks");
    // A cached list is not reused across a change of place or visibility.
    let (pack, look, partition) = (super::pack(), ItemId::new("plain").unwrap(), Partition::none());
    let key = |map: &Map| {
        let view = View { id: ViewId(1), map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &InOrder };
        let input = ListInput { view, pack: &pack, look: &look, lod: Lod::FULL, region: extent(), partition: &partition };
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        CacheKey::new(&DisplayListDerivation::SPEC, DisplayListDerivation::stamps(&input, &mut work).unwrap()).unwrap()
    };
    let keys = std::collections::BTreeSet::from([key(&map), key(&with(true, true)), key(&with(false, false)), key(&with(true, false))]);
    assert_eq!(keys.len(), 4, "each place and visibility is a list of its own");
}

/// The hit index keeps its list: the marks, which are no object's, would be most of what it holds.
#[test]
fn a_list_made_for_picking_holds_the_sheet_and_its_clip_but_not_its_marks() {
    let (map, _) = map_on(sheet(PaperParams { grain: 0.6, stains: 0.8, ..aged() }));
    for over_all in [false, true] {
        let with = |visible| {
            let settings = MapSettings { paper_marks: Some(fantasymapcraft_doc::PaperMarks { over_all, visible }), ..map.settings().clone() };
            map.with_settings(settings).unwrap()
        };
        let drawn = build_on(&with(true), &InOrder);
        let (cancel, marked) = (CancelToken::new(), with(true));
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let view = View { id: ViewId(1), map: &marked, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &InOrder };
        let leave = LeaveOut::PICKING;
        let picking = build_display_list_leaving_out(view, &look(PAPER_ONLY_LOOK), leave, Lod::FULL, extent(), &Partition::none(), &mut work).unwrap();
        assert_eq!(picking, build_on(&with(false), &InOrder), "the list of the map with its marks hidden");
        assert!(picking.list.retained_bytes() < drawn.list.retained_bytes(), "and smaller than the one drawn");
        assert_eq!(drawn_sheet(&picking).0, drawn_sheet(&drawn).0, "on the same sheet");
        let mut all = Work::new(Budget::default(), &cancel, &NoProgress);
        build_display_list(view, &look(PAPER_ONLY_LOOK), Lod::FULL, extent(), &Partition::none(), &mut all).unwrap();
        assert!(work.spent() < all.spent() / 4, "the marks are not made: {} of {} steps", work.spent(), all.spent());
    }
}

#[test]
fn the_grain_is_patterns_over_the_sheet_beneath_the_marks() {
    let (map, _) = map_on(sheet(PaperParams { grain: 0.6, stains: 0.5, ..aged() }));
    let built = build_on(&map, &InOrder);
    let [(_, items)] = <[_; 1]>::try_from(nested_marks(&built)).unwrap();
    let region = fantasymapcraft_paper::sheet(map.paper().unwrap(), map.meta().extent, &Limits::default(), &InOrder).unwrap().outline;
    // Each grain tile and fibre tile (recipe 9) is a pattern filling the sheet, before any solid mark.
    let mut tiles = Vec::new();
    for item in &items {
        match item {
            Item::Path { geom, paint: Paint::Pattern(r), .. } => {
                assert!(**geom == region, "over the sheet");
                tiles.push(built.list.defs().pattern(*r).unwrap().tile());
            }
            _ => break,
        }
    }
    assert_eq!(tiles.len(), fantasymapcraft_paper::grain::TILES.len() + fantasymapcraft_paper::fibre::FIBRE_TILES.len(), "every tile");
    for (k, a) in tiles.iter().enumerate() {
        assert!(tiles[k + 1..].iter().all(|b| b != a), "tiles of different sides");
    }
    let rest = &items[tiles.len()..];
    assert!(!rest.is_empty() && rest.iter().all(|i| matches!(i, Item::Path { paint: Paint::Solid(_), .. })), "the marks after");
    // No grain, no patterns.
    let (plain, _) = map_on(sheet(PaperParams { stains: 0.5, ..aged() }));
    let built = build_on(&plain, &InOrder);
    assert!(nested_marks(&built).iter().flat_map(|(_, items)| items).all(|i| !matches!(i, Item::Path { paint: Paint::Pattern(_), .. })));
}
