//! Stone and Timber's outdoors, seen from above (D338): trees by their crowns, bushes, groups of rocks and reeds, for a wood, a
//! bog and a pass round the rooms. Lengths are cells.
//!
//! - `tree.broadleaf`: a crown of leafy masses, the outer ones under the inner, each scalloped, light on the side of the light and
//!   dark on the other: round, narrow, spreading or lying to one side.
//! - `tree.conifer`: three whorls of boughs, one on another, each a star of pointed boughs with a lit and a shaded side, the tip in
//!   the middle.
//! - `tree.bare`: limbs drawn up by hand, no two alike and at uneven gaps (D344: no star), yet in balance about the trunk (D348),
//!   which fork thinner and thinner, and no leaves.
//! - `tree.bush`: a few low masses without a trunk.
//! - `terrain.rocks`: a few large stones leaning on one another, broken to flat faces, with small ones at their foot.
//! - `terrain.marsh`: a tuft of blades bending outwards, with a few heads of rushes.
//!
//! **Told apart by shape, not by green**: scallops, stars, forks, faces and blades; and by shade: what lies away from the light is dark,
//! whatever the two greens are, so a wood reads in print too. The **trunk** shows as a small dark spot where it stands, the one place
//! that blocks the way, also where crowns run together.
//!
//! **A shadow lies apart from its crown**, as the crown stands on a trunk: the crown's own outline moved away from the light, less the
//! crown. It is a part of its own, in Battle's `shadow`, first in the drawing, so a map can lay all of them beneath all crowns.
//!
//! **Few points.** A wood has hundreds of crowns, so nothing here is drawn with the pen: an outline is a band between two polygons,
//! thicker away from the light, and a scallop has four points: a crown has some hundreds, fewer than a barrel.

use fantasymapcraft_base::Seed;
use fantasymapcraft_geom::{BoolOp, MultiPolygon};
use fantasymapcraft_pack::{Mode, PartKind, Role, Symbol};
use serde::{Deserialize, Serialize};

use super::{CELL, Placed, Reach, away, centre, checked, counts, cut_by, finish, grid_points, share, start, stone, toward, within, wound};
use crate::Error;
use crate::generators::ink::{Ctx, read};
use crate::hand::{Hand, V, add, combine, dot, length, lerp, mul, perp, region, sub, union_all, unit};
use crate::rng::Stream;

pub const BROADLEAF: &str = "tree.broadleaf.above";
pub const CONIFER: &str = "tree.conifer.above";
pub const BARE: &str = "tree.bare.above";
pub const BUSH: &str = "tree.bush.above";
pub const ROCKS: &str = "terrain.rocks.above";
pub const REEDS: &str = "terrain.marsh.above";

/// How wide an outline is on the side of the light, and on the other, in cells.
const LINE: [f64; 2] = [0.028, 0.07];

/// What every tree and bush shares.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tree {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    /// How far each drawing reaches from its trunk: the seeds take them in turn, so that a slot has small ones and large.
    pub radius: Vec<f64>,
    /// How far from it a crown's shadow lies.
    pub shadow: f64,
    /// How large its trunk's spot is; 0 for none.
    pub trunk: f64,
}

checked!(
    Tree,
    |p| Reach { body: p.radius.iter().copied().fold(0.0, f64::max) * 1.12 + p.shadow, tall: 0.0 },
    [
        (!p.radius.is_empty() && p.radius.len() <= 8 && p.radius.iter().all(|&r| share(r, 0.2, 4.0)), "radius"),
        (share(p.shadow, 0.0, 1.0), "shadow"),
        (share(p.trunk, 0.0, 0.5), "trunk"),
    ]
);

impl Tree {
    /// The drawing `seed` is, of as many as there are sizes, and its reach in quanta.
    fn form(&self, seed: Seed) -> (usize, f64) {
        let n = self.radius.len().max(1);
        let form = usize::try_from(seed.0.wrapping_sub(1) % n as u64).unwrap_or(0);
        (form, self.radius.get(form).copied().unwrap_or(1.0) * CELL)
    }
}

/// One mass of a crown, higher than those before it: its outline, and what of it is dark.
struct Mass {
    outline: Vec<V>,
    base: Role,
    /// Shapes laid on it, cut to it, and lines, in ink.
    on: Vec<(Role, MultiPolygon)>,
    edges: MultiPolygon,
    /// How high it stands, 1 for as far as the drawing's shadow lies: a small stone's lies beside it.
    high: f64,
}

impl Mass {
    fn new(outline: Vec<V>, base: Role, on: Vec<(Role, MultiPolygon)>) -> Mass {
        Mass { outline, base, on, edges: MultiPolygon::empty(), high: 1.0 }
    }
}

