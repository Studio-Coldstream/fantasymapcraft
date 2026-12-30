//! `accept`: approvals become receipts (R4 plan §3.1, §3.4).
//!
//! - [`generated`]: cells of a reviewed sheet. The sheet must be exactly the one the theme's
//!   candidates draw now (so the cells are what the reviewer saw), and each candidate exactly
//!   what its generator, at its current version, draws from the slot's parameter snapshot for
//!   its seed (so the approval binds an output the record can rebuild). The snapshot is kept in
//!   `pipelines/snapshots/`, the sheet in `pipelines/approvals/sheets/`, both named by their
//!   hash, and each symbol is placed in `packs/<pack>/symbols/<id>.toml`.
//! - [`authored`]: a file written by hand in `packs/<pack>/`, approved with its pull request and
//!   a one-line method.
//! - [`derived`]: a file a transform makes from other files of the pack, or from pipeline files
//!   (repository paths under `pipelines/`, read through the input checks); `accept` makes it,
//!   writes it into the pack and records the inputs' hashes.
//! - [`palettes`]: a theme's palettes into the pack, both derived: the Colour palette by
//!   `palette.srgb` from the theme's palette snapshot, kept in `pipelines/snapshots/` and named by
//!   its hash (never the editable theme file, R4 plan §3.3), and its Print palette, if it has one,
//!   by `palette.print` from the Colour palette; and each of the theme's other looks (`[looks.*]`,
//!   Pencil's Ink) by `palette.srgb` from a palette snapshot of its own. Palettes that break a
//!   relation of `check palette` (E7) are refused.
//!
//! Each appends its receipts to `pipelines/approvals/<pack>.toml` (ids and each path's revisions
//! continuing from the file's, so the old bytes stay as they were). Everything is checked before
//! anything is written: the receipts old and new together (rules 3, 4, 5, 7, 8, so an identity
//! that once approved other bytes, bytes a path's newest revision already approves, a kind other
//! than the path's earlier one or than §3.3's table gives it, is refused), a snapshot or sheet
//! already kept with other bytes (rule 1), every path read (rule 8), and the file approved by
//! hand or made (`rules::approvable`: LF line endings, TOML naming no model or prompt).
//! `build` then writes the pack's ledger from the receipts.

use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::Path;

use fantasymapcraft_base::Seed;
use fantasymapcraft_pack::{CalendarDate, DerivedInput, ItemId, PIPELINE_ROOT, PackId, PackLimits, Sha256, read_symbol};

use crate::Error;
use crate::generators::{Candidate, Theme};
use crate::ledger::{MAX_SHEET_BYTES, PACKS_DIR, Registry, pack_dir};
use crate::policy::Repo;
use crate::receipt::{self, APPROVALS_DIR, Approvals, Evidence, Identity, Receipt, SHEETS_DIR, Source};
use crate::rules::{Refusal, Rule, approvable, plain_path};
use crate::sheet::{self, MAX_CELLS};
use crate::snapshot::{SNAPSHOTS_DIR, Snapshot};
use crate::transform::Transform;

/// The largest file `authored` or `derived` reads, in bytes (a pack's largest file, a symbol).
pub const MAX_FILE_BYTES: u64 = 2 << 20;

/// Who approves, when and from where: what every receipt of one `accept` shares.
#[derive(Clone, Debug)]
pub struct Approval {
    /// A reviewer of the policy (`owner`, `coordinator`).
    pub by: String,
    pub on: CalendarDate,
    pub source: Source,
    /// The authors to record; the policy's when empty.
    pub authors: Vec<String>,
    /// An anchor sheet's approval (D77 Q4).
    pub anchor: bool,
}

/// What an `accept` wrote: its receipts and the repository paths of the files.
#[derive(Clone, Debug)]
pub struct Accepted {
    pub receipts: Vec<Receipt>,
    pub written: Vec<String>,
}

