//! The transform box (R5 V5b2, N-S-08, E3.1; mockups 12 and 14; #659 for names): handles to turn
//! and resize whatever is selected on the map: placed symbols and names (labels), of which most below tells, and land, lines and areas,
//! whose drawn outlines are carried with the box as `tools::transform` carries their points, by pointer and by
//! keyboard, each change one registered `object.transform` call, so one undo step (rule 14).
//!
//! - **The box.** With Select in hand and only placed symbols and names selected, a box is drawn
//!   round them: for one symbol its own drawn box, turned with it, about its anchor; for one point
//!   name the box round its letters, with room for its halo and a little more so no line crosses them, turned with it, about its anchor; for one
//!   curve name the upright box round its letters, about `tools::transform::curve_pivot` of its
//!   points, which the curve turns and grows about (sent as `about`, so the curve grows with its
//!   letters); for several the box round all of them, upright, about its centre (positions are
//!   carried round the centre too, by `object.transform`'s `about`, so the group turns and grows
//!   as one). A name's letters are the smallest region it draws in the hit index: its halo is a
//!   filled path round them; a name the index has no letters for counts by its anchor points.
//!   Four corner handles resize, keeping proportions (a placed symbol has one scale, so there are no side handles), and
//!   a round handle on a stem above the box's top turns. Handles are [`overlay::HANDLE_PX`] wide
//!   and hit within [`overlay::HIT_PX`] at any zoom, nearest first, as point handles are
//!   ([`overlay::hit`]); round a small thing the box stands off, so that its handles leave the thing free to be
//!   pressed and dragged ([`clear_of`]). The box comes from the hit index's drawn boxes (what selecting outlines),
//!   so it waits for the index as selecting does; a press made while it builds is held instead
//!   (#533, below).
//! - **Pointer.** A drag from a handle previews the turned or resized outlines and box with a
//!   readout beside the pointer (degrees, or the size factor), and sends one command on release.
//!   The outlines are drawn where `tools::transform::TurnScale` (the command's own rounding: whole
//!   rotation steps, the centre on the grid, fixed-point scales) leaves each symbol, so the
//!   preview is what is stored. A name's preview is what the command's label branch stores
//!   (`name_after`: the same rounded turn, `curve_pivot`, the size times the factor): a point
//!   name's letters are drawn turned about its anchor and grown about where they are set (its
//!   anchor raised by its offset, which one name's handles grow about too), as many times as
//!   `derive` draws them larger ([`drawn_scale`]: its size held to `text`'s range, its style
//!   found as `derive` finds it); letters that would not grow as one shape (a style spacing them a
//!   fixed distance apart) are not drawn: the name's box is. A curve name's turned or grown curve
//!   is drawn, with its letters when only grown (a turned curve lays its letters out again, maybe
//!   the other way to read upright, so they are not drawn moved: its box is). Past
//!   [`MAX_LETTER_POINTS`] points of letters and curves in all, each name's own box is drawn
//!   moving, no curve is drawn and curve names are not worked out (the command checks them on
//!   release). A preview is worked out once for a change and kept while it lasts;
//!   Shift turns in [`TURN_STEP`] steps; Escape cancels. A grab drops keys held, or held for
//!   the index, said once, their repeats ignored until let go (#616); the drag goes on. Turns
//!   are whole degrees, factors hundredths, kept to what every selected symbol's scale (1/64 to
//!   64) and name's size (1/16 to 16) allows.
//!   A drag from the body still moves the selection ([`super::select`]).
//! - **Keyboard** (rule 21), with the map focused or a row of the tree of Layers holding the
//!   keyboard (#655): R turns [`TURN_STEP`] clockwise, Shift R anticlockwise, + makes the
//!   selection [`SIZE_STEP`] times bigger and − smaller (rebindable, `keys`'s `canvas.turn_…`
//!   and `canvas.size_…`), read on the canvas's one path either way. Held keys add up in the
//!   same preview and are sent once, when they are let go, as Alt arrows nudge. Escape, the
//!   keyboard focus moving away, another tool or a selection that changes drops them, said;
//!   keys still down are then ignored until they are let go. Each change is said politely. A
//!   press starting a change with no part of the selection in view is refused and said once
//!   (#613, as #332 refuses painting). A press while the hit index is still being built (#533)
//!   is held — the status line says "Getting the selection ready…" — and applied when the box
//!   is drawn; a changed selection or view, or Escape, drops it.
//! - **When there is no box**, the reason is shown (rule 15): nothing selected can be turned or resized, or there are more than
//!   [`MAX_SYMBOLS`]. What of a mixed selection is locked, hidden or of a kind that cannot be is left out of the box, and said. The handles are AccessKit graphics objects, which promise no
//!   action; a name's are a symbol's.
//!
//! Properties' size (#651, [`crate::app::draft`]) is previewed here too ([`Transforming::sized`]) and sent by
//! Properties: several symbols or names then grow each about its own anchor, the box staying.
//!
//! Angles are computed with + − × ÷ and square roots only ([`turns_of`], `base::canon`'s sine and
//! cosine), as the canonical arithmetic rule asks of every crate.

use std::sync::Arc;

use egui::{CursorIcon, Pos2, Rect, Sense, Ui, UiBuilder};
use fantasymapcraft_base::canon::{canon_sin_cos, to_grid};
use fantasymapcraft_base::{Explain, Limits, Message, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_derive::ViewId;
use fantasymapcraft_derive::text::{MAX_HALO, MAX_SIZE_MU, MAX_TRACKING, MIN_SIZE_MU, MIN_TRACKING};
use fantasymapcraft_doc::label::{MAX_SIZE_SCALE, MIN_SIZE_SCALE};
use fantasymapcraft_doc::object::{ROTATION_STEPS, SCALE_ONE};
use fantasymapcraft_doc::{Decoration, Label, LabelAnchor, Map, PaintedKind, Payload, Xform};
use fantasymapcraft_geom::{GridPoint, MultiPolygon};
use fantasymapcraft_pack::{ItemId, Look, Pack, TextStyle, Theme};
use fantasymapcraft_tools::interact::overlay::{Geom, Handle, HandleId, HandleKind, HandleState, Outline, Overlay, Shape, Style, Tag};
use fantasymapcraft_tools::transform::{MAX_FACTOR, MIN_FACTOR, TurnScale, curve_pivot, goes_with, line_carried};

use super::overlay::{self, OnScreen};
use super::select::{Boxes, Select};
use crate::app::draft::Resize;
use crate::i18n::{message, tr, trf};

/// How far the turning handle stands above the box, in screen points.
pub const STEM_PT: f64 = 24.0;
/// How much of a thing between two handles stays free of them, in points, so it can be pressed and dragged: what a finger or a pointer hits.
const FREE_PT: f64 = overlay::HIT_PX as f64;

/// How far the box stands off a thing `side` points long on screen, on either side: none where the handles at its corners leave
/// [`FREE_PT`] of it free, and half a handle's reach, all clear of it, where it is small.
pub(super) fn clear_of(side: f64) -> f64 {
    let reach = f64::from(overlay::HIT_PX);
    ((FREE_PT + reach - side) / 2.0).clamp(0.0, reach / 2.0)
}

/// The room left between a name's letters with their outline and the box that marks it, in points, so no line crosses them.
const NAME_ROOM_PT: f64 = 4.0;
/// A keyboard turn, and the step Shift snaps a dragged turn to, in degrees.
pub const TURN_STEP: f64 = 15.0;
/// A keyboard resize: + multiplies by it, − divides.
pub const SIZE_STEP: f64 = 1.25;
/// The most objects one box takes (`object.transform`'s cap).
pub const MAX_SYMBOLS: usize = fantasymapcraft_tools::transform::MAX_CARRIED;
/// The most points of names' letters and curves a preview works out and draws moving; past it each
/// name's box moves instead, and no curve is drawn.
pub const MAX_LETTER_POINTS: usize = 20_000;
/// The turning handle's index among the box's handles (the corners are 0 to 3, clockwise from
/// the top left).
const TURN: u32 = 4;

/// The angle of `(x, y)` in turns, clockwise from `+x` with `y` down, in `(-1/2, 1/2]`; `0` for
/// the zero vector. Built from + − × ÷ and `sqrt` alone (no platform `atan2`): two half-angle
/// steps bring the tangent below `tan(π/16)`, where six terms of its series are within `1e-10`.
pub fn turns_of(x: f64, y: f64) -> f64 {
    if x == 0.0 && y == 0.0 {
        return 0.0;
    }
    let (ax, ay) = (x.abs(), y.abs());
    let (t, steep) = if ay > ax { (ax / ay, true) } else { (ay / ax, false) };
    let mut u = t;
    for _ in 0..2 {
        u /= 1.0 + (1.0 + u * u).sqrt();
    }
    let u2 = u * u;
    let series = u * (1.0 - u2 * (1.0 / 3.0 - u2 * (1.0 / 5.0 - u2 * (1.0 / 7.0 - u2 * (1.0 / 9.0 - u2 / 11.0)))));
    // In turns: the octant's angle, 4·atan(u) radians, over 2π.
    let mut a = 4.0 * series / std::f64::consts::TAU;
    if steep {
        a = 0.25 - a;
    }
    if x < 0.0 {
        a = 0.5 - a;
    }
    if y < 0.0 { -a } else { a }
}

/// `p` turned by `turn` (turns, clockwise with `y` down) and scaled by `factor` about `pivot`.
pub(super) fn carry(p: [f64; 2], pivot: [f64; 2], turn: f64, factor: f64) -> [f64; 2] {
    let (sin, cos) = canon_sin_cos(turn);
    let (dx, dy) = (p[0] - pivot[0], p[1] - pivot[1]);
    [pivot[0] + (cos * dx - sin * dy) * factor, pivot[1] + (sin * dx + cos * dy) * factor]
}

pub(super) fn mu(p: GridPoint) -> [f64; 2] {
    let (x, y) = p.to_mu();
    [x.0, y.0]
}

pub(super) fn grid(p: [f64; 2]) -> Option<GridPoint> {
    GridPoint::from_mu(fantasymapcraft_base::units::Mu(p[0]), fantasymapcraft_base::units::Mu(p[1])).ok()
}

/// What the box holds of one selected object, or what a change leaves of it: a placed symbol's
/// transform, or a name.
#[derive(Clone, Debug, PartialEq)]
enum Member {
    Symbol(Xform),
    Name(Label),
    /// Land, a line, an area and whatever else is carried by its points: how far its size may go.
    Other([f64; 2]),
}

/// What a change leaves of one selected object: what the command stores, a refusal, or (a curve
/// name's, past [`MAX_LETTER_POINTS`]) not worked out for the preview, which the command checks on
/// release.
#[derive(Clone, Debug, PartialEq)]
enum After {
    Kept(Member),
    Refused,
    Unworked,
}

impl After {
    fn of(m: Option<Member>) -> After {
        m.map_or(After::Refused, After::Kept)
    }
}

/// What the preview of one change draws and stores, worked out once for the change and kept
/// while it, the box and Properties' size stay.
#[derive(Debug, Default)]
struct Previewed {
    symbols: Vec<(ObjectId, Xform)>,
    names: Vec<(ObjectId, Label)>,
    others: Vec<ObjectId>,
    /// The outlines, letters, boxes and curves drawn moved: at most [`MAX_LETTER_POINTS`] of
    /// names' points.
    shapes: Vec<Shape>,
    /// Whether the command would refuse an object worked out.
    refused: bool,
}

/// What a kept preview was worked out for: the box, the change, Properties' size and whether lines grow wider.
type PreviewKey = (Arc<Frame>, Change, Option<Resize>, bool);

/// A name's size, 1 being its style's.
fn size_of(label: &Label) -> f64 {
    label.overrides.size_scale.unwrap_or(1.0)
}

/// `at` turned by `sin_cos` and scaled by `factor` about `pivot`, rounded to the grid as
/// `object.transform` rounds a name's points; `None` past the grid.
fn carried(at: GridPoint, pivot: GridPoint, (sin, cos): (f64, f64), factor: f64) -> Option<GridPoint> {
    let (dx, dy) = (at.x as f64 - pivot.x as f64, at.y as f64 - pivot.y as f64);
    let (x, y) = ((cos * dx - sin * dy) * factor, (sin * dx + cos * dy) * factor);
    Some(GridPoint::new(pivot.x.checked_add(to_grid(x)?)?, pivot.y.checked_add(to_grid(y)?)?))
}

/// `label` after `ts` (made with the size factor `factor`), as `object.transform`'s label branch
/// stores it: a point name's anchor carried round `ts`'s point, when it has one, and its turn
/// added; a curve name's points carried round `ts`'s point (scaled with it), else turned about
/// [`curve_pivot`] of them; the size times the factor. `None` for a name the command would refuse.
fn name_after(label: &Label, ts: &TurnScale, factor: Option<f64>, limits: &Limits) -> Option<Label> {
    let mut out = label.clone();
    let sin_cos = canon_sin_cos(f64::from(ts.steps()) / f64::from(ROTATION_STEPS));
    let by = factor.unwrap_or(1.0);
    match &mut out.anchor {
        LabelAnchor::Point(at) => {
            if let Some(pivot) = ts.pivot() {
                *at = carried(*at, pivot, sin_cos, by)?;
            }
            out.overrides.rotation = out.overrides.rotation.wrapping_add(ts.steps());
        }
        LabelAnchor::Curve(points) => {
            if (ts.pivot().is_some() || ts.steps() != 0)
                && let Some(pivot) = ts.pivot().or_else(|| curve_pivot(points))
            {
                let k = if ts.pivot().is_some() { by } else { 1.0 };
                for at in points.iter_mut() {
                    *at = carried(*at, pivot, sin_cos, k)?;
                }
            }
        }
    }
    if let Some(f) = factor {
        out.overrides.size_scale = Some(size_of(label) * f);
    }
    out.validate().and_then(|()| out.check_limits(limits)).ok()?;
    Some(out)
}

/// How a name's letters move under a change, as one shape: turned upright about `from` (by its
/// sine and cosine `undo`), grown `k` times about `set` (relative to `from`, upright), then put
/// at `to` and turned by `redo`.
#[derive(Clone, Copy, Debug)]
struct Moved {
    from: [f64; 2],
    to: [f64; 2],
    undo: (f64, f64),
    redo: (f64, f64),
    set: [f64; 2],
    k: f64,
}

impl Moved {
    /// Turned from `turns.0` to `turns.1` (in turns).
    fn new(from: [f64; 2], to: [f64; 2], turns: (f64, f64), set: [f64; 2], k: f64) -> Moved {
        Moved { from, to, undo: canon_sin_cos(-turns.0), redo: canon_sin_cos(turns.1), set, k }
    }

    fn at(&self, v: [f64; 2]) -> [f64; 2] {
        let (s, c) = self.undo;
        let (dx, dy) = (v[0] - self.from[0], v[1] - self.from[1]);
        let (ux, uy) = (c * dx - s * dy, s * dx + c * dy);
        let (wx, wy) = ((ux - self.set[0]) * self.k + self.set[0], (uy - self.set[1]) * self.k + self.set[1]);
        let (s, c) = self.redo;
        [self.to[0] + c * wx - s * wy, self.to[1] + s * wx + c * wy]
    }
}

/// `label`'s text style, found as `derive`'s labels find it (the look's theme, else those of `packs`, the map's, of the look's
/// mode). `None` for a style no one has (it draws nothing).
fn style_of<'p>(look: &Look, packs: &'p [Arc<Pack>], label: &Label) -> Option<&'p TextStyle> {
    let id = ItemId::new(label.style.as_str()).ok()?;
    let lookup = |theme: &'p Theme| Theme::resolve_id(&[theme], &id).and_then(|r| theme.texts.get(r));
    let own = packs.iter().find_map(|p| p.look(&look.id).filter(|l| *l == look).and_then(|l| l.theme.as_ref()).and_then(|t| p.theme(t)));
    own.and_then(lookup).or_else(|| packs.iter().find_map(|p| p.themes().filter(|t| t.modes.contains(&look.mode)).find_map(lookup)))
}

