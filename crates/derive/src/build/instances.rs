//! Placed symbols (R5-SC3, r5-plan §3.5): each [`Payload::Instance`] becomes one
//! [`Item::Instance`] in its object's group, its symbol resolved in the loaded packs, a paint per
//! role, at its place, rotation, scale and mirror.
//!
//! **Resolution** (derived, never stored; [`resolve`]). The document names symbols by its own ids
//! (`doc::RefId`, `doc::PackRef`); they are turned back into `pack`'s ids here, and an id `pack`
//! refuses is a refused symbol. A `Pinned` choice resolves by its exact pack reference
//! (`pack::resolve_item`): that pack's symbol of that id, or the same drawing in a newer version whose
//! ledger records that it is the same; never another drawing. A `Slot` choice resolves in the look's own pack
//! first, as the look's theme names its symbols for slots, then in the packs the map names to fill
//! it ([`super::pack_order`], [`Resolver::of`], `Pack::fills`; R4 K2): the first pack with a symbol of the map's mode for that
//! slot, the variant picked among them (in id order) by the variant seed, by their weights. A
//! theme's `extends` chain is not read. A symbol not
//! found, for another kind of map, or refused draws the marked placeholder ([`Placeholder`],
//! [`PLACEHOLDER_SIDE`] quanta a side, anchored at its centre) and is reported
//! ([`super::Notice::Placeholder`]); never left out silently. A tombstoned instance (an emptied
//! slot of a fill area) draws nothing. A town wall's gate is drawn without the piece of road its drawing has ([`gateways`]).
//!
//! **Transform.** The symbol's box (quanta) is mirrored across the anchor's vertical line, scaled
//! by the instance's scale times the symbol's placed size (`default_size` over the box's width),
//! turned clockwise about the anchor (`y` down) and moved so the anchor is at the instance's point
//! ([`matrix`]): multiplications and additions only, the sine and cosine from `base::canon`, so the
//! same instance gives the same bits on every target. An instance whose matrix would pass the
//! list's [`MAX_INSTANCE_SCALE`] or [`MAX_INSTANCE_REACH`] is left out and reported
//! ([`super::Notice::SymbolsTooLarge`]), so one hostile symbol never fails the map.
//!
//! **Paints.** A part's role is painted from the look's palette (the loaded pack that holds the
//! look), else from the palette of the symbol's own pack for its mode (the first by id): the
//! stand-in for the symbols look until R4-K1. A role neither paints draws nothing (R4 E5); a
//! role painted with the `stipple` pattern is drawn as dots where the symbol allows it ([`stipple`]:
//! its shaded parts, made of dots once for all its instances, in the palette's ink or the object's own
//! colour); any other pattern (none is defined until FL1) in its role's print grey, reported
//! ([`super::Notice::PatternGrey`]) only where a part of the symbol paints that role (and no own
//! colour paints it instead). An object's own colours (its `StyleOverrides`, R4 K1; SC5)
//! win over both for their roles, as solid colours: only those roles' paints change, every other
//! role, the geometry and the line width stay as the look gives them; a role the map's mode does
//! not have is not one any part paints, so it changes nothing. A placeholder keeps its own colours.
//! [`symbol_roles`] says, for one instance, which roles its symbol paints and with what, so a
//! command or the editor offers exactly those. A symbol none of whose parts is painted is not
//! drawn at all and is reported ([`super::Notice::Uncoloured`]), never an invisible success. Lines
//! are drawn a thirty-second of the box's shorter side wide, in box quanta, so they scale with the
//! instance.
//!
//! **Order** ([`drawing_order`]). A layer's standing symbols (those drawn in an oblique view:
//! mountains, hills, trees, settlements) are drawn in painter's order, the one whose anchor (its
//! foot) is higher on the map first, then the one to its left, then as the layer lists them; so
//! where two overlap the nearer, lower one covers the farther, whatever fill placed them and
//! whenever. They take the places in the layer's list that standing symbols had, so every other
//! object, flat symbols (a battle map's rug under its table) and placeholders keep theirs. The order
//! is the layer's, not a region's: a tile draws what the whole map draws there. Only a symbol that
//! is drawn takes part ([`draws`]: not left out of the list, not tombstoned, not in a hidden
//! fill; a transform the list takes; a part painted, by the look's palette, its pack's or its own
//! colours: one check, `shown`, before any region), so a symbol left out, too large to draw or
//! unpainted orders the rest as deleting it would, and drawing and picking share the rule
//! ([`Drawing`]: picking passes the palette the list paints by, [`super::map_palette`]). The sort costs O(s log s) time for the s standing symbols and O(n + s) memory for a
//! layer of n objects, and nothing when they are already in order. Whether a symbol is painted
//! is read once per symbol and palette ([`Resolver`] keeps it, charging the symbol's points the
//! first time, as bounding its dots walks them all), then each placement adds only its own colours:
//! many placements of one detailed symbol do not walk it again in ordering, drawing or picking.
//!
//! **Shadows of trees** (D338). In a Battle map's Trees layer a symbol is drawn twice: what its parts in the role `shadow` cast, as its
//! consequence at the bottom of the layer, and over all of those the rest of it. The layer's shadows of one strength are one shape
//! (`build/layers.rs`), as light that is kept out once is not kept out twice; so a crown lies on its neighbours' shadows and not under them, and
//! ground between two trees is as dark as beneath one. Both draw the one symbol, each in the paints of its parts alone, and whoever looks for
//! what lies at a point finds the tree where it stands, never where its shadow falls.
//!
//! **Culling.** An instance is kept when its box, grown by half its line width (the most a line
//! reaches past its points), meets the region under its transform, as `render` culls it: a peak
//! on a tile's edge is drawn in both tiles.
//!
//! **Sharing.** One build defines each symbol once (`Defs`, so SVG has one `<symbol>` per symbol and
//! paints, E3.5), resolves each slot once, and shares one paint set per pack and line width. Past
//! [`MAX_PLACEHOLDERS`] different missing symbols, the rest share one placeholder
//! ([`Missing::Others`]).
//!
//! **Caching.** None here: the list builder resolves and transforms every instance on every build,
//! as it draws every other object (per-object caching inside the builder is not here yet, #159).
//! The display list's own cache key names the loaded packs ([`packs_digest`]), so a change of
//! packs re-resolves.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::blake3;
use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{ObjectId, Quanta, Seed};
use fantasymapcraft_doc::object::{ROTATION_STEPS, SCALE_ONE};
use fantasymapcraft_doc::{CoreKind, LookOverrides, Map, Payload, RefId, StyleOverrides, SymbolChoice, Xform as Placement};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_pack::{
    Colour, Geometry, ItemId, Look, Mode, Pack, PackError, PackId, PackKey, Paint as PackPaint, Palette, PartKind, Role as PaintRole, SlotId, Symbol,
    SymbolPart, View as SymbolView, resolve_item,
};

use super::foot::{self, Grid, Stretch, Strip, Strips};
use super::gateways;
use super::ground;
use super::joins;
use super::plumbing::{Cx, Layer, Notes, group, mode_of, steps};
use crate::list::{Defs, DisplayList, Item, Lod, MAX_INSTANCE_REACH, MAX_INSTANCE_SCALE, MAX_ITEMS, Opacity, Paint, SymbolRef, ViewId, Xform};
use crate::symbols::{Missing, Placeholder, RolePaints};
use crate::{DeriveError, Work, stipple};

/// A placeholder's box side, in quanta: two map units at scale 1.
pub const PLACEHOLDER_SIDE: i64 = 2048;
/// How many of the tests placing a symbol's dots takes are one step of work: each is a comparison or
/// two.
const TESTS_A_STEP: u64 = 16;
/// The most different missing symbols a list draws a placeholder of their own for.
pub const MAX_PLACEHOLDERS: usize = 1024;

/// What a choice resolves to: a symbol of the loaded pack at index `pack`, or why there is none. `redrawn`: a symbol named by
/// its exact drawing is shown by the one its pack declares in that one's place ([`super::Notice::Redrawn`]).
#[derive(Clone, Copy, Debug)]
pub enum Resolved<'p> {
    Art { pack: usize, symbol: &'p Symbol, redrawn: bool },
    Missing { missing: Missing },
}

/// Whether placed symbol `id` (its `payload`) of `map` is drawn when `leave` is left out of the
/// list: not left out itself, not tombstoned, and not in a fill that is hidden (and not itself
/// left out). What [`draw`] draws and [`drawing_order`] orders.
pub fn draws(map: &Map, leave: &super::LeaveOut, id: ObjectId, payload: &Payload) -> bool {
    let Payload::Instance { placement, area, .. } = payload else { return false };
    let hidden = area.is_some_and(|(fill, _)| !leave.contains(fill) && matches!(map.object(fill).map(|o| o.payload()), Some(Payload::FillArea(f)) if f.hidden));
    !leave.contains(id) && !placement.tombstone && !hidden
}

/// How a layer's placed symbols of `map` are drawn from `packs`, region aside: what is left out of the list, the
/// look's palette (with the map's own colour changes, [`super::map_palette`]) and the layer's
/// symbol scale. Drawing and ordering read the same, and picking passes what the canvas draws by.
#[derive(Clone, Copy, Debug)]
pub struct Drawing<'a> {
    pub map: &'a Map,
    pub packs: &'a [Arc<Pack>],
    pub leave: &'a super::LeaveOut,
    pub palette: Option<&'a Palette>,
    pub scale: f64,
}

/// What placed symbol `id` (its `payload`, its own colours `style`) shows, any region aside: the
/// one check [`draw`] and [`drawing_order`] share.
#[derive(Clone, Copy, Debug)]
enum Shown<'p> {
    /// Not drawn ([`draws`]): left out, tombstoned or in a hidden fill; or not a placed symbol.
    Not,
    /// Its transform is past what the list takes.
    TooLarge,
    /// None of its parts is painted, by the look's palette, its own pack's or its own colours.
    Uncoloured(Resolved<'p>, Frame, [f64; 6]),
    /// Drawn (where it meets the region).
    Drawn(Resolved<'p>, Frame, [f64; 6]),
}

fn shown<'p>(
    d: &Drawing<'p>,
    resolver: &mut Resolver,
    id: ObjectId,
    payload: &Payload,
    style: &StyleOverrides,
    work: &mut Work<'_>,
) -> Result<Shown<'p>, DeriveError> {
    let (map, packs) = (d.map, d.packs);
    let Payload::Instance { choice, xform, .. } = payload else { return Ok(Shown::Not) };
    if !draws(map, d.leave, id, payload) {
        return Ok(Shown::Not);
    }
    let mode = mode_of(map.kind());
    let (resolved, frame, m) = placed(resolver, packs, mode, choice, xform, d.scale, work)?;
    if !drawable(&m) {
        return Ok(Shown::TooLarge);
    }
    if let Resolved::Art { pack, symbol, .. } = &resolved
        && !resolver.painted(d, *pack, symbol, &own_colours(mode, style), work)?
    {
        return Ok(Shown::Uncoloured(resolved, frame, m));
    }
    Ok(Shown::Drawn(resolved, frame, m))
}

