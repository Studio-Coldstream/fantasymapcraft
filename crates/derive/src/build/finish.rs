//! The scale bar and the frame (R5 EX3; N-W-14, E6.3).
//!
//! **The scale bar**: boxes of one length in turn filled with ink and paper,
//! the distance at their ends above them and the unit after them.
//!
//! **What it measures.** The bar is drawn exactly as long as it is stored
//! ([`ScaleBar::length_mu`]): no scale of the map, a layer or the bar changes its length. Its
//! figures are worked out here from what one map unit measures
//! ([`fantasymapcraft_doc::MapDistance`]), so they stay true when that changes. On a map that does
//! not say, they count map units. A figure has at most four digits that count, and figures that
//! would run into each other are left out, the first and the last kept.
//!
//! **How it looks.** Its figures are drawn as names are ([`super::labels`]): the bar's style is a
//! text style, with its faces, halo and reports, and follows the map scale as names do. The
//! bar's height follows the figures' size, its ink is their colour and its light boxes are the
//! look's paper (left open when the look has none).
//!
//! **The frame** ([`FrameStyle`]) goes round the map's page, its outer edge as far inside the
//! page's edge as the map stores, in the look's ink. Its lines and boxes are parts of the page's
//! shorter side, all of them times the frame's own thickness, so it looks the same on a small map
//! and a large one. The boxes of a checked frame
//! are fitted to each side: dark corners, light boxes next to them, so that all four sides match.
//! What lies outside it is drawn as ever, unless the frame ends the map (D291; [`fantasymapcraft_doc::FrameOutside`], [`ended`]): then the
//! map's own layers are cut at its outer line and only the paper is seen beyond it, with its age and its marks; the Finish layer,
//! where a title or a compass may lie across the frame, is not cut. Its corners may have an ornament (D290; [`fantasymapcraft_doc::FrameCorners`]): the look's
//! drawing for the slot, or that of a pack the map is filled from, drawn for the lower left corner and turned a quarter turn
//! at a time for the others, painted by the look as a placed symbol is and as large as the frame asks, whatever the map's
//! scale; the lines stop short of it on every side, but go on into one made of the frame's own lines ([`super::joins`]). A frame with little room inside has smaller ones, and one with none is drawn without them. Without a drawing for the kind of map the lines meet too; both are reported. A frame with no room inside, or one this version does not
//! know, is reported.
//!
//! **The key of places** (R6 C8, N-C-12; [`PlaceKey`]): each place `doc` numbers
//! ([`fantasymapcraft_doc::finish::numbered`]) gets its number on it, in a light disc ringed in the
//! ink, and the key lists them on a light panel ringed in the ink at its corner: its heading, then
//! each number and name, in columns of at most [`KEY_ROWS`]. Its text is drawn as names are, in the
//! key's style, the entries and the numbers smaller ([`KEY_ENTRY`], [`KEY_NUMBER`]); the panel is
//! sized by the text as laid out, so it fits whatever the fonts. Its ink is the style's text
//! colour, its light the style's halo colour (the look's paper when the style has no halo, white
//! when the look has none either: a town's look has no paper role).

use std::sync::Arc;

use fantasymapcraft_base::{ObjectId, QUANTA_PER_MU, blake3, canon};
use fantasymapcraft_doc::{
    Align, CoreKind, Decoration, Frame, FrameOutside, FrameStyle, Label, LabelAnchor, LabelOverrides, Map, MapDistance, MapKind, Payload, PayloadKind,
    PlaceKey, RefId, ScaleBar,
};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::{Colour, Role as PaintRole};

use super::instances;
use super::joins;
use super::labels;
use super::plumbing::{Cx, Layer, Notes, group, steps};
use crate::list::{ClipRef, Item, Paint, PathStyle};
use crate::{DeriveError, Work};

/// The size of the figures and the unit beside a name in the same style: they stand behind the
/// map's names.
const SMALLER: f64 = 0.55;
/// The bar's height, in the size of its figures.
const HEIGHT: f64 = 0.5;
/// The ink round a light box, above and below it.
const EDGE: f64 = 0.07;
/// How far the middle of the figures is above the bar (a name stands about its point).
const RAISED: f64 = 0.65;
/// How far the unit is from the bar's end.
const APART: f64 = 0.6;
/// The room a figure's character is counted to take, with its part of the space between two.
const CHARACTER: f64 = 0.75;

/// What a bar's figures are when the map does not say what a map unit measures.
const PLAIN_UNIT: &str = "map units";

/// A frame's lines and band, in the page's shorter side: the broad line, the fine line, the space
/// between two lines, a checked frame's band and how long its boxes are, about.
const BROAD: f64 = 0.0045;
const FINE: f64 = 0.0018;
const SPACE: f64 = 0.0045;
const BAND: f64 = 0.012;
const BOX: f64 = 0.04;
/// The box of a corner's ornament in the page's shorter side, when the frame is as thick as its style is made; the thicknesses
/// between which it grows with the frame; the most of the frame's own shorter side it takes; and the space between it and the
/// lines, in the page's shorter side.
const CORNER: f64 = 0.15;
const CORNER_THICKNESS: [f64; 2] = [0.5, 2.0];
const CORNER_MOST: f64 = 0.4;
const GAP: f64 = 0.009;
/// How much of the frame's shorter side the corners leave its line there, at least.
const LINE_LEAST: f64 = 0.25;
/// The most boxes on one side, however long the page is for its height.
const MAX_BOXES: i64 = 199;
const NO_ROOM: &str = "the frame has no room inside the page's edge";

