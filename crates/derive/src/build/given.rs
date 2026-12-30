//! Lands given to a painted list (#328 PR 1): a land object's rough edge and its consequence set
//! (water line and coast treatment) worked out ahead by a host (the canvas's lanes, later), each
//! stamped with the key of what it was made from, and taken by a build only where that key equals
//! the one the build works out for the land ([`super::build_painted_list_given`]).
//!
//! **Keys.** [`EdgeKey`]: the object, its stored outline (by content: the same storage is equal
//! at once, and an outline a change left alone shares its storage), its entries' and base runs'
//! content keys (shore tips and run tables included), the brushes' inputs (the loaded packs' keys
//! and the map's pins, each sorted, without repeats: what a look's brushes resolve from,
//! independent of load order), the edge styles those resolve to, the brushes refused and why and
//! the shore tips refused and why, the edge's level of detail, the map's `Limits`, the
//! `EdgeBudget` and whether the edge is drawn rough. [`ConsequenceKey`]: the edge key and a
//! [`SetKey`], the look's water-line settings for the land's layer, its coast treatment (the
//! coast table made into `region`'s parameters, seeded with the map's seed), the `SetBudget`, the
//! most steps a treatment may take and the `Limits`.
//!
//! **One function.** [`land_keys`] works both out from a map, its packs (the [`Brushes`]) and a
//! look; a build works out the same two parts with the same two functions ([`EdgeKey::of`] over
//! [`crate::painted::edge_inputs`], and [`set_key`]), so a host and a build cannot disagree.
//!
//! **Compared whole.** Every key's equality is derived (`#[derive(PartialEq)]`) over values, not
//! digests a hand-written hash would have to keep in step: a field added to a key is compared
//! without a change anywhere, and one whose type cannot be compared does not compile. Keys are made
//! only here, with struct literals, so a new field must be given a value where keys are made. The
//! one hand-written comparison, [`ConsequenceKey::is`], destructures the key without `..`, so a
//! new field fails to compile there until it is compared. Floats compare by value: a `NaN` never
//! matches (the land is worked out again), and `-0.0` matches `0.0` (both draw the same).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::{Limits, ObjectId};
use fantasymapcraft_brush::BrushError;
use fantasymapcraft_brush_model::{ContentKey, Outline, Painted};
use fantasymapcraft_doc::{Map, PaintedKind, Payload};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Ring};
use fantasymapcraft_pack::{BrushRefusal, Look, Pack, PackKey, Style, StyleKey, WaterLineStyle};
use fantasymapcraft_region::treatment::{Again, WORTH, treat_again};
use fantasymapcraft_region::{CoastTreatment, EdgeBudget, EdgeStyles, GivenTreatment, Lod as EdgeLod, Meter, RefusedTip, SetBudget};

use super::plumbing::outline_region;
use super::regions::Metered;
use crate::painted::{Brushes, Edge, EdgeInputs, edge, edge_inputs, water};
use crate::{DeriveError, Work};

/// What a painted list works lands out at, and what keys made for it name: the edge's budget
/// and whether it is drawn rough, and the consequence set's budget and most steps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LandSettings {
    /// The budget of each land's rough edge.
    pub edge_budget: EdgeBudget,
    /// The budgets of each land's water line and coast treatment.
    pub set_budget: SetBudget,
    /// Whether edges are drawn rough; `false` draws every owner's edge smooth (its seed kept).
    pub rough: bool,
    /// The most steps one land's coast treatment may take, beside the build's own budget; past
    /// it the treatment is refused (said as drawn plainer). `u64::MAX`: no cap of its own.
    pub coast_steps: u64,
    /// The most working memory one land's coast treatment may hold, by its run's byte account
    /// (#673), with the treatments the list already keeps; past it the treatment is refused as past its steps, and said the same way. Not part
    /// of any key: a treatment within it is the same whatever it is.
    pub coast_bytes: u64,
}

