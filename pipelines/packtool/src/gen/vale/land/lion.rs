//! A lion: the male with his mane standing, pacing with a forepaw raised as on a shield, and lying with his face to the
//! viewer; and a lioness on the prowl.

use fantasymapcraft_base::canon::canon_sin_cos;

use super::super::form::Space;
use super::super::{Figure, Room};
use super::{Beast, FINE, POSES, grass, seat};
use crate::hand::{HandError, V, add, lerp};
use crate::rng::Stream;

/// A mane of `n` locks about `c`, `reach` units out each way and further down over the breast, laid over the shoulders; its
/// locks drawn inside it too.
fn mane(b: &mut Beast<'_>, c: V, reach: V, n: u32) -> Result<(), HandError> {
    let out = |turn: f64, share: f64| {
        let (s, co) = canon_sin_cos(turn);
        let down = 1.0 + 0.24 * (-s).max(0.0);
        add(c, [reach[0] * share * co, reach[1] * share * down * s])
    };
    let mut ring = Vec::new();
    for k in 0..n {
        let turn = f64::from(k) / f64::from(n);
        let step = 1.0 / f64::from(n);
        // Each lock hangs over the next, on either side of the head.
        let hook = if (0.25..0.75).contains(&turn) { 1.0 } else { -1.0 };
        let at = |t: f64| turn + if hook > 0.0 { t } else { 1.0 - t } * step;
        let mut lock = [out(at(0.0), 0.86), out(at(0.36), 0.95), out(at(0.8), b.rng.range(1.02, 1.12)), out(at(0.86), 0.93)];
        if hook < 0.0 {
            lock.reverse();
        }
        ring.extend(lock);
    }
    b.laid(&[], &[&ring], 3.4)?;
    for k in 0..n {
        let turn = (f64::from(k) + 0.5) / f64::from(n);
        let bend = if (0.25..0.75).contains(&turn) { 0.02 } else { -0.02 };
        b.over_mark(&[out(turn - bend, 0.62), out(turn, 0.76), out(turn + bend, 0.92)], FINE);
    }
    Ok(())
}

/// The face in profile about the middle of the head, growing out of the mane: a broad short muzzle, a square chin; its mouth
/// shut, or open to roar.
fn profile(b: &mut Beast<'_>, at: V, turn: f64, open: bool) -> Result<(), HandError> {
    let to = |points: &[V]| seat(points, at, turn, 1.0);
    if open {
        b.laid(&[], &[&to(&[[-2.0, -4.0], [4.0, -8.0], [9.6, -12.6], [12.4, -11.6], [10.6, -7.0], [5.0, -1.0]])], 1.6)?;
        b.dark(&to(&[[3.0, -3.0], [6.0, -7.4], [9.4, -9.6], [12.4, -5.6], [9.0, -2.0]]))?;
    }
    let low = if open { -4.6 } else { -7.6 };
    b.grown(
        &to(&[
            [-5.0, 4.0],
            [0.4, 8.4],
            [6.0, 7.8],
            [10.0, 4.6],
            [14.4, 3.6],
            [17.0, 1.8],
            [17.2, -2.0],
            [15.0, 0.5 * low - 2.0],
            [9.6, low],
            [2.0, 0.9 * low],
            [-4.0, -4.0],
        ]),
        [1, 9],
        2.4,
    )?;
    b.grown(&to(&[[-6.0, 6.6], [-6.4, 11.4], [-2.6, 13.4], [0.8, 11.0], [0.4, 7.4]]), [0, 4], 1.0)?;
    b.over_mark(&to(&[[-4.6, 9.0], [-3.2, 11.0], [-1.2, 9.6]]), FINE);
    if open {
        b.over_mark(&to(&[[14.0, -4.0], [13.4, -7.4]]), 0.8);
        b.over_mark(&to(&[[10.6, -11.6], [10.4, -8.8]]), 0.65);
    } else {
        b.over_mark(&to(&[[16.0, -1.4], [13.0, -3.2], [9.6, -3.4]]), 0.6);
    }
    features(b, at, turn)
}

/// The eye under its brow, the nose, the roots of the whiskers.
fn features(b: &mut Beast<'_>, at: V, turn: f64) -> Result<(), HandError> {
    let to = |points: &[V]| seat(points, at, turn, 1.0);
    b.over_mark(&to(&[[4.4, 5.6], [7.4, 5.4], [10.0, 3.4]]), 0.7);
    b.spot(to(&[[7.4, 3.5]])[0], 1.15, 0.9)?;
    b.spot(to(&[[16.0, 1.7]])[0], 1.6, 1.2)?;
    for q in [[11.4, -0.4], [13.2, -1.0], [11.8, -2.0]] {
        b.spot(to(&[q])[0], 0.36, 0.36)?;
    }
    Ok(())
}