/// Where a frame ends the map ([`ended`]).
pub(super) struct Ended {
    /// What is left of the page, or of its sheet of paper.
    pub(super) page: Arc<MultiPolygon>,
    /// What clips the map's own layers: that, or the frame alone on a map not cut to its paper.
    pub(super) clip: ClipRef,
}

/// Where `map` ends, when a frame ends it ([`FrameOutside::Paper`]): the rectangle its own layers are cut to, along the middle of
/// the frame's outer line, so that line, and an ornament's, covers the cut. `None` where the map goes on: no frame, one stored
/// without it, one that is not shown (its layer, or a group or layer it is in, hidden or at 0 %), one this version does not know, or
/// one so far in that nothing is left of the rectangle. The file alone decides it (docs/map-format.md), not the look, nor whether the
/// frame's own lines have room. Of several frames the first listed counts.
pub fn map_end(map: &Map) -> Option<GridRect> {
    let frame = shown_frame(map).filter(|f| f.outside == Some(FrameOutside::Paper))?;
    let page = map.meta().extent;
    let half = part(page, frame, BROAD)? / 2;
    let inset = canon::to_grid(frame.inset_mu * QUANTA_PER_MU as f64)?;
    shrunk(page, inset.checked_add(half)?)
}

/// What lies within the lines of the frame `map` shows, their inner edge its bounds; `None` without a frame, or with one whose
/// lines have no room.
pub fn frame_inside(map: &Map) -> Option<GridRect> {
    Lines::of(map.meta().extent, shown_frame(map)?).map(|l| l.middle)
}

/// The frame of `map`, when it and all it is in are shown and this version knows its style.
fn shown_frame(map: &Map) -> Option<&Frame> {
    let core = match map.kind() {
        MapKind::World => CoreKind::WorldFinish,
        MapKind::City => CoreKind::CityFinish,
        MapKind::Battle => return None,
    };
    let finish = map.layer(core)?;
    let frame_of = |id: &ObjectId| match map.object(*id)?.payload() {
        Payload::Decoration(Decoration::Frame(frame)) => Some(frame),
        _ => None,
    };
    let (node, frame) = finish.nodes.iter().find_map(|n| n.objects().iter().find_map(frame_of).map(|f| (n, f)))?;
    let mut above = Some(node);
    // As many steps up as there are nodes: a longer chain of groups is a loop.
    for _ in 0..=finish.nodes.len() {
        let Some(n) = above else { break };
        if !n.visible || n.opacity == 0 {
            return None;
        }
        above = n.parent.and_then(|p| finish.node(p));
    }
    if !finish.visible || above.is_some() {
        return None;
    }
    Some(frame)
}

/// What the map's frame leaves of the page, or of `sheet`, when it ends the map ([`map_end`]), or the page where the sheet is larger, and the clip of the map's layers,
/// which are cut to the sheet too when `to_sheet`.
pub(super) fn ended(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    work: &mut Work<'_>,
    sheet: Option<&Arc<MultiPolygon>>,
    to_sheet: bool,
) -> Result<Option<Ended>, DeriveError> {
    let finish = cx.map.layers().iter().filter(|c| matches!(c.kind, CoreKind::WorldFinish | CoreKind::CityFinish));
    work.spend(finish.flat_map(|c| &c.nodes).map(|n| steps(n.objects().len()).saturating_add(1)).fold(0, u64::saturating_add))?;
    // Where the paper goes on past the map, which lies whole on it (D330), the map ends at its page.
    let page_ends = || crate::rolled::beyond(cx.map).map(|_| cx.map.meta().extent);
    let Some(cut) = map_end(cx.map).or_else(page_ends) else { return Ok(None) };
    let whole = Arc::new(super::plumbing::rect_region(cx.map, cut)?);
    let page = match sheet {
        None => Arc::clone(&whole),
        Some(sheet) => {
            work.spend(super::plumbing::vertices(sheet).saturating_add(4).saturating_mul(2))?;
            Arc::new(fantasymapcraft_geom::boolean(sheet, &whole, fantasymapcraft_geom::BoolOp::Intersection, &cx.limits, &super::land::budget())?)
        }
    };
    let clip = notes.defs.add_clip(if to_sheet { Arc::clone(&page) } else { whole })?;
    Ok(Some(Ended { page, clip }))
}

/// Where a frame's lines are, whatever its colour.
struct Lines {
    style: FrameStyle,
    /// Its outer edge, its free middle and how deep it is between them.
    outer: GridRect,
    middle: GridRect,
    depth: i64,
    /// Half its outer line's width.
    half: i64,
}

