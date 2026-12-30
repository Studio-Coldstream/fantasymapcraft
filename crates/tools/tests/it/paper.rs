//! The paper (E1.8; R5 PA1, PA2): changing it changes no other object, stored or drawn, and what it
//! asks for that is not drawn yet is said in the results.

use fantasymapcraft_base::Explain;

use super::*;

/// A world map with land, a river and a placed symbol, on the development pack's `preset` paper.
/// [`papered`] with rolled paper that the map runs into (D330).
fn into_the_rolls() -> Session {
    let mut s = papered("rolled");
    call(&fantasymapcraft_tools::registry().unwrap(), &mut s, "paper.roll", json!({"whole_map":false})).unwrap();
    s
}

fn papered(preset: &str) -> Session {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    fill(&mut s, json!([[[0, 0], [400, 0], [400, 400], [0, 400]]]));
    call(&r, &mut s, "river.draw", json!({"steps":[[50,350],[120,300],[200,320]],"seed":3})).unwrap();
    place(&mut s, json!({"slot":"terrain.mountain","x":300,"y":100}));
    call(&r, &mut s, "paper.set", json!({"pack":"development","preset":preset,"seed":5})).unwrap();
    s
}

fn preview(s: &mut Session, area: [f64; 4]) -> (Vec<u8>, Vec<String>) {
    let r = fantasymapcraft_tools::registry().unwrap();
    let [x0, y0, x1, y1] = area;
    let out = call(&r, s, "render.preview", json!({"area":{"x0":x0,"y0":y0,"x1":x1,"y1":y1},"max_side":128})).unwrap();
    let notices = out.notices.iter().map(|m| m.english()).collect();
    (out.image.unwrap().rgba().to_vec(), notices)
}

#[test]
fn changing_the_paper_changes_no_other_object() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = papered("plain");
    let before = s.map().unwrap().clone();
    let (land_before, _) = preview(&mut s, [100.0, 100.0, 250.0, 250.0]);
    let (edge_before, _) = preview(&mut s, [-1024.0, -1024.0, -900.0, -900.0]);
    call(&r, &mut s, "paper.set", json!({"pack":"development","preset":"aged","seed":9})).unwrap();
    let after = s.map().unwrap().clone();
    // Stored: the paper changed, and no object's bytes did (D17a).
    assert_ne!(before.paper(), after.paper());
    assert_ne!(before.semantic_hash(), after.semantic_hash());
    assert!(before.objects().changed_ids(after.objects()).is_empty(), "no object changed with the paper");
    assert_eq!(before.objects().len(), after.objects().len());
    // Drawn: the land inside the sheet looks the same on either paper; the sheet's ragged edge
    // changed with the paper (the interior sea is unaged under D166, so the edge shows the change).
    let (land_after, _) = preview(&mut s, [100.0, 100.0, 250.0, 250.0]);
    let (edge_after, _) = preview(&mut s, [-1024.0, -1024.0, -900.0, -900.0]);
    assert_eq!(land_before, land_after, "content over the paper is drawn the same");
    assert_ne!(edge_before, edge_after, "the sheet's trimmed edge changed with the paper");
}

#[test]
fn parameters_not_drawn_yet_are_reported() {
    let said = |preset: &str| {
        let mut s = papered(preset);
        let (_, notices) = preview(&mut s, [-1000.0, -1000.0, 1000.0, 1000.0]);
        notices
    };
    let names = |notices: &[String]| -> Vec<&'static str> {
        ["paper.stains", "paper.foxing", "paper.folds", "paper.burn", "paper.grain", "paper.roll"]
            .into_iter()
            .filter(|p| notices.iter().any(|n| n.contains(&format!("{p} is not drawn yet"))))
            .collect()
    };
    // The development presets (`engine::looks`) are on recipe 10, which draws their stains, foxing,
    // folds and grain: only the roll is said, and nothing else is.
    assert_eq!(names(&said("plain")), Vec::<&str>::new());
    assert_eq!(names(&said("aged")), Vec::<&str>::new());
    assert_eq!(names(&said("rolled")), ["paper.roll"]);
    // The sheet itself is drawn, not reported as flat.
    assert!(!said("aged").iter().any(|n| n.contains("plain flat sheet")));
}

