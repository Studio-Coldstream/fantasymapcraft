//! Sheets: each candidate drawn in its own numbered cell, and an index that reads the same on
//! every system.

use std::sync::Arc;

use fantasymapcraft_base::Seed;
use fantasymapcraft_derive::{Item, Paint, PathStyle};
use fantasymapcraft_geom::{GridRect, MultiPolygon};
use fantasymapcraft_pack::{Geometry, Role, Symbol};
use packtool::generators::{self, KIT, REFERENCE};
use packtool::out::Out;
use packtool::sheet::{self, Entry};

fn within(inner: GridRect, outer: GridRect) -> bool {
    outer.contains(inner.min()) && outer.contains(inner.max())
}

fn apart(a: GridRect, b: GridRect) -> bool {
    a.max().x <= b.min().x || b.max().x <= a.min().x || a.max().y <= b.min().y || b.max().y <= a.min().y
}

fn entries(seeds: impl IntoIterator<Item = u64>) -> Vec<Entry> {
    let seeds: Vec<Seed> = seeds.into_iter().map(Seed).collect();
    generators::generate(&REFERENCE, None, &seeds).unwrap().into_iter().map(|c| Entry { source: c.file_name(), symbol: c.symbol }).collect()
}

/// The sheet's filled paths.
fn fills(items: &[Item]) -> Vec<(&Arc<MultiPolygon>, Paint)> {
    items.iter().filter_map(|item| if let Item::Path { geom, style: PathStyle::Fill, paint } = item { Some((geom, *paint)) } else { None }).collect()
}

/// Whether every part of `symbol` is filled, in its role's paint, where it belongs in `drawing`
/// (its bounds scaled to the drawing, within two quanta for rounding).
fn drawn_in(symbol: &Symbol, drawing: GridRect, fills: &[(&Arc<MultiPolygon>, Paint)]) -> bool {
    let (w, sx) = (i128::from(drawing.max().x - drawing.min().x), i128::from(symbol.size().x));
    let at = |v: i64, o: i64| i128::from(o) + i128::from(v) * w / sx;
    let near = |a: i128, b: i64| (a - i128::from(b)).abs() <= 2;
    symbol.parts().iter().all(|part| {
        let Geometry::Fill(region) = &part.geometry else { return false };
        let Some(b) = region.bounds() else { return false };
        fills.iter().any(|(geom, paint)| {
            *paint == Paint::Solid(sheet::paint(part.role))
                && geom.bounds().is_some_and(|g| {
                    near(at(b.min().x, drawing.min().x), g.min().x)
                        && near(at(b.min().y, drawing.min().y), g.min().y)
                        && near(at(b.max().x, drawing.min().x), g.max().x)
                        && near(at(b.max().y, drawing.min().y), g.max().y)
                })
        })
    })
}

#[test]
fn every_candidate_is_drawn_twice_inside_its_own_cell() {
    let entries = entries(1..=10);
    let built = sheet::build(&entries).unwrap();
    let fills = fills(built.list.items());
    assert_eq!(built.cells.len(), entries.len());
    for (i, cell) in built.cells.iter().enumerate() {
        assert_eq!(cell.source, entries[i].source, "cells are numbered in the candidates' order");
        assert!(within(cell.cell, built.area), "cell {} leaves the sheet", cell.number);
        for drawing in [cell.large, cell.small] {
            assert!(within(drawing, cell.cell), "a drawing leaves cell {}", cell.number);
            assert!(drawn_in(&entries[i].symbol, drawing, &fills), "cell {}: a part of its candidate is not drawn where it belongs", cell.number);
        }
        assert!(apart(cell.large, cell.small), "cell {}'s drawings overlap", cell.number);
        let width = |r: GridRect| r.max().x - r.min().x;
        assert!(width(cell.large) > 3 * width(cell.small), "cell {}: the large drawing is not about 4x the map-size one", cell.number);
        for other in built.cells.iter().skip(i + 1) {
            assert!(apart(cell.cell, other.cell), "cells {} and {} overlap", cell.number, other.number);
        }
    }
}

