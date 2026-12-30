//! FantasyMapCraft `city` (layer 4, rank 40): houses in rows along streets, town walls, and quarters that fill themselves, the same bit for bit on
//! every target, each with a key of its own so that it keeps its identity when streets are edited
//! (architecture §4.3, HP-09; the first City spike).
//!
//! - [`rows`]: the houses of the rows a [`Town`] asks for;
//! - [`rederive`]: the same after an edit, against the houses that stand ([`Standing`]): what is
//!   kept, changed, new and gone, with everything the user did by hand kept or reported;
//! - [`reach`]: how far an edit carries, the `r` of the guarantee below;
//! - [`rewall`]: a town wall with its towers and gates, worked out and kept through edits the same way, and
//!   the ground houses must keep off (`src/wall.rs`, with its own guarantee);
//! - [`blocks`]: the ground that streets, walls and water enclose (`src/blocks.rs`);
//! - [`fill`]: [`rederive`] for a town with [`Quarter`]s, which give the streets of their blocks rows and put back buildings behind
//!   them (`src/quarter.rs`, with its own guarantee).
//!
//! **The key.** A *stretch* is the street between two neighbouring steps. Houses on one side of it
//! are numbered from both of its ends towards the middle, so a key ([`HouseKey`]) is the step
//! counted from, which way along the street (ahead or back), the side, and the number. The
//! street's id is not in it: step keys are unique over the town, so cutting a street in two or
//! joining two ends changes no key as long as the steps keep theirs.
//!
//! **How rows are laid, and why each part is local.**
//! 1. *Lots* (`src/lots.rs`). Every side of every stretch is cut into lots, front on the set-back
//!    line, from the hash of each lot's key: which kind of house, its size, the gap before it. Lots
//!    read their own stretch and nothing else. A street that crosses at the end of the stretch then
//!    takes away the lots it covers, and the next one becomes the corner's, up to that street; the
//!    rest stay as they were.
//! 2. *Corners.* Where lots of two stretches want the same ground, the wider street's lot has it,
//!    then the one whose step key is lower. The claim is the *lot*, whether or not a house stands on
//!    it, so who gets a corner never depends on a third lot, and thinning opens no other place.
//! 3. *Fitting* (`src/fit.rs`). A lot that touches another street, an obstacle, or ground claimed by
//!    a lot before it gets the largest house that still fits inside the lot, against what cut it;
//!    with none, it stays empty. A house never leaves its lot, but for a yard (4), so it cannot disturb a neighbour.
//! 4. *Yards.* A lot's own number says whether its house stands back from the street with a yard, and how far.
//!    That takes ground behind the lot, and only where no lot lies, so a yard never costs another house
//!    its place; with less room the yard is smaller, or there is none.
//! 5. *Density* keeps a lot's house when the lot's own number lies below it: raising it only adds.
//!
//! **The guarantee.** *Changed ground* is every stretch, as it was and as it is now, whose line, street's
//! width or rows (which sides have one, and their styles) changed; every obstacle that changed; and every
//! house changed by hand. *A house whose own stretch did not change, and which lies farther than
//! [`reach`] from all changed ground, keeps its key, kind, place, footprint and yard bit for bit.* On a straight
//! street, moving a step changes the lines of the two stretches that meet in it; on a smooth one the
//! neighbours' curves bend too, four in all. Changing what a style says is a change to every row that
//! uses it.
//!
//! The street's drawn line comes from the caller ([`Line::Curved`], `lines::route_spans`), because
//! `lines` is of the same layer. Arithmetic is IEEE `+ − × ÷ sqrt` and `base::canon`'s sine and
//! cosine in a fixed order; whether footprints overlap is decided in exact integers on the grid.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod blocks;
mod error;
mod fit;
mod ground;
mod hash;
mod lots;
mod near;
mod plane;
mod quarter;
mod rederive;
mod trees;
mod wall;

use fantasymapcraft_base::{Mu, ObjectId, Seed};
use fantasymapcraft_doc::{LineShape, Payload, SlotKey, Xform};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Ring};

pub use blocks::{Block, blocks};
pub use error::CityError;
pub use fit::{Rows, reach, row_styles, rows};
pub use near::{fill_near, rederive_near};
pub use quarter::{BackKey, BackStyle, Filled, Quarter, fill};
pub use rederive::{Rederived, Standing, rederive};
pub use trees::{TreeKey, TreeStyle};
pub use wall::{GateStyle, PartKey, Rewalled, TowerStyle, Wall, rewall};

