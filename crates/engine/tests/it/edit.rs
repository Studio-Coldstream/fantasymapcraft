//! Deep edits of land strokes through the engine (E6's engine side): the commands `stroke.delete`,
//! `stroke.restyle` and `stroke.reshape` (P1b-T3; O5b's test hook stood in for them), each a job
//! the scheduler or its commit replays (`stroke::edit_entry`) with the session's prefix
//! checkpoints, and `edit_entry` itself.

use fantasymapcraft_base::{Mu, ObjectId, Seed};
use fantasymapcraft_brush_model::{Entry, EntryContent, Outline, Painted};
use fantasymapcraft_derive::{Budget, CancelToken, Work};
use fantasymapcraft_doc::{MapKind, ObjectContent, Payload};
use fantasymapcraft_engine::looks::{development, development_pack};
use fantasymapcraft_engine::{Authority, Caller, EntryContext, EntryEdit, Outcome, Registry, Session, ToolError, apply_entry, brush_recipe, edit_entry};
use fantasymapcraft_geom::GridRect;
use serde_json::{Value, json};

use crate::{call, world_session};

/// The registry: every command, the deep-edit commands among them (P1b-T3; O5b's test hook
/// stood in for them).
pub fn hook_registry() -> Registry {
    Registry::with_all_tools().unwrap()
}

/// Deep edits made in every test through the session's computation at commit, so far (each
/// `stroke.*` edit replays there under `invoke`): an undo or a redo adds none.
fn replays(s: &Session) -> u64 {
    s.work_trace().inline
}

/// [`world_session`] in the development look (it has a water line) with the development pack.
pub fn dev_session() -> Session {
    let (s, _) = world_session();
    s.with_look(development(MapKind::World).unwrap()).with_packs([crate::test_pack(), development_pack().unwrap()])
}

/// `brush.stroke`'s parameters for a Land-rough mouse stroke of `n` samples from (`x`, `y`), a
/// step of (`dx`, `dy`) apart, on `target` or a new land object.
pub fn land_line(target: Option<ObjectId>, mode: &str, (x, y): (f64, f64), (dx, dy): (f64, f64), n: usize) -> Value {
    let samples: Vec<Value> = (0..n).map(|i| json!({ "t_ms": 8.0 * i as f64, "x": x + dx * i as f64, "y": y + dy * i as f64, "scale": 0.5 })).collect();
    let mut p = json!({ "brush": { "id": "land-rough", "version": 1 }, "mode": mode, "input": { "device": "mouse", "samples": samples } });
    match target {
        Some(id) => p["target"] = json!(id.raw()),
        None => p["new"] = json!({ "kind": "region", "core": "world.land" }),
    }
    p
}

/// A new land object of crossing strokes, the deeper ones under the later: its id.
pub fn crossing_strokes(r: &Registry, s: &mut Session) -> ObjectId {
    let out = call(r, s, "brush.stroke", land_line(None, "add", (300.0, 300.0), (1.5, 0.0), 60)).unwrap();
    let id = ObjectId::from_raw(out.value["ids"]["object"].as_u64().unwrap()).unwrap();
    for p in [
        land_line(Some(id), "add", (330.0, 270.0), (0.2, 1.5), 50),
        land_line(Some(id), "add", (300.0, 330.0), (1.4, -0.4), 60),
        land_line(Some(id), "remove", (320.0, 280.0), (1.0, 1.0), 40),
        land_line(Some(id), "add", (360.0, 260.0), (-0.5, 1.4), 50),
        land_line(Some(id), "add", (290.0, 310.0), (1.5, 0.1), 60),
        land_line(Some(id), "remove", (350.0, 330.0), (0.6, -1.2), 30),
    ] {
        call(r, s, "brush.stroke", p).unwrap();
    }
    id
}

pub fn painted(s: &Session, id: ObjectId) -> Painted {
    match s.map().unwrap().object(id).unwrap().payload() {
        Payload::Painted { painted, .. } => painted.clone(),
        _ => panic!("not painted"),
    }
}

/// The stored outline the stack's entries give applied afresh, one by one, from the empty one.
pub fn rebuilt(s: &Session, p: &Painted) -> Outline {
    let map = s.map().unwrap();
    let (limits, min_feature) = (map.meta().limits, Mu(map.meta().min_feature_mu));
    let pack = development_pack().unwrap();
    let mut outline = Outline::empty();
    for e in &p.entries {
        let recipe = match &**e {
            EntryContent::Ribbon(r) => pack.brush(r.brush.id.as_str()),
            EntryContent::Polygon(_) => None,
        };
        outline = apply_entry(&outline, e, recipe, min_feature, &limits).unwrap().outline;
    }
    outline
}

pub fn hook(r: &Registry, s: &mut Session, id: ObjectId, index: usize, edit: &str, by: i64) -> Result<Outcome, fantasymapcraft_engine::Refusal> {
    // What O5b's hook did, as the commands say it: a deletion, knots moved `by` quanta to the
    // right, the seed one on, the size `by` percent wider.
    let p = painted(s, id);
    let Some(entry) = p.entries.get(index) else { panic!("no entry {index}") };
    let (object, stroke) = (id.raw(), entry.id().raw());
    let (name, params) = match (edit, &**entry) {
        ("delete", _) => ("stroke.delete", json!({ "object": object, "stroke": stroke })),
        ("reshape", _) => ("stroke.reshape", json!({ "object": object, "stroke": stroke, "offset": [by as f64 / 1024.0, 0.0] })),
        ("restyle", EntryContent::Ribbon(r)) => ("stroke.restyle", json!({ "object": object, "stroke": stroke, "seed": r.seed.0.wrapping_add(1) })),
        ("widen", EntryContent::Ribbon(r)) => {
            let scale = r.overrides.size_scale.unwrap_or(1.0) * (100 + by) as f64 / 100.0;
            ("stroke.restyle", json!({ "object": object, "stroke": stroke, "size_scale": scale }))
        }
        other => panic!("no such edit: {other:?}"),
    };
    call(r, s, name, params)
}

#[test]
fn a_deep_edit_equals_the_stack_rebuilt_and_undoes_exactly() {
    let r = hook_registry();
    let mut s = dev_session();
    let id = crossing_strokes(&r, &mut s);
    let n = painted(&s, id).entries.len();
    // Delete, reshape and widen entries under later ones, each one transaction and one undo step,
    // undone and redone, the next edit made on the redone stack.
    let edits = [(1, "delete", 0), (2, "reshape", 3 << 10), (1, "widen", 40), (n - 3, "reshape", -(2 << 10)), (0, "delete", 0)];
    let mut from_checkpoint = 0;
    for (k, edit, by) in edits {
        let before = painted(&s, id);
        let (hash, steps) = (s.map().unwrap().semantic_hash().to_string(), s.history().len());
        let out = hook(&r, &mut s, id, k, edit, by).unwrap();
        assert_eq!(out.value["replayed"], json!(true), "{edit} {k}: {}", out.value);
        from_checkpoint += usize::from(out.value["from"].as_u64().unwrap() > 0);
        let after = painted(&s, id);
        // The stack rebuilt: the same outline, owner intervals and serialized form.
        let fresh = rebuilt(&s, &after);
        assert!(after.outline == fresh, "{edit} {k}: the outline differs from the stack rebuilt");
        assert_eq!(serde_json::to_string(&after.outline).unwrap(), serde_json::to_string(&fresh).unwrap(), "{edit} {k}: serialized");
        // Entry ids only: a replacement keeps its id and place, a deletion drops it.
        let ids = |p: &Painted| p.entries.iter().map(Entry::id).collect::<Vec<_>>();
        let mut expected = ids(&before);
        if edit == "delete" {
            expected.remove(k);
        }
        assert_eq!(ids(&after), expected, "{edit} {k}: entry ids");
        assert_eq!(s.history().len(), steps + 1, "{edit} {k}: one undo step");
        // Undo restores the stack before bit for bit, ids included; redo the result, without
        // running the edit again.
        let ran = replays(&s);
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert!(painted(&s, id) == before, "{edit} {k}: undo");
        assert_eq!(s.map().unwrap().semantic_hash().to_string(), hash, "{edit} {k}: undo's hash");
        call(&r, &mut s, "history.redo", json!({})).unwrap();
        assert!(painted(&s, id) == after, "{edit} {k}: redo");
        assert_eq!(replays(&s), ran, "{edit} {k}: undo and redo replayed nothing");
    }
    assert!(from_checkpoint >= 3, "the replays started from the commits' checkpoints: {from_checkpoint} of {}", edits.len());

    // A refusal (a brush no pack has) and a cancellation (the admitting call's token, cancelled
    // before its replay runs) change nothing: the map, the history; the cancelled edit is withdrawn,
    // not failed. (The meter's budget, each step charged before it is applied, is checked on
    // `edit_entry` itself: `a_refused_or_cancelled_edit_leaves_the_callers_checkpoints_as_they_were`.)
    let (hash, steps) = (s.map().unwrap().semantic_hash().to_string(), s.history().undo_steps().count());
    let stroke = painted(&s, id).entries[1].id().raw();
    let unknown = json!({ "object": id.raw(), "stroke": stroke, "brush": { "id": "no-such-brush", "version": 1 } });
    assert!(call(&r, &mut s, "stroke.restyle", unknown).is_err(), "a brush no pack has is refused");
    assert_eq!(s.map().unwrap().semantic_hash().to_string(), hash);
    let cancel = CancelToken::new();
    let call_with = fantasymapcraft_engine::Call {
        invocation: None,
        authority: &Authority::without_files(Caller::Mcp),
        cancel: &cancel,
        progress: &fantasymapcraft_derive::NoProgress,
    };
    let params = json!({ "object": id.raw(), "stroke": stroke, "offset": [1.0, 0.0] });
    let fantasymapcraft_engine::Admission::Pending { admitted, .. } = r.admit(&mut s, "stroke.reshape", params, &call_with).unwrap() else {
        panic!("not pending")
    };
    assert!(s.edit_progress(admitted.tx).is_some(), "the deep edit waits for its replay");
    cancel.cancel();
    s.settle();
    assert_eq!(s.state(admitted.tx), Some(fantasymapcraft_engine::TxState::Cancelled), "a cancelled replay withdraws its edit");
    assert_eq!(s.map().unwrap().semantic_hash().to_string(), hash);
    assert_eq!(s.history().undo_steps().count(), steps);
}

