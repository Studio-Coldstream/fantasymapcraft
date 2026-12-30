//! A centaur, always with a lance: a man from the waist up where a horse's neck would rise, his belly going down into the
//! horse's breast. Its poses: charging, the lance lowered; standing, the lance upright beside him; rearing, the lance held
//! high to strike; looking out over the land, a hand over his eyes.

use super::super::form::{Space, oval, smooth};
use super::{Figure, Flesh, Nib, Own, add, brush, dark, faint, ground, lerp, line, locks, mark, mul, only, pane, rounded, unit};
use crate::hand::{HandError, V, sub};
use crate::rng::Stream;

/// A horse's leg from the shoulder or the hip to the fetlock, and how its hoof is turned (0 flat on the ground).
struct Leg<'a>(&'a [[f64; 3]], f64);

impl Leg<'_> {
    fn hoof(&self) -> (Own, [V; 4]) {
        let [x, y, _] = self.0[self.0.len() - 1];
        (Own::new([x, y], self.1, 1.0), [[-2.3, -0.6], [-2.9, -4.4], [4.3, -4.4], [2.4, -0.2]])
    }

    /// The hoof, black, over the end of the leg.
    fn shod(&self, sea: Space) -> Result<Figure, HandError> {
        let (own, ring) = self.hoof();
        dark(sea, &own.to(&ring))
    }
}

/// The horse: its trunk from the croup to the breast, its near and far legs (hind, then fore) and its tail; and the man on it from
/// the breast to the neck.
struct Build<'a> {
    trunk: &'a [[f64; 3]],
    torso: &'a [[f64; 3]],
    near: [Leg<'a>; 2],
    far: [Leg<'a>; 2],
    tail: &'a [[f64; 3]],
}

impl Build<'_> {
    /// The tail and the far legs.
    fn behind(&self, sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
        let mut out = Vec::new();
        let hair = brush(rng, self.tail, 4, 1.8, 1.6);
        let mut tail = Flesh::new(sea, 1.6).shape(&hair)?.drawn(rng)?;
        for off in [-0.35, 0.3] {
            let run: Vec<V> = self.tail.iter().map(|k| [k[0], k[1] + off * k[2]]).collect();
            tail.lines.push(faint(sea, &run, 0.6));
        }
        out.push(tail);
        for leg in &self.far {
            out.push(Flesh::far(sea).limb(leg.0)?.drawn(rng)?);
            out.push(leg.shod(sea)?);
        }
        Ok(out)
    }

    /// The horse and the man in one, with the near legs.
    fn body(&self, sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
        let mut flesh = Flesh::new(sea, 3.6).limb(self.trunk)?.limb(self.torso)?;
        for leg in &self.near {
            flesh = flesh.limb(leg.0)?;
        }
        let mut body = flesh.drawn(rng)?;
        // The haunch and the shoulder over the trunk.
        for (n, leg) in self.near.iter().enumerate() {
            let ([x, y, r], [kx, ky, _]) = (leg.0[0], leg.0[1]);
            let down = unit(sub([kx, ky], [x, y])).unwrap_or([0.0, -1.0]);
            let side = [-down[1], down[0]];
            let s = if n == 0 { 1.0 } else { -1.0 };
            let at = |a: f64, d: f64| add([x, y], add(mul(side, s * a * r), mul(down, d * r)));
            body.lines.push(mark(sea, &[at(0.35, -0.85), at(0.92, -0.25), at(0.86, 0.5), at(0.62, 1.05)], 0.75));
        }
        // Muscles of the man: breast, belly, and the hair of the horse's coat beginning at his waist.
        let t = smooth(self.torso, 8);
        let last = t.len() - 1;
        let at = |share: f64, u: f64| {
            let i = ((last as f64 * share) as usize).min(last - 1);
            let way = unit([t[i + 1][0] - t[i][0], t[i + 1][1] - t[i][1]]).unwrap_or([0.0, 1.0]);
            add([t[i][0], t[i][1]], mul([way[1], -way[0]], u * t[i][2]))
        };
        body.lines.push(mark(sea, &[at(0.6, -0.1), at(0.585, 0.35), at(0.62, 0.75), at(0.7, 0.92)], 0.75));
        body.lines.push(mark(sea, &[at(0.5, 0.42), at(0.485, 0.66), at(0.5, 0.86)], 0.5));
        body.lines.push(mark(sea, &[at(0.42, 0.42), at(0.405, 0.66), at(0.42, 0.86)], 0.5));
        for u in [-0.8, -0.5, -0.2, 0.1, 0.4, 0.7] {
            let from = at(0.3 + 0.05 * u * u, u);
            body.lines.push(faint(sea, &[from, add(from, [-0.3, -1.4]), add(from, [-0.9, -2.6])], 0.7));
        }
        let mut out = vec![body];
        for leg in &self.near {
            out.push(leg.shod(sea)?);
        }
        Ok(out)
    }
}

