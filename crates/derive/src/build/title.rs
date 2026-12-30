//! The map's title on a light panel ([`TitleBox`], N-W-22), beneath its text: the text in its
//! style, or in a weight, a colour and an outline of its own, a smaller line under it ([`SUBTITLE`]), and round them a border in
//! the style's ink on its light or on a colour of its own, as a key's panel is ([`super::finish::place_key`]).
//!
//! The panel is sized by the text as laid out, so it fits whatever the fonts, and every measure is
//! a share of the title's size, so a larger one is the same drawing larger. It hangs from the
//! middle of its top edge. A banner's ends stand out past the panel, lower than it, each folded
//! behind it.
//!
//! **A border of a pack** (`TitleBox::drawn_as`, docs/pack-format.md §5.5) is laid round the panel in its pieces ([`pieces`]). The text keeps
//! clear of what runs along the edges, and the panel is never smaller than two corners with half a repeat between them ([`room`]). Where
//! the border is not here, or is too much for so large a box, the one named beside it is drawn, and that is said.

use std::f64::consts::FRAC_1_SQRT_2;
use std::sync::Arc;

use fantasymapcraft_base::{Mu, ObjectId, QUANTA_PER_MU, Quanta, canon};
use fantasymapcraft_doc::{Align, Label, LabelAnchor, LabelOverrides, PayloadKind, TitleBorder, TitleBox};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring, StrokeCap, StrokeJoin, StrokeStyle, Winding, stroke_outline};
use fantasymapcraft_pack::border::resolve_border;
use fantasymapcraft_pack::{Border, BorderPaint, BorderPart, BorderPiece, Colour, Geometry, ItemId};
use fantasymapcraft_text::MIN_SIZE_MU;

use super::finish::{beneath, corners, key_paper, shrunk};
use super::looks::stood_for;
use super::plumbing::{Cx, Layer, Notes, group, steps, toned};
use super::{Notice, labels};
use crate::list::{Item, Paint, PathStyle};
use crate::{DeriveError, Work};

/// The line under a title, in the title's size.
pub const SUBTITLE: f64 = 0.5;
/// The room between the panel's edge and its text, beside it and above it, and between its lines.
const BESIDE: f64 = 0.75;
const ABOVE: f64 = 0.4;
const APART: f64 = 0.12;
/// The broad line, the fine one and the space between them.
const BROAD: f64 = 0.05;
const FINE: f64 = 0.02;
const SPACE: f64 = 0.06;
/// How deep a notched corner is cut in.
const NOTCH: f64 = 0.34;
/// A banner's end: how far it stands out, how much of it is behind the panel, how much lower it
/// is, how deep it is cut, and its shade.
const TAIL: f64 = 1.1;
const FOLD: f64 = 0.45;
const DROP: f64 = 0.3;
const CUT: f64 = 0.4;
const SHADE: f64 = 0.14;
/// A quarter of a circle, from its one end to its other.
const ARC: [(f64, f64); 7] =
    [(1.0, 0.0), (0.965_926, 0.258_819), (0.866_025, 0.5), (FRAC_1_SQRT_2, FRAC_1_SQRT_2), (0.5, 0.866_025), (0.258_819, 0.965_926), (0.0, 1.0)];

/// How far the text of a title in a pack's border keeps from what is drawn along the edges.
const CLEAR: f64 = 0.1;
/// The most pieces of a pack's border put round one title, and the most points they may have together.
const MOST_PIECES: u64 = 4096;
const MOST_POINTS: u64 = 262_144;

/// A border's shapes: those beneath the panel, then the panel, then the ink over it.
struct Shapes {
    /// Each end of a banner, and the folds behind the panel.
    ends: Vec<Polygon>,
    folds: Vec<Polygon>,
    panel: Polygon,
    ink: Vec<Polygon>,
}

