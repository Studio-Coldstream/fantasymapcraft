//! Ownership (plan P1b E1, hypothesis H4): every output edge's owner against the exact
//! source-segment oracle of CONCEPT B.4 ([`oracle`]), on H4's corner-case set and on seeded random
//! stacks after appends and deep edits, for today's append-only stack ([`stack_apply`]) and for
//! P1b-O1's cell-restricted boolean ([`restricted_boolean`]).
//!
//! **How a stored outline is compared.** Each span is a piece of an output edge, from its start to
//! the next span's (or the edge's end). The oracle is asked at fifteen rational points along the
//! piece, with the snap tolerance widened from 2 to 4 and 8 quanta only where nothing claims a
//! point (as the stack does). A point where a source meets an event (a crossing, a tangency, a
//! vertex) is unsure: a claim made there still stands (each claim is decided exactly), but a
//! missing one proves nothing. Where the oracle is sure, the span's owner and segment must be
//! among its claims, except within two quanta plus half a lattice step of the piece's ends: a
//! change of owner is stored at a grid point of the output edge, so a crossing between two
//! lattice points is stored at the nearer one. A piece whose owner the oracle claims nowhere on
//! it, where it is sure somewhere, is wrong whole, and so is a piece the oracle judges nowhere
//! (no sure point and no claim of its owner): there are no unjudged pieces. The span's interval
//! must also put its ends on the named segment within the widest snap tolerance (a sanity check
//! of `t`, which is `f64`).
//!
//! **Every prefix** is checked: the outline after each append against the oracle of the entries
//! so far, so a later entry cannot cover a wrong owner, and every intermediate stack (repeated
//! bodies among them) is a configuration of its own.
//!
//! **Point sampling** is only a cross-check (B.4 step 3), at points farther than two quanta from
//! every source edge: membership against the stored region on a grid, and the edge owner as the
//! higher of the two point owners four quanta either side of each long piece's middle, where every
//! source edge near that middle lies on one line (a near-coincident source between the two points
//! would put a third owner between them).
//!
//! **The restricted candidate.** P1b-O1's [`restricted_boolean`] keeps a cell index of the same
//! outline beside the stack. After every append the region it holds must equal the stack's stored
//! region bit for bit, rings and polygons: `geom` pairs the edges where the boundary touches itself
//! by one local rule on both paths (P1b-O1b, which also closed issue #117, a touching vertex the
//! two paths once kept differently). Or it refuses, where a kept piece of a cut edge, turned off the
//! edge's line by the cut's rounding, swept past a vertex outside its cells (#243: the whole-ring
//! boolean changes the boundary there, and the stack in the cells goes through the whole outline);
//! only at the corner case that does so ([`REACHES`]), where region's own fallback must give the
//! stack's outline. The stack's owners are a function of each directed edge alone
//! (`stack_apply` resolves an edge from its two ends and the sources, never from its ring), so the
//! candidate's equal edges carry the owners checked here.
//!
//! **Deep edits** are what today's stack supports: the stack rebuilt with the edited entry (E6's
//! definition), an entry below the top deleted or reshaped (a land stroke also restyled to another
//! width), ids kept, then a further append.

pub(crate) mod oracle;

use fantasymapcraft_base::{Limits, Mu, ObjectId};
use fantasymapcraft_brush::{BodyBudget, ribbon_body};
use fantasymapcraft_brush_model::{Device, Mode, Outline, Owner, OwnerSpan};
use fantasymapcraft_geom::{
    BoolOp, BooleanBudget, CellIndex, CellSize, GeomError, GridPoint, GridRect, MultiPolygon, RestrictedRefusal, Ring, boolean, restricted_boolean,
};
use fantasymapcraft_region::{Checkpoints, DeepEdit, Flow, RegionBudget, StackOp, StackOps, deep_edit, region_cells, stack_apply, stack_apply_in};

use self::oracle::{Entry, Kind, Oracle, Rat, Source};
use crate::{Q, inside, knots, land_rough, ribbon};

/// Points asked along each piece: `j / M` for `j` in `1..M`.
const M: i128 = 16;
/// The snap tolerances the oracle tries, narrowest first.
const TOLERANCES: [i64; 3] = [2, 4, 8];

fn id(n: u64) -> ObjectId {
    ObjectId::from_raw(n).unwrap()
}

fn p(x: i64, y: i64) -> GridPoint {
    GridPoint::new(x, y)
}

fn poly(points: &[(i64, i64)]) -> MultiPolygon {
    let ring: Vec<GridPoint> = points.iter().map(|&(x, y)| p(x, y)).collect();
    MultiPolygon::from_loops(&[ring], &Limits::default(), &BooleanBudget::default()).unwrap()
}

/// A rectangle in map units (`Q` quanta).
fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> MultiPolygon {
    poly(&[(x0 * Q, y0 * Q), (x1 * Q, y0 * Q), (x1 * Q, y1 * Q), (x0 * Q, y1 * Q)])
}

/// A polygon in map units.
fn units(points: &[(i64, i64)]) -> MultiPolygon {
    poly(&points.iter().map(|&(x, y)| (x * Q, y * Q)).collect::<Vec<_>>())
}

/// `outer` with `inner` taken out: a body with a hole.
fn frame(outer: MultiPolygon, inner: MultiPolygon) -> MultiPolygon {
    boolean(&outer, &inner, BoolOp::Difference, &Limits::default(), &BooleanBudget::default()).unwrap()
}

/// The body of a Land-rough stroke through `points` (map units) at a pen pressure.
fn stroke(points: &[(i64, i64)], pressure: u16) -> MultiPolygon {
    let recipe = land_rough();
    let points: Vec<(i64, i64)> = points.iter().map(|&(x, y)| (x * Q, y * Q)).collect();
    ribbon_body(&ribbon(knots(&points, |_| pressure), 1.0, Device::Pen), &recipe, Mu(0.0), None, &Limits::default(), &BodyBudget::of(&recipe.budget)).unwrap()
}