/// A soft paw, its toes marked.
fn paw(b: &mut Beast<'_>, far: bool, [x, y]: V) -> Result<(), HandError> {
    b.lump(far, &[[x - 3.4, y + 1.2], [x - 2.4, y + 4.0], [x + 2.0, y + 4.4], [x + 5.4, y + 2.8], [x + 6.0, y + 0.8], [x + 4.0, y - 0.3], [x - 2.4, y - 0.3]])?;
    if !far {
        b.mark(&[[x + 3.6, y + 2.6], [x + 4.2, y]], FINE);
        b.mark(&[[x + 1.4, y + 2.4], [x + 1.8, y]], FINE);
    }
    Ok(())
}

/// A tail through `knots`, a tuft on its end.
fn tail(b: &mut Beast<'_>, knots: &[V]) -> Result<(), HandError> {
    let limb: Vec<[f64; 3]> = knots.iter().enumerate().map(|(i, q)| [q[0], q[1], if i == 0 { 1.8 } else { 1.15 }]).collect();
    b.limb(&limb)?;
    let (a, z) = (knots[knots.len() - 2], knots[knots.len() - 1]);
    let along = |t: f64| lerp(a, z, t);
    b.limb(&[(0.75, 0.9), (1.15, 2.8), (1.5, 2.2), (1.85, 0.2)].map(|(t, half)| [along(t)[0], along(t)[1], half]))
}

const BODY: [V; 13] = [
    [10.0, 44.0],
    [15.6, 50.6],
    [27.0, 51.0],
    [40.0, 49.6],
    [52.0, 52.0],
    [63.0, 55.0],
    [72.0, 50.0],
    [73.0, 40.0],
    [67.0, 32.0],
    [55.0, 29.0],
    [40.0, 31.4],
    [26.0, 35.0],
    [13.0, 36.4],
];

