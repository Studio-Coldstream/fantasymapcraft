//! `packtool check palette` (R4 plan §3.7.3, E7): the committed themes keep every relation, and
//! each relation has a fixture that breaks it, and only it (as `check`'s E6 tests do).

use fantasymapcraft_pack::{Colour, Paint, Role};
use packtool::palette::{self, Finding, Relation, View};
use packtool::policy::Repo;

const THEMES: [&str; 5] = ["parchment", "market-town", "stone-and-timber", "pencil", "marker"];

fn theme_bytes(id: &str) -> Vec<u8> {
    let repo = Repo::here().unwrap();
    repo.read(&palette::theme_path(id).unwrap(), palette::MAX_THEME_BYTES).unwrap().unwrap()
}

/// The theme `id`'s file, changed by `edit`.
fn theme(id: &str, edit: impl FnOnce(&mut toml::Table)) -> Vec<u8> {
    let mut table: toml::Table = std::str::from_utf8(&theme_bytes(id)).unwrap().parse().unwrap();
    edit(&mut table);
    toml::to_string(&table).unwrap().into_bytes()
}

fn parchment(edit: impl FnOnce(&mut toml::Table)) -> Vec<u8> {
    theme("parchment", edit)
}

fn roles(t: &mut toml::Table) -> &mut toml::Table {
    t["palette"]["roles"].as_table_mut().unwrap()
}

fn print(t: &mut toml::Table) -> &mut toml::Table {
    t["palette"]["print"].as_table_mut().unwrap()
}

fn oklab(l: f64, a: f64, b: f64) -> toml::Value {
    let mut t = toml::Table::new();
    t.insert("oklab".into(), toml::Value::Array(vec![l.into(), a.into(), b.into()]));
    toml::Value::Table(t)
}

fn findings(bytes: &[u8]) -> Vec<Finding> {
    let p = palette::palettes(bytes).unwrap();
    palette::check(&p.colour, p.print.as_ref())
}

/// There is a finding, and every finding is of `relation` (and `view`, when given) and names `role`.
fn only(found: &[Finding], relation: Relation, view: Option<View>, role: Role) {
    assert!(!found.is_empty(), "nothing broke \"{}\"", relation.name());
    for f in found {
        assert!(f.relation == relation && f.roles.contains(&role), "an unrelated finding: {f}");
        if view.is_some() {
            assert_eq!(f.view, view, "{f}");
        }
    }
}

/// `only`, and every finding is of the palette `palette`.
fn only_in(found: &[Finding], relation: Relation, role: Role, palette: &str) {
    only(found, relation, None, role);
    assert!(found.iter().all(|f| f.palette == palette), "{:#?}", found.iter().map(ToString::to_string).collect::<Vec<_>>());
}

#[test]
fn the_committed_themes_keep_every_relation() {
    for id in THEMES {
        let p = palette::load(&Repo::here().unwrap(), id).unwrap();
        let found = palette::check(&p.colour, p.print.as_ref());
        assert!(found.is_empty(), "{id}: {:#?}", found.iter().map(ToString::to_string).collect::<Vec<_>>());
    }
}

