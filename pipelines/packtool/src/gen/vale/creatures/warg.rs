//! A warg: the great wolf of the northern tales, its shoulders as high as a bear's under a ragged mane, its head heavy and
//! low, its fangs long. Its poses: snarling; sitting back to howl; at a run; on a rock, looking out over the land.

use super::super::form::{Space, eye, smooth, teeth};
use super::{
    BoolOp, Figure, Flesh, Nib, Own, Tone, add, brush, combine, dark, faint, ground, hairs, line, locks, mark, mul, only, part_of, poly, rounded, unit,
};
use crate::hand::{HandError, V, rotate};
use crate::rng::Stream;

/// A wolf's head in profile, looking along x from the middle of its skull, about twenty-six units long; its jaws open by
/// `gape` (0 to 1).
fn head(sea: Space, rng: &mut Stream, own: Own, gape: f64) -> Result<Vec<Figure>, HandError> {
    let own = Own { turn: own.turn + rng.range(-0.006, 0.006), ..own };
    let mut out = Vec::new();
    let hinge = [7.0, -2.6];
    let jaw = |q: V| add(hinge, rotate([q[0] - hinge[0], q[1] - hinge[1]], 0.062 * (1.0 - gape)));
    let hand = own.hand(sea);
    // The far ear, then the near one, laid back.
    let ear = |d: V| [[-3.4, 6.0], [-4.6, 11.0], [-6.4, 18.0], [-0.4, 14.6], [4.6, 8.6]].map(|q| add(q, d));
    out.push(Flesh::small(sea, 1.0).shape(&own.to(&smooth(&ear([5.0, 0.8]), 4)))?.drawn(rng)?);
    let upper = smooth(&[hinge, [11.0, -0.6], [16.0, 0.4], [21.0, -0.4], [24.6, 0.4]], 5);
    // Shut, the jaws meet along the upper lip.
    let shut = gape <= 0.15;
    let jaw = |q: V| if shut { add(q, [0.4, 6.2]) } else { jaw(q) };
    let lower: Vec<V> = if shut { upper.clone() } else { smooth(&[hinge, [11.0, -5.2], [16.0, -6.8], [21.4, -7.2]], 5).into_iter().map(jaw).collect() };
    if !shut {
        let maw: Vec<V> = upper.iter().take(19).chain(lower.iter().rev().skip(1)).copied().collect();
        out.push(dark(sea, &own.to(&maw))?);
        let tongue = [[9.0, -4.4], [14.0, -4.0], [19.6, -4.6], [20.4, -6.0], [14.0, -6.6]].map(jaw);
        out.push(Flesh::small(sea, 0.8).mass(&own.to(&tongue))?.drawn(rng)?);
        out.push(teeth(sea, rng, &sea.path(&own.to(&upper[4..19])), 5, 2.0 * own.size, hand)?);
        out.push(teeth(sea, rng, &sea.path(&own.to(&lower[5..15])), 5, 1.9 * own.size, -hand)?);
    }
    // The skull and the lower jaw, a notch between them.
    let over = smooth(&[[-6.0, 7.0], [0.0, 9.2], [5.0, 9.8], [9.4, 8.6], [12.6, 5.8], [18.0, 5.0], [23.0, 5.2], [26.0, 4.6], [26.6, 2.8], [24.6, 0.4]], 5);
    let under: Vec<V> =
        smooth(&[[21.4, -7.2], [22.4, -8.6], [20.0, -10.0], [13.0, -9.8], [6.0, if shut { -13.0 } else { -9.4 }]], 5).into_iter().map(jaw).collect();
    let cheek = locks(rng, &smooth(&[[4.0, -8.6], [-1.0, -7.0], [-5.0, -2.0], [-6.0, 7.0]], 6), 5, -1.0, 4.4, 0.4);
    let ring: Vec<V> = over.iter().chain(upper.iter().rev()).chain(&lower).chain(&under).chain(&cheek).copied().collect();
    let mut skull = Flesh { hatch: None, ..Flesh::new(sea, 1.7 * own.size) }.shape(&own.to(&ring))?.joined(own.one([-6.0, 8.0]), 2.6 * own.size).drawn(rng)?;
    // A long fang above and one below, the lips drawn up from them.
    let wrinkles = [[[13.0, 1.6], [14.6, 2.8], [16.4, 3.8]], [[16.0, 1.6], [17.4, 2.6], [19.2, 3.6]], [[19.2, 1.2], [20.4, 2.2], [21.8, 3.2]]];
    skull.lines.extend(wrinkles.map(|w| faint(sea, &own.to(&w), 0.6)));
    skull.lines.push(mark(sea, &own.to(&[[23.4, 3.4], [24.8, 3.6], [25.4, 2.4]]), 0.9));
    skull.lines.push(mark(sea, &own.to(&[[1.0, 1.6], [3.4, -1.2], [3.6, -4.6]]), 0.6));
    skull.lines.push(mark(sea, &own.to(&[[-1.6, 3.4], [0.2, 0.0], [0.0, -3.4]]), 0.5));
    if shut {
        skull.lines.push(line(sea.path(&own.to(&upper)), 0.9, Nib::Edge));
    }
    out.push(skull);
    let nose = rounded(&[[23.6, 5.2], [26.2, 5.2], [27.0, 3.6], [25.6, 2.4]], 4);
    out.push(dark(sea, &own.to(&nose))?);
    let mut fangs = vec![[[20.4, 0.0], [21.8, -4.6], [23.4, 0.3]]];
    if shut {
        fangs.push([[15.6, 0.3], [16.6, -2.4], [17.8, 0.2]]);
    }
    if !shut {
        fangs.push([[18.0, -7.0], [19.6, -2.8], [20.8, -7.2]].map(jaw));
    }
    for fang in fangs {
        out.push(Flesh::small(sea, 0.5).shape(&own.to(&fang))?.drawn(rng)?);
    }
    out.push(Flesh::small(sea, 1.2).shape(&own.to(&smooth(&ear([0.0, 0.0]), 4)))?.joined(own.one([0.8, 6.0]), 3.6 * own.size).drawn(rng)?);
    out.push(only(vec![faint(sea, &own.to(&[[0.6, 9.0], [-2.6, 11.6], [-5.0, 15.0]]), 0.7), faint(sea, &own.to(&[[-1.6, 8.0], [-3.4, 10.4]]), 0.6)]));
    // A small eye under a brow that comes down hard over it.
    out.push(eye(sea.to(own.one([9.6, 5.4])), 1.35 * own.size * sea.unit, [hand, 0.1])?);
    let lid = [[6.0, 7.6], [9.0, 7.2], [12.4, 4.6], [12.6, 6.4], [9.4, 9.0], [6.2, 8.8]];
    let mut brow = Flesh::small(sea, 0.4).shape(&own.to(&lid))?.joined(own.one([9.4, 9.0]), 1.7 * own.size).drawn(rng)?;
    brow.lines = vec![line(sea.path(&own.to(&smooth(&[[5.4, 7.4], [9.0, 7.0], [12.8, 4.4]], 4))), 1.4, Nib::Stroke)];
    out.push(brow);
    Ok(out)
}

