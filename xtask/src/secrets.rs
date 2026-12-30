//! `secrets [--history]`: refuse API keys, private keys, secret-looking environment values and
//! the local home folder in what git would commit, or, with `--history`, in every commit.
//!
//! Without `--history` it scans two things:
//!
//! - **the index**: every staged blob, read from git's object store (`git ls-files --stage`, then
//!   `git cat-file --batch`). That is exactly what the next commit holds, whatever the working tree
//!   says since;
//! - **the working tree**: tracked files that differ from the index, and untracked files that aren't
//!   ignored, which `git commit -a` or `git add -A` would commit next.
//!
//! Content is read as a stream, line by line (a very long line in overlapping pieces), so no file
//! is too large to scan. Whatever can't be read (a missing object, a file it may not open, a nested
//! repository, a git command that fails) is reported as a failure, never skipped (rule 15). A
//! staged deletion leaves nothing to scan; a file deleted from the working tree but not from the
//! index is scanned in the index. A line holding `secret-scan: allow` is skipped (for deliberate
//! fixtures that can't be split up).
//!
//! Origin: storytold/craft-anything `xtask/src/secrets.rs` at 44c89ba (MIT OR Apache-2.0; notices in
//! `third_party/craft-anything/`). The patterns, the environment and path checks and `--history`
//! are upstream's, less its list of known fake keys (this repository has none); the index and
//! working-tree scans and the streaming reader replace its working-tree reader.

use std::collections::BTreeSet;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

/// Token prefixes and the shortest run of key characters that follows a real one.
const PREFIXES: &[(&str, usize)] = &[
    // sorted
    ("AIza", 30),
    ("AKIA", 16),
    ("ASIA", 16),
    ("gho_", 30),
    ("ghp_", 30),
    ("ghs_", 30),
    ("github_pat_", 30),
    ("glpat-", 20),
    ("hf_", 30),
    ("r8_", 30),
    ("sk-ant-", 20),
    ("sk-or-v1-", 20),
    ("sk-proj-", 20),
    ("sk_live_", 20),
    ("xoxb-", 10),
    ("xoxp-", 10),
];

/// Files that hold secrets or local state, never committed.
const FORBIDDEN_NAMES: &[&str] = &[
    // sorted
    ".env",
    ".netrc",
    ".npmrc",
    "credentials.json",
    "id_ed25519",
    "id_rsa",
    "settings.local.json",
];
const FORBIDDEN_EXT: &[&str] = &["pem", "p12", "pfx", "key", "keystore", "jks"];
const FORBIDDEN_DIRS: &[&str] = &["log/", "plan/", "plans/"];

/// A line longer than this is scanned in pieces, so memory stays bounded...
const PIECE: usize = 1 << 20;
/// ...that overlap by this much, so a match up to this long across a piece boundary is still found.
const OVERLAP: usize = 4096;
const ALLOW: &str = "secret-scan: allow";

pub fn secrets(root: &Path, history: bool) -> bool {
    let env = env_values();
    let git = Git { root, isolated: false };
    let (found, nested) = if history { (scan_history(&git, &env), Vec::new()) } else { scan(&git, &env) };
    for n in &nested {
        println!("secrets: not scanned: {n} is a nested repository; git would record only a link to it, not its files");
    }
    if found.is_empty() {
        println!("secrets: ok{}", if history { " (all history)" } else { " (index and working tree)" });
        return true;
    }
    for f in &found {
        eprintln!("secrets: {f}");
    }
    eprintln!(
        "secrets: {} problem(s). Remove them (and rotate any real key); fixtures use obvious fakes like \"sk-test\". \
         Content that can't be read fails the check too: it was not scanned.",
        found.len()
    );
    false
}

/// How git is run: in the repository at `root`, with the inherited environment (so a hook's
/// `GIT_INDEX_FILE` is honoured), or `isolated` from it (tests, which build their own repository).
struct Git<'a> {
    root: &'a Path,
    isolated: bool,
}