#[test]
fn each_relation_has_a_fixture_that_breaks_it_and_only_it() {
    // A role of the vocabulary left unpainted.
    let bytes = parchment(|t| {
        roles(t).remove("forest_shade");
        print(t).remove("forest_shade");
    });
    only(&findings(&bytes), Relation::Coverage, None, Role::ForestShade);

    // A darker forest: names crossing it fall below 4.5:1 without a halo (the halo still holds).
    let bytes = parchment(|t| {
        roles(t).insert("forest".into(), oklab(0.585, -0.0407, 0.0638));
    });
    only(&findings(&bytes), Relation::Label, None, Role::Forest);

    // A paper too dark to halo the water names, though ink still reads on it.
    let bytes = parchment(|t| {
        roles(t).insert("paper".into(), oklab(0.80, 0.0013, 0.0404));
    });
    only(&findings(&bytes), Relation::Halo, None, Role::Paper);

    // A town colour too pale to find on the land.
    let bytes = parchment(|t| {
        roles(t).insert("settlement".into(), oklab(0.75, 0.075, 0.05));
    });
    only(&findings(&bytes), Relation::Control, None, Role::Settlement);

    // A realm whose band, as drawn over its area over the land, is apart from the others in every
    // view but one.
    for (view, lab) in [(View::Protan, (0.788, -0.107, -0.096)), (View::Deutan, (0.867, -0.14, 0.035)), (View::Tritan, (0.833, -0.051, 0.155))] {
        let bytes = parchment(|t| {
            roles(t).insert("realm_8".into(), oklab(lab.0, lab.1, lab.2));
        });
        only(&findings(&bytes), Relation::Separation, Some(view), Role::Realm8);
    }

    // Two realms printing alike; mountain shade too near the land's grey.
    let bytes = parchment(|t| {
        print(t)["realm_2"]["pattern"] = "border-dash".into();
    });
    only(&findings(&bytes), Relation::Print, None, Role::Realm2);
    let bytes = parchment(|t| {
        print(t)["shade"]["grey"] = 245.into();
    });
    only(&findings(&bytes), Relation::Print, None, Role::Shade);

    // The print greys: a forest printed so dark that names crossing it fall below 4.5:1 there,
    // while the colours still hold.
    let bytes = parchment(|t| {
        print(t)["forest"]["grey"] = 120.into();
    });
    only_in(&findings(&bytes), Relation::Label, Role::Forest, "parchment-print");

    // Market Town: a slate roof too pale to find on the ground and the street.
    let bytes = theme("market-town", |t| {
        roles(t).insert("roof_slate".into(), oklab(0.66, -0.0104, -0.0193));
    });
    only(&findings(&bytes), Relation::Control, None, Role::RoofSlate);

    // Stone and Timber: a trap mark too pale to find on either floor.
    let bytes = theme("stone-and-timber", |t| {
        roles(t).insert("accent".into(), oklab(0.55, 0.085, 0.049));
    });
    only(&findings(&bytes), Relation::Control, None, Role::Accent);
}

#[test]
fn an_alpha_is_refused_on_every_role_not_drawn_translucent_by_design() {
    for role in ["ground", "paper", "forest", "realm_1"] {
        let bytes = parchment(|t| {
            roles(t)[role].as_table_mut().unwrap().insert("alpha".into(), 0.05.into());
        });
        assert!(palette::palettes(&bytes).is_err(), "{role} took an alpha");
    }
    // The grid, quiet by design, keeps its.
    assert!(palette::palettes(&theme_bytes("stone-and-timber")).is_ok());
}

#[test]
fn what_is_shown_not_held_is_listed_with_its_numbers() {
    let p = palette::palettes(&theme_bytes("parchment")).unwrap();
    let shown = palette::not_held(&p.colour, p.print.as_ref());
    for what in ["forest_shade", "realm areas", "marks such as settlement", "print"] {
        assert!(shown.iter().any(|n| n.what.contains(what)), "{what} is not listed: {shown:#?}");
    }
    assert!(shown.iter().all(|n| n.measured.chars().any(|c| c.is_ascii_digit())), "{shown:#?}");
    // A held relation is never also listed: the held label surfaces pass.
    assert!(palette::check(&p.colour, p.print.as_ref()).is_empty());
}

