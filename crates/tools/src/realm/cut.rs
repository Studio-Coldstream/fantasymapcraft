//! Cutting a realm's intent in two on the integer grid, so the two parts share one border vertex
//! for vertex (E4.3), with `geom`'s booleans doing the work.
//!
//! An integer boolean rounds each crossing of its inputs' edges to the grid, which would leave the
//! two parts' borders a quantum apart wherever the cut crosses the intent between grid points. So
//! the crossings are made grid points first, and the booleans then meet only at shared vertices:
//!
//! 1. **The cut** is checked: two points apart at least, not crossing or folding back on itself.
//! 2. **Its ends** (D101, refined): an end inside the intent is continued straight until it first
//!    meets the intent's boundary, and stops there; under model P the intent may reach well past
//!    the land, where it is never shown, so a cut from shore to shore must work. An end outside is
//!    not continued, but its straight continuation may not meet the intent ("end it farther out"),
//!    so a cut never divides the realm where it was not drawn. No continuation may meet the cut.
//! 3. **Noding.** Every crossing of the cut with an edge of the intent is rounded to the nearest
//!    grid point and becomes a vertex of both (a step of the cut, or a vertex of the intent, that
//!    lies on the other is added to it as it is). The intent so noded differs from the original
//!    only where the cut crosses an edge between grid points, by less than a quantum.
//! 4. **The pieces.** The noded rings and the cut's sub-edges that run inside the intent make a
//!    planar arrangement whose faces are traced exactly (integer turns at each vertex), each with
//!    its holes: a cut from a lake back to the same lake cuts off the pocket between them. Each face
//!    lies left or right of the cut, which must cross the intent and leave no face on both sides.
//!    A face lies on both sides where a stretch of the cut inside is the only link between rings
//!    (a bridge, found exactly): it joins a hole to the outer edge or to another hole, and no move
//!    of the cut divides the realm (an end inside may be continued to a hole, and one on the
//!    boundary is not continued). A cut crossing a lake can leave pockets on opposite sides:
//!    the surrounding face's hole cycle (or clockwise inner loop at a repeated pinch vertex)
//!    runs along both directions of the cut without a bridge.
//!    The hole crossing is named with advice to stop at its edge or go around it. Where rounding
//!    leaves a sub-edge inconsistent at its ends or makes the cut run into itself (#220), or any
//!    other uncertain arrangement, the corner is named instead. Parts the cut does not touch stay with the larger side. The booleans that make each
//!    side's faces into a part meet only at shared vertices, so they round nothing: the parts'
//!    union is the noded intent exactly, they share no area, and the vertices along the cut are
//!    checked to be corners of both parts or of neither. A corner that only touches the cut is
//!    refused by name (canonical rings drop collinear vertices, so the part across the cut cannot
//!    list it), as is a cut whose rounding made a new crossing near a corner.
//!
//! The arithmetic is exact (`i128` on grid coordinates, within `±2³⁰`). Work is bounded: at most
//! [`MAX_CUT_STEPS`] steps against the intent's at most `doc::realm::MAX_REALM_VERTICES` edges,
//! crossings counted as they are found and refused once the two parts would hold more than twice
//! that many vertices together (neither could then be kept), then booleans under the budget.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::{Limits, Message, limits::MAX_EXTENT_MU_CEILING};
use fantasymapcraft_doc::realm::MAX_REALM_VERTICES;
use fantasymapcraft_engine::ToolError;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint as P, GridRect, MultiPolygon, boolean};

use crate::line::{failed, lit};

/// The most steps of a cut.
pub const MAX_CUT_STEPS: usize = 256;

/// The two parts of a cut intent: left and right of the cut as drawn (looking along it from its
/// first step, as the map is seen), and the noded intent they make up together.
#[derive(Debug)]
pub struct Halves {
    pub left: MultiPolygon,
    pub right: MultiPolygon,
    pub noded: MultiPolygon,
}

/// `(b − a) × (c − a)`: positive when `c` is to the left of `a → b` with `y` up (to the right as
/// the map is seen), zero when the three are on one line.
pub(crate) fn orient(a: P, b: P, c: P) -> i128 {
    (i128::from(b.x) - i128::from(a.x)) * (i128::from(c.y) - i128::from(a.y)) - (i128::from(b.y) - i128::from(a.y)) * (i128::from(c.x) - i128::from(a.x))
}

fn dot(a: P, b: P, c: P) -> i128 {
    (i128::from(b.x) - i128::from(a.x)) * (i128::from(c.x) - i128::from(a.x)) + (i128::from(b.y) - i128::from(a.y)) * (i128::from(c.y) - i128::from(a.y))
}

/// Whether `p`, on the line through `a` and `b`, lies on the segment between them (ends included).
fn within_box(a: P, b: P, p: P) -> bool {
    a.x.min(b.x) <= p.x && p.x <= a.x.max(b.x) && a.y.min(b.y) <= p.y && p.y <= a.y.max(b.y)
}

fn on_segment(a: P, b: P, p: P) -> bool {
    orient(a, b, p) == 0 && within_box(a, b, p)
}

