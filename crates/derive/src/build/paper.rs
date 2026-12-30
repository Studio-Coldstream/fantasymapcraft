//! The paper sheet (R5 PA2) and the World sea fill (D166): the weathered sheet `paper` makes from
//! the map's paper on the page the map's extent gives, its clip, its item at the bottom of the
//! paper layer, and on a World map whose look gives `world.water` a fill, the sea fill there.
//!
//! `paper` makes the trim outline (edge displacement and wear) and the age tint; this module only
//! places, clips, paints and orders them. The sheet is filled in the look's paper fill aged by the
//! tint (`paper::aged_colour`, D105: a fresh sheet keeps the look's colour), or, when the look gives
//! the paper no fill, in `paper`'s own colour, reported (`Notice::MissingRole`). On a World map
//! whose look gives `world.water` a fill, the sea is drawn over the same outline (the map's page
//! when there is no paper) in that unaged fill — matching rivers and water-layer lakes so all water
//! is one colour while the age tint applies only to the paper's base colour (D105). When the water
//! fill is opaque it replaces the sheet fill item (keeping `MissingRole` reporting); when
//! translucent it is drawn right after the sheet so the aged paper shows through. Both lie in the
//! paper layer, below land, so wet Land and Sea strokes on the GPU canvas reveal or cover the sea
//! without extra passes, hiding Paper hides the sea too, and the tint never reaches the layers
//! above. A City map with no paper is its page in the look's paper fill, unaged.
//!
//! With `clip_to_paper` (D17, D17a) the trimmed outline is also the clip of every core
//! layer: content past the ragged edge is not drawn, on every back end alike. The paper's marks
//! (stains, foxing, a burnt edge's char; `paper`'s recipes 2 to 4) are one group of the paper
//! layer clipped to the sheet (D240): just above the sheet by default, so everything painted lies
//! over them, or with the map's `paper_marks` set over everything, after every other layer; not
//! at all when hidden or when the paper layer is. What the paper asks for and `paper` does not
//! draw yet (folds, grain, the roll, and what an older recipe does not make) is reported, one
//! notice each, and so is a frame.
//!
//! **Bounds before work.** The sheet's vertex budget (`paper::MAX_SAMPLES`) is charged before
//! `paper` runs; `paper` checks the page against the map's limits and its own smallest side before
//! any work. A sheet `paper` refuses is drawn as the flat page in the look's paper fill and
//! reported ([`Notice::FlatPaper`]), never left out.

use std::sync::Arc;

use fantasymapcraft_base::{Explain, Limits, Parallel, blake3};
use fantasymapcraft_doc::{CoreKind, PackItemRef, PaperParams, PaperSheet, RollSurface};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_pack::Colour;
use fantasymapcraft_paper::MAX_SAMPLES;

use super::plumbing::{Cx, Layer, Notes, rect_region, scan, steps};
use super::{Notice, Role};
use crate::list::{ClipRef, Item, Opacity, Paint, PathStyle};
use crate::symbols::Pattern;
use crate::{DeriveError, Work};

/// The sheet as drawn: its outline, and the tint `paper` drew it with and its own colour at that
/// tint (none for the flat page, which takes the look's paper fill as it is).
pub(super) struct Sheet {
    region: Arc<MultiPolygon>,
    aged: Option<(f64, Colour)>,
    /// The sheet made, with its marks (stains, foxing, char, folds, in drawing order, D240) and
    /// the grain's tiles, repeated over the sheet beneath them; `None` for a flat sheet.
    made: Option<Arc<fantasymapcraft_paper::Sheet>>,
}

impl Sheet {
    /// Its outline.
    pub(super) fn region(&self) -> &Arc<MultiPolygon> {
        &self.region
    }

    fn marks(&self) -> &[fantasymapcraft_paper::stain::Mark] {
        self.made.as_ref().map_or(&[], |m| &m.marks)
    }

    fn grain(&self) -> &[fantasymapcraft_paper::grain::GrainTile] {
        self.made.as_ref().map_or(&[], |m| &m.grain)
    }
}

/// What a sheet is made from: everything [`fantasymapcraft_paper::sheet`] reads but its workers,
/// which change how fast it is made, never what.
#[derive(PartialEq)]
pub(super) struct Made {
    /// With its marks and grain, or [`fantasymapcraft_paper::bare_sheet`]'s.
    marked: bool,
    paper: PaperSheet,
    page: GridRect,
    limits: Limits,
}

/// A sheet kept, and its outline as a list holds it.
pub(super) type KeptSheet = (Arc<fantasymapcraft_paper::Sheet>, Arc<MultiPolygon>);

