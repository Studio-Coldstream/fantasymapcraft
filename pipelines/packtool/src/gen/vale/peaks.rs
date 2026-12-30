//! Low mountains that differ: six shapes by turns, seed after seed (a narrow peak leaning left, a broad one leaning right, two
//! peaks, a saddle, a long ridge, a peak over a shoulder), each drawn anew, with loose strokes down its shaded side. They
//! are as high as the older low mountains and drawn with the same pen, to stand among them in one range.

use fantasymapcraft_geom::BoolOp;

use super::{Figure, Nib, Room, Tone, curve, line, poly};
use crate::hand::ridge::ridgeline;
use crate::hand::{HandError, V, combine, lerp, pt, union_all, v};
use crate::rng::Stream;

/// How many shapes there are.
pub(super) const SHAPES: u32 = 6;

/// How many times as broad as high the room must be. The strokes down a side fall outward by up to a third of their length,
/// and a stretch of the crest is moved by up to a ninth of its own: at this breadth both stay within the feet in every shape.
pub(super) const SLIMMEST: f64 = 2.0;
/// How far a stretch of the crest may be moved up or down, as a share of the room's width: a ninth of the longest stretch
/// across, which is less than a quarter of it.
pub(super) const ROUGHEST: f64 = 0.026;

/// A shape: how much of the room's width and height it takes, its crest from foot to foot (shares of its own width and
/// height), and which of the crest's points are its tops, each with the saddle to its right if there is one.
pub(super) struct Form {
    pub(super) wide: f64,
    pub(super) high: f64,
    pub(super) crest: &'static [V],
    pub(super) tops: &'static [(usize, Option<usize>)],
}

const FORMS: [Form; SHAPES as usize] = [
    Form { wide: 0.6, high: 1.0, crest: &[[0.0, 0.0], [0.19, 0.4], [0.35, 1.0], [0.44, 0.9], [0.62, 0.5], [0.8, 0.24], [1.0, 0.0]], tops: &[(2, None)] },
    Form {
        wide: 1.0,
        high: 0.86,
        crest: &[[0.0, 0.0], [0.2, 0.2], [0.42, 0.44], [0.58, 0.82], [0.67, 1.0], [0.76, 0.62], [0.88, 0.32], [1.0, 0.0]],
        tops: &[(4, None)],
    },
    Form {
        wide: 0.84,
        high: 0.96,
        crest: &[[0.0, 0.0], [0.16, 0.46], [0.29, 1.0], [0.37, 0.84], [0.49, 0.46], [0.65, 0.8], [0.74, 0.68], [0.87, 0.28], [1.0, 0.0]],
        tops: &[(2, Some(4)), (5, None)],
    },
    Form {
        wide: 0.96,
        high: 0.78,
        crest: &[[0.0, 0.0], [0.11, 0.5], [0.2, 0.94], [0.29, 0.72], [0.42, 0.36], [0.56, 0.32], [0.68, 0.6], [0.79, 1.0], [0.87, 0.58], [1.0, 0.0]],
        tops: &[(2, Some(4)), (7, None)],
    },
    Form {
        wide: 1.0,
        high: 0.66,
        crest: &[
            [0.0, 0.0],
            [0.08, 0.5],
            [0.17, 0.88],
            [0.28, 0.76],
            [0.4, 0.98],
            [0.5, 0.84],
            [0.63, 1.0],
            [0.74, 0.8],
            [0.84, 0.72],
            [0.92, 0.36],
            [1.0, 0.0],
        ],
        tops: &[(2, Some(3)), (4, Some(5)), (6, None)],
    },
    Form {
        wide: 0.76,
        high: 0.94,
        crest: &[[0.0, 0.0], [0.1, 0.34], [0.24, 0.48], [0.42, 0.52], [0.56, 0.86], [0.64, 1.0], [0.73, 0.72], [0.84, 0.3], [1.0, 0.0]],
        tops: &[(5, None)],
    },
];

