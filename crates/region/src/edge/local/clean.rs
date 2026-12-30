//! Cleaning a stretch between anchors, and the check that a rewritten ring's gaps are as before.

use super::*;

/// The points a local cleaning gives a stretch's chunks (by their place in the stretch), and the
/// places in the ring of the chunks holding the inner points of its left and right anchors (so
/// that the ring from `right` around to the next stretch's `left` holds both points of each).
pub(super) struct Cleaned {
    pub(super) points: BTreeMap<usize, Vec<GridPoint>>,
    pub(super) left: usize,
    pub(super) right: usize,
}

/// The emitted points of a chunk (a range of a stretch's), and which of them the cleaning before
/// kept.
pub(super) type KeptBefore = (std::ops::Range<usize>, Vec<bool>);

/// The emitted points of chunk `c` of a stretch (a range of `pts`), and which of them the
/// cleaning before kept (the derived chunk's points among them, matched by position, which must
/// be distinct): `None` when that cannot be told.
pub(super) fn kept_before(st: &RingData<'_>, c: usize, pts: &[(GridPoint, bool, u32)], of: &[usize]) -> Option<KeptBefore> {
    let lo = of.iter().position(|&k| k == c)?;
    let hi = lo + of.iter().skip(lo).take_while(|&&k| k == c).count();
    let old = st.chunks.get(c)?.old.as_ref()?;
    let mut by: BTreeMap<GridPoint, usize> = BTreeMap::new();
    for (i, p) in pts.get(lo..hi)?.iter().enumerate() {
        if by.insert(p.0, i).is_some() {
            return None;
        }
    }
    let mut kept = vec![false; hi - lo];
    let mut last: Option<usize> = None;
    for q in old.points() {
        let i = *by.get(q)?;
        if last.is_some_and(|l| l >= i) {
            return None;
        }
        last = Some(i);
        *kept.get_mut(i)? = true;
    }
    Some((lo..hi, kept))
}

/// `geom`'s cleaning of `x` (a run of a ring's emission) with its first and last points held:
/// repeats (the first of a run kept, or the ring's first point, at `start`) and straight-through
/// points removed, all of them in one pass, until none is left. Each point keeps its tag.
pub(super) fn clean_run(mut x: Vec<(GridPoint, u32)>, start: Option<u32>) -> Vec<(GridPoint, u32)> {
    loop {
        // Repeats: a run keeps its first point, or the ring's first point when it holds it.
        let mut out: Vec<(GridPoint, u32)> = Vec::with_capacity(x.len());
        for p in x {
            match out.last_mut() {
                Some(l) if l.0 == p.0 => {
                    if Some(p.1) == start {
                        *l = p;
                    }
                }
                _ => out.push(p),
            }
        }
        x = out;
        let n = x.len();
        if n < 3 {
            return x;
        }
        let at = |i: usize| x.get(i).map_or(GridPoint::default(), |p| p.0);
        let keep: Vec<bool> = (0..n).map(|i| i == 0 || i == n - 1 || turn(at(i - 1), at(i), at(i + 1)) != 0).collect();
        if keep.iter().all(|&k| k) {
            return x;
        }
        let mut keep = keep.into_iter();
        x.retain(|_| keep.next().unwrap_or(true));
    }
}

