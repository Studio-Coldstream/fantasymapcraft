//! A cyclops: one of the one-eyed giants of the Greek tales, big-bellied and barefoot, a fleece about his loins. His poses:
//! strolling, a knotted club over his shoulder; hurling a rock; sitting down with a sheep under his arm, fond of it; and
//! peering over a hill at whoever lives behind it.

use super::super::form::{Space, oval, smooth};
use super::super::sea::leviathan_tree as tree;
use super::{Figure, Flesh, HandError, Nib, Own, Stream, Tone, V, add, dark, faint, ground, line, locks, mark, mul, only, pane, part_of, poly, rounded, stone};

/// His face from the front, about its middle, some twenty units high: how he looks out of his one eye, and whether he means
/// well.
struct Face {
    own: Own,
    look: V,
    fond: bool,
}

impl Face {
    /// The head without what hangs over a hill's edge: skull, ears, hair, the eye under its one brow, the mouth and the beard.
    fn drawn(&self, sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
        let (own, k) = (self.own, self.own.size);
        let mut out = Vec::new();
        for s in [-1.0, 1.0] {
            let ear = rounded(&[[8.0, -1.6], [8.6, 3.0], [12.0, 4.8], [13.4, 2.0], [11.6, -2.2]].map(|[x, y]| [s * x, y]), 5);
            let mut ear = Flesh::small(sea, 1.0 * k).shape(&own.to(&ear))?.drawn(rng)?;
            ear.lines.push(mark(sea, &own.to(&[[9.8, 2.6], [11.6, 2.8], [11.0, 0.0]].map(|[x, y]| [s * x, y])), 0.6));
            out.push(ear);
        }
        let skull = rounded(&[[-8.8, -5.0], [-9.4, 2.0], [-7.2, 8.4], [0.0, 11.2], [7.2, 8.4], [9.4, 2.0], [8.8, -5.0], [0.0, -10.0]], 6);
        let mut face = Flesh { hatch: None, ..Flesh::new(sea, 2.2 * k) }.shape(&own.to(&skull))?.drawn(rng)?;
        // Folds on his forehead.
        face.lines.push(mark(sea, &own.to(&[[-3.4, 8.2], [0.0, 8.9], [3.4, 8.2]]), 0.6));
        out.push(face);
        // Hair round the back of his bald crown.
        for s in [-1.0, 1.0] {
            let path = smooth(&[[5.4, 9.8], [9.6, 6.6], [10.8, 2.0], [9.6, -2.6]].map(|[x, y]| [s * x, y]), 6);
            let outer = locks(rng, &path, 4, s, 2.4, 0.5);
            let inner = smooth(&[[7.6, -1.6], [8.0, 3.0], [6.6, 7.0], [5.4, 9.8]].map(|[x, y]| [s * x, y]), 4);
            let ring: Vec<V> = outer.into_iter().chain(inner).collect();
            let mut tuft = pane(sea, &own.to(&ring), 0.7, true)?;
            tuft.lines.push(faint(sea, &own.to(&[[7.6, 7.4], [9.2, 4.4], [9.2, 0.4]].map(|[x, y]| [s * x, y])), 0.6));
            out.push(tuft);
        }
        out.extend(self.eye(sea, rng)?);
        // The mouth, and the beard round it.
        let rim = if self.fond { [[-4.6, -4.8], [0.0, -7.4], [4.6, -4.8]] } else { [[-4.8, -7.4], [0.0, -5.8], [4.8, -7.2]] };
        let path = smooth(&[[-9.0, -1.6], [-9.2, -7.0], [-5.6, -13.0], [0.0, -15.4], [5.6, -13.0], [9.2, -7.0], [9.0, -1.6]], 6);
        let outer = locks(rng, &path, 9, -1.0, 2.0, 0.15);
        let inner = smooth(&[[9.0, -1.6], [6.6, -3.6], [3.4, -4.2], [0.0, -4.9], [-3.4, -4.2], [-6.6, -3.6], [-9.0, -1.6]], 5);
        let mut beard = pane(sea, &own.to(&outer.into_iter().chain(inner).collect::<Vec<V>>()), 0.85, true)?;
        for x in [-6.4, -3.6, 0.0, 3.6, 6.4] {
            beard.lines.push(faint(
                sea,
                &own.to(&[[x, -8.8 + 0.2 * f64::abs(x)], [0.86 * x + 0.4, -11.0 + 0.2 * f64::abs(x)], [0.7 * x, -13.4 + 0.25 * f64::abs(x)]]),
                0.7,
            ));
        }
        out.push(beard);
        let mouth = smooth(&rim, 6);
        let lip: Vec<V> = mouth.iter().rev().map(|q| add(*q, [0.0, if self.fond { 1.0 } else { -2.0 } * (1.0 - (q[0] / 5.0) * (q[0] / 5.0))])).collect();
        out.push(dark(sea, &own.to(&mouth.iter().copied().chain(lip).collect::<Vec<V>>()))?);
        out.push(only(vec![mark(sea, &own.to(&rim), 1.2)]));
        // Two teeth that stand up past his lip.
        for x in [-2.6, 2.4] {
            let foot = if self.fond { -6.6 } else { -7.6 };
            out.push(pane(sea, &own.to(&[[x - 0.95, foot], [x - 0.5, foot + 2.7], [x + 0.6, foot + 2.6], [x + 0.95, foot]]), 0.6, false)?);
        }
        out.extend(self.nose(sea, rng)?);
        Ok(out)
    }

