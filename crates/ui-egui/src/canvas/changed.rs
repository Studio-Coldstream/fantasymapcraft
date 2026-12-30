//! The overlays of symbols being changed (#651, #676, [`crate::app::draft`]): each drawn over the
//! map while the tiles leave its symbol out.
//!
//! Once a symbol's change is over, its overlay is drawn only over the tiles on screen that do not
//! have the symbol yet (not of the newest generation: still to come, failed or without room, as
//! long as it takes), and goes in the very frame in which none is left. So the symbol is never
//! missing, and never drawn twice where a tile has it (a translucent one would darken). The CPU
//! canvas draws its tiles before the overlays and paints just those parts; the GPU canvas
//! composites after the overlays are painted and puts those parts in the overlay's place in the
//! paint list.
//!
//! Another symbol's change may begin before the last one's tiles are in: each symbol has an overlay
//! of its own, at most [`MAX_CHANGED`].

use egui::layers::ShapeIdx;
use egui::{Color32, Pos2, Rect, Shape, TextureId};
use fantasymapcraft_base::ObjectId;
use fantasymapcraft_geom::GridRect;

use super::overlay::{OnScreen, PlaceGhost, PlaceGhostTexture};
use super::{Canvas, TileKey};
use crate::app::draft::Drawing;

/// The most symbols drawn over the map at once; past it the one changed longest ago goes.
pub(crate) const MAX_CHANGED: usize = 8;

/// One symbol's overlay.
struct Changed {
    object: ObjectId,
    drawing: Option<Drawing>,
    texture: PlaceGhostTexture,
    /// What the symbol has covered since its change began, as stored: the tiles that must have it
    /// before the overlay goes. Every tile while that is not known.
    area: Option<GridRect>,
    /// Whether the change lasts.
    active: bool,
    /// Whether the canvas draws the map the change ended in, so its tiles may take over.
    may_go: bool,
    /// The map areas of the tiles on screen that do not have the symbol yet, over which alone it
    /// is drawn once its change is over; `None`: drawn whole.
    lacking: Option<Vec<GridRect>>,
    /// Its shape in this frame's paint list, its texture and where on screen.
    painted: Option<(ShapeIdx, TextureId, Rect)>,
}

/// The parts of an overlay drawn whole at `rect` from `texture` that lie over `lacking`.
fn parts(texture: TextureId, rect: Rect, lacking: &[GridRect], on: &OnScreen, opacity: f32) -> Shape {
    let size = rect.size();
    let uv = |p: Pos2| Pos2::new((p.x - rect.min.x) / size.x, (p.y - rect.min.y) / size.y);
    Shape::Vec(
        lacking
            .iter()
            .map(|a| Rect::from_two_pos(on.grid(a.min()), on.grid(a.max())).intersect(rect))
            .filter(|part| part.is_positive())
            .map(|part| Shape::image(texture, part, Rect::from_min_max(uv(part.min), uv(part.max)), Color32::WHITE.gamma_multiply(opacity)))
            .collect(),
    )
}

/// The symbols drawn over the map, the one changed last at the end.
#[derive(Default)]
pub(crate) struct ChangedSymbols(Vec<Changed>);

impl ChangedSymbols {
    /// `object`'s change lasts: it has an overlay, the last.
    pub(crate) fn begin(&mut self, object: ObjectId) {
        if let Some(i) = self.0.iter().position(|c| c.object == object) {
            let c = self.0.remove(i);
            self.0.push(c);
            return;
        }
        if self.0.len() >= MAX_CHANGED {
            self.0.remove(0);
        }
        self.0.push(Changed {
            object,
            drawing: None,
            texture: PlaceGhostTexture::default(),
            area: None,
            active: true,
            may_go: false,
            lacking: None,
            painted: None,
        });
    }

    /// Brings each drawing up to date with `update`, which says whether its change lasts and
    /// whether the canvas draws the newest map. One whose change is over and that has nothing to
    /// draw (hidden or deleted meanwhile) goes.
    pub(crate) fn each(&mut self, mut update: impl FnMut(ObjectId, &mut Option<Drawing>) -> (bool, bool)) {
        for c in &mut self.0 {
            let first = c.drawing.is_none();
            (c.active, c.may_go) = update(c.object, &mut c.drawing);
            // A change begun again, or not over on screen yet, is drawn whole from this frame.
            if c.active || !c.may_go {
                c.lacking = None;
            }
            let stored = c.drawing.as_ref().and_then(|d| d.stored);
            c.area = if first { stored } else { c.area.zip(stored).map(|(a, b)| a.union(b)) };
        }
        self.0.retain(|c| c.active || c.drawing.as_ref().is_some_and(|d| d.ghost.is_some()));
    }

    /// What the canvas's tiles leave out, each with what it covers as stored: a symbol whose change
    /// lasts and whose overlay draws it, and one already left out until the canvas draws the map
    /// its change ended in (else its old tiles would be drawn once more for nothing).
    pub(crate) fn left_out(&self, canvas: &Canvas) -> Vec<(ObjectId, Option<GridRect>)> {
        let out = |c: &&Changed| {
            if c.active {
                c.drawing.as_ref().is_some_and(|d| d.ghost.is_some()) && c.texture.failed.is_none()
            } else {
                !c.may_go && canvas.leaves_out(c.object)
            }
        };
        self.0.iter().filter(out).map(|c| (c.object, c.drawing.as_ref().and_then(|d| d.stored))).collect()
    }

