//! Receipts (R4 plan §3.4): `pipelines/approvals/<pack>.toml`, append-only, one `[[receipt]]` per
//! approval of one exact output of one path.
//!
//! ```toml
//! [[receipt]]
//! id = 41
//! asset = "symbols/hill.3.toml"
//! revision = 2
//! output_sha256 = "…"
//! identity = { generator = "reference.hill", kind = "generated", params_sha256 = "…", seed = 3, version = 2 }
//! evidence = { cell = 7, sheet_sha256 = "…" }
//! source = { commit = "…", digest = "…" }
//! by = "owner"
//! on = "2026-12-02"
//! anchor = true
//! licence = "CC0-1.0"
//! authors = ["FantasyMapCraft contributors"]
//! ```
//!
//! The **identity** is kind-specific: `generated` is (generator, version, seed, snapshot);
//! `authored` is (path, revision) and nothing else, so its identity table holds only its kind;
//! `derived` is (transform, version, the inputs' hashes). The **evidence** is a sheet and its
//! cell for generated art, the pull request for authored files, and either for derived ones; an
//! owner's receipt names a sheet. `source` (the commit and a digest of the drawing code) is
//! recorded, not compared: the rebuild proves what the code does. `licence`, `authors` and, for
//! authored files, `method` are what the file's ledger entry records.
//!
//! [`check`] holds a file's receipts to rules 3, 4, 5, 7 and 8 on their own: ids 1, 2, 3 … in
//! order; each path's revisions 1, 2, 3 …, each approving new bytes (or, for generated and
//! derived files, the same bytes under a new identity), all of one kind, the kind §3.3's table
//! gives its path (`rules::kind_fits`); one identity names one output across every receipt;
//! evidence fits its kind; reviewers, licences and authors from the policy.
//! Binding receipts to files is `crate::ledger`'s.

use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};

use fantasymapcraft_pack::{CalendarDate, DerivedInput, ItemId, PackId, Sha256};
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::policy::{Policy, Repo};
use crate::rules::{Refusal, Rule, kind_fits, origin, plain_path, record, sorted};

/// Where approvals are kept, from the repository root.
pub const APPROVALS_DIR: &str = "pipelines/approvals";

/// Where the sheets receipts name are kept, each `<sha256>.svg`.
pub const SHEETS_DIR: &str = "pipelines/approvals/sheets";

/// The largest approvals file, in bytes (about 8 k receipts).
pub const MAX_APPROVALS_BYTES: u64 = 8 << 20;

/// The most receipts of one pack.
pub const MAX_RECEIPTS: usize = 1 << 16;

/// The longest `method`, in characters (as `pack`'s ledger).
pub const MAX_METHOD_CHARS: usize = 200;

/// What a receipt approves the output of (see the [module](self) docs).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Identity {
    Generated { generator: ItemId, version: NonZeroU32, seed: u64, params_sha256: Sha256 },
    Authored,
    Derived { transform: ItemId, version: NonZeroU32, inputs: Vec<DerivedInput> },
}

impl Identity {
    pub fn kind(&self) -> &'static str {
        match self {
            Identity::Generated { .. } => "generated",
            Identity::Authored => "authored",
            Identity::Derived { .. } => "derived",
        }
    }
}

/// Why the approval was given: a sheet (and, for generated art, the cell showing it) or a pull
/// request's diff.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_sha256: Option<Sha256>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<NonZeroU32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<NonZeroU32>,
}

/// Where the approval was made from: the commit, and a digest of the drawing code (recorded, not
/// compared).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub commit: String,
    pub digest: Sha256,
}

/// One approval (see the [module](self) docs).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub id: NonZeroU64,
    pub asset: String,
    pub revision: NonZeroU32,
    pub output_sha256: Sha256,
    pub identity: Identity,
    pub evidence: Evidence,
    pub source: Source,
    pub by: String,
    pub on: CalendarDate,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub anchor: bool,
    pub licence: String,
    pub authors: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
}

