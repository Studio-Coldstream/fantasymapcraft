//! A map's finishing touches, seen from above: a compass rose of eight points with its four letters, and the ornament of a
//! frame's corner, drawn for the lower left one and turned for the others.

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_geom::{BoolOp, MultiPolygon};

use super::{Figure, Line, Nib, Room, Tone, closed, curve, line, poly};
use crate::hand::{HandError, V, add, combine, lerp, mul, perp, sub, union_all, unit};
use crate::rng::Stream;

/// How far out the cardinal points, the ring and the letters' middles are, as shares of the rose's reach.
const POINT: f64 = 0.8;
const RING: [f64; 2] = [0.5, 0.68];
const LETTER: f64 = 0.9;
/// The tallest letter that fits past the points, as a share of the reach.
pub(super) const TALLEST: f64 = 0.19;

/// `turn` turns clockwise from north.
pub(super) fn heading(turn: f64) -> V {
    let (s, c) = canon_sin_cos(turn);
    [s, -c]
}

/// A circle of radius `r` about `c`.
fn circle(c: V, r: f64) -> Vec<V> {
    (0..=72).map(|k| add(c, mul(heading(f64::from(k) / 72.0), r))).collect()
}

/// The strokes of a letter: where each runs in a box one high (its width beside it, `y` up), and how heavy; then the serifs
/// a pen gives it.
pub(super) type Letter = (f64, &'static [(&'static [V], f64)], &'static [[V; 2]]);

pub(super) const N: Letter = (
    0.74,
    &[(&[[0.0, 0.0], [0.0, 1.0]], 0.62), (&[[0.0, 1.0], [0.74, 0.0]], 1.15), (&[[0.74, 0.0], [0.74, 1.0]], 0.62)],
    &[[[-0.13, 0.0], [0.14, 0.0]], [[-0.15, 1.0], [0.04, 1.0]], [[0.6, 1.0], [0.88, 1.0]]],
);
pub(super) const E: Letter = (
    0.6,
    &[(&[[0.06, 0.0], [0.06, 1.0]], 1.15), (&[[0.06, 1.0], [0.58, 1.0]], 0.62), (&[[0.06, 0.53], [0.44, 0.53]], 0.62), (&[[0.06, 0.0], [0.62, 0.0]], 0.62)],
    &[[[-0.1, 0.0], [0.08, 0.0]], [[-0.1, 1.0], [0.08, 1.0]], [[0.58, 1.02], [0.6, 0.82]], [[0.62, -0.02], [0.66, 0.2]], [[0.44, 0.43], [0.44, 0.63]]],
);
pub(super) const S: Letter = (
    0.6,
    &[(
        &[
            [0.56, 0.8],
            [0.5, 0.94],
            [0.32, 1.0],
            [0.13, 0.94],
            [0.05, 0.77],
            [0.14, 0.61],
            [0.32, 0.52],
            [0.5, 0.42],
            [0.58, 0.25],
            [0.48, 0.07],
            [0.28, 0.0],
            [0.1, 0.06],
            [0.02, 0.22],
        ],
        1.05,
    )],
    &[[[0.55, 1.0], [0.56, 0.76]], [[0.03, 0.0], [0.02, 0.25]]],
);
pub(super) const W: Letter = (
    1.0,
    &[(&[[0.0, 1.0], [0.27, 0.0]], 1.15), (&[[0.27, 0.0], [0.5, 0.9]], 0.62), (&[[0.5, 0.9], [0.75, 0.0]], 1.15), (&[[0.75, 0.0], [1.0, 1.0]], 0.62)],
    &[[[-0.13, 1.0], [0.13, 1.0]], [[0.86, 1.0], [1.12, 1.0]]],
);

/// `letter`, `tall` high, its middle at `c`.
pub(super) fn written((wide, strokes, serifs): Letter, c: V, tall: f64) -> Vec<Line> {
    let to = |q: V| [c[0] + (q[0] - wide / 2.0) * tall, c[1] - (q[1] - 0.5) * tall];
    let mut out: Vec<Line> = strokes.iter().map(|(path, weight)| line(path.iter().map(|&q| to(q)).collect(), *weight, Nib::Edge)).collect();
    out.extend(serifs.iter().map(|s| line(s.map(to).to_vec(), 0.55, Nib::Serif)));
    out
}

