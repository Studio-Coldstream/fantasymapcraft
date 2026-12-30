//! Exports (§5.7): jobs on the committed map, written atomically through the caller's authority.

use fantasymapcraft_base::{Arg, Message};
use std::sync::Arc;

use fantasymapcraft_base::io::{Authority as Files, AuthorityKind, DirCap, IoRefusal, Name, PathRequest, ReplaceTarget, Source};
use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_doc::{CoreKind, MapKind};
use fantasymapcraft_engine::tools::export::{left_out, without_layers};
use fantasymapcraft_engine::{Admission, Authority, Call, Caller, Registry, Session, ToolError};
use fantasymapcraft_testkit::memfs::{MemDir, MemFs};
use serde_json::{Value, json};

use crate::{LAND, registry, world_session};

/// A file authority over one in-memory folder: a request is a file name in it.
struct OneFolder(MemFs);

impl OneFolder {
    fn dir(&self) -> MemDir {
        self.0.dir("out")
    }

    fn read(&self, name: &str) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        self.dir().open_read(&Name::new(name).ok()?).ok()?.read_to_end(&mut out).ok()?;
        Some(out)
    }
}

impl Files for OneFolder {
    fn describe(&self) -> AuthorityKind {
        AuthorityKind::User
    }

    fn open_read(&self, req: &PathRequest) -> Result<Box<dyn Source>, IoRefusal> {
        self.dir().open_read(&Name::new(req.as_str())?)
    }

    fn replace_target(&self, req: &PathRequest) -> Result<ReplaceTarget, IoRefusal> {
        Ok(ReplaceTarget { dir: Box::new(self.dir()), name: Name::new(req.as_str())? })
    }
}

fn export(r: &Registry, s: &mut Session, files: &Arc<OneFolder>, id: &str, params: Value) -> Result<Value, ToolError> {
    let authority = Authority::with_files(Caller::Cli, files.clone());
    r.invoke(s, id, params, &authority, &CancelToken::new(), &NoProgress).map(|o| o.value).map_err(|e| e.error)
}

fn decode_png(bytes: &[u8]) -> (u32, u32) {
    let (w, h, _) = decode_pixels(bytes);
    (w, h)
}

/// The width, height and RGBA pixels of a PNG.
fn decode_pixels(bytes: &[u8]) -> (u32, u32, Vec<[u8; 4]>) {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgba);
    (info.width, info.height, buf.as_chunks::<4>().0.to_vec())
}

#[test]
fn exports_write_files_that_decode_with_the_area_proportions() {
    let r = registry();
    let (mut s, _) = world_session();
    let files = Arc::new(OneFolder(MemFs::new()));
    let wide = json!({ "x0": 0, "y0": 0, "x1": 256, "y1": 64 });
    let out = export(&r, &mut s, &files, "export.png", json!({ "out": "map.png", "width": 128, "area": wide })).unwrap();
    let (w, h) = decode_png(&files.read("map.png").unwrap());
    assert_eq!((w, u64::from(h)), (128, out["height"].as_u64().unwrap()));
    assert!(w > h, "a wide area gives a wide image");
    export(&r, &mut s, &files, "export.svg", json!({ "out": "map.svg" })).unwrap();
    let svg = String::from_utf8(files.read("map.svg").unwrap()).unwrap();
    assert!(svg.contains("<svg") && svg.trim_end().ends_with("</svg>"));
    // Nothing but the two files: the temporary siblings were renamed or removed.
    assert_eq!(files.dir().list().unwrap().len(), 2);
}

#[test]
fn an_export_draws_the_committed_map_not_pending_edits() {
    let r = registry();
    let (mut s, _) = world_session();
    let files = Arc::new(OneFolder(MemFs::new()));
    export(&r, &mut s, &files, "export.png", json!({ "out": "before.png", "width": 64 })).unwrap();
    let authority = Authority::without_files(Caller::Cli);
    let call = Call { invocation: None, authority: &authority, cancel: &CancelToken::new(), progress: &NoProgress };
    let ring = json!([[-900.0, -900.0], [900.0, -900.0], [900.0, 900.0], [-900.0, 900.0]]);
    let admitted = r.admit(&mut s, "land.fill_polygon", json!({ "rings": [ring] }), &call).unwrap();
    assert!(matches!(admitted, Admission::Pending { .. }));
    export(&r, &mut s, &files, "export.png", json!({ "out": "pending.png", "width": 64 })).unwrap();
    assert_eq!(files.read("before.png"), files.read("pending.png"), "a pending edit leaked into the export");
    s.settle();
    export(&r, &mut s, &files, "export.png", json!({ "out": "after.png", "width": 64 })).unwrap();
    assert_ne!(files.read("before.png"), files.read("after.png"), "the committed edit is drawn");
}

#[test]
fn exports_past_the_pixel_ceiling_or_refused_by_the_authority_write_nothing() {
    let r = registry();
    let (mut s, _) = world_session();
    let files = Arc::new(OneFolder(MemFs::new()));
    let tall = json!({ "x0": 0, "y0": 0, "x1": 1, "y1": 512 });
    let e = export(&r, &mut s, &files, "export.png", json!({ "out": "tall.png", "width": 64, "area": tall })).unwrap_err();
    assert!(matches!(e, ToolError::BadParams { .. }), "{e:?}");
    let e = export(&r, &mut s, &files, "export.svg", json!({ "out": "sub/x.svg" })).unwrap_err();
    assert!(matches!(e, ToolError::File { .. }), "{e:?}");
    assert!(files.dir().list().unwrap().is_empty());
}

#[test]
fn an_export_is_admitted_by_the_memory_budget_before_it_allocates() {
    let r = registry();
    let (s, _) = world_session();
    let mut measured = s.clone();
    measured.measure_memory();
    let held = measured.memory().held();
    // Room for an export's fixed buffers and thin parts of a wide image, not for whole bands.
    let headroom = 3 << 20;
    let limits = fantasymapcraft_engine::MemoryLimits { budget: held + headroom, history_cap: 64 << 10, ..Default::default() };
    let mut tight = s.clone().with_memory_limits(limits).unwrap();
    let files = Arc::new(OneFolder(MemFs::new()));
    // The widest image: not even four rows of it fit, so it is refused before it is drawn.
    let e = export(&r, &mut tight, &files, "export.png", json!({ "out": "huge.png", "width": 16384 })).unwrap_err();
    assert!(matches!(e, ToolError::OverBudget { .. }), "{e:?}");
    assert!(files.dir().list().unwrap().is_empty(), "a refused job writes nothing");
    // A wide one is drawn in parts thin enough to fit: admitted within the budget, and whole.
    let wide = export(&r, &mut tight, &files, "export.png", json!({ "out": "wide.png", "width": 4096 })).unwrap();
    assert!(wide["memory"]["admitted"].as_u64().unwrap() <= headroom, "{wide}");
    assert_eq!(decode_png(&files.read("wide.png").unwrap()), (4096, 4096));
    let roomy = export(&r, &mut s.clone(), &files, "export.png", json!({ "out": "same.png", "width": 4096 })).unwrap();
    assert!(roomy["memory"]["admitted"].as_u64() > wide["memory"]["admitted"].as_u64(), "with room, whole bands are drawn");
    assert_eq!(files.read("wide.png"), files.read("same.png"), "thinner parts draw the same image");
}

