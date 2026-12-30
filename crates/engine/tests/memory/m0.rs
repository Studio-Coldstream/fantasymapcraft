//! P1b M0's memory harness, run again by M1b on the final storage (plan P1b §3.6 and §5, "Memory:
//! snapshot undo against the ledger"): the five sessions ((d) settling through `painted.settle`),
//! the ledger's walk again with every byte put in a category, §5's model of what each step should
//! retain, and H14's vertices per unit of coast length ([`coast_length`]). Shared by
//! `examples/undo_memory.rs`, which prints the table, and this binary's E12 tests.
//!
//! **The walk again.** [`walk`] repeats `engine::memory`'s retained-ownership walk over the
//! committed map and the history (same order, same meter, same visited set) through
//! `doc::Map::visit_nodes`, and puts each fresh node's bytes in a [`Cat`]: the map's own nodes, the
//! object store's root and chunks, the object node, its entry list, each entry (an allocation of its
//! own since P1b-M1a, known by its address) with its buffers, the
//! outline's index, groups and chunks (a chunk's vertices with the region, its span buffer with the
//! spans), the base's the same way and its runs, any other payload's buffers (a line's,
//! a label's, a realm's, a decoration's, a placed symbol's, a fill area's: they live in the object
//! node, which is known by its address). An object node's bytes are split by the formula
//! `doc::memory` states; what the split cannot place is [`Cat::Unknown`]. Every node
//! is known by its identity: a map node or a store node by the addresses
//! `doc::Map::map_node_addrs` and `doc::Map::store_node_addrs` give for the version walked, an
//! object or an outline node (index, tree node, ring, chunk) by the store's objects; any other node is [`Cat::Unknown`], whatever its
//! size ([`Classifier`]). Its totals are compared with the ledger's
//! ([`Walked::agrees`]), so the categories describe the bytes the ledger charges. The scheduler's
//! shared allocations (the `derived` account's walked part) are not repeated: the session's own
//! figure is reported.
//!
//! **The model** ([`model`], §5) counts what a step should retain, by [`Group`], from the two map
//! versions alone, never from what the walk measured: the outline's chunks of [`CHUNK`] vertices
//! whose vertices, in order, `after` no longer holds (a vertex gone, an edge inside the chunk gone
//! because something was inserted or moved, or the edge to the next chunk's first vertex gone
//! while both its ends stay), with an index of chunk pointers; the span buffers of those chunks and
//! of chunks whose owners changed; the entries the edit replaced or removed; container copies (the
//! object node, its entry list as shared pointers, the store's root and one chunk per changed
//! object at the occupancy an even spread gives ([`store_model`]), the layer list when an object
//! came or went, the generation records when they changed); the payload of any other kind an edit
//! replaced or a deletion removed, whole; the base's run list, and the runs the version after no
//! longer holds (shared otherwise, P1b-M1a); and the step's own fields,
//! which the walk does not see.
//!
//! **Workload** (§5 protocol): `workload.rs`'s comb coasts and land strokes. Session (f) adds,
//! edits and deletes a curved label, a realm, a river and a compass beside the coast ([`ANNOTATE`]).

#[path = "workload.rs"]
mod workload;

use std::collections::{BTreeMap, BTreeSet};
use std::mem::size_of;
use std::sync::Arc;

use fantasymapcraft_base::{Clock, CommandId, Limits, Message, ObjectId, Parallel, Seed};
use fantasymapcraft_brush_model::outline::{NodeVisit, OutlineChunk, OutlineNode};
use fantasymapcraft_brush_model::{BaseRun, BaseRunContent, Channel, Entry, EntryContent, Knot, Mode, Outline, OwnerSpan, Painted, Part};
use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_doc::memory::{ARC_HEADER, Node, Visit};
use fantasymapcraft_doc::store::CHUNKS as STORE_CHUNKS;
use fantasymapcraft_doc::{
    Align, CoreKind, CoreLayer, Decoration, GenerationRecord, Label, LabelAnchor, LabelOverrides, LayerNode, Line, LineEnd, LineShape, LineSide, Map, MixItem,
    NodeKind, Object, ObjectContent, PackRef, PaintedKind, Payload, Realm, RecipeParam, RefId, RiverPreset, SymbolChoice, Xform,
};
use fantasymapcraft_engine::memory::MemoryLimits;
use fantasymapcraft_engine::{
    Admission, Area, Authority, Call, Caller, DropReason, Dropped, Effects, Key, Keys, ModeSet, Outcome, ParamLimits, ParamType, Params, ReadWriteSet,
    Registry, Session, Settled, Status, Step, ToolError, ToolSpec, Tx, WorkBudget, parse_params,
};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, MultiPolygon};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub use workload::*;

/// The model's outline chunk, in vertices (O3 chooses the real one; M0's numbers size it).
pub const CHUNK: usize = 256;
/// The harness's annotation edits (see [`ANNOTATE`]).
pub const ANNOTATE_TOOL: &str = "land.m0_annotate";

/// Within 150 map units of (`x`, `y`) (map units), a land stroke's path as `land_path`'s.
fn near_path(rng: &mut Rng, x: f64, y: f64) -> Vec<(f64, f64)> {
    let length = rng.int(200, 601) as f64;
    let (x0, y0) = (x + rng.int(-150, 151) as f64, y + rng.int(-40, 41) as f64);
    zigzag(rng, length, x0, y0)
}

/// The registry: every command and the harness's annotations.
pub fn registry() -> Registry {
    let mut r = Registry::with_all_tools().unwrap();
    r.register(Area::Land, &[ANNOTATE]).unwrap();
    r
}

fn invoke(r: &Registry, s: &mut Session, tool: &str, params: Value) -> Result<Outcome, String> {
    r.invoke(s, tool, params, &Authority::without_files(Caller::Cli), &CancelToken::new(), &NoProgress)
        .map_err(|e| fantasymapcraft_base::Explain::message(&e).english())
}

/// Whether `m` announces a step dropped from History (`engine::Dropped`'s announcement, for any
/// reason).
fn is_drop(m: &Message) -> bool {
    [DropReason::Steps, DropReason::HistoryCap, DropReason::Budget]
        .into_iter()
        .filter_map(|reason| Some(Dropped { name: "", command: CommandId::new(1)?, bytes: 0, reason }.message()))
        .any(|d| d.key() == m.key())
}

/// The steps an outcome announces it dropped from History.
fn announced(o: &Outcome) -> usize {
    o.notices.iter().filter(|m| is_drop(m)).count()
}

/// Samples every 4 map units, 8 ms apart, along `path` (map units).
pub fn samples(path: &[(f64, f64)]) -> Vec<Value> {
    let mut out = vec![json!({ "t_ms": 0.0, "x": path[0].0, "y": path[0].1 })];
    let mut t = 0.0;
    for w in path.windows(2) {
        let ((x0, y0), (x1, y1)) = (w[0], w[1]);
        let n = ((x1 - x0).abs().max((y1 - y0).abs()) / 4.0).ceil().max(1.0) as usize;
        for k in 1..=n {
            let f = k as f64 / n as f64;
            t += 8.0;
            out.push(json!({ "t_ms": t, "x": x0 + (x1 - x0) * f, "y": y0 + (y1 - y0) * f }));
        }
    }
    out
}

/// Paints a land stroke on `coast` along `path`; returns the steps its commit announced it dropped
/// from History.
pub fn land_stroke(r: &Registry, s: &mut Session, coast: ObjectId, mode: Mode, path: &[(f64, f64)]) -> Result<usize, String> {
    let mode = if mode == Mode::Add { "add" } else { "remove" };
    let params = json!({
        "target": coast.raw(), "brush": { "id": "land-rough", "version": 1 }, "mode": mode,
        "input": { "device": "mouse", "samples": samples(path) }, "default_scale": LAND_SCALE,
    });
    invoke(r, s, "brush.stroke", params).map(|o| announced(&o))
}

/// Paints a `dry` mark stroke into mark group `group`, or a new one; returns the group and the
/// steps its commit announced it dropped from History.
pub fn mark_stroke(r: &Registry, s: &mut Session, group: Option<ObjectId>, mode: Mode, rng: &mut Rng, teeth: i64) -> Result<(ObjectId, usize), String> {
    let (x0, y0) = (rng.int(100, 3800) as f64, (rng.int(0, teeth) * PITCH + rng.int(0, PITCH / 2)) as f64);
    let length = rng.int(100, 301) as f64;
    let path = [(x0, y0), (x0 + length / 2.0, y0 + rng.int(-20, 21) as f64), (x0 + length, y0 + rng.int(-20, 21) as f64)];
    let mode = if mode == Mode::Add { "add" } else { "remove" };
    let mut params =
        json!({ "brush": { "id": "dry", "version": 1 }, "mode": mode, "input": { "device": "mouse", "samples": samples(&path) }, "default_scale": 1.0 });
    match group {
        Some(id) => params["target"] = json!(id.raw()),
        None => params["new"] = json!({ "kind": "mark_group", "core": "world.land" }),
    }
    let out = invoke(r, s, "brush.stroke", params)?;
    let group = match group {
        Some(id) => id,
        None => out.value["ids"]["object"].as_u64().and_then(ObjectId::from_raw).ok_or_else(|| "no mark group made".to_owned())?,
    };
    Ok((group, announced(&out)))
}

/// Undoes the newest step.
pub fn undo(r: &Registry, s: &mut Session) -> Result<(), String> {
    invoke(r, s, "history.undo", json!({})).map(|_| ())
}

/// The id of the newest entry of `object`.
pub fn newest_entry(s: &Session, object: ObjectId) -> Option<ObjectId> {
    stack(s.map()?.object(object)?.payload())?.1.entries.last().map(Entry::id)
}

// The harness's deep edit ----------------------------------------------------------------------

/// A deep edit of one land entry under later ones through the commands (P1b-T3: `stroke.restyle`
/// its seed `by` on, `stroke.reshape` its knots `by` quanta to the right, `stroke.delete`), one
/// transaction and one undo step, replayed by the engine from the session's prefix checkpoints;
/// what the replay did in its result. (M0's harness command stood in for them until T3.)
pub fn deep_edit(r: &Registry, s: &mut Session, object: ObjectId, entry: ObjectId, edit: &str, by: i64) -> Result<Outcome, String> {
    let (name, params) = deep_call(s, object, entry, edit, by)?;
    invoke(r, s, name, params)
}

/// The command and parameters of [`deep_edit`].
fn deep_call(s: &Session, object: ObjectId, entry: ObjectId, edit: &str, by: i64) -> Result<(&'static str, Value), String> {
    let stack = s.map().and_then(|m| m.object(object)).and_then(|o| stack(o.payload()).map(|(_, p)| p.clone())).ok_or("no land object")?;
    let e = stack.entries.iter().find(|e| e.id() == entry).ok_or("no such entry")?;
    let (o, k) = (object.raw(), entry.raw());
    let (name, params) = match (edit, &**e) {
        ("restyle", EntryContent::Ribbon(rb)) => ("stroke.restyle", json!({ "object": o, "stroke": k, "seed": rb.seed.0.wrapping_add(by.unsigned_abs()) })),
        ("reshape", _) => ("stroke.reshape", json!({ "object": o, "stroke": k, "offset": [by as f64 / MU as f64, 0.0] })),
        ("delete", _) => ("stroke.delete", json!({ "object": o, "stroke": k })),
        _ => return Err(format!("no deep edit {edit} of that entry")),
    };
    Ok((name, params))
}

