//! Reading a whole pack: what it holds, what it refuses, and limits checked before any file is
//! parsed.

use fantasymapcraft_pack::{ItemId, Mode, Pack, PackError, PackLimits};

use crate::{BRUSH, LOOK, MANIFEST, basic, edit, files, load, with};

#[test]
fn the_basic_pack_has_a_world_look_with_paper_and_a_land_style() {
    let pack = basic();
    let look = pack.look(&ItemId::new("parchment").unwrap()).unwrap();
    assert_eq!(look.mode, Mode::World);
    let paper = pack.paper(look.paper.as_ref().unwrap()).unwrap();
    assert!(paper.roll.is_some());
    let land = look.styles.iter().find(|(k, _)| k.as_str() == "world.land").unwrap().1;
    assert!(pack.brush(land.brush.as_ref().unwrap().as_str()).is_some());
}

#[test]
fn files_outside_the_format_are_refused() {
    for path in ["Ledger.toml", "looks/ledger.json", "looks/Parchment.toml", "looks/a/b.toml", "symbols/hill.png", "brushes/.toml", "../pack.toml"] {
        let mut f = files();
        f.push((path, b"".as_slice()));
        assert!(matches!(load(&f), Err(PackError::UnknownEntry { .. })), "{path}");
    }
    let mut twice = files();
    twice.push(("pack.toml", MANIFEST));
    assert!(matches!(load(&twice), Err(PackError::DuplicateEntry { .. })));
    assert_eq!(load(&files()[1..]).unwrap_err(), PackError::NoManifest);
}

#[test]
fn a_file_must_declare_the_id_it_is_named_by() {
    let mut f = files();
    f.retain(|(p, _)| *p != "looks/parchment.toml");
    f.push(("looks/vellum.toml", LOOK));
    assert!(matches!(load(&f), Err(PackError::NameMismatch { .. })));
}

#[test]
fn looks_name_only_what_the_pack_has() {
    let no_brush: Vec<_> = files().into_iter().filter(|(p, _)| !p.starts_with("brushes/")).collect();
    assert!(matches!(load(&no_brush), Err(PackError::UnknownReference { kind: "brush", .. })));

    let no_palette: Vec<_> = files().into_iter().filter(|(p, _)| !p.starts_with("palettes/")).collect();
    assert!(matches!(load(&no_palette), Err(PackError::UnknownReference { kind: "palette", .. })));

    let no_paper: Vec<_> = files().into_iter().filter(|(p, _)| !p.starts_with("papers/")).collect();
    assert!(matches!(load(&no_paper), Err(PackError::UnknownReference { kind: "paper preset", .. })));

    let city_only = edit(MANIFEST, "modes = [\"world\"]", "modes = [\"city\"]");
    assert!(matches!(load(&with(&files(), "pack.toml", &city_only)), Err(PackError::ModeNotDeclared { .. })));
}

/// The file count and total size are refused before any file is parsed: the files here would
/// each be refused as unparseable, but the limit is what is reported.
#[test]
fn pack_limits_come_before_parsing() {
    let junk = b"\x00 not toml".as_slice();
    let many: Vec<(&str, &[u8])> = (0..5).map(|_| ("pack.toml", junk)).collect();
    let limits = PackLimits { max_files: 4, ..PackLimits::default() };
    assert!(matches!(Pack::load(&many, &limits), Err(PackError::PackTooLarge { what: "files", .. })));

    let big = vec![b'#'; 1000];
    let limits = PackLimits { max_total_bytes: 999, ..PackLimits::default() };
    assert!(matches!(Pack::load(&[("pack.toml", &big)], &limits), Err(PackError::PackTooLarge { .. })));

    let limits = PackLimits { max_toml_bytes: 32, ..PackLimits::default() };
    assert!(matches!(Pack::load(&files(), &limits), Err(PackError::FileTooLarge { .. })));
    assert!(BRUSH.len() > 32);

    // A symbol and the ledger keep their own limits in a whole-pack load, not the TOML one.
    let limits = PackLimits { max_symbol_bytes: 16, ..PackLimits::default() };
    assert!(matches!(Pack::load(&files(), &limits), Err(PackError::FileTooLarge { entry, .. }) if entry == "symbols/hill.toml"));
    let limits = PackLimits { max_ledger_bytes: 16, ..PackLimits::default() };
    assert!(matches!(Pack::load(&crate::ledgered(), &limits), Err(PackError::FileTooLarge { entry, .. }) if entry == "ledger.toml"));
}