/// The recipe that lays rows. A change that moves any house raises it.
pub const RECIPE_VERSION: u32 = 1;
/// The most kinds of house in a style.
pub const MAX_KINDS: usize = 64;
/// The largest weight of one kind.
pub const MAX_WEIGHT: u32 = 1 << 20;
/// The widest street, deepest set-back, widest gap and longest side of a house, in map units.
pub const MAX_LENGTH_MU: f64 = 4096.0;
/// The shortest side of a house, in map units.
pub const MIN_HOUSE_MU: f64 = 1.0 / 16.0;
/// How far [`RowStyle::variety`] 1 makes a house larger or smaller than its drawing.
pub const SIZE_VARY: f64 = 0.12;

/// A step's identity: unique over the town's streets, kept when the step moves, never used again.
/// Two streets may share one only where one ends and the other begins (a street cut in two); before
/// one of those is turned round, that end needs a key of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StepKey(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub key: StepKey,
    pub at: GridPoint,
}

/// The line a street is drawn along.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// Straight from step to step.
    Straight,
    /// One polyline per stretch, each from its step to the next (`lines::route_spans`).
    Curved(Vec<Vec<GridPoint>>),
}

/// A street: at least two steps and a full width. A street that returns to its start is closed by
/// giving its last step the first one's key.
#[derive(Clone, Debug, PartialEq)]
pub struct Street {
    pub id: ObjectId,
    pub steps: Vec<Step>,
    pub width: Mu,
    pub line: Line,
}

impl Street {
    pub(crate) fn closed(&self) -> bool {
        self.steps.len() > 2 && self.steps.first().map(|s| s.key) == self.steps.last().map(|s| s.key)
    }
}

/// The side of a street, walking along its steps, as the map is seen (`y` down).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    Left,
    Right,
}

/// Which way along the street a lot is counted from its step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Way {
    Ahead,
    Back,
}

/// Which house is which (see the crate documentation).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HouseKey {
    pub step: StepKey,
    pub way: Way,
    pub side: Side,
    /// Lots from the step, starting at 0.
    pub ordinal: u32,
}

/// How many lots a run may count. A slot with this ordinal or a higher one is no lot's: a tree has it ([`TreeKey`]), and what is past it
/// is kept for kinds to come.
pub(crate) const LOTS: u32 = 1 << 31;

/// Whether `slot` is one that something of `owner` may have: a tower or gate of a town wall, a house of a street, a house, back building or
/// tree of a quarter. A wood counts its own in another way, and any slot is one; nothing else places things.
pub fn is_key(owner: &Payload, slot: SlotKey) -> bool {
    match owner {
        Payload::Wall(_) => PartKey::from_slot(slot).is_some(),
        Payload::Line(l) if matches!(l.shape, LineShape::Route { .. }) => HouseKey::from_slot(slot).is_some(),
        Payload::Quarter(_) => slot.ordinal == LOTS || BackKey::from_slot(slot).is_some() || HouseKey::from_slot(slot).is_some(),
        Payload::FillArea(_) => true,
        _ => false,
    }
}

impl HouseKey {
    /// The key as the slot of an instance (`doc`), under the row's own object.
    pub fn slot(self) -> SlotKey {
        let run = i32::from(self.way == Way::Back) * 2 + i32::from(self.side == Side::Right);
        SlotKey { cell: [self.step.0.cast_signed(), run], ordinal: self.ordinal }
    }

    /// The key a slot stores; `None` for a slot no row made.
    pub fn from_slot(slot: SlotKey) -> Option<Self> {
        let (way, side) = match slot.cell[1] {
            0 => (Way::Ahead, Side::Left),
            1 => (Way::Ahead, Side::Right),
            2 => (Way::Back, Side::Left),
            3 => (Way::Back, Side::Right),
            _ => return None,
        };
        (slot.ordinal < LOTS).then_some(Self { step: StepKey(slot.cell[0].cast_unsigned()), way, side, ordinal: slot.ordinal })
    }
}

impl From<HouseKey> for SlotKey {
    fn from(key: HouseKey) -> Self {
        key.slot()
    }
}

/// One kind of house a row may build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HouseKind {
    /// The caller's number for it.
    pub id: u32,
    /// The drawing's footprint about its anchor, in quanta at scale 1 and unrotated: its bottom
    /// edge (largest `y`) is the front.
    pub footprint: GridRect,
    /// How often it is drawn, 1 to [`MAX_WEIGHT`].
    pub weight: u32,
}

