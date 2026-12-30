//! Ranges of mountains filled in where a map leaves room for them: between its roads, its rivers, its villages and their names; why a fill is
//! empty; which edits have it arranged again; and what a fill of before keeps of its way.
use super::*;
use fantasymapcraft_base::{Explain, ObjectId};
use fantasymapcraft_doc::object::FILL_BY_OUTLINE;
use fantasymapcraft_doc::{Bookkeeping, FillArea, MapKind, ObjectContent, Payload};
use fantasymapcraft_tools::packs::{host_look, host_packs};

struct T {
    r: Registry,
    s: Session,
}

impl T {
    fn new() -> T {
        let world = Session::new().with_look(host_look(MapKind::World).unwrap()).with_packs(host_packs().unwrap());
        let mut t = T { r: fantasymapcraft_tools::registry().unwrap(), s: world };
        t.run("map.new", json!({"kind": "world", "seed": 4}));
        t.run("land.fill_polygon", json!({"rings": [[[-1024, -1024], [1024, -1024], [1024, 1024], [-1024, 1024]]]}));
        t
    }

    fn out(&mut self, tool: &str, p: Value) -> Outcome {
        call(&self.r, &mut self.s, tool, p.clone()).unwrap_or_else(|e| panic!("{tool} {p}: {}", e.message().english()))
    }

    fn run(&mut self, tool: &str, p: Value) -> Value {
        self.out(tool, p).value
    }

    fn id(&mut self, tool: &str, p: Value) -> u64 {
        self.run(tool, p)["ids"]["object"].as_u64().unwrap()
    }

    fn area(&self, fill: u64) -> FillArea {
        let Payload::FillArea(area) = self.s.map().unwrap().object(ObjectId::from_raw(fill).unwrap()).unwrap().payload() else { panic!("a fill") };
        area.clone()
    }

    /// The symbols of `fill`, where they stand.
    fn stand(&self, fill: u64) -> Vec<(u64, i32, i32)> {
        let of = ObjectId::from_raw(fill).unwrap();
        let one = |o: &fantasymapcraft_doc::Object| match o.payload() {
            Payload::Instance { xform, area: Some((f, _)), .. } if *f == of => Some((o.id().raw(), xform.x as i32, xform.y as i32)),
            _ => None,
        };
        let mut all: Vec<_> = self.s.map().unwrap().objects().iter().filter_map(|o| one(o)).collect();
        all.sort_unstable();
        all
    }

    /// This, its fill as one placed before symbols kept off by their outlines.
    fn of_before(self, fill: u64) -> T {
        let id = ObjectId::from_raw(fill).unwrap();
        let map = self.s.map().unwrap();
        let old = ObjectContent {
            payload: Payload::FillArea(FillArea { recipe_version: 1, settled: None, ..self.area(fill) }),
            ..map.object(id).unwrap().content().clone()
        };
        let map = map.with_object(id, old, &mut Bookkeeping::default()).unwrap();
        let s = Session::with_map(map, None).unwrap().with_look(host_look(MapKind::World).unwrap()).with_packs(host_packs().unwrap());
        T { r: self.r, s }
    }
}

const MIX: &str = "terrain.mountain.low.hatched.short";

fn range(area: &Value) -> Value {
    json!({"mix": [{"slot": MIX}], "polygon": [area], "seed": 7})
}

