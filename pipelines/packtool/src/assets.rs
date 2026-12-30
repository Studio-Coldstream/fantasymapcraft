//! The whole repository's records (R4 plan §3.5), as `cargo xtask assets` runs them: every pack in
//! `packs/` checked as `check packs/<id>` checks one, and what only the whole repository can tell.
//!
//! - **Each pack** ([`ledger::check`]): rules 2 to 9 (6, the rebuild, on the target this runs on),
//!   its `ledger.toml` held to the one `build` derives, rule 1 for its approvals file against the
//!   base's, and the receipts added since.
//! - **Across packs**: rule 3's "one identity names one output" over every approvals file (a
//!   generated or derived identity approved for other bytes in another pack is refused; an
//!   authored identity is a path and revision, which mean something only within one pack).
//! - **Every record**, cited or not: each snapshot and sheet is named by the SHA-256 of its bytes
//!   (rule 1's names); a file in the record folders that is no record is refused; an approvals
//!   file without its pack folder is refused (rule 4: every receipt approves a file of a pack).
//! - **Against a base** ([`History`], the gate's `origin/main` or `--base`): every record and
//!   approvals file present at the base is present now, byte for byte (an approvals file as a
//!   prefix), and the receipts added since are listed ([`NewApproval`], rule 7). Without a base,
//!   rule 1 is reported as not run, never as held, and no new approvals can be listed.
//! - **`ATTRIBUTION.md`'s generated rows** ([`Summary::attribution`]): one row per pack, from the
//!   ledger `build` derives (its kinds, authors and licences), and one per record folder that holds
//!   records. `cargo xtask assets` compares them with ATTRIBUTION.md's generated section, and
//!   checks there that every file of `packs/` and the input roots has a row (craft-xtask) and that
//!   the policy's licences are on AGENTS.md's list: rule 4's second half is xtask's.
//!
//! The art relations (E6) run with each pack. Since W1 calibrated their thresholds on Parchment's
//! anchor sheet (#199's decision 2(b)), a committed pack whose symbols break one is **refused**:
//! the summary does not pass, and its note names the pack and the count. They are `packtool
//! check`'s relations, not one of §3.5's nine rules, so they are listed as notes, not under a
//! rule. [`Summary`] is what `packtool assets` prints, as TOML, for xtask ([`SUMMARY_FORMAT`]).
//!
//! Regression tests for invariant 13 (whole-repository assets):
//! - `packtool/it::assets::each_record_rule_has_a_fixture_that_breaks_it`.
//! - `packtool/it::assets::a_stale_approval_is_refused_after_code_asset_and_hashes_change`.
//! - `packtool/it::assets::an_edited_palette_needs_a_new_revision_and_receipt`.
//! - `packtool/it::assets::a_derived_preset_whose_input_changed_needs_a_new_receipt`.
//! - `packtool/it::assets::an_entry_of_unknown_origin_is_refused`.
//! - `packtool/it::assets::receipts_added_since_the_base_are_listed_with_their_sheets`.
//! - `packtool/it::assets::every_record_is_named_by_its_hash_cited_or_not`.
//! - `packtool/it::assets::a_checkout_with_no_packs_has_nothing_to_check`.
//! - `packtool/it::assets::the_attribution_rows_follow_the_ledgers`.
//! - `packtool/it::assets::the_committed_packs_hold_on_this_target`.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_pack::{AssetKind, PackId, Sha256};
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::ledger::{self, History, PACKS_DIR, Registry, is_approvals_file, pack_dir};
use crate::policy::Repo;
use crate::receipt::{self, APPROVALS_DIR, Approvals, Identity, SHEETS_DIR};
use crate::rules::{Refusal, Rule};
use crate::snapshot::{MAX_SNAPSHOT_BYTES, SNAPSHOTS_DIR};

/// The summary's format: xtask refuses any other.
pub const SUMMARY_FORMAT: u32 = 1;

/// The most packs one run checks.
pub const MAX_PACKS: usize = 256;

