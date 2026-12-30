//! A look's coast table (R5 CO1b, D187): made into `region`'s treatment parameters field by
//! field, and drawn as the region's consequence under its water line, in default lists (exports)
//! and, given, the canvas's, but not the hit index's.

use fantasymapcraft_base::{Limits, Seed};
use fantasymapcraft_brush::BrushError;
use fantasymapcraft_derive::{
    Budget, Built, CancelToken, DeriveError, Fonts, GivenCoast, GivenCoasts, GivenFor, InOrder, Item, LeaveOut, Lod, NoProgress, Notice, Partition, PathStyle,
    View, ViewId, Work, build_display_list, build_display_list_given, build_display_list_leaving_out, coast_lands, coast_treatment,
};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, LayerTarget, Map, PaintedKind, Payload};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon};
use fantasymapcraft_pack::Look;
use fantasymapcraft_region::{Lod as RegionLod, Meter, TreatmentBudget, Unmetered, treat, treat_in, treat_metered};

use crate::{add, build_in, extent, look, new_map, region, square, square_ring};
use fantasymapcraft_base::ObjectId;
use std::collections::BTreeSet;

const Q: f64 = 1024.0;

/// A World look whose land has a water line and every coast part.
pub(crate) const LOOK: &str = r##"
id = "coast"
name = "Coast"
mode = "world"

[styles."world.land"]
fill = "#d8c49a"
water_line = { distance = 1.5, width = 0.15 }

[styles."world.land".coast]
smoothing = 0.5
ripples = { count = 3, first = 3.0, spacing = 2.5, growth = 1.25, fade = 0.4, pen = { width = 0.3, swell = 0.4, wobble = 0.2, breaks = 0.1 } }
shallows = { distance = 8.0, bands = 4, opacity = 0.6, colour = "#a8d3d6" }
hatching = { near = 2.5, far = 6.0, spacing = 1.0, jitter = 0.5, pen = { width = 0.25, swell = 0.3, wobble = 0.1, breaks = 0.0 } }

[styles."world.water"]
fill = "#9fb8b0"
ink = "#3d6470"
"##;

/// Each field of the table lands on the `region` parameter of its name, in quanta where it is a
/// distance: a swapped or dropped field changes one of these.
#[test]
fn a_coast_table_maps_onto_the_treatments_parameters() {
    let look = look(LOOK);
    let style = look.styles.values().find_map(|s| s.coast).unwrap();
    let t = coast_treatment(&style, Seed(3)).unwrap();
    assert_eq!((t.smoothing(), t.seed()), (style.smoothing * Q, Seed(3)));
    let (r, rs) = (t.ripples().unwrap(), style.ripples.unwrap());
    assert_eq!(r.distances(), vec![rs.first * Q, (rs.first + rs.spacing) * Q, (rs.first + rs.spacing * (1.0 + rs.growth)) * Q]);
    assert_eq!(r.fade(), rs.fade);
    let pen = |p: &fantasymapcraft_region::Pen| (p.width(), p.swell(), p.wobble(), p.breaks());
    assert_eq!(pen(r.pen()), (rs.pen.width * Q, rs.pen.swell, rs.pen.wobble * Q, rs.pen.breaks));
    let (s, ss) = (t.shallows().unwrap(), style.shallows.unwrap());
    assert_eq!((s.distance(), s.bands(), s.opacity()), (ss.distance * Q, ss.bands, ss.opacity));
    let (h, hs) = (t.hatching().unwrap(), style.hatching.unwrap());
    assert_eq!((h.near(), h.far(), h.spacing(), h.jitter()), (hs.near * Q, hs.far * Q, hs.spacing * Q, hs.jitter));
    assert_eq!(pen(h.pen()), (hs.pen.width * Q, hs.pen.swell, hs.pen.wobble * Q, hs.pen.breaks));
}

/// The treatment is the region's consequence, under its water line (which is drawn over the
/// shallows), at the bottom of the land's group; a look without the table draws none.
#[test]
fn the_treatment_is_drawn_as_the_regions_consequence_under_its_water_line() {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let content = square(&mut bk, -20 << 10, -20 << 10, 40 << 10);
    let (map, id) = add(&map, CoreKind::WorldLand, content, &mut bk);
    let consequences = |text: &str| -> Vec<Vec<PathStyle>> {
        let built = build_in(&map, &look(text), extent(), &Partition::none());
        let land = built.list.items().iter().find_map(|i| match i {
            Item::Group { layer: CoreKind::WorldLand, object: None, items, .. } => Some(items.clone()),
            _ => None,
        });
        land.unwrap_or_default()
            .iter()
            .filter_map(|i| match i {
                Item::Group { object: Some(o), consequence: true, items, .. } if *o == id => {
                    Some(items.iter().filter_map(|p| if let Item::Path { style, .. } = p { Some(*style) } else { None }).collect())
                }
                _ => None,
            })
            .collect()
    };
    let with = consequences(LOOK);
    let [treatment, line] = with.as_slice() else { panic!("the treatment's group and the water line's: {with:?}") };
    assert!(treatment.len() > 4 && treatment.iter().all(|s| *s == PathStyle::Fill), "shallows, hatching and ripples as fills: {treatment:?}");
    assert!(line.iter().all(|s| matches!(s, PathStyle::Stroke { .. })), "then the water line: {line:?}");
    let plain = LOOK.split("[styles.\"world.land\".coast]").next().unwrap().to_owned() + "[styles.\"world.water\"]\nfill = \"#9fb8b0\"\nink = \"#3d6470\"\n";
    assert_eq!(consequences(&plain).len(), 1, "without the table, only the water line");
}

