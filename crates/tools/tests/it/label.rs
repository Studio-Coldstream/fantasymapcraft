//! Own text and curves; stand-in faces are unmodified craft-fonts OFL inputs.
use super::*;
use fantasymapcraft_derive::{Budget, InOrder, Item, Lod, Partition, View, Work, build_display_list};
use fantasymapcraft_geom::GridRect;

fn bounds(s: &Session) -> Option<GridRect> {
    bounds_in(s, &fantasymapcraft_engine::looks::development(s.map().unwrap().kind()).unwrap())
}
/// The ink box of the first label drawn under `look`, if any is.
fn bounds_in(s: &Session, look: &fantasymapcraft_pack::Look) -> Option<GridRect> {
    let map = s.map().unwrap();
    let cancel = CancelToken::new();
    let built = build_display_list(
        View { id: s.drawn_view().1, map, packs: s.packs(), fonts: s.fonts().unwrap(), workers: &InOrder },
        look,
        Lod::FULL,
        map.meta().extent,
        &Partition::none(),
        &mut Work::new(Budget::default(), &cancel, &NoProgress),
    )
    .unwrap();
    let mut stack: Vec<_> = built.list.items().iter().collect();
    while let Some(item) = stack.pop() {
        match item {
            Item::Group { items, .. } => stack.extend(items.iter()),
            Item::Glyphs { run } => return run.ink().bounds(),
            _ => {}
        }
    }
    None
}
fn add(r: &Registry, s: &mut Session, anchor: Value) -> u64 {
    call(r, s, "label.add", json!({"text":"Harrowmere","style":"names.default","anchor":anchor})).unwrap().value["ids"]["object"].as_u64().unwrap()
}
/// D272: a name may be given its size on the map, and one placed says how large it came out.
#[test]
fn a_name_is_placed_at_the_size_it_is_to_have_on_the_map() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let ask = |size: Value, overrides: Value| json!({"text":"Ford","style":"names.default","anchor":{"point":[0,0]},"size":size,"overrides":overrides});
    let usual = call(&r, &mut s, "label.add", ask(Value::Null, json!({}))).unwrap().value["size"].as_f64().unwrap();
    let doubled = call(&r, &mut s, "label.add", ask(Value::Null, json!({"size_scale":2}))).unwrap().value["size"].as_f64().unwrap();
    assert!((doubled - 2.0 * usual).abs() < 1e-9 * usual);
    let given = call(&r, &mut s, "label.add", ask(json!(usual * 1.5), json!({}))).unwrap().value["size"].as_f64().unwrap();
    assert!((given - 1.5 * usual).abs() < 1e-9 * usual);
    assert!(call(&r, &mut s, "label.add", ask(json!(usual), json!({"size_scale":2}))).is_err());
    for size in [0.0, 0.001, 10_001.0] {
        assert!(call(&r, &mut s, "label.add", ask(json!(size), json!({}))).is_err(), "no text is drawn {size} tall");
    }
}
#[test]
fn labels_draw_move_and_return_through_history_at_points_and_curves() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session().with_fonts(test_fonts());
    assert!(bounds(&s).is_none());
    let id = add(&r, &mut s, json!({"point":[20,20]}));
    let point = bounds(&s).unwrap();
    let added = hash(&s);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert!(bounds(&s).is_none());
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(hash(&s), added);
    assert_eq!(bounds(&s), Some(point));
    call(&r, &mut s, "label.move", json!({"id":id,"anchor":{"point":[30,25]}})).unwrap();
    let moved = bounds(&s).unwrap();
    let delta = fantasymapcraft_geom::GridPoint::from_mu(fantasymapcraft_base::Mu(10.0), fantasymapcraft_base::Mu(5.0)).unwrap();
    assert_eq!(moved.min().x - point.min().x, delta.x);
    assert_eq!(moved.min().y - point.min().y, delta.y);
    call(&r, &mut s, "label.move", json!({"id":id,"anchor":{"curve":[[10,40],[20,40],[30,40]]}})).unwrap();
    let level = bounds(&s).unwrap();
    call(&r, &mut s, "label.move", json!({"id":id,"anchor":{"curve":[[10,50],[20,40],[30,30]]}})).unwrap();
    let slope = bounds(&s).unwrap();
    assert!(slope.max().y - slope.min().y > level.max().y - level.min().y, "ink follows the sloping curve");
    let old = hash(&s);
    call(&r, &mut s, "label.edit", json!({"id":id,"text":"Isles","overrides":{"size_scale":2}})).unwrap();
    assert_ne!(hash(&s), old);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), old);
}
#[test]
fn hostile_labels_are_refused_without_changing_the_document() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session().with_fonts(test_fonts());
    let id = add(&r, &mut s, json!({"point":[20,20]}));
    let before = hash(&s);
    for (command, p) in [
        ("label.add", json!({"text":"\n\n","style":"names.default","anchor":{"point":[0,0]}})),
        ("label.edit", json!({"id":id,"text":"   \n"})),
        ("label.add", json!({"text":"x".repeat(1025),"style":"names.default","anchor":{"point":[0,0]}})),
        ("label.add", json!({"text":"a","style":"names.default","anchor":{"curve":vec![[0,0];4097]}})),
        ("label.add", json!({"text":"a","style":"unknown","anchor":{"point":[0,0]}})),
        ("label.move", json!({"id":id,"anchor":{"curve":[[0,0],[0,0]]}})),
        ("label.restyle", json!({"id":id,"style":"unknown"})),
        ("label.restyle", json!({"id":id})),
        ("label.restyle", json!({"weight":"bold"})),
        ("label.restyle", json!({"id":id,"ids":[id],"weight":"bold"})),
        ("label.restyle", json!({"ids":[id,id],"weight":"bold"})),
        ("label.restyle", json!({"id":id,"weight":0.3})),
        ("label.edit", json!({"id":id,"overrides":{"size_scale":0}})),
    ] {
        assert!(call(&r, &mut s, command, p).is_err(), "{command}");
        assert_eq!(hash(&s), before);
    }
    // A style that is not there is refused naming those that are, so a caller can choose one.
    let Err(e) = call(&r, &mut s, "label.add", json!({"text":"a","style":"unknown","anchor":{"point":[0,0]}})) else { panic!("an unknown style") };
    let said = fantasymapcraft_base::Explain::message(&e).english();
    assert!(said.contains("names.default"), "{said}");
}

#[test]
fn a_label_changes_preview_and_export_pixels_inside_its_ink_box() {
    use fantasymapcraft_base::io::{Authority as Files, AuthorityKind, DirCap, IoRefusal, Name, PathRequest, ReplaceTarget, Source};
    use fantasymapcraft_engine::{Call, Caller};
    use fantasymapcraft_testkit::memfs::MemFs;
    use std::sync::Arc;
    struct Folder(MemFs);
    impl Files for Folder {
        fn describe(&self) -> AuthorityKind {
            AuthorityKind::User
        }
        fn open_read(&self, req: &PathRequest) -> Result<Box<dyn Source>, IoRefusal> {
            self.0.dir("out").open_read(&Name::new(req.as_str())?)
        }
        fn replace_target(&self, req: &PathRequest) -> Result<ReplaceTarget, IoRefusal> {
            Ok(ReplaceTarget { dir: Box::new(self.0.dir("out")), name: Name::new(req.as_str())? })
        }
    }
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session().with_fonts(test_fonts());
    let files = Arc::new(Folder(MemFs::new()));
    let authority = Authority::with_files(Caller::Cli, files.clone());
    let cancel = CancelToken::new();
    let request = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
    let area = json!({"x0":0,"y0":0,"x1":40,"y1":40});
    let png = |s: &mut Session| {
        let mut job = r.prepare_job(s, "export.png", json!({"out":"name.png","width":400,"area":area}), &request).unwrap();
        job.run(&authority, &cancel, &NoProgress).unwrap();
        let mut bytes = Vec::new();
        files.0.dir("out").open_read(&Name::new("name.png").unwrap()).unwrap().read_to_end(&mut bytes).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        pixels.truncate(info.buffer_size());
        pixels
    };
    let before = png(&mut s);
    let preview_before = call(&r, &mut s, "render.preview", json!({"max_side":400,"area":area})).unwrap().image.unwrap();
    add(&r, &mut s, json!({"point":[20,20]}));
    let b = bounds(&s).unwrap();
    let after = png(&mut s);
    let preview_after = call(&r, &mut s, "render.preview", json!({"max_side":400,"area":area})).unwrap().image.unwrap();
    assert!(preview_before.rgba() != preview_after.rgba(), "session previews must draw labels");
    let lo = b.min().to_mu();
    let hi = b.max().to_mu();
    let changed = (0..400).any(|y| {
        (0..400).any(|x| {
            let inside = (x as f64 / 10.0) >= lo.0.0 && (x as f64 / 10.0) <= hi.0.0 && (y as f64 / 10.0) >= lo.1.0 && (y as f64 / 10.0) <= hi.1.0;
            let i = (y * 400 + x) * 4;
            inside && before[i..i + 4] != after[i..i + 4]
        })
    });
    assert!(changed, "a label changes pixels inside its drawn box");
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(png(&mut s), before);
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(png(&mut s), after);
}