/// The local cleaning of stretch `st` (see the [module](self) docs), its last emission `pts`.
pub(super) fn clean_stretch(st: &RingData<'_>, pts: &[(GridPoint, bool, u32)], cleaned: &mut u64) -> Result<Cleaned, Stop> {
    let none = || Stop::Whole("no anchor beside a change");
    // The chunk of each point, by its sample.
    let of: Vec<usize> = pts.iter().map(|p| st.chunks.iter().position(|c| c.samples.contains(&(p.2 as usize))).unwrap_or(usize::MAX)).collect();
    let (Some(fw), Some(lw)) = (st.chunks.iter().position(|c| c.work), st.chunks.iter().rposition(|c| c.work)) else {
        return Err(Stop::Whole("a stretch to clean has no worked chunk"));
    };
    let mut memo: BTreeMap<usize, Option<KeptBefore>> = BTreeMap::new();
    let mut kept = |i: usize| -> bool {
        let Some(&c) = of.get(i) else { return false };
        if st.chunks.get(c).is_none_or(|c| c.work) {
            return false;
        }
        let k = memo.entry(c).or_insert_with(|| kept_before(st, c, pts, &of));
        k.as_ref().is_some_and(|(r, v)| r.contains(&i) && v.get(i - r.start).copied().unwrap_or(false))
    };
    // The left anchor `(l, l + 1)`: two consecutive points before the worked chunks, both kept
    // before, nearest them; never the stretch's first point (the point before the stretch may hold
    // it). The right one `(r − 1, r)` likewise after them.
    let first_work = of.iter().position(|&c| c >= fw).unwrap_or(pts.len());
    let l = (2..first_work).rev().find(|&i| kept(i - 1) && kept(i)).map(|i| i - 1).ok_or_else(none)?;
    let last_work = of.iter().rposition(|&c| c <= lw).map_or(0, |i| i + 1);
    let r = (last_work.max(1)..pts.len()).find(|&j| kept(j - 1) && kept(j)).ok_or_else(none)?;
    let (Some(&cl), Some(&cr)) = (of.get(l), of.get(r)) else { return Err(none()) };
    let (Some(head), Some(tail)) = (memo.get(&cl).cloned().flatten(), memo.get(&cr).cloned().flatten()) else { return Err(none()) };
    let start = st.seam.map(|s| s as u32);
    let run: Vec<(GridPoint, u32)> = pts.get(l..=r).ok_or_else(none)?.iter().map(|p| (p.0, p.2)).collect();
    *cleaned += run.len() as u64;
    let local = clean_run(run, start);
    let (Some(q), Some(q2), Some(pl), Some(pr)) = (pts.get(l + 1), pts.get(r - 1), pts.get(l), pts.get(r)) else { return Err(none()) };
    if !(local.iter().any(|p| p.1 == q.2) && local.iter().any(|p| p.1 == q2.2)) {
        return Err(Stop::Whole("an anchor did not hold"));
    }
    // Each chunk from the left anchor's to the right one's: what the cleaning before kept up to
    // the left anchor, the local cleaning's points, and what it kept from the right anchor on.
    let chunk_of_tag = |t: u32| st.chunks.iter().position(|c| c.samples.contains(&(t as usize)));
    let before = |(range, k): &KeptBefore, keep: &dyn Fn(usize) -> bool| -> Vec<GridPoint> {
        range.clone().filter(|&i| keep(i) && k.get(i - range.start).copied().unwrap_or(false)).filter_map(|i| pts.get(i).map(|p| p.0)).collect()
    };
    let mut points: BTreeMap<usize, Vec<GridPoint>> = BTreeMap::new();
    for c in cl..=cr {
        let mut v = if c == cl { before(&head, &|i| i <= l) } else { Vec::new() };
        v.extend(local.iter().filter(|p| p.1 != pl.2 && p.1 != pr.2 && chunk_of_tag(p.1) == Some(c)).map(|p| p.0));
        if c == cr {
            v.extend(before(&tail, &|i| i >= r));
        }
        points.insert(c, v);
    }
    // The anchors' chunks, both points of each anchor pair outside them.
    let (Some(lc), Some(rc)) = (of.get(l + 1).and_then(|&c| st.chunks.get(c)), of.get(r - 1).and_then(|&c| st.chunks.get(c))) else { return Err(none()) };
    Ok(Cleaned { points, left: lc.index, right: rc.index })
}

