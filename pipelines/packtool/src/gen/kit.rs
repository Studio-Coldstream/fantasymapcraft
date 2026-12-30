//! The `kit` theme's generators: one slot per hand-kit primitive ([`crate::hand`]), each drawing a
//! seeded specimen of it in the default [`Hand`], so a sheet shows the kit's character and E1 holds
//! for every primitive. They are specimens for review, not art for a look: their slots are no
//! mode's vocabulary, and no pack ships them.
//!
//! Each specimen is a 12 × 12 map-unit box whose footprint is the whole box (the roof's is its
//! footprint), anchored in its middle; every part is cut to the box. Roles are the three the
//! reference sheet paints: `ground` for bodies and lit faces, `shade` for shaded ones, `ink` for
//! line work (kind `ink`) and its hatching and stipple (kind `shade`).
//!
//! **Arithmetic** as the hand kit's: `+ − × ÷ √`, `base::canon`, `geom`'s flattening and booleans.
//! Change what one draws and its [`VERSION`] goes up with it.

use fantasymapcraft_base::{Limits, Mu, Seed};
use fantasymapcraft_geom::{BoolOp, GridPoint, GridRect, MultiPolygon, Polygon, Ring, Winding, flatten_cubic};
use fantasymapcraft_pack::{Geometry, ItemId, Mode, PartKind, Role, SlotId, Symbol, SymbolInfo, SymbolPart, View};

use crate::Error;
use crate::hand::crown::{crown, shade};
use crate::hand::hatch::hatch;
use crate::hand::pen::pen_line;
use crate::hand::ridge::ridgeline;
use crate::hand::ring::ring;
use crate::hand::roof::hip_roof;
use crate::hand::stipple::stipple;
use crate::hand::{Hand, HandError, clip, combine, pt, region};
use crate::rng::Stream;

/// The version of every `kit` generator: what one draws for a seed changes only with it.
pub const VERSION: u32 = 3;

/// The generators' ids, which are also their slots.
pub const PEN: &str = "kit.pen";
pub const HATCH: &str = "kit.hatch";
pub const STIPPLE: &str = "kit.stipple";
pub const CROWN: &str = "kit.crown";
pub const RIDGE: &str = "kit.ridge";
pub const ROOF: &str = "kit.roof";
pub const RING: &str = "kit.ring";

/// The box's side, in quanta.
const SIZE: i64 = 12 * 1024;
/// How wide a specimen is drawn when placed.
const DEFAULT_SIZE: i64 = 4096;

type Part = (Role, PartKind, MultiPolygon);

/// A specimen's errors, named by its generator and seed.
struct Ctx {
    id: &'static str,
    seed: Seed,
}

impl Ctx {
    fn hand(&self, error: HandError) -> Error {
        Error::Hand { generator: self.id, seed: self.seed.0, error }
    }

    fn geom(&self, error: fantasymapcraft_geom::GeomError) -> Error {
        Error::Geom { generator: self.id, seed: self.seed.0, error }
    }

    /// The specimen symbol: `parts` cut to the box, empty ones left out, standing on
    /// `footprint` (the whole box when `None`) and anchored at its middle.
    fn symbol(&self, mode: Mode, view: View, footprint: Option<GridRect>, parts: Vec<Part>) -> Result<Symbol, Error> {
        let refused = |error| Error::Symbol { generator: self.id, seed: self.seed.0, error };
        let size = GridPoint::new(SIZE, SIZE);
        let foot = footprint.unwrap_or(GridRect::new(GridPoint::new(0, 0), size));
        let (min, max) = (foot.min(), foot.max());
        let corners = [min, GridPoint::new(max.x, min.y), max, GridPoint::new(min.x, max.y)];
        let ring = Ring::new(corners, &Limits::default()).map_err(|e| self.geom(e))?.with_winding(Winding::CounterClockwise);
        let anchor = GridPoint::new((min.x + max.x) / 2, (min.y + max.y) / 2);
        let mut out = Vec::with_capacity(parts.len());
        for (role, kind, region) in parts {
            let region = clip(&region, size).map_err(|e| self.hand(e))?;
            if !region.is_empty() {
                out.push(SymbolPart { role, kind, geometry: Geometry::Fill(region) });
            }
        }
        let info = SymbolInfo {
            id: ItemId::new(format!("{}.{}", self.id, self.seed.0)).map_err(refused)?,
            mode,
            slot: SlotId::new(self.id).map_err(refused)?,
            variant_group: None,
            weight: 1,
            view,
            default_size: DEFAULT_SIZE,
        };
        Symbol::new(info, size, anchor, Polygon::new(ring, []), out).map_err(refused)
    }

