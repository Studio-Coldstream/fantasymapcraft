//! Low mountains in a fine line, sketched: six shapes by turns with long low flanks, so that one runs on into the next in a
//! range. The contour is several light strokes with gaps between them, here and there one laid over another, and none reaches
//! the foot; the shade is a small face under each top and thin strokes that follow the slope.

use fantasymapcraft_geom::BoolOp;

use super::peaks::{Form, SHAPES, height_at, rough};
use super::{Figure, Line, Nib, Room, Tone, curve, line, poly};
use crate::hand::{HandError, V, add, combine, lerp, union_all};
use crate::rng::Stream;

/// A top left of the middle over a long back; a far top over a rising back; a cloven top; a low dome with a shoulder on either
/// side; three tops falling to the right; a long ridge, nicked.
const FORMS: [Form; SHAPES as usize] = [
    Form {
        wide: 0.8,
        high: 1.0,
        crest: &[
            [0.0, 0.0],
            [0.1, 0.09],
            [0.19, 0.3],
            [0.27, 0.62],
            [0.35, 1.0],
            [0.42, 0.8],
            [0.5, 0.52],
            [0.6, 0.42],
            [0.72, 0.24],
            [0.87, 0.08],
            [1.0, 0.0],
        ],
        tops: &[(4, None)],
    },
    Form {
        wide: 1.0,
        high: 0.86,
        crest: &[
            [0.0, 0.0],
            [0.13, 0.1],
            [0.27, 0.3],
            [0.38, 0.38],
            [0.5, 0.66],
            [0.6, 0.86],
            [0.67, 1.0],
            [0.74, 0.66],
            [0.82, 0.34],
            [0.91, 0.1],
            [1.0, 0.0],
        ],
        tops: &[(3, None), (6, None)],
    },
    Form {
        wide: 0.66,
        high: 0.95,
        crest: &[
            [0.0, 0.0],
            [0.13, 0.11],
            [0.24, 0.42],
            [0.36, 0.94],
            [0.42, 0.74],
            [0.48, 0.8],
            [0.54, 1.0],
            [0.64, 0.62],
            [0.74, 0.34],
            [0.87, 0.1],
            [1.0, 0.0],
        ],
        tops: &[(3, Some(4)), (6, None)],
    },
    Form {
        wide: 1.0,
        high: 0.7,
        crest: &[
            [0.0, 0.0],
            [0.08, 0.14],
            [0.2, 0.5],
            [0.28, 0.56],
            [0.37, 0.86],
            [0.46, 1.0],
            [0.57, 0.94],
            [0.66, 0.62],
            [0.76, 0.54],
            [0.88, 0.16],
            [1.0, 0.0],
        ],
        tops: &[(3, None), (5, None), (8, None)],
    },
    Form {
        wide: 1.0,
        high: 0.92,
        crest: &[
            [0.0, 0.0],
            [0.09, 0.14],
            [0.18, 0.54],
            [0.27, 1.0],
            [0.37, 0.56],
            [0.48, 0.76],
            [0.57, 0.4],
            [0.68, 0.52],
            [0.78, 0.24],
            [0.89, 0.08],
            [1.0, 0.0],
        ],
        tops: &[(3, Some(4)), (5, Some(6)), (7, None)],
    },
    Form {
        wide: 1.0,
        high: 0.64,
        crest: &[
            [0.0, 0.0],
            [0.07, 0.18],
            [0.15, 0.68],
            [0.23, 0.9],
            [0.32, 0.7],
            [0.42, 0.86],
            [0.51, 0.76],
            [0.64, 1.0],
            [0.75, 0.68],
            [0.87, 0.2],
            [1.0, 0.0],
        ],
        tops: &[(3, Some(4)), (5, Some(6)), (7, None)],
    },
];

/// How heavy the contour's strokes are, from and to, and the strokes of its shade.
const CONTOUR: [f64; 2] = [0.4, 0.56];
const SHADING: [f64; 2] = [0.24, 0.34];

