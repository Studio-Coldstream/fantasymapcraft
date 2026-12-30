//! Changes made in Properties that show on the map before they are kept (#651): a size being
//! dragged or typed, and a colour being picked or typed; and the map and symbol scales dragged
//! or typed in the Symbols sheet (D217, #660), drawn by the map's own tiles as they change and
//! kept by one `map.set_scale` on release (fills keep their places while the numbers change and
//! re-space on that release). Nothing reaches the map until the control
//! lets go (the drag's release, Enter, Done, another control or a click elsewhere), which sends
//! one registered command, so one undo step (rule 14); Escape drops the change, and so does Undo.
//! A change is for the objects it was begun on, as they were then: if one is resized or recoloured
//! (whichever the change is of), locked or deleted by anything else meanwhile, the change is
//! dropped, and said ([`Editor::check_drafts`]).
//!
//! **What the map shows.** The one symbol is drawn as it would be kept, by what draws the symbol
//! under the pointer before it is placed ([`crate::canvas::overlay::PlaceGhost`]:
//! `derive::instance_list`, the function the map's tiles go through, with the symbol's own
//! colours). While the change lasts, the canvas leaves that symbol out of its tile lists
//! (`derive::LeaveOut`, #676), redrawing only the tiles it touches once when the change begins and
//! once when it is dropped (never while the value moves), so a smaller symbol does not show the old
//! one around it; a change kept is an edit, after which every tile is drawn again, as after any.
//! Until the tiles without the symbol arrive, the old picture stays; when the change is let go,
//! cancelled with Escape or undone, the overlay stays until the tiles with the symbol are shown, so
//! the symbol is never missing from the screen, nor drawn twice ([`crate::canvas::changed`]). Exports, the navigator, the start picture,
//! picking and the saved-map preview never leave anything out. Left for the second half of #676:
//! the right stacking under symbols on top, and layer opacity of the changed symbol (the overlay
//! still lies over everything else on the map, at full opacity, until the change is kept). A size
//! is also outlined by the transform box ([`crate::canvas::transform`]), both at the scale the
//! command will store, and that alone shows it for several symbols. A colour given to several
//! symbols (#786) is drawn on each, while they are fewer than
//! [`crate::canvas::changed::MAX_CHANGED`]; past that the map shows it once it is kept. A label has no drawing of its
//! own here: the box outlines a point label's letters at the size being changed (a curve label's
//! box only, #659), and the tiles draw it once it is kept, which the sheet says.
//!
//! **A move** (#783). While Select drags or nudges a selection holding at most
//! [`crate::canvas::changed::MAX_CHANGED`] − 1 placed symbols and names, each is such a change too: drawn
//! where the move carries it (the same drawing, only placed elsewhere, so it is not drawn again
//! as the pointer moves) while the tiles leave it out. The release's `object.move` puts it in the
//! newest view, where its overlay is then drawn until tiles that have it there are shown: the
//! symbol follows the pointer and stays where it is let go, never waiting at its old place.
//! Escape puts it back as it puts back a size. Names moved are drawn so too (#782), each by
//! `derive::labels_list`, as the map's tiles draw it, in map coordinates (only a name's move is;
//! its size and colour stay outlined, as below). An overlay is not clipped to the sheet, and a
//! moved name's halo lies over the letters of a name it is dragged across: the tiles clip and
//! order them once they have the move. The
//! overlay is placed from the move as the frame begins, so it trails the outlines by a frame; one
//! still on screen from an earlier change may be dropped for the moved ones past
//! [`crate::canvas::changed::MAX_CHANGED`] (its symbol then shows when its tiles come).
//!
//! **The scales are drawn whole, not over.** While a scale changes, the canvas draws its tiles
//! from the map with the candidate numbers ([`Candidate`]: the drawn map with only its
//! settings replaced, under a view id of its own) through its usual tile lane, off the frame:
//! symbols and names at their new sizes, in their own colours, opacity and stacking, and nothing
//! of the old drawing beneath. Only the newest candidate is drawn (a change cancels the lane's
//! batch for the one before), and the tiles shown stay until the next ones are all there. Hit
//! testing, outlines and object nodes stay with the stored map until the release. Escape, Undo,
//! the window losing focus and opening another map drop the candidate, and the stored view's
//! tiles are swapped back in the same way, in one frame.

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_derive::pack::{Colour, Role};
use fantasymapcraft_derive::{Budget, CancelToken, DisplayList, Item, NoProgress, ViewId, Work};
use fantasymapcraft_doc::label::{MAX_SIZE_SCALE, MIN_SIZE_SCALE};
use fantasymapcraft_doc::object::SCALE_ONE;
use fantasymapcraft_doc::{CoreLayer, LayerId, Map, Payload, Xform};
use fantasymapcraft_geom::GridRect;
use fantasymapcraft_tools::transform::{MAX_FACTOR, MIN_FACTOR, TurnScale};
use serde_json::json;