/// Records every progress report.
#[derive(Default)]
struct Recorded(std::sync::RwLock<Vec<(u64, u64)>>);

impl fantasymapcraft_derive::Progress for Recorded {
    fn report(&self, done: u64, total: u64) {
        if let Ok(mut v) = self.0.write() {
            v.push((done, total));
        }
    }
}

#[test]
fn an_exports_progress_rises_across_its_phases_to_the_end() {
    let r = registry();
    let (mut s, _) = world_session();
    let files = Arc::new(OneFolder(MemFs::new()));
    let progress = Recorded::default();
    let authority = Authority::with_files(Caller::Cli, files.clone());
    r.invoke(
        &mut s,
        "export.png",
        json!({ "out": "p.png", "width": 64, "area": { "x0": 0, "y0": 0, "x1": 64, "y1": 2048 } }),
        &authority,
        &CancelToken::new(),
        &progress,
    )
    .unwrap();
    let reports = progress.0.into_inner().unwrap();
    assert!(reports.len() > 2, "{reports:?}");
    let total = reports[0].1;
    assert!(reports.iter().all(|&(d, t)| t == total && d <= t), "one total for the whole job: {reports:?}");
    assert!(reports.windows(2).all(|w| w[0].0 <= w[1].0), "progress never goes back: {reports:?}");
    assert_eq!(reports.last().map(|r| r.0), Some(total), "it ends at the total");
    let before_end = reports.iter().filter(|&&(d, _)| d > total / 10 && d < total).count();
    assert!(before_end > 0, "drawing reports progress after the display list is built: {reports:?}");
}

/// A comb of `teeth` one-unit teeth along `y`: four vertices a tooth, no two collinear.
fn comb(y: f64, teeth: u32) -> Value {
    let mut ring = vec![json!([-900.0, y - 10.0])];
    for k in 0..teeth {
        let x = -900.0 + 2.0 * f64::from(k);
        ring.extend([json!([x, y]), json!([x, y + 10.0]), json!([x + 1.0, y + 10.0]), json!([x + 1.0, y])]);
    }
    ring.push(json!([-900.0 + 2.0 * f64::from(teeth), y - 10.0]));
    json!({ "rings": [ring] })
}

#[test]
fn a_geometry_heavy_map_is_refused_an_export_its_budget_cannot_hold() {
    let r = registry();
    let (mut heavy, _) = world_session();
    let cli = Authority::without_files(Caller::Cli);
    for i in 0..10 {
        r.invoke(&mut heavy, "land.fill_polygon", comb(-800.0 + 150.0 * f64::from(i), 400), &cli, &CancelToken::new(), &NoProgress).unwrap();
    }
    let mut measured = heavy.clone();
    measured.measure_memory();
    let (held, map) = (measured.memory().held(), measured.memory().committed);
    let files = Arc::new(OneFolder(MemFs::new()));
    // Room for the map once more (a display list as large as the map) and a little: not for the
    // scene, path scratch and writer buffers its vertices need besides.
    let tight = fantasymapcraft_engine::MemoryLimits { budget: held + map + (256 << 10), history_cap: 64 << 10, ..Default::default() };
    for format in ["svg", "pdf"] {
        let mut s = heavy.clone().with_memory_limits(tight).unwrap();
        let e = export(&r, &mut s, &files, &format!("export.{format}"), json!({ "out": format!("heavy.{format}") })).unwrap_err();
        assert!(matches!(e, ToolError::OverBudget { .. }), "{e:?}");
        assert!(files.dir().list().unwrap().is_empty());
    }
    let roomy = fantasymapcraft_engine::MemoryLimits { budget: held + 32 * map + (8 << 20), history_cap: 64 << 10, ..Default::default() };
    let mut s = heavy.with_memory_limits(roomy).unwrap();
    export(&r, &mut s, &files, "export.svg", json!({ "out": "heavy.svg" })).unwrap();
}

/// A job prepared to run off the session's thread (the editor's exports) keeps its pinned map and
/// its working memory in the session's ledger while it lives: edits that go on beside it drop
/// history to keep within what the budget leaves, a second job that would not fit is refused, and
/// everything is released when the job is done.
#[test]
fn a_job_off_the_session_keeps_its_memory_in_the_session_budget_while_edits_go_on() {
    let r = registry();
    let (s, _) = world_session();
    let mut measured = s.clone();
    measured.measure_memory();
    let held = measured.memory().held();
    let budget = held + (4 << 20);
    let limits = fantasymapcraft_engine::MemoryLimits { budget, history_cap: budget, ..Default::default() };
    let mut s = s.with_memory_limits(limits).unwrap();
    let files = Arc::new(OneFolder(MemFs::new()));
    let authority = Authority::with_files(Caller::Ui, files.clone());
    let call = Call { invocation: None, authority: &authority, cancel: &CancelToken::new(), progress: &NoProgress };
    let mut job = r.prepare_job(&mut s, "export.png", json!({ "out": "bg.png", "width": 256 }), &call).unwrap();
    let reserved = job.memory().admitted + job.memory().allowance;
    s.measure_memory();
    assert_eq!(s.memory().reserved, reserved, "the job's memory is reserved in the session");
    assert!(s.memory().held() <= budget);

    for k in 0..6 {
        let d = 40.0 + 30.0 * f64::from(k);
        let ring = json!([[[-d, -d], [d, -d], [0.0, d]]]);
        r.invoke(&mut s, "land.fill_polygon", json!({ "rings": ring }), &Authority::without_files(Caller::Ui), &CancelToken::new(), &NoProgress).unwrap();
        let a = s.memory();
        let others = a.committed + a.speculative + a.pinned + a.reserved;
        assert!(a.history <= budget.saturating_sub(others), "history keeps within what the job leaves: {a:?}");
    }
    let second = r.prepare_job(&mut s, "export.png", json!({ "out": "two.png", "width": 4096 }), &call);
    assert!(matches!(second.map(|_| ()), Err(e) if matches!(e.error, ToolError::OverBudget { .. })), "no room for a second large job");

    let ran = std::thread::spawn(move || job.run(&authority, &CancelToken::new(), &NoProgress)).join().unwrap().unwrap();
    assert_eq!(ran.value["format"], "png");
    assert_eq!(decode_png(&files.read("bg.png").unwrap()).0, 256, "the job drew the map it pinned");
    s.measure_memory();
    assert_eq!((s.memory().reserved, s.memory().pinned), (0, 0), "released when the job is done");
}

