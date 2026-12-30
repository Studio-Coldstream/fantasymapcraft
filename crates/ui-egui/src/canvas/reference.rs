//! The reference picture on the canvas (R5 RI, UX §23): a picture laid on the map to trace, drawn
//! over the map at its own opacity and never exported (no derivation reads it, so no tile, list or
//! navigator holds it).
//!
//! - **Reading.** The picture's file is read once, on a thread of its own, and kept as a texture
//!   of at most [`MOST_SIDE`] pixels a side and smaller copies of it, in all at most a quarter of
//!   the canvas's allowance; their bytes are counted with the canvas's caches. A file that cannot be
//!   shown says why in the Reference sheet.
//! - **The Reference tool** (its sheet open, the picture shown and not locked): a drag from the
//!   picture moves it, from a corner resizes it about its middle, from the round handle above it
//!   turns it (Shift: in [`TURN_STEP`] steps). With the map focused, the arrows move it one screen
//!   point (Shift: ten), R and Shift R turn it, + and − resize it, as the transform box's keys do.
//!   What is dragged or held is drawn and sent as one `paper.adjust_reference` when it is let go;
//!   Escape drops it.

use egui::{Color32, ColorImage, Context, CursorIcon, Mesh, Painter, Pos2, Rect, Sense, TextureHandle, TextureOptions, Ui, UiBuilder};
use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Message, ObjectId};
use fantasymapcraft_derive::Pixels;
use fantasymapcraft_doc::object::ROTATION_STEPS;
use fantasymapcraft_doc::reference::PICTURE_WIDTH_MU;
use fantasymapcraft_doc::{ReferencePicture, ReferencePlace};
use fantasymapcraft_render::picture::{Most, PictureError, decode, has_private_data};
use fantasymapcraft_tools::interact::overlay::{Handle, HandleId, HandleKind, HandleState, Overlay, Shape, Style, Tag};

use super::overlay::{self, OnScreen};
use super::transform::{TURN_STEP, carry, grid, mu, turns_of};
use crate::i18n::{message, tr, trf};
use crate::jobs::Worker;

/// The longest side the picture's texture has, in pixels.
pub const MOST_SIDE: u32 = 4096;
/// Its smallest copy is at most this many pixels a side.
const LEAST_SIDE: usize = 128;
/// What reading a file holds at most for each of its pixels: a progressive JPEG's coefficients (6
/// bytes), its rows (3) and the picture (4), then the copies in place of the first two.
const READING_BYTES_PER_PIXEL: u64 = 13;
/// What looking for private data in a file holds at most beside twice the file: its colour profile,
/// unpacked and cleaned.
const LOOKING_BYTES: u64 = 9 << 20;
/// How far above the picture its turning handle stands, in screen points.
const STEM_PT: f64 = 28.0;
/// The turning handle among the handles; 0 to 3 are the corners, clockwise from the top left.
const TURN: u32 = 4;
/// How many times a press of + makes the picture bigger.
const SIZE_STEP: f64 = 1.05;

/// What a change did to the picture's place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Moved,
    Sized,
    Turned,
    /// More than one of them, by keys held together.
    Placed,
}

/// A change let go: the place to store.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Commit {
    pub place: ReferencePlace,
    pub what: What,
}

/// Where a drag took the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grab {
    Body,
    Corner(u32),
    Turn,
}

/// A change under way: the picture it is of, the place it began from, the place it has come to and, for a drag, what is
/// held and where it was pressed (map units).
#[derive(Clone, Copy, Debug)]
struct Change {
    of: [u8; 32],
    from: ReferencePlace,
    to: ReferencePlace,
    what: What,
    drag: Option<(Grab, [f64; 2])>,
}

/// The file as the canvas has it.
enum Texture {
    /// The largest first.
    Ready(Vec<TextureHandle>),
    Failed(String),
}

/// A file being read, on a thread that ends by itself: the picture's hash, and what reading it
/// holds at most.
struct Reading {
    of: [u8; 32],
    /// The picture, and whether its file holds private data.
    worker: Worker<(Result<Vec<ColorImage>, String>, bool)>,
    bytes: u64,
}

