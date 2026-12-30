//! Low mountains with gullies: the six shapes of the hatched ones ([`super::peaks`]) with their shade broken up (D345). Under each
//! top, and under each bend of a long side, hangs a short shade of its own: widest under the crest, narrower as it goes down, and
//! ended in a slant above the ground, each at another height, with light between one and the next. Fine strokes fall from the crest
//! into each, and the lit side is open but for a few.

use fantasymapcraft_geom::BoolOp;

use super::peaks::{height_at, rough};
use super::{Figure, Nib, Room, Tone, curve, line, poly};
use crate::hand::{HandError, V, combine, covers, lerp, pt, union_all};
use crate::rng::Stream;

/// How many shapes there are: six, and a second table and a second worn top.
pub(super) const SHAPES: u32 = 8;

/// A shade under the crest, from its point `at` to its point `to`: down a spur to `end`, on to `low` in a slant, and up again. The two
/// are shares of the mountain's breadth and height, as its crest is.
struct Shade {
    at: usize,
    to: usize,
    end: V,
    low: V,
}

const fn shade(at: usize, to: usize, end: V, low: V) -> Shade {
    Shade { at, to, end, low }
}

/// A shape: its share of the room, its crest from foot to foot, its shades from left to right, and where short strokes lie on the lit
/// ground (across, and up).
struct Form {
    wide: f64,
    high: f64,
    crest: &'static [V],
    shades: &'static [Shade],
    ribs: &'static [V],
}

