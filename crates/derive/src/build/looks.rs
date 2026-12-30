//! The look a map names (R4 K2; themes design §1.6, §1.8), found in the loaded packs. A list is
//! built with the look its caller gives; a host gives the map's own ([`map_look`]), or its default
//! for a map that names none. A list drawn in another look than the one its map names says so
//! ([`Notice::OtherLook`], [`Notice::OtherLookVersion`]), so no look is substituted in silence.
//!
//! **Which content a map gets** (docs/map-format.md §4.4). A map names a pack by id, version and hash, and drawing it changes
//! none of that. For its look, its slots and its text styles it gets
//!
//! 1. the very content it names;
//! 2. else another version of the same pack that may speak for it ([`Pack::may_speak_for`]), older or newer, which is said
//!    ([`Notice::OtherLookVersion`], [`Notice::OtherPackVersion`]);
//! 3. else nothing: never other content under the same version, and never another pack. A look is then the host's plain one
//!    ([`Notice::OtherLook`]), a symbol a marked placeholder and a name plain letters, told once with the pack
//!    ([`Notice::PackNotHere`], `build/absent.rs`).
//!
//! **A gap ends the search.** The packs a slot or a text style is asked for come in turn ([`pack_order`]). What one that is not
//! here would have given cannot be known, so none after it is asked; and none after an *older* version, for the one the map names
//! may have had more. A newer version of a pack has every slot an older one had. A look whose own pack has no symbols, or no
//! text styles, is no such gap for them, and the map says so by leaving out that group ([`look_given`]): without the pack it is
//! drawn in plain colours with all its symbols.
//!
//! **The map's own colours** (#787, `MapLook::overrides`) are laid over the look's wherever a list
//! asks for one: over its palette, for symbols, names, realms, biomes and surfaces ([`look_palette`]),
//! and over its layers' fills and inks by the role each stands for ([`layer_role`]), so changing
//! the land's colour changes the land, the ground of symbols and every swatch at once. An own
//! colour is opaque but for the roles that may be see-through ([`PaintRole::may_be_translucent`]), whatever alpha it was stored with.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::Arc;

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_doc::{
    CoreKind, LineShape, LookGroup, LookOverrides, Map, MapKind, MapLook, PackItemRef, PackRef, PaintedKind, Payload, RefId, StyleOverrides,
};
use fantasymapcraft_pack::{Colour, ItemId, Look, Mode, Pack, Paint, Palette, PrintPaint, Role as PaintRole};

use super::{Content, Notice, Role, SymbolRole, mode_of};

/// The look `map` names for every group, from the pack it names or a version of it that may speak for that (see the
/// [module](self) docs). `None` for a map that names no
/// look, names different looks for different groups (not drawn yet), or whose look none of those has for its kind of map.
pub fn map_look<'p>(map: &Map, packs: &'p [Arc<Pack>]) -> Option<&'p Look> {
    find(map, packs).map(|(look, _)| look)
}

/// [`map_look`] with the pack it was found in.
pub fn map_look_pack<'p>(map: &Map, packs: &'p [Arc<Pack>]) -> Option<(&'p Look, &'p Pack)> {
    find(map, packs)
}

/// [`map_look`], with its pack.
fn find<'p>(map: &Map, packs: &'p [Arc<Pack>]) -> Option<(&'p Look, &'p Pack)> {
    let item = map.look().uniform_look()?;
    let id = ItemId::new(item.id.as_str()).ok()?;
    let has = |p: &'p Pack| p.look(&id).filter(|l| l.mode == mode_of(map.kind())).map(|l| (l, p));
    stands_for(map.packs(), packs, item.pack.as_str()).and_then(|i| packs.get(i)).and_then(|p| has(p))
}

/// Whether `pack` may give what the map took from the version `r` of it, which is not here.
fn speaks_for(pack: &Pack, r: &PackRef) -> bool {
    pack.manifest().id.as_str() == r.id.as_str() && pack.may_speak_for(r.version)
}

