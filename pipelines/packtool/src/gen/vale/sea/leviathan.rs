//! A leviathan: a whale's bulk, a heavy brow over a small eye, teeth, a plated back, a grooved throat. Its poses: its head
//! rearing out of the water with the jaws agape; breaching, its flippers spread; lying low like an island, trees grown on its
//! back; and head on, all maw, its flukes behind it.

use super::super::{Figure, Line, Nib, Room, Tone, line, poly};
use super::{Limb, POSES, Space, bulk, eye, flipper, flukes, ripples, round, smooth, splash, spout, sunk, teeth, toned, waves};
use crate::hand::{HandError, V, add, lerp, mul, rotate};
use crate::rng::Stream;

/// `n` ribs of a body from one edge of it to another, both in the pose's space, each drawn from share `from` to share `to` of
/// its way and bowed by `bow` of its length; between each two a short one at the foot.
fn ribs(sea: Space, rng: &mut Stream, (top, foot): (&[V], &[V]), n: u32, [from, to]: [f64; 2], bow: f64) -> Vec<Line> {
    let at = |p: &[V], t: f64| p[((p.len() - 1) as f64 * t).round() as usize];
    (0..2 * n - 1)
        .map(|k| {
            let t = (f64::from(k) + 1.0 + rng.range(-0.2, 0.2)) / f64::from(2 * n);
            let from = if k % 2 == 0 { from } else { lerp([from, 0.0], [to, 0.0], 0.62)[0] };
            let (a, b) = (at(top, t), at(foot, t));
            let off = [b[1] - a[1], a[0] - b[0]];
            let (from, to) = ((from + rng.range(-0.08, 0.08)).max(0.02), (to + rng.range(-0.06, 0.02)).min(0.98));
            let path: Vec<V> =
                (0..=6).map(|j| from + (to - from) * f64::from(j) / 6.0).map(|u| add(lerp(a, b, u), mul(off, bow * 4.0 * u * (1.0 - u)))).collect();
            line(sea.path(&path), 0.46, Nib::Texture)
        })
        .collect()
}

/// Plates along `back` (in the pose's space, from the tail on), and scales in the band of it below them.
fn plates(sea: Space, rng: &mut Stream, back: &[V], share: [f64; 2], n: u32, high: f64) -> Result<(Figure, Vec<Line>), HandError> {
    let limb = |half: f64| Limb::along(sea, &back.iter().map(|q| [q[0], q[1], half]).collect::<Vec<[f64; 3]>>(), [false, false]);
    let scales = limb(7.0).scaled(rng, 3.4, [-1.0, -0.2], share);
    Ok((limb(1.0).spines(rng, 1.0, share, n, high)?, scales))
}

/// The small angry eye at `at` under its brow: the lid's heavy line, a fold above it and two below.
fn glare(sea: Space, at: V, size: f64, turn: f64) -> Result<Vec<Figure>, HandError> {
    let to = |points: &[V]| sea.set(points, at, turn, size);
    let ball = eye(to(&[[0.0, 0.0]])[0], 2.0 * size * sea.unit, if sea.flip { [-0.9, 0.2] } else { [0.9, 0.2] })?;
    // The lid comes down over the ball.
    let lid_low = smooth(&[[-3.4, 0.9], [0.0, 1.2], [3.6, -0.7]], 5);
    let lid: Vec<V> = lid_low.iter().copied().chain(smooth(&[[4.6, 0.6], [2.4, 3.4], [-2.0, 3.6], [-4.2, 1.6]], 5)).collect();
    let body = poly(&to(&lid))?;
    let lines = vec![
        line(to(&lid_low), 1.5, Nib::Edge),
        line(to(&smooth(&[[-4.4, 2.2], [-1.0, 4.2], [3.0, 3.4], [5.4, 0.6]], 4)), 0.8, Nib::Stroke),
        line(to(&smooth(&[[-2.6, -2.6], [0.0, -3.3], [2.6, -2.7]], 4)), 0.55, Nib::Stroke),
        line(to(&smooth(&[[-1.8, -4.1], [0.4, -4.6], [2.4, -4.2]], 4)), 0.45, Nib::Stroke),
    ];
    Ok(vec![ball, Figure { body: Some(body.clone()), faces: vec![(Tone::Pale, body.clone()), (Tone::Round(1), body)], lines, pressed: Vec::new() }])
}

