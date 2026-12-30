//! The outline of an open land stroke (CONCEPT §2.8; spike S5: body-first).
//!
//! The stroke's stable segments are sealed in blocks of [`BLOCK`] segments, by segment number: a
//! block's hulls are united once, when its last segment becomes stable, and added to the union of
//! the blocks before it. A frame unites that cached union with the hulls of the stable segments
//! after the last whole block and of the provisional tail, and applies the result to the
//! committed outline in the cells the body touches ([`crate::stack_apply_in`], plan P1b-O4b: the
//! result of [`stack_apply`](crate::stack_apply), bit for bit). The committed outline's cell index
//! is built once a stroke (or handed over, carried from an earlier one,
//! [`Speculative::with_cells`]) and each frame's edit is taken back from it afterwards by what it
//! changed. So a frame costs the new segments, the tail, the union of the cached body with them,
//! and the work of the body's cells, not the committed outline's size; and because the blocks are
//! cut by segment number, the speculative outline is the same however the knots were batched.
//!
//! **Speculative and committed.** At seal the committed outline is [`stack_apply`](crate::stack_apply) of the whole
//! ribbon's body ([`fantasymapcraft_brush::ribbon_body`]), one union of all the hulls. Both bodies are unions of
//! the same hulls, grouped differently, and each union rounds its crossings to the grid (`geom`:
//! within about one quantum per crossing), so the two differ only near crossings of hull edges.
//! **The speculative outline is a preview, and approximate: no fixed distance bounds it.** The
//! cached union goes through one more snapped union for every block, so where a stroke passes
//! over itself again and again an edge can be cut, and rounded, once per block that crosses it.
//! A frame says how many snapped unions lie between the hulls and its body
//! ([`SpeculativeFrame::unions`]), which grows with the stroke; it is a count, not a proven
//! bound on the distance. Both outlines are exposed ([`Speculative::frame`] after the chain's
//! `finish`, and [`super::apply_ribbon`]), so the commit transition (H13) is measured, not
//! assumed: the crate's tests measure the distance between the two boundaries for a stroke that
//! overlaps itself in every block, and anything derived from a speculative outline must be
//! derived again from the committed one at seal. The recipe's `max_vertices_per_mu` is checked on
//! the whole body at seal only: a frame's body is not refused for it.

