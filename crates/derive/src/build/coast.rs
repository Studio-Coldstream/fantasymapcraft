//! Coast treatments (HP-02; R5 CO1b) as display-list items: the drawing of `region`'s
//! [`Treated`] meant to be shared by the canvas's consequence run and by export, so the CPU
//! reference, the canvas and SVG draw the same areas. The builder draws a land region's treatment
//! with it when its layer's style has a `coast` table (D187; `build/regions.rs`), made into
//! `region`'s parameters by [`coast_treatment`].
//!
//! Every part is a filled area (`region::treatment` draws its lines with the pen as areas), so
//! a back end needs nothing new: the shallows' areas outermost first, each in the shallows'
//! colour at its band's alpha (each painted over the one below, so a band's edge is one
//! antialiased edge, never two that meet), then the hatch marks, then the ripples, each in the
//! lines' ink at its opacity. They go under the land of their layer, which covers what of the
//! shallows' areas lies under it. Where a river's mouth cuts the coast (D189), the builder draws
//! them in two groups, the same items in the same order: the shallows' unclipped, then the marks'
//! and ripples' clipped like the water line (`build/regions.rs`); with no mouth, one group.
//!
//! **Given treatments** ([`GivenCoast`], [`GivenCoasts`], [`super::build_display_list_given`]): a
//! host that keeps each land object's treatment (the canvas, worked out off its frame) hands them
//! to a build, which takes one instead of working it out when it was made from what the build
//! would make it from, the inputs that make a treatment what it is: the same land as drawn, the
//! same treatment (its table and seed: `region`'s `CoastTreatment`), level of detail, limits and
//! budget (the build's own). The land is known by the stored outline it is drawn from: a flat list
//! draws an outline's region and nothing else, so the same outline storage (the outline's shared
//! index, which the given treatment holds, so its address is never reused while it is given) is
//! the same land, found without reading it. A copy of the same land in other storage (an outline
//! loaded again) is not taken: it is worked out, which is slower, never wrong. A build with
//! brushes draws other land and takes none. Not the object's id or revision: they say which
//! object was edited, not what is drawn of it, so they find the given treatment but never decide
//! that it fits. Otherwise it is worked out as before.
//!
//! **Only what is given** ([`GivenCoasts::only_given`], R5 CO1b B2 step 5a-ii): a host that works
//! every treatment out off its frame (the canvas) never has a build work one out. Its builds draw
//! the treatments given, leave out the others without a word (the host knows which it is still
//! working out and says so itself), and leave out with [`super::Notice::CoastLeftOut`] those the
//! host gave as refused ([`GivenCoasts::refuse`], for the same stored outline), and with
//! [`super::Notice::CoastNearLimits`] those a given treatment cannot draw (land within the
//! treatment's reach of the edge of the map's limits). A host reads what such a build takes for
//! a land with [`GivenCoasts::for_land`]: a treatment given for the land's outline but made from
//! anything else is missing there, so the host works it out again rather than leave it out.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::parallel::Threads;
use fantasymapcraft_base::{Limits, Mu, ObjectId, Seed};
use fantasymapcraft_brush::BrushError;
use fantasymapcraft_brush_model::Outline;
use fantasymapcraft_doc::{CoreKind, LayerId, Map, NodeKind, PaintedKind, Payload};
use fantasymapcraft_geom::{Account, GeomError, GridRect, MultiPolygon};
use fantasymapcraft_pack::{CoastPenStyle, CoastStyle, Colour, Look, StyleKey};
use fantasymapcraft_region::edge::Lod as EdgeLod;
use fantasymapcraft_region::treatment::{Again, WORTH};
use fantasymapcraft_region::{
    CoastTreatment, GivenTreatment, Hatching, Meter, Pen, Ripples, Shallows, Treated, TreatedBand, TreatedLine, TreatmentBudget, changed_areas, treat_again,
};

use crate::list::{Item, Paint, PathStyle};
use crate::{DeriveError, Work};

/// What a coast treatment is painted in: its lines' ink and its shallows' colour (straight
/// sRGB, each with its own alpha, which the parts' opacities multiply).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoastPaints {
    pub ink: Colour,
    pub shallows: Colour,
}