/// Draws the title box `title` (see the [module](self) docs).
pub(super) fn draw(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>, id: ObjectId, title: &TitleBox) -> Result<(), DeriveError> {
    let layer = lay.kind;
    let (size, ink) = match labels::size_and_ink(cx, &mut notes.labels, title.style.as_str(), lay.name_scale * title.size()) {
        Ok(found) => found,
        Err(why) => {
            notes.lines.undrawable(layer, PayloadKind::Decoration, || why);
            return Ok(());
        }
    };
    let paper = title.panel.map_or_else(|| key_paper(cx, notes, &title.style), Colour);
    let letter_spacing = labels::spacing(cx, &mut notes.labels, title.style.as_str());
    // Each row's own size, held to what text can be once, here: what it is drawn at is what it is given room for.
    let small = (size * SUBTITLE).max(MIN_SIZE_MU);
    let whole = labels::own_size(cx, &mut notes.labels, title.style.as_str()).unwrap_or(size) * lay.name_scale;
    let undrawable = |notes: &mut Notes<'_>| {
        notes.lines.undrawable(layer, PayloadKind::Decoration, || "the title box reaches past what a map can hold".to_owned());
        Ok(())
    };
    let part = |share: f64| canon::to_grid(size * share * QUANTA_PER_MU as f64).map(|q| q.max(1));
    let (Some(apart), Some(line), Some(half_under)) = (part(APART), part(1.0), part(small / size / 2.0)) else { return undrawable(notes) };
    let packed = title.drawn_as.as_ref().and_then(|item| packed(cx, notes, item));
    let rows = if title.subtitle.is_some() { line.saturating_add(apart).saturating_add(half_under.saturating_mul(2)) } else { line };
    let room = match packed {
        Some(border) => room(border, size, rows),
        None => part(BESIDE).zip(part(ABOVE)).map(|(beside, above)| Room { beside, above, below: above, half: 0, tall: 0 }),
    };
    let Some(Room { beside, above, below, half: least_half, tall }) = room else { return undrawable(notes) };
    let start = lay.items.len();
    let mut bounds: Option<GridRect> = None;
    // The rows: the title, then the line under it, each centred on its own.
    let first = title.at.y.checked_add(above).and_then(|y| y.checked_add(line / 2));
    let second = first.and_then(|y| y.checked_add(line / 2 + apart + half_under));
    let (Some(first), Some(second)) = (first, second) else { return undrawable(notes) };
    let rows = [(Some(&title.text), first, size), (title.subtitle.as_ref(), second, small)];
    let mut bottom = first.saturating_add(line / 2);
    for (i, (text, y, tall)) in rows.into_iter().enumerate() {
        let Some(text) = text else { continue };
        let label = Label {
            text: text.clone(),
            style: title.style.clone(),
            anchor: LabelAnchor::Point(GridPoint::new(title.at.x, y)),
            align: Align::Centre,
            overrides: LabelOverrides {
                size_scale: Some(tall / whole),
                letter_spacing,
                weight: title.weight,
                halo: title.outline.map(|o| o.width),
                halo_colour: title.outline.map(|o| o.colour),
                ..LabelOverrides::default()
            },
            leader: None,
        };
        let laid = labels::draw_on(cx, notes, lay, work, id, &label, labels::Stand::Panel { ink: title.colour.map(Colour), light: paper })?;
        bounds = match (bounds, laid) {
            (Some(a), Some(b)) => Some(a.union(b)),
            (a, b) => a.or(b),
        };
        if i > 0 {
            bottom = y.saturating_add(half_under);
        }
    }
    // No text drawn, no panel: why is said by the text.
    let Some(text) = bounds else { return Ok(()) };
    // Even about its middle, however the text is laid out, and never less than the text needs.
    let half = title.at.x.abs_diff(text.min().x).max(title.at.x.abs_diff(text.max().x));
    let half = i64::try_from(half).ok().and_then(|h| h.checked_add(beside)).map(|h| h.max(least_half));
    let panel = half.and_then(|half| {
        // A little nearer than the lines have it, for letters that stand out of theirs.
        let top = title.at.y.min(text.min().y.checked_sub(if packed.is_some() { above } else { above / 2 })?);
        let bottom = bottom.max(text.max().y).checked_add(below)?.max(top.checked_add(tall)?);
        Some(GridRect::new(GridPoint::new(title.at.x.checked_sub(half)?, top), GridPoint::new(title.at.x.checked_add(half)?, bottom)))
    });
    let Some(panel) = panel else { return undrawable(notes) };
    let reach = match (title.border, part(TAIL), part(DROP), part(BROAD)) {
        (TitleBorder::Banner, Some(tail), Some(drop), Some(line)) => panel_reach(panel, tail.saturating_add(line), drop.saturating_add(line)),
        _ => panel,
    };
    if !reach.intersects(&cx.region) {
        return Ok(());
    }
    if let (Some(border), Some(item)) = (packed, &title.drawn_as) {
        if let Some(items) = pieces(cx, border, panel, size, [ink, paper], work)? {
            notes.count_items(1 + steps(items.len()), work)?;
            beneath(lay, start, group(layer, id, false, items));
            return Ok(());
        }
        notes.colours.notices.insert(Notice::TitleBorderTooMuch { pack: Notice::pack_named(cx.map, &item.pack), border: border.name.clone() });
    }
    let Some(shapes) = border(cx, title.border, panel, &part) else { return undrawable(notes) };
    let Some(width) = part(BROAD) else { return undrawable(notes) };
    let one = |shapes: Vec<Polygon>| Arc::new(MultiPolygon::new(shapes));
    let mut items = Vec::new();
    if !shapes.ends.is_empty() {
        let ends = one(shapes.ends);
        items.push(Item::Path { geom: Arc::clone(&ends), style: PathStyle::Fill, paint: Paint::Solid(paper) });
        items.push(Item::Path { geom: Arc::clone(&ends), style: PathStyle::Fill, paint: Paint::Solid(toned(ink, SHADE)) });
        items.push(Item::Path { geom: ends, style: PathStyle::Stroke { width: Quanta(width) }, paint: Paint::Solid(ink) });
        items.push(Item::Path { geom: one(shapes.folds), style: PathStyle::Fill, paint: Paint::Solid(ink) });
    }
    items.push(Item::Path { geom: one(vec![shapes.panel]), style: PathStyle::Fill, paint: Paint::Solid(paper) });
    items.push(Item::Path { geom: one(shapes.ink), style: PathStyle::Fill, paint: Paint::Solid(ink) });
    work.spend(256)?;
    notes.count_items(1 + steps(items.len()), work)?;
    beneath(lay, start, group(layer, id, false, items));
    Ok(())
}