/// A deep edit made as a host makes it (plan §4 row 13, D66), each part timed apart: admitted on
/// the calling thread (`Registry::admit`, which stages it and makes its reservation), then `Sealed`
/// while the scheduler runs its replay (`Session::work`, on this thread) and until it commits
/// (`Session::settle`), with the replay's steps as its progress bar reads them
/// (`Session::edit_progress`).
pub struct TimedEdit {
    pub outcome: Outcome,
    pub admit_us: u64,
    /// From the admission's return to the commit: the time the edit is `Sealed`; of it, the
    /// scheduler's calls until the replay completed, whole calls with their own bookkeeping
    /// (picking, reservations, publishing, eviction), not the job alone (`None` if they left it
    /// waiting, so the commit ran it inline).
    pub sealed_us: u64,
    pub replay_us: Option<u64>,
    /// The replay's steps done and to do, as its progress last read; `(0, 0)` for none.
    pub progress: (u64, u64),
}

/// [`deep_edit`], timed as [`TimedEdit`] says.
pub fn deep_edit_timed(r: &Registry, s: &mut Session, clock: &dyn Clock, object: ObjectId, entry: ObjectId, edit: &str, by: i64) -> Result<TimedEdit, String> {
    let us = |d: std::time::Duration| u64::try_from(d.as_micros()).unwrap_or(u64::MAX);
    let (name, params) = deep_call(s, object, entry, edit, by)?;
    let authority = Authority::without_files(Caller::Cli);
    let cancel = CancelToken::new();
    let call = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
    let t0 = clock.now();
    let admission = r.admit(s, name, params, &call).map_err(|e| format!("{name}: {e:?}"))?;
    let admit_us = us(clock.now().saturating_sub(t0));
    let tx = match admission {
        Admission::Pending { admitted, .. } => admitted.tx,
        Admission::Done(outcome) => return Ok(TimedEdit { outcome: *outcome, admit_us, sealed_us: 0, replay_us: None, progress: (0, 0) }),
    };
    let progress = s.edit_progress(tx);
    let t1 = clock.now();
    for _ in 0..64 {
        if s.edit_progress(tx).is_none() {
            break;
        }
        s.work(&InOrder, WorkBudget::default()).map_err(|e| fantasymapcraft_base::Explain::message(&e).english())?;
    }
    let replay_us = s.edit_progress(tx).is_none().then(|| us(clock.now().saturating_sub(t1)));
    let settled = s.settle();
    let sealed_us = us(clock.now().saturating_sub(t1));
    let outcome = settled
        .into_iter()
        .find_map(|x| match x {
            Settled::Committed(c) if c.tx == tx => Some(c.outcome),
            _ => None,
        })
        .ok_or_else(|| format!("{name} did not commit"))?;
    Ok(TimedEdit { outcome, admit_us, sealed_us, replay_us, progress: progress.map_or((0, 0), |p| p.get()) })
}

// The harness's annotations ---------------------------------------------------------------------

/// What [`ANNOTATE`] does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AnnotateOp {
    /// A label along a curve of 64 points.
    Label,
    /// A realm of a 64-vertex shape.
    Realm,
    /// A river of 64 steps.
    River,
    /// A compass rose.
    Compass,
    /// The label `object` reworded, along a longer curve.
    Reword,
    /// The realm `object` drawn again, larger and with more vertices.
    Redraw,
    /// The object `object` deleted.
    Delete,
}

/// [`ANNOTATE`]'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnnotateParams {
    pub op: AnnotateOp,
    #[serde(default)]
    pub object: Option<u64>,
}

impl ParamType for AnnotateParams {}

/// Adds, edits and deletes the payloads that are not painted stacks, one undo step each. The
/// line, label, realm and finish commands come later (LI2, TE2, R5), so the harness stands in:
/// it writes the objects they will write.
pub const ANNOTATE: ToolSpec = ToolSpec {
    id: ANNOTATE_TOOL,
    title: "Add, edit or delete an annotation (memory harness)",
    summary: "Adds a label, realm, river or compass, rewords a label, redraws a realm or deletes an object (P1b M0 harness only).",
    beginner: "Change a label or a realm.",
    area: Area::Land,
    modes: ModeSet::WORLD,
    effects: Effects::EDITS,
    params: Params::of::<AnnotateParams>(),
    limits: ParamLimits { max_bytes: 1024, max_depth: 2 },
    status: Status::Ready,
    deps: annotate_deps,
    run: annotate,
};

fn annotate_deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(Keys::whole_map(), 1)
}

/// `n` points (quanta) on a wave from `(x0, y0)` map units, `step` map units apart.
fn wave(n: i64, x0: i64, y0: i64, step: i64) -> Vec<GridPoint> {
    (0..n).map(|k| GridPoint::new((x0 + k * step) * MU, (y0 + [0, 12, 0, -12][(k % 4) as usize]) * MU)).collect()
}

/// A shape of `n` vertices around `(x, y)` map units, `2 r` across: a saw edge of `n - 2` teeth
/// points along its top, closed by two corners below.
fn saw(n: i64, x: i64, y: i64, r: i64, limits: &Limits) -> Result<MultiPolygon, ToolError> {
    let teeth = n - 2;
    let mut loop_: Vec<GridPoint> = (0..teeth).map(|k| GridPoint::new((x - r + 2 * r * k / (teeth - 1)) * MU, (y - r + 20 * (k % 2)) * MU)).collect();
    loop_.extend([GridPoint::new((x + r) * MU, (y + r) * MU), GridPoint::new((x - r) * MU, (y + r) * MU)]);
    MultiPolygon::from_loops(&[loop_], limits, &BooleanBudget::default()).map_err(|_| fantasymapcraft_engine::invalid!("op", "made no shape"))
}

fn ref_id(s: &str) -> Result<RefId, ToolError> {
    RefId::new(s).map_err(|_| fantasymapcraft_engine::invalid!("op", "made a bad id"))
}

fn label(text: &str, curve: Vec<GridPoint>) -> Result<Payload, ToolError> {
    let anchor = LabelAnchor::Curve(curve);
    Ok(Payload::Label(Label {
        text: text.into(),
        style: ref_id("names.region")?,
        anchor,
        align: Align::Centre,
        overrides: LabelOverrides::default(),
        leader: None,
    }))
}

fn annotate(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<AnnotateParams>(params)?;
    let limits = tx.map()?.meta().limits;
    let new = |core: CoreKind, name: &str, payload: Payload| (core, ObjectContent::new(name, payload));
    let made = match p.op {
        AnnotateOp::Label => Some(new(CoreKind::WorldNames, "Name", label("The Long Water", wave(64, 400, 900, 8))?)),
        AnnotateOp::Realm => {
            let realm = Realm { colour: ref_id("realm.red")?, parent: None, intent: saw(64, 2000, 1500, 300, &limits)? };
            Some(new(CoreKind::WorldRealms, "Kingdom", Payload::Realm(realm)))
        }
        AnnotateOp::River => {
            let preset =
                RiverPreset { amplitude_mu: 2.0, wavelength_mu: 30.0, mouth_width_mu: 1.5, taper: 0.5, jaggedness: 0.3, irregularity: 0.0, bank_mu: None };
            let line = Line {
                shape: LineShape::River { preset, mouth: LineSide::First, recipe_version: 1 },
                steps: wave(64, 300, 1100, 16),
                seed: Seed(31),
                ends: [LineEnd::Coast, LineEnd::Free],
                junctions: Vec::new(),
                houses: None,
                bridges: None,
            };
            Some(new(CoreKind::WorldWater, "River", Payload::Line(line)))
        }
        AnnotateOp::Compass => {
            let rose = Payload::Instance {
                choice: SymbolChoice::Slot { slot: ref_id("compass.rose")?, variant_seed: Seed(2) },
                xform: Xform::at(GridPoint::new(-400 * MU, -400 * MU)),
                area: None,
                placement: Default::default(),
            };
            Some(new(CoreKind::WorldFinish, "Compass", rose))
        }
        AnnotateOp::Reword | AnnotateOp::Redraw | AnnotateOp::Delete => None,
    };
    if let Some((core, content)) = made {
        let id = tx.allocate()?;
        tx.apply(fantasymapcraft_format::Patch::ObjectInsert { core, layer: None, id, content })?;
        tx.report_id("object", id)?;
        return Ok(Outcome::value(json!({})));
    }
    let id = p.object.and_then(ObjectId::from_raw).ok_or(fantasymapcraft_engine::invalid!("object", "must be an object id"))?;
    let object = tx.map()?.object(id).ok_or(fantasymapcraft_engine::invalid!("object", "names no object"))?;
    let payload = match (p.op, object.payload()) {
        (AnnotateOp::Delete, _) => {
            tx.apply(fantasymapcraft_format::Patch::ObjectRemove { id })?;
            return Ok(Outcome::value(json!({})));
        }
        (AnnotateOp::Reword, Payload::Label(_)) => label("The Longer Water of the North", wave(96, 380, 920, 8))?,
        (AnnotateOp::Redraw, Payload::Realm(r)) => Payload::Realm(Realm { intent: saw(96, 2000, 1500, 400, &limits)?, ..r.clone() }),
        _ => return Err(fantasymapcraft_engine::invalid!("op", "rewords only labels and redraws only realms")),
    };
    let content = ObjectContent::new(object.name(), payload);
    tx.apply(fantasymapcraft_format::Patch::ObjectReplace { id, content })?;
    Ok(Outcome::value(json!({})))
}

/// Runs [`ANNOTATE`]; returns the object it made, if any, and the steps its commit announced it
/// dropped from History.
pub fn annotation(r: &Registry, s: &mut Session, op: AnnotateOp, object: Option<ObjectId>) -> Result<(Option<ObjectId>, usize), String> {
    let out = invoke(r, s, ANNOTATE_TOOL, json!({ "op": op, "object": object.map(ObjectId::raw) }))?;
    Ok((out.value["ids"]["object"].as_u64().and_then(ObjectId::from_raw), announced(&out)))
}

// The walk, by category ------------------------------------------------------------------------

/// Where a retained byte is (see the [module](self) docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cat {
    /// The map's meta, pack list, layer list, generation records and paper sheet.
    MapNodes,
    /// The object store's root and chunks.
    Store,
    /// An object's `Arc`, inline size and name.
    ObjectNode,
    /// A stack's entry list: its slots.
    EntryList,
    /// The entries' own buffers: knots, parts, polygon bodies, brush ids.
    Entries,
    /// The outline's shared region.
    OutlineRegion,
    /// The outline's owner spans.
    OutlineSpans,
    /// The base's shared region.
    BaseRegion,
    /// The base's runs, channels and spans.
    BaseRuns,
    /// Any other payload's own buffers: a line's steps, a label's text, style and curve, a realm's
    /// colour and shape, a decoration's, a placed symbol's and a fill area's texts and shapes.
    Payload,
    /// Bytes the walk charged that no category above explains.
    Unknown,
}

