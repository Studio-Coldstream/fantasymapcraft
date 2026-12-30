//! One brush resolver (CO2 plan §2.1): a stroke's brush is found by id **and** version among the
//! loaded packs, the map's pinned packs first, and two packs that define it differently are refused
//! whatever their order.

use std::sync::Arc;

use fantasymapcraft_base::Explain;
use fantasymapcraft_brush_model::{BrushId, BrushRef};
use fantasymapcraft_pack::{BrushRefusal, Pack, PackKey, resolve_brush};

use crate::{BRUSH, MANIFEST, edit, load};

/// A pack `id` at `version` holding one brush file, `land.fill`, with `brush` as its bytes.
fn pack_with(id: &str, version: u32, brush: &[u8]) -> Pack {
    let manifest = edit(MANIFEST, "id = \"test-basic\"", &format!("id = \"{id}\""));
    let manifest = edit(&manifest, "version = 1", &format!("version = {version}"));
    load(&[("pack.toml", &manifest), ("brushes/land.fill.toml", brush)]).unwrap()
}

/// The land brush at `version`, otherwise as the basic pack has it.
fn land_at(version: u32) -> Vec<u8> {
    edit(BRUSH, "id = \"land.fill\"\nversion = 1", &format!("id = \"land.fill\"\nversion = {version}"))
}

/// The land brush at version 1 with a rougher edge than the basic pack's.
fn rougher_land() -> Vec<u8> {
    edit(BRUSH, "amp = { map_units = 0.5 }", "amp = { map_units = 0.75 }")
}

fn land(version: u32) -> BrushRef {
    BrushRef { id: BrushId::new("land.fill").unwrap(), version }
}

#[test]
fn a_later_pack_at_the_right_version_is_found() {
    // The first pack holds the id at another version: it does not hide the later one that has the
    // version asked for.
    let packs = [pack_with("first", 1, &land_at(2)), pack_with("second", 1, BRUSH)];
    let found = resolve_brush(&[], &packs, &land(1)).unwrap();
    assert_eq!(found.version, 1);
    assert!(std::ptr::eq(found, packs[1].brush("land.fill").unwrap()), "the later pack's recipe, at the version asked for");
    assert!(matches!(resolve_brush(&[], &packs, &land(3)), Err(BrushRefusal::Missing { .. })), "no pack has version 3");
}

#[test]
fn a_brush_two_packs_define_differently_is_refused() {
    let packs = [pack_with("plain", 1, BRUSH), pack_with("rough", 1, &rougher_land())];
    let refused = resolve_brush(&[], &packs, &land(1)).unwrap_err();
    let BrushRefusal::Conflict { packs: named, pinned, .. } = &refused else { panic!("{refused:?}") };
    assert!(!pinned);
    assert_eq!(named.len(), 2, "both packs are named");
    let said = refused.message().english();
    assert!(said.contains("plain 1") && said.contains("rough 1") && said.contains("land.fill"), "{said}");
    // Each pack is named with the first four bytes of its content hash, in hex.
    for pack in &packs {
        let prefix: String = pack.content_hash().iter().take(4).map(|b| format!("{b:02x}")).collect();
        assert!(said.contains(&prefix) && said.contains(&format!("({prefix})")), "{said} does not name {prefix}");
    }
}

#[test]
fn byte_equal_duplicates_resolve() {
    let packs = [pack_with("one", 1, BRUSH), pack_with("two", 3, BRUSH)];
    assert_eq!(resolve_brush(&[], &packs, &land(1)).unwrap(), packs[0].brush("land.fill").unwrap());
}

/// Equality is of the brush file's bytes, not of the recipe it parses to: a copy that only adds a
/// comment parses to the same recipe and is still a conflict (two files that differ never pass as
/// one brush).
#[test]
fn duplicates_that_differ_only_in_formatting_are_refused() {
    let mut commented = BRUSH.to_vec();
    commented.extend_from_slice(b"\n# The same brush, copied.\n");
    let packs = [pack_with("one", 1, BRUSH), pack_with("copy", 1, &commented)];
    assert_eq!(packs[0].brush("land.fill").unwrap(), packs[1].brush("land.fill").unwrap(), "the same recipe parsed");
    assert!(matches!(resolve_brush(&[], &packs, &land(1)), Err(BrushRefusal::Conflict { .. })));
}