/// A name's style's size and letter spacing (map units) times its layer's name scale `scale`: what `derive`'s labels lay it out from.
fn style_text(look: &Look, packs: &[Arc<Pack>], label: &Label, scale: f64) -> Option<(f64, f64)> {
    style_of(look, packs, label).map(|s| (s.size * scale, s.spacing * scale))
}

/// A name's outline, to be worked out for another size of the name as `derive`'s labels do.
#[derive(Clone, Copy, Debug)]
struct Outlined {
    /// The letters' size as drawn before it is held to `text`'s range (map units).
    size: f64,
    /// Its own width, or the map's for its style, in ems, which follows the letters' size.
    ems: Option<f64>,
    /// Its style's width (map units), meant for letters `own` large: smaller ones have it in proportion.
    width: f64,
    own: f64,
    /// How far it reaches past the letters as they are drawn now (map units).
    reach: f64,
}

impl Outlined {
    /// How far it reaches with the letters' size multiplied by `by`.
    fn at(&self, by: f64) -> f64 {
        let wide = |size: f64| {
            let size = size.clamp(MIN_SIZE_MU, MAX_SIZE_MU);
            self.ems.unwrap_or_else(|| fantasymapcraft_derive::build::halo_ems(self.width, self.own, 1.0, size)).min(MAX_HALO) * size
        };
        let now = wide(self.size);
        if now > 0.0 { self.reach * wide(self.size * by) / now } else { self.reach }
    }
}

/// How many times larger `label`'s letters are drawn when its size is multiplied by `by`, as
/// `derive`'s labels lay them out from `text` ([`style_text`]): the size held to `text`'s range,
/// the letter spacing (its own in ems, else the style's in map units over the size) held to its
/// range. `None` when they do not grow as one shape: the spacing in ems changes, so the letters
/// move apart or together; or the style is unknown.
fn drawn_scale(label: &Label, by: f64, text: Option<(f64, f64)>) -> Option<f64> {
    let (size, spacing) = text?;
    let drawn = |scale: f64| {
        let size = (size * scale).clamp(MIN_SIZE_MU, MAX_SIZE_MU);
        (size, label.overrides.letter_spacing.unwrap_or(spacing / size).clamp(MIN_TRACKING, MAX_TRACKING))
    };
    let ((s0, t0), (s1, t1)) = (drawn(size_of(label)), drawn(size_of(label) * by));
    (s0 > 0.0 && (t1 - t0).abs() <= 1e-9).then_some(s1 / s0)
}

/// How `before`'s drawing moves under `ts` to `after` (a point name's, or a curve name's when
/// worked out), its size multiplied by `by` and its letters drawn `drawn` times larger
/// ([`drawn_scale`]): its letters and its box. A point name's letters move as one shape (turned
/// about its anchor, grown `drawn` times about where they are set: the anchor raised by its
/// offset), and so does a curve name's when it only grows with its curve about `ts`'s point, has
/// no offset and its letters grow as its curve; a turned curve lays its letters out again, maybe
/// the other way to read upright, so they have no move (`None`), only its box, turned and grown
/// about the point the curve turns about. Letters that do not grow as one shape (`drawn` `None`)
/// have no move either: their box grows `by` times.
fn moved(before: &Label, after: Option<&Label>, by: f64, drawn: Option<f64>, ts: Option<&TurnScale>) -> (Option<Moved>, Moved) {
    let turns = |l: &Label| f64::from(l.overrides.rotation) / f64::from(ROTATION_STEPS);
    if let (LabelAnchor::Point(p), Some(after)) = (&before.anchor, after)
        && let LabelAnchor::Point(q) = &after.anchor
    {
        let m = |k: f64| Moved::new(mu(*p), mu(*q), (turns(before), turns(after)), [0.0, -before.overrides.offset_mu], k);
        return (drawn.map(m), m(drawn.unwrap_or(by)));
    }
    let pivot = ts.and_then(TurnScale::pivot).or_else(|| curve_pivot(before.anchor.points())).map_or([0.0; 2], mu);
    let steps = ts.map_or(0, TurnScale::steps);
    let m = Moved::new(pivot, pivot, (0.0, f64::from(steps) / f64::from(ROTATION_STEPS)), [0.0; 2], by);
    let grown =
        steps == 0 && ts.is_some_and(|t| t.pivot().is_some()) && before.overrides.offset_mu == 0.0 && drawn.is_some_and(|d| (d - by).abs() <= 1e-9 * by.abs());
    (grown.then_some(m), m)
}

/// The box round `ink`'s points as they read when turned back `turn` about `about`, its corners
/// (map units) turned with them, clockwise from the top left.
fn letter_box(ink: &MultiPolygon, about: [f64; 2], turn: f64) -> Option<[[f64; 2]; 4]> {
    let (back, on) = (canon_sin_cos(-turn), canon_sin_cos(turn));
    let rot = |p: [f64; 2], (s, c): (f64, f64)| {
        let (dx, dy) = (p[0] - about[0], p[1] - about[1]);
        [about[0] + c * dx - s * dy, about[1] + s * dx + c * dy]
    };
    let (lo, hi) = bounds(ink.rings().flat_map(|r| r.points().iter()).map(|p| rot(mu(*p), back)));
    (lo[0] <= hi[0] && lo[1] <= hi[1]).then(|| [[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]]].map(|c| rot(c, on)))
}

/// Each object's letters among `regions`: the smallest region it draws, by its bounds (a name's
/// halo is a filled path round its letters, so larger; ties go to the later, its glyphs).
fn letters_by_object(regions: &[(ObjectId, Arc<MultiPolygon>)]) -> std::collections::BTreeMap<ObjectId, Arc<MultiPolygon>> {
    let area = |r: &MultiPolygon| {
        r.bounds().map_or(f64::INFINITY, |b| {
            let (lo, hi) = (b.min(), b.max());
            (hi.x - lo.x) as f64 * (hi.y - lo.y) as f64
        })
    };
    let mut out: std::collections::BTreeMap<ObjectId, Arc<MultiPolygon>> = std::collections::BTreeMap::new();
    for (id, region) in regions {
        if out.get(id).is_none_or(|best| area(region) <= area(best)) {
            out.insert(*id, Arc::clone(region));
        }
    }
    out
}

/// What a name turns about by itself (map units), its anchor or its curve's pivot, and its own turn in turns.
fn upright(l: &Label) -> ([f64; 2], f64) {
    match &l.anchor {
        LabelAnchor::Point(p) => (mu(*p), f64::from(l.overrides.rotation) / f64::from(ROTATION_STEPS)),
        LabelAnchor::Curve(points) => (curve_pivot(points).map_or([0.0; 2], mu), 0.0),
    }
}

