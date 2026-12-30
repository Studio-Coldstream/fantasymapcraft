//! The records (R4 plan §3.3–3.5; E2, E3, E4 at `accept` and `build`; E1 for a built pack): a
//! pack built from approved outputs reads and rebuilds to the same bytes, and each refusal has a
//! fixture that breaks it, naming its cause. Each test works in a repository of its own under the
//! system's temporary folder: the committed `pipelines/policy.toml`, a pack folder with a
//! hand-written `pack.toml` and palette (our own, written for these tests), and the reference
//! generator's candidates and sheet.

use std::path::PathBuf;

use fantasymapcraft_base::Seed;
use fantasymapcraft_pack::{CalendarDate, PackId, Sha256};
use packtool::accept::{self, Approval, Derivation};
use packtool::generators::{self, Draw, Generator, REFERENCE, reference};
use packtool::ledger::{self, Base, Registry};
use packtool::out::Out;
use packtool::policy::{Policy, Repo};
use packtool::receipt::{self, Approvals, Source};
use packtool::rules::{Refusal, Rule};
use packtool::snapshot::Snapshot;
use packtool::transform::{PALETTE_PRINT, Transform};
use packtool::{Error, sheet};

pub(crate) const POLICY: &str = include_str!("../../../policy.toml");

pub(crate) const PACK_TOML: &str = "format = 1\nid = \"test-records\"\nversion = 1\nname = \"Records test pack\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\"]\n";

pub(crate) const PALETTE: &str = "id = \"parchment\"\nname = \"Parchment\"\nmode = \"world\"\n\n[roles]\npaper = \"#efe3c6\"\nground = \"#d8c49a\"\nshade = \"#b99c6a\"\nink = \"#3b2f22\"\nsea = \"#bfd0c6\"\n\n[print]\npaper = { grey = 255 }\nground = { grey = 255 }\nshade = { grey = 214 }\nink = { grey = 26 }\nsea = { grey = 255, pattern = \"water-lines\" }\n";

pub(crate) const SHEET: &str = "target/pipeline/reference/sheet.svg";
pub(crate) const HILL: &str = "symbols/hill.1.toml";
pub(crate) const PRINT: &str = "palettes/parchment-print.toml";

pub(crate) struct Fixture {
    pub(crate) base: PathBuf,
    pub(crate) repo: Repo,
    pub(crate) pack: PackId,
    pub(crate) candidates: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

impl Fixture {
    pub(crate) fn path(&self, rel: &str) -> PathBuf {
        rel.split('/').fold(self.base.clone(), |p, c| p.join(c))
    }

    pub(crate) fn pack_file(&self, rel: &str) -> PathBuf {
        self.path(&format!("packs/test-records/{rel}"))
    }

    pub(crate) fn edit(&self, rel: &str, f: impl FnOnce(String) -> String) {
        let path = self.path(rel);
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, f(text)).unwrap();
    }

    pub(crate) fn build(&self) -> Result<ledger::Assembly, Error> {
        ledger::build(&self.repo, &Registry::builtin(), &self.pack, None)
    }

    pub(crate) fn check(&self) -> ledger::PackCheck {
        ledger::check(&self.repo, &Registry::builtin(), &self.pack, None).unwrap()
    }

    pub(crate) fn approvals(&self) -> Approvals {
        let (approvals, refusals) = Approvals::read(&self.repo, &self.pack);
        assert!(refusals.is_empty(), "{refusals:#?}");
        approvals
    }

    /// Appends `text` to the pack's approvals file as it is.
    pub(crate) fn append_raw(&self, text: &str) {
        self.edit("pipelines/approvals/test-records.toml", |old| old + text);
    }

    pub(crate) fn generated(&self, cells: &[u32], by: &str) -> Result<accept::Accepted, Error> {
        accept::generated(&self.repo, &REFERENCE, &self.candidates, SHEET, cells, &self.pack, &approval(by))
    }

    pub(crate) fn authored(&self, file: &str, by: &str) -> Result<accept::Accepted, Error> {
        accept::authored(&self.repo, &self.pack, file, 7, "Written by hand for packtool's record tests", &approval(by))
    }

    pub(crate) fn derived(&self, registry: &Registry) -> Result<accept::Accepted, Error> {
        let inputs = vec!["palettes/parchment.toml".to_owned()];
        accept::derived(&self.repo, registry, &self.pack, Derivation { file: PRINT, transform: PALETTE_PRINT.id, inputs: &inputs }, 7, &approval("coordinator"))
    }
}

pub(crate) fn approval(by: &str) -> Approval {
    Approval {
        by: by.to_owned(),
        on: CalendarDate::parse("2026-11-27").unwrap(),
        source: Source { commit: "0123456789abcdef0123456789abcdef01234567".into(), digest: Sha256::of(b"the drawing code") },
        authors: Vec::new(),
        anchor: false,
    }
}