/// A vale as an agent found it: a river across it with three streams, trails and footpaths, villages with their names.
fn vale() -> T {
    let mut t = T::new();
    let river = json!([
        [974, -576],
        [887, -402],
        [727, -285],
        [594, -147],
        [492, 27],
        [338, 168],
        [141, 194],
        [-69, 116],
        [-279, 118],
        [-449, 235],
        [-721, 307],
        [-923, 362]
    ]);
    let river = t.id("river.draw", json!({"steps": river, "seed": 3, "preset": {"mouth_width": 14, "amplitude": 2, "wavelength": 16}}));
    for steps in [
        json!([[-55, -28], [5, 0], [10, 45], [-20, 92], [-62, 114]]),
        json!([[890, -42], [720, -15], [555, 15], [472, 54]]),
        json!([[212, -126], [253, -55], [266, -11], [198, 51], [105, 142], [97, 161]]),
    ] {
        t.run(
            "river.draw",
            json!({"steps": steps, "seed": 5, "preset": {"mouth_width": 10, "amplitude": 2, "wavelength": 16}, "ends": {"last": {"joins": river}}}),
        );
    }
    for steps in [
        json!([[-1019, -378], [-874, -392], [-661, -470], [-473, -454], [-310, -366], [-211, -429], [41, -470], [149, -481], [322, -394], [466, -378]]),
        json!([[565, -585], [490, -440], [462, -330], [492, -225], [430, -95], [285, 2], [262, 34]]),
        json!([[-868, -391], [-904, -300], [-820, -194], [-630, -105]]),
        json!([[-325, 443], [-310, 350], [-255, 275], [-160, 245], [28, 278]]),
        json!([[408, 303], [395, 390], [412, 453], [600, 484], [683, 400], [812, 445], [866, 552]]),
        json!([[1040, -300], [915, -175], [830, -20], [862, 200], [895, 420], [855, 585]]),
        json!([[-235, 452], [-110, 402], [0, 448], [160, 478], [330, 452], [385, 395], [350, 305], [403, 282], [515, 285], [402, 194]]),
        json!([[612, -82], [750, -125], [900, -140]]),
        json!([[628, -64], [668, 8], [540, 101]]),
        json!([[285, 2], [200, 15], [70, 85], [22, 10], [45, -72], [-44, -122]]),
        json!([[-298, -374], [-270, -250], [-200, -200], [-60, -215], [-110, -298]]),
        json!([[312, -530], [265, -495], [288, -412]]),
    ] {
        t.run("route.draw", json!({"class": "trail", "steps": steps}));
    }
    for (slot, x, y, name) in [
        ("settlement.village.loose", 384, -325, "Stone End"),
        ("settlement.hamlet.loose", -140, -441, "Cove"),
        ("settlement.hamlet.loose", -350, 27, "Field"),
        ("settlement.village.loose", 292, 74, "Fair"),
        ("settlement.village.loose", 664, -42, "Pit"),
        ("settlement.hamlet.loose", -262, 216, "Mill"),
        ("settlement.village.loose", 56, 304, "Glade"),
        ("settlement.town.loose", 508, 528, "Bridge"),
    ] {
        t.run("symbol.place", json!({"core": "world.places", "slot": slot, "x": x, "y": y, "scale": 0.8}));
        t.run("label.add", json!({"text": name, "style": "names.small", "size": 17, "anchor": {"point": [x, y + 16]}}));
    }
    t
}

/// The fifteen ranges the agent asked for.
fn fifteen() -> Vec<Value> {
    let Value::Array(all) = json!([
        [[-680, -535], [-280, -530], [-190, -540], [-200, -505], [-300, -475], [-480, -485], [-640, -500]],
        [[-160, -340], [-90, -360], [40, -375], [90, -345], [125, -285], [60, -265], [0, -290], [-60, -300], [-90, -315]],
        [[140, -395], [230, -370], [260, -335], [200, -335], [150, -365]],
        [[-330, -160], [-250, -170], [-150, -180], [-30, -185], [60, -165], [110, -130], [60, -120], [-60, -130], [-150, -115], [-230, -90], [-335, -90]],
        [[-330, 15], [-250, -8], [-180, -5], [-75, -15], [-65, 15], [-120, 50], [-200, 52], [-300, 50]],
        [[25, -25], [110, -50], [160, -65], [230, -35], [250, -5], [180, 18], [130, 28], [60, 20], [35, 5]],
        [
            [560, -425],
            [640, -445],
            [700, -425],
            [800, -385],
            [820, -365],
            [740, -335],
            [700, -295],
            [690, -265],
            [600, -245],
            [540, -232],
            [525, -270],
            [555, -310],
            [535, -350]
        ],
        [[750, -285], [850, -315], [920, -330], [980, -385], [1010, -370], [1005, -300], [920, -250], [820, -250], [720, -220], [715, -245]],
        [[325, -540], [450, -545], [450, -500], [430, -475], [380, -480], [330, -500]],
        [
            [460, 150],
            [550, 125],
            [590, 112],
            [700, 88],
            [780, 85],
            [830, 130],
            [845, 170],
            [845, 210],
            [835, 250],
            [835, 292],
            [680, 312],
            [565, 312],
            [555, 250],
            [560, 215],
            [490, 190]
        ],
        [[915, -5], [990, -70], [1040, -70], [1040, 265], [955, 252], [925, 180], [900, 90], [905, 50]],
        [[260, 250], [330, 220], [430, 218], [500, 255], [440, 266], [340, 268], [270, 262]],
        [[-280, 340], [-220, 312], [-170, 312], [-110, 335], [-120, 365], [-150, 392], [-210, 390], [-250, 365]],
        [[65, 440], [130, 405], [200, 378], [270, 378], [340, 395], [355, 410], [250, 442], [200, 455], [80, 464]],
        [[410, 365], [480, 340], [550, 365], [575, 388], [530, 435], [425, 430], [430, 390]],
    ]) else {
        unreachable!()
    };
    all
}