impl Lines {
    /// Those of `frame` round `page`; A style this version does not know has the plain one's; `None` without room.
    fn of(page: GridRect, frame: &Frame) -> Option<Lines> {
        let style = FrameStyle::of(&frame.frame).unwrap_or(FrameStyle::Plain);
        let part = |share: f64| part(page, frame, share);
        let depth = match style {
            FrameStyle::Plain => part(BROAD),
            FrameStyle::Double => [BROAD, SPACE, FINE].into_iter().try_fold(0_i64, |sum, share| sum.checked_add(part(share)?)),
            FrameStyle::Checked => part(BAND),
        }?;
        let outer = canon::to_grid(frame.inset_mu * QUANTA_PER_MU as f64).and_then(|inset| shrunk(page, inset))?;
        Some(Lines { style, outer, middle: shrunk(outer, depth)?, depth, half: part(BROAD)? / 2 })
    }
}

/// `share` of `page`'s shorter side, as thick as `frame` is, in quanta.
fn part(page: GridRect, frame: &Frame, share: f64) -> Option<i64> {
    canon::to_grid(shorter(page) * share * frame.thickness()).map(|q| q.max(1))
}

/// Whether the frame `frame` of `map` is one that is drawn, as far as its lines tell: so with an ornament at each of its corners, had it one.
pub(super) fn is_drawn(map: &fantasymapcraft_doc::Map, frame: &Frame) -> bool {
    Lines::of(map.meta().extent, frame).is_some()
}