/// Whether a loaded pack is the one `r` names, or may speak for it.
pub(super) fn stood_for(packs: &[Arc<Pack>], r: &PackRef) -> bool {
    packs.iter().any(|p| is(r, p) || speaks_for(p, r))
}

/// The loaded pack (its index in `packs`) that the pack `id` of a map that lists the packs `listed` is drawn from: the very one;
/// else the newest version that may speak for it, and of two contents of that the one with the greater hash, as every program
/// has to choose (docs/map-format.md §4.4). Maps from development may name a look whose pack they do not list.
fn stands_for(listed: &[PackRef], packs: &[Arc<Pack>], id: &str) -> Option<usize> {
    let of_id = || packs.iter().enumerate().filter(|(_, p)| p.manifest().id.as_str() == id);
    let newest = |of: &dyn Fn(&Pack) -> bool| of_id().filter(|(_, p)| of(p)).max_by_key(|(_, p)| (p.manifest().version, p.content_hash())).map(|(i, _)| i);
    match listed.iter().find(|r| r.id.as_str() == id) {
        Some(r) => of_id().find(|(_, p)| is(r, p)).map(|(i, _)| i).or_else(|| newest(&|p| speaks_for(p, r))),
        None => newest(&Pack::is_ours),
    }
}

/// Whether `pack` is the very one `r` names.
fn is(r: &PackRef, pack: &Pack) -> bool {
    r.id.as_str() == pack.manifest().id.as_str() && r.version == pack.manifest().version && r.content_hash == pack.content_hash()
}

/// The loaded pack `id` (its index in `packs`) for what a person chooses from it now on a map that lists the packs `listed`: the
/// very one listed, else the newest loaded, which the map then names. What the map is drawn from is not so found
/// ([`pack_order`]).
pub fn listed_pack(listed: &[PackRef], packs: &[Arc<Pack>], id: &str) -> Option<usize> {
    listed_pack_of(listed, packs, id, |_| true)
}

/// [`listed_pack`], where the newest is the newest of those that are `offered`, if any is.
pub fn listed_pack_of(listed: &[PackRef], packs: &[Arc<Pack>], id: &str, offered: impl Fn(&Pack) -> bool) -> Option<usize> {
    let listed = listed.iter().find(|r| r.id.as_str() == id);
    let versions = packs.iter().enumerate().filter(|(_, p)| p.manifest().id.as_str() == id);
    let exact = versions.clone().find(|(_, p)| listed.is_some_and(|r| is(r, p)));
    exact.or_else(|| versions.max_by_key(|(_, p)| (offered(p), p.manifest().version, p.content_hash()))).map(|(i, _)| i)
}

/// What a list of `map` drawn in `look` says of the packs `used` (indexes in `packs`) that were asked for its symbols by slot or
/// its text styles, or for a title's border, in another version than the map lists: once for each. The one that holds the map's own look is
/// [`notice`]'s to say.
pub(super) fn used_notices(map: &Map, packs: &[Arc<Pack>], look: &Look, used: impl IntoIterator<Item = usize>) -> BTreeSet<Notice> {
    let own = find(map, packs).filter(|(own, _)| *own == look).map(|(_, p)| p);
    let used = used.into_iter().filter_map(|i| packs.get(i)).filter(|p| !own.is_some_and(|own| std::ptr::eq(own, &***p)));
    used.filter_map(|p| {
        let listed = map.packs().iter().find(|r| r.id.as_str() == p.manifest().id.as_str()).filter(|r| !is(r, p))?;
        Some(Notice::OtherPackVersion { pack: p.manifest().name.clone(), named: Content::of_ref(listed), drawn: Content::of(p) })
    })
    .collect()
}

