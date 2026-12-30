//! A ruined row of arches, as of an old water channel across a valley: its face to the viewer, a little of its top and of each
//! pier's right side seen, the stone broken off along a ragged edge. Five arches falling away to the right; two storeys, half of the
//! upper one gone; a row with a gap in it, stumps standing there; and one that runs away from the viewer.

use fantasymapcraft_geom::{BoolOp, MultiPolygon};

use super::super::form::Space;
use super::super::{Figure, Nib, Room, Tone, line, poly};
use super::{POSES, grass, outlined};
use crate::hand::{HandError, V, add, combine, sub, union_all};
use crate::rng::Stream;
use fantasymapcraft_base::canon::canon_sin_cos;

/// How the row lies on the page: straight across, or drawing together to a point as it runs away.
#[derive(Clone, Copy)]
struct Row {
    at: Space,
    away: bool,
}

impl Row {
    fn to(self, [x, y]: V) -> V {
        if !self.away {
            return self.at.to([x, y]);
        }
        // Its far end is less than half as large, and stands higher on the page.
        let near = 1.0 / (1.0 + 1.3 * x / 100.0);
        self.at.to([2.0 + 96.0 * x / 100.0 * 2.3 * near, 1.0 + 24.0 * (1.0 - near) / 0.565 * 0.55 + y * near])
    }

    fn region(self, ring: &[V]) -> Result<MultiPolygon, HandError> {
        // Its long edges cut short, so that they bend as the row draws together.
        poly(&ring.iter().map(|&q| self.to(q)).collect::<Vec<V>>())
    }

    /// The opening of an arch about `x`, `half` broad each way, from `foot` up to where it springs and round.
    fn arch(self, x: f64, half: f64, [foot, spring]: V) -> Result<MultiPolygon, HandError> {
        let round = (0..=14).map(|k| canon_sin_cos(0.5 * f64::from(k) / 14.0)).map(|(s, c)| [x + half * c, spring + half * s]);
        self.region(&[[x + half, foot]].into_iter().chain(round).chain([[x - half, foot]]).collect::<Vec<V>>())
    }

    /// The masonry `face`, `deep` units thick to the right and up the page: its sides and its top, then its face, with courses
    /// and the wedges round each of `arches`.
    fn built(self, rng: &mut Stream, face: &MultiPolygon, deep: V, arches: &[[f64; 3]], courses: &[[f64; 3]]) -> Result<Vec<Figure>, HandError> {
        let by = [deep[0] * self.at.unit, -deep[1] * self.at.unit];
        let (mut top, mut side) = (Vec::new(), Vec::new());
        for ring in face.rings() {
            let points: Vec<V> = ring.points().iter().map(|&p| crate::hand::v(p)).collect();
            for (i, &a) in points.iter().enumerate() {
                let b = points[(i + 1) % points.len()];
                let d = sub(b, a);
                let quad = [a, b, add(b, by), add(a, by)];
                // Level enough to be walked on, or standing.
                if a != b && (d[0] * by[1] - d[1] * by[0]).abs() > 1.0 {
                    if d[0].abs() > 1.2 * d[1].abs() { top.push(poly(&quad)?) } else { side.push(poly(&quad)?) }
                }
            }
        }
        let (top, side) = (union_all(top)?, union_all(side)?);
        let (top, side) = (combine(&top, face, BoolOp::Difference)?, combine(&side, face, BoolOp::Difference)?);
        let back = union_all([top, side.clone()])?;
        let mut out = vec![Figure {
            body: Some(back.clone()),
            faces: vec![(Tone::Pale, back.clone()), (Tone::Dark, side)],
            lines: outlined(&back, 0.34, 0.34),
            pressed: Vec::new(),
        }];
        let mut lines = outlined(face, 0.42, 0.62);
        // The wedges round an arch, and stones showing.
        for &[x, half, spring] in arches {
            for k in 0..7 {
                let (s, c) = canon_sin_cos(0.5 * (f64::from(k) + 0.5 + rng.range(-0.1, 0.1)) / 7.0);
                let q = |out: f64| self.to([x + half * out * c, spring + half * out * s]);
                lines.push(line(vec![q(1.06), q(1.32)], 0.34, Nib::Texture));
            }
        }
        for &[x, y, long] in courses {
            let y = y + rng.range(-0.6, 0.6);
            lines.push(line(vec![self.to([x, y]), self.to([x + long * rng.range(0.7, 1.1), y])], 0.36, Nib::Texture));
        }
        out.push(Figure { body: Some(face.clone()), faces: vec![(Tone::Pale, face.clone())], lines, pressed: Vec::new() });
        Ok(out)
    }
}