/// The reference picture's state on the canvas (see the [module](self) docs).
#[derive(Default)]
pub struct Reference {
    /// The texture and the picture it is of, by its file's hash.
    texture: Option<([u8; 32], Texture)>,
    reading: Option<Reading>,
    /// The last file read that holds private data, by its hash.
    private: Option<[u8; 32]>,
    change: Option<Change>,
    /// The keys of a change that was dropped are ignored until they are let go.
    latched: bool,
    hovered: Option<Grab>,
    /// An opacity the sheet's slider holds and has not sent.
    pub(crate) opacity: Option<u8>,
    /// Handles drawn last frame, and the picture's corners.
    handles: Vec<(Rect, &'static str)>,
    corners: Option<[Pos2; 4]>,
}

/// `file` read for the screen, at most `most` pixels a side and `pixels` in all.
fn read(file: &[u8], size_px: [u32; 2], most: u32, pixels: u64) -> Result<Vec<ColorImage>, String> {
    let other = || tr("the file is not the size the map says it is.").to_owned();
    // What the read was given room for is the stated size: a larger file is refused unread.
    let stated = Most { side: size_px[0].max(size_px[1]), pixels: u64::from(size_px[0]) * u64::from(size_px[1]) };
    let read = decode(file, stated).map_err(|e| match e {
        PictureError::TooLarge { .. } => other(),
        e => message(&fantasymapcraft_base::Explain::message(&e)),
    })?;
    if [read.width(), read.height()] != size_px {
        return Err(other());
    }
    Ok(copies(&read, most, pixels))
}

/// `p` brought within `most` a side and `pixels` in all by the least whole factor, then that
/// halved again and again: the picture is drawn from the copy nearest its size on screen, so a
/// scan's thin lines neither flicker nor vanish when it is small there.
fn copies(p: &Pixels, most: u32, pixels: u64) -> Vec<ColorImage> {
    let (w, h) = (p.width(), p.height());
    let fits = |k: u32| w.div_ceil(k).max(h.div_ceil(k)) <= most.max(1) && u64::from(w.div_ceil(k)) * u64::from(h.div_ceil(k)) <= pixels.max(1);
    let k = (1..=w.max(h)).find(|k| fits(*k)).unwrap_or(w.max(h));
    let from = p.rgba().as_chunks::<4>().0;
    let mut out = vec![averaged([w as usize, h as usize], k as usize, from, |px| Color32::from_rgba_unmultiplied(px[0], px[1], px[2], px[3]))];
    while let Some(last) = out.last().filter(|i| i.size[0].max(i.size[1]) > LEAST_SIDE) {
        let half = averaged(last.size, 2, &last.pixels, |c| *c);
        out.push(half);
    }
    out
}

/// The blocks of `k` × `k` pixels of an image, averaged.
fn averaged<P>([w, h]: [usize; 2], k: usize, pixels: &[P], colour: impl Fn(&P) -> Color32) -> ColorImage {
    let size = [w.div_ceil(k), h.div_ceil(k)];
    let mut out = Vec::with_capacity(size[0] * size[1]);
    let mut sums = vec![[0u64; 5]; size[0]];
    for band in pixels.chunks(w * k) {
        sums.fill([0; 5]);
        for row in band.chunks(w) {
            for (block, sum) in row.chunks(k).zip(&mut sums) {
                for px in block {
                    for (s, v) in sum.iter_mut().zip(colour(px).to_array()) {
                        *s += u64::from(v);
                    }
                    sum[4] += 1;
                }
            }
        }
        out.extend(sums.iter().map(|s| {
            let [r, g, b, a] = [s[0], s[1], s[2], s[3]].map(|v| (v / s[4].max(1)).min(255) as u8);
            Color32::from_rgba_premultiplied(r, g, b, a)
        }));
    }
    ColorImage::new(size, out)
}

/// The picture's corners at `place`, clockwise from its top left, in map units.
fn corners(picture: &ReferencePicture, place: &ReferencePlace) -> [[f64; 2]; 4] {
    let w = place.width_mu;
    let h = w * f64::from(picture.size_px[1]) / f64::from(picture.size_px[0].max(1));
    let (c, turn) = (mu(place.centre), turns(place));
    [[-w, -h], [w, -h], [w, h], [-w, h]].map(|[x, y]| carry([c[0] + x / 2.0, c[1] + y / 2.0], c, turn, 1.0))
}

fn turns(place: &ReferencePlace) -> f64 {
    f64::from(place.rotation) / f64::from(ROTATION_STEPS)
}

/// Degrees clockwise to a tenth, from 0 up to 360.
pub(crate) fn degrees(place: &ReferencePlace) -> f64 {
    (turns(place) * 3600.0).round() / 10.0 % 360.0
}

/// `place` turned to `degrees`, as the command stores it.
fn turned(place: ReferencePlace, degrees: f64) -> ReferencePlace {
    let steps = (degrees.rem_euclid(360.0) * f64::from(ROTATION_STEPS) / 360.0).round() as i64;
    ReferencePlace { rotation: u16::try_from(steps.rem_euclid(i64::from(ROTATION_STEPS))).unwrap_or(place.rotation), ..place }
}

fn sized(place: ReferencePlace, width: f64) -> ReferencePlace {
    ReferencePlace { width_mu: ((width * 100.0).round() / 100.0).clamp(*PICTURE_WIDTH_MU.start(), *PICTURE_WIDTH_MU.end()), ..place }
}

fn moved(place: ReferencePlace, by: [f64; 2]) -> ReferencePlace {
    let c = mu(place.centre);
    ReferencePlace { centre: grid([c[0] + by[0], c[1] + by[1]]).unwrap_or(place.centre), ..place }
}

impl Change {
    /// What a drag of `grab` from `press` to `now` makes of the place it began from.
    fn dragged(&mut self, grab: Grab, press: [f64; 2], now: [f64; 2], snap: bool) {
        let c = mu(self.from.centre);
        let (p, q) = ([press[0] - c[0], press[1] - c[1]], [now[0] - c[0], now[1] - c[1]]);
        (self.to, self.what) = match grab {
            Grab::Body => (moved(self.from, [now[0] - press[0], now[1] - press[1]]), What::Moved),
            Grab::Corner(_) => {
                let far = |v: [f64; 2]| (v[0] * v[0] + v[1] * v[1]).sqrt();
                let (r0, r1) = (far(p), far(q));
                (if r0 > f64::EPSILON { sized(self.from, self.from.width_mu * r1 / r0) } else { self.from }, What::Sized)
            }
            Grab::Turn => {
                let to = (turns(&self.from) + turns_of(q[0], q[1]) - turns_of(p[0], p[1])) * 360.0;
                (turned(self.from, if snap { (to / TURN_STEP).round() * TURN_STEP } else { to.round() }), What::Turned)
            }
        };
    }