/// Its jaws in profile: the gum above and below from the corner of the mouth to the tips, both in the pose's space.
struct Jaws {
    upper: Vec<V>,
    lower: Vec<V>,
}

impl Jaws {
    /// The dark between them, a tongue in it, and both rows of teeth.
    fn drawn(&self, sea: Space, rng: &mut Stream, n: [u32; 2], long: f64) -> Result<Vec<Figure>, HandError> {
        let part = |p: &[V], t: f64| p[..=((p.len() - 1) as f64 * t) as usize].to_vec();
        let (up, down) = (part(&self.upper, 0.86), part(&self.lower, 0.86));
        let (a, b) = (up[up.len() - 1], down[down.len() - 1]);
        let corner = self.upper[0];
        let inward = lerp(lerp(a, b, 0.5), corner, 0.3);
        let maw: Vec<V> = up.iter().copied().chain(smooth(&[a, inward, b], 6)).chain(down.iter().rev().copied()).collect();
        // The tongue lies along the lower jaw, arched.
        let lying = &self.lower[self.lower.len() / 6..self.lower.len() * 3 / 4];
        let last = lying.len() - 1;
        let arched = (0..=last).rev().map(|i| (i as f64 / last as f64, lying[i])).map(|(t, q)| [q[0], q[1] + long * (0.3 + 3.2 * t * (1.0 - t))]);
        let tongue: Vec<V> = lying.iter().copied().chain(arched).collect();
        let body = poly(&sea.path(&tongue))?;
        let faces = vec![(Tone::Pale, body.clone()), (Tone::Round(1), body.clone())];
        let s = if sea.flip { -1.0 } else { 1.0 };
        let row = |p: &[V], from: f64| p[((p.len() - 1) as f64 * from) as usize..].to_vec();
        Ok(vec![
            Figure { faces: vec![(Tone::Black, poly(&sea.path(&maw))?)], ..Figure::default() },
            Figure { body: Some(body), faces, lines: vec![line(sea.path(&tongue), 0.6, Nib::Edge)], ..Figure::default() },
            teeth(sea, rng, &sea.path(&row(&part(&self.upper, 0.9), 0.24)), n[0], long, s)?,
            teeth(sea, rng, &sea.path(&row(&self.lower, 0.3)), n[1], 0.9 * long, -s)?,
        ])
    }
}

/// The body in profile: its back from the tail's water line to the tip of the snout, the jaws, and the throat from the chin
/// down to the water; its front line, `belly`, from the corner of the mouth to the water, with grooves before it.
struct Profile {
    back: Vec<V>,
    jaws: Jaws,
    throat: Vec<V>,
    belly: Vec<V>,
}

