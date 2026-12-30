//! The shapes of `ink.vale` and `pencil.vale`: loose houses, bold hills, tents, boulders, a ploughed field, an open
//! broadleaf and a ring of low stones, for valleys and farmland. Both World hands draw the same shapes, each from its own
//! seeds: this module says where everything stands and which of its faces are lit, dark or roofed ([`Figure`]);
//! [`super::ink::vale`] and [`super::pencil::vale`] say what a face or a line is drawn with. Seen from the front and a little
//! above, the light from the upper left.
//!
//! - **cottages**: `count` small houses lying free of each other, with no wall, tower or ground line. Each shows a gable end
//!   and a long side, one time in two the other way round; the face to the right is the dark one. They gather round the
//!   middle of an oval, each kept clear of the others by a gap; with the `extra` chance a lane winds through them.
//! - **hills**: one arc, or two, drawn as with a loaded brush: a heavy line that swells past its crest and runs out to a point
//!   at both feet, a dry streak in its tail. The ground under it is open.
//! - **tents**: one to three, ridge tents with their flaps open or round ones under a pointed roof (the `extra` chance),
//!   canvas pale, the side away from the light dark.
//! - **boulders**: one or two rough stones, the smaller in front, each broken by an edge between its lit and its dark face.
//! - **field**: `count` furrows running away from the viewer and closing up as they go, the earth thrown up along each dark;
//!   with the `extra` chance a second, smaller piece lies against the first, ploughed across it.
//! - **tree**: a broadleaf of `count` separate clumps of leaves on a trunk that forks below them, so that its boughs show
//!   between the clumps; its outline is broken on the lit side.
//! - **ring**: `count` low stones evenly round an oval, the far ones smaller, on a worn circle; with the `extra` chance one
//!   has fallen.
//! - **clustered** ([`clustered`]): `count` larger houses standing close in one cluster or two, some half behind others, a
//!   lane between the clusters and a few houses apart.
//! - **mountain** ([`peaks`]): a low mountain in one of six shapes, by turns, seed after seed, with loose strokes down its shaded side.
//! - **hatched** ([`peaks`]): the same in six more shapes, its shaded side carried by long loose strokes.
//! - **gullied** ([`mod@gullied`]): the hatched mountains' shapes with a short shade under each top, light between them;
//!   the seventh and the eighth are a second table and a second worn top.
//! - **slender** ([`slender`]): a tall narrow conifer of about `count` boughs a side, thinly outlined, in one of four habits.
//! - **bare** and **dry** ([`withered`]): a tree of `count` boughs without its leaves, or with a few brown tufts left.
//! - **serpent**, **leviathan** and **kraken** ([`sea`]): a sea monster in one of four poses, by turns, seed after seed.
//! - **elk**, **stag**, **camel**, **elephant**, **bear**, **lion**, **kangaroo**, **llama** and **penguin** ([`land`]): an animal in one of
//!   four poses; **lighthouse**, **columns** (a temple site) and **pyramid**: a great landmark in one of four shapes; by turns.
//! - **dragon**, **centaur**, **golem**, **warg**, **cyclops**, **watcher** and **mimic** ([`creatures`]): a creature of the old
//!   legends on land, in one of four poses by turns.
//! - **rose** and **corner** ([`ornament`]): a compass rose of eight points with its letters, and a frame corner's ornament.
//! - **close** ([`mod@close`]): `count` larger houses close together, each seen whole. **fine** ([`mod@fine`]): a low mountain in light
//!   broken strokes, in one of six shapes. **pine** ([`mod@pine`]): a tall pine with a high flat crown, in one of four. **dam**, **arches** (a
//!   ruined row of them) and **keep** ([`land`]): a landmark in one of four. All by turns.
//! - **star** and **stepped** ([`plain`]): a solid star with its letters, in one of two shapes, and a frame's corner of straight lines, two
//!   for a frame of one line and two for a double one; by turns.
//!
//! **Inside the box.** Everything is laid out in the room [`Shape`] gives, and [`Shape::check`] refuses numbers whose pieces
//! could not fit in it.

mod close;
mod clustered;
mod creatures;
mod fine;
mod form;
mod gullied;
mod land;
mod ornament;
mod peaks;
mod pine;
mod plain;
mod sea;
mod slender;
mod withered;

use fantasymapcraft_base::Seed;
use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_geom::{BoolOp, GridPoint, MultiPolygon};
/// Which slots here are judged by the place they fill: `check` and an outsider's pack read the same tables.
pub use fantasymapcraft_pack_build::check::{SCATTERED, SPREAD};
use serde::{Deserialize, Serialize};

use super::ink::{Placed, counts, pick, share, within};
use crate::hand::crown::{crown, shade};
use crate::hand::{Hand, HandError, Noise, V, add, combine, length, lerp, mul, perp, pt, region, sub, union_all, unit, v};
use crate::rng::Stream;

/// What is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Cottages,
    Hills,
    Tents,
    Boulders,
    Field,
    Tree,
    Ring,
    Clustered,
    Mountain,
    Bare,
    Dry,
    Rose,
    Corner,
    Serpent,
    Leviathan,
    Kraken,
    Slender,
    Hatched,
    Lighthouse,
    Columns,
    Pyramid,
    Elk,
    Stag,
    Camel,
    Elephant,
    Bear,
    Lion,
    Kangaroo,
    Llama,
    Penguin,
    Dragon,
    Centaur,
    Golem,
    Warg,
    Cyclops,
    Watcher,
    Mimic,
    Close,
    Star,
    Stepped,
    Fine,
    Dam,
    Arches,
    Keep,
    Pine,
    Gullied,
}

impl Kind {
    /// Whether it is seen from above, about a point of its own, whatever view the theme's hand states.
    pub(crate) fn seen_from_above(self) -> bool {
        matches!(self, Kind::Rose | Kind::Star)
    }

    /// Whether it is anchored at its lower left corner rather than the middle of its base.
    pub(crate) fn at_corner(self) -> bool {
        matches!(self, Kind::Corner | Kind::Stepped)
    }

    /// How many times as far apart the pen's samples lie: a sea monster is large, and its many lines are drawn no finer than
    /// they are seen.
    pub(crate) fn coarser(self) -> f64 {
        if self.at_sea() || self.of_legend() { 1.5 } else { 1.0 }
    }

    /// Whether it is one of the creatures that stand on land.
    fn of_legend(self) -> bool {
        matches!(self, Kind::Dragon | Kind::Centaur | Kind::Golem | Kind::Warg | Kind::Cyclops | Kind::Watcher | Kind::Mimic)
    }

    /// Whether it stands in open water.
    fn at_sea(self) -> bool {
        matches!(self, Kind::Serpent | Kind::Leviathan | Kind::Kraken)
    }

    /// Whether it is an animal or one of the great landmarks, in one of four poses or shapes.
    fn on_land(self) -> bool {
        use Kind::{Arches, Bear, Camel, Columns, Dam, Elephant, Elk, Kangaroo, Keep, Lighthouse, Lion, Llama, Penguin, Pyramid, Stag};
        matches!(self, Lighthouse | Columns | Pyramid | Dam | Arches | Keep | Elk | Stag | Camel | Elephant | Bear | Lion | Kangaroo | Llama | Penguin)
    }

    /// The finished `parts` of it: a sea monster's, of so many strokes, those of a tree or a mountain of which a wood or a range holds many, or
    /// a town's houses', without the points that hardly bend an edge.
    pub(crate) fn lighter<R, K>(self, parts: Vec<(R, K, MultiPolygon)>) -> Result<Vec<(R, K, MultiPolygon)>, HandError> {
        if !self.at_sea() && !self.on_land() && !self.of_legend() && !matches!(self, Kind::Slender | Kind::Pine | Kind::Fine | Kind::Close) {
            return Ok(parts);
        }
        parts.into_iter().map(|(role, kind, part)| Ok((role, kind, form::thinned(&part)?))).collect()
    }
}