#[test]
fn restyling_a_stroke_changes_only_the_coast_it_owns() {
    use fantasymapcraft_engine::Drawing;
    use fantasymapcraft_region::{EdgeBudget, Lod, derive as derive_edge, edge_styles, owner_bounds};
    let r = hook_registry();
    let mut s = dev_session();
    let id = crossing_strokes(&r, &mut s);
    // A far stroke of its own, so that coast lies outside the restyled one's influence.
    call(&r, &mut s, "brush.stroke", land_line(Some(id), "add", (600.0, 600.0), (1.5, 0.2), 60)).unwrap();
    crate::schedule::until_idle_pub(&mut s);
    let look = |s: &Session| match &s.look_of(id).unwrap().drawing {
        Drawing::Region { detailed, water, .. } => (detailed.clone(), water.clone().unwrap()),
        d => panic!("{d:?}"),
    };
    let (edge_before, water_before) = look(&s);
    let before = painted(&s, id);
    let k = 2;
    let owner = fantasymapcraft_brush_model::Owner::Entry(before.entries[k].id());
    let out = hook(&r, &mut s, id, k, "restyle", 0).unwrap();
    assert_eq!(out.value["replayed"], json!(false), "a restyle that keeps the body is not replayed");
    let after = painted(&s, id);
    assert!(std::sync::Arc::ptr_eq(after.outline.shared_index(), before.outline.shared_index()), "the stored outline is kept, the same allocation");
    crate::schedule::until_idle_pub(&mut s);
    let (edge_after, water_after) = look(&s);
    // The look equals a fresh derivation of the restyled stack.
    let pack = development_pack().unwrap();
    let limits = s.map().unwrap().meta().limits;
    let (styles, _) = edge_styles(&after, |b| pack.brush(b.id.as_str()).filter(|r| r.version == b.version)).unwrap();
    let fresh = derive_edge(&after.outline, &styles, Lod::FULL, &limits, &EdgeBudget::default(), None).unwrap();
    assert!(edge_after.rings().eq(fresh.rings()) && edge_after.cache == fresh.cache, "the edge equals a fresh derivation");
    // Only the coast it owns, and its edge's reach, changed: every edge of the detailed outline and
    // of the water line outside that influence is the same.
    let reach = water_before.style.reach();
    let coast = owner_bounds(&after.outline, owner);
    let areas: Vec<GridRect> =
        edge_after.changed_in(&edge_before, &coast).unwrap().expect("both edges kept their detail").into_iter().map(|a| grow(a, reach)).collect();
    assert!(!areas.is_empty());
    let outside = |edges: Vec<(fantasymapcraft_geom::GridPoint, fantasymapcraft_geom::GridPoint)>| {
        let mut v: Vec<_> = edges.into_iter().filter(|(a, b)| !areas.iter().any(|r| r.intersects(&GridRect::new(*a, *b)))).collect();
        v.sort();
        v
    };
    let detailed_edges = |d: &fantasymapcraft_region::Detailed| outside(d.rings().flat_map(|r| r.edges().collect::<Vec<_>>()).collect());
    let line_edges = |m: &fantasymapcraft_geom::MultiPolygon| outside(m.rings().flat_map(|r| r.edges().collect::<Vec<_>>()).collect());
    assert_eq!(water_before.style, water_after.style);
    assert!(!detailed_edges(&edge_before).is_empty(), "there is coast outside the restyled stroke's");
    assert_eq!(detailed_edges(&edge_before), detailed_edges(&edge_after), "the edge outside the stroke's coast");
    assert_eq!(line_edges(&water_before.line), line_edges(&water_after.line), "the water line outside the stroke's coast");
    // Inside, the edge changed: the seed is the noise's.
    let all = |d: &fantasymapcraft_region::Detailed| d.rings().flat_map(|r| r.edges().collect::<Vec<_>>()).collect::<Vec<_>>();
    assert_ne!(all(&edge_before), all(&edge_after), "the restyled coast's edge changed");
}

fn grow(r: GridRect, by: i64) -> GridRect {
    let (lo, hi) = (r.min(), r.max());
    GridRect::new(fantasymapcraft_geom::GridPoint::new(lo.x - by, lo.y - by), fantasymapcraft_geom::GridPoint::new(hi.x + by, hi.y + by))
}

/// The checkpoints a fresh fold of `p`'s stack leaves, one appended per entry (bodies by
/// `entry_body`, keyed by `entry_key` as a deep edit keys them), with each prefix's outline.
fn folded(p: &Painted, cx: &EntryContext<'_, '_>) -> fantasymapcraft_region::Checkpoints {
    let mut set = fantasymapcraft_region::Checkpoints::new(&Outline::empty());
    let mut outline = Outline::empty();
    for e in &p.entries {
        let (body, budget) = fantasymapcraft_engine::entry_body(e, cx).unwrap();
        outline = fantasymapcraft_region::stack_apply(&outline, &body, e.mode(), e.id(), &cx.limits, &budget).unwrap().outline;
        set.appended_keyed(&fantasymapcraft_engine::entry_key(e, cx).unwrap(), &outline);
    }
    set
}

/// A set as comparable values: its length, and each checkpoint's length, key and outline
/// allocation.
fn snapshot(set: &fantasymapcraft_region::Checkpoints) -> (usize, Vec<(usize, [u8; 32], usize)>) {
    (set.len(), set.kept().iter().map(|c| (c.len, c.key, std::sync::Arc::as_ptr(c.outline.shared_index()).cast::<()>().addr())).collect())
}

fn moved(p: &Painted, k: usize, by: i64) -> EntryEdit {
    let EntryContent::Ribbon(mut r) = p.entries[k].to_content() else { panic!("not a ribbon") };
    for knot in r.parts.iter_mut().flat_map(|part| part.knots.iter_mut()) {
        knot.x += by;
    }
    EntryEdit::Replace(Entry::ribbon(r).unwrap())
}