/// `LOOK` with its coast table replaced by `coast` (the table's body).
fn with_coast(coast: &str) -> String {
    let head = LOOK.split("[styles.\"world.land\".coast]").next().unwrap_or_default();
    format!("{head}[styles.\"world.land\".coast]\n{coast}\n[styles.\"world.water\"]\nfill = \"#9fb8b0\"\nink = \"#3d6470\"\n")
}

/// `LOOK` without its coast table.
fn without_coast() -> String {
    let head = LOOK.split("[styles.\"world.land\".coast]").next().unwrap_or_default();
    format!("{head}[styles.\"world.water\"]\nfill = \"#9fb8b0\"\nink = \"#3d6470\"\n")
}

/// The list of `map` in `look` over `region` within `steps`, and the steps it spent.
fn build_within(map: &Map, look: &Look, region: GridRect, steps: u64) -> (Result<Built, DeriveError>, u64) {
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::new(steps).unwrap(), &cancel, &NoProgress);
    let built = build_display_list(
        View { id: ViewId(1), map, packs: &[], fonts: Fonts::none(), workers: &InOrder },
        look,
        Lod::FULL,
        region,
        &Partition::none(),
        &mut work,
    );
    (built, work.spent())
}

/// The land of a map with one square island, `side` map units across, centred on `at` (map units).
fn island(at: i64, side: i64) -> (Map, MultiPolygon) {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let ring = square_ring((at << 10) - (side << 10) / 2, (at << 10) - (side << 10) / 2, side << 10);
    let land = MultiPolygon::new([Polygon::new(ring.clone(), [])]);
    let (map, _) = add(&map, CoreKind::WorldLand, region(&mut bk, land.clone()), &mut bk);
    (map, land)
}

/// Codex's review of #499: the treatment is charged to the derivation's budget as it is worked
/// out, before what it makes, whether it is drawn in the tile or not: a tile past its reach (but
/// near enough that it is worked out) pays for its vertices too, and a budget short of what it
/// costs refuses the derivation instead of drawing it or working it out unpaid.
#[test]
fn a_coast_treatment_is_paid_from_the_derivations_budget_on_and_off_the_tile() {
    let (map, land) = island(0, 40);
    let (coast, plain) = (look(LOOK), look(&without_coast()));
    let t = coast_treatment(&coast.styles.values().find_map(|s| s.coast).unwrap(), map.meta().seed).unwrap();
    let made = treat(&land, &t, RegionLod::FULL, &Limits::default(), &TreatmentBudget::default()).unwrap().vertices;
    assert!(made > 1000, "too little drawn to tell: {made}");
    // East of the island, past its ink but within its reach (its smoothing and the snap's slack
    // on top): worked out, not drawn.
    let east = (20 << 10) + t.reach();
    let off = GridRect::new(GridPoint::new(east - 256, -1024), GridPoint::new(east, 1024));
    for area in [extent(), off] {
        let (Ok(_), without) = build_within(&map, &plain, area, Budget::default().steps()) else { panic!("the plain look builds") };
        let (Ok(built), with) = build_within(&map, &coast, area, Budget::default().steps()) else { panic!("the coast look builds") };
        assert_eq!(treatments(built.list.items()) > 0, area == extent(), "drawn on the whole map, not off the tile: {area:?}");
        assert!(with >= without + made, "the treatment's vertices are paid for in {area:?}: {with} spent, {without} without it, {made} made");
        if area == extent() {
            // Once: the land's vertices, what the treatment over the region charges a meter (its
            // read of the land and the whole coast's treatment, net of what it gives back), and its
            // items with their group, charged as the list counts them.
            let mut counted = Counted(0);
            let treated = treat_in(&land, area, &t, RegionLod::FULL, &Limits::default(), &TreatmentBudget::default(), &mut counted).unwrap();
            let items = treated.shallows.len() + treated.ripples.len() + usize::from(treated.hatching.is_some()) + 1;
            let vertices: u64 = land.rings().map(|r| r.points().len() as u64).sum();
            assert_eq!(with - without, vertices + counted.0 + items as u64, "the treatment and its items paid for once");
        }
        for short in [with - 1, without + made / 2] {
            let (built, spent) = build_within(&map, &coast, area, short);
            assert!(matches!(built, Err(DeriveError::OverBudget { .. })), "{short} steps of {with} refuse the derivation in {area:?}");
            assert!(spent <= short, "no more spent than allowed");
        }
    }
}

