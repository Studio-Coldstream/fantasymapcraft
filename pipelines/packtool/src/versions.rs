//! A pack's earlier versions, as a base commit's history holds them (#992): what `build` writes into
//! the ledger as `[[earlier]]` and each symbol's `since`, and `check` and `assets` hold it to.
//!
//! **The history** is every commit the base reaches, merged branches included. A merge train is a
//! fast-forward, so main's own line of commits holds a branch's work in progress, and what main held
//! before may be reached only through a merge's second parent: no line of it is "what was main". So
//! every different content the pack folder ever had is one earlier version, named by the version its
//! `pack.toml` gave and its content hash, several to a version where there were several. The record is
//! exact for each ([`fantasymapcraft_pack::Pack::same_drawing`]), so one from the middle of a branch
//! takes no symbol from the maps made with the others. A shallow clone lacks part of it and is
//! refused, never taken for the whole.
//!
//! - A pack whose version is **higher** than every one of the history lists every content.
//! - A pack still at the **base's version** must be the base's, byte for byte: a version already
//!   merged is never written anew, which would lose the maps that name it ([`Record::refusals`]: raise
//!   the version). Its record stays as merged, even where a later look at the history would list
//!   more, but each claim it makes is held to the history again, not taken from it.
//! - A symbol **drawn anew** takes the place of the earlier drawing of its id only where [`Redrawn`] says so
//!   (`pipelines/redrawn/<pack>.toml`): each step from the drawing a content had to the one the pack has now
//!   must be declared, at the version that made it, and the two must stand alike ([`redrawn::alike`]).
//! - **Without** a base there is no history to ask. The record on disk is kept while every file of the
//!   pack is as that ledger has it, and said not to be checked; once anything changed (a size in
//!   `pack.toml`, a palette, a drawing) it is dropped, and said to be.

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::sync::Arc;

use fantasymapcraft_pack::ledger::SYMBOLS_ROOT;
use fantasymapcraft_pack::{EarlierVersion, ItemId, Ledger, Pack, PackId, PackKey, PackLimits, Sha256, read_ledger};

use crate::Error;
use crate::ledger::{MAX_BASE_BYTES, git, git_blobs, pack_dir};
use crate::policy::Repo;
use crate::redrawn::{self, Redrawn};

/// The most commits that changed one pack a history may have.
const MAX_COMMITS: usize = 1 << 14;

/// A pack's contents in a base's history.
#[derive(Clone, Debug, Default)]
pub struct Versions {
    /// The pack at the base itself; `None` when it had none.
    pub at: Option<Arc<Pack>>,
    /// Every different content of the history, the base's own among them.
    pub contents: Vec<Arc<Pack>>,
    /// Contents this reader refuses, in words: no program that reads packs as this one does could
    /// make a map with them.
    pub unread: Vec<String>,
}

