//! The navigator: the whole map, small, with the canvas's view as a rectangle. Where the canvas shows the whole map by itself, it
//! is not drawn over a part of it.

use egui::{Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2};

use std::collections::BTreeMap;

use fantasymapcraft_doc::CoreKind;

use super::tiles::texture;
use super::{Canvas, Scene, TILE_BYTES};
use crate::i18n::tr;
use crate::theme::{LAYER_PICTURE, NAVIGATOR, Tokens};

/// Where the navigator of a map of `extent` lies on the canvas `rect`.
pub(super) fn navigator_rect(rect: Rect, extent: [f64; 4]) -> Rect {
    let (w, h) = (extent[2] - extent[0], extent[3] - extent[1]);
    // In a small canvas (large text, a small window) it leaves the map room.
    let side = NAVIGATOR.min(rect.width() / 2.0).min(rect.height() / 2.0).max(1.0);
    let k = f64::from(side) / w.max(h);
    let size = Vec2::new((w * k) as f32, (h * k) as f32);
    Rect::from_min_size(rect.max - size - Vec2::splat(12.0), size)
}

/// How much of the map's edge may be out of view with the map still taken to be seen whole, in points: a map fitted to its canvas
/// stays so when a bar takes another line.
const EDGE: f32 = 8.0;

/// The navigator's own id in the canvas's `ui`.
pub(super) fn navigator_id(ui: &Ui) -> egui::Id {
    ui.scope_id().with("navigator")
}

impl Canvas {
    /// Where the navigator is on the canvas `rect` of a map of `extent`: nowhere while the whole map is in view, but for
    /// [`EDGE`], and it would cover some of it. Where only an open side panel lies over a part of the map, what is left of that is not
    /// covered either: it goes to the left of the map if there is the room, and is back in its corner as the panel closes.
    pub(super) fn navigator_shown(&self, rect: Rect, extent: [f64; 4]) -> Option<Rect> {
        let r = navigator_rect(rect, extent);
        let map = Rect::from_min_max(self.to_screen(rect, [extent[0], extent[1]]), self.to_screen(rect, [extent[2], extent[3]]));
        if self.beside > 0.0 && rect.with_max_x(rect.right() + self.beside).contains_rect(map.shrink(EDGE)) {
            let left = r.translate(Vec2::new(rect.left() + 12.0 - r.left(), 0.0));
            return [r, left].into_iter().find(|r| !map.intersects(r.expand(3.0)));
        }
        (!rect.contains_rect(map.shrink(EDGE)) || !map.intersects(r.expand(3.0))).then_some(r)
    }