/// A paw at the end of a leg: `at` its middle on the ground.
fn paw(at: V, size: f64) -> Vec<V> {
    rounded(&[[-3.4, 0.0], [-3.0, 3.4], [0.6, 4.4], [4.6, 3.2], [6.0, 1.0], [5.2, -0.4]].map(|q| add(at, mul(q, size))), 5)
}

/// Its claws and the clefts between its toes.
fn toes(sea: Space, at: V, size: f64) -> Vec<super::Line> {
    [2.0, 3.9]
        .into_iter()
        .map(|x| mark(sea, &[add(at, mul([x, 2.6], size)), add(at, mul([x + 0.7, 1.4], size)), add(at, mul([x + 0.6, 0.0], size))], 0.6))
        .collect()
}

/// A leg: its knots from the shoulder or the hip to the ankle, and where its paw stands.
struct Leg<'a>(&'a [[f64; 3]], V);

/// A warg's body: its back and its belly, each from the rump forward; its legs, near and far, fore and hind; its tail.
struct Build<'a> {
    back: &'a [V],
    belly: &'a [V],
    near: [Leg<'a>; 2],
    far: [Leg<'a>; 2],
    tail: &'a [[f64; 3]],
    /// Rows of hair inside the mane and along the flank: where, and which way.
    hair: &'a [V],
}

impl Build<'_> {
    fn drawn(&self, sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
        let mut out = Vec::new();
        // The tail: a brush, its hair standing off both ways.
        let ring = brush(rng, self.tail, 5, 2.4, 0.9);
        let mut tail = Flesh::new(sea, 2.0).shape(&ring)?.drawn(rng)?;
        let middle: Vec<V> = self.tail.iter().map(|k| [k[0], k[1]]).collect();
        tail.lines.push(faint(sea, &middle, 0.55));
        out.push(tail);
        for Leg(knots, at) in &self.far {
            out.push(Flesh::far(sea).limb(knots)?.shape(&paw(*at, 0.85))?.drawn(rng)?);
        }
        // The mane stands up along the back, highest over the shoulders.
        let (back, belly) = (smooth(self.back, 7), smooth(self.belly, 7));
        let half = back.len() / 2;
        let mane: Vec<V> = locks(rng, &back[..=half], 7, 1.0, 1.7, -0.2)
            .into_iter()
            .chain(locks(rng, &back[half..].iter().rev().copied().collect::<Vec<V>>(), 7, -1.0, 4.2, 0.55).into_iter().rev())
            .collect();
        let under = locks(rng, &belly.iter().rev().copied().collect::<Vec<V>>(), 9, 1.0, 1.9, 0.7);
        let ring: Vec<V> = mane.into_iter().chain(under).collect();
        // Its pelt is darkest along the back, down to a ragged edge, deepest at the shoulders.
        let n = back.len() - 1;
        let at = |i: usize, depth: f64| {
            let (a, b) = (back[i.saturating_sub(1)], back[(i + 1).min(n)]);
            let along = unit([b[0] - a[0], b[1] - a[1]]).unwrap_or([1.0, 0.0]);
            let t = i as f64 / n as f64;
            add(back[i], mul([along[1], -along[0]], depth * (0.75 + 1.1 * t * t)))
        };
        let edge: Vec<V> = (0..=n).map(|i| at(i, 5.2)).rev().collect();
        let saddle: Vec<V> = back.iter().copied().chain(locks(rng, &edge, 10, 1.0, 2.6, 0.7)).collect();
        let saddle = poly(&sea.path(&saddle))?;
        let mut body = Flesh::new(sea, 5.0).shape(&ring)?;
        let mut clefts = Vec::new();
        for Leg(knots, at) in &self.near {
            body = body.limb(knots)?.shape(&paw(*at, 1.0))?;
            clefts.extend(toes(sea, *at, 1.0));
        }
        let mut body = body.drawn(rng)?;
        body.lines.extend(clefts);
        // Where the near legs lie over the body: the line of the thigh and of the shoulder.
        for (n, Leg(knots, _)) in self.near.iter().enumerate() {
            let [x, y, r] = knots[0];
            let bow = if n == 0 {
                [[x - 0.7 * r, y + 0.9 * r], [x + 0.55 * r, y + 0.75 * r], [x + 1.0 * r, y - 0.2 * r], [x + 0.75 * r, y - 1.0 * r]]
            } else {
                [[x + 0.1 * r, y + 1.1 * r], [x - 0.75 * r, y + 0.4 * r], [x - 0.85 * r, y - 0.5 * r], [x - 0.6 * r, y - 1.1 * r]]
            };
            body.lines.push(mark(sea, &bow, 0.75));
        }
        if let Some(whole) = &body.body {
            let saddle = combine(&saddle, whole, BoolOp::Intersection)?;
            body.faces.push((Tone::Round(1), saddle));
        }
        for (depth, step, from) in [(2.2, 3, 2), (5.0, 4, 4), (8.4, 6, 9)] {
            for i in (from..n).step_by(step) {
                let (a, b) = (at(i, depth + rng.range(-0.6, 0.6)), at(i.saturating_sub(4), depth + 1.6));
                let way = unit([b[0] - a[0], b[1] - a[1]]).unwrap_or([-1.0, 0.0]);
                body.lines.push(faint(sea, &[a, add(a, add(mul(way, 1.8), [0.0, 0.25])), add(a, mul(way, rng.range(3.0, 4.4)))], 0.62));
            }
        }
        body.lines.extend(hairs(sea, rng, self.hair, [-1.0, -0.55], 4.2));
        out.push(body);
        Ok(out)
    }
}