    fn nose(&self, sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
        let (own, k) = (self.own, self.own.size);
        let ring = rounded(&[[-1.4, 0.0], [-1.9, -1.6], [-3.4, -3.0], [-2.4, -4.6], [0.0, -5.0], [2.4, -4.6], [3.4, -3.0], [1.9, -1.6], [1.4, 0.0]], 4);
        let mut nose = Flesh::small(sea, 0.9 * k).shape(&own.to(&ring))?.joined(own.one([0.0, 0.0]), 1.7 * k).drawn(rng)?;
        for s in [-1.0, 1.0] {
            nose.lines.push(mark(sea, &own.to(&[[0.7, -4.0], [1.5, -3.6], [2.1, -4.0]].map(|[x, y]| [s * x, y])), 0.8));
        }
        Ok(vec![nose])
    }

    /// The eye in the middle of his forehead.
    fn eye(&self, sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
        let own = self.own;
        let at = |points: &[V]| own.to(&points.iter().map(|&q| add(q, [0.0, 3.4])).collect::<Vec<V>>());
        let socket = poly(&sea.path(&at(&oval([0.0, 0.0], 5.4, 0.92))))?;
        let ball = pane(sea, &at(&oval([0.0, 0.0], 4.4, 0.92)), 1.0, false)?;
        let iris = mul(self.look, 1.3);
        let mut out = vec![Figure { body: None, faces: vec![(Tone::Round(1), socket)], ..Figure::default() }, ball];
        out.push(only(vec![super::line(sea.path(&at(&super::closed(&oval(iris, 2.5, 1.0)))), 0.7, Nib::Edge)]));
        let pupil = poly(&sea.path(&at(&oval(iris, 1.6, 1.05))))?;
        let glint = poly(&sea.path(&at(&oval(add(iris, [-0.5, 0.6]), 0.42, 1.0))))?;
        let pupil = super::combine(&pupil, &glint, super::BoolOp::Difference)?;
        out.push(Figure { faces: vec![(Tone::Black, pupil)], ..Figure::default() });
        // One brow right across, and folds under the eye.
        let (mid, end) = if self.fond { (5.0, 2.6) } else { (1.9, 3.5) };
        let low = smooth(&[[-6.4, end], [-3.0, 0.5 * (mid + end) - 0.2], [0.0, mid - 0.7], [3.0, 0.5 * (mid + end) - 0.2], [6.4, end]], 5);
        let high = locks(
            rng,
            &smooth(&[[-6.6, end + 0.6], [-3.0, 0.5 * (mid + end) + 1.7], [0.0, mid + 1.2], [3.0, 0.5 * (mid + end) + 1.7], [6.6, end + 0.6]], 5),
            6,
            1.0,
            1.0,
            0.3,
        );
        let brow: Vec<V> = low.into_iter().chain(high.into_iter().rev()).collect();
        if !self.fond {
            // The lid that the brow presses down.
            let lid = [[-4.4, 3.4], [-4.3, 1.2], [0.0, 0.8], [4.3, 1.2], [4.4, 3.4]];
            let mut lid = pane(sea, &at(&lid), 0.4, true)?;
            lid.lines = vec![mark(sea, &at(&[[-4.4, 1.1], [0.0, 0.7], [4.4, 1.1]]), 1.2)];
            out.push(lid);
        }
        out.push(Figure { faces: vec![(Tone::Black, poly(&sea.path(&at(&brow)))?)], ..Figure::default() });
        out.push(only(vec![mark(sea, &at(&[[-3.6, -4.0], [0.0, -5.0], [3.6, -4.0]]), 0.6)]));
        Ok(out)
    }
}