/// Draws the frame `frame` (see the [module](self) docs).
pub(super) fn frame(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>, id: ObjectId, frame: &Frame) -> Result<(), DeriveError> {
    let layer = lay.kind;
    let undrawable = |notes: &mut Notes<'_>, why: &str| {
        notes.lines.undrawable(layer, PayloadKind::Decoration, || why.to_owned());
        Ok(())
    };
    if FrameStyle::of(&frame.frame).is_none() {
        notes.colours.notices.insert(crate::Notice::UnknownFrame { frame: format!("{}/{}", frame.frame.pack.as_str(), frame.frame.id.as_str()) });
    }
    let Some(ink) = labels::role_colour(PaintRole::Ink, cx.palette) else { return undrawable(notes, "the look has no ink colour for a frame") };
    let page = cx.map.meta().extent;
    let side = shorter(page);
    let part = |share: f64| part(page, frame, share);
    let Some(Lines { style, outer, middle, depth, half }) = Lines::of(page, frame) else { return undrawable(notes, NO_ROOM) };
    // The ornament at its corners, and how far from them the lines begin: the band or the only line, and, where the ornament is
    // of the frame's own lines, the broad and the fine one that go on into it.
    let mut corner = None;
    let mut start = 0;
    let mut joined: Option<joins::From> = None;
    let lines = || -> Option<joins::Lines> {
        let (broad, fine) = (part(BROAD)?, part(FINE)?);
        // From the outer line's middle to the middle of the frame's innermost.
        let inner = (style != FrameStyle::Plain).then_some((depth as f64 - (broad + fine) as f64 / 2.0, fine as f64));
        Some(joins::Lines { outer: broad as f64, inner })
    };
    if let Some(asked) = &frame.corners {
        let size = side * CORNER * frame.thickness().clamp(CORNER_THICKNESS[0], CORNER_THICKNESS[1]) * asked.size();
        let most = CORNER_MOST * shorter(outer);
        match instances::corner(cx, notes, work, asked, size.min(most))? {
            Some(art) => {
                // One of the frame's own lines is as large as those ask, and they leave its edge no room apart.
                let own = lines().filter(|&l| art.joins(l));
                let joint = own.and_then(|lines| {
                    let art = art.clone().thick_enough(lines, most);
                    let room = shorter(outer) * (1.0 - LINE_LEAST) / 2.0 - lines.outer;
                    let fit = (room / art.reach).clamp(0.0, 1.0);
                    let art = art.resized(fit);
                    let (from, r) = art.from(lines).zip(shrunk(outer, half)).filter(|_| art.reach >= 2.0 * depth as f64)?;
                    Some((art, from, r))
                });
                if let Some((art, from, r)) = joint {
                    start = from.band;
                    joined = Some(from);
                    corner = Some((art, asked, r));
                } else if own.is_some() {
                    notes.colours.notices.insert(super::Notice::NoRoomForCorners);
                } else {
                    // Its line lies on the frame's own, along the middle of the outer one, and never past the frame's edge. Where
                    // the frame has little room, ornament and gap are made smaller together, and left out once the ornament would
                    // reach no farther than the frame is deep. The frame alone decides it, so every tile does alike.
                    let room = shorter(outer) * (1.0 - LINE_LEAST) / 2.0 - half as f64 - 2.0;
                    let fit = (room / (art.reach + side * GAP + art.over)).clamp(0.0, 1.0);
                    let art = art.resized(fit);
                    let placed = || {
                        let line = half.max(canon::to_grid(art.over.ceil())?);
                        let start = canon::to_grid(art.reach + side * GAP * fit)?.checked_add(line)?.max(1);
                        Some((start, shrunk(outer, line)?))
                    };
                    match placed().filter(|_| art.reach >= depth as f64) {
                        Some((from, r)) => {
                            start = from;
                            corner = Some((art, asked, r));
                        }
                        None => {
                            notes.colours.notices.insert(super::Notice::NoRoomForCorners);
                        }
                    }
                }
            }
            None => {
                notes.colours.notices.insert(super::Notice::NoCorners);
            }
        }
    }
    // A tile wholly outside the frame draws none of it, and one wholly in its middle no line.
    let region = cx.region;
    if !outer.intersects(&region) && corner.is_none() {
        return Ok(());
    }
    let mut items = Vec::new();
    if outer.intersects(&region) && !(middle.contains(region.min()) && middle.contains(region.max())) {
        work.spend(8 + if style == FrameStyle::Checked { 4 * 2 * (MAX_BOXES as u64 + 1) } else { 0 })?;
        let shapes = || -> Option<(Vec<Polygon>, Vec<Polygon>)> {
            let inner = |from: GridRect, width: i64| shrunk(from, width);
            // One line of the frame: all round, or with corners of their own along each side between them.
            let ring = |from: GridRect, width: i64, start: i64| -> Option<Vec<Polygon>> {
                let inside = inner(from, width)?;
                if start == 0 {
                    return Some(vec![Polygon::new(corners(from, cx)?, [corners(inside, cx)?])]);
                }
                let (lo, hi) = (outer.min(), outer.max());
                let (x, y) = ([lo.x.checked_add(start)?, hi.x.checked_sub(start)?], [lo.y.checked_add(start)?, hi.y.checked_sub(start)?]);
                let (o, i) = ((from.min(), from.max()), (inside.min(), inside.max()));
                let sides = [[x[0], o.0.y, x[1], i.0.y], [x[0], i.1.y, x[1], o.1.y], [o.0.x, y[0], i.0.x, y[1]], [i.1.x, y[0], o.1.x, y[1]]];
                sides.into_iter().map(|s| block(s, cx)).collect()
            };
            let width = part(if style == FrameStyle::Checked { BAND } else { BROAD })?;
            let from = joined.filter(|_| style != FrameStyle::Checked).map_or(start, |j| j.outer);
            let (mut dark, inside) = (ring(outer, width, from)?, inner(outer, width)?);
            Some(match style {
                FrameStyle::Plain => (dark, Vec::new()),
                FrameStyle::Double => {
                    dark.extend(ring(shrunk(inside, part(SPACE)?)?, part(FINE)?, joined.map_or(start, |j| j.inner))?);
                    (dark, Vec::new())
                }
                FrameStyle::Checked => {
                    // Its band opens into the two lines of such a corner.
                    if let Some(j) = joined {
                        dark.extend(ring(outer, part(BROAD)?, j.outer)?);
                        dark.extend(ring(shrunk(outer, depth.checked_sub(part(FINE)?)?)?, part(FINE)?, j.inner)?);
                    }
                    (dark, checks(outer, inside, part(FINE)?, part(BOX)?, start, cx)?)
                }
            })
        };
        let Some((dark, light)) = shapes() else { return undrawable(notes, NO_ROOM) };
        items.push(Item::Path { geom: Arc::new(MultiPolygon::new(dark)), style: PathStyle::Fill, paint: Paint::Solid(ink) });
        if !light.is_empty()
            && let Some(paper) = labels::role_colour(PaintRole::Paper, cx.palette)
        {
            items.push(Item::Path { geom: Arc::new(MultiPolygon::new(light)), style: PathStyle::Fill, paint: Paint::Solid(paper) });
        }
    }
    if let Some((art, asked, r)) = corner {
        let (lo, hi) = (r.min(), r.max());
        // From the lower left one clockwise.
        let mut made = instances::Joined::to(joined.and_then(|_| lines()));
        for (quarters, at) in (0..).zip([GridPoint::new(lo.x, hi.y), lo, GridPoint::new(hi.x, lo.y), hi]) {
            items.extend(art.at(cx, notes, work, asked, (at, quarters), &mut made)?);
        }
    }
    if items.is_empty() {
        return Ok(());
    }
    notes.count_items(1 + steps(items.len()), work)?;
    lay.items.push(group(layer, id, false, items));
    Ok(())
}

/// The length of `r`'s shorter side.
fn shorter(r: GridRect) -> f64 {
    (r.max().x.saturating_sub(r.min().x)).min(r.max().y.saturating_sub(r.min().y)) as f64
}

/// `r` with each side `by` further in; `None` when nothing is left.
pub(super) fn shrunk(r: GridRect, by: i64) -> Option<GridRect> {
    let (lo, hi) = (r.min(), r.max());
    let (lo, hi) = (GridPoint::new(lo.x.checked_add(by)?, lo.y.checked_add(by)?), GridPoint::new(hi.x.checked_sub(by)?, hi.y.checked_sub(by)?));
    (lo.x < hi.x && lo.y < hi.y).then(|| GridRect::new(lo, hi))
}

