//! Fibres (recipe 9; D239 AP4): the paper's fibres, short curved strands lying in it, and now and
//! then a longer curly hair, ported from the R3.3a spike (`plan/spikes/vector-paper`, our own
//! code) and made canonical. They join the grain ([`crate::grain`]): the same share sets their
//! strength, and they come as two more seamless square tiles a caller repeats over the sheet as
//! pattern paints, of sides co-prime with each other and with the grain's (157 and 211 thousandths
//! of the square root of the sheet's area), so no repeat shows and a sheet of any size is bounded.
//!
//! - **Strands**: quadratic curves 3 to 18 units long, a little bent, as thin ribbons; about half
//!   a fine dark line, a quarter a broader faint shadow and a quarter a pale highlight.
//! - **Hairs**: a few curly strands of ten steps, wandering as they go.
//! - **Seamless**: a strand that crosses a tile's side is copied across, so the tile repeats with
//!   no seam; each mark is then cut to the tile.
//! - **Strength**: the strands' opacity follows the grain share: more grain only strengthens the
//!   same fibres.
//! - **Bounded**: a tile has at most [`MAX_TILE_POINTS`] and its copies over the page at most
//!   [`MAX_GRAIN_COPY_POINTS`], as the grain's; past either there are no fibres, and the sheet
//!   reports its grain as not drawn.
//!
//! **Canonical**: only `+ − × ÷ √`, `floor`, `canon_sin_cos` and this crate's streams.

use fantasymapcraft_base::Limits;
use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GeomError, GridPoint, GridRect, MultiPolygon, boolean};
use fantasymapcraft_pack::Colour;
use fantasymapcraft_pack::symbol::MAX_SIZE;

use crate::grain::{GrainTile, MAX_GRAIN_COPY_POINTS, MAX_TILE_POINTS};
use crate::noise::{Stream, derive};
use crate::stain::{At, Mark};

const FIBRES: u64 = 36;

/// The tiles: side, in thousandths of the square root of the sheet's area.
pub const FIBRE_TILES: [f64; 2] = [157.0, 211.0];

/// Strands per square thousandth (the spike's 5200 on 1.4 million).
const DENSITY: f64 = 0.0037;
/// Hairs per strand.
const HAIRS: f64 = 90.0 / 5200.0;

/// The inks, each a width (thousandths) and an opacity at full grain: a fine dark line, a broader
/// faint shadow, a pale highlight, and the hairs.
pub const FIBRE_INKS: [([u8; 3], f64, f64); 4] =
    [([120, 72, 30], 0.35, 0.16), ([120, 72, 30], 0.7, 0.07), ([255, 252, 240], 0.6, 0.28), ([120, 72, 30], 0.4, 0.14)];

/// The steps along a strand's curve and along a hair.
const STRAND_STEPS: usize = 3;
const HAIR_STEPS: usize = 10;
/// A hair's step, in thousandths.
const HAIR_STEP: f64 = 5.0;

/// The most points the fibres are built from, for a caller's budget: every strand and hair of
/// both tiles, each with its copies across the tile's sides (at most four places each).
pub const MAX_FIBRE_POINTS: u64 = {
    let mut n = 0;
    let mut k = 0;
    while k < FIBRE_TILES.len() {
        let strands = (DENSITY * FIBRE_TILES[k] * FIBRE_TILES[k]) as u64;
        let hairs = (strands as f64 * HAIRS) as u64 + 1;
        n += 4 * (strands * 2 * (STRAND_STEPS as u64 + 1) + hairs * 2 * (HAIR_STEPS as u64 + 1));
        k += 1;
    }
    n
};

/// The points of a region.
fn points(region: &MultiPolygon) -> u64 {
    region.rings().map(|r| r.points().len() as u64).sum()
}

