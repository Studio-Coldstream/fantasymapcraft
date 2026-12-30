//! The arithmetic rule (R4 plan §3.2, CONCEPT B.6): generators and the hand kit use only
//! `+ − × ÷ √` and `base::canon`, never the platform's transcendental functions, whose last bit
//! differs between targets. This scans their sources, token by token, for any use of one.
//!
//! **What it sees.** Comments, string and character literals are dropped and whitespace is
//! ignored, so a call split across lines or with a comment before its `(` is still one call. A
//! banned name is reported after `.` or `::` (a method call, a path such as `f64::exp` taken as a
//! function or renamed by `use … as`) or before `(` (a free function brought in by `use`).
//! **What it does not see** (the guarantee is this narrow): a banned function reached through a
//! macro that builds its name, a trait method or a dependency's function under another name, a
//! rename of a rename, float-to-integer casts and other conversions that saturate or round, and
//! iteration over unordered collections (`HashMap`, `HashSet`); review covers those.

use std::path::{Path, PathBuf};

/// `f32`/`f64` methods whose results are not the same bit for bit on every target, and fused
/// multiply-add, which rounds differently from `a * b + c`.
const BANNED: &[&str] = &[
    "acos", "acosh", "asin", "asinh", "atan", "atan2", "atanh", "cbrt", "cos", "cosh", "exp", "exp2", "exp_m1", "hypot", "ln", "ln_1p", "log", "log10", "log2",
    "mul_add", "powf", "powi", "sin", "sin_cos", "sinh", "tan", "tanh",
];

/// `source`'s identifiers and punctuation, each with its line, without whitespace, comments and
/// literals (`::` is one token).
fn tokens(source: &str) -> Vec<(usize, String)> {
    let c: Vec<char> = source.chars().collect();
    let (mut out, mut i, mut line) = (Vec::new(), 0, 1);
    let at = |i: usize| c.get(i).copied().unwrap_or('\0');
    let ident = |ch: char| ch == '_' || ch.is_alphanumeric();
    while i < c.len() {
        let ch = c[i];
        if ch == '\n' {
            line += 1;
            i += 1;
        } else if ch.is_whitespace() {
            i += 1;
        } else if ch == '/' && at(i + 1) == '/' {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
        } else if ch == '/' && at(i + 1) == '*' {
            let mut depth = 0;
            loop {
                if i >= c.len() {
                    break;
                } else if c[i] == '/' && at(i + 1) == '*' {
                    depth += 1;
                    i += 2;
                } else if c[i] == '*' && at(i + 1) == '/' {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    line += usize::from(c[i] == '\n');
                    i += 1;
                }
            }
        } else if (ch == 'r' && (at(i + 1) == '"' || (at(i + 1) == '#' && matches!(at(i + 2), '"' | '#'))))
            || (ch == 'b' && (at(i + 1) == '"' || (at(i + 1) == 'r' && matches!(at(i + 2), '"' | '#'))))
        {
            // A raw or byte string: skip the prefix, count the hashes, find the closing quote and
            // as many hashes.
            i += if ch == 'b' && at(i + 1) == 'r' { 2 } else { 1 };
            let raw = c.get(i.saturating_sub(1)) == Some(&'r');
            let mut hashes = 0;
            while at(i) == '#' {
                hashes += 1;
                i += 1;
            }
            i += 1;
            while i < c.len() {
                if c[i] == '\\' && !raw {
                    i += 2;
                    continue;
                }
                line += usize::from(c[i] == '\n');
                if c[i] == '"' && (0..hashes).all(|k| at(i + 1 + k) == '#') {
                    i += 1 + hashes;
                    break;
                }
                i += 1;
            }
        } else if ch == '"' {
            i += 1;
            while i < c.len() && c[i] != '"' {
                line += usize::from(c[i] == '\n');
                i += if c[i] == '\\' { 2 } else { 1 };
            }
            i += 1;
        } else if ch == '\'' {
            // A character literal (`'x'`, `'\n'`) or a lifetime (`'a`).
            if at(i + 1) == '\\' {
                i += 2;
                while i < c.len() && c[i] != '\'' {
                    i += 1;
                }
                i += 1;
            } else if at(i + 2) == '\'' {
                i += 3;
            } else {
                i += 1;
            }
        } else if ident(ch) {
            let start = i;
            while i < c.len() && ident(c[i]) {
                i += 1;
            }
            let mut word: String = c[start..i].iter().collect();
            // A raw identifier, `r#sin`, is `sin`.
            if word == "r" && at(i) == '#' && ident(at(i + 1)) {
                i += 1;
                let s = i;
                while i < c.len() && ident(c[i]) {
                    i += 1;
                }
                word = c[s..i].iter().collect();
            }
            out.push((line, word));
        } else if ch == ':' && at(i + 1) == ':' {
            out.push((line, "::".into()));
            i += 2;
        } else {
            out.push((line, ch.to_string()));
            i += 1;
        }
    }
    out
}

