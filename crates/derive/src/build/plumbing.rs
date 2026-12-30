//! The plumbing the builder's payload modules share: work counting, outline scans, colours and
//! small geometry helpers (moved unchanged from `build.rs`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::{Mu, ObjectId};
use fantasymapcraft_brush_model::Outline;
use fantasymapcraft_doc::{CoreKind, LookOverrides, Map, MapKind, PayloadKind};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::{BrushRefusal, Colour, Look, Mode, Pack, Palette, StyleKey};

use super::{Notice, Role};
use crate::list::{Defs, Item, MAX_ITEMS, Opacity, Paint, items_bytes};
use crate::painted::Brushes;
use crate::{DeriveError, Work};

pub(super) fn mode_of(kind: MapKind) -> Mode {
    match kind {
        MapKind::World => Mode::World,
        MapKind::City => Mode::City,
        MapKind::Battle => Mode::Battle,
    }
}

pub(super) fn steps(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// The rectangle `r` as a region.
pub(super) fn rect_region(map: &Map, r: GridRect) -> Result<MultiPolygon, DeriveError> {
    let (a, b) = (r.min(), r.max());
    let ring = Ring::new([a, GridPoint::new(b.x, a.y), b, GridPoint::new(a.x, b.y)], &map.meta().limits)?;
    Ok(MultiPolygon::new([Polygon::new(ring, [])]))
}

/// The most vertices scanned between two charges (and so between two cancellation checks).
const CHUNK: usize = 4096;

/// The bounds of every ring of `region`, holes included. `geom` does not
/// require holes to lie inside their outer ring, and the region is where the winding number is
/// non-zero, so a hole outside its outer ring is filled area the outer ring's bounds miss.
///
/// Charges as it goes: a step per polygon and per ring before reading it, and a step per vertex
/// before each chunk of at most [`CHUNK`] vertices.
pub(super) fn scan(region: &MultiPolygon, work: &mut Work<'_>) -> Result<Option<GridRect>, DeriveError> {
    let mut bounds: Option<GridRect> = None;
    for polygon in region.polygons() {
        work.spend(1)?;
        for ring in polygon.rings() {
            work.spend(1)?;
            for chunk in ring.points().chunks(CHUNK) {
                work.spend(steps(chunk.len()))?;
                bounds = GridRect::bounding(bounds.iter().flat_map(|b| [b.min(), b.max()]).chain(chunk.iter().copied()));
            }
        }
    }
    Ok(bounds)
}

/// [`scan`] of a stored outline, read from its chunks: the same charges (a step per polygon and
/// per ring before reading it, and a step per vertex before each chunk, at most
/// `brush-model`'s `CHUNK_WINDOW`, so at most [`CHUNK`]).
pub(super) fn scan_outline(outline: &Outline, work: &mut Work<'_>) -> Result<Option<GridRect>, DeriveError> {
    let mut bounds: Option<GridRect> = None;
    for polygon in outline.polygons() {
        work.spend(1)?;
        for ring in polygon.rings() {
            work.spend(1)?;
            for chunk in ring.chunks() {
                work.spend(steps(chunk.points().len()))?;
                bounds = GridRect::bounding(bounds.iter().flat_map(|b| [b.min(), b.max()]).chain(chunk.points().iter().copied()));
            }
        }
    }
    Ok(bounds)
}

/// A stored outline as one region to draw: a copy, since the document holds it in chunks (plan
/// P1b O3), made after [`scan_outline`] charged its vertices; cancellation is checked before each
/// ring.
pub(super) fn drawn_outline(outline: &Outline, work: &Work<'_>) -> Result<Arc<MultiPolygon>, DeriveError> {
    outline_region(outline, &|| work.check())
}

/// [`drawn_outline`], seeing `check` (a cancel) before each ring.
pub(super) fn outline_region(outline: &Outline, check: &dyn Fn() -> Result<(), DeriveError>) -> Result<Arc<MultiPolygon>, DeriveError> {
    let mut polygons = Vec::with_capacity(outline.polygons().len());
    for polygon in outline.polygons() {
        check()?;
        // Every stored ring was canonical, so none is dropped.
        let Some(outer) = polygon.outer().to_ring() else { continue };
        let mut holes = Vec::with_capacity(polygon.holes().len());
        for hole in polygon.holes() {
            check()?;
            holes.extend(hole.to_ring());
        }
        polygons.push(Polygon::new(outer, holes));
    }
    Ok(Arc::new(MultiPolygon::new(polygons)))
}

pub(super) struct Colours<'a> {
    pub(super) look: &'a Look,
    /// The map's own changes on top of it.
    pub(super) own: &'a LookOverrides,
    pub(super) notices: BTreeSet<Notice>,
}

