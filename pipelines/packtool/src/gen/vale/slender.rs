//! Slender conifers for a dense wood: tall, narrow and light, a thin outline round one spire of boughs, a few strokes inside it
//! and a sliver of shade along the side away from the light. Four habits by turns: a fine-toothed spire, one of long boughs
//! that droop, one whose boughs sweep up close to it, and an old one, bare and open below.

use fantasymapcraft_geom::{BoolOp, MultiPolygon};

use super::{Figure, Line, Nib, Room, Tone, closed, curve, line, poly};
use crate::hand::{HandError, V, combine, lerp};
use crate::rng::Stream;

/// How many habits there are.
pub(super) const HABITS: u32 = 4;

/// How a tree grows, as shares of its height and half its breadth.
struct Habit {
    /// Its boughs on a side: this many times the number the slot gives.
    boughs: f64,
    /// How far a bough's tip hangs below its root, as a share of the way from one bough to the next; above it when negative.
    droop: f64,
    /// How far in the edge comes back between two boughs, as a share of the breadth there.
    notch: f64,
    /// Where the lowest boughs begin.
    foot: f64,
    /// How the breadth grows on the way down from the tip: its share half way.
    waist: f64,
    /// How far a bough's length strays.
    stray: f64,
}

const GROWTH: [Habit; HABITS as usize] = [
    Habit { boughs: 1.15, droop: 0.34, notch: 0.5, foot: 0.075, waist: 0.56, stray: 0.09 },
    Habit { boughs: 0.8, droop: 0.8, notch: 0.36, foot: 0.09, waist: 0.6, stray: 0.12 },
    Habit { boughs: 1.3, droop: -1.1, notch: 0.76, foot: 0.07, waist: 1.0, stray: 0.08 },
    Habit { boughs: 0.75, droop: 0.4, notch: 0.3, foot: 0.24, waist: 0.66, stray: 0.26 },
];

/// The tree of `n` boughs a side in its `habit`.
pub(super) fn slender(rng: &mut Stream, r: Room, n: u32, habit: u32) -> Result<Vec<Figure>, HandError> {
    let g = GROWTH.get(habit as usize % GROWTH.len()).ok_or(HandError::Parameter("habit"))?;
    let n = (f64::from(n) * g.boughs).round().max(3.0) as u32;
    let half = r.wide() / 2.0;
    let lean = rng.range(-0.1, 0.1);
    // `x` in half breadths from the trunk, `y` in heights above the base.
    let to = |x: f64, y: f64| [r.mid() + half * (x + lean * (y * y - 0.4)).clamp(-1.0, 1.0), r.base - r.h * y];
    let step = (0.97 - g.foot) / f64::from(n);
    // How broad the tree is, `down` of the way from its tip to its lowest bough.
    let broad = |down: f64| 0.07 + 0.83 * down * (g.waist * 2.0 * (1.0 - down) + (2.0 * down - 1.0).max(0.0) + 2.0 * down * (1.0 - down) * (1.0 - g.waist));
    let mut strokes: Vec<Line> = Vec::new();
    let mut edge = |rng: &mut Stream, side: f64| -> Vec<V> {
        let mut out: Vec<V> = Vec::new();
        let mut from = to(0.0, 1.0);
        // The two sides do not branch at one height.
        let shift = if side > 0.0 { 0.18 } else { -0.18 };
        for k in 0..n {
            let last = k + 1 == n;
            let down = (f64::from(k) + 1.0 + if last { 0.0 } else { shift + rng.range(-0.16, 0.16) }) / f64::from(n);
            let y = 1.0 - 0.03 - down * (0.97 - g.foot);
            let long = broad(down) * (1.0 + rng.range(-g.stray, g.stray) - if last { 0.12 } else { 0.0 });
            // Never down to the ground, however long it is.
            let tip = to(side * long, (y - step * 0.5 * g.droop).max(0.03));
            let back = to(side * long * g.notch * rng.range(0.85, 1.12), y + step * 0.1);
            // Out along the bough's back, and in under it.
            let (bow, under) = if g.droop > 0.0 { (-0.09 * side, 0.12 * side) } else { (0.1 * side, -0.16 * side) };
            // The topmost runs down from a thin leader.
            out.extend(curve(from, tip, if k == 0 { 0.035 * side } else { bow }, 4).into_iter().skip(usize::from(k > 0)));
            out.extend(curve(tip, back, under, 3).into_iter().skip(1));
            // A stroke along some of the boughs, more of them on the side away from the light.
            if k > 0 && !last && rng.unit() < if side > 0.0 { 0.5 } else { 0.2 } {
                let root = to(side * 0.06, y + step * (0.5 + 0.25 * g.droop));
                let far = lerp(root, tip, rng.range(0.5, 0.72));
                strokes.push(line(curve(lerp(root, tip, 0.12), far, bow, 4), 0.3, Nib::Texture));
            }
            from = back;
        }
        out
    };
    let (left, right) = (edge(rng, -1.0), edge(rng, 1.0));
    // The hem, from right to left: the ends of the boughs that grow towards the viewer.
    let (a, b) = (right.last().copied().unwrap_or(to(0.0, g.foot)), left.last().copied().unwrap_or(to(0.0, g.foot)));
    let hem = (1..6).map(|k| {
        let q = lerp(a, b, f64::from(k) / 6.0);
        [q[0], q[1] + if k % 2 == 1 { r.h * step.min(0.085) * rng.range(0.24, 0.46) } else { 0.0 }]
    });
    let ring: Vec<V> = right.iter().copied().chain(hem).chain(left.iter().skip(1).rev().copied()).collect();
    let body = poly(&ring)?;
    // The sliver of shade: what the tree does not cover when it is moved towards the light.
    let away = [-0.34 * half, -0.012 * r.h];
    let shade = combine(&body, &moved(&body, away)?, BoolOp::Difference)?;
    let right = poly(&[to(0.08, 1.0), to(0.08, 0.0), [r.x1 + half, r.base], [r.x1 + half, r.base - r.h]])?;
    let shade = combine(&shade, &right, BoolOp::Intersection)?;

    let bend = rng.range(-0.05, 0.05);
    let trunk = vec![to(0.0, g.foot + 1.6 * step), to(bend, g.foot * 0.5), to(bend, 0.0)];
    let mut stem = vec![line(trunk, 0.66, Nib::Edge)];
    if g.foot > 0.2 {
        // The stubs of lost boughs.
        for (side, y) in [(1.0, 0.17), (-1.0, 0.13)] {
            let y = y + rng.range(-0.02, 0.02);
            stem.push(line(vec![to(0.0, y), to(side * rng.range(0.2, 0.32), y + 0.012)], 0.42, Nib::Stroke));
        }
    }
    let mut lines = vec![line(closed(&ring), 0.34, Nib::Edge)];
    lines.extend(strokes);
    Ok(vec![
        Figure { lines: stem, ..Figure::default() },
        Figure { body: Some(body.clone()), faces: vec![(Tone::Leaf, body), (Tone::LeafDark, shade)], lines, pressed: Vec::new() },
    ])
}

fn moved(region: &MultiPolygon, d: V) -> Result<MultiPolygon, HandError> {
    super::super::pencil::shifted(region, d)
}
