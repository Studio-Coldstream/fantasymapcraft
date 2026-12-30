//! A penguin: alone with its chick at its feet, a small group on a floe, one sliding on its belly, one calling with its
//! flippers spread.

use super::super::form::{Space, hoop, smooth};
use super::super::{Figure, Nib, Room, Tone, line, poly};
use super::{Beast, FINE, POSES, seat};
use crate::hand::{HandError, V};
use crate::rng::Stream;

/// One standing in profile: pale in front, dark behind and over the head, a patch at its cheek.
fn standing(at: Space, rng: &mut Stream, chick: bool) -> Result<Vec<Figure>, HandError> {
    let mut b = Beast::new(at, rng);
    // Feet and tail.
    b.far_limb(&[[56.0, 6.0, 3.0], [62.0, 2.6, 2.2], [68.0, 1.6, 1.4]])?;
    b.limb(&[[49.0, 6.0, 3.2], [55.0, 2.4, 2.4], [62.0, 1.4, 1.6]])?;
    b.limb(&[[38.0, 10.0, 3.6], [31.0, 5.0, 2.4], [26.0, 2.6, 0.4]])?;
    b.mass(&BODY)?;
    b.limb(&[[60.0, 81.0, 2.4], [67.0, 80.4, 1.5], [74.0, 77.6, 0.4]])?;
    b.dark(&BACK)?;
    // The cheek, the eye, the line of the bill.
    b.laid(&[], &[&[[50.6, 76.6], [54.0, 77.6], [55.4, 73.6], [54.0, 68.6], [51.6, 70.0]]], 0.8)?;
    b.glance([57.4, 80.6])?;
    b.over_mark(&[[73.0, 77.8], [67.0, 79.4], [62.0, 79.2]], FINE);
    // The near flipper over its side.
    b.dark(&[[44.6, 60.0], [49.4, 60.4], [51.6, 50.0], [50.6, 38.0], [47.0, 27.0], [44.6, 26.0], [43.6, 36.0], [43.0, 48.0]])?;
    if chick {
        b.laid(&[vec![[60.0, 5.0, 5.2], [60.6, 12.0, 5.0], [61.4, 18.6, 4.0]], vec![[62.0, 19.0, 1.4], [66.0, 19.6, 1.0], [68.0, 19.2, 0.3]]], &[], 1.8)?;
        b.dark(&[[58.0, 18.6], [58.4, 22.0], [61.4, 23.4], [64.0, 21.6], [63.6, 20.0], [61.0, 20.6], [60.0, 17.6]])?;
        b.spot([62.6, 19.0], 0.7, 0.7)?;
        b.over_mark(&[[57.0, 13.0], [56.4, 8.0], [58.4, 5.0]], FINE);
    }
    b.done(4.6)
}

const BODY: [V; 17] = [
    [40.0, 4.0],
    [35.0, 16.0],
    [33.6, 32.0],
    [36.0, 48.0],
    [41.6, 61.0],
    [46.6, 70.0],
    [47.0, 79.0],
    [52.0, 85.6],
    [59.0, 85.4],
    [63.0, 80.6],
    [62.6, 73.0],
    [66.0, 62.0],
    [69.6, 46.0],
    [69.6, 28.0],
    [65.0, 12.0],
    [58.0, 4.0],
    [48.0, 2.4],
];
/// The dark of its back, over the head to the bill.
const BACK: [V; 17] = [
    [42.0, 6.0],
    [36.4, 17.0],
    [35.0, 32.0],
    [37.4, 47.6],
    [43.0, 60.4],
    [47.8, 69.6],
    [48.2, 78.6],
    [52.4, 84.4],
    [58.6, 84.2],
    [61.8, 80.6],
    [61.0, 74.0],
    [57.0, 70.4],
    [52.0, 64.0],
    [47.6, 52.0],
    [45.0, 38.0],
    [44.6, 22.0],
    [46.6, 10.0],
];