/// The wall under `edge` (from its left end to its right) down to the ground, without its `arches` (middle, half breadth, spring).
fn wall(row: Row, edge: &[V], arches: &[[f64; 3]], foot: f64) -> Result<MultiPolygon, HandError> {
    let (first, last) = (edge.first().copied().unwrap_or([0.0; 2]), edge.last().copied().unwrap_or([0.0; 2]));
    let mut face = row.region(&edge.iter().copied().chain([[last[0], foot], [first[0], foot]]).collect::<Vec<V>>())?;
    for &[x, half, spring] in arches {
        face = combine(&face, &row.arch(x, half, [foot - 2.0, spring])?, BoolOp::Difference)?;
    }
    Ok(face)
}

/// `edge`, broken off anew each time.
fn ragged(rng: &mut Stream, edge: &[V]) -> Vec<V> {
    edge.iter().map(|q| [q[0], q[1] + rng.range(-0.7, 0.7)]).collect()
}

/// Fallen blocks at `places`, each so many units large.
fn rubble(at: Space, rng: &mut Stream, places: &[[f64; 3]]) -> Result<Vec<Figure>, HandError> {
    let mut out = Vec::new();
    for &[x, y, size] in places {
        let (w, h, tilt) = (size * rng.range(0.9, 1.15), 0.62 * size * rng.range(0.9, 1.1), size * rng.range(-0.12, 0.2));
        let front = [[x, y], [x, y + h], [x + w, y + h + tilt], [x + w, y + 0.5 * tilt]];
        let side = [front[3], front[2], [x + 1.4 * w, y + 1.2 * h + tilt], [x + 1.4 * w, y + 0.3 * h + tilt]];
        out.push(super::stone::block(at, &side, Some(Tone::Dark), None)?);
        out.push(super::stone::block(at, &front, None, None)?);
    }
    Ok(out)
}