/// Whether segments `ab` and `cd` share any point.
pub(crate) fn touch(a: P, b: P, c: P, d: P) -> bool {
    if !GridRect::new(a, b).intersects(&GridRect::new(c, d)) {
        return false;
    }
    let (d1, d2, d3, d4) = (orient(a, b, c), orient(a, b, d), orient(c, d, a), orient(c, d, b));
    if ((d1 > 0 && d2 < 0) || (d1 < 0 && d2 > 0)) && ((d3 > 0 && d4 < 0) || (d3 < 0 && d4 > 0)) {
        return true;
    }
    on_segment(a, b, c) || on_segment(a, b, d) || on_segment(c, d, a) || on_segment(c, d, b)
}

/// Whether `p → q → r` turns straight back over itself.
pub(crate) fn folds(p: P, q: P, r: P) -> bool {
    orient(p, q, r) == 0 && dot(q, p, r) > 0
}

/// `n / d` rounded to the nearest integer, halves away from zero; `d` is not zero.
fn div_round(n: i128, d: i128) -> i128 {
    let (n, d) = if d < 0 { (-n, -d) } else { (n, d) };
    if n >= 0 { (2 * n + d) / (2 * d) } else { -((-2 * n + d) / (2 * d)) }
}

/// Where a point lies in a region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Inside,
    Boundary,
    Outside,
}

/// Where the point `(x, y) / scale` lies in `region` (non-zero winding), exactly: `scale` 2 places
/// the midpoint of two grid points.
pub fn spot(region: &MultiPolygon, x: i128, y: i128, scale: i128) -> Spot {
    spot_in(region.rings().map(|r| r.points()), x, y, scale)
}

/// Where the point `(x, y) / scale` lies in the region of `loops` (non-zero winding), exactly.
fn spot_in<'a>(loops: impl IntoIterator<Item = &'a [P]>, x: i128, y: i128, scale: i128) -> Spot {
    let mut winding = 0i64;
    for pts in loops {
        for (i, &a) in pts.iter().enumerate() {
            let b = pts.get(i + 1).copied().unwrap_or(pts[0]);
            let (ax, ay, bx, by) = (i128::from(a.x) * scale, i128::from(a.y) * scale, i128::from(b.x) * scale, i128::from(b.y) * scale);
            let cross = (bx - ax) * (y - ay) - (by - ay) * (x - ax);
            if cross == 0 && ax.min(bx) <= x && x <= ax.max(bx) && ay.min(by) <= y && y <= ay.max(by) {
                return Spot::Boundary;
            }
            if ay <= y && by > y && cross > 0 {
                winding += 1;
            }
            if ay > y && by <= y && cross < 0 {
                winding -= 1;
            }
        }
    }
    if winding != 0 { Spot::Inside } else { Spot::Outside }
}

/// The widest limits a map may have: the cut's frame may reach past a map's own.
fn widest() -> Result<Limits, ToolError> {
    Limits::default().with_max_extent_mu(MAX_EXTENT_MU_CEILING).map_err(|e| failed(&e))
}

/// Where the ray from `p` along `d` leaves the frame `f` (`p` inside it), rounded onto its side.
fn exit(p: P, d: (i128, i128), f: GridRect) -> P {
    let (lo, hi) = (f.min(), f.max());
    let (px, py) = (i128::from(p.x), i128::from(p.y));
    // The distance along the ray to each side it heads for, as a fraction num / den ≥ 0.
    let side = |dc: i128, pc: i128, lo: i64, hi: i64| -> Option<(i128, i128, i128)> {
        match dc {
            0 => None,
            d if d > 0 => Some((i128::from(hi) - pc, d, i128::from(hi))),
            d => Some((pc - i128::from(lo), -d, i128::from(lo))),
        }
    };
    let (tx, ty) = (side(d.0, px, lo.x, hi.x), side(d.1, py, lo.y, hi.y));
    let x_first = match (tx, ty) {
        (Some((xn, xd, _)), Some((yn, yd, _))) => xn * yd <= yn * xd,
        (Some(_), None) => true,
        _ => false,
    };
    let clamp = |v: i128, lo: i64, hi: i64| i64::try_from(v.clamp(i128::from(lo), i128::from(hi))).unwrap_or(lo);
    match (x_first, tx, ty) {
        (true, Some((_, _, x)), _) => {
            let y = py + div_round(d.1 * (x - px), d.0);
            P::new(clamp(x, lo.x, hi.x), clamp(y, lo.y, hi.y))
        }
        (_, _, Some((_, _, y))) => {
            let x = px + div_round(d.0 * (y - py), d.1);
            P::new(clamp(x, lo.x, hi.x), clamp(y, lo.y, hi.y))
        }
        _ => p,
    }
}

/// A refusal naming the realm.
fn refused(text: &'static str, realm: u64) -> ToolError {
    ToolError::Failed(Message::new(text).with("id", lit(realm.to_string())))
}

/// The refusal of a cut that crosses the realm more often than its parts could keep.
fn too_often(realm: u64, most: usize) -> ToolError {
    ToolError::Failed(
        Message::new("The cut crosses realm {id} too often: its two parts would have more than {max} vertices together.")
            .with("id", lit(realm.to_string()))
            .with("max", lit(most.to_string())),
    )
}

/// Inserts `p` at `key` along a segment, unless it is one of the segment's ends; 1 if it did.
fn add(list: &mut Vec<(i128, P)>, key: i128, p: P, ends: (P, P)) -> usize {
    if p != ends.0 && p != ends.1 {
        list.push((key, p));
        1
    } else {
        0
    }
}

