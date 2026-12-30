//! Dependents (R5 AD1a): what re-arranges itself as an edit commits, in its undo step, planned
//! once per transaction, within its ids, work and size, with later views rebased on it. The
//! dependents here are the test's [`Followers`]; `tools` has the adaptive fills.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use fantasymapcraft_doc::Map;
use fantasymapcraft_engine::{DEPENDENT_IDS, EDIT_LIMIT, Session, Settled};
use serde_json::json;

use crate::{Followers, admit, call, followed, following_session, registry};

/// A square of land at `x` map units, as `land.fill_polygon` takes it.
fn land(x: f64) -> serde_json::Value {
    json!({ "rings": [[[x, 600.0], [x + 20.0, 600.0], [x + 20.0, 620.0], [x, 620.0]]] })
}

fn names(map: &Map, prefix: &str) -> usize {
    map.objects().iter().filter(|o| o.name().starts_with(prefix)).count()
}

fn follower_name(map: &Map) -> String {
    map.objects().iter().find(|o| o.name().starts_with("follower") || o.name() == "frozen").unwrap().name().to_owned()
}

fn hash(s: &Session) -> fantasymapcraft_doc::SemanticHash {
    s.map().unwrap().semantic_hash()
}

/// An edit and what its dependents wrote are one commit and one undo step; undo and redo never
/// plan again.
#[test]
fn dependents_commit_with_their_edit_as_one_undo_step() {
    let r = registry();
    let followers = Arc::new(Followers { spawn: 3, ..Followers::default() });
    let mut s = following_session(Arc::clone(&followers));
    let before = hash(&s);
    let out = call(&r, &mut s, "land.fill_polygon", land(600.0)).unwrap();
    assert_eq!(out.value["adapted"], json!([{ "follower": s.map().unwrap().objects().iter().find(|o| o.name().starts_with("follower")).unwrap().id().raw() }]));
    let map = s.map().unwrap();
    assert_eq!(follower_name(map), followed(map));
    assert_eq!(names(map, "spawned"), 3);
    let after = hash(&s);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before, "one undo step takes back the edit and its dependents");
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(hash(&s), after);
    assert_eq!(followers.plans.load(Ordering::SeqCst), 1, "undo and redo never plan");
    // An edit that changes nothing a dependent reads plans nothing.
    call(&r, &mut s, "layer.set_visible", json!({ "core": "world.water", "on": false })).unwrap();
    assert_eq!(followers.plans.load(Ordering::SeqCst), 1);
}

/// P2-1: a commit whose dependents wrote beside its staged result rebases the later pending
/// views, although it re-keyed no id: queries and later edits see what the dependents wrote.
#[test]
fn a_later_view_is_rebased_on_what_dependents_wrote_with_no_remap() {
    let r = registry();
    // Edits that take no provisional id (nor any id), so their commits re-key nothing; the
    // follower renames itself after every one.
    let mut s = following_session(Arc::new(Followers { always: true, tick: true, ..Followers::default() }));
    admit(&r, &mut s, "layer.set_visible", json!({ "core": "world.water", "on": false })).unwrap();
    admit(&r, &mut s, "layer.set_visible", json!({ "core": "world.names", "on": false })).unwrap();
    assert!(matches!(s.commit_next(), Some(Settled::Committed(c)) if c.outcome.value.get("adapted").is_some()));
    let (view, _) = s.view();
    assert_eq!(follower_name(view.unwrap()), "follower 1", "the newest view holds what the dependents wrote");
    assert!(s.settle().iter().all(|x| matches!(x, Settled::Committed(_))));
    assert_eq!(follower_name(s.map().unwrap()), "follower 2");
}

