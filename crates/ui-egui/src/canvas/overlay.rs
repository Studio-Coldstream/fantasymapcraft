//! The overlay drawn over the map (R5 V2c; the V2 brief §2, C5): `tools::interact::overlay`'s
//! plain data in map units, drawn with egui's painter after the paint callback's slot, so it lies
//! over the GPU and CPU canvases alike and looks the same on both. V5's transform box, V6's points
//! and V8's previews draw through [`draw`] and [`Ghosts`] and hit through [`hit`] without changing
//! them.
//!
//! - **Outlines** follow what an object draws: a region's rings, decimated to half a screen pixel
//!   and clipped to the view (a run of points beyond one side of the view is kept as its two ends,
//!   so a coast seen up close costs what is on screen), at most [`MAX_POINTS`] a frame; past them
//!   an outline is drawn as its bounds box, and [`draw`] says the frame was simplified. Dashes are
//!   cut only where a segment crosses the view, the pattern's phase running on along what is off
//!   it ([`dashes`]), and they count towards the same cap, bounds boxes and shapes included.
//! - **Styles** come from the theme's tokens and differ in more than colour (rule 21): hover is a
//!   thin solid line, selected a dashed one over a light casing, focused a thicker dashed one, the
//!   marquee dashed in the marker colour, left out dotted.
//! - **Handles** are drawn [`HANDLE_PX`] wide and hit within a [`HIT_PX`] square at any zoom
//!   (01-ux-concept §6.1): squares at a box's corners and sides, circles for points and the turning
//!   handle; hover, focus, press and the magnetic state each add a ring or a fill.
//! - **Tags** are pills under their anchor, in the accent with its own text colour.
//! - **Ghosts** are drawn by `render` into one texture the size of the canvas, each at its
//!   opacity ([`compose`]), and kept until the ghosts or the view change (counted with the caches).
//! - **The placement ghost** (R5 V5a, [`PlaceGhost`]): an armed symbol drawn by `render` once per
//!   symbol and zoom into a texture the size of what it covers, then moved with the pointer or the
//!   keyboard cursor, translucent inside a dashed outline, so following the pointer draws nothing
//!   again.

use std::sync::Arc;

use egui::{Color32, Context, Painter, Pos2, Rect, Shape as EguiShape, Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2};
use fantasymapcraft_base::units::Mu;
use fantasymapcraft_derive::{Backend, CancelToken, DisplayList, Item, NoProgress, Output, Pixels, RolePaints, SymbolDef, Target as RenderTarget};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_render::CpuBackend;
use fantasymapcraft_tools::interact::overlay::{Geom, Ghost, Handle, HandleId, HandleKind, HandleState, Outline, Overlay, Style, Tag, TagLook};

use crate::i18n::{message, tr};
use crate::theme::Tokens;

/// A handle's drawn side, in points.
pub const HANDLE_PX: f32 = 10.0;
/// A junction handle's drawn diagonal, in points (diamond, distinct in shape from [`HANDLE_PX`] circles).
pub const JUNCTION_PX: f32 = 14.0;
/// A handle's (and an outline's) hit target, in points: a square this wide round it.
pub const HIT_PX: f32 = 24.0;
/// The most outline points drawn in a frame (the V2 brief §3).
pub const MAX_POINTS: usize = 200_000;

/// How the map lies on the canvas: the canvas's rectangle, the map point at its centre and the
/// screen points per map unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OnScreen {
    pub rect: Rect,
    pub centre: [f64; 2],
    pub scale: f64,
}

impl OnScreen {
    /// A map point (map units) on screen.
    pub fn screen(&self, p: [f64; 2]) -> Pos2 {
        let c = self.rect.center();
        Pos2::new(c.x + ((p[0] - self.centre[0]) * self.scale) as f32, c.y + ((p[1] - self.centre[1]) * self.scale) as f32)
    }

    /// The screen rectangle of the map rectangle `r`.
    pub fn screen_rect(&self, r: GridRect) -> Rect {
        Rect::from_two_pos(self.grid(r.min()), self.grid(r.max()))
    }

    /// A screen point on the map, in map units.
    pub fn map(&self, p: Pos2) -> [f64; 2] {
        let c = self.rect.center();
        [self.centre[0] + f64::from(p.x - c.x) / self.scale, self.centre[1] + f64::from(p.y - c.y) / self.scale]
    }

    pub fn grid(&self, p: GridPoint) -> Pos2 {
        let (x, y) = p.to_mu();
        self.screen([x.0, y.0])
    }

    /// The map area of the screen rectangle `r`, rounded out to whole quanta; `None` past the grid.
    pub fn area_of(&self, r: Rect) -> Option<GridRect> {
        let (a, b) = (self.map(r.min), self.map(r.max));
        let lo = GridPoint::from_mu(Mu(a[0].min(b[0])), Mu(a[1].min(b[1]))).ok()?;
        let hi = GridPoint::from_mu(Mu(a[0].max(b[0])), Mu(a[1].max(b[1]))).ok()?;
        Some(GridRect::new(lo, hi))
    }

    /// The map area the canvas shows.
    pub fn area(&self) -> Option<GridRect> {
        self.area_of(self.rect)
    }

    /// Whether the map point `p` lies on the visible canvas (#613, as #332 checks the keyboard
    /// cursor): the key acting on it would change the map where the user can see it.
    pub fn shows(&self, p: [f64; 2]) -> bool {
        self.rect.contains(self.screen(p))
    }

    /// Whether any part of the map-space bounds `b` lies on the visible canvas (#613): a key
    /// editing a whole selection is refused only when none of it is in view.
    pub fn shows_bounds(&self, b: GridRect) -> bool {
        self.screen_rect(b).intersects(self.rect)
    }
}

/// Which sides of `clip` `p` lies beyond: left, right, above, below.
fn sides(clip: Rect, p: Pos2) -> u8 {
    u8::from(p.x < clip.min.x) | u8::from(p.x > clip.max.x) << 1 | u8::from(p.y < clip.min.y) << 2 | u8::from(p.y > clip.max.y) << 3
}

/// `points` on screen, decimated to half a point and clipped to `clip`: a run of points all beyond
/// one side of it is kept as its first and last (the path between stays beyond that side, so
/// nothing on screen changes).
fn trace(points: impl Iterator<Item = Pos2>, clip: Rect, out: &mut Vec<Pos2>) {
    let mut held: Option<Pos2> = None;
    let mut run = 0u8;
    for p in points {
        let s = sides(clip, p);
        if run & s != 0 {
            held = Some(p);
            run &= s;
            continue;
        }
        if let Some(h) = held.take() {
            out.push(h);
        } else if out.last().is_some_and(|l| l.distance_sq(p) < 0.25) {
            continue;
        }
        out.push(p);
        run = s;
    }
    out.extend(held);
}

/// The strokes a style is drawn with: a casing under the line, the line, and its dashes (none:
/// solid).
fn strokes(t: &Tokens, style: Style) -> (Option<Stroke>, Stroke, Option<(f32, f32)>) {
    match style {
        Style::Hover => (Some(Stroke::new(4.5, t.raised)), Stroke::new(2.0, t.marker), None),
        Style::Selected => (Some(Stroke::new(3.5, t.raised)), Stroke::new(2.0, t.accent), Some((6.0, 4.0))),
        Style::Focused => (Some(Stroke::new(5.0, t.raised)), Stroke::new(3.0, t.accent), Some((8.0, 4.0))),
        Style::Marquee => (Some(Stroke::new(3.0, t.raised)), Stroke::new(1.5, t.marker), Some((5.0, 3.0))),
        Style::Thin => (Some(Stroke::new(2.0, t.raised)), Stroke::new(1.0, t.accent), None),
        Style::LeftOut => (Some(Stroke::new(3.0, t.raised)), Stroke::new(1.5, t.danger), Some((1.5, 3.0))),
    }
}

/// Where the segment `a`–`b` crosses `clip`, as fractions of its length from `a` (Liang–Barsky);
/// `None` when it misses it.
fn clip_segment(a: Pos2, b: Pos2, clip: Rect) -> Option<(f64, f64)> {
    let (ax, ay, dx, dy) = (f64::from(a.x), f64::from(a.y), f64::from(b.x - a.x), f64::from(b.y - a.y));
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [(-dx, ax - f64::from(clip.min.x)), (dx, f64::from(clip.max.x) - ax), (-dy, ay - f64::from(clip.min.y)), (dy, f64::from(clip.max.y) - ay)] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
            continue;
        }
        let r = q / p;
        if p < 0.0 {
            t0 = t0.max(r);
        } else {
            t1 = t1.min(r);
        }
        if t0 > t1 {
            return None;
        }
    }
    Some((t0, t1))
}