impl Git<'_> {
    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new("git");
        c.args(args).current_dir(self.root);
        if self.isolated {
            for v in ["GIT_DIR", "GIT_INDEX_FILE", "GIT_WORK_TREE", "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_COMMON_DIR"] {
                c.env_remove(v);
            }
        }
        c
    }

    fn output(&self, args: &[&str]) -> Result<Vec<u8>, String> {
        match self.command(args).output() {
            Ok(o) if o.status.success() => Ok(o.stdout),
            Ok(o) => Err(format!("git {} failed: {}", args.join(" "), String::from_utf8_lossy(&o.stderr).trim())),
            Err(e) => Err(format!("can't run git: {e}")),
        }
    }

    /// The NUL-separated paths a `git ls-files -z` invocation prints.
    fn paths(&self, args: &[&str]) -> Result<BTreeSet<String>, String> {
        let out = self.output(args)?;
        Ok(String::from_utf8_lossy(&out).split('\0').filter(|p| !p.is_empty()).map(str::to_string).collect())
    }
}

fn scan_history(git: &Git, env: &[(String, String)]) -> Vec<String> {
    let log = match git.output(&["log", "--all", "-p", "--no-color", "--format=commit %H"]) {
        Ok(l) => l,
        Err(e) => return vec![e],
    };
    let mut found = Vec::new();
    let mut commit = String::new();
    for line in String::from_utf8_lossy(&log).lines() {
        if let Some(c) = line.strip_prefix("commit ") {
            commit = c.chars().take(10).collect();
        } else if line.starts_with('+') && !line.starts_with("+++") {
            for why in line_problems(line, env) {
                found.push(format!("commit {commit}: {why}"));
            }
        } else if let Some(p) = line.strip_prefix("+++ b/")
            && let Some(why) = path_problem(p)
        {
            found.push(format!("commit {commit}: {why}"));
        }
    }
    found
}

/// Problems in the index and the working tree, and everything that couldn't be scanned; and the
/// untracked nested repositories (a checkout inside the checkout, such as CI's `craft-fonts/`), which
/// `git add` records as a link, never as content, so they are reported apart and not scanned.
fn scan(git: &Git, env: &[(String, String)]) -> (Vec<String>, Vec<String>) {
    let mut found = Vec::new();
    let mut nested = Vec::new();
    let mut paths = BTreeSet::new();
    match index_entries(git) {
        Ok(entries) => {
            paths.extend(entries.iter().map(|e| e.path.clone()));
            scan_index(git, &entries, env, &mut found);
        }
        Err(e) => found.push(e),
    }
    let changed = git.paths(&["ls-files", "-z", "--modified", "--others", "--exclude-standard"]);
    let deleted = git.paths(&["ls-files", "-z", "--deleted"]);
    match (changed, deleted) {
        (Ok(changed), Ok(deleted)) => {
            for rel in &changed {
                paths.insert(rel.clone());
                // git lists an untracked nested repository as one entry ending in `/`.
                if rel.ends_with('/') && git.root.join(rel).join(".git").exists() {
                    nested.push(rel.clone());
                // Deleted from the working tree only: its staged blob was scanned above.
                } else if !deleted.contains(rel) {
                    scan_file(git.root, rel, env, &mut found);
                }
            }
        }
        (Err(e), _) | (_, Err(e)) => found.push(e),
    }
    found.extend(paths.iter().filter_map(|p| path_problem(p)));
    (found, nested)
}

struct Entry {
    mode: String,
    object: String,
    path: String,
}

/// `git ls-files --stage`: every index entry (all stages of a conflict).
fn index_entries(git: &Git) -> Result<Vec<Entry>, String> {
    let out = git.output(&["ls-files", "-z", "--stage"])?;
    let mut entries = Vec::new();
    for record in String::from_utf8_lossy(&out).split('\0').filter(|r| !r.is_empty()) {
        let Some((info, path)) = record.split_once('\t') else {
            return Err(format!("git ls-files --stage printed an entry it can't parse: {record:?}"));
        };
        let mut parts = info.split_whitespace();
        let (Some(mode), Some(object)) = (parts.next(), parts.next()) else {
            return Err(format!("git ls-files --stage printed an entry it can't parse: {record:?}"));
        };
        entries.push(Entry { mode: mode.into(), object: object.into(), path: path.into() });
    }
    Ok(entries)
}

