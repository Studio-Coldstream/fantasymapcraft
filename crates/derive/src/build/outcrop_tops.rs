//! The top of an outcrop ([`super::battle_outdoors::outcrop`]): what makes a dab of rock some cells across a rock and not a slab (D347).
//!
//! It rises to a short ridge off its middle. Edges run down from the ridge to its outline at uneven angles, and each facet between two of
//! them is the lighter the more it looks to the light at the upper left. The largest are broken: about the ridge a block stands higher,
//! with a dark face where it falls away from the light. Cracks begin at the outline and follow the edges.
//!
//! All from the outline and the seed, whole for each piece whatever tile is drawn. A small outcrop has none of it, and the facets come in
//! gently as one is larger, so nothing jumps between two sizes.

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_geom::{GridPoint, Polygon};
use fantasymapcraft_pack::Colour;

use super::battle_floors::{mix, seeded, shade};
use super::battle_outdoors::{crack, holds, put};
use super::plumbing::{steps, toned};
use crate::{DeriveError, Item, Work};

/// How much lighter and darker than the top the facets are; how light the lines along their edges are, and the face of a higher block, as
/// shares of it. The owner's choice of two (D350).
const TONE: f64 = 0.24;
const LINE: f64 = 0.66;
const FACE: f64 = 0.46;

/// Towards the light.
const LIGHT: [f64; 2] = [-0.64, -0.77];

type P = [f64; 2];
fn add(a: P, b: P, t: f64) -> P {
    [a[0] + b[0] * t, a[1] + b[1] * t]
}
fn towards(a: P, b: P, t: f64) -> P {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}
/// What makes a top lighter by `v`, or darker by as much under 0, laid over it.
fn light(v: f64) -> Colour {
    if v > 0.0 { toned(Colour([255; 4]), 0.72 * v) } else { toned(Colour([0, 0, 0, 255]), -v) }
}
fn grid(p: P) -> GridPoint {
    GridPoint::new(p[0].round() as i64, p[1].round() as i64)
}

/// Where the ray from `from` along `way` first meets the outline of `part`.
fn met(part: &Polygon, from: P, way: P) -> Option<P> {
    let mut near: Option<f64> = None;
    for (a, b) in part.outer().edges() {
        let (ax, ay) = (a.x as f64 - from[0], a.y as f64 - from[1]);
        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let across = way[0] * dy - way[1] * dx;
        if across == 0.0 {
            continue;
        }
        let (t, u) = ((ax * dy - ay * dx) / across, (ax * way[1] - ay * way[0]) / across);
        if t > 0.0 && (0.0..=1.0).contains(&u) && near.is_none_or(|n| t < n) {
            near = Some(t);
        }
    }
    near.map(|t| add(from, way, t))
}

/// The middle of the area of `part`.
fn middle(part: &Polygon) -> P {
    let o = part.outer().bounds().min();
    let (mut x, mut y, mut twice) = (0.0, 0.0, 0.0);
    for (a, b) in part.outer().edges() {
        let (ax, ay, bx, by) = ((a.x - o.x) as f64, (a.y - o.y) as f64, (b.x - o.x) as f64, (b.y - o.y) as f64);
        let cross = ax * by - bx * ay;
        (x, y, twice) = (x + (ax + bx) * cross, y + (ay + by) * cross, twice + cross);
    }
    if twice == 0.0 { [o.x as f64, o.y as f64] } else { [o.x as f64 + x / (3.0 * twice), o.y as f64 + y / (3.0 * twice)] }
}

/// How much of a rock's shape one `long` quanta at its longest has, of 1: none up to two cells, all from three on.
fn grown(long: i64, cell: i64) -> f64 {
    ((long as f64 / cell as f64 - 1.9) / 1.0).clamp(0.0, 1.0)
}

/// Whether `part` is large enough for a top of its own.
pub(super) fn rises(part: &Polygon, cell: i64) -> bool {
    let b = part.outer().bounds();
    grown((b.max().x - b.min().x).max(b.max().y - b.min().y), cell) > 0.0
}