/// Six more, for [`Hatching::LOOSE`]: a steep peak leaning right, a slanting table, three tops rising to the right, a crag with
/// a tooth beside it, a worn top between two shoulders, and a high end with a long nicked back.
const MORE: [Form; SHAPES as usize] = [
    Form {
        wide: 0.62,
        high: 1.0,
        crest: &[[0.0, 0.0], [0.18, 0.2], [0.36, 0.5], [0.5, 0.74], [0.63, 1.0], [0.72, 0.7], [0.84, 0.42], [1.0, 0.0]],
        tops: &[(4, None)],
    },
    Form {
        wide: 0.84,
        high: 0.8,
        crest: &[[0.0, 0.0], [0.13, 0.4], [0.24, 0.84], [0.33, 1.0], [0.48, 0.93], [0.62, 0.86], [0.72, 0.78], [0.82, 0.4], [1.0, 0.0]],
        tops: &[(3, None)],
    },
    Form {
        wide: 0.96,
        high: 0.94,
        crest: &[[0.0, 0.0], [0.12, 0.44], [0.2, 0.36], [0.33, 0.74], [0.43, 0.5], [0.55, 0.82], [0.64, 1.0], [0.75, 0.66], [0.87, 0.3], [1.0, 0.0]],
        tops: &[(1, Some(2)), (3, Some(4)), (6, None)],
    },
    Form {
        wide: 0.68,
        high: 0.98,
        crest: &[[0.0, 0.0], [0.15, 0.34], [0.25, 0.76], [0.32, 0.52], [0.44, 1.0], [0.54, 0.86], [0.66, 0.5], [0.8, 0.28], [1.0, 0.0]],
        tops: &[(2, Some(3)), (4, None)],
    },
    Form {
        wide: 0.9,
        high: 0.78,
        crest: &[[0.0, 0.0], [0.1, 0.34], [0.2, 0.46], [0.3, 0.52], [0.4, 0.9], [0.48, 1.0], [0.58, 0.94], [0.67, 0.58], [0.79, 0.5], [0.89, 0.34], [1.0, 0.0]],
        tops: &[(5, None)],
    },
    Form {
        wide: 1.0,
        high: 0.88,
        crest: &[[0.0, 0.0], [0.08, 0.42], [0.17, 0.86], [0.24, 1.0], [0.36, 0.52], [0.46, 0.7], [0.57, 0.38], [0.67, 0.46], [0.82, 0.2], [1.0, 0.0]],
        tops: &[(3, Some(4)), (5, Some(6)), (7, None)],
    },
];

/// How the strokes fall down a shaded side.
struct Hatching {
    /// How often one is drawn where it might be.
    often: f64,
    /// How long, as shares of the room below the crest, from and to.
    long: [f64; 2],
    /// How far one leans outward, as a share of its length, from and to.
    lean: [f64; 2],
    /// How far apart, as shares of the mountain's breadth, from and to.
    apart: [f64; 2],
    weight: [f64; 2],
}

impl Hatching {
    /// The mountains' of [`FORMS`].
    const SPARE: Hatching = Hatching { often: 0.88, long: [0.3, 0.66], lean: [-0.02, 0.24], apart: [0.019, 0.038], weight: [0.4, 0.56] };
    /// Of [`MORE`]: long loose strokes that carry the shade.
    const LOOSE: Hatching = Hatching { often: 0.94, long: [0.42, 0.88], lean: [0.1, 0.3], apart: [0.016, 0.032], weight: [0.42, 0.6] };
}

/// `points` joined, each stretch roughened by up to `jag` of half its length.
pub(super) fn rough(rng: &mut Stream, jag: f64, points: &[V]) -> Result<Vec<V>, HandError> {
    let mut out: Vec<V> = Vec::new();
    for w in points.windows(2) {
        let (a, b) = (pt(w[0])?, pt(w[1])?);
        if a == b {
            continue;
        }
        let (dx, dy) = (w[1][0] - w[0][0], w[1][1] - w[0][1]);
        let part = ridgeline(rng, a, b, jag * (dx * dx + dy * dy).sqrt() / 2.0, 0.5, 3)?;
        out.extend(part.into_iter().map(v).skip(usize::from(!out.is_empty())));
    }
    Ok(out)
}

/// Where `path`, which runs from left to right, stands at `x`.
pub(super) fn height_at(path: &[V], x: f64) -> Option<f64> {
    path.windows(2).find(|w| w[0][0] <= x && x <= w[1][0] && w[0][0] < w[1][0]).map(|w| lerp(w[0], w[1], (x - w[0][0]) / (w[1][0] - w[0][0]))[1])
}