/// The man's head in profile, looking along x from the middle of his skull, about twelve units high: long hair that flies out
/// `behind` him, a beard, a hard brow.
fn head(sea: Space, rng: &mut Stream, own: Own, behind: V) -> Result<Vec<Figure>, HandError> {
    let mut out = Vec::new();
    // The hair behind: from the crown down the back of the neck, its locks along `behind`.
    let tip = add([-4.0, -1.0], behind);
    let mane = brush(rng, &[[0.0, 1.8, 4.2], [lerp([-3.0, 0.0], tip, 0.35)[0], lerp([0.0, 0.0], tip, 0.35)[1], 3.6], [tip[0], tip[1], 0.7]], 3, 1.5, 1.4);
    let mut hair = Flesh { weight: 0.85, ..Flesh::small(sea, 1.4) }.shape(&own.to(&mane))?.drawn(rng)?;
    for y in [1.6, -0.6] {
        hair.lines.push(faint(
            sea,
            &own.to(&[[-2.6, y + 0.6], lerp([-2.6, y], [tip[0], tip[1] + 0.4 * y], 0.5), lerp([-2.6, y], [tip[0], tip[1] + 0.3 * y], 0.8)]),
            0.6,
        ));
    }
    out.push(hair);
    let face = smooth(
        &[
            [-3.6, 3.0],
            [-0.6, 5.8],
            [3.2, 4.8],
            [4.8, 2.6],
            [4.6, 1.5],
            [6.0, 0.2],
            [7.1, -1.0],
            [5.2, -1.7],
            [5.7, -2.6],
            [5.0, -3.6],
            [5.0, -5.4],
            [1.0, -6.0],
            [-3.0, -4.0],
        ],
        4,
    );
    let mut skull = Flesh { weight: 0.85, ..Flesh::small(sea, 0.8) }.shape(&own.to(&face))?.joined(own.one([-3.4, -1.0]), 3.6 * own.size).drawn(rng)?;
    skull.lines.push(line(sea.path(&own.to(&smooth(&[[1.9, 2.7], [3.6, 2.5], [5.0, 1.7]], 3))), 1.0, Nib::Stroke));
    out.push(skull);
    out.push(dark(sea, &own.to(&oval([3.5, 1.0], 0.75, 1.1)))?);
    // The hair over his brow and past his ear.
    let fringe = locks(rng, &smooth(&[[3.6, 4.8], [1.0, 3.4], [-0.6, 0.6], [-1.6, -2.6]], 4), 3, -1.0, 1.0, 0.6);
    let cap: Vec<V> = smooth(&[[-1.6, -2.6], [-4.6, 0.6], [-3.6, 4.6], [0.4, 6.8], [3.6, 4.8]], 5).into_iter().chain(fringe).collect();
    out.push(Flesh { weight: 0.75, ..Flesh::small(sea, 0.6) }.shape(&own.to(&cap))?.joined(own.one([-4.6, 0.6]), 3.0 * own.size).drawn(rng)?);
    out.push(only([[[1.6, 5.4], [-1.0, 4.0], [-2.4, 1.0]], [[-0.4, 5.8], [-2.6, 3.8], [-3.4, 1.6]]].map(|s| faint(sea, &own.to(&s), 0.55)).into()));
    let chin = locks(rng, &smooth(&[[5.6, -2.9], [6.6, -5.4], [5.6, -9.4], [2.4, -7.0], [-1.0, -2.4]], 5), 5, -1.0, 0.9, 0.8);
    let beard: Vec<V> = smooth(&[[-1.0, -2.4], [1.4, -2.4], [3.2, -3.4], [5.6, -2.9]], 4).into_iter().chain(chin).collect();
    let mut beard = Flesh { weight: 0.75, ..Flesh::small(sea, 1.0) }.shape(&own.to(&beard))?.drawn(rng)?;
    beard.lines.push(faint(sea, &own.to(&[[2.0, -4.0], [3.6, -6.0], [4.6, -7.8]]), 0.6));
    out.push(beard);
    Ok(out)
}