/// What a slot draws and how large (quanta of the box unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shape {
    pub kind: Kind,
    /// How wide it is, as a share of the box's width, from and to.
    pub width: [f64; 2],
    /// How tall it is above the base, as a share of the box's height above the base, from and to.
    pub height: [f64; 2],
    /// How many of its pieces, from and to (houses, arcs, tents, boulders, furrows, clumps, stones).
    pub count: [u32; 2],
    /// A piece's width, from and to: a house's, a tent's, a boulder's or a stone's; the weight of a hill's brush or a
    /// furrow's stroke; the radius of a clump; a letter's height. A mountain, a corner, a slender conifer and whatever has poses take it as given: it is not used.
    pub size: [f64; 2],
    /// The chance of the kind's extra (see the [module](self) docs).
    pub extra: f64,
}

/// A house's greatest height, as a share of its width.
const HOUSE: f64 = 0.84;
/// A tent's.
const TENT: f64 = 0.98;
/// A boulder's.
const ROCK: f64 = 0.72;

impl Shape {
    /// Refuses, by name, a number out of range or one whose pieces could pass the box.
    pub(crate) fn check(&self, placed: &Placed, hand: &Hand) -> Result<(), String> {
        let (w, base, pen) = (placed.size[0] as f64, placed.base_y as f64, hand.weight);
        let (narrow, low) = (self.width[0] * w, self.height[0] * base);
        let (few, many) = match self.kind {
            Kind::Cottages => (1, 24),
            Kind::Hills => (1, 2),
            Kind::Tents => (1, 3),
            Kind::Boulders => (1, 2),
            Kind::Field => (3, 14),
            Kind::Tree => (3, 7),
            Kind::Ring => (7, 14),
            Kind::Clustered => (3, 24),
            Kind::Mountain | Kind::Hatched => (peaks::SHAPES, peaks::SHAPES),
            Kind::Gullied => (gullied::SHAPES, gullied::SHAPES),
            Kind::Slender => (4, 12),
            Kind::Bare | Kind::Dry => (3, 6),
            Kind::Rose | Kind::Star => (8, 8),
            Kind::Close => (3, 24),
            Kind::Stepped => (plain::CORNERS, plain::CORNERS),
            Kind::Fine => (peaks::SHAPES, peaks::SHAPES),
            Kind::Pine => (pine::SHAPES, pine::SHAPES),
            Kind::Corner => (3, 7),
            Kind::Serpent | Kind::Leviathan | Kind::Kraken => (sea::POSES, sea::POSES),
            Kind::Lighthouse | Kind::Columns | Kind::Pyramid | Kind::Dam | Kind::Arches | Kind::Keep => (land::POSES, land::POSES),
            Kind::Elk | Kind::Stag | Kind::Camel | Kind::Elephant | Kind::Bear | Kind::Lion | Kind::Kangaroo | Kind::Llama | Kind::Penguin => {
                (land::POSES, land::POSES)
            }
            Kind::Dragon | Kind::Centaur | Kind::Golem | Kind::Warg | Kind::Cyclops | Kind::Watcher | Kind::Mimic => (creatures::POSES, creatures::POSES),
        };
        let (n, s) = (f64::from(self.count[1]), self.size[1]);
        // The largest pieces, all of them, in the smallest room.
        let fits = match self.kind {
            // A house takes its own room and the gap round it, and an oval of them packs loosely.
            Kind::Cottages => s <= narrow / 2.0 && s * HOUSE < low && n * s * s * 1.29 <= 0.64 * narrow * low,
            Kind::Hills => 2.4 * s <= low && 6.0 * s <= narrow,
            Kind::Tents => s * TENT * 1.28 <= low && s * (0.9 * n + 0.35) <= narrow && s * 2.4 <= narrow,
            Kind::Boulders => s * ROCK <= low && s * (1.0 + 0.6 * (n - 1.0)) <= narrow,
            Kind::Field => s <= narrow / (2.0 * n) && self.furrows_fit(placed, hand),
            Kind::Tree => 3.2 * s <= narrow.min(low),
            Kind::Ring => 0.8 * n * s <= 2.4 * narrow / 2.0 && 5.0 * s <= low * 1.6,
            Kind::Clustered => 2.0 * s <= narrow && s * clustered::TALL < low && n * s * s * 0.8 <= 0.6 * narrow * low,
            // Rows of them with gaps between, in the smallest room.
            Kind::Close => 2.0 * s <= narrow && s * close::TALL < low && n * s * s * 1.2 <= narrow * low,
            // It has no pieces: its shapes are shares of the room.
            Kind::Mountain | Kind::Hatched | Kind::Fine | Kind::Gullied => self.mountain_fits(placed, hand),
            // Its boughs are shares of the room too, which is narrower than high.
            Kind::Slender => 2.0 * self.width[1] * w <= low,
            Kind::Bare | Kind::Dry => 6.0 * s <= narrow.min(low),
            // Its middle is the box's, and the letters stand past its points.
            Kind::Rose | Kind::Star => placed.size[0] == placed.size[1] && 2 * placed.base_y == placed.size[1] && s <= ornament::TALLEST * narrow / 2.0,
            Kind::Corner | Kind::Stepped => s <= narrow.min(low),
            Kind::Pine => self.width[1] * w <= 1.4 * low,
            // A pose is drawn to the room.
            Kind::Serpent | Kind::Leviathan | Kind::Kraken | Kind::Lighthouse | Kind::Columns | Kind::Pyramid => true,
            Kind::Dam | Kind::Arches | Kind::Keep => true,
            Kind::Elk | Kind::Stag | Kind::Camel | Kind::Elephant | Kind::Bear | Kind::Lion | Kind::Kangaroo | Kind::Llama | Kind::Penguin => true,
            Kind::Dragon | Kind::Centaur | Kind::Golem | Kind::Warg | Kind::Cyclops | Kind::Watcher | Kind::Mimic => true,
        };
        let checks = [
            (within(self.width, 0.2, 0.95) && self.width[1] * w + 2.0 * pen <= w, "shape.width"),
            (within(self.height, 0.05, 1.0) && self.height[1] * base + 1.5 * pen <= base, "shape.height"),
            (counts(self.count, few, many), "shape.count"),
            (within(self.size, 32.0, w) && fits, "shape.size"),
            (share(self.extra, 0.0, 1.0), "shape.extra"),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, what)) => Err(what.to_owned()),
            None => Ok(()),
        }
    }

    /// Whether a mountain stays inside its box, whichever of its shapes is drawn: the highest is no slimmer than
    /// [`peaks::SLIMMEST`] allows, so that neither its crest nor the strokes down its side pass its feet, and the broadest's
    /// crest finds room to roughen above its top and below its feet.
    fn mountain_fits(&self, placed: &Placed, hand: &Hand) -> bool {
        let ([w, tall], base) = (placed.size.map(|s| s as f64), placed.base_y as f64);
        let (narrow, high) = (self.width[0] * w, self.height[1] * base);
        let rough = peaks::ROUGHEST * self.width[1] * w;
        peaks::SLIMMEST * high <= narrow && high + rough + 1.5 * hand.weight <= base && rough + hand.weight <= tall - base
    }

    /// Whether a field's furrows stay inside the box however far they bow, and apart however heavy the pen: the worst that
    /// [`field`] can draw.
    fn furrows_fit(&self, placed: &Placed, hand: &Hand) -> bool {
        let ([w, tall], base) = (placed.size.map(|s| s as f64), placed.base_y as f64);
        let (n, stroke) = (f64::from(self.count[1]), self.size[1] * (1.0 + hand.variation));
        let ([narrow, wide], [low, high]) = (self.width.map(|s| s * w), self.height.map(|s| s * base));

        // A furrow running away bows sideways by a share of the field's height; one ploughed across bows up or down by a
        // share of its own length, which is the longer of the two pieces' reach across the page.
        let pen = stroke / 2.0 + hand.wobble;
        let (sideways, upright) = (BOW[1] * high + pen, BOW[1] * (1.0 - CUT[0] - BAULK[1]) * wide + pen);
        let inside = sideways <= (w - wide) / 2.0 && upright <= (base - high).min(tall - base);

        // Between two neighbours at the far edge, where they lie closest, square to the furrow that slants the most: the
        // far edge at its shortest, tilted the most.
        let slant = (1.0 - FAR[0]) * narrow;
        let level = 1.0 - TILT;
        let across = (FAR[0] * level - TILT * (1.0 - FAR[0])) * narrow * low / (slant * slant + level * low * level * low).sqrt();
        // How many gaps there are to the whole edge: in one piece, or in the first of two, which has part of the edge.
        let both = if self.extra > 0.0 { ((CUT[1] * n - 0.5) / (CUT[1] - BAULK[0])).max(f64::from(LEAST - 1) / (CUT[0] - BAULK[0])) } else { 0.0 };
        let gap = across * (1.0 - 2.0 * STRAY) / both.max(n - 1.0);
        // The pen strays only away from a stroke's ends: by half way the furrows have drawn apart.
        let apart = stroke <= gap && stroke + 2.0 * hand.wobble <= gap * (1.0 + FAR[0]) / (2.0 * FAR[0]);

        // The second piece's lie one above the other, up the page.
        let slope = TILT * low / (FAR[0] * narrow);
        let gap = 0.9 * low / (1.0 + slope * slope).sqrt() * (1.0 - 2.0 * STRAY) / (f64::from(crosswise(self.count[1])) - 1.0);
        // And the first piece's last furrow, bowing over the baulk half way up, stays clear of their ends.
        let lean = (1.0 - FAR[0]) * (1.0 - CUT[0]) * narrow / (level * low);
        let baulk = (BAULK[0] + BAULK[1]) * narrow * (1.0 + FAR[0]) / 2.0;
        let clear = BOW[1] * high + pen * (1.0 + lean * lean).sqrt() <= baulk;
        let second = self.extra <= 0.0 || (LIGHTER * stroke + 2.0 * hand.wobble <= gap && clear);
        inside && apart && second
    }
}