/// How a row is built.
#[derive(Clone, Debug, PartialEq)]
pub struct RowStyle {
    pub kinds: Vec<HouseKind>,
    /// From the street's edge to the fronts; also kept to every other street's edge.
    pub set_back: Mu,
    /// Fronts stand back by up to this much more, each by its own number.
    pub stagger: Mu,
    pub yards: Yards,
    /// The least and the greatest gap between neighbours; most are near the least (the cube of an
    /// even draw), so rows stand close with an alley now and then.
    pub gap: [Mu; 2],
    /// The share of lots that are built, 0 to 1. Raising it only adds houses.
    pub density: f64,
    /// 0: one kind of house, at its drawing's size, on each side about a step. 1: every lot
    /// draws its own kind, and its size by up to [`SIZE_VARY`].
    pub variety: f64,
    pub seed: Seed,
}

/// Front yards: some houses of a row stand well back from the others, with a garden before them. A house that
/// has no room for its yard behind its row gets a smaller one, or none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Yards {
    /// The share of lots that want a yard, 0 to 1. A market town looks right with
    /// [`Yards::CENTRE`] at its centre and [`Yards::EDGE`] at its sparse edge.
    pub share: f64,
    /// How deep a yard is, at the least and at the most, from where the house would stand without one; real ones
    /// are [`Yards::METRES`].
    pub depth: [Mu; 2],
}

impl Yards {
    pub const CENTRE: f64 = 0.08;
    pub const EDGE: f64 = 0.4;
    pub const METRES: [f64; 2] = [3.0, 8.0];
    /// Every house on its row's line.
    pub const NONE: Yards = Yards { share: 0.0, depth: [Mu(0.0), Mu(0.0)] };

    /// Yards of real depth on a map of so many units to the metre.
    pub fn of(share: f64, units_per_metre: f64) -> Yards {
        Yards { share, depth: Self::METRES.map(|m| Mu(m * units_per_metre)) }
    }
}

/// A row to build: one side of a street, whole or from one of its steps to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub street: ObjectId,
    pub side: Side,
    /// Two steps of the street, in either order; on a closed street the row runs from the first
    /// ahead to the second, past the start if need be.
    pub between: Option<(StepKey, StepKey)>,
    /// Index into [`Town::styles`].
    pub style: usize,
}

/// Everything rows are worked out from. The order of streets, rows and obstacles does not matter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Town {
    /// Every street, with or without rows: houses keep off them all.
    pub streets: Vec<Street>,
    pub rows: Vec<Row>,
    pub styles: Vec<RowStyle>,
    /// Ground to keep off: water, squares, walls, placed landmarks.
    pub obstacles: Vec<MultiPolygon>,
}

/// A house of a row, or a tower or gate of a wall ([`PartKey`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct House<K = HouseKey> {
    pub key: K,
    /// The [`HouseKind::id`].
    pub kind: u32,
    /// Where its drawing's anchor stands, its turn and size, as an instance stores them.
    pub xform: Xform,
    /// The ground it covers, on the grid.
    pub footprint: Ring,
}

/// Ceilings of [`CityBudget`], whatever a caller sets.
pub const MAX_POINTS: u64 = 1 << 20;
pub const MAX_LOTS: u64 = 1 << 18;
pub const MAX_CELLS: u64 = 1 << 24;
pub const MAX_CHECKS: u64 = 1 << 32;

/// The bounds a call is checked against before the work they bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CityBudget {
    /// Points of all street lines.
    pub max_points: u64,
    /// Vertices of all obstacles.
    pub max_vertices: u64,
    /// Lots, estimated from the streets' lengths and the narrowest house; and standing houses.
    pub max_lots: u64,
    /// Entries in the indexes by place.
    pub max_cells: u64,
    /// Steps of work: line points read and pairs of shapes compared.
    pub max_checks: u64,
}

impl Default for CityBudget {
    fn default() -> Self {
        Self { max_points: 1 << 18, max_vertices: 1 << 18, max_lots: 1 << 17, max_cells: 1 << 22, max_checks: 1 << 26 }
    }
}

/// What is left of a budget's checks.
pub(crate) struct Meter {
    left: u64,
    max: u64,
}

impl Meter {
    pub(crate) fn new(budget: &CityBudget) -> Self {
        let max = budget.max_checks.min(MAX_CHECKS);
        Self { left: max, max }
    }

    /// Takes `n` steps of work, before they are done.
    pub(crate) fn charge(&mut self, n: usize) -> Result<(), CityError> {
        self.left = self.left.checked_sub(n as u64).ok_or(CityError::TooMuchWork { max: self.max })?;
        Ok(())
    }
}

/// `needed` of `what` if it is within `max` (clamped to `ceiling`), else the refusal.
pub(crate) fn at_most(what: &'static str, needed: u64, max: u64, ceiling: u64) -> Result<(), CityError> {
    let max = max.min(ceiling);
    if needed <= max { Ok(()) } else { Err(CityError::TooMany { what, needed, max }) }
}