/// A bare foot, its heel at the origin, pointing along x.
fn foot(at: V, turned: f64) -> Vec<V> {
    rounded(&[[-5.4, 0.0], [-5.6, 5.0], [-1.0, 8.4], [5.0, 6.0], [11.0, 3.6], [12.4, 1.2], [10.6, -0.4], [2.0, -0.6]].map(|[x, y]| add(at, [turned * x, y])), 6)
}

fn toes(sea: Space, at: V, turned: f64) -> Vec<super::Line> {
    [(6.6, 3.6), (8.6, 3.2), (10.4, 2.6)]
        .into_iter()
        .map(|(x, y)| mark(sea, &[add(at, [turned * x, y]), add(at, [turned * (x + 0.8), 0.45 * y]), add(at, [turned * (x + 0.3), -0.2])], 0.6))
        .collect()
}

/// An arm from the shoulder to a fist.
fn arm(sea: Space, rng: &mut Stream, knots: &[[f64; 3]], behind: bool) -> Result<Figure, HandError> {
    let [x, y, r] = knots[0];
    let [hx, hy, hr] = knots[knots.len() - 1];
    let flesh = Flesh { hatch: Some(1.6), ..Flesh::new(sea, 2.4) }.limb(knots)?.shape(&oval([hx, hy], hr + 1.3, 0.95))?;
    if behind { flesh.drawn(rng) } else { flesh.joined([x, y], 0.95 * r).drawn(rng) }
}

/// The knuckles of a fist at `at`, the fingers closed along `way`.
fn knuckles(sea: Space, at: V, way: V, size: f64) -> Figure {
    let side = [-way[1], way[0]];
    only(
        [-1.9, 0.0, 1.9]
            .map(|d| mark(sea, &[add(at, mul(add(mul(side, d), mul(way, -0.4)), size)), add(at, mul(add(mul(side, 1.05 * d), mul(way, 3.4)), size))], 0.6))
            .into(),
    )
}

/// The fleece about his loins, `top` its upper edge from left to right, hanging to locks `long` below.
fn fleece(sea: Space, rng: &mut Stream, top: [V; 3], foot: [V; 3]) -> Result<Figure, HandError> {
    let hem = locks(rng, &smooth(&foot, 8), 7, -1.0, 3.2, -0.1);
    let ring: Vec<V> = hem.into_iter().chain(smooth(&top, 6).into_iter().rev()).collect();
    let mut f = pane(sea, &ring, 0.9, true)?;
    let mid = |t: f64, d: f64| {
        let at = |p: [V; 3]| smooth(&p, 8)[(16.0 * t) as usize];
        super::lerp(at(top), at(foot), d)
    };
    for (t, d) in [(0.1, 0.4), (0.24, 0.7), (0.34, 0.35), (0.48, 0.75), (0.56, 0.4), (0.7, 0.7), (0.8, 0.4), (0.92, 0.66)] {
        let c = mid(t, d);
        f.lines.push(faint(sea, &[add(c, [-1.5, 0.8]), add(c, [0.0, -0.9]), add(c, [1.5, 0.7])], 0.7));
    }
    f.lines.push(mark(sea, &top.map(|q| add(q, [0.0, -1.8])), 0.6));
    Ok(f)
}

