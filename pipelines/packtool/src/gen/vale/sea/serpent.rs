//! A sea serpent: a small head on a long neck, loops of its body coming up out of the water behind it, the tip of its tail.
//! Its poses: rearing tall over three loops; striking, its jaws open; gliding low with a string of small humps; looking back
//! over its own coils.

use super::super::{Figure, Nib, Room, Tone, closed, line, poly};
use super::{Limb, POSES, Space, bulk, eye, flukes, ripples, round, smooth, teeth, waves};
use crate::hand::{HandError, V};
use crate::rng::Stream;

/// Where the head sits: on the end of the neck, turned (anticlockwise), how large, whether it looks the other way.
struct Head {
    at: V,
    turn: f64,
    size: f64,
    back: bool,
    open: bool,
}

/// The head, looking along x from where the neck ends, about fourteen units long.
fn head(sea: Space, rng: &mut Stream, h: &Head) -> Result<Vec<Figure>, HandError> {
    let to = |points: &[V]| -> Vec<V> {
        let turned: Vec<V> = points.iter().map(|q| if h.back { [-q[0], q[1]] } else { *q }).collect();
        sea.set(&turned, h.at, if h.back { -h.turn } else { h.turn }, h.size)
    };
    let mut out = Vec::new();
    // Two horns swept back, the far one behind the head.
    for (dx, dy) in [(2.2, 0.5), (0.0, 0.0)] {
        let horn = |q: V| [q[0] + dx, q[1] + dy];
        let ring = smooth(&[[1.0, 3.2], [-1.4, 6.0], [-5.0, 7.6]].map(horn), 5).into_iter().chain(smooth(&[[-5.0, 7.6], [-0.2, 7.3], [3.4, 4.2]].map(horn), 5));
        let ring = to(&ring.collect::<Vec<V>>());
        let body = poly(&ring)?;
        out.push(Figure { body: Some(body.clone()), faces: vec![(Tone::Pale, body)], lines: vec![line(ring, 0.66, Nib::Edge)], ..Figure::default() });
    }
    // The gill's fin behind the cheek.
    let fin = to(&[[2.6, 0.4], [-2.0, 1.6], [-5.8, 0.6], [-3.8, -0.9], [-6.0, -2.7], [-2.9, -2.8], [-3.6, -5.2], [0.4, -3.6], [2.8, -2.6]]);
    let body = poly(&fin)?;
    let root = [2.6, -1.0];
    let mut lines = vec![line(closed(&fin), 0.6, Nib::Edge)];
    lines.extend([[-4.6, 0.5], [-4.8, -2.4], [-2.6, -4.4]].map(|tip| line(to(&[root, tip]), 0.4, Nib::Texture)));
    let gill = Figure { body: Some(body.clone()), faces: vec![(Tone::Pale, body.clone()), (Tone::Round(1), body)], lines, ..Figure::default() };

    if h.open {
        // The lower jaw and the dark of the mouth behind the teeth.
        let jaw_top: Vec<V> = smooth(&[[3.6, -0.6], [7.0, -3.4], [10.8, -4.4]], 5);
        let under: Vec<V> = smooth(&[[10.8, -4.4], [9.6, -6.0], [5.6, -5.4], [2.4, -4.0], [0.0, -3.2]], 5);
        let maw = poly(&to(&smooth(&[[2.8, 0.8], [8.0, 1.4], [10.4, 1.2]], 4)
            .into_iter()
            .chain(smooth(&[[8.6, -3.8], [6.4, -3.4], [3.4, -0.9]], 4))
            .collect::<Vec<V>>()))?;
        let ring: Vec<V> = jaw_top.iter().chain(&under).chain(&[[0.0, 2.0], [3.6, 1.0]]).copied().collect();
        let (body, faces) = bulk(sea, &to(&ring), 1.0 * h.size)?;
        out.push(Figure { faces: vec![(Tone::Black, maw)], ..Figure::default() });
        // A forked tongue.
        out.push(Figure {
            lines: vec![
                line(to(&smooth(&[[6.4, -2.2], [10.0, -1.4], [13.4, -2.4]], 4)), 0.9, Nib::Edge),
                line(to(&smooth(&[[13.2, -2.3], [14.8, -1.7], [16.4, -2.0]], 3)), 0.6, Nib::Stroke),
                line(to(&smooth(&[[13.2, -2.3], [14.4, -3.1], [15.4, -4.2]], 3)), 0.6, Nib::Stroke),
            ],
            ..Figure::default()
        });
        out.push(teeth(sea, rng, &to(&smooth(&[[6.2, -3.0], [10.4, -4.3]], 4)), 3, 1.5 * h.size, if h.back != sea.flip { 1.0 } else { -1.0 })?);
        out.push(Figure { body: Some(body), faces, lines: vec![line(to(&jaw_top), 0.7, Nib::Edge), line(to(&under), 0.95, Nib::Edge)], ..Figure::default() });
    }
    let brow = [[0.0, 3.1], [2.8, 4.7], [5.8, 5.0], [8.4, 3.5], [11.6, 3.7], [13.5, 2.9], [14.3, 1.3]];
    let lip: Vec<V> = if h.open {
        smooth(&[[14.3, 1.3], [13.2, 0.4], [9.0, 0.9], [5.2, 0.4], [3.4, -0.8]], 5)
    } else {
        smooth(&[[14.3, 1.3], [13.6, -0.6], [11.4, -1.9], [7.6, -2.3], [3.4, -3.6], [0.0, -3.2]], 5)
    };
    let front: Vec<V> = smooth(&brow, 5).into_iter().chain(lip).collect();
    let ring: Vec<V> = front.iter().chain(&[[-0.8, 0.0]]).copied().collect();
    // No shade where it goes on into the neck.
    let hull: Vec<V> = front.iter().chain(&[[-9.0, -3.2], [-9.0, 3.1]]).copied().collect();
    let (body, faces) = round(sea, &to(&ring), &to(&hull), 1.5 * h.size)?;
    let mut lines = vec![line(to(&front), 0.95, Nib::Edge)];
    if h.open {
        // Wrinkles up the snout.
        lines.extend([0.0, 1.3].map(|d| line(to(&smooth(&[[8.6 + d, 3.2], [9.2 + d, 2.4], [9.1 + d, 1.7]], 3)), 0.45, Nib::Texture)));
    } else {
        lines.push(line(to(&smooth(&[[14.0, 0.5], [11.0, 0.0], [8.0, -0.5], [5.6, 0.0], [4.6, 1.0]], 4)), 0.7, Nib::Edge));
    }
    lines.push(line(to(&[[12.0, 2.7], [12.9, 1.9]]), 0.7, Nib::Edge));
    // The brow over the eye.
    lines.push(line(to(&smooth(&[[3.4, 3.3], [5.4, 4.4], [8.2, 3.0]], 4)), 0.85, Nib::Edge));
    out.push(Figure { body: Some(body), faces, lines, ..Figure::default() });
    let towards = if h.back != sea.flip { [-1.0, 0.1] } else { [1.0, 0.1] };
    out.push(eye(to(&[[5.8, 2.5]])[0], 1.35 * h.size * sea.unit, towards)?);
    out.push(gill);
    Ok(out)
}