/// A field's far edge, as a share of its near one, from and to.
const FAR: [f64; 2] = [0.62, 0.74];
/// How much higher one end of the far edge may lie, as a share of the field's height.
const TILT: f64 = 0.12;
/// Where a second piece begins along the near edge, and how far short of that and past it the two pieces stop.
const CUT: [f64; 2] = [0.56, 0.68];
const BAULK: [f64; 2] = [0.02, 0.03];
/// How far a furrow bows, as a share of its length, from and to.
const BOW: [f64; 2] = [0.015, 0.045];
/// How far a furrow strays from its even place, as a share of the way to the next.
const STRAY: f64 = 0.08;
/// The least furrows a piece of two has.
const LEAST: u32 = 4;
/// How much lighter the second piece's furrows are drawn.
const LIGHTER: f64 = 0.92;

/// How many furrows the second of two pieces has, of a field of `n`.
fn crosswise(n: u32) -> u32 {
    (n * 3 / 5).max(LEAST)
}

/// What a face is, which each hand paints its own way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
    /// The land's own ground, which hides what is behind.
    Land,
    /// Leaves gone brown.
    Dry,
    /// The dark half of a compass's point or an ornament's leaf, by convention, not by the light.
    Half,
    /// A round body's shade, away from the light, over a pale one: one of three depths, each inside the one before.
    Round(u8),
    /// Pale: a lit wall, canvas, stone.
    Pale,
    /// A face away from the light, over a pale one.
    Dark,
    /// Turned earth, as dark all over.
    Earth,
    Roof,
    Leaf,
    /// A crown's side away from the light.
    LeafDark,
    /// An opening, or a mark as dark as the pen.
    Black,
}

/// How a line is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Nib {
    /// An outline or an edge, square at its ends.
    Edge,
    /// A stroke that thins out at its ends.
    Stroke,
    /// A line of texture, drawn with the shading.
    Texture,
    /// A line of texture only the pencil draws, which has no colour to tell a roof by.
    Tile,
    /// A letter's serif, which only a pen gives it.
    Serif,
}

/// A line of a drawing, `weight` times as heavy as the hand's.
pub(crate) struct Line {
    pub path: Vec<V>,
    pub weight: f64,
    pub nib: Nib,
}

fn line(path: Vec<V>, weight: f64, nib: Nib) -> Line {
    Line { path, weight, nib }
}

/// One piece of a drawing: what it hides of those behind, its faces and its lines, and the edge of it that lies in shade
/// (the pencil presses there).
#[derive(Default)]
pub(crate) struct Figure {
    pub body: Option<MultiPolygon>,
    pub faces: Vec<(Tone, MultiPolygon)>,
    pub lines: Vec<Line>,
    pub pressed: Vec<V>,
}

/// The room a drawing has: its ends, its base and its height above the base.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Room {
    pub x0: f64,
    pub x1: f64,
    pub base: f64,
    pub h: f64,
}

impl Room {
    fn mid(self) -> f64 {
        (self.x0 + self.x1) / 2.0
    }

    fn wide(self) -> f64 {
        self.x1 - self.x0
    }
}

/// The room of a drawing of `shape` in `placed`'s box.
pub(crate) fn room(shape: &Shape, placed: &Placed, rng: &mut Stream) -> Room {
    let (mid, base) = (placed.size[0] as f64 / 2.0, placed.base_y as f64);
    let half = rng.range(shape.width[0], shape.width[1]) * mid;
    Room { x0: mid - half, x1: mid + half, base, h: rng.range(shape.height[0], shape.height[1]) * base }
}

/// The figures of `shape` in `r`, back to front; `seed` is the drawing's, for a kind that takes its shapes by turns.
pub(crate) fn figures(shape: &Shape, r: Room, hand: &Hand, seed: Seed, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let n = pick(rng, shape.count);
    let extra = rng.unit() < shape.extra;
    match shape.kind {
        Kind::Cottages => cottages(rng, r, n, shape.size, extra),
        Kind::Hills => hills(rng, hand, r, n, shape.size),
        Kind::Tents => tents(rng, r, n, shape.size, shape.extra),
        Kind::Boulders => boulders(rng, r, n, shape.size),
        Kind::Field => field(rng, hand, r, n, shape.size, extra),
        Kind::Tree => tree(rng, hand, r, n, shape.size),
        Kind::Ring => ring(rng, r, n, shape.size, extra),
        Kind::Clustered => clustered::clustered(rng, r, n, shape.size, seed.0 % 2 == 1),
        Kind::Mountain => peaks::mountain(rng, r, turn(seed, peaks::SHAPES), false),
        Kind::Hatched => peaks::mountain(rng, r, turn(seed, peaks::SHAPES), true),
        Kind::Gullied => gullied::gullied(rng, r, turn(seed, gullied::SHAPES)),
        Kind::Slender => slender::slender(rng, r, n, turn(seed, slender::HABITS)),
        Kind::Bare | Kind::Dry => withered::withered(rng, hand, r, n, shape.size, shape.kind == Kind::Dry),
        Kind::Rose => ornament::rose(rng, r, shape.size, (seed.0 % 4) as u32),
        Kind::Corner => ornament::corner(rng, r, n),
        Kind::Serpent => sea::serpent(rng, r, turn(seed, sea::POSES)),
        Kind::Leviathan => sea::leviathan(rng, r, turn(seed, sea::POSES)),
        Kind::Kraken => sea::kraken(rng, r, turn(seed, sea::POSES)),
        Kind::Lighthouse => land::lighthouse(rng, r, turn(seed, land::POSES)),
        Kind::Columns => land::columns(rng, r, turn(seed, land::POSES)),
        Kind::Pyramid => land::pyramid(rng, r, turn(seed, land::POSES)),
        Kind::Dam => land::dam(rng, r, turn(seed, land::POSES)),
        Kind::Arches => land::arches(rng, r, turn(seed, land::POSES)),
        Kind::Keep => land::keep(rng, r, turn(seed, land::POSES)),
        Kind::Close => close::close(rng, r, n, shape.size),
        Kind::Star => plain::star(rng, r, shape.size, turn(seed, plain::STARS)),
        Kind::Stepped => plain::corner(rng, hand, r, turn(seed, plain::CORNERS)),
        Kind::Fine => fine::fine(rng, r, turn(seed, peaks::SHAPES)),
        Kind::Pine => pine::pine(rng, r, turn(seed, pine::SHAPES)),
        Kind::Elk => land::elk(rng, r, turn(seed, land::POSES)),
        Kind::Stag => land::stag(rng, r, turn(seed, land::POSES)),
        Kind::Camel => land::camel(rng, r, turn(seed, land::POSES)),
        Kind::Elephant => land::elephant(rng, r, turn(seed, land::POSES)),
        Kind::Bear => land::bear(rng, r, turn(seed, land::POSES)),
        Kind::Lion => land::lion(rng, r, turn(seed, land::POSES)),
        Kind::Kangaroo => land::kangaroo(rng, r, turn(seed, land::POSES)),
        Kind::Llama => land::llama(rng, r, turn(seed, land::POSES)),
        Kind::Penguin => land::penguin(rng, r, turn(seed, land::POSES)),
        kind @ (Kind::Dragon | Kind::Centaur | Kind::Golem | Kind::Warg | Kind::Cyclops | Kind::Watcher | Kind::Mimic) => {
            creatures::creature(kind, rng, r, turn(seed, creatures::POSES))
        }
    }
}

