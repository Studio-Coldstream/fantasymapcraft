//! The Biome brush (R5 BI1c; N-W-07), in the Land tray: colours the land softly with a biome
//! (grassland, desert, marsh and so on), or erases biomes, along a freehand stroke, through
//! `biome.paint` (AGENTS.md rule 14). A Battle map's Ground, Water and Cliff brushes (D338) are the same brush with other things to lay
//! ([`Paint::Ground`]), through `surface.paint`: each keeps its own choice, size and edge ([`Wash`]).
//!
//! **The stroke** is drawn as a spray brush's ([`super::spray`]): by pointer, or by keyboard (Space
//! at the cursor, the arrows, Space or Enter), with the footprint's radius fixed at pen-down; its
//! samples are kept while the pen is down, and pen-up sends them as one edit (one undo step). A
//! click (movement within five screen points) colours one disc. The colour (or Erase), the size,
//! the soft edge and the rough edge come from the context bar. The soft edge is in map units and stays as the
//! size changes, because it belongs to the painted biome: strokes of one colour and one softness
//! join into one object.
//!
//! **Under the pen** the stroke's area shows in its colour with its soft edge ([`Sweep`]; the plain
//! ground's colour for Erase), translucent and over everything, as a spray's ghosts are: where the
//! brush went, not the finished picture, so the sea and the symbols under it are tinted too while
//! the map colours only the land, beneath what stands on it. A rough edge is the one the command
//! will keep, made by its own function ([`stroke_core`]) off the frame ([`Rough`]): the last one finished is drawn, with
//! the stretch the pen has added since round, until the next is. It is drawn by the editor on either
//! canvas, whatever tool is in hand, and stays after pen-up until the map's tiles show the edit
//! ([`Canvas::sweep_waits`](super::Canvas)), the edit is withdrawn or undone, or [`LINGER_MS`] pass.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use fantasymapcraft_base::{QUANTA_PER_MU, TxId};
use fantasymapcraft_derive::{CancelToken, ViewId};
use fantasymapcraft_doc::{CoreKind, Map, SurfaceKind};
use fantasymapcraft_engine::{HostWork, TxState};
use fantasymapcraft_geom::MultiPolygon;
use fantasymapcraft_pack::{Colour, Role};
use fantasymapcraft_tools::biome::{BIOMES, MAX_RADIUS_MU, MIN_RADIUS_MU, PaintBiome, stroke_core};
use fantasymapcraft_tools::scatter::{DeviceParam, MAX_SAMPLES, SampleParam};
use fantasymapcraft_tools::surface::kind_name;
use serde_json::{Value, json};

use super::brush::{Brush, Pen, land_target};
use super::spray::RADIUS_PT;
use crate::app::Editor;
use crate::app::beside::{Kind, NotNow};
use crate::i18n::{message, tr, trf};
use crate::jobs::Worker;

/// The widest soft edge, in map units (`biome.paint`'s).
pub const MAX_SOFTNESS_MU: f64 = fantasymapcraft_doc::biome::MAX_SOFTNESS as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64;
/// How opaque the stroke is drawn under the pen.
const OPACITY: f32 = 0.6;
/// How long a lifted stroke is drawn at most while its tiles are on their way, in milliseconds.
const LINGER_MS: f64 = 3000.0;
/// The most points of a stroke's preview: past them its lattice is made coarser, and past the
/// coarsest it grows no further (the stroke does).
const MAX_POINTS: usize = 200_000;
/// The most lattice points one step of the pen looks at, kept to the same way.
const MAX_VISITS: f64 = 100_000.0;
/// The most lattice points a rough stroke's box may have, kept to the same way.
const MAX_BOX: usize = 1 << 20;
/// Where no thread runs beside the frames, a rough edge is made anew once the stroke has grown by one part in this, not
/// whenever the last is finished: each takes the time of a frame or more.
const REMADE: usize = 64;

/// The size factors the brush may have: its radius within `biome.paint`'s.
pub(super) const SIZES: (f64, f64) = (RADII.0 / RADIUS_PT, RADII.1 / RADIUS_PT);
/// The least and most radius of a stroke on the ground's colours, in map units.
pub(super) const RADII: (f64, f64) = (MIN_RADIUS_MU, MAX_RADIUS_MU);

/// What a wash lays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paint {
    /// The colour of a biome, a role of [`BIOMES`].
    Biome(Role),
    /// Ground of a Battle map.
    Ground(SurfaceKind),
}

impl Paint {
    /// Its name, a translation key.
    pub fn name(self) -> &'static str {
        match self {
            Paint::Biome(role) => BIOMES.iter().find(|(r, _)| *r == role).map_or("Ground colour", |(_, name)| name),
            Paint::Ground(SurfaceKind::Water) => "Shallow",
            Paint::Ground(SurfaceKind::DeepWater) => "Deep",
            Paint::Ground(kind) => kind_name(kind),
        }
    }

    /// Whether its edge may fade.
    fn may_fade(self) -> bool {
        match self {
            Paint::Biome(_) => true,
            Paint::Ground(kind) => kind.may_fade(),
        }
    }
}

/// What is said where ground of `kind` was painted or drawn over water, by what the command `did`: that the water runs on, or on a map from
/// before that it is covered.
pub(crate) fn over_water(kind: SurfaceKind, did: &Value) -> Option<&'static str> {
    let is = |key: &str| did.get(key).and_then(Value::as_bool) == Some(true);
    if is("covers_water") {
        return Some(tr("It covers water there, as this map was made before water ran on. Paint water over it to have it back."));
    }
    is("water_runs_on").then(|| match kind {
        SurfaceKind::Dirt => tr("The water runs on over the path: a ford. Erase water to fill it in."),
        SurfaceKind::Rock => tr("The water runs on through the cliff. Erase water to close it."),
        SurfaceKind::Planks => tr("The water runs on over the planks. For a bridge, draw them on Floors."),
        SurfaceKind::Flagstone => tr("The water runs on over the flagstones. Erase water to fill it in, or draw them on Floors."),
        SurfaceKind::Pit => tr("The water runs on over the pit. Erase water to see it."),
        SurfaceKind::Grass => tr("The water runs on over the grass. Erase water to fill it in."),
        SurfaceKind::Bog => tr("The water runs on over the bog. Erase water to fill it in."),
        SurfaceKind::Stone => tr("The water runs on over the stone. Erase water to fill it in."),
        _ => tr("The water runs on over it. Erase water to fill it in."),
    })
}

/// What `brush` may lay, in the order it offers them.
pub(crate) fn paints(brush: Brush) -> Vec<Paint> {
    use SurfaceKind as S;
    let ground = |kinds: &[S]| kinds.iter().map(|k| Paint::Ground(*k)).collect();
    match brush {
        Brush::Ground => ground(&[S::Grass, S::Dirt, S::Bog, S::Stone]),
        Brush::Water => ground(&[S::Water, S::DeepWater]),
        Brush::Cliff => ground(&[S::Rock]),
        _ => BIOMES.iter().map(|(role, _)| Paint::Biome(*role)).collect(),
    }
}

/// What `brush`'s own Erase is called, and what it takes away, as the Eraser on the same layer does: translation keys.
/// `several`: whether there are other layers beside the one it takes from.
pub(crate) fn erase_words(brush: Brush, several: bool) -> (&'static str, &'static str) {
    match brush {
        Brush::Biome if several => {
            ("Erase ground colour", "Takes away ground colours of every kind on this layer. The land, what is locked and other layers stay.")
        }
        Brush::Biome => ("Erase ground colour", "Takes away ground colours of every kind, whatever their layer. The land and what is locked stay."),
        Brush::Water => ("Erase water", "Takes away shallow and deep water on this layer. What is locked and other layers stay."),
        Brush::Cliff => ("Erase cliff", "Takes away painted cliffs on this layer. What is locked and other layers stay."),
        _ => ("Erase ground", "Takes away ground of every kind on this layer. Caves, what is locked and other layers stay."),
    }
}

/// The brushes' settings, and the stroke of the one in hand.
#[derive(Debug)]
pub struct Biomes {
    biome: Wash,
    ground: Wash,
    water: Wash,
    cliff: Wash,
    stroke: Option<Stroke>,
}