/// The dashes (`dash` points on, `gap` off, from the first point) of the polyline `points` that lie
/// in `clip`: each segment is clipped to `clip` before it is cut into dashes, and the pattern's
/// phase runs on along every length outside it, so what is on screen dashes as the whole line
/// would. At most `left` points (two a dash) are given; whether it stopped there.
pub(crate) fn dashes(points: &[Pos2], clip: Rect, dash: f32, gap: f32, left: &mut usize, out: &mut Vec<[Pos2; 2]>) -> bool {
    let (on, period) = (f64::from(dash), f64::from(dash + gap));
    let mut phase = 0.0f64;
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = f64::from(a.distance(b));
        if len > 0.0
            && let Some((t0, t1)) = clip_segment(a, b, clip)
        {
            let at = |s: f64| a + (b - a) * (s / len) as f32;
            let (mut s, end) = (t0 * len, t1 * len);
            while s < end {
                let p = (phase + s).rem_euclid(period);
                if p < on {
                    if *left < 2 {
                        return true;
                    }
                    *left -= 2;
                    out.push([at(s), at((s + on - p).min(end))]);
                }
                // On to the next dash's start, past the rest of this one and the gap.
                s += period - p;
            }
        }
        phase = (phase + len).rem_euclid(period);
    }
    false
}

/// The shapes of the polyline `points` in `style`, clipped to `clip`, within `left` points; whether
/// it stopped at `left` (said as "Outlines simplified").
fn polyline(out: &mut Vec<EguiShape>, t: &Tokens, points: Vec<Pos2>, style: Style, clip: Rect, left: &mut usize) -> bool {
    if points.len() < 2 {
        return false;
    }
    let (casing, line, pattern) = strokes(t, style);
    let solid = usize::from(casing.is_some()) + usize::from(pattern.is_none());
    let need = points.len().saturating_mul(solid);
    if need > *left {
        return true;
    }
    *left -= need;
    if let Some(c) = casing {
        out.push(EguiShape::line(points.clone(), c));
    }
    match pattern {
        Some((dash, gap)) => {
            let mut segments = Vec::new();
            let capped = dashes(&points, clip, dash, gap, left, &mut segments);
            out.extend(segments.into_iter().map(|s| EguiShape::line_segment(s, line)));
            capped
        }
        None => {
            out.push(EguiShape::line(points, line));
            false
        }
    }
}

fn corners(r: GridRect) -> [GridPoint; 4] {
    let (lo, hi) = (r.min(), r.max());
    [lo, GridPoint::new(hi.x, lo.y), hi, GridPoint::new(lo.x, hi.y)]
}

/// The closed path through `corners` on screen.
fn closed(on: &OnScreen, corners: &[GridPoint]) -> Vec<Pos2> {
    corners.iter().chain(corners.first()).map(|p| on.grid(*p)).collect()
}

/// How large the mark of what a click would take is at least, in points: a tree in a wood drawn small would be lost in its own outline.
const LEAST_HOVER: f32 = 16.0;
/// The room between such a thing and the ring round it.
const HOVER_ROOM: f32 = 4.0;
/// Longer than this in either direction, in points, a thing is outlined however thin it is.
const RINGED: f32 = 48.0;

/// The ring round what is under the pointer where that is too small for its own outline to be seen: what lies `at` on screen.
fn ring_round(at: Rect) -> Option<Rect> {
    let small = at.width().min(at.height()) < LEAST_HOVER && at.width().max(at.height()) < RINGED;
    let ring = at.expand(HOVER_ROOM);
    small.then(|| Rect::from_center_size(ring.center(), ring.size().max(Vec2::splat(LEAST_HOVER))))
}

/// The shapes of one outline within `left` points; whether it was simplified: drawn as its bounds
/// box, or cut short at `left`.
fn outline(out: &mut Vec<EguiShape>, t: &Tokens, on: &OnScreen, view: Option<GridRect>, o: &Outline, left: &mut usize) -> bool {
    let clip = on.rect.expand(8.0);
    if o.style == Style::Hover {
        let bounds = match &o.geom {
            Geom::Box(c) => GridRect::bounding(c.iter().copied()),
            Geom::Region(region) => region.bounds(),
        };
        if let Some(ring) = bounds.and_then(|b| ring_round(on.screen_rect(b))) {
            let (casing, line, _) = strokes(t, o.style);
            let round = ring.width().min(ring.height()) / 2.0;
            out.extend(casing.into_iter().chain([line]).map(|stroke| EguiShape::rect_stroke(ring, round, stroke, StrokeKind::Middle)));
            return false;
        }
    }
    match &o.geom {
        Geom::Box(c) => polyline(out, t, closed(on, c), o.style, clip, left),
        Geom::Region(region) => {
            let Some(bounds) = region.bounds() else { return false };
            if view.is_some_and(|v| !v.intersects(&bounds)) {
                return false;
            }
            let mut rings = Vec::new();
            let mut count = 0usize;
            for ring in region.rings() {
                let mut traced = Vec::new();
                let points = ring.points();
                trace(points.iter().chain(points.first()).map(|p| on.grid(*p)), clip, &mut traced);
                count = count.saturating_add(traced.len());
                if count > *left {
                    polyline(out, t, closed(on, &corners(bounds)), o.style, clip, left);
                    return true;
                }
                rings.push(traced);
            }
            let mut capped = false;
            for r in rings {
                capped |= polyline(out, t, r, o.style, clip, left);
            }
            capped
        }
    }
}

/// The shapes of `overlay`'s outlines and selection shapes over the canvas `on`, at most
/// [`MAX_POINTS`] points in all; whether any was simplified.
pub(crate) fn lines(t: &Tokens, on: &OnScreen, overlay: &Overlay) -> (Vec<EguiShape>, bool) {
    let view = on.area();
    let clip = on.rect.expand(8.0);
    let mut left = MAX_POINTS;
    let (mut out, mut simplified) = (Vec::new(), false);
    for o in &overlay.outlines {
        simplified |= outline(&mut out, t, on, view, o, &mut left);
    }
    for s in &overlay.shapes {
        let mut points: Vec<Pos2> = s.ring.iter().map(|p| on.grid(*p)).collect();
        if s.closed
            && let Some(first) = points.first().copied()
        {
            points.push(first);
        }
        simplified |= polyline(&mut out, t, points, s.style, clip, &mut left);
    }
    (out, simplified)
}

/// The drawn screen bounding box of handle `h`, sized in screen points regardless of zoom.
pub fn handle_bounds(on: &OnScreen, h: &Handle) -> Rect {
    let side = match h.kind {
        HandleKind::Junction => JUNCTION_PX,
        HandleKind::Point | HandleKind::Corner | HandleKind::Side | HandleKind::Rotate => HANDLE_PX,
    };
    Rect::from_center_size(on.grid(h.at), Vec2::splat(side))
}

/// The hit-target rectangle of handle `h` on screen, [`HIT_PX`] wide in screen points at any zoom.
pub fn handle_hit_rect(on: &OnScreen, h: &Handle) -> Rect {
    Rect::from_center_size(on.grid(h.at), Vec2::splat(HIT_PX))
}

fn handle(painter: &Painter, t: &Tokens, on: &OnScreen, h: &Handle) {
    let at = on.grid(h.at);
    let half = HANDLE_PX / 2.0;
    let fill = if h.state == HandleState::Pressed { t.accent } else { t.raised };
    let line = Stroke::new(if h.state == HandleState::Hover { 2.5 } else { 1.5 }, t.accent);
    match h.kind {
        HandleKind::Corner | HandleKind::Side => {
            painter.rect(Rect::from_center_size(at, Vec2::splat(HANDLE_PX)), 1.0, fill, line, StrokeKind::Middle);
        }
        HandleKind::Point => {
            painter.circle(at, half, fill, line);
        }
        HandleKind::Junction => {
            let r = JUNCTION_PX / 2.0;
            let diamond = vec![Pos2::new(at.x, at.y - r), Pos2::new(at.x + r, at.y), Pos2::new(at.x, at.y + r), Pos2::new(at.x - r, at.y)];
            painter.add(EguiShape::convex_polygon(diamond, fill, line));
            painter.circle_filled(at, 2.0, if h.state == HandleState::Pressed { t.on_accent } else { t.accent });
        }
        HandleKind::Rotate => {
            painter.circle(at, half, fill, line);
            painter.circle_stroke(at, half - 2.5, Stroke::new(1.0, t.accent));
        }
    }
    // Focus and the magnetic state add a ring (a diamond for junctions): never told by colour alone.
    let focus_r = if h.kind == HandleKind::Junction { JUNCTION_PX / 2.0 + 4.0 } else { half + 4.0 };
    match h.state {
        HandleState::Focused => {
            if h.kind == HandleKind::Junction {
                let d = vec![
                    Pos2::new(at.x, at.y - focus_r),
                    Pos2::new(at.x + focus_r, at.y),
                    Pos2::new(at.x, at.y + focus_r),
                    Pos2::new(at.x - focus_r, at.y),
                    Pos2::new(at.x, at.y - focus_r),
                ];
                painter.add(EguiShape::line(d, Stroke::new(2.0, t.marker)));
            } else {
                painter.circle_stroke(at, focus_r, Stroke::new(2.0, t.marker));
            }
        }
        HandleState::Magnetic => {
            painter.circle_stroke(at, half + 3.0, Stroke::new(1.0, t.accent));
            painter.circle_stroke(at, half + 6.0, Stroke::new(1.0, t.accent));
        }
        _ => {}
    }
}

