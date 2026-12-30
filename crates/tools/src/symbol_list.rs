//! `symbol.list`: the symbols a map can be given, so nobody has to guess a slot's id: every slot the loaded packs have for
//! the map's kind, or one slot's drawings, each with its size and the seed that picks it, beside a picture of them.
//!
//! **Which.** Each slot from the pack the map draws it from (`derive`'s [`Resolver`]: the look's own pack by its theme, then
//! the others), in byte order, that `symbol.place` takes ([`crate::symbol::check_slot`]). Left out are a pack's own names for symbols its theme lends to other slots
//! ([`Pack::only_lent`]) and slots another command places ([`has_its_own_tool`]), as the editor's Symbols sheet leaves them,
//! and slots a pack keeps only for the maps that have them ([`crate::symbol::instead_of`]).
//!
//! **Another pack's.** `pack` lists what one loaded pack holds, whatever look the map has: each drawing is placed as it is by
//! `item` with that pack (`symbol.place`, `scatter.fill`), painted in the map's colours; by its slot only where the map draws
//! that slot from that pack.
//!
//! **The picture.** One tile a row of the list, left to right and top to bottom, `columns` a row, each drawing fitted to its
//! tile on the look's paper: sizes are read from the list, not from the picture. The editor's tiles are drawn by the same
//! code ([`fitted`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::{Arg, Limits, Message, Quanta, Seed, units::QUANTA_PER_MU};
use fantasymapcraft_derive::{
    Budget, CancelToken, Defs, DisplayList, Item, Lod, NoProgress, Paint, PathStyle, Resolved, Resolver, RolePaints, ViewId, Work, Xform, map_packs, stipple,
};
use fantasymapcraft_doc::{RefId, SymbolChoice};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Loaded, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_pack::{Colour, ItemId, Mode, Pack, PackId, Palette, Role, SlotId, Symbol};
use fantasymapcraft_render::CpuBackend;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::symbol::{mode_of, slot_ref};

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: "symbol.list",
    title: "Symbols to place",
    summary: "Discover symbols available on this map. With no arguments, list slots, their packs, variants, area-fill support and drawn sizes in map units at scale 1. A `placeholder` slot has only a plain development shape: choose another for a finished map. With `slot`, list its drawings, each with its `item` and a `seed` that picks it (null: place it by `item`). With `pack`, inspect another loaded pack. A picture is included unless `picture: false`; drawings are fitted individually, so compare sizes using the numbers.",
    beginner: "See which mountains, trees, towns and other symbols there are.",
    area: Area::Symbol,
    modes: ModeSet::ALL,
    effects: Effects::READ_ONLY,
    params: Params::of::<ListSymbols>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps: ReadWriteSet::reads_map,
    run: list,
}];

/// `symbol.list`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListSymbols {
    /// One slot (`terrain.mountain`), to list its drawings; every slot when left out, but one a pack keeps only for maps that have it.
    #[serde(default)]
    pub slot: Option<String>,
    /// One loaded pack (`world-pencil`), to list what it has without changing the map's look. All of it can be placed as it
    /// is, by `item` and `pack` together; `by_slot` says whether the slot alone gives its drawings on this map.
    #[serde(default)]
    pub pack: Option<String>,
    /// Whether to draw the picture; yes when left out.
    #[serde(default)]
    pub picture: Option<bool>,
}

impl ParamType for ListSymbols {
    fn check(&self) -> Result<(), ToolError> {
        if let Some(pack) = &self.pack {
            pack_id(pack)?;
        }
        self.slot.as_deref().map_or(Ok(()), |s| slot_id(s).map(drop))
    }
}

fn slot_id(slot: &str) -> Result<SlotId, ToolError> {
    let id = SlotId::new(slot).map_err(|_| fantasymapcraft_engine::invalid!("slot", "is not a slot id"))?;
    slot_ref(&id)?;
    Ok(id)
}

fn pack_id(pack: &str) -> Result<PackId, ToolError> {
    PackId::new(pack).map_err(|_| fantasymapcraft_engine::invalid!("pack", "is not a pack id"))
}

