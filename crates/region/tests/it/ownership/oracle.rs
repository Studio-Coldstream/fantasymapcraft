//! The source-segment oracle of CONCEPT B.4, step 2 (hypothesis H4): for a point, or a point of an
//! output edge, which stack entry and which of its source segments owns it, decided on the
//! **unsnapped** source bodies with exact integer predicates. Test code only.
//!
//! - **Point owner** (B.4): `top(p)`, the topmost entry whose body covers `p`, or 0; `p` is land
//!   when `top(p) > 0` and that entry adds. A point on any source edge has no answer.
//! - **Edge owner.** A point `x` of an output edge is matched to the source segments that pass
//!   within the snap tolerance of it. For each, `x` is projected on the segment (a rational point
//!   `q`) and the rule is evaluated on either side of the segment at `q`: the stack's `top` just
//!   to the left and just to the right, found by casting a ray from `q` along the segment's normal
//!   and counting the body edges it crosses (the half-open rule on the ray's line, no division).
//!   The segment is a true boundary there when the two sides differ in membership, and its entry
//!   claims `x` when it is the higher of the two tops (B.4: `owner = e_max(top⁺, top⁻)`) and the
//!   boundary runs the way the output edge does (land on the same side). A coincident edge of a
//!   higher entry claims instead, which is stack order.
//! - **Events.** Where `q` is a vertex of any source, or lies on a source edge that is not parallel
//!   to the segment (a crossing, a tangency), the sides are not decided there and the answer is
//!   *unsure*; the caller samples elsewhere. Away from events nothing is approximated.
//!
//! Each entry is evaluated **by kind** (HP-13 F3 as D53 revised it): today the only kind is a body
//! that adds or removes; a push entry will add a case to [`Oracle::top_beside`] (map the probe to
//! its rest position and keep walking down), not a rewrite. The stack's base is empty, as today's
//! stacks start from an empty outline.
//!
//! Arithmetic is `i128`, checked: every multiplication panics rather than wrap. The tests keep
//! coordinates under 2²⁰ quanta and sample with small denominators, so the largest products stay
//! near 2⁹⁰.

use std::collections::BTreeSet;

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_brush_model::Mode;
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Ring};

/// One stack entry, by kind.
#[derive(Clone, Debug)]
pub struct Entry {
    pub id: ObjectId,
    pub kind: Kind,
}

/// What an entry does to the outline beneath it.
#[derive(Clone, Debug)]
pub enum Kind {
    /// A ribbon's dry body or a polygon fill: added to or taken from the land.
    Body { body: MultiPolygon, mode: Mode },
}

impl Entry {
    pub fn body(id: ObjectId, body: MultiPolygon, mode: Mode) -> Self {
        Self { id, kind: Kind::Body { body, mode } }
    }

    /// The source segments, numbered as `brush-model` numbers a span's `segment`: the body's rings
    /// in order, edge `i` of a ring from vertex `i` to the next, counted on across rings.
    fn segments(&self) -> Vec<(GridPoint, GridPoint)> {
        match &self.kind {
            Kind::Body { body, .. } => body.rings().flat_map(Ring::edges).collect(),
        }
    }
}

fn mul(a: i128, b: i128) -> i128 {
    a.checked_mul(b).expect("oracle arithmetic stays within i128")
}

fn add(a: i128, b: i128) -> i128 {
    a.checked_add(b).expect("oracle arithmetic stays within i128")
}

fn sub(a: i128, b: i128) -> i128 {
    a.checked_sub(b).expect("oracle arithmetic stays within i128")
}

fn gcd(mut a: i128, mut b: i128) -> i128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.abs()
}

/// A rational point `(x ÷ d, y ÷ d)`, `d > 0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rat {
    x: i128,
    y: i128,
    d: i128,
}

impl Rat {
    pub fn grid(p: GridPoint) -> Self {
        Self { x: p.x.into(), y: p.y.into(), d: 1 }
    }