/// What the palettes show of one symbol, any object's own colours aside ([`Resolver::painted`]).
#[derive(Clone, Debug)]
struct Painted {
    /// Whether a part is painted by the look's palette or its pack's (a pattern as its print grey,
    /// or as dots).
    any: bool,
    /// The roles its parts paint, in order: an own colour for one of them paints a part.
    roles: Vec<PaintRole>,
}

impl Painted {
    /// What `palette` and `symbols`, its pack's, show of `symbol`.
    fn of(mode: Mode, palette: Option<&Palette>, symbols: Option<&Palette>, symbol: &Symbol) -> Result<Painted, DeriveError> {
        let (paints, _) = RolePaints::from_palettes(mode, palette, symbols, Quanta(1), |_| None)?;
        let dots = stipple::dot_colours(symbol, palette, symbols);
        let any = symbol.parts().iter().any(|p| paints.paint(p.role).is_some() || dots.iter().any(|(r, _)| *r == p.role));
        let roles: BTreeSet<PaintRole> = symbol.parts().iter().map(|p| p.role).collect();
        Ok(Painted { any, roles: roles.into_iter().collect() })
    }
}

/// The points of `symbol`'s parts: what copying it, or bounding its dots, walks.
fn points(symbol: &Symbol) -> u64 {
    parts_points(symbol.parts())
}

fn parts_points(parts: &[SymbolPart]) -> u64 {
    let points = parts.iter().map(|p| match &p.geometry {
        Geometry::Fill(region) => steps(region.rings().map(|r| r.points().len()).sum()),
        Geometry::Line(line) => steps(line.points().len()),
    });
    points.fold(0, u64::saturating_add)
}

/// The order `objects`, one layer's, are drawn in on `map` as `d` draws them (see the
/// [module](self) docs): its standing symbols that are drawn (`shown`, the check [`draw`] makes
/// before any region: [`draws`], a transform the list takes, a part painted) in painter's order,
/// in the places they have in `objects`, the rest where they are. The whole layer's order,
/// whatever region is drawn. Borrowed when that is the order they are in. Charges a step per
/// object, and what resolving a slot the first time costs.
pub fn drawing_order<'o>(d: &Drawing<'_>, resolver: &mut Resolver, objects: &'o [ObjectId], work: &mut Work<'_>) -> Result<Cow<'o, [ObjectId]>, DeriveError> {
    let standing = standing(d, resolver, objects, work)?;
    if standing.is_sorted_by_key(|&(_, at)| at) {
        return Ok(Cow::Borrowed(objects));
    }
    let mut sorted = standing.clone();
    // Stable: two at one point keep the layer's order.
    sorted.sort_by_key(|&(_, at)| at);
    let mut order = objects.to_vec();
    for (&(to, _), &(from, _)) in standing.iter().zip(&sorted) {
        if let (Some(slot), Some(&id)) = (order.get_mut(to), objects.get(from)) {
            *slot = id;
        }
    }
    Ok(Cow::Owned(order))
}

/// Where a standing symbol's foot is: how far down the map, then how far across it.
pub type StandsAt = (i64, i64);

/// The standing symbols among `objects` that are drawn, those [`drawing_order`] puts in painter's order: each its place there and its
/// foot, down the map first. Charges as that does.
pub fn standing(d: &Drawing<'_>, resolver: &mut Resolver, objects: &[ObjectId], work: &mut Work<'_>) -> Result<Vec<(usize, StandsAt)>, DeriveError> {
    let map = d.map;
    let mut standing: Vec<(usize, StandsAt)> = Vec::new();
    work.spend(steps(objects.len()))?;
    for (i, &id) in objects.iter().enumerate() {
        let Some(object) = map.object(id) else { continue };
        let Payload::Instance { xform, .. } = object.payload() else { continue };
        if let Shown::Drawn(Resolved::Art { symbol, .. }, ..) = shown(d, resolver, id, object.payload(), &object.content().style, work)?
            && symbol.info().view == SymbolView::Oblique
        {
            standing.push((i, (xform.y, xform.x)));
        }
    }
    Ok(standing)
}

/// A slot's symbols in the first loaded pack that has it, with their weights (each at least 1).
#[derive(Clone, Debug)]
enum SlotFound {
    In { pack: usize, variants: Vec<(ItemId, u64)>, total: u64 },
    Missing(Missing),
}

/// Resolves choices in the loaded packs for one build, each slot scanned once, and says whether a
/// symbol is painted, each symbol's parts read once.
#[derive(Debug, Default)]
pub struct Resolver {
    /// The pack asked first for a slot: the look's, with the look's theme.
    first: Option<(usize, Option<ItemId>)>,
    /// The packs asked for a slot, in turn ([`super::pack_order`]); every one when not given.
    order: Option<Vec<usize>>,
    /// The pack that ends the asking, for it is not here.
    gap: Option<super::looks::Gap>,
    slots: BTreeMap<RefId, SlotFound>,
    /// The palette `painted` was read under (`None` before the first), and what it shows of each
    /// symbol, by pack and id; read again only when the palette changes.
    painted_by: Option<Option<Palette>>,
    painted: BTreeMap<usize, BTreeMap<ItemId, Painted>>,
}

impl Resolver {
    /// Resolves as `map` drawn in `look` does: a slot in the pack that holds `look` first. With no look, as the packs `map`
    /// is filled from have it.
    pub fn of<'l>(map: Option<&fantasymapcraft_doc::Map>, packs: &[Arc<Pack>], look: impl Into<Option<&'l Look>>) -> Resolver {
        let look = look.into();
        let first = look.and_then(|l| super::looks::look_pack(map, packs, l).map(|i| (i, l.theme.clone())));
        let asked = super::looks::asked(map, packs, look, fantasymapcraft_doc::LookGroup::Symbols);
        Resolver { first, order: Some(asked.order), gap: asked.gap, ..Resolver::default() }
    }

    /// Whether any part of `symbol` (of pack `pack`) is painted as `d` draws it, under the look's palette:
    /// by it, by its own pack's for the roles it leaves out (a pattern as its print grey, or as
    /// dots), or by the object's own colours `own`. The palettes are read, and the symbol's parts
    /// walked, once per symbol: then each placement costs a look-up and its own colours. The walk
    /// (the dots' bounds go over every point) is charged by the symbol's points before it is made.
    fn painted(&mut self, d: &Drawing<'_>, pack: usize, symbol: &Symbol, own: &[(PaintRole, Colour)], work: &mut Work<'_>) -> Result<bool, DeriveError> {
        let (palette, mode) = (d.palette, mode_of(d.map.kind()));
        if self.painted_by.as_ref().map(Option::as_ref) != Some(palette) {
            self.painted.clear();
            self.painted_by = Some(palette.cloned());
        }
        let by_id = self.painted.entry(pack).or_default();
        let found = match by_id.get(symbol.id()) {
            Some(found) => found,
            None => {
                work.spend(points(symbol))?;
                let made = Painted::of(mode, palette, pack_palette(d.packs, pack, mode), symbol)?;
                by_id.entry(symbol.id().clone()).or_insert(made)
            }
        };
        Ok(found.any || own.iter().any(|(r, _)| found.roles.binary_search(r).is_ok()))
    }

    /// Whether a placement at `scale` stays inside the same limits used when drawing it.
    pub fn fits(
        &mut self,
        packs: &[Arc<Pack>],
        mode: Mode,
        choice: &SymbolChoice,
        placement: &Placement,
        scale: f64,
        work: &mut Work<'_>,
    ) -> Result<bool, DeriveError> {
        let resolved = self.resolve(packs, mode, choice, work)?;
        Ok(drawable(&matrix(placement, Frame::of(&resolved), scale)))
    }

    /// The pack a map of `mode` draws `slot` from (its index in `packs`) and the symbols a seed picks among, in id order;
    /// `None` when no loaded pack has any. Charges as [`Resolver::resolve`] does.
    pub fn variants(&mut self, packs: &[Arc<Pack>], mode: Mode, slot: &RefId, work: &mut Work<'_>) -> Result<Option<(usize, Vec<ItemId>)>, DeriveError> {
        self.resolve(packs, mode, &SymbolChoice::Slot { slot: slot.clone(), variant_seed: Seed(0) }, work)?;
        Ok(match self.slots.get(slot) {
            Some(SlotFound::In { pack, variants, .. }) => Some((*pack, variants.iter().map(|(id, _)| id.clone()).collect())),
            _ => None,
        })
    }

    /// What `choice` shows in a map of `mode` (see the [module](self) docs). Charges a step per
    /// symbol of each pack a slot's first resolution scans, and per pack a pinned one compares.
    pub fn resolve<'p>(&mut self, packs: &'p [Arc<Pack>], mode: Mode, choice: &SymbolChoice, work: &mut Work<'_>) -> Result<Resolved<'p>, DeriveError> {
        match choice {
            SymbolChoice::Slot { slot, variant_seed } => {
                if !self.slots.contains_key(slot) {
                    let found = match find_slot(packs, self.first.as_ref(), self.order.as_deref(), mode, slot, work)? {
                        SlotFound::Missing(Missing::NotFound) if self.gap.is_some() => SlotFound::Missing(Missing::NoPack),
                        found => found,
                    };
                    self.slots.insert(slot.clone(), found);
                }
                match self.slots.get(slot) {
                    Some(SlotFound::In { pack, variants, total }) => {
                        let symbol = packs.get(*pack).and_then(|p| p.symbol(pick(variants, *total, *variant_seed)?));
                        Ok(symbol.map_or(Resolved::Missing { missing: Missing::NotFound }, |symbol| Resolved::Art { pack: *pack, symbol, redrawn: false }))
                    }
                    Some(SlotFound::Missing(missing)) => Ok(Resolved::Missing { missing: *missing }),
                    None => Ok(Resolved::Missing { missing: Missing::NotFound }),
                }
            }
            SymbolChoice::Pinned { pack, symbol } => {
                work.spend(steps(packs.len()))?;
                let (Ok(id), Ok(item)) = (PackId::new(pack.id.as_str()), ItemId::new(symbol.as_str())) else {
                    return Ok(Resolved::Missing { missing: Missing::Refused });
                };
                let key = PackKey { id, version: pack.version, content_hash: pack.content_hash };
                let found = match resolve_item(&key, &item, packs.iter().map(|p| &**p)) {
                    Ok(found) => found,
                    Err(PackError::ItemConflict { .. }) => return Ok(Resolved::Missing { missing: Missing::Conflict }),
                    Err(PackError::ItemMissing { .. }) => {
                        let here = super::looks::stood_for(packs, pack);
                        return Ok(Resolved::Missing { missing: if here { Missing::OtherVersion } else { Missing::NoPack } });
                    }
                    Err(_) => return Ok(Resolved::Missing { missing: Missing::NotFound }),
                };
                let Some(index) = packs.iter().position(|p| std::ptr::eq(&**p, found.pack)) else {
                    return Ok(Resolved::Missing { missing: Missing::NotFound });
                };
                Ok(if found.symbol.mode() == mode {
                    Resolved::Art { pack: index, symbol: found.symbol, redrawn: found.redrawn }
                } else {
                    Resolved::Missing { missing: Missing::OtherMode }
                })
            }
        }
    }
}

