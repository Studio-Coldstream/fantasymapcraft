//! Painted objects: a stack of entries over an optional settled base, and the stored outline the
//! stack rule gave (CONCEPT §2.5, B.4, B.5). Nothing here applies the stack rule; `brush` does.
//!
//! **Source segments.** A span's [`crate::OwnerInterval::segment`] numbers the edges of its owner's
//! source boundary: the rings of a region in [`MultiPolygon::rings`] order, edge `i` of a ring
//! running from vertex `i` to the next, counted on across rings. For a polygon fill the source is
//! its body; for a base run named in the object's outline it is the base's outline, except for a
//! run settling made ([`BaseRunContent::settled`], P1b-O6), whose source is the body of the entry it was
//! (the run keeps that entry's id, and its spans the entry's segments and intervals), or a run an
//! earlier base held, carried across a settle with that base's outline as its source; for both the
//! segment count settling recorded bounds the run's spans, in the object's outline and in the
//! base's own. All of these are checked here. A ribbon's source is its body, which only the brush
//! engine can build, so a ribbon's segment numbers are not checked here; nor are the spans of a
//! base's own outline owned by a run without `settled`, whose sources (the entries settled before
//! settling recorded them) are gone.
//!
//! **What is not checked.** Validation checks membership (every owner is an entry or run of the
//! object), non-empty parameter intervals, and that a segment number is within its source's edge
//! count where that is known. It does **not** check that a span geometrically came from the
//! segment it names (that needs the stack rule, in `brush`), nor which base run owns which part of
//! the base outline: every base run may name any edge of it.
//!
//! **Shared entries** (P1b-M1a, #210). A stack holds its entries and its base's runs as shared,
//! immutable handles ([`Entry`] over an [`EntryContent`], [`BaseRun`] over a [`BaseRunContent`]):
//! made by a constructor that runs the checks reading them runs, never changed after, each with a
//! [`ContentKey`] made once from what it stores. A new version of a stack copies the handles, never
//! what they hold, so versions share every entry and run they both have; equality compares keys
//! (bit for bit, as the bytes are). The key and its use are described in `src/painted/shared.rs`.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::{Limits, ObjectId, Seed};
use fantasymapcraft_geom::{GridPoint, MultiPolygon};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::check::{bounded_list, count, int, positive, range, stored_struct, widest_limits};
use crate::outline::{check_region, region_serde};
use crate::ribbon::{MAX_ROUGHNESS, check_moved, stayed};
use crate::{BrushModelError, BrushRef, Mode, Outline, Overrides, Owner, OwnerInterval, Ribbon};

mod after;
mod carried;
mod moved;
mod shared;

pub use after::CheckWork;
pub use shared::{BaseRun, ContentKey, Entry};

/// The most entries a stack holds: the ribbons per object before settling (CONCEPT §2.11, D22).
pub const MAX_ENTRIES: u64 = 4096;
/// The most runs a settled base holds.
pub const MAX_BASE_RUNS: u64 = 1 << 16;
/// The most samples in one channel of a base run.
pub const MAX_CHANNEL_SAMPLES: u64 = 4096;
/// The most channels a base run has: one per [`RunOutput`].
pub const MAX_CHANNELS: u64 = 6;
/// The most runs a shore tip table holds ([`Tips`], R5 CO2a). Outline to land gives a run to each
/// beach or rocky stretch of a coast, and WG2 makes a stretch at least two bands long, alternating
/// kinds; 4096 runs is a coast of at least 8192 bands, past the size whose look a4's guard
/// leaves smooth. The edge makes one field per distinct brush of an owner, not per run, so a
/// derivation's cost does not grow with the runs; what the bound limits is a hostile table's
/// size, refused at the run past it, before that is read. At the worst (every run with a 64-byte
/// brush id, the longest a `BrushId` takes, and 10-digit numbers), per table: encoded, the counted
/// stream the keys and the hash read is 16 + 4096 × 84 = 344,080 bytes and its JSON about 528 KiB
/// (131 bytes a run); retained, 4096 × 40 bytes of runs (a `TipRun` with its padding, on a 64-bit
/// target) and 4096 × 64 bytes of ids, 416 KiB before the allocator's overhead. A body may hold 2²⁰ vertices, 16 MiB.
pub const MAX_TIP_RUNS: u64 = 4096;

