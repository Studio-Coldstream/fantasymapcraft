//! [`MultiPolygon::from_loops_beside`]: the region of many short-edged loops (a pen's ink along a coast) made strip by
//! strip, side by side, the same one [`MultiPolygon::from_loops`] makes.
//!
//! **The rule it follows: no edge is ever cut**, as for [`crate::restricted`]: a cut edge's rounded piece would cross the
//! others elsewhere. The plane is cut by upright lines into strips of about as many points each, and each strip's region is
//! made from every edge that meets its **window**, the strip grown by [`MARGIN_EDGES`] times the longest edge, whole. Where
//! a loop leaves the window its way outside goes by a detour further out, from where it leaves to where one comes back on
//! the same side, so the winding within the window is the loops' own.
//!
//! **What a strip gives** are the edges of its region that start in it, from the engine's own contours, whose vertices on
//! a straight line are still there: so each is a piece of an edge given, and as short. A shape wholly in one strip is done;
//! the others' contours are linked across the lines and grouped. Where the boundary passes a point more than once, which one
//! strip sees as all its passes lie in it, the shapes that meet there are paired by [`crate::pairing`]'s rule, as the
//! engine's are.
//!
//! **Checked, not assumed.** What the engine makes of an edge can hang on what it crosses, and that on what that crosses,
//! so strips could in principle differ from the whole. Two neighbours must give the same edges, every one, in a band around
//! the line between them; and the contours must link without a choice. Where they do not, the whole is made at once.
//!
//! **The same however many threads.** What is made side by side would be made one after another too, so only that is taken;
//! anything else (a strip refused, no room for the shares) is done again one after another, and that says.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use fantasymapcraft_base::Limits;
use fantasymapcraft_base::parallel::{Threads, map};
use i_overlay::core::overlay::ShapeType;
use i_overlay::core::overlay_rule::OverlayRule;

use crate::account::no_reserve;
use crate::boolean::engine_shapes;
use crate::budget::within_vertices;
use crate::index::{orient, ray_crossing};
use crate::ring::twice_area;
use crate::{Account, BooleanBudget, GeomError, GridPoint, GridRect, MultiPolygon, Polygon, Ring, pairing};

/// The points a strip is made for, about.
const STRIP_POINTS: usize = 24_000;
/// The most strips.
const MAX_STRIPS: usize = 1024;
/// How far past its strip a window reaches, in longest edges.
const MARGIN_EDGES: i64 = 6;
/// How far either side of a line its two strips must agree, in longest edges.
const BAND_EDGES: i64 = 2;
/// What a strip's working memory is taken to be at least, for how many are made at once: past its share one is refused, and
/// all are made again one after another.
const STRIP_BYTES: u64 = 16 << 20;
/// What the strips' contours hold for each point given, where the loops cross little: theirs (16 B) and the bands.
const CONTOUR_BYTES_PER_POINT: u64 = 24;
/// How many times that they may hold where there is room: loops that cross over and over give more points than they have.
const MOST_CONTOURS: u64 = 32;
/// What linking and grouping hold for each vertex of the contours that reach past a strip: the contours linked, in lists up
/// to twice as long, and their edges by row (an index in each of two rows, in lists up to twice as long).
const LINKING_BYTES_PER_VERTEX: u64 = 72;
/// What a walk or a run of a window takes beside its points: its list in up to three others, and where it goes on.
const BYTES_PER_WALK: u64 = 256;
/// What of that is left once they are grouped, beside the runs they were linked from.
const LINKED_BYTES_PER_VERTEX: u64 = 16;
/// What pairing shapes that meet holds for each vertex: a copy, and `pairing::polygons`' lists.
const PAIRING_BYTES_PER_VERTEX: u64 = 144;
/// What cleaning a shape that meets none holds for each vertex, beside its rings: a copy.
const CLEANING_BYTES_PER_VERTEX: u64 = 16;

type Contour = Vec<GridPoint>;
type Edge = (GridPoint, GridPoint);

/// What is made of the loops strip by strip.
pub(crate) enum Strips {
    Made(MultiPolygon),
    /// Too few points, edges too long, or strips that do not agree: to be made at once.
    AtOnce,
}

/// A strip: the points from `lo` up to, not at, `hi` along x.
#[derive(Clone, Copy)]
struct Strip {
    lo: i64,
    hi: i64,
}