#[test]
fn city_names_and_override_reset_keep_one_history_step_per_command() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let look = fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::City).unwrap();
    let development = fantasymapcraft_engine::looks::development_pack().unwrap();
    // An original fixture preset with the same unmodified face, so restyling tests a
    // real visual change rather than merely accepting a command.
    let font = &development.themes().next().unwrap().texts.values().next().unwrap().fonts[0];
    let theme = format!(
        r#"id = "large"
name = "Large names fixture"
modes = ["city"]
[texts."names.large"]
fonts = [{{ family = "{}", version = "{}", sha256 = {:?} }}]
size = 112.0
case = "preserve"
spacing = 0.0
fill = "ink"
halo_width = 0.0
"#,
        font.family, font.version, font.sha256
    );
    let manifest = b"format = 1\nid = \"test-labels\"\nversion = 1\nname = \"Label fixture\"\nlicence = \"CC0-1.0\"\nmodes = [\"city\"]\n";
    let palette = br##"id = "ink"
name = "Ink"
mode = "city"
[roles]
ink = "#3b2f22"
[print]
ink = { grey = 20 }
"##;
    let fixture = fantasymapcraft_pack::Pack::load(
        &[("pack.toml", manifest.as_slice()), ("themes/large.toml", theme.as_bytes()), ("palettes/ink.toml", palette.as_slice())],
        &fantasymapcraft_pack::PackLimits::default(),
    )
    .unwrap();
    let mut s = Session::new().with_fonts(test_fonts()).with_look(look).with_packs([development, fixture]);
    call(&r, &mut s, "map.new", json!({"kind":"city"})).unwrap();
    let id = add(&r, &mut s, json!({"point":[20,20]}));
    let normal = bounds(&s).unwrap();
    call(&r, &mut s, "label.edit", json!({"id":id,"overrides":{"size_scale":2}})).unwrap();
    let large = bounds(&s).unwrap();
    assert!(large.max().x - large.min().x > normal.max().x - normal.min().x);
    call(&r, &mut s, "label.edit", json!({"id":id,"overrides":{}})).unwrap();
    assert_eq!(bounds(&s), Some(normal));
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(bounds(&s), Some(large));
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(bounds(&s), Some(normal));
    let before_style = hash(&s);
    call(&r, &mut s, "label.restyle", json!({"id":id,"style":"names.large"})).unwrap();
    let styled = bounds(&s).unwrap();
    assert!(styled.max().x - styled.min().x > normal.max().x - normal.min().x);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before_style);
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(bounds(&s), Some(styled));

    // Letters made heavier, for several names in one step, keep their style; the style's own weight comes back.
    let other = add(&r, &mut s, json!({"point":[20,400]}));
    let before = hash(&s);
    let overrides = |s: &Session, raw: u64| match s.map().unwrap().object(fantasymapcraft_base::ObjectId::from_raw(raw).unwrap()).unwrap().payload() {
        fantasymapcraft_doc::Payload::Label(l) => (l.style.clone(), l.overrides),
        other => panic!("{other:?}"),
    };
    let had = [overrides(&s, id), overrides(&s, other)];
    call(&r, &mut s, "label.restyle", json!({"ids":[id,other],"weight":"heavy"})).unwrap();
    let heavy = [overrides(&s, id), overrides(&s, other)];
    for (now, had) in heavy.iter().zip(&had) {
        assert!(now.0 == had.0 && now.1.weight.is_some_and(|w| w > 0.0), "{now:?}");
    }
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
    // Without a halo, and with it again.
    call(&r, &mut s, "label.restyle", json!({"id":id,"bare":true})).unwrap();
    assert!(overrides(&s, id).1.bare && overrides(&s, id).0 == had[0].0);
    call(&r, &mut s, "label.restyle", json!({"id":id,"bare":false})).unwrap();
    assert_eq!(hash(&s), before);
    // A thin halo, or one of a width of its own, and the style's again; a name for it stands for the width or for none.
    for (halo, want) in [(json!("thin"), (false, true)), (json!(0.1), (false, true)), (json!("none"), (true, false)), (json!(false), (true, false))] {
        call(&r, &mut s, "label.restyle", json!({"id":id,"halo":halo})).unwrap();
        let o = overrides(&s, id).1;
        assert_eq!((o.bare, o.halo.is_some()), want, "{halo}");
    }
    call(&r, &mut s, "label.restyle", json!({"id":id,"halo":"style"})).unwrap();
    assert_eq!(hash(&s), before);
    // As people write them.
    call(&r, &mut s, "label.restyle", json!({"id":id,"bold":true})).unwrap();
    assert_eq!(overrides(&s, id).1.weight, Some(fantasymapcraft_tools::label::BOLD));
    call(&r, &mut s, "label.restyle", json!({"id":id,"heavy":true})).unwrap();
    assert_eq!(overrides(&s, id).1.weight, Some(fantasymapcraft_tools::label::HEAVY));
    call(&r, &mut s, "label.restyle", json!({"id":id,"bold":false})).unwrap();
    assert_eq!(hash(&s), before);
    for both in
        [json!({"id":id,"bold":true,"weight":0.1}), json!({"id":id,"bare":true,"halo":"thin"}), json!({"id":id,"halo":0.0}), json!({"id":id,"halo":"broad"})]
    {
        assert!(call(&r, &mut s, "label.restyle", both.clone()).is_err() && hash(&s) == before, "{both}");
    }
    call(&r, &mut s, "label.restyle", json!({"id":id,"weight":0.1})).unwrap();
    call(&r, &mut s, "label.restyle", json!({"id":id,"weight":"style"})).unwrap();
    assert_eq!(overrides(&s, id), had[0]);
}