impl LandSettings {
    /// What [`super::build_painted_list`] works lands out at: the default budgets, rough, no cap
    /// of its own on a treatment's steps, its working memory held to
    /// [`super::COAST_MAX_BYTES`].
    pub fn painted() -> LandSettings {
        LandSettings {
            edge_budget: EdgeBudget::default(),
            set_budget: SetBudget::default(),
            rough: true,
            coast_steps: u64::MAX,
            coast_bytes: super::COAST_MAX_BYTES,
        }
    }
}

/// What a land's brushes resolve from: the loaded packs' keys and the packs the map pins, each
/// sorted, without repeats (independent of load order; the engine's `BrushInputs` hashes the same).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrushInputs {
    loaded: Vec<PackKey>,
    pinned: Vec<PackKey>,
}

impl BrushInputs {
    pub fn of(packs: &[Arc<Pack>], pinned: &[PackKey]) -> BrushInputs {
        let mut loaded: Vec<PackKey> = packs.iter().map(|p| p.key()).collect();
        loaded.sort();
        loaded.dedup();
        let mut pinned = pinned.to_vec();
        pinned.sort();
        pinned.dedup();
        BrushInputs { loaded, pinned }
    }
}

/// A stored outline in a key: equal by content (`Outline`'s equality, the same storage at once).
/// Kept, so its storage is never another outline's while the key lives.
#[derive(Clone, PartialEq)]
struct StoredOutline(Outline);

impl std::fmt::Debug for StoredOutline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Outline({} vertices)", self.0.vertex_count())
    }
}

/// The key of a land object's rough edge (see the [module](self) docs).
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeKey {
    object: ObjectId,
    outline: StoredOutline,
    entries: Vec<ContentKey>,
    runs: Vec<ContentKey>,
    brushes: BrushInputs,
    styles: Result<EdgeStyles, BrushError>,
    refused: Vec<BrushRefusal>,
    tips: Vec<RefusedTip>,
    lod: EdgeLod,
    limits: Limits,
    budget: EdgeBudget,
    rough: bool,
}

impl EdgeKey {
    /// The key of object `id`'s edge, `painted`, drawn with `inputs` (made from `brushes` and
    /// `settings.rough`) under the map's `limits`.
    pub(crate) fn of(id: ObjectId, painted: &Painted, brushes: &Brushes<'_>, inputs: &EdgeInputs, limits: &Limits, settings: &LandSettings) -> EdgeKey {
        EdgeKey {
            object: id,
            outline: StoredOutline(painted.outline.clone()),
            entries: painted.entries.iter().map(|e| e.key()).collect(),
            runs: painted.base.iter().flat_map(|b| &b.runs).map(|r| r.key()).collect(),
            brushes: BrushInputs::of(brushes.packs, brushes.pinned),
            styles: inputs.styles.clone(),
            refused: inputs.refused.clone(),
            tips: inputs.tips.clone(),
            lod: brushes.edge_lod,
            limits: *limits,
            budget: settings.edge_budget,
            rough: settings.rough,
        }
    }

    /// The bytes of its own lists: each copy of the key has its own.
    fn list_bytes(&self) -> usize {
        size_of_val(&self.entries[..]).saturating_add(size_of_val(&self.runs[..]))
    }

    /// The land object it is the edge of.
    pub fn object(&self) -> ObjectId {
        self.object
    }
}

/// What a land's consequence set is made from beside its edge (see the [module](self) docs).
#[derive(Clone, Debug, PartialEq)]
pub struct SetKey {
    water: Option<WaterLineStyle>,
    coast: Option<CoastTreatment>,
    budget: SetBudget,
    steps: u64,
    limits: Limits,
}

impl SetKey {
    /// How far past its land's drawn coast the set draws, in quanta (its water line and its coast
    /// treatment): what a host grows a changed land by.
    pub fn reach(&self) -> i64 {
        let water = self.water.map_or(0, |w| ((w.distance + w.width) * fantasymapcraft_base::QUANTA_PER_MU as f64).ceil() as i64);
        self.coast.as_ref().map_or(0, CoastTreatment::reach).max(water)
    }
}

