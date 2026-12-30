//! Outline to land's shore tips (R5 CO2a a4, D193): the brush each stretch of the new land's edge
//! is drawn with, beach stretches with the Beach tip and rocky ones with the Rocky tip, stored as
//! the polygon entry's [`Tips`].
//!
//! **Which segment is which.** A polygon entry's source segments are its body's edges, the rings
//! in [`MultiPolygon::rings`] order, edge `i` of a ring running from vertex `i` to the next,
//! counted on across rings (`brush-model`'s painted docs). The body is the coast's land exactly
//! ([`Coast::land`]), and each of [`Coast::runs`]'s stretches is a list of vertices of that land
//! along which the land's coast runs straight from one point to the next, perhaps through
//! vertices the booleans put on that line. So each step of a stretch, from `q` to `p`, is found on
//! the ring by walking from a vertex at `q`, one way or the other, through vertices on the line
//! from `q` to `p` (within a quantum and a half, as `worldgen` tells a stretch goes on) until `p`:
//! the edges walked are that step's segments, and take its run's shore. Walked forwards from
//! vertex `i` to vertex `j` they are `i … j − 1`; backwards, `j … i − 1`.
//!
//! **Segments no stretch names** (the blends where a beach and a rocky run meet, inlets, and short
//! stretches `worldgen` does not report) go to the nearer run along their ring: each gap between
//! two named segments is split where the length along the coast to the named segment before it
//! equals the length to the one after (a tie to the one before). A ring no stretch reaches (a
//! small islet or a lake the sketch made) takes the shore of the stretch point nearest its first
//! vertex; land with no stretch at all takes the shore the rockiness favours (Rocky from 0.5).
//!
//! **The table.** Segments in a row with one brush are one run (`brush-model` refuses two runs in
//! a row with one brush), from segment 0. The draw scale is read from the band
//! ([`draw_scale`]). Past [`MAX_TIP_RUNS`] runs the land is left smooth, as past the vertex
//! guard ([`MAX_TIPPED_VERTICES`](super::MAX_TIPPED_VERTICES)).

use std::collections::BTreeMap;

use fantasymapcraft_brush_model::{BrushRef, MAX_TIP_RUNS, TipRun, Tips};
use fantasymapcraft_geom::{GridPoint, MultiPolygon};
use fantasymapcraft_worldgen::{Coast, Shore};

/// Screen pixels across one band at the draw scale: the draw scale is the band over this. At the
/// default band (12 map units) it is 1.2 map units a pixel, the scale `land-rough` is painted at
/// in the workloads (`testkit::land::LAND_SCALE`), so a Rocky tip's 4 px jag is 4.8 map units,
/// four tenths of the band the coast was drawn in.
pub const PIXELS_PER_BAND: f64 = 10.0;

/// The draw scale for land drawn in a band of `band` map units: map units per pixel.
pub fn draw_scale(band: f64) -> f64 {
    band / PIXELS_PER_BAND
}

/// The most vertices [`step`] walks from one stretch point to the next (`worldgen`'s own walk).
const WALK: usize = 64;

/// Each source segment's shore, with how it was found.
#[derive(Clone, Debug, PartialEq)]
pub struct Shores {
    /// Each source segment's shore: the tip table's input, before runs are merged.
    pub segments: Vec<Shore>,
    /// Steps of `Coast::runs`' stretches no walk resolved to segments (their segments were left to
    /// the gaps): none for `worldgen`'s own coasts, whose stretches go straight along the land.
    pub unresolved: usize,
    /// Rings no stretch reaches, given the shore of the stretch point nearest their first vertex.
    pub unreached: usize,
    /// Whether the land has no stretch at all, so every segment took the shore the rockiness
    /// favours.
    pub fallback: bool,
}

/// Each source segment's shore (see the [module](self) docs).
pub fn shores(coast: &Coast, rockiness: f64) -> Shores {
    let rings: Vec<&[GridPoint]> = coast.land.rings().map(|r| r.points()).collect();
    let mut offset = Vec::with_capacity(rings.len());
    let mut total = 0usize;
    for r in &rings {
        offset.push(total);
        total += r.len();
    }
    let mut at_vertex: BTreeMap<GridPoint, Vec<(usize, usize)>> = BTreeMap::new();
    for (r, ring) in rings.iter().enumerate() {
        for (i, &p) in ring.iter().enumerate() {
            at_vertex.entry(p).or_default().push((r, i));
        }
    }
    let mut named: Vec<Option<Shore>> = vec![None; total];
    let mut unresolved = 0;
    for run in &coast.runs {
        for w in run.coast.windows(2) {
            let [q, p] = w else { continue };
            let found = step(&rings, &at_vertex, *q, *p);
            unresolved += usize::from(found.is_none() && q != p);
            if let Some((r, segments)) = found {
                let base = offset.get(r).copied().unwrap_or(0);
                for s in segments {
                    if let Some(slot) = named.get_mut(base + s)
                        && slot.is_none()
                    {
                        *slot = Some(run.shore);
                    }
                }
            }
        }
    }
    // Every stretch point, for the rings none reaches: (point, shore), in the order found.
    let anchors: Vec<(GridPoint, Shore)> = coast.runs.iter().flat_map(|run| run.coast.iter().map(move |&p| (p, run.shore))).collect();
    let favoured = if rockiness >= 0.5 { Shore::Rocky } else { Shore::Beach };
    let mut out = Vec::with_capacity(total);
    let mut unreached = 0;
    for (r, ring) in rings.iter().enumerate() {
        let base = offset.get(r).copied().unwrap_or(0);
        let mine = named.get(base..base + ring.len()).unwrap_or(&[]);
        if mine.iter().all(Option::is_none) {
            let first = ring.first().copied().unwrap_or(GridPoint::new(0, 0));
            unreached += usize::from(!anchors.is_empty());
            let shore = nearest(&anchors, first).unwrap_or(favoured);
            out.extend(std::iter::repeat_n(shore, ring.len()));
        } else {
            out.extend(fill_gaps(ring, mine));
        }
    }
    Shores { segments: out, unresolved, unreached, fallback: anchors.is_empty() }
}