/// A name nobody gave a text style takes the look's ordinary one, and the answer says which; its halo and weight are given by name
/// too.
#[test]
fn a_name_without_a_style_takes_the_looks_ordinary_one() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let look = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap();
    let mut s = Session::new().with_look(look).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap()).with_fonts(test_fonts());
    call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    let given = |s: &mut Session, more: Value| {
        let mut p = json!({"text":"Ashford","anchor":{"point":[0,0]}});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let out = call(&r, s, "label.add", p).unwrap().value;
        let id = fantasymapcraft_base::ObjectId::from_raw(out["ids"]["object"].as_u64().unwrap()).unwrap();
        let fantasymapcraft_doc::Payload::Label(l) = s.map().unwrap().object(id).unwrap().payload() else { panic!("no label") };
        (out["style"].as_str().unwrap().to_owned(), l.clone())
    };
    let (said, ordinary) = given(&mut s, json!({}));
    let (_, same) = given(&mut s, json!({"style": said}));
    assert!(ordinary == same && said == "names.default", "{said}");
    let (_, bold) = given(&mut s, json!({"overrides":{"weight":"bold","halo":"thin"}}));
    assert_eq!((bold.overrides.weight, bold.overrides.halo), (Some(fantasymapcraft_tools::label::BOLD), Some(fantasymapcraft_tools::label::THIN_HALO)));
    // The title is written as it is given, not in the capitals of a region's name, and its box takes well under half the page.
    call(&r, &mut s, "map.set_title", json!({"title": "Popple Vale"})).unwrap();
    let title = call(&r, &mut s, "finish.title", json!({})).unwrap().value;
    let page = s.map().unwrap().meta().extent;
    let wide = (page.max().x - page.min().x) as f64 / 1024.0;
    assert!(title["style"] == said && title["width"].as_f64().unwrap() < wide * 0.45, "{title}");
}

pub(super) fn test_fonts() -> &'static fantasymapcraft_derive::Fonts {
    static FONTS: std::sync::OnceLock<fantasymapcraft_derive::Fonts> = std::sync::OnceLock::new();
    FONTS.get_or_init(|| {
        let mut fonts = fantasymapcraft_derive::Fonts::new();
        for family in ["Source Serif 4", "Noto Sans Hebrew", "Noto Sans Arabic", "Noto Sans Devanagari"] {
            let face = craft_fonts::LATIN_FONTS.iter().chain(craft_fonts::FONTS).find(|f| f.family == family && f.style == "Regular").unwrap();
            let version = fantasymapcraft_pack::ItemId::new(format!("sha256.{}", &face.sha256[..32])).unwrap();
            fonts.add_static(&format!("{family} Regular"), version, craft_fonts::embedded(face).unwrap()).unwrap();
        }
        fonts
    })
}
#[test]
fn labels_with_and_without_faces_report_only_the_edited_label_and_are_hit_when_drawn() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let p = json!({"text":"Harrowmere","style":"names.default","anchor":{"point":[20,20]}});
    let missing = call(&r, &mut s, "label.add", p.clone()).unwrap();
    assert!(missing.notices.iter().any(|n| n.english().contains("fonts for labels are not available")));
    assert!(bounds(&s).is_none());
    s = s.with_fonts(test_fonts());
    let b = bounds(&s).unwrap();
    let at = b.min().to_mu();
    let hi = b.max().to_mu();
    // Enclose the ink with only the default names halo width in map units.
    let margin = 5.6;
    let found = call(&r, &mut s, "object.within", json!({"box":[at.0.0-margin,at.1.0-margin,hi.0.0+margin,hi.1.0+margin]})).unwrap();
    assert!(!found.value["objects"].as_array().unwrap().is_empty(), "{found:?}");
    let mut hit = false;
    for y in 0..8 {
        for x in 0..16 {
            let x = at.0.0 + (hi.0.0 - at.0.0) * (x as f64 + 0.5) / 16.0;
            let y = at.1.0 + (hi.1.0 - at.1.0) * (y as f64 + 0.5) / 8.0;
            let found = call(&r, &mut s, "object.at", json!({"x":x,"y":y,"tolerance_mu":0})).unwrap();
            if !found.value["objects"].as_array().unwrap().is_empty() {
                hit = true;
                break;
            }
        }
        if hit {
            break;
        }
    }
    assert!(hit, "object.at must find actual label ink");
    let good = call(&r, &mut s, "label.add", p).unwrap();
    assert!(good.value["notices"].as_array().unwrap().is_empty(), "{:?}", good.notices);
    // An existing undrawable label must not contaminate the next edit's warnings.
    let id = missing.value["ids"]["object"].as_u64().unwrap();
    let map = s.map().unwrap();
    let object = fantasymapcraft_base::ObjectId::from_raw(id).unwrap();
    let mut content = map.object(object).unwrap().content().clone();
    let fantasymapcraft_doc::Payload::Label(l) = &mut content.payload else { panic!() };
    l.text = "   ".to_owned();
    let map = map.with_object(object, content, &mut fantasymapcraft_doc::Bookkeeping::default()).unwrap();
    s = Session::with_map(map, None)
        .unwrap()
        .with_fonts(test_fonts())
        .with_packs([fantasymapcraft_engine::looks::development_pack().unwrap()])
        .with_look(fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap());
    let good = call(&r, &mut s, "label.add", json!({"text":"Visible","style":"names.default","anchor":{"point":[30,30]}})).unwrap();
    assert!(good.value["notices"].as_array().unwrap().is_empty(), "{:?}", good.notices);
}
#[test]
fn labels_refuse_locked_names_and_non_label_ids_without_changing_the_document() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session().with_fonts(test_fonts());
    let non_label = square(&mut s);
    let before = hash(&s);
    for command in ["label.edit", "label.move", "label.restyle"] {
        let p = match command {
            "label.edit" => json!({"id":non_label,"text":"town"}),
            "label.move" => json!({"id":non_label,"anchor":{"point":[10,10]}}),
            _ => json!({"id":non_label,"style":"names.default"}),
        };
        assert!(call(&r, &mut s, command, p).is_err());
        assert_eq!(hash(&s), before);
    }
    let id = add(&r, &mut s, json!({"point":[20,20]}));
    call(&r, &mut s, "layer.set_locked", json!({"core":"world.names","on":true})).unwrap();
    let before = hash(&s);
    for (command, p) in [
        ("label.add", json!({"text":"town","style":"names.default","anchor":{"point":[10,10]}})),
        ("label.edit", json!({"id":id,"text":"town"})),
        ("label.move", json!({"id":id,"anchor":{"point":[10,10]}})),
        ("label.restyle", json!({"id":id,"style":"names.default"})),
    ] {
        assert!(call(&r, &mut s, command, p).is_err());
        assert_eq!(hash(&s), before);
    }
}

