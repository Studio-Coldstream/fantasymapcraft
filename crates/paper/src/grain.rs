//! Grain (recipe 6; D239, N-W-26): the paper's fine texture as specks in two square tiles of
//! co-prime sides, 173 and 241 thousandths of the sheet's size (the square root of its area, so a
//! long, thin sheet repeats them about as often as a square one), which a caller repeats
//! over the sheet as pattern paints (`derive`'s `Pattern`). Ported from the R3.3a spike
//! (`plan/spikes/vector-paper`, our own code) and made canonical.
//!
//! - **Specks**: little five-cornered flecks, each stretched along a random direction, a little
//!   over half of them a warm shadow and the rest a pale highlight.
//! - **Seamless**: a speck that crosses a tile's side is copied across, so the tile repeats with
//!   no seam; each mark is then cut to the tile.
//! - **No visible repeat**: two tiles whose sides share no factor repeat together only after
//!   173 × 241 thousandths, many times the sheet.
//! - **Strength**: the specks' opacity follows the grain share.
//! - **Bounded**: a tile has at most [`MAX_TILE_POINTS`], and its copies over the page at most
//!   [`MAX_GRAIN_COPY_POINTS`]; past either (a page so large the tile would pass the largest
//!   pattern side) there is no grain, and the sheet reports it as not drawn.
//!
//! The spike's tiles also turned (31°) and added a fine posterised mottle in a third tile (61);
//! patterns here do not turn, and the mottle comes with the rest of the soft layers.
//!
//! **Canonical**: only `+ − × ÷ √`, `floor`, `canon_sin_cos` and this crate's streams.

use fantasymapcraft_base::Limits;
use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GeomError, GridPoint, GridRect, MultiPolygon, boolean};
use fantasymapcraft_pack::Colour;
use fantasymapcraft_pack::symbol::MAX_SIZE;

use crate::noise::{Stream, derive};
use crate::stain::{At, Mark};

const GRAIN: u64 = 28;

/// The specks' inks: a warm shadow and a pale highlight, at full grain.
pub const GRAIN_DARK: ([u8; 3], f64) = ([120, 72, 30], 0.3);
pub const GRAIN_LIGHT: ([u8; 3], f64) = ([255, 252, 240], 0.35);

/// The tiles: side (thousandths of the sheet's shorter side) and specks per square thousandth.
pub const TILES: [(f64, f64); 2] = [(173.0, 0.016), (241.0, 0.012)];

/// The most points one tile's marks may have: what `derive` allows a pattern, which it checks.
pub const MAX_TILE_POINTS: u64 = 1 << 12;

/// The most points one tile's copies over the page may come to: a quarter of what the CPU raster
/// copies for one shape before it refuses a pattern (`render`'s `MAX_SHAPE_POINTS`, 1 << 22), so a
/// grained sheet always draws.
pub const MAX_GRAIN_COPY_POINTS: u64 = 1 << 20;

/// A speck's corners.
const CORNERS: u32 = 5;

/// The most points the grain is built from, for a caller's budget: every speck of every tile with
/// its copies across the tile's sides (at most four places each).
pub const MAX_GRAIN_POINTS: u64 = ((TILES[0].1 * TILES[0].0 * TILES[0].0) as u64 + (TILES[1].1 * TILES[1].0 * TILES[1].0) as u64) * CORNERS as u64 * 4;

/// One tile of grain: its side (quanta) and its marks, each inside `[0, side]²`.
#[derive(Clone, Debug, PartialEq)]
pub struct GrainTile {
    pub side: i64,
    pub marks: Vec<Mark>,
}

/// The points of a region.
fn points(region: &MultiPolygon) -> u64 {
    region.rings().map(|r| r.points().len() as u64).sum()
}

