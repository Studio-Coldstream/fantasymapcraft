//! Walls as bands that join cleanly (R7 B0, D-t): each wall's share of a band `half` quanta either side of its line,
//! mitred against the walls that meet it at either end, so corners, T-junctions and joins at any angle close without
//! a notch or an overlap showing; an end no other wall meets is squared off `half` past it.
//!
//! The band of the walls together is the union of the pieces: round every corner where walls meet, the pieces fan
//! out from the corner, each to the mitre it shares with the wall beside it on either side (the point where their
//! sides' lines cross), so neighbouring pieces share an edge and the fan closes. Where two walls meet at so sharp an
//! angle that the mitre would reach more than [`MITRE_LIMIT`] half widths from the corner, the join is bevelled: the
//! piece on the one side takes the triangle between the two sides' points.
//!
//! The same lines `lines`' smooth bands mitre along a road (HP-02) are used here for a graph: a wall plan meets at
//! corners of any number of walls, which a polyline's joins do not cover. Only `+ − × ÷` and a square root, which
//! IEEE 754 rounds the same everywhere; every point is rounded to the quantum, and a corner two pieces share is
//! worked out once, so they share it exactly.

use std::collections::BTreeMap;

use fantasymapcraft_geom::GridPoint;

/// How far a mitre may reach from its corner, in half widths, before the join is bevelled: an angle of about 29°.
pub const MITRE_LIMIT: f64 = 4.0;

type P = [f64; 2];

fn of(p: GridPoint) -> P {
    [p.x as f64, p.y as f64]
}

fn unit(v: P) -> Option<P> {
    let len = (v[0] * v[0] + v[1] * v[1]).sqrt();
    (len > 0.0).then(|| [v[0] / len, v[1] / len])
}

/// `v` turned a quarter from `x` towards `y`.
fn turned(v: P) -> P {
    [-v[1], v[0]]
}

fn cross(a: P, b: P) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn grid(p: P) -> GridPoint {
    // Clamped, so the cast keeps it; a plan's points are far inside.
    GridPoint::new(p[0].round().clamp(-9.0e15, 9.0e15) as i64, p[1].round().clamp(-9.0e15, 9.0e15) as i64)
}

/// An angle, from `x` towards `y`, as a number that rises with it through one turn (0 to 4): no trigonometry.
fn turn(v: P) -> f64 {
    let (x, y) = (v[0], v[1]);
    let s = x.abs() + y.abs();
    if s == 0.0 {
        return 0.0;
    }
    let (x, y) = (x / s, y / s);
    match (x >= 0.0, y >= 0.0) {
        (true, true) => y,
        (false, true) => 1.0 - x,
        (false, false) => 2.0 - y,
        (true, false) => 3.0 + x,
    }
}

/// One wall leaving a corner: its index, its unit direction away from the corner and whether the corner is its start.
#[derive(Clone, Copy)]
struct Leaving {
    wall: usize,
    dir: P,
    start: bool,
}

/// The points of each side of each wall end: `[wall][end (0 start, 1 end)][side (0 the turned side, 1 the other)]`.
type Sides = Vec<[[Vec<GridPoint>; 2]; 2]>;