/// The first pack with symbols of `mode` for `slot`, pack `first` asked by its theme, the packs in `order` (every one, when
/// it is not given), and those symbols in id order.
fn find_slot(
    packs: &[Arc<Pack>],
    first: Option<&(usize, Option<ItemId>)>,
    order: Option<&[usize]>,
    mode: Mode,
    slot: &RefId,
    work: &mut Work<'_>,
) -> Result<SlotFound, DeriveError> {
    let Ok(id) = SlotId::new(slot.as_str()) else { return Ok(SlotFound::Missing(Missing::Refused)) };
    let every: Vec<usize> = if order.is_some() { Vec::new() } else { (0..packs.len()).collect() };
    for &index in order.unwrap_or(&every) {
        let Some(pack) = packs.get(index) else { continue };
        let theme = first.filter(|(f, _)| *f == index).and_then(|(_, theme)| theme.as_ref()).and_then(|t| pack.theme(t));
        work.spend(steps(pack.symbols().count()))?;
        let variants: Vec<(ItemId, u64)> = pack.fills(&id, mode, theme).into_iter().map(|s| (s.id().clone(), u64::from(s.info().weight.max(1)))).collect();
        if !variants.is_empty() {
            let total = variants.iter().map(|(_, w)| *w).fold(0u64, u64::saturating_add);
            return Ok(SlotFound::In { pack: index, variants, total });
        }
    }
    Ok(SlotFound::Missing(Missing::NotFound))
}

/// The one of `variants` (in id order, each with its weight) that `seed` picks, as a slot's drawing is picked.
pub fn variant_of(variants: &[(ItemId, u64)], seed: Seed) -> Option<&ItemId> {
    pick(variants, variants.iter().fold(0u64, |total, (_, w)| total.saturating_add(*w)), seed)
}

/// The variant `seed` picks among `variants` (in id order), each as likely as its weight.
fn pick(variants: &[(ItemId, u64)], total: u64, seed: Seed) -> Option<&ItemId> {
    let mut h = blake3::Hasher::new_derive_key(b"fantasymapcraft derive symbol variant v1");
    h.update(&seed.0.to_le_bytes());
    let digest = h.finalize();
    let mut word = [0u8; 8];
    word.copy_from_slice(digest.get(..8)?);
    let mut at = u64::from_le_bytes(word) % total.max(1);
    for (id, weight) in variants {
        if at < *weight {
            return Some(id);
        }
        at -= weight;
    }
    variants.last().map(|(id, _)| id)
}

/// What `choice` asked for, as the user would recognise it: the slot, or the symbol with its
/// pack and version.
fn reference(choice: &SymbolChoice) -> String {
    match choice {
        SymbolChoice::Slot { slot, .. } => slot.as_str().to_owned(),
        SymbolChoice::Pinned { pack, symbol } => format!("{} from package {} version {}", symbol.as_str(), pack.id.as_str(), pack.version),
    }
}

/// The box a symbol is drawn from: its far corner, its anchor and its placed width (quanta).
#[derive(Clone, Copy, Debug)]
struct Frame {
    size: GridPoint,
    anchor: GridPoint,
    placed: i64,
}

impl Frame {
    fn of(resolved: &Resolved<'_>) -> Frame {
        match resolved {
            Resolved::Art { symbol, .. } => Frame { size: symbol.size(), anchor: symbol.anchor(), placed: symbol.info().default_size },
            Resolved::Missing { .. } => {
                let half = PLACEHOLDER_SIDE / 2;
                Frame { size: GridPoint::new(PLACEHOLDER_SIDE, PLACEHOLDER_SIDE), anchor: GridPoint::new(half, half), placed: PLACEHOLDER_SIDE }
            }
        }
    }
}

/// The affine map `[a, b, c, d, e, f]` from a symbol's box to the map for `placement` (see the
/// [module](self) docs): mirrored, scaled, turned about the anchor, the anchor moved to the
/// placement's point.
fn matrix(placement: &Placement, frame: Frame, scale: f64) -> [f64; 6] {
    let k = (scale * f64::from(placement.scale) * frame.placed as f64) / (f64::from(SCALE_ONE) * frame.size.x.max(1) as f64);
    let (sin, cos) = canon_sin_cos(f64::from(placement.rotation) / f64::from(ROTATION_STEPS));
    let mirror = if placement.flip { -1.0 } else { 1.0 };
    let (a, b, c, d) = (k * cos * mirror, k * sin * mirror, -(k * sin), k * cos);
    let (ax, ay) = (frame.anchor.x as f64, frame.anchor.y as f64);
    [a, b, c, d, placement.x as f64 - (a * ax + c * ay), placement.y as f64 - (b * ax + d * ay)]
}

/// Whether the list takes `m` (its scale and reach checks).
fn drawable(m: &[f64; 6]) -> bool {
    let [a, b, c, d, e, f] = *m;
    [a, b, c, d].iter().all(|v| v.abs() <= MAX_INSTANCE_SCALE) && [e, f].iter().all(|v| v.abs() <= MAX_INSTANCE_REACH)
}

/// What a placement shows and where: its symbol resolved, the box it is drawn from and the matrix
/// from that box to the map in a layer of symbol scale `scale`. [`draw`] and [`instance_list`] both
/// go through it, so a placement and its ghost cannot differ.
fn placed<'p>(
    resolver: &mut Resolver,
    packs: &'p [Arc<Pack>],
    mode: Mode,
    choice: &SymbolChoice,
    placement: &Placement,
    scale: f64,
    work: &mut Work<'_>,
) -> Result<(Resolved<'p>, Frame, [f64; 6]), DeriveError> {
    let resolved = resolver.resolve(packs, mode, choice, work)?;
    let frame = Frame::of(&resolved);
    let m = matrix(placement, frame, scale);
    Ok((resolved, frame, m))
}

/// The palette symbols of `map`, or of no map, are painted from in `look`.
fn palette_of<'p>(map: Option<&Map>, packs: &'p [Arc<Pack>], look: &Look) -> Option<Cow<'p, Palette>> {
    match map {
        Some(map) => super::looks::map_palette(map, packs, look),
        None => super::looks::look_palette(packs, look, &LookOverrides::default()),
    }
}

/// One placed symbol drawn on its own list, as a layer of symbol scale `scale` (the map's effective
/// scale for that layer) draws it in `map` (or in one that names no packs): the same resolution, matrix and paints,
/// with the map's own changes to the look's colours, without the object's (R5 V5: the ghost under the pointer before placing). With it,
/// the map rectangle it covers, grown by half its line width as `render` culls it. `None` when it
/// would not be drawn: too large for the list, or none of its parts painted in `look`.
pub fn instance_list(
    packs: &[Arc<Pack>],
    look: &Look,
    map: Option<&Map>,
    choice: &SymbolChoice,
    placement: &Placement,
    scale: f64,
    work: &mut Work<'_>,
) -> Result<Option<(DisplayList, GridRect)>, DeriveError> {
    instances_list(packs, look, map, &[(choice.clone(), *placement)], scale, work)
}

/// [`instance_list`] of a symbol in the colours `style` gives it over the look's, as its object has them: what the map's own list
/// paints of it, but for the ground it stands on, whose colour it takes there.
pub fn styled_instance_list(
    packs: &[Arc<Pack>],
    look: &Look,
    map: Option<&Map>,
    (choice, placement, style): (&SymbolChoice, &Placement, &StyleOverrides),
    scale: f64,
    work: &mut Work<'_>,
) -> Result<Option<(DisplayList, GridRect)>, DeriveError> {
    placed_list(packs, look, map, (&[(choice.clone(), *placement)], &own_colours(look.mode, style)), scale, work)
}

/// Placed symbols drawn together on one list, each as [`instance_list`] draws it alone (one
/// definition per symbol, shared paints): the ghosts of what a spray would place (R5 V5b). With
/// it, the map rectangle they cover. A symbol that would not be drawn is left out; `None` when
/// none would be. More symbols than a list holds ([`MAX_ITEMS`]) are refused, and each is charged
/// to `work` before anything is allocated for it (so a budget or a cancel stops a long list).
pub fn instances_list(
    packs: &[Arc<Pack>],
    look: &Look,
    map: Option<&Map>,
    placed_symbols: &[(SymbolChoice, Placement)],
    scale: f64,
    work: &mut Work<'_>,
) -> Result<Option<(DisplayList, GridRect)>, DeriveError> {
    placed_list(packs, look, map, (placed_symbols, &[]), scale, work)
}

/// A symbol and where it stands.
type Placed = (SymbolChoice, Placement);

/// [`instances_list`], each in the colours `own` over the look's.
fn placed_list(
    packs: &[Arc<Pack>],
    look: &Look,
    map: Option<&Map>,
    (placed_symbols, own): (&[Placed], &[(PaintRole, Colour)]),
    scale: f64,
    work: &mut Work<'_>,
) -> Result<Option<(DisplayList, GridRect)>, DeriveError> {
    if steps(placed_symbols.len()) > MAX_ITEMS {
        return Err(DeriveError::TooMany { field: "display list items", max: MAX_ITEMS });
    }
    work.spend(steps(placed_symbols.len()))?;
    let mode = look.mode;
    let palette = palette_of(map, packs, look);
    let mut state = State::of(map, packs, look, None);
    let mut defs = Defs::default();
    let mut items = Vec::with_capacity(placed_symbols.len());
    let mut covers: Option<GridRect> = None;
    for (choice, placement) in placed_symbols {
        work.check()?;
        let (resolved, frame, m) = placed(&mut state.resolver, packs, mode, choice, placement, scale, work)?;
        if !drawable(&m) {
            continue;
        }
        let dots = state.over(packs, mode, palette.as_deref(), &resolved, own.to_vec(), work)?;
        let paints = state.paints(packs, mode, palette.as_deref(), &resolved, &dots)?;
        if let Resolved::Art { symbol, .. } = &resolved
            && !symbol.parts().iter().any(|p| paints.paint(p.role).is_some())
        {
            continue;
        }
        let these = bounds(&m, frame.size, paints.line_width().0 as f64 / 2.0);
        covers = Some(covers.map_or(these, |c| c.union(these)));
        let symbol = state.symbol(&mut defs, &resolved, choice, work)?;
        items.push(Item::Instance { symbol, xform: Xform::new(m)?, paints });
    }
    let Some(covers) = covers else { return Ok(None) };
    let list = DisplayList::new(items, defs, ViewId(0), Lod::FULL)?;
    Ok(Some((list, covers)))
}

/// A box as it is turned on the map, by its corners in map quanta.
pub type BoxCorners = [(f64, f64); 4];

