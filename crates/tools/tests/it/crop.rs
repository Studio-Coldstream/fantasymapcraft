//! `map.crop`: what lies outside the map goes, and the page is the same picture, pixel for pixel, in every look there is.

use std::collections::BTreeSet;

use fantasymapcraft_base::{Explain, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_doc::{CoreKind, MapKind, Payload};
use fantasymapcraft_tools::packs::{host_look, host_packs};

use super::*;

struct T {
    r: Registry,
    s: Session,
}

/// Half a side of the page, in map units.
const HALF: f64 = 512.0;

impl T {
    /// A World map of its own packs and look, its page from -[`HALF`] to [`HALF`].
    fn world() -> T {
        let mut t = T {
            r: fantasymapcraft_tools::registry().unwrap(),
            s: Session::new().with_look(host_look(MapKind::World).unwrap()).with_packs(host_packs().unwrap()),
        };
        t.run("map.new", json!({"kind":"world","half_extent_mu":HALF as i64}));
        t
    }

    fn run(&mut self, tool: &str, p: Value) -> Outcome {
        call(&self.r, &mut self.s, tool, p.clone()).unwrap_or_else(|e| panic!("{tool} {p}: {}", e.message().english()))
    }

    /// As the program's own window does it.
    fn window(&mut self, p: Value) -> Result<Outcome, Refusal> {
        self.r.invoke(&mut self.s, "map.crop", p, &Authority::without_files(Caller::Ui), &CancelToken::new(), &NoProgress)
    }

    /// This session's map in a session of its own.
    fn twin(&self) -> T {
        T { r: fantasymapcraft_tools::registry().unwrap(), s: self.s.clone() }
    }

    fn crop(&mut self) -> Outcome {
        self.run("map.crop", json!({}))
    }

    fn ids(&self) -> BTreeSet<ObjectId> {
        self.s.map().unwrap().objects().iter().map(|o| o.id()).collect()
    }

    /// The page and each of its sides nearer by, as pictures.
    fn pictures(&mut self) -> Vec<Vec<u8>> {
        let near = HALF / 4.0;
        let areas = [
            [-HALF, -HALF, HALF, HALF],
            [-HALF, -HALF, HALF, -HALF + near],
            [-HALF, HALF - near, HALF, HALF],
            [-HALF, -HALF, -HALF + near, HALF],
            [HALF - near, -HALF, HALF, HALF],
        ];
        areas
            .map(|[x0, y0, x1, y1]| {
                self.run("render.preview", json!({"area":{"x0":x0,"y0":y0,"x1":x1,"y1":y1},"max_side":1024})).image.unwrap().rgba().to_vec()
            })
            .into()
    }

    /// How much land, lake, realm and colour there is in all, in pages.
    fn spread(&self) -> f64 {
        let of = |o: &fantasymapcraft_doc::Object| match o.payload() {
            Payload::Painted { painted, .. } => painted.outline.to_region().twice_area(),
            Payload::Realm(r) => r.intent.twice_area(),
            Payload::Biome(b) => b.area.twice_area(),
            _ => 0,
        };
        let all: i128 = self.s.map().unwrap().objects().iter().map(|o| of(o)).sum();
        let side = 2.0 * HALF * QUANTA_PER_MU as f64;
        all as f64 / 2.0 / (side * side)
    }
}

/// Every look a World map may have.
fn looks() -> Vec<(String, String)> {
    let packs = host_packs().unwrap();
    let of = |p: &fantasymapcraft_pack::Pack| {
        let id = p.manifest().id.as_str().to_owned();
        p.looks().filter(|l| l.mode == fantasymapcraft_pack::Mode::World).map(|l| (id.clone(), l.id.as_str().to_owned())).collect::<Vec<_>>()
    };
    packs.iter().flat_map(|p| of(p)).collect()
}

fn stroke(mode: &str, scale: f64, roughness: f64, points: &[[f64; 2]]) -> Value {
    let mut samples = Vec::new();
    for w in points.windows(2) {
        for k in 0..20 {
            let at = |i: usize| w[0][i] + (w[1][i] - w[0][i]) * f64::from(k) / 20.0;
            samples.push(json!({"t_ms": 8.0 * samples.len() as f64, "x": at(0), "y": at(1), "scale": scale}));
        }
    }
    json!({"brush":{"id":"land-rocky","version":1},"mode":mode,"roughness":roughness,"input":{"device":"mouse","samples":samples}})
}

/// A map painted without a thought for its edge: land, a lake, colours and a realm that run on far outside, rough coasts, a river and a
/// road that leave the page, forests at its edge, and things that lie outside altogether.
fn careless() -> T {
    let mut t = T::world();
    let square = |x: f64, y: f64, w: f64, h: f64| json!([[x - w, y - h], [x + w, y - h], [x + w * 0.9, y + h], [x - w, y + h * 0.8]]);
    // Straight edges that run from the page's middle to far outside.
    let land = t.run("land.fill_polygon", json!({"rings":[square(100.0, 0.0, 1500.0, 300.0)]})).value["ids"]["object"].as_u64().unwrap();
    for (mode, scale, roughness, path) in [
        ("add", 2.0, 1.0, vec![[-300.0, 250.0], [-900.0, 420.0], [-1700.0, 300.0]]),
        ("remove", 1.0, 2.0, vec![[420.0, -250.0], [600.0, -280.0], [1300.0, -260.0]]),
        ("add", 1.5, 0.5, vec![[200.0, 280.0], [260.0, 900.0], [500.0, 1500.0]]),
    ] {
        let mut p = stroke(mode, scale, roughness, &path);
        p["target"] = json!(land);
        t.run("brush.stroke", p);
    }
    // Wholly outside, painted at a large size.
    let mut p = stroke("add", 6.0, 1.0, &[[-1500.0, -1500.0], [1500.0, -1600.0]]);
    p["new"] = json!({"kind":"region","core":"world.land"});
    t.run("brush.stroke", p);
    t.run("land.outline", json!({"sketch":square(480.0, 60.0, 260.0, 60.0),"band":8,"seed":3,"lake":true}));
    for (colour, x0, x1, y) in [("biome_grass", -200.0, -1500.0, 0.0), ("biome_desert", 300.0, 1400.0, 150.0)] {
        let samples = json!([{"t_ms":0.0,"x":x0,"y":y},{"t_ms":100.0,"x":x1,"y":y}]);
        t.run("biome.paint", json!({"colour":colour,"softness":24.0,"radius":60.0,"device":"synthetic","default_scale":1.0,"samples":samples}));
    }
    t.run("realm.draw", json!({"name":"East","colour":"realm_2","rings":[square(700.0, 0.0, 600.0, 220.0)]}));
    t.run("river.draw", json!({"steps":[[0, 100], [-300, 60], [-1300, 90]],"seed":4}));
    t.run("route.draw", json!({"class":"road","steps":[[0, -120], [500, -140], [1200, -100]]}));
    t.run("route.draw", json!({"class":"road","steps":[[1200, 900], [1900, 1000]]}));
    t.run("scatter.fill", json!({"polygon":[square(-500.0, -150.0, 160.0, 90.0)],"mix":[{"slot":"tree.conifer"}],"seed":3}));
    t.run("scatter.fill", json!({"polygon":[square(-1500.0, 1200.0, 100.0, 90.0)],"mix":[{"slot":"tree.conifer"}],"seed":4,"keep_on_land":false}));
    for (x, y) in [(500, -40), (515, 0), (900, 0), (-900, -900), (0, 1200)] {
        t.run("symbol.place", json!({"slot":"terrain.mountain","x":x,"y":y}));
    }
    t.run("label.add", json!({"text":"Out there","style":"names.default","anchor":{"point":[1500, 0]}}));
    t.run("label.add", json!({"text":"The Eastern Marches","style":"names.default","anchor":{"point":[505, 220]}}));
    t
}

/// The test that matters: in every look the page is the same to the pixel, seen whole and seen close along each side, though much is gone.
#[test]
fn the_page_is_the_same_picture_in_every_look() {
    let mut before = careless();
    let looks = looks();
    assert!(looks.len() >= 3, "{looks:?}");
    let mut after = T { r: fantasymapcraft_tools::registry().unwrap(), s: before.s.clone() };
    let (was, start) = (after.ids(), after.spread());
    let out = after.crop();
    assert!(out.value["gone"].as_u64() >= Some(6) && out.value["trimmed"].as_u64() >= Some(3), "{}", out.value);
    assert!(after.ids().len() < was.len() && after.spread() < start * 0.6, "{} of {start}", after.spread());
    for (pack, look) in &looks {
        for t in [&mut before, &mut after] {
            t.run("look.apply", json!({"pack":pack,"look":look}));
        }
        let (a, b) = (before.pictures(), after.pictures());
        for (k, (a, b)) in a.iter().zip(&b).enumerate() {
            assert!(a == b, "{pack} {look}: picture {k} differs");
        }
    }
    // On worn paper, with a rolled edge, and with a frame the map ends at.
    for (tool, p) in [
        ("paper.set", json!({"pack":"basics","preset":"aged","seed":3})),
        ("paper.roll", json!({"edges":["left","top"],"turns":1.2})),
        ("finish.frame", json!({"inset":60,"outside":"paper"})),
    ] {
        before.run(tool, p.clone());
        after.run(tool, p);
        assert!(before.pictures() == after.pictures(), "{tool}");
    }
}

/// Of an area whose long straight edges cross the page a hair is left along those, to their far ends, as cut they would be drawn otherwise
/// all along: next to nothing of it is left out there, and the page is the same in every look.
#[test]
fn of_long_straight_edges_a_hair_is_left() {
    let mut before = T::world();
    let ring = |w: f64, y: f64, h: f64, tilt: f64| json!([[-w, y - h], [w, y - h + tilt], [w * 0.9, y + h], [-w * 1.1, y + h + tilt]]);
    before.run("land.fill_polygon", json!({"rings":[ring(3000.0, 0.0, 300.0, 40.0)]}));
    before.run("land.outline", json!({"sketch":ring(2500.0, 60.0, 50.0, 10.0),"band":2,"seed":3,"lake":true}));
    before.run(
        "realm.draw",
        json!({"name":"East","colour":"realm_2","rings":[[[-2000.3337, -200.1], [1999.7771, -170.043], [1500.011, 111.7], [-1700.9, 122.31]]]}),
    );
    let mut after = before.twin();
    let out = after.crop();
    assert_eq!(out.value["trimmed"], json!(3), "{}", out.value);
    // Land, lake and realm on the page and its margin take a third over a page.
    assert!(before.spread() > 4.5 && after.spread() < 1.4, "{} then {}", before.spread(), after.spread());
    for (pack, look) in &looks() {
        for t in [&mut before, &mut after] {
            t.run("look.apply", json!({"pack":pack,"look":look}));
        }
        assert!(before.pictures() == after.pictures(), "{pack} {look}");
    }
}

/// It is one undo step, and a second crop has nothing to do.
#[test]
fn a_crop_is_one_step_and_a_second_has_nothing_to_do() {
    let mut t = careless();
    let start = hash(&t.s);
    t.crop();
    let there = hash(&t.s);
    assert_ne!(there, start);
    let again = t.crop();
    assert_eq!((again.value["gone"].as_u64(), again.value["trimmed"].as_u64(), hash(&t.s)), (Some(0), Some(0), there));
    assert!(again.notices.iter().any(|n| n.english() == "Nothing to take away."), "{:?}", again.notices);
    t.run("history.undo", json!({}));
    assert_eq!(hash(&t.s), start);
}

/// The plan the window has worked out beside it does the same without looking again, on that map alone and drawn with the same packs. From
/// anyone else a plan is refused, as it would be done unseen; and no one else is given one.
#[test]
fn a_plan_is_the_windows_own_and_for_that_very_map() {
    let [mut t, mut other] = [1, 2].map(|n| T {
        r: fantasymapcraft_tools::registry().unwrap(),
        s: Session::new().with_nonce([n; 16]).with_look(host_look(MapKind::World).unwrap()).with_packs(host_packs().unwrap()),
    });
    for t in [&mut t, &mut other] {
        t.run("map.new", json!({"kind":"world","half_extent_mu":HALF as i64,"seed":5}));
        t.run("symbol.place", json!({"slot":"terrain.mountain","x":0,"y":0,"seed":1}));
        t.run("symbol.place", json!({"slot":"terrain.mountain","x":2000,"y":0,"seed":1}));
    }
    assert_eq!(hash(&t.s), hash(&other.s));
    let (mut asked, mut agent, mut lacking) = (t.twin(), t.twin(), t.twin());
    let plan = asked.window(json!({})).unwrap().value["plan"].clone();
    assert_eq!(plan["gone"].as_array().unwrap().len(), 1);

    let on_the_page = t.s.map().unwrap().objects().iter().map(|o| o.id().raw()).min().unwrap();
    let mut forged = plan.clone();
    forged["gone"] = json!([on_the_page]);
    for plan in [&plan, &forged] {
        assert!(call(&agent.r, &mut agent.s, "map.crop", json!({"plan":plan})).is_err());
    }
    assert_eq!(hash(&agent.s), hash(&t.s));
    assert!(agent.crop().value["plan"].is_null());

    assert!(other.window(json!({"plan":plan})).is_err(), "another map with the very same on it");
    lacking.s = lacking.s.clone().with_packs(host_packs().unwrap().into_iter().take(1));
    assert!(lacking.window(json!({"plan":plan})).is_err(), "without the packs it was drawn with");
    t.window(json!({"plan":plan})).unwrap();
    assert_eq!(hash(&t.s), hash(&asked.s));
}

/// What stands in for a symbol whose pack is not here says nothing of how large that is: it stays, said why, and so does a name in letters
/// that are not here. With the pack they go.
#[test]
fn what_is_not_here_stays() {
    for hers in [false, true] {
        let mut whole = T { r: fantasymapcraft_tools::registry().unwrap(), s: crate::absent::made(hers) };
        let had = whole.ids();
        whole.run("symbol.place", json!({"slot":"terrain.cactus","seed":1,"x":3000,"y":0}));
        whole.run("symbol.place", json!({"item":"castle.1","pack":"world-parchment","x":3000,"y":500}));
        whole.run("label.add", json!({"text":"Far Harrow","style":"names.region","anchor":{"point":[3000,900]}}));
        let far: BTreeSet<ObjectId> = whole.ids().difference(&had).copied().collect();
        let mut without = T { r: fantasymapcraft_tools::registry().unwrap(), s: crate::absent::on(whole.s.map().unwrap().clone(), None) };
        let out = without.crop();
        let left = far.intersection(&without.ids()).count();
        assert_eq!((left, out.value["left"]["not_here"].as_u64()), if hers { (2, Some(2)) } else { (1, Some(1)) }, "{}", out.value);
        assert!(out.notices.iter().any(|n| n.english().contains("not here")), "{:?}", out.notices);
        whole.crop();
        assert_eq!(far.intersection(&whole.ids()).count(), 0);
    }
}

/// A street whose houses are on a hidden layer stays with them: they would go unseen. Shown, all of it goes.
#[test]
fn a_street_with_hidden_houses_stays() {
    let mut t =
        T { r: fantasymapcraft_tools::registry().unwrap(), s: Session::new().with_look(host_look(MapKind::City).unwrap()).with_packs(host_packs().unwrap()) };
    t.run("map.new", json!({"kind":"city"}));
    let far = t.s.map().unwrap().meta().extent.max().x / QUANTA_PER_MU * 3;
    let street = t.run("route.draw", json!({"class":"street","curve":"straight","steps":[[far, -300], [far, 300]]})).value["ids"]["object"].as_u64().unwrap();
    t.run("houses.row", json!({"street":street,"seed":7}));
    let with = t.ids().len();
    assert!(with > 10);
    let mut shown = t.twin();
    t.run("layer.set_visible", json!({"core":"city.buildings","on":false}));
    let out = t.crop();
    assert_eq!((t.ids().len(), out.value["gone"].as_u64(), out.value["held"].as_u64()), (with, Some(0), Some(1)), "{}", out.value);
    shown.crop();
    assert!(shown.ids().is_empty());
}

/// What is locked or hidden stays, said, and so does what is on the page or at its edge: a mountain a step outside, whose foot may be on
/// the page in another look.
#[test]
fn what_is_locked_hidden_or_near_stays() {
    let mut t = T::world();
    let place = |t: &mut T, x: f64, y: f64| {
        let had = t.ids();
        t.run("symbol.place", json!({"slot":"terrain.mountain","x":x,"y":y}));
        t.ids().difference(&had).next().copied().unwrap()
    };
    let (on, near, far, locked) = (place(&mut t, 0.0, 0.0), place(&mut t, HALF + 1.0, 0.0), place(&mut t, 2000.0, 0.0), place(&mut t, 2000.0, 500.0));
    t.run("object.set_locked", json!({"ids":[locked.raw()],"locked":true}));
    let name = t.run("label.add", json!({"text":"Hidden","style":"names.default","anchor":{"point":[1500, 0]}})).value["ids"]["object"].as_u64().unwrap();
    t.run("layer.set_visible", json!({"core":"world.names","on":false}));
    let out = t.crop();
    let left = t.ids();
    assert!([on, near, locked].iter().all(|id| left.contains(id)) && !left.contains(&far), "{}", out.value);
    assert!(left.contains(&ObjectId::from_raw(name).unwrap()));
    assert_eq!((out.value["gone"].as_u64(), out.value["held"].as_u64()), (Some(1), Some(2)));
    assert!(out.notices.iter().any(|n| n.english().contains("locked or hidden and stay")), "{:?}", out.notices);
}

/// Land round the whole page, which covers it, is trimmed all round; a page that lies in a lake keeps being water; and thousands of
/// symbols outside go at once.
#[test]
fn land_round_the_page_and_thousands_of_symbols() {
    let mut t = T::world();
    let ring = |r: f64| json!([[-r, -r], [r, -r * 0.9], [r, r], [-r * 0.95, r]]);
    t.run("land.fill_polygon", json!({"rings":[ring(4000.0)]}));
    t.run("land.outline", json!({"sketch":ring(1500.0),"band":20,"seed":3,"lake":true}));
    let mut far = T { r: fantasymapcraft_tools::registry().unwrap(), s: t.s.clone() };
    let was = t.pictures();
    let out = t.crop();
    assert_eq!(out.value["trimmed"], json!(2), "{}", out.value);
    assert!(t.spread() < 6.0, "land and lake of over 60 pages: {}", t.spread());
    assert!(t.pictures() == was);

    let many: Vec<Value> = (0..1000).map(|i| json!([900 + (i % 40) * 30, -700 + (i / 40) * 30])).collect();
    for shift in [0, 1500, 3000] {
        let at: Vec<Value> = many.iter().map(|p| json!([p[0].as_i64().unwrap() + shift, p[1]])).collect();
        far.run(
            "symbol.place",
            json!({"slot":"terrain.mountain","x":at[0][0],"y":at[0][1],"more":at[1..].iter().map(|p| json!({"x":p[0],"y":p[1]})).collect::<Vec<_>>()}),
        );
    }
    let had = far.ids().len();
    assert!(had > 3000);
    let out = far.crop();
    assert!(out.value["gone"].as_u64() >= Some(3000), "{}", out.value);
    assert_eq!(far.s.map().unwrap().layer(CoreKind::WorldTerrain).unwrap().nodes.iter().map(|n| n.objects().len()).sum::<usize>(), 0);
}

/// A battle map's rooms are one plan: those wholly outside go with their doors, one that runs on stays whole, and the page is the same.
#[test]
fn a_battle_maps_rooms_outside_go() {
    let mut t =
        T { r: fantasymapcraft_tools::registry().unwrap(), s: Session::new().with_look(host_look(MapKind::Battle).unwrap()).with_packs(host_packs().unwrap()) };
    t.run("map.new", json!({"kind":"battle","half_extent_mu":HALF as i64}));
    let room = |t: &mut T, x: f64, y: f64, w: f64| {
        let out = t.run("battle.room", json!({"corners":[[x, y], [x + w, y], [x + w, y + 256.0], [x, y + 256.0]]}));
        out.value["changes"]["rooms_new"][0].as_u64().unwrap()
    };
    let (on, over) = (room(&mut t, 0.0, 0.0, 256.0), room(&mut t, 256.0, 0.0, 1024.0));
    // Two that share a wall, with a door in it, and one against the room that runs on.
    let out = [room(&mut t, 2048.0, 0.0, 256.0), room(&mut t, 2304.0, 0.0, 256.0)];
    room(&mut t, 1280.0, 0.0, 256.0);
    let shared = t.s.map().unwrap().objects().iter().find_map(|o| match o.payload() {
        Payload::WallPlan(p) => {
            p.walls.iter().find(|w| w.left.is_some() && w.right.is_some() && [w.left, w.right].iter().all(|r| out.contains(&r.unwrap()))).map(|w| w.id)
        }
        _ => None,
    });
    t.run("battle.opening", json!({"wall":shared.unwrap(),"at":128,"width":64,"kind":"door"}));
    t.run("battle.wall", json!({"steps":[[0, 2048], [512, 2048]]}));
    t.run("surface.draw", json!({"kind":"grass","outline":[[-256, -256], [2560, -256], [2560, -512]]}));
    let was = t.pictures();
    let start = hash(&t.s);
    let mut locked = T { r: fantasymapcraft_tools::registry().unwrap(), s: t.s.clone() };
    let out = t.crop();
    let plan = |t: &T| t.s.map().unwrap().objects().iter().find_map(|o| if let Payload::WallPlan(p) = o.payload() { Some(p.clone()) } else { None }).unwrap();
    assert_eq!(plan(&t).rooms.iter().map(|r| r.id).collect::<Vec<_>>(), [on, over], "{}", out.value);
    assert!(plan(&t).openings.is_empty() && plan(&t).walls.iter().all(|w| !w.free));
    assert_eq!((out.value["gone"].as_u64(), out.value["left"]["rooms"].as_u64()), (Some(4), Some(1)));
    assert!(t.pictures() == was);
    t.run("history.undo", json!({}));
    assert_eq!(hash(&t.s), start);

    locked.run("layer.set_locked", json!({"core":"battle.openings","on":true}));
    let out = locked.crop();
    assert!(plan(&locked).rooms.len() == 5 && out.value["held"].as_u64() >= Some(4), "{}", out.value);
}

/// A layer's standing symbols are drawn in the places its list has for them: a town outside that goes takes one with it, and yet the town
/// that lay under its road lies under it after.
#[test]
fn what_lay_under_a_road_lies_under_it_after() {
    let mut t = T::world();
    let town = |t: &mut T, x: f64, y: f64| {
        let had = t.ids();
        t.run("symbol.place", json!({"slot":"settlement.city","core":"world.places","x":x,"y":y,"scale":4}));
        t.ids().difference(&had).next().copied().unwrap()
    };
    let far = town(&mut t, 2000.0, 300.0);
    t.run("route.draw", json!({"class":"road","steps":[[0, -200], [0, 200]],"width":12}));
    let near = town(&mut t, 0.0, 0.0);
    let was = t.pictures();
    let mut plain = T { r: fantasymapcraft_tools::registry().unwrap(), s: t.s.clone() };
    plain.run("object.delete", json!({"ids":[far.raw()]}));
    assert!(plain.pictures() != was, "the town would come to lie over the road");
    let out = t.crop();
    assert!(!t.ids().contains(&far) && t.ids().contains(&near), "{}", out.value);
    assert!(t.pictures() == was);
    let start = hash(&t.s);
    t.run("history.undo", json!({}));
    assert!(t.ids().contains(&far));
    t.run("history.redo", json!({}));
    assert_eq!(hash(&t.s), start);
}

/// A room outside that stands on a wall of one that shows on the page stays where that wall would be drawn otherwise without it, as the grain
/// and joints of timber lie along the whole of a beam; another, by itself, goes all the same.
#[test]
fn only_the_rooms_joined_to_what_shows_stay() {
    let mut t =
        T { r: fantasymapcraft_tools::registry().unwrap(), s: Session::new().with_look(host_look(MapKind::Battle).unwrap()).with_packs(host_packs().unwrap()) };
    t.run("map.new", json!({"kind":"battle","half_extent_mu":HALF as i64}));
    let room = |t: &mut T, [x0, y0, x1, y1]: [i64; 4]| {
        t.run("battle.room", json!({"corners":[[x0, y0], [x1, y0], [x1, y1], [x0, y1]],"material":"timber"})).value["changes"]["rooms_new"][0].as_u64().unwrap()
    };
    let (long, joined, apart) = (room(&mut t, [-1536, 0, 256, 256]), room(&mut t, [-1184, -256, -928, 0]), room(&mut t, [-2304, 0, -2048, 256]));
    let was = t.pictures();
    let mut plain = t.twin();
    plain.run("battle.delete", json!({"room":joined}));
    assert!(plain.pictures() != was, "the long wall is laid otherwise without it");
    let out = t.crop();
    let map = t.s.map().unwrap();
    let rooms: Vec<u64> =
        map.objects().iter().find_map(|o| if let Payload::WallPlan(p) = o.payload() { Some(p.rooms.iter().map(|r| r.id).collect()) } else { None }).unwrap();
    assert!(rooms == [long, joined] && !rooms.contains(&apart), "{rooms:?} {}", out.value);
    assert!(t.pictures() == was);
}

/// A cave that goes on a cell outside the page on both sides, and what else reaches out no farther, stays, and that is said with its number: to
/// say that nothing lies outside would be untrue. What is hidden there, or wholly on the page, is not counted.
#[test]
fn what_reaches_a_little_way_out_is_told_of() {
    let mut t =
        T { r: fantasymapcraft_tools::registry().unwrap(), s: Session::new().with_look(host_look(MapKind::Battle).unwrap()).with_packs(host_packs().unwrap()) };
    t.run("map.new", json!({"kind":"battle","half_extent_mu":HALF as i64}));
    let said = |t: &mut T| {
        let was = hash(&t.s);
        let out = t.crop();
        assert_eq!(hash(&t.s), was, "nothing is changed");
        (out.value["left"]["at_the_edge"].as_u64().unwrap_or(0), out.notices.iter().map(|n| n.english()).collect::<Vec<_>>().join(" "))
    };
    let (n, words) = said(&mut t);
    assert!(n == 0 && words.starts_with("Nothing lies outside the map."), "{n}: {words}");
    t.run("battle.cave", json!({"outline":[[-576, -64], [576, -32], [570, 90], [-570, 64]],"seed":3}));
    let (n, words) = said(&mut t);
    assert!(n == 1 && words.starts_with("Nothing to take away. 1 thing reaches a little way outside the map: it stays"), "{n}: {words}");
    t.run("surface.draw", json!({"kind":"grass","outline":[[400, 200], [560, 200], [560, 300]]}));
    t.run("surface.draw", json!({"kind":"grass","outline":[[200, 200], [300, 200], [300, 300]]}));
    let (n, words) = said(&mut t);
    assert!(n == 2 && words.contains("2 things reach a little way outside"), "{n}: {words}");
    // A room too, which stays seen when the ground is hidden.
    t.run("battle.room", json!({"corners":[[448, -300], [576, -300], [576, -200], [448, -200]]}));
    assert_eq!(said(&mut t).0, 3);
    t.run("layer.set_visible", json!({"core":"battle.ground","on":false}));
    assert_eq!(said(&mut t).0, 1);
}

/// What goes past the edge only as it is drawn counts too: a road whose casing does, its steps on the page, and a wood whose trees do, as one.
#[test]
fn what_is_drawn_past_the_edge_counts_though_it_stands_on_the_page() {
    let mut t = T::world();
    let count = |t: &mut T| t.crop().value["left"]["at_the_edge"].as_u64().unwrap_or(0);
    t.run("route.draw", json!({"class":"road","steps":[[-200, 500], [200, 500]],"width":10}));
    assert_eq!(count(&mut t), 0);
    t.run("route.draw", json!({"class":"road","steps":[[-200, HALF - 2.0], [200, HALF - 2.0]],"width":10}));
    assert_eq!(count(&mut t), 1);
    t.run(
        "scatter.fill",
        json!({"polygon":[[[440, -200], [511, -200], [511, 200], [440, 200]]],"mix":[{"slot":"tree.conifer"}],"seed":3,"size":[4, 4],"keep_on_land":false}),
    );
    let trees = t.s.map().unwrap().objects().iter().filter(|o| matches!(o.payload(), Payload::Instance { .. })).count();
    assert!(trees > 3, "{trees}");
    assert_eq!(count(&mut t), 2);
}

/// Hidden things that reach out are told of as hidden, never as seen, and where there are none but those it is not said that nothing is
/// there. A freestanding wall is hidden with the walls, whatever the floors are.
#[test]
fn hidden_things_at_the_edge_are_told_of_as_hidden() {
    let mut t =
        T { r: fantasymapcraft_tools::registry().unwrap(), s: Session::new().with_look(host_look(MapKind::Battle).unwrap()).with_packs(host_packs().unwrap()) };
    t.run("map.new", json!({"kind":"battle","half_extent_mu":HALF as i64}));
    let told = |t: &mut T| {
        let out = t.crop();
        let n = |k: &str| out.value["left"][k].as_u64().unwrap_or(0);
        ([n("at_the_edge"), n("hidden_at_the_edge")], out.notices.iter().map(|n| n.english()).collect::<Vec<_>>().join(" "))
    };
    t.run("surface.draw", json!({"kind":"grass","outline":[[400, 200], [560, 200], [560, 300]]}));
    assert_eq!(told(&mut t).0, [1, 0]);
    t.run("layer.set_visible", json!({"core":"battle.ground","on":false}));
    let (n, words) = told(&mut t);
    assert!(n == [0, 1] && words.contains("1 hidden thing reaches a little way outside the map") && !words.contains("Nothing lies outside"), "{n:?} {words}");
    t.run("battle.wall", json!({"steps":[[448, 0], [576, 0]]}));
    assert_eq!(told(&mut t).0, [1, 1]);
    t.run("layer.set_visible", json!({"core":"battle.walls","on":false}));
    assert_eq!(told(&mut t).0, [0, 2], "the floors are shown still");
    t.run("battle.room", json!({"corners":[[448, -300], [576, -300], [576, -200], [448, -200]]}));
    assert_eq!(told(&mut t).0, [1, 2], "its floor is seen");
}

/// A layer at 0 %, or in a group at 0 %, is hidden too, and what goes past the edge there only as it is drawn is counted as if it were shown.
#[test]
fn what_is_seen_through_wholly_is_told_of_as_hidden() {
    let mut t = T::world();
    let road = t.run("route.draw", json!({"class":"road","steps":[[-200, HALF - 2.0], [200, HALF - 2.0]],"width":10})).value["ids"]["object"].clone();
    let told = |t: &mut T| {
        let left = t.crop().value["left"].clone();
        ["at_the_edge", "hidden_at_the_edge"].map(|k| left[k].as_u64().unwrap_or(0))
    };
    assert_eq!(told(&mut t), [1, 0]);
    t.run("layer.group", json!({"ids":[road],"name":"Roads"}));
    let nodes: Vec<u64> = t.s.map().unwrap().layer(CoreKind::WorldPlaces).unwrap().nodes.iter().map(|n| n.id.0.raw()).collect();
    let inner = t.s.map().unwrap().layer(CoreKind::WorldPlaces).unwrap().nodes.iter().find(|n| !n.objects().is_empty()).unwrap();
    let (layer, group) = (inner.id.0.raw(), inner.parent.unwrap().0.raw());
    assert!(nodes.contains(&group));
    for node in [layer, group] {
        t.run("layer.set_opacity", json!({"layer":node,"opacity":0}));
        assert_eq!(told(&mut t), [0, 1]);
        t.run("layer.set_locked", json!({"core":"world.places","on":true}));
        assert_eq!(told(&mut t), [0, 1], "locked too");
        t.run("layer.set_locked", json!({"core":"world.places","on":false}));
        t.run("layer.set_opacity", json!({"layer":node,"opacity":100}));
        assert_eq!(told(&mut t), [1, 0]);
    }
}