/// How large the sign of a warning is.
const SIGN: f32 = 13.0;
/// The room between a tag and what it names, in points; above, past the handle that turns it.
const TAG_GAP: f32 = 10.0;
const TAG_ABOVE: f32 = TAG_GAP + super::transform::STEM_PT as f32 + HIT_PX / 2.0;

/// Where a tag of `size` stands for what is drawn in `around`, on the canvas `within`: under it, or over or beside it where that keeps
/// it off `others` and there is none under it; where none is free, where it covers the least of them. Never over `around`, nor under
/// `lid`, which is drawn over it.
fn tag_place(size: Vec2, around: Rect, within: Rect, others: &[Rect], lid: Option<Rect>, look: TagLook) -> Rect {
    let (left, right) = (around.left() + size.x / 2.0, around.right() - size.x / 2.0);
    let xs = [around.center().x, left, right];
    let row = |top: f32| xs.map(|x| Rect::from_min_size(Pos2::new(x - size.x / 2.0, top), size));
    let beside = |left: f32| Rect::from_min_size(Pos2::new(left, around.center().y - size.y / 2.0), size);
    let (below, above) = (row(around.bottom() + TAG_GAP), row(around.top() - if look == TagLook::Room { TAG_GAP } else { TAG_ABOVE } - size.y));
    let all = below.into_iter().chain(above).chain([beside(around.right() + TAG_GAP), beside(around.left() - TAG_GAP - size.x)]);
    // A room among others has its name in it.
    let inside = Rect::from_min_size(Pos2::new(around.center().x - size.x / 2.0, around.bottom() - TAG_GAP - size.y), size);
    let all = all.chain((look == TagLook::Room && around.contains_rect(inside)).then_some(inside));
    let covered = |r: &Rect| -> f32 { others.iter().map(|o| r.intersect(*o)).filter(Rect::is_positive).map(|r| r.area()).sum() };
    let mut best: Option<(f32, Rect)> = None;
    let hidden = |r: &Rect| lid.is_some_and(|lid| lid.intersects(*r));
    for r in all.filter(|r| within.contains_rect(*r) && !hidden(r)) {
        let by = covered(&r);
        if best.is_none_or(|(b, _)| by < b) {
            best = Some((by, r));
        }
    }
    best.map_or_else(
        || {
            let beside_lid = lid.filter(|_| hidden(&below[0])).map_or(0.0, |lid| lid.left() - TAG_GAP - below[0].right());
            let at = below[0].translate(Vec2::new(beside_lid, 0.0));
            // Too long to stand there, it is over the lid, moved into the canvas so far that its words begin in sight.
            let over = lid.filter(|_| at.left() < within.left()).map_or(at.top(), |lid| lid.top() - TAG_GAP - size.y);
            let left = at.left().min(within.right() - size.x).max(within.left());
            Rect::from_min_size(Pos2::new(left, if over < within.top() { at.top() } else { over }), size)
        },
        |(_, r)| r,
    )
}

fn tag(painter: &Painter, t: &Tokens, on: &OnScreen, tag: &Tag, lid: Option<Rect>) {
    let galley = painter.layout_no_wrap(message(&tag.text), egui::FontId::proportional(crate::theme::SMALL_TEXT), t.on_accent);
    let warns = tag.look == TagLook::Warning;
    let sign = if warns { SIGN + 6.0 } else { 0.0 };
    let size = galley.size() + Vec2::new(16.0 + sign, 6.0);
    let screen = |r: &GridRect| Rect::from_two_pos(on.grid(r.min()), on.grid(r.max()));
    let pill = match &tag.around {
        Some(around) => {
            // Only those near enough to matter.
            let (around, within) = (screen(around), painter.clip_rect());
            let near = around.expand2(size + Vec2::splat(TAG_ABOVE));
            let others: Vec<Rect> = tag.clear_of.iter().map(screen).filter(|r| r.intersects(near)).collect();
            tag_place(size, around, within, &others, lid, tag.look)
        }
        None => egui::Align2::CENTER_TOP.anchor_size(on.grid(tag.anchor) + Vec2::new(0.0, TAG_GAP), size),
    };
    painter.rect(pill, t.radius, if warns { t.danger } else { t.accent }, Stroke::new(1.0, t.raised), StrokeKind::Outside);
    if warns {
        // A triangle with an exclamation mark: not told by colour alone.
        let c = Pos2::new(pill.min.x + 8.0 + SIGN / 2.0, pill.center().y);
        let half = SIGN / 2.0;
        let triangle = vec![c + Vec2::new(0.0, -half), c + Vec2::new(half, half), c + Vec2::new(-half, half)];
        painter.add(EguiShape::convex_polygon(triangle, t.on_accent, Stroke::NONE));
        painter.line_segment([c + Vec2::new(0.0, -2.0), c + Vec2::new(0.0, 2.0)], Stroke::new(1.5, t.danger));
        painter.circle_filled(c + Vec2::new(0.0, 4.0), 0.9, t.danger);
    }
    painter.galley(pill.min + Vec2::new(8.0 + sign, 3.0), galley, t.on_accent);
}

/// Draws `overlay` (but its ghosts: [`Ghosts`]) over the canvas `on`; whether an outline was drawn
/// simplified (past [`MAX_POINTS`]), to be said.
pub fn draw(painter: &Painter, t: &Tokens, on: &OnScreen, overlay: &Overlay) -> bool {
    draw_under(painter, t, on, overlay, None)
}

/// [`draw`], its tags kept out from under `lid`, which is drawn over the canvas after them.
pub fn draw_under(painter: &Painter, t: &Tokens, on: &OnScreen, overlay: &Overlay, lid: Option<Rect>) -> bool {
    let t = &t.over_map();
    let (shapes, simplified) = lines(t, on, overlay);
    painter.extend(shapes);
    for h in &overlay.handles {
        handle(painter, t, on, h);
    }
    for g in &overlay.tags {
        tag(painter, t, on, g, lid);
    }
    simplified
}

/// What the pointer is on in an overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// A handle, nearest inside its hit box (topmost on a tie).
    Handle(HandleId),
    /// An edge of an outline (by its place in the overlay's outlines, and the edge's in its rings
    /// in order), where V6 inserts a point.
    Segment { outline: usize, edge: usize },
    /// An edge of an overlay shape (by its place in the overlay's shapes, and the edge's index),
    /// where V6 inserts a point along a road or river's control polyline.
    ShapeSegment { shape: usize, edge: usize },
}

/// The distance from `p` to the segment `a`–`b`, on screen.
fn to_segment(a: Pos2, b: Pos2, p: Pos2) -> f32 {
    let ab = b - a;
    let k = if ab.length_sq() > 0.0 { ((p - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0) } else { 0.0 };
    p.distance(a + ab * k)
}

/// What `pos` hits in `overlay` on `on`: a handle whose [`HIT_PX`] square holds it (nearest first,
/// breaking ties by topmost / last drawn), else the nearest outline or shape edge within half of
/// [`HIT_PX`]; the same in points at any zoom.
pub fn hit(overlay: &Overlay, on: &OnScreen, pos: Pos2) -> Option<Hit> {
    let half = HIT_PX / 2.0;
    let mut best_handle: Option<(f32, HandleId)> = None;
    for h in overlay.handles.iter().rev() {
        let c = on.grid(h.at);
        if Rect::from_center_size(c, Vec2::splat(HIT_PX)).contains(pos) {
            let d = c.distance_sq(pos);
            if best_handle.is_none_or(|(b, _)| d < b) {
                best_handle = Some((d, h.id));
            }
        }
    }
    if let Some((_, id)) = best_handle {
        return Some(Hit::Handle(id));
    }
    let near = on.area_of(Rect::from_center_size(pos, Vec2::splat(HIT_PX)));
    let mut best: Option<(f32, Hit)> = None;
    let mut consider = |d: f32, hit: Hit| {
        if d <= half && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, hit));
        }
    };
    for (i, o) in overlay.outlines.iter().enumerate() {
        match &o.geom {
            Geom::Box(c) => {
                for e in 0..4 {
                    consider(to_segment(on.grid(c[e]), on.grid(c[(e + 1) % 4]), pos), Hit::Segment { outline: i, edge: e });
                }
            }
            Geom::Region(region) => {
                if let (Some(n), Some(b)) = (near, region.bounds())
                    && !n.intersects(&b)
                {
                    continue;
                }
                for (e, (a, b)) in region.rings().flat_map(|r| r.edges()).enumerate() {
                    consider(to_segment(on.grid(a), on.grid(b), pos), Hit::Segment { outline: i, edge: e });
                }
            }
        }
    }
    for (si, s) in overlay.shapes.iter().enumerate() {
        for (e, w) in s.ring.windows(2).enumerate() {
            consider(to_segment(on.grid(w[0]), on.grid(w[1]), pos), Hit::ShapeSegment { shape: si, edge: e });
        }
        if s.closed
            && s.ring.len() >= 2
            && let (Some(&last), Some(&first)) = (s.ring.last(), s.ring.first())
        {
            consider(to_segment(on.grid(last), on.grid(first), pos), Hit::ShapeSegment { shape: si, edge: s.ring.len() - 1 });
        }
    }
    best.map(|(_, h)| h)
}