/// An arm from the shoulder to the hand, its fist closed round something or not.
fn arm(sea: Space, rng: &mut Stream, knots: &[[f64; 3]], far: bool) -> Result<Figure, HandError> {
    let [x, y, r] = knots[0];
    let hand = knots[knots.len() - 1];
    let made = if far { Flesh::far(sea) } else { Flesh { weight: 0.9, ..Flesh::small(sea, 1.4) } };
    made.limb(knots)?.shape(&oval([hand[0], hand[1]], 2.7, 0.95))?.joined([x, y], if far { 0.0 } else { 0.9 * r }).drawn(rng)
}

/// The knuckles of a fist at `at`, its fingers lying along `way`.
fn knuckles(sea: Space, at: V, way: V) -> Figure {
    let side = [-way[1], way[0]];
    only([-1.2, 0.0, 1.2].map(|d| faint(sea, &[add(at, add(mul(side, d), mul(way, -0.6))), add(at, add(mul(side, d), mul(way, 1.9)))], 0.6)).into())
}

/// A lance from its butt to its point: a shaft thickest at the grip, a leaf of steel, a pennon that flies off `flag`.
fn lance(sea: Space, butt: V, point: V, flag: V) -> Result<Vec<Figure>, HandError> {
    let way = unit(sub(point, butt)).unwrap_or([1.0, 0.0]);
    let side = [-way[1], way[0]];
    let neck = add(point, mul(way, -9.0));
    let at = |along: f64, off: f64| add(add(neck, mul(way, along)), mul(side, off));
    let pole: Vec<V> = [add(butt, mul(side, 0.95)), at(0.0, 0.7), at(0.0, -0.7), add(butt, mul(side, -0.95))].into();
    let root = at(-1.6, 0.0);
    let cloth: Vec<V> = smooth(&[root, add(add(root, mul(flag, 0.5)), [0.0, 0.9]), add(root, flag)], 5)
        .into_iter()
        .chain([add(add(root, mul(flag, 0.74)), mul(way, -2.6))])
        .chain(smooth(&[add(add(root, flag), mul(way, -5.0)), add(add(root, mul(flag, 0.5)), mul(way, -4.6)), at(-6.6, 0.0)], 5))
        .collect();
    let steel = [at(-0.6, 0.0), at(1.6, 1.9), at(3.4, 1.6), point, at(3.4, -1.6), at(1.6, -1.9)];
    let mut blade = pane(sea, &steel, 0.75, false)?;
    blade.faces.push((super::Tone::Round(1), super::poly(&sea.path(&[at(-0.6, 0.0), point, at(3.4, -1.6), at(1.6, -1.9)]))?));
    blade.lines.push(line(sea.path(&[at(-0.6, 0.0), add(point, mul(way, -1.5))]), 0.45, Nib::Texture));
    Ok(vec![pane(sea, &cloth, 0.7, true)?, pane(sea, &pole, 0.7, false)?, blade])
}