/// D117 (3): a dependent that does not fit is switched off and named; when even that does not
/// fit, the edit is refused by name and nothing is committed; a dependent that needs more ids
/// than the edit reserved is switched off; and what commits can always be undone.
#[test]
fn each_dependent_is_staged_or_switched_off_or_the_edit_is_refused() {
    let r = registry();
    // The least limit the edit alone fits.
    let fits = |limit: usize, followers: Followers| {
        let mut s = following_session(Arc::new(followers)).with_edit_limit(limit).unwrap();
        let out = call(&r, &mut s, "land.fill_polygon", land(600.0));
        (out, s)
    };
    let (mut lo, mut hi) = (1usize, EDIT_LIMIT);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let mut s = crate::world_session().0.with_edit_limit(mid).unwrap();
        if call(&r, &mut s, "land.fill_polygon", land(600.0)).is_ok() { hi = mid } else { lo = mid + 1 }
    }
    let alone = lo;
    // There, switching the follower off does not fit beside it: refused, nothing changed.
    let (out, s) = fits(alone, Followers { fail: true, ..Followers::default() });
    let e = out.unwrap_err().error;
    assert!(fantasymapcraft_base::Explain::message(&e).english().contains("too large to store together"), "{e:?}");
    assert_eq!(s.map().unwrap().objects().len(), following_session(Arc::default()).map().unwrap().objects().len(), "nothing committed");
    // With room for switching it off but not for its plan: switched off, named, the edit commits.
    let (out, mut s) = fits(alone + 4096, Followers { spawn: 200, ..Followers::default() });
    let out = out.unwrap();
    assert_eq!(out.value["not_adapted"][0]["reason"], json!("budget"), "{}", out.value);
    assert_eq!(follower_name(s.map().unwrap()), "frozen");
    let committed = hash(&s);
    call(&r, &mut s, "history.undo", json!({})).unwrap_or_else(|e| panic!("its undo fits: {e:?}"));
    assert_ne!(hash(&s), committed);
    // More ids than the edit reserved: switched off for its ids.
    let (out, s) = fits(EDIT_LIMIT, Followers { spawn: DEPENDENT_IDS + 1, ..Followers::default() });
    assert_eq!(out.unwrap().value["not_adapted"][0]["reason"], json!("ids"));
    assert_eq!(follower_name(s.map().unwrap()), "frozen");
    // Room enough: it follows.
    let (out, s) = fits(EDIT_LIMIT, Followers { spawn: 200, ..Followers::default() });
    assert!(out.unwrap().value.get("not_adapted").is_none());
    assert_eq!(names(s.map().unwrap(), "spawned"), 200);
}

/// The undo is charged as well as the forward edit: a dependent whose patches fit but whose
/// undo (restoring what it removed) would not is switched off, so the edit can always be undone.
#[test]
fn a_dependent_whose_undo_would_not_fit_is_switched_off() {
    let r = registry();
    let grow = Arc::new(Followers { spawn: 300, ..Followers::default() });
    let mut s = following_session(grow);
    call(&r, &mut s, "land.fill_polygon", land(600.0)).unwrap();
    let grown = s.map().unwrap().clone();
    let at = |limit: usize| {
        let mut s = Session::with_map(grown.clone(), None)
            .unwrap()
            .with_dependents(Arc::new(Followers { sweep: true, ..Followers::default() }))
            .with_edit_limit(limit)
            .unwrap();
        let out = call(&r, &mut s, "land.fill_polygon", land(700.0));
        (out, s)
    };
    // The least limit at which the sweep fits, forward and undo.
    let (mut lo, mut hi) = (1usize, EDIT_LIMIT);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        match at(mid).0 {
            Ok(o) if o.value.get("not_adapted").is_none() => hi = mid,
            _ => lo = mid + 1,
        }
    }
    let (out, mut s) = at(lo);
    assert_eq!(names(s.map().unwrap(), "spawned"), 0, "{}", out.unwrap().value);
    call(&r, &mut s, "history.undo", json!({})).unwrap_or_else(|e| panic!("its undo fits: {e:?}"));
    // Its forward patches are far smaller than its undo: well below that limit, they still fit,
    // but the undo does not, and the follower is switched off.
    let (out, s) = at(lo / 2);
    let out = out.unwrap();
    assert_eq!(out.value["not_adapted"][0]["reason"], json!("budget"), "{}", out.value);
    assert_eq!(names(s.map().unwrap(), "spawned"), 300);
}

