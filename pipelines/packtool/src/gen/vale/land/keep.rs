//! A tall keep with two towers: round ones with pointed roofs before its corners; square turrets that rise from its own; on a
//! crag, one tower high and one low; and behind a gate between its towers, under a steep roof.

use super::super::form::Space;
use super::super::{Figure, Line, Nib, Room, Tone, line};
use super::POSES;
use super::stone::{battlement, block, courses, opening, rock, tower};
use crate::hand::{HandError, V, lerp};
use crate::rng::Stream;

/// A square tower or the keep itself from `x0` to `x1`, `y0` up to `y1`, its right side dark, battlements on it.
fn square(at: Space, [x0, x1]: V, [y0, y1]: V, merlons: u32) -> Result<Vec<Figure>, HandError> {
    let s = if at.flip { 0.24 } else { 0.76 };
    let x = x0 + (x1 - x0) * s;
    let out = 0.05 * (x1 - x0);
    Ok(vec![block(at, &[[x0, y0], [x0, y1], [x1, y1], [x1, y0]], None, Some([[x, y0], [x, y1]]))?, battlement(at, [x0 - out, x1 + out], y1, merlons)?])
}

/// A round tower about `x`, `half` broad each way, from `y0` to `y1`, its head wider, under a pointed roof `high` units high.
fn round(at: Space, [x, half]: V, [y0, y1]: V, high: f64) -> Result<Vec<Figure>, HandError> {
    let mut out = tower(at, [x, y0, 1.04 * half], [x, y1, half], 0)?;
    let head = 1.2 * half;
    let s = if at.flip { -1.0 } else { 1.0 };
    let edge = |t: f64| Some([[x + t * s * head, y1], [x + t * s * head, y1 + 8.0]]);
    out.push(block(at, &[[x - head, y1], [x - head, y1 + 8.0], [x + head, y1 + 8.0], [x + head, y1]], None, edge(0.24))?);
    let eave = 1.42 * half;
    out.push(block(at, &[[x - eave, y1 + 7.0], [x, y1 + 7.0 + high], [x + eave, y1 + 7.0]], Some(Tone::Roof), None)?);
    Ok(out)
}

/// A flag on a pole at `q`, blown to the right.
fn flag(at: Space, [x, y]: V) -> Result<Vec<Figure>, HandError> {
    let pole = Figure { lines: vec![line(at.path(&[[x, y], [x, y + 13.0]]), 0.46, Nib::Edge)], ..Figure::default() };
    Ok(vec![pole, block(at, &[[x, y + 7.4], [x, y + 13.0], [x + 9.0, y + 10.2]], Some(Tone::Roof), None)?])
}

