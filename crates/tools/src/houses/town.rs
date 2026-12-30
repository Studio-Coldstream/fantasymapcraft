//! The map read as `city` takes a town, and `city`'s plan as patches.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::canon::{canon_sin_cos, to_grid};
use fantasymapcraft_base::{Message, Mu, ObjectId, Seed};
use fantasymapcraft_city::{
    BackKey, BackStyle, CityBudget, Filled, House, HouseKey, HouseKind, Rederived, Row, RowStyle, Side, Standing, Step, StepKey, Street, Town, TreeKey,
    TreeStyle, Yards, fill, fill_near, rederive, rederive_near,
};
use fantasymapcraft_derive::{Budget, CancelToken, NoProgress, Resolved, Resolver, Work};
use fantasymapcraft_doc::object::{ROTATION_STEPS, SCALE_ONE};
use fantasymapcraft_doc::{
    CoreKind, HouseStyle, LayerId, Line, LineShape, Map, MapSettings, MixItem, NodeKind, ObjectContent, PaintedKind, Payload, PlacementOverrides, Quarter,
    RefId, RouteStyle, SlotKey, StreetHouses, StreetSide, StyleOverrides, SymbolChoice, Xform,
};
use fantasymapcraft_engine::ToolError;
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::Pack;

use crate::line::{budget, failed, lit};
use crate::symbol::mode_of;

/// The layers whose symbols houses keep off.
const BUILT: [CoreKind; 2] = [CoreKind::CityBuildings, CoreKind::CityWalls];
/// How many seeds are tried to find every drawing of a slot.
const SEEDS: u64 = 64;

/// How wide a route is drawn, in map units.
pub(crate) fn wide(style: &RouteStyle) -> f64 {
    style.casing_mu.max(style.fill_mu)
}

/// A drawing's id, and its footprint about its anchor at an instance's scale 1, in quanta.
type Drawing = (String, GridRect);
/// A choice that shows one drawing, and that drawing's footprint.
type Shown = (SymbolChoice, GridRect);

/// The way through a gate's drawing at an instance's scale 1 ([`Drawer::gateway`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Gateway {
    /// How wide its own piece of road is drawn, map units.
    pub road: f64,
    /// How wide what stands over that road is, evenly to both sides of it, map units: 0 for a way open to the sky.
    house: f64,
    /// Where the road's middle is, from the anchor along the drawing's width, in quanta.
    middle: f64,
}

/// How much of the house over its way a gate's street takes: the house stands out a little on both sides of it.
const UNDER: f64 = 0.8;

impl Gateway {
    /// The widest street that goes through, map units: one under a gate's house is not seen there, so it may be wider than the
    /// road drawn, nearly as wide as the house.
    pub(crate) fn opening(&self) -> f64 {
        self.road.max(UNDER * self.house)
    }

    /// `footprint`, a gate's about its anchor in quanta, made even about its way by adding ground on the shorter side, as `city` takes it: the
    /// middle of a gate's ground is laid where its street crosses the wall, and a drawing's way is not always in its middle.
    pub(crate) fn even(&self, footprint: GridRect) -> GridRect {
        let (l, r) = (footprint.min(), footprint.max());
        let half = (self.middle - l.x as f64).max(r.x as f64 - self.middle);
        let ends = to_grid(self.middle - half).zip(to_grid(self.middle + half));
        ends.map_or(footprint, |(a, b)| GridRect::new(GridPoint::new(a, l.y), GridPoint::new(b, r.y)))
    }
}

/// What draws symbols on `map`: its packs, its look first.
pub(crate) struct Drawer<'a> {
    packs: &'a [Arc<Pack>],
    resolver: Resolver,
    map: &'a Map,
    /// What each choice in each layer was found to show: a town repeats a few hundreds of times.
    drawn: Vec<(SymbolChoice, LayerId, Option<Drawing>)>,
    /// Every drawing of each slot in each layer.
    slots: Vec<(RefId, LayerId, Vec<Shown>)>,
    /// How far each drawing's walls reach to either side in each layer, in quanta: its parts but its shadow (#871).
    walls: BTreeMap<(String, LayerId), [i64; 2]>,
    /// What of each drawing in each layer stands on the ground, about its anchor at an instance's scale 1, in quanta: the
    /// outline of each piece of its parts but its shadow (#876), those in a role its mode lays over what it falls on
    /// (`pack::Mode::laid_over`), whatever their kind: a side in shade drawn in its own role stands (#880 review).
    grounds: BTreeMap<(String, LayerId), Vec<Vec<GridPoint>>>,
    /// The packs the map names for its symbols ([`named`]).
    named: Vec<(String, bool)>,
    /// What was looked up and may be drawn otherwise once a pack that is not here is: what has no drawing, and each slot another
    /// pack gives than one asked before it.
    lacks: BTreeSet<String>,
}

impl<'a> Drawer<'a> {
    pub(crate) fn new(map: &'a Map, packs: &'a [Arc<Pack>]) -> Self {
        let resolver = fantasymapcraft_derive::build::map_look(map, packs).map_or_else(Resolver::default, |look| Resolver::of(Some(map), packs, look));
        Self {
            packs,
            resolver,
            map,
            drawn: Vec::new(),
            slots: Vec::new(),
            walls: BTreeMap::new(),
            grounds: BTreeMap::new(),
            named: named(map, packs),
            lacks: BTreeSet::new(),
        }
    }

    /// The drawing `choice` shows: its id, and its footprint about its anchor at an instance's
    /// scale 1 in `layer`, in quanta; `None` when no pack draws it.
    pub(crate) fn drawing(&mut self, choice: &SymbolChoice, layer: LayerId) -> Result<Option<Drawing>, ToolError> {
        if let Some((_, _, d)) = self.drawn.iter().find(|(c, l, _)| c == choice && *l == layer) {
            return Ok(d.clone());
        }
        let found = self.look_up(choice, layer)?;
        self.drawn.push((choice.clone(), layer, found.clone()));
        Ok(found)
    }

    fn look_up(&mut self, choice: &SymbolChoice, layer: LayerId) -> Result<Option<Drawing>, ToolError> {
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let found = self.resolver.resolve(self.packs, mode_of(self.map.kind()), choice, &mut work).map_err(|e| ToolError::from_explain(&e))?;
        let Resolved::Art { pack, symbol, .. } = found else {
            self.lacks.insert(match choice {
                SymbolChoice::Slot { slot, .. } => slot.as_str().to_owned(),
                SymbolChoice::Pinned { pack, symbol } => format!("{} {} {} {:?}", symbol.as_str(), pack.id.as_str(), pack.version, pack.content_hash),
            });
            return Ok(None);
        };
        if let SymbolChoice::Slot { slot, .. } = choice {
            let from = self.packs.get(pack).map(|p| p.manifest().id.as_str());
            // Each of them that is asked before and is not here: any that comes back may have it.
            let before = self.named.iter().take_while(|(id, _)| Some(id.as_str()) != from).filter(|(_, here)| !here);
            self.lacks.extend(before.map(|(id, _)| format!("{} {id}", slot.as_str())));
        }
        let k = symbol.info().default_size as f64 / symbol.size().x.max(1) as f64 * self.map.effective_scale(layer, false);
        let anchor = symbol.anchor();
        let mut b: Option<[f64; 4]> = None;
        for p in symbol.footprint().rings().flat_map(|r| r.points()) {
            let (x, y) = ((p.x - anchor.x) as f64 * k, (p.y - anchor.y) as f64 * k);
            b = Some(b.map_or([x, y, x, y], |[l, t, r, u]| [l.min(x), t.min(y), r.max(x), u.max(y)]));
        }
        let Some([l, t, r, u]) = b else { return Ok(None) };
        let (Some(l), Some(t), Some(r), Some(u)) = (to_grid(l), to_grid(t), to_grid(r), to_grid(u)) else { return Ok(None) };
        let id = format!("{pack} {}", symbol.id());
        // The walls: every part but the shadow (in a role the mode lays over what it falls on, whatever the part's kind:
        // #880 review), across the drawing; a line as far as its stroke reaches, half its width either side (#878 review).
        let half = fantasymapcraft_derive::build::symbol_line_width(symbol.size()) as f64 / 2.0;
        let mut across: Option<[f64; 2]> = None;
        let mut ground: Vec<Vec<GridPoint>> = Vec::new();
        let at = |p: &GridPoint| Some(GridPoint::new(to_grid((p.x - anchor.x) as f64 * k)?, to_grid((p.y - anchor.y) as f64 * k)?));
        let over = mode_of(self.map.kind()).laid_over();
        for part in symbol.parts().iter().filter(|p| !over.contains(&p.role)) {
            // What stands on the ground (#876): each piece's outline, holes and all (a hole in a piece is drawn over by
            // another: an outline's, its shape); a line's box, as far as its stroke reaches.
            match &part.geometry {
                fantasymapcraft_pack::Geometry::Fill(region) => {
                    ground.extend(region.polygons().iter().filter_map(|p| p.outer().points().iter().map(at).collect::<Option<Vec<_>>>()));
                }
                fantasymapcraft_pack::Geometry::Line(line) => {
                    let mut b: Option<[f64; 4]> = None;
                    for p in line.points() {
                        let (x, y) = (p.x as f64, p.y as f64);
                        b = Some(b.map_or([x - half, y - half, x + half, y + half], |[l, t, r, u]| {
                            [l.min(x - half), t.min(y - half), r.max(x + half), u.max(y + half)]
                        }));
                    }
                    let to = |v: f64| to_grid(v.round());
                    let corners = b.and_then(|[l, t, r, u]| Some([(to(l)?, to(t)?), (to(r)?, to(t)?), (to(r)?, to(u)?), (to(l)?, to(u)?)]));
                    ground.extend(corners.and_then(|c| c.iter().map(|&(x, y)| at(&GridPoint::new(x, y))).collect::<Option<Vec<_>>>()));
                }
            }
            let (points, reach): (Box<dyn Iterator<Item = &GridPoint>>, f64) = match &part.geometry {
                fantasymapcraft_pack::Geometry::Fill(region) => (Box::new(region.rings().flat_map(|r| r.points())), 0.0),
                fantasymapcraft_pack::Geometry::Line(line) => (Box::new(line.points().iter()), half),
            };
            for p in points {
                let x = (p.x - anchor.x) as f64;
                let (a, b) = ((x - reach) * k, (x + reach) * k);
                across = Some(across.map_or([a, b], |[l, r]| [l.min(a), r.max(b)]));
            }
        }
        if let Some([Some(a), Some(b)]) = across.map(|[a, b]| [to_grid(a), to_grid(b)]) {
            self.walls.insert((id.clone(), layer), [a, b]);
        }
        self.grounds.insert((id.clone(), layer), ground);
        Ok((l < r && t < u).then(|| (id, GridRect::new(GridPoint::new(l, t), GridPoint::new(r, u)))))
    }

    /// The footprint of `choice`'s drawing as [`Self::drawing`] gives it, but as wide as its walls are drawn (its parts but its
    /// shadow, a line's stroke with them), so a terraced neighbour's walls meet them and the shadow falls on it; the whole
    /// footprint where the walls are narrower than a house. `None` when no pack draws it.
    pub(crate) fn walled(&mut self, choice: &SymbolChoice, layer: LayerId) -> Result<Option<GridRect>, ToolError> {
        let Some((id, rect)) = self.drawing(choice, layer)? else { return Ok(None) };
        Ok(Some(walled(rect, self.walls.get(&(id, layer)).copied())))
    }

    /// What of `choice`'s drawing stands on the ground in `layer` ([`Drawer::grounds`]): its parts but its shadow, each
    /// piece's outline. `None` when no pack draws it.
    pub(crate) fn ground(&mut self, choice: &SymbolChoice, layer: LayerId) -> Result<Option<Vec<Vec<GridPoint>>>, ToolError> {
        let Some((id, _)) = self.drawing(choice, layer)? else { return Ok(None) };
        Ok(self.grounds.get(&(id, layer)).cloned())
    }

