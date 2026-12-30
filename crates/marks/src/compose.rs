//! Mark composition in a tile (CONCEPT §2.5 "Marks: visible contribution", B.4, D24).
//!
//! A mark group's entries, in stack order, each give either ink (an `Add` ribbon's per-level
//! shapes in the tile, [`crate::ink_shapes`]) or an eraser (a `Remove` entry's body: a ribbon's
//! [`fantasymapcraft_brush::ribbon_body`] or a polygon entry's polygon). A gesture stored as linked parts is one
//! entry with one body and one set of ink shapes (B.4), so it is given once.
//!
//! 1. **Erasure first.** Ink entry `k` keeps `S'_k,i = S_k,i − ⋃ { body(E_j) : E_j erases, j > k }`:
//!    an eraser takes away only ink below it in the stack, never later ink. The difference is one
//!    boolean of the ink against the erasers' **whole** bodies together (their polygons as one
//!    operand: the nonzero rule makes it their union), so no intermediate result is rounded to the
//!    grid: neither a union of erasers nor an eraser clipped to the tile, either of which would
//!    move an eraser's edge inside the tile by up to a quantum and change where it cuts the ink.
//!    So the result is `S_k,i − E` for the erasers' own bodies, whatever the tile window. An
//!    eraser whose bounds miss the tile, or miss the ink's (its silhouette's and levels'), is
//!    left out of that ink's operand (it would take nothing), and when none above reaches it the
//!    ink is kept as it is, without the boolean. So an eraser's presence changes no ink its
//!    bounds miss, not even by the rounding of where it crosses another eraser, which is what
//!    lets a deletion stay local (3.). The cost is the whole bodies of the erasers that reach the ink, per ink entry; those
//!    that miss the tile cost nothing, in the work or in the budget.
//! 2. **Then compose.** A `Layer` entry gives one path per level with the level's tone, in stack
//!    order, lowest level first (ink builds up where strokes cross). A maximal run of consecutive
//!    `Unite` entries with the same brush, the same colour role and the same level ladder gives,
//!    per level, one path: the union of their `S'_k,i`, a canonical region (outer rings
//!    counter-clockwise, holes clockwise, the nonzero rule). Anything else between two `Unite`
//!    entries, an eraser included, ends the run, so uniting never reorders the stack.
//! 3. **Deleting an entry** (D66: marks are erased and deleted, under later ones too; not
//!    restyled, reordered or cut yet), [`delete_entry`], gives what composing the stack rebuilt
//!    without it gives, from the [`Composition`] that kept every ink entry's `S'_k,i`: a deleted
//!    eraser's body bounds the ink computed again (only ink below it that the body reaches), and
//!    a deleted mark only its own run; the other runs' paths are kept. Ink changes only inside
//!    the deleted entry's body (its silhouette, for a mark), but for the grid's rounding where
//!    that body's edges crossed the ink's, and for two `Unite` runs the deletion joins.
//!
//! Every boolean goes through `geom::boolean`, which checks its budget before its sweep; the sum
//! of the input vertices (the ink and the erasers that reach the tile) is checked against the
//! budget before the first one.

use std::ops::Range;

use fantasymapcraft_base::Limits;
use fantasymapcraft_brush_model::recipe::Compose;
use fantasymapcraft_brush_model::{BrushModelError, BrushRef};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GeomError, GridRect, MultiPolygon, boolean};

use crate::dry::InkShapes;
use crate::tile::TileKey;
use fantasymapcraft_brush::BrushError;

/// One entry of a mark group as composition reads it, in a tile.
#[derive(Clone, Copy, Debug)]
pub enum MarkEntry<'a, R> {
    /// An `Add` ribbon's ink in the tile.
    Ink { shapes: &'a InkShapes, compose: Compose, brush: &'a BrushRef, role: R },
    /// A `Remove` entry's body, anywhere: it is used only in tiles its bounds reach, and then
    /// subtracted whole (never clipped to the tile first, so its edges are not rounded twice).
    Erase { body: &'a MultiPolygon },
}

/// One path to draw, in order.
#[derive(Clone, Debug, PartialEq)]
pub struct InkPath<R> {
    /// The entries it comes from: one for `Layer`, the run for `Unite`.
    pub entries: Range<usize>,
    /// The level's index in the ladder, lowest first.
    pub level: usize,
    pub tone: f64,
    pub role: R,
    pub shape: MultiPolygon,
}