/// The [`SetKey`] of a land in a layer whose style in the look is `style`, on `map`: its water
/// line, and its coast table made into a treatment seeded with the map's seed (none when the table
/// cannot be made into one: the build then draws the layer without it and says so). The build
/// makes each layer's here, and so does [`land_keys`].
pub(super) fn set_key(style: Option<&Style>, map: &Map, settings: &LandSettings) -> SetKey {
    SetKey {
        water: style.and_then(|s| s.water_line),
        coast: style.and_then(|s| s.coast).and_then(|c| super::coast::flat_treatment(&c, map).ok()),
        budget: settings.set_budget,
        steps: settings.coast_steps,
        limits: map.meta().limits,
    }
}

/// The key of a land object's consequence set: its edge's key and its [`SetKey`].
#[derive(Clone, Debug, PartialEq)]
pub struct ConsequenceKey {
    edge: EdgeKey,
    set: SetKey,
}

impl ConsequenceKey {
    pub fn edge(&self) -> &EdgeKey {
        &self.edge
    }

    pub fn set(&self) -> &SetKey {
        &self.set
    }

    /// Whether it is the key of `edge` and `set`: each compared whole (no `..`, so a new field
    /// must be compared here before this compiles).
    pub(super) fn is(&self, edge: &EdgeKey, set: &SetKey) -> bool {
        let ConsequenceKey { edge: e, set: s } = self;
        e == edge && s == set
    }
}

/// Both keys of a land object ([`land_keys`]).
#[derive(Clone, Debug, PartialEq)]
pub struct LandKeys {
    pub edge: EdgeKey,
    pub consequence: ConsequenceKey,
}

/// The keys a painted list with `settings` works out for land object `id` of `map` in `look` with
/// `brushes`: what a given edge and set must carry to be taken ([module](self) docs). `None` when
/// `map` has no painted region of that id in a layer.
pub fn land_keys(map: &Map, look: &Look, brushes: &Brushes<'_>, settings: &LandSettings, id: ObjectId) -> Option<LandKeys> {
    let painted = region_of(map, id)?;
    let core = map.layers().iter().find(|c| c.nodes.iter().any(|n| n.objects().contains(&id)))?;
    let style = StyleKey::new(core.kind.id()).ok().and_then(|k| look.styles.get(&k));
    let inputs = edge_inputs(painted, brushes, settings.rough);
    let edge = EdgeKey::of(id, painted, brushes, &inputs, &map.meta().limits, settings);
    let consequence = ConsequenceKey { edge: edge.clone(), set: set_key(style, map, settings) };
    Some(LandKeys { edge, consequence })
}

/// The bounds of the edges that only one of `before` and `after` has (`Some(None)`: the same edges); `None` where `meter`
/// refuses: a step a vertex read, and the edges of the rings that changed in its byte account.
fn changed_between(before: &MultiPolygon, after: &MultiPolygon, meter: &mut dyn Meter) -> Option<Option<GridRect>> {
    let vertices = |m: &MultiPolygon| m.rings().map(|r| r.points().len() as u64).fold(0, u64::saturating_add);
    let read = vertices(before).saturating_add(vertices(after));
    if !meter.spend(read) {
        return None;
    }
    // An edge each, the lists up to twice as long.
    let held = read.saturating_mul(2 * size_of::<(GridPoint, GridPoint)>() as u64);
    if let Some(account) = meter.account() {
        account.charge(held).ok()?;
    }
    let (old, new): (BTreeSet<&Ring>, BTreeSet<&Ring>) = (before.rings().collect(), after.rings().collect());
    let edges = |rings: &BTreeSet<&Ring>, other: &BTreeSet<&Ring>| {
        let mut edges: Vec<(GridPoint, GridPoint)> = rings.difference(other).flat_map(|r| r.edges()).collect();
        edges.sort_unstable();
        edges
    };
    let (was, is) = (edges(&old, &new), edges(&new, &old));
    let only = |a: &[(GridPoint, GridPoint)], b: &[(GridPoint, GridPoint)]| {
        let mut points = a.iter().filter(|e| b.binary_search(e).is_err()).flat_map(|&(p, q)| [p, q]).peekable();
        points.peek().is_some().then(|| GridRect::bounding(points)).flatten()
    };
    let changed = [only(&was, &is), only(&is, &was)].into_iter().flatten().reduce(GridRect::union);
    if let Some(account) = meter.account() {
        account.release(held);
    }
    Some(changed)
}

