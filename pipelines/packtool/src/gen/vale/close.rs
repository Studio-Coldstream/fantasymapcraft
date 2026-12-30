//! Houses close together but each seen whole: larger than the clustered ones, every one moved in towards the middle until a
//! narrow strip of ground is all that is left between it and those that stand there, as its roof and its walls lie on the page. No
//! two turn alike one after another, so that gables and roofs are told apart. Into a town a lane leads from the near side.

use fantasymapcraft_base::canon::canon_sin_cos;

use super::{Figure, Nib, Room, TRIES, Tone, closed, line, poly};
use crate::hand::{HandError, V, dot, length, lerp, sub, union_all};
use crate::rng::Stream;

/// The greatest height of a house, its chimney too, as a share of its width.
pub(super) const TALL: f64 = 1.02;
/// The ground left between two houses, as a share of the wider one's width, at first and when they have to stand nearer.
const GAP: [f64; 2] = [0.09, 0.075];
/// Half the lane's breadth, as a share of a house's width.
const LANE: f64 = 0.15;
/// From how many sides a place is looked for.
const WAYS: u32 = 30;
/// How much more a step up the page counts than one across, so that a settlement is broader than deep.
const DEEP: f64 = 1.9;
/// Into how many upright slices a house is cut to see how near another may come.
const SLICES: u32 = 24;

/// A house: the left end of its foot, its width, and its shape as shares of that. Its gable end runs from [`LEFT`] to `gable`, its
/// long side from there to [`RIGHT`], or the other way round when `turned`.
#[derive(Clone, Copy)]
struct House {
    x: f64,
    y: f64,
    w: f64,
    turned: bool,
    gable: f64,
    wall: f64,
    pitch: f64,
    /// How much higher on the page the far end of its long side stands.
    rise: f64,
    /// Where on its ridge the chimney stands, if it has one.
    chimney: Option<f64>,
}

const LEFT: f64 = 0.03;
const RIGHT: f64 = 0.97;

impl House {
    fn new(rng: &mut Stream, w: f64, turn: f64, turned: bool) -> House {
        House {
            x: 0.0,
            y: 0.0,
            w,
            turned,
            gable: 0.34 + 0.24 * turn,
            wall: rng.range(0.27, 0.33),
            pitch: rng.range(0.34, 0.42),
            rise: 0.05 + 0.06 * turn + rng.range(0.0, 0.02),
            chimney: (rng.unit() < 0.45).then(|| rng.range(0.35, 0.75)),
        }
    }

    fn to(&self, x: f64, y: f64) -> V {
        [if self.turned { self.x + self.w * (1.0 - x) } else { self.x + self.w * x }, self.y - self.w * y]
    }

    /// From how high to how high above its foot it stands `x` of its width along the page, all it draws.
    fn stands(&self, x: f64) -> [f64; 2] {
        let x = if self.turned { 1.0 - x } else { x };
        let (peak, eave) = ((LEFT + self.gable) / 2.0, self.wall - 0.04);
        let (back, end) = (RIGHT - self.gable, peak + RIGHT - self.gable);
        let ridge = |x: f64| self.wall + self.pitch + 0.02 + self.rise * ((x - peak) / back).clamp(0.0, 1.0);
        let top = if x < peak {
            eave + (ridge(peak) - eave) * (x / peak).clamp(0.0, 1.0)
        } else if x < end {
            // The chimney stands anywhere on it.
            ridge(x) + if self.chimney.is_some() { 0.1 } else { 0.0 }
        } else {
            let foot = self.wall + self.rise - 0.04;
            foot + (ridge(end) - foot) * ((1.0 - x) / (1.0 - end)).clamp(0.0, 1.0)
        };
        let low = if x < self.gable { 0.0 } else { self.rise * (x - self.gable) / (RIGHT - self.gable) };
        [low, top]
    }

    /// Whether the two lie clear of each other by `gap` of the wider one's width, as they are drawn.
    fn clear_of(&self, o: &House, gap: f64) -> bool {
        let gap = gap * self.w.max(o.w);
        let (lo, hi) = (self.x.max(o.x) - gap, (self.x + self.w).min(o.x + o.w) + gap);
        lo > hi
            || (0..=SLICES).map(|k| lo + (hi - lo) * f64::from(k) / f64::from(SLICES)).all(|x| {
                let ([a, b], [c, d]) = (self.between(x), o.between(x));
                b + gap < c || d + gap < a
            })
    }

    /// From where to where down the page it stands at `x`, or at its end nearest to that.
    fn between(&self, x: f64) -> V {
        let [low, top] = self.stands(((x - self.x) / self.w).clamp(0.0, 1.0));
        [self.y - self.w * top, self.y - self.w * low]
    }

