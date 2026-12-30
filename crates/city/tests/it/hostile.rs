//! Hostile input: settings out of range are refused by name, work past the budget before it is done, and
//! whatever arrives, nothing panics.

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_base::{Limits, Mu, Seed};
use fantasymapcraft_city::{
    CityBudget, CityError, HouseKey, HouseKind, Line, Row, RowStyle, Side, Standing, Step, StepKey, Street, Town, Way, Yards, rederive, rows,
};
use fantasymapcraft_doc::{PlacementOverrides, SlotKey, Xform};
use fantasymapcraft_geom::{GridPoint, GridRect};

use crate::support::{Stream, blocks, id, kind, shape, style};

fn run(town: &Town, budget: &CityBudget) -> Result<usize, CityError> {
    rows(town, &Limits::default(), budget).map(|r| r.houses.len())
}

#[test]
fn settings_out_of_range_are_refused_by_name() {
    let town = blocks(1, 1, 20.0, false, 1);
    let refused = |change: &dyn Fn(&mut RowStyle), setting: &str| {
        let mut t = town.clone();
        change(&mut t.styles[0]);
        match run(&t, &CityBudget::default()) {
            Err(CityError::Parameter { name, .. }) => assert_eq!(name, setting),
            other => panic!("{setting}: {other:?}"),
        }
    };
    for v in [f64::NAN, f64::INFINITY, -1.0, 1e9] {
        refused(&|s| s.set_back = Mu(v), "set-back");
        refused(&|s| s.stagger = Mu(v), "stagger");
        refused(&|s| s.yards.share = v, "share of yards");
        refused(&|s| s.yards.depth[0] = Mu(v), "least yard");
        refused(&|s| s.yards.depth[1] = Mu(v), "deepest yard");
        refused(&|s| s.gap[0] = Mu(v), "least gap");
        refused(&|s| s.gap[1] = Mu(v), "greatest gap");
        refused(&|s| s.density = v, "density");
        refused(&|s| s.variety = v, "variety");
        let mut t = town.clone();
        t.streets[0].width = Mu(v);
        assert!(matches!(run(&t, &CityBudget::default()), Err(CityError::Parameter { name: "street width", .. })));
    }
    refused(&|s| s.gap = [Mu(1.0), Mu(0.5)], "greatest gap");
    refused(&|s| s.yards.depth = [Mu(1.0), Mu(0.5)], "deepest yard");
    refused(&|s| s.kinds = vec![HouseKind { weight: 0, ..kind(1, 1.0, 1.0, 1) }], "weight");
    refused(&|s| s.kinds = vec![kind(1, 0.001, 1.0, 1)], "house size");
}

#[test]
fn a_town_that_contradicts_itself_is_refused() {
    let town = blocks(1, 1, 20.0, true, 1);
    let bad = |change: &dyn Fn(&mut Town)| {
        let mut t = town.clone();
        change(&mut t);
        run(&t, &CityBudget::default()).expect_err("a refusal")
    };
    assert!(matches!(bad(&|t| t.streets.push(t.streets[0].clone())), CityError::StreetTwice { .. }));
    assert!(matches!(bad(&|t| t.streets[0].steps.truncate(1)), CityError::TooFewSteps { .. }));
    assert!(matches!(bad(&|t| t.streets[1].steps[0].key = t.streets[0].steps[0].key), CityError::StepTwice { .. }));
    assert!(matches!(bad(&|t| t.streets[0].steps[1].at.x += 1), CityError::Spans { .. }));
    assert!(matches!(bad(&|t| t.rows[0].style = 1), CityError::Row { .. }));
    assert!(matches!(bad(&|t| t.rows[0].between = Some((StepKey(1), StepKey(1)))), CityError::Row { .. }));
    assert!(matches!(bad(&|t| t.rows.push(t.rows[0])), CityError::RowTwice { .. }));
    assert!(matches!(bad(&|t| t.styles[0].kinds.clear()), CityError::Kinds { .. }));
}

