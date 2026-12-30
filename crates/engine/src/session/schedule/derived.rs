//! What a derived look's job computes: a land object's edge from the outline difference and its
//! water line with its coast treatment, a mark group's ink; and the open tail's worker.

use std::sync::Arc;

use fantasymapcraft_base::parallel::Threads;
use fantasymapcraft_base::{Explain, Message};
use fantasymapcraft_brush::{BodyBudget, BrushError};
use fantasymapcraft_brush_model::{BrushRef, EntryContent, Mode, Painted, Tips};
use fantasymapcraft_derive::Brushes;
use fantasymapcraft_doc::{Object, PaintedKind, Payload};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GeomError, GridPoint, GridRect, MultiPolygon, boolean};
use fantasymapcraft_marks::stored_body;
use fantasymapcraft_pack::{BrushRefusal, Pack, PackKey, resolve_brush};
use fantasymapcraft_region::{ConsequenceSet, Lod, Meter, Revision, SetBudget, SetStyle};
use fantasymapcraft_region::{Detailed, EdgeBudget, EdgeStyles, derive as derive_edge, derive_in, derive_local_in, derive_whole_in, edge_styles, owner_bounds};

use super::hold;
use super::{
    BrushInputs, COAST_BESIDE_A_REFUSED_LINE, COAST_PAST_ITS_ROOM, CoastRoom, DerivedJob, Drawing, EdgeWay, ObjectLook, Overload, StyleInputs, WaterLeftOut,
    coast_refused, recipe_in,
};
use crate::stroke::painted_of;

/// Where what is derived from a land object must be redone between two revisions of its stack:
/// the areas its stored outline differs in, kept apart (`region::changed_areas`: every edge, with
/// its owner spans, that one has and the other lacks lies in one; far ones stay apart, as a deep
/// edit leaves them, P1b-O5b), and the coast of each owner whose edge style changed (a restyle that
/// keeps the body changes no stored edge, only the edge drawn from its owner's coast). `None` when
/// nothing differs.
fn changed_areas(before: &Painted, after: &Painted, styles: &EdgeStyles, old_styles: &EdgeStyles) -> Option<Vec<GridRect>> {
    let mut out = if before.outline == after.outline {
        Vec::new()
    } else {
        let mut work = 0;
        fantasymapcraft_region::changed_areas(&after.outline, &before.outline, &mut work)
    };
    // An owner's style, or its runs' (shore tips), changed.
    for (owner, style) in styles {
        if old_styles.get(owner).is_some_and(|s| s != style || old_styles.runs(owner) != styles.runs(owner)) {
            out.extend(owner_bounds(&after.outline, *owner).into_iter().reduce(GridRect::union));
        }
    }
    (!out.is_empty()).then_some(out)
}

/// A land look's parts: the stack it was derived from, its edge, its water line and its level of
/// detail.
type RegionParts<'a> = (&'a Painted, &'a Arc<Detailed>, Option<&'a Arc<ConsequenceSet>>, u64);

fn region_of(look: &ObjectLook) -> Option<RegionParts<'_>> {
    match &look.drawing {
        Drawing::Region { detailed, water, lod_bits } => painted_of(&look.object).map(|p| (p, detailed, water.as_ref(), *lod_bits)),
        _ => None,
    }
}

/// What [`DerivedJob::region`] makes of a land object: its look's parts of the same names.
struct Land {
    drawing: Drawing,
    simplified: bool,
    coast_left_out: Option<Message>,
    water_left_out: Option<WaterLeftOut>,
}

impl DerivedJob {
    /// The look; `None` when the job was admitted for a local derivation that could not be local
    /// (nothing made: admitted again as a whole one).
    pub(super) fn run(&self) -> Option<ObjectLook> {
        let mut look = self.drawn()?;
        look.brushes = self.brushes;
        look.styles = self.styles;
        Some(look)
    }