bounded_list!(max_entries, "entries", MAX_ENTRIES);
bounded_list!(max_runs, "base.runs", MAX_BASE_RUNS);
bounded_list!(max_channels, "channels", MAX_CHANNELS);
bounded_list!(max_channel_samples, "channels.samples", MAX_CHANNEL_SAMPLES);
bounded_list!(max_tip_runs, "tips.runs", MAX_TIP_RUNS);

/// What one entry of a stack holds: a stroke, or a polygon fill (a lasso or polygon tool, an
/// import), which enters the stack with a polygon for a body (CONCEPT §2.5). A stack holds it as
/// an [`Entry`], shared and immutable.
#[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EntryContent {
    Ribbon(Ribbon),
    Polygon(PolygonEntry),
}

stored_struct! {
    /// A stack entry whose body is a polygon rather than a swept nib.
    #[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[schemars(!try_from)]
    pub struct PolygonEntry via RawPolygonEntry = "RawPolygonEntry" + JsonSchema, checked |p| p.validate(&widest_limits());
    {
        pub id: ObjectId,
        pub brush: BrushRef,
        pub seed: Seed,
        pub mode: Mode,
        /// The body, not empty, at most [`crate::outline::MAX_OUTLINE_VERTICES`] vertices. Its
        /// edges are the source segments the outline's spans name (see the [module](self) docs).
        #[serde(with = "region_serde")]
        #[schemars(with = "crate::outline::Region", extend("minItems" = 1))]
        pub body: MultiPolygon,
        /// The shore tips along the body's edges (R5 CO2a): the brush each run of source
        /// segments' edge is drawn with. Absent, the edge is smooth (and the entry is stored,
        /// hashed and keyed as it was before tips).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub tips: Option<Tips>,
    }
}

stored_struct! {
    /// The tips of a polygon fill's edge, by runs of its source segments (R5 CO2a): its edge is
    /// drawn with each run's brush at `draw_scale`, as a ribbon's is at its own, from the run's
    /// first segment to the next run's. Settling keeps the table on the run it makes
    /// ([`SettledRun::tips`]), whose spans keep the entry's segment numbers.
    ///
    /// Checked: `draw_scale` finite and positive; 1 to [`MAX_TIP_RUNS`] runs, the first at segment
    /// 0, their first segments strictly increasing, and no two runs in a row with one brush (so
    /// one look has one table). That every run starts inside its owner's segments is checked by
    /// the owner ([`PolygonEntry::validate`], [`SettledRun::validate`]).
    #[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[schemars(!try_from)]
    pub struct Tips via RawTips = "RawTips" + JsonSchema, checked |t| t.validate();
    {
        /// Map units per screen pixel, which the tips' edge lengths in pixels are read at.
        #[schemars(extend("exclusiveMinimum" = 0))]
        pub draw_scale: f64,
        #[serde(deserialize_with = "max_tip_runs")]
        #[schemars(length(min = 1, max = MAX_TIP_RUNS))]
        pub runs: Vec<TipRun>,
        /// How far the fill was moved since it was made, in quanta, as [`Overrides::moved`] is for a
        /// stroke (R5 CO2b): its tips' edges keep their detail. A fill without tips has a smooth
        /// edge, and nothing to keep.
        #[serde(default, skip_serializing_if = "stayed")]
        #[schemars(inner(range(min = -crate::ribbon::MAX_MOVED, max = crate::ribbon::MAX_MOVED)))]
        pub moved: [i64; 2],
    }
}

/// One run of a tip table: the brush the edge is drawn with from source segment `first_segment`
/// up to the next run's.
#[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TipRun {
    pub first_segment: u32,
    pub brush: BrushRef,
}

impl Tips {
    /// Checks the table on its own (see [`Tips`]).
    pub fn validate(&self) -> Result<(), BrushModelError> {
        positive("tips.draw_scale", self.draw_scale, f64::MAX)?;
        check_moved("tips.moved", self.moved)?;
        count("tips.runs", self.runs.len(), 1, MAX_TIP_RUNS)?;
        if self.runs.first().is_some_and(|r| r.first_segment != 0) {
            return Err(BrushModelError::OutOfRange { field: "tips.runs.first_segment" });
        }
        for w in self.runs.windows(2) {
            let [a, b] = w else { continue };
            if a.first_segment >= b.first_segment {
                return Err(BrushModelError::NotIncreasing { field: "tips.runs.first_segment" });
            }
            if a.brush == b.brush {
                return Err(BrushModelError::NotCanonical);
            }
        }
        Ok(())
    }

