//! The whole repository's records (R4 plan §3.5 as `cargo xtask assets` runs them; E2, E3, E4):
//! every pack and record checked at once, rule 3 across packs, every record's name, rule 1 against
//! a base's records, and the receipts added since. The fixtures are `records`' (a repository of
//! their own under the temporary folder); the base is plain data ([`History`]), so no git is
//! needed and these run on every target. `cargo xtask assets` runs `packtool assets`, which is
//! [`assets::run`] printed as TOML.

use fantasymapcraft_base::Seed;
use fantasymapcraft_pack::{PackId, Sha256};
use packtool::assets::{self, Summary};
use packtool::generators::{self, Draw, Generator, reference};
use packtool::ledger::{self, History, Registry};
use packtool::policy::Repo;
use packtool::receipt::{self, Approvals, Identity};
use packtool::snapshot::Snapshot;
use packtool::transform::PALETTE_PRINT;

use crate::records::{Fixture, HILL, POLICY, PRINT, approved, bolder, fresh, registry};

const APPROVALS: &str = "pipelines/approvals/test-records.toml";

/// Every file of the fixture's record folders as they are now: the base a later run compares with.
fn history(f: &Fixture) -> History {
    let mut h = History { rev: "base (0000000)".into(), ..History::default() };
    for dir in [receipt::APPROVALS_DIR, receipt::SHEETS_DIR, packtool::snapshot::SNAPSHOTS_DIR] {
        let Ok(read) = std::fs::read_dir(f.path(dir)) else { continue };
        for item in read {
            let item = item.unwrap();
            if !item.file_type().unwrap().is_file() {
                continue;
            }
            let path = format!("{dir}/{}", item.file_name().to_str().unwrap());
            let bytes = std::fs::read(item.path()).unwrap();
            if ledger::is_approvals_file(&path) {
                h.approvals.insert(path, bytes);
            } else {
                h.records.push((path, bytes));
            }
        }
    }
    h
}

fn run(f: &Fixture, history: Option<&History>) -> Summary {
    assets::run(&f.repo, &Registry::builtin(), history).unwrap()
}

/// Whether the summary refuses by rule `rule` about `subject` (in part).
fn refuses(s: &Summary, rule: u8, subject: &str) -> bool {
    s.refusal.iter().any(|r| r.rule == rule && r.subject.contains(subject))
}

fn verdict(s: &Summary, rule: u8) -> &str {
    s.rule.iter().find(|v| v.number == rule).map_or("", |v| v.verdict.as_str())
}

/// Hill `asset` as `drawn` draws it from its receipt's snapshot and seed.
fn drawn_again(f: &Fixture, drawn: &Generator, r: &receipt::Receipt) -> Vec<u8> {
    let Identity::Generated { seed, params_sha256, .. } = &r.identity else { panic!("{} is not a generated file", r.asset) };
    let snapshot = Snapshot::read(&std::fs::read(f.path(&Snapshot::path(params_sha256))).unwrap()).unwrap();
    let symbol = drawn.run(&snapshot.params, Seed(*seed)).unwrap();
    generators::Candidate { slot: String::new(), generator: drawn.id, version: drawn.version, seed: Seed(*seed), symbol }.to_bytes().unwrap()
}