use super::Editor;
use crate::canvas::overlay::PlaceGhost;
use crate::i18n::{tr, trf};

/// A size being dragged or typed in Properties.
#[derive(Clone, Debug)]
pub(crate) struct Sizing {
    /// The objects it is for: the selection when it began.
    pub(crate) ids: Vec<ObjectId>,
    /// The size each had then ([`size_of`]).
    pub(crate) had: Vec<f64>,
    /// The size the one object is given; for several, a factor of their own sizes.
    pub(crate) value: f64,
    /// The view the objects were last found unchanged in.
    pub(crate) view: ViewId,
}

/// What a size being changed makes of the selected symbols, each about its own anchor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Resize {
    /// The one symbol's scale, as it will be stored.
    To(u32),
    /// Each symbol's scale times this.
    By(f64),
}

impl Sizing {
    /// The size the one object had; `None` for several.
    fn one(&self) -> Option<f64> {
        if let [had] = self.had.as_slice() { Some(*had) } else { None }
    }

    /// Whether it changes anything: a size typed as it is shown, to two decimals, does not.
    fn changes(&self) -> bool {
        (self.value / self.one().unwrap_or(1.0) - 1.0).abs() > 1e-4
    }

    /// The same change as the command will make it.
    pub(crate) fn resize(&self) -> Resize {
        match self.one().and_then(|_| stored_scale(self.value)) {
            Some(scale) => Resize::To(scale),
            None => Resize::By(self.value),
        }
    }
}

/// The scale `object.transform`'s `scale_to` stores for `size`: its rounding of that many times a
/// symbol's own size.
fn stored_scale(size: f64) -> Option<u32> {
    let own = Xform { x: 0, y: 0, rotation: 0, scale: SCALE_ONE, flip: false };
    Some(TurnScale::new(None, Some(size), None).ok()?.apply(&own).ok()?.scale)
}

/// A colour being picked or typed: one colour role of the selected symbols that paint with it.
#[derive(Clone, Debug)]
pub(crate) struct Colouring {
    /// The selection when it began.
    pub(crate) selected: Vec<ObjectId>,
    /// The selected symbols that have the role: those it is for.
    pub(crate) objects: Vec<ObjectId>,
    pub(crate) role: Role,
    /// The colour each of `objects` had it in when the change began, `None` for a role not painted.
    pub(crate) had: Vec<Option<Colour>>,
    pub(crate) colour: Colour,
    /// Typed, or moved in the picker: a picker only opened gives symbols of several colours none.
    pub(crate) chosen: bool,
    /// A swatch was clicked for symbols the look paints: they are to have the colour as their own, also where it is the same.
    pub(crate) asked: bool,
    /// Typed in the role's field rather than picked in its picker, which is open otherwise.
    pub(crate) typed: bool,
    /// Whether a road or river is among `objects`: those show the colour once it is kept.
    pub(crate) lines: bool,
    /// The view the symbols were last found unchanged in.
    pub(crate) view: ViewId,
}

impl Colouring {
    /// Whether it changes any symbol's colour.
    pub(crate) fn changes(&self) -> bool {
        self.chosen && (self.asked || self.had.iter().any(|had| *had != Some(self.colour)))
    }

    /// Whether the map shows it before it is kept: an overlay for each symbol, as a move has
    /// ([`Editor::moving_objects`]). A line has none.
    pub(crate) fn shows(&self) -> bool {
        !self.lines && self.objects.len() < crate::canvas::changed::MAX_CHANGED
    }
}

