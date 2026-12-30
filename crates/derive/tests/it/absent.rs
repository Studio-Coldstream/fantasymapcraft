//! Which content a map gets of a pack it names, and what is said and drawn where that is not here (D328, docs/map-format.md §4.4).
//! The packs are small ones made here, and that of `labels.rs`. `desert` is ours by its name, `anna.desert` a pack made by others.

use std::sync::Arc;

use fantasymapcraft_base::Explain;
use fantasymapcraft_derive::{
    Budget, Built, CancelToken, Content, Fonts, InOrder, Lod, NoProgress, Notice, Partition, SymbolDef, View, ViewId, Work, build_display_list, look_given,
    map_look,
};
use fantasymapcraft_doc::{
    Align, Bookkeeping, CoreKind, Label, LabelAnchor, LabelOverrides, Map, MapLook, ObjectContent, PackItemRef, PackRef, Payload, RefId, SymbolChoice,
};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_pack::{Pack, PackLimits};

use super::instances::{PALETTE, instance, peak, slot};
use super::{LOOK, extent, look, new_map};

fn manifest(id: &str, version: u32) -> String {
    let theirs = "authors = [\"Anna\"]\nmade = \"hand\"\nsymbol_palettes = { world = \"inks\" }\n";
    let (format, more) = if id.contains('.') { (3, theirs) } else { (1, "") };
    format!("format = {format}\nid = \"{id}\"\nversion = {version}\nname = \"{id}\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\"]\n{more}")
}

/// A pack `id` with a drawing for each of `slots`, its top at `top`.
fn drawings(id: &str, version: u32, slots: &[&str], top: i64) -> Arc<Pack> {
    let symbol = |slot: &&str| {
        let name = format!("{}-{}", id.replace('.', "-"), slot.replace("terrain.", ""));
        let mut drawing = peak(&name, slot, "world", top, 2048);
        // One in a pack made by others has no bare lines.
        if let Some(line) = drawing.rfind("[[parts]]").filter(|_| id.contains('.')) {
            drawing.truncate(line);
        }
        (format!("symbols/{name}.toml"), drawing)
    };
    let files = [("pack.toml".to_owned(), manifest(id, version)), ("palettes/inks.toml".to_owned(), PALETTE.to_owned())];
    let files: Vec<(String, String)> = files.into_iter().chain(slots.iter().map(symbol)).collect();
    let files: Vec<(&str, &[u8])> = files.iter().map(|(p, t)| (p.as_str(), t.as_bytes())).collect();
    Arc::new(Pack::load(&files, &PackLimits::default()).unwrap())
}

/// A pack `id` with a look, `sands`, whose land is `land`.
fn with_a_look(id: &str, version: u32, land: &str) -> Arc<Pack> {
    let look = LOOK.replace("\"plain\"", "\"sands\"").replace("\"Plain\"", "\"Sands\"").replace("#d8c49a", land);
    let manifest = manifest(id, version);
    let files = [("looks/sands.toml", look.as_str()), ("pack.toml", manifest.as_str()), ("palettes/inks.toml", PALETTE)];
    Arc::new(Pack::load(&files.map(|(p, t)| (p, t.as_bytes())), &PackLimits::default()).unwrap())
}

fn id(s: &str) -> RefId {
    RefId::new(s).unwrap()
}

fn pack_ref(pack: &Pack) -> PackRef {
    PackRef { id: id(pack.manifest().id.as_str()), version: pack.manifest().version, content_hash: pack.content_hash(), name: None }
}

fn name(style: &str) -> ObjectContent {
    let anchor = LabelAnchor::Point(GridPoint::new(0, 0));
    let label = Label { text: "Harrow".into(), style: id(style), anchor, align: Align::Centre, overrides: LabelOverrides::default(), leader: None };
    ObjectContent::new("Name", Payload::Label(label))
}

/// A symbol for each slot, the slots in a row.
fn symbols(slots: &[&str]) -> Vec<ObjectContent> {
    (0i64..).zip(slots).map(|(i, s)| instance(slot(s, 1), i * 8192, 0)).collect()
}