/// What a list of `map` drawn in `look` says of the packs `drawn` (indexes in `packs`) that gave it symbols it names by their
/// drawing from another version of them: once for each version named. That the drawing is the same is the pack's own word,
/// which nobody here can check. [`notice`] says it of the version the map's own look is named from.
pub(super) fn pinned_notices(map: &Map, packs: &[Arc<Pack>], look: &Look, drawn: &BTreeSet<(usize, Content)>) -> BTreeSet<Notice> {
    let own = find(map, packs).filter(|(own, _)| *own == look).map(|(_, p)| p);
    let listed = own.and_then(|p| map.packs().iter().find(|r| r.id.as_str() == p.manifest().id.as_str())).map(Content::of_ref);
    let told = |p: &Pack, named: &Content| own.is_some_and(|own| std::ptr::eq(own, p)) && listed == Some(*named);
    let packs = drawn.iter().filter_map(|(i, named)| Some((packs.get(*i)?, named)));
    packs
        .filter(|(p, named)| !told(p, named))
        .map(|(p, named)| Notice::OtherPackVersion { pack: p.manifest().name.clone(), named: *named, drawn: Content::of(p) })
        .collect()
}

/// What the pack `id`, made by others, calls itself, where the map has that.
pub(super) fn name_of<'m>(map: &'m Map, id: &RefId) -> Option<&'m str> {
    map.packs().iter().find(|r| r.id == *id).and_then(|r| r.name.as_deref())
}

/// What a list of `map` drawn in `look` says of the look the map names.
pub(super) fn notice(map: &Map, packs: &[Arc<Pack>], look: &Look) -> Option<Notice> {
    let grid = (map.look().overrides.grid_opacity.is_some() && !super::grid::drawn(map)).then_some(Notice::LookOverridesNotDrawn);
    if LookGroup::ALL.iter().all(|&g| map.look().group(g).is_none()) {
        return grid;
    }
    match find(map, packs) {
        Some((own, pack)) if own == look => {
            let m = pack.manifest();
            let listed = map.packs().iter().find(|r| r.id.as_str() == m.id.as_str())?;
            match is(listed, pack) {
                false => Some(Notice::OtherLookVersion { look: look.name.clone(), named: Content::of_ref(listed), drawn: Content::of(pack) }),
                true => grid,
            }
        }
        _ => {
            let named = map.look().uniform_look().map(|i| super::with_its_name(name_of(map, &i.pack), &format!("{}/{}", i.pack.as_str(), i.id.as_str())));
            Some(Notice::OtherLook { named, drawn: look.name.clone() })
        }
    }
}

/// The colour the map's own changes `own` give `role`, if any.
pub(super) fn own_colour(own: &LookOverrides, role: PaintRole) -> Option<Colour> {
    let [r, g, b, a] = own.colours.iter().find(|c| c.role.as_str() == role.as_str())?.rgba;
    Some(Colour([r, g, b, if role.may_be_translucent() { a } else { u8::MAX }]))
}

/// The colour a line's own `style` gives its fill or ink in `layer`, if any: opaque, as the layer's are.
pub(super) fn line_colour(style: &StyleOverrides, layer: CoreKind, role: Role) -> Option<Colour> {
    let of = layer_role(layer, role)?;
    let [r, g, b, _] = style.colours.iter().find(|c| c.role.as_str() == of.as_str())?.rgba;
    Some(Colour([r, g, b, u8::MAX]))
}

/// The core layer that holds the object `id`.
fn layer_of(map: &Map, id: ObjectId) -> Option<CoreKind> {
    Some(map.layers().iter().find(|c| c.nodes.iter().any(|n| n.objects().contains(&id)))?.kind)
}

/// Whether `id` is a road, a river or a lake (an area painted in a Water layer): what is painted in its layer's colours and
/// may have its own ([`line_roles`]).
pub fn is_line_or_lake(map: &Map, id: ObjectId) -> bool {
    match map.object(id).map(|o| o.payload()) {
        Some(Payload::Line(_)) => true,
        Some(Payload::Painted { kind: PaintedKind::Region, .. }) => matches!(layer_of(map, id), Some(CoreKind::WorldWater | CoreKind::CityWater)),
        _ => false,
    }
}

