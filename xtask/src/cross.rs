//! A C compiler for the other systems, for crates that build C (`ring`): zig's, by which the Windows builds are linked already
//! ([`crate::gate::link`]). Without one a crate's build script asks this computer's compiler for a macOS or a Windows object and fails,
//! also where cargo only checks.
//!
//! cc-rs, which such build scripts use, takes a compiler and an archiver for each target from the environment (`CC_<target>`, `AR_<target>`).
//! They are small scripts in a folder below `target/cross-c/` that is named after what is in them and which zig they run. So the path stays the
//! same from run to run, as cargo runs a build script again when it changes; another zig has a folder of its own, and neither takes the place of
//! the compiler a running build uses nor passes for the one that made the objects there are.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

use craft_xtask::runner;

use crate::gate::version;
use crate::sha256;

/// The targets cargo checks or builds for from Linux: Rust's name, zig's, and zig's archiver, which takes the arguments of `ar` or of
/// Microsoft's `lib`, as cc-rs gives them for the target.
///
/// `msvc` is only linted and never linked, so its objects may be mingw's: zig has those headers, and has none of Microsoft's.
const TARGETS: &[(&str, &str, &str)] = &[
    ("aarch64-apple-darwin", "aarch64-macos", "ar"),
    ("x86_64-pc-windows-gnullvm", "x86_64-windows-gnu", "ar"),
    ("x86_64-pc-windows-msvc", "x86_64-windows-gnu", "lib"),
];

/// The zig that is there: asked for with `FMC_GATE_ZIG`, or the one on the `PATH`.
pub struct Zig {
    pub path: PathBuf,
    pub version: String,
}

impl Zig {
    pub fn find() -> Result<Zig, String> {
        Self::named(&std::env::var_os("FMC_GATE_ZIG").unwrap_or_else(|| "zig".into()), std::env::var_os("PATH").as_deref())
    }

    /// The zig called `name`: a path, or a name to look up in the folders of `path`.
    fn named(name: &OsStr, path: Option<&OsStr>) -> Result<Zig, String> {
        let missing = || format!("can't run {} (set FMC_GATE_ZIG to the zig binary)", name.display());
        let bare = Path::new(name).components().count() == 1 && !name.to_string_lossy().contains(std::path::is_separator);
        let found = if bare {
            let file = format!("{}{}", name.display(), std::env::consts::EXE_SUFFIX);
            std::env::split_paths(path.unwrap_or_default()).map(|dir| dir.join(&file)).find(|at| at.is_file())
        } else {
            Some(PathBuf::from(name))
        };
        let path = found.and_then(|at| std::path::absolute(at).ok()).ok_or_else(missing)?;
        let version = version(&path, &["version"]).ok_or_else(missing)?;
        Ok(Zig { path, version })
    }
}

/// The compilers and archivers, written out.
pub struct CTools {
    dir: PathBuf,
}

impl CTools {
    /// Writes the scripts for `zig` below `root`'s target folder, where they are not there as they should be.
    pub fn setup(root: &Path, zig: &Zig) -> Result<CTools, String> {
        let run = quoted(zig.path.as_os_str())?;
        let scripts: Vec<(String, String)> = TARGETS
            .iter()
            .flat_map(|(target, zig_target, archiver)| {
                [(format!("cc-{target}"), compiler(&run, zig_target)), (format!("ar-{target}"), format!("#!/bin/sh\nexec {run} {archiver} \"$@\"\n"))]
            })
            .collect();
        let of = scripts.iter().fold(zig.version.clone(), |all, (name, text)| format!("{all}\n{name}\n{text}"));
        let key: String = sha256::hex(of.as_bytes()).chars().take(16).collect();
        let dir = root.join("target/cross-c").join(key);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for (name, text) in &scripts {
            write_script(&dir.join(name), text)?;
        }
        Ok(CTools { dir })
    }

