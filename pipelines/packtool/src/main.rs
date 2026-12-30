//! `fantasymapcraft-packtool`: the pack pipeline tool's command line (see the library's docs and
//! `README.md`).

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use fantasymapcraft_base::Seed;
use fantasymapcraft_pack::{CalendarDate, PackId};
use packtool::accept::{self, Approval, Derivation};
use packtool::generators;
use packtool::ledger::{self, Base, Registry};
use packtool::out::{Out, pipeline_folder};
use packtool::policy::Repo;
use packtool::receipt::Source;
use packtool::{Error, check, sheet};

const HELP: &str = "fantasymapcraft-packtool: the pack pipeline tool (unshipped).

  fantasymapcraft-packtool gen THEME [--slot SLOT[,SLOT...]] [--seeds LIST] [--out DIR]
      runs the theme's generators (every slot, or only the SLOTs) for each seed and writes the
      candidates to DIR/THEME/candidates/SLOT/, replacing that slot's earlier candidates;
      LIST is seeds and inclusive ranges, comma-separated (1..12,40); default: each slot's own
      seeds, or else the theme's

  fantasymapcraft-packtool sheet THEME [--out DIR]
      lays the theme's candidates out on a numbered sheet at 4x and map size, with box,
      footprint and anchor, each slot's candidates on a band of land and, when the theme names
      symbols to stand them beside ([symbols] beside), every candidate beside them on one more
      band; writes DIR/THEME/sheet.svg, sheet.png and sheet.toml (which candidate each number
      shows)

  fantasymapcraft-packtool check THEME [--out DIR]
      checks the theme's candidates in DIR/THEME/candidates/: each is read by pack (box,
      anchor in footprint), in its slot's folder, within its budget and over its footprint;
      the variants of each slot (and variant group) differ pairwise yet are one family. Prints
      the report and names any file it skipped

  fantasymapcraft-packtool check palette THEME
      holds the palettes of pipelines/themes/THEME/theme.toml (authored in Oklab, stored as sRGB,
      and the Print palette derived from them) to the relations of E7: labels 4.5:1 on their
      grounds with and without halo, marks 3:1, tints apart in Oklab under protanopia,
      deuteranopia and tritanopia, print greys and patterns distinct; each measured as the map
      draws it. Exit 1 names each break; what is shown but not held is listed with its numbers

  fantasymapcraft-packtool sheet palette THEME [--out DIR]
      draws the theme's palette review sheet: swatches, labels on their grounds, marks, the
      tints under the three simulations and the print version; writes DIR/THEME/palette.svg and
      palette.png

  fantasymapcraft-packtool check packs/PACK [--base REV]
      checks the built pack packs/PACK/ (an argument under packs/ is a pack, anything else a
      theme): the record rules of R4 plan section 3.5 as `build` runs them, its ledger.toml
      against the one `build` writes, and its symbols against the relations above. Rule 1 runs
      against REV; without --base, against HEAD in a git checkout (so a record changed in place
      and not yet committed is refused), and is reported not run outside one. The earlier
      versions its ledger lists are checked against REV's history only with --base

  fantasymapcraft-packtool accept THEME CELL... --pack PACK --sheet FILE --by WHO --on DATE
                           [--anchor] [--author NAME]... [--out DIR]
      approves cells of the sheet FILE (which must be the sheet the theme's candidates draw now):
      keeps the sheet in pipelines/approvals/sheets/ and each slot's parameter snapshot in
      pipelines/snapshots/, places each symbol in packs/PACK/symbols/, and appends a receipt
      per cell to pipelines/approvals/PACK.toml. WHO is a reviewer of pipelines/policy.toml
      (owner, coordinator); DATE is YYYY-MM-DD
  fantasymapcraft-packtool accept --pack PACK --file PATH --pr N --method TEXT --by WHO --on DATE
      approves packs/PACK/PATH, written by hand, with its pull request and how it was made
  fantasymapcraft-packtool accept --pack PACK --derive PATH --transform ID --input PATH...
                           --pr N --by WHO --on DATE
      makes packs/PACK/PATH with the transform (palette.print, palette.srgb) from the inputs
      (paths in the pack, or repository paths under pipelines/) and approves it
  fantasymapcraft-packtool accept --pack PACK --palettes THEME --pr N --by WHO --on DATE
      keeps the theme's palette snapshot in pipelines/snapshots/, makes its Colour palette in
      packs/PACK/palettes/ by palette.srgb from it and its Print palette by palette.print from
      that, and approves both; refused when they break a relation of `check palette THEME`

  fantasymapcraft-packtool build PACK [--base REV]
      writes packs/PACK/ledger.toml from the pack's files and receipts, after holding them to
      the record rules: each file's bytes are its newest receipt's, generated and derived files
      rebuild to them, every file has its entry, and the pack reads. Refused, naming every
      cause, otherwise. With --base, records present at the commit REV must be unchanged
      (rule 1) and receipts added since are listed; without it (build takes no default) that
      rule is reported not run, and a receipt edited in place together with its file is not
      seen. A new version of a pack needs it, REV being where it will be merged (origin/main):
      its ledger then lists every earlier version in REV's history and which drawings are the
      same in each. Refused when REV has the version already with other content: raise it

  fantasymapcraft-packtool assets [--base REV]
      the record rules over the whole repository, as `cargo xtask assets` runs them: every pack
      in packs/ as `check packs/PACK` checks it (rule 6 rebuilds on this machine), rule 3 across
      packs, every snapshot and sheet named by its hash, and, with --base, every record at REV
      still there unchanged and the receipts added since; prints a TOML summary (format 1) with
      ATTRIBUTION.md's generated pack rows. Without --base rule 1 is reported not run (no
      default here). Exit 1 when a rule refuses

  REV (--base) is a commit, branch or tag name with ~ and ^ steps, such as origin/main or
  HEAD~2; reflog and upstream forms such as HEAD@{1} and @{u} are refused.

  fantasymapcraft-packtool lines [--out DIR]
      draws the `lines` crate's review sheet (eight river presets, one at four seeds, four
      route styles, then each natural preset at three irregularities) and writes
      DIR/lines/sheet.svg and sheet.png

  fantasymapcraft-packtool pencil [--out DIR]
      draws the Pencil theme's anchor sheet (plan 09 §8: fourteen cells, each in the Graphite and
      the Ink look side by side, at 4x and at map size; Graphite's grain drawn by the sheet only)
      and writes DIR/pencil-sheet/anchor.svg, anchor.png and a cell-NN.png per cell; its labels
      are hand-lettered in Lex Gwyndor (D257), the looks' own lettering face

  fantasymapcraft-packtool font NAME [--source FILE] [--out DIR] [--check]
      cuts a face kept here (D257, D264) to its Latin letters and punctuation, renamed in its
      name table where its source reserves its name: lex-gwyndor (the Pencil looks' lettering,
      from LXGW WenKai Lite v1.530 in the craft-fonts checkout CRAFT_FONTS_DIR names),
      barlow-condensed (Stone and Timber's room numbers, from Barlow Condensed Bold v1.422) and
      battle-notes (its notes, from Fira Sans Regular v4.301), the last two from their upstream
      release FILE; each source refused unless it has the pinned SHA-256; writes
      DIR/fonts/POSTSCRIPT.ttf. With --check, writes nothing and compares the cut with the
      committed one in crates/platform/fonts/ (exit 1 when they differ); copy a new cut there by
      hand

  fantasymapcraft-packtool text [--out DIR]
      draws the `text` crate's specimen sheet (names along gentle and tight curves, a curve
      drawn right to left, mixed direction, several lines, a halo and the footprint) and writes
      DIR/text/sheet.svg and sheet.png; prints what each label reports

  THEME is `reference` (slot terrain.hill) or `kit` (one slot per hand-kit primitive: kit.pen,
  kit.hatch, kit.stipple, kit.crown, kit.ridge, kit.roof, kit.ring), built in, or a theme file
  pipelines/themes/THEME/theme.toml that gives symbol slots ([symbols]: parchment, whose
  terrain, settlements, landmarks and compass roses the ink generators draw; stone-and-timber,
  whose props the prop generators draw; market-town, whose town plan pieces the town generators
  draw; pencil, whose symbols the pencil generators draw; marker, whose symbols the marker
  generator draws); its sheet paints with its colour palette.
  DIR is the repository's target/pipeline (the default) or a folder inside it; anything else,
  `..` or a symbolic link on the way is refused. `rebuild` and `attribution` are `assets`: it
  rebuilds every pack, and `cargo xtask assets --write` writes the ATTRIBUTION.md rows it gives.

  -h, --help                this text

  Exit status: 0 done; 1 check found relations broken, or accept, build or check refused by
  a record rule; 2 the command could not run.";