/// The arches in their `shape` (0 to [`POSES`] − 1).
pub(in super::super) fn arches(rng: &mut Stream, r: Room, shape: u32) -> Result<Vec<Figure>, HandError> {
    let shape = shape % POSES;
    let at = Space::new(r, 46.0, false);
    let row = Row { at, away: shape == 3 };
    let mut out = Vec::new();
    match shape {
        0 => {
            let edge = ragged(
                rng,
                &[
                    [2.0, 37.0],
                    [30.0, 37.6],
                    [55.0, 37.2],
                    [57.0, 34.6],
                    [61.0, 35.0],
                    [62.6, 31.4],
                    [66.0, 30.8],
                    [68.0, 26.6],
                    [71.4, 25.6],
                    [73.0, 20.4],
                    [76.6, 19.4],
                    [78.0, 13.0],
                ],
            );
            let arches = [[13.0, 6.2, 20.0], [31.0, 6.2, 20.0], [49.0, 6.2, 20.0], [67.0, 6.2, 17.4]];
            let mut face = wall(row, &edge, &arches[..3], 0.0)?;
            // The fourth has lost its crown: only its left springer stands.
            face = combine(&face, &row.region(&[[60.8, -2.0], [60.8, 20.0], [63.4, 25.4], [68.0, 28.4], [80.0, 40.0], [80.0, -2.0]])?, BoolOp::Difference)?;
            let stump = row.region(&ragged(rng, &[[73.0, 0.0], [73.2, 14.0], [75.0, 17.0], [77.4, 15.0], [79.6, 15.6], [80.0, 0.0]]))?;
            let courses = [
                [4.0, 31.0, 5.0],
                [21.0, 33.6, 6.0],
                [38.0, 32.0, 5.0],
                [55.6, 30.0, 4.0],
                [3.4, 12.0, 3.0],
                [20.6, 9.0, 3.4],
                [38.6, 14.0, 3.4],
                [57.0, 10.0, 3.0],
                [57.2, 18.0, 3.0],
            ];
            out.extend(row.built(rng, &stump, [3.0, 1.4], &[], &[[74.4, 6.0, 3.0]])?);
            out.extend(row.built(rng, &face, [3.0, 1.4], &arches[..3], &courses)?);
            out.extend(rubble(at, rng, &[[64.0, 0.0, 4.6], [84.0, 0.4, 5.0], [91.0, -0.6, 3.6]])?);
            out.push(grass(at, rng, &[[2.0, -0.4], [40.0, -0.8], [96.0, 0.0]]));
        }
        1 => {
            let lower = [[14.0, 7.6, 11.0], [36.0, 7.6, 11.0], [58.0, 7.6, 11.0], [80.0, 7.6, 11.0]];
            let upper = [[10.4, 3.6, 32.0], [21.4, 3.6, 32.0], [32.4, 3.6, 32.0]];
            let top = ragged(rng, &[[3.0, 43.0], [24.0, 43.4], [34.0, 43.0], [36.0, 40.4], [39.0, 40.8], [40.4, 36.0], [42.6, 34.6], [43.4, 26.0]]);
            let mut storey = wall(row, &top, &upper, 22.0)?;
            storey = combine(&storey, &row.region(&[[38.6, 21.0], [38.6, 33.0], [41.0, 36.0], [50.0, 36.0], [50.0, 21.0]])?, BoolOp::Difference)?;
            // What is left of the upper storey further on: two stumps.
            let edge =
                ragged(rng, &[[2.0, 24.0], [30.0, 24.4], [60.0, 24.0], [82.0, 24.2], [86.0, 22.0], [90.0, 22.6], [91.6, 17.0], [95.0, 15.4], [95.6, 0.0]]);
            let face = wall(row, &edge, &lower, 0.0)?;
            for (x, high) in [(51.0, 32.0), (70.0, 28.6)] {
                let stump = row.region(&ragged(
                    rng,
                    &[[x, 22.0], [x + 0.2, high - 1.4], [x + 2.0, high], [x + 3.4, high - 2.4], [x + 5.0, high - 2.0], [x + 5.2, 22.0]],
                ))?;
                out.extend(row.built(rng, &stump, [2.6, 1.3], &[], &[])?);
            }
            out.extend(row.built(rng, &storey, [2.6, 1.3], &upper, &[[5.0, 39.6, 4.0], [26.0, 40.6, 4.4], [14.8, 27.0, 2.4]])?);
            let courses = [
                [3.0, 20.6, 5.0],
                [22.4, 21.0, 5.0],
                [45.0, 20.8, 4.0],
                [66.0, 21.2, 5.0],
                [23.4, 7.0, 3.6],
                [45.4, 5.0, 3.4],
                [67.4, 9.0, 3.4],
                [89.6, 11.0, 3.6],
            ];
            out.extend(row.built(rng, &face, [2.6, 1.3], &lower, &courses)?);
            out.extend(rubble(at, rng, &[[34.0, -0.6, 4.2], [55.0, 0.4, 3.4], [97.0, -0.4, 3.0]])?);
            out.push(grass(at, rng, &[[1.4, -0.4], [26.0, -0.8], [76.0, -0.6]]));
        }
        2 => {
            let arches = [[12.4, 6.6, 21.0], [32.0, 6.6, 21.0]];
            let edge = ragged(rng, &[[2.0, 38.0], [14.0, 38.4], [38.0, 38.0], [40.6, 35.0], [43.0, 35.8], [45.2, 30.0], [46.6, 24.0], [46.0, 19.0]]);
            let mut face = wall(row, &edge, &arches, 0.0)?;
            face = combine(&face, &row.region(&[[45.2, -2.0], [45.2, 22.0], [46.6, 27.0], [60.0, 27.0], [60.0, -2.0]])?, BoolOp::Difference)?;
            // The gap's two stumps, and past it one arch still whole between its piers.
            for (x, high) in [(58.0, 14.0), (71.6, 21.0)] {
                let stump = row
                    .region(&ragged(rng, &[[x, 0.0], [x + 0.2, high - 3.0], [x + 2.0, high - 0.6], [x + 4.0, high], [x + 5.6, high - 4.0], [x + 6.0, 0.0]]))?;
                out.extend(row.built(rng, &stump, [2.8, 1.4], &[], &[[x + 1.2, 6.0, 3.0]])?);
            }
            out.extend(row.built(
                rng,
                &face,
                [2.8, 1.4],
                &arches,
                &[[3.4, 33.0, 5.0], [20.0, 34.0, 5.6], [38.0, 31.0, 4.0], [3.2, 13.0, 3.0], [20.6, 8.0, 3.4], [40.4, 12.0, 3.4], [40.2, 20.0, 3.0]],
            )?);
            let far = [[89.0, 4.6, 20.0]];
            let edge = ragged(rng, &[[80.4, 24.0], [81.6, 28.6], [84.0, 31.0], [87.0, 34.6], [92.0, 35.0], [95.0, 32.0], [97.0, 31.4]]);
            let last = wall(row, &edge, &far, 0.0)?;
            out.extend(row.built(rng, &last, [2.4, 1.3], &far, &[[82.0, 10.0, 2.0], [82.2, 22.0, 2.4], [94.0, 26.0, 2.2]])?);
            out.extend(rubble(at, rng, &[[50.0, 0.2, 4.6], [65.6, -0.6, 4.0]])?);
            out.push(grass(at, rng, &[[1.4, -0.4], [27.0, -0.8], [78.0, -0.6]]));
        }
        _ => {
            // Seven arches running away, the third fallen in.
            let arches: Vec<[f64; 3]> = (0..7).map(|k| [8.2 + 14.0 * f64::from(k), 5.0, 23.0]).collect();
            let mut edge: Vec<V> = (0..=8).map(|k| [1.0 + 3.5 * f64::from(k), 37.0]).collect();
            edge.extend([[31.0, 35.0], [32.4, 31.0], [31.8, 27.0]]);
            let near = wall(row, &ragged(rng, &edge), &arches[..2], 0.0)?;
            let near = combine(&near, &row.region(&[[31.2, -2.0], [31.2, 23.0], [32.4, 28.0], [40.0, 28.0], [40.0, -2.0]])?, BoolOp::Difference)?;
            let mut edge = vec![[40.8, 25.0], [41.6, 30.0], [43.2, 33.0], [45.0, 37.0]];
            edge.extend((0..=15).map(|k| [47.0 + 3.4 * f64::from(k), 37.0]));
            edge.push([99.2, 32.0]);
            let far = wall(row, &ragged(rng, &edge), &arches[3..], 0.0)?;
            let far = combine(&far, &row.region(&[[36.0, -2.0], [36.0, 28.0], [40.0, 28.0], [41.2, 23.0], [41.2, -2.0]])?, BoolOp::Difference)?;
            out.extend(row.built(rng, &far, [1.8, 1.0], &arches[3..], &[[43.0, 12.0, 2.0], [57.0, 32.6, 5.0], [72.0, 33.0, 5.0]])?);
            out.extend(row.built(
                rng,
                &near,
                [2.8, 1.4],
                &arches[..2],
                &[[2.0, 32.0, 4.0], [14.0, 33.4, 4.4], [2.0, 10.0, 1.6], [14.4, 14.0, 2.2], [28.4, 10.0, 2.0], [28.2, 20.0, 2.0]],
            )?);
            out.extend(rubble(at, rng, &[[56.0, 3.0, 4.4], [64.0, 5.6, 3.0]])?);
            out.push(grass(at, rng, &[[1.4, 0.0], [44.0, 1.6], [84.0, 10.0]]));
        }
    }
    Ok(out)
}
