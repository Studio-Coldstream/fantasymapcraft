//! Houses in clusters: larger than the loose cottages, standing close, some touching and some half hidden behind others,
//! turned every way, with a lane left open between two clusters and a few standing apart.

use fantasymapcraft_geom::BoolOp;

use super::{Figure, Nib, Room, Stand, TRIES, Tone, closed, line, poly};
use crate::hand::{HandError, V, combine, lerp, union_all};
use crate::rng::Stream;

/// A house's greatest height, its chimney too, as a share of its width.
pub(super) const TALL: f64 = 0.96;
/// How far two houses of a cluster may stand over one another side by side, and how much higher on the page the one behind
/// must stand when they do more than that, so that its roof shows: shares of the wider one's width, at first and when pressed.
const OVER: [f64; 2] = [0.24, 0.36];
const BEHIND: [f64; 2] = [0.5, 0.38];

/// `falling` is which way the lane between two clusters slants: whether the left one is the higher.
pub(super) fn clustered(rng: &mut Stream, r: Room, n: u32, size: [f64; 2], falling: bool) -> Result<Vec<Figure>, HandError> {
    let laid = (0..TRIES).find_map(|k| lay(rng, r, (n, falling), size, f64::from(k) / f64::from(TRIES)));
    let mut stands = laid.ok_or(HandError::Parameter("room for its houses"))?;
    // Down to the base, and in the middle.
    let down = r.base - stands.iter().map(|s| s.y).fold(f64::NEG_INFINITY, f64::max);
    let (lo, hi) = stands.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), s| (lo.min(s.x), hi.max(s.x + s.w)));
    let across = r.mid() - (lo + hi) / 2.0;
    stands.iter_mut().for_each(|s| (s.x, s.y) = (s.x + across, s.y + down));
    stands.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    // Each turned its own way, from nearly end on to nearly side on, and unlike the last.
    let mut last = 0.5;
    stands
        .into_iter()
        .map(|s| {
            let turn = (last + rng.range(0.3, 0.7)) % 1.0;
            last = turn;
            let turned = rng.unit() < 0.5;
            house(rng, s, turn, turned)
        })
        .collect()
}

/// `n` houses in one cluster or two and a few apart, or `None` when they did not all find room. The more `pressed` (0 to 1),
/// the closer the houses of a cluster stand, and the nearer the lane's sides and the outliers may come.
fn lay(rng: &mut Stream, r: Room, (n, falling): (u32, bool), size: [f64; 2], pressed: f64) -> Option<Vec<Stand>> {
    let apart = match n {
        0..=3 => u32::from(rng.unit() < 0.5),
        4..=5 => 1,
        6..=9 => 1 + u32::from(rng.unit() < 0.5),
        _ => 2 + u32::from(rng.unit() < 0.6),
    };
    let near = n.saturating_sub(apart);
    // Each cluster of three houses at least.
    let two = n > 9 || (near > 6 && rng.unit() < 0.7);
    let lift = TALL * size[1];
    let (deep, half) = ((r.h - lift) / 2.0, (r.wide() - size[1]) / 2.0);
    let middle = [r.mid(), r.base - deep];
    // Two clusters lie either side of a lane that crosses the page on a slant.
    let lean = rng.range(0.1, 0.5) * if falling { deep } else { -deep };
    let sides: Vec<(V, u32)> = if two {
        let (off, first) = (half * rng.range(0.42, 0.5), (f64::from(near) * rng.range(0.42, 0.6)).round() as u32);
        vec![([middle[0] - off, middle[1] - lean], first), ([middle[0] + off, middle[1] + lean], near - first)]
    } else {
        vec![([middle[0] + half * rng.range(-0.2, 0.2), middle[1]], near)]
    };
    let inside = |s: &Stand| s.x >= r.x0 && s.x + s.w <= r.x1 && s.y <= r.base && s.y - lift >= r.base - r.h;
    let width = |rng: &mut Stream| rng.range(size[0], size[1]);
    let mut stands: Vec<(Stand, usize)> = Vec::with_capacity(n as usize);
    for (which, &(centre, count)) in sides.iter().enumerate() {
        for _ in 0..count {
            let w = width(rng);
            let mut best: Option<(f64, Stand)> = None;
            for _ in 0..160 {
                let (u, d) = (rng.range(-1.0, 1.0), rng.range(-1.0, 1.0));
                let s = Stand { x: centre[0] + u * half * 0.75 - w / 2.0, y: centre[1] + d * deep, w, yard: 1.7 - 0.9 * pressed };
                let clear = stands.iter().all(|&(o, at)| if at == which { beside(s, o, pressed) } else { s.clear_of(o) });
                // Near the cluster's middle, not in one row with the rest of it.
                let (dx, dy) = (s.x + w / 2.0 - centre[0], (s.y - centre[1]) * 2.3);
                let rows = stands.iter().filter(|(o, at)| *at == which && (o.y - s.y).abs() < 0.12 * w).count() as f64;
                // And touching one that stands there already, where there is room to.
                let alone = stands.iter().any(|(_, at)| *at == which) && !stands.iter().any(|&(o, at)| at == which && touches(s, o));
                let lonely = if alone { 3.0 * w } else { 0.0 };
                let cost = (dx * dx + dy * dy).sqrt() + rng.range(0.0, 0.5) * w + 0.35 * w * rows + lonely;
                if clear && inside(&s) && best.is_none_or(|(c, _)| cost < c) {
                    best = Some((cost, s));
                }
            }
            stands.push((best?.1, which));
        }
    }
    for _ in 0..apart {
        let w = size[0] * rng.range(0.92, 1.05);
        let found = (0..160).find_map(|_| {
            let (u, d) = (rng.range(-1.0, 1.0), rng.range(-1.0, 1.0));
            let s = Stand { x: middle[0] + u * half - w / 2.0, y: middle[1] + d * deep, w, yard: 2.4 - 1.4 * pressed };
            (inside(&s) && stands.iter().all(|&(o, _)| s.clear_of(o))).then_some(s)
        })?;
        stands.push((found, usize::MAX));
    }
    Some(stands.into_iter().map(|(s, _)| s).collect())
}

