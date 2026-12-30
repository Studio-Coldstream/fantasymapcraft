//! `land.fill_polygon`: land painted as one polygon fill.
//!
//! The rings are put on the grid and resolved by `geom` where their winding number is not zero;
//! the result is a new region object in the land layer whose brush stack is one polygon entry
//! (CONCEPT §2.5), its outline the same region with every edge owned by that entry. The object's
//! id is allocated at admission; the entry's is derived from the object (provisional until the
//! transaction commits, §2.4); the entry's seed is the transaction's, returned as the resolved
//! seed.

use fantasymapcraft_base::Limits;
use fantasymapcraft_base::units::Mu;
use fantasymapcraft_brush_model::outline::OwnerInterval;
use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Outline, Owner, OwnerSpan, Painted, PolygonEntry};
use fantasymapcraft_doc::{CoreKind, Map, ObjectContent, PaintedKind, Payload};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{layer_id, rect_json};
use crate::error::ToolError;
use crate::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use crate::tx::{Authority, Key, Keys, ReadWriteSet, Tx};

/// The most rings one fill takes.
pub const MAX_RINGS: usize = 1024;
/// The most points in all its rings.
pub const MAX_POINTS: usize = 100_000;
/// The brush a polygon fill names (provisional: packs define land brushes from P1).
pub const FILL_BRUSH: &str = "land.fill";
/// Land over the page reaches past it by this part of its longer side.
const PAST_PAGE: i64 = 32;
/// Its version.
pub const FILL_BRUSH_VERSION: u32 = 1;

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: "land.fill_polygon",
    title: "Fill land polygon",
    summary: "Paints land as one polygon fill: an outer ring and holes, in map units, where the winding number is not zero; or, with no rings, over the whole page and a little past it, for a map of an inland region.",
    beginner: "Add land in the shape you give.",
    area: Area::Land,
    modes: ModeSet::WORLD,
    effects: Effects::EDITS,
    params: Params::of::<FillPolygon>(),
    // 100,000 points of two numbers each, written out.
    limits: ParamLimits { max_bytes: 4 << 20, max_depth: 4 },
    status: Status::Ready,
    deps: fill_deps,
    run: fill,
}];

/// `land.fill_polygon`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FillPolygon {
    /// 1 to 1024 rings of at least 3 points `[x, y]` in map units; 100,000 points in all. Left out, the whole page and a
    /// little past it, so that no coast shows.
    #[serde(default)]
    pub rings: Option<Vec<Vec<[f64; 2]>>>,
    /// The user layer to paint into; the land layer's current one when left out.
    #[serde(default)]
    pub layer: Option<u64>,
}

impl ParamType for FillPolygon {
    fn check(&self) -> Result<(), ToolError> {
        let rings = self.rings.as_deref().unwrap_or_default();
        if self.rings.is_some() && !(1..=MAX_RINGS).contains(&rings.len()) {
            return Err(crate::invalid!("rings", "must hold 1 to 1024 rings"));
        }
        let mut total = 0usize;
        for ring in rings {
            if ring.len() < 3 {
                return Err(crate::invalid!("rings", "must have at least 3 points each"));
            }
            total = total.saturating_add(ring.len());
            if ring.iter().flatten().any(|v| !v.is_finite()) {
                return Err(crate::invalid!("rings", "must have finite coordinates"));
            }
        }
        if total > MAX_POINTS {
            return Err(crate::invalid!("rings", "must have at most 100000 points in all"));
        }
        if self.layer == Some(0) {
            return Err(crate::invalid!("layer", "must be a layer id, which is never 0"));
        }
        Ok(())
    }
}

/// Reads and writes the land layer; takes the object's id.
fn fill_deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(Keys::of([Key::Core(CoreKind::WorldLand)]), 1)
}

fn failed(e: &dyn fantasymapcraft_base::Explain) -> ToolError {
    ToolError::from_explain(e)
}

/// The corners of `page`, each moved out by a part of its longer side, where the map's `limits` allow it.
fn past_page(page: GridRect, limits: &Limits) -> Vec<GridPoint> {
    let (min, max) = (page.min(), page.max());
    let by = (max.x.saturating_sub(min.x)).max(max.y.saturating_sub(min.y)) / PAST_PAGE;
    let corners = |by: i64| {
        let (x, y) = ([min.x.saturating_sub(by), max.x.saturating_add(by)], [min.y.saturating_sub(by), max.y.saturating_add(by)]);
        vec![GridPoint::new(x[0], y[0]), GridPoint::new(x[1], y[0]), GridPoint::new(x[1], y[1]), GridPoint::new(x[0], y[1])]
    };
    let out = corners(by);
    if out.iter().all(|q| q.check(limits).is_ok()) { out } else { corners(0) }
}

fn fill(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<FillPolygon>(params)?;
    let layer = p.layer.map(|raw| layer_id("layer", raw)).transpose()?;
    let limits = tx.map()?.meta().limits;
    let rings = p.rings.as_deref().unwrap_or_default();
    let mut loops = Vec::with_capacity(rings.len().max(1));
    if p.rings.is_none() {
        loops.push(past_page(tx.map()?.meta().extent, &limits));
    }
    for ring in rings {
        let points = ring
            .iter()
            .map(|&[x, y]| {
                let q = GridPoint::from_mu(Mu(x), Mu(y)).map_err(|e| failed(&e))?;
                q.check(&limits).map_err(|e| failed(&e))?;
                Ok(q)
            })
            .collect::<Result<Vec<_>, ToolError>>()?;
        loops.push(points);
    }
    if tx.cancel().is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let body = MultiPolygon::from_loops(&loops, &limits, &BooleanBudget::default()).map_err(|e| failed(&e))?;
    let bounds = body.bounds().ok_or(crate::invalid!("rings", "enclose no area"))?;
    let object = tx.allocate()?;
    let entry = tx.provisional_id(object, 0)?;
    let seed = tx.transaction_seed()?;
    // Every edge of the outline is the same edge of the body: owned by the entry, whole.
    let mut segment = 0u32;
    let mut spans = Vec::new();
    for ring in body.rings() {
        let mut owned = Vec::with_capacity(ring.points().len());
        for &from in ring.points() {
            owned.push(OwnerSpan { from, interval: OwnerInterval { owner: Owner::Entry(entry), segment, t: [0.0, 1.0] } });
            segment = segment.checked_add(1).ok_or(crate::invalid!("rings", "have too many points"))?;
        }
        spans.push(owned);
    }
    let outline = Outline::new(body.clone(), spans).map_err(|e| failed(&e))?;
    let brush = BrushRef { id: BrushId::new(FILL_BRUSH).map_err(|e| failed(&e))?, version: FILL_BRUSH_VERSION };
    let fill = PolygonEntry { id: entry, brush, seed, mode: Mode::Add, body, tips: None };
    let painted = Painted { base: None, entries: vec![Entry::polygon(fill).map_err(|e| failed(&e))?], outline };
    let content = ObjectContent::new("Land", Payload::Painted { kind: PaintedKind::Region, painted });
    tx.apply(Patch::ObjectInsert { core: CoreKind::WorldLand, layer, id: object, content })?;
    tx.report_id("object", object)?;
    tx.report_id("entry", entry)?;
    tx.report_seed(seed)?;
    Ok(Outcome::value(json!({ "bounds": rect_json(bounds) })))
}