/// R5 CO1b part B2: a tile of a long coast pays for the treatment near it (`region::treat_in`),
/// not for the whole coast's: what the coast look costs it beyond the plain look is far below
/// what the whole coast's treatment charges, and it draws the treatment there.
#[test]
fn a_tile_pays_for_the_treatment_near_it_not_the_whole_coast() {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    // A comb over the map: 20 teeth 50 map units thick, 1880 long, one every 100, their edges
    // zigzags 3 map units deep with a vertex every 2 (rougher than the coast's smoothing keeps
    // flat), joined by a spine on the west.
    let zigzag = |y: i64, back: bool| {
        let xs: Vec<i64> = (0..940).map(|i| (-980 << 10) + i * 2048).collect();
        let order: Vec<i64> = if back { xs.into_iter().rev().collect() } else { xs };
        order.into_iter().map(move |x| GridPoint::new(x, y + ((x >> 11) % 2) * 3072)).collect::<Vec<_>>()
    };
    let mut points = vec![GridPoint::new(-1000 << 10, -1000 << 10)];
    for k in 0..20 {
        let y = (-1000 + 100 * k) << 10;
        points.extend(zigzag(y, false));
        points.extend(zigzag(y + (50 << 10), true));
    }
    points.push(GridPoint::new(-1000 << 10, 960 << 10));
    let land = MultiPolygon::from_loops(&[points], &Limits::default(), &fantasymapcraft_geom::BooleanBudget::default()).unwrap();
    let (map, _) = add(&map, CoreKind::WorldLand, region(&mut bk, land.clone()), &mut bk);
    let ripples = "smoothing = 0.5\nripples = { count = 3, first = 3.0, spacing = 2.5, growth = 1.25, fade = 0.4, pen = { width = 0.3, swell = 0.4, wobble = 0.2, breaks = 0.1 } }";
    let (coast, plain) = (look(&with_coast(ripples)), look(&without_coast()));
    let t = coast_treatment(&coast.styles.values().find_map(|s| s.coast).unwrap(), map.meta().seed).unwrap();
    let mut whole = Counted(0);
    treat_metered(&land, &t, RegionLod::FULL, &Limits::default(), &TreatmentBudget::default(), &mut whole).unwrap();
    let tile = GridRect::new(GridPoint::new(-900 << 10, -1000 << 10), GridPoint::new(-836 << 10, -936 << 10));
    let (Ok(_), without) = build_within(&map, &plain, tile, Budget::default().steps()) else { panic!("the plain look builds") };
    let (Ok(built), with) = build_within(&map, &coast, tile, Budget::default().steps()) else { panic!("the coast look builds") };
    assert!(treatments(built.list.items()) > 0, "the tile draws the treatment");
    assert!((with - without) * 4 < whole.0, "the tile paid {} for the treatment, the whole coast's costs {}", with - without, whole.0);
}

/// A comb of `count` narrow peninsulas (each `tooth_q` wide, `depth_q` deep, `pitch_q` apart) on a
/// map, for packing many ripple passes into one 32 mu cell.
fn comb(pitch_q: i64, tooth_q: i64, depth_q: i64, count: i64) -> (Map, MultiPolygon) {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let mut pts = vec![GridPoint::new(0, -20 << 10), GridPoint::new(pitch_q * count + (10 << 10), -20 << 10), GridPoint::new(pitch_q * count + (10 << 10), 0)];
    for i in (0..count).rev() {
        let x = i * pitch_q + (2 << 10);
        pts.extend([GridPoint::new(x + tooth_q, 0), GridPoint::new(x + tooth_q, depth_q), GridPoint::new(x, depth_q), GridPoint::new(x, 0)]);
    }
    pts.push(GridPoint::new(0, 0));
    let land = MultiPolygon::from_loops(&[pts], &Limits::default(), &fantasymapcraft_geom::BooleanBudget::default()).unwrap();
    let (map, _) = add(&map, CoreKind::WorldLand, region(&mut bk, land.clone()), &mut bk);
    (map, land)
}

/// The two plainer notes (Sonnet's review of #499): a treatment coarsened to stay within its
/// budget, and one refused, each say so on the land layer, and the list still builds with the
/// region and its water line.
#[test]
fn a_coarsened_or_refused_treatment_says_so_and_the_list_still_builds() {
    let pen = "pen = { width = 0.3, swell = 0.4, wobble = 0.3, breaks = 0.0 }";
    let fine = "pen = { width = 0.1, swell = 0.0, wobble = 0.0, breaks = 0.0 }";
    // Dense combs of thin peninsulas packed into one 32 mu cell: the first coarsens to fit its
    // cell's allowance, the second passes MAX_COARSENING and is refused.
    let cases = [
        (
            comb(7 << 10, 512, 28 << 10, 6),
            format!("smoothing = 0.5\nripples = {{ count = 3, first = 3.0, spacing = 3.0, growth = 1.2, fade = 0.5, {pen} }}"),
            "coarser",
        ),
        (
            comb(14 * 1024 / 10, 205, 30 << 10, 22),
            format!("smoothing = 0.0\nripples = {{ count = 1, first = 0.5, spacing = 1.0, growth = 1.0, fade = 0.0, {fine} }}"),
            "could not be drawn",
        ),
    ];
    for ((map, land), table, says) in cases {
        let look = look(&with_coast(&table));
        let t = coast_treatment(&look.styles.values().find_map(|s| s.coast).unwrap(), Seed(0)).unwrap();
        let treated = treat(&land, &t, RegionLod::FULL, &Limits::default(), &TreatmentBudget::default());
        match says {
            "coarser" => assert!(treated.is_ok_and(|t| t.coarsened > 0), "the first table is coarsened"),
            _ => assert!(matches!(treated, Err(BrushError::OverVertexBudget { .. })), "the second table is refused by its cells' budget: {treated:?}"),
        }
        let built = build_in(&map, &look, extent(), &Partition::none());
        let plainer: Vec<&String> = built
            .notices
            .iter()
            .filter_map(|n| match n {
                Notice::Simplified { layer: CoreKind::WorldLand, reason, .. } => Some(reason),
                _ => None,
            })
            .collect();
        assert!(plainer.iter().any(|r| r.contains(says)), "the land says its treatment is {says}: {:?}", built.notices);
        let groups = built.list.items().iter().filter(|i| matches!(i, Item::Group { layer: CoreKind::WorldLand, .. })).count();
        assert!(groups > 0, "the land is still drawn");
    }
}