impl Versions {
    /// `pack`'s contents in the history of `commit` (a full commit id), read with git, their sizes
    /// checked before any is read.
    pub fn from_git(repo: &Repo, commit: &str, pack: &PackId) -> Result<Versions, Error> {
        let (root, dir) = (repo.root(), pack_dir(pack));
        let bad = |what: &str| Error::Usage(format!("the history of {dir}: {what}"));
        let text = |bytes: Vec<u8>| String::from_utf8(bytes).map_err(|_| bad("git gave a name that is not UTF-8"));
        if text(git(root, &["rev-parse", "--is-shallow-repository"])?)?.trim() != "false" {
            return Err(bad(
                "this clone is shallow, so the pack's earlier versions are not all here and maps made with them would lose their symbols: fetch the whole history first (git fetch --unshallow)",
            ));
        }
        // A commit's files: path in the pack and blob.
        let tree = |commit: &str| -> Result<Vec<(String, String)>, Error> {
            let listed = text(git(root, &["ls-tree", "-r", "-l", "-z", commit, "--", &dir])?)?;
            let limits = PackLimits::default();
            let (mut total, mut out) = (0u64, Vec::new());
            for line in listed.split('\0').filter(|l| !l.is_empty()) {
                let file = line.split_once('\t').and_then(|(about, path)| {
                    let mut about = about.split_ascii_whitespace().skip(2);
                    let (blob, size) = (about.next()?, about.next()?.parse::<u64>().ok()?);
                    Some((path.strip_prefix(&dir)?.strip_prefix('/')?, blob, size))
                });
                let (path, blob, size) = file.ok_or_else(|| bad("git listed something other than a file of the pack"))?;
                total = total.saturating_add(size);
                out.push((path.to_owned(), blob.to_owned()));
                if total > limits.max_total_bytes || out.len() as u64 > limits.max_files {
                    return Err(bad("a commit holds more than a pack may"));
                }
            }
            Ok(out)
        };
        // Full history: a merge that took one side whole still leads to the other side's commits.
        let commits = text(git(root, &["log", "--full-history", "--format=%H", commit, "--", &dir])?)?;
        if commits.lines().count() > MAX_COMMITS {
            return Err(bad("more commits than are read"));
        }
        let now = tree(commit)?;
        // Each content once, with the first commit found that has it.
        let mut trees: BTreeMap<Vec<(String, String)>, &str> = BTreeMap::new();
        for commit in commits.lines() {
            trees.entry(tree(commit)?).or_insert(commit);
        }
        trees.entry(now.clone()).or_insert(commit);
        let mut wanted: Vec<&str> = trees.keys().flatten().map(|(_, blob)| blob.as_str()).collect();
        wanted.sort_unstable();
        wanted.dedup();
        let blobs = git_blobs(root, &wanted, MAX_BASE_BYTES)?;
        let mut out = Versions::default();
        // A commit that took the pack away, or a base without it, holds none.
        for (files, commit) in trees.iter().filter(|(files, _)| !files.is_empty()) {
            let read: Option<Vec<(&str, &[u8])>> = files.iter().map(|(p, blob)| Some((p.as_str(), blobs.get(blob)?.as_slice()))).collect();
            match Pack::load(&read.ok_or_else(|| bad("git gave no bytes for a file"))?, &PackLimits::default()).map(Arc::new) {
                Ok(pack) => {
                    if *files == now {
                        out.at = Some(Arc::clone(&pack));
                    }
                    out.contents.push(pack);
                }
                Err(e) if *files == now => return Err(bad(&format!("the pack does not read there: {e}"))),
                Err(e) => out.unread.push(format!("{dir} at {}: {e}", commit.get(..7).unwrap_or(commit))),
            }
        }
        Ok(out)
    }
}

/// What the ledger says of earlier versions.
#[derive(Clone, Debug, Default)]
pub struct Record {
    pub earlier: Vec<EarlierVersion>,
    /// Each symbol's `since`, by path in the pack; those without one left out.
    pub since: BTreeMap<String, NonZeroU32>,
    /// Each symbol's `replaces`, by path in the pack; those without one left out.
    pub replaces: BTreeMap<String, NonZeroU32>,
    /// What is wrong with what is declared drawn anew, in words.
    pub redrawn: Vec<String>,
    /// Whether the ledger on disk had a record that could not be kept, as the pack changed and there is
    /// no base to derive it from.
    pub dropped: bool,
    /// Why the pack may not be built at this version, or its merged record is wrong, in words.
    pub refusals: Vec<String>,
}

