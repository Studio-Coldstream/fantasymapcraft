//! `finish.scale_bar` and `finish.frame` (R5 EX3, E6.3) through the production registry.
use super::*;
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_tools::finish::{frame, scale_bar, title};

/// A World 1024 map units wide that measures 512 miles.
fn measured(r: &Registry) -> Session {
    let look = fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap();
    let mut s = Session::new().with_look(look).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(r, &mut s, "map.new", json!({"kind": "world", "half_extent_mu": 512})).unwrap();
    call(r, &mut s, "map.set_distance", json!({"unit": "miles", "across": 512.0})).unwrap();
    s
}

fn steps(s: &Session) -> usize {
    s.history().undo_steps().count()
}

/// E6.3: the length on the map and the distance said agree by what the map measures, and go on
/// agreeing when the map is said to measure something else.
#[test]
fn the_scale_bar_measures_what_it_says() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = measured(&r);
    let depth = steps(&s);
    let out = call(&r, &mut s, "finish.scale_bar", json!({"x": -100.0, "y": 300.0, "distance": 60.0})).unwrap().value;
    let (_, bar) = scale_bar(s.map().unwrap()).unwrap();
    assert_eq!(bar.length_mu * 0.5, 60.0, "half a mile a map unit");
    assert_eq!((&out["distance"], &out["unit"], &out["made"]), (&json!(60.0), &json!("miles"), &json!(true)));
    assert_eq!(60 % u32::from(bar.divisions), 0, "boxes of whole miles");
    assert_eq!(steps(&s), depth + 1);

    call(&r, &mut s, "map.set_distance", json!({"unit": "leagues", "per_mu": 0.25})).unwrap();
    let out = call(&r, &mut s, "finish.scale_bar", json!({})).unwrap().value;
    assert_eq!((&out["distance"], &out["unit"], &out["changed"]), (&json!(30.0), &json!("leagues"), &json!(false)));
}

/// A new bar is chosen whole; a second call changes that one, keeping what it is not told, in one
/// step that undoes, and nothing new adds no step.
#[test]
fn a_map_has_one_bar_that_keeps_what_it_is_not_told() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = measured(&r);
    let first = call(&r, &mut s, "finish.scale_bar", json!({})).unwrap().value;
    let map = s.map().unwrap();
    let (id, made) = scale_bar(map).map(|(id, b)| (id, b.clone())).unwrap();
    let extent = map.meta().extent;
    assert!(extent.contains(made.at) && made.length_mu <= 1024.0 / 4.0, "inside the map, at most a quarter of it");

    let (before, depth, objects) = (hash(&s), steps(&s), map.objects().iter().count());
    let moved = call(&r, &mut s, "finish.scale_bar", json!({"x": 10.0, "y": 20.0, "divisions": 7})).unwrap().value;
    assert_eq!((&moved["made"], &moved["distance"]), (&json!(false), &first["distance"]));
    let (same, bar) = scale_bar(s.map().unwrap()).unwrap();
    assert!(same == id && bar.at != made.at && bar.divisions == 7 && bar.length_mu == made.length_mu);
    assert_eq!((steps(&s), s.map().unwrap().objects().iter().count()), (depth + 1, objects));
    call(&r, &mut s, "finish.scale_bar", json!({"divisions": 7})).unwrap();
    assert_eq!(steps(&s), depth + 1, "nothing new");
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
}

#[test]
fn a_bar_the_map_cannot_have_is_refused_and_changes_nothing() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let without = call(&r, &mut s, "finish.scale_bar", json!({})).map(|_| ()).unwrap_err();
    assert!(format!("{without:?}").contains("map.set_distance"), "it says what to do first: {without:?}");
    let mut s = measured(&r);
    let before = hash(&s);
    // As far right as anything can be: the bar's other end is past it.
    let edge = s.map().unwrap().meta().limits.max_extent_quanta() as f64 / 1024.0;
    for params in [
        json!({"x": 1.0}),
        json!({"distance": 0.0}),
        json!({"distance": 513.0}),
        json!({"distance": 1e-9}),
        json!({"distance": 5.0}),
        json!({"divisions": 0}),
        json!({"divisions": 21}),
        json!({"style": "no.such"}),
        json!({"x": 1e12, "y": 0.0}),
        json!({"x": edge, "y": 0.0}),
    ] {
        assert!(call(&r, &mut s, "finish.scale_bar", params.clone()).is_err(), "{params}");
        assert_eq!(hash(&s), before, "{params}");
    }
    let id = {
        call(&r, &mut s, "finish.scale_bar", json!({})).unwrap();
        scale_bar(s.map().unwrap()).unwrap().0.raw()
    };
    let one = hash(&s);
    let (far, at) = (edge - 1.0, scale_bar(s.map().unwrap()).unwrap().1.at.x as f64 / 1024.0);
    assert!(call(&r, &mut s, "object.move", json!({"ids": [id], "offset": [far - at, 0.0]})).is_err(), "its end would be past the limit");
    assert!(call(&r, &mut s, "object.duplicate", json!({"ids": [id], "offset": [5, 5]})).is_err(), "a map has one bar");
    assert_eq!(hash(&s), one);
    call(&r, &mut s, "object.set_locked", json!({"ids": [id], "locked": true})).unwrap();
    assert!(call(&r, &mut s, "finish.scale_bar", json!({"divisions": 3})).is_err(), "a locked bar stays");
}

/// A map has one frame: made, changed keeping what is not told, one undo step each, none for
/// nothing new; it needs no distance and no look, and is deleted like any object.
#[test]
fn a_map_has_one_frame_that_keeps_what_it_is_not_told() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let (empty, depth) = (hash(&s), steps(&s));
    call(&r, &mut s, "finish.frame", json!({})).unwrap();
    let (id, made) = frame(s.map().unwrap()).map(|(id, f)| (id, f.clone())).unwrap();
    let side = {
        let e = s.map().unwrap().meta().extent;
        (e.max().x - e.min().x) as f64 / 1024.0
    };
    assert!(made.inset_mu > 0.0 && made.inset_mu < side / 10.0, "near the page's edge");

    let one = hash(&s);
    let out = call(&r, &mut s, "finish.frame", json!({"style": "checked"})).unwrap().value;
    let (same, changed) = frame(s.map().unwrap()).map(|(id, f)| (id, f.clone())).unwrap();
    assert!(same == id && changed.frame != made.frame && changed.inset_mu == made.inset_mu);
    assert_eq!((&out["made"], &out["style"]), (&json!(false), &json!("checked")));
    let thicker = call(&r, &mut s, "finish.frame", json!({"thickness": 3})).unwrap().value;
    let now = frame(s.map().unwrap()).unwrap().1;
    assert!(now.thickness() == 3.0 && now.inset_mu == made.inset_mu && thicker["thickness"] == 3.0);
    let as_made = call(&r, &mut s, "finish.frame", json!({"thickness": 1})).unwrap().value;
    assert!(as_made["changed"] == true && frame(s.map().unwrap()).unwrap().1 == &changed, "as it is made, no thickness is stored");
    call(&r, &mut s, "finish.frame", json!({"inset": 0.0})).unwrap();
    assert_eq!(call(&r, &mut s, "finish.frame", json!({})).unwrap().value["style"], "checked", "kept");
    assert_eq!(steps(&s), depth + 5, "the last call changed nothing");

    let now = hash(&s);
    for params in [json!({"inset": -1.0}), json!({"inset": side / 3.0}), json!({"style": "gilded"}), json!({"thickness": 0}), json!({"thickness": 9})] {
        assert!(call(&r, &mut s, "finish.frame", params.clone()).is_err(), "{params}");
        assert_eq!(hash(&s), now);
    }
    for _ in 0..4 {
        call(&r, &mut s, "history.undo", json!({})).unwrap();
    }
    assert_eq!(hash(&s), one);
    call(&r, &mut s, "object.delete", json!({"ids": [id.raw()]})).unwrap();
    assert!(frame(s.map().unwrap()).is_none());
    for _ in 0..2 {
        call(&r, &mut s, "history.undo", json!({})).unwrap();
    }
    assert_eq!(hash(&s), empty);
}