/// How many consequence groups fill (the treatment's; the water line strokes) among `items`.
pub(crate) fn treatments(items: &[Item]) -> usize {
    items
        .iter()
        .map(|i| match i {
            Item::Group { consequence: true, items, .. } if items.iter().any(|p| matches!(p, Item::Path { style: PathStyle::Fill, .. })) => 1,
            Item::Group { items, .. } => treatments(items),
            _ => 0,
        })
        .sum()
}

/// Lists made for picking (the hit index's) leave the treatment and the water line out, and draw
/// what the look draws without either; default lists, which exports draw, keep them.
#[test]
fn picking_lists_leave_the_treatment_and_the_line_out_and_default_lists_keep_them() {
    let (map, _) = island(0, 40);
    let leaving = |text: &str, leave: LeaveOut| {
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let view = View { id: ViewId(1), map: &map, packs: &[], fonts: Fonts::none(), workers: &InOrder };
        build_display_list_leaving_out(view, &look(text), leave, Lod::FULL, extent(), &Partition::none(), &mut work).unwrap()
    };
    let (default, picking) = (leaving(LOOK, LeaveOut::NOTHING), leaving(LOOK, LeaveOut::PICKING));
    assert!(treatments(default.list.items()) > 0, "the default list draws the treatment");
    assert_eq!(default, build_in(&map, &look(LOOK), extent(), &Partition::none()), "leaving nothing out is the default list");
    assert_eq!(treatments(picking.list.items()), 0, "the picking list leaves it out");
    let line = "water_line = { distance = 1.5, width = 0.15 }\n";
    let (table, neither) = (without_coast(), without_coast().replace(line, ""));
    assert_ne!(leaving(&table, LeaveOut::NOTHING).list, leaving(&neither, LeaveOut::NOTHING).list, "the look has a line");
    assert_eq!(picking, leaving(&neither, LeaveOut::NOTHING), "and is the list of the look without its table and line");
}

/// A meter that allows everything and counts what it holds.
struct Counted(u64);

impl Meter for Counted {
    fn spend(&mut self, steps: u64) -> bool {
        self.0 += steps;
        true
    }

    fn refund(&mut self, steps: u64) {
        self.0 -= steps;
    }
}

/// Each land region of `map` given its treatment in `look`, seeded with `seed`, at `lod`, worked
/// out whole from its stored outline (what a host that keeps treatments would hand a flat build).
pub fn given_for(map: &Map, look: &Look, seed: Seed, lod: RegionLod) -> GivenCoasts {
    given_under(map, look, seed, lod, map.meta().limits)
}

/// [`given_for`], worked out under `limits`.
fn given_under(map: &Map, look: &Look, seed: Seed, lod: RegionLod, limits: Limits) -> GivenCoasts {
    let t = coast_treatment(&look.styles.values().find_map(|s| s.coast).expect("a coast table"), seed).unwrap();
    let mut given = GivenCoasts::new();
    for node in &map.layer(CoreKind::WorldLand).expect("a land layer").nodes {
        for &id in node.objects() {
            if let Some(Payload::Painted { kind: PaintedKind::Region, painted }) = map.object(id).map(|o| o.payload()) {
                given.insert(id, GivenCoast::work_out(&painted.outline, t, lod, limits, &mut Unmetered).unwrap());
            }
        }
    }
    given
}

/// The list of `map` in `look` over `region` given `given`, within `steps`, and the steps it spent.
pub fn build_given(map: &Map, look: &Look, given: &GivenCoasts, region: GridRect, steps: u64) -> (Result<Built, DeriveError>, u64) {
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::new(steps).unwrap(), &cancel, &NoProgress);
    let view = View { id: ViewId(1), map, packs: &[], fonts: Fonts::none(), workers: &InOrder };
    let built = build_display_list_given(view, look, given, Lod::FULL, region, &Partition::none(), &mut work);
    (built, work.spent())
}