/// The colour roles the road, river or lake `id` of `map` is painted in, as [`super::symbol_roles`] gives a symbol's, each with
/// what `map` or its look paints it: what its layer's fill and ink stand for (a road's surface and its edges and dashes, a
/// river's water and its banks). A road that may cross water has both, whatever its band is drawn with: a bridge's deck is its
/// surface and the parapets its lines. `None` for anything else.
pub fn line_roles(look: &Look, map: &Map, id: ObjectId) -> Option<Vec<SymbolRole>> {
    let content = map.object(id)?.content();
    let layer = layer_of(map, id)?;
    let shape = match &content.payload {
        Payload::Line(line) => Some(&line.shape),
        _ if is_line_or_lake(map, id) => None,
        _ => return None,
    };
    let (fill, ink) = match shape {
        None => (true, false),
        Some(LineShape::River { .. }) => (true, true),
        Some(LineShape::Route { class, style, .. }) => {
            let bridged = if layer.map_kind() == MapKind::City { super::bridges::is_street(*class) } else { super::crossings::is_road(*class) };
            (bridged || style.fill_mu > 0.0, bridged || style.casing_mu > style.fill_mu || style.dash.is_some())
        }
    };
    let drawn = [(Role::Fill, fill), (Role::Ink, ink)].into_iter().filter(|(_, drawn)| *drawn);
    let roles = drawn
        .filter_map(|(role, _)| {
            let shown = layer_colour(look, &map.look().overrides, layer, role).unwrap_or_else(|| Notice::fallback_for(layer, role));
            Some(SymbolRole {
                role: layer_role(layer, role)?,
                look: Some(crate::list::Paint::Solid(shown)),
                own: line_colour(&content.style, layer, role),
                drawn: crate::pack::PartKind::Fill,
                main: false,
            })
        })
        .collect();
    Some(roles)
}

/// The colour role a layer's fill or ink stands for, which a map's own colour of that role paints.
pub fn layer_role(layer: CoreKind, role: Role) -> Option<PaintRole> {
    use CoreKind as K;
    Some(match (layer, role) {
        (K::WorldWater, Role::Ink) => PaintRole::WaterInk,
        (_, Role::Ink) => PaintRole::Ink,
        (K::WorldPaper | K::WorldPlaces, Role::Fill) => PaintRole::Paper,
        (K::WorldLand | K::CityPaper | K::CityGround, Role::Fill) => PaintRole::Ground,
        (K::WorldWater, Role::Fill) => PaintRole::Sea,
        (K::WorldTerrain, Role::Fill) => PaintRole::Shade,
        (K::CityWater, Role::Fill) => PaintRole::Water,
        (K::CityStreets, Role::Fill) => PaintRole::Street,
        (K::CityWalls, Role::Fill) => PaintRole::Landmark,
        (K::CityBuildings, Role::Fill) => PaintRole::RoofTile,
        (K::BattleFloors, Role::Fill) => PaintRole::Floor,
        (K::BattleWalls, Role::Fill) => PaintRole::Wall,
        _ => return None,
    })
}

/// The colour a layer's fill or ink is drawn in on a map with the changes `own`: its own, else the
/// look's.
pub fn layer_colour(look: &Look, own: &LookOverrides, layer: CoreKind, role: Role) -> Option<Colour> {
    let style = || fantasymapcraft_pack::StyleKey::new(layer.id()).ok().and_then(|k| look.styles.get(&k));
    layer_role(layer, role).and_then(|r| own_colour(own, r)).or_else(|| {
        style().and_then(|s| match role {
            Role::Fill => s.fill,
            Role::Ink => s.ink,
        })
    })
}