    /// `a + (j ÷ m) · (b − a)`.
    pub fn along(a: GridPoint, b: GridPoint, j: i128, m: i128) -> Self {
        let (ax, ay, bx, by) = (i128::from(a.x), i128::from(a.y), i128::from(b.x), i128::from(b.y));
        Self { x: add(mul(ax, m), mul(j, sub(bx, ax))), y: add(mul(ay, m), mul(j, sub(by, ay))), d: m }.reduced()
    }

    fn reduced(self) -> Self {
        let g = gcd(gcd(self.x, self.y), self.d).max(1);
        Self { x: self.x / g, y: self.y / g, d: self.d / g }
    }

    /// `(w − self) · d`, as integers.
    fn from(&self, w: GridPoint) -> (i128, i128) {
        (sub(mul(w.x.into(), self.d), self.x), sub(mul(w.y.into(), self.d), self.y))
    }
}

fn delta(u: GridPoint, v: GridPoint) -> (i128, i128) {
    (i128::from(v.x) - i128::from(u.x), i128::from(v.y) - i128::from(u.y))
}

fn cross(a: (i128, i128), b: (i128, i128)) -> i128 {
    sub(mul(a.0, b.1), mul(a.1, b.0))
}

fn dot(a: (i128, i128), b: (i128, i128)) -> i128 {
    add(mul(a.0, b.0), mul(a.1, b.1))
}

/// Where `q` lies against the segment `u → v`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum On {
    Off,
    /// Strictly between the ends.
    Inside,
    /// At an end.
    End,
}

fn on_segment(u: GridPoint, v: GridPoint, q: &Rat) -> On {
    let e = delta(u, v);
    let w = q.from(u);
    // `w` is `(u − q) · d`; `q` is on the line when it is parallel to the edge.
    if cross(e, w) != 0 {
        return On::Off;
    }
    let t = -dot(e, w);
    let end = mul(dot(e, e), q.d);
    match (t.cmp(&0), t.cmp(&end)) {
        (std::cmp::Ordering::Less, _) | (_, std::cmp::Ordering::Greater) => On::Off,
        (std::cmp::Ordering::Equal, _) | (_, std::cmp::Ordering::Equal) => On::End,
        _ => On::Inside,
    }
}

/// Whether the body covers the point just beside `q` in the direction `n` (`Some(n)`), or `q`
/// itself (`None`). `None` when that is not decided: `q` is a vertex, or on an edge that does not
/// run across `n` (for a point: on any edge).
///
/// A ray from `q` along `n` (along `+x` for a point); an edge counts when its ends are on
/// different sides of the ray's line (an end on the line counts as the negative side: the
/// half-open rule) and it meets the line strictly ahead of `q`. Edges through `q` that run across
/// `n` meet it at `q` itself, so they are not counted: they are the boundary between the two sides.
fn covers(rings: &MultiPolygon, bounds: Option<GridRect>, q: &Rat, beside: Option<(i128, i128)>) -> Option<bool> {
    let Some(b) = bounds else { return Some(false) };
    let outside = |lo: i64, hi: i64, v: i128| v < mul(lo.into(), q.d) || v > mul(hi.into(), q.d);
    if outside(b.min().x, b.max().x, q.x) || outside(b.min().y, b.max().y, q.y) {
        return Some(false);
    }
    let n = beside.unwrap_or((1, 0));
    let mut inside = false;
    for (u, v) in rings.rings().flat_map(Ring::edges) {
        match on_segment(u, v, q) {
            On::End => return None,
            On::Inside if beside.is_none() || dot(n, delta(u, v)) != 0 => return None,
            On::Inside => continue,
            On::Off => {}
        }
        let (su, sv) = (cross(n, q.from(u)) > 0, cross(n, q.from(v)) > 0);
        if su == sv {
            continue;
        }
        // The line of the edge meets the ray at `q + λ · n`, `λ = ((u − q) × e) ÷ (n × e)`.
        let e = delta(u, v);
        if (cross(q.from(u), e) > 0) == (cross(n, e) > 0) {
            inside = !inside;
        }
    }
    Some(inside)
}