impl Colours<'_> {
    pub(super) fn style(&self, layer: CoreKind) -> Option<&fantasymapcraft_pack::Style> {
        StyleKey::new(layer.id()).ok().and_then(|k| self.look.styles.get(&k))
    }

    /// The colour the map or its look gives a layer's fill or ink.
    pub(super) fn colour(&self, layer: CoreKind, role: Role) -> Option<Colour> {
        super::looks::layer_colour(self.look, self.own, layer, role)
    }

    pub(super) fn fill(&mut self, layer: CoreKind) -> Colour {
        self.role(layer, Role::Fill)
    }

    /// What the line `id` of `layer` is painted in: its own colour ([`super::line_roles`]), else the layer's.
    pub(super) fn line(&mut self, map: &Map, id: ObjectId, layer: CoreKind, role: Role) -> Colour {
        let own = map.object(id).and_then(|o| super::looks::line_colour(&o.content().style, layer, role));
        own.unwrap_or_else(|| self.role(layer, role))
    }

    pub(super) fn role(&mut self, layer: CoreKind, role: Role) -> Colour {
        match self.colour(layer, role) {
            Some(c) => c,
            None => {
                self.notices.insert(Notice::MissingRole { layer, role });
                Notice::fallback_for(layer, role)
            }
        }
    }
}

/// The water layer of a map kind: whose ink the water lines are drawn in.
pub(super) fn water_layer(kind: MapKind) -> Option<CoreKind> {
    match kind {
        MapKind::World => Some(CoreKind::WorldWater),
        MapKind::City => Some(CoreKind::CityWater),
        MapKind::Battle => None,
    }
}

/// `colour` at `tone` (0 to 1) of its opacity.
pub(super) fn toned(colour: Colour, tone: f64) -> Colour {
    let [r, g, b, a] = colour.0;
    // Within 0 to 255: tone is 0 to 1.
    Colour([r, g, b, (f64::from(a) * tone.clamp(0.0, 1.0)).round() as u8])
}

pub(super) fn grown(r: GridRect, by: i64) -> GridRect {
    let (lo, hi) = (r.min(), r.max());
    GridRect::new(GridPoint::new(lo.x.saturating_sub(by), lo.y.saturating_sub(by)), GridPoint::new(hi.x.saturating_add(by), hi.y.saturating_add(by)))
}

/// The bounds of every ring of `region`, holes included (see [`scan`]).
pub(super) fn ring_bounds(region: &MultiPolygon) -> Option<GridRect> {
    region.rings().map(Ring::bounds).reduce(GridRect::union)
}

/// The vertices of `region`, as a work count.
pub(super) fn vertices(region: &MultiPolygon) -> u64 {
    steps(region.rings().map(|r| r.points().len()).sum())
}

pub(super) fn group(layer: CoreKind, object: ObjectId, consequence: bool, items: Vec<Item>) -> Item {
    Item::Group { layer, object: Some(object), consequence, opacity: Opacity::OPAQUE, clip: None, items }
}