/// A floe or a drift: a pale shelf from `x0` to `x1`, `deep` units thick, lying at `y`, with its cracks and the water round it.
fn floe(at: Space, rng: &mut Stream, [x0, x1]: V, y: f64, deep: f64) -> Result<Figure, HandError> {
    let across = |t: f64| x0 + (x1 - x0) * t;
    let top = [(0.0, 0.0), (0.12, 3.0), (0.3, 4.4), (0.52, 3.8), (0.74, 4.6), (0.92, 2.6), (1.0, 0.2)].map(|(t, up)| [across(t), y + up]);
    let low = [(0.97, -0.8), (0.86, -1.1), (0.68, -0.8), (0.5, -1.15), (0.3, -0.85), (0.13, -1.05), (0.04, -0.6)].map(|(t, down)| [across(t), y + down * deep]);
    let rim: Vec<V> = low.iter().map(|q| [q[0], q[1] + 0.62 * deep]).collect();
    let ring: Vec<V> = top.iter().chain(&low).copied().collect();
    let side: Vec<V> = [top[6]].iter().chain(&low).chain([top[0]].iter()).chain(rim.iter().rev()).copied().collect();
    let body = poly(&at.path(&ring))?;
    let mut lines = vec![line(super::super::closed(&at.path(&ring)), 0.62, Nib::Edge), line(at.path(&rim), FINE, Nib::Edge)];
    for t in [0.2, 0.42, 0.63, 0.81] {
        let x = across(t + rng.range(-0.02, 0.02));
        lines.push(line(at.path(&[[x, y - 0.4 * deep], [x + 1.0, y - 0.62 * deep], [x - 0.4, y - 0.82 * deep]]), FINE, Nib::Texture));
    }
    // Ripples under it.
    for (a, b, down) in [(0.02, 0.36, 1.7), (0.42, 0.98, 1.9), (0.2, 0.7, 2.5)] {
        let y = y - down * deep;
        lines.push(line(at.path(&smooth(&[[across(a), y + 0.4], [across((a + b) / 2.0), y - 0.6], [across(b), y + 0.4]], 5)), 0.5, Nib::Stroke));
    }
    Ok(Figure { body: Some(body.clone()), faces: vec![(Tone::Pale, body), (Tone::Round(1), poly(&at.path(&side))?)], lines, pressed: Vec::new() })
}

/// The penguin in its `pose` (0 to [`POSES`] − 1).
pub(in super::super) fn penguin(rng: &mut Stream, r: Room, pose: u32) -> Result<Vec<Figure>, HandError> {
    let pose = pose % POSES;
    let at = Space::new(r, [92.0, 78.0, 66.0, 94.0][pose as usize], pose == 1);
    let snow = |rng: &mut Stream, strokes: &[[f64; 3]]| super::sand(at, rng, strokes);
    match pose {
        0 => {
            let ground = snow(rng, &[[14.0, 34.0, 0.4], [40.0, 78.0, -1.6], [72.0, 88.0, 0.6]]);
            let mut out = standing(at, rng, true)?;
            out.push(ground);
            Ok(out)
        }
        1 => {
            let mut out = vec![floe(at, rng, [2.0, 98.0], 8.0, 6.0)?];
            for ([x, y], size, turned) in [([31.0, 11.4], 0.62, false), ([54.0, 11.8], 0.7, false), ([76.0, 10.6], 0.58, true), ([18.0, 8.6], 0.4, false)] {
                let mut own = at.within([x, y], size);
                own.flip = at.flip != turned;
                let mut one = standing(own, rng, false)?;
                one.iter_mut().flat_map(|f| f.lines.iter_mut()).for_each(|l| l.weight *= 0.86);
                out.extend(one);
            }
            Ok(out)
        }
        2 => {
            // Sliding: the whole bird along the snow, pushing with its feet.
            let ground = snow(rng, &[[1.0, 26.0, 2.6], [8.0, 40.0, -0.6], [44.0, 84.0, -1.6], [88.0, 98.0, 0.4]]);
            let mut b = Beast::new(at, rng);
            b.far_limb(&[[62.0, 24.0, 4.0], [66.0, 12.0, 3.2], [73.0, 4.0, 1.0]])?;
            b.limb(&[[18.0, 14.0, 3.0], [11.0, 17.0, 2.2], [5.0, 21.0, 1.6], [3.0, 24.0, 0.8]])?;
            b.limb(&[[19.0, 9.0, 3.0], [11.0, 9.6, 2.3], [4.6, 12.4, 1.7], [2.0, 14.6, 0.8]])?;
            b.mass(&[
                [14.0, 12.0],
                [17.0, 24.0],
                [29.0, 32.6],
                [44.0, 34.6],
                [58.0, 32.0],
                [68.0, 31.0],
                [73.0, 36.0],
                [80.0, 37.6],
                [86.0, 34.0],
                [87.0, 28.0],
                [83.0, 22.0],
                [77.0, 14.0],
                [66.0, 6.0],
                [50.0, 2.0],
                [32.0, 2.0],
                [19.0, 5.0],
            ])?;
            b.limb(&[[85.0, 32.0, 2.5], [91.6, 31.4, 1.6], [98.0, 29.0, 0.4]])?;
            b.dark(&[
                [15.6, 13.0],
                [18.4, 23.6],
                [29.6, 31.4],
                [44.0, 33.2],
                [58.4, 30.6],
                [68.6, 29.6],
                [73.6, 34.6],
                [80.0, 36.2],
                [85.0, 33.4],
                [85.6, 29.0],
                [80.0, 26.6],
                [70.0, 22.0],
                [58.0, 20.4],
                [42.0, 20.0],
                [28.0, 17.0],
            ])?;
            b.laid(&[], &[&[[74.6, 28.4], [75.0, 31.6], [79.0, 31.6], [81.6, 28.6], [78.4, 26.8]]], 0.8)?;
            b.glance([81.6, 33.0])?;
            b.over_mark(&[[97.0, 29.2], [91.0, 30.4], [86.0, 30.2]], FINE);
            b.dark(&[[57.0, 26.0], [61.0, 22.6], [57.0, 14.0], [49.0, 7.0], [42.0, 4.6], [43.6, 10.0], [49.0, 19.0]])?;
            let mut out = b.done(4.6)?;
            // Snow thrown up behind it.
            let flecks = [[[2.0, 30.0], [0.6, 33.0]], [[7.6, 28.6], [6.6, 32.4]], [[12.0, 30.4], [11.6, 34.6]]].map(|p| line(at.path(&p), 0.5, Nib::Stroke));
            out.push(Figure { lines: flecks.into(), ..Figure::default() });
            out.push(ground);
            Ok(out)
        }
        _ => calling(at, rng),
    }
}