/// A repository with the pack's hand-written files and the reference candidates for seeds 1 to 3
/// drawn on their sheet, nothing approved.
fn drawn(test: &str) -> Fixture {
    let base = std::env::temp_dir().join(format!("packtool-records-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let pack_dir = base.join("packs").join("test-records");
    std::fs::create_dir_all(pack_dir.join("palettes")).unwrap();
    std::fs::create_dir_all(base.join("pipelines")).unwrap();
    std::fs::write(base.join("pipelines").join("policy.toml"), POLICY).unwrap();
    std::fs::write(pack_dir.join("pack.toml"), PACK_TOML).unwrap();
    std::fs::write(pack_dir.join("palettes").join("parchment.toml"), PALETTE).unwrap();
    let out = Out::new(&base.join("target").join("pipeline"), None).unwrap();
    let candidates = generators::generate(&REFERENCE, None, &[Seed(1), Seed(2), Seed(3)]).unwrap();
    generators::write(&out, &REFERENCE, &candidates).unwrap();
    let dir = generators::candidates_dir(out.path(), &REFERENCE);
    sheet::write(&sheet::build(&sheet::read(&dir).unwrap()).unwrap(), &REFERENCE.id, &out).unwrap();
    let repo = Repo::open(&base).unwrap();
    Fixture { base, repo, pack: PackId::new("test-records").unwrap(), candidates: dir }
}

/// [`drawn`], from files drawn once for all tests of this binary; each test has a folder of its own to change.
pub(crate) fn fresh(test: &str) -> Fixture {
    type Files = Vec<(PathBuf, Vec<u8>)>;
    fn files(root: &std::path::Path, at: &std::path::Path, into: &mut Files) {
        for entry in std::fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files(root, &path, into);
            } else {
                into.push((path.strip_prefix(root).unwrap().to_path_buf(), std::fs::read(path).unwrap()));
            }
        }
    }
    static TEMPLATE: std::sync::OnceLock<Files> = std::sync::OnceLock::new();
    let template = TEMPLATE.get_or_init(|| {
        let fixture = drawn("template");
        let mut bytes = Vec::new();
        files(&fixture.base, &fixture.base, &mut bytes);
        bytes
    });
    let base = std::env::temp_dir().join(format!("packtool-records-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    for (relative, bytes) in template {
        let path = base.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    let repo = Repo::open(&base).unwrap();
    // As [`drawn`] has it: the folder as the system spells it, which on Windows is not how it was joined.
    let out = Out::new(&base.join("target").join("pipeline"), None).unwrap();
    let candidates = generators::candidates_dir(out.path(), &REFERENCE);
    Fixture { base, repo, pack: PackId::new("test-records").unwrap(), candidates }
}

/// [`fresh`], with every file approved (three hills from the sheet by the owner, the hand-written
/// files and the derived print palette by the coordinator) and the pack built.
pub(crate) fn approved(test: &str) -> Fixture {
    approve(fresh(test))
}

fn approve(f: Fixture) -> Fixture {
    f.generated(&[1, 2, 3], "owner").unwrap();
    f.authored("pack.toml", "coordinator").unwrap();
    f.authored("palettes/parchment.toml", "coordinator").unwrap();
    f.derived(&Registry::builtin()).unwrap();
    f.build().unwrap();
    f
}

pub(crate) fn refusals(result: Result<impl std::fmt::Debug, Error>) -> Vec<Refusal> {
    match result {
        Err(Error::Refused { refusals, .. }) => refusals,
        other => panic!("expected a refusal by the record rules, got {other:?}"),
    }
}

/// Every refusal is by `rule` and about `subject` (in part), and there is one.
fn only(refusals: &[Refusal], rule: Rule, subject: &str) {
    assert!(!refusals.is_empty(), "nothing was refused");
    for r in refusals {
        assert!(r.rule == rule && r.subject.contains(subject), "expected only rule {} about {subject}, got: {r}", rule.number());
    }
}

pub(crate) fn has(refusals: &[Refusal], rule: Rule, subject: &str) -> bool {
    refusals.iter().any(|r| r.rule == rule && r.subject.contains(subject))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The content hash of the pack [`approved`] builds: its files and the ledger `build` writes for
/// them. Byte identity across targets is the property itself (R4 plan §1, E1), so this names an
/// exact value; it changes with what the reference generator draws, the fixture files, or how
/// records are written.
const EXPECTED: &str = "e15cac1ec634fd0bf84265c1ca5fe567875a29c3259501db20703672f3683db7";

#[test]
fn the_reference_pack_matches_the_one_expected_digest() {
    let f = approved("digest");
    let key = f.build().unwrap().key.unwrap();
    assert_eq!(hex(&key.content_hash), EXPECTED, "the built pack's bytes changed: on another target, or without the change saying so");
}

#[test]
fn the_same_inputs_build_the_same_pack_and_it_checks() {
    // The other's candidates and sheet are drawn again, not copied: the same seeds must draw the same.
    let (a, b) = (approved("same-a"), approve(drawn("same-b")));
    let (first, again, other) = (a.build().unwrap(), a.build().unwrap(), b.build().unwrap());
    assert_eq!(first.ledger_bytes, again.ledger_bytes, "a second build changed the ledger");
    assert_eq!(first.key, other.key, "the same inputs in another folder built another pack");
    assert_eq!(std::fs::read(a.pack_file("ledger.toml")).unwrap(), other.ledger_bytes);
    let checked = a.check();
    assert!(checked.passed(), "{:#?}", checked.lines());
    assert!(first.not_run.iter().any(|(rule, _)| *rule == Rule::AppendOnly), "rule 1 against a base did not run, and must say so");
    // An approved change is a new pack.
    a.edit("packs/test-records/pack.toml", |t| t.replace("Records test pack", "Records test pack, renamed"));
    a.authored("pack.toml", "coordinator").unwrap();
    assert_ne!(a.build().unwrap().key, first.key, "a new approved revision built the same pack");
}

#[test]
fn a_changed_asset_keeping_its_approval_is_refused() {
    let f = approved("asset");
    f.edit(&format!("packs/test-records/{HILL}"), |t| t + "# touched\n");
    only(&refusals(f.build()), Rule::Binding, HILL);
    // The ledger and its hash brought up to date too, the receipt kept: still not approved.
    let sha = Sha256::of(&std::fs::read(f.pack_file(HILL)).unwrap()).to_string();
    let old = f.approvals().newest(HILL).unwrap().output_sha256.to_string();
    f.edit("packs/test-records/ledger.toml", |t| t.replace(&old, &sha));
    let checked = f.check();
    assert!(!checked.passed());
    let found = &checked.assembly.refusals;
    assert!(has(found, Rule::Binding, HILL), "{found:#?}");
    assert!(found.iter().all(|r| r.subject.contains(HILL)), "{found:#?}");
}

pub(crate) fn bolder(params: &toml::Table, seed: Seed) -> Result<fantasymapcraft_pack::Symbol, Error> {
    let mut p: reference::Params = toml::Value::Table(params.clone()).try_into().unwrap();
    p.hand.weight *= 1.5;
    reference::generate(&p, seed)
}

fn renamed(output: &str, inputs: &[(&str, &[u8])]) -> Result<Vec<u8>, Error> {
    let made = (PALETTE_PRINT.run)(output, inputs)?;
    Ok(String::from_utf8(made).unwrap().replace("Parchment print", "Parchment in print").into_bytes())
}

pub(crate) fn registry(generator: Generator, transform: Transform) -> Registry {
    Registry { generators: vec![generator], transforms: vec![transform] }
}

#[test]
fn code_that_now_draws_otherwise_needs_a_new_version_and_approval() {
    let f = approved("code");
    let same = Generator { id: reference::ID, version: reference::VERSION, draw: Draw::Params(bolder) };
    let found = refusals(ledger::build(&f.repo, &registry(same, PALETTE_PRINT), &f.pack, None));
    only(&found, Rule::Rebuild, "symbols/hill.");
    assert_eq!(found.len(), 3, "each hill draws otherwise: {found:#?}");
    let bumped = Generator { version: reference::VERSION + 1, ..same };
    only(&refusals(ledger::build(&f.repo, &registry(bumped, PALETTE_PRINT), &f.pack, None)), Rule::Rebuild, "symbols/hill.");
    let original = REFERENCE.slots[0].generator;
    let changed = Transform { run: renamed, ..PALETTE_PRINT };
    only(&refusals(ledger::build(&f.repo, &registry(original, changed), &f.pack, None)), Rule::Rebuild, PRINT);
    let newer = Transform { version: 2, ..PALETTE_PRINT };
    only(&refusals(ledger::build(&f.repo, &registry(original, newer), &f.pack, None)), Rule::Rebuild, PRINT);
}

#[test]
fn an_edited_authored_file_needs_a_new_revision_and_receipt() {
    let f = approved("authored");
    f.edit("packs/test-records/pack.toml", |t| t.replace("Records test pack", "Records test pack, renamed"));
    only(&refusals(f.build()), Rule::Binding, "pack.toml");
    f.authored("pack.toml", "coordinator").unwrap();
    f.build().unwrap();
    assert_eq!(f.approvals().newest("pack.toml").unwrap().revision.get(), 2);
}

#[test]
fn a_derived_file_whose_input_changed_needs_a_new_receipt() {
    let f = approved("derived");
    f.edit("packs/test-records/palettes/parchment.toml", |t| t.replace("ink = { grey = 26 }", "ink = { grey = 27 }"));
    f.authored("palettes/parchment.toml", "coordinator").unwrap();
    // The palette is approved again; the print palette made from the old one is not.
    only(&refusals(f.build()), Rule::Binding, PRINT);
    f.derived(&Registry::builtin()).unwrap();
    f.build().unwrap();
}

#[test]
fn one_identity_names_one_output_and_revisions_have_no_gap() {
    let f = approved("progression");
    let approvals = f.approvals();
    let first = approvals.receipts[0].clone();
    let mut copy = first.clone();
    copy.id = std::num::NonZeroU64::new(approvals.next_id()).unwrap();
    copy.asset = "symbols/hill.9.toml".into();
    copy.output_sha256 = Sha256::of(b"other bytes");
    let bytes = approvals.appended(&[copy]).unwrap();
    std::fs::write(f.path("pipelines/approvals/test-records.toml"), &bytes).unwrap();
    only(&refusals(f.build()), Rule::Progression, "hill.9");
    // And at `accept`: the approvals break a rule, so nothing more is appended to them.
    assert!(matches!(f.authored("pack.toml", "coordinator"), Err(Error::Refused { .. })));
    let f = approved("gap");
    let mut gap = f.approvals().newest("pack.toml").unwrap().clone();
    gap.id = std::num::NonZeroU64::new(f.approvals().next_id()).unwrap();
    gap.revision = std::num::NonZeroU32::new(3).unwrap();
    gap.output_sha256 = Sha256::of(b"revision three");
    f.append_raw(&gap.to_text().unwrap());
    let found = refusals(f.build());
    assert!(has(&found, Rule::Progression, "pack.toml"), "{found:#?}");
    assert!(found.iter().all(|r| r.subject.contains("pack.toml")), "{found:#?}");
}

#[test]
fn accept_refuses_a_stale_sheet_or_candidate_and_bytes_already_approved() {
    let f = fresh("stale");
    // New candidates, the old sheet: the reviewer did not see these.
    let out = Out::new(&f.base.join("target").join("pipeline"), None).unwrap();
    let more = generators::generate(&REFERENCE, None, &[Seed(1), Seed(2), Seed(4)]).unwrap();
    generators::write(&out, &REFERENCE, &more).unwrap();
    only(&refusals(f.generated(&[1], "owner")), Rule::Binding, SHEET);
    assert!(!f.path("pipelines/approvals").exists(), "a refused accept wrote something");
    let f = approved("again");
    only(&refusals(f.authored("pack.toml", "coordinator")), Rule::Progression, "pack.toml");
    only(&refusals(f.generated(&[2], "owner")), Rule::Progression, "hill.2");
}

#[test]
fn an_entry_of_unknown_origin_is_refused() {
    let f = approved("origin");
    let receipt = f.approvals().newest("pack.toml").unwrap().to_text().unwrap();
    for (from, to) in [("kind = \"authored\"", "kind = \"ai_generated\""), ("method = ", "prompt = \"a hill\"\nmethod = ")] {
        f.append_raw(&receipt.replace(from, to));
        only(&refusals(f.build()), Rule::Origin, "test-records.toml");
        f.edit("pipelines/approvals/test-records.toml", |t| t.replace(&receipt.replace(from, to), ""));
    }
    f.build().unwrap();
    let cases = [("kind = \"authored\"\n", ""), ("kind = \"authored\"", "kind = \"imported\""), ("method = ", "model = \"any\"\nmethod = ")];
    for (from, to) in cases {
        let ledger = std::fs::read_to_string(f.pack_file("ledger.toml")).unwrap();
        std::fs::write(f.pack_file("ledger.toml"), ledger.replacen(from, to, 1)).unwrap();
        let checked = f.check();
        only(&checked.assembly.refusals, Rule::Origin, "ledger.toml");
        std::fs::write(f.pack_file("ledger.toml"), ledger).unwrap();
    }
    let snapshot = Snapshot::of(&REFERENCE.slots[0]).unwrap().to_bytes().unwrap();
    let named = String::from_utf8(snapshot).unwrap().replace("[params]\n", "[params]\nmodel_name = \"any\"\n");
    assert!(matches!(Snapshot::read(named.as_bytes()), Err(Error::Snapshot(why)) if why.contains("rule 5")));
}

#[test]
fn every_pack_file_has_one_entry_with_its_hash_and_an_allowed_licence() {
    let f = approved("coverage");
    let ledger = std::fs::read_to_string(f.pack_file("ledger.toml")).unwrap();
    let entry = |path: &str| {
        let start = ledger.find(&format!("[[entry]]\npath = \"{path}\"")).unwrap();
        let end = ledger[start + 1..].find("[[entry]]").map_or(ledger.len(), |e| start + 1 + e);
        ledger[start..end].to_owned()
    };
    let hill = entry(HILL);
    let sha = f.approvals().newest(HILL).unwrap().output_sha256.to_string();
    let edits = [
        ("no entry", ledger.replace(&hill, "")),
        ("an entry without its file", ledger.replace(&hill, &(hill.clone() + &hill.replace("hill.1", "hill.0")))),
        ("listed twice", ledger.replace(&hill, &(hill.clone() + &hill))),
        ("another hash", ledger.replace(&hill, &hill.replace(&sha, &Sha256::of(b"other bytes").to_string()))),
        ("a licence not allowed", ledger.replace(&hill, &hill.replace("CC0-1.0", "MIT"))),
    ];
    for (what, text) in edits {
        assert_ne!(text, ledger, "{what}: the fixture edit did nothing");
        std::fs::write(f.pack_file("ledger.toml"), &text).unwrap();
        let found = f.check().assembly.refusals;
        only(&found, Rule::Coverage, "hill.");
    }
    std::fs::write(f.pack_file("ledger.toml"), &ledger).unwrap();
    // A file without a receipt has no entry to give.
    std::fs::write(f.pack_file("palettes/extra.toml"), PALETTE.replace("\"parchment\"", "\"extra\"")).unwrap();
    only(&refusals(f.build()), Rule::Binding, "palettes/extra.toml");
}

#[test]
fn inputs_outside_the_input_roots_are_refused() {
    let f = fresh("inputs");
    std::fs::create_dir_all(f.path("plan")).unwrap();
    std::fs::copy(f.path(SHEET), f.path("plan/sheet.svg")).unwrap();
    only(&refusals(accept::generated(&f.repo, &REFERENCE, &f.candidates, "plan/sheet.svg", &[1], &f.pack, &approval("owner"))), Rule::Inputs, "plan/sheet.svg");
    assert!(f.repo.argument(&f.path("target/pipeline/../../plan/sheet.svg")).is_err(), "`..` was followed");
    for file in ["../pack.toml", "/etc/passwd", "palettes\\\\parchment.toml"] {
        only(&refusals(f.authored(file, "coordinator")), Rule::Inputs, file);
    }
    let policy = POLICY.replace("\"packs\",", "\"packs\",\n    \"plan/observations\",");
    assert!(Policy::read(policy.as_bytes()).is_err(), "plan/ was accepted as an input root");
}

#[cfg(unix)]
#[test]
fn a_link_in_a_pack_is_refused_before_anything_is_read() {
    let f = approved("link");
    std::os::unix::fs::symlink(f.path("pipelines/policy.toml"), f.pack_file("palettes/linked.toml")).unwrap();
    only(&refusals(f.build()), Rule::Inputs, "palettes/linked.toml");
    // Nothing else ran, and the report says so rather than that it held.
    let checked = f.check();
    only(&checked.assembly.refusals, Rule::Inputs, "palettes/linked.toml");
    assert!(checked.art.is_none() && !checked.passed());
    assert_eq!(checked.assembly.not_run.len(), Rule::ALL.len() - 1, "{:#?}", checked.assembly.not_run);
    // A sheet reached through a link is refused, not followed.
    std::os::unix::fs::symlink(f.path("target/pipeline/reference"), f.path("target/pipeline/linked")).unwrap();
    // From the repository's real path, so it is refused for the link and not as outside it.
    let linked = f.repo.root().join("target").join("pipeline").join("linked").join("sheet.svg");
    let refused = f.repo.argument(&linked).unwrap_err();
    assert!(refused.rule == Rule::Inputs && refused.detail.contains("symbolic link"), "{refused}");
}

#[test]
fn a_receipt_is_held_to_its_kinds_schema() {
    let f = approved("schema");
    let approvals = f.approvals();
    let generated = approvals.newest(HILL).unwrap().clone();
    let authored = approvals.newest("pack.toml").unwrap().clone();
    let derived = approvals.newest(PRINT).unwrap().clone();
    let with = |r: &receipt::Receipt, edit: fn(&mut receipt::Receipt)| {
        let mut r = r.clone();
        r.id = std::num::NonZeroU64::MIN;
        edit(&mut r);
        r
    };
    let cases: [(&str, receipt::Receipt, Rule); 11] = [
        ("generated art approved by pull request", with(&generated, |r| r.evidence.pr = std::num::NonZeroU32::new(1)), Rule::Visible),
        ("an anchor without its sheet", with(&authored, |r| r.anchor = true), Rule::Visible),
        ("a source commit that is not one", with(&generated, |r| r.source.commit = "HEAD".into()), Rule::Visible),
        ("a licence the policy does not allow", with(&generated, |r| r.licence = "MIT".into()), Rule::Coverage),
        ("no authors", with(&generated, |r| r.authors.clear()), Rule::Coverage),
        ("a method on generated art", with(&generated, |r| r.method = Some("by hand".into())), Rule::Coverage),
        ("an authored file without its method", with(&authored, |r| r.method = None), Rule::Coverage),
        ("the ledger approved", with(&authored, |r| r.asset = "ledger.toml".into()), Rule::Coverage),
        (
            "a seed TOML cannot hold",
            with(&generated, |r| {
                if let receipt::Identity::Generated { seed, .. } = &mut r.identity {
                    *seed = u64::MAX
                }
            }),
            Rule::Readable,
        ),
        (
            "a derived file its own input",
            with(&derived, |r| {
                if let receipt::Identity::Derived { inputs, .. } = &mut r.identity {
                    inputs[0].path = Some(PRINT.into())
                }
            }),
            Rule::Coverage,
        ),
        ("a first receipt numbered 2", with(&authored, |r| r.id = std::num::NonZeroU64::new(2).unwrap()), Rule::Progression),
    ];
    let policy = f.repo.policy();
    assert!(receipt::check(&[with(&generated, |_| {})], policy, "f").is_empty(), "the unedited receipt is refused");
    for (what, r, rule) in cases {
        let found = receipt::check(&[r], policy, "f");
        assert!(!found.is_empty() && found.iter().all(|x| x.rule == rule), "{what}: {found:#?}");
    }
}

#[test]
fn a_missing_snapshot_or_generator_cannot_rebuild_its_art() {
    let f = approved("missing");
    let none = Registry { generators: Vec::new(), transforms: vec![PALETTE_PRINT] };
    let found = refusals(ledger::build(&f.repo, &none, &f.pack, None));
    only(&found, Rule::Rebuild, "symbols/hill.");
    let receipt::Identity::Generated { params_sha256, .. } = f.approvals().newest(HILL).unwrap().identity.clone() else { panic!("a hill's receipt") };
    std::fs::remove_file(f.path(&Snapshot::path(&params_sha256))).unwrap();
    only(&refusals(f.build()), Rule::Rebuild, "symbols/hill.");
}

#[test]
fn approvals_name_a_reviewer_and_an_owners_name_a_sheet() {
    let f = fresh("visible");
    only(&refusals(f.authored("pack.toml", "owner")), Rule::Visible, "pack.toml");
    only(&refusals(f.authored("pack.toml", "someone")), Rule::Visible, "pack.toml");
    f.generated(&[1], "owner").unwrap();
    // The sheet it names, gone.
    let sheet = f.approvals().receipts[0].evidence.sheet_sha256.unwrap();
    std::fs::remove_file(f.path(&format!("pipelines/approvals/sheets/{sheet}.svg"))).unwrap();
    let found = ledger::assemble(&f.repo, &Registry::builtin(), &f.pack, None).unwrap().refusals;
    assert!(has(&found, Rule::Visible, HILL), "{found:#?}");
}

#[test]
fn with_a_base_a_changed_or_removed_record_is_refused_and_new_receipts_are_listed() {
    let f = approved("base");
    let read = |rel: &str| std::fs::read(f.path(rel)).unwrap();
    let snapshot = f.approvals().receipts.iter().find_map(|r| match &r.identity {
        receipt::Identity::Generated { params_sha256, .. } => Some(Snapshot::path(params_sha256)),
        _ => None,
    });
    let snapshot = snapshot.unwrap();
    let base = Base {
        rev: "base".into(),
        approvals: Some(read("pipelines/approvals/test-records.toml")),
        records: vec![(snapshot.clone(), read(&snapshot))],
        versions: None,
    };
    f.edit("packs/test-records/pack.toml", |t| t + "# revised\n");
    f.authored("pack.toml", "coordinator").unwrap();
    let built = ledger::build(&f.repo, &Registry::builtin(), &f.pack, Some(&base)).unwrap();
    assert_eq!(built.new_receipts.len(), 1, "{:#?}", built.new_receipts);
    assert!(!built.not_run.iter().any(|(rule, _)| *rule == Rule::AppendOnly), "rule 1 ran, against the base");
    // An approval rewritten in place, and a snapshot removed.
    f.edit("pipelines/approvals/test-records.toml", |t| t.replacen("2026-11-27", "2026-11-26", 1));
    let found = ledger::assemble(&f.repo, &Registry::builtin(), &f.pack, Some(&base)).unwrap().refusals;
    only(&found, Rule::AppendOnly, "test-records.toml");
    std::fs::remove_file(f.path(&snapshot)).unwrap();
    let found = ledger::assemble(&f.repo, &Registry::builtin(), &f.pack, Some(&base)).unwrap().refusals;
    assert!(has(&found, Rule::AppendOnly, &snapshot), "{found:#?}");
}

#[test]
fn a_record_not_named_by_its_hash_is_refused() {
    let f = approved("names");
    let receipt = &f.approvals().receipts[0];
    let receipt::Identity::Generated { params_sha256, .. } = &receipt.identity else { panic!("the first receipt is a hill's") };
    f.edit(&Snapshot::path(params_sha256), |t| t.replace("base_y = 11264", "base_y = 11265"));
    let found = refusals(f.build());
    assert!(has(&found, Rule::AppendOnly, &Snapshot::path(params_sha256)), "{found:#?}");
    std::fs::write(f.path("pipelines/snapshots/notes.toml"), "a = 1\n").unwrap();
    assert!(has(&refusals(f.build()), Rule::AppendOnly, "notes.toml"));
    // A records folder that cannot be listed is refused, not passed over as holding.
    let f = approved("unlisted");
    std::fs::rename(f.path(receipt::SHEETS_DIR), f.path("pipelines/approvals/moved")).unwrap();
    std::fs::write(f.path(receipt::SHEETS_DIR), "not a folder\n").unwrap();
    let found = ledger::assemble(&f.repo, &Registry::builtin(), &f.pack, None).unwrap().refusals;
    assert!(found.iter().any(|r| r.rule == Rule::AppendOnly && r.subject == receipt::SHEETS_DIR), "{found:#?}");
}

#[test]
fn an_approved_file_pack_cannot_read_is_refused() {
    let f = approved("readable");
    // A look, so it is of a kind its path may have (an authored file under symbols/ is refused
    // before `pack` reads it).
    std::fs::create_dir_all(f.pack_file("looks")).unwrap();
    std::fs::write(f.pack_file("looks/broken.toml"), "id = \"broken\"\n").unwrap();
    f.authored("looks/broken.toml", "coordinator").unwrap();
    only(&refusals(f.build()), Rule::Readable, "packs/test-records");
}

#[test]
fn hostile_records_are_refused_before_work() {
    let f = approved("hostile");
    let file = "pipelines/approvals/test-records.toml";
    let kept = std::fs::read(f.path(file)).unwrap();
    let huge = vec![b'#'; receipt::MAX_APPROVALS_BYTES as usize + 1];
    // Deeper than the scan allows, shallower than the TOML reader refuses on its own.
    let nested = format!("x = {}1{}\n", "[".repeat(40), "]".repeat(40));
    let many = "[[receipt]]\n".repeat(receipt::MAX_RECEIPTS + 1);
    let cases = [
        ("past its size", huge, "more than"),
        ("nested", nested.into_bytes(), "nested more than"),
        ("too many", many.into_bytes(), "receipts, more than"),
        ("not UTF-8", vec![0xff, 0xfe], "not UTF-8"),
    ];
    for (what, bytes, why) in cases {
        std::fs::write(f.path(file), &bytes).unwrap();
        let found = refusals(f.build());
        only(&found, Rule::Readable, "test-records.toml");
        assert!(found.iter().any(|r| r.detail.contains(why)), "{what}: refused, but not for its own cause: {found:#?}");
    }
    std::fs::write(f.path(file), kept).unwrap();
    // The same parameters in another spelling: a number written otherwise, keys out of order.
    let snapshot = String::from_utf8(Snapshot::of(&REFERENCE.slots[0]).unwrap().to_bytes().unwrap()).unwrap();
    let mut lines: Vec<&str> = snapshot.split_inclusive('\n').collect();
    lines.swap(0, 1);
    for respelled in [snapshot.replace("step = 128.0", "step = 1.28e2"), lines.concat()] {
        assert_ne!(respelled, snapshot, "the fixture edit did nothing");
        let same: toml::Table = toml::from_str(&respelled).unwrap();
        assert_eq!(same, toml::from_str::<toml::Table>(&snapshot).unwrap(), "the edit changed the parameters, not only their spelling");
        assert!(matches!(Snapshot::read(respelled.as_bytes()), Err(Error::Snapshot(why)) if why.contains("one spelling")), "{respelled}");
    }
    // Parameters out of range are refused before the generator draws.
    for (from, to) in [("size = [16384, 12288]", "size = [16384, 9223372036854775807]"), ("lean = 0.3", "lean = nan"), ("step = 128.0", "step = 0.0")] {
        assert!(snapshot.contains(from), "{from}");
        let s = Snapshot::read(snapshot.replace(from, to).as_bytes());
        let drawn = s.and_then(|s| REFERENCE.slots[0].generator.run(&s.params, Seed(1)));
        assert!(matches!(drawn, Err(Error::Snapshot(_))), "{to}: {drawn:?}");
    }
}

#[test]
fn a_paths_kind_is_fixed_and_fits_the_kind_table() {
    let f = approved("kinds");
    // Generated art drawn over and approved again as written by hand: `authored` is not a kind
    // symbols/ may have, and the path was first approved as `generated`.
    f.edit(&format!("packs/test-records/{HILL}"), |t| t + "# drawn over by hand\n");
    let found = refusals(f.authored(HILL, "coordinator"));
    assert!(has(&found, Rule::Origin, HILL) && has(&found, Rule::Progression, HILL), "{found:#?}");
    assert!(found.iter().all(|r| r.subject.contains(HILL)), "{found:#?}");
    // The same receipt written into the approvals by hand is refused at build.
    let mut by_hand = f.approvals().newest("pack.toml").unwrap().clone();
    by_hand.id = std::num::NonZeroU64::new(f.approvals().next_id()).unwrap();
    by_hand.asset = HILL.into();
    by_hand.revision = std::num::NonZeroU32::new(2).unwrap();
    by_hand.output_sha256 = Sha256::of(&std::fs::read(f.pack_file(HILL)).unwrap());
    f.append_raw(&by_hand.to_text().unwrap());
    let found = refusals(f.build());
    assert!(has(&found, Rule::Origin, HILL) && has(&found, Rule::Progression, HILL), "{found:#?}");
    // A path in no row of the table has no kind.
    let f = approved("kinds-table");
    std::fs::create_dir_all(f.pack_file("notes")).unwrap();
    std::fs::write(f.pack_file("notes/todo.toml"), "a = 1\n").unwrap();
    only(&refusals(f.authored("notes/todo.toml", "coordinator")), Rule::Origin, "notes/todo.toml");
    // Where two kinds fit (a palette), a path keeps the one it was first approved as.
    std::fs::write(f.pack_file("palettes/other.toml"), PALETTE.replace("\"parchment\"", "\"other\"")).unwrap();
    f.authored("palettes/other.toml", "coordinator").unwrap();
    let inputs = vec!["palettes/parchment.toml".to_owned()];
    let made = Derivation { file: "palettes/other.toml", transform: PALETTE_PRINT.id, inputs: &inputs };
    let found = refusals(accept::derived(&f.repo, &Registry::builtin(), &f.pack, made, 7, &approval("coordinator")));
    only(&found, Rule::Progression, "palettes/other.toml");
}

#[test]
fn a_receipt_edited_in_place_with_its_file_and_code_is_refused_against_a_base() {
    let f = approved("in-place");
    let file = "pipelines/approvals/test-records.toml";
    let base = Base { rev: "base".into(), approvals: Some(std::fs::read(f.path(file)).unwrap()), records: Vec::new(), versions: None };
    // The generator now draws a bolder line at the same VERSION, each hill is replaced by its new
    // drawing, and each receipt's approved hash is edited in place to match.
    let drawn = Generator { id: reference::ID, version: reference::VERSION, draw: Draw::Params(bolder) };
    for r in f.approvals().receipts {
        let receipt::Identity::Generated { seed, params_sha256, .. } = r.identity else { continue };
        let snapshot = Snapshot::read(&std::fs::read(f.path(&Snapshot::path(&params_sha256))).unwrap()).unwrap();
        let symbol = drawn.run(&snapshot.params, Seed(seed)).unwrap();
        let bytes = generators::Candidate { slot: String::new(), generator: drawn.id, version: drawn.version, seed: Seed(seed), symbol }.to_bytes().unwrap();
        assert_ne!(Sha256::of(&bytes), r.output_sha256, "the bolder generator drew the same bytes");
        std::fs::write(f.pack_file(&r.asset), &bytes).unwrap();
        f.edit(file, |t| t.replace(&r.output_sha256.to_string(), &Sha256::of(&bytes).to_string()));
    }
    let registry = registry(drawn, PALETTE_PRINT);
    // Without a base nothing else can tell: each file is its receipt's bytes and rebuilds to them.
    let built = ledger::build(&f.repo, &registry, &f.pack, None).unwrap();
    assert!(built.not_run.iter().any(|(rule, _)| *rule == Rule::AppendOnly), "rule 1 did not run, and must say so");
    // Against the base, the receipts are seen to have changed.
    only(&refusals(ledger::build(&f.repo, &registry, &f.pack, Some(&base))), Rule::AppendOnly, "test-records.toml");
}

/// `git` in the fixture's repository, as a test's own user, without hooks or signing.
#[cfg(unix)]
fn git(f: &Fixture, args: &[&str]) {
    let quiet = ["-c", "user.name=packtool tests", "-c", "user.email=tests@example.invalid", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"];
    let mut cmd = std::process::Command::new("git");
    cmd.arg("-C").arg(f.repo.root()).args(quiet).args(args);
    // Not the repository of whoever runs the tests (a hook's `GIT_DIR`, say).
    for var in
        ["GIT_DIR", "GIT_INDEX_FILE", "GIT_WORK_TREE", "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_COMMON_DIR", "GIT_CEILING_DIRECTORIES"]
    {
        cmd.env_remove(var);
    }
    let status = cmd.status().unwrap();
    assert!(status.success(), "git {args:?}");
}

// Linux only, as the link test is Unix only: the tests run on Wine and the Windows box too, where
// git may be missing.
#[cfg(target_os = "linux")]
#[test]
fn a_base_from_git_is_its_commit_and_check_takes_head_in_a_checkout() {
    let f = approved("git");
    assert!(Base::head(&f.repo, &f.pack).unwrap().is_none(), "outside a git checkout there is no base");
    git(&f, &["init", "-q"]);
    assert!(Base::head(&f.repo, &f.pack).unwrap().is_none(), "with no commit yet there is no base");
    git(&f, &["add", "-A"]);
    git(&f, &["commit", "-q", "-m", "records"]);
    let file = "pipelines/approvals/test-records.toml";
    let head = Base::head(&f.repo, &f.pack).unwrap().unwrap();
    assert_eq!(head.approvals.as_deref(), Some(std::fs::read(f.path(file)).unwrap().as_slice()));
    assert!(!head.records.is_empty(), "the snapshots and sheets at HEAD were not read");
    assert!(head.records.iter().all(|(path, bytes)| std::fs::read(f.path(path)).unwrap() == *bytes), "a record read from HEAD is not the one committed");
    let checked = ledger::check(&f.repo, &Registry::builtin(), &f.pack, Some(&head)).unwrap();
    assert!(checked.passed(), "{:#?}", checked.lines());
    assert!(
        checked.lines().iter().any(|l| l.contains("rule 1 ran against HEAD (") && l.contains("since that commit")),
        "the base is not named: {:#?}",
        checked.lines()
    );
    // A receipt edited in place and not yet committed is refused against HEAD.
    f.edit(file, |t| t.replacen("2026-11-27", "2026-11-26", 1));
    let head = Base::head(&f.repo, &f.pack).unwrap().unwrap();
    let found = ledger::check(&f.repo, &Registry::builtin(), &f.pack, Some(&head)).unwrap().assembly.refusals;
    assert!(has(&found, Rule::AppendOnly, "test-records.toml"), "{found:#?}");
    // A revision that names no commit is said to; reflog and upstream forms are refused.
    let named = |rev: &str| Base::from_git(&f.repo, rev, &f.pack).map(|_| ()).unwrap_err().to_string();
    assert!(named("nosuch").contains("no commit `nosuch`"), "{}", named("nosuch"));
    for rev in ["HEAD@{1}", "@{u}"] {
        assert!(named(rev).contains("not a revision"), "{rev}: {}", named(rev));
    }
}

#[cfg(unix)]
#[test]
fn accept_reads_every_candidate_on_its_sheet_through_the_input_checks() {
    let f = fresh("linked-candidate");
    // The last candidate, not accepted below, replaced by a link to its own bytes: the sheet it
    // draws is unchanged.
    let slot = std::fs::read_dir(&f.candidates).unwrap().next().unwrap().unwrap().path();
    let mut files: Vec<PathBuf> = std::fs::read_dir(&slot).unwrap().map(|e| e.unwrap().path()).collect();
    files.sort();
    let last = files.last().unwrap();
    let elsewhere = f.repo.root().join("target").join("pipeline").join("elsewhere.toml");
    std::fs::rename(last, &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, last).unwrap();
    only(&refusals(f.generated(&[1], "owner")), Rule::Inputs, "candidates/");
    assert!(!f.path("pipelines/approvals").exists(), "a refused accept wrote something");
}

#[test]
fn a_file_written_by_hand_has_lf_line_endings_and_names_no_model() {
    let f = approved("by-hand");
    // Saved with CR LF line endings: a fresh checkout would not have the approved bytes.
    std::fs::write(f.pack_file("palettes/crlf.toml"), PALETTE.replace("\"parchment\"", "\"crlf\"").replace('\n', "\r\n")).unwrap();
    only(&refusals(f.authored("palettes/crlf.toml", "coordinator")), Rule::Binding, "palettes/crlf.toml");
    std::fs::remove_file(f.pack_file("palettes/crlf.toml")).unwrap();
    // A key naming an image model's input: refused at accept and, approved by a receipt written
    // by hand, at build.
    let prompted = PALETTE.replace("\"parchment\"", "\"prompted\"").replace("[roles]\n", "prompt = \"a parchment palette\"\n\n[roles]\n");
    std::fs::write(f.pack_file("palettes/prompted.toml"), &prompted).unwrap();
    only(&refusals(f.authored("palettes/prompted.toml", "coordinator")), Rule::Origin, "palettes/prompted.toml");
    let mut by_hand = f.approvals().newest("palettes/parchment.toml").unwrap().clone();
    by_hand.id = std::num::NonZeroU64::new(f.approvals().next_id()).unwrap();
    by_hand.asset = "palettes/prompted.toml".into();
    by_hand.output_sha256 = Sha256::of(prompted.as_bytes());
    f.append_raw(&by_hand.to_text().unwrap());
    only(&refusals(f.build()), Rule::Origin, "palettes/prompted.toml");
}

#[test]
fn a_staged_approvals_file_an_interrupted_accept_left_is_named_then_removed() {
    let f = approved("staged");
    let staged = f.path("pipelines/approvals/test-records.toml.new");
    std::fs::write(&staged, "[[receipt]]\n").unwrap();
    only(&f.check().assembly.refusals, Rule::AppendOnly, "test-records.toml.new");
    // The next accept removes it, even one refused (it approved nothing).
    only(&refusals(f.authored("pack.toml", "coordinator")), Rule::Progression, "pack.toml");
    assert!(!staged.exists(), "the staged file was left");
    assert!(f.check().passed());
}

/// The hills' `since`, in id order.
#[cfg(unix)]
fn since(ledger: &fantasymapcraft_pack::Ledger) -> Vec<Option<u32>> {
    ledger.entries.iter().filter(|e| e.path.starts_with("symbols/")).map(|e| e.since.map(|v| v.get())).collect()
}

/// `pack.toml` with `from` made `to`, approved.
#[cfg(unix)]
fn manifest(f: &Fixture, from: &str, to: &str) {
    f.edit("packs/test-records/pack.toml", |t| {
        assert!(t.contains(from), "{from}: {t}");
        t.replace(from, to)
    });
    f.authored("pack.toml", "coordinator").unwrap();
}

/// The pack built against the commit `base`.
#[cfg(unix)]
fn build_on(f: &Fixture, base: &str) -> Result<ledger::Assembly, Error> {
    ledger::build(&f.repo, &Registry::builtin(), &f.pack, Some(&Base::from_git(&f.repo, base, &f.pack)?))
}

#[cfg(unix)]
fn commit(f: &Fixture, tag: &str) {
    git(f, &["add", "-A"]);
    git(f, &["commit", "-q", "--allow-empty", "-m", tag]);
    git(f, &["tag", tag]);
}

/// Half as large as before.
#[cfg(unix)]
const HALF: &str = "\n[sizes]\n\"terrain.hill\" = 50\n";

/// A new version lists every content the base's history held, and each hill since the first version that has the same drawing:
/// the same symbol, placed as large. The ledger is held to it, and without a base is not touched once the pack changed.
#[cfg(unix)]
#[test]
fn a_new_version_records_the_earlier_ones_and_which_drawings_are_the_same() {
    let f = approved("versions");
    git(&f, &["init", "-q"]);
    commit(&f, "one");
    let one = build_on(&f, "one").unwrap();
    assert!(!one.wrote && one.ledger.earlier.is_empty(), "a version merged is not written anew");

    manifest(&f, "version = 1", "version = 2");
    let two = build_on(&f, "one").unwrap();
    assert_eq!(two.ledger.earlier.iter().map(|e| e.content_hash).collect::<Vec<_>>(), [one.key.unwrap().content_hash]);
    assert_eq!(since(&two.ledger), [Some(1); 3]);
    commit(&f, "two");
    assert!(!build_on(&f, "two").unwrap().wrote);

    manifest(&f, "version = 2", "version = 3");
    manifest(&f, "modes = [\"world\"]\n", &format!("modes = [\"world\"]\n{HALF}"));
    let three = build_on(&f, "two").unwrap();
    assert_eq!(three.ledger.earlier.iter().map(|e| e.version.get()).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(since(&three.ledger), [None; 3], "placed half as large, it is no drawing an earlier version had");
    commit(&f, "three");
    manifest(&f, "version = 3", "version = 4");
    let four = build_on(&f, "three").unwrap();
    assert_eq!(since(&four.ledger), [Some(3); 3]);

    // A record that says more than the history does is refused; without a base it is said to be unchecked.
    let refused = |from: &str, to: &str| {
        let kept = std::fs::read_to_string(f.pack_file("ledger.toml")).unwrap();
        assert!(kept.contains(from), "{from}");
        std::fs::write(f.pack_file("ledger.toml"), kept.replacen(from, to, 1)).unwrap();
        let base = Base::from_git(&f.repo, "three", &f.pack).unwrap();
        let checked = ledger::check(&f.repo, &Registry::builtin(), &f.pack, Some(&base)).unwrap().assembly.refusals;
        std::fs::write(f.pack_file("ledger.toml"), kept).unwrap();
        checked
    };
    only(&refused("since = 3", "since = 1"), Rule::Binding, HILL);
    let (last, first) = (four.ledger.earlier.last().unwrap(), four.ledger.earlier.first().unwrap());
    only(&refused(&hex(&last.content_hash), &hex(&first.content_hash)), Rule::Binding, "ledger.toml: earlier");
    let without = f.check();
    assert!(without.passed() && without.lines().iter().any(|l| l.contains("earlier versions") && l.contains("not checked")), "{:#?}", without.lines());
    assert_eq!(without.assembly.ledger, four.ledger, "kept as it is on disk");
    // A changed size, and no base to ask: nothing is claimed any more, and that is said.
    manifest(&f, "= 50", "= 60");
    let built = f.build().unwrap();
    assert!(built.ledger.earlier.is_empty() && since(&built.ledger) == [None; 3], "{:#?}", built.ledger.earlier);
    assert!(built.lines().iter().any(|l| l.contains("NOT recorded")), "{:#?}", built.lines());
}

/// What the base has under a version is what maps name: another content under it is refused, and so is a version below one the
/// history has. A branch may change its own version as often as it likes until it is merged.
#[cfg(unix)]
#[test]
fn a_merged_version_with_other_content_is_refused() {
    let f = approved("merged-version");
    git(&f, &["init", "-q"]);
    commit(&f, "one");
    let refused = |base: &str| {
        let found = refusals(build_on(&f, base));
        only(&found, Rule::AppendOnly, "pack.toml");
        assert!(found.iter().all(|r| r.detail.contains("raise the version")), "{found:#?}");
    };
    manifest(&f, "Records test pack", "Records test pack, renamed");
    refused("one");
    manifest(&f, "version = 1", "version = 2");
    build_on(&f, "one").unwrap();
    commit(&f, "two");
    manifest(&f, "renamed", "renamed again");
    build_on(&f, "one").unwrap();
    refused("two");
    manifest(&f, "version = 2", "version = 1");
    refused("two");
}

/// A merge train is a fast-forward: main's history then holds a branch's own commits, several contents to a version, and what
/// main had before only behind a merge. The next version is not kept from being built, and each content is listed for what it was,
/// so the maps made with any of main's tips keep their symbols.
#[cfg(unix)]
#[test]
fn every_content_behind_a_merge_train_is_listed_for_what_it_was() {
    let f = approved("train");
    git(&f, &["init", "-q", "-b", "main"]);
    commit(&f, "one");
    // A branch, its version 3 first with half the size, in the end as it was.
    git(&f, &["checkout", "-q", "-b", "branch"]);
    manifest(&f, "version = 1", "version = 3");
    manifest(&f, "modes = [\"world\"]\n", &format!("modes = [\"world\"]\n{HALF}"));
    let midway = build_on(&f, "one").unwrap().key.unwrap();
    commit(&f, "midway");
    // Main moves on meanwhile: a version 2 of its own.
    git(&f, &["checkout", "-q", "main"]);
    manifest(&f, "version = 1", "version = 2");
    let two = build_on(&f, "one").unwrap().key.unwrap();
    commit(&f, "two");
    // The branch takes main in, its own side first, and main goes on to it.
    git(&f, &["checkout", "-q", "branch"]);
    git(&f, &["merge", "-q", "-s", "ours", "-m", "main taken in", "main"]);
    git(&f, &["checkout", "-q", "two", "--", "pipelines", "packs"]);
    manifest(&f, "version = 2", "version = 3");
    let tip = build_on(&f, "two").unwrap().key.unwrap();
    commit(&f, "tip");
    git(&f, &["checkout", "-q", "main"]);
    git(&f, &["merge", "-q", "--ff-only", "branch"]);
    assert!(!build_on(&f, "main").unwrap().wrote, "main's tip stands");

    manifest(&f, "version = 3", "version = 4");
    let next = build_on(&f, "main").unwrap();
    let keys: Vec<[u8; 32]> = next.ledger.earlier.iter().map(|e| e.content_hash).collect();
    assert!([&midway, &two, &tip].iter().all(|k| keys.contains(&k.content_hash)), "{:#?}", next.ledger.earlier);
    let hill = fantasymapcraft_pack::ItemId::new("hill.1").unwrap();
    assert!(next.ledger.same_in(&two, &hill) && next.ledger.same_in(&tip, &hill), "main's tips keep it");
    assert!(!next.ledger.same_in(&midway, &hill), "half as large there");
}

/// A record merged is checked again, not taken for true because it is main's; and a shallow clone, which lacks the history to
/// check with, is refused with what to do.
#[cfg(unix)]
#[test]
fn a_false_merged_record_and_a_shallow_history_are_refused() {
    let f = approved("false-record");
    git(&f, &["init", "-q"]);
    commit(&f, "one");
    manifest(&f, "version = 1", "version = 2");
    manifest(&f, "modes = [\"world\"]\n", &format!("modes = [\"world\"]\n{HALF}"));
    build_on(&f, "one").unwrap();
    f.edit("packs/test-records/ledger.toml", |t| t.replace("revision = 1\nreceipt = { id = 1,", "revision = 1\nsince = 1\nreceipt = { id = 1,"));
    commit(&f, "two");
    let found = refusals(build_on(&f, "two"));
    only(&found, Rule::AppendOnly, "pack.toml");
    assert!(found.iter().any(|r| r.detail.contains("hill.1") && r.detail.contains("raise the version")), "{found:#?}");
    // Raised, it is made anew from the history.
    manifest(&f, "version = 2", "version = 3");
    assert_eq!(since(&build_on(&f, "two").unwrap().ledger), [Some(2); 3]);

    let head = std::process::Command::new("git").arg("-C").arg(f.repo.root()).args(["rev-parse", "two"]).output().unwrap().stdout;
    std::fs::write(f.path(".git/shallow"), head).unwrap();
    let why = build_on(&f, "two").map(|_| ()).unwrap_err().to_string();
    assert!(why.contains("shallow") && why.contains("--unshallow"), "{why}");
}

/// Declares `symbols` drawn anew at `version`, after what is declared already.
#[cfg(unix)]
fn anew(f: &Fixture, version: u32, symbols: &str) {
    let path = f.path("pipelines/redrawn/test-records.toml");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let was = std::fs::read_to_string(&path).unwrap_or_default();
    std::fs::write(&path, format!("{was}[[redrawn]]\nversion = {version}\nwhy = \"For this test\"\nsymbols = [{symbols}]\n")).unwrap();
}

/// A symbol drawn anew takes the place of the earlier drawings of its id only as declared: at each version that changed it, in the
/// pack, at about the same size. Then the ledger says since which version, and is held to it.
#[cfg(unix)]
#[test]
fn a_drawing_takes_the_place_of_earlier_ones_only_where_each_step_is_declared() {
    const HILLS: &str = "\"hill.1\", \"hill.2\", \"hill.3\"";
    let f = approved("redrawn");
    git(&f, &["init", "-q"]);
    commit(&f, "one");
    let replaces = |l: &fantasymapcraft_pack::Ledger| -> Vec<Option<u32>> {
        l.entries.iter().filter(|e| e.path.starts_with("symbols/")).map(|e| e.replaces.map(|v| v.get())).collect()
    };
    let refused = |base: &str, why: &str| {
        let found = refusals(build_on(&f, base));
        only(&found, Rule::Binding, "pipelines/redrawn/test-records.toml");
        assert!(found.iter().all(|r| r.detail.contains(why)), "{why}: {found:#?}");
    };
    // A little smaller, and nobody says it takes the place of the earlier: it does not.
    manifest(&f, "version = 1", "version = 2");
    manifest(&f, "modes = [\"world\"]\n", "modes = [\"world\"]\n\n[sizes]\n\"terrain.hill\" = 96\n");
    assert_eq!(replaces(&build_on(&f, "one").unwrap().ledger), [None; 3]);
    anew(&f, 2, HILLS);
    let two = build_on(&f, "one").unwrap();
    assert_eq!((replaces(&two.ledger), since(&two.ledger)), (vec![Some(1); 3], vec![None; 3]));
    commit(&f, "two");
    assert!(!build_on(&f, "two").unwrap().wrote, "merged, it stands");

    // Smaller again: declared for the last step alone it leads to the first by both; without a step it is a hole, refused.
    manifest(&f, "version = 2", "version = 3");
    manifest(&f, "= 96", "= 93");
    refused("two", "not declared");
    anew(&f, 3, HILLS);
    let three = build_on(&f, "two").unwrap();
    assert_eq!(replaces(&three.ledger), [Some(1); 3]);
    let hill = fantasymapcraft_pack::ItemId::new("hill.1").unwrap();
    assert!(three.ledger.replaces_in(&two.key.unwrap(), &hill));
    let kept = std::fs::read_to_string(f.path("pipelines/redrawn/test-records.toml")).unwrap();
    std::fs::write(f.path("pipelines/redrawn/test-records.toml"), kept.replacen("version = 2", "version = 1", 1)).unwrap();
    refused("two", "is not declared");
    std::fs::write(f.path("pipelines/redrawn/test-records.toml"), &kept).unwrap();

    // Half as large is no replacement; nor is a symbol the pack has not, or a version it has not come to.
    manifest(&f, "= 93", "= 50");
    refused("two", "as large");
    manifest(&f, "= 50", "= 93");
    for (from, to, why) in [("\"hill.3\"]", "\"hill.3\", \"tarn.1\"]", "no symbol tarn.1"), ("version = 3", "version = 4", "the pack is at 3")] {
        let at = kept.rfind(from).unwrap();
        std::fs::write(f.path("pipelines/redrawn/test-records.toml"), format!("{}{to}{}", &kept[..at], &kept[at + from.len()..])).unwrap();
        let found = refusals(build_on(&f, "two"));
        assert!(found.iter().any(|r| r.detail.contains(why)), "{why}: {found:#?}");
    }
    std::fs::write(f.path("pipelines/redrawn/test-records.toml"), kept).unwrap();
    build_on(&f, "two").unwrap();
}

/// One filed under another kind takes nobody's place, however like it is.
#[test]
fn a_symbol_of_another_kind_is_no_replacement() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/world-parchment/symbols/castle.1.toml")).unwrap();
    let read = |text: &str| toml::from_str::<fantasymapcraft_pack::Symbol>(text).unwrap();
    let other = text.replace("slot = \"landmark.castle\"", "slot = \"landmark.tower\"");
    assert!(packtool::redrawn::alike(&read(&text), &read(&text)).is_ok());
    assert!(other != text && packtool::redrawn::alike(&read(&text), &read(&other)).is_err_and(|why| why.contains("landmark.tower")));
}
