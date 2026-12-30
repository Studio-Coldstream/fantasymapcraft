//! A tall pine: a bare trunk that parts high up into a few boughs, and over them a flat crown of broad low clumps. Four shapes by
//! turns: a wide umbrella, one of clumps in storeys, a very tall one with a small crown, and one bent by the wind.

use fantasymapcraft_base::canon::canon_sin_cos;

use super::{Figure, Nib, Room, Tone, broken, curve, line, poly};
use crate::hand::{HandError, V, combine, lerp, pt, union_all, v};
use crate::rng::Stream;
use fantasymapcraft_geom::BoolOp;

/// How many shapes there are.
pub(super) const SHAPES: u32 = 4;

/// A shape: its trunk from its foot to where it parts, and its clumps, those behind first: the middle of each, half its breadth
/// and half its height. Across in half breadths of the room from its middle, up in shares of its height.
struct Form {
    trunk: [V; 4],
    clumps: &'static [[f64; 4]],
    /// Stubs of lost boughs: where on the trunk, to which side.
    stubs: &'static [V],
}

const FORMS: [Form; SHAPES as usize] = [
    Form {
        trunk: [[-0.02, 0.0], [0.03, 0.26], [-0.02, 0.5], [0.02, 0.7]],
        clumps: &[[-0.6, 0.79, 0.36, 0.058], [0.6, 0.8, 0.36, 0.06], [-0.24, 0.89, 0.44, 0.072], [0.3, 0.895, 0.42, 0.07], [0.02, 0.83, 0.46, 0.066]],
        stubs: &[[0.46, 1.0]],
    },
    Form {
        trunk: [[0.1, 0.0], [0.02, 0.22], [0.1, 0.5], [0.0, 0.78]],
        clumps: &[[0.5, 0.71, 0.4, 0.052], [-0.5, 0.77, 0.42, 0.058], [0.36, 0.845, 0.44, 0.058], [-0.08, 0.915, 0.46, 0.062]],
        stubs: &[[0.36, -1.0], [0.52, 1.0]],
    },
    Form {
        trunk: [[0.0, 0.0], [-0.05, 0.3], [0.03, 0.58], [0.0, 0.8]],
        clumps: &[[-0.42, 0.85, 0.36, 0.05], [0.42, 0.835, 0.38, 0.05], [0.04, 0.92, 0.5, 0.062]],
        stubs: &[[0.5, -1.0], [0.6, 1.0], [0.68, -1.0]],
    },
    Form {
        trunk: [[-0.16, 0.0], [-0.24, 0.26], [-0.18, 0.5], [0.06, 0.7]],
        clumps: &[[-0.32, 0.78, 0.32, 0.048], [0.6, 0.76, 0.36, 0.05], [0.04, 0.84, 0.46, 0.062], [0.36, 0.905, 0.48, 0.056]],
        stubs: &[[0.44, 1.0]],
    },
];

pub(super) fn pine(rng: &mut Stream, r: Room, form: u32) -> Result<Vec<Figure>, HandError> {
    let f = FORMS.get(form as usize % FORMS.len()).ok_or(HandError::Parameter("shape"))?;
    let half = r.wide() / 2.0;
    let to = |[x, y]: V| [r.mid() + half * x, r.base - r.h * y];
    let trunk: Vec<V> = super::form::smooth(&f.trunk, 5).into_iter().map(to).collect();
    let last = trunk.len() - 1;
    // Broad at its foot, a little narrower all the way up.
    let thick = |i: usize| {
        let t = i as f64 / last as f64;
        r.h * (0.026 - 0.011 * t + 0.014 * (1.0 - 5.0 * t).max(0.0))
    };
    let edge = |s: f64, from: f64| -> Vec<V> { trunk.iter().enumerate().map(|(i, q)| [q[0] + s * from * thick(i), q[1]]).collect() };
    let strip = |a: Vec<V>, b: Vec<V>| poly(&a.into_iter().chain(b.into_iter().rev()).collect::<Vec<V>>());
    let body = strip(edge(-1.0, 1.0), edge(1.0, 1.0))?;
    let shade = strip(edge(1.0, 0.1), edge(1.0, 1.0))?;
    // The boughs, from under the parting out to each clump, behind the trunk.
    let mut boughs = Vec::new();
    for (k, &[x, y, w, _]) in f.clumps.iter().enumerate() {
        let from = trunk[last - (k % 3).min(last)];
        let end = to([x * 0.86, y - 0.01]);
        let bow = if end[0] < from[0] { 0.12 } else { -0.12 };
        boughs.push(line(curve(from, end, bow, 6), 0.62 + 0.3 * w, Nib::Edge));
    }
    let mut lines = vec![line(edge(-1.0, 1.0), 0.42, Nib::Edge), line(edge(1.0, 1.0), 0.6, Nib::Edge)];
    // Bark: a few short strokes on it.
    for k in 0..5 {
        let i = ((f64::from(k) + rng.range(0.2, 0.9)) / 5.6 * last as f64) as usize;
        let (q, t) = (trunk[i.min(last)], thick(i.min(last)));
        let x = q[0] + rng.range(-0.5, 0.2) * t;
        lines.push(line(vec![[x, q[1]], [x + rng.range(-0.1, 0.1) * t, q[1] - rng.range(0.9, 1.5) * t]], 0.32, Nib::Texture));
    }
    for &[y, side] in f.stubs {
        let i = trunk.iter().position(|q| r.base - q[1] >= y * r.h).unwrap_or(last);
        let (q, long) = (trunk[i], rng.range(0.034, 0.05) * r.h);
        let root = [q[0] + side * thick(i), q[1]];
        lines.push(line(vec![root, [root[0] + side * long, root[1] - 0.5 * long]], 0.55, Nib::Edge));
    }
    let mut out = vec![
        Figure { lines: boughs, ..Figure::default() },
        Figure { body: Some(body.clone()), faces: vec![(Tone::Pale, body), (Tone::Dark, shade)], lines, pressed: Vec::new() },
    ];
    for &[x, y, w, h] in f.clumps {
        let c = to([x + rng.range(-0.04, 0.04), y + rng.range(-0.006, 0.006)]);
        let reach = [half * w * rng.range(0.94, 1.03), r.h * h * rng.range(0.94, 1.05)];
        out.push(clump(rng, c, reach)?);
    }
    Ok(out)
}