/// The box each of `placed_symbols` is drawn in, by its corners in map quanta, as a layer of the scale beside it draws it in `map`: what
/// [`instance_list`] draws, without the drawing. `None` for one too large or too far off for a list. Each is charged to `work`.
pub fn instance_boxes<'s>(
    packs: &[Arc<Pack>],
    look: &Look,
    map: Option<&Map>,
    placed_symbols: impl IntoIterator<Item = (&'s SymbolChoice, &'s Placement, f64)>,
    work: &mut Work<'_>,
) -> Result<Vec<Option<BoxCorners>>, DeriveError> {
    let mut resolver = Resolver::of(map, packs, look);
    let mut boxes = Vec::new();
    for (choice, placement, scale) in placed_symbols {
        work.spend(1)?;
        let (_, frame, m) = placed(&mut resolver, packs, look.mode, choice, placement, scale, work)?;
        boxes.push(drawable(&m).then(|| corners(&m, frame.size, 0.0)));
    }
    Ok(boxes)
}

/// The placed symbols of `map`, drawn in `look`, that are shown by the drawings that took the place of theirs, over the whole map:
/// how many, and their slots ([`super::Notice::Redrawn`] is what one list has of them). Those in hidden layers, or drawn past what
/// a list takes, are not among them. A step for each object, and for each drawing named what resolving it charges.
pub fn redrawn(packs: &[Arc<Pack>], look: &Look, map: &Map, work: &mut Work<'_>) -> Result<(u64, BTreeSet<SlotId>), DeriveError> {
    let mut resolver = Resolver::of(Some(map), packs, look);
    let mut known: BTreeMap<(RefId, u32, [u8; 32], RefId), Option<SlotId>> = BTreeMap::new();
    let (mut count, mut slots) = (0u64, BTreeSet::new());
    for core in map.layers().iter().filter(|c| c.visible) {
        let mut hidden = BTreeSet::new();
        for node in &core.nodes {
            // As the list's own walk has it: parents come before their children.
            if !node.visible || node.opacity == 0 || node.parent.is_some_and(|p| hidden.contains(&p)) {
                hidden.insert(node.id);
                continue;
            }
            for &id in node.objects() {
                work.spend(1)?;
                let Some(object) = map.object(id) else { continue };
                let Payload::Instance { choice: choice @ SymbolChoice::Pinned { pack, symbol }, xform, .. } = object.payload() else { continue };
                if !draws(map, &super::LeaveOut::NOTHING, id, object.payload()) {
                    continue;
                }
                let key = (pack.id.clone(), pack.version, pack.content_hash, symbol.clone());
                let slot = match known.get(&key) {
                    Some(slot) => slot,
                    None => {
                        let slot = match resolver.resolve(packs, look.mode, choice, work)? {
                            Resolved::Art { pack, symbol, redrawn: true } => Some(packs.get(pack).map_or(symbol.slot(), |p| p.map_slot(symbol)).clone()),
                            _ => None,
                        };
                        known.entry(key).or_insert(slot)
                    }
                };
                if let Some(slot) = slot
                    && resolver.fits(packs, look.mode, choice, xform, map.effective_scale(node.id, false), work)?
                {
                    count = count.saturating_add(1);
                    if !slots.contains(slot) {
                        slots.insert(slot.clone());
                    }
                }
            }
        }
    }
    Ok((count, slots))
}

/// The corners of the box under `m`, grown by `grow` box quanta on every side before the
/// transform, in map quanta (not rounded).
pub(super) fn corners(m: &[f64; 6], size: GridPoint, grow: f64) -> [(f64, f64); 4] {
    let [a, b, c, d, e, f] = *m;
    let (x0, y0, x1, y1) = (-grow, -grow, size.x as f64 + grow, size.y as f64 + grow);
    [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| (a * x + c * y + e, b * x + d * y + f))
}

/// The map rectangle the box covers under `m`, grown by `grow` box quanta on every side before
/// the transform (as `render`'s cull grows it by half the line width) and to whole quanta after.
pub(super) fn bounds(m: &[f64; 6], size: GridPoint, grow: f64) -> GridRect {
    let corners = corners(m, size, grow);
    let lo = |i: fn(&(f64, f64)) -> f64| corners.iter().map(i).fold(f64::INFINITY, f64::min).floor() as i64;
    let hi = |i: fn(&(f64, f64)) -> f64| corners.iter().map(i).fold(f64::NEG_INFINITY, f64::max).ceil() as i64;
    GridRect::new(GridPoint::new(lo(|p| p.0), lo(|p| p.1)), GridPoint::new(hi(|p| p.0), hi(|p| p.1)))
}

/// How wide the lines of an art symbol whose box is `size` are drawn, in its box's quanta: what `render` strokes its line
/// parts with (half of it either side of the line), and what a footprint read from them must reach past them.
pub fn line_width(size: GridPoint) -> i64 {
    (size.x.min(size.y) / 32).max(1)
}

/// How wide a resolved symbol's lines are drawn, in its box's quanta: an art symbol's
/// [`line_width`], a placeholder's 1. The one width the paints carry and the cull box grows by,
/// so the two cannot drift apart.
fn resolved_line_width(resolved: &Resolved<'_>) -> i64 {
    match resolved {
        Resolved::Art { symbol, .. } => line_width(symbol.size()),
        Resolved::Missing { .. } => 1,
    }
}

/// A digest of the loaded packs in their order: each one's id, version and content hash. What
/// resolution reads of them, for cache keys.
pub(super) fn packs_digest(packs: &[Arc<Pack>], work: &mut Work<'_>) -> Result<[u8; 32], DeriveError> {
    let mut h = blake3::Hasher::new_derive_key(b"fantasymapcraft derive loaded packs v1");
    h.update(&steps(packs.len()).to_le_bytes());
    for pack in packs {
        work.spend(1)?;
        let m = pack.manifest();
        h.update(&steps(m.id.as_str().len()).to_le_bytes()).update(m.id.as_str().as_bytes()).update(&m.version.to_le_bytes()).update(&pack.as_loaded());
    }
    Ok(h.finalize())
}

/// A shared paint set's key: the symbol's pack (`None`: placeholders), its line width and the
/// object's own colours, by role.
type PaintsKey = (Option<usize>, i64, Vec<(PaintRole, [u8; 4])>);

/// The paints of what stands of a tree, those of its shadow, and how strong that is.
type Apart = (Arc<RolePaints>, Arc<RolePaints>, Opacity);

/// A symbol with the roles its look stipples made of dots, and the dots' colour by role.
type Dotted = (Option<Arc<Symbol>>, Vec<(PaintRole, Colour)>);

/// A symbol whose ground melts, by its pack's place and id: the roles that do, for its stretches.
type SplitOf = (usize, ItemId, Vec<PaintRole>);

/// What one build has defined and found of placed symbols: the shared definitions and paints, and
/// what it reports.
#[derive(Debug, Default)]
pub(super) struct State {
    pub(super) resolver: Resolver,
    /// Each pack symbol defined, by pack and id.
    art: BTreeMap<(usize, ItemId), SymbolRef>,
    /// Each symbol with a role the look stipples, as dots, and the dots' colours; no symbol and no
    /// colours where it cannot be ([`stipple`]).
    dotted: BTreeMap<(usize, ItemId), Dotted>,
    /// Where the host keeps such symbols between builds.
    kept: Option<Arc<super::kept::Sheets>>,
    /// Each placeholder defined, by what it stands for.
    placeholders: BTreeMap<(String, Missing), SymbolRef>,
    /// The paints of each pack's symbols (`None`: placeholders), by line width and the object's
    /// own colours (none for most), with the palette roles drawn in their print grey for want of
    /// a pattern, before any own colours are laid over them.
    paints: BTreeMap<PaintsKey, (Arc<RolePaints>, BTreeSet<PaintRole>)>,
    /// The packs (their indexes) asked for a symbol drawn by its slot: the one that gave it, and those before it.
    pub(super) slot_packs: BTreeSet<usize>,
    /// The packs (their indexes) that gave a symbol the map names by its drawing from another version of them, and that version.
    pub(super) pinned_packs: BTreeSet<(usize, super::Content)>,
    /// Each symbol whose ground melts in stretches, those drawn whole defined: `None` where it cannot be.
    split: BTreeMap<SplitOf, Option<Arc<Vec<Stretch<SymbolRef>>>>>,
    /// Each symbol drawn as a wall's gate, defined without its road; `None` where it has none.
    gates: BTreeMap<(usize, ItemId), Option<SymbolRef>>,
    /// The strips grounds are painted in, defined.
    strips: BTreeMap<Strip, Option<SymbolRef>>,
    /// Paints without their shadow, and the shadow's alone at full strength with that it has, for the symbols of the Trees layer.
    apart: BTreeMap<PaintsKey, Option<Apart>>,
    /// The paints of the strips, by their colour, and of nothing at all.
    strip_paints: BTreeMap<Option<[u8; 4]>, Arc<RolePaints>>,
    /// Roles drawn in their print grey for want of a pattern.
    pub(super) greyed: BTreeSet<PaintRole>,
    /// Per layer: instances too large to draw.
    pub(super) too_large: BTreeMap<CoreKind, u64>,
    /// Per pack id: instances of its symbols with no part painted in this look.
    pub(super) uncoloured: BTreeMap<String, u64>,
    /// Instances shown by the drawing their pack declares in the place of the one the map names, and the slots of those.
    pub(super) redrawn: (u64, BTreeSet<SlotId>),
}

impl State {
    /// For a list of `map` (or of symbols on none) in `look` ([`Resolver::of`]). Its
    /// stippled symbols are kept in `kept`, if the host gives one.
    pub(super) fn of(map: Option<&Map>, packs: &[Arc<Pack>], look: &Look, kept: Option<Arc<super::kept::Sheets>>) -> State {
        State { resolver: Resolver::of(map, packs, look), kept, ..State::default() }
    }

    /// The reports of the symbols drawn, without what is kept between them.
    pub(super) fn reports(&self) -> State {
        State {
            slot_packs: self.slot_packs.clone(),
            pinned_packs: self.pinned_packs.clone(),
            greyed: self.greyed.clone(),
            too_large: self.too_large.clone(),
            uncoloured: self.uncoloured.clone(),
            redrawn: self.redrawn.clone(),
            ..State::default()
        }
    }

    /// Back to the reports `before`, and forgets the symbols `defs` no longer defines ([`super::plumbing::Notes::back_to`]).
    pub(super) fn back_to(&mut self, before: State, defs: &Defs) {
        (self.slot_packs, self.greyed, self.too_large) = (before.slot_packs, before.greyed, before.too_large);
        (self.uncoloured, self.redrawn, self.pinned_packs) = (before.uncoloured, before.redrawn, before.pinned_packs);
        let defined = |r: &SymbolRef| defs.symbol(*r).is_some();
        self.art.retain(|_, r| defined(r));
        self.placeholders.retain(|_, r| defined(r));
        self.strips.retain(|_, r| r.as_ref().is_none_or(defined));
        self.gates.retain(|_, r| r.as_ref().is_none_or(defined));
        self.split.retain(|_, s| s.iter().flat_map(|s| s.iter()).all(|s| if let Stretch::Whole(r) = s { defined(r) } else { true }));
    }

