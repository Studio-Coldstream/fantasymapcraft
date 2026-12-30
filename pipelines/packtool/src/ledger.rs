//! A pack's ledger from its approvals (R4 plan §3.3–3.5): `build` and `check <pack>`.
//!
//! A built pack is the folder `packs/<id>/`, committed: its files (symbols placed by `accept`,
//! files written by hand, derived files `accept` made) and `ledger.toml`. The ledger is a
//! function of the files and the pack's receipts, so [`assemble`] derives it: for each file but
//! the ledger, in path order, its newest receipt must approve exactly its bytes (rule 2), and a
//! generated or derived file must rebuild to them from its record (rule 6): the generator at the
//! version approved, from the snapshot named, for the seed; the transform at its version, from
//! inputs whose current hashes are the ones approved. The entry then takes its fields from that
//! receipt: kind, revision, receipt id and day, licence, authors, and the generator and snapshot,
//! the method, or the transform and inputs. With every file covered, the pack must read through
//! `pack::Pack` with the default limits and its ledger (rule 9).
//!
//! The same inputs give the same ledger bytes and so the same pack content hash (E1): files are
//! taken in byte order of their `/`-separated paths, and records are written one way.
//!
//! - [`build`] writes the ledger when nothing is refused, and refuses otherwise, naming every
//!   cause.
//! - [`check()`] writes nothing: it also holds the ledger on disk to the one derived (an entry
//!   edited, missing, extra, with another hash or a licence the policy does not allow, each
//!   named), names a staged approvals file an interrupted `accept` left, and holds the pack's
//!   symbols to `check`'s art relations (E6).
//! - The ledger also lists the pack's earlier versions and, for each symbol, from which of them it is
//!   the same drawing ([`crate::versions`]), derived from the base's history. Without one
//!   ([`Base::head`] gives none either) what is on disk is kept, and said to be unchecked.
//! - With a [`Base`] (a commit's records, read with git by [`Base::from_git`]), rule 1 runs too:
//!   every receipt, snapshot and sheet present at the base is present now, byte for byte, and the
//!   receipts added since are listed (rule 7). Without one, rule 1's history half is reported as
//!   not run: a receipt edited in place together with its file (and the code that draws it) is
//!   then refused by nothing else. [`Base::head`] is `check`'s default. Snapshot and sheet names
//!   are always checked against their hashes, for the records this pack cites.
//!
//! Regression tests for invariants 9–12 (E3, E4 and rules 1, 7, 9):
//! - `packtool/it::records::a_receipt_edited_in_place_with_its_file_and_code_is_refused_against_a_base`.
//! - `packtool/it::records::a_changed_asset_keeping_its_approval_is_refused`.
//! - `packtool/it::records::code_that_now_draws_otherwise_needs_a_new_version_and_approval`.
//! - `packtool/it::records::an_edited_authored_file_needs_a_new_revision_and_receipt`.
//! - `packtool/it::records::a_derived_file_whose_input_changed_needs_a_new_receipt`.
//! - `packtool/it::records::one_identity_names_one_output_and_revisions_have_no_gap`.
//! - `packtool/it::records::accept_refuses_a_stale_sheet_or_candidate_and_bytes_already_approved`.
//! - `packtool/it::records::an_entry_of_unknown_origin_is_refused`.
//! - `packtool/it::records::a_paths_kind_is_fixed_and_fits_the_kind_table`.
//! - `packtool/it::records::a_file_written_by_hand_has_lf_line_endings_and_names_no_model`.
//! - `packtool/it::records::every_pack_file_has_one_entry_with_its_hash_and_an_allowed_licence`.
//! - `packtool/it::records::with_a_base_a_changed_or_removed_record_is_refused_and_new_receipts_are_listed`.
//! - `packtool/it::records::a_base_from_git_is_its_commit_and_check_takes_head_in_a_checkout`.
//! - `packtool/it::records::a_staged_approvals_file_an_interrupted_accept_left_is_named_then_removed`.
//! - `packtool/it::records::a_record_not_named_by_its_hash_is_refused`.
//! - `packtool/it::records::approvals_name_a_reviewer_and_an_owners_name_a_sheet`.
//! - `packtool/it::records::an_approved_file_pack_cannot_read_is_refused`.
//! - `packtool/it::records::a_receipt_is_held_to_its_kinds_schema`.
//! - `packtool/it::records::a_missing_snapshot_or_generator_cannot_rebuild_its_art`.
//! - `packtool/it::records::hostile_records_are_refused_before_work`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use fantasymapcraft_base::Seed;
use fantasymapcraft_pack::{
    AssetKind, GeneratorRef, LEDGER_PATH, Ledger, LedgerEntry, Pack, PackId, PackKey, PackLimits, Receipt as EntryReceipt, Sha256, TransformRef,
};

use crate::Error;
use crate::check::{self, Input, Report, Rules};
use crate::generators::Generator;
use crate::policy::Repo;
use crate::receipt::{self, Approvals, Identity, Receipt, SHEETS_DIR};
use crate::redrawn::{self, Redrawn};
use crate::rules::{Refusal, Rule, approvable, origin, plain_path, record, sorted};
use crate::snapshot::{MAX_SNAPSHOT_BYTES, SNAPSHOTS_DIR, Snapshot};
use crate::transform::{TRANSFORMS, Transform};
use crate::versions::{Record, Versions};

/// Where built packs are kept, from the repository root.
pub const PACKS_DIR: &str = "packs";

/// The largest sheet a receipt may name, in bytes.
pub const MAX_SHEET_BYTES: u64 = 64 << 20;

/// The most records (snapshots, sheets) one folder may hold before listing it is refused.
pub const MAX_RECORDS: usize = 1 << 16;

/// The most bytes of records `--base` reads from a commit.
pub const MAX_BASE_BYTES: u64 = 1 << 30;

/// The most bytes of sheets one pack's receipts may cite, all read.
pub const MAX_CITED_BYTES: u64 = 1 << 30;

/// How deep a pack's folders go (`symbols/<id>.toml` is one level).
const MAX_PACK_DEPTH: usize = 3;

/// The order a ledger entry's fields are written in.
const ENTRY_FIELDS: [&str; 15] = [
    "path",
    "sha256",
    "licence",
    "authors",
    "kind",
    "revision",
    "since",
    "replaces",
    "receipt",
    "generator",
    "params_sha256",
    "method",
    "transform",
    "inputs",
    "render",
];

/// The generators and transforms a rebuild may use: this tool's own ([`Registry::builtin`]), or
/// others in tests.
#[derive(Clone, Debug)]
pub struct Registry {
    pub generators: Vec<Generator>,
    pub transforms: Vec<Transform>,
}

impl Registry {
    pub fn builtin() -> Registry {
        Registry { generators: crate::generators::builtin(), transforms: TRANSFORMS.to_vec() }
    }