#[test]
fn a_stale_approval_is_refused_after_code_asset_and_hashes_change() {
    let bold = Generator { id: reference::ID, version: reference::VERSION, draw: Draw::Params(bolder) };
    let bold_registry = registry(bold, PALETTE_PRINT);

    // The receipt kept: the code draws otherwise at the same version, every hill is its new
    // drawing and the ledger's hashes follow; the old receipts no longer bind or rebuild.
    let f = approved("assets-stale-kept");
    for r in f.approvals().receipts.iter().filter(|r| r.asset.starts_with("symbols/")) {
        let bytes = drawn_again(&f, &bold, r);
        std::fs::write(f.pack_file(&r.asset), &bytes).unwrap();
        f.edit("packs/test-records/ledger.toml", |t| t.replace(&r.output_sha256.to_string(), &Sha256::of(&bytes).to_string()));
    }
    let s = assets::run(&f.repo, &bold_registry, None).unwrap();
    assert!(!s.passed && refuses(&s, 2, HILL) && refuses(&s, 6, HILL), "{:#?}", s.refusal);

    // The receipt edited in place to the new hashes too: each file is its receipt's bytes and
    // rebuilds to them, so only rule 1, against the base, can tell.
    let f = approved("assets-stale-edited");
    let base = history(&f);
    for r in f.approvals().receipts.iter().filter(|r| r.asset.starts_with("symbols/")) {
        let bytes = drawn_again(&f, &bold, r);
        std::fs::write(f.pack_file(&r.asset), &bytes).unwrap();
        f.edit(APPROVALS, |t| t.replace(&r.output_sha256.to_string(), &Sha256::of(&bytes).to_string()));
    }
    ledger::build(&f.repo, &bold_registry, &f.pack, None).unwrap();
    let without = assets::run(&f.repo, &bold_registry, None).unwrap();
    assert!(without.passed && verdict(&without, 1) == "not run", "without a base rule 1 says it did not run: {:#?}", without.rule);
    let with = assets::run(&f.repo, &bold_registry, Some(&base)).unwrap();
    assert!(!with.passed, "{:#?}", with.refusal);
    assert!(with.refusal.iter().all(|r| r.rule == 1 && r.subject.contains("test-records.toml")), "{:#?}", with.refusal);

    // A second receipt for the same generator version and seed, approving other bytes.
    let f = approved("assets-stale-second");
    let approvals = f.approvals();
    let mut again = approvals.newest(HILL).unwrap().clone();
    again.id = std::num::NonZeroU64::new(approvals.next_id()).unwrap();
    again.revision = std::num::NonZeroU32::new(2).unwrap();
    again.output_sha256 = Sha256::of(b"another drawing at the same version");
    f.append_raw(&again.to_text().unwrap());
    assert!(refuses(&run(&f, None), 3, HILL));
}

#[test]
fn an_edited_palette_needs_a_new_revision_and_receipt() {
    let f = approved("assets-palette");
    let palette = "palettes/parchment.toml";
    f.edit(&format!("packs/test-records/{palette}"), |t| t.replace("shade = \"#b99c6a\"", "shade = \"#b89c6a\""));
    let s = run(&f, None);
    assert!(refuses(&s, 2, palette), "{:#?}", s.refusal);
    f.authored(palette, "coordinator").unwrap();
    f.derived(&Registry::builtin()).unwrap();
    f.build().unwrap();
    let s = run(&f, None);
    assert!(s.passed, "{:#?}", s.refusal);
    assert_eq!(f.approvals().newest(palette).unwrap().revision.get(), 2);
}

#[test]
fn a_derived_preset_whose_input_changed_needs_a_new_receipt() {
    let f = approved("assets-derived");
    f.edit("packs/test-records/palettes/parchment.toml", |t| t.replace("ink = { grey = 26 }", "ink = { grey = 27 }"));
    f.authored("palettes/parchment.toml", "coordinator").unwrap();
    // Its input approved again, the print palette made from the old one is not.
    let s = run(&f, None);
    assert!(refuses(&s, 2, PRINT) && !s.passed, "{:#?}", s.refusal);
    assert!(s.refusal.iter().all(|r| r.subject.contains(PRINT) || r.subject.contains("ledger.toml")), "{:#?}", s.refusal);
    f.derived(&Registry::builtin()).unwrap();
    f.build().unwrap();
    assert!(run(&f, None).passed);
}

#[test]
fn receipts_added_since_the_base_are_listed_with_their_sheets() {
    let f = fresh("assets-new");
    f.authored("pack.toml", "coordinator").unwrap();
    f.authored("palettes/parchment.toml", "coordinator").unwrap();
    let base = history(&f);
    f.generated(&[1, 2], "owner").unwrap();
    f.derived(&Registry::builtin()).unwrap();
    f.build().unwrap();
    let s = run(&f, Some(&base));
    assert!(s.passed, "{:#?}", s.refusal);
    assert_eq!(s.approval.len(), 3, "two hills and the print palette: {:#?}", s.approval);
    for a in s.approval.iter().filter(|a| a.by == "owner") {
        let sheet = a.sheet.as_deref().unwrap();
        assert!(f.path(sheet).is_file(), "an owner's new approval names a sheet that is kept: {a:#?}");
    }
    assert!(s.approval.iter().all(|a| !a.asset.is_empty() && a.pack == "test-records"));
    // Without a base, none can be listed, and rule 1 says it did not run.
    let s = run(&f, None);
    assert!(s.approval.is_empty() && verdict(&s, 1) == "not run");
}