use fantasymapcraft_base::{Limits, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_brush_model::outline::OutlineCells;
use fantasymapcraft_brush_model::{Mode, Outline, Recipe};
use fantasymapcraft_geom::{BoolOp, MultiPolygon, boolean};

use fantasymapcraft_brush::body::hull_loops;
use fantasymapcraft_brush::{BodyBudget, BrushError, ChainVertex, Evaluator};

use super::cells::{CellWork, preview_in, region_cells};
use super::stack::{Applied, RegionBudget, check_region_recipe};

/// The stable segments sealed at a time.
pub const BLOCK: usize = 16;

/// The speculative outline of one open stroke (see the [module](self) docs).
#[derive(Clone, Debug)]
pub struct Speculative {
    committed: Outline,
    /// The committed outline's cell index, built at the first frame unless handed over.
    cells: Option<OutlineCells>,
    /// What the last frame's edit cost.
    work: CellWork,
    owner: ObjectId,
    mode: Mode,
    /// The stroke's tolerance in quanta.
    tau: f64,
    limits: Limits,
    budget: BodyBudget,
    /// The union of the sealed blocks.
    sealed: MultiPolygon,
    /// The stable segments in it.
    consumed: usize,
}

/// One frame of an open stroke.
#[derive(Clone, Debug, PartialEq)]
pub struct SpeculativeFrame {
    /// The stroke's body as it stands.
    pub body: MultiPolygon,
    /// The committed outline with that body applied.
    pub applied: Applied,
    /// The most snapped unions between a hull and `body`: a block's own, one for every block the
    /// cached union has taken in since, and the frame's. The whole ribbon's body at seal has one.
    /// Each can move a crossing by about a quantum, so the preview's distance from the committed
    /// outline can grow with this count (see the [module](self) docs): it is not a bound.
    pub unions: u32,
}

impl Speculative {
    /// A stroke of `recipe` (through its `evaluator`) painted as entry `owner` in `mode` over the
    /// `committed` outline. Refused for a brush that is not a region brush.
    pub fn new(
        committed: Outline,
        owner: ObjectId,
        mode: Mode,
        recipe: &Recipe,
        evaluator: &Evaluator,
        limits: &Limits,
        budget: BodyBudget,
    ) -> Result<Self, BrushError> {
        check_region_recipe(recipe)?;
        let tau = evaluator.tolerance().0 * QUANTA_PER_MU as f64;
        Ok(Self { committed, cells: None, work: CellWork::default(), owner, mode, tau, limits: *limits, budget, sealed: MultiPolygon::empty(), consumed: 0 })
    }

    /// The same stroke, with `cells` as the committed outline's cell index: an index of an
    /// earlier version of the object's outline, which the first frame carries to the committed one
    /// by what differs ([`OutlineCells::carry`]) instead of building it.
    pub fn with_cells(mut self, cells: OutlineCells) -> Self {
        self.cells = Some(cells);
        self
    }

    /// The cell index, for the object's next stroke; this one builds it again if it frames again.
    pub fn take_cells(&mut self) -> Option<OutlineCells> {
        self.cells.take()
    }

    /// The bytes this preview holds on the heap beside the committed outline (which the document
    /// holds): its cell index and the union of its sealed blocks, by capacity.
    pub fn heap_bytes(&self) -> u64 {
        self.cells.as_ref().map_or(0, OutlineCells::heap_bytes).saturating_add(self.sealed.heap_bytes().unwrap_or(u64::MAX))
    }

    /// The committed outline the stroke is painted over.
    pub(crate) fn committed(&self) -> &Outline {
        &self.committed
    }

    /// What the last frame's edit of the committed outline cost.
    pub fn last_work(&self) -> CellWork {
        self.work
    }

    fn union_of(&self, vertices: &[ChainVertex]) -> Result<MultiPolygon, BrushError> {
        let (loops, _) = hull_loops(vertices, self.tau, &self.limits, &self.budget)?;
        Ok(MultiPolygon::from_loops(&loops, &self.limits, &self.budget.boolean)?)
    }

    /// The frame for a stroke whose stable vertices are `stable`
    /// ([`fantasymapcraft_brush::IncrementalChain::stable_vertices`]: they only ever grow) and whose provisional
    /// tail is `tail` ([`fantasymapcraft_brush::IncrementalChain::tail`], which starts with the last stable
    /// vertex when there is one; empty after `finish`). Whole blocks of new stable segments are
    /// sealed first.
    pub fn frame(&mut self, stable: &[ChainVertex], tail: &[ChainVertex]) -> Result<SpeculativeFrame, BrushError> {
        while let Some(block) = stable.get(self.consumed..=self.consumed + BLOCK) {
            let block = self.union_of(block)?;
            self.sealed = boolean(&self.sealed, &block, BoolOp::Union, &self.limits, &self.budget.boolean)?;
            self.consumed += BLOCK;
        }
        let mut rest: Vec<ChainVertex> = stable.get(self.consumed..).unwrap_or(&[]).to_vec();
        rest.extend(tail.iter().skip(usize::from(!stable.is_empty())));
        // One vertex alone is a tap, unless it is only the end of the last sealed block.
        let loose = if rest.len() == 1 && self.consumed > 0 { MultiPolygon::empty() } else { self.union_of(&rest)? };
        let body = boolean(&self.sealed, &loose, BoolOp::Union, &self.limits, &self.budget.boolean)?;
        let budget = RegionBudget { boolean: self.budget.boolean };
        let cells = match &mut self.cells {
            Some(cells) => cells,
            None => self.cells.insert(region_cells(&self.committed, &self.limits)?),
        };
        let carried = cells.carry(&self.committed)?;
        let (applied, mut work) = preview_in(cells, &body, self.mode, self.owner, &self.limits, &budget)?;
        work.add_carry(carried);
        self.work = work;
        let blocks = u32::try_from(self.consumed / BLOCK).unwrap_or(u32::MAX);
        Ok(SpeculativeFrame { body, applied, unions: blocks.saturating_add(2) })
    }
}
