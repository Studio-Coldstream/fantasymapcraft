//! Unmodified OFL faces from the pinned craft-fonts dev input; no build option is needed.
use super::*;
use fantasymapcraft_derive::Fonts;
use fantasymapcraft_doc::{Align, Label, LabelAnchor, LabelOverrides, RefId};

pub(super) fn faces() -> &'static Fonts {
    static FONTS: std::sync::OnceLock<Fonts> = std::sync::OnceLock::new();
    FONTS.get_or_init(|| {
        let mut fonts = Fonts::new();
        for family in ["Source Serif 4", "Noto Sans Hebrew", "Noto Sans Arabic", "Noto Sans Devanagari"] {
            let face = craft_fonts::LATIN_FONTS.iter().chain(craft_fonts::FONTS).find(|f| f.family == family && f.style == "Regular").unwrap();
            let version = fantasymapcraft_pack::ItemId::new(format!("sha256.{}", &face.sha256[..32])).unwrap();
            fonts.add_static(&format!("{family} Regular"), version, craft_fonts::embedded(face).unwrap()).unwrap();
        }
        fonts
    })
}

#[test]
fn host_faces_draw_labels_and_no_faces_report_only_labels() {
    let mut bk = Bookkeeping::default();
    let map = new_map(MapKind::World, &mut bk);
    let label = Label {
        text: "Ashford".into(),
        style: RefId::new("names.default").unwrap(),
        anchor: LabelAnchor::Point(GridPoint::new(0, 0)),
        align: Align::Centre,
        overrides: LabelOverrides::default(),
        leader: None,
    };
    let (map, _) = add(&map, CoreKind::WorldNames, ObjectContent::new("Name", Payload::Label(label)), &mut bk);
    let look = fantasymapcraft_engine::looks::development(MapKind::World).unwrap();
    let mut session = Session::with_map(map, Some(look)).unwrap().with_packs([fantasymapcraft_engine::looks::development_pack().unwrap()]);
    let registry = Registry::with_all_tools().unwrap();
    let authority = Authority::without_files(Caller::Cli);
    let cancel = CancelToken::new();
    let preview = |s: &mut Session| registry.invoke(s, "render.preview", serde_json::json!({"max_side":128}), &authority, &cancel, &NoProgress).unwrap();
    let missing = preview(&mut session);
    assert!(missing.notices.iter().any(|n| n.english().contains("fonts for labels are not available")), "{:?}", missing.notices);
    let before = missing.image.unwrap();
    session = session.with_fonts(faces());
    let drawn = preview(&mut session);
    assert!(drawn.notices.iter().all(|n| !n.english().contains("label")), "{:?}", drawn.notices);
    assert_ne!(before.rgba(), drawn.image.unwrap().rgba(), "host faces must change actual label pixels");
}