/// The most rows drawn: a picture's side stays within a preview's.
const MAX_TILES: usize = 100;
/// The most tiles in a row, and the largest side of a tile in pixels.
const COLUMNS: usize = 10;
const TILE_PX: u32 = 160;
/// A tile's side in the picture's own space.
const TILE: i64 = 1 << 16;
/// Seeds tried for one that picks a drawing: with the most drawings a slot has in our packs (6), all are met long before.
const SEEDS: u64 = 512;

/// Whether another tool puts down what `slot` draws, so a chooser of symbols does not offer it: a door or window, which
/// stands in a wall (`battle.opening`), and the pieces of a table with its chairs (`symbol.table_set`).
pub fn has_its_own_tool(slot: &str) -> bool {
    slot.starts_with("opening.") || slot.starts_with("prop.set-")
}

/// Whether `slot` can fill an area on a map of `mode` from `pack`.
pub fn fills_areas(pack: &Pack, slot: &str, mode: Mode) -> bool {
    pack.is_area_slot(slot) && pack.symbols().any(|s| s.mode() == mode && s.slot().as_str() == slot)
}

/// The width and height in map units of what a symbol draws, placed at scale 1 in a layer whose symbols are drawn at
/// `size` ([`fantasymapcraft_doc::Map::effective_scale`]): its drawing, not its box, which can be much larger.
fn placed_size(symbol: &Symbol, size: f64) -> [f64; 2] {
    // The box is drawn `default_size` wide; the drawing is its part of that.
    let per_quantum = symbol.info().default_size as f64 / QUANTA_PER_MU as f64 * size / symbol.size().x.max(1) as f64;
    let drawn = drawn_box(symbol);
    let (min, max) = (drawn.min(), drawn.max());
    [(max.x - min.x) as f64 * per_quantum, (max.y - min.y) as f64 * per_quantum]
}

