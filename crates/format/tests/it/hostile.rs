//! Hostile input: archives outside what our writer makes, caps checked before anything is read,
//! and sweeps over bundle and patch bytes (never a panic or a hang; what is accepted is valid).

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_doc::map::MAX_TITLE;
use fantasymapcraft_doc::{Bookkeeping, CoreKind, MapKind};
use fantasymapcraft_format::bundle::{self, FORMER_MIMETYPE, MIMETYPE};
use fantasymapcraft_format::patch::MAX_PATCH_BYTES;
use fantasymapcraft_format::zip::{self, Entry};
use fantasymapcraft_format::{Build, BundleLimits, FormatError, Patch, Target};

use fantasymapcraft_journal::Seq;

use crate::{bundle_bytes, land, stamp, world};

fn read_with(bytes: &[u8], limits: &BundleLimits) -> Result<bundle::Opened, FormatError> {
    bundle::read(bytes, limits, Build::Development, &mut Bookkeeping::default())
}

fn read(bytes: &[u8]) -> Result<bundle::Opened, FormatError> {
    read_with(bytes, &BundleLimits::default())
}

/// `bytes` with every occurrence of `from` replaced by `to` (equal lengths).
fn replace(bytes: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    assert_eq!(from.len(), to.len());
    let mut out = bytes.to_vec();
    let mut i = 0;
    while i + from.len() <= out.len() {
        if &out[i..i + from.len()] == from {
            out[i..i + from.len()].copy_from_slice(to);
        }
        i += 1;
    }
    out
}

/// The offset of the central directory, from the end record.
fn directory_at(bytes: &[u8]) -> usize {
    let end = bytes.len() - 22;
    u32::from_le_bytes(bytes[end + 16..end + 20].try_into().unwrap()) as usize
}

fn not_a_map(r: Result<bundle::Opened, FormatError>) -> bool {
    matches!(r, Err(FormatError::NotAMap { .. }))
}

#[test]
fn archives_that_our_writer_would_not_make_are_refused() {
    let mut bk = Bookkeeping::default();
    let good = bundle_bytes(&world(&mut bk), &bk, 1);
    assert!(read(&good).is_ok());
    let (meta, document) = {
        let e = zip::read(&good, &BundleLimits::default()).unwrap();
        (e[1].data.to_vec(), e[2].data.to_vec())
    };
    let archive = |names: [&str; 3], datas: [&[u8]; 3]| {
        let entries: Vec<Entry> = names.iter().zip(datas).map(|(name, data)| Entry::stored(name, data)).collect();
        zip::write(&entries, &BundleLimits::default()).unwrap()
    };
    let m = MIMETYPE.as_bytes();

    // Cut anywhere, or with a byte after the end record.
    for cut in (0..good.len()).step_by(97).chain([good.len() - 1, good.len() - 22, 0]) {
        assert!(read(&good[..cut]).is_err(), "cut at {cut}");
    }
    assert!(not_a_map(read(&[good.clone(), vec![0]].concat())), "a byte after the end");

    // The mimetype first, ours, and exactly our three entries in order.
    assert!(not_a_map(read(&archive(["meta.json", "mimetype", "document.json"], [&meta, m, &document]))));
    assert!(not_a_map(read(&archive(["mimetype", "meta.json", "document.json"], [b"application/zip", &meta, &document]))));
    assert!(not_a_map(read(&archive(["mimetype", "document.json", "meta.json"], [m, &document, &meta]))));
    assert!(matches!(read(&archive(["mimetype", "meta.json", "preview.png"], [m, &meta, &document])), Err(FormatError::UnknownEntry { .. })));
    let four = zip::write(
        &[Entry::stored("mimetype", m), Entry::stored("meta.json", &meta), Entry::stored("document.json", &document), Entry::stored("extra", b"")],
        &BundleLimits::default(),
    )
    .unwrap();
    assert!(matches!(read(&four), Err(FormatError::UnknownEntry { .. })), "a fourth entry in a file of this version");
    let three = BundleLimits::new(64 << 20, 3, 32 << 20, 64 << 20).unwrap();
    assert!(matches!(read_with(&four, &three), Err(FormatError::TooManyEntries { max: 3 })));

    // Names: duplicates, case collisions, parent, absolute and backslashed paths. The writer
    // refuses them; patched in afterwards, the reader does too.
    let dup = archive(["mimetype", "meta.json", "xeta.json"], [m, &meta, &document]);
    for twin in [&b"meta.json"[..], b"META.JSON"] {
        let twins = replace(&dup, b"xeta.json", twin);
        let refused = zip::read(&twins, &BundleLimits::default());
        assert!(matches!(refused, Err(FormatError::NotAMap { what: "two entries have the same name" })), "{}", String::from_utf8_lossy(twin));
    }
    for bad in [&b"../a.json"[..], b"/meta.jso", b"a\\b.json", b"c:/a.json", b"a//b.json", b"./a.json"] {
        let named = archive(["mimetype", "meta.json", std::str::from_utf8(&b"zzzzzzzzz"[..bad.len()]).unwrap()], [m, &meta, &document]);
        assert!(not_a_map(read(&replace(&named, &b"zzzzzzzzz"[..bad.len()], bad))), "{}", String::from_utf8_lossy(bad));
        assert!(zip::check_name(std::str::from_utf8(bad).unwrap(), zip::MAX_NAME).is_err());
    }
    assert!(zip::write(&[Entry::stored("a", b""), Entry::stored("A", b"")], &BundleLimits::default()).is_err());

    // Compressed, encrypted or extra-field entries, and a local header that disagrees.
    let dir = directory_at(&good);
    for (at, what) in [(dir + 10, "method"), (dir + 8, "flags"), (dir + 30, "extra field length"), (8, "local method"), (6, "local flags")] {
        let mut bad = good.clone();
        bad[at] = 8;
        assert!(not_a_map(read(&bad)), "{what}");
    }

    // A damaged entry fails its checksum.
    let mut flipped = good.clone();
    let doc_at = dir - 10;
    flipped[doc_at] ^= 0x20;
    assert!(matches!(read(&flipped), Err(FormatError::Checksum { .. })));
}