/// Review of O5b, P2 (both): `edit_entry` changes the caller's checkpoints only when it succeeds.
/// Given checkpoints of another stack (an edit since undone, so some are stale), a refusal (the
/// meter's budget) and a cancellation leave the whole set as it was; so does a cancelled restyle
/// that keeps the body, which is refused although it would replay nothing.
#[test]
fn a_refused_or_cancelled_edit_leaves_the_callers_checkpoints_as_they_were() {
    let r = hook_registry();
    let mut s = dev_session();
    let id = crossing_strokes(&r, &mut s);
    let p = painted(&s, id);
    let packs = s.packs().to_vec();
    let recipes = |b: &fantasymapcraft_brush_model::BrushRef| brush_recipe(&packs, &[], b);
    let map = s.map().unwrap();
    let cx = EntryContext { recipes: &recipes, min_feature: Mu(map.meta().min_feature_mu), limits: map.meta().limits, max_bytes: u64::MAX, bounds: 0 };
    let go = CancelToken::new();
    fn work(budget: Budget, cancel: &CancelToken) -> Work<'_> {
        Work::new(budget, cancel, &fantasymapcraft_derive::NoProgress)
    }
    // An edit of entry 1, then its stack's checkpoints used on the stack before it, as after an undo.
    let mut set = folded(&p, &cx);
    edit_entry(&p, 1, moved(&p, 1, 3 << 10), &cx, &mut set, &mut work(Budget::default(), &go)).unwrap();
    let mut probe = set.clone();
    let stale_too = edit_entry(&p, 4, moved(&p, 4, 1024), &cx, &mut probe, &mut work(Budget::default(), &go)).unwrap();
    assert!(!stale_too.work.stale && snapshot(&probe) != snapshot(&set), "the set held no stale checkpoint to drop");
    let before = snapshot(&set);
    let refused = edit_entry(&p, 4, moved(&p, 4, 1024), &cx, &mut set, &mut work(Budget::new(1).unwrap(), &go));
    assert!(refused.is_err(), "a replay past its budget is refused");
    assert_eq!(snapshot(&set), before, "a refusal changed the checkpoints");
    let stop = CancelToken::new();
    stop.cancel();
    let cancelled = edit_entry(&p, 4, moved(&p, 4, 1024), &cx, &mut set, &mut work(Budget::default(), &stop));
    assert!(matches!(cancelled, Err(ToolError::Cancelled)), "{cancelled:?}");
    assert_eq!(snapshot(&set), before, "a cancellation changed the checkpoints");
    // The meter charges each step before it is applied: the bottom entry's replay from the base
    // applies every entry, refused with a budget one step short, done with the exact one.
    let n = p.entries.len() as u64;
    let mut fresh = fantasymapcraft_region::Checkpoints::new(&Outline::empty());
    assert!(edit_entry(&p, 0, moved(&p, 0, 1024), &cx, &mut fresh, &mut work(Budget::new(n - 1).unwrap(), &go)).is_err(), "a budget one step short");
    let fits = edit_entry(&p, 0, moved(&p, 0, 1024), &cx, &mut fresh, &mut work(Budget::new(n).unwrap(), &go)).unwrap();
    assert_eq!(fits.work.steps as u64, n, "the exact budget");
    // A restyle that keeps the body, cancelled: refused, nothing changed.
    let EntryContent::Ribbon(mut seed) = p.entries[4].to_content() else { panic!("not a ribbon") };
    seed.seed = Seed(seed.seed.0 ^ 1);
    let restyle = EntryEdit::Replace(Entry::ribbon(seed).unwrap());
    assert!(!edit_entry(&p, 4, restyle.clone(), &cx, &mut set.clone(), &mut work(Budget::default(), &go)).unwrap().replayed, "the restyle keeps the body");
    let cancelled = edit_entry(&p, 4, restyle, &cx, &mut set, &mut work(Budget::default(), &stop));
    assert!(matches!(cancelled, Err(ToolError::Cancelled)), "a cancelled restyle that keeps the body: {cancelled:?}");
    assert_eq!(snapshot(&set), before);
}

/// The two triangles of `region`'s pairing-rule fixture (`tests/it/ownership.rs`) that touch at
/// a point, stored as one ring along their common line, as an outline stored before `geom`'s
/// pairing rule could hold them (P1b-O1b): its spans those the stack gives that boundary.
fn islands_as_one_ring(west: ObjectId, east: ObjectId) -> (Vec<Entry>, Outline) {
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Mode, OwnerSpan, PolygonEntry};
    use fantasymapcraft_geom::{BooleanBudget, GridPoint, MultiPolygon, Polygon, Ring};
    let limits = fantasymapcraft_base::Limits::default();
    let p = |x, y| GridPoint::new(x, y);
    let poly =
        |pts: &[(i64, i64)]| MultiPolygon::from_loops(&[pts.iter().map(|&(x, y)| p(x, y)).collect::<Vec<_>>()], &limits, &BooleanBudget::default()).unwrap();
    let fill = |id, body| {
        Entry::polygon(PolygonEntry {
            id,
            brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
            seed: Seed(9),
            mode: Mode::Add,
            body,
            tips: None,
        })
        .unwrap()
    };
    let entries = vec![fill(west, poly(&[(0, 0), (-3000, 0), (-3000, -1000)])), fill(east, poly(&[(0, 0), (3000, -1000), (3000, 0)]))];
    let mut now = Outline::empty();
    for e in &entries {
        let EntryContent::Polygon(f) = &**e else { panic!("a fill") };
        now = fantasymapcraft_region::stack_apply(&now, &f.body, f.mode, f.id, &limits, &fantasymapcraft_region::RegionBudget::default()).unwrap().outline;
    }
    let ring = Ring::new([(-3000, 0), (3000, 0), (3000, -1000), (0, 0), (-3000, -1000)].map(|(x, y)| p(x, y)), &limits)
        .unwrap()
        .with_winding(fantasymapcraft_geom::Winding::CounterClockwise);
    let old = MultiPolygon::new([Polygon::new(ring, [])]);
    let edges: Vec<(GridPoint, GridPoint, Vec<OwnerSpan>)> =
        now.rings().flat_map(|r| r.edge_spans().map(|(a, b, s)| (a, b, s.to_vec())).collect::<Vec<_>>()).collect();
    // `q` on the segment `a → b`, from `a` included to `b` excluded.
    let on = |a: GridPoint, b: GridPoint, q: GridPoint| {
        let (e, w) = ((b.x - a.x, b.y - a.y), (q.x - a.x, q.y - a.y));
        e.0 * w.1 == e.1 * w.0 && e.0 * w.0 + e.1 * w.1 >= 0 && w.0 * w.0 + w.1 * w.1 < e.0 * e.0 + e.1 * e.1
    };
    let spans_of = |a: GridPoint, b: GridPoint| -> Vec<OwnerSpan> {
        let mut parts: Vec<&(GridPoint, GridPoint, Vec<OwnerSpan>)> =
            edges.iter().filter(|(c, d, _)| (on(*c, *d, a) && (on(*c, *d, b) || *d == b)) || (on(a, b, *c) && (on(a, b, *d) || *d == b))).collect();
        parts.sort_by_key(|(c, _, _)| (c.x - a.x).abs() + (c.y - a.y).abs());
        parts.iter().flat_map(|(_, _, spans)| spans.iter().filter(|s| on(a, b, s.from)).copied()).collect()
    };
    let spans: Vec<Vec<OwnerSpan>> = old.rings().map(|r| r.edges().flat_map(|(a, b)| spans_of(a, b)).collect()).collect();
    assert_ne!(old, now.to_region(), "the rule pairs the stored outline otherwise");
    let stored = Outline::new(old, spans).unwrap();
    stored.validate(&limits).unwrap();
    (entries, stored)
}

/// Review of O5b, P2 (the merge's addendum): only a fold is held as a checkpoint. A loaded stack
/// whose stored outline is not its fold (paired before `geom`'s rule) seeds none when a stroke is
/// appended to it; deleting that stroke by a deep edit then gives what the same deletion replayed
/// with no checkpoint gives (the fold of the fills), not the outline stored before.
#[test]
fn a_loaded_outline_that_is_not_its_fold_seeds_no_checkpoint() {
    use fantasymapcraft_doc::{Bookkeeping, CoreKind, PaintedKind};
    let mut bk = Bookkeeping::default();
    let map = crate::new_map(MapKind::World, &mut bk);
    let (west, east) = (bk.ids.allocate().unwrap(), bk.ids.allocate().unwrap());
    let (entries, stored) = islands_as_one_ring(west, east);
    let content =
        ObjectContent::new("Islands", Payload::Painted { kind: PaintedKind::Region, painted: Painted { base: None, entries, outline: stored.clone() } });
    let (map, id) = crate::add(&map, CoreKind::WorldLand, content, &mut bk);
    let mut s = Session::with_map(map, Some(development(MapKind::World).unwrap())).unwrap().with_packs([crate::test_pack(), development_pack().unwrap()]);
    let r = hook_registry();
    call(&r, &mut s, "brush.stroke", land_line(Some(id), "add", (300.0, 300.0), (1.5, 0.0), 40)).unwrap();
    let appended = painted(&s, id);
    assert_eq!(appended.entries.len(), 3);
    hook(&r, &mut s, id, 2, "delete", 0).unwrap();
    let deleted = painted(&s, id);
    // The same deletion with no checkpoint: from the base.
    let packs = s.packs().to_vec();
    let recipes = |b: &fantasymapcraft_brush_model::BrushRef| brush_recipe(&packs, &[], b);
    let meta = s.map().unwrap().meta();
    let cx = EntryContext { recipes: &recipes, min_feature: Mu(meta.min_feature_mu), limits: meta.limits, max_bytes: u64::MAX, bounds: 0 };
    let go = CancelToken::new();
    let mut none = fantasymapcraft_region::Checkpoints::new(&Outline::empty());
    let fresh =
        edit_entry(&appended, 2, EntryEdit::Delete, &cx, &mut none, &mut Work::new(Budget::default(), &go, &fantasymapcraft_derive::NoProgress)).unwrap();
    assert!(deleted.outline == fresh.painted.outline, "the deep edit took the loaded outline for a fold");
    assert!(deleted.outline != stored, "the deletion gave back the outline stored before the rule");
}