    /// What the change says beside the picture.
    fn words(&self) -> String {
        let width = format!("{:.0}", self.to.width_mu);
        match self.what {
            What::Moved => tr("moving").to_owned(),
            What::Sized => trf("{n} map units wide", &[("n", &width)]),
            What::Turned => format!("{:.0}°", degrees(&self.to)),
            What::Placed => format!("{:.0}°, {}", degrees(&self.to), trf("{n} map units wide", &[("n", &width)])),
        }
    }
}

impl Reference {
    /// Follows the map's picture: its file read when it is another (one at a time), and a change under way dropped,
    /// said, when the picture changed beneath it (an undo, an agent) or the tool is no longer in
    /// hand.
    pub(super) fn frame(&mut self, ctx: &Context, picture: Option<&ReferencePicture>, in_hand: bool, allowance: u64) -> Option<String> {
        let stays = in_hand && self.change.is_none_or(|c| picture.is_some_and(|p| p.place == c.from && p.file.hash() == c.of));
        let said = (!stays && self.drop_change()).then(|| tr("Cancelled: the picture changed or another tool was taken.").to_owned());
        let now = picture.map(|p| p.file.hash());
        if let Some(reading) = &self.reading
            && let Some(read) = reading.worker.poll()
        {
            if now == Some(reading.of) {
                self.private = matches!(read, Ok((_, true))).then_some(reading.of);
                let texture = match read.map(|(images, _)| images) {
                    Ok(Ok(images)) => Texture::Ready(images.into_iter().map(|i| ctx.load_texture("reference picture", i, TextureOptions::LINEAR)).collect()),
                    Ok(Err(why)) | Err(why) => Texture::Failed(why),
                };
                self.texture = Some((reading.of, texture));
            }
            self.reading = None;
        }
        if self.texture.as_ref().map(|(of, _)| *of) != now {
            self.texture = None;
        }
        // One file at a time: another waits until the thread reading the last has ended.
        if let Some(picture) = picture.filter(|_| self.texture.is_none() && self.reading.is_none()) {
            let (file, size) = (picture.file.clone(), picture.size_px);
            let most = MOST_SIDE.min(u32::try_from(ctx.input(|i| i.max_texture_side)).unwrap_or(MOST_SIDE));
            // A quarter of the allowance, of 4 bytes a pixel, the copies a third more.
            let pixels = allowance / 64 * 3;
            let looking = 2 * file.bytes().len() as u64 + LOOKING_BYTES;
            let bytes = (u64::from(size[0]) * u64::from(size[1]) * READING_BYTES_PER_PIXEL).max(looking);
            let of = file.hash();
            self.texture = if bytes > allowance {
                Some((of, Texture::Failed(tr("there is not enough memory left to read it.").to_owned())))
            } else {
                match Worker::start_waking("reference picture", ctx.clone(), move |_| (read(file.bytes(), size, most, pixels), has_private_data(file.bytes())))
                {
                    Ok(worker) => {
                        self.reading = Some(Reading { of, worker, bytes });
                        None
                    }
                    Err(why) => Some((of, Texture::Failed(why))),
                }
            };
        }
        said
    }

