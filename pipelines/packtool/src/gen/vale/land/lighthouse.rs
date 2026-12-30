//! A lighthouse: tall and slim on its rock, its light over the sea; old and squat, a fire on its top; one with a cottage on
//! a low cape; and one on a high crag among breakers.

use super::super::form::{Space, smooth};
use super::super::{Figure, Line, Nib, Room, Tone, line, poly};
use super::stone::{battlement, block, courses, opening, rock, tower};
use super::{FINE, POSES, grass};
use crate::hand::{HandError, V, lerp};
use crate::rng::Stream;

/// The gallery and the lantern on top of a tower at `[x, y]`, `half` as broad each way, under a cap.
fn lantern(at: Space, [x, y]: V, half: f64) -> Result<Vec<Figure>, HandError> {
    let h = half;
    let s = if at.flip { -1.0 } else { 1.0 };
    let mut out = vec![
        block(at, &[[x - 1.5 * h, y], [x - 1.5 * h, y + 0.5 * h], [x + 1.5 * h, y + 0.5 * h], [x + 1.5 * h, y]], None, None)?,
        block(at, &[[x - 0.86 * h, y + 0.5 * h], [x - 0.86 * h, y + 2.4 * h], [x + 0.86 * h, y + 2.4 * h], [x + 0.86 * h, y + 0.5 * h]], None, None)?,
    ];
    // The light behind its panes; the rail before them.
    let mut lines: Vec<Line> = [-0.3, 0.3].iter().map(|&t| line(at.path(&[[x + t * h, y + 0.6 * h], [x + t * h, y + 2.3 * h]]), 0.34, Nib::Edge)).collect();
    lines.push(line(at.path(&[[x - 1.5 * h, y + 1.2 * h], [x + 1.5 * h, y + 1.2 * h]]), FINE, Nib::Edge));
    lines.extend([-1.5, -1.1, 1.1, 1.5].iter().map(|&t| line(at.path(&[[x + t * h, y + 0.5 * h], [x + t * h, y + 1.2 * h]]), FINE, Nib::Edge)));
    out.push(Figure { lines, ..Figure::default() });
    let cap = [
        vec![[x - 1.16 * h, y + 2.4 * h]],
        smooth(&[[x - 1.0 * h, y + 2.5 * h], [x - 0.66 * h, y + 3.4 * h], [x, y + 4.0 * h], [x + 0.66 * h, y + 3.4 * h], [x + 1.0 * h, y + 2.5 * h]], 4),
        vec![[x + 1.16 * h, y + 2.4 * h]],
    ]
    .concat();
    out.push(block(at, &cap, Some(Tone::Roof), Some([[x + 0.3 * h * s, y + 2.4 * h], [x + 0.1 * h * s, y + 4.0 * h]]))?);
    out.push(Figure { lines: vec![line(at.path(&[[x, y + 4.0 * h], [x, y + 5.0 * h]]), 0.6, Nib::Edge)], ..Figure::default() });
    Ok(out)
}

/// Rays of light out from `[x, y]` to both sides or, `one`, to one.
fn rays(at: Space, [x, y]: V, one: bool, long: f64) -> Figure {
    let mut lines = Vec::new();
    for s in if one { vec![1.0] } else { vec![-1.0, 1.0] } {
        for (turn, from, to) in [(0.0, 0.34, 1.0), (0.26, 0.36, 0.86), (-0.24, 0.36, 0.86), (0.52, 0.4, 0.66), (-0.46, 0.4, 0.66)] {
            let q = |t: f64| [x + s * long * t, y + long * t * turn];
            lines.push(line(at.path(&[q(from), q(to)]), 0.5, Nib::Stroke));
        }
    }
    Figure { lines, ..Figure::default() }
}

/// Breakers at the foot of a rock: short curling strokes from `x0` to `x1` at `y`.
fn surf(at: Space, rng: &mut Stream, [x0, x1]: V, y: f64) -> Figure {
    let mut lines = Vec::new();
    let mut x = x0;
    while x < x1 {
        let long = rng.range(9.0, 14.0);
        let up = rng.range(1.6, 3.0);
        lines.push(line(at.path(&smooth(&[[x, y], [x + 0.4 * long, y + up], [x + 0.8 * long, y + 0.4 * up], [x + long, y + 0.9 * up]], 4)), 0.6, Nib::Stroke));
        lines.push(line(at.path(&smooth(&[[x + 3.0, y - 3.6], [x + 0.5 * long + 3.0, y - 3.0], [x + long, y - 3.8]], 4)), FINE, Nib::Stroke));
        x += long + rng.range(1.0, 4.0);
    }
    Figure { lines, ..Figure::default() }
}