    /// Checks the table, and that every run starts at one of `segments` source segments.
    pub fn validate_within(&self, segments: u64) -> Result<(), BrushModelError> {
        self.validate()?;
        match self.runs.last() {
            Some(r) if u64::from(r.first_segment) >= segments => Err(BrushModelError::OutOfRange { field: "tips.runs.first_segment" }),
            _ => Ok(()),
        }
    }

    /// The run source segment `segment` is in: the last whose first segment is at most it.
    pub fn run_at(&self, segment: u32) -> Option<&TipRun> {
        self.runs.partition_point(|r| r.first_segment <= segment).checked_sub(1).and_then(|k| self.runs.get(k))
    }

    /// Gives `out` the table as one counted stream, the one every encoding of it uses (the
    /// semantic hash, the content keys and so `format`'s fingerprints): the draw scale's bits
    /// (`f64::to_bits`, u64 LE), the run count (u64 LE), then each run's first segment (u64 LE)
    /// and brush (its id's length in bytes as u64 LE, the id's UTF-8 bytes, its version as u32
    /// LE). A table moved since it was made starts with eight bytes `0xff` (no draw scale's: they are
    /// not a number) and its offset (two i64 LE). Nothing in it can be read as the end of another field, so the stream is one to one.
    pub fn counted_stream(&self, mut out: impl FnMut(&[u8])) {
        if !stayed(&self.moved) {
            out(&u64::MAX.to_le_bytes());
            self.moved.iter().for_each(|v| out(&v.to_le_bytes()));
        }
        out(&self.draw_scale.to_bits().to_le_bytes());
        out(&(self.runs.len() as u64).to_le_bytes());
        for r in &self.runs {
            out(&u64::from(r.first_segment).to_le_bytes());
            let id = r.brush.id.as_str();
            out(&(id.len() as u64).to_le_bytes());
            out(id.as_bytes());
            out(&r.brush.version.to_le_bytes());
        }
    }

    /// The table's own buffers by capacity: its runs and their brush ids' bytes.
    pub fn heap_bytes(&self) -> u64 {
        let ids = self.runs.iter().fold(0u64, |t, r| t.saturating_add(r.brush.id.as_str().len() as u64));
        (self.runs.capacity() as u64).saturating_mul(std::mem::size_of::<TipRun>() as u64).saturating_add(ids)
    }
}

// The drafts of the map format had a name for each, and no brush gave any but [`RunOutput::Roughness`]: the others are here for the
// journals of those drafts alone, whose edits know a run by all that is in it ([`BaseRunContent::hash_content`]). They are read only by the
// name `format` gives them while it reads a draft ([`RunOutput::FORMER`]), no map keeps them ([`Painted::without_former`]), and no schema has them.
/// What a [`Channel`] varies. A brush may vary more ([`crate::recipe::Output`]), which no settled run has kept yet: one that is to be kept is
/// a new name here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(transform = without_skipped)]
pub enum RunOutput {
    #[schemars(skip)]
    Size,
    #[schemars(skip)]
    Load,
    #[schemars(skip)]
    NibAngle,
    /// How strong the rough edge is.
    Roughness,
    #[schemars(skip)]
    Softness,
    #[schemars(skip)]
    Scatter,
}

/// Takes out of a choice's schema the empty one that stands for what is left out of it.
fn without_skipped(schema: &mut schemars::Schema) {
    if let Some(forms) = schema.get_mut("oneOf").and_then(|forms| forms.as_array_mut()) {
        forms.retain(|form| form["enum"].as_array().is_none_or(|names| !names.is_empty()));
    }
}

impl RunOutput {
    /// What stands before the name of one that is gone, for a reader to take it.
    pub const FORMER: &str = "draft:";