/// The centaur in its `pose`.
pub(super) fn centaur(sea: Space, rng: &mut Stream, pose: u32) -> Result<Vec<Figure>, HandError> {
    match pose {
        0 => charging(sea, rng),
        1 => standing(sea, rng),
        2 => rearing(sea, rng),
        _ => looking_out(sea, rng),
    }
}

fn charging(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let build = Build {
        trunk: &[[21.0, 41.0, 11.0], [33.0, 39.6, 10.4], [44.0, 39.4, 10.6], [54.0, 41.6, 11.0]],
        torso: &[[54.0, 41.0, 10.0], [59.0, 50.0, 7.8], [61.4, 59.0, 7.6], [63.0, 66.0, 7.4], [65.0, 72.0, 3.4], [66.4, 76.0, 3.0]],
        near: [
            Leg(&[[21.0, 38.0, 10.6], [19.0, 27.0, 6.2], [9.4, 22.0, 3.3], [6.0, 13.0, 2.1], [4.6, 9.4, 2.2]], -0.13),
            Leg(&[[55.0, 38.0, 8.0], [65.0, 33.0, 4.6], [75.0, 32.4, 3.0], [82.0, 26.0, 2.1], [85.0, 23.4, 2.1]], 0.08),
        ],
        far: [
            Leg(&[[28.0, 36.0, 8.0], [33.0, 25.0, 5.0], [25.0, 17.0, 3.0], [26.0, 9.0, 2.0], [27.0, 6.0, 2.0]], -0.06),
            Leg(&[[59.0, 36.0, 6.6], [69.0, 25.0, 4.0], [73.0, 17.0, 2.8], [66.0, 11.6, 2.0], [63.0, 10.0, 2.0]], -0.2),
        ],
        tail: &[[12.0, 46.0, 2.0], [6.0, 50.0, 3.4], [-1.0, 48.0, 3.4], [-8.0, 42.0, 0.6]].map(|[x, y, r]: [f64; 3]| [x * 0.8 + 3.0, y, r]),
    };
    let whole = sea;
    let sea = super::part_of(sea, [49.0, 0.0], 0.93);
    let mut out = vec![ground(whole, rng, &[([22.0, 1.0], 12.0), ([70.0, 1.0], 14.0)], &[[44.0, 0.4], [50.0, 0.0]])];
    out.extend(build.behind(sea, rng)?);
    out.push(arm(sea, rng, &[[67.0, 66.0, 3.3], [72.0, 60.0, 2.8], [77.0, 56.4, 2.2]], true)?);
    out.extend(build.body(sea, rng)?);
    out.extend(head(sea, rng, Own::new([68.4, 78.0], -0.03, 1.12), [-9.0, 1.4])?);
    out.extend(lance(sea, [31.0, 61.4], [103.0, 52.6], [-7.0, 9.6])?);
    out.push(arm(sea, rng, &[[59.4, 66.0, 4.5], [51.6, 60.0, 3.5], [54.6, 55.8, 2.9], [61.4, 57.4, 2.1]], false)?);
    out.push(knuckles(sea, [61.6, 57.0], [0.0, 1.0]));
    Ok(out)
}