/// `ghosts` drawn by `render` over `area` into `px` pixels, each at its opacity over the ones
/// before it (premultiplied, as `render` draws).
pub fn compose(ghosts: &[Ghost], area: GridRect, px: [u32; 2]) -> Result<Pixels, String> {
    let [w, h] = px;
    let len = usize::try_from(u64::from(w) * u64::from(h) * 4).map_err(|e| e.to_string())?;
    let mut out = vec![0u8; len];
    let cancel = CancelToken::new();
    for g in ghosts {
        let target = RenderTarget::raster(area, w, h).map_err(|e| message(&fantasymapcraft_base::Explain::message(&e)))?;
        let drawn = match CpuBackend.render(&g.list, target, &cancel, &NoProgress).map_err(|e| message(&fantasymapcraft_base::Explain::message(&e)))? {
            Output::Pixels(p) => p,
            _ => return Err(tr("The renderer returned a document for a raster.").to_owned()),
        };
        // In 16.16 fixed point: an opaque ghost over nothing is its drawing exactly, and any
        // other blend is within one level of the exact one. A transparent source pixel
        // (premultiplied: all four 0) leaves the one under it as it is, so it is skipped. A ghost
        // covers little of the canvas, and blending every pixel of a large one in floating point
        // took most of a frame (#534: about 100 ms at 3840 × 2160).
        const ONE: u32 = 1 << 16;
        let k = (g.opacity.get().clamp(0.0, 1.0) * f64::from(ONE)).round() as u32;
        for (d, s) in out.as_chunks_mut::<4>().0.iter_mut().zip(drawn.rgba().as_chunks::<4>().0).filter(|(_, s)| s[3] != 0) {
            let keep = ONE.saturating_sub(u32::from(s[3]) * k / 255);
            for c in 0..4 {
                d[c] = ((u32::from(s[c]) * k + u32::from(d[c]) * keep + ONE / 2) >> 16).min(255) as u8;
            }
        }
    }
    Pixels::new(w, h, out).map_err(|e| message(&fantasymapcraft_base::Explain::message(&e)))
}

/// What of the canvas `new` and `old`, drawn over `area` into `px` pixels, may differ in, as boxes of pixels (from, to); `None` where they
/// differ in more than which symbols they have, so that it is told by drawing it all.
///
/// A brush's ghosts are thousands of symbols of which a preview adds a few: those that both have, in the same order, are drawn alike
/// wherever no other one is.
fn changed(old: &[Ghost], new: &[Ghost], area: GridRect, px: [u32; 2]) -> Option<Vec<[u32; 4]>> {
    /// A symbol as it stands: which of `new`'s definitions it is, and its transform's bits.
    type Placed = (usize, [u64; 6]);
    type Symbols<'g> = Vec<(Placed, &'g Arc<RolePaints>)>;
    fn symbols<'g>(g: &'g Ghost, number: impl Fn(usize) -> usize) -> Option<Symbols<'g>> {
        let of = |item: &'g Item| match item {
            Item::Instance { symbol, xform, paints } => Some(((number(symbol.index()), xform.get().map(f64::to_bits)), paints)),
            _ => None,
        };
        g.list.items().iter().map(of).collect()
    }
    if old.len() != new.len() {
        return None;
    }
    let mut boxes: Vec<GridRect> = Vec::new();
    for (old, new) in old.iter().zip(new) {
        if old.opacity != new.opacity {
            return None;
        }
        let (was, now) = (old.list.defs().symbols(), new.list.defs().symbols());
        let same = |a: &SymbolDef, b: &SymbolDef| matches!((a, b), (SymbolDef::Art(a), SymbolDef::Art(b)) if Arc::ptr_eq(a, b)) || a == b;
        // One that is gone is numbered past those there are.
        let numbers: Vec<usize> = was.iter().enumerate().map(|(i, d)| now.iter().position(|n| same(d, n)).unwrap_or(now.len() + i)).collect();
        let before = symbols(old, |i| numbers.get(i).copied().unwrap_or(usize::MAX))?;
        let after = symbols(new, |i| i)?;
        let sorted = |of: &[(Placed, &Arc<RolePaints>)]| {
            let mut all: Vec<(Placed, usize)> = of.iter().enumerate().map(|(i, (k, _))| (*k, i)).collect();
            all.sort_unstable();
            all
        };
        let (a, b) = (sorted(&before), sorted(&after));
        let (mut gone, mut come) = (vec![false; before.len()], vec![false; after.len()]);
        let (mut i, mut j) = (0, 0);
        loop {
            match (a.get(i), b.get(j)) {
                (None, None) => break,
                (Some((x, _)), Some((y, _))) if x == y => (i, j) = (i + 1, j + 1),
                (Some((x, at)), y) if y.is_none_or(|(y, _)| x < y) => {
                    gone.iter_mut().skip(*at).take(1).for_each(|g| *g = true);
                    i += 1;
                }
                (_, Some((_, at))) => {
                    come.iter_mut().skip(*at).take(1).for_each(|c| *c = true);
                    j += 1;
                }
                (Some(_), None) => break,
            }
        }
        // What both have is in one order and of the same paints.
        let mut was = before.iter().zip(&gone).filter(|(_, gone)| !**gone).map(|(s, _)| s);
        let mut now = after.iter().zip(&come).filter(|(_, come)| !**come).map(|(s, _)| s);
        loop {
            match (was.next(), now.next()) {
                (None, None) => break,
                (Some((a, paint)), Some((b, with))) if a == b && (Arc::ptr_eq(paint, with) || paint == with) => {}
                _ => return None,
            }
        }
        for (list, out) in [(&old.list, &gone), (&new.list, &come)] {
            for (item, _) in list.items().iter().zip(out).filter(|(_, out)| **out) {
                boxes.push(symbol_box(list, item)?);
            }
        }
    }
    // The squares of pixels they reach, those beside one another in a row together.
    const SQUARE: u32 = 128;
    let [cols, rows] = px.map(|n| n.div_ceil(SQUARE));
    let mut reached = vec![false; usize::try_from(u64::from(cols) * u64::from(rows)).ok()?];
    let across = |lo: i64, hi: i64| hi.abs_diff(lo).max(1) as f64;
    let scale = [f64::from(px[0]) / across(area.min().x, area.max().x), f64::from(px[1]) / across(area.min().y, area.max().y)];
    for b in boxes {
        let to = |v: i64, from: i64, scale: f64, by: f64| (((v.saturating_sub(from)) as f64 * scale + by) / f64::from(SQUARE)).floor();
        let [x0, y0] = [to(b.min().x, area.min().x, scale[0], -2.0), to(b.min().y, area.min().y, scale[1], -2.0)];
        let [x1, y1] = [to(b.max().x, area.min().x, scale[0], 2.0), to(b.max().y, area.min().y, scale[1], 2.0)];
        if x1 < 0.0 || y1 < 0.0 || x0 >= f64::from(cols) || y0 >= f64::from(rows) {
            continue;
        }
        let [x0, y0] = [x0, y0].map(|v| v.max(0.0) as u32);
        for y in y0..=(y1 as u32).min(rows - 1) {
            for x in x0..=(x1 as u32).min(cols - 1) {
                reached.iter_mut().skip(y as usize * cols as usize + x as usize).take(1).for_each(|r| *r = true);
            }
        }
    }
    let mut out: Vec<[u32; 4]> = Vec::new();
    for (y, row) in (0u32..).zip(reached.chunks(cols.max(1) as usize)) {
        for (x, _) in (0u32..).zip(row).filter(|(_, r)| **r) {
            let square = [x * SQUARE, y * SQUARE, ((x + 1) * SQUARE).min(px[0]), ((y + 1) * SQUARE).min(px[1])];
            match out.last_mut() {
                Some(last) if last[1] == square[1] && last[2] == square[0] => last[2] = square[2],
                _ => out.push(square),
            }
        }
    }
    Some(out)
}

/// The box a symbol of `list` is drawn in, its lines' width with it; `None` for anything else.
fn symbol_box(list: &DisplayList, item: &Item) -> Option<GridRect> {
    let Item::Instance { symbol, xform, paints } = item else { return None };
    let (size, by) = (list.defs().symbol(*symbol)?.size(), paints.line_width().0 as f64);
    let (w, h) = (size.x as f64 + by, size.y as f64 + by);
    let corners = [[-by, -by], [w, -by], [w, h], [-by, h]].map(|[x, y]| xform.apply(x, y));
    let point = |[x, y]: [f64; 2]| GridPoint::new(x as i64, y as i64);
    GridRect::bounding(corners.map(point))
}