impl Strip {
    fn has(&self, p: &GridPoint) -> bool {
        self.lo <= p.x && p.x < self.hi
    }
}

/// What a strip gives.
#[derive(Default)]
struct Piece {
    /// The shapes wholly in it, each its outer contour and its holes.
    shapes: Vec<Vec<Contour>>,
    /// Of the shapes that reach past it: the contours wholly in it, and the runs of edges that start in it of the others.
    loops: Vec<Contour>,
    runs: Vec<Contour>,
    /// Its points that the boundary passes more than once, sorted.
    touching: Vec<GridPoint>,
    /// Its edges that start in the band around the line before it, and after it, sorted.
    bands: [Vec<Edge>; 2],
}

/// What every strip is made of and within.
#[derive(Clone, Copy)]
struct Work<'a> {
    loops: &'a [Contour],
    /// The longest edge, on either axis.
    edge: i64,
    limits: &'a Limits,
    budget: &'a BooleanBudget,
}

/// The region of `loops` by strips on up to `workers` threads, its working memory counted in `account`. Points a straight
/// line of `loops` goes on through are taken out of them, as the engine would take them out.
pub(crate) fn from_loops(loops: &mut [Contour], limits: &Limits, budget: &BooleanBudget, account: &mut Account, workers: usize) -> Result<Strips, GeomError> {
    let points = loops.iter().map(Vec::len).sum::<usize>();
    // Loops of no area, and points off the map, are for the whole operation to take or refuse.
    if points < 2 * STRIP_POINTS || loops.len() > points / 3 || loops.iter().flatten().any(|p| p.check(limits).is_err()) {
        return Ok(Strips::AtOnce);
    }
    loops.iter_mut().for_each(corners_of);
    let held = account.held();
    account.charge(bytes(points / 64 + loops.len(), 2 * size_of::<i64>() as u64))?;
    let cut = strips_of(loops);
    account.back_to(held);
    let Some((strips, edge)) = cut else { return Ok(Strips::AtOnce) };
    let work = Work { loops, edge, limits, budget };
    let mut done = made(&work, &strips, account, workers);
    if !matches!(done, Ok(Strips::Made(_))) && workers > 1 {
        // Which strip was refused first, and for what, hangs on how many are made at once: one after another says.
        account.back_to(held);
        done = made(&work, &strips, account, 1);
    }
    if matches!(done, Err(GeomError::TooMuchMemory { .. })) {
        // Loops that cross over and over give more than they have: at once they may still find room.
        done = Ok(Strips::AtOnce);
    }
    account.back_to(held);
    if let Ok(Strips::Made(region)) = &done {
        account.charge(region.heap_bytes().unwrap_or(u64::MAX))?;
    }
    done
}

/// Takes out of the closed `points` those a straight line goes on through: the engine does so before it starts, so an edge
/// here is an edge there.
fn corners_of(points: &mut Contour) {
    let through = |a: GridPoint, b: GridPoint, c: GridPoint| {
        let along = |p: GridPoint, q: GridPoint| (i128::from(q.x) - i128::from(p.x), i128::from(q.y) - i128::from(p.y));
        let (u, v) = (along(a, b), along(b, c));
        orient(a, b, c) == 0 && u.0 * v.0 + u.1 * v.1 >= 0
    };
    let mut kept = 0;
    for i in 0..points.len() {
        let Some(p) = points.get(i).copied() else { break };
        while kept >= 2
            && let (Some(a), Some(b)) = (points.get(kept - 2).copied(), points.get(kept - 1).copied())
            && through(a, b, p)
        {
            kept -= 1;
        }
        if let Some(to) = points.get_mut(kept) {
            *to = p;
            kept += 1;
        }
    }
    points.truncate(kept);
    while let [first, .., before, last] = points.as_slice()
        && through(*before, *last, *first)
    {
        points.pop();
    }
    let passed = |p: &Contour| p.iter().zip(p.iter().skip(1)).zip(p.last()).take_while(|((a, b), last)| p.len() > 3 && through(**last, **a, **b)).count();
    if passed(points) > 0 {
        points.remove(0);
    }
}