fn same_ladder(a: &InkShapes, b: &InkShapes) -> bool {
    a.levels.len() == b.levels.len()
        && a.levels
            .iter()
            .zip(&b.levels)
            .all(|(x, y)| x.level.value.to_bits() == y.level.value.to_bits() && x.level.strict == y.level.strict && x.tone.to_bits() == y.tone.to_bits())
}

fn vertices(region: &MultiPolygon) -> usize {
    region.rings().map(|r| r.points().len()).sum()
}

/// The bounds of an ink entry's shapes: its silhouette's and every level's together, so a level
/// that lies outside its silhouette (shapes built by hand) is still erased.
fn ink_bounds(shapes: &InkShapes) -> Option<GridRect> {
    shapes.levels.iter().filter_map(|l| l.shape.bounds()).fold(shapes.silhouette.bounds(), |acc, b| Some(acc.map_or(b, |a| a.union(b))))
}

/// A mark group's composition, with what editing it needs: every ink entry's kept shapes, `S'_k,i`
/// (see the [module](self) docs), beside the paths drawn from them.
#[derive(Clone, Debug, PartialEq)]
pub struct Composition<R> {
    /// Per entry, in stack order: an ink entry's kept shape per level; `None` for an eraser.
    kept: Vec<Option<Vec<MultiPolygon>>>,
    /// The paths to draw, in order.
    pub paths: Vec<InkPath<R>>,
}

/// What deleting an entry composed again; everything else was kept as it was.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recomposed {
    /// The ink entries whose kept shapes were computed again (by their index in the stack without
    /// the deleted entry): those below a deleted eraser whose ink its body's bounds reach.
    pub entries: Vec<usize>,
    /// The runs whose paths were composed again (by the same indices): those holding such an
    /// entry, those the deleted mark was in, and a run two runs joined into.
    pub runs: Vec<Range<usize>>,
}