#[test]
fn caps_are_checked_from_the_directory_before_any_entry_is_read() {
    let mut bk = Bookkeeping::default();
    let good = bundle::write_checkpoint(&world(&mut bk), &bk, Seq::new(1), &stamp(), &BundleLimits::default(), Build::Development).unwrap();
    caps_hold(&fantasymapcraft_testkit::newer::former_type(&good).unwrap(), FORMER_MIMETYPE);
    caps_hold(&good, MIMETYPE);
}

/// Every cap holds for `good`, a map file with its document stored, whose type is `mimetype`.
fn caps_hold(good: &[u8], mimetype: &str) {
    let good = good.to_vec();
    let len = good.len() as u64;

    // A bomb's claim: a stored entry declaring 4 GiB. Refused on the claim, not on the bytes.
    let dir = directory_at(&good);
    let third = dir + 46 + "mimetype".len() + 46 + "meta.json".len();
    let mut bomb = good.clone();
    for field in [third + 20, third + 24] {
        bomb[field..field + 4].copy_from_slice(&0xFFFF_FFF0u32.to_le_bytes());
    }
    assert!(matches!(read(&bomb), Err(FormatError::TooLarge { what: "entry", .. })));

    // The new default boundary, declared in a tiny archive with no such body. This must
    // fail on the directory's size, before reading/checksumming/deserializing that body.
    let over = u32::try_from(BundleLimits::default().max_entry_bytes() + 1).unwrap();
    let mut boundary = good.clone();
    for field in [third + 20, third + 24] {
        boundary[field..field + 4].copy_from_slice(&over.to_le_bytes());
    }
    assert!(matches!(read(&boundary), Err(FormatError::TooLarge { what: "entry", .. })));

    // Each cap, one below what this file needs.
    let small_entry = BundleLimits::new(len, 16, 1024, len).unwrap();
    assert!(matches!(read_with(&good, &small_entry), Err(FormatError::TooLarge { what: "entry", .. })));
    let small_total = BundleLimits::new(len, 16, len / 2, len / 2).unwrap();
    assert!(matches!(read_with(&good, &small_total), Err(FormatError::TooLarge { .. })));
    let small_file = BundleLimits::new(len - 1, 16, len - 1, len - 1).unwrap();
    assert!(matches!(read_with(&good, &small_file), Err(FormatError::TooLarge { what: "file", .. })));
    let few = BundleLimits::new(len, 2, len, len).unwrap();
    assert_eq!(read_with(&good, &few).unwrap_err(), FormatError::TooManyEntries { max: 2 });
    let exact = BundleLimits::new(len, 3, len, len).unwrap();
    assert!(read_with(&good, &exact).is_ok(), "at the caps exactly, it reads");

    let limits = BundleLimits::default();
    // An end record that claims more entries than the cap is refused before the directory is
    // walked.
    let mut many = good.clone();
    let end = many.len() - 22;
    many[end + 8..end + 12].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
    assert!(matches!(read(&many), Err(FormatError::TooManyEntries { .. })));

    // Entries that tell what the file is are stored and small: refused by their headers, not unpacked.
    let spaces = vec![b' '; 1 << 20];
    let m = mimetype.as_bytes();
    let packed = zip::write(&[Entry::stored("mimetype", m), Entry::deflated("meta.json", &spaces), Entry::stored("document.json", b"{}")], &limits);
    let mut packed = packed.unwrap();
    let body = 30 + "mimetype".len() + m.len() + 30 + "meta.json".len();
    packed[body] ^= 0xFF;
    assert!(not_a_map(read(&packed)), "a packed summary, whose damage is not looked at");
    let large = zip::write(&[Entry::stored("mimetype", m), Entry::stored("meta.json", &spaces), Entry::stored("document.json", b"{}")], &limits);
    assert!(matches!(read(&large.unwrap()), Err(FormatError::TooLarge { what: "meta.json", .. })));

    // A patch one byte past its cap is refused before it is parsed.
    let huge = vec![b' '; MAX_PATCH_BYTES + 1];
    assert!(matches!(Patch::decode(&huge, Build::Development), Err(FormatError::TooLarge { .. })));
}

/// A deflated entry gives exactly the bytes the directory declares, from exactly the bytes it has, or is refused.
#[test]
fn a_deflated_entry_that_does_not_unpack_to_its_declared_size_is_refused() {
    let data: Vec<u8> = (0..20_000u32).flat_map(|i| (i / 7).to_le_bytes()).collect();
    let limits = BundleLimits::default();
    let good = zip::write(&[Entry::stored("m", b"x"), Entry::deflated("d", &data)], &limits).unwrap();
    assert!(good.len() < data.len());
    assert_eq!(*zip::read(&good, &limits).unwrap()[1].data, *data);

    // The size unpacked, as both headers declare it: one less, one more, and more than the bytes could ever hold.
    let (local, central) = (30 + 1 + 1, directory_at(&good) + 46 + 1);
    let len = u32::try_from(data.len()).unwrap();
    let declared = |n: u32| {
        let mut bytes = good.clone();
        bytes[local + 22..local + 26].copy_from_slice(&n.to_le_bytes());
        bytes[central + 24..central + 28].copy_from_slice(&n.to_le_bytes());
        bytes
    };
    assert_eq!(declared(len), good);
    for n in [0, len - 1, len + 1] {
        assert!(matches!(zip::read(&declared(n), &limits), Err(FormatError::Checksum { .. })), "{n}");
    }
    let bomb = declared(u32::try_from(limits.max_total_bytes() - 1).unwrap());
    assert!(matches!(zip::read(&bomb, &limits), Err(FormatError::NotAMap { .. })), "more than it can unpack to, before it is tried");

    // Bytes after the stream's end, inside the entry.
    let packed = with_a_byte_hidden(&good, local, central);
    assert!(matches!(zip::read(&packed, &limits), Err(FormatError::Checksum { .. })), "hidden bytes");

    hammer(&HammerConfig::new("map file with a deflated entry", 1500), &good, |bytes| {
        if let Ok(entries) = zip::read(bytes, &BundleLimits::default()) {
            assert!(entries.iter().map(|e| e.data.len() as u64).sum::<u64>() <= BundleLimits::default().max_total_bytes());
        }
    });
}