/// Which of `n` shapes a drawing of `seed` takes, by turns from seed 1.
fn turn(seed: Seed, n: u32) -> u32 {
    (seed.0.wrapping_sub(1) % u64::from(n)) as u32
}

/// From where to where `figures` reach across the page: their faces and their lines.
pub(crate) fn span(figures: &[Figure], r: Room) -> [f64; 2] {
    let faces = figures.iter().flat_map(|f| f.faces.iter().filter_map(|(_, m)| m.bounds())).map(|b| [b.min().x as f64, b.max().x as f64]);
    let lines = figures.iter().flat_map(|f| f.lines.iter().flat_map(|l| l.path.iter())).map(|q| [q[0], q[0]]);
    faces.chain(lines).reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])]).unwrap_or([r.x0, r.x1])
}

fn poly(points: &[V]) -> Result<MultiPolygon, HandError> {
    region(&[points.iter().map(|&q| pt(q)).collect::<Result<Vec<GridPoint>, _>>()?])
}

/// `points` and back to the first.
fn closed(points: &[V]) -> Vec<V> {
    points.iter().chain(points.first()).copied().collect()
}

/// The way from `a` to `b` in `k` steps, bowed to its side by a share `bow` of its length.
fn curve(a: V, b: V, bow: f64, k: u32) -> Vec<V> {
    let side = mul(perp(sub(b, a)), bow);
    (0..=k).map(|i| f64::from(i) / f64::from(k)).map(|t| add(lerp(a, b, t), mul(side, 4.0 * t * (1.0 - t)))).collect()
}

// ---------------------------------------------------------------------------------------------------------- cottages

/// Where a house stands: the left end of its foot, its width, and how much ground it keeps clear, times [`CLEAR`].
#[derive(Clone, Copy)]
struct Stand {
    x: f64,
    y: f64,
    w: f64,
    yard: f64,
}

/// The least clear ground between two houses, as shares of the wider one's width, across and up the page: more than the
/// pens round them need.
const CLEAR: V = [0.24, 0.2];

impl Stand {
    /// Whether the two, each with its gap, lie clear of each other.
    fn clear_of(self, o: Stand) -> bool {
        let w = self.w.max(o.w);
        let yard = self.yard.max(o.yard);
        let (dx, dy) = (CLEAR[0] * w * yard, CLEAR[1] * w * yard);
        self.x > o.x + o.w + dx || o.x > self.x + self.w + dx || self.y - HOUSE * self.w > o.y + dy || o.y - HOUSE * o.w > self.y + dy
    }

    /// Whether the two, near each other, stand in a row or one straight above the other, which looks laid out by rule.
    fn in_line(self, o: Stand) -> bool {
        let w = self.w.max(o.w);
        let (dx, dy) = ((self.x + self.w / 2.0 - o.x - o.w / 2.0).abs(), (self.y - o.y).abs());
        (dy < 0.2 * w && dx < 2.4 * w) || (dx < 0.35 * w && dy < 2.2 * w)
    }
}

/// How often a settlement is laid out afresh before it is refused.
const TRIES: u32 = 48;

fn cottages(rng: &mut Stream, r: Room, n: u32, size: [f64; 2], lane: bool) -> Result<Vec<Figure>, HandError> {
    let laid = (0..TRIES).find_map(|k| settle(rng, r, n, size, lane, f64::from(k) / f64::from(TRIES)));
    let mut stands = laid.ok_or(HandError::Parameter("room for its houses"))?;
    // Down to the base, so that the nearest house stands on it.
    let down = r.base - stands.iter().map(|s| s.y).fold(f64::NEG_INFINITY, f64::max);
    let (lo, hi) = stands.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), s| (lo.min(s.x), hi.max(s.x + s.w)));
    let across = r.mid() - (lo + hi) / 2.0;
    stands.iter_mut().for_each(|s| (s.x, s.y) = (s.x + across, s.y + down));
    stands.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    // Which way they turn: about half each way, never more than two running alike along the page.
    let mut out = Vec::with_capacity(stands.len());
    let (mut last, mut run) = (false, 0);
    for s in stands {
        let mut turned = rng.unit() < 0.5;
        if turned == last && run >= 2 {
            turned = !turned;
        }
        run = if turned == last { run + 1 } else { 1 };
        last = turned;
        out.push(cottage(rng, s, turned)?);
    }
    Ok(out)
}

/// `n` houses about the middle of an oval, or `None` when they did not all find room. The more `pressed` (0 to 1), the
/// smaller their yards; from half on they may stand in line and out in the oval's corners, and from three quarters on the
/// lane is given up.
fn settle(rng: &mut Stream, r: Room, n: u32, size: [f64; 2], lane: bool, pressed: f64) -> Option<Vec<Stand>> {
    let lift = HOUSE * size[1];
    // Where a house's foot may lie: its near side on the base, its far side a house's height below the room's top.
    let (middle, deep) = ([r.mid(), r.base - (r.h - lift) / 2.0], (r.h - lift) / 2.0);
    let half = (r.wide() - size[1]) / 2.0;
    // A lane through them: it crosses the oval on a slant, and no house stands in it.
    let (slant, off) = (rng.range(-0.45, 0.45) * deep, rng.range(-0.25, 0.25) * deep);
    let in_lane = |s: Stand| {
        let across = (s.x + s.w / 2.0 - middle[0]) / half;
        let y = middle[1] + off + slant * across;
        lane && pressed < 0.75 && s.y > y - 0.05 * s.w && s.y - HOUSE * s.w * 0.7 < y + 0.2 * s.w
    };
    let mut stands: Vec<Stand> = Vec::with_capacity(n as usize);
    let (mut reach, mut missed) = (0.3, 0);
    while (stands.len() as u32) < n {
        // One of the first is a large one: a farm, an inn.
        let w = if stands.len() == 1 { size[1] } else { rng.range(size[0], size[0] + 0.85 * (size[1] - size[0])) };
        // Some keep a wide yard.
        let yard = 1.0 + 2.0 * (1.0 - pressed) * rng.unit() * rng.unit();
        let mut best: Option<(f64, Stand)> = None;
        for _ in 0..32 {
            let (u, d) = (rng.range(-1.0, 1.0), rng.range(-1.0, 1.0));
            let far = (u * u + d * d).sqrt();
            let s = Stand { x: middle[0] + u * reach * half - w / 2.0, y: middle[1] + d * reach * deep, w, yard };
            let lines = stands.iter().filter(|&&o| s.in_line(o)).count() as f64;
            let clear = (far <= 1.0 || pressed >= 0.5) && stands.iter().all(|&o| s.clear_of(o)) && !in_lane(s) && (lines < 0.5 || pressed >= 0.5);
            let cost = far * reach + rng.range(0.0, 0.35) + 0.4 * lines;
            if clear && best.is_none_or(|(c, _)| cost < c) {
                best = Some((cost, s));
            }
        }
        match best {
            Some((_, s)) => stands.push(s),
            // Further out, and at last not at all.
            None if missed < 24 => (reach, missed) = ((reach + 0.05).min(1.0), missed + 1),
            None => return None,
        }
    }
    Some(stands)
}