const FORMS: [Form; SHAPES as usize] = [
    // A steep peak leaning right, over a small top on either side.
    Form {
        wide: 0.62,
        high: 1.0,
        crest: &[
            [0.0, 0.0],
            [0.17, 0.2],
            [0.29, 0.47],
            [0.36, 0.42],
            [0.5, 0.74],
            [0.63, 1.0],
            [0.71, 0.68],
            [0.77, 0.46],
            [0.83, 0.52],
            [0.92, 0.22],
            [1.0, 0.0],
        ],
        shades: &[shade(2, 3, [0.3, 0.3], [0.365, 0.14]), shade(5, 7, [0.625, 0.4], [0.775, 0.1]), shade(8, 9, [0.835, 0.27], [0.925, 0.07])],
        ribs: &[[0.22, 0.22], [0.45, 0.5], [0.48, 0.4], [0.53, 0.56]],
    },
    // A slanting table, its rim nicked where the gullies begin.
    Form {
        wide: 0.84,
        high: 0.8,
        crest: &[
            [0.0, 0.0],
            [0.13, 0.4],
            [0.23, 0.84],
            [0.31, 1.0],
            [0.4, 0.92],
            [0.46, 0.95],
            [0.54, 0.86],
            [0.66, 0.88],
            [0.74, 0.72],
            [0.82, 0.4],
            [0.87, 0.4],
            [0.94, 0.16],
            [1.0, 0.0],
        ],
        shades: &[
            shade(3, 4, [0.31, 0.54], [0.41, 0.18]),
            shade(5, 6, [0.46, 0.6], [0.55, 0.36]),
            shade(7, 9, [0.66, 0.42], [0.815, 0.1]),
            shade(10, 11, [0.875, 0.2], [0.94, 0.06]),
        ],
        ribs: &[[0.17, 0.3], [0.2, 0.44], [0.24, 0.56], [0.45, 0.36], [0.6, 0.5], [0.63, 0.4]],
    },
    // Three tops rising to the right, and a small one after them.
    Form {
        wide: 0.96,
        high: 0.94,
        crest: &[
            [0.0, 0.0],
            [0.12, 0.44],
            [0.2, 0.34],
            [0.33, 0.74],
            [0.43, 0.48],
            [0.55, 0.82],
            [0.64, 1.0],
            [0.73, 0.62],
            [0.78, 0.46],
            [0.84, 0.52],
            [0.92, 0.2],
            [1.0, 0.0],
        ],
        shades: &[
            shade(1, 2, [0.13, 0.26], [0.2, 0.1]),
            shade(3, 4, [0.33, 0.38], [0.44, 0.1]),
            shade(6, 8, [0.635, 0.42], [0.785, 0.1]),
            shade(9, 10, [0.845, 0.27], [0.925, 0.07]),
        ],
        ribs: &[[0.24, 0.26], [0.27, 0.34], [0.5, 0.38], [0.53, 0.48], [0.56, 0.54]],
    },
    // A crag, a tooth beside it.
    Form {
        wide: 0.68,
        high: 0.98,
        crest: &[
            [0.0, 0.0],
            [0.15, 0.34],
            [0.25, 0.76],
            [0.32, 0.52],
            [0.44, 1.0],
            [0.54, 0.82],
            [0.63, 0.46],
            [0.71, 0.52],
            [0.8, 0.26],
            [0.87, 0.2],
            [1.0, 0.0],
        ],
        shades: &[shade(2, 3, [0.255, 0.44], [0.325, 0.2]), shade(4, 6, [0.45, 0.52], [0.62, 0.12]), shade(7, 8, [0.72, 0.27], [0.8, 0.09])],
        ribs: &[[0.14, 0.2], [0.18, 0.3], [0.36, 0.44], [0.39, 0.56]],
    },
    // A worn top between two shoulders.
    Form {
        wide: 0.9,
        high: 0.78,
        crest: &[
            [0.0, 0.0],
            [0.1, 0.34],
            [0.2, 0.5],
            [0.28, 0.42],
            [0.39, 0.8],
            [0.44, 0.96],
            [0.51, 1.0],
            [0.58, 0.8],
            [0.68, 0.46],
            [0.78, 0.57],
            [0.89, 0.26],
            [1.0, 0.0],
        ],
        shades: &[shade(2, 3, [0.205, 0.27], [0.285, 0.1]), shade(6, 8, [0.505, 0.44], [0.68, 0.09]), shade(9, 10, [0.78, 0.27], [0.895, 0.06])],
        ribs: &[[0.1, 0.2], [0.36, 0.42], [0.39, 0.52], [0.43, 0.6], [0.44, 0.44]],
    },
    // A high end, and a long nicked back.
    Form {
        wide: 1.0,
        high: 0.88,
        crest: &[
            [0.0, 0.0],
            [0.08, 0.42],
            [0.17, 0.86],
            [0.24, 1.0],
            [0.36, 0.5],
            [0.46, 0.7],
            [0.57, 0.36],
            [0.67, 0.46],
            [0.78, 0.22],
            [0.85, 0.18],
            [1.0, 0.0],
        ],
        shades: &[shade(3, 4, [0.235, 0.46], [0.37, 0.1]), shade(5, 6, [0.455, 0.34], [0.575, 0.08]), shade(7, 8, [0.67, 0.23], [0.785, 0.05])],
        ribs: &[[0.1, 0.26], [0.14, 0.38], [0.18, 0.54], [0.41, 0.32]],
    },
    // A table in two steps.
    Form {
        wide: 0.84,
        high: 0.8,
        crest: &[
            [0.0, 0.0],
            [0.1, 0.32],
            [0.19, 0.82],
            [0.27, 0.95],
            [0.34, 0.9],
            [0.42, 1.0],
            [0.5, 0.92],
            [0.56, 0.64],
            [0.67, 0.72],
            [0.77, 0.56],
            [0.85, 0.26],
            [1.0, 0.0],
        ],
        shades: &[shade(3, 4, [0.27, 0.58], [0.35, 0.32]), shade(5, 7, [0.42, 0.44], [0.57, 0.1]), shade(8, 10, [0.67, 0.36], [0.845, 0.07])],
        ribs: &[[0.14, 0.28], [0.17, 0.42], [0.37, 0.4], [0.61, 0.36], [0.64, 0.46]],
    },
    // A worn top cloven by two gullies, its shoulders lower.
    Form {
        wide: 0.9,
        high: 0.78,
        crest: &[
            [0.0, 0.0],
            [0.12, 0.3],
            [0.22, 0.42],
            [0.31, 0.52],
            [0.39, 0.92],
            [0.46, 1.0],
            [0.52, 0.88],
            [0.57, 0.93],
            [0.69, 0.44],
            [0.79, 0.52],
            [0.9, 0.24],
            [1.0, 0.0],
        ],
        shades: &[shade(5, 6, [0.455, 0.58], [0.53, 0.26]), shade(7, 8, [0.57, 0.42], [0.695, 0.08]), shade(9, 10, [0.8, 0.26], [0.9, 0.07])],
        ribs: &[[0.15, 0.18], [0.2, 0.24], [0.34, 0.44], [0.37, 0.56], [0.42, 0.54]],
    },
];

