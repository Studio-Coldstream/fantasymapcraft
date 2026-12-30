//! Painted mark groups: their dry ink in the layer's ink (moved unchanged from `build.rs`; the
//! body of the mark-group arm).

use std::sync::Arc;

use fantasymapcraft_base::{Explain, ObjectId};
use fantasymapcraft_brush_model::Painted;

use super::Role;
use super::plumbing::{Cx, Layer, Notes, group, ring_bounds, steps, toned, vertices};
use crate::list::{Item, Paint, PathStyle};
use crate::painted::{Found, mark_ink};
use crate::{DeriveError, Work};

/// Draws one painted mark group of the layer `lay` into its items.
pub(super) fn draw(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>, id: ObjectId, painted: &Painted) -> Result<(), DeriveError> {
    let Some(b) = cx.brushes else { return Ok(()) };
    let knots: usize = painted
        .entries
        .iter()
        .map(|e| match &**e {
            fantasymapcraft_brush_model::EntryContent::Ribbon(r) => r.knots().count(),
            fantasymapcraft_brush_model::EntryContent::Polygon(p) => vertices(&p.body) as usize,
        })
        .sum();
    work.spend(steps(knots))?;
    let mut found = Found::default();
    let colour = *lay.ink.get_or_insert_with(|| notes.colours.role(lay.kind, Role::Ink));
    let paths: Vec<Item> = match mark_ink(painted, b, cx.paper_seed, cx.min_feature, &cx.limits, &mut found) {
        Ok(paths) => {
            // Said only of a group that is drawn: a refused one is not drawn plain.
            if let Some(why) = found.plain.take() {
                notes.plain_by(lay.kind, why);
            }
            paths
                .into_iter()
                .filter(|p| ring_bounds(&p.shape).is_some_and(|r| r.intersects(&cx.region)))
                .map(|p| Item::Path { geom: Arc::new(p.shape), style: PathStyle::Fill, paint: Paint::Solid(toned(colour, p.tone)) })
                .collect()
        }
        Err(e) => {
            let entry = notes.refused.entry(lay.kind).or_insert_with(|| (0, e.message().english()));
            entry.0 = entry.0.saturating_add(1);
            Vec::new()
        }
    };
    notes.brushes_refused(&found.refused);
    if !paths.is_empty() {
        notes.count_items(steps(paths.len()).saturating_add(1), work)?;
        lay.items.push(group(lay.kind, id, false, paths));
    }
    Ok(())
}