/// The map and symbol scales being dragged or typed in the Symbols sheet (D217): both numbers
/// as they stand now and as they stood when the change began (the map's effective map scale and
/// symbol scale), so a change made elsewhere meanwhile drops it (see the [module](self) docs).
/// One draft carries both controls: whichever the user drags, the release keeps both by one
/// command.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ScaleDraft {
    pub(crate) map_scale: f64,
    pub(crate) symbol_scale: f64,
    /// The symbol scale a new map of this kind and size has, which this one's is told beside.
    usual: f64,
    began_map: f64,
    began_symbol: f64,
    /// The view the scales were last found as they began in.
    view: ViewId,
}

impl ScaleDraft {
    pub(crate) fn new(map: &Map, view: ViewId) -> ScaleDraft {
        let (map_scale, symbol_scale) = (map.settings().map_scale(), map.settings().symbol_scale());
        ScaleDraft { map_scale, symbol_scale, usual: map.usual_symbol_scale(), began_map: map_scale, began_symbol: symbol_scale, view }
    }

    fn changes(&self) -> bool {
        (self.map_scale / self.began_map - 1.0).abs() > 1e-9 || (self.symbol_scale / self.began_symbol - 1.0).abs() > 1e-9
    }
}

/// A map the canvas's tiles are drawn from in place of the drawn map `of` view, under view `view`
/// (see the [module](self) docs): while a scale changes (D217), that map with the dragged numbers
/// in its settings; while land is proposed ([`super::propose`], R5 V8d), the map that would be made.
/// Made again only when the numbers, the proposal or the drawn view change.
#[derive(Clone)]
pub(crate) struct Candidate {
    pub(crate) map: Map,
    pub(crate) view: ViewId,
    pub(crate) of: ViewId,
    from: From,
}

impl Candidate {
    /// Whether it is the proposal of `ask`.
    pub(crate) fn proposes(&self, ask: &super::propose::Ask) -> bool {
        matches!(&self.from, From::Ask(a) if a == ask)
    }
}

/// What a candidate was made from.
#[derive(Clone, Debug, PartialEq)]
enum From {
    Scales(f64, f64),
    Ask(super::propose::Ask),
}

/// Where the candidates' view ids start, counting down: far from the session's, which count up
/// from 1, so a candidate's tiles are never taken for the stored view's.
const CANDIDATE_VIEWS: u64 = u64::MAX;

/// What a changed symbol's drawing was made from.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drafted {
    view: ViewId,
    object: ObjectId,
    colour: Option<(Role, Colour)>,
    scale: Option<u32>,
}

/// A symbol drawn as changed, and its anchor (map units); no ghost when it cannot be drawn alone.
pub(crate) struct Drawing {
    of: Drafted,
    /// The layer node holding the symbol in `of`'s view, if it is shown: looked for once a view,
    /// since it walks the map's layers, not at every step of a drag.
    home: Option<LayerId>,
    /// The map-space rectangle the stored symbol covers in `of`'s view, looked up once a view so
    /// leaving it out or putting it back redraws only the tiles it touches (#676).
    pub(crate) stored: Option<GridRect>,
    pub(crate) ghost: Option<(PlaceGhost, [f64; 2])>,
    /// The opacity it is drawn at (#676): its layer's and groups', and the dimming's when its
    /// core layer is not the active one (R5 V3h); worked out each frame.
    pub(crate) opacity: f32,
    /// How far the selection's move carries it (map units; #783), each frame: drawn there, the
    /// drawing itself unchanged.
    pub(crate) by: [f64; 2],
}

/// A placed symbol's or a label's size, 1 being its own, with the least and the most it may be;
/// `None` for anything else, and for a fill's deleted symbol.
pub(crate) fn size_of(map: &Map, id: ObjectId) -> Option<(f64, f64, f64)> {
    match map.object(id)?.payload() {
        Payload::Instance { placement, .. } if placement.tombstone => None,
        Payload::Instance { xform, .. } => Some((f64::from(xform.scale) / f64::from(SCALE_ONE), MIN_FACTOR, MAX_FACTOR)),
        Payload::Label(l) => Some((l.overrides.size_scale.unwrap_or(1.0), MIN_SIZE_SCALE, MAX_SIZE_SCALE)),
        _ => None,
    }
}

