//! FantasyMapCraft `region` (rank 44, above `brush` and `marks`): the region target and its
//! consequences (CONCEPT §2.5, §2.6, §2.8, B.3a, B.4; HP-01, HP-02), from `brush`'s body and
//! `marks`' noise.
//!
//! Unstable: built for the P1 feel rig, and it changes with it.
//!
//! What exists (P1 PRs 1, 3, 4, 5 and 6, and P1-C2), headless and on canonical arithmetic (CONCEPT B.6, architecture §4.3):
//!
//! - The region target (P1 PR 5): [`stack_apply`], the append-only stack rule:
//!   an entry's body (a ribbon's dry body or a polygon fill's polygon) united with or taken from a
//!   stored outline, every edge of the result owned by the source segment it came from;
//!   [`Speculative`], the outline of an open land stroke, body-first and the same for any
//!   batching (a preview: approximate, and it says how many snapped unions it has been through);
//!   and [`edge`], the rough edge derived from the stored outline per owned run, limited
//!   by clearance, curvature and slope, validated on canonical cells so that detail never changes
//!   topology (the rings are checked as they are given back, and the stored outline is given back
//!   whole when they are not safe), within a budget of samples, index entries and pairings, with
//!   levels of detail, an incremental derivation equal to a fresh one,
//!   [`edge_influence`], the bound on what a change can reach between two results that
//!   kept their detail, [`Detailed::changed_from`], what to redraw (the whole object when
//!   either result gave a ring or the outline back as stored), and
//!   [`boundary_samples`], the samples with their normals and displacements; and
//!   [`edge_styles`], every owner's edge style from the recipes a caller resolves; and
//!   [`tail`] (P1-C2), the worker-computed rough tail of an open land stroke: one result
//!   per revision of its input (the speculative outline's rough edge, validated, calmed near the
//!   pen by [`Calm`]), the same from one worker or many, the board that shows the newest
//!   result at or below the displayed revision and drops late ones, and the smooth tip drawn over
//!   it by the positive winding rule ([`FillRule`]).
//! - [`consequence`]: the water line ([`water_line`]: the outline grown by a canonical disc, built
//!   from the body's capsule hulls, united with the land, its rings the line) and
//!   [`ConsequenceSet`], one object's consequences per outline revision, with what of it changed
//!   from the set before ([`SetChange`], found through [`Detailed::changed_from`]) (P1 PR 6);
//!
//! The region target (CONCEPT §2.5, §2.6, B.4; HP-01, the append-only subset): a stroke's body
//! applied to an object's stack as a stored outline whose every edge is owned, the speculative
//! outline of an open stroke, and the rough edge derived from the stored outline.
//!
//! **The stack rule, append-only.** [`stack_apply`] applies one entry on top of a stored outline:
//! `Add` is `outline ∪ body`, `Remove` is `outline − body` (latest wins), through `geom`'s integer
//! booleans. Both kinds of entry go through it: a ribbon with its dry body ([`apply_ribbon`]) and a
//! polygon fill with its polygon ([`apply_polygon`]). Changing or removing an entry below the top
//! is [`deep_edit`] (P1b-O5a), settling the oldest entries into the base [`settle`] (P1b-O6);
//! reordering is not here.
//!
//! **Edge owners** (B.4). The new entry is the topmost, so the rule "the higher of the two point
//! owners on either side" comes to this: a piece of the new boundary that runs along the body's
//! boundary is the new entry's, and any other piece runs along the old outline outside the body
//! and keeps the owner it had. Each output edge is matched to the source segments (edges of the
//! body, and edges of the old outline with their spans) that run through it within the snap
//! tolerance ([`SNAP_TOLERANCES`]) in the direction the result keeps them. Where a body edge and
//! an old edge both do, the old edge owns the piece only if it lies strictly outside the body
//! there, by the orientation of the old edge's ends against the body edge: exact integers on the
//! unsnapped sources, also when the two cross (the side of the old edge at the middle of a
//! lattice step of the output edge is the sign of an exact rational). Where the two cross inside
//! the piece, the piece is cut at the grid point of the edge nearest the crossing, found by
//! bisection on that same predicate, so each part has the owner the predicate gives it.
//! Coincident boundaries are therefore the new entry's: stack order.
//!
//! **Segment numbering.** A span's `segment` numbers the edges of its owner's body as
//! `land.fill_polygon` does and `brush-model` checks: the rings of the body in
//! `MultiPolygon::rings` order, edge `i` of a ring running from vertex `i` to the next, counted on
//! across rings. `t` is the piece's ends projected on that edge, 0 at its first vertex and 1 at its
//! second; `t[0] > t[1]` where the result runs against the body's edge, which is every edge a
//! `Remove` owns. A piece kept from the old outline keeps its segment and the part of its interval
//! it still covers. A change of owner inside a straight edge is stored at the grid point of the
//! edge nearest to it.
//!
//! **Splicing.** Consecutive spans of one owner over adjoining intervals of one source segment are
//! one span.
//!
//! **Locality and honesty** (HP-01 rules 3 and 5). An old edge whose bounds do not touch the dirty
//! area ([`Applied::dirty`]) is copied with its spans, unread. An edge the body cuts is a new edge
//! from its unchanged far vertex on; its slope changes by a hair, so where it passes within a
//! quantum of a vertex of its own ring it can now cross the edges there, and the boolean rounds
//! that crossing to the vertex: the kept piece is then several edges, some wholly outside the
//! dirty area, each owned by the cut edge by the same rule. [`Applied::changed`] gives the bounds
//! of every edge that is new, gone or owned differently: what derivations from edges must be
//! redone from. An entry
//! that changes neither a vertex nor an owner returns the old outline itself and says so
//! ([`Applied::changed`] is `None`, [`Applied::is_change`] false).
//!
//! `testdata/region_edge_vectors.json` is our own work too: recipe terms, seeds, draw scales, map
//! positions (quanta) and unit normals chosen by hand, with the noise value and the displacement
//! [`EdgeStyle`] gives for them before the clearance and curvature limits and before
//! validation (`amp_quanta` is the amplitude after the slope limit), as decimals and as bit
//! patterns written the same way. The crate's tests regenerate and compare it; the wet edge's
//! shader tests (P1-G2b) read it. Those are vectors of the displacement primitive.
//! `testdata/region_boundary_vectors.json`, our own work as well, is the contract at the level of
//! the boundary: small stacks of polygons chosen by hand (a square, two owners with a junction,
//! the same at a coarser level of detail, a narrow channel) with their owners' terms, the stored
//! outline and its spans, and every sample [`boundary_samples`] gives: owner, cross-fade
//! weights, smoothed normal, limit, displacement and displaced point before validation. The file
//! states the tolerance a GPU implementation is compared within (an eighth of a device pixel on
//! each displaced point, 0.01 on each component of a normal; P1-G4 confirms it). The crate's
//! tests regenerate and compare it too.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod address;
mod cells;
pub mod consequence;
pub mod edge;
mod replay;
mod settle;
mod speculative;
mod stack;
mod styles;
pub mod tail;
pub mod treatment;