fn faded(c: Colour, by: f64) -> Colour {
    let [r, g, b, a] = c.0;
    // `by` is a share from 0 to 1: the product stays in 0..=255.
    Colour([r, g, b, (f64::from(a) * by.clamp(0.0, 1.0)).round() as u8])
}

/// The items that draw `treated` in `paints`, in drawing order (see the [module](self) docs);
/// an empty part draws nothing.
pub fn coast_items(treated: &Treated, paints: &CoastPaints) -> Vec<Item> {
    let fill = |geom: &Arc<fantasymapcraft_geom::MultiPolygon>, colour: Colour| Item::Path {
        geom: Arc::clone(geom),
        style: PathStyle::Fill,
        paint: Paint::Solid(colour),
    };
    let mut out = Vec::with_capacity(coast_item_count(treated));
    for band in treated.shallows.iter().filter(|b| band_drawn(b)) {
        out.push(fill(&band.area, faded(paints.shallows, band.alpha)));
    }
    for line in treated.hatching.iter().chain(&treated.ripples).filter(|l| line_drawn(l)) {
        out.push(fill(&line.ink, faded(paints.ink, line.opacity)));
    }
    out
}

/// How many items [`coast_items`] makes of `treated`, for a charge before it makes them.
pub(crate) fn coast_item_count(treated: &Treated) -> usize {
    band_item_count(treated) + treated.hatching.iter().chain(&treated.ripples).filter(|l| line_drawn(l)).count()
}

/// How many of [`coast_items`]' items are the shallows' (its first ones): what a river mouth
/// leaves uncut (D189).
pub(crate) fn band_item_count(treated: &Treated) -> usize {
    treated.shallows.iter().filter(|b| band_drawn(b)).count()
}

fn band_drawn(band: &TreatedBand) -> bool {
    !band.area.is_empty() && band.alpha > 0.0
}

fn line_drawn(line: &TreatedLine) -> bool {
    !line.ink.is_empty() && line.opacity > 0.0
}

fn pen(p: &CoastPenStyle) -> Result<Pen, BrushError> {
    Pen::new(Mu(p.width), p.swell, Mu(p.wobble), p.breaks)
}

/// The treatment a look's coast table asks for, its pen noise seeded with `seed` (the builder
/// passes the map's seed, so the canvas and export draw the same lines): each field onto the
/// `region` parameter of the same name, checked by `region`'s constructors, whose bounds are the
/// ones `pack` checked the table against (`brush-model`'s `coast`), so a table a pack loads is
/// never refused here.
pub fn coast_treatment(style: &CoastStyle, seed: Seed) -> Result<CoastTreatment, BrushError> {
    let ripples = match &style.ripples {
        Some(r) => Some(Ripples::new(r.count, Mu(r.first), Mu(r.spacing), r.growth, r.fade, pen(&r.pen)?)?),
        None => None,
    };
    let shallows = match &style.shallows {
        Some(s) => Some(Shallows::new(Mu(s.distance), s.bands, s.opacity)?),
        None => None,
    };
    let hatching = match &style.hatching {
        Some(h) => Some(Hatching::new(Mu(h.near), Mu(h.far), Mu(h.spacing), h.jitter, pen(&h.pen)?)?),
        None => None,
    };
    CoastTreatment::new(Mu(style.smoothing), ripples, shallows, hatching, seed)
}

/// A land region's whole coast treatment, worked out ahead of a build with what it was made from
/// and indexed for windows (`region::GivenTreatment`), so a build takes it only where it would make
/// the same ([module](self) docs).
#[derive(Clone, Debug)]
pub struct GivenCoast {
    outline: Outline,
    given: Arc<GivenTreatment>,
}

/// The level of detail a flat list draws land at, and a given treatment for it is made at.
const FLAT_LOD: EdgeLod = EdgeLod::FULL;

/// The treatment budget a build works a treatment out under, and a given one is made under.
pub(super) fn flat_budget() -> TreatmentBudget {
    TreatmentBudget::default()
}