/// What one build reads and does not change: the state the payload modules draw against.
pub(super) struct Cx<'a, 'b> {
    pub(super) map: &'a Map,
    pub(super) brushes: Option<&'a Brushes<'b>>,
    pub(super) region: GridRect,
    pub(super) limits: fantasymapcraft_base::Limits,
    pub(super) min_feature: Mu,
    pub(super) paper_seed: fantasymapcraft_base::Seed,
    /// The loaded packs, in order: where placed symbols resolve.
    pub(super) packs: &'a [Arc<Pack>],
    /// Which of them are asked for a slot, in turn ([`super::pack_order`]), and for a text style.
    pub(super) symbols: &'a super::looks::Asked,
    pub(super) texts: &'a super::looks::Asked,
    /// The look's palette, from the loaded pack that holds the look: placed symbols' paints.
    pub(super) palette: Option<&'a Palette>,
    /// The look's theme, with the loaded pack that holds the look: where labels' styles resolve
    /// first (R5 TE2).
    pub(super) look_theme: Option<(&'a fantasymapcraft_pack::Theme, &'a Arc<Pack>)>,
    /// The faces labels may be drawn in (R5 TE2).
    pub(super) fonts: &'a super::labels::Fonts,
    /// The workers the paper sheet is made on (R5 PA2).
    pub(super) workers: &'a dyn fantasymapcraft_base::Parallel,
    /// Whether coast treatments are drawn (not left out with [`super::LeaveOut`]): river mouths
    /// cut their ripples and hatching, so reach as far as they do.
    pub(super) coast_treatments: bool,
    /// What this build leaves out (coast treatments and/or specific objects).
    pub(super) leave: &'a super::LeaveOut,
    /// Coast treatments given ahead, taken where they were made from what this build would make
    /// them from ([`super::coast::GivenCoast`]).
    pub(super) given: Option<&'a super::coast::GivenCoasts>,
    /// Lands given to a painted list (#328), taken where their keys are this build's
    /// (`build/given.rs`).
    pub(super) lands: Option<&'a super::given::GivenLands>,
    /// A host's list ([`super::build_host_list`]): no edge or coast treatment is worked out.
    pub(super) host: bool,
    /// What a painted list works lands out at: the given lands' settings, else
    /// `LandSettings::painted`.
    pub(super) settings: super::given::LandSettings,
}

/// The objects of `map` that are shown: their core layer, their user layer and every group that holds
/// them visible and not at 0 % opacity. Worked out once a build, the first time it is asked
/// ([`Notes::is_shown`]), charging `work` for each layer's nodes and objects and each node's walk
/// up its groups as it goes, so a cancel or an exhausted budget stops it part way.
fn shown_objects(map: &Map, work: &mut Work<'_>) -> Result<BTreeSet<ObjectId>, DeriveError> {
    let mut shown = BTreeSet::new();
    for core in map.layers().iter().filter(|c| c.visible) {
        let objects: usize = core.nodes.iter().map(|n| n.objects().len()).sum();
        work.spend(steps(core.nodes.len()).saturating_add(steps(objects)))?;
        let by_id: BTreeMap<_, _> = core.nodes.iter().map(|n| (n.id, n)).collect();
        for node in &core.nodes {
            let mut at = Some(node);
            let mut seen = 0usize;
            let visible = loop {
                let Some(n) = at else { break true };
                // Each step up the groups is charged before it is taken.
                work.spend(steps(1))?;
                // A parent chain longer than the nodes there are is a loop: not shown.
                seen += 1;
                if !n.visible || n.opacity == 0 || seen > core.nodes.len() {
                    break false;
                }
                at = n.parent.and_then(|p| by_id.get(&p).copied());
            };
            if visible {
                shown.extend(node.objects().iter().copied());
            }
        }
    }
    Ok(shown)
}

impl Cx<'_, '_> {
    /// Whether object `id` is left out of this build ([`super::LeaveOut`]).
    pub(super) fn leaves_out(&self, id: ObjectId) -> bool {
        self.leave.contains(id)
    }

    /// Whether what lies within `bounds` is worked out: when it may show in the region, and always
    /// in a build of the whole map, which so reports whatever cannot be drawn, off the page too.
    pub(super) fn may_show(&self, bounds: &GridRect) -> bool {
        let page = self.map.meta().extent;
        bounds.intersects(&self.region) || (self.region.contains(page.min()) && self.region.contains(page.max()))
    }
}