    /// The one that the drafts called `name` and that is gone.
    pub fn former(name: &str) -> Option<RunOutput> {
        Some(match name {
            "size" => RunOutput::Size,
            "load" => RunOutput::Load,
            "nib_angle" => RunOutput::NibAngle,
            "softness" => RunOutput::Softness,
            "scatter" => RunOutput::Scatter,
            _ => return None,
        })
    }
}

impl<'de> Deserialize<'de> for RunOutput {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Name;
        impl serde::de::Visitor<'_> for Name {
            type Value = RunOutput;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("what a channel varies")
            }
            fn visit_str<E: serde::de::Error>(self, name: &str) -> Result<RunOutput, E> {
                let former = name.strip_prefix(RunOutput::FORMER).and_then(RunOutput::former);
                former.or((name == "roughness").then_some(RunOutput::Roughness)).ok_or_else(|| E::unknown_variant(name, &["roughness"]))
            }
        }
        d.deserialize_str(Name)
    }
}

stored_struct! {
    /// One channel sampled along a base run: an edge-program input that the settled ribbon's
    /// dynamics produced, as a polyline over the run parameter (CONCEPT B.5).
    #[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[schemars(!try_from)]
    pub struct Channel via RawChannel = "RawChannel" + JsonSchema, checked |c| c.validate();
    {
        pub output: RunOutput,
        /// 1 to [`MAX_CHANNEL_SAMPLES`] samples `[s, value]`: `s` the run parameter, strictly
        /// increasing from 0 to 1; `value`, a roughness, 0 to [`MAX_ROUGHNESS`].
        #[serde(deserialize_with = "max_channel_samples")]
        #[schemars(length(min = 1, max = MAX_CHANNEL_SAMPLES), inner(inner(range(min = 0.0, max = MAX_ROUGHNESS))))]
        pub samples: Vec<[f64; 2]>,
    }
}

impl Channel {
    pub fn validate(&self) -> Result<(), BrushModelError> {
        count("channels.samples", self.samples.len(), 1, MAX_CHANNEL_SAMPLES)?;
        let top = match self.output {
            RunOutput::Roughness => MAX_ROUGHNESS,
            _ => 1.0,
        };
        for &[s, v] in &self.samples {
            range("channels.samples.s", s, 0.0, 1.0)?;
            range("channels.samples.value", v, 0.0, top)?;
        }
        if self.samples.windows(2).all(|w| matches!(w, [[a, _], [b, _]] if a < b)) {
            Ok(())
        } else {
            Err(BrushModelError::NotIncreasing { field: "channels.samples.s" })
        }
    }
}

stored_struct! {
    /// What a run of a settled base holds: the brush, seed and edits of the entry that owned it,
    /// and its sampled channels, so the look survives settling (CONCEPT §2.5, B.5). A base holds
    /// it as a [`BaseRun`], shared and immutable.
    #[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[schemars(!try_from)]
    pub struct BaseRunContent via RawBaseRun = "RawBaseRun" + JsonSchema, checked |r| r.validate();
    {
        pub id: ObjectId,
        pub brush: BrushRef,
        pub seed: Seed,
        #[serde(default)]
        pub overrides: Overrides,
        /// At most one channel per output, in output order.
        #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_channels")]
        #[schemars(length(max = 1))]
        pub channels: Vec<Channel>,
        /// Set when settling made the run from the entry of the same id (P1b-O6, CONCEPT B.5);
        /// absent on a run made otherwise.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub settled: Option<SettledRun>,
    }
}

stored_struct! {
    /// What a run settling made keeps of the entry it was, beyond its brush, seed and overrides:
    /// what its edge needs and what its spans may name (P1b-O6, CONCEPT B.5).
    #[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[schemars(!try_from)]
    pub struct SettledRun via RawSettledRun = "RawSettledRun" + JsonSchema, checked |r| r.validate();
    {
        /// The ribbon's draw scale (map units per screen pixel at its first sample), which its
        /// brush's edge lengths in pixels are read at; absent for a polygon fill (a smooth edge).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(extend("exclusiveMinimum" = 0))]
        pub draw_scale: Option<f64>,
        /// The source segments a span the run owns may name, in the object's outline and in the
        /// base's own: those of the settled entry's body (its edges over all its rings, as the
        /// entry's spans named them), or, for a run an earlier base held (made otherwise than by
        /// settling), those of that base's outline, which its spans still name.
        #[schemars(range(min = 1, max = crate::outline::MAX_OUTLINE_VERTICES))]
        pub segments: u64,
        /// The settled polygon fill's shore tips ([`PolygonEntry::tips`], R5 CO2a), by the same
        /// segment numbers; absent for a fill without tips and for a ribbon (which has a draw
        /// scale instead: a run has one or the other).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub tips: Option<Tips>,
    }
}