/// What the checks found, over every outline given them.
#[derive(Default)]
struct Report {
    pieces: usize,
    /// Pieces with at least one point the oracle judged.
    judged: usize,
    /// Of those, pieces judged only by a claim of their owner at an unsure point.
    judged_by_claim: usize,
    sure: usize,
    unsure: usize,
    points: usize,
    sides: usize,
    /// Outlines checked: one per append.
    prefixes: usize,
    restricted: usize,
    /// Of those, the appends the restricted boolean refused because a kept piece of a cut edge
    /// swept past a vertex outside its cells (#243).
    reached: usize,
    /// Sure points near a piece's end whose claims did not name the piece's owner.
    excused: usize,
    mismatches: Vec<String>,
}

impl Report {
    fn counts(&self) -> String {
        format!(
            "{} outlines, {} pieces, {} judged ({} only by a claim at an unsure point), {} points sure ({} near an end and naming another) and {} unsure, {} membership points, {} side pairs, {} restricted appends ({} refused: a kept piece reached past its cells)",
            self.prefixes,
            self.pieces,
            self.judged,
            self.judged_by_claim,
            self.sure,
            self.excused,
            self.unsure,
            self.points,
            self.sides,
            self.restricted,
            self.reached
        )
    }

    fn assert_clean(&self, what: &str) {
        let shown: Vec<&String> = self.mismatches.iter().take(20).collect();
        assert!(self.mismatches.is_empty(), "{what}: {} mismatches with the oracle, first {shown:#?}", self.mismatches.len());
    }
}

fn delta(a: GridPoint, b: GridPoint) -> (i128, i128) {
    (i128::from(b.x) - i128::from(a.x), i128::from(b.y) - i128::from(a.y))
}

fn gcd(mut a: i128, mut b: i128) -> i128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.abs()
}

/// Each ring edge with its spans, in ring order (`brush-model`: the first starts at the edge's
/// first vertex, the others strictly inside it).
fn edges_with_spans<'a>(ring: &Ring, spans: &'a [OwnerSpan]) -> Vec<(GridPoint, GridPoint, &'a [OwnerSpan])> {
    let mut out = Vec::new();
    let mut at = 0;
    for (a, b) in ring.edges() {
        let mut end = at + 1;
        while spans.get(end).is_some_and(|s| {
            let (e, w) = (delta(a, b), delta(a, s.from));
            s.from != b && e.0 * w.1 - e.1 * w.0 == 0 && e.0 * w.0 + e.1 * w.1 > 0 && e.0 * (e.0 - w.0) + e.1 * (e.1 - w.1) > 0
        }) {
            end += 1;
        }
        out.push((a, b, spans.get(at..end).unwrap_or(&[])));
        at = end;
    }
    out
}

/// Checks one stored outline against the oracle of its stack.
fn check(name: &str, oracle: &Oracle, outline: &Outline, report: &mut Report) {
    report.prefixes += 1;
    let (region, all) = (outline.to_region(), outline.to_spans());
    for (ring, spans) in region.rings().zip(&all) {
        for (a, b, spans) in edges_with_spans(ring, spans) {
            check_pieces(name, oracle, (a, b), spans, report);
        }
    }
    cross_check_points(name, oracle, outline, report);
}

/// Checks the spans of one output edge, each up to the next (the last to the edge's end).
fn check_pieces(name: &str, oracle: &Oracle, (a, b): (GridPoint, GridPoint), spans: &[OwnerSpan], report: &mut Report) {
    for (i, span) in spans.iter().enumerate() {
        let end = spans.get(i + 1).map_or(b, |s| s.from);
        check_piece(name, oracle, (a, b), span, end, report);
    }
}

fn check_piece(name: &str, oracle: &Oracle, edge: (GridPoint, GridPoint), span: &OwnerSpan, end: GridPoint, report: &mut Report) {
    report.pieces += 1;
    let (p0, p1) = (span.from, end);
    let interval = span.interval;
    let here = format!("{name}: the piece {p0:?} to {p1:?} owned by {:?} segment {}", interval.owner, interval.segment);
    let Owner::Entry(owner_id) = interval.owner else {
        report.mismatches.push(format!("{here}: a base run, and these stacks have no base"));
        return;
    };
    let Some(owner) = oracle.index_of(owner_id) else {
        report.mismatches.push(format!("{here}: no such entry"));
        return;
    };
    let stored = (owner, interval.segment);

    // The interval's ends lie on the named segment (t is `f64` in the stored form).
    match oracle.segment(owner, interval.segment) {
        None => report.mismatches.push(format!("{here}: the owner has no such segment")),
        Some((s0, s1)) => {
            for (q, t) in [(p0, interval.t[0]), (p1, interval.t[1])] {
                let (x, y) = (s0.x as f64 + t * (s1.x - s0.x) as f64, s0.y as f64 + t * (s1.y - s0.y) as f64);
                let (dx, dy) = (x - q.x as f64, y - q.y as f64);
                if dx * dx + dy * dy > 81.0 {
                    report.mismatches.push(format!("{here}: t = {t} is not at {q:?}"));
                }
            }
        }
    }

    // The slack at each end: two quanta and half a lattice step of the output edge.
    let e = delta(edge.0, edge.1);
    let (g, len2) = (gcd(e.0, e.1).max(1), e.0 * e.0 + e.1 * e.1);
    let d = delta(p0, p1);
    let steps = gcd(d.0, d.1);
    let beyond = |j: i128| {
        let k = 2 * j * steps - M;
        k > 0 && len2 * k * k > 16 * M * M * g * g
    };
    let sources: Vec<Source> = oracle.sources_near(GridRect::new(p0, p1), TOLERANCES[2]);
    let (mut seen, mut sure_somewhere, mut first) = (false, false, None::<String>);
    for j in 1..M {
        let x = Rat::along(p0, p1, j, M);
        let claims = TOLERANCES.iter().map(|&tol| oracle.claims(&sources, &x, d, tol)).find(|c| c.unsure || !c.owners.is_empty()).unwrap_or_default();
        if claims.unsure {
            report.unsure += 1;
        } else {
            report.sure += 1;
            sure_somewhere = true;
        }
        seen |= claims.owners.contains(&stored);
        if claims.unsure || claims.owners.contains(&stored) || first.is_some() {
            continue;
        }
        if !(beyond(j) && beyond(M - j)) {
            report.excused += 1;
            continue;
        }
        first = Some(if claims.owners.is_empty() {
            format!("{here}: no source boundary at {j}/{M}")
        } else if claims.owners.iter().any(|c| c.0 == owner) {
            format!("{here}: the oracle names segments {:?} at {j}/{M}", claims.owners)
        } else {
            format!("{here}: the oracle names {:?} at {j}/{M}", claims.owners)
        });
    }
    if first.is_none() && sure_somewhere && !seen {
        first = Some(format!("{here}: the oracle never names it on the piece"));
    }
    // A claim stands even where the answer may be incomplete: it was decided exactly, and only a
    // missing claim needs a sure point. A piece with neither is not judged, and is refused.
    if sure_somewhere || seen {
        report.judged += 1;
        report.judged_by_claim += usize::from(!sure_somewhere);
    } else {
        first = Some(format!("{here}: the oracle judges no point of it (every point unsure, its owner never claimed)"));
    }
    report.mismatches.extend(first);
}

