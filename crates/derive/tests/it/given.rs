//! Lands given to a painted list (#328 PR 1): a land's rough edge and consequence set worked out
//! ahead are drawn exactly as the list would draw what it works out, and only when their keys are
//! the build's.

use std::collections::BTreeMap;
use std::sync::Arc;

use fantasymapcraft_base::{Limits, MapId, ObjectId, Seed};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, EntryContent, Mode, Outline, Painted, PolygonEntry, TipRun, Tips};
use fantasymapcraft_derive::{
    Brushes, Budget, Built, BuiltWithLands, CancelToken, GivenEdge, GivenLands, GivenSet, Item, LandSettings, LandUse, Lod, NoProgress, Partition, View,
    ViewId, Work, build_painted_list, build_painted_list_given, land_keys,
};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, MapMeta, ObjectContent, PaintedKind, Payload};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_pack::{Look, Pack, PackLimits};
use fantasymapcraft_region::{EdgeBudget, Lod as EdgeLod};

use crate::coast::{toothed, toothed_region};
use crate::painted::{beach, pack, tipped_coast};
use crate::{MANIFEST, add, extent, look};

const Q: i64 = 1024;

/// A World map holding the tipped coast of a3 (Land rough on half its source segments, a beach on
/// the rest), under `limits` and `seed`; the same ids every time.
fn coast_map(limits: Limits, seed: Seed) -> (Map, ObjectId) {
    let (map, mut bk) = empty_map(limits, seed);
    let (content, _) = tipped_coast(&mut bk);
    add(&map, CoreKind::WorldLand, content, &mut bk)
}

fn empty_map(limits: Limits, seed: Seed) -> (Map, Bookkeeping) {
    let mut bk = Bookkeeping::default();
    let meta = MapMeta {
        id: MapId::from_bytes([7; 16]),
        kind: MapKind::World,
        title: "Untitled".into(),
        extent: tile(0, 0, limits.max_extent_mu().min(1024)),
        seed,
        grid: None,
        min_feature_mu: 0.5,
        limits,
    };
    (Map::new(meta, &mut bk).unwrap(), bk)
}

/// A pack `id` holding `land-beach` at `amp` pixels, or no brush at all.
fn shores(id: &str, amp: Option<f64>) -> Arc<Pack> {
    let manifest = MANIFEST.replacen("id = \"test-derive\"", &format!("id = \"{id}\""), 1);
    let brush = amp.map(beach);
    let mut files = vec![("pack.toml", manifest.as_bytes())];
    if let Some(b) = &brush {
        files.push(("brushes/land-beach.toml", b.as_bytes()));
    }
    Arc::new(Pack::load(&files, &PackLimits::default()).unwrap())
}

/// The packs every tip of the coast is found in.
fn packs() -> Vec<Arc<Pack>> {
    vec![Arc::new(pack()), shores("test-shores", Some(2.0))]
}

/// What one list is drawn from.
#[derive(Clone)]
struct Setup {
    map: Map,
    land: ObjectId,
    look: Look,
    packs: Vec<Arc<Pack>>,
    lod: EdgeLod,
    settings: LandSettings,
}

impl Setup {
    /// The tipped coast, every tip found, in `look`, at full detail and the painted list's settings.
    fn new(look_text: &str) -> Setup {
        let (map, land) = coast_map(Limits::default(), Seed(42));
        Setup { map, land, look: look(look_text), packs: packs(), lod: EdgeLod::FULL, settings: LandSettings::painted() }
    }

    fn brushes(&self) -> Brushes<'_> {
        Brushes { packs: &self.packs, pinned: &[], edge_lod: self.lod, compose: BooleanBudget::default() }
    }

    fn edge(&self) -> Arc<GivenEdge> {
        Arc::new(GivenEdge::work_out(&self.map, &self.brushes(), &self.settings, self.land).unwrap())
    }

    /// The set of the land `edge` draws, made as this setup's keys say.
    fn set(&self, edge: &GivenEdge) -> Arc<GivenSet> {
        let keys = land_keys(&self.map, &self.look, &self.brushes(), &self.settings, self.land).unwrap();
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        Arc::new(GivenSet::work_out(edge, keys.consequence.set(), &mut work).unwrap())
    }

    /// The list over `region` with `lands` given (at this setup's settings).
    fn build(&self, lands: &GivenLands, region: GridRect) -> BuiltWithLands {
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let view = View { id: ViewId(1), map: &self.map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder };
        build_painted_list_given(view, &self.look, (&self.brushes(), lands), Lod::FULL, region, &Partition::none(), &mut work).unwrap()
    }

    /// The list over `region` with nothing given.
    fn alone(&self, region: GridRect) -> Built {
        self.build(&GivenLands::new(self.settings), region).built
    }

    /// The list over `region` given `edge` and, if any, `set`.
    fn given(&self, edge: Option<Arc<GivenEdge>>, set: Option<Arc<GivenSet>>, region: GridRect) -> BuiltWithLands {
        let mut lands = GivenLands::new(self.settings);
        edge.into_iter().for_each(|e| lands.give_edge(e));
        set.into_iter().for_each(|s| lands.give_set(s));
        self.build(&lands, region)
    }
}

