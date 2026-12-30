use std::sync::atomic::{AtomicUsize, Ordering};

use fantasymapcraft_base::Parallel;
use fantasymapcraft_base::parallel::map;

struct InOrder;

impl Parallel for InOrder {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        (0..n).for_each(job);
    }
}

struct Reversed;

impl Parallel for Reversed {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        (0..n).rev().for_each(job);
    }
}

/// Worker threads taking the next index from a shared counter: the order changes run to run.
struct Threads(usize);

impl Parallel for Threads {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        let next = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..self.0 {
                s.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= n {
                            break;
                        }
                        job(i);
                    }
                });
            }
        });
    }
}

/// Breaks the contract: odd indices are skipped and index 0 runs twice.
struct Sloppy;

impl Parallel for Sloppy {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        (0..n.min(1)).for_each(job);
        (0..n).step_by(2).for_each(job);
    }
}

#[test]
fn results_come_in_input_order_however_jobs_are_scheduled() {
    let items: Vec<u64> = (0..1000).map(|i| i * 7919 % 1009).collect();
    let work = |x: &u64| (0..*x).fold(*x, |acc, k| acc.rotate_left(5) ^ k);
    let reference = map(&InOrder, &items, work);
    assert_eq!(reference.len(), items.len());
    let schedulers: [&dyn Parallel; 5] = [&Reversed, &Threads(1), &Threads(8), &Threads(64), &Sloppy];
    for p in schedulers {
        assert_eq!(map(p, &items, work), reference);
    }
    assert!(map(&Threads(4), &[] as &[u64], work).is_empty());
}
