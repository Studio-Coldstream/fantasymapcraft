//! The road network invariant N (R5 LI5a): a map that breaks any rule of it is refused by name
//! when read, and every rule has a case that breaks only it.

use fantasymapcraft_base::{Explain, ObjectId};
use fantasymapcraft_doc::junction::MAX_ARMS;
use fantasymapcraft_doc::{Bookkeeping, CoreKind, DocError, LineEnd, LoadedMap, Map, NetworkBreak, ObjectContent, Payload, StepJunction};

use crate::{crossroads, junction, route};

fn read(map: &Map) -> Result<LoadedMap, serde_json::Error> {
    serde_json::from_slice(&serde_json::to_vec(map).unwrap())
}

/// `map` with the payload of `id` changed by `f`.
fn edited(map: &Map, id: ObjectId, f: &dyn Fn(&mut Payload), bk: &mut Bookkeeping) -> Map {
    let mut c: ObjectContent = map.object(id).unwrap().content().clone();
    f(&mut c.payload);
    map.with_object(id, c, bk).unwrap()
}

fn line(p: &mut Payload) -> &mut fantasymapcraft_doc::Line {
    match p {
        Payload::Line(l) => l,
        other => panic!("not a line: {other:?}"),
    }
}

#[test]
fn a_map_breaking_the_network_invariant_is_refused_by_name() {
    let mut bk = Bookkeeping::default();
    let (map, j, end, through) = crossroads(&mut bk);
    assert_eq!(map.check_network(), Ok(()));
    assert!(read(&map).is_ok(), "the crossroads reads");
    // A loop whose two ends meet at a junction counts as two steps there, and is the only road
    // that may meet one junction twice.
    let (looped, ring) = map.with_new_object(CoreKind::WorldPlaces, None, junction(65_536, 0), &mut bk).unwrap();
    let corners = [(65_536, 0), (73_728, 0), (73_728, 8192), (65_536, 0)];
    let (looped, _) = looped.with_new_object(CoreKind::WorldPlaces, None, route(&corners, &[(0, ring), (3, ring)]), &mut bk).unwrap();
    assert_eq!(looped.check_network(), Ok(()), "a loop");
    assert!(read(&looped).is_ok());

    let b = &mut bk;
    // The T has three arms; each road through it adds two, so these make one past the cap.
    let (crowded, _) = (0..MAX_ARMS as i64 / 2 - 1).fold((map.clone(), j), |(m, _), i| {
        let x = 1024 * (i + 1);
        m.with_new_object(CoreKind::WorldPlaces, None, route(&[(-x, -8192), (0, 0), (x, 8192)], &[(1, j)]), b).unwrap()
    });
    let (in_water, wet) = map.with_new_object(CoreKind::WorldWater, None, route(&[(8192, 0), (0, 0)], &[(1, j)]), b).unwrap();
    let twice = [(0, -8192), (0, 0), (4096, 4096), (0, 0), (0, 8192)];
    let cases: Vec<(&str, Map, NetworkBreak)> = vec![
        ("the junction deleted", map.without_object(j).unwrap(), NetworkBreak::NotAJunction { route: end, node: j }),
        (
            "a road named as a junction",
            edited(&map, end, &|p| line(p).junctions = vec![StepJunction { step: 1, node: through }], b),
            NetworkBreak::NotAJunction { route: end, node: through },
        ),
        ("a road outside a road layer", in_water, NetworkBreak::NotAJunction { route: wet, node: j }),
        ("the junction moved off its steps", edited(&map, j, &|p| *p = junction(1, 0).payload, b), NetworkBreak::OffJunction { route: end, step: 1, node: j }),
        ("one step left", edited(&map, through, &|p| line(p).junctions.clear(), b), NetworkBreak::Lonely { node: j }),
        (
            "a road meeting it twice",
            edited(&map, through, &|p| *p = route(&twice, &[(1, j), (3, j)]).payload, b),
            NetworkBreak::Twice { route: through, node: j },
        ),
        ("too many arms", crowded, NetworkBreak::TooManyArms { node: j }),
        ("an end meeting it and a road", edited(&map, end, &|p| line(p).ends[1] = LineEnd::Joins(through), b), NetworkBreak::EndMeetsTwice { route: end }),
    ];
    for (what, broken, rule) in cases {
        assert!(broken.validate().is_ok(), "{what}: each object is valid on its own");
        let found = broken.check_network();
        assert_eq!(found, Err(DocError::Network(rule)), "{what}");
        let refused = read(&broken).unwrap_err().to_string();
        let named = found.unwrap_err().message().english();
        assert!(refused.contains(&named), "{what}: read without naming the rule: {refused}");
    }
}