pub use address::{By, CoastAddress, EntryChange, Mapped, Unresolved, body_stamp, map_address};
pub use cells::{CELL_LOG2, CellWork, EXPANSION, FIND_PER_EDGE, WHOLE_STEP_PER_VERTEX, Whole, region_cells, stack_apply_in};
pub use consequence::{Coast, ConsequenceSet, Revision, SetBudget, SetChange, SetChanges, SetStyle, WaterBudget, WaterLine, water_line, water_line_beside};
pub use edge::{
    BoundarySample, Calm, Detailed, DetailedChunk, DetailedRing, EdgeBudget, EdgeCache, EdgeChange, EdgeFactors, EdgeField, EdgeGeometry, EdgePiece, EdgeRing,
    EdgeStats, EdgeStyle, EdgeWork, FillRule, Lod, PointSum, boundary_samples, derive, derive_calmed, derive_in, derive_local, derive_local_in,
    derive_whole_in, edge_geometry, edge_influence,
};
pub use replay::{
    Checkpoint, Checkpoints, DeepEdit, Edited, Flow, KeyedEdit, KeyedOps, MAX_CHECKPOINTS, OpKey, Progress, ReplayError, ReplayWork, SHARE_PER_VERTEX,
    SettleOps, StackKey, StackOp, StackOps, base_key, changed_areas, deep_edit, deep_edit_keyed, next_key, owner_bounds, prefix_keys,
};
pub use settle::{
    SETTLE_KEEP, SETTLE_TRIES, SETTLE_WARNING_DEPTH, SLIVER_TOLERANCE, SettleAdvice, SettleError, SettleRefusal, Settled, settle, settle_advice, settle_keyed,
};
pub use speculative::{BLOCK, Speculative, SpeculativeFrame};
pub use stack::{Applied, RegionBudget, SNAP_TOLERANCES, apply_polygon, apply_ribbon, ribbon_entry_body, stack_apply};
pub use styles::{CHANNEL_FIT, EdgeStyles, OwnerStyles, RefusedTip, Unstyled, edge_styles};
pub use treatment::{
    CoastTreatment, GivenTreatment, Hatching, MAX_BANDS, Meter, Pen, Ripples, Shallows, Treated, TreatedBand, TreatedLine, TreatmentBudget, Unmetered, treat,
    treat_again, treat_in, treat_metered, treated_in,
};
