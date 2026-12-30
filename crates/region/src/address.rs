//! Coast-run addresses through a deep edit (P1b-O5a; HP-13 §4 item 1, `jobs/notes-o5.md` §6): a
//! point of coast named by its owner's source segment, `(owner, segment, t)` as a span names it,
//! with the stamp of the owner's body it was taken on.
//!
//! **Provenance first.** An address of an owner whose body did not change is the same address:
//! the stack rule keeps every owner's segments and parameters ([`crate::stack_apply`]), so it
//! still names the same point of that body, which the outline shows ([`Mapped::Preserved`]) or a
//! later entry covers ([`Mapped::Hidden`]). An address of the deleted entry is gone
//! ([`Mapped::Deleted`]). An address of a replaced entry (a reshape, or a restyle that changed the
//! body; the segments of the new body are numbered afresh) goes to the edge of the new body that
//! runs along its old segment, exactly where one does: the same two ends, or the same line in the
//! same direction through its point ([`By::Provenance`]).
//!
//! **Then a bounded fallback, never taken as identity** ([`By::Nearest`]): the nearest point of
//! an edge of the new body within `reach` quanta whose direction is within 60° of the old
//! segment's (an outer shore never goes to a hole's), where the straight way from the old point to
//! it crosses neither body's boundary (no jump across a hairpin or a channel), on a ring of the new
//! body the old ring became (any ring holding an edge that runs along an edge of the old ring over a
//! stretch of it: a ring split in several gives them all), or, when
//! no edge of the old ring runs on, on the only ring of its kind. Ties go to the lower segment, then
//! the lower `t`. Two rings within two quanta of the best are ambiguous ([`Unresolved::Ambiguous`]).
//! The way is checked against every edge of both bodies, its ends included: it may touch only the
//! address's own segment at its start and the candidate at its end, and, where an end is exactly a
//! vertex, the edge of the same ring sharing it, there; any other contact, through a vertex, along
//! an edge or near an end, counts as crossing, and so does a way too short to tell.
//! Nothing else is guessed ([`Unresolved::NoCandidate`]); an address taken on another body than the
//! one replaced is [`Unresolved::Stale`].

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_base::blake3::Hasher;
use fantasymapcraft_brush_model::{Outline, Owner};
use fantasymapcraft_geom::{GridPoint, MultiPolygon};

/// The stamp of a body: a hash of its rings' points.
pub type BodyStamp = [u8; 32];

/// The stamp of `body`.
pub fn body_stamp(body: &MultiPolygon) -> BodyStamp {
    let mut h = Hasher::new();
    h.update(b"fantasymapcraft region body stamp");
    for ring in body.rings() {
        h.update(&(ring.points().len() as u64).to_le_bytes());
        for p in ring.points() {
            h.update(&p.x.to_le_bytes()).update(&p.y.to_le_bytes());
        }
    }
    h.finalize()
}

/// A point of coast: `t` along segment `segment` of `owner`'s body (numbered as a span numbers
/// it), taken on the body stamped `stamp`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoastAddress {
    pub owner: Owner,
    pub segment: u32,
    pub t: f64,
    pub stamp: BodyStamp,
}

/// The entry a deep edit changed.
#[derive(Clone, Copy, Debug)]
pub enum EntryChange<'a> {
    /// The entry was taken out of the stack.
    Deleted(ObjectId),
    /// The entry's body `old` became `new`; `reach` (quanta) bounds how far the fallback looks: the
    /// farthest the edit moved the entry's boundary near the address (its knots' move and the
    /// larger half-width), as the caller knows it.
    Replaced { owner: ObjectId, old: &'a MultiPolygon, new: &'a MultiPolygon, reach: i64 },
}

/// How a replaced entry's address found its new place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum By {
    /// An edge of the new body runs along the old segment, through the address's point.
    Provenance,
    /// The bounded fallback, at this distance in quanta: a new address, not the same one.
    Nearest { distance: f64 },
}

/// Why an address found no place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unresolved {
    /// It was taken on another body than the one replaced.
    Stale,
    /// No edge of the new body qualifies.
    NoCandidate,
    /// Edges of two rings qualify within two quanta of each other.
    Ambiguous,
}

