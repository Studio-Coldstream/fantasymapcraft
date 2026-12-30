//! The pipeline's policy (`pipelines/policy.toml`, R4 plan §3.1) and the repository the record
//! commands read and write.
//!
//! The policy names the licences a pack file may be given under (each also on `pack`'s list,
//! [`LEDGER_LICENCES`]: CC0-1.0 for pack art, D46), who may approve (`by` in a receipt), the
//! authors a receipt records when `accept` is given none, and the **input roots**: the folders,
//! relative to the repository root, that the record commands may read (rule 8). `plan/` and
//! `inbox/` can never be one, so stock references and observation notes never feed the pipeline.
//!
//! [`Repo`] is a repository root with its policy. Every path a record names or an argument gives
//! is read through [`Repo::input`]: plain (`rules::plain_path`), under an input root, and no
//! component a symbolic link. Writes go through [`Repo::writer`], an [`Out`] rooted at one of the
//! record folders (`packs/`, `pipelines/approvals/`, `pipelines/snapshots/`), with its checks.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use fantasymapcraft_pack::ledger::LEDGER_LICENCES;
use serde::Deserialize;

use crate::Error;
use crate::out::Out;
use crate::rules::{Refusal, Rule, plain_path};

/// The policy's path in the repository.
pub const POLICY_PATH: &str = "pipelines/policy.toml";

/// The largest policy file, in bytes.
pub const MAX_POLICY_BYTES: u64 = 16 << 10;

/// The most entries of any one list of the policy.
pub const MAX_POLICY_ITEMS: usize = 32;

/// Top-level folders that may never be an input root.
const NEVER_INPUT: [&str; 2] = ["inbox", "plan"];

/// `pipelines/policy.toml` (see the [module](self) docs).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub licences: Vec<String>,
    pub reviewers: Vec<String>,
    pub authors: Vec<String>,
    pub input_roots: Vec<String>,
}

impl Policy {
    /// Reads and checks a policy file's bytes.
    pub fn read(bytes: &[u8]) -> Result<Policy, Error> {
        let bad = |why: String| Error::Usage(format!("{POLICY_PATH}: {why}"));
        if bytes.len() as u64 > MAX_POLICY_BYTES {
            return Err(bad(format!("more than {MAX_POLICY_BYTES} bytes")));
        }
        let text = std::str::from_utf8(bytes).map_err(|_| bad("not UTF-8 text".into()))?;
        let policy: Policy = toml::from_str(text).map_err(|e| bad(e.message().to_owned()))?;
        for (list, items) in
            [("licences", &policy.licences), ("reviewers", &policy.reviewers), ("authors", &policy.authors), ("input_roots", &policy.input_roots)]
        {
            if items.is_empty() || items.len() > MAX_POLICY_ITEMS {
                return Err(bad(format!("`{list}` has 1 to {MAX_POLICY_ITEMS} entries")));
            }
        }
        if let Some(l) = policy.licences.iter().find(|l| !LEDGER_LICENCES.contains(&l.as_str())) {
            return Err(bad(format!("licence `{l}` is not one a pack file may have ({})", LEDGER_LICENCES.join(", "))));
        }
        if let Some(r) = policy.reviewers.iter().find(|r| r.is_empty() || r.len() > 32 || !r.bytes().all(|b| b.is_ascii_lowercase())) {
            return Err(bad(format!("reviewer `{r}` is not a lower-case name")));
        }
        if let Some(a) = policy.authors.iter().find(|a| a.trim().is_empty() || a.chars().count() > 64 || a.chars().any(char::is_control)) {
            return Err(bad(format!("author `{a}` is not a name of 1 to 64 characters")));
        }
        for root in &policy.input_roots {
            plain_path(root).map_err(|why| bad(format!("input root `{root}`: {why}")))?;
            if root.split('/').next().is_some_and(|first| NEVER_INPUT.contains(&first.to_ascii_lowercase().as_str())) {
                return Err(bad(format!("input root `{root}`: `plan/` and `inbox/` never feed the pipeline")));
            }
        }
        Ok(policy)
    }

    /// Whether `path` (plain, `/`-separated) lies in an input root.
    pub fn is_input(&self, path: &str) -> bool {
        self.input_roots.iter().any(|root| path == root || path.strip_prefix(root.as_str()).is_some_and(|rest| rest.starts_with('/')))
    }
}

/// A repository root and its policy (see the [module](self) docs).
#[derive(Clone, Debug)]
pub struct Repo {
    root: PathBuf,
    policy: Policy,
}