/// `bytes` with one byte more at the end of its second entry, the last, and every size and offset made to agree.
fn with_a_byte_hidden(bytes: &[u8], local: usize, central: usize) -> Vec<u8> {
    let mut out = bytes.to_vec();
    let dir = directory_at(bytes);
    let end = bytes.len() - 22;
    let mut bump = |at: usize| {
        let n = u32::from_le_bytes(out[at..at + 4].try_into().unwrap()) + 1;
        out[at..at + 4].copy_from_slice(&n.to_le_bytes());
    };
    [local + 18, central + 20, end + 16].into_iter().for_each(&mut bump);
    out.insert(dir, 0);
    out
}

#[test]
fn bundles_from_hostile_bytes_are_refused_or_valid() {
    let mut bk = Bookkeeping::default();
    let seed = bundle_bytes(&world(&mut bk), &bk, 3);
    let check = |bytes: &[u8]| {
        let mut session = Bookkeeping::default();
        if let Ok(opened) = bundle::read(bytes, &BundleLimits::default(), Build::Development, &mut session) {
            assert!(opened.map.validate().is_ok(), "accepted but invalid");
            let again = bundle_bytes(&opened.map, &session, 3);
            let reread = read(&again).unwrap();
            assert_eq!(reread.map.semantic_hash(), opened.map.semantic_hash(), "accepted but does not round-trip");
        }
    };
    // The whole file: mostly the envelope's checks (a changed byte fails its checksum).
    hammer(&HammerConfig::new("format bundle", 1500), &seed, check);
    // Of the type maps had before.
    let former = fantasymapcraft_testkit::newer::former_type(&seed).unwrap();
    hammer(&HammerConfig::new("format bundle of the former type", 1500), &former, check);
    // A map with every kind R5 adds, whole and as its document.
    let every = bundle_bytes(&crate::every_kind(&mut bk), &bk, 4);
    check(&every);
    hammer(&HammerConfig::new("format bundle with every kind", 1500), &every, check);
    let document = zip::read(&every, &BundleLimits::default()).unwrap()[2].data.to_vec();
    let meta = zip::read(&every, &BundleLimits::default()).unwrap()[1].data.to_vec();
    let wrapped = move |bytes: &[u8]| {
        let entries = [Entry::stored("mimetype", MIMETYPE.as_bytes()), Entry::stored("meta.json", &meta), Entry::stored("document.json", bytes)];
        zip::write(&entries, &BundleLimits::default()).unwrap()
    };
    hammer(&HammerConfig::new("format bundle document.json with every kind", 1500), &document, move |bytes| check(&wrapped(bytes)));

    // With what a later program may keep beside it.
    let extras = fantasymapcraft_testkit::newer::with_extras(&seed, &[("extra/preview.png", b"a picture"), ("extra/b", &[0; 5000])]).unwrap();
    hammer(&HammerConfig::new("format bundle with entries below extra/", 1500), &extras, check);

    // The list of what a later program's map uses, which is read before anything else.
    let newer = fantasymapcraft_testkit::newer::file(&every).unwrap();
    hammer(&HammerConfig::new("format bundle of a later program", 1500), &newer, move |bytes| {
        if let Some(refused) = bundle::needs_newer(bytes) {
            assert!(refused.to_string().len() < 1024, "{refused}");
        }
        check(bytes);
    });
    let listed = zip::read(&newer, &BundleLimits::default()).unwrap()[1].data.to_vec();
    let d = document.clone();
    hammer(&HammerConfig::new("format bundle's list of features", 1500), &listed, move |bytes| {
        let entries = [Entry::stored("mimetype", MIMETYPE.as_bytes()), Entry::stored("meta.json", bytes), Entry::stored("document.json", &d)];
        let file = zip::write(&entries, &BundleLimits::default()).unwrap();
        if let Some(refused) = bundle::needs_newer(&file) {
            assert!(refused.to_string().chars().count() < 1024, "{refused}");
            assert_eq!(read(&file).unwrap_err(), refused);
        }
        check(&file);
    });

    // Each JSON entry inside an envelope with valid checksums, so the parsers see the mutations.
    let entries = zip::read(&seed, &BundleLimits::default()).unwrap();
    let (meta, document) = (entries[1].data.to_vec(), entries[2].data.to_vec());
    let wrap = |meta: &[u8], document: &[u8]| {
        let entries = [Entry::stored("mimetype", MIMETYPE.as_bytes()), Entry::stored("meta.json", meta), Entry::stored("document.json", document)];
        zip::write(&entries, &BundleLimits::default()).unwrap()
    };
    let (m, d) = (meta.clone(), document.clone());
    hammer(&HammerConfig::new("format bundle document.json", 1500), &document, move |bytes| check(&wrap(&m, bytes)));
    hammer(&HammerConfig::new("format bundle meta.json", 1500), &meta, move |bytes| check(&wrap(bytes, &d)));
}

