//! Paused World pans, apart from the coast and dungeon workloads.
use super::*;
use fantasymapcraft_doc::{PlacementOverrides, RefId, SymbolChoice, Xform};

fn map(n: usize) -> Result<Map, String> {
    let mut bk = Bookkeeping::default();
    let map = Map::new(
        MapMeta {
            id: MapId::from_bytes([53; 16]),
            kind: MapKind::World,
            title: "Speed measurements".into(),
            extent: GridRect::new(GridPoint::new(-16_777_216, -12_582_912), GridPoint::new(16_777_216, 12_582_912)),
            seed: Seed(5),
            grid: None,
            min_feature_mu: 0.5,
            limits: Limits::default(),
        },
        &mut bk,
    )
    .map_err(|e| format!("{e:?}"))?;
    let choice = SymbolChoice::Slot { slot: RefId::new("tree.conifer").map_err(|e| format!("{e:?}"))?, variant_seed: Seed(5) };
    let contents = (0..n)
        .map(|i| {
            ObjectContent::new(
                "Tree",
                Payload::Instance {
                    choice: choice.clone(),
                    xform: Xform::at(GridPoint::new((i % 100) as i64 * 32_768, (i / 100) as i64 * 32_768)),
                    area: None,
                    placement: PlacementOverrides::default(),
                },
            )
        })
        .collect();
    map.with_new_objects(CoreKind::WorldTerrain, None, contents, &mut bk).map(|(map, _)| map).map_err(|e| format!("{e:?}"))
}

pub(super) fn measure(a: &Args, bench: &Bench) -> Result<(), String> {
    println!(
        "# World symbol pans\n\n1,000 and 10,000 hand-placed symbols, no adapting fills. Camera changes with two paused frames each; idle frames apart.\n"
    );
    println!("| Symbols | Frames | UI frame ms p50 / p95 / max (n) |\n|---:|---|---|");
    for n in [1_000, 10_000] {
        let look = fantasymapcraft_tools::packs::host_look(MapKind::World).map_err(|e| format!("{e:?}"))?;
        let packs = fantasymapcraft_tools::packs::host_packs().map_err(|e| format!("{e:?}"))?;
        let mut s = Session::with_map(map(n)?, Some(look)).map_err(|e| format!("{e:?}"))?.with_packs(packs).with_fonts(fantasymapcraft_tools::host_fonts());
        let fs = MemFs::new();
        let target = ReplaceTarget { dir: Box::new(fs.dir("user")), name: Name::new("symbols.fmap").map_err(|e| format!("{e:?}"))? };
        let stamp = fantasymapcraft_format::Stamp::new("budgets", 0, 0).map_err(|e| format!("{e:?}"))?;
        s.save_to(&target, &stamp).map_err(|e| format!("{e:?}"))?;
        let (mut r, _, _, _) = open_rotating(&fs, bench, MemoryLimits::default(), "symbols.fmap", (Zoom::Fit, None), None)?;
        r.h.state_mut().canvas_look_at(Some(([800.0, 800.0], 0.75)));
        let from = r.now();
        r.step();
        r.until_drawn(from, &mut Vec::new(), &mut Vec::new())?;
        for _ in 0..a.warm.max(3) {
            r.step();
        }
        let idle: Vec<_> = (0..a.timed).map(|_| r.step()).collect();
        let (mut moving, mut paused, mut settled) = (Vec::new(), Vec::new(), Vec::new());
        for i in 0..a.timed {
            r.h.state_mut().canvas_look_at(Some(([800.0 + (i + 1) as f64 * 12.0, 800.0], 0.75)));
            moving.push(r.step());
            paused.push(r.step());
            settled.push(r.step());
        }
        for (name, frames) in [("idle", idle), ("moving", moving), ("first paused", paused), ("second paused", settled)] {
            println!("| {n} | {name} | {} |", spread(&frames));
        }
        let from = r.now();
        r.until_drawn(from, &mut Vec::new(), &mut Vec::new())?;
        println!("\n{}\n", r.h.state().canvas_route().sentence(false));
    }
    Ok(())
}
