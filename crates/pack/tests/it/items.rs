//! A symbol named by its exact drawing (#992): found in a newer version of its pack only when that
//! pack's ledger records that the drawing is the same, whatever the order the packs are loaded in.

use fantasymapcraft_pack::{EarlierVersion, ItemId, Ledger, Pack, PackError, PackLimits, Sha256, read_ledger, resolve_item};

use crate::{HILL, LEDGER, MANIFEST, THEME, edit, files, load, with};

/// The basic pack as one of ours, which may speak for its other versions.
fn basic() -> Pack {
    load(&with(&files(), "pack.toml", &ours())).unwrap()
}

fn ours() -> Vec<u8> {
    edit(MANIFEST, "id = \"test-basic\"", "id = \"basic\"")
}

/// The basic pack at `version` with `hill` as its hill (`None`: another symbol, `knoll`, in its place), its ledger
/// listing `earlier` and the hill's drawing as the same since `since`.
fn version(version: u32, hill: Option<&[u8]>, earlier: &[&Pack], since: Option<u32>) -> Result<Pack, PackError> {
    let manifest = edit(&ours(), "version = 1", &format!("version = {version}"));
    let theme = String::from_utf8(THEME.to_vec()).unwrap().replace("\"hill\"", "\"knoll\"");
    let knoll = edit(HILL, "id = \"hill\"", "id = \"knoll\"");
    let mut files = with(&files(), "pack.toml", &manifest);
    let symbol = if hill.is_some() { "symbols/hill.toml" } else { "symbols/knoll.toml" };
    if hill.is_none() {
        files = with(&files, "themes/parchment.toml", theme.as_bytes());
    }
    files.retain(|(p, _)| *p != "symbols/hill.toml");
    files.push((symbol, hill.unwrap_or(&knoll)));
    let mut ledger: Ledger = read_ledger(LEDGER, &PackLimits::default()).unwrap();
    for entry in &mut ledger.entries {
        if entry.path == "symbols/hill.toml" {
            entry.path = symbol.into();
        }
        entry.sha256 = Sha256::of(files.iter().find(|(p, _)| *p == entry.path).unwrap().1);
        entry.since = since.filter(|_| entry.path.starts_with("symbols/")).map(|v| v.try_into().unwrap());
    }
    ledger.earlier = earlier.iter().map(|p| listed(p)).collect();
    let text = toml::to_string(&ledger).unwrap();
    files.push(("ledger.toml", text.as_bytes()));
    load(&files)
}

/// `pack` as a later ledger lists it.
fn listed(pack: &Pack) -> EarlierVersion {
    EarlierVersion { version: pack.manifest().version.try_into().unwrap(), content_hash: pack.content_hash(), other: Vec::new(), apart: Vec::new() }
}

/// `pack`, a version 2 or later of [`version`]'s making, with `edit` made to its ledger.
fn relisted(of: impl Fn(&mut Ledger), number: u32, hill: &[u8], earlier: &[&Pack], since: Option<u32>) -> Result<Pack, PackError> {
    let manifest = edit(&ours(), "version = 1", &format!("version = {number}"));
    let files = with(&with(&files(), "pack.toml", &manifest), "symbols/hill.toml", hill);
    let mut ledger = version(number, Some(hill), earlier, since)?.ledger().unwrap().clone();
    of(&mut ledger);
    let text = toml::to_string(&ledger).unwrap();
    load(&files.into_iter().chain([("ledger.toml", text.as_bytes())]).collect::<Vec<_>>())
}

fn hill() -> ItemId {
    ItemId::new("hill").unwrap()
}

/// Which version `was`' hill is found in among `loaded`, the same in every order.
fn found(was: &Pack, loaded: &[&Pack]) -> Result<u32, PackError> {
    let asked = |packs: Vec<&Pack>| {
        resolve_item(&was.key(), &hill(), packs).map(|f| {
            assert_eq!(Some(f.symbol), f.pack.symbol(&hill()));
            f.pack.manifest().version
        })
    };
    let first = asked(loaded.to_vec());
    for turn in 1..loaded.len() {
        let mut turned = loaded.to_vec();
        turned.rotate_left(turn);
        assert_eq!(asked(turned.clone()), first);
        turned.reverse();
        assert_eq!(asked(turned), first, "the order loaded decides nothing");
    }
    first
}

#[test]
fn a_newer_version_that_records_the_same_drawing_gives_it() {
    let one = basic();
    let two = version(2, Some(HILL), &[&one], Some(1)).unwrap();
    let three = version(3, Some(HILL), &[&one, &two], Some(1)).unwrap();
    assert_eq!(found(&one, &[&two]), Ok(2));
    assert_eq!(found(&one, &[&two, &three]), Ok(3), "the newest that has it");
    assert_eq!(found(&one, &[&three, &one, &two]), Ok(1), "the exact pack wins");
    let was = resolve_item(&one.key(), &hill(), [&one]).unwrap().symbol;
    assert_eq!(resolve_item(&one.key(), &hill(), [&three]).unwrap().symbol, was, "it is the same drawing");
}