/// The shore of the anchor nearest `p` (the first of equals), if there is one.
fn nearest(anchors: &[(GridPoint, Shore)], p: GridPoint) -> Option<Shore> {
    let d2 = |q: GridPoint| {
        let (dx, dy) = (i128::from(q.x) - i128::from(p.x), i128::from(q.y) - i128::from(p.y));
        dx * dx + dy * dy
    };
    anchors.iter().min_by_key(|(q, _)| d2(*q)).map(|&(_, s)| s)
}

/// The segments of the step from `q` to `p`: the ring and its edges, as the [module](self) docs
/// say, or `None` if no walk from `q` reaches `p` along the line.
fn step(rings: &[&[GridPoint]], at_vertex: &BTreeMap<GridPoint, Vec<(usize, usize)>>, q: GridPoint, p: GridPoint) -> Option<(usize, Vec<usize>)> {
    if q == p {
        return None;
    }
    let (dx, dy) = (i128::from(p.x - q.x), i128::from(p.y - q.y));
    let len2 = dx * dx + dy * dy;
    let on_line = |v: GridPoint| {
        let (vx, vy) = (i128::from(v.x - q.x), i128::from(v.y - q.y));
        let cross = dx * vy - dy * vx;
        let dot = dx * vx + dy * vy;
        4 * cross * cross <= 9 * len2 && dot > 0 && dot < len2
    };
    for &(r, i) in at_vertex.get(&q).into_iter().flatten() {
        let Some(ring) = rings.get(r) else { continue };
        let n = ring.len();
        for forward in [true, false] {
            let mut k = i;
            let mut edges = Vec::new();
            for _ in 0..n.min(WALK) {
                let next = if forward { (k + 1) % n } else { (k + n - 1) % n };
                // Forwards the edge from `k` to `next` is edge `k`; backwards it is edge `next`.
                edges.push(if forward { k } else { next });
                k = next;
                match ring.get(k) {
                    Some(&v) if v == p => return Some((r, edges)),
                    Some(&v) if on_line(v) => {}
                    _ => break,
                }
            }
        }
    }
    None
}

/// One ring's shores, its named segments kept and each gap split between the named segments on
/// either side by length along the coast (a tie to the one before). At least one is named.
fn fill_gaps(ring: &[GridPoint], named: &[Option<Shore>]) -> Vec<Shore> {
    let n = ring.len();
    let length = |s: usize| {
        let (a, b) = (ring.get(s).copied(), ring.get((s + 1) % n).copied());
        match (a, b) {
            (Some(a), Some(b)) => {
                let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
                (dx * dx + dy * dy).sqrt()
            }
            _ => 0.0,
        }
    };
    let mut out: Vec<Shore> = named.iter().map(|s| s.unwrap_or(Shore::Beach)).collect();
    let Some(start) = named.iter().position(Option::is_some) else { return out };
    // Walk the ring once from a named segment: each gap is the unnamed segments after a named one.
    let mut k = 0;
    while k < n {
        let s = (start + k) % n;
        if named.get(s).is_some_and(Option::is_some) {
            k += 1;
            continue;
        }
        let before = named.get((s + n - 1) % n).copied().flatten().unwrap_or(Shore::Beach);
        let mut gap = Vec::new();
        while k < n && named.get((start + k) % n).is_some_and(Option::is_none) {
            gap.push((start + k) % n);
            k += 1;
        }
        let after = named.get((start + k) % n).copied().flatten().unwrap_or(before);
        let whole: f64 = gap.iter().map(|&g| length(g)).sum();
        let mut walked = 0.0;
        for &g in &gap {
            let mid = walked + length(g) / 2.0;
            walked += length(g);
            if let Some(slot) = out.get_mut(g) {
                *slot = if mid <= whole - mid { before } else { after };
            }
        }
    }
    out
}

