//! One brush resolver for every consumer (CO2 plan §2.1): the recipe a stroke's [`BrushRef`]
//! names, found among the loaded packs the same way by drawing, export, strokes, the scheduler,
//! deep edits, settling and the commands.
//!
//! **The rule.**
//!
//! 1. The candidates are the loaded packs the map pins by exact key ([`PackKey`]: id, version and
//!    content hash) that hold the brush's id **at its version**. When no pinned pack does, the
//!    candidates are the loaded packs of ours ([`Pack::is_ours`]) that do, but for other content of a version the
//!    map pins, which counts for nothing: a brush of ours is never changed under its version, so whichever version of its pack holds it has the one the
//!    map names. A pack made by others gives a brush only to a map that pins it. The version is checked inside the search, so a
//!    pack with the id at another version never hides a later one with the right version.
//! 2. Candidates whose brush **files** are byte for byte the same resolve, to that recipe. Equality
//!    is of the file's bytes, not of the parsed recipe: two files that differ only in comments,
//!    whitespace or how the same TOML is spelled are different, and refused as a conflict. That
//!    errs on the safe side: two recipes that differ can never pass as equal.
//! 3. Candidates that differ are refused ([`BrushRefusal::Conflict`]), pinned ones too: pinned
//!    packs have no order between them. Load order never decides.
//!
//! **A stated limit.** A map does not record which pack each brush came from (that waits for
//! format 1, #524). A map whose strokes use a brush no pinned pack holds, opened beside a pack that
//! defines the same id and version differently, has those strokes drawn plain (said) and new
//! strokes with that brush refused, until that pack is removed. Nothing stored changes.

use std::borrow::Borrow;

use fantasymapcraft_base::{Arg, Explain, Message};
use fantasymapcraft_brush_model::{BrushRef, Recipe};

use crate::{Pack, PackKey};

/// Why no recipe was resolved for a brush ([`resolve_brush`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrushRefusal {
    /// No loaded pack that may give it to the map holds the brush at the version named.
    Missing { brush: BrushRef },
    /// Two or more candidate packs define the brush at that version differently: the candidate
    /// packs, in key order, each once. `pinned` when the candidates were packs the map pins.
    Conflict { brush: BrushRef, packs: Vec<PackKey>, pinned: bool },
}

impl BrushRefusal {
    /// The brush refused.
    pub fn brush(&self) -> &BrushRef {
        match self {
            BrushRefusal::Missing { brush } | BrushRefusal::Conflict { brush, .. } => brush,
        }
    }
}

impl Explain for BrushRefusal {
    fn message(&self) -> Message {
        let literal = |s: &str| Arg::Literal(s.to_owned());
        match self {
            BrushRefusal::Missing { brush } => Message::new("No package this map draws from has the brush {brush} at version {version}.")
                .with("brush", literal(brush.id.as_str()))
                .with("version", literal(&brush.version.to_string())),
            BrushRefusal::Conflict { brush, packs, .. } => {
                let packs = packs.iter().map(PackKey::shown).collect::<Vec<_>>().join(", ");
                Message::new("The packages {packs} define the brush {brush} at version {version} differently, so it is not used: remove all but one of them.")
                    .with("packs", literal(&packs))
                    .with("brush", literal(brush.id.as_str()))
                    .with("version", literal(&brush.version.to_string()))
            }
        }
    }
}

impl PackKey {
    /// The pack as a message names it: `id version (the content hash's first four bytes in hex)`,
    /// so two builds of one version are told apart.
    pub fn shown(&self) -> String {
        let hash: String = self.content_hash.iter().take(4).map(|b| format!("{b:02x}")).collect();
        format!("{} {} ({hash})", self.id.as_str(), self.version)
    }
}

