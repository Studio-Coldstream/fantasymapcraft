//! Jobs of one treatment run side by side ([`side_by_side`]): the ripples, each a line of its own round the same copy of the
//! coast. The caller's thread answers for its meter, which is not shared: the jobs ask it for every step, so a cancellation
//! and a budget reach them as they reach one job after another.
//!
//! **The same answer, always.** Each job's result hangs only on the job. Its room is what differs: side by side the jobs
//! share the account's. So where one is refused, whatever for, what they were charged is given back and they are done again
//! one after another, which gives the result, or the refusal, there is.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};

use fantasymapcraft_brush::BrushError;
use fantasymapcraft_geom::Account;

use super::Meter;

/// What a job asks its caller's meter.
#[derive(Clone, Copy)]
enum Ask {
    Spend(u64),
    Reserve(u64),
    Refund(u64),
    Settle { reserved: u64, made: u64 },
}

/// What a job gave, and its account.
struct Ended<T> {
    out: Result<T, BrushError>,
    account: Option<Account>,
}

enum Word<T> {
    /// And where the answer goes.
    Asks(Ask, Sender<bool>),
    /// Job `at` has ended.
    Done { at: usize, job: Ended<T> },
}

/// The meter of a job on a thread of its own.
struct Asking<'a, T> {
    ask: &'a Sender<Word<T>>,
    account: Option<Account>,
    /// The threads it may use in its turn.
    at_once: usize,
}

impl<T> Asking<'_, T> {
    fn ask(&self, what: Ask) -> bool {
        let (to, answer) = channel();
        // The caller answers until every job has ended.
        self.ask.send(Word::Asks(what, to)).is_ok() && answer.recv().unwrap_or(false)
    }
}

impl<T> Meter for Asking<'_, T> {
    fn spend(&mut self, steps: u64) -> bool {
        self.ask(Ask::Spend(steps))
    }

    fn reserve(&mut self, steps: u64) -> bool {
        self.ask(Ask::Reserve(steps))
    }

    fn refund(&mut self, steps: u64) {
        self.ask(Ask::Refund(steps));
    }

    fn settle(&mut self, reserved: u64, made: u64) -> bool {
        self.ask(Ask::Settle { reserved, made })
    }

    fn account(&mut self) -> Option<&mut Account> {
        self.account.as_mut()
    }

    fn at_once(&self) -> usize {
        self.at_once
    }
}

/// `run` of each of `jobs`, in their order, at most [`Meter::at_once`] at a time (the [module](self) docs).
pub(super) fn side_by_side<J: Sync, T: Send>(
    meter: &mut dyn Meter,
    jobs: &[J],
    run: impl Fn(&J, &mut dyn Meter) -> Result<T, BrushError> + Sync,
) -> Result<Vec<T>, BrushError> {
    let threads = meter.at_once().min(jobs.len());
    if threads > 1
        && let Some(out) = beside(meter, jobs, threads, &run)
    {
        return out;
    }
    jobs.iter().map(|job| run(job, &mut *meter)).collect()
}

/// [`side_by_side`] on `threads` threads: `None` when they must be done one after another, the meter as it was.
fn beside<J: Sync, T: Send>(
    meter: &mut dyn Meter,
    jobs: &[J],
    threads: usize,
    run: &(impl Fn(&J, &mut dyn Meter) -> Result<T, BrushError> + Sync),
) -> Option<Result<Vec<T>, BrushError>> {
    let share = meter.account().map(|a| Account::new(a.room() / jobs.len().max(1) as u64));
    let mut ended: Vec<Option<Ended<T>>> = jobs.iter().map(|_| None).collect();
    // What the jobs were charged, and reserved and did not settle.
    let (mut paid, mut reserved_still, mut refused) = (0u64, 0u64, false);
    let (next, each) = (AtomicUsize::new(0), meter.at_once() / threads.max(1));
    std::thread::scope(|s| {
        let (ask, asked) = channel::<Word<T>>();
        for _ in 0..threads {
            let (ask, next) = (ask.clone(), &next);
            // One that cannot be made is done without: the others take its jobs.
            let _ = std::thread::Builder::new().name("coast treatment".to_owned()).spawn_scoped(s, move || {
                loop {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some(job) = jobs.get(at) else { break };
                    let mut own = Asking { ask: &ask, account: share, at_once: each };
                    let out = run(job, &mut own);
                    let job = Ended { out, account: own.account };
                    if ask.send(Word::Done { at, job }).is_err() {
                        break;
                    }
                }
            });
        }
        drop(ask);
        for word in asked {
            match word {
                Word::Done { at, job } => {
                    // One refused stops the others at their next step: they are all done again.
                    refused |= job.out.is_err();
                    if let Some(slot) = ended.get_mut(at) {
                        *slot = Some(job);
                    }
                }
                Word::Asks(what, to) => {
                    // Once refused the jobs stop, all of them.
                    let yes = !refused
                        && match what {
                            Ask::Refund(steps) => {
                                meter.refund(steps);
                                paid = paid.saturating_sub(steps);
                                true
                            }
                            Ask::Spend(steps) => {
                                let yes = meter.spend(steps);
                                paid = paid.saturating_add(if yes { steps } else { 0 });
                                yes
                            }
                            Ask::Reserve(steps) => {
                                let yes = meter.reserve(steps);
                                reserved_still = reserved_still.saturating_add(if yes { steps } else { 0 });
                                yes
                            }
                            Ask::Settle { reserved, made } => {
                                let yes = meter.settle(reserved, made);
                                // Refused: charged what was reserved, or nothing, as the meter has it; given back as reserved.
                                if yes {
                                    reserved_still = reserved_still.saturating_sub(reserved);
                                    paid = paid.saturating_add(made);
                                }
                                yes
                            }
                        };
                    refused |= !yes;
                    // A job that panicked waits for no answer.
                    let _ = to.send(yes);
                }
            }
        }
    });
    let (mut out, mut held, mut peak) = (Vec::with_capacity(jobs.len()), 0u64, 0u64);
    for slot in ended {
        match slot {
            Some(Ended { out: Ok(made), account }) if !refused => {
                held = held.saturating_add(account.map_or(0, |a| a.held()));
                peak = peak.saturating_add(account.map_or(0, |a| a.peak()));
                out.push(made);
            }
            _ => {
                meter.settle(reserved_still, 0);
                meter.refund(paid);
                return None;
            }
        }
    }
    if let Some(account) = meter.account() {
        // All they held at once, at most: within the shares, so within the room.
        if let Err(e) = account.charge(peak) {
            return Some(Err(e.into()));
        }
        account.release(peak.saturating_sub(held));
    }
    Some(Ok(out))
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;

    use super::*;

    struct Free(usize);

    impl Meter for Free {
        fn spend(&mut self, _steps: u64) -> bool {
            true
        }

        fn refund(&mut self, _steps: u64) {}

        fn at_once(&self) -> usize {
            self.0
        }
    }

    /// As many jobs run at once as the meter says: each waits for all the others here, so one after another none would end.
    #[test]
    fn the_jobs_run_at_once_and_come_back_in_order() {
        let all = Barrier::new(3);
        let out = side_by_side(&mut Free(3), &[1, 2, 3], |job, meter| {
            all.wait();
            assert!(meter.spend(1));
            Ok(*job)
        });
        assert_eq!(out, Ok(vec![1, 2, 3]));
    }
}