pub(super) fn corners(r: GridRect, cx: &Cx<'_, '_>) -> Option<Ring> {
    let (a, b) = (r.min(), r.max());
    Ring::new([a, GridPoint::new(b.x, a.y), b, GridPoint::new(a.x, b.y)], &cx.limits).ok()
}

/// The light boxes of a checked frame between `outer` and `inner`, `edge` in from both, each about
/// `long`: every second one along each side, from one corner to the other, or, when it is not 0, from `start` past the one to
/// `start` before the other.
fn checks(outer: GridRect, inner: GridRect, edge: i64, long: i64, start: i64, cx: &Cx<'_, '_>) -> Option<Vec<Polygon>> {
    // An odd count, so that each side begins and ends with a light box beside a dark corner.
    let ends = |from: i64, to: i64| -> Vec<(i64, i64)> {
        let length = to.saturating_sub(from);
        let count = (length / long.max(1)).clamp(1, MAX_BOXES) | 1;
        let at = |i: i64| from.saturating_add(i64::try_from(i128::from(length) * i128::from(i) / i128::from(count)).unwrap_or(length));
        (0..count).step_by(2).map(|i| (at(i), at(i + 1))).collect()
    };
    let (o, i) = ((outer.min(), outer.max()), (inner.min(), inner.max()));
    let rect = |x0: i64, y0: i64, x1: i64, y1: i64| block([x0, y0, x1, y1], cx);
    // Between corners of their own the band has dark ends, as thick as its edges.
    let along = |outer: [i64; 2], inner: [i64; 2]| match start {
        0 => Some(inner),
        _ => Some([outer[0].checked_add(start)?.checked_add(edge)?, outer[1].checked_sub(start)?.checked_sub(edge)?]).filter(|[a, b]| a < b),
    };
    let (across, down) = (along([o.0.x, o.1.x], [i.0.x, i.1.x])?, along([o.0.y, o.1.y], [i.0.y, i.1.y])?);
    let mut boxes = Vec::new();
    for (a, b) in ends(across[0], across[1]) {
        boxes.push(rect(a, o.0.y.checked_add(edge)?, b, i.0.y.checked_sub(edge)?)?);
        boxes.push(rect(a, i.1.y.checked_add(edge)?, b, o.1.y.checked_sub(edge)?)?);
    }
    for (a, b) in ends(down[0], down[1]) {
        boxes.push(rect(o.0.x.checked_add(edge)?, a, i.0.x.checked_sub(edge)?, b)?);
        boxes.push(rect(i.1.x.checked_add(edge)?, a, o.1.x.checked_sub(edge)?, b)?);
    }
    Some(boxes)
}

/// The rectangle from its left, top, right and bottom; `None` when it is empty.
fn block([x0, y0, x1, y1]: [i64; 4], cx: &Cx<'_, '_>) -> Option<Polygon> {
    let r = (x0 < x1 && y0 < y1).then(|| GridRect::new(GridPoint::new(x0, y0), GridPoint::new(x1, y1)))?;
    corners(r, cx).map(|r| Polygon::new(r, []))
}

