//! Guard app builds independently of features unified by test dev-dependencies.

use std::path::Path;

use crate::metadata;

pub fn run(root: &Path) -> Result<(), String> {
    let manifest = read(&root.join("Cargo.toml"))?;
    check_workspace(&manifest)?;
    let meta = metadata::load(root, &["--no-deps", "--offline", "--locked"])?;
    for member in metadata::members(&meta) {
        let path = Path::new(metadata::str_of(member, "manifest_path"));
        check_member(&read(path)?).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    println!("json-floats: ok (workspace float_roundtrip; every member inherits serde_json)");
    Ok(())
}

fn read(path: &Path) -> Result<toml::Table, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn check_workspace(manifest: &toml::Table) -> Result<(), String> {
    let enabled = manifest
        .get("workspace")
        .and_then(|v| v.get("dependencies"))
        .and_then(|v| v.get("serde_json"))
        .and_then(|v| v.get("features"))
        .and_then(toml::Value::as_array)
        .is_some_and(|features| features.iter().any(|v| v.as_str() == Some("float_roundtrip")));
    if enabled { Ok(()) } else { Err("workspace.dependencies.serde_json must enable float_roundtrip for app builds".into()) }
}

fn check_member(manifest: &toml::Table) -> Result<(), String> {
    for (key, value) in manifest {
        if matches!(key.as_str(), "dependencies" | "dev-dependencies" | "build-dependencies") {
            if let Some(deps) = value.as_table() {
                for (name, dep) in deps {
                    if (name == "serde_json" || dep.get("package").and_then(toml::Value::as_str) == Some("serde_json"))
                        && dep.get("workspace").and_then(toml::Value::as_bool) != Some(true)
                    {
                        return Err(format!("{key}.{name} must inherit serde_json with workspace = true"));
                    }
                }
            }
        } else if let Some(table) = value.as_table() {
            // Includes target-specific dependency tables.
            check_member(table)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_workspace_feature_is_refused_even_when_a_member_enables_it() {
        // Manifests authored here as regression fixtures; no external source.
        let root = toml::from_str("[workspace.dependencies]\nserde_json = \"1\"\n").unwrap();
        let member = toml::from_str("[dev-dependencies]\nserde_json = { workspace = true, features = [\"float_roundtrip\"] }\n").unwrap();
        assert!(check_member(&member).is_ok());
        assert!(check_workspace(&root).unwrap_err().contains("float_roundtrip"));
        let fixed = toml::from_str("[workspace.dependencies]\nserde_json = { version = \"1\", features = [\"float_roundtrip\"] }\n").unwrap();
        assert!(check_workspace(&fixed).is_ok());
    }

    #[test]
    fn independent_dependencies_are_refused_including_aliases_and_targets() {
        for section in ["dependencies", "dev-dependencies", "build-dependencies", "target.'cfg(unix)'.dependencies"] {
            for declaration in ["serde_json = \"1\"", "json = { package = \"serde_json\", version = \"1\" }"] {
                let manifest = toml::from_str(&format!("[{section}]\n{declaration}\n")).unwrap();
                assert!(check_member(&manifest).is_err(), "{section}: {declaration}");
            }
            let inherited = toml::from_str(&format!("[{section}]\nserde_json.workspace = true\n")).unwrap();
            assert!(check_member(&inherited).is_ok());
        }
    }
}