    /// For the canvas after this one (a map opened, closed or replaced): only the thread still
    /// reading a file, which is counted until it ends.
    pub(crate) fn retire(&mut self) -> Reference {
        Reference { reading: self.reading.take(), ..Reference::default() }
    }

    /// Its texture is gone with the graphics device: the file is read again.
    pub(super) fn forget_texture(&mut self) {
        self.texture.take_if(|(_, t)| matches!(t, Texture::Ready(_)));
    }

    /// What the picture's texture and a file being read hold, counted with the canvas's caches.
    pub(super) fn bytes(&self) -> u64 {
        let reading = self.reading.as_ref().map_or(0, |r| r.bytes);
        let held = match &self.texture {
            Some((_, Texture::Ready(all))) => all.iter().map(|t| t.size().iter().fold(4, |n, side| n * *side as u64)).sum(),
            _ => 0,
        };
        held.saturating_add(reading)
    }

    /// Whether the file of this hash is known to hold private data.
    pub(crate) fn is_private(&self, file: &[u8; 32]) -> bool {
        self.private.as_ref() == Some(file)
    }

    /// Why the picture cannot be shown.
    pub fn failed(&self) -> Option<&str> {
        match &self.texture {
            Some((_, Texture::Failed(why))) => Some(why),
            _ => None,
        }
    }

    /// Whether the picture was drawn in the last frame.
    pub fn drawn(&self) -> Option<[Pos2; 4]> {
        self.corners
    }

    /// Whether a drag or held keys are changing its place.
    pub fn changing(&self) -> bool {
        self.change.is_some()
    }

    fn drop_change(&mut self) -> bool {
        let held = self.change.take();
        self.latched |= held.is_some_and(|c| c.drag.is_none());
        held.is_some()
    }

    /// Whether a drag holds the picture.
    pub(super) fn dragging(&self) -> bool {
        self.change.is_some_and(|c| c.drag.is_some())
    }

    /// No key that places the picture is down, with the map focused or not.
    pub(super) fn keys_up(&mut self) {
        self.latched = false;
    }

    /// The map lost the keyboard: what keys held there is stored as it shows, and the rest of
    /// their press ignored.
    pub(super) fn blurred(&mut self) -> Option<Commit> {
        if self.change.is_none_or(|c| c.drag.is_some()) {
            return None;
        }
        self.latched = true;
        self.let_go()
    }

    /// Escape: whether a change was dropped, said.
    pub(super) fn cancel(&mut self) -> Option<String> {
        self.drop_change().then(|| tr("Cancelled: the picture stays where it was.").to_owned())
    }

    /// The place drawn: what is dragged, held or slid, else what the map stores.
    fn shown(&self, picture: &ReferencePicture) -> ReferencePlace {
        let place = self.change.map_or(picture.place, |c| c.to);
        ReferencePlace { opacity: self.opacity.unwrap_or(place.opacity), ..place }
    }

