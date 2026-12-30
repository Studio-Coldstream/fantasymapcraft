//! Cross-target determinism (architecture §4.3: the CPU renderer is the oracle). The hashes of
//! one fixed scene's raster, SVG and PNG bytes are recorded in `golden/determinism.txt` and must
//! come out the same on every target the tests run on (CI: Linux x86_64, macOS aarch64, Windows
//! x86_64). A changed hash means output changed on that target: a rendering change, a dependency
//! update, or arithmetic that is not the same everywhere.
//!
//! This asserts exact bytes, which rule 28 otherwise avoids: here the bytes are not values we
//! chose but the property under test, that they do not depend on the target.
//!
//! **Blessing.** After an intended change to the output, run
//! `FMCRAFT_BLESS=1 cargo test -p fantasymapcraft-render golden` on one machine to rewrite the
//! file, commit it, and let CI confirm the other targets agree. wasm32 has no test runner in CI:
//! the scene is in `golden/scene.rs` so a wasm build can include it and compare by hand.
//!
//! Symbol instances (R4-R1a) have a scene of their own, `golden/instances.rs`, hashed in
//! `golden/instances.txt` and blessed the same way, so the first scene's hashes stay those of a
//! list without instances. Placed symbols drawn through the list builder (R5-SC3) have theirs too,
//! `golden/placed.rs` and `golden/placed.txt`, so the builder's transforms are pinned per target;
//! so have rivers, routes and realms (R5-LI3), `golden/lines.rs` and `golden/lines.txt`, and labels
//! with their halos in craft-fonts' stand-in faces (R5-TE2), `golden/labels.rs` and
//! `golden/labels.txt`, and the weathered paper on two presets, its trim, tint and clip (R5-PA2),
//! `golden/paper.rs` and `golden/paper.txt`, and two overlapping areas in a user layer at 50 %
//! composed as one group (R5-LO1), `golden/opacity.rs` and `golden/opacity.txt`, and a T of roads
//! joined across two layers, one at 60 % (R5-LI5b), `golden/junctions.rs` and
//! `golden/junctions.txt`.

mod instances;
mod junctions;
mod labels;
pub mod lines;
pub mod opacity;
pub mod paper;
mod placed;
mod scene;

use fantasymapcraft_base::io::{Name, write_durable};
use fantasymapcraft_platform::fs::NativeDir;

const GOLDEN: &str = include_str!("golden/determinism.txt");
const INSTANCES: &str = include_str!("golden/instances.txt");
const PLACED: &str = include_str!("golden/placed.txt");
const LINES: &str = include_str!("golden/lines.txt");
const LABELS: &str = include_str!("golden/labels.txt");
const PAPER: &str = include_str!("golden/paper.txt");
const OPACITY: &str = include_str!("golden/opacity.txt");
const JUNCTIONS: &str = include_str!("golden/junctions.txt");

/// `now` against the recorded `golden`, or rewritten as `file` when blessing.
fn check(now: &str, golden: &str, file: &str) {
    if std::env::var_os("FMCRAFT_BLESS").is_some_and(|v| v == "1") {
        let dir = NativeDir::open(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/it/golden")).unwrap();
        write_durable(&dir, &Name::new(file).unwrap(), now.as_bytes()).unwrap();
        return;
    }
    assert_eq!(now, golden, "the output differs from golden/{file} on this target (bless with FMCRAFT_BLESS=1 after an intended change)");
}

#[test]
fn the_scene_renders_the_recorded_bytes_on_this_target() {
    check(&scene::hashes(), GOLDEN, "determinism.txt");
}

#[test]
fn the_instances_render_the_recorded_bytes_on_this_target() {
    check(&instances::hashes(), INSTANCES, "instances.txt");
}

#[test]
fn placed_symbols_render_the_recorded_bytes_on_this_target() {
    check(&placed::hashes(), PLACED, "placed.txt");
}

#[test]
fn lines_and_realms_render_the_recorded_bytes_on_this_target() {
    check(&lines::hashes(), LINES, "lines.txt");
}

#[test]
fn labels_render_the_recorded_bytes_on_this_target() {
    check(&labels::hashes(), LABELS, "labels.txt");
}

#[test]
fn paper_renders_the_recorded_bytes_on_this_target() {
    check(&paper::hashes(), PAPER, "paper.txt");
}

#[test]
fn a_half_opaque_layer_renders_the_recorded_bytes_on_this_target() {
    check(&opacity::hashes(), OPACITY, "opacity.txt");
}

#[test]
fn a_t_across_two_layers_renders_the_recorded_bytes_on_this_target() {
    check(&junctions::hashes(), JUNCTIONS, "junctions.txt");
}

/// The adaptive bands draw the same bytes: the golden scene's PNG, with bands cut into thinner
/// parts, has the PNG hash recorded for whole bands.
#[test]
fn thin_parts_draw_the_golden_png() {
    let (png, cut) = scene::png_in_thin_parts();
    assert!(cut, "the allowance did not cut any band");
    let recorded = GOLDEN.lines().find_map(|l| l.strip_prefix("png ")).unwrap();
    assert_eq!(scene::hash(&png), recorded);
}