/// On torn paper a new frame, bar and title lie whole on the paper, in whatever order they come; the frame moved farther in takes a bar
/// and a title that stood inside it along, in its one step, but not one put across it by hand, nor a locked one.
#[test]
fn a_frame_and_a_bar_start_on_the_paper_and_the_bar_stays_inside() {
    use fantasymapcraft_doc::MapKind;
    let r = fantasymapcraft_tools::registry().unwrap();
    let bounds = |s: &mut Session, id: u64| -> GridRect {
        let said = call(&r, s, "object.describe", json!({ "id": id })).unwrap().value;
        let at = |side: &str| (said["bounds"][side].as_f64().unwrap() * 1024.0).round() as i64;
        GridRect::new(GridPoint::new(at("x0"), at("y0")), GridPoint::new(at("x1"), at("y1")))
    };
    let within = |inner: GridRect, outer: GridRect| outer.contains(inner.min()) && outer.contains(inner.max());
    for first in ["finish.frame", "finish.scale_bar"] {
        let mut s = measured(&r).with_fonts(fantasymapcraft_tools::host_fonts());
        assert_eq!(s.map().unwrap().kind(), MapKind::World);
        call(&r, &mut s, "paper.set", json!({"pack": "basics", "preset": "aged", "seed": 7})).unwrap();
        call(&r, &mut s, "paper.adjust", json!({"edge_jaggedness": 1.0, "edge_wear": 1.0})).unwrap();
        for tool in [first, "finish.frame", "finish.title", "finish.scale_bar"] {
            call(&r, &mut s, tool, if tool == "finish.title" { json!({"text": "Vale"}) } else { json!({}) }).unwrap();
        }
        let map = s.map().unwrap();
        let sheet = fantasymapcraft_paper::bare_sheet(map.paper().unwrap(), map.meta().extent, &map.meta().limits, &fantasymapcraft_derive::InOrder).unwrap();
        let far = ((512.0 - frame(map).unwrap().1.inset_mu) * 1024.0) as i64;
        let lines = GridRect::new(GridPoint::new(-far, -far), GridPoint::new(far, far));
        assert!(sheet.outline.polygons().iter().flat_map(|p| p.outer().points()).all(|p| !lines.contains(*p)), "the frame runs out over the tear");
        let (bar, name) = (scale_bar(map).unwrap().0.raw(), title(map).unwrap().0.raw());
        let inside = |s: &Session| fantasymapcraft_derive::frame_inside(s.map().unwrap()).unwrap();
        for id in [bar, name] {
            assert!(within(bounds(&mut s, id), inside(&s)), "{first} first");
        }

        let (before, depth) = (hash(&s), steps(&s));
        let out = call(&r, &mut s, "finish.frame", json!({"inset": 160.0})).unwrap().value;
        assert_eq!((out["moved_in"].as_array().unwrap().len(), steps(&s)), (2, depth + 1));
        for id in [bar, name] {
            assert!(within(bounds(&mut s, id), inside(&s)), "moved along");
        }
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(hash(&s), before, "one step");

        // Across the frame by hand, and locked: both stay.
        call(&r, &mut s, "finish.scale_bar", json!({"x": -505.0, "y": 0.0})).unwrap();
        call(&r, &mut s, "object.set_locked", json!({"ids": [name], "locked": true})).unwrap();
        let put = [bounds(&mut s, bar), bounds(&mut s, name)];
        call(&r, &mut s, "finish.frame", json!({"inset": 160.0})).unwrap();
        assert_eq!([bounds(&mut s, bar), bounds(&mut s, name)], put);
    }
}

/// A frame from a later version is not changed and called done, since it would not be drawn; a
/// style replaces it.
#[test]
fn a_frame_this_version_does_not_know_is_only_replaced() {
    use fantasymapcraft_doc::{CoreKind, Decoration, Frame, FrameStyle, ObjectContent, PackItemRef, Payload, RefId};
    let r = fantasymapcraft_tools::registry().unwrap();
    let map = session().map().unwrap().clone();
    let mut bk = fantasymapcraft_doc::Bookkeeping::default();
    bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
    let later = PackItemRef { id: RefId::new("frame.later").unwrap(), ..FrameStyle::Plain.reference().unwrap() };
    let content = ObjectContent::new(
        "Frame",
        Payload::Decoration(Decoration::Frame(Frame { frame: later, inset_mu: 4.0, thickness: None, corners: None, outside: None })),
    );
    let map = map.with_new_object(CoreKind::WorldFinish, None, content, &mut bk).unwrap().0;
    let mut s = Session::with_map(map, None).unwrap();
    let before = hash(&s);
    assert!(call(&r, &mut s, "finish.frame", json!({"inset": 8.0})).is_err());
    assert_eq!(hash(&s), before);
    call(&r, &mut s, "finish.frame", json!({"style": "plain"})).unwrap();
    let now = frame(s.map().unwrap()).unwrap().1;
    assert!(FrameStyle::of(&now.frame) == Some(FrameStyle::Plain) && now.inset_mu == 4.0);
}

/// A list of the session's map as `region` shows it.
fn drawn(s: &Session, region: GridRect) -> fantasymapcraft_derive::Built {
    use fantasymapcraft_derive::{Budget, CancelToken, Fonts, InOrder, Lod, NoProgress, Partition, View, Work, build_display_list};
    let (map, cancel) = (s.map().unwrap(), CancelToken::new());
    let view = View { id: s.view().1, map, packs: s.packs(), fonts: Fonts::none(), workers: &InOrder };
    build_display_list(view, s.look().unwrap(), Lod::FULL, region, &Partition::none(), &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap()
}

/// What a frame draws: the boxes round its lines and round each corner's drawing, in quanta.
fn framed(built: &fantasymapcraft_derive::Built) -> (Vec<[f64; 4]>, Vec<[f64; 4]>) {
    use fantasymapcraft_derive::{Item, SymbolDef};
    let (mut lines, mut corners) = (Vec::new(), Vec::new());
    let mut open: Vec<(&Item, bool)> = built.list.items().iter().map(|i| (i, false)).collect();
    // What the frame's own group holds: the only object on the map.
    while let Some((item, own)) = open.pop() {
        match item {
            Item::Group { items, object, .. } => open.extend(items.iter().map(|i| (i, own || object.is_some()))),
            _ if !own => {}
            Item::Path { geom, .. } => {
                lines.extend(geom.polygons().iter().map(|p| p.outer().bounds()).map(|b| [b.min().x, b.min().y, b.max().x, b.max().y].map(|q| q as f64)))
            }
            Item::Instance { symbol, xform, .. } => {
                let Some(SymbolDef::Art(art)) = built.list.defs().symbol(*symbol) else { panic!("no drawing") };
                let points = art.parts().iter().filter_map(|p| if let fantasymapcraft_pack::Geometry::Fill(r) = &p.geometry { Some(r) } else { None });
                let on = points.flat_map(|r| r.rings()).flat_map(|r| r.points()).map(|q| (q.x as f64, q.y as f64)).map(|(x, y)| xform.apply(x, y));
                corners.push(on.fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |r, [x, y]| [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)]));
            }
            _ => {}
        }
    }
    (lines, corners)
}

/// The ink of a frame of `built` and of its corners' drawings, each shape's rings in quanta: not the light boxes that lie on it.
fn frames_ink(built: &fantasymapcraft_derive::Built) -> Vec<Vec<Vec<[f64; 2]>>> {
    use fantasymapcraft_derive::{Item, SymbolDef};
    let (mut ink, mut lines) = (Vec::new(), 0);
    let mut open: Vec<(&Item, bool)> = built.list.items().iter().map(|i| (i, false)).collect();
    while let Some((item, own)) = open.pop() {
        let mut take = |region: &fantasymapcraft_geom::MultiPolygon, at: &dyn Fn(f64, f64) -> [f64; 2]| {
            let shape = |p: &fantasymapcraft_geom::Polygon| p.rings().map(|r| r.points().iter().map(|q| at(q.x as f64, q.y as f64)).collect()).collect();
            ink.extend(region.polygons().iter().map(shape));
        };
        match item {
            Item::Group { items, object, .. } => open.extend(items.iter().rev().map(|i| (i, own || object.is_some()))),
            _ if !own => {}
            Item::Path { geom, .. } => {
                lines += 1;
                if lines == 1 {
                    take(geom, &|x, y| [x, y]);
                }
            }
            Item::Instance { symbol, xform, .. } => {
                let Some(SymbolDef::Art(art)) = built.list.defs().symbol(*symbol) else { panic!("no drawing") };
                for part in art.parts() {
                    if let fantasymapcraft_pack::Geometry::Fill(region) = &part.geometry {
                        take(region, &|x, y| xform.apply(x, y));
                    }
                }
            }
            _ => {}
        }
    }
    ink
}