/// Nesting deep enough to overflow a recursive reader's stack (an abort, not an error) fits in a
/// file under its byte limit; the TOML reader refuses it.
#[test]
fn deeply_nested_toml_is_refused() {
    let deep = ["[".repeat(20_000), "{a=".repeat(20_000)].map(|open| format!("x = {open}"));
    let headers = format!("[{}b]\nc = 1\n", "a.".repeat(20_000));
    for text in deep.iter().chain([&headers]) {
        assert!((text.len() as u64) < PackLimits::default().max_toml_bytes);
        assert!(matches!(fantasymapcraft_pack::read_manifest(text.as_bytes(), &PackLimits::default()), Err(PackError::Parse { .. })));
    }
}

/// Every reader of a single file checks its limits as `Pack::load` does: a limit past its
/// ceiling is refused before anything is parsed, even for a valid file, and a file past its
/// byte limit is refused unparsed.
#[test]
fn single_file_readers_keep_the_limits() {
    use fantasymapcraft_pack::{read_look, read_manifest, read_palette, read_paper, read_recipe, read_symbol, read_theme};
    type Reader = fn(&[u8], &PackLimits) -> Result<(), PackError>;
    let readers: [(&[u8], Reader); 8] = [
        (MANIFEST, |b, l| read_manifest(b, l).map(drop)),
        (LOOK, |b, l| read_look(b, l).map(drop)),
        (crate::PALETTE, |b, l| read_palette(b, l).map(drop)),
        (crate::PAPER, |b, l| read_paper(b, l).map(drop)),
        (BRUSH, |b, l| read_recipe(b, l).map(drop)),
        (crate::HILL, |b, l| read_symbol(b, l).map(drop)),
        (crate::LEDGER, |b, l| fantasymapcraft_pack::read_ledger(b, l).map(drop)),
        (crate::THEME, |b, l| read_theme(b, l).map(drop)),
    ];
    let lifted = [
        PackLimits { max_toml_bytes: u64::MAX, ..PackLimits::default() },
        PackLimits { max_symbol_bytes: u64::MAX, ..PackLimits::default() },
        PackLimits { max_ledger_bytes: u64::MAX, ..PackLimits::default() },
    ];
    for (file, read) in readers {
        assert!(read(file, &PackLimits::default()).is_ok());
        for limits in &lifted {
            assert!(matches!(read(file, limits), Err(PackError::OutOfRange { .. })));
        }
        let tight = PackLimits { max_toml_bytes: 16, max_symbol_bytes: 16, max_ledger_bytes: 16, ..PackLimits::default() };
        assert!(matches!(read(file, &tight), Err(PackError::FileTooLarge { .. })));
    }
}

#[test]
fn a_style_may_draw_a_water_line_within_its_bounds() {
    let with_line = |line: &str| edit(LOOK, "[styles.\"world.land\"]", &format!("[styles.\"world.land\"]\nwater_line = {line}"));
    let ok = with_line("{ distance = 1.5, width = 0.15 }");
    let pack = load(&with(&files(), "looks/parchment.toml", &ok)).unwrap();
    let look = pack.look(&ItemId::new("parchment").unwrap()).unwrap();
    let land = look.styles.iter().find(|(k, _)| k.as_str() == "world.land").unwrap().1;
    assert_eq!(land.water_line.map(|w| (w.distance, w.width)), Some((1.5, 0.15)));
    for bad in [
        "{ distance = 0.0, width = 0.15 }",
        "{ distance = 65.0, width = 0.15 }",
        "{ distance = 1.5, width = -1.0 }",
        "{ distance = 1.5, width = 17.0 }",
        "{ distance = 1.5 }",
    ] {
        assert!(load(&with(&files(), "looks/parchment.toml", &with_line(bad))).is_err(), "{bad}");
    }
}