/// `points` with each segment's inserts, in order along it; a closed loop when `closed`.
fn with_inserts(points: &[P], inserts: &mut [Vec<(i128, P)>], closed: bool) -> Vec<P> {
    let mut out = Vec::with_capacity(points.len() + inserts.iter().map(Vec::len).sum::<usize>());
    for (i, &p) in points.iter().enumerate() {
        out.push(p);
        if let Some(list) = inserts.get_mut(i) {
            list.sort();
            out.extend(list.iter().map(|&(_, q)| q));
        }
    }
    if !closed && let Some(&last) = points.last() {
        out.push(last);
    }
    out.dedup();
    out
}

/// Where a cut sub-edge is: in the realm, or not (outside it, or along its boundary).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    In,
    Out,
}

/// Where `d` lies after `r`, turning counter-clockwise (orient's sense): `r` itself first, then
/// the open half-turn after it with its end, then the rest.
fn turn_cmp(r: (i128, i128), d1: (i128, i128), d2: (i128, i128)) -> std::cmp::Ordering {
    let cross = |a: (i128, i128), b: (i128, i128)| a.0 * b.1 - a.1 * b.0;
    let class = |d: (i128, i128)| {
        let (c, dt) = (cross(r, d), r.0 * d.0 + r.1 * d.1);
        if c == 0 && dt > 0 {
            0
        } else if c >= 0 {
            1
        } else {
            2
        }
    };
    class(d1).cmp(&class(d2)).then_with(|| 0.cmp(&cross(d1, d2)))
}

/// A direction, exact.
type Dir = (i128, i128);

/// Where a contact must be added to the intent: ring, edge and key along it.
type Insert = Option<(usize, usize, i128)>;

fn dir(from: P, to: P) -> (i128, i128) {
    (i128::from(to.x) - i128::from(from.x), i128::from(to.y) - i128::from(from.y))
}

/// The point where the straight continuation from `p` (inside the intent) to `far` first meets
/// the intent's boundary, as noding makes it: a vertex the ray passes through, or a crossing
/// rounded to the grid, which is then added to its edge in `ring_ins`. `None` if it meets nothing.
fn first_contact(rings: &[&[P]], ring_ins: &mut [Vec<Vec<(i128, P)>>], p: P, far: P) -> Option<P> {
    let ray = GridRect::new(p, far);
    let mut best: Option<(i128, P, Insert)> = None;
    for (r, points) in rings.iter().enumerate() {
        for e in 0..points.len() {
            let (u, w) = (points[e], points[(e + 1) % points.len()]);
            if !ray.intersects(&GridRect::new(u, w)) {
                continue;
            }
            let (d1, d2, d3, d4) = (orient(p, far, u), orient(p, far, w), orient(u, w, p), orient(u, w, far));
            let mut found: Vec<(P, Insert)> = Vec::new();
            if ((d1 > 0 && d2 < 0) || (d1 < 0 && d2 > 0)) && ((d3 > 0 && d4 < 0) || (d3 < 0 && d4 > 0)) {
                let v = P::new(
                    i64::try_from(i128::from(u.x) + div_round((i128::from(w.x) - i128::from(u.x)) * d1, d1 - d2)).unwrap_or(u.x),
                    i64::try_from(i128::from(u.y) + div_round((i128::from(w.y) - i128::from(u.y)) * d1, d1 - d2)).unwrap_or(u.y),
                );
                found.push((v, (v != u && v != w).then(|| (r, e, dot(u, w, v)))));
            } else {
                if d1 == 0 && within_box(p, far, u) {
                    found.push((u, None));
                }
                if d2 == 0 && within_box(p, far, w) {
                    found.push((w, None));
                }
                if d4 == 0 && within_box(u, w, far) {
                    found.push((far, (far != u && far != w).then(|| (r, e, dot(u, w, far)))));
                }
            }
            for (v, insert) in found {
                let key = dot(p, far, v);
                if best.as_ref().is_none_or(|&(k, _, _)| key < k) {
                    best = Some((key, v, insert));
                }
            }
        }
    }
    let (_, v, insert) = best?;
    if let Some((r, e, key)) = insert
        && let Some(list) = ring_ins.get_mut(r).and_then(|ins| ins.get_mut(e))
    {
        list.push((key, v));
    }
    Some(v)
}