impl BrushRefusal {
    /// The packs a conflict names, as a message shows them; empty for a missing brush.
    pub fn packs_shown(&self) -> String {
        match self {
            BrushRefusal::Missing { .. } => String::new(),
            BrushRefusal::Conflict { packs, .. } => packs.iter().map(PackKey::shown).collect::<Vec<_>>().join(", "),
        }
    }
}

/// Whether `pack` is one of the `pinned` packs, exactly.
fn is_pinned(pack: &Pack, pinned: &[PackKey]) -> bool {
    pinned.iter().any(|k| k.version == pack.manifest().version && k.content_hash == pack.content_hash() && k.id == pack.manifest().id)
}

/// The recipe `brush` names, by the rule in the [module](self) docs: among the `loaded` packs, the
/// ones the map pins (`pinned`, exact keys) first; refused when none holds it at its version, or
/// when the candidates define it differently. The order of `loaded` and of `pinned` never changes
/// the result.
pub fn resolve_brush<'a, P: Borrow<Pack>>(pinned: &[PackKey], loaded: &'a [P], brush: &BrushRef) -> Result<&'a Recipe, BrushRefusal> {
    resolve_brush_source(pinned, loaded, brush).map(|(recipe, _)| recipe)
}

/// [`resolve_brush`], with the pack the recipe is taken from: of byte-equal candidates, the one
/// with the least [`PackKey`], so the order of `loaded` never changes it either. For what records
/// the pack a stroke's brush came from (a stroke's recovery envelope, a preview's identity).
pub fn resolve_brush_source<'a, P: Borrow<Pack>>(pinned: &[PackKey], loaded: &'a [P], brush: &BrushRef) -> Result<(&'a Recipe, &'a Pack), BrushRefusal> {
    let (recipe, sources) = resolve_brush_sources(pinned, loaded, brush)?;
    match sources.first() {
        Some(pack) => Ok((recipe, *pack)),
        None => Err(BrushRefusal::Missing { brush: brush.clone() }),
    }
}

/// [`resolve_brush`], with every candidate pack the recipe could be taken from (all byte-equal),
/// in [`PackKey`] order, each once: for a check that a recorded source is still one of them (a
/// recovered stroke's pack, which need not be the least of today's candidates).
pub fn resolve_brush_sources<'a, P: Borrow<Pack>>(pinned: &[PackKey], loaded: &'a [P], brush: &BrushRef) -> Result<(&'a Recipe, Vec<&'a Pack>), BrushRefusal> {
    let holds = |p: &'a P| {
        let pack: &'a Pack = p.borrow();
        pack.brush_entry(brush.id.as_str()).filter(|(r, _)| r.version == brush.version).map(|(r, digest)| (pack, r, digest))
    };
    let from_pinned = loaded.iter().filter_map(holds).any(|(p, ..)| is_pinned(p, pinned));
    // Another pack that calls itself the same as a pinned one is not it: it gives nothing, and is no other opinion either.
    let copy = |p: &Pack| pinned.iter().any(|k| k.id == p.manifest().id && k.version == p.manifest().version && k.content_hash != p.content_hash());
    let may = |p: &Pack| if from_pinned { is_pinned(p, pinned) } else { p.is_ours() && !copy(p) };
    let mut candidates: Vec<_> = loaded.iter().filter_map(holds).filter(|(p, ..)| may(p)).collect();
    candidates.sort_by_key(|(p, ..)| p.key());
    candidates.dedup_by(|(a, ..), (b, ..)| a.key() == b.key());
    let Some(&(_, recipe, digest)) = candidates.first() else { return Err(BrushRefusal::Missing { brush: brush.clone() }) };
    if candidates.iter().all(|(_, _, d)| *d == digest) {
        return Ok((recipe, candidates.into_iter().map(|(p, ..)| p).collect()));
    }
    let mut packs: Vec<PackKey> = candidates.iter().map(|(p, ..)| p.key()).collect();
    packs.dedup();
    Err(BrushRefusal::Conflict { brush: brush.clone(), packs, pinned: from_pinned })
}
