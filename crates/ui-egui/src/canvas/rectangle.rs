//! A rectangle drawn on a Battle map from corner to corner (D334, D339): a press, a drag and its release, shown with its size in cells
//! while it goes; a press let go where it began places one corner, as Space at the keyboard's cursor does, and the next is the other.
//! Both corners stand where [`steps::Snapper`] puts them; Shift makes a square.

use egui::{Pos2, Rect, Stroke, Ui, Vec2};

use super::overlay::OnScreen;
use super::steps::{Snapper, size_words};
use super::{Canvas, Events};
use crate::i18n::tr;
use crate::theme::Tokens;

/// A press with a tool that draws rectangles, until it is let go.
#[derive(Clone, Copy, Debug)]
pub(super) struct RectDrag {
    /// Where it began, on screen and on the map.
    origin: Pos2,
    from: [f64; 2],
    /// Where it is now.
    to: [f64; 2],
    /// Whether it went far enough to be a drag, not a click.
    far: bool,
}

impl RectDrag {
    /// Where it goes from and to, once it is a drag.
    pub(super) fn ends(self) -> Option<([f64; 2], [f64; 2])> {
        self.far.then_some((self.from, self.to))
    }
}

/// How far a press goes before it draws a rectangle, in screen points.
const FAR_PT: f32 = 6.0;

impl Canvas {
    /// The pointer with a tool that draws rectangles by a snapper, and the corner of one that waits for the other (none: the drag, if any,
    /// goes with its tool). `escape` and `pan` end a drag; whether Escape did, so that the tool stays in hand.
    pub(super) fn rect_pointer(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        on: &OnScreen,
        tool: Option<(Snapper, Option<[f64; 2]>)>,
        (escape, pan): (bool, bool),
        events: &mut Events,
    ) -> bool {
        let Some((snapper, waiting)) = tool else {
            self.rect_drag = None;
            return false;
        };
        let pressed = ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, .. } => Some(*pos),
                _ => None,
            })
        });
        if let Some(origin) = pressed.filter(|_| response.hovered() && !pan && !self.swallow) {
            let from = on.map(origin);
            self.rect_drag = Some(RectDrag { origin, from, to: from, far: false });
        }
        let Some(mut drag) = self.rect_drag else { return false };
        // The release may be past the window, or the window may lose it.
        let (down, at, lost) = ui.input(|i| (i.pointer.primary_down(), i.pointer.latest_pos(), !i.focused || i.pointer.middle_down()));
        if escape || pan || lost {
            self.rect_drag = None;
            if drag.far {
                events.said.push(tr("Drag cancelled.").to_owned());
            }
            return escape && drag.far;
        }
        if let Some(at) = at {
            drag.to = on.map(at);
            drag.far |= at.distance(drag.origin) > FAR_PT;
        }
        self.rect_drag = down.then_some(drag);
        if !down {
            // A click with one corner placed is the other, by the same reckoning as is shown.
            match drag.ends().or(waiting.map(|corner| (corner, drag.from))) {
                Some((from, to)) => events.rect = Some(snapper.corners(from, to, ui.input(|i| i.modifiers.shift))),
                None => events.point = Some(drag.from),
            }
        }
        false
    }

    /// The opening of `aim` as it would be put: its gap in the wall, and an arrow to the side it faces, long enough on any zoom to
    /// be seen past the pointer.
    pub(super) fn draw_opening(&self, painter: &egui::Painter, t: &Tokens, canvas: Rect, snapper: Snapper, aim: &super::steps::OpeningAim) {
        let cell = snapper.side as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64;
        let half = cell * fantasymapcraft_battle::stored::WALL_SUBS as f64 / fantasymapcraft_battle::SUB as f64 / 2.0;
        // `u` along the wall from the opening's middle, `v` across it towards the side it faces.
        let at = |u: f64, v: f64| self.to_screen(canvas, [0, 1].map(|k| aim.middle[k] + aim.along[k] * u + aim.faces[k] * v));
        let w = aim.width / 2.0;
        let gap = vec![at(-w, -half), at(w, -half), at(w, half), at(-w, half)];
        // The canvas's points in map units.
        let pt = 1.0 / f64::from((at(0.0, cell) - at(0.0, 0.0)).length() / cell as f32).max(f64::MIN_POSITIVE);
        let (head, wide, shaft) = ((cell * 0.3).max(13.0 * pt), (cell * 0.2).max(8.0 * pt), 2.0 * pt);
        let tip = (half + cell * 0.55).max(44.0 * pt);
        let neck = tip - head;
        let arrow = vec![at(-wide, neck), at(wide, neck), at(0.0, tip)];
        let shaft = vec![at(-shaft, half), at(shaft, half), at(shaft, neck), at(-shaft, neck)];
        for (points, fill) in [(gap, t.marker.gamma_multiply(0.25)), (shaft, t.marker), (arrow, t.marker)] {
            painter.add(egui::Shape::closed_line(points.clone(), Stroke::new(4.0, t.raised)));
            painter.add(egui::Shape::convex_polygon(points, fill, Stroke::new(2.0, t.marker)));
        }
    }

    /// The rectangle between `ends` as it would be drawn, with its size beside the corner it goes to.
    pub(super) fn draw_rect(&self, painter: &egui::Painter, t: &Tokens, canvas: Rect, snapper: Snapper, ends: [[f64; 2]; 2]) {
        let [a, b] = ends.map(|p| self.to_screen(canvas, p));
        let shown = Rect::from_two_pos(a, b);
        painter.rect_filled(shown, 0.0, t.marker.gamma_multiply(0.12));
        painter.rect_stroke(shown, 0.0, Stroke::new(4.0, t.raised), egui::StrokeKind::Middle);
        painter.rect_stroke(shown, 0.0, Stroke::new(2.0, t.marker), egui::StrokeKind::Middle);
        let words = painter.layout_no_wrap(size_words(snapper.cells(ends)), egui::TextStyle::Body.resolve(&painter.ctx().global_style()), t.text);
        let room = words.size() + Vec2::new(12.0, 6.0);
        // Outside the corner the pointer is at, and on the canvas.
        let way = Vec2::new(if b.x < a.x { -1.0 } else { 1.0 }, if b.y < a.y { -1.0 } else { 1.0 });
        let middle = b + way * (room / 2.0 + Vec2::splat(12.0));
        let inside = canvas.shrink(4.0);
        let (low, high) = (inside.min + room / 2.0, inside.max - room / 2.0);
        let middle = Pos2::new(middle.x.clamp(low.x, high.x.max(low.x)), middle.y.clamp(low.y, high.y.max(low.y)));
        let label = Rect::from_center_size(middle, room);
        painter.rect(label, t.r(), t.raised, Stroke::new(1.0, t.marker), egui::StrokeKind::Inside);
        painter.galley(label.center() - words.size() / 2.0, words, t.text);
    }
}
