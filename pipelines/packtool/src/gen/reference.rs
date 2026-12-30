//! The reference generator, `reference.hill`: one World hill, seen obliquely, drawn with the hand
//! kit. It is the shape every generator takes (R4 plan §3.2), not art for a look: the looks' own
//! generators (W1 onwards) come later.
//!
//! **Shape.** A dome on a flat base, from two cubic Béziers that meet at the peak with a level
//! tangent; the seed picks its width, height, lean and how full each shoulder is.
//!
//! - `ground` (fill): the dome.
//! - `shade` (shade): what the dome keeps after a copy of it, moved towards the hand's light, is
//!   taken away: a crescent down the flank away from the light (the right, for light from the
//!   upper left).
//! - `ink` (shade): hatch clusters ([`crate::hand::hatch`]) along that flank, down the fall line,
//!   cut to the dome.
//! - `ink` (ink): the outline, a pen line ([`crate::hand::pen`]) from foot to foot over the peak,
//!   thinning to nothing at the feet.
//!
//! The light's copy is extended below the base by a skirt widening at 45° before it moves, so it
//! leaves no strip along the base and the crescent thins out at the foot.
//! The footprint is a band across the base; the anchor is the middle of the base. Every part is
//! cut to the box.
//!
//! **Arithmetic** (R4 plan §3.2, B.6): only `+ − × ÷ √`, `base::canon` rounding to the grid, curves
//! through `geom::flatten_cubic`, regions through `geom`'s integer booleans and the hand kit's
//! primitives, so the bytes are the same on every target. Change what it draws and [`VERSION`]
//! goes up with it.

use fantasymapcraft_base::canon::to_grid;
use fantasymapcraft_base::{Limits, Seed};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GeomError, GridPoint, MultiPolygon, Polygon, Ring, Winding, boolean, flatten_cubic};
use fantasymapcraft_pack::{Geometry, ItemId, Mode, PackError, PartKind, Role, SlotId, Symbol, SymbolInfo, SymbolPart};

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::hand::hatch::hatch;
use crate::hand::pen::pen_line;
use crate::hand::{Hand, HandError, clip};
use crate::rng::Stream;

/// The generator's id.
pub const ID: &str = "reference.hill";
/// The generator's version: what it draws for a seed and parameters changes only with it.
pub const VERSION: u32 = 2;
/// The slot its symbols fill.
pub const SLOT: &str = "terrain.hill";

/// How far below the base the light's copy reaches, in quanta.
const BELOW: i64 = 4096;

/// The reference theme's parameters for its hills (quanta of the symbol's box unless said),
/// written in its parameter snapshots ([`crate::snapshot`]) and checked by [`Params::check`]
/// before anything is drawn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Params {
    /// The box, across and down.
    pub size: [i64; 2],
    /// How wide the box is drawn when placed.
    pub default_size: i64,
    /// Where the base lies, from the top.
    pub base_y: i64,
    /// The base's width, from and to.
    pub width: [f64; 2],
    /// The height above the base, from and to.
    pub height: [f64; 2],
    /// How far the peak may lean from the middle, as a share of half the width.
    pub lean: f64,
    /// How far each shoulder's handles reach, as shares of its half of the base and of the
    /// height, from and to.
    pub shoulder: [f64; 2],
    /// How far the shading copy moves towards the light, from and to.
    pub shade: [f64; 2],
    /// How long the hatch strokes are, as shares of the height, from and to.
    pub hatch: [f64; 2],
    /// How far the footprint reaches above and below the base.
    pub footprint: i64,
    /// The theme's hand: the pen, the hatching and the light.
    pub hand: Hand,
}

impl Default for Params {
    fn default() -> Params {
        Params {
            size: [16384, 12288],
            default_size: 4096,
            base_y: 11264,
            width: [9216.0, 14336.0],
            height: [5120.0, 9216.0],
            lean: 0.3,
            shoulder: [0.25, 0.6],
            shade: [1800.0, 2600.0],
            hatch: [0.14, 0.28],
            footprint: 512,
            hand: Hand::default(),
        }
    }
}