    pub fn generator(&self, id: &str) -> Option<&Generator> {
        self.generators.iter().find(|g| g.id == id)
    }

    pub fn transform(&self, id: &str) -> Option<&Transform> {
        self.transforms.iter().find(|t| t.id == id)
    }
}

/// The records of a base commit that rule 1 compares with: the pack's approvals file there (if
/// it had one) and every snapshot and sheet there, each a repository path and its bytes.
#[derive(Clone, Debug, Default)]
pub struct Base {
    pub rev: String,
    pub approvals: Option<Vec<u8>>,
    pub records: Vec<(String, Vec<u8>)>,
    /// The pack's contents in the commit's history; `None`: not asked for.
    pub versions: Option<Versions>,
}

/// What [`assemble`] found (see the [module](self) docs).
#[derive(Clone, Debug)]
pub struct Assembly {
    pub pack: PackId,
    /// The pack's files but the ledger, in path order.
    pub files: Vec<(String, Vec<u8>)>,
    /// `ledger.toml` as it is on disk, if it is.
    pub on_disk: Option<Vec<u8>>,
    /// The ledger as `build` writes it (of the files that have an entry).
    pub ledger: Ledger,
    pub ledger_bytes: Vec<u8>,
    /// The pack's key once it reads with that ledger.
    pub key: Option<PackKey>,
    pub refusals: Vec<Refusal>,
    pub not_run: Vec<(Rule, String)>,
    /// What rule 1 ran against (a base's `rev`), if it ran: "holds" means only "against this".
    pub base: Option<String>,
    /// Whether the earlier versions the ledger lists were derived from a base's history.
    pub versions_checked: bool,
    /// Whether the record of earlier versions on disk was dropped, as the pack changed and no base was given.
    pub versions_dropped: bool,
    /// Contents of that history this tool cannot read, in words: the ledger does not list them.
    pub versions_unread: Vec<String>,
    /// Receipts added since the base, in words (rule 7).
    pub new_receipts: Vec<String>,
    /// Whether the pack's files were all listed and read (otherwise nothing else ran).
    pub listed: bool,
    /// Whether `build` wrote the ledger (it leaves one already so as it is).
    pub wrote: bool,
}

/// Every rule but those `ran`, as not run because of `why`.
fn not_run_but(ran: &[Rule], why: &str) -> Vec<(Rule, String)> {
    Rule::ALL.into_iter().filter(|r| !ran.contains(r)).map(|r| (r, why.to_owned())).collect()
}