/// The strips `loops` are made in, and their longest edge on either axis; `None` where they are not worth cutting.
fn strips_of(loops: &[Contour]) -> Option<(Vec<Strip>, i64)> {
    let count = (loops.iter().map(Vec::len).sum::<usize>() / STRIP_POINTS).min(MAX_STRIPS);
    let edge = loops.iter().flat_map(|l| edges(l)).map(|(a, b)| a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))).max()?;
    let edge = i64::try_from(edge).ok()?.max(1);
    let least = edge.checked_mul(4 * MARGIN_EDGES)?;
    let mut xs: Vec<i64> = loops.iter().flat_map(|l| l.iter().step_by(64)).map(|p| p.x).collect();
    xs.sort_unstable();
    let mut lines: Vec<i64> = Vec::new();
    for k in 1..count {
        let x = xs.get(k * xs.len() / count).copied()?;
        if lines.last().is_none_or(|&l| x.saturating_sub(l) >= least) {
            lines.push(x);
        }
    }
    if lines.is_empty() {
        return None;
    }
    let ends = std::iter::once(i64::MIN).chain(lines.iter().copied()).zip(lines.iter().copied().chain(std::iter::once(i64::MAX)));
    Some((ends.map(|(lo, hi)| Strip { lo, hi }).collect(), edge))
}

/// The edges of the closed `points`.
fn edges(points: &[GridPoint]) -> impl Iterator<Item = Edge> + '_ {
    points.iter().zip(points.iter().cycle().skip(1)).map(|(a, b)| (*a, *b))
}

/// `n` times `each`, in bytes.
fn bytes(n: usize, each: u64) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX).saturating_mul(each)
}

/// What `points` points hold, in lists up to twice as long.
fn points_bytes(points: usize) -> u64 {
    bytes(points, 2 * size_of::<GridPoint>() as u64)
}

fn made(work: &Work<'_>, strips: &[Strip], account: &mut Account, workers: usize) -> Result<Strips, GeomError> {
    let pieces = if workers > 1 { pieces_beside(work, strips, account, workers)? } else { pieces(work, strips, account)? };
    match pieces {
        Some(pieces) => joined(work, pieces, account, workers),
        None => Ok(Strips::AtOnce),
    }
}

/// What each strip gives, one after another, charged to `account`; `None` where one cannot be told.
fn pieces(work: &Work<'_>, strips: &[Strip], account: &mut Account) -> Result<Option<Vec<Piece>>, GeomError> {
    let mut pieces = Vec::new();
    for &strip in strips {
        let held = account.held();
        let Some(piece) = piece_of(work, strip, account)? else { return Ok(None) };
        account.back_to(held);
        account.charge(piece.bytes())?;
        pieces.push(piece);
    }
    Ok(Some(pieces))
}

/// [`pieces`] on up to `workers` threads, with room set aside for what they give and a share each of the rest: what finds
/// room here does one after another too.
fn pieces_beside(work: &Work<'_>, strips: &[Strip], account: &mut Account, workers: usize) -> Result<Option<Vec<Piece>>, GeomError> {
    let least = bytes(work.loops.iter().map(Vec::len).sum(), CONTOUR_BYTES_PER_POINT);
    let contours = least.max(least.saturating_mul(MOST_CONTOURS).min(account.room() / 4));
    let room = account.room().saturating_sub(contours);
    let workers = workers.min(strips.len()).min(usize::try_from(room / STRIP_BYTES).unwrap_or(usize::MAX)).max(1);
    let share = room / workers as u64;
    let (kept, most, refused) = (AtomicU64::new(0), AtomicU64::new(0), AtomicBool::new(false));
    let pieces = map(&Threads(workers), strips, |&strip| {
        if refused.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let mut own = Account::new(share);
        let piece = piece_of(work, strip, &mut own).map(|piece| {
            let held = piece.as_ref().map_or(0, Piece::bytes);
            piece.filter(|_| kept.fetch_add(held, Ordering::Relaxed).saturating_add(held) <= contours)
        });
        most.fetch_max(own.peak(), Ordering::Relaxed);
        refused.fetch_or(!matches!(piece, Ok(Some(_))), Ordering::Relaxed);
        piece
    });
    // What the workers held at most beside what they gave, refused or not, for the account's peak: within the room above.
    account.charge(kept.into_inner().min(contours))?;
    let at_once = most.into_inner().saturating_mul(workers as u64);
    account.charge(at_once)?;
    account.release(at_once);
    pieces.into_iter().collect()
}