/// Every staged blob, streamed from one `git cat-file --batch`.
fn scan_index(git: &Git, entries: &[Entry], env: &[(String, String)], found: &mut Vec<String>) {
    let mut child = match git.command(&["cat-file", "--batch"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() {
        Ok(c) => c,
        Err(e) => {
            found.push(format!("can't run git cat-file: {e}"));
            return;
        }
    };
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        found.push("git cat-file: no pipe to it".into());
        return;
    };
    let mut out = BufReader::new(stdout);
    for e in entries {
        if e.mode == "160000" {
            found.push(format!("{}: a submodule; its content is another repository's and is not scanned here", e.path));
            continue;
        }
        if let Err(err) = scan_blob(&mut stdin, &mut out, e, env, found) {
            // The batch stream is out of step after a read error: nothing after it can be trusted.
            found.push(format!("{}: can't read the staged content: {err}; the entries after it were not scanned", e.path));
            break;
        }
    }
    drop(stdin);
    let mut rest = Vec::new();
    let _ = out.read_to_end(&mut rest);
    match child.wait_with_output() {
        Ok(o) if o.status.success() => {}
        Ok(o) => found.push(format!("git cat-file --batch failed: {}", String::from_utf8_lossy(&o.stderr).trim())),
        Err(e) => found.push(format!("git cat-file --batch: {e}")),
    }
}

fn scan_blob(stdin: &mut impl Write, out: &mut impl BufRead, e: &Entry, env: &[(String, String)], found: &mut Vec<String>) -> io::Result<()> {
    writeln!(stdin, "{}", e.object)?;
    stdin.flush()?;
    let mut header = String::new();
    if out.read_line(&mut header)? == 0 {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "git cat-file stopped answering"));
    }
    let fields: Vec<&str> = header.split_whitespace().collect();
    let size = match fields.as_slice() {
        [_, _, size] => size.parse::<u64>().map_err(|_| io::Error::new(io::ErrorKind::InvalidData, format!("bad header {header:?}")))?,
        // "<object> missing" or "<object> ambiguous": nothing follows, the stream stays in step.
        _ => {
            found.push(format!("staged {}: git can't read its content ({})", e.path, header.trim()));
            return Ok(());
        }
    };
    let mut body = out.take(size);
    found.extend(scan_stream(&mut body, &format!("staged {}", e.path), env, PIECE)?);
    let mut newline = [0u8; 1];
    out.read_exact(&mut newline)?;
    Ok(())
}

/// A working-tree file: its content, or a symbolic link's target as git would store it.
fn scan_file(root: &Path, rel: &str, env: &[(String, String)], found: &mut Vec<String>) {
    let label = format!("working tree {rel}");
    let path = root.join(rel);
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(m) => m,
        Err(e) => {
            found.push(format!("{label}: can't inspect it: {e}"));
            return;
        }
    };
    let result = if meta.file_type().is_symlink() {
        std::fs::read_link(&path).and_then(|t| scan_stream(t.to_string_lossy().as_bytes(), &label, env, PIECE))
    } else if meta.is_file() {
        std::fs::File::open(&path).and_then(|f| scan_stream(BufReader::new(f), &label, env, PIECE))
    } else {
        found.push(format!("{label}: not a regular file (a nested repository?); its content can't be scanned"));
        return;
    };
    match result {
        Ok(hits) => found.extend(hits),
        Err(e) => found.push(format!("{label}: can't read it: {e}")),
    }
}

/// The problems in a stream, as `label:line: why`, each once. A line longer than `piece` is
/// checked in pieces that overlap by [`OVERLAP`] bytes.
fn scan_stream(mut r: impl BufRead, label: &str, env: &[(String, String)], piece: usize) -> io::Result<Vec<String>> {
    let mut hits: BTreeSet<(usize, String)> = BTreeSet::new();
    let check = |n: usize, bytes: &[u8], hits: &mut BTreeSet<(usize, String)>| {
        for why in line_problems(&String::from_utf8_lossy(bytes), env) {
            hits.insert((n, why));
        }
    };
    let mut line: Vec<u8> = Vec::new();
    let mut n = 1;
    loop {
        let buf = r.fill_buf()?;
        if buf.is_empty() {
            break;
        }
        if let Some(i) = buf.iter().position(|&b| b == b'\n') {
            line.extend_from_slice(&buf[..i]);
            r.consume(i + 1);
            check(n, &line, &mut hits);
            line.clear();
            n += 1;
        } else {
            let len = buf.len();
            line.extend_from_slice(buf);
            r.consume(len);
            if line.len() >= piece + OVERLAP {
                check(n, &line, &mut hits);
                line.drain(..line.len() - OVERLAP);
            }
        }
    }
    if !line.is_empty() {
        check(n, &line, &mut hits);
    }
    Ok(hits.into_iter().map(|(n, why)| format!("{label}:{n}: {why}")).collect())
}