/// How far a name's outline reaches past the box `letters` round its letters (map units): the farthest of those of its `regions` that
/// lie all round the letters, as its halo does and a line it points with does not.
fn outline_reach(regions: &[(ObjectId, Arc<MultiPolygon>)], id: ObjectId, letters: &[[f64; 2]; 4], (about, turn): ([f64; 2], f64)) -> f64 {
    let [a, b, _, d] = *letters;
    let side = |p: [f64; 2]| {
        let (x, y) = (p[0] - a[0], p[1] - a[1]);
        let long = (x * x + y * y).sqrt();
        (if long > 0.0 { [x / long, y / long] } else { [0.0; 2] }, long)
    };
    let past = |c: [[f64; 2]; 4]| {
        [side(b), side(d)]
            .into_iter()
            .flat_map(|(unit, long)| {
                let (lo, hi) = c.iter().map(|p| (p[0] - a[0]) * unit[0] + (p[1] - a[1]) * unit[1]).fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(v), h.max(v)));
                [-lo, hi - long]
            })
            .fold((f64::MAX, 0.0), |(least, most), by| (f64::min(least, by), f64::max(most, by)))
    };
    // A point's worth of a grid step is no part of the way.
    let round = regions.iter().filter(|(of, _)| *of == id).filter_map(|(_, r)| letter_box(r, about, turn)).map(past);
    round.filter(|(least, _)| *least > -1.0 / QUANTA_PER_MU as f64).map(|(_, most)| most).fold(0.0, f64::max)
}

/// The box `corners` (clockwise from the top left) with `room` more on every side.
fn roomier(corners: [[f64; 2]; 4], room: f64) -> [[f64; 2]; 4] {
    let [a, b, _, d] = corners;
    let unit = |p: [f64; 2], q: [f64; 2]| {
        let (x, y) = (q[0] - p[0], q[1] - p[1]);
        let long = (x * x + y * y).sqrt();
        if long > 0.0 { [x / long * room, y / long * room] } else { [0.0; 2] }
    };
    let (along, down) = (unit(a, b), unit(a, d));
    let [a, b, c, d] = corners;
    [
        [a[0] - along[0] - down[0], a[1] - along[1] - down[1]],
        [b[0] + along[0] - down[0], b[1] + along[1] - down[1]],
        [c[0] + along[0] + down[0], c[1] + along[1] + down[1]],
        [d[0] - along[0] + down[0], d[1] - along[1] + down[1]],
    ]
}

/// `found`, what marks objects of `map`, with a name marked by the box round its letters and their outline, turned as they are, in
/// place of a line along every letter: those stay to be read, and to be seen changing. The box round a title, a key, a scale bar or
/// a frame is drawn a little outside it. `scale` is the screen's points per map unit.
pub(super) fn names_boxed(map: &Map, found: Vec<(ObjectId, Outline)>, scale: f64) -> Vec<(ObjectId, Outline)> {
    let label = |id: ObjectId| if let Some(Payload::Label(l)) = map.object(id).map(|o| o.payload()) { Some(l) } else { None };
    let boxed = |id: ObjectId| matches!(map.object(id).map(|o| o.payload()), Some(Payload::Decoration(_)));
    let mut regions = Vec::new();
    let mut styles = std::collections::BTreeMap::new();
    let mut out = Vec::with_capacity(found.len());
    for (id, o) in found {
        match o.geom {
            Geom::Region(region) if label(id).is_some() => {
                styles.insert(id, o.style);
                regions.push((id, region));
            }
            // A title, a key or a scale bar is read inside its box, too.
            Geom::Box(corners) if boxed(id) => {
                let [a, b, c, d] = roomier(corners.map(mu), NAME_ROOM_PT / scale).map(grid);
                let corners = [a, b, c, d].into_iter().collect::<Option<Vec<_>>>().and_then(|c| <[GridPoint; 4]>::try_from(c).ok()).unwrap_or(corners);
                out.push((id, Outline { geom: Geom::Box(corners), style: o.style }));
            }
            _ => out.push((id, o)),
        }
    }
    for (id, ink) in letters_by_object(&regions) {
        let (Some(label), Some(style)) = (label(id), styles.get(&id)) else { continue };
        let (about, turn) = upright(label);
        let corners = letter_box(&ink, about, turn).and_then(|c| {
            let room = outline_reach(&regions, id, &c, (about, turn)) + NAME_ROOM_PT / scale;
            let [a, b, c, d] = roomier(c, room).map(grid);
            Some([a?, b?, c?, d?])
        });
        out.extend(corners.map(|c| (id, Outline { geom: Geom::Box(c), style: *style })));
    }
    out
}

/// A change the box makes: a turn in degrees (clockwise) and a size factor (1 for none).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Change {
    pub degrees: f64,
    pub factor: f64,
}

impl Default for Change {
    fn default() -> Change {
        Change { degrees: 0.0, factor: 1.0 }
    }
}

impl Change {
    /// Whether it changes nothing.
    pub fn is_none(&self) -> bool {
        self.degrees == 0.0 && self.factor == 1.0
    }

    /// `object.transform`'s canonical form of it (about `about` when given): what the command
    /// stores and the preview draws. `None` for a change it would refuse.
    fn turn_scale(&self, about: Option<[f64; 2]>) -> Option<TurnScale> {
        TurnScale::new((self.degrees != 0.0).then_some(self.degrees), (self.factor != 1.0).then_some(self.factor), about).ok()
    }

    /// Its words: "30° clockwise", "150 %", both joined.
    fn words(&self) -> String {
        let mut parts = Vec::new();
        if self.degrees != 0.0 {
            let deg = format!("{:.0}", self.degrees.abs());
            parts.push(if self.degrees > 0.0 { trf("{deg}° clockwise", &[("deg", &deg)]) } else { trf("{deg}° anticlockwise", &[("deg", &deg)]) });
        }
        if self.factor != 1.0 {
            parts.push(format!("{:.0} %", self.factor * 100.0));
        }
        parts.join(", ")
    }
}

/// `degrees` wrapped to one turn either way, which `object.transform` takes.
fn wrap_degrees(degrees: f64) -> f64 {
    if degrees.abs() >= 360.0 { degrees % 360.0 } else { degrees }
}

/// Adds `turns` turn steps and `sizes` size steps to `change`, its factor kept to [`least`]..[`most`].
fn add_steps(change: &mut Change, turns: i32, sizes: i32, least: f64, most: f64) {
    change.degrees = wrap_degrees(change.degrees + f64::from(turns) * TURN_STEP);
    let mut factor = change.factor;
    for _ in 0..sizes.unsigned_abs() {
        factor = if sizes > 0 { factor * SIZE_STEP } else { factor / SIZE_STEP };
    }
    change.factor = factor.clamp(least, most);
}

/// What the box sends: the symbols and names, the change, and the centre they turn about when
/// several (or the point one curve name turns and grows about).
#[derive(Clone, Debug, PartialEq)]
pub struct Commit {
    pub ids: Vec<ObjectId>,
    pub change: Change,
    /// The box's centre, in map units, for several objects; a curve name's pivot for one
    /// (`object.transform`'s `about`).
    pub about: Option<[f64; 2]>,
    /// The selection's name, for what is said: the symbol's or name's, or "3 symbols".
    pub name: String,
    /// Whether how wide its lines are grows too.
    pub line_widths: bool,
    /// What of the selection stays as it is, and why.
    pub stays: Option<String>,
}

impl Commit {
    /// `object.transform`'s parameters.
    pub fn params(&self) -> serde_json::Value {
        let mut p = serde_json::json!({ "ids": self.ids.iter().map(|id| id.raw()).collect::<Vec<_>>() });
        if self.change.degrees != 0.0 {
            p["rotate_by"] = self.change.degrees.into();
        }
        if self.change.factor != 1.0 {
            p["scale_by"] = self.change.factor.into();
        }
        if let Some(about) = self.about {
            p["about"] = serde_json::json!(about);
        }
        if self.line_widths && self.change.factor != 1.0 {
            p["line_widths"] = true.into();
        }
        p
    }

    /// What is said once it is done.
    pub fn said(&self) -> String {
        let words = self.change.words();
        let said = match (self.change.degrees != 0.0, self.change.factor != 1.0) {
            (true, false) => trf("Turned {name} {change}.", &[("name", &self.name), ("change", &words)]),
            (false, true) => trf("Resized {name} {change}.", &[("name", &self.name), ("change", &words)]),
            _ => trf("Turned and resized {name}: {change}.", &[("name", &self.name), ("change", &words)]),
        };
        let said = if self.about.is_some() && self.ids.len() > 1 { format!("{said} {}", tr("They moved round their centre as one.")) } else { said };
        match &self.stays {
            Some(stays) => format!("{said} {stays}"),
            None => said,
        }
    }
}

/// What a handle does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grab {
    /// A corner, 0 to 3 clockwise from the top left: resizes.
    Corner(u32),
    /// The handle on the stem: turns.
    Turn,
}

impl Grab {
    fn of(index: u32) -> Grab {
        if index == TURN { Grab::Turn } else { Grab::Corner(index) }
    }

    fn index(self) -> u32 {
        match self {
            Grab::Corner(i) => i,
            Grab::Turn => TURN,
        }
    }

    /// Its accessible name.
    fn name(self) -> &'static str {
        match self {
            Grab::Corner(0) => tr("Resize from the top left corner"),
            Grab::Corner(1) => tr("Resize from the top right corner"),
            Grab::Corner(2) => tr("Resize from the bottom right corner"),
            Grab::Corner(_) => tr("Resize from the bottom left corner"),
            Grab::Turn => tr("Turn"),
        }
    }
}

/// One handle drawn last frame (tests and the accessibility tree).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HandleInfo {
    pub grab: Grab,
    /// Drawn and hit rectangles, in screen points.
    pub drawn: Rect,
    pub hit: Rect,
}

/// The box round the selected symbols and names, as computed for a selection and view.
#[derive(Clone, Debug)]
struct Frame {
    ids: Vec<ObjectId>,
    /// What it turns and resizes about (map units): the one symbol's or point name's anchor, the
    /// one curve name's pivot, else the box's centre.
    pivot: [f64; 2],
    several: bool,
    /// One curve name: its pivot is sent as `about`, so its curve grows with its letters.
    curve: bool,
    /// The box's own turn (the one symbol's or point name's), in turns.
    theta: f64,
    /// The box in its own upright frame, relative to the pivot (map units).
    lo: [f64; 2],
    hi: [f64; 2],
    /// The names' outlines; `None` without names.
    outlined: Option<Vec<Outlined>>,
    /// Every selected symbol's transform or name, as `ids`.
    members: Vec<Member>,
    /// The selected symbols' drawn corners (map units) with their index in `ids`, for the preview.
    outlines: Vec<(usize, [[f64; 2]; 4])>,
    /// The selected names' letters and the box round them (map units, turned with them) with
    /// their index in `ids`, for the preview.
    letters: Vec<(usize, Arc<MultiPolygon>, [[f64; 2]; 4])>,
    /// What is drawn of the others, thinned to [`MAX_LETTER_POINTS`] in all: rings, or lines where not closed.
    shapes: Vec<(Vec<GridPoint>, bool)>,
    /// Whether there is one that is no symbol and no name, a line among them, and what is left out of the box and why.
    others: bool,
    has_lines: bool,
    stays: Option<String>,
    /// The map, for how its rivers and roads `lines` lie after a change: their widths do not follow the box.
    map: Option<Map>,
    lines: Vec<ObjectId>,
    /// Each member's style size and letter spacing, as `ids` ([`style_text`]; `None` for a symbol).
    texts: Vec<Option<(f64, f64)>>,
    /// More than [`MAX_LETTER_POINTS`] points of names' letters and curves: each name's box moves,
    /// no curve is drawn, and curve names are not worked out ([`After::Unworked`]).
    boxes_only: bool,
    /// The map's limits, which a name's points are checked against.
    limits: Limits,
    /// The size factors every selected symbol's scale and name's size allows.
    least: f64,
    most: f64,
    /// Whether every member is a placed symbol (what is said keeps its words for symbols).
    symbols_only: bool,
    name: String,
}