/// The painted region of `map` with id `id`.
fn region_of(map: &Map, id: ObjectId) -> Option<&Painted> {
    match map.object(id)?.payload() {
        Payload::Painted { kind: PaintedKind::Region, painted } => Some(painted),
        _ => None,
    }
}

/// A land object's rough edge worked out ahead, with its key.
#[derive(Clone, Debug)]
pub struct GivenEdge {
    key: EdgeKey,
    edge: Result<Edge, BrushError>,
}

impl GivenEdge {
    /// The rough edge of land object `id` of `map` with `brushes`, as a painted list with
    /// `settings` draws it (the whole outline, `region::derive`), and its key; a refused edge is
    /// kept refused (a build draws the stored outline flat and says why). Refused as
    /// [`DeriveError::MissingObject`] when `map` has no painted region of that id.
    pub fn work_out(map: &Map, brushes: &Brushes<'_>, settings: &LandSettings, id: ObjectId) -> Result<GivenEdge, DeriveError> {
        let painted = region_of(map, id).ok_or(DeriveError::MissingObject { id })?;
        let limits = map.meta().limits;
        let inputs = edge_inputs(painted, brushes, settings.rough);
        let key = EdgeKey::of(id, painted, brushes, &inputs, &limits, settings);
        let edge = match &inputs.styles {
            Ok(styles) => edge(painted, styles, brushes.edge_lod, &limits, &settings.edge_budget),
            Err(e) => Err(e.clone()),
        };
        Ok(GivenEdge { key, edge })
    }

    pub fn key(&self) -> &EdgeKey {
        &self.key
    }

    pub(crate) fn edge(&self) -> &Result<Edge, BrushError> {
        &self.edge
    }

    /// Whether the edge was refused (a build draws the stored outline flat and says why).
    pub fn is_refused(&self) -> bool {
        self.edge.is_err()
    }

    /// The bounds of the land as this edge draws it; `None` when refused or empty.
    pub fn bounds(&self) -> Option<GridRect> {
        self.edge.as_ref().ok().and_then(|e| e.region.bounds())
    }

    /// The bytes it keeps on the heap: its drawn region, and its key with the stored outline's
    /// points, counted whole, as the map may have let that storage go. `None` past `u64::MAX`.
    pub fn retained_bytes(&self) -> Option<u64> {
        let points = self.key.outline.0.vertex_count().checked_mul(size_of::<fantasymapcraft_geom::GridPoint>())?;
        let lists = self.key.list_bytes();
        let region = self.edge.as_ref().map_or(Some(0), |e| e.region.heap_bytes())?;
        region.checked_add(u64::try_from(points.checked_add(lists)?).ok()?)
    }
}

/// A land object's consequence set worked out ahead from a [`GivenEdge`]: its water line and
/// its whole coast treatment (indexed, so a build cuts it to its region as `region::treat_in`
/// would cut its own), each kept refused when refused, with its key. A build does not take a set
/// whose treatment was refused: a region's own treatment pays only for the coast near it.
#[derive(Clone, Debug)]
pub struct GivenSet {
    key: ConsequenceKey,
    water: Option<Result<Arc<MultiPolygon>, BrushError>>,
    coast: Option<Result<Arc<GivenTreatment>, BrushError>>,
}

