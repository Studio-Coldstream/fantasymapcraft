//! The cache: hits exactly when keys are equal, stays within budget, evicts the same way every
//! run; work is charged before it is done.

use std::cell::Cell;
use std::sync::Arc;

use fantasymapcraft_derive::{
    Budget, Cache, CacheBudget, CacheKey, CancelToken, Derivation, DeriveError, DisplayListDerivation, Graph, ListInput, Lod, NoProgress, Partition, Spec,
    Stamp, Stored, View, ViewId, Work,
};
use fantasymapcraft_doc::{Bookkeeping, CoreKind};
use fantasymapcraft_pack::ItemId;

thread_local! {
    static DERIVED: Cell<u64> = const { Cell::new(0) };
}

/// A toy derivation: doubles a value, counting its runs. Its stamps are listed in the order the
/// input gives, to show the key does not depend on it.
struct Double;

struct Toy {
    value: i64,
    stamps_reversed: bool,
}

impl Derivation for Double {
    const SPEC: Spec = Spec { id: "double", version: 1, reads: &[] };
    type Input<'a> = Toy;
    type Output = i64;

    fn stamps(input: &Toy, _work: &mut Work<'_>) -> Result<Vec<Stamp>, DeriveError> {
        let mut s = vec![Stamp::Value { input: "value", value: input.value.into() }, Stamp::Hash { input: "salt", hash: [1; 32] }];
        if input.stamps_reversed {
            s.reverse();
        }
        Ok(s)
    }

    fn derive(input: &Toy, work: &mut Work<'_>) -> Result<i64, DeriveError> {
        work.spend(1)?;
        DERIVED.with(|d| d.set(d.get() + 1));
        Ok(input.value * 2)
    }

    fn bytes(_: &i64) -> Option<u64> {
        Some(8)
    }
}

fn runs() -> u64 {
    DERIVED.with(Cell::get)
}

fn key(value: i64) -> CacheKey {
    CacheKey::new(&Spec { id: "double", version: 1, reads: &[] }, vec![Stamp::Value { input: "value", value: value.into() }]).unwrap()
}

#[test]
fn hits_exactly_when_keys_are_equal() {
    let graph = Graph::new(&[Double::SPEC]).unwrap();
    let mut cache: Cache<i64> = Cache::new(CacheBudget::new(1 << 20, 64).unwrap());
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let before = runs();
    let a = cache.get_or_derive::<Double>(&graph, &Toy { value: 3, stamps_reversed: false }, &mut work).unwrap();
    // The same inputs listed in another order: the same key, so no new run.
    let b = cache.get_or_derive::<Double>(&graph, &Toy { value: 3, stamps_reversed: true }, &mut work).unwrap();
    assert!(Arc::ptr_eq(&a, &b));
    assert_eq!(runs() - before, 1);
    // Another input: another key, derived afresh.
    let c = cache.get_or_derive::<Double>(&graph, &Toy { value: 4, stamps_reversed: false }, &mut work).unwrap();
    assert_ne!(a, c);
    assert_eq!(runs() - before, 2);

    // Another version of the same derivation never reads the old version's entries.
    let v1 = key(5);
    let v2 = CacheKey::new(&Spec { id: "double", version: 2, reads: &[] }, vec![Stamp::Value { input: "value", value: 5 }]).unwrap();
    cache.insert(v1.clone(), Arc::new(10), 8);
    assert!(cache.get(&v1).is_some());
    assert!(cache.get(&v2).is_none());
}

#[test]
fn unregistered_derivations_are_refused() {
    let graph = Graph::new(&[]).unwrap();
    let mut cache: Cache<i64> = Cache::new(CacheBudget::new(64, 4).unwrap());
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let r = cache.get_or_derive::<Double>(&graph, &Toy { value: 1, stamps_reversed: false }, &mut work);
    assert!(matches!(r, Err(DeriveError::Unregistered { .. })));
}

