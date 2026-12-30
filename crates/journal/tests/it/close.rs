//! The close barrier driven with the journal: a clean close with an open stroke and a sealed batch
//! behind it.

use fantasymapcraft_journal::{CloseBarrier, Closing, Ended, InvocationId, TxId};
use fantasymapcraft_testkit::memfs::Outcome;

use crate::toy::{End, Toy, recovered_doc};
use crate::{Rng, new_fs, reopen};

/// What a transaction of the close is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum What {
    /// An ordinary command: its input is complete; the journal sees it when it commits.
    Command,
    /// A stroke sealed before the close: its input is in the journal.
    Sealed,
    /// The stroke whose pen is down when the close begins: not in the journal until pen-up.
    Open,
}

/// `close_barrier_terminates`: a close begins with earlier commands and a sealed stroke still to
/// commit, a stroke whose pen is down, and a batch admitted behind it. Transactions commit only in
/// admission order (§3.6), so the batch waits for the stroke. In every order the engine and the user
/// can take, the user ending the stroke by pen-up or by "Close anyway", the barrier reaches `Done`
/// within one step per transaction and the pen-up, and loses nothing: every transaction committed
/// but a stroke the user chose to abandon, no input is left to offer, and a crash right after keeps
/// every committed one.
#[test]
fn close_barrier_terminates() {
    for seed in 0..48 {
        for anyway in [false, true] {
            let case = format!("seed {seed}, close anyway {anyway}");
            let (fs, dir) = new_fs();
            let mut rng = Rng(seed);
            let mut toy = Toy::create(dir.clone()).unwrap();
            for _ in 0..rng.below(4) {
                toy.step(&mut rng).unwrap();
            }
            // Admission order: earlier work (the strokes the steps above sealed and did not end
            // among it), the open stroke, the batch behind it.
            let mut txs: Vec<(TxId, What, InvocationId)> =
                toy.model.strokes.iter().filter(|(_, s)| s.end.is_none()).map(|(tx, s)| (*tx, What::Sealed, s.id.clone())).collect();
            for _ in 0..rng.below(3) {
                let (tx, id) = (toy.admit().unwrap(), toy.new_id("cmd").unwrap());
                txs.push((tx, What::Command, id));
            }
            if rng.below(2) == 0 {
                let tx = toy.seal(&mut rng).unwrap();
                toy.commit().unwrap();
                txs.push((tx, What::Sealed, toy.model.strokes[&tx].id.clone()));
            }
            let stroke = toy.admit().unwrap();
            txs.push((stroke, What::Open, toy.new_id("stroke").unwrap()));
            let batch = (toy.admit().unwrap(), toy.new_id("batch").unwrap());
            txs.push((batch.0, What::Command, batch.1));

            let mut barrier = CloseBarrier::begin(txs.iter().map(|(tx, ..)| *tx).filter(|tx| *tx != stroke), Some(stroke));
            let mut pen_down = true;
            let mut abandoned = false;
            let mut steps = 0;
            while barrier.state() != Closing::Done {
                steps += 1;
                assert!(steps <= txs.len() + 1, "{case}: the close terminates: {:?}", barrier.state());
                // The engine can commit the first transaction not ended, unless it is the stroke
                // with its pen down.
                let next = txs.iter().find(|(tx, ..)| !barrier.outcomes().iter().any(|(t, _)| t == tx)).cloned();
                let engine_can = next.as_ref().is_some_and(|(tx, ..)| *tx != stroke || !pen_down);
                let user_can = matches!(barrier.state(), Closing::PenUp { .. });
                if engine_can && (!user_can || rng.below(2) == 0) {
                    let (tx, what, id) = next.unwrap();
                    match what {
                        What::Command => {
                            toy.invoke(&id, Some(tx), Vec::new()).unwrap();
                        }
                        What::Sealed | What::Open => toy.end(tx, End::Commit).unwrap(),
                    }
                    toy.commit().unwrap();
                    barrier.ended(tx, Ended::Committed).unwrap();
                } else if anyway {
                    // "Close anyway": the open stroke was never journalled, so withdrawing it
                    // writes nothing; the batch behind it is rebased and commits.
                    assert_eq!(barrier.close_anyway(), Some(stroke), "{case}");
                    barrier.ended(stroke, Ended::Withdrawn).unwrap();
                    pen_down = false;
                    abandoned = true;
                } else {
                    // Pen-up: the stroke is sealed, then commits in its turn.
                    let id = txs.iter().find(|(tx, ..)| *tx == stroke).map(|(_, _, id)| id.clone()).unwrap();
                    toy.seal_as(stroke, id, &mut rng).unwrap();
                    toy.commit().unwrap();
                    barrier.pen_up(stroke).unwrap();
                    pen_down = false;
                }
            }
            assert_eq!(abandoned, anyway, "{case}: the stroke is abandoned only by the user's choice");
            for (tx, ..) in &txs {
                let how = barrier.outcomes().iter().find(|(t, _)| t == tx).map(|(_, how)| *how);
                let expected = if *tx == stroke && anyway { Ended::Withdrawn } else { Ended::Committed };
                assert_eq!(how, Some(expected), "{case}: {tx}");
            }
            assert_eq!(toy.writer.books().inputs().unfinished().count(), 0, "{case}: no input is left to offer");

            fs.reboot_with(if seed % 2 == 0 { Outcome::LoseUnsynced } else { Outcome::Seeded(seed) });
            let opened = reopen(&dir).unwrap();
            let doc = recovered_doc(&opened);
            for (tx, _, id) in &txs {
                let committed = !(*tx == stroke && anyway);
                assert_eq!(doc.contains(id), committed, "{case}: {id} is kept exactly when it committed");
            }
            assert_eq!(opened.books.inputs().unfinished().count(), 0, "{case}: nothing is offered after a crash");
        }
    }
}