/// Every use of a banned function in `source`, as `line: name` (see the [module](self) docs).
fn calls(source: &str) -> Vec<String> {
    let t = tokens(source);
    let mut found = Vec::new();
    for (k, (line, word)) in t.iter().enumerate() {
        if !BANNED.contains(&word.as_str()) {
            continue;
        }
        let after_path = k.checked_sub(1).and_then(|j| t.get(j)).is_some_and(|(_, p)| p == "." || p == "::");
        let called = t.get(k + 1).is_some_and(|(_, n)| n == "(");
        if after_path || called {
            found.push(format!("{line}: {word}"));
        }
    }
    found
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|x| x == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn the_scan_finds_a_platform_transcendental_call() {
    // Plain calls, and a path call; not the one in a comment.
    assert_eq!(calls("let a = x.sin() + y.powf(2.0);\nlet b = f64::atan2(y, x); // x.cos()\n").len(), 3);
    // A comment before the parenthesis, a call split across lines, a path taken as a function,
    // a renaming import and a free function.
    for hidden in [
        "x.sin /* c */ ()",
        "x\n    .powf(2.0)",
        "let e = f64::exp;",
        "use libm::powf as p;",
        "use libm::*; let y = powf(x, 2.0);",
        "x . r#cos ()",
        "loop { break; } let b = bridge; x.tan()",
    ] {
        assert_eq!(calls(hidden).len(), 1, "missed in {hidden:?}");
    }
    let clean = "let s = \"x.sin()\"; /* x.cos() /* nested */ y.exp() */ let c = canon_sin_cos(t); let d = x.sqrt(); \
                 let e = cosine(x); let f = 'a'; let g = '\\''; fn h<'a>(x: &'a f64) {} let r = r#\"y.exp()\"#; let sin = 1.0; let k = sin + 1.0;";
    assert_eq!(calls(clean), Vec::<String>::new());
}

#[test]
fn generators_the_hand_kit_and_palettes_call_no_platform_transcendental() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    for dir in ["gen", "hand"] {
        rust_files(&src.join(dir), &mut files);
    }
    // A theme's sRGB bytes feed derived pack files (rule 6): the colour arithmetic, in `pack-build`, is held too.
    files.extend(["palette.rs", "transform.rs", "../../../crates/pack-build/src/palette.rs"].map(|f| src.join(f)));
    files.sort();
    assert!(files.iter().any(|f| f.ends_with("hand/pen.rs")) && files.iter().any(|f| f.ends_with("gen/reference.rs")), "the scan found no sources");
    let mut hits = Vec::new();
    for file in &files {
        for hit in calls(&std::fs::read_to_string(file).unwrap()) {
            hits.push(format!("{}:{hit}", file.display()));
        }
    }
    assert!(hits.is_empty(), "platform transcendental calls in generator, hand or palette sources (use base::canon):\n{}", hits.join("\n"));
}