/// `panel` with a banner's ends: `out` further to both sides, `down` further below.
fn panel_reach(panel: GridRect, out: i64, down: i64) -> GridRect {
    let (lo, hi) = (panel.min(), panel.max());
    GridRect::new(GridPoint::new(lo.x.saturating_sub(out), lo.y), GridPoint::new(hi.x.saturating_add(out), hi.y.saturating_add(down)))
}

/// The shapes of `style` round `panel`, each measure a `part` of the title's size; `None` when they
/// reach past the grid.
fn border(cx: &Cx<'_, '_>, style: TitleBorder, panel: GridRect, part: &impl Fn(f64) -> Option<i64>) -> Option<Shapes> {
    let (broad, fine, space) = (part(BROAD)?, part(FINE)?, part(SPACE)?);
    let notch = if style == TitleBorder::Notched { Some(part(NOTCH)?) } else { None };
    let outline = |r: GridRect| match notch {
        Some(deep) => notched(r, deep, cx),
        None => corners(r, cx),
    };
    // The band between the outline of `from` and its own `width` further in.
    let band = |from: GridRect, width: i64| Some(Polygon::new(outline(from)?, [outline(shrunk(from, width)?)?.with_winding(Winding::Clockwise)]));
    let mut ink = vec![band(panel, broad)?];
    if style != TitleBorder::Plain {
        ink.push(band(shrunk(panel, broad.checked_add(space)?)?, fine)?);
    }
    let (mut ends, mut folds) = (Vec::new(), Vec::new());
    if style == TitleBorder::Banner {
        let (tail, fold, drop, cut) = (part(TAIL)?, part(FOLD)?, part(DROP)?, part(CUT)?);
        let (top, bottom) = (panel.min().y.checked_add(drop)?, panel.max().y.checked_add(drop)?);
        for (edge, out) in [(panel.min().x, -1_i64), (panel.max().x, 1)] {
            // `n` further out than the panel's edge.
            let x = |n: i64| edge.checked_add(n.checked_mul(out)?);
            let ring = |points: Vec<GridPoint>| Ring::new(points, &cx.limits).ok().map(|r| Polygon::new(r.with_winding(Winding::CounterClockwise), []));
            let (inner, end, cut) = (x(-fold)?, x(tail)?, x(tail.checked_sub(cut)?)?);
            ends.push(ring(vec![
                GridPoint::new(inner, top),
                GridPoint::new(inner, bottom),
                GridPoint::new(end, bottom),
                GridPoint::new(cut, top + (bottom - top) / 2),
                GridPoint::new(end, top),
            ])?);
            folds.push(ring(vec![GridPoint::new(edge, panel.max().y), GridPoint::new(inner, panel.max().y), GridPoint::new(inner, bottom)])?);
        }
    }
    Some(Shapes { ends, folds, panel: Polygon::new(outline(panel)?, []), ink })
}