#[test]
fn adjusting_the_paper_wears_its_edge_in_one_undo_step_and_changes_no_object() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = papered("plain");
    let before = s.map().unwrap().clone();
    let edge = [-1024.0, -1024.0, -900.0, -900.0];
    let (edge_before, _) = preview(&mut s, edge);
    let out = call(&r, &mut s, "paper.adjust", json!({"age":1.0,"edge_wear":1.0})).unwrap();
    assert_eq!(out.value["changed"], json!(true));
    let after = s.map().unwrap().clone();
    assert_ne!(before.paper(), after.paper());
    assert!(before.objects().changed_ids(after.objects()).is_empty(), "no object changed with the paper's wear");
    // What was left out stayed.
    let (was, now) = (&before.paper().unwrap().params, &after.paper().unwrap().params);
    assert_eq!((was.tint, was.edge_jaggedness, &before.paper().unwrap().seed), (now.tint, now.edge_jaggedness, &after.paper().unwrap().seed));
    let (edge_after, _) = preview(&mut s, edge);
    assert_ne!(edge_before, edge_after, "an older, more worn sheet has another edge");
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(s.map().unwrap().paper(), before.paper(), "one undo step takes it back");
    // The same values again change nothing and make no step.
    let again = call(&r, &mut s, "paper.adjust", json!({"tint": was.tint})).unwrap();
    assert_eq!(again.value["changed"], json!(false));
}

#[test]
fn a_paper_setting_not_drawn_yet_is_named_in_the_result() {
    let r = fantasymapcraft_tools::registry().unwrap();
    // A sheet stored by recipe 1, as sheets set before AP1 were: it draws none of the marks.
    let s = papered("plain");
    let mut sheet = s.map().unwrap().paper().unwrap().clone();
    sheet.recipe_version = 1;
    let map = s.map().unwrap().clone().with_paper(Some(sheet)).unwrap();
    let mut s = Session::with_map(map, None).unwrap();
    let named = |out: &Outcome| -> Vec<String> { out.value["not_drawn"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect() };
    let out = call(&r, &mut s, "paper.adjust", json!({"stains":0.5,"fold_cols":2,"grain":0.0})).unwrap();
    assert!(named(&out).contains(&"paper.stains".to_owned()) && named(&out).contains(&"paper.folds".to_owned()));
    assert!(!named(&out).contains(&"paper.grain".to_owned()), "a setting at 0 is not said");
    let out = call(&r, &mut s, "paper.adjust", json!({"stains":0.0,"fold_cols":0})).unwrap();
    assert!(named(&out).is_empty(), "nothing is set that is not drawn");
}

/// Age alone leaves the page whole on a sheet made now; on one of an older recipe, which it still
/// tears, the result says how to get a straight edge.
#[test]
fn an_old_papers_edge_is_straight_unless_an_older_recipe_made_it_and_that_is_said() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let old = json!({"age":0.8,"edge_jaggedness":0,"edge_wear":0});
    let clear = |s: &mut Session| preview(s, [-1024.0, -1024.0, 1024.0, 1024.0]).0.as_chunks::<4>().0.iter().filter(|p| p[3] < 255).count();
    let told = |out: &Outcome| out.notices.iter().any(|n| n.english().contains("set the paper again"));
    let mut s = papered("aged");
    assert!(clear(&mut s) > 0, "the aged sheet's own edge is torn");
    let out = call(&r, &mut s, "paper.adjust", old.clone()).unwrap();
    assert!(clear(&mut s) == 0 && !told(&out), "{:?}", out.notices);

    let sheet = s.map().unwrap().paper().unwrap().clone();
    let map = s.map().unwrap().clone().with_paper(Some(fantasymapcraft_doc::PaperSheet { recipe_version: 9, ..sheet })).unwrap();
    let mut s = Session::with_map(map, None).unwrap();
    let out = call(&r, &mut s, "paper.adjust", json!({"tint":0.9})).unwrap();
    assert!(told(&out), "{:?}", out.notices);
    let out = call(&r, &mut s, "paper.adjust", json!({"edge_wear":0.5})).unwrap();
    assert!(!told(&out), "{:?}", out.notices);
}