    /// The way through the drawing `choice` shows, at an instance's scale 1 in `layer`: where its parts in the street's
    /// colour lie, and what stands over them on the line through its anchor (the wall's line). `None` when no pack draws it
    /// or it has none.
    pub(crate) fn gateway(&mut self, choice: &SymbolChoice, layer: LayerId) -> Result<Option<Gateway>, ToolError> {
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let found = self.resolver.resolve(self.packs, mode_of(self.map.kind()), choice, &mut work).map_err(|e| ToolError::from_explain(&e))?;
        let Resolved::Art { symbol, .. } = found else { return Ok(None) };
        let mode = mode_of(self.map.kind());
        let fills = |street: bool| {
            let stands = move |role: &fantasymapcraft_pack::Role| !mode.laid_over().contains(role) && (*role == fantasymapcraft_pack::Role::Street) == street;
            symbol.parts().iter().filter(move |p| p.kind == fantasymapcraft_pack::PartKind::Fill && stands(&p.role)).filter_map(|p| match &p.geometry {
                fantasymapcraft_pack::Geometry::Fill(region) => Some(region.polygons()),
                fantasymapcraft_pack::Geometry::Line(_) => None,
            })
        };
        let xs = fills(true).flatten().flat_map(|p| p.outer().points()).map(|p| p.x as f64);
        let Some([l, r]) = xs.fold(None, |b: Option<[f64; 2]>, x| Some(b.map_or([x, x], |[l, r]| [l.min(x), r.max(x)]))).filter(|[l, r]| l < r) else {
            return Ok(None);
        };
        let (middle, line) = ((l + r) / 2.0, symbol.anchor().y as f64);
        // Each piece that lies over the street's middle there, as wide as it is anywhere: towers drawn over a gatehouse's sides leave it
        // whole at its front, where the street goes in.
        let over = fills(false).flatten().filter_map(|p| {
            let mut met: Vec<f64> = p
                .outer()
                .edges()
                .filter(|(a, b)| (a.y as f64 <= line) != (b.y as f64 <= line))
                .map(|(a, b)| a.x as f64 + (b.x - a.x) as f64 * (line - a.y as f64) / (b.y - a.y) as f64)
                .collect();
            met.sort_by(f64::total_cmp);
            let (l, r) = (p.outer().bounds().min().x as f64, p.outer().bounds().max().x as f64);
            met.as_chunks::<2>().0.iter().any(|[a, b]| *a <= middle && middle <= *b).then(|| 2.0 * (middle - l).min(r - middle))
        });
        let k = symbol.info().default_size as f64 / symbol.size().x.max(1) as f64 * self.map.effective_scale(layer, false);
        let mu = |v: f64| v * k / fantasymapcraft_base::QUANTA_PER_MU as f64;
        let house = over.fold(0.0, f64::max);
        Ok(Some(Gateway { road: mu(r - l), house: mu(house), middle: (middle - symbol.anchor().x as f64) * k }))
    }

    /// How thick the masonry of a gate drawn by `choice` is in `layer`, map units, so a wall meets its gates' arms: the
    /// width of ink across the line through its anchor (the wall's line) that most cross-sections along that line
    /// share. A wall's stretch keeps one width where towers' chords vary. `None` when no pack draws it or it has no
    /// ink on that line.
    pub(crate) fn masonry(&mut self, choice: &SymbolChoice, layer: LayerId) -> Result<Option<f64>, ToolError> {
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let found = self.resolver.resolve(self.packs, mode_of(self.map.kind()), choice, &mut work).map_err(|e| ToolError::from_explain(&e))?;
        let Resolved::Art { symbol, .. } = found else { return Ok(None) };
        let k = symbol.info().default_size as f64 / symbol.size().x.max(1) as f64 * self.map.effective_scale(layer, false);
        let line = symbol.anchor().y as f64;
        let mut edges: Vec<((f64, f64), (f64, f64))> = Vec::new();
        for part in symbol.parts().iter().filter(|p| p.role == fantasymapcraft_pack::Role::Ink) {
            let fantasymapcraft_pack::Geometry::Fill(region) = &part.geometry else { continue };
            for ring in region.rings() {
                let points: Vec<(f64, f64)> = ring.points().iter().map(|p| (p.x as f64, p.y as f64)).collect();
                edges.extend(points.iter().copied().zip(points.iter().copied().cycle().skip(1)));
            }
        }
        let Some((left, right)) = edges.iter().fold(None, |b: Option<(f64, f64)>, e| Some(b.map_or((e.0.0, e.0.0), |(l, r)| (l.min(e.0.0), r.max(e.0.0)))))
        else {
            return Ok(None);
        };
        const SECTIONS: usize = 128;
        let mut widths = Vec::new();
        for i in 1..SECTIONS {
            let x = left + (right - left) * i as f64 / SECTIONS as f64;
            let mut ys: Vec<f64> = edges.iter().filter(|(a, b)| (a.0 <= x) != (b.0 <= x)).map(|(a, b)| a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0)).collect();
            ys.sort_by(f64::total_cmp);
            if let Some(w) = ys.as_chunks::<2>().0.iter().find(|[a, b]| *a <= line && line <= *b).map(|[a, b]| b - a) {
                widths.push(w);
            }
        }
        // The width most sections share, within a twentieth; of equals, the thinner.
        widths.sort_by(f64::total_cmp);
        let near = |w: f64| widths.iter().filter(|&&o| (o - w).abs() <= 0.05 * w).count();
        let best = widths.iter().copied().max_by(|a, b| near(*a).cmp(&near(*b)).then(b.total_cmp(a)));
        Ok(best.map(|w| w * k / fantasymapcraft_base::QUANTA_PER_MU as f64).filter(|t| t.is_finite() && *t > 0.0))
    }

    /// What of the drawings looked up so far is [lacking](Self::lacks), as `MapSettings::houses_lacking` has it.
    fn lacking(&self) -> Option<u64> {
        if self.lacks.is_empty() {
            return None;
        }
        let mut h = fantasymapcraft_base::blake3::Hasher::new_derive_key(b"FantasyMapCraft 2026-12-23 what a town lacks.");
        for l in &self.lacks {
            h.update(l.as_bytes()).update(&[0]);
        }
        let digest = h.finalize();
        Some(digest.iter().take(8).fold(0u64, |n, &b| n << 8 | u64::from(b)))
    }

    /// Every drawing `item` may show, each with a choice that shows exactly it. A slot's choices
    /// do not depend on the row, so a house keeps its own from row to row.
    fn each(&mut self, item: &MixItem, layer: LayerId) -> Result<Vec<Shown>, ToolError> {
        let SymbolChoice::Slot { slot, .. } = &item.symbol else {
            return Ok(self.drawing(&item.symbol, layer)?.map(|(_, r)| (item.symbol.clone(), r)).into_iter().collect());
        };
        if let Some((_, _, each)) = self.slots.iter().find(|(s, l, _)| s == slot && *l == layer) {
            return Ok(each.clone());
        }
        let mut out: BTreeMap<String, Shown> = BTreeMap::new();
        for seed in 0..SEEDS {
            let choice = SymbolChoice::Slot { slot: slot.clone(), variant_seed: Seed(seed) };
            let Some((id, rect)) = self.look_up(&choice, layer)? else { break };
            out.entry(id).or_insert((choice, rect));
        }
        let each: Vec<_> = out.into_values().collect();
        self.slots.push((slot.clone(), layer, each.clone()));
        Ok(each)
    }
}

pub(crate) fn name_of(choice: &SymbolChoice) -> &str {
    match choice {
        SymbolChoice::Slot { slot, .. } => slot.as_str(),
        SymbolChoice::Pinned { symbol, .. } => symbol.as_str(),
    }
}

/// The layer new houses go into.
pub(crate) fn home(map: &Map) -> Option<LayerId> {
    map.layer(CoreKind::CityBuildings).map(|c| c.insert_into)
}

/// Refuses a mix with a kind no loaded pack draws, naming it.
pub(crate) fn check_mix(map: &Map, packs: &[Arc<Pack>], mix: &[MixItem]) -> Result<(), ToolError> {
    let Some(layer) = home(map) else { return Err(ToolError::Failed(Message::new("This map has no buildings layer."))) };
    let mut drawer = Drawer::new(map, packs);
    for m in mix {
        if drawer.each(m, layer)?.is_empty() {
            return Err(ToolError::Failed(Message::new("No loaded package draws {symbol}.").with("symbol", lit(name_of(&m.symbol)))));
        }
    }
    Ok(())
}

/// The mix a quarter's back buildings or trees are drawn from: nothing when their share is nothing.
fn wanted(mix: &[MixItem], share: f64) -> &[MixItem] {
    if share > 0.0 { mix } else { &[] }
}

/// Everything a quarter has to draw.
pub(crate) fn drawn_in(q: &Quarter) -> Vec<MixItem> {
    [&q.style.mix, wanted(&q.backs.mix, q.backs.full), wanted(&q.trees.mix, q.trees.share)].concat()
}

/// `rect` as wide as `walls` are drawn across it (less where its shadow is beside them, more where a stroke reaches past it), or
/// all of it where they are narrower than a house's least width.
fn walled(rect: GridRect, walls: Option<[i64; 2]>) -> GridRect {
    let least = (fantasymapcraft_city::MIN_HOUSE_MU * fantasymapcraft_base::QUANTA_PER_MU as f64).ceil() as i64;
    // As far as the walls are drawn, past the footprint too where a stroke reaches beyond it.
    match walls {
        Some([a, b]) if b - a >= least => GridRect::new(GridPoint::new(a, rect.min().y), GridPoint::new(b, rect.max().y)),
        _ => rect,
    }
}

/// The drawings by `city`'s number for them.
#[derive(Default)]
struct Kinds {
    choices: Vec<Shown>,
}

impl Kinds {
    /// `choice`'s number, a new one when it has none.
    fn of(&mut self, choice: &SymbolChoice, rect: GridRect) -> u32 {
        let at = self.choices.iter().position(|(c, r)| c == choice && *r == rect).unwrap_or_else(|| {
            self.choices.push((choice.clone(), rect));
            self.choices.len() - 1
        });
        u32::try_from(at).unwrap_or(u32::MAX)
    }

    fn get(&self, kind: u32) -> Option<&SymbolChoice> {
        usize::try_from(kind).ok().and_then(|k| self.choices.get(k)).map(|(c, _)| c)
    }
}

/// The packs `map` names for its symbols, in the order they are asked, each with whether any version of it is loaded.
fn named(map: &Map, packs: &[Arc<Pack>]) -> Vec<(String, bool)> {
    let look = map.look();
    let ids = look.symbols.iter().map(|r| r.pack.as_str()).chain(look.filled_from.iter().map(|r| r.as_str()));
    ids.map(|id| (id.to_owned(), packs.iter().any(|p| p.manifest().id.as_str() == id))).collect()
}

/// Why the town of `map` waits: a kind of its rows and quarters is not drawn for want of its pack. Laid out without it, its houses
/// would give way to others for good. A kind that the map's packs, all of them here, do not have is passed over ([`kinds_of`]).
pub(crate) fn wanting(map: &Map, packs: &[Arc<Pack>]) -> Option<Message> {
    let lacks = named(map, packs).iter().any(|(_, here)| !here);
    let rows = objects_of(map, &[CoreKind::CityStreets]).filter_map(|(id, _, _)| route(map, id)).flat_map(|(line, _)| &line.houses).flat_map(|h| &h.rows);
    let mut seen: BTreeSet<(String, Option<[u8; 32]>)> = BTreeSet::new();
    rows.flat_map(|r| r.style.mix.clone()).chain(quarters(map).flat_map(|(_, q, _)| drawn_in(q))).map(|m| m.symbol).find_map(|symbol| {
        let pinned = match &symbol {
            SymbolChoice::Slot { .. } if !lacks => return None,
            SymbolChoice::Slot { .. } => None,
            SymbolChoice::Pinned { pack, .. } => Some(pack.content_hash),
        };
        seen.insert((name_of(&symbol).to_owned(), pinned)).then(|| crate::wanting::waits(map, packs, &symbol)).flatten()
    })
}

/// Whether the edit of `before` into `map` asked for houses: rows given to a street or changed, a quarter drawn or changed, a street
/// drawn while there are quarters, which line it.
pub(crate) fn asks(before: &Map, map: &Map) -> bool {
    let rows = |map: &Map, id: ObjectId| route(map, id).and_then(|(l, _)| l.houses.as_ref().map(|h| h.rows.clone())).unwrap_or_default();
    before.objects().changed_ids(map.objects()).into_iter().any(|id| match map.object(id).map(|o| o.payload()) {
        Some(Payload::Quarter(_)) => true,
        Some(Payload::Line(_)) => {
            let now = rows(map, id);
            !now.is_empty() && now != rows(before, id) || before.object(id).is_none() && route(map, id).is_some() && quarters(map).next().is_some()
        }
        _ => false,
    })
}

/// The settings of `map` with its town marked as laid out whole, the farthest any drawing reached and what it lacked, or, with `None`,
/// as not.
pub(crate) fn marked(map: &Map, mark: Option<(i64, Option<u64>)>) -> MapSettings {
    MapSettings {
        houses_settled: mark.map(|(reach, _)| u64::try_from(reach).unwrap_or(0)),
        houses_lacking: mark.and_then(|(_, lacks)| lacks),
        ..map.settings().clone()
    }
}

/// The drawings of a mix, by how often each stands; refused when no pack draws any of it.
/// A terraced style's kinds are only as wide as their walls ([`Drawer::walled`]).
fn kinds_of(mix: &[MixItem], drawer: &mut Drawer<'_>, kinds: &mut Kinds, layer: LayerId, terraced: bool) -> Result<Vec<HouseKind>, ToolError> {
    let mut out = Vec::new();
    for m in mix {
        // Each drawing has an equal part of its slot's share.
        let each = drawer.each(m, layer)?;
        let parts = u32::try_from(each.len()).unwrap_or(1).max(1);
        for (choice, rect) in each {
            let rect = if terraced { drawer.walled(&choice, layer)?.unwrap_or(rect) } else { rect };
            let weight = (u64::from(m.weight) * 12 / u64::from(parts)).clamp(1, u64::from(fantasymapcraft_city::MAX_WEIGHT));
            out.push(HouseKind { id: kinds.of(&choice, rect), footprint: rect, weight: u32::try_from(weight).unwrap_or(1) });
        }
    }
    out.truncate(fantasymapcraft_city::MAX_KINDS);
    match mix.first() {
        Some(first) if out.is_empty() => Err(ToolError::Failed(Message::new("No loaded package draws {symbol}.").with("symbol", lit(name_of(&first.symbol))))),
        _ => Ok(out),
    }
}

