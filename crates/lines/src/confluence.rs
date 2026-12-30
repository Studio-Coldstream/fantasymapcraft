//! Where a river ends in another river ([`crate::river::river_into`]): over its last stretch it narrows to the room it has in the
//! other's water, and its end is round, so nothing of it stands past the other's far bank.
//!
//! **The room** at a point is how far the other river's far bank is from it: the bank on the side the river does not come from. A
//! half width is at most [`ROOM`] of that, and at the end at most the other river's own, growing by [`EASE`] of the way back from
//! there until the river's own width is the lesser. A river that is no wider than the other there and has none of its banks past the
//! far one is left as it is, to the bit.
//!
//! **Which side it comes from** is where its centreline first leaves the other's water, from its end back. One that lies in it whole
//! comes from neither: both banks are far ones to it, all along. One that ends outside it is left as it is.

use crate::path::{self, P};
use crate::river::River;

/// The most of the way to the far bank a river's end takes.
const ROOM: f64 = 0.8;
/// How much its half width grows for each unit of its length back from its end.
const EASE: f64 = 0.3;
/// How much wider than the other river it may be there and still be left as it is.
const AS_WIDE: f64 = 1.05;
/// How far its end is followed back for the other's water, times the greater of the two half widths.
const FOLLOWED: f64 = 16.0;
/// Where it does not leave the other's water so far, how many of its points by pieces of the other near them are looked at: past that it
/// is left as it is.
const LOOKED_AT: usize = 1 << 22;

/// A river's end let into another.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The other river's middle along the stretch it enters it on, in quanta, each point with the unit direction to its far bank there;
    /// twice, once for each bank, where the river that ends in it lies in it whole.
    pub along: Vec<Vec<(P, P)>>,
    /// How far that bank is from it, at most.
    pub room: f64,
}

impl Entry {
    /// The far side of the other river, from its middle to `beyond` quanta past its bank, in pieces that lie side by side: where nothing
    /// of the river that ends in it is to be seen.
    pub fn far_side(&self, beyond: f64) -> Vec<Vec<fantasymapcraft_geom::GridPoint>> {
        let far = self.room + beyond;
        let at = |p: P| fantasymapcraft_geom::GridPoint::new(p[0].round_ties_even() as i64, p[1].round_ties_even() as i64);
        let out = |(p, away): (P, P)| at(path::add(p, path::scale(away, far)));
        self.along.iter().flat_map(|along| along.windows(2)).filter_map(|w| crate::river::hull(&[at(w[0].0), at(w[1].0), out(w[1]), out(w[0])])).collect()
    }
}

/// The place of a point beside a river: how far to its left it is, how far its middle is, and how far its two banks are from the
/// middle there.
struct Beside {
    left: f64,
    middle: f64,
    banks: [f64; 2],
}

/// The part of a river near an end: each piece of its middle, with its half widths and its banks.
struct Near<'r> {
    river: &'r River,
    pieces: Vec<usize>,
}

