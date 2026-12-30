//! A kraken: a domed head with one great eye, arms with suckers curling up out of the sea round it. Its poses: head on, all
//! arms raised; lifting a ship out of the water; round a ship, its arms about the hull and the masts; and swimming, its long
//! hood trailing, two long arms reaching before it.

use super::super::{Figure, Line, Nib, Room, Tone, closed, line, poly};
use super::{Limb, POSES, Space, drop_of, oval, ripples, round, smooth, sunk, toned, waves};
use crate::hand::{HandError, V, add, lerp, mul, rotate};
use crate::rng::Stream;

/// An arm: from where, how long, how thick, its headings (see [`Limb::arm`]), and the side its suckers are on (1 its left).
struct Arm {
    from: V,
    long: f64,
    thick: f64,
    turns: Vec<f64>,
    side: f64,
    wet: bool,
}

fn arm(from: V, long: f64, thick: f64, side: f64, turns: &[f64]) -> Arm {
    Arm { from, long, thick, turns: turns.to_vec(), side, wet: true }
}

impl Arm {
    /// The other side's, for a pose as good as even: about the middle `mid`.
    fn mirrored(&self, mid: f64) -> Arm {
        Arm { from: [2.0 * mid - self.from[0], self.from[1]], turns: self.turns.iter().map(|t| -t).collect(), side: -self.side, ..*self }
    }

    fn drawn(&self, sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
        let turns: Vec<f64> = self.turns.iter().enumerate().map(|(i, t)| t + if i > 1 { rng.range(-0.012, 0.012) } else { 0.0 }).collect();
        let limb = Limb::arm(sea, self.from, self.long, self.thick, &turns, self.wet);
        let cups = limb.suckers(self.side, [0.05, 0.86])?;
        let mut out = vec![limb.drawn(rng, 1.0, 2.7)?, cups];
        if self.wet {
            out.push(ripples(sea, rng, self.from, self.thick + 0.4, 2));
        }
        Ok(out)
    }
}

/// The hood or dome: its ring in the pose's space open at the water, spotted.
fn dome(sea: Space, rng: &mut Stream, ring: &[V], deep: f64, spots: &[(V, f64)]) -> Result<Figure, HandError> {
    let (first, last) = (ring[0], ring[ring.len() - 1]);
    let hull: Vec<V> = ring.iter().copied().chain([[last[0], last[1] - 30.0], [first[0], first[1] - 30.0]]).collect();
    let (body, faces) = round(sea, &sea.path(&ring.iter().copied().chain(sunk(last, first, 2.4)).collect::<Vec<V>>()), &sea.path(&hull), deep)?;
    let mut lines = vec![line(sea.path(ring), 1.2, Nib::Edge)];
    lines.extend(toned(sea, rng, &faces[2].1, 1.3)?);
    for &(c, r) in spots {
        lines.push(line(closed(&oval(sea.to(c), r * sea.unit, 0.8)), 0.45, Nib::Texture));
    }
    Ok(Figure { body: Some(body), faces, lines, pressed: Vec::new() })
}

/// The great eye at `at`, `r` units its half: a ball in a heavy fold, a bar of a pupil, wrinkles under it.
fn great_eye(sea: Space, at: V, r: f64, turn: f64) -> Result<Vec<Figure>, HandError> {
    let to = |points: &[V]| sea.set(points, at, turn, r);
    let circle = |c: V, a: f64, b: f64| -> Vec<V> { oval([0.0, 0.0], 1.0, 1.0).into_iter().map(|q| add(c, [a * q[0], b * q[1]])).collect() };
    let socket = to(&circle([0.0, 0.0], 1.42, 1.3));
    let ball = to(&circle([0.0, 0.0], 1.05, 1.0));
    let iris = to(&circle([0.12, -0.04], 0.72, 0.72));
    let pupil = poly(&to(&circle([0.16, -0.04], 0.56, 0.3)))?;
    let glint = poly(&to(&circle([-0.12, 0.3], 0.14, 0.14)))?;
    let (socket_body, ball_body) = (poly(&socket)?, poly(&ball)?);
    let mut lines = vec![line(closed(&ball), 0.95, Nib::Edge), line(closed(&iris), 0.6, Nib::Edge)];
    let spokes = (0..12)
        .map(|k| f64::from(k) / 12.0)
        .map(|t| rotate([1.0, 0.0], t))
        .map(|w| line(to(&[add([0.12, -0.04], mul(w, 0.52)), add([0.12, -0.04], mul(w, 0.7))]), 0.4, Nib::Texture));
    lines.extend(spokes);
    let lid_low = smooth(&[[-1.35, 0.42], [-0.5, 0.74], [0.4, 0.6], [1.45, -0.02]], 5);
    let lid: Vec<V> = lid_low.iter().copied().chain(smooth(&[[1.75, 0.35], [1.1, 1.2], [0.0, 1.62], [-1.1, 1.36], [-1.62, 0.7]], 5)).collect();
    let lid_body = poly(&to(&lid))?;
    let below = [(1.5, 0.5), (1.85, 0.42)].map(|(d, w)| line(to(&smooth(&[[-0.9, -0.62 * d], [0.0, -0.9 * d], [0.95, -0.6 * d]], 5)), w, Nib::Stroke));
    Ok(vec![
        Figure { body: Some(socket_body.clone()), faces: vec![(Tone::Pale, socket_body.clone()), (Tone::Round(1), socket_body)], ..Figure::default() },
        Figure { body: Some(ball_body.clone()), faces: vec![(Tone::Pale, ball_body), (Tone::Black, pupil), (Tone::Pale, glint)], lines, pressed: Vec::new() },
        Figure {
            body: Some(lid_body.clone()),
            faces: vec![(Tone::Pale, lid_body)],
            lines: vec![line(to(&lid_low), 1.6, Nib::Edge), line(to(&lid[lid_low.len()..]), 0.9, Nib::Stroke)],
            ..Figure::default()
        },
        Figure { lines: below.into(), ..Figure::default() },
    ])
}