/// To a hundredth of a map unit: what a placement needs, and no more digits than a reader does.
fn rounded(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// The slots of `mode` that a map drawn in `look` can be given, in byte order.
fn slots(map: &fantasymapcraft_doc::Map, packs: &[Arc<Pack>], look: Option<&fantasymapcraft_pack::Look>, mode: Mode) -> Vec<SlotId> {
    let mut found: BTreeSet<SlotId> = BTreeSet::new();
    for pack in map_packs(map, packs, look) {
        let filed: BTreeSet<&SlotId> = pack.symbols().filter(|s| s.mode() == mode).map(Symbol::slot).collect();
        found.extend(filed.into_iter().filter(|slot| !pack.only_lent(slot, mode)).cloned());
        if let Some(theme) = look.and_then(|l| pack.look_theme(l)) {
            found.extend(theme.slots.keys().cloned());
        }
    }
    let offered = |s: &SlotId| !has_its_own_tool(s.as_str()) && crate::symbol::instead_of(map, packs, s).is_none();
    found.into_iter().filter(|s| offered(s) && crate::symbol::check_slot(map, packs, s).is_ok()).collect()
}

/// A slot's drawings as a map would pick them: their pack, and each with the least seed that picks it.
struct Drawings {
    pack: usize,
    of: Vec<(ItemId, Option<u64>)>,
}

fn drawings(resolver: &mut Resolver, packs: &[Arc<Pack>], mode: Mode, slot: &RefId, work: &mut Work<'_>) -> Result<Option<Drawings>, ToolError> {
    let fail = |e: fantasymapcraft_derive::DeriveError| ToolError::from_explain(&e);
    let Some((pack, items)) = resolver.variants(packs, mode, slot, work).map_err(fail)? else { return Ok(None) };
    let mut of: Vec<(ItemId, Option<u64>)> = items.into_iter().map(|id| (id, None)).collect();
    for seed in 0..SEEDS {
        if of.iter().all(|(_, s)| s.is_some()) {
            break;
        }
        let choice = SymbolChoice::Slot { slot: slot.clone(), variant_seed: Seed(seed) };
        if let Resolved::Art { symbol, .. } = resolver.resolve(packs, mode, &choice, work).map_err(fail)?
            && let Some((_, first)) = of.iter_mut().find(|(id, s)| s.is_none() && id == symbol.id())
        {
            *first = Some(seed);
        }
    }
    Ok(Some(Drawings { pack, of }))
}

/// The drawings of `slot` there are for a frame's corners on `map` in `look` ([`crate::finish::CornerKind::slot`]), each with the least
/// seed that picks it (`finish.frame`'s `corner_seed`), and their pack by its place in `packs`; `None` when there are none.
pub fn corner_drawings(
    map: &fantasymapcraft_doc::Map,
    packs: &[Arc<Pack>],
    look: Option<&fantasymapcraft_pack::Look>,
    slot: &str,
) -> Option<(usize, Vec<(ItemId, u64)>)> {
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let slot = RefId::new(slot).ok()?;
    let found = drawings(&mut Resolver::of(Some(map), packs, look), packs, mode_of(map.kind()), &slot, &mut work).ok()??;
    let of: Vec<_> = found.of.into_iter().filter_map(|(item, seed)| Some((item, seed?))).collect();
    (!of.is_empty()).then_some((found.pack, of))
}

/// The drawing `corners` of a frame on `map` in `look` shows.
pub fn corner_shown(
    map: &fantasymapcraft_doc::Map,
    packs: &[Arc<Pack>],
    look: Option<&fantasymapcraft_pack::Look>,
    corners: &fantasymapcraft_doc::FrameCorners,
) -> Option<ItemId> {
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let choice = SymbolChoice::Slot { slot: corners.slot.clone(), variant_seed: corners.variant_seed };
    match Resolver::of(Some(map), packs, look).resolve(packs, mode_of(map.kind()), &choice, &mut work) {
        Ok(Resolved::Art { symbol, .. }) => Some(symbol.id().clone()),
        _ => None,
    }
}

/// The loaded packs with symbols `map` may be given, of its `mode`, each once: not our development shapes, unless it names them.
fn packs_of<'p>(map: &fantasymapcraft_doc::Map, packs: &'p [Arc<Pack>], mode: Mode) -> Vec<&'p str> {
    let offered = |p: &&Arc<Pack>| crate::packs::offered(map, p.manifest().id.as_str()) && p.symbols().any(|s| s.mode() == mode);
    let mut ids: Vec<&str> = packs.iter().filter(offered).map(|p| p.manifest().id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// The loaded pack `id` as `symbol.place` takes an `item` from it; refused, naming those there are, when none is loaded.
fn loaded_pack<'p>(map: &fantasymapcraft_doc::Map, loaded: Loaded<'p>, mode: Mode, id: &str) -> Result<&'p Pack, ToolError> {
    let packs = loaded.packs;
    let found = loaded.choose(map.packs(), id).filter(|_| packs_of(map, packs, mode).contains(&id));
    found.map(|p| &**p).ok_or_else(|| {
        let text = Message::new("Package {pack} is not loaded, or has no symbols for {mode} maps; these have: {packs}.");
        ToolError::Failed(text.with("pack", lit(id)).with("mode", lit(mode.id())).with("packs", lit(packs_of(map, packs, mode).join(", "))))
    })
}

fn lit(s: impl Into<String>) -> Arg {
    Arg::Literal(s.into())
}