#[test]
fn patches_from_hostile_bytes_are_refused_or_applied_through_doc() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let (map, ink) = map.with_new_object(CoreKind::WorldLand, None, crate::marks(&mut bk, 2), &mut bk).unwrap();
    let stroke = crate::ribbon(&mut bk.clone(), 9000);
    let content = land(&mut bk, 20_000, 512);
    let (map, area) = map.with_new_object(CoreKind::WorldTerrain, None, crate::fill_area(0, 2048), &mut bk).unwrap();
    let (map, oak) = map.with_new_object(CoreKind::WorldTerrain, None, crate::instance(10, Some((area, 3))), &mut bk).unwrap();
    let terrain = map.layer(CoreKind::WorldTerrain).unwrap().insert_into;
    let id = bk.ids.floor();
    let new_id = fantasymapcraft_base::ObjectId::from_raw(id).unwrap();
    let dm2 = crate::lines_and_labels(oak).map(|(core, content)| Patch::ObjectInsert { core, layer: None, id: new_id, content });
    // The variants this sweep did not yet hold (invariant 9, every kind): each seed applies to
    // the map it is hammered on, so a mutated-but-valid seed reaches `doc`, not only the decoder.
    // `CreateMap` is hammered separately below, as it applies only with no map.
    let water = map.layer(CoreKind::WorldWater).unwrap().insert_into;
    let moved_node = Patch::NodeMove { id: water, to: 2 };
    let shown = Patch::Visible { target: Target::Core(CoreKind::WorldNames), visible: false };
    let locked = Patch::Locked { target: Target::Node(terrain), locked: true };
    let mut paper_bk = bk.clone();
    paper_bk.ids.raise_floor(bk.ids.floor() + 1000);
    let papered = Patch::Paper { sheet: Some(crate::paper(&mut paper_bk)) };
    let removed_object = Patch::ObjectRemove { id: oak };
    let replaced_object = Patch::ObjectReplace { id: oak, content: crate::instance(-20, Some((area, 5))) };
    let sized = Patch::NodeSizeMultiplier { id: terrain, scale: Some(2.0) };
    for p in [&moved_node, &shown, &locked, &papered, &removed_object, &replaced_object, &sized] {
        assert!(p.apply(Some(&map), &mut bk.clone()).is_ok(), "the seed applies: {p:?}");
    }
    let mut spare_bk = bk.clone();
    let (spare_map, spare) = map.with_new_node(CoreKind::WorldLand, None, "Spare", false, &mut spare_bk).unwrap();
    let removed_node = Patch::NodeRemove { id: spare };
    assert!(removed_node.apply(Some(&spare_map), &mut spare_bk.clone()).is_ok(), "the seed applies: {removed_node:?}");
    let seeds = [
        Patch::ObjectInsert { core: CoreKind::WorldTerrain, layer: None, id: new_id, content: crate::instance(-10, Some((area, 4))) },
        Patch::ObjectInsert { core: CoreKind::WorldTerrain, layer: Some(terrain), id: new_id, content: crate::fill_area(-4096, 1024) },
        Patch::ObjectMeta { id: oak, name: "Old oak".into(), locked: true },
        Patch::NodeRename { id: terrain, name: "Woods".into() },
        Patch::NodeOpacity { id: terrain, opacity: 25 },
        Patch::StackEdit { id: ink, keep: 1, append: vec![stroke] },
        Patch::ObjectInsert { core: CoreKind::WorldLand, layer: None, id: fantasymapcraft_base::ObjectId::from_raw(id).unwrap(), content },
        Patch::NodeAdd {
            core: CoreKind::WorldWater,
            parent: None,
            name: "Lakes".into(),
            group: false,
            id: fantasymapcraft_doc::LayerId(fantasymapcraft_base::ObjectId::from_raw(id).unwrap()),
        },
        Patch::Settings { settings: map.settings().clone() },
        Patch::NodeRestore {
            core: CoreKind::WorldWater,
            index: 1,
            id: fantasymapcraft_doc::LayerId(fantasymapcraft_base::ObjectId::from_raw(id).unwrap()),
            parent: None,
            name: "Lakes".into(),
            group: true,
        },
        Patch::ObjectRestore {
            layer: map.layer(CoreKind::WorldLand).unwrap().insert_into,
            index: 0,
            id: fantasymapcraft_base::ObjectId::from_raw(id).unwrap(),
            content: land(&mut bk.clone(), 30_000, 256),
        },
        // R5 CO2a: a fill with shore tips, and a land whose settled run has them.
        Patch::ObjectInsert { core: CoreKind::WorldLand, layer: None, id: new_id, content: crate::tipped_land(&mut bk.clone(), 40_000, 512, false) },
        Patch::ObjectInsert { core: CoreKind::WorldLand, layer: None, id: new_id, content: crate::tipped_land(&mut bk.clone(), 40_000, 512, true) },
        // R5 WG2: generation records, with parameters and outputs to damage.
        Patch::Records { records: crate::every_kind(&mut bk.clone()).records().to_vec() },
        // R5 V3b: the map's title, spaced and empty (both valid as stored).
        Patch::MapTitle { title: "  Spaced  ".into() },
        Patch::MapTitle { title: String::new() },
        // R4 K1: a partial look with map overrides and its packs, and a symbol's style overrides.
        Patch::Look { look: look_seed(), packs: look_packs() },
        Patch::ObjectStyle {
            id: oak,
            style: fantasymapcraft_doc::StyleOverrides { colours: vec![fantasymapcraft_doc::RoleColour { role: ref_id("ink"), rgba: [200, 0, 0, 255] }] },
        },
        moved_node,
        shown,
        locked,
        papered,
        removed_object,
        replaced_object,
        sized,
    ];
    // P1b-D3b: a coast changed by a chunk patch (old pieces, new vertices with spans, a ring
    // replaced), and its undo.
    let mut coast_bk = bk.clone();
    let (coast_map, coast) = map.with_new_object(CoreKind::WorldLand, None, crate::coast(&mut coast_bk, 3000), &mut coast_bk).unwrap();
    let before = match coast_map.object(coast).unwrap().payload() {
        fantasymapcraft_doc::Payload::Painted { painted, .. } => painted.clone(),
        _ => unreachable!(),
    };
    let owner = fantasymapcraft_brush_model::Owner::Entry(before.entries[0].id());
    let after =
        fantasymapcraft_brush_model::Painted { outline: crate::patch::coast_version(3000, Some((1500, 2000)), Some(&before.outline), owner), ..before.clone() };
    let mut work = fantasymapcraft_brush_model::outline::DeltaWork::default();
    let chunked = [
        fantasymapcraft_format::painted_patch(coast, &before, &after, &mut work).unwrap(),
        fantasymapcraft_format::painted_patch(coast, &after, &before, &mut work).unwrap(),
    ];
    assert!(chunked.iter().all(|p| matches!(p, Patch::PaintedEdit { .. })), "{chunked:?}");
    let undone = chunked[0].apply(Some(&coast_map), &mut coast_bk.clone()).unwrap();
    assert!(chunked[1].apply(Some(&undone), &mut coast_bk.clone()).is_ok(), "the seeds apply");
    // P1b-T3 (D128): one entry below the top replaced, taken out and put in (`StackEntryEdit`), on the
    // coast with two fills above its own entry.
    let mut stacked = before.clone();
    for k in 0..2u64 {
        let ring = fantasymapcraft_geom::Ring::new(
            [(0, 0), (64, 0), (64, 64), (0, 64)].map(|(x, y)| fantasymapcraft_geom::GridPoint::new(x + 100 * k as i64, y)),
            &fantasymapcraft_base::Limits::default(),
        )
        .unwrap();
        stacked.entries.push(
            fantasymapcraft_brush_model::Entry::polygon(fantasymapcraft_brush_model::PolygonEntry {
                id: coast_bk.ids.allocate().unwrap(),
                brush: fantasymapcraft_brush_model::BrushRef { id: fantasymapcraft_brush_model::BrushId::new("land.fill").unwrap(), version: 1 },
                seed: fantasymapcraft_base::Seed(k),
                mode: fantasymapcraft_brush_model::Mode::Add,
                body: fantasymapcraft_geom::MultiPolygon::new([fantasymapcraft_geom::Polygon::new(ring, [])]),
                tips: None,
            })
            .unwrap(),
        );
    }
    let stacked_map = {
        let mut c = coast_map.object(coast).unwrap().content().clone();
        let fantasymapcraft_doc::Payload::Painted { painted, .. } = &mut c.payload else { unreachable!() };
        *painted = stacked.clone();
        coast_map.with_object(coast, c, &mut coast_bk).unwrap()
    };
    let mut restyled = stacked.clone();
    {
        let mut changed = restyled.entries[1].to_content();
        if let fantasymapcraft_brush_model::EntryContent::Polygon(e) = &mut changed {
            e.seed = fantasymapcraft_base::Seed(9);
        }
        restyled.entries[1] = fantasymapcraft_brush_model::Entry::new(changed).unwrap();
    }
    restyled.outline = after.outline.clone();
    let mut removed = stacked.clone();
    removed.entries.remove(1);
    let mut inserted = stacked.clone();
    let mut newcomer = stacked.entries[1].clone();
    {
        let mut changed = newcomer.to_content();
        if let fantasymapcraft_brush_model::EntryContent::Polygon(e) = &mut changed {
            e.id = coast_bk.ids.allocate().unwrap();
        }
        newcomer = fantasymapcraft_brush_model::Entry::new(changed).unwrap();
    }
    inserted.entries.insert(1, newcomer);
    let entry_edits = [restyled, removed, inserted].map(|new| fantasymapcraft_format::painted_patch(coast, &stacked, &new, &mut work).unwrap());
    assert!(entry_edits.iter().all(|p| matches!(p, Patch::StackEntryEdit { .. })), "{entry_edits:?}");
    for p in &entry_edits {
        assert!(p.apply(Some(&stacked_map), &mut coast_bk.clone()).is_ok(), "the seed applies: {p:?}");
    }
    // P1b-T4 (D130): a small coast's own entry settled into a base (`StackSettle`) under a fill,
    // and that undone (a coast of 200 vertices: the settle writes its base whole).
    let mut small_bk = bk.clone();
    let (small_map, small) = map.with_new_object(CoreKind::WorldLand, None, crate::coast(&mut small_bk, 200), &mut small_bk).unwrap();
    let mut unsettled = match small_map.object(small).unwrap().payload() {
        fantasymapcraft_doc::Payload::Painted { painted, .. } => painted.clone(),
        _ => unreachable!(),
    };
    unsettled.entries.push(stacked.entries[1].clone());
    let small_map = {
        let mut c = small_map.object(small).unwrap().content().clone();
        let fantasymapcraft_doc::Payload::Painted { painted, .. } = &mut c.payload else { unreachable!() };
        *painted = unsettled.clone();
        small_map.with_object(small, c, &mut small_bk).unwrap()
    };
    let settled = {
        let owner = unsettled.entries[0].id();
        let rename = |o: fantasymapcraft_brush_model::Owner| match o {
            fantasymapcraft_brush_model::Owner::Entry(e) if e == owner => fantasymapcraft_brush_model::Owner::BaseRun(e),
            o => o,
        };
        let outline = unsettled.outline.with_owners(&rename);
        let run = fantasymapcraft_brush_model::BaseRun::new(fantasymapcraft_brush_model::BaseRunContent {
            id: owner,
            brush: fantasymapcraft_brush_model::BrushRef { id: fantasymapcraft_brush_model::BrushId::new("land.fill").unwrap(), version: 1 },
            seed: fantasymapcraft_base::Seed(3),
            overrides: Default::default(),
            channels: Vec::new(),
            settled: Some(fantasymapcraft_brush_model::SettledRun { draw_scale: None, segments: 1 << 16, tips: None }),
        })
        .unwrap();
        fantasymapcraft_brush_model::Painted {
            base: Some(fantasymapcraft_brush_model::Base { outline: outline.clone(), runs: vec![run] }),
            entries: unsettled.entries[1..].to_vec(),
            outline,
        }
    };
    let settles = [
        fantasymapcraft_format::painted_patch(small, &unsettled, &settled, &mut work).unwrap(),
        fantasymapcraft_format::painted_patch(small, &settled, &unsettled, &mut work).unwrap(),
    ];
    assert!(settles.iter().all(|p| matches!(p, Patch::StackSettle { .. })), "{settles:?}");
    let settled_map = settles[0].apply(Some(&small_map), &mut small_bk.clone()).unwrap();
    assert!(settles[1].apply(Some(&settled_map), &mut small_bk.clone()).is_ok(), "the seeds apply");
    let moved = Patch::PaintedMove { id: small, before: fantasymapcraft_format::painted::fingerprint(&settled), by: [4099, -777] };
    assert!(moved.apply(Some(&settled_map), &mut small_bk.clone()).is_ok(), "the seed applies");
    for p in &dm2 {
        assert!(p.apply(Some(&map), &mut bk.clone()).is_ok(), "the seed applies: {p:?}");
    }
    for (i, (patch, (map, bk))) in seeds
        .iter()
        .chain(&dm2)
        .map(|p| (p, (&map, &bk)))
        .chain([(&chunked[0], (&coast_map, &coast_bk)), (&chunked[1], (&undone, &coast_bk))])
        .chain(entry_edits.iter().map(|p| (p, (&stacked_map, &coast_bk))))
        .chain([(&settles[0], (&small_map, &small_bk)), (&settles[1], (&settled_map, &small_bk))])
        .chain([(&removed_node, (&spare_map, &spare_bk)), (&moved, (&settled_map, &small_bk))])
        .enumerate()
    {
        let bytes = patch.encode(Build::Development).unwrap();
        let (map, bk) = (map.clone(), bk.clone());
        hammer(&HammerConfig::new(&format!("format patch {i}"), 1500), &bytes, move |bytes| {
            if let Ok(p) = Patch::decode(bytes, Build::Development) {
                let mut session = bk.clone();
                if let Ok(next) = p.apply(Some(&map), &mut session) {
                    assert!(next.validate().is_ok(), "applied but invalid");
                    // A chunk patch gives an outline in its canonical form, as read back.
                    if let Patch::PaintedEdit { id, .. } | Patch::StackEntryEdit { id, .. } | Patch::StackSettle { id, .. } = p
                        && let Some(fantasymapcraft_doc::Payload::Painted { painted, .. }) = next.object(id).map(|o| o.payload())
                    {
                        let read: fantasymapcraft_brush_model::Outline = serde_json::from_str(&serde_json::to_string(&painted.outline).unwrap()).unwrap();
                        assert!(read == painted.outline, "a chunk patch gave an outline that reads back otherwise");
                    }
                }
            }
        });
    }
    // `CreateMap` applies only with no map, so its seed is hammered on that side.
    let mut create_bk = Bookkeeping::default();
    let first = fantasymapcraft_doc::LayerId(fantasymapcraft_base::ObjectId::from_raw(create_bk.ids.floor()).unwrap());
    let created = Patch::CreateMap { meta: crate::meta(MapKind::World), first };
    assert!(created.apply(None, &mut create_bk).is_ok(), "the seed applies");
    let created_bytes = created.encode(Build::Development).unwrap();
    hammer(&HammerConfig::new("format patch create-map", 1500), &created_bytes, |bytes| {
        if let Ok(p) = Patch::decode(bytes, Build::Development)
            && let Ok(next) = p.apply(None, &mut Bookkeeping::default())
        {
            assert!(next.validate().is_ok(), "applied but invalid");
        }
    });
}