    /// A wavy cubic from `x0` to `x1` about height `y`, its handles up to `swing` off it.
    fn wave(&self, rng: &mut Stream, x0: f64, x1: f64, y: f64, swing: f64) -> Result<Vec<GridPoint>, Error> {
        let mut p = |x: f64, s: f64| pt([x, y + rng.range(-s, s)]).map_err(|e| self.hand(e));
        let c = [p(x0, swing / 4.0)?, p(x0 + (x1 - x0) / 3.0, swing)?, p(x1 - (x1 - x0) / 3.0, swing)?, p(x1, swing / 4.0)?];
        flatten_cubic(c, Hand::default().tolerance(), 256, &Limits::default()).map_err(|e| self.geom(e))
    }
}

/// Three pen lines along seeded waves.
pub fn pen(seed: Seed) -> Result<Symbol, Error> {
    let cx = Ctx { id: PEN, seed };
    let (hand, mut rng) = (Hand::default(), Stream::new(PEN, seed));
    let mut parts = Vec::new();
    for k in 0..3 {
        let path = cx.wave(&mut rng, 1200.0, 11000.0, 2600.0 + 3600.0 * f64::from(k), 1800.0)?;
        parts.push((Role::Ink, PartKind::Ink, pen_line(&hand, &mut rng, &path).map_err(|e| cx.hand(e))?));
    }
    cx.symbol(Mode::World, hand.view, None, parts)
}

/// A slope under an arched guide, hatched down its fall line.
pub fn hatching(seed: Seed) -> Result<Symbol, Error> {
    let cx = Ctx { id: HATCH, seed };
    let (hand, mut rng) = (Hand::default(), Stream::new(HATCH, seed));
    let guide = cx.wave(&mut rng, 1000.0, 11300.0, 3600.0, 3000.0)?;
    let slope = below(&cx, &guide, 10000)?;
    let strokes = hatch(&hand, &mut rng, &guide, [0.0, 1.0], [1200.0, 2600.0]).map_err(|e| cx.hand(e))?;
    let strokes = combine(&strokes.region, &slope, BoolOp::Intersection).map_err(|e| cx.hand(e))?;
    let line = pen_line(&hand, &mut rng, &guide).map_err(|e| cx.hand(e))?;
    cx.symbol(
        Mode::World,
        hand.view,
        None,
        vec![(Role::Ground, PartKind::Fill, slope), (Role::Ink, PartKind::Shade, strokes), (Role::Ink, PartKind::Ink, line)],
    )
}

/// Stipple over a seeded disc.
pub fn stippling(seed: Seed) -> Result<Symbol, Error> {
    let cx = Ctx { id: STIPPLE, seed };
    let (hand, mut rng) = (Hand::default(), Stream::new(STIPPLE, seed));
    let centre = pt([6144.0 + rng.range(-600.0, 600.0), 6144.0 + rng.range(-600.0, 600.0)]).map_err(|e| cx.hand(e))?;
    let radius = rng.range(3600.0, 5000.0);
    let disc = fantasymapcraft_geom::disc(centre, Mu(radius / 1024.0), hand.tolerance(), 1024, &Limits::default()).map_err(|e| cx.geom(e))?;
    let body = region(&[disc]).map_err(|e| cx.hand(e))?;
    let dots = stipple(&hand, &mut rng, &body, 1024).map_err(|e| cx.hand(e))?;
    cx.symbol(Mode::World, hand.view, None, vec![(Role::Ground, PartKind::Fill, body), (Role::Ink, PartKind::Shade, dots.region)])
}

/// A scalloped crown, shaded away from the light and outlined with the pen.
pub fn crowned(seed: Seed) -> Result<Symbol, Error> {
    let cx = Ctx { id: CROWN, seed };
    let (hand, mut rng) = (Hand::default(), Stream::new(CROWN, seed));
    let radius = rng.range(3800.0, 5200.0);
    let lobes = 6 + (rng.next_u64() % 5) as u32;
    let c = crown(&hand, &mut rng, GridPoint::new(6144, 6144), radius, lobes).map_err(|e| cx.hand(e))?;
    let shade = shade(&hand, &c, radius * 0.2).map_err(|e| cx.hand(e))?;
    let outline = outline(&cx, &hand, &mut rng, c.region())?;
    cx.symbol(
        Mode::World,
        hand.view,
        None,
        vec![(Role::Ground, PartKind::Fill, c.region().clone()), (Role::Shade, PartKind::Shade, shade), (Role::Ink, PartKind::Ink, outline)],
    )
}