/// D166 J7b (M3 of J7a's verify): under World Parchment's look a label on the sea exports to PNG and
/// SVG with no notice of a missing colour, and its halo is not the land's colour (a ground halo was
/// a patch of land on the sea).
#[test]
fn a_parchment_label_on_the_sea_exports_with_a_halo_that_is_not_the_land_colour() {
    use fantasymapcraft_base::io::{Authority as Files, AuthorityKind, DirCap, IoRefusal, Name, PathRequest, ReplaceTarget, Source};
    use fantasymapcraft_derive::{Paint, PathStyle};
    use fantasymapcraft_engine::Call;
    use fantasymapcraft_testkit::memfs::MemFs;
    use std::sync::Arc;
    struct Folder(MemFs);
    impl Files for Folder {
        fn describe(&self) -> AuthorityKind {
            AuthorityKind::User
        }
        fn open_read(&self, req: &PathRequest) -> Result<Box<dyn Source>, IoRefusal> {
            self.0.dir("out").open_read(&Name::new(req.as_str())?)
        }
        fn replace_target(&self, req: &PathRequest) -> Result<ReplaceTarget, IoRefusal> {
            Ok(ReplaceTarget { dir: Box::new(self.0.dir("out")), name: Name::new(req.as_str())? })
        }
    }
    let r = fantasymapcraft_tools::registry().unwrap();
    let look = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap();
    let land = look.styles.get(&fantasymapcraft_pack::StyleKey::new("world.land").unwrap()).and_then(|s| s.fill).expect("Parchment fills land");
    let mut s = Session::new().with_fonts(test_fonts()).with_look(look.clone()).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    let style = fantasymapcraft_tools::label::styles(&look, s.packs()).into_iter().next().expect("a text style under Parchment");
    let added = call(&r, &mut s, "label.add", json!({"text":"Harrowmere","style":style,"anchor":{"point":[20,20]}})).unwrap();
    let id = added.value["ids"]["object"].as_u64().unwrap();
    let missing = |notices: &[fantasymapcraft_base::Message]| notices.iter().map(|n| n.english()).filter(|n| n.contains("colour")).collect::<Vec<_>>();
    assert!(missing(&added.notices).is_empty(), "{:?}", missing(&added.notices));

    // The halo: the fill of the label's own group that is not its glyphs.
    let map = s.map().unwrap();
    let cancel = CancelToken::new();
    let built = build_display_list(
        View { id: s.drawn_view().1, map, packs: s.packs(), fonts: s.fonts().unwrap(), workers: &InOrder },
        &look,
        Lod::FULL,
        map.meta().extent,
        &Partition::none(),
        &mut Work::new(Budget::default(), &cancel, &NoProgress),
    )
    .unwrap();
    let mut halos = Vec::new();
    let mut stack: Vec<(&Item, bool)> = built.list.items().iter().map(|i| (i, false)).collect();
    while let Some((item, ours)) = stack.pop() {
        match item {
            Item::Group { object, items, .. } => {
                let ours = ours || object.is_some_and(|o| o.raw() == id);
                stack.extend(items.iter().map(|i| (i, ours)));
            }
            Item::Path { style: PathStyle::Fill, paint: Paint::Solid(c), .. } if ours => halos.push(*c),
            _ => {}
        }
    }
    assert!(!halos.is_empty(), "the label is drawn with its halo");
    assert!(halos.iter().all(|c| *c != land), "the halo is not the land's colour: {halos:?} against {land:?}");

    let files = Arc::new(Folder(MemFs::new()));
    let authority = Authority::with_files(Caller::Cli, files.clone());
    let request = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
    let area = json!({"x0":0,"y0":0,"x1":40,"y1":40});
    for (tool, params) in [("export.png", json!({"out":"name.png","width":400,"area":area})), ("export.svg", json!({"out":"name.svg","area":area}))] {
        let mut job = r.prepare_job(&mut s, tool, params, &request).unwrap();
        let done = job.run(&authority, &cancel, &NoProgress).unwrap();
        assert!(missing(&done.notices).is_empty(), "{tool}: {:?}", missing(&done.notices));
    }
}

#[test]
fn default_names_are_readable_in_whole_map_exports() {
    use fantasymapcraft_base::io::{Authority as Files, AuthorityKind, DirCap, IoRefusal, Name, PathRequest, ReplaceTarget, Source};
    use fantasymapcraft_engine::{Call, Caller};
    use fantasymapcraft_testkit::memfs::MemFs;
    use std::sync::Arc;
    struct Folder(MemFs);
    impl Files for Folder {
        fn describe(&self) -> AuthorityKind {
            AuthorityKind::User
        }
        fn open_read(&self, req: &PathRequest) -> Result<Box<dyn Source>, IoRefusal> {
            self.0.dir("out").open_read(&Name::new(req.as_str())?)
        }
        fn replace_target(&self, req: &PathRequest) -> Result<ReplaceTarget, IoRefusal> {
            Ok(ReplaceTarget { dir: Box::new(self.0.dir("out")), name: Name::new(req.as_str())? })
        }
    }

    let r = fantasymapcraft_tools::registry().unwrap();
    let mut unreadable = Vec::new();
    for (kind, mode) in [(fantasymapcraft_doc::MapKind::World, "world"), (fantasymapcraft_doc::MapKind::City, "city")] {
        let look = fantasymapcraft_tools::packs::host_look(kind).unwrap();
        let mut s = Session::new().with_fonts(test_fonts()).with_look(look.clone()).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
        call(&r, &mut s, "map.new", json!({"kind":mode})).unwrap();
        let files = Arc::new(Folder(MemFs::new()));
        let authority = Authority::with_files(Caller::Cli, files.clone());
        let cancel = CancelToken::new();
        let request = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
        let png = |s: &mut Session| {
            let mut job = r.prepare_job(s, "export.png", json!({"out":"name.png","width":800}), &request).unwrap();
            job.run(&authority, &cancel, &NoProgress).unwrap();
            let mut bytes = Vec::new();
            files.0.dir("out").open_read(&Name::new("name.png").unwrap()).unwrap().read_to_end(&mut bytes).unwrap();
            let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().unwrap();
            let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
            let info = reader.next_frame(&mut pixels).unwrap();
            assert_eq!(info.color_type, png::ColorType::Rgba);
            pixels.truncate(info.buffer_size());
            (pixels, info.width as usize, info.height as usize)
        };
        let (before, width, height) = png(&mut s);
        let style = fantasymapcraft_tools::label::styles(&look, s.packs()).into_iter().next().unwrap();
        let added = call(&r, &mut s, "label.add", json!({"text":"H","style":style,"anchor":{"point":[0,0]}})).unwrap();
        assert!(added.value["notices"].as_array().unwrap().is_empty(), "{mode}: {:?}", added.notices);
        let (after, _, _) = png(&mut s);
        // Count only dark, changed ink: the light halo cannot satisfy the cap-height floor.
        let rows: Vec<_> = (0..height)
            .filter(|&y| {
                (0..width).any(|x| {
                    let i = (y * width + x) * 4;
                    before[i..i + 4] != after[i..i + 4] && after[i..i + 3].iter().all(|&c| c < 128) && after[i + 3] > 128
                })
            })
            .collect();
        let cap_height = rows.last().zip(rows.first()).map_or(0, |(last, first)| last - first + 1);
        eprintln!("{mode}: cap height {cap_height}/{height}");
        // A World map's names start smaller than a City's, so that a village's leaves room for the map round it.
        let floor = if mode == "world" { 0.012 } else { 0.015 };
        if (cap_height as f64 / height as f64) < floor {
            unreadable.push(format!("{mode}: {cap_height}/{height}"));
        }
    }
    assert!(unreadable.is_empty(), "capitals must occupy at least 1.2% of a whole World map and 1.5% of a City map: {unreadable:?}");
}

