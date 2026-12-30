//! `layers [--mermaid]`: the crate layer map (architecture §1.2) and its checks.
//!
//! - Every workspace package is in [`MAP`].
//! - A crate depends only on crates in strictly lower ranks; `testkit` only as a dev-dependency;
//!   apps and tools are never depended on.
//! - Only `ui-egui`, the desktop app and the feel rig depend on the egui family (egui, eframe, winit, rfd,
//!   AccessKit and egui's own sub-crates).
//! - Only the desktop app depends on `craft-update` and `ureq`, which go to the network.
//! - Every crate in `crates/` has a `clippy.toml` that repeats every entry of the root one (clippy
//!   reads only the nearest file) and, except the crates that implement I/O, the I/O bans.
//!
//! `--mermaid` prints the layer diagram from the same table and the dependency edges that exist.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;

use crate::metadata::{self, array, str_of};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    /// A library rank: L0–L8 use 0–80, with free ranks between them.
    Layer(u8),
    /// Test support: a dev-dependency only.
    Dev,
    /// A shipped binary: depends on the layers, never depended on.
    App,
    /// A repository tool: never depended on.
    Tool,
}

use Place::{App, Dev, Layer, Tool};

/// The layer of every crate, planned or present (architecture §1.2). A new crate goes here first.
pub const MAP: &[(&str, Place)] = &[
    ("fantasymapcraft-base", Layer(0)),
    ("fantasymapcraft-geom", Layer(10)),
    ("fantasymapcraft-platform", Layer(10)),
    ("fantasymapcraft-journal", Layer(10)),
    ("fantasymapcraft-stroke", Layer(10)),
    ("fantasymapcraft-brush-model", Layer(20)),
    ("fantasymapcraft-doc", Layer(30)),
    ("fantasymapcraft-pack", Layer(30)),
    ("fantasymapcraft-brush", Layer(40)),
    ("fantasymapcraft-lines", Layer(40)),
    ("fantasymapcraft-paper", Layer(40)),
    ("fantasymapcraft-text", Layer(40)),
    ("fantasymapcraft-scatter", Layer(40)),
    ("fantasymapcraft-worldgen", Layer(40)),
    ("fantasymapcraft-city", Layer(40)),
    ("fantasymapcraft-battle", Layer(40)),
    ("fantasymapcraft-marks", Layer(42)),
    ("fantasymapcraft-region", Layer(44)),
    ("fantasymapcraft-derive", Layer(50)),
    ("fantasymapcraft-format", Layer(50)),
    ("fantasymapcraft-render", Layer(60)),
    ("fantasymapcraft-gpu", Layer(60)),
    ("fantasymapcraft-pack-build", Layer(65)),
    ("fantasymapcraft-engine", Layer(70)),
    ("fantasymapcraft-tools", Layer(75)),
    ("fantasymapcraft-mcp", Layer(80)),
    ("fantasymapcraft-ui-egui", Layer(80)),
    ("fantasymapcraft-testkit", Dev),
    ("fantasymapcraft", App),
    ("fantasymapcraft-cli", App),
    ("fantasymapcraft-web", App),
    ("fantasymapcraft-feelrig", Tool),
    ("fantasymapcraft-packtool", Tool),
    ("xtask", Tool),
];

/// The highest rank that must build for `wasm32-unknown-unknown` (`cargo xtask wasm`).
pub const WASM_TOP: u8 = 60;

/// The highest rank scanned for determinism: every rank below the UI/host crates at 80.
pub const DETERMINISM_TOP: u8 = 79;

/// The only packages that may depend on the egui family.
const EGUI_USERS: &[&str] = &[
    // sorted
    "fantasymapcraft",
    "fantasymapcraft-feelrig",
    "fantasymapcraft-ui-egui",
    "fantasymapcraft-web",
];

/// The only package that may depend on what goes to the network: the command line, the automation server and the window's own crate have no way to
/// ask anybody anything.
const UPDATE_USER: &str = "fantasymapcraft";
/// What goes to the network.
const NETWORK: &[&str] = &[
    // sorted
    "craft-update",
    "ureq",
];