// Export options (N-S-13, E6.2): crop, presets, toggles, export again.

#[test]
fn a_crop_exports_only_its_area() {
    let r = registry();
    let (s, _) = world_session();
    let files = Arc::new(OneFolder(MemFs::new()));
    // The land square covers (0, 0) to (256, 256) of a map from -1024 to 1024.
    let crop = |name: &str, x0: f64, y0: f64, x1: f64, y1: f64| {
        let area = json!({ "x0": x0, "y0": y0, "x1": x1, "y1": y1 });
        export(&r, &mut s.clone(), &files, "export.png", json!({ "out": name, "width": 32, "area": area })).unwrap();
        decode_pixels(&files.read(name).unwrap()).2
    };
    let whole = export(&r, &mut s.clone(), &files, "export.png", json!({ "out": "whole.png", "width": 64 })).unwrap();
    assert_eq!(whole["area"]["x0"], -1024.0, "without a crop the whole map is exported");
    let whole = decode_pixels(&files.read("whole.png").unwrap()).2;
    assert!(whole.contains(&LAND) && whole.iter().any(|p| *p != LAND), "the whole map has land and paper");
    assert!(crop("inside.png", 64.0, 64.0, 192.0, 192.0).iter().all(|p| *p == LAND), "a crop inside the land is only land");
    assert!(!crop("outside.png", -900.0, -900.0, -700.0, -700.0).contains(&LAND), "a crop away from the land has none of it");
}

/// A display list with a Names, a Land and a Finish group, one path each.
fn three_layer_list() -> fantasymapcraft_derive::DisplayList {
    use fantasymapcraft_derive::{Defs, DisplayList, Item, Lod, Opacity, Paint, PathStyle, ViewId};
    use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
    let ring = Ring::new([(0, 0), (1024, 0), (1024, 1024)].map(|(x, y)| GridPoint::new(x, y)), &fantasymapcraft_base::Limits::default()).unwrap();
    let geom = Arc::new(MultiPolygon::new([Polygon::new(ring, [])]));
    let group = |layer| Item::Group {
        layer,
        object: None,
        consequence: false,
        opacity: Opacity::OPAQUE,
        clip: None,
        items: vec![Item::Path { geom: geom.clone(), style: PathStyle::Fill, paint: Paint::Solid(fantasymapcraft_pack::Colour([0, 0, 0, 255])) }],
    };
    let items = [CoreKind::WorldLand, CoreKind::WorldNames, CoreKind::WorldFinish].map(group).into();
    DisplayList::new(items, Defs::default(), ViewId(1), Lod::FULL).unwrap()
}

fn layers(list: &fantasymapcraft_derive::DisplayList) -> Vec<CoreKind> {
    list.items().iter().filter_map(|i| if let fantasymapcraft_derive::Item::Group { layer, .. } = i { Some(*layer) } else { None }).collect()
}

/// Asserted on the Names core layer's display-list items, where every label's glyph run is drawn
/// (R5-TE2); a hand-built list isolates layer filtering from shaping.
#[test]
fn turning_text_off_removes_every_glyph_run() {
    let list = three_layer_list();
    let off = left_out(MapKind::World, false, true);
    let kept = without_layers(&list, &off).unwrap().expect("the Names group is left out");
    assert_eq!(layers(&kept), [CoreKind::WorldLand, CoreKind::WorldFinish], "only the Names layer goes, the rest keeps its order");
    assert!(!kept.items().iter().any(|i| matches!(i, fantasymapcraft_derive::Item::Glyphs { .. })));
    assert_eq!(left_out(MapKind::City, false, true), [CoreKind::CityNames]);
    assert!(without_layers(&list, &left_out(MapKind::World, true, true)).unwrap().is_none(), "with everything shown nothing is copied");
}

/// Strokes a decoration onto the Finish layer of `s`.
fn decorate(r: &Registry, s: &mut Session) {
    let stroke = json!({
        "new": { "kind": "mark_group", "core": "world.finish" },
        "brush": { "id": "solid-rough", "version": 1 },
        "mode": "add",
        "input": { "device": "mouse", "samples": [{ "t_ms": 0.0, "x": -500.0, "y": -500.0, "scale": 4.0 }, { "t_ms": 16.0, "x": 500.0, "y": 400.0, "scale": 4.0 }] },
    });
    crate::call(r, s, "brush.stroke", stroke).unwrap();
}

/// A world session whose packs have brushes.
fn brushed_session() -> Session {
    world_session().0.with_packs([crate::test_pack(), fantasymapcraft_engine::looks::development_pack().unwrap()])
}

#[test]
fn turning_decorations_off_removes_the_finish_layers_items() {
    let r = registry();
    let mut s = brushed_session();
    let files = Arc::new(OneFolder(MemFs::new()));
    export(&r, &mut s, &files, "export.svg", json!({ "out": "before.svg" })).unwrap();
    decorate(&r, &mut s);
    export(&r, &mut s, &files, "export.svg", json!({ "out": "on.svg" })).unwrap();
    let off = export(&r, &mut s, &files, "export.svg", json!({ "out": "off.svg", "decorations": false })).unwrap();
    assert_eq!(off["left_out"], json!(["world.finish"]));
    assert_ne!(files.read("on.svg"), files.read("before.svg"), "the decoration is drawn when shown");
    assert_eq!(files.read("off.svg"), files.read("before.svg"), "turned off, the Finish layer's items are gone and nothing else");
}

#[test]
fn a_print_preset_at_a_dpi_gives_the_sheets_size_in_pixels() {
    let r = registry();
    let (mut s, _) = world_session();
    let files = Arc::new(OneFolder(MemFs::new()));
    // A portrait area twice as tall as wide, on A4 (210 by 297 mm): the height fills the sheet.
    let tall = json!({ "x0": 0, "y0": 0, "x1": 64, "y1": 128 });
    let size = |dpi: u32, s: &mut Session| {
        let out = export(&r, s, &files, "export.png", json!({ "out": "a4.png", "preset": "print_a4", "dpi": dpi, "area": tall })).unwrap();
        let decoded = decode_png(&files.read("a4.png").unwrap());
        assert_eq!((u64::from(decoded.0), u64::from(decoded.1)), (out["width"].as_u64().unwrap(), out["height"].as_u64().unwrap()));
        decoded
    };
    // 297 mm at 300 dpi is 3508 pixels.
    assert_eq!(size(300, &mut s), (1754, 3508));
    let (w, h) = size(150, &mut s);
    assert_eq!((w * 2, h * 2), (1754, 3508), "half the dpi, half the pixels");
    let screen = export(&r, &mut s, &files, "export.png", json!({ "out": "hd.png", "preset": "screen_hd" })).unwrap();
    assert_eq!((screen["width"].as_u64(), screen["height"].as_u64()), (Some(1080), Some(1080)), "a square map fits the screen's height");
    let both = export(&r, &mut s, &files, "export.png", json!({ "out": "x.png", "preset": "screen_hd", "width": 10 })).unwrap_err();
    assert!(matches!(both, ToolError::BadParams { .. }), "{both:?}");
}