/// Each of `lines` (quanta, a wall's start and end) as its piece of the band `half` quanta either side of them,
/// joined to the others where they meet (see the [module](self) docs): one ring each, in order, as a list of points
/// (a wall of no length gives none).
pub fn joined(lines: &[(GridPoint, GridPoint)], half: i64) -> Vec<Vec<GridPoint>> {
    let h = half as f64;
    let mut at: BTreeMap<GridPoint, Vec<Leaving>> = BTreeMap::new();
    for (i, &(a, b)) in lines.iter().enumerate() {
        let Some(d) = unit([of(b)[0] - of(a)[0], of(b)[1] - of(a)[1]]) else { continue };
        at.entry(a).or_default().push(Leaving { wall: i, dir: d, start: true });
        at.entry(b).or_default().push(Leaving { wall: i, dir: [-d[0], -d[1]], start: false });
    }
    let mut sides: Sides = vec![Default::default(); lines.len()];
    // Which ends no other wall meets: squared off, so the ring leaves out the end's own point (review of #887: kept,
    // it cut a notch into the cap).
    let mut capped = vec![[false; 2]; lines.len()];
    for (&p, leaving) in &mut at {
        let c = of(p);
        leaving.sort_by(|x, y| turn(x.dir).total_cmp(&turn(y.dir)).then(x.wall.cmp(&y.wall)));
        let side = |l: &Leaving, s: f64| -> P {
            let n = turned(l.dir);
            [c[0] + n[0] * h * s, c[1] + n[1] * h * s]
        };
        if let [only] = leaving.as_slice() {
            // An end no wall meets: squared off `half` past it.
            let back = [-only.dir[0] * h, -only.dir[1] * h];
            let (t, o) = (side(only, 1.0), side(only, -1.0));
            let end = usize::from(!only.start);
            sides[only.wall][end] = [vec![grid([t[0] + back[0], t[1] + back[1]])], vec![grid([o[0] + back[0], o[1] + back[1]])]];
            if let Some(c) = capped.get_mut(only.wall).and_then(|c| c.get_mut(end)) {
                *c = true;
            }
            continue;
        }
        let n = leaving.len();
        for k in 0..n {
            let (Some(&this), Some(&next)) = (leaving.get(k), leaving.get((k + 1) % n)) else { continue };
            // The side of `this` turned towards `next`, and the side of `next` turned back towards `this`.
            let (from, to) = (side(&this, 1.0), side(&next, -1.0));
            let sin = cross(this.dir, next.dir);
            let mitre = if sin.abs() < 1e-9 {
                // In line (a wall carried on through the corner): the sides run on.
                (this.dir[0] * next.dir[0] + this.dir[1] * next.dir[1] < 0.0).then_some(from)
            } else {
                // `from + t·this.dir = to + u·next.dir`.
                let t = cross([to[0] - from[0], to[1] - from[1]], next.dir) / sin;
                let m = [from[0] + t * this.dir[0], from[1] + t * this.dir[1]];
                let (rx, ry) = (m[0] - c[0], m[1] - c[1]);
                let reach = (rx * rx + ry * ry).sqrt();
                (reach <= MITRE_LIMIT * h).then_some(m)
            };
            let (mine, theirs) = match mitre {
                Some(m) => (vec![grid(m)], vec![grid(m)]),
                // Bevelled: this piece takes the triangle between the two sides' points.
                None => (vec![grid(from), grid(to)], vec![grid(to)]),
            };
            sides[this.wall][usize::from(!this.start)][0] = mine;
            sides[next.wall][usize::from(!next.start)][1] = theirs;
        }
    }
    lines
        .iter()
        .zip(sides)
        .zip(capped)
        .map(|((&(a, b), [s, e]), [cap_a, cap_b])| {
            if a == b {
                return Vec::new();
            }
            // Round the piece: the start, its other side, the end's turned side (the same side of the wall, as the
            // end's directions run the other way), the end, the end's other side, the start's turned side.
            let [st, so] = s;
            let [et, eo] = e;
            // A squared-off end's own point lies inside its cap: it is left out.
            let mut ring = if cap_a { Vec::new() } else { vec![a] };
            ring.extend(so);
            ring.extend(et);
            if !cap_b {
                ring.push(b);
            }
            ring.extend(eo);
            ring.extend(st);
            ring.dedup();
            ring
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: i64, y: i64) -> GridPoint {
        GridPoint::new(x, y)
    }

    /// At an L's corner the two pieces share both mitre points: the outer one `half` out on each axis, the inner one
    /// `half` in, so the corner is square outside and in.
    #[test]
    fn an_ls_pieces_share_their_mitres_square_on_both_sides() {
        let pieces = joined(&[(p(0, 0), p(100, 0)), (p(0, 0), p(0, 100))], 10);
        for corner in [p(-10, -10), p(10, 10)] {
            assert!(pieces.iter().all(|r| r.contains(&corner)), "{corner:?} in both: {pieces:?}");
        }
    }

    /// Three walls at a T share the two mitres on the crossing wall's open side and the straight run on its other.
    #[test]
    fn a_ts_pieces_close_round_its_corner() {
        let pieces = joined(&[(p(-100, 0), p(0, 0)), (p(0, 0), p(100, 0)), (p(0, 0), p(0, 100))], 10);
        let (west, east, south) = (&pieces[0], &pieces[1], &pieces[2]);
        assert!(west.contains(&p(-10, 10)) && south.contains(&p(-10, 10)));
        assert!(east.contains(&p(10, 10)) && south.contains(&p(10, 10)));
        assert!(west.contains(&p(0, -10)) && east.contains(&p(0, -10)));
    }

    /// Whether `p` is inside the ring `r` (even-odd).
    fn inside(r: &[GridPoint], p: (f64, f64)) -> bool {
        let n = r.len();
        (0..n)
            .filter(|&i| {
                let (a, b) = (r[i], r[(i + 1) % n]);
                let (ay, by) = (a.y as f64, b.y as f64);
                (ay > p.1) != (by > p.1) && p.0 < a.x as f64 + (p.1 - ay) * (b.x - a.x) as f64 / (by - ay)
            })
            .count()
            % 2
            == 1
    }

    /// A free end is squared off with no notch (review of #887): a wall alone is a plain rectangle `half` past each
    /// end, its ends' own points left out, and the cap behind each end is covered right up to the line; at an end a
    /// wall meets, the corner's point stays.
    #[test]
    fn a_free_end_is_a_square_cap_with_no_notch() {
        let lone = &joined(&[(p(0, 0), p(100, 0))], 10)[0];
        assert_eq!(lone.len(), 4, "{lone:?}");
        assert!(!lone.contains(&p(0, 0)) && !lone.contains(&p(100, 0)), "{lone:?}");
        for at in [(-5.0, 0.0), (-9.0, 0.5), (105.0, 0.0), (109.0, -0.5)] {
            assert!(inside(lone, at), "{at:?} covered: {lone:?}");
        }
        let l = joined(&[(p(0, 0), p(100, 0)), (p(0, 0), p(0, 100))], 10);
        assert!(l.iter().all(|r| r.contains(&p(0, 0))), "the shared corner stays: {l:?}");
        assert!(l.iter().all(|r| !r.contains(&p(100, 0)) && !r.contains(&p(0, 100))), "{l:?}");
    }

    /// A very sharp join is bevelled, never reaching far past the corner.
    #[test]
    fn a_sharp_join_stays_near_its_corner() {
        let pieces = joined(&[(p(0, 0), p(1000, 0)), (p(0, 0), p(1000, 20))], 10);
        assert!(pieces.iter().flatten().all(|q| (-11..=1011).contains(&q.x) && (-41..=41).contains(&q.y)), "{pieces:?}");
    }
}