/// The sheet `paper` makes on `page`, and its outline: found in `sheets` when it was kept there.
/// `marked` is whether its marks and grain are drawn.
fn made(
    sheets: Option<&super::kept::Sheets>,
    marked: bool,
    paper: &PaperSheet,
    page: GridRect,
    limits: &Limits,
    workers: &dyn Parallel,
) -> Result<KeptSheet, fantasymapcraft_paper::PaperError> {
    // The outline is taken out of the sheet, so a list's region is the one copy kept.
    let make = || {
        let make = if marked { fantasymapcraft_paper::sheet } else { fantasymapcraft_paper::bare_sheet };
        make(paper, page, limits, workers).map(|mut sheet| {
            let outline = Arc::new(std::mem::take(&mut sheet.outline));
            (Arc::new(sheet), outline)
        })
    };
    match sheets {
        Some(kept) => kept.sheet(Made { marked, paper: paper.clone(), page, limits: *limits }, make),
        None => make(),
    }
}

// A grain tile is always a pattern derive accepts.
const _: () = assert!(fantasymapcraft_paper::grain::MAX_TILE_POINTS <= crate::symbols::MAX_PATTERN_POINTS);

/// The sheet (when the map has paper) and the clip to it (when the map clips to paper).
pub(super) fn sheet_and_clip(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>) -> Result<(Option<Sheet>, Option<ClipRef>), DeriveError> {
    let map = cx.map;
    let Some(paper) = map.paper() else { return Ok((None, None)) };
    let page = crate::rolled::sheet_page(map);
    let no_room = crate::rolled::no_room(map);
    if no_room {
        notes.colours.notices.insert(Notice::NoRoomForRolls);
    }
    // The most vertices `paper` walks, and the boolean that makes them a region; and, when its
    // recipe makes stains, foxing or char, the most points they are built from.
    use fantasymapcraft_paper::{
        BURN_FROM, FIBRES_FROM, FOLDS_FROM, FOXING_FROM, GRAIN_FROM, MOTTLE_FROM, STAINS_FROM, TONE_FROM, edge, fibre, fold, fox, grain, mottle, stain, tone,
    };
    let marked = !cx.leave.paper_marks && map.settings().paper_marks().visible;
    let stained = marked && paper.recipe_version >= STAINS_FROM && paper.params.stains > 0.0;
    let foxed = marked && paper.recipe_version >= FOXING_FROM && paper.params.foxing > 0.0;
    let burnt = marked && paper.recipe_version >= BURN_FROM && paper.params.burn > 0.0;
    let grained = marked && paper.recipe_version >= GRAIN_FROM && paper.params.grain > 0.0;
    let mottled = marked && paper.recipe_version >= MOTTLE_FROM && paper.params.age > 0.0;
    let toned = marked && paper.recipe_version >= TONE_FROM && paper.params.age > 0.0;
    let folded = marked && paper.recipe_version >= FOLDS_FROM && (paper.params.folds.cols > 0 || paper.params.folds.rows > 0);
    work.spend(steps(MAX_SAMPLES))?;
    if stained {
        work.spend(stain::MAX_STAIN_POINTS)?;
    }
    if foxed {
        work.spend(fox::MAX_FOX_POINTS)?;
    }
    if burnt {
        work.spend(edge::MAX_CHAR_POINTS)?;
    }
    if folded {
        work.spend(fold::MAX_FOLD_POINTS)?;
    }
    if grained {
        work.spend(grain::MAX_GRAIN_POINTS)?;
        if paper.recipe_version >= FIBRES_FROM {
            work.spend(fibre::MAX_FIBRE_POINTS)?;
        }
    }
    if mottled {
        work.spend(mottle::MAX_MOTTLE_POINTS)?;
    }
    if toned {
        work.spend(tone::MAX_TONE_POINTS + edge::MAX_RIM_POINTS)?;
    }
    let sheet = match made(cx.given.and_then(|g| g.sheets()), marked, paper, page, &cx.limits, cx.workers) {
        Ok((made, region)) => {
            // The one says all of the roll there is to say.
            let not_drawn = made.not_drawn.iter().filter(|what| !no_room || **what != fantasymapcraft_paper::NotDrawn::Roll);
            notes.colours.notices.extend(not_drawn.map(|&what| Notice::PaperNotDrawn { what }));
            Sheet { region, aged: Some((made.drawn.tint, made.colour)), made: Some(made) }
        }
        Err(e) => {
            notes.colours.notices.insert(Notice::FlatPaper { reason: e.message().english() });
            Sheet { region: Arc::new(rect_region(map, page)?), aged: None, made: None }
        }
    };
    let clip = if map.settings().clip_to_paper { Some(notes.defs.add_clip(Arc::clone(&sheet.region))?) } else { None };
    Ok((Some(sheet), clip))
}