/// Runs the jobs on a thread of their own, and from the calling thread watches `progress`: once
/// the replay has reported a step it records what it saw and cancels it (D66's Cancel).
pub struct Watching(pub std::sync::Arc<fantasymapcraft_engine::EditProgress>, pub std::sync::RwLock<Option<(u64, u64)>>);

impl fantasymapcraft_base::Parallel for Watching {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        std::thread::scope(|scope| {
            let running = scope.spawn(|| (0..n).for_each(job));
            loop {
                let (done, total) = self.0.get();
                if done >= 1 && done < total {
                    *self.1.write().unwrap() = Some((done, total));
                    self.0.cancel();
                    break;
                }
                if running.is_finished() {
                    break;
                }
                std::thread::yield_now();
            }
        });
    }
}

/// Plan §4 row 13 (D66): a deep edit stays `Sealed` while its replay runs off the sequencer (past
/// 250 ms on a long stack, a progress bar's case), its progress readable from another thread while
/// the scheduler runs it, and it can be withdrawn: by Cancel while it runs (the replay stops and the
/// edit is withdrawn, never failed), or by `Session::withdraw` before. Done, it is still `Sealed`
/// until it commits, as a stroke's stored result is.
#[test]
fn a_deep_edit_shows_progress_and_can_be_withdrawn_while_sealed() {
    use fantasymapcraft_engine::{Admission, Call, TxState, WorkBudget};
    let r = hook_registry();
    let mut s = dev_session();
    let id = crossing_strokes(&r, &mut s);
    for k in 0..12 {
        let y = 250.0 + 9.0 * k as f64;
        call(&r, &mut s, "brush.stroke", land_line(Some(id), if k % 3 == 2 { "remove" } else { "add" }, (290.0, y), (1.5, 0.4), 50)).unwrap();
    }
    let hash = s.map().unwrap().semantic_hash().to_string();
    let bottom = painted(&s, id).entries[0].id().raw();
    let authority = Authority::without_files(Caller::Ui);
    // A token of its own per call: Cancel through an edit's progress cancels its call's token.
    let admit = |s: &mut Session, params: Value| {
        let go = CancelToken::new();
        let call = Call { invocation: None, authority: &authority, cancel: &go, progress: &fantasymapcraft_derive::NoProgress };
        match r.admit(s, "stroke.reshape", params, &call).unwrap() {
            Admission::Pending { admitted, .. } => admitted.tx,
            Admission::Done(o) => panic!("not pending: {:?}", o.value),
        }
    };
    let reshape = json!({ "object": id.raw(), "stroke": bottom, "offset": [3.0, 0.0] });
    let budget = WorkBudget { max_jobs: 8, backlog: 64 };
    // Cancelled while the scheduler runs it (tried again if the replay ran out before the watcher
    // saw a step: nothing here depends on timing).
    let mut seen = None;
    for _ in 0..8 {
        let tx = admit(&mut s, reshape.clone());
        assert_eq!(s.state(tx), Some(TxState::Sealed), "admitted, it waits Sealed for its replay");
        let progress = s.edit_progress(tx).expect("a deep edit waiting for its replay has progress");
        assert_eq!(progress.get(), (0, 0));
        let watching = Watching(std::sync::Arc::clone(&progress), std::sync::RwLock::new(None));
        s.work(&watching, budget).unwrap();
        if let Some(saw) = *watching.1.read().unwrap() {
            assert_eq!(s.state(tx), Some(TxState::Cancelled), "a cancelled replay withdraws its edit");
            seen = Some(saw);
            break;
        }
        // The replay finished first: it stays Sealed with its result, until withdrawn.
        assert_eq!(s.state(tx), Some(TxState::Sealed));
        s.withdraw(tx).unwrap();
    }
    let (done, total) = seen.expect("the watcher never saw the replay running");
    assert!(done >= 1 && total > done, "progress while it ran: {done} of {total}");
    assert_eq!(s.map().unwrap().semantic_hash().to_string(), hash, "Cancel changed the map");
    // Withdrawn before it runs: its replay never applies.
    let tx = admit(&mut s, reshape.clone());
    let progress = s.edit_progress(tx).unwrap();
    s.withdraw(tx).unwrap();
    assert!(progress.is_cancelled() && s.state(tx) == Some(TxState::Cancelled));
    // Run to the end: Sealed with its result until it commits, then the stack rebuilt.
    let tx = admit(&mut s, reshape);
    s.work(&crate::schedule::Threads3, budget).unwrap();
    assert!(s.edit_progress(tx).is_none() && s.state(tx) == Some(TxState::Sealed), "done, it waits Sealed for its commit");
    s.settle();
    assert_eq!(s.state(tx), Some(TxState::Committed));
    let after = painted(&s, id);
    assert!(after.outline == rebuilt(&s, &after), "the stack rebuilt");
}

/// E4 for deep edits through the commands (D124): after a deletion, a reshape and a widening under
/// later strokes, each committed and derived by the scheduler, the land's derived edge and water
/// line differ from the ones before only inside the areas the command reported (`changed`, far
/// ones included), grown by the edge's influence (`Detailed::changed_in`) and the line's reach,
/// unless a derivation gave a ring back as stored (the stated exception); and the edge drawn is the
/// edited stack's fresh one.
#[test]
fn deep_edits_through_the_commands_change_what_is_derived_only_inside_their_areas() {
    use fantasymapcraft_engine::Drawing;
    use fantasymapcraft_geom::GridPoint;
    let r = hook_registry();
    let mut s = dev_session();
    let id = crossing_strokes(&r, &mut s);
    call(&r, &mut s, "brush.stroke", land_line(Some(id), "add", (600.0, 600.0), (1.5, 0.2), 60)).unwrap();
    crate::schedule::until_idle_pub(&mut s);
    let look = |s: &Session| match &s.look_of(id).unwrap().drawing {
        Drawing::Region { detailed, water, .. } => (detailed.clone(), water.clone().unwrap()),
        d => panic!("{d:?}"),
    };
    let rect = |v: &Value| {
        let q = |k: &str| (v[k].as_f64().unwrap() * 1024.0).round() as i64;
        GridRect::new(GridPoint::new(q("x0"), q("y0")), GridPoint::new(q("x1"), q("y1")))
    };
    let (mut checked, mut exception) = (0, 0);
    let pack = development_pack().unwrap();
    let limits = s.map().unwrap().meta().limits;
    for (k, edit, by) in [(1, "delete", 0), (2, "reshape", 3 << 10), (1, "widen", 40), (3, "restyle", 0), (4, "reshape", -(2 << 10)), (0, "delete", 0)] {
        let (edge_before, water_before) = look(&s);
        let out = hook(&r, &mut s, id, k, edit, by).unwrap();
        crate::schedule::until_idle_pub(&mut s);
        let (edge_after, water_after) = look(&s);
        // What is drawn is the fresh derivation of the edited stack, inside the areas as outside.
        let now = painted(&s, id);
        let (styles, _) = fantasymapcraft_region::edge_styles(&now, |b| pack.brush(b.id.as_str()).filter(|r| r.version == b.version)).unwrap();
        let fresh = fantasymapcraft_region::derive(
            &now.outline,
            &styles,
            fantasymapcraft_region::Lod::FULL,
            &limits,
            &fantasymapcraft_region::EdgeBudget::default(),
            None,
        )
        .unwrap();
        assert!(edge_after.rings().eq(fresh.rings()) && edge_after.cache == fresh.cache, "{edit} {k}: the look is not the fresh edge");
        let reported: Vec<GridRect> = out.value["changed"].as_array().unwrap().iter().map(rect).collect();
        assert!(!reported.is_empty(), "{edit} {k}: no changed area reported");
        let Some(areas) = edge_after.changed_in(&edge_before, &reported).unwrap() else {
            exception += 1;
            continue;
        };
        let reach = water_before.style.reach();
        let grown: Vec<GridRect> = areas.iter().map(|a| grow(*a, reach)).collect();
        let outside = |edges: Vec<(GridPoint, GridPoint)>, areas: &[GridRect]| {
            let mut v: Vec<_> = edges.into_iter().filter(|(a, b)| !areas.iter().any(|r| r.intersects(&GridRect::new(*a, *b)))).collect();
            v.sort();
            v
        };
        let detailed = |d: &fantasymapcraft_region::Detailed| d.rings().flat_map(|r| r.edges().collect::<Vec<_>>()).collect::<Vec<_>>();
        let line = |m: &fantasymapcraft_geom::MultiPolygon| m.rings().flat_map(|r| r.edges().collect::<Vec<_>>()).collect::<Vec<_>>();
        assert!(!outside(detailed(&edge_before), &areas).is_empty(), "{edit} {k}: no edge outside the areas to compare");
        assert_eq!(outside(detailed(&edge_before), &areas), outside(detailed(&edge_after), &areas), "{edit} {k}: the edge outside");
        assert_eq!(outside(line(&water_before.line), &grown), outside(line(&water_after.line), &grown), "{edit} {k}: the water line outside");
        checked += 1;
    }
    assert!(checked >= 4, "{checked} checked, {exception} under the stated exception");
}