/// One brush's settings.
#[derive(Clone, Copy, Debug)]
pub struct Wash {
    /// What it paints; `None` erases.
    pub what: Option<Paint>,
    /// What it painted last, for when it is done erasing.
    pub(crate) last: Paint,
    /// The soft edge, in map units; a stroke's is at most its radius.
    pub softness: f64,
    /// How rough the edge is, 0 to 1 (`biome.paint`'s `roughness`); an eraser's too.
    pub roughness: f64,
    /// Map units per screen point of [`RADIUS_PT`].
    pub size: f64,
}

impl Wash {
    fn of(what: Paint) -> Wash {
        Wash { what: Some(what), last: what, softness: MAX_SOFTNESS_MU / 2.0, roughness: 0.0, size: 1.0 }
    }

    /// The name of what it paints, a translation key.
    pub fn what_name(&self) -> &'static str {
        self.what.map_or("Erase", Paint::name)
    }

    /// Whether what it paints now has an edge that may fade; erasing has none of its own.
    pub(crate) fn may_fade(&self) -> bool {
        self.what.is_some_and(Paint::may_fade)
    }
}

/// The stroke while the pen is down, as it began.
#[derive(Debug)]
struct Stroke {
    samples: Vec<SampleParam>,
    what: Option<Paint>,
    /// The brush whose stroke it is.
    of: Brush,
    softness: f64,
    roughness: f64,
    radius: f64,
    scale: f64,
    /// Whether its end at [`MAX_SAMPLES`] was said.
    full: bool,
}

impl Stroke {
    /// What `biome.paint` is asked, but for its samples; of a Battle map's ground, what has the same edge.
    fn asked(&self) -> PaintBiome {
        let role = self.what.map(|what| if let Paint::Biome(role) = what { role } else { Role::BiomeGrass });
        PaintBiome {
            colour: role.map(|c| c.as_str().to_owned()),
            erase: role.is_none(),
            device: DeviceParam::Mouse,
            samples: Vec::new(),
            default_scale: None,
            radius: self.radius,
            softness: self.what.map(|_| self.softness),
            roughness: Some(self.roughness),
            seed: None,
            layer: None,
        }
    }
}

impl Default for Biomes {
    fn default() -> Biomes {
        // A Battle map's ground meets as ground does, uneven.
        let ground = |kind| Wash { roughness: 0.4, ..Wash::of(Paint::Ground(kind)) };
        Biomes {
            biome: Wash::of(Paint::Biome(Role::BiomeGrass)),
            ground: ground(SurfaceKind::Grass),
            water: ground(SurfaceKind::Water),
            cliff: Wash { roughness: 0.7, ..ground(SurfaceKind::Rock) },
            stroke: None,
        }
    }
}

impl Biomes {
    pub(crate) fn is_open(&self) -> bool {
        self.stroke.is_some()
    }

    pub(crate) fn open_radius(&self) -> Option<f64> {
        self.stroke.as_ref().map(|s| s.radius)
    }

    /// The settings of `brush`, one that washes ([`Brush::washes`]).
    pub fn wash(&self, brush: Brush) -> &Wash {
        match brush {
            Brush::Ground => &self.ground,
            Brush::Water => &self.water,
            Brush::Cliff => &self.cliff,
            _ => &self.biome,
        }
    }

    pub(crate) fn wash_mut(&mut self, brush: Brush) -> &mut Wash {
        match brush {
            Brush::Ground => &mut self.ground,
            Brush::Water => &mut self.water,
            Brush::Cliff => &mut self.cliff,
            _ => &mut self.biome,
        }
    }

    /// What they begin with, at the first sight of a map: the Biome brush's `size`, and a Battle map's in cells of `cell` map units and, where it
    /// lies `on_grass`, earth on the Ground brush.
    pub(super) fn size_at_fit(&mut self, size: f64, cell: f64, on_grass: bool) {
        let soft = |size: f64| (size * RADIUS_PT / 2.0).round().clamp(1.0, MAX_SOFTNESS_MU);
        (self.biome.size, self.biome.softness) = (size, soft(size));
        // On grass a stroke of grass shows nothing.
        let first = if on_grass { SurfaceKind::Dirt } else { SurfaceKind::Grass };
        (self.ground.what, self.ground.last) = (Some(Paint::Ground(first)), Paint::Ground(first));
        for (wash, cells) in [(&mut self.ground, 3.0), (&mut self.water, 1.5), (&mut self.cliff, 2.0)] {
            wash.size = (cells * cell / 2.0 / RADIUS_PT).clamp(SIZES.0, SIZES.1);
            wash.softness = soft(wash.size);
        }
    }
}

/// The length of (`x`, `y`).
fn length(x: f64, y: f64) -> f64 {
    (x * x + y * y).sqrt()
}

/// When a stroke was lifted.
#[derive(Clone, Copy, Debug)]
struct Lifted {
    /// Its edit.
    tx: TxId,
    /// The first generation of tiles drawn with the edit; `None` until the drawn map has it.
    shown_by: Option<u64>,
    until_ms: f64,
}

/// A stroke as drawn under the pen.
pub(crate) struct Sweep {
    colour: Colour,
    /// What a cliff is drawn in while it is an outcrop, and the length, in map units, from which it is none.
    outcrop: Option<(Colour, f64)>,
    /// The bounds of the rock that is there and that it joins.
    joins: Option<[[f64; 2]; 2]>,
    lattice: Lattice,
    /// Its rough edge, when it has one.
    rough: Option<Rough>,
    lifted: Option<Lifted>,
}

/// A lattice over the map, each point as strong as the stroke is there (full inside, half on its edge, fading over the
/// softness), grown as the pen moves.
#[derive(Debug)]
struct Lattice {
    radius: f64,
    softness: f64,
    /// Its spacing, in map units: every point lies at its key times this.
    cell: f64,
    last: Option<[f64; 2]>,
    points: Vec<([f64; 2], f32)>,
    index: BTreeMap<(i64, i64), u32>,
    /// The lattice cells whose corners are all there.
    cells: Vec<[u32; 4]>,
}

/// The rough edge of a stroke, made on a worker of the stroke so far while the frames go on. One at a time: once one is
/// finished the next is of all there is by then. It is told by how many samples it is made of.
struct Rough {
    /// What the command is asked, with the samples so far.
    asked: PaintBiome,
    /// The map the stroke began on: its seed and limits decide the edge.
    map: Map,
    /// The finest spacing its lattice has, in map units.
    finest: f64,
    /// How many samples the edge drawn is made of.
    made: usize,
    running: Option<(Worker<Made>, usize)>,
    /// A result a test waited for.
    taken: Option<Result<Made, String>>,
    /// While a test sets it, a worker waits before it begins.
    hold: Arc<AtomicBool>,
    /// A finished edge, how many samples it is made of, and the next one to draw round after it: shown once it has all.
    ahead: Option<(Lattice, usize, usize)>,
    /// The memory the edge taken last was made in, given back once the canvas counts what is kept of it
    /// ([`Editor::settle_biomes`]).
    spent: Option<HostWork>,
    /// None is made any more: the stroke is too long for one, or the command would refuse it, which it says at pen-up.
    given_up: bool,
}

/// What a worker made of a stroke's rough edge.
enum Edge {
    Made(Lattice),
    /// It reaches over more of the map than a lattice as coarse as the brush covers.
    TooWide,
    Refused,
}

/// What a worker gives back: its edge, and the memory reserved for making it, held until that is taken.
type Made = (Edge, Option<HostWork>);

/// Why a stroke's rough edge is not shown as it is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Unshown {
    TooLong,
    NoRoom,
    /// The worker did not start, or ended with nothing.
    Failed,
}

/// The rough edge of the stroke `asked` on `map`, on a lattice with points `finest` or more apart.
fn edge(map: &Map, asked: &PaintBiome, finest: f64, cancel: &CancelToken) -> Edge {
    let Ok(core) = stroke_core(map, asked, cancel) else { return Edge::Refused };
    let last = asked.samples.last().map(|s| [s.x, s.y]);
    Lattice::rough(&core, asked.radius, asked.softness.unwrap_or(0.0), finest, last, cancel).map_or(Edge::TooWide, Edge::Made)
}

impl Rough {
    fn new(asked: PaintBiome, map: Map, finest: f64) -> Rough {
        Rough { asked, map, finest, made: 0, running: None, taken: None, hold: Arc::default(), ahead: None, spent: None, given_up: false }
    }

