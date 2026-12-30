//! A dragon of the old tales: four legs and two wings, a crest of spines from its nape to the spade of its tail, horns laid
//! back. Its poses: in flight; coiled round its hoard; reared up, breathing fire; and asleep, smoke going up from its nostrils.

use super::super::form::{Limb, Space, eye, oval, smooth, teeth};
use super::{Figure, Flesh, HandError, Nib, Own, Stream, Tone, V, add, closed, dark, faint, ground, lerp, line, mark, mul, only, pane, poly, sub, unit};

/// Its head in profile, looking along x from the middle of its skull, about twenty-four units long; its jaws open by `gape`
/// (0 to 1); asleep or not.
fn head(sea: Space, rng: &mut Stream, own: Own, gape: f64, asleep: bool) -> Result<Vec<Figure>, HandError> {
    let own = Own { turn: own.turn + rng.range(-0.006, 0.006), ..own };
    let (k, hand) = (own.size, own.hand(sea));
    let mut out = Vec::new();
    // Two long horns, the far one behind the head.
    let horn = |d: V| -> Vec<V> {
        smooth(&[[0.0, 4.6], [-4.6, 8.0], [-10.6, 8.6], [-17.6, 11.4]], 6)
            .into_iter()
            .chain(smooth(&[[-17.6, 11.4], [-9.8, 11.6], [-2.4, 11.0], [4.0, 6.2]], 6))
            .map(|q| add(q, d))
            .collect()
    };
    out.push(Flesh::small(sea, 1.0 * k).shape(&own.to(&horn([3.4, 1.0])))?.drawn(rng)?);
    let hinge = [2.6, -2.4];
    let shut = gape < 0.12;
    let jaw = |q: V| add(hinge, super::rotate(sub(q, hinge), 0.075 * (1.0 - gape)));
    let upper = smooth(&[hinge, [7.0, -0.6], [12.0, 0.8], [17.0, 0.2], [21.0, 1.4]], 6);
    let lower: Vec<V> = if shut { upper.clone() } else { smooth(&[hinge, [7.0, -5.4], [12.0, -7.4], [17.8, -8.2]], 6).into_iter().map(jaw).collect() };
    if !shut {
        let maw: Vec<V> = upper.iter().take(22).chain(lower.iter().rev().skip(1)).copied().collect();
        out.push(dark(sea, &own.to(&maw))?);
        let long = [[6.0, -4.0, 1.3], [11.0, -4.6, 1.5], [15.6, -4.0, 1.1], [18.6, -5.4, 0.4]].map(|[x, y, r]| {
            let q = own.one(jaw([x, y - 1.0]));
            [q[0], q[1], r * k]
        });
        out.push(Flesh::small(sea, 0.7).limb(&long)?.drawn(rng)?);
        out.push(teeth(sea, rng, &sea.path(&own.to(&upper[7..23])), 6, 2.5 * k, hand)?);
        out.push(teeth(sea, rng, &sea.path(&own.to(&lower[7..18])), 5, 2.3 * k, -hand)?);
    }
    let over = smooth(&[[-4.0, 4.4], [0.0, 6.8], [4.4, 7.6], [8.0, 5.6], [12.0, 4.4], [16.0, 4.8], [19.4, 5.8], [21.8, 4.0], [21.0, 1.4]], 6);
    let under: Vec<V> = if shut {
        smooth(&[[21.0, 1.4], [20.6, -1.0], [17.0, -2.8], [11.0, -3.4], [5.0, -6.6], [-4.0, -5.4]], 6)
    } else {
        smooth(&[[17.8, -8.2], [18.4, -10.2], [14.0, -11.0], [8.0, -9.4], [3.0, -8.4], [-4.0, -5.4]], 6)
            .into_iter()
            .enumerate()
            .map(|(i, q)| if i < 22 { jaw(q) } else { q })
            .collect()
    };
    let ring: Vec<V> = over.iter().chain(upper.iter().rev()).chain(&lower).chain(&under).copied().collect();
    let mut skull = Flesh { hatch: None, ..Flesh::new(sea, 1.6 * k) }.shape(&own.to(&ring))?.joined(own.one([-4.8, -0.4]), 4.2 * k).drawn(rng)?;
    if shut {
        skull.lines.push(line(sea.path(&own.to(&upper)), 1.0, Nib::Edge));
        for x in [9.6, 13.4, 17.4] {
            let y = 0.5;
            skull.lines.push(line(sea.path(&own.to(&[[x - 0.7, y], [x, y - 1.9], [x + 0.8, y]])), 0.6, Nib::Edge));
        }
    }
    skull.lines.push(mark(sea, &own.to(&[[17.6, 4.2], [19.2, 4.3], [19.8, 3.2]]), 1.1));
    // Wrinkles up the snout, scales on the cheek.
    for x in [10.6, 12.8, 15.0] {
        skull.lines.push(faint(sea, &own.to(&[[x, 1.6], [x + 0.6, 2.6], [x + 0.4, 3.6]]), 0.6));
    }
    for c in [[0.6, 1.4], [2.8, -0.2], [-0.4, -1.2], [2.0, -3.6]] {
        skull.lines.push(faint(sea, &own.to(&[add(c, [0.4, 0.9]), add(c, [-0.5, 0.0]), add(c, [0.4, -0.9])]), 0.6));
    }
    out.push(skull);
    // Spikes behind the jaw.
    for (root, tip) in [([-2.4, 2.4], [-11.0, 4.0]), ([-2.0, -1.2], [-10.4, -2.6]), ([-1.0, -4.6], [-7.4, -9.0])] {
        let side = mul(unit(sub(tip, root)).unwrap_or([1.0, 0.0]), 2.3);
        let ring = [add(root, [-side[1], side[0]]), tip, add(root, [side[1], -side[0]]), add(root, mul(side, -0.9))];
        out.push(pane(sea, &own.to(&ring), 0.75, true)?);
    }
    if asleep {
        // The lid is down, its lashes of scale lying on the cheek.
        out.push(only(vec![
            mark(sea, &own.to(&[[3.8, 4.4], [5.0, 3.0], [7.0, 2.7], [9.2, 3.8]]), 1.3),
            mark(sea, &own.to(&[[5.0, 2.8], [4.6, 1.7]]), 0.7),
            mark(sea, &own.to(&[[7.2, 2.5], [7.4, 1.3]]), 0.7),
        ]));
    } else {
        out.push(eye(sea.to(own.one([6.6, 3.7])), 1.5 * k * sea.unit, [hand, 0.1])?);
        let lid = [[3.4, 6.6], [6.4, 5.4], [10.0, 3.0], [9.8, 5.0], [6.4, 7.4], [3.6, 7.6]];
        let mut brow = Flesh::small(sea, 0.4).shape(&own.to(&lid))?.drawn(rng)?;
        brow.lines = vec![line(sea.path(&own.to(&smooth(&[[2.8, 6.2], [6.4, 5.2], [10.6, 2.6]], 4))), 1.5, Nib::Stroke)];
        out.push(brow);
    }
    let mut near = Flesh::small(sea, 1.2 * k).shape(&own.to(&horn([0.0, 0.0])))?.joined(own.one([2.4, 5.4]), 2.5 * k).drawn(rng)?;
    for (a, b) in [([-3.8, 7.6], [-2.4, 10.8]), ([-7.2, 8.4], [-6.4, 11.4]), ([-10.8, 8.8], [-10.4, 11.5])] {
        near.lines.push(faint(sea, &own.to(&[a, lerp(lerp(a, b, 0.5), [2.0, 10.0], 0.08), b]), 0.65));
    }
    out.push(near);
    Ok(out)
}

