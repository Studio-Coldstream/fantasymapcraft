//! Small pictures of what a choice makes, beside its name: the kinds of mountain, hill and tree a spray brush has, and the classes
//! of road, each as the look in use draws it on the map's ground (a sea route on the sea). Drawn once on a background [`Worker`]
//! for the packs, the look and the colours they are of; until they are there each keeps its place, plain.

use std::collections::BTreeMap;
use std::sync::Arc;

use egui::{Context, TextureHandle, TextureOptions, Ui, vec2};
use fantasymapcraft_derive::{Backend, Budget, CancelToken, InOrder, LeaveOut, Lod, NoProgress, Output, Partition, Pixels, Target, View, ViewId, Work};
use fantasymapcraft_doc::{Map, MapKind, MapLook, PackRef};
use fantasymapcraft_engine::{Authority, Caller, Registry, Session};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_pack::{ItemId, Look, Pack};
use serde_json::json;

use super::library::{CacheKey, collect_slots, mode_of, render_filling};
use crate::app::Editor;
use crate::canvas::brush::Brush;
use crate::canvas::spray::{KINDS, spray_slots};
use crate::canvas::steps::RoadClass;
use crate::jobs::Worker;
use crate::theme::Tokens;

/// How large one is on the bar and in Properties, in points.
pub(crate) const SIZE: egui::Vec2 = vec2(28.0, 19.0);
/// How large where the pointer rests on its choice.
const LARGE: egui::Vec2 = vec2(144.0, 98.0);
/// The pixels it is drawn on.
const PX: [u32; 2] = [288, 196];
/// The kinds whose first drawing looks like another kind's when it is small: the drawing shown instead, by its place among the slot's,
/// and how much of it, about its middle, the small picture shows. Low mountains are told by their several low peaks, hatched ones by
/// their strokes.
const CLOSER: [(&str, usize, f64); 2] = [("terrain.mountain.low", 0, 1.0), ("terrain.mountain.low.hatched.short", 1, 0.7)];

/// What a picture is of: the slot a brush sprays, or a class of road.
type Of = String;

fn of_road(class: RoadClass) -> Of {
    format!("route {}", class.as_param())
}

/// What the worker draws from.
struct Job {
    map: MapKind,
    packs: Vec<Arc<Pack>>,
    look: Look,
    /// The map's own look, with its changes to the colours, and the packs it names.
    own: (MapLook, Vec<PackRef>),
    symbols: Vec<(Of, usize, ItemId)>,
    roads: Vec<RoadClass>,
}

#[derive(Default)]
pub(crate) struct KindPictures {
    key: Option<CacheKey>,
    worker: Option<Worker<Vec<(Of, Pixels)>>>,
    /// Each as it is beside its name, and large.
    pictures: BTreeMap<Of, [TextureHandle; 2]>,
    /// How many pixels the small ones have, as many as the screen shows them on: fewer or more would break their thin lines.
    small: [usize; 2],
}

impl KindPictures {
    /// The bytes its pictures hold, for the session's cache ledger.
    pub(crate) fn bytes(&self) -> u64 {
        self.pictures.values().flatten().map(|t| t.size().iter().fold(4u64, |n, side| n.saturating_mul(*side as u64))).fold(0, u64::saturating_add)
    }