/// The most working memory one land's coast treatment may hold, by its run's byte account
/// (`geom::Account`, #673), where no session gives a budget of its own (exports, the CLI, a
/// painted list's lands: [`super::LandSettings::painted`]; the canvas gives its own,
/// [`GivenCoast::work_out_flat_within`]). The account counts the `geom` operations' working memory
/// by their bounds and what the treatment keeps, measured at two to three times what a treatment
/// allocates at most (`testkit`'s `geom_memory`); generated lands peak at 5 to 95 MB, so this leaves
/// room for a treatment of 170 MB and more. Past it the treatment is refused as one past its steps
/// is, and said the same way; nothing else of the list changes.
pub const COAST_MAX_BYTES: u64 = 512 << 20;

/// The treatment a list of `map` draws for land whose layer's coast table is `style`: seeded with
/// the map's seed. The build, [`GivenCoast::work_out_flat`] and [`GivenCoasts::for_land`] all
/// make it here.
pub(super) fn flat_treatment(style: &CoastStyle, map: &Map) -> Result<CoastTreatment, BrushError> {
    coast_treatment(style, map.meta().seed)
}

/// Whether `given` is what a flat list takes for land of stored `outline` treated by `treatment`
/// ([`flat_treatment`]) under the map's `limits`: made from them at [`FLAT_LOD`] under
/// [`flat_budget`]. The one test, so the build's (`regions::treated_here`) and a host's
/// ([`GivenCoasts::for_land`]) cannot disagree; were they to, a host would work a treatment out
/// again every frame that the build never takes.
pub(super) fn fits_flat(given: &GivenCoast, outline: &Outline, treatment: &CoastTreatment, limits: &Limits) -> bool {
    given.made_from(outline, treatment, FLAT_LOD, limits, &flat_budget())
}

impl GivenCoast {
    /// The treatment `treatment` of the land a flat list draws for a land object's stored
    /// `outline`, at `lod` under `limits`, worked out whole as a build would
    /// (`region::treat_metered`, the build's treatment budget) and indexed, charging `meter`. It
    /// keeps `outline` (a copy shares its storage), by which a build knows its land.
    pub fn work_out(outline: &Outline, treatment: CoastTreatment, lod: EdgeLod, limits: Limits, meter: &mut dyn Meter) -> Result<GivenCoast, BrushError> {
        let land = flat_land(outline);
        let given = GivenTreatment::work_out(&land, &treatment, lod, &limits, &flat_budget(), meter)?;
        Ok(GivenCoast { outline: outline.clone(), given: Arc::new(given) })
    }

    /// [`GivenCoast::work_out`] from a treatment already worked out: `treated`, the whole
    /// treatment `treatment` of the land a flat list draws for `outline` at `lod` under `limits`
    /// and the build's treatment budget (a consequence set's, `region::Coast::treated`, made from
    /// that outline's flat, full-detail edge), only indexed, charging `meter`. What a host that
    /// keeps a consequence set for an outline no map stores yet (the canvas's live coast under a
    /// wet stroke) gives a build of a map holding that outline. The caller vouches that `treated`
    /// is that treatment; a build takes it for `outline` as it would one worked out here.
    pub fn of_treated(
        outline: &Outline,
        treatment: CoastTreatment,
        treated: Treated,
        lod: EdgeLod,
        limits: Limits,
        meter: &mut dyn Meter,
    ) -> Result<GivenCoast, BrushError> {
        let land = flat_land(outline);
        let given = GivenTreatment::of_treated(&land, treated, &treatment, lod, &limits, &flat_budget(), meter)?;
        Ok(GivenCoast { outline: outline.clone(), given: Arc::new(given) })
    }

    /// [`GivenCoast::work_out`] as a flat list of `map` draws `land` (its stored outline's land,
    /// full detail, the treatment seeded with the map's seed and worked out under its limits):
    /// what a host working treatments out ahead for its flat lists (the canvas) gives them.
    /// Charged to `work` as it goes, so its budget refuses one too large
    /// ([`DeriveError::OverBudget`]) and its token stops it ([`DeriveError::Cancelled`]); refused
    /// as [`DeriveError::MissingObject`] when `map` has no land region of that id. Its working
    /// memory is held to [`COAST_MAX_BYTES`] ([`GivenCoast::work_out_flat_within`]).
    pub fn work_out_flat(map: &Map, land: &CoastLand, work: &mut Work<'_>) -> Result<GivenCoast, DeriveError> {
        GivenCoast::work_out_flat_within(map, land, work, COAST_MAX_BYTES)
    }