/// A terraced row's fronts stand on one line: it has no stagger.
fn style(s: &HouseStyle, drawer: &mut Drawer<'_>, kinds: &mut Kinds, layer: LayerId) -> Result<RowStyle, ToolError> {
    Ok(RowStyle {
        kinds: kinds_of(&s.mix, drawer, kinds, layer, s.terraced)?,
        set_back: Mu(s.set_back_mu),
        stagger: Mu(if s.terraced { 0.0 } else { s.stagger_mu }),
        yards: Yards { share: s.yards, depth: s.yard_mu.map(Mu) },
        gap: s.gap_mu.map(Mu),
        density: s.density,
        variety: s.variety,
        seed: s.seed,
    })
}

/// The objects of `cores`, with the layer each is in.
pub(crate) fn objects_of<'m>(map: &'m Map, cores: &'m [CoreKind]) -> impl Iterator<Item = (ObjectId, LayerId, CoreKind)> + 'm {
    map.layers()
        .iter()
        .filter(|c| cores.contains(&c.kind))
        .flat_map(|c| {
            c.nodes.iter().filter_map(move |n| match &n.kind {
                NodeKind::Layer { objects } => Some(objects.iter().map(move |&o| (o, n.id, c.kind))),
                _ => None,
            })
        })
        .flatten()
}

fn route(map: &Map, id: ObjectId) -> Option<(&Line, &RouteStyle)> {
    match map.object(id).map(|o| o.payload()) {
        Some(Payload::Line(l)) => match &l.shape {
            LineShape::Route { style, .. } => Some((l, style)),
            LineShape::River { .. } => None,
        },
        _ => None,
    }
}

/// The quarters of `map`.
pub(crate) fn quarters(map: &Map) -> impl Iterator<Item = (ObjectId, &Quarter, &StyleOverrides)> {
    objects_of(map, &[CoreKind::CityBuildings]).filter_map(|(id, _, _)| match map.object(id).map(|o| o.content()) {
        Some(ObjectContent { payload: Payload::Quarter(q), style, .. }) => Some((id, q, style)),
        _ => None,
    })
}

/// What a symbol is of a street's row or of a quarter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    House(HouseKey),
    Back(BackKey),
    Tree(TreeKey),
}

/// The street or the quarter a symbol belongs to, and what it is there: its area is one of those, not a fill.
pub(crate) fn part(map: &Map, id: ObjectId) -> Option<(ObjectId, Part)> {
    let Some(Payload::Instance { area: Some((owner, slot)), .. }) = map.object(id).map(|o| o.payload()) else { return None };
    let house = || HouseKey::from_slot(*slot).map(Part::House);
    let part = match map.object(*owner).map(|o| o.payload())? {
        Payload::Line(l) if matches!(l.shape, LineShape::Route { .. }) => house(),
        Payload::Quarter(_) => TreeKey::from_slot(*owner, *slot).map(Part::Tree).or_else(|| BackKey::from_slot(*slot).map(Part::Back)).or_else(house),
        _ => None,
    }?;
    Some((*owner, part))
}

/// The buildings and trees whose street or quarter the map no longer has, each with that one. A fill takes its
/// symbols with it when it goes, so the owner of such a symbol was one of those.
pub(crate) fn left_behind(map: &Map) -> impl Iterator<Item = (ObjectId, ObjectId)> + '_ {
    objects_of(map, &[CoreKind::CityBuildings]).filter_map(|(id, _, _)| match map.object(id).map(|o| o.payload()) {
        Some(Payload::Instance { area: Some((owner, _)), .. }) if map.object(*owner).is_none() => Some((id, *owner)),
        _ => None,
    })
}

/// The buildings of `quarter` that wear its colours `look`, not locked: those to recolour when its colours change.
pub(crate) fn wearing(map: &Map, quarter: ObjectId, look: &StyleOverrides) -> Vec<ObjectId> {
    let ids: Vec<ObjectId> = objects_of(map, &[CoreKind::CityBuildings])
        .map(|(id, _, _)| id)
        .filter(|&id| matches!(part(map, id), Some((owner, Part::House(_) | Part::Back(_))) if owner == quarter))
        .filter(|&id| map.object(id).is_some_and(|o| o.content().style == *look))
        .collect();
    let locked = crate::scatter::locked_among(map, &ids.iter().copied().collect());
    ids.into_iter().filter(|id| !locked.contains(id)).collect()
}

/// Whether `id` is a house of a street's row, or a house, a back building or a tree of a quarter.
pub fn is_house(map: &Map, id: ObjectId) -> bool {
    part(map, id).is_some()
}

/// The footprint `rect` of a symbol placed as `x`.
pub(crate) fn placed(rect: GridRect, x: &Xform) -> Option<MultiPolygon> {
    let (lo, hi) = (rect.min(), rect.max());
    outline_placed(&[(lo.x, lo.y), (hi.x, lo.y), (hi.x, hi.y), (lo.x, hi.y)].map(|(x, y)| GridPoint::new(x, y)), x)
}

/// An outline about a symbol's anchor, at its scale 1, placed as `x`.
fn outline_placed(outline: &[GridPoint], x: &Xform) -> Option<MultiPolygon> {
    let (s, c) = canon_sin_cos(f64::from(x.rotation) / f64::from(ROTATION_STEPS));
    let k = f64::from(x.scale) / f64::from(SCALE_ONE);
    let mut points = Vec::with_capacity(outline.len());
    for p in outline {
        let (px, py) = (p.x as f64 * k * if x.flip { -1.0 } else { 1.0 }, p.y as f64 * k);
        points.push(GridPoint::new(x.x.checked_add(to_grid(px * c - py * s)?)?, x.y.checked_add(to_grid(px * s + py * c)?)?));
    }
    // Off the map or too thin to be a shape, nothing stands there.
    let ring = Ring::new(points, &fantasymapcraft_base::Limits::default()).ok()?;
    Some(MultiPolygon::new([Polygon::new(ring, [])]))
}

/// What a plan did, for its report.
#[derive(Clone, Debug, Default)]
pub(crate) struct Done {
    pub patches: Vec<Built>,
    pub kept: usize,
    pub updated: usize,
    pub created: usize,
    pub removed: usize,
    pub orphaned: Vec<ObjectId>,
    pub in_the_way: Vec<ObjectId>,
    /// How many streets lost their houses because they are not drawn any more.
    pub undrawn: usize,
    /// How many locked streets without keys a quarter just lined with new houses.
    pub passing: usize,
    /// How many houses stand on each quarter's ground.
    pub sizes: Vec<(ObjectId, usize)>,
    /// The map's settings with the town's mark (`MapSettings::houses_settled`) as this plan leaves it, when that changed.
    pub settle: Option<MapSettings>,
    /// Whether a lock held a house the plan laid out (kept as it stands, or kept from changing or being let go): then the
    /// town may not be what laying it all out gives once the lock is lifted (#867 review).
    pub stopped: bool,
}

/// One change to what stands in the town, or to a street's step keys: ids for new ones come later.
#[derive(Clone, Debug)]
pub(crate) enum Built {
    Replace(ObjectId, ObjectContent),
    Remove(ObjectId),
    Insert(LayerId, ObjectContent),
}

/// What an orphan becomes: an ordinary building where it stands, or nothing when it was deleted.
pub(crate) fn let_go(map: &Map, id: ObjectId) -> Option<Built> {
    let content = map.object(id)?.content();
    let Payload::Instance { choice, xform, placement, .. } = &content.payload else { return None };
    if placement.tombstone {
        return Some(Built::Remove(id));
    }
    let payload = Payload::Instance { choice: choice.clone(), xform: *xform, area: None, placement: PlacementOverrides::default() };
    Some(Built::Replace(id, ObjectContent { payload, ..content.clone() }))
}

pub(crate) fn by_hand(p: &PlacementOverrides) -> bool {
    p.any()
}

/// What stands of streets and quarters the map no longer has: what was changed by hand stays as ordinary buildings and trees,
/// locked ones as they are, and the others go with their street or quarter.
pub(crate) fn without(map: &Map) -> Done {
    let mut done = Done::default();
    let ids: Vec<ObjectId> = left_behind(map).map(|(id, _)| id).collect();
    let locked = crate::scatter::locked_among(map, &ids.iter().copied().collect());
    for id in ids.into_iter().filter(|id| !locked.contains(id)) {
        let Some(o) = map.object(id) else { continue };
        let Payload::Instance { placement, .. } = o.payload() else { continue };
        // Colours of its own are colours given by hand: a deleted quarter took its own off its buildings.
        let built = if by_hand(placement) || !o.content().style.is_empty() { let_go(map, id) } else { Some(Built::Remove(id)) };
        if matches!(built, Some(Built::Replace(..))) {
            done.orphaned.push(id);
        } else {
            done.removed += 1;
        }
        done.patches.extend(built);
    }
    // No town is laid out about what it let go: the next is laid out whole.
    if map.settings().houses_settled.is_some() {
        done.settle = Some(marked(map, None));
    }
    done
}

/// What stands of one sort, as `city` takes it.
type Stands<K> = Vec<Standing<K>>;

/// The town on `map`, what stands in it, and what their symbols are.
struct Read {
    town: Town,
    quarters: Vec<fantasymapcraft_city::Quarter>,
    /// What each quarter gives its buildings to look like.
    looks: BTreeMap<ObjectId, StyleOverrides>,
    houses: Stands<HouseKey>,
    backs: Stands<BackKey>,
    trees: Stands<TreeKey>,
    kinds: Kinds,
    /// Whose each step key is.
    streets: BTreeMap<StepKey, ObjectId>,
    /// The locked streets without keys, which take keys for this plan alone ([`super::keys::PASSING`]).
    passing: BTreeSet<ObjectId>,
    /// The keys given here to the steps of streets that have none.
    fresh: BTreeMap<ObjectId, Vec<u32>>,
    /// The streets with houses that are not drawn: too thin, or a line that cannot be built.
    undrawn: BTreeSet<ObjectId>,
    /// What is locked, or in a locked layer: no edit may change it.
    locked: BTreeSet<ObjectId>,
    /// The obstacles but open squares: what a landmark standing on a square keeps off.
    hard: Vec<MultiPolygon>,
    /// How far any building's drawing reaches from its anchor, in quanta: an edit of a building, known by its anchor, is grown by it.
    widest: i64,
    /// What of it lacks its pack ([`Drawer::lacking`]): only what the town is built from or keeps off.
    lacks: Option<u64>,
}