impl Accepted {
    pub fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self.written.iter().map(|p| format!("wrote {p}")).collect();
        for r in &self.receipts {
            lines.push(format!("receipt {}: {} revision {} ({}) by {} on {}", r.id, r.asset, r.revision, r.identity.kind(), r.by, r.on));
        }
        lines.push("run `build` to write the pack's ledger".to_owned());
        lines
    }
}

/// A file to write: the record folder it goes in, its path below it, its bytes, and whether it
/// is a record that must never change once kept (a snapshot or a sheet).
struct Write {
    root: &'static str,
    path: String,
    bytes: Vec<u8>,
    record: bool,
}

fn refused(what: String, refusals: Vec<Refusal>) -> Error {
    Error::Refused { what, refusals }
}

/// The staged approvals file `accept` writes before renaming it into place, from the repository
/// root.
pub fn staged(pack: &PackId) -> String {
    format!("{}.new", receipt::path(pack))
}

/// The receipt fields every kind shares.
fn receipt(
    approvals: &Approvals,
    new: &[Receipt],
    repo: &Repo,
    approval: &Approval,
    (asset, output): (String, Sha256),
    identity: Identity,
    evidence: Evidence,
) -> Receipt {
    let id = NonZeroU64::new(approvals.next_id().saturating_add(new.len() as u64)).unwrap_or(NonZeroU64::MIN);
    let before = new.iter().filter(|r| r.asset == asset).map(|r| r.revision.get()).max().or_else(|| approvals.newest(&asset).map(|r| r.revision.get()));
    let revision = NonZeroU32::new(before.map_or(1, |r| r.saturating_add(1))).unwrap_or(NonZeroU32::MIN);
    let policy = repo.policy();
    Receipt {
        id,
        asset,
        revision,
        output_sha256: output,
        identity,
        evidence,
        source: approval.source.clone(),
        by: approval.by.clone(),
        on: approval.on,
        anchor: approval.anchor,
        licence: policy.licences.first().cloned().unwrap_or_default(),
        authors: if approval.authors.is_empty() { policy.authors.clone() } else { approval.authors.clone() },
        method: None,
    }
}

/// Checks the receipts old and new together and the records against what is kept, then writes
/// the files and appends the receipts.
fn commit(repo: &Repo, what: String, approvals: &Approvals, mut refusals: Vec<Refusal>, new: Vec<Receipt>, writes: Vec<Write>) -> Result<Accepted, Error> {
    let all: Vec<Receipt> = approvals.receipts.iter().chain(&new).cloned().collect();
    refusals.extend(receipt::check(&all, repo.policy(), &receipt::path(&approvals.pack)));
    let mut kept = Vec::new();
    for (i, w) in writes.iter().enumerate().filter(|(_, w)| w.record) {
        let path = format!("{}/{}", w.root, w.path);
        match repo.read(&path, w.bytes.len() as u64) {
            Ok(Some(old)) if old == w.bytes => kept.push(i),
            Ok(Some(_)) => refusals.push(Refusal::new(Rule::AppendOnly, path, "already kept with other bytes: a record is never changed")),
            Err(r) if r.rule == Rule::Readable => {
                refusals.push(Refusal::new(Rule::AppendOnly, path, "already kept with other bytes: a record is never changed"))
            }
            Err(r) => refusals.push(r),
            Ok(None) => {}
        }
    }
    if !refusals.is_empty() {
        return Err(refused(what, refusals));
    }
    // The new approvals file is made, and read back, before anything is written.
    let bytes = approvals.appended(&new)?;
    let io = |path: &Path, e: std::io::Error| Error::Io { path: path.display().to_string(), detail: e.to_string() };
    let mut written = Vec::with_capacity(writes.len() + 1);
    for (_, w) in writes.iter().enumerate().filter(|(i, _)| !kept.contains(i)) {
        let out = repo.writer(w.root)?;
        let file = out.file(&w.path.split('/').fold(out.path().to_path_buf(), |p, c| p.join(c)))?;
        std::fs::write(&file, &w.bytes).map_err(|e| io(&file, e))?;
        written.push(format!("{}/{}", w.root, w.path));
    }
    let out = repo.writer(APPROVALS_DIR)?;
    let name = format!("{}.toml", approvals.pack);
    let file = out.file(&out.path().join(&name))?;
    let staged = out.file(&out.path().join(format!("{name}.new")))?;
    std::fs::write(&staged, &bytes).map_err(|e| io(&staged, e))?;
    std::fs::rename(&staged, &file).map_err(|e| io(&file, e))?;
    written.push(receipt::path(&approvals.pack));
    Ok(Accepted { receipts: new, written })
}