fn list(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<ListSymbols>(params)?;
    let map = tx.map()?;
    let (packs, look, mode) = (tx.packs(), tx.look().ok(), mode_of(map.kind()));
    let mut work = Work::new(Budget::default(), tx.cancel(), tx.progress());
    let mut resolver = Resolver::of(Some(map), packs, look);
    let asked = p.slot.as_deref().map(slot_id).transpose()?;
    // As symbol.place draws one, in the layer it goes to when none is given.
    let size = |slot: &SlotId| map.layer(crate::symbol::core_for(map.kind(), slot.as_str())).map_or(1.0, |c| map.effective_scale(c.insert_into, false));
    let filling = crate::scatter::asked(map, packs);
    let fills = |slot: &SlotId| filling.iter().any(|p| fills_areas(p, slot.as_str(), mode));
    let mut tiles: Vec<(&Pack, &Symbol)> = Vec::new();
    let mut value = match &asked {
        _ if p.pack.is_some() => {
            let pack = loaded_pack(map, tx.loaded(), mode, p.pack.as_deref().unwrap_or_default())?;
            let mut of: BTreeMap<&SlotId, Vec<&Symbol>> = BTreeMap::new();
            for symbol in pack.symbols().filter(|s| s.mode() == mode && !has_its_own_tool(pack.map_slot(s).as_str())) {
                of.entry(pack.map_slot(symbol)).or_default().push(symbol);
            }
            let id = pack.manifest().id.as_str();
            // Whether the map draws the slot from this pack, so that naming the slot gives its drawings.
            let mut by_slot = |slot: &SlotId| -> Result<bool, ToolError> {
                let from = resolver.variants(packs, mode, &slot_ref(slot)?, &mut work).map_err(|e| ToolError::from_explain(&e))?;
                Ok(crate::symbol::check_slot(map, packs, slot).is_ok() && from.and_then(|(at, _)| packs.get(at)).is_some_and(|p| std::ptr::eq(&**p, pack)))
            };
            match &asked {
                Some(slot) => {
                    let symbols = of.remove(slot).ok_or_else(|| {
                        let text =
                            Message::new("Package {pack} has no symbol for slot {slot} in {mode} maps: list the package without a slot to see what it has.");
                        ToolError::Failed(text.with("pack", lit(id)).with("slot", lit(slot.as_str())).with("mode", lit(mode.id())))
                    })?;
                    crate::symbol::refuse_kept(slot, pack.instead_of(slot.as_str()))?;
                    let rows: Vec<Value> = symbols
                        .iter()
                        .map(|s| {
                            let [w, h] = placed_size(s, size(slot)).map(rounded);
                            json!({ "item": s.id().as_str(), "width": w, "height": h })
                        })
                        .collect();
                    tiles.extend(symbols.into_iter().map(|s| (pack, s)));
                    json!({ "slot": slot.as_str(), "name": crate::object::slot_label_of(pack, map.kind(), slot), "pack": id, "by_slot": by_slot(slot)?, "fills_areas": fills_areas(pack, slot.as_str(), mode), "symbols": rows })
                }
                None => {
                    let mut rows = Vec::new();
                    for (slot, symbols) in of.iter().filter(|(slot, _)| pack.instead_of(slot.as_str()).is_none()) {
                        let items: Vec<&str> = symbols.iter().map(|s| s.id().as_str()).collect();
                        rows.push(json!({ "slot": slot.as_str(), "name": crate::object::slot_label_of(pack, map.kind(), slot), "by_slot": by_slot(slot)?, "fills_areas": fills_areas(pack, slot.as_str(), mode), "items": items }));
                        tiles.extend(symbols.first().map(|s| (pack, *s)));
                    }
                    json!({ "pack": id, "slots": rows })
                }
            }
        }
        Some(slot) => {
            crate::symbol::check_slot(map, packs, slot)?;
            crate::symbol::refuse_kept(slot, crate::symbol::instead_of(map, packs, slot).as_ref())?;
            let Some(found) = drawings(&mut resolver, packs, mode, &slot_ref(slot)?, &mut work)? else {
                return Err(crate::symbol::no_symbol(slot, mode));
            };
            let pack = packs.get(found.pack).ok_or(fantasymapcraft_engine::invalid!("slot", "is not a slot id"))?;
            let mut rows = Vec::new();
            for (item, seed) in &found.of {
                let Some(symbol) = pack.symbol(item) else { continue };
                let [w, h] = placed_size(symbol, size(slot)).map(rounded);
                rows.push(json!({ "item": item.as_str(), "seed": seed, "width": w, "height": h }));
                tiles.push((pack, symbol));
            }
            let label = crate::object::slot_label_of(pack, map.kind(), slot);
            let placeholder = pack.manifest().id.as_str() == crate::packs::DEV_WORLD;
            json!({ "slot": slot.as_str(), "name": label, "pack": pack.manifest().id.as_str(), "placeholder": placeholder, "fills_areas": fills(slot), "symbols": rows })
        }
        None => {
            let mut rows = Vec::new();
            for slot in slots(map, packs, look, mode) {
                let Some((at, items)) = resolver.variants(packs, mode, &slot_ref(&slot)?, &mut work).map_err(|e| ToolError::from_explain(&e))? else {
                    continue;
                };
                let Some(pack) = packs.get(at) else { continue };
                // What a pack the person does not show gives is not offered, but where the map is in that pack's own look.
                if !tx.loaded().not_offered.offers(pack) && !look.is_some_and(|l| pack.look(&l.id) == Some(l)) {
                    continue;
                }
                let symbols: Vec<&Symbol> = items.iter().filter_map(|id| pack.symbol(id)).collect();
                let Some(first) = symbols.first() else { continue };
                let range = |axis: usize| {
                    let sizes = || symbols.iter().filter_map(|s| placed_size(s, size(&slot)).get(axis).copied());
                    [rounded(sizes().fold(f64::INFINITY, f64::min)), rounded(sizes().fold(0.0, f64::max))]
                };
                rows.push(json!({
                    "slot": slot.as_str(),
                    "placeholder": pack.manifest().id.as_str() == crate::packs::DEV_WORLD,
                    "name": crate::object::slot_label_of(pack, map.kind(), &slot),
                    "pack": pack.manifest().id.as_str(),
                    "variants": symbols.len(),
                    "fills_areas": fills(&slot),
                    "width": range(0),
                    "height": range(1),
                }));
                tiles.push((pack, first));
            }
            let shown: Vec<&str> = packs_of(map, packs, mode).into_iter().filter(|id| tx.loaded().offered(map.packs(), id).is_some()).collect();
            json!({ "slots": rows, "packs": shown })
        }
    };
    let mut outcome = Outcome::value(Value::Null);
    if p.picture.unwrap_or(true) && !tiles.is_empty() {
        if tiles.len() > MAX_TILES {
            outcome.notices.push(Message::new("The picture shows only the first {n} rows.").with("n", lit(MAX_TILES.to_string())));
            tiles.truncate(MAX_TILES);
        }
        let changes = &map.look().overrides;
        let palette = look.and_then(|l| fantasymapcraft_derive::look_palette(packs, l, changes));
        // A picture without a ground would show dark ink on whatever its viewer puts behind it.
        let role = [Role::Paper, Role::Ground].into_iter().find(|r| palette.as_deref().is_some_and(|p| p.paint(*r).is_some()));
        let paper = look.zip(role).map_or(Colour([u8::MAX; 4]), |(l, r)| fantasymapcraft_derive::ground_colour(packs, l, changes, r));
        let columns = tiles.len().min(COLUMNS);
        value["columns"] = json!(columns);
        outcome.image = Some(picture(&tiles, columns, (palette.as_deref(), paper), mode, tx)?);
    }
    outcome.value = value;
    Ok(outcome)
}

