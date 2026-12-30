//! Both sides' frames as [`Picture`]s: the wet one composited by `gpu` from an offscreen overlay and
//! read back, the dry one built by `derive`'s painted builder and drawn by `render` (the CPU
//! reference), or, for one dry tile while the stroke is open, its ink shapes drawn by `render` as
//! the painted builder draws them (each level a fill in the layer's ink at its tone).

use std::sync::Arc;

use fantasymapcraft_base::{Explain, Limits, MapId, Seed};
use fantasymapcraft_base::{Mu, Quanta};
use fantasymapcraft_brush_model::{Base, BrushRef, Entry, EntryContent, Mode, Outline, Painted, Recipe};
use fantasymapcraft_derive::{
    Backend, Brushes, Budget, CancelToken, DisplayList, Item, Lod, NoProgress, Output, Paint, Partition, PathStyle, Pixels, RunKind, Target, View, ViewId,
    Work, build_painted_list,
};
use fantasymapcraft_doc::{
    Bookkeeping, CoreKind, Folds, Map, MapKind, MapMeta, ObjectContent, PackItemRef, PaintedKind, PaperParams, PaperSheet, Payload, RefId,
};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon, Polygon, Ring, Winding};
use fantasymapcraft_gpu::{Compositor, Frame, Gpu, Placed, TILE, TargetRun, TileAtlas, TileKey, WetOverlay, read_back, target_texture};
use fantasymapcraft_marks::{InkShapes, MarkEntry, RibbonBudget, TileKey as BrushTile, compose_in, ribbon_ink, stored_body};
use fantasymapcraft_pack::{CoastStyle, Colour, Look, Pack};
use fantasymapcraft_region::Lod as EdgeLod;
use fantasymapcraft_render::CpuBackend;

use super::measure::{Picture, Rect};

/// The look the corpus is drawn in: paper, land with its ink, and water's ink (no water fill, so
/// the open ground stays the calibrated paper rather than a lower-contrast sea; B.3a reads only
/// the water ink). No water line: B.3 covers the stroke's own ink only (consequences are B.3a).
/// The land is filled dark, as dark as the ink: the development look's land lies within ΔE 10 of
/// its paper, so a coast pixel that flipped from land to paper would pass C5's worst-pixel bound
/// unseen.
pub const LOOK: &str = r##"
id = "conformance"
name = "Conformance"
mode = "world"

[styles."world.paper"]
fill = "#f0e6d0"

[styles."world.land"]
fill = "#5a4630"
ink = "#3b2f22"

[styles."world.water"]
ink = "#3d6470"
"##;

/// B.3a's look: [`LOOK`] with the development look's water line around land (1.5 map units out,
/// 0.15 wide, `engine::looks`), drawn in the water's ink. Only the consequence rows use it, so the
/// B.3 frames stay without a line.
pub fn water_look() -> String {
    LOOK.replacen("[styles.\"world.land\"]\n", "[styles.\"world.land\"]\nwater_line = { distance = 1.5, width = 0.15 }\n", 1)
}

/// The paper's seed, which the Dry brush's tooth reads (`brush::Look::new`'s `paper`).
pub const PAPER_SEED: Seed = Seed(11);
/// The smallest feature of the corpus's maps, in map units (a new map's default, as the rig's).
pub const MIN_FEATURE_MU: f64 = 0.5;
/// The map's extent, in map units: the recording's map with room around it.
const EXTENT_MU: i64 = 8192;

/// The colours both sides draw with, from [`LOOK`].
#[derive(Clone, Copy, Debug)]
pub struct Colours {
    pub paper: [u8; 4],
    pub ink: [u8; 4],
    pub land: [u8; 4],
}

impl Colours {
    pub fn of(look: &Look) -> Result<Colours, String> {
        let style = |k: &str| {
            let key = fantasymapcraft_pack::StyleKey::new(k).map_err(|e| say(&e))?;
            look.styles.get(&key).ok_or_else(|| format!("the look has no style {k}"))
        };
        let fill = |k: &str| style(k).and_then(|s| s.fill.map(|c| c.0).ok_or_else(|| format!("{k} has no fill")));
        let ink = style("world.land")?.ink.map(|c| c.0).ok_or("world.land has no ink")?;
        // The corpus's paper is fresh (tint 0), so the sheet keeps the look's paper fill (D105).
        Ok(Colours { paper: fill("world.paper")?, ink, land: fill("world.land")? })
    }
}