#[test]
fn area_slots_are_opt_in_known_sorted_and_unique() {
    assert!(basic().manifest().area_slots.is_empty(), "older packs opt in to nothing");
    let manifest = |slots: &str| format!("{}\narea_slots = {slots}\n", std::str::from_utf8(MANIFEST).unwrap());
    let valid = manifest("[\"terrain.hill\"]");
    let pack = load(&with(&files(), "pack.toml", valid.as_bytes())).unwrap();
    assert!(pack.is_area_slot("terrain.hill"));
    let unknown = manifest("[\"terrain.unknown\"]");
    let error = load(&with(&files(), "pack.toml", unknown.as_bytes())).unwrap_err().to_string();
    assert!(error.contains("terrain.unknown") && error.contains("area slot"), "{error}");
    let repeated = manifest("[\"terrain.hill\", \"terrain.hill\"]");
    let repeated = load(&with(&files(), "pack.toml", repeated.as_bytes())).unwrap_err().to_string();
    assert!(repeated.contains("area_slots") && repeated.contains("twice"), "{repeated}");
    let unsorted = manifest("[\"tree.conifer\", \"terrain.hill\"]");
    let unsorted = load(&with(&files(), "pack.toml", unsorted.as_bytes())).unwrap_err().to_string();
    assert!(unsorted.contains("area_slots") && unsorted.contains("not sorted"), "{unsorted}");
    assert_ne!(unsorted, repeated, "an unsorted list and a repeated entry say different things");
}

/// A pack may keep a slot for maps that have it and name the one to take instead: it fills areas as that one does, and both must be
/// its own, the one taken not kept itself, nor the kept one offered for areas.
#[test]
fn a_kept_slot_names_the_one_to_take_instead() {
    let hill = files().into_iter().find(|(path, _)| *path == "symbols/hill.toml").unwrap().1;
    let soft =
        String::from_utf8(hill.to_vec()).unwrap().replace("id = \"hill\"", "id = \"soft\"").replace("slot = \"terrain.hill\"", "slot = \"terrain.hill.soft\"");
    let with_line = |line: &str| {
        let manifest = format!("{}\n{line}\n", std::str::from_utf8(MANIFEST).unwrap());
        let mut files = with(&files(), "pack.toml", manifest.as_bytes());
        files.push(("symbols/soft.toml", soft.as_bytes()));
        load(&files)
    };
    let kept = "[kept_slots]\n\"terrain.hill\" = \"terrain.hill.soft\"";
    let pack = with_line(&format!("area_slots = [\"terrain.hill.soft\"]\n{kept}")).unwrap();
    assert_eq!(pack.instead_of("terrain.hill").map(|s| s.as_str()), Some("terrain.hill.soft"));
    assert!(pack.is_area_slot("terrain.hill") && pack.instead_of("terrain.hill.soft").is_none());
    assert!(!with_line(kept).unwrap().is_area_slot("terrain.hill") && basic().manifest().kept_slots.is_empty());
    // A pack for two kinds of map: what is taken instead is needed on each that has the kept one.
    let modes = |hill: &str, soft: &str| {
        let manifest = std::str::from_utf8(MANIFEST).unwrap().replace("modes = [\"world\"]", "modes = [\"world\", \"battle\"]");
        assert!(manifest.contains("battle"), "{manifest}");
        let manifest = format!("{manifest}\n{kept}\n");
        let plain = "[footprint]\nouter = [[0, 0], [0, 8], [8, 8], [8, 0]]\n[[parts]]\nrole = \"ink\"\nkind = \"ink\"\n[[parts.fill]]\nouter = [[0, 0], [0, 8], [8, 8], [8, 0]]\n";
        let one = |id: &str, slot: &str, mode: &str| {
            let head = format!(
                "id = \"{id}\"\nmode = \"{mode}\"\nslot = \"{slot}\"\nweight = 1\nview = \"oblique\"\nsize = [8, 8]\nanchor = [0, 0]\ndefault_size = 1024\n"
            );
            head + plain
        };
        let mut all: Vec<(String, String)> = Vec::new();
        for (slot, modes) in [("terrain.hill", hill), ("terrain.hill.soft", soft)] {
            for mode in modes.split(' ') {
                let id = format!("{}-{mode}", slot.replace('.', "-"));
                all.push((format!("symbols/{id}.toml"), one(&id, slot, mode)));
            }
        }
        let mut files = vec![("pack.toml", manifest.as_bytes())];
        files.extend(all.iter().map(|(path, text)| (path.as_str(), text.as_bytes())));
        load(&files).map(|_| ()).map_err(|e| e.to_string())
    };
    assert_eq!(modes("world", "world battle"), Ok(()));
    assert_eq!(modes("world battle", "world battle"), Ok(()));
    for (hill, soft, without) in [("world", "battle", "world"), ("world battle", "world", "battle")] {
        let why = modes(hill, soft).unwrap_err();
        assert!(why.contains("terrain.hill.soft") && why.contains(without), "{why}");
    }
    for (line, slot) in [
        ("[kept_slots]\n\"terrain.unknown\" = \"terrain.hill.soft\"", "terrain.unknown"),
        ("[kept_slots]\n\"terrain.hill\" = \"tree.unknown\"", "tree.unknown"),
        ("[kept_slots]\n\"terrain.hill\" = \"terrain.hill\"", "terrain.hill"),
        ("area_slots = [\"terrain.hill\"]\n[kept_slots]\n\"terrain.hill\" = \"terrain.hill.soft\"", "terrain.hill"),
    ] {
        let why = with_line(line).unwrap_err().to_string();
        assert!(why.contains(slot), "{line}: {why}");
    }
}