/// `tiles` in a grid of `columns`, each fitted to its tile, painted by the look's palette on its paper.
fn picture(
    tiles: &[(&Pack, &Symbol)],
    columns: usize,
    (palette, paper): (Option<&Palette>, Colour),
    mode: Mode,
    tx: &Tx<'_>,
) -> Result<fantasymapcraft_derive::Pixels, ToolError> {
    let e = |e: fantasymapcraft_derive::DeriveError| ToolError::from_explain(&e);
    let side = |n: usize| i64::try_from(n).unwrap_or(i64::MAX).saturating_mul(TILE);
    let rows = tiles.len().div_ceil(columns.max(1));
    let area = GridRect::new(GridPoint::new(0, 0), GridPoint::new(side(columns), side(rows)));
    let corners = [area.min(), GridPoint::new(area.max().x, area.min().y), area.max(), GridPoint::new(area.min().x, area.max().y)];
    let ground = MultiPolygon::from_loops(&[corners.to_vec()], &Limits::default(), &BooleanBudget::default()).map_err(|e| ToolError::from_explain(&e))?;
    let mut defs = Defs::default();
    let mut items = vec![Item::Path { geom: Arc::new(ground), style: PathStyle::Fill, paint: Paint::Solid(paper) }];
    for (i, (pack, symbol)) in tiles.iter().enumerate() {
        let own = pack.palettes().find(|p| p.mode == mode);
        let at = GridPoint::new(side(i % columns.max(1)), side(i / columns.max(1)));
        items.push(fitted(symbol, own, palette, mode, GridRect::new(at, GridPoint::new(at.x + TILE, at.y + TILE)), &mut defs).map_err(e)?);
    }
    let list = DisplayList::new(items, defs, ViewId(0), Lod::FULL).map_err(e)?;
    let most = u32::try_from(columns.max(rows)).unwrap_or(1).saturating_mul(TILE_PX);
    CpuBackend.preview(&list, area, most.min(fantasymapcraft_render::MAX_PREVIEW_SIDE), tx.cancel(), tx.progress()).map_err(|e| ToolError::from_explain(&e))
}