#[test]
fn work_past_the_budget_is_refused() {
    let town = blocks(3, 3, 20.0, true, 1);
    let full = CityBudget::default();
    for (budget, what) in [
        (CityBudget { max_points: 20, ..full }, "street points"),
        (CityBudget { max_vertices: 5, ..full }, "obstacle vertices"),
        (CityBudget { max_lots: 50, ..full }, "houses"),
        (CityBudget { max_cells: 50, ..full }, "cells"),
    ] {
        assert!(matches!(run(&town, &budget), Err(CityError::TooMany { what: w, .. }) if w == what), "{what}");
    }
    assert!(matches!(run(&town, &CityBudget { max_checks: 5000, ..full }), Err(CityError::TooMuchWork { max: 5000 })));
    // A street across the whole map with the smallest houses, and many streets on one line.
    let long = |n: u32| {
        let street = |i: u32| Street {
            id: id(u64::from(i) + 1),
            steps: [-1_000_000, 1_000_000].iter().zip(0..).map(|(&x, k)| Step { key: StepKey(i * 2 + k), at: GridPoint::new(x * 1024, 0) }).collect(),
            width: Mu(1.0),
            line: Line::Straight,
        };
        let rows = (0..n).map(|i| Row { street: id(u64::from(i) + 1), side: Side::Left, between: None, style: 0 }).collect();
        Town { streets: (0..n).map(street).collect(), rows, styles: vec![style(1.0, 1)], obstacles: Vec::new() }
    };
    assert!(matches!(run(&long(1), &full), Err(CityError::TooMany { what: "houses", .. })));
    let mut piled = long(150);
    for s in &mut piled.streets {
        for step in &mut s.steps {
            step.at.x /= 4000;
        }
    }
    let got = run(&piled, &CityBudget { max_checks: 1 << 20, ..full });
    assert!(matches!(got, Err(CityError::TooMuchWork { .. })), "{got:?}");
}

#[test]
fn a_house_key_is_stored_as_a_slot_and_read_back() {
    for way in [Way::Ahead, Way::Back] {
        for side in [Side::Left, Side::Right] {
            let key = HouseKey { step: StepKey(u32::MAX - 3), way, side, ordinal: 9 };
            assert_eq!(HouseKey::from_slot(key.slot()), Some(key));
        }
    }
    assert_eq!(HouseKey::from_slot(SlotKey { cell: [1, 4], ordinal: 0 }), None);
}

#[test]
fn streets_and_houses_from_hostile_numbers() {
    let mut words = Stream(12);
    let seed: Vec<u8> = (0..32).flat_map(|_| words.word().to_le_bytes()).collect();
    hammer(&HammerConfig::new("houses along streets", 1500), &seed, |bytes| {
        let mut at = 0usize;
        let mut byte = || {
            at += 1;
            bytes.get(at - 1).copied().unwrap_or(0)
        };
        let mut n = |bits: u32| {
            let v = (0..4).fold(0i64, |v, _| v << 8 | i64::from(byte()));
            (v % (1i64 << bits)) - (1i64 << (bits - 1))
        };
        let spread = [9, 14, 18, 31][(n(8) & 3) as usize];
        let streets: Vec<Street> = (0..3u32)
            .map(|i| Street {
                id: id(u64::from(i) + 1),
                steps: (0..4).map(|k| Step { key: StepKey(i * 4 + k), at: GridPoint::new(n(spread), n(spread)) }).collect(),
                width: Mu(n(13) as f64 / 1024.0),
                line: Line::Straight,
            })
            .collect();
        let kinds = (0..3)
            .map(|i| HouseKind { id: i, footprint: GridRect::new(GridPoint::new(n(12) - 2080, n(12) - 2080), GridPoint::new(n(12), n(12))), weight: 1 })
            .collect();
        let s = RowStyle {
            kinds,
            set_back: Mu(n(12) as f64 / 1024.0),
            stagger: Mu(0.1),
            yards: Yards { share: 0.5, depth: [Mu(0.0), Mu(n(14) as f64 / 1024.0)] },
            gap: [Mu(0.0), Mu(1.0)],
            density: 1.0,
            variety: 1.0,
            seed: Seed(n(30) as u64),
        };
        let town =
            Town { rows: crate::support::both_sides(&streets, 0), streets, styles: vec![s], obstacles: vec![shape(&[[0.0, 0.0], [3.0, 1.0], [2.0, 4.0]])] };
        let budget = CityBudget { max_lots: 2000, max_checks: 1 << 20, ..CityBudget::default() };
        let limits = Limits::default();
        let _ = rows(&town, &limits, &budget);
        let house = Standing {
            id: id(7),
            key: HouseKey { step: StepKey(n(5) as u32), way: Way::Back, side: Side::Left, ordinal: n(4) as u32 },
            kind: 1,
            footprint: GridRect::new(GridPoint::new(n(31), n(12)), GridPoint::new(n(12), n(31))),
            xform: Xform { x: n(40), y: n(31), rotation: n(16) as u16, scale: n(31) as u32, flip: n(4) > 0 },
            by_hand: PlacementOverrides { variant: n(4) > 0, pinned: n(4) > 0, ..PlacementOverrides::default() },
        };
        let _ = rederive(&town, &[house], &limits, &budget);
    });
}
