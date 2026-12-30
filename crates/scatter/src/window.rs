//! Re-deriving a fill in a window (R5 AD1c): the plan [`crate::rederive`] gives for the whole
//! fill, worked out only where it can differ from what the fill holds.
//!
//! **What it assumes.** The fill as it stands is what deriving it whole gives (*settled*: whole
//! re-derivation would change nothing), and the edit changed what it reads only near `dirty`: the
//! mask (land and the shapes kept off) within [`Dirty::mask`], and the fill's own instances (added,
//! changed or removed, old and new places and slots) within [`Dirty::near`]. Its area and
//! parameters are unchanged.
//!
//! **Why the window gives the whole plan.**
//!
//! 1. *Fresh places.* A candidate's fate reads the mask within its footprint (at most
//!    [`crate::MAX_FOOTPRINT_SPACINGS`] spacings) and, through the conflict rounds, the candidates
//!    within `2 · ROUNDS` spacings ([`crate::LOCALITY_SPACINGS`]), so a candidate farther than
//!    [`crate::MASK_LOCALITY_SPACINGS`] spacings (and a quantum) from the mask's change has the
//!    fate it had. The window starts as the lattice cells within that distance of `mask` (clipped
//!    to the fill grown by a cell: no fresh place lies past it), and the cells one cell around
//!    `near` (not clipped: an instance changed far outside the fill still has its slot decided).
//! 2. *Fresh places are worked out exactly* for the window's cells: each of its rectangles is
//!    filled over itself and `2 · ROUNDS` cells more (the rounds read the 3 × 3 cells around a
//!    candidate, one ring of cells per half-round), with the mask read for that grid and the
//!    largest footprint ([`Shapes`], [`crate::Clip`]); what lies in the rectangle is kept.
//! 3. *Obstacles.* [`crate::rederive`] decides each slot from its fresh place, its instance and the
//!    obstacles within the spacing of that place: instances kept somewhere other than their fresh
//!    place (pinned or moved elsewhere, orphaned, held, a second instance of a slot kept for its
//!    override). Only an instance changed by hand (any override but a tombstone; a locked one is
//!    given as pinned) can be one: in a settled fill every other instance stands on its fresh
//!    place, and after re-deriving every other one stands on its fresh place or is removed. Call
//!    those *possible obstacles*. An obstacle blocks a place within the spacing, so only from the
//!    cell it stands in or one next to it.
//! 4. *What may stand differently.* A possible obstacle's status reads its own fresh place and,
//!    for one that can be held (scaled or swapped, not moved or pinned), the obstacles near its
//!    fresh place. So a status can differ between the fill as it was and as the whole plan leaves
//!    it only for the possible obstacles whose slot is in the start, and then, to a fixed point,
//!    for the ones that can be held whose slot lies within a cell of where one of those stands
//!    (`changing`). The held instances are the least fixed point of a monotone rule; outside this
//!    set the rule reads only what is outside it, so iterating it from nothing gives the same
//!    steps before and after, and the same held instances there.
//! 5. *Closed.* The window grows to a fixed point of: (a) a possible obstacle standing in a cell
//!    of the window or next to one has its slot in the window, so every obstacle a window slot can
//!    meet is decided in the window; (b) an instance that may stand differently stands in a cell
//!    whose neighbours are all in the window, else the window grows by one radius
//!    ([`crate::MASK_LOCALITY_SPACINGS`] cells) around it; (c) its slot is in the window (implied
//!    by (b) and the spread, down from a slot in the start: kept as a shortcut that saves a round).
//!    By (b), nothing whose status may differ can block or unblock a place outside the window; by
//!    (a), nothing outside decides anything in it. So every slot outside the window keeps its
//!    decision, which in a settled fill is "keep as it is", and every slot in it gets the whole
//!    plan's.
//!
//! **Fallback.** After [`MAX_GROWTHS`] growths, when the window's grids span at least as many cells as the
//! whole fill's, or when the closing loop below has scanned more than [`MAX_RECTS`] passes over
//! the instances (its [`Counters::scanned`] counted from the loop's start), the caller derives
//! the whole fill instead ([`Within::Whole`], with [`Fallback::Growths`], [`Fallback::Cost`] or
//! [`Fallback::Scans`]).
//! An adding round adds a slot cell outside the window, so there are at most as many adding
//! rounds as instances, but each round rescans every rectangle of the window across the
//! instances: bounding the loop's total scans keeps its work linear in the instances, and
//! falling back sooner never changes the plan, only where it is worked out. Every rule reads
//! only the fill's instances and `dirty`, in a fixed order (sorted cells and rectangles), so every
//! machine takes the same path. The scans of the instances walk indexes of them, so each costs at
//! most the instances in its index, however far its rectangle reaches ([`Counters::scanned`]).

