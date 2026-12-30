//! Own generated fixtures shared with the canvas measuring program, not map-format golden files.
use super::*;

pub(super) fn write(a: &Args) -> Result<(), String> {
    std::fs::create_dir_all(&a.out).map_err(|e| e.to_string())?;
    let (map, ids) = speed::symbols(10_000)?;
    let selected: Vec<_> = (0..100).map(|i| ids[(i / 10) * 100 + i % 10].raw()).collect();
    save(a, "symbols", &map, json!({"ids": selected}))?;
    for n in [1_000, 5_000] {
        let (map, fill) = speed::wood(n, a.workers)?;
        save(a, &format!("wood-{n}"), &map, json!({"id":fill}))?;
    }
    for n in [1, 60] {
        let (map, road, _) = roads::fixture(n, a.workers)?;
        save(a, &format!("road-{n}"), &map, json!({"id":road}))?;
    }
    println!("Wrote five own generated measurement fixtures to {}.", a.out.display());
    Ok(())
}

fn save(a: &Args, name: &str, map: &Map, mut metadata: Value) -> Result<(), String> {
    metadata["map"] = serde_json::to_value(map).map_err(|e| e.to_string())?;
    std::fs::write(a.out.join(format!("{name}.json")), serde_json::to_vec(&metadata).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}