/// A source segment near a piece of output: entry index, segment number, ends.
#[derive(Clone, Copy, Debug)]
pub struct Source {
    pub entry: usize,
    pub segment: u32,
    pub a: GridPoint,
    pub b: GridPoint,
}

/// What the oracle says about one point of an output edge.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Claims {
    /// `(entry index, segment)` of every source segment that owns the boundary there.
    pub owners: BTreeSet<(usize, u32)>,
    /// A source within the tolerance meets an event there: the answer may be incomplete.
    pub unsure: bool,
}

struct Prepared {
    entry: Entry,
    bounds: Option<GridRect>,
    segments: Vec<(GridPoint, GridPoint)>,
}

/// The oracle over one stack, bottom entry first.
pub struct Oracle {
    entries: Vec<Prepared>,
}

impl Oracle {
    pub fn new(entries: &[Entry]) -> Self {
        let entries = entries
            .iter()
            .map(|e| {
                let bounds = match &e.kind {
                    Kind::Body { body, .. } => body.bounds(),
                };
                Prepared { entry: e.clone(), bounds, segments: e.segments() }
            })
            .collect();
        Self { entries }
    }

    /// The index of the entry with this id.
    pub fn index_of(&self, id: ObjectId) -> Option<usize> {
        self.entries.iter().position(|p| p.entry.id == id)
    }

    /// Whether `top` (from 1; 0 for none) is land.
    pub fn member(&self, top: usize) -> bool {
        top.checked_sub(1).and_then(|i| self.entries.get(i)).is_some_and(|p| match &p.entry.kind {
            Kind::Body { mode, .. } => *mode == Mode::Add,
        })
    }

    /// B.4's `top` just beside `q` in direction `n`, or at `q` itself (`None`), walking the stack
    /// down from the top by kind; `None` when an event at `q` leaves it undecided.
    pub fn top_beside(&self, q: &Rat, n: Option<(i128, i128)>) -> Option<usize> {
        for (i, p) in self.entries.iter().enumerate().rev() {
            match &p.entry.kind {
                Kind::Body { body, .. } => {
                    if covers(body, p.bounds, q, n)? {
                        return Some(i + 1);
                    }
                }
            }
        }
        Some(0)
    }

    /// The point owner at a grid point (from 1; 0 for none), `None` on a source edge.
    pub fn point_owner(&self, p: GridPoint) -> Option<usize> {
        self.top_beside(&Rat::grid(p), None)
    }

    /// Every source segment whose bounds, grown by `tol`, meet `rect`.
    pub fn sources_near(&self, rect: GridRect, tol: i64) -> Vec<Source> {
        let grown = GridRect::new(GridPoint::new(rect.min().x - tol, rect.min().y - tol), GridPoint::new(rect.max().x + tol, rect.max().y + tol));
        let mut out = Vec::new();
        for (entry, p) in self.entries.iter().enumerate() {
            if !p.bounds.is_some_and(|b| b.intersects(&grown)) {
                continue;
            }
            for (k, &(a, b)) in p.segments.iter().enumerate() {
                if GridRect::new(a, b).intersects(&grown) {
                    out.push(Source { entry, segment: u32::try_from(k).expect("few segments"), a, b });
                }
            }
        }
        out
    }

    /// Segment `k` of entry `entry`.
    pub fn segment(&self, entry: usize, k: u32) -> Option<(GridPoint, GridPoint)> {
        self.entries.get(entry)?.segments.get(k as usize).copied()
    }

    /// The bounds of every body.
    pub fn bounds(&self) -> Option<GridRect> {
        self.entries.iter().filter_map(|p| p.bounds).reduce(GridRect::union)
    }

