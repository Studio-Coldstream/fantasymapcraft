//! What a pack file made to be slow costs to read (docs/pack-format.md §8): each at one of its limits.
//!
//! `cargo run --release -p fantasymapcraft-testkit --example pack_cost -- write FOLDER` makes them, and `… -- read FILE` reads one, in a program that
//! did nothing else, so that the most memory it took is told too (on Linux).

use std::fmt::Write as _;
use std::time::Instant;

use fantasymapcraft_format::fmpack;
use fantasymapcraft_pack::PackLimits;

type Files = Vec<(String, String)>;

fn manifest(mode: &str) -> (String, String) {
    let text = format!(
        "format = 3\nid = \"slow.pack\"\nversion = 2\nname = \"Slow\"\nauthors = [\"Nobody\"]\nlicence = \"CC0-1.0\"\nmade = \"code\"\nmodes = [\"{mode}\"]\n\
         symbol_palettes = {{ {mode} = \"symbols\" }}\n"
    );
    ("pack.toml".into(), text)
}

fn palette() -> (String, String) {
    let text = "id = \"symbols\"\nname = \"S\"\nmode = \"world\"\nroles = { ink = \"#000000\" }\nprint = { ink = { grey = 0 } }\n";
    ("palettes/symbols.toml".into(), text.into())
}

/// A symbol whose parts are `fills`.
fn symbol(n: usize, fills: &[String]) -> (String, String) {
    let mut text = format!(
        "id = \"terrain.slow.{n}\"\nmode = \"world\"\nslot = \"terrain.slow\"\nweight = 1\nview = \"oblique\"\nsize = [4194304, 4194304]\nanchor = [0, 0]\n\
         default_size = 1024\nfootprint = {{ outer = [[0, 0], [0, 4], [4, 4]] }}\n"
    );
    for fill in fills {
        let _ = writeln!(text, "[[parts]]\nrole = \"ink\"\nkind = \"ink\"\nfill = [{fill}]");
    }
    (format!("symbols/terrain.slow.{n}.toml"), text)
}

/// A comb of `points` points, in the one form a file may have.
fn comb(points: i64) -> String {
    let mut ring = String::from("[0, 0]");
    // Along the points of the teeth, every other one lower, and back along the straight edge.
    for k in 1..points - 1 {
        let _ = write!(ring, ", [{k}, {}]", if k % 2 == 0 { 9 } else { 5 });
    }
    let _ = write!(ring, ", [{}, 0]", points - 1);
    format!("{{ outer = [{ring}] }}")
}

fn pack(name: &str) -> Option<Files> {
    let mut files = vec![manifest("world"), palette()];
    match name {
        // Two million points, in as many symbols as it takes.
        "points" => files.extend((0..32).map(|n| symbol(n, &[comb(62_000)]))),
        // As many bytes as may be unpacked, most of them nothing.
        "bytes" => files.extend((0..31).map(|n| {
            let (path, text) = symbol(n, &[comb(8)]);
            let pad = "#\n".repeat(((2 << 20) - text.len()) / 2);
            (path, text + &pad)
        })),
        // Bytes that pack to little less than half of them: about the largest file there may be.
        "file" => files.extend((0..27).map(|n| {
            let (path, mut text) = symbol(n, &[comb(8)]);
            let mut word = 0x9e37_79b9_7f4a_7c15u64.wrapping_add(n as u64);
            while text.len() + 18 <= 2 << 20 {
                word = word.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
                let _ = writeln!(text, "#{:016x}", word ^ (word >> 29));
            }
            (path, text)
        })),
        // Two million points again, as triangles: each a list of its own in memory.
        "parts" => files.extend((0..1000).map(|n| symbol(n, &vec!["{ outer = [[0, 0], [2, 4], [4, 0]] }".to_owned(); 660]))),
        // Every file a theme of names that lead to names.
        "themes" => {
            let font = format!("fonts = [{{ sha256 = \"{}\", family = \"F\", version = \"1\" }}]", "0".repeat(64));
            let mut aliases = String::from("[aliases]\n");
            (0..256).for_each(|k| {
                let _ = writeln!(aliases, "a{k:03} = \"{}\"", if k == 255 { "name".to_owned() } else { format!("a{:03}", k + 1) });
            });
            let style = format!("[texts.name]\n{font}\nsize = 1\ncase = \"upper\"\nspacing = 0\nfill = \"ink\"\nhalo_width = 0\n");
            let theme = |n: usize| (format!("themes/t{n}.toml"), format!("id = \"t{n}\"\nname = \"T\"\nmodes = [\"world\"]\n{style}{aliases}"));
            files.extend((0..1000).map(theme));
        }
        _ => return None,
    }
    Some(files)
}

fn main() -> Result<(), String> {
    let asked: Vec<String> = std::env::args().skip(1).collect();
    match asked.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["write", folder] => write(std::path::Path::new(folder)),
        ["read", file] => read(std::path::Path::new(file)),
        _ => Err("give `write FOLDER` or `read FILE`".into()),
    }
}

fn write(folder: &std::path::Path) -> Result<(), String> {
    for name in ["points", "bytes", "file", "parts", "themes"] {
        let files = pack(name).ok_or_else(|| format!("no pack {name}"))?;
        let given: Vec<(&str, &[u8])> = files.iter().map(|(path, text)| (path.as_str(), text.as_bytes())).collect();
        let (file, _) = fmpack::write(&given, &PackLimits::default()).map_err(|e| format!("{name}: {e}"))?;
        let unpacked: usize = given.iter().map(|(_, bytes)| bytes.len()).sum();
        println!("{name}: {:.1} MiB in the file, {:.1} MiB unpacked, {} files", mib(file.len() as u64), mib(unpacked as u64), given.len());
        std::fs::write(folder.join(format!("{name}.fmpack")), file).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn read(path: &std::path::Path) -> Result<(), String> {
    let file = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut longest = std::time::Duration::ZERO;
    let start = Instant::now();
    let mut last = start;
    let pack = fmpack::read(&file, &PackLimits::default(), &mut || {
        longest = longest.max(last.elapsed());
        last = Instant::now();
        true
    });
    let pack = pack.map_err(|e| e.to_string())?;
    let (all, longest) = (start.elapsed(), longest.max(last.elapsed()));
    let most = std::fs::read_to_string("/proc/self/status").ok().and_then(|s| Some(s.lines().find_map(|l| l.strip_prefix("VmHWM:"))?.trim().to_owned()));
    println!(
        "{}: {} points; read in {:.2} s, at most {:.3} s between two questions; the pack holds {:.1} MiB, and reading it took {} at the most",
        path.display(),
        pack.symbols().map(|s| s.points()).sum::<u64>(),
        all.as_secs_f64(),
        longest.as_secs_f64(),
        mib(pack.bytes()),
        most.unwrap_or_else(|| "?".into()),
    );
    Ok(())
}

fn mib(bytes: u64) -> f64 {
    bytes as f64 / f64::from(1 << 20)
}