/// Facing the viewer, bill to the sky, flippers spread.
fn calling(at: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let ground = super::sand(at, rng, &[[16.0, 36.0, 0.4], [40.0, 66.0, -1.4], [66.0, 86.0, 0.6]]);
    let mut b = Beast::new(at, rng);
    let other = |points: &[V]| -> Vec<V> { points.iter().map(|q| [100.0 - q[0], q[1]]).collect() };
    for s in [-1.0, 1.0] {
        b.limb(&[[50.0 + 8.0 * s, 6.0, 3.6], [50.0 + 10.6 * s, 2.6, 3.0], [50.0 + 13.6 * s, 1.4, 1.6]])?;
    }
    let body = [[37.0, 6.0], [32.0, 20.0], [31.4, 36.0], [35.0, 50.0], [41.0, 60.0], [43.0, 68.0], [45.0, 75.0], [50.0, 78.0]];
    let whole: Vec<V> = body.iter().copied().chain(other(&body[..7]).into_iter().rev()).collect();
    b.mass(&whole)?;
    b.limb(&[[50.6, 75.0, 3.2], [52.0, 83.0, 2.0], [54.4, 91.0, 0.4]])?;
    // Dark at both edges, over the shoulders and the head; the flippers dark.
    let edge = hoop(
        &[
            [38.6, 8.0],
            [33.6, 20.0],
            [33.0, 36.0],
            [36.4, 49.6],
            [42.4, 59.6],
            [44.4, 68.0],
            [46.2, 74.4],
            [50.0, 76.6],
            [50.0, 70.0],
            [47.0, 63.0],
            [42.6, 55.0],
            [38.6, 44.0],
            [36.8, 30.0],
            [37.6, 18.0],
        ],
        4,
    );
    b.dark(&edge)?;
    b.dark(&other(&edge))?;
    let flipper =
        seat(&[[0.0, 3.0], [-9.0, 3.4], [-19.0, -1.6], [-25.0, -9.0], [-26.0, -13.0], [-20.0, -10.6], [-10.0, -6.0], [-1.0, -4.4]], [38.0, 52.0], -0.03, 1.0);
    b.dark(&flipper)?;
    b.dark(&other(&flipper))?;
    for s in [-1.0, 1.0] {
        b.laid(&[], &[&[[50.0 + 2.0 * s, 67.0], [50.0 + 4.0 * s, 70.0], [50.0 + 5.6 * s, 67.6], [50.0 + 4.6 * s, 62.6], [50.0 + 2.8 * s, 62.0]]], 0.6)?;
    }
    b.over_mark(&[[50.8, 80.0], [51.8, 84.6], [53.6, 89.0]], FINE);
    b.hair(&[[46.0, 48.0], [54.0, 46.0], [50.0, 38.0], [45.0, 30.0], [56.0, 30.0], [50.0, 20.0]], [0.0, -1.0], 2.6);
    let mut out = b.done(4.4)?;
    let calls = [[[43.0, 88.0], [40.0, 91.4]], [[47.6, 90.6], [46.6, 94.4]], [[61.0, 88.6], [64.6, 91.4]]].map(|p| line(at.path(&p), 0.6, Nib::Stroke));
    out.push(Figure { lines: calls.into(), ..Figure::default() });
    out.push(ground);
    Ok(out)
}