/// The part of `area`, drawn into `px` pixels, that the box of pixels `part` shows.
fn part_of(area: GridRect, px: [u32; 2], part: [u32; 4]) -> GridRect {
    let at = |lo: i64, hi: i64, n: u32, k: u32| lo.saturating_add((i128::from(hi.saturating_sub(lo)) * i128::from(k) / i128::from(n.max(1))) as i64);
    let x = |k: u32| at(area.min().x, area.max().x, px[0], k);
    let y = |k: u32| at(area.min().y, area.max().y, px[1], k);
    GridRect::new(GridPoint::new(x(part[0]), y(part[1])), GridPoint::new(x(part[2]), y(part[3])))
}

/// The ghosts' texture: drawn again when the ghosts, the view or the canvas's size change; where only some of their symbols did, about
/// those alone.
#[derive(Default)]
pub struct Ghosts {
    shown: Option<(Vec<Ghost>, GridRect, [u32; 2], TextureHandle)>,
    /// Why the ghosts could not be drawn, until they are (rule 15).
    pub failed: Option<String>,
}

impl Ghosts {
    /// Whether `ghosts` are what was drawn last (none count as drawn).
    pub fn shows(&self, ghosts: &[Ghost]) -> bool {
        ghosts.is_empty() || self.shown.as_ref().is_some_and(|(g, ..)| g.as_slice() == ghosts)
    }

    /// Draws `ghosts` over the canvas `on`, `px` physical pixels; nothing when there are none.
    pub fn draw(&mut self, ctx: &Context, painter: &Painter, on: &OnScreen, px: [u32; 2], ghosts: &[Ghost]) {
        if ghosts.is_empty() {
            self.shown = None;
            self.failed = None;
            return;
        }
        let Some(area) = on.area() else { return };
        // At most the longest side a texture may have: past it, drawn smaller and stretched over
        // the canvas (a softer picture of the ghosts, never refused by the graphics device).
        let max = u32::try_from(ctx.input(|i| i.max_texture_side)).unwrap_or(u32::MAX).max(1);
        let longest = px[0].max(px[1]).max(1);
        let size = if longest <= max { px } else { px.map(|n| u32::try_from(u64::from(n) * u64::from(max) / u64::from(longest)).unwrap_or(max).max(1)) };
        let fresh = self.shown.as_ref().is_some_and(|(g, a, p, _)| g.as_slice() == ghosts && *a == area && *p == size);
        if !fresh && let Err(e) = self.drawn(ctx, area, size, ghosts) {
            self.shown = None;
            self.failed = Some(e);
        }
        if let Some((_, _, _, texture)) = &self.shown {
            painter.image(texture.id(), on.rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
    }

    /// Draws `ghosts` over `area` into the texture, `size` pixels.
    fn drawn(&mut self, ctx: &Context, area: GridRect, size: [u32; 2], ghosts: &[Ghost]) -> Result<(), String> {
        let image = |p: &Pixels| egui::ColorImage::from_rgba_premultiplied([p.width() as usize, p.height() as usize], p.rgba());
        let parts = self.shown.as_ref().filter(|(_, a, p, _)| *a == area && *p == size).and_then(|(old, ..)| changed(old, ghosts, area, size));
        if let (Some(parts), Some((shown, _, _, texture))) = (parts, self.shown.as_mut()) {
            for part in parts {
                let [x0, y0, x1, y1] = part;
                let drawn = compose(ghosts, part_of(area, size, part), [x1 - x0, y1 - y0])?;
                texture.set_partial([x0 as usize, y0 as usize], image(&drawn), TextureOptions::LINEAR);
            }
            *shown = ghosts.to_vec();
        } else {
            self.shown = None;
            let whole = compose(ghosts, area, size)?;
            self.shown = Some((ghosts.to_vec(), area, size, ctx.load_texture("canvas ghosts", image(&whole), TextureOptions::LINEAR)));
        }
        self.failed = None;
        Ok(())
    }

    /// What its texture holds, in bytes, for the session's caches.
    pub fn bytes(&self) -> u64 {
        self.shown.as_ref().map_or(0, |(_, _, [w, h], _)| u64::from(*w) * u64::from(*h) * 4)
    }

    /// Tests: ghosts shown in a texture of `px` pixels, a cache the canvas cannot let go.
    #[cfg(test)]
    pub(super) fn holding(ctx: &Context, px: [u32; 2]) -> Ghosts {
        let image = egui::ColorImage::filled([px[0] as usize, px[1] as usize], Color32::TRANSPARENT);
        let area = GridRect::new(GridPoint::new(0, 0), GridPoint::new(1, 1));
        Ghosts { shown: Some((Vec::new(), area, px, ctx.load_texture("test ghosts", image, TextureOptions::LINEAR))), failed: None }
    }
}

/// What an armed symbol's next placement draws (R5 V5a), with its anchor at the map's origin:
/// `derive::instance_list`'s list, the function the map's own drawing of a placed symbol goes
/// through, and the map rectangle it covers there. A placement at a point draws this moved there.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaceGhost {
    pub list: DisplayList,
    pub covers: GridRect,
}

impl PlaceGhost {
    /// The map rectangle (map units: x0, y0, x1, y1) it covers with its anchor at `at`.
    pub fn covers_at(&self, at: [f64; 2]) -> [f64; 4] {
        let ((x0, y0), (x1, y1)) = (self.covers.min().to_mu(), self.covers.max().to_mu());
        [x0.0 + at[0], y0.0 + at[1], x1.0 + at[0], y1.0 + at[1]]
    }
}

/// How opaque the placement ghost is drawn.
pub const PLACE_GHOST_OPACITY: f32 = 0.6;
/// The most pixels a side of the placement ghost's texture holds (past it, it is drawn enlarged).
const PLACE_GHOST_MAX_PX: f32 = 2048.0;

/// The pixel size of the placement ghost's texture when it covers `covers` and its longer side
/// is `long` pixels on screen: that side rounded up to a power of two (at most
/// [`PLACE_GHOST_MAX_PX`]), the other in the ghost's own proportion. Zooming changes it only when
/// the size on screen crosses a power of two; between, the texture is drawn scaled (at most
/// halved, never enlarged below the cap).
fn place_ghost_px(covers: GridRect, long: f32) -> [u32; 2] {
    let ((x0, y0), (x1, y1)) = (covers.min().to_mu(), covers.max().to_mu());
    let (w, h) = ((x1.0 - x0.0).max(0.0), (y1.0 - y0.0).max(0.0));
    let q = (long.clamp(1.0, PLACE_GHOST_MAX_PX).ceil() as u32).next_power_of_two().min(PLACE_GHOST_MAX_PX as u32);
    let short = |a: f64, b: f64| if b > 0.0 { ((f64::from(q) * a / b).round() as u32).clamp(1, q) } else { q };
    if w >= h { [q, short(h, w)] } else { [short(w, h), q] }
}

/// The placement ghost's texture: drawn again only when the ghost changes or its size on screen
/// crosses a power of two ([`place_ghost_px`]); a drawing that failed is not tried again for the
/// same ghost and size.
#[derive(Default)]
pub struct PlaceGhostTexture {
    shown: Option<(PlaceGhost, [u32; 2], TextureHandle)>,
    /// The ghost and size whose drawing failed last, and why, until one is drawn (rule 15).
    failed_for: Option<(PlaceGhost, [u32; 2])>,
    pub failed: Option<String>,
    /// Where it was painted last in the frame's paint list.
    pub(super) slot: Option<egui::layers::ShapeIdx>,
    /// How many drawings were started (tests).
    pub(crate) renders: u64,
}

impl PlaceGhostTexture {
    /// Draws `ghost` with its anchor at the map point `at` over the canvas `on`: translucent, in a
    /// dashed outline of what it covers. Gives the outline's rectangle.
    pub fn draw(&mut self, ctx: &Context, painter: &Painter, on: &OnScreen, ghost: &PlaceGhost, at: [f64; 2], t: &Tokens) -> Option<Rect> {
        let rect = self.paint(ctx, painter, on, ghost, at, PLACE_GHOST_OPACITY)?;
        let corners = vec![rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom(), rect.left_top()];
        painter.extend(EguiShape::dashed_line(&corners, Stroke::new(1.5, t.marker), 5.0, 4.0));
        Some(rect)
    }

