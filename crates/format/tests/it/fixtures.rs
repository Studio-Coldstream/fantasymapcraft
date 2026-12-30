//! Frozen painted maps from before shore tips (R5 CO2a a3): a bundle and a journal written at
//! 5b3151e1, before `PolygonEntry` and `SettledRun` gained `tips`, with the semantic hash, the
//! fingerprints and the content keys they had then. Our own work, no outside source: written once
//! by a throwaway test at that commit (`stack_settles` in `patch.rs`: a world map whose coast has
//! polygon fills, three settled into a base, that undone, settled again and one more settled over
//! the base), which is not kept; these files are never rewritten.
//!
//! - `painted-before-co2.bundle`: the map after the first settle (a base of settled runs and two
//!   polygon entries above it), as `bundle::write` wrote it.
//! - `painted-before-co2.journal`: the three settles after it, each `length u32 LE | bytes`.
//! - `painted-before-co2.hashes`: the coast's object id, then per state (the bundle's, then after
//!   each patch) the map's semantic hash, the coast's keyed and legacy fingerprints and the content
//!   keys of its base runs and entries, in order.

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_base::blake3::Hasher;
use fantasymapcraft_brush_model::Painted;
use fantasymapcraft_doc::{Bookkeeping, Map, Payload};
use fantasymapcraft_format::painted::{BindWork, binds, fingerprint, legacy_fingerprint};
use fantasymapcraft_format::{Build, BundleLimits, Patch, bundle, zip};

const BUNDLE: &[u8] = include_bytes!("fixtures/painted-before-co2.bundle");
const JOURNAL: &[u8] = include_bytes!("fixtures/painted-before-co2.journal");
const HASHES: &str = include_str!("fixtures/painted-before-co2.hashes");

/// The BLAKE3 of each file, recorded with them: the fixtures themselves are not edited.
const DIGESTS: [(&str, &[u8], &str); 3] = [
    ("bundle", BUNDLE, "792b4610cf627346485e35ffbcdc193b3d8c95ee98f4a6d4fb645751f6c3f4fc"),
    ("journal", JOURNAL, "657ecfad00e5d15039fe76e74db3c49c775fbf33d0103a6500c263a8004b73cf"),
    ("hashes", HASHES.as_bytes(), "3db3789f8ed5b40f3721db85b7110bc522ed8611e5696bac524974187461ac4f"),
];

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// What one state recorded: its line of `painted-before-co2.hashes`, as `state` writes one.
fn state(map: &Map, coast: ObjectId, k: usize) -> String {
    let painted = painted(map, coast);
    let keys: Vec<String> =
        painted.base.iter().flat_map(|b| b.runs.iter().map(|r| r.key())).chain(painted.entries.iter().map(|e| e.key())).map(|k| hex(k.as_bytes())).collect();
    format!(
        "state {k} semantic {} fingerprint {:016x} legacy {:016x} keys {}",
        map.semantic_hash(),
        fingerprint(painted),
        legacy_fingerprint(painted),
        keys.join(",")
    )
}

fn painted(map: &Map, coast: ObjectId) -> &Painted {
    match map.object(coast).map(|o| o.payload()) {
        Some(Payload::Painted { painted, .. }) => painted,
        other => panic!("the coast is not painted: {other:?}"),
    }
}

fn framed(mut rest: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    while !rest.is_empty() {
        let (len, tail) = rest.split_at(4);
        let (bytes, tail) = tail.split_at(u32::from_le_bytes(len.try_into().unwrap()) as usize);
        out.push(bytes);
        rest = tail;
    }
    out
}

fn before_of(p: &Patch) -> u64 {
    match p {
        Patch::PaintedEdit { before, .. } | Patch::StackEntryEdit { before, .. } | Patch::StackSettle { before, .. } => *before,
        other => panic!("not a painted patch: {other:?}"),
    }
}