impl Profile {
    fn drawn(&self, sea: Space, rng: &mut Stream, grooves: u32, deep: f64, scales: Vec<Line>) -> Result<Figure, HandError> {
        let (first, last) = (self.back[0], self.throat[self.throat.len() - 1]);
        let water = sunk(last, first, 2.4);
        let ring: Vec<V> = self
            .back
            .iter()
            .copied()
            .chain(self.jaws.upper.iter().rev().copied())
            .chain(self.jaws.lower.iter().copied())
            .chain(self.throat.iter().copied())
            .chain(water)
            .collect();
        // Shaded as if its mouth were shut and it went on down under the water.
        let deeper = [[last[0] - 4.0, -30.0], [first[0], -30.0]];
        let (snout, chin) = (self.back[self.back.len() - 1], self.throat[0]);
        let ahead = [[snout[0] + 12.0, snout[1]], [chin[0] + 12.0, chin[1] + 3.0]];
        let hull: Vec<V> = self.back.iter().chain(&ahead).chain(&self.throat).chain(&deeper).copied().collect();
        let (body, faces) = round(sea, &sea.path(&ring), &sea.path(&hull), deep)?;
        let mut lines = vec![
            line(sea.path(&self.back), 1.15, Nib::Edge),
            line(sea.path(&self.jaws.upper), 0.9, Nib::Edge),
            line(sea.path(&self.jaws.lower), 0.9, Nib::Edge),
            line(sea.path(&self.throat), 1.4, Nib::Edge),
            line(sea.path(&self.belly), 0.6, Nib::Stroke),
        ];
        // The grooves run beside the throat, closer to the belly's line one after another.
        let at = |p: &[V], t: f64| p[((p.len() - 1) as f64 * t).round() as usize];
        for k in 1..=grooves {
            let across = f64::from(k) / f64::from(grooves + 1);
            let from = rng.range(0.1, 0.2);
            let path =
                (0..=10).map(|j| from + (0.97 - from) * f64::from(j) / 10.0).map(|t| lerp(at(&self.belly, t), at(&self.throat, t), across)).collect::<Vec<V>>();
            lines.push(line(sea.path(&path), 0.5, Nib::Texture));
        }
        lines.extend(scales);
        lines.extend(toned(sea, rng, &faces[2].1, 1.3)?);
        Ok(Figure { body: Some(body), faces, lines, pressed: Vec::new() })
    }
}

/// A small tree on the beast's back.
pub(in super::super) fn tree(sea: Space, at: V, size: f64, turn: f64) -> Result<Vec<Figure>, HandError> {
    let to = |points: &[V]| sea.set(points, at, turn, size);
    let trunk = to(&smooth(&[[0.0, -0.6], [0.3, 3.0], [-0.2, 6.0]], 4));
    // Seven tufts of leaves round a middle, a notch between each two.
    let leaf = |k: u32| {
        let out = [0.84, 1.03, 1.08, 1.03][(k % 4) as usize];
        add([0.0, 7.4], mul(rotate([4.0, 0.0], f64::from(k) / 28.0), out))
    };
    let crown = to(&(0..=28).map(leaf).collect::<Vec<V>>());
    let (body, faces) = bulk(sea, &crown, 1.7 * size)?;
    Ok(vec![
        Figure { lines: vec![line(trunk, 1.3, Nib::Edge)], ..Figure::default() },
        Figure { body: Some(body), faces, lines: vec![line(crown, 0.75, Nib::Edge)], ..Figure::default() },
    ])
}

/// The leviathan in its `pose` (0 to [`POSES`] − 1).
pub(in super::super) fn leviathan(rng: &mut Stream, r: Room, pose: u32) -> Result<Vec<Figure>, HandError> {
    let sea = Space::new(r, 80.0, pose % 2 == 1);
    match pose % POSES {
        0 => rearing(sea, rng),
        1 => breaching(sea, rng),
        2 => island(sea, rng),
        _ => maw(sea, rng),
    }
}

