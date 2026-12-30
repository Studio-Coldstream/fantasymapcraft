//! Pack format 3 (docs/pack-format.md): what a pack made by others may be, and that it is refused for what it may not by a word that says
//! what.

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_pack::outside::check_pack_id;
use fantasymapcraft_pack::{ItemId, Mode, Pack, PackError, PackId, PackLimits, Role, SlotId, head, resolve_item};

use crate::{MANIFEST, edit, files, load, with};

pub const PACK: &str = r#"
format = 3
id = "anna.desert"
version = 2
name = "Öken 砂漠"
authors = ["Anna"]
licence = "CC0-1.0"
made = "hand"
note = "With a brush pen."
modes = ["world"]
area_slots = ["terrain.dune"]
symbol_palettes = { world = "symbols" }

[sizes]
"terrain.dune" = 150

[slot_names."terrain.dune"]
name = "Dune"
words = ["sand"]
"#;

pub const DUNE: &str = r#"
id = "terrain.dune.1"
mode = "world"
slot = "terrain.dune"
weight = 1
view = "oblique"
size = [4096, 2048]
anchor = [2048, 2048]
default_size = 1024
footprint = { outer = [[0, 1024], [0, 2048], [4096, 2048], [4096, 1024]] }

[[parts]]
role = "ground"
kind = "fill"
fill = [{ outer = [[0, 2048], [4096, 2048], [2048, 0]] }]

[[parts]]
role = "shade"
kind = "shade"
fill = [{ outer = [[2048, 0], [3072, 2048], [4096, 2048]] }]
"#;

pub const PALETTE: &str = r##"
id = "symbols"
name = "Desert"
mode = "world"
roles = { ground = "#d8c49a", shade = "stipple", ink = "#1f1508" }
print = { ground = { grey = 255 }, shade = { grey = 200, pattern = "stipple" }, ink = { grey = 0 } }
"##;

const LOOK: &str = r##"
id = "dusk"
name = "Dusk"
mode = "world"
palette = "symbols"
theme = "letters"
filled_by = "world-parchment"

[styles."world.land"]
fill = "#e3c58f"
"##;

const THEME: &str = r#"
id = "letters"
name = "Letters"
modes = ["world"]
label_classes = { realm = "names.realm" }

[slots."terrain.hill"]
variants = ["terrain.dune.1"]

[texts."names.realm"]
fonts = [{ sha256 = "130548554417d0f4dc5dcd299059d00887c056e5ecb67e84391fb28f0d38b76f", family = "Some Serif", version = "1" }]
size = 12
case = "preserve"
spacing = 0
fill = "ink"
halo_width = 0
"#;

const PAPER: &str = r#"
id = "old"
name = "Old sheet"
recipe_version = 10
params = { age = 0.7, edge_jaggedness = 0.3, edge_wear = 0.2, stains = 0, foxing = 0, burn = 0, tint = 1, grain = 0.3, folds = { cols = 2, rows = 1 } }
"#;

/// Every kind of file but a history.
pub const FILES: [(&str, &str); 6] = [
    ("looks/dusk.toml", LOOK),
    ("pack.toml", PACK),
    ("palettes/symbols.toml", PALETTE),
    ("papers/old.toml", PAPER),
    ("symbols/terrain.dune.1.toml", DUNE),
    ("themes/letters.toml", THEME),
];

fn read(files: &[(&str, &str)]) -> Result<Pack, PackError> {
    load(&files.iter().map(|(p, t)| (*p, t.as_bytes())).collect::<Vec<_>>())
}

/// [`FILES`] with `from` made `to` in the file at `path`.
fn changed(path: &str, from: &str, to: &str) -> Result<Pack, PackError> {
    let mut files = FILES.map(|(p, t)| (p, t.to_owned()));
    let (_, text) = files.iter_mut().find(|(p, _)| *p == path).unwrap();
    assert!(text.contains(from), "{path} has no {from}");
    *text = text.replacen(from, to, 1);
    read(&files.each_ref().map(|(p, t)| (*p, t.as_str())))
}