pub const CATS: [Cat; 11] = [
    Cat::MapNodes,
    Cat::Store,
    Cat::ObjectNode,
    Cat::EntryList,
    Cat::Entries,
    Cat::OutlineRegion,
    Cat::OutlineSpans,
    Cat::BaseRegion,
    Cat::BaseRuns,
    Cat::Payload,
    Cat::Unknown,
];

/// §5's model categories.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    /// Unshared outline chunks (the region).
    OutlineChunks,
    /// Their span buffers.
    Spans,
    /// New or changed entries.
    Entries,
    /// Container copies: the object node, the entry list, store chunks and root, the layer list.
    Containers,
    /// Base runs and channels after settling.
    Base,
    /// The buffers of an unpainted payload (a line, a label, a realm, a decoration, a placed
    /// symbol, a fill area) replaced or removed.
    Payloads,
    /// The step's own fields (name, origin, touched keys, command): outside the maps, so the walk
    /// does not see them.
    Metadata,
}

pub const GROUPS: [Group; 7] = [Group::OutlineChunks, Group::Spans, Group::Entries, Group::Containers, Group::Base, Group::Payloads, Group::Metadata];

impl Cat {
    pub fn index(self) -> usize {
        CATS.iter().position(|c| *c == self).unwrap_or(CATS.len() - 1)
    }

    /// The model category it belongs to; `None` for [`Cat::Unknown`].
    pub fn group(self) -> Option<Group> {
        match self {
            Cat::MapNodes | Cat::Store | Cat::ObjectNode | Cat::EntryList => Some(Group::Containers),
            Cat::Entries => Some(Group::Entries),
            Cat::OutlineRegion => Some(Group::OutlineChunks),
            Cat::OutlineSpans => Some(Group::Spans),
            Cat::BaseRegion | Cat::BaseRuns => Some(Group::Base),
            Cat::Payload => Some(Group::Payloads),
            Cat::Unknown => None,
        }
    }
}

impl Group {
    pub fn index(self) -> usize {
        GROUPS.iter().position(|g| *g == self).unwrap_or(0)
    }
}

/// Bytes by category.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ByCat {
    pub bytes: [u64; CATS.len()],
}

impl ByCat {
    fn add(&mut self, cat: Cat, bytes: u64) {
        let b = &mut self.bytes[cat.index()];
        *b = b.saturating_add(bytes);
    }

    pub fn total(&self) -> u64 {
        self.bytes.iter().fold(0u64, |t, b| t.saturating_add(*b))
    }

    /// By model category (unknown bytes left out).
    pub fn grouped(&self) -> [u64; GROUPS.len()] {
        let mut out = [0u64; GROUPS.len()];
        for c in CATS {
            if let Some(g) = c.group() {
                out[g.index()] = out[g.index()].saturating_add(self.bytes[c.index()]);
            }
        }
        out
    }
}

fn size<T>() -> u64 {
    size_of::<T>() as u64
}

fn times(n: usize, each: u64) -> u64 {
    (n as u64).saturating_mul(each)
}

fn entry_bytes(e: &Entry) -> u64 {
    match &**e {
        EntryContent::Ribbon(r) => {
            let knots = r.parts.iter().fold(0u64, |t, part| t.saturating_add(times(part.knots.capacity(), size::<Knot>())));
            times(r.brush.id.as_str().len(), 1)
                .saturating_add(times(r.parts.capacity(), size::<Part>()))
                .saturating_add(knots)
                .saturating_add(r.overrides.pressure.as_ref().map_or(0, |c| times(c.points.capacity(), size::<[f64; 2]>())))
        }
        EntryContent::Polygon(g) => times(g.brush.id.as_str().len(), 1).saturating_add(g.body.heap_bytes().unwrap_or(u64::MAX)),
    }
}

/// An entry's own allocation (P1b-M1a: shared, immutable, `brush-model`'s `Entry`): its `Arc`,
/// its content key (32 bytes), its recorded size and its content, then the content's buffers.
fn entry_node_bytes(e: &Entry) -> u64 {
    (ARC_HEADER + 32 + size::<u64>() + size::<EntryContent>()).saturating_add(entry_bytes(e))
}

/// A base run's own allocation, as [`entry_node_bytes`]: its `Arc`, key, size and content, then
/// its brush id, pressure curve, channels and samples.
fn run_node_bytes(r: &BaseRun) -> u64 {
    let mut total = (ARC_HEADER + 32 + size::<u64>() + size::<BaseRunContent>())
        .saturating_add(times(r.brush.id.as_str().len(), 1))
        .saturating_add(r.overrides.pressure.as_ref().map_or(0, |c| times(c.points.capacity(), size::<[f64; 2]>())))
        .saturating_add(times(r.channels.capacity(), size::<Channel>()));
    for c in &r.channels {
        total = total.saturating_add(times(c.samples.capacity(), size::<[f64; 2]>()));
    }
    total
}

fn layers_bytes(layers: &[CoreLayer]) -> u64 {
    let mut total = ARC_HEADER.saturating_add(size::<Vec<CoreLayer>>()).saturating_add(times(layers.len(), size::<CoreLayer>()));
    for c in layers {
        total = total.saturating_add(times(c.nodes.capacity(), size::<LayerNode>()));
        for n in &c.nodes {
            total = total.saturating_add(times(n.name.capacity(), 1));
            if let NodeKind::Layer { objects } = &n.kind {
                total = total.saturating_add(times(objects.capacity(), size::<ObjectId>()));
            }
        }
    }
    total
}

/// The generation records' node: its `Arc`, its list, and each record's texts and lists.
fn records_bytes(records: &[GenerationRecord]) -> u64 {
    records.iter().fold(ARC_HEADER + size::<Vec<GenerationRecord>>() + times(records.len(), size::<GenerationRecord>()), |t, r| {
        t.saturating_add(times(r.recipe.as_str().len(), 1))
            .saturating_add(r.params.iter().fold(times(r.params.capacity(), size::<RecipeParam>()), |t, p| t.saturating_add(times(p.name.as_str().len(), 1))))
            .saturating_add(r.packs.iter().fold(times(r.packs.capacity(), size::<PackRef>()), |t, p| t.saturating_add(times(p.id.as_str().len(), 1))))
            .saturating_add(times(r.outputs.capacity(), size::<ObjectId>()))
    })
}

/// The texts a symbol choice owns.
fn symbol_bytes(s: &SymbolChoice) -> u64 {
    match s {
        SymbolChoice::Slot { slot, .. } => times(slot.as_str().len(), 1),
        SymbolChoice::Pinned { pack, symbol } => times(pack.id.as_str().len(), 1).saturating_add(times(symbol.as_str().len(), 1)),
    }
}

/// The own buffers of a payload that is not a painted stack (0 for a stack, which
/// [`split_object`] splits further, and for a kind this harness does not know yet, whose bytes
/// then land in [`Cat::Unknown`]): strings by capacity, a [`RefId`] by its length (it keeps
/// exactly its bytes), point lists by capacity, shapes through `geom`'s `heap_bytes`.
fn payload_bytes(payload: &Payload) -> u64 {
    let points = |v: &Vec<GridPoint>| times(v.capacity(), size::<GridPoint>());
    let id = |r: &RefId| times(r.as_str().len(), 1);
    match payload {
        Payload::Instance { choice, .. } => symbol_bytes(choice),
        Payload::FillArea(f) => f
            .mix
            .iter()
            .fold(times(f.mix.capacity(), size::<MixItem>()), |t, m| {
                t.saturating_add(symbol_bytes(&m.symbol)).saturating_add(
                    m.style
                        .colours
                        .iter()
                        .fold(times(m.style.colours.capacity(), size::<fantasymapcraft_doc::RoleColour>()), |t, c| t.saturating_add(id(&c.role))),
                )
            })
            .saturating_add(f.shape.heap_bytes().unwrap_or(u64::MAX)),
        Payload::Line(l) => points(&l.steps),
        Payload::Label(l) => {
            let curve = match &l.anchor {
                LabelAnchor::Point(_) => 0,
                LabelAnchor::Curve(c) => points(c),
            };
            times(l.text.capacity(), 1).saturating_add(id(&l.style)).saturating_add(curve)
        }
        Payload::Realm(r) => id(&r.colour).saturating_add(r.intent.heap_bytes().unwrap_or(u64::MAX)),
        Payload::Decoration(Decoration::ScaleBar(b)) => id(&b.style),
        Payload::Decoration(Decoration::Frame(f)) => id(&f.frame.pack).saturating_add(id(&f.frame.id)),
        _ => 0,
    }
}

/// An object node's bytes, split (see the [module](self) docs); what the split does not explain
/// goes to [`Cat::Unknown`].
fn split_object(object: &Object, bytes: u64, into: &mut ByCat) {
    let content = object.content();
    let own = ARC_HEADER.saturating_add(size::<Object>()).saturating_add(times(content.name.capacity(), 1));
    let Some((_, painted)) = stack(&content.payload) else {
        let payload = payload_bytes(&content.payload);
        into.add(Cat::ObjectNode, own);
        into.add(Cat::Payload, payload);
        into.add(Cat::Unknown, bytes.abs_diff(own.saturating_add(payload)));
        return;
    };
    // The entries and runs are allocations of their own (P1b-M1a); the object holds their lists.
    let list = times(painted.entries.capacity(), size::<Entry>());
    let base = painted.base.as_ref().map_or(0, |b| times(b.runs.capacity(), size::<BaseRun>()));
    let parts = [(Cat::ObjectNode, own), (Cat::EntryList, list), (Cat::BaseRuns, base)];
    let explained = parts.iter().fold(0u64, |t, (_, b)| t.saturating_add(*b));
    for (c, b) in parts {
        into.add(c, b);
    }
    into.add(Cat::Unknown, bytes.abs_diff(explained));
}

/// What a node of one map version is.
enum Kind<'a> {
    /// The meta, the pack list, the layer list, the generation records or the paper sheet.
    Map,
    /// The object store's root or one of its chunks.
    Store,
    Object(&'a Arc<Object>),
    /// A stack's entry (its own allocation since P1b-M1a), or a base's run.
    Entry,
    Run,
    /// An outline's index, one of its rings or a node of one of its trees: the outline's or the
    /// base's region category.
    Index(Cat),
    /// An outline chunk: its vertices go to the region category, its span buffer to the spans one.
    Chunk(&'a Arc<OutlineChunk>, Cat, Cat),
}

/// An object store chunk, as `doc::store` holds it.
type StoreChunk = BTreeMap<ObjectId, Arc<Object>>;

/// The bytes of the store's root: its `Arc` and its chunk pointers.
fn store_root_bytes() -> u64 {
    ARC_HEADER.saturating_add(times(STORE_CHUNKS, size::<Arc<StoreChunk>>()))
}

/// The bytes of a store chunk holding `objects` objects: its `Arc`, its map, an id and a pointer
/// per object.
fn store_chunk_bytes(objects: usize) -> u64 {
    ARC_HEADER.saturating_add(size::<StoreChunk>()).saturating_add(times(objects, size::<ObjectId>().saturating_add(size::<Arc<Object>>())))
}

/// Puts each node of the walk's map versions in a category, by its identity (see the
/// [module](self) docs): the map's own nodes, the store's root and chunks, the objects and their
/// regions by their addresses in the versions added ([`Map::map_node_addrs`],
/// [`Map::store_node_addrs`], the store's objects). Any other node, a new allocation `visit_nodes`
/// starts reporting, is [`Cat::Unknown`], whatever its size.
///
/// Versions are added as the walk reaches them ([`Classifier::add`]), into one map: every version
/// added is alive while the walk runs, so an address names one node however many versions hold
/// it, and a node is classified by the first version holding it, the one the walk charges it in.
/// What a version shares with one added before is not read again (a store root seen before brings
/// the same chunks and objects, an object the same stack, an outline node the same subtree), so
/// adding a version costs what it changed, not its whole stack and outline.
struct Classifier<'a> {
    kinds: BTreeMap<usize, Kind<'a>>,
}