/// `r` with a quarter of a circle, `deep` across, cut from each corner.
fn notched(r: GridRect, deep: i64, cx: &Cx<'_, '_>) -> Option<Ring> {
    let (lo, hi) = (r.min(), r.max());
    // A corner's cut from the side it is met at, its middle in the corner itself.
    let cut = |corner: GridPoint, along: (f64, f64), then: (f64, f64)| {
        ARC.map(|(a, b)| {
            let to = |c: i64, u: f64, v: f64| canon::to_grid((a * u + b * v) * deep as f64).and_then(|d| c.checked_add(d));
            Some(GridPoint::new(to(corner.x, along.0, then.0)?, to(corner.y, along.1, then.1)?))
        })
    };
    let points: Option<Vec<GridPoint>> = [
        cut(lo, (0.0, 1.0), (1.0, 0.0)),
        cut(GridPoint::new(hi.x, lo.y), (-1.0, 0.0), (0.0, 1.0)),
        cut(hi, (0.0, -1.0), (-1.0, 0.0)),
        cut(GridPoint::new(lo.x, hi.y), (1.0, 0.0), (0.0, -1.0)),
    ]
    .into_iter()
    .flatten()
    .collect();
    Ring::new(points?, &cx.limits).ok()
}

/// The pack's border `item`, and what there is to say of it: that it comes from another version of its pack, or is not in it. That the pack is
/// not here at all is said with all that is wanted from it (`build/absent.rs`).
fn packed<'a>(cx: &Cx<'a, '_>, notes: &mut Notes<'_>, item: &fantasymapcraft_doc::PackItemRef) -> Option<&'a Border> {
    let listed = cx.map.packs().iter().find(|p| p.id == item.pack)?;
    let id = fantasymapcraft_pack::PackId::new(item.pack.as_str()).ok()?;
    let key = fantasymapcraft_pack::PackKey { id, version: listed.version, content_hash: listed.content_hash };
    let found = ItemId::new(item.id.as_str()).ok().and_then(|id| resolve_border(&key, &id, cx.packs.iter().map(AsRef::as_ref)));
    match found {
        Some((pack, border)) => {
            notes.instances.slot_packs.extend(cx.packs.iter().position(|p| std::ptr::eq(&**p, pack)));
            Some(border)
        }
        None => {
            if stood_for(cx.packs, listed) {
                let border = item.id.as_str().to_owned();
                notes.colours.notices.insert(Notice::MissingTitleBorder { pack: Notice::pack_named(cx.map, &item.pack), border });
            }
            None
        }
    }
}

/// The room a border takes round a title's text, in quanta: beside it, above and below it; and the least half width and the least height of
/// the panel.
struct Room {
    beside: i64,
    above: i64,
    below: i64,
    half: i64,
    tall: i64,
}

/// The room `border` takes round a title `size` large whose lines are `rows` high together. The text keeps clear of what runs along the edges, not
/// of the corners. `None` past the grid.
fn room(border: &Border, size: f64, rows: i64) -> Option<Room> {
    let part = |n: i64| canon::to_grid(n as f64 * size);
    let ems = |share: f64| canon::to_grid(size * share * QUANTA_PER_MU as f64);
    let clear = ems(CLEAR)?;
    let (top, bottom, side) = (border.top.size(), border.bottom.as_ref().unwrap_or(&border.top).size(), border.side.size());
    let [across, deep] = border.middle.as_ref().map_or([0, 0], |m| m.size());
    let (over, under) = if border.middle_bottom { (0, deep) } else { (deep, 0) };
    let least = |piece: i64, share: f64| Some(part(piece)?.checked_add(clear)?.max(ems(share)?));
    let (mut above, mut below) = (least(top[1].max(over), ABOVE)?, least(bottom[1].max(under), ABOVE)?);
    let [wide, high] = border.corner.size();
    let tall = part(high)?.max(1).checked_mul(2)?.checked_add(part(side[1])?.max(2) / 2)?;
    let lacking = tall.checked_sub(above.checked_add(rows)?.checked_add(below)?)?.max(0);
    above = above.checked_add(lacking / 2)?;
    below = below.checked_add(lacking - lacking / 2)?;
    let between = part(across)?.max(part(top[0].max(bottom[0]))?.max(2) / 2);
    Some(Room { beside: least(side[0], BESIDE)?, above, below, half: part(wide)?.max(1).checked_add(between / 2 + 1)?, tall })
}

