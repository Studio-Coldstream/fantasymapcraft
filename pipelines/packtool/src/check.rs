//! `check`: a theme's candidates, read from their folders and held to the art relations of `pack-build`
//! ([`fantasymapcraft_pack_build::check`], used here under this module's name; R4 plan §3.2, §3.7 item 2; exit criterion
//! E6), which judge a pack from outside alike. Each relation has a failing fixture in `tests/it/check.rs`. A built pack's records
//! are `crate::ledger::check`'s, which runs these relations over the pack's symbols as well.

use std::path::Path;

use crate::Error;

pub use fantasymapcraft_pack_build::check::*;

/// The most candidates one `check` reads: every pair of a slot's variants is compared.
pub const MAX_CANDIDATES: usize = 256;

/// The candidates [`read`] found, and what it left out (each with why).
#[derive(Clone, Debug)]
pub struct Candidates {
    pub inputs: Vec<Input>,
    pub skipped: Vec<String>,
}

/// Reads every candidate file under `dir` (a theme's `candidates` folder) in a folder named for
/// one of `slots`, in the order a sheet shows them, each read no further than `rules`' byte
/// budget and one byte (so a larger file is found past the budget, unparsed). Anything else
/// there is skipped and named. Refused if there are none or more than [`MAX_CANDIDATES`].
pub fn read(dir: &Path, slots: &[&str], rules: &Rules) -> Result<Candidates, Error> {
    let listing = crate::sheet::files(dir)?;
    let mut skipped = listing.skipped;
    let mut files = Vec::with_capacity(listing.files.len());
    for (source, path) in listing.files {
        if source.split_once('/').is_some_and(|(slot, _)| slots.contains(&slot)) {
            files.push((source, path));
        } else {
            skipped.push(format!("{source}: not in a folder of one of the theme's slots"));
        }
    }
    if files.is_empty() {
        return Err(Error::Check(format!("{}: no candidates; run `gen` first", dir.display())));
    }
    if files.len() > MAX_CANDIDATES {
        return Err(Error::Check(format!("{}: {} candidates, more than check's {MAX_CANDIDATES}; run `gen` with fewer seeds", dir.display(), files.len())));
    }
    let max = rules.budget.bytes;
    let inputs = files.into_iter().map(|(source, path)| Ok(Input { source, bytes: crate::sheet::read_capped(&path, max)? })).collect::<Result<_, Error>>()?;
    Ok(Candidates { inputs, skipped })
}