    /// Follows what `map` in `look` draws from, and takes the pictures once they are drawn.
    fn follow(&mut self, ctx: &Context, registry: &Arc<Registry>, map: &Map, packs: &[Arc<Pack>], look: Option<&Look>) {
        let mode = mode_of(map.kind());
        let key = CacheKey::of(mode, packs, look, &map.look().overrides);
        let small = [SIZE.x, SIZE.y].map(|side| (side * ctx.pixels_per_point()).round().clamp(1.0, 512.0) as usize);
        if self.key.as_ref() != Some(&key) || self.small != small {
            *self = KindPictures { key: Some(key), small, ..KindPictures::default() };
            if let Some(look) = look {
                // Found among the packs the map asks, drawn from all there are.
                let asked = fantasymapcraft_derive::map_packs(map, packs, fantasymapcraft_derive::map_look(map, packs));
                let drawn = collect_slots(&asked, mode, Some(look));
                let first = |brush: &Brush| spray_slots(*brush, &asked, mode).ok()?.into_iter().next();
                let among_all =
                    |(of, at, item): (Of, usize, ItemId)| Some((of, asked.get(at).and_then(|a| packs.iter().position(|p| Arc::ptr_eq(p, a)))?, item));
                let symbols = KINDS
                    .iter()
                    .filter_map(first)
                    .filter_map(|slot| drawn.iter().find(|e| e.slot == slot).map(|e| e.job()))
                    .map(|job| shown_of(&asked, job))
                    .filter_map(among_all)
                    .collect();
                let job = Job {
                    map: map.kind(),
                    packs: packs.to_vec(),
                    look: look.clone(),
                    own: (map.look().clone(), map.packs().to_vec()),
                    symbols,
                    roads: RoadClass::offered(map.kind()).to_vec(),
                };
                let registry = Arc::clone(registry);
                // Without them the choices are told by their names alone.
                self.worker = Worker::start_waking("pictures of kinds", ctx.clone(), move |cancel| job.draw(&registry, cancel)).ok();
            }
        }
        let Some(done) = self.worker.as_ref().and_then(Worker::poll) else { return };
        self.worker = None;
        for (of, p) in done.unwrap_or_default() {
            let size = [p.width(), p.height()].map(|n| usize::try_from(n).unwrap_or(1));
            let large = egui::ColorImage::from_rgba_premultiplied(size, p.rgba());
            let load = |image| ctx.load_texture("picture of a kind", image, TextureOptions::LINEAR);
            let part = CLOSER.iter().find(|(slot, ..)| *slot == of).map_or(1.0, |(.., part)| *part);
            self.pictures.insert(of, [smaller(&large, self.small, part), large].map(load));
        }
    }
}

/// The drawing `job` shows, or where that looks like another kind's the one [`CLOSER`] names, if its pack has as many.
fn shown_of(packs: &[Arc<Pack>], (slot, pack, item): (Of, usize, ItemId)) -> (Of, usize, ItemId) {
    let other = CLOSER.iter().find(|(of, ..)| *of == slot).and_then(|(_, n, _)| packs.get(pack)?.symbols().filter(|s| s.slot().as_str() == slot).nth(*n));
    let item = other.map_or(item, |symbol| symbol.id().clone());
    (slot, pack, item)
}

/// The middle `part` of `image` on `w` by `h` pixels, each of the mean colour of what it covers.
fn smaller(image: &egui::ColorImage, [w, h]: [usize; 2], part: f64) -> egui::ColorImage {
    // The pixels of a side `full` long that the `i`th of `n` covers, one at least.
    let covered = |i: usize, n: usize, full: usize| {
        let at = |i: usize| (full as f64 * ((1.0 - part) / 2.0 + part * i as f64 / n as f64)).round() as usize;
        at(i)..at(i + 1).max(at(i) + 1).min(full)
    };
    let mean = |i: usize| {
        let (across, down) = (covered(i % w, w, image.size[0]), covered(i / w, h, image.size[1]));
        let (mut sum, mut many) = ([0usize; 4], 0usize);
        for (x, y) in down.flat_map(|y| across.clone().map(move |x| (x, y))) {
            let colour = image.pixels.get(y * image.size[0] + x).copied().unwrap_or_default().to_array();
            sum.iter_mut().zip(colour).for_each(|(sum, c)| *sum += usize::from(c));
            many += 1;
        }
        let [r, g, b, a] = sum.map(|c| u8::try_from(c / many.max(1)).unwrap_or(u8::MAX));
        egui::Color32::from_rgba_premultiplied(r, g, b, a)
    };
    egui::ColorImage::new([w, h], (0..w * h).map(mean).collect())
}

impl Job {
    fn draw(&self, registry: &Registry, cancel: &CancelToken) -> Vec<(Of, Pixels)> {
        let mode = mode_of(self.map);
        let of = |(slot, pack, item): &(Of, usize, ItemId)| {
            let pixels = render_filling(PX, &self.packs, (&self.look, &self.own.0.overrides), mode, (*pack, item), cancel)?;
            Some((slot.clone(), pixels))
        };
        let symbols: Vec<_> = self.symbols.iter().filter_map(of).collect();
        let roads = self.roads.iter().filter_map(|class| Some((of_road(*class), self.road(registry, *class, cancel)?)));
        symbols.into_iter().chain(roads).collect()
    }

