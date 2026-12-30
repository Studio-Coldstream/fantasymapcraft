use fantasymapcraft_base::canon::disc_vertex_count;
use fantasymapcraft_base::io::{IoRefusal, RefusalKind};
use fantasymapcraft_base::message::Arg;
use fantasymapcraft_base::{Explain, IdAllocator, Limits, MapId, Message, Quanta};

#[test]
fn english_fills_placeholders_once_and_leaves_unknown_ones() {
    let m = Message::new("Saved {file} to {folder} ({unknown}).")
        .with("file", Arg::Literal("map{folder}.fmap".into()))
        .with("folder", "Maps")
        .with("folder", "Old maps");
    assert_eq!(m.english(), "Saved map{folder}.fmap to Old maps ({unknown}).");
    assert_eq!(m.key(), "Saved {file} to {folder} ({unknown}).", "the key is the template, not the filled text");
    assert_eq!(Message::new("{ {} {x").english(), "{ {} {x", "stray braces stay");
}

#[test]
fn counted_messages_choose_the_english_form() {
    let one = Message::plural("{n} object was removed.", "{n} objects were removed.", 1);
    let many = Message::plural("{n} object was removed.", "{n} objects were removed.", 3);
    let none = Message::plural("{n} object was removed.", "{n} objects were removed.", 0);
    assert_eq!(one.english(), "1 object was removed.");
    assert_eq!(many.english(), "3 objects were removed.");
    assert_eq!(none.english(), "0 objects were removed.");
    assert_eq!(many.key(), one.key(), "one key for every count");
}

#[test]
fn errors_explain_themselves_in_english() {
    let limits = Limits::default();
    let max = limits.max_extent_quanta();
    assert!(limits.check_coordinate(Quanta(max)).is_ok() && limits.check_coordinate(Quanta(-max)).is_ok());
    let err = limits.check_coordinate(Quanta(max + 1)).unwrap_err();
    assert_eq!(err.to_string(), err.message().english());
    assert!(!err.to_string().contains('{'), "every placeholder filled: {err}");
    let others: [Box<dyn Explained>; 5] = [
        Box::new(IdAllocator::from_floor(u64::MAX).allocate().unwrap_err()),
        Box::new("not a map id".parse::<MapId>().unwrap_err()),
        Box::new(Limits::default().with_max_extent_mu(0).unwrap_err()),
        Box::new(disc_vertex_count(1.0, 0.0, 8).unwrap_err()),
        Box::new(
            fantasymapcraft_base::Sample {
                t_ms: f64::NAN,
                x: 0.0,
                y: 0.0,
                scale: 1.0,
                pressure: None,
                tilt: None,
                twist: None,
                tool: fantasymapcraft_base::Tool::Mouse,
            }
            .check()
            .unwrap_err(),
        ),
    ];
    for e in others {
        assert_eq!(e.to_string(), e.message().english());
        assert!(!e.to_string().contains('{'), "every placeholder filled: {e}");
    }
}

/// #540: a file refusal says what happened by its kind, a key with no path or system text in it,
/// different for each kind, and carries its detail (the path and the system's words) as a literal,
/// never translated.
#[test]
fn a_file_refusal_is_keyed_by_its_kind_with_its_detail_literal() {
    let kinds = [
        RefusalKind::InvalidName,
        RefusalKind::NotFound,
        RefusalKind::AlreadyExists,
        RefusalKind::Denied,
        RefusalKind::StorageFull,
        RefusalKind::Io,
        RefusalKind::DurabilityUnknown,
        RefusalKind::Locked,
    ];
    let detail = "/home/someone/maps/Kingdom.fmap: Permission denied (os error 13)";
    let mut keys = Vec::new();
    for kind in kinds {
        let m = IoRefusal::new(kind, detail).message();
        assert!(!m.key().contains("Kingdom") && !m.key().contains("os error"), "{kind:?}: no detail in the key: {}", m.key());
        assert!(m.english().contains(detail), "{kind:?}: the detail is in the text: {}", m.english());
        assert!(m.args().any(|(_, a)| *a == Arg::Literal(detail.to_owned())), "{kind:?}: the detail is a literal");
        keys.push(m.key().to_owned());
    }
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), kinds.len(), "each kind has its own sentence");
}

trait Explained: Explain + std::fmt::Display {}
impl<T: Explain + std::fmt::Display> Explained for T {}