/// The most seeds one `gen` runs, the same as a theme's or a slot's own range may give.
const MAX_SEEDS: u64 = generators::MAX_SEEDS;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    if args.first().is_some_and(|a| a == "assets") {
        return assets(&args[1..]);
    }
    match run(&args) {
        Ok(lines) => {
            for line in lines {
                println!("{line}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("fantasymapcraft-packtool: {e}");
            // 1: `check` ran and found relations broken; 2: the command could not run.
            ExitCode::from(if matches!(e, Error::Broken(_) | Error::Refused { .. }) { 1 } else { 2 })
        }
    }
}

/// Flags after the theme: `--slot`, `--seeds` and `--out`, each at most once.
#[derive(Default)]
struct Flags {
    slot: Option<String>,
    seeds: Option<String>,
    out: Option<String>,
}

fn flags(args: &[String], allowed: &[&str]) -> Result<Flags, Error> {
    let mut f = Flags::default();
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let slot = match flag.as_str() {
            "--slot" if allowed.contains(&"--slot") => &mut f.slot,
            "--seeds" if allowed.contains(&"--seeds") => &mut f.seeds,
            "--out" => &mut f.out,
            other => return Err(Error::Usage(format!("unknown argument `{other}`; see --help"))),
        };
        let value = it.next().ok_or_else(|| Error::Usage(format!("{flag} needs a value")))?;
        if slot.replace(value.clone()).is_some() {
            return Err(Error::Usage(format!("{flag} given twice")));
        }
    }
    Ok(f)
}

