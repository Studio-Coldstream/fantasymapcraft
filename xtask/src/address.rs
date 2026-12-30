//! `address`: the repository's address is what `repository` in the root `Cargo.toml` says, everywhere.
//!
//! The program and its packages take it from there (`crates/platform/src/about.rs`, `packaging/env.sh`). Where it has to be written out, in `README.md`
//! and the manual, and where somebody wrote it into a source or a script after all, another address than that is reported: so when the repository
//! moves, or is called otherwise, that line is changed and this names the rest: what has its name under another owner, and every address it had under
//! another name ([`BEFORE`], to which the one that is left is added). What tells of the past, `docs/progress.d/`, and other projects' texts are not looked at.

use std::path::Path;
use std::process::Command;

/// The places the repository was at under another name, each as owner and name: the one it is at now may be among them. One under the name it has now is
/// found without standing here, so nobody's account has to.
const BEFORE: &[(&str, &str)] = &[];
/// What stands before the owner in the addresses of a repository on GitHub.
const HOSTS: &[&str] = &[
    // sorted
    "api.github.com/repos/",
    "github.com/",
    "raw.githubusercontent.com/",
];
/// What is not ours, or tells of the past.
const NOT_READ: &[&str] = &[
    // sorted
    "ATTRIBUTION.md",
    "Cargo.lock",
    "NOTICE",
    "docs/progress.d/",
    "third_party/",
];

pub fn run(root: &Path) -> bool {
    match check(root) {
        Ok(at) => {
            println!("address: ok (https://github.com/{at})");
            true
        }
        Err(problems) => {
            for p in &problems {
                eprintln!("address: {p}");
            }
            eprintln!("address: {} problem(s); `repository` in the root Cargo.toml is the one place that says where the project lives", problems.len());
            false
        }
    }
}

/// Where the repository is.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    owner: String,
    name: String,
}

impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}

fn check(root: &Path) -> Result<Place, Vec<String>> {
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).map_err(|e| vec![format!("Cargo.toml: {e}")])?;
    let place = place(&manifest).map_err(|e| vec![e])?;
    let out = Command::new("git").current_dir(root).args(["ls-files", "-z"]).output().map_err(|e| vec![format!("can't run git ls-files: {e}")])?;
    if !out.status.success() {
        return Err(vec![format!("git ls-files: {}", out.status)]);
    }
    let mut problems = Vec::new();
    for rel in String::from_utf8_lossy(&out.stdout).split('\0').filter(|p| !p.is_empty() && !NOT_READ.iter().any(|not| p.starts_with(not))) {
        let bytes = match std::fs::read(root.join(rel)) {
            Ok(bytes) => bytes,
            // Deleted in the working tree and not yet staged, or a link to nothing.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                problems.push(format!("{rel}: can't read it: {e}"));
                continue;
            }
        };
        // Pictures and fonts have no addresses of ours.
        let Ok(text) = String::from_utf8(bytes) else { continue };
        problems.extend(others(&text, &place, BEFORE).into_iter().map(|(line, other)| format!("{rel}:{line}: says {other}, and the repository is {place}")));
    }
    if problems.is_empty() { Ok(place) } else { Err(problems) }
}

/// Where the repository is, as `[workspace.package]` of `manifest` says.
fn place(manifest: &str) -> Result<Place, String> {
    let package = manifest.split("[workspace.package]").nth(1).unwrap_or_default().split("\n[").next().unwrap_or_default();
    let address = package.lines().find_map(|l| l.strip_prefix("repository = \"")).and_then(|l| l.strip_suffix('"'));
    let address = address.ok_or("Cargo.toml: [workspace.package] has no `repository`")?;
    let name = |part: &str| !part.is_empty() && part != "." && part != ".." && !part.ends_with(".git") && part.chars().all(of_a_name);
    match address.strip_prefix("https://github.com/").and_then(|rest| rest.split_once('/')) {
        Some((owner, repository)) if name(owner) && name(repository) => Ok(Place { owner: owner.to_owned(), name: repository.to_owned() }),
        _ => Err(format!("Cargo.toml: `repository` is {address}, not https://github.com/OWNER/NAME")),
    }
}