/// The warg in its `pose`.
pub(super) fn warg(sea: Space, rng: &mut Stream, pose: u32) -> Result<Vec<Figure>, HandError> {
    match pose {
        0 => snarling(sea, rng),
        1 => howling(sea, rng),
        2 => running(sea, rng),
        _ => on_a_rock(sea, rng),
    }
}

fn snarling(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let build = Build {
        back: &[[14.0, 34.0], [18.0, 42.0], [28.0, 45.0], [38.0, 48.0], [48.0, 57.0], [57.0, 60.0], [66.0, 56.0], [73.0, 48.0]],
        belly: &[[20.0, 26.0], [32.0, 26.0], [44.0, 23.0], [56.0, 20.0], [66.0, 22.0], [73.0, 30.0], [76.0, 38.0]],
        near: [
            Leg(&[[24.0, 35.0, 9.6], [28.6, 24.0, 6.4], [21.4, 15.0, 3.6], [22.6, 4.0, 3.0]], [22.6, 0.4]),
            Leg(&[[60.0, 36.0, 9.0], [58.6, 24.0, 6.0], [62.0, 13.0, 4.0], [61.0, 4.0, 3.5]], [61.4, 0.0]),
        ],
        far: [
            Leg(&[[32.0, 33.0, 7.0], [39.0, 22.0, 5.0], [33.6, 14.0, 3.2], [35.4, 5.0, 2.7]], [35.6, 2.2]),
            Leg(&[[68.0, 32.0, 6.6], [73.0, 21.0, 4.8], [79.0, 12.0, 3.4], [80.0, 5.0, 3.0]], [80.4, 2.0]),
        ],
        tail: &[[17.0, 38.0, 2.6], [10.0, 34.0, 4.0], [5.6, 25.0, 4.6], [5.0, 16.0, 3.0], [7.0, 9.0, 0.5]],
        hair: &[[52.0, 53.0], [58.0, 55.0], [64.0, 51.0], [49.0, 47.0], [56.0, 48.0], [62.0, 45.0], [68.0, 45.0], [42.0, 42.0], [36.0, 36.0], [44.0, 33.0]],
    };
    let mut out = vec![ground(sea, rng, &[([24.0, 0.0], 7.0), ([63.0, 0.0], 8.0), ([82.0, 1.6], 5.0)], &[[46.0, 0.4], [94.0, 1.0]])];
    out.extend(build.drawn(sea, rng)?);
    out.extend(head(sea, rng, Own::new([72.0, 43.0], -0.03, 1.06), 1.0)?);
    Ok(out)
}