/// `1..12,40` as seeds, in the order given; at most [`MAX_SEEDS`].
fn seeds(list: &str) -> Result<Vec<Seed>, Error> {
    let bad = || Error::Usage(format!("--seeds `{list}`: expected seeds and ranges such as 1..12,40"));
    let mut out = Vec::new();
    for item in list.split(',') {
        let (lo, hi) = match item.split_once("..") {
            Some((a, b)) => (a.trim().parse::<u64>().map_err(|_| bad())?, b.trim().parse::<u64>().map_err(|_| bad())?),
            None => {
                let n = item.trim().parse::<u64>().map_err(|_| bad())?;
                (n, n)
            }
        };
        if lo > hi || hi - lo >= MAX_SEEDS || out.len() as u64 + (hi - lo) >= MAX_SEEDS {
            return Err(Error::Usage(format!("--seeds `{list}`: at most {MAX_SEEDS} seeds, each range from low to high")));
        }
        out.extend((lo..=hi).map(Seed));
    }
    Ok(out)
}

fn run(args: &[String]) -> Result<Vec<String>, Error> {
    let (command, rest) = args.split_first().ok_or_else(|| Error::Usage("no command; see --help".into()))?;
    if command == "lines" {
        return lines(rest);
    }
    if command == "text" {
        return text(rest);
    }
    if command == "pencil" {
        return pencil(rest);
    }
    if command == "font" {
        return font(rest);
    }
    if command == "accept" {
        return accept(rest);
    }
    if (command == "check" || command == "sheet") && rest.first().is_some_and(|a| a == "palette") {
        return palette(command == "check", rest.get(1..).unwrap_or_default());
    }
    if command == "check"
        && let Some(pack) = rest.first().and_then(|a| a.strip_prefix("packs/"))
    {
        return check_pack(pack.trim_end_matches('/'), rest.get(1..).unwrap_or_default());
    }
    let (theme, rest) = rest.split_first().ok_or_else(|| Error::Usage(format!("{command} needs a theme; see --help")))?;
    match command.as_str() {
        "gen" => {
            let f = flags(rest, &["--slot", "--seeds"])?;
            let theme = &generators::theme(&Repo::here()?, theme)?;
            let out = Out::new(&pipeline_folder(), f.out.as_deref().map(Path::new))?;
            // Every slot, or each of a comma-separated list.
            let slots: Vec<Option<&str>> = f.slot.as_deref().map_or_else(|| vec![None], |list| list.split(',').map(Some).collect());
            let mut candidates = Vec::new();
            for slot in slots {
                candidates.extend(match &f.seeds {
                    Some(list) => generators::generate(theme, slot, &seeds(list)?)?,
                    None => generators::generate_default(theme, slot)?,
                });
            }
            let written = generators::write(&out, theme, &candidates)?;
            let mut lines: Vec<String> = written.iter().map(|p| format!("wrote {}", p.display())).collect();
            lines.push(format!("{} candidates; draw them with `sheet {}`", written.len(), theme.id));
            Ok(lines)
        }
        "sheet" => {
            let f = flags(rest, &[])?;
            let theme = &generators::theme(&Repo::here()?, theme)?;
            let out = Out::new(&pipeline_folder(), f.out.as_deref().map(Path::new))?;
            let (entries, skipped) = sheet::read_listed(&generators::candidates_dir(out.path(), theme))?;
            let built = sheet::build_for(theme, &entries)?;
            let written = sheet::write(&built, &theme.id, &out)?;
            let mut lines: Vec<String> = skipped.iter().map(|s| format!("skipped {s}")).collect();
            lines.extend(written.iter().map(|p| format!("wrote {}", p.display())));
            lines.push(format!("{} cells", built.cells.len()));
            Ok(lines)
        }
        "check" => {
            let f = flags(rest, &[])?;
            let theme = &generators::theme(&Repo::here()?, theme)?;
            let out = Out::new(&pipeline_folder(), f.out.as_deref().map(Path::new))?;
            let slots = theme.slot_ids();
            let rules = check::Rules::default();
            let read = check::read(&generators::candidates_dir(out.path(), theme), &slots, &rules)?;
            let report = check::check(&read.inputs, &rules);
            let mut lines: Vec<String> = read.skipped.iter().map(|s| format!("skipped {s}")).collect();
            lines.extend(report.lines());
            if report.passed() {
                Ok(lines)
            } else {
                Err(Error::Broken(format!("the candidates of `{}` break {} relations\n{}", theme.id, report.findings.len(), lines.join("\n"))))
            }
        }
        "build" => {
            let a = Args::parse(rest, &["--base"], &[], &[])?;
            a.positional(0)?;
            let (repo, pack) = (Repo::here()?, pack_id(theme)?);
            let base = a.one("--base").map(|rev| Base::from_git(&repo, rev, &pack)).transpose()?;
            let assembly = ledger::build(&repo, &Registry::builtin(), &pack, base.as_ref())?;
            let mut lines = assembly.lines();
            let done = if assembly.wrote { "wrote" } else { "unchanged:" };
            lines.push(format!("{done} {}/ledger.toml", ledger::pack_dir(&pack)));
            Ok(lines)
        }
        "rebuild" | "attribution" => Err(Error::Usage(format!(
            "`{command}` is `assets`: it rebuilds every pack's generated and derived files and gives ATTRIBUTION.md's pack rows, which `cargo xtask assets --write` writes"
        ))),
        other => Err(Error::Usage(format!("unknown command `{other}`; see --help"))),
    }
}

