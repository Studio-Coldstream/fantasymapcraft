//! A llama, all wool on thin legs, with a straight neck and ears like horns: standing, under a pack, lying, and face to face.

use super::super::form::{Space, hoop, oval, smooth};
use super::super::{Figure, Nib, Room, Tone, closed, line, poly};
use super::{Beast, FINE, OUTLINE, POSES, grass, seat, seated};
use crate::hand::{HandError, V, length, lerp, sub};
use crate::rng::Stream;

/// A woolly mass: `points` joined, with tufts all along its edge.
fn wool(b: &mut Beast<'_>, points: &[V], tuft: f64) -> Result<(), HandError> {
    b.mass(points)?;
    let ring = hoop(points, 8);
    let mut walked = 0.0;
    for i in 1..ring.len() {
        walked += length(sub(ring[i], ring[i - 1]));
        if walked > 1.45 * tuft {
            walked = 0.0;
            let r = tuft * b.rng.range(0.9, 1.15);
            let disc = poly(&oval(b.at.to(ring[i]), r * b.at.unit, 1.0))?;
            b.near.push(disc);
        }
    }
    Ok(())
}

/// Curls inside the wool at `places`.
fn curls(b: &mut Beast<'_>, places: &[V]) {
    for &[x, y] in places {
        b.mark(&[[x - 1.8, y + 0.8], [x - 0.6, y - 1.0], [x + 1.2, y - 0.8], [x + 1.8, y + 0.8]], FINE);
    }
}

/// The small head on top of the neck: a fine muzzle, long ears curved inward.
fn head(b: &mut Beast<'_>, at: V, turn: f64) -> Result<(), HandError> {
    b.limb(&seated(&[[-1.6, 0.0, 4.6], [3.0, 1.4, 4.4], [8.0, -0.2, 3.2], [12.0, -1.8, 2.7], [14.4, -2.6, 1.8]], at, turn, 1.0))?;
    for (x, lean) in [(3.4, 1.4), (-0.6, 0.0)] {
        b.limb(&seated(&[[x, 3.6, 1.5], [x - 1.4 + lean, 8.6, 1.9], [x - 0.2 + lean, 13.6, 1.3], [x + 1.6 + lean, 16.6, 0.2]], at, turn, 1.0))?;
    }
    b.mark(&seat(&[[13.6, -3.4], [10.4, -2.6], [8.4, -3.0]], at, turn, 1.0), FINE);
    b.mark(&seat(&[[1.4, 5.0], [3.4, 3.4], [6.0, 4.4]], at, turn, 1.0), FINE);
    b.spot(seat(&[[6.0, 1.4]], at, turn, 1.0)[0], 1.1, 1.0)?;
    b.spot(seat(&[[14.0, -1.6]], at, turn, 1.0)[0], 0.9, 0.7)
}

/// A leg: wool to the knee, then thin.
fn leg(b: &mut Beast<'_>, far: bool, knots: &[[f64; 3]]) -> Result<(), HandError> {
    b.part(far, knots)
}

const BODY: [V; 12] = [
    [17.0, 42.0],
    [18.6, 51.0],
    [26.0, 56.0],
    [37.0, 56.4],
    [48.0, 56.4],
    [58.0, 55.0],
    [65.0, 48.0],
    [64.0, 39.0],
    [55.0, 34.0],
    [42.0, 32.6],
    [29.0, 33.6],
    [20.0, 35.6],
];