fn read(map: &Map, packs: &[Arc<Pack>], layer: LayerId, cancel: &CancelToken) -> Result<Read, ToolError> {
    let mut drawer = Drawer::new(map, packs);
    let mut kinds = Kinds::default();
    let mut out = Read {
        town: Town::default(),
        quarters: Vec::new(),
        looks: BTreeMap::new(),
        houses: Vec::new(),
        backs: Vec::new(),
        trees: Vec::new(),
        kinds: Kinds::default(),
        streets: BTreeMap::new(),
        fresh: BTreeMap::new(),
        passing: BTreeSet::new(),
        undrawn: BTreeSet::new(),
        locked: BTreeSet::new(),
        hard: Vec::new(),
        widest: 0,
        lacks: None,
    };
    let built: Vec<(ObjectId, LayerId, CoreKind)> = objects_of(map, &BUILT).collect();
    // Streets without keys take some above every one in use: kept only where a quarter lines the street. A locked one
    // keeps none (a lock keeps it as it is): it takes keys for this plan alone, after all those stored.
    let mut free = super::keys::next(map);
    let mut passing = super::keys::PASSING;
    let mut streets: Vec<ObjectId> = objects_of(map, &[CoreKind::CityStreets]).map(|(id, _, _)| id).collect();
    streets.sort_unstable();
    // Whether each style is terraced, by its index in the town's.
    let mut terraced: Vec<bool> = Vec::new();
    let shut = crate::scatter::locked_among(map, &streets.iter().copied().collect());
    for id in streets {
        let Some((line, shape)) = route(map, id) else { continue };
        out.streets.extend(line.houses.iter().flat_map(|h| &h.keys).map(|&k| (StepKey(k), id)));
        if wide(shape) <= 0.0 {
            out.undrawn.extend(line.houses.is_some().then_some(id));
            continue;
        }
        if cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        let mut keys: Vec<StepKey> = match &line.houses {
            Some(h) => h.keys.iter().map(|&k| StepKey(k)).collect(),
            None => {
                let next = if shut.contains(&id) { &mut passing } else { &mut free };
                let first = *next;
                *next = u32::try_from(line.steps.len()).ok().and_then(|n| next.checked_add(n)).ok_or_else(super::keys::spent)?;
                let keys = first..*next;
                if shut.contains(&id) {
                    out.passing.insert(id);
                } else if *next > super::keys::PASSING {
                    return Err(super::keys::spent());
                } else {
                    out.fresh.insert(id, keys.clone().collect());
                }
                out.streets.extend(keys.clone().map(|k| (StepKey(k), id)));
                keys.map(StepKey).collect()
            }
        };
        // A street back at its start is closed: its last step is its first.
        let (first, last) = (keys.first().copied(), keys.last().copied());
        let closed = line.steps.len() > 3 && line.steps.first() == line.steps.last();
        if let (true, Some(first), Some(last)) = (closed, first, keys.last_mut()) {
            *last = first;
        }
        let smooth = fantasymapcraft_derive::build::route_smooth(line);
        let drawn = if smooth {
            // A street `lines` refuses is not drawn either, and `derive` says so.
            let Ok(spans) = fantasymapcraft_lines::route_spans(&line.steps, true, &map.meta().limits, &budget()) else {
                out.undrawn.extend(line.houses.is_some().then_some(id));
                continue;
            };
            fantasymapcraft_city::Line::Curved(spans)
        } else {
            fantasymapcraft_city::Line::Straight
        };
        for row in line.houses.iter().flat_map(|h| &h.rows) {
            let ends = row.between.map(|[a, b]| (StepKey(a), StepKey(b)));
            let between = match ends {
                Some((a, b)) if Some(a) == first && Some(b) == last => None,
                Some((a, b)) if closed && Some(b) == last => first.map(|f| (a, f)),
                other => other,
            };
            let side = match row.side {
                StreetSide::Left => Side::Left,
                StreetSide::Right => Side::Right,
            };
            out.town.rows.push(Row { street: id, side, between, style: out.town.styles.len() });
            out.town.styles.push(style(&row.style, &mut drawer, &mut kinds, layer)?);
            terraced.push(row.style.terraced);
        }
        let steps = keys.iter().zip(&line.steps).map(|(&key, &at)| Step { key, at }).collect();
        out.town.streets.push(Street { id, steps, width: Mu(wide(shape)), line: drawn });
    }
    for (id, q, look) in quarters(map) {
        let mut of = |mix: &[MixItem]| kinds_of(mix, &mut drawer, &mut kinds, layer, false);
        let backs = BackStyle { kinds: of(wanted(&q.backs.mix, q.backs.full))?, yard: q.backs.yard_mu.map(Mu), full: q.backs.full };
        let trees = TreeStyle { kinds: of(wanted(&q.trees.mix, q.trees.share))?, share: q.trees.share };
        out.quarters.push(fantasymapcraft_city::Quarter { id, area: q.area.clone(), style: out.town.styles.len(), backs, trees });
        out.town.styles.push(style(&q.style, &mut drawer, &mut kinds, layer)?);
        terraced.push(q.style.terraced);
        out.looks.insert(id, look.clone());
    }
    for (id, _, _) in objects_of(map, &[CoreKind::CityGround, CoreKind::CityWater, CoreKind::CityStreets]) {
        match map.object(id).map(|o| o.payload()) {
            Some(Payload::Surface(s)) => {
                if s.kind != fantasymapcraft_doc::SurfaceKind::Square {
                    out.hard.push(s.area.clone());
                }
                out.town.obstacles.push(s.area.clone());
            }
            Some(Payload::Line(l)) if matches!(l.shape, LineShape::River { .. }) => {
                // One that cannot be built is not drawn either.
                let band = crate::line::band_within(map, l, &budget()).ok();
                out.hard.extend(band.clone());
                out.town.obstacles.extend(band);
            }
            _ => {}
        }
    }
    for (id, _, _) in objects_of(map, &[CoreKind::CityWater]) {
        if let Some(Payload::Painted { kind: PaintedKind::Region, painted }) = map.object(id).map(|o| o.payload()) {
            out.hard.push(painted.outline.to_region());
            out.town.obstacles.push(painted.outline.to_region());
        }
    }
    // A bridge's deck and parapets, as the list draws them where a street crosses water (R6 C8): refused where they
    // cannot be worked out, as the list then draws none, rather than houses standing where a bridge may be.
    let mut work = Work::new(Budget::default(), cancel, &NoProgress);
    let bridges = fantasymapcraft_derive::build::town_bridges(map, &mut work).map_err(|e| match e {
        fantasymapcraft_derive::DeriveError::Cancelled => ToolError::Cancelled,
        e => ToolError::Failed(
            Message::new("The bridges of the town's streets could not be worked out, so the houses cannot keep off them: {reason}")
                .with("reason", lit(fantasymapcraft_base::Explain::message(&e).english())),
        ),
    })?;
    for (_, ground) in bridges {
        out.hard.push(ground.clone());
        out.town.obstacles.push(ground);
    }
    // A wall's ground, as it stands: its towers and gates are symbols of the Walls layer, below.
    let walls: Vec<MultiPolygon> = crate::walls::plan::walls(map).map(|(_, _, w)| w.body.clone()).filter(|b| !b.is_empty()).collect();
    out.hard.extend(walls.iter().cloned());
    out.town.obstacles.extend(walls);
    // A house of a terraced row stands as its row's kinds do, as wide as its walls. Which row a street's house is of, the
    // town's plan says; a town it refuses lays no house, so its houses stand as they are.
    let runs = match terraced.contains(&true) {
        true => fantasymapcraft_city::row_styles(&out.town, &map.meta().limits, &CityBudget::default()).unwrap_or_default(),
        false => BTreeMap::new(),
    };
    let quarter_style: BTreeMap<ObjectId, usize> = out.quarters.iter().map(|q| (q.id, q.style)).collect();
    let walled = |owner: ObjectId, key: HouseKey| {
        let style = quarter_style.get(&owner).or_else(|| runs.get(&(key.step, key.way, key.side)));
        style.and_then(|&s| terraced.get(s)).copied().unwrap_or(false)
    };
    let houses: BTreeSet<ObjectId> = built.iter().map(|b| b.0).filter(|&id| is_house(map, id)).collect();
    out.locked = crate::scatter::locked_among(map, &houses);
    for (id, layer, kind) in built {
        let Some(o) = map.object(id) else { continue };
        let Payload::Instance { choice, xform, placement, .. } = o.payload() else { continue };
        let drawing = drawer.drawing(choice, layer)?;
        if let Some((_, rect)) = &drawing {
            // Its farthest corner from the anchor, turned any way, at its scale.
            let far = |a: i64, b: i64| a.saturating_abs().max(b.saturating_abs()) as f64;
            let (x, y) = (far(rect.min().x, rect.max().x), far(rect.min().y, rect.max().y));
            let reach = ((x * x + y * y).sqrt() * f64::from(xform.scale) / f64::from(SCALE_ONE)).ceil();
            out.widest = out.widest.max(if reach < 4.0e15 { reach as i64 } else { i64::MAX });
        }
        if let Some((owner, part)) = part(map, id) {
            // One no pack draws any more stands as a point of ground would, until its lot builds again.
            let rect = drawing.map_or_else(|| GridRect::new(GridPoint::new(-512, -512), GridPoint::new(512, 512)), |d| d.1);
            let mut hand = *placement;
            hand.pinned |= out.locked.contains(&id);
            // Recoloured by hand: kept as a house swapped by hand is.
            hand.variant |= out.painted(o.content(), owner);
            let rect = match part {
                Part::House(key) if walled(owner, key) => drawer.walled(choice, layer)?.unwrap_or(rect),
                _ => rect,
            };
            let kind = kinds.of(choice, rect);
            match part {
                Part::House(key) => out.houses.push(Standing { id, key, kind, footprint: rect, xform: *xform, by_hand: hand }),
                Part::Back(key) => out.backs.push(Standing { id, key, kind, footprint: rect, xform: *xform, by_hand: hand }),
                Part::Tree(key) => out.trees.push(Standing { id, key, kind, footprint: rect, xform: *xform, by_hand: hand }),
            }
        } else if !placement.tombstone {
            // A wall's tower or gate keeps houses off its masonry and its way through, not off its shadow or the
            // ground its drawing's box spans beside them (#876).
            let pieces = match kind {
                CoreKind::CityWalls => drawer.ground(choice, layer)?.unwrap_or_default(),
                _ => Vec::new(),
            };
            let ground: Vec<MultiPolygon> = match pieces.is_empty() {
                true => drawing.and_then(|(_, rect)| placed(rect, xform)).into_iter().collect(),
                false => pieces.iter().filter_map(|p| outline_placed(p, xform)).collect(),
            };
            out.hard.extend(ground.iter().cloned());
            out.town.obstacles.extend(ground);
        }
    }
    out.lacks = drawer.lacking();
    out.kinds = kinds;
    Ok(out)
}

/// What [`Sites::places`] reads of a map, read once: the town as rows and quarters see it, with the houses that will
/// not make way (moved, sized or pinned by hand, or locked) as obstacles of their own.
pub(crate) struct Sites {
    town: Town,
    streets: BTreeMap<StepKey, ObjectId>,
    hard: Vec<MultiPolygon>,
    limits: fantasymapcraft_base::Limits,
}

impl Sites {
    /// The town of `map`; `None` without a Buildings layer.
    pub(crate) fn read(map: &Map, packs: &[Arc<Pack>], cancel: &CancelToken) -> Result<Option<Sites>, ToolError> {
        let Some(layer) = home(map) else { return Ok(None) };
        let mut r = read(map, packs, layer, cancel)?;
        let kept = |h: &PlacementOverrides| h.pinned || h.moved || h.scaled;
        let stay: Vec<MultiPolygon> = (r.houses.iter().filter(|h| kept(&h.by_hand)).filter_map(|h| placed(h.footprint, &h.xform)))
            .chain(r.backs.iter().filter(|h| kept(&h.by_hand)).filter_map(|h| placed(h.footprint, &h.xform)))
            .collect();
        r.hard.extend(stay.iter().cloned());
        r.town.obstacles.extend(stay);
        Ok(Some(Sites { town: r.town, streets: r.streets, hard: r.hard, limits: map.meta().limits }))
    }

    /// What a building standing on an open square keeps off: everything [`Sites::places`] keeps off but squares
    /// (water, quays, gardens, fields, walls, buildings placed by hand, houses that will not make way).
    pub(crate) fn hard(&self) -> &[MultiPolygon] {
        &self.hard
    }

    /// Where a building whose ground is `rect` (about its drawing's anchor, its front the bottom edge, in quanta)
    /// could stand on a street, each with the street: `city`'s answer for a row of nothing but it along every side of
    /// every street (C7's contract). It keeps off other streets, water, open areas, walls, buildings placed by hand
    /// and houses that will not make way, but not the other houses of rows and quarters, which make way for it. At
    /// most `2 × (SPLITS + 1)` re-derivations of the town, each within `city`'s budget.
    pub(crate) fn places(&self, rect: GridRect, seed: Seed, cancel: &CancelToken) -> Result<Vec<(ObjectId, House)>, ToolError> {
        let r = self;
        let style = RowStyle {
            kinds: vec![HouseKind { id: 0, footprint: rect, weight: 1 }],
            set_back: Mu(crate::facing::SET_BACK_MU),
            stagger: Mu(0.0),
            yards: Yards::NONE,
            gap: [Mu(0.0), Mu(0.0)],
            density: 1.0,
            variety: 0.0,
            seed,
        };
        // A row's lots are laid from each step, so where a wide building fits depends on where the steps are. Each
        // stretch is tried as it is, split on both sides of each street that crosses it, just clear of it and of the
        // set-back before it (so a block's whole side is one stretch, and a building as wide as it fits), and split at a
        // few places along it; a split is a step of a key no street has. One side of every street at a time, so a
        // building as deep as half a block is not crowded out by the row across it.
        let mut fresh = r.streets.keys().map(|k| k.0).max().unwrap_or(0).saturating_add(1);
        // Each stretch of every street, with how far a lot's side keeps from its middle line, in quanta.
        let clear = |s: &Street| (s.width.0 / 2.0 + crate::facing::SET_BACK_MU + CLEAR_MU) * fantasymapcraft_base::QUANTA_PER_MU as f64;
        let segments: Vec<(ObjectId, f64, [GridPoint; 2])> =
            r.town.streets.iter().flat_map(|s| s.steps.windows(2).map(move |w| (s.id, clear(s), [w[0].at, w[1].at]))).collect();
        let mut out = Vec::new();
        for split in 0..=SPLITS {
            let mut owner = r.streets.clone();
            let mut streets = Vec::with_capacity(r.town.streets.len());
            for s in &r.town.streets {
                if split == 0 || !matches!(s.line, fantasymapcraft_city::Line::Straight) {
                    streets.push(s.clone());
                    continue;
                }
                let mut steps = Vec::with_capacity(2 * s.steps.len());
                for w in s.steps.windows(2) {
                    steps.push(w[0]);
                    let (a, b) = (w[0].at, w[1].at);
                    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
                    let long = (dx * dx + dy * dy).sqrt();
                    let mut at: Vec<f64> = if split == 1 && long > 0.0 {
                        let crossings =
                            segments.iter().filter(|(id, _, _)| *id != s.id).filter_map(|(_, c, [p, q])| crossing(a, b, *p, *q).map(|t| (t, c / long)));
                        crossings.flat_map(|(t, off)| [t - off, t + off]).collect()
                    } else {
                        vec![(split - 1) as f64 / SPLITS as f64]
                    };
                    at.sort_by(f64::total_cmp);
                    for t in at.into_iter().filter(|t| *t > 0.0 && *t < 1.0) {
                        let p = GridPoint::new(a.x + ((b.x - a.x) as f64 * t) as i64, a.y + ((b.y - a.y) as f64 * t) as i64);
                        let key = StepKey(fresh);
                        fresh = fresh.saturating_add(1);
                        owner.insert(key, s.id);
                        steps.push(Step { key, at: p });
                    }
                }
                steps.extend(s.steps.last().copied());
                streets.push(Street { steps, ..s.clone() });
            }
            for side in [Side::Left, Side::Right] {
                if cancel.is_cancelled() {
                    return Err(ToolError::Cancelled);
                }
                let rows = streets.iter().map(|s| Row { street: s.id, side, between: None, style: 0 }).collect();
                let town = Town { streets: streets.clone(), rows, styles: vec![style.clone()], ..r.town.clone() };
                let plan = rederive(&town, &[], &r.limits, &CityBudget::default()).map_err(|e| failed(&e))?;
                out.extend(plan.create.into_iter().filter_map(|h| owner.get(&h.key.step).map(|&street| (street, h))));
            }
        }
        Ok(out)
    }
}