impl Frame {
    /// The box's corners and turning handle (map units) after `change`, on `on`: the corners
    /// clockwise from the top left, standing off a small thing ([`clear_of`]), then the handle [`STEM_PT`] above the
    /// top's middle.
    fn handles(&self, on: &OnScreen, change: Change) -> [[f64; 2]; 5] {
        let (set, k) = self.grows_about(change.factor);
        let grow = |v: [f64; 2]| [set[0] + (v[0] - set[0]) * k, set[1] + (v[1] - set[1]) * k];
        let (mut lo, mut hi) = (grow(self.lo), grow(self.hi));
        // Clear of the names' letters and their outlines, as wide as the change makes them.
        if let Some(outlined) = &self.outlined {
            let room = outlined.iter().map(|o| o.at(change.factor)).fold(0.0, f64::max) + NAME_ROOM_PT / on.scale;
            (lo, hi) = (lo.map(|v| v - room), hi.map(|v| v + room));
        }
        for (lo, hi) in lo.iter_mut().zip(&mut hi) {
            let room = clear_of((*hi - *lo) * on.scale) / on.scale;
            (*lo, *hi) = (*lo - room, *hi + room);
        }
        // The turn the command stores: whole rotation steps.
        let steps = change.turn_scale(None).map_or(0, |t| t.steps());
        let turn = self.theta + f64::from(steps) / f64::from(ROTATION_STEPS);
        let at = |p: [f64; 2]| carry([self.pivot[0] + p[0], self.pivot[1] + p[1]], self.pivot, turn, 1.0);
        let stem = STEM_PT / on.scale;
        [at([lo[0], lo[1]]), at([hi[0], lo[1]]), at([hi[0], hi[1]]), at([lo[0], hi[1]]), at([(lo[0] + hi[0]) / 2.0, lo[1] - stem])]
    }

    /// Where the box grows about, in its own frame relative to the pivot, and how many times, for
    /// a size factor `f`: one point name's letters grow about its anchor raised by its offset, as
    /// many times as they are drawn larger ([`drawn_scale`]), so the box stays round them; anything
    /// else grows `f` times about the pivot.
    fn grows_about(&self, f: f64) -> ([f64; 2], f64) {
        match (self.members.as_slice(), self.texts.first()) {
            ([Member::Name(l)], Some(text)) if matches!(l.anchor, LabelAnchor::Point(_)) => {
                ([0.0, -l.overrides.offset_mu], drawn_scale(l, f, *text).unwrap_or(f))
            }
            _ => ([0.0; 2], f),
        }
    }

    /// Whether `m` is a curve name left unworked past [`MAX_LETTER_POINTS`].
    fn unworked(&self, m: &Member) -> bool {
        self.boxes_only && matches!(m, Member::Name(l) if matches!(l.anchor, LabelAnchor::Curve(_)))
    }

    /// `object.transform`'s `about` for this box: its centre when it holds several objects, the
    /// pivot of one curve name.
    fn about(&self) -> Option<[f64; 2]> {
        (self.several || self.curve || self.others).then_some(self.pivot)
    }

    /// How many times larger `size` makes a symbol or name of it.
    fn factor(&self, size: Resize) -> f64 {
        match (size, self.members.first()) {
            (Resize::To(scale), Some(Member::Symbol(x))) => f64::from(scale) / f64::from(x.scale),
            (Resize::To(scale), Some(Member::Name(l))) => f64::from(scale) / f64::from(SCALE_ONE) / size_of(l),
            (Resize::To(_), None | Some(Member::Other(_))) => 1.0,
            (Resize::By(factor), _) => factor,
        }
    }

    /// What `change` makes of each symbol and name (carried about `about`, when given), as
    /// `object.transform` will store it (`None` for one the command would refuse).
    fn results(&self, change: Change, about: Option<[f64; 2]>) -> Vec<After> {
        let ts = change.turn_scale(about);
        let factor = (change.factor != 1.0).then_some(change.factor);
        self.members
            .iter()
            .map(|m| {
                let Some(t) = ts.as_ref() else { return After::Refused };
                match m {
                    _ if self.unworked(m) => After::Unworked,
                    Member::Symbol(x) => After::of(t.apply(x).ok().map(Member::Symbol)),
                    Member::Name(l) => After::of(name_after(l, t, factor, &self.limits).map(Member::Name)),
                    // Where it would leave the map the command says.
                    Member::Other(_) => After::Kept(m.clone()),
                }
            })
            .collect()
    }

    /// What Properties' size `To` makes of each: the one symbol's scale, the one name's size.
    fn sized_to(&self, scale: u32) -> Vec<After> {
        let size = f64::from(scale) / f64::from(SCALE_ONE);
        self.members
            .iter()
            .map(|m| match m {
                _ if self.unworked(m) => After::Unworked,
                Member::Symbol(x) => After::Kept(Member::Symbol(Xform { scale, ..*x })),
                Member::Other(_) => After::Kept(m.clone()),
                Member::Name(l) => {
                    let mut l = l.clone();
                    l.overrides.size_scale = Some(size);
                    After::of(l.validate().is_ok().then_some(Member::Name(l)))
                }
            })
            .collect()
    }

    /// The change a drag of `grab` from `press` to `now` makes (map units); `snap` turns in steps.
    fn change(&self, grab: Grab, press: [f64; 2], now: [f64; 2], snap: bool) -> Change {
        let (p, q) = ([press[0] - self.pivot[0], press[1] - self.pivot[1]], [now[0] - self.pivot[0], now[1] - self.pivot[1]]);
        match grab {
            Grab::Turn => {
                let mut a = turns_of(q[0], q[1]) - turns_of(p[0], p[1]);
                if a > 0.5 {
                    a -= 1.0;
                } else if a <= -0.5 {
                    a += 1.0;
                }
                let degrees = a * 360.0;
                let degrees = if snap { (degrees / TURN_STEP).round() * TURN_STEP } else { degrees.round() };
                // 180 and -180 are one turn: said one way.
                Change { degrees: if degrees <= -180.0 { 180.0 } else { degrees + 0.0 }, factor: 1.0 }
            }
            Grab::Corner(_) => {
                let (r0, r1) = ((p[0] * p[0] + p[1] * p[1]).sqrt(), (q[0] * q[0] + q[1] * q[1]).sqrt());
                if r0 <= f64::EPSILON {
                    return Change::default();
                }
                let factor = ((r1 / r0) * 100.0).round() / 100.0;
                Change { degrees: 0.0, factor: factor.clamp(self.least, self.most) }
            }
        }
    }

    /// The names' preview: each name's letters moved as `results` leave it (made with `ts`; grown
    /// `factor` times when not worked out), or its own box when its letters do not move as one
    /// shape or past [`MAX_LETTER_POINTS`]; a curve name's curve as it will be stored, within it.
    fn names_moved(&self, shapes: &mut Vec<Shape>, results: &[After], ts: Option<&TurnScale>, factor: f64) {
        let ring = |m: &Moved, points: &mut dyn Iterator<Item = [f64; 2]>| points.filter_map(|p| grid(m.at(p))).collect::<Vec<_>>();
        for (i, ink, corners) in &self.letters {
            let Some(Member::Name(before)) = self.members.get(*i) else { continue };
            let (after, by) = match results.get(*i) {
                Some(After::Kept(Member::Name(after))) => (Some(after), size_of(after) / size_of(before)),
                Some(After::Unworked) => (None, factor),
                _ => continue,
            };
            let drawn = drawn_scale(before, by, self.texts.get(*i).copied().flatten());
            let (letters, boxed) = moved(before, after, by, drawn, ts);
            match letters.filter(|_| !self.boxes_only) {
                Some(m) => {
                    for r in ink.rings() {
                        shapes.push(Shape { ring: ring(&m, &mut r.points().iter().map(|p| mu(*p))), closed: true, style: Style::Marquee });
                    }
                }
                None => shapes.push(Shape { ring: ring(&boxed, &mut corners.iter().copied()), closed: true, style: Style::Marquee }),
            }
        }
        if self.boxes_only {
            return;
        }
        for after in results {
            if let After::Kept(Member::Name(after)) = after
                && let LabelAnchor::Curve(points) = &after.anchor
            {
                shapes.push(Shape { ring: points.clone(), closed: false, style: Style::Marquee });
            }
        }
    }

    /// The preview of `change` (Properties' size `panel`, when it is what changes): what each
    /// object becomes and the shapes drawn moved, the names' first, then the symbols' outlines.
    fn previewed(&self, change: Change, panel: Option<Resize>, line_widths: bool) -> Previewed {
        let ts = match panel {
            Some(Resize::To(_)) => None,
            Some(Resize::By(_)) => change.turn_scale(None),
            None => change.turn_scale(self.about()),
        };
        let results = match panel {
            Some(Resize::To(scale)) => self.sized_to(scale),
            Some(Resize::By(_)) => self.results(change, None),
            None => self.results(change, self.about()),
        };
        let mut p = Previewed { refused: results.contains(&After::Refused), ..Previewed::default() };
        self.names_moved(&mut p.shapes, &results, ts.as_ref(), change.factor);
        // Each outline moved as its symbol's stored transform moves: anchor, rotation steps and
        // fixed-point scale as the command will store them.
        let q = QUANTA_PER_MU as f64;
        for (i, corners) in &self.outlines {
            let (Some(Member::Symbol(before)), Some(After::Kept(Member::Symbol(after)))) = (self.members.get(*i), results.get(*i)) else { continue };
            let turn = f64::from(after.rotation.wrapping_sub(before.rotation)) / f64::from(ROTATION_STEPS);
            let k = f64::from(after.scale) / f64::from(before.scale);
            let (from, to) = ([before.x as f64 / q, before.y as f64 / q], [after.x as f64 / q, after.y as f64 / q]);
            let ring = corners
                .iter()
                .filter_map(|c| {
                    let d = carry(*c, from, turn, k);
                    grid([d[0] - from[0] + to[0], d[1] - from[1] + to[1]])
                })
                .collect();
            p.shapes.push(Shape { ring, closed: true, style: Style::Marquee });
        }
        // The others grow and turn with the whole box alone, never each by itself.
        if let (Some(ts), Some(pivot), None) = (ts.as_ref(), ts.as_ref().and_then(TurnScale::pivot), panel) {
            let sin_cos = canon_sin_cos(f64::from(ts.steps()) / f64::from(ROTATION_STEPS));
            for (ring, closed) in &self.shapes {
                let ring = ring.iter().filter_map(|&at| carried(at, pivot, sin_cos, change.factor)).collect();
                p.shapes.push(Shape { ring, closed: *closed, style: Style::Marquee });
            }
            let map = self.map.iter();
            for area in map.flat_map(|map| self.lines.iter().filter_map(|id| line_carried(map, *id, ts, line_widths))) {
                p.shapes.extend(area.rings().map(|r| Shape { ring: r.points().to_vec(), closed: true, style: Style::Marquee }));
            }
        }
        for (id, after) in self.ids.iter().zip(results) {
            match after {
                After::Kept(Member::Other(_)) => p.others.push(*id),
                After::Kept(Member::Symbol(x)) => p.symbols.push((*id, x)),
                After::Kept(Member::Name(l)) => p.names.push((*id, l)),
                After::Refused | After::Unworked => {}
            }
        }
        p
    }

