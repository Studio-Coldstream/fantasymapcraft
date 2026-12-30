//! Sealed land strokes' final revisions (#328 PR 3b1): with wet tails on, a land stroke's tail
//! worker moves into a final at its seal, which the tail lane computes over the finished chain and
//! keeps while the stroke is pending; claims keep a published final past its commit. Finals change
//! nothing committed.

use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_engine::{Authority, Call, Caller, FinalRefused, FinalState, FinalUnmade, LOST_LIMIT, Lane, MemoryLimits, WorkBatch, WorkDone};

use super::*;

const LANE: WorkBudget = WorkBudget { max_jobs: 8, backlog: 1024 };

/// A session with wet tails on.
fn wet() -> Session {
    let mut s = session();
    s.set_wet_tails(true);
    s
}

fn take(s: &mut Session, lane: Lane) -> Option<WorkBatch> {
    s.take_work(lane, LANE).expect("the budget is accepted")
}

/// Runs `batch` on a thread of its own, as the editor's lane worker does.
fn run(batch: WorkBatch) -> WorkDone {
    std::thread::spawn(move || batch.run(&Threads(2))).join().unwrap()
}

fn start(target: StrokeTarget, id: &str) -> StrokeStart {
    StrokeStart { target, brush: brush(id), mode: Mode::Add, device: Device::Mouse, seed: None, roughness: Some(2.5) }
}

/// An open `land-rough` stroke on `target`, fed `samples` six at a time, its tail computed after
/// each push when `warm`.
fn open(s: &mut Session, target: impl FnOnce(&Session) -> StrokeTarget, samples: &[Sample], warm: bool) -> StrokeSession {
    let target = target(s);
    let mut b = StrokeSession::begin(s, start(target, "land-rough"), &ui()).unwrap();
    for chunk in samples.chunks(6) {
        b.push(s, chunk).unwrap();
        if warm {
            s.work(&Threads(2), LANE).unwrap();
        }
    }
    b
}

/// [`open`], sealed: its transaction.
fn sealed(s: &mut Session, target: impl FnOnce(&Session) -> StrokeTarget, samples: &[Sample], warm: bool) -> TxId {
    let b = open(s, target, samples, warm);
    let tx = b.tx();
    b.seal(s).unwrap();
    tx
}

/// The square, as a stroke's target.
fn on_square(s: &Session) -> StrokeTarget {
    StrokeTarget::Object(square(s))
}

/// Calls `work` until `tx`'s final is no longer due or out; its state then.
fn until_final(s: &mut Session, tx: TxId) -> Option<FinalState> {
    for _ in 0..50 {
        match s.final_state(tx) {
            Some(FinalState::Due | FinalState::Out | FinalState::Retry | FinalState::AwaitsOpen) => {
                s.work(&Threads(2), LANE).unwrap();
            }
            other => return other,
        }
    }
    panic!("the final of {tx:?} did not come to rest: {:?}", s.final_state(tx));
}

/// The stored outline of committed `object`.
fn outline_of(s: &Session, object: ObjectId) -> Outline {
    painted(s, object).1.outline
}

/// The committed map's semantic hash once every edit settled.
fn settled_hash(s: &mut Session) -> Option<fantasymapcraft_doc::SemanticHash> {
    until_idle(s, &Threads(2));
    for x in s.settle() {
        assert!(matches!(x, Settled::Committed(_)), "{x:?}");
    }
    s.map().map(|m| m.semantic_hash())
}

/// Two land strokes sealed on two objects, each with a local final: each stored result waits
/// for its own final and is applied in that final's cell index, never the other's; both commit as
/// they do with wet tails off.
#[test]
fn two_sealed_strokes_in_flight_keep_their_own_finals_and_cells() {
    let scenario = |wet_tails: bool| {
        let mut s = session();
        let (other, _) = draw(&mut s, new_land(), "land-rough", Mode::Add, &gesture(40, 600.0, 600.0, 0.4), None);
        let other = committed_object(&settled_after(&mut s), other);
        s.set_wet_tails(wet_tails);
        let first = sealed(&mut s, on_square, &gesture(40, 230.0, 60.0, 0.0), true);
        // Drawn with no call between its samples: the tail lane would take the first final then.
        let second = sealed(&mut s, move |_: &Session| StrokeTarget::Object(other), &gesture(40, 640.0, 620.0, 0.3), false);
        if wet_tails {
            assert!(s.final_blocks(first) && s.final_blocks(second), "finals with a worker or a look edge run locally and hold their stored results");
            // One job a batch on the tail lane, the oldest final first; the bulk pick skips both
            // stored results while their finals run locally.
            s.work(&Threads(2), LANE).unwrap();
            assert_eq!(s.final_state(first), Some(FinalState::Published));
            assert!(s.is_evaluating(second), "the second stroke's stored result was computed before its local final");
            assert!(s.final_blocks(second));
            s.work(&Threads(2), LANE).unwrap();
            assert_eq!(s.final_state(second), Some(FinalState::Published));
            assert!(!s.is_evaluating(first), "the first stored result waited past its published final");
        }
        settled_hash(&mut s)
    };
    assert_eq!(scenario(true), scenario(false), "finals changed what is committed");
}

/// Settles everything; what settled.
fn settled_after(s: &mut Session) -> Vec<Settled> {
    until_idle(s, &Threads(2));
    s.settle()
}