/// [`places`] splits each stretch at `1 / SPLITS` of the way along it, then at `2 / SPLITS`, and so on.
const SPLITS: usize = 4;

/// How much farther than its set-back a lot's side keeps from a street that crosses its own, in map units: as far as
/// `city` keeps a corner lot's front from it.
const CLEAR_MU: f64 = 2.0;

/// How far along `a`–`b` it crosses `c`–`d`, if it does.
fn crossing(a: GridPoint, b: GridPoint, c: GridPoint, d: GridPoint) -> Option<f64> {
    let (r, s) = ([(b.x - a.x) as f64, (b.y - a.y) as f64], [(d.x - c.x) as f64, (d.y - c.y) as f64]);
    let den = r[0] * s[1] - r[1] * s[0];
    if den == 0.0 {
        return None;
    }
    let (e, f) = ((c.x - a.x) as f64, (c.y - a.y) as f64);
    let (t, u) = ((e * s[1] - f * s[0]) / den, (e * r[1] - f * r[0]) / den);
    ((0.0..=1.0).contains(&u)).then_some(t)
}

/// Everything that rows and quarters hold on `map`, brought to what the streets, the quarters and all they keep off are now.
/// With `dirty`, where the edit changed what they read (the adapter's bounds of the objects it changed), only what stands
/// about it is laid out again, which gives the same plan (`city::fill_near`).
pub(crate) fn plan(map: &Map, packs: &[Arc<Pack>], cancel: &CancelToken, dirty: Option<&[GridRect]>) -> Result<Done, ToolError> {
    let Some(layer) = home(map) else { return Ok(Done::default()) };
    let r = read(map, packs, layer, cancel)?;
    let (limits, budget) = (&map.meta().limits, CityBudget::default());
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    // A plan about the edit only on a settled town, its buildings grown by the farther of the reaches then and now.
    let settled = map.settings().houses_settled;
    let widest = settled.map_or(r.widest, |w| r.widest.max(i64::try_from(w).unwrap_or(i64::MAX)));
    let near = dirty.zip(settled.filter(|_| map.settings().houses_lacking == r.lacks)).and_then(|(d, _)| r.changed(map, d, widest));
    #[cfg(test)]
    super::adapt::NEAR.with(|n| n.set(n.get() + usize::from(near.is_some())));
    // Without a quarter there is nothing but rows, and no need to look for blocks.
    let filled = if r.quarters.is_empty() {
        let (houses, laid_out) = match near {
            Some(near) => rederive_near(&r.town, &r.houses, limits, &budget, near).map(|(h, l)| (h, Some(l))),
            None => rederive(&r.town, &r.houses, limits, &budget).map(|h| (h, None)),
        }
        .map_err(|e| failed(&e))?;
        Filled {
            houses,
            backs: Rederived::default(),
            trees: Rederived::default(),
            given: BTreeMap::new(),
            behind: BTreeMap::new(),
            sizes: Vec::new(),
            reach: Mu(0.0),
            laid_out,
        }
    } else {
        let standing = (&r.houses[..], &r.backs[..], &r.trees[..]);
        match near {
            Some(near) => fill_near(&r.town, &r.quarters, standing, limits, &budget, near),
            None => fill(&r.town, &r.quarters, &r.houses, &r.backs, &r.trees, limits, &budget),
        }
        .map_err(|e| failed(&e))?
    };
    let Filled { houses, backs, trees, given, behind, sizes, laid_out, .. } = filled;
    let mut done = Done { sizes, ..Done::default() };
    // The steps a quarter's houses are counted from keep their keys from now on.
    let lined: BTreeSet<ObjectId> = given.keys().filter_map(|(step, _, _)| r.streets.get(step).copied()).collect();
    for (id, keys) in r.fresh.iter().filter(|(id, _)| lined.contains(id)) {
        let Some(old) = map.object(*id).map(|o| o.content()) else { continue };
        let Payload::Line(line) = &old.payload else { continue };
        let line = Line { houses: Some(StreetHouses { keys: keys.clone(), rows: Vec::new() }), ..line.clone() };
        done.patches.push(Built::Replace(*id, ObjectContent { payload: Payload::Line(line), ..old.clone() }));
    }
    let of_undrawn = |id: &ObjectId| match part(map, *id) {
        Some((_, Part::House(k) | Part::Back(BackKey { lot: k, .. }))) => r.streets.get(&k.step).copied().filter(|s| r.undrawn.contains(s)),
        _ => None,
    };
    done.undrawn = houses.remove.iter().chain(&houses.orphaned).filter_map(of_undrawn).collect::<BTreeSet<_>>().len();
    // Houses counted from a locked street's passing keys are new now: said, as they are numbered anew when it is unlocked.
    let passing = |k: &HouseKey| r.streets.get(&k.step).filter(|s| r.passing.contains(s)).copied();
    done.passing = houses.create.iter().filter_map(|h| passing(&h.key)).collect::<BTreeSet<_>>().len();
    let house = |k: &HouseKey| given.get(&(k.step, k.way, k.side)).or_else(|| r.streets.get(&k.step)).copied();
    let laid = laid_out.as_ref();
    // Without a quarter only the houses were laid out: back buildings and trees left standing are its plans' as before.
    let behind_laid = laid.filter(|_| !r.quarters.is_empty());
    r.carry(map, layer, houses, (&r.houses, laid), &house, &mut done)?;
    r.carry(map, layer, backs, (&r.backs, behind_laid), &|k| behind.get(&k.lot).copied(), &mut done)?;
    r.carry(map, layer, trees, (&r.trees, behind_laid), &|k| Some(k.quarter), &mut done)?;
    // Settled after it, unless it let one go (that one stands as an ordinary building now, in the way of the town about it) or a
    // lock kept it from changing or letting one go.
    let reach = if near.is_some() { widest } else { r.widest };
    let mark = (done.orphaned.is_empty() && !done.stopped).then_some((reach, r.lacks));
    done.settle = Some(marked(map, mark)).filter(|now| now != map.settings());
    Ok(done)
}

impl Read {
    /// Where the edit changed what the town reads, from the adapter's `dirty` bounds: a symbol, known by its anchor (a point),
    /// grown by `widest`, the farthest any drawing reaches or reached from its anchor (one deleted or drawn smaller since
    /// included); anything else by how far a bridge reaches past its street and its water. `None` to lay out the whole town:
    /// no bounds, or a street that takes keys for this plan lies elsewhere (its keys are given in the order of all such streets).
    fn changed(&self, map: &Map, dirty: &[GridRect], widest: i64) -> Option<GridRect> {
        let bridge = (fantasymapcraft_derive::build::BRIDGE_REACH_PAST_MU * fantasymapcraft_base::QUANTA_PER_MU as f64).ceil() as i64;
        let grown = |r: &GridRect| {
            let by = if r.min() == r.max() { widest } else { bridge };
            GridRect::new(
                GridPoint::new(r.min().x.saturating_sub(by), r.min().y.saturating_sub(by)),
                GridPoint::new(r.max().x.saturating_add(by), r.max().y.saturating_add(by)),
            )
        };
        let first = grown(dirty.first()?);
        let all = dirty.iter().map(grown).fold(first, |a, b| a.including(b.min()).including(b.max()));
        let elsewhere = |id: &ObjectId| {
            let Some(Payload::Line(l)) = map.object(*id).map(|o| o.payload()) else { return true };
            GridRect::bounding(l.steps.iter().copied()).is_none_or(|b| !b.intersects(&all))
        };
        (!self.fresh.keys().chain(&self.passing).any(elsewhere)).then_some(all)
    }

    /// The colours `owner` gives what stands at `slot`: a quarter's own to its buildings, none to its trees, none from a street.
    fn look(&self, slot: SlotKey, owner: ObjectId) -> StyleOverrides {
        match self.looks.get(&owner) {
            Some(look) if TreeKey::from_slot(owner, slot).is_none() => look.clone(),
            _ => StyleOverrides::default(),
        }
    }

    /// Whether a building or tree of `owner` was recoloured by hand: it has colours of its own, and not those its owner gives
    /// it. One whose colours were all reset takes its owner's again.
    fn painted(&self, content: &ObjectContent, owner: ObjectId) -> bool {
        let Payload::Instance { area: Some((_, slot)), .. } = &content.payload else { return false };
        !content.style.is_empty() && content.style != self.look(*slot, owner)
    }