    /// The overlay: the box and stem after `change`, the `preview` drawn moved
    /// ([`Frame::previewed`]), `readout` at its point, and the handles in their states.
    fn overlay(
        &self,
        on: &OnScreen,
        change: Change,
        preview: Option<&[Shape]>,
        state: impl Fn(Grab) -> HandleState,
        readout: Option<(&str, [f64; 2])>,
    ) -> Overlay {
        let mut o = Overlay::default();
        let h = self.handles(on, change);
        let style = if change.is_none() { Style::Hover } else { Style::Marquee };
        o.shapes.push(Shape { ring: h[..4].iter().filter_map(|p| grid(*p)).collect(), closed: true, style });
        let top = [(h[0][0] + h[1][0]) / 2.0, (h[0][1] + h[1][1]) / 2.0];
        o.shapes.push(Shape { ring: [top, h[4]].iter().filter_map(|p| grid(*p)).collect(), closed: false, style: Style::Hover });
        o.shapes.extend(preview.into_iter().flatten().cloned());
        let Some(object) = self.ids.first().copied() else { return o };
        for (i, p) in h.iter().enumerate() {
            let index = i as u32;
            let Some(at) = grid(*p) else { continue };
            let kind = if index == TURN { HandleKind::Rotate } else { HandleKind::Corner };
            o.handles.push(Handle { id: HandleId { object, index }, at, kind, state: state(Grab::of(index)) });
        }
        if let Some((text, at)) = readout
            && let Some(anchor) = grid(at)
        {
            o.tags.push(Tag::at(anchor, Message::new("{what}").with("what", text.to_owned())));
        }
        o
    }
}

/// A drag of a handle under way.
#[derive(Clone, Copy, Debug)]
struct Drag {
    grab: Grab,
    press: [f64; 2],
    now: [f64; 2],
    snap: bool,
}

/// What a box is computed for: the index's identity, the selection's generation and the view.
type Key = (usize, u64, ViewId);

/// The box for a selection: drawn, refused with why (`None`: nothing to say, as for a selection
/// with no placed symbol), or waiting on the hit index (#533: the selection holds only placed
/// symbols that could have a box, but no index serves the view yet).
#[derive(Clone, Debug)]
enum Boxed {
    /// Shared: each frame's preview reads it without copying the names it holds.
    Frame(Arc<Frame>),
    Why(Option<String>),
    /// With what [`Transforming::holds_others`] says of it already.
    Waiting(Option<bool>, Option<String>),
}

/// A turn or resize pressed while the index is being built (#533), on the selection generation
/// and view it was pressed on: applied when the box is drawn, dropped if either changes.
#[derive(Clone, Copy, Debug)]
struct HeldKeys {
    change: Change,
    generation: u64,
    view: ViewId,
}

/// The transform box's state on the canvas (see the [module](self) docs).
#[derive(Default)]
pub struct Transforming {
    /// The box for (index, selection generation, view), or why there is none yet.
    cached: Option<(Key, Boxed)>,
    /// A turn or resize pressed while the index builds, held past the keys' release (#533).
    pending: Option<HeldKeys>,
    /// Whether the box is shown this frame.
    shown: bool,
    drag: Option<Drag>,
    /// A keyboard change being held, and the view it began on.
    keys: Option<(Change, ViewId)>,
    /// What a size being changed in Properties makes of each symbol, about its own anchor (#651):
    /// previewed here and sent by Properties.
    pub(crate) sized: Option<Resize>,
    /// A turn or size of the whole selection being set in Properties: previewed here as the box's own, and sent by Properties.
    pub(crate) asked: Option<Change>,
    /// One let go while the index builds after an edit, for what was selected: done once the box is there again.
    pub(crate) due: Option<(Change, Vec<ObjectId>)>,
    /// Whether Select has a box to show, drawn or waited for.
    eligible: bool,
    /// Whether how wide lines are grows with the box; kept while the program runs.
    pub(crate) line_widths: bool,
    hovered: Option<Grab>,
    /// Handles drawn last frame.
    last: Vec<HandleInfo>,
    /// The readout drawn last frame.
    readout: Option<String>,
    /// The preview last worked out, kept while its change, box and Properties' size stay, so an
    /// unchanged preview is not worked out again each frame; and whether it was drawn last frame.
    previewed: Option<(PreviewKey, Arc<Previewed>)>,
    previewing: bool,
    /// A held change was cancelled (Escape, or the focus moving away): the keys are ignored until
    /// they are let go, so a key still repeating does not start another.
    latched: bool,
    /// Why there is no box was said for the keys held now: said once a press, not each repeat.
    told: bool,
}

impl Transforming {
    /// The box for this frame: computed when the index, the selection or the view changed, shown
    /// only when `eligible` (Select in hand, no polygon or move under way). A drag or held keys
    /// that no longer apply are dropped; what that says.
    pub(super) fn update(&mut self, (map, look, packs): (&Map, &Look, &[Arc<Pack>]), select: &Select, view: ViewId, eligible: bool) -> Option<String> {
        let ids = select.ids();
        if !eligible || ids.is_empty() {
            self.eligible = false;
            self.shown = false;
            self.hovered = None;
            self.last.clear();
            if ids.is_empty() {
                // What was said of a selection goes with it.
                self.cached = None;
            }
            return self.drop_change().then(|| tr("Turn or resize cancelled: the tool or the selection changed.").to_owned());
        }
        let boxes = select.selected_boxes();
        let index = boxes.as_ref().map_or(0, |b| b.index);
        let key = (index, select.generation(), view);
        let mut said = None;
        if self.cached.as_ref().is_none_or(|(k, _)| *k != key) {
            // The selection (its generation) or the view changed under a change under way: it is
            // dropped, said. A new index alone (an edit, an undo or a redo, which rebuild it) keeps
            // the change, which is relative: the new box is previewed and the change applies to
            // the symbols as they are now.
            let moved = self.cached.as_ref().is_none_or(|(k, _)| k.1 != key.1 || k.2 != key.2);
            if moved && self.drop_change() {
                said = Some(tr("Turn or resize cancelled: the selection or the view changed.").to_owned());
            }
            let frame = frame((map, look, packs), &ids, boxes.as_ref());
            // A selection that can no longer have a box (a symbol locked, say) drops the change, said
            // with the reason.
            if let Boxed::Why(Some(why)) = &frame
                && self.drop_change()
            {
                said = Some(trf("Turn or resize cancelled. {why}", &[("why", why)]));
            }
            self.cached = Some((key, frame));
        }
        // A held press whose build stopped without giving an index (cancelled, refused, no room)
        // is dropped and announced, separately from a changed selection or tool.
        if self.pending.is_some() && matches!(self.cached, Some((_, Boxed::Waiting(..)))) && !select.building() {
            self.drop_change();
            said = Some(tr("Turn or resize cancelled: the selection index could not be built.").to_owned());
        }
        self.shown = matches!(self.cached, Some((_, Boxed::Frame(_))));
        self.eligible = true;
        if !self.shown {
            self.hovered = None;
            self.last.clear();
        }
        said
    }

    /// Drops a drag, held keys or a press held for the index; whether there was one. Keys still
    /// held are ignored until let go.
    fn drop_change(&mut self) -> bool {
        let keys = self.keys.take().is_some();
        let held = self.pending.take().is_some();
        self.latched |= keys || held;
        self.drag.take().is_some() | keys | held
    }

    fn frame(&self) -> Option<Arc<Frame>> {
        match &self.cached {
            Some((_, Boxed::Frame(f))) if self.shown => Some(Arc::clone(f)),
            _ => None,
        }
    }

    /// Whether [`Transforming::note`] says only that a press held waits.
    pub(crate) fn waits(&self) -> bool {
        self.pending.is_some() && !matches!(&self.cached, Some((_, Boxed::Why(Some(_)))))
    }

    /// Why the selection has no box, when it is one the box could serve (rule 15); while a press
    /// is held for the index (#533), that it is being got ready.
    pub fn note(&self) -> Option<&str> {
        match &self.cached {
            Some((_, Boxed::Why(Some(why)))) => Some(why),
            _ if self.pending.is_some() => Some(tr("Getting the selection ready…")),
            Some((_, Boxed::Frame(f))) if self.shown => f.stays.as_deref(),
            _ => None,
        }
    }

    /// The change that makes the whole selection's `change` from Properties; `None` with no box, or for one that changes nothing.
    pub(crate) fn whole(&self, change: Change) -> Option<Commit> {
        let frame = self.frame()?;
        let factor = change.factor.clamp(frame.least, frame.most);
        self.commit(&frame, Change { factor, degrees: wrap_degrees(change.degrees) })
    }

    /// Whether the box holds something that is no symbol and no name, and whether a line is among them. It stays so while the box waits
    /// for the index, as after every edit: what Properties shows of it does not come and go with that.
    pub(crate) fn holds_others(&self) -> Option<bool> {
        match self.cached.as_ref().filter(|_| self.eligible) {
            Some((_, Boxed::Frame(f))) => f.others.then_some(f.has_lines),
            Some((_, Boxed::Waiting(others, _))) => *others,
            _ => None,
        }
    }

    /// What of the selection the box leaves where it is, in words; as [`Transforming::holds_others`] while the box is waited for.
    pub(crate) fn stays(&self) -> Option<&str> {
        match self.cached.as_ref().filter(|_| self.eligible) {
            Some((_, Boxed::Frame(f))) => f.stays.as_deref(),
            Some((_, Boxed::Waiting(_, stays))) => stays.as_deref(),
            _ => None,
        }
    }

    /// Whether the box is there to be changed.
    pub(crate) fn ready(&self) -> bool {
        self.frame().is_some()
    }

    fn commit(&self, frame: &Frame, change: Change) -> Option<Commit> {
        (!change.is_none()).then(|| Commit {
            ids: frame.ids.clone(),
            change,
            about: frame.about(),
            name: frame.name.clone(),
            line_widths: self.line_widths && frame.has_lines,
            stays: frame.stays.clone(),
        })
    }