/// B.4 step 3, a cross-check only: membership on a grid and the owner beside each long piece, at
/// points farther than two quanta from every source edge.
fn cross_check_points(name: &str, oracle: &Oracle, outline: &Outline, report: &mut Report) {
    let Some(bounds) = oracle.bounds() else { return };
    let (region, all) = (outline.to_region(), outline.to_spans());
    let (lo, hi) = (bounds.min(), bounds.max());
    let (w, h) = ((hi.x - lo.x).max(1), (hi.y - lo.y).max(1));
    for i in 0..=40 {
        for j in 0..=40 {
            let x = p(lo.x - 8 + (w + 16) * i / 40 + 7, lo.y - 8 + (h + 16) * j / 40 + 3);
            if !oracle.clear_of_sources(x, 2) {
                continue;
            }
            let Some(top) = oracle.point_owner(x) else { continue };
            report.points += 1;
            if oracle.member(top) != inside(&region, x) {
                report.mismatches.push(format!("{name}: membership at {x:?}: entry {top} is the top"));
            }
        }
    }
    for ring in &all {
        for (s, n) in ring.iter().zip(ring.iter().cycle().skip(1)) {
            let (a, b) = (s.from, n.from);
            let (ex, ey) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
            let len = (ex * ex + ey * ey).sqrt();
            if len <= 12.0 {
                continue;
            }
            let side = |s: f64| p(((a.x + b.x) as f64 / 2.0 - s * ey / len).round() as i64, ((a.y + b.y) as f64 / 2.0 + s * ex / len).round() as i64);
            let (l, r) = (side(4.0), side(-4.0));
            if !oracle.one_line_near(side(0.0), 6)
                || !oracle.clear_of_sources(l, 2)
                || !oracle.clear_of_sources(r, 2)
                || inside(&region, l) == inside(&region, r)
            {
                continue;
            }
            let (Some(tl), Some(tr)) = (oracle.point_owner(l), oracle.point_owner(r)) else { continue };
            report.sides += 1;
            let Owner::Entry(owner) = s.interval.owner else { continue };
            if oracle.index_of(owner).map(|i| i + 1) != Some(tl.max(tr)) {
                report.mismatches.push(format!("{name}: beside {a:?} to {b:?} the owner is entry {}, the span names {owner:?}", tl.max(tr)));
            }
        }
    }
}

/// The one append at which the restricted boolean may refuse ([`RestrictedRefusal::Reach`]): #243's
/// corner case, its last entry, where a kept piece of a cut edge sweeps past a vertex outside the
/// cells. Anywhere else a refusal is a mismatch.
const REACHES: (&str, usize) = ("a cut edge's kept piece crossing its ring far away", 3);