/// Each role of Parchment's Print palette resolved as derive resolves it today (a colour as
/// itself; a realm's pattern as its stand-in, `FALLBACK_REALMS`; any other pattern as not drawn):
/// a role listed as not yet grey is exactly one derive does not draw grey now, and every other
/// role is drawn grey. When #216 lands, the listed roles resolve grey and this test changes with it.
#[test]
fn every_print_role_is_drawn_grey_or_listed_as_not_yet_grey() {
    let p = palette::palettes(&theme_bytes("parchment")).unwrap();
    let print = p.print.as_ref().unwrap();
    let listed: Vec<Role> = palette::not_held(&p.colour, Some(print)).into_iter().filter(|n| n.what == "print").flat_map(|n| n.roles).collect();
    let realms = [Role::Realm1, Role::Realm2, Role::Realm3, Role::Realm4, Role::Realm5, Role::Realm6, Role::Realm7, Role::Realm8];
    let mut not_grey = Vec::new();
    for (&role, paint) in &print.roles {
        let drawn = match paint {
            Paint::Colour(c) => Some(*c),
            Paint::Pattern(_) => realms.iter().position(|r| *r == role).map(|i| fantasymapcraft_derive::build::FALLBACK_REALMS[i]),
        };
        if !drawn.is_some_and(|Colour([r, g, b, _])| r == g && g == b) {
            not_grey.push(role);
        }
    }
    assert!(!not_grey.is_empty(), "every Print role is drawn grey: #216 has landed; hold it");
    assert_eq!(listed, not_grey, "the roles listed as not yet grey are not the ones derive draws in colour or not at all");
}

#[test]
fn an_authored_colour_outside_srgb_is_refused() {
    let bytes = parchment(|t| {
        roles(t).insert("sea".into(), oklab(0.84, -0.4, 0.0));
    });
    assert!(palette::palettes(&bytes).is_err());
}

#[test]
fn the_sheet_draws_each_theme_and_counts_what_breaks() {
    for id in THEMES {
        let p = palette::palettes(&theme_bytes(id)).unwrap();
        assert_eq!(packtool::palette_sheet::build(&p).unwrap().findings, 0, "{id}");
    }
    let broken = palette::palettes(&parchment(|t| {
        roles(t).insert("settlement".into(), oklab(0.70, 0.075, 0.05));
    }))
    .unwrap();
    assert!(packtool::palette_sheet::build(&broken).unwrap().findings > 0);
}

/// A fixture repository holding the committed Parchment theme file (with `edit` applied), and
/// its pack folder with `pack.toml` only.
fn palette_repo(test: &str, edit: impl FnOnce(&mut toml::Table)) -> crate::records::Fixture {
    let f = crate::records::fresh(test);
    std::fs::remove_file(f.pack_file("palettes/parchment.toml")).unwrap();
    let themes = f.path("pipelines/themes/parchment");
    std::fs::create_dir_all(&themes).unwrap();
    std::fs::write(themes.join("theme.toml"), parchment(edit)).unwrap();
    f
}

fn accept_palettes(f: &crate::records::Fixture, registry: &packtool::ledger::Registry) -> Result<packtool::accept::Accepted, packtool::Error> {
    packtool::accept::palettes(&f.repo, registry, &f.pack, "parchment", 7, &crate::records::approval("coordinator"))
}