/// A map of `objects` that takes from `packs`, in this order, what its look has not; its look `sands` of the pack `sands`, if any.
fn map_of(objects: Vec<ObjectContent>, sands: Option<&Pack>, packs: &[&Pack]) -> Map {
    let mut bk = Bookkeeping::default();
    let mut map = new_map(&mut bk);
    for o in objects {
        let core = match o.payload {
            Payload::Label(_) => CoreKind::WorldNames,
            Payload::Decoration(_) => CoreKind::WorldFinish,
            _ => CoreKind::WorldTerrain,
        };
        map = map.with_new_object(core, None, o, &mut bk).unwrap().0;
    }
    let mut refs: Vec<PackRef> = packs.iter().copied().chain(sands).map(pack_ref).collect();
    refs.sort_by(|a, b| a.id.cmp(&b.id));
    refs.dedup();
    let named = sands.map_or_else(|| map.look().clone(), |p| MapLook::uniform(PackItemRef { pack: pack_ref(p).id, id: id("sands") }));
    map.with_look(MapLook { filled_from: packs.iter().map(|p| pack_ref(p).id).collect(), ..named }, refs).unwrap()
}

fn build_in(map: &Map, packs: &[&Arc<Pack>], region: GridRect) -> Built {
    let packs: Vec<Arc<Pack>> = packs.iter().copied().cloned().collect();
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let host = look(LOOK);
    let view = View { id: ViewId(1), map, packs: &packs, fonts: Fonts::none(), workers: &InOrder };
    build_display_list(view, map_look(map, &packs).unwrap_or(&host), Lod::FULL, region, &Partition::none(), &mut work).unwrap()
}

fn build(map: &Map, packs: &[&Arc<Pack>]) -> Built {
    build_in(map, packs, extent())
}

/// The drawings defined, a placeholder by what it stands for.
fn shown(built: &Built) -> Vec<String> {
    let of = |s: &SymbolDef| match s {
        SymbolDef::Art(a) => a.id().as_str().to_owned(),
        SymbolDef::Placeholder(p) => format!("no {}", p.reference()),
    };
    let mut all: Vec<String> = built.list.defs().symbols().iter().map(of).collect();
    all.sort();
    all
}

/// The packs `built` says are not here: whether another calls itself the same, and the symbols, their kinds and the names wanted.
fn missing(built: &Built) -> Vec<(String, bool, u64, String, u64)> {
    let of = |n: &Notice| match n {
        Notice::PackNotHere { pack, copy, symbols, of, names, .. } => Some((pack.clone(), *copy, *symbols, of.join(" "), *names)),
        _ => None,
    };
    built.notices.iter().filter_map(of).collect()
}

fn wanted(pack: &str, copy: bool, symbols: u64, of: &str, names: u64) -> Vec<(String, bool, u64, String, u64)> {
    vec![(pack.to_owned(), copy, symbols, of.to_owned(), names)]
}

/// All that is said but that the test gives no fonts.
fn said(built: &Built) -> Vec<String> {
    built.notices.iter().filter(|n| !matches!(n, Notice::NoFonts { .. })).map(|n| n.message().english()).collect()
}

/// The packs asked before the missing one draw as they did. What they have not is a marked box that names it, also where a pack
/// asked after it has the slot; and it is told once, the same to all and whatever part of the map is drawn.
#[test]
fn a_missing_pack_the_map_is_filled_from_ends_the_search_and_is_told_once() {
    let first = drawings("first", 1, &["terrain.hill"], 1024);
    let desert = drawings("anna.desert", 2, &["terrain.hill", "terrain.dune", "terrain.oasis"], 2048);
    let last = drawings("last", 1, &["terrain.dune"], 3072);
    let map = map_of(symbols(&["terrain.hill", "terrain.dune", "terrain.dune", "terrain.oasis"]), None, &[&first, &desert, &last]);
    let whole = build(&map, &[&last, &first, &desert]);
    assert_eq!((said(&whole).len(), shown(&whole)), (0, ["anna-desert-dune", "anna-desert-oasis", "first-hill"].map(str::to_owned).into()));

    let without = build(&map, &[&first, &last]);
    assert_eq!(shown(&without), ["first-hill", "no terrain.dune from package anna.desert version 2", "no terrain.oasis from package anna.desert version 2"]);
    assert_eq!(missing(&without), wanted("anna.desert", false, 3, "terrain.dune terrain.oasis", 0));
    let words = said(&without);
    let hash: String = desert.content_hash()[..4].iter().map(|b| format!("{b:02x}")).collect();
    assert!(words.len() == 1 && words[0].contains(&format!("anna.desert 2 ({hash})")) && words[0].contains("3 of its symbols"), "{words:?}");
    // What it calls itself, where the map has that, stands before what it goes by.
    let packs = map.packs().iter().map(|r| if r.id.as_str() == "anna.desert" { PackRef { name: Some("砂漠".into()), ..r.clone() } } else { r.clone() });
    let named = said(&build(&map.with_look(map.look().clone(), packs.collect()).unwrap(), &[&first, &last]));
    assert!(named.len() == 1 && named[0].contains(&format!("“砂漠”, anna.desert 2 ({hash})")), "{named:?}");
    assert_eq!(without.notices.iter().map(|n| n.for_a_person().english()).collect::<Vec<_>>(), words, "a person and a program are told the same");
    let corner = build_in(&map, &[&first, &last], GridRect::new(GridPoint::new(-900_000, -900_000), GridPoint::new(-800_000, -800_000)));
    assert!(shown(&corner).is_empty());
    assert_eq!(corner.notices, without.notices);

    // Nothing of it on the map: nothing to say.
    assert!(said(&build(&map_of(symbols(&["terrain.hill"]), None, &[&first, &desert, &last]), &[&first, &last])).is_empty());
}