impl Record {
    /// The record of the pack `files` make now (see the [module](self) docs). `on_disk` is its ledger as it
    /// is, asked only without `versions`. Empty for a pack that does not read, which the reader's own
    /// refusal names.
    pub fn of(files: &[(String, Vec<u8>)], versions: Option<&Versions>, on_disk: Option<&[u8]>, redrawn: &Redrawn) -> Record {
        let Some(versions) = versions else { return Record::unchecked(files, on_disk) };
        // Without its ledger, which is what is being made.
        let read: Vec<(&str, &[u8])> = files.iter().map(|(p, b)| (p.as_str(), b.as_slice())).collect();
        let Ok(now) = Pack::load(&read, &PackLimits::default()) else { return Record::default() };
        let version = now.manifest().version;
        if let Some(at) = versions.at.as_ref().filter(|at| at.manifest().version == version) {
            let mut record = Record::from_ledger(at.ledger());
            record.refusals = false_claims(at, &versions.contents);
            return record;
        }
        let mut record = Record::derived(&now, &versions.contents, redrawn);
        let newest = versions.contents.iter().map(|p| p.manifest().version).max().unwrap_or(0);
        if newest >= version {
            record.refusals.push(format!("version {newest} of the pack is in the base's history already: raise the version above it"));
        }
        record
    }

    fn from_ledger(ledger: Option<&Ledger>) -> Record {
        let Some(ledger) = ledger else { return Record::default() };
        let since = ledger.entries.iter().filter_map(|e| Some((e.path.clone(), e.since?)));
        let replaces = ledger.entries.iter().filter_map(|e| Some((e.path.clone(), e.replaces?)));
        Record { since: since.collect(), replaces: replaces.collect(), earlier: ledger.earlier.clone(), ..Record::default() }
    }

    /// The record of the ledger on disk while the pack's files are all as it has them.
    fn unchecked(files: &[(String, Vec<u8>)], on_disk: Option<&[u8]>) -> Record {
        let ledger = on_disk.and_then(|b| read_ledger(b, &PackLimits::default()).ok()).unwrap_or_default();
        let same = files.len() == ledger.entries.len() && files.iter().all(|(p, b)| ledger.entry(p).is_some_and(|e| e.sha256 == Sha256::of(b)));
        if same { Record::from_ledger(Some(&ledger)) } else { Record { dropped: !ledger.earlier.is_empty(), ..Record::default() } }
    }

    /// What the contents of a lower version say of `now`.
    fn derived(now: &Pack, contents: &[Arc<Pack>], redrawn: &Redrawn) -> Record {
        let mut before: Vec<(EarlierVersion, &Pack)> = contents
            .iter()
            .filter(|p| p.manifest().version < now.manifest().version)
            .filter_map(|p| {
                Some((
                    EarlierVersion { version: NonZeroU32::new(p.manifest().version)?, content_hash: p.content_hash(), other: Vec::new(), apart: Vec::new() },
                    &**p,
                ))
            })
            .collect();
        before.sort_by_key(|(e, _)| e.key());
        before.dedup_by_key(|(e, _)| e.key());
        let (mut since, mut replaces, mut wrong) = (BTreeMap::new(), BTreeMap::new(), redrawn.wrong_for(now));
        for symbol in now.symbols() {
            let same: Vec<bool> = before.iter().map(|(_, was)| was.same_drawing(now, symbol.id())).collect();
            let first = before.iter().zip(&same).find(|(_, same)| **same).map(|((e, _), _)| e.version);
            let steps = redrawn.steps(symbol.id());
            if !steps.is_empty() {
                match replaced(now, symbol.id(), &before, &steps) {
                    Ok(taken) => {
                        let from = before.iter().zip(&taken).find(|(_, taken)| **taken).map(|((e, _), _)| e.version);
                        for (k, (e, _)) in before.iter_mut().enumerate() {
                            let is = |of: &[bool]| of.get(k).copied().unwrap_or(false);
                            if from.is_some_and(|from| e.version >= from) && !is(&taken) && !is(&same) {
                                e.apart.push(symbol.id().clone());
                            }
                        }
                        replaces.extend(from.map(|from| (format!("{SYMBOLS_ROOT}{}.toml", symbol.id()), from)));
                    }
                    Err(why) => wrong.push(why),
                }
            }
            let Some(first) = first else { continue };
            since.insert(format!("{SYMBOLS_ROOT}{}.toml", symbol.id()), first);
            // In id order, as the symbols are.
            for ((e, _), _) in before.iter_mut().zip(same).filter(|((e, _), same)| !same && e.version >= first) {
                e.other.push(symbol.id().clone());
            }
        }
        Record { since, replaces, redrawn: wrong, earlier: before.into_iter().map(|(e, _)| e).collect(), ..Record::default() }
    }
}