/// Draws the scale bar `bar` (see the [module](self) docs).
pub(super) fn scale_bar(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>, id: ObjectId, bar: &ScaleBar) -> Result<(), DeriveError> {
    let layer = lay.kind;
    let (size, ink) = match labels::size_and_ink(cx, &mut notes.labels, bar.style.as_str(), lay.name_scale * SMALLER) {
        Ok(found) => found,
        Err(why) => {
            notes.lines.undrawable(layer, PayloadKind::Decoration, || why);
            return Ok(());
        }
    };
    let Some(at) = Places::new(bar, size) else {
        notes.lines.undrawable(layer, PayloadKind::Decoration, || "the scale bar reaches past what a map can hold".to_owned());
        return Ok(());
    };
    let divisions = bar.divisions.max(1);
    work.spend(steps(usize::from(divisions)))?;
    // Every second box, inside the body: the last one's end too.
    let boxes = || -> Option<MultiPolygon> {
        let rings = (1..divisions).step_by(2).map(|i| {
            let end = if i + 1 == divisions { at.x(i + 1)?.checked_sub(at.edge)? } else { at.x(i + 1)? };
            let (a, b) = (GridPoint::new(at.x(i)?, at.top.checked_add(at.edge)?), GridPoint::new(end, at.bottom.checked_sub(at.edge)?));
            Ring::new([a, GridPoint::new(b.x, a.y), b, GridPoint::new(a.x, b.y)], &cx.limits).ok().map(|r| Polygon::new(r, []))
        });
        rings.collect::<Option<Vec<_>>>().map(MultiPolygon::new)
    };
    let whole = at.x(0).zip(at.x(divisions)).map(|(a, b)| GridRect::new(GridPoint::new(a, at.top), GridPoint::new(b, at.bottom)));
    let dark = whole.and_then(|r| super::plumbing::rect_region(cx.map, r).ok());
    let light = boxes();
    let (Some(whole), Some(dark), Some(light)) = (whole, dark, light) else {
        notes.lines.undrawable(layer, PayloadKind::Decoration, || "the scale bar is too short for its boxes, or reaches past the map's limits".to_owned());
        return Ok(());
    };
    if whole.intersects(&cx.region) {
        let mut items = vec![Item::Path { geom: Arc::new(dark), style: PathStyle::Fill, paint: Paint::Solid(ink) }];
        if divisions > 1
            && let Some(paper) = labels::role_colour(PaintRole::Paper, cx.palette)
        {
            items.push(Item::Path { geom: Arc::new(light), style: PathStyle::Fill, paint: Paint::Solid(paper) });
        }
        work.spend(4 * (1 + u64::from(divisions / 2)))?;
        notes.count_items(1 + items.len() as u64, work)?;
        lay.items.push(group(layer, id, false, items));
    }
    let (unit, per_mu) = cx.map.settings().distance.as_deref().map_or((PLAIN_UNIT, 1.0), |MapDistance { unit, per_mu }| (unit.trim(), *per_mu));
    let figures: Vec<String> = (0..=divisions).map(|i| figure(bar.length_mu * per_mu * f64::from(i) / f64::from(divisions))).collect();
    let widest = figures.iter().map(|f| f.chars().count()).max().unwrap_or(1);
    let box_mu = bar.length_mu / f64::from(divisions);
    // The first step that keeps them apart and ends on the last: at worst only the two ends.
    let apart = |step: u8| box_mu * f64::from(step) >= widest as f64 * CHARACTER * size;
    let step = (1..divisions).find(|&s| divisions.is_multiple_of(s) && apart(s)).unwrap_or(divisions);
    let mut write = |text: &str, x: Option<i64>, y: i64, align: Align| -> Result<(), DeriveError> {
        let Some(x) = x else { return Ok(()) };
        let anchor = LabelAnchor::Point(GridPoint::new(x, y));
        let label = Label {
            text: text.to_owned(),
            style: bar.style.clone(),
            anchor,
            align,
            overrides: LabelOverrides { size_scale: Some(SMALLER), ..LabelOverrides::default() },
            leader: None,
        };
        labels::draw(cx, notes, lay, work, id, &label).map(|_| ())
    };
    for (i, text) in (0..=divisions).zip(&figures).filter(|(i, _)| i.is_multiple_of(step)) {
        write(text, at.x(i), at.figures, Align::Centre)?;
    }
    write(unit, at.x(divisions).and_then(|x| x.checked_add(at.apart)), at.middle, Align::Start)
}

/// The size of a key's entries, and of the numbers on the places, in its style's size.
pub const KEY_ENTRY: f64 = 0.6;
pub const KEY_NUMBER: f64 = 0.5;
/// The most entries in one column of a key, and the most columns: past those, the panel says how
/// many more places there are.
pub const KEY_ROWS: usize = 24;
pub const KEY_COLUMNS: usize = 4;
/// A key's line height, its margin and the space between its columns, in its entries' size.
const KEY_LINE: f64 = 1.45;
const KEY_PAD: f64 = 0.8;
const KEY_GAP: f64 = 1.5;
/// A number's disc, its radius in the number's size per digit and at least; its ring.
const DISC_PER_DIGIT: f64 = 0.38;
const DISC_LEAST: f64 = 0.75;
const RING: f64 = 0.1;
/// The panel's ring, in its entries' size.
const KEY_RING: f64 = 0.08;