/// The lighthouse in its `shape` (0 to [`POSES`] − 1).
pub(in super::super) fn lighthouse(rng: &mut Stream, r: Room, shape: u32) -> Result<Vec<Figure>, HandError> {
    let shape = shape % POSES;
    let at = Space::new(r, 150.0, shape == 2);
    let mut out = Vec::new();
    match shape {
        0 => {
            out.push(rays(at, [50.0, 121.0], false, 44.0));
            out.push(rock(
                at,
                &[[12.0, 0.0], [16.0, 9.0], [25.0, 12.0], [29.0, 21.0], [39.0, 25.0], [58.0, 26.0], [68.0, 22.0], [73.0, 13.0], [84.0, 9.0], [89.0, 0.0]],
                &[&[[29.0, 21.0], [32.0, 12.0], [29.0, 3.0]], &[[58.0, 25.0], [54.0, 15.0], [58.0, 5.0]], &[[73.0, 13.0], [70.0, 7.0], [73.0, 2.0]]],
            )?);
            out.extend(tower(at, [49.0, 24.0, 12.0], [50.0, 112.0, 7.0], 5)?);
            out.push(opening(at, [48.6, 25.0], 3.2, 11.0)?);
            for y in [65.0, 99.0] {
                out.push(opening(at, [49.0, y], 1.7, 6.0)?);
            }
            out.extend(lantern(at, [50.0, 112.0], 6.2)?);
            out.push(surf(at, rng, [4.0, 88.0], -0.4));
        }
        1 => {
            // Three stages, each narrower, the fire in a bowl, its smoke drifting.
            let drift = rng.range(-2.0, 2.0);
            let smoke = [[52.0, 106.0], [60.0, 116.0], [57.0, 124.0], [66.0 + drift, 131.0], [78.0 + drift, 130.0], [86.0 + drift, 137.0], [96.0, 137.0]];
            let under = [[55.0, 105.0], [66.0, 113.0], [65.0, 121.0], [73.0 + drift, 124.0], [83.0 + drift, 123.0], [90.0 + drift, 130.0], [97.0, 131.0]];
            let (upper, lower) = (smooth(&smoke, 5), smooth(&under, 5));
            let plume: Vec<V> = upper.iter().chain(lower.iter().rev()).copied().collect();
            let body = poly(&at.path(&plume))?;
            out.push(Figure {
                body: Some(body.clone()),
                faces: vec![(Tone::Pale, body)],
                lines: vec![line(at.path(&upper), 0.5, Nib::Stroke), line(at.path(&lower), 0.5, Nib::Stroke)],
                ..Figure::default()
            });
            out.push(rock(
                at,
                &[[8.0, 0.0], [12.0, 8.0], [24.0, 13.0], [48.0, 14.6], [74.0, 13.0], [87.0, 7.6], [93.0, 0.0]],
                &[&[[26.0, 12.6], [28.0, 6.0]], &[[72.0, 12.6], [69.0, 5.0]]],
            )?);
            let stage = |x0: f64, x1: f64, y0: f64, y1: f64, lean: f64| {
                block(at, &[[x0, y0], [x0 + lean, y1], [x1 - lean, y1], [x1, y0]], None, Some([[0.3 * x0 + 0.7 * x1, y0], [0.3 * x0 + 0.7 * x1, y1]]))
            };
            out.push(stage(22.0, 78.0, 12.0, 50.0, 3.0)?);
            out.push(battlement(at, [22.6, 77.4], 50.0, 5)?);
            out.push(stage(32.0, 68.0, 50.0, 78.0, 2.0)?);
            out.push(battlement(at, [31.6, 68.4], 78.0, 5)?);
            out.push(stage(42.0, 60.0, 78.0, 93.0, 1.0)?);
            out.push(block(at, &[[39.0, 93.0], [36.6, 98.0], [65.4, 98.0], [63.0, 93.0]], None, None)?);
            let fire = [[42.0, 98.0], [40.6, 104.0], [45.0, 109.0], [46.0, 104.6], [51.0, 116.0], [54.6, 106.0], [58.6, 110.0], [60.6, 103.0], [59.6, 98.0]];
            out.push(block(at, &fire, Some(Tone::Roof), None)?);
            out.push(opening(at, [44.0, 13.0], 5.0, 15.0)?);
            for q in [[32.0, 34.0], [44.0, 36.0], [56.0, 34.0], [46.0, 60.0], [54.0, 60.0]] {
                out.push(opening(at, q, 1.8, 6.0)?);
            }
            out.push(courses(at, rng, [[60.0, 75.0], [15.0, 47.0]], 7));
            out.push(courses(at, rng, [[25.0, 38.0], [17.0, 31.0]], 3));
            out.push(courses(at, rng, [[56.0, 67.0], [52.0, 76.0]], 5));
        }
        2 => {
            out.push(rays(at, [66.0, 100.0], false, 32.0));
            // The cape rises to its end; a cottage in the lee.
            out.push(rock(
                at,
                &[[2.0, 0.0], [6.0, 5.0], [24.0, 8.0], [44.0, 14.0], [60.0, 18.0], [80.0, 18.6], [88.0, 13.0], [92.0, 5.0], [96.0, 0.0]],
                &[&[[80.0, 18.0], [77.0, 10.0], [80.0, 3.0]], &[[60.0, 13.0], [63.0, 7.0]], &[[88.0, 12.6], [86.0, 6.0]]],
            )?);
            out.extend(tower(at, [66.0, 17.0, 11.0], [66.0, 91.0, 7.4], 3)?);
            out.push(opening(at, [66.0, 18.0], 3.0, 11.0)?);
            out.push(opening(at, [66.0, 73.0], 1.8, 6.4)?);
            out.extend(lantern(at, [66.0, 91.0], 6.4)?);
            let front = if at.flip { [[18.0, 9.0], [18.0, 27.0]] } else { [[43.0, 9.0], [43.0, 27.0]] };
            out.push(block(at, &[[18.0, 7.0], [18.0, 27.0], [50.0, 27.0], [50.0, 13.0]], None, Some(front))?);
            out.push(block(at, &[[14.0, 25.0], [21.0, 40.0], [48.0, 40.0], [54.0, 25.0]], Some(Tone::Roof), None)?);
            out.push(block(at, &[[25.0, 38.0], [25.0, 47.0], [30.0, 47.0], [30.0, 38.0]], None, None)?);
            out.push(opening(at, [37.0, 11.0], 2.6, 10.0)?);
            out.push(opening(at, [26.0, 15.0], 2.0, 6.0)?);
            out.push(grass(at, rng, &[[10.0, 6.4], [52.0, 15.0]]));
            out.push(surf(at, rng, [50.0, 92.0], -0.6));
        }
        _ => {
            out.push(rays(at, [47.0, 124.0], true, 52.0));
            out.push(rock(
                at,
                &[
                    [16.0, 0.0],
                    [19.0, 14.0],
                    [15.0, 24.0],
                    [23.0, 37.0],
                    [26.0, 52.0],
                    [35.0, 60.0],
                    [58.0, 61.0],
                    [66.0, 54.0],
                    [66.0, 41.0],
                    [75.0, 31.0],
                    [74.0, 17.0],
                    [83.0, 8.0],
                    [87.0, 0.0],
                ],
                &[
                    &[[35.0, 59.0], [38.0, 46.0], [33.0, 34.0], [36.0, 20.0], [32.0, 6.0]],
                    &[[58.0, 60.0], [54.0, 48.0], [59.0, 36.0], [55.0, 24.0], [60.0, 8.0]],
                    &[[46.0, 34.0], [44.0, 24.0], [47.0, 14.0]],
                    &[[74.0, 18.0], [70.0, 10.0], [73.0, 3.0]],
                    &[[23.0, 36.0], [28.0, 28.0]],
                ],
            )?);
            // A needle of rock beside it.
            out.push(rock(at, &[[84.0, 0.0], [86.0, 10.0], [90.0, 19.0], [94.0, 9.0], [97.0, 0.0]], &[&[[90.0, 18.0], [91.0, 8.0]]])?);
            out.extend(tower(at, [46.6, 59.0, 9.6], [47.0, 116.0, 6.6], 0)?);
            out.push(courses(at, rng, [[48.6, 56.0], [62.0, 114.0]], 9));
            out.push(opening(at, [46.4, 60.0], 2.8, 10.0)?);
            out.push(opening(at, [46.8, 82.0], 1.7, 6.0)?);
            out.push(opening(at, [47.0, 99.0], 1.6, 6.0)?);
            out.extend(lantern(at, [47.0, 116.0], 6.0)?);
            // The steps cut up to its door.
            let steps: Vec<Line> = (0..7)
                .map(|k| lerp([64.0, 30.0], [50.0, 58.0], f64::from(k) / 6.0))
                .map(|q| line(at.path(&[q, [q[0] + 4.6, q[1] - 0.6]]), 0.55, Nib::Edge))
                .collect();
            out.push(Figure { lines: steps, ..Figure::default() });
            out.push(surf(at, rng, [6.0, 90.0], 0.0));
        }
    }
    Ok(out)
}
