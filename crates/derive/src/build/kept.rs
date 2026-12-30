//! What a host keeps between its builds ([`Sheets`]): the paper sheets, rivers, roads, water
//! lines and stippled symbols they made, for the next build that asks for the same.
//!
//! Every canvas tile of a view draws the same sheet, the tiles along a coast or a road each need
//! the whole land's water line and the whole road, and every tile every river. Made again for each
//! tile, an aged sheet held back the tiles that show an edit (#784), and a long coast's line took
//! longer than all else in them (#337).
//!
//! Each thing kept is a function of what it is kept with, compared whole, so a list is the same
//! whether its parts were made or found. A thing is made outside the lock, so no build waits for
//! another's (builds at once before the first is kept may each make it). What is refused is not
//! kept. Of each kind the last made are kept, so many and no more than so many points.

use std::collections::BTreeSet;
use std::sync::{Arc, PoisonError, RwLock};

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::MultiPolygon;
use fantasymapcraft_pack::{ItemId, Role, Symbol, WaterLineStyle};
use fantasymapcraft_region::WaterBudget;

use super::lines::{LaidRiver, RiverKey, RouteKey, RouteShape, Shape};
use super::paper::{KeptSheet, Made};
use super::plumbing::{steps, vertices};
use crate::SymbolDef;

/// How many sheets are kept: a host may draw more than one paper.
const SHEETS: usize = 4;
/// How many roads, and as many rivers, and the points of them all, their steps counted.
const LINES: (usize, u64) = (1024, 1 << 18);
/// How many water lines, and the points of them all, their lands counted.
const WATER: (usize, u64) = (64, 1 << 21);
/// How many pieces of rock with the water taken out, and the points of them all.
const DRY: (usize, u64) = (256, 1 << 19);
/// How many symbols made of dots, and the points of them all.
const DOTTED: (usize, u64) = (256, 1 << 20);

/// `native` bytes for what one process keeps, and a quarter of it in a browser, whose tabs have less.
pub const fn process_bytes(native: u64) -> u64 {
    if cfg!(target_family = "wasm") { native / 4 } else { native }
}

/// How many rivers as `lines` lays them out ([`LAID`]), and the bytes of them all with what each was made from.
const RIVERS: (usize, u64) = (512, process_bytes(16 << 20));
/// The rivers last laid out in this process, whoever asked: the canvas draws them, a river is fitted to the one it ends in, and a
/// stroke of the brush keeps off them, each many times over for one change. No session's: they outlast a map that is closed, within
/// [`RIVERS`], and are in no session's account.
static LAID: Rivers = Shelf::new();
type Rivers = Shelf<RiverKey, Arc<LaidRiver>>;

/// The river of `key`, found or made by `make` ([`LAID`]).
pub(super) fn laid_river<E>(key: RiverKey, make: impl FnOnce(&RiverKey) -> Result<Arc<LaidRiver>, E>) -> Result<Arc<LaidRiver>, E> {
    LAID.laid(key, make)
}

impl Rivers {
    /// The river of `key`, found or made by `make`.
    pub(super) fn laid<E>(&self, key: RiverKey, make: impl FnOnce(&RiverKey) -> Result<Arc<LaidRiver>, E>) -> Result<Arc<LaidRiver>, E> {
        self.find_or(key, RIVERS, make, |from, r| laid_bytes(from, r))
    }

    /// How many bytes the rivers it keeps have, and how many it may.
    #[cfg(test)]
    pub(super) fn held(&self) -> (u64, u64) {
        let kept = self.0.read().unwrap_or_else(PoisonError::into_inner);
        (kept.iter().map(|(from, laid, _)| laid_bytes(from, laid)).sum(), RIVERS.1)
    }
}

/// The bytes `v` owns, by capacity.
pub(super) fn owned<T>(v: &Vec<T>) -> u64 {
    steps(v.capacity()).saturating_mul(steps(size_of::<T>()))
}

