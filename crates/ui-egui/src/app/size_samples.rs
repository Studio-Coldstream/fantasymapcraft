//! What the start screen's picture shows for size: a mountain, a village and a name (on a City map a house, a tree and a name, on
//! a Battle map a table, a chest and a name), each as large as it is first placed on the map of these choices.
//!
//! The picture's worker draws each once, alone and see-through, at the scales a new map has. The frame lays them over the
//! picture at the scales chosen, so they grow and shrink as a scale is moved, and no land is made anew for it: the picture of a
//! recipe is the same at every scale ([`StartRecipe::unscaled`]).

use egui::{Context, Pos2, Rect, TextureHandle, TextureOptions, vec2};
use fantasymapcraft_base::Seed;
use fantasymapcraft_derive::pack::SlotId;
use fantasymapcraft_derive::{Backend, Budget, CancelToken, DisplayList, NoProgress, Output, Pixels, Target, View, ViewId, Work};
use fantasymapcraft_doc::{CoreKind, Map, MapKind, Payload, SymbolChoice, Xform};
use fantasymapcraft_engine::{Authority, Caller, Registry, Session};
use fantasymapcraft_geom::{GridPoint, GridRect};
use serde_json::json;

use super::sizes::name_share;
use super::start::StartRecipe;
use crate::i18n::tr;

/// The longer side a sample is drawn at, in pixels.
const SIDE: u32 = 256;
/// What the samples of a picture take at most, as textures and while they are handed over.
pub(crate) const BYTES: u64 = 3 * 3 * SIDE as u64 * SIDE as u64 * 4;

/// The symbols shown for each kind of map: the first of each list a pack has.
fn slots(kind: MapKind) -> [&'static [&'static str]; 2] {
    match kind {
        MapKind::World => [&["terrain.mountain"], &["settlement.village"]],
        MapKind::City => [&["town.house.medium", "town.house"], &["town.tree"]],
        MapKind::Battle => [&["prop.table"], &["prop.chest"]],
    }
}

/// What they are, under the picture.
pub(crate) fn caption(kind: MapKind) -> &'static str {
    match kind {
        MapKind::World => tr("For size: a mountain, a village and a name as you will first place them."),
        MapKind::City => tr("For size: a house, a tree and a name as you will first place them."),
        MapKind::Battle => tr("For size: a table, a chest and a name as you will first place them."),
    }
}

/// One of them as its worker drew it, and what it covers in map units, its foot at 0, 0.
pub(crate) struct Drawn {
    name: bool,
    pixels: Pixels,
    covers: [f64; 4],
}

/// The samples of a picture as its worker made them.
pub(crate) struct Made {
    samples: Vec<Drawn>,
    /// Where they stand, as shares of the map's width and height: on land, if there is any.
    spot: [f64; 2],
    /// The map's width in map units.
    wide: f64,
}

/// The samples of the picture shown.
pub(crate) struct Samples {
    of: Vec<(bool, TextureHandle, [f64; 4])>,
    spot: [f64; 2],
    wide: f64,
}

/// Draws them for the map of `session`. What cannot be drawn is left out: the picture is shown all the same.
pub(crate) fn make(registry: &Registry, session: &Session, cancel: &CancelToken) -> Option<Made> {
    let map = session.map()?;
    let look = session.look_for(Some(map))?.clone();
    let mut work = Work::new(Budget::default(), cancel, &NoProgress);
    let mut samples = Vec::new();
    let core = match map.kind() {
        MapKind::World => CoreKind::WorldTerrain,
        MapKind::City => CoreKind::CityBuildings,
        MapKind::Battle => CoreKind::BattleProps,
    };
    let scale = map.effective_scale(map.layer(core)?.insert_into, false);
    for of in slots(map.kind()) {
        let drawn = of.iter().find_map(|slot| {
            let slot = fantasymapcraft_tools::symbol::slot_ref(&SlotId::new(*slot).ok()?).ok()?;
            let choice = SymbolChoice::Slot { slot, variant_seed: Seed(1) };
            let at = Xform::at(GridPoint::new(0, 0));
            fantasymapcraft_derive::instance_list(session.packs(), &look, Some(map), &choice, &at, scale, &mut work).ok().flatten()
        });
        samples.extend(drawn.and_then(|(list, covers)| render(&list, covers, false, cancel)));
    }
    samples.extend(name(registry, session, cancel));
    let extent = map.meta().extent;
    let (lo, hi) = (extent.min().to_mu(), extent.max().to_mu());
    Some(Made { samples, spot: spot(map), wide: (hi.0.0 - lo.0.0).max(1.0) })
}