/// A World look with a fill only: no consequence set to draw.
const DRY_LOOK: &str = r##"
id = "dry"
name = "Dry"
mode = "world"

[styles."world.land"]
fill = "#d8c49a"
"##;

/// A box of `half` map units around (`x`, `y`) map units.
fn tile(x: i64, y: i64, half: i64) -> GridRect {
    GridRect::new(GridPoint::new((x - half) * Q, (y - half) * Q), GridPoint::new((x + half) * Q, (y + half) * Q))
}

fn used(edge: bool, set: bool, land: ObjectId) -> BTreeMap<ObjectId, LandUse> {
    // An edge not taken is worked out by the build.
    BTreeMap::from([(land, LandUse { edge, set, derived: !edge })])
}

/// A land's given edge (its tips' runs rough and beach) and set (water line and coast treatment)
/// draw the list the painted list draws, item for item, notices too, over the whole map and over a
/// tile across the coast, and the build says it took both.
#[test]
fn a_list_given_an_edge_and_a_set_equals_the_painted_list_item_for_item() {
    let s = Setup::new(crate::coast::LOOK);
    let edge = s.edge();
    let set = s.set(&edge);
    for region in [extent(), tile(900, 0, 120)] {
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let view = View { id: ViewId(1), map: &s.map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder };
        let painted = build_painted_list(view, &s.look, &s.brushes(), Lod::FULL, region, &Partition::none(), &mut work).unwrap();
        let given = s.given(Some(Arc::clone(&edge)), Some(Arc::clone(&set)), region);
        assert_eq!(given.used, used(true, true, s.land), "{region:?}");
        assert_eq!(given.built, painted, "{region:?}");
        // Not an empty case: the land is drawn with its consequences (treatment and water line).
        let consequences = painted
            .list
            .items()
            .iter()
            .filter_map(|i| match i {
                Item::Group { layer: CoreKind::WorldLand, object: None, items, .. } => Some(items),
                _ => None,
            })
            .flatten()
            .filter(|i| matches!(i, Item::Group { object: Some(o), consequence: true, .. } if *o == s.land))
            .count();
        assert!(consequences >= 2, "{region:?}: {consequences}");
    }
}

/// `s`'s land with its painted content changed by `change`.
fn changed(s: &Setup, change: impl FnOnce(&Painted) -> Painted) -> Map {
    let Some(Payload::Painted { painted, .. }) = s.map.object(s.land).map(|o| o.payload()) else { panic!("the coast") };
    let content = ObjectContent::new("Coast", Payload::Painted { kind: PaintedKind::Region, painted: change(painted) });
    s.map.with_object(s.land, content, &mut Bookkeeping::default()).unwrap()
}

/// The coast's polygon fill.
fn fill(painted: &Painted) -> PolygonEntry {
    match &*painted.entries[0] {
        EntryContent::Polygon(p) => p.clone(),
        other => panic!("{other:?}"),
    }
}

