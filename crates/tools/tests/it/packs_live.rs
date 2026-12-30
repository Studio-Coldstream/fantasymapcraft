//! Packs that change while a map is open (`Session::set_packs`, D328): what is drawn follows them, and nothing of the map does.
use super::*;
use std::sync::Arc;

use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Mode};
use fantasymapcraft_doc::{CoreKind, PaintedKind};
use fantasymapcraft_engine::{Call, StrokeSession, StrokeStart, StrokeTarget, ToolError};
use fantasymapcraft_pack::Pack;

use crate::adapt::{DESERT, annas, circle, settled, with_annas};
use crate::reference::Folder;
use crate::scatter::{instances, island, rect};

fn r() -> Registry {
    fantasymapcraft_tools::registry().unwrap()
}

/// A session with a map drawn with Anna's pack beside ours, the packs without hers and with it: a fill of her mountains and her town.
fn annas_map() -> (Session, u64, Vec<Arc<Pack>>, Vec<Arc<Pack>>) {
    let mut s = with_annas(island().0, true);
    let mix = json!([{"item":"mountain-a","pack":DESERT}]);
    let params = json!({"polygon":[rect(0.0, 0.0, 200.0, 200.0)],"mix":mix,"spacing":8,"seed":3});
    let fill = call(&r(), &mut s, "scatter.fill", params).unwrap().value["fill"].as_u64().unwrap();
    call(&r(), &mut s, "symbol.place", json!({"item":"town","pack":DESERT,"x":100,"y":150,"core":"world.places"})).unwrap();
    let with = s.packs().to_vec();
    let without = with.iter().filter(|p| p.manifest().id.as_str() != DESERT).cloned().collect();
    (s, fill, without, with)
}

/// The map as an export draws it, and its file as saving writes it.
pub(crate) fn drawn(s: &mut Session) -> Vec<u8> {
    let files = Folder::with(&[]);
    let authority = Authority::with_files(Caller::Cli, files.clone());
    r().invoke(s, "export.png", json!({"out":"map.png","width":400}), &authority, &CancelToken::new(), &NoProgress).unwrap();
    files.read("map.png")
}

pub(crate) fn saved(s: &mut Session) -> Vec<u8> {
    use fantasymapcraft_base::io::Authority as _;
    let files = Folder::with(&[]);
    let target = files.replace_target(&fantasymapcraft_base::io::PathRequest::new("map.fmap").unwrap()).unwrap();
    s.save_to(&target, &fantasymapcraft_format::Stamp::new("test", 0, 0).unwrap()).unwrap();
    files.read("map.fmap")
}