/// The order a receipt's fields are written in.
const FIELDS: [&str; 13] = ["id", "asset", "revision", "output_sha256", "identity", "evidence", "source", "by", "on", "anchor", "licence", "authors", "method"];

impl Receipt {
    /// What "one identity, one output" compares: the identity, and for authored files the path
    /// and revision (so an authored key means something only within one pack). Empty when the
    /// identity cannot be written.
    pub fn key(&self) -> String {
        let identity = toml::Value::try_from(&self.identity).map(sorted).map_or_else(|_| String::new(), |v| v.to_string());
        match self.identity {
            Identity::Authored => format!("{identity} {} {}", self.asset, self.revision),
            _ => identity,
        }
    }

    /// The receipt as `[[receipt]]` text.
    pub fn to_text(&self) -> Result<String, Error> {
        record("receipt", self, &FIELDS)
    }
}

/// A pack's approvals: the file's bytes (empty when it does not exist yet) and its receipts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Approvals {
    pub pack: PackId,
    pub bytes: Vec<u8>,
    pub receipts: Vec<Receipt>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    receipt: Vec<Receipt>,
}

/// The approvals file of `pack`, from the repository root.
pub fn path(pack: &PackId) -> String {
    format!("{APPROVALS_DIR}/{pack}.toml")
}

impl Approvals {
    /// Reads `pack`'s approvals from `repo` and checks them ([`check`]). A file that cannot be
    /// read, past its limits, or naming an unknown origin gives its refusals and no receipts.
    pub fn read(repo: &Repo, pack: &PackId) -> (Approvals, Vec<Refusal>) {
        let empty = |bytes: Vec<u8>| Approvals { pack: pack.clone(), bytes, receipts: Vec::new() };
        let file = path(pack);
        let bytes = match repo.read(&file, MAX_APPROVALS_BYTES) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return (empty(Vec::new()), Vec::new()),
            Err(r) => return (empty(Vec::new()), vec![r]),
        };
        match Approvals::parse(&bytes, &file) {
            Ok(receipts) => {
                let refusals = check(&receipts, repo.policy(), &file);
                (Approvals { pack: pack.clone(), bytes, receipts }, refusals)
            }
            Err(refusals) => (empty(bytes), refusals),
        }
    }

    /// The receipts of an approvals file's bytes: refused (with why) when it is not UTF-8 TOML,
    /// names an unknown origin or a model or prompt (rule 5, before its schema is read), holds
    /// more than [`MAX_RECEIPTS`], or does not match the schema.
    pub fn parse(bytes: &[u8], file: &str) -> Result<Vec<Receipt>, Vec<Refusal>> {
        let unreadable = |why: String| vec![Refusal::new(Rule::Readable, file, why)];
        let text = std::str::from_utf8(bytes).map_err(|_| unreadable("not UTF-8 text".into()))?;
        let table: toml::Table = toml::from_str(text).map_err(|e| unreadable(e.message().to_owned()))?;
        let value = toml::Value::Table(table);
        let mut refusals = Vec::new();
        origin(&value, file, true, &mut refusals);
        if !refusals.is_empty() {
            return Err(refusals);
        }
        let count = value.get("receipt").and_then(toml::Value::as_array).map_or(0, Vec::len);
        if count > MAX_RECEIPTS {
            return Err(unreadable(format!("{count} receipts, more than {MAX_RECEIPTS}")));
        }
        let parsed: File = value.try_into().map_err(|e: toml::de::Error| unreadable(e.message().to_owned()))?;
        Ok(parsed.receipt)
    }

    /// The newest receipt of `asset` (its highest revision), if any.
    pub fn newest(&self, asset: &str) -> Option<&Receipt> {
        self.receipts.iter().filter(|r| r.asset == asset).max_by_key(|r| r.revision)
    }

    /// The next receipt's id.
    pub fn next_id(&self) -> u64 {
        self.receipts.last().map_or(1, |r| r.id.get().saturating_add(1))
    }

    /// The file's bytes with `new` appended: a header first when there was no file, then each
    /// receipt. The old bytes are kept as they were (rule 1), and the result reads back as the
    /// old receipts followed by `new`.
    pub fn appended(&self, new: &[Receipt]) -> Result<Vec<u8>, Error> {
        let mut out = self.bytes.clone();
        if out.is_empty() {
            out.extend(format!("# The approvals of pack `{}` (R4 plan §3.4): append-only receipts, written by `packtool accept`.\n\n", self.pack).into_bytes());
        } else if !out.ends_with(b"\n") {
            out.push(b'\n');
        }
        for receipt in new {
            out.extend(receipt.to_text()?.into_bytes());
        }
        let back = Approvals::parse(&out, &path(&self.pack)).map_err(|r| {
            Error::Encode(format!("the receipts written do not read back: {}", r.iter().map(Refusal::to_string).collect::<Vec<_>>().join("; ")))
        })?;
        if back.len() != self.receipts.len() + new.len() || back.iter().rev().zip(new.iter().rev()).any(|(a, b)| a != b) {
            return Err(Error::Encode("the receipts written do not read back as written".into()));
        }
        Ok(out)
    }
}