/// The lion in its `pose` (0 to [`POSES`] − 1).
pub(in super::super) fn lion(rng: &mut Stream, r: Room, pose: u32) -> Result<Vec<Figure>, HandError> {
    let pose = pose % POSES;
    let at = Space::new(r, [82.0, 88.0, 68.0, 66.0][pose as usize], pose == 1 || pose == 3);
    let nod = rng.range(-0.012, 0.012);
    let turf = grass(at, rng, if pose == 2 { &[[4.0, 0.0], [97.0, -0.4]] } else { &[[6.0, 0.4], [42.0, -0.4], [84.0, 0.2]] });
    let mut b = Beast::new(at, rng);
    match pose {
        0 => {
            b.far_limb(&[[27.0, 38.0, 6.6], [30.4, 28.0, 4.6], [27.0, 19.6, 2.9], [25.6, 14.6, 2.5], [28.4, 6.4, 2.4], [29.0, 2.6, 2.6]])?;
            paw(&mut b, true, [30.0, 0.0])?;
            b.far_limb(&[[67.0, 38.0, 5.6], [70.0, 25.0, 3.9], [70.0, 13.0, 3.0], [70.6, 3.0, 2.8]])?;
            paw(&mut b, true, [71.6, 0.0])?;
            b.mass(&BODY)?;
            b.limb(&[[18.4, 41.0, 8.2], [20.0, 30.0, 5.6], [15.4, 20.4, 3.3], [13.6, 15.0, 2.8], [16.4, 6.4, 2.6], [17.0, 2.6, 2.8]])?;
            paw(&mut b, false, [18.0, 0.0])?;
            b.limb(&[[63.0, 42.0, 7.4], [62.6, 27.0, 4.8], [61.6, 13.0, 3.5], [62.0, 3.0, 3.2]])?;
            paw(&mut b, false, [63.0, 0.0])?;
            tail(&mut b, &[[11.0, 46.6], [5.6, 41.0], [4.6, 31.0], [7.4, 22.0], [5.6, 14.0]])?;
            b.mark(&[[26.4, 47.0], [28.6, 39.0], [25.6, 31.6]], FINE);
            mane(&mut b, [71.0, 57.0], [16.0, 17.6], 13)?;
            profile(&mut b, [75.0, 58.4], nod, false)?;
        }
        1 => {
            b.far_limb(&[[27.0, 38.0, 6.6], [33.0, 29.0, 4.6], [33.0, 20.0, 2.9], [33.4, 14.6, 2.5], [38.4, 6.4, 2.4], [39.6, 2.6, 2.6]])?;
            paw(&mut b, true, [40.6, 0.0])?;
            b.far_limb(&[[65.0, 38.0, 5.6], [64.6, 25.0, 3.9], [61.6, 13.0, 3.0], [61.0, 3.0, 2.8]])?;
            paw(&mut b, true, [62.0, 0.0])?;
            b.mass(&BODY)?;
            b.limb(&[[18.4, 41.0, 8.2], [18.0, 30.0, 5.6], [11.6, 21.4, 3.3], [8.6, 16.0, 2.8], [9.0, 6.4, 2.6], [8.6, 2.6, 2.8]])?;
            paw(&mut b, false, [9.6, 0.0])?;
            // The forepaw raised.
            b.limb(&[[65.0, 42.0, 7.4], [74.0, 33.0, 4.9], [82.6, 29.0, 3.6], [86.0, 30.4, 3.2]])?;
            paw(&mut b, false, [86.6, 28.6])?;
            // The tail over its back.
            tail(&mut b, &[[11.0, 46.6], [3.6, 50.0], [3.0, 60.0], [10.0, 67.0], [19.0, 66.0], [24.0, 70.6]])?;
            b.mark(&[[26.4, 47.0], [28.6, 39.0], [25.6, 31.6]], FINE);
            mane(&mut b, [70.0, 60.0], [16.0, 17.6], 13)?;
            profile(&mut b, [74.0, 62.4], 0.03 + nod, true)?;
        }
        2 => lying(&mut b)?,
        _ => {
            // Prowling, belly low, the head before the shoulders.
            b.far_limb(&[[26.0, 28.0, 6.4], [32.0, 20.0, 4.6], [31.0, 13.0, 3.0], [35.0, 6.0, 2.5], [36.4, 2.6, 2.6]])?;
            paw(&mut b, true, [37.6, 0.0])?;
            b.far_limb(&[[66.0, 28.0, 5.6], [64.0, 17.0, 3.8], [58.0, 8.0, 2.9], [55.6, 3.0, 2.8]])?;
            paw(&mut b, true, [56.6, 0.0])?;
            b.mass(&[
                [8.0, 34.0],
                [13.6, 41.6],
                [24.0, 42.0],
                [37.0, 37.6],
                [49.0, 38.6],
                [58.0, 46.0],
                [64.0, 46.0],
                [72.0, 41.0],
                [75.0, 33.0],
                [68.0, 25.0],
                [56.0, 22.0],
                [40.0, 24.4],
                [25.0, 27.6],
                [11.0, 27.0],
            ])?;
            b.limb(&[[17.0, 32.0, 8.4], [16.0, 22.0, 5.6], [10.0, 14.6, 3.3], [8.6, 10.6, 2.8], [11.0, 5.4, 2.6], [11.4, 2.6, 2.8]])?;
            paw(&mut b, false, [12.4, 0.0])?;
            b.limb(&[[64.0, 33.0, 7.6], [70.0, 20.6, 4.9], [75.0, 9.6, 3.5], [77.0, 3.0, 3.2]])?;
            paw(&mut b, false, [78.0, 0.0])?;
            tail(&mut b, &[[9.6, 37.0], [3.6, 40.0], [2.4, 48.0], [7.0, 53.6], [13.0, 53.0]])?;
            b.mark(&[[25.0, 38.0], [27.0, 31.0], [24.0, 24.6]], FINE);
            b.mark(&[[60.0, 44.6], [57.6, 38.0], [60.0, 30.0]], FINE);
            b.limb(&[[66.0, 36.0, 8.4], [74.0, 38.4, 6.6], [80.0, 39.6, 5.6]])?;
            lioness(&mut b, [81.0, 39.4], -0.015 + nod)?;
        }
    }
    let mut out = b.done(4.8)?;
    out.push(turf);
    Ok(out)
}

/// Her head: no mane, a small round ear set far back, a short square muzzle.
fn lioness(b: &mut Beast<'_>, at: V, turn: f64) -> Result<(), HandError> {
    let to = |points: &[V]| seat(points, at, turn, 1.0);
    b.mass(&to(&[
        [-7.0, 4.0],
        [-1.0, 7.4],
        [5.0, 7.0],
        [9.4, 4.4],
        [13.6, 3.4],
        [16.2, 1.6],
        [16.4, -2.2],
        [14.4, -5.6],
        [9.0, -6.8],
        [2.0, -7.6],
        [-6.0, -6.0],
    ]))?;
    b.mass(&to(&[[-4.4, 5.0], [-5.4, 8.6], [-2.6, 10.8], [0.2, 9.0], [0.6, 6.4]]))?;
    b.mark(&to(&[[-3.8, 7.4], [-2.6, 9.0], [-1.0, 7.8]]), FINE);
    b.mark(&to(&[[15.4, -1.8], [12.4, -3.4], [9.0, -3.4]]), 0.6);
    b.mark(&to(&[[0.6, -0.6], [0.0, -4.0], [2.6, -6.4]]), FINE);
    features(b, at, turn)
}