/// The largest side of a hill's box its parameters may give, in quanta (64 map units).
pub const MAX_SIDE: i64 = 1 << 16;

impl Params {
    /// `Ok` when every number is finite and in its range, the hand's included. A snapshot's
    /// parameters are read from a file, so they are checked before they draw anything; the
    /// hand kit's own budgets bound the work within these ranges.
    pub fn check(&self) -> Result<(), Error> {
        let bad = |what: &str| Error::Snapshot(format!("{ID}: the parameter `{what}` is out of range"));
        let side = 1024..=MAX_SIDE;
        let [w, h] = self.size;
        if !side.contains(&w) || !side.contains(&h) {
            return Err(bad("size"));
        }
        let range = |r: [f64; 2], hi: f64| r.iter().all(|v| v.is_finite()) && 0.0 <= r[0] && r[0] <= r[1] && r[1] <= hi;
        let checks = [
            ((1..=MAX_SIDE).contains(&self.default_size), "default_size"),
            ((1..=h).contains(&self.base_y), "base_y"),
            (range(self.width, w as f64) && self.width[0] > 0.0, "width"),
            (range(self.height, self.base_y as f64) && self.height[0] > 0.0, "height"),
            (self.lean.is_finite() && (0.0..=1.0).contains(&self.lean), "lean"),
            (range(self.shoulder, 1.0), "shoulder"),
            (range(self.shade, MAX_SIDE as f64), "shade"),
            (range(self.hatch, 1.0), "hatch"),
            ((0..=h).contains(&self.footprint), "footprint"),
        ];
        if let Some((_, what)) = checks.iter().find(|(ok, _)| !ok) {
            return Err(bad(what));
        }
        self.hand.check().map_err(|e| Error::Snapshot(format!("{ID}: {e}")))
    }
}