/// R5 CO1b B2 step 5a-i: a treatment given for another drawing is never used, whatever it shares
/// with this one. Given for the same object id on another map whose land differs, for a table
/// drawing other ripples, for another seed, at another level of detail or under other limits, the
/// list is the one built without it, for the same work (a given treatment taken costs less).
#[test]
fn a_treatment_given_for_other_land_another_table_seed_detail_or_limits_is_not_used() {
    let (map, _) = island(0, 40);
    let (other_map, _) = island(3, 40);
    let coast = look(LOOK);
    let id = map.layer(CoreKind::WorldLand).unwrap().nodes.iter().flat_map(|n| n.objects()).copied().next().unwrap();
    assert!(other_map.object(id).is_some(), "the same id on the other map");
    let seed = map.meta().seed;
    let other_seed = Seed(seed.0.wrapping_add(1));
    let ripples = "smoothing = 0.5\nripples = { count = 2, first = 4.0, spacing = 2.0, growth = 1.0, fade = 0.2, pen = { width = 0.3, swell = 0.4, wobble = 0.2, breaks = 0.1 } }";
    let cases = [
        ("another map's land", given_for(&other_map, &coast, seed, RegionLod::FULL)),
        ("another table", given_for(&map, &look(&with_coast(ripples)), seed, RegionLod::FULL)),
        ("another seed", given_for(&map, &coast, other_seed, RegionLod::FULL)),
        ("another level of detail", given_for(&map, &coast, seed, RegionLod { mu_per_px: 4.0 })),
        ("other limits", given_under(&map, &coast, seed, RegionLod::FULL, map.meta().limits.with_max_extent_mu(4_096).unwrap())),
    ];
    let tile = GridRect::new(GridPoint::new(16 << 10, -4 << 10), GridPoint::new(24 << 10, 4 << 10));
    for area in [extent(), tile] {
        let (Ok(worked), work) = build_within(&map, &coast, area, Budget::default().steps()) else { panic!("it builds") };
        assert!(treatments(worked.list.items()) > 0, "drawn in {area:?}");
        for (name, given) in &cases {
            let (Ok(built), spent) = build_given(&map, &coast, given, area, Budget::default().steps()) else { panic!("{name}: it builds") };
            assert!(built == worked && spent == work, "{name} in {area:?}: the given treatment was used");
        }
        // And one made for this land is (the cases above would show if it were not told apart).
        let (Ok(built), spent) = build_given(&map, &coast, &given_for(&map, &coast, seed, RegionLod::FULL), area, Budget::default().steps()) else { panic!() };
        assert_eq!(built, worked, "the right one draws what working it out draws in {area:?}");
        assert!(spent < work, "the right one is taken in {area:?}: {spent} steps, {work} working it out");
    }
}

/// R5 CO1b B2 step 5a-i: a tile given its treatment does not work it out. Beyond the plain look it
/// pays only for reading the treatment's index down to the tile, cutting what lies near it and
/// the treatment's items, far less than
/// `region::treat_in` alone charges for that tile; and a budget a step short of what it spends
/// refuses it instead of drawing the treatment unpaid.
#[test]
fn a_tile_given_its_treatment_does_not_work_it_out() {
    let (map, land) = island(0, 40);
    let (coast, plain) = (look(LOOK), look(&without_coast()));
    let given = given_for(&map, &coast, map.meta().seed, RegionLod::FULL);
    let t = coast_treatment(&coast.styles.values().find_map(|s| s.coast).unwrap(), map.meta().seed).unwrap();
    let tile = GridRect::new(GridPoint::new(16 << 10, -4 << 10), GridPoint::new(24 << 10, 4 << 10));
    let mut worked_out = Counted(0);
    treat_in(&land, tile, &t, RegionLod::FULL, &Limits::default(), &TreatmentBudget::default(), &mut worked_out).unwrap();
    let (Ok(_), without) = build_within(&map, &plain, tile, Budget::default().steps()) else { panic!("the plain look builds") };
    let (Ok(worked), computing) = build_within(&map, &coast, tile, Budget::default().steps()) else { panic!("the coast look builds") };
    let (Ok(built), with) = build_given(&map, &coast, &given, tile, Budget::default().steps()) else { panic!("given, it builds") };
    assert_eq!(built, worked, "the same list");
    assert!(
        computing - without >= worked_out.0,
        "working it out pays treat_in's charge: {} beyond the plain look, treat_in {}",
        computing - without,
        worked_out.0
    );
    assert!((with - without) * 10 < worked_out.0, "given, the tile paid {} beyond the plain look; working it out charges {}", with - without, worked_out.0);
    let (short, spent) = build_given(&map, &coast, &given, tile, with - 1);
    assert!(matches!(short, Err(DeriveError::OverBudget { .. })) && spent < with, "a step short refuses the tile");
}

/// R5 CO1b B2 step 5a-ii: a list drawing only what is given (the canvas's) draws a land's
/// treatment worked out by `GivenCoast::work_out_flat` as a build working it out does; leaves out
/// a land with none (still being worked out: said by the host) as the look without its table
/// draws it; and leaves out a refused one the same way, saying why.
#[test]
fn a_list_of_only_given_treatments_draws_what_is_given_and_says_why_one_is_refused() {
    let (map, _) = island(0, 40);
    let coast = look(LOOK);
    let steps = Budget::default().steps();
    let (Ok(worked), _) = build_within(&map, &coast, extent(), steps) else { panic!("it builds") };
    let (Ok(plain), _) = build_within(&map, &look(&without_coast()), extent(), steps) else { panic!("the plain look builds") };
    let lands = coast_lands(&map, &coast);
    assert_eq!(lands.len(), 1, "the island");
    let mut given = GivenCoasts::only_given();
    let (Ok(none), _) = build_given(&map, &coast, &given, extent(), steps) else { panic!("it builds with none given") };
    assert!(none.list == plain.list && none.notices == plain.notices, "none given: the look without its table, unsaid");
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    given.insert(lands[0].id, GivenCoast::work_out_flat(&map, &lands[0], &mut work).unwrap());
    let (Ok(drawn), _) = build_given(&map, &coast, &given, extent(), steps) else { panic!("it builds given") };
    assert_eq!(drawn, worked, "given, it draws what working it out draws");
    given.refuse_in(&map, lands[0].id, "too large".to_owned());
    let (Ok(refused), _) = build_given(&map, &coast, &given, extent(), steps) else { panic!("it builds refused") };
    assert_eq!(refused.list, plain.list, "refused, it is drawn without");
    assert!(
        refused.notices.iter().any(|n| matches!(n, Notice::CoastLeftOut { layer: CoreKind::WorldLand, count: 1, reason } if reason == "too large")),
        "and says why: {:?}",
        refused.notices
    );
}

