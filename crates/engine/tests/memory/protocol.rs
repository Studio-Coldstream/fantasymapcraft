//! §5's protocol header (plan P1b §5: "the commit; the desktop's CPU, cores, RAM, OS and kernel"),
//! shared by `examples/undo_memory.rs` and `examples/p1b_budgets.rs`.

/// A text file the user named, through the user's authority; `None` if it cannot be read.
fn read_text(path: &std::path::Path) -> Option<String> {
    use fantasymapcraft_base::io::Authority as _;
    let request = fantasymapcraft_base::io::PathRequest::new(path.to_str()?).ok()?;
    let mut source = fantasymapcraft_platform::authority::UserAuthority.open_read(&request).ok()?;
    let mut bytes = Vec::new();
    source.read_to_end(&mut bytes).ok()?;
    String::from_utf8(bytes).ok()
}

/// `HEAD`'s commit, read from the repository's files (a worktree's `.git` file, its `commondir`,
/// loose refs and `packed-refs`).
fn head_commit(root: &std::path::Path) -> Option<String> {
    let dot = root.join(".git");
    let git = match read_text(&dot) {
        Some(text) => root.join(text.strip_prefix("gitdir:")?.trim()),
        None => dot,
    };
    let common = read_text(&git.join("commondir")).map_or_else(|| git.clone(), |c| git.join(c.trim()));
    let head = read_text(&git.join("HEAD"))?;
    let Some(reference) = head.trim().strip_prefix("ref:").map(str::trim) else { return Some(head.trim().to_owned()) };
    read_text(&git.join(reference))
        .or_else(|| read_text(&common.join(reference)))
        .map(|s| s.trim().to_owned())
        .or_else(|| read_text(&common.join("packed-refs"))?.lines().find(|l| l.ends_with(reference))?.split_whitespace().next().map(str::to_owned))
}

fn field<'a>(text: &'a str, key: &str, sep: char) -> Option<&'a str> {
    text.lines().find(|l| l.starts_with(key)).and_then(|l| l.split_once(sep)).map(|(_, v)| v.trim().trim_matches('"'))
}

/// §5's protocol header's machine lines (Markdown list items): the commit (`commit`, else read
/// from the repository), the build, the host's name, CPU, cores, RAM, OS and kernel.
pub fn machine(commit: Option<String>) -> String {
    let file = |p: &str| read_text(std::path::Path::new(p)).unwrap_or_default();
    let (cpuinfo, meminfo, os) = (file("/proc/cpuinfo"), file("/proc/meminfo"), file("/etc/os-release"));
    let ram = field(&meminfo, "MemTotal", ':')
        .and_then(|v| v.trim_end_matches("kB").trim().parse::<u64>().ok())
        .map_or("unknown".to_owned(), |kb| format!("{:.1} GiB", kb as f64 / f64::from(1 << 20)));
    let cores = std::thread::available_parallelism().map_or(0, |n| n.get());
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let commit = commit.or_else(|| head_commit(&root)).unwrap_or_else(|| "unknown (pass --commit)".to_owned());
    let build = if cfg!(debug_assertions) { "debug assertions on (a dev or `release-checked` build, not `--release`)" } else { "release" };
    format!(
        "- commit: {commit} (working tree state not checked)\n- build: {build}\n- host: {}\n- CPU: {}\n- cores: {cores}\n- RAM: {ram}\n- OS: {}\n- kernel: {}\n",
        file("/proc/sys/kernel/hostname").trim(),
        field(&cpuinfo, "model name", ':').unwrap_or("unknown"),
        field(&os, "PRETTY_NAME", '=').unwrap_or("unknown"),
        file("/proc/sys/kernel/osrelease").trim(),
    )
}