/// Three toes with claws, the foot's middle at `own`.
fn talons(sea: Space, rng: &mut Stream, own: Own, far: bool) -> Result<Vec<Figure>, HandError> {
    let mut out = Vec::new();
    for (from, to, tip) in [([-0.6, 0.6], [-2.6, -0.4], [-5.0, -1.8]), ([0.2, 1.0], [5.0, 1.2], [8.0, -0.6]), ([0.0, 0.4], [3.4, -0.6], [6.0, -2.4])] {
        let along = unit(sub(to, from)).unwrap_or([1.0, 0.0]);
        let side = [-along[1], along[0]];
        out.push(dark(sea, &own.to(&[add(to, mul(side, 1.1)), tip, add(to, mul(side, -1.0))]))?);
        let toe = [(from, 1.8), (to, 1.4)].map(|(q, r)| {
            let q = own.one(q);
            [q[0], q[1], r * own.size]
        });
        let flesh = if far { Flesh::far(sea) } else { Flesh { weight: 0.8, ..Flesh::small(sea, 0.7) } };
        out.push(flesh.limb(&toe)?.drawn(rng)?);
    }
    Ok(out)
}

/// A leg from the hip or the shoulder to the ankle, and how its foot is turned.
struct Leg<'a>(&'a [[f64; 3]], f64);

