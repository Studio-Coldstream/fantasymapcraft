//! A stored ribbon's dry results at once (P1-6: what `derive` draws a mark group from): its
//! lattice samples from every knot as final, and its ink shapes over every tile it reaches, in
//! one piece. The same as drying it tile by tile while it was painted ([`crate::dry`]: the tiles
//! join exactly), at the cost of the whole stroke.

use fantasymapcraft_base::{Limits, Mu, Seed};
use fantasymapcraft_brush_model::{Device, Knot, Recipe, Ribbon};
use fantasymapcraft_geom::MultiPolygon;

use fantasymapcraft_brush::body::{BodyBudget, ribbon_body};
use fantasymapcraft_brush::hand::MouseOutTaper;
use fantasymapcraft_brush::{BrushError, Evaluator, Spine};

use crate::Look;
use crate::dry::{DryBudget, InkShapes, ink_shapes_in};
use crate::sampler::{SampleBudget, Sampler};
use crate::tile::{TileRange, tiles_reading};

/// The most sample pages a stored ribbon is dried from, by default (64 MiB of `f32` pages).
pub const DEFAULT_MAX_RIBBON_PAGES: u32 = 4096;
/// The most entries of the index of a stored ribbon's segments, by default (8 MiB of them).
pub const DEFAULT_MAX_INDEX_ENTRIES: u64 = 1 << 20;
/// The most lattice points sampled in one batch, by default: what the sampler lists at a time
/// before it counts their pages (a few MiB).
pub const DEFAULT_POINTS_PER_BATCH: u32 = 1 << 16;

/// What drying one stored ribbon may cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RibbonBudget {
    pub body: BodyBudget,
    pub dry: DryBudget,
    /// Most sample pages.
    pub max_pages: u32,
    /// Most lattice points sampled in one batch (more than 0): the points listed at a time,
    /// whose pages are counted against `max_pages` before any of them is computed.
    pub points_per_batch: u32,
    /// Most entries of the index of its segments (see [`SampleBudget::max_index_entries`]).
    pub max_index_entries: u64,
}

impl RibbonBudget {
    /// The default budgets with `recipe`'s own.
    pub fn of(recipe: &Recipe) -> Self {
        Self {
            body: BodyBudget::of(&recipe.budget),
            dry: DryBudget::of(&recipe.budget),
            max_pages: DEFAULT_MAX_RIBBON_PAGES,
            points_per_batch: DEFAULT_POINTS_PER_BATCH,
            max_index_entries: DEFAULT_MAX_INDEX_ENTRIES,
        }
    }
}

/// The ink of a stored `ribbon` painted with the mark brush `recipe` on paper seeded `paper`: its
/// silhouette and tone levels over every tile its samples reach. `min_feature` is the map's
/// smallest feature size. A mouse or touch ribbon has the Hand's out-taper of its recipe
/// ([`MouseOutTaper::of_ribbon`]).
///
/// The samples are computed in batches of at most `budget.points_per_batch` points, each batch's
/// pages counted before its values are, so what is held besides the store stays bounded
/// whatever the ribbon's size, and a ribbon whose samples need more than `budget.max_pages` pages
/// is refused ([`BrushError::TooManyPages`]) as soon as a batch would pass it, rather than drawn
/// flat. The index of its segments is bounded too, before it is built
/// ([`BrushError::TooManyIndexEntries`] past `budget.max_index_entries`), so a ribbon that goes
/// over the same ground many times is refused before it is indexed many times. Refused also as [`Evaluator::new`], [`Look::new`], the sampler and [`ink_shapes_in`]
/// refuse, and for a batch of 0 points.
pub fn ribbon_ink(ribbon: &Ribbon, recipe: &Recipe, paper: Seed, min_feature: Mu, limits: &Limits, budget: &RibbonBudget) -> Result<InkShapes, BrushError> {
    ribbon.validate(limits)?;
    let evaluator = Evaluator::new(recipe, ribbon.draw_scale, &ribbon.overrides, min_feature)?;
    let spine = Spine::new(evaluator.tolerance(), budget.body.max_chain_vertices, limits)?;
    let look = Look::new(recipe, ribbon, paper)?;
    let pitch = look.pitch();
    if budget.points_per_batch == 0 {
        return Err(fantasymapcraft_brush_model::BrushModelError::OutOfRange { field: "points_per_batch" }.into());
    }
    let sample = SampleBudget {
        max_pages: budget.max_pages,
        max_scratch_pages: 0,
        max_points_per_call: budget.points_per_batch,
        max_index_entries: budget.max_index_entries,
    };
    let mut sampler = Sampler::new(evaluator, spine, look, sample);
    let taper = out_taper(recipe, ribbon);
    let out = taper.as_ref().map(MouseOutTaper::as_out_taper);
    let knots: Vec<Knot> = ribbon.knots().copied().collect();
    sampler.push(&knots, &[], out.as_ref())?;
    // Batch after batch until nothing waits: every call with a budget above 0 goes on where the
    // last one stopped, and each is refused before it computes once the pages would run out.
    while !sampler.finish(out.as_ref())?.flat_body.is_empty() {}
    let pages = sampler.store_mut().drain_dirty();
    let Some(range) = TileRange::around(tiles_reading(pages, pitch)) else {
        return ink_shapes_in(sampler.store(), sampler.look(), TileRange::one(crate::TileKey { x: 0, y: 0 }), limits, &budget.dry);
    };
    ink_shapes_in(sampler.store(), sampler.look(), range, limits, &budget.dry)
}

/// The dry body of a stored `ribbon` painted with `recipe`, with its recipe's out-taper for a mouse
/// or touch ribbon: what an eraser takes away, or what a region entry adds.
pub fn stored_body(ribbon: &Ribbon, recipe: &Recipe, min_feature: Mu, limits: &Limits, budget: &BodyBudget) -> Result<MultiPolygon, BrushError> {
    let taper = out_taper(recipe, ribbon);
    ribbon_body(ribbon, recipe, min_feature, taper.as_ref().map(MouseOutTaper::as_out_taper).as_ref(), limits, budget)
}

fn out_taper(recipe: &Recipe, ribbon: &Ribbon) -> Option<MouseOutTaper> {
    matches!(ribbon.device, Device::Mouse | Device::Touch).then(|| MouseOutTaper::of_ribbon(recipe, ribbon)).flatten()
}
