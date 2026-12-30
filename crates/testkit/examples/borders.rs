//! Original D364 review sheet, using only our packs, fonts and geometric border.
//! cargo run --offline -p fantasymapcraft-testkit --example borders -- target/borders
use std::path::PathBuf;

use fantasymapcraft_derive::{CancelToken, NoProgress, Pixels};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Decoration, ObjectContent, PackItemRef, PackRef, Payload, RefId, TitleBorder, TitleBox};
use fantasymapcraft_engine::{Authority, Caller, Session};
use fantasymapcraft_testkit::{golden, test_pack};
use serde_json::json;

fn text(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}

fn main() -> Result<(), String> {
    let folder = std::env::args_os().nth(1).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("target/borders"));
    std::fs::create_dir_all(&folder).map_err(text)?;
    let registry = fantasymapcraft_tools::registry().map_err(text)?;
    let packs = golden::packs()?;
    let border_pack = packs.iter().find(|p| p.manifest().id.as_str() == test_pack::ID && p.manifest().version == 2).ok_or("missing border test pack")?;
    let (file, _) = test_pack::file(2)?;
    std::fs::write(folder.join("test-pack-2.fmpack"), file).map_err(text)?;
    let mut columns = Vec::new();
    for (pack, look, caption) in [("world-parchment", "parchment", "Parchment"), ("world-pencil", "graphite", "Pencil")] {
        let mut session = golden::made(&[
            json!({"tool":"map.new","args":{"kind":"world","seed":364,"title":caption,"half_extent_mu":700}}),
            json!({"tool":"look.apply","args":{"pack":pack,"look":look}}),
            json!({"tool":"label.add","args":{"text":caption,"anchor":{"point":[-500,-640]},"align":"start","style":"names.default"}}),
        ])?;
        let mut map = session.map().ok_or("no map")?.clone();
        let mut pinned = map.packs().to_vec();
        pinned.push(PackRef {
            id: RefId::new(test_pack::ID).map_err(text)?,
            version: 2,
            content_hash: border_pack.content_hash(),
            name: Some(test_pack::NAME.into()),
        });
        pinned.sort_by(|a, b| a.id.cmp(&b.id));
        map = map.with_look(map.look().clone(), pinned).map_err(text)?;
        let mut bk = Bookkeeping::default();
        for (row, (words, border, size, external)) in [
            ("Plain", TitleBorder::Plain, 1.5, false),
            ("Double", TitleBorder::Double, 1.5, false),
            ("Notched", TitleBorder::Notched, 1.5, false),
            ("Banner", TitleBorder::Banner, 1.5, false),
            ("Vale", TitleBorder::Plain, 1.0, true),
            ("The Marches beyond the Western Sea", TitleBorder::Plain, 1.0, true),
            ("Lined", TitleBorder::Plain, 3.0, true),
        ]
        .into_iter()
        .enumerate()
        {
            let at = fantasymapcraft_geom::GridPoint::new(0, (-570 + row as i64 * 170) * 1024);
            let title = TitleBox {
                at,
                text: words.into(),
                subtitle: None,
                style: RefId::new("names.default").map_err(text)?,
                border,
                drawn_as: if external {
                    Some(PackItemRef {
                        pack: RefId::new(test_pack::ID).map_err(text)?,
                        id: RefId::new(if words == "Lined" { test_pack::LINED_ID } else { test_pack::BORDER_ID }).map_err(text)?,
                    })
                } else {
                    None
                },
                size: Some(size).filter(|s| *s != 1.0),
                weight: None,
                colour: None,
                outline: None,
                panel: None,
            };
            // Every id issued for a direct fixture edit must be past those already held by the map.
            bk.ids.raise_floor(map.max_id().map_or(1, |id| id.raw().saturating_add(1)));
            map = map
                .with_new_object(CoreKind::WorldFinish, None, ObjectContent::new("Title", Payload::Decoration(Decoration::Title(title))), &mut bk)
                .map_err(text)?
                .0;
        }
        session = Session::with_map(map, None)
            .map_err(text)?
            .with_look(fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).map_err(text)?)
            .with_packs(packs.clone())
            .with_fonts(fantasymapcraft_tools::host_fonts());
        let out = registry
            .invoke(&mut session, "render.preview", json!({"max_side":1024}), &Authority::without_files(Caller::Mcp), &CancelToken::new(), &NoProgress)
            .map_err(text)?;
        if !out.notices.is_empty() {
            return Err(format!("{caption}: {:?}", out.notices));
        }
        columns.push(out.image.ok_or("no image")?);
    }
    let width: u32 = columns.iter().map(Pixels::width).sum();
    let height = columns.iter().map(Pixels::height).max().ok_or("no columns")?;
    let mut rgba = vec![255; width as usize * height as usize * 4];
    let mut left = 0;
    for column in columns {
        for y in 0..column.height() as usize {
            let start = (y * width as usize + left) * 4;
            let row = column.width() as usize * 4;
            rgba[start..start + row].copy_from_slice(&column.rgba()[y * row..(y + 1) * row]);
        }
        left += column.width() as usize;
    }
    let picture = Pixels::new(width, height, rgba).map_err(text)?;
    let to = folder.join("sheet.png");
    std::fs::write(&to, golden::png(&picture)?).map_err(text)?;
    println!("{}", to.display());
    Ok(())
}