/// Whether a pen `wide` across fits in `ink` all the way from `from` to `to`, in steps of an eighth of it.
fn drawn_through(ink: &[Vec<Vec<[f64; 2]>>], wide: f64, from: [f64; 2], to: [f64; 2]) -> bool {
    let inside = |p: [f64; 2]| {
        ink.iter().any(|shape| {
            let mut sides = 0_i32;
            for ring in shape {
                for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                    if (a[1] <= p[1]) != (b[1] <= p[1]) && a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) > p[0] {
                        sides += if a[1] < b[1] { 1 } else { -1 };
                    }
                }
            }
            sides != 0
        })
    };
    let (step, half) = (wide / 8.0, wide / 2.0);
    let at = |c: [i64; 2]| [from[0] + c[0] as f64 * step, from[1] + c[1] as f64 * step];
    let fits = |c: [i64; 2]| [[0.0, 0.0], [half, 0.0], [-half, 0.0], [0.0, half], [0.0, -half]].iter().all(|d| inside([at(c)[0] + d[0], at(c)[1] + d[1]]));
    let mut seen = std::collections::BTreeSet::from([[0_i64, 0]]);
    let mut open = if fits([0, 0]) { vec![[0_i64, 0]] } else { Vec::new() };
    while let Some(c) = open.pop() {
        let p = at(c);
        if (p[0] - to[0]).abs() <= step && (p[1] - to[1]).abs() <= step {
            return true;
        }
        // The way there last, so that it is tried first.
        for d in [[1, 0], [0, -1], [0, 1], [-1, 0]] {
            let next = [c[0] + d[0], c[1] + d[1]];
            if seen.insert(next) && fits(next) {
                open.push(next);
            }
        }
    }
    false
}

/// A frame's lines and a corner of stepped lines are one: from the middle of its upper side to the middle of its left one, the
/// broad line and the fine one can each be followed all the way, nowhere much thinner than along the side. So with every style,
/// drawing, thickness and size, and on a frame deep in the page.
#[test]
fn a_frames_lines_go_on_through_stepped_corners() {
    let r = fantasymapcraft_tools::registry().unwrap();
    for (pack, look) in [("world-parchment", "parchment"), ("world-pencil", "graphite")] {
        let mut s = measured(&r);
        call(&r, &mut s, "look.apply", json!({"pack": pack, "look": look})).unwrap();
        for (style, broad, fine) in [("plain", 1.0, None), ("double", 1.0, Some(2.2)), ("checked", 1.0, Some(12.0 / 4.5 - 0.7))] {
            for (seed, thickness, size, inset) in [
                (0, 1.0, 1.0, 0.0),
                (0, 0.5, 2.0, 8.0),
                (0, 1.0, 0.5, 8.0),
                (0, 8.0, 0.5, 0.0),
                (3, 1.0, 0.5, 8.0),
                (3, 0.25, 1.0, 8.0),
                (3, 4.0, 2.0, 8.0),
                (3, 8.0, 1.0, 250.0),
                (3, 2.0, 2.0, 0.0),
            ] {
                let name = format!("{look} {style} {seed} {thickness} {size} {inset}");
                let asked = json!({"style": style, "thickness": thickness, "inset": inset, "corners": "ornament", "corner_kind": "stepped",
                    "corner_seed": seed, "corner_size": size});
                call(&r, &mut s, "finish.frame", asked).unwrap();
                let ink = frames_ink(&drawn(&s, s.map().unwrap().meta().extent));
                // The broad line's thickness, and how far the fine line's middle is from the frame's outer edge in it.
                let edge = (512.0 - inset) * 1024.0;
                let thick = 1024.0 * 1024.0 * 0.0045 * thickness * broad;
                for (off, line) in std::iter::once((thick / 2.0, thick)).chain(fine.map(|f| (thick * f, thick * 0.4))) {
                    let (upper, left) = ([0.0, off - edge], [off - edge, 0.0]);
                    assert!(drawn_through(&ink, line * 0.4, upper, left), "{name}: the line {off} in is broken at the corner");
                }
            }
        }
    }
}

/// Corners are chosen on a new frame or on one there already, in one undo step, kept when something else changes, and taken away
/// again; the map is then exactly what it was.
#[test]
fn a_frame_gets_corners_in_one_step_and_keeps_them() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = measured(&r);
    call(&r, &mut s, "finish.frame", json!({"style": "plain"})).unwrap();
    let (plain, depth) = (hash(&s), steps(&s));
    let out = call(&r, &mut s, "finish.frame", json!({"corners": "ornament"})).unwrap().value;
    assert_eq!((&out["corners"], &out["style"], steps(&s)), (&json!("ornament"), &json!("plain"), depth + 1));
    let kept = |s: &Session| frame(s.map().unwrap()).unwrap().1.corners.clone();
    let first = kept(&s).unwrap();
    call(&r, &mut s, "finish.frame", json!({"thickness": 2})).unwrap();
    assert_eq!(kept(&s).as_ref(), Some(&first), "kept");
    call(&r, &mut s, "finish.frame", json!({"corner_seed": 5})).unwrap();
    let other = kept(&s).unwrap();
    assert!(other.slot == first.slot && other.variant_seed != first.variant_seed);
    call(&r, &mut s, "finish.frame", json!({"corners": "ornament"})).unwrap();
    assert_eq!(kept(&s), Some(other), "asked for again, the drawing chosen stays");
    // A size of its own, kept with the drawing, and as the frame asks again.
    let before = hash(&s);
    let out = call(&r, &mut s, "finish.frame", json!({"corner_size": 0.5})).unwrap().value;
    assert!(out["corner_size"] == 0.5 && kept(&s).unwrap().size == Some(0.5));
    let width = |s: &Session| framed(&drawn(s, s.map().unwrap().meta().extent)).1[0];
    let small = width(&s);
    call(&r, &mut s, "finish.frame", json!({"corner_size": 1})).unwrap();
    let (made, small) = (width(&s), small[2] - small[0]);
    assert!(hash(&s) == before && (small * 2.0 - (made[2] - made[0])).abs() < 4.0, "half as large: {small} {made:?}");
    assert!(call(&r, &mut s, "finish.frame", json!({"corner_size": 3})).is_err());
    call(&r, &mut s, "finish.frame", json!({"corners": "none", "thickness": 1})).unwrap();
    assert_eq!(hash(&s), plain);
    assert!(call(&r, &mut s, "finish.frame", json!({"corner_size": 0.5})).is_err());
    assert!(call(&r, &mut s, "finish.frame", json!({"corner_seed": 5})).is_err() && hash(&s) == plain, "no corners to choose a drawing for");
}

