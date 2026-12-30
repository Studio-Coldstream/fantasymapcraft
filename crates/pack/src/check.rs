//! Small checks shared by the validators, and deserialization through validation (the pattern of
//! `brush-model` and `doc`).

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::fmt;
use std::marker::PhantomData;

use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

use crate::PackError;

/// `Ok` if `v` is finite and within `lo..=hi`.
pub(crate) fn range(field: &'static str, v: f64, lo: f64, hi: f64) -> Result<(), PackError> {
    if v.is_finite() && (lo..=hi).contains(&v) { Ok(()) } else { Err(PackError::OutOfRange { field }) }
}

/// `Ok` if an integer is within `lo..=hi`.
pub(crate) fn int(field: &'static str, v: u64, lo: u64, hi: u64) -> Result<(), PackError> {
    if (lo..=hi).contains(&v) { Ok(()) } else { Err(PackError::OutOfRange { field }) }
}

/// `len` as a `u64` (a `usize` always fits on the targets we build for).
pub(crate) fn len64(len: usize) -> u64 {
    u64::try_from(len).unwrap_or(u64::MAX)
}

/// `Ok` if a list has from `min` to `max` items.
pub(crate) fn count(field: &'static str, len: usize, min: u64, max: u64) -> Result<(), PackError> {
    let found = len64(len);
    if (min..=max).contains(&found) { Ok(()) } else { Err(PackError::Count { field, found, min, max }) }
}

/// The most characters of an English name (a translation key).
pub const MAX_NAME_CHARS: u64 = 64;

/// `Ok` if an English name has 1 to [`MAX_NAME_CHARS`] characters.
pub(crate) fn name(field: &'static str, s: &str) -> Result<(), PackError> {
    count(field, s.chars().count(), 1, MAX_NAME_CHARS)
}

/// Declares a stored struct whose only deserializer goes through `$check`: serde reads a private
/// copy of it (`$raw`, unknown fields refused) and converts with `TryFrom`, which runs the check.
/// Nothing public builds the struct from data without the check. The struct's own attributes must
/// derive `Deserialize`.
macro_rules! stored_struct {
    (
        $(#[$attr:meta])*
        pub struct $name:ident via $raw:ident = $rawlit:tt, checked |$v:ident| $check:expr;
        { $( $(#[$fattr:meta])* pub $field:ident : $fty:ty ),* $(,)? }
    ) => {
        $(#[$attr])*
        #[serde(try_from = $rawlit)]
        pub struct $name { $( $(#[$fattr])* pub $field: $fty ),* }

        #[doc = concat!("`", stringify!($name), "` as written, before its checks.")]
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct $raw { $( $(#[$fattr])* $field: $fty ),* }

        impl TryFrom<$raw> for $name {
            type Error = crate::PackError;

            fn try_from(raw: $raw) -> Result<Self, crate::PackError> {
                let $v = $name { $( $field: raw.$field ),* };
                $check?;
                Ok($v)
            }
        }
    };
}

pub(crate) use stored_struct;

/// Refuses an item (a list element or a map key) without reading it.
struct Refuse {
    field: &'static str,
    max: u64,
}

impl<'de> DeserializeSeed<'de> for Refuse {
    type Value = Infallible;

    fn deserialize<D: Deserializer<'de>>(self, _: D) -> Result<Infallible, D::Error> {
        Err(serde::de::Error::custom(PackError::TooMany { field: self.field, max: self.max }))
    }
}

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
            let mut items = Vec::new();
            loop {
                if len64(items.len()) >= self.max {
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

    d.deserialize_seq(Bounded { field, max, item: PhantomData })
}

/// A table read with at most `max` entries: reading stops and refuses at the first key past it.
pub(crate) fn bounded_map<'de, D, K, V>(d: D, field: &'static str, max: u64) -> Result<BTreeMap<K, V>, D::Error>
where
    D: Deserializer<'de>,
    K: Deserialize<'de> + Ord,
    V: Deserialize<'de>,
{
    struct Bounded<K, V> {
        field: &'static str,
        max: u64,
        item: PhantomData<(K, V)>,
    }

    impl<'de, K: Deserialize<'de> + Ord, V: Deserialize<'de>> Visitor<'de> for Bounded<K, V> {
        type Value = BTreeMap<K, V>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "a table of at most {} entries", self.max)
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<BTreeMap<K, V>, A::Error> {
            let mut out = BTreeMap::new();
            loop {
                if len64(out.len()) >= self.max {
                    return match map.next_key_seed(Refuse { field: self.field, max: self.max })? {
                        None => Ok(out),
                        Some(never) => match never {},
                    };
                }
                match map.next_entry()? {
                    Some((k, v)) => {
                        if out.insert(k, v).is_some() {
                            return Err(serde::de::Error::custom(PackError::Duplicate { field: self.field }));
                        }
                    }
                    None => return Ok(out),
                }
            }
        }
    }

    d.deserialize_map(Bounded { field, max, item: PhantomData })
}

/// A text read with at most `max` bytes: refused before it is copied when it is longer.
pub(crate) fn bounded_text<'de, D: Deserializer<'de>>(d: D, field: &'static str, max: u64) -> Result<String, D::Error> {
    struct Text {
        field: &'static str,
        max: u64,
    }

    impl Visitor<'_> for Text {
        type Value = String;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "a text of at most {} bytes", self.max)
        }

        fn visit_str<E: serde::de::Error>(self, s: &str) -> Result<String, E> {
            if len64(s.len()) > self.max {
                return Err(E::custom(PackError::TooLong { field: self.field, max: self.max }));
            }
            Ok(s.to_owned())
        }
    }

    d.deserialize_str(Text { field, max })
}

/// Defines a `deserialize_with` function that reads an English name (at most 256 bytes; its
/// character count is the owner's check).
macro_rules! bounded_str {
    ($name:ident, $field:literal, $max:expr) => {
        pub(crate) fn $name<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
            crate::check::bounded_text(d, $field, $max)
        }
    };
}

pub(crate) use bounded_str;