impl SettledRun {
    pub fn validate(&self) -> Result<(), BrushModelError> {
        if let Some(s) = self.draw_scale {
            positive("settled.draw_scale", s, f64::MAX)?;
        }
        int("settled.segments", self.segments, 1, crate::outline::MAX_OUTLINE_VERTICES)?;
        match &self.tips {
            Some(_) if self.draw_scale.is_some() => Err(BrushModelError::OutOfRange { field: "settled.tips" }),
            Some(t) => t.validate_within(self.segments),
            None => Ok(()),
        }
    }
}

stored_struct! {
    /// A settled base: its region, owned only by its runs, and the runs.
    #[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[schemars(!try_from)]
    pub struct Base via RawBase = "RawBase" + JsonSchema, checked |b| b.validate(&widest_limits());
    {
        pub outline: Outline,
        #[serde(deserialize_with = "max_runs")]
        #[schemars(length(max = MAX_BASE_RUNS))]
        pub runs: Vec<BaseRun>,
    }
}

stored_struct! {
    /// A painted object's brush state: an optional base, the stack of entries (oldest first), and
    /// the stored outline, which is the stack rule's result, never recomputed on load
    /// (CONCEPT §2.5).
    #[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[schemars(!try_from)]
    pub struct Painted via RawPainted = "RawPainted" + JsonSchema, checked |p| p.validate(&widest_limits());
    {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub base: Option<Base>,
        #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_entries")]
        #[schemars(length(max = MAX_ENTRIES))]
        pub entries: Vec<Entry>,
        pub outline: Outline,
    }
}

impl EntryContent {
    pub fn id(&self) -> ObjectId {
        match self {
            EntryContent::Ribbon(r) => r.id,
            EntryContent::Polygon(p) => p.id,
        }
    }

    pub fn mode(&self) -> Mode {
        match self {
            EntryContent::Ribbon(r) => r.mode,
            EntryContent::Polygon(p) => p.mode,
        }
    }

    pub fn validate(&self, limits: &Limits) -> Result<(), BrushModelError> {
        match self {
            EntryContent::Ribbon(r) => r.validate(limits),
            EntryContent::Polygon(p) => p.validate(limits),
        }
    }

    /// The number of source segments a span owned by this entry may name, where it is known
    /// without evaluating the brush (see the [module](self) docs).
    fn source_segments(&self) -> Option<u64> {
        match self {
            EntryContent::Ribbon(_) => None,
            EntryContent::Polygon(p) => Some(edges(&p.body)),
        }
    }
}

/// The edges of a region, over all its rings.
fn edges(region: &MultiPolygon) -> u64 {
    region.rings().map(|r| u64::try_from(r.points().len()).unwrap_or(u64::MAX)).sum()
}

impl PolygonEntry {
    /// Checks that the body is not empty, has at most the outline vertex cap and lies within
    /// `limits`, and its tips ([`Tips`]) each start at one of the body's edges: the same checks
    /// reading it applies.
    pub fn validate(&self, limits: &Limits) -> Result<(), BrushModelError> {
        if self.body.is_empty() {
            return Err(BrushModelError::Count { field: "body", found: 0, min: 1, max: crate::outline::MAX_OUTLINE_VERTICES });
        }
        check_region(&self.body, limits)?;
        self.tips.as_ref().map_or(Ok(()), |t| t.validate_within(edges(&self.body)))
    }
}

impl BaseRunContent {
    pub fn validate(&self) -> Result<(), BrushModelError> {
        self.overrides.validate()?;
        if let Some(s) = &self.settled {
            s.validate()?;
        }
        count("channels", self.channels.len(), 0, MAX_CHANNELS)?;
        if !self.channels.windows(2).all(|w| matches!(w, [a, b] if a.output < b.output)) {
            return Err(BrushModelError::NotIncreasing { field: "channels.output" });
        }
        self.channels.iter().try_for_each(Channel::validate)
    }
}

