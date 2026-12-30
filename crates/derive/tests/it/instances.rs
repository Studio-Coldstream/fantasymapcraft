//! Placed symbols in the list (R5-SC3): resolution by slot and by pin, placeholders reported,
//! caching per instance, hostile instances. The packs below are our own, written for these tests.

use std::sync::Arc;

use fantasymapcraft_base::{Explain, ObjectId, Seed};
use fantasymapcraft_derive::{Budget, CancelToken, Content, Item, Lod, NoProgress, Notice, Partition, SymbolDef, View, ViewId, Work, build_display_list};
use fantasymapcraft_doc::object::{MAX_SCALE, SCALE_ONE};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, ObjectContent, PackRef, Payload, PlacementOverrides, RefId, SymbolChoice, Xform};
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_pack::{Pack, PackLimits};

use super::{LOOK, extent, look, new_map};

const SYMBOLS_MANIFEST: &str = r#"
format = 1
id = "test-symbols"
version = 1
name = "Symbol test pack"
licence = "CC0-1.0"
modes = ["world", "city"]
"#;

const LATER_MANIFEST: &str = r#"
format = 1
id = "test-later"
version = 1
name = "A pack loaded later"
licence = "CC0-1.0"
modes = ["world"]
"#;

pub(crate) const PALETTE: &str = r##"
id = "inks"
name = "Inks"
mode = "world"

[roles]
ground = "#c0a070"
ink = "#202020"

[print]
ground = { grey = 255 }
ink = { grey = 0 }
"##;

/// A World symbol `id` in `slot`: a triangle with its top at `top` across a 4096-quanta box, its
/// anchor at the middle of its base, placed `placed` quanta wide.
pub(crate) fn peak(id: &str, slot: &str, mode: &str, top: i64, placed: i64) -> String {
    format!(
        r#"
id = "{id}"
mode = "{mode}"
slot = "{slot}"
weight = 1
view = "oblique"
size = [4096, 4096]
anchor = [2048, 4096]
default_size = {placed}
footprint = {{ outer = [[0, 3072], [0, 4096], [4096, 4096], [4096, 3072]] }}

[[parts]]
role = "ground"
kind = "fill"
fill = [{{ outer = [[0, 4096], [4096, 4096], [{top}, 0]] }}]

[[parts]]
role = "ink"
kind = "ink"
line = {{ points = [[0, 4096], [{top}, 0], [4096, 4096]] }}
"#
    )
}

/// A World symbol `id` in `slot` drawn only in `ink`: the outline of [`peak`] with no `ground`
/// part, across the same 4096-quanta box.
fn ink_only(id: &str, slot: &str, top: i64, placed: i64) -> String {
    format!(
        r#"
id = "{id}"
mode = "world"
slot = "{slot}"
weight = 1
view = "oblique"
size = [4096, 4096]
anchor = [2048, 4096]
default_size = {placed}
footprint = {{ outer = [[0, 3072], [0, 4096], [4096, 4096], [4096, 3072]] }}

[[parts]]
role = "ink"
kind = "ink"
line = {{ points = [[0, 4096], [{top}, 0], [4096, 4096]] }}
"#
    )
}

/// The symbol pack: two variants of `terrain.peak`, a City house and a giant of a 2-quanta box
/// placed as wide as a symbol may be; and a later pack with its own `terrain.peak`.
pub fn packs() -> Vec<Arc<Pack>> {
    let a = peak("peak-a", "terrain.peak", "world", 1024, 2048);
    let b = peak("peak-b", "terrain.peak", "world", 3072, 2048);
    let house = peak("house", "building.house", "city", 2048, 2048);
    let giant = r#"
id = "giant"
mode = "world"
slot = "terrain.giant"
weight = 1
view = "oblique"
size = [2, 2]
anchor = [1, 1]
default_size = 4194304
footprint = { outer = [[0, 0], [0, 2], [2, 2], [2, 0]] }

[[parts]]
role = "ground"
kind = "fill"
fill = [{ outer = [[0, 0], [0, 2], [2, 2], [2, 0]] }]
"#;
    let first = Pack::load(
        &[
            ("pack.toml", SYMBOLS_MANIFEST.as_bytes()),
            ("palettes/inks.toml", PALETTE.as_bytes()),
            ("symbols/peak-a.toml", a.as_bytes()),
            ("symbols/peak-b.toml", b.as_bytes()),
            ("symbols/house.toml", house.as_bytes()),
            ("symbols/giant.toml", giant.as_bytes()),
        ],
        &PackLimits::default(),
    )
    .unwrap();
    let c = peak("peak-c", "terrain.peak", "world", 2048, 2048);
    let later = Pack::load(
        &[("pack.toml", LATER_MANIFEST.as_bytes()), ("palettes/inks.toml", PALETTE.as_bytes()), ("symbols/peak-c.toml", c.as_bytes())],
        &PackLimits::default(),
    )
    .unwrap();
    vec![Arc::new(first), Arc::new(later)]
}

pub fn slot(slot: &str, seed: u64) -> SymbolChoice {
    SymbolChoice::Slot { slot: RefId::new(slot).unwrap(), variant_seed: Seed(seed) }
}

