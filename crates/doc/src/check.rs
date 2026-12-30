//! Small checks shared by the validators, and deserialization through validation (the same
//! pattern as `brush-model`'s).

use std::convert::Infallible;
use std::fmt;
use std::marker::PhantomData;

use serde::de::{DeserializeSeed, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

use crate::DocError;

/// `Ok` if `v` is finite and within `lo..=hi`.
pub(crate) fn range(field: &'static str, v: f64, lo: f64, hi: f64) -> Result<(), DocError> {
    if v.is_finite() && (lo..=hi).contains(&v) { Ok(()) } else { Err(DocError::OutOfRange { field }) }
}

/// `Ok` if an integer is within `lo..=hi`.
pub(crate) fn int(field: &'static str, v: u64, lo: u64, hi: u64) -> Result<(), DocError> {
    if (lo..=hi).contains(&v) { Ok(()) } else { Err(DocError::OutOfRange { field }) }
}

/// `len` as a `u64` (a `usize` always fits on the targets we build for).
pub(crate) fn len64(len: usize) -> u64 {
    u64::try_from(len).unwrap_or(u64::MAX)
}

/// `Ok` if a list has from `min` to `max` items.
pub(crate) fn count(field: &'static str, len: usize, min: u64, max: u64) -> Result<(), DocError> {
    let found = len64(len);
    if (min..=max).contains(&found) { Ok(()) } else { Err(DocError::Count { field, found, min, max }) }
}

/// `Ok` if a text is at most `max` bytes.
pub(crate) fn text(field: &'static str, s: &str, max: u64) -> Result<(), DocError> {
    if len64(s.len()) <= max { Ok(()) } else { Err(DocError::TooLong { field, max }) }
}

/// Declares a stored struct whose only deserializer goes through `$check`: serde reads a private
/// copy of it (`$raw`, unknown fields refused) and converts with `TryFrom`, which runs the check.
/// Nothing public builds the struct from data without the check. The struct's own attributes must
/// derive `Deserialize`, and `JsonSchema`: the written schema of a map (`format::schema`) is made from the public struct.
macro_rules! stored_struct {
    (
        $(#[$attr:meta])*
        pub struct $name:ident via $raw:ident = $rawlit:tt, checked |$v:ident| $check:expr;
        { $( $(#[$fattr:meta])* pub $field:ident : $fty:ty ),* $(,)? }
    ) => {
        $(#[$attr])*
        #[serde(try_from = $rawlit)]
        #[schemars(!try_from)]
        pub struct $name { $( $(#[$fattr])* pub $field: $fty ),* }

        #[doc = concat!("`", stringify!($name), "` as written, before its checks.")]
        #[derive(serde::Deserialize, schemars::JsonSchema)]
        #[serde(deny_unknown_fields)]
        struct $raw { $( $(#[$fattr])* $field: $fty ),* }

        impl TryFrom<$raw> for $name {
            type Error = crate::DocError;

            fn try_from(raw: $raw) -> Result<Self, crate::DocError> {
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
            let mut items = Vec::with_capacity(seq.size_hint().unwrap_or(0).min(256));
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

    /// Refuses an item without reading it.
    struct Refuse {
        field: &'static str,
        max: u64,
    }

    impl<'de> DeserializeSeed<'de> for Refuse {
        type Value = Infallible;

        fn deserialize<D: Deserializer<'de>>(self, _: D) -> Result<Infallible, D::Error> {
            Err(serde::de::Error::custom(DocError::TooMany { field: self.field, max: self.max }))
        }
    }

    d.deserialize_seq(Bounded { field, max, item: PhantomData })
}

/// Defines a `deserialize_with` function that reads a list through [`bounded`].
macro_rules! bounded_list {
    ($name:ident, $field:literal, $max:expr) => {
        pub(crate) fn $name<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(d: D) -> Result<Vec<T>, D::Error> {
            crate::check::bounded(d, $field, $max)
        }
    };
}

pub(crate) use bounded_list;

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
            text(self.field, s, self.max).map_err(E::custom)?;
            Ok(s.to_owned())
        }
    }

    d.deserialize_str(Text { field, max })
}

/// Defines a `deserialize_with` function that reads a text through [`bounded_text`].
macro_rules! bounded_str {
    ($name:ident, $field:literal, $max:expr) => {
        pub(crate) fn $name<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
            crate::check::bounded_text(d, $field, $max)
        }
    };
}

pub(crate) use bounded_str;

/// Serde for one grid point, written `[x, y]` in quanta.
pub(crate) mod point {
    use fantasymapcraft_geom::GridPoint;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(p: &GridPoint, s: S) -> Result<S::Ok, S::Error> {
        [p.x, p.y].serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<GridPoint, D::Error> {
        let [x, y] = <[i64; 2]>::deserialize(d)?;
        Ok(GridPoint::new(x, y))
    }
}

/// Writes a list of grid points, each `[x, y]` in quanta.
pub(crate) fn serialize_points<S: serde::Serializer>(points: &[fantasymapcraft_geom::GridPoint], s: S) -> Result<S::Ok, S::Error> {
    s.collect_seq(points.iter().map(|p| [p.x, p.y]))
}

/// Reads a list of grid points written by [`serialize_points`], at most `max` of them: the point
/// past the cap is refused before it is read ([`bounded`]).
pub(crate) fn bounded_points<'de, D: Deserializer<'de>>(d: D, field: &'static str, max: u64) -> Result<Vec<fantasymapcraft_geom::GridPoint>, D::Error> {
    let raw: Vec<[i64; 2]> = bounded(d, field, max)?;
    Ok(raw.into_iter().map(|[x, y]| fantasymapcraft_geom::GridPoint::new(x, y)).collect())
}

/// Defines a `deserialize_with` function that reads a list of points through [`bounded_points`].
macro_rules! bounded_point_list {
    ($name:ident, $field:literal, $max:expr) => {
        pub(crate) fn $name<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<fantasymapcraft_geom::GridPoint>, D::Error> {
            crate::check::bounded_points(d, $field, $max)
        }
    };
}

pub(crate) use bounded_point_list;

/// Serde for a region read within a vertex budget (`brush-model`'s `region_serde`): the vertex or
/// ring past it is refused before it is read, so no geometry is built from an over-budget shape.
macro_rules! region_within {
    ($name:ident, $max:expr) => {
        mod $name {
            use fantasymapcraft_brush_model::outline::region_serde::deserialize_within;
            pub use fantasymapcraft_brush_model::outline::region_serde::serialize;
            use fantasymapcraft_geom::MultiPolygon;
            use serde::Deserializer;

            pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<MultiPolygon, D::Error> {
                deserialize_within(d, $max)
            }
        }
    };
}

pub(crate) use region_within;