/// His belly and breast: the line under the breasts, the navel, hair.
fn chest(sea: Space, at: V, k: f64) -> Figure {
    let to = |points: &[V]| points.iter().map(|&q| add(at, mul(q, k))).collect::<Vec<V>>();
    only(vec![
        mark(sea, &to(&[[-13.0, 12.6], [-8.0, 9.6], [-1.6, 12.0]]), 0.75),
        mark(sea, &to(&[[1.6, 12.0], [8.0, 9.4], [13.0, 12.2]]), 0.75),
        mark(sea, &to(&[[-0.8, -4.0], [0.3, -5.6], [1.2, -3.8]]), 0.9),
        faint(sea, &to(&[[-1.6, 6.0], [-0.8, 4.6]]), 0.7),
        faint(sea, &to(&[[1.4, 5.0], [2.0, 3.6]]), 0.7),
        faint(sea, &to(&[[0.0, 2.6], [0.4, 1.0]]), 0.7),
        faint(sea, &to(&[[-8.0, 11.8], [-7.4, 11.9]]), 1.0),
        faint(sea, &to(&[[7.6, 11.6], [8.2, 11.7]]), 1.0),
    ])
}

/// A sheep, looking along x: a fleece like a cloud, a dark face, thin legs, `down` how they hang.
fn sheep(sea: Space, rng: &mut Stream, own: Own, legs: [V; 4], startled: bool) -> Result<Vec<Figure>, HandError> {
    let mut out = Vec::new();
    for [x, y] in legs {
        let top = [0.86 * x, -3.0];
        out.push(only(vec![line(sea.path(&own.to(&[top, [x, y]])), 1.9, Nib::Edge)]));
    }
    let wool: Vec<V> = (0..11)
        .flat_map(|k| {
            let at = |t: f64, r: f64| {
                let q = crate::hand::rotate([1.0, 0.0], (f64::from(k) + t) / 11.0);
                [8.6 * r * q[0], 5.8 * r * q[1]]
            };
            [at(0.0, 0.93), at(0.22, 1.1), at(0.5, 1.17), at(0.78, 1.1)]
        })
        .collect();
    let mut body = Flesh { weight: 0.85, ..Flesh::small(sea, 1.8 * own.size) }.shape(&own.to(&wool))?.drawn(rng)?;
    for c in [[-4.6, 1.8], [-1.0, 3.0], [-2.6, -1.4], [1.6, -0.4], [-6.0, -1.4]] {
        body.lines.push(faint(sea, &own.to(&[add(c, [-1.2, 0.5]), add(c, [0.0, -0.8]), add(c, [1.2, 0.5])]), 0.7));
    }
    out.push(body);
    let face = rounded(&[[7.0, 5.4], [10.6, 5.0], [12.8, 1.6], [12.6, -1.2], [10.4, -1.4], [7.6, 1.4]], 5);
    out.push(dark(sea, &own.to(&face))?);
    let ear = smooth(&[[7.6, 4.8], [5.0, 4.6], [3.6, 2.8], [6.0, 3.0], [7.8, 3.8]], 3);
    out.push(pane(sea, &own.to(&ear), 0.6, true)?);
    let r = if startled { 1.25 } else { 0.8 };
    let ball = poly(&sea.path(&own.to(&oval([9.4, 3.3], r, 1.0))))?;
    let pupil = poly(&sea.path(&own.to(&oval([9.6, 3.3], 0.42 * r, 1.0))))?;
    out.push(Figure { body: Some(ball.clone()), faces: vec![(Tone::Pale, ball), (Tone::Black, pupil)], ..Figure::default() });
    let curl = [[6.0, 6.0], [7.0, 7.6], [9.0, 7.0], [9.6, 5.6], [8.0, 5.0]];
    out.push(Flesh { weight: 0.7, ..Flesh::small(sea, 0.6) }.mass(&own.to(&curl))?.drawn(rng)?);
    Ok(out)
}

/// The cyclops in his `pose`.
pub(super) fn cyclops(sea: Space, rng: &mut Stream, pose: u32) -> Result<Vec<Figure>, HandError> {
    match pose {
        0 => strolling(sea, rng),
        1 => hurling(sea, rng),
        2 => sitting(sea, rng),
        _ => peering(sea, rng),
    }
}