/// The composed paths of a mark group's entries in `tile` (see the [module](self) docs).
pub fn compose_tile<R: Clone + PartialEq>(
    entries: &[MarkEntry<'_, R>],
    tile: TileKey,
    limits: &Limits,
    budget: &BooleanBudget,
) -> Result<Vec<InkPath<R>>, BrushError> {
    let rect = tile.rect().ok_or(BrushError::Geom(GeomError::NotOnGrid))?;
    compose_in(entries, rect, limits, budget)
}

/// The composed paths of a mark group's entries whose ink was computed over `rect` (a rectangle
/// of tiles, [`crate::ink_shapes_in`], or the whole of a sealed group's ink): the same rules as
/// [`compose_tile`], with `rect` deciding which erasers reach the ink.
pub fn compose_in<R: Clone + PartialEq>(
    entries: &[MarkEntry<'_, R>],
    rect: GridRect,
    limits: &Limits,
    budget: &BooleanBudget,
) -> Result<Vec<InkPath<R>>, BrushError> {
    Ok(composition_in(entries, rect, limits, budget)?.paths)
}

/// [`compose_in`] with the kept shapes, for [`delete_entry`].
pub fn composition_in<R: Clone + PartialEq>(
    entries: &[MarkEntry<'_, R>],
    rect: GridRect,
    limits: &Limits,
    budget: &BooleanBudget,
) -> Result<Composition<R>, BrushError> {
    check_budget(entries, rect, budget)?;
    let mut kept = Vec::with_capacity(entries.len());
    for k in 0..entries.len() {
        kept.push(kept_of(entries, k, rect, limits, budget)?);
    }
    let mut paths = Vec::new();
    for run in runs(entries) {
        run_paths(entries, &kept, run, limits, budget, &mut paths)?;
    }
    Ok(Composition { kept, paths })
}

/// The composition of `entries` without the one at `index`, from `composition`, theirs over
/// `rect` ([`composition_in`]): equal to composing the stack rebuilt without it, with only the
/// entries and runs its body reaches computed again (D66: an ink mark is erased or deleted, under
/// later ones too). A reached entry is computed again whole, against every eraser left above it.
///
/// - A deleted **eraser** gives back the ink it took: the ink entries below it whose shapes its
///   body's bounds reach are computed again, against the erasers above them that are left. Ink
///   above it, and ink below it the body does not reach, is kept as it was.
/// - A deleted **mark** takes its ink away: only its run is composed again (a `Unite` run
///   without it; a `Layer` entry's paths are dropped), and no other entry's kept shapes change.
/// - Either may join two `Unite` runs it stood between, as the rebuilt stack would; the joined
///   run is composed again from its entries' kept shapes, so where their ink overlaps it changes
///   outside the body too.
///
/// Every other run's paths are kept, their entry ranges renumbered. The caller gives the
/// `entries`, `rect`, `limits` and `budget` that `composition` was composed from: kept shapes and
/// runs are not checked again, so with a tighter budget or other limits this may succeed where a
/// fresh composition would be refused. Refused as [`compose_in`] refuses the rebuilt stack, if
/// `index` is not an entry, and if `composition` does not hold one entry per entry of `entries`.
pub fn delete_entry<R: Clone + PartialEq>(
    composition: &Composition<R>,
    entries: &[MarkEntry<'_, R>],
    index: usize,
    rect: GridRect,
    limits: &Limits,
    budget: &BooleanBudget,
) -> Result<(Composition<R>, Recomposed), BrushError> {
    let Some(deleted) = entries.get(index) else {
        return Err(BrushModelError::OutOfRange { field: "index" }.into());
    };
    if composition.kept.len() != entries.len() {
        return Err(BrushModelError::OutOfRange { field: "entries" }.into());
    }
    let rebuilt: Vec<MarkEntry<'_, R>> = entries.iter().enumerate().filter(|&(k, _)| k != index).map(|(_, e)| e.clone()).collect();
    check_budget(&rebuilt, rect, budget)?;
    // The old index of a rebuilt entry.
    let old = |n: usize| if n < index { n } else { n + 1 };
    let eraser = match deleted {
        MarkEntry::Erase { body } => body.bounds().filter(|bb| bb.intersects(&rect)),
        MarkEntry::Ink { .. } => None,
    };

    let mut done = Recomposed::default();
    let mut kept = Vec::with_capacity(rebuilt.len());
    for (n, e) in rebuilt.iter().enumerate() {
        let reached = match e {
            MarkEntry::Ink { shapes, .. } => n < index && eraser.zip(ink_bounds(shapes)).is_some_and(|(a, b)| a.intersects(&b)),
            MarkEntry::Erase { .. } => false,
        };
        if reached {
            done.entries.push(n);
            kept.push(kept_of(&rebuilt, n, rect, limits, budget)?);
        } else {
            kept.push(composition.kept.get(old(n)).cloned().flatten());
        }
    }

    // The old runs' paths, by the run's first entry: paths come in run order.
    let before = runs(entries);
    let mut by_run = std::collections::BTreeMap::new();
    let mut p = 0;
    for run in &before {
        let from = p;
        while composition.paths.get(p).is_some_and(|path| path.entries == *run) {
            p += 1;
        }
        by_run.insert(run.start, (run.clone(), from..p));
    }

    let mut paths = Vec::new();
    for run in runs(&rebuilt) {
        let (first, last) = (old(run.start), old(run.end - 1) + 1);
        let unchanged = by_run.get(&first).filter(|(was, _)| *was == (first..last) && last - first == run.len());
        match unchanged {
            Some((_, at)) if !done.entries.iter().any(|n| run.contains(n)) => {
                for path in composition.paths.get(at.clone()).unwrap_or(&[]) {
                    paths.push(InkPath { entries: run.clone(), ..path.clone() });
                }
            }
            _ => {
                run_paths(&rebuilt, &kept, run.clone(), limits, budget, &mut paths)?;
                done.runs.push(run);
            }
        }
    }
    Ok((Composition { kept, paths }, done))
}

/// Refuses `entries` whose ink and reaching erasers have more vertices than `budget` allows,
/// before any boolean. An eraser whose bounds miss `rect` takes nothing from ink in it: it is
/// left out of the work, and of the budget, whatever its size.
fn check_budget<R>(entries: &[MarkEntry<'_, R>], rect: GridRect, budget: &BooleanBudget) -> Result<(), BrushError> {
    let mut total = 0usize;
    for e in entries {
        total = total.saturating_add(match e {
            MarkEntry::Ink { shapes, .. } => shapes.levels.iter().map(|l| vertices(&l.shape)).sum(),
            MarkEntry::Erase { body } if reaches(body, rect) => vertices(body),
            MarkEntry::Erase { .. } => 0,
        });
    }
    if total > budget.max_vertices {
        return Err(GeomError::TooManyVertices { cap: budget.max_vertices }.into());
    }
    Ok(())
}

fn reaches(body: &MultiPolygon, rect: GridRect) -> bool {
    body.bounds().is_some_and(|bb| bb.intersects(&rect))
}

/// `S'_k,i` for entry `k` if it is ink: the erasers above it that reach both `rect` and its ink's bounds,
/// whole, taken away in one operation.
fn kept_of<R>(
    entries: &[MarkEntry<'_, R>],
    k: usize,
    rect: GridRect,
    limits: &Limits,
    budget: &BooleanBudget,
) -> Result<Option<Vec<MultiPolygon>>, BrushError> {
    let Some(MarkEntry::Ink { shapes, .. }) = entries.get(k) else { return Ok(None) };
    let Some(ink) = ink_bounds(shapes) else { return Ok(Some(shapes.levels.iter().map(|l| l.shape.clone()).collect())) };
    // An eraser whose bounds miss the ink's takes nothing from it, and is left out of its
    // operand: so deleting it leaves this ink exactly as it was.
    let erasers: Vec<&MultiPolygon> = entries
        .get(k + 1..)
        .unwrap_or(&[])
        .iter()
        .filter_map(|e| match e {
            MarkEntry::Erase { body } if body.bounds().is_some_and(|bb| bb.intersects(&rect) && bb.intersects(&ink)) => Some(*body),
            _ => None,
        })
        .collect();
    // None reaching the ink takes nothing from it, which then needs no work.
    let union = (!erasers.is_empty()).then(|| MultiPolygon::new(erasers.iter().flat_map(|body| body.polygons()).cloned()));
    let mut levels = Vec::with_capacity(shapes.levels.len());
    for l in &shapes.levels {
        levels.push(match &union {
            Some(eraser) if !l.shape.is_empty() => boolean(&l.shape, eraser, BoolOp::Difference, limits, budget)?,
            _ => l.shape.clone(),
        });
    }
    Ok(Some(levels))
}

/// The runs of ink entries, in stack order: an entry alone, or a maximal run of consecutive
/// `Unite` entries with the same brush, role and ladder.
fn runs<R: PartialEq>(entries: &[MarkEntry<'_, R>]) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut k = 0;
    while let Some(e) = entries.get(k) {
        let MarkEntry::Ink { shapes, compose, brush, role } = e else {
            k += 1;
            continue;
        };
        let mut end = k + 1;
        if *compose == Compose::Unite {
            while let Some(MarkEntry::Ink { shapes: s, compose: Compose::Unite, brush: b, role: r }) = entries.get(end) {
                if b != brush || r != role || !same_ladder(s, shapes) {
                    break;
                }
                end += 1;
            }
        }
        out.push(k..end);
        k = end;
    }
    out
}

/// The paths of one run, per level, from its entries' kept shapes, pushed onto `out`.
fn run_paths<R: Clone>(
    entries: &[MarkEntry<'_, R>],
    kept: &[Option<Vec<MultiPolygon>>],
    run: Range<usize>,
    limits: &Limits,
    budget: &BooleanBudget,
    out: &mut Vec<InkPath<R>>,
) -> Result<(), BrushError> {
    let Some(MarkEntry::Ink { shapes, role, .. }) = entries.get(run.start) else { return Ok(()) };
    for (i, level) in shapes.levels.iter().enumerate() {
        let mut shape: Option<MultiPolygon> = None;
        for levels in kept.get(run.clone()).unwrap_or(&[]).iter().flatten() {
            let Some(s) = levels.get(i) else { continue };
            shape = Some(match shape {
                Some(acc) if !s.is_empty() => boolean(&acc, s, BoolOp::Union, limits, budget)?,
                Some(acc) => acc,
                None => s.clone(),
            });
        }
        if let Some(shape) = shape.filter(|s| !s.is_empty()) {
            out.push(InkPath { entries: run.clone(), level: i, tone: level.tone, role: role.clone(), shape });
        }
    }
    Ok(())
}
