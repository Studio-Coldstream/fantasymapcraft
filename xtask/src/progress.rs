//! `progress`: the project's progress log, as fragments (AGENTS rule 19, scaling review §3.3).
//!
//! Each change adds one file, `docs/progress.d/<branch-slug>.md`, and never edits another, so
//! parallel PRs don't conflict. A fragment's name is lowercase letters, digits and `-`; its first
//! line is `# <what changed>`; the rest says which crates and roadmap items it moved. This command
//! lists them in the order git history added them (file name order only within one commit;
//! uncommitted ones last), and fails on a malformed fragment or when the history can't be read. It
//! reads at most `MAX_TITLE_BYTES + 1` bytes per fragment (including any body bytes prefetched
//! by the buffer), keeping only the first line and rejecting titles over [`MAX_TITLE_BYTES`].

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;

use crate::cards::open_regular;
use crate::gate;

pub const DIR: &str = "docs/progress.d";

/// The maximum accepted title-line length in bytes.
pub const MAX_TITLE_BYTES: u64 = 1024;

/// One fragment: its file name, title and when git first added it (`None`: not committed).
#[derive(Debug, PartialEq, Eq)]
pub struct Fragment {
    pub file: String,
    pub title: String,
    pub added: Option<Added>,
}

/// The commit that first added a fragment: its place in history (0 is the oldest) and its date.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Added {
    pub order: usize,
    pub date: String,
}

pub fn run(root: &Path) -> bool {
    match list(root) {
        Ok(fragments) => {
            for f in &fragments {
                println!("{}  {}  ({DIR}/{})", f.added.as_ref().map_or("uncommitted", |a| a.date.as_str()), f.title, f.file);
            }
            eprintln!("progress: {} fragment(s) in {DIR}", fragments.len());
            true
        }
        Err(problems) => {
            for p in &problems {
                eprintln!("progress: {p}");
            }
            false
        }
    }
}

fn list(root: &Path) -> Result<Vec<Fragment>, Vec<String>> {
    let entries = std::fs::read_dir(root.join(DIR)).map_err(|e| vec![format!("{DIR}: {e}")])?;
    let log = gate::git(root, &["log", "--no-renames", "--diff-filter=A", "--format=@%cs", "--name-only", "--", DIR])
        .ok_or_else(|| vec![format!("can't read when the fragments were added: `git log -- {DIR}` failed in {}", root.display())])?;
    let added = additions(&log);
    let mut fragments = Vec::new();
    let mut problems = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| vec![format!("{DIR}: {e}")])?;
        let file = entry.file_name().to_string_lossy().into_owned();
        let title = open_regular(&entry.path()).and_then(title_line).and_then(|line| parse(&file, &line));
        match title {
            Ok(title) => {
                let added = added.get(&format!("{DIR}/{file}")).cloned();
                fragments.push(Fragment { file, title, added });
            }
            Err(e) => problems.push(format!("{DIR}/{file}: {e}")),
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    fragments.sort_by(|a, b| (a.added.is_none(), &a.added, &a.file).cmp(&(b.added.is_none(), &b.added, &b.file)));
    Ok(fragments)
}

/// Read at most `MAX_TITLE_BYTES + 1` bytes from `reader`, some of which may be body bytes
/// prefetched by the buffer. Keep only the first line, rejecting it if longer than [`MAX_TITLE_BYTES`].
pub fn title_line(reader: impl Read) -> Result<String, String> {
    let mut line = Vec::new();
    BufReader::new(reader.take(MAX_TITLE_BYTES + 1)).read_until(b'\n', &mut line).map_err(|e| e.to_string())?;
    if line.len() as u64 > MAX_TITLE_BYTES {
        return Err(format!("the title line is longer than {MAX_TITLE_BYTES} bytes"));
    }
    String::from_utf8(line).map_err(|_| "the title line is not UTF-8".to_string())
}

/// A fragment's title from its first line, or why it is malformed.
pub fn parse(file: &str, first_line: &str) -> Result<String, String> {
    let Some(slug) = file.strip_suffix(".md") else { return Err("a fragment is a `<branch-slug>.md` file".into()) };
    if slug.is_empty() || !slug.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        return Err("a fragment's name is lowercase letters, digits and `-` (the branch name with `/` as `-`)".into());
    }
    match first_line.strip_prefix("# ").map(str::trim) {
        Some(title) if !title.is_empty() => Ok(title.to_string()),
        _ => Err("the first line is `# <what changed>`".into()),
    }
}

/// From `git log --diff-filter=A --format=@%cs --name-only` (newest commit first): for each path,
/// the oldest commit that added it, numbered from the oldest commit in the log.
fn additions(log: &str) -> BTreeMap<String, Added> {
    let lines: Vec<&str> = log.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let commits = lines.iter().filter(|l| l.starts_with('@')).count();
    let mut out = BTreeMap::new();
    let mut current: Option<Added> = None;
    let mut seen = 0;
    for line in lines {
        if let Some(date) = line.strip_prefix('@') {
            seen += 1;
            current = Some(Added { order: commits - seen, date: date.to_string() });
        } else if let Some(c) = &current {
            out.insert(line.to_string(), c.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fragments_need_a_slug_name_and_a_title() {
        assert_eq!(parse("scale-cards.md", "# Crate cards\n").as_deref(), Ok("Crate cards"));
        assert!(parse("Scale_Cards.md", "# x").is_err());
        assert!(parse("scale-cards.txt", "# x").is_err());
        assert!(parse("scale-cards.md", "Crate cards\n").is_err());
        assert!(parse("scale-cards.md", "#   \n").is_err());
    }

    #[test]
    fn only_the_title_line_is_kept_and_reads_are_capped() {
        struct CountingReader<R> {
            inner: R,
            bytes_read: usize,
        }

        impl<R: Read> Read for CountingReader<R> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let count = self.inner.read(buf)?;
                self.bytes_read += count;
                Ok(count)
            }
        }

        let body = format!("# Title\n{}", "x".repeat(10 * MAX_TITLE_BYTES as usize));
        let mut reader = CountingReader { inner: body.as_bytes(), bytes_read: 0 };
        assert_eq!(title_line(&mut reader).as_deref(), Ok("# Title\n"), "only the first line is kept");
        assert!(reader.bytes_read as u64 <= MAX_TITLE_BYTES + 1, "reads, including prefetched body bytes, are capped");
        assert!(title_line("y".repeat(MAX_TITLE_BYTES as usize + 1).as_bytes()).is_err());
    }

    #[test]
    fn fragments_keep_the_order_history_added_them_in() {
        // Newest first: z.md and a.md landed the same day, z.md one commit earlier; b.md was
        // removed and added again later, so its first addition counts.
        let log = "@2026-11-25\n\ndocs/progress.d/b.md\n\n@2026-11-22\n\ndocs/progress.d/a.md\n\n\
                   @2026-11-22\n\ndocs/progress.d/z.md\ndocs/progress.d/b.md\n";
        let added = additions(log);
        let order = |f: &str| added.get(&format!("docs/progress.d/{f}")).map(|a| a.order);
        assert!(order("z.md") < order("a.md"), "an earlier commit the same day comes first");
        assert_eq!(order("b.md"), order("z.md"), "a fragment counts from its first addition");
    }
}