#[test]
fn described_label_names_follow_text_until_renamed() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session().with_fonts(test_fonts());
    let text = "The northern\n\nkingdom beyond the silver mountains";
    let id = call(&r, &mut s, "label.add", json!({"text":text,"style":"names.default","anchor":{"point":[20,20]}})).unwrap().value["ids"]["object"]
        .as_u64()
        .unwrap();
    let describe = |s: &mut Session| call(&r, s, "object.describe", json!({"id":id})).unwrap().value["name"].as_str().unwrap().to_owned();
    let first = describe(&mut s);
    assert!(first.ends_with('…'));
    let prefix = first.trim_end_matches('…');
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(normalized.starts_with(prefix));
    assert!(normalized[prefix.len()..].starts_with(' '), "ends at a word boundary");
    assert!(prefix.chars().count() <= 32 && prefix.chars().count() > 20);
    assert!(!first.contains('\n'));
    // Keep a complete word that ends exactly at the cut, rather than dropping it too.
    let fitting = format!("A {}", "b".repeat(30));
    call(&r, &mut s, "label.edit", json!({"id":id,"text":format!("{fitting} beyond")})).unwrap();
    assert!(describe(&mut s).starts_with(&fitting));
    call(&r, &mut s, "label.edit", json!({"id":id,"text":"Silver Isles"})).unwrap();
    assert_eq!(describe(&mut s), "Silver Isles");
    call(&r, &mut s, "object.rename", json!({"id":id,"name":"My islands"})).unwrap();
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(describe(&mut s), "Silver Isles", "undo restores following text");
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(describe(&mut s), "My islands", "redo restores the hand name");
    call(&r, &mut s, "label.edit", json!({"id":id,"text":"Ash Fell"})).unwrap();
    assert_eq!(describe(&mut s), "My islands");
    assert!(call(&r, &mut s, "object.rename", json!({"id":id,"name":""})).is_err());

    // #442: a long word is cut between clusters: flags, joined emoji and marked letters stay whole.
    let family = "👨\u{200d}👩\u{200d}👧";
    for (text, cluster) in [("éa\u{301}".repeat(30), 0), ("🌊".repeat(40), 4), ("🇸🇪".repeat(40), 8), (family.repeat(40), family.len())] {
        let object = fantasymapcraft_base::ObjectId::from_raw(id).unwrap();
        let mut content = s.map().unwrap().object(object).unwrap().content().clone();
        content.name.clear();
        let fantasymapcraft_doc::Payload::Label(label) = &mut content.payload else { panic!("label") };
        label.text = text.clone();
        let map = s.map().unwrap().with_object(object, content, &mut fantasymapcraft_doc::Bookkeeping::default()).unwrap();
        let name = fantasymapcraft_tools::object::resolved_name(map.object(object).unwrap());
        let prefix = name.strip_suffix('…').expect("long word is cut");
        assert!(!prefix.is_empty() && text.starts_with(prefix));
        // The name may end in a whole marked letter (#442); a mark is never cut from its letter.
        assert!(!prefix.starts_with('\u{301}'));
        assert!(!text[prefix.len()..].starts_with('\u{301}'), "base and following marks stay together");
        if cluster > 0 {
            assert_eq!(prefix.len() % cluster, 0, "cut between clusters, never inside one: {prefix:?}");
        }
    }
    // A word that ends exactly at the limit, in a marked letter, keeps that letter (#442).
    let object = fantasymapcraft_base::ObjectId::from_raw(id).unwrap();
    let mut content = s.map().unwrap().object(object).unwrap().content().clone();
    content.name.clear();
    let fantasymapcraft_doc::Payload::Label(label) = &mut content.payload else { panic!("label") };
    let word = format!("{}e\u{301}", "a".repeat(31));
    label.text = format!("{word} and more words after it");
    let map = s.map().unwrap().with_object(object, content, &mut fantasymapcraft_doc::Bookkeeping::default()).unwrap();
    let name = fantasymapcraft_tools::object::resolved_name(map.object(object).unwrap());
    assert_eq!(name, format!("{word}…"), "the whole first word, its last letter with its mark");

    // Empty labels can exist in older documents, although commands refuse creating them.
    let object = fantasymapcraft_base::ObjectId::from_raw(id).unwrap();
    let map = s.map().unwrap();
    let mut content = map.object(object).unwrap().content().clone();
    content.name = "Label".into();
    let fantasymapcraft_doc::Payload::Label(label) = &mut content.payload else { panic!("label") };
    label.text = "\n  ".into();
    let map = map.with_object(object, content, &mut fantasymapcraft_doc::Bookkeeping::default()).unwrap();
    s = Session::with_map(map, None).unwrap();
    assert_eq!(describe(&mut s), "Label");
    let map = s.map().unwrap();
    let mut content = map.object(object).unwrap().content().clone();
    let fantasymapcraft_doc::Payload::Label(label) = &mut content.payload else { panic!("label") };
    label.text = "Legacy name".into();
    let map = map.with_object(object, content, &mut fantasymapcraft_doc::Bookkeeping::default()).unwrap();
    s = Session::with_map(map, None).unwrap();
    let before = hash(&s);
    assert_eq!(describe(&mut s), "Legacy name", "legacy defaults follow text too");
    assert_eq!(hash(&s), before, "resolving a name writes nothing");
}

#[test]
fn grouped_labels_prioritise_own_size_and_style_overrides_and_reset() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let a = add(&r, &mut s, json!({"point":[10,10]}));
    let b = add(&r, &mut s, json!({"point":[30,10]}));
    let c = add(&r, &mut s, json!({"point":[50,10]}));
    let group = call(&r, &mut s, "layer.group", json!({"ids":[a,b,c],"name":"Names"})).unwrap().value;
    let layer = group["groups"][0]["layer"].as_u64().unwrap();
    let listed = |s: &mut Session| {
        call(&r, s, "object.list", json!({"layer":layer})).unwrap().value["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["id"].as_u64().unwrap())
            .collect::<Vec<_>>()
    };
    let original = listed(&mut s);
    call(&r, &mut s, "label.edit", json!({"id":a,"overrides":{"size_scale":2,"letter_spacing":0.1}})).unwrap();
    call(&r, &mut s, "label.edit", json!({"id":b,"overrides":{"flip":true}})).unwrap();
    let order = listed(&mut s);
    assert!(order.iter().position(|v| *v == a) < order.iter().position(|v| *v == b));
    assert!(order.iter().position(|v| *v == b) < order.iter().position(|v| *v == c));
    for id in [a, b] {
        call(&r, &mut s, "label.edit", json!({"id":id,"overrides":{"size_scale":1}})).unwrap();
    }
    assert_eq!(listed(&mut s), original, "explicit ×1 remains generic");
}

/// World Parchment's look owns its names style (#423): its theme's `names.default` styles a
/// Parchment map's labels ahead of every other loaded pack's, whatever their order, and needs no
/// other pack. A rival pack loaded first has a `names.default` in a face the session lacks, so a
/// label styled by it draws nothing: under a look without a theme it wins by pack order (the
/// fallback), under Parchment the look's own style draws the label.
#[test]
fn a_parchment_maps_names_take_the_looks_own_style_ahead_of_other_packs() {
    use fantasymapcraft_pack::{Pack, PackLimits};
    const MANIFEST: &str = r#"
format = 1
id = "rival"
version = 1
name = "Rival"
licence = "CC0-1.0"
modes = ["world"]
"#;
    let theme = format!(
        r#"id = "rival"
name = "Rival"
modes = ["world"]
[texts."names.default"]
fonts = [{{ family = "Absent Regular", version = "absent", sha256 = [{}] }}]
size = 56.0
case = "preserve"
spacing = 0.0
fill = "ink"
halo_width = 0.0
"#,
        ["7"; 32].join(",")
    );
    let files: [(&str, &[u8]); 2] = [("pack.toml", MANIFEST.as_bytes()), ("themes/rival.toml", theme.as_bytes())];
    let rival = Pack::load(&files, &PackLimits::default()).unwrap();
    let parchment = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap();
    let themeless = fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap();
    let r = fantasymapcraft_tools::registry().unwrap();
    let drawn = |look: &fantasymapcraft_pack::Look| {
        let packs = [rival.clone(), fantasymapcraft_tools::packs::world_parchment_pack().unwrap()];
        let mut s = Session::new().with_fonts(test_fonts()).with_look(look.clone()).with_packs(packs);
        call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
        let mut s = super::naming_no_look(&s, look.clone()).with_fonts(test_fonts());
        add(&r, &mut s, json!({"point":[20,20]}));
        bounds_in(&s, look).is_some()
    };
    assert!(!drawn(&themeless), "without a theme of its own, a look takes the first loaded pack's names (the rival's, undrawable here)");
    assert!(drawn(&parchment), "Parchment's own names style draws the label, ahead of the rival loaded first");
}

fn rotation(s: &Session, id: u64) -> u16 {
    let id = fantasymapcraft_base::ObjectId::from_raw(id).unwrap();
    match s.map().unwrap().object(id).unwrap().payload() {
        fantasymapcraft_doc::Payload::Label(l) => l.overrides.rotation,
        fantasymapcraft_doc::Payload::Instance { xform, .. } => xform.rotation,
        _ => panic!(),
    }
}