/// The pack's folder (it must exist and be an input) and its approvals, which must read. A
/// staged approvals file an interrupted `accept` left ([`staged`]) is removed first: it was never
/// renamed into place, so it approved nothing.
fn open(repo: &Repo, pack: &PackId, what: &str) -> Result<Approvals, Error> {
    let dir = pack_dir(pack);
    let full = repo.input(&dir).map_err(|r| refused(what.to_owned(), vec![r]))?;
    if !full.is_dir() {
        return Err(Error::Usage(format!("{dir}: no such pack folder; it starts with its pack.toml, written by hand")));
    }
    let stale = staged(pack);
    let found = repo.input(&stale).map_err(|r| refused(what.to_owned(), vec![r]))?;
    if std::fs::symlink_metadata(&found).is_ok() {
        let out = repo.writer(APPROVALS_DIR)?;
        let file = out.file(&out.path().join(format!("{pack}.toml.new")))?;
        std::fs::remove_file(&file).map_err(|e| Error::Io { path: stale, detail: e.to_string() })?;
    }
    let (approvals, refusals) = Approvals::read(repo, pack);
    if !refusals.is_empty() {
        return Err(refused(format!("{what}: the pack's approvals break the rules, so nothing is appended to them"), refusals));
    }
    Ok(approvals)
}