/// The box round what `symbol` draws: a Battle prop fills a small part of its own box, which is the same for a chair and
/// a bookshelf, and would be a speck in its tile.
pub(crate) fn drawn_box(symbol: &Symbol) -> GridRect {
    let boxes = symbol.parts().iter().filter_map(|part| match &part.geometry {
        fantasymapcraft_pack::Geometry::Fill(region) => region.bounds(),
        fantasymapcraft_pack::Geometry::Line(line) => GridRect::bounding(line.points().iter().copied()),
    });
    let Some(found) = boxes.reduce(GridRect::union) else { return GridRect::new(GridPoint::new(0, 0), symbol.size()) };
    // A line is drawn with a width: half of it lies outside its points.
    let lines = symbol.parts().iter().any(|p| matches!(p.geometry, fantasymapcraft_pack::Geometry::Line(_)));
    let half = if lines { fantasymapcraft_derive::build::symbol_line_width(symbol.size()).saturating_add(1) / 2 } else { 0 };
    let (min, max) = (found.min(), found.max());
    GridRect::new(
        GridPoint::new(min.x.saturating_sub(half), min.y.saturating_sub(half)),
        GridPoint::new(max.x.saturating_add(half), max.y.saturating_add(half)),
    )
}

/// `symbol` drawn in the middle of `tile` (a square), a tenth of its longer side (a line's width at least) clear round it, painted as a map of `mode` in a
/// look of `palette` paints it, its pack's own palette `own` for the roles that leaves out.
pub fn fitted(
    symbol: &Symbol,
    own: Option<&Palette>,
    palette: Option<&Palette>,
    mode: Mode,
    tile: GridRect,
    defs: &mut Defs,
) -> Result<Item, fantasymapcraft_derive::DeriveError> {
    let frame = drawn_box(symbol);
    let width = Quanta(fantasymapcraft_derive::build::symbol_line_width(symbol.size()));
    let (paints, _) = RolePaints::from_palettes(mode, palette, own, width, |_| None)?;
    // A role the look stipples is drawn as dots, as on the map.
    let dots = stipple::dot_colours(symbol, palette, own);
    let dotted = if dots.is_empty() { None } else { stipple::stippled(symbol, &dots.iter().map(|(r, _)| *r).collect()) };
    let (drawn, paints) = match dotted {
        Some(dotted) => (dotted, paints.with_colours(&dots)?),
        None => (symbol.clone(), paints),
    };
    let (w, h) = (frame.max().x - frame.min().x, frame.max().y - frame.min().y);
    let across = (tile.max().x - tile.min().x) as f64;
    let clear = (w.max(h) / 10).max(width.0);
    let scale = across / w.max(h).saturating_add(clear.saturating_mul(2)).max(1) as f64;
    let place = |lo: i64, hi: i64, from: i64, to: i64| (lo + hi) as f64 / 2.0 - scale * (from + to) as f64 / 2.0;
    let x = place(tile.min().x, tile.max().x, frame.min().x, frame.max().x);
    let y = place(tile.min().y, tile.max().y, frame.min().y, frame.max().y);
    let symbol = defs.add_symbol(Arc::new(drawn))?;
    Ok(Item::Instance { symbol, xform: Xform::new([scale, 0.0, 0.0, scale, x, y])?, paints: Arc::new(paints) })
}