    /// Whether `x` is farther than `tol` quanta from every source edge.
    pub fn clear_of_sources(&self, x: GridPoint, tol: i64) -> bool {
        let q = Rat::grid(x);
        self.sources_near(GridRect::new(x, x), tol).iter().all(|s| !Self::within(s, &q, tol))
    }

    /// Whether every source edge within `tol` quanta of `x` lies on one line: then nothing but
    /// that line separates two points beside it.
    pub fn one_line_near(&self, x: GridPoint, tol: i64) -> bool {
        let q = Rat::grid(x);
        let near: Vec<Source> = self.sources_near(GridRect::new(x, x), tol).into_iter().filter(|s| Self::within(s, &q, tol)).collect();
        near.first().is_some_and(|f| {
            let e = delta(f.a, f.b);
            near.iter().all(|s| cross(e, delta(f.a, s.a)) == 0 && cross(e, delta(f.a, s.b)) == 0)
        })
    }

    /// Whether `x` is within `tol` quanta of the segment, exactly.
    fn within(s: &Source, x: &Rat, tol: i64) -> bool {
        let e = delta(s.a, s.b);
        let tol2 = mul(mul(tol.into(), tol.into()), mul(x.d, x.d));
        let len2 = dot(e, e);
        let (wa, wb) = (x.from(s.a), x.from(s.b));
        // `wa` is `(a − x) · d`; `t ≤ 0` when `(x − a) · e ≤ 0`.
        let t = -dot(e, wa);
        if t <= 0 {
            dot(wa, wa) <= tol2
        } else if t >= mul(len2, x.d) {
            dot(wb, wb) <= tol2
        } else {
            let c = cross(e, wa);
            mul(c, c) <= mul(tol2, len2)
        }
    }

    /// Who owns the output edge running in direction `dir` at its point `x`, among `sources`
    /// within `tol` quanta of `x`.
    pub fn claims(&self, sources: &[Source], x: &Rat, dir: (i128, i128), tol: i64) -> Claims {
        let mut claims = Claims::default();
        for s in sources {
            if !Self::within(s, x, tol) {
                continue;
            }
            let e = delta(s.a, s.b);
            let len2 = dot(e, e);
            let t = -dot(e, x.from(s.a));
            let end = mul(len2, x.d);
            if t < 0 || t > end {
                // `x` is beyond the segment's ends: it is near a vertex, not on this segment.
                continue;
            }
            if t == 0 || t == end {
                claims.unsure = true;
                continue;
            }
            // `q = a + (t ÷ (|e|² d)) · e`.
            let q = Rat { x: add(mul(i128::from(s.a.x), end), mul(t, e.0)), y: add(mul(i128::from(s.a.y), end), mul(t, e.1)), d: end }.reduced();
            let left = (-e.1, e.0);
            let right = (e.1, -e.0);
            let (Some(tl), Some(tr)) = (self.top_beside(&q, Some(left)), self.top_beside(&q, Some(right))) else {
                claims.unsure = true;
                continue;
            };
            let (ml, mr) = (self.member(tl), self.member(tr));
            if ml == mr || tl.max(tr) != s.entry + 1 {
                // Not the boundary here, or a higher entry's coincident edge is.
                continue;
            }
            // Canonical rings keep land on one side; the segment's own body is on that side of
            // it, so the output runs along the segment when land is on the body's side.
            let Some(Kind::Body { body, .. }) = self.entries.get(s.entry).map(|p| &p.entry.kind) else { continue };
            let Some(body_left) = covers(body, self.entries.get(s.entry).and_then(|p| p.bounds), &q, Some(left)) else {
                claims.unsure = true;
                continue;
            };
            let along = if body_left == ml { 1 } else { -1 };
            if dot(dir, e).signum() * along > 0 {
                claims.owners.insert((s.entry, s.segment));
            }
        }
        claims
    }
}
