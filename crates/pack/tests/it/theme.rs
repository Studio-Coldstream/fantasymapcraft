//! Original schema fixtures, composed from design 05 §1; no font bytes or external assets.
use crate::{MANIFEST, THEME, basic, edit, files, load, with};
use fantasymapcraft_pack::{ItemId, PackLimits, ThemeRef, read_manifest, read_theme};
fn id(s: &str) -> ItemId {
    ItemId::new(s).unwrap()
}

#[test]
fn renamed_id_resolves_through_the_alias_table() {
    // Without alias traversal, the two-step old name and class mapping cannot find the road.
    let pack = basic();
    let theme = pack.theme(&id("parchment")).unwrap();
    assert_eq!(fantasymapcraft_pack::Theme::resolve_id(&theme.chain(&pack, &[&pack]).unwrap(), &id("older-road")), Some(&id("road")));
    assert!(theme.lines.contains_key(fantasymapcraft_pack::Theme::resolve_id(&theme.chain(&pack, &[&pack]).unwrap(), &id("older-road")).unwrap()));
}
#[test]
fn alias_cycle_is_refused() {
    for extra in ["zz-a = 'zz-b'\nzz-b = 'zz-a'", "zz-a = 'absent'", "road = 'sea-name'"] {
        let bytes = edit(THEME, "[aliases]", &format!("[aliases]\n{extra}"));
        assert!(read_theme(&bytes, &PackLimits::default()).is_err());
    }
}
fn make_child(parent: &fantasymapcraft_pack::PackKey) -> fantasymapcraft_pack::Pack {
    let mut manifest = read_manifest(MANIFEST, &PackLimits::default()).unwrap();
    manifest.id = fantasymapcraft_pack::PackId::new("test-child").unwrap();
    manifest.dependencies = vec![parent.clone()];
    let mut theme = read_theme(THEME, &PackLimits::default()).unwrap();
    theme.extends = Some(ThemeRef { pack: Some(parent.clone()), theme: id("parchment") });
    theme.lines.clear();
    theme.texts.clear();
    theme.aliases.clear();
    theme.line_classes.clear();
    theme.label_classes.clear();
    let manifest = toml::to_string(&manifest).unwrap();
    let theme = toml::to_string(&theme).unwrap();
    load(&with(&with(&files(), "pack.toml", manifest.as_bytes()), "themes/parchment.toml", theme.as_bytes())).unwrap()
}
#[test]
fn extends_is_exact_and_another_version_is_not_substituted() {
    // A version-only or id-only resolver would wrongly accept newer here.
    let parent = basic();
    let child = make_child(&parent.key());
    let theme = child.theme(&id("parchment")).unwrap();
    let newer_bytes = edit(MANIFEST, "version = 1", "version = 2");
    let newer = load(&with(&files(), "pack.toml", &newer_bytes)).unwrap();
    assert!(theme.chain(&child, &[&newer]).is_err());
    let chain = theme.chain(&child, &[&parent]).unwrap();
    assert!(chain[0].lines.is_empty());
    assert!(!chain[1].lines.is_empty());
    let mut wrong_hash = parent.key();
    wrong_hash.content_hash[0] ^= 1;
    assert!(make_child(&wrong_hash).theme(&id("parchment")).unwrap().chain(&child, &[&parent]).is_err());
}
#[test]
fn extends_must_match_the_declared_dependency() {
    let parent = basic();
    let child = make_child(&parent.key());
    let mut manifest = child.manifest().clone();
    manifest.dependencies[0].content_hash[0] ^= 1;
    let manifest = toml::to_string(&manifest).unwrap();
    let theme = toml::to_string(child.theme(&id("parchment")).unwrap()).unwrap();
    assert!(load(&with(&with(&files(), "pack.toml", manifest.as_bytes()), "themes/parchment.toml", theme.as_bytes())).is_err());
}