    /// Whether a handle is being dragged.
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Whether a change by pointer or keys is under way, held for the index included (Escape
    /// cancels it first).
    pub fn changing(&self) -> bool {
        self.drag.is_some() || self.keys.is_some() || self.pending.is_some()
    }

    /// Whether a press still needs admitting (#613): pressed now with no change already held, or
    /// held for the index. The caller asks for the selection's bounds only then.
    pub(super) fn admitting(&self, pressed: bool) -> bool {
        self.keys.is_none() && (pressed || self.pending.is_some())
    }

    /// The turn and resize keys were let go, read on frames where [`Transforming::keys`] itself
    /// cannot run: a refusal latch from an earlier press no longer applies (#613).
    pub(super) fn let_go(&mut self) {
        self.latched = false;
        self.told = false;
    }

    /// The handles drawn last frame (tests).
    pub fn handles(&self) -> &[HandleInfo] {
        &self.last
    }

    /// What the preview drawn last frame stores for each symbol (tests): what the command will.
    pub fn preview(&self) -> &[(ObjectId, Xform)] {
        self.shown_preview().map_or(&[], |p| &p.symbols)
    }

    /// What the preview drawn last frame stores for each name (tests): what the command will.
    pub fn name_preview(&self) -> &[(ObjectId, Label)] {
        self.shown_preview().map_or(&[], |p| &p.names)
    }

    /// The outlines, letters, boxes and curves the preview drew moved last frame (tests).
    pub fn preview_shapes(&self) -> &[Shape] {
        self.shown_preview().map_or(&[], |p| &p.shapes)
    }

    fn shown_preview(&self) -> Option<&Previewed> {
        self.previewed.as_ref().filter(|_| self.previewing).map(|(_, p)| &**p)
    }

    /// The readout drawn last frame (tests).
    pub fn readout(&self) -> Option<&str> {
        self.readout.as_deref()
    }

    /// Cancels a change under way; what it says.
    pub(super) fn cancel(&mut self) -> Option<String> {
        self.drop_change().then(|| tr("Turn or resize cancelled.").to_owned())
    }

    /// Neither the map nor a layers-list row has the keyboard: held keys are dropped (their
    /// release may never be seen here), said.
    pub(super) fn blurred(&mut self) -> Option<String> {
        if self.keys.is_none() && self.pending.is_none() {
            return None;
        }
        self.drop_change();
        Some(tr("Turn or resize cancelled: the keyboard focus moved away.").to_owned())
    }

    /// The pointer on the box's handles (before Select's own handling): hover, a drag started on a
    /// handle, its preview and its release; whether the pointer was used, so Select does not act
    /// on it too. A finished drag that changes something is `commit`ted. Handles act on drags
    /// only: a click on one is a click on the map, as it was before the box.
    pub(super) fn pointer(&mut self, ui: &Ui, response: &egui::Response, on: &OnScreen, commit: &mut Option<Commit>) -> (bool, Option<String>) {
        let Some(frame) = self.frame() else { return (false, None) };
        let shift = ui.input(|i| i.modifiers.shift);
        let idle = frame.overlay(on, Change::default(), None, |_| HandleState::Idle, None);
        let grab_at = |pos: Pos2| match overlay::hit(&idle, on, pos) {
            Some(overlay::Hit::Handle(h)) => Some(Grab::of(h.index)),
            _ => None,
        };
        if self.drag.is_none() && !response.dragged() {
            self.hovered = response.hover_pos().and_then(grab_at);
        }
        let mut used = false;
        let mut said = None;
        if response.drag_started_by(egui::PointerButton::Primary)
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
            && let Some(grab) = grab_at(origin)
        {
            // A grab supersedes a keyboard change held, or held for the index: drop it once,
            // said, its latch ignoring the keys' repeats until they are let go (#616). The
            // drag itself goes on.
            if self.drop_change() {
                said = Some(tr("Turn or resize cancelled: the selection or the view changed.").to_owned());
            }
            self.drag = Some(Drag { grab, press: on.map(origin), now: on.map(origin), snap: shift });
            used = true;
        }
        if let Some(d) = &mut self.drag {
            if let Some(at) = response.interact_pointer_pos() {
                d.now = on.map(at);
            }
            d.snap = shift;
            used = true;
            if response.drag_stopped() {
                let change = frame.change(d.grab, d.press, d.now, d.snap);
                self.drag = None;
                if let Some(made) = self.commit(&frame, change) {
                    *commit = Some(made);
                }
            }
        }
        let icon = match self.drag.map(|d| d.grab).or(self.hovered) {
            Some(Grab::Turn) => Some(if self.drag.is_some() { CursorIcon::Grabbing } else { CursorIcon::Grab }),
            Some(Grab::Corner(0 | 2)) => Some(CursorIcon::ResizeNwSe),
            Some(Grab::Corner(_)) => Some(CursorIcon::ResizeNeSw),
            None => None,
        };
        if let Some(icon) = icon {
            ui.ctx().set_cursor_icon(icon);
        }
        (used, said)
    }

    /// The keyboard (the map or a layers-list row focused, Select in hand): turns and resizes
    /// `turns` and `sizes` steps add to the change held; once no such key is `held`, it is
    /// `commit`ted. With no box, a press
    /// says why (rule 15) — except while the box waits for the hit index being built (#533):
    /// then the press is held on `generation` and `view` and joins the held change once the box
    /// is drawn, and the status line says the selection is being got ready.
    pub(super) fn keys(
        &mut self,
        view: ViewId,
        generation: u64,
        building: bool,
        (turns, sizes, held): (i32, i32, bool),
        in_view: bool,
        commit: &mut Option<Commit>,
    ) -> Option<String> {
        let pressed = turns != 0 || sizes != 0;
        if !held {
            self.latched = false;
            self.told = false;
        }
        if self.latched {
            return None;
        }
        // #613: a press that would start (or join, from a press held for the index) a change
        // with no part of the selection in view is refused, said once, and latched until the
        // keys are let go: no preview, no command. A change already held began in view.
        if !in_view && self.keys.is_none() && (pressed || self.pending.is_some()) {
            self.pending = None;
            self.latched = true;
            if self.told {
                return None;
            }
            self.told = true;
            return Some(super::selection_out_of_view_said());
        }
        let Some(frame) = self.frame() else {
            if matches!(self.cached, Some((_, Boxed::Waiting(..)))) {
                // The selection could have a box once the index serves the view: hold the press
                // while it builds, announcing entry into waiting once; never say nothing is selected.
                let first = self.pending.is_none();
                if building && pressed {
                    if self.pending.as_ref().is_none_or(|h| h.generation != generation || h.view != view) {
                        self.pending = Some(HeldKeys { change: Change::default(), generation, view });
                    }
                    if let Some(held_keys) = &mut self.pending {
                        add_steps(&mut held_keys.change, turns, sizes, MIN_FACTOR / MAX_FACTOR, MAX_FACTOR / MIN_FACTOR);
                    }
                }
                return (first && self.pending.is_some()).then(|| tr("Getting the selection ready…").to_owned());
            }
            if !pressed || self.told {
                return None;
            }
            self.told = held;
            return Some(self.note().map_or_else(|| tr("Select something on the map to turn or resize it.").to_owned(), str::to_owned));
        };
        if self.drag.is_some() {
            return None;
        }
        // A press held for the index joins the change held by the keys, kept to what the box allows.
        if let Some(held_keys) = self.pending.take()
            && held_keys.generation == generation
        {
            let (change, _) = self.keys.get_or_insert((Change::default(), view));
            change.degrees = wrap_degrees(change.degrees + held_keys.change.degrees);
            change.factor = (change.factor * held_keys.change.factor).clamp(frame.least, frame.most);
        }
        if turns != 0 || sizes != 0 {
            let (change, _) = self.keys.get_or_insert((Change::default(), view));
            add_steps(change, turns, sizes, frame.least, frame.most);
        }
        if !held
            && let Some((change, _)) = self.keys.take()
            && let Some(made) = self.commit(&frame, change)
        {
            *commit = Some(made);
        }
        None
    }

    /// The box, its handles and any preview to draw over the map on `on`.
    pub(super) fn overlay(&mut self, on: &OnScreen) -> Option<Overlay> {
        self.readout = None;
        self.previewing = false;
        let frame = self.frame()?;
        let (change, at) = match (&self.drag, &self.keys) {
            (Some(d), _) => (frame.change(d.grab, d.press, d.now, d.snap), Some(d.now)),
            (None, Some((c, _))) => (*c, Some(frame.handles(on, *c)[2])),
            _ if self.asked.is_some() => (self.asked.unwrap_or_default(), None),
            // Properties shows the number, so no readout.
            _ => (Change { degrees: 0.0, factor: self.sized.map_or(1.0, |s| frame.factor(s)) }, None),
        };
        // Properties' size grows each of several symbols where it stands, so their box stays.
        let panel = self.sized.filter(|_| self.drag.is_none() && self.keys.is_none() && self.asked.is_none());
        let boxed = if panel.is_some() && frame.several { Change::default() } else { change };
        let readout = at.filter(|_| !change.is_none()).map(|at| {
            let mut text = change.words();
            if self.drag.is_some_and(|d| d.grab == Grab::Turn && !d.snap) {
                text = trf("{change} (Shift: {step}° steps)", &[("change", &text), ("step", &format!("{TURN_STEP:.0}"))]);
            }
            (text, at)
        });
        // Sliding past the most or least a scale allows says so.
        let readout = readout.map(|(mut text, at)| {
            if change.factor != 1.0 && (change.factor <= frame.least || change.factor >= frame.most) {
                text = if frame.symbols_only {
                    trf("{change}, the most the symbols allow", &[("change", &text)])
                } else {
                    trf("{change}, the most the selection allows", &[("change", &text)])
                };
            }
            (text, at)
        });
        // Worked out once for a change, then kept while it lasts.
        let previewed = (!change.is_none()).then(|| match &self.previewed {
            Some(((f, c, p, w), kept)) if Arc::ptr_eq(f, &frame) && *c == change && *p == panel && *w == self.line_widths => Arc::clone(kept),
            _ => {
                let worked = Arc::new(frame.previewed(change, panel, self.line_widths));
                self.previewed = Some(((Arc::clone(&frame), change, panel, self.line_widths), Arc::clone(&worked)));
                worked
            }
        });
        self.previewing = previewed.is_some();
        // A symbol or name the command would refuse is said before the release, not only after.
        let readout = readout.map(|(mut text, at)| {
            if previewed.as_ref().is_some_and(|p| p.refused) {
                text = if frame.symbols_only {
                    trf("{change}: a symbol would go past its position or size limits, so this would be refused", &[("change", &text)])
                } else {
                    trf("{change}: an object would go past its position or size limits, so this would be refused", &[("change", &text)])
                };
            }
            (text, at)
        });
        let grabbed = self.drag.map(|d| d.grab);
        let hovered = self.hovered;
        let o = frame.overlay(
            on,
            boxed,
            previewed.as_ref().map(|p| p.shapes.as_slice()),
            |g| {
                if grabbed == Some(g) {
                    HandleState::Pressed
                } else if hovered == Some(g) {
                    HandleState::Hover
                } else {
                    HandleState::Idle
                }
            },
            readout.as_ref().map(|(t, at)| (t.as_str(), *at)),
        );
        self.readout = readout.map(|(t, _)| t);
        self.last = o
            .handles
            .iter()
            .map(|h| HandleInfo { grab: Grab::of(h.id.index), drawn: overlay::handle_bounds(on, h), hit: overlay::handle_hit_rect(on, h) })
            .collect();
        Some(o)
    }

    /// The handles as AccessKit nodes under the canvas, graphics objects (not focusable and with no
    /// action: the keys above do what they do), named by what they do, in a group named for the
    /// selection.
    pub(super) fn nodes(&self, ui: &mut Ui, canvas: &egui::Response, rect: Rect) {
        let Some(frame) = self.frame() else { return };
        if self.last.is_empty() {
            return;
        }
        let group = ui.new_child(UiBuilder::new().id_salt("transform handles").max_rect(rect).accessibility_parent(canvas.id));
        let label = trf("Turn and resize handles of {name}", &[("name", &frame.name)]);
        ui.ctx().accesskit_node_builder(group.unique_id(), |b| {
            b.set_role(egui::accesskit::Role::Group);
            b.set_label(label);
        });
        let keys = tr("R turns 15° clockwise, Shift R anticlockwise; + and − resize.");
        let n = self.last.len();
        for (i, h) in self.last.iter().enumerate() {
            let id = canvas.id.with(("transform handle", h.grab.index()));
            let r = group.interact(h.hit.intersect(rect), id, Sense::hover());
            // A drawn part of the map that is dragged, not pressed: no action is promised (the
            // keys in its description do what it does).
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::GraphicsObject, true, h.grab.name()));
            let what = match h.grab {
                Grab::Turn => tr("Drag to turn; Shift turns in 15° steps."),
                Grab::Corner(_) => tr("Drag to resize, keeping proportions."),
            };
            let state = match self.drag {
                Some(d) if d.grab == h.grab => self.readout.clone().unwrap_or_else(|| tr("held").to_owned()),
                _ => tr("ready").to_owned(),
            };
            ui.ctx().accesskit_node_builder(id, |b| {
                b.set_description(format!("{what} {keys}"));
                b.set_value(state);
                b.set_position_in_set(i + 1);
                b.set_size_of_set(n);
            });
        }
    }
}