#[test]
fn a_narrow_crop_fits_inside_its_preset_or_is_refused() {
    let r = registry();
    let (mut s, _) = world_session();
    let files = Arc::new(OneFolder(MemFs::new()));
    // Portrait on screen_hd: 1080 by 1920. A 1 by 1200 crop rounds its width down to 1 pixel.
    let narrow = json!({ "x0": 0, "y0": 0, "x1": 1, "y1": 1200 });
    export(&r, &mut s, &files, "export.png", json!({ "out": "n.png", "preset": "screen_hd", "area": narrow })).unwrap();
    let (w, h) = decode_png(&files.read("n.png").unwrap());
    assert!(w <= 1080 && h <= 1920, "{w}x{h} is outside the portrait preset");
    // Too narrow to fit even one pixel wide: refused, not drawn past the preset.
    let sliver = json!({ "x0": 0, "y0": 0, "x1": 1, "y1": 3000 });
    let e = export(&r, &mut s, &files, "export.png", json!({ "out": "s.png", "preset": "screen_hd", "area": sliver })).unwrap_err();
    let ToolError::BadParams { detail } = &e else { panic!("{e:?}") };
    let expected = Message::new("the area is too narrow to fit `preset` {preset} at {dpi} dpi even one pixel wide; export a wider area or give a `width`")
        .with("preset", Arg::Literal("screen_hd".to_owned()))
        .with("dpi", 300u32);
    assert_eq!(detail.key(), expected.key());
    assert_eq!(detail.args().collect::<Vec<_>>(), expected.args().collect::<Vec<_>>());
    assert!(files.read("s.png").is_none());
}

#[test]
fn a_preset_past_the_pixel_ceiling_is_refused_before_drawing() {
    let r = registry();
    let (mut s, _) = world_session();
    let files = Arc::new(OneFolder(MemFs::new()));
    let progress = Recorded::default();
    let authority = Authority::with_files(Caller::Cli, files.clone());
    // A wide area on A3 at 1200 dpi: 420 mm is 19843 pixels.
    let params = json!({ "out": "a3.png", "preset": "print_a3", "dpi": 1200, "area": { "x0": 0, "y0": 0, "x1": 256, "y1": 64 } });
    let e = r.invoke(&mut s, "export.png", params, &authority, &CancelToken::new(), &progress).unwrap_err().error;
    let ToolError::BadParams { detail } = &e else { panic!("{e:?}") };
    let expected = Message::new(
        "`preset` {preset} at {dpi} dpi makes an image larger than {max} pixels a side, the largest that can be made; choose a lower `dpi` or a smaller preset",
    )
    .with("preset", Arg::Literal("print_a3".to_owned()))
    .with("dpi", 1200u32)
    .with("max", 16384u32);
    assert_eq!(detail.key(), expected.key());
    assert_eq!(detail.args().collect::<Vec<_>>(), expected.args().collect::<Vec<_>>());
    assert!(progress.0.into_inner().unwrap().is_empty(), "refused before the display list was built");
    assert!(files.dir().list().unwrap().is_empty());
}

#[test]
fn export_again_reproduces_identical_bytes() {
    let r = registry();
    let (mut s, _) = world_session();
    let files = Arc::new(OneFolder(MemFs::new()));
    let params = json!({ "out": "map.png", "preset": "screen_hd", "area": { "x0": -100, "y0": -50, "x1": 300, "y1": 250 }, "text": false });
    // The editor's route: a job prepared off the session records itself when it succeeds.
    let authority = Authority::with_files(Caller::Ui, files.clone());
    let call = Call { invocation: None, authority: &authority, cancel: &CancelToken::new(), progress: &NoProgress };
    let first = r.prepare_job(&mut s, "export.png", params, &call).unwrap().run(&authority, &CancelToken::new(), &NoProgress).unwrap().value;
    // A refused export is not the last one.
    export(&r, &mut s, &files, "export.svg", json!({ "out": "sub/x.svg" })).unwrap_err();
    // The destination is resolved again through this call's authority: another folder.
    let elsewhere = Arc::new(OneFolder(MemFs::new()));
    let again = export(&r, &mut s, &elsewhere, "export.again", json!({})).unwrap();
    assert_eq!(again["width"], first["width"]);
    assert_eq!(again["left_out"], json!(["world.names"]));
    assert_eq!(elsewhere.read("map.png"), files.read("map.png"), "the same parameters draw the same bytes");
    let e = r.invoke(&mut s, "export.again", json!({}), &Authority::without_files(Caller::Mcp), &CancelToken::new(), &NoProgress).unwrap_err().error;
    assert_eq!(e, ToolError::NoFileAccess { tool: "export.again" }, "the authority is checked on each run");
}

/// The user's "Export again" is theirs whatever automation exported since, and a client repeats
/// only what it exported itself: another's destination would be a place under its own folders.
#[test]
fn export_again_repeats_the_callers_own_export() {
    let r = registry();
    let (mut s, _) = world_session();
    let [user, one, two] = std::array::from_fn(|_| Arc::new(OneFolder(MemFs::new())));
    let mut by = |files: &Arc<OneFolder>, caller, id: &str, params| {
        let authority = Authority::with_files(caller, files.clone());
        r.invoke(&mut s, id, params, &authority, &CancelToken::new(), &NoProgress).map(|o| o.value["out"].as_str().unwrap().to_owned()).map_err(|e| e.error)
    };
    by(&user, Caller::Ui, "export.png", json!({ "out": "mine.png", "width": 64 })).unwrap();
    by(&one, Caller::Mcp, "export.svg", json!({ "out": "theirs.svg" })).unwrap();
    assert_eq!(by(&user, Caller::Ui, "export.again", json!({})).unwrap(), "mine.png");
    assert!(by(&two, Caller::Mcp, "export.again", json!({})).is_err());
    assert_eq!(by(&one, Caller::Mcp, "export.again", json!({})).unwrap(), "theirs.svg");
    assert!(two.dir().list().unwrap().is_empty());
}

#[test]
fn export_again_with_no_prior_export_is_refused() {
    let r = registry();
    let (mut s, _) = world_session();
    let files = Arc::new(OneFolder(MemFs::new()));
    let e = export(&r, &mut s, &files, "export.again", json!({})).unwrap_err();
    assert!(matches!(&e, ToolError::Failed(m) if m.english().contains("Nothing has been exported")), "{e:?}");
    export(&r, &mut s, &files, "export.png", json!({ "out": "huge.png", "width": 64, "area": { "x0": 0, "y0": 0, "x1": 1, "y1": 512 } })).unwrap_err();
    assert!(export(&r, &mut s, &files, "export.again", json!({})).is_err(), "a refused export is nothing to repeat");
    assert!(files.dir().list().unwrap().is_empty());
}