impl GivenSet {
    /// The set of the land `edge` draws, made as `set` says (a [`ConsequenceKey::set`] of
    /// [`land_keys`]), keyed to that edge. Charged to `work` as the treatment goes, so its budget
    /// refuses one too large ([`DeriveError::OverBudget`]) and its token stops it
    /// ([`DeriveError::Cancelled`]); a treatment past `set`'s own steps is kept refused.
    pub fn work_out(edge: &GivenEdge, set: &SetKey, work: &mut Work<'_>) -> Result<GivenSet, DeriveError> {
        GivenSet::work_out_within(edge, set, work, super::COAST_MAX_BYTES)
    }

    /// [`GivenSet::work_out`], the treatment's working memory held to `max_bytes`: past it the
    /// treatment is kept refused, as one past `set`'s steps.
    pub fn work_out_within(edge: &GivenEdge, set: &SetKey, work: &mut Work<'_>, max_bytes: u64) -> Result<GivenSet, DeriveError> {
        let land = match &edge.edge {
            Ok(e) => Arc::clone(&e.region),
            Err(_) => outline_region(&edge.key.outline.0, &|| work.check())?,
        };
        let key = ConsequenceKey { edge: edge.key.clone(), set: set.clone() };
        if land.is_empty() {
            return Ok(GivenSet { key, water: None, coast: None });
        }
        let water = set.water.map(|style| water(&land, &style, &set.limits, &set.budget.water).map(Arc::new));
        let coast = match &set.coast {
            Some(t) => {
                let mut meter = Metered::new(work, set.steps, max_bytes);
                let given = GivenTreatment::work_out(&land, t, edge.key.lod, &set.limits, &set.budget.treatment, &mut meter);
                if let Some(e) = meter.stopped {
                    return Err(e);
                }
                Some(given.map(Arc::new))
            }
            None => None,
        };
        Ok(GivenSet { key, water, coast })
    }

    /// [`GivenSet::work_out_within`] from `before`, an earlier edge of the same land and its set: its coast treatment is
    /// worked out only near where the two coasts drawn differ, and joined to `before`'s outside it (`region::treat_again`,
    /// as [`super::GivenCoast::again_flat_within`] does for the stored outlines). `Ok(Some(_))` is what
    /// [`GivenSet::work_out_within`] gives where it has the steps and memory, the same bits in every area and spine (it may refuse
    /// for want of them what is made here for less); `Ok(None)` where that cannot be promised,
    /// would not be quicker, or was refused: the caller works it out whole. Comparing the coasts is charged a step a vertex.
    pub fn again_within(
        (was, before): (&GivenEdge, &GivenSet),
        edge: &GivenEdge,
        set: &SetKey,
        work: &mut Work<'_>,
        max_bytes: u64,
    ) -> Result<Option<GivenSet>, DeriveError> {
        let (Ok(old), Ok(new), Some(Ok(given))) = (&was.edge, &edge.edge, &before.coast) else { return Ok(None) };
        if before.key.edge != was.key || before.key.set != *set || was.key.lod != edge.key.lod || new.region.is_empty() {
            return Ok(None);
        }
        let mut meter = Metered::new(work, set.steps, max_bytes);
        let joined = match changed_between(&old.region, &new.region, &mut meter) {
            Some(Some(changed)) => match treat_again(given, &new.region, changed, WORTH, &mut meter) {
                Ok(Again::Joined(coast)) => Some(Arc::new(*coast)),
                _ => None,
            },
            // The same coast, so the same set.
            Some(None) => return Ok(Some(GivenSet { key: ConsequenceKey { edge: edge.key.clone(), set: set.clone() }, ..before.clone() })),
            None => None,
        };
        if let Some(e) = meter.stopped {
            return Err(e);
        }
        let Some(coast) = joined else { return Ok(None) };
        let water = set.water.map(|style| water(&new.region, &style, &set.limits, &set.budget.water).map(Arc::new));
        Ok(Some(GivenSet { key: ConsequenceKey { edge: edge.key.clone(), set: set.clone() }, water, coast: Some(Ok(coast)) }))
    }