/// What one build collects as it goes, for the notices and the item budget.
pub(super) struct Notes<'a> {
    pub(super) colours: Colours<'a>,
    /// Brushes no loaded pack holds at the version named (`id version`).
    pub(super) missing: BTreeSet<String>,
    /// Brushes the candidate packs define differently (`id version`), and those packs as shown.
    pub(super) conflicting: BTreeMap<String, String>,
    /// Per layer: how many objects were drawn plain, and the first reason.
    pub(super) simplified: BTreeMap<CoreKind, (u64, String)>,
    /// Per layer: how many mark groups could not be drawn at all, and the first reason.
    pub(super) refused: BTreeMap<CoreKind, (u64, String)>,
    /// Per layer: how many land areas' coast treatments were left out (given as refused, or not
    /// drawable from what was given), and the first reason (`build/coast.rs`'s "only what is
    /// given").
    pub(super) coast_left_out: BTreeMap<CoreKind, (u64, String)>,
    /// Per core layer, the land areas a list of only given treatments leaves out near the edge
    /// of the map's limits.
    pub(super) coast_near_limits: BTreeMap<CoreKind, u64>,
    /// Bytes of the treatments the list keeps so far, which the next one's working memory has
    /// left out of [`super::LandSettings::coast_bytes`] ([`super::regions::Metered::within`]).
    pub(super) treated_bytes: u64,
    pub(super) not_drawn: BTreeMap<(CoreKind, PayloadKind), u64>,
    /// Objects left out for want of room to draw them in ([`Work::leaving_out`]).
    pub(super) no_room: BTreeMap<(CoreKind, PayloadKind), u64>,
    pub(super) item_count: u64,
    /// What the list's items refer to: the paper's clip, placed symbols.
    pub(super) defs: Defs,
    /// Placed symbols' shared definitions, paints and reports.
    pub(super) instances: super::instances::State,
    /// The land rivers and realms are drawn against, once worked out (R5 LI3).
    pub(super) land: super::land::State,
    /// Rivers and routes: rivers built, the coast's cut, reports (R5 LI3).
    pub(super) lines: super::lines::State,
    /// Realms: borders gathered, reports (R5 LI3).
    pub(super) realms: super::realms::State,
    /// Biomes: reports (R5 BI1).
    pub(super) biomes: super::biomes::State,
    pub(super) surfaces: super::surfaces::State,
    /// Bridges: the town's water, once worked out (R6 C8).
    pub(super) bridges: super::bridges::State,
    /// World roads' crossings: the rivers as one water, once worked out.
    pub(super) crossings: super::crossings::State,
    /// Per layer: how many places where a street meets water have no bridge, and the first reason.
    pub(super) no_bridge: BTreeMap<CoreKind, (u64, super::NoBridgeWhy)>,
    /// What a key of places does not show as asked (R6 C8).
    pub(super) key: BTreeSet<super::PlaceKeyWhy>,
    /// Per layer: how many labels' pointer lines could not be worked out, and the first reason.
    pub(super) no_pointer: BTreeMap<CoreKind, (u64, String)>,
    /// The key of places drawn (the lowest id's), once looked up: `Some(None)` when the map has none.
    pub(super) the_key: Option<Option<ObjectId>>,
    /// Keys of places past the first, not drawn.
    pub(super) second_keys: u64,
    /// The objects shown, once worked out ([`Notes::is_shown`]).
    pub(super) shown: Option<BTreeSet<ObjectId>>,
    /// The pieces of rock that are shown, once an outcrop asked what touches it.
    pub(super) rocks: Option<Arc<super::battle_outdoors::Rocks>>,
    /// The water that runs through the rock, once a piece of rock asked for it.
    pub(super) waters: Option<Arc<super::battle_outdoors::Waters>>,
    /// The shapes that colour the ground under symbols, once listed (R5 BI1b).
    pub(super) ground: super::ground::State,
    /// Labels: styles resolved, reports (R5 TE2).
    pub(super) labels: super::labels::State,
    /// Road junctions: the current core layer's joins and dash cuts, reports (R5 LI5b).
    pub(super) junctions: super::junctions::State,
    /// Per land given anything (#328): whether its given edge and set were taken.
    pub(super) lands_used: BTreeMap<ObjectId, super::given::LandUse>,
}

impl Notes<'_> {
    /// Whether object `id` of `map` is shown: its core layer, its user layer and every group that
    /// holds it are visible and not at 0 % opacity. The first call works out every object's answer
    /// for the build, charging `work`; the others look it up.
    pub(super) fn is_shown(&mut self, map: &Map, work: &mut Work<'_>, id: ObjectId) -> Result<bool, DeriveError> {
        if self.shown.is_none() {
            self.shown = Some(shown_objects(map, work)?);
        }
        Ok(self.shown.as_ref().is_some_and(|s| s.contains(&id)))
    }
}