    /// Points `cmd` (a cargo command) at the C compiler of `target`. cc-rs reads the name with the target's own hyphens first, so one of those
    /// from outside is taken away.
    pub fn apply(&self, cmd: &mut Command, target: &str) {
        for (tool, file) in [("CC", "cc"), ("AR", "ar")] {
            cmd.env_remove(format!("{tool}_{target}")).env(format!("{tool}_{}", target.replace('-', "_")), self.dir.join(format!("{file}-{target}")));
        }
    }
}

/// The compiler for `zig_target`, `zig` being a word of a shell script. cc-rs names the target in clang's words and in Apple's, which zig does
/// not read: it has its own.
fn compiler(zig: &str, zig_target: &str) -> String {
    format!(
        r#"#!/bin/sh
# Written by cargo xtask (xtask/src/cross.rs).
skip=
for arg do
  shift
  if [ -n "$skip" ]; then skip=; continue; fi
  case "$arg" in
    --target=*) ;;
    -arch) skip=1 ;;
    *) set -- "$@" "$arg" ;;
  esac
done
exec {zig} cc -target {zig_target} "$@"
"#
    )
}

/// `word` as one word of a shell script.
fn quoted(word: &OsStr) -> Result<String, String> {
    let word = word.to_str().ok_or_else(|| format!("{}: not a Unicode path", word.display()))?;
    Ok(format!("'{}'", word.replace('\'', r"'\''")))
}

/// Writes the script `text` at `path`, whole or not at all: another xtask may be running the one there. One that is there already is made to run.
fn write_script(path: &Path, text: &str) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("{}: {e}", path.display());
    if std::fs::read_to_string(path).is_ok_and(|there| there == text) {
        return may_run(path).map_err(failed);
    }
    let part = path.with_extension(format!("{}.part", std::process::id()));
    std::fs::write(&part, text).and_then(|()| may_run(&part)).and_then(|()| std::fs::rename(&part, path)).map_err(failed)
}