impl Editor {
    /// Keeps the size being changed, if there is one: one `object.transform`, one undo step, for
    /// the objects it was begun on, whatever is selected now. Whether nothing was refused.
    fn commit_size(&mut self) -> bool {
        let Some(s) = self.props.sizing.take().filter(Sizing::changes) else { return true };
        let shown = crate::panels::form::percent_whole(s.value);
        let (params, said) = match s.one() {
            Some(_) => (json!({"scale_to": s.value}), trf("Size is now {size} of its usual size.", &[("size", &shown)])),
            None => (
                json!({"scale_by": s.value}),
                trf("{n} selected objects are {factor} of the size they had.", &[("factor", &shown), ("n", &crate::i18n::integer(s.ids.len() as u64))]),
            ),
        };
        let kept = self.edit_many("object.transform", &s.ids, &params);
        if kept {
            self.say_edit(said);
        }
        kept
    }

    /// Keeps the map and symbol scales being dragged or typed, if they change anything: one
    /// `map.set_scale` with both numbers, one undo step (fills re-space in it, as the command
    /// does). Whether nothing was refused.
    fn commit_scaling(&mut self) -> bool {
        use crate::panels::library::Scale;
        let Some(d) = self.props.scaling.take().filter(ScaleDraft::changes) else { return true };
        let kept = self.edit("map.set_scale", json!({"map_scale": d.map_scale, "symbol_scale": d.symbol_scale})).is_some();
        if kept {
            self.say_edit(trf(
                "Map scale is now {map}, symbol scale {symbol}.",
                &[("map", &Scale::MAP.shown(d.map_scale)), ("symbol", &Scale::symbol(d.usual).shown(d.symbol_scale))],
            ));
        }
        kept
    }

    /// Keeps the colour being picked or typed, if there is one, closing its picker: one
    /// `object.restyle`, one undo step, for the symbols it was begun on. Whether nothing was refused.
    fn commit_coloured(&mut self) -> bool {
        let Some(c) = self.props.colouring.take() else { return true };
        let kept = !c.changes() || self.restyle(&c.objects, c.role, Some(c.colour));
        if !kept || !c.changes() {
            self.load_colours(&c.selected);
        }
        kept
    }

    /// Drops a change whose objects something else changed since it began (see the [module](self)
    /// docs), and says so: kept, it would undo that, or be refused. Looks only when the map has
    /// changed.
    pub(crate) fn check_drafts(&mut self) {
        let (Some(map), view) = self.session.view() else { return };
        let locked = |ids: &[ObjectId]| {
            let standing = super::actions::standing(map, ids);
            ids.iter().any(|id| standing.get(id).is_none_or(|(locked, hidden)| *locked || *hidden))
        };
        let width_stale = self.props.widening.as_ref().is_some_and(|w| w.view != view && (!w.stands(map) || locked(&w.ids)));
        let size = self.props.sizing.as_ref().filter(|s| s.view != view);
        let size_stale = size.is_some_and(|s| !s.ids.iter().map(|id| size_of(map, *id).map(|s| s.0)).eq(s.had.iter().map(|h| Some(*h))) || locked(&s.ids));
        let colour = self.props.colouring.as_ref().filter(|c| c.view != view);
        let colour_stale = colour.is_some_and(|c| {
            let recoloured = |(id, had): (&ObjectId, &Option<Colour>)| {
                let role = self.symbol_colours(*id).and_then(|roles| roles.into_iter().find(|r| r.role == c.role));
                role.is_none_or(|r| crate::panels::colours::shown(&r) != *had)
            };
            c.objects.iter().zip(&c.had).any(recoloured) || locked(&c.objects)
        });
        if let Some(s) = &mut self.props.sizing {
            s.view = view;
        }
        if let Some(w) = &mut self.props.widening {
            w.view = view;
        }
        if let Some(c) = &mut self.props.colouring {
            c.view = view;
        }
        let scaling = self.props.scaling.filter(|d| d.view != view);
        let scaling_stale = scaling.is_some_and(|d| (map.settings().map_scale(), map.settings().symbol_scale()) != (d.began_map, d.began_symbol));
        if let Some(d) = &mut self.props.scaling {
            d.view = view;
        }
        // Said once, with why: the canvas would say next that a locked or deleted object left the
        // selection, in its place.
        self.props.acted |= size_stale || width_stale || colour_stale || scaling_stale;
        if scaling_stale {
            self.props.scaling = None;
            self.props.scale_dropped = true;
            self.warn(tr("The map and symbol scales were put back: they were changed meanwhile."));
        }
        if width_stale {
            self.props.widening = None;
            self.props.width_dropped = true;
            self.warn(tr("The width was put back: what it was for was changed, locked or deleted meanwhile."));
        }
        if size_stale {
            self.props.sizing = None;
            self.props.size_dropped = true;
            self.warn(tr("The size was put back: what it was for was resized, locked or deleted meanwhile."));
        }
        if colour_stale && let Some(c) = self.props.colouring.take() {
            self.load_colours(&c.selected);
            self.warn(tr("The colour was put back: what it was for was recoloured, locked or deleted meanwhile."));
        }
    }

