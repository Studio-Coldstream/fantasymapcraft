//! Where the tool may write: only inside the repository's pipeline folder, `target/pipeline/`.
//!
//! [`Out::new`] takes that folder (created if missing, then resolved to its real path) and the
//! `--out` folder asked for, which must lie inside it: relative paths are taken from the current
//! folder, and a path with `..` in it is refused. Both are compared in the same form: the deepest
//! part of `--out` that exists is resolved to its real path (so `C:\…` and `\\?\C:\…`, or
//! `/var/…` and `/private/var/…`, or a linked parent folder, compare equal) and the rest appended.
//! Every folder the tool then writes or deletes in goes through [`Out::dir`], and every file
//! through [`Out::file`]: each component below the pipeline folder must be a real folder (or
//! missing, then created), never a symbolic link, and a file written is never a link. So neither `--out packs` nor a link planted under
//! `target/pipeline/` can make the tool write or delete outside it. A link swapped in between the
//! check and the write is not guarded against: this is a developer's tool on their own machine.

use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use crate::Error;

/// The repository's pipeline folder, `target/pipeline/` under the workspace root, wherever the
/// tool is run from.
pub fn pipeline_folder() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest.parent().and_then(Path::parent).unwrap_or(manifest).join("target").join("pipeline")
}

fn io(path: &Path, e: std::io::Error) -> Error {
    Error::Io { path: path.display().to_string(), detail: e.to_string() }
}

fn outside(path: &Path, root: &Path, why: &str) -> Error {
    Error::Usage(format!("{}: {why}; the tool writes only inside {}", path.display(), root.display()))
}

/// `path` with its deepest existing ancestor resolved to its real path (links in it followed) and
/// the components below that, which do not exist yet, appended as they are.
fn real(path: &Path) -> Result<PathBuf, Error> {
    let mut missing = Vec::new();
    let mut existing = path;
    while !existing.exists() {
        let (Some(parent), Some(name)) = (existing.parent(), existing.file_name()) else { break };
        missing.push(name);
        existing = parent;
    }
    let mut real = existing.canonicalize().map_err(|e| io(existing, e))?;
    real.extend(missing.into_iter().rev());
    Ok(real)
}

/// The folder outputs go to, inside the pipeline folder (see the [module](self) docs).
#[derive(Clone, Debug)]
pub struct Out {
    root: PathBuf,
    dir: PathBuf,
}

impl Out {
    /// `out` (default: `root` itself) inside `root`, created; refused if it lies outside `root`,
    /// has `..` in it, or passes through a link or a file.
    pub fn new(root: &Path, out: Option<&Path>) -> Result<Out, Error> {
        std::fs::create_dir_all(root).map_err(|e| io(root, e))?;
        let root = root.canonicalize().map_err(|e| io(root, e))?;
        let dir = match out {
            None => root.clone(),
            Some(out) => {
                if out.components().any(|c| c == Component::ParentDir) {
                    return Err(outside(out, &root, "`..` is not allowed"));
                }
                let out = if out.is_absolute() { out.to_path_buf() } else { std::env::current_dir().map_err(|e| io(Path::new("."), e))?.join(out) };
                real(&out)?
            }
        };
        let out = Out { root, dir: PathBuf::new() };
        let dir = out.dir(&dir)?;
        Ok(Out { dir, ..out })
    }

    /// The output folder, in the pipeline folder's real form.
    pub fn path(&self) -> &Path {
        &self.dir
    }

    /// `path`, a folder inside the pipeline folder, checked component by component and created
    /// where missing (see the [module](self) docs).
    pub fn dir(&self, path: &Path) -> Result<PathBuf, Error> {
        let rest = path.strip_prefix(&self.root).map_err(|_| outside(path, &self.root, "outside the pipeline folder"))?;
        let mut here = self.root.clone();
        for component in rest.components() {
            let Component::Normal(name) = component else {
                return Err(outside(path, &self.root, "only plain folder names are allowed below it"));
            };
            here.push(name);
            match std::fs::symlink_metadata(&here) {
                Ok(m) if m.file_type().is_symlink() => return Err(outside(&here, &self.root, "a symbolic link")),
                Ok(m) if !m.is_dir() => return Err(outside(&here, &self.root, "not a folder")),
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::NotFound => std::fs::create_dir(&here).map_err(|e| io(&here, e))?,
                Err(e) => return Err(io(&here, e)),
            }
        }
        Ok(here)
    }

    /// `path`, a file to write inside the pipeline folder: its folder checked as by [`Out::dir`],
    /// and the file itself missing or a regular file, never a link.
    pub fn file(&self, path: &Path) -> Result<PathBuf, Error> {
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            return Err(outside(path, &self.root, "not a file name"));
        };
        let file = self.dir(parent)?.join(name);
        match std::fs::symlink_metadata(&file) {
            Ok(m) if m.file_type().is_symlink() || !m.is_file() => Err(outside(&file, &self.root, "not a regular file")),
            Ok(_) => Ok(file),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(file),
            Err(e) => Err(io(&file, e)),
        }
    }
}