fn shape(cx: Ctx, points: &[V]) -> Result<MultiPolygon, Error> {
    region(&[grid_points(cx, &wound(points.to_vec()))?]).map_err(|e| cx.hand(e))
}

/// The outline of `points` about `c` as a band on their inside: [`LINE`] wide, by how far each looks away from the light.
fn band(cx: Ctx, points: &[V], c: V, down: V) -> Result<MultiPolygon, Error> {
    let inner: Vec<V> = points
        .iter()
        .map(|&p| {
            let out = sub(p, c);
            let far = length(out).max(1.0);
            let wide = CELL * (LINE[0] + (LINE[1] - LINE[0]) * (0.5 + 0.5 * dot(out, down) / far));
            add(c, mul(out, ((far - wide) / far).max(0.05)))
        })
        .collect();
    cut_by(cx, shape(cx, points)?, &shape(cx, &inner)?)
}

/// A leafy outline round `c`: `n` scallops on the shape that `reach` gives for each direction (in turns).
fn scallops(rng: &mut Stream, c: V, n: usize, depth: f64, reach: impl Fn(f64) -> f64) -> Vec<V> {
    let lean = rng.unit();
    let notches: Vec<f64> = (0..n).map(|k| lean + (k as f64 + rng.range(-0.22, 0.22)) / n as f64).collect();
    let mut out = Vec::with_capacity(4 * n);
    for (k, &from) in notches.iter().enumerate() {
        let to = notches.get(k + 1).copied().unwrap_or(notches[0] + 1.0);
        let swell = rng.range(0.96, 1.05);
        out.push(add(c, mul(toward(from), reach(from) * (1.0 - depth))));
        for (t, high) in [(0.2, 0.93), (0.5, 1.0), (0.8, 0.93)] {
            let turn = from + (to - from) * t;
            out.push(add(c, mul(toward(turn), reach(turn) * high * swell)));
        }
    }
    out
}

/// A mass of leaves of radius `r` at `c`, scalloped, its side away from the light in shade; `dark` for one that lies in the crown's own.
fn mass(cx: Ctx, rng: &mut Stream, c: V, r: f64, n: usize, (down, dark): (V, bool)) -> Result<Mass, Error> {
    let outline = scallops(rng, c, n, 0.2, |_| r);
    let whole = shape(cx, &outline)?;
    // What the light falls on: the same mass, smaller and nearer to it.
    let lit: Vec<V> = {
        let (at, r) = (sub(c, mul(down, r * if dark { 0.34 } else { 0.2 })), r * if dark { 0.62 } else { 0.86 });
        scallops(rng, at, n.max(4) - 1, 0.16, |_| r)
    };
    let mut lit = combine(&whole, &shape(cx, &lit)?, BoolOp::Intersection).map_err(|e| cx.hand(e))?;
    // A few leaves on it, in the darker green.
    if r > 0.4 * CELL {
        let first = rng.unit();
        for k in 0..3 {
            let at = add(sub(c, mul(down, 0.22 * r)), mul(toward(first + (f64::from(k) + rng.range(-0.15, 0.15)) / 3.0), r * rng.range(0.3, 0.46)));
            let along = toward(rng.range(0.55, 0.95));
            let (tip, side) = (mul(along, 0.13 * r), mul(perp(along), 0.05 * r));
            lit = cut_by(cx, lit, &shape(cx, &[sub(at, tip), add(at, side), add(at, tip), sub(at, side)])?)?;
        }
    }
    Ok(Mass::new(outline, Role::ForestShade, vec![(Role::Forest, lit)]))
}