use std::collections::BTreeMap;

use fantasymapcraft_base::{Limits, Mu, Parallel};
use fantasymapcraft_doc::{FillArea, PlacementOverrides, SlotKey};
use fantasymapcraft_geom::{GridPoint, GridRect};

use crate::fill::{Grid, Ground, Loops, checked, place, reach_rows};
use crate::shape::Edges;
use crate::{Existing, MASK_LOCALITY_SPACINGS, Placed, ROUNDS, Rederived, ScatterBudget, ScatterError, Scattered, Stand, rederive};

/// Growths of the window before re-deriving falls back to the whole fill.
pub const MAX_GROWTHS: u32 = 4;
/// The most rectangles a window is held as; past it runs of them are merged.
pub const MAX_RECTS: usize = 64;

/// Where an edit changed what a fill reads (see the [module](self) docs), in quanta.
#[derive(Clone, Copy, Debug, Default)]
pub struct Dirty<'a> {
    /// Where the mask changed: land, or a shape kept off.
    pub mask: &'a [GridRect],
    /// Where the fill's own instances changed: their old and new places and their slots' cells.
    pub near: &'a [GridRect],
}

/// The mask read for one grid of a window: the land kept to (when the fill keeps to some), and
/// each shape kept off, each as closed loops read by their non-zero winding ([`crate::Clip`]).
#[derive(Clone, Debug, Default)]
pub struct Shapes {
    pub land: Option<Vec<Vec<GridPoint>>>,
    pub avoid: Vec<Vec<Vec<GridPoint>>>,
    /// The symbols others placed that matter there, the ground of each as a loop.
    pub stands: Vec<Stand>,
    /// Those of [`crate::Mask::hulls`] that come into it, whole.
    pub hulls: Vec<Vec<GridPoint>>,
}

/// A settled fill (see the [module](self) docs): its area, its mix items' footprints at scale one
/// (as [`crate::fill`] takes them) and every instance it has.
#[derive(Clone, Copy, Debug)]
pub struct Settled<'a> {
    pub area: &'a FillArea,
    pub footprints: &'a [Mu],
    pub existing: &'a [Existing],
}

/// What a windowed re-derivation read and did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    /// Lattice cells filled, margins included.
    pub cells: u64,
    /// Instances matched.
    pub matched: u64,
    /// Times the window grew.
    pub growths: u32,
    /// Grids filled (one mask read each).
    pub grids: u64,
    /// The window's rectangles compared and merged.
    pub merging: u64,
    /// The window's scans of its indexes of the fill's instances: one for each scan, and one for
    /// every index entry a scan steps to, whether it keeps it or skips past it. A scan steps to each
    /// entry of its index at most once, however far its rectangle reaches.
    pub scanned: u64,
}

/// Why a window was given up for the whole fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// It grew [`MAX_GROWTHS`] times and still needed more.
    Growths,
    /// Its grids span at least as many cells as the whole fill's.
    Cost,
    /// Its closing loop scanned more than [`MAX_RECTS`] passes over the instances.
    Scans,
}