fn rearing(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let mut out = Vec::new();
    let stem = Limb::new(sea, &[[10.0, 0.4, 3.6], [8.4, 7.0, 2.7], [8.6, 13.5, 1.9]], [true, false]);
    out.push(stem.drawn(rng, 1.0, 1.9)?);
    out.push(flukes(sea, [8.6, 13.6], 0.02 + rng.range(-0.02, 0.02), 1.0)?);
    out.push(ripples(sea, rng, [10.0, 0.4], 4.0, 2));
    out.extend(spout(sea, rng, [62.0, 38.0], 1.0)?);
    let back = smooth(
        &[
            [17.0, -0.4],
            [21.0, 9.5],
            [30.0, 19.5],
            [42.0, 28.0],
            [54.0, 34.0],
            [66.0, 38.6],
            [74.0, 40.6],
            [80.0, 39.8],
            [84.6, 36.4],
            [86.0, 33.4],
            [90.5, 32.0],
            [95.5, 29.6],
            [98.0, 26.4],
        ],
        6,
    );
    let jaws = Jaws {
        upper: smooth(&[[65.0, 24.0], [71.0, 23.0], [80.0, 23.4], [89.0, 24.4], [95.0, 25.0], [98.0, 26.4]], 6),
        lower: smooth(&[[65.0, 24.0], [68.0, 16.0], [75.0, 11.0], [84.0, 9.6], [91.0, 12.4]], 7),
    };
    let throat = smooth(&[[91.0, 12.4], [92.0, 8.4], [87.6, 3.6], [82.0, -0.4]], 7);
    let belly = smooth(&[[65.0, 24.0], [61.0, 15.0], [58.0, 7.0], [57.0, -0.8]], 7);
    let (crest, mut texture) = plates(sea, rng, &back[..46], [0.08, 0.98], 9, 5.4)?;
    out.push(crest);
    let foot: Vec<V> = smooth(&[[19.0, -0.8], [38.0, -1.2], [58.0, -0.8]], 8);
    texture.extend(ribs(sea, rng, (&back[4..40], &foot), 15, [0.56, 0.96], 0.08));
    out.extend(jaws.drawn(sea, rng, [8, 7], 4.4)?);
    let profile = Profile { back, jaws, throat, belly };
    // The teeth stand before the far side of the mouth and behind nothing: the body has a notch there.
    out.push(profile.drawn(sea, rng, 5, 7.0, texture)?);
    out.extend(glare(sea, [78.6, 33.4], 1.0, -0.03)?);
    out.push(Figure { lines: vec![line(sea.path(&smooth(&[[92.4, 30.0], [94.0, 29.6], [94.6, 28.4]], 3)), 1.0, Nib::Edge)], ..Figure::default() });
    out.push(flipper(sea, &[[57.0, 14.0], [48.0, 18.6], [38.0, 19.0], [29.0, 13.4], [37.0, 13.0], [45.0, 10.6], [54.0, 6.0]], 3, 2.0)?);
    out.push(ripples(sea, rng, [49.5, -0.6], 34.0, 3));
    out.insert(0, waves(sea, rng, &[[94.0, 1.0]]));
    Ok(out)
}

fn breaching(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let mut out = Vec::new();
    let back = smooth(
        &[
            [27.0, -0.4],
            [27.6, 15.0],
            [32.0, 30.0],
            [40.0, 44.0],
            [51.0, 55.4],
            [62.0, 63.0],
            [69.0, 66.4],
            [75.0, 66.0],
            [79.4, 62.6],
            [80.6, 59.6],
            [86.0, 58.6],
            [92.0, 56.0],
            [95.0, 52.4],
        ],
        6,
    );
    let jaws = Jaws {
        upper: smooth(&[[63.0, 45.0], [69.0, 46.4], [78.0, 48.6], [87.0, 50.6], [95.0, 52.4]], 7),
        lower: smooth(&[[63.0, 45.0], [68.0, 38.6], [75.0, 35.4], [83.0, 35.2], [89.6, 38.6]], 7),
    };
    let throat = smooth(&[[89.6, 38.6], [90.4, 34.4], [85.0, 27.4], [77.0, 19.0], [71.0, 9.0], [68.4, -0.4]], 6);
    let belly = smooth(&[[63.0, 45.0], [55.0, 33.0], [50.0, 18.0], [48.0, -0.8]], 8);
    out.push(flipper(sea, &[[74.0, 22.0], [83.0, 25.4], [92.0, 23.4], [98.0, 15.6], [90.0, 15.2], [81.0, 13.4], [71.0, 9.0]], 3, 2.2)?);
    let (crest, mut texture) = plates(sea, rng, &back[..42], [0.06, 0.99], 9, 5.0)?;
    out.push(crest);
    texture.extend(ribs(sea, rng, (&back[3..30], &belly.iter().rev().copied().collect::<Vec<V>>()), 15, [0.6, 0.94], -0.05));
    out.extend(jaws.drawn(sea, rng, [8, 7], 4.4)?);
    out.push(Profile { back, jaws, throat, belly }.drawn(sea, rng, 6, 7.0, texture)?);
    out.extend(glare(sea, [73.6, 59.4], 1.0, 0.0)?);
    out.push(Figure { lines: vec![line(sea.path(&smooth(&[[89.0, 56.4], [90.8, 55.8], [91.4, 54.4]], 3)), 1.0, Nib::Edge)], ..Figure::default() });
    out.push(flipper(sea, &[[43.0, 32.0], [34.0, 36.6], [22.0, 36.0], [10.0, 27.0], [21.0, 26.6], [32.0, 25.0], [42.0, 20.0]], 3, 2.4)?);
    out.extend(splash(sea, rng, [69.0, 0.0], 1.0, 1.25)?);
    out.extend(splash(sea, rng, [27.0, 0.0], -1.0, 1.25)?);
    out.push(ripples(sea, rng, [47.5, -0.4], 25.0, 3));
    out.insert(0, waves(sea, rng, &[[90.0, 3.0], [8.0, 2.0]]));
    Ok(out)
}