/// R5 V3b (C10): a title patch is bounded by `MAX_TITLE` bytes as it is read, before the text is
/// copied, and refused past it; within it any title is valid, empty or spaced, and applies as
/// stored, the rest of the meta untouched.
#[test]
fn a_title_past_max_title_is_refused_when_read_and_an_empty_or_spaced_one_is_valid() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let max = usize::try_from(MAX_TITLE).unwrap();
    let bytes = |title: String| Patch::MapTitle { title }.encode(Build::Development).unwrap();
    assert!(Patch::decode(&bytes("x".repeat(max)), Build::Development).is_ok(), "at the bound");
    for over in ["x".repeat(max + 1), "é".repeat(max / 2 + 1)] {
        let refused = Patch::decode(&bytes(over.clone()), Build::Development);
        assert!(matches!(&refused, Err(e) if e.to_string().contains("title")), "{} bytes: {refused:?}", over.len());
        assert!(Patch::MapTitle { title: over }.apply(Some(&map), &mut bk.clone()).is_err(), "and refused by `doc` when built in memory");
    }
    for title in ["", " ", "  Spaced  ", "\t\n"] {
        let p = Patch::decode(&bytes(title.into()), Build::Development).unwrap();
        let next = p.apply(Some(&map), &mut bk.clone()).unwrap();
        assert_eq!(next.meta().title, title, "applied exactly, not trimmed");
        assert_eq!(&next.with_title(map.meta().title.clone()).unwrap().semantic_hash(), &map.semantic_hash(), "only the title changed");
    }
}