    /// The colours laid over the look's paints for an instance of `resolved`: `own`, its object's,
    /// and for the other roles its look stipples the dots'. Makes the symbol's dots the first time,
    /// for [`State::symbol`] to define instead of the pack's drawing.
    fn over(
        &mut self,
        packs: &[Arc<Pack>],
        mode: Mode,
        look: Option<&Palette>,
        resolved: &Resolved<'_>,
        mut own: Vec<(PaintRole, Colour)>,
        work: &mut Work<'_>,
    ) -> Result<Vec<(PaintRole, Colour)>, DeriveError> {
        let Resolved::Art { pack, symbol, .. } = resolved else { return Ok(own) };
        let symbols = pack_palette(packs, *pack, mode);
        if !look.into_iter().chain(symbols).any(|p| p.roles.values().any(|paint| matches!(paint, PackPaint::Pattern(_)))) {
            return Ok(own);
        }
        let key = (*pack, symbol.id().clone());
        if !self.dotted.contains_key(&key) {
            let colours = stipple::dot_colours(symbol, look, symbols);
            let roles: BTreeSet<PaintRole> = colours.iter().map(|&(r, _)| r).collect();
            work.spend(stipple::tests(symbol, &roles).unwrap_or(0) / TESTS_A_STEP)?;
            let make = || if roles.is_empty() { None } else { stipple::stippled(symbol, &roles).map(Arc::new) };
            let made = match self.kept.as_ref().zip(packs.get(*pack)) {
                Some((kept, pack)) if !roles.is_empty() => kept.dotted((pack.content_hash(), symbol.id().clone(), roles.clone()), make),
                _ => make(),
            };
            let colours = if made.is_some() { colours } else { Vec::new() };
            self.dotted.insert(key.clone(), (made, colours));
        }
        let dots = self.dotted.get(&key).map_or(&[][..], |(_, colours)| colours);
        for dot in dots {
            if !own.iter().any(|(r, _)| *r == dot.0) {
                own.push(*dot);
            }
        }
        own.sort_by_key(|&(r, _)| r);
        Ok(own)
    }

    fn symbol(&mut self, defs: &mut Defs, resolved: &Resolved<'_>, choice: &SymbolChoice, work: &mut Work<'_>) -> Result<SymbolRef, DeriveError> {
        match resolved {
            Resolved::Art { pack, symbol, .. } => {
                let key = (*pack, symbol.id().clone());
                if let Some(r) = self.art.get(&key) {
                    return Ok(*r);
                }
                if let Some((Some(dotted), _)) = self.dotted.get(&key) {
                    let r = defs.add_symbol(Arc::clone(dotted))?;
                    self.art.insert(key, r);
                    return Ok(r);
                }
                // Charged before the copy: its points.
                work.spend(points(symbol))?;
                let r = defs.add_symbol(Arc::new((*symbol).clone()))?;
                self.art.insert(key, r);
                Ok(r)
            }
            Resolved::Missing { missing } => {
                let mut key = (reference(choice), *missing);
                if let (SymbolChoice::Slot { .. }, Missing::NoPack, Some(gap)) = (choice, missing, &self.resolver.gap) {
                    let pack = gap.listed.as_ref().map_or_else(|| gap.id.as_str().to_owned(), |r| format!("{} version {}", r.id.as_str(), r.version));
                    key.0 = format!("{} from package {pack}", key.0);
                }
                if !self.placeholders.contains_key(&key) && self.placeholders.len() >= MAX_PLACEHOLDERS {
                    key = (String::new(), Missing::Others);
                }
                if let Some(r) = self.placeholders.get(&key) {
                    return Ok(*r);
                }
                let side = GridPoint::new(PLACEHOLDER_SIDE, PLACEHOLDER_SIDE);
                let r = defs.add_placeholder(Placeholder::new(side, key.0.clone(), key.1)?)?;
                self.placeholders.insert(key, r);
                Ok(r)
            }
        }
    }

    /// `resolved` as a tower or gate of a wall is drawn: without a road of its own ([`gateways::without_road`]); as
    /// [`State::symbol`] defines it where it has none.
    fn of_a_wall(
        &mut self,
        defs: &mut Defs,
        mode: Mode,
        resolved: &Resolved<'_>,
        choice: &SymbolChoice,
        work: &mut Work<'_>,
    ) -> Result<SymbolRef, DeriveError> {
        let Resolved::Art { pack, symbol, .. } = resolved else { return self.symbol(defs, resolved, choice, work) };
        let key = (*pack, symbol.id().clone());
        if !self.gates.contains_key(&key) {
            // Charged before it is made: its points, read, joined and cut.
            work.spend(points(symbol).saturating_mul(4))?;
            let dotted = self.dotted.get(&key).and_then(|(dotted, _)| dotted.as_deref());
            let made = gateways::without_road(symbol, dotted.unwrap_or(symbol), mode).map(|s| defs.add_symbol(s)).transpose()?;
            self.gates.insert(key.clone(), made);
        }
        match self.gates.get(&key) {
            Some(Some(gate)) => Ok(*gate),
            _ => self.symbol(defs, resolved, choice, work),
        }
    }

    /// `symbol` (of pack `pack`, as it is drawn) in stretches, those of `roles` melting, the others defined: `None` where it
    /// cannot be.
    fn stretches(
        &mut self,
        defs: &mut Defs,
        (pack, symbol): (usize, &Symbol),
        roles: &[PaintRole],
        work: &mut Work<'_>,
    ) -> Result<Option<Arc<Vec<Stretch<SymbolRef>>>>, DeriveError> {
        let key = (pack, symbol.id().clone(), roles.to_vec());
        if let Some(split) = self.split.get(&key) {
            return Ok(split.clone());
        }
        // Charged before the copy: its points.
        work.spend(points(symbol))?;
        let split = foot::stretches(symbol, roles).map(|s| {
            let defined = s.into_iter().map(|s| match s {
                Stretch::Whole(s) => Ok(Stretch::Whole(defs.add_symbol(s)?)),
                Stretch::Melting(role, parts) => Ok(Stretch::Melting(role, parts)),
            });
            defined.collect::<Result<Vec<_>, DeriveError>>().map(Arc::new)
        });
        let split = split.transpose()?;
        self.split.insert(key, split.clone());
        Ok(split)
    }

    /// `strip`, defined.
    fn strip(&mut self, defs: &mut Defs, mode: Mode, strip: Strip) -> Result<Option<SymbolRef>, DeriveError> {
        if let Some(found) = self.strips.get(&strip) {
            return Ok(*found);
        }
        let made = strip.drawing(mode).map(|s| defs.add_symbol(s)).transpose()?;
        self.strips.insert(strip, made);
        Ok(made)
    }

    /// The paints of a strip of ground in `colour`; without one, those that paint nothing.
    fn strip_paints(&mut self, mode: Mode, colour: Option<Colour>) -> Result<Arc<RolePaints>, DeriveError> {
        let key = colour.map(|c| c.0);
        if let Some(found) = self.strip_paints.get(&key) {
            return Ok(Arc::clone(found));
        }
        let made = Arc::new(RolePaints::new(mode, colour.map(|c| (PaintRole::Ground, Paint::Solid(c))), Quanta(1))?);
        self.strip_paints.insert(key, Arc::clone(&made));
        Ok(made)
    }

    /// `paints`, those of `resolved` with the colours `own`, in two: of what stands of a tree and of the shadow it casts; `None` where it
    /// has none, or one that is no plain colour.
    fn apart(&mut self, resolved: &Resolved<'_>, own: &[(PaintRole, Colour)], paints: &RolePaints) -> Result<Option<Apart>, DeriveError> {
        let casts = matches!(resolved, Resolved::Art { symbol, .. } if symbol.parts().iter().any(|p| p.role == PaintRole::Shadow));
        let Some(Paint::Solid(cast)) = paints.paint(PaintRole::Shadow).filter(|_| casts) else { return Ok(None) };
        let key = paints_key(resolved, own);
        if let Some(found) = self.apart.get(&key) {
            return Ok(found.clone());
        }
        let [r, g, b, a] = cast.0;
        let body = paints.without(PaintRole::Shadow);
        let shadow = RolePaints::new(paints.mode(), [(PaintRole::Shadow, Paint::Solid(Colour([r, g, b, u8::MAX])))], paints.line_width())?;
        let made = (a > 0).then(|| Ok::<_, DeriveError>((Arc::new(body), Arc::new(shadow), Opacity::new(f64::from(a) / 255.0)?))).transpose()?;
        self.apart.insert(key, made.clone());
        Ok(made)
    }

    fn paints(
        &mut self,
        packs: &[Arc<Pack>],
        mode: Mode,
        look: Option<&Palette>,
        resolved: &Resolved<'_>,
        own: &[(PaintRole, Colour)],
    ) -> Result<Arc<RolePaints>, DeriveError> {
        let (paints, greyed) = self.resolve_paints(packs, mode, look, resolved, own)?;
        // Report a pattern's grey only for a role this symbol's parts paint, and not where an
        // own colour paints it instead: a shared paint set may grey roles another symbol's
        // parts use and these never do. A placeholder has no parts and greys nothing.
        let used: BTreeSet<PaintRole> = match resolved {
            Resolved::Art { symbol, .. } => symbol.parts().iter().map(|p| p.role).collect(),
            Resolved::Missing { .. } => BTreeSet::new(),
        };
        let own_roles: BTreeSet<PaintRole> = own.iter().map(|(r, _)| *r).collect();
        self.greyed.extend(greyed.iter().copied().filter(|role| used.contains(role) && !own_roles.contains(role)));
        Ok(paints)
    }

    /// The shared paints for `resolved` and the palette roles greyed for want of a pattern,
    /// before `own` is laid over them: what a cache hit returns, so each caller reports the
    /// grey its own symbol draws, not the first symbol's.
    fn resolve_paints(
        &mut self,
        packs: &[Arc<Pack>],
        mode: Mode,
        look: Option<&Palette>,
        resolved: &Resolved<'_>,
        own: &[(PaintRole, Colour)],
    ) -> Result<(Arc<RolePaints>, BTreeSet<PaintRole>), DeriveError> {
        let key = paints_key(resolved, own);
        let (pack, width) = (key.0, key.1);
        // A placeholder draws in its own colours, whatever the object's.
        let own = if pack.is_some() { own } else { &[] };
        if let Some((paints, greyed)) = self.paints.get(&key) {
            return Ok((Arc::clone(paints), greyed.clone()));
        }
        let (paints, greyed) = if own.is_empty() {
            match pack {
                Some(i) => {
                    let (paints, greyed) = RolePaints::from_palettes(mode, look, pack_palette(packs, i, mode), Quanta(width), |_| None)?;
                    (paints, greyed.into_iter().collect())
                }
                None => (RolePaints::new(mode, [], Quanta(width))?, BTreeSet::new()),
            }
        } else {
            // The look's paints for this symbol, then the object's own colours over them.
            let (base, greyed) = self.resolve_paints(packs, mode, look, resolved, &[])?;
            (base.with_colours(own)?, greyed)
        };
        let paints = Arc::new(paints);
        self.paints.insert(key, (Arc::clone(&paints), greyed.clone()));
        Ok((paints, greyed))
    }
}