/// The most bytes of records (snapshots and sheets) one run reads to check their names.
pub const MAX_RECORD_BYTES: u64 = 1 << 30;

/// One rule's verdict over the whole repository.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    pub number: u8,
    pub name: String,
    /// `holds`, `fails`, `not run` or `nothing to check`.
    pub verdict: String,
    pub refusals: usize,
    /// Why (part of) it did not run, when it did not.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

/// A refusal, as the summary writes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub rule: u8,
    pub subject: String,
    pub detail: String,
}

/// A receipt added since the base (rule 7).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewApproval {
    pub pack: String,
    pub receipt: u64,
    pub asset: String,
    pub revision: u32,
    pub by: String,
    pub on: String,
    pub anchor: bool,
    /// The sheet it names, a repository path, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    /// The pull request it names, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<u32>,
}

/// What [`run`] found (see the [module](self) docs); `packtool assets` prints it as TOML.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    pub format: u32,
    /// What rule 1 ran against (the rev and its commit), when it ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// No refusal.
    pub passed: bool,
    /// No pack, no record and no approvals file, now or at the base.
    pub nothing_to_check: bool,
    pub packs: Vec<String>,
    /// Snapshots and sheets, now.
    pub records: usize,
    /// The body of ATTRIBUTION.md's generated section.
    pub attribution: String,
    pub notes: Vec<String>,
    pub rule: Vec<Verdict>,
    pub refusal: Vec<Finding>,
    pub approval: Vec<NewApproval>,
}

impl Summary {
    /// The summary as TOML.
    pub fn to_toml(&self) -> Result<String, Error> {
        toml::to_string(self).map_err(|e| Error::Encode(format!("the summary could not be written: {e}")))
    }

    /// The summary in words.
    pub fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if self.nothing_to_check {
            lines.push("nothing to check: no pack in packs/ and no record in pipelines/".to_owned());
        } else {
            lines.push(format!("{} pack(s) ({}), {} record(s)", self.packs.len(), self.packs.join(", "), self.records));
        }
        for v in &self.rule {
            let why = if v.why.is_empty() { String::new() } else { format!(": {}", v.why) };
            lines.push(format!("  rule {} ({}): {}{why}", v.number, v.name, v.verdict));
        }
        lines.extend(self.refusal.iter().map(|f| format!("{}: rule {}: {}", f.subject, f.rule, f.detail)));
        lines.extend(
            self.approval.iter().map(|a| format!("new since the base: pack {} receipt {}: {} revision {} by {}", a.pack, a.receipt, a.asset, a.revision, a.by)),
        );
        lines.extend(self.notes.iter().cloned());
        lines
    }
}