    /// `plan` as changes to the symbols of `map`, each of them its `owner`'s and in that one's colours; those of `standing` not
    /// `laid_out` again (all are, with `None`) stand as they are.
    fn carry<K: Copy + Into<SlotKey>>(
        &self,
        map: &Map,
        layer: LayerId,
        plan: Rederived<K>,
        (standing, laid_out): (&[Standing<K>], Option<&BTreeSet<ObjectId>>),
        owner: &dyn Fn(&K) -> Option<ObjectId>,
        done: &mut Done,
    ) -> Result<(), ToolError> {
        let missing = || ToolError::Failed(Message::new("A house's street is not in its town."));
        // Its trees are not the quarter's buildings: they keep the look's green.
        let look = |slot: SlotKey, owner: ObjectId| self.look(slot, owner);
        let updated: BTreeMap<ObjectId, &House<K>> = plan.update.iter().map(|(id, h)| (*id, h)).collect();
        // A lock that holds a house laid out again holds it as it stands, whatever the plan would make of it (kept, changed or
        // let go): the town is then not what laying it all out gives once the lock is lifted (#867 review).
        // A lock that holds a house laid out again holds it as it stands, whatever the plan would make of it (kept, changed or
        // let go): the town is then not what laying it all out gives once the lock is lifted (#867 review).
        done.stopped |= standing.iter().any(|s| self.locked.contains(&s.id) && laid_out.is_none_or(|l| l.contains(&s.id)))
            || plan.update.iter().map(|u| &u.0).chain(&plan.orphaned).any(|id| self.locked.contains(id));
        for s in standing.iter().filter(|s| !self.locked.contains(&s.id)) {
            // What was not laid out again stands as it is, with its owner and colours.
            if laid_out.is_some_and(|l| !l.contains(&s.id)) {
                done.kept += 1;
                continue;
            }
            let now = updated.get(&s.id).copied();
            if now.is_none() && plan.keep.binary_search(&s.id).is_err() {
                continue;
            }
            let Some(old) = map.object(s.id).map(|o| o.content()) else { continue };
            let Payload::Instance { choice, xform, area: Some((was, _)), placement } = &old.payload else { continue };
            let painted = self.painted(old, *was);
            let key = now.map_or(s.key, |h| h.key);
            let (slot, of) = (key.into(), owner(&key).unwrap_or(*was));
            let shown = now.and_then(|h| self.kinds.get(h.kind)).unwrap_or(choice);
            let payload = Payload::Instance {
                choice: shown.clone(),
                xform: now.map_or(*xform, |h| Xform { flip: xform.flip, ..h.xform }),
                area: Some((of, slot)),
                placement: *placement,
            };
            let new = ObjectContent {
                name: if shown == choice { old.name.clone() } else { name_of(shown).to_owned() },
                // One recoloured by hand keeps its colours.
                style: if painted { old.style.clone() } else { look(slot, of) },
                payload,
                locked: old.locked,
            };
            if now.is_some() {
                done.updated += 1;
            } else {
                done.kept += 1;
            }
            if new != *old {
                done.patches.push(Built::Replace(s.id, new));
            }
        }
        // A locked one is left quite alone: the lock already says that it stays.
        for id in plan.orphaned.into_iter().filter(|id| !self.locked.contains(id)) {
            let built = let_go(map, id);
            if matches!(built, Some(Built::Replace(..))) {
                done.orphaned.push(id);
            }
            done.patches.extend(built);
        }
        done.removed += plan.remove.len();
        done.patches.extend(plan.remove.into_iter().map(Built::Remove));
        done.created += plan.create.len();
        for house in plan.create {
            let choice = self.kinds.get(house.kind).ok_or_else(missing)?;
            let (slot, of) = (house.key.into(), owner(&house.key).ok_or_else(missing)?);
            let payload = Payload::Instance { choice: choice.clone(), xform: house.xform, area: Some((of, slot)), placement: PlacementOverrides::default() };
            done.patches.push(Built::Insert(layer, ObjectContent { style: look(slot, of), ..ObjectContent::new(name_of(choice), payload) }));
        }
        done.in_the_way.extend(plan.in_the_way);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fantasymapcraft_engine::{Authority, Caller, Session};
    use fantasymapcraft_geom::{BoolOp, BooleanBudget, boolean};
    use serde_json::{Value, json};

    fn call(s: &mut Session, name: &str, p: Value) -> Value {
        let r = crate::registry().unwrap();
        r.invoke(s, name, p, &Authority::without_files(Caller::Mcp), &CancelToken::new(), &NoProgress).unwrap().value
    }

    /// A town laid out only about each edit is the town laid out whole after it, object for object (by the map's hash), over
    /// seeded and chosen edits of one town several times wider than the ground an edit lays out again (so the edge of that ground
    /// cuts through the town), filled by a quarter with rows along some of its streets: steps moved, two streets moved in one step,
    /// streets deleted and drawn, landmarks with their yards, a building placed, shrunk and deleted (the reach of the largest that
    /// stood), a house moved by hand and one deleted, an edit while the Buildings layer is locked and the edits after the unlock,
    /// undo and redo.
    #[test]
    fn a_town_laid_out_near_an_edit_is_the_town_laid_out_whole() {
        let session =
            || Session::new().with_look(crate::packs::host_look(fantasymapcraft_doc::MapKind::City).unwrap()).with_packs(crate::packs::host_packs().unwrap());
        let (mut near, mut all) = (session(), session());
        let both = |near: &mut Session, all: &mut Session, name: &str, p: Value| {
            let a = call(near, name, p.clone());
            let was = super::super::adapt::WHOLE.with(|w| w.replace(true));
            let b = call(all, name, p);
            super::super::adapt::WHOLE.with(|w| w.set(was));
            // What is in the way is named only of what was laid out again.
            let (mut a, mut b) = (a, b);
            let in_the_way = |v: &mut Value| -> Vec<Value> {
                let lists = v["adapted"].as_array_mut().into_iter().flatten().filter_map(|a| a.as_object_mut()?.remove("in_the_way"));
                lists.flat_map(|l| l.as_array().cloned().unwrap_or_default()).collect()
            };
            let (some, every) = (in_the_way(&mut a), in_the_way(&mut b));
            assert!(some.iter().all(|i| every.contains(i)), "{name}: in the way {some:?}, laid out whole {every:?}");
            assert_eq!(a, b, "{name}: the same outcome");
            assert_eq!(near.map().unwrap().semantic_hash(), all.map().unwrap().semantic_hash(), "{name}: the same map");
            a
        };
        both(&mut near, &mut all, "map.new", json!({"kind":"city","seed":7,"half_extent_mu":2048}));
        // Long streets of many steps, a block apart: the town is about 3,000 units across, an edit's ground about 2,000 at most.
        let (span, block) = (1500_i64, 250_i64);
        let mut streets = Vec::new();
        for i in 0..=2 * span / block {
            let at = -span + i * block;
            let line = |k: i64| -span + k * block;
            let across: Vec<[i64; 2]> = (0..=2 * span / block).map(|k| [line(k), at + 6 * (k % 2)]).collect();
            let down: Vec<[i64; 2]> = (0..=2 * span / block).map(|k| [at + 6 * (k % 2), line(k)]).collect();
            for steps in [across, down] {
                let out = both(&mut near, &mut all, "route.draw", json!({"class":"street","curve":"straight","steps":steps}));
                streets.push((out["ids"]["object"].as_u64().unwrap(), steps));
            }
        }
        let outline = json!([[-span - 20, -span - 20], [span + 20, -span - 20], [span + 20, span + 20], [-span - 20, span + 20]]);
        both(&mut near, &mut all, "houses.quarter", json!({"outline":outline,"density":0.9,"backs":0.3,"trees":0.1,"seed":3}));
        // Every other row terraced (#871): its houses stand as wide as their walls.
        for (i, (street, _)) in streets.iter().step_by(7).enumerate() {
            both(&mut near, &mut all, "houses.row", json!({"street":street,"seed":2,"density":0.3,"terraced":i % 2 == 0}));
        }
        let mut seed = 0x9e37_79b9_u64;
        let mut below = |n: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            usize::try_from(seed >> 33).unwrap() % n
        };
        let houses = |s: &Session| {
            let map = s.map().unwrap();
            read(map, s.packs(), home(map).unwrap(), &CancelToken::new()).unwrap().houses
        };
        let lock = |on: bool| json!({"core":"city.buildings","on":on});
        let mut building = None;
        let mut most_kept = 0;
        super::super::adapt::NEAR.with(|n| n.set(0));
        for edit in 0..26 {
            let step = |near: &mut Session, all: &mut Session, below: &mut dyn FnMut(usize) -> usize| {
                let (street, steps) = &streets[below(streets.len())];
                let index = 1 + below(steps.len() - 2);
                let [x, y] = steps[index];
                // By up to a few lots' depth: across the lots of the streets beside it.
                let to = json!({"x": x + below(200) as i64 - 100, "y": y + below(200) as i64 - 100});
                both(near, all, "route.edit", json!({"id":street,"steps":[{"move":{"index":index,"x":to["x"],"y":to["y"]}}]}))
            };
            let out = match edit {
                0 => both(&mut near, &mut all, "houses.landmarks", json!({"seed":1})),
                2 => {
                    let standing = houses(&near);
                    both(&mut near, &mut all, "object.transform", json!({"ids":[standing[below(standing.len())].id.raw()],"move_by":[3, 2]}))
                }
                3 | 15 => {
                    let standing = houses(&near);
                    both(&mut near, &mut all, "object.delete", json!({"ids":[standing[below(standing.len())].id.raw()]}))
                }
                // Not laid out while locked: the step after the unlock lays out the whole town, wherever it is (a street at
                // one edge deleted while locked, whose houses stand on ground blocks still enclose, a step moved at the other
                // after).
                4 => both(&mut near, &mut all, "layer.set_locked", lock(true)),
                5 => {
                    let (street, _) = streets.remove(2);
                    both(&mut near, &mut all, "object.delete", json!({"ids":[street]}))
                }
                7 => {
                    let (street, steps) = &streets[21];
                    let [x, y] = steps[5];
                    both(&mut near, &mut all, "route.edit", json!({"id":street,"steps":[{"move":{"index":5,"x":x,"y":y + 60}}]}))
                }
                6 => both(&mut near, &mut all, "layer.set_locked", lock(false)),
                // Buildings far larger than a house, which houses make way for: one larger than the ground an edit lays out
                // again, then gone (houses come back as far as it reached), and one made smaller.
                8 | 18 => {
                    let at = [below(1600) as i64 - 800, below(1600) as i64 - 800];
                    let scale = if edit == 8 { 48 } else { 4 };
                    let out = both(&mut near, &mut all, "symbol.place", json!({"item":"church.1","x":at[0],"y":at[1],"scale":scale,"core":"city.buildings"}));
                    building = out["id"].as_u64().or(out["ids"]["object"].as_u64());
                    out
                }
                10 => both(&mut near, &mut all, "object.delete", json!({"ids":[building.unwrap()]})),
                20 => both(&mut near, &mut all, "object.transform", json!({"ids":[building.unwrap()],"scale_to":0.5})),
                11 => {
                    let (a, b) = (streets[below(streets.len())].0, streets[below(streets.len())].0);
                    both(&mut near, &mut all, "object.move", json!({"ids":[a, b],"offset":[7, -5]}))
                }
                12 => both(&mut near, &mut all, "history.undo", json!({})),
                13 => both(&mut near, &mut all, "history.redo", json!({})),
                14 => {
                    let (street, _) = streets.remove(below(streets.len()));
                    both(&mut near, &mut all, "object.delete", json!({"ids":[street]}))
                }
                16 => {
                    let (x, y) = (below(2400) as i64 - 1200, below(2400) as i64 - 1200);
                    let steps = vec![[x, y], [x + 60, y + 40], [x + 120, y + 30]];
                    let out = both(&mut near, &mut all, "route.draw", json!({"class":"street","curve":"straight","steps":steps}));
                    streets.push((out["ids"]["object"].as_u64().unwrap(), steps));
                    out
                }
                _ => step(&mut near, &mut all, &mut below),
            };
            let kept = out["adapted"].as_array().into_iter().flatten().filter_map(|a| a["kept"].as_u64()).sum::<u64>();
            most_kept = most_kept.max(kept);
        }
        let total = houses(&near).len() as u64;
        assert!(most_kept * 2 > total, "edits leave most of the town as it was: {most_kept} of {total}");
        // (The plans of the session laid out whole are counted too: half of them at the most.)
        let nears = super::super::adapt::NEAR.with(std::cell::Cell::get);
        assert!(nears > 10, "{nears} plans about an edit only");
    }

    /// A terraced row (#871) along a straight street: its houses stand wall to wall, their fronts on one line, where
    /// one that is not keeps the width of its drawing's shadow between neighbours and staggers its fronts; how much of the
    /// street its walls line goes up with the density; no two overlap; some houses still stand back behind a front yard
    /// (D249), as the seed chooses; and an edit far off leaves every house of it as it was.
    #[test]
    fn a_terraced_row_stands_wall_to_wall_on_one_line() {
        let session =
            || Session::new().with_look(crate::packs::host_look(fantasymapcraft_doc::MapKind::City).unwrap()).with_packs(crate::packs::host_packs().unwrap());
        // Each house's walls as `[left, right, near, far]` along and across the street, in map units, on the left side.
        let walls = |s: &Session| -> Vec<(u32, [f64; 4])> {
            let map = s.map().unwrap();
            let layer = home(map).unwrap();
            let r = read(map, s.packs(), layer, &CancelToken::new()).unwrap();
            let mut drawer = Drawer::new(map, s.packs());
            let mut out: Vec<(u32, [f64; 4])> = r
                .houses
                .iter()
                .filter(|h| h.key.side == Side::Left && !h.by_hand.tombstone)
                .map(|h| {
                    let rect = drawer.walled(r.kinds.get(h.kind).unwrap(), layer).unwrap().unwrap();
                    let ring = placed(rect, &h.xform).unwrap();
                    let points: Vec<GridPoint> = ring.rings().flat_map(|r| r.points()).copied().collect();
                    let q = fantasymapcraft_base::QUANTA_PER_MU as f64;
                    let (xs, ys) = (points.iter().map(|p| p.x as f64 / q), points.iter().map(|p| -p.y as f64 / q));
                    let [l, r, n, f] =
                        [xs.clone().fold(f64::MAX, f64::min), xs.fold(f64::MIN, f64::max), ys.clone().fold(f64::MAX, f64::min), ys.fold(f64::MIN, f64::max)];
                    (h.key.ordinal, [l, r, n, f])
                })
                .collect();
            out.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
            out
        };
        let row = |seed: u64, extra: Value| {
            let mut s = session();
            call(&mut s, "map.new", json!({"kind":"city","seed":4}));
            let street =
                call(&mut s, "route.draw", json!({"class":"street","curve":"straight","steps":[[-400,0],[0,0],[400,0]]}))["ids"]["object"].as_u64().unwrap();
            let mut p = json!({"street":street,"seed":seed,"side":"left","gap":[0, 0],"yards":0,"variety":0.5});
            p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            call(&mut s, "houses.row", p);
            s
        };
        // The share of the street its walls line, and the gaps between neighbours, the narrowest first.
        let lined = |w: &[(u32, [f64; 4])]| {
            let mut gaps: Vec<f64> = w.windows(2).map(|p| p[1].1[0] - p[0].1[1]).collect();
            assert!(gaps.iter().all(|&g| g >= 0.0), "no two overlap: {gaps:?}");
            gaps.sort_by(f64::total_cmp);
            (w.iter().map(|h| h.1[1] - h.1[0]).sum::<f64>() / 800.0, gaps)
        };
        // The fronts' spread: the farthest from the street less the nearest.
        let spread = |w: &[(u32, [f64; 4])]| w.iter().map(|h| h.1[2]).fold(f64::MIN, f64::max) - w.iter().map(|h| h.1[2]).fold(f64::MAX, f64::min);
        for seed in [3, 8, 21] {
            let plain = walls(&row(seed, json!({"density":1.0})));
            let terraced = walls(&row(seed, json!({"density":1.0,"terraced":true})));
            let ((share, gaps), (was, shadows)) = (lined(&terraced), lined(&plain));
            assert!(share > was, "seed {seed}: terraced walls line {share} of the street, not {was}");
            // Wall to wall but where two runs of lots meet: at each of the street's two stretches' middles and steps.
            let shadow = shadows.first().copied().unwrap_or(0.0);
            let apart = gaps.iter().filter(|&&g| g >= shadow / 4.0).count();
            assert!(shadow > 0.5 && apart <= 4, "seed {seed}: {apart} of the walls apart by a quarter of a shadow ({shadow}) or more: {gaps:?}");
            assert!(spread(&terraced) < 0.05 && spread(&plain) > 0.5, "seed {seed}: one front line, not {} and {}", spread(&terraced), spread(&plain));
            let mut less = 0.0;
            for density in [0.3, 0.6, 1.0] {
                let (share, _) = lined(&walls(&row(seed, json!({"density":density,"terraced":true}))));
                assert!(share > less, "seed {seed}: density {density} lines {share}, not more than {less}");
                less = share;
            }
        }
        // Front yards: some houses stand back of the line, by at least the shallowest yard (3 m).
        let back = (1..=6).filter(|&seed| {
            let w = walls(&row(seed, json!({"density":1.0,"terraced":true,"yards":0.3})));
            let line = w.iter().map(|h| h.1[2]).fold(f64::MAX, f64::min);
            w.iter().any(|h| h.1[2] > line + 3.0 * crate::route::MU_PER_M - 0.1)
        });
        assert!(back.count() > 0, "a seed gives a front yard");
        // A step moved at one end keeps every house of the other stretch: each stands as its kind is, as wide as its walls.
        let mut s = row(5, json!({"density":1.0,"terraced":true}));
        let standing = read(s.map().unwrap(), s.packs(), home(s.map().unwrap()).unwrap(), &CancelToken::new()).unwrap().houses;
        let far: Vec<(ObjectId, Payload)> = standing
            .iter()
            .filter(|h| h.xform.x < -20 * fantasymapcraft_base::QUANTA_PER_MU)
            .map(|h| (h.id, s.map().unwrap().object(h.id).unwrap().payload().clone()))
            .collect();
        let street = s.map().unwrap().objects().iter().find(|o| matches!(o.payload(), Payload::Line(l) if l.houses.is_some())).unwrap().id().raw();
        let out = call(&mut s, "route.edit", json!({"id":street,"steps":[{"move":{"index":2,"x":400,"y":20}}]}));
        assert!(far.len() > 10, "{} houses the edit does not reach", far.len());
        for (id, was) in &far {
            let now = s.map().unwrap().object(*id).map(|o| o.payload());
            assert_eq!(now, Some(was), "house {id:?}, far from the edit, stands as it stood: {out}");
        }
    }