    /// [`GivenCoast::work_out_flat`], its working memory held to `max_bytes` by its run's byte
    /// account (`geom::Account`, #673): past it the treatment is refused as
    /// [`DeriveError::Brush`] with `geom`'s `TooMuchMemory` (see [`memory_lacked`]), before
    /// the allocation it was for. The treatment it gives is the same whatever `max_bytes`.
    pub fn work_out_flat_within(map: &Map, land: &CoastLand, work: &mut Work<'_>, max_bytes: u64) -> Result<GivenCoast, DeriveError> {
        let outline = outline_of(map, land.id).ok_or(DeriveError::MissingObject { id: land.id })?;
        let treatment = flat_treatment(&land.style, map)?;
        let mut meter = WorkMeter { work, stopped: None, account: Account::new(max_bytes) };
        let coast = GivenCoast::work_out(outline, treatment, FLAT_LOD, map.meta().limits, &mut meter);
        match (coast, meter.stopped) {
            (_, Some(e)) => Err(e),
            (Ok(c), None) => Ok(c),
            (Err(e), None) => Err(e.into()),
        }
    }

    /// [`GivenCoast::work_out_flat_within`] from `before`, the treatment kept for an earlier
    /// outline of the same land (#513, second step): only the coast near where the outlines differ
    /// (`region::changed_areas`) is worked out, and joined to `before`'s outside it
    /// (`region::treat_again`). `Ok(Some(_))` is what [`GivenCoast::work_out_flat_within`] gives,
    /// the same bits in every area and spine; `Ok(None)` when that cannot be promised or would not
    /// be quicker (`before` made otherwise or near the limits, land near the map's edge, a window
    /// over `region::WORTH` of the land's box, and `region::Whole`'s other reasons): the caller
    /// works it out whole. The comparison of the outlines is charged a step a node it reads; the
    /// rest as `region::treat_again` charges, its working memory held to `max_bytes`.
    pub fn again_flat_within(map: &Map, land: &CoastLand, before: &GivenCoast, work: &mut Work<'_>, max_bytes: u64) -> Result<Option<GivenCoast>, DeriveError> {
        let outline = outline_of(map, land.id).ok_or(DeriveError::MissingObject { id: land.id })?;
        let treatment = flat_treatment(&land.style, map)?;
        if !before.made_as(&treatment, FLAT_LOD, &map.meta().limits, &flat_budget()) || before.near_limits() {
            return Ok(None);
        }
        let mut read = 0;
        let areas = changed_areas(outline, &before.outline, &mut read);
        work.spend(read)?;
        let Some(changed) = areas.into_iter().reduce(GridRect::union) else {
            // The same edges: the same land, so the same treatment.
            return Ok(Some(GivenCoast { outline: outline.clone(), given: Arc::clone(&before.given) }));
        };
        let after = flat_land(outline);
        let mut meter = WorkMeter { work, stopped: None, account: Account::new(max_bytes) };
        let again = treat_again(&before.given, &after, changed, WORTH, &mut meter);
        match (again, meter.stopped) {
            (_, Some(e)) => Err(e),
            (Ok(Again::Joined(given)), None) => Ok(Some(GivenCoast { outline: outline.clone(), given: Arc::new(*given) })),
            (Ok(Again::WorkItOut(_)), None) => Ok(None),
            (Err(e), None) => Err(e.into()),
        }
    }

    /// Whether the land is too near the map's limits for this treatment to be drawn: a list of only
    /// given treatments leaves it out ([`super::Notice::CoastNearLimits`]), any other works out what
    /// it draws itself.
    pub fn near_limits(&self) -> bool {
        self.given.near_limits()
    }

    /// The treatment; empty when [`GivenCoast::work_out_flat`] made it
    /// [near the limits](GivenCoast::near_limits).
    pub fn treated(&self) -> &Treated {
        self.given.treated()
    }

    /// Whether it was made from the stored outline `outline` (its storage, as a build decides).
    fn is_for(&self, outline: &Outline) -> bool {
        Arc::ptr_eq(self.outline.shared_index(), outline.shared_index())
    }