    /// Keeps what Properties is showing on the map but has not sent yet: when its control lets go,
    /// and before a command that would otherwise act on the map without it (a save, a duplicate).
    /// Whether nothing was refused.
    pub(crate) fn settle_drafts(&mut self) -> bool {
        self.props.left = false;
        self.check_drafts();
        let size = self.commit_size();
        let width = self.commit_width();
        let coloured = self.commit_coloured();
        coloured && size && width && self.commit_scaling()
    }

    /// Drops what Properties is showing on the map but has not sent, closing the colour picker;
    /// whether that changed anything on the map.
    pub(crate) fn drop_drafts(&mut self) -> bool {
        self.props.left = false;
        let colouring = self.props.colouring.take();
        if let Some(c) = &colouring {
            // The keyboard goes back to, or stays on, the role's field, which shows the old colour
            // again (left with the dropped one, it would send it).
            self.props.focus_colour = Some(c.role);
            self.load_colours(&c.selected);
        }
        let widening = self.props.widening.take();
        self.props.width_dropped |= widening.is_some();
        self.props.sizing.take().is_some_and(|s| s.changes()) | widening.is_some() | colouring.is_some_and(|c| c.changes()) | self.drop_scaling()
    }

    /// The control showing a change was left: the change is kept now, or, left by a press on the
    /// map, once that press is a click or a drag ([`Self::settle_left`]). Kept at the press, it
    /// would change the map under the click, which then selects nothing while the canvas finds the
    /// objects of the changed map.
    pub(crate) fn leave_drafts(&mut self, ctx: &egui::Context) {
        let map = self.canvas.screen_rect();
        let pressed = ctx.input(|i| if i.pointer.any_down() || i.pointer.any_released() { i.pointer.interact_pos() } else { None });
        if pressed.is_some_and(|p| map.contains(p)) {
            self.props.left = true;
        } else {
            self.settle_drafts();
        }
    }

    /// After the canvas has read the pointer: keeps a change left by a press on the map.
    pub(crate) fn settle_left(&mut self, ctx: &egui::Context) {
        if self.props.left && ctx.input(|i| !i.pointer.any_down() || i.pointer.is_decidedly_dragging()) {
            self.settle_drafts();
        }
    }

    /// Whether Properties shows a change on the map that it has not sent.
    pub(crate) fn has_drafts(&self) -> bool {
        self.props.sizing.is_some() || self.props.widening.is_some() || self.props.colouring.is_some() || self.props.scaling.is_some()
    }

    /// Whether an undo now puts such a change back ([`Self::drop_drafts`]).
    pub(crate) fn drafts_change(&self) -> bool {
        let p = &self.props;
        p.sizing.as_ref().is_some_and(|s| s.changes())
            || p.widening.is_some()
            || p.colouring.as_ref().is_some_and(|c| c.changes())
            || p.scaling.as_ref().is_some_and(|s| s.changes())
    }

