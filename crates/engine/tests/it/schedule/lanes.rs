//! The work split (#328 PR 3a): the scheduler's jobs taken on the frame, run on a lane's own
//! thread and finished on the frame, with every event a host can bring between take and finish.
//! Each interleaving runs twice, once with a lane's batch out across the event and once with one
//! [`Session::work`] call before it (the synchronous path), and both must come to rest in the same
//! state: the same map, the same open tail, the same memory account.

use fantasymapcraft_engine::{LOST_LIMIT, Lane, MemoryLimits, WORK_LOST, WorkBatch, WorkDone, WorkReport};

use super::*;

const LANE: WorkBudget = WorkBudget { max_jobs: 8, backlog: 1024 };

#[derive(Clone, Copy, Debug, PartialEq)]
enum Path {
    Sync,
    Lanes,
}

/// [`Session::take_work`] with a budget it accepts.
trait TakeLane {
    fn take_lane(&mut self, lane: Lane, budget: WorkBudget) -> Option<WorkBatch>;
}

impl TakeLane for Session {
    fn take_lane(&mut self, lane: Lane, budget: WorkBudget) -> Option<WorkBatch> {
        self.take_work(lane, budget).expect("the budget is accepted")
    }
}

/// Runs `batch` on a thread of its own, as the editor's lane worker runs it.
fn off(batch: WorkBatch) -> std::thread::JoinHandle<WorkDone> {
    std::thread::spawn(move || batch.run(&Threads(2)))
}

/// `event`, with `lane`'s batch out across it on `Path::Lanes` (taken before it, run on a thread
/// of its own meanwhile, finished after it), after one [`Session::work`] call on `Path::Sync`.
/// On `Path::Lanes` the finish's result; the reservations are checked to be held while the batch
/// is out and released by its finish.
fn around(s: &mut Session, path: Path, lane: Lane, event: impl FnOnce(&mut Session)) -> Option<Result<WorkReport, ToolError>> {
    let finished = around_inner(s, path, lane, event);
    // A bulk batch's lent items (a kept index, the looks it derives from): a tail batch's
    // synchronous twin derives looks too, and holds its index in its worker, not the kept slot.
    if lane == Lane::Bulk {
        let at_finish = at_finish(s);
        AT_FINISH.with(|c| c.borrow_mut().push((path, at_finish)));
    }
    finished
}

/// The object whose cell index is kept, and the objects with a look ([`at_finish`]).
type Held = (Option<ObjectId>, Vec<ObjectId>);

