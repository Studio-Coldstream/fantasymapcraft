//! FantasyMapCraft's brush feel rig, first touch (P1-R1; P1 plan §3.1, §3.4): the unshipped app the
//! owner first draws with. A mouse stroke goes **Hand → `brush::hand` → `IncrementalChain` → `gpu`'s
//! `WetOverlay`** under the pointer and dries into real vectors at pen-up, beside a **plain raster
//! dab brush on the same Hand**, each side with its own canvas and undo; every stroke is recorded
//! and can be replayed headless; a per-frame trace times every stage. No engine, no sessions, no
//! lattice looks, no land, no pen reader.
//!
//! The window is the binary (`src/main.rs`, `src/app.rs`); this library is the rig itself, which
//! the window and the headless `replay` drive the same way:
//!
//! - [`input`]: input stage A, the stamping of egui's events and the raw sample queue;
//! - [`knobs`]: the first-touch tuning knobs and how they reach the Hand, the recipes and the
//!   raster brush;
//! - [`stroke`]: one stroke's Hand and chain, shared by both sides;
//! - [`vector`] and [`drier`]: the wet overlay, drying on a background thread, the canvas tiles and
//!   their ordered runs (architecture §5.3);
//! - [`land`]: land strokes (Land-rough) with the worker-computed rough tail (P1-C2), and the
//!   GPU-displaced wet edge beside it for a blind comparison;
//! - [`raster`] and [`dabs`]: the dab brush;
//! - [`rig`]: [`Rig`], both sides behind one frame loop, undo and redo, the view;
//! - [`live`]: a frame's pointer events into the rig, as the window and the tests feed them;
//! - [`record`], [`replay`], [`trace`]: recordings, replay with any batching, the per-frame trace
//!   and its report;
//! - [`present`]: the present-mode flag and its check against the surface;
//! - [`view`]: the zoomed pixel grid, the map rectangle.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod dabs;
pub mod drier;
pub mod input;
pub mod knobs;
pub mod land;
pub mod live;
pub mod present;
pub mod raster;
pub mod record;
pub mod replay;
pub mod rig;
pub mod settings;
pub mod stroke;
pub mod trace;
pub mod vector;
pub mod view;

use fantasymapcraft_base::Explain;
use fantasymapcraft_brush_model::{Knot, Recipe};
use fantasymapcraft_geom::MultiPolygon;
pub use rig::{FrameReport, Repaint, Rig, RigConfig, repaint};
use serde::{Deserialize, Serialize};

/// The development recipes the rig paints with, keys `1`, `2` and `3`.
pub const RECIPES: [&str; 3] = ["solid-rough", "dry", "land-rough"];

/// Which canvas strokes go to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Vector,
    Raster,
}

impl Side {
    pub fn name(self) -> &'static str {
        match self {
            Side::Vector => "vector",
            Side::Raster => "raster",
        }
    }
}

/// The paper, the ink and the land.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colours {
    /// The paper, opaque (so premultiplied as it is).
    pub paper: [u8; 4],
    /// The ink, straight sRGB.
    pub ink: [u8; 4],
    /// The land, straight sRGB.
    pub land: [u8; 4],
}

impl Default for Colours {
    fn default() -> Self {
        Colours { paper: [236, 226, 200, 255], ink: [52, 38, 28, 255], land: [90, 70, 48, 255] }
    }
}

impl Colours {
    pub fn ink_premultiplied(&self) -> [u8; 4] {
        Colours::premultiplied(self.ink)
    }

    /// A straight sRGB colour premultiplied by its alpha.
    pub fn premultiplied(c: [u8; 4]) -> [u8; 4] {
        let a = u16::from(c[3]);
        let p = |v: u8| ((u16::from(v) * a + 127) / 255) as u8;
        [p(c[0]), p(c[1]), p(c[2]), c[3]]
    }
}

/// The water line the rig draws around the land (the coast's consequence, architecture §5.3): the
/// development world look's, as the editor draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Water {
    pub line: fantasymapcraft_region::WaterLine,
    /// The line's width, in quanta, as it is stroked.
    pub width: fantasymapcraft_base::Quanta,
    /// Its ink (the water layer's), straight sRGB.
    pub ink: [u8; 4],
}

/// The development world look's water line: the land layer's `water_line` in the water layer's ink.
pub fn development_water() -> Result<Water, String> {
    use fantasymapcraft_pack::StyleKey;
    let look = fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).map_err(|e| say(&e))?;
    let style = |key: &str| StyleKey::new(key).ok().and_then(|k| look.styles.get(&k).cloned());
    let line = style("world.land").and_then(|s| s.water_line).ok_or("the development look has no water line")?;
    let ink = style("world.water").and_then(|s| s.ink).ok_or("the development look has no water ink")?;
    let width = fantasymapcraft_base::Quanta((line.width * fantasymapcraft_base::QUANTA_PER_MU as f64).round().max(1.0) as i64);
    let line = fantasymapcraft_region::WaterLine::new(fantasymapcraft_base::Mu(line.distance), fantasymapcraft_base::Mu(line.width)).map_err(|e| say(&e))?;
    Ok(Water { line, width, ink: ink.0 })
}

/// The development pack's recipes, in [`RECIPES`] order.
pub fn development_recipes() -> Result<Vec<Recipe>, String> {
    let pack = fantasymapcraft_engine::looks::development_pack().map_err(|e| e.to_string())?;
    RECIPES.iter().map(|id| pack.brush(id).cloned().ok_or_else(|| format!("the development pack has no brush {id}"))).collect()
}

/// An error's English message.
pub(crate) fn say(e: &impl Explain) -> String {
    e.message().english()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// A stroke's knots, hashed (BLAKE3, the first 16 bytes in hex): every field of every knot.
pub fn knots_hash(knots: &[Knot]) -> String {
    let mut h = fantasymapcraft_base::blake3::Hasher::new();
    for k in knots {
        h.update(&k.x.to_le_bytes()).update(&k.y.to_le_bytes()).update(&k.u.to_le_bytes()).update(&k.dt_ms.to_le_bytes());
        h.update(&k.pressure.to_le_bytes()).update(&k.tilt_x.to_le_bytes()).update(&k.tilt_y.to_le_bytes()).update(&k.twist.to_le_bytes());
        h.update(&k.speed.to_le_bytes());
    }
    hex(&h.finalize())
}

/// A dry body, hashed: every ring's points, in the body's canonical order.
pub fn body_hash(body: &MultiPolygon) -> String {
    let mut h = fantasymapcraft_base::blake3::Hasher::new();
    for ring in body.rings() {
        h.update(&(ring.points().len() as u64).to_le_bytes());
        for p in ring.points() {
            h.update(&p.x.to_le_bytes()).update(&p.y.to_le_bytes());
        }
    }
    hex(&h.finalize())
}

/// Bytes hashed.
pub fn bytes_hash(bytes: &[u8]) -> String {
    hex(&fantasymapcraft_base::blake3::hash(bytes))
}