    /// The navigator: the whole map, small, with the canvas's view as a rectangle; a click moves
    /// the view there. Its picture is drawn where it is not shown too: the layers' are drawn with it.
    pub(super) fn navigator(&mut self, ui: &mut Ui, rect: Rect, scene: Scene<'_>, extent: [f64; 4]) {
        let view = scene.view;
        let t = Tokens::get(ui.ctx());
        let r = navigator_rect(rect, extent);
        let (size, k) = (r.size(), f64::from(r.width()) / (extent[2] - extent[0]));
        let px = |s: f32| (s.round() as u32).max(1);
        // Each layer's picture (R5 V3g): `LAYER_PICTURE` points high, the map's shape, at most
        // twice as wide, in pixels.
        let ppp = ui.ctx().pixels_per_point();
        let tall = LAYER_PICTURE * ppp;
        let picture = [px((tall * size.x / size.y.max(1.0)).min(2.0 * tall)), px(tall)];
        let needed = u64::from(px(size.x)) * u64::from(px(size.y)) * 4;
        if self.overview_needs != needed {
            self.overview_needs = needed;
            self.select.set_room(self.index_room());
        }
        let tiles = u64::try_from(self.tiles.len()).unwrap_or(u64::MAX).saturating_mul(TILE_BYTES);
        // The layers' pictures are asked for only when one for every core layer fits beside the
        // navigator's, the tiles and the caches `trim` cannot let go (the hit index, the
        // reference picture, the coast treatments…); else the tabs show none (blank, as for an
        // empty layer) until there is room and the map is drawn again.
        let layers = u64::try_from(scene.map.layers().len()).unwrap_or(u64::MAX);
        let pictures = layers.saturating_mul(u64::from(picture[0]) * u64::from(picture[1]) * 4);
        let room = self.allowance.saturating_sub(tiles).saturating_sub(self.kept_beside());
        let picture = (needed.saturating_add(pictures) <= room).then_some(picture);
        // Drawn again for a new view or coast treatments or edges that arrived, not while a new
        // view waits for them (the old picture kept, as the tiles keep theirs).
        let drawn = (view, self.redraws());
        // It must fit beside the tiles, and beside what `trim` cannot let go; where the two
        // together leave too little, `trim` lets tiles go once it is drawn.
        let fits = needed <= self.allowance.saturating_sub(tiles.max(self.kept_beside()));
        if self.overview.as_ref().is_none_or(|(v, _)| *v != drawn) && !self.coast_hold && fits {
            // Drawn on the tile lane, never here: when the tiles on screen cover the map, from
            // their list (the same batch's), else built for the map alone. The old picture is
            // shown until then.
            let (covered, _) = self.tiles_on_screen(ui, rect, scene.map, extent);
            let e = scene.map.meta().extent;
            let covers = covered.is_some_and(|a| a.contains(e.min()) && a.contains(e.max()));
            if let Some(mut pixels) = self.overview_of(drawn, px(size.x), px(size.y), covers, picture) {
                // The allowance may have shrunk, or the caches `trim` cannot let go grown, while
                // they were drawn: pictures that no longer fit beside those with the navigator's
                // are let go, so `trim` can always make room for what is kept.
                if pixels.bytes() > self.allowance.saturating_sub(self.kept_beside()) {
                    pixels.layers.clear();
                }
                self.overview_short = pixels.short;
                self.overview = Some((drawn, texture(ui.ctx(), "navigator".into(), &pixels.map)));
                self.pictures = pixels
                    .layers
                    .iter()
                    .map(|(k, p)| (*k, (texture(ui.ctx(), format!("layer picture {}", k.id()), p), fantasymapcraft_base::blake3::hash(p.rgba()))))
                    .collect::<BTreeMap<_, _>>();
                // Its image takes its share of the allowance now, from the tiles if need be.
                self.trim();
            }
        } else {
            self.overview_want = None;
            self.overview_ready = None;
        }
        let Some(r) = self.navigator_shown(rect, extent) else { return };
        let response = ui.interact(r, navigator_id(ui), Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Image, true, tr("Navigator: the whole map; the rectangle is what the canvas shows. Click to move there."))
        });
        let painter = ui.painter_at(rect);
        painter.rect_filled(r.expand(2.0), t.r(), t.card);
        if let Some((_, tex)) = &self.overview {
            painter.image(tex.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        let tl = self.to_map(rect, rect.min);
        let br = self.to_map(rect, rect.max);
        let on = |p: [f64; 2]| Pos2::new(r.min.x + ((p[0] - extent[0]) * k) as f32, r.min.y + ((p[1] - extent[1]) * k) as f32);
        let shown = Rect::from_min_max(on(tl), on(br)).intersect(r);
        painter.rect_stroke(shown, 0.0, Stroke::new(2.0, t.marker), egui::StrokeKind::Inside);
        painter.rect_stroke(r.expand(2.0), t.r(), Stroke::new(1.0, t.card_border), egui::StrokeKind::Outside);
        if response.clicked()
            && let Some(at) = response.interact_pointer_pos()
        {
            self.center = [extent[0] + f64::from(at.x - r.min.x) / k, extent[1] + f64::from(at.y - r.min.y) / k];
        }
    }
}

impl Canvas {
    /// Core layer `core`'s picture alone (R5 V3g), drawn with the navigator's: `None` while none
    /// is drawn, and for a layer the map draws nothing of.
    pub(crate) fn layer_picture(&self, core: CoreKind) -> Option<egui::load::SizedTexture> {
        self.pictures.get(&core).map(|(t, _)| egui::load::SizedTexture::from_handle(t))
    }