impl<'a> Classifier<'a> {
    #[cfg(test)]
    fn of(map: &'a Map) -> Classifier<'a> {
        let mut class = Classifier { kinds: BTreeMap::new() };
        class.add(map);
        class
    }

    /// Adds `map`'s nodes not added before.
    fn add(&mut self, map: &'a Map) {
        let kinds = &mut self.kinds;
        kinds.extend(map.map_node_addrs().map(|a| (a, Kind::Map)));
        if map.store_node_addrs().next().is_some_and(|root| kinds.contains_key(&root)) {
            return;
        }
        kinds.extend(map.store_node_addrs().map(|a| (a, Kind::Store)));
        for object in map.objects().iter() {
            let at = Arc::as_ptr(object).addr();
            if kinds.contains_key(&at) {
                continue;
            }
            kinds.insert(at, Kind::Object(object));
            let Some((_, painted)) = stack(object.payload()) else { continue };
            kinds.extend(painted.entries.iter().map(|e| (e.addr(), Kind::Entry)));
            kinds.extend(painted.base.iter().flat_map(|b| &b.runs).map(|r| (r.addr(), Kind::Run)));
            let outlines =
                [Some((&painted.outline, Cat::OutlineRegion, Cat::OutlineSpans)), painted.base.as_ref().map(|b| (&b.outline, Cat::BaseRegion, Cat::BaseRuns))];
            for (outline, region, spans) in outlines.into_iter().flatten() {
                outline.visit_nodes(&mut |n| {
                    let std::collections::btree_map::Entry::Vacant(slot) = kinds.entry(n.addr()) else { return NodeVisit::Skip };
                    slot.insert(match n {
                        OutlineNode::Chunk(c) => Kind::Chunk(c, region, spans),
                        _ => Kind::Index(region),
                    });
                    NodeVisit::Descend
                });
            }
        }
    }

    /// The walk's next node, at `addr`; `fresh`, its bytes when the walk charges it (`None`: seen
    /// before, so it adds nothing).
    fn node(&mut self, addr: usize, fresh: Option<u64>, out: &mut ByCat) {
        let Some(b) = fresh else { return };
        match self.kinds.get(&addr) {
            Some(Kind::Map) => out.add(Cat::MapNodes, b),
            Some(Kind::Store) => out.add(Cat::Store, b),
            Some(Kind::Object(o)) => split_object(o, b, out),
            Some(Kind::Entry) => out.add(Cat::Entries, b),
            Some(Kind::Run) => out.add(Cat::BaseRuns, b),
            Some(Kind::Index(c)) => out.add(*c, b),
            Some(Kind::Chunk(chunk, region, spans)) => {
                let span_bytes = times(chunk.spans().len(), size::<OwnerSpan>());
                out.add(*spans, span_bytes);
                out.add(*region, b.saturating_sub(span_bytes));
            }
            None => out.add(Cat::Unknown, b),
        }
    }
}

/// The walk's state: the ledger's visited set and meter, and what the versions walked hold.
struct Walker<'a> {
    class: Classifier<'a>,
    seen: BTreeSet<usize>,
    visits: u64,
    max: u64,
    complete: bool,
}

impl<'a> Walker<'a> {
    fn new(max_visits: u64) -> Walker<'a> {
        Walker { class: Classifier { kinds: BTreeMap::new() }, seen: BTreeSet::new(), visits: 0, max: max_visits, complete: true }
    }

    /// The fresh bytes of `map` by category, as `engine::memory`'s walk charges them.
    fn map(&mut self, map: &'a Map) -> ByCat {
        let mut out = ByCat::default();
        if !self.complete {
            return out;
        }
        self.class.add(map);
        let class = &mut self.class;
        let finished = map.visit_nodes(&mut |n: &Node<'_>| {
            let fresh = !self.seen.contains(&n.addr);
            let cost = if fresh { n.cost.max(1) } else { 1 };
            if self.visits.saturating_add(cost) > self.max {
                return Visit::Stop;
            }
            self.visits += cost;
            if !fresh {
                class.node(n.addr, None, &mut out);
                return Visit::Skip;
            }
            self.seen.insert(n.addr);
            class.node(n.addr, Some(n.bytes()), &mut out);
            Visit::Descend
        });
        self.complete &= finished;
        out
    }
}

/// The walk again (see the [module](self) docs).
#[derive(Clone, Debug, Default)]
pub struct Walked {
    pub committed: ByCat,
    /// Per step in drop order (oldest undo step first): what it is charged.
    pub steps: Vec<ByCat>,
    pub history: ByCat,
    pub visits: u64,
    pub complete: bool,
}

/// Every step in the ledger's drop order: undo steps oldest first, then redo steps furthest first.
pub fn steps_in_drop_order(s: &Session) -> Vec<&Step> {
    let mut steps: Vec<&Step> = s.history().undo_steps().collect();
    let mut redo: Vec<&Step> = s.history().redo_steps().collect();
    redo.reverse();
    steps.extend(redo);
    steps
}

/// Walks `s`'s committed map and history as the ledger does, with `max_visits` (see the
/// [module](self) docs). The session must have nothing pending or pinned.
pub fn walk(s: &Session, max_visits: u64) -> Walked {
    let mut w = Walker::new(max_visits);
    let committed = s.map().map(|m| w.map(m)).unwrap_or_default();
    let steps = steps_in_drop_order(s);
    let mut charged: Vec<ByCat> = steps
        .iter()
        .rev()
        .map(|step| {
            let mut c = w.map(step.after());
            let before = w.map(step.before());
            for (i, b) in before.bytes.iter().enumerate() {
                c.bytes[i] = c.bytes[i].saturating_add(*b);
            }
            c
        })
        .collect();
    charged.reverse();
    let mut history = ByCat::default();
    for c in &charged {
        for cat in CATS {
            history.add(cat, c.bytes[cat.index()]);
        }
    }
    Walked { committed, steps: charged, history, visits: w.visits, complete: w.complete }
}

/// The walk again only as far as the newest undo step: its charge (`None` with no undo step) and
/// the visits so far. The walk charges each version after those before it in its order and
/// nothing after, so this is the charge [`walk`] gives that step, without walking the steps the
/// newest does not depend on.
pub fn walk_newest(s: &Session, max_visits: u64) -> (Option<ByCat>, u64) {
    let mut w = Walker::new(max_visits);
    if let Some(m) = s.map() {
        w.map(m);
    }
    let steps = steps_in_drop_order(s);
    let Some(newest) = s.history().undo_steps().count().checked_sub(1) else { return (None, w.visits) };
    let mut charge = None;
    for step in steps[newest..].iter().rev() {
        let mut c = w.map(step.after());
        let before = w.map(step.before());
        for (i, b) in before.bytes.iter().enumerate() {
            c.bytes[i] = c.bytes[i].saturating_add(*b);
        }
        charge = Some(c);
    }
    (charge, w.visits)
}

/// A check's outcome for a table: `true`, `false` or `not checked`.
fn checked(agrees: Option<bool>) -> &'static str {
    match agrees {
        Some(true) => "true",
        Some(false) => "false",
        None => "not checked",
    }
}

impl Walked {
    /// Whether the totals equal the ledger's last measurement of `s`.
    pub fn agrees(&self, s: &Session) -> bool {
        let a = s.memory();
        self.complete && self.committed.total() == a.committed && self.history.total() == a.history
    }
}

// The model ------------------------------------------------------------------------------------

/// A painted object's kind and stack; `None` for any other payload.
fn stack(payload: &Payload) -> Option<(&PaintedKind, &Painted)> {
    match payload {
        Payload::Painted { kind, painted } => Some((kind, painted)),
        _ => None,
    }
}

/// The outline chunks and spans a step should retain for an object whose outline went from
/// `before` to `after` (`None`: the object is gone): the chunks of `before`'s rings whose
/// vertices `after` no longer holds in the same order (see the [module](self) docs: a vertex gone,
/// an edge inside the chunk gone, or the edge to the next chunk gone while both its ends stay, so
/// an insertion that keeps every old vertex still changes the chunk it went into), with their span
/// buffers; the span buffers alone of chunks whose vertices all stay but whose owners changed;
/// and an index of chunk pointers when anything changed.
fn outline_model(before: &Outline, after: Option<&Outline>) -> (u64, u64) {
    if after.is_some_and(|a| Arc::ptr_eq(a.shared_index(), before.shared_index())) {
        return (0, 0);
    }
    // Sorted lists searched by halves, not ordered sets: the same answers, at a fraction of the
    // cost in an unoptimised build (every step of a session is modelled).
    let kept = Sorted::of(after.map(|a| a.rings().flat_map(|r| r.points()).collect()).unwrap_or_default());
    let edges = Sorted::of(after.map(|a| a.rings().flat_map(|r| r.edges()).collect()).unwrap_or_default());
    // The last span from each vertex, as collecting into a map keeps it.
    let mut owners: Vec<(GridPoint, OwnerSpan)> = after.map(|a| a.spans().flatten().map(|s| (s.from, *s)).collect()).unwrap_or_default();
    owners.reverse();
    owners.sort_by_key(|(from, _)| *from);
    owners.dedup_by_key(|(from, _)| *from);
    let owner = |from: &GridPoint| owners.binary_search_by_key(from, |(f, _)| *f).ok().map(|i| &owners[i].1);
    let (mut chunks, mut changed, mut vertex_bytes, mut span_bytes) = (0u64, 0u64, 0u64, 0u64);
    for ring in before.rings() {
        // The ring's spans by the vertex they start from, in ring order among equals.
        let mut spans_at: Vec<(GridPoint, &OwnerSpan)> = ring.spans().map(|s| (s.from, s)).collect();
        spans_at.sort_by_key(|(from, _)| *from);
        let at = |p: &GridPoint| {
            let p = *p;
            let first = spans_at.partition_point(|(from, _)| *from < p);
            spans_at[first..].iter().take_while(move |(from, _)| *from == p).map(|(_, s)| *s)
        };
        let points: Vec<GridPoint> = ring.points().collect();
        let points = points.as_slice();
        for (k, chunk) in points.chunks(CHUNK).enumerate() {
            chunks += 1;
            let spans: Vec<&OwnerSpan> = chunk.iter().flat_map(at).collect();
            let gone = chunk.iter().any(|p| !kept.contains(p));
            let split = chunk.windows(2).any(|w| !edges.contains(&(w[0], w[1])));
            let next = points.get((k * CHUNK + chunk.len()) % points.len().max(1));
            let pushed = match (chunk.last(), next) {
                (Some(last), Some(next)) => kept.contains(next) && !edges.contains(&(*last, *next)),
                _ => false,
            };
            let moved = gone || split || pushed;
            let owned_otherwise = spans.iter().any(|s| owner(&s.from) != Some(*s));
            if moved {
                vertex_bytes = vertex_bytes.saturating_add(ARC_HEADER + size::<Vec<GridPoint>>() + times(chunk.len(), size::<GridPoint>()));
            }
            if moved || owned_otherwise {
                changed += 1;
                span_bytes = span_bytes.saturating_add(size::<Vec<OwnerSpan>>() + times(spans.len(), size::<OwnerSpan>()));
            }
        }
    }
    if changed == 0 {
        return (0, 0);
    }
    let index = ARC_HEADER + size::<MultiPolygon>() + chunks * size::<usize>();
    (vertex_bytes + index, span_bytes)
}