/// `check palette THEME` (exit 1 when a relation breaks) and `sheet palette THEME [--out DIR]`.
fn palette(check: bool, rest: &[String]) -> Result<Vec<String>, Error> {
    let (theme, rest) = rest.split_first().ok_or_else(|| Error::Usage("palette needs a theme; see --help".into()))?;
    let palettes = packtool::palette::load(&Repo::here()?, theme)?;
    let mut findings = packtool::palette::check(&palettes.colour, palettes.print.as_ref());
    // The theme's other looks (Pencil's Ink), each held as a palette of its own.
    findings.extend(palettes.looks.iter().flat_map(|look| packtool::palette::check(look, None)));
    let mut lines = Vec::new();
    if check {
        Args::parse(rest, &[], &[], &[])?.positional(0)?;
    } else {
        let f = flags(rest, &[])?;
        let out = Out::new(&pipeline_folder(), f.out.as_deref().map(Path::new))?;
        let sheet = packtool::palette_sheet::build(&palettes)?;
        lines.extend(packtool::palette_sheet::write(&sheet, theme, &out)?.iter().map(|p| format!("wrote {}", p.display())));
    }
    let palettes_named =
        std::iter::once(&palettes.colour).chain(&palettes.print).chain(&palettes.looks).map(|p| p.id.to_string()).collect::<Vec<_>>().join(" and ");
    let mut not_held = packtool::palette::not_held(&palettes.colour, palettes.print.as_ref());
    not_held.extend(palettes.looks.iter().flat_map(|look| packtool::palette::not_held(look, None)));
    let shown: Vec<String> = not_held.iter().map(|n| format!("  not held: {n}")).collect();
    if findings.is_empty() {
        lines.push(format!("palette {theme} ({palettes_named}): every held relation holds; {} shown, not held", not_held.len()));
        lines.extend(shown);
        Ok(lines)
    } else if check {
        let found: Vec<String> = findings.iter().map(|f| format!("  {f}")).collect();
        Err(Error::Broken(format!(
            "palette {theme} ({palettes_named}) breaks {} relation(s)\n{}\n{} shown, not held:\n{}",
            findings.len(),
            found.join("\n"),
            not_held.len(),
            shown.join("\n")
        )))
    } else {
        lines.push(format!("palette {theme}: {} relation(s) broken, marked on the sheet; `check palette {theme}` lists them", findings.len()));
        Ok(lines)
    }
}