/// What became of an address.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mapped {
    /// The same address, on the coast.
    Preserved(CoastAddress),
    /// A new address of the replaced entry, on the coast.
    Remapped {
        to: CoastAddress,
        by: By,
    },
    /// An address of its body that a later entry covers: no coast shows it.
    Hidden {
        at: CoastAddress,
        by: Option<By>,
    },
    /// Its owner was deleted.
    Deleted,
    Unresolved(Unresolved),
}

/// One edge of a body, numbered as spans number it, with its ring and whether that ring is outer.
#[derive(Clone, Copy)]
struct Seg {
    a: GridPoint,
    b: GridPoint,
    ring: usize,
    outer: bool,
}

fn segments(body: &MultiPolygon) -> Vec<Seg> {
    let mut out = Vec::new();
    let mut ring = 0;
    for p in body.polygons() {
        for (k, r) in std::iter::once(p.outer()).chain(p.holes()).enumerate() {
            out.extend(r.edges().map(|(a, b)| Seg { a, b, ring, outer: k == 0 }));
            ring += 1;
        }
    }
    out
}

fn cross(a: GridPoint, b: GridPoint, c: GridPoint) -> i128 {
    (i128::from(b.x) - i128::from(a.x)) * (i128::from(c.y) - i128::from(a.y)) - (i128::from(b.y) - i128::from(a.y)) * (i128::from(c.x) - i128::from(a.x))
}

fn dir(s: &Seg) -> (f64, f64) {
    ((s.b.x - s.a.x) as f64, (s.b.y - s.a.y) as f64)
}

fn at(s: &Seg, t: f64) -> (f64, f64) {
    let (dx, dy) = dir(s);
    (s.a.x as f64 + t * dx, s.a.y as f64 + t * dy)
}

/// The parameter of the projection of `p` on `s`, within 0..1, and the distance to it.
fn project(s: &Seg, p: (f64, f64)) -> (f64, f64) {
    let (dx, dy) = dir(s);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p.0 - s.a.x as f64) * dx + (p.1 - s.a.y as f64) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let q = at(s, t);
    let (dx, dy) = (q.0 - p.0, q.1 - p.1);
    (t, (dx * dx + dy * dy).sqrt())
}

/// Whether `new` runs along `old` on its line, the same way.
fn along(old: &Seg, new: &Seg) -> bool {
    let ((ox, oy), (nx, ny)) = (dir(old), dir(new));
    cross(old.a, old.b, new.a) == 0 && cross(old.a, old.b, new.b) == 0 && ox * nx + oy * ny > 0.0
}

/// The edge of `new` that the old segment runs on through its point at `t` (the same two ends
/// first), with the point's parameter on it.
fn by_provenance(old: &Seg, t: f64, new: &[Seg]) -> Option<(usize, f64)> {
    if let Some(j) = new.iter().position(|n| n.a == old.a && n.b == old.b) {
        return Some((j, t));
    }
    let p = at(old, t);
    new.iter().enumerate().filter(|(_, n)| along(old, n)).find_map(|(j, n)| {
        let (s, d) = project(n, p);
        (d <= 1e-9).then_some((j, s))
    })
}

/// How close, in quanta, counts as touching for the fallback's way (a thousandth of a quantum:
/// below the grid, above the rounding of a point computed on an edge).
const TOUCH: f64 = 1e-3;

