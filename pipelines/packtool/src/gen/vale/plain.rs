//! Plain finishing touches, of straight lines and nothing else: a solid black star of eight points with its four letters, and
//! the corners of a frame in small steps or nested angles, two that go with one line and two with a broad line and a fine
//! one inside it.

use super::ornament::{E, N, S, W, heading, written};
use super::{Figure, Nib, Room, Tone, closed, line, poly};
use crate::hand::{Hand, HandError, V, add, lerp, mul, perp, sub, unit};
use crate::rng::Stream;

/// How many stars and how many corners there are.
pub(super) const STARS: u32 = 2;
pub(super) const CORNERS: u32 = 4;

/// A star, as shares of its reach: its points north and south, east and west and between them, how far out its edge comes in
/// between two points, and the middles of its letters above and below, and at its sides.
struct Star {
    long: f64,
    side: f64,
    lesser: f64,
    waist: f64,
    letters: V,
}

const FORMS: [Star; STARS as usize] = [
    // Slender, its lesser points half as long as those at its sides.
    Star { long: 0.765, side: 0.5, lesser: 0.27, waist: 0.075, letters: [0.9, 0.63] },
    // Stout, its lesser points nearly as long as those.
    Star { long: 0.765, side: 0.44, lesser: 0.36, waist: 0.125, letters: [0.9, 0.58] },
];

/// The star about the middle of `r`'s base, `size` high letters at its four points.
pub(super) fn star(rng: &mut Stream, r: Room, size: [f64; 2], form: u32) -> Result<Vec<Figure>, HandError> {
    let f = FORMS.get(form as usize % FORMS.len()).ok_or(HandError::Parameter("shape"))?;
    let (c, reach) = ([r.mid(), r.base], r.wide() / 2.0);
    let at = |turn: f64, out: f64| add(c, mul(heading(turn), reach * out));
    let mut ring = Vec::with_capacity(16);
    for k in 0..8 {
        let out = match k {
            0 | 4 => f.long,
            2 | 6 => f.side,
            _ => f.lesser,
        };
        // Its edge comes in nearer the longer point's axis, so that a long point is no broader than the rest.
        ring.push(at(f64::from(k) / 8.0, out * rng.range(0.985, 1.0)));
        ring.push(at((f64::from(k) + 0.5) / 8.0, f.waist * rng.range(0.97, 1.03)));
    }
    // Its edges a little uneven, as filled in by hand.
    let mut edge = Vec::with_capacity(4 * ring.len());
    for (i, &a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % ring.len()];
        let side = perp(unit(sub(b, a)).unwrap_or([0.0, 1.0]));
        edge.push(a);
        edge.extend([0.25, 0.5, 0.75].map(|t| add(lerp(a, b, t), mul(side, reach * rng.range(-0.003, 0.003)))));
    }
    let mut out = vec![Figure { faces: vec![(Tone::Black, poly(&edge)?)], ..Figure::default() }];
    let tall = rng.range(size[0], size[1]);
    for (k, letter) in [N, E, S, W].into_iter().enumerate() {
        out.push(Figure { lines: written(letter, at(k as f64 / 4.0, f.letters[k % 2]), tall), ..Figure::default() });
    }
    Ok(out)
}

/// A frame's broad line, its fine one and how far that lies inside it from middle to middle, as shares of the ornament's reach:
/// as the frame round it draws them, so that its lines go on in the corner's.
const BROAD: f64 = 0.03;
const FINE: f64 = 0.012;
const INSIDE: f64 = 0.051;

/// The lower left corner of `r`, the same on both sides of the diagonal: 0 and 1 for a frame of one line, 2 and 3 for a double one.
pub(super) fn corner(rng: &mut Stream, hand: &Hand, r: Room, form: u32) -> Result<Vec<Figure>, HandError> {
    let long = r.wide().min(r.h);
    let to = |q: V| [r.x0 + q[0] * long, r.base - q[1] * long];
    // `half` runs from the far end of the lower edge to the diagonal; the rest is its mirror image.
    let both = |half: &[V]| -> Vec<V> {
        let there = half.iter().copied();
        let back = half.iter().rev().filter(|q| q[0] != q[1]).map(|q| [q[1], q[0]]);
        there.chain(back).map(to).collect()
    };
    let (broad, fine) = (BROAD * long / hand.weight, FINE * long / hand.weight);
    let pen = |path: Vec<V>, weight: f64| line(path, weight, Nib::Edge);
    let block = |a: f64, b: f64| [[a, a], [a, b], [b, b], [b, a]].map(to);
    let mut faces = Vec::new();
    let lines = match form % CORNERS {
        0 => {
            // The line climbs into the corner by three steps, a fine one with it.
            let s = rng.range(0.125, 0.14);
            let steps = |by: f64| [[by + 3.0 * s, by], [by + 3.0 * s, by + s], [by + 2.0 * s, by + s], [by + 2.0 * s, by + 2.0 * s]];
            let path = |far: f64, by: f64| [&[[far, by]], &steps(by)[..]].concat();
            vec![pen(both(&path(1.0, 0.0)), broad), pen(both(&path(rng.range(0.7, 0.78), 0.075)), 1.5 * fine)]
        }
        1 => {
            // Four angles, one in another, each shorter than the one outside it, and a small block in the innermost.
            let (step, first) = (rng.range(0.078, 0.086), rng.range(0.66, 0.72));
            let mut lines = vec![pen(both(&[[1.0, 0.0], [0.0, 0.0]]), broad)];
            for k in 1..=3 {
                let (by, far) = (step * f64::from(k), first - 0.15 * f64::from(k - 1));
                lines.push(pen(both(&[[far, by], [by, by]]), 1.7 * fine));
            }
            faces.push((Tone::Black, poly(&block(4.0 * step - 0.012, 4.0 * step + 0.05))?));
            lines
        }
        2 => {
            // The broad line keeps the corner; the fine one steps in round a square with a block in it.
            let s = rng.range(0.105, 0.12);
            let far = INSIDE + 3.1 * s;
            let steps = [[1.0, INSIDE], [far, INSIDE], [far, INSIDE + s], [far - s, INSIDE + s], [far - s, far - s]];
            let (a, b) = (INSIDE + 0.022, far - s - 0.075);
            faces.push((Tone::Black, poly(&block((a + b) / 2.0 - 0.026, (a + b) / 2.0 + 0.026))?));
            vec![pen(both(&[[1.0, 0.0], [0.0, 0.0]]), broad), pen(both(&steps), fine), pen(closed(&block(a, b)), 1.4 * fine)]
        }
        _ => {
            // Both lines turn in before the corner, and a square of a broad and a fine line fills it.
            let s = rng.range(0.3, 0.34);
            let turn = |by: f64| [[1.0, by], [s + by, by], [s + by, s + by]];
            let (a, b) = (0.0, s - 0.075);
            vec![
                pen(both(&turn(0.0)), broad),
                pen(both(&turn(INSIDE)), fine),
                pen(closed(&block(a, b)), broad),
                pen(closed(&block(a + INSIDE + 0.004, b - INSIDE - 0.004)), fine),
            ]
        }
    };
    Ok(vec![Figure { faces, lines, ..Figure::default() }])
}