impl Assembly {
    /// The rules in words, then the pack's key or why there is none.
    pub fn lines(&self) -> Vec<String> {
        let mut lines = vec![format!("pack {}: {} files", self.pack, self.files.len())];
        lines.extend(crate::rules::lines(&self.refusals, &self.not_run));
        if let Some(base) = &self.base {
            lines.push(format!("  rule 1 ran against {base}: it holds only for what changed since that commit"));
        }
        if self.versions_dropped {
            lines.push("  earlier versions: NOT recorded: the pack changed and there is no base to derive them from; build it with --base (origin/main), or maps made with them lose the symbols picked from them".to_owned());
        } else if !self.versions_checked && self.listed {
            lines.push("  earlier versions: as the ledger on disk lists them, not checked against a base's history (--base checks them)".to_owned());
        }
        lines.extend(self.versions_unread.iter().map(|v| format!("  not listed as an earlier version: {v}")));
        lines.extend(self.new_receipts.iter().map(|r| format!("new since the base: {r}")));
        if let Some(key) = &self.key {
            lines.push(format!("pack {} version {}, content hash {}", key.id, key.version, hex(&key.content_hash)));
        }
        lines
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The folder of `pack`, from the repository root.
pub fn pack_dir(pack: &PackId) -> String {
    format!("{PACKS_DIR}/{pack}")
}

/// Derives `pack`'s ledger from its files and receipts and holds them to the rules (see the
/// [module](self) docs). `Err` only when it cannot run (no such pack folder, a file that cannot
/// be read); every rule broken is a refusal in the result.
pub fn assemble(repo: &Repo, registry: &Registry, pack: &PackId, base: Option<&Base>) -> Result<Assembly, Error> {
    let dir = pack_dir(pack);
    let mut refusals = Vec::new();
    let mut not_run = Vec::new();
    let mut assembly = Assembly {
        pack: pack.clone(),
        files: Vec::new(),
        on_disk: None,
        ledger: Ledger::default(),
        ledger_bytes: Vec::new(),
        key: None,
        refusals: Vec::new(),
        not_run: Vec::new(),
        base: base.map(|b| b.rev.clone()),
        versions_checked: false,
        versions_dropped: false,
        versions_unread: Vec::new(),
        new_receipts: Vec::new(),
        listed: false,
        wrote: false,
    };
    let full = match repo.input(&dir) {
        Ok(full) => full,
        Err(r) => {
            assembly.refusals.push(r);
            assembly.not_run = not_run_but(&[Rule::Inputs], "the pack folder is refused");
            return Ok(assembly);
        }
    };
    if !full.is_dir() {
        return Err(Error::Usage(format!("{dir}: no such pack folder")));
    }
    let limits = PackLimits::default();
    let listed = match files(repo, &dir, &limits) {
        Ok(listed) => listed,
        Err(r) => {
            let rule = r.rule;
            assembly.refusals.push(r);
            assembly.not_run = not_run_but(&[rule], "the pack's files could not all be listed and read");
            return Ok(assembly);
        }
    };
    assembly.listed = true;
    for (path, bytes) in listed {
        if path == LEDGER_PATH {
            assembly.on_disk = Some(bytes);
        } else {
            assembly.files.push((path, bytes));
        }
    }

    let (approvals, found) = Approvals::read(repo, pack);
    // Approvals that do not read (or name an unknown origin) approve nothing: say so once, rather
    // than refusing every file as unapproved.
    let unread = found.iter().any(|r| r.subject == receipt::path(pack) && matches!(r.rule, Rule::Readable | Rule::Origin | Rule::Inputs));
    refusals.extend(found);
    if unread {
        assembly.refusals = refusals;
        let ran: Vec<Rule> = assembly.refusals.iter().map(|r| r.rule).collect();
        assembly.not_run = not_run_but(&ran, &format!("{} could not be read", receipt::path(pack)));
        return Ok(assembly);
    }
    cited_records(repo, &approvals, &mut refusals);
    match base {
        Some(base) => append_only(repo, base, &approvals, &mut refusals, &mut assembly.new_receipts),
        None => not_run.push((
            Rule::AppendOnly,
            "against a base commit: none given (no --base, or `check` outside a git checkout; snapshot and sheet names were checked)".to_owned(),
        )),
    }

    let hashes: BTreeMap<&str, (Sha256, &[u8])> = assembly.files.iter().map(|(p, b)| (p.as_str(), (Sha256::of(b), b.as_slice()))).collect();
    let mut entries = Vec::with_capacity(assembly.files.len());
    for (path, bytes) in &assembly.files {
        if let Some(entry) = entry(repo, registry, &approvals, &hashes, path, bytes, &mut refusals) {
            entries.push(entry);
        }
    }
    let complete = entries.len() == assembly.files.len();
    let versions = base.and_then(|b| b.versions.as_ref());
    assembly.versions_checked = versions.is_some();
    assembly.versions_unread = versions.map_or_else(Vec::new, |v| v.unread.clone());
    let anew = match Redrawn::read(repo, pack) {
        Ok(anew) => anew,
        Err(r) => {
            refusals.push(r);
            Redrawn::default()
        }
    };
    let recorded = Record::of(&assembly.files, versions, assembly.on_disk.as_deref(), &anew);
    for entry in &mut entries {
        entry.since = recorded.since.get(&entry.path).copied();
        entry.replaces = recorded.replaces.get(&entry.path).copied();
    }
    assembly.versions_dropped = recorded.dropped;
    let manifest = format!("{dir}/pack.toml");
    refusals.extend(recorded.redrawn.into_iter().map(|why| Refusal::new(Rule::Binding, redrawn::path(pack), why)));
    refusals.extend(recorded.refusals.into_iter().map(|why| Refusal::new(Rule::AppendOnly, manifest.clone(), why)));
    assembly.ledger = Ledger { earlier: recorded.earlier, entries };
    assembly.ledger_bytes = ledger_bytes(pack, &assembly.ledger)?;
    if complete {
        let mut all: Vec<(&str, &[u8])> = assembly.files.iter().map(|(p, b)| (p.as_str(), b.as_slice())).collect();
        all.push((LEDGER_PATH, &assembly.ledger_bytes));
        match Pack::load(&all, &limits).and_then(|p| p.require_ledger().map(|_| p.key())) {
            Ok(key) => {
                // A version merged is never another content: a map names it by both.
                if let Some(at) = versions.and_then(|v| v.at.as_ref()).map(|p| p.key()).filter(|at| at.version == key.version && *at != key) {
                    let rev = base.map_or("the base", |b| b.rev.as_str());
                    let why = format!("version {} is at {rev} already with other content, which maps may name: raise the version", at.version);
                    refusals.push(Refusal::new(Rule::AppendOnly, manifest, why));
                }
                assembly.key = Some(key);
            }
            Err(e) => refusals.push(Refusal::new(Rule::Readable, dir.clone(), format!("pack reads it with the ledger build writes: {e}"))),
        }
    } else {
        not_run.push((Rule::Readable, "a file has no entry yet".to_owned()));
    }
    assembly.refusals = refusals;
    assembly.not_run = not_run;
    Ok(assembly)
}

/// The ledger's text: a header, then one `[[earlier]]` per earlier version and one `[[entry]]` per file.
fn ledger_bytes(pack: &PackId, ledger: &Ledger) -> Result<Vec<u8>, Error> {
    let mut out = format!(
        "# The provenance record of pack `{pack}` (R4 plan §3.3): every file but this one, sorted by path.\n# Written by `packtool build` from pipelines/approvals/{pack}.toml; not edited by hand.\n\n"
    );
    if !ledger.earlier.is_empty() {
        out.push_str("# The pack's earlier versions, every content each had. A symbol's `since` is the first version that has the same drawing;\n# `other` names the symbols a later content had drawn otherwise, or not at all. A symbol's `replaces` is the first version whose\n# drawing it takes the place of (pipelines/redrawn/), and `apart` names those that do not take a later content's.\n\n");
    }
    for earlier in &ledger.earlier {
        out.push_str(&record("earlier", earlier, &["version", "content_hash", "other", "apart"])?);
    }
    for entry in &ledger.entries {
        out.push_str(&record("entry", entry, &ENTRY_FIELDS)?);
    }
    Ok(out.into_bytes())
}

/// Every file under the pack folder `dir`, `/`-separated paths relative to it, in byte order,
/// read only once their count and total size (from the file system) are within `limits`. A link,
/// anything but a folder or regular file, a name that is not plain UTF-8 or a folder too deep is
/// refused (rule 8) before anything is read.
fn files(repo: &Repo, dir: &str, limits: &PackLimits) -> Result<Vec<(String, Vec<u8>)>, Refusal> {
    let mut found: Vec<(String, u64)> = Vec::new();
    let mut folders = vec![(String::new(), 0usize)];
    while let Some((rel, depth)) = folders.pop() {
        let here = if rel.is_empty() { dir.to_owned() } else { format!("{dir}/{rel}") };
        let full = repo.input(&here)?;
        let read = std::fs::read_dir(&full).map_err(|e| Refusal::new(Rule::Inputs, here.clone(), e.to_string()))?;
        for item in read {
            let item = item.map_err(|e| Refusal::new(Rule::Inputs, here.clone(), e.to_string()))?;
            let name = item.file_name().into_string().map_err(|_| Refusal::new(Rule::Inputs, here.clone(), "a name that is not UTF-8"))?;
            let path = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            let shown = format!("{dir}/{path}");
            plain_path(&shown).map_err(|why| Refusal::new(Rule::Inputs, shown.clone(), why))?;
            let meta = std::fs::symlink_metadata(item.path()).map_err(|e| Refusal::new(Rule::Inputs, shown.clone(), e.to_string()))?;
            if meta.file_type().is_symlink() {
                return Err(Refusal::new(Rule::Inputs, shown, "a symbolic link"));
            } else if meta.is_dir() {
                if depth + 1 >= MAX_PACK_DEPTH {
                    return Err(Refusal::new(Rule::Inputs, shown, format!("folders more than {MAX_PACK_DEPTH} deep")));
                }
                folders.push((path, depth + 1));
            } else if meta.is_file() {
                found.push((path, meta.len()));
            } else {
                return Err(Refusal::new(Rule::Inputs, shown, "neither a folder nor a regular file"));
            }
            if (found.len() + folders.len()) as u64 > limits.max_files {
                return Err(Refusal::new(Rule::Readable, dir, format!("more than {} files", limits.max_files)));
            }
        }
    }
    let total = found.iter().try_fold(0u64, |t, (_, n)| t.checked_add(*n)).unwrap_or(u64::MAX);
    if total > limits.max_total_bytes {
        return Err(Refusal::new(Rule::Readable, dir, format!("more than {} bytes in all", limits.max_total_bytes)));
    }
    found.sort();
    let mut out = Vec::with_capacity(found.len());
    for (path, len) in found {
        let shown = format!("{dir}/{path}");
        let bytes = repo.read(&shown, len)?.ok_or_else(|| Refusal::new(Rule::Inputs, shown.clone(), "went missing while read"))?;
        out.push((path, bytes));
    }
    Ok(out)
}

/// Rule 1's names and rule 7's sheets for the records this pack's receipts cite: each sheet is
/// in `pipelines/approvals/sheets/`, named by its hash; each snapshot named by its hash is checked
/// when its file is rebuilt. Every file in those folders is named `<sha256>.<ext>`.
///
/// A folder that is not there holds no records; one that cannot be listed, or an entry in it that
/// cannot be read, is refused (its names were not checked), never passed over. The cited sheets
/// are read up to [`MAX_CITED_BYTES`] in all.
fn cited_records(repo: &Repo, approvals: &Approvals, out: &mut Vec<Refusal>) {
    let unlisted =
        |dir: &str, e: std::io::Error| Refusal::new(Rule::AppendOnly, dir, format!("could not be listed, so its records' names were not checked: {e}"));
    for (dir, ext) in [(SHEETS_DIR, "svg"), (SNAPSHOTS_DIR, "toml")] {
        let full = match repo.input(dir) {
            Ok(full) => full,
            Err(r) => {
                out.push(r);
                continue;
            }
        };
        let read = match std::fs::read_dir(&full) {
            Ok(read) => read,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                out.push(unlisted(dir, e));
                continue;
            }
        };
        for (n, item) in read.enumerate() {
            if n >= MAX_RECORDS {
                out.push(Refusal::new(Rule::Readable, dir, format!("more than {MAX_RECORDS} records")));
                break;
            }
            let item = match item {
                Ok(item) => item,
                Err(e) => {
                    out.push(unlisted(dir, e));
                    break;
                }
            };
            let name = item.file_name().to_string_lossy().into_owned();
            let named = name.strip_suffix(&format!(".{ext}")).is_some_and(|h| Sha256::from_hex(h).is_ok());
            // The sheets folder sits inside the approvals folder's; it is not one of its records.
            if !named && !(dir == SHEETS_DIR && item.path().is_dir()) {
                out.push(Refusal::new(Rule::AppendOnly, format!("{dir}/{name}"), format!("a record here is named by its SHA-256, `<sha256>.{ext}`")));
            }
        }
    }
    let mut seen = BTreeSet::new();
    let mut total = 0u64;
    for r in &approvals.receipts {
        let Some(sha) = r.evidence.sheet_sha256 else { continue };
        if !seen.insert(sha) {
            continue;
        }
        let path = format!("{SHEETS_DIR}/{sha}.svg");
        let budget = MAX_CITED_BYTES.saturating_sub(total).min(MAX_SHEET_BYTES);
        match repo.read(&path, budget) {
            Ok(Some(bytes)) => {
                total = total.saturating_add(bytes.len() as u64);
                if Sha256::of(&bytes) != sha {
                    out.push(Refusal::new(Rule::AppendOnly, path, "its bytes are not the hash it is named by: a sheet is never changed"));
                }
            }
            Ok(None) => out.push(Refusal::new(Rule::Visible, format!("receipt {} ({})", r.id, r.asset), format!("names sheet {path}, which is not there"))),
            Err(e) if e.rule == Rule::Readable && budget < MAX_SHEET_BYTES => {
                out.push(Refusal::new(
                    Rule::Readable,
                    SHEETS_DIR,
                    format!("the sheets this pack's receipts cite are more than {MAX_CITED_BYTES} bytes in all"),
                ));
                break;
            }
            Err(e) => out.push(e),
        }
    }
}

/// Rule 1 against `base`, and the receipts added since it (rule 7).
fn append_only(repo: &Repo, base: &Base, approvals: &Approvals, out: &mut Vec<Refusal>, new: &mut Vec<String>) {
    let file = receipt::path(&approvals.pack);
    let before = match &base.approvals {
        Some(old) if !approvals.bytes.starts_with(old) => {
            out.push(Refusal::new(
                Rule::AppendOnly,
                file.clone(),
                format!("a receipt present at {} was changed or removed: receipts are only appended", base.rev),
            ));
            None
        }
        Some(old) => Some(Approvals::parse(old, &file).map_or(0, |r| r.len())),
        None => Some(0),
    };
    if let Some(n) = before {
        for r in approvals.receipts.iter().skip(n) {
            let evidence = r
                .evidence
                .sheet_sha256
                .map_or_else(|| r.evidence.pr.map_or_else(String::new, |pr| format!(", pull request {pr}")), |s| format!(", sheet {SHEETS_DIR}/{s}.svg"));
            new.push(format!("receipt {}: {} revision {} by {} on {}{evidence}", r.id, r.asset, r.revision, r.by, r.on));
        }
    }
    unchanged(repo, &base.rev, &base.records, out);
}

/// Rule 1 for `records` (repository paths and their bytes at the base `rev`): each is present
/// now, byte for byte.
pub fn unchanged(repo: &Repo, rev: &str, records: &[(String, Vec<u8>)], out: &mut Vec<Refusal>) {
    for (path, bytes) in records {
        match repo.read(path, bytes.len() as u64) {
            Ok(Some(now)) if now == *bytes => {}
            Ok(Some(_)) | Err(_) => out.push(Refusal::new(Rule::AppendOnly, path.clone(), format!("changed since {rev}: records are never changed"))),
            Ok(None) => out.push(Refusal::new(Rule::AppendOnly, path.clone(), format!("present at {rev} and gone now: records are never removed"))),
        }
    }
}

/// The ledger entry of the pack file `path`, or its refusals (see the [module](self) docs).
fn entry(
    repo: &Repo,
    registry: &Registry,
    approvals: &Approvals,
    hashes: &BTreeMap<&str, (Sha256, &[u8])>,
    path: &str,
    bytes: &[u8],
    out: &mut Vec<Refusal>,
) -> Option<LedgerEntry> {
    let Some(r) = approvals.newest(path) else {
        out.push(Refusal::new(Rule::Binding, path, "no receipt approves it: accept it first"));
        return None;
    };
    let sha = hashes.get(path).map_or_else(|| Sha256::of(bytes), |h| h.0);
    let before = out.len();
    if sha != r.output_sha256 {
        out.push(Refusal::new(
            Rule::Binding,
            path,
            format!("its bytes are not the ones receipt {} approved as revision {}: accept a new revision", r.id, r.revision),
        ));
    }
    match &r.identity {
        Identity::Generated { generator, version, seed, params_sha256 } => {
            rebuild_generated(repo, registry, r, (generator.as_str(), version.get(), *seed, params_sha256), out);
        }
        Identity::Derived { transform, version, inputs } => {
            let mut read: Vec<(&str, std::borrow::Cow<'_, [u8]>)> = Vec::with_capacity(inputs.len());
            for input in inputs {
                match (&input.path, &input.pipeline) {
                    (Some(p), _) => match hashes.get(p.as_str()) {
                        Some((now, input_bytes)) if *now == input.sha256 => read.push((p.as_str(), (*input_bytes).into())),
                        Some(_) => out.push(Refusal::new(
                            Rule::Binding,
                            path,
                            format!("its input {p} changed since receipt {} approved it: accept a new revision of it", r.id),
                        )),
                        None => out.push(Refusal::new(Rule::Binding, path, format!("its input {p} is not in the pack"))),
                    },
                    (None, Some(p)) => match pipeline_input(repo, p) {
                        Ok(Some(bytes)) if Sha256::of(&bytes) == input.sha256 => read.push((p.as_str(), bytes.into())),
                        Ok(Some(_)) => out.push(Refusal::new(
                            Rule::Binding,
                            path,
                            format!("its pipeline input {p} changed since receipt {} approved it: accept a new revision of it", r.id),
                        )),
                        Ok(None) => out.push(Refusal::new(Rule::Rebuild, path, format!("its pipeline input {p} is not there"))),
                        Err(refusal) => out.push(refusal),
                    },
                    (None, None) => out.push(Refusal::new(Rule::Rebuild, path, "an input from another pack: such inputs are not rebuilt yet")),
                }
            }
            if read.len() == inputs.len() {
                let read: Vec<(&str, &[u8])> = read.iter().map(|(p, b)| (*p, b.as_ref())).collect();
                rebuild_derived(registry, r, (transform.as_str(), version.get()), &read, out);
            }
        }
        Identity::Authored => approvable(path, bytes, out),
    }
    if out.len() > before {
        return None;
    }
    let kind = match r.identity {
        Identity::Generated { .. } => AssetKind::Generated,
        Identity::Authored => AssetKind::Authored,
        Identity::Derived { .. } => AssetKind::Derived,
    };
    let (generator, params_sha256, transform, inputs) = match &r.identity {
        Identity::Generated { generator, version, seed, params_sha256 } => {
            (Some(GeneratorRef { id: generator.clone(), version: *version, seed: *seed }), Some(*params_sha256), None, None)
        }
        Identity::Derived { transform, version, inputs } => (None, None, Some(TransformRef { id: transform.clone(), version: *version }), Some(inputs.clone())),
        Identity::Authored => (None, None, None, None),
    };
    let entry = LedgerEntry {
        path: path.to_owned(),
        sha256: sha,
        licence: r.licence.clone(),
        authors: r.authors.clone(),
        kind,
        revision: r.revision,
        since: None,
        replaces: None,
        receipt: Some(EntryReceipt { id: r.id, on: r.on }),
        generator,
        params_sha256,
        method: r.method.clone(),
        transform,
        inputs,
        render: None,
    };
    match entry.validate() {
        Ok(()) => Some(entry),
        Err(e) => {
            out.push(Refusal::new(Rule::Coverage, path, format!("its entry is not complete: {e}")));
            None
        }
    }
}

/// A pipeline input's bytes (`None` when it is not there): a plain repository path under
/// `pipelines/` and the policy's input roots, read through the input checks (rule 8), up to
/// `accept`'s largest file.
fn pipeline_input(repo: &Repo, p: &str) -> Result<Option<Vec<u8>>, Refusal> {
    if !p.starts_with(fantasymapcraft_pack::PIPELINE_ROOT) {
        return Err(Refusal::new(Rule::Inputs, p, "a pipeline input is a repository path under pipelines/"));
    }
    plain_path(p).map_err(|why| Refusal::new(Rule::Inputs, p, why))?;
    repo.read(p, crate::accept::MAX_FILE_BYTES)
}

/// Rule 6 for a generated file: the generator at the approved version, from the snapshot named,
/// draws exactly the approved bytes for the seed (that the file is those bytes is rule 2's).
fn rebuild_generated(repo: &Repo, registry: &Registry, r: &Receipt, (id, version, seed, params): (&str, u32, u64, &Sha256), out: &mut Vec<Refusal>) {
    let path = r.asset.as_str();
    let Some(generator) = registry.generator(id) else {
        out.push(Refusal::new(Rule::Rebuild, path, format!("no generator `{id}` in this tool to rebuild it with")));
        return;
    };
    if generator.version != version {
        out.push(Refusal::new(
            Rule::Rebuild,
            path,
            format!("approved from {id} version {version}, which is now version {}: draw it again (gen, sheet) and accept a new revision", generator.version),
        ));
        return;
    }
    let file = Snapshot::path(params);
    let snapshot = match repo.read(&file, MAX_SNAPSHOT_BYTES) {
        Ok(Some(b)) if Sha256::of(&b) != *params => {
            out.push(Refusal::new(Rule::AppendOnly, file, "its bytes are not the hash it is named by: a snapshot is never changed"));
            return;
        }
        Ok(Some(b)) => b,
        Ok(None) => {
            out.push(Refusal::new(Rule::Rebuild, path, format!("its parameter snapshot {file} is not there")));
            return;
        }
        Err(e) => {
            out.push(e);
            return;
        }
    };
    let snapshot = match Snapshot::read(&snapshot) {
        Ok(s) if s.generator == id && s.version == version => s,
        Ok(s) => {
            out.push(Refusal::new(Rule::Binding, path, format!("its snapshot is for {} version {}, not {id} version {version}", s.generator, s.version)));
            return;
        }
        Err(e) => {
            out.push(Refusal::new(Rule::Rebuild, path, e.to_string()));
            return;
        }
    };
    let drawn = generator.run(&snapshot.params, Seed(seed)).and_then(|symbol| {
        let c = crate::generators::Candidate { slot: String::new(), generator: generator.id, version, seed: Seed(seed), symbol };
        c.to_bytes()
    });
    match drawn {
        Ok(drawn) if Sha256::of(&drawn) == r.output_sha256 => {}
        Ok(_) => out.push(Refusal::new(
            Rule::Rebuild,
            path,
            format!("{id} version {version} draws other bytes now than receipt {} approved: bump its VERSION and approve a new revision", r.id),
        )),
        Err(e) => out.push(Refusal::new(Rule::Rebuild, path, format!("{id} could not draw it again: {e}"))),
    }
}

/// Rule 6 for a derived file: the transform at the approved version makes exactly the approved
/// bytes from its inputs as they are now (whose hashes were checked to be the approved ones).
fn rebuild_derived(registry: &Registry, r: &Receipt, (id, version): (&str, u32), inputs: &[(&str, &[u8])], out: &mut Vec<Refusal>) {
    let path = r.asset.as_str();
    let Some(transform) = registry.transform(id) else {
        out.push(Refusal::new(Rule::Rebuild, path, format!("no transform `{id}` in this tool to rebuild it with")));
        return;
    };
    if transform.version != version {
        out.push(Refusal::new(
            Rule::Rebuild,
            path,
            format!("approved from {id} version {version}, which is now version {}: accept a new revision", transform.version),
        ));
        return;
    }
    match (transform.run)(path, inputs) {
        Ok(made) if Sha256::of(&made) == r.output_sha256 => {}
        Ok(_) => out.push(Refusal::new(
            Rule::Rebuild,
            path,
            format!("{id} version {version} makes other bytes now than receipt {} approved: bump its version and approve a new revision", r.id),
        )),
        Err(e) => out.push(Refusal::new(Rule::Rebuild, path, format!("{id} could not make it again: {e}"))),
    }
}

/// What [`check()`] found: the assembly, the ledger on disk against it, and the art relations.
#[derive(Clone, Debug)]
pub struct PackCheck {
    pub assembly: Assembly,
    /// The art relations, when the pack's files could be read.
    pub art: Option<Report>,
}

impl PackCheck {
    pub fn passed(&self) -> bool {
        self.assembly.refusals.is_empty() && self.art.as_ref().is_some_and(Report::passed)
    }

    pub fn lines(&self) -> Vec<String> {
        let mut lines = self.assembly.lines();
        match &self.art {
            Some(art) => {
                lines.push("art (E6):".to_owned());
                lines.extend(art.lines().into_iter().map(|l| format!("  {l}")));
            }
            None => lines.push("art (E6): not run: the pack's files could not be read".to_owned()),
        }
        lines
    }
}

/// `build`: [`assemble`], then write `packs/<id>/ledger.toml` when nothing is refused (left as it
/// is when already so). Refused, with every cause, otherwise.
pub fn build(repo: &Repo, registry: &Registry, pack: &PackId, base: Option<&Base>) -> Result<Assembly, Error> {
    let assembly = assemble(repo, registry, pack, base)?;
    if !assembly.refusals.is_empty() {
        return Err(Error::Refused { what: format!("build {pack}"), refusals: assembly.refusals });
    }
    let mut assembly = assembly;
    if assembly.on_disk.as_deref() != Some(assembly.ledger_bytes.as_slice()) {
        let out = repo.writer(PACKS_DIR)?;
        let file = out.file(&out.path().join(pack.as_str()).join(LEDGER_PATH))?;
        std::fs::write(&file, &assembly.ledger_bytes).map_err(|e| Error::Io { path: file.display().to_string(), detail: e.to_string() })?;
        assembly.wrote = true;
    }
    Ok(assembly)
}

/// `check packs/<id>`: [`assemble`] without writing, the ledger on disk held to the one derived,
/// and the pack's symbols held to `check`'s relations (E6).
pub fn check(repo: &Repo, registry: &Registry, pack: &PackId, base: Option<&Base>) -> Result<PackCheck, Error> {
    let mut assembly = assemble(repo, registry, pack, base)?;
    if !assembly.listed {
        // Nothing was read: neither the ledger nor the art can be compared (said in `not_run`).
        return Ok(PackCheck { assembly, art: None });
    }
    let found = on_disk(&assembly, repo);
    assembly.refusals.extend(found);
    let staged = crate::accept::staged(pack);
    match repo.input(&staged) {
        Ok(full) if std::fs::symlink_metadata(&full).is_ok() => assembly.refusals.push(Refusal::new(
            Rule::AppendOnly,
            staged,
            "a staged approvals file an interrupted `accept` left: it approves nothing; the next `accept` removes it, or remove it by hand",
        )),
        Ok(_) => {}
        Err(r) => assembly.refusals.push(r),
    }
    let inputs: Vec<Input> = assembly
        .files
        .iter()
        .filter(|(p, _)| p.starts_with("symbols/"))
        .map(|(p, b)| Input { source: format!("{}/{p}", pack_dir(pack)), bytes: b.clone() })
        .collect();
    let art = Some(check::check_symbols(&inputs, &Rules::default()));
    Ok(PackCheck { assembly, art })
}

/// The ledger on disk against the one derived: each entry missing, extra, listed twice, with
/// another hash, a licence the policy does not allow, or a field its receipt does not give, then
/// any other difference in its text.
fn on_disk(a: &Assembly, repo: &Repo) -> Vec<Refusal> {
    let file = format!("{}/{LEDGER_PATH}", pack_dir(&a.pack));
    let mut out = Vec::new();
    let Some(bytes) = &a.on_disk else {
        out.push(Refusal::new(Rule::Coverage, file, "no ledger: run `build`"));
        return out;
    };
    if *bytes == a.ledger_bytes {
        return out;
    }
    let limits = PackLimits::default();
    if bytes.len() as u64 > limits.max_ledger_bytes {
        out.push(Refusal::new(Rule::Readable, file, format!("more than {} bytes", limits.max_ledger_bytes)));
        return out;
    }
    let parsed = std::str::from_utf8(bytes).ok().and_then(|t| toml::from_str::<toml::Table>(t).ok());
    let Some(table) = parsed else {
        out.push(Refusal::new(Rule::Readable, file, "not a TOML file"));
        return out;
    };
    let value = toml::Value::Table(table);
    origin(&value, &file, true, &mut out);
    if !out.is_empty() {
        return out;
    }
    let earlier = toml::Value::try_from(&a.ledger.earlier).ok();
    let listed = value.get("earlier").and_then(toml::Value::as_array).filter(|l| !l.is_empty());
    if listed != earlier.as_ref().and_then(toml::Value::as_array).filter(|l| !l.is_empty()) {
        out.push(Refusal::new(
            Rule::Binding,
            format!("{file}: earlier"),
            "the earlier versions it lists are not those of the pack's history: run `build` with the same --base",
        ));
    }
    let mut disk: BTreeMap<String, toml::Value> = BTreeMap::new();
    for item in value.get("entry").and_then(toml::Value::as_array).into_iter().flatten() {
        let path = item.get("path").and_then(toml::Value::as_str).unwrap_or_default().to_owned();
        if disk.insert(path.clone(), sorted(item.clone())).is_some() {
            out.push(Refusal::new(Rule::Coverage, format!("{file}: {path}"), "listed more than once: a file has exactly one entry"));
        }
    }
    let files: BTreeMap<&str, Sha256> = a.files.iter().map(|(p, b)| (p.as_str(), Sha256::of(b))).collect();
    let derived: BTreeMap<&str, &LedgerEntry> = a.ledger.entries.iter().map(|e| (e.path.as_str(), e)).collect();
    for (path, item) in &disk {
        let subject = format!("{file}: {path}");
        if !files.contains_key(path.as_str()) {
            out.push(Refusal::new(Rule::Coverage, subject, "an entry for a file the pack does not have"));
            continue;
        }
        // A file refused above already says why its entry cannot be derived.
        let Some(expected) = derived.get(path.as_str()) else { continue };
        let expected = match toml::Value::try_from(*expected).map(sorted) {
            Ok(expected) => expected,
            Err(e) => {
                out.push(Refusal::new(Rule::Binding, subject, format!("the entry `build` derives could not be written to compare with: {e}")));
                continue;
            }
        };
        for field in ENTRY_FIELDS {
            let (have, want) = (item.get(field), expected.get(field));
            if have == want {
                continue;
            }
            let (rule, why) = match field {
                "sha256" => (Rule::Coverage, "its hash is not the file's".to_owned()),
                "licence" if !have.and_then(toml::Value::as_str).is_some_and(|l| repo.policy().licences.iter().any(|p| p == l)) => {
                    (Rule::Coverage, format!("its licence is not one the policy allows ({})", repo.policy().licences.join(", ")))
                }
                "since" | "replaces" => {
                    (Rule::Binding, format!("its `{field}` is not what the pack's earlier versions give: run `build` with the same --base"))
                }
                "kind" if have.is_none() => {
                    (Rule::Origin, format!("it names no `kind`, so it is of unknown origin; the kinds are {}", crate::rules::KINDS.join(", ")))
                }
                _ => (Rule::Binding, format!("`{field}` is not what its receipt approved")),
            };
            out.push(Refusal::new(rule, subject.clone(), why));
        }
        if let Some(extra) = item.as_table().and_then(|t| t.keys().find(|k| !ENTRY_FIELDS.contains(&k.as_str()))) {
            out.push(Refusal::new(Rule::Coverage, subject, format!("`{extra}` is no field of an entry")));
        }
    }
    for path in files.keys().filter(|p| !disk.contains_key(**p)) {
        out.push(Refusal::new(Rule::Coverage, format!("{file}: {path}"), "the file has no entry"));
    }
    // With every file's entry derived, any other difference is in the text; a file refused above
    // already says why its entry cannot be compared.
    if out.is_empty() && a.ledger.entries.len() == a.files.len() {
        out.push(Refusal::new(Rule::Binding, file, "not as `build` writes it (order, comments or spelling): run `build`"));
    }
    out
}

impl Base {
    /// The records at commit `rev` of the repository, read with git: `pack`'s approvals file, its
    /// contents in the commit's history and every snapshot and sheet, each refused past its size before it is read. `rev` is a
    /// commit, branch or tag name with `~` and `^` steps; other forms (reflog and upstream ones
    /// such as `HEAD@{1}` and `@{u}`) are refused, and so is a repository root that is not the
    /// top of a git checkout.
    pub fn from_git(repo: &Repo, rev: &str, pack: &PackId) -> Result<Base, Error> {
        let mut base = Base::records_at(repo, rev, pack)?;
        base.versions = Some(Versions::from_git(repo, &commit(repo.root(), rev)?, pack)?);
        Ok(base)
    }

    fn records_at(repo: &Repo, rev: &str, pack: &PackId) -> Result<Base, Error> {
        let approvals_path = receipt::path(pack);
        let (rev, files) = read_at(repo, rev, &[SNAPSHOTS_DIR, SHEETS_DIR, &approvals_path])?;
        let mut base = Base { rev, ..Base::default() };
        for (name, bytes) in files {
            if name == approvals_path {
                base.approvals = Some(bytes);
            } else {
                base.records.push((name, bytes));
            }
        }
        Ok(base)
    }

    /// The base `check packs/<id>` takes when given none: `HEAD`, when the repository root is the
    /// top of a git checkout with a commit, so a record changed in place and not yet committed is
    /// refused. `None` otherwise (no git, not a checkout, no commit yet): rule 1 is then reported
    /// as not run. It has no versions: a branch's own history holds its work in progress, which no
    /// map names.
    pub fn head(repo: &Repo, pack: &PackId) -> Result<Option<Base>, Error> {
        let root = repo.root();
        let has_head = top_of_checkout(root) && git_output(root, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]).is_ok_and(|o| o.status.success());
        if has_head { Base::records_at(repo, "HEAD", pack).map(Some) } else { Ok(None) }
    }
}

/// Repository paths and their bytes.
type Files = Vec<(String, Vec<u8>)>;

/// The records of every pack at a base commit, for the whole repository's rule 1
/// (`crate::assets`): each approvals file (`pipelines/approvals/<pack>.toml`) by its path, and every
/// other record (snapshots, sheets, anything else in the record folders) with its bytes.
#[derive(Clone, Debug, Default)]
pub struct History {
    pub rev: String,
    pub approvals: BTreeMap<String, Vec<u8>>,
    pub records: Vec<(String, Vec<u8>)>,
    /// Each pack's contents in the commit's history, for the packs it has an approvals file of.
    pub versions: BTreeMap<PackId, Versions>,
}

impl History {
    /// The records at commit `rev`, read with git, each refused past its size before it is read
    /// (the forms of `rev` as [`Base::from_git`]).
    pub fn from_git(repo: &Repo, rev: &str) -> Result<History, Error> {
        let (shown, files) = read_at(repo, rev, &[receipt::APPROVALS_DIR, SNAPSHOTS_DIR])?;
        let mut history = History { rev: shown, ..History::default() };
        for (name, bytes) in files {
            if is_approvals_file(&name) {
                history.approvals.insert(name, bytes);
            } else {
                history.records.push((name, bytes));
            }
        }
        let at = commit(repo.root(), rev)?;
        for path in history.approvals.keys() {
            let id = path.rsplit('/').next().and_then(|file| file.strip_suffix(".toml")).and_then(|id| PackId::new(id).ok());
            if let Some(id) = id {
                history.versions.insert(id.clone(), Versions::from_git(repo, &at, &id)?);
            }
        }
        Ok(history)
    }