/// Where the segment `p → q` meets the edge `e` (its ends included), as parameters along `p → q`:
/// none, one point, or a stretch where they lie along each other.
fn contact(p: (f64, f64), q: (f64, f64), e: &Seg) -> Option<(f64, f64)> {
    let o = |a: (f64, f64), b: (f64, f64)| a.0 * b.1 - a.1 * b.0;
    let (a, b) = ((e.a.x as f64, e.a.y as f64), (e.b.x as f64, e.b.y as f64));
    let (u, v, w) = ((q.0 - p.0, q.1 - p.1), (b.0 - a.0, b.1 - a.1), (a.0 - p.0, a.1 - p.1));
    let (lu, lv) = ((u.0 * u.0 + u.1 * u.1).sqrt(), (v.0 * v.0 + v.1 * v.1).sqrt());
    if lu <= TOUCH {
        // Too short to tell: met.
        return Some((0.0, 1.0));
    }
    if lv == 0.0 {
        let (s, d) = (((a.0 - p.0) * u.0 + (a.1 - p.1) * u.1) / (lu * lu), o(u, w).abs() / lu);
        return ((-TOUCH / lu..=1.0 + TOUCH / lu).contains(&s) && d <= TOUCH).then_some((s.clamp(0.0, 1.0), s.clamp(0.0, 1.0)));
    }
    let (du, dv) = (TOUCH / lu, TOUCH / lv);
    let denom = o(u, v);
    if denom.abs() > 1e-12 * lu * lv {
        let (s, r) = (o(w, v) / denom, o(w, u) / denom);
        return ((-du..=1.0 + du).contains(&s) && (-dv..=1.0 + dv).contains(&r)).then_some((s.clamp(0.0, 1.0), s.clamp(0.0, 1.0)));
    }
    // Parallel: along each other where `e` lies on the way's line.
    if o(u, w).abs() / lu > TOUCH {
        return None;
    }
    let along = |x: (f64, f64)| ((x.0 - p.0) * u.0 + (x.1 - p.1) * u.1) / (lu * lu);
    let (sa, sb) = (along(a), along(b));
    let (lo, hi) = (sa.min(sb).max(0.0), sa.max(sb).min(1.0));
    (lo <= hi + du).then_some((lo.min(hi), hi.max(lo)))
}

/// The edges that may touch the way at one end: the edge it starts or ends on, `edges[at]`, and,
/// when that end is exactly one of its vertices (`t` exactly 0 or 1, the integer vertex itself),
/// the edge of the same ring that shares the vertex.
fn at_end(edges: &[Seg], at: usize, t: f64) -> [Option<usize>; 2] {
    let e = edges.get(at);
    let shares = |f: &Seg, g: &Seg| f.ring == g.ring && if t == 0.0 { f.b == g.a } else { f.a == g.b };
    let neighbour = e.filter(|_| t == 0.0 || t == 1.0).and_then(|e| edges.iter().position(|f| shares(f, e)));
    [e.map(|_| at), neighbour]
}

/// Whether the way `p → q` from the old point to its candidate meets either body's boundary
/// anywhere but where it starts, on the address's own segment (`olds[src]`, at `t`), and where it
/// ends, on the candidate (`news[dst]`, at `s`): through an edge, through a vertex, or along an
/// edge. Where an end is exactly a vertex, the edge sharing it may touch there too; no other edge
/// may touch the way, however near an end, and the tolerance only widens what counts as a touch.
/// A way too short to tell its direction counts as met.
fn blocked(p: (f64, f64), q: (f64, f64), (olds, src, t): (&[Seg], usize, f64), (news, dst, s): (&[Seg], usize, f64)) -> bool {
    let (dx, dy) = (q.0 - p.0, q.1 - p.1);
    let length = (dx * dx + dy * dy).sqrt();
    if length <= TOUCH {
        return true;
    }
    let ends = TOUCH / length;
    let (start, end) = (at_end(olds, src, t), at_end(news, dst, s));
    olds.iter().enumerate().any(|(i, e)| contact(p, q, e).is_some_and(|(_, hi)| !(start.contains(&Some(i)) && hi <= ends)))
        || news.iter().enumerate().any(|(j, e)| contact(p, q, e).is_some_and(|(lo, _)| !(end.contains(&Some(j)) && lo >= 1.0 - ends)))
}

/// Whether `new` runs along `old`, the same way, over a stretch of it (not only on its line).
fn overlaps(old: &Seg, new: &Seg) -> bool {
    if !along(old, new) {
        return false;
    }
    let (dx, dy) = (i128::from(old.b.x) - i128::from(old.a.x), i128::from(old.b.y) - i128::from(old.a.y));
    let at = |p: GridPoint| (i128::from(p.x) - i128::from(old.a.x)) * dx + (i128::from(p.y) - i128::from(old.a.y)) * dy;
    let (n0, n1) = (at(new.a), at(new.b));
    n0.max(n1).min(dx * dx + dy * dy) > n0.min(n1).max(0)
}