/// Of which of the earlier contents `before`, in order of their versions, `now`'s symbol `id` takes the place, declared drawn
/// anew at the versions `steps`. A content's drawing leads to the next version's where that is the same, or where the next
/// version is one of the steps. Refused where one does not, as nobody said what becomes of it; where one that is replaced does
/// not stand as its replacement does; and where nothing is replaced.
fn replaced(now: &Pack, id: &ItemId, before: &[(EarlierVersion, &Pack)], steps: &[u32]) -> Result<Vec<bool>, String> {
    let new = now.symbol(id).ok_or_else(|| format!("the pack has no symbol {id}"))?;
    let mut taken = vec![false; before.len()];
    // The contents of the version after that have the symbol, the last of them the pack as it is now.
    let (mut next, mut at): (Vec<&Pack>, u32) = (vec![now], now.manifest().version);
    let mut gap = None;
    let mut versions: Vec<u32> = before.iter().map(|(e, _)| e.version.get()).collect();
    versions.dedup();
    for version in versions.into_iter().rev() {
        let mut here = Vec::new();
        for ((e, was), taken) in before.iter().zip(&mut taken).filter(|((e, _), _)| e.version.get() == version) {
            let Some(symbol) = was.symbol(id) else { continue };
            if let Some(gap) = gap {
                return Err(format!("{id} was taken out in version {gap}, so it cannot take the place of the one in version {version}"));
            }
            if !steps.contains(&at) && !next.iter().any(|n| n.same_drawing(was, id)) {
                return Err(format!(
                    "{id} is drawn otherwise in version {at} than in version {}, which is not declared: name it under version {at} too",
                    e.version
                ));
            }
            here.push(*was);
            if !was.same_drawing(now, id) {
                redrawn::alike(symbol, new).map_err(|why| format!("{id} cannot take the place of the one in version {version}: {why}"))?;
                *taken = true;
            }
        }
        if here.is_empty() {
            gap = gap.or(Some(version));
        } else {
            (next, at) = (here, version);
        }
    }
    if taken.contains(&true) { Ok(taken) } else { Err(format!("{id} is declared drawn anew, but no earlier version had it drawn otherwise")) }
}

/// What the merged pack `at` claims of its earlier versions and the history's `contents` do not bear out.
fn false_claims(at: &Pack, contents: &[Arc<Pack>]) -> Vec<String> {
    let Some(ledger) = at.ledger() else { return Vec::new() };
    let mut out = Vec::new();
    for earlier in &ledger.earlier {
        let key = PackKey { id: at.manifest().id.clone(), version: earlier.version.get(), content_hash: earlier.content_hash };
        let Some(was) = contents.iter().find(|p| p.key() == key) else {
            out.push(format!("its merged ledger lists {}, which the history does not hold: raise the version", key.shown()));
            continue;
        };
        let wrong: Vec<&ItemId> = at.symbols().map(|s| s.id()).filter(|id| ledger.same_in(&key, id) && !was.same_drawing(at, id)).collect();
        let stands = at.symbols().map(|s| s.id()).filter(|id| ledger.replaces_in(&key, id));
        let false_stand = stands.into_iter().find(|id| was.symbol(id).zip(at.symbol(id)).is_none_or(|(old, new)| redrawn::alike(old, new).is_err()));
        if let Some(first) = false_stand {
            out.push(format!("its merged ledger says {first} takes the place of the one in {}, and it cannot: raise the version", key.shown()));
        }
        if let Some(first) = wrong.first() {
            out.push(format!(
                "its merged ledger says {} of its symbols, {first} first, are the same drawings as in {}, and they are not: raise the version",
                wrong.len(),
                key.shown()
            ));
        }
    }
    out
}