/// #227: a theme's palettes join its pack as derived files, the Colour palette by `palette.srgb`
/// from the theme's palette snapshot (a pipeline input), the Print palette by `palette.print`
/// from that; they are the palettes `check palette` measures, and they rebuild from the record,
/// not from the editable theme file.
#[test]
fn a_themes_palettes_join_its_pack_derived_from_its_palette_snapshot() {
    use packtool::ledger::Registry;
    use packtool::receipt::Identity;
    use packtool::rules::Rule;
    let f = palette_repo("srgb-pack", |_| {});
    accept_palettes(&f, &Registry::builtin()).unwrap();
    f.authored("pack.toml", "coordinator").unwrap();
    f.build().unwrap();
    let checked = f.check();
    assert!(checked.passed(), "{}", checked.lines().join("\n"));

    let measured = palette::load(&f.repo, "parchment").unwrap();
    for (file, palette) in [("palettes/parchment.toml", &measured.colour), ("palettes/parchment-print.toml", measured.print.as_ref().unwrap())] {
        assert_eq!(std::fs::read(f.pack_file(file)).unwrap(), toml::to_string(palette).unwrap().into_bytes(), "{file} is not what check palette measured");
    }
    let approvals = f.approvals();
    let Identity::Derived { transform, inputs, .. } = &approvals.newest("palettes/parchment.toml").unwrap().identity else { panic!("not derived") };
    assert_eq!(transform.as_str(), "palette.srgb");
    let snapshot = inputs[0].pipeline.clone().expect("the Colour palette's input is a pipeline file");
    assert!(snapshot.starts_with("pipelines/snapshots/"), "{snapshot}");
    assert_eq!(fantasymapcraft_pack::Sha256::of(&std::fs::read(f.path(&snapshot)).unwrap()), inputs[0].sha256);
    let Identity::Derived { inputs, .. } = &approvals.newest("palettes/parchment-print.toml").unwrap().identity else { panic!("not derived") };
    assert_eq!(inputs[0].path.as_deref(), Some("palettes/parchment.toml"));

    // The theme file changes: the pack still rebuilds from its snapshot (R4 plan §3.3).
    f.edit("pipelines/themes/parchment/theme.toml", |t| t.replace("[0.2048, 0.0084, 0.0269]", "[0.21, 0.0084, 0.0269]"));
    assert_ne!(palette::load(&f.repo, "parchment").unwrap().colour, measured.colour);
    f.build().unwrap();

    // A conversion that now gives other bytes under the same version is refused (rule 6).
    fn otherwise(output: &str, inputs: &[(&str, &[u8])]) -> Result<Vec<u8>, packtool::Error> {
        let made = (packtool::transform::PALETTE_SRGB.run)(output, inputs)?;
        Ok(String::from_utf8(made).unwrap().replacen("#efe3c6", "#efe3c7", 1).into_bytes())
    }
    let changed = packtool::transform::Transform { run: otherwise, ..packtool::transform::PALETTE_SRGB };
    let registry = Registry { generators: Vec::new(), transforms: vec![changed, packtool::transform::PALETTE_PRINT] };
    let found = crate::records::refusals(packtool::ledger::build(&f.repo, &registry, &f.pack, None));
    assert!(found.iter().all(|r| r.rule == Rule::Rebuild && r.subject == "palettes/parchment.toml"), "{found:#?}");
    assert!(!found.is_empty());

    // The snapshot changed in place, or gone: the palette no longer rebuilds from its record.
    let kept = std::fs::read(f.path(&snapshot)).unwrap();
    std::fs::write(f.path(&snapshot), [kept.as_slice(), b"# touched\n"].concat()).unwrap();
    assert!(crate::records::has(&crate::records::refusals(f.build()), Rule::Binding, "palettes/parchment.toml"));
    std::fs::remove_file(f.path(&snapshot)).unwrap();
    assert!(crate::records::has(&crate::records::refusals(f.build()), Rule::Rebuild, "palettes/parchment.toml"));
}

/// A pipeline input is read through the input checks: one outside the policy's input roots is
/// refused (rule 8), whatever its hash.
#[test]
fn a_pipeline_input_outside_the_input_roots_is_refused() {
    use packtool::rules::Rule;
    let f = palette_repo("srgb-roots", |_| {});
    accept_palettes(&f, &packtool::ledger::Registry::builtin()).unwrap();
    let approvals = std::fs::read_to_string(f.path("pipelines/approvals/test-records.toml")).unwrap();
    let start = approvals.find("pipelines/snapshots/").unwrap();
    let snapshot = &approvals[start..start + "pipelines/snapshots/".len() + 64 + ".toml".len()];
    f.edit("pipelines/approvals/test-records.toml", |t| t.replace(snapshot, "pipelines/policy.toml"));
    let found = crate::records::refusals(f.build());
    assert!(found.iter().any(|r| r.rule == Rule::Inputs && r.subject == "pipelines/policy.toml"), "{found:#?}");
}