/// The keep in its `shape` (0 to [`POSES`] − 1).
pub(in super::super) fn keep(rng: &mut Stream, r: Room, shape: u32) -> Result<Vec<Figure>, HandError> {
    let shape = shape % POSES;
    let at = Space::new(r, 138.0, shape == 2);
    let mut out = Vec::new();
    let slits = |out: &mut Vec<Figure>, places: &[V]| -> Result<(), HandError> {
        for &q in places {
            out.push(opening(at, q, 1.7, 7.0)?);
        }
        Ok(())
    };
    match shape {
        0 => {
            out.extend(flag(at, [50.0, 118.0])?);
            out.extend(square(at, [26.0, 74.0], [2.0, 112.0], 5)?);
            slits(&mut out, &[[44.0, 88.0], [56.0, 88.0], [44.0, 62.0], [56.0, 62.0]])?;
            out.push(courses(at, rng, [[29.0, 41.0], [34.0, 108.0]], 6));
            out.push(courses(at, rng, [[38.0, 62.0], [70.0, 86.0]], 2));
            out.push(opening(at, [50.0, 2.0], 7.0, 24.0)?);
            for x in [19.0, 81.0] {
                out.extend(round(at, [x, 11.6], [0.0, 74.0], 32.0)?);
                slits(&mut out, &[[x - 1.6, 56.0], [x - 1.6, 28.0]])?;
            }
            out.push(courses(at, rng, [[8.4, 15.6], [8.0, 70.0]], 4));
            out.push(courses(at, rng, [[70.4, 77.6], [8.0, 70.0]], 4));
        }
        1 => {
            for x in [24.0, 76.0] {
                out.extend(square(at, [x - 9.6, x + 9.6], [60.0, 118.0], 3)?);
                slits(&mut out, &[[x - 1.4, 101.0]])?;
            }
            out.extend(flag(at, [24.0, 124.0])?);
            out.extend(square(at, [12.0, 88.0], [2.0, 92.0], 7)?);
            // Flat piers up its face, and the stair to a door above the ground.
            for x in [29.0, 50.0, 71.0] {
                out.push(block(at, &[[x - 2.6, 2.0], [x - 2.6, 86.0], [x + 2.6, 86.0], [x + 2.6, 2.0]], None, None)?);
            }
            slits(&mut out, &[[20.6, 66.0], [39.4, 66.0], [60.4, 66.0], [20.6, 40.0], [60.4, 40.0]])?;
            out.push(opening(at, [39.6, 26.0], 4.6, 17.0)?);
            let stair =
                [[14.0, 0.0], [14.0, 5.0], [20.0, 5.0], [20.0, 11.0], [26.0, 11.0], [26.0, 17.0], [32.0, 17.0], [32.0, 24.0], [45.6, 24.0], [45.6, 0.0]];
            out.push(block(at, &stair, None, None)?);
            out.push(courses(at, rng, [[53.0, 68.0], [8.0, 38.0]], 3));
            out.push(courses(at, rng, [[13.0, 26.0], [49.0, 64.0]], 2));
            out.push(courses(at, rng, [[32.0, 47.0], [75.0, 85.0]], 2));
            out.push(courses(at, rng, [[53.0, 68.0], [50.0, 64.0]], 1));
        }
        2 => {
            // The high tower behind, the crag before the keep's foot.
            out.extend(round(at, [27.0, 9.6], [30.0, 92.0], 32.0)?);
            slits(&mut out, &[[25.6, 74.0]])?;
            out.extend(square(at, [34.0, 74.0], [20.0, 100.0], 4)?);
            slits(&mut out, &[[46.0, 82.0], [58.0, 82.0], [46.0, 60.0], [58.0, 60.0]])?;
            out.push(courses(at, rng, [[36.0, 45.0], [42.0, 58.0]], 2));
            out.push(courses(at, rng, [[36.0, 60.0], [69.0, 80.0]], 2));
            out.push(courses(at, rng, [[36.0, 60.0], [91.0, 98.0]], 1));
            out.push(opening(at, [50.0, 33.0], 5.0, 17.0)?);
            out.extend(square(at, [71.0, 91.0], [18.0, 66.0], 3)?);
            slits(&mut out, &[[79.6, 48.0]])?;
            out.extend(flag(at, [54.0, 106.0])?);
            out.push(rock(
                at,
                &[
                    [2.0, 0.0],
                    [6.0, 14.0],
                    [12.0, 20.0],
                    [16.0, 32.0],
                    [28.0, 36.0],
                    [44.0, 33.0],
                    [58.0, 34.0],
                    [68.0, 28.0],
                    [82.0, 30.0],
                    [92.0, 22.0],
                    [94.0, 12.0],
                    [99.0, 0.0],
                ],
                &[
                    &[[16.0, 31.0], [20.0, 20.0], [17.0, 8.0]],
                    &[[34.0, 33.0], [31.0, 22.0], [35.0, 12.0], [32.0, 3.0]],
                    &[[68.0, 27.0], [71.0, 17.0], [67.0, 8.0]],
                    &[[92.0, 21.0], [87.0, 12.0], [89.0, 4.0]],
                ],
            )?);
            let steps: Vec<Line> = (0..6)
                .map(|k| lerp([58.0, 6.0], [47.0, 31.0], f64::from(k) / 5.0))
                .map(|q| line(at.path(&[q, [q[0] + 6.4, q[1] - 0.6]]), 0.5, Nib::Edge))
                .collect();
            out.push(Figure { lines: steps, ..Figure::default() });
        }
        _ => {
            // The keep behind, its roof steep between two gables' chimneys.
            out.push(block(at, &[[33.0, 100.0], [33.0, 119.0], [39.0, 119.0], [39.0, 100.0]], None, None)?);
            out.push(block(at, &[[26.0, 92.0], [36.0, 116.0], [64.0, 116.0], [74.0, 92.0]], Some(Tone::Roof), None)?);
            out.push(block(at, &[[29.0, 20.0], [29.0, 93.0], [71.0, 93.0], [71.0, 20.0]], None, Some([[61.0, 20.0], [61.0, 93.0]]))?);
            slits(&mut out, &[[40.0, 76.0], [50.0, 76.0], [57.6, 76.0], [45.0, 54.0], [55.0, 54.0]])?;
            out.push(courses(at, rng, [[31.0, 59.0], [63.0, 74.0]], 2));
            out.push(courses(at, rng, [[31.0, 59.0], [85.0, 92.0]], 1));
            out.push(courses(at, rng, [[31.0, 43.0], [43.0, 60.0]], 2));
            for x in [17.0, 83.0] {
                out.extend(square(at, [x - 11.6, x + 11.6], [0.0, 64.0], 3)?);
                slits(&mut out, &[[x - 2.0, 45.0], [x - 2.0, 22.0]])?;
            }
            out.extend(square(at, [28.6, 71.4], [0.0, 36.0], 5)?);
            out.push(opening(at, [50.0, 0.0], 8.0, 24.0)?);
            out.push(courses(at, rng, [[31.0, 42.0], [4.0, 34.0]], 3));
            for x in [7.0, 73.0] {
                out.push(courses(at, rng, [[x, x + 13.0], [4.0, 20.0]], 2));
                out.push(courses(at, rng, [[x, x + 13.0], [30.0, 43.0]], 2));
                out.push(courses(at, rng, [[x, x + 13.0], [53.0, 63.0]], 1));
            }
            out.extend(flag(at, [17.0, 70.0])?);
        }
    }
    Ok(out)
}