    pub fn key(&self) -> &ConsequenceKey {
        &self.key
    }

    /// The bytes it keeps on the heap, its key's lists too; the stored outline is its edge's
    /// (`None` past `u64::MAX`).
    pub fn retained_bytes(&self) -> Option<u64> {
        let water = self.water().and_then(|w| w.as_ref().ok()).map_or(Some(0), |w| w.heap_bytes())?;
        let coast = self.coast().and_then(|c| c.as_ref().ok()).map_or(Some(0), |c| c.retained_bytes())?;
        water.checked_add(coast)?.checked_add(u64::try_from(self.key.edge.list_bytes()).ok()?)
    }

    /// Where its coast treatment was refused past its working memory, the bytes it lacked ([`super::memory_lacked`]).
    pub fn memory_lacked(&self) -> Option<u64> {
        super::coast::brush_memory_lacked(self.coast()?.as_ref().err()?)
    }

    /// The water line, when the set's look has one and its land is not empty.
    pub(super) fn water(&self) -> Option<&Result<Arc<MultiPolygon>, BrushError>> {
        self.water.as_ref()
    }

    /// The coast treatment, when the set's look has one and its land is not empty.
    pub(super) fn coast(&self) -> Option<&Result<Arc<GivenTreatment>, BrushError>> {
        self.coast.as_ref()
    }
}

/// What is given for one land object.
#[derive(Clone, Debug, Default)]
struct GivenLand {
    edge: Option<Arc<GivenEdge>>,
    set: Option<Arc<GivenSet>>,
}

/// Lands given to a painted list ([`super::build_painted_list_given`]), by object, shared, and the
/// [`LandSettings`] the list works lands out at.
#[derive(Clone, Debug)]
pub struct GivenLands {
    settings: LandSettings,
    by_object: BTreeMap<ObjectId, GivenLand>,
}

impl GivenLands {
    /// Nothing given yet, to a list that works lands out at `settings`.
    pub fn new(settings: LandSettings) -> GivenLands {
        GivenLands { settings, by_object: BTreeMap::new() }
    }

    pub fn settings(&self) -> &LandSettings {
        &self.settings
    }

    /// Gives `edge` for the object its key names, in place of what was given before.
    pub fn give_edge(&mut self, edge: Arc<GivenEdge>) {
        let id = edge.key.object;
        self.by_object.entry(id).or_default().edge = Some(edge);
    }

    /// Gives `set` for the object its key names, in place of what was given before.
    pub fn give_set(&mut self, set: Arc<GivenSet>) {
        let id = set.key.edge.object;
        self.by_object.entry(id).or_default().set = Some(set);
    }

    /// Whether anything is given for `id`.
    pub(super) fn has(&self, id: ObjectId) -> bool {
        self.by_object.contains_key(&id)
    }

    pub(super) fn edge(&self, id: ObjectId) -> Option<&GivenEdge> {
        self.by_object.get(&id)?.edge.as_deref()
    }

    pub(super) fn set(&self, id: ObjectId) -> Option<&GivenSet> {
        self.by_object.get(&id)?.set.as_deref()
    }
}

// A host's lanes hand given lands to the thread that builds a list (#328's later PRs).
const _: fn() = || {
    fn shared<T: Send + Sync>() {}
    shared::<GivenLands>();
};

/// Whether a painted list given lands took a land's given edge and set, and whether it worked the
/// edge out itself (`derived`: never in a host's list, `super::build_host_list`). A set taken for
/// a land too near the map's limits for its whole treatment gives its water line; the build works
/// out that coast's treatment itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LandUse {
    pub edge: bool,
    pub set: bool,
    pub derived: bool,
}
