//! Stipple: dots scattered evenly but not in rows, by seeded Poisson-disc sampling (Bridson's
//! method), inside a region.
//!
//! No two dots' centres are closer than [`Hand::stipple`]. Candidates are drawn around a live dot,
//! uniformly in the square around it and kept only in the ring from one to two spacings away
//! (rejection, so no angle is needed), rounded to the grid, and kept if the region covers them
//! and no dot is nearer than the spacing, checked on the rounded points with exact integers. A
//! background grid of cells half a spacing wide holds at most one dot each, so only the 5 × 5
//! cells around a candidate are checked. Each dot is a canonical disc (`geom::disc`) whose radius
//! is half the pen's weight, varied by half the hand's variation; a spacing below the pen's weight
//! lets dots run together. The dots are cut to the region, so none paints outside it.

use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_geom::{BoolOp, GridPoint, MultiPolygon, disc};

use super::{Hand, HandError, MAX_SAMPLES, combine, count, covers, pt, region};
use crate::rng::Stream;

/// Candidates tried around a live dot before it is retired.
const TRIES: u32 = 30;
/// Most points of one dot's disc.
const DOT_POINTS: u32 = 64;

/// Stipple: the dots' centres, in the order they were placed, and the dots as one region.
#[derive(Clone, Debug)]
pub struct Stipple {
    pub dots: Vec<GridPoint>,
    pub region: MultiPolygon,
}

/// Stipple inside `within` (not empty), at most `max` dots (at most [`MAX_SAMPLES`]; none for 0).
/// The dots are cut to `within`, so a dot near its edge or in a narrow region paints only inside.
pub fn stipple(hand: &Hand, rng: &mut Stream, within: &MultiPolygon, max: usize) -> Result<Stipple, HandError> {
    hand.check()?;
    let bounds = within.bounds().ok_or(HandError::Parameter("stipple region"))?;
    if max > MAX_SAMPLES {
        return Err(HandError::TooLarge("stipple dots"));
    }
    if max == 0 {
        return Ok(Stipple { dots: Vec::new(), region: MultiPolygon::empty() });
    }
    let r = hand.stipple;
    let (r2, cell) = (r * r, r / 2.0);
    let (x0, y0) = (bounds.min().x as f64, bounds.min().y as f64);
    let (w, h) = (bounds.max().x as f64 - x0, bounds.max().y as f64 - y0);
    let (cols, rows) = (count((w / cell).floor() + 1.0, "stipple cells")?, count((h / cell).floor() + 1.0, "stipple cells")?);
    let cells_total = cols.checked_mul(rows).filter(|&n| n <= MAX_SAMPLES * 16).ok_or(HandError::TooLarge("stipple cells"))?;
    let mut grid: Vec<Option<usize>> = vec![None; cells_total];
    let cell_of = |p: GridPoint| -> Option<(usize, usize)> {
        let (cx, cy) = (((p.x as f64 - x0) / cell).floor(), ((p.y as f64 - y0) / cell).floor());
        (cx >= 0.0 && cy >= 0.0 && cx < cols as f64 && cy < rows as f64).then_some((cx as usize, cy as usize))
    };
    let far_enough = |dots: &[GridPoint], grid: &[Option<usize>], p: GridPoint| -> bool {
        let Some((cx, cy)) = cell_of(p) else { return false };
        for gy in cy.saturating_sub(2)..(cy + 3).min(rows) {
            for gx in cx.saturating_sub(2)..(cx + 3).min(cols) {
                if let Some(&Some(i)) = grid.get(gy * cols + gx)
                    && let Some(q) = dots.get(i)
                {
                    let (dx, dy) = (i128::from(p.x) - i128::from(q.x), i128::from(p.y) - i128::from(q.y));
                    if ((dx * dx + dy * dy) as f64) < r2 {
                        return false;
                    }
                }
            }
        }
        true
    };

    let mut dots: Vec<GridPoint> = Vec::new();
    let mut live: Vec<usize> = Vec::new();
    let place = |dots: &mut Vec<GridPoint>, live: &mut Vec<usize>, grid: &mut Vec<Option<usize>>, p: GridPoint| {
        if let Some((cx, cy)) = cell_of(p)
            && let Some(slot) = grid.get_mut(cy * cols + cx)
        {
            *slot = Some(dots.len());
            live.push(dots.len());
            dots.push(p);
        }
    };
    // The first dot: the first of a few random points the region covers.
    for _ in 0..TRIES * 4 {
        let p = pt([x0 + rng.unit() * w, y0 + rng.unit() * h])?;
        if covers(within, p) {
            place(&mut dots, &mut live, &mut grid, p);
            break;
        }
    }
    while !live.is_empty() && dots.len() < max {
        let k = (rng.next_u64() % live.len() as u64) as usize;
        let Some(&centre) = live.get(k).and_then(|&i| dots.get(i)) else { break };
        let mut placed = false;
        for _ in 0..TRIES {
            let (dx, dy) = (rng.range(-2.0 * r, 2.0 * r), rng.range(-2.0 * r, 2.0 * r));
            let d2 = dx * dx + dy * dy;
            if !(r2..=4.0 * r2).contains(&d2) {
                continue;
            }
            let p = pt([centre.x as f64 + dx, centre.y as f64 + dy])?;
            if covers(within, p) && far_enough(&dots, &grid, p) {
                place(&mut dots, &mut live, &mut grid, p);
                placed = true;
                break;
            }
        }
        if !placed {
            live.swap_remove(k);
        }
    }

    let limits = Limits::default();
    let mut rings = Vec::with_capacity(dots.len());
    for &p in &dots {
        let radius = hand.weight / 2.0 * (1.0 + hand.variation * rng.range(-0.5, 0.5));
        // A dot's own tolerance, a thirty-second of its radius, keeps it round however small.
        rings.push(disc(p, Mu(radius / 1024.0), Mu(radius / 1024.0 / 32.0), DOT_POINTS, &limits)?);
    }
    Ok(Stipple { region: combine(&region(&rings)?, within, BoolOp::Intersection)?, dots })
}