impl Leg<'_> {
    fn foot(&self, sea: Space, rng: &mut Stream, far: bool) -> Result<Vec<Figure>, HandError> {
        let [x, y, r] = self.0[self.0.len() - 1];
        talons(sea, rng, Own::new([x, y], self.1, 0.44 * r + 0.1), far)
    }

    fn behind(&self, sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
        let mut out = vec![Flesh::far(sea).limb(self.0)?.drawn(rng)?];
        out.extend(self.foot(sea, rng, true)?);
        Ok(out)
    }
}

/// A wing: its shoulder, its elbow, its wrist, the tips of its fingers from the first, and where its skin meets the body
/// again.
struct Wing<'a> {
    arm: [V; 3],
    tips: &'a [V],
    root: V,
}

impl Wing<'_> {
    fn drawn(&self, sea: Space, rng: &mut Stream, far: bool) -> Result<Vec<Figure>, HandError> {
        let [shoulder, elbow, wrist] = self.arm;
        let mut out = Vec::new();
        // The skin hangs in bays between the fingers.
        let bay = |a: V, b: V| {
            let sag = lerp(lerp(a, b, 0.5), wrist, 0.2);
            smooth(&[a, sag, b], 6)
        };
        let ends: Vec<V> = self.tips.iter().copied().chain([self.root]).collect();
        let mut ring = vec![shoulder, elbow, wrist, ends[0]];
        for w in ends.windows(2) {
            ring.extend(bay(w[0], w[1]).into_iter().skip(1));
        }
        let mut skin = pane(sea, &ring, 0.95, far)?;
        if !far {
            // Each bay is dark on the side of it that turns from the light.
            for w in ends.windows(2) {
                let edge = bay(w[0], w[1]);
                let middle = edge[edge.len() / 2];
                let fold: Vec<V> =
                    smooth(&[wrist, add(lerp(wrist, middle, 0.55), [0.4, 0.6]), middle], 5).into_iter().chain(edge[edge.len() / 2..].iter().copied()).collect();
                skin.faces.push((Tone::Round(1), poly(&sea.path(&fold))?));
                skin.lines.push(faint(sea, &[lerp(wrist, middle, 0.45), lerp(wrist, middle, 0.7), lerp(wrist, middle, 0.92)], 0.6));
            }
        }
        out.push(skin);
        // The fingers, the arm, and the claw at the wrist.
        let bone = |knots: &[[f64; 3]]| if far { Flesh::far(sea).limb(knots) } else { Flesh { weight: 0.8, ..Flesh::small(sea, 0.8) }.limb(knots) };
        for (k, &tip) in self.tips.iter().enumerate() {
            let bow = if k == 0 { mul(sub(tip, wrist), 0.04) } else { [0.0, 0.0] };
            let knee = add(lerp(wrist, tip, 0.5), [-bow[1], bow[0]]);
            out.push(bone(&[[wrist[0], wrist[1], 1.25], [knee[0], knee[1], 0.95], [tip[0], tip[1], 0.35]])?.drawn(rng)?);
        }
        out.push(bone(&[[shoulder[0], shoulder[1], 3.2], [elbow[0], elbow[1], 2.3], [wrist[0], wrist[1], 1.7]])?.drawn(rng)?);
        let up = unit(sub(wrist, elbow)).unwrap_or([0.0, 1.0]);
        let side = [-up[1], up[0]];
        out.push(pane(sea, &[add(wrist, mul(side, 1.2)), add(wrist, add(mul(up, 5.4), mul(side, -1.6))), add(wrist, mul(side, -1.3))], 0.75, far)?);
        Ok(out)
    }
}

/// The spade at the end of the tail at `at`, pointing along `turn`.
fn spade(sea: Space, rng: &mut Stream, at: V, turn: f64, size: f64) -> Result<Figure, HandError> {
    let own = Own::new(at, turn, size);
    let ring: Vec<V> = smooth(&[[-1.4, 0.4], [-1.0, 3.6], [2.0, 3.4], [8.4, 0.0]], 4)
        .into_iter()
        .chain(smooth(&[[8.4, 0.0], [2.0, -3.4], [-1.0, -3.6], [-1.4, -0.4]], 4))
        .collect();
    let mut f = Flesh::small(sea, 1.2 * size).shape(&own.to(&ring))?.drawn(rng)?;
    f.lines.push(faint(sea, &own.to(&[[0.0, 0.0], [3.0, 0.2], [6.0, 0.0]]), 0.6));
    Ok(f)
}

/// The length of it, tail to nape: a crest of `n` spines on its back, scales, the plates of its belly; with its near legs.
struct Trunk<'a> {
    spine: &'a [[f64; 3]],
    crest: ([f64; 2], u32, f64),
    legs: &'a [Leg<'a>],
    /// Which side its back is on: 1 the left of the way from tail to head.
    back: f64,
    /// From where along it to where its belly shows.
    belly: Option<[f64; 2]>,
    /// Where it comes out of what lies behind it.
    join: Option<(V, f64)>,
}