/// One group's records as a hostile sweep damages them: `length u32 LE | payload`, repeated. A
/// length past the bytes left ends the group there.
fn records_of(bytes: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut rest = bytes;
    while let Some((len, tail)) = rest.split_at_checked(4) {
        let len = u32::from_le_bytes(len.try_into().unwrap()) as usize;
        let Some((record, tail)) = tail.split_at_checked(len) else { break };
        out.push(record);
        rest = tail;
    }
    out
}

/// A patch in parts, its records damaged anywhere (headers, bodies, the framing between them),
/// is refused or assembles to a patch that applies through `doc`'s checks or is refused by them:
/// never a panic, a hang or an allocation the bytes do not carry.
#[test]
fn patch_parts_from_hostile_bytes_are_refused_or_assemble_to_a_valid_patch() {
    use fantasymapcraft_format::parts::{Assembler, PART_HEADER, Records};
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let content = land(&mut bk, 20_000, 512);
    let id = fantasymapcraft_base::ObjectId::from_raw(bk.ids.floor()).unwrap();
    let patch = Patch::ObjectInsert { core: CoreKind::WorldLand, layer: None, id, content };
    assert!(patch.apply(Some(&map), &mut bk.clone()).is_ok(), "the seed applies");
    let Records::Parts(parts) = patch.encode_records(Build::Development, PART_HEADER + 96).unwrap() else { panic!("not in parts") };
    let seed: Vec<u8> = parts.iter().flat_map(|p| (p.len() as u32).to_le_bytes().into_iter().chain(p.iter().copied())).collect();
    hammer(&HammerConfig::new("format patch parts", 3000), &seed, move |bytes| {
        let mut a = Assembler::new();
        for record in records_of(bytes) {
            match a.push(record, Build::Development) {
                Ok(Some(p)) => {
                    if let Ok(next) = p.apply(Some(&map), &mut bk.clone()) {
                        assert!(next.validate().is_ok(), "applied but invalid");
                    }
                }
                Ok(None) => {}
                Err(_) => return,
            }
        }
        let _ = a.finish();
    });
}