/// Pen-up with no input after it: the tail lane still has the final to take (not quiet).
#[test]
fn a_final_is_taken_after_pen_up_with_no_more_input() {
    let mut s = wet();
    let tx = sealed(&mut s, on_square, &gesture(40, 230.0, 60.0, 0.0), true);
    assert!(s.finals_due());
    let batch = take(&mut s, Lane::Tail).expect("the final is due on the tail lane");
    assert_eq!(s.final_state(tx), Some(FinalState::Out));
    s.finish_work(run(batch)).unwrap();
    assert_eq!(s.final_state(tx), Some(FinalState::Published));
    assert!(s.sealed_tail(tx).is_some());
    assert!(take(&mut s, Lane::Tail).is_none(), "nothing more is due on the tail lane");
}

/// E1, S1: every revision fed was computed before pen-up (fed equals computed). The final's take
/// uses a revision above them all, so its worker never refuses it as stale.
#[test]
fn a_warm_final_publishes_after_every_revision_was_computed() {
    let mut s = wet();
    let b = open(&mut s, on_square, &gesture(40, 230.0, 60.0, 0.0), true);
    until_idle(&mut s, &Threads(2));
    assert!(take(&mut s, Lane::Tail).is_none(), "every revision fed is computed");
    let tx = b.tx();
    b.seal(&mut s).unwrap();
    assert_eq!(until_final(&mut s, tx), Some(FinalState::Published));
    assert_eq!(s.lane_counts().finals_refused_other, 0);
}

/// A stroke that never fed a tail (sealed at the sample limit inside one push, its continuation
/// opened after it) gets a final from its feed, and it is published.
#[test]
fn a_stroke_with_no_tail_gets_a_final_from_its_feed() {
    let mut s = wet();
    let n = usize::try_from(fantasymapcraft_engine::stroke::STROKE_SAMPLE_LIMIT).unwrap() + 20;
    let square = on_square(&s);
    let mut b = StrokeSession::begin(&mut s, start(square, "land-rough"), &ui()).unwrap();
    let first = b.tx();
    let samples: Vec<Sample> = (0..n)
        .map(|i| gesture(1, 230.0 + 0.2 * i as f64, 60.0 + 0.05 * i as f64, 0.0)[0])
        .enumerate()
        .map(|(i, mut x)| {
            x.t_ms = 8.0 * i as f64;
            x
        })
        .collect();
    b.push(&mut s, &samples).unwrap();
    assert_ne!(b.tx(), first, "the push crossed the sample limit");
    assert_eq!(s.final_state(first), Some(FinalState::Due), "the stroke sealed inside the push has a final");
    assert_eq!(until_final(&mut s, first), Some(FinalState::Published));
    b.cancel(&mut s).unwrap();
}

/// S4: a stroke that is not land has no tail, and no final: nothing is taken for it.
#[test]
fn a_mark_stroke_gets_no_final() {
    let mut s = wet();
    let (tx, _) = draw(&mut s, new_marks(), "dry", Mode::Add, &gesture(40, 60.0, 60.0, 0.3), None);
    assert_eq!(s.final_state(tx), None);
    assert!(!s.finals_due());
    assert!(take(&mut s, Lane::Tail).is_none(), "a take for a stroke with no tail");
    until_idle(&mut s, &Threads(2));
    let counts = s.lane_counts();
    assert_eq!((counts.finals_refused_other, counts.finals_published, counts.taken[0]), (0, 0, 0), "{counts:?}");
}

/// How the open revision out at the seal comes home ([`seal_during_a_held_open_revision`]).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Home {
    Success,
    Error,
    Unstarted,
    Cancelled,
    Abandoned,
    Withdrawn,
    /// Run, its local derivation made to miss (`Session::set_tail_local_miss`, Ember 5a).
    LocalMiss,
}

/// Codex 3: a stroke sealed while its open revision is out on the tail lane. Its final waits for
/// it (blocking its stored result only if that job is local, S5) and takes its worker when it
/// comes home, however it comes home; then a second stroke seals and gets its own final. Every
/// stroke commits as with wet tails off.
fn seal_during_a_held_open_revision(home: Home, local: bool) {
    let mut s = wet();
    // Whole: a new object (no look edge to hand a new worker); local: the square, warm.
    let target = if local { on_square(&s) } else { new_land() };
    let target = move |_: &Session| target;
    // Whole: an edge budget the worker cannot meet; local: its job made to fail (a local job
    // needs no edge of its own to fail on).
    if home == Home::Error && !local {
        s.set_tail_edge_budget(Some(fantasymapcraft_region::EdgeBudget { max_samples: 1, ..fantasymapcraft_region::EdgeBudget::default() }));
    }
    let mut b = open(&mut s, target, &gesture(40, 230.0, 60.0, 0.0), local);
    b.push(&mut s, &gesture(46, 230.0, 60.0, 0.0)[40..]).unwrap();
    s.set_tail_local_miss(home == Home::LocalMiss);
    s.set_tail_local_fail(home == Home::Error && local);
    let batch = take(&mut s, Lane::Tail).expect("the open revision is due");
    s.set_tail_local_miss(false);
    s.set_tail_local_fail(false);
    let tx = b.tx();
    b.seal(&mut s).unwrap();
    assert_eq!(s.final_state(tx), Some(FinalState::AwaitsOpen));
    assert_eq!(s.final_blocks(tx), local, "the final blocks its stored result as the job out is local");
    s.set_tail_edge_budget(None);
    let token = batch.token();
    match home {
        Home::Success | Home::Error | Home::LocalMiss => {
            s.finish_work(run(batch)).unwrap();
            // Spark 10: a local worker home still blocks; one home with an error no longer does.
            match home {
                Home::Success => assert_eq!(s.final_blocks(tx), local, "the worker came home and the final's block changed"),
                Home::Error => assert!(!s.final_blocks(tx), "a final whose open revision failed holds back its stored result"),
                _ => {}
            }
        }
        Home::Unstarted => {
            s.finish_work(batch.unstarted()).unwrap();
        }
        Home::Cancelled => {
            s.cancel_work(token).unwrap();
            {
                s.finish_work(run(batch)).unwrap();
            };
        }
        Home::Abandoned => drop(batch),
        Home::Withdrawn => {
            s.withdraw(tx).unwrap();
            assert_eq!(s.final_state(tx), None);
            {
                s.finish_work(run(batch)).unwrap();
            };
        }
    }
    if matches!(home, Home::Unstarted | Home::Cancelled) {
        // Ember 1: its worker came home charged as it left, as a seal with nothing out leaves it.
        assert_eq!(derived(&mut s), sealed_at_rest(local), "{home:?}: the awaited worker came home charged otherwise");
    }
    if home == Home::LocalMiss {
        assert_eq!(s.final_state(tx), Some(FinalState::Due));
        assert!(!s.final_blocks(tx), "a final whose open revision missed locally holds back its stored result");
    }
    if home == Home::Abandoned {
        assert!(take(&mut s, Lane::Tail).is_some_and(|b| {
            s.finish_work(run(b)).unwrap();
            true
        }));
        assert_eq!(s.lane_counts().given_up, 0);
    }
    if home != Home::Withdrawn {
        assert_ne!(s.final_state(tx), Some(FinalState::AwaitsOpen), "the final still waits for a worker that came home");
        assert_eq!(until_final(&mut s, tx), Some(FinalState::Published), "{home:?}");
    }
    let second = sealed(&mut s, on_square, &gesture(30, 260.0, 90.0, 0.1), true);
    assert_eq!(until_final(&mut s, second), Some(FinalState::Published), "{home:?}: the second stroke's final");
    let settled = settled_after(&mut s);
    assert!(settled.iter().all(|x| matches!(x, Settled::Committed(_))), "{home:?}: {settled:?}");
    assert_eq!(s.work_reserved(), 0);
}