impl Piece {
    /// What it holds.
    fn bytes(&self) -> u64 {
        let lists = self.shapes.len() + self.loops.len() + self.runs.len() + self.shapes.iter().map(Vec::len).sum::<usize>();
        let points = self.shapes.iter().flatten().chain(&self.loops).chain(&self.runs).map(Vec::capacity).sum::<usize>() + self.touching.capacity();
        let bands = self.bands.iter().map(Vec::capacity).sum::<usize>();
        bytes(lists, size_of::<Contour>() as u64)
            .saturating_add(bytes(points, size_of::<GridPoint>() as u64))
            .saturating_add(bytes(bands, size_of::<Edge>() as u64))
    }
}

/// The region within `strip`; `None` where it cannot be told from here.
fn piece_of(work: &Work<'_>, strip: Strip, account: &mut Account) -> Result<Option<Piece>, GeomError> {
    let margin = work.edge.saturating_mul(MARGIN_EDGES).saturating_add(16);
    let window = Strip { lo: strip.lo.saturating_sub(margin), hi: strip.hi.saturating_add(margin) };
    let Some(walks) = walks_in(work, window, account)? else { return Ok(None) };
    within_vertices(walks.iter().map(Vec::as_slice), work.budget)?;
    let given: Vec<&[GridPoint]> = walks.iter().map(Vec::as_slice).collect();
    let shapes = engine_shapes(&[(given, ShapeType::Subject)], OverlayRule::Subject, work.limits, work.budget, Some(account), &mut no_reserve)?;
    let mut piece = Piece::default();
    let band = work.edge.saturating_mul(BAND_EDGES);
    let near = |p: &GridPoint, line: i64| line != i64::MIN && line != i64::MAX && p.x.saturating_sub(line).abs() <= band;
    let mut own: Vec<GridPoint> = Vec::new();
    for shape in shapes {
        for (a, b) in shape.iter().flat_map(|c| edges(c)) {
            for (line, list) in [strip.lo, strip.hi].into_iter().zip(&mut piece.bands) {
                if near(&a, line) {
                    list.push((a, b));
                }
            }
            if strip.has(&a) {
                own.push(a);
                // A piece of an edge given, so no longer than one, but for the rounding of its ends.
                if a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)) > work.edge.unsigned_abs() + 2 {
                    return Ok(None);
                }
            }
        }
        if shape.iter().flatten().all(|p| strip.has(p)) {
            piece.shapes.push(shape);
            continue;
        }
        for contour in shape {
            if contour.iter().all(|p| strip.has(p)) {
                piece.loops.push(contour);
            } else {
                runs_of(&contour, strip, &mut piece.runs);
            }
        }
    }
    own.sort_unstable();
    piece.touching = own.iter().zip(own.iter().skip(1)).filter(|(a, b)| a == b).map(|(a, _)| *a).collect();
    piece.touching.dedup();
    piece.bands.iter_mut().for_each(|b| b.sort_unstable());
    piece.bands.iter_mut().for_each(Vec::shrink_to_fit);
    piece.shapes.iter_mut().flatten().chain(&mut piece.loops).chain(&mut piece.runs).for_each(Vec::shrink_to_fit);
    Ok(Some(piece))
}

/// The runs of the edges of `contour` that start in `strip`, each the points it passes, given to `out`. One edge at least
/// does not.
fn runs_of(contour: &[GridPoint], strip: Strip, out: &mut Vec<Contour>) {
    let Some(start) = contour.iter().position(|p| !strip.has(p)) else { return };
    let mut run: Contour = Vec::new();
    for p in contour.iter().cycle().skip(start).take(contour.len() + 1) {
        if strip.has(p) {
            run.push(*p);
        } else if !run.is_empty() {
            run.push(*p);
            out.push(std::mem::take(&mut run));
        }
    }
}

