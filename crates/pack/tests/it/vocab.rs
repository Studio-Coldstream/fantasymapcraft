//! The colour-role vocabulary is fixed per mode: a symbol part or a palette names only a role of
//! its own mode, and a name outside the vocabulary is refused, never kept as an unknown role.

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{GridPoint, Polygon, Ring};
use fantasymapcraft_pack::{Geometry, Line, Mode, PackError, PackLimits, PartKind, Role, Symbol, SymbolInfo, SymbolPart, read_palette, read_symbol};

use crate::symbol::{head, info};
use crate::{HILL, PALETTE, basic, edit};

const MODES: [Mode; 3] = [Mode::World, Mode::City, Mode::Battle];

/// A symbol of `mode` whose one part, a line, paints `role`.
fn symbol(mode: Mode, role: Role) -> Result<Symbol, PackError> {
    let tri = Ring::new([(0, 0), (8, 8), (8, 0)].map(|(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap();
    let line = Line::new(vec![GridPoint::new(0, 0), GridPoint::new(8, 8)], false).unwrap();
    let part = SymbolPart { role, kind: PartKind::Ink, geometry: Geometry::Line(line) };
    Symbol::new(SymbolInfo { mode, ..info("x") }, GridPoint::new(8, 8), GridPoint::new(0, 0), Polygon::new(tri, []), vec![part])
}

/// A symbol file of `mode` whose one part paints the role named `role`.
fn symbol_file(mode: &str, role: &str) -> Vec<u8> {
    let head = head(8).replace("mode = \"world\"", &format!("mode = \"{mode}\""));
    format!("{head}[[parts]]\nrole = \"{role}\"\nkind = \"ink\"\nline = {{ points = [[0, 0], [8, 8]] }}\n").into_bytes()
}

#[test]
fn every_part_role_is_in_the_modes_vocabulary() {
    // Every role of a mode's vocabulary is accepted in a symbol of that mode, built or read; every
    // other role is refused, both ways, with the role and the mode named.
    for mode in MODES {
        for &role in Role::ALL {
            let built = symbol(mode, role);
            let read = read_symbol(&symbol_file(mode.id(), role.as_str()), &PackLimits::default());
            if mode.roles().contains(&role) {
                assert_eq!(read.unwrap(), built.unwrap(), "{role} in {mode:?}");
            } else {
                assert_eq!(built, Err(PackError::RoleNotInMode { role: role.as_str(), mode: mode.id() }), "{role} in {mode:?}");
                assert!(matches!(read, Err(PackError::Parse { detail, .. }) if detail.contains(role.as_str())), "{role} in {mode:?}");
            }
        }
    }
    // Each mode has a vocabulary, and no mode's is every role: the check refuses something.
    assert!(MODES.iter().all(|m| !m.roles().is_empty() && m.roles().len() < Role::ALL.len()));

    // The basic pack keeps to it, and moving its hill to a mode without its roles is refused.
    let pack = basic();
    for symbol in pack.symbols() {
        assert!(symbol.parts().iter().all(|p| p.role.is_of(symbol.mode())));
    }
    for palette in pack.palettes() {
        assert!(palette.roles.keys().chain(palette.print.keys()).all(|r| r.is_of(palette.mode)));
    }
    let battle_hill = edit(HILL, "mode = \"world\"", "mode = \"battle\"");
    assert!(matches!(read_symbol(&battle_hill, &PackLimits::default()), Err(PackError::Parse { detail, .. }) if detail.contains("battle")));

    // A palette, too, paints only its mode's roles, in its colours and in its print mapping.
    let door = edit(PALETTE, "[roles]\n", "[roles]\ndoor = \"#2b2724\"\n");
    let door = edit(&door, "[print]\n", "[print]\ndoor = { grey = 40 }\n");
    assert!(matches!(read_palette(&door, &PackLimits::default()), Err(PackError::Parse { detail, .. }) if detail.contains("door")));
}

#[test]
fn an_unknown_role_is_refused() {
    let limits = PackLimits::default();
    assert!(read_symbol(&symbol_file("world", "ink"), &limits).is_ok());
    assert!(read_palette(PALETTE, &limits).is_ok());
    let unknown = PackError::UnknownRole.to_string();
    // Not a role of any mode: misspelt, another case, past the realms, empty.
    for name in ["lava", "Ink", "realm_9", "water-ink", ""] {
        let symbol = read_symbol(&symbol_file("world", name), &limits);
        assert!(matches!(symbol, Err(PackError::Parse { detail, .. }) if detail.contains(&unknown)), "{name:?}");
        let palette = edit(PALETTE, "ink = \"#3b2f22\"", &format!("\"{name}\" = \"#3b2f22\""));
        assert!(matches!(read_palette(&palette, &limits), Err(PackError::Parse { detail, .. }) if detail.contains(&unknown)), "{name:?}");
        let print = edit(PALETTE, "ink = { grey = 26 }", &format!("\"{name}\" = {{ grey = 26 }}"));
        assert!(matches!(read_palette(&print, &limits), Err(PackError::Parse { detail, .. }) if detail.contains(&unknown)), "{name:?}");
    }
    // A role name longer than any is refused unread.
    let long = "a".repeat(10_000);
    assert!(matches!(read_symbol(&symbol_file("world", &long), &limits), Err(PackError::Parse { detail, .. }) if detail.contains("longer than")));
}

/// Battle's palettes paint its props' wood and its cast shadows (D125) and grass (D314); in a Battle palette only
/// the roles drawn translucent by design, the grid and the shadow, take an alpha: any other role
/// painted with one is refused, naming it. World palettes are not held to it.
#[test]
fn only_the_translucent_roles_take_an_alpha() {
    assert!(Role::Wood.is_of(Mode::Battle) && Role::Shadow.is_of(Mode::Battle));
    assert!(Role::Green.is_of(Mode::Battle) && Role::Green.is_of(Mode::City) && !Role::Green.is_of(Mode::World));
    assert!(!Role::Wood.is_of(Mode::World) && !Role::Shadow.is_of(Mode::City));
    let battle = |roles: &str| -> Vec<u8> {
        let print: String = roles.lines().filter_map(|l| l.split_once(" = ")).map(|(r, _)| format!("{r} = {{ grey = 100 }}\n")).collect();
        format!("id = \"battle\"\nname = \"Battle\"\nmode = \"battle\"\n\n[roles]\n{roles}\n[print]\n{print}").into_bytes()
    };
    let read = |bytes: &[u8]| read_palette(bytes, &PackLimits::default());
    assert!(read(&battle("floor = \"#a69e90\"\nwood = \"#7a5236\"\ngrid = \"#00000038\"\nshadow = \"#1a140f59\"\n")).is_ok());
    // Every Battle role: the translucent ones take an alpha, every other takes none. Named here, not
    // asked of `Role::is_translucent`, which the rule itself uses.
    for &role in Mode::Battle.roles() {
        let bytes = battle(&format!("{} = \"#7a523680\"\n", role.as_str()));
        if matches!(role, Role::Grid | Role::Shadow) {
            assert!(read(&bytes).is_ok(), "{role} is translucent by design and takes an alpha");
        } else {
            match read(&bytes) {
                Err(PackError::Parse { detail, .. }) => {
                    assert!(detail.contains(&PackError::OpaqueRole { role: role.as_str() }.to_string()), "{role}: {detail}")
                }
                other => panic!("{role} with an alpha: {other:?}"),
            }
        }
    }
    // The rule is Battle's alone: a World palette may still give a role an alpha (a clear halo,
    // which `derive` judges on what it lets through), so a rule made global fails here.
    let halo = edit(PALETTE, "ink = \"#3b2f22\"", "ink = \"#3b2f2280\"");
    assert!(read(&halo).is_ok(), "a World palette with a translucent colour is refused");
    // And so may a City palette, on any of its roles.
    let city = b"id = \"city\"\nname = \"City\"\nmode = \"city\"\n\n[roles]\nground = \"#d8c49a80\"\n\n[print]\nground = { grey = 200 }\n";
    assert!(read(city).is_ok(), "a City palette with a translucent colour is refused");
}

/// A palette's print mapping gives exactly the roles it paints: a painted role left out of the
/// mapping, or a mapped role it does not paint, is refused naming the role.
#[test]
fn the_print_mapping_covers_exactly_the_painted_roles() {
    let limits = PackLimits::default();
    assert!(read_palette(PALETTE, &limits).is_ok());
    let missing = edit(PALETTE, "ink = { grey = 26 }\n", "");
    match read_palette(&missing, &limits) {
        Err(PackError::Parse { detail, .. }) => {
            assert!(detail.contains(&PackError::PrintMapping { role: "ink" }.to_string()), "{detail}")
        }
        other => panic!("a painted role missing from print: {other:?}"),
    }
    let extra = edit(PALETTE, "[print]\n", "[print]\nrealm_2 = { grey = 100 }\n");
    match read_palette(&extra, &limits) {
        Err(PackError::Parse { detail, .. }) => {
            assert!(detail.contains(&PackError::PrintMapping { role: "realm_2" }.to_string()), "{detail}")
        }
        other => panic!("a mapped role that is not painted: {other:?}"),
    }
}
