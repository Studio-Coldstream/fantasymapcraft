//! The determinism contract (architecture §4.3): the bodies of a fixed corpus hash to the same
//! bytes on every target. The hashes were recorded once (Linux x86_64); a target whose arithmetic
//! drifts, or a change to the canonical rules, fails here.

use fantasymapcraft_base::Mu;
use fantasymapcraft_base::blake3;
use fantasymapcraft_brush::OutTaper;
use fantasymapcraft_brush::hand::MouseOutTaper;
use fantasymapcraft_brush_model::recipe::{Input, Output};
use fantasymapcraft_brush_model::{Device, Overrides, Part};
use fantasymapcraft_geom::MultiPolygon;

use crate::{Q, build, dry, land_rough, line, map, ribbon, solid_rough, spiral, zigzag};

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

#[test]
fn the_corpus_hashes_to_the_recorded_bodies() {
    let factor = |d: Mu| (d.0 / 8.0) * (d.0 / 8.0);
    let taper = OutTaper { length: Mu(8.0), factor: &factor };
    let mut restyled = ribbon(zigzag(20), 0.5, Device::Pen);
    restyled.overrides = Overrides {
        moved: [0; 2],
        size_scale: Some(1.75),
        roughness: None,
        softness: None,
        pressure: Some(crate::curve(&[[0.0, 0.1], [0.4, 0.3], [0.7, 0.9], [1.0, 1.0]])),
    };
    let mut parts = ribbon(spiral(50, 2.2, 70.0 * Q as f64)[..20].to_vec(), 1.0, Device::Pen);
    parts.parts.push(Part { knots: spiral(50, 2.2, 70.0 * Q as f64)[20..].to_vec() });
    let far: Vec<_> = zigzag(16).into_iter().map(|k| fantasymapcraft_brush_model::Knot { x: k.x + 999_000 * Q, y: k.y - 999_900 * Q, ..k }).collect();
    let mut by_speed = solid_rough();
    by_speed.dynamics = vec![map(Input::Speed, Output::Size, &[[0.0, 0.3], [0.5, 0.7], [1.0, 1.0]])];
    let mut speed_knots = line(30, 3 * Q, |_| 40_000);
    let full = 4096.0 * Q as f64;
    speed_knots.iter_mut().enumerate().for_each(|(i, k)| k.speed = (i as f64 / 29.0 * full) as u32);
    let mouse_ribbon = ribbon(zigzag(20), 1.0, Device::Mouse);
    // No end taper of the recipe's own, so the Hand's out-taper alone thins the end.
    let mut mouse_recipe = dry();
    mouse_recipe.body.end_taper.length = fantasymapcraft_brush_model::recipe::Length::Px(0.0);
    let mouse_taper = MouseOutTaper::of_ribbon(&mouse_recipe, &mouse_ribbon);
    let mouse_out = mouse_taper.as_ref().map(|t| t.as_out_taper());
    assert!(mouse_out.is_some(), "the mouse ribbon has a MouseOutTaper");

    let corpus = [
        ("zigzag, solid rough", hash(&build(&ribbon(zigzag(20), 1.0, Device::Pen), &solid_rough(), None).body)),
        ("zigzag, dry, zoomed in", hash(&build(&ribbon(zigzag(20), 0.125, Device::Pen), &dry(), None).body)),
        ("zigzag, restyled with overrides", hash(&build(&restyled, &dry(), None).body)),
        ("crossing spiral in two parts, solid rough", hash(&build(&parts, &solid_rough(), None).body)),
        ("spiral, land rough", hash(&build(&ribbon(spiral(30, 1.5, 120.0 * Q as f64), 1.0, Device::Pen), &land_rough(), None).body)),
        ("mouse line with an out-taper", hash(&build(&ribbon(line(30, 3 * Q, |i| (i * 2000) as u16), 1.0, Device::Mouse), &dry(), Some(&taper)).body)),
        ("tap, land rough", hash(&build(&ribbon(zigzag(1), 2.0, Device::Touch), &land_rough(), None).body)),
        ("zigzag at the map's corner", hash(&build(&ribbon(far, 1.0, Device::Pen), &solid_rough(), None).body)),
        ("speed map, solid rough", hash(&build(&ribbon(speed_knots, 1.0, Device::Pen), &by_speed, None).body)),
        ("mouse zigzag with the Hand's out-taper", hash(&build(&mouse_ribbon, &mouse_recipe, mouse_out.as_ref()).body)),
    ];
    let recorded = [
        "8b6a2cc927958ecb106f6d535dbdf37071379a6215a9b6e4ac19a7418ac06d0c",
        "cbf9d760794528ae97972faaa21ede3410326bb5fa6403fe505530f0e6e64286",
        "dcc4abbd7823ac4e9423cd5d85d8b7ce090e39227053d81ccbb0422a9abc7bdf",
        "b4fe97fed4c5f368f4a3fab0d860c23654d3573ec276961a7c93b166079dcd4a",
        "6ccee05e472fb63a38bd88b197c2fa996fb3ec06304a180c5775b00dc67b825f",
        "0baa6c0a88cc9160708380efe9b8bfe06d90c2081e4d9f753647c2b205e545b0",
        "a89d3d6f4785f7ecac92ca6659221ffaedb966fa2040b65aa6cfba2709d2ff38",
        "0f16262b6b861137fe1033e168699623e0ba2503e3068d2692b73d8c0baed145",
        "5f57f1c96bc0b578179ab4cf969ce505b7e46d9261858ad924626dff25ffda41",
        "189b82e7aaf40ac104826d205eae0a801e24c58b46f9ba319ccabcc5fab008d4",
    ];
    let found: Vec<&str> = corpus.iter().map(|(_, h)| h.as_str()).collect();
    assert!(found.iter().collect::<std::collections::BTreeSet<_>>().len() == corpus.len(), "the corpus bodies differ from each other");
    for ((name, got), want) in corpus.iter().zip(recorded) {
        assert_eq!(got, want, "{name}; all hashes now: {found:#?}");
    }
}