/// Closed walks of every edge of the loops that meets `window`, whole, and detours past it; `None` where they do not close.
fn walks_in(work: &Work<'_>, window: Strip, account: &mut Account) -> Result<Option<Vec<Contour>>, GeomError> {
    let side = |p: GridPoint| if p.x < window.lo { -1i8 } else { i8::from(p.x > window.hi) };
    let meets = |a: GridPoint, b: GridPoint| side(a) != side(b) || side(a) == 0;
    // Counted, charged, then taken.
    let loops = || work.loops.iter().filter(|l| l.len() >= 3);
    let (mut points, mut lists) = (0usize, 0usize);
    for l in loops() {
        let mut before = l.last().zip(l.first()).is_some_and(|(a, b)| meets(*a, *b));
        let whole = before;
        let from = points;
        for (a, b) in edges(l) {
            let here = meets(a, b);
            points += usize::from(here);
            lists += usize::from(here && !before);
            before = here;
        }
        lists += usize::from(whole && points > from);
    }
    account.charge(points_bytes(points.saturating_mul(3)).saturating_add(bytes(lists, BYTES_PER_WALK)))?;
    let mut walks: Vec<Contour> = Vec::new();
    let mut runs: Vec<Contour> = Vec::new();
    for l in loops() {
        let n = l.len();
        let at = |i: usize| l.get(i % n.max(1)).copied().unwrap_or_default();
        let Some(first) = (0..n).find(|&i| !meets(at(i), at(i + 1))) else {
            walks.push(l.clone());
            continue;
        };
        let mut run: Contour = Vec::new();
        for i in first + 1..=first + n {
            let (a, b) = (at(i), at(i + 1));
            if meets(a, b) {
                if run.is_empty() {
                    run.push(a);
                }
                run.push(b);
            } else if !run.is_empty() {
                runs.push(std::mem::take(&mut run));
            }
        }
    }
    // Where each run goes on: from its end to the start of one on the same side, the nearest along the line that leaves no
    // two detours crossing.
    let mut onward: Vec<usize> = vec![usize::MAX; runs.len()];
    for s in [-1i8, 1] {
        let starts = runs.iter().enumerate().filter_map(|(i, r)| r.first().map(|p| (*p, false, i)));
        let ends = runs.iter().enumerate().filter_map(|(i, r)| r.last().map(|p| (*p, true, i)));
        let mut along: Vec<(i64, i64, bool, usize)> = starts.chain(ends).filter(|(p, ..)| side(*p) == s).map(|(p, end, i)| (p.y, p.x, end, i)).collect();
        along.sort_unstable();
        let mut open: Vec<(bool, usize)> = Vec::new();
        for (_, _, end, i) in along {
            match open.last().copied() {
                Some((other, j)) if other != end => {
                    open.pop();
                    let (from, to) = if end { (i, j) } else { (j, i) };
                    if let Some(o) = onward.get_mut(from) {
                        *o = to;
                    }
                }
                _ => open.push((end, i)),
            }
        }
        if !open.is_empty() {
            return Ok(None);
        }
    }
    let most = work.limits.max_extent_quanta();
    let out = work.edge.saturating_add(1);
    let mut used = vec![false; runs.len()];
    for first in 0..runs.len() {
        let mut walk: Contour = Vec::new();
        let mut at = first;
        while let Some(false) = used.get(at).copied() {
            if let Some(u) = used.get_mut(at) {
                *u = true;
            }
            let Some(run) = runs.get_mut(at).map(std::mem::take) else { break };
            let Some((last, next)) = run.last().copied().zip(onward.get(at).copied()) else { return Ok(None) };
            walk.extend(run);
            // The run it goes on along has been taken where it closes the walk.
            let to = runs.get(next).and_then(|r| r.first()).or(walk.first()).copied().unwrap_or(last);
            let x = if side(last) < 0 { window.lo.saturating_sub(out).max(-most) } else { window.hi.saturating_add(out).min(most) };
            walk.extend([GridPoint::new(x, last.y), GridPoint::new(x, to.y)]);
            at = next;
        }
        if !walk.is_empty() {
            walks.push(walk);
        }
    }
    Ok(Some(walks))
}