/// The masses, lowest first, as one drawing in `slot` and `placed`'s box with their shadow, `by` away.
fn heaped(cx: Ctx, (slot, placed, down): (&str, &Placed, V), masses: Vec<(Mass, V)>, tops: Vec<(Role, MultiPolygon)>, by: V) -> Result<Symbol, Error> {
    let hand = |e| cx.hand(e);
    let bodies: Vec<MultiPolygon> = masses.iter().map(|(m, _)| shape(cx, &m.outline)).collect::<Result<_, _>>()?;
    let mut above = MultiPolygon::empty();
    let mut fills: Vec<(Role, MultiPolygon)> = Vec::new();
    let mut lines = Vec::new();
    for ((m, c), body) in masses.iter().zip(&bodies).rev() {
        let seen = cut_by(cx, body.clone(), &above)?;
        for (role, on) in &m.on {
            fills.push((*role, combine(on, &seen, BoolOp::Intersection).map_err(hand)?));
        }
        fills.push((m.base, seen.clone()));
        lines.push(cut_by(cx, band(cx, &m.outline, *c, down)?, &above)?);
        if !m.edges.is_empty() {
            lines.push(combine(&m.edges, &seen, BoolOp::Intersection).map_err(hand)?);
        }
        above = if above.is_empty() { body.clone() } else { combine(&above, body, BoolOp::Union).map_err(hand)? };
    }
    let cast = masses.iter().zip(&bodies).map(|((m, _), body)| moved(cx, body, mul(by, m.high))).collect::<Result<Vec<_>, _>>()?;
    let cast = union_all(cast).map_err(hand)?;
    let mut parts = vec![(Role::Shadow, PartKind::Shade, cut_by(cx, cast, &above)?)];
    let fill = PartKind::Fill;
    for (role, kind) in [(Role::ForestShade, fill), (Role::Forest, fill), (Role::Stone, fill), (Role::Shadow, PartKind::Accent)] {
        parts.push((role, kind, union_all(fills.iter().filter(|(r, _)| *r == role).map(|(_, m)| m.clone())).map_err(hand)?));
    }
    parts.push((Role::Ink, PartKind::Ink, union_all(lines).map_err(hand)?));
    parts.extend(tops.into_iter().map(|(role, m)| (role, if role == Role::Ink { PartKind::Ink } else { PartKind::Accent }, m)));
    finish(cx, slot, placed, Mode::Battle, parts)
}

/// `r` moved by `by`.
fn moved(cx: Ctx, r: &MultiPolygon, by: V) -> Result<MultiPolygon, Error> {
    let by = crate::hand::pt(by).map_err(|e| cx.hand(e))?;
    r.clone().moved(by, &fantasymapcraft_base::Limits::default()).map_err(|e| cx.geom(e))
}

/// The spot where the trunk stands, dark, a little uneven.
fn trunk(cx: Ctx, rng: &mut Stream, c: V, r: f64) -> Result<Vec<(Role, MultiPolygon)>, Error> {
    if r <= 0.0 {
        return Ok(Vec::new());
    }
    let (rim, heart) = (stone(rng, c, r * CELL, 9, 0.12), stone(rng, c, 0.5 * r * CELL, 7, 0.1));
    Ok(vec![(Role::Ink, shape(cx, &rim)?), (Role::Wood, shape(cx, &heart)?)])
}

pub(super) fn draw_broadleaf(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Tree>(BROADLEAF, params)?;
    let (cx, mut rng) = start(BROADLEAF, seed);
    let down = away(cx, &p.hand)?;
    let (c, (form, r)) = (centre(&p.placed), p.form(seed));
    // Round; long; a ring of masses round an open middle; lying to one side.
    let (stretch, outer, lean) = [(1.0, 8, 0.0), (0.78, 7, 0.0), (0.94, 10, 0.0), (0.88, 8, 0.22)][form % 4];
    let turn = rng.unit();
    let (along, across) = (toward(turn), perp(toward(turn)));
    let place = |a: f64, b: f64| add(c, add(mul(along, a * r), mul(across, b * r * stretch)));
    let mut masses = Vec::new();
    // Beneath them all, so that no ground shows between two.
    let under = scallops(&mut rng, c, 9, 0.1, |_| 0.72 * r * stretch);
    masses.push((Mass::new(under, Role::ForestShade, Vec::new()), c));
    let add_ring = |rng: &mut Stream, masses: &mut Vec<(Mass, V)>, n: usize, at: f64, size: f64| -> Result<(), Error> {
        let first = rng.unit();
        let mut ring: Vec<(V, f64)> = (0..n)
            .map(|k| {
                let u = toward(first + (k as f64 + rng.range(-0.16, 0.16)) / n as f64);
                let far = at * rng.range(0.92, 1.06);
                (place(u[0] * far + lean, u[1] * far), size * rng.range(0.86, 1.14) * r)
            })
            .collect();
        // Those nearer the light over those behind them.
        ring.sort_by(|a, b| dot(sub(b.0, c), down).total_cmp(&dot(sub(a.0, c), down)));
        for (at, size) in ring {
            let shaded = dot(sub(at, c), down) > 0.3 * r;
            masses.push((mass(cx, rng, at, size, 6, (down, shaded))?, at));
        }
        Ok(())
    };
    add_ring(&mut rng, &mut masses, outer, 0.68, if outer > 8 { 0.29 } else { 0.34 })?;
    add_ring(&mut rng, &mut masses, if form % 4 == 1 { 3 } else { 4 }, 0.34, 0.3)?;
    let tops = trunk(cx, &mut rng, c, p.trunk)?;
    heaped(cx, (&p.slot, &p.placed, down), masses, tops, mul(down, p.shadow * CELL))
}