    /// The pointer on the picture and its handles, with the Reference tool in hand.
    pub(super) fn pointer(&mut self, ui: &Ui, response: &egui::Response, on: &OnScreen, picture: &ReferencePicture) -> Option<Commit> {
        if picture.place.locked || !picture.place.visible {
            return None;
        }
        let idle = self.overlay(on, picture);
        let at = corners(picture, &self.shown(picture));
        let grab_at = |pos: Pos2| match overlay::hit(&idle, on, pos) {
            Some(overlay::Hit::Handle(h)) if h.index == TURN => Some(Grab::Turn),
            Some(overlay::Hit::Handle(h)) => Some(Grab::Corner(h.index)),
            _ => within(at.map(|p| on.screen(p)), pos).then_some(Grab::Body),
        };
        if self.change.is_none() && !response.dragged() {
            self.hovered = response.hover_pos().and_then(grab_at);
        }
        if response.drag_started_by(egui::PointerButton::Primary)
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
            && let Some(grab) = grab_at(origin)
        {
            self.drop_change();
            self.change =
                Some(Change { of: picture.file.hash(), from: picture.place, to: picture.place, what: What::Moved, drag: Some((grab, on.map(origin))) });
        }
        let mut commit = None;
        if let Some(change) = &mut self.change
            && let Some((grab, press)) = change.drag
        {
            if let Some(now) = response.interact_pointer_pos() {
                change.dragged(grab, press, on.map(now), ui.input(|i| i.modifiers.shift));
            }
            if response.drag_stopped() {
                commit = self.let_go();
            } else if !response.dragged() {
                // Its release was never seen here.
                self.drop_change();
            }
        }
        let icon = match self.change.and_then(|c| c.drag).map(|d| d.0).or(self.hovered) {
            Some(Grab::Body) => Some(CursorIcon::Move),
            Some(Grab::Turn) => Some(if self.change.is_some() { CursorIcon::Grabbing } else { CursorIcon::Grab }),
            Some(Grab::Corner(0 | 2)) => Some(CursorIcon::ResizeNwSe),
            Some(Grab::Corner(_)) => Some(CursorIcon::ResizeNeSw),
            None => None,
        };
        if let Some(icon) = icon {
            ui.ctx().set_cursor_icon(icon);
        }
        commit
    }

    /// The change ended: to store, when it changed anything.
    fn let_go(&mut self) -> Option<Commit> {
        self.change.take().filter(|c| c.to != c.from).map(|c| Commit { place: c.to, what: c.what })
    }

    /// The keyboard, the map focused and the Reference tool in hand: the arrows by `by` screen
    /// points, `turns` and `sizes` steps, sent once no such key is `held`.
    pub(super) fn keys(
        &mut self,
        on: &OnScreen,
        picture: &ReferencePicture,
        by: [f64; 2],
        (turns, sizes): (i32, i32),
        held: bool,
    ) -> (Option<Commit>, Option<String>) {
        self.latched &= held;
        if self.latched || self.change.is_some_and(|c| c.drag.is_some()) {
            return (None, None);
        }
        if by != [0.0; 2] || turns != 0 || sizes != 0 {
            let why = if picture.place.locked {
                Some(tr("The picture is locked in place: unlock it in its sheet to move it."))
            } else if !picture.place.visible {
                Some(tr("The picture is hidden: show it in its sheet to move it."))
            } else if self.change.is_none() && !seen(corners(picture, &picture.place).map(|p| on.screen(p)), on.rect) {
                Some(tr("The picture is outside the visible canvas. Pan back to it or use Fit before moving it."))
            } else {
                None
            };
            if let Some(why) = why {
                self.latched = held;
                return (None, Some(why.to_owned()));
            }
            let what = match (by != [0.0; 2], turns != 0, sizes != 0) {
                (true, false, false) => What::Moved,
                (false, true, false) => What::Turned,
                (false, false, true) => What::Sized,
                _ => What::Placed,
            };
            let change = self.change.get_or_insert(Change { of: picture.file.hash(), from: picture.place, to: picture.place, what, drag: None });
            if change.what != what {
                change.what = What::Placed;
            }
            change.to = moved(change.to, by.map(|d| d / on.scale));
            if turns != 0 {
                change.to = turned(change.to, degrees(&change.to) + f64::from(turns) * TURN_STEP);
            }
            if sizes != 0 {
                let factor = if sizes > 0 { SIZE_STEP } else { 1.0 / SIZE_STEP };
                change.to = sized(change.to, (0..sizes.unsigned_abs().min(16)).fold(change.to.width_mu, |w, _| w * factor));
            }
        }
        (if held { None } else { self.let_go() }, None)
    }