/// Every range that an agent asked for with nothing said but its area has mountains, though a road, a river or a village lies at the edge of most
/// of them, and nearly as many as with nothing in their way; a fill placed the way of before leaves most of them empty.
#[test]
fn a_range_between_roads_and_rivers_has_its_mountains() {
    let mut t = vale();
    let mut empty = 0;
    for area in fifteen() {
        let fill = t.run("scatter.fill", range(&area))["fill"].as_u64().unwrap();
        assert_eq!(t.area(fill).recipe_version, FILL_BY_OUTLINE);
        let stand = t.stand(fill).len();
        assert!(stand >= 2, "{area}: {stand}");
        // The same fill as it was made before.
        let mut old = T { r: fantasymapcraft_tools::registry().unwrap(), s: t.s.clone() }.of_before(fill);
        old.run("scatter.rederive", json!({ "fill": fill }));
        empty += usize::from(old.stand(fill).is_empty());
        t.run("object.delete", json!({ "ids": [fill] }));
    }
    assert!(empty >= 8, "{empty} were empty before");
}

/// A fill that places nothing says so first, then what keeps symbols off, that in the way of most places before the rest, with how many of how
/// many; its preview says the same. With more room it says nothing of the kind.
#[test]
fn an_empty_fill_says_what_keeps_its_symbols_off() {
    let mut t = T::new();
    t.run("river.draw", json!({"steps": [[-400, 0], [400, 0]], "seed": 3, "preset": {"mouth_width": 20, "amplitude": 1, "wavelength": 40}}));
    t.run("route.draw", json!({"class": "road", "steps": [[-400, 52], [400, 52]]}));
    let ask = range(&json!([[-200, 20], [200, 20], [200, 90], [-200, 90]]));
    let shown = t.out("scatter.preview", json!({ "fill": ask }));
    let out = t.out("scatter.fill", json!({"mix": ask["mix"], "polygon": ask["polygon"], "seed": 7}));
    assert_eq!(out.value["placed"], json!(0));
    let said: Vec<String> = out.notices.iter().map(|n| n.english()).collect();
    assert_eq!(said[0], "No symbol was placed.", "{said:?}");
    let kept: Vec<(&str, u64)> =
        out.value["report"]["kept_off"].as_array().unwrap().iter().map(|k| (k["by"].as_str().unwrap(), k["places"].as_u64().unwrap())).collect();
    let tried = out.value["report"]["tried"].as_u64().unwrap();
    assert!(kept.iter().any(|(by, _)| *by == "roads") && kept.iter().any(|(by, _)| *by == "water") && kept.len() == 2, "{kept:?}");
    assert!(kept.is_sorted_by_key(|(_, n)| std::cmp::Reverse(*n)) && kept.iter().all(|(_, n)| *n <= tried) && kept.iter().map(|k| k.1).sum::<u64>() >= tried);
    let first = if kept[0].0 == "water" { "rivers and lakes" } else { "too near roads" };
    assert!(said[1].starts_with(&format!("{} of the {tried} places", kept[0].1)) && said[1].contains(first), "{said:?}");
    assert!(kept.iter().map(|k| k.1).sum::<u64>() == tried || said.iter().any(|s| s.contains("counted for more than one")), "{said:?}");
    assert!(shown.notices.iter().map(|n| n.english()).any(|n| n == said[1]), "the preview says so too");
    let out = t.out("scatter.fill", range(&json!([[-300, -400], [300, -400], [300, -200], [-300, -200]])));
    assert!(out.value["report"].get("kept_off").is_none() && !out.notices.iter().any(|n| n.english().contains("symbol")), "{}", out.value);
}