/// A fixed sequence of inserts (with varying sizes) and lookups.
fn replay(cache: &mut Cache<i64>) -> Vec<Stored> {
    let mut out = Vec::new();
    for i in 0..200i64 {
        out.push(cache.insert(key(i), Arc::new(i), (i as u64 * 37) % 300 + 1));
        assert!(cache.bytes() <= cache.budget().max_bytes());
        assert!(cache.len() as u64 <= cache.budget().max_entries());
        // Keep touching an early key, so it stays.
        cache.get(&key(3));
    }
    out
}

#[test]
fn evicts_within_budget_the_same_way_every_time() {
    let budget = CacheBudget::new(20_000, 8).unwrap();
    let (mut a, mut b) = (Cache::new(budget), Cache::new(budget));
    let ra = replay(&mut a);
    assert_eq!(ra, replay(&mut b));
    assert!(ra.iter().any(|s| matches!(s, Stored::Yes { evicted } if *evicted > 0)), "the sequence must overflow the budget");
    assert!(a.eviction_order().eq(b.eviction_order()));
    // The key in use all along survived; the oldest untouched ones did not.
    assert!(a.contains(&key(3)));
    assert!(!a.contains(&key(4)));
    // An output larger than the whole budget is not cached, and evicts nothing.
    let held = a.len();
    assert_eq!(a.insert(key(-1), Arc::new(0), 20_001), Stored::TooLarge);
    assert_eq!(a.len(), held);
}

#[test]
fn work_is_refused_before_it_is_done() {
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::new(10).unwrap(), &cancel, &NoProgress);
    work.spend(10).unwrap();
    assert_eq!(work.spend(1), Err(DeriveError::OverBudget { max: 10 }));
    assert_eq!(work.spent(), 10);
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    cancel.clone().cancel();
    assert_eq!(work.spend(1), Err(DeriveError::Cancelled));
}