#[test]
fn the_paper_is_adjusted_only_within_its_ranges_and_only_when_there_is_one() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut bare = symbol_session();
    assert!(call(&r, &mut bare, "paper.adjust", json!({"age":0.5})).unwrap_err().message().english().contains("no paper"));
    let mut s = papered("plain");
    let before = s.map().unwrap().clone();
    for bad in [json!({"age":1.5}), json!({"tint":-0.1}), json!({"fold_rows":17}), json!({"wear":0.5})] {
        assert!(call(&r, &mut s, "paper.adjust", bad.clone()).is_err(), "{bad} is refused");
    }
    assert_eq!(s.map().unwrap().semantic_hash(), before.semantic_hash(), "a refusal changes nothing");
}

/// D240: `paper.place_marks` hides and shows the paper's marks and puts them over everything or
/// back above the paper, each one undo step; placed back where they start, nothing is stored, so
/// the map is the one that never placed them; the same place again makes no step; without a paper,
/// or with nothing asked, it is refused and nothing changes.
#[test]
fn the_papers_marks_are_hidden_shown_and_placed_by_command() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = papered("aged");
    let start = hash(&s);
    let sheet = [-1000.0, -1000.0, 1000.0, 1000.0];
    let (shown, _) = preview(&mut s, sheet);
    let marks = |s: &Session| s.map().unwrap().settings().paper_marks;

    let out = call(&r, &mut s, "paper.place_marks", json!({"visible": false})).unwrap();
    assert_eq!((out.value["visible"].clone(), out.value["changed"].clone()), (json!(false), json!(true)));
    let (hidden, _) = preview(&mut s, sheet);
    assert_ne!(shown, hidden, "an aged sheet without its marks is drawn otherwise");
    call(&r, &mut s, "paper.place_marks", json!({"over_all": true, "visible": true})).unwrap();
    assert_eq!(marks(&s).map(|m| (m.over_all, m.visible)), Some((true, true)));
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(marks(&s).map(|m| (m.over_all, m.visible)), Some((false, false)), "one undo step takes the place back");

    let out = call(&r, &mut s, "paper.place_marks", json!({"visible": true})).unwrap();
    assert_eq!(out.value["changed"], json!(true));
    assert_eq!(marks(&s), None, "the default place is not stored");
    assert_eq!(hash(&s), start, "the map is the one that never placed its marks");
    assert_eq!(preview(&mut s, sheet).0, shown, "and is drawn as it was");
    let steps = s.history().undo_steps().count();
    let out = call(&r, &mut s, "paper.place_marks", json!({"over_all": false})).unwrap();
    assert_eq!(out.value["changed"], json!(false));
    assert_eq!(s.history().undo_steps().count(), steps, "the same place again makes no step");

    assert!(call(&r, &mut s, "paper.place_marks", json!({})).is_err(), "nothing asked is refused");
    let mut bare = symbol_session();
    let before = hash(&bare);
    assert!(call(&r, &mut bare, "paper.place_marks", json!({"visible": false})).is_err(), "no paper, nothing to place");
    assert_eq!(hash(&bare), before);
}

/// Files an export writes, kept in memory in one folder.
pub(crate) struct Folder(pub(crate) fantasymapcraft_testkit::memfs::MemFs);