/// On every style, on wide, square and upright pages, thin and thick, near the edge and far in: an ornament at each corner of the
/// frame, each a quarter turn of the next, all inside the frame's outer edge, and the lines stop short of them on all sides. The ornament is
/// as large whatever the map's scale.
#[test]
fn a_frames_lines_stop_short_of_the_ornament_at_each_corner() {
    let r = fantasymapcraft_tools::registry().unwrap();
    for page in
        [json!({"kind":"world","shape":"screen_16_9"}), json!({"kind":"world","shape":"square"}), json!({"kind":"world","shape":"screen_4_3","upright":true})]
    {
        let look = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap();
        let mut s = Session::new().with_look(look).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
        call(&r, &mut s, "map.new", page.clone()).unwrap();
        let extent = s.map().unwrap().meta().extent;
        let side = (extent.max().x - extent.min().x).min(extent.max().y - extent.min().y) as f64 / 1024.0;
        for (style, thickness, inset) in [
            ("plain", 1.0, 0.0),
            ("double", 1.0, side / 50.0),
            ("checked", 1.0, side / 50.0),
            ("plain", 8.0, side / 4.0),
            ("double", 8.0, 0.0),
            ("checked", 0.25, side / 4.0),
        ] {
            let name = format!("{page} {style} {thickness} {inset}");
            call(&r, &mut s, "finish.frame", json!({"style":style,"thickness":thickness,"inset":inset,"corners":"none"})).unwrap();
            let (whole, _) = framed(&drawn(&s, extent));
            let outer = whole.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |r, b| [r[0].min(b[0]), r[1].min(b[1]), r[2].max(b[2]), r[3].max(b[3])]);
            call(&r, &mut s, "finish.frame", json!({"corners":"ornament"})).unwrap();
            let built = drawn(&s, extent);
            let (lines, corners) = framed(&built);
            assert!(corners.len() == 4 && lines.len() >= 4, "{name}: {corners:?}");
            let mid = [(outer[0] + outer[2]) / 2.0, (outer[1] + outer[3]) / 2.0];
            let quarter = |b: &[f64; 4]| ((b[0] + b[2]) / 2.0 > mid[0], (b[1] + b[3]) / 2.0 > mid[1]);
            let places: std::collections::BTreeSet<_> = corners.iter().map(quarter).collect();
            assert_eq!(places.len(), 4, "{name}: one at each corner");
            // The pen may tremble past its line by a little of the ornament's size.
            let slack = (corners[0][2] - corners[0][0]) / 50.0;
            // And it lies on the frame's outer line, however thick.
            let thick = lines.iter().filter(|l| l[1] == outer[1]).map(|l| l[3] - l[1]).fold(f64::MAX, f64::min);
            for c in &corners {
                let (right, low) = quarter(c);
                let (dx, dy) = (if right { outer[2] - c[2] } else { c[0] - outer[0] }, if low { outer[3] - c[3] } else { c[1] - outer[1] });
                assert!([dx, dy].iter().all(|d| *d >= -1.0 && *d < thick + slack), "{name}: {c:?} in {outer:?}");
                assert!(lines.iter().all(|l| l[2] < c[0] || l[0] > c[2] || l[3] < c[1] || l[1] > c[3]), "{name}: a line runs into {c:?}");
            }
            assert!(lines.iter().all(|l| l[0] >= outer[0] && l[1] >= outer[1] && l[2] <= outer[2] && l[3] <= outer[3]), "{name}");
            // Every side still has its line.
            for k in 0..4 {
                assert!(lines.iter().any(|l| l[k] == outer[k]), "{name}: a side has no line");
            }
        }
        let before = framed(&drawn(&s, extent));
        call(&r, &mut s, "map.set_scale", json!({"map_scale": 3.0, "symbol_scale": 2.0})).unwrap();
        assert_eq!(framed(&drawn(&s, extent)), before, "as large as the frame asks, not the map's symbols");
    }
}

/// Tiles that meet in a corner's ornament each draw the whole map's: the same drawing at the same place, and one in the free
/// middle draws nothing of the frame.
#[test]
fn tiles_agree_on_a_frames_corners() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = measured(&r);
    for kind in ["leaves", "stepped"] {
        call(&r, &mut s, "finish.frame", json!({"corners": "ornament", "corner_kind": kind, "corner_size": 0.5})).unwrap();
        let page = s.map().unwrap().meta().extent;
        let (_, whole) = framed(&drawn(&s, page));
        let first = whole.iter().find(|c| c[0] < 0.0 && c[1] < 0.0).unwrap();
        let mid = GridPoint::new(((first[0] + first[2]) / 2.0) as i64, ((first[1] + first[3]) / 2.0) as i64);
        for tile in [
            GridRect::new(page.min(), mid),
            GridRect::new(GridPoint::new(mid.x, page.min().y), GridPoint::new(0, mid.y)),
            GridRect::new(mid, GridPoint::new(0, 0)),
        ] {
            assert_eq!(framed(&drawn(&s, tile)).1, [*first], "{tile:?}");
        }
        let (lines, corners) = framed(&drawn(&s, GridRect::new(GridPoint::new(-1024, -1024), GridPoint::new(1024, 1024))));
        assert!(lines.is_empty() && corners.is_empty());
    }
}

/// A look without a corner drawing borrows one and says whose, when it is asked for and when the look is applied; where no pack has
/// one for the kind of map, it is refused and nothing changes.
#[test]
fn corners_are_borrowed_and_said_or_refused() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = measured(&r);
    let own = |s: &mut Session, look: &str, pack: &str| {
        call(&r, s, "look.apply", json!({"pack": pack, "look": look})).unwrap();
        let notices = call(&r, s, "finish.frame", json!({"corners": "ornament"})).unwrap().notices;
        notices.iter().map(|n| n.english()).filter(|n| n.contains("corner")).collect::<Vec<_>>()
    };
    let said = own(&mut s, "parchment", "world-parchment");
    assert!(said.is_empty(), "{said:?}");
    assert!(own(&mut s, "ink", "world-pencil").is_empty());
    let said = own(&mut s, "black", "world-marker");
    assert!(said.len() == 1 && said[0].contains("Parchment"), "{said:?}");
    assert_eq!(framed(&drawn(&s, s.map().unwrap().meta().extent)).1.len(), 4);
    call(&r, &mut s, "look.apply", json!({"pack": "world-parchment", "look": "parchment"})).unwrap();
    let applied = call(&r, &mut s, "look.apply", json!({"pack": "world-marker", "look": "black"})).unwrap();
    assert!(applied.value["other_slots"].as_array().unwrap().contains(&json!("ornament.corner")), "{}", applied.value);

    let look = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::City).unwrap();
    let mut town = Session::new().with_look(look).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&r, &mut town, "map.new", json!({"kind": "city"})).unwrap();
    call(&r, &mut town, "finish.frame", json!({})).unwrap();
    let before = hash(&town);
    let why = call(&r, &mut town, "finish.frame", json!({"corners": "ornament"})).map(|_| ()).unwrap_err();
    assert!(format!("{why:?}").contains("corner ornament") && hash(&town) == before, "{why:?}");
}

/// A World pack of nothing but corners of a frame: a drawing in each of `slots`.
fn corners_of(slots: &[&str]) -> fantasymapcraft_pack::Pack {
    let manifest = "format = 1\nid = \"test-corners\"\nversion = 1\nname = \"Corners\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\"]\n";
    let symbols: Vec<(String, String)> = slots
        .iter()
        .enumerate()
        .map(|(k, slot)| {
            let text = format!(
                "id = \"angle.{k}\"\nmode = \"world\"\nslot = \"{slot}\"\nweight = 1\nview = \"oblique\"\nsize = [8192, 8192]\nanchor = [1024, 7168]\ndefault_size = 2048\n\n\
                 [footprint]\nouter = [[1024, 6656], [1024, 7680], [7168, 7680], [7168, 6656]]\n\n\
                 [[parts]]\nrole = \"ink\"\nkind = \"ink\"\n\n[[parts.fill]]\nouter = [[1024, 1024], [1024, 7168], [7168, 7168], [7168, 6912], [1280, 6912], [1280, 1024]]\n"
            );
            (format!("symbols/angle.{k}.toml"), text)
        })
        .collect();
    let files: Vec<(&str, &[u8])> =
        std::iter::once(("pack.toml", manifest.as_bytes())).chain(symbols.iter().map(|(path, text)| (path.as_str(), text.as_bytes()))).collect();
    fantasymapcraft_pack::Pack::load(&files, &fantasymapcraft_pack::PackLimits::default()).unwrap()
}

