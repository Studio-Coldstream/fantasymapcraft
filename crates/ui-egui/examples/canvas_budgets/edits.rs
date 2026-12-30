//! The exact R5 speed fixtures, through the editor, including real pointer releases.
use super::*;
use fantasymapcraft_doc::{LoadedMap, Xform};
use fantasymapcraft_engine::Phase;
use fantasymapcraft_platform::authority::UserAuthority;
use fantasymapcraft_ui_egui::FramePart;
use serde_json::{Value, json};

fn open_fixture(a: &Args, bench: &Bench, name: &str) -> Result<(Run, Value), String> {
    let path = format!("{}/{name}.json", a.fixtures.trim_end_matches('/'));
    let request = PathRequest::new(&path).map_err(|e| format!("{e:?}"))?;
    let mut source = UserAuthority.open_read(&request).map_err(|e| format!("{path}: {e:?}; generate with r5_budgets --parts fixtures --out {}", a.fixtures))?;
    let mut bytes = Vec::new();
    source.read_to_end(&mut bytes).map_err(|e| format!("{e:?}"))?;
    let mut fixture: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let loaded: LoadedMap = serde_json::from_value(fixture["map"].take()).map_err(|e| e.to_string())?;
    let map = loaded.into_map(&mut Bookkeeping::default()).map_err(|e| format!("{e:?}"))?;
    let look = fantasymapcraft_tools::packs::host_look(MapKind::World).map_err(|e| format!("{e:?}"))?;
    let packs = fantasymapcraft_tools::packs::host_packs().map_err(|e| format!("{e:?}"))?;
    let mut s = Session::with_map(map, Some(look)).map_err(|e| format!("{e:?}"))?.with_packs(packs).with_fonts(fantasymapcraft_tools::host_fonts());
    let fs = MemFs::new();
    let target = ReplaceTarget { dir: Box::new(fs.dir("user")), name: Name::new("edit.fmap").map_err(|e| format!("{e:?}"))? };
    let stamp = fantasymapcraft_format::Stamp::new("budgets", 0, 0).map_err(|e| format!("{e:?}"))?;
    s.save_to(&target, &stamp).map_err(|e| format!("{e:?}"))?;
    let (mut r, ..) = open_rotating(&fs, bench, MemoryLimits::default(), "edit.fmap", (Zoom::Fit, None), None)?;
    r.h.state_mut().record_frame_parts(true);
    Ok((r, fixture))
}

fn bytes(r: &Run) -> Result<Vec<u8>, String> {
    serde_json::to_vec(r.h.state().session().map().ok_or("no map")?).map_err(|e| e.to_string())
}

fn commit_part(r: &mut Run) -> f64 {
    r.h.state_mut()
        .take_frame_parts()
        .iter()
        .map(|p| [Phase::Commit, Phase::Append, Phase::Rotate, Phase::CommitMemory].iter().map(|phase| ms(p.time(FramePart::Engine(*phase)))).sum::<f64>())
        .fold(0.0, f64::max)
}

fn finish(r: &mut Run, from: f64, mut peak: f64) -> Result<(f64, f64, f64), String> {
    let mut commit = commit_part(r);
    while r.h.state().session().pending().next().is_some() && r.now() - from < WAIT_S * 1000.0 {
        peak = peak.max(r.step());
        commit = commit.max(commit_part(r));
    }
    if r.h.state().session().pending().next().is_some() {
        return Err("edit did not commit within the bounded wait".into());
    }
    let mut frames = Vec::new();
    let drawn = r.until_drawn(from, &mut frames, &mut Vec::new())?;
    peak = frames.into_iter().fold(peak, f64::max);
    commit = commit.max(commit_part(r));
    Ok((peak, commit, drawn))
}

fn command(r: &mut Run, name: &str, params: Value) -> Result<(f64, f64, f64, f64), String> {
    r.h.state_mut().take_frame_parts();
    let before = bytes(r)?;
    let from = r.now();
    r.h.state_mut().run(name, params);
    let admitted = r.now() - from;
    let first = r.step();
    let (peak, commit, drawn) = finish(r, from, first)?;
    if bytes(r)? == before {
        return Err(format!("{name} left the map unchanged: {:?}", r.h.state().said()));
    }
    Ok((admitted + first, peak, commit, drawn))
}

fn report(r: &Run, name: &str, times: (f64, f64, f64, f64)) -> Result<(), String> {
    let hash = r.h.state().session().map().ok_or("no map")?.semantic_hash();
    println!("| {name} | {:.3} | {:.3} | {:.3} | {:.3} | {hash} |", times.0, times.1, times.2, times.3);
    Ok(())
}

pub(super) fn measure(a: &Args, bench: &Bench) -> Result<(), String> {
    println!("# Ordinary World edit frames\n\nExact fixtures exported by r5_budgets; setup excluded, record_frame_parts enabled, waits bounded.\n");
    println!(
        "| Edit | Admission + first/release UI ms | Peak UI frame ms | Peak commit parts ms | Edit/release to drawn ms | Hash |\n|---|---:|---:|---:|---:|---|"
    );
    for n in [1_000, 5_000] {
        let (mut r, f) = open_fixture(a, bench, &format!("wood-{n}"))?;
        if n == 1_000 {
            println!("Renderer: {}", r.h.state().canvas_route().sentence(false));
        }
        let original = bytes(&r)?;
        let times = command(&mut r, "object.delete", json!({"ids":[f["id"]]}))?;
        report(&r, &format!("delete wood {n}"), times)?;
        let deleted = bytes(&r)?;
        let times = command(&mut r, "history.undo", json!({}))?;
        report(&r, &format!("undo wood {n}"), times)?;
        if bytes(&r)? != original {
            return Err("wood undo changed original bytes".into());
        }
        let times = command(&mut r, "history.redo", json!({}))?;
        report(&r, &format!("redo wood {n}"), times)?;
        if bytes(&r)? != deleted {
            return Err("wood redo changed deleted bytes".into());
        }
    }
    for n in [1, 60] {
        let (mut r, f) = open_fixture(a, bench, &format!("road-{n}"))?;
        let original = bytes(&r)?;
        let times = command(&mut r, "object.move", json!({"ids":[f["id"]], "offset":[0,8]}))?;
        report(&r, &format!("road beside {n} woods"), times)?;
        command(&mut r, "history.undo", json!({}))?;
        if bytes(&r)? != original {
            return Err("road undo changed original bytes".into());
        }
    }
    for n in [1, 100] {
        drag(a, bench, n)?;
    }
    Ok(())
}