/// The bytes of a river laid out and of what it was made from: every buffer kept. Each field is named, so one more cannot be left out.
pub(super) fn laid_bytes(from: &RiverKey, laid: &LaidRiver) -> u64 {
    let (fantasymapcraft_lines::River { centreline, half_widths, left, right, outline, meander: _, relaxed: _ }, entries) = laid;
    let entry = |e: &fantasymapcraft_lines::confluence::Entry| {
        let fantasymapcraft_lines::confluence::Entry { along, room: _ } = e;
        along.iter().map(owned).fold(owned(along), u64::saturating_add)
    };
    let river = [owned(centreline), owned(half_widths), owned(left), owned(right), outline.heap_bytes().unwrap_or(u64::MAX)];
    let own = steps(size_of::<LaidRiver>().saturating_add(size_of::<RiverKey>()));
    river.into_iter().chain(entries.iter().flatten().map(entry)).chain([from.bytes()]).fold(own, u64::saturating_add)
}

/// The last things made of one kind, newest first, with what each was made from and its weight.
pub struct Shelf<K, V>(RwLock<Vec<(K, V, u64)>>);

impl<K, V> Default for Shelf<K, V> {
    fn default() -> Self {
        Shelf::new()
    }
}

impl<K, V> Shelf<K, V> {
    /// An empty one.
    pub const fn new() -> Self {
        Shelf(RwLock::new(Vec::new()))
    }
}

impl<K: PartialEq, V: Clone> Shelf<K, V> {
    /// What was made from `key`: found, or made by `make` and kept with its weight, the oldest let
    /// go past `most` things or `weight` in all. One heavier than that alone is not kept. Builds
    /// that go round more things than fit find none of them, and make each as if none were kept.
    pub fn find_or<E>(&self, key: K, (most, weight): (usize, u64), make: impl FnOnce(&K) -> Result<V, E>, weigh: impl FnOnce(&K, &V) -> u64) -> Result<V, E> {
        let found = self.0.read().unwrap_or_else(PoisonError::into_inner).iter().find(|(from, ..)| *from == key).map(|(_, v, _)| v.clone());
        if let Some(v) = found {
            return Ok(v);
        }
        let v = make(&key)?;
        let w = weigh(&key, &v);
        if w <= weight {
            let mut kept = self.0.write().unwrap_or_else(PoisonError::into_inner);
            kept.retain(|(from, ..)| *from != key);
            kept.insert(0, (key, v.clone(), w));
            let mut sum = 0u64;
            let fits = kept.iter().take(most).take_while(|(.., w)| {
                sum = sum.saturating_add(*w);
                sum <= weight
            });
            let fits = fits.count();
            kept.truncate(fits);
        }
        Ok(v)
    }
}

/// What a water line is made from.
#[derive(PartialEq)]
pub(super) struct WaterKey {
    pub(super) land: Arc<MultiPolygon>,
    pub(super) style: WaterLineStyle,
    pub(super) limits: Limits,
    pub(super) budget: WaterBudget,
}

/// What a symbol's dots are made from: its pack (by the hash of its content), its id and the roles
/// that are dots.
pub(super) type DottedKey = ([u8; 32], ItemId, BTreeSet<Role>);

/// What a host's builds made last (the module docs): given to them with
/// [`super::GivenCoasts::with_sheets`]. A build given none makes its own.
#[derive(Default)]
pub struct Sheets {
    sheets: Shelf<Made, KeptSheet>,
    rivers: Shelf<RiverKey, Arc<Shape>>,
    roads: Shelf<RouteKey, Arc<RouteShape>>,
    water: Shelf<WaterKey, Arc<MultiPolygon>>,
    dotted: Shelf<DottedKey, Option<Arc<Symbol>>>,
    dry: Shelf<[u8; 32], Arc<MultiPolygon>>,
}