impl fantasymapcraft_base::io::Authority for Folder {
    fn describe(&self) -> fantasymapcraft_base::io::AuthorityKind {
        fantasymapcraft_base::io::AuthorityKind::User
    }
    fn open_read(&self, req: &fantasymapcraft_base::io::PathRequest) -> Result<Box<dyn fantasymapcraft_base::io::Source>, fantasymapcraft_base::io::IoRefusal> {
        use fantasymapcraft_base::io::DirCap;
        self.0.dir("out").open_read(&fantasymapcraft_base::io::Name::new(req.as_str())?)
    }
    fn replace_target(
        &self,
        req: &fantasymapcraft_base::io::PathRequest,
    ) -> Result<fantasymapcraft_base::io::ReplaceTarget, fantasymapcraft_base::io::IoRefusal> {
        Ok(fantasymapcraft_base::io::ReplaceTarget { dir: Box::new(self.0.dir("out")), name: fantasymapcraft_base::io::Name::new(req.as_str())? })
    }
}

impl Folder {
    pub(crate) fn read(&self, name: &str) -> Vec<u8> {
        use fantasymapcraft_base::io::DirCap;
        let mut bytes = Vec::new();
        self.0.dir("out").open_read(&fantasymapcraft_base::io::Name::new(name).unwrap()).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    }
}

#[test]
fn a_rolled_sheet_is_exported_rolled_and_a_part_of_the_map_flat() {
    use fantasymapcraft_base::io::{DirCap, Name};
    use fantasymapcraft_engine::{Call, Caller};
    use fantasymapcraft_testkit::memfs::MemFs;
    use std::sync::Arc;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = into_the_rolls();
    let files = Arc::new(Folder(MemFs::new()));
    let authority = Authority::with_files(Caller::Cli, files.clone());
    let cancel = CancelToken::new();
    let request = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
    let extent = s.map().unwrap().meta().extent;
    let (lo, hi) = (extent.min().to_mu(), extent.max().to_mu());
    let whole = json!({"x0":lo.0.0,"y0":lo.1.0,"x1":hi.0.0,"y1":hi.1.0});
    let mut png = |params: Value| {
        let mut job = r.prepare_job(&mut s, "export.png", params, &request).unwrap();
        let out = job.run(&authority, &cancel, &NoProgress).unwrap();
        let mut bytes = Vec::new();
        files.0.dir("out").open_read(&Name::new("map.png").unwrap()).unwrap().read_to_end(&mut bytes).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        pixels.truncate(info.buffer_size());
        let said = out.notices.iter().any(|m| m.english().contains("paper.roll is not drawn yet"));
        (pixels, out.value, said)
    };
    // The whole map: the sheet rolled, and the roll not said to be missing.
    let (rolled, out, said) = png(json!({"out":"map.png","width":256}));
    assert_eq!((out["rolled"].as_bool(), said), (Some(true), false));
    // The same area asked for as a part: drawn flat, which the result says, and it looks different.
    let (flat, out, said) = png(json!({"out":"map.png","width":256,"area":whole}));
    assert_eq!((out["rolled"].as_bool(), said), (Some(false), true));
    assert_eq!(rolled.len(), flat.len());
    assert_ne!(rolled, flat, "the rolled sheet changes the picture");
    // The whole map larger than a rolled view is drawn: written flat, and the roll said to be
    // missing, not refused.
    let (_, out, said) = png(json!({"out":"map.png","width":6000}));
    let pixels = out["width"].as_u64().unwrap() * out["height"].as_u64().unwrap();
    assert!(pixels > fantasymapcraft_render::rolled::MAX_ROLLED_PIXELS, "{pixels} pixels");
    assert_eq!((out["rolled"].as_bool(), said), (Some(false), true));
}