fn standing(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let build = Build {
        trunk: &[[25.0, 40.0, 10.8], [36.0, 38.6, 10.4], [47.0, 38.4, 10.6], [57.0, 40.0, 10.8]],
        torso: &[[57.0, 40.0, 10.0], [60.4, 49.0, 7.8], [61.0, 58.0, 7.6], [61.4, 65.6, 7.6], [62.0, 72.0, 3.4], [62.6, 75.6, 3.0]],
        near: [
            Leg(&[[25.0, 38.0, 10.4], [28.0, 27.0, 6.0], [19.6, 18.6, 3.4], [20.4, 9.0, 2.2], [22.0, 5.0, 2.2]], 0.0),
            Leg(&[[57.0, 36.0, 7.8], [58.0, 25.0, 4.6], [58.4, 17.4, 3.2], [58.0, 9.0, 2.1], [59.6, 5.0, 2.2]], 0.0),
        ],
        far: [
            Leg(&[[31.0, 36.0, 8.0], [36.0, 26.0, 5.0], [29.4, 19.0, 3.0], [30.4, 11.0, 2.0], [32.0, 7.0, 2.0]], 0.0),
            Leg(&[[62.0, 35.0, 6.4], [70.0, 27.0, 4.0], [73.6, 20.6, 2.9], [67.6, 14.0, 2.0], [66.0, 11.4, 2.0]], -0.13),
        ],
        tail: &[[15.4, 44.0, 2.0], [9.6, 41.0, 3.2], [7.0, 31.0, 3.8], [8.0, 20.0, 3.0], [10.6, 12.0, 0.6]],
    };
    let mut out = vec![ground(sea, rng, &[([25.0, 0.4], 8.0), ([60.0, 0.4], 6.0), ([80.0, 0.8], 3.0)], &[[43.0, 0.4], [90.0, 0.4]])];
    out.extend(build.behind(sea, rng)?);
    out.extend(build.body(sea, rng)?);
    out.extend(head(sea, rng, Own::new([64.4, 77.6], 0.0, 1.12), [-3.6, -8.4])?);
    out.extend(lance(sea, [80.0, 0.6], [80.6, 89.0], [13.0, 1.6])?);
    // The near hand on the lance, the other on his hip, behind him.
    out.push(arm(sea, rng, &[[59.0, 65.4, 4.6], [62.6, 55.4, 3.6], [71.0, 55.4, 2.8], [79.4, 60.0, 2.1]], false)?);
    out.push(knuckles(sea, [80.0, 60.2], [1.0, 0.0]));
    Ok(out)
}

fn rearing(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let s = super::part_of(sea, [46.0, 0.0], 0.87);
    let build = Build {
        trunk: &[[30.0, 31.0, 10.8], [37.0, 39.0, 10.2], [45.0, 46.0, 10.2], [52.0, 53.0, 10.4]],
        torso: &[[51.0, 52.0, 9.8], [57.4, 59.6, 7.7], [59.4, 68.0, 7.4], [60.4, 74.4, 7.4], [62.0, 80.4, 3.3], [63.0, 83.6, 3.0]],
        near: [
            Leg(&[[30.0, 30.0, 10.6], [39.0, 21.0, 6.0], [29.0, 14.0, 3.4], [29.6, 7.6, 2.2], [31.0, 5.0, 2.2]], 0.0),
            Leg(&[[55.0, 49.0, 7.8], [66.0, 45.0, 4.6], [75.0, 48.0, 3.1], [80.0, 40.0, 2.1], [79.6, 36.6, 2.1]], -0.09),
        ],
        far: [
            Leg(&[[36.0, 31.0, 8.0], [48.0, 21.0, 5.0], [41.0, 13.6, 3.0], [43.0, 8.6, 2.0], [44.6, 6.6, 2.0]], 0.0),
            Leg(&[[58.0, 52.0, 6.4], [70.0, 55.0, 4.0], [80.0, 59.0, 2.8], [87.0, 53.0, 2.0], [87.6, 50.0, 2.0]], -0.05),
        ],
        tail: &[[20.6, 29.0, 2.0], [13.0, 29.0, 3.2], [7.0, 21.0, 3.8], [5.0, 11.0, 3.0], [1.0, 5.0, 0.6]],
    };
    let mut out = vec![ground(sea, rng, &[([33.0, 0.4], 9.0), ([46.0, 1.4], 6.0)], &[[66.0, 0.4], [16.0, 0.0]])];
    out.extend(build.behind(s, rng)?);
    out.push(arm(s, rng, &[[65.0, 74.0, 3.3], [74.0, 72.0, 2.8], [81.0, 77.0, 2.2]], true)?);
    out.extend(build.body(s, rng)?);
    out.extend(head(s, rng, Own::new([65.4, 85.6], -0.04, 1.1), [-7.0, -5.0])?);
    out.extend(lance(s, [30.0, 101.6], [107.0, 83.0], [-12.6, -6.0])?);
    out.push(arm(s, rng, &[[56.6, 74.4, 4.6], [46.4, 80.0, 3.6], [46.0, 89.0, 2.8], [50.6, 95.6, 2.1]], false)?);
    out.push(knuckles(s, [50.8, 96.0], [0.24, 0.97]));
    Ok(out)
}