/// `accept THEME CELLS… --pack PACK --sheet FILE` (see the [module](self) docs). `candidates`
/// is the theme's candidates folder, `sheet` the reviewed sheet's repository path, `cells` its
/// numbers.
pub fn generated(repo: &Repo, theme: &Theme, candidates: &Path, sheet: &str, cells: &[u32], pack: &PackId, approval: &Approval) -> Result<Accepted, Error> {
    let what = format!("accept {} cells {cells:?} into {pack}", theme.id);
    let approvals = open(repo, pack, &what)?;
    let reject = |r: Refusal| refused(what.clone(), vec![r]);
    if cells.is_empty() || cells.len() > MAX_CELLS {
        return Err(Error::Usage(format!("accept takes 1 to {MAX_CELLS} cells")));
    }
    if let Some(n) = cells.iter().enumerate().find_map(|(i, n)| cells.get(..i).is_some_and(|before| before.contains(n)).then_some(n)) {
        return Err(Error::Usage(format!("cell {n} given twice")));
    }
    let candidates_rel = repo.argument(candidates).map_err(reject)?;
    let reviewed = repo.read(sheet, MAX_SHEET_BYTES).map_err(reject)?.ok_or_else(|| Error::Usage(format!("{sheet}: no such sheet")))?;
    // Every candidate the kept sheet draws is read again through the input checks, so a link
    // among them is refused rather than followed, and the sheet is drawn from those bytes.
    let limits = PackLimits::default();
    let mut entries = Vec::new();
    let mut on_disk = BTreeMap::new();
    for listed in sheet::read(candidates)? {
        let path = format!("{candidates_rel}/{}", listed.source);
        let bytes = repo.read(&path, limits.max_symbol_bytes).map_err(&reject)?.ok_or_else(|| Error::Usage(format!("{path}: went missing while read")))?;
        let symbol = read_symbol(&bytes, &limits).map_err(|error| Error::Candidate { path: path.clone(), error })?;
        entries.push(sheet::Entry { source: listed.source.clone(), symbol });
        on_disk.insert(listed.source, bytes);
    }
    let drawn = sheet::build_for(theme, &entries)?;
    if sheet::svg(&drawn)? != reviewed {
        return Err(reject(Refusal::new(Rule::Binding, sheet, "not the sheet the candidates draw now: run `sheet` again and review that one")));
    }
    let sheet_sha = Sha256::of(&reviewed);
    let mut new = Vec::with_capacity(cells.len());
    let mut writes = vec![Write { root: SHEETS_DIR, path: format!("{sheet_sha}.svg"), bytes: reviewed, record: true }];
    let mut refusals = Vec::new();
    for &n in cells {
        let cell = n
            .checked_sub(1)
            .and_then(|i| drawn.cells.get(i as usize))
            .ok_or_else(|| Error::Usage(format!("the sheet has no cell {n} (1 to {})", drawn.cells.len())))?;
        let subject = format!("cell {n} ({})", cell.source);
        let (slot, file) = cell.source.split_once('/').ok_or_else(|| Error::Usage(format!("{subject}: not in a slot's folder")))?;
        let slot = theme.slot(slot)?;
        let g = slot.generator;
        let named = file.strip_suffix(".toml").and_then(|stem| stem.rsplit_once('.')).and_then(|(head, seed)| {
            let (id, version) = head.rsplit_once(".v")?;
            Some((id, version.parse::<u32>().ok()?, seed.parse::<u64>().ok()?))
        });
        let Some((id, version, seed)) = named else {
            refusals.push(Refusal::new(Rule::Binding, subject, "its file is not named `<generator>.v<version>.<seed>.toml` as `gen` names it"));
            continue;
        };
        if id != g.id || version != g.version {
            refusals.push(Refusal::new(
                Rule::Rebuild,
                subject,
                format!("drawn by {id} version {version}; this slot is drawn by {} version {} now: run `gen` and `sheet` again", g.id, g.version),
            ));
            continue;
        }
        let snapshot_bytes = Snapshot::of(slot)?.to_bytes()?;
        let snapshot = Snapshot::read(&snapshot_bytes)?;
        let symbol = g.run(&snapshot.params, Seed(seed))?;
        let candidate = Candidate { slot: slot.id.to_string(), generator: g.id, version, seed: Seed(seed), symbol };
        let bytes = candidate.to_bytes()?;
        if on_disk.get(&cell.source) != Some(&bytes) {
            refusals.push(Refusal::new(
                Rule::Rebuild,
                subject,
                format!("not what {id} version {version} draws now for seed {seed}: run `gen` and `sheet` again"),
            ));
            continue;
        }
        let asset = format!("symbols/{}.toml", candidate.symbol.id());
        if new.iter().any(|r: &Receipt| r.asset == asset) {
            refusals.push(Refusal::new(Rule::Coverage, subject, format!("another cell also gives {asset}: one file, one approval")));
            continue;
        }
        let params_sha256 = Sha256::of(&snapshot_bytes);
        let identity = Identity::Generated {
            generator: ItemId::new(g.id).map_err(|e| Error::Usage(e.to_string()))?,
            version: NonZeroU32::new(version).ok_or_else(|| Error::Usage(format!("{id} has version 0")))?,
            seed,
            params_sha256,
        };
        let evidence = Evidence { sheet_sha256: Some(sheet_sha), cell: NonZeroU32::new(n), pr: None };
        new.push(receipt(&approvals, &new, repo, approval, (asset.clone(), Sha256::of(&bytes)), identity, evidence));
        writes.push(Write { root: SNAPSHOTS_DIR, path: format!("{params_sha256}.toml"), bytes: snapshot_bytes, record: true });
        writes.push(Write { root: PACKS_DIR, path: format!("{pack}/{asset}"), bytes, record: false });
    }
    // One snapshot serves every cell of its slot: keep it once.
    let mut seen: Vec<(&'static str, String)> = Vec::new();
    writes.retain(|w| {
        let key = (w.root, w.path.clone());
        let first = !seen.contains(&key);
        seen.push(key);
        first
    });
    commit(repo, what, &approvals, refusals, new, writes)
}

/// A file of the pack named by its path in it, read (rule 8 and [`MAX_FILE_BYTES`]).
fn pack_file(repo: &Repo, pack: &PackId, file: &str, what: &str) -> Result<Vec<u8>, Error> {
    plain_path(file).map_err(|why| refused(what.to_owned(), vec![Refusal::new(Rule::Inputs, file, why)]))?;
    let path = format!("{}/{file}", pack_dir(pack));
    repo.read(&path, MAX_FILE_BYTES).map_err(|r| refused(what.to_owned(), vec![r]))?.ok_or_else(|| Error::Usage(format!("{path}: no such file")))
}

/// `accept --pack PACK --file FILE --pr N --method TEXT` (see the [module](self) docs).
pub fn authored(repo: &Repo, pack: &PackId, file: &str, pr: u32, method: &str, approval: &Approval) -> Result<Accepted, Error> {
    let what = format!("accept {file} into {pack}");
    let approvals = open(repo, pack, &what)?;
    let bytes = pack_file(repo, pack, file, &what)?;
    let mut refusals = Vec::new();
    approvable(file, &bytes, &mut refusals);
    let evidence = Evidence { sheet_sha256: None, cell: None, pr: NonZeroU32::new(pr) };
    let mut r = receipt(&approvals, &[], repo, approval, (file.to_owned(), Sha256::of(&bytes)), Identity::Authored, evidence);
    r.method = Some(method.to_owned());
    commit(repo, what, &approvals, refusals, vec![r], Vec::new())
}

/// An input of a derived file, read (rule 8 and [`MAX_FILE_BYTES`]): a repository path under
/// `pipelines/` is a pipeline input, any other a file of the pack named by its path in it.
fn input_file(repo: &Repo, pack: &PackId, input: &str, what: &str) -> Result<(DerivedInput, Vec<u8>), Error> {
    if input.starts_with(PIPELINE_ROOT) {
        plain_path(input).map_err(|why| refused(what.to_owned(), vec![Refusal::new(Rule::Inputs, input, why)]))?;
        let bytes =
            repo.read(input, MAX_FILE_BYTES).map_err(|r| refused(what.to_owned(), vec![r]))?.ok_or_else(|| Error::Usage(format!("{input}: no such file")))?;
        Ok((DerivedInput { path: None, pack: None, pipeline: Some(input.to_owned()), sha256: Sha256::of(&bytes) }, bytes))
    } else {
        let bytes = pack_file(repo, pack, input, what)?;
        Ok((DerivedInput { path: Some(input.to_owned()), pack: None, pipeline: None, sha256: Sha256::of(&bytes) }, bytes))
    }
}

/// What a derived file is made by: its path in the pack, the transform's id, and its inputs, in
/// order: paths in the pack, or repository paths under `pipelines/` (pipeline inputs).
#[derive(Clone, Copy, Debug)]
pub struct Derivation<'a> {
    pub file: &'a str,
    pub transform: &'a str,
    pub inputs: &'a [String],
}