    /// [`DerivedJob::run`]'s look, before it is marked with the inputs its brushes came from.
    fn drawn(&self) -> Option<ObjectLook> {
        let object = self.object.clone();
        let look = |object: Arc<Object>, drawing: Drawing, simplified: bool, coast_left_out: Option<Message>, refused: &[BrushRefusal]| ObjectLook {
            object,
            drawing,
            simplified,
            coast_left_out,
            water_left_out: None,
            brushes_refused: said(refused),
            brushes: BrushInputs::default(),
            styles: StyleInputs::default(),
        };
        let refused = |reason: String| look(self.object.clone(), Drawing::Refused { reason }, false, None, &[]);
        let (kind, painted) = match self.object.payload() {
            Payload::Painted { kind, painted } => (*kind, painted),
            _ => return Some(refused("it is not a painted object".to_owned())),
        };
        let unresolved = self.refusals(painted);
        Some(match kind {
            PaintedKind::Region if self.overload == Overload::Bodies && self.open_stroke => {
                look(object, Drawing::Smooth { region: Arc::new(painted.outline.to_region()) }, true, None, &unresolved)
            }
            PaintedKind::Region => match self.region(painted) {
                Ok(Some(land)) => {
                    let mut drawn = look(object, land.drawing, land.simplified, land.coast_left_out, &unresolved);
                    drawn.water_left_out = land.water_left_out;
                    drawn.brushes_refused.extend(self.tips_refused(painted));
                    drawn
                }
                Ok(None) => return None,
                Err(e) => refused(e),
            },
            // A group none of whose strokes' brushes is found: refused, with why (as before the
            // resolver, when no loaded pack held its brushes), not drawn as empty ink.
            PaintedKind::MarkGroup if self.no_brush_found(painted, &unresolved) => {
                let why = said(&unresolved).iter().map(|m| m.english()).collect::<Vec<_>>().join(" ");
                look(object, Drawing::Refused { reason: why }, false, None, &unresolved)
            }
            PaintedKind::MarkGroup if self.overload >= Overload::Deposits => match self.bodies(painted) {
                Ok(body) => look(object, Drawing::Bodies { body: Arc::new(body) }, true, None, &unresolved),
                Err(e) => refused(e),
            },
            PaintedKind::MarkGroup => {
                let brushes = Brushes { packs: &self.packs, pinned: &self.pinned, edge_lod: self.lod, compose: BooleanBudget::default() };
                match fantasymapcraft_derive::mark_group_ink(painted, &brushes, self.paper, self.min_feature, &self.limits) {
                    Ok(ink) => {
                        // Strokes left out for their brush make the group plainer than it asks.
                        let plain = ink.plain.or_else(|| said(&ink.refused).first().map(|m| m.english()));
                        look(object, Drawing::Ink { paths: Arc::new(ink.paths), plain }, false, None, &ink.refused)
                    }
                    Err(e) => refused(e.message().english()),
                }
            }
        })
    }

    /// The brushes of `painted`'s strokes and shore tips (a polygon fill's or a settled run's,
    /// R5 CO2a: such a run is drawn smooth) no recipe is resolved for, and why, each once.
    fn refusals(&self, painted: &Painted) -> Vec<BrushRefusal> {
        let mut out: Vec<BrushRefusal> = Vec::new();
        fn tips(t: Option<&Tips>) -> impl Iterator<Item = &BrushRef> {
            t.into_iter().flat_map(|t| t.runs.iter().map(|r| &r.brush))
        }
        let brushes = painted.entries.iter().flat_map(|e| match &**e {
            EntryContent::Ribbon(r) => vec![&r.brush],
            EntryContent::Polygon(p) => tips(p.tips.as_ref()).collect(),
        });
        let runs = painted.base.iter().flat_map(|b| &b.runs).flat_map(|r| tips(r.settled.as_ref().and_then(|s| s.tips.as_ref())));
        for brush in brushes.chain(runs) {
            if !out.iter().any(|w| w.brush() == brush)
                && let Err(why) = resolve_brush(&self.pinned, &self.packs, brush)
            {
                out.push(why);
            }
        }
        out
    }

