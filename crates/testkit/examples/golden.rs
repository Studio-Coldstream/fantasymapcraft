//! Writes this format version's golden maps and recovery folders (`testkit::golden`), once: nothing that is there is changed. `cargo xtask
//! freeze` runs it.
//!
//! `cargo run --release -p fantasymapcraft-testkit --example golden [-- --out FOLDER]`
//!
//! Without `--out` they go where they are kept, and it refuses while the version is a draft; with it to that folder, to be looked at.

use std::path::PathBuf;

use fantasymapcraft_format::bundle;
use fantasymapcraft_testkit::golden::{folder, write};

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] if bundle::DRAFT => {
            return Err(format!(
                "version {} of the map format is a draft: its golden maps are written once it is final (--out FOLDER to look at them)",
                bundle::VERSION
            ));
        }
        [] => folder(),
        ["--out", out] => PathBuf::from(out),
        _ => return Err("golden [--out FOLDER]".to_owned()),
    };
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    write(&out)?.iter().for_each(|line| println!("{line}"));
    Ok(())
}
