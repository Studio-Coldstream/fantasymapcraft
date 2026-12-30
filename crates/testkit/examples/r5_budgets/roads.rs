//! A moved road beside one or many adapting woods, holding the total symbol count fixed.
use super::speed::{command, symbols};
use super::*;

pub(super) fn fixture(woods: usize, workers: usize) -> Result<(Map, u64, usize), String> {
    let mut h = Host::new(symbols(0)?.0, workers)?;
    let road = object(&h.run("route.draw", json!({"class":"road", "steps":[[0,64],[7920,64]]}))?)?;
    for i in 0..woods {
        let (left, right) = if woods == 1 { (0, 7920) } else { (i * 132, i * 132 + 112) };
        h.run(
            "scatter.fill",
            json!({
                "polygon": [[[left,0],[right,0],[right,128],[left,128]]],
                "mix": [{"slot":"tree.conifer"}], "spacing": 12, "seed": i,
                "keep_on_land": false, "adapts": true, "places": false,
                "avoid": [{"object":road}], "roads": "feet"
            }),
        )?;
    }
    let trees = h.map()?.objects().iter().filter(|o| matches!(o.payload(), Payload::Instance { .. })).count();
    let padding = 10_000usize.checked_sub(trees).ok_or("woods exceed 10,000 symbols")?;
    let contents = symbols(padding)?.0.objects().iter().map(|o| o.content().clone()).collect();
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(h.map()?.max_id().ok_or("no map ids")?.raw() + 1);
    let map = h.map()?.with_new_objects(CoreKind::WorldTerrain, None, contents, &mut bk).map_err(|e| say(&e))?.0;
    Ok((map, road, trees))
}

pub(super) fn measure(a: &Args) -> Result<(), String> {
    println!("Road moved beside 1 or 60 adapting woods; exactly 10,000 symbols including hand-placed padding.\n");
    println!("| Woods | Trees in woods | Admission ms | Commit ms | Hash |\n|---:|---:|---:|---:|---|");
    for woods in [1, 60] {
        let (map, road, trees) = fixture(woods, a.workers)?;
        let mut h = Host::new(map, a.workers)?;
        let original = serde_json::to_vec(h.map()?).map_err(|e| e.to_string())?;
        let (admit, commit) = command(&mut h, "object.move", json!({"ids":[road], "offset":[0,8]}))?;
        let moved = serde_json::to_vec(h.map()?).map_err(|e| e.to_string())?;
        println!("| {woods} | {trees} | {admit:.3} | {commit:.3} | {} |", h.hash()?);
        command(&mut h, "history.undo", json!({}))?;
        if serde_json::to_vec(h.map()?).map_err(|e| e.to_string())? != original {
            return Err("road undo changed original bytes".into());
        }
        command(&mut h, "history.redo", json!({}))?;
        if serde_json::to_vec(h.map()?).map_err(|e| e.to_string())? != moved {
            return Err("road redo changed moved bytes".into());
        }
    }
    Ok(())
}
