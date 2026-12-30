//! Painted objects drawn with their brushes (P1-6): a region's rough edge, a mark group's dry ink
//! composed in stack order, and the water line of a region as its consequence. `build` calls these
//! with the [`Brushes`] it was given; each refusal is the builder's to report and draw around.

use fantasymapcraft_base::Explain;
use fantasymapcraft_base::{Limits, Mu, Seed};
use fantasymapcraft_brush::BrushError;
use fantasymapcraft_brush_model::{BrushRef, EntryContent, Mode, Painted, Recipe};
use fantasymapcraft_geom::{BooleanBudget, GridRect, MultiPolygon};
use fantasymapcraft_marks::{DryStats, InkPath, InkShapes, Level, LevelShape, MarkEntry, RibbonBudget, compose_in, ribbon_ink, stored_body};
use std::sync::Arc;

use fantasymapcraft_pack::{BrushRefusal, Pack, PackKey, WaterLineStyle, resolve_brush};
use fantasymapcraft_region::{EdgeBudget, EdgeStyle, EdgeStyles, Lod as EdgeLod, RefusedTip, derive as derive_edge, edge_styles};
use fantasymapcraft_region::{WaterBudget, WaterLine, water_line_beside};

/// The brushes painted objects are drawn with, and the level of detail of their edges.
#[derive(Clone, Copy, Debug)]
pub struct Brushes<'a> {
    /// The packs loaded, where the recipes strokes name are found ([`resolve_brush`]).
    pub packs: &'a [Arc<Pack>],
    /// The packs the map pins, exactly ([`pinned_packs`]): a brush one of them holds is taken from
    /// them.
    pub pinned: &'a [PackKey],
    /// The level of detail of region edges: map units per device pixel. [`EdgeLod::FULL`] draws
    /// every octave, as an export at any resolution may.
    pub edge_lod: EdgeLod,
    /// The budget of each boolean that composes a mark group's ink (`brush::compose`).
    pub compose: BooleanBudget,
}

impl<'a> Brushes<'a> {
    /// Those an export draws with: at full detail.
    pub fn whole(packs: &'a [Arc<Pack>], pinned: &'a [PackKey]) -> Brushes<'a> {
        Brushes { packs, pinned, edge_lod: EdgeLod::FULL, compose: BooleanBudget::default() }
    }

    /// The recipe `brush` names, as [`resolve_brush`] finds it in [`Brushes::packs`] beside
    /// [`Brushes::pinned`]: refused when no pack holds it at its version, or when the candidates
    /// define it differently.
    pub fn recipe(&self, brush: &BrushRef) -> Result<&'a Recipe, BrushRefusal> {
        resolve_brush(self.pinned, self.packs, brush)
    }
}

/// The packs `map` pins, exactly (its pack list: its look's packs and its paper's), as
/// [`Brushes::pinned`] takes them. A reference that is not a pack id pins nothing (no pack could
/// match it).
pub fn pinned_packs(map: &fantasymapcraft_doc::Map) -> Vec<PackKey> {
    map.packs()
        .iter()
        .filter_map(|r| fantasymapcraft_pack::PackId::new(r.id.as_str()).ok().map(|id| PackKey { id, version: r.version, content_hash: r.content_hash }))
        .collect()
}

/// What drawing one object found besides its geometry.
#[derive(Debug, Default)]
pub(crate) struct Found {
    /// Brushes no recipe was resolved for, and why: each brush once.
    pub refused: Vec<BrushRefusal>,
    /// Why the object is drawn plainer than its brushes ask (the first reason), if it is.
    pub plain: Option<String>,
}

impl Found {
    /// Notes a brush no recipe was resolved for, once.
    fn refuse(&mut self, why: BrushRefusal) {
        if !self.refused.iter().any(|r| r.brush() == why.brush()) {
            self.refused.push(why);
        }
    }

    fn plain(&mut self, reason: impl FnOnce() -> String) {
        if self.plain.is_none() {
            self.plain = Some(reason());
        }
    }
}