#[test]
fn stroke_recovery_envelopes_from_hostile_bytes_are_refused_or_valid() {
    use fantasymapcraft_format::StrokeRecovery;
    use fantasymapcraft_format::patch::MAX_RECOVERY_BYTES;
    let seed = crate::envelope(6).encode(Build::Development).unwrap();
    hammer(&HammerConfig::new("format stroke recovery", 3000), &seed, |bytes| {
        if let Ok(envelope) = StrokeRecovery::decode(bytes, Build::Development) {
            let again = envelope.encode(Build::Development).expect("accepted but not writable");
            assert_eq!(StrokeRecovery::decode(&again, Build::Development).unwrap(), envelope, "accepted but does not round-trip");
        }
    });
    // A new object in a named user layer (`layer: Some(..)`), in another core layer.
    let mut layered = crate::envelope(6);
    layered.target = fantasymapcraft_format::RecoveryTarget::New {
        kind: fantasymapcraft_doc::PaintedKind::Region,
        core: CoreKind::WorldWater,
        layer: Some(fantasymapcraft_doc::LayerId(fantasymapcraft_base::ObjectId::from_raw(9).unwrap())),
    };
    let layered = layered.encode(Build::Development).unwrap();
    hammer(&HammerConfig::new("format stroke recovery in a user layer", 1500), &layered, |bytes| {
        if let Ok(envelope) = StrokeRecovery::decode(bytes, Build::Development) {
            let again = envelope.encode(Build::Development).expect("accepted but not writable");
            assert_eq!(StrokeRecovery::decode(&again, Build::Development).unwrap(), envelope, "accepted but does not round-trip");
        }
    });

    // A sample count past what the bytes hold is refused before anything is allocated.
    let count_at = seed.len() - 6 * (1 + 4 * 8 + 4 * 4) - 4;
    let mut huge = seed.clone();
    huge[count_at..count_at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(StrokeRecovery::decode(&huge, Build::Development).is_err());
    // An envelope past one sealed input is refused before it is read.
    assert!(matches!(StrokeRecovery::decode(&vec![0; MAX_RECOVERY_BYTES + 1], Build::Development), Err(FormatError::TooLarge { .. })));
}

fn ref_id(s: &str) -> fantasymapcraft_doc::RefId {
    fantasymapcraft_doc::RefId::new(s).unwrap()
}

/// The packs [`look_seed`] names: `world`'s and another.
fn look_packs() -> Vec<fantasymapcraft_doc::PackRef> {
    let pack = |id: &str, version| fantasymapcraft_doc::PackRef { id: ref_id(id), version, content_hash: [9; 32], name: None };
    vec![pack("core", 3), pack("other-kit", 1)]
}

/// Colours from another pack's look, every other group `core`'s inked, with map overrides.
fn look_seed() -> fantasymapcraft_doc::MapLook {
    use fantasymapcraft_doc::{LookGroup, LookOverrides, MapLook, PackItemRef, RoleColour};
    let item = |pack: &str, look: &str| PackItemRef { pack: ref_id(pack), id: ref_id(look) };
    let colours = vec![RoleColour { role: ref_id("ink"), rgba: [1, 2, 3, 255] }, RoleColour { role: ref_id("sea"), rgba: [4, 5, 6, 128] }];
    MapLook {
        overrides: LookOverrides { colours, grid_opacity: Some(30), outlines: Vec::new() },
        ..MapLook::uniform(item("core", "inked")).with_group(LookGroup::Colours, Some(item("other-kit", "sepia")))
    }
}

/// A Battle map holding `plan` in its Walls layer, as doc takes it (doc checks the plan's shape, not its geometry).
fn battle_with(plan: fantasymapcraft_doc::WallPlan) -> (fantasymapcraft_doc::Map, Bookkeeping) {
    let mut bk = Bookkeeping::default();
    let map = fantasymapcraft_doc::Map::new(crate::meta(MapKind::Battle), &mut bk).unwrap();
    let content = fantasymapcraft_doc::ObjectContent::new("Rooms and walls", fantasymapcraft_doc::Payload::WallPlan(plan));
    let (map, _) = map.with_new_object(CoreKind::BattleWalls, None, content, &mut bk).unwrap();
    (map, bk)
}

/// Plans doc takes but `battle` refuses: two walls that cross, a corner off its wall's line, an opening wider than
/// its wall, and a room named on both sides of no wall round it (two faces for one room).
fn hostile_plans() -> Vec<(&'static str, fantasymapcraft_doc::WallPlan)> {
    use fantasymapcraft_geom::GridPoint as P;
    let good = crate::spec::wall_plan();
    let free = |id, a: P, b: P| fantasymapcraft_doc::PlanWall {
        drawn_as: None,
        id,
        a,
        b,
        support: [a, b],
        material: fantasymapcraft_doc::WallMaterial::Stone,
        blocks: true,
        left: None,
        right: None,
        free: true,
    };
    let mut crossing = fantasymapcraft_doc::WallPlan::empty(16);
    crossing.walls = vec![free(1, P::new(0, 0), P::new(64, 0)), free(2, P::new(32, -32), P::new(32, 32))];
    crossing.next_wall = 3;
    let mut astray = fantasymapcraft_doc::WallPlan::empty(16);
    astray.walls = vec![fantasymapcraft_doc::PlanWall { support: [P::new(0, 0), P::new(64, 0)], ..free(1, P::new(0, 0), P::new(64, 3)) }];
    astray.next_wall = 2;
    let mut wide = good.clone();
    if let Some(o) = wide.openings.first_mut() {
        o.width = 1 << 12;
    }
    let mut torn = good.clone();
    // The shared wall's room on one side taken off: that room no longer closes round its ground.
    if let Some(w) = torn.walls.iter_mut().find(|w| w.left.is_some() && w.right.is_some()) {
        w.right = None;
    }
    vec![("crossing walls", crossing), ("a corner off its line", astray), ("an opening wider than its wall", wide), ("a room torn open", torn)]
}

/// A wall plan is read through `battle`'s own check as well as doc's: hostile bytes are refused or give a plan
/// `battle` takes; a plan doc takes but `battle` refuses is refused whole, in a bundle and in a patch.
#[test]
fn wall_plans_from_hostile_bytes_are_refused_or_a_plan() {
    let (map, bk) = battle_with(crate::spec::wall_plan());
    let seed = bundle_bytes(&map, &bk, 3);
    let check = |bytes: &[u8]| {
        if let Ok(opened) = read(bytes) {
            for o in opened.map.objects().iter() {
                if let fantasymapcraft_doc::Payload::WallPlan(p) = o.payload() {
                    assert!(fantasymapcraft_battle::stored::read(p).is_ok(), "accepted a plan battle refuses");
                }
            }
        }
    };
    check(&seed);
    assert!(read(&seed).is_ok(), "the seed reads");
    let entries = zip::read(&seed, &BundleLimits::default()).unwrap();
    let (meta, document) = (entries[1].data.to_vec(), entries[2].data.to_vec());
    hammer(&HammerConfig::new("format bundle with a wall plan", 1500), &document, move |bytes| {
        let entries = [Entry::stored("mimetype", MIMETYPE.as_bytes()), Entry::stored("meta.json", &meta), Entry::stored("document.json", bytes)];
        check(&zip::write(&entries, &BundleLimits::default()).unwrap())
    });
    let (empty, empty_bk) = {
        let mut bk = Bookkeeping::default();
        (fantasymapcraft_doc::Map::new(crate::meta(MapKind::Battle), &mut bk).unwrap(), bk)
    };
    for (what, plan) in hostile_plans() {
        let (map, bk) = battle_with(plan.clone());
        assert!(matches!(read(&bundle_bytes(&map, &bk, 3)), Err(FormatError::Plan(_))), "{what}: a bundle is refused");
        let content = fantasymapcraft_doc::ObjectContent::new("Rooms and walls", fantasymapcraft_doc::Payload::WallPlan(plan));
        let id = fantasymapcraft_base::ObjectId::from_raw(empty_bk.ids.floor() + 1).unwrap();
        let insert = Patch::ObjectInsert { core: CoreKind::BattleWalls, layer: None, id, content };
        assert!(matches!(insert.apply(Some(&empty), &mut empty_bk.clone()), Err(FormatError::Plan(_))), "{what}: a patch is refused");
    }
}

/// Review of #883: a map holds one wall plan, and its next ids run from 1 to the largest. A bundle holding a second
/// plan, or a counter out of range, is refused, and so is a journal patch that would add a second (what recovery
/// replays); a plan at its largest ids reads, and the sweep over it finds nothing accepted that should not be.
#[test]
fn a_second_wall_plan_or_a_counter_past_the_largest_is_refused_in_a_bundle_and_a_patch() {
    let (map, bk) = battle_with(crate::spec::wall_plan());
    let seed = bundle_bytes(&map, &bk, 3);
    let entries = zip::read(&seed, &BundleLimits::default()).unwrap();
    let (meta, document) = (entries[1].data.to_vec(), entries[2].data.to_vec());
    let rezip = move |document: &[u8]| {
        let entries = [Entry::stored("mimetype", MIMETYPE.as_bytes()), Entry::stored("meta.json", &meta), Entry::stored("document.json", document)];
        zip::write(&entries, &BundleLimits::default()).unwrap()
    };
    let json: serde_json::Value = serde_json::from_slice(&document).unwrap();
    let objects = json["map"]["objects"].as_array().or(json["objects"].as_array()).expect("the document lists its objects");
    let at = if json["map"]["objects"].is_array() { "/map/objects" } else { "/objects" };
    assert_eq!(objects.len(), 1);
    // A second plan, a copy of the first under another id.
    let mut doubled = json.clone();
    let list = doubled.pointer_mut(at).unwrap().as_array_mut().unwrap();
    let mut copy = list[0].clone();
    copy["id"] = serde_json::json!(copy["id"].as_u64().unwrap() + 1000);
    list.push(copy);
    assert!(read(&rezip(&serde_json::to_vec(&doubled).unwrap())).is_err(), "a bundle of two plans is read");
    // Counters out of range, and at the largest.
    let max = fantasymapcraft_doc::wall_plan::MAX_PLAN_ID;
    for (n, ok) in [(0, false), (max + 1, false), (u64::MAX, false), (max, true)] {
        let mut changed = json.clone();
        let list = changed.pointer_mut(at).unwrap().as_array_mut().unwrap();
        list[0]["content"]["payload"]["wall_plan"]["next_opening"] = serde_json::json!(n);
        let bytes = rezip(&serde_json::to_vec(&changed).unwrap());
        assert_eq!(read(&bytes).is_ok(), ok, "a next opening id of {n}");
        if ok {
            let rezip = rezip.clone();
            hammer(&HammerConfig::new("format bundle with a wall plan at its largest ids", 1000), &serde_json::to_vec(&changed).unwrap(), move |bytes| {
                if let Ok(opened) = read(&rezip(bytes)) {
                    let plans = opened.map.objects().iter().filter(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::WallPlan(_))).count();
                    assert!(plans <= 1, "accepted a map of {plans} plans");
                }
            });
        }
    }
    // A patch adding a second plan, as the journal would replay it.
    let content = fantasymapcraft_doc::ObjectContent::new("More rooms", fantasymapcraft_doc::Payload::WallPlan(fantasymapcraft_doc::WallPlan::empty(16)));
    let id = fantasymapcraft_base::ObjectId::from_raw(bk.ids.floor() + 1).unwrap();
    let insert = Patch::ObjectInsert { core: CoreKind::BattleWalls, layer: None, id, content };
    assert!(insert.apply(Some(&map), &mut bk.clone()).is_err(), "a patch adding a second plan applies");
}