    /// What is said of `painted`'s shore tips whose recipe was found but whose edge is refused
    /// (`region::RefusedTip`, R5 CO2a: each such run drawn smooth), as `derive`'s list says it.
    /// Nothing for a stack without tips, whose styles are not looked at again.
    fn tips_refused(&self, painted: &Painted) -> Vec<Message> {
        let tipped = painted.entries.iter().any(|e| matches!(&**e, EntryContent::Polygon(p) if p.tips.is_some()))
            || painted.base.iter().flat_map(|b| &b.runs).any(|r| r.settled.as_ref().is_some_and(|s| s.tips.is_some()));
        if !tipped {
            return Vec::new();
        }
        edge_styles(painted, |b| recipe_in(&self.packs, &self.pinned, b)).map_or_else(|_| Vec::new(), |(_, u)| u.refused.iter().map(Explain::message).collect())
    }

    /// Whether `painted` has strokes and every one of them is a ribbon whose brush is `unresolved`.
    fn no_brush_found(&self, painted: &Painted, unresolved: &[BrushRefusal]) -> bool {
        !unresolved.is_empty()
            && painted.entries.iter().all(|e| match &**e {
                EntryContent::Ribbon(r) => unresolved.iter().any(|w| *w.brush() == r.brush),
                EntryContent::Polygon(_) => false,
            })
    }