    /// Brings the changed symbols' drawings and the canvas's left-out set up to date (#651, #676):
    /// while a change lasts and its overlay can draw the symbol, the canvas leaves it out of its
    /// tile lists; once the change is kept, cancelled with Escape or undone, the tiles stop leaving
    /// it out and the overlay stays, drawn as the newest map has it, until the canvas shows tiles
    /// that have it ([`crate::canvas::changed`]). Another symbol's change may begin meanwhile: each
    /// has its own overlay. Drawn only, never committed; no command runs.
    pub(crate) fn update_draft_drawing(&mut self) {
        let colour = self.props.colouring.clone().filter(Colouring::shows);
        let coloured = |object| colour.as_ref().filter(|c| c.changes() && c.objects.contains(&object)).map(|c| (c.role, c.colour));
        let size = self.props.sizing.as_ref().and_then(|s| match s.resize() {
            Resize::To(scale) => Some((*s.ids.first()?, scale)),
            Resize::By(_) => None,
        });
        let active = match &colour {
            Some(c) => c.objects.clone(),
            None => size.map(|s| s.0).into_iter().collect(),
        };
        let moving = self.moving_objects();
        let (view, drawn_view) = (self.session.view().1, self.session.drawn_view().1);
        let dim = self.dim();
        let mut changed = std::mem::take(&mut self.canvas.changed);
        for &object in &active {
            changed.begin(object);
        }
        for &object in moving.as_ref().map_or(&[][..], |(ids, _)| ids) {
            changed.begin(object);
        }
        changed.each(|object, drawing| {
            let by = moving.as_ref().filter(|(ids, _)| ids.contains(&object)).map(|(_, by)| *by);
            let of = Drafted { view, object, colour: coloured(object), scale: size.filter(|s| s.0 == object).map(|s| s.1) };
            if drawing.as_ref().is_none_or(|d| d.of != of) {
                let known = drawing.as_ref().filter(|d| d.of.view == of.view);
                let home = known.map_or_else(|| self.shown_in(object), |d| d.home);
                let stored = known.map_or_else(|| home.and_then(|node| self.stored_bounds(object, node)), |d| d.stored);
                *drawing = Some(Drawing { of, home, stored, ghost: home.and_then(|node| self.draw_changed(of, node)), opacity: 1.0, by: [0.0; 2] });
            }
            if let Some(d) = drawing.as_mut() {
                d.opacity = self.drawn_opacity(d.home, dim);
                d.by = by.unwrap_or([0.0; 2]);
            }
            // A change over is kept on screen only while there is something to draw (the symbol is
            // not hidden or deleted), and may go once the canvas draws the map it is in.
            (active.contains(&object) || by.is_some(), drawn_view == view)
        });
        self.canvas.changed = changed;
        // Set before the canvas draws, so the tiles a change's end touches are stale this frame.
        self.canvas.set_leave_out(self.canvas.changed.left_out(&self.canvas));
    }

    /// Brings the rooms being moved up to date where they are seen going ([`crate::canvas::lift`]).
    pub(crate) fn update_lift(&mut self) {
        let Some((what, by)) = self.canvas.select.moving_by().filter(|(what, _)| !what.rooms.is_empty()) else {
            self.canvas.lift.take_if(|l| !l.made);
            self.canvas.lift_failed = None;
            return;
        };
        let contents = !self.canvas.select.settings.leave_contents;
        let key = (self.session.view().1, what.rooms, contents);
        let (session, select) = (&self.session, &self.canvas.select);
        crate::canvas::lift::bring(&mut self.canvas.lift, &mut self.canvas.lift_failed, key, |key| {
            let lifted = fantasymapcraft_tools::room_carry::lifted(session.view().0?, &key.1, contents)?;
            // Of what stands in the rooms something may reach far past them.
            let along: Vec<ObjectId> = lifted.along.iter().copied().collect();
            let reach = select.box_round(&along);
            crate::canvas::lift::Lift::of(key, &lifted, (&what.ids, reach), session.look()?, session.packs(), session.fonts().ok()?)
        });
        if let Some(lift) = &mut self.canvas.lift {
            lift.by = by;
        }
    }

    /// Brings the map the canvas draws its tiles from up to date with the land proposed or the
    /// scales being changed ([`Candidate`]): none while nothing changes.
    pub(crate) fn update_candidate(&mut self) {
        let (Some(map), view) = self.session.drawn_view() else {
            self.canvas.candidate = None;
            return;
        };
        if let Some((ask, made)) = self.proposals.made().filter(|(ask, _)| ask.view == view) {
            if self.canvas.candidate.as_ref().is_none_or(|c| c.from != From::Ask(ask.clone())) {
                self.canvas.candidates = self.canvas.candidates.wrapping_add(1);
                let (map, from) = (made.map.clone(), From::Ask(ask.clone()));
                self.canvas.candidate = Some(Candidate { map, view: ViewId(CANDIDATE_VIEWS - self.canvas.candidates), of: view, from });
            }
            return;
        }
        let Some(draft) = self.props.scaling.filter(ScaleDraft::changes) else {
            self.canvas.candidate = None;
            return;
        };
        let from = From::Scales(draft.map_scale, draft.symbol_scale);
        if self.canvas.candidate.as_ref().is_some_and(|c| c.of == view && c.from == from) {
            return;
        }
        let mut settings = map.settings().clone();
        settings.map_scale = Some(draft.map_scale);
        settings.symbol_scale = Some(draft.symbol_scale);
        // Out of range only if the stored map changed under the draft; the check drops it then.
        self.canvas.candidate = map.with_settings(settings).ok().map(|map| {
            self.canvas.candidates = self.canvas.candidates.wrapping_add(1);
            Candidate { map, view: ViewId(CANDIDATE_VIEWS - self.canvas.candidates), of: view, from }
        });
    }