fn item(id: &str) -> ItemId {
    ItemId::new(id).unwrap()
}

#[test]
fn a_pack_made_by_others_is_read_with_all_it_says_of_itself() {
    let pack = read(&FILES).unwrap();
    assert!(!pack.is_ours());
    let about = pack.about().unwrap();
    assert_eq!((about.authors.as_slice(), about.note.as_deref()), (["Anna".to_owned()].as_slice(), Some("With a brush pen.")));
    assert_eq!(about.slot_names[&SlotId::new("terrain.dune").unwrap()].words, ["sand"]);
    assert_eq!(about.filled_by[&item("dusk")].as_str(), "world-parchment");
    let look = pack.look(&item("dusk")).unwrap();
    assert!(look.paper.is_none() && pack.look_palette(look).is_some());
    assert!(pack.look_theme(look).unwrap().texts.contains_key(&item("names.realm")));
    assert!(pack.paper(&item("old")).is_some());
    let dune = pack.symbol(&item("terrain.dune.1")).unwrap();
    assert!(dune.info().default_size > 1024, "its size is the manifest's to say");
    assert!(pack.is_area_slot("terrain.dune") && pack.may_fill(dune, &SlotId::new("terrain.hill").unwrap()));
    // Ours say nothing of the sort.
    assert!(crate::basic().about().is_none());
}

/// Its symbols are painted by the palette it names for them, not by the first there happens to be.
#[test]
fn the_palette_of_its_symbols_is_the_one_it_names() {
    let first = PALETTE.replace("\"symbols\"", "\"a-first\"").replace("#d8c49a", "#112233");
    let files: Vec<(&str, &str)> = FILES.into_iter().chain([("palettes/a-first.toml", first.as_str())]).collect();
    let pack = read(&files).unwrap();
    assert_eq!(pack.symbol_palette(Mode::World).unwrap().id, item("symbols"));
    assert!(pack.symbol_palette(Mode::World).unwrap().paint(Role::Ground).is_some());

    let bare = PALETTE.replace("shade = \"stipple\", ", "").replace("shade = { grey = 200, pattern = \"stipple\" }, ", "");
    let files = FILES.map(|(p, t)| if p == "palettes/symbols.toml" { (p, bare.as_str()) } else { (p, t) });
    assert!(matches!(read(&files), Err(PackError::UnpaintedRole { role: "shade", .. })));
    for (from, to) in
        [("symbol_palettes = { world = \"symbols\" }", ""), ("world = \"symbols\" }", "world = \"other\" }"), ("world = \"symbols\" }", "city = \"symbols\" }")]
    {
        assert!(matches!(changed("pack.toml", from, to), Err(PackError::NoSymbolPalette { .. })), "{to}");
    }
}

/// A pack for a later program is told as that, by the name it gives itself, whatever else it has that is not known here.
#[test]
fn a_pack_in_a_later_format_is_told_as_that_first() {
    let later = |needs: &str| PACK.replace("format = 3", &format!("format = 4\n{needs}\nshaders = [1]")).replace("Öken", "Öken\\u202e");
    for (needs, words) in
        [("needs = \"1.3\"", "FantasyMapCraft 1.3 or later"), ("", "a newer FantasyMapCraft"), ("needs = \"ask Bo\"", "a newer FantasyMapCraft")]
    {
        let manifest = later(needs);
        let files = [("aaa/unknown.bin", "\u{0}"), ("pack.toml", manifest.as_str()), ("symbols/x.toml", "not toml [")];
        let refused = read(&files).unwrap_err();
        assert!(matches!(&refused, PackError::Newer { name, .. } if name == "Öken 砂漠"), "{refused:?}");
        assert!(refused.to_string().contains(words), "{refused}");
    }
    assert!(matches!(changed("pack.toml", "format = 3", "format = 99999999999"), Err(PackError::Newer { .. })));
    assert!(matches!(changed("pack.toml", "format = 3", ""), Err(PackError::Parse { .. })));
    // What a pack says it is can be read without the rest of it.
    let said = head(PACK.as_bytes(), 1 << 16).unwrap();
    assert_eq!((said.format, said.id.as_str(), said.version), (3, "anna.desert", 2));
}

