//! The derivation graph (HP-11 rule 3): every derivation, what it reads, and an order in which
//! each comes after everything it reads. The graph is checked when it is built: an unknown input
//! or a cycle refuses the whole graph, so a feature that introduces a cycle fails at once.

use std::collections::{BTreeMap, BTreeSet};

use crate::DeriveError;

/// The most derivations a graph holds.
pub const MAX_DERIVATIONS: u64 = 256;
/// The most derivations one derivation reads.
pub const MAX_READS: u64 = 32;
/// The longest derivation id, in bytes.
pub const MAX_ID: u64 = 64;

/// What a derivation is: its id (`display_list`, `coast.edge`), the version of its algorithm
/// (from 1; a new version invalidates everything cached by the old one, HP-11 edge case 10) and
/// the derivations whose output it reads. Checked by [`Graph::new`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Spec {
    pub id: &'static str,
    pub version: u32,
    pub reads: &'static [&'static str],
}

fn len64(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

impl Spec {
    /// Checks the id (1 to [`MAX_ID`] bytes of `a-z`, `0-9`, `.`, `_`), the version (at least 1)
    /// and the number of reads (at most [`MAX_READS`]).
    pub fn validate(&self) -> Result<(), DeriveError> {
        let id_ok =
            |id: &str| (1..=MAX_ID).contains(&len64(id.len())) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._".contains(&b));
        if !id_ok(self.id) {
            return Err(DeriveError::BadId);
        }
        if self.version == 0 {
            return Err(DeriveError::OutOfRange { field: "derivation.version" });
        }
        if len64(self.reads.len()) > MAX_READS {
            return Err(DeriveError::TooMany { field: "derivation.reads", max: MAX_READS });
        }
        if self.reads.iter().any(|r| !id_ok(r)) {
            return Err(DeriveError::BadId);
        }
        Ok(())
    }
}

/// A checked, acyclic set of derivations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Graph {
    specs: BTreeMap<&'static str, Spec>,
    /// Every id after everything it reads; among those ready at once, by id.
    order: Vec<&'static str>,
}

impl Graph {
    /// The graph of `specs`: refused if there are more than [`MAX_DERIVATIONS`], if a spec is not
    /// valid, if two share an id, if one reads an id that is not among them, or if they read each
    /// other in a cycle (including a derivation reading itself).
    pub fn new(specs: &[Spec]) -> Result<Graph, DeriveError> {
        if len64(specs.len()) > MAX_DERIVATIONS {
            return Err(DeriveError::TooMany { field: "derivations", max: MAX_DERIVATIONS });
        }
        let mut by_id = BTreeMap::new();
        for spec in specs {
            spec.validate()?;
            if by_id.insert(spec.id, *spec).is_some() {
                return Err(DeriveError::DuplicateDerivation { id: spec.id });
            }
        }
        // Kahn's algorithm, taking the smallest ready id first so the order is canonical.
        let mut waiting: BTreeMap<&'static str, BTreeSet<&'static str>> = BTreeMap::new();
        let mut readers: BTreeMap<&'static str, Vec<&'static str>> = BTreeMap::new();
        for spec in by_id.values() {
            for &input in spec.reads {
                if !by_id.contains_key(input) {
                    return Err(DeriveError::UnknownInput { id: spec.id, input });
                }
                readers.entry(input).or_default().push(spec.id);
            }
            waiting.insert(spec.id, spec.reads.iter().copied().collect());
        }
        let mut ready: BTreeSet<&'static str> = waiting.iter().filter(|(_, w)| w.is_empty()).map(|(&id, _)| id).collect();
        let mut order = Vec::with_capacity(by_id.len());
        while let Some(id) = ready.pop_first() {
            waiting.remove(id);
            order.push(id);
            for &reader in readers.get(id).map(Vec::as_slice).unwrap_or_default() {
                if let Some(w) = waiting.get_mut(reader) {
                    w.remove(id);
                    if w.is_empty() {
                        ready.insert(reader);
                    }
                }
            }
        }
        match waiting.keys().next() {
            Some(&id) => Err(DeriveError::Cycle { id }),
            None => Ok(Graph { specs: by_id, order }),
        }
    }

    pub fn spec(&self, id: &str) -> Option<&Spec> {
        self.specs.get(id)
    }

    /// Whether `spec` is registered exactly (same id, version and reads).
    pub fn contains(&self, spec: &Spec) -> bool {
        self.specs.get(spec.id) == Some(spec)
    }

    /// Every derivation after everything it reads.
    pub fn order(&self) -> &[&'static str] {
        &self.order
    }

    /// The derivations that read `id`'s output, directly or through others, in graph order: what
    /// may need deriving again when `id`'s output changes.
    pub fn dependents(&self, id: &str) -> Vec<&'static str> {
        let mut hit: BTreeSet<&str> = BTreeSet::from([id]);
        let mut out = Vec::new();
        for &d in &self.order {
            let reads_hit = self.specs.get(d).is_some_and(|s| s.reads.iter().any(|r| hit.contains(r)));
            if reads_hit {
                hit.insert(d);
                out.push(d);
            }
        }
        out
    }
}