pub(super) fn draw_bush(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Tree>(BUSH, params)?;
    let (cx, mut rng) = start(BUSH, seed);
    let down = away(cx, &p.hand)?;
    let (c, (form, r)) = (centre(&p.placed), p.form(seed));
    // One; two side by side; three round.
    let n = [1, 2, 3][form % 3];
    let turn = rng.unit();
    let mut masses = Vec::new();
    for k in 0..n {
        let u = toward(turn + k as f64 / n as f64);
        let (at, size) = if n == 1 { (c, 0.92 * r) } else { (add(c, mul(u, 0.45 * r)), r * rng.range(0.5, 0.62)) };
        masses.push((mass(cx, &mut rng, at, size, 9, (down, dot(u, down) > 0.5 && n > 1))?, at));
    }
    let top = add(c, mul(down, -0.1 * r));
    masses.push((mass(cx, &mut rng, top, 0.46 * r, 7, (down, false))?, top));
    heaped(cx, (&p.slot, &p.placed, down), masses, Vec::new(), mul(down, p.shadow * CELL))
}

pub(super) fn draw_conifer(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Tree>(CONIFER, params)?;
    let (cx, mut rng) = start(CONIFER, seed);
    let down = away(cx, &p.hand)?;
    let (c, (form, r)) = (centre(&p.placed), p.form(seed));
    // How many boughs, how deep the gaps between them, and how many whorls.
    let (boughs, gap, whorls) = [(11, 0.56, 4), (8, 0.42, 3), (13, 0.68, 4)][form % 3];
    let lean = rng.unit();
    let mut masses = Vec::new();
    for w in 0..whorls {
        let size = r * (1.0 - w as f64 / whorls as f64 * 0.86);
        let n = boughs - w;
        let (mut outline, mut lit) = (Vec::new(), Vec::new());
        let step = 1.0 / n as f64;
        for k in 0..n {
            let turn = lean + (k as f64 + 0.5 * (w % 2) as f64 + rng.range(-0.1, 0.1)) * step;
            let far = size * rng.range(0.88, 1.06);
            let at = |t: f64, out: f64| add(c, mul(toward(turn + t * step), out));
            // A notch, a barb on either side, the tip between them.
            let (left, tip, right) = (at(-0.24, 0.78 * far), at(0.0, far), at(0.24, 0.78 * far));
            outline.extend([at(-0.5, gap * size), left, tip, right]);
            // The half of the bough that looks to the light, or all but a rim of one that points to it.
            let u = toward(turn);
            let facing = -dot(perp(u), down);
            let (edge, notch) = if facing > 0.0 { (right, at(0.5, gap * size)) } else { (left, at(-0.5, gap * size)) };
            if dot(u, down) < 0.75 {
                let root = at(0.0, 0.2 * size);
                lit.push(shape(cx, &[root, lerp(root, notch, 0.92), lerp(tip, edge, 0.85), lerp(root, tip, 0.94)])?);
            }
            if dot(u, down) < -0.8 {
                let root = at(0.0, 0.2 * size);
                lit.push(shape(cx, &[root, lerp(root, left, 0.9), lerp(root, tip, 0.94), lerp(root, right, 0.9)])?);
            }
        }
        let on = vec![(Role::Forest, union_all(lit).map_err(|e| cx.hand(e))?)];
        masses.push((Mass::new(outline, Role::ForestShade, on), c));
    }
    let tops = trunk(cx, &mut rng, c, p.trunk)?;
    heaped(cx, (&p.slot, &p.placed, down), masses, tops, mul(down, p.shadow * CELL))
}

/// A bough from `a` to `b`, `wide` quanta at each end.
fn bough(a: V, b: V, wide: [f64; 2]) -> Vec<V> {
    let side = perp(unit(sub(b, a)).unwrap_or([1.0, 0.0]));
    vec![add(a, mul(side, wide[0] / 2.0)), add(b, mul(side, wide[1] / 2.0)), sub(b, mul(side, wide[1] / 2.0)), sub(a, mul(side, wide[0] / 2.0))]
}

/// A limb of a bare tree. Lengths are shares of the drawing's radius, turns whole turns, widths cells.
struct Limb {
    /// Which way it leaves the trunk, and how far beside the trunk's middle.
    turn: f64,
    beside: f64,
    long: f64,
    wide: f64,
    /// How far it turns on its way.
    bend: f64,
    /// Where along it a bough leaves, on which side, and how long that is for the limb's own length.
    forks: &'static [(f64, f64, f64)],
}