/// Checks every pack and record of `repo` (see the [module](self) docs), with rule 1 against
/// `history` when given. `Err` only when it cannot run (the folders cannot be listed); every rule
/// broken is a refusal in the summary.
pub fn run(repo: &Repo, registry: &Registry, history: Option<&History>) -> Result<Summary, Error> {
    let mut refusals = Vec::new();
    let mut not_run: Vec<(Rule, String)> = Vec::new();
    let mut notes = Vec::new();
    let mut art_refused = 0usize;
    let packs = folder_packs(repo, &mut refusals)?;
    let (approval_files, records) = record_folders(repo, &packs, &mut refusals)?;
    let orphans: Vec<&PackId> = approval_files.iter().filter(|p| !packs.contains(p)).collect();
    for pack in &orphans {
        refusals.push(Refusal::new(
            Rule::Coverage,
            receipt::path(pack),
            format!("receipts for pack `{pack}`, which has no folder in {PACKS_DIR}/: every receipt approves a file of a pack"),
        ));
    }

    let mut approval = Vec::new();
    match history {
        Some(h) => {
            ledger::unchanged(repo, &h.rev, &h.records, &mut refusals);
            for (path, old) in &h.approvals {
                let now = match repo.read(path, receipt::MAX_APPROVALS_BYTES) {
                    Ok(now) => now,
                    Err(r) => {
                        refusals.push(r);
                        continue;
                    }
                };
                match now {
                    None => {
                        refusals.push(Refusal::new(Rule::AppendOnly, path.clone(), format!("present at {} and gone now: receipts are never removed", h.rev)))
                    }
                    // A pack's own check compares its approvals file; an orphan's is compared here.
                    Some(now) if !now.starts_with(old) && orphans.iter().any(|p| receipt::path(p) == *path) => refusals.push(Refusal::new(
                        Rule::AppendOnly,
                        path.clone(),
                        format!("a receipt present at {} was changed or removed: receipts are only appended", h.rev),
                    )),
                    Some(_) => {}
                }
            }
        }
        None => not_run.push((
            Rule::AppendOnly,
            "against a base commit: none given (`cargo xtask assets --base REV`; the gate gives origin/main); record names were checked".to_owned(),
        )),
    }

    let mut rows = Vec::new();
    for pack in &packs {
        let base = history.map(|h| h.base(pack));
        let checked = match ledger::check(repo, registry, pack, base.as_ref()) {
            Ok(checked) => checked,
            Err(e) => {
                refusals.push(Refusal::new(Rule::Readable, pack_dir(pack), format!("could not be checked: {e}")));
                not_run.push((Rule::Rebuild, format!("pack {pack} could not be checked")));
                continue;
            }
        };
        let a = &checked.assembly;
        refusals.extend(a.refusals.iter().cloned());
        for (rule, why) in &a.not_run {
            // Without a base, rule 1 is said once, for the whole repository.
            if !(history.is_none() && *rule == Rule::AppendOnly) {
                not_run.push((*rule, format!("pack {pack}: {why}")));
            }
        }
        if let Some(h) = history {
            approval.extend(added(repo, h, pack));
        }
        match &checked.art {
            Some(art) if !art.passed() => {
                art_refused += 1;
                notes.push(format!(
                    "pack {pack}: refused: {} art relation finding(s) (E6; `packtool check packs/{pack}` names them; thresholds calibrated in W1)",
                    art.findings.len()
                ));
            }
            _ => {}
        }
        rows.push(pack_row(pack, &a.ledger.entries));
    }
    cross_pack(repo, &packs, &orphans, &mut refusals);

    let approvals_present = !approval_files.is_empty() || records.sheets > 0;
    if approvals_present {
        rows.push(approvals_row(repo));
    }
    if records.snapshots > 0 {
        rows.push(snapshots_row(repo));
    }
    let attribution = if rows.is_empty() {
        "No pack and no pipeline record yet.\n".to_owned()
    } else {
        let mut body = "| Path | Origin | Author | Licence | Notes |\n|---|---|---|---|---|\n".to_owned();
        for row in rows {
            body.push_str(&row);
            body.push('\n');
        }
        body
    };

    let at_base = history.is_some_and(|h| !h.approvals.is_empty() || !h.records.is_empty());
    let nothing_to_check = packs.is_empty() && approval_files.is_empty() && records.total() == 0 && !at_base && refusals.is_empty();
    let rule = Rule::ALL
        .into_iter()
        .map(|r| {
            let n = refusals.iter().filter(|f| f.rule == r).count();
            let why: Vec<&str> = not_run.iter().filter(|(nr, _)| *nr == r).map(|(_, w)| w.as_str()).collect();
            let verdict = match (n, why.is_empty()) {
                (0, false) => "not run",
                (0, true) if nothing_to_check => "nothing to check",
                (0, true) => "holds",
                _ => "fails",
            };
            Verdict { number: r.number(), name: r.name().to_owned(), verdict: verdict.to_owned(), refusals: n, why: why.join("; ") }
        })
        .collect();
    Ok(Summary {
        format: SUMMARY_FORMAT,
        base: history.map(|h| h.rev.clone()),
        passed: refusals.is_empty() && art_refused == 0,
        nothing_to_check,
        packs: packs.iter().map(ToString::to_string).collect(),
        records: records.total(),
        attribution,
        notes,
        rule,
        refusal: refusals.iter().map(|r| Finding { rule: r.rule.number(), subject: r.subject.clone(), detail: r.detail.clone() }).collect(),
        approval,
    })
}

