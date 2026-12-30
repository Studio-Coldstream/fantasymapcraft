//! `testkit` integration tests: the in-memory file system's crash model and fault injection,
//! `base::io::write_durable` under every fault at every step, the wet/dry parity measures, the
//! conformance harness and the process kill harness's child starts beside native locks.

mod children;
mod coast;
mod conformance;
mod determinism;
mod durable_write;
mod golden;
mod hunt;
mod land;
mod memfs;
mod parity;
mod places;

use fantasymapcraft_base::io::{DirCap, Name};
use fantasymapcraft_testkit::memfs::MemDir;

fn name(s: &str) -> Name {
    Name::new(s).unwrap()
}

fn read(dir: &dyn DirCap, n: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    dir.open_read(&name(n)).ok()?.read_to_end(&mut out).unwrap();
    Some(out)
}

fn names(dir: &dyn DirCap) -> Vec<String> {
    let mut v: Vec<String> = dir.list().unwrap().into_iter().map(|e| e.name.to_string()).collect();
    v.sort();
    v
}

/// A file with `bytes`, synced and with its name synced.
fn durable_file(dir: &MemDir, n: &str, bytes: &[u8]) {
    let mut sink = dir.create_new(&name(n)).unwrap();
    sink.write_all(bytes).unwrap();
    sink.sync_all().unwrap();
    dir.sync().unwrap();
}
