use super::replacement_tests::symbols;
use super::*;

#[test]
fn restoring_twice_as_many_symbols_does_not_collect_four_times_the_ids() {
    let work = |n| {
        let (map, mut bk, ids) = symbols(n);
        let layer = map.layer(CoreKind::WorldTerrain).unwrap().insert_into;
        let restores = ids.iter().enumerate().map(|(i, id)| (i, *id, map.object(*id).unwrap().content().clone())).collect();
        let mut empty = map.clone();
        for id in ids {
            empty = empty.without_object(id).unwrap();
        }
        let mut work = 0;
        let restored = empty.restore_many_counting(layer, restores, &mut bk, &mut work, &mut 0).unwrap();
        assert_eq!(serde_json::to_vec(&restored).unwrap(), serde_json::to_vec(&map).unwrap());
        work
    };
    let (small, large) = (work(1_000), work(2_000));
    assert!(large < small * 3, "twice as many restores should grow less than threefold: {small} -> {large}");
}