    /// Draws `ghost` as [`Self::draw`] does, at `opacity` and without the outline.
    pub fn paint(&mut self, ctx: &Context, painter: &Painter, on: &OnScreen, ghost: &PlaceGhost, at: [f64; 2], opacity: f32) -> Option<Rect> {
        self.slot = None;
        let ppp = ctx.pixels_per_point();
        let [x0, y0, x1, y1] = ghost.covers_at(at);
        let rect = Rect::from_min_max(on.screen([x0, y0]), on.screen([x1, y1]));
        if !rect.is_finite() || !rect.intersects(on.rect) {
            return None;
        }
        let px = place_ghost_px(ghost.covers, rect.width().max(rect.height()) * ppp);
        let is = |g: &PlaceGhost, p: &[u32; 2]| g == ghost && *p == px;
        let current = self.shown.as_ref().is_some_and(|(g, p, _)| is(g, p));
        let failed_before = self.failed_for.as_ref().is_some_and(|(g, p)| is(g, p));
        if !current && !failed_before {
            self.shown = None;
            self.failed_for = None;
            self.renders = self.renders.saturating_add(1);
            let drawn = RenderTarget::raster(ghost.covers, px[0], px[1]).map_err(|e| message(&fantasymapcraft_base::Explain::message(&e))).and_then(|target| {
                CpuBackend.render(&ghost.list, target, &CancelToken::new(), &NoProgress).map_err(|e| message(&fantasymapcraft_base::Explain::message(&e)))
            });
            match drawn {
                Ok(Output::Pixels(p)) => {
                    let image = egui::ColorImage::from_rgba_premultiplied([p.width() as usize, p.height() as usize], p.rgba());
                    let texture = ctx.load_texture("placement ghost", image, TextureOptions::LINEAR);
                    self.shown = Some((ghost.clone(), px, texture));
                    self.failed = None;
                }
                Ok(_) => self.failed = Some(tr("The renderer returned a document for a raster.").to_owned()),
                Err(e) => self.failed = Some(e),
            }
            if self.shown.is_none() {
                self.failed_for = Some((ghost.clone(), px));
            }
        }
        if let Some((_, _, texture)) = &self.shown {
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            self.slot = Some(painter.image(texture.id(), rect, uv, Color32::WHITE.gamma_multiply(opacity)));
        }
        Some(rect)
    }

    /// Its texture, while it has one.
    pub(super) fn texture_id(&self) -> Option<egui::TextureId> {
        self.shown.as_ref().map(|(_, _, t)| t.id())
    }

    /// Lets the texture go (no symbol is armed).
    pub fn clear(&mut self) {
        self.shown = None;
        self.failed_for = None;
        self.failed = None;
    }

    /// What its texture holds, in bytes, for the session's caches.
    pub fn bytes(&self) -> u64 {
        self.shown.as_ref().map_or(0, |(_, [w, h], _)| u64::from(*w) * u64::from(*h) * 4)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use fantasymapcraft_base::{Limits, ObjectId};
    use fantasymapcraft_derive::{Defs, DisplayList, Item, Lod, Opacity, Paint, PathStyle, ViewId};
    use fantasymapcraft_geom::{BooleanBudget, MultiPolygon};
    use fantasymapcraft_pack::Colour;

    use super::*;

    fn gp(x: f64, y: f64) -> GridPoint {
        GridPoint::from_mu(Mu(x), Mu(y)).unwrap()
    }

    /// 01-ux-concept §6.1: a handle is hit within its 24-point square, and an outline within 12
    /// points of its edge, at the farthest zoom, at 1:1 and close up alike.
    #[test]
    fn a_handle_and_an_outline_are_hit_within_24_points_at_any_zoom() {
        let id = HandleId { object: ObjectId::from_raw(7).unwrap(), index: 0 };
        let at = gp(500.0, 500.0);
        let corners = [gp(500.0, 500.0), gp(600.0, 500.0), gp(600.0, 600.0), gp(500.0, 600.0)];
        let overlay = Overlay {
            outlines: vec![Outline { geom: Geom::Box(corners), style: Style::Selected }],
            handles: vec![Handle { id, at, kind: HandleKind::Corner, state: HandleState::Idle }],
            ..Overlay::default()
        };
        for scale in [1.0 / 256.0, 1.0, 64.0] {
            let on = OnScreen { rect: Rect::from_min_size(Pos2::new(40.0, 30.0), Vec2::new(800.0, 600.0)), centre: [500.0, 500.0], scale };
            let c = on.screen([500.0, 500.0]);
            assert_eq!(hit(&overlay, &on, c + Vec2::new(11.0, -11.0)), Some(Hit::Handle(id)), "inside the square at {scale}");
            assert_ne!(hit(&overlay, &on, c + Vec2::new(-13.0, -13.0)), Some(Hit::Handle(id)), "past it at {scale}");
            // Off the handle, along the box's top edge (at the farthest zoom the box is a point on
            // screen, all under the handle, so only the handle is tried there).
            if scale >= 1.0 {
                let mid = on.screen([550.0, 500.0]);
                assert_eq!(hit(&overlay, &on, mid + Vec2::new(0.0, -11.0)), Some(Hit::Segment { outline: 0, edge: 0 }), "near the edge at {scale}");
                assert_eq!(hit(&overlay, &on, mid + Vec2::new(0.0, -13.0)), None, "past 12 points of it at {scale}");
            }
        }
    }

    /// Review round 1 (finding 3): a selected region 16k map units wide at 256 points a map unit,
    /// its left edge through the view, is dashed only where it crosses the view, far within the
    /// cap, and so is the same rectangle drawn as a box (the path a bounds-box fallback takes).
    #[test]
    fn a_huge_outline_seen_close_is_dashed_only_on_screen_within_the_cap() {
        let t = crate::theme::Tokens::for_kind(crate::theme::ThemeKind::Paper);
        let c = [gp(0.0, 0.0), gp(16000.0, 0.0), gp(16000.0, 16000.0), gp(0.0, 16000.0)];
        let square = MultiPolygon::from_loops(&[c], &Limits::default(), &BooleanBudget::default()).unwrap();
        let on = OnScreen { rect: Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0)), centre: [0.0, 8000.0], scale: 256.0 };
        for geom in [Geom::Region(Arc::new(square)), Geom::Box(c)] {
            let overlay = Overlay { outlines: vec![Outline { geom, style: Style::Selected }], ..Overlay::default() };
            let (shapes, simplified) = lines(&t, &on, &overlay);
            let dashes = shapes.iter().filter(|s| matches!(s, EguiShape::LineSegment { .. })).count();
            let points: usize = shapes
                .iter()
                .map(|s| match s {
                    EguiShape::LineSegment { .. } => 2,
                    EguiShape::Path(p) => p.points.len(),
                    _ => 0,
                })
                .sum();
            // 616 points of edge in view (the view grown by 8), a dash every 10.
            assert!((50..100).contains(&dashes), "only the edge on screen is dashed: {dashes}");
            assert!(points <= MAX_POINTS && !simplified, "{points} points");
        }
    }