impl Trunk<'_> {
    fn drawn(&self, sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
        let limb = Limb::new(sea, self.spine, [false, false]);
        let ([from, to], n, high) = self.crest;
        let mut out = vec![limb.spines(rng, self.back, [from, to], n, high)?];
        let mut flesh = Flesh::new(sea, 3.8).limb(self.spine)?;
        if let Some((at, r)) = self.join {
            flesh = flesh.joined(at, r);
        }
        for leg in self.legs {
            flesh = flesh.limb(leg.0)?;
        }
        let mut body = flesh.drawn(rng)?;
        let scales = if self.back > 0.0 { [-0.25, 0.8] } else { [-0.8, 0.25] };
        body.lines.extend(limb.scaled(rng, 3.0, scales, [0.12, 0.96]));
        if let Some([a, b]) = self.belly {
            let (i, j) = (limb.index(a), limb.index(b));
            // Not where a near leg lies over it.
            let covered = |q: V| {
                self.legs.iter().any(|leg| smooth(&leg.0[..2], 4).iter().any(|k| crate::hand::length(sub(q, sea.to([k[0], k[1]]))) < 1.08 * k[2] * sea.unit))
            };
            let mut run: Vec<V> = Vec::new();
            for k in i..=j + 1 {
                let q = limb.at(k.min(j), -0.42 * self.back);
                if k <= j && !covered(q) {
                    run.push(q);
                } else if run.len() > 2 {
                    body.lines.push(line(std::mem::take(&mut run), 0.6, Nib::Edge));
                } else {
                    run.clear();
                }
            }
            let mut walked = 0.0;
            for k in i + 1..j {
                walked += crate::hand::length(sub(limb.mid[k], limb.mid[k - 1]));
                if walked > 2.7 * sea.unit && !covered(limb.at(k, -0.7 * self.back)) {
                    walked = 0.0;
                    body.lines.push(line(vec![limb.at(k, -0.42 * self.back), limb.at(k + 1, -0.92 * self.back)], 0.5, Nib::Texture));
                }
            }
        }
        for leg in self.legs {
            let ([x, y, r], [kx, ky, _]) = (leg.0[0], leg.0[1]);
            let down = unit(sub([kx, ky], [x, y])).unwrap_or([0.0, -1.0]);
            let side = [-down[1], down[0]];
            let at = |a: f64, d: f64| add([x, y], add(mul(side, a * r), mul(down, d * r)));
            body.lines.push(mark(sea, &[at(-0.8, 0.7), at(-0.95, 0.0), at(-0.5, -0.8), at(0.35, -0.85), at(0.9, -0.2)], 0.8));
        }
        out.push(body);
        for leg in self.legs {
            out.extend(leg.foot(sea, rng, false)?);
        }
        Ok(out)
    }
}

/// The dragon in its `pose`.
pub(super) fn dragon(sea: Space, rng: &mut Stream, pose: u32) -> Result<Vec<Figure>, HandError> {
    match pose {
        0 => flying(sea, rng),
        1 => hoarding(sea, rng),
        2 => breathing(sea, rng),
        _ => sleeping(sea, rng),
    }
}

fn flying(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let mut out = vec![ground(sea, rng, &[([42.0, 1.0], 18.0), ([58.0, 2.6], 14.0)], &[])];
    out.extend(
        Wing { arm: [[57.0, 44.0], [58.0, 60.0], [66.0, 77.0]], tips: &[[93.0, 82.0], [88.0, 71.0], [77.0, 63.0]], root: [64.0, 48.0] }
            .drawn(sea, rng, true)?,
    );
    out.extend(Leg(&[[45.0, 30.0, 5.6], [54.0, 23.6, 4.0], [48.6, 17.6, 2.7], [51.6, 14.4, 2.1]], -0.09).behind(sea, rng)?);
    out.extend(Leg(&[[61.0, 38.0, 4.8], [71.0, 33.6, 3.4], [68.4, 26.8, 2.4], [72.0, 24.0, 2.0]], -0.08).behind(sea, rng)?);
    let trunk = Trunk {
        spine: &[
            [5.0, 25.0, 0.7],
            [10.0, 16.0, 1.5],
            [20.0, 15.6, 2.7],
            [31.0, 23.6, 5.0],
            [42.0, 32.0, 7.8],
            [53.0, 38.0, 8.4],
            [62.0, 43.0, 6.8],
            [68.0, 50.4, 4.8],
            [71.0, 59.0, 3.9],
            [75.6, 65.4, 3.7],
            [81.0, 66.6, 3.8],
        ],
        crest: ([0.12, 0.97], 17, 3.6),
        legs: &[
            Leg(&[[38.0, 29.0, 6.8], [45.6, 21.0, 4.8], [37.0, 15.4, 3.0], [39.0, 11.6, 2.4]], -0.09),
            Leg(&[[57.0, 38.0, 5.8], [66.4, 31.0, 4.0], [60.0, 24.6, 2.7], [62.8, 21.0, 2.3]], -0.08),
        ],
        back: 1.0,
        belly: Some([0.64, 0.95]),
        join: None,
    };
    out.push(spade(sea, rng, [5.0, 24.6], 0.31, 1.0)?);
    out.extend(trunk.drawn(sea, rng)?);
    out.extend(head(sea, rng, Own::new([81.0, 66.4], -0.035, 0.84), 0.35, false)?);
    out.extend(
        Wing { arm: [[53.0, 42.0], [42.0, 58.0], [48.0, 79.0]], tips: &[[20.0, 82.0], [5.0, 70.0], [3.0, 53.0], [15.0, 40.0]], root: [36.0, 32.0] }
            .drawn(sea, rng, false)?,
    );
    Ok(out)
}