fn island(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let mut out = Vec::new();
    let stem = Limb::new(sea, &[[9.0, 1.0, 3.4], [7.8, 7.0, 2.6], [9.4, 13.0, 1.9]], [true, false]);
    out.push(stem.drawn(rng, 1.0, 1.9)?);
    out.push(flukes(sea, [9.4, 13.2], -0.05 + rng.range(-0.02, 0.02), 1.05)?);
    out.push(ripples(sea, rng, [9.0, 1.0], 4.0, 2));
    out.extend(spout(sea, rng, [76.0, 24.0], 1.05)?);
    let back = smooth(
        &[
            [18.0, -0.4],
            [22.0, 9.0],
            [31.0, 17.0],
            [42.0, 21.6],
            [53.0, 21.8],
            [61.0, 18.8],
            [66.0, 18.0],
            [71.0, 21.6],
            [78.0, 25.4],
            [84.6, 25.4],
            [89.4, 21.6],
            [90.6, 17.4],
            [95.0, 14.6],
            [98.6, 9.4],
            [99.0, 4.4],
        ],
        6,
    );
    let front = smooth(&[[99.0, 4.4], [98.0, 1.4], [96.0, -0.6]], 4);
    let water = sunk(front[front.len() - 1], back[0], 2.4);
    let ring: Vec<V> = back.iter().chain(&front).chain(&water).copied().collect();
    let hull: Vec<V> = back.iter().chain(&[[98.0, -30.0], [18.0, -30.0]]).copied().collect();
    let (body, faces) = round(sea, &sea.path(&ring), &sea.path(&hull), 7.0)?;
    let foot: Vec<V> = smooth(&[[20.0, -0.8], [45.0, -1.2], [68.0, -1.0]], 8);
    let texture = ribs(sea, rng, (&back[4..36], &foot), 16, [0.48, 0.95], 0.1);
    let mouth = smooth(&[[98.8, 5.4], [92.0, 6.6], [84.0, 4.6], [77.0, 4.4], [71.0, 7.6], [68.6, 12.0]], 6);
    let mut lines = vec![line(sea.path(&back), 1.15, Nib::Edge), line(sea.path(&front), 1.3, Nib::Edge), line(sea.path(&mouth), 1.0, Nib::Edge)];
    lines.push(line(sea.path(&smooth(&[[66.6, 10.6], [68.4, 12.6], [70.8, 12.6]], 3)), 0.8, Nib::Stroke));
    lines.push(line(sea.path(&smooth(&[[94.0, 12.6], [95.6, 12.0], [96.0, 10.8]], 3)), 1.0, Nib::Edge));
    lines.extend(texture);
    // Trees and tufts on what sailors took for land.
    for (x, y, size, turn) in [(33.0, 17.6, 1.15, 0.03), (41.0, 20.8, 1.5, 0.0), (49.0, 21.6, 1.05, -0.02)] {
        out.extend(tree(sea, [x, y], size, turn + rng.range(-0.01, 0.01))?);
    }
    out.push(Figure { body: Some(body), faces, lines, pressed: Vec::new() });
    let gum: Vec<V> = mouth[1..24].iter().rev().copied().collect();
    let s = if sea.flip { -1.0 } else { 1.0 };
    out.push(teeth(sea, rng, &sea.path(&gum), 9, 3.0, -s)?);
    out.extend(glare(sea, [82.0, 18.4], 1.05, -0.04)?);
    let tufts = [[31.0, 12.4], [38.0, 16.0], [46.0, 18.0], [56.0, 17.4]]
        .map(|c| [-0.11, 0.0, 0.1].map(|turn| line(sea.path(&[c, add(c, rotate([0.0, 2.6], turn))]), 0.6, Nib::Stroke)));
    out.push(Figure { lines: tufts.into_iter().flatten().collect(), ..Figure::default() });
    out.push(ripples(sea, rng, [57.0, -0.6], 40.0, 3));
    Ok(out)
}

