//! Ordinary World edits, apart from the larger mixed R5 workload.
use super::*;
use fantasymapcraft_doc::{PlacementOverrides, RefId, SlotKey, SymbolChoice, Xform};
use fantasymapcraft_engine::{Admission, Call, Settled};

pub(super) fn symbols(n: usize) -> Result<(Map, Vec<ObjectId>), String> {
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
    .map_err(|e| say(&e))?;
    let choice = SymbolChoice::Slot { slot: RefId::new("tree.conifer").map_err(|e| say(&e))?, variant_seed: Seed(5) };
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
    map.with_new_objects(CoreKind::WorldTerrain, None, contents, &mut bk).map_err(|e| say(&e))
}

/// Admission and commitment are timed apart; all waits have a wall-clock bound.
pub(super) fn command(h: &mut Host, name: &str, params: Value) -> Result<(f64, f64), String> {
    let cancel = CancelToken::new();
    let start = Instant::now();
    let admitted = h
        .registry
        .admit(&mut h.s, name, params, &Call { invocation: None, authority: &h.authority, cancel: &cancel, progress: &NoProgress })
        .map_err(|e| say(&e))?;
    let admission = start.elapsed().as_secs_f64() * 1000.0;
    let Admission::Pending { admitted, .. } = admitted else { return Err(format!("{name} did not admit an edit")) };
    let start = Instant::now();
    while start.elapsed().as_secs() < 60 {
        for result in h.s.commit_ready() {
            if result.tx() == admitted.tx {
                return match result {
                    Settled::Committed(_) => Ok((admission, start.elapsed().as_secs_f64() * 1000.0)),
                    other => Err(format!("{name}: {other:?}")),
                };
            }
        }
        h.s.work(&h.threads, WorkBudget { max_jobs: 8, backlog: 1024 }).map_err(|e| say(&e))?;
    }
    Err(format!("{name} did not commit within 60 seconds"))
}

pub(super) fn measure(a: &Args) -> Result<(), String> {
    if a.parts.contains("history") {
        return history(a);
    }
    println!("Ordinary World symbols, no adapting fills. Fresh session per row; setup and verification excluded.\n");
    println!("| Symbols | Moved | Admission ms | Commit ms | Hash after move |\n|---:|---:|---:|---:|---|");
    for n in [1_000, 10_000] {
        let (map, ids) = symbols(n)?;
        for moved in [1, 100] {
            let mut h = Host::new(map.clone(), a.workers)?;
            let before = serde_json::to_vec(h.map()?).map_err(|e| e.to_string())?;
            let ids: Vec<_> = ids.iter().take(moved).map(|id| id.raw()).collect();
            let (admit, commit) = command(&mut h, "object.move", json!({"ids": ids, "offset": [2.5, -1.5]}))?;
            let after = serde_json::to_vec(h.map()?).map_err(|e| e.to_string())?;
            println!("| {n} | {moved} | {admit:.3} | {commit:.3} | {} |", h.hash()?);
            command(&mut h, "history.undo", json!({}))?;
            if serde_json::to_vec(h.map()?).map_err(|e| e.to_string())? != before {
                return Err("undo changed the original map bytes".into());
            }
            command(&mut h, "history.redo", json!({}))?;
            if serde_json::to_vec(h.map()?).map_err(|e| e.to_string())? != after {
                return Err("redo changed the moved map bytes".into());
            }
        }
    }
    Ok(())
}

pub(super) fn wood(n: usize, workers: usize) -> Result<(Map, u64), String> {
    let mut h = Host::new(symbols(0)?.0, workers)?;
    let fill = h
        .run(
            "scatter.fill",
            json!({
                "polygon": [[[0,0],[3200,0],[3200,3200],[0,3200]]],
                "mix": [{"slot":"tree.conifer"}], "spacing": 8, "density": 0,
                "keep_on_land": false, "adapts": false, "seed": 5
            }),
        )?
        .value["fill"]
        .as_u64()
        .ok_or("fill command returned no fill")?;
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(h.map()?.max_id().ok_or("no map ids")?.raw() + 1);
    let contents = symbols(10_000)?
        .0
        .objects()
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let mut c = o.content().clone();
            if i < n
                && let Payload::Instance { area, .. } = &mut c.payload
            {
                *area = ObjectId::from_raw(fill).map(|id| (id, SlotKey { cell: [i as i32, 0], ordinal: 0 }));
            }
            c
        })
        .collect();
    let (map, _) = h.map()?.with_new_objects(CoreKind::WorldTerrain, None, contents, &mut bk).map_err(|e| say(&e))?;
    let count = map.objects().iter().filter(|o| matches!(o.payload(), Payload::Instance { .. })).count();
    if count != 10_000 {
        return Err(format!("expected 10,000 symbols, found {count}"));
    }
    Ok((map, fill))
}

fn history(a: &Args) -> Result<(), String> {
    println!("10,000 symbols; one frozen wood, exact membership; setup and verification excluded.\n");
    println!("| Trees deleted | Operation | Admission ms | Commit ms | Diff check ms | Hash |\n|---:|---|---:|---:|---:|---|");
    for n in [1_000, 5_000] {
        let (map, fill) = wood(n, a.workers)?;
        let original = serde_json::to_vec(&map).map_err(|e| e.to_string())?;
        let mut h = Host::new(map, a.workers)?;
        let mut deleted = Vec::new();
        for (name, params) in [("object.delete", json!({"ids":[fill]})), ("history.undo", json!({})), ("history.redo", json!({}))] {
            let before = h.map()?.clone();
            let (admit, commit) = command(&mut h, name, params)?;
            let patches = fantasymapcraft_format::diff(&before, h.map()?).map_err(|e| say(&e))?;
            let mut bk = Bookkeeping::default();
            bk.ids.raise_floor(before.max_id().ok_or("no ids")?.raw() + 1);
            let start = Instant::now();
            let checked = fantasymapcraft_format::Patch::apply_all(&patches, &before, &mut bk, &mut Map::with_object).map_err(|e| say(&e))?;
            let check = start.elapsed().as_secs_f64() * 1000.0;
            let bytes = serde_json::to_vec(h.map()?).map_err(|e| e.to_string())?;
            if serde_json::to_vec(&checked).map_err(|e| e.to_string())? != bytes {
                return Err("diff check changed map bytes".into());
            }
            match name {
                "object.delete" => deleted = bytes,
                "history.undo" if bytes != original => return Err("undo changed original map bytes".into()),
                "history.redo" if bytes != deleted => return Err("redo changed deleted map bytes".into()),
                _ => {}
            }
            println!("| {n} | {name} | {admit:.3} | {commit:.3} | {check:.3} | {} |", h.hash()?);
        }
    }
    Ok(())
}