    /// A piece of a road of `class`, as a map in this look has it.
    fn road(&self, registry: &Registry, class: RoadClass, cancel: &CancelToken) -> Option<Pixels> {
        let mut session = Session::new().with_packs(self.packs.iter().cloned()).with_look(self.look.clone());
        let authority = Authority::without_files(Caller::Ui);
        let mut run = |tool: &str, params| registry.invoke(&mut session, tool, params, &authority, cancel, &NoProgress).ok();
        run("map.new", json!({ "kind": self.map }))?;
        if self.map == MapKind::World && class != RoadClass::SeaRoute {
            run("land.fill_polygon", json!({}))?;
        }
        run("route.draw", json!({ "class": class.as_param(), "steps": [[-120, 14], [-20, 3], [20, -3], [120, -14]] }))?;
        let map = session.map()?.with_look(self.own.0.clone(), self.own.1.clone()).ok()?;
        // As much of it as shows its line, its edges and its dashes.
        let wide = if self.map == MapKind::City { 40 } else { 16 };
        let at = |x: i64, y: i64| GridPoint::new(x * fantasymapcraft_base::QUANTA_PER_MU, y * fantasymapcraft_base::QUANTA_PER_MU);
        let high = wide * i64::from(PX[1]) / i64::from(PX[0]);
        let area = GridRect::new(at(-wide, -high), at(wide, high));
        let fonts = fantasymapcraft_derive::Fonts::none();
        let view = View { id: ViewId(0), map: &map, packs: &self.packs, fonts, workers: &InOrder };
        let mut work = Work::new(Budget::default(), cancel, &NoProgress);
        let built =
            fantasymapcraft_derive::build_display_list_leaving_out(view, &self.look, LeaveOut::PICKING, Lod::FULL, area, &Partition::none(), &mut work).ok()?;
        let target = Target::raster(area, PX[0], PX[1]).ok()?;
        match fantasymapcraft_render::CpuBackend.render(&built.list, target, cancel, &NoProgress).ok()? {
            Output::Pixels(p) => Some(p),
            _ => None,
        }
    }
}

/// A picture as a choice shows it.
#[derive(Clone)]
pub(crate) struct Shown {
    textures: Option<[TextureHandle; 2]>,
    ground: egui::Color32,
}

/// What a choice is beside its name.
pub(crate) struct About {
    /// Before its name; none where there is no room.
    pub(crate) picture: Option<Shown>,
    /// What is said where the pointer rests, under the picture made large, and read after its name; none: the picture alone.
    pub(crate) told: Option<String>,
    /// Whether it cannot be chosen, `told` saying why.
    pub(crate) missing: bool,
    /// Whether the picture is shown beside the name too.
    pub(crate) beside: bool,
}

/// What each choice of a row is.
pub(crate) type AboutOf<'a, T> = &'a mut dyn FnMut(&Ui, T) -> About;

impl About {
    /// `words`, with the picture before them where there is room.
    pub(crate) fn button<'a>(&self, words: egui::RichText) -> egui::Button<'a> {
        match self.picture.as_ref().filter(|_| self.beside) {
            Some(shown) => egui::Button::new((shown.image(SIZE), words)),
            None => egui::Button::new(words),
        }
    }

    /// Says what it is on the choice's button `r`, named `label`.
    pub(crate) fn tell(&self, r: egui::Response, label: &str) -> egui::Response {
        let words = self.told.as_deref().unwrap_or(label);
        if let Some(told) = &self.told {
            r.ctx.accesskit_node_builder(r.id, |n| n.set_description(told.as_str()));
        }
        let r = r.on_disabled_hover_text(words);
        match &self.picture {
            Some(shown) => r.on_hover_ui(|ui| shown.told(ui, words)),
            None => r.on_hover_text(words),
        }
    }
}

impl Shown {
    /// Nothing but `colour`.
    pub(crate) fn plain(colour: fantasymapcraft_pack::Colour) -> Shown {
        let fantasymapcraft_pack::Colour([r, g, b, _]) = colour;
        Shown { textures: None, ground: egui::Color32::from_rgb(r, g, b) }
    }