/// `palette` with the map's own changes `own` over it, for roles `mode` has.
pub(super) fn painted<'p>(palette: Option<&'p Palette>, mode: Mode, own: &LookOverrides) -> Option<Cow<'p, Palette>> {
    let changes: Vec<(PaintRole, Colour)> = mode.roles().iter().filter_map(|&r| own_colour(own, r).map(|c| (r, c))).collect();
    if changes.is_empty() {
        return palette.map(Cow::Borrowed);
    }
    let mut out = match palette {
        Some(p) => p.clone(),
        None => Palette { id: ItemId::new("own").ok()?, name: "Own colours".to_owned(), mode, roles: Default::default(), print: Default::default() },
    };
    for (role, colour) in changes {
        out.roles.insert(role, Paint::Colour(colour));
        // The grey it prints in; a pattern belonged to the look's paint.
        let [r, g, b, _] = colour.0.map(u32::from);
        let grey = u8::try_from((r * 54 + g * 183 + b * 19) / 256).unwrap_or(u8::MAX);
        out.print.insert(role, PrintPaint { grey, pattern: None });
    }
    Some(Cow::Owned(out))
}

/// One of the colours a map is drawn in ([`map_colours`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapColour {
    pub role: PaintRole,
    /// What the look paints it in, a pattern in its print grey; `None` when only the map does.
    pub look: Option<Colour>,
    /// The map's own colour for it, which wins.
    pub own: Option<Colour>,
}

impl MapColour {
    /// The colour it is drawn in.
    pub fn shown(&self) -> Option<Colour> {
        self.own.or(self.look)
    }
}

/// The balanced mix (#787, D251): twelve colours that sit well together on paper, offered beside
/// the map's own in every palette. Even steps of lightness and a muted chroma in Oklch, so none
/// shouts over the rest; brick to chalk, by hue.
pub const BALANCED_MIX: [(&str, [u8; 3]); 12] = [
    ("Brick", [0x98, 0x48, 0x39]),
    ("Rust", [0xb4, 0x6b, 0x40]),
    ("Ochre", [0xca, 0x9c, 0x4e]),
    ("Straw", [0xdd, 0xca, 0x8e]),
    ("Moss", [0x6d, 0x7c, 0x49]),
    ("Pine", [0x37, 0x56, 0x3d]),
    ("Verdigris", [0x62, 0x98, 0x8d]),
    ("Slate blue", [0x48, 0x6d, 0x8c]),
    ("Plum", [0x70, 0x41, 0x5c]),
    ("Rose", [0xc6, 0x8d, 0x90]),
    ("Stone", [0x97, 0x91, 0x88]),
    ("Chalk", [0xef, 0xeb, 0xe0]),
];

/// The colours a map drawn in `look` with the changes `own` is painted in, in the mode's role
/// order: each role the look's palette paints, or one of its layers stands for, or the map changes.
pub fn map_colours(packs: &[Arc<Pack>], look: &Look, own: &LookOverrides) -> Vec<MapColour> {
    let none = LookOverrides::default();
    let palette = look_palette(packs, look, &none);
    let layer = |role| {
        let of =
            |r| CoreKind::ALL.iter().filter(move |&&k| layer_role(k, r) == Some(role)).find_map(move |&k| layer_colour(look, &LookOverrides::default(), k, r));
        of(Role::Fill).or_else(|| of(Role::Ink))
    };
    look.mode
        .roles()
        .iter()
        .map(|&role| MapColour {
            role,
            look: palette.as_deref().and_then(|p| super::biomes::painted_by(p, role)).map(|(c, _)| c).or_else(|| layer(role)),
            own: own_colour(own, role),
        })
        .filter(|c| c.shown().is_some())
        .collect()
}