    /// Ends a scale change without keeping it (the window lost focus, another map opens): the
    /// map's own tiles come back. Whether there was one to drop.
    pub(crate) fn drop_scaling(&mut self) -> bool {
        self.canvas.candidate = None;
        let dropped = self.props.scaling.take();
        self.props.scale_dropped |= dropped.is_some();
        dropped.is_some_and(|d| d.changes())
    }

    /// Whether the canvas draws tiles from an uncommitted scale, land or text proposal.
    #[doc(hidden)]
    pub fn candidate_drawn(&self) -> bool {
        self.canvas.candidate.as_ref().is_some_and(|c| self.canvas.shown_view() == Some(c.view))
    }

    /// The layer node holding `object`, unless the map hides it: what is hidden stays hidden.
    fn shown_in(&self, object: ObjectId) -> Option<LayerId> {
        let map = self.session.view().0?;
        let holding = |core: &CoreLayer| core.nodes.iter().find(|n| n.objects().contains(&object)).map(|n| (super::actions::shown(core, n), n.id));
        map.layers().iter().find_map(holding).and_then(|(shown, id)| shown.then_some(id))
    }

    /// The map-space rectangle `object` covers as stored in the newest view (in layer node `node`):
    /// what the map's tiles draw for it, so leaving it out or putting it back only redraws the
    /// tiles it meets (#676).
    fn stored_bounds(&self, object: ObjectId, node: LayerId) -> Option<GridRect> {
        let map = self.session.view().0?;
        if let Payload::Label(_) = map.object(object)?.payload() {
            return self.name_alone(object).map(|(_, covers)| covers);
        }
        let Payload::Instance { choice, xform, placement, .. } = map.object(object)?.payload() else { return None };
        if placement.tombstone {
            return None;
        }
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let scale = map.effective_scale(node, false);
        let (_, covers) =
            fantasymapcraft_derive::instance_list(self.session.packs(), self.session.look()?, Some(map), choice, xform, scale, &mut work).ok()??;
        Some(covers)
    }

    /// The symbol `of` names, in the layer node `node`, drawn on its own with the change, its anchor
    /// at the map's origin.
    fn draw_changed(&self, of: Drafted, node: LayerId) -> Option<(PlaceGhost, [f64; 2])> {
        let map = self.session.view().0?;
        // A name is drawn alone only as it is (moved, #782): a size or colour being changed is
        // outlined by the transform box, and the tiles draw it once it is kept.
        if let Payload::Label(_) = map.object(of.object)?.payload() {
            let (list, covers) = self.name_alone(of.object).filter(|_| of.colour.is_none() && of.scale.is_none())?;
            return Some((PlaceGhost { list, covers }, [0.0, 0.0]));
        }
        let Payload::Instance { choice, xform, .. } = map.object(of.object)?.payload() else { return None };
        let mut colours: Vec<(Role, Colour)> = self.symbol_colours(of.object)?.iter().filter_map(|r| Some((r.role, r.own?))).collect();
        if let Some((role, colour)) = of.colour {
            let sides = self.shaded_sides(choice, &map.object(of.object)?.content().style, role, Some(colour));
            for (role, colour) in std::iter::once((role, Some(colour))).chain(sides) {
                colours.retain(|(r, _)| *r != role);
                colours.extend(colour.map(|c| (role, c)));
            }
        }
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let scale = map.effective_scale(node, false);
        let at_origin = Xform { x: 0, y: 0, scale: of.scale.unwrap_or(xform.scale), ..*xform };
        let (list, covers) =
            fantasymapcraft_derive::instance_list(self.session.packs(), self.session.look()?, Some(map), choice, &at_origin, scale, &mut work).ok()??;
        let items = list.items().iter().map(|item| match item {
            Item::Instance { symbol, xform, paints } => {
                let paints = paints.with_colours(&colours).map_or_else(|_| paints.clone(), std::sync::Arc::new);
                Item::Instance { symbol: *symbol, xform: *xform, paints }
            }
            other => other.clone(),
        });
        let list = DisplayList::new(items.collect(), list.defs().clone(), list.view_id(), list.lod()).ok()?;
        Some((PlaceGhost { list, covers }, crate::panels::properties::anchor_mu(map, of.object)?))
    }