/// The top of `part` in `top`, seeded by `seed`, to be cut to it. Nothing for a shape so bent that its middle lies outside it.
pub(super) fn risen(work: &mut Work<'_>, part: &Polygon, (seed, cell): (u64, i64), top: Colour, dark: Colour) -> Result<Vec<Item>, DeriveError> {
    let mut over = Vec::new();
    let b = part.outer().bounds();
    let long = (b.max().x - b.min().x).max(b.max().y - b.min().y);
    let much = grown(long, cell);
    // By where it is, so that two pieces of one area differ.
    let seed = mix(seed ^ 0x7269_7365 ^ seeded(seed, b.min().x, b.min().y));
    let of = |k: i64, at: u32| ((seeded(seed, k, 11) >> at) % 256) as f64 / 255.0;
    work.spend(steps(part.outer().points().len()).saturating_mul(10))?;
    // The ridge lies off the middle, more up and to the left than not, and runs across the light.
    let half = long as f64 / 2.0;
    let mid = middle(part);
    let (sin, cos) = canon_sin_cos(0.55 + 0.25 * of(1, 0));
    let crest = [mid[0] + cos * half * (0.1 + 0.12 * of(1, 8)), mid[1] + sin * half * (0.1 + 0.12 * of(1, 8))];
    let Some(crest) = [crest, mid].into_iter().find(|&p| holds(part, grid(p))) else { return Ok(over) };
    let (sin, cos) = canon_sin_cos(0.80 + 0.2 * of(2, 0));
    let run = half * (0.14 + 0.12 * of(2, 8));
    let ridge = [-1.0, 1.0].map(|side| add(crest, [cos, sin], side * run)).map(|p| if holds(part, grid(p)) { p } else { crest });

    // The edges: from the nearer end of the ridge out to the outline.
    let n = if much < 1.0 { 5 } else { 6 + (seed >> 9) % 2 } as i64;
    let first = of(3, 0);
    let mut edges: Vec<(P, P, f64)> = Vec::new();
    for k in 0..n {
        let turn = first + (k as f64 + 0.62 * (of(10 + k, 0) - 0.5)) / n as f64;
        let (sin, cos) = canon_sin_cos(turn);
        let along = (ridge[1][0] - ridge[0][0]) * cos + (ridge[1][1] - ridge[0][1]) * sin;
        let from = if along > 0.0 { ridge[1] } else { ridge[0] };
        if let Some(end) = met(part, from, [cos, sin]) {
            edges.push((from, end, turn));
        }
    }
    if edges.len() < 3 {
        return Ok(over);
    }
    // What a small one has strewn on it goes as the facets come.
    let (lo, hi) = (b.min(), b.max());
    put(work, &mut over, vec![vec![lo, GridPoint::new(lo.x, hi.y), hi, GridPoint::new(hi.x, lo.y)]], toned(top, much))?;
    let pairs: Vec<_> = (0..edges.len()).map(|i| (edges[i], edges[(i + 1) % edges.len()])).collect();
    // How light a facet between two edges is, by which way it falls.
    let tone = |a: (P, P, f64), b: (P, P, f64), k: usize, at: u32| {
        let out = [(a.1[0] + b.1[0] - a.0[0] - b.0[0]) / 2.0, (a.1[1] + b.1[1] - a.0[1] - b.0[1]) / 2.0];
        let long = (out[0] * out[0] + out[1] * out[1]).sqrt().max(1.0);
        let faces = (out[0] * LIGHT[0] + out[1] * LIGHT[1]) / long;
        TONE * much * (faces + 0.3 * (of(30 + k as i64, at) - 0.5))
    };
    // Far enough out that what cuts it, the outline, is never short of it.
    let past = |(from, end, _): (P, P, f64)| towards(from, end, 1.0 + cell as f64 / dist(from, end).max(1.0));
    for (k, &(a, b)) in pairs.iter().enumerate() {
        let bent = towards(past(a), past(b), 0.5);
        let bow = towards(crest, bent, 1.5);
        let ring = [a.0, past(a), bow, past(b), b.0];
        put(work, &mut over, vec![ring.map(grid).to_vec()], light(tone(a, b, k, 0)))?;
    }
    let wide = cell as f64 / 26.0;
    let lines = edges.iter().map(|&(from, end, _)| band(from, end, wide, 0.35 * wide)).chain([band(ridge[0], ridge[1], wide, wide)]).collect();
    put(work, &mut over, lines, light((LINE - 1.0) * much))?;

    // Broken where it is large: a block about the ridge stands higher.
    let cells = long as f64 / cell as f64;
    let mut share = 0.0;
    if cells > 2.9 {
        share = 0.5;
        let at = |k: usize| {
            let (from, end, _) = edges[k];
            towards(from, end, share + 0.3 * (of(50 + k as i64, 0) - 0.5))
        };
        // Between two edges its outline goes in or out, so that it is broken and no second outline of the rock.
        let bent = |k: usize| {
            let q = towards(at(k), at((k + 1) % edges.len()), 0.3 + 0.4 * of(60 + k as i64, 0));
            towards(crest, q, 0.86 + 0.34 * of(60 + k as i64, 8))
        };
        let block: Vec<P> = (0..edges.len()).flat_map(|k| [at(k), bent(k)]).collect();
        let by = |d: f64| vec![block.iter().map(|p| grid([p[0] + d, p[1] + d])).collect::<Vec<_>>()];
        let step = cell as f64 * (0.1 + 0.06 * ((cells - 2.9) / 1.1).clamp(0.0, 1.0));
        // Its shadow, its face, and its top.
        put(work, &mut over, by(1.9 * step), light(-0.2))?;
        for d in [0.35, 0.7, 1.0] {
            put(work, &mut over, by(d * step), shade(top, FACE))?;
        }
        for (k, &(a, b)) in pairs.iter().enumerate() {
            let i = 2 * k;
            let ring = [a.0, block[i], block[i + 1], block[(i + 2) % block.len()], b.0];
            put(work, &mut over, vec![ring.map(grid).to_vec()], shade(top, 1.04 + 0.8 * tone(a, b, k, 8)))?;
        }
        let lines = (0..edges.len()).map(|k| band(edges[k].0, at(k), wide, 0.5 * wide)).chain([band(ridge[0], ridge[1], wide, wide)]).collect();
        put(work, &mut over, lines, shade(top, LINE))?;
    }

    // Cracks from the outline up along an edge or two.
    let mut cracks = Vec::new();
    for (k, &(from, end, turn)) in edges.iter().enumerate().filter(|(k, _)| of(80 + *k as i64, 0) < 0.36 * much) {
        let up = dist(from, end) * (1.0 - share) * (0.75 + 0.3 * of(80 + k as i64, 8));
        let turn = ((turn + 0.5).rem_euclid(1.0) * 32.0).round() as u64;
        let begin = grid(towards(end, from, 0.04));
        crack((begin.x, begin.y), up.round() as i64, (cell / 12).max(2), turn, mix(seed ^ k as u64), k % 2 == 0, &mut cracks);
    }
    put(work, &mut over, cracks, dark)?;
    Ok(over)
}