    /// The dashes cut where a line crosses the view are the whole line's dashes there: the pattern's
    /// phase runs on along what lies off screen. Past the points left, dashing stops and says so.
    #[test]
    fn clipped_dashes_keep_the_whole_lines_phase_and_stop_at_the_cap() {
        let clip = Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 600.0));
        let line = [Pos2::new(-5003.3, 100.0), Pos2::new(-1000.0, 100.0), Pos2::new(700.0, 100.0)];
        let (mut all, mut got) = (usize::MAX, Vec::new());
        assert!(!dashes(&line, clip, 6.0, 4.0, &mut all, &mut got));
        let mut want = Vec::new();
        let mut x = -5003.3f64;
        while x < 600.0 {
            let (a, b) = (x.max(0.0), (x + 6.0).min(600.0));
            if b > a {
                want.push((a, b));
            }
            x += 10.0;
        }
        assert_eq!(got.len(), want.len());
        for (g, w) in got.iter().zip(&want) {
            assert!((f64::from(g[0].x) - w.0).abs() < 0.01 && (f64::from(g[1].x) - w.1).abs() < 0.01, "{g:?} against {w:?}");
        }
        let (mut left, mut few) = (10, Vec::new());
        assert!(dashes(&line, clip, 6.0, 4.0, &mut left, &mut few), "stopped at the cap");
        assert_eq!(few.len(), 5);
    }

    /// A ghost is `render`'s drawing of its list over the canvas's map area at its own size, scaled
    /// by its opacity, and lies where the canvas shows that area: a map point inside the drawn
    /// square is inked at the pixel of its screen point and one outside it is not.
    #[test]
    fn a_ghost_is_drawn_where_render_draws_it() {
        let square = MultiPolygon::from_loops(
            &[[gp(100.0, 100.0), gp(200.0, 100.0), gp(200.0, 200.0), gp(100.0, 200.0)]],
            &Limits::default(),
            &BooleanBudget::default(),
        )
        .unwrap();
        let item = Item::Path { geom: Arc::new(square), style: PathStyle::Fill, paint: Paint::Solid(Colour([200, 40, 30, 255])) };
        let list = DisplayList::new(vec![item], Defs::default(), ViewId(1), Lod::FULL).unwrap();
        for (scale, centre) in [(1.0, [150.0, 150.0]), (2.5, [130.0, 170.0])] {
            let on = OnScreen { rect: Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(320.0, 240.0)), centre, scale };
            let (area, px) = (on.area().unwrap(), [320, 240]);
            let whole = compose(&[Ghost { list: list.clone(), opacity: Opacity::OPAQUE }], area, px).unwrap();
            let target = RenderTarget::raster(area, px[0], px[1]).unwrap();
            let Output::Pixels(drawn) = CpuBackend.render(&list, target, &CancelToken::new(), &NoProgress).unwrap() else { panic!("pixels") };
            assert_eq!(whole, drawn, "opaque, it is render's drawing at {scale}");
            let half = compose(&[Ghost { list: list.clone(), opacity: Opacity::new(0.5).unwrap() }], area, px).unwrap();
            let alpha = |p: &Pixels, at: [f64; 2]| {
                let s = on.screen(at) - on.rect.min;
                let i = (s.y as usize * px[0] as usize + s.x as usize) * 4 + 3;
                p.rgba()[i]
            };
            let (inside, outside) = ([150.0, 150.0], [90.0, 150.0]);
            assert!(alpha(&whole, inside) > 250 && alpha(&whole, outside) == 0, "inked where the square is on screen at {scale}");
            assert!(alpha(&half, inside) < alpha(&whole, inside) && alpha(&half, inside) > 100, "at half opacity, half inked at {scale}");
        }
    }

    /// #534: ghosts are blended in fixed point. One translucent ghost over another is, channel by
    /// channel, within one level of the exact blend of their drawings, and where neither draws
    /// the canvas stays clear.
    #[test]
    fn a_ghost_over_another_is_within_one_level_of_the_exact_blend() {
        let square = |x0: f64, colour: [u8; 4]| {
            let geom = MultiPolygon::from_loops(
                &[[gp(x0, 100.0), gp(x0 + 100.0, 100.0), gp(x0 + 100.0, 200.0), gp(x0, 200.0)]],
                &Limits::default(),
                &BooleanBudget::default(),
            )
            .unwrap();
            let item = Item::Path { geom: Arc::new(geom), style: PathStyle::Fill, paint: Paint::Solid(Colour(colour)) };
            DisplayList::new(vec![item], Defs::default(), ViewId(1), Lod::FULL).unwrap()
        };
        let (under, over) = (square(100.0, [200, 40, 30, 255]), square(150.0, [20, 90, 220, 180]));
        let (ku, ko) = (0.7, 0.45);
        let (area, px) = (GridRect::new(gp(0.0, 0.0), gp(320.0, 240.0)), [320, 240]);
        let ghosts = [Ghost { list: under.clone(), opacity: Opacity::new(ku).unwrap() }, Ghost { list: over.clone(), opacity: Opacity::new(ko).unwrap() }];
        let blended = compose(&ghosts, area, px).unwrap();
        let drawn = |list: &DisplayList| {
            let Output::Pixels(p) = CpuBackend.render(list, RenderTarget::raster(area, px[0], px[1]).unwrap(), &CancelToken::new(), &NoProgress).unwrap()
            else {
                panic!("pixels")
            };
            p
        };
        let (u, o) = (drawn(&under), drawn(&over));
        let mut overlapped = 0;
        for ((b, u), o) in blended.rgba().chunks(4).zip(u.rgba().chunks(4)).zip(o.rgba().chunks(4)) {
            let a = f64::from(o[3]) * ko / 255.0;
            for c in 0..4 {
                let exact = f64::from(o[c]) * ko + f64::from(u[c]) * ku * (1.0 - a);
                assert!((f64::from(b[c]) - exact).abs() <= 1.0, "{} against {exact}", b[c]);
            }
            overlapped += usize::from(u[3] > 0 && o[3] > 0);
            if u[3] == 0 && o[3] == 0 {
                assert_eq!(b, [0, 0, 0, 0], "clear where neither draws");
            }
        }
        assert!(overlapped > 0, "the ghosts overlap");
    }

    /// R5 V5a review: the placement ghost is not drawn again every frame while zooming (only when
    /// its size on screen crosses a power of two), and a drawing that failed is not retried for
    /// the same ghost and size.
    #[test]
    fn the_placement_ghost_is_drawn_again_only_at_a_new_size_step_and_never_after_a_failure() {
        let ctx = Context::default();
        let t = crate::theme::Tokens::for_kind(crate::theme::ThemeKind::Paper);
        let painter = Painter::new(ctx.clone(), egui::LayerId::background(), Rect::EVERYTHING);
        let covers = GridRect::new(gp(-50.0, -25.0), gp(50.0, 25.0));
        let square =
            MultiPolygon::from_loops(&[[gp(-50.0, -25.0), gp(50.0, -25.0), gp(50.0, 25.0), gp(-50.0, 25.0)]], &Limits::default(), &BooleanBudget::default())
                .unwrap();
        let item = Item::Path { geom: Arc::new(square), style: PathStyle::Fill, paint: Paint::Solid(Colour([200, 40, 30, 255])) };
        let ghost = PlaceGhost { list: DisplayList::new(vec![item], Defs::default(), ViewId(0), Lod::FULL).unwrap(), covers };
        let on = |scale: f64| OnScreen { rect: Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0)), centre: [0.0, 0.0], scale };
        let mut texture = PlaceGhostTexture::default();
        let mut renders = Vec::new();
        // A slow zoom: 100 points wide growing by steps of 1.05.
        let mut scale = 1.0;
        for _ in 0..15 {
            texture.draw(&ctx, &painter, &on(scale), &ghost, [0.0, 0.0], &t).unwrap();
            scale *= 1.05;
            assert!(texture.failed.is_none());
            renders.push(texture.renders);
        }
        assert!(renders.last() > renders.first(), "a size twice as large is drawn again: {renders:?}");
        assert!(*renders.last().unwrap() < 4, "not every frame of the zoom: {renders:?}");
        // A ghost the renderer refuses (it covers nothing) is tried once, not every frame.
        let flat = PlaceGhost { covers: GridRect::new(gp(0.0, 0.0), gp(0.0, 0.0)), ..ghost };
        let before = texture.renders;
        for _ in 0..3 {
            texture.draw(&ctx, &painter, &on(1.0), &flat, [0.0, 0.0], &t);
            assert!(texture.failed.is_some(), "the failure is said");
        }
        assert_eq!(texture.renders, before + 1);
    }

    /// D166 J6: Point and Junction handles stay the same size in screen points across zoom while
    /// the map scale changes, Junction differs in size/shape from Point, and open shape segments
    /// are hit within half of `HIT_PX` at any zoom.
    #[test]
    fn junction_and_point_handles_keep_screen_size_and_hit_shape_segments_across_zoom() {
        let obj = ObjectId::from_raw(9).unwrap();
        let a = gp(0.0, 0.0);
        let b = gp(200.0, 0.0);
        let pt = Handle { id: HandleId { object: obj, index: 0 }, at: a, kind: HandleKind::Point, state: HandleState::Idle };
        let jn = Handle { id: HandleId { object: obj, index: 1 }, at: b, kind: HandleKind::Junction, state: HandleState::Idle };
        let overlay = Overlay {
            shapes: vec![fantasymapcraft_tools::interact::overlay::Shape { ring: vec![a, b], closed: false, style: Style::Hover }],
            handles: vec![pt, jn],
            ..Overlay::default()
        };
        let mut prev_pt_size = None;
        let mut prev_jn_size = None;
        let mut prev_dist = None;
        for scale in [0.5, 1.0, 4.0] {
            let on = OnScreen { rect: Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0)), centre: [100.0, 0.0], scale };
            let pt_rect = handle_bounds(&on, &pt);
            let jn_rect = handle_bounds(&on, &jn);
            assert_ne!(pt_rect.size(), jn_rect.size(), "junction handle differs in geometry from point handle");
            if let Some(p) = prev_pt_size {
                assert_eq!(pt_rect.size(), p, "point handle screen size stays constant at scale {scale}");
            }
            if let Some(j) = prev_jn_size {
                assert_eq!(jn_rect.size(), j, "junction handle screen size stays constant at scale {scale}");
            }
            let dist = on.grid(a).distance(on.grid(b));
            if let Some(d) = prev_dist {
                assert!(dist > d, "map spacing grows with zoom: {dist} > {d}");
            }
            prev_pt_size = Some(pt_rect.size());
            prev_jn_size = Some(jn_rect.size());
            prev_dist = Some(dist);

            let mid = on.screen([100.0, 0.0]);
            assert_eq!(hit(&overlay, &on, mid + Vec2::new(0.0, 10.0)), Some(Hit::ShapeSegment { shape: 0, edge: 0 }));
            assert_eq!(hit(&overlay, &on, mid + Vec2::new(0.0, 14.0)), None);
        }
    }

    /// D166 J6: When two handles' 24-point hit squares overlap, `hit` picks the nearest handle
    /// rather than unconditionally returning the topmost one, and breaks exact distance ties by
    /// topmost (last drawn).
    #[test]
    fn nearest_handle_wins_when_hit_boxes_overlap() {
        let obj = ObjectId::from_raw(11).unwrap();
        let h0 = Handle { id: HandleId { object: obj, index: 0 }, at: gp(100.0, 0.0), kind: HandleKind::Point, state: HandleState::Idle };
        let h1 = Handle { id: HandleId { object: obj, index: 1 }, at: gp(110.0, 0.0), kind: HandleKind::Point, state: HandleState::Idle };
        let overlay = Overlay { handles: vec![h0, h1], ..Overlay::default() };
        let on = OnScreen { rect: Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0)), centre: [105.0, 0.0], scale: 1.0 };

        // 2 pt right of h0 (8 pt left of h1): inside both 24-pt hit squares, nearer h0.
        assert_eq!(hit(&overlay, &on, on.screen([102.0, 0.0])), Some(Hit::Handle(h0.id)), "nearer handle wins over topmost");
        // 2 pt left of h1 (8 pt right of h0): nearer h1.
        assert_eq!(hit(&overlay, &on, on.screen([108.0, 0.0])), Some(Hit::Handle(h1.id)), "nearer second handle wins");
        // Exact midpoint (5 pt from both): topmost (last drawn, h1) breaks the tie.
        assert_eq!(hit(&overlay, &on, on.screen([105.0, 0.0])), Some(Hit::Handle(h1.id)), "topmost breaks exact ties");
    }

    /// A tag keeps off the other names while a place is free, inside the canvas, and never covers what it names, free place or not.
    #[test]
    fn a_tag_keeps_off_other_names_and_never_covers_its_own() {
        let canvas = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let own = Rect::from_center_size(Pos2::new(400.0, 300.0), Vec2::new(200.0, 40.0));
        let size = Vec2::new(120.0, 24.0);
        let beside = |x: f32, y: f32| Rect::from_center_size(Pos2::new(x, y), Vec2::new(260.0, 60.0));
        let mut others = Vec::new();
        let mut places = Vec::new();
        for more in [None, Some(beside(400.0, 360.0)), Some(beside(400.0, 215.0)), Some(beside(640.0, 300.0))] {
            others.extend(more);
            let at = tag_place(size, own, canvas, &others, None, TagLook::Name);
            assert!(!at.intersects(own) && canvas.contains_rect(at), "{at:?}");
            assert!(others.iter().all(|o| !o.intersects(at)), "{at:?} on {others:?}");
            places.push(at);
        }
        assert!(places.windows(2).all(|w| w[0] != w[1]), "each time another place: {places:?}");
        others.push(beside(160.0, 300.0));
        assert!(!tag_place(size, own, canvas, &others, None, TagLook::Name).intersects(own), "with none free");
        // At the canvas's foot it goes above.
        let low = own.translate(Vec2::new(0.0, 270.0));
        assert!(tag_place(size, low, canvas, &[], None, TagLook::Name).bottom() < low.top());
        // What lies over the canvas does not hide it, where it would have stood there and where nothing else is left.
        for around in [own, canvas] {
            let free = tag_place(size, around, canvas, &[], None, TagLook::Name);
            assert!(!tag_place(size, around, canvas, &[], Some(free), TagLook::Name).intersects(free));
        }
    }

    /// What a click would take is marked by a ring of two lines where it is small, a tree in a wood, never less than so large, and
    /// round it; where it is large enough to be seen, or long, by its own outline.
    #[test]
    fn a_small_thing_under_the_pointer_has_a_ring_round_it() {
        let t = Tokens::for_kind(crate::theme::ThemeKind::Paper);
        let shapes = |wide: f64, high: f64| {
            let q = |x: f64, y: f64| GridPoint::from_mu(Mu(x), Mu(y)).unwrap();
            let geom = Geom::Box([q(0.0, 0.0), q(wide, 0.0), q(wide, high), q(0.0, high)]);
            let on = OnScreen { rect: Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0)), centre: [0.0, 0.0], scale: 1.0 };
            (lines(&t, &on, &Overlay { outlines: vec![Outline { geom, style: Style::Hover }], ..Overlay::default() }).0, on)
        };
        let (tree, on) = shapes(5.0, 12.0);
        let rings: Vec<Rect> = tree.iter().filter_map(|s| if let EguiShape::Rect(r) = s { Some(r.rect) } else { None }).collect();
        let itself = Rect::from_two_pos(on.screen([0.0, 0.0]), on.screen([5.0, 12.0]));
        assert!(rings.len() == 2 && tree.len() == 2 && rings.iter().all(|r| r.width() >= 16.0 && r.contains_rect(itself)), "{tree:?}");
        for (wide, high) in [(60.0, 40.0), (300.0, 4.0)] {
            assert!(shapes(wide, high).0.iter().all(|s| matches!(s, EguiShape::Path(_))), "{wide} by {high}: its own outline");
        }
    }

    /// Ghosts of which some symbols came and others went are drawn again about those alone, and the picture is that of all of them drawn
    /// anew, but for a level or two along an edge, as a part begins between two quanta. What is no such change is drawn whole.
    #[test]
    fn ghosts_drawn_again_in_part_are_as_drawn_whole() {
        use fantasymapcraft_base::Seed;
        use fantasymapcraft_doc::object::SCALE_ONE;
        use fantasymapcraft_doc::{MapKind, RefId, SymbolChoice, Xform as Placed};
        let (packs, look) = (fantasymapcraft_tools::packs::host_packs().unwrap(), fantasymapcraft_tools::packs::host_look(MapKind::World).unwrap());
        let packs: Vec<Arc<fantasymapcraft_pack::Pack>> = packs.into();
        let mut word = 0x2545_f491_4f6c_dd1du64;
        let mut next = |below: u64| {
            word ^= word << 13;
            word ^= word >> 7;
            word ^= word << 17;
            word % below
        };
        let ghost = |all: &[(SymbolChoice, Placed)], opacity: f64| {
            let cancel = CancelToken::new();
            let mut work = fantasymapcraft_derive::Work::new(fantasymapcraft_derive::Budget::default(), &cancel, &NoProgress);
            let (list, _) = fantasymapcraft_derive::instances_list(&packs, &look, None, all, 0.2, &mut work).unwrap().unwrap();
            vec![Ghost { list, opacity: Opacity::new(opacity).unwrap() }]
        };
        let mut some = |n: usize, about: [f64; 2], wide: f64| -> Vec<(SymbolChoice, Placed)> {
            let mut far = || (next(2000) as f64 / 1000.0 - 1.0) * wide;
            let at: Vec<[f64; 2]> = (0..n).map(|_| [about[0] + far(), about[1] + far()]).collect();
            let one = |[x, y]: [f64; 2]| {
                let slot = ["tree.conifer", "tree.broadleaf", "terrain.mountain"][next(3) as usize];
                let choice = SymbolChoice::Slot { slot: RefId::new(slot).unwrap(), variant_seed: Seed(next(9)) };
                let p = gp(x, y);
                (choice, Placed { x: p.x, y: p.y, rotation: 0, scale: SCALE_ONE, flip: next(2) == 0 })
            };
            at.into_iter().map(one).collect()
        };
        let in_order = |mut all: Vec<(SymbolChoice, Placed)>| {
            all.sort_by_key(|(_, x)| (x.y, x.x));
            all
        };
        let (area, px) = (GridRect::new(gp(-400.0, -300.0), gp(400.0, 300.0)), [801u32, 599u32]);
        let mut all = in_order(some(200, [-100.0, 0.0], 250.0));
        let mut shown = ghost(&all, 0.6);
        let mut picture = compose(&shown, area, px).unwrap().rgba().to_vec();
        for step in 0..12 {
            // The end of a stroke laid again and gone on with; now and then nothing.
            let about = [-200.0 + 40.0 * f64::from(step), 60.0];
            all.retain(|(_, x)| (x.x as f64 / 1024.0 - about[0]).abs() > 12.0);
            all.extend(some(if step % 5 == 4 { 0 } else { 9 }, about, 30.0));
            all = in_order(all);
            let now = ghost(&all, 0.6);
            let parts = changed(&shown, &now, area, px).expect("only some of its symbols");
            let pixels = |parts: &[[u32; 4]]| parts.iter().map(|[a, b, c, d]| u64::from(c - a) * u64::from(d - b)).sum::<u64>();
            assert!(pixels(&parts) < u64::from(px[0]) * u64::from(px[1]) / 2, "step {step}: {parts:?}");
            for part in parts {
                let [x0, y0, x1, y1] = part;
                let drawn = compose(&now, part_of(area, px, part), [x1 - x0, y1 - y0]).unwrap();
                for (row, from) in drawn.rgba().chunks((x1 - x0) as usize * 4).zip(y0 as usize..) {
                    let at = (from * px[0] as usize + x0 as usize) * 4;
                    picture[at..at + row.len()].copy_from_slice(row);
                }
            }
            let whole = compose(&now, area, px).unwrap();
            let far = whole.rgba().iter().zip(&picture).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(far <= 4, "step {step}: {far} levels off");
            shown = now;
        }
        assert_eq!(changed(&shown, &shown.clone(), area, px), Some(Vec::new()));
        assert_eq!(changed(&shown, &ghost(&all, 0.5), area, px), None, "another opacity");
        let mut turned = all.clone();
        turned.reverse();
        assert_eq!(changed(&shown, &ghost(&turned, 0.6), area, px), None, "another order");
    }
}