/// A name in the style a first one has, drawn on a copy of the map.
fn name(registry: &Registry, session: &Session, cancel: &CancelToken) -> Option<Drawn> {
    let mut session = session.clone();
    let map = session.map()?;
    let look = session.look_for(Some(map))?.clone();
    let style = fantasymapcraft_tools::label::styles(&look, &fantasymapcraft_derive::map_text_packs(map, session.packs(), Some(&look))).into_iter().next()?;
    let params = json!({ "text": tr("Harrowmere"), "style": style, "anchor": { "point": [0.0, 0.0] } });
    registry.invoke(&mut session, "label.add", params, &Authority::without_files(Caller::Ui), cancel, &NoProgress).ok()?;
    let map = session.map()?;
    let id = map.max_id()?;
    let fonts = session.fonts().ok()?;
    let view = View { id: ViewId(0), map, packs: session.packs(), fonts, workers: &fantasymapcraft_derive::InOrder };
    let mut work = Work::new(Budget::default(), cancel, &NoProgress);
    let (list, covers) = fantasymapcraft_derive::labels_list(view, &look, &[id], &mut work).ok().flatten()?;
    render(&list, covers, true, cancel)
}

fn render(list: &DisplayList, covers: GridRect, name: bool, cancel: &CancelToken) -> Option<Drawn> {
    let (lo, hi) = (covers.min().to_mu(), covers.max().to_mu());
    let (w, h) = (hi.0.0 - lo.0.0, hi.1.0 - lo.1.0);
    let k = f64::from(SIDE) / w.max(h).max(f64::MIN_POSITIVE);
    let px = |v: f64| ((v * k).round() as u32).clamp(1, SIDE);
    let target = Target::raster(covers, px(w), px(h)).ok()?;
    let Output::Pixels(pixels) = fantasymapcraft_render::CpuBackend.render(list, target, cancel, &NoProgress).ok()? else { return None };
    Some(Drawn { name, pixels, covers: [lo.0.0, lo.1.0, hi.0.0, hi.1.0] })
}

/// Where on the map they stand: the middle of the widest stretch of land near its centre, or the centre where there is no land.
fn spot(map: &Map) -> [f64; 2] {
    const N: usize = 24;
    let extent = map.meta().extent;
    let (lo, hi) = (extent.min(), extent.max());
    let at = |i: usize, from: i64, to: i64| from as f64 + (i as f64 + 0.5) / N as f64 * (to - from) as f64;
    let mut land = [[false; N]; N];
    let of_land = map.layer(CoreKind::WorldLand).into_iter().flat_map(|l| l.nodes.iter().flat_map(|n| n.objects()));
    for region in of_land.filter_map(|id| match map.object(*id)?.payload() {
        Payload::Painted { painted, .. } => Some(painted.outline.to_region()),
        _ => None,
    }) {
        for (row, cells) in land.iter_mut().enumerate() {
            let y = at(row, lo.y, hi.y);
            for (column, cell) in cells.iter_mut().enumerate() {
                let x = at(column, lo.x, hi.x);
                let crosses = |(a, b): (GridPoint, GridPoint)| {
                    let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
                    (ay > y) != (by > y) && x < ax + (y - ay) / (by - ay) * (bx - ax)
                };
                *cell |= region.rings().flat_map(|r| r.edges()).filter(|e| crosses(*e)).count() % 2 == 1;
            }
        }
    }
    // How much land lies round a cell, a little more counting than being near the centre.
    let round = |row: usize, column: usize| {
        let near = |i: usize, by: usize| i.saturating_sub(by)..=(i + by).min(N - 1);
        near(row, 3).flat_map(|r| near(column, 5).map(move |c| (r, c))).filter(|(r, c)| land[*r][*c]).count() as f64
    };
    let middle = (N as f64 - 1.0) / 2.0;
    let far = |row: usize, column: usize| {
        let (x, y) = (column as f64 - middle, row as f64 - middle);
        (x * x + y * y).sqrt()
    };
    let cells = (0..N).flat_map(|r| (0..N).map(move |c| (r, c))).filter(|(r, c)| land[*r][*c]);
    let best = cells.max_by(|a, b| (round(a.0, a.1) - far(a.0, a.1)).total_cmp(&(round(b.0, b.1) - far(b.0, b.1))));
    best.map_or([0.5, 0.5], |(r, c)| [(c as f64 + 0.5) / N as f64, (r as f64 + 0.5) / N as f64])
}