fn pinned(pack: &Pack, symbol: &str) -> SymbolChoice {
    let m = pack.manifest();
    SymbolChoice::Pinned {
        pack: PackRef { id: RefId::new(m.id.as_str()).unwrap(), version: m.version, content_hash: pack.content_hash(), name: None },
        symbol: RefId::new(symbol).unwrap(),
    }
}

pub fn instance(choice: SymbolChoice, x: i64, y: i64) -> ObjectContent {
    ObjectContent::new("Symbol", Payload::Instance { choice, xform: Xform::at(GridPoint::new(x, y)), area: None, placement: PlacementOverrides::default() })
}

fn place(map: &Map, content: ObjectContent, bk: &mut Bookkeeping) -> (Map, ObjectId) {
    map.with_new_object(CoreKind::WorldTerrain, None, content, bk).unwrap()
}

pub fn build(map: &Map, packs: &[Arc<Pack>]) -> fantasymapcraft_derive::Built {
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    build_display_list(
        View { id: ViewId(1), map, packs, fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
        &look(LOOK),
        Lod::FULL,
        extent(),
        &Partition::none(),
        &mut work,
    )
    .unwrap()
}

/// The instances of `built`, in list order: their symbol definitions.
fn drawn(built: &fantasymapcraft_derive::Built) -> Vec<SymbolDef> {
    fn walk(items: &[Item], built: &fantasymapcraft_derive::Built, out: &mut Vec<SymbolDef>) {
        for item in items {
            match item {
                Item::Instance { symbol, .. } => out.push(built.list.defs().symbol(*symbol).unwrap().clone()),
                Item::Group { items, .. } => walk(items, built, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(built.list.items(), built, &mut out);
    out
}

fn art_id(def: &SymbolDef) -> Option<String> {
    match def {
        SymbolDef::Art(s) => Some(s.id().as_str().to_owned()),
        SymbolDef::Placeholder(_) => None,
    }
}

#[test]
fn a_slot_resolves_in_the_first_pack_that_has_it_and_its_seed_picks_the_variant() {
    let packs = packs();
    let mut bk = Bookkeeping::default();
    let mut map = new_map(&mut bk);
    for seed in 0..64 {
        map = place(&map, instance(slot("terrain.peak", seed), seed as i64 * 8192, 0), &mut bk).0;
    }
    let ids: Vec<String> = drawn(&build(&map, &packs)).iter().map(|d| art_id(d).unwrap()).collect();
    assert_eq!(ids.len(), 64);
    assert!(ids.iter().any(|i| i == "peak-a") && ids.iter().any(|i| i == "peak-b"), "the seeds pick both variants: {ids:?}");
    assert!(!ids.iter().any(|i| i == "peak-c"), "the later pack's variant was used though the first pack has the slot");
    assert_eq!(drawn(&build(&map, &packs)).iter().map(|d| art_id(d).unwrap()).collect::<Vec<_>>(), ids, "the same seeds pick the same variants");
    // With the packs the other way round, the slot is the other pack's.
    let swapped: Vec<Arc<Pack>> = packs.iter().rev().cloned().collect();
    assert!(drawn(&build(&map, &swapped)).iter().all(|d| art_id(d).as_deref() == Some("peak-c")));
}

#[test]
fn an_absent_slot_a_missing_pack_and_a_refused_symbol_draw_placeholders_and_are_reported() {
    let packs = packs();
    let mut bk = Bookkeeping::default();
    let mut map = new_map(&mut bk);
    let mut gone = pinned(&packs[0], "peak-a");
    if let SymbolChoice::Pinned { pack, .. } = &mut gone {
        pack.version = 99;
    }
    let cases = [
        (slot("terrain.volcano", 1), "terrain.volcano"),
        (gone, "peak-a from package test-symbols version 99"),
        (pinned(&packs[0], "dragon"), "dragon from package test-symbols version 1"),
        // A City symbol pinned on a World map.
        (pinned(&packs[0], "house"), "house from package test-symbols version 1"),
    ];
    for (i, (choice, _)) in cases.iter().enumerate() {
        for k in 0..2 {
            map = place(&map, instance(choice.clone(), i as i64 * 8192, k * 8192), &mut bk).0;
        }
    }
    map = place(&map, instance(pinned(&packs[0], "peak-a"), 0, 40960), &mut bk).0;
    let built = build(&map, &packs);
    let defs = drawn(&built);
    assert_eq!(defs.len(), 9, "every instance is drawn, missing or not");
    assert_eq!(defs.iter().filter(|d| art_id(d).is_some()).count(), 1);
    let placeholders: Vec<_> = built.list.placeholders().collect();
    assert_eq!(placeholders.len(), cases.len(), "one placeholder per missing symbol, defined once");
    for (_, reference) in &cases {
        let notice = built
            .notices
            .iter()
            .find(|n| matches!(n, Notice::Placeholder { reference: r, count: 2, .. } if r == reference))
            .unwrap_or_else(|| panic!("{reference} is not reported: {:?}", built.notices));
        let words = notice.message().english();
        assert!(words.contains(reference) && words.contains("placeholder"), "{words}");
        // The notice says what the list's own report says.
        let listed = placeholders.iter().find(|u| u.placeholder.reference() == *reference).unwrap();
        assert_eq!(listed.message().english(), words);
    }
    let refused = built.notices.iter().find(|n| matches!(n, Notice::Placeholder { reference, .. } if reference.starts_with("house"))).unwrap();
    assert!(refused.message().english().contains("another kind of map"), "{}", refused.message().english());
}

#[test]
fn hostile_instances_are_left_out_or_bounded_and_reported_never_a_panic() {
    let packs = packs();
    let mut bk = Bookkeeping::default();
    let mut map = new_map(&mut bk);
    // A 2-quanta box placed as wide as a symbol may be, at the largest scale: past what a list
    // draws.
    let mut giant = instance(slot("terrain.giant", 0), 0, 0);
    if let Payload::Instance { xform, .. } = &mut giant.payload {
        xform.scale = MAX_SCALE;
    }
    map = place(&map, giant, &mut bk).0;
    // Ordinary symbols at the corners of the map's limits, at the extreme scales and turns.
    let edge = fantasymapcraft_base::Limits::default().max_extent_mu() * 1024;
    for (i, &(x, y)) in [(edge, edge), (-edge, -edge), (edge, -edge), (0, 0)].iter().enumerate() {
        let mut c = instance(slot("terrain.peak", i as u64), x, y);
        if let Payload::Instance { xform, .. } = &mut c.payload {
            xform.scale = if i % 2 == 0 { MAX_SCALE } else { SCALE_ONE / 64 };
            xform.rotation = (i as u16).wrapping_mul(12_345);
            xform.flip = i % 2 == 1;
        }
        map = place(&map, c, &mut bk).0;
    }
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let everywhere = fantasymapcraft_geom::GridRect::new(GridPoint::new(-(1 << 31), -(1 << 31)), GridPoint::new(1 << 31, 1 << 31));
    let built = build_display_list(
        View { id: ViewId(1), map: &map, packs: &packs, fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
        &look(LOOK),
        Lod::FULL,
        everywhere,
        &Partition::none(),
        &mut work,
    )
    .unwrap();
    assert!(built.notices.contains(&Notice::SymbolsTooLarge { layer: CoreKind::WorldTerrain, count: 1 }), "{:?}", built.notices);
    let defs = drawn(&built);
    assert_eq!(defs.len(), 4, "the giant is left out, the rest drawn");
    assert!(defs.iter().all(|d| art_id(d).as_deref().is_some_and(|i| i.starts_with("peak"))));
    // A tombstoned instance (an emptied slot of a fill area) draws nothing and is not reported.
    let mut empty = instance(slot("terrain.volcano", 0), 0, 0);
    if let Payload::Instance { placement, area, .. } = &mut empty.payload {
        placement.tombstone = true;
        *area = Some((ObjectId::from_raw(1 << 40).unwrap(), fantasymapcraft_doc::SlotKey { cell: [0, 0], ordinal: 0 }));
    }
    let (with_tomb, _) = place(&new_map(&mut bk), empty, &mut bk);
    let built = build(&with_tomb, &packs);
    assert!(drawn(&built).is_empty() && built.list.placeholders().next().is_none());
    // A map with no packs loaded draws every instance as a placeholder, reported.
    assert!(drawn(&build(&map, &[])).iter().all(|d| art_id(d).is_none()));
    assert_eq!(map.kind(), MapKind::World);
}

#[test]
fn a_symbol_no_palette_paints_is_reported_and_not_drawn() {
    // A pack without a palette, under a look without one: its symbol has no colour at all.
    let manifest = LATER_MANIFEST.replace("test-later", "test-bare");
    let bare = Pack::load(
        &[("pack.toml", manifest.as_bytes()), ("symbols/peak-c.toml", peak("peak-c", "terrain.bare", "world", 2048, 2048).as_bytes())],
        &PackLimits::default(),
    )
    .unwrap();
    let mut packs = packs();
    packs.push(Arc::new(bare));
    let mut bk = Bookkeeping::default();
    let mut map = new_map(&mut bk);
    for i in 0..3 {
        map = place(&map, instance(slot("terrain.bare", i), i as i64 * 8192, 0), &mut bk).0;
    }
    map = place(&map, instance(slot("terrain.peak", 1), 0, 16384), &mut bk).0;
    let built = build(&map, &packs);
    assert_eq!(drawn(&built).len(), 1, "only the painted symbol is drawn");
    let notice = Notice::Uncoloured { pack: "test-bare".into(), count: 3 };
    assert!(built.notices.contains(&notice), "{:?}", built.notices);
    assert!(notice.message().english().contains("test-bare"));
}

#[test]
fn a_symbol_whose_line_reaches_past_its_box_is_kept_where_the_line_shows() {
    // peak-a's box is 4096 quanta drawn 2048 wide (half scale) and its lines 4096/32 = 128 box
    // quanta wide: 32 map quanta reach past the box. Placed at (0, 4096), its box spans y 2048 to
    // 4096 and its tip's line reaches above y 2048.
    let packs = packs();
    let mut bk = Bookkeeping::default();
    let map = place(&new_map(&mut bk), instance(pinned(&packs[0], "peak-a"), 0, 4096), &mut bk).0;
    let in_region = |y0: i64, y1: i64| {
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let region = fantasymapcraft_geom::GridRect::new(GridPoint::new(-1024, y0), GridPoint::new(1024, y1));
        let built = build_display_list(
            View { id: ViewId(1), map: &map, packs: &packs, fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
            &look(LOOK),
            Lod::FULL,
            region,
            &Partition::none(),
            &mut work,
        )
        .unwrap();
        drawn(&built).len()
    };
    assert_eq!(in_region(2020, 2040), 1, "a region above the box but under the line's reach keeps it");
    assert_eq!(in_region(1900, 2000), 0, "a region beyond the line's reach does not");
}

/// A palette painting `ground` with a pattern no pack defines, so a symbol in it is drawn in
/// `ground`'s print grey.
const PATTERN_PALETTE: &str = r##"
id = "inks"
name = "Inks"
mode = "world"

[roles]
ground = "undefined-dots"
ink = "#202020"

[print]
ground = { grey = 128 }
ink = { grey = 0 }
"##;

/// A placed symbol's pattern grey is reported only where the symbol is drawn: a tile built far
/// from it says nothing of it, one built over it reports it.
#[test]
fn a_pattern_grey_is_reported_only_where_a_symbol_draws_it() {
    use fantasymapcraft_pack::Role;

    let manifest = LATER_MANIFEST.replace("test-later", "test-patterned");
    let patterned = Pack::load(
        &[
            ("pack.toml", manifest.as_bytes()),
            ("palettes/inks.toml", PATTERN_PALETTE.as_bytes()),
            ("symbols/patterned-peak.toml", peak("patterned-peak", "terrain.patterned", "world", 2048, 2048).as_bytes()),
        ],
        &PackLimits::default(),
    )
    .unwrap();
    let packs = vec![Arc::new(patterned)];
    let mut bk = Bookkeeping::default();
    let map = place(&new_map(&mut bk), instance(pinned(&packs[0], "patterned-peak"), 0, 0), &mut bk).0;
    let in_region = |region: fantasymapcraft_geom::GridRect| {
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        build_display_list(
            View { id: ViewId(1), map: &map, packs: &packs, fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
            &look(LOOK),
            Lod::FULL,
            region,
            &Partition::none(),
            &mut work,
        )
        .unwrap()
    };
    let far = in_region(fantasymapcraft_geom::GridRect::new(GridPoint::new(-900_000, -900_000), GridPoint::new(-899_000, -899_000)));
    assert!(!far.notices.iter().any(|n| matches!(n, Notice::PatternGrey { .. })), "a tile far from the symbol reports its pattern grey: {:?}", far.notices);
    let over = in_region(extent());
    assert!(over.notices.contains(&Notice::PatternGrey { role: Role::Ground }), "a tile over the symbol does not report its pattern grey: {:?}", over.notices);
}

/// A symbol's pattern grey names only the roles its parts paint: an ink-only symbol in a palette
/// that patterns `ground` reports nothing, one whose parts use `ground` still reports it, also
/// when the ink-only symbol is drawn first and shares its paint set.
#[test]
fn an_ink_only_symbol_reports_no_pattern_grey_for_a_role_its_parts_never_paint() {
    use fantasymapcraft_pack::Role;

    let manifest = LATER_MANIFEST.replace("test-later", "test-patterned585");
    let patterned = Pack::load(
        &[
            ("pack.toml", manifest.as_bytes()),
            ("palettes/inks.toml", PATTERN_PALETTE.as_bytes()),
            ("symbols/ink-only.toml", ink_only("ink-only", "terrain.inkonly", 2048, 2048).as_bytes()),
            ("symbols/patterned-peak.toml", peak("patterned-peak", "terrain.patterned", "world", 2048, 2048).as_bytes()),
        ],
        &PackLimits::default(),
    )
    .unwrap();
    let packs = vec![Arc::new(patterned)];
    let build_with = |choices: &[&str]| {
        let mut bk = Bookkeeping::default();
        let mut map = new_map(&mut bk);
        for (i, symbol) in choices.iter().enumerate() {
            map = place(&map, instance(pinned(&packs[0], symbol), i as i64 * 8192, 0), &mut bk).0;
        }
        let built = build(&map, &packs);
        assert_eq!(drawn(&built).len(), choices.len(), "every placed symbol is drawn: {:?}", built.notices);
        built.notices
    };
    let ink_only_notices = build_with(&["ink-only"]);
    assert!(
        !ink_only_notices.iter().any(|n| matches!(n, Notice::PatternGrey { .. })),
        "an ink-only symbol reports a pattern grey it never paints: {ink_only_notices:?}"
    );
    let ground_notices = build_with(&["patterned-peak"]);
    assert!(
        ground_notices.contains(&Notice::PatternGrey { role: Role::Ground }),
        "a symbol whose parts paint ground does not report its pattern grey: {ground_notices:?}"
    );
    let both_notices = build_with(&["ink-only", "patterned-peak"]);
    assert!(
        both_notices.contains(&Notice::PatternGrey { role: Role::Ground }),
        "a ground part drawn after an ink-only symbol sharing its paints is not reported: {both_notices:?}"
    );
    // A symbol with its own `ground` colour paints that role solid, never in the pattern's grey.
    let mut bk = Bookkeeping::default();
    let mut own = instance(pinned(&packs[0], "patterned-peak"), 0, 0);
    own.style = own.style.with_colour(RefId::new("ground").unwrap(), [90, 120, 60, 255]).unwrap();
    let map = place(&new_map(&mut bk), own, &mut bk).0;
    let built = build(&map, &packs);
    assert!(!drawn(&built).is_empty(), "the symbol with its own ground colour is drawn: {:?}", built.notices);
    assert!(
        !built.notices.contains(&Notice::PatternGrey { role: Role::Ground }),
        "a symbol whose own colour paints ground reports a pattern grey it never draws: {:?}",
        built.notices
    );
}

/// The packs above and one whose symbol (`terrain.bare`) no palette paints.
fn packs_with_bare() -> Vec<Arc<Pack>> {
    let manifest = LATER_MANIFEST.replace("test-later", "test-bare");
    let bare = Pack::load(
        &[("pack.toml", manifest.as_bytes()), ("symbols/peak-c.toml", peak("peak-c", "terrain.bare", "world", 2048, 2048).as_bytes())],
        &PackLimits::default(),
    )
    .unwrap();
    let mut packs = packs();
    packs.push(Arc::new(bare));
    packs
}

fn at(x: i64, y: i64) -> Xform {
    Xform::at(GridPoint::new(x, y))
}

fn list_of(
    packs: &[Arc<Pack>],
    placed: &[(SymbolChoice, Xform)],
    budget: Budget,
    cancel: &CancelToken,
) -> Result<Option<(fantasymapcraft_derive::DisplayList, fantasymapcraft_geom::GridRect)>, fantasymapcraft_derive::DeriveError> {
    let mut work = Work::new(budget, cancel, &NoProgress);
    fantasymapcraft_derive::instances_list(packs, &look(LOOK), None, placed, 1.0, &mut work)
}

fn instances_in(list: &fantasymapcraft_derive::DisplayList) -> usize {
    list.items().iter().filter(|i| matches!(i, Item::Instance { .. })).count()
}

/// R5 V5b1: several placed symbols drawn on one list (the spray's ghosts) are each drawn as
/// `instance_list` draws it alone, what no palette paints is left out, and what the list covers is
/// the union of what each covers.
#[test]
fn instances_list_draws_each_symbol_skips_the_unpainted_and_covers_the_union() {
    let packs = packs_with_bare();
    let cancel = CancelToken::new();
    let a = (slot("terrain.peak", 1), at(0, 0));
    let bare = (slot("terrain.bare", 2), at(-40_000, 90_000));
    let c = (slot("terrain.peak", 3), at(60_000, 20_000));
    let (list, covers) = list_of(&packs, &[a.clone(), bare.clone(), c.clone()], Budget::default(), &cancel).unwrap().unwrap();
    assert_eq!(instances_in(&list), 2, "the unpainted symbol is not drawn");
    let alone = |one: &(SymbolChoice, Xform)| {
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        fantasymapcraft_derive::instance_list(&packs, &look(LOOK), None, &one.0, &one.1, 1.0, &mut work).unwrap()
    };
    assert!(alone(&bare).is_none());
    let (ca, cc) = (alone(&a).unwrap().1, alone(&c).unwrap().1);
    assert_eq!(covers, ca.union(cc), "what the list covers is the union of what each covers");
}

/// Nothing to draw gives no list: an empty input, or only symbols no palette paints.
#[test]
fn instances_list_is_none_when_nothing_would_be_drawn() {
    let packs = packs_with_bare();
    let cancel = CancelToken::new();
    assert!(list_of(&packs, &[], Budget::default(), &cancel).unwrap().is_none());
    let bare: Vec<_> = (0..3).map(|i| (slot("terrain.bare", i), at(i as i64 * 8192, 0))).collect();
    assert!(list_of(&packs, &bare, Budget::default(), &cancel).unwrap().is_none());
}

/// A long list of one symbol repeated is charged per symbol: past the budget it is refused, and a
/// cancel stops it, although the symbol resolves once.
#[test]
fn instances_list_charges_each_symbol_to_its_budget_and_stops_on_cancel() {
    let packs = packs();
    let many: Vec<_> = (0..5000).map(|i| (slot("terrain.peak", 1), at(i * 4096, 0))).collect();
    let cancel = CancelToken::new();
    assert!(list_of(&packs, &many, Budget::default(), &cancel).unwrap().is_some(), "fits the default budget");
    let small = Budget::new(1000).unwrap();
    assert!(matches!(list_of(&packs, &many, small, &cancel), Err(fantasymapcraft_derive::DeriveError::OverBudget { .. })));
    cancel.cancel();
    assert!(matches!(list_of(&packs, &many, Budget::default(), &cancel), Err(fantasymapcraft_derive::DeriveError::Cancelled)));
}

/// #676: `LeaveOut` with object ids gives the exact list of the map without those objects (other
/// symbols keep their choices and labels stay); an empty set gives today's list byte for byte;
/// ids are sorted, deduplicated and capped at `MAX_LEAVE_OUT`.
#[test]
fn leaving_an_object_out_equals_the_list_of_the_map_without_it() {
    use fantasymapcraft_derive::{
        Brushes, DeriveError, GivenCoasts, GivenLands, InOrder, LandSettings, LeaveOut, MAX_LEAVE_OUT, build_display_list_given_leaving_out,
        build_display_list_leaving_out, build_host_list_leaving_out,
    };
    use fantasymapcraft_doc::{Align, Label, LabelAnchor, LabelOverrides};

    let packs = packs();
    let look = look(LOOK);
    let label = || {
        ObjectContent::new(
            "Iron Ridge",
            Payload::Label(Label {
                text: "Iron Ridge".into(),
                style: RefId::new("names.default").unwrap(),
                anchor: LabelAnchor::Point(GridPoint::new(10_000, -10_000)),
                align: Align::Centre,
                overrides: LabelOverrides::default(),
                leader: None,
            }),
        )
    };
    let mut bk = Bookkeeping::default();
    let base = new_map(&mut bk);
    let (with_a, id_a) = place(&base, instance(slot("terrain.peak", 11), -8192, 0), &mut bk);
    let (with_ab, id_b) = place(&with_a, instance(slot("terrain.peak", 42), 8192, 0), &mut bk);
    let (with_all, _id_label) = with_ab.with_new_object(CoreKind::WorldNames, None, label(), &mut bk).unwrap();
    // The same map without `id_a`: built by removing `id_a` from `with_all`.
    let without_a = with_all.without_object(id_a).unwrap();

    fn view_of<'a>(map: &'a Map, packs: &'a [Arc<Pack>]) -> View<'a> {
        View { id: ViewId(1), map, packs, fonts: fantasymapcraft_derive::Fonts::none(), workers: &InOrder }
    }
    let build_default = |map: &Map| {
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        build_display_list(view_of(map, &packs), &look, Lod::FULL, extent(), &Partition::none(), &mut work).unwrap()
    };
    let build_left = |map: &Map, leave: LeaveOut| {
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        build_display_list_leaving_out(view_of(map, &packs), &look, leave, Lod::FULL, extent(), &Partition::none(), &mut work).unwrap()
    };

    // Empty `LeaveOut` equals `build_display_list` exactly.
    let full = build_default(&with_all);
    assert_eq!(build_left(&with_all, LeaveOut::NOTHING), full, "empty LeaveOut matches default");

    // Leaving `id_a` out equals the map without `id_a`, leaving `id_b` and the label untouched.
    let leave_a = LeaveOut::of_objects([id_a, id_a]).unwrap();
    assert_eq!(leave_a.objects(), &[id_a], "deduplicated and sorted");
    let expected = build_default(&without_a);
    let left = build_left(&with_all, leave_a.clone());
    assert_eq!(left, expected, "leaving an object out equals the list of the map without it");
    assert_eq!(drawn(&left).len(), 1, "only the remaining symbol is drawn");
    assert_ne!(left, full, "the left-out symbol really was in the full list");

    // Host and given-coasts lists agree too.
    let cancel = CancelToken::new();
    let brushes = Brushes { packs: &packs, pinned: &[], edge_lod: fantasymapcraft_region::Lod::FULL, compose: Default::default() };
    let lands = GivenLands::new(LandSettings::painted());
    let coasts = GivenCoasts::only_given();
    let host_left = build_host_list_leaving_out(
        view_of(&with_all, &packs),
        &look,
        (&brushes, &lands, &coasts, &leave_a),
        Lod::FULL,
        extent(),
        &Partition::none(),
        &mut Work::new(Budget::default(), &cancel, &NoProgress),
    )
    .unwrap()
    .built;
    let host_without = build_host_list_leaving_out(
        view_of(&without_a, &packs),
        &look,
        (&brushes, &lands, &coasts, &LeaveOut::NOTHING),
        Lod::FULL,
        extent(),
        &Partition::none(),
        &mut Work::new(Budget::default(), &cancel, &NoProgress),
    )
    .unwrap()
    .built;
    assert_eq!(host_left, host_without, "host list leaving out equals host list without the object");
    let given_left = build_display_list_given_leaving_out(
        view_of(&with_all, &packs),
        &look,
        (&coasts, &leave_a),
        Lod::FULL,
        extent(),
        &Partition::none(),
        &mut Work::new(Budget::default(), &cancel, &NoProgress),
    )
    .unwrap();
    let given_without = build_display_list_given_leaving_out(
        view_of(&without_a, &packs),
        &look,
        (&coasts, &LeaveOut::NOTHING),
        Lod::FULL,
        extent(),
        &Partition::none(),
        &mut Work::new(Budget::default(), &cancel, &NoProgress),
    )
    .unwrap();
    assert_eq!(given_left, given_without, "given-coasts list leaving out equals list without the object");

    // Sorted order and cap.
    let pair = LeaveOut::of_objects([id_b, id_a]).unwrap();
    assert_eq!(pair.objects(), &[id_a.min(id_b), id_a.max(id_b)], "sorted in id order");
    let too_many = (1..=(MAX_LEAVE_OUT as u64 + 1)).filter_map(ObjectId::from_raw);
    assert!(matches!(LeaveOut::of_objects(too_many), Err(DeriveError::TooMany { .. })), "refused past MAX_LEAVE_OUT");
}

/// Codex on #888: a standing symbol left out, too large for the list to draw, or painted by no
/// palette, orders the rest as deleting it would. A peak low on the map, a placeholder, then a peak (or a giant) higher up
/// listed last: it must not swap places with the lower one around the placeholder.
#[test]
fn a_standing_symbol_left_out_orders_the_rest_as_deleting_it_would() {
    use fantasymapcraft_derive::{InOrder, LeaveOut, build_display_list_leaving_out};
    let packs = packs_with_bare();
    let look = look(LOOK);
    let mut bk = Bookkeeping::default();
    let base = new_map(&mut bk);
    let (low, _) = place(&base, instance(slot("terrain.peak", 11), -8192, 8192), &mut bk);
    let (between, _) = place(&low, instance(slot("terrain.volcano", 1), 0, 4096), &mut bk);
    let (all, high) = place(&between, instance(slot("terrain.peak", 42), 8192, 0), &mut bk);
    let build = |map: &Map, leave: LeaveOut| {
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let view = View { id: ViewId(1), map, packs: &packs, fonts: fantasymapcraft_derive::Fonts::none(), workers: &InOrder };
        build_display_list_leaving_out(view, &look, leave, Lod::FULL, extent(), &Partition::none(), &mut work).unwrap()
    };
    let left = build(&all, LeaveOut::of_objects([high]).unwrap());
    let without = build(&all.without_object(high).unwrap(), LeaveOut::NOTHING);
    assert_eq!(drawn(&left).len(), 2, "the low peak and the placeholder");
    assert_eq!(left, without, "left out, the high peak still reordered the rest");

    // A symbol too large for the list, higher up and listed last, draws nothing: it orders the
    // rest as no symbol there would (Codex's second look).
    let mut giant = instance(slot("terrain.giant", 0), 8192, 0);
    if let Payload::Instance { xform, .. } = &mut giant.payload {
        xform.scale = MAX_SCALE;
    }
    let (with_giant, _) = place(&between, giant, &mut bk);
    let drawn_with = build(&with_giant, LeaveOut::NOTHING);
    assert_eq!(drawn(&drawn_with).len(), 2, "the giant is not drawn");
    assert_eq!(drawn_with.list, build(&between, LeaveOut::NOTHING).list, "a symbol that is not drawn reordered the rest");

    // A symbol no palette paints, higher up and listed last, draws nothing too (Codex's third
    // look): the look's palette, its pack's and its own colours are read as the drawing reads them.
    let (with_bare, _) = place(&between, instance(slot("terrain.bare", 0), 8192, 0), &mut bk);
    let drawn_bare = build(&with_bare, LeaveOut::NOTHING);
    assert_eq!(drawn(&drawn_bare).len(), 2, "the bare symbol is not drawn");
    assert_eq!(drawn_bare.list, build(&between, LeaveOut::NOTHING).list, "an unpainted symbol reordered the rest");
}

/// #992: an item of a pack version that is not loaded draws from a newer one whose ledger records the same drawing, the map
/// unchanged and that version told; without the record it is a placeholder, and the notice says why.
#[test]
fn an_item_draws_from_a_newer_version_only_when_that_records_the_same_drawing() {
    use fantasymapcraft_pack::Sha256;
    let was = packs().remove(0);
    let made = |version: u32, top: i64, since: &str| {
        let manifest = SYMBOLS_MANIFEST.replace("version = 1", &format!("version = {version}"));
        let peak = peak("peak-a", "terrain.peak", "world", top, 2048);
        let mut ledger = format!("[[earlier]]\nversion = 1\ncontent_hash = \"{}\"\n", Sha256(was.content_hash()));
        let files = [("pack.toml", manifest.as_str(), ""), ("palettes/inks.toml", PALETTE, ""), ("symbols/peak-a.toml", peak.as_str(), since)];
        for (path, text, since) in files {
            ledger += &format!(
                "\n[[entry]]\npath = \"{path}\"\nsha256 = \"{}\"\nlicence = \"CC0-1.0\"\nauthors = [\"FantasyMapCraft contributors\"]\nkind = \"authored\"\nrevision = 1\n{since}receipt = {{ id = 1, on = \"2026-12-22\" }}\nmethod = \"Written for this test\"\n",
                Sha256::of(text.as_bytes())
            );
        }
        let files: Vec<(&str, &[u8])> = files.iter().map(|(p, t, _)| (*p, t.as_bytes())).chain([("ledger.toml", ledger.as_bytes())]).collect();
        Arc::new(Pack::load(&files, &PackLimits::default()).unwrap())
    };
    let next = |since: &str| made(2, 1024, since);
    let mut bk = Bookkeeping::default();
    let map = place(&new_map(&mut bk), instance(pinned(&was, "peak-a"), 0, 0), &mut bk).0;
    let same = build(&map, &[next("since = 1\n")]);
    assert_eq!(drawn(&same), drawn(&build(&map, &[Arc::clone(&was)])));
    // It is told, once for the pack: that the drawing is the same is that pack's own word.
    let told =
        Notice::OtherPackVersion { pack: next("since = 1\n").manifest().name.clone(), named: Content::of(&was), drawn: Content::of(&next("since = 1\n")) };
    assert_eq!(same.notices, [told]);
    let two = place(&map, instance(pinned(&was, "peak-a"), 8192, 0), &mut bk).0;
    assert_eq!(build(&two, &[next("since = 1\n")]).notices, same.notices);
    assert!(build(&two, &[next("since = 1\n"), Arc::clone(&was)]).notices.is_empty(), "the very one is here");
    let unrecorded = build(&map, &[next("")]);
    assert_eq!(drawn(&unrecorded).iter().filter_map(art_id).count(), 0);
    let said = unrecorded.notices.iter().find(|n| matches!(n, Notice::Placeholder { .. })).unwrap().message().english();
    assert!(said.contains("peak-a from package test-symbols version 1") && said.contains("same drawing"), "{said}");
    // Two that both claim it and differ: neither is drawn.
    let claims = build(&map, &[next("since = 1\n"), made(3, 2048, "since = 1\n")]);
    assert_eq!(drawn(&claims).iter().filter_map(art_id).count(), 0);
    let said = claims.notices.iter().find(|n| matches!(n, Notice::Placeholder { .. })).unwrap().message().english();
    assert!(said.contains("disagree"), "{said}");
}

/// Review of #1013: a symbol left out for want of room leaves nothing of it behind. Those after it are drawn, defined and charged
/// for as if it had never been on the map, in no more room than that map's list needs.
#[test]
fn a_symbol_left_out_for_want_of_room_costs_those_after_it_nothing() {
    // A comb of `teeth`, each symbol another shape.
    let comb = |id: &str, teeth: i64| {
        let points: String = (0..teeth).map(|i| format!("[{}, {}], [{}, 3000], ", 16384 - 2 * i, i % 7, 16383 - 2 * i)).collect();
        peak(id, &format!("terrain.{id}"), "world", 2048, 2048)
            .replace("size = [4096, 4096]", "size = [16384, 4096]")
            .replace("fill = [{ outer = [[0, 4096], [4096, 4096], [2048, 0]] }]", &format!("fill = [{{ outer = [[0, 4096], [16384, 4096], {points}] }}]"))
    };
    let files: Vec<(String, String)> =
        (0..6).map(|i| (format!("small{i}"), 500 + i)).chain([("big".to_owned(), 8000)]).map(|(id, n)| (format!("symbols/{id}.toml"), comb(&id, n))).collect();
    let mut all = vec![("pack.toml", SYMBOLS_MANIFEST.as_bytes()), ("palettes/inks.toml", PALETTE.as_bytes())];
    all.extend(files.iter().map(|(name, text)| (name.as_str(), text.as_bytes())));
    let packs = [Arc::new(Pack::load(&all, &PackLimits::default()).unwrap())];
    let mut bk = Bookkeeping::default();
    let mut without = new_map(&mut bk);
    for i in 0..3 {
        without = place(&without, instance(slot(&format!("terrain.small{i}"), 1), 0, i * 4096), &mut bk).0;
    }
    let (mut with, _) = place(&without, instance(slot("terrain.big", 1), 0, 3 * 4096), &mut bk);
    for i in 3..6 {
        let later = instance(slot(&format!("terrain.small{i}"), 1), 0, (i + 1) * 4096);
        (without, with) = (place(&without, later.clone(), &mut bk).0, place(&with, later, &mut bk).0);
    }
    let cancel = CancelToken::new();
    let made = |map: &Map, room: u64| {
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress).in_room(room).leaving_out();
        let view = View { id: ViewId(1), map, packs: &packs, fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder };
        let built = build_display_list(view, &look(LOOK), Lod::FULL, extent(), &Partition::none(), &mut work).unwrap();
        (built, work.room_needed())
    };
    let (alone, needed) = made(&without, u64::MAX);
    assert!(made(&with, u64::MAX).1 > needed + (100 << 10), "the large one needs more than the rest");
    let (part, _) = made(&with, needed);
    assert_eq!(drawn(&alone).len(), 6);
    let ids = |built| drawn(built).iter().map(art_id).collect::<Vec<_>>();
    assert_eq!(ids(&part), ids(&alone));
    assert!(part.list.defs() == alone.list.defs(), "{} symbols defined", part.list.defs().symbols().len());
    let (left, rest): (Vec<_>, Vec<_>) = part.notices.iter().partition(|n| matches!(n, Notice::NoRoom { .. }));
    assert!(matches!(left[..], [Notice::NoRoom { count: 1, .. }]) && rest == alone.notices.iter().collect::<Vec<_>>(), "{:?}", part.notices);
}