/// A knotted club from its grip to its head.
fn club(sea: Space, rng: &mut Stream, grip: V, head: V) -> Result<Figure, HandError> {
    let at = |t: f64, off: f64| {
        let way = crate::hand::sub(head, grip);
        let side = crate::hand::unit([-way[1], way[0]]).unwrap_or([1.0, 0.0]);
        add(super::lerp(grip, head, t), mul(side, off))
    };
    let ring = rounded(
        &[
            at(0.0, 2.0),
            at(0.3, 2.4),
            at(0.52, 3.8),
            at(0.62, 5.6),
            at(0.7, 4.8),
            at(0.86, 6.8),
            at(0.97, 5.6),
            at(1.02, 0.6),
            at(0.98, -4.8),
            at(0.84, -6.8),
            at(0.74, -5.2),
            at(0.6, -4.8),
            at(0.3, -2.4),
            at(0.0, -2.0),
        ],
        5,
    );
    let mut club = Flesh::new(sea, 3.0).shape(&ring)?.drawn(rng)?;
    for (t, off) in [(0.66, 1.4), (0.86, -1.8), (0.84, 3.4)] {
        let c = at(t, off);
        club.lines.push(line(sea.path(&super::closed(&oval(c, 1.3, 0.8))), 0.6, Nib::Texture));
    }
    for off in [-0.8, 0.9] {
        club.lines.push(faint(sea, &[at(0.2, off), at(0.36, 1.2 * off), at(0.54, 1.7 * off)], 0.7));
    }
    Ok(club)
}

fn strolling(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let mut out = vec![ground(sea, rng, &[([33.0, 1.4], 11.0), ([72.0, 0.0], 12.0)], &[[52.0, 0.6], [94.0, 0.8], [12.0, 1.0]])];
    // The arm that swings behind him.
    let mut far = arm(sea, rng, &[[67.0, 60.0, 7.0], [79.0, 50.0, 5.8], [84.0, 38.0, 4.6], [85.0, 34.0, 4.4]], true)?;
    far.lines.push(mark(sea, &[[82.0, 34.0], [82.6, 30.6]], 0.6));
    out.push(far);
    out.push(knuckles(sea, [85.4, 33.6], [0.1, -1.0], 1.0));
    let mut body = Flesh::new(sea, 5.4)
        .mass(&[[29.0, 40.0], [26.0, 52.0], [30.0, 64.0], [42.0, 70.0], [58.0, 70.0], [70.0, 63.0], [73.0, 50.0], [69.0, 38.0], [58.0, 32.0], [40.0, 32.0]])?
        .limb(&[[39.0, 34.0, 10.0], [34.0, 22.0, 7.8], [31.0, 9.0, 5.6]])?
        .limb(&[[60.0, 34.0, 10.4], [68.0, 23.0, 7.8], [69.0, 9.0, 5.6]])?
        .shape(&foot([31.0, 1.4], 1.0))?
        .shape(&foot([69.0, 0.0], 1.0))?
        .drawn(rng)?;
    body.lines.extend(toes(sea, [31.0, 1.4], 1.0));
    body.lines.extend(toes(sea, [69.0, 0.0], 1.0));
    body.lines.push(mark(sea, &[[64.0, 22.0], [67.0, 24.6], [71.0, 23.0]], 0.7));
    body.lines.push(mark(sea, &[[30.6, 22.0], [33.0, 24.0], [36.6, 22.4]], 0.7));
    out.push(body);
    out.push(chest(sea, [50.0, 46.0], 1.0));
    out.push(fleece(sea, rng, [[26.6, 42.0], [50.0, 34.0], [73.0, 41.0]], [[27.0, 30.0], [50.0, 23.0], [74.0, 28.0]])?);
    let face = Face { own: Own::new([53.0, 75.0], -0.01, 1.12), look: [0.9, -0.1], fond: false };
    out.push(club(sea, rng, [38.0, 47.0], [5.0, 84.0])?);
    out.extend(face.drawn(sea, rng)?);
    out.push(
        Flesh { hatch: Some(1.6), ..Flesh::new(sea, 2.4) }
            .limb(&[[32.0, 60.0, 7.4], [23.0, 52.0, 6.6], [15.6, 42.0, 5.6]])?
            .joined([32.0, 60.0], 7.0)
            .drawn(rng)?,
    );
    out.push(arm(sea, rng, &[[15.6, 41.6, 5.4], [25.0, 45.0, 5.0], [36.0, 51.4, 4.2]], false)?);
    out.push(knuckles(sea, [36.0, 52.2], [0.3, 0.95], 0.95));
    Ok(out)
}

