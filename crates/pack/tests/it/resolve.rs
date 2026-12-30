//! Exact resolution (architecture §6.4): only the pack with the recorded id, version and content
//! resolves; anything else is reported with the versions that are there, never substituted.

use fantasymapcraft_pack::{PackError, PackKey, resolve};

use crate::{LOOK, MANIFEST, basic, edit, files, load, with};

#[test]
fn the_exact_pack_resolves() {
    let pack = basic();
    let other = load(&with(&files(), "pack.toml", &edit(MANIFEST, "id = \"test-basic\"", "id = \"test-other\""))).unwrap();
    let found = resolve(&pack.key(), [&other, &pack]).unwrap();
    assert_eq!(found.key(), pack.key());
}

#[test]
fn other_content_under_the_same_version_is_refused() {
    let pack = basic();
    let changed_look = edit(LOOK, "#d8c49a", "#d8c49b");
    let changed = load(&with(&files(), "looks/parchment.toml", &changed_look)).unwrap();
    assert_eq!(changed.key().version, pack.key().version);
    assert_ne!(changed.content_hash(), pack.content_hash());

    let err = resolve(&pack.key(), [&changed]).unwrap_err();
    assert_eq!(err, PackError::Missing { id: "test-basic".into(), version: 1, others: vec![1] });
}

#[test]
fn another_version_is_offered_not_substituted() {
    let pack = basic();
    let newer = load(&with(&files(), "pack.toml", &edit(MANIFEST, "version = 1", "version = 2"))).unwrap();
    let err = resolve(&pack.key(), [&newer]).unwrap_err();
    assert!(matches!(err, PackError::Missing { others, .. } if others == [2]));

    let wrong_version = PackKey { version: 3, ..pack.key() };
    assert!(resolve(&wrong_version, [&pack, &newer]).is_err());
}

#[test]
fn the_content_hash_names_content_not_order() {
    let pack = basic();
    let mut reversed = files();
    reversed.reverse();
    assert_eq!(load(&reversed).unwrap().content_hash(), pack.content_hash());

    // A byte moved from the end of one file to the start of the next in path order changes the
    // hash, though all the bytes in order are the same.
    let look_longer = [LOOK, b"\n"].concat();
    let manifest_longer = [b"\n", MANIFEST].concat();
    let a = load(&with(&files(), "looks/parchment.toml", &look_longer)).unwrap();
    let b = load(&with(&files(), "pack.toml", &manifest_longer)).unwrap();
    assert_ne!(a.content_hash(), b.content_hash());
}