impl BaseRunContent {
    /// Whether it has a channel that only the drafts had ([`RunOutput`]).
    pub fn has_former(&self) -> bool {
        self.channels.iter().any(|c| c.output != RunOutput::Roughness)
    }
}

impl Painted {
    /// Whether a run of its base has a channel that only the drafts had.
    pub fn has_former(&self) -> bool {
        self.base.iter().flat_map(|b| &b.runs).any(|r| r.has_former())
    }

    /// This without the channels that only the drafts had: nothing is drawn by them, but its runs are others to whoever knew them whole.
    pub fn without_former(&self) -> Result<Painted, BrushModelError> {
        let mut painted = self.clone();
        for run in painted.base.iter_mut().flat_map(|b| &mut b.runs).filter(|r| r.has_former()) {
            let mut content = run.to_content();
            content.channels.retain(|c| c.output == RunOutput::Roughness);
            *run = BaseRun::new(content)?;
        }
        Ok(painted)
    }
}

/// Who may own spans, each with the number of source segments it has where that is known.
type Sources = BTreeMap<ObjectId, Option<u64>>;

/// `Ok` if every interval is owned by an entry in `entries` or a base run in `runs`, and names a
/// source segment its owner has (where that is known).
fn check_owners<'a>(intervals: impl Iterator<Item = &'a OwnerInterval>, entries: &Sources, runs: &Sources) -> Result<(), BrushModelError> {
    for i in intervals {
        let (id, sources) = match i.owner {
            Owner::Entry(id) => (id, entries),
            Owner::BaseRun(id) => (id, runs),
        };
        match sources.get(&id) {
            None => return Err(BrushModelError::UnknownOwner { id }),
            Some(Some(n)) if u64::from(i.segment) >= *n => return Err(BrushModelError::UnknownSource { id, segment: i.segment }),
            Some(_) => {}
        }
    }
    Ok(())
}

fn intervals(outline: &Outline) -> impl Iterator<Item = &OwnerInterval> {
    outline.rings().flat_map(crate::outline::OutlineRing::spans).map(|s| &s.interval)
}

impl Base {
    /// Checks the runs, that no two share an id, and that the outline is owned by them alone.
    pub fn validate(&self, limits: &Limits) -> Result<(), BrushModelError> {
        count("base.runs", self.runs.len(), 0, MAX_BASE_RUNS)?;
        // A run settling made names segments of the source its `settled` counts, also in the
        // base's own outline; any other run's sources (the entries settled before) are gone.
        let mut runs = Sources::new();
        for r in &self.runs {
            r.validate()?;
            if runs.insert(r.id, r.settled.as_ref().map(|s| s.segments)).is_some() {
                return Err(BrushModelError::DuplicateId { id: r.id });
            }
        }
        self.outline.validate(limits)?;
        check_owners(intervals(&self.outline), &Sources::new(), &runs)
    }
}

impl Painted {
    /// Checks every entry and run, that no two share an id, both outlines, and that every outline
    /// span is owned by an entry or run of this object (base spans by base runs only) and names a
    /// source segment its owner has, where that is known (see the [module](self) docs).
    pub fn validate(&self, limits: &Limits) -> Result<(), BrushModelError> {
        count("entries", self.entries.len(), 0, MAX_ENTRIES)?;
        let mut ids = BTreeSet::new();
        let mut unique = |id: ObjectId| if ids.insert(id) { Ok(()) } else { Err(BrushModelError::DuplicateId { id }) };
        let mut entries = Sources::new();
        for e in &self.entries {
            e.validate(limits)?;
            unique(e.id())?;
            entries.insert(e.id(), e.source_segments());
        }
        let mut runs = Sources::new();
        if let Some(base) = &self.base {
            base.validate(limits)?;
            let base_edges = u64::try_from(base.outline.vertex_count()).unwrap_or(u64::MAX);
            for r in &base.runs {
                unique(r.id)?;
                runs.insert(r.id, Some(r.settled.as_ref().map_or(base_edges, |s| s.segments)));
            }
        }
        self.outline.validate(limits)?;
        check_owners(intervals(&self.outline), &entries, &runs)
    }
}