/// The very content first. Another version of a pack of ours stands in, older or newer, and is said by name and hash; one of a
/// pack made by others does not, and other content under the same version never does.
#[test]
fn another_version_of_ours_stands_in_and_another_copy_or_a_strangers_does_not() {
    let dune = ["terrain.dune"];
    let last = drawings("last", 1, &dune, 3072);
    for (of, ours) in [("desert", true), ("anna.desert", false)] {
        let was = drawings(of, 2, &dune, 2048);
        let pinned = SymbolChoice::Pinned { pack: pack_ref(&was), symbol: id(&format!("{}-dune", of.replace('.', "-"))) };
        let map = map_of(vec![instance(slot("terrain.dune", 1), 0, 0)], None, &[&was, &last]);
        let by_drawing = map_of(vec![instance(pinned, 0, 0)], None, &[&was, &last]);
        let art = shown(&build(&map, &[&was]));
        assert_eq!(art, [format!("{}-dune", of.replace('.', "-"))]);
        let copy = drawings(of, 2, &dune, 1024);
        for version in [1, 3] {
            let other = drawings(of, version, &dune, 1024);
            assert!(said(&build(&map, &[&other, &copy, &last, &was])).is_empty(), "the very one is here");
            let built = build(&map, &[&other, &copy, &last]);
            if ours {
                assert_eq!((shown(&built), missing(&built)), (art.clone(), vec![]));
                let told = Notice::OtherPackVersion { pack: of.into(), named: Content::of(&was), drawn: Content::of(&other) };
                assert_eq!(built.notices, [told]);
                assert!(said(&built)[0].contains(&Content::of(&other).to_string()) && said(&built)[0].contains(&Content::of(&was).to_string()));
            } else {
                assert_eq!(missing(&built), wanted(of, true, 1, "terrain.dune", 0));
                assert_eq!(missing(&build(&map, &[&other, &last])), wanted(of, false, 1, "terrain.dune", 0));
            }
        }
        for map in [&map, &by_drawing] {
            let built = build(map, &[&copy, &last]);
            assert!(shown(&built)[0].starts_with("no ") && shown(&built).len() == 1, "{:?}", shown(&built));
            assert!(missing(&built).len() == 1 && missing(&built)[0].1 && said(&built).len() == 1, "{:?}", said(&built));
            assert!(said(&built)[0].contains("calls itself the same"), "{:?}", said(&built));
        }
        assert_eq!(missing(&build(&by_drawing, &[&last])).len(), 1);
    }
}

/// A newer version has all its older ones had, so what it has not is the next pack's; an older one may lack what the map took
/// from the version it names, so that is a box.
#[test]
fn an_older_version_that_stands_in_ends_the_search_and_a_newer_does_not() {
    let was = drawings("desert", 2, &["terrain.dune"], 2048);
    let last = drawings("last", 1, &["terrain.dune"], 3072);
    let map = map_of(symbols(&["terrain.dune"]), None, &[&was, &last]);
    let with = |version| build(&map, &[&drawings("desert", version, &["terrain.hill"], 2048), &last]);
    let (older, newer) = (with(1), with(3));
    assert_eq!((shown(&newer), missing(&newer)), (vec!["last-dune".to_owned()], vec![]));
    assert_eq!(missing(&older), wanted("desert", false, 1, "terrain.dune", 0));
    for built in [&older, &newer] {
        assert!(built.notices.iter().any(|n| matches!(n, Notice::OtherPackVersion { .. })), "that it stood in is said: {:?}", built.notices);
    }
}