/// A sorted list without repeats, searched by halves: an ordered set's `contains`.
struct Sorted<T>(Vec<T>);

impl<T: Ord> Sorted<T> {
    fn of(mut items: Vec<T>) -> Sorted<T> {
        items.sort_unstable();
        items.dedup();
        Sorted(items)
    }

    fn contains(&self, item: &T) -> bool {
        self.0.binary_search(item).is_ok()
    }
}

/// The object store's nodes a step from `before` to `after` should retain, from their structure
/// alone: when any object changed, came or went, `before`'s root (a pointer per chunk) and one
/// chunk per changed object (at most every chunk), each holding the objects an even spread of
/// `before`'s over the chunks gives it, at least one.
pub fn store_model(before: &Map, after: &Map) -> u64 {
    let changed = before.objects().changed_ids(after.objects()).len();
    if changed == 0 {
        return 0;
    }
    let occupancy = before.objects().len().div_ceil(STORE_CHUNKS).max(1);
    store_root_bytes().saturating_add(times(changed.min(STORE_CHUNKS), store_chunk_bytes(occupancy)))
}

/// The storage history step `step` owns beside the maps it holds (the walk reaches the maps, not
/// this), as an upper bound for the steps these sessions make: the step's own fields (its slot in
/// History's list), and its touched keys' B-tree counted as one node of 11 keys and 12 edges for
/// every 5 keys (a node of a `BTreeSet` other than the root holds at least 5). Its name and tool are
/// static. It leaves out an invocation id's text (`Origin::invocation`, a `String`): these
/// sessions' calls name none.
pub fn step_own(step: &Step) -> u64 {
    let node = times(11, size::<Key>()).saturating_add(times(12, size::<usize>())).saturating_add(16);
    size::<Step>().saturating_add(times(step.touched.iter().count().div_ceil(5), node))
}

/// §5's model of what `step` should retain, by [`Group`] (see the [module](self) docs), from its
/// two map versions alone.
pub fn model(step: &Step) -> [u64; GROUPS.len()] {
    let mut out = [0u64; GROUPS.len()];
    let mut add = |g: Group, b: u64| out[g.index()] = out[g.index()].saturating_add(b);
    let (before, after) = (step.before(), step.after());
    for object in before.objects().iter() {
        let now = after.object(object.id());
        if now.is_some_and(|n| Arc::ptr_eq(n, object)) {
            continue;
        }
        add(Group::Containers, ARC_HEADER + size::<Object>() + times(object.content().name.capacity(), 1));
        let Some((_, was)) = stack(object.payload()) else {
            // Any other payload is copied whole by an edit and kept whole by a deletion.
            add(Group::Payloads, payload_bytes(object.payload()));
            continue;
        };
        let is = now.and_then(|n| stack(n.payload())).map(|(_, p)| p);
        let (chunks, spans) = outline_model(&was.outline, is.map(|p| &p.outline));
        add(Group::OutlineChunks, chunks);
        add(Group::Spans, spans);
        // An entry or run the version after holds is shared with it (P1b-M1a), so only those it
        // no longer holds are kept: by content, so one made again equal is expected shared too.
        for e in &was.entries {
            if !is.is_some_and(|p| p.entries.contains(e)) {
                add(Group::Entries, entry_node_bytes(e));
            }
        }
        add(Group::Containers, ARC_HEADER + size::<Vec<usize>>() + times(was.entries.len(), size::<usize>()));
        if let Some(b) = &was.base {
            add(Group::Base, times(b.runs.len(), size::<usize>()));
            let kept = is.and_then(|p| p.base.as_ref()).map_or(&[][..], |b| b.runs.as_slice());
            for r in b.runs.iter().filter(|r| !kept.contains(r)) {
                add(Group::Base, run_node_bytes(r));
            }
        }
    }
    // Objects added are retained by the step after, not this one; they touch the store.
    add(Group::Containers, store_model(before, after));
    if before.objects().len() != after.objects().len() {
        add(Group::Containers, layers_bytes(before.layers()));
    }
    if before.records() != after.records() {
        add(Group::Containers, records_bytes(before.records()));
    }
    add(Group::Metadata, size::<Step>() + times(step.touched.iter().count(), size::<Key>()));
    out
}

// Sessions ------------------------------------------------------------------------------------

/// One step of a session, measured after it.
#[derive(Clone, Debug)]
pub struct Row {
    pub session: &'static str,
    pub coast: usize,
    pub step: usize,
    pub kind: &'static str,
    /// Why the step was refused, when it was.
    pub refused: Option<String>,
    /// Steps History keeps, and steps dropped so far (announced).
    pub kept: usize,
    pub dropped: usize,
    /// The ledger's accounts.
    pub history: u64,
    pub committed: u64,
    pub derived: u64,
    /// The newest step's charge, by category, and its model.
    pub newest: ByCat,
    pub model: [u64; GROUPS.len()],
    /// The walk's visits (up to the newest step only, when the run does not check agreement) and
    /// the limit; whether the ledger's walk completed.
    pub visits: u64,
    pub max_visits: u64,
    pub complete: bool,
    /// The walk again equals the ledger; `None` when the run does not check ([`Run::agreement`]).
    pub agrees: Option<bool>,
    /// The ledger's measurement (`Session::measure_memory`), in microseconds.
    pub walk_us: u64,
    /// The storage the newest step owns beside the maps, which the walk does not reach
    /// ([`step_own`]); 0 for a refused step.
    pub step_own: u64,
    /// H14: the land's stored vertices and its coast's length in map units, every land object of
    /// the map together.
    pub vertices: usize,
    pub length: f64,
}

/// H14: the stored vertices of every land object of `map` and their coast's length, in map units.
pub fn coast_length(map: &Map) -> (usize, f64) {
    let mut out = (0, 0.0);
    for o in map.objects().iter() {
        if let Some((PaintedKind::Region, p)) = stack(o.payload()) {
            out.0 += p.outline.vertex_count();
            for (a, b) in p.outline.rings().flat_map(|r| r.edges()) {
                let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
                out.1 += (dx * dx + dy * dy).sqrt() / MU as f64;
            }
        }
    }
    out
}

/// What a session run is told.
pub struct Run<'a> {
    pub clock: &'a dyn Clock,
    /// Derive looks after each step (the `derived` account).
    pub looks: bool,
    /// The memory limits each session runs under.
    pub limits: MemoryLimits,
    /// Walk the whole history again after each step and compare it with the ledger
    /// ([`Row::agrees`]); otherwise only as far as the newest step, which is all its charge needs
    /// ([`walk_newest`]). On by default.
    pub agreement: bool,
    /// Leave each step's model ([`Row::model`]) to the end of [`Run::appended`], which computes
    /// them all at once, on every core, from the steps History still holds: a step's model
    /// depends only on its two map versions, which History keeps unchanged, so each equals what
    /// [`Run::record`] would have computed after the step. Only (a)'s session honours it, and
    /// History must drop none of its steps. Off by default.
    pub model_later: bool,
    /// The rows whose model waits ([`Run::model_later`]), each with its step's place among
    /// History's undo steps.
    later: Vec<(usize, usize)>,
    pub rows: Vec<Row>,
    /// Steps the session being run has announced it dropped from History so far, its setup's
    /// included: counted afresh for each session and coast.
    dropped: usize,
    /// H14: each session's land at its start ([`coast_length`]), by session and coast.
    pub starts: Vec<(&'static str, usize, (usize, f64))>,
}

/// Runs jobs one after another on the calling thread.
struct InOrder;

impl Parallel for InOrder {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        for i in 0..n {
            job(i);
        }
    }
}