/// The dot in its id says that a pack is not ours, and each kind has its format.
#[test]
fn ours_and_theirs_are_each_in_their_own_format() {
    let theirs = edit(MANIFEST, "id = \"test-basic\"", "id = \"anna.basic\"");
    assert!(load(&with(&files(), "pack.toml", &theirs)).unwrap_err().to_string().contains("a package made by others is in format 3"));
    assert!(matches!(changed("pack.toml", "anna.desert", "desert"), Err(PackError::BadPackId { .. })));

    let id = |s: &str| check_pack_id(&PackId::new(s).unwrap());
    for good in ["anna.desert", "a.b.c", "0.1", "community.test-pack", "console.x", "com10.x", "x.con", &format!("a.{}", "b".repeat(38))] {
        assert!(id(good).is_ok(), "{good}");
    }
    for bad in [
        "desert",
        ".desert",
        "anna.",
        "anna..desert",
        "..",
        "-anna.desert",
        "anna.-desert",
        "con.desert",
        "com1.x",
        "lpt9.a.b",
        &format!("a.{}", "b".repeat(39)),
    ] {
        assert!(id(bad).is_err(), "{bad}");
    }
}

/// What would not be drawn is refused by its name, and so is what this program does not know.
#[test]
fn what_is_not_drawn_is_refused_by_name() {
    const NOT_DRAWN: &str = "this version would not draw it";
    let line = "fill = [{ outer = [[2048, 0], [3072, 2048], [4096, 2048]] }]";
    for (path, from, to, words) in [
        ("pack.toml", "note = ", "dependencies = []\nnote = ", vec!["dependencies", NOT_DRAWN]),
        ("pack.toml", "note = ", "shaders = []\nnote = ", vec!["shaders"]),
        ("pack.toml", "note = ", "needs = \"1.0\"\nnote = ", vec!["needs"]),
        ("looks/dusk.toml", "palette = ", "paper = \"old\"\npalette = ", vec!["looks/dusk.toml", "paper", NOT_DRAWN]),
        ("looks/dusk.toml", "fill = ", "brush = \"reed\"\nfill = ", vec!["brush", NOT_DRAWN]),
        ("looks/dusk.toml", "world-parchment", "bo.parchment", vec!["dusk", "filled_by"]),
        ("themes/letters.toml", "modes = ", "extends = { theme = \"parchment\" }\nmodes = ", vec!["extends", NOT_DRAWN]),
        ("themes/letters.toml", "modes = ", "lines = {}\nmodes = ", vec!["lines", NOT_DRAWN]),
        ("themes/letters.toml", "modes = ", "ornaments = {}\nmodes = ", vec!["ornaments", NOT_DRAWN]),
        ("palettes/symbols.toml", "shade = \"stipple\"", "shade = \"waves\"", vec!["shade", "waves", "stipple"]),
        ("palettes/symbols.toml", "ground = \"#d8c49a\"", "ground = \"stipple\"", vec!["ground"]),
        ("papers/old.toml", "recipe_version = 10", "recipe_version = 11", vec!["old", "11", "10"]),
        ("symbols/terrain.dune.1.toml", line, "line = { points = [[2048, 0], [3072, 2048]] }", vec!["terrain.dune.1", "line", NOT_DRAWN]),
        ("symbols/terrain.dune.1.toml", "weight = 1", "weight = 1\nown = [\"#b5482f\"]", vec!["terrain.dune.1", "own"]),
        ("symbols/terrain.dune.1.toml", "slot = \"terrain.dune\"", "slot = \"dune.terrain\"", vec!["dune.terrain", "terrain, tree, settlement"]),
        ("symbols/terrain.dune.1.toml", "slot = \"terrain.dune\"", "slot = \"prop.dune\"", vec!["prop.dune"]),
        ("symbols/terrain.dune.1.toml", "slot = \"terrain.dune\"", "slot = \"terrain\"", vec!["terrain"]),
    ] {
        let told = changed(path, from, to).unwrap_err().to_string();
        assert!(words.iter().all(|w| told.contains(w)), "{to}: {told}");
    }
    let and = |path, text| FILES.into_iter().chain([(path, text)]).collect::<Vec<_>>();
    for (path, what) in [("brushes/reed.toml", "brushes"), ("ledger.toml", "ledger.toml")] {
        assert!(matches!(read(&and(path, "")), Err(PackError::NotYet { what: w, .. }) if w == what), "{path}");
    }
    assert!(matches!(read(&and("previews/a.png", "")), Err(PackError::UnknownEntry { .. })));
    let history: Vec<(&str, &[u8])> = files().into_iter().chain([("history.toml", b"".as_slice())]).collect();
    assert!(matches!(load(&history), Err(PackError::UnknownEntry { .. })), "it is no part of ours");
}