/// No text kind exists yet, so the Names layer cannot hold content: the Finish layer's decoration
/// stands for both.
#[test]
fn the_map_hash_is_unchanged_by_toggles() {
    let r = registry();
    let mut s = brushed_session();
    decorate(&r, &mut s);
    let files = Arc::new(OneFolder(MemFs::new()));
    let describe = |s: &mut Session| crate::call(&r, s, "map.describe", json!({})).unwrap().value;
    let (hash, content) = (s.map().unwrap().semantic_hash(), describe(&mut s));
    export(&r, &mut s, &files, "export.svg", json!({ "out": "on.svg" })).unwrap();
    export(&r, &mut s, &files, "export.png", json!({ "out": "on.png", "width": 64 })).unwrap();
    let out = export(&r, &mut s, &files, "export.svg", json!({ "out": "off.svg", "text": false, "decorations": false })).unwrap();
    assert_eq!(out["left_out"], json!(["world.names", "world.finish"]));
    export(&r, &mut s, &files, "export.png", json!({ "out": "off.png", "width": 64, "text": false, "decorations": false })).unwrap();
    let (on, off) = (files.read("on.svg").unwrap(), files.read("off.svg").unwrap());
    assert!(off.len() < on.len(), "turned off, the decoration is not in the SVG");
    assert_ne!(files.read("off.png"), files.read("on.png"), "nor in the PNG");
    assert_eq!(s.map().unwrap().semantic_hash(), hash, "the map's hash is unchanged by both exports");
    assert_eq!(describe(&mut s), content, "and so is its content");
    let shown = export(&r, &mut s, &files, "export.svg", json!({ "out": "again.svg" })).unwrap();
    export(&r, &mut s, &files, "export.png", json!({ "out": "again.png", "width": 64 })).unwrap();
    assert_eq!(shown["left_out"], json!([]), "the toggles are the export's, not the map's");
    assert_eq!(files.read("again.svg"), Some(on), "turned on again, the SVG is what it was");
    assert_eq!(files.read("again.png"), files.read("on.png"), "and the PNG");
}

/// The `width` or `height` an SVG declares, as a number and a unit.
fn declared(svg: &[u8], attr: &str) -> (f64, String) {
    let text = std::str::from_utf8(svg).unwrap();
    let tag = &text[text.find("<svg").unwrap()..];
    let value = tag[tag.find(&format!(" {attr}=\"")).unwrap() + attr.len() + 3..].split('"').next().unwrap();
    let digits = value.trim_end_matches(char::is_alphabetic);
    (digits.parse().unwrap(), value[digits.len()..].to_owned())
}

fn view_box(svg: &[u8]) -> String {
    let text = std::str::from_utf8(svg).unwrap();
    text[text.find("viewBox=\"").unwrap()..].split('"').nth(1).unwrap().to_owned()
}

#[test]
fn a_print_preset_gives_an_svg_the_sheets_size_on_paper() {
    let r = registry();
    let (mut s, _) = world_session();
    let files = Arc::new(OneFolder(MemFs::new()));
    for (name, (w, h)) in [("wide", (300.0, 100.0)), ("tall", (64.0, 160.0))] {
        let area = json!({ "x0": 0, "y0": 0, "x1": w, "y1": h });
        let out = format!("{name}.svg");
        let result = export(&r, &mut s, &files, "export.svg", json!({ "out": out, "preset": "print_a4", "area": area })).unwrap();
        export(&r, &mut s, &files, "export.svg", json!({ "out": "plain.svg", "area": area })).unwrap();
        let svg = files.read(&out).unwrap();
        let ((width, wu), (height, hu)) = (declared(&svg, "width"), declared(&svg, "height"));
        assert_eq!((wu.as_str(), hu.as_str(), result["size"]["unit"].as_str()), ("mm", "mm", Some("mm")), "{name}");
        assert!((width / height - w / h).abs() < 1e-3, "{name}: the sheet's aspect is the crop's: {width} by {height}");
        assert_eq!(width.max(height), 297.0, "{name}: the longer side fills A4's long side");
        assert_eq!(view_box(&svg), view_box(&files.read("plain.svg").unwrap()), "{name}: one user unit per map unit still");
    }
    let screen = export(&r, &mut s, &files, "export.svg", json!({ "out": "hd.svg", "preset": "screen_hd" })).unwrap();
    assert_eq!(screen["size"], json!({ "width": 1080.0, "height": 1080.0, "unit": "px" }), "a square map fits the screen's height");
    // A `dpi` sizes only a rolled sheet's picture (D242): on flat paper it is written in vectors and
    // said to be unused; out of range it is refused.
    let flat = export(&r, &mut s, &files, "export.svg", json!({ "out": "x.svg", "preset": "print_a4", "dpi": 300 })).unwrap();
    assert_eq!(flat["rolled"], json!(false));
    assert!(flat["notices"].as_array().unwrap().iter().any(|n| n.as_str().is_some_and(|n| n.contains("`dpi` was not used"))), "{flat}");
    assert!(!String::from_utf8(files.read("x.svg").unwrap()).unwrap().contains("<image"), "in vectors");
    let dpi = export(&r, &mut s, &files, "export.svg", json!({ "out": "y.svg", "dpi": 0 })).unwrap_err();
    assert!(matches!(dpi, ToolError::BadParams { .. }), "{dpi:?}");
    assert!(files.read("y.svg").is_none());
}

