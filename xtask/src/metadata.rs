//! `cargo metadata` and `deny.toml`, read once per command.

use std::path::Path;

use craft_xtask::runner;
use serde_json::Value;

/// `cargo metadata --format-version 1 <args>` as JSON.
pub fn load(root: &Path, args: &[&str]) -> Result<Value, String> {
    let mut cmd = runner::cargo(root);
    cmd.args(["metadata", "--format-version", "1"]).args(args);
    let out = cmd.output().map_err(|e| format!("can't run cargo metadata: {e}"))?;
    if !out.status.success() {
        return Err(format!("cargo metadata failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("can't read cargo metadata: {e}"))
}

/// The resolved graph for every target `deny.toml` lists, with all features, as cargo-deny sees it.
pub fn load_resolved(root: &Path, deny: &DenyConfig) -> Result<Value, String> {
    let mut args = vec!["--all-features"];
    for t in &deny.targets {
        args.extend(["--filter-platform", t.as_str()]);
    }
    load(root, &args)
}

pub fn str_of<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}

pub fn array<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v[key].as_array().into_iter().flatten()
}

/// The workspace's own packages.
pub fn members(meta: &Value) -> Vec<&Value> {
    let ids: Vec<&str> = array(meta, "workspace_members").filter_map(Value::as_str).collect();
    array(meta, "packages").filter(|p| ids.contains(&str_of(p, "id"))).collect()
}

/// A package's manifest folder relative to `root`, with `/` separators ("crates/base").
pub fn rel_dir(root: &Path, package: &Value) -> String {
    let manifest = Path::new(str_of(package, "manifest_path"));
    let dir = manifest.parent().unwrap_or(manifest);
    let rel = dir.strip_prefix(root).unwrap_or(dir);
    rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

/// The parts of `deny.toml` the xtask commands share with cargo-deny, so the policy has one home.
#[derive(Debug, Default)]
pub struct DenyConfig {
    pub targets: Vec<String>,
    pub allow: Vec<String>,
    /// (crate, licence identifiers allowed for that crate only)
    pub exceptions: Vec<(String, Vec<String>)>,
}

pub fn deny_config(root: &Path) -> Result<DenyConfig, String> {
    let text = std::fs::read_to_string(root.join("deny.toml")).map_err(|e| format!("can't read deny.toml: {e}"))?;
    parse_deny(&text)
}

fn parse_deny(text: &str) -> Result<DenyConfig, String> {
    let t: toml::Table = toml::from_str(text).map_err(|e| format!("deny.toml: {e}"))?;
    let strings = |v: Option<&toml::Value>| -> Vec<String> {
        v.and_then(toml::Value::as_array).into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect()
    };
    let graph = t.get("graph");
    let licenses = t.get("licenses");
    let targets = strings(graph.and_then(|g| g.get("targets")));
    let allow = strings(licenses.and_then(|l| l.get("allow")));
    let mut exceptions = Vec::new();
    for e in licenses.and_then(|l| l.get("exceptions")).and_then(toml::Value::as_array).into_iter().flatten() {
        let Some(name) = e.get("crate").or_else(|| e.get("name")).and_then(toml::Value::as_str) else {
            return Err("deny.toml: a [licenses] exception without `crate`".into());
        };
        exceptions.push((name.to_string(), strings(e.get("allow"))));
    }
    if targets.is_empty() || allow.is_empty() {
        return Err("deny.toml: [graph] targets and [licenses] allow must both be set".into());
    }
    Ok(DenyConfig { targets, allow, exceptions })
}