/// The deep-edit commands refuse, before any work and changing nothing: a lock on the land's
/// layer (D54) at admission, before a replay is queued, and hostile values by name (ids of 0, a stroke the object does not hold, a restyle
/// with nothing to change or overrides out of range, a polygon fill restyled or reshaped, a reshape
/// with neither or both of an input and an offset or an offset past the widest map); the queries'
/// hostile values too.
#[test]
fn the_deep_edit_commands_refuse_locks_and_hostile_values_before_any_work() {
    let r = hook_registry();
    let mut s = dev_session();
    let id = crossing_strokes(&r, &mut s);
    let square = s.map().unwrap().layer(fantasymapcraft_doc::CoreKind::WorldLand).unwrap().nodes[0].objects()[0];
    let fill = painted(&s, square).entries[0].id().raw();
    let stroke = painted(&s, id).entries[1].id().raw();
    let (o, q) = (id.raw(), square.raw());
    let hash = s.map().unwrap().semantic_hash().to_string();
    let cases: Vec<(&str, Value, &str)> = vec![
        ("stroke.delete", json!({ "object": 0, "stroke": stroke }), "object"),
        ("stroke.delete", json!({ "object": o, "stroke": 0 }), "stroke"),
        ("stroke.delete", json!({ "object": o, "stroke": fill }), "stroke"),
        ("stroke.restyle", json!({ "object": o, "stroke": stroke }), "brush"),
        ("stroke.restyle", json!({ "object": o, "stroke": stroke, "size_scale": 1000.0 }), "size_scale"),
        ("stroke.restyle", json!({ "object": o, "stroke": stroke, "roughness": -0.5 }), "roughness"),
        (
            "brush.stroke",
            json!({
                "brush": { "id": "solid-rough", "version": 1 }, "mode": "add", "new": { "kind": "mark_group", "core": "world.terrain" }, "roughness": 2.0,
                "input": { "device": "mouse", "samples": [{ "t_ms": 0, "x": 1, "y": 1, "scale": 0.5 }] },
            }),
            "roughness",
        ),
        ("stroke.restyle", json!({ "object": o, "stroke": stroke, "brush": { "id": "Not A Brush", "version": 1 } }), "brush.id"),
        ("stroke.restyle", json!({ "object": o, "stroke": stroke, "brush": { "id": "solid-rough", "version": 1 } }), "brush"),
        ("stroke.restyle", json!({ "object": q, "stroke": fill, "seed": 3 }), "stroke"),
        ("stroke.reshape", json!({ "object": q, "stroke": fill, "offset": [1.0, 0.0] }), "stroke"),
        ("stroke.reshape", json!({ "object": o, "stroke": stroke }), "input"),
        (
            "stroke.reshape",
            json!({ "object": o, "stroke": stroke, "offset": [1.0, 0.0], "input": { "device": "mouse", "samples": [{ "t_ms": 0, "x": 1, "y": 1, "scale": 0.5 }] } }),
            "input",
        ),
        ("stroke.reshape", json!({ "object": o, "stroke": stroke, "offset": [1.0e9, 0.0] }), "offset"),
        ("stroke.at", json!({ "x": 1.0, "y": 1.0, "reach": 0.0 }), "reach"),
        ("edge.at", json!({ "x": 1.0, "y": 1.0, "object": 0 }), "object"),
        ("painted.budget", json!({ "object": 0 }), "object"),
    ];
    for (name, params, field) in cases {
        let refused = call(&r, &mut s, name, params.clone()).expect_err(&format!("{name} {params} was accepted"));
        let said = fantasymapcraft_base::Explain::message(&refused).english();
        assert!(said.contains(&format!("`{field}`")), "{name} {params}: refused without naming `{field}`: {said}");
    }
    // A lock on the land's layer refuses every deep edit, naming it.
    call(&r, &mut s, "layer.set_locked", json!({ "core": "world.land", "on": true })).unwrap();
    let locked = hash_now(&s);
    for (name, params) in [
        ("stroke.delete", json!({ "object": o, "stroke": stroke })),
        ("stroke.restyle", json!({ "object": o, "stroke": stroke, "seed": 3 })),
        ("stroke.reshape", json!({ "object": o, "stroke": stroke, "offset": [1.0, 0.0] })),
    ] {
        // Refused at admission, before its replay is even queued.
        let (authority, go) = (Authority::without_files(Caller::Ui), CancelToken::new());
        let call_with = fantasymapcraft_engine::Call { invocation: None, authority: &authority, cancel: &go, progress: &fantasymapcraft_derive::NoProgress };
        let refused = r.admit(&mut s, name, params, &call_with).err().unwrap_or_else(|| panic!("{name} on a locked layer was admitted"));
        assert!(fantasymapcraft_base::Explain::message(&refused).english().contains("locked"), "{name}: {refused:?}");
    }
    assert_eq!(hash_now(&s), locked);
    call(&r, &mut s, "layer.set_locked", json!({ "core": "world.land", "on": false })).unwrap();
    assert_eq!(hash_now(&s), hash, "the refusals changed nothing");
    call(&r, &mut s, "stroke.delete", json!({ "object": o, "stroke": stroke })).unwrap();
}

fn hash_now(s: &Session) -> String {
    s.map().unwrap().semantic_hash().to_string()
}

/// `stroke.at` names the stroke that owns the coast at a point (its place in the stack and the
/// strokes above it, its segment), as the stored outline's spans say; `edge.at` the edge there,
/// its ends and its owner's edge style; both find nothing far from the coast; `painted.budget`
/// counts the stack against its limits.
#[test]
fn the_coast_queries_name_what_owns_the_coast_and_how_full_the_stack_is() {
    let r = hook_registry();
    let mut s = dev_session();
    let id = crossing_strokes(&r, &mut s);
    let p = painted(&s, id);
    // A point on an edge of the stored coast, inside its first span's piece.
    let ring = p.outline.rings().next().unwrap();
    let (a, b, spans) = ring.edge_spans().find(|(a, b, sp)| sp.len() == 1 && a.x.abs_diff(b.x) + a.y.abs_diff(b.y) > 2048).unwrap();
    let span = spans[0];
    let (mx, my) = ((a.x + b.x) as f64 / 2048.0, (a.y + b.y) as f64 / 2048.0);
    let fantasymapcraft_brush_model::Owner::Entry(owner) = span.interval.owner else { panic!("a base run") };
    let at = call(&r, &mut s, "stroke.at", json!({ "x": mx, "y": my, "object": id.raw() })).unwrap().value;
    assert_eq!(at["stroke"], json!(owner.raw()), "{at}");
    let k = p.entries.iter().position(|e| e.id() == owner).unwrap();
    assert_eq!((at["index"].as_u64(), at["above"].as_u64()), (Some(k as u64), Some((p.entries.len() - 1 - k) as u64)));
    assert_eq!(at["segment"], json!(span.interval.segment));
    assert!(at["distance"].as_f64().unwrap() < 0.01);
    let edge = call(&r, &mut s, "edge.at", json!({ "x": mx, "y": my })).unwrap().value;
    let end = |g: fantasymapcraft_geom::GridPoint| json!([g.x as f64 / 1024.0, g.y as f64 / 1024.0]);
    assert_eq!((&edge["from"], &edge["to"], &edge["owner"]["stroke"]), (&end(a), &end(b), &json!(owner.raw())), "{edge}");
    assert!(edge["style"]["amplitude"].as_f64().unwrap() > 0.0, "{edge}");
    for name in ["stroke.at", "edge.at"] {
        assert_eq!(call(&r, &mut s, name, json!({ "x": -900.0, "y": -900.0 })).unwrap().value["found"], json!(false), "{name} far away");
    }
    let budget = call(&r, &mut s, "painted.budget", json!({ "object": id.raw() })).unwrap().value;
    assert_eq!(budget["strokes"], json!(p.entries.len()));
    assert!(budget["strokes"].as_u64() < budget["max_strokes"].as_u64() && budget["past_depth_warning"] == json!(false), "{budget}");
    assert_eq!(budget["vertices"], json!(p.outline.vertex_count()));
}