/// The look of a pack that is not here is the host's, which is said, never that of another pack or copy; the symbols by slot and
/// the names, which it was asked for first, are boxes and plain.
#[test]
fn a_missing_look_is_never_anothers() {
    let was = with_a_look("desert", 2, "#d0b080");
    let last = drawings("last", 1, &["terrain.dune"], 3072);
    let names = super::labels::pack_of(&super::labels::theme());
    let objects = vec![symbols(&["terrain.dune"]).remove(0), name("names.town")];
    let map = map_of(objects, Some(&was), &[&last, &names]);
    assert!(said(&build(&map, &[&was, &last, &names])).is_empty());
    for version in [1, 3] {
        let stands_in = with_a_look("desert", version, "#b08040");
        let look = Notice::OtherLookVersion { look: "Sands".into(), named: Content::of(&was), drawn: Content::of(&stands_in) };
        assert!(build(&map, &[&stands_in, &last, &names]).notices.contains(&look));
    }
    for other in [None, Some(with_a_look("other", 2, "#b08040")), Some(with_a_look("desert", 2, "#b08040"))] {
        let copy = other.as_ref().is_some_and(|p| p.manifest().id.as_str() == "desert");
        let gone = build(&map, &other.iter().chain([&last, &names]).collect::<Vec<_>>());
        assert!(gone.notices.contains(&Notice::OtherLook { named: Some("desert/sands".into()), drawn: "Plain".into() }), "{:?}", gone.notices);
        assert_eq!(missing(&gone), wanted("desert", copy, 1, "terrain.dune", 1));
    }
}

/// The ornament at a frame's corners is four symbols, each left out; of a frame too far inside the page to be drawn it is none.
#[test]
fn a_frames_missing_ornament_is_counted_at_each_corner() {
    use fantasymapcraft_doc::{Decoration, Frame, FrameCorners, FrameStyle};
    let desert = drawings("anna.desert", 1, &["ornament.corner"], 2048);
    let framed = |inset_mu| {
        let corners = FrameCorners { slot: id("ornament.corner"), variant_seed: fantasymapcraft_base::Seed(0), size: None };
        let frame = Frame { frame: FrameStyle::ALL[0].reference().unwrap(), inset_mu, thickness: None, corners: Some(corners), outside: None };
        map_of(vec![ObjectContent::new("Frame", Payload::Decoration(Decoration::Frame(frame)))], None, &[&desert])
    };
    assert_eq!(missing(&build(&framed(2.0), &[])), wanted("anna.desert", false, 4, "ornament.corner", 0));
    assert_eq!(missing(&build(&framed(fantasymapcraft_doc::finish::MAX_FRAME_INSET_MU), &[])), []);
}

/// The newest of several versions that may speak for the one named, whatever the order they are loaded in, and of two contents of it the one with
/// the greater hash: docs/map-format.md §4.4 has every program choose so.
#[test]
fn of_several_versions_that_may_stand_in_every_program_takes_the_same() {
    let (was, one) = (drawings("desert", 2, &["terrain.dune"], 2048), drawings("desert", 1, &["terrain.dune"], 512));
    let (four, other_four) = (drawings("desert", 4, &["terrain.dune"], 1024), drawings("desert", 4, &["terrain.dune"], 3072));
    let map = map_of(symbols(&["terrain.dune"]), None, &[&was]);
    let greater = if four.content_hash() > other_four.content_hash() { &four } else { &other_four };
    for packs in [[&one, &four, &other_four], [&other_four, &four, &one]] {
        assert_eq!(build(&map, &packs).notices, [Notice::OtherPackVersion { pack: "desert".into(), named: Content::of(&was), drawn: Content::of(greater) }]);
    }
}