    /// A terraced row of houses drawn with a stroked outline (#878 review): their footprint reaches as far as the stroke is
    /// drawn, half its width past the line, so neighbours' drawn walls, as the list draws them, meet without overlapping.
    #[test]
    fn a_terraced_row_of_stroked_houses_keeps_their_strokes_apart() {
        // Our own test symbol: a square roof and its outline on its edges, no shadow.
        let manifest = "format = 1\nid = \"test-stroked\"\nversion = 1\nname = \"Stroked houses\"\nlicence = \"CC0-1.0\"\nmodes = [\"city\"]\n";
        let symbol = r#"
id = "stroked"
mode = "city"
slot = "town.house.stroked"
weight = 1
view = "top_down"
size = [4096, 4096]
anchor = [2048, 2048]
default_size = 1600
footprint = { outer = [[0, 0], [0, 4096], [4096, 4096], [4096, 0]] }

[[parts]]
role = "roof_slate"
kind = "fill"
fill = [{ outer = [[0, 0], [0, 4096], [4096, 4096], [4096, 0]] }]

[[parts]]
role = "ink"
kind = "ink"
line = { points = [[0, 0], [4096, 0], [4096, 4096], [0, 4096]], closed = true }
"#;
        let pack = Pack::load(&[("pack.toml", manifest.as_bytes()), ("symbols/stroked.toml", symbol.as_bytes())], &fantasymapcraft_pack::PackLimits::default())
            .unwrap();
        let mut packs: Vec<_> = crate::packs::host_packs().unwrap().into();
        packs.push(std::sync::Arc::new(pack));
        let mut s = Session::new().with_look(crate::packs::host_look(fantasymapcraft_doc::MapKind::City).unwrap()).with_packs(packs);
        call(&mut s, "map.new", json!({"kind":"city","seed":4}));
        let street =
            call(&mut s, "route.draw", json!({"class":"street","curve":"straight","steps":[[-300,0],[0,0],[300,0]]}))["ids"]["object"].as_u64().unwrap();
        let mix = json!([{"item":"stroked","pack":"test-stroked"}]);
        let out = call(
            &mut s,
            "houses.row",
            json!({"street":street,"seed":3,"side":"left","gap":[0, 0],"yards":0,"variety":0,"density":1.0,"terraced":true,"mix":mix}),
        );
        // Each house as the list draws it: the map rectangle it covers, its stroke's half width included.
        let map = s.map().unwrap();
        let layer = home(map).unwrap();
        let scale = map.effective_scale(layer, false);
        let mut drawn: Vec<GridRect> = read(map, s.packs(), layer, &CancelToken::new())
            .unwrap()
            .houses
            .iter()
            .map(|h| {
                let Some(Payload::Instance { choice, xform, .. }) = map.object(h.id).map(|o| o.payload()) else { panic!("a house is a symbol") };
                let cancel = CancelToken::new();
                let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
                fantasymapcraft_derive::instance_list(s.packs(), s.look().unwrap(), Some(map), choice, xform, scale, &mut work).unwrap().unwrap().1
            })
            .collect();
        drawn.sort_by_key(|r| r.min().x);
        assert!(drawn.len() > 10, "{} houses: {out}", drawn.len());
        let q = fantasymapcraft_base::QUANTA_PER_MU as f64;
        let gaps: Vec<f64> = drawn.windows(2).map(|p| (p[1].min().x - p[0].max().x) as f64 / q).collect();
        // The cover is rounded out to whole quanta, a quantum each side.
        assert!(gaps.iter().all(|&g| g >= -2.0 / q), "no two drawn walls overlap: {gaps:?}");
        let touching = gaps.iter().filter(|&&g| g < 0.1).count();
        assert!(touching * 2 > gaps.len(), "most stand wall to wall: {gaps:?}");
    }

    /// A quarter's style is chosen for a whole stretch of street (#867 review): one quarter that covers most of a long stretch gives
    /// its style to the houses of the stretch in the next quarter too, far past its own ground. Changing that quarter lays out what
    /// laying out the whole town gives, there too.
    #[test]
    fn a_quarter_changed_lays_out_all_it_gives_its_style() {
        let session =
            || Session::new().with_look(crate::packs::host_look(fantasymapcraft_doc::MapKind::City).unwrap()).with_packs(crate::packs::host_packs().unwrap());
        let (mut near, mut all) = (session(), session());
        let both = |near: &mut Session, all: &mut Session, name: &str, p: Value| {
            let a = call(near, name, p.clone());
            let was = super::super::adapt::WHOLE.with(|w| w.replace(true));
            call(all, name, p);
            super::super::adapt::WHOLE.with(|w| w.set(was));
            assert_eq!(near.map().unwrap().semantic_hash(), all.map().unwrap().semantic_hash(), "{name}: the same map");
            a
        };
        both(&mut near, &mut all, "map.new", json!({"kind":"city","seed":7,"half_extent_mu":2048}));
        // One long stretch along the middle, between two more, and short streets across them all: small blocks along it.
        for y in [-80, 0, 80] {
            both(&mut near, &mut all, "route.draw", json!({"class":"street","curve":"straight","steps":[[-1500, y], [1500, y]]}));
        }
        for x in (-1400..=1400).step_by(100) {
            both(&mut near, &mut all, "route.draw", json!({"class":"alley","curve":"straight","steps":[[x, -90], [x, 90]]}));
        }
        let a = both(&mut near, &mut all, "houses.quarter", json!({"outline":[[-1520, -120], [300, -120], [300, 120], [-1520, 120]],"seed":3,"density":0.6}))
            ["quarter"]
            .as_u64()
            .unwrap();
        both(&mut near, &mut all, "houses.quarter", json!({"outline":[[300, -120], [1520, -120], [1520, 120], [300, 120]],"seed":4,"density":1.0}));
        assert!(near.map().unwrap().settings().houses_settled.is_some(), "a town laid out whole is settled");
        both(&mut near, &mut all, "houses.quarter", json!({"quarter":a,"seed":9}));
        both(&mut near, &mut all, "houses.quarter", json!({"quarter":a,"density":0.9,"variety":0.2}));
    }

    /// Houses a lock keeps from being let go (#867 review): a plan that leaves them so does not settle the town, as it is not what
    /// laying it all out gives once the lock is lifted (a lock of a layer they stand in changes no object), so the next plan lays
    /// it all out.
    #[test]
    fn houses_a_lock_kept_from_being_let_go_are_let_go_after_it() {
        let session =
            || Session::new().with_look(crate::packs::host_look(fantasymapcraft_doc::MapKind::City).unwrap()).with_packs(crate::packs::host_packs().unwrap());
        let (mut near, mut all) = (session(), session());
        let both = |near: &mut Session, all: &mut Session, name: &str, p: Value| {
            let a = call(near, name, p.clone());
            let was = super::super::adapt::WHOLE.with(|w| w.replace(true));
            call(all, name, p);
            super::super::adapt::WHOLE.with(|w| w.set(was));
            assert_eq!(near.map().unwrap().semantic_hash(), all.map().unwrap().semantic_hash(), "{name}: the same map");
            a
        };
        both(&mut near, &mut all, "map.new", json!({"kind":"city","seed":7,"half_extent_mu":2048}));
        let street = |near: &mut Session, all: &mut Session, y: i64| {
            let out = both(near, all, "route.draw", json!({"class":"street","curve":"straight","steps":[[-600, y], [0, y], [600, y]]}));
            let id = out["ids"]["object"].as_u64().unwrap();
            both(near, all, "houses.row", json!({"street":id,"seed":2,"density":1.0}));
            id
        };
        let (moved, far) = (street(&mut near, &mut all, 0), street(&mut near, &mut all, 1400));
        // Some houses locked, the Buildings layer not.
        let map = near.map().unwrap();
        let some: Vec<u64> = read(map, near.packs(), home(map).unwrap(), &CancelToken::new())
            .unwrap()
            .houses
            .iter()
            .filter(|h| h.xform.x < -300 * fantasymapcraft_base::QUANTA_PER_MU && h.xform.y.abs() < 40 * fantasymapcraft_base::QUANTA_PER_MU)
            .take(3)
            .map(|h| h.id.raw())
            .collect();
        both(&mut near, &mut all, "object.set_locked", json!({"ids":some,"locked":true}));
        // The street moved away from its houses: those the lock keeps are left where they stand, still its own.
        let out = both(&mut near, &mut all, "route.edit", json!({"id":moved,"steps":[{"move":{"index":0,"x":0,"y":-600}}]}));
        assert!(near.map().unwrap().settings().houses_settled.is_none(), "not settled while a lock keeps houses from being let go: {out}");
        // Unlocked, they are let go; a step moved far off after that, as laying the whole town out does.
        both(&mut near, &mut all, "object.set_locked", json!({"ids":some,"locked":false}));
        both(&mut near, &mut all, "route.edit", json!({"id":far,"steps":[{"move":{"index":1,"x":10,"y":1410}}]}));
    }