/// A small ship of three masts: its spars, its hull and its sails, so that an arm can lie over its side and behind its sails.
struct Ship {
    spars: Figure,
    hull: Figure,
    sails: Vec<Figure>,
}

/// The ship about `at`, the middle of its water line, `size` times twenty units long, heeling by `turn`.
fn ship(sea: Space, at: V, size: f64, turn: f64) -> Result<Ship, HandError> {
    let to = |points: &[V]| sea.set(points, at, turn, size);
    let mut sails = Vec::new();
    let mast = |x: f64, top: f64| line(to(&[[x, 2.0], [x, top]]), 0.85, Nib::Edge);
    let sprit = line(to(&[[8.6, 5.2], [14.4, 8.6]]), 0.75, Nib::Edge);
    // Stays from the mast heads.
    let stays = [[[5.4, 15.6], [13.8, 8.2]], [[-0.8, 19.6], [5.4, 14.6]], [[-0.8, 19.6], [-7.0, 13.4]], [[-7.0, 14.0], [-10.2, 6.8]]]
        .map(|s| line(to(&s), 0.36, Nib::Edge));
    let mut spars: Vec<Line> = vec![mast(-0.8, 20.6), mast(5.4, 16.4), mast(-7.0, 14.6), sprit];
    spars.extend(stays);
    let spars = Figure { lines: spars, ..Figure::default() };
    // Square sails full of wind, larger below.
    for (x, foot, head, wide) in [(-7.0, 6.8, 13.0, 4.2), (-0.8, 5.6, 12.2, 7.6), (-0.8, 12.8, 18.4, 5.4), (5.4, 6.4, 11.4, 5.4), (5.4, 11.9, 15.4, 3.8)] {
        let h = wide / 2.0;
        let ring: Vec<V> = smooth(&[[x - 0.86 * h, head], [x, head + 0.12], [x + 0.86 * h, head]], 3)
            .into_iter()
            .chain(smooth(&[[x + 0.86 * h, head], [x + h + 0.9, (foot + head) / 2.0], [x + h, foot]], 4))
            .chain(smooth(&[[x + h, foot], [x + 0.3, foot + 0.9], [x - h, foot]], 4))
            .chain(smooth(&[[x - h, foot], [x - h + 0.7, (foot + head) / 2.0], [x - 0.86 * h, head]], 4))
            .collect();
        let (body, faces) = round(sea, &to(&ring), &to(&ring), 1.0 * size)?;
        sails.push(Figure { body: Some(body), faces, lines: vec![line(to(&ring), 0.6, Nib::Edge)], ..Figure::default() });
    }
    // Pennants.
    let flags = [[-0.8, 20.6], [5.4, 16.4], [-7.0, 14.6]].map(|q| smooth(&[q, [q[0] - 1.8, q[1] + 0.5], [q[0] - 3.6, q[1] - 0.2]], 4));
    sails.push(Figure { lines: flags.iter().map(|f| line(to(f), 1.2, Nib::Stroke)).collect(), ..Figure::default() });
    let deck = [[-10.8, 8.0], [-6.4, 7.0], [-6.0, 4.4], [3.6, 3.8], [4.2, 5.8], [9.6, 6.8]];
    let keel = smooth(&[[9.6, 6.8], [8.2, 3.0], [6.2, -0.6], [0.0, -1.6], [-7.0, -1.2], [-9.4, 2.6], [-10.8, 8.0]], 5);
    let ring: Vec<V> = deck.iter().chain(&keel).copied().collect();
    let (body, faces) = round(sea, &to(&ring), &to(&ring), 2.0 * size)?;
    let mut lines = vec![line(to(&ring), 0.8, Nib::Edge)];
    lines.push(line(to(&smooth(&[[-10.0, 5.0], [-5.6, 2.6], [3.0, 2.0], [9.0, 4.6]], 4)), 0.5, Nib::Edge));
    lines.push(line(to(&smooth(&[[-9.2, 2.8], [-5.0, 0.8], [2.0, 0.3], [7.4, 1.8]], 4)), 0.42, Nib::Texture));
    let ports = [-4.0, -1.6, 0.8, 3.2].map(|x| line(to(&[[x, 1.7], [x + 0.9, 1.66]]), 1.0, Nib::Edge));
    lines.extend(ports);
    Ok(Ship { spars, hull: Figure { body: Some(body), faces, lines, pressed: Vec::new() }, sails })
}

