//! Rooms seen where they are being moved to (D334): the rooms with their floors, walls and doors and all that goes along, in one picture,
//! a little see-through, over a picture of the map without them that leaves only a faint trace of where they were.
//!
//! Both are drawn once, as the drag begins, by what draws the map ([`Lift::of`]); as it goes on the one is only put elsewhere. Let go, they
//! stay until the tiles on screen show the map as it is then, so nothing jumps back for a moment; where the move was refused or given up they
//! go at once.

use std::collections::BTreeSet;
use std::sync::Arc;

use egui::Painter;
use fantasymapcraft_base::ObjectId;
use fantasymapcraft_derive::{Budget, CancelToken, DisplayList, Fonts, InOrder, Item, Lod, NoProgress, Partition, View, ViewId, Work, build_display_list};
use fantasymapcraft_doc::Map;
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_pack::{Look, Pack};
use fantasymapcraft_tools::room_carry::Lifted;

use super::overlay::{OnScreen, PlaceGhost, PlaceGhostTexture};

/// How opaque the rooms are drawn where they go, and the map without them where they were.
const ROOMS: f32 = 0.85;
const GROUND: f32 = 0.8;

/// What the pictures are of: the view, the rooms and whether what stands in them goes along.
pub(crate) type LiftKey = (ViewId, Vec<u64>, bool);

pub(crate) struct Lift {
    pub(crate) key: LiftKey,
    /// How far the rooms are moved, in map units.
    pub(crate) by: [f64; 2],
    /// The move was made: shown until the tiles have it.
    pub(crate) made: bool,
    rooms: PlaceGhost,
    ground: PlaceGhost,
    textures: [PlaceGhostTexture; 2],
}

/// `items` of the objects `keep` keeps, and of nothing else.
fn only(items: &[Item], keep: &impl Fn(ObjectId) -> bool) -> Vec<Item> {
    let one = |item: &Item| match item {
        Item::Group { object: Some(id), .. } => keep(*id).then(|| item.clone()),
        Item::Group { layer, object: None, consequence, opacity, clip, items } => {
            let items = only(items, keep);
            (!items.is_empty()).then_some(Item::Group { layer: *layer, object: None, consequence: *consequence, opacity: *opacity, clip: *clip, items })
        }
        _ => None,
    };
    items.iter().filter_map(one).collect()
}

/// `items` but for those of the objects `gone`.
fn without(items: &[Item], gone: &BTreeSet<ObjectId>) -> Vec<Item> {
    let one = |item: &Item| match item {
        Item::Group { object: Some(id), .. } if gone.contains(id) => None,
        Item::Group { layer, object, consequence, opacity, clip, items } => {
            Some(Item::Group { layer: *layer, object: *object, consequence: *consequence, opacity: *opacity, clip: *clip, items: without(items, gone) })
        }
        other => Some(other.clone()),
    };
    items.iter().filter_map(one).collect()
}

/// Has `make` draw the pictures of `key` where `lift` is not of it yet. Those that could not be drawn, `failed`, are not tried again.
pub(crate) fn bring(lift: &mut Option<Lift>, failed: &mut Option<LiftKey>, key: LiftKey, make: impl FnOnce(LiftKey) -> Option<Lift>) {
    if failed.as_ref() == Some(&key) || lift.as_ref().is_some_and(|l| l.key == key && !l.made) {
        return;
    }
    *lift = make(key.clone());
    *failed = lift.is_none().then_some(key);
}

impl Lift {
    /// Its pictures are gone with the graphics device.
    pub(super) fn forget_pictures(&mut self) {
        self.textures.iter_mut().for_each(PlaceGhostTexture::clear);
    }

    /// The pictures for `lifted`, drawn as the map is; `None` where they cannot be drawn, and the outline alone goes along. `others` are the
    /// objects moved besides, which are drawn moving by themselves, and `reach` the box round all that is drawn of what goes along.
    pub(crate) fn of(
        key: LiftKey,
        lifted: &Lifted,
        (others, reach): (&[ObjectId], Option<GridRect>),
        look: &Look,
        packs: &[Arc<Pack>],
        fonts: &Fonts,
    ) -> Option<Lift> {
        let cancel = CancelToken::new();
        let list = |map: &Map, covers: GridRect| {
            let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
            let view = View { id: key.0, map, packs, fonts, workers: &InOrder };
            build_display_list(view, look, Lod::FULL, covers, &Partition::none(), &mut work).ok().map(|b| b.list)
        };
        let of = |list: &DisplayList, items| DisplayList::new(items, list.defs().clone(), list.view_id(), list.lod()).ok();
        let around = |by: i64| {
            let (lo, hi) = (lifted.ground.min(), lifted.ground.max());
            let rooms = GridRect::new(
                GridPoint::new(lo.x.saturating_sub(by), lo.y.saturating_sub(by)),
                GridPoint::new(hi.x.saturating_add(by), hi.y.saturating_add(by)),
            );
            reach.map_or(rooms, |r| rooms.union(r))
        };
        // A door swings, and a table stands, a little past the walls.
        let (wide, near) = (around(lifted.cell.saturating_mul(3) / 2), around(lifted.cell / 2));
        let along = |id: ObjectId| id == lifted.plan || lifted.along.contains(&id);
        let gone: BTreeSet<ObjectId> = lifted.along.iter().chain(others).copied().collect();
        let (rooms, ground) = (list(&lifted.rooms, wide)?, list(&lifted.ground_map, near)?);
        Some(Lift {
            by: [0.0; 2],
            made: false,
            rooms: PlaceGhost { list: of(&rooms, only(rooms.items(), &along))?, covers: wide },
            ground: PlaceGhost { list: of(&ground, without(ground.items(), &gone))?, covers: near },
            textures: Default::default(),
            key,
        })
    }

    /// The area of the map the pictures lie on.
    pub(super) fn areas(&self) -> [Option<GridRect>; 2] {
        let to = |p: GridPoint| {
            let (x, y) = p.to_mu();
            super::transform::grid([x.0 + self.by[0], y.0 + self.by[1]])
        };
        let there = to(self.rooms.covers.min()).zip(to(self.rooms.covers.max())).map(|(a, b)| GridRect::new(a, b));
        [Some(self.ground.covers), there]
    }

    pub(super) fn paint(&mut self, painter: &Painter, on: &OnScreen) {
        let [ground, rooms] = &mut self.textures;
        ground.paint(painter.ctx(), painter, on, &self.ground, [0.0; 2], GROUND);
        rooms.paint(painter.ctx(), painter, on, &self.rooms, self.by, ROOMS);
    }

    /// Whether both are drawn.
    pub(crate) fn drawn(&self) -> bool {
        self.textures.iter().all(|t| t.bytes() > 0)
    }

    /// What the pictures hold, in bytes, for the session's caches.
    pub(super) fn bytes(&self) -> u64 {
        self.textures.iter().fold(0, |sum, t| sum.saturating_add(t.bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What cannot be drawn is tried once, not at every frame of the drag; another view or other rooms are tried again.
    #[test]
    fn pictures_that_cannot_be_drawn_are_not_tried_again() {
        let (mut lift, mut failed, mut tries) = (None, None, 0);
        let (first, other) = ((ViewId(1), vec![1], true), (ViewId(2), vec![1], true));
        for (key, so_far) in [(&first, 1), (&first, 1), (&other, 2), (&other, 2)] {
            bring(&mut lift, &mut failed, key.clone(), |_| {
                tries += 1;
                None
            });
            assert_eq!(tries, so_far);
        }
    }
}