/// Her pack goes: her symbols are boxes, and a list says so; it comes back: they are as they were. The map, its file and its history
/// know nothing of either, and each is a new view of the same revision.
#[test]
fn a_maps_drawings_go_and_come_with_their_pack_and_the_map_stays() {
    let (mut s, _, without, with) = annas_map();
    let whole = drawn(&mut s);
    let steps = |s: &Session| (s.history().undo_steps().count(), s.history().redo_steps().count());
    call(&r(), &mut s, "history.undo", json!({})).unwrap();
    call(&r(), &mut s, "history.redo", json!({})).unwrap();
    let (map, bytes) = (s.map().unwrap().clone(), saved(&mut s));
    let (step, revision, mut views) = (steps(&s), s.committed_revision(), vec![s.committed_view()]);
    let mut boxes = Vec::new();
    for packs in [&without, &with, &without] {
        s.set_packs(packs.iter().cloned()).unwrap();
        assert!(!views.contains(&s.view().1) && s.view().1 == s.committed_view() && s.drawn_view().1 == s.committed_view(), "a view of its own");
        views.push(s.committed_view());
        assert_eq!((steps(&s), s.committed_revision()), (step, revision));
        assert_eq!(s.map().unwrap().semantic_hash(), map.semantic_hash());
        assert!(saved(&mut s) == bytes, "the same file");
        let now = drawn(&mut s);
        if packs.len() == with.len() { assert!(now == whole, "as it was") } else { boxes.push(now) }
    }
    assert!(boxes[0] != whole && boxes[0] == boxes[1], "boxes in their place");
    // The same again is no change; and undo, which goes back over it, takes only the edit back.
    s.set_packs(without.iter().cloned()).unwrap();
    assert_eq!(s.committed_view(), *views.last().unwrap());
    call(&r(), &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(s.packs().len(), without.len());
    call(&r(), &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(s.map().unwrap().semantic_hash(), map.semantic_hash());
}

/// Between pen-down and the commit the packs stay as they are, so a stroke has one set from its first point to its record; once it is
/// committed, or put away, they change.
#[test]
fn packs_do_not_change_from_pen_down_to_the_commit() {
    let (mut s, _, without, with) = annas_map();
    let ui = Authority::without_files(Caller::Ui);
    let start = || StrokeStart {
        target: StrokeTarget::New { kind: PaintedKind::Region, core: CoreKind::WorldWater, layer: None },
        brush: BrushRef { id: BrushId::new("land-rough").unwrap(), version: 1 },
        mode: Mode::Add,
        device: Device::Mouse,
        seed: None,
        roughness: None,
    };
    let refused = |s: &mut Session| {
        let view = s.view().1;
        assert_eq!(s.set_packs(without.iter().cloned()), Err(ToolError::EditsPending));
        assert!(s.packs().len() == with.len() && s.view().1 == view, "nothing changed");
    };
    let mut stroke = StrokeSession::begin(&mut s, start(), &ui).unwrap();
    refused(&mut s);
    for chunk in circle(150.0, 60.0).chunks(9) {
        stroke.push(&mut s, chunk).unwrap();
        refused(&mut s);
    }
    stroke.seal(&mut s).unwrap();
    refused(&mut s);
    assert!(s.settle().iter().all(|x| matches!(x, fantasymapcraft_engine::Settled::Committed(_))));
    s.set_packs(without.iter().cloned()).unwrap();
    // One put away, and an edit that waits.
    s.set_packs(with.iter().cloned()).unwrap();
    let stroke = StrokeSession::begin(&mut s, start(), &ui).unwrap();
    refused(&mut s);
    stroke.cancel(&mut s).unwrap();
    s.set_packs(without.iter().cloned()).unwrap();
    s.set_packs(with.iter().cloned()).unwrap();
    let cancel = CancelToken::new();
    let request = Call { invocation: None, authority: &ui, cancel: &cancel, progress: &NoProgress };
    r().admit(&mut s, "layer.add", json!({"core":"world.terrain","name":"Later"}), &request).unwrap();
    refused(&mut s);
    s.settle();
    s.set_packs(without.iter().cloned()).unwrap();
}

/// An export under way ends with the packs it began with, whose memory is counted until then; one begun after draws boxes.
#[test]
fn an_export_ends_with_the_packs_it_began_with() {
    let (mut s, _, without, with) = annas_map();
    let whole = drawn(&mut s);
    let files = Folder::with(&[]);
    let authority = Authority::with_files(Caller::Cli, files.clone());
    let cancel = CancelToken::new();
    let request = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
    let mut job = r().prepare_job(&mut s, "export.png", json!({"out":"map.png","width":400}), &request).unwrap();
    let packs = |s: &mut Session| s.measure_memory().accounts.packs;
    let all = packs(&mut s);
    // Nobody else holds hers but the session and the job.
    let hers = with.iter().find(|p| p.manifest().id.as_str() == DESERT).unwrap().bytes();
    drop(with);
    s.set_packs(without.iter().cloned()).unwrap();
    assert_eq!(packs(&mut s), all, "counted while the job draws with it");
    job.run(&authority, &cancel, &NoProgress).unwrap();
    assert!(files.read("map.png") == whole, "with her drawings");
    drop(job);
    assert!(hers > 0 && packs(&mut s) == all - hers);
    assert!(drawn(&mut s) != whole);
    s.set_packs(without.iter().cloned().chain([Arc::new(annas())])).unwrap();
    assert_eq!(packs(&mut s), all);
}

/// A fill that waited is arranged again by the first edit near it once its pack is loaded, the map open all the while.
#[test]
fn a_fill_that_waited_is_arranged_again_by_the_next_edit_near_it() {
    let (mut s, fill, without, with) = annas_map();
    s.set_packs(without).unwrap();
    let stood = instances(&s, fill);
    let road = |y: i32| json!({"class":"road","steps":[[10, y],[190, y]]});
    let out = call(&r(), &mut s, "route.draw", road(50)).unwrap().value;
    assert_eq!(out["not_adapted"][0]["reason"], json!("pack"), "{out}");
    s.set_packs(with).unwrap();
    assert_eq!(instances(&s, fill), stood, "the pack alone moves nothing");
    let out = call(&r(), &mut s, "route.draw", road(170)).unwrap().value;
    assert_eq!((&out["adapted"][0]["fill"], &out["adapted"][0]["window"]), (&json!(fill), &json!("whole")), "{out}");
    settled(&s, fill);
}

/// A map made now, with the packs every new map names: a wood by the kind of its trees waits when the pack that draws them is gone, though
/// other packs loaded have such trees, and is arranged again once it is here, all of it in the layer it was made in. Without `basics`, which draws none of it, nothing waits.
#[test]
fn a_new_maps_wood_waits_for_the_pack_that_draws_it() {
    use fantasymapcraft_doc::MapKind;
    let look = fantasymapcraft_tools::packs::host_look(MapKind::World).unwrap();
    let mut s = Session::new().with_look(look).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&r(), &mut s, "map.new", json!({"kind":"world"})).unwrap();
    call(&r(), &mut s, "land.fill_polygon", json!({"rings":[rect(0.0, 0.0, 4000.0, 4000.0)]})).unwrap();
    let own = call(&r(), &mut s, "layer.add", json!({"core":"world.terrain","name":"Old wood"})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let wood = json!({"polygon":[rect(0.0, 0.0, 4000.0, 4000.0)],"mix":[{"slot":"tree.conifer"}],"spacing":4,"seed":3,"layer":own});
    let fill = call(&r(), &mut s, "scatter.fill", wood).unwrap().value["fill"].as_u64().unwrap();
    let named: Vec<String> = s.map().unwrap().packs().iter().map(|p| p.id.as_str().to_owned()).collect();
    assert!(named.contains(&"basics".to_owned()) && named.contains(&"world-parchment".to_owned()), "{named:?}");
    let all = s.packs().to_vec();
    let less = |gone: &str| all.iter().filter(|p| p.manifest().id.as_str() != gone).cloned().collect::<Vec<_>>();
    let road = |s: &mut Session, y: i32| call(&r(), s, "route.draw", json!({"class":"road","steps":[[100, y],[3900, y]]})).unwrap().value;

    s.set_packs(less("basics")).unwrap();
    let out = road(&mut s, 400);
    assert!(out.get("not_adapted").is_none_or(|n| n.as_array().unwrap().is_empty()) && out["adapted"][0]["fill"] == json!(fill), "{out}");

    s.set_packs(less("world-parchment")).unwrap();
    let stood = instances(&s, fill);
    let out = road(&mut s, 1400);
    assert_eq!(out["not_adapted"][0]["reason"], json!("pack"), "{out}");
    assert_eq!(instances(&s, fill), stood, "it stays as it stands");
    s.set_packs(all.iter().cloned()).unwrap();
    let out = road(&mut s, 2800);
    assert_eq!((&out["adapted"][0]["fill"], &out["adapted"][0]["window"]), (&json!(fill), &json!("whole")), "{out}");
    assert_ne!(instances(&s, fill), stood);
    let terrain = s.map().unwrap().layer(fantasymapcraft_doc::CoreKind::WorldTerrain).unwrap();
    assert!(terrain.nodes.iter().all(|n| (n.id.0.raw() == own) != n.objects().is_empty()));
    settled(&s, fill);
}

/// What was shown with other packs is not kept: a generator's preview, whose land would now have the fill beside it arranged otherwise
/// than shown, and a stroke's. Previewed again, both are.
#[test]
fn a_preview_is_not_kept_with_other_packs_than_it_was_shown_with() {
    let (mut s, _, without, with) = annas_map();
    let base_changed = |e: Refusal| assert_eq!(e.error, ToolError::BaseChanged);
    let land = |s: &mut Session| {
        let shown = call(&r(), s, "world.preview", json!({"seed":5,"land_share":0.3})).unwrap().value;
        json!({"seed":5,"land_share":0.3,"stamp":shown["stamp"]})
    };
    let keep = land(&mut s);
    s.set_packs(without.iter().cloned()).unwrap();
    let was = s.map().unwrap().semantic_hash();
    base_changed(call(&r(), &mut s, "world.generate", keep.clone()).unwrap_err());
    assert_eq!(s.map().unwrap().semantic_hash(), was);
    // Shown without hers, and hers come back; then as they were when it was shown.
    let other = land(&mut s);
    s.set_packs(with.iter().cloned()).unwrap();
    base_changed(call(&r(), &mut s, "world.generate", other).unwrap_err());
    let samples: Vec<Value> = (0..12).map(|k| json!({"t_ms":f64::from(k) * 8.0,"x":20.0 + f64::from(k) * 6.0,"y":190.0,"scale":0.5})).collect();
    let land_id = {
        let map = s.map().unwrap();
        map.layer(CoreKind::WorldLand).unwrap().nodes[0].objects()[0].raw()
    };
    let stroke = json!({"target":land_id,"brush":{"id":"land-rough","version":1},"mode":"add","input":{"device":"mouse","samples":samples}});
    let token = |s: &mut Session| {
        let mut p = stroke.clone();
        p["preview_token"] = call(&r(), s, "brush.preview", stroke.clone()).unwrap().value["preview_token"].clone();
        p
    };
    let shown = token(&mut s);
    s.set_packs(without.iter().cloned()).unwrap();
    let refused = call(&r(), &mut s, "brush.stroke", shown).unwrap_err();
    assert!(matches!(refused.error, ToolError::UnknownPreview { .. }) && refused.to_string().contains("Preview the stroke again"), "{refused}");
    let again = token(&mut s);
    call(&r(), &mut s, "brush.stroke", again).unwrap();
    let again = land(&mut s);
    call(&r(), &mut s, "world.generate", again).unwrap();
}

/// Packs that do not fit the session's memory are refused, and nothing changes; taking one away is never refused for memory, nor is
/// taking back one that was held elsewhere all the time, as it is counted already. What cannot be measured is refused as such.
#[test]
fn packs_past_the_sessions_memory_are_refused() {
    use fantasymapcraft_engine::MemoryLimits;
    let (mut s, _, without, with) = annas_map();
    s.set_packs(without.iter().cloned()).unwrap();
    let accounts = s.measure_memory().accounts;
    let limits = s.memory_limits();
    s.set_memory_limits(MemoryLimits { budget: accounts.held() + 16, history_cap: 0, ..limits }).unwrap();
    let view = s.committed_view();
    let read_anew = || without.iter().cloned().chain([Arc::new(annas())]);
    let refused = s.set_packs(read_anew()).unwrap_err();
    assert!(refused.to_string().contains("symbol packages") && s.packs().len() == without.len() && s.committed_view() == view, "{refused}");
    // `with` has held hers since.
    s.set_packs(with.iter().cloned()).unwrap();
    assert_eq!(s.measure_memory().accounts.packs, accounts.packs);
    s.set_packs(without.iter().skip(1).cloned()).unwrap();
    s.set_memory_limits(MemoryLimits { max_visits: 1, ..limits }).unwrap();
    assert_eq!(s.set_packs(read_anew()).unwrap_err(), ToolError::MemoryUnknown);
    assert_eq!(s.packs().len(), without.len() - 1);
}