/// The mountain of the shape `form` (0 to [`SHAPES`] − 1).
pub(super) fn fine(rng: &mut Stream, r: Room, form: u32) -> Result<Vec<Figure>, HandError> {
    let f = FORMS.get(form as usize % FORMS.len()).ok_or(HandError::Parameter("shape"))?;
    let (wide, high) = (r.wide() * f.wide * rng.range(0.95, 1.0), r.h * f.high * rng.range(0.93, 1.0));
    let left = r.mid() - wide / 2.0;
    let last = f.crest.len() - 1;
    let points: Vec<V> = f
        .crest
        .iter()
        .enumerate()
        .map(|(i, &[x, y])| {
            let off = if i == 0 || i == last { [0.0; 2] } else { [rng.range(-0.014, 0.014), y * rng.range(-0.05, 0.0)] };
            [left + wide * (x + off[0]), r.base - high * (y + off[1])]
        })
        .collect();
    let crest = rough(rng, 0.11, &points)?;
    let body = poly(&crest)?;
    let mut lines = contour(rng, &crest, r.base, high);
    let mut dark = Vec::new();
    let sky = r.base - r.h * 3.0;
    for &(top, saddle) in f.tops {
        let at = points[top];
        let tall = r.base - at[1];
        // The right side of a top, to its saddle or most of the way to its foot, or to the next top's rise.
        let end = saddle.or_else(|| (top + 1..=last).find(|&k| k == last || points[k + 1][1] < points[k][1])).unwrap_or(last);
        let edge = lerp(at, points[end], if end == last { 0.8 } else { 1.0 })[0];
        // A crooked rib down from the top, in two strokes, and the small dark face between it and the crest.
        let drop = tall * rng.range(0.44, 0.6);
        let slant = ((edge - at[0]) * rng.range(0.1, 0.24)).min(0.22 * tall);
        // Well inside the crest, however steeply that falls.
        let falls = |y: f64| crest.iter().find(|q| q[0] > at[0] && q[1] >= y).map_or(edge, |q| q[0]);
        let down = |x: f64, y: f64| [at[0] + (slant * x).min(0.4 * (falls(at[1] + y * drop) - at[0])), at[1] + y * drop];
        let bends = [at, down(0.9, 0.3), down(rng.range(0.2, 0.5), 0.62), down(1.1, 1.0)];
        let rib = rough(rng, 0.13, &bends)?;
        // It runs out to a point under the crest.
        let far = at[0] + (edge - at[0]) * rng.range(0.55, 0.7);
        let out = [far, height_at(&crest, far).unwrap_or(r.base)];
        let foot = bends[3];
        let mut face = rib.clone();
        let low = [lerp(foot, out, 0.4), lerp(foot, out, 0.75)].map(|q| add(q, [0.0, -0.1 * (foot[1] - at[1]).abs() * rng.range(0.2, 1.0)]));
        face.extend(rough(rng, 0.1, &[foot, low[0], low[1], out])?.into_iter().skip(1));
        face.extend([[far, sky], [at[0], sky]]);
        dark.push(combine(&body, &poly(&face)?, BoolOp::Intersection)?);
        let part = |a: f64, b: f64| rib[(rib.len() as f64 * a) as usize..((rib.len() as f64 * b) as usize).min(rib.len())].to_vec();
        lines.extend([part(0.0, 0.56), part(0.66, 1.0)].into_iter().filter(|p| p.len() > 1).map(|p| line(p, 0.42, Nib::Stroke)));
        lines.extend(strokes(rng, &crest, [at[0], edge], r.base, wide));
    }
    // A few light ribs on the lit side of the first top.
    let at = points[f.tops[0].0];
    for k in 0..3 {
        let x = lerp(points[0], at, 0.42 + 0.17 * f64::from(k) + rng.range(0.0, 0.1))[0];
        if let Some(y) = height_at(&crest, x) {
            let room = r.base - y;
            let from = [x + 0.006 * wide, y + room * rng.range(0.14, 0.3)];
            lines.push(line(curve(from, [from[0] - room * 0.05, from[1] + room * rng.range(0.2, 0.36)], 0.06, 4), 0.32, Nib::Stroke));
        }
    }
    let dark = union_all(dark)?;
    Ok(vec![Figure { body: Some(body.clone()), faces: vec![(Tone::Land, body), (Tone::Dark, dark)], lines, pressed: Vec::new() }])
}

/// The crest in strokes with gaps between them, some of them gone over a second time a little beside the first.
fn contour(rng: &mut Stream, crest: &[V], base: f64, high: f64) -> Vec<Line> {
    // It fades out above both feet.
    let shown: Vec<V> = crest.iter().copied().filter(|q| base - q[1] > 0.07 * high).collect();
    let n = shown.len();
    let mut lines = Vec::new();
    let mut from = 0;
    while from + 2 < n {
        let long = (n as f64 * rng.range(0.1, 0.2)).max(3.0) as usize;
        let to = (from + long).min(n - 1);
        lines.push(line(shown[from..=to].to_vec(), rng.range(CONTOUR[0], CONTOUR[1]), Nib::Stroke));
        // Gone over in part, just under the first, where it runs one way.
        let (a, b) = (from + (to - from) / 3, (to + (to - from) / 5).min(n - 1));
        let falls: Vec<bool> = shown[a..=b].windows(2).map(|w| w[1][1] > w[0][1]).collect();
        if rng.unit() < 0.6 && b > a + 2 && falls.iter().all(|f| *f == falls[0]) {
            let off = [if falls[0] { -0.012 } else { 0.012 } * high, rng.range(0.026, 0.04) * high];
            lines.push(line(shown[a..=b].iter().map(|&q| add(q, off)).collect(), 0.28, Nib::Stroke));
        }
        // The pen is lifted for a step or two, or not at all.
        from = to + (rng.next_u64() % 3) as usize;
    }
    lines
}

/// Thin strokes down the slope under the crest from `x0` to `x1`, in bunches with bare ground between, shorter towards the foot.
fn strokes(rng: &mut Stream, crest: &[V], [x0, x1]: V, base: f64, wide: f64) -> Vec<Line> {
    let mut out = Vec::new();
    let mut x = x0 + wide * 0.01;
    let mut left = 3 + rng.next_u64() % 4;
    while x < x1 {
        let along = (x - x0) / (x1 - x0).max(1.0);
        if let Some(y) = height_at(crest, x) {
            let room = base - y;
            let from = [x, y + room * rng.range(0.04, 0.13)];
            let long = room * rng.range(0.24, 0.56) * (1.0 - 0.4 * along);
            let to = [from[0] + long * rng.range(0.16, 0.34), from[1] + long];
            // Not past the mountain's own slope.
            if height_at(crest, to[0]).is_some_and(|y| y + 0.05 * room < to[1]) {
                out.push(line(curve(from, to, rng.range(-0.06, 0.03), 4), rng.range(SHADING[0], SHADING[1]), Nib::Texture));
            }
        }
        left -= 1;
        x += wide * rng.range(0.0095, 0.0165);
        if left == 0 {
            left = 3 + rng.next_u64() % 4;
            x += wide * rng.range(0.012, 0.026);
        }
    }
    out
}