/// Below the cells, each slot's candidates stand at map size on a filled stretch of land, side
/// by side: one band per slot, holding exactly that slot's cells, in every row of a band that
/// wraps (40 hills need more than one).
#[test]
fn every_candidate_also_stands_on_its_slots_land_beside_its_siblings() {
    let of = |theme: &generators::Theme, seeds: std::ops::RangeInclusive<u64>| -> Vec<Entry> {
        let seeds: Vec<Seed> = seeds.map(Seed).collect();
        generators::generate(theme, None, &seeds).unwrap().into_iter().map(|c| Entry { source: c.file_name(), symbol: c.symbol }).collect()
    };
    stands_on_land(&of(&KIT, 1..=3));
    let hills = of(&REFERENCE, 1..=40);
    let built = stands_on_land(&hills);
    let mut rows: Vec<i64> = built.cells.iter().map(|c| c.on_map.max().y).collect();
    rows.sort_unstable();
    rows.dedup();
    assert!(rows.len() > 1, "40 hills fit in one row of their band; the test no longer covers wrapping");
}

fn stands_on_land(entries: &[Entry]) -> sheet::Sheet {
    let built = sheet::build(entries).unwrap();
    let fills = fills(built.list.items());
    let lowest = built.cells.iter().map(|c| c.cell.max().y).max().unwrap();
    let mut shown = Vec::new();
    for (k, strip) in built.strips.iter().enumerate() {
        assert!(within(strip.band, built.area) && within(strip.land, strip.band), "band {} leaves the sheet", strip.slot);
        assert!(strip.band.min().y >= lowest, "band {} overlaps the cells", strip.slot);
        for other in built.strips.iter().skip(k + 1) {
            assert!(apart(strip.band, other.band), "bands {} and {} overlap", strip.slot, other.slot);
        }
        assert!(
            fills.iter().any(|(geom, paint)| *paint == Paint::Solid(sheet::paint(Role::Ground)) && geom.bounds() == Some(strip.land)),
            "band {} has no land",
            strip.slot
        );
        for (j, &n) in strip.numbers.iter().enumerate() {
            let cell = &built.cells[n as usize - 1];
            let symbol = &entries[n as usize - 1].symbol;
            assert_eq!(symbol.slot().as_str(), strip.slot, "cell {n} is shown on another slot's land");
            assert!(within(cell.on_map, strip.land), "cell {n}'s candidate leaves its land");
            let width = |r: GridRect| r.max().x - r.min().x;
            assert_eq!(width(cell.on_map), width(cell.small), "cell {n}'s candidate is not at map size on the land");
            assert!(drawn_in(symbol, cell.on_map, &fills), "cell {n}: a part of its candidate is not drawn on the land");
            for &m in &strip.numbers[j + 1..] {
                assert!(apart(cell.on_map, built.cells[m as usize - 1].on_map), "cells {n} and {m} overlap on the land");
            }
            shown.push(n);
        }
    }
    shown.sort_unstable();
    assert_eq!(shown, built.cells.iter().map(|c| c.number).collect::<Vec<_>>(), "every cell stands on land exactly once");
    built
}

/// Read from disk, so the sources are real paths: on Windows a path's own text has backslashes.
#[test]
fn the_index_names_each_candidate_by_a_slash_separated_path() {
    let base = std::env::temp_dir().join(format!("packtool-index-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let out = Out::new(&base, None).unwrap();
    let candidates = generators::generate(&REFERENCE, None, &[Seed(1), Seed(2)]).unwrap();
    generators::write(&out, &REFERENCE, &candidates).unwrap();
    let read = sheet::read(&generators::candidates_dir(out.path(), &REFERENCE)).unwrap();
    let index: toml::Table = sheet::index(&sheet::build(&read).unwrap(), &REFERENCE.id).unwrap().parse().unwrap();
    let named: Vec<&str> = index["cell"].as_array().unwrap().iter().map(|c| c["candidate"].as_str().unwrap()).collect();
    let expected: Vec<String> = candidates.iter().map(|c| format!("{}/{}", c.slot, c.file_name())).collect();
    assert_eq!(named, expected);
    std::fs::remove_dir_all(base).unwrap();
}