/// How a length of the body is dressed: the side its back is on, its spines (from where to where, how many, how high) and
/// whether its belly shows.
struct Dress {
    back: f64,
    spines: Option<([f64; 2], u32, f64)>,
    belly: bool,
}

/// A neck or a loop: spines behind it, then itself, scaled on its back, its belly banded.
fn length_of(rng: &mut Stream, limb: &Limb, d: &Dress) -> Result<Vec<Figure>, HandError> {
    let mut out = Vec::new();
    if let Some((at, n, high)) = d.spines {
        out.push(limb.spines(rng, d.back, at, n, high)?);
    }
    let mut f = limb.drawn(rng, 1.0, 1.9)?;
    let last = limb.last();
    if d.belly {
        f.lines.push(line((0..=last).map(|i| limb.at(i, -0.36 * d.back)).collect(), 0.5, Nib::Edge));
    }
    let scales = if d.back > 0.0 { [-0.3, 0.85] } else { [-0.85, 0.3] };
    f.lines.extend(limb.scaled(rng, 2.5, scales, [0.06, 0.94]));
    out.push(f);
    Ok(out)
}

/// What a pose is made of: its lengths with what each wears, back to front, the head, the rings where it stands in the water
/// (where, how wide each way, how many), and the waves about it.
type Pose = (Vec<(Limb, Dress)>, Head, Vec<(V, f64, u32)>, Vec<V>);