/// Applies `entries` in order with `stack_apply` and checks the outline after every append against
/// the oracle of the entries so far; beside it the restricted boolean on a cell index of the same
/// outline, whose region must be the stack's, bit for bit. At [`REACHES`] alone it may refuse
/// because a kept piece of a cut edge swept past a vertex outside its cells (#243); there the stack
/// in the cells (region's own cells, larger than these, and its fallback to the whole outline) must
/// give the stack's outline, owners included, and the index, left as it was, is built again from
/// the stack's outline. `tamper` sees each
/// outline first (a test's fault).
fn build(name: &str, entries: &[Entry], report: &mut Report, tamper: &dyn Fn(usize, Outline) -> Outline) -> Outline {
    let limits = Limits::default();
    let mut outline = Outline::empty();
    let size = CellSize::new(14).unwrap();
    let mut index = CellIndex::build(&outline.to_region(), size, &limits).unwrap();
    for (n, e) in entries.iter().enumerate() {
        let Kind::Body { body, mode } = &e.kind;
        let applied = stack_apply(&outline, body, *mode, e.id, &limits, &RegionBudget::default()).unwrap();
        applied.outline.validate(&limits).unwrap();
        let before = std::mem::replace(&mut outline, tamper(n, applied.outline.clone()));
        let oracle = Oracle::new(&entries[..=n]);
        let here = format!("{name}, after entry {n}");
        check(&here, &oracle, &outline, report);
        let op = if *mode == Mode::Add { BoolOp::Union } else { BoolOp::Difference };
        match restricted_boolean(&mut index, body, op, 1, &limits, &BooleanBudget::default()) {
            Ok(_) => match index.region(&limits) {
                Ok(region) if region == outline.to_region() => {}
                Ok(_) => report.mismatches.push(format!("{here}: the restricted boolean holds another region")),
                Err(err) => report.mismatches.push(format!("{here}: the restricted boolean's index gives no region: {err:?}")),
            },
            Err(GeomError::Restricted(RestrictedRefusal::Reach)) if (name, n) == REACHES => {
                report.reached += 1;
                let mut cells = region_cells(&before, &limits).unwrap();
                match stack_apply_in(&mut cells, body, *mode, e.id, &limits, &RegionBudget::default()) {
                    Ok((cell, _)) if cell.outline == applied.outline => {}
                    Ok((_, work)) => report.mismatches.push(format!("{here}: the stack in the cells gave another outline (whole {})", work.whole)),
                    Err(err) => report.mismatches.push(format!("{here}: the stack in the cells refused it: {err:?}")),
                }
                index = CellIndex::build(&outline.to_region(), size, &limits).unwrap();
            }
            Err(err) => report.mismatches.push(format!("{here}: the restricted boolean refused it: {err:?}")),
        }
        report.restricted += 1;
    }
    outline
}

fn run(name: &str, entries: &[Entry], report: &mut Report) {
    build(name, entries, report, &|_, outline| outline);
}

fn stack(bodies: Vec<(MultiPolygon, Mode)>) -> Vec<Entry> {
    bodies.into_iter().enumerate().map(|(i, (body, mode))| Entry::body(id(i as u64 + 1), body, mode)).collect()
}

use Mode::{Add, Remove};

/// H4's corner cases (CONCEPT Appendix C; plan P1b-O2), each a small stack, bottom first.
pub(crate) fn corner_cases() -> Vec<(&'static str, Vec<Entry>)> {
    let square = || rect(0, 0, 100, 100);
    let weave = [(-20, 50), (40, 125), (100, 40), (160, 125), (220, 50)];
    vec![
        ("a shared vertex", stack(vec![(square(), Add), (rect(100, 100, 200, 200), Add), (rect(100, -100, 200, 0), Add)])),
        ("a shared edge", stack(vec![(square(), Add), (rect(100, 0, 200, 100), Add)])),
        ("part of an edge shared from outside", stack(vec![(square(), Add), (rect(100, 50, 200, 150), Add)])),
        ("identical bodies", stack(vec![(square(), Add), (square(), Add)])),
        ("identical bodies added, removed and added", stack(vec![(square(), Add), (square(), Remove), (square(), Add)])),
        ("a collinear overlap", stack(vec![(square(), Add), (rect(50, 0, 150, 60), Add)])),
        ("a collinear overlap from inside", stack(vec![(square(), Add), (rect(20, 0, 80, 50), Add)])),
        ("water flush with an edge", stack(vec![(square(), Add), (rect(0, 20, 50, 80), Remove)])),
        ("water across an edge", stack(vec![(square(), Add), (rect(-20, 20, 50, 80), Remove)])),
        ("a vertex touching an edge from outside", stack(vec![(square(), Add), (units(&[(30, 150), (70, 150), (50, 100)]), Add)])),
        ("a vertex touching an edge from inside", stack(vec![(square(), Add), (units(&[(50, 0), (70, 20), (50, 40), (30, 20)]), Remove)])),
        (
            "two touching vertices",
            stack(vec![(square(), Add), (units(&[(100, 100), (150, 120), (120, 150)]), Add), (units(&[(0, 0), (-40, -10), (-10, -40)]), Remove)]),
        ),
        (
            "crossings off the grid",
            stack(vec![
                (poly(&[(3, 5), (100 * Q + 3, 7 * Q), (93 * Q, 107 * Q + 1), (-7 * Q, 100 * Q)]), Add),
                (poly(&[(40 * Q, -30 * Q + 7), (140 * Q + 1, -13 * Q), (123 * Q, 87 * Q + 5), (23 * Q - 3, 70 * Q)]), Add),
                (poly(&[(10 * Q + 1, 20 * Q), (130 * Q, 41 * Q + 3), (60 * Q + 7, 60 * Q)]), Remove),
            ]),
        ),
        (
            "intersection-to-intersection edges",
            stack(vec![
                (rect(0, 0, 200, 100), Add),
                (rect(50, -50, 70, 150), Add),
                (rect(120, -50, 140, 150), Remove),
                (units(&[(-10, 30), (210, 70), (210, 80), (-10, 40)]), Add),
            ]),
        ),
        (
            "re-entry",
            stack(vec![
                (rect(0, 0, 200, 100), Add),
                (units(&[(10, 80), (30, 130), (50, 80), (70, 130), (90, 80), (110, 130), (130, 80), (150, 130), (150, 160), (10, 160)]), Remove),
                (stroke(&weave, 50_000), Add),
            ]),
        ),
        ("a land stroke weaving through water", stack(vec![(rect(0, 0, 200, 100), Add), (rect(0, 40, 200, 60), Remove), (stroke(&weave, 30_000), Add)])),
        (
            "a stroke ending on another's edge",
            stack(vec![(square(), Add), (stroke(&[(50, 180), (50, 140), (50, 100)], 50_000), Add), (stroke(&[(150, 50), (100, 50)], 50_000), Remove)]),
        ),
        (
            "holes",
            stack(vec![
                (rect(0, 0, 200, 200), Add),
                (rect(50, 50, 150, 150), Remove),
                (rect(80, 80, 120, 120), Add),
                (rect(140, 90, 180, 110), Add),
                (rect(90, -20, 110, 60), Remove),
                (rect(50, 50, 150, 150), Remove),
            ]),
        ),
        (
            "a body with a hole",
            stack(vec![
                (frame(square(), rect(30, 30, 70, 70)), Add),
                (rect(-50, -50, 150, 150), Add),
                (frame(square(), rect(30, 30, 70, 70)), Remove),
                (frame(square(), rect(30, 30, 70, 70)), Add),
                (frame(rect(20, 20, 80, 80), rect(30, 30, 70, 70)), Remove),
            ]),
        ),
        (
            "nested rings",
            stack(vec![
                (rect(0, 0, 300, 300), Add),
                (rect(30, 30, 270, 270), Remove),
                (rect(60, 60, 240, 240), Add),
                (rect(90, 90, 210, 210), Remove),
                (rect(120, 120, 180, 180), Add),
            ]),
        ),
        (
            "near-coincident edges",
            stack(vec![
                (square(), Add),
                (poly(&[(1, 50 * Q), (100 * Q + 1, 50 * Q), (100 * Q + 1, 150 * Q), (1, 150 * Q)]), Add),
                (poly(&[(0, -1), (100 * Q, 1), (100 * Q, -20 * Q), (0, -20 * Q)]), Remove),
                (poly(&[(-30 * Q, 100 * Q - 1), (0, 100 * Q + 1), (0, 130 * Q), (-30 * Q, 130 * Q)]), Add),
            ]),
        ),
        (
            "identical strokes",
            stack(vec![
                (stroke(&[(0, 0), (80, 30), (160, 0)], 50_000), Add),
                (stroke(&[(0, 0), (80, 30), (160, 0)], 50_000), Add),
                (rect(60, -40, 100, 60), Add),
                (stroke(&[(0, 0), (80, 30), (160, 0)], 50_000), Remove),
            ]),
        ),
        (REACHES.0, cut_edge_split_far_away()),
    ]
}