    /// The placed symbols and names the selection's drag or nudge moves, and by how much (map
    /// units), when they are few enough for an overlay each beside a Properties change (#783,
    /// #782): drawn where the move carries them while the tiles leave them out, so each follows
    /// the pointer and, once let go, is never drawn at its old place nor missing while the tiles
    /// catch up.
    fn moving_objects(&self) -> Option<(Vec<ObjectId>, [f64; 2])> {
        let (what, by) = self.canvas.select.moving_by()?;
        let ids = what.ids;
        let map = self.session.view().0?;
        let symbol = |id: &ObjectId| match map.object(*id).map(|o| o.payload()) {
            Some(Payload::Instance { placement, .. }) => !placement.tombstone,
            Some(Payload::Label(_)) => true,
            _ => false,
        };
        let max = crate::canvas::changed::MAX_CHANGED;
        let ids: Vec<ObjectId> = ids.into_iter().filter(symbol).take(max).collect();
        (!ids.is_empty() && ids.len() < max).then_some((ids, by))
    }

    /// Name `object` of the newest view drawn on its own, as the map's tiles draw it
    /// (`derive::labels_list`), in map coordinates, with what it covers; `None` when it is not
    /// drawn (hidden, or its style or faces missing).
    fn name_alone(&self, object: ObjectId) -> Option<(DisplayList, GridRect)> {
        let (map, id) = self.session.view();
        let view = fantasymapcraft_derive::View {
            id,
            map: map?,
            packs: self.session.packs(),
            fonts: self.session.fonts().ok()?,
            workers: &fantasymapcraft_derive::InOrder,
        };
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        fantasymapcraft_derive::labels_list(view, self.session.look()?, &[object], &mut work).ok()?
    }

    /// The opacity a symbol in user layer `home` is drawn at on the canvas: the opacities of the
    /// layer and the groups it is in, multiplied, and `dim`'s factor for its core layer. The map
    /// composes a layer whole, so over another object of the same translucent layer the overlay
    /// is a little darker than the map will be once let go.
    fn drawn_opacity(&self, home: Option<LayerId>, dim: Option<crate::canvas::Dim>) -> f32 {
        let Some((map, home)) = self.session.view().0.zip(home) else { return 1.0 };
        let Some(core) = map.layers().iter().find(|c| c.node(home).is_some()) else { return 1.0 };
        let full = f64::from(fantasymapcraft_doc::layer::FULL_OPACITY);
        let mut opacity = 1.0;
        let mut at = core.node(home);
        for _ in 0..=fantasymapcraft_doc::layer::MAX_GROUP_DEPTH {
            let Some(node) = at else { break };
            opacity *= f64::from(node.opacity) / full;
            at = node.parent.and_then(|id| core.node(id));
        }
        if let Some(f) = dim.and_then(|d| d.factor(core.kind)) {
            opacity *= f.get();
        }
        opacity as f32
    }

    /// Tests: the opacity the symbol changed last is drawn at over the map.
    #[doc(hidden)]
    pub fn draft_opacity(&self) -> Option<f32> {
        self.canvas.changed.drawn_opacity()
    }

    /// The symbol changed last as the canvas draws it over the map (tests).
    #[doc(hidden)]
    pub fn draft_drawing(&self) -> Option<&PlaceGhost> {
        self.canvas.changed.drawn().last().map(|(_, g)| g)
    }

    /// Where the symbol changed last is drawn over the map: its anchor, carried by a move (map
    /// units; tests).
    #[doc(hidden)]
    pub fn draft_drawn_at(&self) -> Option<[f64; 2]> {
        self.canvas.changed.drawn_at()
    }

    /// The symbols the canvas draws over the map, as changed or until its tiles have them again
    /// (tests).
    #[doc(hidden)]
    pub fn drafts_drawn(&self) -> Vec<ObjectId> {
        self.canvas.changed.drawn().map(|(id, _)| id).collect()
    }
}