/// Crates in `crates/` that may talk to the operating system, so their `clippy.toml` has no I/O bans.
const IO_EXEMPT: &[&str] = &[
    // sorted
    "fantasymapcraft-platform",
    "fantasymapcraft-testkit",
];

/// The I/O bans every other crate's `clippy.toml` carries (architecture §1.1).
pub const IO_TYPES: &[&str] = &[
    // sorted
    "std::fs::DirBuilder",
    "std::fs::File",
    "std::fs::OpenOptions",
    "std::net::TcpListener",
    "std::net::TcpStream",
    "std::net::UdpSocket",
    "std::process::Command",
    "std::time::Instant",
    "std::time::SystemTime",
];
/// The I/O functions banned beside them; `Path`'s methods that query the real filesystem are the same
/// calls as the `std::fs` ones.
pub const IO_METHODS: &[&str] = &[
    // sorted
    "std::fs::canonicalize",
    "std::fs::copy",
    "std::fs::create_dir",
    "std::fs::create_dir_all",
    "std::fs::hard_link",
    "std::fs::metadata",
    "std::fs::read",
    "std::fs::read_dir",
    "std::fs::read_link",
    "std::fs::read_to_string",
    "std::fs::remove_dir",
    "std::fs::remove_dir_all",
    "std::fs::remove_file",
    "std::fs::rename",
    "std::fs::set_permissions",
    "std::fs::symlink_metadata",
    "std::fs::write",
    "std::path::Path::canonicalize",
    "std::path::Path::exists",
    "std::path::Path::is_dir",
    "std::path::Path::is_file",
    "std::path::Path::is_symlink",
    "std::path::Path::metadata",
    "std::path::Path::read_dir",
    "std::path::Path::read_link",
    "std::path::Path::symlink_metadata",
    "std::path::Path::try_exists",
    "std::process::abort",
    "std::process::exit",
];

pub fn place(name: &str) -> Option<Place> {
    MAP.iter().find(|(n, _)| *n == name).map(|(_, p)| *p)
}

fn egui_family(name: &str) -> bool {
    matches!(name, "eframe" | "winit" | "rfd" | "ecolor" | "emath") || name.starts_with("egui") || name.starts_with("epaint") || name.starts_with("accesskit")
}

/// A workspace package as the checks see it.
#[derive(Debug, Clone)]
pub struct Member {
    pub name: String,
    /// Manifest folder relative to the root, `/`-separated.
    pub dir: String,
    /// (dependency package name, kind: `None` normal, `Some("dev")`, `Some("build")`)
    pub deps: Vec<(String, Option<String>)>,
}

pub fn members(root: &Path, meta: &Value) -> Vec<Member> {
    metadata::members(meta)
        .into_iter()
        .map(|p| Member {
            name: str_of(p, "name").to_string(),
            dir: metadata::rel_dir(root, p),
            deps: array(p, "dependencies").map(|d| (str_of(d, "name").to_string(), d["kind"].as_str().map(str::to_string))).collect(),
        })
        .collect()
}

pub fn run(root: &Path, mermaid: bool) -> bool {
    let meta = match metadata::load(root, &["--no-deps"]) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("layers: {e}");
            return false;
        }
    };
    let members = members(root, &meta);
    if mermaid {
        print!("{}", diagram(&members));
        return true;
    }
    let mut problems = check_graph(&members);
    match read_toml(&root.join("clippy.toml")) {
        Ok(Some(root_cfg)) => {
            for m in members.iter().filter(|m| m.dir.starts_with("crates/")) {
                let path = root.join(&m.dir).join("clippy.toml");
                match read_toml(&path) {
                    Ok(cfg) => problems.extend(check_clippy(m, &root_cfg, cfg.as_ref())),
                    Err(e) => problems.push(e),
                }
            }
        }
        Ok(None) => problems.push("clippy.toml: missing at the workspace root".into()),
        Err(e) => problems.push(e),
    }
    if problems.is_empty() {
        println!("layers: ok ({} workspace packages)", members.len());
        return true;
    }
    for p in &problems {
        eprintln!("layers: {p}");
    }
    eprintln!("layers: {} problem(s); the map is in xtask/src/layers.rs (architecture §1.2)", problems.len());
    false
}