/// Issue #243, from [`a_cut_edge_split_beyond_the_dirty_area_keeps_its_owner`]: after the first two
/// triangles the `Remove` leaves the vertex (100, 50) less than a quantum beside the long edge
/// (150, 150) → (41.7, −66.7) of its own ring, and the last body cuts that edge far below. The
/// kept piece's slope changes by a hair and it now crosses the ring at that vertex, which the
/// whole-ring boolean splits there. At grid offset (0, ½) the vertex lies outside the cells the
/// restricted boolean takes.
fn cut_edge_split_far_away() -> Vec<Entry> {
    stack(vec![
        (units(&[(-150, 50), (0, 100), (50, -100)]), Add),
        (units(&[(0, -150), (0, 0), (150, 150)]), Add),
        (units(&[(-100, 0), (50, 50), (100, 50)]), Remove),
        (poly(&[(30_000, -60_000), (110_000, -60_000), (110_000, -50_000), (30_000, -50_000)]), Add),
    ])
}

/// E1 on H4's corner-case set.
#[test]
fn owners_match_the_oracle_on_the_corner_cases() {
    let mut report = Report::default();
    let cases = corner_cases();
    for (name, entries) in &cases {
        let before = report.judged;
        run(name, entries, &mut report);
        assert!(report.judged > before, "{name}: the oracle judged no piece");
    }
    println!("corner cases: {}", report.counts());
    report.assert_clean("corner cases");
    assert!(report.judged > 200 && report.sure > 3000 && report.points > 10_000 && report.sides > 100, "too little was judged: {}", report.counts());
    assert_eq!(report.reached, 1, "#243's case reaches past its cells: {}", report.counts());
}

/// A shape a random stack draws, kept so that it can be reshaped or restyled.
#[derive(Clone)]
enum Shape {
    Fill(MultiPolygon),
    Stroke(Vec<(i64, i64)>, u16),
}

impl Shape {
    fn body(&self) -> MultiPolygon {
        match self {
            Shape::Fill(body) => body.clone(),
            Shape::Stroke(points, pressure) => stroke(points, *pressure),
        }
    }
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo) as u64) as i64
    }

    /// Fills, triangles, frames and land strokes, half of them on a 50-unit grid so that
    /// boundaries and vertices coincide.
    fn shape(&mut self) -> Shape {
        let snap = self.next().is_multiple_of(2);
        let point = |rng: &mut Rng| {
            let (x, y) = (rng.range(-200, 200), rng.range(-200, 200));
            if snap { (x / 50 * 50, y / 50 * 50) } else { (x, y) }
        };
        match self.next() % 7 {
            0 | 1 => {
                let (x, y) = point(self);
                let (w, h) = (50 * self.range(1, 4), 50 * self.range(1, 4));
                Shape::Fill(rect(x, y, x + w, y + h))
            }
            2 | 3 => {
                let (a, b, c) = (point(self), point(self), point(self));
                if (b.0 - a.0) * (c.1 - a.1) == (b.1 - a.1) * (c.0 - a.0) {
                    Shape::Fill(rect(a.0, a.1, a.0 + 50, a.1 + 50))
                } else {
                    Shape::Fill(units(&[a, b, c]))
                }
            }
            4 => {
                let (x, y) = point(self);
                Shape::Fill(frame(rect(x, y, x + 150, y + 150), rect(x + 50, y + 50, x + 100, y + 100)))
            }
            _ => Shape::Stroke(vec![point(self), point(self), point(self)], [30_000, 50_000, 65_000][(self.next() % 3) as usize]),
        }
    }
}

/// The stack's operations, as a deep edit takes them.
fn ops(entries: &[Entry]) -> Vec<StackOp<'_>> {
    entries
        .iter()
        .map(|e| {
            let Kind::Body { body, mode } = &e.kind;
            StackOp::Body { body, mode: *mode, owner: e.id, budget: RegionBudget::default() }
        })
        .collect()
}