    /// A land object's rough edge and water line with its coast treatment, from the previous look
    /// where it can (see the [module](super) docs), whether its water line is held back by the
    /// ladder, and why its water line or its coast treatment is left out, if it is. `None` when the
    /// job was admitted for a local derivation ([`EdgeWay::Local`]) and its edge cannot be derived
    /// locally from the previous look within the samples it may read: nothing is made through the
    /// whole outline on that room. Refused only when its edge is: a refused water line leaves the
    /// edge without one (#609).
    fn region(&self, painted: &Painted) -> Result<Option<Land>, String> {
        let say = |e: fantasymapcraft_brush::BrushError| e.message().english();
        let lod_bits = self.lod.mu_per_px.to_bits();
        let previous = self.previous.as_ref().and_then(|l| region_of(l).map(|r| (r, l))).filter(|((.., bits), _)| *bits == lod_bits);
        let styles = self.styles(painted)?;
        let changed = match &previous {
            Some(((before, ..), _)) => Some(changed_areas(before, painted, &styles, &self.styles(before)?)),
            None => None,
        };
        let detailed = match (&previous, &changed, self.edge) {
            // The same edges with the same owners and styles: the same edge.
            (Some(((_, detailed, ..), _)), Some(None), _) => Arc::clone(detailed),
            (Some(((_, detailed, ..), _)), Some(Some(dirty)), EdgeWay::Local(reads)) => {
                let previous = (&detailed.cache, dirty.as_slice());
                match derive_local_in(&painted.outline, &styles, self.lod, &self.limits, &EdgeBudget::default(), previous, reads).map_err(say)? {
                    Ok(d) => Arc::new(d),
                    Err(_) => return Ok(None),
                }
            }
            (.., EdgeWay::Local(_)) => return Ok(None),
            (Some(((_, detailed, ..), _)), Some(Some(dirty)), EdgeWay::Whole) => Arc::new(
                derive_whole_in(&painted.outline, &styles, self.lod, &self.limits, &EdgeBudget::default(), (&detailed.cache, dirty.as_slice())).map_err(say)?,
            ),
            (Some(((_, detailed, ..), _)), Some(Some(dirty)), EdgeWay::Either) => Arc::new(
                derive_in(&painted.outline, &styles, self.lod, &self.limits, &EdgeBudget::default(), Some((&detailed.cache, dirty.as_slice()))).map_err(say)?,
            ),
            _ => Arc::new(derive_edge(&painted.outline, &styles, self.lod, &self.limits, &EdgeBudget::default(), None).map_err(say)?),
        };
        let left = match &self.coast {
            Some(CoastRoom::Left(why)) => Some(why.clone()),
            _ => None,
        };
        let Some(style) = self.water else {
            return Ok(Some(Land {
                drawing: Drawing::Region { detailed, water: None, lod_bits },
                simplified: false,
                coast_left_out: left,
                water_left_out: None,
            }));
        };
        let held_back = self.overload >= Overload::Consequences && !self.water_turn;
        // The treatment's room: its meter's steps, and every `geom` operation's byte cap
        // (`hold::treatment`).
        let room = match &self.coast {
            Some(CoastRoom::Bytes { room, .. }) => *room,
            _ => 0,
        };
        let mut budget = SetBudget::default();
        budget.treatment.boolean.max_bytes = room;
        // A coast treatment's room is for one thread; a line alone is worked out on several.
        let workers = if style.coast.is_none() { Threads::up_to(LINE_THREADS).0 } else { 1 };
        let mut meter = Steps { cap: room / hold::TREATMENT_STEP_BYTES, kept: 0, pending: 0, refused: None, workers };
        let id = self.object.id();
        // The previous set, when it is the water set of the previous edge in this style (not held
        // back, its treatment not left out).
        let current = previous.as_ref().and_then(|((_, d, w, _), look)| w.filter(|w| !look.simplified && w.set_style() == style).map(|w| (d, w)));
        // The edge without its water line, which was refused (and a coast treatment, drawn beside
        // it, with it): what a person is told, and what the next look reads.
        let without_line = |detailed: Arc<Detailed>, why: WaterLeftOut| Land {
            drawing: Drawing::Region { detailed, water: None, lod_bits },
            simplified: false,
            // Whatever left it out before: more room would not bring it back without the line.
            coast_left_out: (left.is_some() || style.coast.is_some()).then(|| Message::new(COAST_BESIDE_A_REFUSED_LINE)),
            water_left_out: Some(why),
        };
        let refused_before = previous.as_ref().and_then(|(_, look)| line_refused_as_tried(look, &style));
        let made = match (current, changed) {
            (Some((_, set)), Some(None)) => Ok((Arc::clone(set), None)),
            // The line refused on this very edge: it would be again, so it is not tried.
            (_, Some(None)) if let Some(before) = refused_before => return Ok(Some(without_line(detailed, before.clone()))),
            (Some(_), _) if held_back => return Ok(Some(self.held(detailed, lod_bits))),
            (Some((before, set)), Some(Some(dirty))) => {
                let first = dirty.first().copied().unwrap_or_else(|| GridRect::new(GridPoint::new(0, 0), GridPoint::new(0, 0)));
                let step = Revision { revision: set.revision.saturating_add(1), previous: before, detailed: &detailed, dirty: first };
                set.next_or_line(&step, &dirty, &style, &self.limits, &budget, &mut meter).map(|(next, _, refused)| (Arc::new(without_spines(next)), refused))
            }
            _ if held_back => return Ok(Some(self.held(detailed, lod_bits))),
            _ => ConsequenceSet::derive_or_line(id, 1, &detailed, &style, &self.limits, &budget, &mut meter)
                .map(|(set, refused)| (Arc::new(without_spines(set)), refused)),
        };
        let (mut water, refused) = match made {
            Ok(made) => made,
            // The edge stands without its line: the next stroke's final starts from it (#609).
            // Every error here is the line's: both calls give a treatment's refusal beside the set
            // (`refused`), and what `next_or_line` then compares fails only for an edge whose
            // amplitude has no cell size, which is refused before it is made.
            Err(e) => return Ok(Some(without_line(detailed, WaterLeftOut::new(&e, style.line)))),
        };
        let left = match refused {
            // Stopped by its meter, or by an operation's byte cap: past its room.
            Some(BrushError::OverVertexBudget { vertices, allowed: 0 }) if meter.refused == Some(vertices) => Some(Message::new(COAST_PAST_ITS_ROOM)),
            Some(BrushError::Geom(GeomError::TooMuchMemory { .. })) => Some(Message::new(COAST_PAST_ITS_ROOM)),
            Some(e) => Some(coast_refused(&e)),
            // Made, but what its last operation gave took it past its room: left out too.
            None if meter.over() && water.coast.is_some() => {
                Arc::make_mut(&mut water).coast = None;
                Some(Message::new(COAST_PAST_ITS_ROOM))
            }
            None => left,
        };
        Ok(Some(Land { drawing: Drawing::Region { detailed, water: Some(water), lod_bits }, simplified: false, coast_left_out: left, water_left_out: None }))
    }