/// The llama in its `pose` (0 to [`POSES`] − 1).
pub(in super::super) fn llama(rng: &mut Stream, r: Room, pose: u32) -> Result<Vec<Figure>, HandError> {
    let pose = pose % POSES;
    let at = Space::new(r, [100.0, 100.0, 78.0, 98.0][pose as usize], pose == 1);
    let nod = rng.range(-0.012, 0.012);
    let turf = grass(at, rng, if pose == 3 { &[[24.0, 0.4], [78.0, 0.0]] } else { &[[8.0, 0.2], [42.0, -0.6], [80.0, 0.2]] });
    let mut b = Beast::new(at, rng);
    match pose {
        0 | 1 => {
            let step = if pose == 1 { 3.4 } else { 0.0 };
            leg(
                &mut b,
                true,
                &[[31.0, 38.0, 6.0], [32.4 + step, 27.0, 3.8], [30.4 + step, 20.0, 2.4], [32.4 + 1.6 * step, 9.0, 1.8], [33.0 + 2.0 * step, 1.6, 2.2]],
            )?;
            leg(
                &mut b,
                true,
                &[[61.0, 38.0, 5.4], [62.4 - step, 25.0, 3.2], [62.6 - 1.5 * step, 16.0, 2.4], [62.4 - 2.4 * step, 8.0, 1.8], [63.0 - 2.8 * step, 1.6, 2.2]],
            )?;
            wool(&mut b, &BODY, 3.4)?;
            leg(
                &mut b,
                false,
                &[[23.4, 40.0, 7.0], [24.0 - step, 28.0, 4.6], [20.6 - 1.4 * step, 20.0, 2.8], [22.4 - 2.0 * step, 9.0, 2.0], [23.0 - 2.4 * step, 1.6, 2.5]],
            )?;
            leg(
                &mut b,
                false,
                &[[56.0, 40.0, 6.4], [56.0 + step, 26.0, 3.8], [55.4 + 1.6 * step, 16.0, 2.7], [55.4 + 2.2 * step, 8.0, 2.0], [56.0 + 2.6 * step, 1.6, 2.5]],
            )?;
            // The tail, a tuft held out.
            b.limb(&[[18.0, 51.0, 2.6], [13.0, 52.6, 3.0], [9.6, 48.6, 2.6], [9.0, 44.0, 0.4]])?;
            wool(&mut b, &[[55.0, 48.0], [57.6, 60.0], [59.4, 72.0], [62.0, 80.0], [68.0, 80.6], [70.6, 74.0], [70.8, 62.0], [70.0, 50.0], [64.0, 42.0]], 2.5)?;
            head(&mut b, [65.0, 81.0], nod)?;
            curls(&mut b, &[[64.6, 70.0], [63.0, 61.0], [65.6, 54.0]]);
            if pose == 0 {
                curls(&mut b, &[[27.0, 50.0], [35.0, 46.0], [44.0, 51.0], [52.0, 45.0], [30.0, 41.0], [42.0, 40.4], [51.0, 38.6]]);
            } else {
                curls(&mut b, &[[23.0, 47.0], [60.0, 47.6], [24.0, 40.0]]);
                pack(&mut b)?;
            }
        }
        2 => {
            // Lying with its legs tucked away under the wool.
            wool(
                &mut b,
                &[
                    [9.0, 12.0],
                    [11.0, 24.0],
                    [20.0, 31.0],
                    [33.0, 33.0],
                    [47.0, 32.6],
                    [59.0, 31.0],
                    [68.0, 24.0],
                    [69.0, 13.0],
                    [62.0, 5.6],
                    [40.0, 3.6],
                    [18.0, 4.6],
                ],
                3.6,
            )?;
            b.limb(&[[12.0, 24.0, 2.6], [7.0, 25.0, 2.8], [4.4, 21.0, 2.4], [4.0, 17.0, 0.4]])?;
            wool(&mut b, &[[56.0, 24.0], [59.0, 36.0], [61.0, 48.0], [64.0, 56.0], [70.0, 56.6], [72.4, 50.0], [72.6, 38.0], [71.6, 26.0], [65.0, 18.0]], 2.5)?;
            head(&mut b, [67.0, 57.0], nod)?;
            b.limb(&[[60.0, 5.0, 3.2], [70.0, 3.0, 2.6], [77.0, 2.6, 2.4], [80.0, 2.6, 1.0]])?;
            b.limb(&[[20.0, 4.0, 3.2], [30.0, 2.6, 2.6], [38.0, 2.4, 2.2]])?;
            curls(
                &mut b,
                &[[20.0, 24.0], [30.0, 27.0], [40.0, 22.0], [50.0, 26.0], [26.0, 15.0], [38.0, 12.0], [52.0, 14.0], [66.0, 45.0], [65.0, 36.0], [66.0, 28.0]],
            );
        }
        _ => facing(&mut b)?,
    }
    let mut out = b.done(4.4)?;
    out.push(turf);
    Ok(out)
}