/// The step charges an edit holding provisional ids at the widest its re-keyed ids can be
/// written, so the commit's re-keying (now, or after a rotation) never takes a group past what was
/// charged: at every limit, an edit whose dependents were planned to fit commits, or it is
/// switched off, or the edit is refused by the step, never by the write for its size.
#[test]
fn a_rekeyed_commit_never_passes_what_its_dependents_were_charged() {
    let r = registry();
    // A land polygon of 400 points: its entry's provisional id is written once per span.
    let ring: Vec<serde_json::Value> = (0..400)
        .map(|i| {
            let (side, t) = (i / 100, f64::from(i % 100) / 100.0);
            let (x, y) = match side {
                0 => (t, 0.0),
                1 => (1.0, t),
                2 => (1.0 - t, 1.0),
                _ => (0.0, 1.0 - t),
            };
            json!([600.0 + 40.0 * x + if i % 2 == 0 { 0.0 } else { 0.3 }, 600.0 + 40.0 * y])
        })
        .collect();
    let land = json!({ "rings": [ring] });
    for k in 0..8 {
        // Edits before it move its transaction and command ids, so its provisional and final ids
        // differ from case to case.
        let mut base = following_session(Arc::new(Followers::default()));
        for i in 0..k {
            call(&r, &mut base, "layer.set_visible", json!({ "core": "world.water", "on": i % 2 == 0 })).unwrap();
        }
        let at = |limit: usize| {
            let mut s = base.clone().with_edit_limit(limit).unwrap();
            call(&r, &mut s, "land.fill_polygon", land.clone())
        };
        let (mut lo, mut hi) = (1usize, EDIT_LIMIT);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            match at(mid) {
                Ok(o) if o.value.get("not_adapted").is_none() => hi = mid,
                _ => lo = mid + 1,
            }
        }
        for limit in (lo.saturating_sub(2400)..=lo + 40).step_by(3) {
            if let Err(e) = at(limit) {
                let text = fantasymapcraft_base::Explain::message(&e.error).english();
                assert!(text.contains("too large to store together"), "case {k}, limit {limit}: refused by the write, not the step: {text}");
            }
        }
    }
}

/// Dependents that record the `dirty` each plan is given: three followers, the second reading
/// the first, whose plan changes its shape; a fourth only `stale`; a fifth `stale` and reading the
/// first.
#[derive(Debug, Default)]
struct Recorder {
    ids: Vec<fantasymapcraft_base::ObjectId>,
    /// Per candidate: 0 not planned, 1 planned with no `dirty`, 2 with some, 3 only marked
    /// (`unsettle`); and in which order.
    seen: [std::sync::atomic::AtomicU64; 5],
    order: std::sync::atomic::AtomicU64,
}

impl fantasymapcraft_engine::Dependents for Recorder {
    fn discover(
        &self,
        _: &Map,
        _: &Map,
        _: &[Arc<fantasymapcraft_pack::Pack>],
        _: &mut fantasymapcraft_engine::dependents::Work,
    ) -> Result<Vec<fantasymapcraft_engine::dependents::Candidate>, fantasymapcraft_engine::ToolError> {
        let rect = fantasymapcraft_geom::GridRect::new(fantasymapcraft_geom::GridPoint::new(0, 0), fantasymapcraft_geom::GridPoint::new(9, 9));
        Ok(self
            .ids
            .iter()
            .enumerate()
            .map(|(k, &id)| fantasymapcraft_engine::dependents::Candidate {
                id,
                direct: k < 3,
                upstream: if k == 1 || k == 4 { vec![self.ids[0]] } else { Vec::new() },
                cycle: None,
                locked: false,
                overflow: false,
                dirty: (k < 3).then(|| vec![rect]),
                stale: k >= 3,
                later: false,
            })
            .collect())
    }

    fn plan(
        &self,
        at: &fantasymapcraft_engine::dependents::PlanAt<'_>,
        c: &fantasymapcraft_engine::dependents::Candidate,
        _: fantasymapcraft_engine::dependents::IdBlock,
        _: &mut fantasymapcraft_engine::dependents::Work,
    ) -> fantasymapcraft_engine::dependents::Planned {
        let k = self.ids.iter().position(|&i| i == c.id).unwrap();
        self.seen[k].store(if c.dirty.is_some() { 2 } else { 1 }, Ordering::SeqCst);
        self.order.store(self.order.load(Ordering::SeqCst) * 10 + k as u64 + 1, Ordering::SeqCst);
        let old = at.map.object(c.id).unwrap().content().clone();
        let patch = fantasymapcraft_format::Patch::ObjectReplace {
            id: c.id,
            content: fantasymapcraft_doc::ObjectContent { name: format!("{} planned", old.name), ..old },
        };
        fantasymapcraft_engine::dependents::Planned::Adapted(fantasymapcraft_engine::dependents::Adapted {
            patches: vec![patch],
            ids: 0,
            shape_changed: c.id == self.ids[0],
            report: json!({ "follower": c.id.raw() }),
            notices: Vec::new(),
        })
    }

