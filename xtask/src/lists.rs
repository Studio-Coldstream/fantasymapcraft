//! `lists`: hand-written lists marked `// sorted` stay sorted, one item per line.
//!
//! Parallel PRs that add to one list then add on different lines, and git merges them (scaling review
//! §3.4). A list opts in with a `// sorted` line right after its opening `[`, which also keeps rustfmt
//! from packing its items onto one line; the check covers every tracked `.rs` file. Each item starts
//! on a line of its own at the list's indentation (an item rustfmt breaks over several lines keeps its
//! continuation lines deeper, or closes at that indentation), holds exactly one top-level comma, the
//! one that ends it, and the items are in strictly increasing byte order of their text.

use std::path::Path;
use std::process::Command;

/// The line that marks a list as sorted.
const MARKER: &str = "// sorted";

pub fn run(root: &Path) -> bool {
    match check(root) {
        Ok((files, lists)) => {
            println!("lists: ok ({lists} sorted lists in {files} files)");
            true
        }
        Err(problems) => {
            for p in &problems {
                eprintln!("lists: {p}");
            }
            eprintln!("lists: {} problem(s); sort the list, one item per line", problems.len());
            false
        }
    }
}

fn check(root: &Path) -> Result<(usize, usize), Vec<String>> {
    let out =
        Command::new("git").current_dir(root).args(["ls-files", "-z", "--", "*.rs"]).output().map_err(|e| vec![format!("can't run git ls-files: {e}")])?;
    if !out.status.success() {
        return Err(vec![format!("git ls-files: {}", out.status)]);
    }
    let mut problems = Vec::new();
    let (mut files, mut lists) = (0, 0);
    for rel in String::from_utf8_lossy(&out.stdout).split('\0').filter(|p| !p.is_empty()) {
        let text = match std::fs::read_to_string(root.join(rel)) {
            Ok(t) => t,
            // Deleted in the working tree and not yet staged: it has no lists to check.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                problems.push(format!("{rel}: can't read it, so its lists are not checked: {e}"));
                continue;
            }
        };
        let (n, found) = check_text(&text);
        if n > 0 {
            files += 1;
            lists += n;
        }
        problems.extend(found.into_iter().map(|p| format!("{rel}:{p}")));
    }
    if problems.is_empty() { Ok((files, lists)) } else { Err(problems) }
}

/// The marked lists in `text` and what is wrong with them, as `<line>: <problem>`.
pub fn check_text(text: &str) -> (usize, Vec<String>) {
    let lines: Vec<&str> = text.lines().collect();
    let mut problems = Vec::new();
    let mut lists = 0;
    for (i, line) in lines.iter().enumerate() {
        if line.trim() != MARKER {
            continue;
        }
        lists += 1;
        let at = i + 1;
        if !lines.get(i.wrapping_sub(1)).is_some_and(|l| l.trim_end().ends_with('[')) {
            problems.push(format!("{at}: `{MARKER}` must be the first line inside a list's `[`"));
            continue;
        }
        let indent = indentation(line);
        let mut items: Vec<(usize, String)> = Vec::new();
        let mut closed = false;
        for (j, l) in lines.iter().enumerate().skip(i + 1) {
            let trimmed = l.trim();
            if indentation(l) < indent && !trimmed.is_empty() {
                closed = trimmed.starts_with(']');
                break;
            }
            let continues = indentation(l) > indent || trimmed.starts_with(['}', ')', ']']);
            match items.last_mut() {
                Some((_, item)) if continues => {
                    item.push(' ');
                    item.push_str(trimmed);
                }
                _ if trimmed.is_empty() || trimmed.starts_with("//") => {}
                _ => items.push((j + 1, trimmed.to_string())),
            }
        }
        if !closed {
            problems.push(format!("{at}: the list's closing `]` was not found at a lower indentation"));
            continue;
        }
        for (n, item) in &items {
            let commas = top_level_commas(item);
            if commas != 1 || !item.ends_with(',') {
                problems.push(format!("{n}: one item per line, each ending with a comma ({commas} top-level commas in `{item}`)"));
            }
        }
        for pair in items.windows(2) {
            if pair[0].1 >= pair[1].1 {
                problems.push(format!("{}: `{}` must come before `{}`", pair[1].0, pair[1].1, pair[0].1));
            }
        }
    }
    (lists, problems)
}

fn indentation(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Commas outside strings, characters and brackets.
fn top_level_commas(item: &str) -> usize {
    let mut depth = 0i32;
    let mut commas = 0;
    let mut chars = item.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                while let Some(s) = chars.next() {
                    match s {
                        '\\' => {
                            chars.next();
                        }
                        '"' => break,
                        _ => {}
                    }
                }
            }
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => commas += 1,
            _ => {}
        }
    }
    commas
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problems(text: &str) -> Vec<String> {
        check_text(text).1
    }

    #[test]
    fn a_sorted_list_with_multi_line_items_passes() {
        let text = "const A: &[S] = &[\n    // sorted\n    S { a: \"x, y\", b: 1 },\n    S {\n        a: \"y\",\n        b: (1, 2),\n    },\n];\n";
        assert_eq!(check_text(text), (1, Vec::new()));
        assert_eq!(check_text("const B: &[&str] = &[\"b\", \"a\"];\n").0, 0, "an unmarked list is not checked");
    }

    #[test]
    fn unsorted_duplicated_and_packed_items_are_named() {
        let unsorted = problems("const A: &[&str] = &[\n    // sorted\n    \"b\",\n    \"a\",\n];\n");
        assert!(unsorted.len() == 1 && unsorted[0].starts_with("4:"), "{unsorted:?}");
        assert_eq!(problems("const A: &[&str] = &[\n    // sorted\n    \"a\",\n    \"a\",\n];\n").len(), 1, "a duplicate");
        let packed = problems("const A: &[&str] = &[\n    // sorted\n    \"a\", \"b\",\n];\n");
        assert!(packed.len() == 1 && packed[0].contains("one item per line"), "{packed:?}");
        assert_eq!(problems("const A: &[&str] = &[\n    // sorted\n    \"a\"\n];\n").len(), 1, "an item without its comma");
    }

    #[test]
    fn a_marker_outside_a_list_or_a_list_left_open_is_a_problem() {
        assert_eq!(problems("// sorted\nconst A: u8 = 1;\n").len(), 1);
        assert_eq!(problems("fn f() {\n    // sorted\n    let a = 1;\n").len(), 1);
        assert_eq!(problems("const A: &[&str] = &[\n    // sorted\n    \"a\",\n").len(), 1, "no closing bracket");
    }
}