/// A given edge is taken only when every part of its key is the build's: each case changes one
/// input between the edge's making (`a`) and the build (`b`), and the edge, taken in `a`, is not
/// taken in `b`, which draws as with nothing given. The styles and the refusals are what the
/// stack resolves to in the brushes, so no change makes them differ alone: their cases change the
/// brushes' inputs too (refusals: a tip missing, then defined differently by two packs, drawn
/// smooth either way, so the styles stay).
#[test]
fn a_given_edge_with_any_key_field_changed_is_not_used() {
    let a = Setup::new(DRY_LOOK);
    let other = |f: &dyn Fn(&mut Setup)| {
        let mut s = a.clone();
        f(&mut s);
        s
    };
    let cases: Vec<(&str, Setup, Setup)> = vec![
        (
            "outline",
            a.clone(),
            other(&|s| {
                s.map = changed(s, |p| {
                    let points = [(-800, -300), (0, -330), (800, -300), (800, 300), (0, 330), (-800, 300)];
                    let ring: Vec<_> = points.iter().map(|&(x, y)| GridPoint::new(x * Q, y * Q)).collect();
                    let body = MultiPolygon::from_loops(&[ring], &Limits::default(), &BooleanBudget::default()).unwrap();
                    let id = fill(p).id;
                    let outline =
                        fantasymapcraft_region::stack_apply(&Outline::empty(), &body, Mode::Add, id, &Limits::default(), &Default::default()).unwrap().outline;
                    Painted { base: None, entries: p.entries.clone(), outline }
                })
            }),
        ),
        (
            "entries",
            a.clone(),
            other(&|s| {
                s.map = changed(s, |p| {
                    let fill = PolygonEntry { brush: BrushRef { id: BrushId::new("land-other").unwrap(), version: 1 }, ..fill(p) };
                    Painted { base: None, entries: vec![Entry::polygon(fill).unwrap()], outline: p.outline.clone() }
                })
            }),
        ),
        ("brush inputs", a.clone(), other(&|s| s.packs.push(shores("test-other", None)))),
        ("styles", a.clone(), other(&|s| s.packs[1] = shores("test-shores", Some(3.0)))),
        ("refusals", other(&|s| s.packs.truncate(1)), other(&|s| s.packs.extend([shores("test-more", Some(3.0))]))),
        ("level of detail", a.clone(), other(&|s| s.lod = EdgeLod { mu_per_px: 0.5 })),
        ("budget", a.clone(), other(&|s| s.settings.edge_budget = EdgeBudget { max_samples: EdgeBudget::default().max_samples * 2, ..EdgeBudget::default() })),
        ("limits", a.clone(), other(&|s| s.map = coast_map(Limits::default().with_max_extent_mu(1_048_000).unwrap(), Seed(42)).0)),
        // With no tip found, every run is smooth whether drawn rough or not: only the switch differs.
        (
            "rough",
            other(&|s| s.packs.clear()),
            other(&|s| {
                s.packs.clear();
                s.settings.rough = false;
            }),
        ),
    ];
    for (what, a, b) in cases {
        let edge = a.edge();
        assert_eq!(a.given(Some(Arc::clone(&edge)), None, extent()).used, used(true, false, a.land), "{what}: taken where it was made");
        let given = b.given(Some(edge), None, extent());
        assert_eq!(given.used, used(false, false, b.land), "{what}");
        assert_eq!(given.built, b.alone(extent()), "{what}: drawn as with nothing given");
    }
}

/// A given set is taken only for the edge it was made from and the look's water line and coast
/// treatment (its table and seed), budget and steps: each case gives the build's own edge, taken,
/// with a set made otherwise, not taken, and draws as with nothing given.
#[test]
fn a_given_set_for_another_edge_key_or_other_water_line_or_treatment_settings_is_not_used() {
    let b = Setup::new(crate::coast::LOOK);
    let other = |f: &dyn Fn(&mut Setup)| {
        let mut s = b.clone();
        f(&mut s);
        s
    };
    let cases: Vec<(&str, Setup)> = vec![
        ("another edge key", other(&|s| s.lod = EdgeLod { mu_per_px: 0.5 })),
        ("other water-line settings", other(&|s| s.look = look(&crate::coast::LOOK.replacen("distance = 1.5", "distance = 2.0", 1)))),
        ("another coast table", other(&|s| s.look = look(&crate::coast::LOOK.replacen("count = 3", "count = 2", 1)))),
        ("another treatment seed", other(&|s| s.map = coast_map(Limits::default(), Seed(43)).0)),
        ("another set budget", other(&|s| s.settings.set_budget.water.max_vertices -= 1)),
        ("other steps", other(&|s| s.settings.coast_steps -= 1)),
    ];
    let edge = b.edge();
    let alone = b.alone(extent());
    for (what, a) in cases {
        let set = a.set(&a.edge());
        let given = b.given(Some(Arc::clone(&edge)), Some(set), extent());
        assert_eq!(given.used, used(true, false, b.land), "{what}");
        assert_eq!(given.built, alone, "{what}: drawn as with nothing given");
    }
}