/// A map that names no packs to be filled from asks ours only: a pack made by others changes nothing in it.
#[test]
fn a_map_that_names_no_packs_asks_ours_only() {
    let (ours, annas) = (drawings("desert", 1, &["terrain.dune"], 2048), drawings("anna.oasis", 1, &["terrain.dune", "terrain.oasis"], 3072));
    let map = map_of(symbols(&["terrain.dune", "terrain.oasis"]), None, &[]);
    let built = build(&map, &[&annas, &ours]);
    assert_eq!((shown(&built), missing(&built)), (vec!["desert-dune".to_owned(), "no terrain.oasis".to_owned()], vec![]));
}

/// A text style is found as a slot is.
#[test]
fn a_name_whose_style_a_missing_pack_may_have_is_counted() {
    let desert = drawings("anna.desert", 1, &["terrain.dune"], 2048);
    let names = super::labels::pack_of(&super::labels::theme());
    let objects = || vec![name("names.town"), name("names.none")];
    let after = build(&map_of(objects(), None, &[&desert, &names]), &[&names]);
    assert_eq!(missing(&after), wanted("anna.desert", false, 0, "", 2));
    let before = build(&map_of(objects(), None, &[&names, &desert]), &[&names]);
    assert_eq!(missing(&before), wanted("anna.desert", false, 0, "", 1), "only the one no pack before it has");
}

/// A look whose own pack has no symbols, or no text styles, is kept so with the map, which without the pack is in plain colours with
/// all that comes from the other packs: a missing look of colours only makes no box of a tree, and one with lettering
/// costs the letters only.
#[test]
fn a_missing_look_costs_only_what_its_pack_had() {
    use fantasymapcraft_pack::Mode;
    let last = drawings("last", 1, &["terrain.dune"], 3072);
    let names = super::labels::pack_of(&super::labels::theme());
    let item = |p: &Pack| PackItemRef { pack: pack_ref(p).id, id: id(p.looks().next().unwrap().id.as_str()) };
    let given = |look: &Arc<Pack>| {
        let map = map_of(vec![symbols(&["terrain.dune"]).remove(0), name("names.small")], None, &[&last, &names]);
        let mut refs: Vec<PackRef> = map.packs().iter().cloned().chain([pack_ref(look)]).collect();
        refs.sort_by(|a, b| a.id.cmp(&b.id));
        map.with_look(MapLook { filled_from: map.look().filled_from.clone(), ..look_given(item(look), look, Mode::World) }, refs).unwrap()
    };
    let gone = |b: &Built| b.notices.iter().any(|n| matches!(n, Notice::OtherLook { named: Some(_), .. }));

    let colours = with_a_look("anna.desert", 2, "#d0b080");
    let map = given(&colours);
    assert_eq!((&map.look().symbols, &map.look().text, map.look().uniform_look().is_some()), (&None, &None, true));
    let whole = build(&map, &[&colours, &last, &names]);
    assert!(said(&whole).is_empty(), "{:?}", said(&whole));
    let without = build(&map, &[&last, &names]);
    assert_eq!((shown(&without), missing(&without)), (vec!["last-dune".to_owned()], vec![]));
    assert!(gone(&without) && said(&without).len() == 1, "{:?}", said(&without));

    // With lettering: the names want its pack, the symbols do not.
    let manifest = manifest("anna.names", 1).replace("symbol_palettes = { world = \"inks\" }\n", "");
    let theme = format!(
        "id = \"names\"\nname = \"Names\"\nmodes = [\"world\"]\n[texts.\"names.small\"]\nfonts = [{{ sha256 = \"{}\", family = \"Any\", version = \"1\" }}]\n\
         size = 1.5\ncase = \"preserve\"\nspacing = 0\nfill = \"ink\"\nhalo_width = 0\n",
        "0".repeat(64)
    );
    let look = super::labels::LOOK.replace("palette = \"names\"\n", "");
    let files = [("looks/named.toml", look.as_str()), ("pack.toml", manifest.as_str()), ("themes/names.toml", theme.as_str())];
    let lettered = Arc::new(Pack::load(&files.map(|(p, t)| (p, t.as_bytes())), &PackLimits::default()).unwrap());
    let map = given(&lettered);
    assert!(map.look().symbols.is_none() && map.look().text.is_some());
    let without = build(&map, &[&last, &names]);
    assert_eq!((shown(&without), missing(&without)), (vec!["last-dune".to_owned()], wanted("anna.names", false, 0, "", 1)));
    assert!(gone(&without));
}