/// The land objects a list draws a treatment for (a consequence group holding fills).
fn treated(items: &[Item], into: &mut BTreeSet<ObjectId>) {
    for i in items {
        match i {
            Item::Group { object: Some(id), consequence: true, items, .. } if items.iter().any(|p| matches!(p, Item::Path { style: PathStyle::Fill, .. })) => {
                into.insert(*id);
            }
            Item::Group { items, .. } => treated(items, into),
            _ => {}
        }
    }
}

/// R5 CO1b B2 step 5a-ii (review, finding 3): `coast_lands`, the lands a host works treatments
/// out for, are exactly those a build working them out treats: across several regions in one
/// layer, a hidden layer, a layer at 0 % and one at 50 %, a layer nested in a group and a visible
/// layer in a hidden group; and none once the core layer is hidden. A land the host missed would
/// be left out of its lists unsaid.
#[test]
fn coast_lands_are_the_lands_a_build_treats() {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let node = |map: &Map, parent, name: &str, group: bool, bk: &mut Bookkeeping| map.with_new_node(CoreKind::WorldLand, parent, name, group, bk).unwrap();
    let (map, plain) = node(&map, None, "Plain", false, &mut bk);
    let (map, hidden) = node(&map, None, "Hidden", false, &mut bk);
    let (map, zero) = node(&map, None, "Zero", false, &mut bk);
    let (map, half) = node(&map, None, "Half", false, &mut bk);
    let (map, group) = node(&map, None, "Group", true, &mut bk);
    let (map, inner) = node(&map, Some(group), "Inner", false, &mut bk);
    let (map, shut) = node(&map, None, "Shut", true, &mut bk);
    let (map, under) = node(&map, Some(shut), "Under", false, &mut bk);
    let mut map = map;
    let mut x = -900;
    for layer in [plain, plain, hidden, zero, half, inner, under] {
        let (next, _) = map.with_new_object(CoreKind::WorldLand, Some(layer), square(&mut bk, x << 10, 0, 40 << 10), &mut bk).unwrap();
        map = next;
        x += 120;
    }
    let map = map
        .with_visible(LayerTarget::Node(hidden), false)
        .unwrap()
        .with_node_opacity(zero, 0)
        .unwrap()
        .with_node_opacity(half, 50)
        .unwrap()
        .with_visible(LayerTarget::Node(shut), false)
        .unwrap();
    let coast = look(LOOK);
    let found = |map: &Map| -> (BTreeSet<ObjectId>, BTreeSet<ObjectId>) {
        let mut drawn = BTreeSet::new();
        treated(build_in(map, &coast, extent(), &Partition::none()).list.items(), &mut drawn);
        (coast_lands(map, &coast).into_iter().map(|l| l.id).collect(), drawn)
    };
    let (lands, drawn) = found(&map);
    assert_eq!(lands.len(), 4, "two plain, the half layer's and the inner one: {lands:?}");
    assert_eq!(lands, drawn, "the host's lands are the build's");
    let (lands, drawn) = found(&map.with_visible(LayerTarget::Core(CoreKind::WorldLand), false).unwrap());
    assert!(lands.is_empty() && drawn.is_empty(), "a hidden core layer: none ({lands:?}, {drawn:?})");
}

/// R5 CO1b B2 step 5a-ii (review, finding 4): a host reads what a flat list takes for a land with
/// `GivenCoasts::for_land`, by the build's own test: a treatment given for the land's outline
/// but made at another level of detail or seed reads as missing (so the host works it out again)
/// and is left out of a list of only given treatments as one not given yet, never drawn; the
/// one `work_out_flat` makes is taken, and a refusal is read as one.
#[test]
fn a_treatment_given_for_the_lands_outline_but_made_otherwise_reads_as_missing() {
    let (map, _) = island(0, 40);
    let coast = look(LOOK);
    let steps = Budget::default().steps();
    let land = coast_lands(&map, &coast)[0];
    let seed = map.meta().seed;
    let (Ok(plain), _) = build_within(&map, &look(&without_coast()), extent(), steps) else { panic!("the plain look builds") };
    for (name, other) in [
        ("another level of detail", given_for(&map, &coast, seed, RegionLod { mu_per_px: 4.0 })),
        ("another seed", given_for(&map, &coast, Seed(seed.0.wrapping_add(1)), RegionLod::FULL)),
    ] {
        let mut given = GivenCoasts::only_given();
        given.insert(land.id, other.get(land.id).expect("made").clone());
        assert!(matches!(given.for_object(&map, land.id), Some(GivenFor::Coast(_))), "{name}: given for the land's outline");
        assert!(given.for_land(&map, &land).is_none(), "{name}: but not what the list takes");
        let (Ok(built), _) = build_given(&map, &coast, &given, extent(), steps) else { panic!("{name}: it builds") };
        assert!(built.list == plain.list && built.notices == plain.notices, "{name}: left out as not given yet");
    }
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let mut given = GivenCoasts::only_given();
    given.insert(land.id, GivenCoast::work_out_flat(&map, &land, &mut work).unwrap());
    assert!(matches!(given.for_land(&map, &land), Some(GivenFor::Coast(_))), "the flat one is taken");
    given.refuse_in(&map, land.id, "too large".to_owned());
    assert!(matches!(given.for_land(&map, &land), Some(GivenFor::Refused("too large"))), "a refusal is read as one");
}