/// The hill of `seed` under `params`.
pub fn generate(params: &Params, seed: Seed) -> Result<Symbol, Error> {
    let geom = |error: GeomError| Error::Geom { generator: ID, seed: seed.0, error };
    let hand_refused = |error: HandError| Error::Hand { generator: ID, seed: seed.0, error };
    let refused = |error: PackError| Error::Symbol { generator: ID, seed: seed.0, error };
    let (limits, budget) = (Limits::default(), BooleanBudget::default());
    let hand = &params.hand;
    let light = hand.light().map_err(hand_refused)?;
    let mut rng = Stream::new(ID, seed);

    let width = rng.range(params.width[0], params.width[1]);
    let height = rng.range(params.height[0], params.height[1]);
    let lean = rng.range(-params.lean, params.lean);
    let mid = params.size[0] as f64 / 2.0;
    let base = params.base_y as f64;
    let (x0, x1) = (mid - width / 2.0, mid + width / 2.0);
    let (peak_x, top) = (mid + lean * width / 2.0, base - height);
    let mut shoulder = || (rng.range(params.shoulder[0], params.shoulder[1]), rng.range(params.shoulder[0], params.shoulder[1]));
    let ((reach_l, lift_l), (reach_r, lift_r)) = (shoulder(), shoulder());
    let shade_d = rng.range(params.shade[0], params.shade[1]);

    let tolerance = hand.tolerance();
    let left = flatten_cubic(
        [at(x0, base), at(x0 + (peak_x - x0) * reach_l, base - height * lift_l), at(peak_x - (peak_x - x0) * reach_l, top), at(peak_x, top)],
        tolerance,
        256,
        &limits,
    )
    .map_err(geom)?;
    let right = flatten_cubic(
        [at(peak_x, top), at(peak_x + (x1 - peak_x) * reach_r, top), at(x1 - (x1 - peak_x) * reach_r, base - height * lift_r), at(x1, base)],
        tolerance,
        256,
        &limits,
    )
    .map_err(geom)?;
    // The dome's outline from the left foot over the peak to the right foot; the base closes it.
    let dome: Vec<GridPoint> = left.iter().chain(right.iter().skip(1)).copied().collect();
    let (foot_l, foot_r) = (dome.first().copied().unwrap_or_default(), dome.last().copied().unwrap_or_default());
    let mut extended = dome.clone();
    // A skirt widening at 45° below the base: moved up towards the light, its edge runs back down
    // to the foot, so the crescent thins to nothing there.
    extended.extend([GridPoint::new(foot_r.x + BELOW, foot_r.y + BELOW), GridPoint::new(foot_l.x - BELOW, foot_l.y + BELOW)]);

    let body = MultiPolygon::from_loops(&[&dome], &limits, &budget).map_err(geom)?;
    // The shade: the dome less a copy moved towards the light.
    let (dx, dy) = (grid(light[0] * shade_d), grid(light[1] * shade_d));
    let moved: Vec<GridPoint> = extended.iter().map(|p| GridPoint::new(p.x + dx, p.y + dy)).collect();
    let mask = MultiPolygon::from_loops(&[moved], &limits, &budget).map_err(geom)?;
    let shade = boolean(&body, &mask, BoolOp::Difference, &limits, &budget).map_err(geom)?;
    // Hatching down the flank away from the light, from the peak to that foot.
    let flank: &[GridPoint] = if light[0] <= 0.0 { &right } else { &left };
    let lengths = [height * params.hatch[0], height * params.hatch[1]];
    let hatching = hatch(hand, &mut rng, flank, [0.0, 1.0], lengths).map_err(hand_refused)?;
    let hatching = boolean(&hatching.region, &body, BoolOp::Intersection, &limits, &budget).map_err(geom)?;
    let outline = pen_line(hand, &mut rng, &dome).map_err(hand_refused)?;

    let (fy0, fy1) = (params.base_y - params.footprint, (params.base_y + params.footprint).min(params.size[1]));
    let band = [GridPoint::new(foot_l.x, fy0), GridPoint::new(foot_l.x, fy1), GridPoint::new(foot_r.x, fy1), GridPoint::new(foot_r.x, fy0)];
    let footprint = Polygon::new(Ring::new(band, &limits).map_err(geom)?.with_winding(Winding::CounterClockwise), []);
    let anchor = GridPoint::new((foot_l.x + foot_r.x) / 2, params.base_y);

    let info = SymbolInfo {
        id: ItemId::new(format!("hill.{}", seed.0)).map_err(refused)?,
        mode: Mode::World,
        slot: SlotId::new(SLOT).map_err(refused)?,
        variant_group: Some(ItemId::new("hills").map_err(refused)?),
        weight: 1,
        view: hand.view,
        default_size: params.default_size,
    };
    let size = GridPoint::new(params.size[0], params.size[1]);
    let mut parts = Vec::with_capacity(4);
    for (role, kind, region) in [
        (Role::Ground, PartKind::Fill, body),
        (Role::Shade, PartKind::Shade, shade),
        (Role::Ink, PartKind::Shade, hatching),
        (Role::Ink, PartKind::Ink, outline),
    ] {
        let region = clip(&region, size).map_err(hand_refused)?;
        if !region.is_empty() {
            parts.push(SymbolPart { role, kind, geometry: Geometry::Fill(region) });
        }
    }
    Symbol::new(info, size, anchor, footprint, parts).map_err(refused)
}

/// `x` rounded to the grid, half to even. The parameters keep every value far inside `i64`, so
/// the fallback is never taken; were it taken, the point would lie outside the box, which
/// `Symbol::new` refuses.
fn grid(x: f64) -> i64 {
    to_grid(x).unwrap_or(-1)
}

fn at(x: f64, y: f64) -> GridPoint {
    GridPoint::new(grid(x), grid(y))
}