/// Stepped corners are those that go with the frame's lines, and another style of frame is given its own, of the same seed; leaves
/// go with all of them. What is not asked stays: a frame moved or drawn thicker keeps the corners the map names.
#[test]
fn stepped_corners_follow_the_frames_lines_and_leaves_go_with_all() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let with = |slots: &[&str]| {
        let look = fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap();
        let mut s = Session::new().with_look(look).with_packs([corners_of(slots)]);
        call(&r, &mut s, "map.new", json!({"kind": "world", "half_extent_mu": 512})).unwrap();
        s
    };
    let slot = |s: &Session| frame(s.map().unwrap()).unwrap().1.corners.as_ref().map(|c| (c.slot.as_str().to_owned(), c.variant_seed.0));
    let (one, two, leaves) = ("ornament.corner.stepped", "ornament.corner.stepped.double", "ornament.corner");
    let mut s = with(&[leaves, one, two]);
    let said = call(&r, &mut s, "finish.frame", json!({"style": "plain", "corners": "ornament", "corner_kind": "stepped", "corner_seed": 3})).unwrap();
    assert_eq!((slot(&s), &said.value["corner_kind"]), (Some((one.to_owned(), 3)), &json!("stepped")));
    for (style, goes) in [("double", two), ("checked", two), ("plain", one)] {
        let said = call(&r, &mut s, "finish.frame", json!({"style": style})).unwrap();
        assert!(slot(&s) == Some((goes.to_owned(), 3)) && said.notices.iter().all(|n| !n.english().contains("stepped")), "{style}: {:?}", slot(&s));
    }
    call(&r, &mut s, "finish.frame", json!({"corner_kind": "leaves"})).unwrap();
    assert_eq!(slot(&s), Some((leaves.to_owned(), 0)), "another kind begins with its first");
    for style in ["double", "checked", "plain"] {
        call(&r, &mut s, "finish.frame", json!({"style": style})).unwrap();
        assert_eq!(slot(&s), Some((leaves.to_owned(), 0)), "{style}");
    }
    call(&r, &mut s, "finish.frame", json!({"corners": "none"})).unwrap();
    let why = call(&r, &mut s, "finish.frame", json!({"corner_kind": "stepped"})).map(|_| ()).unwrap_err();
    assert!(format!("{why:?}").contains("corner_kind"), "{why:?}");

    // Those for one line alone: they stay with another style, which is said; asked for beside two lines they are refused.
    let mut s = with(&[leaves, one]);
    call(&r, &mut s, "finish.frame", json!({"style": "plain", "corners": "ornament", "corner_kind": "stepped"})).unwrap();
    let said = call(&r, &mut s, "finish.frame", json!({"style": "double"})).unwrap();
    assert!(slot(&s) == Some((one.to_owned(), 0)) && said.notices.iter().any(|n| n.english().contains("stay as they are")), "{:?}", said.notices);
    let said = call(&r, &mut s, "finish.frame", json!({"inset": 40})).unwrap();
    assert!(slot(&s) == Some((one.to_owned(), 0)) && said.notices.iter().all(|n| !n.english().contains("stepped")), "nothing said of what is not asked");
    let before = hash(&s);
    let why = call(&r, &mut s, "finish.frame", json!({"corner_kind": "stepped"})).map(|_| ()).unwrap_err();
    assert!(format!("{why:?}").contains("stepped corners") && hash(&s) == before, "{why:?}");
}

/// What of the page's upper left corner each core layer's group is cut to there: whether a point `mu` in from the corner is inside its clip.
fn shows(built: &fantasymapcraft_derive::Built, at: GridPoint) -> std::collections::BTreeMap<fantasymapcraft_doc::CoreKind, bool> {
    use fantasymapcraft_derive::Item;
    let mut out = std::collections::BTreeMap::new();
    for item in built.list.items() {
        if let Item::Group { layer, object: None, clip, .. } = item {
            let inside = clip.is_none_or(|c| packed(built.list.defs().clip(c).unwrap(), at));
            out.entry(*layer).and_modify(|b| *b &= inside).or_insert(inside);
        }
    }
    out
}

/// Whether `at` is inside `region`, by the sides a line to its right crosses.
fn packed(region: &fantasymapcraft_geom::MultiPolygon, at: GridPoint) -> bool {
    let crossed = region
        .rings()
        .flat_map(|r| r.edges())
        .filter(|(a, b)| (a.y > at.y) != (b.y > at.y) && (at.x as f64) < a.x as f64 + (b.x - a.x) as f64 * (at.y - a.y) as f64 / (b.y - a.y) as f64);
    crossed.count() % 2 == 1
}

/// A frame ends the map, unless told not to: the map's own layers are cut at its outer line, the paper and the Finish layer are not,
/// in every tile alike and with every style; a click outside finds nothing that is cut. A frame stored without it cuts nothing, and
/// one that is hidden neither. The names it cuts are said.
#[test]
fn a_frame_ends_the_map_unless_told_not_to() {
    use fantasymapcraft_doc::CoreKind;
    let r = fantasymapcraft_tools::registry().unwrap();
    let look = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap();
    let mut s = Session::new().with_look(look).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap()).with_fonts(super::label::test_fonts());
    call(&r, &mut s, "map.new", json!({"kind": "world", "half_extent_mu": 512})).unwrap();
    call(&r, &mut s, "land.fill_polygon", json!({"rings": [[[-512, -512], [512, -512], [512, 512], [-512, 512]]]})).unwrap();
    // One mountain and one name past the frame to be, and one of each well inside.
    let mut ids = Vec::new();
    for x in [-480, 0] {
        ids.push(
            call(&r, &mut s, "symbol.place", json!({"slot": "terrain.mountain", "x": x, "y": 0, "seed": 1})).unwrap().value["ids"]["object"].as_u64().unwrap(),
        );
        call(&r, &mut s, "label.add", json!({"text": if x < 0 { "Westmarch" } else { "Ashford" }, "anchor": {"point": [x, 90]}, "size": 20})).unwrap();
    }
    call(&r, &mut s, "symbol.place", json!({"slot": "ornament.compass.plain", "x": 430, "y": 400, "core": "world.finish"})).unwrap();
    let page = s.map().unwrap().meta().extent;
    // Between the page's edge and the frame's, on the paper.
    let (outside, inside) = (GridPoint::new(-460 * 1024, -100 * 1024), GridPoint::new(-100 * 1024, -100 * 1024));
    let hit = |s: &mut Session, x: f64| {
        let found = call(&r, s, "object.at", json!({"x": x, "y": -8.0})).unwrap().value;
        found["objects"].as_array().unwrap().iter().any(|o| ids.contains(&o["id"].as_u64().unwrap()))
    };
    // Every style, thin and thick, with and without corners, on the sheet a map begins with and on a torn one.
    for (style, inset, thickness, corners, aged) in
        [("double", 80, 1.0, "ornament", false), ("plain", 80, 1.0, "none", true), ("double", 100, 6.0, "ornament", true), ("checked", 90, 0.5, "none", true)]
    {
        if aged {
            call(&r, &mut s, "paper.set", json!({"pack": "basics", "preset": "aged", "seed": 3})).unwrap();
        }
        let asked = json!({"style": style, "inset": inset, "thickness": thickness, "corners": corners, "outside": "map"});
        let said = call(&r, &mut s, "finish.frame", asked).unwrap();
        assert!(said.value["outside"] == "map" && said.value["names_cut"].is_null());
        assert!(shows(&drawn(&s, page), outside).values().all(|on| *on) && hit(&mut s, -480.0), "{style}: nothing is cut");
        let whole = hash(&s);
        let said = call(&r, &mut s, "finish.frame", json!({"outside": "paper"})).unwrap();
        assert_eq!((&said.value["outside"], &said.value["names_cut"]), (&json!("paper"), &json!(1)));
        assert!(said.notices.iter().any(|n| n.english().contains("Westmarch") && !n.english().contains("Ashford")), "{:?}", said.notices);
        for tile in [
            page,
            GridRect::new(page.min(), GridPoint::new(0, 0)),
            GridRect::new(GridPoint::new(-470 * 1024, -110 * 1024), GridPoint::new(-90 * 1024, 90 * 1024)),
        ] {
            let built = drawn(&s, tile);
            for (core, on) in shows(&built, outside) {
                assert_eq!(on, matches!(core, CoreKind::WorldPaper | CoreKind::WorldFinish), "{style} {core:?} in {tile:?}");
            }
            assert!(shows(&built, inside).values().all(|on| *on), "{style}: the map is whole inside");
        }
        assert!(!hit(&mut s, -480.0) && hit(&mut s, 0.0), "{style}: what is cut is not found");
        // The Finish layer hidden, nothing ends the map.
        call(&r, &mut s, "layer.set_visible", json!({"core": "world.finish", "on": false})).unwrap();
        assert!(shows(&drawn(&s, page), outside).values().all(|on| *on));
        for _ in 0..2 {
            call(&r, &mut s, "history.undo", json!({})).unwrap();
        }
        assert_eq!(hash(&s), whole, "one step");
    }
    let id = frame(s.map().unwrap()).unwrap().0.raw();
    call(&r, &mut s, "object.delete", json!({"ids": [id]})).unwrap();
    assert_eq!(call(&r, &mut s, "finish.frame", json!({})).unwrap().value["outside"], "paper", "a new frame ends the map");
}