/// The intent cut along `cut` (see the [module](self) docs); `realm` is named in refusals.
pub fn split(intent: &MultiPolygon, cut: &[P], realm: u64, budget: &BooleanBudget) -> Result<Halves, ToolError> {
    let mut cut = cut.to_vec();
    cut.dedup();
    let (Some(&start), Some(&end)) = (cut.first(), cut.last()) else {
        return Err(refused("The cut of realm {id} needs two points apart.", realm));
    };
    if cut.len() < 2 || cut.len() > MAX_CUT_STEPS {
        return Err(refused("The cut of realm {id} needs 2 to 256 points, two of them apart.", realm));
    }
    // 1. The cut as drawn.
    let segments: Vec<(P, P)> = cut.windows(2).map(|w| (w[0], w[1])).collect();
    for (i, &(a, b)) in segments.iter().enumerate() {
        for (j, &(c, d)) in segments.iter().enumerate().skip(i + 1) {
            let crosses = if j == i + 1 { folds(a, b, d) } else { touch(a, b, c, d) };
            if crosses {
                return Err(refused("The cut of realm {id} crosses or runs back over itself.", realm));
            }
        }
    }
    // 2. Its ends, continued straight towards a frame round the intent and the cut: from an end
    // inside the intent only until the continuation first meets its boundary; from an end outside
    // all the way, and then it may not meet the intent.
    let wide = widest()?;
    let max = wide.max_extent_quanta();
    let bounds = intent.bounds().ok_or_else(|| refused("Realm {id} has no area to cut.", realm))?;
    let bounds = cut.iter().fold(bounds, |r, &p| r.including(p));
    let grow = |v: i64, by: i64| v.saturating_add(by).clamp(-max, max);
    let frame = GridRect::new(P::new(grow(bounds.min().x, -1), grow(bounds.min().y, -1)), P::new(grow(bounds.max().x, 1), grow(bounds.max().y, 1)));
    let away = |from: P, to: P| (i128::from(from.x) - i128::from(to.x), i128::from(from.y) - i128::from(to.y));
    let (s_next, e_prev) = (cut.get(1).copied().unwrap_or(end), cut.get(cut.len() - 2).copied().unwrap_or(start));
    let exits = [exit(start, away(start, s_next), frame), exit(end, away(end, e_prev), frame)];
    let rings: Vec<&[P]> = intent.rings().map(|r| r.points()).collect();
    let mut ring_ins: Vec<Vec<Vec<(i128, P)>>> = rings.iter().map(|r| vec![Vec::new(); r.len()]).collect();
    let mut reach = [start, end];
    let mut outside = [false; 2];
    for (i, p) in [start, end].into_iter().enumerate() {
        match spot(intent, i128::from(p.x), i128::from(p.y), 1) {
            Spot::Outside => {
                outside[i] = true;
                reach[i] = exits[i];
            }
            Spot::Boundary => {}
            Spot::Inside => reach[i] = first_contact(&rings, &mut ring_ins, p, exits[i]).unwrap_or(p),
        }
    }
    let rays = [(reach[0], start), (end, reach[1])];
    let last = segments.len() - 1;
    let into_itself = || refused("The cut of realm {id}, continued straight past its ends, runs into itself; end it farther out.", realm);
    for (r, &(a, b)) in rays.iter().enumerate() {
        if a == b {
            continue;
        }
        for (i, &(c, d)) in segments.iter().enumerate() {
            // A continuation meets its own end segment only at the end it continues.
            let meets = match (r, i) {
                (0, 0) => folds(a, b, d),
                (1, i) if i == last => folds(c, a, b),
                _ => touch(a, b, c, d),
            };
            if meets {
                return Err(into_itself());
            }
        }
    }
    if rays[0].0 != rays[0].1 && rays[1].0 != rays[1].1 && touch(rays[0].0, rays[0].1, rays[1].0, rays[1].1) {
        return Err(into_itself());
    }
    for (&(a, b), _) in rays.iter().zip(outside).filter(|&(&(a, b), out)| out && a != b) {
        if rings.iter().any(|points| (0..points.len()).any(|e| touch(a, b, points[e], points[(e + 1) % points.len()]))) {
            return Err(refused("The cut of realm {id}, continued straight past its ends, meets the realm; end it farther out.", realm));
        }
    }
    // The cut that divides: as drawn, with each inside end's continuation to the boundary.
    if !outside[0] {
        cut.insert(0, reach[0]);
    }
    if !outside[1] {
        cut.push(reach[1]);
    }
    cut.dedup();
    let segments: Vec<(P, P)> = cut.windows(2).map(|w| (w[0], w[1])).collect();
    // 3. Noding: the crossings become grid points of both, counted as they are found. The rings
    // are first bent through the points where inside ends' continuations stop, so a continuation
    // ends at a vertex of the ring it meets and its contact is rounded once, not again.
    let bent: Vec<Vec<P>> = rings.iter().zip(ring_ins.iter_mut()).map(|(r, ins)| with_inserts(r, ins, true)).collect();
    let mut ring_ins: Vec<Vec<Vec<(i128, P)>>> = bent.iter().map(|r| vec![Vec::new(); r.len()]).collect();
    let most = 2 * usize::try_from(MAX_REALM_VERTICES).unwrap_or(usize::MAX);
    let mut vertices = bent.iter().map(Vec::len).sum::<usize>() + cut.len();
    let mut cut_ins: Vec<Vec<(i128, P)>> = vec![Vec::new(); segments.len()];
    for (points, ins) in bent.iter().zip(ring_ins.iter_mut()) {
        for (e, list) in ins.iter_mut().enumerate() {
            let (u, w) = (points[e], points[(e + 1) % points.len()]);
            let edge = GridRect::new(u, w);
            if vertices > most {
                return Err(too_often(realm, most));
            }
            for (k, &(a, b)) in segments.iter().enumerate() {
                if !GridRect::new(a, b).intersects(&edge) {
                    continue;
                }
                let (d1, d2, d3, d4) = (orient(a, b, u), orient(a, b, w), orient(u, w, a), orient(u, w, b));
                let seg = &mut cut_ins[k];
                if d1 == 0 && d2 == 0 {
                    // On one line: an overlap longer than a point runs along the edge.
                    let len = dot(a, b, b);
                    let (tu, tw) = (dot(a, b, u), dot(a, b, w));
                    if tu.max(tw).min(len) > tu.min(tw).max(0) {
                        return Err(refused("The cut runs along an edge of realm {id}; cut across it.", realm));
                    }
                } else if ((d1 > 0 && d2 < 0) || (d1 < 0 && d2 > 0)) && ((d3 > 0 && d4 < 0) || (d3 < 0 && d4 > 0)) {
                    let v = P::new(
                        i64::try_from(i128::from(u.x) + div_round((i128::from(w.x) - i128::from(u.x)) * d1, d1 - d2)).unwrap_or(u.x),
                        i64::try_from(i128::from(u.y) + div_round((i128::from(w.y) - i128::from(u.y)) * d1, d1 - d2)).unwrap_or(u.y),
                    );
                    vertices += add(list, dot(u, w, v), v, (u, w)) + add(seg, dot(a, b, v), v, (a, b));
                } else {
                    if d1 == 0 && within_box(a, b, u) {
                        vertices += add(seg, dot(a, b, u), u, (a, b));
                    }
                    if d2 == 0 && within_box(a, b, w) {
                        vertices += add(seg, dot(a, b, w), w, (a, b));
                    }
                    if d3 == 0 && within_box(u, w, a) {
                        vertices += add(list, dot(u, w, a), a, (u, w));
                    }
                    if d4 == 0 && within_box(u, w, b) {
                        vertices += add(list, dot(u, w, b), b, (u, w));
                    }
                }
            }
        }
    }
    if vertices > most {
        return Err(too_often(realm, most));
    }
    let loops: Vec<Vec<P>> = bent.iter().zip(ring_ins.iter_mut()).map(|(r, ins)| with_inserts(r, ins, true)).collect();
    let noded = MultiPolygon::from_loops(&loops, &wide, budget).map_err(|e| failed(&e))?;
    let noded_cut = with_inserts(&cut, &mut cut_ins, false);
    // 4. The pieces: the noded intent's faces, on each side of the cut where it runs inside.
    let corner = || refused("The cut passes too close to a corner of realm {id} to divide it exactly; move it a little.", realm);
    let pieces = faces(&loops, &noded, &noded_cut, &cut).map_err(|cause| match cause {
        FaceError::Corner => corner(),
        FaceError::CrossesLake => refused(
            "The cut crosses a hole in realm {id}, so it does not divide the realm in two; end the cut at the hole's edge or draw it around the hole.",
            realm,
        ),
    })?;
    if pieces.border.is_empty() {
        return Err(refused("The cut does not cross realm {id}.", realm));
    }
    if pieces.both {
        // An end inside is continued only to the first boundary it meets, which may be a hole's,
        // and an end on the boundary not at all, so a cut may join a hole to the outer edge or to
        // another hole, and moving it never helps. Otherwise rounding near a corner left a face on
        // both sides (#148).
        return Err(if pieces.joins {
            refused("The cut does not divide realm {id} in two: it joins a hole to the outer edge or to another hole.", realm)
        } else {
            corner()
        });
    }
    let area = |loops: &[Vec<P>]| -> Result<MultiPolygon, ToolError> {
        let side = MultiPolygon::from_loops(loops, &wide, budget).map_err(|e| failed(&e))?;
        boolean(&noded, &side, BoolOp::Intersection, &wide, budget).map_err(|e| failed(&e))
    };
    let (mut left, mut right) = (area(&pieces.left)?, area(&pieces.right)?);
    if left.is_empty() || right.is_empty() {
        return Err(refused("The cut does not divide realm {id} in two.", realm));
    }
    // What the cut does not touch stays with the larger part, which keeps the realm.
    let both = boolean(&left, &right, BoolOp::Union, &wide, budget).map_err(|e| failed(&e))?;
    let untouched = boolean(&noded, &both, BoolOp::Difference, &wide, budget).map_err(|e| failed(&e))?;
    if !untouched.is_empty() {
        let larger = if right.twice_area() > left.twice_area() { &mut right } else { &mut left };
        *larger = boolean(larger, &untouched, BoolOp::Union, &wide, budget).map_err(|e| failed(&e))?;
    }
    // 5. Checked: the parts make up the noded intent, share no area, and list the same vertices
    // along the cut (a corner of one that only touches the cut would be a vertex of one alone).
    let union = boolean(&left, &right, BoolOp::Union, &wide, budget).map_err(|e| failed(&e))?;
    let shared = boolean(&left, &right, BoolOp::Intersection, &wide, budget).map_err(|e| failed(&e))?;
    if union != noded || !shared.is_empty() {
        return Err(corner());
    }
    let corners = |m: &MultiPolygon| m.rings().flat_map(|r| r.points().iter().copied()).collect::<BTreeSet<P>>();
    let (in_left, in_right) = (corners(&left), corners(&right));
    if pieces.border.iter().any(|p| in_left.contains(p) != in_right.contains(p)) {
        return Err(refused("The cut passes exactly through a corner of realm {id} that only touches it; move it a little.", realm));
    }
    Ok(Halves { left, right, noded })
}