    /// Tests: a digest of layer `core`'s picture's pixels, if it has one.
    pub(crate) fn layer_picture_digest(&self, core: CoreKind) -> Option<[u8; 32]> {
        self.pictures.get(&core).map(|(_, d)| *d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::gpu::{PixelGrid, Route};
    use fantasymapcraft_derive::{CancelToken, NoProgress, ViewId};
    use fantasymapcraft_engine::{Authority, Caller, Session};

    /// A new world map's session.
    fn world() -> Session {
        let mut session = Session::new().with_look(fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap());
        fantasymapcraft_tools::registry()
            .unwrap()
            .invoke(&mut session, "map.new", serde_json::json!({"kind": "world"}), &Authority::without_files(Caller::Ui), &CancelToken::new(), &NoProgress)
            .unwrap();
        session
    }

    /// A canvas over `map` on the GPU route, to exercise its residency policy without an atlas or
    /// an adapter.
    fn canvas_over(map: &fantasymapcraft_doc::Map) -> Canvas {
        let e = map.meta().extent;
        let (min, max) = (e.min(), e.max());
        Canvas {
            route: Route::Gpu { device: "test".into(), software: true },
            grid: Some(PixelGrid { q: 1024, offset: [min.x / 1024, min.y / 1024] }),
            px: [((max.x - min.x) / 1024 + 2) as u32, ((max.y - min.y) / 1024 + 2) as u32],
            ..Default::default()
        }
    }

    /// The navigator asks the tile lane for its picture; the lane draws it (from the tiles' list,
    /// as the map is covered), the frame takes it, and the navigator shows it.
    fn pump(canvas: &mut Canvas, ui: &mut Ui, scene: Scene<'_>, extent: [f64; 4]) {
        let rect = ui.max_rect();
        canvas.navigator(ui, rect, scene, extent);
        let (covered, _) = canvas.tiles_on_screen(ui, rect, scene.map, extent);
        canvas.ask(scene, &[], covered, None, None, false);
        assert!(canvas.lane.wait(std::time::Duration::from_secs(120)), "the lane drew the picture");
        canvas.take_lane(scene, 0);
        canvas.navigator(ui, rect, scene, extent);
    }

    /// R5 V3g, review: the layers' pictures are asked for only when they fit beside the
    /// navigator's and the caches the canvas cannot let go, and are let go when the allowance
    /// shrank while they were drawn; the ledger never holds more than the allowance.
    #[test]
    fn the_layers_pictures_come_only_when_they_fit_and_go_when_the_allowance_shrinks() {
        let session = world();
        let map = session.map().unwrap();
        let scene =
            Scene { map, view: ViewId(1), look: session.look().unwrap(), packs: session.packs(), fonts: fantasymapcraft_derive::Fonts::none(), gpu: None };
        let mut canvas = canvas_over(map);
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let extent = [0.0, 0.0, 100.0, 100.0];
            canvas.allowance = u64::MAX / 2;
            pump(&mut canvas, ui, scene, extent);
            assert!(!canvas.pictures.is_empty(), "with room, the layers that draw something have pictures");
            let with = canvas.overview_bytes();
            let one = canvas.pictures.values().map(|(t, _)| (t.size()[0] * t.size()[1] * 4) as u64).max().unwrap();
            canvas.pictures.clear();
            let alone = canvas.overview_bytes();
            assert!(alone < with, "the pictures are counted");
            let listed = canvas.listed.as_ref().map_or(0, |l| l.bytes());
            let tight = alone + listed;
            // First arrival with no room for them: the navigator's picture alone.
            canvas.allowance = tight;
            pump(&mut canvas, ui, Scene { view: ViewId(2), ..scene }, extent);
            assert!(canvas.overview.is_some() && canvas.pictures.is_empty(), "no room, no pictures");
            assert!(canvas.bytes() <= tight, "within the allowance");
            // Asked with room, the allowance cut while they are drawn: let go on arrival.
            canvas.allowance = u64::MAX / 2;
            let rect = ui.max_rect();
            let scene = Scene { view: ViewId(3), ..scene };
            canvas.navigator(ui, rect, scene, extent);
            let (covered, _) = canvas.tiles_on_screen(ui, rect, map, extent);
            canvas.ask(scene, &[], covered, None, None, false);
            assert!(canvas.lane.wait(std::time::Duration::from_secs(120)), "the lane drew the pictures");
            canvas.set_allowance(tight);
            canvas.take_lane(scene, 0);
            canvas.navigator(ui, rect, scene, extent);
            assert!(canvas.overview.as_ref().is_some_and(|(k, _)| k.0 == ViewId(3)), "the new picture is shown");
            assert!(canvas.pictures.is_empty(), "the pictures that no longer fit are let go");
            assert!(canvas.bytes() <= tight, "within the shrunk allowance");
            // Room for one picture a core layer beside the navigator's only if the ghosts'
            // texture, which `trim` cannot let go, is not counted: none asked.
            let all = alone + one * map.layers().len() as u64;
            let side = 256u32;
            let rows = u32::try_from((all - alone).div_ceil(4 * u64::from(side))).unwrap();
            canvas.ghosts = super::super::overlay::Ghosts::holding(ui.ctx(), [side, rows]);
            let ghosts = canvas.ghosts.bytes();
            let beside = all + ghosts - 1;
            canvas.set_allowance(beside);
            pump(&mut canvas, ui, Scene { view: ViewId(4), ..scene }, extent);
            assert!(canvas.overview.as_ref().is_some_and(|(k, _)| k.0 == ViewId(4)), "the new picture is shown");
            assert!(canvas.pictures.is_empty(), "no room beside the ghosts, no pictures");
            assert!(canvas.bytes() <= beside, "within the allowance, the ghosts counted");
        });
        output.textures_delta.clear();
    }