impl<'a> Notes<'a> {
    /// Nothing noted yet, for a build in `look` with the map's own changes `own`.
    pub(super) fn new(look: &'a fantasymapcraft_pack::Look, own: &'a LookOverrides) -> Notes<'a> {
        Notes {
            colours: Colours { look, own, notices: BTreeSet::new() },
            missing: BTreeSet::new(),
            conflicting: BTreeMap::new(),
            simplified: BTreeMap::new(),
            refused: BTreeMap::new(),
            coast_left_out: BTreeMap::new(),
            coast_near_limits: BTreeMap::new(),
            treated_bytes: 0,
            not_drawn: BTreeMap::new(),
            no_room: BTreeMap::new(),
            item_count: 0,
            defs: Default::default(),
            instances: Default::default(),
            land: Default::default(),
            lines: Default::default(),
            realms: Default::default(),
            biomes: Default::default(),
            surfaces: Default::default(),
            bridges: Default::default(),
            crossings: Default::default(),
            no_bridge: BTreeMap::new(),
            key: BTreeSet::new(),
            no_pointer: BTreeMap::new(),
            the_key: None,
            second_keys: 0,
            shown: None,
            rocks: None,
            waters: None,
            ground: Default::default(),
            labels: Default::default(),
            junctions: Default::default(),
            lands_used: BTreeMap::new(),
        }
    }
}

impl Notes<'_> {
    /// Notes brushes no recipe was resolved for, by why: missing ([`Notice::UnknownBrush`]) or
    /// defined differently by the candidate packs ([`Notice::ConflictingBrush`]).
    pub(super) fn brushes_refused(&mut self, refused: &[BrushRefusal]) {
        for why in refused {
            match Notice::of_refusal(why) {
                Notice::UnknownBrush { brush } => {
                    self.missing.insert(brush);
                }
                Notice::ConflictingBrush { brush, packs } => {
                    self.conflicting.entry(brush).or_insert(packs);
                }
                _ => {}
            }
        }
    }

    /// Counts a place in `layer` where a street meets water with no bridge, for `why`.
    pub(super) fn no_bridge(&mut self, layer: CoreKind, why: super::NoBridgeWhy) {
        let entry = self.no_bridge.entry(layer).or_insert((0, why));
        entry.0 = entry.0.saturating_add(1);
    }

    pub(super) fn plain_by(&mut self, layer: CoreKind, why: String) {
        let entry = self.simplified.entry(layer).or_insert((0, why));
        entry.0 = entry.0.saturating_add(1);
    }

    /// Counts a treatment's `items` among what the list keeps. One given ahead counts too, though
    /// its host holds it: a list keeps no more of its own for it, only less room for others.
    pub(super) fn keep_treated(&mut self, items: &[Item]) {
        for item in items {
            if let Item::Path { geom, .. } = item {
                self.treated_bytes = self.treated_bytes.saturating_add(crate::list::region_bytes(geom).unwrap_or(u64::MAX));
            }
        }
    }

    pub(super) fn count_items(&mut self, n: u64, work: &mut Work<'_>) -> Result<(), DeriveError> {
        work.spend(n)?;
        self.item_count =
            self.item_count.checked_add(n).filter(|&c| c <= MAX_ITEMS).ok_or(DeriveError::TooMany { field: "display list items", max: MAX_ITEMS })?;
        Ok(())
    }
}

/// How much of a list being built was counted against the room its build was given ([`Work::hold`]).
pub(super) struct Counted {
    /// The items of the layer being drawn, its lines, casings and halos.
    layer: [usize; 4],
    defs: [usize; 3],
}

impl Counted {
    pub(super) fn new() -> Counted {
        Counted { layer: [0; 4], defs: [0; 3] }
    }