/// The key of the paints of `resolved` with the colours `own` over them.
fn paints_key(resolved: &Resolved<'_>, own: &[(PaintRole, Colour)]) -> PaintsKey {
    let pack = match resolved {
        Resolved::Art { pack, .. } => Some(*pack),
        Resolved::Missing { .. } => None,
    };
    let own = if pack.is_some() { own.iter().map(|(r, c)| (*r, c.0)).collect() } else { Vec::new() };
    (pack, resolved_line_width(resolved), own)
}

/// The palette of a symbol's own pack: what paints the roles the look's leaves out.
fn pack_palette(packs: &[Arc<Pack>], pack: usize, mode: Mode) -> Option<&Palette> {
    packs.get(pack).and_then(|p| p.symbol_palette(mode))
}

/// An object's own colours (its style overrides) for the roles `mode` has, in role order; a role
/// name the pack format does not know, or another mode's, paints nothing and is left out.
fn own_colours(mode: Mode, style: &StyleOverrides) -> Vec<(PaintRole, Colour)> {
    let mut own: Vec<(PaintRole, Colour)> =
        style.colours.iter().filter_map(|c| PaintRole::parse(c.role.as_str()).ok().filter(|r| r.is_of(mode)).map(|r| (r, Colour(c.rgba)))).collect();
    own.sort_by_key(|&(r, _)| r);
    own
}

/// One colour role a placed symbol's parts paint ([`symbol_roles`]): what the look paints it with
/// (`None`: nothing, so those parts are not drawn) and the object's own colour, which wins, and how those parts are drawn: as
/// filled areas when any is, else as shades, accents or lines, the first of these there is. `main` on the one that is the
/// symbol's body ([`main_role`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SymbolRole {
    pub role: PaintRole,
    pub look: Option<Paint>,
    pub own: Option<Colour>,
    pub drawn: PartKind,
    pub main: bool,
}

/// How the parts of `symbol` painted in `role` are drawn, if there are any ([`SymbolRole::drawn`]).
fn drawn_as(symbol: &Symbol, role: PaintRole) -> Option<PartKind> {
    let is = |kind: &PartKind| symbol.parts().iter().any(|p| p.role == role && p.kind == *kind);
    [PartKind::Fill, PartKind::Shade, PartKind::Accent, PartKind::Ink].into_iter().find(is)
}

/// The colour roles the symbol `choice` shows under `look` paints with (its parts' roles, in the
/// mode's role order), each with the look's paint (or `map`'s own) as the display list resolves it and `style`'s
/// own colour for it. `None` when the symbol is missing: a placeholder has no roles to recolour.
/// Charges what resolving the choice charges.
pub fn symbol_roles(
    packs: &[Arc<Pack>],
    look: &Look,
    map: Option<&Map>,
    choice: &SymbolChoice,
    style: &StyleOverrides,
    work: &mut Work<'_>,
) -> Result<Option<Vec<SymbolRole>>, DeriveError> {
    let mode = look.mode;
    let Resolved::Art { pack, symbol, .. } = Resolver::of(map, packs, look).resolve(packs, mode, choice, work)? else { return Ok(None) };
    let (colours, symbols) = (palette_of(map, packs, look), pack_palette(packs, pack, mode));
    let (paints, _) = RolePaints::from_palettes(mode, colours.as_deref(), symbols, Quanta(line_width(symbol.size())), |_| None)?;
    let paints = paints.with_colours(&stipple::dot_colours(symbol, colours.as_deref(), symbols))?;
    let own = own_colours(mode, style);
    let main = super::body::body(symbol);
    let roles = mode
        .roles()
        .iter()
        .filter_map(|&role| Some((role, drawn_as(symbol, role)?)))
        .map(|(role, drawn)| SymbolRole {
            role,
            look: paints.paint(role),
            own: own.iter().find(|(r, _)| *r == role).map(|&(_, c)| c),
            drawn,
            main: main == Some(role),
        })
        .collect();
    Ok(Some(roles))
}

/// A symbol's main colour role (#787, D251 3a): the one a colour chosen for symbols about to be placed or sprayed paints, its
/// body (`build/body.rs`: a tree's foliage, a town's roofs, a hill's slope, an animal's hide). `None` for a road's or a river's
/// roles, none of which is a body.
pub fn main_role(roles: &[SymbolRole]) -> Option<PaintRole> {
    roles.iter().find(|r| r.main).map(|r| r.role)
}

/// The colours symbol `choice` has when its main colour is `colour`, by role (#787): that of its main role ([`main_role`]), and of its shaded side where the look gives that a
/// flat colour of its own: as much darker than `colour` as the look's is than the main role's; so the trunk of a tree without leaves. `None` for a symbol that
/// is not loaded or has no colours.
pub fn main_colours(
    packs: &[Arc<Pack>],
    look: &Look,
    map: Option<&Map>,
    choice: &SymbolChoice,
    colour: Colour,
    work: &mut Work<'_>,
) -> Result<Option<Vec<(PaintRole, Colour)>>, DeriveError> {
    let Some(roles) = symbol_roles(packs, look, map, choice, &StyleOverrides::default(), work)? else { return Ok(None) };
    let Resolved::Art { symbol, .. } = Resolver::of(map, packs, look).resolve(packs, look.mode, choice, work)? else { return Ok(None) };
    let has = |role: PaintRole| roles.iter().find(|r| r.role == role);
    let Some(main) = main_role(&roles) else { return Ok(None) };
    let relief = symbol.slot().as_str().starts_with("terrain.");
    let mut out = vec![(main, colour)];
    let sides: &[PaintRole] = match main {
        PaintRole::Ground if relief => &[PaintRole::Shade, PaintRole::ForestShade],
        PaintRole::Forest => &[PaintRole::ForestShade],
        // The trunk of a tree without leaves, which Pencil presses harder than its branches.
        PaintRole::Ink if symbol.slot().as_str().starts_with("tree.") => &[PaintRole::Settlement],
        _ => &[],
    };
    let flat = |role: PaintRole| match has(role)?.look {
        Some(Paint::Solid(c)) if c.0[3] == 0xff => Some(c),
        _ => None,
    };
    // Dots are ink, and a translucent shade darkens what it lies on already.
    let dotted = |role: PaintRole| flat(PaintRole::Ink).is_some_and(|ink| flat(role) == Some(ink));
    for &side in sides.iter().filter(|&&s| main == PaintRole::Ink || !dotted(s)) {
        if let (Some(was), Some(shade)) = (flat(main), flat(side)) {
            out.push((side, ground::shaded(shade, was, colour)));
        }
    }
    Ok(Some(out))
}

/// What painting `role` of symbol `choice`, whose own colours are `style`, in `to` (`None`: back in the look's) makes of its
/// shaded side, by role: where `role` is its main one, the side is as [`main_colours`] has it for that colour, `None` back in the
/// look's. A side that has a colour of its own other than the one belonging to its main colour was given it by hand and is not
/// named. Nothing is where the colour is see-through or the symbol is not loaded.
pub fn shaded_sides(
    packs: &[Arc<Pack>],
    look: &Look,
    map: Option<&Map>,
    (choice, style): (&SymbolChoice, &StyleOverrides),
    (role, to): (PaintRole, Option<Colour>),
    work: &mut Work<'_>,
) -> Result<Vec<(PaintRole, Option<Colour>)>, DeriveError> {
    let own = own_colours(look.mode, style);
    let own = |role: PaintRole| own.iter().find(|(r, _)| *r == role).map(|&(_, c)| c);
    let mut sides = |colour: Option<Colour>| -> Result<Vec<(PaintRole, Colour)>, DeriveError> {
        let Some(colour) = colour.filter(|c| c.0[3] == u8::MAX) else { return Ok(Vec::new()) };
        let colours = main_colours(packs, look, map, choice, colour, work)?.unwrap_or_default();
        Ok(if colours.first().is_some_and(|(main, _)| *main == role) { colours.into_iter().skip(1).collect() } else { Vec::new() })
    };
    let (was, now) = (sides(own(role))?, sides(to)?);
    let of = |list: &[(PaintRole, Colour)], side: PaintRole| list.iter().find(|(r, _)| *r == side).map(|&(_, c)| c);
    let mut out: Vec<(PaintRole, Option<Colour>)> = Vec::new();
    for &(side, _) in now.iter().chain(&was) {
        let has = own(side);
        if !out.iter().any(|(r, _)| *r == side) && (has.is_none() || has == of(&was, side)) && has != of(&now, side) {
            out.push((side, of(&now, side)));
        }
    }
    Ok(out)
}

/// Whether the shadow of a symbol `choice` in core layer `layer` is drawn apart from it, one with those beside it (`build/layers.rs`): every
/// symbol's in a Battle map's Trees layer, and in its other layers that of what grows, whose slot begins with [`TREES`].
pub fn shadow_apart(layer: CoreKind, packs: &[Arc<Pack>], choice: &SymbolChoice) -> bool {
    if layer == CoreKind::BattleTrees {
        return true;
    }
    layer.map_kind() == fantasymapcraft_doc::MapKind::Battle
        && match choice {
            SymbolChoice::Slot { slot, .. } => slot.as_str().starts_with(TREES),
            SymbolChoice::Pinned { pack, symbol } => packs
                .iter()
                .filter(|p| p.manifest().id.as_str() == pack.id.as_str())
                .find_map(|p| Some(p.map_slot(p.symbol(&ItemId::new(symbol.as_str()).ok()?)?)))
                .is_some_and(|slot| slot.as_str().starts_with(TREES)),
        }
}

/// What the slots of trees and bushes begin with.
const TREES: &str = "tree.";

