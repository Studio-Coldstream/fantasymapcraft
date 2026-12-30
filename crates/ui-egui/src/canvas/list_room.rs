//! The memory the tile lane's display lists take while they are made (#1013). One object can take far more in the making than is
//! kept of it (a long river's outline, a biome's rough edge), so a list is built in a room, as the hit index is
//! ([`Work::in_room`](fantasymapcraft_derive::Work::in_room)): it stops before the first object that does not fit.
//!
//! A batch makes one list at a time, in what the last one needed or, where that was too little, in more, up to what the canvas's
//! allowance leaves beside what is on screen. What it takes now is counted with the caches ([`Room::counted`]), and between lists,
//! and before the first, what is set aside for the next ([`Room::expect`]), so nothing else is given it. In the most there is, a list leaves out each object that does not fit and says so; one that does not fit even so
//! is made a tile at a time, and a tile whose own does not fit is not drawn, said. Each is made again once there is as much room
//! as it needs ([`super::tiles`]).
//!
//! **Who gives it more** (#1053). The lane's thread takes more only between two frames, from what the last of them left
//! ([`Room::leave`]). While a frame runs it waits ([`Room::pin`]): the frame reads what the lists take and gives the rest to others,
//! the hit index for one, and both would have the same memory. What a list has it keeps, whatever is given out after.

use std::sync::{PoisonError, RwLock, RwLockWriteGuard};
use std::time::Duration;

use fantasymapcraft_derive::CancelToken;

/// The room every list may take however little there is: about twice what a map with nothing but land on aged paper needs, so that
/// the canvas goes on.
pub(super) const LEAST: u64 = 8 << 20;

/// Why a list, or what is drawn from it, was not made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum NotMade {
    /// It needs this many bytes or more, which there are not: of its room, and once that has given it up, of what the canvas has free
    /// ([`Room::again`]).
    NoRoom(u64),
    /// Anything else, as it is said.
    Said(String),
}

impl NotMade {
    /// In a person's words.
    pub fn said(self) -> String {
        match self {
            NotMade::NoRoom(_) => crate::i18n::tr("there is too little memory left for it.").to_owned(),
            NotMade::Said(why) => why,
        }
    }
}

impl From<String> for NotMade {
    fn from(why: String) -> NotMade {
        NotMade::Said(why)
    }
}

/// What one list may take, and whether it is to leave out what does not fit: there is no more to give it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Given {
    pub bytes: u64,
    pub last: bool,
}

/// What a batch's lists may take: what the canvas has free, less what the batch's tiles take once they are drawn and the list they
/// are drawn from, once there is one.
pub(super) struct Room {
    tiles: u64,
    /// Always taken for writing, and for a moment: what is counted and what may be taken change together.
    state: RwLock<State>,
}

struct State {
    /// What the canvas has free, as the last frame left it.
    free: u64,
    /// A frame runs: nothing more is taken.
    pinned: bool,
    /// What the next is made in at first, and what is set aside for it or for the one being made.
    next: u64,
    now: u64,
    /// Whether another list is to come.
    more: bool,
    /// What the list the tiles are drawn from takes, and what is counted of it: nothing once the canvas keeps it, and counts it.
    list: u64,
    held: u64,
}

impl State {
    fn left(&self, tiles: u64) -> u64 {
        self.free.saturating_sub(tiles).saturating_sub(self.list)
    }

    /// What the next list is made in, where `left` bytes are left.
    fn next_in(&self, left: u64) -> u64 {
        self.next.clamp(LEAST, left.max(LEAST))
    }

    /// A list was made, or could not be: what it was made in is kept for the next as far as that needs it and `held` leaves it.
    fn rest(&mut self, tiles: u64, held: u64) {
        let left = self.left(tiles);
        self.now = if self.more { told(self.next_in(left), left).min(self.now.saturating_sub(held)) } else { 0 };
    }
}

impl Room {
    /// Room for lists, of which one is `expected` to need so much, where `free` bytes are left for them and the `tiles`. The canvas
    /// keeps a list of `list` bytes the tiles are drawn from, or none (0).
    pub fn new(expected: u64, free: u64, tiles: u64, list: u64) -> Room {
        Room { tiles, state: RwLock::new(State { free, pinned: false, next: expected, now: 0, more: false, list, held: 0 }) }
    }

