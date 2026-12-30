//! What a virtual tabletop will see, drawn over the map while the Export sheet offers that file (R7 B9): the walls that
//! block sight as solid lines, a shut door as a bar with an end each side, a way one sees through as dashes, and a ring
//! round each wall end light goes round, two where it stops just short of another wall. The marks differ in shape as
//! well as colour (rule 21), and the sheet says the same in words.

use std::sync::Arc;

use egui::{Color32, Painter, Pos2, Rect, Stroke};
use fantasymapcraft_base::Message;
use fantasymapcraft_battle::sight::Sight;
use fantasymapcraft_engine::tools::export::vtt;
use fantasymapcraft_geom::GridRect;

use super::overlay::{OnScreen, dashes};
use crate::theme::Tokens;

/// What it was worked out from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Key {
    pub view: fantasymapcraft_derive::ViewId,
    pub secret_doors: bool,
    /// `x0, y0, x1, y1` in map units, or why the crop typed is none; the whole map when `None`.
    pub crop: Option<Result<[f64; 4], &'static str>>,
}

/// What will be seen in the area written, and what is said of it.
#[derive(Debug)]
pub(crate) struct Told {
    pub area: GridRect,
    pub sight: Sight,
    pub warnings: Vec<Message>,
}

/// What will be seen, or why it cannot be worked out.
#[derive(Debug)]
pub(crate) struct Seen {
    pub key: Key,
    pub of: Result<Told, Message>,
}

/// The most dashes drawn a frame.
const MAX_DASHES: usize = 20_000;

/// Draws `seen` over the map.
pub(super) fn draw(painter: &Painter, t: &Tokens, on: &OnScreen, seen: &Arc<Seen>) {
    let Ok(Told { area, sight, .. }) = &seen.of else { return };
    let clip = on.rect.expand(8.0);
    let near = |a: Pos2, b: Pos2| clip.intersects(Rect::from_two_pos(a, b).expand(1.0));
    let line = |a: Pos2, b: Pos2, wide: f32, colour: Color32| {
        painter.line_segment([a, b], Stroke::new(wide + 3.0, t.raised));
        painter.line_segment([a, b], Stroke::new(wide, colour));
    };
    painter.rect_stroke(Rect::from_two_pos(on.grid(area.min()), on.grid(area.max())), 0.0, Stroke::new(1.0, t.marker), egui::StrokeKind::Outside);
    for &(_, a, b) in &sight.walls {
        let (a, b) = (on.grid(a), on.grid(b));
        if near(a, b) {
            line(a, b, 3.0, t.accent);
        }
    }
    for &[a, b] in sight.rock.iter().flat_map(|l| l.array_windows()) {
        let (a, b) = (on.grid(a), on.grid(b));
        if near(a, b) {
            line(a, b, 3.0, t.accent);
        }
    }
    let mut left = MAX_DASHES;
    for w in &sight.ways {
        let (a, b) = (on.grid(w.ends.0), on.grid(w.ends.1));
        if !near(a, b) {
            continue;
        }
        if vtt::closed(w.kind, w.state) {
            line(a, b, 5.0, t.marker);
        } else {
            let mut cut = Vec::new();
            dashes(&[a, b], clip, 4.0, 4.0, &mut left, &mut cut);
            for [p, q] in cut {
                line(p, q, 2.0, t.marker);
            }
        }
        let side = (b - a).normalized().rot90() * 7.0;
        for end in [a, b] {
            line(end - side, end + side, 1.5, t.marker);
        }
    }
    for l in &sight.loose {
        let at = on.grid(l.at);
        if clip.contains(at) {
            let ring = |r: f32| {
                painter.circle_stroke(at, r, Stroke::new(4.0, t.raised));
                painter.circle_stroke(at, r, Stroke::new(2.0, t.danger));
            };
            ring(8.0);
            if l.near.is_some() {
                ring(13.0);
            }
        }
    }
}
