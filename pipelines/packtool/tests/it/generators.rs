//! E1 on the generators (R4 plan §1): the reference generator, the kit's specimen of every
//! hand-kit primitive and (in the two relations below) Parchment's ink generators, Stone and
//! Timber's prop generators and Market Town's town generators (their digests are `ink.rs`'s,
//! `prop.rs`'s and `town.rs`'s). The same seed gives the same bytes, on every target; another seed
//! draws other geometry; what they write is canonical and inside its box.

use fantasymapcraft_base::Seed;
use fantasymapcraft_base::blake3;
use fantasymapcraft_pack::{Geometry, PackLimits, read_symbol};
use packtool::generators::{self, Candidate, KIT, REFERENCE, Theme};
use packtool::policy::Repo;

/// The built-in themes and the theme files that give symbols (Parchment's, Stone and Timber's,
/// Market Town's, Pencil's, Marker's).
fn themes() -> Vec<Theme> {
    let file = |id: &str| generators::theme(&Repo::here().unwrap(), id).unwrap();
    vec![REFERENCE, KIT, file("parchment"), file("stone-and-timber"), file("market-town"), file("pencil"), file("marker")]
}

fn candidates_of(theme: &Theme, seeds: impl IntoIterator<Item = u64>) -> Vec<Candidate> {
    let seeds: Vec<Seed> = seeds.into_iter().map(Seed).collect();
    generators::generate(theme, None, &seeds).unwrap()
}

fn candidates(seeds: impl IntoIterator<Item = u64>) -> Vec<Candidate> {
    candidates_of(&REFERENCE, seeds)
}

fn digest(candidates: Vec<Candidate>) -> String {
    let mut bytes = Vec::new();
    for c in candidates {
        bytes.extend(c.to_bytes().unwrap());
    }
    blake3::hash(&bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The one expected digest of the reference generator's candidates for seeds 1 to 12: BLAKE3 of
/// their files, in order. Byte identity across targets is the property itself (R4 plan §1, E1),
/// so this is one of the two tests that name an exact value; the merge gate runs it on Linux,
/// under Wine and on the boxes. A change to what the generator draws bumps its `VERSION` and this
/// digest together.
const EXPECTED: &str = "7e66129192ac17729c4e7a6f54dff9be6b9260bc2d8fadb1849c9f2b4338a9a4";

/// The same for the kit theme's specimens, every slot, seeds 1 to 4: every hand-kit primitive
/// draws the same bytes on every target. A change to what a primitive or specimen draws bumps
/// `kit::VERSION` and this digest together.
const EXPECTED_KIT: &str = "41e6cc65fea6e939b401ccf2a11870d850a4d704e3ff8d2f3dbb678e9debd1ac";

#[test]
fn the_reference_generator_matches_the_one_expected_digest() {
    assert_eq!(digest(candidates(1..=12)), EXPECTED, "the reference generator's bytes changed: on another target, or without a new VERSION");
}

#[test]
fn the_kit_matches_the_one_expected_digest() {
    assert_eq!(digest(candidates_of(&KIT, 1..=4)), EXPECTED_KIT, "the hand kit's bytes changed: on another target, or without a new kit::VERSION");
}

#[test]
fn the_same_seed_gives_the_same_bytes_and_another_seed_other_geometry() {
    let seeds = [1, 2, 3, 812_734, u64::MAX];
    for theme in &themes() {
        let first = candidates_of(theme, seeds);
        let again: Vec<Vec<u8>> = candidates_of(theme, seeds.into_iter().rev()).iter().map(|c| c.to_bytes().unwrap()).collect();
        let bytes: Vec<Vec<u8>> = first.iter().map(|c| c.to_bytes().unwrap()).collect();
        // Candidates come slot by slot, seeds in the order given: reverse each slot's run.
        let again: Vec<Vec<u8>> = again.chunks(seeds.len()).flat_map(|slot| slot.iter().rev().cloned()).collect();
        assert_eq!(bytes, again, "{}: a seed's bytes depend on nothing but the seed (not on run order)", theme.id);
        // The geometry alone: ids and comments differ by seed whatever the generator draws.
        let shapes: Vec<_> = first
            .iter()
            .map(|c| (c.slot.clone(), c.symbol.parts().iter().map(|p| p.geometry.clone()).collect::<Vec<_>>(), c.symbol.footprint().clone()))
            .collect();
        for (i, a) in shapes.iter().enumerate() {
            for b in shapes.iter().skip(i + 1).filter(|b| b.0 == a.0) {
                assert_ne!(a, b, "{}: two seeds drew the same {}", theme.id, a.0);
            }
        }
    }
}

/// `pack` refuses a fill that is not already canonical and any point, anchor or footprint outside
/// the box, so reading back equal is both relations. Inside is not enough: a generator's parts
/// are cut to the box, so a drawing that runs past it would be cut flat along its edge and still
/// lie inside. So no fill touches the box's sides or top (the base may stand on its bottom; a
/// symbol seen from above has none, so its bottom too).
#[test]
fn every_candidate_reads_back_canonical_and_inside_its_box() {
    let limits = PackLimits::default();
    for c in themes().iter().flat_map(|theme| candidates_of(theme, 1..=64)) {
        let bytes = c.to_bytes().unwrap();
        let read = read_symbol(&bytes, &limits).unwrap_or_else(|e| panic!("seed {}: pack refuses the candidate: {e}", c.seed.0));
        assert_eq!(read, c.symbol, "seed {}: the candidate does not read back as written", c.seed.0);
        let size = c.symbol.size();
        for part in c.symbol.parts() {
            if let Geometry::Fill(region) = &part.geometry
                && let Some(b) = region.bounds()
            {
                let from_above = c.symbol.info().view == fantasymapcraft_pack::View::TopDown;
                let clear = b.min().x > 0 && b.max().x < size.x && b.min().y > 0 && (!from_above || b.max().y < size.y);
                assert!(clear, "{} seed {}: a {:?} part touches the box's side or top, cut by it", c.slot, c.seed.0, part.role);
            }
        }
    }
}