/// A pack may place a slot's drawings larger or smaller than they were drawn for; every other slot
/// keeps its size, and a size no symbol has, or out of bounds, is refused.
#[test]
fn a_manifest_sizes_the_symbols_of_the_slots_it_names() {
    let load = |sizes: &str| load(&with(&files(), "pack.toml", format!("{}\n[sizes]\n{sizes}\n", std::str::from_utf8(MANIFEST).unwrap()).as_bytes()));
    let (plain, sized) = (basic(), load("\"terrain.hill\" = 50").unwrap());
    for (a, b) in plain.symbols().zip(sized.symbols()) {
        let (was, now) = (a.info().default_size, b.info().default_size);
        assert_eq!(now < was, a.slot().as_str() == "terrain.hill", "{}", a.id());
        assert_eq!((a.size(), a.parts()), (b.size(), b.parts()), "the drawing itself is the same");
    }
    for (slot, percent) in [("terrain.unknown", 50), ("terrain.hill", 0), ("terrain.hill", 100_000)] {
        let why = load(&format!("\"{slot}\" = {percent}")).unwrap_err().to_string();
        assert!(why.contains(slot) && (percent == 50 || why.contains(&percent.to_string())), "{why}");
    }
}

#[test]
fn committed_world_manifests_offer_terrain_and_trees_for_areas_only() {
    for bytes in
        [include_bytes!("../../../../packs/world-parchment/pack.toml").as_slice(), include_bytes!("../../../../packs/world-pencil/pack.toml").as_slice()]
    {
        let manifest = fantasymapcraft_pack::read_manifest(bytes, &PackLimits::default()).unwrap();
        let slots: Vec<_> = manifest.area_slots.iter().map(|s| s.as_str()).collect();
        assert!(slots.contains(&"terrain.mountain") && slots.contains(&"terrain.hill"));
        assert!(slots.iter().any(|s| s.starts_with("terrain.range.")));
        assert!(slots.contains(&"tree.broadleaf") && slots.contains(&"tree.conifer"));
        assert!(slots.iter().all(|s| s.starts_with("terrain.") || s.starts_with("tree.")));
    }
}

/// `look` (TOML text) without its land style's coast table, which the fixture's looks end with.
fn without_coast(look: &[u8]) -> Vec<u8> {
    let text = std::str::from_utf8(look).unwrap();
    text.split("[styles.\"world.land\".coast]").next().unwrap().as_bytes().to_vec()
}

/// D187: a pack in format 2 may give a look's land style a coast table, which writes back as it was
/// read; one in format 1 may not, and says why; a format-1 pack without one still loads; formats
/// outside 1 to `PACK_FORMAT` are refused as before.
#[test]
fn format_two_carries_coast_treatments_and_format_one_refuses_them() {
    use fantasymapcraft_pack::{PACK_FORMAT, read_look};

    let pack = crate::load(&crate::ledgered()).unwrap();
    assert_eq!(pack.manifest().format, 2);
    for id in ["parchment", "parchment-print"] {
        let look = pack.look(&ItemId::new(id).unwrap()).unwrap();
        let land = look.styles.iter().find(|(k, _)| k.as_str() == "world.land").unwrap().1;
        assert!(land.coast.is_some(), "{id} has its coast");
        assert_eq!(&read_look(toml::to_string(look).unwrap().as_bytes(), &PackLimits::default()).unwrap(), look);
    }

    let v1 = edit(MANIFEST, "format = 2", "format = 1");
    let err = load(&with(&files(), "pack.toml", &v1)).unwrap_err();
    assert!(matches!(&err, PackError::NeedsFormat { feature: "coast", found: 1, needed: 2, .. }), "{err:?}");
    assert!(err.to_string().contains("format 2"), "{err}");

    let (plain, plain_print) = (without_coast(LOOK), without_coast(crate::PRINT_LOOK));
    let old = with(&with(&with(&files(), "pack.toml", &v1), "looks/parchment.toml", &plain), "looks/parchment-print.toml", &plain_print);
    let pack = load(&old).unwrap();
    assert!(pack.looks().all(|l| l.styles.values().all(|s| s.coast.is_none())));

    let of = |format: u32| load(&with(&files(), "pack.toml", &edit(MANIFEST, "format = 2", &format!("format = {format}")))).unwrap_err();
    assert!(matches!(of(0), PackError::Parse { entry, detail } if entry == "pack.toml" && detail.contains("format 0")));
    assert!(matches!(of(PACK_FORMAT + 1), PackError::Newer { .. }));
}