/// What becomes of `addr` after the deep edit `change`, whose stored outline is `after` (see the
/// [module](self) docs).
pub fn map_address(addr: &CoastAddress, change: &EntryChange<'_>, after: &Outline) -> Mapped {
    let shown = |a: &CoastAddress| {
        after.rings().flat_map(|r| r.spans().copied().collect::<Vec<_>>()).any(|s| {
            let [t0, t1] = s.interval.t;
            s.interval.owner == a.owner && s.interval.segment == a.segment && t0.min(t1) <= a.t && a.t <= t0.max(t1)
        })
    };
    let place = |to: CoastAddress, by: Option<By>| match (shown(&to), by) {
        (true, None) => Mapped::Preserved(to),
        (true, Some(by)) => Mapped::Remapped { to, by },
        (false, by) => Mapped::Hidden { at: to, by },
    };
    match *change {
        EntryChange::Deleted(id) if addr.owner == Owner::Entry(id) => Mapped::Deleted,
        EntryChange::Replaced { owner, old, new, reach } if addr.owner == Owner::Entry(owner) => {
            if addr.stamp != body_stamp(old) {
                return Mapped::Unresolved(Unresolved::Stale);
            }
            let (olds, news) = (segments(old), segments(new));
            let Some(seg) = olds.get(addr.segment as usize) else { return Mapped::Unresolved(Unresolved::Stale) };
            let stamp = body_stamp(new);
            let address = |j: usize, t: f64| CoastAddress { owner: addr.owner, segment: u32::try_from(j).unwrap_or(u32::MAX), t, stamp };
            if let Some((j, t)) = by_provenance(seg, addr.t, &news) {
                return place(address(j, t), if old == new { None } else { Some(By::Provenance) });
            }
            match nearest(addr.segment as usize, addr.t, &olds, &news, reach) {
                Ok((j, t, distance)) => place(address(j, t), Some(By::Nearest { distance })),
                Err(why) => Mapped::Unresolved(why),
            }
        }
        _ => place(*addr, None),
    }
}

/// The bounded fallback (see the [module](self) docs): the edge, its parameter and the distance.
fn nearest(src: usize, t: f64, olds: &[Seg], news: &[Seg], reach: i64) -> Result<(usize, f64, f64), Unresolved> {
    let Some(seg) = olds.get(src) else { return Err(Unresolved::Stale) };
    // The rings of the new body the old segment's ring became: every ring holding an edge that runs
    // along an edge of it.
    let mut rings: Vec<usize> = olds.iter().filter(|o| o.ring == seg.ring).flat_map(|o| news.iter().filter(move |n| overlaps(o, n)).map(|n| n.ring)).collect();
    rings.sort_unstable();
    rings.dedup();
    if rings.is_empty() {
        let mut of_kind: Vec<usize> = news.iter().filter(|n| n.outer == seg.outer).map(|n| n.ring).collect();
        of_kind.dedup();
        if of_kind.len() == 1 {
            rings = of_kind;
        }
    }
    let p = at(seg, t);
    let (ox, oy) = dir(seg);
    let old_len = (ox * ox + oy * oy).sqrt();
    let mut found: Vec<(f64, usize, f64)> = Vec::new();
    for (j, n) in news.iter().enumerate() {
        if !rings.contains(&n.ring) {
            continue;
        }
        let (nx, ny) = dir(n);
        let new_len = (nx * nx + ny * ny).sqrt();
        if ox * nx + oy * ny < 0.5 * old_len * new_len {
            continue;
        }
        let (s, d) = project(n, p);
        if d > reach as f64 {
            continue;
        }
        if !blocked(p, at(n, s), (olds, src, t), (news, j, s)) {
            found.push((d, j, s));
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.total_cmp(&b.2)));
    let Some(&(d, j, s)) = found.first() else { return Err(Unresolved::NoCandidate) };
    let ring = news.get(j).map(|n| n.ring);
    if found.iter().any(|&(e, k, _)| e - d <= 2.0 && news.get(k).map(|n| n.ring) != ring) {
        return Err(Unresolved::Ambiguous);
    }
    Ok((j, s, d))
}