    /// Draws the picture over the map.
    pub(super) fn draw(&mut self, painter: &Painter, on: &OnScreen, picture: Option<&ReferencePicture>) {
        self.corners = None;
        let Some(picture) = picture else { return };
        let place = self.shown(picture);
        let Some((_, Texture::Ready(all))) = self.texture.as_ref().filter(|_| place.visible && place.opacity > 0) else { return };
        let at = corners(picture, &place).map(|p| on.screen(p));
        // The smallest copy with a pixel for each of the screen's.
        let wide = (at[0].distance(at[1]) * painter.pixels_per_point()) as usize;
        let Some(texture) = all.iter().rev().find(|t| t.size()[0] >= wide).or(all.first()) else { return };
        let tint = Color32::from_white_alpha(((u32::from(place.opacity) * 255 + 50) / 100).min(255) as u8);
        let mut mesh = Mesh::with_texture(texture.id());
        for (pos, uv) in at.iter().zip([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]) {
            mesh.vertices.push(egui::epaint::Vertex { pos: *pos, uv: uv.into(), color: tint });
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        painter.add(mesh);
        self.corners = Some(at);
    }

    /// The box, its handles and its tag, with the Reference tool in hand.
    pub(super) fn overlay(&self, on: &OnScreen, picture: &ReferencePicture) -> Overlay {
        let mut o = Overlay::default();
        let place = self.shown(picture);
        if !place.visible {
            return o;
        }
        let at = corners(picture, &place);
        let style = if self.change.is_some() { Style::Marquee } else { Style::Hover };
        o.shapes.push(Shape { ring: at.iter().filter_map(|p| grid(*p)).collect(), closed: true, style });
        let free = !place.locked;
        if free && let Some(object) = ObjectId::from_raw(1) {
            let top = [(at[0][0] + at[1][0]) / 2.0, (at[0][1] + at[1][1]) / 2.0];
            let (sin, cos) = canon_sin_cos(turns(&place));
            let stem = STEM_PT / on.scale;
            let knob = [top[0] + sin * stem, top[1] - cos * stem];
            o.shapes.push(Shape { ring: [top, knob].iter().filter_map(|p| grid(*p)).collect(), closed: false, style: Style::Hover });
            let grabbed = self.change.and_then(|c| c.drag).map(|d| d.0);
            for (index, p) in (0u32..).zip(at.into_iter().chain([knob])) {
                let grab = if index == TURN { Grab::Turn } else { Grab::Corner(index) };
                let state = match grab {
                    g if grabbed == Some(g) => HandleState::Pressed,
                    g if self.hovered == Some(g) => HandleState::Hover,
                    _ => HandleState::Idle,
                };
                let kind = if index == TURN { HandleKind::Rotate } else { HandleKind::Corner };
                if let Some(at) = grid(p) {
                    o.handles.push(Handle { id: HandleId { object, index }, at, kind, state });
                }
            }
        }
        // Said at the lowest corner, clear of the handles above.
        let low = at.into_iter().max_by(|a, b| a[1].total_cmp(&b[1]));
        if let Some(anchor) = low.and_then(grid) {
            let text = match &self.change {
                Some(c) => c.words(),
                None => trf("{name} · never exported", &[("name", &picture.name)]),
            };
            o.tags.push(Tag::at(anchor, Message::new("{what}").with("what", text)));
        }
        o
    }

    /// The picture as an accessibility node under the canvas, and its handles when they are drawn:
    /// graphics objects that promise no action, as the transform box's are (the keys and the sheet
    /// do what they do).
    pub(super) fn nodes(&mut self, ui: &mut Ui, canvas: &egui::Response, on: &OnScreen, picture: Option<&ReferencePicture>, tool: Option<&Overlay>) {
        self.handles.clear();
        let (Some(picture), Some(at)) = (picture, self.corners) else { return };
        let group = ui.new_child(UiBuilder::new().id_salt("reference picture").max_rect(on.rect).accessibility_parent(canvas.id));
        let place = self.shown(picture);
        let node = |rect: Rect, id: egui::Id, name: &str, what: String, value: String| {
            let r = group.interact(rect.intersect(on.rect), id, Sense::hover());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::GraphicsObject, true, name));
            ui.ctx().accesskit_node_builder(id, |b| {
                b.set_description(what);
                b.set_value(value);
            });
        };
        let locked = if place.locked { tr("locked in place") } else { tr("not locked") };
        let value = match &self.change {
            Some(c) => c.words(),
            None => format!("{}, {locked}", trf("{n} % opacity", &[("n", &place.opacity.to_string())])),
        };
        let what = if tool.is_some() && !place.locked {
            tr("Never exported. The arrows move it, Shift ten times as far; R turns it 15° clockwise, Shift R anticlockwise; + and − resize it.")
        } else {
            tr("Never exported. The Reference picture tool on the Paper layer moves it.")
        };
        let bounds = Rect::from_points(&at);
        node(bounds, canvas.id.with("reference picture"), &trf("Reference picture, {name}", &[("name", &picture.name)]), what.to_owned(), value);
        for h in tool.iter().flat_map(|o| &o.handles) {
            let (name, what) = if h.id.index == TURN {
                (tr("Turn the picture"), tr("Drag to turn; Shift turns in 15° steps."))
            } else {
                (tr("Resize the picture"), tr("Drag to resize, keeping proportions."))
            };
            let rect = overlay::handle_hit_rect(on, h);
            node(rect, canvas.id.with(("reference handle", h.id.index)), name, what.to_owned(), String::new());
            self.handles.push((rect, name));
        }
    }

