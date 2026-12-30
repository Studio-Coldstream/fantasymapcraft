//! Where river mouths meet the coast, and the masks that cut the coast's lines there (R5 LI3;
//! E4.1; D189). `build/lines.rs` turns each coast's masks into the clip its water line is drawn
//! in, and its coast treatment's ripples and hatching (not its shallows, which run on into the
//! mouth: `build/regions.rs`).
//!
//! **How far.** The look's reach: the farthest of its water lines and, unless the build leaves
//! coast treatments out ([`super::LeaveOut`]), its treatments' ripples and hatching (the outer
//! ripple's distance, the hatching's far edge, each with its pen's reach and the smoothing), so a
//! look with a coast table and no water line is cut too.
//!
//! **Which coast.** A river whose mouth is at water ([`LineEnd::Coast`], or [`LineEnd::Joins`] a
//! region) looks for the coasts as this build draws them (`build/land.rs`: land regions and visible
//! lakes, with their rough edges when drawn with brushes). It walks its centreline **up** from the
//! mouth, at most [`land::MARGIN`]. The first coast it crosses is cut, and so is every other
//! region's coast it crosses within the mouth's width plus the look's reach of that one:
//! overlapping land regions, made by separate fills, all have their lines cut, while an island
//! across a strait (never crossed walking up the river) is not.
//!
//! **A mouth deep in its water** (run 8), farther from the shore than [`land::MARGIN`], in the water it names (outside all land for the
//! sea): its centreline is walked on up to the first coast, and that is cut as where a river leaves water, at the crossing, along
//! the river and as wide as it is there.
//!
//! **Where a river leaves water** (#301). A river whose source is at water ([`LineEnd::Coast`]:
//! the sea, or [`LineEnd::Joins`] a region: a lake) walks its centreline **down** from the source
//! as far, looking only for the coasts of the water its source names (any land region's for the
//! sea, else only the region it joins): another coast crossed first neither stops the search nor
//! is cut, so a source short of its lake cuts no other lake, nor the sea's coast at its mouth.
//! Each coast found is cut as at a mouth, its cap at the crossing, along the river there and as
//! wide as the river is there (interpolated; it narrows to a point at the source). Where it is
//! narrower than a quantum (a source exactly on the shore) only its outline masks the line. There
//! is no seaward look past a rough edge. A source that finds no such coast cuts nothing; it and
//! a source's cut left partial are reported as sources ([`super::Notice::SourcesUnbroken`]).
//!
//! **Past a rough edge's bulge.** When walking up crosses no coast, and only when the mouth lies
//! outside a land region's **stored** outline but inside its **drawn** one (with brushes, its rough
//! edge bulges past the mouth), the river looks **seaward** from the mouth along its direction, as
//! far as twice that edge's amplitude plus the look's reach (at most [`SEAWARD_MU`]), and cuts only
//! the coasts of the regions whose drawn land holds the mouth: never an island across a strait.
//! Every other mouth that crosses no coast (one that ends inland, short of a lake, or at sea short
//! of an island) cuts nothing and is reported.
//!
//! **The cap.** For each coast crossed, a strip the mouth's width wide along the mouth's
//! direction: from where its seaward side leaves the coast's line to where both its sides pass
//! the look's reach, plus how far the coast strays from a straight line there (a rough edge),
//! whatever the angle between river and coast (lengthened by one over that angle's sine, at least
//! [`MIN_MOUTH_SINE`]). Past the water lines' reach (from the coast, for a look without one) it
//! flares, each side widening by [`MOUTH_FLARE`] times that sine a unit seaward, and is lengthened
//! so both its sides still pass the reach; a look whose reach is its water line's draws the
//! rectangle it always did. The coast's direction and stray are taken over a stretch either side
//! of the crossing, at most [`MAX_WALK`] points each way. With the river's outline it masks that
//! coast's lines.
//!
//! **Bank and shore meet.** A line right along a shore (a look's `water_line` no farther out than it is wide, D286) joins a
//! river's banks, so a cut wider than the river there leaves a gap between the two. Inland the river's outline is as wide as the river, however it
//! winds, and a cap is not: it runs straight, and as wide as the mouth. So in a look with such a line a mouth's cap starts at
//! its mouth step and the river's outline alone masks the shore up to there; and a lake, whose line lies on the land about
//! it, where only the river's own water breaks it, has no cap at all, at a mouth or at a source. A look without one, or
//! whose line lies out in the water, is cut as above.
//!
//! **Not across a bay.** A cap stops short of the first shore of the same coast ahead of it:
//! where each of its two sides and its middle, walked seaward from where it meets the coast's
//! straight line (past twice the edge's amplitude, the coast's stray near the crossing, and a map
//! unit, over the sine, so the near coast's own wiggle is not taken for a shore), first crosses
//! that coast from its water onto its land (by its edges' turn: `geom`'s canonical winding),
//! looking as far beyond the cap's end as it began before it. What the cap may not cover:
//! - **Lines at a distance** (water lines, ripples) lie at their distance from the nearest point of
//!   the coast, so a point nearer the far shore than the near one carries the far shore's lines.
//!   Along a line whose far shore lies `a` along it at sine `sf` (the near one `n` along at sine
//!   `sn`), the distances are equal at `(a·sf + n·sn)/(sn + sf)`: not the midpoint when the far
//!   shore slants. The cap stops short of that by twice the look's margin (a line's ink may lie
//!   that far nearer: a water line's width; a treatment's smoothing and its pens' reach, with the
//!   snap's slack) and both coasts' stray, over `sn + sf`. The far shore's direction is taken
//!   over a stretch of the look's reach either side of where the line strikes it, as the near
//!   shore's is, not from the one edge struck (a jagged shore's tooth nearly along the line would
//!   stop the cap at once), and its stray is how far it comes out of that straight line towards
//!   the water the line crosses (what lies behind the line brings no ink nearer).
//! - **Hatch marks** are not at a distance: each runs out from its own shore until it meets the
//!   other's band, so in a narrow bay the far shore's marks cross the middle. The cap also stops
//!   the hatching's reach (its far edge, pen and smoothing) and the far shore's stray, over `sf`,
//!   short of the far shore.
//!
//! A cap that stops where the far shore's own lines begin leaves nothing of the near shore's across the mouth, so nothing is said of it;
//! one stopped by the far shore's hatching may leave near marks past its end, and is reported (as a partial cut).
//!
//! These are relations of straight shores; a shore that curves within the reach is taken at
//! where each line meets it, and the margin covers no more than the look's own reach. A narrow bay or strait of one
//! region keeps its far shore's lines, though the near shore's lines past the stop are drawn
//! across the mouth; another region (an island) is never cut, its masks being its own. This
//! holds for water-line-only looks too: their caps into a bay narrower than twice the water
//! line's reach are now shortened as well, and reported.
//!
//! The far shore is looked for in the whole of each crossed coast's region as this build draws it
//! (read again, charged, once per crossed coast: on every tile a cap crosses, the whole region),
//! in an index of its edges near the caps' lines only, so a tile finds the shores the whole map
//! does, wherever they lie. Each line is walked only to `2·out − near` (as far past the cap's
//! planned end as its start lies before it): a far shore beyond that is not seen, and needs no
//! stop, the cap not reaching it.
//!
//! **Which rivers.** A tile looks at the rivers whose outline comes within the look's reach plus
//! [`land::MARGIN`] of it, and at those farther off whose cap could reach it (#512): a cap lies
//! along its end's line however long its slant makes it, so a river whose lines, widened by the
//! most a cap flares, miss the tile is left out without reading a coast ([`may_reach`]), and one
//! whose caps all miss the tile, as planned or as stopped short, cuts and reports nothing there.
//! The coasts its ends cross are looked for along its own paths, wherever they lie
//! ([`land::coasts_at`]), so a tile finds the mouths the whole map does. How far along its line a
//! cap may run is not bounded without reading its coast: the stray that lengthens it has no bound
//! on a coast of long straight edges. Only a tile that shows a coast's lines looks at all.
//!
//! **Bounds.** The coasts' edges near any mouth are indexed once per build in square cells
//! ([`CELL`]), every ring read charged once, keeping only the edges near the rivers' paths (pieces
//! of at most two cells along each path, not the box that holds them all; a long edge is kept by
//! a walk through coarse cells or a test of each window, whichever is cheaper, charged first), so
//! each river tests only
//! the edges in the cells its path passes through: the work grows with the rivers and the coast,
//! not with their product, nor with how far apart the rivers are. The caps' far shores are indexed
//! once more the same way, near the caps' lines. An edge spanning more than [`MAX_SPAN_CELLS`]
//! cells a side is kept in a short list every query reads. Whether a rough edge bulges past a
//! mouth is a winding test of that region's drawn and stored rings, read once (charged), only for
//! a mouth that crosses no coast walking up, with brushes, and only for regions whose bounds hold
//! it. Mouths are looked for whenever the look inks lines along its coasts (a water line, or a
//! coast treatment's ripples or hatching), so a look with only a coast table looks for them too. A
//! mouth that crosses no coast, a cap off the map, one stopped short by a far shore's hatching and a mouth
//! too slantwise are reported by the caller ([`super::Notice::MouthsUnbroken`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::canon::to_grid;
use fantasymapcraft_base::{ObjectId, QUANTA_PER_MU};
use fantasymapcraft_doc::{CoreKind, LineEnd, LineShape, LineSide, PaintedKind, Payload, PayloadKind};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};