/// For a ring the change rewrote, read in stretches whose anchors' chunks are `anchors` (the
/// left's and the right's places in the ring, per stretch): the chunks between one stretch's right
/// anchor and the next one's left (a *gap*) are a run of one ring before's, in the same order (the
/// same runs of shared nodes and chunks), and the ring's start lies at the same place of each gap
/// as that ring's did, or in neither (see the [module](self) docs). Gaps may come from different
/// rings before (rings the change joined).
pub(super) fn check_gaps(nr: &NewRing<'_>, mut anchors: Vec<(usize, usize)>, compared: &Comparison<'_>, old: &EdgeState, nodes: &mut u64) -> Result<(), Stop> {
    // A ring's runs as (first place, chunks, address, only one outline holds it).
    type Plain = (usize, usize, usize, bool);
    let Some(runs) = &nr.runs else { return Ok(()) };
    let n = nr.count();
    anchors.sort_unstable();
    if anchors.is_empty() || n == 0 {
        return Ok(());
    }
    let run_at = |runs: &[Plain], j: usize| -> Option<(usize, usize)> {
        let k = runs.partition_point(|r| r.0 <= j).checked_sub(1)?;
        runs.get(k).map(|r| (k, j - r.0))
    };
    // The runs from chunk `a` around to chunk `b`, as (address, from, to) in each run.
    let gap = |runs: &[Plain], count: usize, a: usize, b: usize| -> Option<Vec<(usize, usize, usize)>> {
        let mut out = Vec::new();
        let (mut k, mut off) = run_at(runs, a)?;
        let mut left = (b + count - a) % count + 1;
        while left > 0 {
            let r = runs.get(k)?;
            let take = (r.1 - off).min(left);
            if r.3 {
                return None;
            }
            out.push((r.2, off, off + take));
            left -= take;
            (k, off) = ((k + 1) % runs.len(), 0);
        }
        Some(out)
    };
    let new_runs: Vec<Plain> = runs.iter().map(|r| (r.start, r.len, r.addr, matches!(r.was, Was::Own | Was::Lost))).collect();
    let old_place = |j: usize| -> Option<(usize, usize)> {
        let (k, off) = run_at(&new_runs, j)?;
        match runs.get(k)?.was {
            Was::Node(_, e, at) | Was::Chunk(_, e, at) => Some((e, at + off)),
            _ => None,
        }
    };
    // Each ring before a gap comes from, with its runs.
    let mut befores: BTreeMap<usize, (Vec<Plain>, usize)> = BTreeMap::new();
    for (g, &(_, right)) in anchors.iter().enumerate() {
        let next_left = anchors.get((g + 1) % anchors.len()).map_or(0, |a| a.0);
        let (Some((e, oa)), Some((e2, ob))) = (old_place(right), old_place(next_left)) else { return Err(Stop::Whole("a gap has no ring before")) };
        if e != e2 {
            return Err(Stop::Whole("a gap is not of one ring before"));
        }
        if let std::collections::btree_map::Entry::Vacant(slot) = befores.entry(e) {
            let Some(entry) = old.rings.get(e) else { return Err(Stop::Whole("a gap has no ring before")) };
            if !matches!(entry.form, Form::Detailed { .. }) {
                return Err(Stop::Whole("the ring before had no detail"));
            }
            let mut cw = CompareWork::default();
            let mut place = 0usize;
            let mut plain = Vec::new();
            for run in compared.runs(&entry.stored, &mut cw) {
                plain.push((place, run.chunks(), run.addr(), matches!(run, RingRun::Own(_))));
                place += run.chunks();
            }
            *nodes += cw.nodes;
            slot.insert((plain, place));
        }
        let Some((old_runs, old_count)) = befores.get(&e) else { continue };
        let (Some(new_gap), Some(old_gap)) = (gap(&new_runs, n, right, next_left), gap(old_runs, *old_count, oa, ob)) else {
            return Err(Stop::Whole("a gap holds a chunk only one outline holds"));
        };
        if new_gap != old_gap {
            return Err(Stop::Whole("a gap is not as before"));
        }
        // The ring's start, at the same place of the gap both times, or in neither.
        let len = (next_left + n - right) % n;
        let at_new = Some((n - right) % n).filter(|&a| a <= len);
        let at_old = Some((old_count - oa) % (*old_count).max(1)).filter(|&a| a <= len);
        if at_new != at_old {
            return Err(Stop::Whole("the ring's start moved across a gap"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::check::clean;
    use super::*;

    /// The local cleaning, run on a run of a loop held at two points that the whole cleaning keeps
    /// with their neighbours, gives what the whole cleaning gives between them, on loops full of
    /// repeats, spikes and straight-through points.
    #[test]
    fn a_cleaning_held_at_kept_points_is_the_whole_cleaning_between_them() {
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = |m: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % m
        };
        let mut compared = 0;
        for _ in 0..3_000 {
            let n = 12 + next(30) as usize;
            let mut points: Vec<GridPoint> = Vec::new();
            for _ in 0..n {
                let p = match next(5) {
                    0 => points.last().copied().unwrap_or_default(),
                    1 if points.len() >= 2 => {
                        let (a, b) = (points[points.len() - 2], points[points.len() - 1]);
                        GridPoint::new(2 * b.x - a.x, 2 * b.y - a.y)
                    }
                    2 if points.len() >= 2 => points[points.len() - 2],
                    _ => GridPoint::new(next(9) as i64, next(9) as i64),
                };
                points.push(p);
            }
            let tagged: Vec<(GridPoint, u32)> = (0u32..).zip(&points).map(|(i, &p)| (p, i)).collect();
            let whole = clean(tagged.clone());
            if whole.len() < 6 {
                continue;
            }
            let kept: BTreeSet<u32> = whole.iter().map(|p| p.1).collect();
            // Two pairs of consecutive points both kept, away from the loop's start.
            let pairs: Vec<usize> =
                (2..n - 1).filter(|&i| kept.contains(&(i as u32 - 1)) && kept.contains(&(i as u32)) && points[i - 1] != points[i]).collect();
            let (Some(&a), Some(&b)) = (pairs.first(), pairs.last()) else { continue };
            if b <= a + 1 {
                continue;
            }
            let (l, r) = (a - 1, b);
            let local = clean_run(tagged[l..=r].to_vec(), None);
            let held = local.iter().any(|p| p.1 == (l + 1) as u32) && local.iter().any(|p| p.1 == (r - 1) as u32);
            if !held {
                continue;
            }
            let between: Vec<(GridPoint, u32)> = whole.iter().filter(|p| (l as u32..=r as u32).contains(&p.1)).copied().collect();
            assert_eq!(local, between, "{points:?} between {l} and {r}");
            compared += 1;
        }
        assert!(compared > 300, "{compared}");
    }
}