impl Run<'_> {
    pub fn new(clock: &dyn Clock, looks: bool, limits: MemoryLimits) -> Run<'_> {
        Run { clock, looks, limits, agreement: true, model_later: false, later: Vec::new(), rows: Vec::new(), dropped: 0, starts: Vec::new() }
    }

    /// A fresh session of `session` on a coast of `coast` vertices, under [`Run::limits`]; its
    /// drops are counted from 0. Limits the session refuses are a refused `setup` row.
    fn fresh(&mut self, session: &'static str, coast: usize) -> (Session, ObjectId) {
        self.dropped = 0;
        let (mut s, id) = world(coast);
        self.starts.push((session, coast, s.map().map_or((0, 0.0), coast_length)));
        if let Err(e) = s.set_memory_limits(self.limits) {
            self.record(&mut s, session, coast, "setup", Err(fantasymapcraft_base::Explain::message(&e).english()));
        }
        (s, id)
    }

    /// Measures `s` after a step that `outcome` reports (`Ok`: the steps its commit announced it
    /// dropped), and records the row, with the drops the measurement announces.
    pub fn record(&mut self, s: &mut Session, session: &'static str, coast: usize, kind: &'static str, outcome: Result<usize, String>) {
        if self.looks && s.map().is_some() {
            let ids: Vec<ObjectId> = s.map().map(|m| m.objects().iter().map(|o| o.id()).collect()).unwrap_or_default();
            s.request_looks(ids);
            for _ in 0..64 {
                match s.work(&InOrder, WorkBudget::default()) {
                    Ok(r) if r.backlog > 0 => {}
                    _ => break,
                }
            }
        }
        let t0 = self.clock.now();
        let report = s.measure_memory();
        let walk_us = u64::try_from(self.clock.now().saturating_sub(t0).as_micros()).unwrap_or(u64::MAX);
        let kept = s.history().len();
        self.dropped += outcome.as_ref().map_or(0, |n| *n) + report.dropped.len();
        let max_visits = s.memory_limits().max_visits;
        let newest_step = s.history().undo_steps().last();
        let undo = s.history().undo_steps().count();
        let (charge, visits, agrees) = if self.agreement {
            let walked = walk(s, max_visits);
            let charge = undo.checked_sub(1).and_then(|newest| walked.steps.get(newest)).copied();
            (charge, walked.visits, Some(walked.agrees(s)))
        } else {
            let (charge, visits) = walk_newest(s, max_visits);
            (charge, visits, None)
        };
        let newest = if outcome.is_ok() && undo > 0 { charge.unwrap_or_default() } else { ByCat::default() };
        let (model, own) = match (outcome.is_ok(), newest_step) {
            (true, Some(step)) if self.model_later => {
                assert_eq!(session, "a", "only (a)'s session computes its models later");
                self.later.push((self.rows.len(), undo - 1));
                ([0; GROUPS.len()], step_own(step))
            }
            (true, Some(step)) => (model(step), step_own(step)),
            _ => ([0; GROUPS.len()], 0),
        };
        let a = s.memory();
        let land = s.map().map_or((0, 0.0), coast_length);
        self.rows.push(Row {
            session,
            coast,
            step: self.rows.iter().filter(|r| r.session == session && r.coast == coast).count() + 1,
            kind,
            refused: outcome.err(),
            kept,
            dropped: self.dropped,
            history: a.history,
            committed: a.committed,
            derived: a.derived,
            newest,
            model,
            visits,
            max_visits,
            complete: report.complete,
            agrees,
            walk_us,
            step_own: own,
            vertices: land.0,
            length: land.1,
        });
    }

    /// (a) `strokes` land strokes on a coast of `coast` vertices, 70 % `Add` and 30 % `Remove`.
    pub fn appended(&mut self, r: &Registry, coast: usize, strokes: usize, seed: u64, place: Option<Place>) -> Session {
        let (mut s, id) = self.fresh("a", coast);
        let mut rng = Rng::new(seed);
        let place = place.unwrap_or(Place::Anywhere { teeth: teeth(coast) });
        for _ in 0..strokes {
            let mode = if rng.unit() < 0.7 { Mode::Add } else { Mode::Remove };
            let path = land_path(&mut rng, place);
            let out = land_stroke(r, &mut s, id, mode, &path);
            self.record(&mut s, "a", coast, if mode == Mode::Add { "add" } else { "remove" }, out);
        }
        self.models_later(&s);
        s
    }

    /// Computes the models [`Run::model_later`] left, from `s`'s History, on every core: each
    /// waiting row's step is still at the place among the undo steps it had when it was the
    /// newest, since History has dropped none of the session's steps and nothing was undone.
    fn models_later(&mut self, s: &Session) {
        let later = std::mem::take(&mut self.later);
        if later.is_empty() {
            return;
        }
        assert_eq!(self.dropped, 0, "History dropped steps whose models were left for later\n{}", table(&self.rows));
        let steps: Vec<&Step> = s.history().undo_steps().collect();
        let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        let models: Vec<[u64; GROUPS.len()]> = std::thread::scope(|scope| {
            let jobs: Vec<_> = later
                .chunks(later.len().div_ceil(cores))
                .map(|part| {
                    let steps = &steps;
                    scope.spawn(move || part.iter().map(|&(_, at)| model(steps[at])).collect::<Vec<_>>())
                })
                .collect();
            jobs.into_iter().flat_map(|job| job.join().unwrap()).collect()
        });
        for ((row, _), m) in later.into_iter().zip(models) {
            self.rows[row].model = m;
        }
    }

    /// On `s`'s coast `id`, a stroke, then `later` strokes over it (unmeasured, their announced
    /// drops counted); returns the first stroke's entry, or why a stroke was refused.
    fn buried(&mut self, s: &mut Session, id: ObjectId, r: &Registry, later: usize, seed: u64) -> Result<ObjectId, String> {
        let mut rng = Rng::new(seed);
        let (x, y) = (1500.0, (PITCH / 2) as f64);
        self.dropped += land_stroke(r, s, id, Mode::Add, &near_path(&mut rng, x, y))?;
        let entry = newest_entry(s, id).ok_or("no entry")?;
        for _ in 0..later {
            let mode = if rng.unit() < 0.7 { Mode::Add } else { Mode::Remove };
            self.dropped += land_stroke(r, s, id, mode, &near_path(&mut rng, x, y))?;
        }
        Ok(entry)
    }

    /// (b) `edits` restyles and reshapes, alternately, of a stroke under `later` ones.
    pub fn deep_edits(&mut self, r: &Registry, coast: usize, later: usize, edits: usize, seed: u64) -> Option<Session> {
        let (mut s, id) = self.fresh("b", coast);
        let entry = match self.buried(&mut s, id, r, later, seed) {
            Ok(entry) => entry,
            Err(e) => {
                self.record(&mut s, "b", coast, "setup", Err(e));
                return None;
            }
        };
        for k in 0..edits {
            let (edit, kind, by) = if k % 2 == 0 { ("restyle", "restyle", 1) } else { ("reshape", "reshape", if k % 4 == 1 { 2 * MU } else { -2 * MU }) };
            let out = deep_edit(r, &mut s, id, entry, edit, by).map(|o| announced(&o));
            self.record(&mut s, "b", coast, kind, out);
        }
        Some(s)
    }

    /// (c) Deleting a stroke under `later` ones.
    pub fn deep_delete(&mut self, r: &Registry, coast: usize, later: usize, seed: u64) -> Option<Session> {
        let (mut s, id) = self.fresh("c", coast);
        let entry = match self.buried(&mut s, id, r, later, seed) {
            Ok(entry) => entry,
            Err(e) => {
                self.record(&mut s, "c", coast, "setup", Err(e));
                return None;
            }
        };
        let out = deep_edit(r, &mut s, id, entry, "delete", 0).map(|o| announced(&o));
        self.record(&mut s, "c", coast, "delete", out);
        Some(s)
    }

    /// (f) Beside the coast, a curved label, a realm, a river and a compass added; the label
    /// reworded along a longer curve and the realm drawn again; then each deleted.
    pub fn annotations(&mut self, r: &Registry, coast: usize) -> Session {
        let (mut s, _) = self.fresh("f", coast);
        let mut made = BTreeMap::new();
        for (op, kind) in [(AnnotateOp::Label, "label"), (AnnotateOp::Realm, "realm"), (AnnotateOp::River, "river"), (AnnotateOp::Compass, "compass")] {
            let out = annotation(r, &mut s, op, None);
            if let Ok((Some(id), _)) = &out {
                made.insert(kind, *id);
            }
            self.record(&mut s, "f", coast, kind, out.map(|(_, n)| n));
        }
        let steps = [
            (AnnotateOp::Reword, "label", "reword"),
            (AnnotateOp::Redraw, "realm", "redraw"),
            (AnnotateOp::Delete, "label", "delete label"),
            (AnnotateOp::Delete, "realm", "delete realm"),
            (AnnotateOp::Delete, "river", "delete river"),
            (AnnotateOp::Delete, "compass", "delete compass"),
        ];
        for (op, of, kind) in steps {
            let out = annotation(r, &mut s, op, made.get(of).copied());
            self.record(&mut s, "f", coast, kind, out.map(|(_, n)| n));
        }
        s
    }

    /// (d) `first` land strokes on a coast of `coast` vertices as (a)'s, every one of them settled
    /// (`painted.settle`, keeping none), then `more` strokes and those settled too: each stroke and
    /// each settle a step.
    pub fn settling(&mut self, r: &Registry, coast: usize, first: usize, more: usize, seed: u64) -> Session {
        let (mut s, id) = self.fresh("d", coast);
        let mut rng = Rng::new(seed);
        let place = Place::Anywhere { teeth: teeth(coast) };
        for strokes in [first, more] {
            for _ in 0..strokes {
                let mode = if rng.unit() < 0.7 { Mode::Add } else { Mode::Remove };
                let out = land_stroke(r, &mut s, id, mode, &land_path(&mut rng, place));
                self.record(&mut s, "d", coast, if mode == Mode::Add { "add" } else { "remove" }, out);
            }
            let out = invoke(r, &mut s, "painted.settle", json!({ "object": id.raw(), "keep_latest": 0 })).map(|o| announced(&o));
            self.record(&mut s, "d", coast, "settle", out);
        }
        s
    }

    /// (e) `marks` `dry` mark strokes in one mark group over the coast, every fourth an eraser.
    pub fn marks(&mut self, r: &Registry, coast: usize, marks: usize, seed: u64) -> Session {
        let (mut s, _) = self.fresh("e", coast);
        let mut rng = Rng::new(seed);
        let mut group = None;
        for k in 0..marks {
            let mode = if k % 4 == 3 { Mode::Remove } else { Mode::Add };
            let out = mark_stroke(r, &mut s, group, mode, &mut rng, teeth(coast));
            if let Ok((g, _)) = &out {
                group = Some(*g);
            }
            self.record(&mut s, "e", coast, if mode == Mode::Add { "mark" } else { "eraser" }, out.map(|(_, n)| n));
        }
        s
    }
}

// Output ---------------------------------------------------------------------------------------

/// The CSV columns of [`Row::csv`].
pub fn csv_header() -> String {
    let mut cols: Vec<String> = [
        "session",
        "coast",
        "step",
        "kind",
        "refused",
        "kept",
        "dropped",
        "history",
        "committed",
        "derived",
        "newest",
        "visits",
        "max_visits",
        "complete",
        "agrees",
        "walk_us",
        "step_own",
        "vertices",
        "coast_length",
    ]
    .iter()
    .map(|c| (*c).to_owned())
    .collect();
    cols.extend(CATS.iter().map(|c| format!("retained_{c:?}")));
    cols.extend(GROUPS.iter().map(|g| format!("model_{g:?}")));
    cols.join(",")
}

impl Row {
    /// The row as CSV ([`csv_header`]); a refusal's reason quoted.
    pub fn csv(&self) -> String {
        let refused = self.refused.as_deref().map_or(String::new(), |r| format!("\"{}\"", r.replace('"', "'")));
        let mut cols = vec![
            self.session.to_owned(),
            self.coast.to_string(),
            self.step.to_string(),
            self.kind.to_owned(),
            refused,
            self.kept.to_string(),
            self.dropped.to_string(),
            self.history.to_string(),
            self.committed.to_string(),
            self.derived.to_string(),
            self.newest.total().to_string(),
            self.visits.to_string(),
            self.max_visits.to_string(),
            self.complete.to_string(),
            checked(self.agrees).to_owned(),
            self.walk_us.to_string(),
            self.step_own.to_string(),
            self.vertices.to_string(),
            format!("{:.1}", self.length),
        ];
        cols.extend(self.newest.bytes.iter().map(u64::to_string));
        cols.extend(self.model.iter().map(u64::to_string));
        cols.join(",")
    }
}

/// The nearest-rank percentile `p` (0 to 1) of `values`; 0 for none.
pub fn percentile(values: &[u64], p: f64) -> u64 {
    let mut v = values.to_vec();
    v.sort_unstable();
    if v.is_empty() {
        return 0;
    }
    let rank = ((p * v.len() as f64).ceil() as usize).clamp(1, v.len());
    v[rank - 1]
}

fn mib(b: u64) -> String {
    format!("{:.1}", b as f64 / f64::from(1 << 20))
}

fn kib(b: u64) -> String {
    format!("{:.1}", b as f64 / 1024.0)
}

