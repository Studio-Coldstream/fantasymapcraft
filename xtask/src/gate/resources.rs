//! The memory of the coordinator's computer: whether there is room for the test boxes beside the local
//! steps, and how much the gate used; and what is asked of its child processes.
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

/// What must be free for the boxes to run beside the local steps, in KiB. Those steps take the same
/// memory in either order, and all their building for the boxes is done before: beside them there is
/// only what uploads and waits (`ssh` and `scp`, some ten MiB each) and a margin.
const NEEDED_KIB: u64 = 4 * 1024 * 1024;
/// The most that is read of what a command said.
pub const OUTPUT_BYTES: u64 = 64 * 1024 * 1024;
/// How often the memory in use is looked at.
pub const LOOK: Duration = Duration::from_secs(2);

/// Whether `available` KiB are enough to run the boxes beside the local steps, with the figures.
pub fn room(available: u64) -> Result<String, String> {
    if available < NEEDED_KIB {
        Err(format!("{} of memory was free, less than the {} it takes to do both at once", gib(available), gib(NEEDED_KIB)))
    } else {
        Ok(format!("{} of memory was free before", gib(available)))
    }
}

/// [`room`], with the memory that is free now; unknown is too little.
pub fn available() -> Result<String, String> {
    let info = std::fs::read_to_string("/proc/meminfo").map_err(|e| format!("can't tell how much memory is free: {e}"))?;
    let free = info.lines().find_map(|line| line.strip_prefix("MemAvailable:")?.split_whitespace().next()?.parse().ok());
    room(free.ok_or("can't tell how much memory is free: /proc/meminfo has no MemAvailable")?)
}

pub fn gib(kib: u64) -> String {
    format!("{:.1} GiB", kib as f64 / (1024.0 * 1024.0))
}

/// The process `root` and every process below it.
fn descendant_ids(rows: &[(u32, u32, u64)], root: u32) -> BTreeSet<u32> {
    let mut ids = BTreeSet::from([root]);
    loop {
        let before = ids.len();
        for &(pid, parent, _) in rows {
            if ids.contains(&parent) {
                ids.insert(pid);
            }
        }
        if ids.len() == before {
            break;
        }
    }
    ids
}
/// Their resident memory in KiB; a page that several share is counted for each.
fn sum_tree(rows: &[(u32, u32, u64)], root: u32) -> u64 {
    let ids = descendant_ids(rows, root);
    rows.iter().filter(|(pid, _, _)| ids.contains(pid)).map(|(_, _, rss)| rss).sum()
}

fn proc_rows() -> Option<Vec<(u32, u32, u64)>> {
    let mut rows = Vec::new();
    for entry in std::fs::read_dir("/proc").ok()? {
        let entry = entry.ok()?;
        let Some(pid) = entry.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
        let Ok(text) = std::fs::read_to_string(entry.path().join("status")) else { continue };
        let field = |key| text.lines().find_map(|line| line.strip_prefix(key)?.split_whitespace().next()?.parse::<u64>().ok());
        if let (Some(parent), Some(rss)) = (field("PPid:"), field("VmRSS:")) {
            rows.push((pid, parent as u32, rss));
        }
    }
    Some(rows)
}
fn tree_kib(root: u32) -> Option<u64> {
    Some(sum_tree(&proc_rows()?, root))
}

/// Snapshot only the supervised child's descendants, retaining normal terminal signal delivery.
#[cfg(unix)]
pub fn child_pids(root: u32) -> Vec<u32> {
    let rows = proc_rows().unwrap_or_else(|| {
        let output = std::process::Command::new("ps").args(["-axo", "pid=,ppid="]).output();
        output
            .ok()
            .filter(|o| o.status.success())
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .filter_map(|line| {
                        let mut fields = line.split_whitespace();
                        Some((fields.next()?.parse().ok()?, fields.next()?.parse().ok()?, 0))
                    })
                    .collect()
            })
            .unwrap_or_default()
    });
    descendant_ids(&rows, root).into_iter().rev().collect()
}

/// What a command wrote to the file at `path`; more than [`OUTPUT_BYTES`] fails. Bytes that are not
/// UTF-8 (a Windows tool's own code page) are replaced: they say nothing about the tests.
pub fn read_output(path: &Path) -> Result<String, String> {
    read_output_with_limit(path, OUTPUT_BYTES)
}
fn read_output_with_limit(path: &Path, limit: u64) -> Result<String, String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    if size > limit {
        return Err(format!("more than {limit} bytes of output, kept in {}", path.display()));
    }
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(limit + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err(format!("more than {limit} bytes of output, kept in {}", path.display()));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Does `work`, looking at the memory this process and all below it use ([`LOOK`]): the most seen, in KiB.
pub fn observe<T>(work: impl FnOnce() -> T) -> (T, Option<u64>) {
    std::thread::scope(|scope| {
        // Dropping `working` ends the looking at once, when `work` panics too.
        let (working, ended) = mpsc::channel::<()>();
        let looking = scope.spawn(move || {
            let mut most = tree_kib(std::process::id())?;
            while ended.recv_timeout(LOOK) == Err(mpsc::RecvTimeoutError::Timeout) {
                most = most.max(tree_kib(std::process::id())?);
            }
            Some(most)
        });
        let result = work();
        drop(working);
        (result, looking.join().ok().flatten())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn oversized_output_is_refused_and_the_complete_file_survives() {
        let path = std::env::temp_dir().join(format!("gate-output-budget-{}", std::process::id()));
        let bytes = b"stand-in output retained for diagnosis";
        std::fs::write(&path, bytes).unwrap();
        assert!(read_output_with_limit(&path, bytes.len() as u64 / 2).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(read_output_with_limit(&path, bytes.len() as u64).unwrap().as_bytes(), bytes);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn overlap_refuses_ram_already_taken_by_other_work() {
        assert!(room(NEEDED_KIB * 2).is_ok());
        assert!(room(NEEDED_KIB / 2).unwrap_err().contains("free"));
    }
    #[test]
    fn descendants_count_but_unrelated_builds_do_not() {
        let rows = [(10, 1, 100), (20, 10, 200), (30, 20, 300), (40, 1, 10_000)];
        assert!(sum_tree(&rows, 10) > sum_tree(&rows, 20));
        assert!(sum_tree(&rows, 10) < sum_tree(&rows, 40));
    }
}