fn hurling(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let whole = sea;
    let sea = part_of(sea, [51.0, 0.0], 0.92);
    let mut out = vec![ground(whole, rng, &[([22.0, 0.6], 11.0), ([82.0, 0.4], 12.0)], &[[50.0, 0.6], [6.0, 0.4]])];
    // The rock, on a hand held high behind him.
    out.push(stone(sea, rng, &[[-1.0, 80.0], [-3.0, 90.0], [5.0, 98.0], [18.0, 100.0], [29.0, 95.0], [32.0, 85.0], [25.0, 76.0], [10.0, 73.0]], 0.68, false)?);
    out.push(only(vec![
        line(sea.path(&[[8.0, 93.0], [12.0, 88.0], [9.0, 83.0]]), 0.6, Nib::Stroke),
        line(sea.path(&[[12.0, 88.0], [18.0, 87.0]]), 0.6, Nib::Stroke),
    ]));
    // The arm he aims with.
    out.push(arm(sea, rng, &[[63.0, 58.0, 6.8], [78.0, 58.0, 5.6], [91.0, 61.0, 4.2]], true)?);
    for (n, turn) in [(0, 0.055), (1, 0.015), (2, -0.03), (3, -0.08)] {
        let way = crate::hand::rotate([1.0, 0.0], turn);
        let from = add([92.0, 61.4], [0.6, 2.4 - 1.7 * f64::from(n)]);
        out.push(
            Flesh::small(sea, 0.7)
                .limb(&[[from[0], from[1], 1.6], [from[0] + 4.6 * way[0], from[1] + 4.6 * way[1], 1.4], [from[0] + 8.0 * way[0], from[1] + 8.0 * way[1], 1.1]])?
                .joined([92.0, 61.0], 3.6)
                .drawn(rng)?,
        );
    }
    let mut body = Flesh::new(sea, 5.4)
        .mass(&[[27.0, 40.0], [22.0, 52.0], [26.0, 64.0], [38.0, 70.0], [54.0, 69.0], [66.0, 62.0], [69.0, 50.0], [66.0, 38.0], [56.0, 32.0], [38.0, 32.0]])?
        .limb(&[[36.0, 35.0, 10.0], [25.0, 25.0, 8.0], [19.0, 9.0, 5.6]])?
        .limb(&[[58.0, 35.0, 10.4], [74.0, 28.0, 8.0], [80.0, 9.0, 5.6]])?
        .shape(&foot([19.0, 0.6], 1.0))?
        .shape(&foot([80.0, 0.4], 1.0))?
        .drawn(rng)?;
    body.lines.extend(toes(sea, [19.0, 0.6], 1.0));
    body.lines.extend(toes(sea, [80.0, 0.4], 1.0));
    body.lines.push(mark(sea, &[[70.0, 28.4], [74.0, 30.0], [77.6, 26.6]], 0.7));
    body.lines.push(mark(sea, &[[21.0, 25.0], [24.6, 27.0], [28.6, 24.0]], 0.7));
    out.push(body);
    out.push(chest(sea, [46.0, 46.0], 1.0));
    out.push(fleece(sea, rng, [[24.0, 43.0], [48.0, 34.0], [69.6, 41.0]], [[21.0, 31.0], [48.0, 24.0], [76.0, 29.0]])?);
    out.extend(Face { own: Own::new([50.0, 75.0], 0.012, 1.12), look: [1.0, 0.1], fond: false }.drawn(sea, rng)?);
    out.push(arm(sea, rng, &[[28.0, 60.0, 7.4], [13.0, 60.0, 6.2], [11.0, 72.0, 5.0], [14.0, 78.0, 4.4]], false)?);
    // Fingers up round the rock.
    for (x, y) in [(9.6, 79.0), (13.4, 80.4), (17.2, 79.6)] {
        out.push(Flesh::small(sea, 0.7).limb(&[[x, y - 2.0, 1.7], [x - 0.3, y + 1.6, 1.6], [x + 0.2, y + 4.4, 1.4]])?.joined([14.0, 76.4], 3.4).drawn(rng)?);
    }
    Ok(out)
}