/// Words in a variable's name that mark its value as secret.
const SECRET_WORDS: &[&str] = &[
    // sorted
    "AUTH",
    "CREDENTIAL",
    "KEY",
    "PASSWD",
    "PASSWORD",
    "SECRET",
    "TOKEN",
];
/// Git's identity, set while its hooks run: "AUTH" is in their names, but the committer's own name
/// and address are public in every commit they make.
const NOT_SECRET: &[&str] = &[
    // sorted
    "GIT_AUTHOR_DATE",
    "GIT_AUTHOR_EMAIL",
    "GIT_AUTHOR_NAME",
];

/// Values of this machine's environment that would be a leak in a file: secret-named variables
/// and the home folder.
fn env_values() -> Vec<(String, String)> {
    leak_values(std::env::vars())
}

fn leak_values(vars: impl IntoIterator<Item = (String, String)>) -> Vec<(String, String)> {
    let mut v = Vec::new();
    let mut homes = Vec::new();
    for (k, val) in vars {
        let up = k.to_ascii_uppercase();
        if up == "USERPROFILE" || up == "HOME" {
            homes.push((k.clone(), val.clone()));
        }
        let secret = SECRET_WORDS.iter().any(|w| up.contains(w)) && !NOT_SECRET.contains(&up.as_str());
        if secret && val.len() >= 12 && !val.contains(['/', '\\']) {
            v.push((k, val));
        }
    }
    for (k, home) in homes {
        // Only a real person's folder: "/root" or "C:\" aren't personal.
        if home.len() > 6 {
            let forward = home.replace('\\', "/");
            // A Unix home is the same both ways: one entry, or each line is reported twice.
            if forward != home {
                v.push((k.clone(), forward));
            }
            v.push((k, home));
        }
    }
    v
}

fn path_problem(rel: &str) -> Option<String> {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    let bad = FORBIDDEN_NAMES.iter().any(|f| name == *f || (name.starts_with(".env.") && *f == ".env"))
        || ext.as_deref().is_some_and(|e| FORBIDDEN_EXT.contains(&e))
        || FORBIDDEN_DIRS.iter().any(|d| rel.starts_with(d));
    bad.then(|| format!("{rel}: a file of secrets or local notes; it must not be committed"))
}

fn line_problems(line: &str, env: &[(String, String)]) -> Vec<String> {
    if line.contains(ALLOW) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (prefix, min) in PREFIXES {
        let mut rest = line;
        while let Some(i) = rest.find(prefix) {
            let before_ok = rest[..i].chars().next_back().is_none_or(|c| !c.is_ascii_alphanumeric());
            let tail = &rest[i + prefix.len()..];
            let run = tail.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').count();
            if before_ok && run >= *min {
                out.push(format!("looks like an API key ({prefix}…)"));
                break;
            }
            rest = tail;
        }
    }
    if private_key(line) {
        out.push("a private key".into());
    }
    if fal_key(line) {
        out.push("looks like a fal.ai key (id:secret)".into());
    }
    for (k, val) in env {
        if line.contains(val.as_str()) {
            out.push(format!("holds this machine's ${k}"));
        }
    }
    out
}

/// The PEM header of a private key (`BEGIN`, capital words, `PRIVATE KEY`) written in one piece.
fn private_key(line: &str) -> bool {
    line.match_indices("-----BEGIN ").any(|(i, m)| {
        let rest = &line[i + m.len()..];
        rest.find("-----").is_some_and(|end| {
            let words = &rest[..end];
            words.ends_with("PRIVATE KEY") && words.chars().all(|c| c.is_ascii_uppercase() || c == ' ')
        })
    })
}