/// A windowed re-derivation's result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Within {
    /// The whole fill's plan, worked out in the window: `keep` lists only what the window
    /// matched; every other instance is kept as it is.
    Local { plan: Rederived, counters: Counters, window: Vec<GridRect> },
    /// The window could not be closed: derive the whole fill.
    Whole { counters: Counters, why: Fallback },
}

/// A rectangle of cells, inclusive.
type Cells = Grid;

fn around(c: (i64, i64), r: i64) -> Cells {
    Cells { x0: c.0.saturating_sub(r), y0: c.1.saturating_sub(r), x1: c.0.saturating_add(r), y1: c.1.saturating_add(r) }
}

fn meets(a: &Cells, b: &Cells) -> bool {
    a.x0 <= b.x1.saturating_add(1) && b.x0 <= a.x1.saturating_add(1) && a.y0 <= b.y1.saturating_add(1) && b.y0 <= a.y1.saturating_add(1)
}

fn join(a: &Cells, b: &Cells) -> Cells {
    Cells { x0: a.x0.min(b.x0), y0: a.y0.min(b.y0), x1: a.x1.max(b.x1), y1: a.y1.max(b.y1) }
}

/// `rects` merged where they meet or touch, sorted, in at most [`MAX_RECTS`] comparisons per
/// rectangle and pass (a sweep by left edge), charged to `work`. Past `4 · MAX_RECTS` inputs they are
/// taken as their bounds; past [`MAX_RECTS`] after merging, as the bounds of runs of
/// [`MAX_RECTS`]-th parts of them in order, merged again.
fn normalized(mut rects: Vec<Cells>, work: &mut u64) -> Vec<Cells> {
    let bounds = |v: &[Cells]| v.iter().skip(1).fold(v.first().copied(), |acc, r| acc.map(|a| join(&a, r)));
    *work = work.saturating_add(rects.len() as u64);
    if rects.len() > 4 * MAX_RECTS {
        return bounds(&rects).into_iter().collect();
    }
    loop {
        rects.sort();
        rects.dedup();
        // One sweep: each rectangle merged into the first earlier one it meets, by left edge.
        let mut out: Vec<Cells> = Vec::with_capacity(rects.len());
        let mut merged = false;
        for r in rects {
            *work = work.saturating_add(out.len().min(MAX_RECTS) as u64 + 1);
            // Among the last [`MAX_RECTS`] kept: a merge missed leaves two that overlap, which only
            // costs cells, never a cell of the window.
            match out.iter_mut().rev().take(MAX_RECTS).find(|o| meets(o, &r)) {
                Some(o) => {
                    *o = join(o, &r);
                    merged = true;
                }
                None => out.push(r),
            }
        }
        rects = out;
        if merged {
            continue;
        }
        if rects.len() <= MAX_RECTS {
            return rects;
        }
        let per = rects.len().div_ceil(MAX_RECTS);
        rects = rects.chunks(per).filter_map(bounds).collect();
    }
}

fn holds(rects: &[Cells], c: (i64, i64)) -> bool {
    rects.iter().any(|r| r.x0 <= c.0 && c.0 <= r.x1 && r.y0 <= c.1 && c.1 <= r.y1)
}

/// Whether the cell `c` and every cell next to it are in `rects`.
fn holds_around(rects: &[Cells], c: (i64, i64)) -> bool {
    (-1..=1).all(|dx| (-1..=1).all(|dy| holds(rects, (c.0 + dx, c.1 + dy))))
}

fn overridden(p: &PlacementOverrides) -> bool {
    p.any()
}

/// Cells keyed `(y, x)`, so a row of a rectangle is one range.
type ByCell = BTreeMap<(i64, i64), Vec<usize>>;