/// What [`seal_during_a_held_open_revision`]'s session is charged once sealed with nothing out
/// (its open revision never taken): the charge a worker coming home unrun must leave.
fn sealed_at_rest(local: bool) -> u64 {
    let mut s = wet();
    let target = if local { on_square(&s) } else { new_land() };
    let mut b = open(&mut s, move |_: &Session| target, &gesture(40, 230.0, 60.0, 0.0), local);
    b.push(&mut s, &gesture(46, 230.0, 60.0, 0.0)[40..]).unwrap();
    b.seal(&mut s).unwrap();
    derived(&mut s)
}

#[test]
fn seal_during_a_held_open_revision_local_miss() {
    seal_during_a_held_open_revision(Home::LocalMiss, true);
}

#[test]
fn seal_during_a_held_open_revision_success() {
    seal_during_a_held_open_revision(Home::Success, true);
    seal_during_a_held_open_revision(Home::Success, false);
}

#[test]
fn seal_during_a_held_open_revision_error() {
    seal_during_a_held_open_revision(Home::Error, false);
    seal_during_a_held_open_revision(Home::Error, true);
}

#[test]
fn seal_during_a_held_open_revision_unstarted() {
    seal_during_a_held_open_revision(Home::Unstarted, true);
}

#[test]
fn seal_during_a_held_open_revision_cancelled() {
    seal_during_a_held_open_revision(Home::Cancelled, true);
}

#[test]
fn seal_during_a_held_open_revision_abandoned() {
    seal_during_a_held_open_revision(Home::Abandoned, true);
}

#[test]
fn seal_during_a_held_open_revision_withdrawn() {
    seal_during_a_held_open_revision(Home::Withdrawn, true);
}

/// A final whose batch is dropped every time (its worker panics) is counted as its own lost
/// work, not the open tail's, and is unmade after [`LOST_LIMIT`] losses; its stroke still commits.
#[test]
fn a_final_lost_every_time_is_unmade_after_the_limit() {
    let mut s = wet();
    let tx = sealed(&mut s, on_square, &gesture(40, 230.0, 60.0, 0.0), true);
    let mut takes = 0;
    while s.lane_counts().finals_unmade_lost == 0 {
        let batch = take(&mut s, Lane::Tail).expect("the lost final is due again");
        assert_eq!(s.final_state(tx), Some(FinalState::Out));
        drop(batch);
        takes += 1;
        assert!(takes <= LOST_LIMIT as usize, "a final lost {takes} times is still taken");
        s.finish_abandoned();
    }
    assert_eq!(takes, LOST_LIMIT as usize);
    assert_eq!(s.final_state(tx), Some(FinalState::Unmade(FinalUnmade::Lost)));
    assert!(!s.finals_due() && !s.final_blocks(tx));
    // Spark 2: a call's end retries what room freed for; a final given up is not one of them.
    s.work(&Threads(2), LANE).unwrap();
    assert_eq!(s.final_state(tx), Some(FinalState::Unmade(FinalUnmade::Lost)), "a final given up was retried");
    let settled = settled_after(&mut s);
    assert!(settled.iter().any(|x| x.tx() == tx && matches!(x, Settled::Committed(_))), "{settled:?}");
}

/// What the scheduler is charged, measured now.
fn derived(s: &mut Session) -> u64 {
    s.measure_memory();
    s.memory().derived
}