const fn limb(turn: f64, beside: f64, long: f64, wide: f64, bend: f64, forks: &'static [(f64, f64, f64)]) -> Limb {
    Limb { turn, beside, long, wide, bend, forks }
}

/// A bare tree: its limbs, no two alike and at uneven gaps, and which stream its twigs and small bends come from, as how far on from the
/// seed's own. The stream belongs to the drawing: another one is another tree than the one that was chosen.
struct Bare {
    twigs: u64,
    limbs: &'static [Limb],
}

const BARES: [Bare; 2] = [
    // Long limbs and short ones all about the trunk, as much wood on one side as on the other (D349).
    Bare {
        twigs: 22,
        limbs: &[
            limb(0.199, -0.01, 0.6, 0.13, -0.04, &[(0.31, 1.0, 0.57)]),
            limb(0.313, -0.04, 0.88, 0.2, -0.07, &[(0.29, -1.0, 0.58), (0.65, 1.0, 0.42)]),
            limb(0.444, -0.06, 0.96, 0.17, -0.07, &[(0.34, 1.0, 0.6), (0.68, -1.0, 0.44)]),
            limb(0.671, 0.0, 0.8, 0.2, -0.06, &[(0.38, 1.0, 0.52), (0.65, -1.0, 0.44)]),
            limb(0.761, -0.05, 0.46, 0.09, -0.08, &[]),
            limb(0.868, 0.01, 1.0, 0.23, 0.06, &[(0.42, -1.0, 0.51), (0.69, 1.0, 0.41)]),
            limb(0.005, 0.05, 0.72, 0.15, 0.04, &[(0.42, -1.0, 0.57)]),
        ],
    },
    // Two heavy limbs that part early, thin wood on the far side (D348).
    Bare {
        twigs: 0,
        limbs: &[
            limb(0.92, 0.04, 1.02, 0.28, -0.06, &[(0.2, 1.0, 0.74), (0.62, -1.0, 0.42)]),
            limb(0.21, -0.06, 0.95, 0.24, 0.05, &[(0.4, -1.0, 0.56), (0.66, 1.0, 0.44)]),
            limb(0.43, 0.06, 0.6, 0.12, -0.05, &[(0.46, 1.0, 0.56)]),
            limb(0.6, -0.03, 0.9, 0.17, 0.09, &[(0.48, -1.0, 0.52)]),
            limb(0.74, 0.05, 0.56, 0.12, -0.02, &[(0.42, 1.0, 0.58)]),
            limb(0.33, 0.0, 0.4, 0.08, -0.04, &[]),
        ],
    },
];

/// One piece of a bare tree's wood: the points it runs through, and how wide it is at its root and its tip, in quanta.
type Wood = (Vec<V>, [f64; 2]);

/// Grows a bough from `from`, `long` quanta, `wide` at its root, and the lesser wood on it: at `forks`, and by itself where those are none.
fn grow_bough(rng: &mut Stream, out: &mut Vec<Wood>, from: V, [turn, bend]: [f64; 2], [long, wide]: [f64; 2], forks: Option<&[(f64, f64, f64)]>, order: u32) {
    let pieces = [5, 3, 2][(order as usize).min(2)];
    let tip = (0.22 * wide).clamp(0.028 * CELL, 0.05 * CELL);
    let (mut at, mut way, mut points, mut ways) = (from, turn, vec![from], vec![turn]);
    for _ in 0..pieces {
        way += bend / pieces as f64 + rng.range(-0.016, 0.016);
        at = add(at, mul(toward(way), long / pieces as f64));
        points.push(at);
        ways.push(way);
    }
    let own: Vec<(f64, f64, f64)> = match forks {
        Some(forks) => forks.to_vec(),
        None if order == 1 && long > 0.42 * CELL => {
            let side = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
            let first = rng.range(0.34, 0.5);
            vec![(first, side, rng.range(0.5, 0.66))]
        }
        None => Vec::new(),
    };
    // A limb ends in a fork, too.
    let last = (order == 0 && long > 1.1 * CELL).then(|| (rng.range(0.74, 0.8), if rng.unit() < 0.5 { -1.0 } else { 1.0 }, rng.range(0.27, 0.34)));
    for (t, side, share) in own.into_iter().chain(last) {
        let place = t * pieces as f64;
        let k = (place as usize).min(pieces - 1);
        let (Some(&a), Some(&b), Some(&way)) = (points.get(k), points.get(k + 1), ways.get(k + 1)) else { continue };
        let here = wide + (tip - wide) * t;
        let off = side * if order == 0 { rng.range(0.1, 0.15) } else { rng.range(0.08, 0.125) };
        let thick = (here * rng.range(0.6, 0.78)).max(0.032 * CELL);
        // It bends back a little to where the limb goes.
        let size = [long * share * rng.range(0.9, 1.1), thick];
        grow_bough(rng, out, lerp(a, b, place - k as f64), [way + off, -0.15 * off], size, None, order + 1);
    }
    out.push((points, [wide, tip]));
}