    /// A pack that is not here makes the town no slower to follow its streets: one that gives it nothing is no matter, and with a building
    /// of it by hand the town is laid out about each edit still, but for the first. Once the pack is here, an edit far off gets the
    /// houses off that building.
    #[test]
    fn a_town_that_lacks_a_drawing_is_laid_out_about_its_edits_and_whole_once_it_is_here() {
        let manifest = "format = 1\nid = \"test-hall\"\nversion = 1\nname = \"A hall\"\nlicence = \"CC0-1.0\"\nmodes = [\"city\"]\n";
        let hall = include_str!("../../../../packs/city-market-town/symbols/house-medium.2.toml");
        let files: [(&str, &[u8]); 2] = [("pack.toml", manifest.as_bytes()), ("symbols/house-medium.2.toml", hall.as_bytes())];
        let theirs = Pack::load(&files, &fantasymapcraft_pack::PackLimits::default()).unwrap();
        let opened =
            |s: Session, here: bool| s.with_packs(crate::packs::host_packs().unwrap().into_iter().chain(here.then(|| std::sync::Arc::new(theirs.clone()))));
        let nears = || super::super::adapt::NEAR.with(std::cell::Cell::get);
        let mut s = opened(Session::new().with_look(crate::packs::host_look(fantasymapcraft_doc::MapKind::City).unwrap()), true);
        call(&mut s, "map.new", json!({"kind":"city","seed":7,"half_extent_mu":2048}));
        for y in [0, 1400] {
            let street = call(&mut s, "route.draw", json!({"class":"street","curve":"straight","steps":[[-600, y], [600, y]]}))["ids"]["object"].clone();
            call(&mut s, "houses.row", json!({"street":street,"seed":2,"density":1.0}));
        }
        let alley = call(&mut s, "route.draw", json!({"class":"alley","curve":"straight","steps":[[0, -60], [0, -90]]}))["ids"]["object"].clone();
        let to = |s: &mut Session, x: i64, y: i64| {
            call(s, "route.edit", json!({"id":alley,"steps":[{"move":{"index":0,"x":x,"y":y - 60}},{"move":{"index":1,"x":x,"y":y - 90}}]}));
        };
        // A pack that is not here, asked last of all.
        let (mut look, mut packs) = (s.map().unwrap().look().clone(), s.map().unwrap().packs().to_vec());
        let absent = fantasymapcraft_doc::PackRef { id: RefId::new("nobody.here").unwrap(), version: 1, content_hash: [7; 32], name: None };
        look.filled_from.push(absent.id.clone());
        packs.push(absent);
        packs.sort_by(|a, b| a.id.cmp(&b.id));
        let map = s.map().unwrap().with_look(look, packs).unwrap();
        let host = crate::packs::host_look(fantasymapcraft_doc::MapKind::City).unwrap();
        let mut s = opened(Session::with_map(map, Some(host)).unwrap(), true);
        let was = nears();
        to(&mut s, 200, 0);
        assert_eq!(nears(), was + 1, "about the edit alone");

        // A building of theirs where a house stands; then without the pack.
        let layer = home(s.map().unwrap()).unwrap();
        let read = |s: &Session| read(s.map().unwrap(), s.packs(), layer, &CancelToken::new()).unwrap();
        let at = read(&s).houses.iter().map(|h| h.xform).filter(|x| x.y.abs() < 100 * 1024).min_by_key(|x| (x.x - 200 * 1024).abs()).unwrap();
        let (x, y) = at.point().to_mu();
        call(&mut s, "symbol.place", json!({"item":"house-medium.2","pack":"test-hall","x":x.0,"y":y.0}));
        let on_it = |s: &Session| read(s).houses.iter().filter(|h| (h.xform.x - at.x).abs() < 3 * 1024 && (h.xform.y - at.y).abs() < 3 * 1024).count();
        assert_eq!(on_it(&s), 0, "the row makes room");
        let mut s = opened(s, false);
        // Beside it, so its ground is laid out again.
        let mut near = Vec::new();
        for k in 0..3 {
            let was = nears();
            to(&mut s, 210 + 10 * k, 0);
            near.push(nears() - was);
            let now = s.map().unwrap().settings();
            assert!(now.houses_settled.is_some() && now.houses_lacking.is_some());
        }
        let map = s.map().unwrap();
        let without = map.with_settings(MapSettings { houses_lacking: None, ..map.settings().clone() }).unwrap();
        assert_eq!(without.semantic_hash(), map.semantic_hash(), "no content of the map");
        assert_eq!(near, [0, 1, 1], "whole once, for what lacks now, then about each edit");
        assert!(on_it(&s) > 0, "nothing tells what ground it takes");
        to(&mut s, 0, 1400);
        assert!(on_it(&s) > 0);
        let mut s = opened(s, true);
        to(&mut s, 10, 1400);
        assert_eq!(on_it(&s), 0, "off it again, though the edit is far away");
        assert_eq!(s.map().unwrap().settings().houses_lacking, None, "nothing lacks now");
    }

    /// Two packs that are not here, of which the second alone has the drawing of a building the town keeps off: it is not known until both are
    /// here, in whatever order they come back, and then an edit far off gets the houses off that building.
    #[test]
    fn a_town_that_lacks_two_packs_is_whole_once_both_are_here() {
        let hall = include_str!("../../../../packs/city-market-town/symbols/house-medium.2.toml");
        let [first, second] = ["test-first", "test-second"].map(|id| {
            let manifest = format!("format = 1\nid = \"{id}\"\nversion = 1\nname = \"{id}\"\nlicence = \"CC0-1.0\"\nmodes = [\"city\"]\n");
            let slot = if id == "test-second" { "own.hall" } else { "own.other" };
            let hall = hall.lines().map(|l| if l.starts_with("slot = ") { format!("slot = \"{slot}\"\n") } else { format!("{l}\n") }).collect::<String>();
            let files: [(&str, &[u8]); 2] = [("pack.toml", manifest.as_bytes()), ("symbols/house-medium.2.toml", hall.as_bytes())];
            Pack::load(&files, &fantasymapcraft_pack::PackLimits::default()).unwrap()
        });
        let with = |s: Session, here: [bool; 2]| {
            let theirs = [&first, &second].into_iter().zip(here).filter(|(_, here)| *here).map(|(p, _)| p.clone());
            s.with_packs(crate::packs::host_packs().unwrap().into_iter().chain(theirs.into_iter().map(std::sync::Arc::new)))
        };
        let host = || crate::packs::host_look(fantasymapcraft_doc::MapKind::City).unwrap();
        let mut s = with(Session::new().with_look(host()), [true; 2]);
        call(&mut s, "map.new", json!({"kind":"city","seed":7,"half_extent_mu":2048}));
        for y in [0, 1400] {
            let street = call(&mut s, "route.draw", json!({"class":"street","curve":"straight","steps":[[-600, y], [600, y]]}))["ids"]["object"].clone();
            call(&mut s, "houses.row", json!({"street":street,"seed":2,"density":1.0}));
        }
        let alley = call(&mut s, "route.draw", json!({"class":"alley","curve":"straight","steps":[[0, 1340], [0, 1310]]}))["ids"]["object"].clone();
        let far = |s: &mut Session, x: i64| {
            call(s, "route.edit", json!({"id":alley,"steps":[{"move":{"index":0,"x":x,"y":1340}},{"move":{"index":1,"x":x,"y":1310}}]}));
        };
        // The map takes its symbols from both, the first asked before the second.
        let (mut look, mut packs) = (s.map().unwrap().look().clone(), s.map().unwrap().packs().to_vec());
        for p in [&first, &second] {
            let id = RefId::new(p.manifest().id.as_str()).unwrap();
            look.filled_from.push(id.clone());
            packs.push(fantasymapcraft_doc::PackRef { id, version: 1, content_hash: p.content_hash(), name: None });
        }
        packs.sort_by(|a, b| a.id.cmp(&b.id));
        let map = s.map().unwrap().with_look(look, packs).unwrap();
        let mut s = with(Session::with_map(map, Some(host())).unwrap(), [true; 2]);

        let layer = home(s.map().unwrap()).unwrap();
        let read = |s: &Session| read(s.map().unwrap(), s.packs(), layer, &CancelToken::new()).unwrap();
        let at = read(&s).houses.iter().map(|h| h.xform).filter(|x| x.y.abs() < 100 * 1024).min_by_key(|x| (x.x - 200 * 1024).abs()).unwrap();
        let (x, y) = at.point().to_mu();
        call(&mut s, "symbol.place", json!({"slot":"own.hall","x":x.0,"y":y.0,"core":"city.buildings"}));
        let on_it = |s: &Session| read(s).houses.iter().filter(|h| (h.xform.x - at.x).abs() < 3 * 1024 && (h.xform.y - at.y).abs() < 3 * 1024).count();
        assert_eq!(on_it(&s), 0, "the row makes room");
        let placed = s.map().unwrap().clone();
        for back in [[true, false], [false, true]] {
            let mut s = with(Session::with_map(placed.clone(), Some(host())).unwrap(), [false; 2]);
            far(&mut s, 10);
            assert!(on_it(&s) > 0 && s.map().unwrap().settings().houses_lacking.is_some(), "nothing tells what ground it takes");
            let mut s = with(s, back);
            far(&mut s, 20);
            assert!(on_it(&s) > 0 && s.map().unwrap().settings().houses_lacking.is_some(), "{back:?}: the other may have it");
            let mut s = with(s, [true; 2]);
            far(&mut s, 30);
            assert_eq!((on_it(&s), s.map().unwrap().settings().houses_lacking), (0, None), "{back:?}, then both");
        }
    }

    /// Houses a lock keeps as they stand where the plan would draw others (#867 review): a quarter's seed changed while some of
    /// its houses are locked leaves them as they were, so the town is not settled, and after the unlock an edit far off lays
    /// out what laying it all out gives.
    #[test]
    fn houses_a_lock_kept_as_they_were_unsettle_the_town() {
        let session =
            || Session::new().with_look(crate::packs::host_look(fantasymapcraft_doc::MapKind::City).unwrap()).with_packs(crate::packs::host_packs().unwrap());
        let (mut near, mut all) = (session(), session());
        let both = |near: &mut Session, all: &mut Session, name: &str, p: Value| {
            let a = call(near, name, p.clone());
            let was = super::super::adapt::WHOLE.with(|w| w.replace(true));
            call(all, name, p);
            super::super::adapt::WHOLE.with(|w| w.set(was));
            assert_eq!(near.map().unwrap().semantic_hash(), all.map().unwrap().semantic_hash(), "{name}: the same map");
            a
        };
        both(&mut near, &mut all, "map.new", json!({"kind":"city","seed":7,"half_extent_mu":2048}));
        for y in [-80, 0, 80] {
            both(&mut near, &mut all, "route.draw", json!({"class":"street","curve":"straight","steps":[[-600, y], [600, y]]}));
        }
        for x in (-600..=600).step_by(200) {
            both(&mut near, &mut all, "route.draw", json!({"class":"alley","curve":"straight","steps":[[x, -90], [x, 90]]}));
        }
        let far = both(&mut near, &mut all, "route.draw", json!({"class":"street","curve":"straight","steps":[[-600, 1400], [0, 1400], [600, 1400]]}));
        let far = far["ids"]["object"].as_u64().unwrap();
        both(&mut near, &mut all, "houses.row", json!({"street":far,"seed":2,"density":1.0}));
        let q = both(&mut near, &mut all, "houses.quarter", json!({"outline":[[-620, -120], [620, -120], [620, 120], [-620, 120]],"seed":3,"density":1.0}))
            ["quarter"]
            .as_u64()
            .unwrap();
        assert!(near.map().unwrap().settings().houses_settled.is_some(), "a town laid out whole is settled");
        // Some of the quarter's houses locked, the Buildings layer not.
        let map = near.map().unwrap();
        let some: Vec<u64> = read(map, near.packs(), home(map).unwrap(), &CancelToken::new())
            .unwrap()
            .houses
            .iter()
            .filter(|h| h.xform.y.abs() < 200 * fantasymapcraft_base::QUANTA_PER_MU)
            .step_by(30)
            .map(|h| h.id.raw())
            .collect();
        assert!(some.len() > 5, "{}", some.len());
        both(&mut near, &mut all, "object.set_locked", json!({"ids":some,"locked":true}));
        let out = both(&mut near, &mut all, "houses.quarter", json!({"quarter":q,"seed":9}));
        assert!(near.map().unwrap().settings().houses_settled.is_none(), "not settled while a lock keeps houses as they were: {out}");
        both(&mut near, &mut all, "object.set_locked", json!({"ids":some,"locked":false}));
        both(&mut near, &mut all, "route.edit", json!({"id":far,"steps":[{"move":{"index":1,"x":10,"y":1410}}]}));
    }

    /// Where a street crosses a canal, a row of houses on both sides keeps off the bridge: its deck,
    /// its parapets and the wings they turn out onto the banks (R6 C8), not only the street and the water.
    /// The same when the canal is dug after the row: the edit lays the row again (`adapt`), off the new bridge.
    #[test]
    fn a_row_keeps_off_a_bridge_and_its_wings() {
        for water_first in [true, false] {
            let mut s =
                Session::new().with_look(crate::packs::host_look(fantasymapcraft_doc::MapKind::City).unwrap()).with_packs(crate::packs::host_packs().unwrap());
            call(&mut s, "map.new", json!({"kind":"city","seed":4}));
            let canal = json!({"kind":"water","outline":[[-20,-300],[20,-300],[20,300],[-20,300]]});
            if water_first {
                call(&mut s, "surface.draw", canal.clone());
            }
            let street = call(&mut s, "route.draw", json!({"class":"street","curve":"straight","steps":[[-200,0],[200,0]]}))["ids"]["object"].as_u64().unwrap();
            call(&mut s, "houses.row", json!({"street":street,"seed":2,"density":1.0}));
            if !water_first {
                call(&mut s, "surface.draw", canal);
            }
            let map = s.map().unwrap();
            let bridges = fantasymapcraft_derive::build::town_bridges(map, &mut Work::new(Budget::default(), &CancelToken::new(), &NoProgress)).unwrap();
            assert_eq!(bridges.len(), 1, "one bridge");
            let r = read(map, s.packs(), home(map).unwrap(), &CancelToken::new()).unwrap();
            assert!(r.houses.len() > 6, "houses on both banks: {}", r.houses.len());
            let limits = map.meta().limits;
            let live = |id: ObjectId| map.object(id).is_some_and(|o| !matches!(o.payload(), Payload::Instance { placement, .. } if placement.tombstone));
            for h in r.houses.iter().filter(|h| live(h.id)) {
                let ground = placed(h.footprint, &h.xform).unwrap();
                for (_, bridge) in &bridges {
                    let met = boolean(&ground, bridge, BoolOp::Intersection, &limits, &BooleanBudget::default()).unwrap();
                    assert!(met.is_empty(), "a house at {:?} stands on the bridge (water first: {water_first})", h.xform.point().to_mu());
                }
            }
        }
    }
}