/// `assets [--base REV]`: the summary as TOML on standard output; exit 1 when a rule refuses, 2
/// when it could not run.
fn assets(rest: &[String]) -> ExitCode {
    let summary = Args::parse(rest, &["--base"], &[], &[]).and_then(|a| {
        a.positional(0)?;
        let repo = Repo::here()?;
        let history = a.one("--base").map(|rev| ledger::History::from_git(&repo, rev)).transpose()?;
        let summary = packtool::assets::run(&repo, &Registry::builtin(), history.as_ref())?;
        Ok((summary.to_toml()?, summary))
    });
    match summary {
        Ok((text, summary)) => {
            print!("{text}");
            if summary.passed {
                ExitCode::SUCCESS
            } else {
                eprintln!(
                    "fantasymapcraft-packtool assets: refused: {} record rule finding(s); art relations (E6) in the notes: {}",
                    summary.refusal.len(),
                    if summary.notes.is_empty() { "none".to_owned() } else { summary.notes.join("; ") }
                );
                ExitCode::from(1)
            }
        }
        Err(e) => {
            eprintln!("fantasymapcraft-packtool assets: {e}");
            ExitCode::from(2)
        }
    }
}

/// `text [--out DIR]`: the `text` crate's specimen sheet, with every warning its labels report.
fn text(rest: &[String]) -> Result<Vec<String>, Error> {
    let f = flags(rest, &[])?;
    let out = Out::new(&pipeline_folder(), f.out.as_deref().map(Path::new))?;
    let sheet = packtool::text_sheet::build()?;
    let written = packtool::text_sheet::write(&sheet, &out)?;
    let mut lines: Vec<String> = written.iter().map(|p| format!("wrote {}", p.display())).collect();
    lines.extend(sheet.reports.iter().map(|(cell, label, warning)| format!("{cell}: {label:?}: {warning}")));
    lines.push(format!("{} cells", sheet.cells.len()));
    Ok(lines)
}