/// The mountain of the shape `form` (0 to [`SHAPES`] − 1).
pub(super) fn gullied(rng: &mut Stream, r: Room, form: u32) -> Result<Vec<Figure>, HandError> {
    let f = FORMS.get(form as usize % FORMS.len()).ok_or(HandError::Parameter("shape"))?;
    let (wide, high) = (r.wide() * f.wide * rng.range(0.95, 1.0), r.h * f.high * rng.range(0.94, 1.0));
    let left = r.mid() - wide / 2.0;
    let on = |[x, y]: V| [left + wide * x, r.base - high * y];
    let last = f.crest.len() - 1;
    // Every point but the feet a little off where the shape has it.
    let points: Vec<V> = f
        .crest
        .iter()
        .enumerate()
        .map(|(i, &[x, y])| {
            let off = if i == 0 || i == last { [0.0; 2] } else { [rng.range(-0.01, 0.01), y * rng.range(-0.045, 0.0)] };
            on([x + off[0], y + off[1]])
        })
        .collect();
    let crest = rough(rng, 0.13, &points)?;
    let body = poly(&crest)?;
    let sky = r.base - r.h * 3.0;

    let mut lines = vec![line(crest.clone(), 1.0, Nib::Stroke)];
    let mut dark = Vec::new();
    for s in f.shades {
        let (at, to) = (points[s.at], points[s.to]);
        let across = to[0] - at[0];
        let main = f.crest[s.at][1] - s.end[1] > 0.5;
        // The spur winds: out, back, and out again.
        let near = |rng: &mut Stream, [x, y]: V| on([x + rng.range(-0.004, 0.004), y + rng.range(-0.02, 0.02)]);
        let (end, low) = (near(rng, s.end), near(rng, s.low));
        let bend = |t: f64, by: f64| {
            let q = lerp(at, end, t);
            [q[0] + across * by, q[1]]
        };
        let bends = [at, bend(rng.range(0.24, 0.32), rng.range(0.1, 0.18)), bend(rng.range(0.56, 0.68), rng.range(-0.14, -0.04)), end];
        let spur = rough(rng, 0.16, &bends)?;
        // Up again to the crest, a little hollow, so that the shade narrows on its way down.
        let hollow = lerp(low, to, rng.range(0.42, 0.56));
        let hollow = [hollow[0] - across * rng.range(0.04, 0.12), hollow[1]];
        let valley = rough(rng, 0.12, &[low, hollow, to])?;
        let ring: Vec<V> = spur.iter().chain(&rough(rng, 0.14, &[end, low])?[1..]).chain(&valley[1..]).copied().chain([[to[0], sky], [at[0], sky]]).collect();
        let face = combine(&body, &poly(&ring)?, BoolOp::Intersection)?;
        // Fine strokes fall from under the crest into the shade, the longest beside the spur.
        let mut x = at[0] + wide * rng.range(0.008, 0.014);
        while x < to[0] {
            let part = (x - at[0]) / across;
            if let Some(y) = height_at(&crest, x).filter(|_| rng.unit() < 0.94) {
                let from = [x, y + high * rng.range(0.02, 0.05)];
                let lean = rng.range(0.06, 0.2);
                // As far as the shade goes that way.
                let mut deep = 0.0;
                while deep < high && covers(&face, pt([from[0] + lean * deep, from[1] + deep])?) {
                    deep += 0.02 * high;
                }
                let long = deep.min((low[1] - at[1]) * 0.8) * rng.range(0.42, 0.72) * (1.0 - 0.3 * part);
                if long > 0.07 * high {
                    let to = [from[0] + long * lean, from[1] + long];
                    lines.push(line(curve(from, to, rng.range(-0.06, 0.06), 4), rng.range(0.34, 0.48), Nib::Texture));
                }
            }
            x += r.wide() * rng.range(0.011, 0.018);
        }
        let shown = (spur.len() as f64 * rng.range(0.74, 0.92)) as usize;
        lines.push(line(spur.into_iter().take(shown.max(2)).collect(), if main { 0.68 } else { 0.54 }, Nib::Stroke));
        // Where another top rises beyond, the valley between them has a line too.
        if points.get(s.to + 1).is_some_and(|next| next[1] < to[1]) {
            let shown = (valley.len() as f64 * rng.range(0.4, 0.62)) as usize;
            lines.push(line(valley.into_iter().rev().take(shown.max(2)).collect(), 0.46, Nib::Stroke));
        }
        dark.push(face);
    }
    for &rib in f.ribs {
        let from = on([rib[0] + rng.range(-0.006, 0.006), rib[1] + rng.range(-0.02, 0.02)]);
        let long = high * rng.range(0.1, 0.17).min(rib[1] - 0.08);
        lines.push(line(curve(from, [from[0] + 0.12 * long, from[1] + long], 0.1, 4), 0.4, Nib::Stroke));
    }
    let dark = union_all(dark)?;
    Ok(vec![Figure { body: Some(body.clone()), faces: vec![(Tone::Land, body), (Tone::Dark, dark)], lines, pressed: Vec::new() }])
}