fn howling(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let build = Build {
        back: &[[17.0, 8.0], [17.0, 20.0], [24.0, 33.0], [34.0, 43.0], [42.0, 50.0], [48.0, 56.0], [53.0, 58.0]],
        belly: &[[34.0, 6.0], [46.0, 12.0], [54.0, 19.0], [62.0, 25.0], [67.0, 34.0], [66.0, 44.0], [63.0, 50.0]],
        near: [
            Leg(&[[31.0, 16.0, 12.4], [36.0, 9.0, 7.0], [30.0, 4.0, 3.4], [40.0, 3.0, 3.0]], [42.0, 0.0]),
            Leg(&[[56.0, 34.0, 8.4], [59.0, 22.0, 5.4], [59.0, 12.0, 3.7], [59.0, 4.0, 3.4]], [59.4, 0.0]),
        ],
        far: [
            Leg(&[[44.0, 12.0, 4.0], [48.0, 6.0, 3.0]], [48.6, 2.2]),
            Leg(&[[64.0, 34.0, 5.4], [69.0, 22.0, 4.4], [70.0, 12.0, 3.2], [70.4, 5.0, 2.9]], [70.8, 2.0]),
        ],
        tail: &[[21.0, 7.0, 3.0], [14.0, 4.4, 3.8], [7.0, 5.6, 4.0], [3.0, 11.0, 2.8], [3.6, 17.0, 0.5]],
        hair: &[[38.0, 42.0], [44.0, 46.0], [50.0, 47.0], [56.0, 45.0], [46.0, 38.0], [52.0, 38.0], [60.0, 40.0], [34.0, 34.0], [40.0, 31.0], [24.0, 26.0]],
    };
    let mut out = vec![ground(sea, rng, &[([30.0, 0.0], 16.0), ([62.0, 0.0], 8.0)], &[[84.0, 0.6], [90.0, 0.2]])];
    out.extend(build.drawn(sea, rng)?);
    out.extend(head(sea, rng, Own::new([55.0, 51.0], 0.15, 0.96), 0.55)?);
    Ok(out)
}

