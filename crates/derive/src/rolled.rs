//! The rolled paper (D239 RP2d): the mesh of a map's rolled sheet, for a back end to draw with the
//! flat picture on it (`render::rolled`).

use fantasymapcraft_base::Parallel;
use fantasymapcraft_doc::{Map, PaperSheet};
use fantasymapcraft_geom::GridRect;
use fantasymapcraft_paper::roll::{self, Beyond, MAX_COLUMN_SAMPLES, MAX_COLUMNS, MAX_MESH_VERTICES, RolledMesh};
use fantasymapcraft_paper::{Drawn, sheet_points, tint_colour};

use crate::{DeriveError, Work};

/// The mesh of a map's rolled sheet, and the paper's colour for its back.
#[derive(Clone, Debug)]
pub struct RolledPaper {
    pub mesh: RolledMesh,
    /// Past which lines the paper is no longer the flat map's: a point on each and the unit vector across it, outward. Where a
    /// roll starts, for there the paper leaves the sheet; or the map's own edge, where the sheet reaches past it (D330).
    pub starts: Vec<([f64; 2], [f64; 2])>,
    pub back: [u8; 3],
}

/// The sheet of `map` where that is larger than its page (D330, `RollSurface::whole_map`): `None` for a map that runs into its rolls or
/// has none, and for one with no room for more paper ([`no_room`]).
pub fn beyond(map: &Map) -> Option<Beyond> {
    let paper = map.paper()?;
    let beyond =
        roll::beyond(paper.surface.as_ref()?, Drawn::of(&paper.params, paper.recipe_version).wear, map.meta().extent, crate::frame_inside(map).is_some())?;
    let most = map.meta().limits.max_extent_quanta();
    let fits = |r: GridRect| r.min().x >= -most && r.min().y >= -most && r.max().x <= most && r.max().y <= most;
    (fits(beyond.sheet) && fits(beyond.seen)).then_some(beyond)
}

/// Whether `map` is to lie whole beside its rolls but reaches so far that no more paper fits past it within what a map may hold. Its sheet
/// is then drawn flat, said ([`crate::Notice::NoRoomForRolls`]): rolled it would hide what it was not to.
pub fn no_room(map: &Map) -> bool {
    map.paper().and_then(|p| p.surface.as_ref()).is_some_and(|s| s.whole_map) && beyond(map).is_none()
}

/// The page the paper of `map` is made on: the map's, or the larger one of its [`beyond`].
pub fn sheet_page(map: &Map) -> GridRect {
    beyond(map).map_or(map.meta().extent, |b| b.sheet)
}

/// The grid steps across the page's shorter side of a rolled sheet's mesh, before
/// `paper::roll::mesh` coarsens it to its bound.
pub const MESH_STEPS: f64 = 400.0;

/// What a vertex of a mesh holds: its place, flat place and normal, and two triangles.
const VERTEX_BYTES: u64 = 24 + 16 + 24 + 2 * 12;

/// The bytes a mesh of at most [`MAX_MESH_VERTICES`] holds.
pub const MAX_MESH_BYTES: u64 = MAX_MESH_VERTICES as u64 * VERTEX_BYTES;

/// The most bytes the mesh of a rolled sheet on `page` holds: its grid's vertices, a step more each
/// way (the sheet lies within its page).
pub fn mesh_bytes(page: GridRect) -> u64 {
    let (w, h) = (page.max().x as f64 - page.min().x as f64, page.max().y as f64 - page.min().y as f64);
    let step = w.min(h) / MESH_STEPS;
    let vertices = ((w / step).ceil() + 1.0) * ((h / step).ceil() + 1.0);
    (vertices.clamp(0.0, MAX_MESH_VERTICES as f64) as u64).saturating_mul(VERTEX_BYTES)
}

/// What making a sheet holds besides its points: the booleans' working copies of its edge, which
/// has at most `paper::MAX_SAMPLES` samples.
const SHEET_FIXED: u64 = 3 << 20;

/// The most bytes making the sheet `paper` asks for on `page` holds, and the sheet with it: 32 a
/// point (16 stored, the rest its regions' growth and the copies a boolean works on) of at most
/// [`sheet_points`]. Counted at under half of it, but for a sheet with little beside its edge, from
/// a bare sheet to the most worn, square to 16 times as long as wide.
pub fn sheet_bytes(paper: &PaperSheet, page: GridRect) -> u64 {
    sheet_points(paper, page).saturating_mul(32).saturating_add(SHEET_FIXED)
}

/// The most bytes making a rolled sheet's mesh on `page` holds at once beside the map: a sheet of
/// its own, its rolls' tables (a column's samples, the probe beside them, 24 bytes each) and the
/// mesh twice (its rows as they are made, then the whole). A flat sheet has no
/// rolls and no mesh.
pub fn making_bytes(paper: &PaperSheet, page: GridRect) -> u64 {
    let rolls = paper.surface.as_ref().map_or(0, |s| [s.edges.top, s.edges.bottom, s.edges.left, s.edges.right].into_iter().filter(|on| *on).count() as u64);
    let tables = rolls * (MAX_COLUMNS as u64 * MAX_COLUMN_SAMPLES as u64 + 65_536) * 24;
    let mesh = if rolls > 0 { mesh_bytes(page).saturating_mul(2) } else { 0 };
    sheet_bytes(paper, page).saturating_add(tables).saturating_add(mesh)
}

/// The colour of the back of `map`'s sheet, flat or rolled: its paper's, aged, without its marks;
/// white when the map has no paper.
pub fn paper_back(map: &Map) -> [u8; 3] {
    map.paper().map_or([255; 3], |p| {
        let [r, g, b, _] = tint_colour(Drawn::of(&p.params, p.recipe_version).tint).0;
        [r, g, b]
    })
}

/// The rolled sheet of `map`: its rolls from the sheet's outline and the mesh over the page; none
/// when the map has no paper, its paper is not rolled, there is no room for the rolls ([`no_room`]) or the sheet cannot be made (the
/// flat sheet then says why). Charges `work` the sheet's walk and the mesh's vertices before making them.
pub fn rolled_paper(map: &Map, workers: &dyn Parallel, work: &mut Work<'_>) -> Result<Option<RolledPaper>, DeriveError> {
    let Some(paper) = map.paper() else { return Ok(None) };
    let Some(surface) = paper.surface.as_ref().filter(|_| !no_room(map)) else { return Ok(None) };
    let (own, page) = (map.meta().extent, sheet_page(map));
    work.spend(MAX_MESH_VERTICES as u64)?;
    let Ok(sheet) = fantasymapcraft_paper::sheet(paper, page, &map.meta().limits, workers) else { return Ok(None) };
    let rolls = roll::rolls(surface, sheet.drawn.wear, own, beyond(map).as_ref(), &sheet.outline, workers);
    let short = (page.max().x as f64 - page.min().x as f64).min(page.max().y as f64 - page.min().y as f64);
    let Some(mesh) = roll::mesh(&rolls, &sheet.outline, short / MESH_STEPS, workers) else { return Ok(None) };
    let starts = rolls.iter().map(|r| if surface.whole_map { r.edge.of(own) } else { (r.origin, r.outward) }).collect();
    Ok(Some(RolledPaper { mesh, starts, back: paper_back(map) }))
}