/// D242: an SVG or a PDF of the whole of a rolled map holds the rolled view as one picture, at
/// `dpi` over the size it declares, and says the roll is drawn; a part of the map is drawn flat in
/// vectors, the roll said to be missing and a `dpi` given said to be unused.
#[test]
fn a_rolled_sheet_is_a_picture_in_an_svg_and_a_pdf_and_a_part_of_the_map_vectors() {
    use fantasymapcraft_engine::{Call, Caller};
    use fantasymapcraft_testkit::memfs::MemFs;
    use std::sync::Arc;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = into_the_rolls();
    let files = Arc::new(Folder(MemFs::new()));
    let authority = Authority::with_files(Caller::Cli, files.clone());
    let cancel = CancelToken::new();
    let request = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
    let extent = s.map().unwrap().meta().extent;
    let (lo, hi) = (extent.min().to_mu(), extent.max().to_mu());
    let whole = json!({"x0":lo.0.0,"y0":lo.1.0,"x1":hi.0.0,"y1":hi.1.0});
    let mut export = |tool: &str, params: Value| {
        let mut job = r.prepare_job(&mut s, tool, params.clone(), &request).unwrap();
        let out = job.run(&authority, &cancel, &NoProgress).unwrap();
        let said = |what: &str| out.notices.iter().any(|m| m.english().contains(what));
        let (roll, dpi) = (said("paper.roll is not drawn yet"), said("`dpi` was not used"));
        (files.read(params["out"].as_str().unwrap()), out.value, roll, dpi)
    };
    // The whole map: one picture, the roll drawn and not said to be missing.
    let (svg, out, roll, _) = export("export.svg", json!({"out":"map.svg","dpi":20}));
    let svg = String::from_utf8(svg).unwrap();
    assert_eq!((out["rolled"].as_bool(), roll), (Some(true), false));
    assert_eq!((svg.matches("<image").count(), svg.contains("<path")), (1, false), "the map is a picture");
    let narrow = out["picture"]["width"].as_u64().unwrap();
    // At twice the dpi, a picture twice as wide; the document's declared size is the same.
    let (sharp, out, _, _) = export("export.svg", json!({"out":"map.svg","dpi":40}));
    let wide = out["picture"]["width"].as_u64().unwrap();
    assert!(wide.abs_diff(2 * narrow) <= 1, "{narrow} then {wide} pixels wide");
    let head = |doc: &str| doc[..doc.find('>').unwrap()].to_owned();
    assert_eq!(head(&svg), head(std::str::from_utf8(&sharp).unwrap()));
    // A part of the map, the same area: vectors, the roll said to be missing, `dpi` unused.
    let (flat, out, roll, dpi) = export("export.svg", json!({"out":"map.svg","dpi":20,"area":whole}));
    let flat = String::from_utf8(flat).unwrap();
    assert_eq!((out["rolled"].as_bool(), roll, dpi), (Some(false), true, true));
    assert!(!flat.contains("<image") && flat.contains("<path"), "drawn in vectors");
    // The same for a PDF: rolled, its picture of the size asked for, and flat for a part.
    let (rolled, out, roll, _) = export("export.pdf", json!({"out":"map.pdf","dpi":20}));
    assert_eq!((out["rolled"].as_bool(), roll, out["picture"]["width"].as_u64()), (Some(true), false, Some(narrow)));
    let (flat, out, roll, _) = export("export.pdf", json!({"out":"map.pdf","area":whole}));
    assert_eq!((out["rolled"].as_bool(), roll), (Some(false), true));
    assert_ne!(rolled, flat);
    // With little memory beside the job, the default dpi's picture does not fit: drawn narrower
    // instead of refused, and said.
    let (_, out, _, _) = export("export.svg", json!({"out":"map.svg","dpi":20}));
    let budget = out["memory"]["admitted"].as_u64().unwrap() + (40 << 20);
    let mut s = into_the_rolls().with_memory_limits(fantasymapcraft_engine::MemoryLimits { budget, history_cap: 0, ..Default::default() }).unwrap();
    let mut job = r.prepare_job(&mut s, "export.svg", json!({"out":"small.svg"}), &request).unwrap();
    let out = job.run(&authority, &cancel, &NoProgress).unwrap();
    let said = out.notices.iter().any(|m| m.english().contains("fewer than 300 dpi asks for"));
    assert_eq!((out.value["rolled"].as_bool(), said), (Some(true), true), "{}", out.value);
    assert_eq!(String::from_utf8(files.read("small.svg")).unwrap().matches("<image").count(), 1);
}