/// The Markdown tables: one line per session and coast, then per session and coast the retained
/// bytes against the model by category (flagged above 1.2× or where the model has nothing).
pub fn table(rows: &[Row]) -> String {
    let mut keys: Vec<(&'static str, usize)> = rows.iter().map(|r| (r.session, r.coast)).collect();
    keys.dedup();
    let mut out = String::from(
        "| session | coast | steps | refused | kept | dropped | history at end (MiB) | newest step p50 / max (KiB) | committed (MiB) | derived (MiB) | visits max / limit | ledger walk p50 / max (ms) | walk again = ledger |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for &(session, coast) in &keys {
        let of: Vec<&Row> = rows.iter().filter(|r| r.session == session && r.coast == coast).collect();
        let Some(last) = of.last() else { continue };
        let made: Vec<&&Row> = of.iter().filter(|r| r.refused.is_none()).collect();
        let newest: Vec<u64> = made.iter().map(|r| r.newest.total()).collect();
        let walks: Vec<u64> = of.iter().map(|r| r.walk_us).collect();
        out.push_str(&format!(
            "| {session} | {coast} | {} | {} | {} | {} | {} | {} / {} | {} | {} | {} / {} | {:.2} / {:.2} | {} |\n",
            of.len(),
            of.len() - made.len(),
            last.kept,
            last.dropped,
            mib(last.history),
            kib(percentile(&newest, 0.5)),
            kib(percentile(&newest, 1.0)),
            mib(last.committed),
            mib(last.derived),
            of.iter().map(|r| r.visits).max().unwrap_or(0),
            last.max_visits,
            percentile(&walks, 0.5) as f64 / 1000.0,
            percentile(&walks, 1.0) as f64 / 1000.0,
            if of.iter().any(|r| r.agrees == Some(false) || !r.complete) {
                "**no**"
            } else if of.iter().any(|r| r.agrees.is_none()) {
                "not checked"
            } else {
                "yes"
            },
        ));
    }
    out.push_str("\nRetained by each step when it was the newest, against §5's model: summed over the session, and step by step (a step above 1.2× its model, or retaining bytes where its model has none, is over; the worst is the largest single step's ratio, ∞ over a zero model):\n\n| session | coast | category | retained (KiB) | model (KiB) | retained ÷ model | steps over (of all) | worst step: retained / model (B), ÷ | finding |\n|---|---|---|---|---|---|---|---|---|\n");
    for &(session, coast) in &keys {
        let made: Vec<&Row> = rows.iter().filter(|r| r.session == session && r.coast == coast && r.refused.is_none()).collect();
        if made.is_empty() {
            continue;
        }
        let mut retained = [0u64; GROUPS.len()];
        let mut model = [0u64; GROUPS.len()];
        let mut unknown = 0u64;
        for r in &made {
            for (t, b) in retained.iter_mut().zip(r.newest.grouped()) {
                *t = t.saturating_add(b);
            }
            for (t, b) in model.iter_mut().zip(r.model) {
                *t = t.saturating_add(b);
            }
            unknown = unknown.saturating_add(r.newest.bytes[Cat::Unknown.index()]);
        }
        for g in GROUPS {
            let (r, m) = (retained[g.index()], model[g.index()]);
            let ratio = if m == 0 { "—".to_owned() } else { format!("{:.2}", r as f64 / m as f64) };
            // Step by step: those over, and the worst.
            let per: Vec<(u64, u64)> = made.iter().map(|row| (row.newest.grouped()[g.index()], row.model[g.index()])).collect();
            let over = |&(r, m): &(u64, u64)| (m == 0 && r > 0) || (m > 0 && r as f64 > 1.2 * m as f64);
            let ratio_of = |&(r, m): &(u64, u64)| if m == 0 { if r > 0 { f64::INFINITY } else { 0.0 } } else { r as f64 / m as f64 };
            let steps_over = per.iter().filter(|p| over(p)).count();
            let worst = per.iter().copied().max_by(|a, b| ratio_of(a).total_cmp(&ratio_of(b))).filter(|p| p.0 > 0);
            let worst = worst.map_or("—".to_owned(), |p| {
                let q = ratio_of(&p);
                format!("{} / {}, {}", p.0, p.1, if q.is_finite() { format!("{q:.2}") } else { "∞".to_owned() })
            });
            let finding = match g {
                Group::Metadata => "not walked: the step's own fields are outside the maps (bounded in the decision rule)",
                _ if m == 0 && r > 0 => "**the model has nothing here**",
                _ if m > 0 && r as f64 > 1.2 * m as f64 => "**above 1.2× in all**",
                _ if steps_over > 0 => "**steps over**",
                _ => "",
            };
            let steps = if g == Group::Metadata { "—".to_owned() } else { format!("{steps_over} of {}", per.len()) };
            let worst = if g == Group::Metadata { "—".to_owned() } else { worst };
            out.push_str(&format!("| {session} | {coast} | {g:?} | {} | {} | {ratio} | {steps} | {worst} | {finding} |\n", kib(r), kib(m)));
        }
        if unknown > 0 {
            out.push_str(&format!("| {session} | {coast} | Unknown | {} | — | — | — | — | **a category the model lacks** |\n", kib(unknown)));
        }
    }
    let refusals: BTreeSet<(&'static str, usize, &str)> = rows.iter().filter_map(|r| r.refused.as_deref().map(|why| (r.session, r.coast, why))).collect();
    if !refusals.is_empty() {
        out.push_str("\nRefusals:\n\n");
        for (session, coast, why) in refusals {
            out.push_str(&format!("- {session} at {coast}: {why}\n"));
        }
    }
    out
}

// Deep-edit figures (P1b-O5b) ---------------------------------------------------------------------

/// One deep edit's figures ([`deep_edit_figures`]).
#[derive(Clone, Debug)]
pub struct DeepFigures {
    pub coast: usize,
    pub vertices: usize,
    pub depth: usize,
    pub edit: &'static str,
    /// The harness command's result: where the replay started, its steps, segments, vertices
    /// made, nodes compared, the areas reported.
    pub work: Value,
    /// The bytes its history step retains (the walk's charge of the newest step), and §5's model
    /// of them.
    pub retained: u64,
    pub model: u64,
    /// Of them, the stored outline's (its chunks' vertices and span buffers), and its model.
    pub outline: u64,
    pub outline_model: u64,
    /// Of them, the entries' own buffers: every entry of the stack, not the edited one alone,
    /// because a step still copies the stack's entries (M0's finding, M1's to fix).
    pub entries: u64,
    /// The bytes of the stored outline's nodes the outline after holds and the one before does not.
    pub differing: u64,
    /// The prefix checkpoints' bytes beyond the maps and the history (the ledger's `derived`).
    pub checkpoints: u64,
    /// The walk again agreed with the ledger ([`Row::agrees`]).
    pub agrees: Option<bool>,
    /// The edit's admission and its time `Sealed`, and its replay's progress ([`TimedEdit`]).
    pub admit_us: u64,
    pub sealed_us: u64,
    pub replay_us: Option<u64>,
    pub progress: (u64, u64),
}

/// The bytes of the nodes `after` holds and `before` does not.
pub fn differing_bytes(after: &Outline, before: &Outline) -> u64 {
    let mut old = BTreeSet::new();
    before.visit_nodes(&mut |n| {
        old.insert(n.addr());
        NodeVisit::Descend
    });
    let mut bytes = 0u64;
    after.visit_nodes(&mut |n| {
        if old.contains(&n.addr()) {
            return NodeVisit::Skip;
        }
        bytes = bytes.saturating_add(n.bytes());
        NodeVisit::Descend
    });
    bytes
}

impl Run<'_> {
    /// (g) On the comb coast of `coast` vertices, two land strokes in §5's window, the first
    /// reshaped under the second (the deep edit that starts the prefix checkpoints of a loaded coast),
    /// `later` more land strokes there (each overlapping the others; all unmeasured), then for each of `depths` the stroke that many entries
    /// below the top edited by each of `edits` through P1b-T3's commands ([`deep_edit`]: `restyle`
    /// its seed one on, `reshape` its knots two map units to the right, `delete`),
    /// each measured as a step ([`Run::record`]: its retained bytes by category against the model)
    /// and undone before the next (§5's deep-edit workload; D124: recorded, not flat).
    pub fn deep_figures(
        &mut self,
        r: &Registry,
        coast: usize,
        later: usize,
        depths: &[usize],
        edits: &[&'static str],
        seed: u64,
    ) -> Result<Vec<DeepFigures>, String> {
        let (mut s, id) = self.fresh("g", coast);
        let mut rng = Rng::new(seed);
        // The coast is loaded, not known to be the fold of its stack, so its first deep edit
        // replays from the base and starts the prefix checkpoints (unmeasured): a stroke reshaped
        // under a second. The commits after it feed them.
        for _ in 0..2 {
            self.dropped += land_stroke(r, &mut s, id, Mode::Add, &land_path(&mut rng, Place::Window))?;
        }
        let first =
            stack(s.map().and_then(|m| m.object(id)).ok_or("no coast")?.payload()).and_then(|(_, p)| p.entries.get(1).map(Entry::id)).ok_or("no stroke")?;
        self.dropped += announced(&deep_edit(r, &mut s, id, first, "reshape", MU)?);
        for n in 0..later {
            let mode = if n % 4 == 3 { Mode::Remove } else { Mode::Add };
            self.dropped += land_stroke(r, &mut s, id, mode, &land_path(&mut rng, Place::Window))?;
        }
        let painted = |s: &Session| stack(s.map()?.object(id)?.payload()).map(|(_, p)| p.clone());
        let top = painted(&s).ok_or("the coast is not painted")?;
        let (n, vertices) = (top.entries.len(), top.outline.vertex_count());
        let mut out = Vec::new();
        for &depth in depths {
            let entry = n.checked_sub(depth + 1).and_then(|k| top.entries.get(k)).map(Entry::id).ok_or("no stroke at that depth")?;
            for &edit in edits {
                let by = if edit == "reshape" { 2 * MU } else { 1 };
                let before = painted(&s).ok_or("no coast")?;
                let timed = deep_edit_timed(r, &mut s, self.clock, id, entry, edit, by)?;
                let done = timed.outcome;
                self.record(&mut s, "g", coast, edit, Ok(announced(&done)));
                let after = painted(&s).ok_or("no coast")?;
                let row = self.rows.last().ok_or("no row")?;
                out.push(DeepFigures {
                    coast,
                    vertices,
                    depth,
                    edit,
                    work: done.value,
                    retained: row.newest.total(),
                    model: row.model.iter().sum(),
                    outline: row.newest.bytes[Cat::OutlineRegion.index()].saturating_add(row.newest.bytes[Cat::OutlineSpans.index()]),
                    outline_model: row.model[Group::OutlineChunks.index()].saturating_add(row.model[Group::Spans.index()]),
                    entries: row.newest.bytes[Cat::Entries.index()],
                    differing: differing_bytes(&after.outline, &before.outline),
                    checkpoints: row.derived,
                    agrees: row.agrees,
                    admit_us: timed.admit_us,
                    sealed_us: timed.sealed_us,
                    replay_us: timed.replay_us,
                    progress: timed.progress,
                });
                undo(r, &mut s)?;
            }
        }
        Ok(out)
    }
}

/// A deep edit still `Sealed` past this long shows its progress bar (P1b plan §4 row 13, D66).
pub const PROGRESS_AFTER_US: u64 = 250_000;

/// The figures as a Markdown table. Two times, judged against [`PROGRESS_AFTER_US`] apart: the
/// admission, on the calling thread before the edit is `Sealed` (no progress bar covers it), and
/// the time `Sealed` until its commit, which a host shows with the bar (D66), with the replay's
/// steps its progress reported. Whether the bar appears and Cancel withdraws the edit mid-replay is
/// `engine/it::edit::a_deep_edit_shows_progress_and_can_be_withdrawn_while_sealed`'s, not this table's.
pub fn deep_table(rows: &[DeepFigures]) -> String {
    let mut t = String::from(
        "| coast | vertices | depth | edit | from | steps | segments | vertices made | compared | areas | retained (B) | model (B) | outline retained (B) | outline model (B) | ÷ | entries retained (B) | differing outline nodes (B) | checkpoints (B) | walk agrees | admitted (ms) | `Sealed` until committed (ms) | of it, scheduler calls until the replay completed (ms) | replay steps reported | admission exceeded 250 ms | `Sealed` exceeded 250 ms |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for f in rows {
        let w = &f.work;
        t.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {:.2} | {} | {} | {} | {} | {:.0} | {:.0} | {} | {} of {} | {} | {} |\n",
            f.coast,
            f.vertices,
            f.depth,
            f.edit,
            w["from"],
            w["steps"],
            w["segments"],
            w["emitted"],
            w["compared"],
            w["changed_areas"],
            f.retained,
            f.model,
            f.outline,
            f.outline_model,
            f.outline as f64 / f.outline_model.max(1) as f64,
            f.entries,
            f.differing,
            f.checkpoints,
            checked(f.agrees),
            f.admit_us as f64 / 1000.0,
            f.sealed_us as f64 / 1000.0,
            f.replay_us.map_or("run by its commit".to_owned(), |u| format!("{:.0}", u as f64 / 1000.0)),
            f.progress.0,
            f.progress.1,
            if f.admit_us > PROGRESS_AFTER_US { "**yes**" } else { "no" },
            if f.sealed_us > PROGRESS_AFTER_US { "**yes**" } else { "no" },
        ));
    }
    t
}