#[test]
fn an_entry_of_unknown_origin_is_refused() {
    let f = approved("assets-origin");
    let ledger = std::fs::read_to_string(f.pack_file("ledger.toml")).unwrap();
    for (from, to) in [("kind = \"authored\"", "kind = \"imported\""), ("method = ", "model = \"any\"\nmethod = ")] {
        std::fs::write(f.pack_file("ledger.toml"), ledger.replacen(from, to, 1)).unwrap();
        let s = run(&f, None);
        assert!(refuses(&s, 5, "ledger.toml") && !s.passed, "{:#?}", s.refusal);
    }
    std::fs::write(f.pack_file("ledger.toml"), &ledger).unwrap();
    let receipt = f.approvals().newest("pack.toml").unwrap().to_text().unwrap();
    f.append_raw(&receipt.replace("kind = \"authored\"", "kind = \"ai_generated\""));
    assert!(refuses(&run(&f, None), 5, "test-records.toml"));
}

/// A second pack, `test-other`, with its manifest and the approvals file `text`.
fn other_pack(f: &Fixture, approvals: &[u8]) {
    let dir = f.path("packs/test-other");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("pack.toml"), crate::records::PACK_TOML.replace("test-records", "test-other")).unwrap();
    std::fs::write(f.path("pipelines/approvals/test-other.toml"), approvals).unwrap();
}

#[test]
fn each_record_rule_has_a_fixture_that_breaks_it() {
    // 1: a receipt rewritten in place since the base.
    let f = approved("assets-rule1");
    let base = history(&f);
    f.edit(APPROVALS, |t| t.replacen("2026-11-27", "2026-11-26", 1));
    let s = run(&f, Some(&base));
    assert!(refuses(&s, 1, "test-records.toml") && verdict(&s, 1) == "fails", "{:#?}", s.refusal);

    // 2: an asset changed, its approval kept.
    let f = approved("assets-rule2");
    f.edit(&format!("packs/test-records/{HILL}"), |t| t + "# touched\n");
    assert!(refuses(&run(&f, None), 2, HILL));

    // 3: across packs, one identity approved for other bytes in another pack.
    let f = approved("assets-rule3");
    let mut copy = f.approvals().newest(HILL).unwrap().clone();
    copy.id = std::num::NonZeroU64::new(1).unwrap();
    copy.output_sha256 = Sha256::of(b"other bytes for the same identity");
    let other = Approvals { pack: PackId::new("test-other").unwrap(), bytes: Vec::new(), receipts: Vec::new() };
    other_pack(&f, &other.appended(&[copy]).unwrap());
    let s = run(&f, None);
    // Whichever pack is read first, the other's receipt is refused, naming the first.
    let across = s.refusal.iter().find(|r| r.rule == 3 && r.subject.contains(HILL));
    assert!(across.is_some_and(|r| r.detail.contains("test-other") || r.subject.contains("test-other")), "{:#?}", s.refusal);

    // 4: a file without its ledger entry; receipts for a pack that has no folder.
    let f = approved("assets-rule4");
    f.edit("packs/test-records/ledger.toml", |t| {
        let start = t.find(&format!("[[entry]]\npath = \"{HILL}\"")).unwrap();
        let end = t[start + 1..].find("[[entry]]").map_or(t.len(), |e| start + 1 + e);
        format!("{}{}", &t[..start], &t[end..])
    });
    std::fs::write(f.path("pipelines/approvals/test.gone.toml"), "").unwrap();
    let s = run(&f, None);
    assert!(refuses(&s, 4, HILL) && refuses(&s, 4, "test.gone.toml"), "{:#?}", s.refusal);

    // 5: is `an_entry_of_unknown_origin_is_refused`.

    // 6: the code draws otherwise now.
    let f = approved("assets-rule6");
    let bold = Generator { id: reference::ID, version: reference::VERSION, draw: Draw::Params(bolder) };
    let s = assets::run(&f.repo, &registry(bold, PALETTE_PRINT), None).unwrap();
    assert!(refuses(&s, 6, HILL), "{:#?}", s.refusal);

    // 7: the sheet an owner's approval names is gone.
    let f = approved("assets-rule7");
    let sheet = f.approvals().newest(HILL).unwrap().evidence.sheet_sha256.unwrap();
    std::fs::remove_file(f.path(&format!("{}/{sheet}.svg", receipt::SHEETS_DIR))).unwrap();
    assert!(refuses(&run(&f, None), 7, HILL));

    // 8: a receipt names a path that is not a plain repository path.
    let f = approved("assets-rule8");
    let approvals = f.approvals();
    let mut odd = approvals.newest("pack.toml").unwrap().clone();
    odd.id = std::num::NonZeroU64::new(approvals.next_id()).unwrap();
    odd.asset = "looks\\odd.toml".into();
    f.append_raw(&odd.to_text().unwrap());
    assert!(refuses(&run(&f, None), 8, "looks\\odd.toml"));

    // 9: an approved file `pack` cannot read.
    let f = approved("assets-rule9");
    std::fs::create_dir_all(f.pack_file("looks")).unwrap();
    std::fs::write(f.pack_file("looks/broken.toml"), "id = \"broken\"\n").unwrap();
    f.authored("looks/broken.toml", "coordinator").unwrap();
    assert!(refuses(&run(&f, None), 9, "packs/test-records"));
}