/// A deep edit's replay working memory is reserved against the room before the scheduler runs it,
/// as a sealed stroke's is (P1b-T3): past a room too small for the outline it folds, it waits,
/// pending, and nothing commits; with room again the workers replay it and it commits, the stack
/// rebuilt.
#[test]
fn a_deep_edits_replay_is_reserved_against_the_room_before_it_runs() {
    use fantasymapcraft_engine::{Admission, Call, MemoryLimits, Settled, WorkBudget};
    let r = hook_registry();
    let mut s = dev_session();
    let id = crossing_strokes(&r, &mut s);
    let roomy = s.memory_limits();
    let stroke = painted(&s, id).entries[1].id().raw();
    let (authority, go) = (Authority::without_files(Caller::Ui), CancelToken::new());
    let call_with = Call { invocation: None, authority: &authority, cancel: &go, progress: &fantasymapcraft_derive::NoProgress };
    let Admission::Pending { admitted, .. } = r.admit(&mut s, "stroke.delete", json!({ "object": id.raw(), "stroke": stroke }), &call_with).unwrap() else {
        panic!("not pending")
    };
    // Room for what the scheduler holds (no look is derived yet: the edit's own inputs) and a few
    // KiB more, not for the replay.
    s.set_memory_limits(MemoryLimits { derived_cap: s.scheduler_charge() + (8 << 10), ..roomy }).unwrap();
    let report = s.work(&crate::schedule::Threads3, WorkBudget::default()).unwrap();
    assert_eq!(report.ran[1], 0, "no replay starts past the room");
    assert!(s.edit_progress(admitted.tx).is_some() && s.commit_ready().is_empty(), "it waits, and nothing commits");
    s.set_memory_limits(roomy).unwrap();
    s.work(&crate::schedule::Threads3, WorkBudget::default()).unwrap();
    let committed: Vec<_> = s.commit_ready().iter().map(Settled::tx).collect();
    assert_eq!(committed, vec![admitted.tx]);
    let after = painted(&s, id);
    assert!(after.outline == rebuilt(&s, &after) && !after.entries.iter().any(|e| e.id().raw() == stroke));
}

/// A deep edit's replay holds only for the object it read: when what lies beneath it changes (an
/// earlier pending stroke withdrawn), it is replayed again over the object as it now stands, never
/// staged from its old result.
#[test]
fn a_deep_edit_is_replayed_again_when_the_object_beneath_it_changes() {
    use fantasymapcraft_engine::{Admission, Call, WorkBudget};
    let r = hook_registry();
    let mut s = dev_session();
    let id = crossing_strokes(&r, &mut s);
    let (authority, go) = (Authority::without_files(Caller::Ui), CancelToken::new());
    let call_with = Call { invocation: None, authority: &authority, cancel: &go, progress: &fantasymapcraft_derive::NoProgress };
    let admit = |s: &mut Session, name: &str, params: Value| match r.admit(s, name, params, &call_with).unwrap() {
        Admission::Pending { admitted, .. } => admitted.tx,
        Admission::Done(o) => panic!("not pending: {:?}", o.value),
    };
    let earlier = admit(&mut s, "brush.stroke", land_line(Some(id), "add", (310.0, 290.0), (1.0, 1.0), 40));
    let stroke = painted(&s, id).entries[1].id().raw();
    let deep = admit(&mut s, "stroke.reshape", json!({ "object": id.raw(), "stroke": stroke, "offset": [2.0, 0.0] }));
    s.work(&crate::schedule::Threads3, WorkBudget::default()).unwrap();
    assert!(s.edit_progress(deep).is_none(), "replayed over the view with the earlier stroke");
    s.withdraw(earlier).unwrap();
    assert!(s.edit_progress(deep).is_some(), "the object beneath it changed: it waits to be replayed again");
    s.settle();
    let after = painted(&s, id);
    assert_eq!(after.entries.len(), 7, "the withdrawn stroke's entry is not in the stack");
    assert!(after.outline == rebuilt(&s, &after), "the stack rebuilt over the object as it stands");
}

/// Review of T3, P2: a deep edit keeps the progress its admission made and its admitting call's
/// cancel token through every staging after. Behind an earlier pending stroke that is withdrawn,
/// the edit is staged again (a rebase, with a token of its own) and replayed again; Cancel through
/// either original handle (the progress, the call's token) still reaches that replay and withdraws
/// the edit. A restyle that keeps the body, which replays nothing, is withdrawn too when its call
/// is cancelled.
#[test]
fn cancel_reaches_a_deep_edit_through_each_original_handle_after_it_rebases() {
    use fantasymapcraft_engine::{Admission, Call, TxState, WorkBudget};
    let r = hook_registry();
    let authority = Authority::without_files(Caller::Ui);
    let admit = |s: &mut Session, name: &str, params: Value, token: &CancelToken| {
        let call = Call { invocation: None, authority: &authority, cancel: token, progress: &fantasymapcraft_derive::NoProgress };
        match r.admit(s, name, params, &call).unwrap() {
            Admission::Pending { admitted, .. } => admitted.tx,
            Admission::Done(o) => panic!("not pending: {:?}", o.value),
        }
    };
    for via in ["progress", "token"] {
        let mut s = dev_session();
        let id = crossing_strokes(&r, &mut s);
        let hash = s.map().unwrap().semantic_hash().to_string();
        let earlier = admit(&mut s, "brush.stroke", land_line(Some(id), "add", (310.0, 290.0), (1.0, 1.0), 40), &CancelToken::new());
        let stroke = painted(&s, id).entries[1].id().raw();
        let token = CancelToken::new();
        let deep = admit(&mut s, "stroke.reshape", json!({ "object": id.raw(), "stroke": stroke, "offset": [2.0, 0.0] }), &token);
        let handle = s.edit_progress(deep).unwrap();
        s.withdraw(earlier).unwrap();
        let now = s.edit_progress(deep).expect("rebased, it waits for a new replay");
        assert!(std::sync::Arc::ptr_eq(&now, &handle), "{via}: the rebase made another progress");
        match via {
            "progress" => handle.cancel(),
            _ => token.cancel(),
        }
        s.work(&crate::schedule::Threads3, WorkBudget::default()).unwrap();
        s.settle();
        assert_eq!(s.state(deep), Some(TxState::Cancelled), "{via}: the cancelled edit was not withdrawn");
        assert_eq!(s.map().unwrap().semantic_hash().to_string(), hash, "{via}: Cancel changed the map");
    }
    // A restyle that keeps the body: cancelled through its call, withdrawn.
    let mut s = dev_session();
    let id = crossing_strokes(&r, &mut s);
    let hash = s.map().unwrap().semantic_hash().to_string();
    let stroke = painted(&s, id).entries[2].id().raw();
    let token = CancelToken::new();
    let restyle = admit(&mut s, "stroke.restyle", json!({ "object": id.raw(), "stroke": stroke, "seed": 77 }), &token);
    token.cancel();
    s.settle();
    assert_eq!(s.state(restyle), Some(TxState::Cancelled));
    assert_eq!(s.map().unwrap().semantic_hash().to_string(), hash);
    // Cancelled after its replay is in and published, staged again behind a withdrawn stroke that
    // left its object as it was (another object's): the result still holds, and is not published
    // as a success.
    for via in ["progress", "token"] {
        let mut s = dev_session();
        let id = crossing_strokes(&r, &mut s);
        let hash = s.map().unwrap().semantic_hash().to_string();
        let stroke = painted(&s, id).entries[1].id().raw();
        let token = CancelToken::new();
        let earlier = admit(&mut s, "brush.stroke", land_line(None, "add", (900.0, 900.0), (1.0, 0.0), 20), &CancelToken::new());
        let deep = admit(&mut s, "stroke.reshape", json!({ "object": id.raw(), "stroke": stroke, "offset": [2.0, 0.0] }), &token);
        let handle = s.edit_progress(deep).unwrap();
        s.work(&crate::schedule::Threads3, WorkBudget::default()).unwrap();
        match via {
            "progress" => handle.cancel(),
            _ => token.cancel(),
        }
        s.withdraw(earlier).unwrap();
        s.settle();
        assert_eq!(s.state(deep), Some(TxState::Cancelled), "{via}: cancelled after its replay, still committed");
        assert_eq!(s.map().unwrap().semantic_hash().to_string(), hash, "{via}: Cancel changed the map");
    }
}