/// The rose about the middle of `r`'s base, `letter` high letters round it.
/// `turn` (0 to 3) takes its ring's marks and inner line by turns.
pub(super) fn rose(rng: &mut Stream, r: Room, size: [f64; 2], turn: u32) -> Result<Vec<Figure>, HandError> {
    let (c, reach) = ([r.mid(), r.base], r.wide() / 2.0);
    let at = |turn: f64, out: f64| add(c, mul(heading(turn), reach * out));
    let mut out = Vec::new();
    // The ring: a band between two lines, ticked, its quarters' ends marked, with a fine line inside it.
    let outer = rng.range(RING[0], RING[1]);
    let inner = outer * rng.range(0.84, 0.89);
    let band = combine(&poly(&circle(c, reach * outer)[..72])?, &poly(&circle(c, reach * inner)[..72])?, BoolOp::Difference)?;
    let mut lines = vec![line(circle(c, reach * outer), 0.85, Nib::Edge), line(circle(c, reach * inner), 0.5, Nib::Edge)];
    let mut boxes = Vec::new();
    let checked = turn.is_multiple_of(2);
    for k in 0..32 {
        let turn = f64::from(k) / 32.0;
        if checked {
            // Boxes in turn dark and light.
            if k % 2 == 0 {
                let arc = |out: f64| (0..=4).map(move |j| (turn + f64::from(j) / 128.0, out));
                let ring: Vec<V> = arc(outer).chain(arc(inner).rev()).map(|(t, out)| at(t, out)).collect();
                boxes.push(poly(&ring)?);
            }
        } else {
            let from = if k % 4 == 0 { inner } else { (inner + outer) / 2.0 };
            lines.push(line(vec![at(turn, from), at(turn, outer)], 0.45, Nib::Edge));
        }
    }
    if turn % 4 > 1 {
        lines.push(line(circle(c, reach * inner * rng.range(0.5, 0.6)), 0.4, Nib::Edge));
    }
    out.push(Figure { faces: vec![(Tone::Pale, band), (Tone::Black, union_all(boxes)?)], lines, ..Figure::default() });
    // Fine rays between the points.
    let rays = (0..8).map(|k| (2.0 * f64::from(k) + 1.0) / 16.0).map(|t| line(vec![at(t, 0.1), at(t, inner * 0.92)], 0.4, Nib::Stroke)).collect();
    out.push(Figure { lines: rays, ..Figure::default() });

    // The points: the lesser four behind, then the cardinal ones, each split along its axis, dark on its clockwise side.
    let (narrow, short) = (rng.range(0.09, 0.17), rng.range(0.6, 0.8));
    let mut half = |k: u32, long: f64, wide: f64| -> Result<Figure, HandError> {
        let turn = f64::from(k) / 8.0;
        let tip = at(turn + rng.range(-0.0015, 0.0015), long * if k == 0 { 1.0 } else { rng.range(0.96, 0.99) });
        let (a, b) = (at(turn - 0.0625, wide), at(turn + 0.0625, wide));
        let (light, dark) = (poly(&[c, a, tip])?, poly(&[c, tip, b])?);
        let lines = vec![line(vec![c, a, tip, b, c], 0.55, Nib::Edge), line(vec![c, tip], 0.4, Nib::Edge)];
        let body = union_all([light.clone(), dark.clone()])?;
        Ok(Figure { body: Some(body), faces: vec![(Tone::Pale, light), (Tone::Half, dark)], lines, pressed: Vec::new() })
    };
    for k in [1, 3, 5, 7] {
        out.push(half(k, POINT * short * 0.8, narrow * 0.9)?);
    }
    for k in [2, 4, 6, 0] {
        out.push(half(k, POINT, narrow * 1.25)?);
    }
    // A boss over their meeting.
    let boss = circle(c, reach * 0.045);
    out.push(Figure {
        body: Some(poly(&boss[..72])?),
        faces: vec![(Tone::Pale, poly(&boss[..72])?)],
        lines: vec![line(boss, 0.6, Nib::Edge)],
        ..Figure::default()
    });
    let tall = rng.range(size[0], size[1]);
    for (k, letter) in [N, E, S, W].into_iter().enumerate() {
        let tall = tall * if k == 0 { 1.12 } else { 1.0 };
        out.push(Figure { lines: written(letter, at(k as f64 / 4.0, LETTER), tall), ..Figure::default() });
    }
    Ok(out)
}