    /// The edge with the previous look's water line kept as it was (stale), and with it why its
    /// coast treatment was left out, if it was; or with none, saying nothing of a line refused on
    /// the previous edge: this edge's is tried once the ladder is back to normal, as any look held
    /// back is derived again.
    fn held(&self, detailed: Arc<Detailed>, lod_bits: u64) -> Land {
        let water = self.previous.as_ref().and_then(|l| region_of(l)).and_then(|(_, _, w, _)| w.cloned());
        let coast_left_out = self.previous.as_ref().filter(|_| water.is_some()).and_then(|l| l.coast_left_out.clone());
        Land { drawing: Drawing::Region { detailed, water, lod_bits }, simplified: true, coast_left_out, water_left_out: None }
    }

    fn styles(&self, painted: &Painted) -> Result<EdgeStyles, String> {
        edge_styles(painted, |b| recipe_in(&self.packs, &self.pinned, b)).map(|(styles, _)| styles).map_err(|e| e.message().english())
    }

    /// A mark group's plain bodies composed in stack order: each `Add` entry's body united, each
    /// `Remove` entry's body taken away from what is below it, as its ink composes. A ribbon whose
    /// brush no loaded pack has is left out, as its ink is. Each boolean within the default
    /// boolean budget.
    fn bodies(&self, painted: &Painted) -> Result<MultiPolygon, String> {
        let say = |e: &dyn Explain| e.message().english();
        let mut out = MultiPolygon::new([]);
        for entry in &painted.entries {
            let (body, mode) = match &**entry {
                EntryContent::Ribbon(r) => match recipe_in(&self.packs, &self.pinned, &r.brush) {
                    Some(recipe) => (stored_body(r, recipe, self.min_feature, &self.limits, &BodyBudget::of(&recipe.budget)).map_err(|e| say(&e))?, r.mode),
                    None => continue,
                },
                EntryContent::Polygon(p) => (p.body.clone(), p.mode),
            };
            let op = match mode {
                Mode::Add => BoolOp::Union,
                Mode::Remove => BoolOp::Difference,
            };
            out = boolean(&out, &body, op, &self.limits, &BooleanBudget::default()).map_err(|e| say(&e))?;
        }
        Ok(out)
    }
}

/// What a look says of brushes no recipe was resolved for: `derive`'s notice for each, so the
/// host says it in the same words as an export.
fn said(refused: &[BrushRefusal]) -> Vec<Message> {
    refused.iter().map(|why| fantasymapcraft_derive::Notice::of_refusal(why).message()).collect()
}

/// `set` with its treatment's lines kept without their spines (each `TreatedLine::spine` one empty
/// region, shared): nothing that reads a look draws them (`derive::coast_items` draws the areas
/// and the inks), and a set's changes are found from its areas and inks
/// (`region::ConsequenceSet::next_or_line`).
fn without_spines(mut set: ConsequenceSet) -> ConsequenceSet {
    if let Some(c) = set.coast.as_mut() {
        let lines = c.treated.ripples.iter_mut().chain(c.treated.hatching.as_mut());
        let mut empty: Option<Arc<MultiPolygon>> = None;
        for line in lines.filter(|l| !l.spine.is_empty()) {
            line.spine = Arc::clone(empty.get_or_insert_with(|| Arc::new(MultiPolygon::empty())));
        }
    }
    set
}