/// Review of T3, P2: a deep edit's replay is charged as it goes (the bodies it makes, the outlines
/// its steps make and the checkpoints it keeps) against what it was reserved, and stops with a
/// refusal that says so, changing nothing, before it passes it. On a stack erased at its top (many
/// strokes added, then a fill taking all of them away), the final outline is empty while the
/// replay's intermediate geometry is large: the measured peak is far above the final outline's
/// bytes, and within the reservation; the same replay given less than it holds is refused.
#[test]
fn a_deep_edits_replay_is_charged_as_it_goes_and_refused_past_its_reservation() {
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Mode, PolygonEntry};
    use fantasymapcraft_geom::{BooleanBudget, GridPoint, MultiPolygon};
    let r = hook_registry();
    let mut s = dev_session();
    let id = crossing_strokes(&r, &mut s);
    for k in 0..16 {
        let y = 240.0 + 12.0 * k as f64;
        call(&r, &mut s, "brush.stroke", land_line(Some(id), "add", (240.0, y), (1.5, 0.3), 120)).unwrap();
    }
    // The eraser on top, as a polygon fill that takes all of it away; the stack loaded so.
    let mut p = painted(&s, id);
    let limits = s.map().unwrap().meta().limits;
    let ring = [(0, 0), (900, 0), (900, 900), (0, 900)].map(|(x, y)| GridPoint::new(x << 10, y << 10)).to_vec();
    let body = MultiPolygon::from_loops(&[ring], &limits, &BooleanBudget::default()).unwrap();
    let eraser = fantasymapcraft_base::ObjectId::from_raw(900_000).unwrap();
    let fill = Entry::polygon(PolygonEntry {
        id: eraser,
        brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
        seed: fantasymapcraft_base::Seed(1),
        mode: Mode::Remove,
        body,
        tips: None,
    })
    .unwrap();
    p.outline = apply_entry(&p.outline, &fill, None, Mu(0.5), &limits).unwrap().outline;
    p.entries.push(fill);
    assert_eq!(p.outline.vertex_count(), 0, "the eraser takes it all away");
    let map = s.map().unwrap().clone();
    let object = map.object(id).unwrap();
    let content = ObjectContent::new(object.name(), Payload::Painted { kind: fantasymapcraft_doc::PaintedKind::Region, painted: p.clone() });
    let map = map.with_object(id, content, &mut fantasymapcraft_doc::Bookkeeping::default()).unwrap();
    let mut s = Session::with_map(map, Some(development(MapKind::World).unwrap())).unwrap().with_packs([crate::test_pack(), development_pack().unwrap()]);
    let final_bytes = {
        let mut total = 0u64;
        p.outline.visit_nodes(&mut |n| {
            total += n.bytes();
            fantasymapcraft_brush_model::outline::NodeVisit::Descend
        });
        total
    };
    let hash = s.map().unwrap().semantic_hash().to_string();
    let first = p.entries[1].id().raw();
    // It runs (#271b: an estimate is never why an edit is refused), within its reservation.
    let out = call(&r, &mut s, "stroke.reshape", json!({ "object": id.raw(), "stroke": first, "offset": [1.0, 0.0] })).unwrap();
    let (peak, reserved) = (out.value["peak_bytes"].as_u64().unwrap(), out.value["reserved_bytes"].as_u64().unwrap());
    assert!(peak <= reserved, "the replay held {peak} bytes past its reservation of {reserved}");
    assert_ne!(s.map().unwrap().semantic_hash().to_string(), hash, "the edit changed the map");
    // The same replay, given less than its peak: refused before it passes it, nothing changed,
    // the caller's checkpoints as they were.
    let packs = s.packs().to_vec();
    let recipes = |b: &fantasymapcraft_brush_model::BrushRef| brush_recipe(&packs, &[], b);
    let open = EntryContext { recipes: &recipes, min_feature: Mu(0.5), limits, max_bytes: u64::MAX, bounds: 0 };
    let go = CancelToken::new();
    let mut set = fantasymapcraft_region::Checkpoints::new(&Outline::empty());
    let mut made = set.clone();
    let peak = edit_entry(&p, 1, moved(&p, 1, 1024), &open, &mut made, &mut Work::new(Budget::default(), &go, &fantasymapcraft_derive::NoProgress))
        .unwrap()
        .peak_bytes;
    // Counted with no bound set aside (`bounds: 0`): what the intermediate geometry held.
    assert!(peak > 20 * final_bytes.max(1024), "the replay's peak {peak} against the final outline's {final_bytes}");
    // What it must have held at its last step: the bodies it made, and the checkpoints its replay
    // kept (from the base: every node of theirs its own), each node once.
    let bodies: u64 = p.entries.iter().map(|e| fantasymapcraft_engine::entry_body(e, &open).unwrap().0.heap_bytes().unwrap()).sum::<u64>()
        + fantasymapcraft_engine::entry_body(
            &match moved(&p, 1, 1024) {
                EntryEdit::Replace(e) => e,
                EntryEdit::Delete => panic!("a replacement"),
            },
            &open,
        )
        .unwrap()
        .0
        .heap_bytes()
        .unwrap();
    let mut seen = std::collections::BTreeSet::new();
    let mut kept = 0u64;
    for o in made.outlines() {
        o.visit_nodes(&mut |n| {
            if !seen.insert(n.addr()) {
                return fantasymapcraft_brush_model::outline::NodeVisit::Skip;
            }
            kept += n.bytes();
            fantasymapcraft_brush_model::outline::NodeVisit::Descend
        });
    }
    assert!(peak >= bodies + kept, "the peak {peak} misses what the replay held: {bodies} of bodies, {kept} of checkpoints");
    // Room for the bodies and less than what the replay then holds.
    let tight = EntryContext { max_bytes: bodies + (peak - bodies) / 2, ..open };
    let before = snapshot(&set);
    let refused = edit_entry(&p, 1, moved(&p, 1, 1024), &tight, &mut set, &mut Work::new(Budget::default(), &go, &fantasymapcraft_derive::NoProgress));
    let Err(ToolError::Failed(said)) = refused else { panic!("not refused for its memory: {refused:?}") };
    assert!(said.english().contains("working memory"), "{}", said.english());
    assert_eq!(snapshot(&set), before);
}

/// A seeded generator of land bodies: rectangles and triangles within `±span` map units, half on a
/// 50-unit grid (as `region`'s replay tests make them).
struct Bodies(u64);

impl Bodies {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo) as u64) as i64
    }

    fn body(&mut self, span: i64) -> fantasymapcraft_geom::MultiPolygon {
        use fantasymapcraft_geom::{BooleanBudget, GridPoint, MultiPolygon};
        let q = 1024;
        loop {
            let snap = self.next().is_multiple_of(2);
            let point = |rng: &mut Bodies| {
                let (x, y) = (rng.range(-span * q, span * q), rng.range(-span * q, span * q));
                if snap { (x / (50 * q) * 50 * q, y / (50 * q) * 50 * q) } else { (x, y) }
            };
            let pts: Vec<(i64, i64)> = if self.next().is_multiple_of(2) {
                let (x, y) = point(self);
                let (w, h) = (50 * q * self.range(1, 4), 50 * q * self.range(1, 4));
                vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
            } else {
                vec![point(self), point(self), point(self)]
            };
            let ring: Vec<GridPoint> = pts.into_iter().map(|(x, y)| GridPoint::new(x, y)).collect();
            if let Ok(m) = MultiPolygon::from_loops(&[ring], &fantasymapcraft_base::Limits::default(), &BooleanBudget::default())
                && !m.is_empty()
            {
                return m;
            }
        }
    }
}

/// Review of T3, P3: deep edits through the commands on stacks whose replays shift coast far from
/// the edited body (seeded stacks of rectangles and triangles over ±600 map units, a third taken
/// away). The command reports every area apart; outside them nothing drawn changes, and in each,
/// the far ones included, the look is the fresh one, so an area left out of the report would leave
/// coast drawn as before where it changed.
#[test]
fn a_deep_edit_through_the_commands_reports_far_areas_and_redraws_them() {
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Mode, PolygonEntry};
    use fantasymapcraft_doc::{Bookkeeping, CoreKind};
    use fantasymapcraft_engine::Drawing;
    use fantasymapcraft_geom::GridPoint;
    let r = hook_registry();
    let pack = development_pack().unwrap();
    let rect = |v: &Value| {
        let q = |k: &str| (v[k].as_f64().unwrap() * 1024.0).round() as i64;
        GridRect::new(GridPoint::new(q("x0"), q("y0")), GridPoint::new(q("x1"), q("y1")))
    };
    let (mut checked, mut far) = (0, 0);
    for seed in 0..3u64 {
        let mut rng = Bodies(seed + 77);
        let mut bk = Bookkeeping::default();
        let map = crate::new_map(MapKind::World, &mut bk);
        let limits = map.meta().limits;
        let mut entries = Vec::new();
        let mut outline = Outline::empty();
        for _ in 0..18 {
            let id = bk.ids.allocate().unwrap();
            let mode = if rng.next().is_multiple_of(3) { Mode::Remove } else { Mode::Add };
            let fill = Entry::polygon(PolygonEntry {
                id,
                brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
                seed: Seed(1),
                mode,
                body: rng.body(600),
                tips: None,
            })
            .unwrap();
            let Ok(applied) = apply_entry(&outline, &fill, None, Mu(0.5), &limits) else { continue };
            outline = applied.outline;
            entries.push(fill);
        }
        let painted = Painted { base: None, entries, outline };
        let content = ObjectContent::new("Islands", Payload::Painted { kind: fantasymapcraft_doc::PaintedKind::Region, painted: painted.clone() });
        let (map, id) = crate::add(&map, CoreKind::WorldLand, content, &mut bk);
        let base = Session::with_map(map, Some(development(MapKind::World).unwrap())).unwrap().with_packs([crate::test_pack(), development_pack().unwrap()]);
        for (k, entry) in painted.entries.iter().enumerate().take(painted.entries.len().saturating_sub(1)) {
            let mut s = base.clone();
            crate::schedule::until_idle_pub(&mut s);
            let Drawing::Region { detailed: before, .. } = s.look_of(id).unwrap().drawing.clone() else { panic!("not land") };
            let stroke = entry.id().raw();
            let Ok(out) = call(&r, &mut s, "stroke.delete", json!({ "object": id.raw(), "stroke": stroke })) else { continue };
            crate::schedule::until_idle_pub(&mut s);
            let Drawing::Region { detailed: after, .. } = s.look_of(id).unwrap().drawing.clone() else { panic!("not land") };
            let now = crate::edit::painted(&s, id);
            let (styles, _) = fantasymapcraft_region::edge_styles(&now, |b| pack.brush(b.id.as_str()).filter(|r| r.version == b.version)).unwrap();
            let fresh = fantasymapcraft_region::derive(
                &now.outline,
                &styles,
                fantasymapcraft_region::Lod::FULL,
                &limits,
                &fantasymapcraft_region::EdgeBudget::default(),
                None,
            )
            .unwrap();
            assert!(after.rings().eq(fresh.rings()), "seed {seed}, entry {k}: the look is not the fresh edge");
            let reported: Vec<GridRect> = out.value["changed"].as_array().unwrap().iter().map(rect).collect();
            let Some(areas) = after.changed_in(&before, &reported).unwrap() else { continue };
            let outside = |d: &fantasymapcraft_region::Detailed, areas: &[GridRect]| {
                let mut v: Vec<_> = d
                    .rings()
                    .flat_map(|r| r.edges().collect::<Vec<_>>())
                    .filter(|(a, b)| !areas.iter().any(|x| x.intersects(&GridRect::new(*a, *b))))
                    .collect();
                v.sort();
                v
            };
            assert_eq!(outside(&before, &areas), outside(&after, &areas), "seed {seed}, entry {k}: drawn coast changed outside the reported areas");
            // Coast drawn otherwise beyond the first area: what only the other areas cover.
            far += usize::from(areas.len() > 1 && outside(&before, &areas[..1]) != outside(&after, &areas[..1]));
            checked += 1;
        }
    }
    assert!(checked > 20 && far > 0, "{checked} deep edits checked, {far} with coast changed past the first area");
}

