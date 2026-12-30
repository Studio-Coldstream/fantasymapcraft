//! The sample store (CONCEPT §2.4, B.3): the lattice samples of one stroke, in sparse pages, read
//! by both evaluators and mirrored by the GPU into its paged `r32float` texture.
//!
//! **Pages.** Lattice point `(i, j)` (at `(i·h, j·h)` on the map) lies in page
//! `(i div 64, j div 64)` (floored division) at texel `(i mod 64, j mod 64)`; a page is
//! [`PAGE`]` × `[`PAGE`] `f32` values in rows of increasing `j`. Pages live in a `BTreeMap`, so
//! every walk over them is in key order (`y`, then `x`). A page exists only once a value in it
//! differs from [`EMPTY`]; a point in no page reads as `EMPTY`.
//!
//! **Stable pages** hold the samples of stable segments. Their number never passes the caller's
//! limit (the GPU's array layers): a write that would need one more is refused, and the sampler
//! checks before it computes anything. **Dirty pages** are the stable pages in which a value
//! changed since the last [`SampleStore::drain_dirty`]: a page is listed exactly when one of its
//! values has different bits from before.
//!
//! **Scratch pages** hold the provisional tail and the predicted tip. They are replaced as a set
//! on every call of the sampler and never touch the stable pages or the dirty list. Each scratch
//! page is whole: it starts as a copy of the stable page with its key (or as `EMPTY`) and then
//! takes the tail's values, so a reader uses the scratch page wherever one exists and the stable
//! page elsewhere ([`SampleStore::shown`]).

use std::collections::{BTreeMap, BTreeSet};

use crate::look::EMPTY;
use fantasymapcraft_brush::BrushError;

/// The side of a page in lattice points.
pub const PAGE: usize = 64;
/// The lattice points of a page.
pub const PAGE_POINTS: usize = PAGE * PAGE;

/// A page's place in lattice space: lattice indices divided by [`PAGE`], rounded down. Ordered by
/// `y`, then `x`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PageKey {
    pub y: i32,
    pub x: i32,
}

impl PageKey {
    /// The page of lattice point `(i, j)` and the point's index in it, or `None` when the point is
    /// beyond any map (a page index outside `i32`).
    pub fn of(i: i64, j: i64) -> Option<(Self, usize)> {
        let side = PAGE as i64;
        let key = Self { x: i32::try_from(i.div_euclid(side)).ok()?, y: i32::try_from(j.div_euclid(side)).ok()? };
        let at = usize::try_from(j.rem_euclid(side) * side + i.rem_euclid(side)).ok()?;
        Some((key, at))
    }

    /// The lattice index of the page's first point.
    pub fn origin(self) -> (i64, i64) {
        (i64::from(self.x) * PAGE as i64, i64::from(self.y) * PAGE as i64)
    }
}

type Page = Box<[f32]>;

fn empty_page() -> Page {
    vec![EMPTY; PAGE_POINTS].into_boxed_slice()
}

/// The lattice samples of one stroke (see the [module](self) docs).
#[derive(Clone, Debug)]
pub struct SampleStore {
    max_pages: u32,
    pages: BTreeMap<PageKey, Page>,
    dirty: BTreeSet<PageKey>,
    scratch: BTreeMap<PageKey, Page>,
}

impl SampleStore {
    /// An empty store that holds at most `max_pages` stable pages.
    pub fn new(max_pages: u32) -> Self {
        Self { max_pages, pages: BTreeMap::new(), dirty: BTreeSet::new(), scratch: BTreeMap::new() }
    }

    pub fn max_pages(&self) -> u32 {
        self.max_pages
    }

    /// The stable pages, in key order.
    pub fn pages(&self) -> impl Iterator<Item = (PageKey, &[f32])> {
        self.pages.iter().map(|(k, p)| (*k, &**p))
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// One stable page.
    pub fn page(&self, key: PageKey) -> Option<&[f32]> {
        self.pages.get(&key).map(|p| &**p)
    }

    pub(crate) fn has_page(&self, key: PageKey) -> bool {
        self.pages.contains_key(&key)
    }

    /// The stable sample at lattice point `(i, j)`; [`EMPTY`] where nothing is stored.
    pub fn get(&self, i: i64, j: i64) -> f32 {
        PageKey::of(i, j).and_then(|(key, at)| self.pages.get(&key)?.get(at).copied()).unwrap_or(EMPTY)
    }

    /// The sample a reader shows at `(i, j)`: the scratch page's where one exists, else the stable
    /// one.
    pub fn shown(&self, i: i64, j: i64) -> f32 {
        let Some((key, at)) = PageKey::of(i, j) else { return EMPTY };
        match self.scratch.get(&key) {
            Some(page) => page.get(at).copied().unwrap_or(EMPTY),
            None => self.get(i, j),
        }
    }

    /// Stores a stable sample. A page is made only for a value that is not [`EMPTY`], and marked
    /// dirty only when the value's bits change. Refused when a new page would pass the limit, or
    /// the point is beyond any map.
    pub(crate) fn set(&mut self, i: i64, j: i64, value: f32) -> Result<(), BrushError> {
        let cap = self.max_pages;
        let (key, at) = PageKey::of(i, j).ok_or(BrushError::TooManyPages { cap })?;
        if !self.pages.contains_key(&key) {
            if value.to_bits() == EMPTY.to_bits() {
                return Ok(());
            }
            if u32::try_from(self.pages.len()).map_or(true, |n| n >= cap) {
                return Err(BrushError::TooManyPages { cap });
            }
        }
        let page = self.pages.entry(key).or_insert_with(empty_page);
        if let Some(slot) = page.get_mut(at)
            && slot.to_bits() != value.to_bits()
        {
            *slot = value;
            self.dirty.insert(key);
        }
        Ok(())
    }

    /// The stable pages changed since the last call, in key order; the list is then empty.
    pub fn drain_dirty(&mut self) -> Vec<PageKey> {
        std::mem::take(&mut self.dirty).into_iter().collect()
    }

    /// Whether any stable page changed since the last [`SampleStore::drain_dirty`].
    pub fn has_dirty(&self) -> bool {
        !self.dirty.is_empty()
    }

    /// The scratch pages of the last call, in key order.
    pub fn scratch_pages(&self) -> impl Iterator<Item = (PageKey, &[f32])> {
        self.scratch.iter().map(|(k, p)| (*k, &**p))
    }

    /// Replaces the scratch set by pages holding `samples` (lattice point and value) over the
    /// stable values. With more than `max_pages` scratch pages nothing is kept and `false` is
    /// returned.
    pub(crate) fn set_scratch(&mut self, samples: &[((i64, i64), f32)], max_pages: u32) -> bool {
        self.scratch.clear();
        for &((i, j), value) in samples {
            let Some((key, at)) = PageKey::of(i, j) else { continue };
            if !self.scratch.contains_key(&key) {
                // A value the stable page already shows needs no scratch page.
                if value.to_bits() == self.get(i, j).to_bits() {
                    continue;
                }
                if u32::try_from(self.scratch.len()).map_or(true, |n| n >= max_pages) {
                    self.scratch.clear();
                    return false;
                }
                let page = self.pages.get(&key).cloned().unwrap_or_else(empty_page);
                self.scratch.insert(key, page);
            }
            if let Some(slot) = self.scratch.get_mut(&key).and_then(|p| p.get_mut(at)) {
                *slot = value;
            }
        }
        true
    }

    pub(crate) fn clear_scratch(&mut self) {
        self.scratch.clear();
    }
}