    fn unsettle(&self, map: &Map, id: fantasymapcraft_base::ObjectId) -> Result<Vec<fantasymapcraft_format::Patch>, fantasymapcraft_engine::ToolError> {
        let k = self.ids.iter().position(|&i| i == id).unwrap();
        self.seen[k].store(3, Ordering::SeqCst);
        self.order.store(self.order.load(Ordering::SeqCst) * 10 + k as u64 + 1, Ordering::SeqCst);
        let old = map.object(id).unwrap().content().clone();
        Ok(vec![fantasymapcraft_format::Patch::ObjectReplace {
            id,
            content: fantasymapcraft_doc::ObjectContent { name: format!("{} marked", old.name), ..old },
        }])
    }

    fn leave(
        &self,
        _: &Map,
        _: fantasymapcraft_base::ObjectId,
        _: fantasymapcraft_engine::dependents::Reason,
    ) -> Result<Vec<fantasymapcraft_format::Patch>, fantasymapcraft_engine::ToolError> {
        Ok(Vec::new())
    }

    fn not_adapted(
        &self,
        _: &fantasymapcraft_doc::Map,
        id: fantasymapcraft_base::ObjectId,
        reason: fantasymapcraft_engine::dependents::Reason,
        _: Option<&fantasymapcraft_base::Message>,
    ) -> (serde_json::Value, fantasymapcraft_base::Message) {
        (json!({ "follower": id.raw(), "reason": reason.id() }), fantasymapcraft_base::Message::new("A follower was switched off."))
    }

    fn binding(&self, _: &Map, _: &[Arc<fantasymapcraft_pack::Pack>]) -> [u8; 32] {
        [0; 32]
    }
}

/// R5 AD1c: a dependent due directly and through a dependent whose shape changed earlier in the
/// step is planned with no `dirty` (anywhere); one due directly only keeps its own. One only
/// `stale` is marked (`unsettle`), not planned, and not listed; one `stale` and due through what
/// it reads is planned, never only marked (Codex verify finding 1).
#[test]
fn a_dependent_whose_upstream_changed_shape_is_planned_anywhere() {
    use fantasymapcraft_doc::CoreKind;
    let (_, map) = crate::world_session();
    let mut bk = fantasymapcraft_doc::Bookkeeping::default();
    bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
    let mut ids = Vec::new();
    let mut map = map;
    for k in 0..5 {
        let (m, id) = crate::add(&map, CoreKind::WorldTerrain, crate::follower(&format!("follower {k}")), &mut bk);
        map = m;
        ids.push(id);
    }
    let rec = Recorder { ids: ids.clone(), ..Recorder::default() };
    let next = map.max_id().unwrap().raw() + 1;
    let input = fantasymapcraft_engine::dependents::StepInput {
        before: &map,
        after: &map,
        primary: &[],
        tool: "test",
        ids: fantasymapcraft_engine::dependents::IdBlock { next, end: next + DEPENDENT_IDS },
        limit: EDIT_LIMIT,
        packs: &[],
        cancel: &fantasymapcraft_derive::CancelToken::new(),
        allowance: fantasymapcraft_engine::dependents::WORK_ALLOWANCE,
    };
    let step = fantasymapcraft_engine::dependents::run(&rec, input, &mut Default::default()).unwrap().unwrap();
    let seen: Vec<u64> = rec.seen.iter().map(|a| a.load(Ordering::SeqCst)).collect();
    assert_eq!(seen, vec![2, 1, 2, 3, 1], "what each plan was given");
    assert_eq!(rec.order.load(Ordering::SeqCst), 12345, "each planned or marked once, in order");
    assert_eq!(step.patches.len(), 5, "the marked one is staged too");
    assert_eq!(step.adapted.len(), 4, "the marked one is not listed: {:?}", step.adapted);
}
