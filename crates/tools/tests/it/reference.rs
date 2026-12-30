//! The reference picture (R5 RI): laid, adjusted and removed through the registry, kept in the
//! map's file, and never in what the map is drawn as.
use std::sync::Arc;

use fantasymapcraft_base::io::{Authority as Files, AuthorityKind, DirCap, IoRefusal, Name, PathRequest, ReplaceTarget, Source, write_durable};
use fantasymapcraft_testkit::memfs::{MemDir, MemFs};

use super::*;

/// One folder in memory: a request is `scans/` and a file name in it.
pub(crate) struct Folder(MemFs);

impl Folder {
    fn dir(&self) -> MemDir {
        self.0.dir("scans")
    }
    fn name(req: &PathRequest) -> Result<Name, IoRefusal> {
        Name::new(req.as_str().trim_start_matches("scans/"))
    }
    pub(crate) fn with(files: &[(&str, &[u8])]) -> Arc<Folder> {
        let f = Folder(MemFs::new());
        for (name, bytes) in files {
            write_durable(&f.dir(), &Name::new(name).unwrap(), bytes).unwrap();
        }
        Arc::new(f)
    }
    pub(crate) fn read(&self, name: &str) -> Vec<u8> {
        let mut out = Vec::new();
        self.dir().open_read(&Name::new(name).unwrap()).unwrap().read_to_end(&mut out).unwrap();
        out
    }
}

impl Files for Folder {
    fn describe(&self) -> AuthorityKind {
        AuthorityKind::User
    }
    fn open_read(&self, req: &PathRequest) -> Result<Box<dyn Source>, IoRefusal> {
        self.dir().open_read(&Self::name(req)?)
    }
    fn replace_target(&self, req: &PathRequest) -> Result<ReplaceTarget, IoRefusal> {
        Ok(ReplaceTarget { dir: Box::new(self.dir()), name: Self::name(req)? })
    }
}

fn with_files(s: &mut Session, files: &Arc<Folder>, name: &str, params: Value) -> Result<Value, String> {
    use fantasymapcraft_base::Explain;
    let r = fantasymapcraft_tools::registry().unwrap();
    let authority = Authority::with_files(Caller::Cli, files.clone());
    r.invoke(s, name, params, &authority, &CancelToken::new(), &NoProgress).map(|o| o.value).map_err(|e| e.message().english())
}

/// A plain picture, as a scanner might give it.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, width, height);
    e.set_color(png::ColorType::Rgb);
    e.write_header().unwrap().write_image_data(&[200, 40, 90].repeat((width * height) as usize)).unwrap();
    out
}

/// Lays a small picture in `s`.
pub(crate) fn lay(s: &mut Session) {
    with_files(s, &Folder::with(&[("a.png", &png(4, 4))]), "paper.place_reference", json!({ "path": "a.png" })).unwrap();
}