/// What is painted at `at`, from the last opaque colour up: what the eye sees there, but for the Finish layer.
fn painted_at(built: &fantasymapcraft_derive::Built, at: GridPoint) -> Vec<String> {
    use fantasymapcraft_derive::{Item, Paint, PathStyle};
    fn walk(built: &fantasymapcraft_derive::Built, items: &[Item], at: GridPoint, out: &mut Vec<String>) {
        for item in items {
            match item {
                Item::Group { layer: fantasymapcraft_doc::CoreKind::WorldFinish, .. } => {}
                Item::Group { clip, items, .. } => {
                    if clip.is_none_or(|c| packed(built.list.defs().clip(c).unwrap(), at)) {
                        walk(built, items, at, out);
                    }
                }
                Item::Path { geom, style: PathStyle::Fill, paint } if packed(geom, at) => {
                    if matches!(paint, Paint::Solid(c) if c.0[3] == 255) {
                        out.clear();
                    }
                    out.push(format!("{paint:?}"));
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(built, built.list.items(), at, &mut out);
    out
}

/// D309: past a frame that ends the map the sheet is the colour of the bare land inside it, with the same marks over it, so there is no
/// step in tone at the frame: in every look, on an aged sheet with its marks over the map or under it and on no sheet, and where the
/// map has colours of its own for land and paper. Where the map goes on past the frame nothing of this is so.
#[test]
fn the_sheet_past_a_frame_is_the_colour_of_the_land_inside_it() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new()
        .with_look(fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap())
        .with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&r, &mut s, "map.new", json!({"kind": "world", "half_extent_mu": 512})).unwrap();
    call(&r, &mut s, "land.fill_polygon", json!({"rings": [[[-512, -512], [512, -512], [512, 512], [-512, 512]]]})).unwrap();
    call(&r, &mut s, "finish.frame", json!({"inset": 40})).unwrap();
    let alike = |s: &mut Session, what: &str| {
        let map = s.map().unwrap();
        let (page, end) = (map.meta().extent, fantasymapcraft_derive::map_end(map).unwrap());
        let built = drawn(s, page);
        for y in [-300, -40, 170] {
            let [outside, inside] = [-2, 2].map(|by| painted_at(&built, GridPoint::new(end.min().x + by, y * 1024)));
            assert!(!outside.is_empty() && outside == inside, "{what} at {y}: {outside:?} outside, {inside:?} inside");
        }
    };
    for (look, pack) in [("parchment", "world-parchment"), ("graphite", "world-pencil"), ("ink", "world-pencil"), ("black", "world-marker")] {
        call(&r, &mut s, "look.apply", json!({"look": look, "pack": pack})).unwrap();
        alike(&mut s, look);
    }
    call(&r, &mut s, "paper.set", json!({"pack": "basics", "preset": "aged", "seed": 3})).unwrap();
    for over in [false, true] {
        call(&r, &mut s, "paper.place_marks", json!({"over_all": over})).unwrap();
        for (look, pack) in [("parchment", "world-parchment"), ("graphite", "world-pencil"), ("ink", "world-pencil"), ("black", "world-marker")] {
            call(&r, &mut s, "look.apply", json!({"look": look, "pack": pack})).unwrap();
            alike(&mut s, &format!("{look}, aged, marks over all: {over}"));
        }
    }
    for (role, colour) in [("ground", "#f2cfa2"), ("paper", "#cfe0d0")] {
        call(&r, &mut s, "look.recolour", json!({"role": role, "colour": colour})).unwrap();
        alike(&mut s, &format!("its own {role}"));
    }
}

/// The travel grid is cut where a frame ends the map: it is drawn as part of the map, not of what finishes it.
#[test]
fn a_travel_grid_ends_at_the_frame() {
    use fantasymapcraft_derive::Item;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = measured(&r);
    let page = s.map().unwrap().meta().extent;
    let at_the_edge = GridPoint::new(page.min().x + 1024, 0);
    // The groups drawn beneath the Finish layer's own, with the grid and without.
    let cut = |s: &Session| {
        let built = drawn(s, page);
        let groups = built.list.items().iter().filter_map(|i| match i {
            Item::Group { layer: fantasymapcraft_doc::CoreKind::WorldFinish, object: None, clip, .. } => Some(*clip),
            _ => None,
        });
        groups.map(|clip| clip.is_some_and(|c| !packed(built.list.defs().clip(c).unwrap(), at_the_edge))).collect::<Vec<_>>()
    };
    call(&r, &mut s, "finish.frame", json!({"inset": 60, "outside": "map"})).unwrap();
    assert_eq!(cut(&s), [false]);
    call(&r, &mut s, "finish.travel_grid", json!({})).unwrap();
    assert_eq!(cut(&s), [false, false]);
    call(&r, &mut s, "finish.frame", json!({"outside": "paper"})).unwrap();
    assert_eq!(cut(&s), [true, false], "the grid, and not the frame drawn after it");
}

/// A frame ends a town's map too: its ground, streets and houses, not its paper nor its Finish layer.
#[test]
fn a_frame_ends_a_towns_map() {
    use fantasymapcraft_doc::CoreKind;
    let r = fantasymapcraft_tools::registry().unwrap();
    let look = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::City).unwrap();
    let mut s = Session::new().with_look(look).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&r, &mut s, "map.new", json!({"kind": "city"})).unwrap();
    let page = s.map().unwrap().meta().extent;
    let (lo, hi) = (page.min().to_mu().0.0, page.max().to_mu().0.0);
    call(&r, &mut s, "route.draw", json!({"class": "street", "steps": [[lo, 0], [hi, 0]]})).unwrap();
    call(&r, &mut s, "symbol.place", json!({"slot": "town.house.small", "x": lo + 4.0, "y": 60, "seed": 1})).unwrap();
    call(&r, &mut s, "finish.frame", json!({"inset": 40})).unwrap();
    let at = |mu: f64| GridPoint::new(page.min().x + (mu * 1024.0) as i64, 0);
    let built = drawn(&s, page);
    let (outside, inside) = (shows(&built, at(10.0)), shows(&built, at(100.0)));
    assert!(outside.len() >= 4 && inside.values().all(|on| *on), "{inside:?}");
    for (core, on) in outside {
        assert_eq!(on, matches!(core, CoreKind::CityPaper | CoreKind::CityFinish), "{core:?}");
    }
}

/// A shape round what a frame cuts away whole selects nothing there; what it leaves a part of is selected.
#[test]
fn a_box_round_what_the_frame_cuts_away_selects_nothing() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = measured(&r);
    let left = s.map().unwrap().meta().extent.min().to_mu().0.0;
    for x in [left + 60.0, left + 198.0] {
        call(&r, &mut s, "symbol.place", json!({"slot": "terrain.mountain", "x": x, "y": 0, "seed": 1})).unwrap();
    }
    let within = |s: &mut Session| {
        call(&r, s, "object.within", json!({"box": [left - 200.0, -300, left + 600.0, 300]})).unwrap().value["objects"].as_array().unwrap().len()
    };
    call(&r, &mut s, "finish.frame", json!({"inset": 200, "outside": "map"})).unwrap();
    assert_eq!(within(&mut s), 2);
    call(&r, &mut s, "finish.frame", json!({"outside": "paper"})).unwrap();
    assert_eq!(within(&mut s), 1);
}