#[test]
fn undeclared_extends_and_wrong_mode_classes_are_refused() {
    let parent = basic();
    let child = make_child(&parent.key());
    let theme = toml::to_string(child.theme(&id("parchment")).unwrap()).unwrap();
    assert!(load(&with(&files(), "themes/parchment.toml", theme.as_bytes())).is_err());
    assert!(read_theme(&edit(THEME, "road = \"older-road\"", "street = \"older-road\""), &PackLimits::default()).is_err());
}
#[test]
fn style_ranges_and_table_caps_are_checked() {
    // Invalid numbers and over-budget tables must not bypass the checked schemas.
    for (a, b) in [("size = 12.0", "size = nan"), ("dash = [2.0, 1.0]", "dash = [-1.0, 1.0]"), ("fill = \"ink\"", "fill = \"roof_tile\"")] {
        assert!(read_theme(&edit(THEME, a, b), &PackLimits::default()).is_err());
    }
    let mut text = String::from("id='large'\nname='Large'\nmodes=['world']\n[aliases]\n");
    for i in 0..257 {
        text.push_str(&format!("a{i}='road'\n"));
    }
    assert!(read_theme(text.as_bytes(), &PackLimits::default()).is_err());
    assert!(matches!(
        read_theme(b"invalid", &PackLimits { max_toml_bytes: 1, ..PackLimits::default() }),
        Err(fantasymapcraft_pack::PackError::FileTooLarge { .. })
    ));
}

#[test]
fn a_missing_parent_theme_is_reported() {
    // Checking only pack availability would silently skip a missing theme id.
    let parent = basic();
    let mut theme = read_theme(THEME, &PackLimits::default()).unwrap();
    theme.extends = Some(ThemeRef { pack: Some(parent.key()), theme: id("absent") });
    assert!(theme.chain(&parent, &[&parent]).is_err());
    theme.extends = Some(ThemeRef { pack: Some(parent.key()), theme: id("parchment") });
    assert!(theme.chain(&parent, &[&parent]).is_ok());
}

/// A line class must name a line definition and a label class a text definition: the other kind
/// (directly or through an alias) and an absent id are each refused by the class's field.
#[test]
fn line_and_label_classes_require_same_kind_definitions() {
    let limits = PackLimits::default();
    assert!(read_theme(THEME, &limits).is_ok());
    for (from, to, field) in [
        ("road = \"older-road\"", "road = \"sea-name\"", "line class"),
        ("road = \"older-road\"", "road = \"absent\"", "line class"),
        ("sea = \"old-label\"", "sea = \"road\"", "label class"),
        ("sea = \"old-label\"", "sea = \"older-road\"", "label class"),
        ("sea = \"old-label\"", "sea = \"absent\"", "label class"),
    ] {
        let bytes = edit(THEME, from, to);
        match read_theme(&bytes, &limits) {
            Err(fantasymapcraft_pack::PackError::Parse { detail, .. }) => {
                assert!(detail.contains(field), "{from} -> {to}: {detail}")
            }
            other => panic!("{from} -> {to}: {other:?}"),
        }
    }
}

#[test]
fn local_presets_and_parents_resolve_and_missing_targets_fail() {
    use fantasymapcraft_pack::Theme;
    let mut child = read_theme(THEME, &PackLimits::default()).unwrap();
    child.id = id("child");
    child.extends = Some(ThemeRef { pack: None, theme: id("parchment") });
    let bytes = toml::to_string(&child).unwrap();
    let mut f = files();
    f.push(("themes/child.toml", bytes.as_bytes()));
    let pack = load(&f).unwrap();
    let chain = pack.theme(&id("child")).unwrap().chain(&pack, &[&pack]).unwrap();
    assert_eq!(chain.len(), 2);
    assert_eq!(Theme::resolve_id(&chain, &id("older-road")), Some(&id("road")));
    let mut child_first = child.clone();
    child_first.aliases.insert(id("older-road"), id("sea-name"));
    assert_eq!(Theme::resolve_id(&[&child_first, chain[1]], &id("older-road")), Some(&id("sea-name")));
    for (from, to) in [("theme = \"parchment\"", "theme = \"absent\""), ("theme = \"parchment\"", "theme = \"child\"")] {
        let bad = edit(bytes.as_bytes(), from, to);
        assert!(load(&with(&f, "themes/child.toml", &bad)).is_err());
    }
    let mut parent = read_theme(THEME, &PackLimits::default()).unwrap();
    parent.extends = Some(ThemeRef { pack: None, theme: id("child") });
    let parent = toml::to_string(&parent).unwrap();
    assert!(load(&with(&f, "themes/parchment.toml", parent.as_bytes())).is_err());
}

