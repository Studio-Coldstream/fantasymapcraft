//! The stored outline's forms over a corpus of land stacks (plan P1b O3): the outline lives in
//! shared chunks in memory, while its serialized forms (format 0 bundles and journal patches), its
//! semantic hash and its `Debug` text (which the determinism replay hashes) stay what they were.
//!
//! The corpus: a comb coast of a few thousand vertices across many chunk cells, painted as a
//! polygon fill, then edited by discs and `land-rough` ribbons, adding and removing, that bridge
//! teeth (a lake), cut a tooth (an island), add a far island and an island in the lake, and take
//! land back; and a second object whose outline is owned by a settled base's run. Each version is
//! written as a bundle, the patches to it from the version before and back are encoded, and the
//! bytes, the semantic hash and the outlines' `Debug` text are hashed per version.

use fantasymapcraft_base::blake3::Hasher;
use fantasymapcraft_base::{Limits, MapId, Mu, ObjectId, Seed};
use fantasymapcraft_brush_model::outline::{OutlineCells, OutlineEdit, OwnerInterval};
use fantasymapcraft_brush_model::{
    Base, BaseRun, BaseRunContent, BrushId, BrushRef, Device, Entry, EntryContent, Knot, Mode, Outline, Owner, OwnerSpan, Painted, Part, PolygonEntry, Ribbon,
};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, MapMeta, ObjectContent, PaintedKind, Payload};
use fantasymapcraft_engine::apply_entry;
use fantasymapcraft_engine::looks::development_pack;
use fantasymapcraft_format::{Build, BundleLimits, Patch, Stamp, bundle, diff, zip};
use fantasymapcraft_geom::{BooleanBudget, CellIndex, CellSize, GridPoint, GridRect, MultiPolygon, Polygon, Ring, disc};
use fantasymapcraft_journal::Seq;

/// Quanta per map unit.
const MU: i64 = 1024;
/// The comb's teeth: 1024 map units long, a vertex every 4 map units, one tooth every 256 map
/// units, 128 thick.
const PITCH: i64 = 256;
const STEPS: i64 = 256;
const STEP: i64 = 4;

/// A small deterministic jitter of a tooth's vertex.
fn jitter(tooth: i64, i: i64, salt: u64, amplitude: i64) -> i64 {
    let mut z = (tooth as u64) << 40 ^ (i as u64) << 8 ^ salt;
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z % (2 * amplitude as u64 + 1)) as i64 - amplitude
}

/// The comb's one ring: `teeth` teeth along a spine at x = −128 map units.
fn comb(teeth: i64) -> Vec<GridPoint> {
    let mut points = Vec::new();
    for t in 0..teeth {
        for i in 0..=STEPS {
            points.push(GridPoint::new(i * STEP * MU + jitter(t, i, 1, MU), t * PITCH * MU + jitter(t, i, 2, 8 * MU)));
        }
        for i in (0..=STEPS).rev() {
            points.push(GridPoint::new(i * STEP * MU + jitter(t, i, 3, MU), (t * PITCH + PITCH / 2) * MU + jitter(t, i, 4, 8 * MU)));
        }
    }
    points.extend([GridPoint::new(-128 * MU, teeth * PITCH * MU), GridPoint::new(-128 * MU, -64 * MU)]);
    points
}

fn brush(id: &str, version: u32) -> BrushRef {
    BrushRef { id: BrushId::new(id).unwrap(), version }
}

fn meta() -> MapMeta {
    let half = 100_000 * MU;
    MapMeta {
        id: MapId::from_bytes([3; 16]),
        kind: MapKind::World,
        title: "Outline corpus".into(),
        extent: GridRect::new(GridPoint::new(-half, -half), GridPoint::new(half, half)),
        seed: Seed(0x03),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    }
}

fn polygon(bk: &mut Bookkeeping, body: MultiPolygon, mode: Mode) -> Entry {
    Entry::polygon(PolygonEntry { id: bk.ids.allocate().unwrap(), brush: brush("land.fill", 1), seed: Seed(5), mode, body, tips: None }).unwrap()
}

fn round(bk: &mut Bookkeeping, x: i64, y: i64, radius: f64, mode: Mode) -> Entry {
    let ring = disc(GridPoint::new(x * MU, y * MU), Mu(radius), Mu(0.25), 256, &Limits::default()).unwrap();
    polygon(bk, MultiPolygon::new([Polygon::new(ring, [])]), mode)
}