#[test]
fn point_names_turn_resize_move_and_edit_with_exact_undo_and_reopen() {
    use fantasymapcraft_base::io::{DirCap, Name, ReplaceTarget};
    use fantasymapcraft_doc::Bookkeeping;
    use fantasymapcraft_format::{Build, BundleLimits, Stamp, bundle};
    use fantasymapcraft_testkit::memfs::MemFs;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session().with_fonts(test_fonts());
    let id = add(&r, &mut s, json!({"point":[20,20]}));
    let before = hash(&s);
    let level = bounds(&s).unwrap();
    let preview = |s: &mut Session| call(&r, s, "render.preview", json!({"max_side":256,"area":{"x0":0,"y0":0,"x1":40,"y1":40}})).unwrap().image.unwrap();
    let original = preview(&mut s);
    call(&r, &mut s, "object.transform", json!({"ids":[id],"rotate_by":90})).unwrap();
    let turned = hash(&s);
    let upright = bounds(&s).unwrap();
    assert!(level.max().x - level.min().x > level.max().y - level.min().y);
    assert!(upright.max().y - upright.min().y > upright.max().x - upright.min().x);
    let (lo, hi) = (upright.min().to_mu(), upright.max().to_mu());
    let selected = call(&r, &mut s, "object.within", json!({"box":[lo.0.0-5.6,lo.1.0-5.6,hi.0.0+5.6,hi.1.0+5.6]})).unwrap();
    assert!(selected.value["objects"].as_array().unwrap().iter().any(|o| o["id"] == id), "selection follows the turned letters and halo");
    let image = preview(&mut s);
    assert_ne!(image.rgba(), original.rgba());
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before, "one undo restores the exact content");
    assert_eq!(preview(&mut s).rgba(), original.rgba());
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(hash(&s), turned);
    let files = MemFs::new();
    let name = Name::new("turned.fmc").unwrap();
    s.save_to(&ReplaceTarget { dir: Box::new(files.dir("out")), name: name.clone() }, &Stamp::new("turn-test", 0, 0).unwrap()).unwrap();
    let mut bytes = Vec::new();
    files.dir("out").open_read(&name).unwrap().read_to_end(&mut bytes).unwrap();
    let loaded = bundle::read(&bytes, &BundleLimits::default(), Build::Development, &mut Bookkeeping::default()).unwrap();
    let mut reopened =
        Session::with_map(loaded.map, s.look().cloned()).unwrap().with_packs(s.packs().iter().map(|p| p.as_ref().clone())).with_fonts(test_fonts());
    assert_eq!(hash(&reopened), turned);
    assert_eq!(preview(&mut reopened).rgba(), image.rgba());
    let turn = rotation(&s, id);
    call(&r, &mut s, "label.move", json!({"id":id,"anchor":{"point":[22,21]}})).unwrap();
    call(&r, &mut s, "label.edit", json!({"id":id,"text":"Harrowmere Reach","overrides":{"size_scale":1.5}})).unwrap();
    assert_eq!(rotation(&s, id), turn, "editing and moving retain orientation");
    let old = bounds(&s).unwrap();
    call(&r, &mut s, "object.transform", json!({"ids":[id],"scale_by":1.5,"move_by":[1,1]})).unwrap();
    assert_eq!(rotation(&s, id), turn);
    let larger = bounds(&s).unwrap();
    assert!(larger.max().y - larger.min().y > old.max().y - old.min().y);
    call(&r, &mut s, "object.transform", json!({"ids":[id],"rotate_to":0})).unwrap();
    assert_eq!(rotation(&s, id), 0);
}

#[test]
fn curve_turns_change_the_curve_about_the_mean_of_its_points_and_undo_exactly() {
    use fantasymapcraft_doc::{LabelAnchor, Payload};
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session().with_fonts(test_fonts());
    let id = add(&r, &mut s, json!({"curve":[[10,20],[20,20],[30,20]]}));
    let object = fantasymapcraft_base::ObjectId::from_raw(id).unwrap();
    let before = hash(&s);
    let old = s.map().unwrap().object(object).unwrap().payload().clone();
    let b = bounds(&s).unwrap();
    call(&r, &mut s, "object.transform", json!({"ids":[id],"rotate_by":90})).unwrap();
    let Payload::Label(old) = old else { panic!() };
    let Payload::Label(new) = s.map().unwrap().object(object).unwrap().payload() else { panic!() };
    let (LabelAnchor::Curve(old), LabelAnchor::Curve(new_points)) = (&old.anchor, &new.anchor) else { panic!() };
    let pivot = fantasymapcraft_tools::transform::curve_pivot(old).unwrap();
    assert_eq!(new.overrides.rotation, 0, "curves store points, not a turn");
    for (old, new) in old.iter().zip(new_points) {
        assert_eq!((new.x - pivot.x, new.y - pivot.y), (pivot.y - old.y, old.x - pivot.x));
    }
    let turned = bounds(&s).unwrap();
    assert!(turned.max().y - turned.min().y > turned.max().x - turned.min().x);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
    assert_eq!(bounds(&s), Some(b));
}

#[test]
fn curve_names_turned_there_and_back_do_not_drift() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session().with_fonts(test_fonts());
    let quantum = 1.0 / fantasymapcraft_base::QUANTA_PER_MU as f64;
    // Means between grid points, and one halfway between two.
    for curve in [json!([[10, 20], [18, 16], [31, 21]]), json!([[10, 20], [30.0 + quantum, 20]])] {
        let id = add(&r, &mut s, json!({ "curve": curve }));
        let points = |s: &Session| {
            let object = s.map().unwrap().object(fantasymapcraft_base::ObjectId::from_raw(id).unwrap()).unwrap();
            let fantasymapcraft_doc::Payload::Label(l) = object.payload() else { panic!() };
            l.anchor.points().to_vec()
        };
        // Half turns change the side the letters sit on, and come back exactly, however often.
        let first = points(&s);
        for _ in 0..6 {
            call(&r, &mut s, "object.transform", json!({"ids":[id],"rotate_by":180})).unwrap();
        }
        assert_eq!(points(&s), first);
        // Other turns change the shape of the letters' box; only the grid's rounding is left.
        for by in [30, -75] {
            let start = points(&s);
            for by in [by, -by] {
                call(&r, &mut s, "object.transform", json!({"ids":[id],"rotate_by":by})).unwrap();
            }
            for (a, b) in start.iter().zip(points(&s)) {
                assert!((a.x - b.x).abs() <= 2 && (a.y - b.y).abs() <= 2, "{by}: {a:?} came back as {b:?}");
            }
        }
    }
}

#[test]
fn names_and_symbols_transform_together_and_a_locked_name_refuses_the_whole_change() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session().with_fonts(test_fonts());
    let a = add(&r, &mut s, json!({"point":[10,20]}));
    let b = add(&r, &mut s, json!({"point":[30,20]}));
    let symbol = place(&mut s, json!({"slot":"terrain.mountain","x":20,"y":30}));
    let before = hash(&s);
    call(&r, &mut s, "object.transform", json!({"ids":[a,b,symbol],"rotate_by":90,"scale_by":2,"about":[20,20]})).unwrap();
    assert!(rotation(&s, a) != 0);
    assert_eq!(rotation(&s, a), rotation(&s, b));
    assert_eq!(rotation(&s, a), rotation(&s, symbol));
    let anchors: Vec<_> = [a, b]
        .into_iter()
        .map(|id| {
            let object = s.map().unwrap().object(fantasymapcraft_base::ObjectId::from_raw(id).unwrap()).unwrap();
            let fantasymapcraft_doc::Payload::Label(l) = object.payload() else { panic!() };
            l.anchor.points()[0]
        })
        .collect();
    assert_eq!(anchors[0].x, anchors[1].x);
    assert!(anchors[0].y < anchors[1].y);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
    call(&r, &mut s, "object.set_locked", json!({"ids":[b],"locked":true})).unwrap();
    let locked = hash(&s);
    assert!(call(&r, &mut s, "object.transform", json!({"ids":[a,symbol,b],"rotate_by":15,"scale_by":2,"about":[20,20]})).is_err());
    assert_eq!(hash(&s), locked, "nothing stages before all objects pass");
}