    /// Counts what was drawn since; nothing where the build has no room to keep to.
    pub(super) fn grow(&mut self, notes: &Notes<'_>, lay: &Layer, work: &mut Work<'_>) -> Result<(), DeriveError> {
        if !work.in_a_room() {
            return Ok(());
        }
        let mut made = Some(0u64);
        for (items, from) in [&lay.items, &lay.lines, &lay.casings, &lay.halos].into_iter().zip(self.layer) {
            let new = items.get(from..).unwrap_or_default();
            made = made.and_then(|made| made.checked_add(slots::<Item>(new.len())?)?.checked_add(items_bytes(new)?));
        }
        let defined: usize = notes.defs.counts().iter().zip(self.defs).map(|(now, from)| now.saturating_sub(from)).sum();
        // At once: what does not fit is not counted in part.
        work.hold(made.and_then(|made| made.checked_add(slots::<[u64; 16]>(defined)?)?.checked_add(notes.defs.bytes_from(self.defs)?)))?;
        self.layer = [&lay.items, &lay.lines, &lay.casings, &lay.halos].map(Vec::len);
        self.defs = notes.defs.counts();
        Ok(())
    }

    /// Takes the layer's items as counted, ones only moved being no new ones, and counts what was defined meanwhile, so that no
    /// object is charged for it.
    pub(super) fn moved(&mut self, notes: &Notes<'_>, lay: &Layer, work: &mut Work<'_>) -> Result<(), DeriveError> {
        self.layer = [&lay.items, &lay.lines, &lay.casings, &lay.halos].map(Vec::len);
        self.grow(notes, lay, work)
    }
}

/// Asks for the room something takes while it is made, beside what is kept of it, just before it is made: `bytes`, and what any
/// object may take. Measured (#344) with a counting allocator, on lines of up to 100 legs across the map; each asks for somewhat
/// more. A river's outline takes up to 290 bytes a point it is laid on, of which its line and its meanders decide how many; a
/// route's up to 110 bytes a map unit of its line; a realm's area and borders 2.4 KiB a point; a biome's fade 1 to 3.5 KiB a
/// point; a battle map's rooms 6 KiB a wall; the rest next to nothing. Nothing is asked of a build with no room to keep to.
pub(super) fn ask_room(work: &mut Work<'_>, bytes: impl FnOnce() -> f64) -> Result<(), DeriveError> {
    // A float cast saturates.
    if work.in_a_room() { work.has_room_for((128.0 * 1024.0 + bytes()) as u64) } else { Ok(()) }
}

/// How far a list was drawn before an object, to leave that out as if it had never been there ([`Notes::back_to`]).
pub(super) struct SoFar {
    /// The layer's items, lines, casings and halos.
    drawn: [usize; 4],
    at: [Option<usize>; 2],
    fill: Option<Paint>,
    inks: [Option<Colour>; 2],
    defs: [usize; 3],
    item_count: u64,
    treated_bytes: u64,
    notices: BTreeSet<Notice>,
    missing: BTreeSet<String>,
    conflicting: BTreeMap<String, String>,
    simplified: BTreeMap<CoreKind, (u64, String)>,
    refused: BTreeMap<CoreKind, (u64, String)>,
    coast_left_out: BTreeMap<CoreKind, (u64, String)>,
    coast_near_limits: BTreeMap<CoreKind, u64>,
    no_pointer: BTreeMap<CoreKind, (u64, String)>,
    no_bridge: BTreeMap<CoreKind, (u64, super::NoBridgeWhy)>,
    key: BTreeSet<super::PlaceKeyWhy>,
    second_keys: u64,
    not_drawn: BTreeMap<(CoreKind, PayloadKind), u64>,
    instances: super::instances::State,
    lines: super::lines::State,
    realms: super::realms::State,
    biomes: super::biomes::State,
    surfaces: super::surfaces::State,
    labels: super::labels::State,
}