    fn state(&self) -> RwLockWriteGuard<'_, State> {
        self.state.write().unwrap_or_else(PoisonError::into_inner)
    }

    /// A list is to be made: until it is, and between it and another, its room is set aside, so that what starts beside the batch
    /// before its thread has come to it does not take that. For the frame that starts the batch.
    pub fn expect(&self) {
        let mut s = self.state();
        let left = s.left(self.tiles);
        (s.more, s.now) = (true, told(s.next_in(left), left));
    }

    /// The batch makes no more of them.
    pub fn all_made(&self) {
        let mut s = self.state();
        (s.more, s.now) = (false, 0);
    }

    /// Whether a frame runs: until it has ended, the lists take no more than they have.
    pub fn pin(&self, on: bool) {
        self.state().pinned = on;
    }

    /// The canvas has `free` bytes for the lists and the tiles now. What is counted of a list made in less than [`LEAST`] is what is
    /// left ([`told`]), so with less left it is less.
    pub fn leave(&self, free: u64) {
        let mut s = self.state();
        s.free = free;
        if s.held < s.list {
            s.held = s.held.min(free.saturating_sub(self.tiles));
        }
        if s.now < LEAST {
            s.now = s.now.min(s.left(self.tiles));
        }
    }

    /// What the canvas has free for the lists and the tiles, as it was last told.
    pub fn free(&self) -> u64 {
        self.state().free
    }

    /// `want` bytes for a list that has `has`, or as many as there are, and at the least what it has; waits for the end of the frame
    /// that runs, if that takes more than is set aside. Where the lane takes turns with the frames none runs meanwhile, but for one that
    /// waits for this very work.
    fn take(&self, want: Option<u64>, has: u64, cancel: &CancelToken) -> Given {
        loop {
            if cancel.is_cancelled() {
                // It stops before it takes any.
                return Given { bytes: has.max(LEAST), last: true };
            }
            let mut s = self.state();
            let left = s.left(self.tiles);
            let most = left.max(LEAST);
            let bytes = want.unwrap_or(s.next).clamp(LEAST, most).max(has);
            let counted = told(bytes, left);
            if counted <= s.now || !s.pinned || crate::threads::none_beside() {
                s.now = if has > 0 { counted.max(s.now) } else { counted };
                if want.is_some() {
                    s.next = bytes;
                }
                return Given { bytes, last: bytes >= most };
            }
            drop(s);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// What `make` makes in the bytes it is given, again with more while it has too little and there is more. What it was made in stays
    /// counted: the caller tells what becomes of it.
    fn run<T>(&self, cancel: &CancelToken, make: impl Fn(Given) -> Result<T, NotMade>) -> Result<T, NotMade> {
        let mut given = self.take(None, 0, cancel);
        loop {
            match make(given) {
                Err(NotMade::NoRoom(needed)) if !given.last => {
                    given = self.take(Some(needed.max(given.bytes.saturating_mul(2))), given.bytes, cancel);
                }
                Err(NotMade::NoRoom(needed)) => return Err(NotMade::NoRoom(self.again(needed))),
                made => return made,
            }
        }
    }

    /// What `make` makes in the bytes it is given, again with more while it has too little and there is more. The lane makes one at a
    /// time, and what uses up a list does so in `make`. What it says there is no room for is told as [`Room::again`].
    pub fn make<T>(&self, cancel: &CancelToken, make: impl Fn(Given) -> Result<T, NotMade>) -> Result<T, NotMade> {
        let made = self.run(cancel, make);
        self.state().rest(self.tiles, 0);
        made
    }

    /// [`Room::make`], of the list the batch's tiles are drawn from, which it then holds, of as many bytes as `size` says: counted all
    /// the while.
    pub fn make_kept<T>(&self, cancel: &CancelToken, make: impl Fn(Given) -> Result<T, NotMade>, size: impl Fn(&T) -> u64) -> Result<T, NotMade> {
        let made = self.run(cancel, make);
        self.holds(made.as_ref().map_or(0, size));
        made
    }

    /// How much the canvas is to have free before what needs `needed` bytes is worth another try: more than it had for this one, by
    /// all that was missing.
    pub fn again(&self, needed: u64) -> u64 {
        let s = self.state();
        s.free.saturating_add(needed.saturating_sub(s.left(self.tiles)))
    }

    /// [`Room::again`], for what `missing` bytes more would have done.
    pub fn lacking(&self, missing: u64) -> u64 {
        self.state().free.saturating_add(missing)
    }

    /// The batch holds the list its tiles are drawn from, of `bytes`.
    fn holds(&self, bytes: u64) {
        let mut s = self.state();
        let held = told(bytes, s.left(self.tiles));
        (s.held, s.list) = (held, bytes);
        s.rest(self.tiles, held);
    }

    /// The canvas keeps that list, and counts it.
    pub fn keep(&self) {
        self.state().held = 0;
    }

    /// What is set aside for the list being made, or to be made next, and what one made takes, unless the canvas counts it.
    pub fn counted(&self) -> u64 {
        let s = self.state();
        s.now.saturating_add(s.held)
    }
}

/// `bytes` as they are counted where `left` were. All of them: a list is made in no more than there is. Only one made with less than
/// [`LEAST`] left takes more, for the canvas goes on in any budget, and what is not there can be kept from nothing else.
fn told(bytes: u64, left: u64) -> u64 {
    if left < LEAST { bytes.min(left) } else { bytes }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What needs more than is expected is made again in more, counted all the while; what needs more than there is is not made,
    /// and neither takes anything once it has ended.
    #[test]
    fn a_list_is_made_in_more_room_until_there_is_no_more() {
        let room = Room::new(0, 64 << 20, 0, 0);
        let go = CancelToken::new();
        let needs = |bytes: u64| room.make(&go, |g| if g.bytes < bytes { Err(NotMade::NoRoom(g.bytes + 1)) } else { Ok((g.bytes, g.last, room.counted())) });
        let (given, last, counted) = needs(33 << 20).unwrap();
        assert!(given >= 33 << 20 && last == (given == 64 << 20) && counted == given, "{given}, {counted} counted");
        assert!(matches!(needs(65 << 20), Err(NotMade::NoRoom(least)) if least > 64 << 20));
        assert_eq!(room.counted(), 0);
        // With next to nothing left a plain list is made all the same.
        assert_eq!(Room::new(1 << 30, 1 << 10, 0, 0).make(&go, |g| Ok((g.bytes, g.last))), Ok((LEAST, true)));
    }

    /// Review of #1013: what the tiles take once they are drawn is left free by the list they are drawn from, and all a list takes
    /// is counted, so the two are never more than is told.
    #[test]
    fn the_tiles_room_is_set_aside_first_and_a_list_is_counted_whole() {
        let (room, go) = (Room::new(1 << 30, 60 << 20, 16 << 20, 0), CancelToken::new());
        assert_eq!(room.make(&go, |g| Ok(g.bytes)), Ok(44 << 20));
        // What is made beside that list has what it leaves.
        room.holds(30 << 20);
        assert_eq!(room.counted(), 30 << 20);
        assert_eq!(room.make(&go, |g| Ok((g.bytes, room.counted()))), Ok((14 << 20, 44 << 20)));
        room.keep();
        assert_eq!(room.counted(), 0);
    }

    /// What a list is to be made in is counted before its batch's thread has come to it, and between it and the next, however much is
    /// left: else what starts beside the batch meanwhile is given the same memory.
    #[test]
    fn a_lists_room_is_set_aside_before_it_is_made_and_between_two() {
        for free in [1 << 20, 60 << 20] {
            let room = Room::new(20 << 20, free, 0, 0);
            room.expect();
            let before = room.counted();
            assert!(before > 0 && before <= free, "{before} of {free}");
            assert_eq!(room.make(&CancelToken::new(), |_| Ok(room.counted())), Ok(before), "as much as it is made in");
            room.holds(free / 4);
            let between = room.counted();
            assert!(between > free / 4 && between <= free, "{between} of {free}: the list made, and room for the next");
            room.all_made();
            assert_eq!(room.counted(), free / 4);
        }
    }

    /// With next to nothing left a list is counted as what is left, and as less when less is; one that was given its memory keeps it.
    #[test]
    fn what_is_counted_where_too_little_is_left_follows_what_is() {
        for (free, falls) in [(4 << 20, true), (40 << 20, false)] {
            let room = Room::new(0, free, 1 << 20, 0);
            room.expect();
            let before = room.counted();
            room.leave(3 << 20);
            assert_eq!(room.counted(), if falls { 2 << 20 } else { before });
        }
    }

    /// #1053: a list that needs more than was set aside waits for the frame that runs, and then takes no more than that left: here the
    /// hit index was given most of it in between. Once that is back it is made whole.
    #[test]
    fn a_list_grows_only_into_what_the_last_frame_left() {
        use std::sync::atomic::{AtomicBool, Ordering};
        const MIB: u64 = 1 << 20;
        let (room, go, ended) = (Room::new(0, 64 * MIB, 0, 0), CancelToken::new(), AtomicBool::new(false));
        room.pin(true);
        room.expect();
        let set_aside = room.counted();
        assert!(set_aside < 24 * MIB);
        let index = 64 * MIB - 24 * MIB;
        let (tell, told) = std::sync::mpsc::channel();
        let needs = |g: Given| {
            tell.send(g.bytes).unwrap();
            assert!(g.bytes <= set_aside || ended.load(Ordering::SeqCst), "it grew while the frame ran");
            assert!(room.counted() >= g.bytes, "all it takes is counted");
            if g.bytes < 32 * MIB { Err(NotMade::NoRoom(32 * MIB)) } else { Ok(g.bytes) }
        };
        std::thread::scope(|scope| {
            let (room, ended, go) = (&room, &ended, &go);
            let made = scope.spawn(move || room.make(go, needs));
            // It has had too little by now, and asks for more.
            assert_eq!(told.recv().unwrap(), set_aside);
            assert_eq!(room.counted(), set_aside);
            ended.store(true, Ordering::SeqCst);
            room.leave(64 * MIB - index);
            room.pin(false);
            let least = match made.join().unwrap() {
                Err(NotMade::NoRoom(least)) => least,
                made => panic!("{made:?} beside the index"),
            };
            assert!(told.try_iter().all(|bytes| bytes + index <= 64 * MIB), "the two have more than there is");
            assert!(least > 64 * MIB - index && least <= 64 * MIB, "tried again once the index gives it back: {least}");
        });
        room.leave(64 * MIB);
        assert_eq!(room.make(&go, |g| if g.bytes < 32 * MIB { Err(NotMade::NoRoom(32 * MIB)) } else { Ok(()) }), Ok(()));
    }
}