fn sitting(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let mut out = vec![ground(sea, rng, &[([14.0, 0.0], 12.0), ([50.0, 0.0], 20.0), ([88.0, 0.0], 10.0)], &[[31.0, -0.6], [70.0, -0.4]])];
    let body = Flesh::new(sea, 5.6)
        .mass(&[[25.0, 8.0], [22.0, 26.0], [27.0, 44.0], [40.0, 53.0], [60.0, 53.0], [73.0, 44.0], [78.0, 26.0], [75.0, 8.0], [50.0, 0.0]])?
        .drawn(rng)?;
    out.push(body);
    out.push(chest(sea, [50.0, 29.0], 1.1));
    out.push(fleece(sea, rng, [[24.0, 16.0], [50.0, 12.0], [76.0, 16.0]], [[26.0, 5.0], [50.0, 2.6], [74.0, 5.0]])?);
    out.extend(Face { own: Own::new([53.0, 63.0], 0.03, 1.2), look: [-0.9, -0.5], fond: true }.drawn(sea, rng)?);
    // His legs stuck out before him, the soles of his feet towards us.
    for (s, x) in [(-1.0, 50.0), (1.0, 50.0)] {
        let to = |q: V| [x + s * q[0], q[1]];
        let leg = [[21.0, 11.0, 9.6], [30.0, 9.6, 8.4], [38.0, 9.0, 7.0]].map(|k| [to([k[0], k[1]])[0], k[1], k[2]]);
        let mut leg = Flesh::new(sea, 3.4).limb(&leg)?.joined(to([18.0, 12.0]), 9.4).drawn(rng)?;
        leg.lines.push(mark(sea, &[[27.0, 16.0], [29.6, 13.6], [28.6, 10.8]].map(to), 0.7));
        out.push(leg);
        let sole = rounded(&[[36.4, 1.0], [35.6, 9.0], [36.6, 17.0], [41.0, 19.6], [46.6, 18.0], [48.6, 11.0], [46.4, 2.0], [41.0, -0.8]].map(to), 6);
        let mut sole = Flesh::new(sea, 2.0).shape(&sole)?;
        for (a, b, r) in [(37.0, 19.4, 2.7), (40.8, 21.4, 2.2), (44.0, 21.0, 2.0), (46.6, 19.6, 1.8), (48.6, 17.2, 1.6)] {
            sole = sole.shape(&oval(to([a, b]), r, 1.0))?;
        }
        let mut sole = sole.drawn(rng)?;
        sole.lines.push(mark(sea, &[[37.6, 14.6], [42.0, 13.4], [46.8, 14.4]].map(to), 0.7));
        sole.lines.push(mark(sea, &[[38.6, 5.0], [41.4, 6.4], [45.0, 5.0]].map(to), 0.6));
        for (a, b) in [(38.9, 18.6), (42.4, 19.6), (45.4, 18.8), (47.6, 16.8)] {
            sole.lines.push(mark(sea, &[[a, b - 0.6], [a + 0.1, b + 1.6]].map(to), 0.6));
        }
        out.push(sole);
    }
    // The sheep under his arm, which had other plans.
    out.extend(sheep(sea, rng, Own { back: true, ..Own::new([21.0, 38.0], 0.0, 1.36) }, [[-5.4, -10.0], [-2.6, -10.6], [3.4, -10.4], [6.0, -9.6]], true)?);
    out.push(arm(sea, rng, &[[34.0, 45.0, 7.2], [28.0, 38.0, 6.0], [24.0, 30.0, 4.9], [18.4, 28.0, 4.2]], false)?);
    out.push(knuckles(sea, [17.6, 28.0], [-1.0, 0.1], 0.9));
    // The other hand on his knee.
    out.push(arm(sea, rng, &[[67.0, 45.0, 7.2], [81.0, 37.0, 6.0], [81.0, 25.0, 5.0], [77.0, 19.6, 4.4]], false)?);
    out.push(knuckles(sea, [76.6, 19.4], [-0.5, -0.86], 1.0));
    Ok(out)
}