    /// Whether it and `other` keep one treatment (a copy of one another): its bytes are kept once.
    pub fn shares(&self, other: &GivenCoast) -> bool {
        Arc::ptr_eq(&self.given, &other.given)
    }

    /// The bytes it keeps on the heap: the treatment's areas and its index (`None` past
    /// `u64::MAX`). The outline it keeps is the map's, shared, and not counted.
    pub fn retained_bytes(&self) -> Option<u64> {
        self.given.retained_bytes()
    }

    /// The treatment with its index, for `region::treated_in`.
    pub(super) fn given(&self) -> &GivenTreatment {
        &self.given
    }

    /// Whether it was made from the stored outline `outline` (the same storage, which this one
    /// keeps alive, so it is never another outline's at the same address), `treatment`, `lod`,
    /// `limits` and `budget`. Reads nothing of the land.
    pub(super) fn made_from(&self, outline: &Outline, treatment: &CoastTreatment, lod: EdgeLod, limits: &Limits, budget: &TreatmentBudget) -> bool {
        Arc::ptr_eq(self.outline.shared_index(), outline.shared_index()) && self.made_as(treatment, lod, limits, budget)
    }

    /// Whether it was made with `treatment`, `lod`, `limits` and `budget`, whatever its outline.
    fn made_as(&self, treatment: &CoastTreatment, lod: EdgeLod, limits: &Limits, budget: &TreatmentBudget) -> bool {
        self.given.treatment() == treatment && self.given.lod() == lod && self.given.limits() == limits && self.given.budget() == budget
    }
}

/// Coast treatments given to a build, by land object; with [`GivenCoasts::only_given`], the only
/// ones it draws ([module](self) docs).
#[derive(Clone, Debug, Default)]
pub struct GivenCoasts {
    by_object: BTreeMap<ObjectId, Given>,
    only: bool,
    /// Where the host keeps what its builds make ([`GivenCoasts::with_sheets`]).
    sheets: Option<Arc<super::kept::Sheets>>,
}

/// What is given for a land object: its treatment, or why the host has none for the land of its
/// stored outline `outline`.
#[derive(Clone, Debug)]
enum Given {
    Coast(GivenCoast),
    Refused { outline: Outline, reason: String },
}