/// A final's batch handed back unstarted (or cancelled before its job ran) is no loss: its
/// worker comes home (charged as before), it is due as it was and still blocks; the next take
/// publishes it and the stored result commits.
fn a_final_not_run_is_taken_again(cancel: bool) {
    let mut s = wet();
    let tx = sealed(&mut s, on_square, &gesture(40, 230.0, 60.0, 0.0), true);
    assert!(s.final_blocks(tx));
    let before = derived(&mut s);
    let batch = take(&mut s, Lane::Tail).unwrap();
    let done = if cancel {
        s.cancel_work(batch.token()).unwrap();
        run(batch)
    } else {
        batch.unstarted()
    };
    s.finish_work(done).unwrap();
    assert_eq!(s.final_state(tx), Some(FinalState::Due));
    assert!(s.final_blocks(tx), "a final not run holds back its stored result as before");
    assert_eq!(derived(&mut s), before, "its worker did not come home as it left");
    let batch = take(&mut s, Lane::Tail).expect("taken again");
    s.finish_work(run(batch)).unwrap();
    assert_eq!(s.final_state(tx), Some(FinalState::Published));
    let settled = settled_after(&mut s);
    assert!(settled.iter().any(|x| x.tx() == tx && matches!(x, Settled::Committed(_))), "{settled:?}");
}

#[test]
fn a_final_handed_back_unstarted_keeps_its_worker_state_and_block() {
    a_final_not_run_is_taken_again(false);
}

/// S2: `unrun` of a final's job (a cancel) restores it as an unstarted batch does.
#[test]
fn a_final_cancelled_while_out_is_taken_again() {
    a_final_not_run_is_taken_again(true);
}

/// A cold look (a new object, no worker, no look edge to hand one): the final's run is whole and
/// never holds back its stored result, which the bulk lane takes at once.
#[test]
fn a_whole_final_does_not_hold_back_its_stored_result() {
    let mut s = wet();
    let tx = sealed(&mut s, |_: &Session| new_land(), &gesture(40, 230.0, 60.0, 0.0), false);
    assert_eq!(s.final_state(tx), Some(FinalState::Due));
    assert!(!s.final_blocks(tx));
    let tail = take(&mut s, Lane::Tail).expect("the final is due");
    assert!(!s.final_blocks(tx), "a whole final out holds back its stored result");
    let bulk = take(&mut s, Lane::Bulk).expect("the stored result is taken beside the whole final");
    s.finish_work(run(bulk)).unwrap();
    assert!(!s.is_evaluating(tx));
    s.finish_work(run(tail)).unwrap();
    assert_eq!(s.final_state(tx), Some(FinalState::Published));
}

/// N15: a final whose run does not fit the room is unmade, without holding back its stored
/// result; once room frees it is retried and published while its stroke is pending.
#[test]
fn a_final_without_room_is_unmade_and_retried_when_room_frees() {
    let mut s = wet();
    let tx = sealed(&mut s, |_: &Session| new_land(), &gesture(60, 230.0, 60.0, 0.0), false);
    let limits = s.memory_limits();
    let charged = derived(&mut s);
    s.set_memory_limits(MemoryLimits { derived_cap: charged + charged / 50, ..limits }).unwrap();
    s.work(&Threads(2), LANE).unwrap();
    assert_eq!(s.final_state(tx), Some(FinalState::Unmade(FinalUnmade::Room)));
    assert!(!s.final_blocks(tx) && !s.finals_due());
    s.set_memory_limits(limits).unwrap();
    s.work(&Threads(2), LANE).unwrap();
    assert_eq!(s.final_state(tx), Some(FinalState::Retry), "room freed, the final is not retried");
    assert!(!s.final_blocks(tx), "a retry holds back its stored result");
    assert_eq!(until_final(&mut s, tx), Some(FinalState::Published));
    assert!(s.state(tx) == Some(TxState::Sealed), "published while its stroke is pending");
    assert_eq!(s.lane_counts().finals_unmade_room, 1);
}

/// E2: settle stops before a stroke whose whole final is out (a cold look: a local one would
/// pass with settle computing the stored result beside it), so the host's drain has a batch to
/// wait for; a final only due is dropped, and its stroke commits.
#[test]
fn settle_waits_for_a_whole_final_out_and_drops_a_due_one() {
    let mut s = wet();
    let tx = sealed(&mut s, |_: &Session| new_land(), &gesture(40, 230.0, 60.0, 0.0), false);
    let batch = take(&mut s, Lane::Tail).unwrap();
    assert!(!s.final_blocks(tx));
    let limits = s.memory_limits();
    s.set_memory_limits(MemoryLimits { derived_cap: 1, ..limits }).unwrap();
    let inline = s.work_trace().inline;
    assert!(s.commit_ready_with_fallback().is_empty(), "the final is still out");
    assert_eq!(s.work_trace().inline, inline);
    s.set_memory_limits(limits).unwrap();
    assert!(s.settle().iter().all(|x| x.tx() != tx), "settle committed beside the final out");
    assert!(s.is_evaluating(tx), "settle computed the stored result beside the final out");
    assert!(s.awaits_work_out(), "the drain has no batch to wait for");
    s.finish_work(run(batch)).unwrap();
    assert!(s.settle().iter().any(|x| x.tx() == tx && matches!(x, Settled::Committed(_))));
    // Due, never taken: dropped, and the stroke commits at once.
    let due = sealed(&mut s, on_square, &gesture(40, 230.0, 60.0, 0.0), true);
    assert_eq!(s.final_state(due), Some(FinalState::Due));
    assert!(s.settle().iter().any(|x| x.tx() == due && matches!(x, Settled::Committed(_))));
    assert_eq!(s.final_state(due), None);
}