#[test]
fn every_record_is_named_by_its_hash_cited_or_not() {
    let f = approved("assets-names");
    let snapshot = Snapshot::of(&generators::REFERENCE.slots[0]).unwrap().to_bytes().unwrap();
    // Named by a hash, not its own: no receipt cites it, and it is refused all the same.
    let wrong = format!("{}/{}.toml", packtool::snapshot::SNAPSHOTS_DIR, Sha256::of(b"something else"));
    std::fs::write(f.path(&wrong), &snapshot).unwrap();
    std::fs::write(f.path("pipelines/approvals/notes.txt"), "not a record\n").unwrap();
    std::fs::write(f.path("pipelines/approvals/test.gone.toml.new"), "").unwrap();
    let s = run(&f, None);
    for subject in [wrong.as_str(), "notes.txt", "test.gone.toml.new"] {
        assert!(refuses(&s, 1, subject), "{subject}: {:#?}", s.refusal);
    }
}

#[test]
fn a_checkout_with_no_packs_has_nothing_to_check() {
    let base = std::env::temp_dir().join(format!("packtool-assets-empty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("pipelines")).unwrap();
    std::fs::write(base.join("pipelines").join("policy.toml"), POLICY).unwrap();
    let repo = Repo::open(&base).unwrap();
    let s = assets::run(&repo, &Registry::builtin(), None).unwrap();
    assert!(s.passed && s.nothing_to_check && s.packs.is_empty(), "{s:#?}");
    assert_eq!(verdict(&s, 1), "not run", "without a base, rule 1 never reads as held");
    assert!(s.rule.iter().all(|v| v.verdict != "holds"), "nothing was checked, so nothing holds: {:#?}", s.rule);
    // What xtask reads: the summary as TOML reads back as itself.
    let back: Summary = toml::from_str(&s.to_toml().unwrap()).unwrap();
    assert_eq!(back, s);
    // A base that had records, gone now, is something to check.
    let gone = History { rev: "base".into(), records: vec![("pipelines/snapshots/x.toml".into(), b"x".to_vec())], ..History::default() };
    let s = assets::run(&repo, &Registry::builtin(), Some(&gone)).unwrap();
    assert!(!s.passed && !s.nothing_to_check && verdict(&s, 1) == "fails");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_attribution_rows_follow_the_ledgers() {
    let f = approved("assets-rows");
    let s = run(&f, None);
    let rows = &s.attribution;
    for want in ["`packs/test-records/`", "`pipelines/approvals/`", "`pipelines/snapshots/`", "drawn by code", "written by hand", "derived"] {
        assert!(rows.contains(want), "{want} missing from {rows}");
    }
    for author in &f.repo.policy().authors {
        assert!(rows.contains(author.as_str()), "{rows}");
    }
    // Another hill changes the files, not the row: it changes only with a kind, author or licence.
    let before = rows.clone();
    std::fs::remove_file(f.pack_file("symbols/hill.3.toml")).unwrap();
    f.build().unwrap();
    assert_eq!(run(&f, None).attribution, before);
}

/// Rule 6 on every target: this runs in the workspace's tests, on Linux, under Wine and on the
/// test boxes, against the packs committed in the checkout the tests were built from.
#[test]
fn the_committed_packs_hold_on_this_target() {
    let repo = Repo::here().unwrap();
    let s = assets::run(&repo, &Registry::builtin(), None).unwrap();
    // The first pack has landed (W1, packs/world-parchment/): an empty checkout would pass this
    // test without rebuilding anything.
    assert!(!s.packs.is_empty(), "no committed pack was found to rebuild");
    assert!(s.passed, "{}", s.lines().join("\n"));
}

#[test]
fn the_summary_format_matches_the_shared_golden() {
    let f = approved("assets-summary-golden");
    let base = History { rev: "golden base".into(), ..History::default() };
    std::fs::write(f.path("pipelines/snapshots/not-a-hash.toml"), b"invalid record").unwrap();
    let actual = run(&f, Some(&base)).to_toml().unwrap();
    assert_eq!(actual, include_str!("../summary-format-1.toml"));
}

/// One hill whatever the seed, under each seed's id: approved variants that are copies.
fn copied_hill(params: &toml::Table, seed: Seed) -> Result<fantasymapcraft_pack::Symbol, packtool::Error> {
    let p: reference::Params = toml::Value::Table(params.clone()).try_into().unwrap();
    let hill = reference::generate(&p, Seed(1))?;
    let info = fantasymapcraft_pack::SymbolInfo { id: fantasymapcraft_pack::ItemId::new(format!("hill.{}", seed.0)).unwrap(), ..hill.info().clone() };
    Ok(fantasymapcraft_pack::Symbol::new(info, hill.size(), hill.anchor(), hill.footprint().clone(), hill.parts().to_vec()).unwrap())
}

fn reference_params() -> Result<toml::Table, packtool::Error> {
    Ok(toml::Table::try_from(reference::Params::default()).unwrap())
}

/// #199's decision 2(b), once W1 calibrated E6: a committed pack whose approved symbols break an
/// art relation (here, three copies of one hill) is refused, though every record rule holds.
#[test]
fn a_committed_pack_whose_art_breaks_e6_is_refused() {
    use std::borrow::Cow;
    let f = fresh("assets-art");
    let copies = Generator { id: "copies.hill", version: 1, draw: Draw::Params(copied_hill) };
    let theme = generators::Theme {
        id: Cow::Borrowed("copies"),
        slots: Cow::Owned(vec![generators::Slot {
            id: Cow::Borrowed(reference::SLOT),
            generator: copies,
            params: generators::Params::Built(reference_params),
            seeds: None,
        }]),
        seeds: [1, 3],
        palette: None,
        beside: Vec::new(),
        presets: None,
        vignette: None,
    };
    let out = packtool::out::Out::new(&f.path("target/pipeline"), None).unwrap();
    generators::write(&out, &theme, &generators::generate(&theme, None, &theme.default_seeds()).unwrap()).unwrap();
    let dir = generators::candidates_dir(out.path(), &theme);
    packtool::sheet::write(&packtool::sheet::build(&packtool::sheet::read(&dir).unwrap()).unwrap(), &theme.id, &out).unwrap();
    packtool::accept::generated(&f.repo, &theme, &dir, "target/pipeline/copies/sheet.svg", &[1, 2, 3], &f.pack, &crate::records::approval("owner")).unwrap();
    f.authored("pack.toml", "coordinator").unwrap();
    f.authored("palettes/parchment.toml", "coordinator").unwrap();
    let registry = Registry { generators: vec![copies], transforms: vec![PALETTE_PRINT] };
    f.derived(&registry).unwrap();
    ledger::build(&f.repo, &registry, &f.pack, None).unwrap();
    let s = assets::run(&f.repo, &registry, None).unwrap();
    assert!(s.refusal.is_empty(), "every record rule holds: {:#?}", s.refusal);
    assert!(!s.passed, "a pack of copies passes: {}", s.lines().join("\n"));
    assert!(s.notes.iter().any(|n| n.contains("test-records") && n.contains("refused")), "{:#?}", s.notes);
}