/// The outline of `wood`, `by` quanta wider and as much longer at its tip.
fn stem((points, [root, tip]): &Wood, by: f64) -> Vec<V> {
    let last = points.len().saturating_sub(1).max(1) as f64;
    let mut sides: [Vec<V>; 2] = [Vec::new(), Vec::new()];
    for (k, &p) in points.iter().enumerate() {
        let (before, after) = (points.get(k.saturating_sub(1)).copied().unwrap_or(p), points.get(k + 1).copied().unwrap_or(p));
        let along = unit(sub(after, before)).unwrap_or([1.0, 0.0]);
        let half = (root + (tip - root) * k as f64 / last + by) / 2.0;
        let p = if k as f64 == last { add(p, mul(along, by / 2.0)) } else { p };
        sides[0].push(add(p, mul(perp(along), half)));
        sides[1].push(sub(p, mul(perp(along), half)));
    }
    let [mut out, mut back] = sides;
    back.reverse();
    out.extend(back);
    out
}

pub(super) fn draw_bare(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Tree>(BARE, params)?;
    let (form, r) = p.form(seed);
    let bare = &BARES[form % BARES.len()];
    let (cx, mut rng) = (Ctx { id: BARE, seed }, Stream::new(BARE, Seed(seed.0.wrapping_add(bare.twigs))));
    let down = away(cx, &p.hand)?;
    let c = centre(&p.placed);
    let mut wood: Vec<Wood> = Vec::new();
    for l in bare.limbs {
        let turn = l.turn + rng.range(-0.012, 0.012);
        let from = add(c, mul(perp(toward(turn)), l.beside * CELL));
        grow_bough(&mut rng, &mut wood, from, [turn, l.bend], [l.long * r, l.wide * CELL], Some(l.forks), 0);
    }
    // The trunk itself, wider than any limb, so that they do not all leave one point.
    let foot = stone(&mut rng, c, 0.2 * CELL, 10, 0.16);
    let grown = |by: f64| -> Result<MultiPolygon, Error> {
        let mut all = wood.iter().map(|w| shape(cx, &stem(w, by * CELL))).collect::<Result<Vec<_>, _>>()?;
        let wider: Vec<V> = foot.iter().map(|&q| add(q, mul(unit(sub(q, c)).unwrap_or([0.0, 0.0]), by * CELL / 2.0))).collect();
        all.push(shape(cx, &wider)?);
        union_all(all).map_err(|e| cx.hand(e))
    };
    let (wood, all) = (grown(0.0)?, grown(0.07)?);
    let cast = cut_by(cx, moved(cx, &all, mul(down, p.shadow * CELL))?, &all)?;
    let mut parts = vec![(Role::Shadow, PartKind::Shade, cast), (Role::Ink, PartKind::Ink, all), (Role::Wood, PartKind::Fill, wood)];
    parts.extend(trunk(cx, &mut rng, c, p.trunk)?.into_iter().map(|(role, m)| (role, PartKind::Accent, m)));
    finish(cx, &p.slot, &p.placed, Mode::Battle, parts)
}

/// `terrain.rocks.above`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rocks {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    /// How many large stones, their radius, and how far from the middle they lie.
    pub stones: [u32; 2],
    pub radius: [f64; 2],
    pub spread: [f64; 2],
    /// How many small ones lie at their foot.
    pub lesser: [u32; 2],
    pub jag: f64,
    pub shadow: f64,
}

checked!(
    Rocks,
    |p| Reach { body: p.spread[1] + p.radius[1] * (1.0 + p.jag) + 0.1 + p.shadow, tall: 0.0 },
    [
        (counts(p.stones, 2, 7), "stones"),
        (within(p.radius, 0.2, 1.5), "radius"),
        (within(p.spread, 0.1, 2.0), "spread"),
        (counts(p.lesser, 0, 8), "lesser"),
        (share(p.jag, 0.0, 0.4), "jag"),
        (share(p.shadow, 0.0, 0.5), "shadow"),
    ]
);