/// A set whose whole-land treatment is refused (here by a step cap the whole coast passes and a
/// tile's own treatment does not) is not taken: a tile across the coast draws what it draws with
/// nothing given, its own part of the treatment, and the build says the set was not taken.
#[test]
fn a_set_whose_whole_treatment_is_refused_draws_as_with_nothing_given() {
    let mut s = Setup::new(crate::coast::LOOK);
    let edge = s.edge();
    // What the whole coast's set costs, uncapped.
    let keys = land_keys(&s.map, &s.look, &s.brushes(), &s.settings, s.land).unwrap();
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    GivenSet::work_out(&edge, keys.consequence.set(), &mut work).unwrap();
    s.settings.coast_steps = work.spent() / 2;
    let edge = s.edge();
    let set = s.set(&edge);
    let refused =
        |b: &Built| b.notices.iter().any(|n| matches!(n, fantasymapcraft_derive::Notice::Simplified { reason, .. } if reason.contains("coast treatment")));
    assert!(refused(&s.alone(extent())), "the whole coast's treatment is refused under the cap");
    let region = tile(900, 0, 120);
    let alone = s.alone(region);
    assert!(!refused(&alone), "a tile's own treatment passes it: {:?}", alone.notices);
    let given = s.given(Some(edge), Some(set), region);
    assert_eq!(given.used, used(true, false, s.land));
    assert_eq!(given.built, alone);
}

/// #673: a land whose coast treatment needs more working memory than a small byte cap allows is
/// drawn without it and says so in the words a treatment past its steps does, the land and its
/// water line still drawn; under the default cap (`COAST_MAX_BYTES`) the same land draws the list
/// it draws with no cap at all, item for item.
#[test]
fn a_treatment_past_its_working_memory_is_left_out_and_said_as_one_past_its_steps() {
    let mut s = Setup::new(crate::coast::LOOK);
    let refused = |b: &Built| {
        b.notices
            .iter()
            .any(|n| matches!(n, fantasymapcraft_derive::Notice::Simplified { reason, .. } if reason.contains("coast treatment could not be drawn")))
    };
    let fills = |b: &Built| crate::coast::treatments(b.list.items());
    assert_eq!(s.settings.coast_bytes, fantasymapcraft_derive::COAST_MAX_BYTES, "the painted list's default");
    let capped = s.alone(extent());
    s.settings.coast_bytes = u64::MAX;
    let free = s.alone(extent());
    assert!(!refused(&capped) && fills(&capped) > 0, "an ordinary land's treatment is drawn under the default cap");
    assert_eq!(capped, free, "and draws what it draws with no cap");
    s.settings.coast_bytes = 64 << 10;
    let small = s.alone(extent());
    assert!(refused(&small), "past the cap, said: {:?}", small.notices);
    assert_eq!(fills(&small), 0, "and drawn without it");
    assert!(strokes(small.list.items()) > 0, "the land's water line still drawn");
}

/// The cap holds for a list's treatments together: where one land's treatment just fits it, a
/// second land as large beside it is drawn without its own, and said.
#[test]
fn the_working_memory_cap_holds_for_all_the_treatments_of_a_list() {
    let mut s = Setup::new(crate::coast::LOOK);
    let refused = |b: &Built| {
        b.notices.iter().find_map(|n| match n {
            fantasymapcraft_derive::Notice::Simplified { count, reason, .. } if reason.contains("coast treatment could not be drawn") => Some(*count),
            _ => None,
        })
    };
    let fits = |s: &Setup| refused(&s.alone(extent())).is_none();
    let (mut no, mut yes) = (0u64, 64 << 20);
    while yes - no > 64 << 10 {
        s.settings.coast_bytes = no + (yes - no) / 2;
        if fits(&s) { yes = s.settings.coast_bytes } else { no = s.settings.coast_bytes }
    }
    s.settings.coast_bytes = yes;
    let one = s.alone(extent());
    let (mut map, mut bk) = empty_map(Limits::default(), Seed(42));
    for _ in 0..2 {
        let (content, _) = tipped_coast(&mut bk);
        map = add(&map, CoreKind::WorldLand, content, &mut bk).0;
    }
    s.map = map;
    let two = s.alone(extent());
    assert_eq!(refused(&two), Some(1), "{:?}", two.notices);
    assert_eq!(crate::coast::treatments(two.list.items()), crate::coast::treatments(one.list.items()), "the first land keeps its treatment");
    s.settings.coast_bytes = 2 * yes;
    assert!(fits(&s), "both fit twice the cap");
}