    /// Whether it keeps `far` from the way `a` to `b`.
    fn off(&self, [a, b]: [V; 2], far: f64) -> bool {
        (0..=8).map(|k| self.x + self.w * f64::from(k) / 8.0).all(|x| {
            let [top, foot] = self.between(x);
            [top, (top + foot) / 2.0, foot].into_iter().all(|y| {
                let d = sub(b, a);
                let t = (dot(sub([x, y], a), d) / dot(d, d).max(1.0)).clamp(0.0, 1.0);
                length(sub([x, y], lerp(a, b, t))) > far
            })
        })
    }
}

/// `n` houses about the middle of `r`, or `None` when they do not all find room. The more `pressed` (0 to 1), the nearer they stand.
fn lay(rng: &mut Stream, r: Room, n: u32, size: [f64; 2], pressed: f64) -> Option<Vec<House>> {
    let gap = GAP[0] + (GAP[1] - GAP[0]) * pressed;
    let middle = [r.mid(), r.base - r.h / 2.0];
    let lane = (n > 9).then(|| {
        let end = [middle[0] + rng.range(-0.06, 0.06) * r.wide(), middle[1] + 0.06 * r.h];
        [end, [end[0] + rng.range(0.1, 0.26) * r.wide() * if rng.unit() < 0.5 { 1.0 } else { -1.0 }, r.base + 0.2 * r.h]]
    });
    let mut stands: Vec<House> = Vec::with_capacity(n as usize);
    let (mut turned, mut turn) = (rng.unit() < 0.5, rng.unit());
    for _ in 0..n {
        // A large one now and then, and most turned unlike the one before.
        let w = if rng.unit() < 0.2 { size[1] } else { rng.range(size[0], size[0] + 0.8 * (size[1] - size[0])) };
        turned = if rng.unit() < 0.7 { !turned } else { turned };
        turn = (turn + rng.range(0.3, 0.7)) % 1.0;
        let house = House::new(rng, w, turn, turned);
        let gap = gap * rng.range(0.9, 1.25);
        // From every side in to where it can come no nearer.
        let (phase, step, far) = (rng.unit(), 0.05 * w, (r.wide() * r.wide() + r.h * r.h).sqrt() / 2.0);
        let mut best: Option<(f64, House)> = None;
        for k in 0..WAYS {
            let (s, c) = canon_sin_cos((f64::from(k) + phase) / f64::from(WAYS));
            let at = |out: f64| House { x: middle[0] + out * c - w / 2.0, y: middle[1] + out * s + 0.42 * w, ..house };
            let free = |h: &House| stands.iter().all(|o| h.clear_of(o, gap)) && lane.is_none_or(|way| h.off(way, LANE * w));
            let mut out = far;
            while out > 0.0 && free(&at(out - step)) {
                out -= step;
            }
            let h = at(out.max(0.0));
            // Not in one row or one column with another.
            let lines = stands.iter().filter(|o| (o.y - h.y).abs() < 0.12 * w || (o.x + o.w / 2.0 - h.x - w / 2.0).abs() < 0.12 * w).count() as f64;
            let cost = out * (c * c + DEEP * DEEP * s * s).sqrt() + w * (0.3 * lines + rng.range(0.0, 0.35));
            if free(&h) && best.is_none_or(|(least, _)| cost < least) {
                best = Some((cost, h));
            }
        }
        stands.push(best?.1);
    }
    // And once all stand, each again as far in as it can go, straight or along the page, the inner ones first.
    let free =
        |h: &House, k: usize, of: &[House]| of.iter().enumerate().all(|(i, o)| i == k || h.clear_of(o, gap)) && lane.is_none_or(|way| h.off(way, LANE * h.w));
    let from = |h: &House| [middle[0] - h.x - h.w / 2.0, middle[1] + 0.42 * h.w - h.y];
    for _ in 0..3 {
        stands.sort_by(|a, b| length(from(a)).total_cmp(&length(from(b))));
        for k in 0..stands.len() {
            for _ in 0..60 {
                let h = stands[k];
                let [dx, dy] = from(&h);
                let step = 0.04 * h.w;
                let [x, y] = [dx, dy].map(|d| d.clamp(-step, step));
                let moves = [[x, y], [0.0, y], [x, 0.0]].map(|[x, y]| House { x: h.x + x, y: h.y + y, ..h });
                let Some(nearer) = moves.into_iter().find(|m| length(from(m)) + 0.01 * step < length([dx, dy]) && free(m, k, &stands)) else {
                    break;
                };
                stands[k] = nearer;
            }
        }
    }
    // In the middle across, and down to the base.
    let down = r.base - stands.iter().map(|h| h.y).fold(f64::NEG_INFINITY, f64::max);
    let (lo, hi) = stands.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), h| (lo.min(h.x), hi.max(h.x + h.w)));
    stands.iter_mut().for_each(|h| (h.x, h.y) = (h.x + r.mid() - (lo + hi) / 2.0, h.y + down));
    stands.iter().all(|h| h.x >= r.x0 && h.x + h.w <= r.x1 && h.y - TALL * h.w >= r.base - r.h).then_some(stands)
}