use fantasymapcraft_pack::CoastStyle;

use super::coast::coast_treatment;
use super::land::{self, Coast, visible_in};
use super::lines::{MouthAt, Shape, river, river_bank_mu};
use super::plumbing::{Cx, Notes, grown, ring_bounds, steps};
use crate::{DeriveError, Work};

const Q: f64 = QUANTA_PER_MU as f64;

/// The smallest sine of the angle between a river and the coast at its mouth that its cut is
/// lengthened for (about 5.7°): a mouth meeting the coast more slantwise than that is cut as if at
/// this angle, and reported.
pub const MIN_MOUTH_SINE: f64 = 0.1;
/// The farthest seaward of its mouth a river looks for the coast past a rough edge's bulge, in map
/// units (its edge's displacement plus the look's reach, at most this).
pub const SEAWARD_MU: f64 = 16.0;
/// How much a cap widens each side, a unit further seaward past the water line's reach (or the
/// coast, for a look without one), times the sine of the angle between river and coast: the gap
/// in ripples far out reads as a mouth opening, not a channel (D189).
pub const MOUTH_FLARE: f64 = 0.25;
/// The side of the cells coast edges are indexed in, in quanta (four map units).
pub const CELL: i64 = 4 * 1024;
/// An edge spanning more cells than this on a side is kept in the list every query reads.
pub const MAX_SPAN_CELLS: i64 = 16;
/// The side of the coarse cells a long edge is walked through to find whether it passes near a
/// window, in quanta: a long edge spans more than one.
const COARSE: i64 = CELL * MAX_SPAN_CELLS;
/// The most ring points walked each way from a crossing for the coast's direction.
pub const MAX_WALK: usize = 4096;

/// What cutting the mouths found: the masks per coast (and the rivers whose mouths and whose sources they are
/// of), and the reasons mouths and sources are left uncut, one per end, with its river.
pub(super) struct Found {
    pub(super) masks: BTreeMap<ObjectId, (Vec<Polygon>, [Vec<ObjectId>; 2])>,
    pub(super) unbroken: Vec<(ObjectId, &'static str)>,
    pub(super) sources: Vec<(ObjectId, &'static str)>,
}

/// A river's mouth, its path up from it and its path seaward of it.
type Paths = (MouthAt, Vec<GridPoint>, Vec<GridPoint>);

/// One coast edge: its coast, ring and first point's index, and its ends.
#[derive(Clone, Copy)]
struct Edge {
    coast: usize,
    ring: usize,
    at: usize,
    a: GridPoint,
    b: GridPoint,
}

/// Coast edges near the mouths, by cell.
struct Index {
    edges: Vec<Edge>,
    cells: BTreeMap<(i64, i64), Vec<usize>>,
    long: Vec<usize>,
}

fn cells_of(r: GridRect) -> (i64, i64, i64, i64) {
    (r.min().x.div_euclid(CELL), r.min().y.div_euclid(CELL), r.max().x.div_euclid(CELL), r.max().y.div_euclid(CELL))
}

/// Boxes along `path`, each over a stretch of it at most two cells long, grown by a quantum: the
/// windows an index is built over.
fn pieces(path: &[GridPoint]) -> Vec<GridRect> {
    let mut out = Vec::new();
    if let [only] = path {
        out.push(grown(GridRect::new(*only, *only), 1));
    }
    for w in path.windows(2) {
        let [p, q] = [w[0], w[1]];
        let (dx, dy) = ((q.x - p.x) as f64, (q.y - p.y) as f64);
        let n = (dx.abs().max(dy.abs()) / (2 * CELL) as f64).ceil().max(1.0);
        let at = |k: f64| GridPoint::new(p.x + (dx * k / n).round() as i64, p.y + (dy * k / n).round() as i64);
        let mut k = 0.0;
        while k < n {
            out.push(grown(GridRect::new(at(k), at(k + 1.0)), 1));
            k += 1.0;
        }
    }
    out
}

/// Whether the long edge `a`–`b` may meet one of `windows` (every one it meets, perhaps more),
/// whichever is cheaper, charged first: walked in steps of at most [`COARSE`] a side through the
/// coarse cells `coarse` the windows touch (an edge's point lies in the coarse cell of a step or
/// one beside it), nine reads a step; or tested against each window's box. So an edge costs at
/// most the lesser of its length over [`COARSE`] and the windows' count, all of it charged.
fn near_windows((a, b): (GridPoint, GridPoint), windows: &[GridRect], coarse: &BTreeSet<(i64, i64)>, work: &mut Work<'_>) -> Result<bool, DeriveError> {
    let (dx, dy) = (b.x.saturating_sub(a.x), b.y.saturating_sub(a.y));
    let n = (dx.saturating_abs().max(dy.saturating_abs()) / COARSE).saturating_add(1);
    let walk = u64::try_from(n).unwrap_or(u64::MAX).saturating_add(1).saturating_mul(9);
    if walk >= steps(windows.len()) {
        work.spend(steps(windows.len()).saturating_add(1))?;
        let r = GridRect::new(a, b);
        return Ok(windows.iter().any(|w| w.intersects(&r)));
    }
    work.spend(walk)?;
    let (ax, ay, n) = (a.x as f64, a.y as f64, n as f64);
    let mut k = 0.0;
    while k <= n {
        let (x, y) = ((ax + dx as f64 * k / n).round() as i64, (ay + dy as f64 * k / n).round() as i64);
        let (cx, cy) = (x.div_euclid(COARSE), y.div_euclid(COARSE));
        if (-1..=1).any(|i| (-1..=1).any(|j| coarse.contains(&(cx + i, cy + j)))) {
            return Ok(true);
        }
        k += 1.0;
    }
    Ok(false)
}

impl Index {
    /// The edges of `regions` (each with its coast's index) near any of `windows`, every ring
    /// read charged once: an edge is kept when a cell its box spans holds part of a window (a
    /// long edge when its box meets one), so a query over a window's cells finds every edge that
    /// meets the window, and the index holds the edges along the paths, not across their bounds.
    fn build<'r>(regions: impl IntoIterator<Item = (usize, &'r MultiPolygon)>, windows: &[GridRect], work: &mut Work<'_>) -> Result<Index, DeriveError> {
        let mut index = Index { edges: Vec::new(), cells: BTreeMap::new(), long: Vec::new() };
        let Some(all) = windows.iter().copied().reduce(GridRect::union) else { return Ok(index) };
        let mut covered = BTreeSet::new();
        let mut coarse = BTreeSet::new();
        for w in windows {
            let (x0, y0, x1, y1) = cells_of(*w);
            for x in x0..=x1 {
                for y in y0..=y1 {
                    work.spend(1)?;
                    covered.insert((x, y));
                }
            }
            for x in w.min().x.div_euclid(COARSE)..=w.max().x.div_euclid(COARSE) {
                for y in w.min().y.div_euclid(COARSE)..=w.max().y.div_euclid(COARSE) {
                    work.spend(1)?;
                    coarse.insert((x, y));
                }
            }
        }
        for (coast, region) in regions {
            for (ring_at, ring) in region.rings().enumerate() {
                work.spend(steps(ring.points().len()))?;
                if !ring.bounds().intersects(&all) {
                    continue;
                }
                for (at, (a, b)) in ring.edges().enumerate() {
                    let r = GridRect::new(a, b);
                    if !r.intersects(&all) {
                        continue;
                    }
                    let (x0, y0, x1, y1) = cells_of(r);
                    let long = x1 - x0 > MAX_SPAN_CELLS || y1 - y0 > MAX_SPAN_CELLS;
                    let kept =
                        if long { near_windows((a, b), windows, &coarse, work)? } else { (x0..=x1).any(|x| (y0..=y1).any(|y| covered.contains(&(x, y)))) };
                    if !kept {
                        continue;
                    }
                    let k = index.edges.len();
                    index.edges.push(Edge { coast, ring: ring_at, at, a, b });
                    if long {
                        index.long.push(k);
                        continue;
                    }
                    for x in x0..=x1 {
                        for y in y0..=y1 {
                            index.cells.entry((x, y)).or_default().push(k);
                        }
                    }
                }
            }
        }
        Ok(index)
    }