/// `uuid:32-hex`, the shape of a fal.ai key.
fn fal_key(line: &str) -> bool {
    let b = line.as_bytes();
    let hex = |s: &[u8]| s.iter().all(u8::is_ascii_hexdigit);
    b.windows(36 + 1 + 32).any(|w| {
        let (id, rest) = w.split_at(36);
        let dashes = [8, 13, 18, 23].iter().all(|&i| id.get(i) == Some(&b'-'));
        let parts = id.split(|c| *c == b'-').all(hex);
        dashes && parts && rest.first() == Some(&b':') && hex(&rest[1..])
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn finds_keys_and_lets_fakes_through() {
        let env = vec![("MY_TOKEN".to_string(), "abcdefghijklmnop".to_string())];
        let key = format!("{}{}", "sk-ant-", "a".repeat(30));
        assert!(!line_problems(&format!("let k = \"{key}\";"), &[]).is_empty());
        assert!(line_problems("s.set(\"Claude\", \"sk-test-123\")", &[]).is_empty());
        assert!(line_problems("name = \"phf_shared\"", &[]).is_empty());
        assert!(!line_problems(&format!("{}{}", "-----BEGIN RSA ", "PRIVATE KEY-----"), &[]).is_empty());
        let fal = format!("{}:{}", "12345678-1234-1234-1234-123456789abc", "0".repeat(32));
        assert!(!line_problems(&fal, &[]).is_empty());
        assert!(!line_problems("x = abcdefghijklmnop", &env).is_empty(), "an env secret's value");
        assert!(line_problems(&format!("{key} // {ALLOW}"), &[]).is_empty());
        assert!(path_problem(".env").is_some() && path_problem("a/.env.local").is_some() && path_problem("log/devlog.md").is_some());
        assert!(path_problem("certs/server.pem").is_some() && path_problem(".claude/settings.local.json").is_some());
        assert!(path_problem("crates/ai/src/keys.rs").is_none() && path_problem("docs/environment.md").is_none());
    }

    fn vars(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn the_committers_own_name_is_not_a_secret() {
        let env = leak_values(vars(&[
            ("GIT_AUTHOR_NAME", "a-long-handle-name"),
            ("GIT_AUTHOR_EMAIL", "someone@example.com"),
            ("GIT_AUTHOR_DATE", "@1762500000 +0000"),
        ]));
        assert!(env.is_empty(), "{env:?}");
        assert!(line_problems("— claimed: a-long-handle-name, branch bugfix/x", &env).is_empty());
    }

    #[test]
    fn auth_named_secrets_are_still_found() {
        let env = leak_values(vars(&[
            ("GITHUB_OAUTH_TOKEN", "fake-oauth-value-1"),
            ("HTTP_AUTHORIZATION", "Bearer fake-bearer-2"),
            ("MY_AUTH", "fake-auth-value-33"),
            ("API_KEY", "short"),
            ("SSH_AUTH_SOCK", "/run/user/1/agent.sock"),
        ]));
        let names: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(names, ["GITHUB_OAUTH_TOKEN", "HTTP_AUTHORIZATION", "MY_AUTH"], "short values and paths aren't secrets");
        assert!(!line_problems("x = fake-oauth-value-1", &env).is_empty());
    }

    #[test]
    fn the_home_folder_is_found_both_ways() {
        let env = leak_values(vars(&[("USERPROFILE", "C:\\Users\\someone"), ("HOME", "/root")]));
        let values: Vec<&str> = env.iter().map(|(_, v)| v.as_str()).collect();
        assert_eq!(values, ["C:/Users/someone", "C:\\Users\\someone"], "\"/root\" isn't personal");
        let env = leak_values(vars(&[("HOME", "/home/someone")]));
        assert_eq!(env, [("HOME".to_string(), "/home/someone".to_string())], "a Unix home is listed once");
    }

    #[test]
    fn a_key_across_a_piece_boundary_of_a_long_line_is_found_once() {
        let key = format!("{}{}", "ghp_", "b".repeat(40));
        // A small read buffer and piece, so the line is cut many times, around and across the key.
        for at in [10, OVERLAP, OVERLAP + 50, OVERLAP + 90, 3 * OVERLAP + 7, 20_000] {
            let line = format!("{} {key} {}\nnext\n", "x".repeat(at), "y".repeat(3 * OVERLAP));
            let hits = scan_stream(BufReader::with_capacity(97, line.as_bytes()), "f", &[], 64).unwrap();
            assert_eq!(hits.len(), 1, "key at {at}: {hits:?}");
            assert!(hits[0].starts_with("f:1:"), "{hits:?}");
        }
    }

    /// A throwaway repository in the temporary folder, isolated from any surrounding git state.
    struct Repo(PathBuf);

    impl Repo {
        fn new(name: &str) -> Repo {
            let dir = std::env::temp_dir().join(format!("fmc-xtask-secrets-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let repo = Repo(dir);
            repo.git(&["init", "-q"]);
            repo
        }

        fn git(&self, args: &[&str]) {
            let g = Git { root: &self.0, isolated: true };
            g.output(args).unwrap();
        }

        fn write(&self, rel: &str, text: &str) {
            std::fs::write(self.0.join(rel), text).unwrap();
        }

        fn scan(&self) -> Vec<String> {
            self.scan_both().0
        }

        fn scan_both(&self) -> (Vec<String>, Vec<String>) {
            scan(&Git { root: &self.0, isolated: true }, &[])
        }
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn key() -> String {
        format!("{}{}", "sk-ant-", "k".repeat(30))
    }

    #[test]
    fn a_staged_key_is_found_after_the_working_tree_drops_it() {
        let repo = Repo::new("staged");
        repo.write("a.txt", &format!("one\nlet k = \"{}\";\n", key()));
        repo.git(&["add", "a.txt"]);
        repo.write("a.txt", "one\nclean now\n");
        let found = repo.scan();
        assert!(found.iter().any(|f| f.starts_with("staged a.txt:2:")), "{found:?}");
        assert!(!found.iter().any(|f| f.starts_with("working tree")), "{found:?}");

        // Deleted from the working tree but still staged: still found, and not an error.
        std::fs::remove_file(repo.0.join("a.txt")).unwrap();
        let found = repo.scan();
        assert_eq!(found.len(), 1, "{found:?}");

        // A staged deletion leaves nothing to scan.
        repo.git(&["rm", "-q", "--cached", "a.txt"]);
        assert!(repo.scan().is_empty());
    }

    #[test]
    fn an_unstaged_or_untracked_key_is_found_in_the_working_tree() {
        let repo = Repo::new("worktree");
        repo.write("a.txt", "clean\n");
        repo.git(&["add", "a.txt"]);
        repo.write("a.txt", &format!("{}\n", key()));
        repo.write("new.txt", &format!("x {}\n", key()));
        let found = repo.scan();
        assert!(found.iter().any(|f| f.starts_with("working tree a.txt:1:")), "{found:?}");
        assert!(found.iter().any(|f| f.starts_with("working tree new.txt:1:")), "{found:?}");
        assert!(!found.iter().any(|f| f.starts_with("staged")), "{found:?}");
    }

    #[test]
    fn an_untracked_nested_repository_is_reported_apart_but_an_untracked_folder_is_scanned() {
        let repo = Repo::new("nested");
        std::fs::create_dir_all(repo.0.join("inner")).unwrap();
        let inner = repo.0.join("inner");
        Git { root: &inner, isolated: true }.output(&["init", "-q"]).unwrap();
        repo.write("inner/x.txt", "anything\n");
        std::fs::create_dir_all(repo.0.join("plain")).unwrap();
        repo.write("plain/y.txt", &format!("{}\n", key()));
        let (found, nested) = repo.scan_both();
        assert_eq!(nested, vec!["inner/".to_string()]);
        assert!(found.iter().any(|f| f.starts_with("working tree plain/y.txt:1:")), "{found:?}");
        assert!(!found.iter().any(|f| f.contains("inner")), "{found:?}");
    }

    #[test]
    fn a_key_at_the_end_of_a_large_file_is_found() {
        let repo = Repo::new("large");
        let filler = "lorem ipsum dolor sit amet\n".repeat(6 * 1024 * 1024 / 27);
        repo.write("big.txt", &format!("{filler}{}\n", key()));
        repo.git(&["add", "big.txt"]);
        let found = repo.scan();
        assert!(found.iter().any(|f| f.starts_with("staged big.txt:")), "{found:?}");
    }

    #[test]
    fn staged_content_git_cannot_read_fails() {
        let repo = Repo::new("missing");
        repo.write("ok.txt", "fine\n");
        repo.git(&["add", "ok.txt"]);
        repo.git(&["update-index", "--add", "--cacheinfo", "100644,0123456789abcdef0123456789abcdef01234567,ghost.txt"]);
        std::fs::write(repo.0.join("ghost.txt"), "fine\n").unwrap();
        let found = repo.scan();
        assert!(found.iter().any(|f| f.starts_with("staged ghost.txt") && f.contains("can't read")), "{found:?}");
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_working_tree_file_fails() {
        use std::os::unix::fs::PermissionsExt;
        let repo = Repo::new("unreadable");
        repo.write("locked.txt", "fine\n");
        let path = repo.0.join("locked.txt");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        let readable = std::fs::read(&path).is_ok();
        let found = repo.scan();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        if readable {
            eprintln!("running with permission to read any file (root?): an unreadable file can't be made here");
            return;
        }
        assert!(found.iter().any(|f| f.starts_with("working tree locked.txt") && f.contains("can't read")), "{found:?}");
    }
}