/// A map has one title box: made with the map's own title, changed keeping what is not told, one
/// undo step each and none for nothing new; it keeps its text when the map is renamed.
#[test]
fn a_map_has_one_title_box_that_keeps_what_it_is_not_told() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = measured(&r);
    let empty = hash(&s);
    assert!(call(&r, &mut s, "finish.title", json!({})).is_err() && hash(&s) == empty, "a map not named yet has no title to put on it");
    call(&r, &mut s, "map.set_title", json!({"title": "Old Marches"})).unwrap();
    let depth = steps(&s);
    let out = call(&r, &mut s, "finish.title", json!({})).unwrap().value;
    let now = |s: &Session| title(s.map().unwrap()).map(|(id, t)| (id, t.clone())).unwrap();
    let (id, made) = now(&s);
    let page = s.map().unwrap().meta().extent;
    assert!(made.text == "Old Marches" && made.subtitle.is_none() && out["made"] == true);
    assert!(page.contains(made.at) && made.at.y < page.min().y / 2, "near the top");

    call(&r, &mut s, "map.set_title", json!({"title": "Draft 2"})).unwrap();
    call(&r, &mut s, "finish.title", json!({"border": "banner", "subtitle": " in the year 400 "})).unwrap();
    let (same, banner) = now(&s);
    assert!(same == id && banner.text == "Old Marches" && banner.subtitle.as_deref() == Some("in the year 400"));
    assert!(banner.border == fantasymapcraft_doc::TitleBorder::Banner && (banner.at, banner.size, &banner.style) == (made.at, made.size, &made.style));
    assert_eq!(steps(&s), depth + 3);
    assert_eq!(call(&r, &mut s, "finish.title", json!({"border": "banner"})).unwrap().value["changed"], false);
    assert_eq!(steps(&s), depth + 3, "nothing new");
    call(&r, &mut s, "finish.title", json!({"subtitle": "", "size": 1})).unwrap();
    assert!(now(&s).1.subtitle.is_none() && now(&s).1.size.is_none(), "taken away, and as its style is made");

    // Dragged like any object; never two, and nothing a box cannot hold.
    call(&r, &mut s, "object.move", json!({"ids": [id.raw()], "offset": [10, 20]})).unwrap();
    assert_eq!((now(&s).1.at.x - made.at.x, now(&s).1.at.y - made.at.y), (10 * 1024, 20 * 1024));
    let before = hash(&s);
    assert!(call(&r, &mut s, "object.duplicate", json!({"ids": [id.raw()], "offset": [5, 5]})).is_err(), "a map has one title box");
    for params in [
        json!({"text": " "}),
        json!({"text": "a\nb"}),
        json!({"text": "a".repeat(257)}),
        json!({"size": 0}),
        json!({"size": 9}),
        json!({"x": 1}),
        json!({"border": "gilded"}),
        json!({"style": "no.such"}),
        json!({"weight": 0.5}),
        json!({"colour": "cream"}),
        json!({"outline": "none", "outline_colour": "#201008"}),
        json!({"outline_colour": "style"}),
        json!({"panel": "#ffffff80"}),
    ] {
        assert!(call(&r, &mut s, "finish.title", params.clone()).is_err(), "{params}");
        assert_eq!(hash(&s), before, "{params}");
    }
    call(&r, &mut s, "object.set_locked", json!({"ids": [id.raw()], "locked": true})).unwrap();
    assert!(call(&r, &mut s, "finish.title", json!({"text": "New"})).is_err(), "a locked box stays");
}

/// A title's letters are given a weight, a colour and an outline, and its panel a colour, each kept when it is not told and taken back
/// by name. A new outline with no colour given stands out against the letters: dark round light ones, light round dark ones.
#[test]
fn a_titles_lettering_is_kept_and_taken_back_piece_by_piece() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = measured(&r);
    call(&r, &mut s, "finish.title", json!({"text": "Hazelmere Vale"})).unwrap();
    let plain = hash(&s);
    let now = |s: &Session| title(s.map().unwrap()).unwrap().1.clone();
    let light = |rgba: [u8; 4]| rgba[..3].iter().map(|c| u32::from(*c)).sum::<u32>();
    call(&r, &mut s, "finish.title", json!({"outline": "thin"})).unwrap();
    let pale = now(&s).outline.unwrap();
    call(&r, &mut s, "finish.title", json!({"outline": "none"})).unwrap();
    call(&r, &mut s, "finish.title", json!({"weight": "bold", "colour": "#fff4d8", "outline": "thin", "panel": "#e0c8a0"})).unwrap();
    let own = now(&s);
    assert!(light(own.outline.unwrap().colour) < light(own.colour.unwrap()) && light(pale.colour) > light(own.outline.unwrap().colour), "{pale:?} {own:?}");
    assert!(own.weight.is_some() && own.panel == Some([0xe0, 0xc8, 0xa0, 255]));
    // Only what is told changes.
    call(&r, &mut s, "finish.title", json!({"outline": "wide"})).unwrap();
    let wider = now(&s);
    assert!(wider.outline.unwrap().width > own.outline.unwrap().width && wider.outline.unwrap().colour == own.outline.unwrap().colour);
    call(&r, &mut s, "finish.title", json!({"outline_colour": "#402010"})).unwrap();
    assert_eq!(now(&s).outline, Some(fantasymapcraft_doc::TitleOutline { colour: [0x40, 0x20, 0x10, 255], ..wider.outline.unwrap() }));
    assert_eq!((now(&s).weight, now(&s).colour, now(&s).panel), (own.weight, own.colour, own.panel));
    call(&r, &mut s, "finish.title", json!({"weight": "style", "colour": "style", "panel": "style", "outline": "none"})).unwrap();
    assert_eq!(hash(&s), plain);
}

/// A new box is drawn within its page, whatever the length of the title and the size of names;
/// one too long for a small page at the smallest a box is made is said.
#[test]
fn a_new_title_box_fits_its_page_or_says_it_may_not() {
    use fantasymapcraft_derive::{Budget, InOrder, Lod, NoProgress, Partition, View, ViewId, Work, build_display_list};
    let r = fantasymapcraft_tools::registry().unwrap();
    // How much wider than the page's middle nine tenths what is drawn is, and what the command said.
    let drawn = |half: i64, scale: f64, name: &str| {
        let look = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap();
        let mut s = Session::new().with_look(look).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap()).with_fonts(super::label::test_fonts());
        call(&r, &mut s, "map.new", json!({"kind": "world", "half_extent_mu": half})).unwrap();
        call(&r, &mut s, "map.set_scale", json!({"map_scale": scale})).unwrap();
        let out = call(&r, &mut s, "finish.title", json!({"text": name, "subtitle": "in the year of the flood"})).unwrap();
        let map = s.map().unwrap();
        let cancel = fantasymapcraft_derive::CancelToken::new();
        let packs: Vec<_> = s.packs().to_vec();
        let view = View { map, id: ViewId(1), packs: &packs, fonts: s.fonts().unwrap(), workers: &InOrder };
        let edges =
            |from: f64, to: f64| fantasymapcraft_geom::GridRect::new(crate::select::grid_point(from, -half as f64), crate::select::grid_point(to, half as f64));
        let any = |region| {
            let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
            let list = build_display_list(view, s.look().unwrap(), Lod::FULL, region, &Partition::none(), &mut work).unwrap().list;
            list.items().iter().any(|i| matches!(i, fantasymapcraft_derive::Item::Group { layer: fantasymapcraft_doc::CoreKind::WorldFinish, .. }))
        };
        let half = half as f64;
        (any(edges(-half * 0.1, half * 0.1)), any(edges(half * 0.95, half)), out.notices.iter().filter(|n| n.english().contains("reach past the page")).count())
    };
    for (scale, name) in [(1.0, "Marches"), (2.0, "The Old Marches of the West"), (0.5, "A True Chart of the Old Marches and the Isles that Lie Beyond Them")] {
        assert_eq!(drawn(1024, scale, name), (true, false, 0), "{name}: in the page's middle, not at its edge");
    }
    let (_, _, said) = drawn(64, 4.0, &"A True Chart of the Old Marches ".repeat(8));
    assert_eq!(said, 1, "one that cannot fit is said");
}

/// The answer gives the box as it is drawn, and what it would be at size 1, so an agent need not try sizes; a style that paints
/// the panel in another colour than paper says so.
#[test]
fn a_title_box_says_how_large_it_is_and_what_its_style_paints() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let look = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap();
    let mut s = Session::new().with_look(look).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap()).with_fonts(super::label::test_fonts());
    call(&r, &mut s, "map.new", json!({"kind": "world", "half_extent_mu": 1024})).unwrap();
    let mut title = |params: Value| call(&r, &mut s, "finish.title", params).unwrap();
    let wide = |out: &fantasymapcraft_engine::Outcome| out.value["width"].as_f64().unwrap();
    let new = title(json!({"text": "Hazelmere Vale"}));
    assert!((0.12..0.3).contains(&(wide(&new) / 2048.0)), "a new one takes about a quarter of the page at most: {}", wide(&new));
    let small = title(json!({"size": 0.5}));
    let whole = title(json!({"size": 1}));
    let says = |out: &fantasymapcraft_engine::Outcome, what: &str| out.notices.iter().any(|n| n.english().contains(what));
    assert!(!says(&small, "page") && !says(&small, "panel") && wide(&whole) > 1.5 * wide(&small));
    let foretold = small.value["at_size_1"]["width"].as_f64().unwrap();
    assert!((foretold - wide(&whole)).abs() < 0.05 * foretold, "{foretold} for {}", wide(&whole));
    let vast = title(json!({"size": 8}));
    assert!(wide(&vast) > 2048.0 && says(&vast, "past the page's edges"));
    let sea = title(json!({"size": 0.5, "style": "names.water"}));
    assert!(says(&sea, "the sea colour"), "{:?}", sea.notices);
}