impl Samples {
    pub(crate) fn of(made: Made, ctx: &Context) -> Samples {
        let texture = |d: Drawn| {
            let image = egui::ColorImage::from_rgba_premultiplied([d.pixels.width() as usize, d.pixels.height() as usize], d.pixels.rgba());
            (d.name, ctx.load_texture("size sample", image, TextureOptions::LINEAR), d.covers)
        };
        Samples { of: made.samples.into_iter().map(texture).collect(), spot: made.spot, wide: made.wide }
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.of.iter().map(|(_, t, _)| (t.size()[0] * t.size()[1] * 4) as u64).sum()
    }

    /// Where each is drawn over the picture in `rect`, at the scales of `recipe`: the symbols side by side on their feet, the
    /// name under them, and whether it is the name.
    pub(crate) fn places(&self, recipe: &StartRecipe, rect: Rect) -> Vec<(bool, Rect)> {
        let own = recipe.unscaled();
        let symbols = recipe.map_scale * recipe.symbol_scale / own.symbol_scale;
        let names = recipe.map_scale * name_share(recipe.symbol_scale / own.symbol_scale) / 100.0;
        let on_screen = f64::from(rect.width()) / self.wide;
        let middle = rect.min + vec2((self.spot[0] * f64::from(rect.width())) as f32, (self.spot[1] * f64::from(rect.height())) as f32);
        let size = |covers: &[f64; 4], k: f64| covers.map(|v| (v * k * on_screen) as f32);
        // Their gap is the first one's quarter, so they keep apart alike at every scale.
        let symbols: Vec<[f32; 4]> = self.of.iter().filter(|s| !s.0).map(|s| size(&s.2, symbols)).collect();
        let gap = symbols.first().map_or(0.0, |c| (c[2] - c[0]) / 4.0);
        let all = symbols.iter().map(|c| c[2] - c[0] + gap).sum::<f32>() - gap;
        let (mut x, mut foot) = (middle.x - all / 2.0, middle.y);
        let mut out = Vec::new();
        for c in &symbols {
            out.push((false, Rect::from_min_max(Pos2::new(x, middle.y + c[1]), Pos2::new(x + c[2] - c[0], middle.y + c[3]))));
            x += c[2] - c[0] + gap;
            foot = foot.max(middle.y + c[3]);
        }
        for c in self.of.iter().filter(|s| s.0).map(|s| size(&s.2, names)) {
            let (w, h) = (c[2] - c[0], c[3] - c[1]);
            out.push((true, Rect::from_min_size(Pos2::new(middle.x - w / 2.0, foot + h / 4.0), vec2(w, h))));
        }
        out
    }

    /// Whether they can be made out over a picture as large as `rect`: the name can be read, which is the smallest of them.
    pub(crate) fn legible(&self, recipe: &StartRecipe, rect: Rect) -> bool {
        const LEAST: f32 = 7.0;
        self.places(recipe, rect).iter().any(|(name, at)| *name && at.height() >= LEAST)
    }

    /// Lays them over the picture in `rect`.
    pub(crate) fn paint(&self, ui: &egui::Ui, recipe: &StartRecipe, rect: Rect) {
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        // The symbols come first in both.
        let textures = self.of.iter().filter(|s| !s.0).chain(self.of.iter().filter(|s| s.0));
        for ((_, at), (_, texture, _)) in self.places(recipe, rect).into_iter().zip(textures) {
            painter.image(texture.id(), at, whole, egui::Color32::WHITE);
        }
    }
}