/// The kraken in its `pose` (0 to [`POSES`] − 1).
pub(in super::super) fn kraken(rng: &mut Stream, r: Room, pose: u32) -> Result<Vec<Figure>, HandError> {
    let sea = Space::new(r, 80.0, pose % 2 == 1);
    match pose % POSES {
        0 => raised(sea, rng),
        1 => lifting(sea, rng),
        2 => wrecking(sea, rng),
        _ => swimming(sea, rng),
    }
}

/// Head on, its arms raised all round.
fn raised(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let mut out = Vec::new();
    let high = arm([30.0, 2.0], 80.0, 5.0, 1.0, &[0.0, -0.05, -0.06, -0.01, 0.02, 0.2, 0.7, 1.3, 1.7]);
    let wide = arm([18.0, 1.0], 62.0, 4.6, 1.0, &[-0.05, -0.12, -0.08, 0.06, -0.1, -0.5, -1.0, -1.5]);
    for a in [&high, &high.mirrored(50.0), &wide, &wide.mirrored(50.0)] {
        out.extend(a.drawn(sea, rng)?);
    }
    let ring = [
        [36.0, -0.6],
        [33.4, 11.0],
        [31.0, 25.0],
        [33.0, 39.0],
        [40.0, 49.0],
        [50.0, 52.6],
        [60.0, 49.0],
        [67.0, 39.0],
        [69.0, 25.0],
        [66.6, 11.0],
        [64.0, -0.6],
    ];
    let spots = [([42.0, 41.0], 1.6), ([47.4, 45.6], 1.2), ([54.0, 43.6], 1.7), ([49.4, 38.6], 1.0), ([59.0, 38.0], 1.1), ([37.4, 34.4], 1.0)];
    out.push(dome(sea, rng, &smooth(&ring, 7), 9.0, &spots)?);
    out.extend(great_eye(sea, [49.4, 22.4], 7.4, 0.0)?);
    out.push(ripples(sea, rng, [50.0, -0.6], 14.6, 3));
    let near = arm([28.0, -1.6], 46.0, 4.8, 1.0, &[-0.12, -0.2, -0.1, 0.1, 0.45, 0.95, 1.5]);
    let short = arm([41.0, -2.6], 27.0, 4.4, -1.0, &[-0.06, -0.12, -0.32, -0.75, -1.2, -1.6]);
    for a in [&near, &near.mirrored(50.0), &short, &short.mirrored(51.0)] {
        out.extend(a.drawn(sea, rng)?);
    }
    out.insert(0, waves(sea, rng, &[[7.0, 6.0], [93.0, 6.0]]));
    Ok(out)
}