/// Everything a person reads can be read, and every id is one.
#[test]
fn its_words_can_be_read_on_a_line_and_its_ids_have_no_empty_part() {
    let long = format!("\"{}\"", "x".repeat(65));
    for (path, from) in [
        ("pack.toml", "\"Öken 砂漠\""),
        ("pack.toml", "\"Anna\""),
        ("pack.toml", "\"Dune\""),
        ("pack.toml", "\"sand\""),
        ("looks/dusk.toml", "\"Dusk\""),
        ("palettes/symbols.toml", "\"Desert\""),
        ("papers/old.toml", "\"Old sheet\""),
        ("themes/letters.toml", "\"Letters\""),
        ("themes/letters.toml", "\"Some Serif\""),
    ] {
        for bad in ["\"\"", "\"  \"", "\"a\\nb\"", "\"a\\u202eb\"", "\"a\\u0007\"", long.as_str()] {
            let refused = changed(path, from, bad).unwrap_err();
            let told = refused.to_string();
            assert!(["name", "authors", "words", "slot_names", "font family"].iter().any(|field| told.contains(field)), "{path}, {from}: {told}");
        }
    }
    for (path, from, to) in [
        ("themes/letters.toml", "[texts.\"names.realm\"]", "[texts.\"names..realm\"]"),
        ("symbols/terrain.dune.1.toml", "weight = 1", "weight = 1\nvariant_group = \".x\""),
        ("symbols/terrain.dune.1.toml", "slot = \"terrain.dune\"", "slot = \"terrain.-dune\""),
    ] {
        assert!(changed(path, from, to).is_err(), "{to}");
    }
    for (from, to) in [
        ("authors = [\"Anna\"]", "authors = []"),
        ("made = \"hand\"", "made = \"magic\""),
        ("made = \"hand\"\n", ""),
        ("terrain.dune\"]\nname", "terrain.reef\"]\nname"),
    ] {
        assert!(changed("pack.toml", from, to).is_err(), "{to}");
    }
}