pub(super) fn close(rng: &mut Stream, r: Room, n: u32, size: [f64; 2]) -> Result<Vec<Figure>, HandError> {
    let laid = (0..TRIES).find_map(|k| lay(rng, r, n, size, f64::from(k) / f64::from(TRIES)));
    let mut stands = laid.ok_or(HandError::Parameter("room for its houses"))?;
    stands.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    stands.into_iter().map(|h| drawn(rng, &h)).collect()
}

/// `h`: its lit end or side pale, the one to the right dark, its roof, a door, windows and a chimney.
fn drawn(rng: &mut Stream, h: &House) -> Result<Figure, HandError> {
    let &House { gable, wall, pitch, rise, .. } = h;
    let to = |x: f64, y: f64| h.to(x, y);
    let middle = (LEFT + gable) / 2.0;
    let back = RIGHT - gable;
    let end = [to(LEFT, 0.0), to(LEFT, wall), to(middle, wall + pitch), to(gable, wall), to(gable, 0.0)];
    let side = [to(gable, 0.0), to(gable, wall), to(RIGHT, wall + rise), to(RIGHT, rise)];
    let peak = [to(middle - 0.01, wall + pitch + 0.02), to(middle + back + 0.02, wall + pitch + rise + 0.01)];
    let roof = [peak[0], to(gable + 0.012, wall - 0.035), to(1.0, wall + rise - 0.035), peak[1]];
    let mut faces = vec![(Tone::Pale, poly(&end)?), (Tone::Pale, poly(&side)?), (Tone::Roof, poly(&roof)?)];
    faces.push((Tone::Dark, if h.turned { poly(&end)? } else { poly(&side)? }));
    let mut bodies: Vec<_> = faces.iter().map(|f| f.1.clone()).collect();
    let mut lines = vec![
        line(closed(&end), 0.5, Nib::Edge),
        line(closed(&side), 0.5, Nib::Edge),
        line(closed(&roof), 0.62, Nib::Edge),
        line(vec![peak[0], to(-0.015, wall - 0.03)], 0.62, Nib::Edge),
    ];
    let hole = |x: f64, low: f64, wide: f64, tall: f64| {
        poly(&[to(x - wide / 2.0, low), to(x - wide / 2.0, low + tall), to(x + wide / 2.0, low + tall), to(x + wide / 2.0, low)])
    };
    let ground = |x: f64| rise * (x - gable) / back;
    // A door in the end where that is broad and a loft's window over it, else in the long side; windows along that.
    let broad = gable > 0.44;
    if broad {
        faces.push((Tone::Black, hole(middle + rng.range(-0.04, 0.04), 0.0, 0.08, 0.19)?));
        faces.push((Tone::Black, hole(middle, wall + 0.06, 0.055, 0.08)?));
    } else {
        faces.push((Tone::Black, hole(middle, 0.1, 0.06, 0.09)?));
    }
    for (k, at) in (if broad { &[0.34, 0.7][..] } else { &[0.24, 0.52, 0.8] }).iter().enumerate() {
        let x = gable + back * (at + rng.range(-0.03, 0.03));
        let door = !broad && k == 1;
        faces.push((Tone::Black, if door { hole(x, ground(x), 0.07, 0.18)? } else { hole(x, ground(x) + 0.1, 0.055, 0.085)? }));
    }
    if let Some(at) = h.chimney {
        let x = middle + back * at;
        let y = wall + pitch + rise * at;
        let stack = [to(x, y - 0.06), to(x, y + 0.11), to(x + 0.08, y + 0.11), to(x + 0.08, y - 0.06)];
        let stack = poly(&stack)?;
        bodies.push(stack.clone());
        faces.push((Tone::Black, stack));
    }
    for t in [0.2, 0.4, 0.6, 0.8] {
        let t = t + rng.range(-0.05, 0.05);
        let (a, b) = (lerp(roof[0], roof[3], t), lerp(roof[1], roof[2], t));
        lines.push(line(vec![lerp(a, b, 0.12), lerp(a, b, rng.range(0.55, 0.92))], 0.4, Nib::Tile));
    }
    Ok(Figure { body: Some(union_all(bodies)?), faces, lines, pressed: Vec::new() })
}