    /// The most the next edge is expected to take. The stroke's core by its length in radii and its samples: measured (#1002) at
    /// up to 16 KiB a radius, for a stroke of 1,000 samples at most 6 MB. Its lattice by the points of the box round it, at most
    /// [`MAX_BOX`], and by those that show, at most [`MAX_POINTS`]: a strength and a place each, and each that shows its point,
    /// its key twice over and its cell.
    fn bytes(&self) -> u64 {
        let samples = &self.asked.samples;
        let (radius, reach) = (self.asked.radius.max(f64::MIN_POSITIVE), self.asked.radius + self.asked.softness.unwrap_or(0.0) + 2.0 * self.finest);
        let long: f64 = samples.windows(2).map(|s| if let [a, b] = s { length(b.x - a.x, b.y - a.y) } else { 0.0 }).sum();
        let across = |of: fn(&SampleParam) -> f64| {
            let (lo, hi) = samples.iter().map(of).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
            (hi - lo).max(0.0) + 2.0 * reach
        };
        let cell = self.finest * self.finest;
        let boxed = (across(|s| s.x) * across(|s| s.y) / cell).min(MAX_BOX as f64);
        let shown = ((2.0 * reach * long + 4.0 * reach * reach) / cell).min(boxed).min(MAX_POINTS as f64);
        let core = 131_072.0 + 16_384.0 * long / radius + 512.0 * samples.len() as f64;
        // A float cast saturates.
        (core + 8.0 * boxed + 128.0 * shown) as u64
    }

    /// Whether what is drawn has the whole stroke's edge, or will have no other.
    fn is_done(&self) -> bool {
        self.given_up || self.made == self.asked.samples.len()
    }

    /// Takes what the worker finished: why no edge is shown from now on, when there is a reason to say.
    fn poll(&mut self) -> Option<Unshown> {
        let (worker, count) = self.running.as_ref()?;
        let done = self.taken.take().or_else(|| worker.poll())?;
        let count = *count;
        self.running = None;
        let done = done.map(|(edge, work)| {
            self.spent = work;
            edge
        });
        match done {
            // One made of more than there is was of a click's small moves, dropped since.
            Ok(Edge::Made(lattice)) => self.ahead = (count <= self.asked.samples.len()).then_some((lattice, count, count)),
            Ok(Edge::TooWide) => return Some(self.give_up(Unshown::TooLong)),
            Err(_) => return Some(self.give_up(Unshown::Failed)),
            // The command says why at pen-up.
            Ok(Edge::Refused) => self.given_up = true,
        }
        None
    }

    fn give_up(&mut self, why: Unshown) -> Unshown {
        self.given_up = true;
        why
    }

    /// Draws on the finished edge what the pen added since, a bounded part of it a frame; the lattice once it has all.
    fn catch_up(&mut self, lifted: bool) -> Option<Lattice> {
        let (mut lattice, count, mut next) = self.ahead.take()?;
        let mut left = MAX_VISITS;
        while let Some(s) = self.asked.samples.get(next).filter(|_| left > 0.0) {
            let p = [s.x, s.y];
            left -= lattice.visits(lattice.last.map_or(0.0, |l| length(p[0] - l[0], p[1] - l[1])));
            next += 1;
            lattice.to(p, lifted && next == self.asked.samples.len());
        }
        if next < self.asked.samples.len() {
            self.ahead = Some((lattice, count, next));
            return None;
        }
        self.made = count;
        Some(lattice)
    }

    /// Whether the next is to start: there is more of the stroke than the last was made of.
    fn is_due(&self) -> bool {
        let all = self.asked.samples.len();
        let fresh = all.saturating_sub(self.made);
        // The worker wakes the editor when it is finished.
        let due = !crate::threads::none_beside() || fresh.saturating_mul(REMADE) >= all;
        !self.is_done() && self.running.is_none() && self.ahead.is_none() && due
    }

    /// Starts the next in the memory reserved for it: why not, when it cannot.
    fn start(&mut self, ctx: &egui::Context, work: Result<HostWork, NotNow>) -> Option<Unshown> {
        let all = self.asked.samples.len();
        let work = match work {
            Ok(work) => work,
            // Asked again on a frame after one of them has ended.
            Err(NotNow::Waits) => return None,
            Err(NotNow::NoRoom) => return Some(self.give_up(Unshown::NoRoom)),
        };
        let (map, asked, finest, hold) = (self.map.clone(), self.asked.clone(), self.finest, Arc::clone(&self.hold));
        let make = move |cancel: &CancelToken| {
            super::select::wait_while_held(&hold);
            (edge(&map, &asked, finest, cancel), Some(work))
        };
        match Worker::start_waking("rough stroke", ctx.clone(), make) {
            Ok(worker) => {
                self.running = Some((worker, all));
                None
            }
            Err(_) => Some(self.give_up(Unshown::Failed)),
        }
    }
}

impl Sweep {
    /// A round stroke `radius` map units round, seen at `zoom` screen points a map unit.
    fn new(colour: Colour, radius: f64, softness: f64, zoom: f64) -> Sweep {
        Sweep { colour, outcrop: None, joins: None, lattice: Lattice::new(radius, softness, zoom), rough: None, lifted: None }
    }

    /// The pen's next sample.
    fn add(&mut self, sample: SampleParam) {
        self.lattice.to([sample.x, sample.y], false);
        if let Some(rough) = &mut self.rough {
            rough.asked.samples.push(sample);
        }
    }

    /// The pen lifted after `samples`: the whole stroke, or a click's first.
    fn lift(&mut self, samples: &[SampleParam], lifted: Lifted) {
        if let Some(last) = samples.last() {
            self.lattice.to([last.x, last.y], true);
        }
        if let Some(rough) = &mut self.rough
            && rough.asked.samples.len() != samples.len()
        {
            rough.asked.samples.truncate(samples.len());
            (rough.made, rough.ahead) = (0, None);
        }
        self.lifted = Some(lifted);
    }

    /// Once a frame: its rough edge taken when one is finished. Why none is shown from now on, when that has just become so.
    fn settle_edge(&mut self, ctx: &egui::Context) -> Option<Unshown> {
        let rough = self.rough.as_mut()?;
        let unshown = rough.poll();
        if let Some(lattice) = rough.catch_up(self.lifted.is_some()) {
            self.lattice = lattice;
        } else if rough.ahead.is_some() {
            ctx.request_repaint();
        }
        unshown
    }

    /// What it holds: its lattice, and that of a finished edge the pen's way since is still drawn on.
    fn bytes(&self) -> u64 {
        let rough = self.rough.as_ref().map_or(0, |r| {
            let ahead = r.ahead.as_ref().map_or(0, |(lattice, ..)| lattice.bytes());
            ahead.saturating_add((r.asked.samples.capacity() * size_of::<SampleParam>()) as u64)
        });
        self.lattice.bytes().saturating_add(rough)
    }

    /// The stroke on screen, where `place` puts a map point.
    fn mesh(&self, place: impl Fn([f64; 2]) -> egui::Pos2) -> egui::Mesh {
        let short = self.outcrop.filter(|(_, most)| self.lattice.long(self.joins) < *most);
        let [r, g, b, _] = short.map_or(self.colour, |(pale, _)| pale).0;
        let colour = egui::Color32::from_rgb(r, g, b);
        let mut mesh = egui::Mesh::default();
        mesh.reserve_vertices(self.lattice.points.len());
        mesh.reserve_triangles(self.lattice.cells.len() * 2);
        for (at, strength) in &self.lattice.points {
            mesh.colored_vertex(place(*at), colour.gamma_multiply(strength * OPACITY));
        }
        for &[a, b, c, d] in &self.lattice.cells {
            mesh.add_triangle(a, b, c);
            mesh.add_triangle(a, c, d);
        }
        mesh
    }
}

impl Lattice {
    /// How long what it covers is, to its edge and with what lies `beside` it, the longer way.
    fn long(&self, beside: Option<[[f64; 2]; 2]>) -> f64 {
        let covered = self.points.iter().filter(|(_, strength)| *strength >= 0.5).map(|(at, _)| at);
        let (mut lo, mut hi) = beside.map_or(([f64::MAX; 2], [f64::MIN; 2]), |[lo, hi]| (lo, hi));
        for at in covered {
            (lo, hi) = ([lo[0].min(at[0]), lo[1].min(at[1])], [hi[0].max(at[0]), hi[1].max(at[1])]);
        }
        (hi[0] - lo[0]).max(hi[1] - lo[1])
    }