/// D99: a 3D model of the whole of a rolled map holds its rolled mesh, at the size the map's SVG
/// declares, its picture 4096 pixels along the longer side when none is asked for; a part of the
/// map is one flat quad, the roll said to be missing, and the cut picture as wide as asked.
#[test]
fn a_rolled_sheet_is_a_3d_model_and_a_part_of_the_map_a_flat_one() {
    use fantasymapcraft_engine::{Call, Caller};
    use fantasymapcraft_testkit::memfs::MemFs;
    use std::sync::Arc;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = into_the_rolls();
    let files = Arc::new(Folder(MemFs::new()));
    let authority = Authority::with_files(Caller::Cli, files.clone());
    let cancel = CancelToken::new();
    let request = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
    let extent = s.map().unwrap().meta().extent;
    let (lo, hi) = (extent.min().to_mu(), extent.max().to_mu());
    let mut export = |params: Value| {
        let mut job = r.prepare_job(&mut s, "export.glb", params, &request).unwrap();
        let out = job.run(&authority, &cancel, &NoProgress).unwrap();
        let file = files.read("map.glb");
        let text = u32::from_le_bytes(file[12..16].try_into().unwrap()) as usize;
        let model: Value = serde_json::from_slice(&file[20..20 + text]).unwrap();
        // The front's faces, and how high over the table the model reaches.
        let faces = model["accessors"][3]["count"].as_u64().unwrap() / 3;
        let high = model["accessors"][0]["max"][1].as_f64().unwrap();
        (faces, high, out.notices.iter().any(|m| m.english().contains("paper.roll is not drawn yet")), out.value)
    };
    let (faces, high, missing, out) = export(json!({"out":"map.glb"}));
    assert_eq!((out["rolled"].as_bool(), missing), (Some(true), false));
    let width = out["size"]["width"].as_f64().unwrap();
    assert!((width - (hi.0.0 - lo.0.0) / 96.0 * 0.0254).abs() < 1e-9, "{width} m");
    assert!(faces > 1000 && high > width / 100.0, "{faces} faces, {high} m high");
    let side = |out: &Value, k: &str| out["picture"][k].as_u64().unwrap();
    assert_eq!(side(&out, "width").max(side(&out, "height")), u64::from(fantasymapcraft_engine::tools::export::MODEL_PICTURE_SIDE));
    let whole = json!({"x0":lo.0.0,"y0":lo.1.0,"x1":hi.0.0,"y1":hi.1.0});
    let (faces, high, missing, out) = export(json!({"out":"map.glb","area":whole,"width":200}));
    assert_eq!((out["rolled"].as_bool(), missing, side(&out, "width"), faces), (Some(false), true, 200, 2));
    assert!(high < width / 1000.0, "flat: {high} m high");
}