/// A fill of before is arranged as it was by what changes beside it, and keeps its way; placed anew by another seed, it has the new one.
#[test]
fn a_fill_of_before_keeps_its_way_until_it_is_shuffled() {
    let mut t = T::new();
    let area = json!([[-300, -200], [300, -200], [300, 200], [-300, 200]]);
    let fill = t.run("scatter.fill", range(&area))["fill"].as_u64().unwrap();
    let mut t = t.of_before(fill);
    t.run("scatter.rederive", json!({ "fill": fill }));
    let stood = t.stand(fill);
    let road = t.out("route.draw", json!({"class": "road", "steps": [[-400, 190], [400, 190]]}));
    assert!(road.value["adapted"][0]["fill"] == json!(fill), "{}", road.value);
    let after = t.stand(fill);
    assert_eq!(t.area(fill).recipe_version, 1);
    assert!(stood.iter().filter(|s| s.2 < -20 * 1024).all(|s| after.contains(s)) && after != stood);
    t.run("scatter.update", json!({"fill": fill, "seed": 99}));
    assert_eq!(t.area(fill).recipe_version, FILL_BY_OUTLINE);
    assert!(t.stand(fill).len() > after.len(), "nearer the road above and below it");
}

/// What changes far from a fill, or changes no ground, asks nothing of it: a name moved elsewhere, a road that goes round it, a road's bridges
/// or colours, a landmark painted. One that comes to it has it arranged again.
#[test]
fn only_what_changes_beside_a_fill_has_it_arranged_again() {
    let mut t = T::new();
    let fill = t.run("scatter.fill", range(&json!([[-200, -100], [200, -100], [200, 100], [-200, 100]])))["fill"].as_u64().unwrap();
    let round = t.id("route.draw", json!({"class": "road", "steps": [[-700, -700], [700, -700], [700, 700], [-700, 700]]}));
    let near = t.id("route.draw", json!({"class": "road", "steps": [[-400, 80], [400, 80]]}));
    let name = t.id("label.add", json!({"text": "Far", "style": "names.default", "anchor": {"point": [600, 600]}}));
    let tower = t.id("symbol.place", json!({"slot": "landmark.tower", "core": "world.places", "x": 150, "y": -20}));
    let stood = t.stand(fill);
    let said = |out: &Outcome| out.notices.iter().map(|n| n.english()).collect::<String>();
    for (tool, p) in [
        ("label.move", json!({"id": name, "anchor": {"point": [500, 620]}})),
        ("object.move", json!({"ids": [round], "offset": [-20, 0]})),
        ("route.restyle", json!({"ids": [near], "bridges": 2})),
        ("object.rename", json!({"id": near, "name": "Low road"})),
    ] {
        let out = t.out(tool, p);
        assert!(out.value.get("adapted").is_none() && out.value.get("not_adapted").is_none() && !said(&out).contains("ill"), "{tool}: {}", out.value);
        assert_eq!(t.stand(fill), stood, "{tool}");
    }
    let out = t.run("object.move", json!({"ids": [tower], "offset": [-150, 0]}));
    assert_eq!(out["adapted"][0]["fill"], json!(fill), "{out}");
    // A symbol of it says whose it is.
    let (symbol, x, y) = t.stand(fill)[0];
    let own = t.run("object.describe", json!({ "id": symbol }));
    let at = t.run("object.at", json!({"x": f64::from(x) / 1024.0, "y": f64::from(y) / 1024.0, "tolerance_mu": 1}));
    let there = at["objects"].as_array().unwrap().iter().find(|o| o["id"] == json!(symbol)).unwrap();
    assert!(own["fill"]["id"] == json!(fill) && own["fill"]["name"].is_string() && there["fill"] == own["fill"], "{own}");
    assert!(t.run("object.describe", json!({ "id": tower })).get("fill").is_none());
}