    /// Beside a choice's name, `size` points large; plain where there is none yet.
    pub(crate) fn image(&self, size: egui::Vec2) -> egui::Image<'static> {
        // A pixel of egui's own, white, stands in.
        let which = usize::from(size.x > SIZE.x);
        let texture = self.textures.as_ref().map_or(egui::TextureId::default(), |t| t[which].id());
        let image = egui::Image::new((texture, size)).fit_to_exact_size(size).corner_radius(2.0);
        match self.textures {
            Some(_) => image.bg_fill(self.ground),
            None => image.uv(egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::ZERO)).tint(self.ground),
        }
    }

    /// The same large, over `words`, where the pointer rests.
    pub(crate) fn told(&self, ui: &mut Ui, words: &str) {
        if self.textures.is_some() {
            ui.add(self.image(LARGE));
        }
        ui.label(words);
    }
}

impl Editor {
    /// The picture of what `brush` sprays.
    pub(crate) fn picture_of_brush(&mut self, ui: &Ui, brush: Brush) -> Shown {
        let slot = self.spray_mix(brush).ok().and_then(|slots| slots.into_iter().next()).unwrap_or_default();
        self.picture_of(ui, &slot)
    }

    /// The picture of a road of `class`.
    pub(crate) fn picture_of_road(&mut self, ui: &Ui, class: RoadClass) -> Shown {
        self.picture_of(ui, &of_road(class))
    }

    fn picture_of(&mut self, ui: &Ui, of: &str) -> Shown {
        if let Some(map) = self.session.view().0 {
            self.kind_pictures.follow(ui.ctx(), &self.registry, map, self.session.packs(), self.session.look());
        }
        let fantasymapcraft_pack::Colour([r, g, b, _]) = self.biome_colour(None);
        let ground = if self.session.look().is_some() { egui::Color32::from_rgb(r, g, b) } else { Tokens::get(ui.ctx()).field };
        Shown { textures: self.kind_pictures.pictures.get(of).cloned(), ground }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As small as they are on the bar, the kinds of mountains are told apart without their names: low ones stand lower than the usual,
    /// hatched ones are the darkest, fine ones the palest.
    #[test]
    fn the_small_pictures_of_mountains_tell_their_kinds_apart() {
        let packs: Vec<_> = fantasymapcraft_tools::packs::host_packs().unwrap().to_vec();
        for (pack, look) in [("world-parchment", "parchment"), ("world-pencil", "graphite")] {
            let look = packs.iter().find(|p| p.manifest().id.as_str() == pack).and_then(|p| p.looks().find(|l| l.id.as_str() == look)).unwrap();
            let mode = mode_of(MapKind::World);
            let drawn = collect_slots(&packs, mode, Some(look));
            // How many of its rows are drawn on, and how dark it is on white.
            let seen = |brush: Brush| -> (usize, u64) {
                let slot = spray_slots(brush, &packs, mode).unwrap().remove(0);
                let (_, at, item) = shown_of(&packs, drawn.iter().find(|e| e.slot == slot).unwrap().job());
                let p = render_filling(PX, &packs, (look, &Default::default()), mode, (at, &item), &CancelToken::new()).unwrap();
                let image = egui::ColorImage::from_rgba_premultiplied([PX[0] as usize, PX[1] as usize], p.rgba());
                let part = CLOSER.iter().find(|(of, ..)| *of == slot).map_or(1.0, |(.., part)| *part);
                let small = smaller(&image, [SIZE.x as usize, SIZE.y as usize], part);
                let rows = small.pixels.chunks(small.size[0]).filter(|row| row.iter().any(|c| c.a() > 40)).count();
                (rows, small.pixels.iter().map(|c| u64::from(c.a()) * 3 - u64::from(c.r()) - u64::from(c.g()) - u64::from(c.b())).sum())
            };
            let [usual, low, hatched, fine] = [Brush::Mountains, Brush::LowMountains, Brush::HatchedMountains, Brush::FineMountains].map(seen);
            assert!(low.0 < usual.0, "{pack}: low {low:?}, usual {usual:?}");
            assert!(hatched.1 > low.1 && low.1 > fine.1, "{pack}: hatched {hatched:?}, low {low:?}, fine {fine:?}");
        }
    }
}