/// A house: its gable end left and its long side running back to the right, or `turned`, the other way round.
fn cottage(rng: &mut Stream, s: Stand, turned: bool) -> Result<Figure, HandError> {
    let w = s.w;
    let gable = rng.range(0.38, 0.48);
    let (wall, pitch, rise) = (rng.range(0.25, 0.32), rng.range(0.32, 0.4), rng.range(0.06, 0.11));
    let to = |x: f64, y: f64| [if turned { s.x + w * (1.0 - x) } else { s.x + w * x }, s.y - w * y];
    let eave = 0.035;
    // The gable end from 0 to `gable`, the long side from there to 1.
    let end = [to(0.03, 0.0), to(0.03, wall), to(gable / 2.0, wall + pitch), to(gable, wall), to(gable, 0.0)];
    let side = [to(gable, 0.0), to(gable, wall), to(0.97, wall + rise), to(0.97, rise)];
    let peak = [to(gable / 2.0 - 0.01, wall + pitch + 0.02), to(1.0 - gable / 2.0 + 0.03, wall + pitch + rise)];
    let roof = [peak[0], to(gable + 0.01, wall - eave), to(1.0, wall + rise - eave), peak[1]];
    let mut faces = vec![(Tone::Pale, poly(&end)?), (Tone::Pale, poly(&side)?), (Tone::Roof, poly(&roof)?)];
    // The face that looks right is away from the light.
    let dark = if turned { poly(&end)? } else { poly(&side)? };
    faces.push((Tone::Dark, dark));
    let mut body = union_all(faces.iter().map(|f| f.1.clone()))?;
    let mut lines = vec![
        line(closed(&end), 0.5, Nib::Edge),
        line(closed(&side), 0.5, Nib::Edge),
        line(closed(&roof), 0.62, Nib::Edge),
        // The verge down the gable's far slope.
        line(vec![peak[0], to(-0.02, wall - 0.03)], 0.62, Nib::Edge),
    ];
    // A door in whichever face is lit.
    let (at, wide, tall) = if turned { (rng.range(0.6, 0.8), 0.07, 0.17) } else { (gable / 2.0 + rng.range(-0.05, 0.05), 0.075, 0.18) };
    let sill = if turned { rise * (at - gable) / (0.97 - gable) } else { 0.0 };
    faces.push((
        Tone::Black,
        poly(&[to(at - wide / 2.0, sill), to(at - wide / 2.0, sill + tall), to(at + wide / 2.0, sill + tall), to(at + wide / 2.0, sill)])?,
    ));
    if rng.unit() < 0.3 {
        // A chimney on the ridge.
        let x = rng.range(gable / 2.0 + 0.25, 1.0 - gable / 2.0 - 0.1);
        let y = wall + pitch + rise * 0.6;
        let stack = [to(x, y - 0.06), to(x, y + 0.1), to(x + 0.08, y + 0.1), to(x + 0.08, y - 0.06)];
        let stack = poly(&stack)?;
        body = combine(&body, &stack, BoolOp::Union)?;
        faces.push((Tone::Black, stack));
    }
    for t in [0.28, 0.52, 0.76] {
        let t = t + rng.range(-0.06, 0.06);
        lines.push(line(
            vec![
                lerp(lerp(roof[0], roof[3], t), lerp(roof[1], roof[2], t), 0.12),
                lerp(lerp(roof[0], roof[3], t), lerp(roof[1], roof[2], t), rng.range(0.7, 0.95)),
            ],
            0.42,
            Nib::Tile,
        ));
    }
    Ok(Figure { body: Some(body), faces, lines, pressed: Vec::new() })
}

// ------------------------------------------------------------------------------------------------------------- hills

fn hills(rng: &mut Stream, hand: &Hand, r: Room, n: u32, size: [f64; 2]) -> Result<Vec<Figure>, HandError> {
    let brush = rng.range(size[0], size[1]);
    if n < 2 {
        return Ok(vec![hill(rng, hand, [r.x0, r.x1], [r.base, r.h], brush)?]);
    }
    // The larger in front, at one end of the room; the lesser looks out from behind its shoulder, further up the page, so that
    // the two never meet as a pair of wings.
    let (front, back) = (r.wide() * rng.range(0.72, 0.82), r.wide() * rng.range(0.52, 0.62));
    let left = rng.unit() < 0.5;
    let (a, b) = if left { ([r.x0, r.x0 + front], [r.x1 - back, r.x1]) } else { ([r.x1 - front, r.x1], [r.x0, r.x0 + back]) };
    let lift = r.h * rng.range(0.05, 0.11);
    let high = rng.unit() < 0.4;
    let (tall, behind) = if high { (rng.range(0.7, 0.8), rng.range(0.96, 1.0)) } else { (rng.range(0.92, 1.0), rng.range(0.66, 0.8)) };
    let lighter = brush * rng.range(0.7, 0.82);
    let behind = hill(rng, hand, b, [r.base - lift, r.h * behind - lift], lighter)?;
    Ok(vec![behind, hill(rng, hand, a, [r.base, r.h * tall], brush)?])
}

/// One arc from foot to foot, on its base and so high above it (`stands`), under a brush `brush` wide where it presses
/// hardest.
fn hill(rng: &mut Stream, hand: &Hand, feet: [f64; 2], stands: [f64; 2], brush: f64) -> Result<Figure, HandError> {
    const N: u32 = 56;
    let [base, tall] = stands;
    let wide = feet[1] - feet[0];
    let lean = rng.range(-0.22, 0.3);
    let full = rng.range(0.55, 0.9);
    // One foot may stop short of the ground, as a stroke lifted early does.
    let short = [rng.range(0.0, 0.02), rng.range(0.0, 0.04)];
    let crown = base - tall + brush / 2.0;
    let arc = |t: f64| {
        let u = 2.0 * (short[0] + (1.0 - short[0] - short[1]) * t) - 1.0;
        let round = 1.0 - u * u;
        // Between a rounded back and one that eases out at its feet.
        [(feet[0] + feet[1]) / 2.0 + (u + lean * round) * wide / 2.0, base - (base - crown) * (full * round.max(0.0).sqrt() + (1.0 - full) * round)]
    };
    // The press: soon on, growing all along the back to its hardest on the far flank, and off at the end.
    let peak = rng.range(0.62, 0.78);
    let press = |t: f64| {
        let on = (t / 0.16).min((1.0 - t) / 0.2).clamp(0.0, 1.0);
        let grow = if t < peak { t / peak } else { (1.0 - t) / (1.0 - peak) };
        on * (2.0 - on) * (0.5 + 0.5 * grow * (2.0 - grow))
    };
    let rough = Noise::new(rng, wide, wide / 6.0)?;
    let at = |i: u32| f64::from(i) / f64::from(N);
    let normal = |t: f64| perp(unit(sub(arc((t + 0.01).min(1.0)), arc((t - 0.01).max(0.0)))).unwrap_or([1.0, 0.0]));
    // A stretch of the brush from `a` to `b` of the way, between two shares of its width (−1 its upper side, 1 its lower).
    let band = |a: f64, b: f64, side: [f64; 2], tip: bool| -> Vec<V> {
        let edge = |k: usize, i: u32| {
            let t = a + (b - a) * at(i);
            let thin = if tip { 4.0 * at(i) * (1.0 - at(i)) } else { 1.0 };
            let half = brush / 2.0 * press(t) * (1.0 + 0.14 * rough.at(t * wide));
            let middle = (side[0] + side[1]) / 2.0;
            add(arc(t), mul(normal(t), half * (middle + (side[k] - middle) * thin)))
        };
        (0..=N).map(|i| edge(0, i)).chain((0..=N).rev().map(|i| edge(1, i))).collect()
    };
    let mut ink = poly(&band(0.0, 1.0, [-1.0, 1.0], false))?;
    // Dry streaks where the brush runs out.
    for _ in 0..pick(rng, [1, 2]) {
        let (from, side) = (rng.range(0.7, 0.8), rng.range(-0.45, 0.5));
        // Along the outer or the inner edge of the tail.
        let streak = poly(&band(from, from + rng.range(0.12, 0.17), [side - 0.16, side + 0.16], true))?;
        ink = combine(&ink, &streak, BoolOp::Difference)?;
    }
    // The ground under the arc, its near edge bowed as round ground is.
    let mut under: Vec<V> = (0..=N).map(|i| arc(at(i))).collect();
    let (a, b) = (arc(0.0), arc(1.0));
    under.extend(curve(b, a, -0.06, 12).into_iter().map(|q| [q[0], q[1].min(base + hand.weight)]));
    let ground = poly(&under)?;
    Ok(Figure { body: Some(union_all([ground.clone(), ink.clone()])?), faces: vec![(Tone::Land, ground), (Tone::Black, ink)], ..Figure::default() })
}

