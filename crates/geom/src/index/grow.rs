//! What an index may still allocate under a byte cap ([`super::CellIndex::set_cap`]): every arena of
//! the index (its slots, the tries of cells, lines and places, the cells' buckets, the blocks' sets
//! and their free lists) grows through [`Grow`], which checks the cap before it reserves.
//!
//! **What is checked.** An arena grows as a push would grow it (to twice its capacity, at least
//! the next item, at least four), and while its old buffer is copied both are alive: the index's
//! heap bytes as the operation began, what it has grown by since, and the new buffer together must
//! be within the cap, or the growth is refused with [`GeomError::TooMuchMemory`] before anything
//! is reserved. Frees during an operation are not credited, so the count only errs high. Without a
//! cap nothing is counted and every arena grows as `Vec::push` grows it: the index is the one it
//! would be without this module.
//!
//! **Working buffers** as large as the region (a build's slots of a ring, and the edges by cell and
//! the vertices by point its pairing reads) are taken through [`Grow::take`] and given back when
//! they go. **Not counted:** the working buffers that follow a change, not the index (the change an
//! edit reads, the trace of what it changed, the paths it walks, the vertices it pairs again).

use crate::GeomError;

use super::bytes;

/// The allowance of one operation on an index: its cap, and the bytes it holds counted so far.
#[derive(Debug)]
pub(crate) struct Grow {
    cap: Option<u64>,
    held: u64,
    /// Whether a growth was refused (the index was left part way through the operation).
    pub(crate) refused: bool,
    /// The first refusal.
    pub(crate) refusal: Option<GeomError>,
}

/// What a push grows a buffer of `capacity` items of `size` bytes to (`RawVec`'s amortized growth).
fn grown(capacity: usize, size: usize) -> usize {
    let least = if size == 1 {
        8
    } else if size <= 1024 {
        4
    } else {
        1
    };
    capacity.saturating_mul(2).max(capacity.saturating_add(1)).max(least)
}

impl Grow {
    /// An operation's allowance on an index that holds `held` bytes, under `cap` (`None`: no cap).
    pub(crate) fn new(cap: Option<u64>, held: u64) -> Self {
        Self { cap, held, refused: false, refusal: None }
    }

    /// The bytes held as the operation began, and what it has grown by since.
    pub(crate) fn held(&self) -> u64 {
        self.held
    }

    /// No cap: every growth goes through, uncounted.
    pub(crate) fn unlimited() -> Self {
        Self::new(None, 0)
    }

    fn check(&mut self, needed: u64, cap: u64) -> Result<(), GeomError> {
        if needed > cap {
            let e = GeomError::TooMuchMemory { needed, cap };
            self.refused = true;
            self.refusal.get_or_insert(e);
            return Err(e);
        }
        Ok(())
    }

    /// Room in `v` for one more item. Under the cap, `v` is grown as a push would grow it, once the
    /// new buffer beside the old one is found within it; refused otherwise, with nothing reserved.
    pub(crate) fn room<T>(&mut self, v: &mut Vec<T>) -> Result<(), GeomError> {
        let Some(cap) = self.cap else { return Ok(()) };
        if self.refused {
            return Err(GeomError::TooMuchMemory { needed: self.held, cap });
        }
        if v.len() < v.capacity() {
            return Ok(());
        }
        let (old, size) = (v.capacity(), size_of::<T>());
        let new = grown(old, size);
        self.check(self.held.saturating_add(bytes(new, size)), cap)?;
        v.reserve_exact(new - v.len());
        self.held = self.held.saturating_add(bytes(v.capacity(), size)).saturating_sub(bytes(old, size));
        Ok(())
    }

    /// `item` pushed onto `v`, within the cap ([`Grow::room`]).
    pub(crate) fn push<T>(&mut self, v: &mut Vec<T>, item: T) -> Result<(), GeomError> {
        self.room(v)?;
        v.push(item);
        Ok(())
    }

    /// An empty working buffer with room for `n` items, checked against the cap before it is made
    /// and counted until it is given back ([`Grow::give`]).
    pub(crate) fn take<T>(&mut self, n: usize) -> Result<Vec<T>, GeomError> {
        self.fresh::<T>(n)?;
        Ok(Vec::with_capacity(n))
    }

    /// A working buffer given back: its bytes are no longer held.
    pub(crate) fn give<T>(&mut self, v: Vec<T>) {
        if self.cap.is_some() {
            self.held = self.held.saturating_sub(bytes(v.capacity(), size_of::<T>()));
        }
    }

    /// A new buffer of `n` items of `T`, checked against the cap before it is made, and counted.
    pub(crate) fn fresh<T>(&mut self, n: usize) -> Result<(), GeomError> {
        let Some(cap) = self.cap else { return Ok(()) };
        let made = bytes(n, size_of::<T>());
        self.check(self.held.saturating_add(made), cap)?;
        self.held = self.held.saturating_add(made);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Under a cap, a buffer grows to the capacity a push gives it (so a capped index holds what
    /// an uncapped one does), and a growth whose new buffer, beside the old and what is held, passes
    /// the cap is refused with nothing reserved.
    #[test]
    fn a_capped_buffer_grows_as_a_push_does_and_refuses_past_its_cap() {
        let (mut pushed, mut capped) = (Vec::<u64>::new(), Vec::<u64>::new());
        let mut grow = Grow::new(Some(u64::MAX), 0);
        for k in 0..1000u64 {
            pushed.push(k);
            grow.push(&mut capped, k).unwrap();
            assert_eq!(capped.capacity(), pushed.capacity(), "after {k}");
        }
        // 4 items held (32 bytes); the next growth makes 8 (64 bytes) beside them: 96 in all.
        let mut v: Vec<u64> = (0..4).collect();
        v.shrink_to_fit();
        let mut grow = Grow::new(Some(95), 32);
        assert_eq!(grow.push(&mut v, 4), Err(GeomError::TooMuchMemory { needed: 96, cap: 95 }));
        assert_eq!((v.len(), v.capacity()), (4, 4), "nothing reserved");
        assert!(grow.refused && grow.push(&mut Vec::<u64>::with_capacity(8), 0).is_err(), "refused from then on");
        let mut grow = Grow::new(Some(96), 32);
        grow.push(&mut v, 4).unwrap();
        assert_eq!(v.capacity(), 8);
    }
}