    /// The empty lattice of a stroke `radius` map units round, seen at `zoom` screen points a map unit.
    fn new(radius: f64, softness: f64, zoom: f64) -> Lattice {
        let reach = radius + softness / 2.0;
        // Fine enough for the circle and the fade, never finer than three points nor so fine that
        // one step is a great many points.
        let cell = ((radius / 6.0).min((softness / 3.0).max(4.0 / zoom)).clamp(3.0 / zoom, 12.0 / zoom)).max(reach / 64.0);
        Lattice::spaced(radius, softness, cell)
    }

    fn spaced(radius: f64, softness: f64, cell: f64) -> Lattice {
        Lattice { radius, softness, cell, last: None, points: Vec::new(), index: BTreeMap::new(), cells: Vec::new() }
    }

    /// The lattice of a rough stroke whose core is `core`: full in it, fading over the softness outside it, its points
    /// `finest` apart or as much further as keeps them within bounds. What the pen adds to it after `last` is round.
    /// `None` when even points as far apart as the brush is wide are too many, or it is cancelled.
    fn rough(core: &MultiPolygon, radius: f64, softness: f64, finest: f64, last: Option<[f64; 2]>, cancel: &CancelToken) -> Option<Lattice> {
        let bounds = core.bounds()?;
        let mu = |q: i64| q as f64 / QUANTA_PER_MU as f64;
        let (min, max) = ([mu(bounds.min().x), mu(bounds.min().y)], [mu(bounds.max().x), mu(bounds.max().y)]);
        let mut made = Lattice { last, ..Lattice::spaced(radius, softness, finest) };
        loop {
            let (cell, fade) = (made.cell, made.fade());
            // A ring of clear points past the fade closes the cells it ends in.
            let ring = fade + 2.0 * cell;
            let (i0, j0) = (((min[0] - ring) / cell).floor() as i64, ((min[1] - ring) / cell).floor() as i64);
            let (nx, ny) = (((max[0] + ring) / cell).ceil() as i64 - i0 + 1, ((max[1] + ring) / cell).ceil() as i64 - j0 + 1);
            let (nx, ny) = (usize::try_from(nx).unwrap_or(0), usize::try_from(ny).unwrap_or(0));
            if nx.saturating_mul(ny) <= MAX_BOX {
                let strengths = strengths(core, cell, fade, [i0, j0], [nx, ny], cancel)?;
                if strengths.iter().filter(|s| **s > 0.0).count() <= MAX_POINTS {
                    made.set(&strengths, [i0, j0], [nx, ny]);
                    return Some(made);
                }
            }
            if cell * 2.0 > radius {
                return None;
            }
            made.cell *= 2.0;
        }
    }