/// Rules 3, 4, 5 (kinds by path), 7 and 8 over one file's receipts (see the [module](self)
/// docs). `file` names the approvals file in refusals about its order.
pub fn check(receipts: &[Receipt], policy: &Policy, file: &str) -> Vec<Refusal> {
    let mut out = Vec::new();
    let mut revisions: BTreeMap<&str, (u32, Sha256, &Identity)> = BTreeMap::new();
    let mut outputs: BTreeMap<String, (Sha256, u64)> = BTreeMap::new();
    for (i, r) in receipts.iter().enumerate() {
        let subject = format!("receipt {} ({})", r.id, r.asset);
        let mut refuse = |rule, detail: String| out.push(Refusal::new(rule, subject.clone(), detail));
        if r.id.get() != i as u64 + 1 {
            refuse(Rule::Progression, format!("receipt ids run 1, 2, 3 … in {file}; this one is number {} there", i + 1));
        }
        if let Err(why) = plain_path(&r.asset) {
            refuse(Rule::Inputs, format!("its asset path: {why}"));
        } else if r.asset == fantasymapcraft_pack::LEDGER_PATH {
            refuse(Rule::Coverage, "the ledger is in the pack's content hash and has no receipt".into());
        } else if let Err(why) = kind_fits(&r.asset, r.identity.kind()) {
            refuse(Rule::Origin, why);
        }
        let previous = revisions.get(r.asset.as_str()).copied();
        let expected = previous.map_or(1, |(rev, _, _)| rev.saturating_add(1));
        if r.revision.get() != expected {
            refuse(Rule::Progression, format!("revision {}, but this path's next revision is {expected}: they run 1, 2, 3 … with no gap", r.revision));
        }
        if let Some((rev, _, identity)) = previous
            && identity.kind() != r.identity.kind()
        {
            refuse(
                Rule::Progression,
                format!(
                    "a `{}` file, but revision {rev} approved it as `{}`: a path keeps its kind (another kind is another path)",
                    r.identity.kind(),
                    identity.kind()
                ),
            );
        }
        // A new revision approves new bytes, or the same bytes under a new identity (a derived
        // file whose input changed without changing it, a generator's new version drawing one
        // seed as before). An authored file has no identity but its revision.
        if let Some((rev, sha, identity)) = previous
            && sha == r.output_sha256
            && (matches!(r.identity, Identity::Authored) || *identity == r.identity)
        {
            refuse(Rule::Progression, format!("approves the same bytes as revision {rev}: a new revision approves new bytes"));
        }
        revisions.insert(&r.asset, (r.revision.get().max(previous.map_or(0, |p| p.0)), r.output_sha256, &r.identity));
        let key = r.key();
        match outputs.get(&key) {
            // An identity that cannot be written (a seed past TOML's integers) is refused below.
            _ if key.is_empty() => {}
            Some((sha, id)) if *sha != r.output_sha256 => refuse(
                Rule::Progression,
                format!(
                    "its identity already approved other bytes in receipt {id}: one identity names one output (bump the generator's or transform's version)"
                ),
            ),
            Some(_) => {}
            None => {
                outputs.insert(key, (r.output_sha256, r.id.get()));
            }
        }
        let e = &r.evidence;
        let fits = match &r.identity {
            Identity::Generated { .. } => e.sheet_sha256.is_some() && e.cell.is_some() && e.pr.is_none(),
            Identity::Authored => e.pr.is_some() && e.sheet_sha256.is_none() && e.cell.is_none(),
            Identity::Derived { .. } => e.cell.is_none() && (e.sheet_sha256.is_some() != e.pr.is_some()),
        };
        if !fits {
            let wants = match r.identity {
                Identity::Generated { .. } => "a sheet and its cell",
                Identity::Authored => "a pull request",
                Identity::Derived { .. } => "a sheet or a pull request",
            };
            refuse(Rule::Visible, format!("{} evidence is {wants}", r.identity.kind()));
        }
        if !policy.reviewers.contains(&r.by) {
            refuse(Rule::Visible, format!("by `{}`, who is not a reviewer of the policy ({})", r.by, policy.reviewers.join(", ")));
        }
        if r.by == "owner" && e.sheet_sha256.is_none() {
            refuse(Rule::Visible, "an owner's approval names the sheet it was given on".into());
        }
        if r.anchor && e.sheet_sha256.is_none() {
            refuse(Rule::Visible, "an anchor approval names its anchor sheet".into());
        }
        if !policy.licences.contains(&r.licence) {
            refuse(Rule::Coverage, format!("licence `{}` is not allowed ({})", r.licence, policy.licences.join(", ")));
        }
        if r.authors.is_empty()
            || r.authors.len() > 16
            || r.authors.iter().any(|a| a.trim().is_empty() || a.chars().count() > 64 || a.chars().any(char::is_control))
        {
            refuse(Rule::Coverage, "1 to 16 authors, each a name of 1 to 64 characters".into());
        }
        let method_ok = match (&r.identity, &r.method) {
            (Identity::Authored, Some(m)) => (1..=MAX_METHOD_CHARS).contains(&m.chars().count()) && !m.chars().any(char::is_control),
            (Identity::Authored, None) => false,
            (_, method) => method.is_none(),
        };
        if !method_ok {
            refuse(
                Rule::Coverage,
                format!("an authored file's receipt says how it was made, in one line of 1 to {MAX_METHOD_CHARS} characters; no other kind has a method"),
            );
        }
        if let Identity::Derived { inputs, .. } = &r.identity {
            if inputs.is_empty() || inputs.len() > 64 {
                refuse(Rule::Coverage, "a derived file has 1 to 64 inputs".into());
            }
            for input in inputs {
                if let Err(e) = input.validate() {
                    refuse(Rule::Coverage, format!("an input: {e}"));
                }
                if let Some(p) = &input.path {
                    if let Err(why) = plain_path(p) {
                        refuse(Rule::Inputs, format!("input `{p}`: {why}"));
                    } else if *p == r.asset || p == fantasymapcraft_pack::LEDGER_PATH {
                        refuse(Rule::Coverage, format!("input `{p}` is the file itself or the ledger"));
                    }
                }
                if let Some(p) = &input.pipeline
                    && let Err(why) = plain_path(p)
                {
                    refuse(Rule::Inputs, format!("pipeline input `{p}`: {why}"));
                }
            }
        }
        let commit = &r.source.commit;
        if !(commit.len() == 40 || commit.len() == 64) || !commit.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
            refuse(Rule::Visible, "its source commit is 40 or 64 lower-case hexadecimal digits".into());
        }
        if let Identity::Generated { seed, .. } = r.identity
            && i64::try_from(seed).is_err()
        {
            refuse(Rule::Readable, "a seed above 2^63 - 1 cannot be written in a TOML record".into());
        }
    }
    out
}