/// How the view lies on the map: its top-left corner (quanta) and quanta per pixel, `width ×
/// height` pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewRect {
    pub origin: [i64; 2],
    pub qpp: i64,
    pub width: u32,
    pub height: u32,
}

impl ViewRect {
    /// The view of `bounds` (quanta) at `qpp` quanta per pixel, its corner on whole pixels.
    pub fn around(bounds: [i64; 4], qpp: i64) -> ViewRect {
        let x0 = bounds[0].div_euclid(qpp) * qpp;
        let y0 = bounds[1].div_euclid(qpp) * qpp;
        let width = ((bounds[2] - x0) / qpp + 1).clamp(1, i64::from(u32::MAX)) as u32;
        let height = ((bounds[3] - y0) / qpp + 1).clamp(1, i64::from(u32::MAX)) as u32;
        ViewRect { origin: [x0, y0], qpp, width, height }
    }

    /// The same number of pixels at `qpp`, centred on `centre` (quanta).
    pub fn zoomed(&self, qpp: i64, centre: [f64; 2]) -> ViewRect {
        let x0 = ((centre[0] - f64::from(self.width) / 2.0 * qpp as f64) / qpp as f64).floor() as i64 * qpp;
        let y0 = ((centre[1] - f64::from(self.height) / 2.0 * qpp as f64) / qpp as f64).floor() as i64 * qpp;
        ViewRect { origin: [x0, y0], qpp, ..*self }
    }

    pub fn area(&self) -> GridRect {
        GridRect::new(
            GridPoint::new(self.origin[0], self.origin[1]),
            GridPoint::new(self.origin[0] + i64::from(self.width) * self.qpp, self.origin[1] + i64::from(self.height) * self.qpp),
        )
    }

    pub fn wet(&self) -> Result<fantasymapcraft_gpu::WetView, String> {
        fantasymapcraft_gpu::WetView::new([self.origin[0] as f64, self.origin[1] as f64], self.qpp as f64).map_err(|e| e.to_string())
    }

    /// The pixels of a rectangle of the map (quanta), within the view.
    pub fn pixels_of(&self, r: GridRect) -> Rect {
        let px = |v: i64, o: i64, max: u32| ((v - o).div_euclid(self.qpp)).clamp(0, i64::from(max)) as u32;
        let pxc = |v: i64, o: i64, max: u32| ((v - o + self.qpp - 1).div_euclid(self.qpp)).clamp(0, i64::from(max)) as u32;
        Rect {
            x0: px(r.min().x, self.origin[0], self.width),
            y0: px(r.min().y, self.origin[1], self.height),
            x1: pxc(r.max().x, self.origin[0], self.width),
            y1: pxc(r.max().y, self.origin[1], self.height),
        }
    }

    /// The map rectangle of pixels `rect`.
    pub fn area_of(&self, rect: Rect) -> GridRect {
        let at = |x: u32, y: u32| GridPoint::new(self.origin[0] + i64::from(x) * self.qpp, self.origin[1] + i64::from(y) * self.qpp);
        GridRect::new(at(rect.x0, rect.y0), at(rect.x1, rect.y1))
    }

    /// The pixels of a brush tile.
    pub fn tile(&self, tile: BrushTile) -> Rect {
        tile.rect().map_or(Rect { x0: 0, y0: 0, x1: 0, y1: 0 }, |r| self.pixels_of(r))
    }
}

/// What the GPU draws with: one device, one compositor, one atlas for a target's own tiles.
pub struct Wet {
    pub gpu: Gpu,
    compositor: Compositor,
    atlas: TileAtlas,
    next_surface: u32,
    own: Vec<TileKey>,
    /// Tiles uploaded by [`Wet::upload`], freed by [`Wet::release`].
    uploaded: std::collections::BTreeSet<TileKey>,
}

