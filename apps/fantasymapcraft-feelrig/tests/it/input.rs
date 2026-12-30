//! Input stage A: the stamps and the raw sample queue.

use craft_testkit::hostile::Rng;
use fantasymapcraft_base::{Sample, Tool};
use feelrig::input::{Overflow, RING, SPILL, SampleQueue, Stamper};

#[test]
fn stamps_never_repeat_or_go_back() {
    let mut rng = Rng(0x5eed);
    for _ in 0..50 {
        let mut stamper = Stamper::new();
        let mut now = 1000.0;
        let mut last = f64::NEG_INFINITY;
        for _ in 0..200 {
            // Frames of 0 to 40 events; a clock that moves on, stands still, or (badly) steps back.
            let n = rng.below(41);
            now += match rng.below(4) {
                0 => 0.0,
                1 => -(rng.below(5) as f64),
                _ => rng.below(40) as f64 / 3.0,
            };
            for t in stamper.stamp(n, now) {
                assert!(t > last, "stamp {t} after {last}");
                last = t;
            }
        }
    }
}

fn sample(i: usize) -> Sample {
    Sample { t_ms: i as f64, x: i as f64, y: 0.0, scale: 1.0, pressure: None, tilt: None, twist: None, tool: Tool::Mouse }
}

#[test]
fn the_queue_keeps_every_sample_up_to_its_spill_then_refuses() {
    let mut q = SampleQueue::new();
    // More than the ring holds in one frame: the spill keeps the rest, in order.
    for i in 0..RING + 100 {
        q.push(sample(i)).unwrap();
    }
    let drained = q.drain();
    assert_eq!(drained.len(), RING + 100);
    assert!(drained.windows(2).all(|w| w[0].t_ms < w[1].t_ms), "out of order");
    // Past the spill the queue refuses, and keeps refusing until a new stroke.
    for i in 0..RING + SPILL {
        q.push(sample(i)).unwrap();
    }
    assert_eq!(q.push(sample(0)), Err(Overflow));
    assert!(q.overflowed());
    assert_eq!(q.drain().len(), RING + SPILL, "nothing kept was dropped");
    assert_eq!(q.push(sample(0)), Err(Overflow));
    q.reset();
    assert_eq!(q.push(sample(0)), Ok(()));
}

#[test]
fn stamps_never_pass_their_drain() {
    let mut rng = Rng(0xd7a1);
    let mut stamper = Stamper::new();
    let mut now = 5000.0;
    let mut last = f64::NEG_INFINITY;
    for frame in 0..60 {
        // Ordinary frames, frames on a clock that has not moved, and batches the size of a full
        // queue (a stall), back to back.
        let n = match frame % 6 {
            0 => RING + SPILL,
            1 => 1 + rng.below(40),
            2 => 0,
            _ => rng.below(20),
        };
        if frame % 3 != 1 {
            now += rng.below(34) as f64 / 2.0;
        }
        for t in stamper.stamp(n, now) {
            assert!(t <= now, "frame {frame}: stamp {t} after its drain at {now}");
            assert!(t > last, "frame {frame}: stamp {t} not after {last}");
            last = t;
        }
    }
}

#[test]
fn stamps_saturate_on_a_stalled_clock_and_recover_when_it_moves() {
    let mut stamper = Stamper::new();
    let mut all = Vec::new();
    // A clock that stands still through many drains with input in each: the room between stamps
    // runs out.
    for _ in 0..80 {
        all.extend(stamper.stamp(10, 100.0).into_iter().map(|t| (t, 100.0)));
    }
    assert!(all.windows(2).all(|w| w[0].0 <= w[1].0), "never goes back");
    assert!(all.iter().all(|&(t, d)| t <= d), "never after its drain");
    assert!(all.windows(2).any(|w| w[0].0 == w[1].0), "the stalled clock did run out of room");
    // Time moves on: distinct, increasing stamps again, before the new drain.
    let last = all.last().unwrap().0;
    let fresh = stamper.stamp(10, 101.0);
    assert!(fresh.iter().all(|&t| t > last && t <= 101.0));
    assert!(fresh.windows(2).all(|w| w[0] < w[1]));
}