/// A heap of gold with what else kings lose: `top` its line from left to right.
fn hoard(sea: Space, rng: &mut Stream, top: &[V]) -> Result<Vec<Figure>, HandError> {
    let mut out = Vec::new();
    // A sword stuck in it, and a standing cup.
    let sword = Own::new([24.0, 12.0], 0.05, 1.15);
    out.push(pane(sea, &sword.to(&[[-0.9, -4.0], [-1.0, 11.0], [1.0, 11.0], [0.9, -4.0]]), 0.7, false)?);
    out.push(pane(sea, &sword.to(&[[-4.2, 10.6], [-4.2, 12.4], [4.2, 12.4], [4.2, 10.6]]), 0.7, true)?);
    out.push(pane(sea, &sword.to(&[[-0.8, 12.4], [-0.8, 16.0], [0.8, 16.0], [0.8, 12.4]]), 0.7, false)?);
    out.push(pane(sea, &sword.to(&oval([0.0, 17.2], 1.5, 1.0)), 0.7, true)?);
    let mut line_of = smooth(top, 6);
    let last = line_of.len() - 1;
    // The heap's edge is coins on end and coins on edge.
    for (i, q) in line_of.iter_mut().enumerate() {
        if i > 0 && i < last {
            q[1] += if i % 2 == 0 { 0.7 } else { -0.5 };
        }
    }
    let ring: Vec<V> = line_of.iter().copied().chain([top[top.len() - 1], [50.0, -1.0], top[0]]).collect();
    let mut heap = Flesh::new(sea, 5.0).shape(&ring)?.drawn(rng)?;
    let mut coins = Vec::new();
    for row in 0..5 {
        for k in 0..9 {
            let x = 18.0 + 7.6 * f64::from(k) + if row % 2 == 0 { 0.0 } else { 3.8 } + rng.range(-1.0, 1.0);
            let y = 3.0 + 5.6 * f64::from(row) + rng.range(-0.8, 0.8);
            let roof = top.windows(2).find(|w| w[0][0] <= x && x <= w[1][0]).map_or(0.0, |w| lerp(w[0], w[1], (x - w[0][0]) / (w[1][0] - w[0][0]))[1]);
            if y + 3.0 < roof && rng.unit() < 0.8 {
                coins.push([x, y]);
            }
        }
    }
    for c in coins {
        heap.lines.push(line(sea.path(&closed(&oval(c, 2.0, 0.62))), 0.6, Nib::Texture));
        heap.lines.push(faint(sea, &[add(c, [-1.9, -0.9]), add(c, [0.0, -2.1]), add(c, [1.9, -0.9])], 0.6));
    }
    out.push(heap);
    // A crown and a cup, half sunk.
    let crown = Own::new([39.0, 13.0], 0.03, 1.15);
    out.push(pane(sea, &crown.to(&[[-5.0, 0.0], [-5.6, 6.4], [-2.8, 3.4], [0.0, 7.6], [2.8, 3.4], [5.6, 6.4], [5.0, 0.0], [0.0, -1.2]]), 0.85, false)?);
    out.push(only(vec![mark(sea, &crown.to(&[[-4.8, 1.7], [0.0, 0.5], [4.8, 1.7]]), 0.6)]));
    for q in [[-5.6, 7.0], [0.0, 8.3], [5.6, 7.0]] {
        out.push(dark(sea, &crown.to(&oval(q, 0.8, 1.0)))?);
    }
    let cup = Own::new([64.0, 12.0], -0.05, 1.1);
    let bowl: Vec<V> = smooth(&[[-3.6, 8.0], [-3.0, 4.0], [-0.7, 2.4], [-0.7, 0.4], [-2.6, -1.0]], 4)
        .into_iter()
        .chain(smooth(&[[2.6, -1.0], [0.7, 0.4], [0.7, 2.4], [3.0, 4.0], [3.6, 8.0]], 4))
        .collect();
    out.push(Flesh { weight: 0.8, ..Flesh::small(sea, 1.2) }.shape(&cup.to(&bowl))?.drawn(rng)?);
    out.push(pane(sea, &cup.to(&oval([0.0, 8.0], 3.6, 0.3)), 0.7, true)?);
    Ok(out)
}