/// `accept --pack PACK --derive FILE --transform ID --input PATH… --pr N` (see the
/// [module](self) docs).
pub fn derived(repo: &Repo, registry: &Registry, pack: &PackId, made: Derivation<'_>, pr: u32, approval: &Approval) -> Result<Accepted, Error> {
    let Derivation { file, transform, inputs } = made;
    let what = format!("accept {file} into {pack}");
    let approvals = open(repo, pack, &what)?;
    plain_path(file).map_err(|why| refused(what.clone(), vec![Refusal::new(Rule::Inputs, file, why)]))?;
    let t = registry.transform(transform).ok_or_else(|| Error::Usage(format!("no transform `{transform}`")))?;
    if inputs.is_empty() || inputs.len() > 64 {
        return Err(Error::Usage("a derived file has 1 to 64 inputs".into()));
    }
    let read: Vec<(String, DerivedInput, Vec<u8>)> =
        inputs.iter().map(|p| input_file(repo, pack, p, &what).map(|(input, bytes)| (p.clone(), input, bytes))).collect::<Result<_, Error>>()?;
    let borrowed: Vec<(&str, &[u8])> = read.iter().map(|(p, _, b)| (p.as_str(), b.as_slice())).collect();
    let bytes = (t.run)(file, &borrowed)?;
    let identity = derived_identity(t, read.into_iter().map(|(_, input, _)| input).collect())?;
    let evidence = Evidence { sheet_sha256: None, cell: None, pr: NonZeroU32::new(pr) };
    let r = receipt(&approvals, &[], repo, approval, (file.to_owned(), Sha256::of(&bytes)), identity, evidence);
    let mut refusals = Vec::new();
    approvable(file, &bytes, &mut refusals);
    let writes = vec![Write { root: PACKS_DIR, path: format!("{pack}/{file}"), bytes, record: false }];
    commit(repo, what, &approvals, refusals, vec![r], writes)
}

