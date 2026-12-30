//! Adapted from storytold/craft-fonts 26a7923 docs/integration.md (MIT OR Apache-2.0).
//! Changed: four-face allowlist, required=1, atomic fallback and filesystem work in platform; the
//! faces kept in this crate (D257, D264) join them whenever they are embedded.
//! Optional host font input. Rule 13 and the OS boundary place filesystem work in platform.
use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
};
#[path = "../../i18n/catalog.rs"]
mod catalog;
#[path = "src/label_font_check.rs"]
mod label_font_check;
#[path = "src/label_font_hashes.rs"]
mod label_font_hashes;
#[path = "../../xtask/src/sha256.rs"]
mod sha256;
use label_font_hashes::{KEPT_FACES, LABEL_FONT_HASHES};
fn main() {
    notices();
    if let Err(e) = translations() {
        println!("cargo::error={e}");
    }
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=CRAFT_FONTS_DIR");
    println!("cargo::rerun-if-env-changed=CRAFT_FONTS_REQUIRED");
    let required = std::env::var("CRAFT_FONTS_REQUIRED").is_ok_and(|v| v == "1");
    let entries = match std::env::var_os("CRAFT_FONTS_DIR") {
        Some(dir) => match fonts(&PathBuf::from(dir)).and_then(|s| Ok(s + &kept()?)) {
            Ok(s) => s,
            Err(e) => {
                if required {
                    println!("cargo::error={e}");
                } else {
                    println!("cargo::warning=building without label fonts: {e}");
                }
                String::new()
            }
        },
        None => {
            if required {
                println!("cargo::error=CRAFT_FONTS_REQUIRED=1 but CRAFT_FONTS_DIR is missing");
            }
            String::new()
        }
    };
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap_or_default()).join("label_fonts.rs");
    if let Err(e) = std::fs::write(&out, format!("pub static LABEL_FONTS: &[LabelFont] = &[\n{entries}];\n")) {
        println!("cargo::error=writing {}: {e}", out.display());
    }
}
/// The notices of everything in the program, some megabytes, packed to go into it (`about::notices`).
fn notices() {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../NOTICE");
    println!("cargo::rerun-if-changed={}", from.display());
    let to = PathBuf::from(std::env::var_os("OUT_DIR").unwrap_or_default()).join("notices.deflate");
    let packed = std::fs::read(&from).map(|bytes| miniz_oxide::deflate::compress_to_vec(&bytes, 9));
    if let Err(e) = packed.and_then(|packed| std::fs::write(&to, packed)) {
        println!("cargo::error=packing {}: {e}", from.display());
    }
}
/// The translations there are, checked, as the tables craft-i18n reads.
fn translations() -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../i18n");
    println!("cargo::rerun-if-changed={}", root.display());
    let mut entries = String::new();
    for &(code, _, forms) in catalog::LOCALES {
        let path = root.join(format!("{code}.json"));
        let file = path.display().to_string();
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{file}:1: {e}")),
        };
        let value = catalog::parse(&file, &text)?;
        let table = catalog::compile(&value, forms).map_err(|e| catalog::located(&file, &text, &e))?;
        if catalog::is_translated(&table) {
            let _ = writeln!(entries, "({code:?}, \"\", {table:?}),");
        }
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap_or_default()).join("translations.rs");
    std::fs::write(&out, format!("pub static TRANSLATIONS: &[(&str, &str, &str)] = &[\n{entries}];\n")).map_err(|e| format!("writing {}: {e}", out.display()))
}
fn fonts(dir: &Path) -> Result<String, String> {
    if !dir.is_absolute() {
        return Err("CRAFT_FONTS_DIR must be absolute".to_owned());
    }
    let mut out = String::new();
    let [latin, other] = ["fonts/latin-manifest.txt", "fonts/manifest.txt"];
    let mut faces = [Vec::new(), Vec::new()];
    for (manifest, found) in [latin, other].into_iter().zip(&mut faces) {
        let path = dir.join(manifest);
        println!("cargo::rerun-if-changed={}", path.display());
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let fields: Vec<_> = line.split('|').map(str::trim).collect();
            let [family, style, file, _, licence, _, manifest_hash, _] = fields.as_slice() else {
                return Err(format!("malformed manifest line: {line}"));
            };
            let Some((label_family, label_style, expected)) = LABEL_FONT_HASHES.iter().find(|(f, s, _)| (f, s) == (family, style)) else {
                continue;
            };
            if *licence != "OFL-1.1" || found.contains(&(*family, *style)) {
                return Err(format!("invalid allowlisted face: {family} {style}"));
            }
            let font = dir.join(file).canonicalize().map_err(|e| format!("{file}: {e}"))?;
            println!("cargo::rerun-if-changed={}", font.display());
            let bytes = std::fs::read(&font).map_err(|e| format!("{}: {e}", font.display()))?;
            if manifest_hash != expected || sha256::hex(&bytes) != *expected {
                return Err(format!("SHA-256 mismatch for {family} {style}: bytes and manifest must match {expected}"));
            }
            found.push((*label_family, *label_style));
            writeln!(out, "LabelFont {{ family: {family:?}, style: {style:?}, bytes: include_bytes!({:?}) }},", font.to_string_lossy())
                .map_err(|e| e.to_string())?;
        }
    }
    label_font_check::check_label_font_faces(latin, &faces[0], other, &faces[1], LABEL_FONT_HASHES)?;
    Ok(out)
}

/// The entries of the faces kept here ([`KEPT_FACES`]), each one's bytes checked against its
/// SHA-256: the looks that name them name the craft-fonts faces after them, so they are embedded
/// with those, all or none.
fn kept() -> Result<String, String> {
    let mut out = String::new();
    for (family, style, expected, file) in KEPT_FACES {
        let font = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default()).join(file);
        println!("cargo::rerun-if-changed={}", font.display());
        let bytes = std::fs::read(&font).map_err(|e| format!("{}: {e}", font.display()))?;
        if sha256::hex(&bytes) != *expected {
            return Err(format!("SHA-256 mismatch for {family} {style}: {} must be {expected}", font.display()));
        }
        writeln!(out, "LabelFont {{ family: {family:?}, style: {style:?}, bytes: include_bytes!({:?}) }},", font.to_string_lossy())
            .map_err(|e| e.to_string())?;
    }
    Ok(out)
}
