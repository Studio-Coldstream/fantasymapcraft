//! Offline packaging regressions, run only on the local host by ci and the gate.

use std::path::Path;
use std::process::Command;

#[cfg(all(test, target_os = "linux"))]
fn sh(folder: &Path, script: &str) -> String {
    let mut sh = Command::new("bash");
    sh.current_dir(folder).args(["-euc", script]).env_remove("CARGO_TARGET_DIR").env_remove("DIST");
    // Not this checkout, where git sets them, as in a hook.
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        sh.env_remove(name);
    }
    let out = sh
        .env("CRAFT_FONTS_DIR", folder.join("fonts"))
        .env("FANTASYMAPCRAFT_COMMIT", "0123456789")
        .env("FANTASYMAPCRAFT_PROFILE", "release-checked")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// The commit a package tells is the checkout's, whatever the environment says, and says so where it is not all of it.
#[cfg(all(test, target_os = "linux"))]
#[test]
fn a_package_tells_the_commit_it_is_built_from() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let folder = std::env::temp_dir().join(format!("fmc-packaging-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("packaging")).unwrap();
    std::fs::create_dir_all(folder.join("fonts/fonts")).unwrap();
    for file in ["Cargo.toml", "packaging/env.sh"] {
        std::fs::copy(root.join(file), folder.join(file)).unwrap();
    }
    std::fs::write(folder.join(".gitignore"), "dist\nfonts\ntarget\n").unwrap();
    let told = || sh(&folder, r#"HERE=packaging; . packaging/env.sh; echo "${FANTASYMAPCRAFT_COMMIT:-none}""#);
    assert_eq!(told(), "none", "it is no checkout");
    let head = sh(
        &folder,
        "git init -q . && git add . && git -c user.name=t -c user.email=t@example.invalid -c commit.gpgsign=false commit -qm x && git rev-parse --short=10 HEAD",
    );
    assert_eq!(told(), head);
    std::fs::write(folder.join("Cargo.toml"), std::fs::read_to_string(folder.join("Cargo.toml")).unwrap() + "\n").unwrap();
    assert_eq!(told(), format!("{head}, changed"));
    // And no release is made of that.
    assert_eq!(sh(&folder, "(FANTASYMAPCRAFT_PROFILE=release; . packaging/env.sh) 2>/dev/null || echo refused"), "refused");
    std::fs::remove_dir_all(folder).unwrap();
}

/// Run both parts even when one fails, retaining each part's diagnostics.
pub fn run(root: &Path) -> Result<(), String> {
    let mut failures = Vec::new();
    let parts: [(&str, &str, &[&str]); 2] =
        [("shell packaging", "bash", &["packaging/tests.sh"]), ("macOS packaging", "python3", &["-B", "-m", "unittest", "discover", "-s", "packaging/macos"])];
    for (name, tool, args) in parts {
        let mut command = Command::new(tool);
        command.current_dir(root).args(args).env("PYTHONDONTWRITEBYTECODE", "1");
        // A caller's git overrides must not redirect the fixtures' checkout queries.
        for key in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
            command.env_remove(key);
        }
        let started = std::time::Instant::now();
        match command.output() {
            Err(error) => failures.push(format!("{name}: cannot run {tool}: {error}")),
            Ok(output) if output.status.success() => eprintln!("packaging: {name} passed ({:.2}s)", started.elapsed().as_secs_f64()),
            Ok(output) => {
                let tail = |bytes: &[u8]| {
                    let text = String::from_utf8_lossy(bytes);
                    let lines: Vec<_> = text.lines().collect();
                    lines[lines.len().saturating_sub(20)..].join("\n")
                };
                failures.push(format!(
                    "{name}: {tool} failed ({}, {:.2}s)\nstdout (last 20 lines):\n{}\nstderr (last 20 lines):\n{}",
                    output.status,
                    started.elapsed().as_secs_f64(),
                    tail(&output.stdout),
                    tail(&output.stderr)
                ));
            }
        }
    }
    if failures.is_empty() { Ok(()) } else { Err(failures.join("\n")) }
}