/// Gives the script at `path` the right to run, where it lacks it.
fn may_run(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if std::fs::metadata(path)?.permissions().mode() & 0o777 != 0o755 {
            return std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755));
        }
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Lints `packages` (cargo's arguments, such as `--workspace`) for `target`, one of the other systems.
pub fn clippy(root: &Path, target: &str, packages: &[&str]) -> Result<(), String> {
    let tools = CTools::setup(root, &Zig::find()?)?;
    let mut cargo = runner::cargo(root);
    tools.apply(&mut cargo, target);
    let args = clippy_args(target, packages);
    cargo.args(&args);
    runner::run(cargo, &format!("cargo {}", args.join(" ")))
}

/// The arguments of [`clippy`].
pub fn clippy_args<'a>(target: &'a str, packages: &[&'a str]) -> Vec<&'a str> {
    [&["clippy"], packages, &["--all-targets", "--locked", "--target", target, "--", "-D", "warnings"]].concat()
}

#[cfg(all(test, unix))]
mod tests {
    use std::ffi::OsString;
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    const MAC: &str = "aarch64-apple-darwin";

    /// A folder of the test's own, with a quote and a space in its path, and a zig in it of `version` that says what it was given.
    struct Place(PathBuf);

    impl Place {
        fn new(test: &str) -> Place {
            let root = std::env::temp_dir().join(format!("xtask cross'c {test} {}", std::process::id()));
            std::fs::create_dir_all(&root).unwrap();
            Place(root)
        }

        fn zig(&self, version: &str) -> Zig {
            let text = format!("#!/bin/sh\nif [ \"$1\" = version ]; then echo {version}; else printf '%s\\n' \"$@\"; fi\n");
            // Written by another process: a file this one has open to write cannot be run, nor while a test beside this one starts a program.
            let mut written = Command::new("sh");
            written.args(["-c", "printf %s \"$1\" >zig.part && chmod 755 zig.part && mv zig.part zig", "sh", &text]);
            assert!(written.current_dir(&self.0).status().unwrap().success());
            Zig::named(OsStr::new("zig"), Some(self.0.as_os_str())).unwrap()
        }

        /// What a build script is told to compile with for [`MAC`].
        fn tool(&self, zig: &Zig, name: &str) -> PathBuf {
            let mut cargo = Command::new("cargo");
            CTools::setup(&self.0, zig).unwrap().apply(&mut cargo, MAC);
            PathBuf::from(cargo.get_envs().find(|(n, _)| *n == name).unwrap().1.unwrap())
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// What the script `program` says; sh reads it, for the same reason.
    fn run(program: &Path, args: &[&str]) -> Vec<String> {
        String::from_utf8(Command::new("sh").arg(program).args(args).output().unwrap().stdout).unwrap().lines().map(str::to_owned).collect()
    }

    /// zig is told the target in its own words alone, and gets every other argument as it was, also one with a space.
    #[test]
    fn zig_gets_its_own_target_and_the_other_arguments_as_they_were() {
        let place = Place::new("arguments");
        let zig = place.zig("1");
        let out = run(&place.tool(&zig, "CC_aarch64_apple_darwin"), &["-O3", "-arch", "arm64", "--target=arm64-apple-macosx", "-I", "a folder", "-c", "x.c"]);
        assert_eq!(out, ["cc", "-target", "aarch64-macos", "-O3", "-I", "a folder", "-c", "x.c"]);
        assert_eq!(run(&place.tool(&zig, "AR_aarch64_apple_darwin"), &["cq", "x.a"]), ["ar", "cq", "x.a"]);
    }

    /// cc-rs reads `CC_aarch64-apple-darwin` before `CC_aarch64_apple_darwin`: the first, from outside, does not reach it.
    #[test]
    fn a_compiler_named_outside_does_not_take_the_place_of_zigs() {
        let place = Place::new("outside");
        let mut cargo = Command::new("cargo");
        for name in ["CC_aarch64-apple-darwin", "CC_aarch64_apple_darwin", "AR_aarch64-apple-darwin", "AR_aarch64_apple_darwin"] {
            cargo.env(name, "/usr/bin/other");
        }
        CTools::setup(&place.0, &place.zig("1")).unwrap().apply(&mut cargo, MAC);
        let ours: Vec<_> = cargo.get_envs().filter_map(|(name, to)| Some((name.to_str()?, Path::new(to?)))).collect();
        assert!(ours.len() == 2 && ours.iter().all(|(name, to)| !name.contains('-') && to.starts_with(&place.0)), "{ours:?}");
    }

    /// The path is the same as long as nothing changes, so that cargo builds nothing again; another zig has another one, and the first stays.
    #[test]
    fn each_zig_has_scripts_of_its_own_at_a_path_that_stays() {
        let place = Place::new("path");
        let first = place.tool(&place.zig("1"), "CC_aarch64_apple_darwin");
        assert_eq!(place.tool(&place.zig("1"), "CC_aarch64_apple_darwin"), first);
        let text = std::fs::read(&first).unwrap();
        let other = place.tool(&place.zig("2"), "CC_aarch64_apple_darwin");
        assert!(other != first && std::fs::read(&first).unwrap() == text, "{other:?}");
    }

    #[test]
    fn a_script_that_lost_its_right_to_run_gets_it_again() {
        let place = Place::new("rights");
        let zig = place.zig("1");
        let compiler = place.tool(&zig, "CC_aarch64_apple_darwin");
        std::fs::set_permissions(&compiler, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(place.tool(&zig, "CC_aarch64_apple_darwin"), compiler);
        assert_eq!(std::fs::metadata(&compiler).unwrap().permissions().mode() & 0o777, 0o755);
    }

    /// Said before cargo is started, whether anything there is needs a C compiler or not.
    #[test]
    fn a_zig_that_is_not_there_is_said() {
        let place = Place::new("missing");
        for name in [OsString::from("zig"), place.0.join("zig").into_os_string()] {
            let why = Zig::named(&name, Some(place.0.as_os_str())).err().unwrap();
            assert!(why.contains("FMC_GATE_ZIG"), "{why}");
        }
    }
}