/// Our own label/style fixture deliberately names an unavailable face.
#[test]
fn turning_text_off_removes_label_notices() {
    use fantasymapcraft_doc::{Align, Bookkeeping, Label, LabelAnchor, LabelOverrides, ObjectContent, Payload, RefId};
    let theme = format!(
        "id = \"names\"\nname = \"Names\"\nmodes = [\"world\"]\n[texts.\"names.town\"]\nfonts = [{{ family = \"Absent\", version = \"1\", sha256 = [{}] }}]\nsize = 2.0\ncase = \"preserve\"\nspacing = 0.0\nfill = \"ink\"\nhalo_width = 0.0\n",
        ["0"; 32].join(",")
    );
    let pack = fantasymapcraft_pack::Pack::load(
        &[("pack.toml", crate::PACK_MANIFEST.as_bytes()), ("themes/names.toml", theme.as_bytes())],
        &fantasymapcraft_pack::PackLimits::default(),
    )
    .unwrap();
    let mut bk = Bookkeeping::default();
    let map = crate::new_map(MapKind::World, &mut bk);
    let label = Label {
        text: "Ashford".into(),
        style: RefId::new("names.town").unwrap(),
        anchor: LabelAnchor::Point(fantasymapcraft_geom::GridPoint::new(0, 0)),
        align: Align::Centre,
        overrides: LabelOverrides::default(),
        leader: None,
    };
    let (map, _) = crate::add(&map, CoreKind::WorldNames, ObjectContent::new("Name", Payload::Label(label)), &mut bk);
    let mut s = Session::with_map(map, Some(crate::look(crate::WORLD_LOOK))).unwrap().with_fonts(crate::fonts::faces()).with_packs([pack]);
    let r = registry();
    let files = Arc::new(OneFolder(MemFs::new()));
    for tool in ["export.svg", "export.png", "export.pdf"] {
        let params = |text| {
            let mut p = json!({ "out": "map", "text": text });
            if tool == "export.png" {
                p["width"] = json!(64);
            }
            p
        };
        let shown = export(&r, &mut s, &files, tool, params(true)).unwrap();
        // Supplied stand-ins do not replace the unavailable face named by the fixture.
        assert!(shown["notices"].as_array().unwrap().iter().any(|n| n.as_str().unwrap().contains("fonts are not loaded: Absent 1")), "{shown}");
        let hidden = export(&r, &mut s, &files, tool, params(false)).unwrap();
        assert!(hidden["notices"].as_array().unwrap().iter().all(|n| !n.as_str().unwrap().contains("label")), "{hidden}");
    }
}

#[test]
fn a_pdf_honours_crop_toggles_presets_and_export_again() {
    let r = registry();
    let mut s = brushed_session();
    decorate(&r, &mut s);
    let hash = s.map().unwrap().semantic_hash();
    let files = Arc::new(OneFolder(MemFs::new()));
    let params = json!({"out":"map.pdf","preset":"print_a4","area":{"x0":0,"y0":0,"x1":256,"y1":64},"text":false,"decorations":false});
    let out = export(&r, &mut s, &files, "export.pdf", params).unwrap();
    assert_eq!(out["format"], "pdf");
    assert_eq!(out["left_out"], json!(["world.names", "world.finish"]));
    assert_eq!(out["area"]["x1"], 256.0);
    assert!(out["size"]["width"].as_f64().unwrap() > out["size"]["height"].as_f64().unwrap());
    let first = files.read("map.pdf").unwrap();
    assert!(first.starts_with(b"%PDF-"));
    let read = craft_pdf::paths::import(&first, Default::default()).unwrap();
    let page = &read.pages[0];
    assert!((page.crop_box.width() - 297.0 * 72.0 / 25.4).abs() < 0.01, "A4 long side is in the written page");
    assert!((page.crop_box.height() - out["size"]["height"].as_f64().unwrap() * 72.0 / 25.4).abs() < 0.01);

    export(&r, &mut s, &files, "export.again", json!({})).unwrap();
    assert_eq!(files.read("map.pdf").unwrap(), first);
    export(&r, &mut s, &files, "export.pdf", json!({"out":"decorated.pdf","preset":"print_a4","area":{"x0":0,"y0":0,"x1":256,"y1":64},"text":false})).unwrap();
    assert_ne!(files.read("decorated.pdf").unwrap(), first, "the finish changes the PDF drawing");

    export(&r, &mut s, &files, "export.pdf", json!({"out":"whole.pdf","preset":"print_a4","text":false,"decorations":false})).unwrap();
    let whole = craft_pdf::paths::import(&files.read("whole.pdf").unwrap(), Default::default()).unwrap();
    assert_ne!(format!("{:?}", whole.pages[0].paths), format!("{:?}", page.paths), "crop changes the written path geometry, not just the echoed options");
    export(&r, &mut s, &files, "export.pdf", json!({"out":"crop.pdf","area":{"x0":0,"y0":0,"x1":256,"y1":64},"text":false,"decorations":false})).unwrap();
    let crop = craft_pdf::paths::import(&files.read("crop.pdf").unwrap(), Default::default()).unwrap();
    for (got, side) in [(crop.pages[0].crop_box.width(), "x1"), (crop.pages[0].crop_box.height(), "y1")] {
        assert!((got - out["area"][side].as_f64().unwrap() * 0.75).abs() < 0.01, "without a preset the written crop is one CSS pixel per map unit");
    }
    // The document is called what the map is, unless its names are left out of it.
    let title = format!(">{}</", s.map().unwrap().meta().title);
    let titled = |out: &str| String::from_utf8_lossy(&files.read(out).unwrap()).contains(&title);
    assert!(!titled("whole.pdf"));
    export(&r, &mut s, &files, "export.pdf", json!({"out":"named.pdf"})).unwrap();
    assert!(titled("named.pdf"));
    // A `dpi` past the range is refused (one within it sizes only a rolled sheet's picture, D242).
    let dpi = export(&r, &mut s, &files, "export.pdf", json!({"out":"dpi.pdf","dpi":2401})).unwrap_err();
    assert!(matches!(dpi, ToolError::BadParams { .. }));
    assert!(files.read("dpi.pdf").is_none());
    assert_eq!(s.map().unwrap().semantic_hash(), hash);
    let refusal = export(&r, &mut s, &files, "export.pdf", json!({"out":"bad.pdf","area":{"x0":-1e30,"y0":0,"x1":1e30,"y1":1}}));
    assert!(refusal.is_err());
    assert!(files.read("bad.pdf").is_none());
}

#[test]
fn a_pdf_refuses_when_its_expanded_writer_cannot_fit_beside_the_list() {
    let r = registry();
    let (mut s, _) = world_session();
    let files = Arc::new(OneFolder(MemFs::new()));
    let authority = Authority::with_files(Caller::Ui, files.clone());
    let cancel = CancelToken::new();
    let call = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
    let params = json!({"out":"tight.pdf"});
    let job = r.prepare_job(&mut s, "export.pdf", params.clone(), &call).unwrap();
    let list_room = job.memory().admitted;
    drop(job);
    s.measure_memory();
    let budget = s.memory().held() + list_room + (128 << 10);
    let mut s = s.with_memory_limits(fantasymapcraft_engine::MemoryLimits { budget, history_cap: 0, ..Default::default() }).unwrap();
    let e = export(&r, &mut s, &files, "export.pdf", params).unwrap_err();
    assert!(matches!(e, ToolError::OverBudget { needed, budget: room } if needed > room && room < budget), "{e:?}");
    assert!(files.read("tight.pdf").is_none(), "refused before opening a destination");
}