/// A coast follows the coasts of the land layer's regions: on any other style it is refused.
#[test]
fn a_coast_table_belongs_on_the_land_style() {
    use fantasymapcraft_pack::read_look;
    let text = std::str::from_utf8(LOOK).unwrap().replace("[styles.\"world.land\".coast]", "[styles.\"world.water\".coast]");
    let err = read_look(text.as_bytes(), &PackLimits::default()).unwrap_err();
    assert!(err.to_string().contains("world.water"), "{err}");
}

#[test]
fn coast_tables_outside_treatment_bounds_are_refused_with_their_field() {
    use fantasymapcraft_pack::look::{
        LINE_TOLERANCE_MU, MAX_BANDS, MAX_BREAKS, MAX_GROWTH, MAX_PEN_WIDTH_MU, MAX_RIPPLES, MAX_SMOOTHING_MU, MAX_WATER_DISTANCE_MU, MAX_WOBBLE_MU,
        MIN_PEN_WIDTH_MU,
    };
    use fantasymapcraft_pack::read_look;

    let with_coast = |body: &str| {
        let mut doc = without_coast(LOOK);
        doc.extend_from_slice(format!("[styles.\"world.land\".coast]\n{body}\n").as_bytes());
        read_look(&doc, &PackLimits::default()).unwrap_err().to_string()
    };

    let pen_w = MIN_PEN_WIDTH_MU * 256.0;
    let pen_reach = pen_w / 2.0; // zero swell and zero wobble
    let pen = format!("{{ width = {pen_w}, swell = 0.0, wobble = 0.0, breaks = 0.0 }}");

    let cases: Vec<(&str, String)> = vec![
        ("coast", "smoothing = 0.0".into()),
        ("coast.smoothing", "smoothing = -0.1\nshallows = { distance = 4.0, bands = 2, opacity = 0.4, colour = \"#9fb8b0\" }".into()),
        (
            "coast.smoothing",
            format!("smoothing = {}\nshallows = {{ distance = 16.0, bands = 2, opacity = 0.4, colour = \"#9fb8b0\" }}", MAX_SMOOTHING_MU + 0.1),
        ),
        (
            "pen.width",
            format!(
                "smoothing = 0.0\nripples = {{ count = 1, first = 2.0, spacing = 2.0, growth = 1.0, fade = 0.0, pen = {{ width = {}, swell = 0.0, wobble = 0.0, breaks = 0.0 }} }}",
                MIN_PEN_WIDTH_MU * 0.5
            ),
        ),
        (
            "pen.width",
            format!(
                "smoothing = 0.0\nripples = {{ count = 1, first = 10.0, spacing = 10.0, growth = 1.0, fade = 0.0, pen = {{ width = {}, swell = 0.0, wobble = 0.0, breaks = 0.0 }} }}",
                MAX_PEN_WIDTH_MU + 0.1
            ),
        ),
        (
            "pen.swell",
            format!(
                "smoothing = 0.0\nripples = {{ count = 1, first = 2.0, spacing = 2.0, growth = 1.0, fade = 0.0, pen = {{ width = {pen_w}, swell = 1.1, wobble = 0.0, breaks = 0.0 }} }}"
            ),
        ),
        (
            "pen.wobble",
            format!(
                "smoothing = 0.0\nripples = {{ count = 1, first = 10.0, spacing = 10.0, growth = 1.0, fade = 0.0, pen = {{ width = {pen_w}, swell = 0.0, wobble = {}, breaks = 0.0 }} }}",
                MAX_WOBBLE_MU + 0.1
            ),
        ),
        (
            "pen.breaks",
            format!(
                "smoothing = 0.0\nripples = {{ count = 1, first = 2.0, spacing = 2.0, growth = 1.0, fade = 0.0, pen = {{ width = {pen_w}, swell = 0.0, wobble = 0.0, breaks = {} }} }}",
                MAX_BREAKS + 0.05
            ),
        ),
        ("ripples.count", format!("smoothing = 0.0\nripples = {{ count = 0, first = 2.0, spacing = 2.0, growth = 1.0, fade = 0.0, pen = {pen} }}")),
        (
            "ripples.count",
            format!("smoothing = 0.0\nripples = {{ count = {}, first = 2.0, spacing = 2.0, growth = 1.0, fade = 0.0, pen = {pen} }}", MAX_RIPPLES + 1),
        ),
        (
            // Last ripple reaches past MAX_WATER_DISTANCE_MU even though first and spacing alone fit.
            "ripples.count",
            format!(
                "smoothing = 0.0\nripples = {{ count = 3, first = {}, spacing = {}, growth = 1.0, fade = 0.0, pen = {pen} }}",
                MAX_WATER_DISTANCE_MU * 0.5,
                MAX_WATER_DISTANCE_MU * 0.3
            ),
        ),
        (
            // First ripple does not clear pen.reach + smoothing + pen.width: ink could enter land.
            "ripples.first",
            format!(
                "smoothing = 1.0\nripples = {{ count = 1, first = {}, spacing = 2.0, growth = 1.0, fade = 0.0, pen = {pen} }}",
                1.0 + pen_reach + pen_w * 0.5
            ),
        ),
        (
            // Spacing no wider than twice pen.reach plus LINE_TOLERANCE_MU: adjacent ripples could touch.
            "ripples.spacing",
            format!(
                "smoothing = 0.0\nripples = {{ count = 2, first = 2.0, spacing = {}, growth = 1.0, fade = 0.0, pen = {pen} }}",
                2.0 * pen_reach + LINE_TOLERANCE_MU * 0.5
            ),
        ),
        (
            "ripples.growth",
            format!("smoothing = 0.0\nripples = {{ count = 2, first = 2.0, spacing = 2.0, growth = {}, fade = 0.0, pen = {pen} }}", MAX_GROWTH + 0.1),
        ),
        ("ripples.fade", format!("smoothing = 0.0\nripples = {{ count = 2, first = 2.0, spacing = 2.0, growth = 1.0, fade = -0.1, pen = {pen} }}")),
        ("shallows.bands", "smoothing = 0.0\nshallows = { distance = 4.0, bands = 0, opacity = 0.4, colour = \"#9fb8b0\" }".into()),
        ("shallows.bands", format!("smoothing = 0.0\nshallows = {{ distance = 8.0, bands = {}, opacity = 0.4, colour = \"#9fb8b0\" }}", MAX_BANDS + 1)),
        (
            // First band no wider than smoothing: leaves a sliver of sea between land and band.
            "shallows.distance",
            "smoothing = 2.0\nshallows = { distance = 4.0, bands = 2, opacity = 0.4, colour = \"#9fb8b0\" }".into(),
        ),
        ("shallows.opacity", "smoothing = 0.0\nshallows = { distance = 4.0, bands = 2, opacity = 0.0, colour = \"#9fb8b0\" }".into()),
        ("hexadecimal", "smoothing = 0.0\nshallows = { distance = 4.0, bands = 2, opacity = 0.4, colour = \"sea\" }".into()),
        (
            // Hatching near edge too close for smoothing + pen.reach + pen.width.
            "hatching.near",
            format!("smoothing = 1.0\nhatching = {{ near = {}, far = 5.0, spacing = 2.0, jitter = 0.2, pen = {pen} }}", 1.0 + pen_reach),
        ),
        (
            // Hatching band thinner than three pen widths.
            "hatching.far",
            format!("smoothing = 0.0\nhatching = {{ near = 2.0, far = {}, spacing = 2.0, jitter = 0.2, pen = {pen} }}", 2.0 + 2.5 * pen_w),
        ),
        (
            // Hatching stations no farther apart than twice pen.reach.
            "hatching.spacing",
            format!("smoothing = 0.0\nhatching = {{ near = 2.0, far = 5.0, spacing = {}, jitter = 0.2, pen = {pen} }}", 2.0 * pen_reach),
        ),
        ("hatching.jitter", format!("smoothing = 0.0\nhatching = {{ near = 2.0, far = 5.0, spacing = 2.0, jitter = 1.2, pen = {pen} }}")),
    ];

    for (expected, body) in cases {
        let message = with_coast(&body);
        assert!(message.contains(expected), "expected {expected:?} in {message:?} for:\n{body}");
    }
}