// ------------------------------------------------------------------------------------------------------------- tents

fn tents(rng: &mut Stream, r: Room, n: u32, size: [f64; 2], round: f64) -> Result<Vec<Figure>, HandError> {
    // The first the largest; the others beside it, a little further back or nearer.
    // The fewer, the larger they are drawn.
    let large = [1.0, 1.28, 1.14, 1.0].get(n as usize).copied().unwrap_or(1.0);
    let widths: Vec<f64> = (0..n).map(|k| large * if k == 0 { size[1] } else { rng.range(size[0], size[1]) * 0.86 }).collect();
    let step = |a: f64, b: f64| (a + b) / 2.0 * 0.98;
    let mut xs = vec![0.0];
    for k in 1..n as usize {
        // Left and right of the first by turns.
        let x = if k == 1 { step(widths[0], widths[1]) } else { -step(widths[0], widths[2]) };
        xs.push(x);
    }
    if rng.unit() < 0.5 {
        xs.iter_mut().for_each(|x| *x = -*x);
    }
    let (lo, hi) = xs.iter().zip(&widths).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), (x, w)| (lo.min(x - w / 2.0), hi.max(x + w / 2.0)));
    // Of two, the larger stands nearer the middle than its fellow.
    let shift = r.mid() - (lo + hi) / 2.0 * if n == 2 { 0.4 } else { 1.0 };
    let spare = (r.h - TENT * large * size[1]).max(0.0);
    let mut stands: Vec<(V, f64, bool)> = Vec::new();
    for (k, (x, w)) in xs.iter().zip(&widths).enumerate() {
        let up = if k == 0 && n != 2 { 0.0 } else { spare * rng.range(0.45, 1.0) };
        stands.push(([x + shift, r.base - up], *w, rng.unit() < round));
    }
    // The nearest on the base.
    let down = r.base - stands.iter().map(|s| s.0[1]).fold(f64::NEG_INFINITY, f64::max);
    stands.iter_mut().for_each(|s| s.0[1] += down);
    stands.sort_by(|a, b| a.0[1].total_cmp(&b.0[1]).then(a.0[0].total_cmp(&b.0[0])));
    stands.into_iter().map(|(foot, w, round)| if round { pavilion(rng, foot, w) } else { ridge_tent(rng, foot, w) }).collect()
}

/// A ridge tent, its open end to the lower left, its side running back to the right.
fn ridge_tent(rng: &mut Stream, foot: V, w: f64) -> Result<Figure, HandError> {
    let to = |x: f64, y: f64| [foot[0] + w * (x - 0.5), foot[1] - w * y];
    let (tall, front) = (rng.range(0.6, 0.72), rng.range(0.46, 0.54));
    let (back, rise) = (rng.range(0.36, 0.42), rng.range(0.1, 0.15));
    let (l, m, e) = (0.08, 0.08 + front / 2.0, 0.08 + front);
    let end = [to(l, 0.0), to(m, tall), to(e, 0.0)];
    // The ridge sags a little; the side's hem runs level with the ground.
    let far = to(m + back, tall + rise * 0.55);
    let ridge = curve(end[1], far, 0.05, 8);
    let mut side = ridge.clone();
    side.extend([to(e + back, rise), end[2]]);
    let flap = [to(m - 0.015, tall * 0.8), to(m - 0.11, 0.0), to(m + 0.1, 0.0)];
    let (end_face, side_face) = (poly(&end)?, poly(&side)?);
    let body = union_all([end_face.clone(), side_face.clone()])?;
    let mut lines = vec![line(closed(&end), 0.62, Nib::Edge), line(closed(&side), 0.62, Nib::Edge)];
    // The poles cross above the ridge's near end.
    lines.push(line(vec![to(m - 0.02, tall - 0.02), to(m + 0.05, tall + 0.11)], 0.5, Nib::Edge));
    lines.push(line(vec![to(m + 0.02, tall - 0.02), to(m - 0.05, tall + 0.11)], 0.5, Nib::Edge));
    // Folds down the dark side, and a rope to its peg.
    for t in [0.36, 0.68] {
        let (a, b) = (lerp(end[1], far, t), lerp(end[2], to(e + back, rise), t + 0.05));
        lines.push(line(vec![lerp(a, b, 0.1), lerp(a, b, rng.range(0.6, 0.85))], 0.36, Nib::Texture));
    }
    lines.push(line(vec![lerp(far, to(e + back, rise), 0.25), to(1.0, rise * 0.5)], 0.32, Nib::Edge));
    lines.push(line(vec![lerp(end[0], end[1], 0.72), to(-0.02, 0.05)], 0.32, Nib::Edge));
    Ok(Figure {
        body: Some(body),
        faces: vec![(Tone::Pale, end_face), (Tone::Pale, side_face.clone()), (Tone::Dark, side_face), (Tone::Black, poly(&flap)?)],
        lines,
        pressed: vec![end[2], to(e + back, rise)],
    })
}

/// A round tent under a pointed roof, a pennant at its top.
fn pavilion(rng: &mut Stream, foot: V, w: f64) -> Result<Figure, HandError> {
    let to = |x: f64, y: f64| [foot[0] + w * x, foot[1] - w * y];
    let (eaves, tall) = (rng.range(0.24, 0.29), rng.range(0.68, 0.74));
    let (out, wall) = (rng.range(0.36, 0.4), 0.3);
    // The hem of the walls and of the roof bow towards the viewer.
    let bow = |half: f64, y: f64, deep: f64| -> Vec<V> { (0..=12).map(|k| f64::from(k) / 6.0 - 1.0).map(|u| to(half * u, y - deep * (1.0 - u * u))).collect() };
    let hem = bow(wall, 0.05, 0.05);
    let mut walls = vec![to(-wall, eaves), to(wall, eaves)];
    walls.extend(hem.iter().rev());
    let lip = bow(out, eaves, 0.06);
    let mut roof = vec![to(0.0, tall)];
    // The roof's slopes hang a little hollow.
    roof.push(lerp(to(0.0, tall), add(lip[12], [-0.03 * w, 0.02 * w]), 0.55));
    roof.extend(lip.iter().rev());
    roof.push(lerp(to(0.0, tall), add(lip[0], [0.03 * w, 0.02 * w]), 0.55));
    let (walls_face, roof_face) = (poly(&walls)?, poly(&roof)?);
    let split = rng.range(0.1, 0.18);
    let right = poly(&[to(split, 0.0 - 0.05), to(split, eaves), to(0.0, tall), to(0.0, 1.2), to(1.0, 1.2), to(1.0, -0.05)])?;
    let body = union_all([walls_face.clone(), roof_face.clone()])?;
    let dark = combine(&body, &right, BoolOp::Intersection)?;
    let door = [to(-0.03, eaves), to(-0.12, 0.012), to(0.03, 0.004)];
    let mut lines = vec![line(closed(&walls), 0.58, Nib::Edge), line(closed(&roof), 0.62, Nib::Edge)];
    // The seams of the roof.
    for u in [-0.45, 0.42] {
        let q = to(out * u, eaves - 0.06 * (1.0 - u * u));
        lines.push(line(vec![lerp(to(0.0, tall), q, 0.18), q], 0.36, Nib::Edge));
    }
    let mast = to(0.0, tall + 0.15);
    lines.push(line(vec![to(0.0, tall - 0.02), mast], 0.5, Nib::Edge));
    let fly = if rng.unit() < 0.5 { 1.0 } else { -1.0 };
    let pennant = poly(&[mast, add(mast, [0.19 * w * fly, 0.045 * w]), add(mast, [0.0, 0.09 * w])])?;
    let body = union_all([body, pennant.clone()])?;
    Ok(Figure {
        body: Some(body),
        faces: vec![(Tone::Pale, walls_face), (Tone::Pale, roof_face), (Tone::Dark, dark), (Tone::Black, poly(&door)?), (Tone::Black, pennant)],
        lines,
        pressed: hem.get(7..).unwrap_or_default().to_vec(),
    })
}

