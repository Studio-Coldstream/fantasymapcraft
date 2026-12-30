//! The hostile-input sweep of every pack file kind: whatever bytes arrive, reading never panics or
//! hangs, and what is accepted is valid (and, for TOML files, writes back to the same value).

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_pack::{Pack, PackLimits, Sha256, read_border, read_ledger, read_look, read_manifest, read_palette, read_paper, read_recipe, read_symbol};

use crate::{BRUSH, HILL, LEDGER, LOOK, MANIFEST, PALETTE, PAPER, files, ledgered};

macro_rules! toml_sweep {
    ($label:literal, $seed:expr, $read:path) => {
        hammer(&HammerConfig::new($label, 2000), $seed, |bytes| {
            if let Ok(v) = $read(bytes, &PackLimits::default()) {
                assert!(v.validate().is_ok(), "accepted but invalid");
                let again = $read(toml::to_string(&v).unwrap().as_bytes(), &PackLimits::default()).unwrap();
                assert_eq!(again, v, "accepted but does not round-trip");
            }
        });
    };
}

#[test]
fn manifests_from_hostile_bytes_are_refused_or_valid() {
    toml_sweep!("pack manifest", MANIFEST, read_manifest);
}

#[test]
fn looks_from_hostile_bytes_are_refused_or_valid() {
    toml_sweep!("pack look", LOOK, read_look);
}

#[test]
fn palettes_from_hostile_bytes_are_refused_or_valid() {
    toml_sweep!("pack palette", PALETTE, read_palette);
}

#[test]
fn papers_from_hostile_bytes_are_refused_or_valid() {
    toml_sweep!("pack paper", PAPER, read_paper);
}

#[test]
fn borders_from_hostile_bytes_are_refused_or_valid() {
    toml_sweep!("pack title border", crate::borders::BORDER.as_bytes(), read_border);
}

#[test]
fn recipes_from_hostile_bytes_are_refused_or_valid() {
    toml_sweep!("pack brush recipe", BRUSH, read_recipe);
}

#[test]
fn symbols_from_hostile_bytes_are_refused_or_valid() {
    toml_sweep!("pack baked symbol", HILL, read_symbol);
}

/// A whole pack with one file damaged: the manifest (its format gates the looks' coast tables),
/// the look, which the rest refers to, the palette it names,
/// or the symbol whose roles that palette paints. What loads is whole: every reference resolves,
/// in its own mode, and every role is in its mode's vocabulary.
#[test]
fn packs_with_a_hostile_file_are_refused_or_whole() {
    for (path, seed) in [
        ("pack.toml", MANIFEST),
        ("themes/parchment.toml", crate::THEME),
        ("looks/parchment.toml", LOOK),
        ("palettes/parchment.toml", PALETTE),
        ("symbols/hill.toml", HILL),
    ] {
        hammer(&HammerConfig::new(&format!("pack with a hostile {path}"), 1000), seed, move |bytes| {
            let f: Vec<(&str, &[u8])> = files().into_iter().map(|(p, b)| if p == path { (p, bytes) } else { (p, b) }).collect();
            if let Ok(pack) = Pack::load(&f, &PackLimits::default()) {
                for look in pack.looks() {
                    if let Some(id) = &look.theme {
                        assert!(pack.theme(id).expect("dangling theme").modes.contains(&look.mode));
                    }
                    assert!(look.paper.as_ref().is_none_or(|p| pack.paper(p).is_some()), "dangling paper");
                    assert!(look.styles.values().filter_map(|s| s.brush.as_ref()).all(|b| pack.brush(b.as_str()).is_some()), "dangling brush");
                    assert!(pack.manifest().format >= 2 || look.styles.values().all(|s| s.coast.is_none()), "coast in format 1");
                    assert_eq!(look.palette.is_some(), pack.look_palette(look).is_some(), "dangling palette");
                    assert!(pack.look_palette(look).is_none_or(|p| p.mode == look.mode), "palette of another mode");
                }
                for theme in pack.themes() {
                    assert!(theme.validate().is_ok());
                    assert!(theme.modes.iter().all(|m| pack.manifest().modes.contains(m)));
                    for id in theme.slots.values().flat_map(|set| &set.variants) {
                        let symbol = pack.symbol(id).expect("dangling slot symbol");
                        assert!(theme.modes.contains(&symbol.mode()));
                    }
                    for line in theme.lines.values() {
                        assert!(pack.brush(line.brush.as_str()).is_some());
                        assert!(line.stamp.as_ref().is_none_or(|id| pack.symbol(id).is_some()));
                    }
                    assert!(theme.aliases.keys().all(|id| pack.symbol(id).is_none()));
                    if let Some(reference) = &theme.extends {
                        if let Some(key) = &reference.pack {
                            assert!(pack.manifest().dependencies.contains(key));
                        } else {
                            assert!(theme.chain(&pack, &[&pack]).is_ok());
                        }
                    }
                    for reference in theme.treatments.values().chain(theme.fills.values()).chain(theme.ornaments.values().map(|o| &o.preset)) {
                        if let Some(key) = &reference.pack {
                            assert!(pack.manifest().dependencies.contains(key));
                        } else {
                            panic!("loaded theme contains an unsupported local preset reference");
                        }
                    }
                }
                for palette in pack.palettes() {
                    assert!(pack.manifest().modes.contains(&palette.mode));
                    assert!(palette.roles.keys().all(|r| r.is_of(palette.mode) && palette.print(*r).is_some()));
                }
                for symbol in pack.symbols() {
                    assert!(pack.manifest().modes.contains(&symbol.mode()));
                    assert!(symbol.parts().iter().all(|p| p.role.is_of(symbol.mode())));
                }
            }
        });
    }
}