/// The faces of the noded intent cut along the noded cut where it runs inside.
struct Pieces {
    /// The faces left and right of the cut as the map is seen.
    left: Vec<Vec<P>>,
    right: Vec<Vec<P>>,
    /// Whether a face lies on both sides: the cut does not divide the realm exactly.
    both: bool,
    /// Whether, with a face on both sides, a stretch of the cut inside joins two rings that only it
    /// connects (a hole and the outer edge, or two holes): no move of the cut would divide the
    /// realm. Otherwise rounding near a corner left the face so.
    joins: bool,
    /// The points of the cut where it runs inside.
    border: BTreeSet<P>,
}

/// Why the arrangement cannot be separated into faces on either side of the cut.
enum FaceError {
    Corner,
    CrossesLake,
}

/// Traces the faces of the intent's noded rings `loops` cut along `cut` where it runs inside
/// `noded`, distinguishing corner rounding from pockets on opposite sides across a lake.
fn faces(loops: &[Vec<P>], noded: &MultiPolygon, cut: &[P], drawn: &[P]) -> Result<Pieces, FaceError> {
    // The region on the left of every boundary edge (orient's sense), rings turned to make it so.
    let shoelace: i128 = loops.iter().map(|l| twice_area(l)).sum();
    let rings: Vec<Vec<P>> = loops.iter().map(|l| if shoelace > 0 { l.clone() } else { l.iter().rev().copied().collect() }).collect();
    // The boundary's directions at each of its vertices: out of it, or back along the edge into it.
    let mut at: BTreeMap<P, Vec<(Dir, bool)>> = BTreeMap::new();
    // The ring each boundary vertex is on, and the rings that meet at a vertex, as links.
    let mut ring_at: BTreeMap<P, usize> = BTreeMap::new();
    let mut links: Vec<(usize, usize, bool)> = Vec::new();
    for (r, ring) in rings.iter().enumerate() {
        let n = ring.len();
        for i in 0..n {
            let (p, q) = (ring[i], ring[(i + 1) % n]);
            at.entry(p).or_default().push((dir(p, q), true));
            at.entry(q).or_default().push((dir(q, p), false));
            let first = *ring_at.entry(p).or_insert(r);
            if first != r {
                links.push((first, r, false));
            }
        }
    }
    // Where each cut sub-edge is: as it leads from a boundary vertex (`side_at`); elsewhere as the
    // sub-edge before it.
    let mut sides = Vec::with_capacity(cut.len().saturating_sub(1));
    let mut side = None;
    for w in cut.windows(2) {
        let (a, b) = (w[0], w[1]);
        side = match at.get(&a) {
            Some(around) => Some(side_at(around, dir(a, b)).ok_or(FaceError::Corner)?),
            None => match side {
                Some(s) => Some(s),
                None => Some(match spot(noded, i128::from(a.x) + i128::from(b.x), i128::from(a.y) + i128::from(b.y), 2) {
                    Spot::Inside => Side::In,
                    Spot::Outside => Side::Out,
                    Spot::Boundary => return Err(FaceError::Corner),
                }),
            },
        };
        sides.push(side.ok_or(FaceError::Corner)?);
    }
    // A sub-edge must agree at both ends. Otherwise rounding made an un-noded crossing,
    // so topology inferred from these sides cannot distinguish a lake from a corner.
    let skewed = cut.windows(2).zip(&sides).any(|(w, &side)| at.get(&w[1]).is_some_and(|around| side_at(around, dir(w[1], w[0])) != Some(side)));
    // Half-edges: the boundary's, and the cut's inside sub-edges both ways (with their direction).
    let mut half: Vec<(P, P, Option<bool>)> = rings.iter().flat_map(|r| (0..r.len()).map(move |i| (r[i], r[(i + 1) % r.len()], None))).collect();
    let mut border = BTreeSet::new();
    for (w, &side) in cut.windows(2).zip(&sides) {
        if side == Side::In {
            half.push((w[0], w[1], Some(true)));
            half.push((w[1], w[0], Some(false)));
            border.extend([w[0], w[1]]);
        }
    }
    let mut out: BTreeMap<P, Vec<usize>> = BTreeMap::new();
    for (i, &(a, _, _)) in half.iter().enumerate() {
        out.entry(a).or_default().push(i);
    }
    // Each cycle round a face, keeping the face on the left: at each vertex, the edge first
    // clockwise from the way back; with whether it runs along the cut forward, and back.
    let mut seen = vec![false; half.len()];
    let mut cycles: Vec<(Vec<P>, bool, bool)> = Vec::new();
    let mut pinched_lake_both = false;
    for first in 0..half.len() {
        if seen[first] {
            continue;
        }
        let (mut e, mut cycle, mut forward, mut back) = (first, Vec::new(), false, false);
        // Prefixes at repeated vertices expose an inner, clockwise loop even when it is
        // attached to the outer cycle at a pinch. Keep this diagnostic separate from faces:
        // it must never change whether a cut is accepted.
        let mut visits = BTreeMap::new();
        let mut excursions = Vec::new();
        let (mut area_sum, mut forwards, mut backs) = (0_i128, 0_usize, 0_usize);
        while !seen[e] {
            seen[e] = true;
            let (a, b, along) = half[e];
            if at.get(&a).is_some_and(|around| around.len() > 2) {
                if let Some(&(area, f, back0)) = visits.get(&a) {
                    excursions.push((area_sum - area, forwards - f, backs - back0));
                } else {
                    visits.insert(a, (area_sum, forwards, backs));
                }
            }
            area_sum += i128::from(a.x) * i128::from(b.y) - i128::from(b.x) * i128::from(a.y);
            forwards += usize::from(along == Some(true));
            backs += usize::from(along == Some(false));
            cycle.push(a);
            match along {
                Some(true) => forward = true,
                Some(false) => back = true,
                None => {}
            }
            let r = dir(b, a);
            e = *out.get(&b).ok_or(FaceError::Corner)?.iter().max_by(|&&x, &&y| turn_cmp(r, dir(b, half[x].1), dir(b, half[y].1))).ok_or(FaceError::Corner)?;
        }
        if e != first {
            return Err(FaceError::Corner);
        }
        // The inner loop may straddle the cycle's starting edge. Check the complementary
        // excursion too, so the diagnosis does not depend on the ring's starting vertex.
        pinched_lake_both |= excursions.iter().any(|&(area, f, b)| (area < 0 && f > 0 && b > 0) || (area_sum - area < 0 && forwards > f && backs > b));
        cycles.push((cycle, forward, back));
    }
    // A face is its outer cycle, which turns left (positive area), with the cycles round its holes,
    // which turn right and are traced apart. A hole's cycle the cut runs along (a cut from a lake
    // back to the same lake) puts its face on that side, though the outer cycle may have no cut
    // edge at all (#180). Its face lies just left of each of its edges, so the face's outer cycle
    // is the smallest one strictly round an edge's midpoint: an outer cycle along that edge has
    // the other side on its left. As the cut is one path, only one hole's cycle can run along it:
    // once a stretch inside touches only holes of a face, the cut reaches other faces only through
    // those lakes, and enters any face there across its outer ring, so no second hole's cycle can
    // run along it, unless rounding near a corner tangled the faces. So the search is linear.
    let area: Vec<i128> = cycles.iter().map(|c| twice_area(&c.0)).collect();
    let mut host: Vec<usize> = (0..cycles.len()).collect();
    let mut holes = (0..cycles.len()).filter(|&i| area[i] < 0 && (cycles[i].1 || cycles[i].2));
    let mut lake_both = false;
    if let Some(i) = holes.next() {
        if holes.next().is_some() {
            return Err(FaceError::Corner);
        }
        lake_both = cycles[i].1 && cycles[i].2;
        let (a, b) = (cycles[i].0[0], *cycles[i].0.get(1).ok_or(FaceError::Corner)?);
        let (x, y) = (i128::from(a.x) + i128::from(b.x), i128::from(a.y) + i128::from(b.y));
        let round = |j: &usize| area[*j] > 0 && spot_in([cycles[*j].0.as_slice()], x, y, 2) == Spot::Inside;
        host[i] = (0..cycles.len()).filter(round).min_by_key(|&j| area[j]).ok_or(FaceError::Corner)?;
    }
    let mut faces: Vec<(Vec<usize>, bool, bool)> = vec![(Vec::new(), false, false); cycles.len()];
    for (i, &(_, forward, back)) in cycles.iter().enumerate() {
        let face = &mut faces[host[i]];
        face.0.push(i);
        face.1 |= forward;
        face.2 |= back;
    }
    let mut pieces = Pieces { left: Vec::new(), right: Vec::new(), both: false, joins: false, border };
    for (members, forward, back) in faces {
        let side = match (forward, back) {
            (true, true) => {
                pieces.both = true;
                continue;
            }
            // A face on the left of the cut in orient's sense is on its right as the map is seen.
            (true, false) => &mut pieces.right,
            (false, true) => &mut pieces.left,
            (false, false) => continue,
        };
        side.extend(members.into_iter().map(|i| std::mem::take(&mut cycles[i].0)));
    }
    if pieces.both {
        // Each stretch of the cut inside, from a boundary vertex to the next, links the rings at
        // its ends; a stretch with an end off the boundary links nothing.
        let mut from = None;
        for (w, side) in cut.windows(2).zip(&sides) {
            if *side == Side::Out {
                from = None;
                continue;
            }
            if let Some(&r) = ring_at.get(&w[0]) {
                from = Some(r);
            }
            if let (Some(a), Some(&b)) = (from, ring_at.get(&w[1])) {
                links.push((a, b, true));
                from = None;
            }
        }
        // Rounding near a corner can leave a sub-edge crossing the boundary where noding made no
        // vertex: it then leads in from one end and out from the other, the links say nothing, and
        // the corner is named.
        pieces.joins = !skewed && bridged(rings.len(), &links);
        // A hole cycle on both sides without a bridge leaves pockets on opposite sides of a
        // hole crossing (a lake or an enclave). This topology survives a small move; only inconsistent noding calls
        // for the corner advice: a sub-edge skewed at its ends, or a cut that rounding made run into
        // itself, whose faces were traced through a crossing with no vertex (#220). A hole here is
        // intent geometry, with no separate lake name.
        if (lake_both || pinched_lake_both) && !skewed && !pieces.joins {
            return Err(if rounded_into_itself(cut, &sides, drawn) { FaceError::Corner } else { FaceError::CrossesLake });
        }
    }
    Ok(pieces)
}