/// A ship lifted clear of the water in one arm.
fn lifting(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let mut out = Vec::new();
    for a in [
        arm([12.0, 2.0], 66.0, 4.6, 1.0, &[-0.04, -0.08, 0.0, 0.04, -0.12, -0.5, -1.0, -1.6]),
        arm([92.0, 1.0], 44.0, 4.2, -1.0, &[0.04, 0.02, -0.06, 0.05, 0.4, 0.9, 1.5]),
    ] {
        out.extend(a.drawn(sea, rng)?);
    }
    let ring = [
        [19.0, -0.6],
        [15.6, 11.0],
        [14.6, 24.0],
        [18.0, 36.0],
        [26.0, 44.4],
        [36.0, 46.0],
        [45.0, 41.0],
        [50.6, 31.0],
        [51.4, 19.0],
        [49.0, 8.0],
        [46.6, -0.6],
    ];
    let spots = [([24.0, 36.6], 1.5), ([30.0, 40.6], 1.2), ([36.0, 38.4], 1.6), ([20.4, 29.0], 1.1), ([42.0, 34.0], 1.0)];
    out.push(dome(sea, rng, &smooth(&ring, 7), 8.0, &spots)?);
    out.extend(great_eye(sea, [36.4, 21.0], 6.6, 0.02)?);
    let ship = ship(sea, [71.0, 46.0], 1.4, 0.035 + rng.range(-0.01, 0.01))?;
    // One arm comes up behind the hull, the other lies across it and in among the masts.
    let under = arm([79.0, -0.6], 78.0, 5.2, -1.0, &[0.05, 0.03, -0.04, -0.02, 0.12, 0.1, -0.1, -0.6, -1.2]);
    let across = arm([60.0, -2.0], 92.0, 6.0, 1.0, &[-0.04, -0.05, 0.02, 0.1, 0.12, 0.05, 0.0, 0.4, 1.1, 1.6]);
    out.extend(under.drawn(sea, rng)?);
    out.push(ship.spars);
    out.push(ship.hull);
    out.extend(across.drawn(sea, rng)?);
    out.extend(ship.sails);
    // Water runs off the keel.
    for (x, y) in [(66.0, 38.0), (74.0, 36.0), (83.0, 38.6), (70.6, 31.0), (86.0, 31.6)] {
        out.push(drop_of(sea, [x + rng.range(-0.8, 0.8), y + rng.range(-1.0, 1.0)], 0.8)?);
    }
    out.push(ripples(sea, rng, [33.0, -0.6], 14.4, 3));
    for a in
        [arm([20.0, -1.8], 40.0, 4.8, 1.0, &[-0.12, -0.2, -0.12, 0.08, 0.4, 0.95, 1.5]), arm([43.0, -2.4], 30.0, 4.4, 1.0, &[0.05, 0.12, 0.3, 0.7, 1.2, 1.6])]
    {
        out.extend(a.drawn(sea, rng)?);
    }
    out.insert(0, waves(sea, rng, &[[4.0, 7.0]]));
    Ok(out)
}

/// A ship on the water with arms about it, the head rising beside it.
fn wrecking(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let mut out = Vec::new();
    for a in [
        arm([44.0, 2.0], 94.0, 5.2, -1.0, &[-0.05, -0.05, 0.0, 0.04, 0.1, 0.3, 0.6, 1.1, 1.6]),
        arm([93.0, 1.0], 74.0, 4.8, -1.0, &[0.04, 0.03, -0.03, -0.06, -0.12, -0.4, -0.9, -1.5]),
        arm([6.0, 1.0], 44.0, 4.0, 1.0, &[-0.03, -0.05, 0.05, 0.05, -0.3, -0.9, -1.5]),
    ] {
        out.extend(a.drawn(sea, rng)?);
    }
    let ring = [[12.6, -0.6], [10.6, 9.0], [11.4, 20.0], [16.6, 29.4], [25.0, 33.4], [33.4, 30.6], [39.0, 22.0], [40.0, 10.0], [38.6, -0.6]];
    out.push(dome(sea, rng, &smooth(&ring, 8), 6.5, &[([19.0, 27.4], 1.3), ([25.4, 29.4], 1.5), ([31.0, 26.8], 1.1)])?);
    out.extend(great_eye(sea, [27.0, 14.4], 5.8, 0.02)?);
    out.push(ripples(sea, rng, [25.6, -0.6], 13.8, 3));
    let ship = ship(sea, [68.0, 1.6], 1.85, -0.035 + rng.range(-0.01, 0.01))?;
    out.push(ship.spars);
    out.push(ship.hull);
    out.push(ripples(sea, rng, [69.0, -0.6], 13.0, 2));
    for a in [
        arm([60.0, -2.4], 58.0, 5.2, 1.0, &[-0.1, -0.08, 0.06, 0.14, 0.1, 0.3, 0.9, 1.5]),
        arm([82.0, -2.0], 46.0, 4.6, -1.0, &[0.1, 0.06, -0.1, -0.18, -0.1, -0.4, -1.0, -1.5]),
    ] {
        out.extend(a.drawn(sea, rng)?);
    }
    out.extend(ship.sails);
    out.extend(arm([44.0, -2.4], 24.0, 4.2, -1.0, &[-0.05, -0.1, -0.3, -0.75, -1.2, -1.6]).drawn(sea, rng)?);
    Ok(out)
}