/// What of a selection has no place in its box: how many are locked, hidden, and of a kind that cannot be turned or resized.
#[derive(Default)]
struct Stays {
    locked: u64,
    hidden: u64,
    /// What cannot be carried, in words, each kind once.
    fixed: std::collections::BTreeSet<&'static str>,
    /// Whether something hidden goes all the same, with what it belongs to.
    along: bool,
}

impl Stays {
    fn said(&self) -> Option<String> {
        let some = |n: u64, m: Message| (n > 0).then(|| message(&m));
        let all = [
            some(self.locked, Message::plural("{n} selected object is locked, so it stays.", "{n} selected objects are locked, so they stay.", self.locked)),
            some(self.hidden, Message::plural("{n} selected object is hidden, so it stays.", "{n} selected objects are hidden, so they stay.", self.hidden)),
            (!self.fixed.is_empty()).then(|| {
                let what: Vec<&str> = self.fixed.iter().map(|what| tr(what)).collect();
                trf("What cannot be turned or resized stays: {what}.", &[("what", &what.join(", "))])
            }),
        ];
        let along = self.along.then(|| tr("What belongs to a fill, a street or a wall goes with it, hidden or not.").to_owned());
        let all: Vec<String> = all.into_iter().flatten().chain(along).collect();
        (!all.is_empty()).then(|| all.join(" "))
    }
}

/// Whether one of `ids` lies in a layer that is not shown, and one that is locked, itself or with its layer.
fn standing(map: &Map, ids: &std::collections::BTreeSet<ObjectId>) -> (bool, Option<ObjectId>) {
    let (mut hidden, mut locked) = (false, None);
    for core in map.layers() {
        for node in &core.nodes {
            let (shown, shut) = (crate::app::actions::shown(core, node), core.is_locked(node.id));
            for id in node.objects().iter().filter(|id| ids.contains(id)) {
                hidden |= !shown;
                if locked.is_none() && (shut || map.object(*id).is_some_and(|o| o.locked())) {
                    locked = Some(*id);
                }
            }
        }
    }
    (hidden, locked)
}

/// The most rivers and roads whose outline a preview works out anew at every step of a drag; of more, each one's course is drawn.
const MAX_LINES: usize = 64;

/// How far the size of `payload`, of no symbol and no name, may go; `None` for a kind that is not carried.
fn reaches(payload: &Payload) -> Option<[f64; 2]> {
    use fantasymapcraft_doc::finish::{MAX_TITLE_SIZE, MIN_TITLE_SIZE};
    match payload {
        Payload::Decoration(Decoration::Title(t)) => Some([MIN_TITLE_SIZE / t.size(), MAX_TITLE_SIZE / t.size()]),
        Payload::Decoration(Decoration::Frame(_)) | Payload::WallPlan(_) | Payload::Painted { kind: PaintedKind::MarkGroup, .. } => None,
        _ => Some([MIN_FACTOR, MAX_FACTOR]),
    }
}

/// The points of `payload` where the index has drawn nothing of it (an area not drawn, a line off the view).
fn stored_shape(payload: &Payload) -> Vec<(Vec<GridPoint>, bool)> {
    let area = |a: &MultiPolygon| a.rings().map(|r| (r.points().to_vec(), true)).collect();
    match payload {
        Payload::Painted { painted, .. } => painted.outline.rings().map(|r| (r.points().collect(), true)).collect(),
        Payload::Line(l) => vec![(l.steps.clone(), false)],
        Payload::Wall(w) => vec![(w.steps.clone(), w.closed)],
        Payload::FillArea(f) => area(&f.shape),
        Payload::Realm(r) => area(&r.intent),
        Payload::Biome(b) => area(&b.area),
        Payload::Surface(s) => area(&s.area),
        Payload::Quarter(q) => area(&q.area),
        _ => Vec::new(),
    }
}

/// `shapes` with every so manieth point left out, so that at most [`MAX_LETTER_POINTS`] are left in all.
fn thinned(shapes: Vec<(Vec<GridPoint>, bool)>) -> Vec<(Vec<GridPoint>, bool)> {
    let every = shapes.iter().map(|s| s.0.len()).sum::<usize>().div_ceil(MAX_LETTER_POINTS).max(1);
    if every == 1 {
        return shapes;
    }
    // A small ring would be no ring.
    shapes.into_iter().filter(|s| s.0.len() > 2 * every).map(|(points, closed)| (points.into_iter().step_by(every).collect(), closed)).collect()
}