/// The paper's marks as one group of the paper layer `kind`, clipped to the sheet whether or not
/// the map clips to paper (they belong to the sheet), when they are shown and meet the region
/// (D240), unless the list leaves them out: stains, foxing and char, each mark a translucent fill,
/// in `paper`'s order. Only `within` the part of the sheet given, when one is.
pub(super) fn marks(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    work: &mut Work<'_>,
    sheet: &Sheet,
    kind: CoreKind,
    within: Option<&Arc<MultiPolygon>>,
) -> Result<Option<Item>, DeriveError> {
    if cx.leave.paper_marks || (sheet.marks().is_empty() && sheet.grain().is_empty()) || !cx.map.settings().paper_marks().visible {
        return Ok(None);
    }
    let mut items = Vec::new();
    // The grain first: each tile a pattern repeated over the sheet.
    if !sheet.grain().is_empty() && scan(&sheet.region, work)?.is_some_and(|b| b.intersects(&cx.region)) {
        for tile in sheet.grain() {
            let marks = tile.marks.iter().map(|m| (Arc::new(m.region.clone()), m.colour)).collect();
            let pattern = notes.defs.add_pattern(Arc::new(Pattern::new(GridPoint::new(tile.side, tile.side), None, marks)?))?;
            notes.count_items(1, work)?;
            items.push(Item::Path { geom: Arc::clone(&sheet.region), style: PathStyle::Fill, paint: Paint::Pattern(pattern) });
        }
    }
    for mark in sheet.marks() {
        if scan(&mark.region, work)?.is_some_and(|b| b.intersects(&cx.region)) {
            notes.count_items(1, work)?;
            items.push(Item::Path { geom: Arc::new(mark.region.clone()), style: PathStyle::Fill, paint: Paint::Solid(mark.colour) });
        }
    }
    if items.is_empty() {
        return Ok(None);
    }
    let clip = notes.defs.add_clip(Arc::clone(within.unwrap_or(&sheet.region)))?;
    notes.count_items(1, work)?;
    Ok(Some(Item::Group { layer: kind, object: None, consequence: false, opacity: Opacity::OPAQUE, clip: Some(clip), items }))
}

