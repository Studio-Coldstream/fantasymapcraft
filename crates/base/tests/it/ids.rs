use std::collections::BTreeSet;

use fantasymapcraft_base::{CommandId, IdAllocator, InvocationId, MapId, ObjectId, Seed, TxId};

use crate::Rng;

fn cmd(n: u64) -> CommandId {
    CommandId::new(n).unwrap()
}

#[test]
fn derived_ids_never_meet_allocated_ones() {
    let mut alloc = IdAllocator::new();
    let allocated: Vec<ObjectId> = (0..200).map(|_| alloc.allocate().unwrap()).collect();
    assert!(allocated.iter().all(|id| !id.is_derived()));
    let mut rng = Rng::new(5);
    for _ in 0..2000 {
        let cause = allocated[(rng.next_u64() % 200) as usize];
        let id = ObjectId::derived(cause, cmd(rng.next_u64() | 1), rng.next_u64());
        assert!(id.is_derived(), "{id}");
        // Ids derived from derived ids stay derived.
        assert!(ObjectId::derived(id, cmd(1), 0).is_derived());
    }
    // At the top of the allocated namespace the allocator stops rather than spill into the derived one.
    let mut top = IdAllocator::from_floor((1 << 63) - 1);
    assert!(!top.allocate().unwrap().is_derived());
    assert!(top.allocate().is_err());
    assert!(top.allocate_range(5).is_err());
    assert!(IdAllocator::from_floor(u64::MAX).allocate().is_err(), "a floor past the namespace exhausts it");
}

#[test]
fn derived_ids_differ_by_cause_command_and_ordinal() {
    let causes = [1, 2, 1 << 40].map(|n| ObjectId::from_raw(n).unwrap());
    let mut seen = BTreeSet::new();
    for cause in causes {
        // Commands 7 and 8 stand for a discarded redo branch and the command that replaced it.
        for command in [cmd(7), cmd(8), cmd(u64::MAX)] {
            for ordinal in 0..100 {
                assert!(seen.insert(ObjectId::derived(cause, command, ordinal)), "{cause} {command} {ordinal}");
            }
        }
    }
    // Stable across versions and targets: documents store these.
    let golden = ObjectId::derived(ObjectId::from_raw(42).unwrap(), cmd(7), 3);
    assert_eq!(golden.raw(), 0x8b59f09d1aee25f0);
}

#[test]
fn the_allocator_never_rewinds_across_a_persisted_floor() {
    let mut session = IdAllocator::new();
    let first: Vec<u64> = (0..10).map(|_| session.allocate().unwrap().raw()).collect();
    let range = session.allocate_range(32).unwrap();
    assert_eq!(range.iter().count(), 32);
    let persisted = session.floor();
    assert!(first.iter().chain(&[range.first.raw()]).all(|&id| id < persisted));

    // Recovery: an older floor from a save, then the newer one from a journal record, then the old one again.
    let mut recovered = IdAllocator::from_floor(first[3]);
    recovered.raise_floor(range.end());
    recovered.raise_floor(first[0]);
    let next = recovered.allocate().unwrap().raw();
    assert!(next >= persisted, "{next} reuses an id below the floor {persisted}");
}

#[test]
fn transaction_seeds_are_stable_and_distinct() {
    let map = Seed(2026);
    let seeds: BTreeSet<Seed> = (1..=5000).map(|t| Seed::for_transaction(map, TxId::new(t).unwrap())).collect();
    assert_eq!(seeds.len(), 5000, "one seed per transaction");
    let tx = TxId::new(5).unwrap();
    assert_ne!(Seed::for_transaction(Seed(2027), tx), Seed::for_transaction(map, tx), "another map seed, another seed");
    // Stable across versions and targets: commands record resolved seeds, and recorded runs replay them.
    assert_eq!(Seed::for_transaction(map, tx), Seed(12982477619140058218));
}

#[test]
fn map_ids_round_trip_through_text() {
    let id = MapId::from_bytes(std::array::from_fn(|i| (i * 17) as u8));
    let text = id.to_string();
    assert_eq!(text.parse::<MapId>(), Ok(id));
    assert_eq!(text.to_uppercase().parse::<MapId>(), Ok(id));
    for bad in ["", "00", &text[1..], &format!("{text}0"), &text.replace('1', "g"), "+0000000000000000000000000000000"] {
        assert!(bad.parse::<MapId>().is_err(), "{bad:?}");
    }
}

/// A zero-length range request still hands out one id, and the id after it is a different one.
#[test]
fn a_zero_range_is_one_id_and_the_next_id_differs() {
    let mut alloc = IdAllocator::new();
    let range = alloc.allocate_range(0).unwrap();
    assert_eq!(range.count, 1, "zero asks for one");
    assert_eq!(range.iter().count(), 1);
    let next = alloc.allocate().unwrap();
    assert_ne!(next, range.first, "the next id is not the range's");
    assert!(next.raw() > range.first.raw(), "ids only move forward");
}

/// A range that would cross the end of the allocated namespace is refused whole: the allocator
/// is unchanged, so the last id in the namespace can still be handed out after it.
#[test]
fn a_range_crossing_the_allocated_end_is_refused_with_the_allocator_unchanged() {
    let mut alloc = IdAllocator::from_floor((1 << 63) - 2);
    let floor = alloc.floor();
    assert!(alloc.allocate_range(3).is_err(), "three ids from two remaining");
    assert_eq!(alloc.floor(), floor, "the refused range moved nothing");
    let last = alloc.allocate().unwrap();
    assert_eq!(last.raw(), floor, "the ids after the refused range are still there to hand out");
    assert!(!last.is_derived());
    assert!(alloc.allocate().is_ok(), "the last allocated id follows");
    assert_eq!(alloc.floor(), 1 << 63);
    assert!(alloc.allocate().is_err(), "and now the namespace is used up");
}

/// An invocation id is 1 to 128 bytes: empty and 129 bytes are refused, at the bound in bytes
/// (not characters) either side is accepted.
#[test]
fn invocation_ids_are_one_to_128_bytes() {
    assert!(InvocationId::new("").is_none(), "empty");
    assert!(InvocationId::new("a".repeat(128)).is_some(), "128 bytes");
    assert!(InvocationId::new("a".repeat(129)).is_none(), "129 bytes");
    // Two bytes a character: 64 of them fit, 65 do not, whatever the character count says.
    assert!(InvocationId::new("é".repeat(64)).is_some(), "128 bytes of two-byte characters");
    assert!(InvocationId::new("é".repeat(65)).is_none(), "130 bytes of two-byte characters");
    let id = InvocationId::new("retry-7").unwrap();
    assert_eq!(id.as_str(), "retry-7");
    assert_eq!(id.to_string(), "retry-7");
}