// ---------------------------------------------------------------------------------------------------------- boulders

fn boulders(rng: &mut Stream, r: Room, n: u32, size: [f64; 2]) -> Result<Vec<Figure>, HandError> {
    let big = rng.range(size[0], size[1]);
    if n < 2 {
        return Ok(vec![boulder(rng, [r.mid(), r.base], big, r.h)?]);
    }
    // The lesser stands against the greater, in front of it on one side.
    let small = big * rng.range(0.44, 0.58);
    let side = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
    let apart = big * 0.5 + small * 0.18;
    let shift = -side * (apart + small / 2.0 - big / 2.0) / 2.0;
    let back = [r.mid() + shift, r.base - big * 0.07];
    Ok(vec![boulder(rng, back, big, r.h * 0.95)?, boulder(rng, [back[0] + side * apart, r.base], small, r.h)?])
}

/// A rough stone `w` wide on `foot` (the middle of its base), no taller than `most`.
fn boulder(rng: &mut Stream, foot: V, w: f64, most: f64) -> Result<Figure, HandError> {
    let tall = (w * rng.range(0.48, ROCK)).min(most);
    let to = |x: f64, y: f64| [foot[0] + w / 2.0 * x, foot[1] - tall * y];
    let mut j = |x: f64, y: f64, by: f64| [x + rng.range(-by, by), y + rng.range(-by, by)];
    // Its skyline from the left foot to the right one.
    let lean = j(0.0, 0.0, 0.26)[0];
    let sky = [
        [-0.96, 0.0],
        j(-0.9, 0.36, 0.05),
        j(-0.6 + lean, 0.78, 0.07),
        [-0.14 + lean, 0.97],
        j(0.3 + lean, 0.92, 0.05),
        j(0.72, 0.62, 0.07),
        j(0.9, 0.26, 0.05),
        [0.96, 0.0],
    ];
    let sky: Vec<V> = sky.iter().map(|q| to(q[0], q[1])).collect();
    let mut points = sky.clone();
    points.extend([to(0.35, -0.05), to(-0.4, -0.04)]);
    let stone = poly(&points)?;
    // The edge between its faces: down from the skyline, out, and to the ground.
    let (a, b, c) = (sky[4], j(0.12 + lean, 0.52, 0.06), j(0.3, -0.03, 0.05));
    let (b, c) = (to(b[0], b[1]), to(c[0], c[1].min(-0.02)));
    let dark = combine(&stone, &poly(&[a, b, c, to(1.4, -0.4), to(1.4, 1.4), [a[0], to(0.0, 1.4)[1]]])?, BoolOp::Intersection)?;
    let mut lines = vec![line(closed(&points), 0.95, Nib::Edge), line(vec![a, b, lerp(b, c, 0.72)], 0.5, Nib::Stroke)];
    // An edge along its lit top, and a crack.
    let q = j(-0.36 + lean, 0.56, 0.06);
    lines.push(line(vec![b, to(q[0], q[1]), lerp(to(q[0], q[1]), sky[2], 0.6)], 0.42, Nib::Stroke));
    let k = j(-0.52, 0.28, 0.07);
    lines.push(line(vec![to(k[0], k[1]), to(k[0] + 0.08, k[1] - 0.1), to(k[0] + 0.05, k[1] - 0.2)], 0.4, Nib::Stroke));
    // Strokes down the dark face.
    for t in [0.3, 0.62] {
        let from = lerp(lerp(a, b, 0.4), sky[5], t);
        lines.push(line(vec![from, add(from, [-0.03 * w, 0.24 * tall])], 0.42, Nib::Texture));
    }
    Ok(Figure { body: Some(stone.clone()), faces: vec![(Tone::Pale, stone), (Tone::Dark, dark)], lines, pressed: vec![to(0.35, -0.05), to(0.96, 0.0)] })
}

// ------------------------------------------------------------------------------------------------------------- field

fn field(rng: &mut Stream, hand: &Hand, r: Room, n: u32, size: [f64; 2], second: bool) -> Result<Vec<Figure>, HandError> {
    let weight = rng.range(size[0], size[1]) / hand.weight;
    let side = if rng.unit() < 0.5 { 1.0 } else { -1.0 };
    // `u` from 0 to 1 along the edges, `y` from the near one to the far one, which is shorter and lies off to one side.
    let far = rng.range(FAR[0], FAR[1]);
    let slip = (1.0 - far) * rng.range(0.7, 1.0);
    let tilt = rng.range(0.0, TILT);
    let to = |u: f64, y: f64| {
        let across = lerp([u, 0.0], [slip + far * u, 0.0], y)[0];
        [r.mid() + side * (across - 0.5) * r.wide(), r.base - r.h * (y * (1.0 - tilt) + tilt * u * y)]
    };
    if !second {
        return Ok(vec![furrows(rng, [to(0.0, 0.0), to(1.0, 0.0), to(1.0, 1.0), to(0.0, 1.0)], n, weight)?]);
    }
    // Two pieces with a baulk between them, the second ploughed across the first.
    let cut = rng.range(CUT[0], CUT[1]);
    let (a, b) = (cut - BAULK[0], cut + BAULK[1]);
    let most = f64::from(n);
    let along = ((most * cut).round() as u32).max(LEAST);
    let first = furrows(rng, [to(0.0, 0.0), to(a, 0.0), to(a, 1.0), to(0.0, 1.0)], along, weight)?;
    let across = furrows(rng, [to(b, 0.0), to(b, 1.0), to(1.0, 1.0), to(1.0, 0.0)], crosswise(n), weight * LIGHTER)?;
    Ok(vec![first, across])
}

/// A ploughed piece, its corners `q`: `n` furrows from the edge between the first two to the edge between the last two, a
/// narrow bank of turned earth beside each.
fn furrows(rng: &mut Stream, q: [V; 4], n: u32, weight: f64) -> Result<Figure, HandError> {
    let bend = rng.range(BOW[0], BOW[1]) * if rng.unit() < 0.5 { 1.0 } else { -1.0 };
    let furrow = |t: f64, from: f64, to: f64| {
        let (a, b) = (lerp(q[0], q[1], t), lerp(q[3], q[2], t));
        let side = mul(perp(sub(b, a)), bend);
        let on = |s: f64| add(lerp(a, b, s), mul(side, 4.0 * s * (1.0 - s)));
        (0..=14).map(|i| on(from + (to - from) * f64::from(i) / 14.0)).collect::<Vec<V>>()
    };
    let last = f64::from(n - 1);
    let (mut earth, mut lines) = (Vec::new(), Vec::new());
    for k in 0..n {
        let t = (f64::from(k) + if k == 0 || k + 1 == n { 0.0 } else { rng.range(-STRAY, STRAY) }) / last;
        let (from, to) = (rng.range(0.0, 0.03), rng.range(0.96, 1.0));
        lines.push(line(furrow(t, from, to), weight, Nib::Edge));
        if k + 1 < n {
            let mut ring = furrow(t, from + 0.01, to - 0.02);
            ring.extend(furrow(t + rng.range(0.4, 0.5) / last, from + 0.03, to - 0.03).into_iter().rev());
            earth.push(poly(&ring)?);
        }
    }
    Ok(Figure { faces: vec![(Tone::Earth, union_all(earth)?)], lines, ..Figure::default() })
}

// -------------------------------------------------------------------------------------------------------------- tree

