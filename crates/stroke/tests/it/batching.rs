//! Knots are a function of the sample sequence, not of how it was fed (CONCEPT §2.11, H5).

use fantasymapcraft_stroke::{Device, HandError};

use crate::{Rng, at, gesture, hand, random_cuts, ribbon, run};

#[test]
fn every_split_into_pushes_gives_the_same_knots() {
    let mut rng = Rng::new(11);
    for device in Device::ALL {
        for seed in 0..6 {
            let samples = gesture(seed, device, 40 + 37 * seed as usize, seed % 2 == 0);
            let whole = run(hand(device), &samples, &[]);
            assert!(whole.0.len() + whole.1.len() > 5, "the gesture is too short to test anything");
            for _ in 0..40 {
                let cuts = random_cuts(&mut rng, samples.len());
                assert_eq!(run(hand(device), &samples, &cuts), whole, "{device:?}, seed {seed}, cuts {cuts:?}");
            }
            let each: Vec<usize> = (0..samples.len()).collect();
            assert_eq!(run(hand(device), &samples, &each), whole, "{device:?}, seed {seed}, sample by sample");
        }
    }
}

/// A view scale that changes during the stroke: pushed frame by frame (live) and at once (replay).
#[test]
fn a_zoom_during_the_stroke_gives_the_same_knots_live_and_replayed() {
    for device in Device::ALL {
        let samples = gesture(3, device, 180, true);
        let frames: Vec<usize> = (0..samples.len()).step_by(4).collect();
        assert_eq!(run(hand(device), &samples, &frames), run(hand(device), &samples, &[]), "{device:?}");
        // The zoom matters: the same positions at one scale give other knots.
        let flat: Vec<_> = samples.iter().map(|s| fantasymapcraft_base::Sample { scale: 0.5, ..*s }).collect();
        assert_ne!(ribbon(hand(device), &flat), ribbon(hand(device), &samples), "{device:?}");
    }
}

#[test]
fn a_repeated_time_in_a_later_push_replaces_the_pending_sample() {
    for device in Device::ALL {
        let rest: Vec<_> = (2..30).map(|i| at(i as f64 * 10.0, i as f64 * 3.0, 5.0, 1.0)).collect();
        let (a, b, b2, b3) = (at(0.0, 0.0, 0.0, 1.0), at(10.0, 9.0, 0.0, 1.0), at(10.0, 2.0, 7.0, 1.0), at(10.0, 4.0, -6.0, 1.0));

        // With more samples after the duplicate.
        let want = run(hand(device), &[&[a, b2][..], &rest].concat(), &[]);
        let mut h = hand(device);
        let mut finals = h.push(&[a, b]).unwrap().final_knots;
        finals.extend(h.push(&[b2]).unwrap().final_knots);
        finals.extend(h.push(&rest).unwrap().final_knots);
        assert_eq!((finals, h.flush()), want, "{device:?}");
        assert_ne!(want, run(hand(device), &[&[a, b][..], &rest].concat(), &[]), "{device:?}: the duplicate changed nothing");

        // With the duplicate as the last sample before the flush.
        let mut h = hand(device);
        let mut finals = h.push(&[a, b]).unwrap().final_knots;
        finals.extend(h.push(&[b2]).unwrap().final_knots);
        assert_eq!((finals, h.flush()), run(hand(device), &[a, b2], &[]), "{device:?}");

        // Three samples with one time, over three pushes.
        let want = run(hand(device), &[&[a, b3][..], &rest].concat(), &[]);
        let mut h = hand(device);
        let mut finals = Vec::new();
        for part in [&[a, b][..], &[b2], &[b3], &rest] {
            finals.extend(h.push(part).unwrap().final_knots);
        }
        assert_eq!((finals, h.flush()), want, "{device:?}");
    }
}

#[test]
fn an_earlier_time_is_refused_and_changes_nothing() {
    let samples = gesture(5, Device::Pen, 60, false);
    let (head, tail) = samples.split_at(30);
    let mut h = hand(Device::Pen);
    let mut finals = h.push(head).unwrap().final_knots;
    let early = at(head[29].t_ms - 0.25, 1.0, 1.0, 0.5);
    // Refused alone, and as the last of an otherwise good batch: the good ones are not taken.
    assert_eq!(h.push(&[early]).unwrap_err(), HandError::EarlierTime);
    assert_eq!(h.push(&[tail[0], tail[1], early]).unwrap_err(), HandError::EarlierTime);
    finals.extend(h.push(tail).unwrap().final_knots);
    assert_eq!((finals, h.flush()), run(hand(Device::Pen), &samples, &[]));
}

/// `state` and `restore` put the Hand back as it was: pushing on without the restore, pushing
/// the restored-away samples again after it, and restoring into a fresh Hand of the same
/// configuration all give the knots of never having restored, pending duplicate-time sample
/// included. Finals a restored-away push gave are the caller's to discard (the engine does).
#[test]
fn state_and_restore_give_the_same_knots_as_never_restoring() {
    for device in Device::ALL {
        let rest: Vec<_> = (2..30).map(|i| at(i as f64 * 10.0, i as f64 * 3.0, 5.0, 1.0)).collect();
        let (a, b, b2, b3) = (at(0.0, 0.0, 0.0, 1.0), at(10.0, 9.0, 0.0, 1.0), at(10.0, 2.0, 7.0, 1.0), at(10.0, 4.0, -6.0, 1.0));

        // Restored-away push, then the same samples again: as if the first push had not happened.
        let want = run(hand(device), &[&[a, b2][..], &rest].concat(), &[]);
        let mut h = hand(device);
        let mut finals = h.push(&[a, b]).unwrap().final_knots;
        let held = h.state();
        let mut away_batch = vec![b2];
        away_batch.extend(rest[..4.min(rest.len())].iter().copied());
        let _away = h.push(&away_batch).unwrap().final_knots;
        h.restore(held);
        finals.extend(h.push(&[b2]).unwrap().final_knots);
        finals.extend(h.push(&rest).unwrap().final_knots);
        assert_eq!((finals, h.flush()), want, "{device:?}: after a restore");

        // The state, with its pending sample, restored into a fresh Hand of the same
        // configuration: the duplicate at the pending time still wins and loses as it should.
        let want3 = run(hand(device), &[&[a, b3][..], &rest].concat(), &[]);
        let mut h = hand(device);
        let mut finals = h.push(&[a, b]).unwrap().final_knots;
        let held = h.state();
        let mut fresh = hand(device);
        fresh.restore(held);
        finals.extend(fresh.push(&[b3]).unwrap().final_knots);
        finals.extend(fresh.push(&rest).unwrap().final_knots);
        assert_eq!((finals, fresh.flush()), want3, "{device:?}: restored into a fresh hand");
        // And without the duplicate, the pending sample itself is committed by what follows.
        let mut h = hand(device);
        let mut finals = h.push(&[a, b]).unwrap().final_knots;
        let held = h.state();
        let mut fresh = hand(device);
        fresh.restore(held);
        finals.extend(fresh.push(&rest).unwrap().final_knots);
        assert_eq!((finals, fresh.flush()), run(hand(device), &[&[a, b][..], &rest].concat(), &[]), "{device:?}: pending kept");
    }
}