    #[test]
    fn replacing_the_overview_keeps_the_shared_list_and_counts_the_new_image() {
        let session = world();
        let map = session.map().unwrap();
        let scene =
            Scene { map, view: ViewId(1), look: session.look().unwrap(), packs: session.packs(), fonts: fantasymapcraft_derive::Fonts::none(), gpu: None };
        let mut canvas = canvas_over(map);
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let rect = ui.max_rect();
            let extent = [0.0, 0.0, 100.0, 100.0];
            pump(&mut canvas, ui, scene, extent);
            let listed = canvas.listed.as_ref().unwrap().bytes();
            let old = canvas.overview_bytes();
            assert!(listed > 0 && old > 0);
            for (view, extent) in [(2, extent), (3, [0.0, 0.0, 100.0, 50.0])] {
                canvas.allowance = old + listed;
                assert!(canvas.allowance < 2 * old + listed, "only one overview fits beside the list");
                let scene = Scene { view: ViewId(view), ..scene };
                let before = canvas.builds();
                pump(&mut canvas, ui, scene, extent);
                assert!(canvas.listed.is_some(), "replacing the overview keeps the freshly built list");
                let new = canvas.overview_bytes();
                assert_eq!(canvas.bytes(), new + listed, "the ledger counts the replacement and the list");
                if view == 3 {
                    assert!(new < old, "a smaller replacement reduces the accounted bytes");
                }
                // The next consumer, the tiles on screen, is drawn from the navigator's list, as the
                // frame's next batch is: the list is not built again.
                let (covered, _) = canvas.tiles_on_screen(ui, rect, map, extent);
                let wants = canvas.wants_on_screen(map);
                assert!(!wants.is_empty(), "tiles on screen");
                canvas.ask(scene, &wants, covered, None, None, false);
                assert!(canvas.lane.wait(std::time::Duration::from_secs(120)), "the lane drew the tiles");
                canvas.take_lane(scene, 0);
                assert!(!canvas.ready.is_empty(), "a tile was drawn");
                assert_eq!(canvas.builds() - before, 1, "the list is built once for the picture and the tiles");
                canvas.ready.clear();
            }
        });
        output.textures_delta.clear();
    }
}