fn tree(rng: &mut Stream, hand: &Hand, r: Room, n: u32, size: [f64; 2]) -> Result<Vec<Figure>, HandError> {
    let foot = [r.mid() + rng.range(-0.03, 0.03) * r.wide(), r.base];
    let big = size[1];
    // The clumps lie round a flattened oval, open towards the trunk.
    let reach = [r.wide() / 2.0 - big * 1.04, (r.h * 0.7 - 2.0 * big).max(0.3 * big) / 2.0];
    let middle = [r.mid(), r.base - r.h + big * 1.04 + reach[1]];
    let (from, to) = (rng.range(0.4, 0.52), rng.range(0.98, 1.1));
    let mut clumps: Vec<(V, f64)> = (0..n)
        .map(|k| {
            let turn = from + (to - from) * (f64::from(k) + rng.range(-0.18, 0.18)) / f64::from(n - 1);
            let (s, c) = canon_sin_cos(turn);
            let near = rng.range(0.8, 1.0);
            ([middle[0] + reach[0] * c * near, middle[1] + reach[1] * s * near], rng.range(size[0], size[1]))
        })
        .collect();
    // The outer ones behind, those over the middle in front.
    clumps.sort_by(|a, b| (b.0[0] - middle[0]).abs().total_cmp(&(a.0[0] - middle[0]).abs()));

    let fork = [foot[0] + rng.range(-0.04, 0.04) * r.wide(), r.base - r.h * rng.range(0.26, 0.33)];
    let lean = lerp(foot, fork, 0.5);
    let bend = [lean[0] + rng.range(-0.02, 0.02) * r.wide(), lean[1]];
    // The trunk spreads at its foot and narrows to its fork; the boughs leave it below its top, so that wood runs on into
    // wood.
    let stands = [(foot, 0.92), (lerp(foot, bend, 0.3), 0.64), (bend, 0.56), (lerp(bend, fork, 0.6), 0.5), (fork, 0.3)];
    let edge = |side: f64| stands.map(|(q, half)| [q[0] + side * half * hand.weight, q[1]]);
    let trunk = poly(&edge(-1.0).into_iter().chain(edge(1.0).into_iter().rev()).collect::<Vec<V>>())?;
    let crook = lerp(bend, fork, 0.55);
    let mut boughs = Vec::new();
    for &(c, _) in &clumps {
        // Each bough bows upwards on its way out.
        let bow = if c[0] < crook[0] { 0.09 } else { -0.09 };
        boughs.push(line(curve(crook, c, bow, 8), 0.6, Nib::Edge));
    }
    let mut out = vec![Figure { faces: vec![(Tone::Black, trunk)], lines: boughs, ..Figure::default() }];
    for (c, radius) in clumps {
        let lobes = pick(rng, [5, 7]);
        let leaves = crown(hand, rng, pt(c)?, radius, lobes)?;
        let body = leaves.region().clone();
        let dark = shade(hand, &leaves, radius * rng.range(0.17, 0.24))?;
        let mut lines = Vec::new();
        for polygon in body.polygons() {
            lines.extend(broken(rng, polygon.outer().points(), c));
        }
        out.push(Figure { body: Some(body.clone()), faces: vec![(Tone::Leaf, body), (Tone::LeafDark, dark)], lines, pressed: Vec::new() });
    }
    Ok(out)
}

/// A clump's outline in two or three strokes, with gaps between them on the side towards the light; heavier on the other.
fn broken(rng: &mut Stream, ring: &[GridPoint], c: V) -> Vec<Line> {
    let points: Vec<V> = ring.iter().map(|&q| v(q)).collect();
    // From the point nearest the light.
    let start = points.iter().enumerate().min_by(|a, b| (a.1[0] + a.1[1]).total_cmp(&(b.1[0] + b.1[1]))).map_or(0, |(i, _)| i);
    let round: Vec<V> = points[start..].iter().chain(&points[..start]).chain(points.get(start)).copied().collect();
    let mut along = vec![0.0];
    for w in round.windows(2) {
        along.push(along.last().copied().unwrap_or(0.0) + length(sub(w[1], w[0])));
    }
    let total = along.last().copied().unwrap_or(0.0);
    let run = |a: f64, b: f64| round.iter().zip(&along).filter(|(_, s)| (a * total..=b * total).contains(*s)).map(|(q, _)| *q).collect::<Vec<V>>();
    let (a, b) = (rng.range(0.02, 0.06), rng.range(0.2, 0.27));
    let gap = rng.range(0.03, 0.06);
    let (d, e) = (rng.range(0.74, 0.8), rng.range(0.93, 0.97));
    // Which way the ring turns does not matter to the heavier stroke: it is the one round the far side.
    let far = |path: &[V]| path.get(path.len() / 2).is_some_and(|q| q[0] + q[1] > c[0] + c[1]);
    [run(a, b), run(b + gap, d), run(d + gap, e)]
        .into_iter()
        .filter(|p| p.len() >= 3)
        .map(|p| {
            let weight = if far(&p) { 0.66 } else { 0.42 };
            line(p, weight, Nib::Stroke)
        })
        .collect()
}

// -------------------------------------------------------------------------------------------------------------- ring

fn ring(rng: &mut Stream, r: Room, n: u32, size: [f64; 2], fallen: bool) -> Result<Vec<Figure>, HandError> {
    // Low stones on a wide oval, so that the ring shows and not the stones.
    let tall = size[1] * 1.55;
    let reach = [r.wide() / 2.0 - size[1] * 0.75, (r.h - tall) / 2.0];
    let middle = [r.mid(), r.base - reach[1]];
    let on = |turn: f64, at: f64| {
        let (s, c) = canon_sin_cos(turn);
        ([middle[0] + reach[0] * at * c, middle[1] + reach[1] * at * s], s)
    };
    // Turns at even distances along the oval, so that the stones do not crowd at its ends.
    const STEPS: u32 = 96;
    let mut along = vec![0.0];
    for k in 0..STEPS {
        let step = length(sub(on(f64::from(k + 1) / f64::from(STEPS), 1.0).0, on(f64::from(k) / f64::from(STEPS), 1.0).0));
        along.push(along.last().copied().unwrap_or(0.0) + step);
    }
    let total = along.last().copied().unwrap_or(1.0);
    let turn_at = |share: f64| {
        let share = share - share.floor();
        along.iter().position(|&a| a >= share * total).unwrap_or(0) as f64 / f64::from(STEPS)
    };
    // The worn circle inside them, in strokes with gaps between.
    let mut worn = Vec::new();
    for [a, b] in [[0.03, 0.2], [0.27, 0.46], [0.55, 0.7], [0.76, 0.95]] {
        let (a, b) = (a + rng.range(-0.02, 0.02), b + rng.range(-0.02, 0.02));
        worn.push(line((0..=14).map(|k| on(a + (b - a) * f64::from(k) / 14.0, 0.74).0).collect(), 0.42, Nib::Texture));
    }
    let phase = rng.unit();
    let down = fallen.then(|| pick(rng, [0, n - 1]));
    let mut stands: Vec<(V, f64, bool)> = (0..n)
        .map(|k| (on(turn_at(phase + (f64::from(k) + rng.range(-0.1, 0.1)) / f64::from(n)), 1.0), down == Some(k)))
        .map(|((q, s), d)| (q, 0.84 + 0.16 * s, d))
        .collect();
    stands.sort_by(|a, b| a.0[1].total_cmp(&b.0[1]).then(a.0[0].total_cmp(&b.0[0])));
    let mut out = vec![Figure { lines: worn, ..Figure::default() }];
    for (foot, scale, lying) in stands {
        let w = rng.range(size[0], size[1]) * scale;
        let h = if lying { w * 0.62 } else { tall * scale * rng.range(0.78, 1.0) };
        let half = if lying { w * 0.8 } else { w / 2.0 };
        let lean = if lying { 0.0 } else { rng.range(-0.3, 0.3) * half };
        let to = |x: f64, y: f64| [foot[0] + half * x + lean * y, foot[1] - h * y];
        let points = [to(-1.0, 0.0), to(-0.88, 0.86), to(-0.2, 1.0), to(0.72, rng.range(0.84, 0.98)), to(1.0, 0.0)];
        let stone = poly(&points)?;
        let dark = combine(&stone, &poly(&[to(0.16, -0.5), to(0.16, 1.5), to(4.0, 1.5), to(4.0, -0.5)])?, BoolOp::Intersection)?;
        out.push(Figure {
            body: Some(stone.clone()),
            faces: vec![(Tone::Pale, stone), (Tone::Dark, dark)],
            lines: vec![line(closed(&points), 0.66, Nib::Edge)],
            pressed: Vec::new(),
        });
    }
    Ok(out)
}