/// The serpent in its `pose` (0 to [`POSES`] − 1).
pub(in super::super) fn serpent(rng: &mut Stream, r: Room, pose: u32) -> Result<Vec<Figure>, HandError> {
    let pose = pose % POSES;
    let sea = Space::new(r, 80.0, pose % 2 == 1);
    let (sway, up, swell) = (rng.range(-1.6, 1.6), rng.range(-1.6, 1.6), rng.range(-1.0, 1.0));
    let loop_of = |knots: [[f64; 3]; 5]| Limb::new(sea, &knots, [true, true]);
    let mut out = Vec::new();
    let ridge = |at, n, high| Dress { back: 1.0, spines: Some((at, n, high)), belly: false };
    let plain = Dress { back: 1.0, spines: None, belly: false };
    let (lengths, last, rings, crests): Pose = match pose {
        // Rearing tall over its loops.
        0 => (
            vec![
                (Limb::new(sea, &[[6.0, 0.5, 2.4], [5.0, 6.0, 2.0], [6.8, 11.0, 1.5], [6.0, 15.0, 1.0]], [true, false]), plain),
                (loop_of([[12.5, 0.5, 3.5], [13.6, 6.0, 3.9], [19.5, 11.6 + swell, 4.2], [25.4, 6.5, 4.4], [26.6, 0.5, 4.5]]), ridge([0.16, 0.86], 6, 3.0)),
                (loop_of([[33.0, -0.5, 5.2], [34.5, 9.0, 5.6], [43.5, 17.0 + swell, 6.0], [52.0, 9.0, 6.2], [54.0, -0.5, 6.4]]), ridge([0.14, 0.88], 7, 4.0)),
                (
                    Limb::new(
                        sea,
                        &[
                            [64.0, -0.5, 6.6],
                            [69.0, 12.0, 6.0],
                            [70.5, 26.0, 5.1],
                            [66.0 + sway, 39.0, 4.3],
                            [62.5 + sway, 51.0, 3.7],
                            [65.5 + sway, 60.5 + up, 3.4],
                            [73.0 + sway, 64.0 + up, 3.6],
                        ],
                        [true, false],
                    ),
                    Dress { back: 1.0, spines: Some(([0.06, 0.95], 13, 4.0)), belly: true },
                ),
            ],
            Head { at: [72.0 + sway, 63.8 + up], turn: 0.01, size: 1.4, back: false, open: false },
            vec![([64.0, 0.0], 7.0, 3), ([54.0, 0.0], 6.6, 2), ([33.0, 0.0], 5.6, 3), ([19.5, 0.5], 11.0, 1), ([6.0, 0.5], 2.6, 2)],
            vec![[82.0, 4.0], [92.0, 0.5]],
        ),
        // Striking, its jaws open.
        1 => (
            vec![
                (Limb::new(sea, &[[4.5, 0.5, 2.8], [4.0, 9.0, 2.4], [8.0, 17.0, 1.8], [8.4, 24.0, 1.2]], [true, false]), plain),
                (loop_of([[16.0, 0.0, 5.0], [15.6, 17.0, 5.5], [26.5, 30.0 + swell, 6.0], [37.6, 17.0, 6.3], [38.4, 0.0, 6.5]]), ridge([0.1, 0.92], 10, 4.4)),
                (
                    Limb::new(
                        sea,
                        &[
                            [59.0, -0.5, 7.2],
                            [55.0, 13.0, 6.7],
                            [49.6 + sway, 27.0, 5.8],
                            [51.0 + sway, 41.0 + up, 4.9],
                            [59.0 + sway, 50.6 + up, 4.3],
                            [68.4 + sway, 51.6 + up, 4.0],
                            [75.0 + sway, 47.6 + up, 3.9],
                        ],
                        [true, false],
                    ),
                    Dress { back: 1.0, spines: Some(([0.05, 0.95], 13, 4.4)), belly: true },
                ),
            ],
            Head { at: [74.4 + sway, 48.0 + up], turn: -0.055, size: 1.5, back: false, open: true },
            vec![([59.0, 0.0], 7.6, 3), ([38.4, 0.0], 6.8, 2), ([16.0, 0.0], 5.4, 2), ([4.5, 0.5], 3.0, 2)],
            vec![[77.0, 9.0], [88.0, 3.0]],
        ),
        // Gliding low, humps in a string behind it.
        2 => (
            vec![
                (loop_of([[2.6, 0.9, 1.9], [3.0, 3.0, 2.2], [6.8, 5.6, 2.5], [10.6, 3.2, 2.6], [11.2, 0.9, 2.6]]), ridge([0.2, 0.84], 4, 1.8)),
                (loop_of([[16.4, 0.5, 3.0], [17.2, 4.6, 3.3], [23.0, 9.4, 3.7], [28.8, 4.8, 3.9], [29.6, 0.5, 3.9]]), ridge([0.18, 0.86], 5, 2.6)),
                (loop_of([[35.6, 0.0, 4.4], [36.6, 7.2, 4.8], [44.0, 14.4 + swell, 5.3], [51.6, 7.4, 5.5], [52.8, 0.0, 5.6]]), ridge([0.15, 0.88], 6, 3.6)),
                (
                    Limb::new(
                        sea,
                        &[[60.6, -0.5, 6.4], [62.0, 9.0, 6.1], [66.0, 19.0 + up, 5.3], [72.6, 26.0 + up, 4.6], [80.4, 27.6 + up, 4.2]],
                        [true, false],
                    ),
                    Dress { back: 1.0, spines: Some(([0.08, 0.92], 8, 4.0)), belly: true },
                ),
            ],
            Head { at: [79.0, 27.4 + up], turn: -0.02, size: 1.36, back: false, open: false },
            vec![([60.6, 0.0], 6.8, 3), ([44.0, 0.0], 14.4, 2), ([23.0, 0.5], 10.6, 2), ([6.8, 0.9], 7.0, 1)],
            vec![[80.0, 6.0], [92.0, 2.0]],
        ),
        // Looking back over its own coils.
        _ => (
            vec![
                (Limb::new(sea, &[[5.0, 1.0, 2.8], [3.6, 8.0, 2.4], [6.4, 15.6, 1.8], [5.0, 22.0, 1.2]], [true, false]), plain),
                (loop_of([[13.0, 1.5, 4.8], [13.6, 14.0, 5.2], [25.6, 25.4 + swell, 5.8], [38.0, 14.4, 6.2], [40.0, 1.5, 6.3]]), ridge([0.1, 0.9], 9, 4.2)),
                (
                    Limb::new(
                        sea,
                        &[
                            [80.0, 0.8, 7.4],
                            [83.6, 11.0, 7.0],
                            [87.4, 25.0, 6.1],
                            [84.6, 40.0, 5.2],
                            [75.8 + sway, 51.6, 4.5],
                            [65.0 + sway, 56.0 + up, 4.2],
                            [57.4 + sway, 54.0 + up, 4.0],
                        ],
                        [true, false],
                    ),
                    Dress { back: -1.0, spines: Some(([0.05, 0.95], 13, 4.4)), belly: true },
                ),
                (loop_of([[29.4, -0.8, 5.6], [30.6, 7.0, 6.0], [42.4, 14.6, 6.5], [55.0, 8.0, 6.8], [57.6, -0.8, 6.9]]), ridge([0.16, 0.88], 7, 4.0)),
            ],
            Head { at: [58.4 + sway, 54.4 + up], turn: 0.045, size: 1.5, back: true, open: false },
            vec![([80.0, 0.6], 7.8, 3), ([57.6, -0.6], 7.2, 2), ([29.4, -0.6], 6.0, 3), ([13.0, 1.4], 5.0, 1), ([5.0, 1.0], 3.0, 2)],
            vec![[67.0, 6.0]],
        ),
    };
    for (n, (limb, dress)) in lengths.iter().enumerate() {
        out.extend(length_of(rng, limb, dress)?);
        if n == 0 && pose != 2 {
            // The tail's own small flukes.
            let tip = [[6.0, 14.4], [8.4, 23.4], [0.0, 0.0], [5.0, 21.4]][pose as usize];
            out.push(flukes(sea, tip, [0.02, 0.0, 0.0, 0.03][pose as usize], 0.6)?);
        }
    }
    out.extend(head(sea, rng, &last)?);
    out.extend(rings.into_iter().map(|(c, w, n)| ripples(sea, rng, c, w, n)).collect::<Vec<Figure>>());
    out.insert(0, waves(sea, rng, &crests));
    Ok(out)
}