#[test]
fn a_reference_picture_is_laid_adjusted_and_removed_one_step_each() {
    let files = Folder::with(&[("sketch.png", &png(40, 20)), ("other.png", &png(10, 30)), ("notes.txt", b"not a picture")]);
    let mut s = session();
    let bare = hash(&s);
    let steps = |s: &Session| s.history().undo_steps().count();
    let before = steps(&s);

    // Refused: another kind of file, and nothing to adjust or remove.
    assert!(with_files(&mut s, &files, "paper.place_reference", json!({ "path": "scans/notes.txt" })).unwrap_err().contains("PNG or JPEG"));
    for tool in ["paper.adjust_reference", "paper.remove_reference"] {
        assert!(with_files(&mut s, &files, tool, json!({})).unwrap_err().contains("no reference picture"));
    }
    assert_eq!((hash(&s), steps(&s)), (bare, before));

    // As large as fits the map, keeping its shape, named by its file without the folder.
    let laid = with_files(&mut s, &files, "paper.place_reference", json!({ "path": "scans/sketch.png" })).unwrap();
    let extent = s.map().unwrap().meta().extent;
    let map_width = (extent.max().x - extent.min().x) as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64;
    assert_eq!((&laid["reference"]["name"], &laid["reference"]["width"]), (&json!("sketch.png"), &json!(map_width)));
    assert_eq!(laid["reference"]["height"], json!(map_width / 2.0));
    assert_eq!(with_files(&mut s, &files, "map.describe", json!({})).unwrap()["reference"], laid["reference"]);

    // Locked in place it only fades; unlocking and moving go together.
    with_files(&mut s, &files, "paper.adjust_reference", json!({ "x": 12.5, "y": -3.0, "width": 80.0, "rotation": 90.0, "locked": true })).unwrap();
    let locked = hash(&s);
    for moved in [json!({ "x": 0.0, "y": 0.0 }), json!({ "width": 5.0 }), json!({ "rotation": 0.0 })] {
        assert!(with_files(&mut s, &files, "paper.adjust_reference", moved).unwrap_err().contains("unlock"));
    }
    for tool in ["paper.remove_reference", "paper.place_reference"] {
        let params = if tool.contains("place_") { json!({ "path": "other.png" }) } else { json!({}) };
        assert!(with_files(&mut s, &files, tool, params).unwrap_err().contains("unlock"));
    }
    assert_eq!(hash(&s), locked);
    with_files(&mut s, &files, "paper.adjust_reference", json!({ "opacity": 20, "visible": false })).unwrap();
    with_files(&mut s, &files, "paper.adjust_reference", json!({ "locked": false, "visible": true, "x": 1.0, "y": 2.0 })).unwrap();

    // Another picture lies where this one lay.
    let before_other = s.map().unwrap().reference().unwrap().place;
    with_files(&mut s, &files, "paper.place_reference", json!({ "path": "other.png" })).unwrap();
    let other = s.map().unwrap().reference().unwrap();
    assert_eq!((other.place, other.size_px), (before_other, [10, 30]));
    with_files(&mut s, &files, "paper.remove_reference", json!({})).unwrap();
    assert_eq!(hash(&s), bare);

    // Six steps, each taken back and done again exactly.
    let mut seen = vec![hash(&s)];
    while steps(&s) > before {
        with_files(&mut s, &files, "history.undo", json!({})).unwrap();
        seen.push(hash(&s));
    }
    assert_eq!((seen.len(), *seen.last().unwrap()), (7, bare));
    for want in seen.iter().rev().skip(1) {
        with_files(&mut s, &files, "history.redo", json!({})).unwrap();
        assert_eq!(hash(&s), *want);
    }
}

/// The promise of the panel's "Never exported": every export and preview is the same with the
/// picture as without, and no vector file holds it or names it. The map's own file keeps it.
#[test]
fn a_reference_picture_is_saved_with_the_map_and_never_exported() {
    let sketch = png(64, 64);
    let files = Folder::with(&[("sketch-of-mine.png", &sketch)]);
    let mut s = symbol_session();
    square(&mut s);
    let export = |s: &mut Session| {
        with_files(s, &files, "export.png", json!({ "out": "map.png", "width": 128 })).unwrap();
        with_files(s, &files, "export.svg", json!({ "out": "map.svg" })).unwrap();
        with_files(s, &files, "export.pdf", json!({ "out": "map.pdf" })).unwrap();
        with_files(s, &files, "export.glb", json!({ "out": "map.glb", "width": 128 })).unwrap();
        let preview = with_files(s, &files, "render.preview", json!({ "max_side": 64 })).unwrap();
        (["map.png", "map.svg", "map.pdf", "map.glb"].map(|n| files.read(n)), preview)
    };
    let without = export(&mut s);
    with_files(&mut s, &files, "paper.place_reference", json!({ "path": "sketch-of-mine.png" })).unwrap();
    with_files(&mut s, &files, "paper.adjust_reference", json!({ "opacity": 100 })).unwrap();
    assert_eq!(export(&mut s), without);
    assert!(without.0.iter().all(|f| !f.windows(14).any(|w| w == b"sketch-of-mine")));

    let target = files.replace_target(&PathRequest::new("map.fmap").unwrap()).unwrap();
    s.save_to(&target, &fantasymapcraft_format::Stamp::new("test", 0, 0).unwrap()).unwrap();
    let again = Session::from_bundle(&files.read("map.fmap"), None, &fantasymapcraft_format::BundleLimits::default()).unwrap();
    assert_eq!(hash(&again), hash(&s));
    assert_eq!(again.map().unwrap().reference().unwrap().file.bytes(), sketch);
}