fn looking_out(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let build = Build {
        trunk: &[[25.0, 41.0, 10.8], [36.0, 40.0, 10.4], [47.0, 40.4, 10.6], [57.0, 43.0, 10.8]],
        torso: &[[57.0, 43.0, 10.0], [61.4, 51.6, 7.8], [63.6, 60.0, 7.6], [65.4, 67.0, 7.6], [68.0, 73.0, 3.4], [69.6, 76.4, 3.0]],
        near: [
            Leg(&[[25.0, 38.0, 10.4], [30.0, 28.0, 6.0], [21.6, 19.0, 3.4], [20.0, 10.0, 2.2], [20.6, 6.4, 2.2]], -0.1),
            Leg(&[[57.0, 39.0, 7.8], [60.0, 28.0, 4.6], [61.0, 20.0, 3.2], [60.6, 12.0, 2.1], [62.2, 8.4, 2.2]], 0.0),
        ],
        far: [
            Leg(&[[31.0, 37.0, 8.0], [38.0, 27.0, 5.0], [32.0, 19.0, 3.0], [33.0, 10.6, 2.0], [34.6, 6.6, 2.0]], 0.0),
            Leg(&[[63.0, 38.0, 6.4], [67.0, 28.0, 4.0], [69.0, 21.0, 2.9], [69.0, 14.4, 2.0], [70.4, 11.0, 2.0]], 0.0),
        ],
        tail: &[[15.4, 45.0, 2.0], [8.6, 46.0, 3.2], [4.4, 38.0, 3.8], [6.6, 28.0, 3.0], [3.6, 20.0, 0.6]],
    };
    let rise = smooth(&[[2.0, 0.0], [24.0, 0.6], [44.0, 2.4], [60.0, 4.6], [76.0, 5.6], [90.0, 2.0], [97.0, 0.0]], 6);
    let mut out =
        vec![only(vec![mark(sea, &rise, 0.9)]), ground(sea, rng, &[([28.0, 0.0], 9.0), ([70.0, 1.0], 12.0)], &[[84.0, 3.6], [46.0, 2.6], [11.0, 0.4]])];
    out.extend(build.behind(sea, rng)?);
    // The far hand comes up from before him to shade his eyes.
    out.push(arm(sea, rng, &[[70.0, 67.0, 3.4], [81.0, 66.0, 3.0], [89.0, 71.0, 2.6], [83.4, 80.0, 2.1]], true)?);
    out.extend(build.body(sea, rng)?);
    out.extend(head(sea, rng, Own::new([72.6, 78.0], -0.01, 1.12), [-4.6, -7.4])?);
    let palm = rounded(&[[-3.6, 1.4], [0.0, 2.5], [6.6, 1.9], [7.4, 0.7], [3.0, 0.1], [-2.6, -0.5]], 5);
    out.push(pane(sea, &Own::new([80.6, 81.6], -0.02, 1.0).to(&palm), 0.8, false)?);
    // The lance lies over his near shoulder.
    out.extend(lance(sea, [93.0, 46.6], [31.0, 88.6], [-6.0, -10.0])?);
    out.push(arm(sea, rng, &[[62.4, 66.0, 4.6], [62.0, 54.4, 3.6], [70.0, 52.0, 2.9], [78.0, 56.4, 2.1]], false)?);
    out.push(knuckles(sea, [78.2, 56.6], [0.55, 0.83]));
    Ok(out)
}