    /// The overlays on the canvas.
    pub(crate) fn drawn(&self) -> impl Iterator<Item = (ObjectId, &PlaceGhost)> {
        self.0.iter().filter(|c| c.texture.bytes() > 0).filter_map(|c| Some((c.object, &c.drawing.as_ref()?.ghost.as_ref()?.0)))
    }

    /// Why one could not be drawn (rule 15).
    pub(super) fn failed(&self) -> Option<&str> {
        self.0.iter().find_map(|c| c.texture.failed.as_deref())
    }

    /// Their pictures are gone with the graphics device.
    pub(super) fn forget_pictures(&mut self) {
        self.0.iter_mut().for_each(|c| c.texture.clear());
    }

    /// What the overlays hold, in bytes, for the session's caches.
    pub(super) fn bytes(&self) -> u64 {
        self.0.iter().fold(0, |sum, c| sum.saturating_add(c.texture.bytes()))
    }

    /// Paints each overlay, whole or over the tiles that lack its symbol.
    pub(super) fn paint(&mut self, painter: &egui::Painter, on: &OnScreen) {
        for c in &mut self.0 {
            c.painted = None;
            match c.drawing.as_ref().and_then(|d| Some((d.ghost.as_ref()?, d.opacity, d.by))) {
                Some(((ghost, at), opacity, by)) => {
                    let rect = c.texture.paint(painter.ctx(), painter, on, ghost, [at[0] + by[0], at[1] + by[1]], opacity);
                    c.painted = c.texture.slot.zip(c.texture.texture_id()).zip(rect).map(|((slot, texture), rect)| (slot, texture, rect));
                    if let (Some((slot, texture, rect)), Some(lacking)) = (c.painted, &c.lacking) {
                        painter.set(slot, parts(texture, rect, lacking, on, opacity));
                    }
                }
                None => c.texture.clear(),
            }
        }
    }

    /// The opacity the symbol changed last is drawn at (tests).
    pub(crate) fn drawn_opacity(&self) -> Option<f32> {
        self.0.last()?.drawing.as_ref().filter(|d| d.ghost.is_some()).map(|d| d.opacity)
    }

    /// Where the symbol changed last is drawn: its anchor, carried by a move (map units; tests).
    pub(crate) fn drawn_at(&self) -> Option<[f64; 2]> {
        let d = self.0.last()?.drawing.as_ref()?;
        let (_, at) = d.ghost.as_ref()?;
        Some([at[0] + d.by[0], at[1] + d.by[1]])
    }

    /// The map areas of the tiles an overlay is drawn over alone, once its change is over (tests).
    pub(crate) fn lacking(&self, object: ObjectId) -> Option<&[GridRect]> {
        self.0.iter().find(|c| c.object == object)?.lacking.as_deref()
    }
}

impl Canvas {
    /// Keeps each overlay whose change is over to the tiles that lack its symbol, and ends those
    /// whose symbols the picture has again: this frame's tiles on screen are `on_screen`, each with
    /// its map area, shown as [`Canvas::tiles`] holds them. `painted`: the overlays were painted
    /// this frame already (the GPU canvas's), and are changed in the paint list as `on` lays them.
    pub(super) fn retire_changed(&mut self, painted: Option<(&egui::Painter, &OnScreen)>, on_screen: &[(TileKey, GridRect)]) {
        let meets = |area: Option<GridRect>, tile: &GridRect| area.is_none_or(|a| a.intersects(tile));
        let mut gone = Vec::new();
        let (tiles, generation) = (&self.tiles, self.generation);
        // The rooms moved are seen until every tile on screen they lie on has them where they are.
        let has = |lift: &super::lift::Lift| {
            let on = |tile: &GridRect| lift.areas().into_iter().any(|a| meets(a, tile));
            on_screen.iter().filter(|(_, at)| on(at)).all(|(key, _)| tiles.get(key).is_some_and(|t| t.generation == generation))
        };
        if self.lift.as_ref().is_some_and(|l| l.made && self.generation_of.is_some_and(|(v, _)| v != l.key.0) && has(l)) {
            self.lift = None;
        }
        self.changed.0.retain_mut(|c| {
            if c.active || !c.may_go {
                c.lacking = None;
                return true;
            }
            let lacking: Vec<GridRect> = on_screen
                .iter()
                .filter(|(key, at)| meets(c.area, at) && !tiles.get(key).is_some_and(|t| t.generation == generation))
                .map(|(_, at)| *at)
                .collect();
            let shape = match (painted, c.painted) {
                (Some((painter, on)), Some((slot, texture, rect))) => {
                    let opacity = c.drawing.as_ref().map_or(1.0, |d| d.opacity);
                    Some((painter, slot, parts(texture, rect, &lacking, on, opacity)))
                }
                _ => None,
            };
            if let Some((painter, slot, shape)) = shape {
                painter.set(slot, shape);
            }
            if lacking.is_empty() {
                gone.push(c.area);
                return false;
            }
            c.lacking = Some(lacking);
            true
        });
        if gone.is_empty() {
            return;
        }
        // A tile kept off screen may be a picture without the symbol: not shown again.
        let lacking: Vec<TileKey> = (self.tiles.iter().chain(self.staged.iter()))
            .filter(|(k, t)| t.generation != generation && super::tiles::key_area(**k).is_none_or(|at| gone.iter().any(|a| meets(*a, &at))))
            .filter(|(k, _)| !on_screen.iter().any(|(seen, _)| seen == *k))
            .map(|(k, _)| *k)
            .collect();
        for k in lacking {
            self.unstage(k);
            self.forget(k);
        }
    }
}