#[test]
fn aliases_cannot_shadow_symbols_outside_slots() {
    let mut theme = read_theme(THEME, &PackLimits::default()).unwrap();
    theme.slots.clear();
    theme.aliases.insert(id("hill"), id("road"));
    let bytes = toml::to_string(&theme).unwrap();
    assert!(load(&with(&files(), "themes/parchment.toml", bytes.as_bytes())).is_err());
}

#[test]
fn look_mode_errors_distinguish_manifest_and_theme() {
    use fantasymapcraft_pack::PackError;
    let mut look = fantasymapcraft_pack::read_look(crate::LOOK, &PackLimits::default()).unwrap();
    look.mode = fantasymapcraft_pack::Mode::City;
    look.styles.clear();
    let look = toml::to_string(&look).unwrap().into_bytes();
    assert!(matches!(load(&with(&files(), "looks/parchment.toml", &look)), Err(PackError::ModeNotDeclared { .. })));
    let manifest = edit(MANIFEST, "modes = [\"world\"]", "modes = [\"world\", \"city\"]");
    assert!(matches!(load(&with(&with(&files(), "looks/parchment.toml", &look), "pack.toml", &manifest)), Err(PackError::BadTheme { .. })));
}

#[test]
fn empty_dependencies_preserve_manifest_serialization() {
    let manifest = read_manifest(MANIFEST, &PackLimits::default()).unwrap();
    let encoded = toml::to_string(&manifest).unwrap();
    assert_eq!(toml::from_str::<toml::Value>(&encoded).unwrap(), toml::from_str::<toml::Value>(std::str::from_utf8(MANIFEST).unwrap()).unwrap());
}

#[test]
fn local_reference_entries_are_not_definitions() {
    use fantasymapcraft_pack::{OrnamentClass, OrnamentStyle, PackError, PresetRef};
    for kind in ["treatment", "fill", "ornament"] {
        for targets in [vec![("x", "x")], vec![("a", "b"), ("b", "a")], vec![("f", "road")], vec![("f", "hill")]] {
            let mut theme = read_theme(THEME, &PackLimits::default()).unwrap();
            for (key, target) in targets {
                let reference = PresetRef { pack: None, id: id(target) };
                match kind {
                    "treatment" => {
                        theme.treatments.insert(id(key), reference);
                    }
                    "fill" => {
                        theme.fills.insert(id(key), reference);
                    }
                    _ => {
                        theme.ornaments.insert(OrnamentClass::Frame, OrnamentStyle { preset: reference, scale: 1., inset: 0. });
                    }
                }
            }
            let bytes = toml::to_string(&theme).unwrap();
            let error = load(&with(&files(), "themes/parchment.toml", bytes.as_bytes())).unwrap_err();
            assert!(matches!(error, PackError::BadTheme { field } if field.starts_with(&format!("local {kind} presets are not defined until "))));
        }
    }
}

#[test]
fn local_inheritance_depth_is_checked_at_load() {
    for depth in [64, 65] {
        let names: Vec<_> = (0..depth).map(|i| format!("themes/t{i}.toml")).collect();
        let themes: Vec<_> = (0..depth)
            .map(|i| {
                let mut theme = read_theme(THEME, &PackLimits::default()).unwrap();
                theme.id = id(&format!("t{i}"));
                theme.extends = (i + 1 < depth).then(|| ThemeRef { pack: None, theme: id(&format!("t{}", i + 1)) });
                toml::to_string(&theme).unwrap()
            })
            .collect();
        let mut f = files();
        f.extend(names.iter().zip(&themes).map(|(name, theme)| (name.as_str(), theme.as_bytes())));
        let result = load(&f);
        if depth == 64 {
            let pack = result.unwrap();
            let chain = pack.theme(&id("t0")).unwrap().chain(&pack, &[]).unwrap();
            assert_eq!(chain.len(), depth);
        } else {
            assert!(result.is_err());
        }
    }
}