/// How many stroked paths `items` hold, groups and all.
fn strokes(items: &[Item]) -> usize {
    items
        .iter()
        .map(|i| match i {
            Item::Group { items, .. } => strokes(items),
            Item::Path { style: fantasymapcraft_derive::PathStyle::Stroke { .. }, .. } => 1,
            _ => 0,
        })
        .sum()
}

/// A set of a land too near the map's limits for its whole treatment is taken for its water line,
/// and the build works that coast's treatment out itself: the list is the one drawn with nothing
/// given, notices too (#619).
#[test]
fn a_set_for_a_land_at_the_limits_edge_draws_as_with_nothing_given() {
    let mut s = Setup::new(crate::coast::LOOK);
    // The coast reaches 900 map units out, and its rough edge a few more.
    let limits = Limits::default().with_max_extent_mu(910).unwrap();
    (s.map, s.land) = coast_map(limits, Seed(42));
    let region = s.map.meta().extent;
    let edge = s.edge();
    let set = s.set(&edge);
    let given = s.given(Some(edge), Some(set), region);
    assert_eq!(given.used, used(true, true, s.land));
    assert_eq!(given.built, s.alone(region));
}

/// After a small edit of a long rough coast its set is worked out again from the one before only near the edit: for fewer
/// steps than the whole, drawing what the whole draws, water line and ripples. One made in another style is not used.
#[test]
fn a_rough_coasts_set_is_worked_out_again_near_an_edit_for_less_and_draws_as_the_whole() {
    let mut s = Setup::new(crate::coast::LOOK);
    let (empty, mut bk) = empty_map(Limits::default(), Seed(42));
    let entry = bk.ids.allocate().unwrap();
    let brush = BrushRef { id: BrushId::new("land-rough").unwrap(), version: 1 };
    let rough = Tips { moved: [0; 2], draw_scale: 1.0, runs: vec![TipRun { first_segment: 0, brush }] };
    let content = |deeper, like: Option<&Painted>| {
        let mut content = toothed_region(entry, toothed(1600, 800, Q, deeper), like.map(|p| &p.outline));
        if let Payload::Painted { painted, .. } = &mut content.payload {
            painted.entries = vec![Entry::polygon(PolygonEntry { tips: Some(rough.clone()), ..fill(painted) }).unwrap()];
        }
        content
    };
    let (before, land) = add(&empty, CoreKind::WorldLand, content((0, 0, 0), None), &mut bk);
    let Payload::Painted { painted, .. } = before.object(land).unwrap().payload() else { panic!("a region") };
    let after = before.with_object(land, content((398, 402, 3 * Q), Some(painted)), &mut bk).unwrap();
    (s.map, s.land) = (before, land);
    let (was, earlier) = (s.edge(), s.set(&s.edge()));
    s.map = after;
    let edge = s.edge();
    assert_ne!(edge.bounds(), toothed(1600, 800, Q, (0, 0, 0)).bounds(), "the coast is drawn rough");
    let keys = land_keys(&s.map, &s.look, &s.brushes(), &s.settings, s.land).unwrap();
    let cancel = CancelToken::new();
    let work = || Work::new(Budget::default(), &cancel, &NoProgress);
    let (mut again, mut whole) = (work(), work());
    let cap = fantasymapcraft_derive::COAST_MAX_BYTES;
    let joined = GivenSet::again_within((&was, &earlier), &edge, keys.consequence.set(), &mut again, cap).unwrap().expect("worked out near the edit");
    let full = GivenSet::work_out_within(&edge, keys.consequence.set(), &mut whole, cap).unwrap();
    assert!(again.spent() < whole.spent(), "near the edit: {} steps, the whole {}", again.spent(), whole.spent());
    for region in [tile(0, -1600, 200), extent()] {
        let drawn = s.given(Some(Arc::clone(&edge)), Some(Arc::new(joined.clone())), region);
        assert_eq!(drawn.used, used(true, true, s.land), "{region:?}: taken");
        assert_eq!(drawn.built, s.given(Some(Arc::clone(&edge)), Some(Arc::new(full.clone())), region).built, "{region:?}");
    }
    let other = Setup { map: s.map.clone(), ..Setup::new(DRY_LOOK) };
    let dry = land_keys(&other.map, &other.look, &other.brushes(), &other.settings, other.land).unwrap();
    assert!(GivenSet::again_within((&was, &earlier), &edge, dry.consequence.set(), &mut work(), cap).unwrap().is_none(), "another style");
}