fn read_toml(path: &Path) -> Result<Option<toml::Table>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    toml::from_str(&text).map(Some).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn check_graph(members: &[Member]) -> Vec<String> {
    let mut out = Vec::new();
    let names: BTreeSet<&str> = members.iter().map(|m| m.name.as_str()).collect();
    for m in members {
        let Some(from) = place(&m.name) else {
            out.push(format!("{}: not in the layer map", m.name));
            continue;
        };
        if let Some(dir) = m.dir.strip_prefix("crates/") {
            if m.name != format!("fantasymapcraft-{dir}") {
                out.push(format!("{}: a crate in crates/{dir} is named fantasymapcraft-{dir}", m.name));
            }
            if matches!(from, App | Tool) {
                out.push(format!("{}: apps and tools don't live in crates/", m.name));
            }
        }
        for (dep, kind) in &m.deps {
            if egui_family(dep) && !EGUI_USERS.contains(&m.name.as_str()) {
                out.push(format!("{} -> {dep}: only {} use the egui family", m.name, EGUI_USERS.join(", ")));
            }
            if NETWORK.contains(&dep.as_str()) && m.name != UPDATE_USER {
                out.push(format!("{} -> {dep}: only {UPDATE_USER} goes to the network", m.name));
            }
            if !names.contains(dep.as_str()) {
                continue;
            }
            let to = place(dep);
            let dev = kind.as_deref() == Some("dev");
            let ok = match (from, to) {
                (_, None) => true, // reported as "not in the layer map" on its own
                (_, Some(App | Tool)) => false,
                (_, Some(Dev)) => dev,
                (Layer(a), Some(Layer(b))) => b < a,
                (Dev | App | Tool, Some(Layer(_))) => true,
            };
            if !ok {
                let why = match to {
                    Some(App | Tool) => "apps and tools are never depended on".to_string(),
                    Some(Dev) => "testkit is a dev-dependency only".to_string(),
                    _ => format!("{} may depend only on lower ranks ({} is {})", m.name, dep, describe(to)),
                };
                out.push(format!("{} ({}) -> {dep}: {why}", m.name, describe(Some(from))));
            }
        }
    }
    out
}

fn describe(p: Option<Place>) -> String {
    match p {
        Some(Layer(n)) => format!("rank {n}"),
        Some(Dev) => "dev".into(),
        Some(App) => "app".into(),
        Some(Tool) => "tool".into(),
        None => "unmapped".into(),
    }
}

/// The paths a `disallowed-types` or `disallowed-methods` list names.
fn listed(cfg: &toml::Table, key: &str) -> BTreeSet<String> {
    cfg.get(key)
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|e| e.as_str().or_else(|| e.get("path").and_then(toml::Value::as_str)))
        .map(str::to_string)
        .collect()
}

pub fn check_clippy(m: &Member, root_cfg: &toml::Table, cfg: Option<&toml::Table>) -> Vec<String> {
    let file = format!("{}/clippy.toml", m.dir);
    let Some(cfg) = cfg else {
        return vec![format!("{file}: missing (clippy reads only the nearest clippy.toml, so each crate repeats the root one)")];
    };
    let mut out = Vec::new();
    for (key, value) in root_cfg {
        if key.starts_with("disallowed-") {
            let have = listed(cfg, key);
            for path in listed(root_cfg, key) {
                if !have.contains(&path) {
                    out.push(format!("{file}: {key} lacks the root entry {path}"));
                }
            }
        } else if cfg.get(key) != Some(value) {
            out.push(format!("{file}: {key} differs from the root clippy.toml"));
        }
    }
    if !IO_EXEMPT.contains(&m.name.as_str()) {
        for (key, required) in [("disallowed-types", IO_TYPES), ("disallowed-methods", IO_METHODS)] {
            let have = listed(cfg, key);
            for path in required.iter().filter(|p| !have.contains(**p)) {
                out.push(format!("{file}: {key} lacks the I/O ban {path} (only platform talks to the OS)"));
            }
        }
    }
    out
}