/// What a painted region's rough edge is drawn with: each owner's style as `region`'s
/// `edge_styles` resolves it through [`Brushes::recipe`] (every style smooth, its seed kept, when
/// the edge is not drawn rough), the brushes no recipe was resolved for and why (each once), and
/// the shore tips whose recipe was found but whose edge is refused (`region::RefusedTip`: each
/// run drawn smooth). `styles` is refused as `edge_styles` refuses, and then nothing is listed.
#[derive(Clone, Debug)]
pub(crate) struct EdgeInputs {
    pub(crate) styles: Result<EdgeStyles, BrushError>,
    pub(crate) refused: Vec<BrushRefusal>,
    pub(crate) tips: Vec<RefusedTip>,
}

/// The [`EdgeInputs`] of `painted` with `brushes`; with `rough` false every style smooth.
pub(crate) fn edge_inputs(painted: &Painted, brushes: &Brushes<'_>, rough: bool) -> EdgeInputs {
    match edge_styles(painted, |b| brushes.recipe(b).ok()) {
        Ok((styles, unstyled)) => {
            let mut found = Found::default();
            for brush in &unstyled.missing {
                if let Err(why) = brushes.recipe(brush) {
                    found.refuse(why);
                }
            }
            EdgeInputs { styles: Ok(if rough { styles } else { smoothed(&styles) }), refused: found.refused, tips: unstyled.refused }
        }
        Err(e) => EdgeInputs { styles: Err(e), refused: Vec::new(), tips: Vec::new() },
    }
}

/// `styles` with every style smooth, its seed kept, and its runs where they were: what a land
/// whose every brush draws smooth resolves to either way.
fn smoothed(styles: &EdgeStyles) -> EdgeStyles {
    let mut out = EdgeStyles::new();
    for (owner, style) in styles {
        match styles.runs(owner) {
            [] => out.insert(*owner, EdgeStyle::smooth(style.seed)),
            runs => out.insert_runs(*owner, runs.iter().map(|(at, s)| (*at, EdgeStyle::smooth(s.seed))).collect()),
        }
    }
    out
}

/// A region's rough edge as drawn: its detailed outline, and whether a ring or the whole outline
/// was given back as stored (its detail not found safe), so drawn smooth there.
#[derive(Clone, Debug)]
pub(crate) struct Edge {
    pub(crate) region: Arc<MultiPolygon>,
    pub(crate) smoothed: bool,
}

/// The rough edge of `painted` drawn with `styles` at `lod` under `limits` and `budget`
/// (`region::derive`, whole).
pub(crate) fn edge(painted: &Painted, styles: &EdgeStyles, lod: EdgeLod, limits: &Limits, budget: &EdgeBudget) -> Result<Edge, BrushError> {
    let detailed = derive_edge(&painted.outline, styles, lod, limits, budget, None)?;
    Ok(Edge { smoothed: detailed.stats.stored_fallback || detailed.stats.rings_kept > 0, region: Arc::new(detailed.region_in(None)) })
}

/// The water line of `land` drawn as `style` says, under `budget`, on as many threads as a coast's treatment.
pub(crate) fn water(land: &MultiPolygon, style: &WaterLineStyle, limits: &Limits, budget: &WaterBudget) -> Result<MultiPolygon, BrushError> {
    water_line_beside(land, &WaterLine::new(Mu(style.distance), Mu(style.width))?, limits, budget, crate::build::coast::treatment_threads())
}