/// A leaf from `a` to `b`, `wide` across at its broadest, pale on one side of its rib and dark on the other.
fn leaf(a: V, b: V, wide: f64) -> Result<Figure, HandError> {
    let out = unit(sub(b, a)).unwrap_or([1.0, 0.0]);
    let side = |s: f64| -> Vec<V> {
        (0..=10).map(|k| f64::from(k) / 10.0).map(|t| add(lerp(a, b, t), mul(perp(out), s * wide * 3.4 * t * (1.0 - t) * (1.2 - 0.8 * t) / 2.0))).collect()
    };
    let half = |s: f64| -> Result<MultiPolygon, HandError> { poly(&side(s).into_iter().chain([a]).collect::<Vec<V>>()) };
    let ring: Vec<V> = side(1.0).into_iter().chain(side(-1.0).into_iter().rev()).collect();
    let (light, dark) = (half(-1.0)?, half(1.0)?);
    let body = union_all([light.clone(), dark.clone()])?;
    Ok(Figure {
        body: Some(body),
        faces: vec![(Tone::Pale, light), (Tone::Half, dark)],
        lines: vec![line(closed(&ring), 0.6, Nib::Edge), line(vec![a, b], 0.4, Nib::Edge)],
        pressed: Vec::new(),
    })
}

/// The ornament of the lower left corner of `r`: a line along both edges that curls in on itself at either end, a finer one
/// inside it, and `n` leaves spread from the corner. The same on both sides of the diagonal, so that it can be turned for
/// each corner.
pub(super) fn corner(rng: &mut Stream, r: Room, n: u32) -> Result<Vec<Figure>, HandError> {
    let long = r.wide().min(r.h);
    // `u` along one edge and `v` along the other, from the corner.
    let to = |u: f64, v: f64, swap: bool| if swap { [r.x0 + v * long, r.base - u * long] } else { [r.x0 + u * long, r.base - v * long] };
    let (arm, curl, turns) = (rng.range(0.68, 0.76), rng.range(0.11, 0.14), rng.range(1.35, 1.7));
    let (inset, fine) = (0.075, arm * rng.range(0.7, 0.86));
    let (out, back) = (rng.range(0.2, 0.26), rng.range(0.1, 0.14));
    // Along an edge from the corner, then round and in: a spiral from below its middle.
    let edge = |swap: bool| -> Vec<V> {
        let spiral = (0..=40).map(|k| f64::from(k) / 40.0).map(|t| {
            let (s, c) = canon_sin_cos(0.25 - turns * t);
            let radius = curl * (1.0 - 0.82 * t);
            to(arm + radius * c, curl - radius * s, swap)
        });
        [to(arm * 0.5, 0.0, swap)].into_iter().chain(spiral).collect()
    };
    // Both lines run from end to end round the corner, so that it is their heaviest part.
    let whole: Vec<V> = edge(true).into_iter().rev().chain([to(0.0, 0.0, false)]).chain(edge(false)).collect();
    let mut lines = vec![line(vec![to(fine, inset, true), to(inset, inset, false), to(fine, inset, false)], 0.55, Nib::Edge), line(whole, 1.3, Nib::Stroke)];
    let mut leaves = Vec::new();
    for swap in [false, true] {
        // A small leaf springs from the arm before it curls.
        let (a, b) = (to(arm * 0.62, 0.012, swap), to(arm * 0.62 + back, out, swap));
        leaves.push(leaf(a, b, long * 0.07)?);
        // And a short tendril back along the edge.
        lines.push(line(curve(to(arm * 0.6, 0.01, swap), to(arm * 0.44, out * 0.62, swap), if swap { -0.22 } else { 0.22 }, 8), 0.6, Nib::Stroke));
    }
    let mut out = vec![Figure { lines, ..Figure::default() }];
    out.extend(leaves);
    // The fan: its middle leaf the longest, along the diagonal.
    let heart = to(0.1, 0.1, false);
    let reach = rng.range(0.4, 0.48);
    let mut fan: Vec<(f64, f64)> =
        (0..n).map(|k| f64::from(k) / f64::from((n - 1).max(1)) - 0.5).map(|off| (0.125 + off * 0.19, reach * (1.0 - 0.95 * off.abs()))).collect();
    // From the outside in, so that the middle one lies on top.
    fan.sort_by(|a, b| (b.0 - 0.125).abs().total_cmp(&(a.0 - 0.125).abs()).then(a.0.total_cmp(&b.0)));
    for (turn, length) in fan {
        out.push(leaf(heart, add(heart, mul(heading(turn), length * long)), long * 0.1)?);
    }
    let boss = circle(heart, long * 0.045);
    out.push(Figure {
        body: Some(poly(&boss[..72])?),
        faces: vec![(Tone::Pale, poly(&boss[..72])?)],
        lines: vec![line(boss, 0.7, Nib::Edge)],
        ..Figure::default()
    });
    Ok(out)
}