    /// Handles drawn last frame: where each is hit, and its name.
    pub fn handles(&self) -> &[(Rect, &'static str)] {
        &self.handles
    }
}

/// Whether `p` lies in the convex quadrilateral `q`, whichever way round it goes.
fn within(q: [Pos2; 4], p: Pos2) -> bool {
    let side = |i: usize| {
        let (a, b) = (q[i], q[(i + 1) % 4]);
        (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)
    };
    let sides = [side(0), side(1), side(2), side(3)];
    sides.iter().all(|s| *s >= 0.0) || sides.iter().all(|s| *s <= 0.0)
}

/// Whether the bounds of `q` reach into `view`.
fn seen(q: [Pos2; 4], view: Rect) -> bool {
    Rect::from_points(&q).intersects(view)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A map may say its picture is smaller than the file in it: room was made for the stated
    /// size only, so the file is refused before its pixels are.
    #[test]
    fn a_file_larger_than_the_map_says_is_refused_by_its_size() {
        let mut file = Vec::new();
        let mut e = png::Encoder::new(&mut file, 9000, 9000);
        e.set_color(png::ColorType::Grayscale);
        // No pixels follow its header: the size is refused before they are found missing.
        e.write_header().unwrap().write_chunk(png::chunk::IDAT, &[0]).unwrap();
        let why = |size| read(&file, size, 512, 1 << 20).unwrap_err();
        assert_eq!(why([1, 1]), tr("the file is not the size the map says it is."));
        assert_ne!(why([9000, 9000]), why([1, 1]));
    }

    /// A thin pencil line stays in every copy, fainter as it gets smaller, and a large scan is
    /// brought within its bounds.
    #[test]
    fn a_thin_line_is_in_every_smaller_copy() {
        let (w, h) = (1000u32, 600u32);
        let rgba = (0..w * h).flat_map(|i| if i % w == 501 { [0, 0, 0, 255] } else { [255; 4] }).collect();
        let copies = copies(&Pixels::new(w, h, rgba).unwrap(), 512, 1 << 20);
        assert!(copies.len() > 1 && copies[0].size[0] <= 512, "{:?}", copies[0].size);
        assert!(copies.last().is_some_and(|i| i.size[0] <= LEAST_SIDE));
        for copy in &copies {
            let row = &copy.pixels[..copy.size[0]];
            let darkest = (0..row.len()).min_by_key(|x| row[*x].r()).unwrap();
            assert!(row[darkest].r() < 255 && darkest.abs_diff(501 * row.len() / 1000) <= 1, "{:?}: {darkest}", copy.size);
        }
    }
}