/// `pencil [--out DIR]`: the Pencil theme's anchor sheet.
fn pencil(rest: &[String]) -> Result<Vec<String>, Error> {
    let f = flags(rest, &[])?;
    let out = Out::new(&pipeline_folder(), f.out.as_deref().map(Path::new))?;
    let sheet = packtool::pencil_sheet::build(&Repo::here()?)?;
    let written = packtool::pencil_sheet::write(&sheet, &out)?;
    let mut lines: Vec<String> = written.iter().map(|p| format!("wrote {}", p.display())).collect();
    lines.extend(sheet.cells.iter().map(|(caption, _)| caption.clone()));
    lines.push(format!("labels set in {}", sheet.label_face));
    Ok(lines)
}

/// `font NAME [--source FILE] [--out DIR] [--check]`: a face kept here, cut (D257, D264).
fn font(rest: &[String]) -> Result<Vec<String>, Error> {
    use packtool::font::{self, Face, Source};
    let names = || font::FACES.iter().map(|f| f.id).collect::<Vec<_>>().join(", ");
    let (name, rest) = rest.split_first().ok_or_else(|| Error::Usage(format!("font needs a face: {}; see --help", names())))?;
    let face = Face::named(name).ok_or_else(|| Error::Usage(format!("no face `{name}`: the faces cut here are {}", names())))?;
    let check = rest.iter().any(|a| a == "--check");
    let mut rest: Vec<String> = rest.iter().filter(|a| *a != "--check").cloned().collect();
    // `--source FILE`, the upstream release file of a face not in craft-fonts.
    let mut given = None;
    if let Some(i) = rest.iter().position(|a| a == "--source") {
        let file = rest.get(i + 1).cloned().ok_or_else(|| Error::Usage("--source needs a value".into()))?;
        rest.drain(i..=i + 1);
        given = Some(file);
    }
    let f = flags(&rest, &[])?;
    if check && f.out.is_some() {
        return Err(Error::Usage("--check writes nothing; leave out --out".into()));
    }
    let source = match (face.source, given) {
        (Source::CraftFonts { .. }, None) => {
            font::source(face).ok_or_else(|| Error::Usage(format!("set {} to a craft-fonts checkout", craft_fonts::DIR_ENV)))??
        }
        (Source::Upstream { .. }, Some(file)) => {
            let bytes = std::fs::read(&file).map_err(|e| Error::Io { path: file.clone(), detail: e.to_string() })?;
            font::source_upstream(face, bytes)?
        }
        (Source::CraftFonts { .. }, Some(_)) => return Err(Error::Usage(format!("{name} is cut from craft-fonts; leave out --source"))),
        (Source::Upstream { file }, None) => return Err(Error::Usage(format!("{name} needs --source FILE: its upstream release file, {file}"))),
    };
    let cut = font::cut(face, &source)?;
    let sha = fantasymapcraft_pack::Sha256::of(&cut);
    let sizes = format!("{} bytes from {}; SHA-256 {sha}", cut.len(), source.len());
    let committed = face.committed();
    if check {
        let path = Repo::here()?.root().join(&committed);
        let kept = std::fs::read(&path).map_err(|e| Error::Io { path: path.display().to_string(), detail: e.to_string() })?;
        if kept != cut {
            return Err(Error::Broken(format!("{committed} differs from the cut ({sizes})")));
        }
        return Ok(vec![format!("{committed} is the cut: {sizes}")]);
    }
    let out = Out::new(&pipeline_folder(), f.out.as_deref().map(Path::new))?;
    let path = out.file(&out.path().join("fonts").join(format!("{}.ttf", face.postscript())))?;
    std::fs::write(&path, &cut).map_err(|e| Error::Io { path: path.display().to_string(), detail: e.to_string() })?;
    Ok(vec![format!("wrote {}", path.display()), sizes, format!("copy it to {committed} and give platform's KEPT_FACES its SHA-256")])
}