/// Draws one placed symbol of the layer `lay` (see the [module](self) docs).
pub(super) fn draw(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    lay: &mut Layer,
    work: &mut Work<'_>,
    id: ObjectId,
    payload: &Payload,
    style: &StyleOverrides,
) -> Result<(), DeriveError> {
    let Payload::Instance { choice, xform: placement, area, .. } = payload else { return Ok(()) };
    let of_a_wall = area.is_some_and(|(owner, _)| matches!(cx.map.object(owner).map(|o| o.payload()), Some(Payload::Wall(_))));
    let mode = mode_of(cx.map.kind());
    let d = Drawing { map: cx.map, packs: cx.packs, leave: cx.leave, palette: cx.palette, scale: lay.symbol_scale };
    let (resolved, frame, m, uncoloured) = match shown(&d, &mut notes.instances.resolver, id, payload, style, work)? {
        Shown::Not => return Ok(()),
        Shown::TooLarge => {
            let n = notes.instances.too_large.entry(lay.kind).or_default();
            *n = n.saturating_add(1);
            return Ok(());
        }
        Shown::Uncoloured(resolved, frame, m) => (resolved, frame, m, true),
        Shown::Drawn(resolved, frame, m) => (resolved, frame, m, false),
    };
    // The box grown by half the line width the paints will carry, worked out without making
    // them: making them records a pattern's grey, which only a symbol drawn in this region
    // may report.
    let half = resolved_line_width(&resolved) as f64 / 2.0;
    if !bounds(&m, frame.size, half).intersects(&cx.region) {
        return Ok(());
    }
    // Said only where it would be drawn, as before the order shared the check.
    if uncoloured {
        if let Resolved::Art { pack, .. } = &resolved {
            let id = cx.packs.get(*pack).map_or_else(String::new, |p| p.manifest().id.as_str().to_owned());
            let n = notes.instances.uncoloured.entry(id).or_default();
            *n = n.saturating_add(1);
        }
        return Ok(());
    }
    let mine = own_colours(mode, style);
    let mut own = notes.instances.over(cx.packs, mode, cx.palette, &resolved, mine.clone(), work)?;
    let mut paints = notes.instances.paints(cx.packs, mode, cx.palette, &resolved, &own)?;
    // Its ground is the ground it stands on (`build/ground.rs`), unless it has a colour of its own, and melts into it at
    // its foot (`build/foot.rs`).
    let mut foot = None;
    if let Resolved::Art { pack, symbol, .. } = &resolved
        && symbol.parts().iter().any(|p| p.role == PaintRole::Ground)
        && let Some(Paint::Solid(plain)) = look_ground(cx, notes, mode, &resolved, &own, &mine)?
    {
        let grounded = mine.iter().any(|(r, _)| *r == PaintRole::Ground);
        // The shaded side of a body all of ground (a hill's, not a castle's walls) is that much
        // darker than its ground, whatever the ground; a translucent shade is already, and dots are ink.
        let dots = notes.instances.dotted.get(&(*pack, symbol.id().clone())).is_some_and(|(_, dots)| dots.iter().any(|(r, _)| *r == PaintRole::Shade));
        let shade = match paints_of_look(cx, notes, mode, &resolved, &own, &mine)?.paint(PaintRole::Shade).filter(|_| !dots) {
            Some(Paint::Solid(shade)) if shade.0[3] == 0xff && symbol.parts().iter().all(|p| p.kind != PartKind::Fill || p.role == PaintRole::Ground) => {
                Some(shade)
            }
            // A translucent one shows the ground through it: only an object's own hides it, and melts into it.
            Some(Paint::Solid(shade)) if shade.0[3] != 0xff && mine.iter().any(|(r, _)| *r == PaintRole::Shade) => Some(shade),
            _ => None,
        };
        if !grounded && let Some(here) = ground::at(cx, notes, work, GridPoint::new(placement.x, placement.y), plain)? {
            if let Some(shade) = shade.filter(|_| !own.iter().any(|(r, _)| *r == PaintRole::Shade)) {
                own.push((PaintRole::Shade, ground::shaded(shade, plain, here)));
            }
            own.push((PaintRole::Ground, here));
            paints = notes.instances.paints(cx.packs, mode, cx.palette, &resolved, &own)?;
        }
        let own = mine.iter().any(|(r, _)| *r == PaintRole::Ground || *r == PaintRole::Shade && shade.is_some());
        foot = melting(cx, notes, work, Foot { id, layer: lay.kind, pack: *pack, symbol, m: &m, plain, shade, own, paints: &paints })?;
    }
    let found = if let Resolved::Art { pack, .. } = &resolved { Some(*pack) } else { None };
    match choice {
        SymbolChoice::Slot { .. } => cx.symbols.add_asked(&mut notes.instances.slot_packs, found),
        SymbolChoice::Pinned { pack: named, .. } => {
            if let Some(i) = found.filter(|&i| cx.packs.get(i).is_some_and(|p| p.content_hash() != named.content_hash)) {
                notes.instances.pinned_packs.insert((i, super::Content::of_ref(named)));
            }
        }
    }
    if let Resolved::Art { pack, symbol, redrawn: true } = &resolved {
        let (count, slots) = &mut notes.instances.redrawn;
        *count = count.saturating_add(1);
        slots.insert(cx.packs.get(*pack).map_or(symbol.slot(), |p| p.map_slot(symbol)).clone());
    }
    let xform = Xform::new(m)?;
    let whole = if of_a_wall {
        notes.instances.of_a_wall(&mut notes.defs, mode, &resolved, choice, work)?
    } else {
        notes.instances.symbol(&mut notes.defs, &resolved, choice, work)?
    };
    let items = match foot {
        // First the whole, in no paint: where the symbol is, for what reads the list (`build/foot.rs`).
        Some(melting) => {
            notes.count_items(1, work)?;
            let paints = notes.instances.strip_paints(mode, None)?;
            std::iter::once(Item::Instance { symbol: whole, xform, paints }).chain(melting).collect()
        }
        None => {
            if shadow_apart(lay.kind, cx.packs, choice)
                && let Some((body, shadow, opacity)) = notes.instances.apart(&resolved, &own, &paints)?
            {
                // Its group, itself and at most the one it is gathered in.
                notes.count_items(3, work)?;
                let items = vec![Item::Instance { symbol: whole, xform, paints: shadow }];
                lay.lines.push(Item::Group { layer: lay.kind, object: Some(id), consequence: true, opacity, clip: None, items });
                paints = body;
            }
            notes.count_items(1, work)?;
            vec![Item::Instance { symbol: whole, xform, paints }]
        }
    };
    notes.count_items(1, work)?;
    lay.items.push(group(lay.kind, id, false, items));
    Ok(())
}

/// The drawing at a frame's corners, resolved and sized ([`corner`]).
#[derive(Clone)]
pub(super) struct Corner<'p> {
    resolved: Resolved<'p>,
    /// The map's quanta one of its box's comes to.
    scale: f64,
    /// How far it reaches from its corner along the frame's edges, in the map's quanta.
    pub(super) reach: f64,
    /// How far its pen reaches back past those edges.
    pub(super) over: f64,
    /// Its lines as they go on from the frame's, for one of straight lines.
    joint: Option<joins::Joint>,
}

/// The drawing of a corner made over for the frame's lines, once the first of the four is drawn.
pub(super) struct Joined {
    /// The lines, until it is made.
    lines: Option<joins::Lines>,
    symbol: Option<SymbolRef>,
}

impl Joined {
    /// None yet, for `lines`; without them the pack's own is drawn.
    pub(super) fn to(lines: Option<joins::Lines>) -> Self {
        Self { lines, symbol: None }
    }
}

/// The work a point of a corner's drawing is while it is made over ([`super::joins`]), beside one copied.
const JOINED_WORK: u64 = 16;

/// The drawing `corners` asks for, its box `size` quanta wide on the map; `None` when no pack the map draws from has one, or
/// none of its parts is painted.
pub(super) fn corner<'p>(
    cx: &Cx<'p, '_>,
    notes: &mut Notes<'_>,
    work: &mut Work<'_>,
    corners: &fantasymapcraft_doc::FrameCorners,
    size: f64,
) -> Result<Option<Corner<'p>>, DeriveError> {
    let choice = SymbolChoice::Slot { slot: corners.slot.clone(), variant_seed: corners.variant_seed };
    let resolved = notes.instances.resolver.resolve(cx.packs, mode_of(cx.map.kind()), &choice, work)?;
    let Resolved::Art { pack, symbol, .. } = resolved else { return Ok(None) };
    let d = Drawing { map: cx.map, packs: cx.packs, leave: cx.leave, palette: cx.palette, scale: 1.0 };
    if !notes.instances.resolver.painted(&d, pack, symbol, &[], work)? {
        return Ok(None);
    }
    work.spend(points(symbol))?;
    let anchor = symbol.anchor();
    // A line's ink lies half its width either side of its points.
    let half = line_width(symbol.size()).saturating_add(1) / 2;
    let ends = symbol.parts().iter().filter_map(|p| match &p.geometry {
        Geometry::Fill(region) => region.bounds(),
        Geometry::Line(line) => GridRect::bounding(line.points().iter().copied()).map(|b| {
            let (lo, hi) = (b.min(), b.max());
            GridRect::new(GridPoint::new(lo.x - half, lo.y - half), GridPoint::new(hi.x + half, hi.y + half))
        }),
    });
    let (reach, over) = ends
        .fold((0, 0), |(reach, over), b| (reach.max(b.max().x - anchor.x).max(anchor.y - b.min().y), over.max(anchor.x - b.min().x).max(b.max().y - anchor.y)));
    // On a page so large that the list takes no larger one, it stays that large.
    let scale = (size / symbol.size().x.max(1) as f64).min(MAX_INSTANCE_SCALE);
    let joint = joins::Joint::of(symbol, reach as f64);
    Ok(Some(Corner { resolved, scale, reach: reach as f64 * scale, over: over as f64 * scale, joint }))
}

