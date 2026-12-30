//! The determinism contract (architecture §4.3): the dry marks and lattice samples of a fixed
//! corpus hash to the same bytes on every target. The hashes were recorded once (Linux x86_64); a
//! target whose arithmetic drifts, or a change to the canonical rules, fails here.

use fantasymapcraft_base::Mu;
use fantasymapcraft_base::blake3;
use fantasymapcraft_brush::OutTaper;
use fantasymapcraft_geom::MultiPolygon;

use crate::{Q, dry, line, solid_rough, spiral, zigzag};

/// BLAKE3 of a body: polygon, ring and vertex counts and every coordinate, little-endian.
fn hash(region: &MultiPolygon) -> String {
    let mut h = blake3::Hasher::new();
    h.update(&(region.polygons().len() as u64).to_le_bytes());
    for polygon in region.polygons() {
        h.update(&(polygon.holes().len() as u64).to_le_bytes());
        for ring in polygon.rings() {
            h.update(&(ring.points().len() as u64).to_le_bytes());
            for p in ring.points() {
                h.update(&p.x.to_le_bytes());
                h.update(&p.y.to_le_bytes());
            }
        }
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// The dry marks of a fixed corpus hash to the same bytes on every target: contouring, fitting,
/// the tile cuts and composition are canonical arithmetic.
#[test]
fn the_corpus_hashes_to_the_recorded_dry_marks() {
    use crate::dry::inky;
    use crate::lattice::all_at_once;
    use fantasymapcraft_base::Limits;
    use fantasymapcraft_brush_model::recipe::Compose;
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Recipe};
    use fantasymapcraft_geom::{BooleanBudget, GridPoint, Polygon, Ring};
    use fantasymapcraft_marks::{DryBudget, InkShapes, MarkEntry, TileKey, TileRange, compose_tile, ink_shapes_in, tiles_reading};

    let ink = |recipe: &Recipe, knots: &[fantasymapcraft_brush_model::Knot]| -> InkShapes {
        let s = all_at_once(recipe, 1.0, knots, None).1;
        let range = TileRange::around(tiles_reading(s.store().pages().map(|(k, _)| k), s.look().pitch())).unwrap();
        ink_shapes_in(s.store(), s.look(), range, &Limits::default(), &DryBudget::of(&recipe.budget)).unwrap()
    };
    let levels = |i: &InkShapes| -> String {
        let mut h = blake3::Hasher::new();
        for shape in std::iter::once(&i.silhouette).chain(i.levels.iter().map(|l| &l.shape)) {
            h.update(hash(shape).as_bytes());
        }
        h.finalize().iter().map(|b| format!("{b:02x}")).collect()
    };
    let near: Vec<_> = crate::line(12, 10 * Q, |_| 50_000).into_iter().map(|k| fantasymapcraft_brush_model::Knot { x: k.x + 20 * Q, y: 40 * Q, ..k }).collect();
    let other: Vec<_> = near.iter().map(|k| fantasymapcraft_brush_model::Knot { y: 45 * Q, ..*k }).collect();
    let (a, b) = (ink(&inky(), &near), ink(&inky(), &other));
    let r = Ring::new(
        [GridPoint::new(60 * Q, 30 * Q), GridPoint::new(60 * Q, 60 * Q), GridPoint::new(80 * Q, 60 * Q), GridPoint::new(80 * Q, 30 * Q)],
        &Limits::default(),
    )
    .unwrap();
    let eraser = MultiPolygon::new([Polygon::new(r, [])]);
    let brush = BrushRef { id: BrushId::new("p1.dry").unwrap(), version: 1 };
    let composed = |entries: &[MarkEntry<'_, u8>]| -> String {
        let paths = compose_tile(entries, TileKey { x: 0, y: 0 }, &Limits::default(), &BooleanBudget::default()).unwrap();
        let mut h = blake3::Hasher::new();
        for p in paths {
            h.update(&(p.entries.start as u64).to_le_bytes());
            h.update(&(p.level as u64).to_le_bytes());
            h.update(hash(&p.shape).as_bytes());
        }
        h.finalize().iter().map(|b| format!("{b:02x}")).collect()
    };
    let corpus = [
        ("zigzag, solid rough", levels(&ink(&solid_rough(), &zigzag(20)))),
        ("zigzag, dry as tabled", levels(&ink(&dry(), &zigzag(20)))),
        ("zigzag, dry with both levels", levels(&ink(&inky(), &zigzag(20)))),
        ("crossing spiral, dry with both levels", levels(&ink(&inky(), &spiral(50, 2.2, 40.0 * Q as f64)))),
        ("line thinner than three cells, solid rough", levels(&ink(&solid_rough(), &line(30, 3 * Q, |_| 0)))),
        (
            "add, erase, add",
            composed(&[
                MarkEntry::Ink { shapes: &a, compose: Compose::Layer, brush: &brush, role: 0 },
                MarkEntry::Erase { body: &eraser },
                MarkEntry::Ink { shapes: &b, compose: Compose::Layer, brush: &brush, role: 0 },
            ]),
        ),
        (
            "a unite run",
            composed(&[
                MarkEntry::Ink { shapes: &a, compose: Compose::Unite, brush: &brush, role: 0 },
                MarkEntry::Ink { shapes: &b, compose: Compose::Unite, brush: &brush, role: 0 },
            ]),
        ),
    ];
    let recorded = [
        "b6c8b0bd46743542af2b9b139e6d4021ee320db70edc1fd7aaf4d48d16b727d7",
        "4338b1977c3a5f227a527650c97718c8cbecbd6e1eccf5c487f40e8d49d7e278",
        "43bcbb25cbfeae755268cde1f9ee1422b6327f8371a0a1a09d12d530611b3a3c",
        "6d39879660705abcb613669ed4117e44ab5684e736882bfe3c655f819b1d0061",
        "2a95f0c9087bcd72c63480820870ca2d7cb09c70ec1907f58c52c1adaae27340",
        "ccaa3a27f3419df9417a6d1b2c4fed3882d45ba3607fddc7853af96d0745e650",
        "723107d887ccea0b02a53ff33435e92118128d4ad8b066fd34d541fbbf708729",
    ];
    let found: Vec<&str> = corpus.iter().map(|(_, h)| h.as_str()).collect();
    assert!(found.iter().collect::<std::collections::BTreeSet<_>>().len() == corpus.len(), "the corpus marks differ from each other");
    for ((name, got), want) in corpus.iter().zip(recorded) {
        assert_eq!(got, want, "{name}; all hashes now: {found:#?}");
    }
}

/// BLAKE3 of a stroke's stable samples: each page in key order, its key and its values' bits,
/// little-endian.
fn sample_hash(s: &fantasymapcraft_marks::Sampler) -> String {
    let mut h = blake3::Hasher::new();
    for (key, page) in s.store().pages() {
        h.update(&key.x.to_le_bytes());
        h.update(&key.y.to_le_bytes());
        for v in page {
            h.update(&v.to_bits().to_le_bytes());
        }
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// The lattice samples of a fixed corpus hash to the same bytes on every target: the pass
/// selection, the noise and the looks are canonical arithmetic.
#[test]
fn the_corpus_hashes_to_the_recorded_samples() {
    use crate::lattice::all_at_once;
    use fantasymapcraft_brush_model::recipe::{DepositTerm, Lattice, Length};
    let factor = |d: Mu| (d.0 / 8.0) * (d.0 / 8.0);
    let taper = OutTaper { length: Mu(8.0), factor: &factor };
    // Enough cells across for the band limit to keep the tooth and the bristles.
    let mut fine = dry();
    fine.lattice = Some(Lattice { cells_across: 64 });
    fine.deposit.as_mut().unwrap().terms = vec![
        DepositTerm::Tooth { strength: 0.6, scale: Length::Px(3.0) },
        DepositTerm::RunDry { length: Length::Px(300.0) },
        DepositTerm::Bristles { count: 4, wander: 0.5 },
    ];
    let far: Vec<_> = zigzag(16).into_iter().map(|k| fantasymapcraft_brush_model::Knot { x: k.x - 999_000 * Q, y: k.y + 999_900 * Q, ..k }).collect();
    let hash = |recipe: &fantasymapcraft_brush_model::Recipe, scale: f64, knots: &[fantasymapcraft_brush_model::Knot], taper: Option<&OutTaper<'_>>| {
        let (frame, s) = all_at_once(recipe, scale, knots, taper);
        assert!(frame.flat_body.is_empty() && s.store().page_count() > 0);
        sample_hash(&s)
    };
    let corpus = [
        ("zigzag, solid rough", hash(&solid_rough(), 1.0, &zigzag(20), None)),
        ("crossing spiral, solid rough", hash(&solid_rough(), 1.0, &spiral(50, 2.2, 40.0 * Q as f64), None)),
        ("zigzag, dry, zoomed in", hash(&dry(), 0.125, &zigzag(20), None)),
        ("crossing spiral, dry", hash(&dry(), 1.0, &spiral(50, 2.2, 40.0 * Q as f64), None)),
        ("zigzag, dry with tooth and bristles on a fine lattice", hash(&fine, 1.0, &zigzag(12), None)),
        ("mouse line with an out-taper, dry", hash(&dry(), 1.0, &line(30, 3 * Q, |i| (i * 2000) as u16), Some(&taper))),
        ("tap, solid rough", hash(&solid_rough(), 2.0, &zigzag(1), None)),
        ("zigzag at the map's corner, solid rough", hash(&solid_rough(), 1.0, &far, None)),
    ];
    let recorded = [
        "20a44def0841793d63688884782940cdd60a8440c965758eaac311177e433fab",
        "3177476e053fad7d4764bfcffebd02ae26a4744ea514f42270b4b3aae859382b",
        "2bc3f72cfcd5bcc6632c85f65e1dc4f10ea7bec4473020a7dc31f278c195cccd",
        "78f7e4c9fae7afc9059b6afa3f3f1296869dfe75b866f88fbd55fedc6e0ceca3",
        "92cebd1b8f67ebd7358c2f6f81b69e270dfdc2591ed6e64b1aace39e94112bdc",
        "6a918d3d90e6ba6410c87eb6c410e11ea25474ac2ebc4339a5f2ff7fbe77bc70",
        "4b822a9e165b6b15e272c5d965e09d239443adbc0f75308faf49078bb1679d30",
        "6b7392bd5d5e85d1237948869f4110afe82eda719dd8f9113732d74859047f8a",
    ];
    let found: Vec<&str> = corpus.iter().map(|(_, h)| h.as_str()).collect();
    assert!(found.iter().collect::<std::collections::BTreeSet<_>>().len() == corpus.len(), "the corpus samples differ from each other");
    for ((name, got), want) in corpus.iter().zip(recorded) {
        assert_eq!(got, want, "{name}; all hashes now: {found:#?}");
    }
}