fn io(path: &Path, e: std::io::Error) -> Error {
    Error::Io { path: path.display().to_string(), detail: e.to_string() }
}

impl Repo {
    /// The repository at `root` (resolved to its real path), with its policy read and checked.
    pub fn open(root: &Path) -> Result<Repo, Error> {
        let root = root.canonicalize().map_err(|e| io(root, e))?;
        let path = root.join(POLICY_PATH);
        let bytes = crate::sheet::read_capped(&path, MAX_POLICY_BYTES)?;
        Ok(Repo { policy: Policy::read(&bytes)?, root })
    }

    /// The repository this tool was built from.
    pub fn here() -> Result<Repo, Error> {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        Repo::open(manifest.parent().and_then(Path::parent).unwrap_or(manifest))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn policy(&self) -> &Policy {
        &self.policy
    }

    /// `path`, a repository path to read (rule 8): plain, in an input root, and no component of
    /// it below the root a symbolic link. Missing components are allowed (the caller finds the
    /// file missing). Returns where it is on disk.
    pub fn input(&self, path: &str) -> Result<PathBuf, Refusal> {
        let refuse = |why: String| Refusal::new(Rule::Inputs, path, why);
        plain_path(path).map_err(refuse)?;
        if !self.policy.is_input(path) {
            return Err(refuse(format!("not under an input root of {POLICY_PATH} ({})", self.policy.input_roots.join(", "))));
        }
        let mut here = self.root.clone();
        for component in path.split('/') {
            here.push(component);
            match std::fs::symlink_metadata(&here) {
                Ok(m) if m.file_type().is_symlink() => return Err(refuse(format!("`{component}` is a symbolic link"))),
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::NotFound => break,
                Err(e) => return Err(refuse(e.to_string())),
            }
        }
        Ok(self.root.join(path))
    }

    /// A file given on the command line (relative to the current folder, or absolute) as a
    /// repository path: no `..`, inside the repository as written (only the current folder is
    /// resolved to its real path, not the argument), then as [`Repo::input`], so a link on the
    /// way is refused rather than followed.
    pub fn argument(&self, file: &Path) -> Result<String, Refusal> {
        let shown = file.display().to_string();
        let refuse = |why: &str| Refusal::new(Rule::Inputs, shown.clone(), why);
        if file.components().any(|c| c == std::path::Component::ParentDir) {
            return Err(refuse("`..` is not allowed"));
        }
        let full = if file.is_absolute() {
            file.to_path_buf()
        } else {
            std::env::current_dir().and_then(|d| d.canonicalize()).map_err(|e| refuse(&e.to_string()))?.join(file)
        };
        let rest = full.strip_prefix(&self.root).map_err(|_| refuse("outside the repository (as written: links are not followed)"))?;
        if rest.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
            return Err(refuse("only plain names below the repository"));
        }
        let path = rest.components().map(|c| c.as_os_str().to_str().map(str::to_owned)).collect::<Option<Vec<_>>>().ok_or_else(|| refuse("not UTF-8"))?;
        let path = path.join("/");
        self.input(&path)?;
        Ok(path)
    }

    /// Reads the repository file `path` (checked by [`Repo::input`]), refusing it past `max`
    /// bytes before reading it all; `None` when it does not exist. It must be a regular file.
    pub fn read(&self, path: &str, max: u64) -> Result<Option<Vec<u8>>, Refusal> {
        let full = self.input(path)?;
        let meta = match std::fs::symlink_metadata(&full) {
            Ok(m) => m,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(Refusal::new(Rule::Inputs, path, e.to_string())),
        };
        if !meta.is_file() {
            return Err(Refusal::new(Rule::Inputs, path, "not a regular file"));
        }
        if meta.len() > max {
            return Err(Refusal::new(Rule::Readable, path, format!("{} bytes, more than {max}", meta.len())));
        }
        crate::sheet::read_capped(&full, max)
            .map_err(|e| Refusal::new(Rule::Readable, path, e.to_string()))
            .and_then(|b| if b.len() as u64 > max { Err(Refusal::new(Rule::Readable, path, format!("more than {max} bytes"))) } else { Ok(Some(b)) })
    }

    /// A writer for the record folder `dir` (a plain repository path such as `packs`), created
    /// if missing; its checks keep every write inside it and off links.
    pub fn writer(&self, dir: &str) -> Result<Out, Error> {
        plain_path(dir).map_err(|why| Error::Usage(format!("{dir}: {why}")))?;
        Out::new(&self.root.join(dir), None)
    }
}