fn running(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let build = Build {
        back: &[[14.0, 40.0], [20.0, 46.0], [30.0, 47.0], [42.0, 48.0], [52.0, 56.0], [62.0, 59.0], [72.0, 54.0]],
        belly: &[[22.0, 33.0], [34.0, 33.0], [46.0, 29.0], [58.0, 27.0], [68.0, 31.0], [74.0, 38.0]],
        near: [
            Leg(&[[24.0, 39.0, 9.2], [25.0, 26.0, 6.4], [14.0, 21.0, 3.6], [6.0, 12.0, 2.9]], [4.6, 8.4]),
            Leg(&[[62.0, 41.0, 9.0], [71.0, 29.0, 5.8], [82.0, 24.0, 3.9], [89.0, 17.0, 3.3]], [90.0, 13.0]),
        ],
        far: [
            Leg(&[[31.0, 37.0, 7.0], [34.0, 24.0, 5.0], [24.0, 15.0, 3.2], [17.6, 7.6, 2.6]], [16.6, 4.2]),
            Leg(&[[68.0, 38.0, 6.4], [78.0, 33.0, 4.6], [87.0, 32.0, 3.2], [92.4, 27.6, 2.8]], [93.0, 24.6]),
        ],
        tail: &[[19.0, 43.0, 2.6], [12.0, 47.0, 3.8], [6.6, 52.0, 4.2], [4.0, 59.0, 2.6], [4.6, 65.0, 0.5]],
        hair: &[[54.0, 53.0], [61.0, 54.0], [67.0, 50.0], [50.0, 46.0], [57.0, 47.0], [64.0, 45.0], [44.0, 41.0], [38.0, 38.0], [47.0, 36.0]],
    };
    let mut out = vec![ground(sea, rng, &[([20.0, 1.0], 9.0), ([78.0, 1.0], 12.0)], &[[45.0, 0.2], [51.0, 0.6]])];
    // Clods thrown up behind.
    out.extend(build.drawn(sea, rng)?);
    out.extend(head(sea, rng, Own::new([73.0, 47.0], 0.01, 0.95), 0.8)?);
    for (at, r) in [([9.0, 3.6], 1.3), ([3.4, 5.4], 0.9), ([24.0, 2.6], 1.0)] {
        out.push(Flesh::small(sea, 0.7).shape(&[[-1.0, -0.4], [-0.3, 0.9], [0.9, 0.5], [0.8, -0.7]].map(|q| add(at, mul(q, r))))?.drawn(rng)?);
    }
    Ok(out)
}