/// What [`GivenCoasts::for_outline`] holds for a land object's stored outline.
#[derive(Clone, Copy, Debug)]
pub enum GivenFor<'a> {
    /// Its treatment.
    Coast(&'a GivenCoast),
    /// Why there is none, in the host's words.
    Refused(&'a str),
}

impl GivenCoasts {
    pub fn new() -> GivenCoasts {
        GivenCoasts::default()
    }

    /// None given yet, and a build draws only what is given: it works no treatment out (see the
    /// [module](self) docs).
    pub fn only_given() -> GivenCoasts {
        GivenCoasts { by_object: BTreeMap::new(), only: true, sheets: None }
    }

    /// The same, with `sheets` where the builds given it keep the paper sheets, roads and water
    /// lines they make and find them again: a host drawing many builds of one map (a canvas's
    /// tiles) makes each once.
    pub fn with_sheets(self, sheets: Arc<super::kept::Sheets>) -> GivenCoasts {
        GivenCoasts { sheets: Some(sheets), ..self }
    }

    /// Where the builds given this keep what they make, if anywhere.
    pub(super) fn sheets(&self) -> Option<&super::kept::Sheets> {
        self.sheets.as_deref()
    }

    /// Where the builds given this keep what they make, to give other builds of the host.
    pub fn shared_sheets(&self) -> Option<Arc<super::kept::Sheets>> {
        self.sheets.clone()
    }

    /// Whether a build draws only what is given.
    pub fn only(&self) -> bool {
        self.only
    }

    /// Gives `coast` for object `id`, in place of what was given before (returned when it was a
    /// treatment).
    pub fn insert(&mut self, id: ObjectId, coast: GivenCoast) -> Option<GivenCoast> {
        match self.by_object.insert(id, Given::Coast(coast)) {
            Some(Given::Coast(c)) => Some(c),
            _ => None,
        }
    }

    /// Says that object `id`'s land, drawn from its stored `outline`, has no treatment, and why
    /// (`reason`, in the host's words, already in the reader's language): a build that draws only
    /// what is given leaves it out and says so ([`super::Notice::CoastLeftOut`]).
    pub fn refuse(&mut self, id: ObjectId, outline: &Outline, reason: String) {
        self.by_object.insert(id, Given::Refused { outline: outline.clone(), reason });
    }

    /// [`GivenCoasts::refuse`] for land object `id` of `map`, its stored outline as it is there;
    /// nothing when `map` has no land region of that id.
    pub fn refuse_in(&mut self, map: &Map, id: ObjectId, reason: String) {
        if let Some(outline) = outline_of(map, id) {
            self.refuse(id, outline, reason);
        }
    }

    /// Takes back what was given for `id`; whether there was anything.
    pub fn remove(&mut self, id: ObjectId) -> bool {
        self.by_object.remove(&id).is_some()
    }

    /// Keeps only what `keep` keeps, by object.
    pub fn retain(&mut self, mut keep: impl FnMut(ObjectId) -> bool) {
        self.by_object.retain(|id, _| keep(*id));
    }

    /// The treatment given for `id`, if one is.
    pub fn get(&self, id: ObjectId) -> Option<&GivenCoast> {
        match self.by_object.get(&id) {
            Some(Given::Coast(c)) => Some(c),
            _ => None,
        }
    }

    /// What is given for `id` when it was given for the stored outline `outline` (the same
    /// storage): `None` when nothing is, or what is was given for other land.
    pub fn for_outline(&self, id: ObjectId, outline: &Outline) -> Option<GivenFor<'_>> {
        match self.by_object.get(&id)? {
            Given::Coast(c) if c.is_for(outline) => Some(GivenFor::Coast(c)),
            Given::Refused { outline: o, reason } if Arc::ptr_eq(o.shared_index(), outline.shared_index()) => Some(GivenFor::Refused(reason)),
            _ => None,
        }
    }

    /// [`GivenCoasts::for_outline`] for land object `id` of `map`, its stored outline as it is
    /// there (`None` when `map` has no land region of that id).
    pub fn for_object(&self, map: &Map, id: ObjectId) -> Option<GivenFor<'_>> {
        self.for_outline(id, outline_of(map, id)?)
    }

    /// What a flat list of `map` takes for `land` (a land [`coast_lands`] gives): the treatment
    /// given for its stored outline when it was made as that list makes one (its table seeded with
    /// the map's seed, full detail, the map's limits, the default budget:
    /// [`GivenCoast::work_out_flat`]), or the host's refusal for that outline; `None` otherwise,
    /// a treatment made otherwise included, so a host works it out (again).
    pub fn for_land(&self, map: &Map, land: &CoastLand) -> Option<GivenFor<'_>> {
        let outline = outline_of(map, land.id)?;
        match self.for_outline(land.id, outline)? {
            GivenFor::Coast(c) => {
                let t = flat_treatment(&land.style, map).ok()?;
                fits_flat(c, outline, &t, &map.meta().limits).then_some(GivenFor::Coast(c))
            }
            refused => Some(refused),
        }
    }

    /// The objects something is given for, in order.
    pub fn ids(&self) -> impl Iterator<Item = ObjectId> + '_ {
        self.by_object.keys().copied()
    }

    /// The bytes the treatments given keep ([`GivenCoast::retained_bytes`]) and their entries
    /// (`None` past `u64::MAX`).
    pub fn retained_bytes(&self) -> Option<u64> {
        // A B-tree's nodes are often only about half full: two entries' room each.
        let entry = 2 * (size_of::<ObjectId>() + size_of::<Given>()) as u64;
        self.by_object.values().try_fold(0u64, |total, g| {
            let own = match g {
                Given::Coast(c) => c.retained_bytes()?,
                Given::Refused { reason, .. } => reason.capacity() as u64,
            };
            total.checked_add(own)?.checked_add(entry)
        })
    }

    pub fn len(&self) -> usize {
        self.by_object.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_object.is_empty()
    }
}

/// Where `e` refused a coast treatment past its working memory (its run's byte account, #673), the bytes it would have held
/// there: in less it is refused again, in as much it may be, further on. A host says it as it says one past its steps.
pub fn memory_lacked(e: &DeriveError) -> Option<u64> {
    if let DeriveError::Brush(e) = e { brush_memory_lacked(e) } else { None }
}