/// Draws the key `key` and the numbers on its places (see the [module](self) docs).
pub(super) fn place_key(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>, id: ObjectId, key: &PlaceKey) -> Result<(), DeriveError> {
    let layer = lay.kind;
    // One key a map: the lowest id's, whatever the tile.
    let the_key = *notes.the_key.get_or_insert_with(|| fantasymapcraft_doc::finish::place_key(cx.map).map(|(k, _)| k));
    if the_key != Some(id) {
        notes.second_keys = notes.second_keys.saturating_add(1);
        return Ok(());
    }
    if cx.map.kind() != fantasymapcraft_doc::MapKind::City {
        notes.key.insert(super::PlaceKeyWhy::NotATown);
        return Ok(());
    }
    let (size, ink) = match labels::size_and_ink(cx, &mut notes.labels, key.style.as_str(), lay.name_scale) {
        Ok(found) => found,
        Err(why) => {
            notes.lines.undrawable(layer, PayloadKind::Decoration, || why);
            return Ok(());
        }
    };
    let paper = key_paper(cx, notes, &key.style);
    work.spend(steps(cx.map.objects().len()))?;
    let numbered = fantasymapcraft_doc::finish::numbered(cx.map, &key.order);
    let places = &numbered.places;
    work.spend(steps(places.len()).saturating_mul(8))?;
    // The panel lists at most its columns' worth; the rest it counts.
    let listed = places.len().min(KEY_COLUMNS * KEY_ROWS);
    let more = numbered.total.saturating_sub(listed);
    if numbered.total == 0 {
        notes.key.insert(super::PlaceKeyWhy::NoPlaces);
    } else if more > 0 {
        let n = |v: usize| u64::try_from(v).unwrap_or(u64::MAX);
        notes.key.insert(super::PlaceKeyWhy::LeftOut { listed: n(listed), numbered: n(places.len()), total: n(numbered.total) });
    }
    let q = QUANTA_PER_MU as f64;
    let quanta = |mu: f64| canon::to_grid(mu * q);
    let text = |text: String, at: GridPoint, align: Align, scale: f64| Label {
        text,
        style: key.style.clone(),
        anchor: LabelAnchor::Point(at),
        align,
        overrides: LabelOverrides { size_scale: Some(scale), ..LabelOverrides::default() },
        leader: None,
    };
    // The numbers on the places: every disc, then every number over them.
    let number = size * KEY_NUMBER;
    let mut numbers = Vec::new();
    let (mut discs, mut rings) = (Vec::new(), Vec::new());
    for (i, &place) in places.iter().enumerate() {
        // A hidden place keeps its number, in the key too, but shows no marker on the map.
        if !notes.is_shown(cx.map, work, place)? {
            continue;
        }
        let Some(at) = fantasymapcraft_doc::finish::place_point(cx.map, place) else { continue };
        let n = (i + 1).to_string();
        let radius = number * (DISC_PER_DIGIT * n.len() as f64).max(DISC_LEAST);
        let reach = quanta(radius).unwrap_or(i64::MAX);
        let near = GridRect::new(
            GridPoint::new(at.x.saturating_sub(reach), at.y.saturating_sub(reach)),
            GridPoint::new(at.x.saturating_add(reach), at.y.saturating_add(reach)),
        );
        if !near.intersects(&cx.region) {
            continue;
        }
        let tolerance = fantasymapcraft_base::Mu(number * RING / 4.0);
        let (Ok(outer), Ok(inner)) = (
            fantasymapcraft_geom::disc(at, fantasymapcraft_base::Mu(radius), tolerance, 96, &cx.limits),
            fantasymapcraft_geom::disc(at, fantasymapcraft_base::Mu(radius - number * RING), tolerance, 96, &cx.limits),
        ) else {
            continue;
        };
        rings.push(Polygon::new(
            outer.with_winding(fantasymapcraft_geom::Winding::CounterClockwise),
            [inner.clone().with_winding(fantasymapcraft_geom::Winding::Clockwise)],
        ));
        discs.push(Polygon::new(inner.with_winding(fantasymapcraft_geom::Winding::CounterClockwise), []));
        numbers.push(text(n, at, Align::Centre, KEY_NUMBER));
    }
    if !discs.is_empty() {
        let (discs, rings) = (MultiPolygon::new(discs), MultiPolygon::new(rings));
        work.spend(super::plumbing::vertices(&discs).saturating_mul(2))?;
        notes.count_items(3, work)?;
        lay.items.push(group(
            layer,
            id,
            false,
            vec![
                Item::Path { geom: Arc::new(discs), style: PathStyle::Fill, paint: Paint::Solid(paper) },
                Item::Path { geom: Arc::new(rings), style: PathStyle::Fill, paint: Paint::Solid(ink) },
            ],
        ));
    }
    for label in &numbers {
        labels::draw(cx, notes, lay, work, id, label)?;
    }
    // The panel: laid out first, so it is sized by its text, then put beneath it.
    let entry = size * KEY_ENTRY;
    let (Some(pad), Some(line), Some(gap)) = (quanta(entry * KEY_PAD), quanta(entry * KEY_LINE), quanta(entry * KEY_GAP)) else {
        notes.lines.undrawable(layer, PayloadKind::Decoration, || "the key reaches past what a map can hold".to_owned());
        return Ok(());
    };
    let start = lay.items.len();
    let (left, top) = (key.at.x.saturating_add(pad), key.at.y.saturating_add(pad));
    let mut bounds: Option<GridRect> = None;
    let grow = |bounds: &mut Option<GridRect>, b: Option<GridRect>| {
        *bounds = match (*bounds, b) {
            (Some(a), Some(b)) => Some(a.union(b)),
            (a, b) => a.or(b),
        }
    };
    let mut y = top;
    if let Some(title) = &key.title {
        let at = GridPoint::new(left, y.saturating_add(line / 2));
        grow(&mut bounds, labels::draw(cx, notes, lay, work, id, &text(title.clone(), at, Align::Start, 1.0))?);
        y = bounds.map_or(y, |b| b.max().y).saturating_add(line / 3);
    }
    let mut x = left;
    let mut last_column = (x, 0usize);
    for (column, chunk) in places[..listed].chunks(KEY_ROWS).enumerate() {
        last_column = (x, chunk.len());
        let mut widest = x;
        for (row, &place) in chunk.iter().enumerate() {
            let n = column * KEY_ROWS + row + 1;
            let at = GridPoint::new(x, y.saturating_add(line.saturating_mul(row as i64)).saturating_add(line / 2));
            let laid = labels::draw(
                cx,
                notes,
                lay,
                work,
                id,
                &text(format!("{n}. {}", fantasymapcraft_doc::finish::place_name(cx.map, place)), at, Align::Start, KEY_ENTRY),
            )?;
            widest = widest.max(laid.map_or(x, |b| b.max().x));
            grow(&mut bounds, laid);
        }
        x = widest.saturating_add(gap);
    }
    if more > 0 {
        // Below the last column, or a column of its own when that one is full.
        let (cx_, rows) = if last_column.1 < KEY_ROWS { last_column } else { (x, 0) };
        let at = GridPoint::new(cx_, y.saturating_add(line.saturating_mul(rows as i64)).saturating_add(line / 2));
        let said = if more == 1 { "and 1 more".to_owned() } else { format!("and {more} more") };
        grow(&mut bounds, labels::draw(cx, notes, lay, work, id, &text(said, at, Align::Start, KEY_ENTRY))?);
    }
    let Some(text_bounds) = bounds else { return Ok(()) };
    let panel = GridRect::new(key.at, GridPoint::new(text_bounds.max().x.saturating_add(pad), text_bounds.max().y.saturating_add(pad)));
    if !panel.intersects(&cx.region) {
        return Ok(());
    }
    let ring = quanta(entry * KEY_RING).unwrap_or(1).max(1);
    let (Some(outer), Some(inner)) = (corners(panel, cx), shrunk(panel, ring).and_then(|r| corners(r, cx))) else { return Ok(()) };
    let items = vec![
        Item::Path { geom: Arc::new(MultiPolygon::new([Polygon::new(inner.clone(), [])])), style: PathStyle::Fill, paint: Paint::Solid(paper) },
        Item::Path {
            geom: Arc::new(MultiPolygon::new([Polygon::new(outer, [inner.with_winding(fantasymapcraft_geom::Winding::Clockwise)])])),
            style: PathStyle::Fill,
            paint: Paint::Solid(ink),
        },
    ];
    notes.count_items(3, work)?;
    beneath(lay, start, group(layer, id, false, items));
    Ok(())
}