/// Draws the sheet (when the map has paper) and, on a World map whose look gives `world.water` a
/// fill, the unaged sea fill into the paper layer `lay`, when they meet the region. An opaque
/// water fill replaces the sheet fill item (keeping `MissingRole` notices); a translucent one is
/// drawn right after the sheet.
///
/// Inside `ended`, when a frame ends the map (`build/finish.rs`), only. Beyond it a World map's sheet, or its page, is the colour of
/// bare land (D309), so the frame lies on one sheet with no step in tone at it: the paper's own colour is not the land's, and age
/// darkens it and never the land. The marks run on past the frame where they lie over everything; where they lie under the map they
/// end at the frame, for the land inside it covers them too. A town stands on its paper, so its sheet is the same on both sides.
pub(super) fn draw(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    lay: &mut Layer,
    work: &mut Work<'_>,
    sheet: Option<&Sheet>,
    ended: Option<&Arc<MultiPolygon>>,
) -> Result<(), DeriveError> {
    let sea_fill = (lay.kind == CoreKind::WorldPaper).then(|| notes.colours.colour(CoreKind::WorldWater, Role::Fill)).flatten();
    match sheet {
        Some(sheet) => {
            if scan(&sheet.region, work)?.is_some_and(|b| b.intersects(&cx.region)) {
                // What is seen past a frame that ends the map: the land's colour, as the look or the map gives it.
                let beyond = ended.filter(|_| lay.kind == CoreKind::WorldPaper).zip(notes.colours.colour(CoreKind::WorldLand, Role::Fill));
                let paint = match sheet.aged {
                    Some((tint, own)) => match notes.colours.colour(lay.kind, Role::Fill) {
                        Some(base) => Paint::Solid(fantasymapcraft_paper::aged_colour(base, tint)),
                        None => {
                            notes.colours.notices.insert(Notice::MissingRole { layer: lay.kind, role: Role::Fill });
                            Paint::Solid(own)
                        }
                    },
                    None => *lay.fill.get_or_insert_with(|| Paint::Solid(notes.colours.fill(lay.kind))),
                };
                match sea_fill {
                    fill if let Some((inside, land)) = beyond => {
                        notes.count_items(3, work)?;
                        let path = |geom: &Arc<MultiPolygon>, paint| Item::Path { geom: Arc::clone(geom), style: PathStyle::Fill, paint };
                        lay.items.push(path(&sheet.region, Paint::Solid(land)));
                        // Paper under a sea that lets it through, or where there is no sea.
                        if fill.is_none_or(|water| water.0[3] < 255) {
                            lay.items.push(path(inside, paint));
                        }
                        lay.items.extend(fill.map(|water| path(inside, Paint::Solid(water))));
                    }
                    Some(water) if water.0[3] == 255 && ended.is_none() => {
                        notes.count_items(1, work)?;
                        lay.items.push(Item::Path { geom: Arc::clone(&sheet.region), style: PathStyle::Fill, paint: Paint::Solid(water) });
                    }
                    Some(water) => {
                        notes.count_items(2, work)?;
                        lay.items.push(Item::Path { geom: Arc::clone(&sheet.region), style: PathStyle::Fill, paint });
                        let sea = Arc::clone(ended.unwrap_or(&sheet.region));
                        lay.items.push(Item::Path { geom: sea, style: PathStyle::Fill, paint: Paint::Solid(water) });
                    }
                    None => {
                        notes.count_items(1, work)?;
                        lay.items.push(Item::Path { geom: Arc::clone(&sheet.region), style: PathStyle::Fill, paint });
                    }
                }
            }
            // Just above the paper (D240's default): under everything painted on the map.
            if !cx.map.settings().paper_marks().over_all
                && let Some(group) = marks(cx, notes, work, sheet, lay.kind, ended.filter(|_| lay.kind == CoreKind::WorldPaper))?
            {
                lay.items.push(group);
            }
        }
        None => {
            // A town without paper stands on its look's paper colour: its grass is drawn thinly over it, and would be see-through.
            let town = (lay.kind == CoreKind::CityPaper).then(|| notes.colours.colour(lay.kind, Role::Fill)).flatten();
            if let Some(page_fill) = sea_fill.or(town) {
                let page = cx.map.meta().extent;
                if page.intersects(&cx.region) {
                    let region = Arc::new(rect_region(cx.map, page)?);
                    if scan(&region, work)?.is_some_and(|b| b.intersects(&cx.region)) {
                        notes.count_items(2, work)?;
                        let inside = match ended {
                            // The page beyond the frame, as a sheet is there.
                            Some(inside) => {
                                let land = if lay.kind == CoreKind::WorldPaper { notes.colours.colour(CoreKind::WorldLand, Role::Fill) } else { None };
                                let beyond = land.unwrap_or_else(|| notes.colours.fill(lay.kind));
                                lay.items.push(Item::Path { geom: region, style: PathStyle::Fill, paint: Paint::Solid(beyond) });
                                Arc::clone(inside)
                            }
                            None => region,
                        };
                        lay.items.push(Item::Path { geom: inside, style: PathStyle::Fill, paint: Paint::Solid(page_fill) });
                    }
                }
            }
        }
    }
    Ok(())
}

/// A digest of everything about the map's paper that the sheet, its clip and its notices are made
/// from: the display list's cache key (`build/derivation.rs`), so a change of the paper is a new
/// list.
pub(super) fn digest(paper: Option<&PaperSheet>) -> [u8; 32] {
    let mut h = blake3::Hasher::new_derive_key(b"fantasymapcraft derive display_list paper v1");
    let Some(PaperSheet { id, preset, recipe_version, params, seed, surface }) = paper else {
        h.update(&[0]);
        return h.finalize();
    };
    let item = |h: &mut blake3::Hasher, r: &PackItemRef| {
        for s in [r.pack.as_str(), r.id.as_str()] {
            h.update(&steps(s.len()).to_le_bytes()).update(s.as_bytes());
        }
    };
    h.update(&[1]).update(&id.raw().to_le_bytes());
    item(&mut h, preset);
    h.update(&recipe_version.to_le_bytes()).update(&seed.0.to_le_bytes());
    let PaperParams { age, edge_jaggedness, edge_wear, stains, foxing, folds, burn, tint, grain } = params;
    for v in [age, edge_jaggedness, edge_wear, stains, foxing, burn, tint, grain] {
        h.update(&v.to_bits().to_le_bytes());
    }
    h.update(&[folds.cols, folds.rows]);
    match surface {
        Some(RollSurface { turns, looseness, taper, skew, waviness, edges, corner_curl, end_flare, seed, whole_map }) => {
            h.update(&[1]);
            for v in [turns, looseness, taper, skew, waviness, corner_curl, &end_flare[0], &end_flare[1]] {
                h.update(&v.to_bits().to_le_bytes());
            }
            h.update(&[u8::from(edges.top), u8::from(edges.bottom), u8::from(edges.left), u8::from(edges.right)])
                .update(&seed.0.to_le_bytes())
                .update(&[u8::from(*whole_map)]);
        }
        None => {
            h.update(&[0]);
        }
    }
    h.finalize()
}