fn derived_identity(t: &Transform, inputs: Vec<DerivedInput>) -> Result<Identity, Error> {
    Ok(Identity::Derived {
        transform: ItemId::new(t.id).map_err(|e| Error::Usage(e.to_string()))?,
        version: NonZeroU32::new(t.version).ok_or_else(|| Error::Usage(format!("{} has version 0", t.id)))?,
        inputs,
    })
}

/// `accept --pack PACK --palettes THEME --pr N` (see the [module](self) docs): the theme's palette
/// snapshot kept, `palettes/<id>.toml` made by `palette.srgb` from it and, when the theme has a
/// Print look, `palettes/<print>.toml` by `palette.print` from that; one receipt each, citing the
/// pull request. The transforms are `registry`'s.
pub fn palettes(repo: &Repo, registry: &Registry, pack: &PackId, theme: &str, pr: u32, approval: &Approval) -> Result<Accepted, Error> {
    let what = format!("accept the palettes of {theme} into {pack}");
    let approvals = open(repo, pack, &what)?;
    let (made, bytes) = crate::palette::load_with_bytes(repo, theme)?;
    // E7: only palettes that keep `check palette`'s relations go into a pack.
    let mut findings = crate::palette::check(&made.colour, made.print.as_ref());
    findings.extend(made.looks.iter().flat_map(|look| crate::palette::check(look, None)));
    if !findings.is_empty() {
        let found: Vec<String> = findings.iter().map(|f| format!("  {f}")).collect();
        return Err(Error::Broken(format!("{what}: the palettes break {} relation(s) of `check palette`\n{}", findings.len(), found.join("\n"))));
    }
    let snapshot = crate::palette::snapshot(&bytes)?.to_bytes()?;
    let snapshot_sha = Sha256::of(&snapshot);
    let snapshot_path = Snapshot::path(&snapshot_sha);
    let transform = |id: &str| registry.transform(id).ok_or_else(|| Error::Usage(format!("no transform `{id}`")));
    let srgb = transform(crate::transform::PALETTE_SRGB.id)?;
    let colour_file = format!("palettes/{}.toml", made.colour.id);
    let colour = (srgb.run)(&colour_file, &[(snapshot_path.as_str(), snapshot.as_slice())])?;
    let evidence = Evidence { sheet_sha256: None, cell: None, pr: NonZeroU32::new(pr) };
    let input = DerivedInput { path: None, pack: None, pipeline: Some(snapshot_path), sha256: snapshot_sha };
    let mut new =
        vec![receipt(&approvals, &[], repo, approval, (colour_file.clone(), Sha256::of(&colour)), derived_identity(srgb, vec![input])?, evidence.clone())];
    let mut refusals = Vec::new();
    approvable(&colour_file, &colour, &mut refusals);
    let mut writes = vec![Write { root: SNAPSHOTS_DIR, path: format!("{snapshot_sha}.toml"), bytes: snapshot, record: true }];
    if let Some(print_id) = &made.theme.palette.print_look {
        let print = transform(crate::transform::PALETTE_PRINT.id)?;
        let print_file = format!("palettes/{print_id}.toml");
        let printed = (print.run)(&print_file, &[(colour_file.as_str(), colour.as_slice())])?;
        approvable(&print_file, &printed, &mut refusals);
        let input = DerivedInput { path: Some(colour_file.clone()), pack: None, pipeline: None, sha256: Sha256::of(&colour) };
        let r = receipt(&approvals, &new, repo, approval, (print_file.clone(), Sha256::of(&printed)), derived_identity(print, vec![input])?, evidence.clone());
        new.push(r);
        writes.push(Write { root: PACKS_DIR, path: format!("{pack}/{print_file}"), bytes: printed, record: false });
    }
    writes.push(Write { root: PACKS_DIR, path: format!("{pack}/{colour_file}"), bytes: colour, record: false });
    // The theme's other looks (Pencil's Ink): each derived by `palette.srgb` from a snapshot of its
    // own, as the Colour palette is.
    for (look, snapshot) in made.looks.iter().zip(crate::palette::look_snapshots(&bytes)?) {
        let snapshot = snapshot.to_bytes()?;
        let snapshot_sha = Sha256::of(&snapshot);
        let snapshot_path = Snapshot::path(&snapshot_sha);
        let file = format!("palettes/{}.toml", look.id);
        let made_look = (srgb.run)(&file, &[(snapshot_path.as_str(), snapshot.as_slice())])?;
        approvable(&file, &made_look, &mut refusals);
        let input = DerivedInput { path: None, pack: None, pipeline: Some(snapshot_path), sha256: snapshot_sha };
        let r = receipt(&approvals, &new, repo, approval, (file.clone(), Sha256::of(&made_look)), derived_identity(srgb, vec![input])?, evidence.clone());
        new.push(r);
        writes.push(Write { root: SNAPSHOTS_DIR, path: format!("{snapshot_sha}.toml"), bytes: snapshot, record: true });
        writes.push(Write { root: PACKS_DIR, path: format!("{pack}/{file}"), bytes: made_look, record: false });
    }
    commit(repo, what, &approvals, refusals, new, writes)
}