/// `history.toml` says which drawings are those of an earlier content, and which stand in for them.
#[test]
fn its_history_tells_which_drawings_are_the_same() {
    let one = changed("pack.toml", "version = 2", "version = 1").unwrap();
    let hash: String = one.content_hash().iter().map(|b| format!("{b:02x}")).collect();
    let dune = item("terrain.dune.1");
    let two = |lists: &str| {
        let history = format!("[[earlier]]\nversion = 1\ncontent_hash = \"{hash}\"\n{lists}\n");
        read(&FILES.into_iter().chain([("history.toml", history.as_str())]).collect::<Vec<_>>())
    };
    let same = two("same = [\"terrain.dune.1\"]").unwrap();
    assert!(same.same_in(&one.key(), &dune) && !same.replaces_in(&one.key(), &dune));
    let anew = two("in_place_of = [\"terrain.dune.1\"]").unwrap();
    assert!(anew.replaces_in(&one.key(), &dune) && !anew.same_in(&one.key(), &dune));
    let silent = two("").unwrap();
    assert!(!silent.same_in(&one.key(), &dune) && !silent.replaces_in(&one.key(), &dune));
    // Its word alone gives nothing: nobody said that the one may stand for the other.
    assert!(matches!(resolve_item(&one.key(), &dune, [&same]), Err(PackError::ItemMissing { others, .. }) if others == [2]));
    assert!(resolve_item(&one.key(), &dune, [&same, &one]).is_ok_and(|f| f.pack.manifest().version == 1));

    for bad in [
        "same = [\"terrain.dune.1\"]\nin_place_of = [\"terrain.dune.1\"]",
        "same = [\"terrain.dune.1\", \"terrain.dune.1\"]",
        "same = [\"terrain.reef.1\"]",
        "[[earlier]]\nversion = 1\ncontent_hash = \"0000000000000000000000000000000000000000000000000000000000000000\"",
        "[[earlier]]\nversion = 2\ncontent_hash = \"0000000000000000000000000000000000000000000000000000000000000000\"",
    ] {
        assert!(matches!(two(bad), Err(PackError::BadHistory { .. })), "{bad}");
    }
}

/// Reading asks between files whether it is still wanted, and a pack of more points than it may have is refused.
#[test]
fn reading_can_be_stopped_between_files_and_counts_points() {
    let files = FILES.map(|(p, t)| (p, t.as_bytes()));
    let mut left = 2;
    let mut go_on = || {
        left -= 1;
        left >= 0
    };
    assert!(matches!(Pack::load_while(&files, &PackLimits::default(), &mut go_on), Err(PackError::Stopped)));
    let points = read(&FILES).unwrap().symbols().map(|s| s.points()).sum();
    let with = |max_points| Pack::load(&files, &PackLimits { max_points, ..PackLimits::default() });
    assert!(with(points).is_ok());
    assert!(matches!(with(points - 1), Err(PackError::PackTooLarge { .. })));
}

/// Whatever bytes stand in one file, the pack is refused, or is all that such a pack must be.
#[test]
fn a_pack_with_a_hostile_file_is_refused_or_whole() {
    let history =
        "[[earlier]]\nversion = 1\ncontent_hash = \"130548554417d0f4dc5dcd299059d00887c056e5ecb67e84391fb28f0d38b76f\"\nsame = [\"terrain.dune.1\"]\n";
    for (path, seed) in FILES.into_iter().chain([("history.toml", history)]) {
        hammer(&HammerConfig::new(&format!("outside pack with a hostile {path}"), 1500), seed.as_bytes(), move |bytes| {
            let mut files: Vec<(&str, &[u8])> = FILES.iter().filter(|(p, _)| *p != path).map(|(p, t)| (*p, t.as_bytes())).collect();
            files.push((path, bytes));
            let Ok(pack) = load(&files) else { return };
            let about = pack.about().unwrap();
            check_pack_id(&pack.manifest().id).unwrap();
            let words = std::iter::once(&pack.manifest().name).chain(&about.authors).chain(&about.note).chain(pack.looks().map(|l| &l.name));
            assert!(words.into_iter().all(|w| !w.trim().is_empty() && !w.chars().any(fantasymapcraft_base::unwritable)));
            for symbol in pack.symbols() {
                let palette = pack.symbol_palette(symbol.mode()).unwrap();
                assert!(symbol.parts().iter().all(|part| palette.paint(part.role).is_some()));
            }
        });
    }
}