/// Premultiplied, rounded.
pub fn premultiplied(c: [u8; 4]) -> [u8; 4] {
    let a = f64::from(c[3]) / 255.0;
    [(f64::from(c[0]) * a).round() as u8, (f64::from(c[1]) * a).round() as u8, (f64::from(c[2]) * a).round() as u8, c[3]]
}

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

impl Wet {
    pub fn new(gpu: Gpu) -> Result<Wet, String> {
        let compositor = Compositor::new(&gpu, FORMAT).map_err(|e| e.to_string())?;
        let atlas = TileAtlas::new(&gpu, fantasymapcraft_gpu::MAX_SLOTS).map_err(|e| e.to_string())?;
        Ok(Wet { gpu, compositor, atlas, next_surface: 1, own: Vec::new(), uploaded: Default::default() })
    }

    /// Uploads `own` (a target's dry layer without the paper, the view's size) as tiles, freeing the
    /// tiles of the last upload; refused past the atlas.
    pub fn own_tiles(&mut self, own: &Pixels) -> Result<Vec<Placed>, String> {
        for key in self.own.drain(..) {
            self.atlas.remove(key);
        }
        let surface = self.next_surface;
        self.next_surface += 1;
        let mut placed = Vec::new();
        let (w, h) = (own.width(), own.height());
        for row in 0..h.div_ceil(TILE) {
            for col in 0..w.div_ceil(TILE) {
                let (x0, y0) = (col * TILE, row * TILE);
                let (tw, th) = ((w - x0).min(TILE), (h - y0).min(TILE));
                let mut rgba = Vec::with_capacity((tw * th * 4) as usize);
                for y in y0..y0 + th {
                    let i = ((y * w + x0) * 4) as usize;
                    rgba.extend_from_slice(&own.rgba()[i..i + (tw * 4) as usize]);
                }
                let key = TileKey { surface, col: col as i32, row: row as i32 };
                self.atlas.upload(&self.gpu, key, &Pixels::new(tw, th, rgba).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                self.own.push(key);
                placed.push(Placed { key, x: x0 as i32, y: y0 as i32 });
            }
        }
        Ok(placed)
    }

    /// The overlay composited as `target`'s run (`mode`, `colour` straight sRGB; `own` its dry
    /// tiles) over the paper: the frame's colour (premultiplied sRGB RGBA8).
    pub fn colour(&mut self, overlay: &WetOverlay, mode: Mode, colour: [u8; 4], own: &[Placed], paper: [u8; 4]) -> Result<Vec<u8>, String> {
        let (w, h) = (overlay.width(), overlay.height());
        let run = TargetRun::new(RunKind::Target(overlay.target()), mode, premultiplied(colour), false).map_err(|e| e.to_string())?.with_own(own.to_vec());
        let frame = Frame::new(w, h, Some(paper), None, vec![run.into()]).map_err(|e| e.to_string())?;
        let canvas = target_texture(&self.gpu, w, h, FORMAT).map_err(|e| e.to_string())?;
        self.compositor.draw(&self.gpu, &self.atlas, &[overlay], &frame, &canvas).map_err(|e| e.to_string())?;
        Ok(read_back(&self.gpu, canvas.texture()).map_err(|e| e.to_string())?.into_rgba())
    }

    /// A surface number for tiles of the caller's own (each consequence set has one).
    pub fn surface(&mut self) -> u32 {
        let s = self.next_surface;
        self.next_surface += 1;
        s
    }

    /// `tile` into the atlas under `key`; refused past the atlas.
    pub fn upload(&mut self, key: TileKey, tile: &Pixels) -> Result<(), String> {
        self.atlas.upload(&self.gpu, key, tile).map_err(|e| e.to_string())?;
        self.uploaded.insert(key);
        Ok(())
    }

    /// Frees `key`'s slot.
    pub fn remove(&mut self, key: TileKey) {
        self.atlas.remove(key);
        self.uploaded.remove(&key);
    }

    /// Frees every tile [`Wet::upload`] holds (a case's end, whatever it ended on).
    pub fn release(&mut self) {
        for key in std::mem::take(&mut self.uploaded) {
            self.atlas.remove(key);
        }
    }

    /// `frame` composited (its runs' tiles from the atlas, no overlay) and read back: premultiplied
    /// sRGB RGBA8.
    pub fn composite(&mut self, frame: &Frame) -> Result<Vec<u8>, String> {
        let canvas = target_texture(&self.gpu, frame.width(), frame.height(), FORMAT).map_err(|e| e.to_string())?;
        self.compositor.draw(&self.gpu, &self.atlas, &[], frame, &canvas).map_err(|e| e.to_string())?;
        Ok(read_back(&self.gpu, canvas.texture()).map_err(|e| e.to_string())?.into_rgba())
    }

    /// An overlay's coverage (or opacity, for a lattice look) read back, one byte a pixel.
    pub fn coverage(&self, overlay: &WetOverlay) -> Result<Vec<u8>, String> {
        overlay.read_coverage(&self.gpu).map_err(|e| e.to_string())
    }
}

fn say(e: &impl Explain) -> String {
    e.message().english()
}

/// The painted object a scene's target becomes: its entries and, for land, its stored outline.
pub struct Object {
    pub kind: PaintedKind,
    /// The settled base, if the stack was settled (P1b-O6).
    pub base: Option<Base>,
    pub entries: Vec<Entry>,
    pub outline: Outline,
}

/// A map holding `object` on the land layer, with or without its paper sheet.
fn map_of(object: &Object, paper: bool) -> Result<Map, String> {
    let mut bk = Bookkeeping::default();
    let q = 1024;
    let meta = MapMeta {
        id: MapId::from_bytes([7; 16]),
        kind: MapKind::World,
        title: "Conformance".into(),
        extent: GridRect::new(GridPoint::new(-EXTENT_MU * q, -EXTENT_MU * q), GridPoint::new(EXTENT_MU * q, EXTENT_MU * q)),
        seed: PAPER_SEED,
        grid: None,
        min_feature_mu: MIN_FEATURE_MU,
        limits: Limits::default(),
    };
    let mut map = Map::new(meta, &mut bk).map_err(|e| say(&e))?;
    if paper {
        let sheet = PaperSheet {
            id: bk.ids.allocate().map_err(|e| say(&e))?,
            preset: PackItemRef { pack: RefId::new("development").map_err(|e| say(&e))?, id: RefId::new("plain").map_err(|e| say(&e))? },
            recipe_version: 1,
            params: PaperParams { folds: Folds { cols: 0, rows: 0 }, ..PaperParams::default() },
            seed: PAPER_SEED,
            surface: None,
        };
        map = map.with_paper(Some(sheet)).map_err(|e| say(&e))?;
    }
    let painted = Painted { base: object.base.clone(), entries: object.entries.clone(), outline: object.outline.clone() };
    let content = ObjectContent::new("Target", Payload::Painted { kind: object.kind, painted });
    Ok(map.with_new_object(CoreKind::WorldLand, None, content, &mut bk).map_err(|e| say(&e))?.0)
}

/// The dry side: `object` built by the painted builder and drawn by `render` over `view`, over the
/// paper, with each tone level's coverage ([`level_masks`]); with the builder's notices, in words.
pub fn dry_picture(object: &Object, pack: &Pack, look: &Look, view: &ViewRect, levels: usize) -> Result<(Picture, Vec<String>), String> {
    let area = view.area();
    let brushes = Brushes {
        packs: &[std::sync::Arc::new(pack.clone())],
        pinned: &[],
        edge_lod: EdgeLod { mu_per_px: view.qpp as f64 / 1024.0 },
        compose: BooleanBudget::default(),
    };
    let cancel = CancelToken::new();
    let map = map_of(object, true)?;
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let built = build_painted_list(
        View { id: ViewId(1), map: &map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
        look,
        &brushes,
        Lod::FULL,
        area,
        &Partition::none(),
        &mut work,
    )
    .map_err(|e| say(&e))?;
    let notices = built.notices.iter().map(say).collect();
    let rgba = render_list(&built.list, area, view.width, view.height)?.into_rgba();
    let levels = level_masks(object, pack, look, view, levels)?;
    Ok((Picture { width: view.width, height: view.height, rgba, levels }, notices))
}

/// Each tone level of `object`'s dry ink drawn alone over `view`, its coverage one byte a pixel,
/// lowest level first (`levels` of them). A mark group's levels are composed as the painted
/// builder composes them (each `Add` ribbon's `brush::ribbon_ink`, each `Remove` entry's body as an
/// eraser, `brush::compose_in`), each level's paths then drawn alone; a region has one level, its
/// detailed outline, which the painted builder draws without the paper.
pub fn level_masks(object: &Object, pack: &Pack, look: &Look, view: &ViewRect, levels: usize) -> Result<Vec<Vec<u8>>, String> {
    let area = view.area();
    if object.kind == PaintedKind::Region {
        let brushes = Brushes {
            packs: &[std::sync::Arc::new(pack.clone())],
            pinned: &[],
            edge_lod: EdgeLod { mu_per_px: view.qpp as f64 / 1024.0 },
            compose: BooleanBudget::default(),
        };
        let cancel = CancelToken::new();
        let map = map_of(object, false)?;
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let built = build_painted_list(
            View { id: ViewId(1), map: &map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
            look,
            &brushes,
            Lod::FULL,
            area,
            &Partition::none(),
            &mut work,
        )
        .map_err(|e| say(&e))?;
        return Ok(vec![render_list(&built.list, area, view.width, view.height)?.rgba().chunks(4).map(|p| p[3]).collect()]);
    }
    let limits = Limits::default();
    let min_feature = Mu(MIN_FEATURE_MU);
    enum Part<'a> {
        Ink(InkShapes, &'a Recipe, &'a BrushRef),
        Erase(MultiPolygon),
    }
    let mut parts = Vec::new();
    for entry in &object.entries {
        let EntryContent::Ribbon(r) = &**entry else { continue };
        let recipe = pack.brush(r.brush.id.as_str()).ok_or_else(|| format!("the pack has no brush {}", r.brush.id.as_str()))?;
        let budget = RibbonBudget::of(recipe);
        match r.mode {
            Mode::Add => parts.push(Part::Ink(ribbon_ink(r, recipe, PAPER_SEED, min_feature, &limits, &budget).map_err(|e| say(&e))?, recipe, &r.brush)),
            Mode::Remove => parts.push(Part::Erase(stored_body(r, recipe, min_feature, &limits, &budget.body).map_err(|e| say(&e))?)),
        }
    }
    let entries: Vec<MarkEntry<'_, ()>> = parts
        .iter()
        .map(|p| match p {
            Part::Ink(shapes, recipe, brush) => MarkEntry::Ink { shapes, compose: recipe.compose, brush, role: () },
            Part::Erase(body) => MarkEntry::Erase { body },
        })
        .collect();
    let bounds = parts
        .iter()
        .filter_map(|p| match p {
            Part::Ink(shapes, ..) => shapes.silhouette.bounds(),
            Part::Erase(_) => None,
        })
        .reduce(GridRect::union);
    let paths = match bounds {
        Some(rect) => compose_in(&entries, rect, &limits, &BooleanBudget::default()).map_err(|e| say(&e))?,
        None => Vec::new(),
    };
    (0..levels)
        .map(|k| {
            let items: Vec<Item> = paths.iter().filter(|p| p.level == k).map(|p| fill(Arc::new(p.shape.clone()), [0xff; 4])).collect();
            let list = DisplayList::new(items, Default::default(), ViewId(1), Lod::FULL).map_err(|e| say(&e))?;
            Ok(render_list(&list, area, view.width, view.height)?.rgba().chunks(4).map(|p| p[3]).collect())
        })
        .collect()
}

/// The dry derivation of `object`'s consequences over `view` (B.3a.6): the painted builder's
/// consequence groups (its water line) in `look`, drawn alone by `render` (premultiplied, no
/// paper).
pub fn water_picture(object: &Object, pack: &Pack, look: &Look, view: &ViewRect) -> Result<Pixels, String> {
    let area = view.area();
    let brushes = Brushes {
        packs: &[std::sync::Arc::new(pack.clone())],
        pinned: &[],
        edge_lod: EdgeLod { mu_per_px: view.qpp as f64 / 1024.0 },
        compose: BooleanBudget::default(),
    };
    let cancel = CancelToken::new();
    let map = map_of(object, false)?;
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let built = build_painted_list(
        View { id: ViewId(1), map: &map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
        look,
        &brushes,
        Lod::FULL,
        area,
        &Partition::none(),
        &mut work,
    )
    .map_err(|e| say(&e))?;
    fn consequences(items: &[Item], out: &mut Vec<Item>) {
        for item in items {
            match item {
                Item::Group { consequence: true, .. } => out.push(item.clone()),
                Item::Group { items, .. } => consequences(items, out),
                _ => {}
            }
        }
    }
    let mut lines = Vec::new();
    consequences(built.list.items(), &mut lines);
    let list = DisplayList::new(lines, Default::default(), ViewId(1), Lod::FULL).map_err(|e| say(&e))?;
    render_list(&list, area, view.width, view.height)
}

/// `line` (a water line's rings) stroked `width` quanta wide in `ink` (straight sRGB) over the map
/// rectangle `area` at `w × h` pixels, as the canvas's tiles draw it: premultiplied, no paper.
pub fn line_pixels(line: &Arc<MultiPolygon>, width: Quanta, ink: [u8; 4], area: GridRect, w: u32, h: u32) -> Result<Pixels, String> {
    let item = Item::Path { geom: Arc::clone(line), style: PathStyle::Stroke { width }, paint: Paint::Solid(Colour(ink)) };
    let items = if line.is_empty() { Vec::new() } else { vec![item] };
    items_pixels(items, area, w, h)
}

/// `items` (in drawing order) drawn by `render` over the map rectangle `area` at `w × h` pixels:
/// premultiplied, no paper.
pub fn items_pixels(items: Vec<Item>, area: GridRect, w: u32, h: u32) -> Result<Pixels, String> {
    let list = DisplayList::new(items, Default::default(), ViewId(1), Lod::FULL).map_err(|e| say(&e))?;
    render_list(&list, area, w, h)
}

/// `look` with `coast` as its land style's coast table (a case file's, R5 CO1b B2); `look` itself
/// without one.
pub fn with_coast(look: &Look, coast: Option<CoastStyle>) -> Result<Look, String> {
    let mut out = look.clone();
    if coast.is_some() {
        let key = fantasymapcraft_pack::StyleKey::new("world.land").map_err(|e| say(&e))?;
        out.styles.get_mut(&key).ok_or("the look has no style world.land")?.coast = coast;
    }
    Ok(out)
}

/// A target's dry layer without the paper (premultiplied), for the wet frame's own tiles.
pub fn dry_layer(object: &Object, pack: &Pack, look: &Look, view: &ViewRect) -> Result<Pixels, String> {
    let area = view.area();
    let brushes = Brushes {
        packs: &[std::sync::Arc::new(pack.clone())],
        pinned: &[],
        edge_lod: EdgeLod { mu_per_px: view.qpp as f64 / 1024.0 },
        compose: BooleanBudget::default(),
    };
    let cancel = CancelToken::new();
    let map = map_of(object, false)?;
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let built = build_painted_list(
        View { id: ViewId(1), map: &map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
        look,
        &brushes,
        Lod::FULL,
        area,
        &Partition::none(),
        &mut work,
    )
    .map_err(|e| say(&e))?;
    render_list(&built.list, area, view.width, view.height)
}

fn render_list(list: &DisplayList, area: GridRect, w: u32, h: u32) -> Result<Pixels, String> {
    let target = Target::raster(area, w, h).map_err(|e| say(&e))?;
    match CpuBackend.render(list, target, &CancelToken::new(), &NoProgress).map_err(|e| say(&e))? {
        Output::Pixels(p) => Ok(p),
        _ => Err("render gave no pixels".into()),
    }
}

fn fill(geom: Arc<MultiPolygon>, c: [u8; 4]) -> Item {
    Item::Path { geom, style: PathStyle::Fill, paint: Paint::Solid(Colour(c)) }
}

fn rect_polygon(area: GridRect) -> Result<Arc<MultiPolygon>, String> {
    let (a, b) = (area.min(), area.max());
    let ring = Ring::new([(a.x, a.y), (b.x, a.y), (b.x, b.y), (a.x, b.y)].map(|(x, y)| GridPoint::new(x, y)), &Limits::default()).map_err(|e| say(&e))?;
    Ok(Arc::new(MultiPolygon::new([Polygon::new(ring.with_winding(Winding::CounterClockwise), [])])))
}

/// `shapes` drawn over the pixels `rect` of `view` as the painted builder draws a mark group's
/// levels (a fill per level in `ink` at its tone) over the paper, with each level's coverage drawn
/// alone: a picture of `rect`'s size.
pub fn ink_picture(shapes: &InkShapes, ink: [u8; 4], paper: [u8; 4], view: &ViewRect, rect: Rect) -> Result<Picture, String> {
    shapes_picture(shapes.levels.iter().map(|l| (l.shape.clone(), l.tone)).collect(), ink, paper, view, rect)
}

/// A region's detailed outline in `fill` over the pixels `rect` of `view`, as the painted builder
/// draws it, over the paper and alone.
pub fn region_picture(region: MultiPolygon, colour: [u8; 4], paper: [u8; 4], view: &ViewRect, rect: Rect) -> Result<Picture, String> {
    shapes_picture(vec![(region, 1.0)], colour, paper, view, rect)
}

fn shapes_picture(levels: Vec<(MultiPolygon, f64)>, colour: [u8; 4], paper: [u8; 4], view: &ViewRect, rect: Rect) -> Result<Picture, String> {
    let area = view.area_of(rect);
    let (w, h) = (rect.x1 - rect.x0, rect.y1 - rect.y0);
    let toned = |c: [u8; 4], tone: f64| [c[0], c[1], c[2], (f64::from(c[3]) * tone.clamp(0.0, 1.0)).round() as u8];
    let levels: Vec<(Arc<MultiPolygon>, f64)> = levels.into_iter().map(|(s, t)| (Arc::new(s), t)).collect();
    let draw = |items: Vec<Item>| -> Result<Pixels, String> {
        let list = DisplayList::new(items, Default::default(), ViewId(1), Lod::FULL).map_err(|e| say(&e))?;
        render_list(&list, area, w, h)
    };
    let mut items = vec![fill(rect_polygon(area)?, paper)];
    items.extend(levels.iter().filter(|(s, _)| !s.is_empty()).map(|(s, t)| fill(Arc::clone(s), toned(colour, *t))));
    let rgba = draw(items)?.into_rgba();
    let masks = levels
        .iter()
        .map(|(s, _)| {
            let alone = if s.is_empty() { Vec::new() } else { vec![fill(Arc::clone(s), [0xff; 4])] };
            Ok(draw(alone)?.rgba().chunks(4).map(|p| p[3]).collect())
        })
        .collect::<Result<Vec<Vec<u8>>, String>>()?;
    Ok(Picture { width: w, height: h, rgba, levels: masks })
}

/// The pixels of `rect` of `p`, as a picture of the rectangle's size.
pub fn crop(p: &Picture, rect: Rect) -> Picture {
    let r = rect.clip(p.width, p.height);
    let (w, h) = (r.x1.saturating_sub(r.x0), r.y1.saturating_sub(r.y0));
    let mut out =
        Picture { width: w, height: h, rgba: Vec::with_capacity((w * h * 4) as usize), levels: vec![Vec::with_capacity((w * h) as usize); p.levels.len()] };
    for y in r.y0..r.y1 {
        let i = (y * p.width + r.x0) as usize;
        out.rgba.extend_from_slice(&p.rgba[i * 4..(i + w as usize) * 4]);
        for (o, l) in out.levels.iter_mut().zip(&p.levels) {
            o.extend_from_slice(&l[i..i + w as usize]);
        }
    }
    out
}

/// `base` with `crop` (a picture of `rect`'s size) laid over `rect`.
pub fn patch(base: &Picture, crop: &Picture, rect: Rect) -> Picture {
    let mut out = base.clone();
    for y in rect.y0..rect.y1 {
        for x in rect.x0..rect.x1 {
            let (i, j) = ((y * base.width + x) as usize, ((y - rect.y0) * crop.width + (x - rect.x0)) as usize);
            out.rgba[i * 4..i * 4 + 4].copy_from_slice(&crop.rgba[j * 4..j * 4 + 4]);
            for (o, l) in out.levels.iter_mut().zip(&crop.levels) {
                o[i] = l[j];
            }
        }
    }
    out
}