/// The packs: every folder in `packs/`, by name. Anything else there (a file, a link, a name that
/// is not a pack id) is refused.
fn folder_packs(repo: &Repo, out: &mut Vec<Refusal>) -> Result<Vec<PackId>, Error> {
    let mut packs = Vec::new();
    for (name, kind) in list(repo, PACKS_DIR, out)? {
        let path = format!("{PACKS_DIR}/{name}");
        match (kind, PackId::new(name.as_str())) {
            (Kind::Folder, Ok(id)) if id.as_str() == name => packs.push(id),
            (Kind::Folder, _) => out.push(Refusal::new(Rule::Coverage, path, "a pack folder is named by its pack id")),
            (Kind::File, _) => out.push(Refusal::new(Rule::Coverage, path, "a file of no pack: packs/ holds pack folders only")),
        }
        if packs.len() > MAX_PACKS {
            return Err(Error::Usage(format!("{PACKS_DIR}: more than {MAX_PACKS} packs")));
        }
    }
    packs.sort();
    Ok(packs)
}

/// How many records of each kind there are now.
#[derive(Default)]
struct Records {
    sheets: usize,
    snapshots: usize,
}

impl Records {
    fn total(&self) -> usize {
        self.sheets + self.snapshots
    }
}

/// The approvals files' packs, and every snapshot and sheet, each held to its name (its bytes'
/// SHA-256) whether a receipt cites it or not. A file in these folders that is none of these is
/// refused, but a staged approvals file of a pack in `packs_now` (`<pack>.toml.new`), which that
/// pack's check names.
fn record_folders(repo: &Repo, packs_now: &[PackId], out: &mut Vec<Refusal>) -> Result<(Vec<PackId>, Records), Error> {
    let mut packs = Vec::new();
    let mut records = Records::default();
    let mut total = 0u64;
    for (name, kind) in list(repo, APPROVALS_DIR, out)? {
        let path = format!("{APPROVALS_DIR}/{name}");
        if kind == Kind::Folder && path == SHEETS_DIR {
            continue;
        }
        // A staged approvals file of a pack is named by that pack's check.
        if kind == Kind::File && name.strip_suffix(".toml.new").is_some_and(|id| packs_now.iter().any(|p| p.as_str() == id)) {
            continue;
        }
        let pack = name.strip_suffix(".toml").and_then(|id| PackId::new(id).ok().filter(|p| p.as_str() == id));
        match (kind, pack) {
            (Kind::File, Some(pack)) if is_approvals_file(&path) => packs.push(pack),
            _ => out.push(Refusal::new(Rule::AppendOnly, path, format!("not a record: {APPROVALS_DIR}/ holds `<pack>.toml` approvals files and `sheets/`"))),
        }
    }
    for (dir, ext, max) in [(SHEETS_DIR, "svg", ledger::MAX_SHEET_BYTES), (SNAPSHOTS_DIR, "toml", MAX_SNAPSHOT_BYTES)] {
        for (name, kind) in list(repo, dir, out)? {
            let path = format!("{dir}/{name}");
            let named = name.strip_suffix(&format!(".{ext}")).and_then(|h| Sha256::from_hex(h).ok());
            let Some(sha) = named.filter(|_| kind == Kind::File) else {
                out.push(Refusal::new(Rule::AppendOnly, path, format!("a record here is a file named by its SHA-256, `<sha256>.{ext}`")));
                continue;
            };
            match repo.read(&path, max.min(MAX_RECORD_BYTES.saturating_sub(total))) {
                Ok(Some(bytes)) => {
                    total = total.saturating_add(bytes.len() as u64);
                    if Sha256::of(&bytes) != sha {
                        out.push(Refusal::new(Rule::AppendOnly, path, "its bytes are not the hash it is named by: a record is never changed"));
                    }
                }
                Ok(None) => out.push(Refusal::new(Rule::Inputs, path, "went missing while read")),
                Err(r) => out.push(r),
            }
            if dir == SHEETS_DIR {
                records.sheets += 1;
            } else {
                records.snapshots += 1;
            }
        }
    }
    packs.sort();
    Ok((packs, records))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    File,
    Folder,
}