/// Face to face: a round of wool, a column of a neck, a doubtful look.
fn facing(b: &mut Beast<'_>) -> Result<(), HandError> {
    for x in [42.0, 58.0] {
        b.far_limb(&[[x, 34.0, 5.0], [x, 16.0, 2.6], [x, 1.8, 2.4]])?;
    }
    wool(
        b,
        &[[31.0, 40.0], [33.0, 52.0], [42.0, 58.0], [50.0, 59.0], [58.0, 58.0], [67.0, 52.0], [69.0, 40.0], [64.0, 30.0], [50.0, 27.0], [36.0, 30.0]],
        3.6,
    )?;
    for x in [39.0, 61.0] {
        b.limb(&[[x, 36.0, 6.4], [x, 23.0, 3.9], [x, 13.0, 2.6], [x, 1.8, 2.7]])?;
        b.mark(&[[x, 3.6], [x, 0.6]], FINE);
    }
    wool(b, &[[41.6, 48.0], [43.4, 60.0], [44.4, 72.0], [50.0, 76.0], [55.6, 72.0], [56.6, 60.0], [58.4, 48.0], [50.0, 40.0]], 2.5)?;
    for s in [-1.0, 1.0] {
        b.limb(&[[50.0 + 4.4 * s, 81.0, 1.7], [50.0 + 7.6 * s, 86.6, 2.1], [50.0 + 7.6 * s, 92.0, 1.5], [50.0 + 5.4 * s, 95.6, 0.2]])?;
    }
    b.mass(&[[43.4, 78.0], [45.0, 83.0], [50.0, 84.6], [55.0, 83.0], [56.6, 78.0], [55.0, 71.6], [53.6, 67.0], [50.0, 65.4], [46.4, 67.0], [45.0, 71.6]])?;
    // The topknot, the muzzle, the eyes set wide.
    wool(b, &[[46.0, 82.0], [50.0, 86.0], [54.0, 82.0], [50.0, 80.0]], 1.9)?;
    b.mark(&[[45.4, 70.6], [50.0, 73.0], [54.6, 70.6]], FINE);
    b.mark(&[[50.0, 69.6], [50.0, 68.0]], FINE);
    b.mark(&[[47.6, 67.4], [50.0, 68.2], [52.8, 67.0]], 0.55);
    for s in [-1.0, 1.0] {
        b.spot([50.0 + 4.6 * s, 77.0], 1.15, 1.05)?;
        b.mark(&[[50.0 + 2.8 * s, 78.8], [50.0 + 4.8 * s, 79.2], [50.0 + 6.4 * s, 78.2]], 0.6);
        b.spot([50.0 + 1.3 * s, 70.6], 0.6, 0.5)?;
    }
    curls(b, &[[40.0, 50.0], [60.0, 50.0], [37.0, 42.0], [50.0, 37.0], [63.0, 42.0], [44.0, 33.0], [56.0, 33.0], [50.0, 60.0], [48.0, 52.0]]);
    Ok(())
}

/// A striped blanket over its back with two bundles tied on, and tassels on its harness.
fn pack(b: &mut Beast<'_>) -> Result<(), HandError> {
    let at = b.at;
    let cloth = at.path(&[[28.0, 60.0], [40.0, 61.6], [54.0, 60.0], [56.0, 38.0], [41.0, 36.4], [26.6, 38.0]]);
    let body = poly(&cloth)?;
    let stripe = |y: f64, up: f64| poly(&at.path(&[[27.4, y], [41.0, y - 1.2], [55.4, y], [55.2, y + up], [41.0, y + up - 1.2], [27.6, y + up]]));
    let mut lines = vec![line(closed(&cloth), 0.6, Nib::Edge)];
    for k in 0..8 {
        let q = lerp([27.4, 37.6], [55.4, 37.6], f64::from(k) / 7.0);
        lines.push(line(at.path(&[[q[0], q[1] - 0.6], [q[0], q[1] - 4.0]]), OUTLINE, Nib::Stroke));
    }
    let zigzag: Vec<V> = (0..=10).map(|k| [27.6 + 2.76 * f64::from(k), if k % 2 == 0 { 44.4 } else { 47.0 }]).collect();
    lines.push(line(at.path(&zigzag), FINE, Nib::Edge));
    b.over.push(Figure {
        body: Some(body.clone()),
        faces: vec![(Tone::Pale, body), (Tone::Roof, stripe(39.6, 3.4)?), (Tone::Roof, stripe(49.0, 3.4)?)],
        lines,
        pressed: Vec::new(),
    });
    b.laid(&[], &[&[[29.0, 58.0], [30.0, 66.0], [40.0, 68.4], [51.0, 67.0], [53.6, 59.0], [47.0, 54.0], [35.0, 54.0]]], 2.6)?;
    for x in [36.0, 46.0] {
        b.over_mark(&[[x, 68.0], [x + 0.8, 61.0], [x, 54.4]], 0.5);
    }
    let strap = smooth(&[[58.4, 59.6], [64.6, 57.6], [71.6, 59.0]], 5);
    b.over_mark(&strap, 0.8);
    for q in [[61.0, 58.2], [65.0, 57.4], [69.0, 58.0]] {
        b.over_mark(&[q, [q[0], q[1] - 4.4]], 0.6);
    }
    Ok(())
}