/// The entries of `index` in `r`'s cells, in index order. It walks the index, not the rows: past
/// an entry right of `r` it skips to the next row's left edge, so it steps at most once per entry
/// in `r` and twice per row of the index that `r`'s rows hold, never over an empty row. Every
/// step, and the scan itself, is charged to `scanned`.
fn in_cells(index: &ByCell, r: &Cells, scanned: &mut u64) -> Vec<usize> {
    let mut out = Vec::new();
    *scanned = scanned.saturating_add(1);
    if r.y0 > r.y1 || r.x0 > r.x1 {
        return out;
    }
    let (end, mut from) = ((r.y1, r.x1), (r.y0, r.x0));
    while from <= end {
        let Some((&(y, x), v)) = index.range(from..=end).next() else { break };
        *scanned = scanned.saturating_add(1);
        let next_row = || y.checked_add(1).map(|y| (y, r.x0));
        let next = if x < r.x0 {
            Some((y, r.x0))
        } else if x > r.x1 {
            next_row()
        } else {
            out.extend_from_slice(v);
            x.checked_add(1).map(|x| (y, x)).or_else(next_row)
        };
        match next {
            Some(n) => from = n,
            None => break,
        }
    }
    out
}

/// The plan of re-deriving `fill` (its area unchanged, settled), after an
/// edit that changed what it reads only within `dirty` (see the [module](self) docs). `shapes`
/// reads the mask for a window in quanta: exact inside it, its edges within a quantum of it the
/// mask's own. Its errors, and `scatter`'s, are the caller's.
pub fn rederive_within<E: From<ScatterError>>(
    fill: Settled<'_>,
    dirty: Dirty<'_>,
    limits: &Limits,
    budget: &ScatterBudget,
    parallel: &dyn Parallel,
    shapes: &mut dyn FnMut(GridRect) -> Result<Shapes, E>,
) -> Result<Within, E> {
    let Settled { area, footprints, existing } = fill;
    let p = checked(area, footprints, limits)?;
    let s = p.spacing;
    let mut counters = Counters::default();
    let Some(bounds) = area.shape.bounds() else {
        return Ok(Within::Whole { counters, why: Fallback::Cost });
    };
    let whole = Grid::of(bounds, s);
    let cell = |q: GridPoint| (q.x.div_euclid(s), q.y.div_euclid(s));
    let slot_cell = |k: SlotKey| (i64::from(k.cell[0]), i64::from(k.cell[1]));

    // The two indexes: every instance by its slot's cell; the possible obstacles by the cell they
    // stand in, and by their slot's.
    let (mut by_slot, mut obstacles_at, mut obstacles_of) = (ByCell::new(), ByCell::new(), ByCell::new());
    for (i, e) in existing.iter().enumerate() {
        let (sx, sy) = slot_cell(e.slot);
        by_slot.entry((sy, sx)).or_default().push(i);
        if overridden(&e.placement) && !e.placement.tombstone {
            let (px, py) = cell(e.xform.point());
            obstacles_at.entry((py, px)).or_default().push(i);
            obstacles_of.entry((sy, sx)).or_default().push(i);
        }
    }

    // The start: cells within the mask's locality radius (and a quantum) of the mask's change, and
    // one cell around the instances' changes.
    let radius = (MASK_LOCALITY_SPACINGS * s as f64 + 1.0).ceil() as i64;
    let grown = |r: &GridRect, by: i64| {
        Grid::of(
            GridRect::new(
                GridPoint::new(r.min().x.saturating_sub(by), r.min().y.saturating_sub(by)),
                GridPoint::new(r.max().x.saturating_add(by), r.max().y.saturating_add(by)),
            ),
            s,
        )
    };
    // The mask's rectangles are clipped to the whole fill grown by one cell: a mask change reads
    // only fresh places, and cells past one cell outside the fill hold none before or after it,
    // nor a slot whose status it can change (such a slot has no fresh place either way). The
    // instances' rectangles are not: an instance changed there (an orphan whose override was
    // reset, say) needs its own slot decided however far outside the fill it lies. The scans walk
    // their indexes, not the rows, so a scan of any rectangle costs at most the instances in its
    // index.
    let clipped = |r: Cells| -> Option<Cells> {
        let g = Cells {
            x0: r.x0.max(whole.x0.saturating_sub(1)),
            y0: r.y0.max(whole.y0.saturating_sub(1)),
            x1: r.x1.min(whole.x1.saturating_add(1)),
            y1: r.y1.min(whole.y1.saturating_add(1)),
        };
        (g.x0 <= g.x1 && g.y0 <= g.y1).then_some(g)
    };
    let start: Vec<Cells> = dirty.mask.iter().map(|r| grown(r, radius)).filter_map(clipped).chain(dirty.near.iter().map(|r| grown(r, s))).collect();
    let mut window = normalized(start, &mut counters.merging);
    // What may stand differently as an obstacle: a possible obstacle whose slot is in the start
    // (its fresh place may move), then, to a fixed point, an instance changed by hand that stands
    // on its fresh place and may be held there (scaled or swapped, not moved or pinned) whose slot
    // lies within a cell of one of them (an obstacle that blocks its fresh place stands there).
    let hand = |p: &PlacementOverrides| (p.scaled || p.variant) && !p.moved && !p.pinned && !p.tombstone;
    let mut hands = ByCell::new();
    for (i, e) in existing.iter().enumerate() {
        if hand(&e.placement) {
            let (sx, sy) = slot_cell(e.slot);
            hands.entry((sy, sx)).or_default().push(i);
        }
    }
    let mut changing = vec![false; existing.len()];
    let mut work: Vec<usize> = Vec::new();
    for r in &window {
        work.extend(in_cells(&obstacles_of, r, &mut counters.scanned));
    }
    for &i in &work {
        if let Some(c) = changing.get_mut(i) {
            *c = true;
        }
    }
    while let Some(i) = work.pop() {
        let Some(e) = existing.get(i) else { continue };
        for j in in_cells(&hands, &around(cell(e.xform.point()), 1), &mut counters.scanned) {
            if let Some(c) = changing.get_mut(j)
                && !*c
            {
                *c = true;
                work.push(j);
            }
        }
    }
    let changing: Vec<usize> = changing.iter().enumerate().filter(|(_, c)| **c).map(|(i, _)| i).collect();
    let growth = MASK_LOCALITY_SPACINGS as i64;
    let margin = 2 * i64::from(ROUNDS);
    let grid_of = |r: &Cells| -> Option<Cells> {
        let g = Cells {
            x0: r.x0.saturating_sub(margin).max(whole.x0),
            y0: r.y0.saturating_sub(margin).max(whole.y0),
            x1: r.x1.saturating_add(margin).min(whole.x1),
            y1: r.y1.saturating_add(margin).min(whole.y1),
        };
        (g.x0 <= g.x1 && g.y0 <= g.y1 && r.x0 <= whole.x1 && whole.x0 <= r.x1 && r.y0 <= whole.y1 && whole.y0 <= r.y1).then_some(g)
    };
    let cost = |w: &[Cells]| w.iter().filter_map(grid_of).map(|g| g.cells()).fold(0u64, u64::saturating_add);
    // The closing loop's scan budget (see the module docs): at most [`MAX_RECTS`] passes over
    // the instances, counted from here. Past it the loop falls back exactly as past
    // [`MAX_GROWTHS`] growths (as [`Fallback::Scans`]), checked at a round's start so a round that closes the window
    // still closes it.
    let scan_budget = (MAX_RECTS as u64).saturating_mul((existing.len() as u64).saturating_add(1));
    let loop_scanned = counters.scanned;
    loop {
        // Once the grids cost a whole fill, closing the window cannot save any work.
        if cost(&window) >= whole.cells() {
            return Ok(Within::Whole { counters, why: Fallback::Cost });
        }
        if counters.scanned.saturating_sub(loop_scanned) > scan_budget {
            return Ok(Within::Whole { counters, why: Fallback::Scans });
        }
        let mut add: Vec<Cells> = Vec::new();
        let mut grow: Vec<Cells> = Vec::new();
        // (a) A possible obstacle standing in or next to the window has its slot in it.
        for r in &window {
            let near = Cells { x0: r.x0.saturating_sub(1), y0: r.y0.saturating_sub(1), x1: r.x1.saturating_add(1), y1: r.y1.saturating_add(1) };
            for i in in_cells(&obstacles_at, &near, &mut counters.scanned) {
                let Some(e) = existing.get(i) else { continue };
                let c = slot_cell(e.slot);
                if !holds(&window, c) {
                    add.push(around(c, 0));
                }
            }
        }
        for &i in &changing {
            let Some(e) = existing.get(i) else { continue };
            let c = slot_cell(e.slot);
            if !holds(&window, c) {
                // (c) What may stand differently is decided in the window.
                add.push(around(c, 0));
            } else if !holds_around(&window, cell(e.xform.point())) {
                // (b) and it stands well inside it.
                grow.push(around(cell(e.xform.point()), growth));
            }
        }
        if add.is_empty() && grow.is_empty() {
            break;
        }
        if !grow.is_empty() {
            counters.growths += 1;
            if counters.growths > MAX_GROWTHS {
                return Ok(Within::Whole { counters, why: Fallback::Growths });
            }
        }
        window.extend(add);
        window.extend(grow);
        window = normalized(window, &mut counters.merging);
        if cost(&window) >= whole.cells() {
            return Ok(Within::Whole { counters, why: Fallback::Cost });
        }
    }
    if cost(&window) >= whole.cells() {
        return Ok(Within::Whole { counters, why: Fallback::Cost });
    }

    // Fresh places in the window, each rectangle filled with its margin.
    let reach = p.reach();
    let pad = reach.ceil() as i64 + 2;
    let mut fresh: BTreeMap<SlotKey, Placed> = BTreeMap::new();
    for r in &window {
        let Some(g) = grid_of(r) else { continue };
        let at = g.quanta(s);
        let read = GridRect::new(
            GridPoint::new(at.min().x.saturating_sub(pad), at.min().y.saturating_sub(pad)),
            GridPoint::new(at.max().x.saturating_add(pad), at.max().y.saturating_add(pad)),
        );
        let got = shapes(read)?;
        let land: Option<Vec<&[GridPoint]>> = got.land.as_ref().map(|l| l.iter().map(Vec::as_slice).collect());
        let avoid: Vec<Vec<&[GridPoint]>> = got.avoid.iter().map(|a| a.iter().map(Vec::as_slice).collect()).collect();
        let ground = Ground::of_loops(
            Loops { land: land.as_deref(), avoid: &avoid, stands: &got.stands, keep_on_land: area.keep_on_land },
            &got.hulls,
            at,
            reach,
            s,
            budget.cells() + reach_rows(),
            budget,
        )?;
        let shape = Edges::new(&area.shape, at, s, budget.cells(), budget.inserts())?;
        let placed = place(&p, bounds, &shape, (&ground, None), g, budget, parallel)?.placed;
        counters.cells = counters.cells.saturating_add(g.cells());
        counters.grids += 1;
        for q in placed {
            if holds(std::slice::from_ref(r), slot_cell(q.slot)) {
                fresh.insert(q.slot, q);
            }
        }
    }
    let mut placed: Vec<Placed> = fresh.into_values().collect();
    placed.sort_by_key(|a| (a.xform.y, a.xform.x, a.slot));
    if placed.len() > budget.instances() {
        return Err(ScatterError::TooManyInstances { needed: placed.len(), max: budget.instances() }.into());
    }
    // The window's instances: those whose slot is in it.
    let mut mine: Vec<usize> = Vec::new();
    for r in &window {
        mine.extend(in_cells(&by_slot, r, &mut counters.scanned));
    }
    mine.sort_unstable();
    mine.dedup();
    let subset: Vec<Existing> = mine.iter().filter_map(|&i| existing.get(i).cloned()).collect();
    counters.matched = subset.len() as u64;
    let plan = rederive(&Scattered { placed, ..Scattered::default() }, &subset, Mu(area.spacing_mu), budget)?;
    Ok(Within::Local { plan, counters, window: window.iter().map(|r| r.quanta(s)).collect() })
}