/// Lying at his ease, his face to the viewer.
fn lying(b: &mut Beast<'_>) -> Result<(), HandError> {
    b.far_limb(&[[66.0, 14.0, 6.0], [80.0, 7.6, 4.4], [90.0, 6.4, 3.8]])?;
    b.lump(true, &[[88.0, 3.6], [88.4, 9.8], [93.0, 10.6], [97.0, 8.6], [97.6, 5.0], [94.0, 3.2]])?;
    b.mass(&[
        [7.0, 9.0],
        [8.0, 20.0],
        [16.0, 28.6],
        [28.0, 30.6],
        [42.0, 30.4],
        [56.0, 34.0],
        [68.0, 32.0],
        [74.0, 22.0],
        [72.0, 9.0],
        [60.0, 2.0],
        [36.0, 1.0],
        [14.0, 1.0],
    ])?;
    // The haunch, its foot before it; the near foreleg stretched out.
    b.mass(&[[8.0, 8.0], [10.0, 20.0], [20.0, 25.4], [31.0, 21.6], [36.0, 11.0], [31.0, 2.0], [14.0, 0.8]])?;
    b.limb(&[[28.0, 4.6, 4.4], [38.0, 3.2, 3.4], [45.0, 3.0, 3.2]])?;
    b.limb(&[[58.0, 13.0, 7.0], [70.0, 5.6, 4.8], [82.0, 3.8, 4.0], [88.0, 3.6, 3.8]])?;
    b.mass(&[[86.0, 0.2], [85.6, 6.6], [90.0, 8.0], [94.4, 6.0], [95.0, 2.0], [92.0, -0.2]])?;
    b.mark(&[[91.6, 5.0], [92.4, 1.6]], FINE);
    b.mark(&[[89.0, 5.0], [89.8, 1.2]], FINE);
    b.mark(&[[12.0, 21.6], [21.0, 25.6], [31.0, 21.4], [36.0, 11.0], [34.0, 6.0]], 0.55);
    tail(b, &[[8.4, 6.0], [3.0, 7.6], [3.4, 14.0], [6.0, 20.0], [3.0, 26.0]])?;
    let c = [63.0, 41.0];
    mane(b, c, [19.0, 18.6], 16)?;
    let to = |points: &[V]| seat(points, c, 0.0, 1.0);
    for s in [-1.0, 1.0] {
        b.grown(&to(&[[5.0 * s, 8.6], [7.0 * s, 13.4], [11.4 * s, 13.6], [13.0 * s, 9.6], [9.6 * s, 5.6]]), [0, 4], 1.0)?;
        b.over_mark(&to(&[[8.0 * s, 10.0], [10.0 * s, 11.4], [11.0 * s, 9.0]]), FINE);
    }
    // Broad across the cheeks, short; two pads under a wide nose.
    b.laid(
        &[],
        &[&to(&[
            [-10.6, 3.6],
            [-7.6, 9.4],
            [0.0, 11.0],
            [7.6, 9.4],
            [10.6, 3.6],
            [10.4, -2.4],
            [7.6, -7.0],
            [4.4, -11.0],
            [0.0, -12.4],
            [-4.4, -11.0],
            [-7.6, -7.0],
            [-10.4, -2.4],
        ])],
        2.0,
    )?;
    for s in [-1.0, 1.0] {
        // The eyes slant down to the nose.
        b.over_mark(&to(&[[2.6 * s, 2.2], [5.0 * s, 4.4], [8.6 * s, 4.8]]), 0.75);
        b.spot(to(&[[5.4 * s, 2.7]])[0], 1.3, 0.95)?;
        b.over_mark(&to(&[[2.4 * s, 1.4], [2.6 * s, -1.6], [3.4 * s, -3.4]]), FINE);
        b.over_mark(&to(&[[0.0, -6.4], [2.6 * s, -9.0], [6.0 * s, -7.4], [6.4 * s, -4.4]]), 0.6);
        for q in [[3.0, -5.8], [4.8, -5.4], [4.0, -7.2]] {
            b.spot(to(&[[q[0] * s, q[1]]])[0], 0.36, 0.36)?;
        }
    }
    b.dark(&to(&[[-3.4, -2.4], [0.0, -1.8], [3.4, -2.4], [1.8, -5.0], [0.0, -5.8], [-1.8, -5.0]]))?;
    b.over_mark(&to(&[[0.0, -5.4], [0.0, -6.8]]), 0.7);
    b.over_mark(&to(&[[-1.4, 8.4], [-1.0, 5.4]]), FINE);
    b.over_mark(&to(&[[1.4, 8.4], [1.0, 5.4]]), FINE);
    Ok(())
}