/// A piece put on the map: where its box's own corner goes, and how many quanta one of its steps takes along each axis, less than none where it
/// is mirrored.
type Placed<'a> = (&'a BorderPiece, GridPoint, [f64; 2]);

/// The items of `border` round `panel`, the panel first. What runs along an edge is put there a whole number of times, as many as come nearest
/// to its own length, and stretched or squeezed to end where the corner begins. The first parts of all pieces are drawn, then the second of all, and
/// so on, then the middle's: those of one paint are one shape, so that no seam shows where two pieces meet. `None` where it is too much
/// ([`MOST_PIECES`], [`MOST_POINTS`]) or reaches past the grid.
fn pieces(
    cx: &Cx<'_, '_>,
    border: &Border,
    panel: GridRect,
    size: f64,
    [ink, paper]: [Colour; 2],
    work: &mut Work<'_>,
) -> Result<Option<Vec<Item>>, DeriveError> {
    let (lo, hi) = (panel.min(), panel.max());
    let scaled = |n: i64| canon::to_grid(n as f64 * size).map(|n| n.max(1));
    let at = GridPoint::new;
    let [wide, high] = border.corner.size();
    let (Some(wide), Some(high)) = (scaled(wide), scaled(high)) else { return Ok(None) };
    let (left, right, top, bottom) = (lo.x + wide, hi.x - wide, lo.y + high, hi.y - high);
    if left >= right || top >= bottom {
        return Ok(None);
    }
    let mut placed: Vec<Placed<'_>> = [(lo, [size, size]), (at(hi.x, lo.y), [-size, size]), (at(lo.x, hi.y), [size, -size]), (hi, [-size, -size])]
        .map(|(corner, by)| (&border.corner, corner, by))
        .to_vec();
    let mut points = border.corner.points() * 4;
    let under = border.bottom.as_ref().unwrap_or(&border.top);
    for (piece, along, edge, way) in
        [(&border.top, true, lo.y, 1.0), (under, true, hi.y, -1.0), (&border.side, false, lo.x, 1.0), (&border.side, false, hi.x, -1.0)]
    {
        let (from, to, own) = if along { (left, right, piece.size()[0]) } else { (top, bottom, piece.size()[1]) };
        let Some(nominal) = scaled(own) else { return Ok(None) };
        let times = ((to - from + nominal / 2) / nominal).max(1);
        points = points.saturating_add(piece.points().saturating_mul(times.unsigned_abs()));
        if times.unsigned_abs() > MOST_PIECES.saturating_sub(steps(placed.len())) || points > MOST_POINTS {
            return Ok(None);
        }
        work.spend(times.unsigned_abs())?;
        let place = |n: i64| from + ((i128::from(to - from) * i128::from(n)) / i128::from(times)) as i64;
        placed.extend((0..times).map(|n| {
            let (start, by) = (place(n), (place(n + 1) - place(n)) as f64 / own as f64);
            if along { (piece, at(start, edge), [by, size * way]) } else { (piece, at(edge, start), [size * way, by]) }
        }));
    }
    let middle = match &border.middle {
        Some(piece) => {
            let Some(half) = canon::to_grid(piece.size()[0] as f64 * size / 2.0) else { return Ok(None) };
            let x = lo.x + (hi.x - lo.x) / 2 - half;
            Some(if border.middle_bottom { (piece, at(x, hi.y), [size, -size]) } else { (piece, at(x, lo.y), [size, size]) })
        }
        None => None,
    };
    let Some(cut) = canon::to_grid(border.cut as f64 * size) else { return Ok(None) };
    let outline = [
        [at(lo.x + cut, lo.y), at(hi.x - cut, lo.y)],
        [at(hi.x, lo.y + cut), at(hi.x, hi.y - cut)],
        [at(hi.x - cut, hi.y), at(lo.x + cut, hi.y)],
        [at(lo.x, hi.y - cut), at(lo.x, lo.y + cut)],
    ];
    let Ok(outline) = Ring::new(outline.into_iter().flatten(), &cx.limits) else { return Ok(None) };
    let mut items = vec![filled(vec![Polygon::new(outline, [])], paper)];
    let mut draw = |placed: &[Placed<'_>], n: usize| -> Result<Option<()>, DeriveError> {
        let mut shapes = [(BorderPaint::Panel, paper), (BorderPaint::Shade, toned(ink, SHADE)), (BorderPaint::Ink, ink)].map(|(p, c)| (p, c, Vec::new()));
        let mut drawn: Vec<(&BorderPart, [f64; 2], Vec<Polygon>)> = Vec::new();
        for (piece, corner, by) in placed {
            let Some(part) = piece.parts().get(n) else { continue };
            work.spend(piece.points())?;
            // Copies of a piece are of two lengths at most, a quantum apart: each is worked out once, for a line's outline is dear.
            let at = match drawn.iter().position(|(of, as_large, _)| std::ptr::eq(*of, part) && as_large == by) {
                Some(at) => at,
                None => {
                    let Some(polygons) = shape(cx, &part.geometry, *by, size) else { return Ok(None) };
                    drawn.push((part, *by, polygons));
                    drawn.len() - 1
                }
            };
            let polygons = drawn.get(at).map(|(.., polygons)| polygons.iter().map(|p| put(cx, p, *corner)).collect::<Option<Vec<_>>>());
            let Some(polygons) = polygons.flatten() else { return Ok(None) };
            shapes.iter_mut().filter(|(paint, ..)| *paint == part.paint).for_each(|(.., all)| all.extend_from_slice(&polygons));
        }
        items.extend(shapes.into_iter().filter(|(.., all)| !all.is_empty()).map(|(_, colour, all)| filled(all, colour)));
        Ok(Some(()))
    };
    let most = placed.iter().map(|(piece, ..)| piece.parts().len()).max().unwrap_or(0);
    for n in 0..most {
        if draw(&placed, n)?.is_none() {
            return Ok(None);
        }
    }
    for n in 0..middle.map_or(0, |(piece, ..)| piece.parts().len()) {
        if draw(middle.as_slice(), n)?.is_none() {
            return Ok(None);
        }
    }
    Ok(Some(items))
}