/// The composed ink of a mark group: each `Add` ribbon's dry ink, each `Remove` entry's body as an
/// eraser, composed in stack order (`brush::compose`). A ribbon whose brush is not resolved
/// is left out and listed. A polygon entry adds no ink (marks are strokes); as an eraser its
/// polygon is its body.
///
/// A ribbon whose ink is refused (a drying limit) is drawn as its plain body at full tone, in its
/// place in the stack, so erasers above it still take from it and the other strokes keep their
/// ink; one whose body is refused too is left out. Either is said in `found`. Refused only when
/// the composition itself is (its boolean budget).
pub(crate) fn mark_ink(
    painted: &Painted,
    brushes: &Brushes<'_>,
    paper: Seed,
    min_feature: Mu,
    limits: &Limits,
    found: &mut Found,
) -> Result<Vec<InkPath<()>>, BrushError> {
    enum Part<'a> {
        Ink(InkShapes, &'a Recipe, &'a BrushRef),
        Erase(std::borrow::Cow<'a, MultiPolygon>),
    }
    let mut parts: Vec<Part<'_>> = Vec::with_capacity(painted.entries.len());
    for entry in &painted.entries {
        match &**entry {
            EntryContent::Ribbon(r) => {
                let recipe = match brushes.recipe(&r.brush) {
                    Ok(recipe) => recipe,
                    Err(why) => {
                        found.refuse(why);
                        continue;
                    }
                };
                let budget = RibbonBudget::of(recipe);
                match r.mode {
                    Mode::Add => match ribbon_ink(r, recipe, paper, min_feature, limits, &budget) {
                        Ok(ink) => parts.push(Part::Ink(ink, recipe, &r.brush)),
                        Err(e) => match stored_body(r, recipe, min_feature, limits, &budget.body) {
                            Ok(body) => {
                                found.plain(|| {
                                    format!("a stroke's texture could not be finished ({}), so it is drawn as its plain shape", e.message().english())
                                });
                                parts.push(Part::Ink(plain(body), recipe, &r.brush));
                            }
                            Err(e) => found.plain(|| format!("a stroke could not be drawn ({}), so it is left out", e.message().english())),
                        },
                    },
                    Mode::Remove => match stored_body(r, recipe, min_feature, limits, &budget.body) {
                        Ok(body) => parts.push(Part::Erase(std::borrow::Cow::Owned(body))),
                        Err(e) => found.plain(|| format!("an eraser stroke could not be drawn ({}), so it takes nothing away", e.message().english())),
                    },
                }
            }
            EntryContent::Polygon(p) if p.mode == Mode::Remove => parts.push(Part::Erase(std::borrow::Cow::Borrowed(&p.body))),
            EntryContent::Polygon(_) => {}
        }
    }
    let entries: Vec<MarkEntry<'_, ()>> = parts
        .iter()
        .map(|p| match p {
            Part::Ink(shapes, recipe, brush) => MarkEntry::Ink { shapes, compose: recipe.compose, brush, role: () },
            Part::Erase(body) => MarkEntry::Erase { body },
        })
        .collect();
    let bounds = parts
        .iter()
        .filter_map(|p| match p {
            Part::Ink(shapes, ..) => shapes.silhouette.bounds(),
            Part::Erase(_) => None,
        })
        .reduce(GridRect::union);
    let Some(rect) = bounds else { return Ok(Vec::new()) };
    compose_in(&entries, rect, limits, &brushes.compose)
}

/// A mark group's composed dry ink ([`mark_group_ink`]), with what drawing it found.
#[derive(Clone, Debug)]
pub struct MarkInk {
    /// The ink paths, in stack order.
    pub paths: Vec<InkPath<()>>,
    /// Brushes no recipe was resolved for (none at the version named, or packs that define it
    /// differently), and why: their strokes are left out.
    pub refused: Vec<BrushRefusal>,
    /// Why the group is drawn plainer than its brushes ask (the first reason), if it is.
    pub plain: Option<String>,
}

/// The composed dry ink of a painted mark group, as [`crate::build_painted_list`] draws it: each
/// `Add` ribbon's dry ink, each `Remove` entry's body as an eraser, composed in stack order (see
/// `brush::compose`); a ribbon whose ink is refused is drawn as its plain body, and said so. What
/// the engine schedules as one mark group's derived look. Refused only when the composition itself
/// is (its boolean budget).
pub fn mark_group_ink(painted: &Painted, brushes: &Brushes<'_>, paper: Seed, min_feature: Mu, limits: &Limits) -> Result<MarkInk, BrushError> {
    let mut found = Found::default();
    let paths = mark_ink(painted, brushes, paper, min_feature, limits, &mut found)?;
    Ok(MarkInk { paths, refused: found.refused, plain: found.plain })
}

/// A stroke's plain body as ink: one level, its silhouette, at full tone.
fn plain(body: MultiPolygon) -> InkShapes {
    InkShapes { levels: vec![LevelShape { level: Level::SILHOUETTE, tone: 1.0, shape: body.clone() }], silhouette: body, stats: DryStats::default() }
}