    /// The base one pack's check compares with: its approvals file at the commit. The other
    /// records are compared once, for the whole repository, not per pack.
    pub fn base(&self, pack: &PackId) -> Base {
        Base {
            rev: self.rev.clone(),
            approvals: self.approvals.get(&receipt::path(pack)).cloned(),
            records: Vec::new(),
            versions: Some(self.versions.get(pack).cloned().unwrap_or_default()),
        }
    }
}

/// Whether the repository path `name` is an approvals file: `pipelines/approvals/<name>.toml`, not
/// in a folder below it.
pub fn is_approvals_file(name: &str) -> bool {
    name.strip_prefix(receipt::APPROVALS_DIR).and_then(|rest| rest.strip_prefix('/')).is_some_and(|file| !file.contains('/') && file.ends_with(".toml"))
}

/// The files at commit `rev` below (or at) `paths`, read with git, each refused past its size
/// before it is read and all past [`MAX_BASE_BYTES`]; and the rev as given with the commit it
/// named, for reports. `rev` is a commit, branch or tag name with `~` and `^` steps; other forms
/// (reflog and upstream ones such as `HEAD@{1}` and `@{u}`) are refused, and so is a repository
/// root that is not the top of a git checkout.
fn read_at(repo: &Repo, rev: &str, paths: &[&str]) -> Result<(String, Files), Error> {
    if rev.is_empty() || rev.starts_with('-') || !rev.bytes().all(|b| b.is_ascii_alphanumeric() || b"._/~^-".contains(&b)) {
        return Err(Error::Usage(format!(
            "--base `{rev}`: not a revision (a commit, branch or tag name with ~ and ^ steps; reflog and upstream forms are refused)"
        )));
    }
    let root = repo.root();
    if !top_of_checkout(root) {
        return Err(Error::Usage(format!("--base {rev}: {} is not the top of a git checkout", root.display())));
    }
    let commit = commit(root, rev)?;
    let mut args = vec!["ls-tree", "-r", "-z", "--name-only", commit.as_str(), "--"];
    args.extend_from_slice(paths);
    let listed = git(root, &args)?;
    let names: Vec<String> = listed.split(|&b| b == 0).filter(|n| !n.is_empty()).map(|n| String::from_utf8_lossy(n).into_owned()).collect();
    if names.len() > 3 * MAX_RECORDS {
        return Err(Error::Usage(format!("--base {rev}: more than {} records", 3 * MAX_RECORDS)));
    }
    // The rev as given and the commit it named, so a report says which commit it compared with.
    let shown = format!("{rev} ({})", commit.chars().take(7).collect::<String>());
    let mut out = Vec::with_capacity(names.len());
    let mut total = 0u64;
    for name in names {
        let spec = format!("{commit}:{name}");
        let size = git(root, &["cat-file", "-s", &spec])?;
        let size: u64 = String::from_utf8_lossy(&size).trim().parse().map_err(|_| Error::Usage(format!("--base {rev}: git gave no size for {name}")))?;
        let max = if is_approvals_file(&name) {
            receipt::MAX_APPROVALS_BYTES
        } else if name.starts_with(SNAPSHOTS_DIR) {
            MAX_SNAPSHOT_BYTES
        } else {
            MAX_SHEET_BYTES
        };
        total = total.saturating_add(size);
        if size > max || total > MAX_BASE_BYTES {
            return Err(Error::Usage(format!("--base {rev}: {name} is more than {max} bytes, or the records more than {MAX_BASE_BYTES} in all")));
        }
        out.push((name.clone(), git(root, &["cat-file", "blob", &spec])?));
    }
    Ok((shown, out))
}

/// The full id of the commit `rev` names, whose form [`read_at`] checked.
fn commit(root: &Path, rev: &str) -> Result<String, Error> {
    let found = git_output(root, &["rev-parse", "--verify", "--quiet", &format!("{rev}^{{commit}}")])?;
    if !found.status.success() {
        return Err(Error::Usage(format!("--base {rev}: no commit `{rev}` in this repository")));
    }
    Ok(String::from_utf8_lossy(&found.stdout).trim().to_owned())
}

/// Whether `root` is the top of a git checkout (git runs and says so).
fn top_of_checkout(root: &Path) -> bool {
    let top = git(root, &["rev-parse", "--show-toplevel"]).ok().map(|o| PathBuf::from(String::from_utf8_lossy(&o).trim()));
    top.and_then(|t| t.canonicalize().ok()).is_some_and(|t| t == root)
}

/// Variables that point git at the caller's repository instead of `root`'s.
const GIT_VARS: [&str; 7] =
    ["GIT_DIR", "GIT_INDEX_FILE", "GIT_WORK_TREE", "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_COMMON_DIR", "GIT_CEILING_DIRECTORIES"];

/// `git -C root args…` run, or why it could not run.
fn git_output(root: &Path, args: &[&str]) -> Result<Output, Error> {
    git_command(root, args).output().map_err(|e| Error::Usage(format!("git could not run: {e}")))
}

fn git_command(root: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(root).args(args);
    // Cut off from the caller's repository (a hook's `GIT_DIR` or `GIT_INDEX_FILE`), as xtask does.
    for var in GIT_VARS {
        cmd.env_remove(var);
    }
    cmd
}

/// The bytes of the blobs `ids` (full ids), read in one git process, at most `max` of them in all.
pub(crate) fn git_blobs(root: &Path, ids: &[&str], max: u64) -> Result<BTreeMap<String, Vec<u8>>, Error> {
    let failed = |why: &str| Error::Usage(format!("git cat-file: {why}"));
    let mut child = git_command(root, &["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| Error::Usage(format!("git could not run: {e}")))?;
    let (input, output) = (child.stdin.take().ok_or_else(|| failed("no input"))?, child.stdout.take().ok_or_else(|| failed("no output"))?);
    let asked: String = ids.iter().map(|id| format!("{id}\n")).collect();
    let read = std::thread::scope(|s| {
        // Written beside the reading: git answers before it has read every id.
        s.spawn(move || {
            let mut input = input;
            // A git that stopped reading is seen below, by the blob it does not give.
            let _ = input.write_all(asked.as_bytes());
        });
        let mut output = std::io::BufReader::new(output);
        let (mut out, mut total) = (BTreeMap::new(), 0u64);
        for id in ids {
            let mut head = String::new();
            output.by_ref().take(256).read_line(&mut head).map_err(|e| failed(&e.to_string()))?;
            let size = head.trim_end().strip_prefix(id).and_then(|rest| rest.strip_prefix(" blob ")).and_then(|n| n.parse::<u64>().ok());
            let size = size.ok_or_else(|| failed(&format!("no file {id}")))?;
            total = total.saturating_add(size);
            if total > max {
                return Err(failed(&format!("more than {max} bytes in all")));
            }
            let mut bytes = Vec::new();
            // Its bytes, then a line end.
            output.by_ref().take(size + 1).read_to_end(&mut bytes).map_err(|e| failed(&e.to_string()))?;
            if bytes.len() as u64 != size + 1 || bytes.pop() != Some(b'\n') {
                return Err(failed(&format!("{id} came short")));
            }
            out.insert((*id).to_owned(), bytes);
        }
        Ok(out)
    });
    let ended = child.wait().map_err(|e| failed(&e.to_string()))?;
    let read = read?;
    if ended.success() { Ok(read) } else { Err(failed("it failed")) }
}

/// `git -C root args…`'s standard output, or why it failed.
pub(crate) fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>, Error> {
    let output = git_output(root, args)?;
    if !output.status.success() {
        return Err(Error::Usage(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&output.stderr).trim())));
    }
    Ok(output.stdout)
}