#[test]
fn a_drawing_changed_taken_out_or_not_recorded_is_missing_and_said() {
    let one = basic();
    let changed = edit(HILL, "weight = ", "# drawn anew\nweight = ");
    let missing = |loaded: &[&Pack]| match found(&one, loaded).unwrap_err() {
        PackError::ItemMissing { version: 1, item, others, .. } if item == "hill" => others,
        other => panic!("{other}"),
    };
    let anew = version(2, Some(&changed), &[&one], None).unwrap();
    assert_eq!(missing(&[&anew]), [2]);
    // The same since the changed version, not since the map's.
    assert_eq!(missing(&[&version(3, Some(&changed), &[&one, &anew], Some(2)).unwrap()]), [3]);
    assert_eq!(missing(&[&version(2, None, &[&one], None).unwrap()]), [2]);
    // No record, though the file is the same: another content under the map's version is not the map's.
    let other = version(1, Some(HILL), &[], None).unwrap();
    assert_eq!(missing(&[&version(2, Some(HILL), &[&other], Some(1)).unwrap()]), [2]);
    assert_eq!(missing(&[&other]), [1]);
    assert_eq!(missing(&[]), [0u32; 0]);
    // An older version never stands in for a newer one.
    let two = version(2, Some(HILL), &[&one], Some(1)).unwrap();
    assert!(found(&two, &[&one]).is_err());
    // The exact pack without the symbol: no other version is asked.
    let without = version(2, None, &[&one], None).unwrap();
    let three = version(3, Some(HILL), &[&one, &without], None).unwrap();
    assert!(matches!(found(&without, &[&without, &three]), Err(PackError::NoSymbol { .. })));
}

#[test]
fn a_record_of_earlier_versions_that_cannot_be_is_refused() {
    let one = basic();
    let two = version(2, Some(HILL), &[&one], Some(1)).unwrap();
    assert!(version(2, Some(HILL), &[&two], None).is_err(), "a version is not earlier than itself");
    assert!(version(3, Some(HILL), &[&two, &one], None).is_err(), "out of order");
    assert!(version(3, Some(HILL), &[&two, &two], None).is_err(), "listed twice");
    assert!(version(3, Some(HILL), &[&one], Some(2)).is_err(), "the same since a version not listed");
    let mut ledger = read_ledger(LEDGER, &PackLimits::default()).unwrap();
    ledger.earlier = vec![listed(&one)];
    ledger.entries[0].since = Some(1.try_into().unwrap());
    assert!(!ledger.entries[0].path.starts_with("symbols/") && ledger.validate().is_err(), "only a symbol's drawing is recorded");
}

/// Two contents one version had, one from the middle of a branch with the hill drawn otherwise: the record is each one's own.
#[test]
fn a_record_is_exact_for_each_content_a_version_had() {
    let one = basic();
    let changed = edit(HILL, "weight = 2", "weight = 3");
    let midway = version(2, Some(&changed), &[&one], None).unwrap();
    let two = version(2, Some(HILL), &[&one], Some(1)).unwrap();
    let mut both = [&midway, &two];
    both.sort_by_key(|p| p.content_hash());
    let earlier = [&one, both[0], both[1]];
    let other = |ledger: &mut Ledger, ids: Vec<ItemId>| {
        let at = ledger.earlier.iter().position(|e| e.content_hash == midway.content_hash()).unwrap();
        ledger.earlier[at].other = ids;
    };
    let three = relisted(|l| other(l, vec![hill()]), 3, HILL, &earlier, Some(1)).unwrap();
    assert_eq!((found(&one, &[&three]), found(&two, &[&three])), (Ok(3), Ok(3)));
    assert!(matches!(found(&midway, &[&three]), Err(PackError::ItemMissing { .. })));
    assert!(relisted(|l| other(l, vec![hill(), hill()]), 3, HILL, &earlier, Some(1)).is_err(), "each symbol once");
}

/// Two newer versions that both claim the map's drawing and differ: one of them is wrong, so neither is taken, and it is said.
#[test]
fn two_versions_that_claim_a_drawing_and_differ_are_neither_taken() {
    let one = basic();
    let two = version(2, Some(HILL), &[&one], Some(1)).unwrap();
    let false_claim = version(3, Some(&edit(HILL, "weight = 2", "weight = 3")), &[&one, &two], Some(1)).unwrap();
    let refused = found(&one, &[&two, &false_claim]).unwrap_err();
    assert_eq!(refused, PackError::ItemConflict { id: "basic".into(), item: "hill".into(), versions: vec![2, 3] });
    assert_eq!(found(&one, &[&false_claim, &one, &two]), Ok(1), "the exact pack has no need of them");
}