/// A massif under a midpoint-displaced ridgeline, hatched down from it.
pub fn ridge(seed: Seed) -> Result<Symbol, Error> {
    let cx = Ctx { id: RIDGE, seed };
    let (hand, mut rng) = (Hand::default(), Stream::new(RIDGE, seed));
    let amplitude = rng.range(1800.0, 2800.0);
    let line = ridgeline(&mut rng, GridPoint::new(800, 6600), GridPoint::new(11500, 6600), amplitude, 0.55, 6).map_err(|e| cx.hand(e))?;
    let massif = below(&cx, &line, 10500)?;
    let strokes = hatch(&hand, &mut rng, &line, [0.0, 1.0], [900.0, 2000.0]).map_err(|e| cx.hand(e))?;
    let strokes = combine(&strokes.region, &massif, BoolOp::Intersection).map_err(|e| cx.hand(e))?;
    let ink = pen_line(&hand, &mut rng, &line).map_err(|e| cx.hand(e))?;
    cx.symbol(
        Mode::World,
        hand.view,
        None,
        vec![(Role::Ground, PartKind::Fill, massif), (Role::Ink, PartKind::Shade, strokes), (Role::Ink, PartKind::Ink, ink)],
    )
}

/// A hip roof over a seeded footprint, seen from above.
pub fn roof(seed: Seed) -> Result<Symbol, Error> {
    let cx = Ctx { id: ROOF, seed };
    let hand = Hand { view: View::TopDown, ..Hand::default() };
    let mut rng = Stream::new(ROOF, seed);
    let (w, h) = (rng.range(5000.0, 11000.0), rng.range(4000.0, 9000.0));
    let foot =
        GridRect::new(pt([6144.0 - w / 2.0, 6144.0 - h / 2.0]).map_err(|e| cx.hand(e))?, pt([6144.0 + w / 2.0, 6144.0 + h / 2.0]).map_err(|e| cx.hand(e))?);
    let r = hip_roof(&hand, &mut rng, foot).map_err(|e| cx.hand(e))?;
    cx.symbol(
        Mode::City,
        hand.view,
        Some(foot),
        vec![(Role::Ground, PartKind::Fill, r.lit), (Role::Shade, PartKind::Shade, r.shaded), (Role::Ink, PartKind::Ink, r.lines)],
    )
}

/// A ring with one to four seeded gaps.
pub fn ringed(seed: Seed) -> Result<Symbol, Error> {
    let cx = Ctx { id: RING, seed };
    let (hand, mut rng) = (Hand::default(), Stream::new(RING, seed));
    let radius = rng.range(3600.0, 4800.0);
    let k = 1 + rng.next_u64() % 4;
    let gaps: Vec<[f64; 2]> = (0..k)
        .map(|i| {
            let from = (i as f64 + rng.range(0.0, 0.4)) / k as f64;
            [from, from + rng.range(0.03, 0.08)]
        })
        .collect();
    let band = ring(&hand, &mut rng, GridPoint::new(6144, 6144), radius, &gaps).map_err(|e| cx.hand(e))?;
    cx.symbol(Mode::World, hand.view, None, vec![(Role::Ink, PartKind::Ink, band)])
}

/// The region between `line` (left to right) and the level `bottom` below it.
fn below(cx: &Ctx, line: &[GridPoint], bottom: i64) -> Result<MultiPolygon, Error> {
    let (Some(first), Some(last)) = (line.first(), line.last()) else { return Err(cx.hand(HandError::Parameter("line"))) };
    let mut loop_: Vec<GridPoint> = line.to_vec();
    loop_.extend([GridPoint::new(last.x, bottom), GridPoint::new(first.x, bottom)]);
    region(&[loop_]).map_err(|e| cx.hand(e))
}

/// The pen drawn once around each outer ring of `body`, from and back to its first point.
fn outline(cx: &Ctx, hand: &Hand, rng: &mut Stream, body: &MultiPolygon) -> Result<MultiPolygon, Error> {
    let mut marks = Vec::new();
    for polygon in body.polygons() {
        let mut path = polygon.outer().points().to_vec();
        path.extend(path.first().copied());
        marks.push(pen_line(hand, rng, &path).map_err(|e| cx.hand(e))?);
    }
    crate::hand::union_all(marks).map_err(|e| cx.hand(e))
}