/// A map of many symbols, each of many points: its file and what the session holds are small, its
/// PDF (which writes a symbol's points at every place) is not.
fn many_detailed_symbols() -> Session {
    use fantasymapcraft_doc::{Bookkeeping, ObjectContent, Payload, PlacementOverrides, RefId, SymbolChoice, Xform};
    use fantasymapcraft_geom::GridPoint;
    let teeth: Vec<String> = (1..2000).rev().map(|i| format!("[{}, {}]", 2 * i, if i % 2 == 0 { 0 } else { 2048 })).collect();
    let symbol = format!(
        "id = \"comb\"\nmode = \"world\"\nslot = \"terrain.peak\"\nweight = 1\nview = \"oblique\"\nsize = [4096, 4096]\nanchor = [2048, 4096]\ndefault_size = 8192\n\
         footprint = {{ outer = [[0, 0], [0, 4096], [4096, 4096], [4096, 0]] }}\n[[parts]]\nrole = \"ground\"\nkind = \"fill\"\n\
         fill = [{{ outer = [[0, 0], [0, 4096], [4096, 4096], {}] }}]\n",
        teeth.join(", ")
    );
    let palette = "id = \"plain\"\nname = \"Plain\"\nmode = \"world\"\n[roles]\nground = \"#dcc8a0\"\n[print]\nground = { grey = 200 }\n";
    let files = [("pack.toml", crate::PACK_MANIFEST.as_bytes()), ("symbols/comb.toml", symbol.as_bytes()), ("palettes/plain.toml", palette.as_bytes())];
    let pack = fantasymapcraft_pack::Pack::load(&files, &fantasymapcraft_pack::PackLimits::default()).unwrap();
    let mut bk = Bookkeeping::default();
    let mut map = crate::new_map(MapKind::World, &mut bk);
    for i in 0..1200i64 {
        let payload = Payload::Instance {
            choice: SymbolChoice::Slot { slot: RefId::new("terrain.peak").unwrap(), variant_seed: fantasymapcraft_base::Seed(1) },
            xform: Xform::at(GridPoint::new(-900_000 + 45_000 * (i % 40), -900_000 + 60_000 * (i / 40))),
            area: None,
            placement: PlacementOverrides::default(),
        };
        map = crate::add(&map, CoreKind::WorldTerrain, ObjectContent::new("Comb", payload), &mut bk).0;
    }
    Session::with_map(map, Some(crate::look(crate::WORLD_LOOK))).unwrap().with_packs([pack])
}

/// #650: the editor's exports run off its thread with a fixed allowance, and every PDF past it
/// was refused, however much of the budget was free. Refused for that, a job gets the room it
/// needs from the budget, runs again over the same map and gives the room back; the budget stays
/// the limit, and what cannot fit it is refused with its reservation gone and history untouched.
#[test]
fn a_job_that_needs_more_than_its_allowance_gets_it_from_the_budget_and_no_more() {
    let r = registry();
    let mut s = many_detailed_symbols();
    let files = Arc::new(OneFolder(MemFs::new()));
    let authority = Authority::with_files(Caller::Ui, files.clone());
    let cancel = CancelToken::new();
    let call = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
    let ring = json!([[[-40.0, -40.0], [40.0, -40.0], [0.0, 40.0]]]);
    r.invoke(&mut s, "land.fill_polygon", json!({ "rings": ring }), &authority, &cancel, &NoProgress).unwrap();
    let held = s.measure_memory().accounts.held();
    let short = |job: &mut fantasymapcraft_engine::PreparedJob| match job.run(&authority, &cancel, &NoProgress).map(|o| o.value) {
        Err(fantasymapcraft_engine::Refusal { error: ToolError::OverBudget { needed, budget }, .. }) => {
            assert_eq!(budget, job.memory().allowance, "it says what it had");
            needed
        }
        other => panic!("the PDF needs more than its allowance: {other:?}"),
    };

    let mut job = r.prepare_job(&mut s, "export.pdf", json!({ "out": "map.pdf" }), &call).unwrap();
    let (admitted, needed) = (job.memory().admitted, short(&mut job));
    assert!(needed > job.memory().allowance);
    assert!(files.read("map.pdf").is_none(), "refused before opening a destination");
    let mut job = s.widen_job(job, needed).unwrap();
    assert_eq!(s.measure_memory().accounts.reserved, admitted + needed, "all it will hold is reserved, and what it held is not counted twice");
    job.run(&authority, &cancel, &NoProgress).unwrap();
    assert!(files.read("map.pdf").unwrap().starts_with(b"%PDF-"));
    drop(job);
    assert_eq!(s.measure_memory().accounts.held(), held, "everything is given back");

    let tight = fantasymapcraft_engine::MemoryLimits { budget: held + admitted + needed / 2, history_cap: 1 << 20, ..Default::default() };
    let mut s = s.with_memory_limits(tight).unwrap();
    let mut job = r.prepare_job(&mut s, "export.pdf", json!({ "out": "tight.pdf" }), &call).unwrap();
    let needed = short(&mut job);
    let refused = s.widen_job(job, needed).map(|_| ()).unwrap_err();
    assert!(matches!(refused, ToolError::OverBudget { needed: all, budget } if all == admitted + needed && budget == tight.budget), "{refused:?}");
    let after = s.measure_memory();
    assert_eq!((after.accounts.reserved, after.accounts.pinned), (0, 0), "a refused job keeps nothing");
    assert!(s.history().undo_steps().next().is_some(), "undo is not traded for an export");
}

/// A travel grid is a line in the map and thousands of points in what an export draws: the job is
/// admitted for them.
#[test]
fn an_export_is_admitted_for_a_travel_grid_the_map_stores_in_a_line() {
    let r = registry();
    let (_, map) = world_session();
    let grid = fantasymapcraft_doc::TravelGrid { shape: fantasymapcraft_doc::GridShape::Square, cell_mu: 8.0, numbers: true, opacity: 40, offset_mu: None };
    let settings = fantasymapcraft_doc::MapSettings { travel_grid: Some(grid), ..map.settings().clone() };
    let with = map.clone().with_settings(settings).unwrap();
    let points = fantasymapcraft_derive::travel_grid_points(&grid, map.meta().extent);
    for (tool, params) in
        [("export.png", json!({ "out": "map", "width": 256 })), ("export.svg", json!({ "out": "map" })), ("export.pdf", json!({ "out": "map" }))]
    {
        let admitted = |map: &fantasymapcraft_doc::Map| {
            let mut s = Session::with_map(map.clone(), Some(crate::look(crate::WORLD_LOOK))).unwrap();
            let authority = Authority::with_files(Caller::Ui, Arc::new(OneFolder(MemFs::new())));
            let call = Call { invocation: None, authority: &authority, cancel: &CancelToken::new(), progress: &NoProgress };
            r.prepare_job(&mut s, tool, params.clone(), &call).unwrap().memory().admitted
        };
        let point = size_of::<fantasymapcraft_geom::GridPoint>() as u64;
        assert!(admitted(&with) >= admitted(&map) + points * point, "{tool}");
    }
}