    /// The lattice as `strengths` has it, column by column from `from`, `nx` columns of `ny`, with the cells that show.
    fn set(&mut self, strengths: &[f32], [i0, j0]: [i64; 2], [nx, ny]: [usize; 2]) {
        (self.points, self.cells) = (Vec::new(), Vec::new());
        let strength = |i: usize, j: usize| strengths.get(i * ny + j).copied().unwrap_or(0.0);
        let shows = |i: usize, j: usize| [(0, 0), (1, 0), (1, 1), (0, 1)].iter().any(|(di, dj)| strength(i + di, j + dj) > 0.0);
        let mut place = vec![u32::MAX; nx * ny];
        let mut index = Vec::new();
        for i in 0..nx {
            for j in 0..ny {
                let near = [(1, 1), (0, 1), (1, 0), (0, 0)].iter().any(|(di, dj)| i >= *di && j >= *dj && shows(i - di, j - dj));
                if near && let (Ok(new), Some(slot)) = (u32::try_from(self.points.len()), place.get_mut(i * ny + j)) {
                    let key = (i0 + i as i64, j0 + j as i64);
                    self.points.push(([key.0 as f64 * self.cell, key.1 as f64 * self.cell], strength(i, j)));
                    index.push((key, new));
                    *slot = new;
                }
            }
        }
        self.index = index.into_iter().collect();
        let at = |i: usize, j: usize| place.get(i * ny + j).copied().filter(|k| *k != u32::MAX);
        for i in 0..nx.saturating_sub(1) {
            for j in 0..ny.saturating_sub(1) {
                if shows(i, j)
                    && let (Some(a), Some(b), Some(c), Some(d)) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1))
                {
                    self.cells.push([a, b, c, d]);
                }
            }
        }
    }

    /// The pen at `p`, `end`ing there: steps shorter than half a cell wait for more.
    fn to(&mut self, p: [f64; 2], end: bool) {
        let from = self.last.unwrap_or(p);
        let moved = length(p[0] - from[0], p[1] - from[1]);
        if self.last.is_some() && (moved == 0.0 || moved < self.cell / 2.0 && !end) {
            return;
        }
        self.last = Some(p);
        // Zoomed out since pen-down, one step may cross a great many of its cells.
        while self.points.len() >= MAX_POINTS || self.visits(moved) > MAX_VISITS {
            if !self.coarsen() {
                return;
            }
        }
        let (fade, reach, cell) = (self.fade(), self.reach(), self.cell);
        // A ring of clear points past the fade closes the cells it ends in.
        let ring = reach + 1.5 * cell;
        let range = |a: f64, b: f64| ((a.min(b) - ring) / cell).floor() as i64..=((a.max(b) + ring) / cell).ceil() as i64;
        let (dx, dy) = (p[0] - from[0], p[1] - from[1]);
        let len = dx * dx + dy * dy;
        for j in range(from[1], p[1]) {
            // Only the part of the step that this row is near, so a long slanting one costs its
            // length and not its bounding box.
            let y = j as f64 * cell;
            let (mut t0, mut t1) = (0.0, 1.0);
            if dy != 0.0 {
                let (a, b) = ((y - ring - from[1]) / dy, (y + ring - from[1]) / dy);
                (t0, t1) = (a.min(b).max(0.0), a.max(b).min(1.0));
            }
            if t0 > t1 {
                continue;
            }
            for i in range(from[0] + dx * t0, from[0] + dx * t1) {
                let at = [i as f64 * cell, y];
                let t = if len > 0.0 { (((at[0] - from[0]) * dx + (at[1] - from[1]) * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
                let far = length(at[0] - from[0] - dx * t, at[1] - from[1] - dy * t);
                if far <= ring {
                    self.put((i, j), at, ((reach - far) / fade).clamp(0.0, 1.0) as f32);
                }
            }
        }
    }

    fn fade(&self) -> f64 {
        self.softness.max(self.cell / 2.0)
    }

    /// The bytes it holds; its lookup at twice its entries, for its nodes' slack.
    fn bytes(&self) -> u64 {
        let points = self.points.capacity() * size_of::<([f64; 2], f32)>();
        let index = 2 * self.index.len() * size_of::<((i64, i64), u32)>();
        (points + index + self.cells.capacity() * size_of::<[u32; 4]>()) as u64
    }

    /// How far from the pen's path it colours.
    fn reach(&self) -> f64 {
        self.radius + self.fade() / 2.0
    }

    /// About how many lattice points a step `moved` map units long looks at, at most.
    fn visits(&self, moved: f64) -> f64 {
        let ring = 2.0 * (self.reach() / self.cell + 2.5);
        (moved / self.cell + ring) * ring * 2.0
    }

    /// Keeps every other lattice point of every other row; whether it could: the lattice stays
    /// finer than the brush.
    fn coarsen(&mut self) -> bool {
        if self.cell * 2.0 > self.radius {
            return false;
        }
        self.cell *= 2.0;
        self.cells.clear();
        let was = std::mem::take(&mut self.points);
        for ((i, j), k) in std::mem::take(&mut self.index) {
            if i % 2 == 0
                && j % 2 == 0
                && let Some(&(at, strength)) = was.get(k as usize)
            {
                self.put((i / 2, j / 2), at, strength);
            }
        }
        true
    }

    /// Makes the lattice point `key` at least `strength` strong, and adds the cells it completes.
    fn put(&mut self, key: (i64, i64), at: [f64; 2], strength: f32) {
        if let Some(point) = self.index.get(&key).and_then(|&k| self.points.get_mut(k as usize)) {
            point.1 = point.1.max(strength);
            return;
        }
        let Ok(new) = u32::try_from(self.points.len()) else { return };
        self.points.push((at, strength));
        self.index.insert(key, new);
        for (i, j) in [(key.0 - 1, key.1 - 1), (key.0, key.1 - 1), (key.0 - 1, key.1), key] {
            let corner = |di: i64, dj: i64| self.index.get(&(i + di, j + dj)).copied();
            if let (Some(a), Some(b), Some(c), Some(d)) = (corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)) {
                self.cells.push([a, b, c, d]);
            }
        }
    }
}

/// How strong a stroke whose core is `core` is at each lattice point, `cell` apart, column by column from `from`: 1 in
/// it, then fading to nothing `fade` away; `None` once cancelled.
fn strengths(core: &MultiPolygon, cell: f64, fade: f64, [i0, j0]: [i64; 2], [nx, ny]: [usize; 2], cancel: &CancelToken) -> Option<Vec<f32>> {
    let mut out = vec![0.0f32; nx * ny];
    // In lattice steps from the first point.
    let on = |p: &fantasymapcraft_geom::GridPoint| {
        let q = QUANTA_PER_MU as f64 * cell;
        [p.x as f64 / q - i0 as f64, p.y as f64 / q - j0 as f64]
    };
    let rings: Vec<Vec<[f64; 2]>> = core.rings().map(|r| r.points().iter().map(on).collect()).collect();
    let column = |x: f64| x.max(0.0) as usize;
    // Inside: between the crossings of each column, by winding.
    let mut crossings: Vec<Vec<(f64, i32)>> = vec![Vec::new(); nx];
    for ring in &rings {
        for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
            let (lo, hi, way) = if a[0] < b[0] { (a, b, 1) } else { (b, a, -1) };
            for i in column(lo[0].ceil())..column(hi[0].ceil()).min(nx) {
                let t = (i as f64 - lo[0]) / (hi[0] - lo[0]);
                if let Some(at) = crossings.get_mut(i) {
                    at.push((lo[1] + (hi[1] - lo[1]) * t, way));
                }
            }
        }
    }
    for (i, at) in crossings.iter_mut().enumerate() {
        at.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut winding = 0;
        for w in at.windows(2) {
            winding += w[0].1;
            if winding != 0 {
                for j in column(w[0].0.ceil())..column(w[1].0.floor() + 1.0).min(ny) {
                    out[i * ny + j] = 1.0;
                }
            }
        }
    }
    // Outside: by the distance to the nearest piece of the edge, in pieces of half a cell or more.
    let fade = fade / cell;
    for ring in &rings {
        let Some(&first) = ring.first() else { continue };
        let mut from = first;
        for (k, &to) in ring.iter().skip(1).chain([&first]).enumerate() {
            let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
            let len = dx * dx + dy * dy;
            if len < 0.25 && k + 1 < ring.len() {
                continue;
            }
            if cancel.is_cancelled() {
                return None;
            }
            for i in column((from[0].min(to[0]) - fade).ceil())..column((from[0].max(to[0]) + fade).floor() + 1.0).min(nx) {
                for j in column((from[1].min(to[1]) - fade).ceil())..column((from[1].max(to[1]) + fade).floor() + 1.0).min(ny) {
                    let (x, y) = (i as f64 - from[0], j as f64 - from[1]);
                    let t = if len > 0.0 { ((x * dx + y * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
                    let strength = (1.0 - length(x - dx * t, y - dy * t) / fade) as f32;
                    if let Some(s) = out.get_mut(i * ny + j) {
                        *s = s.max(strength);
                    }
                }
            }
            from = to;
        }
    }
    Some(out)
}

impl super::Canvas {
    /// What the Biome brush's strokes under and after the pen hold.
    pub(super) fn sweeps_bytes(&self) -> u64 {
        self.sweeps.iter().map(Sweep::bytes).fold(0, u64::saturating_add)
    }

    /// Whether `sweep` is still to be drawn: its pen is down, or the tiles on screen do not show
    /// its edit yet.
    fn sweep_waits(&self, sweep: &Sweep) -> bool {
        let Some(lifted) = sweep.lifted else { return true };
        !lifted.shown_by.is_some_and(|by| self.shows_by(by))
    }

    /// Whether every tile on screen is drawn, from generation `by` or later.
    pub(super) fn shows_by(&self, by: u64) -> bool {
        let tiles = &self.outstanding;
        tiles.drawn_at.is_some_and(|at| at >= by) && tiles.missing + tiles.stale == 0
    }

    /// Draws the Biome brush's strokes over the canvas.
    pub(super) fn draw_sweeps(&self, painter: &egui::Painter, rect: egui::Rect) {
        for sweep in self.sweeps.iter().filter(|s| !s.lattice.points.is_empty() && self.sweep_waits(s)) {
            painter.add(sweep.mesh(|p| self.to_screen(rect, p)));
        }
    }

    /// An undo: no lifted stroke waits for the map to show it.
    pub(super) fn drop_lifted_sweeps(&mut self) {
        self.sweeps.retain(|s| s.lifted.is_none());
    }
}

impl Editor {
    /// The Biome brush: what it paints, how wide and how soft.
    pub fn biome_brush(&self) -> &Wash {
        self.painting.biome.wash(Brush::Biome)
    }

    /// `brush`, one that washes, likewise.
    pub fn wash_brush(&self, brush: Brush) -> &Wash {
        self.painting.biome.wash(brush)
    }

    /// Whether the Biome brush's last strokes are drawn over the canvas still (tests).
    pub fn biome_previews(&self) -> usize {
        self.canvas.sweeps.iter().filter(|s| self.canvas.sweep_waits(s)).count()
    }

    /// How strong the stroke under the pen is drawn at map point `at`, 0 to 1 (tests); `None` while none is.
    #[doc(hidden)]
    pub fn biome_stroke_at(&self, [x, y]: [f64; 2]) -> Option<f32> {
        let lattice = &self.canvas.sweeps.last().filter(|s| s.lifted.is_none())?.lattice;
        let key = ((x / lattice.cell).round() as i64, (y / lattice.cell).round() as i64);
        Some(lattice.index.get(&key).and_then(|&k| lattice.points.get(k as usize)).map_or(0.0, |p| p.1))
    }

    /// Whether every stroke drawn over the canvas has the rough edge of all of it, or none is to come (tests).
    #[doc(hidden)]
    pub fn biome_edges_made(&self) -> bool {
        self.canvas.sweeps.iter().filter_map(|s| s.rough.as_ref()).all(Rough::is_done)
    }

    /// Waits at most `within` for each rough edge being made (tests): whether none is being made now. The next frame
    /// takes them.
    #[doc(hidden)]
    pub fn wait_for_biome_edges(&mut self, within: std::time::Duration) -> bool {
        self.canvas.sweeps.iter_mut().filter_map(|s| s.rough.as_mut()).all(|rough| {
            let Some((worker, _)) = rough.running.as_ref().filter(|_| rough.taken.is_none()) else { return true };
            rough.taken = worker.wait(within);
            rough.taken.is_some()
        })
    }

    /// The colour the map draws biome `colour` in; its plain ground for Erase.
    pub(crate) fn biome_colour(&self, colour: Option<Role>) -> Colour {
        let role = colour.unwrap_or(Role::Ground);
        self.session
            .look()
            .map_or(Colour([0x80, 0x80, 0x80, 0xff]), |look| fantasymapcraft_derive::ground_colour(self.session.packs(), look, &self.map_changes(), role))
    }

    /// The top of an outcrop, as `derive` draws it.
    fn outcrop_colour(&self) -> Colour {
        let (mut top, stone) = (self.biome_colour(Some(Role::Surround)), self.biome_colour(Some(Role::Stone)));
        for (c, s) in top.0.iter_mut().zip(stone.0).take(3) {
            *c = (f64::from(*c) + (f64::from(s) - f64::from(*c)) * 0.6).round() as u8;
        }
        top
    }

    /// The colour `what` is drawn in on the map, for a swatch and under the pen; the plain ground's for Erase.
    pub(crate) fn wash_colour(&self, what: Option<Paint>) -> Colour {
        use SurfaceKind as S;
        let of = |role| self.biome_colour(Some(role));
        // As `derive` draws a Battle map's ground.
        let between = |a: Colour, b: Colour, t: f64| {
            let mut c = a;
            for (c, b) in c.0.iter_mut().zip(b.0).take(3) {
                *c = (f64::from(*c) + (f64::from(b) - f64::from(*c)) * t).round() as u8;
            }
            c
        };
        let black = Colour([0, 0, 0, u8::MAX]);
        let earth = || between(between(of(Role::Stone), of(Role::Planks), 0.55), black, 0.16);
        match what {
            Some(Paint::Biome(role)) => of(role),
            Some(Paint::Ground(S::Grass)) => of(Role::Green),
            Some(Paint::Ground(S::Dirt)) => earth(),
            Some(Paint::Ground(S::Bog)) => between(between(earth(), of(Role::Green), 0.85), black, 0.3),
            Some(Paint::Ground(S::Stone)) => of(Role::Stone),
            Some(Paint::Ground(S::Water)) => of(Role::Water),
            Some(Paint::Ground(S::DeepWater)) => between(of(Role::Water), of(Role::WaterEdge), 0.9),
            Some(Paint::Ground(S::Rock)) => of(Role::Surround),
            Some(Paint::Ground(_)) => of(Role::Floor),
            None if self.cell_mu().is_some() => of(Role::Stone),
            None => self.biome_colour(None),
        }
    }

    /// Chooses what `brush` paints (the context bar).
    pub(crate) fn set_wash(&mut self, brush: Brush, what: Option<Paint>) {
        let wash = self.painting.biome.wash_mut(brush);
        wash.what = what;
        wash.last = what.unwrap_or(wash.last);
        self.say(match (what, brush) {
            (Some(what), Brush::Biome) => trf("Ground colour: {name}.", &[("name", tr(what.name()))]),
            (Some(what), _) => trf("{brush}: {what}.", &[("brush", tr(brush.name())), ("what", tr(what.name()))]),
            (None, _) => {
                let (name, takes) = self.erase_words(brush);
                format!("{}: {}", tr(name), tr(takes))
            }
        });
    }

    /// The brush that washes whose settings the tool in hand goes by: it, or the one its Eraser undoes.
    pub(crate) fn wash_in_hand(&self) -> Brush {
        self.stroke_of().filter(|b| b.washes()).or_else(|| self.active_core().and_then(Brush::wash_of)).unwrap_or(Brush::Biome)
    }

    /// The footprint's radius now, in map units.
    fn biome_radius(&self) -> f64 {
        // The land layer's Eraser is as wide on the ground's colours as on land.
        let radius = if self.painting.brush == Some(Brush::Sea) { self.brush_width().map(|w| w / 2.0) } else { None };
        radius.unwrap_or(RADIUS_PT * self.painting.factor()).clamp(MIN_RADIUS_MU, MAX_RADIUS_MU)
    }

    /// Lets go of the lifted strokes the canvas shows by now, and of those whose edit was
    /// withdrawn or failed, and brings the rough edges of the rest on; once a frame, before the canvas draws `view`.
    pub(crate) fn settle_biomes(&mut self, ctx: &egui::Context, view: ViewId) {
        if self.canvas.sweeps.is_empty() {
            return;
        }
        let now = self.host.monotonic.now().as_secs_f64() * 1000.0;
        // The tiles of a view the canvas has not drawn are the next generation's.
        let by = self.canvas.generation() + u64::from(self.canvas.shown_view() != Some(view));
        let mut sweeps = std::mem::take(&mut self.canvas.sweeps);
        sweeps.retain_mut(|s| {
            let Some(lifted) = s.lifted.as_mut() else { return true };
            if lifted.shown_by.is_none() && self.session.drawn_has(lifted.tx) {
                lifted.shown_by = Some(by);
            }
            let gone = matches!(self.session.state(lifted.tx), None | Some(TxState::Cancelled | TxState::Failed));
            let in_time = now < lifted.until_ms;
            !gone && in_time && self.canvas.sweep_waits(s)
        });
        let mut unshown = None;
        for sweep in &mut sweeps {
            unshown = sweep.settle_edge(ctx).filter(|_| sweep.lifted.is_none()).or(unshown);
        }
        self.canvas.sweeps = sweeps;
        // What is kept of an edge is on the canvas's account before the memory it was made in is given back.
        self.session.set_cache_bytes(self.cached_bytes());
        self.canvas.sweeps.iter_mut().filter_map(|s| s.rough.as_mut()).for_each(|r| r.spent = None);
        for i in 0..self.canvas.sweeps.len() {
            let due = self.canvas.sweeps.get(i).and_then(|s| s.rough.as_ref()).filter(|r| r.is_due()).map(|r| (r.map.clone(), r.bytes()));
            let Some((map, bytes)) = due else { continue };
            let work = self.reserve_beside(Kind::RoughStroke, &map, bytes);
            if let Some(sweep) = self.canvas.sweeps.get_mut(i)
                && let Some(rough) = &mut sweep.rough
            {
                unshown = rough.start(ctx, work).filter(|_| sweep.lifted.is_none()).or(unshown);
            }
        }
        match unshown {
            Some(Unshown::TooLong) => {
                self.say(tr("This stroke is too long to show its rough edge as you draw: the map shows it once you lift the pen."));
            }
            Some(Unshown::NoRoom) => {
                self.say(tr("There is too little memory left to show the rough edge as you draw: the map shows it once you lift the pen."));
            }
            Some(Unshown::Failed) => self.say(tr("The rough edge could not be made as you draw: the map shows it once you lift the pen.")),
            None => {}
        }
    }

    /// Withdraws the stroke being drawn; whether there was one.
    pub(crate) fn cancel_biome(&mut self) -> bool {
        self.canvas.sweeps.retain(|s| s.lifted.is_some());
        self.painting.biome.stroke.take().is_some()
    }

    /// The Biome brush's frame: its samples, stamped as a stroke's, kept while the pen is down and
    /// sent at pen-up.
    pub(crate) fn draw_biome(&mut self, pens: &[Pen]) {
        let now = self.host.monotonic.now().as_secs_f64() * 1000.0;
        let positional = pens.iter().filter(|p| matches!(p, Pen::Down(_) | Pen::Move(_) | Pen::Up(Some(_)))).count();
        let mut times = self.painting.stamper.stamp(positional, now).into_iter();
        for pen in pens {
            match *pen {
                Pen::Down(p) => {
                    let t = times.next().unwrap_or(now);
                    self.finish_biome();
                    if self.begin_biome() {
                        self.add_biome_sample(p, t);
                    } else {
                        self.canvas.end_gesture();
                    }
                }
                Pen::Move(p) => {
                    let t = times.next().unwrap_or(now);
                    self.add_biome_sample(p, t);
                }
                Pen::Up(at) => {
                    if let Some(p) = at {
                        let t = times.next().unwrap_or(now);
                        // A lift where the pen already is adds nothing.
                        if self.painting.biome.stroke.as_ref().is_some_and(|s| s.samples.last().is_none_or(|l| [l.x, l.y] != p)) {
                            self.add_biome_sample(p, t);
                        }
                    }
                    self.finish_biome();
                }
                Pen::Cancel => {
                    if self.cancel_biome() {
                        self.say(tr("Stroke cancelled."));
                    }
                }
            }
        }
    }

    /// Pen-down: whether the stroke may begin; a refusal is said.
    fn begin_biome(&mut self) -> bool {
        let Some(map) = self.session.view().0.cloned() else { return false };
        let map = &map;
        // The Eraser's, or the brush's own Erase.
        let of = self.wash_in_hand();
        let wash = *self.painting.biome.wash(of);
        let erase = self.painting.brush.is_some_and(Brush::is_eraser) || wash.what.is_none();
        if !erase && of == Brush::Biome && land_target(map, None).is_none() {
            self.warn(tr("There is no land to colour yet: paint land with the Land brush first."));
            return false;
        }
        let core = of.core();
        if self.refused_there(core, erase) {
            return false;
        }
        if !erase && self.worked_locked(core) {
            self.warn(trf("The {layer} layer is locked: the brush paints nothing there.", &[("layer", &self.worked_name(core))]));
            return false;
        }
        let radius = self.biome_radius();
        let what = wash.what.filter(|_| !erase);
        let softness = if what.is_some_and(Paint::may_fade) { wash.softness.min(radius) } else { 0.0 };
        let (roughness, scale) = (wash.roughness, radius / RADIUS_PT * self.painting.spray.pixel_scale);
        let stroke = Stroke { samples: Vec::new(), what, of, softness, roughness, radius, scale, full: false };
        let mut sweep = Sweep::new(self.wash_colour(what), radius, softness, self.canvas.shown_scale);
        if what == Some(Paint::Ground(SurfaceKind::Rock)) {
            let most = fantasymapcraft_derive::OUTCROP_CELLS as f64 * map.cell_side() as f64 / QUANTA_PER_MU as f64;
            sweep.outcrop = Some((self.outcrop_colour(), most));
        }
        if roughness > 0.0 {
            // Fine enough for its notches.
            let finest = sweep.lattice.cell.min((radius / 12.0).max(3.0 / self.canvas.shown_scale)).max(radius / 64.0);
            sweep.lattice.cell = finest;
            let mut rough = Rough::new(stroke.asked(), map.clone(), finest);
            rough.hold = Arc::clone(&self.canvas.select.hold);
            sweep.rough = Some(rough);
        }
        self.painting.biome.stroke = Some(stroke);
        self.canvas.sweeps.push(sweep);
        true
    }

    /// Adds a sample to the stroke and what is drawn of it, up to [`MAX_SAMPLES`] (said once).
    fn add_biome_sample(&mut self, p: [f64; 2], t_ms: f64) {
        let b = &mut self.painting.biome;
        let Some(s) = b.stroke.as_mut() else { return };
        if s.samples.len() >= MAX_SAMPLES {
            if !std::mem::replace(&mut s.full, true) {
                self.warn(tr("This stroke is as long as one can be, so it grows no further: lift the pen to paint it, then paint on."));
            }
            return;
        }
        let sample = SampleParam { t_ms: Some(t_ms), x: p[0], y: p[1], scale: Some(s.scale), pressure: None, tilt: None, twist: None };
        s.samples.push(sample);
        let radius = s.radius;
        if let Some(sweep) = self.canvas.sweeps.last_mut() {
            sweep.add(sample);
            // Where it meets a cliff that is there, it is a part of that.
            if sweep.outcrop.is_some()
                && let Some([lo, hi]) = self.session.view().0.and_then(|map| fantasymapcraft_tools::surface::rock_near(map, p, radius))
            {
                let was = sweep.joins.unwrap_or([lo, hi]);
                sweep.joins = Some([[was[0][0].min(lo[0]), was[0][1].min(lo[1])], [was[1][0].max(hi[0]), was[1][1].max(hi[1])]]);
            }
        }
    }

    /// Whether water of a map made before water had a layer of its own lies on Ground where a stroke `radius` map units round went.
    fn older_water_under(&self, path: &[SampleParam], radius: f64) -> bool {
        let Some(map) = self.session.view().0 else { return false };
        let quanta = |mu: f64| (mu * QUANTA_PER_MU as f64) as i64;
        let ids = map.layer(CoreKind::BattleGround).into_iter().flat_map(|c| c.nodes.iter()).flat_map(|n| n.objects().iter());
        let water = ids.filter_map(|id| match map.object(*id)?.payload() {
            fantasymapcraft_doc::Payload::Surface(s) if matches!(s.kind, SurfaceKind::Water | SurfaceKind::DeepWater) => s.area.bounds(),
            _ => None,
        });
        let near = |b: &fantasymapcraft_geom::GridRect, s: &SampleParam| {
            let (x, y, r) = (quanta(s.x), quanta(s.y), quanta(radius));
            (b.min().x - r..=b.max().x + r).contains(&x) && (b.min().y - r..=b.max().y + r).contains(&y)
        };
        water.into_iter().any(|b| path.iter().any(|s| near(&b, s)))
    }

    /// Pen-up: the stroke as one `biome.paint` edit, said with what it did; a refusal is said
    /// instead (rule 15) and nothing is kept.
    pub(crate) fn finish_biome(&mut self) {
        let Some(stroke) = self.painting.biome.stroke.take() else { return };
        let sweep = self.canvas.sweeps.pop();
        let Some(first) = stroke.samples.first().copied() else { return };
        let near = 5.0 / self.canvas.shown_scale;
        let click = stroke.samples.iter().all(|s| length(s.x - first.x, s.y - first.y) <= near);
        let path = if click { &stroke.samples[..1] } else { &stroke.samples[..] };
        let samples: Vec<Value> = path.iter().map(|s| json!({ "t_ms": s.t_ms, "x": s.x, "y": s.y, "scale": s.scale })).collect();
        let mut params = json!({ "device": "mouse", "samples": samples, "radius": stroke.radius });
        match stroke.what {
            Some(Paint::Biome(role)) => {
                params["colour"] = json!(role.as_str());
                params["softness"] = json!(stroke.softness);
            }
            Some(Paint::Ground(kind)) => {
                params["kind"] = json!(kind);
                params["softness"] = json!(stroke.softness);
            }
            None => {
                params["erase"] = json!(true);
                // What lies on the other layers stays: the ground under a stream.
                if stroke.of != Brush::Biome {
                    let core = stroke.of.core();
                    params["core"] = json!(core.id());
                }
            }
        }
        self.name_worked(&mut params, stroke.of.core());
        if stroke.roughness > 0.0 {
            params["roughness"] = json!(stroke.roughness);
        }
        let older = stroke.what.is_none() && stroke.of == Brush::Water && self.older_water_under(path, stroke.radius);
        let older = older.then(|| tr("Some water there lies on Ground, as older maps have it: the Eraser on Ground takes it away."));
        let Some(value) = self.edit(stroke.of.command(), params) else { return };
        // The edit just admitted is the newest pending one.
        let tx = self.pending.last().map(|p| p.tx);
        if let (Some(mut sweep), Some(tx)) = (sweep, tx) {
            let until_ms = self.host.monotonic.now().as_secs_f64() * 1000.0 + LINGER_MS;
            sweep.lift(path, Lifted { tx, shown_by: None, until_ms });
            self.canvas.sweeps.push(sweep);
        }
        let mut said = match stroke.what {
            Some(Paint::Ground(kind)) => trf("Painted {biome}.", &[("biome", &tr(kind_name(kind)).to_lowercase())]),
            Some(what) => trf("Painted {biome}.", &[("biome", &tr(what.name()).to_lowercase())]),
            None => match stroke.of {
                Brush::Ground => tr("Took ground away along the stroke.").to_owned(),
                Brush::Water => tr("Took water away along the stroke.").to_owned(),
                Brush::Cliff => tr("Took cliff away along the stroke.").to_owned(),
                _ => tr("Erased ground colours along the stroke.").to_owned(),
            },
        };
        if let Some(Paint::Ground(kind)) = stroke.what
            && let Some(more) = over_water(kind, &value)
        {
            said = format!("{said} {more}");
        }
        if let Some(n) = value.get("locked").and_then(Value::as_u64).filter(|n| *n > 0) {
            let (one, many) = if stroke.of == Brush::Biome {
                ("{n} locked ground colour under the stroke was left as it is.", "{n} locked ground colours under the stroke were left as they are.")
            } else {
                ("{n} locked area under the stroke was left as it is.", "{n} locked areas under the stroke were left as they are.")
            };
            said = format!("{said} {}", message(&fantasymapcraft_base::Message::plural(one, many, n)));
        }
        if let Some(older) = older {
            let took = ["cut", "removed"].iter().any(|k| value.get(*k).and_then(Value::as_u64).is_some_and(|n| n > 0));
            // A warning is said though nothing changed.
            return self.warn_edit(if took { format!("{said} {older}") } else { older.to_owned() });
        }
        // It joins the water it meets, wherever that lies.
        let object = value.get("object").and_then(Value::as_u64).and_then(fantasymapcraft_base::ObjectId::from_raw);
        let lies = object.zip(self.session.view().0).and_then(|(id, map)| crate::app::cores_of(map, &[id]).first().map(|c| c.1));
        if stroke.what.is_some() && stroke.of == Brush::Water && lies == Some(CoreKind::BattleGround) {
            said = format!("{said} {}", tr("It joined water that lies on Ground, as older maps have it, and is counted there."));
        }
        self.say_edit(said);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stroke_under_the_pen_is_full_inside_half_on_its_edge_and_gone_past_its_fade() {
        let mut sweep = Lattice::new(40.0, 20.0, 1.0);
        sweep.to([0.0, 0.0], false);
        sweep.to([100.0, 0.0], false);
        sweep.to([100.0, 0.0], true);
        let strengths = |from: f64, to: f64| {
            let out = |p: [f64; 2]| length(p[0] - p[0].clamp(0.0, 100.0), p[1]);
            let inside: Vec<f32> = sweep.points.iter().filter(|(p, _)| (from..to).contains(&out(*p))).map(|(_, s)| *s).collect();
            assert!(!inside.is_empty());
            inside
        };
        assert!(strengths(0.0, 30.0).iter().all(|s| *s == 1.0));
        assert!(strengths(38.0, 42.0).iter().all(|s| (0.35..=0.65).contains(s)));
        assert!(strengths(50.1, 1000.0).iter().all(|s| *s == 0.0));
        // Every cell drawn has all its corners, so the fade ends at nothing all round.
        let edge = sweep.cells.iter().flatten().map(|&k| sweep.points[k as usize]).filter(|(_, s)| *s == 0.0);
        assert!(edge.count() > 0);
    }

    /// A cliff under the pen is as pale as the outcrop it would be, until it is as long as a mass, by itself or with the one it joins.
    #[test]
    fn a_cliff_under_the_pen_is_pale_until_it_is_a_mass() {
        let (dark, pale) = (Colour([10, 10, 10, 255]), Colour([200, 200, 200, 255]));
        let mut sweep = Sweep::new(dark, 40.0, 0.0, 1.0);
        sweep.outcrop = Some((pale, 256.0));
        let is_pale = |sweep: &Sweep| sweep.mesh(|[x, y]| egui::pos2(x as f32, y as f32)).vertices.iter().map(|v| v.color.r()).max().unwrap() > 50;
        let at = |x: f64| SampleParam { t_ms: None, x, y: 0.0, scale: None, pressure: None, tilt: None, twist: None };
        sweep.add(at(0.0));
        sweep.add(at(100.0));
        assert!(is_pale(&sweep));
        sweep.joins = Some([[-300.0, -40.0], [-30.0, 40.0]]);
        assert!(!is_pale(&sweep));
        sweep.joins = None;
        sweep.add(at(200.0));
        assert!(!is_pale(&sweep));
    }

    /// Each kind of ground the Area tool draws and the brushes paint is called what it is where water runs on over it, and planks lead to Floors,
    /// where they make a bridge.
    #[test]
    fn what_water_runs_over_is_called_what_it_is() {
        use SurfaceKind as S;
        let runs = json!({ "water_runs_on": true });
        for (kind, word) in [
            (S::Dirt, "path"),
            (S::Stone, "stone"),
            (S::Grass, "grass"),
            (S::Bog, "bog"),
            (S::Flagstone, "flagstones"),
            (S::Planks, "planks"),
            (S::Pit, "pit"),
            (S::Rock, "cliff"),
        ] {
            let said = over_water(kind, &runs).unwrap();
            assert!(said.starts_with("The water runs on") && said.contains(word), "{kind:?}: {said}");
            assert_eq!((said.contains("bridge"), said.contains("ford")), (kind == S::Planks, kind == S::Dirt), "{kind:?}: {said}");
            assert_eq!(over_water(kind, &json!({})), None);
        }
        assert!(over_water(S::Rock, &json!({ "covers_water": true })).unwrap().contains("covers water"));
    }

    /// A stroke begun far in and carried on far out: each step costs a bounded part of its
    /// length, and the preview still covers where the pen went.
    #[test]
    fn a_step_across_a_great_many_cells_makes_the_preview_coarser_and_still_covers_it() {
        let mut sweep = Lattice::new(2.0, 0.5, 256.0);
        sweep.to([0.0, 0.0], false);
        let fine = sweep.cell;
        sweep.to([1000.0, 900.0], true);
        assert!(sweep.cell > fine && sweep.cell <= sweep.radius);
        assert!(sweep.points.len() < 2 * MAX_POINTS);
        for k in 0..=20 {
            let at = [f64::from(k) * 50.0, f64::from(k) * 45.0];
            assert!(sweep.points.iter().any(|(p, s)| *s == 1.0 && length(p[0] - at[0], p[1] - at[1]) < 2.0), "{at:?}");
        }
        // Past what its coarsest lattice holds, it stops instead of going on for ever.
        sweep.to([2.0e6, 0.0], true);
        assert!(sweep.points.len() < 2 * MAX_POINTS);
    }

    /// A band `wide` on each side along the diagonal from the map's middle to (`far`, `far`), in map units.
    fn diagonal(far: f64, wide: f64) -> MultiPolygon {
        let at = |x: f64, y: f64| fantasymapcraft_geom::GridPoint::new((x * 1024.0) as i64, (y * 1024.0) as i64);
        let ring = [at(-wide, wide), at(wide, -wide), at(far + wide, far - wide), at(far - wide, far + wide)];
        MultiPolygon::from_loops(&[ring], &fantasymapcraft_base::Limits::default(), &fantasymapcraft_geom::BooleanBudget::default()).unwrap()
    }

    /// Every point lies where its key says at the lattice's one spacing, and every cell joins four neighbours.
    fn assert_one_spacing(lattice: &Lattice) {
        let cell = lattice.cell;
        assert_eq!(lattice.index.len(), lattice.points.len());
        for (&(i, j), &k) in &lattice.index {
            let at = lattice.points[k as usize].0;
            assert!(length(at[0] - i as f64 * cell, at[1] - j as f64 * cell) < cell * 1e-6, "{at:?} is not at ({i}, {j}) times {cell}");
        }
        for c in &lattice.cells {
            let [a, b, c, d] = c.map(|k| lattice.points[k as usize].0);
            assert!([(a, b), (b, c), (c, d), (d, a)].iter().all(|(p, q)| (length(p[0] - q[0], p[1] - q[1]) - cell).abs() < cell * 1e-6));
        }
    }

    /// A diagonal of 1,200 radii each way has a box no lattice covers: it has no edge to show, and the stroke drawn goes on
    /// round at its own spacing. One that a coarser lattice covers is taken at that one's.
    #[test]
    fn a_rough_edge_too_wide_to_show_leaves_the_stroke_as_it_is_drawn() {
        let (radius, softness) = (4.0, 2.0);
        let cancel = CancelToken::new();
        assert!(Lattice::rough(&diagonal(1200.0 * radius, radius), radius, softness, 0.4, None, &cancel).is_none());

        let mut session = fantasymapcraft_engine::Session::new();
        let authority = fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::Caller::Ui);
        let registry = fantasymapcraft_tools::registry().unwrap();
        registry.invoke(&mut session, "map.new", json!({ "kind": "world" }), &authority, &cancel, &fantasymapcraft_derive::NoProgress).unwrap();
        let mut sweep = Sweep::new(Colour([0, 0, 0, 0xff]), radius, softness, 8.0);
        let asked = PaintBiome {
            colour: Some("biome_grass".to_owned()),
            erase: false,
            device: DeviceParam::Mouse,
            samples: Vec::new(),
            default_scale: None,
            radius,
            softness: Some(softness),
            roughness: Some(1.0),
            seed: None,
            layer: None,
        };
        sweep.rough = Some(Rough::new(asked, session.map().unwrap().clone(), 0.4));
        let to = |sweep: &mut Sweep, k: f64| {
            sweep.add(SampleParam { t_ms: Some(k), x: k * radius, y: k * radius, scale: Some(1.0), pressure: None, tilt: None, twist: None })
        };
        (0..=8).for_each(|k| to(&mut sweep, f64::from(k)));
        let (cell, points) = (sweep.lattice.cell, sweep.lattice.points.clone());
        sweep.rough.as_mut().unwrap().taken = Some(Ok((Edge::TooWide, None)));
        sweep.rough.as_mut().unwrap().running = Some((Worker::start("none", |_| (Edge::Refused, None)).unwrap(), 9));
        let ctx = egui::Context::default();
        assert_eq!(sweep.settle_edge(&ctx), Some(Unshown::TooLong), "it says so");
        assert_eq!((sweep.lattice.cell, &sweep.lattice.points), (cell, &points));
        (9..=1200).step_by(7).for_each(|k| to(&mut sweep, f64::from(k)));
        assert_one_spacing(&sweep.lattice);
        assert_eq!(sweep.settle_edge(&ctx), None, "and once");
        // A worker that ends with nothing is said too, in words of its own.
        let rough = sweep.rough.as_mut().unwrap();
        rough.given_up = false;
        rough.taken = Some(Err("gone".to_owned()));
        rough.running = Some((Worker::start("none", |_| (Edge::Refused, None)).unwrap(), 9));
        assert_eq!(sweep.settle_edge(&ctx), Some(Unshown::Failed));
        assert_eq!(sweep.settle_edge(&ctx), None, "and once");

        let fits = Lattice::rough(&diagonal(300.0 * radius, radius), radius, softness, 0.4, None, &cancel).unwrap();
        assert!(fits.cell > 0.4);
        assert_one_spacing(&fits);
    }
}