/// E3: an earlier stroke's stored result lands while a later stroke's final is out over the
/// object as that earlier stroke's placeholder left it. The final comes home over a base no longer
/// beneath the stroke: not published, but due again and published over the object as it stands.
#[test]
fn a_final_out_over_a_rebased_base_is_not_published() {
    let mut s = session();
    let earlier = sealed(&mut s, on_square, &gesture(40, 230.0, 60.0, 0.0), false);
    s.set_wet_tails(true);
    let later = sealed(&mut s, on_square, &gesture(40, 250.0, 80.0, 0.1), false);
    let batch = take(&mut s, Lane::Tail).expect("the later final is due");
    let settled = s.commit_next().expect("the earlier stroke commits");
    assert_eq!(settled.tx(), earlier);
    s.finish_work(run(batch)).unwrap();
    assert_eq!(s.final_state(later), Some(FinalState::Due), "a final computed over another base was published");
    assert_eq!(until_final(&mut s, later), Some(FinalState::Published));
    assert!(s.sealed_tail(later).is_some());
}

/// E7, S7: a published final whose base is staged again (the earlier stroke's stored result
/// lands) is never served stale, and is computed again over the object as it stands.
#[test]
fn a_published_final_is_rebuilt_after_a_rebase() {
    let mut s = session();
    let earlier = sealed(&mut s, on_square, &gesture(40, 230.0, 60.0, 0.0), false);
    s.set_wet_tails(true);
    let later = sealed(&mut s, on_square, &gesture(40, 250.0, 80.0, 0.1), false);
    let batch = take(&mut s, Lane::Tail).unwrap();
    s.finish_work(run(batch)).unwrap();
    assert_eq!(s.final_state(later), Some(FinalState::Published));
    let first = s.sealed_tail(later).expect("published over the earlier stroke's placeholder");
    // The earlier stroke's stored result lands: the later stroke is staged over it.
    assert_eq!(s.commit_next().map(|x| x.tx()), Some(earlier));
    assert_ne!(s.final_state(later), Some(FinalState::Published), "a published final over a base gone is kept");
    assert!(s.sealed_tail(later).is_none(), "a stale final is served");
    assert_eq!(until_final(&mut s, later), Some(FinalState::Published), "the final is not made again");
    let again = s.sealed_tail(later).expect("rebuilt");
    assert!(!Arc::ptr_eq(&first, &again));
}

/// A new object's claimed final: kept past its own commit (its object re-keyed to the committed
/// id), dropped by the next commit that writes that object.
#[test]
fn a_claim_survives_its_own_commit_through_the_rekey_and_dies_at_the_next_commit_on_its_object() {
    let mut s = wet();
    let tx = sealed(&mut s, |_: &Session| new_land(), &gesture(40, 230.0, 60.0, 0.0), false);
    assert!(!s.claim_sealed_tail(tx), "a final not yet published is claimed");
    assert_eq!(until_final(&mut s, tx), Some(FinalState::Published));
    assert!(s.claim_sealed_tail(tx));
    let settled = settled_after(&mut s);
    let object = committed_object(&settled, tx);
    assert!(s.sealed_tail(tx).is_some(), "the claim died at its own commit");
    // Another object's commit leaves it.
    let (other, _) = draw(&mut s, new_land(), "land-rough", Mode::Add, &gesture(30, 600.0, 600.0, 0.4), None);
    assert!(settled_after(&mut s).iter().any(|x| x.tx() == other));
    assert!(s.sealed_tail(tx).is_some(), "a commit on another object ended the claim");
    let next = sealed(&mut s, move |_: &Session| StrokeTarget::Object(object), &gesture(30, 260.0, 80.0, 0.2), false);
    assert!(settled_after(&mut s).iter().any(|x| x.tx() == next));
    assert!(s.sealed_tail(tx).is_none(), "the claim outlived the next commit on its object");
}

/// E4: two strokes on one object, both finals claimed, committed in one `commit_ready` call:
/// only the second claim is left after the call.
#[test]
fn two_commits_on_one_object_in_one_call_leave_only_the_second_claim() {
    let mut s = wet();
    let first = sealed(&mut s, on_square, &gesture(40, 230.0, 60.0, 0.0), true);
    let second = sealed(&mut s, on_square, &gesture(40, 250.0, 80.0, 0.1), true);
    until_idle(&mut s, &Threads(2));
    assert!(s.claim_sealed_tail(first) && s.claim_sealed_tail(second));
    let settled = s.commit_ready();
    assert!([first, second].iter().all(|tx| settled.iter().any(|x| x.tx() == *tx && matches!(x, Settled::Committed(_)))), "{settled:?}");
    assert!(s.sealed_tail(first).is_none(), "the first claim outlived the second commit on its object");
    assert!(s.sealed_tail(second).is_some());
    s.release_sealed_tail(second);
    assert!(s.sealed_tail(second).is_none());
}

/// Hosts that never turn wet tails on (the CLI, MCP) keep nothing: no final, no take, and the
/// scheduler holds what it holds with them off however many strokes pass.
#[test]
fn with_wet_tails_off_nothing_is_retained() {
    let run = |wet_tails: bool| {
        let mut s = session();
        s.set_wet_tails(wet_tails);
        let mut finals = 0;
        for i in 0..200 {
            let tx = sealed(&mut s, on_square, &gesture(8, 230.0 + f64::from(i % 20), 60.0 + f64::from(i / 20), 0.0), false);
            finals += usize::from(s.final_state(tx).is_some());
            s.work(&Threads(2), LANE).unwrap();
            s.settle();
        }
        until_idle(&mut s, &Threads(2));
        (finals, derived(&mut s), s.lane_counts().taken[0])
    };
    let (finals, off, taken) = run(false);
    assert_eq!((finals, taken), (0, 0), "a final, or a tail take, with wet tails off");
    let (finals, on, _) = run(true);
    assert_eq!(finals, 200);
    assert_eq!(on, off, "finals of committed strokes are retained");
}

