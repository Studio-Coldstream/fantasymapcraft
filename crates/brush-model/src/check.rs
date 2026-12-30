//! Small checks shared by the validators, and deserialization through validation.

use std::convert::Infallible;
use std::fmt;
use std::marker::PhantomData;

use fantasymapcraft_base::Limits;

use serde::de::{DeserializeSeed, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

use crate::BrushModelError;

/// `Ok` if `v` is finite and within `lo..=hi`.
pub(crate) fn range(field: &'static str, v: f64, lo: f64, hi: f64) -> Result<(), BrushModelError> {
    if v.is_finite() && (lo..=hi).contains(&v) { Ok(()) } else { Err(BrushModelError::OutOfRange { field }) }
}

/// `Ok` if `v` is finite, positive and at most `hi`.
pub(crate) fn positive(field: &'static str, v: f64, hi: f64) -> Result<(), BrushModelError> {
    if v.is_finite() && v > 0.0 && v <= hi { Ok(()) } else { Err(BrushModelError::OutOfRange { field }) }
}

/// `Ok` if an integer is within `lo..=hi`.
pub(crate) fn int(field: &'static str, v: u64, lo: u64, hi: u64) -> Result<(), BrushModelError> {
    if (lo..=hi).contains(&v) { Ok(()) } else { Err(BrushModelError::OutOfRange { field }) }
}

/// `Ok` if a list has from `min` to `max` items.
pub(crate) fn count(field: &'static str, len: usize, min: u64, max: u64) -> Result<(), BrushModelError> {
    let found = u64::try_from(len).unwrap_or(u64::MAX);
    if (min..=max).contains(&found) { Ok(()) } else { Err(BrushModelError::Count { field, found, min, max }) }
}

/// The widest limits a map can have: what deserialization checks coordinates against, because a
/// value read on its own does not know its map. A document checks its values again against the
/// map's own limits (`validate`).
pub(crate) fn widest_limits() -> Limits {
    Limits::widest()
}

/// Declares a stored struct whose only deserializer goes through `$check`: serde reads a private
/// copy of it (`$raw`, unknown fields refused) and converts with `TryFrom`, which runs the check
/// (`#[serde(try_from)]`, as `base::Limits` does). Nothing public builds the struct from data
/// without the check. The struct's own attributes must derive `Deserialize`; `$extra` are further
/// derives for the raw copy.
macro_rules! stored_struct {
    (
        $(#[$attr:meta])*
        pub struct $name:ident via $raw:ident = $rawlit:tt $(+ $extra:path)*, checked |$v:ident| $check:expr;
        { $( $(#[$fattr:meta])* pub $field:ident : $fty:ty ),* $(,)? }
    ) => {
        $(#[$attr])*
        #[serde(try_from = $rawlit)]
        pub struct $name { $( $(#[$fattr])* pub $field: $fty ),* }

        #[doc = concat!("`", stringify!($name), "` as written, before its checks.")]
        #[derive(serde::Deserialize $(, $extra)*)]
        #[serde(deny_unknown_fields)]
        struct $raw { $( $(#[$fattr])* $field: $fty ),* }

        impl TryFrom<$raw> for $name {
            type Error = crate::BrushModelError;

            fn try_from(raw: $raw) -> Result<Self, crate::BrushModelError> {
                let $v = $name { $( $field: raw.$field ),* };
                $check?;
                Ok($v)
            }
        }
    };
}

pub(crate) use stored_struct;

/// A list read with at most `max` items: reading stops and refuses at the first item past it, so
/// nothing downstream is sized by an over-budget list.
pub(crate) fn bounded<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D, field: &'static str, max: u64) -> Result<Vec<T>, D::Error> {
    struct Bounded<T> {
        field: &'static str,
        max: u64,
        item: PhantomData<T>,
    }

    impl<'de, T: Deserialize<'de>> Visitor<'de> for Bounded<T> {
        type Value = Vec<T>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "a list of at most {} items", self.max)
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<T>, A::Error> {
            let mut items = Vec::with_capacity(seq.size_hint().unwrap_or(0).min(1024));
            loop {
                if u64::try_from(items.len()).unwrap_or(u64::MAX) >= self.max {
                    // At the cap: an item past it is refused before any of it is read.
                    return match seq.next_element_seed(Refuse { field: self.field, max: self.max })? {
                        None => Ok(items),
                        Some(never) => match never {},
                    };
                }
                match seq.next_element()? {
                    Some(item) => items.push(item),
                    None => return Ok(items),
                }
            }
        }
    }

    /// Refuses an item without reading it.
    struct Refuse {
        field: &'static str,
        max: u64,
    }

    impl<'de> DeserializeSeed<'de> for Refuse {
        type Value = Infallible;

        fn deserialize<D: Deserializer<'de>>(self, _: D) -> Result<Infallible, D::Error> {
            Err(serde::de::Error::custom(BrushModelError::TooMany { field: self.field, max: self.max }))
        }
    }

    d.deserialize_seq(Bounded { field, max, item: PhantomData })
}

/// Gives a public enum a deserializer that runs `$check`: serde reads it through a private copy of
/// its variants (`$shadow`, serde's `remote`), so no public function reads it unchecked. The
/// enum's own attributes must not derive `Deserialize`.
macro_rules! checked_enum {
    ($name:ident via $shadow:ident = $lit:tt, checked |$v:ident| $check:expr; { $($variants:tt)* }) => {
        #[derive(serde::Deserialize)]
        #[serde(remote = $lit, rename_all = "snake_case", deny_unknown_fields)]
        enum $shadow { $($variants)* }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let $v = $shadow::deserialize(d)?;
                $check.map_err(serde::de::Error::custom)?;
                Ok($v)
            }
        }
    };
}

pub(crate) use checked_enum;

/// Defines a `deserialize_with` function that reads a list through [`bounded`].
macro_rules! bounded_list {
    ($name:ident, $field:literal, $max:expr) => {
        pub(crate) fn $name<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(d: D) -> Result<Vec<T>, D::Error> {
            crate::check::bounded(d, $field, $max)
        }
    };
}

pub(crate) use bounded_list;