fn of_a_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')
}

/// The addresses in `text` that are not `place` though they are the repository's: of its name under another owner, or of one of the places it was at `before`,
/// each with its line.
fn others(text: &str, place: &Place, before: &[(&str, &str)]) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    for (n, line) in (1..).zip(text.lines()) {
        for host in HOSTS {
            for (at, _) in line.match_indices(host) {
                // `api.github.com/` and the like end in another host's name.
                if line.get(..at).is_some_and(|before| before.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '.')) {
                    continue;
                }
                let rest = line.get(at + host.len()..).unwrap_or_default();
                let Some((who, name)) = rest.split_once('/') else { continue };
                let name = name.split(|c| !of_a_name(c)).next().unwrap_or_default().trim_end_matches('.');
                let name = name.strip_suffix(".git").unwrap_or(name);
                let was = before.iter().any(|(owner, called)| who.eq_ignore_ascii_case(owner) && name.eq_ignore_ascii_case(called));
                let ours = was || name.eq_ignore_ascii_case(&place.name) && !who.is_empty() && who.chars().all(of_a_name);
                if ours && (who, name) != (place.owner.as_str(), place.name.as_str()) {
                    found.push((n, format!("{who}/{name}")));
                }
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    // Not written out whole, or the check would find them here.
    fn at(host: &str, who: &str, rest: &str) -> String {
        format!("{host}{who}/fantasymapcraft{rest}")
    }

    fn place_of(owner: &str, name: &str) -> Place {
        Place { owner: owner.to_owned(), name: name.to_owned() }
    }

    fn lines(found: &[(usize, String)]) -> Vec<usize> {
        found.iter().map(|(n, _)| *n).collect()
    }

    #[test]
    fn another_address_of_the_repository_is_named_with_its_line() {
        let text = [
            at("https://github.com/", "one", "/wiki"),
            at("see https://github.com/", "two", ")."),
            at("https://api.github.com/repos/", "two", "/releases"),
            at("git+https://github.com/", "two", ".git"),
            at("https://github.com/", "one", "-other"),
            "https://github.com/two/another".to_owned(),
        ]
        .join("\n");
        let found = others(&text, &place_of("one", "fantasymapcraft"), &[]);
        assert_eq!(lines(&found), [2, 3, 4], "{found:?}");
        assert_eq!(lines(&others(&text, &place_of("two", "fantasymapcraft"), &[])), [1]);
    }

    /// Moved to a new owner and called otherwise, all of what it was before is found, and nothing of what it is now; so too when it goes back.
    #[test]
    fn a_repository_that_moved_and_has_a_new_name_is_followed() {
        let text = [
            at("https://github.com/", "one", "/wiki"),
            "https://github.com/three/maps/wiki".to_owned(),
            "https://github.com/someone/maps".to_owned(),
            "https://github.com/one/another".to_owned(),
        ]
        .join("\n");
        assert_eq!(lines(&others(&text, &place_of("three", "maps"), &[("one", "fantasymapcraft")])), [1, 3]);
        assert_eq!(lines(&others(&text, &place_of("one", "fantasymapcraft"), &[("one", "fantasymapcraft"), ("three", "maps")])), [2]);
    }

    #[test]
    fn owner_and_name_are_read_from_the_workspaces_package() {
        let manifest =
            |line: &str| format!("[package]\nrepository = \"https://github.com/other/x\"\n[workspace.package]\nversion = \"1\"\n{line}\n\n[profile]\n");
        for (owner, name) in [("one", "fantasymapcraft"), ("some-one", "new.name")] {
            assert_eq!(place(&manifest(&format!("repository = \"https://github.com/{owner}/{name}\""))), Ok(place_of(owner, name)));
        }
        for bad in [
            "http://github.com/one/name",
            "https://github.com/one/name/",
            "https://github.com/one",
            "https://github.com/one/..",
            "https://example.org/one/name",
        ] {
            assert!(place(&manifest(&format!("repository = \"{bad}\""))).is_err(), "{bad}");
        }
        assert!(place(&manifest("")).is_err());
    }
}