impl std::fmt::Debug for Sheets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let sheets = self.sheets.0.read().map_or(0, |k| k.len());
        f.debug_struct("Sheets").field("sheets", &sheets).finish_non_exhaustive()
    }
}

impl Sheets {
    pub(super) fn sheet<E>(&self, key: Made, make: impl FnOnce() -> Result<KeptSheet, E>) -> Result<KeptSheet, E> {
        self.sheets.find_or(key, (SHEETS, u64::MAX), |_| make(), |_, _| 0)
    }

    pub(super) fn road<E>(&self, key: RouteKey, make: impl FnOnce() -> Result<Arc<RouteShape>, E>) -> Result<Arc<RouteShape>, E> {
        self.roads.find_or(key, LINES, |_| make(), |from, r| steps(from.steps.len()).saturating_add(r.vertices()))
    }

    pub(super) fn river<E>(&self, key: RiverKey, make: impl FnOnce(&RiverKey) -> Result<Arc<Shape>, E>) -> Result<Arc<Shape>, E> {
        let weigh = |from: &RiverKey, r: &Arc<Shape>| {
            let held = from.steps().saturating_add(r.near_mouth.len()).saturating_add(r.near_source.len()).saturating_add(r.middle.len());
            vertices(&r.outline).saturating_add(steps(held))
        };
        self.rivers.find_or(key, LINES, make, weigh)
    }

    pub(super) fn water<E>(&self, key: WaterKey, make: impl FnOnce() -> Result<Arc<MultiPolygon>, E>) -> Result<Arc<MultiPolygon>, E> {
        self.water.find_or(key, WATER, |_| make(), |from, line| vertices(&from.land).saturating_add(vertices(line)))
    }

    /// What is seen of a piece of rock beside the water over it, by the digest of both.
    pub(super) fn dry<E>(&self, key: [u8; 32], make: impl FnOnce() -> Result<Arc<MultiPolygon>, E>) -> Result<Arc<MultiPolygon>, E> {
        self.dry.find_or(key, DRY, |_| make(), |_, rock| vertices(rock).saturating_add(4))
    }

    pub(super) fn dotted(&self, key: DottedKey, make: impl FnOnce() -> Option<Arc<Symbol>>) -> Option<Arc<Symbol>> {
        let weigh = |_: &DottedKey, s: &Option<Arc<Symbol>>| s.as_ref().map_or(0, |s| SymbolDef::Art(Arc::clone(s)).points());
        let made: Result<_, std::convert::Infallible> = self.dotted.find_or(key, DOTTED, |_| Ok(make()), weigh);
        made.ok().flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::Shelf;

    /// The last made are found, the oldest let go past either bound; what is refused, or too heavy
    /// alone, is not kept and lets nothing go.
    #[test]
    fn a_shelf_keeps_the_last_made_within_its_bounds() {
        let shelf = Shelf::<u32, u64>::default();
        // Asks for `key`, weighing `w`: whether it was made.
        let asked = |key: u32, w: u64| {
            let mut made = false;
            let make = |_: &u32| {
                made = true;
                if w == 0 { Err(()) } else { Ok(w) }
            };
            let _ = shelf.find_or(key, (3, 10), make, |_, w| *w);
            made
        };
        assert!(asked(1, 4) && asked(2, 4) && !asked(1, 4) && !asked(2, 4));
        assert!(asked(3, 0) && asked(3, 0), "a refusal is asked again");
        assert!(asked(4, 11) && asked(4, 11), "too heavy to keep");
        assert!(!asked(1, 4) && !asked(2, 4), "and neither let anything go");
        assert!(asked(5, 4) && !asked(2, 4) && !asked(5, 4), "past the weight");
        assert!(asked(1, 4), "the oldest went");
        for key in 6..9 {
            assert!(asked(key, 1));
        }
        assert!(!asked(6, 1) && !asked(8, 1) && asked(1, 4), "past the number");
    }
}