/// Maps saved and journals written before shore tips read as they did: the bundle opens to the
/// same semantic hash, fingerprints and content keys; each frozen patch binds to the stack it was
/// made against by its content-key fingerprint (not the legacy one) and replays to the recorded
/// state; and the bundle's document and every patch are written again as the same bytes (a stream
/// without tips is unchanged byte for byte).
#[test]
fn painted_before_co2_replays_with_its_hashes_and_fingerprints() {
    for (name, bytes, digest) in DIGESTS {
        assert_eq!(hex(&Hasher::new().update(bytes).finalize()), digest, "the {name} fixture's bytes");
    }
    let mut lines = HASHES.lines();
    let coast = lines.next().and_then(|l| l.strip_prefix("object ")).and_then(|n| n.parse().ok()).and_then(ObjectId::from_raw).expect("the object line");
    let recorded: Vec<&str> = lines.collect();

    let mut bk = Bookkeeping::default();
    let opened = bundle::read(BUNDLE, &BundleLimits::default(), Build::Development, &mut bk).unwrap();
    assert_eq!(state(&opened.map, coast, 0), recorded[0], "the bundle opens as it was saved");
    let again = bundle::write(&opened.map, &bk, opened.floors.seq_high_water, &opened.stamp, &BundleLimits::default(), Build::Development).unwrap();
    let document = |bytes: &[u8]| zip::read(bytes, &BundleLimits::default()).unwrap().pop().unwrap().data.into_owned();
    // But for the grain in its settings, which nothing was drawn by and no map has any more.
    let then = String::from_utf8(document(BUNDLE)).unwrap();
    let gone = then.find(r#","tooth":{"#).map(|at| (at, at + then[at..].find('}').unwrap() + 1)).unwrap();
    let now = [&then[..gone.0], &then[gone.1..]].concat();
    assert!(document(&again) == now.into_bytes(), "the document is written again as the same bytes");

    let frozen = framed(JOURNAL);
    assert_eq!(frozen.len() + 1, recorded.len(), "a state per patch, after the bundle's");
    let mut map = opened.map;
    for (k, bytes) in frozen.iter().enumerate() {
        let patch = Patch::decode(bytes, Build::Development).unwrap();
        let mut work = BindWork::default();
        assert!(binds(painted(&map, coast), before_of(&patch), &mut work), "patch {k} binds");
        assert!(!work.legacy, "patch {k} binds by its content keys, not the legacy identity");
        map = patch.apply(Some(&map), &mut bk).unwrap();
        assert_eq!(state(&map, coast, k + 1), recorded[k + 1], "patch {k} replays to its state");
        assert_eq!(&patch.encode(Build::Development).unwrap(), bytes, "patch {k} is written as before");
    }
}

/// A tip table (R5 CO2a) is part of the identity a patch binds to: tipping the frozen coast's fill
/// or one of its settled runs gives fingerprints (keyed and legacy) and content keys of their own,
/// another table others again, and taking the tips away gives back the ones recorded before tips,
/// so a frozen `before` binds to the stack without tips and not to one with them.
#[test]
fn tips_change_the_fingerprint_and_their_absence_does_not() {
    use fantasymapcraft_brush_model::{BaseRun, Entry, EntryContent, PolygonEntry, SettledRun, TipRun, Tips};
    let coast = HASHES.lines().next().and_then(|l| l.strip_prefix("object ")).and_then(|n| n.parse().ok()).and_then(ObjectId::from_raw).unwrap();
    let recorded = HASHES.lines().nth(1).unwrap();
    let opened = bundle::read(BUNDLE, &BundleLimits::default(), Build::Development, &mut Bookkeeping::default()).unwrap();
    let before = painted(&opened.map, coast).clone();
    let field = |line: &str, name: &str| line.split(' ').skip_while(|w| *w != name).nth(1).unwrap().to_owned();
    let ids = |p: &Painted| (format!("{:016x}", fingerprint(p)), format!("{:016x}", legacy_fingerprint(p)));
    assert_eq!(ids(&before), (field(recorded, "fingerprint"), field(recorded, "legacy")), "as recorded before tips");

    let brush = |id: &str| fantasymapcraft_brush_model::BrushRef { id: fantasymapcraft_brush_model::BrushId::new(id).unwrap(), version: 1 };
    let table = |second: &str| Tips {
        moved: [0; 2],
        draw_scale: 1.0,
        runs: vec![TipRun { first_segment: 0, brush: brush("land-beach") }, TipRun { first_segment: 1, brush: brush(second) }],
    };
    let fill_at = before.entries.iter().position(|e| matches!(&**e, EntryContent::Polygon(_))).unwrap();
    let with_fill = |tips: Option<Tips>| {
        let mut p = before.clone();
        let EntryContent::Polygon(g) = p.entries[fill_at].to_content() else { unreachable!() };
        p.entries[fill_at] = Entry::polygon(PolygonEntry { tips, ..g }).unwrap();
        p
    };
    let with_run = |tips: Option<Tips>| {
        let mut p = before.clone();
        let run = &mut p.base.as_mut().unwrap().runs[0];
        let mut c = run.to_content();
        let segments = c.settled.as_ref().unwrap().segments;
        c.settled = Some(SettledRun { draw_scale: None, segments, tips });
        *run = BaseRun::new(c).unwrap();
        p
    };
    assert_eq!(ids(&with_fill(None)), ids(&before), "a fill's tips taken away");
    assert_eq!(ids(&with_run(None)), ids(&before), "a run's tips taken away");
    let variants = [
        ("fill, rocky", with_fill(Some(table("land-rocky")))),
        ("fill, ragged", with_fill(Some(table("land-ragged")))),
        ("run, rocky", with_run(Some(table("land-rocky")))),
        ("run, ragged", with_run(Some(table("land-ragged")))),
    ];
    let mut seen = vec![("without tips", ids(&before))];
    for (what, p) in &variants {
        let (keyed, legacy) = ids(p);
        for (other, (k, l)) in &seen {
            assert!(keyed != *k && legacy != *l, "{what} binds as {other} does");
        }
        assert!(!binds(p, fingerprint(&before), &mut BindWork::default()), "{what}: a patch made without tips binds to it");
        seen.push((what, (keyed, legacy)));
    }
}