/// [`memory_lacked`] of a treatment's own refusal.
pub(super) fn brush_memory_lacked(e: &BrushError) -> Option<u64> {
    if let BrushError::Geom(GeomError::TooMuchMemory { needed, .. }) = e { Some(*needed) } else { None }
}

/// A treatment's [`Meter`] on a [`Work`]: the error that stopped it (over its budget, or
/// cancelled), kept to return; and the run's byte account (#673).
struct WorkMeter<'w, 'a> {
    work: &'w mut Work<'a>,
    stopped: Option<DeriveError>,
    account: Account,
}

impl Meter for WorkMeter<'_, '_> {
    fn spend(&mut self, steps: u64) -> bool {
        // A refusal that work side by side ran into is gone once it goes on, one after another.
        self.stopped = self.work.spend(steps).err();
        self.stopped.is_none()
    }

    fn reserve(&mut self, _steps: u64) -> bool {
        // The byte account bounds the operation; what it gives is charged once it has run.
        self.spend(0)
    }

    fn refund(&mut self, steps: u64) {
        self.work.refund(steps);
    }

    fn settle(&mut self, _reserved: u64, made: u64) -> bool {
        self.spend(made)
    }

    fn account(&mut self) -> Option<&mut Account> {
        Some(&mut self.account)
    }

    fn at_once(&self) -> usize {
        treatment_threads()
    }
}

/// How many threads a coast's treatment is worked out on: as many as the computer runs at once, at most twelve (a look draws
/// three or four ripples, each made in strips).
pub(crate) fn treatment_threads() -> usize {
    Threads::up_to(12).0
}

/// A land region a flat list draws a coast treatment for ([`coast_lands`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoastLand {
    pub id: ObjectId,
    /// Its core layer, whose style's coast table it is treated by.
    pub layer: CoreKind,
    /// That table.
    pub style: CoastStyle,
    /// Where its treatment can draw: its land's bounds grown by the treatment's reach (`None`
    /// when the table makes no treatment: then anywhere).
    pub reach: Option<GridRect>,
}

/// The land regions of `map` a flat list in `look` draws a coast treatment for, in drawing order:
/// each painted region in a shown user layer (none hidden above it, none at 0 %) of a shown core
/// layer whose style in `look` has a `coast` table, as the builder walks them. What a host that
/// gives a build every treatment ([`GivenCoasts::only_given`]) works out.
pub fn coast_lands(map: &Map, look: &Look) -> Vec<CoastLand> {
    let mut out = Vec::new();
    for core in map.layers().iter().filter(|c| c.visible) {
        let Some(style) = StyleKey::new(core.kind.id()).ok().and_then(|k| look.styles.get(&k)).and_then(|s| s.coast) else { continue };
        let mut hidden: BTreeSet<LayerId> = BTreeSet::new();
        for node in &core.nodes {
            if !node.visible || node.opacity == 0 || node.parent.is_some_and(|p| hidden.contains(&p)) {
                hidden.insert(node.id);
                continue;
            }
            let NodeKind::Layer { objects } = &node.kind else { continue };
            let by = flat_treatment(&style, map).ok().map(|t| t.reach());
            for &id in objects {
                if let Some(outline) = outline_of(map, id) {
                    let reach = by.and_then(|by| outline.bounds().map(|b| super::plumbing::grown(b, by)));
                    out.push(CoastLand { id, layer: core.kind, style, reach });
                }
            }
        }
    }
    out
}

/// The stored outline of land region `id` of `map`.
fn outline_of(map: &Map, id: ObjectId) -> Option<&Outline> {
    match map.object(id)?.payload() {
        Payload::Painted { kind: PaintedKind::Region, painted } => Some(&painted.outline),
        _ => None,
    }
}

/// The region a flat list draws for a land object's stored `outline`: what a [`GivenCoast`] for
/// it is made from.
fn flat_land(outline: &Outline) -> Arc<MultiPolygon> {
    match super::plumbing::outline_region(outline, &|| Ok(())) {
        Ok(land) => land,
        // Nothing to stop it: never refused.
        Err(_) => Arc::new(MultiPolygon::empty()),
    }
}