/// `lines [--out DIR]`: the `lines` crate's review sheet.
fn lines(rest: &[String]) -> Result<Vec<String>, Error> {
    let f = flags(rest, &[])?;
    let out = Out::new(&pipeline_folder(), f.out.as_deref().map(Path::new))?;
    let sheet = packtool::lines_sheet::build()?;
    let written = packtool::lines_sheet::write(&sheet, &out)?;
    let mut lines: Vec<String> = written.iter().map(|p| format!("wrote {}", p.display())).collect();
    lines.push(format!("{} cells", sheet.cells.len()));
    Ok(lines)
}

/// Positional arguments and flags: each of `single` at most once, `repeated` any number of times,
/// `switches` with no value.
struct Args {
    positional: Vec<String>,
    values: BTreeMap<String, Vec<String>>,
    switches: Vec<String>,
}

impl Args {
    fn parse(args: &[String], single: &[&str], repeated: &[&str], switches: &[&str]) -> Result<Args, Error> {
        let mut a = Args { positional: Vec::new(), values: BTreeMap::new(), switches: Vec::new() };
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            if switches.contains(&arg.as_str()) {
                a.switches.push(arg.clone());
            } else if single.contains(&arg.as_str()) || repeated.contains(&arg.as_str()) {
                let value = it.next().ok_or_else(|| Error::Usage(format!("{arg} needs a value")))?;
                let values = a.values.entry(arg.clone()).or_default();
                if single.contains(&arg.as_str()) && !values.is_empty() {
                    return Err(Error::Usage(format!("{arg} given twice")));
                }
                values.push(value.clone());
            } else if arg.starts_with("--") {
                return Err(Error::Usage(format!("unknown argument `{arg}`; see --help")));
            } else {
                a.positional.push(arg.clone());
            }
        }
        Ok(a)
    }

    fn one(&self, flag: &str) -> Option<&str> {
        self.values.get(flag).and_then(|v| v.first()).map(String::as_str)
    }

    fn needs(&self, flag: &str) -> Result<&str, Error> {
        self.one(flag).ok_or_else(|| Error::Usage(format!("this needs {flag}; see --help")))
    }

    fn all(&self, flag: &str) -> Vec<String> {
        self.values.get(flag).cloned().unwrap_or_default()
    }

    /// Refused unless there are exactly `n` positional arguments.
    fn positional(&self, n: usize) -> Result<&[String], Error> {
        if self.positional.len() == n {
            Ok(&self.positional)
        } else {
            Err(Error::Usage(format!("unexpected arguments {:?}; see --help", self.positional.get(n..).unwrap_or(&self.positional))))
        }
    }
}

fn pack_id(id: &str) -> Result<PackId, Error> {
    PackId::new(id).map_err(|e| Error::Usage(format!("`{id}` is not a pack id: {e}")))
}

fn number(flag: &str, value: &str) -> Result<u32, Error> {
    value.parse::<u32>().ok().filter(|&n| n > 0).ok_or_else(|| Error::Usage(format!("{flag} `{value}`: expected a number from 1")))
}