// The harness's own checks (in this binary, rule 30) ---------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use fantasymapcraft_brush_model::{Owner, OwnerInterval};
    use fantasymapcraft_geom::{Polygon, Ring};
    use fantasymapcraft_platform::SystemClock;

    /// The outline of one ring through `points`, every edge owned alike but the one from `other`.
    fn outline(points: Vec<GridPoint>, other: Option<GridPoint>) -> Outline {
        let region = MultiPolygon::new([Polygon::new(Ring::new(points, &Limits::default()).unwrap(), [])]);
        let owner = Owner::Entry(ObjectId::from_raw(7).unwrap());
        let span = |p: &GridPoint| OwnerSpan { from: *p, interval: OwnerInterval { owner, segment: u32::from(Some(*p) == other), t: [0.0, 1.0] } };
        let spans = region.rings().map(|r| r.points().iter().map(span).collect()).collect();
        Outline::new(region, spans).unwrap()
    }

    /// A ring of 302 vertices (two model chunks): a zigzag along the bottom, closed above.
    fn zigzag() -> Vec<GridPoint> {
        let mut points: Vec<GridPoint> = (0..300).map(|i| GridPoint::new(i * 10, (i % 2) * 3)).collect();
        points.extend([GridPoint::new(2990, 1000), GridPoint::new(0, 1000)]);
        points
    }

    /// An edit that inserts a vertex between two old ones keeps every old vertex, yet the chunk it
    /// went into is no longer shared: the model charges that chunk's vertices (more than an edit
    /// that changed only an owner there, which keeps them), as it does for a vertex removed from
    /// the same chunk, and charges nothing for an equal outline in a new allocation.
    #[test]
    fn an_insertion_that_keeps_every_vertex_still_changes_its_chunk() {
        let before = outline(zigzag(), None);
        let mut inserted = zigzag();
        inserted.insert(11, GridPoint::new(105, 8));
        let mut removed = zigzag();
        removed.remove(12);
        let (chunks, spans) = outline_model(&before, Some(&outline(inserted, None)));
        let (owner_chunks, owner_spans) = outline_model(&before, Some(&outline(zigzag(), Some(GridPoint::new(100, 0)))));
        assert!(owner_spans > 0, "an owner changed and no span buffer was charged");
        assert!(chunks > owner_chunks, "an insertion charged {chunks} bytes of outline chunks, an owner change {owner_chunks}");
        assert_eq!(spans, owner_spans, "an insertion charged other span buffers than an owner change in the same chunk");
        assert_eq!((chunks, spans), outline_model(&before, Some(&outline(removed, None))), "an insertion and a removal in the same chunk differ");
        assert_eq!(outline_model(&before, Some(&outline(zigzag(), None))), (0, 0), "an equal outline was charged");
    }

    /// A node `visit_nodes` starts reporting that is neither the store's root nor a chunk of the
    /// objects below it lands in `Unknown`, and the store's figure stays what it was.
    #[test]
    fn a_node_the_walk_does_not_know_is_unknown_not_store() {
        let (s, _) = world(1100);
        let map = s.map().unwrap();
        let classify = |extra: Option<u64>| {
            let mut class = Classifier::of(map);
            let mut out = ByCat::default();
            let mut seen = BTreeSet::new();
            let mut pending = extra;
            map.visit_nodes(&mut |n: &Node<'_>| {
                let fresh = seen.insert(n.addr);
                let object = matches!(class.kinds.get(&n.addr), Some(Kind::Object(_)));
                class.node(n.addr, fresh.then(|| n.bytes()), &mut out);
                // A new allocation after the object, before its regions (address 1: no real node's).
                if object && let Some(b) = pending.take() {
                    class.node(1, Some(b), &mut out);
                }
                if fresh { Visit::Descend } else { Visit::Skip }
            });
            out
        };
        let plain = classify(None);
        let (store, unknown) = (Cat::Store.index(), Cat::Unknown.index());
        assert_eq!(plain.bytes[unknown], 0, "{plain:?}");
        assert!(plain.bytes[store] >= store_root_bytes(), "{plain:?}");
        // Sizes of no store node, of an empty chunk's (Codex's case on #119) and of the root's.
        for bytes in [store_chunk_bytes(0) + 8, store_chunk_bytes(0), store_root_bytes()] {
            let injected = classify(Some(bytes));
            assert_eq!(injected.bytes[store], plain.bytes[store], "a new node of {bytes} bytes was taken for a store node");
            assert_eq!(injected.bytes[unknown], bytes, "a new node of {bytes} bytes is not in Unknown: {injected:?}");
        }
    }

    /// The store's root and chunks each step retains are within 1.2× of what the store's structure
    /// says a step should retain, either way, computed without the measurement.
    #[test]
    fn the_store_retained_follows_the_stores_structure() {
        let r = registry();
        let clock = SystemClock::new();
        let mut run = Run::new(&clock, false, MemoryLimits::default());
        let sessions = [run.appended(&r, 1100, 3, 0xA, Some(Place::Window)), run.marks(&r, 1100, 3, 0xE)];
        for s in &sessions {
            let walked = walk(s, s.memory_limits().max_visits);
            let steps = steps_in_drop_order(s);
            assert_eq!(steps.len(), walked.steps.len());
            assert!(!steps.is_empty());
            for (k, (step, charged)) in steps.iter().zip(&walked.steps).enumerate() {
                let retained = charged.bytes[Cat::Store.index()] as f64;
                let model = store_model(step.before(), step.after()) as f64;
                assert!(retained <= 1.2 * model && model <= 1.2 * retained, "step {k}: the store retained {retained} bytes against {model} in the model");
            }
        }
    }

    /// Each session counts its own drops, its setup's included, from what History announced:
    /// with History held to two steps, the steps a session kept and dropped add up to the steps it
    /// made, whatever an earlier session dropped.
    #[test]
    fn drops_are_counted_per_session_from_their_announcements() {
        let r = registry();
        let clock = SystemClock::new();
        let mut run = Run::new(&clock, false, MemoryLimits { max_steps: 2, ..MemoryLimits::default() });
        run.appended(&r, 1100, 5, 0xA, Some(Place::Window));
        run.deep_delete(&r, 1100, 3, 0xC);
        let table = table(&run.rows);
        assert!(run.rows.iter().all(|row| row.refused.is_none()), "{table}");
        for (session, made) in [("a", 5), ("c", 1 + 3 + 1)] {
            let last = run.rows.iter().rfind(|row| row.session == session).unwrap();
            assert!(last.dropped > 0, "{session}: nothing dropped\n{table}");
            assert_eq!(last.kept + last.dropped, made, "{session}: kept and dropped differ from the steps made\n{table}");
        }
    }

    /// P1b-O5b, E12 for deep edits: the stored outline's part of a deep edit's history step is
    /// explained by §5's model (the chunks whose geometry or owner intervals changed, far ones
    /// included) within 1.2×, and follows them, not the coast: on a coast four times longer it
    /// retains about as much (the entries' part is the whole stack's, as for appends: M0's finding,
    /// M1's); and the replay starts from the prefix checkpoints the commits fed, applying fewer
    /// steps for a shallower edit, and after an undone edit never from a checkpoint it made for the
    /// stack it edited (those are dropped by their keys first).
    #[test]
    fn a_deep_edits_history_step_follows_what_differs_not_the_coast() {
        let r = registry();
        let clock = SystemClock::new();
        let mut run = Run::new(&clock, false, MemoryLimits::default());
        let mut figures = |coast| run.deep_figures(&r, coast, 12, &[2, 8, 2], &["reshape", "delete"], 0x05B).unwrap();
        let (small, large) = (figures(4_400), figures(17_600));
        eprintln!("{}{}", deep_table(&small), deep_table(&large));
        for (a, b) in small.iter().zip(&large) {
            let here = format!("{} at depth {}", a.edit, a.depth);
            assert!(b.vertices > 3 * a.vertices, "{here}: the coasts");
            for f in [a, b] {
                assert_eq!(f.agrees, Some(true), "{here}: the walk again differs from the ledger");
                assert!(
                    f.outline > 0 && f.outline * 5 <= f.outline_model * 6,
                    "{here} on {}: the outline retains {}, its model {}",
                    f.coast,
                    f.outline,
                    f.outline_model
                );
            }
            assert!(b.outline < a.outline * 3 / 2 + (16 << 10), "{here}: the outline retains {} on the longer coast, {} on the shorter", b.outline, a.outline);
        }
        let steps = |f: &[DeepFigures], depth| f.iter().find(|x| x.depth == depth && x.edit == "reshape").and_then(|x| x.work["steps"].as_u64()).unwrap();
        assert!(steps(&small, 2) < steps(&small, 8) && steps(&small, 8) < 15, "the replays did not start from the commits' checkpoints");
        assert!(small.iter().chain(&large).all(|f| f.work["stale"] == json!(false) && f.work["from"].as_u64() > Some(0)), "a stale checkpoint was tried");
    }
}