/// The layer diagram: every mapped library crate in its rank, and the edges that exist.
pub fn diagram(members: &[Member]) -> String {
    let short = |n: &str| n.strip_prefix("fantasymapcraft-").unwrap_or(n).to_string();
    let id = |n: &str| short(n).replace('-', "_");
    let mut s = String::from("flowchart BT\n");
    let ranks: BTreeSet<u8> = MAP.iter().filter_map(|(_, p)| if let Layer(n) = p { Some(*n) } else { None }).collect();
    for rank in ranks {
        s.push_str(&format!("  subgraph rank_{rank}[\"Rank {rank}\"]\n"));
        for (name, _) in MAP.iter().filter(|(_, p)| *p == Layer(rank)) {
            s.push_str(&format!("    {}[\"{}\"]\n", id(name), short(name)));
        }
        s.push_str("  end\n");
    }
    let names: BTreeSet<&str> = members.iter().map(|m| m.name.as_str()).collect();
    let mut edges = BTreeSet::new();
    for m in members.iter().filter(|m| matches!(place(&m.name), Some(Layer(_)))) {
        for (dep, kind) in &m.deps {
            if kind.is_none() && names.contains(dep.as_str()) {
                edges.insert(format!("  {} --> {}\n", id(&m.name), id(dep)));
            }
        }
    }
    s.extend(edges);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(name: &str, deps: &[(&str, Option<&str>)]) -> Member {
        let dir = name.strip_prefix("fantasymapcraft-").map_or_else(|| name.to_string(), |d| format!("crates/{d}"));
        Member { name: name.into(), dir, deps: deps.iter().map(|(d, k)| (d.to_string(), k.map(str::to_string))).collect() }
    }

    fn graph(members: &[Member]) -> Vec<String> {
        check_graph(members)
    }

    #[test]
    fn only_strictly_lower_layers_are_allowed() {
        let base = member("fantasymapcraft-base", &[]);
        let geom = member("fantasymapcraft-geom", &[]);
        let ok = member("fantasymapcraft-journal", &[("fantasymapcraft-base", None)]);
        assert!(graph(&[base.clone(), ok]).is_empty());
        let same = member("fantasymapcraft-journal", &[("fantasymapcraft-geom", None)]);
        assert_eq!(graph(&[geom.clone(), same]).len(), 1, "same-layer edge");
        let up = member("fantasymapcraft-base", &[("fantasymapcraft-geom", Some("dev"))]);
        assert_eq!(graph(&[geom, up]).len(), 1, "an upward dev-dependency is still upward");
    }

    fn refused_rank_edge(from: &str, to: &str, kind: Option<&str>) {
        let problems = graph(&[member(from, &[(to, kind)]), member(to, &[])]);
        assert!(!problems.is_empty());
        let message = problems.join("\n");
        for name in [from, to] {
            assert!(message.contains(name));
            assert!(message.contains(&describe(place(name))));
        }
    }

    #[test]
    fn same_rank_edge_is_refused() {
        refused_rank_edge("fantasymapcraft-lines", "fantasymapcraft-brush", None);
    }

    #[test]
    fn upward_rank_edge_is_refused_even_for_dev_dependencies() {
        refused_rank_edge("fantasymapcraft-engine", "fantasymapcraft-tools", None);
        refused_rank_edge("fantasymapcraft-engine", "fantasymapcraft-tools", Some("dev"));
    }

    #[test]
    fn intermediate_rank_can_depend_on_lower_rank() {
        let engine = member("fantasymapcraft-engine", &[]);
        let tools = member("fantasymapcraft-tools", &[("fantasymapcraft-engine", None)]);
        let ui = member("fantasymapcraft-ui-egui", &[("fantasymapcraft-tools", None)]);
        assert!(graph(&[engine, tools, ui]).is_empty());
    }

    #[test]
    fn diagram_groups_only_occupied_ranks_in_ascending_order() {
        let diagram = diagram(&[]);
        let ranks: Vec<u8> = diagram.lines().filter_map(|line| line.trim().strip_prefix("subgraph rank_")?.split('[').next()?.parse().ok()).collect();
        let expected: BTreeSet<u8> = MAP
            .iter()
            .filter_map(|(_, p)| match p {
                Layer(rank) => Some(*rank),
                _ => None,
            })
            .collect();
        assert!(!ranks.is_empty());
        assert!(ranks.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(ranks.into_iter().collect::<BTreeSet<_>>(), expected);
    }

    #[test]
    fn testkit_is_dev_only_and_tools_are_never_depended_on() {
        let testkit = member("fantasymapcraft-testkit", &[]);
        let xtask = Member { name: "xtask".into(), dir: "xtask".into(), deps: vec![] };
        let dev = member("fantasymapcraft-geom", &[("fantasymapcraft-testkit", Some("dev"))]);
        assert!(graph(&[testkit.clone(), dev]).is_empty());
        let normal = member("fantasymapcraft-geom", &[("fantasymapcraft-testkit", None)]);
        assert!(!graph(&[testkit, normal]).is_empty());
        let tool = member("fantasymapcraft-geom", &[("xtask", Some("dev"))]);
        assert!(!graph(&[xtask, tool]).is_empty());
    }

    #[test]
    fn egui_stays_in_the_shell() {
        let low = member("fantasymapcraft-gpu", &[("egui-wgpu", None)]);
        assert!(!graph(&[low]).is_empty());
        let ui = member("fantasymapcraft-ui-egui", &[("egui", None), ("winit", None)]);
        assert!(graph(&[ui]).is_empty());
    }

    #[test]
    fn only_the_desktop_app_goes_to_the_network() {
        for dep in NETWORK {
            let of = |name| graph(&[member(name, &[(*dep, None)])]);
            assert!(of("fantasymapcraft").is_empty());
            for other in ["fantasymapcraft-cli", "fantasymapcraft-mcp", "fantasymapcraft-ui-egui"] {
                assert!(!of(other).is_empty(), "{other}");
            }
        }
    }

    #[test]
    fn unmapped_and_misnamed_crates_are_reported() {
        assert!(!graph(&[member("fantasymapcraft-unknown", &[])]).is_empty());
        let misnamed = Member { name: "fantasymapcraft-base".into(), dir: "crates/core".into(), deps: vec![] };
        assert!(!graph(&[misnamed]).is_empty());
    }

    fn table(s: &str) -> toml::Table {
        toml::from_str(s).unwrap()
    }

    #[test]
    fn crate_clippy_files_repeat_the_root_and_carry_io_bans() {
        let root = table("allow-unwrap-in-tests = true\ndisallowed-types = [{ path = \"std::sync::Mutex\" }]");
        let io_types: Vec<String> = IO_TYPES.iter().map(|p| format!("{{ path = \"{p}\" }}")).collect();
        let io_methods: Vec<String> = IO_METHODS.iter().map(|p| format!("{{ path = \"{p}\" }}")).collect();
        let full = table(&format!(
            "allow-unwrap-in-tests = true\ndisallowed-types = [{{ path = \"std::sync::Mutex\" }}, {}]\ndisallowed-methods = [{}]",
            io_types.join(", "),
            io_methods.join(", ")
        ));
        let geom = member("fantasymapcraft-geom", &[]);
        assert!(check_clippy(&geom, &root, Some(&full)).is_empty());
        assert!(!check_clippy(&geom, &root, None).is_empty(), "missing file");
        assert!(!check_clippy(&geom, &root, Some(&root)).is_empty(), "no I/O bans below platform");
        let platform = member("fantasymapcraft-platform", &[]);
        assert!(check_clippy(&platform, &root, Some(&root)).is_empty(), "platform implements I/O");
        let lost = table("allow-unwrap-in-tests = false\ndisallowed-types = []");
        assert_eq!(check_clippy(&platform, &root, Some(&lost)).len(), 2, "changed setting and missing root entry");
    }

    #[test]
    fn diagram_shows_existing_normal_edges_only() {
        let base = member("fantasymapcraft-base", &[]);
        let geom = member("fantasymapcraft-geom", &[("fantasymapcraft-base", None), ("fantasymapcraft-base", Some("dev"))]);
        let d = diagram(&[base, geom]);
        assert_eq!(d.matches("geom --> base").count(), 1);
        assert!(d.contains("brush_model[\"brush-model\"]"), "planned crates appear in their layer");
    }
}