#[test]
fn placed_reference_pictures_leave_private_metadata_out_of_the_map() {
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, 2, 1);
    encoder.add_text_chunk("Comment".into(), "private-location".into()).unwrap();
    encoder.write_header().unwrap().write_image_data(&[0, 0]).unwrap();
    let jpeg = include_bytes!("../../../render/tests/it/data/progressive.jpg");
    let comment = [vec![0xff, 0xfe, 0, 18], b"private-location".to_vec()].concat();
    let jpeg = [&jpeg[..2], &comment, &jpeg[2..]].concat();
    for (name, bytes) in [("private.png", png), ("private.jpg", jpeg)] {
        let files = Folder::with(&[(name, &bytes)]);
        let mut s = session();
        with_files(&mut s, &files, "paper.place_reference", json!({"path":name})).unwrap();
        let kept = s.map().unwrap().reference().unwrap().file.bytes();
        assert!(!kept.windows(b"private-location".len()).any(|w| w == b"private-location"), "{name}");
        assert_eq!(
            fantasymapcraft_render::picture::decode(kept, fantasymapcraft_tools::reference::MOST).unwrap(),
            fantasymapcraft_render::picture::decode(&bytes, fantasymapcraft_tools::reference::MOST).unwrap()
        );
    }
}

#[test]
fn old_reference_metadata_stays_until_asked_and_cleaning_is_one_undo_step() {
    use fantasymapcraft_doc::{Bookkeeping, PictureFile};
    use fantasymapcraft_format::{Build, BundleLimits, Stamp, bundle};
    let jpeg = include_bytes!("../../../render/tests/it/data/progressive.jpg");
    let comment = [vec![0xff, 0xfe, 0, 18], b"private-location".to_vec()].concat();
    let original = [&jpeg[..2], &comment, &jpeg[2..]].concat();
    let files = Folder::with(&[("sketch.jpg", jpeg)]);
    let mut s = session();
    with_files(&mut s, &files, "paper.place_reference", json!({"path":"sketch.jpg"})).unwrap();
    let target = files.replace_target(&PathRequest::new("map.fmap").unwrap()).unwrap();
    let stamp = Stamp::new("test", 0, 0).unwrap();
    s.save_to(&target, &stamp).unwrap();
    let limits = BundleLimits::default();
    let mut bk = Bookkeeping::default();
    let opened = bundle::read(&files.read("map.fmap"), &limits, Build::Development, &mut bk).unwrap();
    let mut picture = opened.map.reference().unwrap().clone();
    picture.file = Arc::new(PictureFile::new(original.clone()).unwrap());
    let map = opened.map.with_reference(Some(picture)).unwrap();
    let legacy = bundle::write(&map, &bk, opened.floors.seq_high_water, &stamp, &limits, Build::Development).unwrap();
    let mut s = Session::from_bundle(&legacy, None, &limits).unwrap();
    assert_eq!(s.map().unwrap().reference().unwrap().file.bytes(), original);
    s.save_to(&target, &stamp).unwrap();
    let saved = Session::from_bundle(&files.read("map.fmap"), None, &limits).unwrap();
    assert_eq!(saved.map().unwrap().reference().unwrap().file.bytes(), original, "saving alone leaves old pictures alone");
    let before = hash(&s);
    let steps = |s: &Session| s.history().undo_steps().count();
    let steps_before = steps(&s);
    with_files(&mut s, &files, "paper.adjust_reference", json!({"remove_private_data":true})).unwrap();
    assert_eq!(s.map().unwrap().reference().unwrap().file.bytes(), jpeg.as_slice());
    assert_ne!(hash(&s), before);
    assert_eq!(steps(&s), steps_before + 1);
    let unchanged = with_files(&mut s, &files, "paper.adjust_reference", json!({"remove_private_data":true})).unwrap();
    assert_eq!(unchanged["changed"], false);
    assert_eq!(steps(&s), steps_before + 1);
    with_files(&mut s, &files, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
}