/// A ribbon `width` wide along the open polyline `line`: its left side forward and its right side
/// back, each point moved half the width along the line's normal there.
fn ribbon(line: &[(f64, f64)], width: f64) -> Vec<(f64, f64)> {
    let n = line.len();
    let normal = |k: usize| {
        let (a, b) = (line[k.saturating_sub(1)], line[(k + 1).min(n - 1)]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = (dx * dx + dy * dy).sqrt();
        if len > 0.0 { (-dy / len * width * 0.5, dx / len * width * 0.5) } else { (0.0, 0.0) }
    };
    let mut out: Vec<(f64, f64)> = (0..n).map(|k| (line[k].0 + normal(k).0, line[k].1 + normal(k).1)).collect();
    out.extend((0..n).rev().map(|k| (line[k].0 - normal(k).0, line[k].1 - normal(k).1)));
    out
}

/// The fibres of a sheet on `page` at grain `share` (0 to 1), seeded by `seed`: no tiles at 0, and
/// `None` when a tile would pass [`MAX_TILE_POINTS`] or its copies [`MAX_GRAIN_COPY_POINTS`].
pub(crate) fn fibres(share: f64, page: GridRect, seed: u64, limits: &Limits) -> Result<Option<Vec<GrainTile>>, GeomError> {
    if share <= 0.0 {
        return Ok(Some(Vec::new()));
    }
    let (w, h) = ((page.max().x - page.min().x) as f64, (page.max().y - page.min().y) as f64);
    let u = (w * h).sqrt() / 1000.0;
    let budget = BooleanBudget::default();
    let mut tiles = Vec::new();
    for (k, &side_u) in FIBRE_TILES.iter().enumerate() {
        let side = ((side_u * u + 0.5).floor() as i64).clamp(1, MAX_SIZE);
        let s = side as f64;
        // Room past each side for the copies (a hair's full length), which the cut then trims.
        let room = (HAIR_STEP * HAIR_STEPS as f64 + 2.0) * u;
        let at = At { origin: GridPoint::new(-(room.floor() as i64) - 1, -(room.floor() as i64) - 1), w: s + 2.0 * room + 2.0, h: s + 2.0 * room + 2.0 };
        let shift = room.floor() + 1.0;
        let mut draw = Stream::new(derive(derive(seed, FIBRES), k as u64));
        let mut inks: [Vec<Vec<GridPoint>>; 4] = Default::default();
        let mut place = |ink: usize, line: Vec<(f64, f64)>, width: f64| -> Result<(), GeomError> {
            let shape = ribbon(&line, width);
            let (x0, x1) = shape.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
            let (y0, y1) = shape.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
            // The strand, and its copies across each side it crosses.
            for dx in [-s, 0.0, s] {
                for dy in [-s, 0.0, s] {
                    if x1 + dx < 0.0 || x0 + dx > s || y1 + dy < 0.0 || y0 + dy > s {
                        continue;
                    }
                    if let Some(into) = inks.get_mut(ink) {
                        into.push(shape.iter().map(|&(x, y)| at.point(x + dx + shift, y + dy + shift)).collect::<Result<Vec<_>, _>>()?);
                    }
                }
            }
            Ok(())
        };
        let strands = (DENSITY * side_u * side_u).floor() as u32;
        for _ in 0..strands {
            let (x, y) = (draw.unit() * s, draw.unit() * s);
            let (sn, cs) = canon_sin_cos(draw.unit());
            let t = draw.unit();
            let len = (3.0 + 15.0 * t * t) * u;
            let bend = (draw.unit() + draw.unit() + draw.unit() - 1.5) * 0.5;
            let pick = draw.unit();
            let ink = if pick < 0.45 {
                0
            } else if pick < 0.7 {
                1
            } else {
                2
            };
            let (ex, ey) = (x + cs * len, y + sn * len);
            let (cx, cy) = ((x + ex) * 0.5 - sn * bend * len, (y + ey) * 0.5 + cs * bend * len);
            let line = (0..=STRAND_STEPS)
                .map(|i| {
                    let q = i as f64 / STRAND_STEPS as f64;
                    let (a, b, c) = ((1.0 - q) * (1.0 - q), 2.0 * q * (1.0 - q), q * q);
                    (a * x + b * cx + c * ex, a * y + b * cy + c * ey)
                })
                .collect();
            place(ink, line, FIBRE_INKS[ink].1 * u)?;
        }
        let hairs = (f64::from(strands) * HAIRS).floor() as u32 + 1;
        for _ in 0..hairs {
            let mut p = (draw.unit() * s, draw.unit() * s);
            let mut turn = draw.unit();
            let mut line = vec![p];
            for _ in 0..HAIR_STEPS {
                turn += (draw.unit() + draw.unit() - 1.0) * 0.08;
                let (sn, cs) = canon_sin_cos(turn);
                p = (p.0 + cs * HAIR_STEP * u, p.1 + sn * HAIR_STEP * u);
                line.push(p);
            }
            place(3, line, FIBRE_INKS[3].1 * u)?;
        }
        let square = MultiPolygon::from_loops(
            &[vec![GridPoint::new(0, 0), GridPoint::new(side, 0), GridPoint::new(side, side), GridPoint::new(0, side)]],
            limits,
            &budget,
        )?;
        let mut marks = Vec::new();
        for (loops, &([r, g, b], _, alpha)) in inks.iter().zip(FIBRE_INKS.iter()) {
            if loops.is_empty() {
                continue;
            }
            let region = boolean(&MultiPolygon::from_loops(loops, limits, &budget)?, &square, BoolOp::Intersection, limits, &budget)?;
            if !region.is_empty() {
                let a = (alpha * share * 255.0 + 0.5).floor().clamp(1.0, 255.0) as u8;
                marks.push(Mark { region, colour: Colour([r, g, b, a]) });
            }
        }
        let points: u64 = marks.iter().map(|m| points(&m.region)).sum();
        let repeats = ((w / s).floor() + 2.0) * ((h / s).floor() + 2.0);
        if marks.is_empty() || points > MAX_TILE_POINTS || repeats * points as f64 > MAX_GRAIN_COPY_POINTS as f64 {
            return Ok(None);
        }
        tiles.push(GrainTile { side, marks });
    }
    Ok(Some(tiles))
}