/// The tip table for these segment shores: each shore's brush, segments in a row with one brush
/// merged, from segment 0, at `draw_scale`; `None` when there are no segments or more than
/// [`MAX_TIP_RUNS`] runs.
pub fn table(shores: &[Shore], beach: &BrushRef, rocky: &BrushRef, draw_scale: f64) -> Option<Tips> {
    let mut runs: Vec<TipRun> = Vec::new();
    for (s, shore) in shores.iter().enumerate() {
        let brush = match shore {
            Shore::Beach => beach,
            Shore::Rocky => rocky,
        };
        if runs.last().is_some_and(|r| &r.brush == brush) {
            continue;
        }
        if runs.len() as u64 >= MAX_TIP_RUNS {
            return None;
        }
        runs.push(TipRun { first_segment: u32::try_from(s).ok()?, brush: brush.clone() });
    }
    (!runs.is_empty()).then_some(Tips { moved: [0; 2], draw_scale, runs })
}

/// The tip table of `coast`'s land (see the [module](self) docs).
pub fn of(coast: &Coast, rockiness: f64, band: f64, beach: &BrushRef, rocky: &BrushRef) -> Option<Tips> {
    table(&shores(coast, rockiness).segments, beach, rocky, draw_scale(band))
}

/// The land's edges, as the tip table numbers them.
pub fn segments(land: &MultiPolygon) -> usize {
    land.rings().map(|r| r.points().len()).sum()
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_base::Limits;
    use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
    use fantasymapcraft_worldgen::{Coast, CoastRun, Shore};

    use super::shores;

    fn ring(points: &[(i64, i64)]) -> Ring {
        Ring::new(points.iter().map(|&(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap()
    }

    fn p(x: i64, y: i64) -> GridPoint {
        GridPoint::new(x, y)
    }

    /// A square island of side 8 with a lake in it, and an islet off its east side; the island's
    /// ring as stored, so its vertex numbers are known.
    fn land() -> (MultiPolygon, Vec<GridPoint>) {
        let outer = ring(&[(0, 0), (0, 8), (8, 8), (8, 0)]);
        let lake = ring(&[(3, 3), (5, 3), (5, 5), (3, 5)]);
        let islet = ring(&[(20, 3), (20, 5), (22, 5), (22, 3)]);
        let land = MultiPolygon::new([Polygon::new(outer, [lake]), Polygon::new(islet, [])]);
        let island = land.rings().next().unwrap().points().to_vec();
        (land, island)
    }

    /// The gap across the island ring's vertex 0 is split by length between the named segments on
    /// either side of it; the lake and the islet, which no stretch reaches, take the shore of the
    /// stretch point nearest their first vertex.
    #[test]
    fn a_gap_across_vertex_zero_splits_and_unreached_rings_take_the_nearest_stretch() {
        let (land, v) = land();
        assert_eq!(v.len(), 4);
        // Beach along edge 1 (vertex 1 to 2), rocky along edge 2 (vertex 2 to 3): edges 3 and 0,
        // either side of vertex 0, are the gap, of equal length, so edge 3 goes to the rocky run
        // before it and edge 0 to the beach run after it.
        let runs = vec![CoastRun { shore: Shore::Beach, coast: vec![v[1], v[2]] }, CoastRun { shore: Shore::Rocky, coast: vec![v[2], v[3]] }];
        let coast = Coast { land: land.clone(), runs, inlets: Vec::new(), lost_mouths: Vec::new() };
        let found = shores(&coast, 0.0);
        assert_eq!(found.unresolved, 0);
        assert_eq!(&found.segments[..4], &[Shore::Beach, Shore::Beach, Shore::Rocky, Shore::Rocky], "the gap across vertex 0, split");
        // The ring is stored (0, 0), (0, 8), (8, 8), (8, 0). The lake's first vertex (3, 3) is as
        // near (0, 8), on the beach run, as (8, 0), on the rocky run: the first of equals, Beach.
        // The islet's (20, 3) is nearest (8, 0): Rocky.
        assert_eq!(v, [p(0, 0), p(0, 8), p(8, 8), p(8, 0)]);
        assert_eq!(found.unreached, 2);
        assert_eq!(&found.segments[4..8], &[Shore::Beach; 4], "the lake takes the nearest stretch point's shore");
        assert_eq!(&found.segments[8..12], &[Shore::Rocky; 4], "the islet is nearest the rocky run");
        assert!(!found.fallback);
    }

    /// Land with no stretch takes the shore the rockiness favours, and a step no walk resolves is
    /// counted.
    #[test]
    fn land_with_no_stretch_takes_the_favoured_shore_and_unresolved_steps_are_counted() {
        let (land, v) = land();
        let none = Coast { land: land.clone(), runs: Vec::new(), inlets: Vec::new(), lost_mouths: Vec::new() };
        for (rockiness, shore) in [(0.2, Shore::Beach), (0.5, Shore::Rocky), (0.8, Shore::Rocky)] {
            let found = shores(&none, rockiness);
            assert!(found.fallback && found.unreached == 0);
            assert!(found.segments.iter().all(|s| *s == shore), "rockiness {rockiness}");
        }
        // From the island to the islet is no walk along a ring.
        let off = Coast { land, runs: vec![CoastRun { shore: Shore::Rocky, coast: vec![v[0], p(20, 3)] }], inlets: Vec::new(), lost_mouths: Vec::new() };
        assert_eq!(shores(&off, 0.0).unresolved, 1);
    }
}