impl Corner<'_> {
    /// It `by` times as large.
    pub(super) fn resized(self, by: f64) -> Self {
        Self { scale: self.scale * by, reach: self.reach * by, over: self.over * by, ..self }
    }

    /// Whether its lines are the frame's own `lines`, going on into them ([`super::joins`]).
    pub(super) fn joins(&self, lines: joins::Lines) -> bool {
        self.joint.as_ref().is_some_and(|j| j.meets(lines))
    }

    /// It as large as its lines must be to be as thick as `lines`, if it is not, and `most` quanta wide at most.
    pub(super) fn thick_enough(self, lines: joins::Lines, most: f64) -> Self {
        let least = self.joint.as_ref().map_or(0.0, |j| j.least(lines));
        let most = (most / Frame::of(&self.resolved).size.x.max(1) as f64).min(MAX_INSTANCE_SCALE);
        let by = least.min(most) / self.scale;
        if by > 1.0 { self.resized(by) } else { self }
    }

    /// Where `lines` begin round it.
    pub(super) fn from(&self, lines: joins::Lines) -> Option<joins::From> {
        self.joint.as_ref()?.from(lines, self.scale)
    }

    /// Its drawing made over to go on from `lines`, defined; `None` where the pack's own is drawn.
    pub(super) fn joined(&self, notes: &mut Notes<'_>, work: &mut Work<'_>, lines: joins::Lines) -> Result<Option<SymbolRef>, DeriveError> {
        let (Some(joint), Resolved::Art { pack, symbol, .. }) = (&self.joint, &self.resolved) else { return Ok(None) };
        work.spend(JOINED_WORK.saturating_mul(points(symbol)))?;
        let dotted = notes.instances.dotted.get(&(*pack, symbol.id().clone())).and_then(|(made, _)| made.clone());
        joint.symbol(dotted.as_deref().unwrap_or(symbol), lines, self.scale).map(|s| notes.defs.add_symbol(s)).transpose()
    }

    /// It at `at`, turned clockwise by `quarters` of a turn from the lower left corner's; `None` outside the region.
    pub(super) fn at(
        &self,
        cx: &Cx<'_, '_>,
        notes: &mut Notes<'_>,
        work: &mut Work<'_>,
        choice: &fantasymapcraft_doc::FrameCorners,
        (at, quarters): (GridPoint, u8),
        joined: &mut Joined,
    ) -> Result<Option<Item>, DeriveError> {
        let (frame, mode, k) = (Frame::of(&self.resolved), mode_of(cx.map.kind()), self.scale);
        let (sin, cos) = canon_sin_cos(f64::from(quarters) / 4.0);
        let (ax, ay) = (frame.anchor.x as f64, frame.anchor.y as f64);
        let (a, b, c, d) = (k * cos, k * sin, -(k * sin), k * cos);
        let m = [a, b, c, d, at.x as f64 - (a * ax + c * ay), at.y as f64 - (b * ax + d * ay)];
        if !drawable(&m) || !bounds(&m, frame.size, resolved_line_width(&self.resolved) as f64 / 2.0).intersects(&cx.region) {
            return Ok(None);
        }
        let own = notes.instances.over(cx.packs, mode, cx.palette, &self.resolved, Vec::new(), work)?;
        let paints = notes.instances.paints(cx.packs, mode, cx.palette, &self.resolved, &own)?;
        let choice = SymbolChoice::Slot { slot: choice.slot.clone(), variant_seed: choice.variant_seed };
        if let Some(lines) = joined.lines.take() {
            joined.symbol = self.joined(notes, work, lines)?;
        }
        let symbol = match joined.symbol {
            Some(symbol) => symbol,
            None => notes.instances.symbol(&mut notes.defs, &self.resolved, &choice, work)?,
        };
        if let Resolved::Art { pack, .. } = &self.resolved {
            cx.symbols.add_asked(&mut notes.instances.slot_packs, Some(*pack));
        }
        Ok(Some(Item::Instance { symbol, xform: Xform::new(m)?, paints }))
    }
}

/// The paints the look gives `resolved`, its dots among them (`own` without `mine`, the object's own colours).
fn paints_of_look(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    mode: Mode,
    resolved: &Resolved<'_>,
    own: &[(PaintRole, Colour)],
    mine: &[(PaintRole, Colour)],
) -> Result<Arc<RolePaints>, DeriveError> {
    let dots: Vec<_> = own.iter().filter(|(r, _)| !mine.iter().any(|(m, _)| m == r)).copied().collect();
    Ok(notes.instances.resolve_paints(cx.packs, mode, cx.palette, resolved, &dots)?.0)
}

/// What the look paints the ground of `resolved` with.
fn look_ground(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    mode: Mode,
    resolved: &Resolved<'_>,
    own: &[(PaintRole, Colour)],
    mine: &[(PaintRole, Colour)],
) -> Result<Option<Paint>, DeriveError> {
    Ok(paints_of_look(cx, notes, mode, resolved, own, mine)?.paint(PaintRole::Ground))
}

/// A placed symbol whose foot may melt: its pack and drawing, its transform, the look's ground and, where its shaded side
/// follows the ground, shade; and the paints it is drawn with.
struct Foot<'a> {
    id: ObjectId,
    layer: CoreKind,
    pack: usize,
    symbol: &'a Symbol,
    m: &'a [f64; 6],
    plain: Colour,
    shade: Option<Colour>,
    /// Whether the object has a ground or such a shade of its own.
    own: bool,
    paints: &'a Arc<RolePaints>,
}

/// What symbol `f` is drawn in where the ground along its foot is not of one colour or not its own (see
/// [`foot`]), in order, its items counted; `None` where it is drawn whole.
fn melting(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>, f: Foot<'_>) -> Result<Option<Vec<Item>>, DeriveError> {
    let solid = |role: PaintRole| match f.paints.paint(role) {
        Some(Paint::Solid(c)) if c.0[3] == 0xff => Some(c),
        _ => None,
    };
    let (Some(ground), Some([left, right, _, foot_y])) = (solid(PaintRole::Ground), foot::stand(f.symbol)) else { return Ok(None) };
    // Only what is land in relief melts out of a colour of its own: a grey bridge on a green bank is grey to its foot.
    if f.own && !f.symbol.info().slot.as_str().starts_with("terrain.") {
        return Ok(None);
    }
    let xform = Xform::new(*f.m)?;
    let mut along = Vec::with_capacity(foot::SAMPLES);
    for k in 0..foot::SAMPLES {
        let x = left as f64 + (right - left) as f64 * k as f64 / (foot::SAMPLES - 1) as f64;
        let [x, y] = xform.apply(x, foot_y as f64);
        let at = GridPoint::new(x.round() as i64, y.round() as i64);
        along.push(ground::at(cx, notes, work, at, f.plain)?.unwrap_or(f.plain));
    }
    let shaded = |here: Colour| {
        f.shade.map(|s| match s.0 {
            [.., 0xff] => ground::shaded(s, f.plain, here),
            [r, g, b, a] => foot::mixed(here, Colour([r, g, b, 0xff]), f64::from(a) / 255.0),
        })
    };
    let shade = f.shade.and_then(|_| solid(PaintRole::Shade));
    let mut own = Vec::new();
    for &here in along.iter().filter(|_| f.own) {
        own.push((ground, here));
        own.extend(shade.zip(shaded(here)));
    }
    let Some(grid) = Grid::of(&along, &own) else { return Ok(None) };
    let mut roles = vec![PaintRole::Ground];
    roles.extend(shade.map(|_| PaintRole::Shade));
    let mode = f.paints.mode();
    // As it is drawn: with its look's dots.
    let dotted = notes.instances.dotted.get(&(f.pack, f.symbol.id().clone())).and_then(|(s, _)| s.clone());
    let symbol = dotted.as_deref().unwrap_or(f.symbol);
    let Some(strips) = Strips::of(symbol, grid) else { return Ok(None) };
    let Some(stretches) = notes.instances.stretches(&mut notes.defs, (f.pack, symbol), &roles, work)? else { return Ok(None) };
    let coats = grid.laid();
    let below: Vec<Colour> = (0..usize::from(grid.cols)).filter_map(|col| grid.below(&along, col)).collect();
    let mut out = Vec::new();
    for stretch in stretches.iter() {
        let (role, parts) = match stretch {
            Stretch::Whole(symbol) => {
                notes.count_items(1, work)?;
                out.push(Item::Instance { symbol: *symbol, xform, paints: Arc::clone(f.paints) });
                continue;
            }
            Stretch::Melting(role, parts) => (*role, symbol.parts().get(parts.clone()).unwrap_or_default()),
        };
        // Its own colour, and what the ground of a colour makes of it.
        let Some(own) = solid(role) else { return Ok(None) };
        let of = |here: Colour| if role == PaintRole::Shade { shaded(here).unwrap_or(own) } else { here };
        let mut painted: Vec<(Strip, Colour)> = strips.cols.iter().copied().zip(below.iter().map(|&b| of(b))).collect();
        // From the lowest row up, and last what is above them all: over columns the thin coats first, so that the thick ones
        // above and the body's own colour leave nothing of what a back end's rounding adds up to.
        let foot = below.first().map_or(own, |&b| of(b));
        let Colour([r, g, b, _]) = own;
        for (row, &strip) in strips.rows.iter().enumerate().rev() {
            let coat = if strips.cols.is_empty() { foot::mixed(own, foot, grid.melted(row)) } else { Colour([r, g, b, coats.get(row).copied().unwrap_or(0)]) };
            painted.extend((coat.0[3] > 0).then_some((strip, coat)));
        }
        if !strips.rows.is_empty() {
            painted.push((strips.top, own));
        }
        // Charged before they are placed: the outline's points.
        work.spend(parts_points(parts))?;
        let Some(outline) = foot::silhouette(parts, &xform, &cx.limits) else { return Ok(None) };
        notes.count_items(steps(painted.len()).saturating_add(1), work)?;
        let xform = Strip::placed(&xform, symbol.size())?;
        let mut items = Vec::with_capacity(painted.len());
        for (strip, colour) in painted {
            let Some(symbol) = notes.instances.strip(&mut notes.defs, mode, strip)? else { continue };
            items.push(Item::Instance { symbol, xform, paints: notes.instances.strip_paints(mode, Some(colour))? });
        }
        let clip = Some(notes.defs.add_clip(Arc::new(outline))?);
        out.push(Item::Group { layer: f.layer, object: Some(f.id), consequence: false, opacity: Opacity::OPAQUE, clip, items });
    }
    Ok(Some(out))
}

/// Where one of a wall plan's openings is drawn (R7 B0): a symbol of `slot`, the variant `seed`'s, at `at` (on its
/// wall's line), turned by `rotation` (`ROTATION_STEPS` a turn) so the drawing's long side runs along the wall, and
/// sized so its footprint is `width` quanta across, as wide as the gap it stands in.
pub(super) struct OpeningAt<'s> {
    pub(super) slot: &'s str,
    pub(super) seed: u64,
    pub(super) at: GridPoint,
    pub(super) rotation: u16,
    pub(super) width: i64,
}

/// Draws the opening `o` under the plan's object `id`; `false`, drawing nothing, when no loaded pack has its slot:
/// the caller draws the plain gap alone.
pub(super) fn opening(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    lay: &mut Layer,
    work: &mut Work<'_>,
    id: ObjectId,
    o: &OpeningAt<'_>,
) -> Result<bool, DeriveError> {
    let Ok(slot) = RefId::new(o.slot) else { return Ok(false) };
    let choice = SymbolChoice::Slot { slot, variant_seed: Seed(o.seed) };
    let resolved = notes.instances.resolver.resolve(cx.packs, mode_of(cx.map.kind()), &choice, work)?;
    let Resolved::Art { symbol, .. } = resolved else { return Ok(false) };
    let frame = Frame::of(&resolved);
    let across = symbol.footprint().outer().bounds();
    let drawn_wide = (across.max().x - across.min().x).max(1) as f64;
    // Quanta a drawing unit at the symbol's own size, as `matrix` has it.
    let unit = lay.symbol_scale * frame.placed as f64 / frame.size.x.max(1) as f64;
    let scale = (o.width as f64 / (drawn_wide * unit) * f64::from(SCALE_ONE)).round();
    // Clamped to what a placement holds, so the cast keeps it.
    let scale = scale.clamp(f64::from(fantasymapcraft_doc::object::MIN_SCALE), f64::from(fantasymapcraft_doc::object::MAX_SCALE)) as u32;
    let xform = Placement { rotation: o.rotation, scale, ..Placement::at(o.at) };
    let payload = Payload::Instance { choice, xform, area: None, placement: fantasymapcraft_doc::PlacementOverrides::default() };
    draw(cx, notes, lay, work, id, &payload, &StyleOverrides::default())?;
    Ok(true)
}