    /// The edges whose cells meet `r`, each once; charged.
    fn near(&self, r: GridRect, work: &mut Work<'_>) -> Result<Vec<usize>, DeriveError> {
        let (x0, y0, x1, y1) = cells_of(r);
        let cells = (x1 - x0 + 1).saturating_mul(y1 - y0 + 1);
        // A query over more cells than the index holds edges reads every edge instead.
        if cells > i64::try_from(self.edges.len()).unwrap_or(i64::MAX) {
            work.spend(steps(self.edges.len()).saturating_add(1))?;
            return Ok((0..self.edges.len()).collect());
        }
        let mut out = self.long.clone();
        for x in x0..=x1 {
            for y in y0..=y1 {
                work.spend(1)?;
                if let Some(list) = self.cells.get(&(x, y)) {
                    out.extend_from_slice(list);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        work.spend(steps(out.len()).saturating_add(1))?;
        Ok(out)
    }
}

/// `(b − a) × (c − a)`, exact on the grid.
fn orient(a: GridPoint, b: GridPoint, c: GridPoint) -> i128 {
    (i128::from(b.x) - i128::from(a.x)) * (i128::from(c.y) - i128::from(a.y)) - (i128::from(b.y) - i128::from(a.y)) * (i128::from(c.x) - i128::from(a.x))
}

/// Where segment `p q` meets segment `a b`, as a fraction of the way from `p`; `None` when they do
/// not meet or are on one line.
fn meets(p: GridPoint, q: GridPoint, a: GridPoint, b: GridPoint) -> Option<f64> {
    let (d1, d2) = (orient(a, b, p), orient(a, b, q));
    if d1 == d2 || (d1 > 0 && d2 > 0) || (d1 < 0 && d2 < 0) {
        return None;
    }
    let (d3, d4) = (orient(p, q, a), orient(p, q, b));
    if (d3 > 0 && d4 > 0) || (d3 < 0 && d4 < 0) {
        return None;
    }
    Some(d1 as f64 / (d1 - d2) as f64)
}

/// A coast crossed: its index, how far along the path, the point, and the edge.
#[derive(Clone, Copy)]
struct Hit {
    coast: usize,
    along: f64,
    c: [f64; 2],
    edge: usize,
}

/// The first crossing of each coast `keep` takes along `path`, from the first crossing of any it
/// takes up to `within` quanta further along it.
fn hits(path: &[GridPoint], index: &Index, keep: impl Fn(usize) -> bool, within: f64, work: &mut Work<'_>) -> Result<Vec<Hit>, DeriveError> {
    let mut found: Vec<Hit> = Vec::new();
    let mut along = 0.0;
    for w in path.windows(2) {
        let [p, q] = [w[0], w[1]];
        let (dx, dy) = ((q.x - p.x) as f64, (q.y - p.y) as f64);
        let len = (dx * dx + dy * dy).sqrt();
        if let Some(first) = found.first()
            && along > first.along + within
        {
            break;
        }
        let mut here: Vec<Hit> = Vec::new();
        for k in index.near(GridRect::new(p, q), work)? {
            let Some(e) = index.edges.get(k) else { continue };
            if !keep(e.coast) || !GridRect::new(e.a, e.b).intersects(&GridRect::new(p, q)) {
                continue;
            }
            if let Some(t) = meets(p, q, e.a, e.b) {
                let c = [p.x as f64 + (q.x - p.x) as f64 * t, p.y as f64 + (q.y - p.y) as f64 * t];
                here.push(Hit { coast: e.coast, along: along + len * t, c, edge: k });
            }
        }
        here.sort_by(|a, b| a.along.total_cmp(&b.along));
        for h in here {
            let close = found.first().is_none_or(|f| h.along <= f.along + within);
            if close && !found.iter().any(|f| f.coast == h.coast) {
                found.push(h);
            }
        }
        along += len;
    }
    Ok(found)
}

/// A coast's unit direction at a crossing, and the ring points walked to find it.
type Heading = ([f64; 2], Vec<[f64; 2]>);

/// The coast's unit direction at a crossing, from the first ring point at least `span` back to the
/// first at least `span` on (at most [`MAX_WALK`] each way), and the points walked.
fn direction(region: &MultiPolygon, edge: &Edge, c: [f64; 2], span: f64, work: &mut Work<'_>) -> Result<Option<Heading>, DeriveError> {
    let Some(ring) = region.rings().nth(edge.ring) else { return Ok(None) };
    let points = ring.points();
    let n = points.len();
    if n < 2 {
        return Ok(None);
    }
    let at = |i: usize| points.get(i % n).map(|p| [p.x as f64, p.y as f64]);
    let far = |q: [f64; 2]| (q[0] - c[0]) * (q[0] - c[0]) + (q[1] - c[1]) * (q[1] - c[1]) >= span * span;
    let walk = n.min(MAX_WALK);
    let mut seen: Vec<[f64; 2]> = Vec::new();
    let mut fwd = None;
    for k in 1..=walk {
        work.spend(1)?;
        let Some(p) = at(edge.at + k) else { break };
        seen.push(p);
        fwd = Some(p);
        if far(p) {
            break;
        }
    }
    let mut back = None;
    for k in 0..walk {
        work.spend(1)?;
        let Some(p) = at(edge.at + n - k) else { break };
        seen.push(p);
        back = Some(p);
        if far(p) {
            break;
        }
    }
    let (Some(f), Some(b)) = (fwd, back) else { return Ok(None) };
    let (dx, dy) = (f[0] - b[0], f[1] - b[1]);
    let len = (dx * dx + dy * dy).sqrt();
    if len <= 0.0 || len.is_nan() {
        return Ok(None);
    }
    Ok(Some(([dx / len, dy / len], seen)))
}

/// How far the points `seen` within `within` of `c` stray from the line through `c` in direction
/// `e` (all of them when `within` is infinite).
fn stray(seen: &[[f64; 2]], c: [f64; 2], e: [f64; 2], within: f64) -> f64 {
    let near = |p: &&[f64; 2]| (p[0] - c[0]) * (p[0] - c[0]) + (p[1] - c[1]) * (p[1] - c[1]) <= within * within;
    seen.iter().filter(near).map(|p| ((p[0] - c[0]) * e[1] - (p[1] - c[1]) * e[0]).abs()).fold(0.0, f64::max)
}

/// How far the lines a look inks along its coasts reach, in quanta (see the [module](self) docs).
#[derive(Clone, Copy)]
struct Reach {
    /// The farthest: water lines and, unless left out, treatments' ripples and hatching.
    all: f64,
    /// The water lines' alone, if the look has any.
    water: Option<f64>,
    /// Whether the water line of land's coasts, and of lakes', runs right along its shore, where it joins a river's banks: no
    /// farther out than it is wide.
    along: [bool; 2],
    /// How far a line's ink may lie from where its distance from the coast puts it: a water
    /// line's width, a treatment's smoothing and its pens' reach (with the snap's slack).
    margin: f64,
    /// How far a hatched shore's marks reach (0 without one): they run out from their own shore,
    /// so may lie nearer another.
    hatching: f64,
}

impl Reach {
    /// Whether `coast`'s own line runs right along it.
    fn hugs(&self, coast: &Coast) -> bool {
        self.along[usize::from(!coast.land)]
    }
}

/// A cap worked out but not yet made: where it starts upstream and ends seaward along its
/// mouth's line, where it starts to flare and by how much (see the [module](self) docs).
#[derive(Clone, Copy)]
struct Cap {
    at: MouthAt,
    back: f64,
    out: f64,
    flare_from: f64,
    flare: f64,
    /// The sine of the angle between river and coast (at least [`MIN_MOUTH_SINE`]).
    sine: f64,
    /// Along the mouth's line, where each of its three lines (`−h`, the middle, `+h`) crosses the
    /// coast's straight line through the crossing.
    near: [f64; 3],
    /// How far the coast strays from that straight line within the cap's reach of the crossing.
    stray: f64,
    /// How far past `near` a crossing onto land is the near coast's own (its stray, a rough
    /// edge's wiggle), not another shore.
    skip: f64,
}

/// Which of a cap's three lines: its two sides and its middle.
const SIDES: [f64; 3] = [-1.0, 0.0, 1.0];

/// A line walked for another shore: its points, with how far along the cap's line each is.
type Walk = Vec<(GridPoint, f64)>;

/// Where a line meets another shore: how far along the cap's line, the sine of the angle between
/// the line and that shore's direction over a stretch, and how far the shore strays from its
/// straight line there.
type Ahead = Option<(f64, f64, f64)>;

/// Where a line first crosses onto another shore: how far along the cap's line, the edge struck
/// (in the index), the point, the line's unit direction there, and the sine against that edge.
type Strike = (f64, usize, [f64; 2], [f64; 2], f64);

impl Cap {
    /// The cap of a mouth (see the [module](self) docs): `h` either side of its line, from where
    /// its seaward side leaves the coast's line through `c` with direction `e` (and at least `back`
    /// quanta inside the mouth step) until both its sides pass `reach.all` quanta out from that
    /// line, each widened by the coast's stray from it over the points `seen` walked; past the
    /// water lines' reach (or the coast itself without one) it flares. With whether the angle was
    /// more slantwise than [`MIN_MOUTH_SINE`]. One that starts `from_mouth` keeps to `back` quanta
    /// inside the mouth step.
    fn plan((m, d, h): MouthAt, (c, e, seen): ([f64; 2], [f64; 2], &[[f64; 2]]), (back, from_mouth): (f64, bool), reach: Reach, amp: f64) -> (Cap, bool) {
        let cross = d[0] * e[1] - d[1] * e[0];
        let sine = cross.abs();
        let slant = sine < MIN_MOUTH_SINE;
        let sine = sine.max(MIN_MOUTH_SINE);
        let cosine = (1.0 - sine * sine).max(0.0).sqrt();
        let wide = stray(seen, c, e, f64::INFINITY);
        // Where the coast crosses the river's line, along it from the mouth (negative: upstream).
        let at_coast = (c[0] - m[0]) * d[0] + (c[1] - m[1]) * d[1];
        let length = |r: f64| (at_coast + (r + wide + h * cosine) / sine).max(r);
        let back = if from_mouth { back } else { back.max(back - at_coast + (wide + h * cosine) / sine) };
        let flare = MOUTH_FLARE * sine;
        let flare_from = reach.water.map_or(at_coast, length);
        let plain = length(reach.all);
        // Past `flare_from` each side widens by `flare` a unit, so the nearer side's distance from
        // the coast grows by `sine − flare · cosine` (above zero) a unit instead of `sine`.
        let out = if plain <= flare_from {
            plain
        } else {
            let v = flare_from - at_coast;
            (at_coast + (reach.all + wide + h * cosine - flare * v * cosine) / (sine - flare * cosine)).max(reach.all)
        };
        // A side `σ·h` off the line meets the coast's straight line `σ·h·(d·e)/(d×e)` along it from
        // the middle's crossing.
        let lean = h * (d[0] * e[0] + d[1] * e[1]) / if cross < 0.0 { -sine } else { sine };
        let near = SIDES.map(|side| at_coast + side * lean);
        // The coast near where the cap's lines meet it: as far along it as a side's lean, and a
        // rough edge's wiggle.
        let local = stray(seen, c, e, h / sine + 2.0 * amp + Q);
        let skip = (2.0 * amp + local + Q) / sine;
        (Cap { at: (m, d, h), back, out, flare_from, flare, sine, near, stray: local, skip }, slant)
    }

    /// Its half width `s` along its line.
    fn half(&self, s: f64) -> f64 {
        self.at.2 + self.flare * (s - self.flare_from).max(0.0)
    }

    /// The point `s` along its line, `side` of its half width off it.
    fn point(&self, s: f64, side: f64) -> Option<GridPoint> {
        let (m, d, _) = self.at;
        let w = self.half(s);
        let n = [-d[1] * w, d[0] * w];
        Some(GridPoint::new(to_grid(m[0] + d[0] * s + n[0] * side)?, to_grid(m[1] + d[1] * s + n[1] * side)?))
    }

    /// Each of its three lines from past its own crossing (and the coast's stray) to as far
    /// beyond the cap's end as that crossing is before it: where another shore of the same coast
    /// would be cut. `None` for a line off the map.
    fn lines(&self) -> [Option<Walk>; 3] {
        let mut out = [None, None, None];
        for (slot, (side, near)) in out.iter_mut().zip(SIDES.into_iter().zip(self.near)) {
            let (from, to) = (near + self.skip, 2.0 * self.out - near);
            *slot = if to <= from {
                Some(Vec::new())
            } else {
                let mut at = vec![from];
                if from < self.flare_from && self.flare_from < to {
                    at.push(self.flare_from);
                }
                at.push(to);
                at.into_iter().map(|s| self.point(s, side).map(|p| (p, s))).collect()
            };
        }
        out
    }

    /// Where its end stops before another shore `far` ahead of each line (see the [module](self)
    /// docs), at most where it was planned to end; and whether hatch marks of its own shore may cross the mouth past that.
    fn stop(&self, far: [Ahead; 3], reach: Reach) -> (f64, bool) {
        let (mut out, mut hatched) = (self.out, f64::INFINITY);
        for (near, ahead) in self.near.into_iter().zip(far) {
            let Some((at, sine, stray)) = ahead else { continue };
            // Lines at a distance from the coast: nearer the far shore than the near one by twice
            // the margin, each shore's distance taken as far as its stray allows.
            let level = (at * sine + near * self.sine - 2.0 * reach.margin - self.stray - stray) / (self.sine + sine);
            // Hatch marks: their reach from the far shore, which lies as much as its stray nearer
            // than its straight line.
            let marks = if reach.hatching > 0.0 { at - (reach.hatching + stray) / sine.max(f64::MIN_POSITIVE) } else { f64::INFINITY };
            out = out.min(level);
            hatched = hatched.min(marks);
        }
        (out.min(hatched), hatched < out)
    }

    /// The cap made, ending at `out` (at least a quantum past its back). `None` when a corner
    /// would leave the map.
    fn make(&self, out: f64, cx: &Cx<'_, '_>) -> Option<Polygon> {
        let out = out.max(-self.back + Q);
        let mut corners = vec![self.point(-self.back, 1.0)?];
        if out > self.flare_from {
            corners.push(self.point(self.flare_from, 1.0)?);
        }
        corners.extend([self.point(out, 1.0)?, self.point(out, -1.0)?]);
        if out > self.flare_from {
            corners.push(self.point(self.flare_from, -1.0)?);
        }
        corners.push(self.point(-self.back, -1.0)?);
        Ring::new(corners, &cx.limits).ok().map(|r| Polygon::new(r, []))
    }
}

/// Where `line` (points with how far along the cap's line they are) first crosses coast `k`'s line
/// from its water onto its land (the land of a land region; the outside of a lake), among the
/// edges of `index`; charged.
fn shore_ahead(coasts: &[Coast], index: &Index, k: usize, line: &[(GridPoint, f64)], work: &mut Work<'_>) -> Result<Option<Strike>, DeriveError> {
    let Some(coast) = coasts.get(k) else { return Ok(None) };
    let mut first: Option<Strike> = None;
    for w in line.windows(2) {
        let [(p, sp), (q, sq)] = [w[0], w[1]];
        let r = GridRect::new(p, q);
        let (ux, uy) = ((q.x - p.x) as f64, (q.y - p.y) as f64);
        let ul = (ux * ux + uy * uy).sqrt();
        for i in index.near(r, work)? {
            let Some(e) = index.edges.get(i) else { continue };
            if e.coast != k || !GridRect::new(e.a, e.b).intersects(&r) {
                continue;
            }
            let Some(t) = meets(p, q, e.a, e.b) else { continue };
            // A region lies where its edges turn negatively (`geom`'s canonical winding).
            let (from, to) = (orient(e.a, e.b, p), orient(e.a, e.b, q));
            if (to < from) == coast.land {
                let s = sp + (sq - sp) * t;
                let (ex, ey) = ((e.b.x - e.a.x) as f64, (e.b.y - e.a.y) as f64);
                let sine = ((ux * ey - uy * ex) / (ul * (ex * ex + ey * ey).sqrt())).abs();
                let at = [p.x as f64 + ux * t, p.y as f64 + uy * t];
                if first.is_none_or(|f| s < f.0) {
                    first = Some((s, i, at, [ux / ul, uy / ul], sine));
                }
            }
        }
        if first.is_some() {
            break;
        }
    }
    Ok(first)
}

/// The far shore a line strikes, as [`Cap::stop`] takes it: its direction over a stretch of
/// `span` either side of the point struck in `region` (the whole region the index was built
/// from), not the one edge's, so a jagged far shore's edge nearly along the line does not stop the
/// cap at once, with how far the shore comes out of that straight line towards the water the
/// line crosses (what lies behind it brings no ink nearer); the struck edge's own angle when the
/// stretch has no direction.
fn far_shore(
    index: &Index,
    region: Option<&MultiPolygon>,
    (s, i, at, u, sine): Strike,
    span: f64,
    work: &mut Work<'_>,
) -> Result<(f64, f64, f64), DeriveError> {
    let (Some(edge), Some(region)) = (index.edges.get(i), region) else { return Ok((s, sine, 0.0)) };
    let Some((e, seen)) = direction(region, edge, at, span, work)? else { return Ok((s, sine, 0.0)) };
    let cross = u[0] * e[1] - u[1] * e[0];
    // The water side of the straight line is the side the line comes from: `−u`'s.
    let side = |q: &[f64; 2]| -((q[0] - at[0]) * e[1] - (q[1] - at[1]) * e[0]) * cross.signum();
    let out = seen.iter().map(side).fold(0.0, f64::max);
    Ok((s, cross.abs(), out))
}

/// The winding number of the closed rings `edges` about `p`.
fn winding(edges: impl Iterator<Item = (GridPoint, GridPoint)>, p: [f64; 2]) -> i64 {
    let mut w = 0i64;
    for (a, b) in edges {
        let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
        let side = (bx - ax) * (p[1] - ay) - (p[0] - ax) * (by - ay);
        if ay <= p[1] && by > p[1] && side > 0.0 {
            w += 1;
        } else if ay > p[1] && by <= p[1] && side < 0.0 {
            w -= 1;
        }
    }
    w
}

/// The land coasts (indices into `coasts`) with a rough edge whose drawn outline holds `m` and
/// whose stored outline does not: where a rough edge bulges past a mouth. Each test reads the
/// region's rings once, charged; only regions whose bounds hold `m` are read.
fn bulges(cx: &Cx<'_, '_>, coasts: &[Coast], m: [f64; 2], work: &mut Work<'_>) -> Result<Vec<usize>, DeriveError> {
    let mut out = Vec::new();
    let at = GridPoint::new(m[0] as i64, m[1] as i64);
    for (k, coast) in coasts.iter().enumerate() {
        if !coast.land || coast.amp <= 0.0 || !coast.region.bounds().is_some_and(|b| b.contains(at)) {
            continue;
        }
        let Some(Payload::Painted { kind: PaintedKind::Region, painted }) = cx.map.object(coast.id).map(|o| o.payload()) else { continue };
        work.spend(steps(painted.outline.vertex_count()).saturating_add(super::plumbing::vertices(&coast.region)))?;
        let drawn = winding(coast.region.rings().flat_map(Ring::edges), m) != 0;
        if drawn && winding(painted.outline.rings().flat_map(|r| r.edges()), m) == 0 {
            out.push(k);
        }
    }
    Ok(out)
}

/// How far the lines the look inks along its coasts reach (see [`Reach`]): its water lines and,
/// unless the build leaves them out, its coast treatments' ripples and hatching (D189: not their
/// shallows, which a mouth does not cut), before a river's bank and a quantum are added; `None`
/// when it inks none.
fn water_reach(cx: &Cx<'_, '_>, notes: &Notes<'_>) -> Option<Reach> {
    let styles = || notes.colours.look.styles.values();
    let seed = cx.map.meta().seed;
    let lines = || {
        styles().filter(|_| cx.coast_treatments).filter_map(|s| s.coast).filter_map(move |c| coast_treatment(&CoastStyle { shallows: None, ..c }, seed).ok())
    };
    let water = styles().filter_map(|s| s.water_line).map(|w| (w.distance + w.width) * Q).reduce(f64::max);
    let all = water.into_iter().chain(lines().map(|t| t.reach() as f64)).reduce(f64::max)?;
    let lakes = [CoreKind::WorldWater, CoreKind::CityWater].map(|core| core.id());
    let along = [false, true].map(|of_lakes| {
        let own = notes.colours.look.styles.iter().filter(|(key, _)| lakes.contains(&key.as_str()) == of_lakes);
        own.filter_map(|(_, s)| s.water_line).any(|w| w.distance <= w.width)
    });
    let margin =
        styles().filter_map(|s| s.water_line).map(|w| w.width * Q + 8.0).chain(lines().map(|t| t.smoothing() + t.ink_reach() as f64)).fold(0.0, f64::max);
    let hatching = styles()
        .filter(|_| cx.coast_treatments)
        .filter_map(|s| s.coast)
        .filter(|c| c.hatching.is_some())
        .filter_map(|c| coast_treatment(&CoastStyle { shallows: None, ripples: None, ..c }, seed).ok())
        .map(|t| t.reach() as f64)
        .fold(0.0, f64::max);
    Some(Reach { all, water, along, margin, hatching })
}

/// A drawn river with an end at water.
struct AtWater {
    id: ObjectId,
    shape: Arc<Shape>,
    /// Whether its mouth is at water.
    mouth: bool,
    /// What its mouth's end meets.
    end: LineEnd,
    /// Its source's end when at water ([`LineEnd::Coast`] or [`LineEnd::Joins`] a region).
    source: Option<LineEnd>,
    /// Whether its outline is near the view; else only a cap of it may reach the view.
    near: bool,
}

/// Whether `view` comes near the line through `from` (seaward `d`): within `wide` either side, given how
/// far along it `view` goes.
fn in_line(from: [f64; 2], d: [f64; 2], wide: impl Fn(f64) -> f64, view: GridRect) -> bool {
    let (lo, hi) = (view.min(), view.max());
    let corners = [(lo.x, lo.y), (hi.x, lo.y), (hi.x, hi.y), (lo.x, hi.y)].map(|(x, y)| {
        let (x, y) = (x as f64 - from[0], y as f64 - from[1]);
        (x * d[0] + y * d[1], y * d[0] - x * d[1])
    });
    let far = corners.iter().map(|c| c.0).fold(f64::NEG_INFINITY, f64::max);
    let (left, right) = corners.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, r), c| (l.min(c.1), r.max(c.1)));
    let wide = wide(far) + Q;
    left <= wide && right >= -wide
}

/// How wide either side of its line a cap may be `s` along it, however long it is: `h`, and at
/// most [`MOUTH_FLARE`] a unit past where it crosses its coast, at most `back` behind the line's
/// start.
fn widest(h: f64, back: f64) -> impl Fn(f64) -> f64 {
    move |s| h + MOUTH_FLARE * (s + back).max(0.0)
}

/// Whether a cap of `river` may reach `view`, without reading a coast: its mouth's line, or the
/// line of a stretch of its centreline near its source at water. Charged.
fn may_reach(river: &AtWater, view: GridRect, work: &mut Work<'_>) -> Result<bool, DeriveError> {
    work.spend(steps(river.shape.near_mouth.len().saturating_add(river.shape.near_source.len())))?;
    if let Some((m, d, h)) = river.shape.mouth.filter(|_| river.mouth) {
        // The coast it crosses is at most as far upstream as its path up goes.
        let up = river.shape.near_mouth.iter().map(|p| (m[0] - p.x as f64) * d[0] + (m[1] - p.y as f64) * d[1]).fold(0.0, f64::max);
        if in_line(m, d, widest(h, up), view) {
            return Ok(true);
        }
    }
    Ok(river.source.is_some()
        && river.shape.near_source.windows(2).any(|w| {
            let [(p, hp), (q, hq)] = [w[0], w[1]];
            let (dx, dy) = ((p.x - q.x) as f64, (p.y - q.y) as f64);
            let len = (dx * dx + dy * dy).sqrt();
            len > 0.0 && in_line([q.x as f64, q.y as f64], [dx / len, dy / len], widest(hp.max(hq), 0.0), view)
        }))
}

/// Whether a cap `pieces` plan, as long as it is planned, meets the view (one that would leave the
/// map may: it is cut shorter where a far shore stops it).
fn reaches(pieces: &[Piece], cx: &Cx<'_, '_>) -> bool {
    pieces.iter().any(|p| match p {
        Piece::Mask(_, Some((cap, _))) => {
            let (m, d, _) = cap.at;
            in_line(m, d, |s| cap.half(s), cx.region) && cap.make(cap.out, cx).is_none_or(|c| c.outer().bounds().intersects(&cx.region))
        }
        _ => false,
    })
}

/// The rivers drawn with an end at water whose outline is near the view or a cap of which may
/// reach it.
fn at_water(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>, near: GridRect) -> Result<Vec<AtWater>, DeriveError> {
    let mut rivers = Vec::new();
    // Water that is not shown has no line to break (land that is not shown is land all the same: `build/land.rs`).
    let mut hidden: BTreeSet<ObjectId> = BTreeSet::new();
    if let Some(water) = super::plumbing::water_layer(cx.map.kind()) {
        hidden.extend(land::objects_of(cx.map, water));
        for id in visible_in(cx, water, work)? {
            hidden.remove(&id);
        }
    }
    for &core in cx.map.kind().core_kinds() {
        if !core.accepts(PayloadKind::Line) {
            continue;
        }
        for id in visible_in(cx, core, work)? {
            let Some(Payload::Line(line)) = cx.map.object(id).map(|o| o.payload()) else { continue };
            let LineShape::River { mouth: side, .. } = &line.shape else { continue };
            let (end, source) = match side {
                LineSide::First => (line.ends[0], line.ends[1]),
                LineSide::Last => (line.ends[1], line.ends[0]),
            };
            let water = |end: LineEnd| match end {
                LineEnd::Free => false,
                LineEnd::Coast => true,
                LineEnd::Joins(other) => {
                    !cx.leaves_out(other)
                        && !hidden.contains(&other)
                        && matches!(cx.map.object(other).map(|o| o.payload()), Some(Payload::Painted { kind: PaintedKind::Region, .. }))
                }
            };
            let (mouth, source) = (water(end), Some(source).filter(|&s| water(s)));
            if !mouth && source.is_none() {
                continue;
            }
            // A river `lines` refuses is reported where it is drawn.
            let Ok(shape) = river(cx, notes, work, id, line)? else { continue };
            let near = ring_bounds(&shape.outline).is_some_and(|b| b.intersects(&near));
            let river = AtWater { id, shape, mouth, end, source, near };
            if near || may_reach(&river, cx.region, work)? {
                rivers.push(river);
            }
        }
    }
    Ok(rivers)
}

/// The direction out of a river at `along` its centreline `path` from the source (toward the
/// source), and its half width there (interpolated along that stretch). `None` past its end.
fn out_of(path: &[(GridPoint, f64)], along: f64) -> Option<([f64; 2], f64)> {
    let mut at = 0.0;
    for w in path.windows(2) {
        let [(p, hp), (q, hq)] = [w[0], w[1]];
        let (dx, dy) = ((p.x - q.x) as f64, (p.y - q.y) as f64);
        let len = (dx * dx + dy * dy).sqrt();
        if len > 0.0 && at + len >= along {
            let t = ((along - at) / len).clamp(0.0, 1.0);
            return Some(([dx / len, dy / len], hp + (hq - hp) * t));
        }
        at += len;
    }
    None
}

/// One step of finding the mouths, in the order the rivers are read: a reason an end is left
/// unbroken, or an end's cut planned, its caps made once every cap's far shore can be looked for.
enum Step {
    /// A source's (`true`) or a mouth's reason.
    Unbroken(ObjectId, bool, &'static str),
    /// A source's (`true`) or a mouth's cut: the river, and what it masks at each coast crossed.
    Cut(ObjectId, Arc<Shape>, End, Vec<Piece>),
}

/// Which end of a river a cut is of.
#[derive(Clone, Copy)]
struct End {
    /// Its source, else its mouth.
    source: bool,
    /// Whether its outline is near the view ([`AtWater::near`]).
    near: bool,
}

/// What an end's cut does at one coast it crosses.
enum Piece {
    /// Nothing: the coast there has no direction.
    NoDirection,
    /// Masks the coast (an index into the coasts) with the river's outline and the cap planned,
    /// if any (with whether it is too slantwise); none where the river is narrower than a quantum,
    /// nor at a lake in a look whose line runs right along its lakes' shores.
    Mask(usize, Option<(Cap, bool)>),
}

/// The pieces of a cut at each coast crossed (see the [module](self) docs): `at` there, the river's
/// mouth or where its `source` leaves, its caps planned with `reach` and at least `bank` inside the
/// river.
fn plan(
    coasts: &[Coast],
    index: &Index,
    (found, source): (Vec<(Hit, MouthAt)>, bool),
    (bank, reach): (f64, Reach),
    work: &mut Work<'_>,
) -> Result<Vec<Piece>, DeriveError> {
    let mut out = Vec::new();
    for (hit, at) in found {
        let (Some(edge), Some(coast)) = (index.edges.get(hit.edge), coasts.get(hit.coast)) else { continue };
        if at.2 < 1.0 || (reach.hugs(coast) && !coast.land) {
            out.push(Piece::Mask(hit.coast, None));
            continue;
        }
        let span = (2.0 * at.2).max(reach.all);
        let Some((e, seen)) = direction(&coast.region, edge, hit.c, span, work)? else {
            out.push(Piece::NoDirection);
            continue;
        };
        out.push(Piece::Mask(hit.coast, Some(Cap::plan(at, (hit.c, e, &seen), (bank, reach.hugs(coast) && !source), reach, coast.amp))));
    }
    Ok(out)
}

/// Makes the cuts `steps` planned, in order: each coast crossed masked with the river's outline
/// and its cap, the cap stopped short of another shore of the same coast ahead of it, looked for
/// in that coast's whole region as this build draws it (an index of the edges along every cap's
/// lines, built once, each crossed coast read once more), so a tile finds what the whole map
/// does; the reasons in order, the first of each end's cut.
fn make(
    cx: &Cx<'_, '_>,
    (notes, work): (&mut Notes<'_>, &mut Work<'_>),
    coasts: &[Coast],
    reach: Reach,
    steps: Vec<Step>,
    out: &mut Found,
) -> Result<(), DeriveError> {
    let caps = || {
        steps
            .iter()
            .flat_map(|s| match s {
                Step::Cut(_, _, _, pieces) => pieces.as_slice(),
                Step::Unbroken(..) => &[],
            })
            .filter_map(|p| match p {
                Piece::Mask(k, Some((cap, _))) => Some((*k, cap)),
                _ => None,
            })
    };
    let lines: Vec<[Option<Walk>; 3]> = caps().map(|(_, cap)| cap.lines()).collect();
    let windows: Vec<GridRect> = lines.iter().flatten().flatten().flat_map(|l| pieces(&l.iter().map(|&(p, _)| p).collect::<Vec<_>>())).collect();
    let crossed: BTreeSet<usize> = caps().map(|(k, _)| k).collect();
    let mut wholes = Vec::new();
    if !windows.is_empty() {
        for k in crossed {
            let Some(coast) = coasts.get(k) else { continue };
            if let Some(whole) = land::drawn_whole(cx, notes, work, coast.id)? {
                wholes.push((k, whole));
            }
        }
    }
    let far = Index::build(wholes.iter().map(|(k, w)| (*k, w.as_ref())), &windows, work)?;
    let mut lines = lines.into_iter();
    for step in steps {
        let (id, shape, End { source, near }, pieces) = match step {
            Step::Unbroken(id, source, why) => {
                if source { &mut out.sources } else { &mut out.unbroken }.push((id, why));
                continue;
            }
            Step::Cut(id, shape, end, pieces) => (id, shape, end, pieces),
        };
        let mut reason: Option<&'static str> = None;
        for piece in pieces {
            let (k, cap) = match piece {
                Piece::NoDirection if !near => continue,
                Piece::NoDirection => {
                    reason = reason.or(Some(if source { "the shore where it leaves has no direction" } else { "the coast at its mouth has no direction" }));
                    continue;
                }
                Piece::Mask(k, cap) => (k, cap),
            };
            let Some(coast) = coasts.get(k) else { continue };
            let made = match cap {
                None => None,
                Some((cap, slant)) => {
                    let mut ahead = [None, None, None];
                    for (slot, line) in ahead.iter_mut().zip(lines.next().into_iter().flatten()) {
                        if let Some(line) = line
                            && let Some(strike) = shore_ahead(coasts, &far, k, &line, work)?
                        {
                            let whole = wholes.iter().find(|(w, _)| *w == k).map(|(_, w)| w.as_ref());
                            *slot = Some(far_shore(&far, whole, strike, reach.all, work)?);
                        }
                    }
                    let (end, hatched) = cap.stop(ahead, reach);
                    let made = cap.make(end, cx);
                    // A far river's cap stopped short of the view cuts and says nothing here.
                    if !near && made.as_ref().is_some_and(|c| !c.outer().bounds().intersects(&cx.region)) {
                        continue;
                    }
                    if slant {
                        reason = reason.or(Some(if source {
                            "it leaves the shore too slantwise to be open all across: turn its end more squarely to the shore"
                        } else {
                            "it meets the shore too slantwise to be open all across: turn its end more squarely to the shore"
                        }));
                    } else if made.is_none() {
                        reason =
                            reason.or(Some(if source { "its cut would reach past the map's edge" } else { "its mouth's cut would reach past the map's edge" }));
                    } else if hatched {
                        reason = reason.or(Some(if source {
                            "the water where it leaves is so narrow that hatching lies across it: let it start where the water is wider"
                        } else {
                            "the water at its mouth is so narrow that hatching lies across it: let it end where the water is wider"
                        }));
                    }
                    made
                }
            };
            let (masks, n) = out.masks.entry(coast.id).or_default();
            masks.extend(shape.outline.polygons().iter().cloned());
            masks.extend(made);
            n[usize::from(source)].push(id);
        }
        if source { &mut out.sources } else { &mut out.unbroken }.extend(reason.map(|why| (id, why)));
    }
    Ok(())
}

/// The masks of every drawn river with an end at water near the view or with a cap that reaches
/// it, by the coast they cut (see the [module](self) docs).
pub(super) fn find(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>) -> Result<Found, DeriveError> {
    let mut out = Found { masks: BTreeMap::new(), unbroken: Vec::new(), sources: Vec::new() };
    let Some(looked) = water_reach(cx, notes) else { return Ok(out) };
    let near = grown(cx.region, (looked.all as i64).saturating_add(land::MARGIN));
    let rivers = at_water(cx, notes, work, near)?;
    // The land only when a mouth may cut it, so a list without one is worked out as before.
    if rivers.is_empty() {
        return Ok(out);
    }
    let bank = river_bank_mu(notes.colours.look) * Q;
    let reach = Reach { all: looked.all + bank + Q, water: looked.water.map(|w| w + bank + Q), ..looked };
    let seaward = SEAWARD_MU * Q;
    // Each river's path up from its mouth, and seaward of it.
    let paths: Vec<Option<Paths>> = rivers
        .iter()
        .map(|AtWater { shape: s, mouth: at_mouth, .. }| {
            let mouth = s.mouth.filter(|_| *at_mouth)?;
            let (m, d, _) = mouth;
            let first = *s.near_mouth.first()?;
            let out = GridPoint::new(to_grid(m[0] + d[0] * seaward)?, to_grid(m[1] + d[1] * seaward)?);
            Some((mouth, s.near_mouth.clone(), vec![first, out]))
        })
        .collect();
    let sources = rivers.iter().filter(|r| r.source.is_some()).map(|r| r.shape.near_source.iter().map(|&(p, _)| p).collect::<Vec<_>>());
    // Each end's windows along its path.
    let ends: Vec<Vec<GridRect>> = paths.iter().flatten().map(|(_, up, sea)| [pieces(up), pieces(sea)].concat()).chain(sources.map(|s| pieces(&s))).collect();
    let boxes: Vec<GridRect> = ends.iter().filter_map(|w| w.iter().copied().reduce(GridRect::union)).collect();
    let windows = ends.concat();
    let Some(coasts) = land::coasts_at(cx, notes, work, &boxes)? else { return Ok(out) };
    // No window: no path at all, so no source at water either (a source's path has its point).
    if windows.is_empty() {
        out.unbroken.extend(rivers.iter().filter(|r| r.near).map(|r| (r.id, "its mouth has no width")));
        return Ok(out);
    }
    let index = Index::build(coasts.iter().enumerate().map(|(k, c)| (k, c.region.as_ref())), &windows, work)?;
    let mut steps = Vec::new();
    // Of a river away from the view, only a cap that reaches the view counts.
    let counts = |step: &Step, near: bool| match step {
        Step::Unbroken(..) => near,
        Step::Cut(_, _, end, pieces) => end.near || reaches(pieces, cx),
    };
    let mut deep: Vec<&AtWater> = Vec::new();
    for (river, path) in rivers.iter().zip(paths) {
        let AtWater { id, shape, mouth: at_mouth, source, near, .. } = river;
        let mut take = |step: Step| {
            if counts(&step, *near) {
                steps.push(step);
            }
        };
        // A river that leaves water: its centreline walked down from the source, crossing only
        // the coasts of the water its source names (any land's for the sea, else that region's),
        // cut across its width at each.
        if let Some(left) = *source {
            let path: Vec<GridPoint> = shape.near_source.iter().map(|&(p, _)| p).collect();
            let within = 2.0 * shape.mouth.map_or(0.0, |m| m.2) + reach.all;
            let named = |k: usize| coasts.get(k).is_some_and(|c| if left == LineEnd::Coast { c.land } else { left == LineEnd::Joins(c.id) });
            let found = hits(&path, &index, named, within, work)?;
            let found: Vec<(Hit, MouthAt)> = found.into_iter().filter_map(|h| out_of(&shape.near_source, h.along).map(|(d, w)| (h, (h.c, d, w)))).collect();
            if found.is_empty() {
                take(Step::Unbroken(*id, true, "it starts short of the shore: move its end into the water, or join it to the lake"));
            } else {
                take(Step::Cut(*id, Arc::clone(shape), End { source: true, near: *near }, plan(&coasts, &index, (found, true), (bank, reach), work)?));
            }
        }
        if !*at_mouth {
            continue;
        }
        let Some((mouth, up, sea)) = path else {
            take(Step::Unbroken(*id, false, "its mouth has no width"));
            continue;
        };
        let within = 2.0 * mouth.2 + reach.all;
        let mut found = hits(&up, &index, |_| true, within, work)?;
        if found.is_empty() {
            // Only past a rough edge's bulge: a mouth outside a land region's stored outline but
            // inside its drawn one; only as far as that edge strays, and only that region's coast.
            let holders = bulges(cx, &coasts, mouth.0, work)?;
            if let Some(amp) = holders.iter().filter_map(|&k| coasts.get(k)).map(|c| c.amp).reduce(f64::max) {
                let (m, d, _) = mouth;
                let far = (2.0 * amp + reach.all).min(seaward);
                let end = to_grid(m[0] + d[0] * far).zip(to_grid(m[1] + d[1] * far)).map(|(x, y)| GridPoint::new(x, y));
                if let (Some(first), Some(end)) = (sea.first().copied(), end) {
                    found = hits(&[first, end], &index, |_| true, within, work)?;
                    found.retain(|h| holders.contains(&h.coast));
                }
            }
        }
        if found.is_empty() {
            deep.push(river);
            continue;
        }
        let found = found.into_iter().map(|h| (h, mouth)).collect();
        take(Step::Cut(*id, Arc::clone(shape), End { source: false, near: *near }, plan(&coasts, &index, (found, false), (bank, reach), work)?));
    }
    // Those that crossed no coast near their mouths: deep in their water, or short of it.
    let mut wet = Vec::new();
    for river in deep {
        let far: Vec<(GridPoint, f64)> = river.shape.middle.iter().skip(river.shape.near_mouth.len().saturating_sub(1)).copied().collect();
        if far.len() > 1 && in_its_water(cx, river, work)? {
            wet.push((river, far));
        } else if river.near {
            steps.push(Step::Unbroken(river.id, false, SHORT));
        }
    }
    if wet.is_empty() {
        make(cx, (notes, work), &coasts, reach, steps, &mut out)?;
        return Ok(out);
    }
    let windows: Vec<Vec<GridRect>> = wet.iter().map(|(_, far)| pieces(&far.iter().map(|f| f.0).collect::<Vec<_>>())).collect();
    let boxes: Vec<GridRect> = windows.iter().filter_map(|w| w.iter().copied().reduce(GridRect::union)).collect();
    let mut all = coasts.to_vec();
    let from = all.len();
    all.extend(land::coasts_at(cx, notes, work, &boxes)?.iter().flat_map(|c| c.iter().cloned()));
    let index = Index::build(all.iter().enumerate().skip(from).map(|(k, c)| (k, c.region.as_ref())), &windows.concat(), work)?;
    for (river, far) in wet {
        let path: Vec<GridPoint> = far.iter().map(|f| f.0).collect();
        let within = 2.0 * far.first().map_or(0.0, |f| f.1) + reach.all;
        let found = hits(&path, &index, |_| true, within, work)?;
        let found: Vec<(Hit, MouthAt)> = found.into_iter().filter_map(|h| out_of(&far, h.along).map(|(d, w)| (h, (h.c, d, w)))).collect();
        let step = if found.is_empty() {
            Step::Unbroken(river.id, false, SHORT)
        } else {
            let end = End { source: false, near: river.near };
            Step::Cut(river.id, Arc::clone(&river.shape), end, plan(&all, &index, (found, true), (bank, reach), work)?)
        };
        if counts(&step, river.near) {
            steps.push(step);
        }
    }
    make(cx, (notes, work), &all, reach, steps, &mut out)?;
    Ok(out)
}

/// What is said of a mouth that meets no shore.
const SHORT: &str = "it ends short of the shore: move its end into the water, or join it to the lake";

/// Whether the mouth of `river` lies in the water it names: in the lake, or for the sea in no land region. Reads each region's stored
/// rings once, charged.
fn in_its_water(cx: &Cx<'_, '_>, river: &AtWater, work: &mut Work<'_>) -> Result<bool, DeriveError> {
    let Some((m, _, _)) = river.shape.mouth else { return Ok(false) };
    let at = GridPoint::new(m[0] as i64, m[1] as i64);
    let holds = |id: ObjectId, work: &mut Work<'_>| -> Result<bool, DeriveError> {
        let Some(Payload::Painted { kind: PaintedKind::Region, painted }) = cx.map.object(id).map(|o| o.payload()) else { return Ok(false) };
        if !painted.outline.bounds().is_some_and(|b| b.contains(at)) {
            return Ok(false);
        }
        work.spend(steps(painted.outline.vertex_count()))?;
        Ok(winding(painted.outline.rings().flat_map(|r| r.edges()), m) != 0)
    };
    match river.end {
        LineEnd::Joins(lake) => holds(lake, work),
        LineEnd::Free => Ok(false),
        LineEnd::Coast => {
            for id in land::land_regions(cx) {
                if holds(id, work)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
    }
}