/// The digest a receipt's `source` records: SHA-256 over the drawing code, every file under the
/// packtool's `src/gen/` and `src/hand/` and their folders (`src/gen/ink/`), each as its
/// `/`-separated path and bytes with their lengths, in path order. Recorded, not compared (R4
/// plan §10, finding 3).
pub fn code_digest() -> Result<Sha256, Error> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    let mut dirs: Vec<String> = vec!["gen".into(), "hand".into()];
    while let Some(dir) = dirs.pop() {
        let io = |e: std::io::Error| Error::Io { path: src.join(&dir).display().to_string(), detail: e.to_string() };
        for item in std::fs::read_dir(src.join(&dir)).map_err(io)? {
            let item = item.map_err(io)?;
            let kind = item.file_type().map_err(io)?;
            let name = format!("{dir}/{}", item.file_name().to_string_lossy());
            if kind.is_file() {
                files.push((name, item.path()));
            } else if kind.is_dir() && dirs.len() + files.len() < 4096 {
                dirs.push(name);
            }
        }
    }
    files.sort();
    let mut all = Vec::new();
    for (name, path) in files {
        let bytes = sheet::read_capped(&path, MAX_FILE_BYTES)?;
        for part in [name.as_bytes(), &bytes] {
            all.extend((part.len() as u64).to_le_bytes());
            all.extend_from_slice(part);
        }
    }
    Ok(Sha256::of(&all))
}