/// The light a panel in text style `style` is filled with, the one its text is read on: the
/// style's halo, else the look's paper, else white.
pub(super) fn key_paper(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, style: &RefId) -> Colour {
    labels::halo_colour(cx, &mut notes.labels, style.as_str())
        .or_else(|| labels::role_colour(PaintRole::Paper, cx.palette))
        .unwrap_or(Colour([255, 255, 255, 255]))
}

/// Puts `panel` beneath what the layer holds from `start` on: the text it was sized by, the halos
/// of that text among it.
pub(super) fn beneath(lay: &mut Layer, start: usize, panel: Item) {
    lay.items.insert(start, panel);
    if let Some(h) = lay.halos_at.as_mut()
        && *h >= start
    {
        *h = h.saturating_add(1);
    }
}

/// Where a bar's parts are, in quanta.
struct Places {
    start: i64,
    length: f64,
    divisions: f64,
    top: i64,
    bottom: i64,
    edge: i64,
    figures: i64,
    middle: i64,
    apart: i64,
}

impl Places {
    /// The places of `bar` with figures of `size` map units; `None` past the grid.
    fn new(bar: &ScaleBar, size: f64) -> Option<Self> {
        let quanta = |mu: f64| canon::to_grid(mu * QUANTA_PER_MU as f64);
        let half = quanta(size * HEIGHT / 2.0)?;
        let top = bar.at.y.checked_sub(half)?;
        Some(Self {
            start: bar.at.x,
            length: bar.length_mu * QUANTA_PER_MU as f64,
            divisions: f64::from(bar.divisions.max(1)),
            top,
            bottom: bar.at.y.checked_add(half)?,
            // At most a quarter of a box, so that a short bar with many boxes keeps its light ones.
            edge: quanta((size * EDGE).min(bar.length_mu / f64::from(bar.divisions.max(1)) / 4.0))?,
            figures: top.checked_sub(quanta(size * RAISED)?)?,
            middle: bar.at.y,
            apart: quanta(size * APART)?,
        })
    }

    /// The end of the box before division `i` (the bar's start for 0).
    fn x(&self, i: u8) -> Option<i64> {
        self.start.checked_add(canon::to_grid(self.length * f64::from(i) / self.divisions)?)
    }
}

/// `value` with at most four digits that count and no more than it needs: "0", "12.5", "1250".
fn figure(value: f64) -> String {
    let rounded: f64 = format!("{value:.3e}").parse().unwrap_or(value);
    rounded.to_string()
}

/// A digest of what one map unit measures: the display list's cache key (`build/derivation.rs`).
pub(super) fn digest(distance: Option<&MapDistance>) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    if let Some(MapDistance { unit, per_mu }) = distance {
        hasher.update(&per_mu.to_bits().to_le_bytes());
        hasher.update(unit.as_bytes());
    }
    hasher.finalize()
}

#[cfg(test)]
mod tests {
    use super::figure;

    #[test]
    fn a_figure_shows_only_the_digits_that_count() {
        for (value, text) in [(0.0, "0"), (12.5, "12.5"), (0.1 + 0.2, "0.3"), (1250.0, "1250"), (100.0 * 2.0 / 3.0, "66.67"), (2_000_000.0, "2000000")] {
            assert_eq!(figure(value), text);
        }
    }
}