/// S12: wet tails turned off while a final is out: the final is dropped at once, and its worker,
/// home, goes into no final (its cell index kept for its target); the stroke commits.
#[test]
fn turning_wet_tails_off_with_a_final_out_drops_it_on_return() {
    let mut s = wet();
    let tx = sealed(&mut s, on_square, &gesture(40, 230.0, 60.0, 0.0), true);
    let batch = take(&mut s, Lane::Tail).unwrap();
    s.set_wet_tails(false);
    assert_eq!(s.final_state(tx), None);
    s.finish_work(run(batch)).unwrap();
    assert_eq!(s.final_state(tx), None, "the worker came home into a dropped final");
    assert!(s.kept_cells().is_some_and(|(o, _)| o == square(&s)), "the worker's index was not kept for its target");
    let settled = settled_after(&mut s);
    assert!(settled.iter().any(|x| x.tx() == tx && matches!(x, Settled::Committed(_))));
}

/// E6 (the CLI's path: a withdrawal, then `work` alone): a stroke on a new object is withdrawn,
/// and the later stroke on that object fails in the rebase; its final is swept by the scheduler's
/// next call, never taken, its charge gone.
#[test]
fn a_withdrawn_strokes_final_is_swept_by_work_alone() {
    let mut s = wet();
    let b = open(&mut s, |_: &Session| new_land(), &gesture(40, 230.0, 60.0, 0.0), false);
    let first = b.tx();
    let value = b.seal(&mut s).unwrap().value;
    let object = ObjectId::from_raw(value["ids"]["object"].as_u64().unwrap()).unwrap();
    let later = sealed(&mut s, move |_: &Session| StrokeTarget::Object(object), &gesture(30, 250.0, 70.0, 0.1), false);
    assert_eq!(s.final_state(later), Some(FinalState::Due));
    s.withdraw(first).unwrap();
    assert_ne!(s.state(later), Some(TxState::Sealed), "the later stroke failed with its object gone");
    s.work(&Threads(2), LANE).unwrap();
    assert_eq!(s.final_state(later), None, "the failed stroke's final is kept");
    assert_eq!(s.lane_counts().taken[0], 0, "a final of a failed stroke was taken");
}

/// A final over the finished chain, without calm, is the stroke's stored outline, and its edge
/// is the committed object's edge derived afresh: a warm local final, a cold whole one, and one
/// made again after a rebase.
#[test]
fn the_final_equals_the_stored_outline() {
    let check = |s: &mut Session, tx: TxId, when: &str| {
        assert_eq!(until_final(s, tx), Some(FinalState::Published), "{when}");
        let tail = s.sealed_tail(tx).unwrap_or_else(|| panic!("{when}: none"));
        assert!(s.claim_sealed_tail(tx));
        let settled = settled_after(s);
        let object = committed_object(&settled, tx);
        assert!(tail.outline == outline_of(s, object), "{when}: the final's outline is not the stored outline");
        assert!(!tail.calmed, "{when}: the final was calmed");
        // Dry: the committed object's edge derived afresh, as its look is.
        let map = s.view().0.unwrap();
        let pack = development_pack().unwrap();
        let painted = painted(s, object).1;
        let (styles, _) = edge_styles(&painted, |b: &BrushRef| pack.brush(b.id.as_str()).filter(|r| r.version == b.version)).unwrap();
        let dry = derive_edge(&painted.outline, &styles, Lod::FULL, &map.meta().limits, &EdgeBudget::default(), None).unwrap();
        assert!(tail.detailed.rings().eq(dry.rings()), "{when}: the final's edge is not the dry edge");
    };
    let mut s = wet();
    let warm = sealed(&mut s, on_square, &gesture(40, 230.0, 60.0, 0.0), true);
    assert!(s.final_blocks(warm), "a warm final runs locally");
    check(&mut s, warm, "warm");
    let cold = sealed(&mut s, |_: &Session| new_land(), &gesture(40, 600.0, 600.0, 0.4), false);
    assert!(!s.final_blocks(cold));
    check(&mut s, cold, "cold");
    s.set_wet_tails(false);
    let earlier = sealed(&mut s, on_square, &gesture(40, 300.0, 60.0, 0.0), false);
    s.set_wet_tails(true);
    let rebased = sealed(&mut s, on_square, &gesture(40, 320.0, 80.0, 0.1), false);
    s.work(&Threads(2), LANE).unwrap();
    assert_eq!(s.commit_next().map(|x| x.tx()), Some(earlier));
    check(&mut s, rebased, "rebased");
}

/// E9: a final refused by the rough edge's budget is said to be, not classified by its text.
#[test]
fn an_edge_budget_refusal_is_refused_edge_budget() {
    let mut s = wet();
    s.set_tail_edge_budget(Some(fantasymapcraft_region::EdgeBudget { max_samples: 1, ..fantasymapcraft_region::EdgeBudget::default() }));
    let tx = sealed(&mut s, on_square, &gesture(40, 230.0, 60.0, 0.0), false);
    assert_eq!(until_final(&mut s, tx), Some(FinalState::Refused(FinalRefused::EdgeBudget)));
    assert_eq!(s.lane_counts().finals_refused_edge_budget, 1);
    let settled = settled_after(&mut s);
    assert!(settled.iter().any(|x| x.tx() == tx && matches!(x, Settled::Committed(_))), "the refusal held back the commit");
}