/// D146 PR 3 (F9, #299): a deep edit makes only the bodies its replay applies, the entries keyed by
/// what their bodies are made from instead. On a stack of 19 strokes whose appends fed the
/// checkpoints: a restyle that keeps the body makes two (the entry's old body and its new one),
/// and keeps the checkpoints above it usable (keyed by the restyled stack); a delete near the top
/// starts from one of them, above the restyled entry, and makes the bodies of the entries it
/// replays and the deleted one's.
#[test]
fn a_deep_edit_makes_only_the_bodies_it_replays() {
    let r = hook_registry();
    let mut s = dev_session();
    let id = crossing_strokes(&r, &mut s);
    // The coast's first deep edit replays from the base and starts the checkpoints; the strokes
    // after it feed them.
    hook(&r, &mut s, id, 1, "reshape", 1 << 10).unwrap();
    for i in 0..12 {
        let (x, y) = (290.0 + 6.0 * i as f64, 270.0 + 5.0 * (i % 4) as f64);
        let mode = if i % 3 == 2 { "remove" } else { "add" };
        call(&r, &mut s, "brush.stroke", land_line(Some(id), mode, (x, y), (1.2, 0.7), 30)).unwrap();
    }
    let n = painted(&s, id).entries.len();
    assert_eq!(n, 19);
    let k = n - 10;
    let kept = hook(&r, &mut s, id, k, "restyle", 1).unwrap().value;
    assert_eq!(kept["replayed"], json!(false), "the seed keeps the body: {kept}");
    assert_eq!(kept["bodies"], json!(2), "a restyle that keeps the body makes the old body and the new one: {kept}");
    let deleted = hook(&r, &mut s, id, n - 4, "delete", 0).unwrap().value;
    let (from, steps, bodies) = (deleted["from"].as_u64().unwrap(), deleted["steps"].as_u64().unwrap(), deleted["bodies"].as_u64().unwrap());
    assert!(from > k as u64, "the delete started from a checkpoint above the restyled entry: {deleted}");
    assert!(bodies <= steps + 1 && bodies < n as u64, "made {bodies} bodies for {steps} steps of {n} entries: {deleted}");
    let after = painted(&s, id);
    assert!(after.outline == rebuilt(&s, &after), "the stack rebuilt");
}

/// D146 PR 3: a checkpoint is used only under the key of what its stack's bodies are made from.
/// Keyed by another brush recipe, another smallest feature, other limits, or another entry's
/// content (a body-changing restyle, and its undo), the edit starts lower, from the base or below
/// the changed entry, and gives the fold of its stack made afresh in its own context.
#[test]
fn a_checkpoint_keyed_by_another_recipe_or_entry_content_is_not_used() {
    use fantasymapcraft_brush_model::BrushRef;
    use fantasymapcraft_brush_model::recipe::{Length, Recipe};
    use fantasymapcraft_region::{RegionBudget, stack_apply};
    let r = hook_registry();
    let mut s = dev_session();
    let id = crossing_strokes(&r, &mut s);
    let p = painted(&s, id);
    let n = p.entries.len();
    let packs = s.packs().to_vec();
    let recipes = |b: &BrushRef| brush_recipe(&packs, &[], b);
    let map = s.map().unwrap();
    let (limits, min_feature) = (map.meta().limits, Mu(map.meta().min_feature_mu));
    let cx = EntryContext { recipes: &recipes, min_feature, limits, max_bytes: u64::MAX, bounds: 0 };
    let go = CancelToken::new();
    let work = || Work::new(Budget::default(), &go, &fantasymapcraft_derive::NoProgress);
    // The fold of `entries` made afresh with `cx`'s bodies.
    let fold = |entries: &[Entry], cx: &EntryContext<'_, '_>| {
        entries.iter().fold(Outline::empty(), |o, e| {
            let (body, budget): (_, RegionBudget) = fantasymapcraft_engine::entry_body(e, cx).unwrap();
            stack_apply(&o, &body, e.mode(), e.id(), &cx.limits, &budget).unwrap().outline
        })
    };
    let delete = |p: &Painted, k: usize, cx: &EntryContext<'_, '_>, set: &mut fantasymapcraft_region::Checkpoints| {
        let done = edit_entry(p, k, EntryEdit::Delete, cx, set, &mut work()).unwrap();
        let mut entries = p.entries.clone();
        entries.remove(k);
        assert!(done.painted.outline == fold(&entries, cx), "the edit is the fold of its stack made afresh");
        done.work.from
    };
    let set = folded(&p, &cx);
    // In the context the checkpoints were made in: from the highest at or below the entry.
    let k = n - 2;
    assert!(delete(&p, k, &cx, &mut set.clone()) > 1, "the checkpoints are used in their own context");
    // Another recipe for the brush (a larger nib), with the entries as they were.
    let EntryContent::Ribbon(first) = &*p.entries[0] else { panic!("not a ribbon") };
    let mut wider: Recipe = brush_recipe(&packs, &[], &first.brush).unwrap().clone();
    wider.body.size = match wider.body.size {
        Length::Px(v) => Length::Px(v * 1.25),
        Length::MapUnits(v) => Length::MapUnits(v * 1.25),
    };
    let other = |b: &BrushRef| brush_recipe(&packs, &[], b).map(|found| if found.id == wider.id { &wider } else { found });
    let recipe_cx = EntryContext { recipes: &other, ..cx };
    assert_eq!(delete(&p, k, &recipe_cx, &mut set.clone()), 0, "keyed by another recipe");
    // Another smallest feature, and other limits.
    let feature_cx = EntryContext { min_feature: Mu(min_feature.0 * 2.0), ..cx };
    assert_eq!(delete(&p, k, &feature_cx, &mut set.clone()), 0, "keyed by another smallest feature");
    let limits_cx = EntryContext { limits: limits.with_max_extent_mu(limits.max_extent_mu() / 2).unwrap(), ..cx };
    assert_eq!(delete(&p, k, &limits_cx, &mut set.clone()), 0, "keyed by other limits");
    // Another entry's content: entry 2 widened (a restyle that changes its body), then its undo
    // with the checkpoints the restyled stack left.
    let EntryContent::Ribbon(mut widened) = p.entries[2].to_content() else { panic!("not a ribbon") };
    widened.overrides.size_scale = Some(widened.overrides.size_scale.unwrap_or(1.0) * 1.4);
    let mut restyled = p.clone();
    restyled.entries[2] = Entry::ribbon(widened).unwrap();
    let mut after = set.clone();
    assert!(delete(&restyled, k, &cx, &mut after) <= 2, "the restyled entry's checkpoints were used");
    assert!(delete(&p, k, &cx, &mut after) <= 2, "after the undo, the restyled stack's checkpoints were used");
}