/// The names in the repository folder `dir` (read through [`Repo::input`]), in byte order; none
/// when it is not there. A link or an entry that is neither a file nor a folder is refused (rule 8)
/// and left out; more than [`ledger::MAX_RECORDS`] names cannot be checked.
fn list(repo: &Repo, dir: &str, out: &mut Vec<Refusal>) -> Result<Vec<(String, Kind)>, Error> {
    let full = match repo.input(dir) {
        Ok(full) => full,
        Err(r) => {
            out.push(r);
            return Ok(Vec::new());
        }
    };
    let read = match std::fs::read_dir(&full) {
        Ok(read) => read,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(Error::Io { path: dir.to_owned(), detail: e.to_string() }),
    };
    let mut names = Vec::new();
    for item in read {
        let item = item.map_err(|e| Error::Io { path: dir.to_owned(), detail: e.to_string() })?;
        let Ok(name) = item.file_name().into_string() else {
            out.push(Refusal::new(Rule::Inputs, dir, "a name that is not UTF-8"));
            continue;
        };
        let path = format!("{dir}/{name}");
        let meta = std::fs::symlink_metadata(item.path()).map_err(|e| Error::Io { path: path.clone(), detail: e.to_string() })?;
        if meta.file_type().is_symlink() {
            out.push(Refusal::new(Rule::Inputs, path, "a symbolic link"));
        } else if meta.is_dir() {
            names.push((name, Kind::Folder));
        } else if meta.is_file() {
            names.push((name, Kind::File));
        } else {
            out.push(Refusal::new(Rule::Inputs, path, "neither a folder nor a regular file"));
        }
        if names.len() > ledger::MAX_RECORDS {
            return Err(Error::Usage(format!("{dir}: more than {} names", ledger::MAX_RECORDS)));
        }
    }
    names.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(names)
}

/// The receipts of `pack` added since `history`'s approvals file for it (all of them when it had
/// none); none when that file is not a prefix of today's (rule 1 refuses that).
fn added(repo: &Repo, history: &History, pack: &PackId) -> Vec<NewApproval> {
    let (approvals, _) = Approvals::read(repo, pack);
    let path = receipt::path(pack);
    let before = match history.approvals.get(&path) {
        Some(old) if !approvals.bytes.starts_with(old) => return Vec::new(),
        Some(old) => Approvals::parse(old, &path).map_or(0, |r| r.len()),
        None => 0,
    };
    approvals
        .receipts
        .iter()
        .skip(before)
        .map(|r| NewApproval {
            pack: pack.to_string(),
            receipt: r.id.get(),
            asset: r.asset.clone(),
            revision: r.revision.get(),
            by: r.by.clone(),
            on: r.on.to_string(),
            anchor: r.anchor,
            sheet: r.evidence.sheet_sha256.map(|s| format!("{SHEETS_DIR}/{s}.svg")),
            pr: r.evidence.pr.map(|p| p.get()),
        })
        .collect()
}