#[test]
fn pack_order_does_not_change_the_recipe_found() {
    let (a, b, c) = (pack_with("a", 1, &land_at(2)), pack_with("b", 1, BRUSH), pack_with("c", 1, BRUSH));
    let forward = [a.clone(), b.clone(), c.clone()];
    let backward = [c, b, a];
    for version in [1, 2] {
        assert_eq!(resolve_brush(&[], &forward, &land(version)).unwrap(), resolve_brush(&[], &backward, &land(version)).unwrap());
    }
    // A conflict is refused in either order, naming the same packs.
    let rough = pack_with("rough", 1, &rougher_land());
    let one = [forward[1].clone(), rough.clone()];
    let other = [rough, forward[1].clone()];
    assert_eq!(resolve_brush(&[], &one, &land(1)).unwrap_err(), resolve_brush(&[], &other, &land(1)).unwrap_err());
}

#[test]
fn a_pinned_pack_decides_over_unpinned_ones() {
    let (plain, rough) = (pack_with("plain", 1, BRUSH), pack_with("rough", 1, &rougher_land()));
    let rough_key = rough.key();
    let packs = [plain, rough];
    let found = resolve_brush(std::slice::from_ref(&rough_key), &packs, &land(1)).unwrap();
    assert!(std::ptr::eq(found, packs[1].brush("land.fill").unwrap()), "the pinned pack's recipe, though another differs");
    // A pin that names other content than is loaded (another build of the same version) pins nothing, and what calls itself the
    // same is not asked: the other pack gives the brush, and there is no conflict.
    let stale = PackKey { content_hash: [0; 32], ..rough_key };
    assert_eq!(resolve_brush(std::slice::from_ref(&stale), &packs, &land(1)), Ok(packs[0].brush("land.fill").unwrap()));
    let next = [packs[1].clone(), pack_with("rough", 2, BRUSH)];
    assert_eq!(resolve_brush(&[stale], &next, &land(1)), Ok(next[1].brush("land.fill").unwrap()), "the next version, not the copy");
    assert!(matches!(resolve_brush(&[], &packs, &land(1)), Err(BrushRefusal::Conflict { pinned: false, .. })), "with none pinned they differ");
    // A pinned pack without the brush at that version leaves the choice to every loaded pack.
    let other = pack_with("other", 1, &land_at(2));
    let packs = [other.clone(), packs[0].clone()];
    assert!(resolve_brush(&[other.key()], &packs, &land(1)).is_ok());
}

#[test]
fn pinned_packs_that_disagree_are_refused() {
    let (plain, rough) = (pack_with("plain", 1, BRUSH), pack_with("rough", 1, &rougher_land()));
    let pins = [plain.key(), rough.key()];
    let packs = [Arc::new(plain), Arc::new(rough)];
    assert!(matches!(resolve_brush(&pins, &packs, &land(1)), Err(BrushRefusal::Conflict { pinned: true, .. })));
    let reversed = [pins[1].clone(), pins[0].clone()];
    assert_eq!(resolve_brush(&pins, &packs, &land(1)).unwrap_err(), resolve_brush(&reversed, &packs, &land(1)).unwrap_err());
}

/// Without the pinned pack, a brush comes from any of ours that has it; other content under a pinned version gives none. (A pack
/// made by others cannot have a brush: `outside::what_is_not_drawn_is_refused_by_name`.)
#[test]
fn a_brush_comes_from_a_pinned_pack_or_one_of_ours() {
    let pinned = |p: &Pack| [PackKey { version: 1, content_hash: [0; 32], ..p.key() }];
    let missing = |pins: &[PackKey], p: &Pack| matches!(resolve_brush(pins, std::slice::from_ref(p), &land(1)), Err(BrushRefusal::Missing { .. }));
    let (next, copy) = (pack_with("ours", 2, BRUSH), pack_with("ours", 1, BRUSH));
    assert!(!missing(&pinned(&next), &next) && missing(&pinned(&copy), &copy));
}