/// A title box at the page's edge stays on the page as its size or its text changes; told a place it is put there, and a colour
/// moves nothing.
#[test]
fn a_title_box_of_another_size_stays_on_its_page() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let look = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap();
    let mut s = Session::new().with_look(look).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap()).with_fonts(super::label::test_fonts());
    call(&r, &mut s, "map.new", json!({"kind": "world", "half_extent_mu": 1024})).unwrap();
    let mut title = |params: Value| {
        let out = call(&r, &mut s, "finish.title", params).unwrap();
        let of = |k: &str| out.value[k].as_f64().unwrap();
        // Left, right, top and bottom, as it is drawn.
        ([of("x") - of("width") / 2.0, of("x") + of("width") / 2.0, of("y"), of("y") + of("height")], out)
    };
    let within = |[left, right, top, bottom]: [f64; 4]| left >= -1026.0 && right <= 1026.0 && top >= -1026.0 && bottom <= 1026.0;
    let (new, made) = title(json!({"text": "Hazelmere Vale"}));
    let size = made.value["size"].as_f64().unwrap();
    let half = (new[1] - new[0]) / 2.0;
    let past = |out: &fantasymapcraft_engine::Outcome| out.notices.iter().any(|n| n.english().contains("past the page's edges"));
    // Partly past the corner, as it was dragged there; a colour leaves it so.
    let (out, said) = title(json!({"x": 1024.0 - half / 2.0, "y": -1040.0}));
    assert!(!within(out) && past(&said));
    assert!(!within(title(json!({"colour": "#402010"})).0));
    let (small, said) = title(json!({"size": 0.6 * size}));
    assert!(within(small) && !past(&said), "made smaller it comes in: {small:?}");
    assert!((small[1] - 1024.0).abs() < 3.0, "as far as it takes and no farther: {small:?}");
    let (long, _) = title(json!({"text": "The Old Marches of Hazelmere Vale"}));
    assert!(within(long) && long[0] < small[0], "a longer text too: {long:?}");
}

/// Listing follows Show, explicit ids remain usable, and selection, ordinary edits, undo,
/// saving and reopening all keep the border's exact package reference.
#[test]
fn package_title_borders_are_discoverable_kept_and_undone_with_their_pack() {
    use fantasymapcraft_doc::TitleBorder;
    use fantasymapcraft_engine::NotOffered;
    use fantasymapcraft_testkit::test_pack;
    use std::sync::Arc;
    let r = fantasymapcraft_tools::registry().unwrap();
    let package = Arc::new(test_pack::file(2).unwrap().1);
    let look = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap();
    let mut packs = fantasymapcraft_tools::packs::host_packs().unwrap().to_vec();
    packs.push(Arc::clone(&package));
    let mut s = Session::new().with_look(look).with_packs(packs).with_fonts(super::label::test_fonts());
    call(&r, &mut s, "map.new", json!({"kind":"world","title":"Marches","half_extent_mu":512})).unwrap();
    let base = hash(&s);
    let rows = call(&r, &mut s, "finish.borders", json!({})).unwrap().value;
    assert!(rows["borders"].as_array().unwrap().iter().any(|b| b["id"] == "woven" && b["pack"] == test_pack::ID));
    assert_eq!(rows["packs"][0]["counts"]["borders"], package.borders().count());
    assert_eq!(hash(&s), base, "discovery edits nothing");
    s.set_not_offered(NotOffered { theirs: [package.key()].into(), ..Default::default() });
    assert!(call(&r, &mut s, "finish.borders", json!({})).unwrap().value["borders"].as_array().unwrap().is_empty());
    assert!(!call(&r, &mut s, "finish.borders", json!({"pack":test_pack::ID})).unwrap().value["borders"].as_array().unwrap().is_empty());
    let depth = steps(&s);
    let out = call(&r, &mut s, "finish.title", json!({"drawn_as":{"pack":test_pack::ID,"id":"woven"}})).unwrap().value;
    assert_eq!(steps(&s), depth + 1);
    let selected = title(s.map().unwrap()).unwrap().1.clone();
    assert_eq!(selected.border, TitleBorder::Plain);
    assert_eq!(out["drawn_as"]["id"], "woven");
    let reference = s.map().unwrap().packs().iter().find(|p| p.id.as_str() == test_pack::ID).unwrap();
    assert_eq!((reference.version, reference.content_hash, reference.name.as_deref()), (2, package.content_hash(), Some(test_pack::NAME)));
    let mut loaded = fantasymapcraft_tools::packs::host_packs().unwrap().to_vec();
    loaded.extend([Arc::clone(&package), Arc::new(test_pack::file(3).unwrap().1)]);
    s.set_packs(loaded).unwrap();
    let listed = call(&r, &mut s, "finish.borders", json!({"pack":test_pack::ID})).unwrap().value;
    assert_eq!(listed["borders"][0]["version"], 2, "the pinned, loaded version wins over a newer one");
    assert!(call(&r, &mut s, "finish.borders", json!({})).unwrap().value["borders"].as_array().unwrap().is_empty(), "the pinned version's Show tick applies");
    let selected_hash = hash(&s);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), base);
    assert!(s.map().unwrap().packs().iter().all(|p| p.id.as_str() != test_pack::ID));
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(hash(&s), selected_hash);
    for params in [json!({"text":"The Marches"}), json!({"subtitle":"In the west"}), json!({"size":0.75}), json!({"colour":"#302010"})] {
        call(&r, &mut s, "finish.title", params).unwrap();
        assert_eq!(title(s.map().unwrap()).unwrap().1.drawn_as, selected.drawn_as);
    }
    let bytes = super::packs_live::saved(&mut s);
    let mut without = Session::from_bundle(&bytes, None, &fantasymapcraft_format::BundleLimits::default())
        .unwrap()
        .with_packs(fantasymapcraft_tools::packs::host_packs().unwrap())
        .with_fonts(super::label::test_fonts());
    call(&r, &mut without, "finish.title", json!({"text":"Still woven"})).unwrap();
    assert_eq!(title(without.map().unwrap()).unwrap().1.drawn_as, selected.drawn_as, "a missing package is retained");
    let before = hash(&without);
    for params in [json!({"drawn_as":{"pack":"absent.pack","id":"woven"}}), json!({"border":"plain","drawn_as":{"pack":test_pack::ID,"id":"woven"}})] {
        assert!(call(&r, &mut without, "finish.title", params).is_err());
        assert_eq!(hash(&without), before);
    }
    // Taken from another version than the one the map named, which is not here: the map names that one now, and it is said.
    // Drawn from that other version only where the person let it stand in, and then that is said.
    let mut drawn_with = |stands_in: Option<bool>| {
        let mut packs = fantasymapcraft_tools::packs::host_packs().unwrap().to_vec();
        packs.extend(stands_in.map(|yes| Arc::new(test_pack::file(3).unwrap().1.standing_in(yes))));
        without.set_packs(packs).unwrap();
        let out = call(&r, &mut without, "finish.title", json!({"text":"Still woven"})).unwrap();
        let said = out.notices.iter().any(|n| n.english().contains("are shown as its version 3"));
        (out.value["width"].as_f64(), out.value["height"].as_f64(), said)
    };
    let (gone, apart) = (drawn_with(None), drawn_with(Some(false)));
    assert_eq!(gone, apart);
    let stood_for = drawn_with(Some(true));
    assert!(stood_for.2 && !gone.2 && stood_for.1 != gone.1, "{stood_for:?}, {gone:?}");
    drawn_with(Some(false));
    let out = call(&r, &mut without, "finish.title", json!({"drawn_as":{"pack":test_pack::ID,"id":"woven"}})).unwrap();
    assert!(out.notices.iter().any(|n| n.english().contains("it names version 3 now")), "{:?}", out.notices);
    let before = hash(&s);
    assert!(call(&r, &mut s, "finish.title", json!({"drawn_as":{"pack":test_pack::ID,"id":"not-a-border"}})).is_err());
    assert_eq!(hash(&s), before);
    call(&r, &mut s, "finish.title", json!({"border":"banner"})).unwrap();
    assert!(title(s.map().unwrap()).unwrap().1.drawn_as.is_none());
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
}