/// The box round `ids` on `map` from what the index draws of them (`drawn`), with what it leaves out; or why there is
/// none (`None`: nothing to say), or [`Boxed::Waiting`] while the index is built, which the status line says.
fn frame((map, look, packs): (&Map, &Look, &[Arc<Pack>]), ids: &[ObjectId], drawn: Option<&Boxes>) -> Boxed {
    if ids.len() > MAX_SYMBOLS {
        let n = MAX_SYMBOLS.to_string();
        return Boxed::Why(Some(trf("No turn or resize handles: they take at most {n} objects at once.", &[("n", &n)])));
    }
    // Where each lies, found in one pass: a selection may be thousands.
    let wanted: std::collections::BTreeSet<ObjectId> = ids.iter().copied().collect();
    let mut places = std::collections::BTreeMap::new();
    for core in map.layers() {
        for node in &core.nodes {
            let mut own = node.objects().iter().filter(|id| wanted.contains(id)).peekable();
            if own.peek().is_some() {
                let place = (node.id, core.is_locked(node.id), crate::app::actions::shown(core, node));
                places.extend(own.map(|id| (*id, place)));
            }
        }
    }
    let asked = fantasymapcraft_derive::map_text_packs(map, packs, Some(look));
    let mut members: Vec<(ObjectId, Member)> = Vec::new();
    let mut stays = Stays::default();
    // Each name's style size and spacing, times its layer's name scale, as `derive` lays it out.
    let mut texts: Vec<Option<(f64, f64)>> = Vec::with_capacity(ids.len());
    let mut widths: Vec<f64> = Vec::with_capacity(ids.len());
    let mut has_lines = false;
    for &id in ids {
        let (Some(o), Some(&(layer, shut, shown))) = (map.object(id), places.get(&id)) else { continue };
        let of_locked = || matches!(o.payload(), Payload::Instance { area: Some((owner, _)), .. } if map.object(*owner).is_some_and(|o| o.locked()));
        if shut || o.locked() || of_locked() {
            if let [_] = ids {
                let name = super::select::label(map, id, None);
                let why = if shut && !o.locked() {
                    "No turn or resize handles: {name} is on a locked layer."
                } else {
                    "No turn or resize handles: {name} is locked."
                };
                return Boxed::Why(Some(trf(why, &[("name", &name)])));
            }
            stays.locked += 1;
            continue;
        }
        if !shown {
            // It goes with its fill, street or wall, where that is carried.
            let owner = if let Payload::Instance { area: Some((owner, _)), .. } = o.payload() { Some(*owner) } else { None };
            let carried = owner.filter(|id| wanted.contains(id)).and_then(|id| Some((map.object(id)?, places.get(&id)?)));
            let along = carried.is_some_and(|(o, (_, shut, shown))| *shown && !shut && !o.locked());
            stays.along |= along;
            stays.hidden += u64::from(!along);
            continue;
        }
        let member = match o.payload() {
            Payload::Instance { .. } if fantasymapcraft_tools::object::is_tombstone(o) => None,
            Payload::Instance { xform, .. } => Some(Member::Symbol(*xform)),
            Payload::Label(label) => Some(Member::Name(label.clone())),
            other => reaches(other).map(Member::Other),
        };
        let Some(member) = member else {
            stays.fixed.insert(match o.payload() {
                Payload::Decoration(Decoration::Frame(_)) => "the frame",
                Payload::WallPlan(_) => "the rooms and walls",
                Payload::Painted { .. } => "painted marks",
                _ => "an object of another kind",
            });
            continue;
        };
        let scale = map.effective_scale(layer, true);
        let name = if let Member::Name(l) = &member { Some(l) } else { None };
        texts.push(name.and_then(|l| style_text(look, &asked, l, scale)));
        widths.push(name.and_then(|l| style_of(look, &asked, l)).map_or(0.0, |s| s.halo_width * scale));
        has_lines |= matches!(o.payload(), Payload::Line(_) | Payload::Wall(_));
        members.push((id, member));
    }
    // What goes with them, as the command has it: one of those that is locked keeps all of it, and so does a line half of whose joins are left.
    if members.iter().any(|(_, m)| matches!(m, Member::Other(_))) {
        let own: std::collections::BTreeSet<ObjectId> = members.iter().map(|(id, _)| *id).collect();
        let why = match goes_with(map, &own) {
            Err(e) => Some(crate::i18n::message_about(&e.message(), map)),
            Ok(along) => {
                let (hidden, locked) = standing(map, &along);
                stays.along |= hidden;
                locked.map(|id| trf("{name} belongs to what is selected and is locked.", &[("name", &super::select::label(map, id, None))]))
            }
        };
        if let Some(why) = why {
            return Boxed::Why(Some(trf("No turn or resize handles: {why}", &[("why", &why)])));
        }
    }
    let stays = stays.said();
    if members.is_empty() {
        return Boxed::Why(stays.map(|why| trf("No turn or resize handles: {why}", &[("why", &why)])));
    }
    let symbols_only = members.iter().all(|(_, m)| matches!(m, Member::Symbol(_)));
    let Some(drawn) = drawn else {
        return Boxed::Waiting(members.iter().any(|(_, m)| matches!(m, Member::Other(_))).then_some(has_lines), stays);
    };
    let q = QUANTA_PER_MU as f64;
    let anchor = |x: &Xform| [x.x as f64 / q, x.y as f64 / q];
    let symbol_at = |id: &ObjectId| members.iter().position(|(m, x)| m == id && matches!(x, Member::Symbol(_)));
    let outlines: Vec<(usize, [[f64; 2]; 4])> = drawn.boxes.iter().filter_map(|(id, c)| symbol_at(id).map(|i| (i, c.map(mu)))).collect();
    let inks = letters_by_object(&drawn.regions);
    let others: std::collections::BTreeSet<ObjectId> = members.iter().filter(|(_, m)| matches!(m, Member::Other(_))).map(|(id, _)| *id).collect();
    let mut shapes: Vec<(ObjectId, Vec<GridPoint>, bool)> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for (id, region) in drawn.regions.iter().filter(|(id, _)| others.contains(id)) {
        seen.insert(*id);
        shapes.extend(region.rings().map(|r| (*id, r.points().to_vec(), true)));
    }
    for (id, corners) in drawn.boxes.iter().filter(|(id, _)| others.contains(id)) {
        seen.insert(*id);
        shapes.push((*id, corners.to_vec(), true));
    }
    for id in others.difference(&seen) {
        shapes.extend(map.object(*id).into_iter().flat_map(|o| stored_shape(o.payload())).map(|(points, closed)| (*id, points, closed)));
    }
    let letters: Vec<(usize, Arc<MultiPolygon>, [[f64; 2]; 4])> = members
        .iter()
        .enumerate()
        .filter_map(|(i, (id, m))| {
            let Member::Name(l) = m else { return None };
            let ink = inks.get(id)?;
            let (about, turn) = upright(l);
            Some((i, Arc::clone(ink), letter_box(ink, about, turn)?))
        })
        .collect();
    // Every symbol's corners and anchor (a symbol outside the index's area has only its anchor),
    // every name's letters' corners, and the anchor points of a name with no letters there.
    let mut has_letters = vec![false; members.len()];
    for (i, _, _) in &letters {
        if let Some(slot) = has_letters.get_mut(*i) {
            *slot = true;
        }
    }
    let lettered = |i: usize| has_letters.get(i).copied().unwrap_or(false);
    let points: Vec<[f64; 2]> = outlines
        .iter()
        .flat_map(|(_, c)| c.iter().copied())
        .chain(letters.iter().flat_map(|(_, _, c)| c.iter().copied()))
        .chain(members.iter().enumerate().flat_map(|(i, (_, m))| match m {
            Member::Symbol(x) => vec![anchor(x)],
            Member::Name(l) if !lettered(i) => l.anchor.points().iter().map(|p| mu(*p)).collect(),
            Member::Name(_) | Member::Other(_) => Vec::new(),
        }))
        .chain(shapes.iter().flat_map(|s| s.1.iter().map(|p| mu(*p))))
        .collect();
    if points.is_empty() {
        return Boxed::Why(stays);
    }
    // A line's outline does not follow the box: how wide it is stays, or is held to what it may be.
    let course = |id: &ObjectId| map.object(*id).filter(|o| matches!(o.payload(), Payload::Line(_) | Payload::Wall(_)));
    let mut lines: Vec<ObjectId> = others.iter().copied().filter(|id| course(id).is_some_and(|o| matches!(o.payload(), Payload::Line(_)))).collect();
    if lines.len() > MAX_LINES {
        lines.clear();
    }
    let drawn_anew: std::collections::BTreeSet<ObjectId> = lines.iter().copied().collect();
    let mut shapes: Vec<(Vec<GridPoint>, bool)> =
        shapes.into_iter().filter(|(id, ..)| course(id).is_none()).map(|(_, points, closed)| (points, closed)).collect();
    shapes.extend(others.difference(&drawn_anew).filter_map(course).flat_map(|o| stored_shape(o.payload())));
    let shapes = thinned(shapes);
    let outlined = members.iter().any(|(_, m)| matches!(m, Member::Name(_))).then(|| {
        let reach = letters.iter().filter_map(|(i, _, c)| {
            let (id, Member::Name(l)) = members.get(*i)? else { return None };
            let own = texts.get(*i).copied().flatten()?.0;
            Some(Outlined {
                size: own * size_of(l),
                own,
                ems: l.overrides.halo.or_else(|| map.look().overrides.outline(&l.style)),
                width: widths.get(*i).copied()?,
                reach: outline_reach(&drawn.regions, *id, c, upright(l)),
            })
        });
        reach.collect::<Vec<_>>()
    });
    let several = members.len() > 1;
    let (pivot, theta) = match members.as_slice() {
        [(_, Member::Symbol(x))] => (anchor(x), f64::from(x.rotation) / f64::from(ROTATION_STEPS)),
        [(_, Member::Name(l))] => upright(l),
        _ => {
            let (lo, hi) = bounds(points.iter().copied());
            ([(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0], 0.0)
        }
    };
    let curve = matches!(members.as_slice(), [(_, Member::Name(l))] if matches!(l.anchor, LabelAnchor::Curve(_)));
    // In the box's own upright frame, relative to the pivot.
    let (lo, hi) = bounds(points.iter().map(|p| {
        let d = carry(*p, pivot, -theta, 1.0);
        [d[0] - pivot[0], d[1] - pivot[1]]
    }));
    // The factors each allows: a symbol's scale stays within 1/64 to 64, a name's size within
    // 1/16 to 16 (a hair inside, so the size the command multiplies out stays in its range).
    let range = |m: &Member| match m {
        Member::Symbol(x) => {
            let scale = f64::from(x.scale) / f64::from(SCALE_ONE);
            (MIN_FACTOR / scale, MAX_FACTOR / scale)
        }
        Member::Name(l) => {
            let (mut least, mut most) = (MIN_SIZE_SCALE / size_of(l), MAX_SIZE_SCALE / size_of(l));
            if size_of(l) * least < MIN_SIZE_SCALE {
                least *= 1.0 + f64::EPSILON;
            }
            if size_of(l) * most > MAX_SIZE_SCALE {
                most *= 1.0 - f64::EPSILON;
            }
            (least, most)
        }
        Member::Other([least, most]) => (*least, *most),
    };
    let least = members.iter().map(|(_, m)| range(m).0).fold(0.0, f64::max);
    let most = members.iter().map(|(_, m)| range(m).1).fold(f64::INFINITY, f64::min);
    // The points a preview would work out and draw moving: the names' letters and curves.
    let letter_points: usize = letters.iter().map(|(_, ink, _)| ink.rings().map(|r| r.points().len()).sum::<usize>()).sum();
    let curve_points: usize = members.iter().map(|(_, m)| if let Member::Name(Label { anchor: LabelAnchor::Curve(c), .. }) = m { c.len() } else { 0 }).sum();
    let n = crate::i18n::integer(members.len() as u64);
    let name = match members.as_slice() {
        [(id, _)] => trf("“{name}”", &[("name", &super::select::label(map, *id, None))]),
        _ if symbols_only => trf("{n} symbols", &[("n", &n)]),
        _ if members.iter().all(|(_, m)| matches!(m, Member::Name(_))) => trf("{n} names", &[("n", &n)]),
        _ if others.is_empty() => trf("{n} symbols and names", &[("n", &n)]),
        _ => trf("{n} objects", &[("n", &n)]),
    };
    Boxed::Frame(Arc::new(Frame {
        ids: members.iter().map(|(id, _)| *id).collect(),
        members: members.into_iter().map(|(_, m)| m).collect(),
        pivot,
        several,
        curve,
        theta,
        lo,
        hi,
        outlined,
        outlines,
        letters,
        shapes,
        others: !others.is_empty(),
        has_lines,
        stays,
        map: (!lines.is_empty()).then(|| map.clone()),
        lines,
        texts,
        boxes_only: letter_points.saturating_add(curve_points) > MAX_LETTER_POINTS,
        limits: map.meta().limits,
        least,
        most,
        symbols_only,
        name,
    }))
}

/// The bounds of `points`: least and most `x` and `y`.
fn bounds(points: impl Iterator<Item = [f64; 2]>) -> ([f64; 2], [f64; 2]) {
    points.fold(([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The angle helper inverts `base::canon`'s sine and cosine all round the turn, quarter turns
    /// included, within far less than one of the document's rotation steps.
    #[test]
    fn the_angle_of_a_vector_inverts_the_canonical_sine_and_cosine() {
        let step = 1.0 / f64::from(ROTATION_STEPS);
        for k in -64..=64 {
            let turn = f64::from(k) / 128.0;
            let (sin, cos) = canon_sin_cos(turn);
            let back = turns_of(cos * 3.0, sin * 3.0);
            // -1/2 and 1/2 are the same direction.
            let d = (back - turn).abs();
            let diff = d.min((d - 1.0).abs());
            assert!(diff < step / 100.0, "turn {turn}: got {back}");
        }
    }

    fn rect(x: i64, y: i64, w: i64, h: i64) -> fantasymapcraft_geom::Polygon {
        let q = QUANTA_PER_MU;
        let ring = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].map(|(a, b)| GridPoint::new(a * q, b * q));
        fantasymapcraft_geom::Polygon::new(fantasymapcraft_geom::Ring::new(ring, &Limits::default()).unwrap(), [])
    }

    fn name(anchor: LabelAnchor) -> Label {
        Label {
            text: "Ab".to_owned(),
            style: fantasymapcraft_doc::RefId::new("names.default").unwrap(),
            anchor,
            align: fantasymapcraft_doc::Align::default(),
            overrides: Default::default(),
            leader: None,
        }
    }

    /// A box round `names`, each with letters of two rectangles, of a style `text` (size and
    /// spacing), as `frame` makes one; about their centre when several.
    fn frame_of(names: Vec<Label>, text: (f64, f64)) -> Frame {
        let n = names.len();
        let letters: Vec<(usize, Arc<MultiPolygon>, [[f64; 2]; 4])> = (0..n)
            .map(|i| {
                let x = i as i64 * 200;
                let ink = MultiPolygon::new([rect(x, -20, 30, 20), rect(x + 40, -20, 30, 20)]);
                let corners = letter_box(&ink, [0.0; 2], 0.0).unwrap();
                (i, Arc::new(ink), corners)
            })
            .collect();
        let points = letters.iter().map(|(_, ink, _)| ink.rings().map(|r| r.points().len()).sum::<usize>()).sum::<usize>()
            + names.iter().map(|l| if let LabelAnchor::Curve(c) = &l.anchor { c.len() } else { 0 }).sum::<usize>();
        let pivot = if n > 1 { [n as f64 * 100.0, -10.0] } else { [0.0; 2] };
        Frame {
            ids: (1..=n as u64).filter_map(ObjectId::from_raw).collect(),
            pivot,
            several: n > 1,
            curve: false,
            theta: 0.0,
            lo: [-pivot[0], -20.0 - pivot[1]],
            hi: [n as f64 * 200.0 - pivot[0], -pivot[1]],
            outlined: None,
            members: names.into_iter().map(Member::Name).collect(),
            outlines: Vec::new(),
            letters,
            shapes: Vec::new(),
            others: false,
            has_lines: false,
            stays: None,
            map: None,
            lines: Vec::new(),
            texts: vec![Some(text); n],
            boxes_only: points > MAX_LETTER_POINTS,
            limits: Limits::default(),
            least: MIN_FACTOR,
            most: MAX_FACTOR,
            symbols_only: false,
            name: String::new(),
        }
    }

    /// A name whose style spaces its letters a fixed distance apart (map units) does not grow as
    /// one shape: `derive` keeps the spacing as the letters grow. Its resize previews its box,
    /// not its letters grown; with no such spacing, its letters are drawn grown.
    #[test]
    fn a_spaced_name_previews_its_box() {
        let point = LabelAnchor::Point(GridPoint::new(0, 0));
        let grown = Change { degrees: 0.0, factor: 2.0 };
        let closed = |f: &Frame| f.previewed(grown, None, false).shapes.iter().filter(|s| s.closed).count();
        assert_eq!(closed(&frame_of(vec![name(point.clone())], (56.0, 0.0))), 2, "unspaced: its two letters drawn grown");
        assert_eq!(closed(&frame_of(vec![name(point.clone())], (56.0, 5.0))), 1, "spaced: one box, not its letters");
        let turned = Change { degrees: 30.0, factor: 1.0 };
        let f = frame_of(vec![name(point)], (56.0, 5.0));
        assert_eq!(f.previewed(turned, None, false).shapes.len(), 2, "a turn alone moves a spaced name's letters as one shape");
    }

    /// Past [`MAX_LETTER_POINTS`] points of letters and curves, the preview draws each name's box
    /// moving and no curve, so its work stays bounded however long the curves are.
    #[test]
    fn past_the_point_bound_names_preview_boxes() {
        let q = QUANTA_PER_MU;
        let curve = |k: i64| LabelAnchor::Curve((0..4000).map(|i| GridPoint::new((k * 200 + i % 2) * q + i, i * q)).collect());
        let small: Vec<Label> = (0..2).map(|k| name(curve(k))).collect();
        let f = frame_of(small, (56.0, 0.0));
        let grown = Change { degrees: 0.0, factor: 1.5 };
        assert!(f.previewed(grown, None, false).shapes.iter().any(|s| !s.closed), "within the bound the curves are drawn");
        let large: Vec<Label> = (0..6).map(|k| name(curve(k))).collect();
        let f = frame_of(large, (56.0, 0.0));
        let p = f.previewed(grown, None, false);
        assert!(p.shapes.iter().all(|s| s.closed && s.ring.len() == 4), "only boxes: {} shapes", p.shapes.len());
        assert_eq!(p.shapes.len(), 6, "one box a name");
    }
}