/// D330: a new roll leaves the whole map in sight, so an export of the map is larger than its page by the rolls: as wide as asked and
/// higher for them, the document and the model larger; where it is not drawn rolled it is the page. Told to, the map runs into its rolls
/// and is as large as its page again.
#[test]
fn a_whole_map_is_exported_with_the_rolls_beyond_it() {
    use fantasymapcraft_engine::{Call, Caller};
    use fantasymapcraft_testkit::memfs::MemFs;
    use std::sync::Arc;
    let r = fantasymapcraft_tools::registry().unwrap();
    let files = Arc::new(Folder(MemFs::new()));
    let authority = Authority::with_files(Caller::Cli, files.clone());
    let cancel = CancelToken::new();
    let request = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
    let export = |s: &mut Session, tool: &str, params: Value| {
        let mut job = r.prepare_job(s, tool, params, &request).unwrap();
        let out = job.run(&authority, &cancel, &NoProgress).unwrap();
        (out.value.clone(), out.notices.iter().any(|m| m.english().contains("paper.roll is not drawn yet")))
    };
    // How high a picture is for its width, and whether it is drawn rolled.
    let png = |s: &mut Session, width: u32| {
        let (out, missing) = export(s, "export.png", json!({"out":"map.png","width":width}));
        let of = |k: &str| out[k].as_f64().unwrap();
        assert!(of("width") <= f64::from(width) && of("width") > f64::from(width) / 2.0, "as wide as asked: {out}");
        assert_ne!(out["rolled"].as_bool().unwrap(), missing);
        (of("height") / of("width"), !missing)
    };
    let model = |s: &mut Session| export(s, "export.glb", json!({"out":"map.glb","width":200})).0["size"]["height"].as_f64().unwrap();
    let (mut whole, mut into) = (papered("rolled"), into_the_rolls());
    let page = whole.map().unwrap().meta().extent;
    let own = (page.max().y - page.min().y) as f64 / (page.max().x - page.min().x) as f64;
    let ((high, rolled), (same, too)) = (png(&mut whole, 256), png(&mut into, 256));
    assert!(rolled && too && high > own + 0.02, "{high} of {own}");
    assert!((same - own).abs() < 0.01, "{same} of {own}");
    // Larger than a rolled view is drawn: the page, flat, and said.
    let (flat, rolled) = png(&mut whole, 6000);
    assert!(!rolled && (flat - own).abs() < 0.01, "{flat} of {own}");
    assert!(model(&mut whole) > 1.05 * model(&mut into), "the model has the paper beyond the map");
    let svg = |s: &mut Session| {
        export(s, "export.svg", json!({"out":"map.svg","dpi":20}));
        String::from_utf8(files.read("map.svg")).unwrap().split('>').find(|t| t.contains("<svg")).unwrap().to_owned()
    };
    assert_ne!(svg(&mut whole), svg(&mut into), "the document is as large as what is seen");
    // It stays as it was told, through another paper and another shape.
    let kept = |s: &mut Session| {
        call(&r, s, "paper.set", json!({"pack":"development","preset":"rolled","seed":9})).unwrap();
        call(&r, s, "paper.roll", json!({"turns":0.8})).unwrap().value["roll"]["whole_map"].clone()
    };
    assert_eq!((kept(&mut whole), kept(&mut into)), (json!(true), json!(false)));
}

/// The rolls beyond a square map make its picture higher than wide, so at the most a picture can be wide they do not fit: it is made of the
/// page alone, and not refused (Codex on D330). Stopped once it is being made, for it is large.
#[test]
fn a_whole_map_as_wide_as_a_picture_can_be_is_exported_without_its_rolls() {
    use fantasymapcraft_engine::{Call, Caller};
    use fantasymapcraft_testkit::memfs::MemFs;
    struct StopAtOnce(CancelToken);
    impl fantasymapcraft_derive::Progress for StopAtOnce {
        fn report(&self, _: u64, _: u64) {
            self.0.cancel();
        }
    }
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = papered("rolled");
    let authority = Authority::with_files(Caller::Cli, std::sync::Arc::new(Folder(MemFs::new())));
    let cancel = CancelToken::new();
    let request = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
    let params = json!({"out":"map.png","width":fantasymapcraft_derive::MAX_RASTER_SIDE});
    let mut job = r.prepare_job(&mut s, "export.png", params, &request).unwrap();
    let stopped = job.run(&authority, &cancel, &StopAtOnce(cancel.clone())).unwrap_err();
    assert!(matches!(stopped.error, fantasymapcraft_engine::ToolError::Cancelled), "{stopped:?}");
}

