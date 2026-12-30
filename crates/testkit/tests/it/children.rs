//! `kill::process`'s child starts against the native locks of the process that starts them
//! (issue 191).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use fantasymapcraft_base::io::DirCap;
use fantasymapcraft_platform::fs::NativeDir;
use fantasymapcraft_testkit::kill::process::{no_child_starts, run_test_alone, temp_folder};

use crate::name;

/// Set in the children of the test below, which then do nothing.
const CHILD: &str = "FMC_TESTKIT_CHILDREN_CHILD";

/// Children this test waits for another thread to start beside the lock.
const STARTS: usize = 30;

/// While another thread starts children, a released native lock can be retaken immediately
/// thanks to `platform`'s explicit unlock (#375) and, for this module's children, the
/// `no_child_starts` guard as defence in depth.
#[test]
fn a_lock_released_while_another_thread_starts_children_can_be_taken_again() {
    if std::env::var_os(CHILD).is_some() {
        return;
    }
    let root = temp_folder("children", 0, &["dir"]).unwrap();
    let dir = NativeDir::open(root.0.join("dir")).unwrap();
    let lock = name("lock");
    let (stop, starts) = (AtomicBool::new(false), AtomicUsize::new(0));
    let test = "children::a_lock_released_while_another_thread_starts_children_can_be_taken_again";
    std::thread::scope(|scope| {
        let starter = scope.spawn(|| {
            while !stop.load(Ordering::Relaxed) {
                let (code, _, errors) = run_test_alone(test, CHILD).unwrap();
                assert_eq!(code, Some(0), "a child failed: {errors}");
                starts.fetch_add(1, Ordering::Relaxed);
            }
        });
        let mut takes = 0;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            while starts.load(Ordering::Relaxed) < STARTS && !starter.is_finished() {
                if std::time::Instant::now() > deadline {
                    let n = starts.load(Ordering::Relaxed);
                    panic!("no {STARTS} children started within 120 s: {n} started, {takes} takes");
                }
                let _no_child_starts = no_child_starts();
                drop(dir.try_lock(&lock).unwrap());
                let again = dir.try_lock(&lock);
                assert!(again.is_ok(), "take {takes}, after {} children started: {:?}", starts.load(Ordering::Relaxed), again.err());
                takes += 1;
                drop(again);
                drop(_no_child_starts);
                std::thread::yield_now();
            }
        }));
        stop.store(true, Ordering::Relaxed);
        starter.join().unwrap();
        if let Err(panic) = result {
            std::panic::resume_unwind(panic);
        }
        // Impossible today (`stop` is only set above), but guard against an early exit without panic.
        let n = starts.load(Ordering::Relaxed);
        assert!(n >= STARTS, "starter finished early without panicking: {n} of {STARTS} children started");
    });
}