/// A land within a treatment's reach of the map's limits, given a treatment and built with only given treatments
/// over it: the given treatment cannot draw there, so it is left out and said once, and no treatment group is drawn for it.
#[test]
fn a_land_at_the_limits_edge_leaves_an_only_given_treatment_out_and_says_so_once() {
    for clearance in [1, 9] {
        let mut bk = Bookkeeping::default();
        let map = new_map(&mut bk);
        let max_mu = Limits::default().max_extent_mu();
        let side = 40 << 10;
        let content = square(&mut bk, (max_mu - 40 - clearance) << 10, -20 << 10, side);
        let (map, id) = add(&map, CoreKind::WorldLand, content, &mut bk);
        let coast = look(LOOK);
        let lands = coast_lands(&map, &coast);
        assert_eq!(lands.len(), 1, "the land at the edge: {lands:?}");
        assert_eq!(lands[0].id, id);
        let steps = Budget::default().steps();
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let mut given = GivenCoasts::only_given();
        let treatment = GivenCoast::work_out_flat(&map, &lands[0], &mut work).unwrap();
        assert!(treatment.near_limits(), "a host is told that it cannot be drawn");
        given.insert(id, treatment);
        let region = GridRect::new(GridPoint::new((max_mu - 100) << 10, -100 << 10), GridPoint::new((max_mu + 100) << 10, 100 << 10));
        let (Ok(built), _) = build_given(&map, &coast, &given, region, steps) else { panic!("it builds") };
        let (Ok(plain), _) = build_within(&map, &look(&without_coast()), region, steps) else { panic!("the land builds") };
        assert_eq!(built.list, plain.list, "only the treatment is left out");
        fn draws_land(items: &[Item], id: ObjectId) -> bool {
            items.iter().any(|item| match item {
                Item::Group { object: Some(o), consequence: false, items, .. } if *o == id => {
                    items.iter().any(|item| matches!(item, Item::Path { geom, style: PathStyle::Fill, .. } if !geom.is_empty()))
                }
                Item::Group { items, .. } => draws_land(items, id),
                _ => false,
            })
        }
        assert!(draws_land(built.list.items(), id), "the land itself still draws");
        let near: Vec<&Notice> = built.notices.iter().filter(|n| matches!(n, Notice::CoastNearLimits { .. })).collect();
        assert_eq!(near, [&Notice::CoastNearLimits { layer: CoreKind::WorldLand, count: 1 }], "the near-limits land is not said once: {:?}", built.notices);
        let mut drawn = BTreeSet::new();
        treated(built.list.items(), &mut drawn);
        assert!(!drawn.contains(&id), "a treatment group is drawn for land at the limits edge");
    }
}

#[test]
fn a_land_farther_from_the_limits_keeps_its_treatment_unchanged() {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let x = (Limits::default().max_extent_mu() - 140) << 10;
    let shape = MultiPolygon::new([Polygon::new(square_ring(x, -20 << 10, 40 << 10), [])]);
    let content = region(&mut bk, shape.clone());
    let (map, _) = add(&map, CoreKind::WorldLand, content, &mut bk);
    let coast = look(LOOK);
    let land = coast_lands(&map, &coast)[0];
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let given = GivenCoast::work_out_flat(&map, &land, &mut work).unwrap();
    let treatment = coast_treatment(&land.style, map.meta().seed).unwrap();
    let expected = treat(&shape, &treatment, RegionLod::FULL, &map.meta().limits, &TreatmentBudget::default()).unwrap();
    assert!(!given.near_limits() && !given.treated().ripples.is_empty(), "the safe land keeps its treatment");
    assert_eq!(given.treated(), &expected, "every area, spine and drawing parameter is unchanged");
}

/// A square island, `half` map units from its centre to each side, every side toothed (`teeth`
/// teeth of depth `depth` mu, so no long edge), the teeth `from..to` of its first side `deeper`
/// mu deeper.
pub(crate) fn toothed(half: i64, teeth: i64, depth: i64, deeper: (i64, i64, i64)) -> MultiPolygon {
    let h = half << 10;
    let step = 2 * h / teeth;
    let mut points = Vec::new();
    for side in 0..4 {
        for i in 0..teeth {
            let along = -h + i * step;
            let dip = depth + if side == 0 && (deeper.0..deeper.1).contains(&i) { deeper.2 } else { 0 };
            let (a, b) = [
                ((along, -h), (along + step / 2, -h + dip)),
                ((h, along), (h - dip, along + step / 2)),
                ((-along, h), (-along - step / 2, h - dip)),
                ((-h, -along), (-h + dip, -along - step / 2)),
            ][side];
            points.extend([GridPoint::new(a.0, a.1), GridPoint::new(b.0, b.1)]);
        }
    }
    MultiPolygon::new([Polygon::new(fantasymapcraft_geom::Ring::new(points, &Limits::default()).unwrap(), [])])
}