/// The most pairs of the cut's sub-edges [`rounded_into_itself`] compares.
const MAX_SELF_PAIRS: usize = 1 << 22;

/// Whether two of the noded cut's sub-edges inside (`sides` In) meet other than where consecutive
/// ones share their vertex. The cut was checked not to cross or fold back on itself as drawn, with
/// its continuations (`drawn`, whose segments the noded `cut` follows), so only rounding a
/// crossing or a continuation's contact to the grid can make it do so (#220): the arrangement then
/// has a crossing with no vertex, and the faces traced through it say nothing.
///
/// Consecutive sub-edges are checked for folding back. Otherwise only sub-edges of two different
/// drawn segments are compared, where the two segments' inside sub-edges come near: those of one
/// drawn segment are in order of their projection along it, and rounded points are a quantum
/// apart within under a quantum of it, so at most two share a projection and no two that are not
/// consecutive meet. Choosing the pairs costs at most the sub-edges once per pair of drawn
/// segments; past [`MAX_SELF_PAIRS`] comparisons the arrangement counts as uncertain too.
fn rounded_into_itself(cut: &[P], sides: &[Side], drawn: &[P]) -> bool {
    let inside = |k: usize| sides.get(k) == Some(&Side::In) && k + 1 < cut.len();
    if (0..sides.len()).any(|k| inside(k) && inside(k + 1) && folds(cut[k], cut[k + 1], cut[k + 2])) {
        return true;
    }
    // The inside sub-edges of each drawn segment, and the box round them.
    let mut of: Vec<(Vec<usize>, Option<GridRect>)> = vec![(Vec::new(), None); drawn.len().max(1)];
    let mut segment = 0;
    for k in 0..cut.len().saturating_sub(1) {
        if inside(k)
            && let Some((list, bounds)) = of.get_mut(segment)
        {
            list.push(k);
            *bounds = Some(bounds.map_or(GridRect::new(cut[k], cut[k + 1]), |r| r.including(cut[k]).including(cut[k + 1])));
        }
        if drawn.get(segment + 1) == Some(&cut[k + 1]) {
            segment += 1;
        }
    }
    let edge = |k: usize| GridRect::new(cut[k], cut[k + 1]);
    let mut pairs = 0;
    for (a, (first, ra)) in of.iter().enumerate() {
        for (second, rb) in of.iter().skip(a + 1) {
            let (Some(ra), Some(rb)) = (ra, rb) else { continue };
            if !ra.intersects(rb) {
                continue;
            }
            let near: Vec<usize> = second.iter().copied().filter(|&k| edge(k).intersects(ra)).collect();
            for j in first.iter().copied().filter(|&j| edge(j).intersects(rb)) {
                for &k in &near {
                    // Consecutive across a drawn vertex: their fold is checked above.
                    if k == j + 1 {
                        continue;
                    }
                    pairs += 1;
                    if pairs > MAX_SELF_PAIRS {
                        return true;
                    }
                    if touch(cut[j], cut[j + 1], cut[k], cut[k + 1]) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Twice the signed area of the loop `l`: positive when it turns left (orient's sense).
fn twice_area(l: &[P]) -> i128 {
    (0..l.len()).map(|i| i128::from(l[i].x) * i128::from(l[(i + 1) % l.len()].y) - i128::from(l[(i + 1) % l.len()].x) * i128::from(l[i].y)).sum()
}

/// Where the direction `d` leads from a boundary vertex whose boundary directions are `around`:
/// into the region iff the boundary direction just clockwise of it leads out of that vertex.
/// `None` along a boundary edge, which is neither in nor out: rounding met an edge.
fn side_at(around: &[(Dir, bool)], d: Dir) -> Option<Side> {
    if around.iter().any(|x| turn_cmp(d, x.0, d) == std::cmp::Ordering::Equal) {
        return None;
    }
    let next = around.iter().max_by(|x, y| turn_cmp(d, x.0, y.0))?;
    Some(if next.1 { Side::In } else { Side::Out })
}

/// Whether a link marked `true` between the `n` rings is a bridge: on no cycle of the links, so
/// it alone connects the rings on its two sides. Tarjan's low points, depth first without
/// recursion, in time linear in the links.
fn bridged(n: usize, links: &[(usize, usize, bool)]) -> bool {
    let mut next: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n];
    for (k, &(a, b, _)) in links.iter().enumerate() {
        if a < n && b < n {
            next[a].push((b, k));
            next[b].push((a, k));
        }
    }
    let (mut order, mut low) = (vec![usize::MAX; n], vec![0; n]);
    let mut time = 0;
    for root in 0..n {
        if order[root] != usize::MAX {
            continue;
        }
        (order[root], low[root]) = (time, time);
        time += 1;
        // Each ring on the path, the link it was reached by, and the next of its links to follow.
        let mut path = vec![(root, usize::MAX, 0)];
        while let Some(top) = path.last_mut() {
            let (r, by) = (top.0, top.1);
            let step = next[r].get(top.2).copied();
            top.2 += 1;
            match step {
                // Not back along the link this ring was reached by (another link may lead back).
                Some((_, k)) if k == by => {}
                Some((s, k)) if order[s] == usize::MAX => {
                    (order[s], low[s]) = (time, time);
                    time += 1;
                    path.push((s, k, 0));
                }
                Some((s, _)) => low[r] = low[r].min(order[s]),
                None => {
                    path.pop();
                    if let Some(&(up, _, _)) = path.last() {
                        low[up] = low[up].min(low[r]);
                        if low[r] > order[up] && links.get(by).is_some_and(|l| l.2) {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}