/// The fold of `entries` and the checkpoints its appends leave.
fn folded(entries: &[Entry]) -> (Outline, Checkpoints) {
    let limits = Limits::default();
    let mut outline = Outline::empty();
    let mut checkpoints = Checkpoints::new(&outline);
    for op in ops(entries) {
        let StackOp::Body { body, mode, owner, budget } = op;
        outline = stack_apply(&outline, body, mode, owner, &limits, &budget).unwrap().outline;
        checkpoints.appended(&op, &outline);
    }
    (outline, checkpoints)
}

/// One deep edit of `before` (the stack `entries`): `edit` at `k`, giving the stack `edited`. Its
/// outline must be the one [`build`] folds afresh (every prefix checked against the oracle, and,
/// with `restricted`, the restricted boolean against the stack: not where #243 stands), and is
/// checked against the oracle of the edited stack itself.
fn deep_edited(name: &str, entries: &[Entry], k: usize, edit: DeepEdit<'_>, edited: &[Entry], restricted: bool, report: &mut Report) {
    let (before, mut checkpoints) = folded(entries);
    let done =
        deep_edit(StackOps { base: &Outline::empty(), ops: &ops(entries) }, k, edit, &before, &mut checkpoints, &Limits::default(), &mut |_| Flow::Continue);
    let done = done.unwrap_or_else(|e| panic!("{name}: the deep edit was refused: {e:?}"));
    let fresh = if restricted {
        build(name, edited, report, &|_, outline| outline)
    } else {
        for n in 0..edited.len() {
            check(&format!("{name}, after entry {n}"), &Oracle::new(&edited[..=n]), &folded(&edited[..=n]).0, report);
        }
        folded(edited).0
    };
    if done.outline != fresh {
        report.mismatches.push(format!("{name}: the deep edit is not the stack folded afresh"));
    }
    check(&format!("{name}, the deep edit"), &Oracle::new(edited), &done.outline, report);
}

/// E1 on seeded random stacks: after the appends, and after each deep edit (an entry below the top
/// deleted, reshaped or restyled, ids kept) through [`deep_edit`], and the append that follows it.
/// With them, the stack that a replay refused before #245 (four polygons and a small square, the
/// square deleted).
#[test]
fn owners_match_the_oracle_on_random_stacks_and_deep_edits() {
    let mut report = Report::default();
    let refused_before = stack(vec![
        (units(&[(-150, 50), (0, 100), (50, -100)]), Add),
        (units(&[(0, -150), (0, 0), (150, 150)]), Add),
        (rect(-300, -300, -290, -290), Add),
        (units(&[(-100, 0), (50, 50), (100, 50)]), Remove),
        (poly(&[(30_000, -60_000), (110_000, -60_000), (110_000, -50_000), (30_000, -50_000)]), Add),
    ]);
    let mut without = refused_before.clone();
    without.remove(2);
    // Not against the restricted boolean: this stack is #243's case.
    deep_edited("the stack a replay refused before #245", &refused_before, 2, DeepEdit::Delete, &without, false, &mut report);
    let mut next_id = 0u64;
    let mut deep = 0;
    for seed in 0..16 {
        let mut rng = Rng(seed);
        let mut shapes: Vec<(ObjectId, Shape, Mode)> = Vec::new();
        let mut append = |rng: &mut Rng, shapes: &mut Vec<(ObjectId, Shape, Mode)>| {
            next_id += 1;
            let mode = if rng.next().is_multiple_of(3) { Remove } else { Add };
            shapes.push((id(next_id), rng.shape(), mode));
        };
        for _ in 0..10 {
            append(&mut rng, &mut shapes);
        }
        let entries = |shapes: &[(ObjectId, Shape, Mode)]| shapes.iter().map(|(id, shape, mode)| Entry::body(*id, shape.body(), *mode)).collect::<Vec<_>>();
        run(&format!("seed {seed}"), &entries(&shapes), &mut report);
        for edit in 0..3 {
            let k = rng.range(0, shapes.len() as i64 - 1) as usize;
            let before = entries(&shapes);
            let what = match (edit, &shapes[k].1) {
                (0, _) => {
                    shapes.remove(k);
                    "deleted"
                }
                (1, Shape::Stroke(points, pressure)) => {
                    let (points, pressure) = (points.clone(), if *pressure == 65_000 { 30_000 } else { 65_000 });
                    shapes[k].1 = Shape::Stroke(points, pressure);
                    "restyled"
                }
                _ => {
                    shapes[k].1 = rng.shape();
                    "reshaped"
                }
            };
            let edited = entries(&shapes);
            let name = format!("seed {seed}, entry {k} {what}");
            let body = shapes.get(k).map(|(_, shape, _)| shape.body());
            let edit = match (what, &body) {
                ("deleted", _) | (_, None) => DeepEdit::Delete,
                (_, Some(body)) => DeepEdit::Replace(StackOp::Body { body, mode: shapes[k].2, owner: shapes[k].0, budget: RegionBudget::default() }),
            };
            deep_edited(&name, &before, k, edit, &edited, true, &mut report);
            deep += 1;
            append(&mut rng, &mut shapes);
            run(&format!("{name}, then an append"), &entries(&shapes), &mut report);
        }
    }
    println!("random stacks: {}, {deep} deep edits", report.counts());
    report.assert_clean("random stacks");
    assert!(
        report.judged > 1000 && report.sure > 20_000 && report.points > 20_000 && report.sides > 300 && report.restricted > 500,
        "too little was judged: {}",
        report.counts()
    );
}

