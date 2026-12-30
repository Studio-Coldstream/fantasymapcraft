//! Writes D364 compatibility fixtures once, from original inputs, under CC0-1.0.
//! Run this source at pre-D364 commit 842d2a0d; never regenerate committed fixtures with a later reader.
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Decoration, ObjectContent, Payload, TitleBox};
use fantasymapcraft_engine::Session;
use fantasymapcraft_testkit::golden;
use serde_json::json;
use std::path::PathBuf;
fn text(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}
fn main() -> Result<(), String> {
    let folder = std::env::args_os().nth(1).map(PathBuf::from).ok_or("give an empty output folder")?;
    std::fs::create_dir_all(&folder).map_err(text)?;
    for (pack, look) in [("world-parchment", "parchment"), ("world-pencil", "graphite")] {
        let session = golden::made(&[
            json!({"tool":"map.new","args":{"kind":"world","seed":364,"title":"Old Marches","half_extent_mu":700}}),
            json!({"tool":"look.apply","args":{"pack":pack,"look":look}}),
        ])?;
        let mut map = session.map().ok_or("no map")?.clone();
        let mut bk = Bookkeeping::default();
        bk.ids.raise_floor(map.max_id().map_or(1, |id| id.raw().saturating_add(1)));
        for (row, border) in ["plain", "double", "notched", "banner"].into_iter().enumerate() {
            let title: TitleBox = serde_json::from_value(json!({"at":[0,(-500 + row as i64 * 280)*1024],"text":"Old Marches","subtitle":"In the west","style":"names.default","border":border,"size":1.5})).map_err(text)?;
            map = map
                .with_new_object(CoreKind::WorldFinish, None, ObjectContent::new("Title", Payload::Decoration(Decoration::Title(title))), &mut bk)
                .map_err(text)?
                .0;
        }
        let plain = serde_json::to_vec(&map).map_err(text)?;
        let hash = map.semantic_hash().to_string();
        let picture = golden::pictures("legacy-titles", map.clone())?.into_iter().next().ok_or("no picture")?;
        let mut session = Session::with_map(map, None).map_err(text)?;
        let bytes = golden::saved(&mut session)?;
        for (suffix, bytes) in [("json", plain), ("hash", hash.into_bytes()), ("png", golden::png(&picture)?), ("fmap", bytes)] {
            let to = folder.join(format!("{look}.{suffix}"));
            if to.exists() {
                return Err(format!("{} already exists", to.display()));
            }
            std::fs::write(&to, bytes).map_err(text)?;
            println!("{}", to.display());
        }
    }
    Ok(())
}