/// The strips' pieces as one region.
fn joined(work: &Work<'_>, mut pieces: Vec<Piece>, account: &mut Account, workers: usize) -> Result<Strips, GeomError> {
    if !pieces.iter().zip(pieces.iter().skip(1)).all(|(a, b)| a.bands.get(1) == b.bands.first()) {
        return Ok(Strips::AtOnce);
    }
    let mut shapes: Vec<Vec<Contour>> = Vec::new();
    let (mut loops, mut runs): (Vec<Contour>, Vec<Contour>) = (Vec::new(), Vec::new());
    // In order, as the strips are.
    let mut touching: Vec<GridPoint> = Vec::new();
    for piece in &mut pieces {
        shapes.append(&mut piece.shapes);
        loops.append(&mut piece.loops);
        runs.append(&mut piece.runs);
        touching.append(&mut piece.touching);
    }
    drop(pieces);
    let crossing = loops.iter().chain(&runs).map(Vec::len).sum();
    account.charge(bytes(crossing, LINKING_BYTES_PER_VERTEX))?;
    let Some(linked) = linked(runs) else { return Ok(Strips::AtOnce) };
    loops.extend(linked);
    let Some(grouped) = grouped(loops, work.edge, work.budget) else { return Ok(Strips::AtOnce) };
    shapes.extend(grouped);
    account.release(bytes(crossing, LINKING_BYTES_PER_VERTEX - LINKED_BYTES_PER_VERTEX));
    let mut groups = meeting(&shapes, &touching);
    let size = |group: &(bool, Vec<usize>)| group.1.iter().filter_map(|&i| shapes.get(i)).flatten().map(Vec::len).sum::<usize>();
    let takes = |group: &(bool, Vec<usize>)| bytes(size(group), if group.0 { PAIRING_BYTES_PER_VERTEX } else { CLEANING_BYTES_PER_VERTEX });
    groups.sort_by_cached_key(|g| std::cmp::Reverse(takes(g)));
    // Every ring made, and the most that as many groups as are made at once take.
    account.charge(points_bytes(groups.iter().map(size).sum()))?;
    account.charge(groups.iter().take(workers).map(takes).fold(0, u64::saturating_add))?;
    let polygons = map(&Threads(workers), &groups, |(meet, group)| -> Result<Vec<Polygon>, GeomError> {
        let shapes = group.iter().filter_map(|&i| shapes.get(i));
        if *meet {
            return pairing::polygons(shapes.cloned().collect(), work.limits, work.budget).map(|(polygons, _)| polygons);
        }
        let ring = |c: &Contour| Ring::new(c.iter().copied(), work.limits).ok();
        Ok(shapes.filter_map(|s| Some(Polygon::new(ring(s.first()?)?, s.iter().skip(1).filter_map(ring)))).collect())
    });
    let polygons = polygons.into_iter().collect::<Result<Vec<_>, _>>()?;
    Ok(Strips::Made(MultiPolygon::new(polygons.into_iter().flatten())))
}

/// `shapes` by which of them meet at one of the points `touching` (sorted), one another or themselves, the first of each
/// group first; and whether they do: a shape alone that touches nothing is as it is.
fn meeting(shapes: &[Vec<Contour>], touching: &[GridPoint]) -> Vec<(bool, Vec<usize>)> {
    let mut group: Vec<usize> = (0..shapes.len()).collect();
    let mut touches = vec![false; shapes.len()];
    let top = |group: &[usize], mut i: usize| {
        while let Some(&up) = group.get(i)
            && up != i
        {
            i = up;
        }
        i
    };
    // The first shape at each point.
    let mut at: Vec<Option<usize>> = vec![None; touching.len()];
    for (i, shape) in shapes.iter().enumerate() {
        for found in shape.iter().flatten().filter_map(|p| touching.binary_search(p).ok()) {
            if let Some(t) = touches.get_mut(i) {
                *t = true;
            }
            let Some(first) = at.get_mut(found).map(|f| *f.get_or_insert(i)) else { continue };
            let (a, b) = (top(&group, first), top(&group, i));
            if let Some(g) = group.get_mut(a.max(b)) {
                *g = a.min(b);
            }
        }
    }
    let mut out: BTreeMap<usize, (bool, Vec<usize>)> = BTreeMap::new();
    for (i, &t) in touches.iter().enumerate() {
        let entry = out.entry(top(&group, i)).or_default();
        entry.0 |= t;
        entry.1.push(i);
    }
    out.into_values().collect()
}

/// `runs` linked end to start into closed contours; `None` where one ends where none starts, or more than one, or where
/// another has ended.
fn linked(mut runs: Vec<Contour>) -> Option<Vec<Contour>> {
    let mut starts: BTreeMap<GridPoint, usize> = BTreeMap::new();
    for (i, r) in runs.iter().enumerate() {
        if starts.insert(*r.first()?, i).is_some() {
            return None;
        }
    }
    let mut out = Vec::new();
    for first in 0..runs.len() {
        let mut walk: Contour = Vec::new();
        let mut at = first;
        loop {
            let run = std::mem::take(runs.get_mut(at)?);
            if run.is_empty() {
                // Taken by an earlier walk: none to start here, or one that does not close.
                if walk.is_empty() { break } else { return None }
            }
            walk.extend_from_slice(run.get(..run.len() - 1)?);
            let end = run.last()?;
            if walk.first() == Some(end) {
                break;
            }
            at = *starts.get(end)?;
        }
        if !walk.is_empty() {
            out.push(walk);
        }
    }
    Some(out)
}