/// The approval every receipt of this `accept` shares; the source commit from git.
fn approval(repo: &Repo, a: &Args) -> Result<Approval, Error> {
    let on = a.needs("--on")?;
    let on = CalendarDate::parse(on).map_err(|_| Error::Usage(format!("--on `{on}`: expected a calendar date, YYYY-MM-DD")))?;
    let head = std::process::Command::new("git")
        .arg("-C")
        .arg(repo.root())
        .args(["rev-parse", "HEAD"])
        .output()
        .map_err(|e| Error::Usage(format!("a receipt records the commit, and git could not run: {e}")))?;
    if !head.status.success() {
        return Err(Error::Usage("a receipt records the commit: run accept in a git checkout".into()));
    }
    let commit = String::from_utf8_lossy(&head.stdout).trim().to_owned();
    Ok(Approval {
        by: a.needs("--by")?.to_owned(),
        on,
        source: Source { commit, digest: accept::code_digest()? },
        authors: a.all("--author"),
        anchor: a.switches.iter().any(|s| s == "--anchor"),
    })
}

/// `accept`, in one of its three forms (see `HELP`).
fn accept(rest: &[String]) -> Result<Vec<String>, Error> {
    let a = Args::parse(
        rest,
        &["--pack", "--sheet", "--by", "--on", "--out", "--file", "--pr", "--method", "--derive", "--transform", "--palettes"],
        &["--author", "--input"],
        &["--anchor"],
    )?;
    let repo = Repo::here()?;
    let pack = pack_id(a.needs("--pack")?)?;
    let done = if let Some(file) = a.one("--file") {
        a.positional(0)?;
        let pr = number("--pr", a.needs("--pr")?)?;
        accept::authored(&repo, &pack, file, pr, a.needs("--method")?, &approval(&repo, &a)?)?
    } else if let Some(theme) = a.one("--palettes") {
        a.positional(0)?;
        let pr = number("--pr", a.needs("--pr")?)?;
        accept::palettes(&repo, &Registry::builtin(), &pack, theme, pr, &approval(&repo, &a)?)?
    } else if let Some(file) = a.one("--derive") {
        a.positional(0)?;
        let pr = number("--pr", a.needs("--pr")?)?;
        let inputs = a.all("--input");
        let made = Derivation { file, transform: a.needs("--transform")?, inputs: &inputs };
        accept::derived(&repo, &Registry::builtin(), &pack, made, pr, &approval(&repo, &a)?)?
    } else {
        let (theme, cells) =
            a.positional.split_first().ok_or_else(|| Error::Usage("accept needs a theme and cells, --file, --derive or --palettes; see --help".into()))?;
        let theme = &generators::theme(&repo, theme)?;
        let cells = cells.iter().map(|c| number("a cell", c)).collect::<Result<Vec<u32>, Error>>()?;
        let out = Out::new(&pipeline_folder(), a.one("--out").map(Path::new))?;
        let sheet = repo.argument(Path::new(a.needs("--sheet")?)).map_err(|r| Error::Refused { what: "accept".into(), refusals: vec![r] })?;
        accept::generated(&repo, theme, &generators::candidates_dir(out.path(), theme), &sheet, &cells, &pack, &approval(&repo, &a)?)?
    };
    Ok(done.lines())
}

/// `check packs/PACK [--base REV]`, against `HEAD` without `--base` in a git checkout.
fn check_pack(pack: &str, rest: &[String]) -> Result<Vec<String>, Error> {
    let a = Args::parse(rest, &["--base"], &[], &[])?;
    a.positional(0)?;
    let (repo, pack) = (Repo::here()?, pack_id(pack)?);
    let base = match a.one("--base") {
        Some(rev) => Some(Base::from_git(&repo, rev, &pack)?),
        None => Base::head(&repo, &pack)?,
    };
    let checked = ledger::check(&repo, &Registry::builtin(), &pack, base.as_ref())?;
    if checked.passed() {
        Ok(checked.lines())
    } else {
        Err(Error::Broken(format!("pack `{pack}` breaks its record rules or art relations\n{}", checked.lines().join("\n"))))
    }
}