/// Rule 3 across packs: a generated or derived identity names one output in every approvals file.
fn cross_pack(repo: &Repo, packs: &[PackId], orphans: &[&PackId], out: &mut Vec<Refusal>) {
    let mut seen: BTreeMap<String, (Sha256, &PackId, u64)> = BTreeMap::new();
    let mut all: Vec<(&PackId, Approvals)> = Vec::new();
    for pack in packs.iter().chain(orphans.iter().copied()) {
        let (approvals, found) = Approvals::read(repo, pack);
        // A pack's own check reports its approvals' refusals; an orphan's are reported here.
        if orphans.contains(&pack) {
            out.extend(found);
        }
        all.push((pack, approvals));
    }
    for (pack, approvals) in &all {
        for r in &approvals.receipts {
            if matches!(r.identity, Identity::Authored) {
                continue;
            }
            let key = r.key();
            if key.is_empty() {
                continue;
            }
            match seen.get(&key) {
                Some((sha, other, id)) if *other != *pack && *sha != r.output_sha256 => out.push(Refusal::new(
                    Rule::Progression,
                    format!("{} receipt {} ({})", receipt::path(pack), r.id, r.asset),
                    format!("its identity approved other bytes in pack `{other}`'s receipt {id}: one identity names one output in every pack"),
                )),
                Some(_) => {}
                None => {
                    seen.insert(key, (r.output_sha256, *pack, r.id.get()));
                }
            }
        }
    }
}

/// A Markdown table cell's text: `|` escaped, on one line.
fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\n', '\r'], " ")
}

/// ATTRIBUTION.md's row of `pack`, from its ledger: the kinds its files are of, their authors and
/// licences (so it changes only when one of those does, not with every file).
fn pack_row(pack: &PackId, entries: &[fantasymapcraft_pack::LedgerEntry]) -> String {
    let kinds: BTreeSet<&str> = entries.iter().map(|e| e.kind.as_str()).collect();
    let origin: Vec<&str> = [
        (AssetKind::Generated, "symbols drawn by code (packtool's generators)"),
        (AssetKind::Authored, "files written by hand"),
        (AssetKind::Derived, "files derived by packtool's transforms"),
        (AssetKind::Preview, "previews rendered by `render`"),
    ]
    .into_iter()
    .filter(|(k, _)| kinds.contains(k.as_str()))
    .map(|(_, text)| text)
    .collect();
    let origin = if origin.is_empty() { "no approved file yet".to_owned() } else { origin.join(", ") };
    let authors: BTreeSet<&str> = entries.iter().flat_map(|e| e.authors.iter().map(String::as_str)).collect();
    let licences: BTreeSet<&str> = entries.iter().map(|e| e.licence.as_str()).collect();
    format!(
        "| `{dir}/` | Pack `{pack}`, built by `packtool build`: {origin}; approved by the receipts in `{approvals}` (code-drawn or made by hand only, D77) | {} | {} | Each file's origin, approval and hash: `{dir}/ledger.toml` |",
        cell(&authors.into_iter().collect::<Vec<_>>().join("; ")),
        cell(&licences.into_iter().collect::<Vec<_>>().join(", ")),
        dir = pack_dir(pack),
        pack = cell(pack.as_str()),
        origin = cell(&origin),
        approvals = receipt::path(pack),
    )
}

fn policy_people(repo: &Repo) -> (String, String) {
    (cell(&repo.policy().authors.join("; ")), cell(&repo.policy().licences.join(", ")))
}

fn approvals_row(repo: &Repo) -> String {
    let (authors, licences) = policy_people(repo);
    format!(
        "| `{APPROVALS_DIR}/` | The packs' approvals: append-only receipts (R4 plan §3.4) written by `packtool accept`, and in `sheets/` the review sheets kept for approval (cited by receipts once approved), drawn by `packtool sheet`, each named by its SHA-256 | {authors} | {licences} | Records of the pipeline, not shipped |"
    )
}

fn snapshots_row(repo: &Repo) -> String {
    let (authors, licences) = policy_people(repo);
    format!(
        "| `{SNAPSHOTS_DIR}/` | Parameter snapshots (R4 plan §3.3): the parameters of one generator for a slot, or a theme's palette for `palette.srgb`, resolved by packtool and named by their SHA-256 | {authors} | {licences} | Records of the pipeline, not shipped |"
    )
}