/// Swimming, its hood trailing out of the water behind the eye, two long arms with broad ends reaching ahead.
fn swimming(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let mut out = Vec::new();
    let reaching = |knots: &[[f64; 3]]| Limb::new(sea, knots, [true, false]);
    let high = reaching(&[
        [60.0, 1.0, 3.0],
        [62.0, 20.0, 2.6],
        [70.0, 42.0, 2.2],
        [79.0, 54.6, 2.1],
        [87.0, 58.0, 3.3],
        [94.0, 54.0, 4.6],
        [96.0, 46.0, 3.6],
        [93.0, 39.6, 0.3],
    ]);
    let low = reaching(&[
        [72.0, 1.0, 2.8],
        [74.6, 14.0, 2.4],
        [81.0, 26.0, 2.1],
        [86.6, 30.0, 1.9],
        [92.6, 29.6, 3.0],
        [96.6, 24.6, 3.9],
        [96.6, 18.0, 2.9],
        [93.6, 13.0, 0.3],
    ]);
    for limb in [&high, &low] {
        out.push(limb.drawn(rng, 1.0, 2.0)?);
        out.push(limb.suckers(-1.0, [0.62, 0.98])?);
        out.push(limb.suckers(0.7, [0.7, 0.96])?);
    }
    out.push(ripples(sea, rng, [60.0, 1.0], 3.6, 2));
    out.push(ripples(sea, rng, [72.0, 1.0], 3.4, 2));
    // The fins of its hood, behind it.
    for (wing, root) in [([1.4, 40.0], [23.0, 30.0]), ([33.6, 63.0], [37.0, 40.0])] {
        let tip = [12.0, 62.0];
        let lead = smooth(&[tip, lerp(lerp(tip, wing, 0.5), root, -0.12), wing], 6);
        let trail = smooth(&[wing, lerp(lerp(wing, root, 0.5), tip, 0.16), root], 6);
        let ring: Vec<V> = lead.iter().chain(&trail).copied().collect();
        let (body, faces) = round(sea, &sea.path(&ring), &sea.path(&ring), 2.6)?;
        let mut lines = vec![line(sea.path(&lead), 0.95, Nib::Edge), line(sea.path(&trail), 1.05, Nib::Edge)];
        for t in [0.12, 0.3, 0.48, 0.66] {
            let edge = trail[((trail.len() - 1) as f64 * t) as usize];
            lines.push(line(sea.path(&[lerp(lerp(tip, root, 0.4), edge, 0.35), lerp(lerp(tip, root, 0.4), edge, 0.9)]), 0.45, Nib::Texture));
        }
        out.push(Figure { body: Some(body), faces, lines, pressed: Vec::new() });
    }
    let hood = [
        [27.0, -0.6],
        [21.0, 10.0],
        [15.4, 24.0],
        [11.4, 40.0],
        [10.6, 54.0],
        [12.6, 61.0],
        [18.6, 58.0],
        [29.0, 47.6],
        [40.0, 36.0],
        [50.0, 25.4],
        [56.0, 13.0],
        [57.4, -0.6],
    ];
    let spots = [([17.0, 47.0], 1.2), ([21.0, 40.0], 1.6), ([19.6, 31.0], 1.2), ([28.0, 36.4], 1.5), ([25.0, 26.0], 1.4), ([34.0, 29.4], 1.0)];
    out.push(dome(sea, rng, &smooth(&hood, 7), 7.0, &spots)?);
    // The hood's hem, above the eye.
    out.push(Figure {
        lines: vec![line(sea.path(&smooth(&[[24.0, 8.0], [31.0, 17.0], [39.0, 24.6], [48.0, 27.0]], 5)), 0.8, Nib::Stroke)],
        ..Figure::default()
    });
    out.extend(great_eye(sea, [44.4, 13.0], 5.8, -0.02)?);
    out.push(ripples(sea, rng, [42.0, -0.6], 16.0, 3));
    for a in [
        arm([33.0, -2.2], 32.0, 4.4, 1.0, &[-0.12, -0.2, -0.24, -0.1, 0.3, 0.9, 1.5]),
        arm([54.0, -2.4], 40.0, 4.8, 1.0, &[0.1, 0.16, 0.12, -0.02, -0.3, -0.9, -1.4]),
        arm([68.0, -2.0], 34.0, 4.2, 1.0, &[0.14, 0.2, 0.16, 0.0, -0.4, -1.0, -1.5]),
    ] {
        out.extend(a.drawn(sea, rng)?);
    }
    out.insert(0, waves(sea, rng, &[[8.0, 8.0]]));
    Ok(out)
}