thread_local! {
    /// What each path held right after its event and finish ([`at_finish`]), compared by [`both`].
    static AT_FINISH: std::cell::RefCell<Vec<(Path, Held)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Right after the event and a bulk batch's finish (Ember 7: compared then, not only at rest,
/// which derives again what was lost): the object whose cell index is kept, and the objects with a
/// look.
fn at_finish(s: &Session) -> Held {
    let objects: Vec<ObjectId> =
        s.map().map(|m| m.layers().iter().flat_map(|c| c.nodes.iter().flat_map(|n| n.objects().to_vec())).collect()).unwrap_or_default();
    (s.kept_cells().map(|(o, _)| o), objects.into_iter().filter(|o| s.look_of(*o).is_some()).collect())
}

fn around_inner(s: &mut Session, path: Path, lane: Lane, event: impl FnOnce(&mut Session)) -> Option<Result<WorkReport, ToolError>> {
    match path {
        Path::Sync => {
            s.work(&Threads(2), LANE).unwrap();
            event(s);
            None
        }
        Path::Lanes => {
            assert_eq!(s.work_reserved(), 0, "nothing is reserved before the take");
            let batch = s.take_lane(lane, LANE).expect("work is due on the lane");
            assert!(s.work_reserved() > 0, "the take holds its reservations");
            let running = off(batch);
            event(s);
            let finished = s.finish_work(running.join().unwrap());
            if finished.is_ok() {
                assert_eq!(s.work_reserved(), 0, "the finish released every reservation");
            }
            Some(finished)
        }
    }
}

/// Brings `s` to rest and commits what is ready; what the comparison of the two paths reads:
/// the map's semantic hash, the open tail shown at `tag`, and the scheduler's memory account.
fn at_rest(s: &mut Session, tag: Option<TailTag>) -> (Option<fantasymapcraft_doc::SemanticHash>, Shown, u64) {
    until_idle(s, &Threads(2));
    s.settle();
    until_idle(s, &Threads(2));
    assert_eq!(s.work_reserved(), 0);
    let tail = tag.and_then(|t| s.open_tail(t));
    s.measure_memory();
    (s.map().map(|m| m.semantic_hash()), tail, s.memory().derived)
}

/// Runs `scenario` on both paths and checks they come to rest alike; returns what the lanes
/// path's finish said.
fn both(scenario: impl Fn(&mut Session, Path) -> (Option<Result<WorkReport, ToolError>>, Option<TailTag>)) -> Result<WorkReport, ToolError> {
    AT_FINISH.with(|c| c.borrow_mut().clear());
    let mut sync = session();
    let (_, tag) = scenario(&mut sync, Path::Sync);
    let sync = at_rest(&mut sync, tag);
    let mut lanes = session();
    let (finished, tag) = scenario(&mut lanes, Path::Lanes);
    let rest = at_rest(&mut lanes, tag);
    let finish = AT_FINISH.with(|c| std::mem::take(&mut *c.borrow_mut()));
    let of = |p: Path| finish.iter().find(|(q, _)| *q == p).map(|(_, f)| f.clone());
    assert_eq!(of(Path::Lanes), of(Path::Sync), "right after the finish, the kept index or the looks differ from the synchronous path's");
    assert_eq!(rest.0, sync.0, "the map differs from the synchronous path's");
    assert_eq!(rest.1, sync.1, "the open tail shown differs from the synchronous path's");
    assert_eq!(rest.2, sync.2, "the scheduler holds other than on the synchronous path (a lent item kept twice, or lost)");
    finished.expect("the lanes path takes a batch")
}

/// An open `land-rough` stroke on the square, fed `n` samples; its tag.
fn open_stroke(s: &mut Session, n: usize) -> (StrokeSession, TailTag) {
    let land = square(s);
    let start =
        StrokeStart { target: StrokeTarget::Object(land), brush: brush("land-rough"), mode: Mode::Add, device: Device::Mouse, seed: None, roughness: None };
    let mut b = StrokeSession::begin(s, start, &ui()).unwrap();
    let mut tag = None;
    for chunk in gesture(n, 40.0, 150.0, 0.25).chunks(6) {
        let out = b.push(s, chunk).unwrap();
        tag = Some(TailTag { tx: out.tx, revision: out.open().unwrap().revision });
    }
    (b, tag.unwrap())
}

/// A `land-rough` stroke sealed on the square, its stored result waiting, the square's cell index
/// (built by its tail) kept for it: a bulk batch that computes it is lent the index.
fn sealed_stroke(s: &mut Session) -> TxId {
    until_idle(s, &Threads(2));
    let land = square(s);
    let start =
        StrokeStart { target: StrokeTarget::Object(land), brush: brush("land-rough"), mode: Mode::Add, device: Device::Mouse, seed: None, roughness: None };
    let mut b = StrokeSession::begin(s, start, &ui()).unwrap();
    b.push(s, &gesture(40, 230.0, 60.0, 0.0)).unwrap();
    s.work(&Threads(2), LANE).unwrap();
    let tx = b.tx();
    b.seal(s).unwrap();
    assert!(s.is_evaluating(tx));
    assert!(s.kept_cells().is_some_and(|(o, _)| o == land), "its tail's index is not kept for it");
    tx
}

/// New samples while the tail's job is out: the revision it computes is published for its own
/// revision, the newer one computed next, and nothing the job holds is the chain fed since.
#[test]
fn input_while_the_tail_is_out_rests_as_the_synchronous_path() {
    let r = both(|s, path| {
        let (mut b, _) = open_stroke(s, 24);
        let mut tag = None;
        let finished = around(s, path, Lane::Tail, |s| {
            let out = b.push(s, &gesture(48, 40.0, 150.0, 0.25)[24..]).unwrap();
            tag = Some(TailTag { tx: out.tx, revision: out.open().unwrap().revision });
        });
        (finished, tag)
    })
    .unwrap();
    assert_eq!((r.published, r.stale), (1, 0), "{r:?}");
}

/// The stroke sealed while its tail's job is out: the tail's result is dropped, the stroke's
/// stored result waits for the worker to come home (it takes over the worker's cell index), and
/// nothing is published for a stroke no longer open.
#[test]
fn a_seal_while_the_tail_is_out_waits_for_the_worker_and_rests_as_the_synchronous_path() {
    let r = both(|s, path| {
        let (b, _) = open_stroke(s, 30);
        let finished = around(s, path, Lane::Tail, |s| {
            let tx = b.tx();
            b.seal(s).unwrap();
            if path == Path::Lanes {
                // Contract point 7: the bulk lane does not take its stored result yet.
                if let Some(bulk) = s.take_lane(Lane::Bulk, LANE) {
                    s.finish_work(off(bulk).join().unwrap()).unwrap();
                }
                assert!(s.is_evaluating(tx), "the stored result was taken while the worker was out");
            }
        });
        (finished, None)
    })
    .unwrap();
    assert_eq!((r.published, r.stale), (0, 1), "{r:?}");
}

/// The stroke withdrawn while its tail's job is out: nothing of it is published.
#[test]
fn a_withdrawal_while_the_tail_is_out_rests_as_the_synchronous_path() {
    let r = both(|s, path| {
        let (b, _) = open_stroke(s, 30);
        let finished = around(s, path, Lane::Tail, |s| b.cancel(s).unwrap());
        (finished, None)
    })
    .unwrap();
    assert_eq!((r.published, r.stale), (0, 1), "{r:?}");
}

/// Undo while a stroke's stored result is computed: the stroke is withdrawn, its result dropped.
#[test]
fn an_undo_while_a_stored_result_is_out_rests_as_the_synchronous_path() {
    let r = both(|s, path| {
        sealed_stroke(s);
        let finished = around(s, path, Lane::Bulk, |s| {
            call(&registry(), s, "history.undo", json!({})).unwrap();
        });
        (finished, None)
    })
    .unwrap();
    assert_eq!(r.published, 0, "a withdrawn stroke's result was published: {r:?}");
}

/// The packs reloaded with another recipe under the same brush while the tail's job is out: its
/// result, made with the recipe before, is never shown.
#[test]
fn a_pack_reload_while_the_tail_is_out_rests_as_the_synchronous_path() {
    let r = both(|s, path| {
        let (b, tag) = open_stroke(s, 30);
        let finished = around(s, path, Lane::Tail, |s| {
            let taken = std::mem::replace(s, world_session().0);
            *s = taken.with_packs([crate::test_pack(), land_pack("wider", "land-rough", 56.0)]);
        });
        if path == Path::Lanes {
            assert!(s.open_tail(tag).is_none(), "a tail made before the reload is shown");
        }
        drop(b);
        (finished, Some(tag))
    })
    .unwrap();
    assert_eq!(r.published, 0, "{r:?}");
}

/// Another stroke admitted and sealed on the same object while one's stored result is out: it
/// waits behind it, and both are committed as on the synchronous path.
#[test]
fn another_stroke_admitted_while_a_stored_result_is_out_rests_as_the_synchronous_path() {
    let r = both(|s, path| {
        sealed_stroke(s);
        let finished = around(s, path, Lane::Bulk, |s| {
            let land = square(s);
            draw(s, StrokeTarget::Object(land), "land-rough", Mode::Add, &gesture(30, 200.0, 200.0, 0.4), None);
        });
        (finished, None)
    })
    .unwrap();
    assert!(r.published >= 1, "{r:?}");
}

/// `commit_ready` while a stroke's stored result is out commits nothing of it; it commits once the
/// result is finished.
#[test]
fn commit_ready_while_a_stored_result_is_out_rests_as_the_synchronous_path() {
    both(|s, path| {
        let tx = sealed_stroke(s);
        let finished = around(s, path, Lane::Bulk, |s| {
            let settled = s.commit_ready();
            if path == Path::Lanes {
                assert!(settled.iter().all(|x| x.tx() != tx), "a stroke whose result is out was committed");
            }
        });
        if path == Path::Lanes {
            assert!(s.commit_ready().iter().any(|x| x.tx() == tx), "the finished stroke is not committed");
        }
        (finished, None)
    })
    .unwrap();
}

/// Memory enforced while looks are derived: the looks a batch derives from are lent, so no
/// eviction takes them while it is out.
#[test]
fn memory_enforced_while_looks_are_out_spares_the_lent_looks_and_rests_as_the_synchronous_path() {
    both(|s, path| {
        sealed_stroke(s);
        // Its stored result published: the square's look is out of date, derived from the one
        // before.
        s.work(&Threads(2), LANE).unwrap();
        let land = square(s);
        assert!(s.look_of(land).is_some());
        let limits = s.memory_limits();
        let finished = around(s, path, Lane::Bulk, |s| {
            s.set_memory_limits(MemoryLimits { derived_cap: 1, ..limits }).unwrap();
            s.measure_memory();
            if path == Path::Lanes {
                assert!(s.look_of(land).is_some(), "a look a batch out derives from was evicted");
            }
        });
        // The cap lifted once the batch is finished (on both paths, so both evict alike).
        s.set_memory_limits(limits).unwrap();
        (finished, None)
    })
    .unwrap();
}

/// The session replaced while a batch is out (another map opened): the new session refuses it
/// and holds nothing of it.
#[test]
fn a_session_replaced_while_a_batch_is_out_refuses_it() {
    let finished = both(|s, path| {
        sealed_stroke(s);
        let finished = around(s, path, Lane::Bulk, |s| *s = session());
        (finished, None)
    });
    assert!(matches!(finished, Err(ToolError::Failed(_))), "{finished:?}");
}

/// Contract point 1: a batch finished in another session is refused there, and recovered as
/// abandoned by the session it came from; in a clone of that session, the batch the original has
/// out is recovered as abandoned, and the original finishes it.
#[test]
fn a_foreign_or_stale_token_is_refused() {
    let mut s = session();
    sealed_stroke(&mut s);
    let mut other = session();
    let batch = s.take_lane(Lane::Bulk, LANE).unwrap();
    let token = batch.token();
    assert!(other.cancel_work(token).is_err(), "another session cancelled a batch not its own");
    let refused = other.finish_work(off(batch).join().unwrap());
    assert!(matches!(refused, Err(ToolError::Failed(_))), "{refused:?}");
    assert_eq!((other.work_reserved(), other.lane_counts().refused), (0, 1));
    assert_eq!(s.finish_abandoned(), 1, "the session it came from recovers it as abandoned");
    assert_eq!(s.work_reserved(), 0);
    // A clone holds a copy of the original's record: stale there.
    let batch = s.take_lane(Lane::Bulk, LANE).unwrap();
    let mut clone = s.clone();
    assert_eq!(clone.finish_abandoned(), 1, "a clone keeps a batch out it can never finish");
    assert_eq!((clone.work_out(Lane::Bulk), clone.work_reserved()), (None, 0));
    let done = off(batch).join().unwrap();
    let report = s.finish_work(done).unwrap();
    assert_eq!(report.published, 1, "{report:?}");
}

/// Contract point 5: a batch dropped by a panicking worker is recovered by the next take: its
/// reservations released, the tail's worker lost and made again, its revision shown after.
#[test]
fn an_abandoned_batch_is_recovered_and_the_tail_made_again() {
    let mut s = session();
    let (b, tag) = open_stroke(&mut s, 30);
    let batch = s.take_lane(Lane::Tail, LANE).unwrap();
    let panicked = std::thread::spawn(move || {
        let _done = batch.run(&Threads(2));
        panic!("forced: the lane's worker fails before handing its results back");
    })
    .join();
    assert!(panicked.is_err());
    assert!(s.work_reserved() > 0, "the reservations are held until the batch is recovered");
    let again = s.take_lane(Lane::Tail, LANE).expect("the tail is due again");
    assert_eq!(s.lane_counts().abandoned, 1);
    let r = s.finish_work(off(again).join().unwrap()).unwrap();
    assert_eq!(r.published, 1, "{r:?}");
    assert_eq!(s.work_reserved(), 0);
    assert!(s.open_tail(tag).is_some(), "the tail made again is not shown");
    b.cancel(&mut s).unwrap();
}

/// Contract point 4: one batch a lane; `work` refuses while one is out; the frame's other calls go
/// on.
#[test]
fn a_lane_out_takes_nothing_more_and_work_is_refused() {
    let mut s = session();
    let (b, _) = open_stroke(&mut s, 30);
    let batch = s.take_lane(Lane::Tail, LANE).unwrap();
    assert!(s.take_lane(Lane::Tail, LANE).is_none(), "a second tail batch was taken");
    let refused = s.work(&Threads(2), LANE);
    assert!(matches!(refused, Err(ToolError::Failed(_))), "{refused:?}");
    assert!(s.commit_ready().is_empty());
    s.finish_work(off(batch).join().unwrap()).unwrap();
    s.work(&Threads(2), LANE).unwrap();
    b.cancel(&mut s).unwrap();
}

/// Contract point 5: a cancelled batch runs none of its jobs, and what they were lent comes home:
/// the tail's worker is kept for its next revision.
#[test]
fn a_cancelled_batch_runs_nothing_and_hands_back_what_it_was_lent() {
    let mut s = session();
    let (mut b, _) = open_stroke(&mut s, 24);
    let first = s.take_lane(Lane::Tail, LANE).unwrap();
    let r = s.finish_work(off(first).join().unwrap()).unwrap();
    let worker = r.open_worker;
    assert!(worker > 0, "{r:?}");
    let out = b.push(&mut s, &gesture(48, 40.0, 150.0, 0.25)[24..]).unwrap();
    let tag = TailTag { tx: out.tx, revision: out.open().unwrap().revision };
    let batch = s.take_lane(Lane::Tail, LANE).unwrap();
    s.cancel_work(batch.token()).unwrap();
    let r = s.finish_work(off(batch).join().unwrap()).unwrap();
    assert_eq!((r.ran, r.published, s.lane_counts().cancelled), ([0, 0, 0], 0, 1), "{r:?}");
    assert_eq!(s.work_reserved(), 0);
    assert_eq!(r.open_worker, worker, "the worker did not come home");
    let again = s.take_lane(Lane::Tail, LANE).expect("the revision is still due");
    s.finish_work(off(again).join().unwrap()).unwrap();
    assert_eq!(s.open_tail(tag).map(|(rev, _)| rev), Some(tag.revision));
    b.cancel(&mut s).unwrap();
}

/// Finding 6: with the bulk lane's batch held out (a slow stored result), the pen's tail is still
/// computed and shown, revision after revision.
#[test]
fn with_the_bulk_lane_held_tail_revisions_are_still_published() {
    let mut s = session();
    sealed_stroke(&mut s);
    let bulk = s.take_lane(Lane::Bulk, LANE).expect("the stored result is due");
    let land = square(&s);
    let start =
        StrokeStart { target: StrokeTarget::Object(land), brush: brush("land-rough"), mode: Mode::Add, device: Device::Mouse, seed: None, roughness: None };
    let mut b = StrokeSession::begin(&mut s, start, &ui()).unwrap();
    let mut shown = Vec::new();
    for chunk in gesture(36, 40.0, 150.0, 0.25).chunks(6) {
        let out = b.push(&mut s, chunk).unwrap();
        let tag = TailTag { tx: out.tx, revision: out.open().unwrap().revision };
        let tail = s.take_lane(Lane::Tail, LANE).expect("the tail waits for the bulk lane");
        s.finish_work(off(tail).join().unwrap()).unwrap();
        shown.push(s.open_tail(tag).map(|(rev, _)| rev));
    }
    assert!(shown.iter().zip(1..).all(|(rev, i)| *rev == Some(i)), "tail revisions not shown while the bulk lane is out: {shown:?}");
    s.finish_work(off(bulk).join().unwrap()).unwrap();
    b.cancel(&mut s).unwrap();
}

/// Fix round 1 (Codex 1, Ember 1): a commit waits for a stored result a bulk batch out computes;
/// `settle` and `commit_next` never compute it inline beside the batch, and its reservation stays
/// the batch's until the finish.
#[test]
fn settle_and_commit_next_wait_for_a_stored_result_out_on_the_bulk_lane() {
    let mut s = session();
    let tx = sealed_stroke(&mut s);
    let inline = s.work_trace().inline;
    let bulk = s.take_lane(Lane::Bulk, LANE).expect("the stored result is due");
    let reserved = s.work_reserved();
    let running = off(bulk);
    assert!(s.commit_next().is_none_or(|x| x.tx() != tx), "commit_next committed a stroke whose result is out");
    assert!(s.settle().iter().all(|x| x.tx() != tx), "settle committed a stroke whose result is out");
    assert_eq!(s.work_trace().inline, inline, "a stored result out on the bulk lane was computed inline too");
    assert_eq!(s.work_reserved(), reserved, "the batch's reservation changed while it was out");
    assert!(s.is_evaluating(tx));
    s.finish_work(running.join().unwrap()).unwrap();
    assert_eq!(s.work_reserved(), 0);
    assert!(s.settle().iter().any(|x| x.tx() == tx && matches!(x, Settled::Committed(_))), "the finished stroke did not commit");
    assert_eq!(s.work_trace().inline, inline, "the finished result was computed again");
}

/// Fix round 1: a stroke sealed while its tail's worker is out (contract point 7) is not computed
/// inline by a commit until the worker is home.
#[test]
fn settle_waits_for_the_tails_worker_before_it_computes_the_stored_result() {
    let mut s = session();
    let (b, _) = open_stroke(&mut s, 30);
    let tail = s.take_lane(Lane::Tail, LANE).expect("the tail is due");
    let running = off(tail);
    let tx = b.tx();
    b.seal(&mut s).unwrap();
    let inline = s.work_trace().inline;
    assert!(s.settle().iter().all(|x| x.tx() != tx), "settle committed a stroke whose tail's worker is out");
    assert_eq!(s.work_trace().inline, inline, "the stored result was computed while the tail's worker was out");
    s.finish_work(running.join().unwrap()).unwrap();
    assert_eq!(s.work_reserved(), 0);
    assert!(s.settle().iter().any(|x| x.tx() == tx && matches!(x, Settled::Committed(_))), "the stroke did not commit once the worker was home");
}

/// Fix round 1 (Codex 2): what a stored result's job reads stays charged while its batch is out,
/// also once a withdrawal and the rebase it sets off took the pending entries that charged it:
/// the ledger holds more than with no batch out, live and when memory is enforced.
#[test]
fn a_withdrawal_and_rebase_with_the_bulk_lane_out_keep_its_inputs_charged() {
    let scenario = |out: bool| {
        let mut s = session();
        let first = sealed_stroke(&mut s);
        let land = square(&s);
        draw(&mut s, StrokeTarget::Object(land), "land-rough", Mode::Add, &gesture(30, 200.0, 200.0, 0.4), None);
        let batch = out.then(|| s.take_lane(Lane::Bulk, LANE).expect("the stored results are due"));
        s.withdraw(first).unwrap();
        let live = s.scheduler_charge();
        let limits = s.memory_limits();
        s.set_memory_limits(MemoryLimits { derived_cap: 1, ..limits }).unwrap();
        s.measure_memory();
        let enforced = s.memory().derived.saturating_sub(s.work_reserved());
        (s, batch, live, enforced)
    };
    let (_, _, live, enforced) = scenario(false);
    let (mut s, batch, live_out, enforced_out) = scenario(true);
    assert!(live_out > live, "the batch's inputs left the scheduler's charge: {live_out} with it out, {live} without");
    assert!(enforced_out > enforced, "the batch's inputs left the ledger under enforcement: {enforced_out} with it out, {enforced} without");
    s.finish_work(off(batch.unwrap()).join().unwrap()).unwrap();
    assert_eq!(s.work_reserved(), 0);
}

/// Fix round 1 (Sonnet P3-2, Ember 7): a bulk batch lost (its worker gone) is recovered: the
/// stroke is picked again and commits as if nothing was lost, the looks it derived are derived
/// again, and the cell index it was lent, lost with it, is built again by the next stroke's tail.
#[test]
fn an_abandoned_bulk_batch_is_picked_again_and_its_index_and_looks_rebuilt() {
    // A stroke whose tail built the square's index, sealed: the index is kept for its stored
    // result; with `lose`, the bulk batch that computes it is lost once.
    let run = |lose: bool| {
        let mut s = session();
        let (b, _) = open_stroke(&mut s, 30);
        s.work(&Threads(2), LANE).unwrap();
        let tx = b.tx();
        b.seal(&mut s).unwrap();
        let land = square(&s);
        assert!(s.kept_cells().is_some_and(|(o, _)| o == land), "the square's index is kept before the take");
        if lose {
            let lost = s.take_lane(Lane::Bulk, LANE).expect("the stored result is due");
            assert!(s.kept_cells().is_none(), "the index was not lent to the batch");
            drop(lost);
            let again = s.take_lane(Lane::Bulk, LANE).expect("the stroke is due again");
            assert_eq!(s.lane_counts().abandoned, 1);
            s.finish_work(off(again).join().unwrap()).unwrap();
        }
        until_idle(&mut s, &Threads(2));
        assert!(s.commit_ready().iter().any(|x| x.tx() == tx && matches!(x, Settled::Committed(_))), "the stroke did not commit");
        until_idle(&mut s, &Threads(2));
        assert!(s.look_of(land).is_some(), "the square's look was not derived again");
        let rest = at_rest(&mut s, None);
        // The next stroke's tail builds the index again.
        let (b, _) = open_stroke(&mut s, 30);
        s.work(&Threads(2), LANE).unwrap();
        b.seal(&mut s).unwrap();
        assert!(s.kept_cells().is_some_and(|(o, _)| o == land), "the lost index was not built again");
        rest.0
    };
    // The map: the memory account differs by the index, held only where it was never lost.
    assert_eq!(run(true), run(false), "a batch lost once commits otherwise than one never lost");
}

/// Fix round 1: a tail batch lost after its stroke was sealed (`closing` set): the stroke's stored
/// result no longer waits for a worker that will not come home, and is computed by the next bulk
/// take.
#[test]
fn a_tail_batch_lost_after_the_seal_frees_the_stored_result() {
    let mut s = session();
    let (b, _) = open_stroke(&mut s, 30);
    let tail = s.take_lane(Lane::Tail, LANE).expect("the tail is due");
    let tx = b.tx();
    b.seal(&mut s).unwrap();
    assert!(
        s.take_lane(Lane::Bulk, LANE).is_none_or(|b| {
            drop(b);
            false
        }),
        "the stored result was taken while the tail's worker was out"
    );
    drop(tail);
    let bulk = s.take_lane(Lane::Bulk, LANE).expect("the stored result is due once the tail batch is recovered");
    let r = s.finish_work(off(bulk).join().unwrap()).unwrap();
    assert!(r.published >= 1, "{r:?}");
    assert!(s.commit_ready().iter().any(|x| x.tx() == tx && matches!(x, Settled::Committed(_))));
}

/// Fix round 1 (Ember 7): the packs reloaded while a stored result is out. Its result is
/// published at the finish, after the reload, so it rests as the synchronous path does when the
/// reload comes before the work (what is published is staged with the packs in force then).
#[test]
fn a_pack_reload_while_a_stored_result_is_out_rests_as_a_reload_before_the_work() {
    let reload = |s: &mut Session| {
        let taken = std::mem::replace(s, world_session().0);
        *s = taken.with_packs([crate::test_pack(), land_pack("wider", "land-rough", 56.0)]);
    };
    let mut sync = session();
    sealed_stroke(&mut sync);
    reload(&mut sync);
    let sync = at_rest(&mut sync, None);
    let mut s = session();
    sealed_stroke(&mut s);
    let running = off(s.take_lane(Lane::Bulk, LANE).expect("the stored result is due"));
    reload(&mut s);
    s.finish_work(running.join().unwrap()).unwrap();
    assert_eq!(s.work_reserved(), 0);
    let lanes = at_rest(&mut s, None);
    assert_eq!(lanes, sync, "the lanes path rests otherwise than a reload before the work");
}

/// Fix round 1 (Sonnet P2-1): a job whose worker is lost every time (a panic) is not taken again
/// for ever: after [`LOST_LIMIT`] losses in a row its stroke fails with [`WORK_LOST`] and is said
/// to be given up; until then the lane takes one job a batch, so the other stroke, lost once with
/// it, is finished and committed.
#[test]
fn work_lost_again_and_again_is_given_up_and_the_rest_goes_on() {
    let mut s = session();
    let lost = sealed_stroke(&mut s);
    // On another object, so the two are computed in one batch.
    let (other, _) = draw(&mut s, new_land(), "land-rough", Mode::Add, &gesture(30, 600.0, 600.0, 0.4), None);
    let first = s.take_lane(Lane::Bulk, LANE).expect("both stored results are due");
    assert!(first.len() >= 2, "one batch takes both strokes: {first:?}");
    drop(first);
    let mut takes = 1;
    while s.lane_counts().given_up == 0 {
        let batch = s.take_lane(Lane::Bulk, LANE).expect("the lost stroke is due again");
        assert_eq!(batch.len(), 1, "a lane that lost work takes it alone");
        drop(batch);
        takes += 1;
        assert!(takes <= LOST_LIMIT as usize + 1, "lost work is taken again past the limit");
    }
    let settled = s.commit_ready();
    let failed = settled.iter().find(|x| x.tx() == lost).expect("the lost stroke is not settled");
    assert!(matches!(failed, Settled::Failed { error, .. } if fantasymapcraft_base::Explain::message(error).key() == WORK_LOST), "{failed:?}");
    until_idle(&mut s, &Threads(2));
    assert!(s.settle().iter().any(|x| x.tx() == other && matches!(x, Settled::Committed(_))), "the other stroke did not commit");
    assert_eq!(s.lane_counts().given_up, 1);
}

/// Fix round 1 (Sonnet P3-2): a sealed stroke that needs the room the open stroke's tail holds,
/// while that tail's worker is out on the tail lane: the tail cannot give the room back before it
/// comes home, so it is marked to yield then (`yield_on_return`): its result is dropped and it
/// pauses as the synchronous path pauses it, and the next bulk take computes the sealed stroke.
/// Both rest alike once the room is back.
#[test]
fn a_sealed_stroke_needing_the_tails_room_while_its_worker_is_out_takes_it_on_return() {
    // A sealed stroke on the square, then a stroke drawn on a new land with its tail computed and
    // a revision due.
    let setup = || {
        let mut s = session();
        let sealed = sealed_stroke(&mut s);
        let start = StrokeStart { target: new_land(), brush: brush("land-rough"), mode: Mode::Add, device: Device::Mouse, seed: None, roughness: None };
        let mut b = StrokeSession::begin(&mut s, start, &ui()).unwrap();
        let samples = gesture(60, 600.0, 600.0, 0.1);
        b.push(&mut s, &samples[..30]).unwrap();
        let tail = s.take_lane(Lane::Tail, LANE).expect("the tail is due");
        s.finish_work(off(tail).join().unwrap()).unwrap();
        b.push(&mut s, &samples[30..]).unwrap();
        (s, b, sealed)
    };
    let (probe, _, _) = setup();
    let roomy = probe.memory_limits();
    // A cap at which the tail fits alone, and the sealed stroke does not fit beside the tail's
    // batch out: found on copies.
    let cap = (1..4000u64)
        .map(|k| probe.memory().derived.saturating_add(4 << 20).saturating_sub(k * (4 << 10)))
        .find(|&cap| {
            let (mut s, b, sealed) = setup();
            s.set_memory_limits(MemoryLimits { derived_cap: cap, ..roomy }).unwrap();
            let Some(tail) = s.take_lane(Lane::Tail, LANE) else { return false };
            let bulk = s.take_lane(Lane::Bulk, LANE).map(|bulk| s.finish_work(off(bulk).join().unwrap()).unwrap());
            let found = bulk.is_none_or(|r| r.ran[1] == 0) && s.is_evaluating(sealed);
            s.finish_work(off(tail).join().unwrap()).unwrap();
            drop(b);
            found
        })
        .expect("no cap at which the tail fits alone and the sealed stroke not beside it");
    let rest = |mut s: Session, b: StrokeSession| {
        s.set_memory_limits(roomy).unwrap();
        b.cancel(&mut s).unwrap();
        at_rest(&mut s, None).0
    };
    let (mut sync, b, _) = setup();
    sync.set_memory_limits(MemoryLimits { derived_cap: cap, ..roomy }).unwrap();
    sync.work(&Threads(2), LANE).unwrap();
    let sync = rest(sync, b);
    let (mut s, b, sealed) = setup();
    s.set_memory_limits(MemoryLimits { derived_cap: cap, ..roomy }).unwrap();
    let paused = s.work_trace().paused;
    let tail = s.take_lane(Lane::Tail, LANE).expect("the tail is due");
    if let Some(bulk) = s.take_lane(Lane::Bulk, LANE) {
        let r = s.finish_work(off(bulk).join().unwrap()).unwrap();
        assert_eq!(r.ran[1], 0, "the sealed stroke was computed in room the tail's worker out still holds: {r:?}");
    }
    assert!(s.is_evaluating(sealed));
    let r = s.finish_work(off(tail).join().unwrap()).unwrap();
    assert_eq!(r.published, 0, "the tail that yields was shown: {r:?}");
    assert!(s.work_trace().paused > paused, "the tail did not pause on its return");
    let bulk = s.take_lane(Lane::Bulk, LANE).expect("the sealed stroke is due in the room given back");
    let r = s.finish_work(off(bulk).join().unwrap()).unwrap();
    assert!(r.ran[1] >= 1 && !s.is_evaluating(sealed), "the sealed stroke was not computed: {r:?}");
    assert_eq!(rest(s, b), sync, "it rests otherwise than the synchronous path");
}

/// Fix round 2 (Codex 1): a batch its host could not start a worker for, handed back unstarted
/// (`WorkBatch::unstarted`), is not lost work: however many times, nothing is given up, its
/// reservations are released and its work is due again, and the stroke commits.
#[test]
fn a_batch_handed_back_unstarted_is_never_lost_work() {
    let mut s = session();
    let tx = sealed_stroke(&mut s);
    for _ in 0..=LOST_LIMIT {
        let batch = s.take_lane(Lane::Bulk, LANE).expect("the stored result is due again");
        s.finish_work(batch.unstarted()).unwrap();
        assert_eq!(s.work_reserved(), 0, "an unstarted batch kept its reservation");
    }
    let counts = s.lane_counts();
    assert_eq!((counts.given_up, counts.abandoned), (0, 0), "{counts:?}");
    assert!(counts.unstarted > u64::from(LOST_LIMIT), "{counts:?}");
    let batch = s.take_lane(Lane::Bulk, LANE).expect("the stored result is due again");
    s.finish_work(off(batch).join().unwrap()).unwrap();
    assert!(s.commit_ready().iter().any(|x| x.tx() == tx && matches!(x, Settled::Committed(_))), "the stroke did not commit");
}

/// A look lost under other packs is other work: neither what was lost before they changed nor a batch taken before and lost after
/// counts toward giving up the look made with these.
#[test]
fn looks_lost_under_other_packs_do_not_give_up_the_look_now_due() {
    let mut s = session();
    let land = square(&s);
    let lose = |s: &mut Session| drop(s.take_lane(Lane::Bulk, LANE).expect("the look is due"));
    for _ in 1..LOST_LIMIT {
        lose(&mut s);
    }
    let out = s.take_lane(Lane::Bulk, LANE).expect("the look is due");
    let more = std::sync::Arc::new(fantasymapcraft_engine::looks::shores_pack().unwrap());
    let packs = s.packs().iter().cloned().chain([more]).collect::<Vec<_>>();
    s.set_packs(packs).unwrap();
    drop(out);
    for _ in 1..LOST_LIMIT {
        lose(&mut s);
    }
    let batch = s.take_lane(Lane::Bulk, LANE).expect("the look is due still");
    s.finish_work(off(batch).join().unwrap()).unwrap();
    assert_eq!((s.lane_counts().given_up, s.look_state(land)), (0, Some(fantasymapcraft_engine::LookState::Ready)));
}

/// Fix round 2 (Codex 2): losses count toward the work lost, not its transaction. A stroke lost
/// twice, then rebased (the stroke beneath it withdrawn) while a third batch computes its earlier
/// work, that batch lost too: the rebased stroke, whose work was never lost, is not failed, and
/// commits.
#[test]
fn a_loss_of_work_staged_afresh_since_does_not_give_up_the_work_now_due() {
    let mut s = session();
    let first = sealed_stroke(&mut s);
    let land = square(&s);
    let (second, _) = draw(&mut s, StrokeTarget::Object(land), "land-rough", Mode::Add, &gesture(30, 200.0, 200.0, 0.4), None);
    // The first computed (the second, on the same land, waits for it), then the second lost twice.
    let alone = s.take_lane(Lane::Bulk, LANE).expect("the first is due");
    s.finish_work(off(alone).join().unwrap()).unwrap();
    assert!(!s.is_evaluating(first) && s.is_evaluating(second), "the first was not computed first");
    for _ in 0..2 {
        drop(s.take_lane(Lane::Bulk, LANE).expect("the second is due again"));
    }
    let third = s.take_lane(Lane::Bulk, LANE).expect("the second is due again");
    // Rebased while its third batch is out: the stroke beneath it withdrawn.
    s.withdraw(first).unwrap();
    assert!(s.is_evaluating(second));
    drop(third);
    s.finish_abandoned();
    assert_eq!(s.lane_counts().given_up, 0, "the rebased stroke was given up for its earlier work's losses");
    until_idle(&mut s, &Threads(2));
    assert!(s.settle().iter().any(|x| x.tx() == second && matches!(x, Settled::Committed(_))), "the rebased stroke did not commit");
}

/// #327: estimates above the lane cap do not discard paint or deep edits at the default budget.
#[test]
fn frame_commits_a_stroke_past_the_estimated_cap() {
    frame_commits_past_the_estimated_cap(false);
}

#[test]
fn frame_commits_a_deep_edit_past_the_estimated_cap() {
    frame_commits_past_the_estimated_cap(true);
}

fn frame_commits_past_the_estimated_cap(deep: bool) {
    let mut base = session();
    for _ in 0..2 {
        sealed_stroke(&mut base);
        assert!(base.settle().iter().all(|s| matches!(s, Settled::Committed(_))));
    }
    {
        let mut normal = base.clone();
        let tx = if deep {
            let land = square(&normal);
            let stroke = painted(&normal, land).1.entries[1].id();
            crate::admit(&registry(), &mut normal, "stroke.delete", json!({"object": land.raw(), "stroke": stroke.raw()})).unwrap().tx
        } else {
            sealed_stroke(&mut normal)
        };
        assert!(normal.is_evaluating(tx));
        let mut small = normal.clone();
        small.set_memory_limits(MemoryLimits { derived_cap: 1, ..MemoryLimits::default() }).unwrap();
        assert!(normal.stored_result_room() > small.memory_limits().derived_cap);
        small.stored_result_room();
        let inline = small.work_trace().inline;
        assert!(small.take_lane(Lane::Bulk, LANE).is_none());
        let outcomes = small.commit_ready_with_fallback();
        assert!(outcomes.iter().any(|s| s.tx() == tx && matches!(s, Settled::Committed(_))), "deep={deep}: {outcomes:?}");
        assert!(outcomes.iter().all(|s| matches!(s, Settled::Committed(_))), "nothing refused: {outcomes:?}");
        assert!(small.work_trace().inline > inline);
        until_idle(&mut normal, &Threads(2));
        assert!(normal.commit_ready_with_fallback().iter().any(|s| s.tx() == tx && matches!(s, Settled::Committed(_))));
        assert_eq!(small.map().unwrap().semantic_hash(), normal.map().unwrap().semantic_hash(), "deep={deep}");
    }
}

/// A temporary loss of room, including a batch's reservation, must not block a frame inline.
#[test]
fn frame_leaves_temporary_room_waits_on_the_lanes() {
    let mut s = session();
    let tx = sealed_stroke(&mut s);
    let inline = s.work_trace().inline;
    s.set_surface_bytes(s.memory_limits().budget);
    assert!(s.commit_ready_with_fallback().is_empty());
    assert!(s.is_evaluating(tx));
    assert_eq!(s.work_trace().inline, inline);
    s.set_surface_bytes(0);
    let batch = s.take_lane(Lane::Bulk, LANE).expect("room came back");
    s.set_memory_limits(MemoryLimits { derived_cap: 1, ..s.memory_limits() }).unwrap();
    assert!(s.commit_ready_with_fallback().is_empty(), "the batch is still out");
    assert_eq!(s.work_trace().inline, inline);
    s.finish_work(batch.run(&Threads(2))).unwrap();
    assert!(s.commit_ready_with_fallback().iter().any(|s| s.tx() == tx && matches!(s, Settled::Committed(_))));
    assert_eq!(s.work_trace().inline, inline);
}

#[test]
fn frame_never_computes_a_waiting_result_while_a_pen_is_down() {
    let mut s = session();
    let tx = sealed_stroke(&mut s);
    let (pen, _) = open_stroke(&mut s, 12);
    s.set_memory_limits(MemoryLimits { derived_cap: 1, ..s.memory_limits() }).unwrap();
    assert!(s.take_lane(Lane::Bulk, LANE).is_none());
    let inline = s.work_trace().inline;
    assert!(s.commit_ready_with_fallback().is_empty());
    assert!(s.is_evaluating(tx));
    assert_eq!(s.work_trace().inline, inline);
    pen.cancel(&mut s).unwrap();
    assert!(s.take_lane(Lane::Bulk, LANE).is_none());
    assert!(s.commit_ready_with_fallback().iter().any(|s| s.tx() == tx && matches!(s, Settled::Committed(_))));
    assert!(s.work_trace().inline > inline);
}

#[test]
fn frame_waits_for_another_strokes_final_then_finishes() {
    let mut s = session();
    let land = square(&s);
    let (first, _) = draw(&mut s, StrokeTarget::Object(land), "land-rough", Mode::Add, &gesture(30, 230.0, 60.0, 0.0), None);
    s.set_wet_tails(true);
    let (second, _) = draw(&mut s, new_land(), "land-rough", Mode::Add, &gesture(30, 400.0, 60.0, 0.0), None);
    let final_batch = s.take_lane(Lane::Tail, LANE).expect("the younger stroke's final is due");
    s.set_memory_limits(MemoryLimits { derived_cap: 1, ..s.memory_limits() }).unwrap();
    assert!(s.take_lane(Lane::Bulk, LANE).is_none());
    let inline = s.work_trace().inline;
    assert!(s.commit_ready_with_fallback().is_empty());
    assert!(s.is_evaluating(first));
    assert_eq!(s.work_trace().inline, inline);
    s.finish_work(final_batch.run(&Threads(2))).unwrap();
    let mut committed = Vec::new();
    for _ in 0..2 {
        assert!(s.take_lane(Lane::Bulk, LANE).is_none());
        committed.extend(s.commit_ready_with_fallback());
    }
    assert_eq!(committed.iter().map(Settled::tx).collect::<Vec<_>>(), [first, second]);
    assert!(committed.iter().all(|x| matches!(x, Settled::Committed(_))), "{committed:?}");
    assert!(s.work_trace().inline > inline);
}