fn hoarding(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let sea = super::part_of(sea, [50.0, 0.0], 0.95);
    let mut out = vec![ground(sea, rng, &[([58.0, -4.8], 26.0)], &[[4.0, 0.0], [97.0, -1.0]])];
    out.extend(
        Wing { arm: [[58.0, 46.0], [58.0, 58.0], [58.0, 74.0]], tips: &[[80.0, 83.0], [90.0, 76.0], [84.0, 60.0]], root: [74.0, 46.0] }
            .drawn(sea, rng, true)?,
    );
    let trunk = Trunk {
        spine: &[
            [90.0, 4.0, 7.0],
            [92.6, 16.0, 7.6],
            [86.0, 29.0, 8.6],
            [73.0, 37.0, 9.0],
            [58.0, 40.0, 9.0],
            [43.0, 42.0, 7.8],
            [32.0, 48.0, 6.0],
            [27.0, 58.0, 4.8],
            [29.4, 68.0, 4.2],
            [37.0, 72.4, 4.2],
        ],
        crest: ([0.12, 0.96], 14, 4.0),
        legs: &[],
        back: -1.0,
        belly: None,
        join: None,
    };
    // Its back is on the outer side of the coil: the crest runs over the right end and along the top.
    out.extend(trunk.drawn(sea, rng)?);
    out.extend(hoard(sea, rng, &[[11.0, 2.0], [20.0, 14.0], [33.0, 26.0], [47.0, 33.4], [60.0, 31.4], [73.0, 22.0], [86.0, 6.0]])?);
    // A forefoot laid on the gold.
    let paw = Leg(&[[45.0, 41.0, 6.4], [36.0, 33.0, 4.6], [43.0, 27.4, 3.1], [47.0, 24.4, 2.8]], -0.05);
    let mut arm = Flesh { hatch: Some(1.6), ..Flesh::new(sea, 2.0) }.limb(paw.0)?.joined([45.6, 42.0], 6.2).drawn(rng)?;
    arm.lines.push(faint(sea, &[[37.4, 36.0], [36.0, 34.0], [37.0, 32.0]], 0.6));
    out.push(arm);
    out.extend(paw.foot(sea, rng, false)?);
    // The tail comes round the front.
    out.push(spade(sea, rng, [9.0, 21.0], 0.23, 1.15)?);
    let tail = Trunk {
        spine: &[
            [9.0, 22.0, 0.8],
            [6.6, 13.0, 1.9],
            [13.0, 5.0, 2.9],
            [27.0, 0.6, 3.8],
            [45.0, -0.6, 4.8],
            [63.0, 0.0, 5.8],
            [79.0, 2.6, 6.7],
            [90.6, 9.0, 7.0],
        ],
        crest: ([0.2, 0.86], 13, 3.0),
        legs: &[],
        back: 1.0,
        belly: None,
        join: Some(([91.0, 14.4], 7.6)),
    };
    out.extend(tail.drawn(sea, rng)?);
    out.extend(head(sea, rng, Own::new([37.0, 72.0], -0.045, 0.92), 0.3, false)?);
    out.extend(
        Wing { arm: [[67.0, 41.0], [73.0, 54.0], [70.0, 72.0]], tips: &[[90.0, 79.0], [99.0, 65.0], [99.0, 48.0], [95.0, 36.0]], root: [82.0, 34.0] }
            .drawn(sea, rng, false)?,
    );
    Ok(out)
}

