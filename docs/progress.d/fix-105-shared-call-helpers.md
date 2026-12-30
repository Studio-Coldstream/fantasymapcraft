# Share automation call helpers in test support

Engine integration tests reuse testkit::hunt::{call, call_text} through the existing
dev-dependency instead of maintaining duplicate helpers (#105). No behaviour or
roadmap checkbox changes.