#[test]
fn ledgers_from_hostile_bytes_are_refused_or_valid() {
    toml_sweep!("pack ledger", LEDGER, read_ledger);
    // A derived entry with an input of each kind: a file of the pack and one of the pipeline.
    let derived = crate::edit(
        LEDGER,
        "receipt = { id = 5, on = \"2026-11-25\" }\nmethod = \"Written by hand for the pack crate's tests\"",
        "receipt = { id = 5, on = \"2026-11-25\" }\ntransform = { id = \"palette.print\", version = 1 }\ninputs = [{ path = \"palettes/parchment.toml\", sha256 = \"130548554417d0f4dc5dcd299059d00887c056e5ecb67e84391fb28f0d38b76f\" }, { pipeline = \"pipelines/snapshots/130548554417d0f4dc5dcd299059d00887c056e5ecb67e84391fb28f0d38b76f.toml\", sha256 = \"130548554417d0f4dc5dcd299059d00887c056e5ecb67e84391fb28f0d38b76f\" }]",
    );
    let derived = String::from_utf8(derived).unwrap().replacen(
        "kind = \"authored\"\nrevision = 1\nreceipt = { id = 5",
        "kind = \"derived\"\nrevision = 1\nreceipt = { id = 5",
        1,
    );
    assert!(read_ledger(derived.as_bytes(), &PackLimits::default()).is_ok_and(|l| l.entries.iter().any(|e| e.inputs.as_ref().is_some_and(|i| i.len() == 2))));
    toml_sweep!("pack ledger with pipeline inputs", derived.as_bytes(), read_ledger);
}

/// The whole pack with a damaged ledger: what loads has a ledger listing every other file once,
/// in order, with that file's hash.
#[test]
fn packs_with_a_hostile_ledger_are_refused_or_recorded() {
    hammer(&HammerConfig::new("pack with a hostile ledger.toml", 1000), LEDGER, |bytes| {
        let f: Vec<(&str, &[u8])> = ledgered().into_iter().map(|(p, b)| if p == "ledger.toml" { (p, bytes) } else { (p, b) }).collect();
        if let Ok(pack) = Pack::load(&f, &PackLimits::default()) {
            let ledger = pack.require_ledger().unwrap();
            let mut others: Vec<(&str, &[u8])> = files();
            others.sort_unstable();
            assert_eq!(ledger.entries.len(), others.len());
            for (entry, (path, bytes)) in ledger.entries.iter().zip(others) {
                assert_eq!((entry.path.as_str(), entry.sha256), (path, Sha256::of(bytes)));
            }
        }
    });
}