fn filled(polygons: Vec<Polygon>, colour: Colour) -> Item {
    Item::Path { geom: Arc::new(MultiPolygon::new(polygons)), style: PathStyle::Fill, paint: Paint::Solid(colour) }
}

/// `polygon` with what was at the origin at `corner`; `None` past the grid.
fn put(cx: &Cx<'_, '_>, polygon: &Polygon, corner: GridPoint) -> Option<Polygon> {
    let ring = |r: &Ring| {
        let points = r.points().iter().map(|p| Some(GridPoint::new(p.x.checked_add(corner.x)?, p.y.checked_add(corner.y)?)));
        Ring::new(points.collect::<Option<Vec<_>>>()?, &cx.limits).ok()
    };
    Some(Polygon::new(ring(polygon.outer())?, polygon.holes().iter().map(ring).collect::<Option<Vec<_>>>()?))
}

/// A part's `geometry` with its box's own corner at the origin, each step `by` quanta. What is so small there that nothing is left of it is left out;
/// `None` past the grid.
fn shape(cx: &Cx<'_, '_>, geometry: &Geometry, by: [f64; 2], size: f64) -> Option<Vec<Polygon>> {
    let point = |p: &GridPoint| Some(GridPoint::new(canon::to_grid(p.x as f64 * by[0])?, canon::to_grid(p.y as f64 * by[1])?));
    match geometry {
        Geometry::Fill(region) => {
            let ring = |r: &Ring| {
                let points = r.points().iter().map(point).collect::<Option<Vec<_>>>()?;
                points.iter().all(|p| p.check(&cx.limits).is_ok()).then(|| Ring::new(points, &cx.limits).ok())
            };
            let mut out = Vec::with_capacity(region.polygons().len());
            for polygon in region.polygons() {
                let Some(outer) = ring(polygon.outer())? else { continue };
                let holes = polygon.holes().iter().map(ring).collect::<Option<Vec<_>>>()?;
                out.push(Polygon::new(outer, holes.into_iter().flatten()));
            }
            Some(out)
        }
        Geometry::Line(line) => {
            let mut points = line.points().iter().map(point).collect::<Option<Vec<_>>>()?;
            points.dedup();
            let closed = line.closed() && points.len() > 2;
            if points.len() < 2 {
                return Some(Vec::new());
            }
            let style = StrokeStyle { width: Mu(size * BROAD), cap: StrokeCap::Butt, join: StrokeJoin::Bevel };
            stroke_outline(&points, closed, &style, Mu(0.01), &cx.limits, &Default::default()).ok().map(|region| region.polygons().to_vec())
        }
    }
}