/// A job that does not fit beside the scheduler's looks takes their room: they are made again.
#[test]
fn a_job_takes_the_room_of_looks_that_can_be_made_again() {
    let r = registry();
    let mut s = brushed_session();
    let land = json!({
        "new": { "kind": "region", "core": "world.land" },
        "brush": { "id": "land-rough", "version": 1 },
        "mode": "add",
        "input": { "device": "mouse", "samples": [{ "t_ms": 0.0, "x": -500.0, "y": -500.0, "scale": 0.5 }, { "t_ms": 16.0, "x": -200.0, "y": -400.0, "scale": 0.5 }] },
    });
    crate::call(&r, &mut s, "brush.stroke", land).unwrap();
    s.request_looks(crate::land_objects(s.map().unwrap()));
    s.work(&fantasymapcraft_derive::InOrder, fantasymapcraft_engine::WorkBudget::default()).unwrap();
    let a = s.measure_memory().accounts;
    assert!(a.derived > 0 && a.history > 0, "{a:?}");

    let authority = Authority::with_files(Caller::Ui, Arc::new(OneFolder(MemFs::new())));
    let cancel = CancelToken::new();
    let call = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
    let job = r.prepare_job(&mut s, "export.pdf", json!({ "out": "map.pdf" }), &call).unwrap();
    let (admitted, needed) = (job.memory().admitted, 64 << 20);
    // One byte too little beside the looks.
    let budget = a.held() + admitted + needed - 1;
    s.set_memory_limits(fantasymapcraft_engine::MemoryLimits { budget, history_cap: 1 << 20, ..Default::default() }).unwrap();
    let _job = s.widen_job(job, needed).unwrap();
    let during = s.measure_memory();
    assert!(during.accounts.derived < a.derived && during.accounts.held() <= budget, "{during:?}");
    assert!(during.dropped.is_empty(), "history stays");
}

/// A job's pinned map is counted by the session that prepared it, so only that one may give it
/// more memory: another's budget would leave the map out.
#[test]
fn a_job_gets_more_memory_only_from_the_session_that_prepared_it() {
    let r = registry();
    let authority = Authority::with_files(Caller::Ui, Arc::new(OneFolder(MemFs::new())));
    let cancel = CancelToken::new();
    let call = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
    let (mut other, _) = world_session();
    let ring = json!([[[-40.0, -40.0], [40.0, -40.0], [0.0, 40.0]]]);
    r.invoke(&mut other, "land.fill_polygon", json!({ "rings": ring }), &authority, &cancel, &NoProgress).unwrap();
    // The other session has a job of its own, which it may widen.
    let own = r.prepare_job(&mut other, "export.pdf", json!({ "out": "own.pdf" }), &call).unwrap();
    let before = other.measure_memory().accounts;
    for gone in [false, true] {
        let (mut first, _) = world_session();
        let job = r.prepare_job(&mut first, "export.pdf", json!({ "out": "map.pdf" }), &call).unwrap();
        let first = (!gone).then_some(first);
        let refused = other.widen_job(job, 1 << 20).map(|_| ()).unwrap_err();
        assert!(matches!(refused, ToolError::Failed(_)), "{refused:?}");
        assert_eq!(other.measure_memory().accounts, before, "nothing of it is counted here");
        if let Some(mut first) = first {
            let left = first.measure_memory().accounts;
            assert_eq!((left.reserved, left.pinned), (0, 0), "the refused job is dropped");
        }
    }
    assert!(other.widen_job(own, 1 << 20).is_ok());
}

/// R7 B7 (review of #884): at pixels a cell the files themselves are whole cells: a PNG's pixels, an SVG's declared
/// CSS pixels (its viewBox the widened area), a PDF's page in points (3/4 of a CSS pixel); a request past the
/// pixel ceiling is refused, saying the size, and writes nothing; a City or World map has no grid and is refused.
#[test]
fn an_export_at_pixels_a_cell_writes_whole_cells_in_every_format_and_refuses_what_it_cannot() {
    let r = registry();
    let files = Arc::new(OneFolder(MemFs::new()));
    let looked = |kind| {
        Session::new()
            .with_look(fantasymapcraft_engine::looks::development(kind).unwrap())
            .with_packs([fantasymapcraft_engine::looks::development_pack().unwrap()])
    };
    let mut s = looked(MapKind::Battle);
    // 1000 units each way from the middle: 31.25 cells of 64 units across, widened to 32.
    r.invoke(&mut s, "map.new", json!({"kind":"battle","half_extent_mu":1000}), &Authority::without_files(Caller::Mcp), &CancelToken::new(), &NoProgress)
        .unwrap();
    let area = json!({"x0":-150,"y0":-130,"x1":-10,"y1":-70});
    let png = export(&r, &mut s, &files, "export.png", json!({"out":"map.png","px_per_cell":70,"area":area})).unwrap();
    let (across, down) = (png["cells"]["across"].as_u64().unwrap(), png["cells"]["down"].as_u64().unwrap());
    assert_eq!((across, down), (3, 2), "a crop below the origin widened outward to whole cells: {png}");
    assert_eq!(decode_png(&files.read("map.png").unwrap()), (across as u32 * 70, down as u32 * 70));
    let svg = export(&r, &mut s, &files, "export.svg", json!({"out":"map.svg","px_per_cell":100,"area":area})).unwrap();
    let bytes = files.read("map.svg").unwrap();
    assert_eq!((declared(&bytes, "width"), declared(&bytes, "height")), ((across as f64 * 100.0, "px".into()), (down as f64 * 100.0, "px".into())));
    assert_eq!(view_box(&bytes), "-192 -192 192 128", "the widened area, in map units: {svg}");
    export(&r, &mut s, &files, "export.pdf", json!({"out":"map.pdf","px_per_cell":140,"area":area})).unwrap();
    let pdf = craft_pdf::paths::import(&files.read("map.pdf").unwrap(), Default::default()).unwrap();
    let page = &pdf.pages[0];
    assert!((page.crop_box.width() - across as f64 * 140.0 * 0.75).abs() < 0.01 && (page.crop_box.height() - down as f64 * 140.0 * 0.75).abs() < 0.01);
    // The whole map at 1024 px a cell is 32 768 pixels a side: refused, saying so, and nothing is written.
    let refused = export(&r, &mut s, &files, "export.png", json!({"out":"huge.png","px_per_cell":1024})).unwrap_err();
    assert!(format!("{refused:?}").contains("32768"), "{refused:?}");
    assert!(files.read("huge.png").is_none());
    for (kind, of) in [("city", MapKind::City), ("world", MapKind::World)] {
        let mut other = looked(of);
        r.invoke(&mut other, "map.new", json!({"kind":kind}), &Authority::without_files(Caller::Mcp), &CancelToken::new(), &NoProgress).unwrap();
        let refused = export(&r, &mut other, &files, "export.png", json!({"out":"other.png","px_per_cell":70})).unwrap_err();
        assert!(format!("{refused:?}").contains("Battle maps"), "{kind}: {refused:?}");
        assert!(files.read("other.png").is_none());
    }
}