fn dist(a: P, b: P) -> f64 {
    let (x, y) = (b[0] - a[0], b[1] - a[1]);
    (x * x + y * y).sqrt()
}

/// A line from `a` to `b` as an area, `wide` and `thin` quanta at its ends.
fn band(a: P, b: P, wide: f64, thin: f64) -> Vec<GridPoint> {
    let long = dist(a, b).max(1.0);
    let side = [-(b[1] - a[1]) / long, (b[0] - a[0]) / long];
    vec![grid(add(a, side, wide / 2.0)), grid(add(b, side, thin / 2.0)), grid(add(b, side, -thin / 2.0)), grid(add(a, side, -wide / 2.0))]
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_geom::{BooleanBudget, MultiPolygon};

    use super::*;
    use crate::list::Paint;
    use crate::{Budget, CancelToken, NoProgress};

    const CELL: i64 = 64 << 10;
    const TOP: Colour = Colour([110, 104, 98, 255]);

    fn part(points: &[(i64, i64)]) -> Vec<Polygon> {
        let ring: Vec<GridPoint> = points.iter().map(|&(x, y)| GridPoint::new(x, y)).collect();
        MultiPolygon::from_loops(&[ring], &fantasymapcraft_base::Limits::default(), &BooleanBudget::default()).unwrap().polygons().to_vec()
    }

    fn drawn(part: &Polygon, seed: u64) -> Vec<Item> {
        let cancel = CancelToken::new();
        risen(&mut Work::new(Budget::default(), &cancel, &NoProgress), part, (seed, CELL), TOP, shade(TOP, 0.45)).unwrap()
    }

    /// Whatever its outline, be it a sliver, a comb, a hook round its own middle or at the far end of the largest map, a rock's top is worked
    /// out in few shapes, none of them far from it, and the same each time.
    #[test]
    fn a_top_is_small_and_near_its_rock_whatever_the_outline() {
        let far = fantasymapcraft_base::Limits::default().max_extent_quanta() - 4 * CELL;
        let comb = (0..60).map(|i| (i * CELL / 20, if i % 2 == 0 { 0 } else { 3 * CELL })).chain([(3 * CELL, 7 * CELL / 2), (0, 7 * CELL / 2)]);
        let hook = [(0, 0), (220, 0), (220, 220), (0, 220), (0, 200), (200, 200), (200, 20), (0, 20)].map(|(x, y)| (x << 10, y << 10));
        let shapes = [
            vec![(0, 0), (3 * CELL, 0), (3 * CELL, 1)],
            vec![(0, 0), (3 * CELL, 1), (0, 2)],
            vec![(0, 0), (7 * CELL / 2, 0), (7 * CELL / 2, 7 * CELL / 2), (0, 7 * CELL / 2)],
            vec![(far, far), (far + 3 * CELL, far + 9), (far + 2 * CELL, far + 3 * CELL)],
            comb.collect(),
            hook.to_vec(),
        ];
        for part in shapes.iter().flat_map(|shape| part(shape)) {
            let b = part.outer().bounds();
            for seed in [0, 1, 7, u64::MAX, 0x0123_4567_89ab_cdef] {
                let items = drawn(&part, seed);
                assert!(items.len() < 60, "{} shapes", items.len());
                for item in &items {
                    let Item::Path { geom, paint: Paint::Solid(_), .. } = item else { panic!("a flat shape") };
                    let (g, reach) = (geom.bounds().unwrap(), 12 * CELL);
                    let near = g.min().x > b.min().x - reach && g.max().x < b.max().x + reach && g.min().y > b.min().y - reach && g.max().y < b.max().y + reach;
                    assert!(near, "{g:?} of {b:?}");
                }
                assert_eq!(items, drawn(&part, seed));
            }
        }
    }
}
