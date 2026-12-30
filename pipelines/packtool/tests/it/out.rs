//! Outputs stay inside the pipeline folder: no `--out` outside it, no `..`, no link followed out.

use std::path::{Path, PathBuf};

use fantasymapcraft_base::Seed;
use packtool::generators::{self, REFERENCE};
use packtool::out::Out;

/// A fresh folder holding `pipeline/` (the root) and `outside/` with one candidate-like file that
/// must survive.
fn setup(test: &str) -> (PathBuf, PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("packtool-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (root, outside) = (base.join("pipeline"), base.join("outside"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("keep.toml"), "kept = true\n").unwrap();
    (base, root, outside)
}

fn untouched(outside: &Path) -> bool {
    let names: Vec<_> = std::fs::read_dir(outside).unwrap().map(|e| e.unwrap().file_name()).collect();
    names.len() == 1 && outside.join("keep.toml").is_file()
}

#[test]
fn an_out_folder_outside_the_pipeline_folder_or_through_dotdot_is_refused() {
    let (base, root, outside) = setup("out-outside");
    assert!(Out::new(&root, Some(&outside)).is_err(), "a folder beside the pipeline folder was accepted");
    assert!(Out::new(&root, Some(&root.join("..").join("outside"))).is_err(), "`..` climbed out of the pipeline folder");
    assert!(Out::new(&root, Some(&root.join("sub").join("..").join("sub"))).is_err(), "`..` is refused even when it stays inside");
    assert!(untouched(&outside), "something was written outside");
    let inside = Out::new(&root, Some(&root.join("sub"))).unwrap();
    let candidates = generators::generate(&REFERENCE, None, &[Seed(1)]).unwrap();
    let written = generators::write(&inside, &REFERENCE, &candidates).unwrap();
    let root = root.canonicalize().unwrap();
    assert!(written.iter().all(|p| p.starts_with(&root)), "a candidate was written outside the pipeline folder");
    std::fs::remove_dir_all(base).unwrap();
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_under_the_pipeline_folder_is_not_followed_to_write_or_delete() {
    let (base, root, outside) = setup("out-link");
    std::os::unix::fs::symlink(&outside, root.join("escape")).unwrap();
    assert!(Out::new(&root, Some(&root.join("escape"))).is_err(), "--out through a link was accepted");
    // A slot folder that is a link to elsewhere: `gen` would empty it, then write into it.
    let candidates_dir = root.join("reference").join("candidates");
    std::fs::create_dir_all(&candidates_dir).unwrap();
    std::os::unix::fs::symlink(&outside, candidates_dir.join(generators::reference::SLOT)).unwrap();
    let out = Out::new(&root, None).unwrap();
    let candidates = generators::generate(&REFERENCE, None, &[Seed(1)]).unwrap();
    assert!(generators::write(&out, &REFERENCE, &candidates).is_err(), "gen wrote through a linked slot folder");
    assert!(untouched(&outside), "gen deleted or wrote outside the pipeline folder through a link");
    std::fs::remove_dir_all(base).unwrap();
}

/// An absolute `--out` under the pipeline folder that does not exist yet, spelled as given (on
/// Windows not in `\\?\` form, on macOS through `/var` rather than `/private/var`), is accepted
/// and made inside the real pipeline folder.
#[test]
fn an_absolute_out_folder_not_made_yet_under_the_pipeline_folder_is_accepted() {
    let (base, root, outside) = setup("out-new-absolute");
    let wanted = root.join("new").join("deeper");
    let out = Out::new(&root, Some(&wanted)).unwrap_or_else(|e| panic!("{} refused: {e}", wanted.display()));
    assert!(out.path().starts_with(root.canonicalize().unwrap()) && out.path().is_dir(), "not made inside the pipeline folder");
    assert!(untouched(&outside));
    std::fs::remove_dir_all(base).unwrap();
}

/// A path reached through an aliased ancestor, a linked folder that resolves inside the pipeline
/// folder, is accepted and lands in the real folder; so is a root given through a link.
#[cfg(unix)]
#[test]
fn an_out_folder_reached_through_a_link_that_resolves_inside_is_accepted() {
    let (base, root, outside) = setup("out-alias");
    let alias = base.join("alias");
    std::os::unix::fs::symlink(&root, &alias).unwrap();
    let real_root = root.canonicalize().unwrap();
    let through = Out::new(&root, Some(&alias.join("sub"))).unwrap_or_else(|e| panic!("refused through an aliased parent: {e}"));
    assert_eq!(through.path(), real_root.join("sub"));
    let aliased_root = Out::new(&alias, Some(&alias.join("other"))).unwrap_or_else(|e| panic!("refused under an aliased root: {e}"));
    assert_eq!(aliased_root.path(), real_root.join("other"));
    let candidates = generators::generate(&REFERENCE, None, &[Seed(1)]).unwrap();
    let written = generators::write(&through, &REFERENCE, &candidates).unwrap();
    assert!(written.iter().all(|p| p.starts_with(&real_root)));
    assert!(untouched(&outside));
    std::fs::remove_dir_all(base).unwrap();
}