/// Only palettes that keep `check palette`'s relations (E7) are accepted into a pack: nothing is
/// written otherwise.
#[test]
fn palettes_that_break_a_relation_are_not_accepted() {
    let f = palette_repo("srgb-e7", |t| {
        roles(t).insert("ink".into(), oklab(0.8, 0.0084, 0.0269));
    });
    match accept_palettes(&f, &packtool::ledger::Registry::builtin()) {
        Err(packtool::Error::Broken(why)) => assert!(why.contains("relation"), "{why}"),
        other => panic!("expected the palettes refused, got {other:?}"),
    }
    assert!(!f.pack_file("palettes").read_dir().unwrap().any(|_| true), "a palette was written");
    assert!(!f.path("pipelines/approvals/test-records.toml").exists() && !f.path("pipelines/snapshots").exists());
}

/// Battle's wood and shadow (D125): a prop's wood is held apart from the planks, flagstones and grass,
/// grass from every floor, and a cast shadow from each floor it darkens, in every view and in print (grass and timber, to who sees no
/// red or no green, by the tufts and the boards alone: D327, and only while each has a pattern of its own); and only the
/// translucent roles take an alpha. Each broken alone is found, naming its role.
#[test]
fn battle_wood_and_shadow_are_held_apart_from_the_floors() {
    let roles_of = |t: &mut toml::Table| t["palette"]["roles"].as_table_mut().unwrap().clone();
    let st = |edit: &dyn Fn(&mut toml::Table)| theme("stone-and-timber", |t| edit(t));
    assert!(findings(&st(&|_| {})).is_empty());
    // Wood the planks' own colour.
    let same = st(&|t| {
        let planks = roles_of(t)["planks"].clone();
        roles(t).insert("wood".into(), planks);
    });
    only(&findings(&same), Relation::Separation, None, Role::Wood);
    // A shadow too faint to darken a floor.
    let faint = st(&|t| {
        roles(t)["shadow"].as_table_mut().unwrap().insert("alpha".into(), toml::Value::Float(0.02));
    });
    only(&findings(&faint), Relation::Separation, None, Role::Shadow);
    // Grass and timber of one print pattern: told apart in neither view without red or green, nor in print.
    let plain = st(&|t| {
        t["palette"]["print"]["green"].as_table_mut().unwrap().insert("pattern".into(), "planks".into());
    });
    let found = findings(&plain);
    let views: Vec<_> = found.iter().filter(|f| f.relation == Relation::Separation).map(|f| f.view).collect();
    assert_eq!(views, [Some(View::Protan), Some(View::Deutan)], "{found:?}");
    assert!(found.iter().any(|f| f.relation == Relation::Print) && found.iter().all(|f| f.roles == [Role::Planks, Role::Green]), "{found:?}");
    // Grass of the timber's own colour: its tufts do not excuse it to who sees all colours.
    let brown = st(&|t| {
        let planks = roles_of(t)["planks"].clone();
        roles(t).insert("green".into(), planks);
    });
    assert!(findings(&brown).iter().any(|f| f.view == Some(View::Normal) && f.roles == [Role::Planks, Role::Green]));
    // Grass as light as the flagstones (D314): who sees no red or no green takes it for them.
    let pale = st(&|t| {
        roles(t).insert("green".into(), oklab(0.7, -0.04, 0.055));
    });
    let found: Vec<Finding> = findings(&pale).into_iter().filter(|f| f.relation != Relation::Print).collect();
    only(&found, Relation::Separation, None, Role::Green);
    assert!(found.iter().all(|f| f.view != Some(View::Normal)), "told apart by who sees all colours");
    // Wood painted translucent: refused when the palette is made.
    let see_through = st(&|t| {
        roles(t)["wood"].as_table_mut().unwrap().insert("alpha".into(), toml::Value::Float(0.5));
    });
    assert!(palette::palettes(&see_through).is_err());
}