/// `body` as a land region painted by entry `entry`, its outline sharing what it can with `like`
/// (as an edit makes it).
pub(crate) fn toothed_region(entry: ObjectId, body: MultiPolygon, like: Option<&fantasymapcraft_brush_model::Outline>) -> fantasymapcraft_doc::ObjectContent {
    use fantasymapcraft_brush_model::outline::OwnerInterval;
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Outline, Owner, OwnerSpan, Painted, PolygonEntry};
    let spans = body
        .rings()
        .map(|r| {
            let at = |i: usize, from| OwnerSpan { from, interval: OwnerInterval { owner: Owner::Entry(entry), segment: i as u32, t: [0.0, 1.0] } };
            r.points().iter().enumerate().map(|(i, &from)| at(i, from)).collect()
        })
        .collect();
    let outline = match like {
        Some(like) => Outline::new_sharing(body.clone(), spans, like).unwrap(),
        None => Outline::new(body.clone(), spans).unwrap(),
    };
    let fill =
        PolygonEntry { id: entry, brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 }, seed: Seed(9), mode: Mode::Add, body, tips: None };
    let painted = Painted { base: None, entries: vec![Entry::polygon(fill).unwrap()], outline };
    fantasymapcraft_doc::ObjectContent::new("Area", Payload::Painted { kind: PaintedKind::Region, painted })
}

/// #513, second step: after a small edit of a large coast, the treatment kept for the land
/// before it is worked out again only near the change (`GivenCoast::again_flat_within`), for
/// fewer steps than the whole, and a list given it draws what working the whole out draws. One
/// made otherwise (another seed) is not used: the caller works it out whole. The steps each took are enough
/// for it: what an operation might have given counts for nothing once it has given less.
#[test]
fn a_kept_treatment_is_worked_out_again_near_an_edit_for_less_and_draws_as_the_whole() {
    let mut bk = Bookkeeping::default();
    let entry = bk.ids.allocate().unwrap();
    let (before, after) = (toothed(1600, 800, 1 << 10, (0, 0, 0)), toothed(1600, 800, 1 << 10, (398, 402, 3 << 10)));
    let (map, id) = add(&new_map(&mut bk), CoreKind::WorldLand, toothed_region(entry, before, None), &mut bk);
    let coast = look(LOOK);
    let land = coast_lands(&map, &coast)[0];
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let kept = GivenCoast::work_out_flat(&map, &land, &mut work).unwrap();
    let Payload::Painted { painted, .. } = map.object(id).unwrap().payload() else { panic!("a region") };
    let edited = map.with_object(id, toothed_region(entry, after, Some(&painted.outline)), &mut bk).unwrap();
    let land = coast_lands(&edited, &coast)[0];
    let mut again = Work::new(Budget::default(), &cancel, &NoProgress);
    let joined =
        GivenCoast::again_flat_within(&edited, &land, &kept, &mut again, fantasymapcraft_derive::COAST_MAX_BYTES).unwrap().expect("worked out near the edit");
    let mut whole = Work::new(Budget::default(), &cancel, &NoProgress);
    GivenCoast::work_out_flat(&edited, &land, &mut whole).unwrap();
    assert!(again.spent() < whole.spent(), "near the edit: {} steps, the whole {}", again.spent(), whole.spent());
    let enough = |steps: u64| Work::new(Budget::new(steps).unwrap(), &cancel, &NoProgress);
    GivenCoast::work_out_flat(&edited, &land, &mut enough(whole.spent())).unwrap();
    assert!(GivenCoast::again_flat_within(&edited, &land, &kept, &mut enough(again.spent()), fantasymapcraft_derive::COAST_MAX_BYTES).unwrap().is_some());
    let mut given = GivenCoasts::only_given();
    given.insert(id, joined);
    assert!(matches!(given.for_land(&edited, &land), Some(GivenFor::Coast(_))), "what the list takes for the edited land");
    let steps = Budget::default().steps();
    let near = GridRect::new(GridPoint::new(-300 << 10, -1700 << 10), GridPoint::new(300 << 10, -1400 << 10));
    for area in [near, GridRect::new(GridPoint::new(-1700 << 10, -1700 << 10), GridPoint::new(1700 << 10, 1700 << 10))] {
        let (Ok(worked), _) = build_within(&edited, &coast, area, steps) else { panic!("it builds") };
        let (Ok(drawn), _) = build_given(&edited, &coast, &given, area, steps) else { panic!("it builds given") };
        assert!(treatments(worked.list.items()) > 0 && drawn == worked, "given the joined treatment, it draws what working it out draws in {area:?}");
    }
    let other = given_for(&map, &coast, Seed(map.meta().seed.0.wrapping_add(1)), RegionLod::FULL);
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let refused = GivenCoast::again_flat_within(&edited, &land, other.get(id).unwrap(), &mut work, fantasymapcraft_derive::COAST_MAX_BYTES).unwrap();
    assert!(refused.is_none(), "one made with another seed is not joined to");
}
