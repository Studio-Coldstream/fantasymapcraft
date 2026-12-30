//! Cutting core groups at the partition's targets (moved from `build.rs`), and since R5 LO1 the
//! translucent user layers' and groups' groups inside them, each piece keeping its group's layer,
//! opacity and clip.

use std::collections::BTreeSet;

use fantasymapcraft_base::ObjectId;

use super::{Run, RunKind};
use crate::list::Item;

/// Cuts each core group at its target objects (see the [module](super) docs) and lists the runs.
pub(super) fn cut(groups: Vec<Item>, targets: &BTreeSet<ObjectId>) -> (Vec<Item>, Vec<Run>) {
    let mut out: Vec<Item> = Vec::with_capacity(groups.len());
    let mut runs: Vec<Run> = Vec::new();
    // A static or consequence run takes in the next item of its own kind.
    let mut push = |item: Item, (kind, consequence): (RunKind, bool), out: &mut Vec<Item>| {
        let at = out.len();
        out.push(item);
        match runs.last_mut() {
            Some(last) if kind == RunKind::Static && last.kind == kind && last.consequence == consequence => last.items.end = at + 1,
            _ => runs.push(Run { kind, items: at..at + 1, consequence }),
        }
    };
    let fixed = (RunKind::Static, false);
    // The run a child of a core group starts, when it is a pending target's own group or its
    // consequence group.
    let cut_at = |item: &Item| match item {
        Item::Group { object: Some(id), consequence, .. } if targets.contains(id) => {
            Some(if *consequence { (RunKind::Static, true) } else { (RunKind::Target(*id), false) })
        }
        _ => None,
    };
    for group in groups {
        match group {
            Item::Group { object: None, consequence: false, .. } if holds_target(&group, &cut_at) => {
                for (piece, kind) in pieces(group, &cut_at) {
                    push(piece, kind, &mut out);
                }
            }
            other => push(other, fixed, &mut out),
        }
    }
    out.shrink_to_fit();
    (out, runs)
}

/// Whether `item` is a layer's group (`object: None`) with a target's group in it, at any depth.
fn holds_target(item: &Item, cut_at: &impl Fn(&Item) -> Option<(RunKind, bool)>) -> bool {
    match item {
        Item::Group { object: None, consequence: false, items, .. } => items.iter().any(|i| cut_at(i).is_some() || holds_target(i, cut_at)),
        _ => false,
    }
}

/// `group` (a layer's group holding a target) cut into pieces, each with its run: a target's own
/// group, or a consequence group, alone in a piece of each group around it; what lies between them
/// in static pieces. Nesting is at most the list's depth.
fn pieces(group: Item, cut_at: &impl Fn(&Item) -> Option<(RunKind, bool)>) -> Vec<(Item, (RunKind, bool))> {
    let Item::Group { layer, object, consequence, opacity, clip, items } = group else { return vec![(group, (RunKind::Static, false))] };
    let piece = |items: Vec<Item>| Item::Group { layer, object, consequence, opacity, clip, items };
    let fixed = (RunKind::Static, false);
    let mut out = Vec::new();
    let mut pending: Vec<Item> = Vec::new();
    for child in items {
        let cut = cut_at(&child);
        if cut.is_none() && !holds_target(&child, cut_at) {
            pending.push(child);
            continue;
        }
        if !pending.is_empty() {
            out.push((piece(std::mem::take(&mut pending)), fixed));
        }
        match cut {
            Some(kind) => out.push((piece(vec![child]), kind)),
            None => out.extend(pieces(child, cut_at).into_iter().map(|(inner, kind)| (piece(vec![inner]), kind))),
        }
    }
    if !pending.is_empty() {
        out.push((piece(pending), fixed));
    }
    out
}