/// A contour with its bounds and twice its area.
struct Placed {
    contour: Contour,
    bounds: GridRect,
    area: i128,
}

/// The edges of a contour by the rows of its height they reach into, so that a point is compared with those at its height.
struct Rows {
    from: i64,
    height: i64,
    rows: Vec<Vec<usize>>,
}

impl Rows {
    /// Rows at least `edge` high, the longest of its edges, so that each is in two at most.
    fn of(contour: &[GridPoint], bounds: GridRect, edge: i64) -> Rows {
        let count = i64::try_from(contour.len() / 16).unwrap_or(i64::MAX).clamp(1, 4096);
        let from = bounds.min().y;
        let tall = bounds.max().y.saturating_sub(from);
        let height = (tall / count).saturating_add(1).max(edge.saturating_add(2));
        let mut rows = vec![Vec::new(); usize::try_from(tall / height + 1).unwrap_or(1)];
        for (i, (a, b)) in edges(contour).enumerate() {
            let row = |y: i64| usize::try_from(y.saturating_sub(from) / height).unwrap_or_default();
            let (lo, hi) = (row(a.y.min(b.y)), row(a.y.max(b.y)));
            rows.iter_mut().take(hi.saturating_add(1)).skip(lo).for_each(|r| r.push(i));
        }
        Rows { from, height, rows }
    }

    /// Whether the middle of the edge from `a` to `b` is inside `contour`, whose rows these are, at doubled coordinates so
    /// exact; `None` where it lies on it. What it read is taken from `left`, `None` where that does not do.
    fn hold(&self, contour: &[GridPoint], (a, b): Edge, left: &mut usize) -> Option<bool> {
        let middle = GridPoint::new(a.x.saturating_add(b.x), a.y.saturating_add(b.y));
        let row = self.rows.get(usize::try_from(middle.y.div_euclid(2).saturating_sub(self.from) / self.height).ok()?)?;
        *left = left.checked_sub(row.len())?;
        let mut winding = 0;
        for &i in row {
            let twice = |p: GridPoint| GridPoint::new(p.x.saturating_mul(2), p.y.saturating_mul(2));
            let (a, b) = (twice(*contour.get(i)?), twice(*contour.get(i + 1).or(contour.first())?));
            if GridRect::new(a, b).contains(middle) && orient(a, b, middle) == 0 {
                return None;
            }
            winding += ray_crossing(a, b, i128::from(middle.x), i128::from(middle.y));
        }
        Some(winding != 0)
    }
}

/// `contours` as shapes, each hole with the smallest outer contour around it; `None` where a hole has none, lies along one,
/// or finding them would compare more than `budget`'s pairs. No edge is longer than `edge` but by its ends' rounding.
fn grouped(contours: Vec<Contour>, edge: i64, budget: &BooleanBudget) -> Option<Vec<Vec<Contour>>> {
    let place = |contour: Contour| Some(Placed { bounds: GridRect::bounding(contour.iter().copied())?, area: twice_area(&contour), contour });
    let (mut outers, holes): (Vec<Placed>, Vec<Placed>) = contours.into_iter().map(place).collect::<Option<Vec<_>>>()?.into_iter().partition(|c| c.area > 0);
    outers.sort_by_key(|o| o.area);
    let mut rows: Vec<Option<Rows>> = outers.iter().map(|_| None).collect();
    let mut theirs: Vec<Vec<Contour>> = outers.iter().map(|_| Vec::new()).collect();
    let mut left = budget.max_segment_pairs;
    for hole in holes {
        let first = edges(&hole.contour).next()?;
        let mut found = None;
        for (i, (outer, rows)) in outers.iter().zip(&mut rows).enumerate() {
            left = left.checked_sub(1)?;
            let around = outer.bounds.contains(hole.bounds.min()) && outer.bounds.contains(hole.bounds.max());
            if around && rows.get_or_insert_with(|| Rows::of(&outer.contour, outer.bounds, edge)).hold(&outer.contour, first, &mut left)? {
                found = Some(i);
                break;
            }
        }
        theirs.get_mut(found?)?.push(hole.contour);
    }
    Some(outers.into_iter().zip(theirs).map(|(o, holes)| std::iter::once(o.contour).chain(holes).collect()).collect())
}