/// What a pack's own palette paints a symbol's roles with, where a look does not, is part of its drawing; a role it has not is not.
#[test]
fn a_drawing_is_the_same_only_while_its_own_palette_paints_it_alike() {
    let one = basic();
    let mode = one.symbol(&hill()).unwrap().mode();
    let palette = one.symbol_palette(mode).unwrap();
    let used: Vec<_> = one.symbol(&hill()).unwrap().parts().iter().map(|p| p.role).collect();
    let path = format!("palettes/{}.toml", palette.id);
    let path = files().into_iter().map(|(p, _)| p).find(|p| *p == path).unwrap();
    let text = String::from_utf8(files().into_iter().find(|(p, _)| *p == path).unwrap().1.to_vec()).unwrap();
    let painted = |role: &str| {
        let line = text.lines().find(|l| l.starts_with(&format!("{role} = \"#"))).unwrap();
        load(&with(&files(), path, text.replacen(line, &format!("{role} = \"#123456\""), 1).as_bytes())).unwrap()
    };
    let coloured = |r: &&fantasymapcraft_pack::Role| matches!(palette.paint(**r), Some(fantasymapcraft_pack::Paint::Colour(_)));
    let unused = palette.roles.keys().filter(coloured).find(|r| !used.contains(r)).unwrap();
    assert!(one.same_drawing(&painted(unused.as_str()), &hill()));
    assert!(!one.same_drawing(&painted(used[0].as_str()), &hill()));
}

/// The basic pack at `number` with the hill drawn as `hill`, declared to take the place of the hills since version `from` of
/// the packs `earlier`, but not of those `apart` names.
fn anew(number: u32, hill: &[u8], earlier: &[&Pack], from: u32, apart: &[&Pack]) -> Result<Pack, PackError> {
    let own = ItemId::new("hill").unwrap();
    let declare = |l: &mut Ledger| {
        for entry in l.entries.iter_mut().filter(|e| e.path == "symbols/hill.toml") {
            entry.replaces = Some(from.try_into().unwrap());
        }
        for e in l.earlier.iter_mut().filter(|e| apart.iter().any(|p| p.content_hash() == e.content_hash)) {
            e.apart = vec![own.clone()];
        }
    };
    relisted(declare, number, hill, earlier, None)
}

/// A symbol drawn anew stands in for the earlier drawing where its pack declares it, and it is told apart from the same
/// drawing: the exact pack first, then the same drawing, then the newest replacement.
#[test]
fn a_declared_replacement_stands_in_after_the_exact_and_the_same_drawing() {
    let one = basic();
    let (thicker, thickest) = (edit(HILL, "weight = 2", "weight = 3"), edit(HILL, "weight = 2", "weight = 4"));
    let redrawn = |was: &Pack, loaded: &[&Pack]| resolve_item(&was.key(), &hill(), loaded.iter().copied()).unwrap().redrawn;
    let two = anew(2, &thicker, &[&one], 1, &[]).unwrap();
    assert_eq!((found(&one, &[&two]), redrawn(&one, &[&two])), (Ok(2), true));
    assert_eq!((found(&one, &[&two, &one]), redrawn(&one, &[&two, &one])), (Ok(1), false), "the exact pack wins");
    let same = version(2, Some(HILL), &[&one], Some(1)).unwrap();
    let three = anew(3, &thickest, &[&one, &two], 1, &[]).unwrap();
    assert_eq!((found(&one, &[&three, &same]), redrawn(&one, &[&three, &same])), (Ok(2), false), "then the same drawing");
    assert_eq!(found(&one, &[&two, &three]), Ok(3), "drawn anew twice: as it is now");
    assert_eq!(found(&two, &[&three]), Ok(3));
    // A content it is said not to take the place of; and never an older version for a newer.
    let not = anew(3, &thickest, &[&one, &two], 1, &[&one]).unwrap();
    assert!(matches!(found(&one, &[&not]), Err(PackError::ItemMissing { .. })) && found(&two, &[&not]) == Ok(3));
    assert!(found(&three, &[&two]).is_err());
}

/// A record of replacements that cannot be: of a version not listed, of a file that is no symbol, an id twice. And two copies of
/// one version that would each put another drawing in the place of the map's: neither is taken.
#[test]
fn a_replacement_that_cannot_be_is_refused_and_two_that_differ_are_neither_taken() {
    let one = basic();
    let thicker = edit(HILL, "weight = 2", "weight = 3");
    assert!(anew(2, &thicker, &[], 1, &[]).is_err(), "the version it names is not listed");
    assert!(anew(3, &thicker, &[&one], 2, &[]).is_err(), "nor is a later one");
    let twice = |l: &mut Ledger| l.earlier[0].apart = vec![hill(), hill()];
    assert!(relisted(twice, 2, &thicker, &[&one], None).is_err());
    let mut ledger = read_ledger(LEDGER, &PackLimits::default()).unwrap();
    ledger.earlier = vec![listed(&one)];
    ledger.entries[0].replaces = Some(1.try_into().unwrap());
    assert!(!ledger.entries[0].path.starts_with("symbols/") && ledger.validate().is_err());
    let (two, other) = (anew(2, &thicker, &[&one], 1, &[]).unwrap(), anew(2, &edit(HILL, "weight = 2", "weight = 4"), &[&one], 1, &[]).unwrap());
    assert!(matches!(found(&one, &[&two, &other]), Err(PackError::ItemConflict { .. })));
}