/// The palette a map drawn in `look` with the changes `own` is painted from: the one the loaded
/// pack holding `look` gives it, with `own` over it. `None` for a look without one, unchanged.
pub fn look_palette<'p>(packs: &'p [Arc<Pack>], look: &Look, own: &LookOverrides) -> Option<Cow<'p, Palette>> {
    painted(look_pack(None, packs, look).and_then(|i| packs.get(i)).and_then(|p| p.look_palette(look)), look.mode, own)
}

/// The palette placed symbols of `map` drawn in `look` are painted from, as a build of the map's
/// list takes it: the look's, from the pack that holds it as the map finds it, with the map's
/// own colour changes. Picking orders symbols by it as the list draws them.
pub fn map_palette<'p>(map: &Map, packs: &'p [Arc<Pack>], look: &Look) -> Option<Cow<'p, Palette>> {
    let own = look_pack(Some(map), packs, look).and_then(|i| packs.get(i));
    painted(own.and_then(|p| p.look_palette(look)), look.mode, &map.look().overrides)
}

/// The packs (their indexes in `packs`) asked in turn for a symbol slot `map` names, drawn in `look`: the
/// look's own ([`look_pack`]) unless the map says that it has no symbols, then those the map names to fill it
/// ([`fantasymapcraft_doc::MapLook::filled_from`]), each as the map gets it, up to the first that is
/// not here (see the [module](self) docs). A map that names none asks every pack of ours, in their order; no map, every one.
pub fn pack_order(map: Option<&Map>, packs: &[Arc<Pack>], look: Option<&Look>) -> Vec<usize> {
    asked(map, packs, look, LookGroup::Symbols).order
}

/// The look `item` of the loaded pack `pack` as a map of `mode` names it when it is given it: without the group `symbols` where
/// the pack has no symbol for that mode, and without `text` where it has no text style. So a program that has not the pack knows
/// that no symbol, or no letters, are missing with it.
pub fn look_given(item: PackItemRef, pack: &Pack, mode: Mode) -> MapLook {
    let mut look = MapLook::uniform(item);
    if !pack.symbols().any(|s| s.mode() == mode) {
        look.symbols = None;
    }
    if !pack.themes().any(|t| t.modes.contains(&mode) && !t.texts.is_empty()) {
        look.text = None;
    }
    look
}

/// The packs asked for a slot or a text style in turn, and the one the search ends at for want of it.
#[derive(Clone, Debug, Default)]
pub(super) struct Asked {
    /// In their turn.
    pub(super) order: Vec<usize>,
    /// The first pack that would be asked and is not here, or is in an older version only. What none of `order` has may be its.
    pub(super) gap: Option<Gap>,
}

impl Asked {
    /// Whether `pack`, one of `packs`, is asked.
    pub(super) fn asks(&self, packs: &[Arc<Pack>], pack: &Arc<Pack>) -> bool {
        self.order.iter().filter_map(|&i| packs.get(i)).any(|p| Arc::ptr_eq(p, pack))
    }

    /// Adds to `packs` those asked for what the pack `found` gave, or none of them did: it, and each one asked before it.
    pub(super) fn add_asked(&self, packs: &mut BTreeSet<usize>, found: Option<usize>) {
        let asked = found.and_then(|p| self.order.iter().position(|&i| i == p)).map_or(self.order.len(), |turn| turn + 1);
        // They are added in their turn, so where the last of them is, they all are.
        if asked.checked_sub(1).and_then(|last| self.order.get(last)).is_some_and(|last| !packs.contains(last)) {
            packs.extend(self.order.iter().take(asked).copied());
        }
    }
}

/// A pack `map` names whose very content is not here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Gap {
    pub(super) id: RefId,
    /// As the map lists it; `None` for a look's pack a map from development does not list.
    pub(super) listed: Option<PackRef>,
}

