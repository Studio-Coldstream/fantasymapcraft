//! FantasyMapCraft `base` (layer 0): the vocabulary every other crate shares.
//!
//! - [`ids`]: `ObjectId` (allocated and derived namespaces), `MapId`, `CommandId`, `TxId`,
//!   `InvocationId`, and the never-rewinding `IdAllocator`; [`seed`]: seeds and their derivation
//!   from the map seed and a transaction;
//! - [`units`]: map units, screen pixels and the stored grid; [`limits`]: `Limits`;
//! - [`message`]: the English-keyed `Message` and the error contract (`Explain`);
//! - [`sample`]: `Sample`, a timestamped input sample with its view scale;
//! - [`blake3`]: BLAKE3 (hash, keyed hash, key derivation, extendable output) over input of any
//!   length, the reference algorithm;
//! - [`canon`]: canonical arithmetic shared by every geometry crate (half-even rounding, sine and
//!   cosine, subdivision and disc polygon counts), so results agree bit for bit on every target;
//! - [`io`]: the directory capability (`DirCap`, `Source`, `Sink`, `Name`, `ReplaceTarget`,
//!   `IoRefusal`) through which lower crates read and write, without touching the file system
//!   themselves, and the durable write built on it;
//! - [`clock`] and [`parallel`]: the `Clock` and `WallClock` traits, implemented by `platform`, and
//!   the `Parallel` trait, still to come there.
//!
//! Status: complete for roadmap P0c's first step. The `Authority` capability of architecture §4.2
//! comes with `platform`'s confined file access.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod blake3;
pub mod canon;
pub mod clock;
pub mod ids;
pub mod io;
pub mod limits;
pub mod message;
pub mod parallel;
pub mod sample;
pub mod seed;
pub mod units;

pub use clock::{Clock, WallClock, Zone};
pub use ids::{CommandId, IdAllocator, IdRange, IdsExhausted, InvocationId, MapId, ObjectId, TxId};
pub use limits::Limits;
pub use message::{Arg, Explain, Message, unwritable};
pub use parallel::Parallel;
pub use sample::{Sample, Tilt, Tool};
pub use seed::Seed;
pub use units::{Mu, QUANTA_PER_MU, Quanta, ScreenPx};