fn xform(r: &Run, id: u64) -> Result<Xform, String> {
    let id = fantasymapcraft_base::ObjectId::from_raw(id).ok_or("invalid id")?;
    match r.h.state().session().map().and_then(|m| m.object(id)).map(|o| o.payload()) {
        Some(Payload::Instance { xform, .. }) => Ok(*xform),
        _ => Err("not a symbol".into()),
    }
}

fn drag(a: &Args, bench: &Bench, n: usize) -> Result<(), String> {
    let (mut r, f) = open_fixture(a, bench, "symbols")?;
    let ids: Vec<_> = f["ids"].as_array().ok_or("no symbol ids")?.iter().take(n).map(|id| id.as_u64().ok_or("invalid symbol id")).collect::<Result<_, _>>()?;
    if ids.len() != n {
        return Err(format!("fixture has {} symbol ids, expected {n}", ids.len()));
    }
    let original = bytes(&r)?;
    let before: Vec<_> = ids.iter().map(|id| xform(&r, *id)).collect::<Result<_, _>>()?;
    let points: Vec<_> = before
        .iter()
        .map(|x| {
            let (x, y) = x.point().to_mu();
            [x.0, y.0]
        })
        .collect();
    let lo = points.iter().fold([f64::INFINITY; 2], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
    let hi = points.iter().fold([f64::NEG_INFINITY; 2], |a, p| [a[0].max(p[0]), a[1].max(p[1])]);
    let centre = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];

    r.h.state_mut().canvas_look_at(Some((centre, if n == 1 { 64.0 } else { 2.0 })));
    let from = r.now();
    r.step();
    r.until_drawn(from, &mut Vec::new(), &mut Vec::new())?;
    for _ in 0..10 {
        r.step();
    }
    if n == 1 {
        for (i, x) in before.iter().enumerate() {
            let (x, y) = x.point().to_mu();
            let pos = r.h.state().screen_of([x.0, y.0]);
            let modifiers = if i == 0 { Modifiers::NONE } else { Modifiers::SHIFT };
            r.pen(Event::ModifiersChanged(modifiers));
            r.pen(Event::PointerMoved(pos));
            r.step();
            r.pen(Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers });
            r.step();
            r.pen(Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers });
            r.step();
            r.pen(Event::ModifiersChanged(Modifiers::NONE));
            r.step();
        }
    } else {
        // A rectangle avoids the selection's handles while selecting a dense set of small symbols.
        let from = r.h.state().screen_of([lo[0] - 4.0, lo[1] - 4.0]);
        let to = r.h.state().screen_of([hi[0] + 4.0, hi[1] + 4.0]);
        r.pen(Event::PointerMoved(from));
        r.step();
        r.pen(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
        r.step();
        for i in 1..=4 {
            r.pen(Event::PointerMoved(from + (to - from) * (i as f32 / 4.0)));
            r.step();
        }
        r.pen(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
        r.step();
        r.step();
    }
    let selected: std::collections::BTreeSet<_> = r.h.state().selection().iter().map(|id| id.raw()).collect();
    if selected != ids.iter().copied().collect() {
        return Err(format!("wanted {n} selected symbols, got {}", selected.len()));
    }
    let at = points.get(if n == 1 { 0 } else { 55 }).copied().ok_or("missing drag anchor")?;
    let from = r.h.state().screen_of(at);
    r.pen(Event::PointerMoved(from));
    r.step();
    r.pen(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    r.step();
    let mut preview = Vec::new();
    for i in 1..=4 {
        r.pen(Event::PointerMoved(from + Vec2::new(12.0, 8.0) * i as f32));
        preview.push(r.step());
    }
    if bytes(&r)? != original {
        return Err("drag changed the document before release".into());
    }
    r.h.state_mut().take_frame_parts();
    let released = r.now();
    r.pen(Event::PointerButton { pos: from + Vec2::new(48.0, 32.0), button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    let first = r.step();
    let (peak, commit, drawn) = finish(&mut r, released, first)?;
    if bytes(&r)? == original {
        return Err("drag release left the map unchanged".into());
    }
    for (id, old) in ids.iter().zip(before) {
        let new = xform(&r, *id)?;
        if (new.x, new.y) == (old.x, old.y) || (new.scale, new.rotation, new.flip) != (old.scale, old.rotation, old.flip) {
            return Err("pointer drag did not move the selection unchanged".into());
        }
    }
    report(&r, &format!("drag {n} symbols"), (first, peak, commit, drawn))?;
    println!("Preview {n}: {}", spread(&preview));
    command(&mut r, "history.undo", json!({}))?;
    if bytes(&r)? != original {
        return Err("drag undo changed original bytes".into());
    }
    Ok(())
}