/// S3: a close with a stroke whose final is due (never taken) finishes its barrier: the commit
/// drops the final it would otherwise wait for, and the stroke is committed.
#[test]
fn close_with_a_due_final_finishes_its_barrier() {
    struct Still;
    impl fantasymapcraft_base::WallClock for Still {
        fn unix_ms(&self) -> i64 {
            1_800_000_000_000
        }
    }
    let stamp = fantasymapcraft_format::Stamp::new("fantasymapcraft-test", 0, 0).unwrap();
    let fs = fantasymapcraft_testkit::memfs::MemFs::new();
    let mut s = wet();
    let folder = fantasymapcraft_base::io::OwnedDir::new(Box::new(fs.dir("recovery")));
    s.attach(folder, fantasymapcraft_engine::DurableOptions::new(stamp.clone(), Arc::new(Still))).unwrap();
    let tx = sealed(&mut s, on_square, &gesture(40, 230.0, 60.0, 0.0), true);
    assert_eq!(s.final_state(tx), Some(FinalState::Due));
    let closed = s.close(None, &stamp).expect("the close barrier finishes");
    assert!(closed.settled.iter().any(|x| x.tx() == tx && matches!(x, Settled::Committed(_))), "{closed:?}");
}

/// S2, Ember 4: a claimed final is never served under brush inputs other than those it was
/// computed under: not converted at its commit after a reload, nor read after one past it.
#[test]
fn a_claim_is_never_served_under_other_brush_inputs() {
    let other = || [crate::test_pack(), development_pack().unwrap(), land_pack("steady", "land-steady", 40.0)];
    let mut s = wet();
    let tx = sealed(&mut s, on_square, &gesture(40, 230.0, 60.0, 0.0), true);
    assert_eq!(until_final(&mut s, tx), Some(FinalState::Published));
    assert!(s.claim_sealed_tail(tx));
    // Another pack loaded before the commit.
    let mut s = s.with_packs(other());
    assert!(s.sealed_tail(tx).is_none(), "a final is served under other brush inputs");
    assert!(settled_after(&mut s).iter().any(|x| x.tx() == tx && matches!(x, Settled::Committed(_))));
    assert!(s.sealed_tail(tx).is_none(), "a claim made under other brush inputs is served past its commit");
    // Claimed and committed under the inputs in force, then another pack loaded.
    let mut s = wet();
    let tx = sealed(&mut s, on_square, &gesture(40, 230.0, 60.0, 0.0), true);
    assert_eq!(until_final(&mut s, tx), Some(FinalState::Published));
    assert!(s.claim_sealed_tail(tx));
    assert!(settled_after(&mut s).iter().any(|x| x.tx() == tx));
    assert!(s.sealed_tail(tx).is_some(), "the claim died at its own commit");
    let s = s.with_packs(other());
    assert!(s.sealed_tail(tx).is_none(), "a claim is served after the brush inputs changed");
}

/// T1: a claim kept through a commit whose remap re-keys derived ids (a polygon fill admitted
/// before the stroke, its entry's provisional id re-keyed when it commits, the stroke staged
/// again over it): the claim lasts through the stroke's own commit and dies at the next commit
/// on its object. An object id itself is never re-keyed (a patch refuses a derived object id).
#[test]
fn a_claim_lasts_through_commits_that_rekey_derived_ids() {
    let r = registry();
    let mut s = wet();
    let authority = Authority::without_files(Caller::Cli);
    let call = Call { invocation: None, authority: &authority, cancel: &CancelToken::new(), progress: &NoProgress };
    let ring = json!([[200.0, 40.0], [280.0, 40.0], [280.0, 110.0], [200.0, 110.0]]);
    let admitted = r.admit(&mut s, "land.fill_polygon", json!({ "rings": [ring] }), &call).unwrap();
    let fantasymapcraft_engine::Admission::Pending { admitted, .. } = admitted else { panic!("the fill is not pending") };
    // The fill's object, pending: the stroke paints it, over the fill's provisional entry.
    let layer = s.view().0.unwrap().layer(CoreKind::WorldLand).unwrap().nodes[0].objects().to_vec();
    let object = layer.into_iter().find(|id| *id != square(&s)).expect("the fill made an object");
    let tx = sealed(&mut s, move |_: &Session| StrokeTarget::Object(object), &gesture(40, 230.0, 60.0, 0.0), true);
    // The fill commits: its provisional entry id is re-keyed in the stroke staged over it.
    let filled = s.commit_next().expect("the fill commits");
    assert_eq!(filled.tx(), admitted.tx);
    let Settled::Committed(c) = &filled else { panic!("{filled:?}") };
    let entry = c.outcome.value["ids"]["entry"].as_u64().and_then(ObjectId::from_raw).expect("the fill's entry");
    assert!(entry.is_derived(), "the fill's entry id is not derived");
    assert_eq!(until_final(&mut s, tx), Some(FinalState::Published));
    assert!(s.claim_sealed_tail(tx));
    assert!(settled_after(&mut s).iter().any(|x| x.tx() == tx && matches!(x, Settled::Committed(_))));
    assert!(s.sealed_tail(tx).is_some(), "the claim died at its own commit");
    assert!(painted(&s, object).1.entries.iter().any(|e| e.id() == entry), "the stroke's object lost the fill's re-keyed entry");
    let next = sealed(&mut s, move |_: &Session| StrokeTarget::Object(object), &gesture(30, 260.0, 80.0, 0.2), false);
    assert!(settled_after(&mut s).iter().any(|x| x.tx() == next));
    assert!(s.sealed_tail(tx).is_none(), "the claim outlived the next commit on its object");
}