fn peering(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let face = Face { own: Own::new([48.0, 48.0], 0.012, 2.15), look: [0.5, -0.8], fond: false };
    let mut out = face.drawn(sea, rng)?;
    // The hill he looks over, and a lower one before it.
    let far = [[0.0, 0.0], [5.0, 13.0], [14.0, 24.0], [26.0, 32.0], [40.0, 36.6], [56.0, 36.6], [70.0, 32.0], [82.0, 24.0], [92.0, 13.0], [98.0, 0.0]];
    let near = [[45.0, -2.6], [54.0, 8.0], [66.0, 15.6], [78.0, 17.6], [89.0, 13.0], [96.0, 5.0], [100.0, -1.0]];
    let falls: [&[[V; 2]]; 2] = [
        &[
            [[27.0, 27.0], [20.0, 16.0]],
            [[36.0, 29.0], [32.0, 19.0]],
            [[12.0, 16.0], [8.0, 7.0]],
            [[50.0, 30.0], [48.0, 21.0]],
            [[63.0, 29.0], [66.0, 21.0]],
            [[77.0, 24.6], [82.0, 19.0]],
        ],
        &[[[62.0, 10.0], [57.0, 2.0]], [[86.0, 11.0], [90.0, 4.0]]],
    ];
    let tufts: [&[V]; 2] = [&[[8.6, 18.6], [38.4, 36.2], [60.0, 35.8], [88.4, 17.6], [44.0, 14.0], [18.0, 8.0]], &[[72.0, 17.2], [83.6, 16.6]]];
    for (n, crest) in [&far[..], &near[..]].into_iter().enumerate() {
        let crest = smooth(crest, 8);
        let (first, last) = (crest[0], crest[crest.len() - 1]);
        let hull: Vec<V> = crest.iter().copied().chain([[last[0] + 16.0, -40.0], [first[0] - 16.0, -40.0]]).collect();
        let foot = smooth(&[last, super::lerp(last, first, 0.25), super::lerp(last, first, 0.75), first], 5).into_iter().map(|q| add(q, [0.0, -1.6]));
        let ring: Vec<V> = crest.iter().copied().chain(foot).collect();
        let (body, mut faces) = super::super::form::round(sea, &sea.path(&ring), &sea.path(&hull), 6.0)?;
        // It is the land's own, whatever that is painted.
        faces[0].0 = Tone::Land;
        let mut lines = vec![line(sea.path(&crest), 1.3, Nib::Edge)];
        lines.extend(super::toned(sea, rng, &faces[2].1, 1.7)?);
        for &[from, to] in falls[n] {
            lines.push(faint(sea, &[from, add(super::lerp(from, to, 0.5), [0.6, 0.6]), to], 0.8));
        }
        out.push(Figure { body: Some(body), faces, lines, pressed: Vec::new() });
        out.push(ground(sea, rng, &[], tufts[n]));
        if n == 0 {
            out.extend(face.nose(sea, rng)?);
            // His fingers over the edge.
            for (x, y, lean) in [
                (13.6, 21.4, -0.5),
                (18.8, 25.4, -0.4),
                (24.0, 28.6, -0.3),
                (29.2, 31.2, -0.2),
                (66.0, 31.4, 0.2),
                (71.2, 29.0, 0.3),
                (76.4, 25.6, 0.4),
                (81.2, 21.6, 0.5),
            ] {
                let finger = [[x - 1.6 * lean, y + 2.8, 2.7], [x, y - 1.6, 2.6], [x + 2.0 * lean, y - 5.8, 2.3]];
                let mut f = Flesh { weight: 0.9, ..Flesh::small(sea, 1.0) }.limb(&finger)?.drawn(rng)?;
                f.lines.push(mark(sea, &[[x - 1.3 + 2.0 * lean, y - 5.4], [x + 2.0 * lean, y - 4.6], [x + 1.3 + 2.0 * lean, y - 5.4]], 0.6));
                out.push(f);
            }
        }
    }
    out.push(only(vec![mark(sea, &[[4.0, -1.6], [22.0, -2.6], [40.0, -2.0]], 0.8), mark(sea, &[[52.0, -3.6], [74.0, -4.2], [95.0, -2.6]], 0.8)]));
    // Who lives there has noticed nothing.
    for (x, y, size) in [(28.0, 9.0, 1.05), (22.0, 3.4, 0.95), (35.0, 3.0, 1.1)] {
        out.extend(tree(sea, [x, y], size, 0.0)?);
    }
    let grazing = [[-5.4, -9.0], [-3.4, -9.2], [3.4, -9.0], [5.2, -9.2]];
    out.extend(sheep(sea, rng, Own::new([68.0, 9.4], -0.02, 0.74), grazing, false)?);
    out.extend(sheep(sea, rng, Own { back: true, ..Own::new([84.0, 6.0], 0.02, 0.8) }, grazing, false)?);
    Ok(out)
}