/// A `land-rough` ribbon along `path` (map units), drawn with a pen.
fn stroke(bk: &mut Bookkeeping, path: &[(i64, i64)], mode: Mode) -> Entry {
    let pack = development_pack().unwrap();
    let recipe = pack.brush("land-rough").unwrap();
    let draw_scale = 1.2;
    let mut u = 0;
    let mut last: Option<(i64, i64)> = None;
    let mut knots = Vec::new();
    for w in path.windows(2) {
        let ((x0, y0), (x1, y1)) = (w[0], w[1]);
        for k in 0..8 {
            let (x, y) = ((x0 * (8 - k) + x1 * k) * MU / 8, (y0 * (8 - k) + y1 * k) * MU / 8);
            if let Some((lx, ly)) = last {
                let (dx, dy) = ((x - lx) as f64, (y - ly) as f64);
                u += (dx * dx + dy * dy).sqrt().round() as i64;
            }
            last = Some((x, y));
            knots.push(Knot { x, y, u, dt_ms: 8, pressure: 50_000, tilt_x: 0, tilt_y: 0, twist: 0, speed: 200_000 });
        }
    }
    Entry::ribbon(Ribbon {
        id: bk.ids.allocate().unwrap(),
        brush: brush("land-rough", recipe.version),
        seed: Seed(11),
        hand_version: 1,
        mode,
        draw_scale,
        lattice_pitch: recipe.lattice_pitch(draw_scale).unwrap(),
        device: Device::Pen,
        parts: vec![Part { knots }],
        overrides: Default::default(),
    })
    .unwrap()
}

/// An outline owned by base run `run` alone: the star with a lake of region's corpus, each edge
/// its own segment of the base's outline.
fn based(run: ObjectId) -> Painted {
    let star: Vec<GridPoint> = (0..10)
        .map(|i| {
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(f64::from(i) / 10.0);
            let r = if i % 2 == 0 { 160.0 } else { 45.0 } * MU as f64;
            GridPoint::new(-20_000 * MU + (r * cos).round() as i64, (r * sin).round() as i64)
        })
        .collect();
    let lake = [(-12, -12), (12, -12), (12, 12), (-12, 12)].map(|(x, y)| GridPoint::new(-20_000 * MU + x * MU, y * MU));
    let limits = Limits::default();
    let region = MultiPolygon::new([Polygon::new(Ring::new(star, &limits).unwrap(), [Ring::new(lake, &limits).unwrap()])]);
    let mut segment = 0;
    let spans = region
        .rings()
        .map(|r| {
            r.points()
                .iter()
                .map(|&from| {
                    segment += 1;
                    OwnerSpan { from, interval: OwnerInterval { owner: Owner::BaseRun(run), segment: segment - 1, t: [0.0, 1.0] } }
                })
                .collect()
        })
        .collect();
    let outline = Outline::new(region, spans).unwrap();
    let base = Base {
        outline: outline.clone(),
        runs: vec![
            BaseRun::new(BaseRunContent {
                id: run,
                brush: brush("land-rough", 1),
                seed: Seed(7),
                overrides: Default::default(),
                channels: vec![],
                settled: None,
            })
            .unwrap(),
        ],
    };
    Painted { base: Some(base), entries: vec![], outline }
}

/// One edit of the corpus: the entry it applies, its ids from the bookkeeping.
type Edit = Box<dyn Fn(&mut Bookkeeping) -> Entry>;