impl Notes<'_> {
    /// What there is before an object is drawn into `lay`: few reports, so little to copy.
    pub(super) fn so_far(&self, lay: &Layer) -> SoFar {
        SoFar {
            drawn: [&lay.items, &lay.lines, &lay.casings, &lay.halos].map(Vec::len),
            at: [lay.casings_at, lay.halos_at],
            fill: lay.fill,
            inks: [lay.ink, lay.line_ink],
            defs: self.defs.counts(),
            item_count: self.item_count,
            treated_bytes: self.treated_bytes,
            notices: self.colours.notices.clone(),
            missing: self.missing.clone(),
            conflicting: self.conflicting.clone(),
            simplified: self.simplified.clone(),
            refused: self.refused.clone(),
            coast_left_out: self.coast_left_out.clone(),
            coast_near_limits: self.coast_near_limits.clone(),
            no_pointer: self.no_pointer.clone(),
            no_bridge: self.no_bridge.clone(),
            key: self.key.clone(),
            second_keys: self.second_keys,
            not_drawn: self.not_drawn.clone(),
            instances: self.instances.reports(),
            lines: self.lines.reports(),
            realms: self.realms.reports(),
            biomes: self.biomes.clone(),
            surfaces: self.surfaces.clone(),
            labels: self.labels.reports(),
        }
    }

    /// Back to `before` object `id` was drawn: what it drew into `lay`, defined, counted and reported is gone, and whatever is
    /// kept between objects forgets what it defined. What was only worked out stays: it is the same for the next.
    pub(super) fn back_to(&mut self, before: SoFar, lay: &mut Layer, id: ObjectId) {
        for (items, n) in [&mut lay.items, &mut lay.lines, &mut lay.casings, &mut lay.halos].into_iter().zip(before.drawn) {
            items.truncate(n);
        }
        [lay.casings_at, lay.halos_at] = before.at;
        (lay.fill, [lay.ink, lay.line_ink]) = (before.fill, before.inks);
        self.defs.back_to(before.defs);
        self.land.forget_undefined(&self.defs);
        self.instances.back_to(before.instances, &self.defs);
        self.lines.back_to(before.lines, &self.defs);
        self.realms.back_to(before.realms);
        (self.biomes, self.surfaces) = (before.biomes, before.surfaces);
        self.labels.back_to(before.labels);
        self.junctions.forget(id);
        // Water found to be none is looked for again: the reason was told of this object.
        self.bridges.forget_none();
        self.crossings.forget_none();
        (self.no_bridge, self.key, self.second_keys) = (before.no_bridge, before.key, before.second_keys);
        (self.item_count, self.treated_bytes) = (before.item_count, before.treated_bytes);
        self.colours.notices = before.notices;
        (self.missing, self.conflicting) = (before.missing, before.conflicting);
        (self.simplified, self.refused, self.no_pointer) = (before.simplified, before.refused, before.no_pointer);
        (self.coast_left_out, self.coast_near_limits, self.not_drawn) = (before.coast_left_out, before.coast_near_limits, before.not_drawn);
    }
}

/// The most `n` entries of a growing list of `T` take: up to twice their own room once grown, and what they were copied from.
fn slots<T>(n: usize) -> Option<u64> {
    u64::try_from(n).ok()?.checked_mul(3 * u64::try_from(size_of::<T>()).ok()?)
}

/// One core layer's output so far.
pub(super) struct Layer {
    pub node: fantasymapcraft_doc::LayerId,
    pub symbol_scale: f64,
    pub name_scale: f64,
    pub(super) kind: CoreKind,
    pub(super) items: Vec<Item>,
    /// The layer's consequence groups: at the bottom of its group, under all its objects.
    pub(super) lines: Vec<Item>,
    /// Resolved on first use, so a layer with nothing drawn reports no missing role.
    pub(super) fill: Option<Paint>,
    pub(super) ink: Option<Colour>,
    pub(super) line_ink: Option<Colour>,
    pub(super) water_style: Option<fantasymapcraft_pack::WaterLineStyle>,
    pub(super) water_reach: i64,
    /// The coast treatment of the layer's regions and its shallows' colour, from the style's
    /// `coast` table (D187); none without one.
    pub(super) coast: Option<(fantasymapcraft_region::CoastTreatment, Option<Colour>)>,
    /// How far the treatment's ink reaches from the coast, in quanta (0 without one).
    pub(super) coast_reach: i64,
    /// What its lands' consequence sets are made from beside their edges, when the build was
    /// given lands (#328): what a given set is checked against.
    pub(super) set: Option<super::given::SetKey>,
    /// Route casings (R5 LI3), placed together at `casings_at` in `items` (where the layer's
    /// first route is drawn), so every casing lies below every route's fill.
    pub(super) casings: Vec<Item>,
    pub(super) casings_at: Option<usize>,
    /// Label halos (R5 TE2), placed together at `halos_at` in `items` (where the layer's first
    /// label is drawn), so every halo lies below every label's glyphs.
    pub(super) halos: Vec<Item>,
    pub(super) halos_at: Option<usize>,
}