pub(super) fn draw_rocks(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Rocks>(ROCKS, params)?;
    let (cx, mut rng) = start(ROCKS, seed);
    let down = away(cx, &p.hand)?;
    let c = centre(&p.placed);
    let n = super::pick(&mut rng, p.stones) as usize;
    let first = rng.unit();
    let mut masses = Vec::new();
    for _ in 0..super::pick(&mut rng, p.lesser) {
        let at = add(c, mul(toward(rng.unit()), (p.spread[1] + 0.35 * p.radius[1]) * CELL * rng.range(0.85, 1.0)));
        let r = p.radius[0] * rng.range(0.3, 0.45) * CELL;
        masses.push((Mass { high: 0.35, ..rock(cx, &mut rng, at, r, 5, (down, 0.2))? }, at));
    }
    let mut large: Vec<(V, f64)> = (0..n)
        .map(|k| {
            let far = if k == 0 { 0.15 * p.spread[0] } else { rng.range(p.spread[0], p.spread[1]) } * CELL;
            // The largest in the middle.
            let r = if k == 0 { p.radius[1] } else { rng.range(p.radius[0], 0.5 * (p.radius[0] + p.radius[1])) } * CELL;
            (add(c, mul(toward(first + k as f64 / (n.max(2) - 1) as f64), far)), r)
        })
        .collect();
    large.sort_by(|a, b| a.1.total_cmp(&b.1));
    for (at, r) in large {
        let corners = 7 + (rng.next_u64() % 3) as usize;
        masses.push((rock(cx, &mut rng, at, r, corners, (down, p.jag))?, at));
    }
    heaped(cx, (&p.slot, &p.placed, down), masses, Vec::new(), mul(down, p.shadow * CELL))
}

/// A stone broken to flat faces that meet in a ridge: those that look away from the light in shade, with a few strokes on the darkest.
fn rock(cx: Ctx, rng: &mut Stream, at: V, r: f64, corners: usize, (down, jag): (V, f64)) -> Result<Mass, Error> {
    let outline = stone(rng, at, r, corners, jag);
    let peak = add(at, add(mul(down, -r * rng.range(0.1, 0.28)), mul(perp(down), r * rng.range(-0.15, 0.15))));
    let hand = |e| cx.hand(e);
    // Where the faces meet: every second corner or so.
    let ridges: Vec<usize> = (0..corners).filter(|k| k % 2 == 0 && k + 1 < corners).collect();
    let (mut shade, mut edges) = (Vec::new(), Vec::new());
    for (i, &from) in ridges.iter().enumerate() {
        let to = ridges.get(i + 1).copied().unwrap_or(corners);
        let mut face = vec![peak];
        face.extend((from..=to).map(|k| outline[k % corners]));
        edges.push(shape(cx, &bough(peak, outline[from], [0.035 * CELL, 0.02 * CELL]))?);
        let looks = unit(sub(crate::generators::prop::middle(&face[1..]), peak)).map_or(0.0, |u| dot(u, down));
        if looks > 0.1 {
            shade.push(shape(cx, &face)?);
        }
        if looks > 0.55 {
            let (a, b) = (face[1], face[face.len() - 1]);
            for k in 1..5 {
                let foot = lerp(a, b, (f64::from(k) + rng.range(-0.2, 0.2)) / 5.0);
                edges.push(shape(cx, &bough(lerp(foot, peak, 0.03), lerp(foot, peak, rng.range(0.3, 0.6)), [0.03 * CELL, 0.012 * CELL]))?);
            }
        }
    }
    let on = vec![(Role::Shadow, union_all(shade).map_err(hand)?)];
    Ok(Mass { edges: union_all(edges).map_err(hand)?, ..Mass::new(outline, Role::Stone, on) })
}

/// `terrain.marsh.above`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reeds {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    /// How many blades, how long, and how many of them carry a head.
    pub blades: [u32; 2],
    pub long: [f64; 2],
    pub heads: [u32; 2],
    /// How far from the middle they come out of the ground.
    pub foot: f64,
    pub shadow: f64,
}

checked!(
    Reeds,
    |p| Reach { body: p.foot + p.long[1] * 1.15 + p.shadow, tall: 0.0 },
    [
        (counts(p.blades, 4, 40), "blades"),
        (within(p.long, 0.1, 1.5), "long"),
        (counts(p.heads, 0, 12), "heads"),
        (share(p.foot, 0.0, 0.8), "foot"),
        (share(p.shadow, 0.0, 0.5), "shadow"),
    ]
);