/// The low mountain of the shape `form` (0 to [`SHAPES`] − 1), of the first six or, `loose`, of the six hatched all over.
pub(super) fn mountain(rng: &mut Stream, r: Room, form: u32, loose: bool) -> Result<Vec<Figure>, HandError> {
    let (forms, hatching) = if loose { (&MORE, Hatching::LOOSE) } else { (&FORMS, Hatching::SPARE) };
    let f = forms.get(form as usize % forms.len()).ok_or(HandError::Parameter("shape"))?;
    let (wide, high) = (r.wide() * f.wide * rng.range(0.94, 1.0), r.h * f.high * rng.range(0.93, 1.0));
    let left = r.mid() - wide / 2.0;
    let last = f.crest.len() - 1;
    // Every point but the feet a little off where the shape has it.
    let points: Vec<V> = f
        .crest
        .iter()
        .enumerate()
        .map(|(i, &[x, y])| {
            let off = if i == 0 || i == last { [0.0; 2] } else { [rng.range(-0.018, 0.018), rng.range(-0.045, 0.0)] };
            [left + wide * (x + off[0]), r.base - high * (y + off[1])]
        })
        .collect();
    let crest = rough(rng, 0.13, &points)?;
    let body = poly(&crest)?;
    let foot = points[last];
    let sky = r.base - r.h * 3.0;

    let mut lines = vec![line(crest.clone(), 1.0, Nib::Stroke)];
    let mut dark = Vec::new();
    for (i, &(top, saddle)) in f.tops.iter().enumerate() {
        let (at, valley) = (points[top], saddle.map(|k| points[k]));
        let tall = r.base - at[1];
        let main = tall > 0.9 * high;
        // A spur winds down from the top, part of the way for a lesser one.
        let slant = (wide * rng.range(0.03, 0.09)).min(0.3 * (valley.unwrap_or(foot)[0] - at[0]));
        let (slant, drop) = (slant, if main { rng.range(0.84, 0.94) } else { rng.range(0.6, 0.8) });
        // Never past the crest, however steeply that falls.
        let falls = |y: f64| crest.iter().find(|q| q[0] > at[0] && q[1] >= y).map_or(foot[0], |q| q[0]);
        let down = |x: f64, y: f64| {
            let y = at[1] + tall * drop * y;
            [at[0] + (slant * x).min(0.5 * (falls(y) - at[0])), y]
        };
        let bends = [at, down(rng.range(0.4, 0.9), rng.range(0.22, 0.32)), down(rng.range(-0.1, 0.35), rng.range(0.5, 0.64)), down(1.0, 1.0)];
        let spur = rough(rng, 0.16, &bends)?;
        let end = bends[3];
        // The shaded side: right of the spur, to the valley below the saddle or to the foot.
        let mut face = spur.clone();
        let edge = match valley {
            Some(q) => {
                // It runs out below the saddle, from a low point between.
                let low = lerp(end, q, rng.range(0.35, 0.6));
                let low = [low[0].max(end[0] + 0.02 * wide), end[1].max(r.base - (r.base - q[1]) * rng.range(0.2, 0.34))];
                face.extend(rough(rng, 0.12, &[end, low, q])?.into_iter().skip(1));
                face.push([q[0], sky]);
                q[0]
            }
            None => {
                let low = lerp(end, foot, 0.6);
                face.extend(rough(rng, 0.08, &[end, [low[0], low[1] + 0.01 * tall], foot])?.into_iter().skip(1));
                face.extend([[foot[0] + wide, r.base], [foot[0] + wide, sky]]);
                foot[0] - 0.07 * wide
            }
        };
        face.push([at[0], sky]);
        let face = combine(&body, &poly(&face)?, BoolOp::Intersection)?;
        // Loose strokes fall from under the crest down the shaded side, longest near the top, with gaps where the pencil was
        // lifted.
        let mut x = at[0] + wide * rng.range(0.012, 0.025);
        while x < edge {
            let along = (x - at[0]) / (edge - at[0]).max(1.0);
            if let Some(y) = height_at(&crest, x).filter(|_| rng.unit() < hatching.often) {
                let room = r.base - y;
                let from = [x, y + room * rng.range(0.03, 0.12)];
                let long = room * rng.range(hatching.long[0], hatching.long[1]) * (1.0 - 0.35 * along);
                let to = [from[0] + long * rng.range(hatching.lean[0], hatching.lean[1]), from[1] + long];
                lines.push(line(curve(from, to, rng.range(-0.07, 0.07), 4), rng.range(hatching.weight[0], hatching.weight[1]), Nib::Texture));
            }
            x += wide * rng.range(hatching.apart[0], hatching.apart[1]);
        }
        // Two or three short ones off the spur.
        for k in 0..2 + u32::from(main) {
            let q = spur[(spur.len() as f64 * (0.3 + 0.2 * f64::from(k) + rng.range(0.0, 0.1))) as usize % spur.len()];
            let long = tall * rng.range(0.1, 0.18);
            let to = [q[0] + long, q[1] + long * rng.range(0.5, 0.8)];
            if height_at(&crest, to[0]).is_some_and(|y| y + 0.04 * tall < to[1]) {
                lines.push(line(vec![q, to], 0.42, Nib::Texture));
            }
        }
        let shown = (spur.len() as f64 * rng.range(0.72, 0.92)) as usize;
        lines.push(line(spur.into_iter().take(shown.max(2)).collect(), if main { 0.7 } else { 0.55 }, Nib::Stroke));
        dark.push(face);
        // Ribs on the lit side of the first top.
        if i == 0 {
            for k in 0..3 {
                let x = lerp(points[0], at, 0.3 + 0.2 * f64::from(k) + rng.range(0.0, 0.14))[0];
                if let Some(y) = height_at(&crest, x) {
                    let room = r.base - y;
                    let from = [x + 0.01 * wide, y + room * rng.range(0.16, 0.3)];
                    lines.push(line(curve(from, [from[0] + room * 0.06, from[1] + room * rng.range(0.2, 0.34)], 0.08, 4), 0.42, Nib::Stroke));
                }
            }
        }
    }
    let dark = union_all(dark)?;
    Ok(vec![Figure { body: Some(body.clone()), faces: vec![(Tone::Land, body), (Tone::Dark, dark)], lines, pressed: Vec::new() }])
}