#[test]
fn themes_from_hostile_bytes_are_refused_or_valid() {
    toml_sweep!("pack theme", crate::THEME, fantasymapcraft_pack::read_theme);
}

#[test]
fn new_reference_tables_from_hostile_bytes_are_refused_or_valid() {
    use fantasymapcraft_pack::{OrnamentClass, OrnamentStyle, PresetRef, ThemeRef};
    let pack = crate::basic();
    let mut theme = fantasymapcraft_pack::read_theme(crate::THEME, &PackLimits::default()).unwrap();
    let reference = PresetRef { pack: Some(pack.key()), id: theme.id.clone() };
    theme.extends = Some(ThemeRef { pack: Some(pack.key()), theme: theme.id.clone() });
    theme.treatments.insert(fantasymapcraft_pack::ItemId::new("treatment").unwrap(), reference.clone());
    theme.fills.insert(fantasymapcraft_pack::ItemId::new("fill").unwrap(), reference.clone());
    theme.ornaments.insert(OrnamentClass::Frame, OrnamentStyle { preset: reference, scale: 1., inset: 2. });
    let bytes = toml::to_string(&theme).unwrap();
    toml_sweep!("pack theme reference tables", bytes.as_bytes(), fantasymapcraft_pack::read_theme);
    let mut manifest = pack.manifest().clone();
    manifest.dependencies.push(fantasymapcraft_pack::PackKey { id: fantasymapcraft_pack::PackId::new("parent").unwrap(), ..pack.key() });
    let bytes = toml::to_string(&manifest).unwrap();
    toml_sweep!("pack dependency table", bytes.as_bytes(), read_manifest);
}

/// A look with every coast part (the fixture's looks carry ripples and hatching, none shallows).
#[test]
fn coast_tables_from_hostile_bytes_are_refused_or_valid() {
    let look = crate::edit(
        LOOK,
        "ripples = {",
        "shallows = { distance = 6.0, bands = 3, opacity = 0.35, colour = \"#9fb8b0\" }\nhatching = { near = 2.0, far = 4.5, spacing = 1.2, jitter = 0.4, pen = { width = 0.2, swell = 0.2, wobble = 0.1, breaks = 0.1 } }\nripples = {",
    );
    toml_sweep!("pack look with every coast part", &look, read_look);
}

/// A second pack whose brush file is damaged, loaded beside the basic pack (CO2 plan §2.1): the
/// basic pack's brush resolves exactly when the second pack does not load, holds the id at another
/// version, or holds byte for byte the same file; otherwise the two are refused as a conflict.
/// Never a panic, and the order of the two never matters.
#[test]
fn a_hostile_duplicate_brush_resolves_or_is_refused_as_a_conflict() {
    use fantasymapcraft_brush_model::{BrushId, BrushRef};
    use fantasymapcraft_pack::{BrushRefusal, resolve_brush};
    // Both ours, for a pack made by others gives a brush only to a map that names it.
    let named = |id: &str| crate::edit(MANIFEST, "id = \"test-basic\"", &format!("id = \"{id}\""));
    let basic = crate::load(&crate::with(&crate::files(), "pack.toml", &named("basic"))).unwrap();
    let manifest = named("other");
    let brush = BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 };
    hammer(&HammerConfig::new("a second pack with a hostile brush", 1000), BRUSH, move |bytes| {
        let other = Pack::load(&[("pack.toml", &manifest), ("brushes/land.fill.toml", bytes)], &PackLimits::default());
        let packs = match other {
            Ok(other) => vec![basic.clone(), other],
            Err(_) => vec![basic.clone()],
        };
        let found = resolve_brush(&[], &packs, &brush);
        let reversed: Vec<Pack> = packs.iter().rev().cloned().collect();
        assert_eq!(found, resolve_brush(&[], &reversed, &brush), "order decided");
        let differs = packs.get(1).and_then(|p| p.brush("land.fill")).is_some_and(|r| r.version == 1) && bytes != BRUSH;
        match found {
            Ok(r) => assert!(!differs && r == basic.brush("land.fill").unwrap(), "resolved though the packs differ, or to another recipe"),
            Err(BrushRefusal::Conflict { packs: named, .. }) => assert!(differs && named.len() == 2),
            Err(e) => panic!("{e:?}"),
        }
    });
}