/// D239 RP3: `paper.roll` rolls a flat sheet, reshapes its roll keeping what it is not given, and
/// lays it flat, each in one undo step; where the roll is not drawn, its result says so.
#[test]
fn the_paper_rolls_reshapes_and_lies_flat_in_one_undo_step_each() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = papered("plain");
    let surface = |s: &Session| s.map().unwrap().paper().unwrap().surface.clone();
    assert!(surface(&s).is_none(), "the plain sheet starts flat");
    let says_flat = |out: &fantasymapcraft_engine::tool::Outcome| out.notices.iter().any(|m| m.english().contains("show the sheet flat"));
    let out = call(&r, &mut s, "paper.roll", json!({"edges":["bottom","top"]})).unwrap();
    assert_eq!(out.value["roll"]["edges"], json!(["top", "bottom"]));
    assert_eq!(out.value["changed"], json!(true));
    assert!(out.value["not_drawn"].as_array().unwrap().contains(&json!("paper.roll")));
    assert!(says_flat(&out), "where the roll is not drawn is said");
    let rolled = surface(&s).unwrap();
    assert!(rolled.whole_map && out.value["roll"]["whole_map"] == json!(true), "a new roll leaves the whole map in sight");
    // Reshaped: what is given changes, the rest stays.
    let out = call(&r, &mut s, "paper.roll", json!({"turns":1.5,"flare":[0.6,0.0]})).unwrap();
    let reshaped = surface(&s).unwrap();
    assert!(reshaped.turns > rolled.turns);
    assert_eq!((reshaped.edges, reshaped.looseness, reshaped.taper, reshaped.seed), (rolled.edges, rolled.looseness, rolled.taper, rolled.seed));
    assert_eq!(out.value["roll"]["flare"], json!([0.6, 0.0]));
    // Each a step of its own.
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(surface(&s), Some(rolled.clone()));
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert!(surface(&s).is_none());
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(surface(&s), Some(reshaped.clone()));
    // Another edge rolls with the same shape.
    call(&r, &mut s, "paper.roll", json!({"edges":["left"]})).unwrap();
    let left = surface(&s).unwrap();
    assert!(left.edges.left && !left.edges.top && !left.edges.bottom);
    assert_eq!((left.turns, left.end_flare), (reshaped.turns, reshaped.end_flare));
    // Laid flat: nothing left to say; again, nothing changes.
    let out = call(&r, &mut s, "paper.roll", json!({"edges":[]})).unwrap();
    assert!(surface(&s).is_none());
    assert!(out.value["roll"].is_null() && !says_flat(&out));
    assert!(!out.value["not_drawn"].as_array().unwrap().contains(&json!("paper.roll")));
    let steps = s.history().undo_steps().count();
    assert_eq!(call(&r, &mut s, "paper.roll", json!({"edges":[]})).unwrap().value["changed"], json!(false));
    assert_eq!(s.history().undo_steps().count(), steps, "no change, no step");
    // Refused: a flat sheet given a shape, nothing to do, out of range, an edge twice or unknown.
    let refused = |s: &mut Session, params: Value| call(&r, s, "paper.roll", params).unwrap_err().message().english();
    assert!(refused(&mut s, json!({"turns":1.0})).contains("not rolled yet"));
    for bad in [
        json!({}),
        json!({"edges":[],"turns":1.0}),
        json!({"edges":["top","top"]}),
        json!({"edges":["middle"]}),
        json!({"edges":["top"],"turns":2.0}),
        json!({"edges":["top"],"taper":-1.5}),
        json!({"edges":["top"],"flare":[0.2,1.2]}),
        json!({"edges":["top"],"waviness":-0.1}),
    ] {
        assert!(call(&r, &mut s, "paper.roll", bad.clone()).is_err(), "{bad} is refused");
    }
    assert!(surface(&s).is_none(), "nothing refused changed the sheet");
    let mut bare = symbol_session();
    assert!(refused(&mut bare, json!({"edges":["top"]})).contains("no paper"));
}