/// `path` with `n` tongues of flame along it on its left (`s` = 1) or right, each `long` or less, curling on the way it runs.
fn licks(rng: &mut Stream, path: &[V], n: u32, s: f64, long: f64, lean: f64) -> Vec<V> {
    let last = path.len() - 1;
    let at = |t: f64| {
        let x = t.clamp(0.0, 1.0) * last as f64;
        let i = (x as usize).min(last - 1);
        lerp(path[i], path[i + 1], x - i as f64)
    };
    let mut out = Vec::new();
    for k in 0..n {
        let share = |t: f64| (f64::from(k) + t) / f64::from(n);
        let (a, b) = (at(share(0.0)), at(share(1.0)));
        let along = unit(sub(b, a)).unwrap_or([1.0, 0.0]);
        let off = [-along[1] * s, along[0] * s];
        let long = long * rng.range(0.8, 1.15);
        let from = |u: f64, d: f64| add(b, add(mul(along, u * lean * long), mul(off, d * long)));
        out.extend(smooth(&[a, add(lerp(a, b, 0.6), mul(off, 0.34 * long)), from(0.5, 0.62), from(1.5, 0.72)], 4));
        out.extend(smooth(&[from(1.5, 0.72), from(0.62, 0.2), b], 4));
    }
    out
}

/// Fire along `path` (across, up, half its breadth), its edges in tongues, brightest at its heart.
fn fire(sea: Space, rng: &mut Stream, path: &[[f64; 3]]) -> Result<Vec<Figure>, HandError> {
    let spine = smooth(path, 6);
    let last = spine.len() - 1;
    let side = |s: f64, share: f64| -> Vec<V> {
        (0..=last)
            .map(|i| {
                let (a, b) = (spine[i.saturating_sub(1)], spine[(i + 1).min(last)]);
                let along = unit([b[0] - a[0], b[1] - a[1]]).unwrap_or([1.0, 0.0]);
                add([spine[i][0], spine[i][1]], mul([-along[1], along[0]], s * share * spine[i][2]))
            })
            .collect()
    };
    let mut out = Vec::new();
    for (share, n, long, shaded) in [(1.0, 4, 6.0, true), (0.5, 3, 4.0, false)] {
        let cut = if shaded { last } else { last * 5 / 6 };
        let (left, right) = (&side(1.0, share)[..=cut], &side(-1.0, share)[..=cut]);
        // Tongues down both its edges, and the longest where it spends itself.
        let end = [left[cut], add(lerp(left[cut], right[cut], 0.5), mul(unit(sub(left[cut], left[cut - 1])).unwrap_or([0.0, 0.0]), 2.0)), right[cut]];
        let mut ring = licks(rng, left, n, 1.0, long, 1.1);
        ring.extend(licks(rng, &smooth(&end, 6), 3, 1.0, 1.7 * long, 0.12));
        ring.extend(licks(rng, right, n - 1, -1.0, long, 1.1).into_iter().rev());
        out.push(pane(sea, &ring, if shaded { 0.95 } else { 0.65 }, shaded)?);
    }
    Ok(out)
}

fn breathing(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let sea = super::part_of(sea, [48.0, 0.0], 0.95);
    let mut out = vec![ground(sea, rng, &[([40.0, 0.0], 13.0), ([14.0, 1.4], 9.0)], &[[60.0, 0.6], [66.0, 0.2]])];
    out.extend(
        Wing { arm: [[45.0, 53.0], [40.0, 66.0], [46.0, 80.0]], tips: &[[27.0, 83.0], [14.0, 82.0], [16.0, 66.0]], root: [36.0, 46.0] }
            .drawn(sea, rng, true)?,
    );
    out.extend(Leg(&[[40.0, 21.0, 7.4], [51.0, 14.0, 4.8], [46.0, 6.6, 3.2], [49.0, 2.8, 2.7]], 0.0).behind(sea, rng)?);
    out.extend(Leg(&[[49.0, 50.0, 4.8], [61.0, 47.6, 3.3], [67.0, 53.4, 2.4]], 0.05).behind(sea, rng)?);
    let trunk = Trunk {
        spine: &[
            [3.0, 15.0, 0.8],
            [5.0, 6.0, 1.8],
            [14.0, 3.0, 3.0],
            [24.0, 7.4, 5.0],
            [31.0, 17.0, 8.4],
            [36.0, 29.0, 9.8],
            [42.0, 41.0, 8.8],
            [45.4, 52.0, 6.2],
            [46.0, 62.0, 4.6],
            [50.0, 70.4, 4.0],
            [57.0, 73.6, 4.0],
        ],
        crest: ([0.1, 0.97], 17, 3.8),
        legs: &[
            Leg(&[[32.0, 20.0, 9.2], [42.6, 12.6, 5.8], [34.6, 5.6, 3.6], [37.6, 2.0, 3.0]], 0.0),
            Leg(&[[45.0, 45.0, 5.8], [55.0, 37.6, 4.0], [64.0, 41.0, 2.7]], 0.04),
        ],
        back: 1.0,
        belly: Some([0.52, 0.95]),
        join: None,
    };
    out.push(spade(sea, rng, [3.0, 14.4], 0.24, 1.1)?);
    out.extend(trunk.drawn(sea, rng)?);
    out.extend(fire(sea, rng, &[[68.0, 68.6, 1.2], [76.0, 64.6, 3.4], [82.0, 59.6, 5.4], [86.6, 52.0, 7.4], [88.0, 43.6, 8.4]])?);
    out.extend(head(sea, rng, Own::new([57.0, 73.4], -0.05, 0.9), 1.0, false)?);
    out.extend(
        Wing { arm: [[42.0, 48.0], [28.0, 57.0], [27.0, 76.0]], tips: &[[7.0, 80.0], [1.0, 64.0], [3.0, 47.0], [12.0, 34.0]], root: [27.0, 24.0] }
            .drawn(sea, rng, false)?,
    );
    Ok(out)
}