/// The styles World Parchment offers are told apart by name, and the plain one, which the Label
/// tool and the scale bar's figures take, stays first however many join it.
#[test]
fn parchments_text_styles_have_names_of_their_own_and_the_plain_one_first() {
    let look = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap();
    let packs: Vec<_> = fantasymapcraft_tools::packs::host_packs().unwrap().to_vec();
    let styles = fantasymapcraft_tools::label::styles(&look, &packs);
    let names: std::collections::BTreeSet<String> = styles.iter().map(|s| fantasymapcraft_tools::label::style_name(s)).collect();
    assert!(styles.len() > 1 && names.len() == styles.len(), "{names:?}");
    assert_eq!(styles[0], "names.default");
}

/// A name along a street lies on the street as it is drawn, in its middle and not off its ends,
/// wherever near is; above a trail; and a thing that is no route is refused.
#[test]
fn a_name_follows_the_street_it_is_put_on() {
    use fantasymapcraft_doc::{LabelAnchor, Payload};
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = super::facing::town();
    let route = |s: &mut Session, class: &str, steps: Value| {
        call(&r, s, "route.draw", json!({"class":class,"steps":steps,"curve":"straight"})).unwrap().value["ids"]["object"].as_u64().unwrap()
    };
    let label = |s: &Session, id: u64| {
        let object = s.map().unwrap().object(fantasymapcraft_base::ObjectId::from_raw(id).unwrap()).unwrap();
        let Payload::Label(l) = object.payload() else { panic!() };
        l.clone()
    };
    let name = |s: &mut Session, anchor: Value| {
        let value = call(&r, s, "label.add", json!({"text":"Goose Lane","style":"names.small","anchor":anchor})).unwrap().value;
        label(s, value["ids"]["object"].as_u64().unwrap())
    };
    // A corner: the name has to bend with it, not cut it.
    let street = route(&mut s, "main_street", json!([[-400, 0], [0, 0], [0, 400]]));
    let trail = route(&mut s, "trail", json!([[-400, -300], [400, -300]]));
    let mu = |p: &fantasymapcraft_geom::GridPoint| (p.to_mu().0.0, p.to_mu().1.0);
    let corner = name(&mut s, json!({"along":{"id":street}}));
    let LabelAnchor::Curve(points) = &corner.anchor else { panic!() };
    assert!(points.iter().map(mu).all(|(x, y)| (y.abs() < 0.01 && x <= 0.01) || (x.abs() < 0.01 && y >= -0.01)), "on the street: {points:?}");
    assert!(points.iter().map(mu).any(|(x, _)| x < -10.0) && points.iter().map(mu).any(|(_, y)| y > 10.0), "round its corner, its middle");
    let length = |points: &[fantasymapcraft_geom::GridPoint]| {
        points.windows(2).map(|w| (((w[1].x - w[0].x).pow(2) + (w[1].y - w[0].y).pow(2)) as f64).sqrt()).sum::<f64>()
    };

    let end = name(&mut s, json!({"along":{"id":street,"near":[-395, 20]}}));
    assert!((end.anchor.points()[0].to_mu().0.0 + 400.0).abs() < 0.01, "it starts where the street does");
    assert!((length(end.anchor.points()) - length(points)).abs() < 0.01 * length(points), "and is as long as it is elsewhere");
    let above = name(&mut s, json!({"along":{"id":trail}}));
    assert!(corner.overrides.offset_mu < 0.0 && above.overrides.offset_mu > 0.0, "in a street, above a trail");

    let id = call(&r, &mut s, "label.add", json!({"text":"Goose Lane","style":"names.small","anchor":{"point":[200,200]}})).unwrap().value["ids"]["object"]
        .as_u64()
        .unwrap();
    call(&r, &mut s, "label.move", json!({"id":id,"anchor":{"along":{"id":street}}})).unwrap();
    assert_eq!(label(&s, id), corner, "moved onto it, as if added there");
    let level = name(&mut s, json!({"point":[200,200]}));
    call(&r, &mut s, "label.move", json!({"id":id,"anchor":{"point":[200,200]}})).unwrap();
    assert_eq!(label(&s, id), level, "and off it again, at its point");
    let value = call(&r, &mut s, "label.add", json!({"text":"Goose Lane","style":"names.small","anchor":{"along":{"id":street}},"overrides":{"offset_mu":0}}));
    assert_eq!(label(&s, value.unwrap().value["ids"]["object"].as_u64().unwrap()).overrides.offset_mu, 0.0, "an offset given is kept");
    let before = hash(&s);
    for bad in [id, 999_999] {
        assert!(call(&r, &mut s, "label.move", json!({"id":id,"anchor":{"along":{"id":bad}}})).is_err());
    }
    assert_eq!(hash(&s), before);
}

/// D272: a name that runs past the edge of the page is cut off there, and adding it says so; one inside, or hidden, says nothing
/// of it.
#[test]
fn a_name_past_the_edge_of_the_page_says_it_is_cut_off() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session().with_fonts(test_fonts());
    let edge = s.map().unwrap().meta().extent.max().to_mu().0.0;
    let cut = |s: &mut Session, x: f64| {
        let added = call(&r, s, "label.add", json!({"text":"Harrowmere","style":"names.default","anchor":{"point":[x, 0]}})).unwrap();
        added.notices.iter().any(|n| n.english().contains("past the edge of the page"))
    };
    assert!(!cut(&mut s, 0.0));
    assert!(cut(&mut s, edge - 1.0));
    // Hidden, it draws nothing, and nothing of it is cut.
    call(&r, &mut s, "layer.set_visible", json!({"core":"world.names","on":false})).unwrap();
    assert!(!cut(&mut s, edge - 1.0));
}

/// The size a name is given in map units is what an edit takes, what describing it tells, and what other edits leave: the
/// letters of a name on a map of large names stay as they were asked for.
#[test]
fn a_names_size_is_one_number_for_adding_editing_and_describing() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session().with_fonts(test_fonts());
    call(&r, &mut s, "map.set_scale", json!({"map_scale": 3.0})).unwrap();
    let added = call(&r, &mut s, "label.add", json!({"text":"River Rand","style":"names.default","anchor":{"point":[0,0]},"size":18})).unwrap().value;
    let id = added["ids"]["object"].as_u64().unwrap();
    let near = |v: &Value, size: f64| (v["size"].as_f64().unwrap() - size).abs() < 1e-6;
    let told = |s: &mut Session| call(&r, s, "object.describe", json!({"id":id})).unwrap().value;
    assert!(near(&added, 18.0) && near(&told(&mut s), 18.0));
    call(&r, &mut s, "label.edit", json!({"id":id,"overrides":{"weight":0.04,"size_scale":0.5}})).unwrap();
    let of_style = told(&mut s)["size"].as_f64().unwrap();
    let edited = call(&r, &mut s, "label.edit", json!({"id":id,"size":24})).unwrap().value;
    assert!(near(&edited, 24.0) && near(&told(&mut s), 24.0) && of_style != 24.0);
    let fantasymapcraft_doc::Payload::Label(l) = s.map().unwrap().object(fantasymapcraft_base::ObjectId::from_raw(id).unwrap()).unwrap().payload() else {
        panic!("a label")
    };
    assert_eq!(l.overrides.weight, Some(0.04), "its other settings stay");
    call(&r, &mut s, "label.edit", json!({"id":id,"overrides":{"letter_spacing":0.1},"size":24})).unwrap();
    assert!(near(&told(&mut s), 24.0));
    assert!(call(&r, &mut s, "label.edit", json!({"id":id,"overrides":{"size_scale":2},"size":24})).is_err(), "not both");
}