/// A clump about `c`, `w` broad and `h` high each way: small lobes over its back, flat and ragged below.
fn clump(rng: &mut Stream, c: V, [w, h]: V) -> Result<Figure, HandError> {
    let lobe = |rng: &mut Stream, turn: f64, share: f64| {
        let (s, co) = canon_sin_cos(turn);
        let (rx, ry) = (0.3 * w * share, 0.56 * h * share);
        let at = [c[0] + (w - rx) * co, c[1] + (h - ry) * s * if s > 0.0 { 0.42 } else { 1.0 }];
        (0..14)
            .map(|k| {
                let (s, co) = canon_sin_cos(f64::from(k) / 14.0);
                let out = rng.range(0.94, 1.06);
                [at[0] + rx * co * out, at[1] + ry * s * out]
            })
            .collect::<Vec<V>>()
    };
    let mut parts = Vec::new();
    // Round from its right end over the top to its left one, and three along the bottom.
    for k in 0..=6 {
        let turn = -0.5 * f64::from(k) / 6.0 + rng.range(-0.018, 0.018);
        parts.push(poly(&lobe(rng, turn, share_of(k)))?);
    }
    for turn in [0.12, 0.25, 0.38] {
        parts.push(poly(&lobe(rng, turn, 0.9))?);
    }
    parts.push(poly(&super::form::oval(c, 0.8 * w, 0.62 * h / w))?);
    let body = union_all(parts)?;
    let body = body
        .polygons()
        .iter()
        .max_by_key(|p| p.outer().twice_area().unsigned_abs())
        .map_or_else(|| Ok(body.clone()), |p| poly(&p.outer().points().iter().map(|&q| v(q)).collect::<Vec<V>>()))?;
    // Dark along its underside and to the right.
    let lit = super::form::moved(&body, [-0.12 * w, -0.5 * h])?;
    let dark = combine(&body, &lit, BoolOp::Difference)?;
    let mut lines = Vec::new();
    for polygon in body.polygons() {
        lines.extend(broken(rng, polygon.outer().points(), c));
    }
    // Needles: short strokes fanning up in it.
    for k in 0..4 {
        let q = lerp([c[0] - 0.6 * w, c[1] + 0.05 * h], [c[0] + 0.66 * w, c[1] + 0.12 * h], (f64::from(k) + rng.range(0.1, 0.8)) / 4.0);
        let q = [q[0], q[1] + rng.range(-0.3, 0.3) * h];
        for lean in [-0.5, 0.45] {
            let tip = [q[0] + lean * 0.34 * h, q[1] - 0.36 * h];
            if crate::hand::covers(&body, pt(tip)?) {
                lines.push(line(vec![q, tip], 0.3, Nib::Texture));
            }
        }
    }
    Ok(Figure { body: Some(body.clone()), faces: vec![(Tone::Leaf, body), (Tone::LeafDark, dark)], lines, pressed: Vec::new() })
}

/// How large the `k`th lobe over a clump's back is: the outer ones smaller.
fn share_of(k: u32) -> f64 {
    if k == 0 || k == 6 { 0.8 } else { 1.0 }
}