/// The oracle is not blind: a span given another entry, or another segment of its own, is found.
#[test]
fn the_oracle_finds_a_wrong_owner_or_segment() {
    for (name, entries) in corner_cases() {
        let mut report = Report::default();
        let outline = build(name, &entries, &mut report, &|_, outline| outline);
        if outline.owners().collect::<std::collections::BTreeSet<_>>().len() < 2 {
            continue;
        }
        let oracle = Oracle::new(&entries);
        let wrong = |change: &dyn Fn(&mut OwnerSpan)| {
            let mut spans = outline.to_spans();
            spans.iter_mut().flatten().for_each(change);
            let wrong = Outline::new(outline.to_region(), spans).unwrap();
            let mut report = Report::default();
            check(name, &oracle, &wrong, &mut report);
            !report.mismatches.is_empty()
        };
        let top = Owner::Entry(entries.last().unwrap().id);
        let bottom = Owner::Entry(entries[0].id);
        assert!(wrong(&|s| s.interval.owner = if s.interval.owner == top { bottom } else { top }), "{name}: swapped owners went unseen");
        assert!(wrong(&|s| s.interval.segment ^= 1), "{name}: other segments went unseen");
    }
}

/// A wrong owner after one append is found even when a later entry covers that boundary whole:
/// every prefix is checked, not only the finished stack.
#[test]
fn a_wrong_owner_a_later_entry_covers_is_found() {
    let entries = stack(vec![(rect(0, 0, 100, 100), Add), (rect(50, 0, 150, 100), Add), (rect(-50, -50, 250, 250), Add)]);
    let (first, second) = (Owner::Entry(entries[0].id), Owner::Entry(entries[1].id));
    let swap = |n: usize, outline: Outline| {
        if n != 1 {
            return outline;
        }
        let mut spans = outline.to_spans();
        spans.iter_mut().flatten().for_each(|s| s.interval.owner = if s.interval.owner == first { second } else { first });
        Outline::new(outline.to_region(), spans).unwrap()
    };
    let mut report = Report::default();
    let outline = build("covered", &entries, &mut report, &swap);
    let mut last = Report::default();
    check("covered", &Oracle::new(&entries), &outline, &mut last);
    assert!(last.mismatches.is_empty(), "the last entry should cover the fault: {:#?}", last.mismatches);
    assert!(report.mismatches.iter().any(|m| m.starts_with("covered, after entry 1:")), "the covered fault went unseen: {:#?}", report.mismatches);
}

/// A piece where every asked point is unsure and its owner is never claimed is refused, not let
/// through unjudged: here a one-quantum piece beside a near-coincident edge, given that edge's
/// entry and segment.
#[test]
fn a_piece_the_oracle_cannot_judge_is_refused() {
    let (name, entries) = corner_cases().into_iter().find(|(name, _)| *name == "near-coincident edges").unwrap();
    let mut report = Report::default();
    let outline = build(name, &entries, &mut report, &|_, outline| outline);
    report.assert_clean(name);
    // Entry 2's edge at x = 1, one quantum beside the piece from (0, 100 Q) to (1, 100 Q): every
    // point of the piece projects onto it at (1, 100 Q), on entry 1's edge, so it is unsure there.
    let oracle = Oracle::new(&entries);
    let segment = (0..).map_while(|k| oracle.segment(1, k).map(|s| (k, s))).find(|(_, (a, b))| a.x == 1 && b.x == 1).unwrap();
    let (k, (s0, s1)) = segment;
    // Both ends project to one point; a span's interval has length, so the second is a quantum on.
    let t = (100 * Q - s0.y) as f64 / (s1.y - s0.y) as f64;
    let piece = p(0, 100 * Q);
    let mut spans = outline.to_spans();
    let span = spans.iter_mut().flatten().find(|s| s.from == piece).unwrap();
    span.interval = fantasymapcraft_brush_model::OwnerInterval { owner: Owner::Entry(entries[1].id), segment: k, t: [t, t + 1.0 / (s1.y - s0.y).abs() as f64] };
    let wrong = Outline::new(outline.to_region(), spans).unwrap();
    let mut report = Report::default();
    check(name, &oracle, &wrong, &mut report);
    let at = format!("the piece {piece:?}");
    assert!(report.mismatches.iter().any(|m| m.contains(&at)), "the unjudged piece went unseen: {:#?}", report.mismatches);
}

/// The outline the stack makes of `base`, as an outline stored before `geom`'s pairing rule
/// (P1b-O1b) could hold it: the rings of `old` (the same boundary, paired otherwise at a touching
/// point), each edge with the spans the stack gave that part of the boundary.
fn stored_before_the_rule(base: &[Entry], old: MultiPolygon) -> (Outline, Outline) {
    let limits = Limits::default();
    let mut now = Outline::empty();
    for e in base {
        let Kind::Body { body, mode } = &e.kind;
        now = stack_apply(&now, body, *mode, e.id, &limits, &RegionBudget::default()).unwrap().outline;
    }
    let mut edges: Vec<(GridPoint, GridPoint, Vec<OwnerSpan>)> = Vec::new();
    for ring in now.rings() {
        for (a, b, spans) in ring.edge_spans() {
            edges.push((a, b, spans.to_vec()));
        }
    }
    // `q` on the segment `a → b`, from `a` included to `b` excluded.
    let on = |a: GridPoint, b: GridPoint, q: GridPoint| {
        let (e, w) = ((b.x - a.x, b.y - a.y), (q.x - a.x, q.y - a.y));
        e.0 * w.1 == e.1 * w.0 && e.0 * w.0 + e.1 * w.1 >= 0 && w.0 * w.0 + w.1 * w.1 < e.0 * e.0 + e.1 * e.1
    };
    let spans_of = |a: GridPoint, b: GridPoint| -> Vec<OwnerSpan> {
        // Part of one edge of the stack's outline, or several of them end to end.
        let mut parts: Vec<&(GridPoint, GridPoint, Vec<OwnerSpan>)> =
            edges.iter().filter(|(c, d, _)| (on(*c, *d, a) && (on(*c, *d, b) || *d == b)) || (on(a, b, *c) && (on(a, b, *d) || *d == b))).collect();
        parts.sort_by_key(|(c, _, _)| (c.x - a.x).abs() + (c.y - a.y).abs());
        let mine: Vec<OwnerSpan> = parts.iter().flat_map(|(_, _, spans)| spans.iter().filter(|s| on(a, b, s.from)).copied()).collect();
        assert_eq!(mine.first().map(|s| s.from), Some(a), "a span starts at {a:?}");
        mine
    };
    let spans: Vec<Vec<OwnerSpan>> = old.rings().map(|r| r.edges().flat_map(|(a, b)| spans_of(a, b)).collect()).collect();
    assert_ne!(old, now.to_region(), "the rule pairs the stored outline otherwise");
    let stored = Outline::new(old, spans).unwrap();
    stored.validate(&limits).unwrap();
    (stored, now)
}