/// [`pack_order`] for the symbols, or for the text styles as `group` says, with what ends it.
pub(super) fn asked(map: Option<&Map>, packs: &[Arc<Pack>], look: Option<&Look>, group: LookGroup) -> Asked {
    // The one look the map names, which it may say has none of them.
    let named = map.and_then(|m| m.look().uniform_look());
    let has = named.is_none() || map.is_some_and(|m| m.look().group(group).is_some());
    let own = look.filter(|_| has).and_then(|l| look_pack(map, packs, l));
    let Some(map) = map else {
        let rest = (0..packs.len()).filter(|&i| Some(i) != own);
        return Asked { order: own.into_iter().chain(rest).collect(), gap: None };
    };
    let gap = |id: &RefId| Some(Gap { id: id.clone(), listed: map.packs().iter().find(|r| r.id == *id).cloned() });
    // An older version than the map names may lack what that one had.
    let older = |i: usize| {
        let m = packs.get(i)?.manifest();
        map.packs().iter().find(|r| r.id.as_str() == m.id.as_str() && r.version > m.version).map(|r| r.id.clone())
    };
    // Its look is not here, so neither is the pack that was asked first.
    if let Some(named) = named.filter(|_| has && find(map, packs).is_none()) {
        return Asked { order: Vec::new(), gap: gap(&named.pack) };
    }
    let mut asked = Asked { order: own.into_iter().collect(), gap: None };
    if let Some(id) = own.and_then(older) {
        asked.gap = gap(&id);
        return asked;
    }
    let filled = map.look().filled_from.as_slice();
    if filled.is_empty() {
        let copy = |p: &Pack| map.packs().iter().any(|r| r.id.as_str() == p.manifest().id.as_str() && r.version == p.manifest().version && !is(r, p));
        asked.order.extend((0..packs.len()).filter(|&i| Some(i) != own && packs.get(i).is_some_and(|p| p.is_ours() && !copy(p))));
    }
    for id in filled {
        let Some(i) = stands_for(map.packs(), packs, id.as_str()) else {
            asked.gap = gap(id);
            break;
        };
        if !asked.order.contains(&i) {
            asked.order.push(i);
        }
        if older(i).is_some() {
            asked.gap = gap(id);
            break;
        }
    }
    asked
}

/// The packs of [`pack_order`], in that order: the ones `map`, drawn in `look`, draws its slots from.
pub fn map_packs(map: &Map, packs: &[Arc<Pack>], look: Option<&Look>) -> Vec<Arc<Pack>> {
    asked_packs(map, packs, look, LookGroup::Symbols)
}

/// As [`map_packs`], the packs `map`, drawn in `look`, takes its text styles from.
pub fn map_text_packs(map: &Map, packs: &[Arc<Pack>], look: Option<&Look>) -> Vec<Arc<Pack>> {
    asked_packs(map, packs, look, LookGroup::Text)
}

fn asked_packs(map: &Map, packs: &[Arc<Pack>], look: Option<&Look>, group: LookGroup) -> Vec<Arc<Pack>> {
    asked(Some(map), packs, look, group).order.into_iter().filter_map(|i| packs.get(i).cloned()).collect()
}

/// The loaded pack that holds `look`: whose symbols fill the map's slots first, and whose palette
/// and theme paint it. Two versions of a pack may hold the same look beside other symbols: the one
/// `map`'s own look is found in comes first, then the one `look` is borrowed from, then the first
/// with an equal look.
pub(super) fn look_pack<'p>(map: Option<&Map>, packs: &'p [Arc<Pack>], look: &Look) -> Option<usize> {
    let own = map.and_then(|m| find(m, packs)).filter(|(l, _)| *l == look).map(|(_, p)| p);
    let held = |p: &'p Pack| p.look(&look.id);
    packs
        .iter()
        .position(|p| own.is_some_and(|own| std::ptr::eq(own, &**p)))
        .or_else(|| packs.iter().position(|p| held(p).is_some_and(|l| std::ptr::eq(l, look))))
        .or_else(|| packs.iter().position(|p| held(p) == Some(look)))
}