#[test]
fn display_list_is_cached_by_content_and_rebuilt_after_an_edit() {
    let mut bk = Bookkeeping::default();
    let map = super::new_map(&mut bk);
    let (map, _) = super::add(&map, CoreKind::WorldLand, super::square(&mut bk, 0, 0, 4096), &mut bk);
    let pack = super::pack();
    let look = ItemId::new("plain").unwrap();
    let graph = Graph::new(&[DisplayListDerivation::SPEC]).unwrap();
    let mut cache = Cache::new(CacheBudget::new(1 << 24, 16).unwrap());
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let partition = Partition::none();
    let input = |map| ListInput {
        view: View { id: ViewId(1), map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
        pack: &pack,
        look: &look,
        lod: Lod::FULL,
        region: super::extent(),
        partition: &partition,
    };

    let first = cache.get_or_derive::<DisplayListDerivation>(&graph, &input(&map), &mut work).unwrap();
    let again = cache.get_or_derive::<DisplayListDerivation>(&graph, &input(&map), &mut work).unwrap();
    assert!(Arc::ptr_eq(&first, &again));

    let (edited, _) = super::add(&map, CoreKind::WorldWater, super::square(&mut bk, 8192, 0, 4096), &mut bk);
    let after = cache.get_or_derive::<DisplayListDerivation>(&graph, &input(&edited), &mut work).unwrap();
    assert!(!Arc::ptr_eq(&first, &after));
    assert_ne!(first.list, after.list);
    // A cached list equals a fresh derivation (HP-11 test 4).
    assert_eq!(*first, super::build(&map, &super::look(super::LOOK)));
}

#[test]
fn the_byte_budget_counts_what_entries_keep_alive() {
    // Outputs that claim no bytes of their own still cost their key and entry, so a small budget
    // holds few of them, whatever the entry cap allows.
    let budget = CacheBudget::new(4096, 1 << 20).unwrap();
    let mut cache: Cache<()> = Cache::new(budget);
    for i in 0..10_000 {
        cache.insert(key(i), Arc::new(()), 0);
        assert!(cache.bytes() <= budget.max_bytes());
    }
    assert!(cache.bytes() > 0);
    assert!((cache.len() as u64) * (std::mem::size_of::<CacheKey>() as u64) <= budget.max_bytes());
    // A key with many stamps costs more than the budget on its own.
    let wide = CacheKey::new(&Double::SPEC, (0..1000).map(|v| Stamp::Value { input: "value", value: v }).collect()).unwrap();
    assert_eq!(cache.insert(wide, Arc::new(()), 0), Stored::TooLarge);

    // A display list's count grows with its content and is never zero.
    let look = super::look(super::LOOK);
    let mut bk = Bookkeeping::default();
    let empty = super::new_map(&mut bk);
    let (one, _) = super::add(&empty, CoreKind::WorldLand, super::square(&mut bk, 0, 0, 4096), &mut bk);
    let (two, _) = super::add(&one, CoreKind::WorldLand, super::square(&mut bk, 8192, 0, 4096), &mut bk);
    let size = |m| DisplayListDerivation::bytes(&super::build(m, &look)).unwrap();
    assert!(size(&empty) > 0);
    assert!(size(&one) > size(&empty));
    assert!(size(&two) > size(&one));
}

#[test]
fn display_list_keys_are_metered_before_they_are_computed() {
    let mut bk = Bookkeeping::default();
    let mut map = super::new_map(&mut bk);
    for i in 0..64 {
        map = super::add(&map, CoreKind::WorldLand, super::square(&mut bk, i * 2048, 0, 1024), &mut bk).0;
    }
    let pack = super::pack();
    let look = ItemId::new("plain").unwrap();
    let partition = Partition::none();
    let input = ListInput {
        view: View { id: ViewId(1), map: &map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
        pack: &pack,
        look: &look,
        lod: Lod::FULL,
        region: super::extent(),
        partition: &partition,
    };
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::new(16).unwrap(), &cancel, &NoProgress);
    assert!(matches!(DisplayListDerivation::stamps(&input, &mut work), Err(DeriveError::OverBudget { .. })));
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    cancel.cancel();
    assert_eq!(DisplayListDerivation::stamps(&input, &mut work), Err(DeriveError::Cancelled));
}

#[test]
fn independent_generation_sources_never_share_an_entry() {
    // The same object edited two ways through two sources of generations (a clone of the
    // bookkeeping, and a fresh one), viewed under the same view id: each gets its own list.
    let look_id = ItemId::new("plain").unwrap();
    let pack = super::pack();
    let graph = Graph::new(&[DisplayListDerivation::SPEC]).unwrap();
    let mut cache = Cache::new(CacheBudget::new(1 << 24, 16).unwrap());
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let partition = Partition::none();
    let mut derive = |map: &fantasymapcraft_doc::Map| {
        let input = ListInput {
            view: View { id: ViewId(7), map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
            pack: &pack,
            look: &look_id,
            lod: Lod::FULL,
            region: super::extent(),
            partition: &partition,
        };
        cache.get_or_derive::<DisplayListDerivation>(&graph, &input, &mut work).unwrap()
    };

    let mut bk = Bookkeeping::default();
    let map = super::new_map(&mut bk);
    let (map, id) = super::add(&map, CoreKind::WorldLand, super::square(&mut bk, 0, 0, 1024), &mut bk);
    let mut clone = bk.clone();
    let a = map.with_object(id, super::square(&mut bk, 0, 0, 2048), &mut bk).unwrap();
    let b = map.with_object(id, super::square(&mut clone, 0, 0, 4096), &mut clone).unwrap();
    let (la, lb) = (derive(&a), derive(&b));
    assert_ne!(la.list, lb.list);
    assert_eq!(*lb, super::build_view(&b, ViewId(7)));

    // Two maps built the same way from fresh bookkeeping (same ids, same generation counts) but
    // with different geometry.
    let build = |side| {
        let mut bk = Bookkeeping::default();
        let map = super::new_map(&mut bk);
        super::add(&map, CoreKind::WorldLand, super::square(&mut bk, 0, 0, side), &mut bk).0
    };
    let (x, y) = (build(1024), build(3072));
    let (lx, ly) = (derive(&x), derive(&y));
    assert_ne!(lx.list, ly.list);
}

#[test]
fn a_change_of_fonts_or_loaded_packs_changes_the_display_lists_key() {
    let mut bk = Bookkeeping::default();
    let map = super::new_map(&mut bk);
    let pack = super::pack();
    let loaded = [Arc::new(super::pack())];
    let look = ItemId::new("plain").unwrap();
    let partition = Partition::none();
    let roman = craft_fonts::LATIN_FONTS.iter().find(|f| f.family == "Source Serif 4" && f.style == "Regular").unwrap();
    let mut fonts = fantasymapcraft_derive::Fonts::new();
    fonts.add_static("Source Serif 4", ItemId::new("1").unwrap(), craft_fonts::embedded(roman).unwrap()).unwrap();
    let key = |packs: &[Arc<fantasymapcraft_pack::Pack>], fonts: &fantasymapcraft_derive::Fonts| {
        let input = ListInput {
            view: View { id: ViewId(1), map: &map, packs, fonts, workers: &fantasymapcraft_derive::InOrder },
            pack: &pack,
            look: &look,
            lod: Lod::FULL,
            region: super::extent(),
            partition: &partition,
        };
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        CacheKey::new(&DisplayListDerivation::SPEC, DisplayListDerivation::stamps(&input, &mut work).unwrap()).unwrap()
    };
    let none = fantasymapcraft_derive::Fonts::none();
    assert_eq!(key(&[], none), key(&[], none), "the same inputs, the same key");
    assert_ne!(key(&[], none), key(&[], &fonts), "faces given change the key: labels draw differently");
    assert_ne!(key(&[], none), key(&loaded, none), "loaded packs change the key: symbols and styles resolve in them");
}

#[test]
fn a_change_of_layer_opacity_changes_the_display_lists_key() {
    let mut bk = Bookkeeping::default();
    let map = super::new_map(&mut bk);
    let layer = map.layer(CoreKind::WorldLand).unwrap().insert_into;
    let faded = map.with_node_opacity(layer, 50).unwrap();
    let pack = super::pack();
    let look = ItemId::new("plain").unwrap();
    let partition = Partition::none();
    let key = |map: &fantasymapcraft_doc::Map| {
        let input = ListInput {
            view: View { id: ViewId(1), map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
            pack: &pack,
            look: &look,
            lod: Lod::FULL,
            region: super::extent(),
            partition: &partition,
        };
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        CacheKey::new(&DisplayListDerivation::SPEC, DisplayListDerivation::stamps(&input, &mut work).unwrap()).unwrap()
    };
    // No object changes generation with the opacity, so only the layer tree's digest can tell.
    assert_ne!(key(&map), key(&faded), "a layer's opacity changes the key: the layer draws fainter");
}

#[test]
fn a_change_of_layer_size_multiplier_changes_the_display_lists_key() {
    let mut bk = Bookkeeping::default();
    let map = super::new_map(&mut bk);
    let layer = map.layer(CoreKind::WorldLand).unwrap().insert_into;
    let faded = map.with_node_size_multiplier(layer, Some(2.0)).unwrap();
    let pack = super::pack();
    let look = ItemId::new("plain").unwrap();
    let partition = Partition::none();
    let key = |map: &fantasymapcraft_doc::Map| {
        let input = ListInput {
            view: View { id: ViewId(1), map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
            pack: &pack,
            look: &look,
            lod: Lod::FULL,
            region: super::extent(),
            partition: &partition,
        };
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        CacheKey::new(&DisplayListDerivation::SPEC, DisplayListDerivation::stamps(&input, &mut work).unwrap()).unwrap()
    };
    // No object changes generation with the size multiplier, so only the layer tree's digest can tell.
    assert_ne!(key(&map), key(&faded), "a layer's size multiplier changes the key: the layer draws larger");
    // Nor does one with what the map lies on, grass or stone, which a Battle map may change from one to the other.
    use fantasymapcraft_doc::{GroundCover, MapSettings};
    let on = |ground| key(&map.with_settings(MapSettings { ground, ..map.settings().clone() }).unwrap());
    let (bare, grass, stone) = (on(None), on(Some(GroundCover::Grass)), on(Some(GroundCover::Stone)));
    assert!(bare != grass && grass != stone && stone != bare);
    // Nor with whether its rocks have height on top.
    let raised = |raised_rocks| key(&map.with_settings(MapSettings { raised_rocks, ..map.settings().clone() }).unwrap());
    assert_ne!(raised(false), raised(true));
}