/// Review of #152, finding 1: an outline stored before `geom`'s pairing rule (P1b-O1b) can pair a
/// touching point otherwise than the next edit's boolean does, however far from it: two lakes that
/// touch were two holes, and are joined now (the point dropped: their shores are one straight
/// line through it); two islands that touch were one ring along that line, and are two now (the
/// line cut at the point). The result then has edges the stored outline does not, far from the
/// edit or only partly inside its dirty area. The edit still succeeds, and every owner is the
/// oracle's.
#[test]
fn an_outline_stored_before_the_pairing_rule_takes_an_edit_with_exact_owners() {
    let limits = Limits::default();
    let ring = |points: &[(i64, i64)]| Ring::new(points.iter().map(|&(x, y)| p(x, y)), &limits).unwrap();
    let west = [(0, 0), (-3000, 0), (-3000, -1000)];
    let east = [(0, 0), (3000, -1000), (3000, 0)];
    let lakes = stack(vec![(rect(-5, -5, 5, 5), Add), (poly(&west), Remove), (poly(&east), Remove)]);
    let square = ring(&[(-5 * Q, -5 * Q), (5 * Q, -5 * Q), (5 * Q, 5 * Q), (-5 * Q, 5 * Q)]);
    let two_holes = MultiPolygon::new([fantasymapcraft_geom::Polygon::new(square, [ring(&west), ring(&east)])]);
    let islands = stack(vec![(poly(&west), Add), (poly(&east), Add)]);
    let joined = ring(&[(-3000, 0), (3000, 0), (3000, -1000), (0, 0), (-3000, -1000)]).with_winding(fantasymapcraft_geom::Winding::CounterClockwise);
    let one_ring = MultiPolygon::new([fantasymapcraft_geom::Polygon::new(joined, [])]);
    for (case, base, old) in [("two lakes as two holes", lakes, two_holes), ("two islands as one ring", islands, one_ring)] {
        let (stored, _) = stored_before_the_rule(&base, old);
        let far = (rect(40, 40, 45, 45), Add);
        // Just north of the shared line, apart from it: its dirty area reaches the west part of
        // the line and not the east.
        let near = (poly(&[(-2500, 5), (-2000, 5), (-2000, 400), (-2500, 400)]), Add);
        for (edit, (body, mode)) in [("a far edit", far), ("a near edit", near)] {
            let name = format!("{case}, {edit}");
            let mut entries = base.clone();
            entries.push(Entry::body(id(4), body.clone(), mode));
            let applied = stack_apply(&stored, &body, mode, id(4), &limits, &RegionBudget::default()).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            applied.outline.validate(&limits).unwrap();
            let mut report = Report::default();
            check(&name, &Oracle::new(&entries), &applied.outline, &mut report);
            report.assert_clean(&name);
            assert!(report.judged > 0);
        }
    }
}

/// Found replaying a deep edit (P1b-O5's experiment, minimized): after the first two triangles,
/// the `Remove` leaves the vertex (100, 50) less than a quantum beside the long edge
/// (150, 150) → (41.7, −66.7) of its own ring. The last body cuts that edge far below. The kept
/// piece's slope changes by a hair, so it now crosses the ring's edges at that vertex, and the
/// whole-ring boolean rounds the crossing to the vertex: one of the piece's two parts lies wholly
/// outside the dirty area, on no old edge's line. Its owner is the cut edge's, found by the rule
/// that finds the rest of the piece; it was refused (`OwnerUnresolved`). Every prefix is checked
/// against the oracle, as [`build`] does. The case is also in [`corner_cases`], where E2 holds the
/// cell path to the whole-ring one on it (#243: the cell path kept the old edge beyond the body's
/// cells and held another region, two polygons against three).
#[test]
fn a_cut_edge_split_beyond_the_dirty_area_keeps_its_owner() {
    let limits = Limits::default();
    let entries = cut_edge_split_far_away();
    let mut report = Report::default();
    let mut outline = Outline::empty();
    let mut before = 0;
    for (n, e) in entries.iter().enumerate() {
        let Kind::Body { body, mode } = &e.kind;
        before = outline.to_region().polygons().len();
        let applied = stack_apply(&outline, body, *mode, e.id, &limits, &RegionBudget::default());
        outline = applied.unwrap_or_else(|err| panic!("entry {n}: {err:?}")).outline;
        outline.validate(&limits).unwrap();
        check(&format!("after entry {n}"), &Oracle::new(&entries[..=n]), &outline, &mut report);
    }
    assert!(outline.to_region().polygons().len() > before, "the last edit splits the land at the near vertex");
    report.assert_clean("a cut edge split beyond the dirty area");
    assert!(report.judged > 20, "too little was judged: {}", report.counts());
}
