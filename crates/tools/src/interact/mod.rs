//! Interaction with the map, headless (AGENTS.md rule 14): what the editor's canvas, agents and
//! tests share, so a click, an agent's query and a test take one code path (R5 V2).
//!
//! - [`select`]: the hit index over what is drawn, point hits with a tolerance in map units, and
//!   keyboard anchors from payloads (R5 V2b1); what a shape holds, checked against each object's
//!   whole drawing, and the selection (R5 V2b2).
//! - [`shape`]: a box, a polygon or a lasso, closed and filled by the non-zero rule (R5 V2b2).
//! - `mark`: what marks a thing that is selected or under the pointer: its edge, once.
//! - [`overlay`]: what the canvas draws over the map for interaction, as plain data (R5 V2b2).

pub(crate) mod mark;
pub mod overlay;
pub mod select;
pub mod shape;