/// The grain of a sheet on `page` at `share` (0 to 1), seeded by `seed`: no tiles at 0, and `None`
/// when a tile would pass [`MAX_TILE_POINTS`] or its copies [`MAX_GRAIN_COPY_POINTS`] (all the
/// grain or none). Crate-private: [`crate::sheet`] checks the share and the page against the
/// limits first.
pub(crate) fn grain(share: f64, page: GridRect, seed: u64, limits: &Limits) -> Result<Option<Vec<GrainTile>>, GeomError> {
    if share <= 0.0 {
        return Ok(Some(Vec::new()));
    }
    let (w, h) = ((page.max().x - page.min().x) as f64, (page.max().y - page.min().y) as f64);
    let u = (w * h).sqrt() / 1000.0;
    let budget = BooleanBudget::default();
    let mut tiles = Vec::new();
    for (k, &(side_u, density)) in TILES.iter().enumerate() {
        let side = ((side_u * u + 0.5).floor() as i64).clamp(1, MAX_SIZE);
        let s = side as f64;
        // Room past each side for the copies, which the cut to the tile then trims.
        let room = 4.0 * u;
        let at = At { origin: GridPoint::new(-(room.floor() as i64) - 1, -(room.floor() as i64) - 1), w: s + 2.0 * room + 2.0, h: s + 2.0 * room + 2.0 };
        let shift = room.floor() + 1.0;
        let mut draw = Stream::new(derive(derive(seed, GRAIN), k as u64));
        let (mut dark, mut light) = (Vec::new(), Vec::new());
        let count = (density * side_u * side_u).floor() as u32;
        for _ in 0..count {
            let (cx, cy) = (draw.unit() * s, draw.unit() * s);
            let t = draw.unit();
            let rad = (0.18 + 0.52 * t * t) * u;
            let stretch = 1.0 + 1.2 * draw.unit();
            let (ts, tc) = canon_sin_cos(draw.unit());
            let corners: Vec<(f64, f64)> = (0..CORNERS)
                .map(|i| {
                    let turn = f64::from(i) / f64::from(CORNERS) + (draw.unit() - 0.5) * 0.13;
                    let r = rad * (0.6 + 0.65 * draw.unit());
                    let (s1, c1) = canon_sin_cos(turn);
                    let (x, y) = (c1 * r * stretch, s1 * r);
                    (x * tc - y * ts, x * ts + y * tc)
                })
                .collect();
            let reach = rad * 1.25 * stretch;
            let into = if draw.unit() < 0.55 { &mut dark } else { &mut light };
            // The speck, and its copies across each side it crosses.
            for dx in [-s, 0.0, s] {
                for dy in [-s, 0.0, s] {
                    let (x, y) = (cx + dx, cy + dy);
                    if x + reach < 0.0 || x - reach > s || y + reach < 0.0 || y - reach > s {
                        continue;
                    }
                    into.push(corners.iter().map(|&(px, py)| at.point(x + px + shift, y + py + shift)).collect::<Result<Vec<_>, _>>()?);
                }
            }
        }
        let square = MultiPolygon::from_loops(
            &[vec![GridPoint::new(0, 0), GridPoint::new(side, 0), GridPoint::new(side, side), GridPoint::new(0, side)]],
            limits,
            &budget,
        )?;
        let mut marks = Vec::new();
        for (loops, (ink, alpha)) in [(dark, GRAIN_DARK), (light, GRAIN_LIGHT)] {
            if loops.is_empty() {
                continue;
            }
            let region = boolean(&MultiPolygon::from_loops(&loops, limits, &budget)?, &square, BoolOp::Intersection, limits, &budget)?;
            if region.is_empty() {
                continue;
            }
            let [r, g, b] = ink;
            let a = (alpha * share * 255.0 + 0.5).floor().clamp(1.0, 255.0) as u8;
            marks.push(Mark { region, colour: Colour([r, g, b, a]) });
        }
        let points: u64 = marks.iter().map(|m| points(&m.region)).sum();
        // The copies over the page: every tile the page's bounds reach, one more each way.
        let repeats = ((w / s).floor() + 2.0) * ((h / s).floor() + 2.0);
        if marks.is_empty() || points > MAX_TILE_POINTS || repeats * points as f64 > MAX_GRAIN_COPY_POINTS as f64 {
            return Ok(None);
        }
        tiles.push(GrainTile { side, marks });
    }
    Ok(Some(tiles))
}