/// Ember 2: a new object's published final hands its worker's cell index to the stroke's stored
/// result, which applies the stroke in it instead of building one again.
#[test]
fn a_new_objects_final_hands_its_cell_index_to_the_stored_result() {
    let mut s = wet();
    let tx = sealed(&mut s, |_: &Session| new_land(), &gesture(40, 230.0, 60.0, 0.0), false);
    let tail = take(&mut s, Lane::Tail).expect("the final is due");
    s.finish_work(run(tail)).unwrap();
    assert_eq!(s.final_state(tx), Some(FinalState::Published));
    let before = s.lane_counts().stored_with_cells;
    let bulk = take(&mut s, Lane::Bulk).expect("the stored result is due");
    assert_eq!(s.lane_counts().stored_with_cells, before + 1, "the stored result was taken without the final's cell index");
    s.finish_work(run(bulk)).unwrap();
    assert!(settled_after(&mut s).iter().any(|x| x.tx() == tx && matches!(x, Settled::Committed(_))));
    // Unmade for room with its worker home (drawn warm): the stored result takes the worker's.
    let mut s = wet();
    let tx = sealed(&mut s, |_: &Session| new_land(), &gesture(40, 230.0, 60.0, 0.0), true);
    let limits = s.memory_limits();
    let charged = derived(&mut s);
    s.set_memory_limits(MemoryLimits { derived_cap: charged + charged / 50, ..limits }).unwrap();
    assert!(take(&mut s, Lane::Tail).is_none());
    assert_eq!(s.final_state(tx), Some(FinalState::Unmade(FinalUnmade::Room)));
    s.set_memory_limits(limits).unwrap();
    let before = s.lane_counts().stored_with_cells;
    let bulk = take(&mut s, Lane::Bulk).expect("the stored result is due");
    assert_eq!(s.lane_counts().stored_with_cells, before + 1, "the stored result was taken without the unmade final's cell index");
    s.finish_work(run(bulk)).unwrap();
    assert!(settled_after(&mut s).iter().any(|x| x.tx() == tx && matches!(x, Settled::Committed(_))));
}

/// Spark 1: a stored result that a commit computes inline (no bulk take) in its published
/// final's cell index counts it once, as the bulk lane's does.
#[test]
fn a_stored_result_committed_inline_counts_its_index() {
    for bulk in [false, true] {
        let mut s = wet();
        let tx = sealed(&mut s, |_: &Session| new_land(), &gesture(40, 230.0, 60.0, 0.0), false);
        let tail = take(&mut s, Lane::Tail).expect("the final is due");
        s.finish_work(run(tail)).unwrap();
        assert_eq!(s.final_state(tx), Some(FinalState::Published));
        let before = s.lane_counts().stored_with_cells;
        if bulk {
            let batch = take(&mut s, Lane::Bulk).expect("the stored result is due");
            s.finish_work(run(batch)).unwrap();
        }
        let settled = s.commit_next();
        assert!(settled.as_ref().is_some_and(|x| x.tx() == tx && matches!(x, Settled::Committed(_))), "{settled:?}");
        assert_eq!(s.lane_counts().stored_with_cells, before + 1, "bulk {bulk}: the final's cell index not counted once");
    }
}

/// Ember 3: a session cloned with a published final serves it, as the original does.
#[test]
fn a_cloned_published_final_is_still_served() {
    let mut s = wet();
    let tx = sealed(&mut s, on_square, &gesture(40, 230.0, 60.0, 0.0), true);
    assert_eq!(until_final(&mut s, tx), Some(FinalState::Published));
    let copy = s.clone();
    assert_eq!(copy.final_state(tx), Some(FinalState::Published));
    assert!(copy.sealed_tail(tx).is_some(), "a cloned published final is not served");
}

/// T3: the stored result computed while a whole final is out, then the commit: the stroke
/// commits at once, its final dropped, and the final's job, home, keeps nothing.
#[test]
fn a_stroke_commits_while_its_whole_final_is_out_and_the_final_keeps_nothing() {
    let mut s = wet();
    let tx = sealed(&mut s, |_: &Session| new_land(), &gesture(40, 230.0, 60.0, 0.0), false);
    let tail = take(&mut s, Lane::Tail).expect("the final is due");
    assert!(!s.final_blocks(tx));
    let bulk = take(&mut s, Lane::Bulk).expect("the stored result is taken beside it");
    s.finish_work(run(bulk)).unwrap();
    assert_eq!(s.final_state(tx), Some(FinalState::Out));
    let settled = s.commit_ready();
    assert!(settled.iter().any(|x| x.tx() == tx && matches!(x, Settled::Committed(_))), "{settled:?}");
    assert_eq!(s.final_state(tx), None, "the committed stroke's final is kept");
    s.finish_work(run(tail)).unwrap();
    assert_eq!(s.final_state(tx), None);
    assert!(s.sealed_tail(tx).is_none());
    assert_eq!(s.work_reserved(), 0);
    let charged = derived(&mut s);
    s.set_wet_tails(false);
    assert_eq!(derived(&mut s), charged, "the final's job, home, left something charged");
}

/// Ember 5a: a local final whose derivation misses is due again, whole, and no longer holds back
/// its stored result; taken again it is published.
#[test]
fn a_local_final_that_misses_is_taken_again_whole() {
    let mut s = wet();
    let tx = sealed(&mut s, on_square, &gesture(40, 230.0, 60.0, 0.0), true);
    assert!(s.final_blocks(tx));
    s.set_tail_local_miss(true);
    let batch = take(&mut s, Lane::Tail).expect("the final is due");
    s.set_tail_local_miss(false);
    s.finish_work(run(batch)).unwrap();
    assert_eq!(s.final_state(tx), Some(FinalState::Due));
    assert!(!s.final_blocks(tx), "a final that missed locally still holds back its stored result");
    assert_eq!(until_final(&mut s, tx), Some(FinalState::Published));
    assert!(settled_after(&mut s).iter().any(|x| x.tx() == tx && matches!(x, Settled::Committed(_))));
}