fn maw(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let mut out = Vec::new();
    // The flukes, far behind.
    let stem = Limb::new(sea, &[[66.0, 46.0, 5.0], [68.0, 56.0, 3.4], [67.0, 63.0, 2.4]], [false, false]);
    out.push(stem.drawn(rng, 1.0, 1.9)?);
    out.push(flukes(sea, [67.0, 62.6], 0.03 + rng.range(-0.02, 0.02), 1.7)?);
    let pair = |points: &[V], s: f64| -> Vec<V> { points.iter().map(|q| if s > 0.0 { [100.0 - q[0], q[1]] } else { *q }).collect() };
    for s in [-1.0, 1.0] {
        out.push(flipper(sea, &pair(&[[19.0, 20.0], [12.0, 25.0], [5.0, 25.0], [0.0, 17.0], [6.0, 16.0], [12.0, 11.6], [18.0, 5.0]], s), 3, 2.0)?);
    }
    // A crown of plates, then the head.
    let half = [[17.0, -0.4], [15.0, 12.0], [16.6, 27.0], [23.0, 40.0], [34.0, 49.6], [50.0, 53.0]];
    let skull: Vec<V> = smooth(&half.iter().copied().chain(half[..5].iter().rev().map(|q| [100.0 - q[0], q[1]])).collect::<Vec<V>>(), 6);
    let (crest, _) = plates(sea, rng, &skull[16..45], [0.0, 1.0], 7, 6.5)?;
    out.push(crest);
    let hull: Vec<V> = skull.iter().chain(&[[83.0, -30.0], [17.0, -30.0]]).copied().collect();
    let (body, faces) =
        round(sea, &sea.path(&skull.iter().copied().chain(sunk(skull[skull.len() - 1], skull[0], 2.4)).collect::<Vec<V>>()), &sea.path(&hull), 8.0)?;
    let mut lines = vec![line(sea.path(&skull), 1.2, Nib::Edge)];
    // Furrows over the skull, from the crown down between the eyes and round them.
    for (x, top, foot) in [(50.0, 49.5, 38.0), (45.0, 48.4, 39.4), (55.0, 48.4, 39.4), (40.0, 46.6, 43.0), (60.0, 46.6, 43.0)] {
        lines.push(line(sea.path(&smooth(&[[x, top], [50.0 + (x - 50.0) * 0.8, (top + foot) / 2.0], [50.0 + (x - 50.0) * 0.72, foot]], 4)), 0.5, Nib::Texture));
    }
    // And short strokes in from either side.
    for k in [3, 5, 7, 9, 11, 13] {
        for q in [skull[k], skull[skull.len() - 1 - k]] {
            let inward = if q[0] < 50.0 { 1.0 } else { -1.0 };
            let long = if (inward > 0.0) == sea.flip { 5.4 } else { 3.4 };
            lines.push(line(sea.path(&smooth(&[q, [q[0] + inward * 0.5 * long, q[1] - 1.7], [q[0] + inward * long, q[1] - 2.2]], 4)), 0.5, Nib::Texture));
        }
    }
    out.push(Figure { body: Some(body), faces, lines, pressed: Vec::new() });
    // The mouth: an arch of dark, a tongue in it, and the jaw before it.
    let arch = smooth(&[[22.6, 7.0], [23.0, 18.0], [29.0, 28.0], [39.0, 33.4], [50.0, 34.6], [61.0, 33.4], [71.0, 28.0], [77.0, 18.0], [77.4, 7.0]], 6);
    let rim = smooth(&[[77.4, 7.0], [70.0, 9.0], [60.0, 5.8], [50.0, 4.6], [40.0, 5.8], [30.0, 9.0], [22.6, 7.0]], 6);
    let dark: Vec<V> = arch.iter().chain(&rim).copied().collect();
    let dark = poly(&sea.path(&dark))?;
    out.push(Figure { body: Some(dark.clone()), faces: vec![(Tone::Black, dark)], lines: vec![line(sea.path(&arch), 1.0, Nib::Edge)], ..Figure::default() });
    let tongue = smooth(&[[36.0, 3.0], [37.0, 11.0], [43.0, 15.0], [50.0, 13.6], [57.0, 15.0], [63.0, 11.0], [64.0, 3.0]], 5);
    let (body, faces) = bulk(sea, &sea.path(&tongue), 2.2)?;
    out.push(Figure {
        body: Some(body),
        faces,
        lines: vec![line(sea.path(&tongue), 0.7, Nib::Edge), line(sea.path(&smooth(&[[50.0, 13.0], [49.6, 9.0], [50.2, 5.4]], 4)), 0.6, Nib::Stroke)],
        ..Figure::default()
    });
    let s = if sea.flip { -1.0 } else { 1.0 };
    out.push(teeth(sea, rng, &sea.path(&arch[5..44]), 11, 6.6, s)?);
    let jaw: Vec<V> =
        rim.iter().copied().chain(smooth(&[[22.6, 7.0], [25.0, -0.4], [38.0, -2.8], [50.0, -3.4], [62.0, -2.8], [75.0, -0.4], [77.4, 7.0]], 5)).collect();
    out.push(teeth(sea, rng, &sea.path(&rim[3..34]), 9, 5.4, s)?);
    let (body, faces) = bulk(sea, &sea.path(&jaw), 2.0)?;
    let mut lines = vec![line(sea.path(&rim), 1.0, Nib::Edge)];
    for k in 0..9 {
        let x = 30.0 + 5.0 * f64::from(k);
        let y = 7.6 - 3.4 * (1.0 - (x - 50.0) * (x - 50.0) / 400.0);
        lines.push(line(sea.path(&[[x, y - 0.6], [50.0 + (x - 50.0) * 0.96, -1.6]]), 0.5, Nib::Texture));
    }
    out.push(Figure { body: Some(body), faces, lines, pressed: Vec::new() });
    for s in [-1.0, 1.0] {
        let (x, turn) = (50.0 + 15.5 * s, 0.05 * s);
        // Each glares inward.
        let at = Space { flip: sea.flip != (s > 0.0), ..sea };
        let x = if s > 0.0 { 100.0 - x } else { x };
        out.extend(glare(at, [x, 41.0], 1.15, -turn * s)?);
        out.push(Figure {
            lines: vec![line(sea.path(&smooth(&[[50.0 + 3.6 * s, 38.0], [50.0 + 5.2 * s, 38.6], [50.0 + 6.0 * s, 37.2]], 3)), 1.1, Nib::Edge)],
            ..Figure::default()
        });
    }
    out.push(ripples(sea, rng, [50.0, -1.0], 30.0, 3));
    out.insert(0, waves(sea, rng, &[[8.0, 6.0], [93.0, 5.0]]));
    Ok(out)
}