/// A puff of smoke, `r` its half: a small cloud of a few rounds.
fn puff(sea: Space, rng: &mut Stream, c: V, r: f64) -> Result<Figure, HandError> {
    let mut cloud = Flesh { weight: 0.8, ..Flesh::small(sea, 0.5 * r) };
    for (x, y, k) in [(-0.6, -0.1, 0.56), (0.0, 0.3, 0.68), (0.62, 0.0, 0.54), (0.1, -0.34, 0.54)] {
        cloud = cloud.shape(&oval(add(c, mul([x, y], r)), k * r, 0.94))?;
    }
    cloud.drawn(rng)
}

fn sleeping(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let mut out = vec![ground(sea, rng, &[([84.0, -1.6], 11.0), ([34.0, -5.4], 26.0)], &[[97.0, -0.6], [2.0, 0.0]])];
    // The far forefoot, under its chin.
    out.extend(Leg(&[[66.0, 8.0, 4.6], [76.0, 2.6, 3.4], [84.0, 1.6, 2.8]], 0.0).behind(sea, rng)?);
    let trunk = Trunk {
        spine: &[
            [12.0, 10.0, 8.0],
            [19.0, 18.0, 13.0],
            [32.0, 21.0, 17.0],
            [46.0, 20.6, 15.0],
            [58.0, 20.0, 10.6],
            [67.0, 20.0, 7.0],
            [73.0, 15.0, 5.6],
            [79.0, 10.6, 5.0],
        ],
        crest: ([0.06, 0.92], 12, 4.4),
        legs: &[],
        back: 1.0,
        belly: None,
        join: None,
    };
    out.extend(trunk.drawn(sea, rng)?);
    out.extend(
        Wing { arm: [[56.0, 26.0], [40.0, 33.0], [55.0, 48.0]], tips: &[[12.0, 42.0], [3.0, 30.0], [10.0, 17.0], [26.0, 11.0]], root: [46.0, 14.0] }
            .drawn(sea, rng, false)?,
    );
    // The near forefoot stretched out, and the tail laid round in front.
    let arm = Leg(&[[59.0, 12.0, 6.0], [65.0, 3.0, 4.4], [73.0, 0.0, 3.2]], 0.0);
    out.push(Flesh { hatch: Some(1.6), ..Flesh::new(sea, 2.0) }.limb(arm.0)?.joined([58.6, 13.0], 5.8).drawn(rng)?);
    out.extend(arm.foot(sea, rng, false)?);
    out.push(spade(sea, rng, [60.0, -3.6], 0.02, 1.0)?);
    let tail = Trunk {
        spine: &[[61.0, -3.6, 0.8], [50.0, -3.6, 1.7], [36.0, -3.4, 2.7], [22.0, -1.6, 3.7], [11.0, 2.6, 5.0], [8.0, 10.0, 6.6]],
        crest: ([0.12, 0.9], 12, 2.8),
        legs: &[],
        back: -1.0,
        belly: None,
        join: Some(([9.0, 14.0], 7.0)),
    };
    out.extend(tail.drawn(sea, rng)?);
    out.extend(head(sea, rng, Own::new([78.6, 9.2], -0.02, 0.92), 0.0, true)?);
    // Its breath goes up in puffs, as slow as it sleeps.
    out.push(only(vec![mark(sea, &[[96.0, 14.0], [97.4, 16.4], [95.4, 18.8]], 0.8), mark(sea, &[[93.4, 14.6], [94.4, 16.4], [93.0, 18.4]], 0.7)]));
    for (c, r) in [([93.6, 23.0], 2.7), ([90.0, 31.0], 4.0), ([92.4, 42.0], 5.6), ([86.0, 55.6], 7.4)] {
        out.push(puff(sea, rng, c, r)?);
    }
    Ok(out)
}
