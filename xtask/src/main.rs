//! `cargo xtask <command>`: FantasyMapCraft's repository checks (architecture §9.1).
//!
//! Every command exits with a failure status when its check fails or cannot run; it
//! never passes silently.

mod address;
mod assets;
mod cards;
mod cross;
mod determinism;
mod fmt;
mod freeze;
mod gate;
mod i18n;
mod json_floats;
mod layers;
mod licences;
mod lists;
mod metadata;
mod notices;
mod packaging;
mod pins;
mod progress;
mod remote;
mod scorecard;
mod secrets;
mod select;
mod sha256;
mod testrun;
mod tools;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use craft_xtask::runner::{self, RunOptions, Step, TestMode};

const USAGE: &str = "usage: cargo xtask <command>

  fmt [--check]        rustfmt every workspace target (--check: report, don't write)
  layers [--mermaid]   the crate layer map, egui confinement and per-crate clippy.toml files
                       (--mermaid: print the layer diagram)
  i18n                 text shown without a lookup, and templates whose places and arguments differ;
                       writes target/i18n/en.txt; --catalog <locale> refreshes editable JSON
  json-floats          JSON floats round-trip in app builds; members inherit serde_json
  tools [--write]      check command coverage and docs/tools.md (--write: regenerate)
  lists                hand-written lists marked `// sorted` are sorted, one item per line
  wasm                 build layers L0-L6 for wasm32-unknown-unknown, and lint the browser app
  deny                 cargo-deny: advisories, licences, bans, sources
  licences             every licence expression is on our list (an OR by a recorded choice)
  notices [--check]    write NOTICE and the dependency part of ATTRIBUTION.md (--check: compare)
  packaging            offline shell and macOS packaging regression tests (synthetic fixtures)
  pins                 one craft-libs rev, merged on main; patch entries match craft-libs
  address              the repository is called by the address in the root Cargo.toml everywhere
  secrets [--history]  no secrets or local files in what git would commit (--history: every commit)
  cards                every crate and app has an agent card (README.md) with the required headings,
                       its dependency line, and the tests and paths it names existing (referential
                       integrity only, not truth; builds the workspace's tests to list them)
  scorecard            docs/scorecard.md and docs/accessibility.md: every promise names what checks it
                       or says what nobody has checked, and the tests and paths named exist
  assets [--base REV] [--write]
                       rule 24 for packs and the pipeline's records (R4 plan section 3.5): every
                       pack's record rules through `packtool assets` (rule 6 rebuilds here), rule 1
                       against REV (without --base: reported not run), ATTRIBUTION.md covering
                       packs/ and the pipeline's input roots, its generated pack rows (--write:
                       write them) and the policy's licences on AGENTS.md's list; writes
                       target/assets/report.md with the approvals added since REV
  freeze [--write | --check]
                       the golden files a final version of the map format is remembered by: a
                       rehearsal on a copy of the tree in which it is final, which changes nothing
                       here and leaves them in target/freeze/golden (--write: write them where they
                       are kept, once, refused while the version is a draft; --check: none that was
                       committed has changed, part of ci)
  windows CARGO-ARGS   cargo for Windows from here, linked by zig as the gate's Wine steps are
                       (packaging/windows/package.sh builds with it)
  clippy-others [PACKAGES]
                       clippy -D warnings for Windows and macOS from here, as the gate runs it: PACKAGES are
                       cargo's arguments, such as `-p fantasymapcraft`, or the workspace when none is given
  ci [--base REV]      all of the above in check mode, clippy -D warnings, tests (assets' rule 1
                       against REV; not run without it)
  gate [--auto | --durability] [--remote [--sequential]]
                       the merge gate (D32): ci (assets against origin/main), xtask's tests, the release-only tests, Windows and macOS clippy, the tests
                       under Wine; writes target/gate/report.md (--durability: also the durability
                       tests at the nightly seed counts, on Linux and under Wine; --auto: the steps
                       chosen from the diff against origin/main, fetched in the run: Markdown only
                       runs the lightweight steps, code the full gate, a durability path, shared
                       crate, manifest or unknown path the full gate with --durability; a dirty tree
                       or an empty or untrustworthy diff fails; --remote: also the tests on the
                       Windows and macOS test boxes that answer, beside the Linux tests, or after them
                       with --sequential)
  conformance [ARGS]   the conformance harness (P1-G4): the corpus replayed headless, the wet frame
                       against the dry one at every handoff, measured by B.3 with C5's numbers, on
                       the hardware adapter (--adapter software: llvmpipe); prints the adapter and
                       writes target/conformance/report.md and report.json; fails when a brush
                       fails C5 (ARGS: see crates/testkit/src/bin/fmc-conformance.rs). Not part of
                       ci or the gate: it needs a GPU and judges hypotheses H1 and H2.
  determinism [--static | --on <host|wine|win|mac>] [ARGS]
                       the canonical-arithmetic lists of the geometry crates' clippy.toml and a scan
                       of L0-L7 for clocks, randomness and hash maps (an allowlist in
                       xtask/src/determinism.rs), then the corpus replayed through the engine with
                       batch splits and 1 and N workers, every output hashed and compared; writes
                       target/determinism/<target>.json (--static: the checks alone; --on wine:
                       the replay cross-built and run under Wine, <target>-wine.json; --on win|mac:
                       on that test box, at HEAD of a clean tree, the file fetched; ARGS: see
                       crates/testkit/src/bin/fmc-determinism.rs). Not part of ci or the gate.
  determinism compare FIRST.json SECOND.json
                       compare two targets' files; names the first differing case
  remote <win|mac> [--durability]
                       the tests on a test box over SSH (fmc-win, fmc-mac), at HEAD of a clean tree;
                       writes its section into target/gate/report.md; a box that does not answer is
                       reported as skipped and the command fails
  progress             list the progress fragments in docs/progress.d/, oldest first (not in ci)";

fn main() -> ExitCode {
    // The gate's Wine steps run this xtask as the linker (gate::link).
    if let Some(zig) = std::env::var_os(gate::LINK_ZIG_ENV) {
        return gate::link(&zig);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first().map(String::as_str) else {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    };
    let flags: Vec<&str> = args.iter().skip(1).map(String::as_str).collect();
    let root = match runner::root(Path::new(env!("CARGO_MANIFEST_DIR"))) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("xtask: {e}");
            return ExitCode::FAILURE;
        }
    };
    if cmd == "remote" {
        return match remote::parse_args(&flags) {
            Ok((kind, durability)) => {
                if remote::run(&root, kind, durability) {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                }
            }
            Err(e) => {
                eprintln!("xtask remote: {e}\n\n{USAGE}");
                ExitCode::FAILURE
            }
        };
    }
    if cmd == "determinism" {
        return if determinism::run(&root, &flags) { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    if cmd == "conformance" {
        return if report("conformance", conformance(&root, &flags)) { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    if cmd == "windows" {
        return if report("windows", gate::windows(&root, &flags)) { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    if cmd == "clippy-others" {
        let packages = if flags.is_empty() { vec!["--workspace"] } else { flags };
        let each = gate::CLIPPY_TARGETS.iter().map(|(os, target)| report(&format!("clippy ({os})"), cross::clippy(&root, target, &packages)));
        return if each.fold(true, |all, ok| all & ok) { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    // `--base REV` (ci, assets): the one flag with a value.
    let mut flags = flags;
    let mut base = assets::Base::NotGiven;
    if matches!(cmd, "ci" | "assets")
        && let Some(i) = flags.iter().position(|f| *f == "--base")
    {
        match flags.get(i + 1) {
            Some(rev) if !rev.starts_with('-') => base = assets::Base::Given((*rev).to_owned()),
            _ => {
                eprintln!("xtask {cmd}: --base needs a revision\n\n{USAGE}");
                return ExitCode::FAILURE;
            }
        }
        flags.drain(i..i + 2);
    }
    let mut catalog_locale = None;
    if cmd == "i18n"
        && let Some(i) = flags.iter().position(|f| *f == "--catalog")
    {
        match flags.get(i + 1) {
            Some(code) if !code.starts_with('-') => catalog_locale = Some(*code),
            _ => {
                eprintln!("xtask i18n: --catalog needs a locale");
                return ExitCode::FAILURE;
            }
        }
        flags.drain(i..i + 2);
    }
    let known_flags: &[&str] = match cmd {
        "fmt" | "notices" => &["--check"],
        "assets" | "tools" => &["--write"],
        "layers" => &["--mermaid"],
        "freeze" => &["--check", "--write"],
        "secrets" => &["--history"],
        "gate" => &["--auto", "--durability", "--remote", "--sequential"],
        _ => &[],
    };
    if let Some(f) = flags.iter().find(|f| !known_flags.contains(f)) {
        eprintln!("xtask {cmd}: unknown argument {f}\n\n{USAGE}");
        return ExitCode::FAILURE;
    }
    let has = |f: &str| flags.contains(&f);
    let ok = match cmd {
        "fmt" => fmt::run(&root, has("--check")),
        "layers" => layers::run(&root, has("--mermaid")),
        "wasm" => report("wasm", wasm(&root)),
        "deny" => report("deny", deny(&root)),
        "licences" | "licenses" => licences::run(&root),
        "notices" => notices::run(&root, has("--check")),
        "pins" => pins::run(&root),
        "address" => address::run(&root),
        "secrets" => secrets::secrets(&root, has("--history")),
        "cards" => cards::run(&root),
        "scorecard" => report("scorecard", scorecard::run(&root, USAGE)),
        "tools" => report("tools", tools::run(&root, has("--write"))),
        "progress" => progress::run(&root),
        "packaging" => report("packaging", packaging::run(&root)),
        "ci" => report("ci", ci(&root, &base)),
        "freeze" => report("freeze", freeze::run(&root, has("--write"), has("--check"))),
        "assets" => report("assets", assets::run(&root, &base, has("--write")).map(|_| ())),
        "lists" => lists::run(&root),
        "i18n" => report("i18n", i18n::run_catalog(&root, catalog_locale)),
        "json-floats" => report("json-floats", json_floats::run(&root)),
        "gate" if has("--auto") && has("--durability") => {
            eprintln!("xtask gate: --auto chooses whether the durability tests run; give --durability without --auto to run them anyway");
            false
        }
        "gate" => {
            let opts = gate::Options { durability: has("--durability"), remote: has("--remote"), auto: has("--auto"), sequential: has("--sequential") };
            gate::run(&root, opts, |logs, base| checks(&root, logs, base))
        }
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            true
        }
        other => {
            eprintln!("xtask: unknown command {other}\n\n{USAGE}");
            false
        }
    };
    if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn report(name: &str, result: Result<(), String>) -> bool {
    match result {
        Ok(()) => true,
        Err(e) => {
            eprintln!("{name}: {e}");
            false
        }
    }
}

/// Build every present library up to rank [`layers::WASM_TOP`] for the browser target, and the app that runs there.
fn wasm(root: &Path) -> Result<(), String> {
    const TARGET: &str = "wasm32-unknown-unknown";
    let sysroot = std::process::Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .args(["--print", "sysroot"])
        .output()
        .map_err(|e| format!("can't run rustc: {e}"))?;
    let sysroot = PathBuf::from(String::from_utf8_lossy(&sysroot.stdout).trim());
    if !sysroot.join("lib/rustlib").join(TARGET).is_dir() {
        return Err(format!("the {TARGET} standard library is not installed; run `rustup target add {TARGET}`"));
    }
    let meta = metadata::load(root, &["--no-deps"])?;
    let mut crates: Vec<&str> = metadata::members(&meta)
        .into_iter()
        .map(|p| metadata::str_of(p, "name"))
        .filter(|n| matches!(layers::place(n), Some(layers::Place::Layer(rank)) if rank <= layers::WASM_TOP))
        .collect();
    crates.sort_unstable();
    if crates.is_empty() {
        return Err(format!("no library crate at or below rank {} exists", layers::WASM_TOP));
    }
    let mut cmd = runner::cargo(root);
    cmd.args(["build", "--target", TARGET]);
    for c in &crates {
        cmd.args(["-p", c]);
    }
    runner::run(cmd, &format!("cargo build --target {TARGET} -p {}", crates.join(" -p ")))?;
    // Linted, as no other check compiles what is only there for a browser.
    let mut cmd = runner::cargo(root);
    cmd.args(["clippy", "--target", TARGET, "-p", "fantasymapcraft-web", "-p", "fantasymapcraft-ui-egui", "-p", "fantasymapcraft-platform"]);
    cmd.args(["--locked", "--", "-D", "warnings"]);
    runner::run(cmd, &format!("cargo clippy --target {TARGET} -p fantasymapcraft-web"))?;
    println!("wasm: ok ({} crates at or below rank {} build for {TARGET}, and the browser app)", crates.len(), layers::WASM_TOP);
    Ok(())
}

/// The conformance harness (`fmc-conformance` in `testkit`), with `args` passed on and the commit
/// measured (with `-dirty` when the tree has changes).
fn conformance(root: &Path, args: &[&str]) -> Result<(), String> {
    let mut commit = gate::git(root, &["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".into());
    if select::dirty(root).unwrap_or(true) {
        commit.push_str("-dirty");
    }
    let out = root.join("target/conformance");
    let mut cmd = runner::cargo(root);
    cmd.args(["run", "--locked", "-p", "fantasymapcraft-testkit", "--bin", "fmc-conformance", "--", "--commit", &commit, "--out"]);
    cmd.arg(&out);
    cmd.args(args);
    runner::run(cmd, "cargo run -p fantasymapcraft-testkit --bin fmc-conformance")
}

/// cargo-deny's four checks, or a clear failure when it isn't installed.
fn deny(root: &Path) -> Result<(), String> {
    let installed = runner::cargo(root).args(["deny", "--version"]).output().is_ok_and(|o| o.status.success());
    if !installed {
        return Err("cargo-deny is not installed; install it with `cargo install cargo-deny --locked` and run again".into());
    }
    let mut cmd = runner::cargo(root);
    cmd.args(["deny", "check", "advisories", "licenses", "bans", "sources"]);
    runner::run(cmd, "cargo deny check advisories licenses bans sources")
}

/// A check of the `ci` command, which the gate runs too.
pub struct Check<'a> {
    pub name: String,
    /// The command it runs, for the gate's report.
    pub command: String,
    /// Runs the check; a pass returns what it found ("412 passed in 26 test binaries"), maybe nothing.
    pub run: Box<dyn FnMut() -> Result<String, String> + 'a>,
}

impl<'a> Check<'a> {
    fn new(name: &str, command: &str, mut run: impl FnMut() -> Result<(), String> + 'a) -> Self {
        Check::detailed(name, command, move || run().map(|()| String::new()))
    }

    fn detailed(name: &str, command: &str, run: impl FnMut() -> Result<String, String> + 'a) -> Self {
        Check { name: name.into(), command: command.into(), run: Box::new(run) }
    }
}

/// The checks of `cargo xtask ci`, in order, with the test log in `logs` and `assets`' rule 1
/// against `base`.
fn checks(root: &Path, logs: PathBuf, base: assets::Base) -> Vec<Check<'_>> {
    let check = |name: &str, ok: bool| if ok { Ok(()) } else { Err(format!("{name} failed")) };
    let test = runner::nextest_or_test(root, "xtask", TestMode::CargoTest, &["--all-targets"]).map_err(String::from);
    let test_label = test.as_ref().map_or_else(|_| "cargo test --workspace --exclude xtask --all-targets".to_string(), |(_, l)| l.clone());
    let mut test = Some(test);
    vec![
        Check::detailed("environment", "no test runner, linker, rustflags, target or rustc-wrapper override", testrun::check_env),
        Check::new("fmt", "cargo xtask fmt --check", move || check("fmt --check", fmt::run(root, true))),
        Check::new("secrets", "cargo xtask secrets", move || check("secrets", secrets::secrets(root, false))),
        Check::new("address", "cargo xtask address", move || check("address", address::run(root))),
        Check::new("layers", "cargo xtask layers", move || check("layers", layers::run(root, false))),
        Check::new("json-floats", "cargo xtask json-floats", move || json_floats::run(root)),
        Check::new("i18n", "cargo xtask i18n", move || i18n::run(root)),
        Check::new("lists", "cargo xtask lists", move || check("lists", lists::run(root))),
        Check::new("packaging", "cargo xtask packaging", move || packaging::run(root)),
        Check::new("pins", "cargo xtask pins", move || check("pins", pins::run(root))),
        Check::new("licences", "cargo xtask licences", move || check("licences", licences::run(root))),
        Check::new("notices", "cargo xtask notices --check", move || check("notices --check", notices::run(root, true))),
        Check::new("deny", "cargo deny check advisories licenses bans sources", move || deny(root)),
        Check::new("clippy", "cargo clippy --workspace --all-targets -- -D warnings", move || {
            let mut c = runner::cargo(root);
            c.args(["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"]);
            runner::run(c, "cargo clippy --workspace --all-targets -- -D warnings")
        }),
        Check::detailed("test", &test_label, move || {
            let (c, label) = test.take().ok_or("the test step ran twice")??;
            testrun::run(c, &label, &logs.join("test.log"), None).map(|t| t.to_string())
        }),
        Check::detailed("assets", &assets_label(&base), move || assets::run(root, &base, false)),
        Check::new("freeze", "cargo xtask freeze --check", move || freeze::run(root, false, true)),
        Check::new("tools", "cargo xtask tools", move || tools::run(root, false)),
        Check::new("cards", "cargo xtask cards", move || check("cards", cards::run(root))),
        Check::new("scorecard", "cargo xtask scorecard", move || scorecard::run(root, USAGE)),
        Check::new("wasm", "cargo xtask wasm", move || wasm(root)),
    ]
}

/// The `assets` step's command, for the report.
fn assets_label(base: &assets::Base) -> String {
    match base {
        assets::Base::Given(rev) => format!("cargo xtask assets --base {rev}"),
        assets::Base::NotGiven | assets::Base::Missing(_) => "cargo xtask assets".into(),
    }
}

fn ci(root: &Path, base: &assets::Base) -> Result<(), String> {
    let mut steps: Vec<Step<'_>> = checks(root, root.join("target/gate/logs"), base.clone())
        .into_iter()
        .map(|mut c| Step::new(c.name, move |_| (c.run)().map(|_| ())).with_command(c.command))
        .collect();
    let result = runner::run_steps(&mut steps, &RunOptions::default().with_title("cargo xtask ci"));
    if *base == assets::Base::NotGiven {
        eprintln!("ci: assets' rule 1 (records are append-only) did not run: give --base REV to run it against a commit");
    }
    eprintln!("ci: xtask's own tests are not in the gate (the running xtask can't be rebuilt on Windows); run `cargo test -p xtask`");
    result.map(|_| ()).map_err(String::from)
}