/// Whether two houses of one cluster may stand so: side by side, over one another by no more than [`OVER`] says, or one far enough
/// behind the other.
fn beside(a: Stand, b: Stand, pressed: f64) -> bool {
    let w = a.w.max(b.w);
    let by = |r: [f64; 2]| r[0] + (r[1] - r[0]) * pressed;
    let over = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
    over <= by(OVER) * w || (a.y - b.y).abs() >= by(BEHIND) * w
}

/// Whether one of two houses hides a part of the other, or stands against it.
fn touches(a: Stand, b: Stand) -> bool {
    let w = a.w.max(b.w);
    (a.x + a.w).min(b.x + b.w) - a.x.max(b.x) > 0.04 * w && (a.y - b.y).abs() < 0.62 * w
}

/// A house seen with `turn` of its gable end (0 its long side fills nearly all of it, 1 its end does), the end to the left or,
/// `turned`, to the right.
fn house(rng: &mut Stream, s: Stand, turn: f64, turned: bool) -> Result<Figure, HandError> {
    let w = s.w;
    let gable = 0.32 + 0.32 * turn;
    let (wall, pitch) = (rng.range(0.27, 0.34), rng.range(0.32, 0.4));
    let rise = 0.05 + 0.07 * turn + rng.range(0.0, 0.02);
    let to = |x: f64, y: f64| [if turned { s.x + w * (1.0 - x) } else { s.x + w * x }, s.y - w * y];
    let (l, r) = (0.03, 0.97);
    let end = [to(l, 0.0), to(l, wall), to((l + gable) / 2.0, wall + pitch), to(gable, wall), to(gable, 0.0)];
    let side = [to(gable, 0.0), to(gable, wall), to(r, wall + rise), to(r, rise)];
    // The ridge runs back as far as the long side does.
    let back = r - gable;
    let peak = [to((l + gable) / 2.0 - 0.01, wall + pitch + 0.02), to((l + gable) / 2.0 + back + 0.02, wall + pitch + rise + 0.01)];
    let roof = [peak[0], to(gable + 0.012, wall - 0.035), to(1.0, wall + rise - 0.035), peak[1]];
    let mut faces = vec![(Tone::Pale, poly(&end)?), (Tone::Pale, poly(&side)?), (Tone::Roof, poly(&roof)?)];
    faces.push((Tone::Dark, if turned { poly(&end)? } else { poly(&side)? }));
    let mut body = union_all(faces.iter().map(|f| f.1.clone()))?;
    let mut lines = vec![
        line(closed(&end), 0.6, Nib::Edge),
        line(closed(&side), 0.6, Nib::Edge),
        line(closed(&roof), 0.75, Nib::Edge),
        line(vec![peak[0], to(-0.015, wall - 0.03)], 0.75, Nib::Edge),
    ];
    // A door in the end, a window or two along the side, each where it is wide enough.
    let hole = |x: f64, low: f64, wide: f64, tall: f64| {
        poly(&[to(x - wide / 2.0, low), to(x - wide / 2.0, low + tall), to(x + wide / 2.0, low + tall), to(x + wide / 2.0, low)])
    };
    let ground = |x: f64| rise * (x - gable) / (r - gable);
    if gable > 0.42 {
        faces.push((Tone::Black, hole((l + gable) / 2.0 + rng.range(-0.05, 0.05), 0.0, 0.075, 0.19)?));
    } else {
        let x = gable + (r - gable) * rng.range(0.28, 0.45);
        faces.push((Tone::Black, hole(x, ground(x), 0.07, 0.18)?));
        let x = gable + (r - gable) * rng.range(0.68, 0.8);
        faces.push((Tone::Black, hole(x, ground(x) + 0.1, 0.06, 0.08)?));
    }
    if rng.unit() < 0.4 {
        let x = (l + gable) / 2.0 + back * rng.range(0.3, 0.75);
        let y = wall + pitch + rise * 0.6;
        let stack = [to(x, y - 0.05), to(x, y + 0.11), to(x + 0.075, y + 0.11), to(x + 0.075, y - 0.05)];
        let stack = poly(&stack)?;
        body = combine(&body, &stack, BoolOp::Union)?;
        faces.push((Tone::Black, stack));
    }
    for t in [0.26, 0.52, 0.78] {
        let t = t + rng.range(-0.07, 0.07);
        let (a, b) = (lerp(roof[0], roof[3], t), lerp(roof[1], roof[2], t));
        lines.push(line(vec![lerp(a, b, 0.12), lerp(a, b, rng.range(0.6, 0.92))], 0.42, Nib::Tile));
    }
    Ok(Figure { body: Some(body), faces, lines, pressed: Vec::new() })
}