fn on_a_rock(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let mut out = vec![ground(sea, rng, &[([48.0, 0.0], 27.0)], &[[8.0, 0.6], [92.0, 0.4]])];
    let crag = [
        [12.0, 0.0],
        [15.0, 8.0],
        [13.6, 13.0],
        [22.0, 20.0],
        [36.0, 21.0],
        [44.0, 25.0],
        [60.0, 26.0],
        [80.0, 27.4],
        [84.0, 23.0],
        [78.0, 17.0],
        [80.0, 10.0],
        [86.0, 5.0],
        [87.0, 0.0],
        [60.0, -2.2],
        [34.0, -1.8],
    ];
    let low = |q: V| [q[0], 0.74 * q[1]];
    let mut rock = Flesh::new(sea, 6.0).shape(&crag.map(low))?.drawn(rng)?;
    let edges: [&[V]; 6] = [
        &[[22.0, 20.0], [26.0, 12.0], [23.0, 4.0]],
        &[[44.0, 25.0], [40.0, 15.0], [44.0, 7.0], [41.0, 1.0]],
        &[[60.0, 26.0], [63.0, 17.0], [59.0, 10.0]],
        &[[40.0, 15.0], [31.0, 12.0]],
        &[[78.0, 17.0], [70.0, 15.0], [68.0, 8.0], [71.0, 2.0]],
        &[[53.0, 20.0], [51.0, 13.0]],
    ];
    rock.lines.extend(edges.map(|e| line(sea.path(&e.iter().map(|&q| low(q)).collect::<Vec<V>>()), 0.75, Nib::Stroke)));
    // Its faces that turn away.
    let faces: [&[V]; 2] = [
        &[[12.0, 0.0], [15.0, 8.0], [13.6, 13.0], [22.0, 20.0], [26.0, 12.0], [23.0, 4.0]],
        &[[40.0, 15.0], [44.0, 7.0], [41.0, 1.0], [23.0, 4.0], [26.0, 12.0], [31.0, 12.0]],
    ];
    for face in faces {
        let face = poly(&sea.path(&face.iter().map(|&q| low(q)).collect::<Vec<V>>()))?;
        rock.lines.extend(super::toned(sea, rng, &face, 1.7)?);
        rock.faces.push((Tone::Round(1), face));
    }
    out.push(rock);
    let build = Build {
        back: &[[13.0, 36.0], [17.0, 43.0], [28.0, 46.0], [39.0, 48.0], [49.0, 57.0], [58.0, 62.0], [66.0, 62.0], [71.0, 58.0]],
        belly: &[[20.0, 28.0], [32.0, 27.0], [44.0, 24.0], [56.0, 22.0], [66.0, 26.0], [73.0, 36.0], [76.0, 44.0]],
        near: [
            Leg(&[[24.0, 35.0, 9.6], [27.6, 24.0, 6.4], [19.4, 14.0, 3.6], [21.0, 0.0, 3.0]], [21.0, -4.0]),
            Leg(&[[61.0, 38.0, 9.0], [59.6, 26.0, 6.0], [61.0, 14.0, 4.0], [61.0, 5.0, 3.5]], [61.4, 1.0]),
        ],
        far: [
            Leg(&[[32.0, 33.0, 7.0], [38.0, 22.0, 5.0], [32.0, 13.0, 3.2], [34.0, 2.0, 2.7]], [34.0, -2.6]),
            Leg(&[[68.0, 36.0, 6.6], [72.0, 24.0, 4.8], [75.0, 14.0, 3.4], [76.0, 6.0, 3.0]], [76.4, 2.0]),
        ],
        tail: &[[16.0, 40.0, 2.6], [8.0, 41.0, 4.0], [1.0, 36.0, 4.6], [-4.0, 28.0, 3.0], [-6.0, 21.0, 0.5]],
        hair: &[[53.0, 56.0], [59.0, 57.0], [65.0, 54.0], [50.0, 48.0], [57.0, 49.0], [63.0, 47.0], [69.0, 47.0], [43.0, 42.0], [36.0, 37.0], [45.0, 34.0]],
    };
    let high = part_of(sea, [49.0, 18.6], 0.78);
    out.extend(build.drawn(high, rng)?);
    out.extend(head(high, rng, Own::new([72.0, 53.0], -0.012, 1.0), 0.0)?);
    Ok(out)
}