impl<'r> Near<'r> {
    /// The pieces of `river` within `reach` of `p`.
    fn new(river: &'r River, p: P, reach: f64) -> Near<'r> {
        let n = river.centreline.len().min(river.left.len()).min(river.right.len());
        let close = |i: usize| path::to_segment(p, path::of(river.centreline[i]), path::of(river.centreline[i + 1])) <= reach;
        Near { river, pieces: (0..n.saturating_sub(1)).filter(|i| close(*i)).collect() }
    }

    fn beside(&self, p: P) -> Option<Beside> {
        let c = |i: usize| path::of(self.river.centreline[i]);
        let far = |i: usize| path::to_segment(p, c(i), c(i + 1));
        let i = self.pieces.iter().copied().min_by(|a, b| far(*a).total_cmp(&far(*b)))?;
        let (a, b) = (c(i), c(i + 1));
        let along = path::sub(b, a);
        let t = (path::dot(path::sub(p, a), along) / path::dot(along, along).max(1.0)).clamp(0.0, 1.0);
        let q = path::add(a, path::scale(along, t));
        let normal = path::left(path::unit(along)?);
        let bank = |side: &[fantasymapcraft_geom::GridPoint]| {
            let at = |i: usize| path::len(path::sub(path::of(side[i]), c(i)));
            at(i) + (at(i + 1) - at(i)) * t
        };
        Some(Beside { left: path::dot(path::sub(p, q), normal), middle: path::len(path::sub(p, q)), banks: [bank(&self.river.left), bank(&self.river.right)] })
    }

    /// The half width of the river's profile where it is nearest to `p`.
    fn half(&self, p: P) -> f64 {
        let far = |i: &usize| path::len(path::sub(path::of(self.river.centreline[*i]), p));
        let i = self.pieces.iter().flat_map(|i| [*i, *i + 1]).min_by(|a, b| far(a).total_cmp(&far(b)));
        i.and_then(|i| self.river.half_widths.get(i)).map_or(0.0, |h| h.0 as f64)
    }

    /// How far the bank on the left (`left`) or the right is from `p`.
    fn to_bank(&self, p: P, left: bool) -> f64 {
        let bank = if left { &self.river.left } else { &self.river.right };
        self.pieces.iter().map(|&i| path::to_segment(p, path::of(bank[i]), path::of(bank[i + 1]))).fold(f64::INFINITY, f64::min)
    }
}

/// How river `own`, given from its end back as its middle, its half width and its two bank points, enters `other`: the most its half
/// width may be at each point of its last stretch, and the end. `None` where it is left as it is.
pub(crate) fn entry(own: &[(P, f64, [P; 2])], other: &River) -> Option<(Vec<f64>, Entry)> {
    let &(end, half, _) = own.first()?;
    let bank_at = |(c, _, banks): &(P, f64, [P; 2])| banks.iter().map(|b| path::len(path::sub(*b, *c))).fold(0.0, f64::max);
    let widest = own.iter().take(64).map(bank_at).fold(half, f64::max);
    let whole = Near::new(other, end, f64::INFINITY);
    let at = whole.beside(end)?;
    let in_it = at.banks[0].max(at.banks[1]);
    if at.middle > in_it {
        return None;
    }
    let their_half = whole.half(end);
    // How far back its end is followed, and how far off the other river can matter to it there.
    let followed = FOLLOWED * widest.max(in_it);
    let mut near = Near::new(other, end, 2.0 * followed);
    let mut way = Vec::new();
    let mut back = 0.0;
    let mut last = end;
    for step in own {
        back += path::len(path::sub(step.0, last));
        last = step.0;
        way.push((back, step));
    }
    let leaves = |near: &Near<'_>, p: P| near.beside(p).filter(|b| b.middle > b.banks[0].max(b.banks[1]));
    let some = way.partition_point(|(back, _)| *back <= followed).saturating_add(1).min(way.len());
    let mut from = way.iter().take(some).find_map(|(_, (p, ..))| leaves(&near, *p));
    if from.is_some() {
        way.truncate(some);
    } else {
        // All of it: no point is farther from its end than it is long.
        near = Near::new(other, end, back + 2.0 * in_it);
        if way.len().saturating_mul(near.pieces.len()) > LOOKED_AT {
            return None;
        }
        from = way.iter().skip(some).find_map(|(_, (p, ..))| leaves(&near, *p));
    }
    let outside = |p: P| leaves(&near, p);
    // Its far banks: that across from the side it comes from, or both; of each, whether it is the left one.
    let far_banks = from.map_or_else(|| vec![true, false], |b| vec![b.left < 0.0]);
    let to_far = |p: P| far_banks.iter().map(|&left| near.to_bank(p, left)).fold(f64::INFINITY, f64::min);
    let room = to_far(end);
    let past = |b: P| {
        near.beside(b).is_some_and(|at| {
            let beyond = |left: bool| (at.left > 0.0) == left && at.left != 0.0 && at.left.abs() > at.banks[usize::from(!left)] + 2.0;
            far_banks.iter().any(|&left| beyond(left))
        })
    };
    // Its own stretch: until it is as wide as it is by itself again.
    let most = |back: f64, p: P| (ROOM * to_far(p)).min((ROOM * room).min(their_half) + EASE * back);
    let mut caps = Vec::new();
    for (back, step) in &way {
        let cap = most(*back, step.0);
        if cap >= bank_at(step) && outside(step.0).is_some() {
            break;
        }
        caps.push(cap);
    }
    let shows = way.iter().take(caps.len()).any(|(_, (.., banks))| banks.iter().any(|b| past(*b)));
    if half <= AS_WIDE * their_half && !shows {
        return None;
    }
    let run = way.get(caps.len().saturating_sub(1)).map_or(0.0, |(back, _)| *back) + in_it;
    let beside = Near::new(other, end, run);
    let (Some(first), Some(last)) = (beside.pieces.iter().min(), beside.pieces.iter().max()) else { return None };
    let mut entry = Entry { along: Vec::new(), room };
    for &left in &far_banks {
        let bank = if left { &other.left } else { &other.right };
        let far = |i: usize| {
            let c = path::of(other.centreline[i]);
            let across = path::sub(path::of(bank[i]), c);
            path::unit(across).map(|away| ((c, away), path::len(across)))
        };
        let (along, rooms): (Vec<(P, P)>, Vec<f64>) = (*first..=last + 1).filter_map(far).unzip();
        entry.along.push(along);
        entry.room = rooms.into_iter().fold(entry.room, f64::max);
    }
    Some((caps, entry))
}