pub(super) fn draw_reeds(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Reeds>(REEDS, params)?;
    let (cx, mut rng) = start(REEDS, seed);
    let down = away(cx, &p.hand)?;
    let c = centre(&p.placed);
    let (n, heads) = (super::pick(&mut rng, p.blades), super::pick(&mut rng, p.heads));
    let (first, lean) = (rng.unit(), mul(toward(rng.unit()), 0.1 * CELL));
    // Out of the ground in three places.
    let roots: Vec<V> = (0..3).map(|k| add(c, mul(toward(first + f64::from(k) / 3.0), p.foot * CELL * rng.range(0.6, 1.0)))).collect();
    let mut stalk = |k: u32, long: f64, wide: f64| {
        let turn = first + f64::from(k) * 0.381_966 + rng.range(-0.04, 0.04);
        let from = add(roots[k as usize % 3], mul(toward(turn), 0.03 * CELL));
        let far = long * rng.range(p.long[0], p.long[1]) * CELL;
        // It bends over, the way the tuft leans.
        let (half, bend) = (add(from, mul(toward(turn), 0.55 * far)), turn + rng.range(-0.07, 0.07));
        ([from, half, add(add(half, mul(toward(bend), 0.45 * far)), lean)], wide * rng.range(0.85, 1.15) * CELL)
    };
    let mut blades: Vec<([V; 3], f64)> = (0..n).map(|k| stalk(k, 1.0, 0.075)).collect();
    let rushes: Vec<([V; 3], f64)> = (0..heads).map(|k| stalk(k * 2 + 1, 1.02, 0.03)).collect();
    blades.sort_by(|a, b| dot(sub(b.0[2], c), down).total_cmp(&dot(sub(a.0[2], c), down)));
    // A blade: pointed, widest past its foot.
    let blade = |[a, m, b]: [V; 3], wide: f64, by: f64| -> Vec<V> {
        let side = perp(unit(sub(b, a)).unwrap_or([1.0, 0.0]));
        let ahead = mul(unit(sub(b, m)).unwrap_or([0.0, 0.0]), 1.6 * by);
        let half = [0.35 * wide + by, 0.5 * wide + by];
        vec![add(a, mul(side, half[0])), add(m, mul(side, half[1])), add(b, ahead), sub(m, mul(side, half[1])), sub(a, mul(side, half[0]))]
    };
    let line = 0.028 * CELL;
    let (mut light, mut dark, mut ink) = (MultiPolygon::empty(), MultiPolygon::empty(), MultiPolygon::empty());
    let hand = |e| cx.hand(e);
    let join = |a: &MultiPolygon, b: &MultiPolygon| if a.is_empty() { Ok(b.clone()) } else { combine(a, b, BoolOp::Union).map_err(hand) };
    for &(at, wide) in &blades {
        let (thin, thick) = (shape(cx, &blade(at, wide, 0.0))?, shape(cx, &blade(at, wide, line))?);
        // Each over those before it.
        (light, dark, ink) = (cut_by(cx, light, &thick)?, cut_by(cx, dark, &thick)?, join(&ink, &thick)?);
        if dot(sub(at[2], at[0]), down) > 0.0 { dark = join(&dark, &thin)? } else { light = join(&light, &thin)? }
    }
    let mut brown = MultiPolygon::empty();
    for &(at, wide) in &rushes {
        let way = unit(sub(at[2], at[1])).unwrap_or([1.0, 0.0]);
        // A thin stalk in ink, and a long round head on its end.
        let stem = shape(cx, &blade(at, wide, 0.0))?;
        let head = |by: f64| {
            super::ellipse(at[2], 0.125 * CELL + by, 0.05 * CELL + by, 0.0, 10)
                .iter()
                .map(|q| {
                    let q = sub(*q, at[2]);
                    add(at[2], add(mul(way, q[0]), mul(perp(way), q[1])))
                })
                .collect::<Vec<V>>()
        };
        let (thin, thick) = (shape(cx, &head(0.0))?, shape(cx, &head(line))?);
        for over in [&stem, &thick] {
            (light, dark, brown, ink) = (cut_by(cx, light, over)?, cut_by(cx, dark, over)?, cut_by(cx, brown, over)?, join(&ink, over)?);
        }
        brown = join(&brown, &thin)?;
    }
    let cast = cut_by(cx, moved(cx, &ink, mul(down, p.shadow * CELL))?, &ink)?;
    let parts = vec![
        (Role::Shadow, PartKind::Shade, cast),
        (Role::Ink, PartKind::Ink, ink),
        (Role::ForestShade, PartKind::Fill, dark),
        (Role::Forest, PartKind::Fill, light),
        (Role::Wood, PartKind::Fill, brown),
    ];
    finish(cx, &p.slot, &p.placed, Mode::Battle, parts)
}