/// A picture that draws names badly says which, by their ids on the map; so does the edit that made one, though it checks the
/// name on a map of its own.
#[test]
fn names_drawn_with_a_problem_are_named() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session().with_fonts(test_fonts());
    call(&r, &mut s, "label.add", json!({"text":"Fair","style":"names.default","anchor":{"point":[300,300]}})).unwrap();
    // Far longer than its curve.
    let tight =
        |s: &mut Session, text: &str, y: i64| call(&r, s, "label.add", json!({"text":text,"style":"names.default","anchor":{"curve":[[0,y],[4,y]]}})).unwrap();
    let said = |notices: &[fantasymapcraft_base::Message]| notices.iter().map(|n| n.english()).collect::<Vec<_>>().join(" ");
    let mut ids = Vec::new();
    for (text, y) in [("The Long Water", 0), ("The Longer Water", 200)] {
        let out = tight(&mut s, text, y);
        let id = out.value["ids"]["object"].as_u64().unwrap();
        assert!(said(&out.notices).contains(&format!("\"{text}\" ({id})")), "{}", said(&out.notices));
        ids.push(id);
    }
    let shown = said(&call(&r, &mut s, "render.preview", json!({"max_side":64})).unwrap().notices);
    assert!(ids.iter().all(|id| shown.contains(&format!("({id})"))) && !shown.contains("Fair"), "{shown}");
}

/// A name is centred on a curve too short for it, the curve carried on in its own bend, without a word about running past it; a
/// curve long enough stays as it was given. The answer says how long the name and the curve are.
#[test]
fn a_name_is_centred_on_a_curve_however_long_it_is() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session().with_fonts(test_fonts());
    let bend = json!([[-20, 0], [0, -12], [20, 0]]);
    let ask = |curve: &Value, centred: bool| json!({"text":"The Long Water","style":"names.default","anchor":{"curve":curve},"centred":centred});
    let far = |v: &Value, k: &str| v[k].as_f64().unwrap();
    let short = call(&r, &mut s, "label.add", ask(&bend, false)).unwrap();
    assert!(far(&short.value, "length") > far(&short.value, "curve_length") && !short.notices.is_empty(), "{}", short.value);
    let out = call(&r, &mut s, "label.add", ask(&bend, true)).unwrap();
    assert!(far(&out.value, "length") < far(&out.value, "curve_length"), "{}", out.value);
    assert!(!out.notices.iter().any(|n| n.english().contains("too long for its curve")), "{:?}", out.notices);
    let curve = |s: &Session, v: &Value| match s.map().unwrap().object(fantasymapcraft_base::ObjectId::from_raw(v["ids"]["object"].as_u64().unwrap()).unwrap())
    {
        Some(o) => match o.payload() {
            fantasymapcraft_doc::Payload::Label(l) => l.anchor.points().to_vec(),
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    let points = curve(&s, &out.value);
    let (first, last) = (points[0], *points.last().unwrap());
    assert!((first.x + last.x).abs() < fantasymapcraft_base::QUANTA_PER_MU, "alike past both ends: {first:?} {last:?}");
    assert!(first.y > 0 && last.y > 0, "on in its bend, not straight up or back: {first:?} {last:?}");
    assert!(points.windows(2).all(|w| w[0].x < w[1].x), "it does not curl up");

    let wide = json!([[-400, 0], [0, -40], [400, 0]]);
    let (kept, given) = (call(&r, &mut s, "label.add", ask(&wide, true)).unwrap(), call(&r, &mut s, "label.add", ask(&wide, false)).unwrap());
    assert_eq!(curve(&s, &kept.value), curve(&s, &given.value));
    let id = short.value["ids"]["object"].clone();
    let moved = call(&r, &mut s, "label.move", json!({"id":id,"anchor":{"curve":bend},"centred":true})).unwrap();
    assert_eq!(curve(&s, &short.value), points, "moved there as placed there: {}", moved.value);
    for wrong in [json!({"anchor":{"point":[0,0]}}), json!({"align":"start"})] {
        let mut p = ask(&bend, true);
        p.as_object_mut().unwrap().extend(wrong.as_object().unwrap().clone());
        assert!(call(&r, &mut s, "label.add", p).is_err(), "{wrong}");
    }
}

/// A name's outline has a colour of its own by every command that styles names, alone or with a width, and its style's again; a name
/// without an outline that is given a colour has one. A text style's is the map's, a width or a colour apart. A title box is no name,
/// and the refusal says what styles it.
#[test]
fn an_outline_has_a_colour_of_its_own_by_name_and_by_style() {
    use fantasymapcraft_base::ObjectId;
    use fantasymapcraft_doc::{MapKind, Payload};
    use fantasymapcraft_tools::packs::host_look;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new().with_look(host_look(MapKind::World).unwrap()).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    s = s.with_fonts(test_fonts());
    call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    let teal = [32, 96, 104, 255];
    let id =
        call(&r, &mut s, "label.add", json!({"text":"Rand","anchor":{"point":[0,0]},"overrides":{"halo_colour":"#206068"}})).unwrap().value["ids"]["object"]
            .as_u64()
            .unwrap();
    let now = |s: &Session| {
        let Payload::Label(l) = s.map().unwrap().object(ObjectId::from_raw(id).unwrap()).unwrap().payload() else { panic!("a name") };
        (l.overrides.bare, l.overrides.halo, l.overrides.halo_colour)
    };
    assert_eq!(now(&s), (false, None, Some(teal)));
    for (tool, params, want) in [
        ("label.edit", json!({"halo":0.1}), (false, Some(0.1), Some(teal))),
        ("label.restyle", json!({"halo_colour":"style"}), (false, Some(0.1), None)),
        ("label.restyle", json!({"halo":"none"}), (true, None, None)),
        ("label.edit", json!({"halo_colour":"#206068"}), (false, None, Some(teal))),
        ("label.restyle", json!({"halo":"none"}), (true, None, None)),
    ] {
        let mut params = params;
        params["id"] = json!(id);
        call(&r, &mut s, tool, params.clone()).unwrap();
        assert_eq!(now(&s), want, "{tool} {params}");
    }
    let before = s.map().unwrap().semantic_hash();
    for bad in [
        json!({"halo_colour":"teal"}),
        json!({"halo_colour":"#20606880"}),
        json!({"halo":"none","halo_colour":"#206068"}),
        json!({"bare":true,"halo_colour":"#206068"}),
    ] {
        let mut bad = bad;
        bad["id"] = json!(id);
        assert!(call(&r, &mut s, "label.restyle", bad.clone()).is_err(), "{bad}");
    }
    assert_eq!(s.map().unwrap().semantic_hash(), before);

    let water = fantasymapcraft_doc::RefId::new("names.water").unwrap();
    let style = |s: &Session| (s.map().unwrap().look().overrides.outline(&water), s.map().unwrap().look().overrides.outline_colour(&water));
    for (params, want) in [
        (json!({"colour":"#206068"}), (None, Some(teal))),
        (json!({"halo":0.1}), (Some(0.1), Some(teal))),
        (json!({"halo":"style"}), (None, Some(teal))),
        (json!({"colour":"style"}), (None, None)),
    ] {
        let mut params = params;
        params["style"] = json!("names.water");
        call(&r, &mut s, "look.outline", params.clone()).unwrap();
        assert_eq!(style(&s), want, "{params}");
    }
    assert!(call(&r, &mut s, "look.outline", json!({"style":"names.water"})).is_err());
    assert_eq!(s.map().unwrap().semantic_hash(), before, "as it was");

    let title = call(&r, &mut s, "finish.title", json!({"text":"Vale"})).unwrap().value["ids"]["object"].as_u64().unwrap();
    for (tool, params) in
        [("label.restyle", json!({"id":title,"weight":"bold"})), ("object.restyle", json!({"ids":[title],"role":"ground","colour":"#f0c896"}))]
    {
        let why = call(&r, &mut s, tool, params).unwrap_err().to_string();
        assert!(why.contains("finish.title"), "{tool}: {why}");
    }
}
