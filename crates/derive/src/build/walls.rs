//! Town walls (R6 C5): the wall's stored body, its ground cut at the gates and the water, filled in the
//! layer's ink, as the pack's wall pieces are drawn ("walls are heavy ink"). Its towers and gates are
//! instances of their own, drawn as such over it. A wall whose body was never worked out draws nothing.

use std::sync::Arc;

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_doc::TownWall;
use fantasymapcraft_geom::{MultiPolygon, Polygon};

use super::Role;
use super::plumbing::{Cx, Layer, Notes, steps, vertices};
use crate::list::{Item, Opacity, Paint, PathStyle};
use crate::{DeriveError, Work};

/// Draws one wall of the layer `lay` (see the [module](self) docs).
pub(super) fn draw(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>, id: ObjectId, wall: &TownWall) -> Result<(), DeriveError> {
    work.spend(steps(wall.body.polygons().len()))?;
    let parts: Vec<Polygon> = wall.body.polygons().iter().filter(|p| p.outer().bounds().intersects(&cx.region)).cloned().collect();
    if parts.is_empty() {
        return Ok(());
    }
    let body = Arc::new(MultiPolygon::new(parts));
    work.spend(vertices(&body))?;
    let ink = notes.colours.role(lay.kind, Role::Ink);
    notes.count_items(2, work)?;
    let fill = Item::Path { geom: body, style: PathStyle::Fill, paint: Paint::Solid(ink) };
    lay.items.push(Item::Group { layer: lay.kind, object: Some(id), consequence: false, opacity: Opacity::OPAQUE, clip: None, items: vec![fill] });
    Ok(())
}