/// The corpus's map versions, oldest first, with the bookkeeping as each was made. With `splice`,
/// each new version of the coast's outline is spliced from the one before (`Outline::splice`, by
/// the edit between them) instead of being the stack's own.
fn corpus(splice: bool) -> Vec<(Map, Bookkeeping)> {
    let pack = development_pack().unwrap();
    let limits = Limits::default();
    let mut bk = Bookkeeping::default();
    let map = Map::new(meta(), &mut bk).unwrap();
    let run = bk.ids.allocate().unwrap();
    let (map, _) = map
        .with_new_object(CoreKind::WorldLand, None, ObjectContent::new("Settled", Payload::Painted { kind: PaintedKind::Region, painted: based(run) }), &mut bk)
        .unwrap();
    let body = MultiPolygon::from_loops(&[comb(6)], &limits, &BooleanBudget::default()).unwrap();
    let fill = polygon(&mut bk, body, Mode::Add);
    let outline = apply_entry(&Outline::empty(), &fill, None, Mu(0.5), &limits).unwrap().outline;
    let painted = Painted { base: None, entries: vec![fill], outline };
    let (mut map, coast) =
        map.with_new_object(CoreKind::WorldLand, None, ObjectContent::new("Coast", Payload::Painted { kind: PaintedKind::Region, painted }), &mut bk).unwrap();
    let mut versions = vec![(map.clone(), bk.clone())];
    let edits: Vec<Edit> = vec![
        // A bridge between the first two teeth, closing a lake between them.
        Box::new(|bk| round(bk, 600, 190, 90.0, Mode::Add)),
        // A cut across the third tooth, leaving its tip an island.
        Box::new(|bk| stroke(bk, &[(800, 480), (820, 580), (840, 680)], Mode::Remove)),
        // A far island.
        Box::new(|bk| round(bk, 3000, 3000, 60.0, Mode::Add)),
        // An island in the lake.
        Box::new(|bk| round(bk, 600, 190, 30.0, Mode::Remove)),
        Box::new(|bk| round(bk, 600, 190, 12.0, Mode::Add)),
        // Land added along the fourth tooth's edge, and taken back from the fifth's.
        Box::new(|bk| stroke(bk, &[(100, 780), (400, 800), (700, 770)], Mode::Add)),
        Box::new(|bk| stroke(bk, &[(200, 1030), (500, 1060), (900, 1020)], Mode::Remove)),
        // A tooth's tip cut off and the spine notched.
        Box::new(|bk| round(bk, 1024, 1340, 40.0, Mode::Remove)),
        Box::new(|bk| round(bk, -128, 700, 20.0, Mode::Remove)),
    ];
    for edit in edits {
        let entry = edit(&mut bk);
        let Payload::Painted { kind, painted } = map.object(coast).unwrap().payload().clone() else { unreachable!() };
        let recipe = match &*entry {
            EntryContent::Ribbon(r) => pack.brush(r.brush.id.as_str()),
            EntryContent::Polygon(_) => None,
        };
        let mut outline = apply_entry(&painted.outline, &entry, recipe, Mu(0.5), &limits).unwrap().outline;
        if splice {
            let edit = OutlineEdit::between(&painted.outline, &outline);
            let (spliced, work) = painted.outline.splice(&edit).unwrap();
            assert!(spliced == outline && work.trees.fell_back == 0, "a spliced version differs from the stack's");
            outline = spliced;
        }
        let mut entries = painted.entries.clone();
        entries.push(entry);
        let content = ObjectContent::new("Coast", Payload::Painted { kind, painted: Painted { base: None, entries, outline } });
        map = map.with_object(coast, content, &mut bk).unwrap();
        versions.push((map.clone(), bk.clone()));
    }
    versions
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `map`'s bundle as version 0 wrote it, when the hashes below were recorded: every entry stored, version 0 in
/// `meta.json`, and the type maps had then.
fn version_0(map: &Map, bk: &Bookkeeping, seq: Seq, stamp: &Stamp) -> Vec<u8> {
    let limits = BundleLimits::default();
    let stored = bundle::write_checkpoint(map, bk, seq, stamp, &limits, Build::Development).unwrap();
    let mut entries = zip::read(&stored, &limits).unwrap();
    let now = format!(r#""version":{v}"#, v = bundle::VERSION);
    let meta = String::from_utf8(entries[1].data.to_vec()).unwrap();
    assert_eq!(meta.matches(&now).count(), 1, "{meta}");
    let old = r#""version":0,"min_reader":0,"unstable":true"#;
    let mut meta = meta.replace(r#","unstable":true"#, "").replace(&now, old);
    // What every file of the draft lists since a map's settings have no grain, and the grain.
    if let Some(at) = meta.find(r#","uses":["#) {
        let end = at + meta[at..].find(']').unwrap() + 1;
        meta.replace_range(at..end, "");
    }
    entries[1].data = meta.into_bytes().into();
    let document = String::from_utf8(entries[2].data.to_vec()).unwrap();
    let clip = r#""clip_to_paper":true"#;
    let grain = format!(r#"{clip},"tooth":{{"seed":{},"scale":1.0}}"#, map.meta().seed.0);
    entries[2].data = document.replacen(clip, &grain, 1).into_bytes().into();
    entries[0].data = bundle::FORMER_MIMETYPE.as_bytes().into();
    zip::write(&entries, &limits).unwrap()
}

/// Each version's bundle, patches to and from the version before, semantic hash and outlines'
/// `Debug` text and JSON, hashed.
fn hashes(versions: &[(Map, Bookkeeping)]) -> Vec<String> {
    let stamp = Stamp::new("0.0.0-test", 0, 0).unwrap();
    let mut found = Vec::new();
    let mut previous: Option<&Map> = None;
    for (k, (map, bk)) in versions.iter().enumerate() {
        let mut h = Hasher::new();
        h.update(&version_0(map, bk, Seq::new(k as u64), &stamp));
        if let Some(before) = previous {
            for (from, to) in [(before, map), (map, before)] {
                let mut replayed = from.clone();
                let mut session = bk.clone();
                for patch in diff(from, to).unwrap() {
                    replayed = patch.apply(Some(&replayed), &mut session).unwrap();
                    // Since P1b-D3b a changed painted object is written by what changed: hashed as
                    // the whole object it gives (the bytes the patch had before), and replayed.
                    let patch = match patch {
                        Patch::PaintedEdit { id, .. } => Patch::ObjectReplace { id, content: replayed.object(id).unwrap().content().clone() },
                        other => other,
                    };
                    h.update(&patch.encode(Build::Development).unwrap());
                }
                assert_eq!(replayed.semantic_hash(), to.semantic_hash(), "version {k}: the patches give the version");
            }
        }
        h.update(&map.semantic_hash().0);
        for object in map.objects().iter() {
            if let Payload::Painted { painted, .. } = object.payload() {
                h.update(format!("{:?}", painted.outline).as_bytes());
                h.update(serde_json::to_string(&painted.outline).unwrap().as_bytes());
            }
        }
        found.push(hex(&h.finalize()));
        previous = Some(map);
    }
    found
}

/// Every version of the corpus written as a bundle, the patches to it from the version before
/// and back encoded, its semantic hash and its outlines' `Debug` text hash to the bytes recorded
/// before the outline moved into chunks (P1b O3): the serialized forms are byte for byte what they
/// were, and the corpus really has outlines of many rings and chunks. Spliced from version to
/// version (P1b O4a), the coast's outlines give the same bytes. Since P1b-D3b the patches write a
/// changed coast by what changed: each such patch is replayed and hashed as the whole object it
/// gives, which is what was recorded.
#[test]
fn the_corpus_keeps_its_bundle_patch_hash_and_debug_bytes() {
    let versions = corpus(false);
    let found = hashes(&versions);
    let coast = versions.last().unwrap().0.objects().iter().find(|o| o.name() == "Coast").map(|o| o.payload().clone());
    let Some(Payload::Painted { painted, .. }) = coast else { panic!("no coast") };
    let (rings, most) = (painted.outline.ring_count(), painted.outline.rings().map(|r| r.chunks().count()).max().unwrap_or(0));
    assert!(rings >= 4 && most >= 8, "the corpus's coast has {rings} rings, the longest in {most} chunks");
    // Recorded on main at 74201cf, before the outline moved into chunks (Linux x86_64). Recorded
    // again at R5 LI1b for the semantic hash's encoding 2 (rivers gained a recipe version and an
    // irregularity), which changes every map's hash; with encoding 1, LI1b left all ten as they
    // were, so its bundle, patch and outline bytes are as before.
    let recorded = [
        "e785b9c9f35799313e708e4b2dfc8d7164a049f42a8d6389ffa6b37bb12365d1",
        "af1941de256411bbcceafa1cadd8cac56947155b9b876e844b8cdc5706959a62",
        "66461b67c949e698671567a5d5d850d60c676adb330b9faf49d16bf44335c5c8",
        "366cfad003ede1ee0a0e74c7fe65a1a8a5ed1669d1997865890fb3388f5f319b",
        "35c64e4c03100f65cf60609639055753e0c89e443e8ed514dc01273bdb8c3b54",
        "3469fc8c5a27c692eea0affec61f1e3cb9f8ba8b2b125d96ed787c067c0fc0ae",
        "2aeaef0ed8bdf5ccc2ac8b491fe122f65e70f9efcbaf0bee78f80337ddb88c96",
        "5323407220011d13c4ce06552ce9171fa0287795dcd81896095fc7671cab5276",
        "0fdfc8b3adcc770e2c7846606dc9e347fbb90f8f109f8e2fbf3236ff9273c450",
        "2e893b92853bfb8a119a9cb13fdd69d60a4c51a202704fc0bed24c9addbe823b",
    ];
    assert_eq!(found, recorded, "all hashes now: {found:#?}");
    assert_eq!(hashes(&corpus(true)), recorded, "spliced");
}

/// A cell index carried from each version of the corpus's coast to the next, and back to the first,
/// holds what a fresh index of each version holds, and is never built whole (P1b O4a).
#[test]
fn the_corpus_coast_carries_its_cell_index() {
    let limits = Limits::default();
    let size = CellSize::new(16).unwrap();
    let coasts: Vec<Outline> = corpus(true)
        .iter()
        .map(|(map, _)| match map.objects().iter().find(|o| o.name() == "Coast").map(|o| o.payload().clone()) {
            Some(Payload::Painted { painted, .. }) => painted.outline,
            _ => panic!("no coast"),
        })
        .collect();
    let mut cells = OutlineCells::new(&coasts[0], size, &limits).unwrap();
    for (k, outline) in coasts.iter().enumerate().chain(coasts.iter().enumerate().rev()) {
        assert_eq!(cells.carry(outline).unwrap().rebuilt, 0, "version {k}: built whole");
        let fresh = CellIndex::build(&outline.to_region(), size, &limits).unwrap();
        assert!(cells.index().contents() == fresh.contents(), "version {k}: the carried index differs from a fresh one");
    }
}