/// A coast treatment's meter in a derived look's job (`hold::treatment`): at most `cap` steps kept
/// charged; an operation's estimate let through ([`Meter::reserve`]: its byte cap bounds it) and
/// counted as what it settles to, the next charge refused when that took the treatment past `cap`.
struct Steps {
    cap: u64,
    /// Charged and kept.
    kept: u64,
    /// The estimate of the operation running, until it settles.
    pending: u64,
    /// The charge it refused, if it did.
    refused: Option<u64>,
    /// How many threads the set is worked out on.
    workers: usize,
}

/// The most threads a water line is worked out on.
const LINE_THREADS: usize = 12;

impl Steps {
    /// The operation that ran settles: its estimate is kept, to be given back or added to.
    fn settle(&mut self) {
        self.kept = self.kept.saturating_add(std::mem::take(&mut self.pending));
    }

    /// Past its steps (once every operation has settled).
    fn over(&self) -> bool {
        self.kept.saturating_add(self.pending) > self.cap
    }

    fn refuse(&mut self, steps: u64) -> bool {
        self.refused = Some(steps);
        false
    }
}

impl Meter for Steps {
    fn at_once(&self) -> usize {
        self.workers
    }

    fn spend(&mut self, steps: u64) -> bool {
        self.settle();
        match self.kept.checked_add(steps).filter(|k| *k <= self.cap) {
            Some(kept) => {
                self.kept = kept;
                true
            }
            None => self.refuse(steps),
        }
    }

    fn reserve(&mut self, steps: u64) -> bool {
        self.settle();
        if self.over() {
            return self.refuse(steps);
        }
        self.pending = steps;
        true
    }

    fn refund(&mut self, steps: u64) {
        self.settle();
        self.kept = self.kept.saturating_sub(steps);
    }
}

/// The water set of `look`, a land look's, if it has one.
pub(super) fn water_set_of(look: &ObjectLook) -> Option<&ConsequenceSet> {
    region_of(look).and_then(|(_, _, w, _)| w.map(|w| &**w))
}

/// Why `look`'s water line was refused on its edge, when that was in `style`'s line: on the same
/// edge it is refused again.
fn line_refused_as_tried<'a>(look: &'a ObjectLook, style: &SetStyle) -> Option<&'a WaterLeftOut> {
    look.water_left_out.as_ref().filter(|w| w.line == style.line)
}

/// Whether a job deriving `object`'s look in `style` at `lod` keeps `previous`'s water set as it
/// is (the job's own test, `DerivedJob::region`): it is the water set of the previous edge at this
/// level of detail in this style, not simplified, or that edge's water line was refused in this
/// style, and the edge is the same (the same edges with the same owners and styles). No treatment
/// is then derived.
pub(super) fn keeps_water_set(
    previous: Option<&ObjectLook>,
    object: &Object,
    style: Option<SetStyle>,
    (packs, pinned): (&[Arc<Pack>], &[PackKey]),
    lod: Lod,
) -> bool {
    let (Some(look), Some(style), Some(after)) = (previous, style, painted_of(object)) else { return false };
    let Some((before, _, set, bits)) = region_of(look) else { return false };
    let as_tried = set.is_some_and(|set| !look.simplified && set.set_style() == style) || line_refused_as_tried(look, &style).is_some();
    if bits != lod.mu_per_px.to_bits() || !as_tried {
        return false;
    }
    let styles = |p: &Painted| edge_styles(p, |b| recipe_in(packs, pinned, b)).map(|(s, _)| s).ok();
    match (styles(after), styles(before)) {
        (Some(new), Some(old)) => changed_areas(before, after, &new, &old).is_none(),
        _ => false,
    }
}
