//! Exports allocate no more than they were admitted for (§3.3): every allocation of a real export
//! is counted, by a counting global allocator, and its peak compared with the figure admission
//! granted (`memory.admitted` in the result: the display list and scene bound from the map, and
//! the drawing planned from the scene, `render::memory`).
//!
//! Each case is a test that runs itself again, alone, in a process of its own (`run_test_alone`),
//! so peaks of other cases cannot hide its own. In that child, the export runs twice: first to learn the
//! figure admitted and measure the peak, then again under a hard limit of exactly that figure
//! above what was allocated before it (an allocation past it fails, and the process aborts).
//!
//! A binary of its own, not a module of `tests/it` (AGENTS.md rule 30): a global allocator counts
//! every allocation of its process, so it must not run beside other tests.
//!
//! Also here, beside the ledger's other measures: E12 (plan P1b §1, §5), history's retained memory
//! per step against §5's model, with the harness of `m0` that `examples/undo_memory.rs` shares.

mod m0;
mod pdf;

use std::io::Write;
use std::sync::Arc;

use cap::Cap;
use fantasymapcraft_base::io::{
    Access, Authority as Files, AuthorityKind, DirCap, Entry, IoRefusal, Name, PathRequest, RefusalKind, ReplaceTarget, Sink, Source, TempName,
};
use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_doc::{Bookkeeping, Map, MapKind, MapMeta};
use fantasymapcraft_engine::{Authority, Caller, Registry, Session};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_pack::{PackLimits, read_look};
use serde_json::{Value, json};

#[global_allocator]
static ALLOC: Cap<std::alloc::System> = Cap::new(std::alloc::System, usize::MAX);

const LOOK: &str = r##"
id = "plain"
name = "Plain"
mode = "world"

[styles."world.paper"]
fill = "#f0e6d0"

[styles."world.land"]
fill = "#d8c49a"
"##;

/// A folder that keeps nothing: writes are counted out of the measure, as a file on disk would be.
struct Discard;

struct Nothing;

impl Sink for Nothing {
    fn write_all(&mut self, _: &[u8]) -> Result<(), IoRefusal> {
        Ok(())
    }
    fn sync_data(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }
    fn sync_all(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }
}

impl DirCap for Discard {
    fn list(&self) -> Result<Vec<Entry>, IoRefusal> {
        Ok(Vec::new())
    }
    fn open_read(&self, name: &Name) -> Result<Box<dyn Source>, IoRefusal> {
        Err(IoRefusal::new(RefusalKind::NotFound, name.as_str()))
    }
    fn create_new(&self, _: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        Ok(Box::new(Nothing))
    }
    fn create_temporary(&self, _: &TempName) -> Result<Box<dyn Sink>, IoRefusal> {
        Ok(Box::new(Nothing))
    }
    fn admit(&self, _: &TempName, _: &Name) -> Access {
        Access::AsBefore
    }
    fn open_append(&self, _: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        Ok(Box::new(Nothing))
    }
    fn replace(&self, _: &Name, _: &Name) -> Result<(), IoRefusal> {
        Ok(())
    }
    fn publish_new(&self, _: &Name, _: &Name) -> Result<bool, IoRefusal> {
        Ok(true)
    }
    fn remove(&self, _: &Name) -> Result<(), IoRefusal> {
        Ok(())
    }
    fn sync(&self) -> Result<(), IoRefusal> {
        Ok(())
    }
}

impl Files for Discard {
    fn describe(&self) -> AuthorityKind {
        AuthorityKind::User
    }
    fn open_read(&self, req: &PathRequest) -> Result<Box<dyn Source>, IoRefusal> {
        Err(IoRefusal::new(RefusalKind::NotFound, req.as_str()))
    }
    fn replace_target(&self, req: &PathRequest) -> Result<ReplaceTarget, IoRefusal> {
        Ok(ReplaceTarget { dir: Box::new(Discard), name: Name::new(req.as_str())? })
    }
}

fn session() -> Session {
    let mut bk = Bookkeeping::default();
    let half = 1i64 << 20;
    let meta = MapMeta {
        id: fantasymapcraft_base::MapId::from_bytes([3; 16]),
        kind: MapKind::World,
        title: "memory".into(),
        extent: GridRect::new(GridPoint::new(-half, -half), GridPoint::new(half, half)),
        seed: fantasymapcraft_base::Seed(1),
        grid: None,
        min_feature_mu: 0.5,
        limits: fantasymapcraft_base::Limits::default(),
    };
    let map = Map::new(meta, &mut bk).unwrap();
    Session::with_map(map, Some(read_look(LOOK.as_bytes(), &PackLimits::default()).unwrap())).unwrap()
}

fn fill(r: &Registry, s: &mut Session, ring: Vec<[f64; 2]>) {
    let params = json!({ "rings": [ring] });
    r.invoke(s, "land.fill_polygon", params, &Authority::without_files(Caller::Cli), &CancelToken::new(), &NoProgress).unwrap();
}

/// The map of each case.
fn build(case: &str) -> Session {
    let r = Registry::with_all_tools().unwrap();
    let mut s = session();
    match case {
        // Tall teeth: many vertical edges, each across every band of the image.
        "comb" => {
            for row in 0..2 {
                let (y0, y1) = (-1000.0 + 1000.0 * f64::from(row), 900.0 * f64::from(row) - 50.0 + 50.0 * f64::from(1 - row));
                let mut ring = vec![[-1000.0, y0 - 10.0]];
                for k in 0..450 {
                    let x = -1000.0 + 4.4 * f64::from(k);
                    ring.extend([[x, y0], [x, y1], [x + 2.2, y1], [x + 2.2, y0]]);
                }
                ring.push([-1000.0 + 4.4 * 450.0, y0 - 10.0]);
                fill(&r, &mut s, ring);
            }
        }
        // Large shapes over each other: every pixel covered many times.
        "dense" => {
            for k in 0..60 {
                let d = f64::from(k) * 15.0;
                fill(&r, &mut s, vec![[-1000.0 + d, -1000.0], [1000.0, -1000.0 + d], [1000.0 - d, 1000.0], [-1000.0, 1000.0 - d]]);
            }
        }
        // Many small objects.
        "small" => {
            for k in 0..900 {
                let (x, y) = (-990.0 + 66.0 * f64::from(k % 30), -990.0 + 66.0 * f64::from(k / 30));
                fill(&r, &mut s, vec![[x, y], [x + 40.0, y], [x + 40.0, y + 40.0], [x, y + 40.0]]);
            }
        }
        "instances" => return instance_map(),
        // A land square on aged paper rolled at the top and bottom (D239 RP2d): the whole map's PNG
        // is drawn rolled, from the sheet, its rolls and their mesh.
        "rolled" | "rolled beside" => {
            fill(&r, &mut s, vec![[-500.0, -500.0], [500.0, -500.0], [500.0, 500.0], [-500.0, 500.0]]);
            return papered_session(&s, Some(case == "rolled beside"));
        }
        // The same paper, lying flat: its sheet and marks are in the display list.
        "papered" => {
            fill(&r, &mut s, vec![[-500.0, -500.0], [500.0, -500.0], [500.0, 500.0], [-500.0, 500.0]]);
            return papered_session(&s, None);
        }
        other => panic!("no case {other}"),
    }
    s
}

/// `s`'s map on aged paper with every mark there is, flat, or rolled with the whole map beside the rolls or running into them, in a
/// session of its own.
fn papered_session(s: &Session, whole: Option<bool>) -> Session {
    use fantasymapcraft_doc::{Folds, PackItemRef, PaperParams, PaperSheet, RefId, RollEdges, RollSurface};
    let id = |v: &str| RefId::new(v).unwrap();
    let paper = PaperSheet {
        id: fantasymapcraft_base::ObjectId::from_raw(900_000).unwrap(),
        preset: PackItemRef { pack: id("memory"), id: id("rolled") },
        recipe_version: 9,
        params: PaperParams {
            age: 0.6,
            edge_jaggedness: 0.5,
            edge_wear: 0.5,
            tint: 0.4,
            stains: 0.6,
            foxing: 0.5,
            burn: 0.3,
            folds: Folds { cols: 2, rows: 1 },
            grain: 0.6,
        },
        seed: fantasymapcraft_base::Seed(7),
        surface: whole.map(|whole_map| RollSurface {
            turns: 1.2,
            looseness: 0.4,
            taper: 0.2,
            skew: 0.3,
            waviness: 0.3,
            edges: RollEdges { top: true, bottom: true, left: false, right: false },
            corner_curl: 0.0,
            end_flare: [0.4, 0.4],
            seed: fantasymapcraft_base::Seed(7),
            whole_map,
        }),
    };
    let map = s.map().unwrap().with_paper(Some(paper)).unwrap();
    Session::with_map(map, Some(read_look(LOOK.as_bytes(), &PackLimits::default()).unwrap())).unwrap()
}

/// Our own stored scatter fixture: a frozen fill and 10,000 placed, resolved symbols.
/// Constructed directly because scatter commands live above engine in the tools crate.
fn instance_map() -> Session {
    use fantasymapcraft_doc::{CoreKind, FillArea, MixItem, ObjectContent, Payload, PlacementOverrides, RefId, SlotKey, SymbolChoice, Xform};
    use fantasymapcraft_geom::{MultiPolygon, Polygon, Ring};
    let manifest = r#"format = 1
id = "memory-symbols"
version = 1
name = "Memory symbols"
licence = "CC0-1.0"
modes = ["world"]
"#;
    let symbol = r#"id = "peak"
mode = "world"
slot = "terrain.peak"
weight = 1
view = "oblique"
size = [4096, 4096]
anchor = [2048, 4096]
default_size = 8192
footprint = { outer = [[0, 0], [0, 4096], [4096, 4096], [4096, 0]] }
[[parts]]
role = "ground"
kind = "fill"
fill = [{ outer = [[0, 4096], [4096, 4096], [2048, 0]] }]
"#;
    let palette = r##"id = "memory"
name = "Memory"
mode = "world"
[roles]
ground = "#dcc8a0"
[print]
ground = { grey = 200 }
"##;
    let pack = fantasymapcraft_pack::Pack::load(
        &[("pack.toml", manifest.as_bytes()), ("symbols/peak.toml", symbol.as_bytes()), ("palettes/memory.toml", palette.as_bytes())],
        &PackLimits::default(),
    )
    .unwrap();
    let s = session();
    let mut map = s.map().unwrap().clone();
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
    let choice = SymbolChoice::Slot { slot: RefId::new("terrain.peak").unwrap(), variant_seed: fantasymapcraft_base::Seed(1) };
    let shape = MultiPolygon::new([Polygon::new(
        Ring::new(
            [
                GridPoint::new(-1_000_000, -1_000_000),
                GridPoint::new(1_000_000, -1_000_000),
                GridPoint::new(1_000_000, 1_000_000),
                GridPoint::new(-1_000_000, 1_000_000),
            ],
            &map.meta().limits,
        )
        .unwrap(),
        [],
    )]);
    let area = FillArea {
        shape,
        mix: vec![MixItem { symbol: choice.clone(), weight: 1, style: Default::default() }],
        spacing_mu: 19.0,
        density: 1.0,
        size: [65536, 65536],
        rotation: [0, 0],
        flip: false,
        edge_falloff: 0.0,
        keep_on_land: false,
        seed: fantasymapcraft_base::Seed(1),
        recipe_version: 1,
        sources: vec![],
        adapts: false,
        hidden: false,
        roads: None,
        water: None,
        bank_mu: None,
        off_places: false,
        settled: None,
    };
    area.validate().unwrap();
    let (next, fill) = map.with_new_object(CoreKind::WorldTerrain, None, ObjectContent::new("Scatter", Payload::FillArea(area)), &mut bk).unwrap();
    map = next;
    for y in 0..100 {
        for x in 0..100 {
            let payload = Payload::Instance {
                choice: choice.clone(),
                xform: Xform::at(GridPoint::new(-990_000 + i64::from(x) * 19_800, -990_000 + i64::from(y) * 19_800)),
                area: Some((fill, SlotKey { cell: [x, y], ordinal: 0 })),
                placement: PlacementOverrides::default(),
            };
            map = map.with_new_object(CoreKind::WorldTerrain, None, ObjectContent::new("Peak", payload), &mut bk).unwrap().0;
        }
    }
    Session::with_map(map, Some(s.look().unwrap().clone())).unwrap().with_packs([pack])
}

/// Measure the writer alone, so its estimate is compared with its own peak, rather than the
/// larger admission that also covers display-list construction. Patterns are installed here:
/// the map builder currently substitutes print grey for unresolved patterned roles (FL1).
fn pdf_measure(s: &Session, patterned: bool) -> Value {
    use fantasymapcraft_derive::{DisplayList, Item, Paint, Pattern, RolePaints};
    use fantasymapcraft_geom::{MultiPolygon, Polygon, Ring};
    use fantasymapcraft_pack::{Colour, Mode, Role};
    let map = s.map().unwrap();
    let mut dl = built(s);
    if patterned {
        assert!(dl.placeholders().next().is_none(), "the scatter symbols must resolve to art");
        let mut defs = dl.defs().clone();
        let mark = Arc::new(MultiPolygon::new([Polygon::new(
            Ring::new([GridPoint::new(0, 0), GridPoint::new(128, 0), GridPoint::new(128, 256), GridPoint::new(0, 256)], &map.meta().limits).unwrap(),
            [],
        )]));
        let ink = Colour([32, 32, 32, 255]);
        let paper = Colour([220, 200, 160, 255]);
        let paint = Paint::Pattern(defs.add_pattern(Arc::new(Pattern::new(GridPoint::new(256, 256), Some(paper), vec![(mark, ink)]).unwrap())).unwrap());
        let paints = Arc::new(RolePaints::new(Mode::World, [(Role::Ground, paint)], fantasymapcraft_base::Quanta(64)).unwrap());
        fn replace(items: &mut [Item], paints: &Arc<RolePaints>) -> usize {
            items
                .iter_mut()
                .map(|item| match item {
                    Item::Instance { paints: p, .. } => {
                        *p = paints.clone();
                        1
                    }
                    Item::Group { items, .. } => replace(items, paints),
                    _ => 0,
                })
                .sum()
        }
        let mut items = dl.items().to_vec();
        assert!(replace(&mut items, &paints) > 1000, "the writer must see many patterned instances");
        dl = DisplayList::new(items, defs, dl.view_id(), dl.lod()).unwrap();
    }
    let report = writer_peak(&dl, map.meta().extent);
    if patterned {
        let empty = DisplayList::new(vec![], Default::default(), dl.view_id(), dl.lod()).unwrap();
        let fixed = fantasymapcraft_render::pdf::required_bytes(&empty, &CancelToken::new()).unwrap();
        assert!(report["estimate"].as_u64().unwrap() - fixed > fixed, "per-unit work must dominate fixed scratch");
    }
    report
}

/// The display list of all of `s`'s map.
fn built(s: &Session) -> fantasymapcraft_derive::DisplayList {
    use fantasymapcraft_derive::{Budget, Lod, Partition, View, ViewId, Work};
    let map = s.map().unwrap();
    fantasymapcraft_derive::build_display_list(
        View { id: ViewId(1), map, packs: s.packs(), fonts: s.fonts().unwrap(), workers: &fantasymapcraft_derive::InOrder },
        s.look().unwrap(),
        Lod::FULL,
        map.meta().extent,
        &Partition::none(),
        &mut Work::new(Budget::default(), &CancelToken::new(), &NoProgress),
    )
    .unwrap()
    .list
}

/// What the PDF writer is estimated to allocate at most for `dl` over `area`, and what it does.
fn writer_peak(dl: &fantasymapcraft_derive::DisplayList, area: GridRect) -> Value {
    use fantasymapcraft_render::pdf;
    let cancel = CancelToken::new();
    let estimate = pdf::required_bytes(dl, &cancel).unwrap();
    // Lift current allocation to the old high-water mark, as the other memory probes do.
    let pad: Vec<u8> = Vec::with_capacity(ALLOC.max_allocated().saturating_sub(ALLOC.allocated()));
    let before = ALLOC.allocated();
    let data = pdf::to_bytes(dl, area, None, None, &cancel, &NoProgress).unwrap();
    let peak = ALLOC.max_allocated() - before;
    assert!(data.starts_with(b"%PDF-"));
    drop(data);
    drop(pad);
    assert!(peak as u64 <= estimate, "PDF writer allocated {peak} beyond its {estimate} estimate");
    json!({ "estimate": estimate, "peak": peak })
}

fn export(r: &Registry, s: &mut Session, tool: &str, params: Value) -> Value {
    let authority = Authority::with_files(Caller::Cli, Arc::new(Discard));
    r.invoke(s, tool, params, &authority, &CancelToken::new(), &NoProgress).unwrap().value
}

/// Set in the child process that runs a case (see [`case`]).
const CHILD: &str = "FMC_MEMORY_CASE_CHILD";
/// The line the child reports its figures on.
const REPORT: &str = "memory-report:";

/// The child: reports `{case, tool, admitted, peak, pdf}` (`pdf`: the writer's estimate and peak).
/// The export peak is what the export
/// allocated at most beyond what was allocated before it.
fn run_case(case: &str, tool: &str) {
    let r = Registry::with_all_tools().unwrap();
    let mut s = build(case);
    let params = match tool {
        // A rolled sheet holds its whole picture and view: a smaller one keeps the run short.
        "export.png" if case.starts_with("rolled") => json!({ "out": "m.png", "width": 2048 }),
        "export.png" => json!({ "out": "m.png", "width": 4096 }),
        // A rolled sheet's document holds its picture at `dpi`: a coarse one keeps the run short.
        "export.pdf" if case.starts_with("rolled") => json!({ "out": "m.pdf", "dpi": 60 }),
        "export.glb" => json!({ "out": "m.glb", "width": 4096 }),
        "export.svg" if case.starts_with("rolled") => json!({ "out": "m.svg", "dpi": 60 }),
        "export.pdf" => json!({ "out": "m.pdf" }),
        _ => json!({ "out": "m.svg" }),
    };
    let pdf = (tool == "export.pdf").then(|| pdf_measure(&s, case == "instances"));
    let pad = (tool == "export.pdf").then(|| Vec::<u8>::with_capacity(ALLOC.max_allocated().saturating_sub(ALLOC.allocated())));
    let before = ALLOC.allocated();
    let high_before = ALLOC.max_allocated();
    let out = export(&r, &mut s, tool, params.clone());
    let high = ALLOC.max_allocated();
    let admitted = out["memory"]["admitted"].as_u64().unwrap();
    assert_eq!(out["rolled"].as_bool(), Some(case.starts_with("rolled")), "{case}: drawn rolled only on rolled paper");
    // The peak is known only when the export raised the high-water mark.
    let peak = (high > high_before).then(|| high - before);
    drop(pad);
    // Again, under a hard limit of the admitted figure: an allocation past it aborts the process.
    let again = ALLOC.allocated();
    ALLOC.set_limit(again + usize::try_from(admitted).unwrap()).unwrap();
    export(&r, &mut s, tool, params);
    ALLOC.set_limit(usize::MAX).unwrap();
    println!("{REPORT} {}", json!({ "case": case, "tool": tool, "admitted": admitted, "peak": peak, "pdf": pdf }));
}

/// Runs `case` with `tool` in a process of its own (the test `test`, alone, as the child) and checks
/// it: the child exits cleanly (an allocation past the hard limit aborts it), and the peak it
/// measured is within the figure admitted.
fn case(test: &str, case: &str, tool: &str) {
    if std::env::var_os(CHILD).is_some() {
        run_case(case, tool);
        return;
    }
    let (code, stdout, stderr) = fantasymapcraft_testkit::kill::process::run_test_alone(test, CHILD).unwrap();
    assert_eq!(code, Some(0), "{case} {tool}: the child failed (an allocation past the figure admitted aborts it)\n{stderr}");
    let report: Value = stdout.lines().find_map(|l| l.split_once(REPORT)).and_then(|(_, r)| serde_json::from_str(r.trim()).ok()).unwrap_or(Value::Null);
    if tool == "export.pdf" {
        let _ = writeln!(std::io::stderr(), "{case} PDF writer: {}", report["pdf"]);
        let (estimate, peak) = (report["pdf"]["estimate"].as_u64(), report["pdf"]["peak"].as_u64());
        assert!(
            estimate.zip(peak).is_some_and(|(e, p)| p <= e),
            "{case}: the PDF writer's peak {peak:?} must be reported and within its estimate {estimate:?}"
        );
    }
    let admitted = report["admitted"].as_u64().unwrap_or_else(|| panic!("{case} {tool}: the child reported nothing\n{stdout}"));
    let peak = report["peak"].as_u64();
    let ratio = peak.map_or("peak below an earlier high-water mark".to_owned(), |p| format!("admitted / peak = {:.2}", admitted as f64 / p as f64));
    let _ = writeln!(std::io::stderr(), "{case} {tool}: admitted {admitted}, peak {peak:?}: {ratio}");
    assert!(peak.is_none_or(|p| p <= admitted), "{case} {tool}: the export allocated more than it was admitted for");
}

/// The copy bound covers transient vector growth as well as the retained region.
#[test]
fn outline_region_copy_fits_its_bound() {
    const CHILD_COPY: &str = "FMC_COPY_BOUND_CHILD";
    if std::env::var_os(CHILD_COPY).is_none() {
        let (code, _, stderr) = fantasymapcraft_testkit::kill::process::run_test_alone("outline_region_copy_fits_its_bound", CHILD_COPY).unwrap();
        assert_eq!(code, Some(0), "copy exceeded its bound: {stderr}");
        return;
    }
    use fantasymapcraft_base::{Limits, ObjectId};
    use fantasymapcraft_brush_model::outline::{Outline, Owner, OwnerInterval, OwnerSpan};
    use fantasymapcraft_geom::{MultiPolygon, Polygon, Ring};
    let limits = Limits::default();
    let ring = |points: Vec<GridPoint>| Ring::new(points, &limits).unwrap();
    let triangle = |i: i64| ring(vec![GridPoint::new(0, 0), GridPoint::new(2 * i, 1), GridPoint::new(2 * i, 2)]);
    let mut shapes: Vec<MultiPolygon> = (1..=5).chain([21, 100, 1024]).map(|n| MultiPolygon::new((1..=n).map(|i| Polygon::new(triangle(i), [])))).collect();
    let square = |a, b| ring(vec![GridPoint::new(a, a), GridPoint::new(b, a), GridPoint::new(b, b), GridPoint::new(a, b)]);
    shapes.push(MultiPolygon::new([Polygon::new(square(0, 100), [square(20, 80)])]));
    let mut points: Vec<_> = (0..4096).map(|i| GridPoint::new(i * 16, if i % 2 == 0 { 0 } else { 8 })).collect();
    points.extend([GridPoint::new(4095 * 16, 100), GridPoint::new(0, 100)]);
    shapes.push(MultiPolygon::new([Polygon::new(ring(points), [])]));
    for region in shapes {
        let spans = region
            .rings()
            .map(|r| {
                r.points()
                    .iter()
                    .map(|&from| OwnerSpan { from, interval: OwnerInterval { owner: Owner::Entry(ObjectId::from_raw(1).unwrap()), segment: 0, t: [0.0, 1.0] } })
                    .collect()
            })
            .collect();
        let outline = Outline::new(region.clone(), spans).unwrap();
        let bound = outline.vertex_count() * usize::try_from(Outline::REGION_COPY_PER_VERTEX).unwrap();
        ALLOC.set_limit(ALLOC.allocated() + bound).unwrap();
        let copied = outline.to_region();
        ALLOC.set_limit(usize::MAX).unwrap();
        assert_eq!(copied, region);
    }
}

#[test]
fn comb_png() {
    case("comb_png", "comb", "export.png");
}

#[test]
fn dense_png() {
    case("dense_png", "dense", "export.png");
}

#[test]
fn small_png() {
    case("small_png", "small", "export.png");
}

#[test]
fn rolled_png() {
    case("rolled_png", "rolled", "export.png");
}

#[test]
fn rolled_glb() {
    case("rolled_glb", "rolled", "export.glb");
}

/// Its sheet is larger than its page, and so is what is made of it (D330).
#[test]
fn rolled_beside_the_map_png() {
    case("rolled_beside_the_map_png", "rolled beside", "export.png");
}

#[test]
fn rolled_beside_the_map_glb() {
    case("rolled_beside_the_map_glb", "rolled beside", "export.glb");
}

#[test]
fn small_glb() {
    case("small_glb", "small", "export.glb");
}

#[test]
fn rolled_svg() {
    case("rolled_svg", "rolled", "export.svg");
}

#[test]
fn rolled_pdf() {
    case("rolled_pdf", "rolled", "export.pdf");
}

#[test]
fn papered_png() {
    case("papered_png", "papered", "export.png");
}

#[test]
fn papered_glb() {
    case("papered_glb", "papered", "export.glb");
}

#[test]
fn papered_svg() {
    case("papered_svg", "papered", "export.svg");
}

#[test]
fn papered_pdf() {
    case("papered_pdf", "papered", "export.pdf");
}

#[test]
fn comb_svg() {
    case("comb_svg", "comb", "export.svg");
}

#[test]
fn small_svg() {
    case("small_svg", "small", "export.svg");
}

// E12: retained history (plan P1b §5, "Memory: snapshot undo against the ledger") ----------------

/// Every byte the ledger charges History lands in one of §5's model categories: the walk again
/// agrees with the ledger after every step of every session kind (appends and erasures of land,
/// restyles, reshapes and a delete under later strokes, settles, marks and erasers), and nothing it
/// charges is left unexplained. Holds on today's storage; a node or a size the ledger starts
/// counting that the model does not know fails it.
#[test]
fn the_model_accounts_for_every_category_the_walk_reports() {
    let r = m0::registry();
    let clock = fantasymapcraft_platform::SystemClock::new();
    let mut run = m0::Run::new(&clock, false, fantasymapcraft_engine::memory::MemoryLimits::default());
    let coast = 1100;
    run.appended(&r, coast, 4, 0xA, Some(m0::Place::Window));
    run.deep_edits(&r, coast, 3, 2, 0xB);
    run.deep_delete(&r, coast, 3, 0xC);
    run.settling(&r, coast, 4, 3, 0xD);
    run.marks(&r, coast, 4, 0xE);
    let table = m0::table(&run.rows);
    for row in &run.rows {
        assert!(row.refused.is_none(), "{} step {} was refused: {:?}\n{table}", row.session, row.step, row.refused);
        assert_eq!(row.agrees, Some(true), "{} step {}: the walk again differs from the ledger\n{table}", row.session, row.step);
        assert_eq!(
            row.newest.bytes[m0::Cat::Unknown.index()],
            0,
            "{} step {}: bytes in no category\n{}\n{}\n{table}",
            row.session,
            row.step,
            m0::csv_header(),
            row.csv()
        );
        assert!(row.newest.total() > 0, "{} step {}: a step that changed the map retains nothing\n{table}", row.session, row.step);
    }
    let kinds: std::collections::BTreeSet<&str> = run.rows.iter().map(|r| r.kind).collect();
    assert!(kinds.is_superset(&["add", "delete", "eraser", "mark", "reshape", "restyle", "settle"].into()), "{kinds:?}");
}

/// The payloads that are not painted stacks are accounted for too: adding a curved label, a realm,
/// a river and a compass, rewording the label along a new curve, drawing the realm again and
/// deleting each, every byte a step is charged lands in a category, the walk again agrees with
/// the ledger, each step's retained bytes are within 1.2× of §5's model in every category, and a
/// step that replaced or removed one of them keeps its payload.
#[test]
fn edits_and_deletions_of_labels_and_realms_are_explained_by_the_model() {
    let r = m0::registry();
    let clock = fantasymapcraft_platform::SystemClock::new();
    let mut run = m0::Run::new(&clock, false, fantasymapcraft_engine::memory::MemoryLimits::default());
    run.annotations(&r, 1100);
    let table = m0::table(&run.rows);
    for row in &run.rows {
        let at = format!("{} step {} ({})", row.session, row.step, row.kind);
        assert!(row.refused.is_none(), "{at} was refused: {:?}\n{table}", row.refused);
        assert_eq!(row.agrees, Some(true), "{at}: the walk again differs from the ledger\n{table}");
        assert_eq!(row.newest.bytes[m0::Cat::Unknown.index()], 0, "{at}: bytes in no category\n{}\n{}\n{table}", m0::csv_header(), row.csv());
        for g in m0::GROUPS {
            let (t, m) = (row.newest.grouped()[g.index()], row.model[g.index()]);
            assert!(t as f64 <= 1.2 * m as f64, "{at}: {g:?}: {t} bytes retained against {m} in the model\n{table}");
        }
        if row.kind == "reword" || row.kind == "redraw" || row.kind.starts_with("delete") {
            assert!(row.newest.bytes[m0::Cat::Payload.index()] > 0, "{at}: the step keeps no payload\n{table}");
        }
    }
    assert_eq!(run.rows.len(), 10, "{table}");
}

/// A pack reference (`RefId`) keeps no more than the ledger charges for it, its length, even when
/// made from a short id in a large buffer: the buffer is not kept (run alone, in a process of its
/// own, so other tests' allocations are not counted).
#[test]
fn a_ref_id_from_a_large_buffer_keeps_only_what_it_is_charged() {
    if std::env::var_os(CHILD).is_some() {
        // The middle one of a few: the test harness' own thread may allocate or free in one of them, which counts there too.
        let mut all: Vec<(usize, usize)> = (0..15)
            .map(|_| {
                let before = ALLOC.allocated();
                let mut text = String::with_capacity(1 << 20);
                text.push_str("names.region");
                let id = fantasymapcraft_doc::RefId::new(text).unwrap();
                (ALLOC.allocated().saturating_sub(before), id.as_str().len())
            })
            .collect();
        all.sort_unstable();
        let (kept, charged) = all[7];
        println!("{REPORT} {}", json!({ "kept": kept, "charged": charged }));
        assert!(kept <= charged, "a RefId of {charged} bytes keeps {kept}");
        return;
    }
    let (code, stdout, stderr) =
        fantasymapcraft_testkit::kill::process::run_test_alone("a_ref_id_from_a_large_buffer_keeps_only_what_it_is_charged", CHILD).unwrap();
    assert_eq!(code, Some(0), "the child failed\n{stdout}\n{stderr}");
    assert!(stdout.contains(REPORT), "the child reported nothing\n{stdout}");
}

/// E12: a land stroke's retained history follows the cells it touched, not the coast's size: the
/// same strokes in the same window (§5's fixed footprint) retain no more on a 250k-vertex coast
/// than on a 15k one, within §5's *flat* allowance (median within 1.10×, each step within 1.25× +
/// 4 KiB). A stroke keeps only the outline chunks it changed (P1b O3) and the entry list's
/// pointers: its object shares every entry it did not change with the version before (P1b-M1a),
/// the coast's own fill among them.
#[test]
fn retained_history_per_stroke_follows_the_cells_it_touched() {
    let r = m0::registry();
    let clock = fantasymapcraft_platform::SystemClock::new();
    let mut per_size = Vec::new();
    for coast in [15_000, 250_000] {
        let mut run = m0::Run::new(&clock, false, fantasymapcraft_engine::memory::MemoryLimits::default());
        run.appended(&r, coast, 20, 0x51DE, Some(m0::Place::Window));
        assert!(run.rows.iter().all(|row| row.refused.is_none() && row.agrees == Some(true)), "{}", m0::table(&run.rows));
        per_size.push(run.rows.iter().map(|row| row.newest.total()).collect::<Vec<u64>>());
    }
    let (small, large) = (&per_size[0], &per_size[1]);
    for (k, (s, l)) in small.iter().zip(large).enumerate() {
        assert!(*l as f64 <= 1.25 * *s as f64 + 4096.0, "stroke {k}: {l} bytes at 250k against {s} at 15k");
    }
    let (ms, ml) = (m0::percentile(small, 0.5), m0::percentile(large, 0.5));
    let worst = small.iter().zip(large).map(|(s, l)| *l as f64 / (*s).max(1) as f64).fold(0.0, f64::max);
    println!("E12 locality: median {ms} bytes at 15k, {ml} at 250k ({:.3}x); the largest ratio of a stroke {worst:.3}", ml as f64 / ms.max(1) as f64);
    assert!(ml as f64 <= 1.10 * ms as f64, "median {ml} bytes at 250k against {ms} at 15k");
}

/// E12 (HP-01 test 9): 1,000 land strokes on the 60k coast, 70 % `Add` and 30 % `Remove`, are all
/// kept within History's 512 MiB cap, every category within 1.2× of §5's model, and undo to the
/// start bit for bit (P1b-M1a: the steps share the stack's entries). Each step's charge is walked
/// only as far as the newest step ([`m0::walk_newest`]); the whole history is walked again once,
/// after the last stroke, and agrees with the ledger.
#[test]
fn a_thousand_strokes_undo_to_the_start_within_the_history_cap() {
    let r = m0::registry();
    let clock = fantasymapcraft_platform::SystemClock::new();
    let mut run = m0::Run::new(&clock, false, fantasymapcraft_engine::memory::MemoryLimits::default());
    run.agreement = false;
    run.model_later = true;
    let start = m0::world(60_000).0.map().unwrap().semantic_hash();
    let mut s = run.appended(&r, 60_000, 1000, 0x0E12, None);
    let table = m0::table(&run.rows);
    assert!(run.rows.iter().all(|row| row.refused.is_none()), "{table}");
    assert!(m0::walk(&s, s.memory_limits().max_visits).agrees(&s), "after the last stroke, the walk again differs from the ledger\n{table}");
    assert_eq!(s.history().len(), 1000, "History dropped steps\n{table}");
    assert!(s.memory().history <= fantasymapcraft_engine::memory::DEFAULT_HISTORY_CAP, "{table}");
    let (mut retained, mut model) = ([0u64; m0::GROUPS.len()], [0u64; m0::GROUPS.len()]);
    for row in &run.rows {
        for (g, (t, m)) in row.newest.grouped().iter().zip(row.model).enumerate() {
            retained[g] += t;
            model[g] += m;
        }
    }
    println!(
        "E12 1,000 strokes: History {} bytes ({} steps), by group retained/model: {:?}",
        s.memory().history,
        s.history().len(),
        m0::GROUPS.iter().map(|g| (g, retained[g.index()], model[g.index()])).collect::<Vec<_>>()
    );
    for g in m0::GROUPS {
        let (t, m) = (retained[g.index()], model[g.index()]);
        assert!(t as f64 <= 1.2 * m as f64, "{g:?}: {t} bytes retained against {m} in the model\n{table}");
    }
    for _ in 0..1000 {
        m0::undo(&r, &mut s).unwrap();
    }
    assert_eq!(s.map().unwrap().semantic_hash(), start, "undoing every stroke did not give the start back");
}

// A deep edit's replay against its reservation (P1b-T3) ----------------------------------------

/// The line the deep-edit child reports each edit on.
const DEEP_REPORT: &str = "deep-edit:";

/// A deep edit of the child of [`ordinary_deep_edits_replay_within_their_reservation`].
#[derive(Clone, Copy, Debug)]
enum DeepCase {
    Delete,
    /// The stroke moved 3 map units.
    Reshape,
    /// The stroke redrawn along a tooth's edge as a zigzag of `legs` legs, each `along` map units
    /// along the edge and `across` either side of it (review of T3, round 4: its replacement's
    /// body, far larger than the stroke's).
    Redraw {
        legs: u32,
        along: f64,
        across: f64,
    },
    /// The stroke redrawn as hatching (#271b): `rows` rows `width` map units long, `gap` apart,
    /// back and forth, each row's hulls overlapping those of the rows beside it, far from them
    /// along the stroke.
    Hatch {
        rows: u32,
        width: f64,
        gap: f64,
    },
    /// The stroke redrawn as a star (#271b, review round 1): `chords` chords of a circle `radius`
    /// map units across, each turning `turn` of a turn, sampled every `step` map units at a scale
    /// of 0.5, a fast scribble over one place.
    Star(Star),
}

/// A star scribble ([`DeepCase::Star`]).
#[derive(Clone, Copy, Debug)]
struct Star {
    chords: u32,
    radius: f64,
    turn: f64,
    step: f64,
}

/// The review's star (#271b, review round 1, P1-1): its hulls make 35,084 engine segments, just
/// past the column layout's 32,000, where an estimate counting half the union's input as segments
/// left out the repeats (3.8 million) and refused the edit.
const STAR_PAST_THE_COLUMNS: Star = Star { chords: 70, radius: 50.0, turn: 0.49, step: 20.0 };

/// The review's dense star (review round 1, P2-1): its hulls' bounds pair up past what a bounded
/// sweep read, which then reserved every pair, ten times its union's bound.
const DENSE_STAR: Star = Star { chords: 60, radius: 80.0, turn: 0.4, step: 1.5 };

impl Star {
    /// Its mouse samples, around (`x`, `y`) in map units.
    fn samples(self, x: f64, y: f64) -> Vec<Value> {
        let corners: Vec<(f64, f64)> = (0..=self.chords)
            .map(|i| {
                let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos((f64::from(i) * self.turn).fract());
                (x + self.radius * cos, y + self.radius * sin)
            })
            .collect();
        let mut path = vec![corners[0]];
        for w in corners.windows(2) {
            let (a, b) = (w[0], w[1]);
            let n = (((b.0 - a.0) * (b.0 - a.0) + (b.1 - a.1) * (b.1 - a.1)).sqrt() / self.step).ceil().max(1.0) as usize;
            path.extend((1..=n).map(|i| {
                let t = i as f64 / n as f64;
                (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
            }));
        }
        path.iter().enumerate().map(|(i, p)| json!({ "t_ms": 8.0 * i as f64, "x": p.0, "y": p.1, "scale": 0.5 })).collect()
    }
}

/// The bound (`geom::loops_bound`) of the union that makes ribbon entry `e`'s body, as the brush
/// makes it, in session `s`.
fn union_bound(s: &Session, e: &fantasymapcraft_brush_model::Entry) -> u64 {
    use fantasymapcraft_brush::hand::MouseOutTaper;
    use fantasymapcraft_brush_model::{Device, EntryContent};
    let EntryContent::Ribbon(rb) = &**e else { return 0 };
    let packs = s.packs().to_vec();
    let recipe = fantasymapcraft_engine::brush_recipe(&packs, &[], &rb.brush).unwrap();
    let meta = s.map().unwrap().meta().clone();
    let ev = fantasymapcraft_brush::Evaluator::new(recipe, rb.draw_scale, &rb.overrides, fantasymapcraft_base::Mu(meta.min_feature_mu)).unwrap();
    let budget = fantasymapcraft_brush::BodyBudget::of(&recipe.budget);
    let spine = fantasymapcraft_brush::Spine::of_ribbon(rb, ev.tolerance(), budget.max_chain_vertices, &meta.limits).unwrap();
    let taper = matches!(rb.device, Device::Mouse | Device::Touch).then(|| MouseOutTaper::of_ribbon(recipe, rb)).flatten();
    let chain = ev.chain(&spine, taper.as_ref().map(MouseOutTaper::as_out_taper).as_ref()).unwrap();
    let (loops, _) = fantasymapcraft_brush::body::hull_loops(&chain.vertices, ev.tolerance().0 * 1024.0, &meta.limits, &budget).unwrap();
    fantasymapcraft_geom::loops_bound(&loops, &budget.boolean).unwrap().bytes()
}

/// The vertices the brush gives the union that makes ribbon entry `e`'s body in session `s`
/// (`brush::body::union_input`).
fn union_input(s: &Session, e: &fantasymapcraft_brush_model::Entry) -> u64 {
    use fantasymapcraft_brush::hand::MouseOutTaper;
    use fantasymapcraft_brush_model::{Device, EntryContent};
    let EntryContent::Ribbon(rb) = &**e else { return 0 };
    let packs = s.packs().to_vec();
    let recipe = fantasymapcraft_engine::brush_recipe(&packs, &[], &rb.brush).unwrap();
    let meta = s.map().unwrap().meta().clone();
    let ev = fantasymapcraft_brush::Evaluator::new(recipe, rb.draw_scale, &rb.overrides, fantasymapcraft_base::Mu(meta.min_feature_mu)).unwrap();
    let budget = fantasymapcraft_brush::BodyBudget::of(&recipe.budget);
    let spine = fantasymapcraft_brush::Spine::of_ribbon(rb, ev.tolerance(), budget.max_chain_vertices, &meta.limits).unwrap();
    let taper = matches!(rb.device, Device::Mouse | Device::Touch).then(|| MouseOutTaper::of_ribbon(recipe, rb)).flatten();
    let chain = ev.chain(&spine, taper.as_ref().map(MouseOutTaper::as_out_taper).as_ref()).unwrap();
    fantasymapcraft_brush::body::union_input(&chain.vertices, ev.tolerance(), &budget).unwrap()
}

/// The review's redraw: a zigzag of 1,500 legs of 40 map units. Its body (25,517 vertices) is
/// reserved from the edit, and since #271b the union that makes it too (it peaks alone at about
/// 196 MB, its bound 288 MB): it replays within its reservation like the rest.
const ZIGZAG: DeepCase = DeepCase::Redraw { legs: ZIGZAG_LEGS, along: 30.0, across: 13.0 };
const ZIGZAG_LEGS: u32 = 1_500;

/// The child of [`ordinary_deep_edits_replay_within_their_reservation`]: deep edits of strokes
/// under later ones, each through its command (replayed inline at its commit, and refused by
/// nothing) and undone, then its replay again on its own (`edit_entry`, from no checkpoint: every
/// step) under a hard limit of exactly the reservation its command reported, above what was
/// allocated before it: an allocation past it aborts the process. On comb coasts of 3,000 and
/// 15,000 vertices under sixteen land strokes, deletes and reshapes; on the 60,000-vertex comb
/// under sixteen, a delete from the base, and on it settled into the base, a delete ten deep from
/// a checkpoint and a reshape (D146 PR 2); on the 3,000-vertex comb
/// under four strokes, the second moved, then redrawn as [`ZIGZAG`]; on another, the second redrawn 6,000 map units long, ten to thirty
/// times the strokes painted, as hatching ([`DeepCase::Hatch`]) and as the review's stars
/// ([`STAR_PAST_THE_COLUMNS`], [`DENSE_STAR`]); on another holding that star, the second deleted;
/// on the kill workload's lake coast (a polygon fill whose outline as a
/// step is far larger than the stack's) under three strokes and under twelve, deletes. Prints
/// `{coast, edit, k, reserved, charged, peak, body}` for each (peak: the replay's allocations at
/// most, when it raised the high-water mark; body: the replacement's bytes).
fn run_deep_edits() {
    use fantasymapcraft_brush_model::{EntryContent, Mode, Painted};
    use fantasymapcraft_derive::{Budget, Work};
    use fantasymapcraft_engine::{EntryContext, EntryEdit, brush_recipe, edit_entry};
    let r = m0::registry();
    let invoke = |s: &mut Session, tool: &str, params: Value| {
        r.invoke(s, tool, params, &Authority::without_files(Caller::Cli), &CancelToken::new(), &NoProgress)
            .map_err(|e| fantasymapcraft_base::Explain::message(&e).english())
    };
    let mut worlds: Vec<DeepWorld> = Vec::new();
    for vertices in [3_000usize, 15_000] {
        let (mut s, coast) = m0::world(vertices);
        let mut rng = m0::Rng::new(0xDEE9 ^ vertices as u64);
        for _ in 0..16 {
            let path = m0::land_path(&mut rng, m0::Place::Anywhere { teeth: m0::teeth(vertices).min(8) });
            m0::land_stroke(&r, &mut s, coast, Mode::Add, &path).unwrap();
        }
        let n = match s.map().unwrap().object(coast).unwrap().payload() {
            fantasymapcraft_doc::Payload::Painted { painted, .. } => painted.entries.len(),
            _ => unreachable!(),
        };
        let edits = vec![(1, DeepCase::Delete), (n / 2, DeepCase::Reshape), (n - 2, DeepCase::Delete), (2, DeepCase::Reshape)];
        worlds.push(DeepWorld { name: format!("comb {vertices}"), session: s, coast, edits });
    }
    // D146 PR 2: on a 60k comb, where the reservation by what the replay touches differs most from
    // the old one. Its first deep edit replays from the base, folding the comb's own fill (its
    // index grown from nothing); settled into the base, the comb is the start of every replay, and
    // its strokes' appends keep checkpoints, so a delete ten deep starts from one.
    {
        let (mut s, coast) = m0::world(60_000);
        let mut rng = m0::Rng::new(0xDEE9 ^ 60_000);
        for _ in 0..16 {
            let path = m0::land_path(&mut rng, m0::Place::Anywhere { teeth: 8 });
            m0::land_stroke(&r, &mut s, coast, Mode::Add, &path).unwrap();
        }
        worlds.push(DeepWorld { name: "comb 60000".to_owned(), session: s, coast, edits: vec![(1, DeepCase::Delete)] });
        let (mut s, coast) = settled_world(60_000);
        let mut rng = m0::Rng::new(0xDEE9 ^ 60_000);
        for _ in 0..16 {
            let path = m0::land_path(&mut rng, m0::Place::Anywhere { teeth: 8 });
            m0::land_stroke(&r, &mut s, coast, Mode::Add, &path).unwrap();
        }
        worlds.push(DeepWorld { name: "comb 60000 settled".to_owned(), session: s, coast, edits: vec![(6, DeepCase::Delete), (8, DeepCase::Reshape)] });
    }
    {
        let (mut s, coast) = m0::world(3_000);
        let mut rng = m0::Rng::new(0x2161);
        for _ in 0..4 {
            let path = m0::land_path(&mut rng, m0::Place::Window);
            m0::land_stroke(&r, &mut s, coast, Mode::Add, &path).unwrap();
        }
        worlds.push(DeepWorld { name: "comb 3000, a zigzag".to_owned(), session: s, coast, edits: vec![(1, DeepCase::Reshape), (1, ZIGZAG)] });
        let (mut s, coast) = m0::world(3_000);
        let mut rng = m0::Rng::new(0x2161);
        for _ in 0..4 {
            let path = m0::land_path(&mut rng, m0::Place::Window);
            m0::land_stroke(&r, &mut s, coast, Mode::Add, &path).unwrap();
        }
        let edits = vec![
            (1, DeepCase::Redraw { legs: 40, along: 150.0, across: 30.0 }),
            (1, DeepCase::Hatch { rows: 40, width: 200.0, gap: 10.0 }),
            (1, DeepCase::Star(STAR_PAST_THE_COLUMNS)),
            (1, DeepCase::Star(DENSE_STAR)),
        ];
        worlds.push(DeepWorld { name: "comb 3000, a long stroke".to_owned(), session: s, coast, edits });
        // An object holding the review's star (P1-1): another of its strokes deleted, which makes
        // the star's body again.
        let (mut s, coast) = m0::world(3_000);
        let mut rng = m0::Rng::new(0x2161);
        for _ in 0..4 {
            let path = m0::land_path(&mut rng, m0::Place::Window);
            m0::land_stroke(&r, &mut s, coast, Mode::Add, &path).unwrap();
        }
        let params = json!({ "target": coast.raw(), "brush": { "id": "land-rough", "version": 1 }, "mode": "add", "input": { "device": "mouse", "samples": STAR_PAST_THE_COLUMNS.samples(600.0, 0.0) } });
        invoke(&mut s, "brush.stroke", params).unwrap();
        worlds.push(DeepWorld { name: "comb 3000 holding a star".to_owned(), session: s, coast, edits: vec![(1, DeepCase::Delete)] });
    }
    // The kill workload's lake coast under its strokes (across the coast upwards, 24 samples half
    // a map unit apart): three, as its deep edits often meet, and twelve.
    for (strokes, edits) in [(3usize, vec![(1usize, DeepCase::Delete), (2, DeepCase::Delete)]), (12, vec![(6, DeepCase::Delete)])] {
        let (mut s, coast) = lake_world(3_000);
        for i in 0..strokes {
            let x = 2.0 + 3.0 * i as f64;
            let samples: Vec<Value> = (0..24).map(|j| json!({ "t_ms": 8.0 * j as f64, "x": x, "y": -6.0 + 0.5 * j as f64, "scale": 0.5 })).collect();
            let mode = if i % 3 == 2 { "remove" } else { "add" };
            let params = json!({ "target": coast.raw(), "brush": { "id": "land-rough", "version": 1 }, "mode": mode, "input": { "device": "mouse", "samples": samples } });
            invoke(&mut s, "brush.stroke", params).unwrap();
        }
        worlds.push(DeepWorld { name: format!("lake 3000 under {strokes}"), session: s, coast, edits });
    }
    for DeepWorld { name, session: mut s, coast, edits } in worlds {
        let painted = |s: &Session| -> Painted {
            match s.map().unwrap().object(coast).unwrap().payload() {
                fantasymapcraft_doc::Payload::Painted { painted, .. } => painted.clone(),
                _ => unreachable!(),
            }
        };
        for (k, edit) in edits {
            let p = painted(&s);
            let entry = p.entries[k].id();
            let out = match edit {
                DeepCase::Delete => m0::deep_edit(&r, &mut s, coast, entry, "delete", 0),
                DeepCase::Reshape => m0::deep_edit(&r, &mut s, coast, entry, "reshape", 3 * m0::MU),
                DeepCase::Redraw { legs, along, across } => {
                    let (x0, y0) = (600.0, 0.0);
                    let path: Vec<(f64, f64)> = (0..=legs).map(|i| (x0 + along * f64::from(i), y0 + if i % 2 == 0 { -across } else { across })).collect();
                    let input = json!({ "device": "mouse", "samples": m0::samples(&path) });
                    invoke(&mut s, "stroke.reshape", json!({ "object": coast.raw(), "stroke": entry.raw(), "input": input, "default_scale": m0::LAND_SCALE }))
                }
                DeepCase::Hatch { rows, width, gap } => {
                    let (x0, y0) = (600.0, 0.0);
                    let row = |k: u32| {
                        let y = y0 + gap * f64::from(k);
                        if k.is_multiple_of(2) { [(x0, y), (x0 + width, y)] } else { [(x0 + width, y), (x0, y)] }
                    };
                    let path: Vec<(f64, f64)> = (0..rows).flat_map(row).collect();
                    let input = json!({ "device": "mouse", "samples": m0::samples(&path) });
                    invoke(&mut s, "stroke.reshape", json!({ "object": coast.raw(), "stroke": entry.raw(), "input": input, "default_scale": m0::LAND_SCALE }))
                }
                DeepCase::Star(star) => {
                    let input = json!({ "device": "mouse", "samples": star.samples(600.0, 0.0) });
                    invoke(&mut s, "stroke.reshape", json!({ "object": coast.raw(), "stroke": entry.raw(), "input": input, "default_scale": 0.5 }))
                }
            }
            .unwrap_or_else(|e| panic!("{name} {edit:?} of {k}: refused: {e}"));
            assert_eq!(out.value["replayed"], true, "{name} {edit:?} of {k}: {:?}", out.value);
            // The estimate holds for every one of them: none is staged again (#271b).
            assert_eq!(out.value["restaged"], false, "{name} {edit:?} of {k}: past its estimate: {:?}", out.value);
            let reserved = out.value["reserved_bytes"].as_u64().unwrap();
            let edit_of = match edit {
                DeepCase::Delete => EntryEdit::Delete,
                _ => EntryEdit::Replace(painted(&s).entries[k].clone()),
            };
            if let (DeepCase::Redraw { .. } | DeepCase::Hatch { .. } | DeepCase::Star(_), EntryEdit::Replace(new), EntryContent::Ribbon(old)) =
                (edit, &edit_of, &*p.entries[k])
                && let EntryContent::Ribbon(new) = &**new
            {
                assert!(new.knots().count() > 2 * old.knots().count(), "{name}: the redraw is longer than the stroke");
            }
            // The dense star's union is reserved within twice its bound (review round 1, P2-1:
            // its hull pairs counted exactly).
            if let (DeepCase::Star(star), EntryEdit::Replace(e)) = (edit, &edit_of) {
                let bound = union_bound(&s, e);
                assert!(reserved >= bound, "{name} {star:?}: reserved {reserved} under its union's bound {bound}");
                if star.step == DENSE_STAR.step {
                    assert!(reserved <= 2 * bound, "{name} {star:?}: reserved {reserved}, past twice its union's bound {bound}");
                }
            }
            m0::undo(&r, &mut s).unwrap();
            // The same replay alone, under a hard limit of its reservation.
            let packs = s.packs().to_vec();
            let recipes = |b: &fantasymapcraft_brush_model::BrushRef| brush_recipe(&packs, &[], b);
            let meta = s.map().unwrap().meta().clone();
            let cx = EntryContext {
                recipes: &recipes,
                min_feature: fantasymapcraft_base::Mu(meta.min_feature_mu),
                limits: meta.limits,
                max_bytes: reserved,
                bounds: 0,
            };
            let body = match &edit_of {
                EntryEdit::Replace(e) => fantasymapcraft_engine::entry_body(e, &cx).unwrap().0.heap_bytes(),
                EntryEdit::Delete => None,
            };
            let base = p.base.as_ref().map_or_else(fantasymapcraft_brush_model::Outline::empty, |b| b.outline.clone());
            let mut checkpoints = fantasymapcraft_region::Checkpoints::new(&base);
            let go = CancelToken::new();
            let mut work = Work::new(Budget::default(), &go, &NoProgress);
            let before = ALLOC.allocated();
            let high_before = ALLOC.max_allocated();
            ALLOC.set_limit(before + usize::try_from(reserved).unwrap()).unwrap();
            let done = edit_entry(&p, k, edit_of, &cx, &mut checkpoints, &mut work);
            ALLOC.set_limit(usize::MAX).unwrap();
            let high = ALLOC.max_allocated();
            let done = done.unwrap_or_else(|e| panic!("{name} {edit:?} of {k}: the replay alone was refused: {e:?}"));
            let peak = (high > high_before).then(|| high - before);
            println!(
                "{DEEP_REPORT} {}",
                json!({ "coast": name, "edit": format!("{edit:?}"), "k": k, "reserved": reserved, "charged": done.peak_bytes, "peak": peak, "body": body })
            );
        }
    }
    handed_deep_edits(&r);
}

/// The deep edits of [`run_deep_edits`] handed the cell index the scheduler keeps (D146 PR 4, review
/// round 1, P2-2): the handed path's reservation (`hold::WithIndex`) under the hard limit. Each
/// coast is settled into its base, painted with strokes and then one through its tail, which keeps
/// the index; the command's commit hands it over (it builds none: `indexed` 0) and reports the
/// reservation with it. The same replay alone is then handed a copy of that index, made before the
/// limit is set, under a limit of the reservation less the index, which the scheduler holds already:
/// every byte past it, the index's growth in the steps, the carries and the final share included,
/// aborts the child. A delete ten deep on the 15k comb, a reshape over a square (settled with
/// strokes) whose new body, an island, grows the index, and a delete ten deep on a comb of straight
/// teeth, whose index is larger a vertex than a step through the whole ring is reserved (#341).
/// Then the tight variants of each, handed the index and handed none (#341, below).
fn handed_deep_edits(r: &Registry) {
    use fantasymapcraft_brush_model::outline::OutlineCells;
    use fantasymapcraft_brush_model::{Mode, Painted};
    use fantasymapcraft_derive::{Budget, Work};
    use fantasymapcraft_engine::{EntryContext, EntryEdit, brush_recipe, edit_entry_in};
    let mut rng = m0::Rng::new(0x0D4A);
    let comb = {
        let (mut s, coast) = settled_world(15_000);
        for _ in 0..16 {
            m0::land_stroke(r, &mut s, coast, Mode::Add, &m0::land_path(&mut rng, m0::Place::Anywhere { teeth: 8 })).unwrap();
        }
        (s, coast)
    };
    let square = {
        let (mut s, coast) = settled_square(r, &mut rng);
        for _ in 0..4 {
            m0::land_stroke(r, &mut s, coast, Mode::Add, &m0::land_path(&mut rng, m0::Place::Window)).unwrap();
        }
        (s, coast)
    };
    // The straight comb's index is past what a tail stroke's worker or a deep edit's estimate gives
    // its build, so neither keeps it. Its first stroke redrawn long is reserved its body's union,
    // within which its replay builds the index and hands it back (#341); undone, the stack is the
    // sixteen strokes again, the index still kept.
    let straight = {
        let (mut s, coast) = straight_comb_world();
        for _ in 0..16 {
            m0::land_stroke(r, &mut s, coast, Mode::Add, &m0::land_path(&mut rng, m0::Place::Anywhere { teeth: 8 })).unwrap();
        }
        let first = stack_of(&s, coast).entries[0].id();
        let path: Vec<(f64, f64)> = (0..=40).map(|i| (600.0 + 150.0 * f64::from(i), if i % 2 == 0 { -30.0 } else { 30.0 })).collect();
        let input = json!({ "device": "mouse", "samples": m0::samples(&path) });
        let params = json!({ "object": coast.raw(), "stroke": first.raw(), "input": input, "default_scale": m0::LAND_SCALE });
        let out = r.invoke(&mut s, "stroke.reshape", params, &Authority::without_files(Caller::Cli), &CancelToken::new(), &NoProgress).unwrap();
        assert!(out.value["indexed"].as_u64() > Some(0), "the redraw built its index: {:?}", out.value);
        m0::undo(r, &mut s).unwrap();
        (s, coast)
    };
    // Each edit's entry: the one given, or ten deep.
    let cases = [
        ("comb 15000 settled, handed", comb, DeepCase::Delete, None),
        ("square settled, handed", square, LONG_REDRAW, Some(1)),
        ("straight comb settled, handed", straight, DeepCase::Delete, None),
    ];
    for (name, (mut s, coast), case, at) in cases {
        if s.kept_cells().is_none() {
            tail_stroke(&mut s, coast, &m0::land_path(&mut rng, m0::Place::Window));
        }
        let painted = |s: &Session| -> Painted { stack_of(s, coast) };
        let p = painted(&s);
        let k = at.unwrap_or_else(|| p.entries.len() - 11);
        let handed = s.kept_cells().filter(|(o, _)| *o == coast).map(|(_, c)| c.clone()).unwrap_or_else(|| panic!("{name}: no index kept"));
        let entry = p.entries[k].id();
        let out = match case {
            DeepCase::Delete => m0::deep_edit(r, &mut s, coast, entry, "delete", 0),
            DeepCase::Redraw { legs, along, across } => {
                let path: Vec<(f64, f64)> = (0..=legs).map(|i| (600.0 + along * f64::from(i), -80.0 + if i % 2 == 0 { -across } else { across })).collect();
                let input = json!({ "device": "mouse", "samples": m0::samples(&path) });
                r.invoke(
                    &mut s,
                    "stroke.reshape",
                    json!({ "object": coast.raw(), "stroke": entry.raw(), "input": input, "default_scale": m0::LAND_SCALE }),
                    &Authority::without_files(Caller::Cli),
                    &CancelToken::new(),
                    &NoProgress,
                )
                .map_err(|e| fantasymapcraft_base::Explain::message(&e).english())
            }
            _ => unreachable!(),
        }
        .unwrap_or_else(|e| panic!("{name}: refused: {e}"));
        assert_eq!(out.value["indexed"], 0, "{name}: the commit built an index: {:?}", out.value);
        assert_eq!(out.value["restaged"], false, "{name}: past its estimate: {:?}", out.value);
        let reserved = out.value["reserved_bytes"].as_u64().unwrap();
        let edit_of = match case {
            DeepCase::Delete => EntryEdit::Delete,
            _ => EntryEdit::Replace(painted(&s).entries[k].clone()),
        };
        m0::undo(r, &mut s).unwrap();
        // The replay alone, handed `cells` (a copy of the index, made before the limit is set) or
        // none, from no checkpoint, its reservation `max_bytes`, under a hard limit of `limit`
        // above what was allocated before it when given: what it gave, the index it handed back,
        // and the most it allocated, when it raised the high-water mark.
        let alone = |max_bytes: u64, mut cells: Option<OutlineCells>, limit: Option<u64>| {
            let packs = s.packs().to_vec();
            let recipes = |b: &fantasymapcraft_brush_model::BrushRef| brush_recipe(&packs, &[], b);
            let meta = s.map().unwrap().meta().clone();
            let cx = EntryContext { recipes: &recipes, min_feature: fantasymapcraft_base::Mu(meta.min_feature_mu), limits: meta.limits, max_bytes, bounds: 0 };
            let base = p.base.as_ref().map_or_else(fantasymapcraft_brush_model::Outline::empty, |b| b.outline.clone());
            let mut checkpoints = fantasymapcraft_region::Checkpoints::new(&base);
            let go = CancelToken::new();
            let mut work = Work::new(Budget::default(), &go, &NoProgress);
            let before = ALLOC.allocated();
            let high_before = ALLOC.max_allocated();
            if let Some(limit) = limit {
                ALLOC.set_limit(before + usize::try_from(limit).unwrap()).unwrap();
            }
            let done = edit_entry_in(&p, k, edit_of.clone(), &cx, &mut checkpoints, &mut work, &mut cells);
            ALLOC.set_limit(usize::MAX).unwrap();
            let high = ALLOC.max_allocated();
            (done, cells, (high > high_before).then(|| high - before))
        };
        let index = handed.heap_bytes();
        let (done, cells, peak) = alone(reserved, Some(handed.clone()), Some(reserved - index));
        let done = done.unwrap_or_else(|e| panic!("{name}: the replay alone was refused: {e:?}"));
        assert_eq!(done.work.indexed, 0, "{name}: the replay alone built an index");
        let back = cells.as_ref().map_or(0, OutlineCells::heap_bytes);
        if matches!(case, DeepCase::Redraw { .. }) {
            assert!(back > index, "{name}: the reshape did not grow the index ({index} handed, {back} back)");
        }
        println!(
            "{DEEP_REPORT} {}",
            json!({ "coast": name, "edit": format!("{case:?}"), "k": k, "reserved": reserved, "index": index, "back": back, "charged": done.peak_bytes, "peak": peak })
        );
        // The tight variant (#341): the least reservation at which the replay runs in the cells and
        // hands its index back (the one handed, or with none handed the one it built), found with
        // no limit; then the replay at exactly that reservation under the hard limit, less the
        // index handed, which was allocated before it. At the least reservation nothing but what
        // the replay charges is left over, so every byte it holds uncharged aborts the child: the
        // index beside the bodies, its growth, and through the final sharing. A handed index's
        // reservation reported by the command covers that least.
        for given in [Some(&handed), None] {
            let index = given.map_or(0, OutlineCells::heap_bytes);
            let ok = |cap: u64| match alone(cap, given.cloned(), None) {
                (Ok(d), Some(_), _) => d.work.whole == 0 && (given.is_none() || d.work.indexed == 0),
                _ => false,
            };
            let (mut lo, mut hi) = (0u64, reserved.saturating_mul(4));
            assert!(ok(hi), "{name}: the replay keeps no index at {hi}");
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                if ok(mid) { hi = mid } else { lo = mid }
            }
            let (done, back, peak) = alone(hi, given.cloned(), Some(hi - index));
            let done = done.unwrap_or_else(|e| panic!("{name}: at its least reservation {hi}, refused: {e:?}"));
            assert!(back.is_some() && done.work.whole == 0, "{name}: at its least reservation {hi}, not in the cells: {:?}", done.work);
            if given.is_some() {
                assert!(hi <= reserved, "{name}: the reservation of the replay handed the index ({reserved}) is under the least it runs in ({hi})");
            }
            println!(
                "{TIGHT_REPORT} {}",
                json!({ "coast": name, "handed": given.is_some(), "reserved": reserved, "least": hi, "index": index, "back": back.as_ref().map(OutlineCells::heap_bytes), "charged": done.peak_bytes, "peak": peak })
            );
        }
    }
}

/// The line [`handed_deep_edits`]' tight variants report on.
const TIGHT_REPORT: &str = "tight-edit:";

/// A comb of 500 straight teeth as long as [`m0::world`]'s (a vertex at each corner only), settled
/// into the base: 2,002 vertices whose cell index holds about 3.6 KB a vertex, 7.2 MB, more than a
/// step through the whole ring is reserved. Handed that index, a deep edit's reservation is mostly
/// the index itself (#341's tight variant).
fn straight_comb_world() -> (Session, fantasymapcraft_base::ObjectId) {
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Outline, Painted, PolygonEntry};
    use fantasymapcraft_geom::{BooleanBudget, MultiPolygon};
    let (comb, coast) = m0::world_of(|bk, limits| {
        let (mu, pitch, teeth) = (m0::MU, m0::PITCH, 500);
        let mut ring = Vec::new();
        for t in 0..teeth {
            let (y0, y1) = (t * pitch * mu, (t * pitch + pitch / 2) * mu);
            ring.extend([GridPoint::new(0, y0), GridPoint::new(4_096 * mu, y0), GridPoint::new(4_096 * mu, y1), GridPoint::new(0, y1)]);
        }
        ring.extend([GridPoint::new(-128 * mu, teeth * pitch * mu), GridPoint::new(-128 * mu, -64 * mu)]);
        let body = MultiPolygon::from_loops(&[ring], limits, &BooleanBudget::default()).unwrap();
        let fill = Entry::polygon(PolygonEntry {
            id: bk.ids.allocate().unwrap(),
            brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
            seed: fantasymapcraft_base::Seed(3),
            mode: Mode::Add,
            body,
            tips: None,
        })
        .unwrap();
        let outline = fantasymapcraft_engine::apply_entry(&Outline::empty(), &fill, None, fantasymapcraft_base::Mu(0.5), limits).unwrap().outline;
        Painted { base: None, entries: vec![fill], outline }
    });
    settled(stack_of(&comb, coast).outline)
}

/// [`handed_deep_edits`]' reshape: the stroke moved to a zigzag of 4 legs 60 map units long, 80
/// below the square's lower edge: an island of its own, a ring the index did not hold.
const LONG_REDRAW: DeepCase = DeepCase::Redraw { legs: 4, along: 60.0, across: 30.0 };

/// Paints a land stroke along `path` on `coast` through its tail (`StrokeSession`), the scheduler
/// working after each batch, then seals and commits it: the scheduler keeps the coast's cell index.
fn tail_stroke(s: &mut Session, coast: fantasymapcraft_base::ObjectId, path: &[(f64, f64)]) {
    use fantasymapcraft_base::{Parallel, Sample, Tool};
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Mode};
    use fantasymapcraft_engine::{StrokeSession, StrokeStart, StrokeTarget, WorkBudget};
    struct InOrder;
    impl Parallel for InOrder {
        fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
            (0..n).for_each(job);
        }
    }
    let ui = Authority::without_files(Caller::Ui);
    let start = StrokeStart {
        target: StrokeTarget::Object(coast),
        brush: BrushRef { id: BrushId::new("land-rough").unwrap(), version: 1 },
        mode: Mode::Add,
        device: Device::Mouse,
        seed: None,
        roughness: None,
    };
    let mut stroke = StrokeSession::begin(s, start, &ui).unwrap();
    let mut points = vec![path[0]];
    for w in path.windows(2) {
        let n = ((w[1].0 - w[0].0).abs().max((w[1].1 - w[0].1).abs()) / 4.0).ceil().max(1.0) as usize;
        points.extend((1..=n).map(|i| (w[0].0 + (w[1].0 - w[0].0) * i as f64 / n as f64, w[0].1 + (w[1].1 - w[0].1) * i as f64 / n as f64)));
    }
    let samples: Vec<Sample> = points
        .iter()
        .enumerate()
        .map(|(i, &(x, y))| Sample { t_ms: 8.0 * i as f64, x, y, scale: m0::LAND_SCALE, pressure: None, tilt: None, twist: None, tool: Tool::Mouse })
        .collect();
    for batch in samples.chunks(8) {
        stroke.push(s, batch).unwrap();
        s.work(&InOrder, WorkBudget::default()).unwrap();
    }
    let tx = stroke.tx();
    stroke.seal(s).unwrap();
    for _ in 0..8 {
        s.work(&InOrder, WorkBudget::default()).unwrap();
    }
    assert!(s.settle().iter().any(|c| c.tx() == tx), "the tail stroke committed");
}

/// A world session as `m0::world`'s whose land is the chunk-patch kill workload's lake coast
/// (`tests/it/durability/outline.rs`): one polygon fill of a crenellated coast of `vertices`
/// vertices along y = 0, a vertex every 4 quanta, land below it, with a lake in it and an island
/// off it, its outline the fill's polygon as it is (review of T3, round 4: a fill whose outline
/// as a step of a replay is far larger than the stack's once strokes cross it).
fn lake_world(vertices: i64) -> (Session, fantasymapcraft_base::ObjectId) {
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Outline, Owner, OwnerInterval, OwnerSpan, Painted, PolygonEntry};
    use fantasymapcraft_geom::{MultiPolygon, Polygon, Ring};
    m0::world_of(|bk, limits| {
        let square = |x: i64, y: i64, s: i64| Ring::new([(x, y), (x + s, y), (x + s, y + s), (x, y + s)].map(|(x, y)| GridPoint::new(x, y)), limits).unwrap();
        let mut points = vec![GridPoint::new(-8, -400_000), GridPoint::new(4 * vertices, -400_000)];
        points.extend((0..vertices).rev().map(|i| GridPoint::new(4 * i, (i % 2) * 32)));
        let coast = Ring::new(points, limits).unwrap();
        let body = MultiPolygon::new([Polygon::new(coast, [square(4_000, -300_000, 4_000)]), Polygon::new(square(-1_000_000, -300_000, 8_000), [])]);
        let entry = bk.ids.allocate().unwrap();
        let mut segment = 0u32;
        let spans = body
            .rings()
            .map(|r| {
                r.points()
                    .iter()
                    .map(|&from| {
                        segment += 1;
                        OwnerSpan { from, interval: OwnerInterval { owner: Owner::Entry(entry), segment: segment - 1, t: [0.0, 1.0] } }
                    })
                    .collect()
            })
            .collect();
        let outline = Outline::new(body.clone(), spans).unwrap();
        let fill = Entry::polygon(PolygonEntry {
            id: entry,
            brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
            seed: fantasymapcraft_base::Seed(9),
            mode: Mode::Add,
            body,
            tips: None,
        })
        .unwrap();
        Painted { base: None, entries: vec![fill], outline }
    })
}

/// A coast of [`run_deep_edits`], its land and the deep edits run on it (index, edit).
struct DeepWorld {
    name: String,
    session: Session,
    coast: fantasymapcraft_base::ObjectId,
    edits: Vec<(usize, DeepCase)>,
}

/// The deep edits [`run_deep_edits`] runs.
const DEEP_EDITS: usize = 24;

/// P1b-T3 (review of T3, verify round, option (c); round 4): ordinary deep edits replay within
/// the reservation their commands reported, counted by the process's allocator under a hard limit
/// of exactly that reservation, every phase included (the bodies, each step's boolean, the
/// checkpoints, the final sharing, the result's entries): deletes and reshapes of strokes deep in
/// a stack of sixteen on comb coasts of 3,000, 15,000 and 60,000 vertices (that one also settled
/// into the base, the replay then starting from a checkpoint: since D146 PR 2 its reservation
/// follows what the replay touches, not the coast), a stroke redrawn longer, as
/// hatching and as [`ZIGZAG`], and deletes on the kill workload's lake coast (a polygon fill
/// under the edit, its outline as a step far larger than the final one); and handed the index the
/// scheduler keeps ([`handed_deep_edits`], D146 PR 4), then at the least reservation at which the
/// replay hands an index back, handed one or none (#341's tight variants). The copy bound itself
/// is checked directly by
/// [`outline_region_copy_fits_its_bound`]. Since #271b each step's
/// boolean and each body's union run capped at what is left of the reservation, which reserves
/// their bounds (`hold::deep`): none of these is refused. [`ZIGZAG`] is admitted by its command,
/// its reservation past the stroke's moved one by at least the bytes of the body it made (its
/// replacement's body reserved from the edit, not from the old entry). The commands replay
/// inline at their commits; the scheduler's admission against the room is not run here
/// (`engine/it::edit::a_deep_edits_replay_is_reserved_against_the_room_before_it_runs`). The
/// reservation's stated overshoot is not used by these edits. A child process of its own
/// ([`run_deep_edits`]): an allocation past the limit aborts it.
#[test]
fn ordinary_deep_edits_replay_within_their_reservation() {
    const TEST: &str = "ordinary_deep_edits_replay_within_their_reservation";
    if std::env::var_os(CHILD).is_some() {
        run_deep_edits();
        return;
    }
    let (code, stdout, stderr) = fantasymapcraft_testkit::kill::process::run_test_alone(TEST, CHILD).unwrap();
    assert_eq!(code, Some(0), "the child failed (an allocation past a reservation aborts it)\n{stdout}\n{stderr}");
    let reports: Vec<Value> = stdout.lines().filter_map(|l| l.split_once(DEEP_REPORT)).filter_map(|(_, r)| serde_json::from_str(r.trim()).ok()).collect();
    assert_eq!(reports.len(), DEEP_EDITS, "every edit reported\n{stdout}");
    for r in &reports {
        let _ = writeln!(std::io::stderr(), "deep edit: {r}");
    }
    let tight = stdout.lines().filter_map(|l| l.split_once(TIGHT_REPORT)).inspect(|(_, r)| eprintln!("tight: {}", r.trim())).count();
    assert_eq!(tight, 6, "every tight variant reported\n{stdout}");
    // The zigzag's reservation is past the moved stroke's by its body at least: reserved from the
    // edit, not from the entry it replaces.
    let of = |edit: &str| reports.iter().find(|r| r["coast"] == "comb 3000, a zigzag" && r["edit"].as_str().is_some_and(|e| e.starts_with(edit)));
    let (moved, zigzag) = (of("Reshape").and_then(|r| r["reserved"].as_u64()), of("Redraw"));
    let (Some(moved), Some(long), Some(body)) = (moved, zigzag.and_then(|r| r["reserved"].as_u64()), zigzag.and_then(|r| r["body"].as_u64())) else {
        panic!("the zigzag and the move reported\n{stdout}")
    };
    assert!(long >= moved + body, "the zigzag's reservation {long} does not cover its body ({body} bytes) past the moved stroke's {moved}");
}

/// #418: when the index cannot be built, the whole-ring owner and outline phase
/// must refuse within the same reservation, including on a coast with many spans per edge.
#[test]
fn a_whole_ring_step_stays_within_its_reservation() {
    use fantasymapcraft_brush_model::Mode;
    use fantasymapcraft_derive::{Budget, Work};
    use fantasymapcraft_engine::{EntryContext, EntryEdit, brush_recipe, edit_entry};
    const TEST: &str = "a_whole_ring_step_stays_within_its_reservation";
    if std::env::var_os(CHILD).is_none() {
        let (code, stdout, stderr) = fantasymapcraft_testkit::kill::process::run_test_alone(TEST, CHILD).unwrap();
        assert_eq!(code, Some(0), "the child failed (an allocation past a reservation aborts it)\n{stdout}\n{stderr}");
        return;
    }
    // A square across the corner at the staircase's middle step.
    let corner = 500 * STAIR_MU;
    let body = rect_mu(corner - 4, corner - 20, corner + 20, corner + 4);
    let (s, coast) = fills_world(staircase(1_000, 4), vec![(rect_mu(-6_000, -40, -5_960, -20), Mode::Add), (body.clone(), Mode::Add)]);
    let p = stack_of(&s, coast);
    let base = &p.base.as_ref().unwrap().outline;
    let limits = s.map().unwrap().meta().limits;
    let packs = s.packs().to_vec();
    let recipes = |b: &fantasymapcraft_brush_model::BrushRef| brush_recipe(&packs, &[], b);
    // The far fill deleted, replayed alone within `max_bytes`, under a hard limit of it when `hard`.
    let run = |max_bytes: u64, hard: bool| {
        let cx = EntryContext { recipes: &recipes, min_feature: fantasymapcraft_base::Mu(0.5), limits, max_bytes, bounds: 0 };
        let mut checkpoints = fantasymapcraft_region::Checkpoints::new(base);
        let go = CancelToken::new();
        let mut work = Work::new(Budget::default(), &go, &NoProgress);
        let before = ALLOC.allocated();
        if hard {
            ALLOC.set_limit(before + usize::try_from(max_bytes).unwrap()).unwrap();
        }
        let done = edit_entry(&p, 0, EntryEdit::Delete, &cx, &mut checkpoints, &mut work);
        ALLOC.set_limit(usize::MAX).unwrap();
        done
    };
    let expected = fantasymapcraft_region::stack_apply(base, &body, Mode::Add, p.entries[1].id(), &limits, &Default::default()).unwrap().outline;
    let roomy = run(u64::MAX, false).unwrap();
    assert_eq!(roomy.work.whole, 0, "with no cap, the step goes in the cells: {:?}", roomy.work);
    assert!(roomy.painted.outline == expected, "with no cap, the replay gives another outline than the whole ring");
    let mut refused = 0;
    let mut succeeded = 0;
    let mut whole = 0;
    // Below the index build cost, these caps bind the whole-ring owner phase;
    // require both refusals and successful whole-ring steps so this cannot drift silently.
    for cap in (700_000..=1_700_000).step_by(25_000).chain([2_500_000, 8_000_000]) {
        match run(cap, true) {
            Ok(d) => {
                assert!(d.painted.outline == expected, "at {cap}: differs from uncapped");
                succeeded += 1;
                whole += usize::from(d.work.whole > 0 && d.work.indexed == 0);
            }
            Err(e) => {
                let (needed, reserved) = refusal_bytes(&fantasymapcraft_base::Explain::message(&e).english());
                assert!(reserved == cap && needed > cap, "at {cap}: refused for {needed} past {reserved}");
                refused += 1;
            }
        }
    }
    assert!(refused > 0, "no cap bound the replay");
    assert!(succeeded > 0 && whole > 0, "with room the whole-ring replay never succeeded");
}

/// #419: the hostile cap sweep reaches final result sharing on large, span-heavy coasts.
/// Every allocation through `edit_entry`'s return must fit the cap, and every refusal must name
/// its need honestly. On main, the 4,003-vertex/four-span case aborts at 5,400,000 bytes
/// in the final `to_spans` copy (one allocation of 1,283,072 bytes).
#[test]
fn a_large_deep_edit_finishes_within_its_reservation() {
    use fantasymapcraft_brush_model::Mode;
    use fantasymapcraft_derive::{Budget, Work};
    use fantasymapcraft_engine::{EntryContext, EntryEdit, brush_recipe, edit_entry};
    const TEST: &str = "a_large_deep_edit_finishes_within_its_reservation";
    if std::env::var_os(CHILD).is_none() {
        let (code, stdout, stderr) = fantasymapcraft_testkit::kill::process::run_test_alone(TEST, CHILD).unwrap();
        assert_eq!(code, Some(0), "the child failed (an allocation past a reservation aborts it)\n{stdout}\n{stderr}");
        return;
    }
    for (steps, spans, scale) in [(2_000, 4, 1), (4_000, 8, 3)] {
        // A square across the corner at the staircase's middle step.
        let corner = (steps / 2) * STAIR_MU;
        let body = rect_mu(corner - 4, corner - 20, corner + 20, corner + 4);
        let (s, coast) = fills_world(staircase(steps, spans), vec![(rect_mu(-6_000, -40, -5_960, -20), Mode::Add), (body.clone(), Mode::Add)]);
        let p = stack_of(&s, coast);
        let base = &p.base.as_ref().unwrap().outline;
        let limits = s.map().unwrap().meta().limits;
        let packs = s.packs().to_vec();
        let recipes = |b: &fantasymapcraft_brush_model::BrushRef| brush_recipe(&packs, &[], b);
        // The far fill deleted, replayed alone within `max_bytes`, under a hard limit of it when `hard`.
        let run = |max_bytes: u64, hard: bool| {
            let cx = EntryContext { recipes: &recipes, min_feature: fantasymapcraft_base::Mu(0.5), limits, max_bytes, bounds: 0 };
            let mut checkpoints = fantasymapcraft_region::Checkpoints::new(base);
            let go = CancelToken::new();
            let mut work = Work::new(Budget::default(), &go, &NoProgress);
            let before = ALLOC.allocated();
            if hard {
                ALLOC.set_limit(before + usize::try_from(max_bytes).unwrap()).unwrap();
            }
            let done = edit_entry(&p, 0, EntryEdit::Delete, &cx, &mut checkpoints, &mut work);
            ALLOC.set_limit(usize::MAX).unwrap();
            done
        };
        let expected = fantasymapcraft_region::stack_apply(base, &body, Mode::Add, p.entries[1].id(), &limits, &Default::default()).unwrap().outline;
        let roomy = run(u64::MAX, false).unwrap();
        assert_eq!(roomy.work.whole, 0, "with no cap, the step goes in the cells: {:?}", roomy.work);
        assert!(roomy.painted.outline == expected, "with no cap, the replay gives another outline than the whole ring");
        let mut refused = 0;
        let mut succeeded = 0;
        let mut whole = 0;
        // Exercise low refusals, whole-ring fallbacks and the transition to retaining the index
        // beside final sharing. The allocator cap stays active until the command returns.
        for cap in (1_000_000..=8_000_000).step_by(100_000).map(|cap| cap * scale) {
            match run(cap, true) {
                Ok(d) => {
                    assert!(d.painted.outline == expected, "at {cap}: differs from uncapped");
                    assert!(d.peak_bytes <= cap, "reported peak {} past {cap}", d.peak_bytes);
                    succeeded += 1;
                    whole += usize::from(d.work.whole > 0 && d.work.indexed == 0);
                }
                Err(e) => {
                    let (needed, reserved) = refusal_bytes(&fantasymapcraft_base::Explain::message(&e).english());
                    assert!(reserved == cap && needed > cap, "at {cap}: refused for {needed} past {reserved}");
                    refused += 1;
                }
            }
        }
        assert!(refused > 0, "no cap bound the replay");
        assert!(succeeded > 0, "with room the replay never succeeded");
        if spans == 4 {
            assert!(whole > 0, "the four-span sweep reached no successful whole-ring fallback");
        }
    }
}

/// #419 review: small rings must fit admission, and sharing's bound must follow allocation.
#[test]
fn sharing_charges_follow_allocations_for_islands() {
    sharing_charge_case("sharing_charges_follow_allocations_for_islands", true);
}

#[test]
fn sharing_charges_follow_allocations_for_a_coast() {
    sharing_charge_case("sharing_charges_follow_allocations_for_a_coast", false);
}

fn sharing_charge_case(test: &str, small_rings: bool) {
    use fantasymapcraft_brush_model::Mode;
    use fantasymapcraft_derive::{Budget, Work};
    use fantasymapcraft_engine::{EntryContext, EntryEdit, brush_recipe, edit_entry};
    if std::env::var_os(CHILD).is_none() {
        let (code, stdout, stderr) = fantasymapcraft_testkit::kill::process::run_test_alone(test, CHILD).unwrap();
        println!("{stdout}");
        assert_eq!(code, Some(0), "{stderr}");
        return;
    }
    let limits = fantasymapcraft_base::Limits::default();
    let loops: Vec<_> = (0..1000)
        .map(|i| {
            let x = i * 10 * m0::MU;
            vec![GridPoint::new(x, 0), GridPoint::new(x + m0::MU, 0), GridPoint::new(x, m0::MU)]
        })
        .collect();
    let islands = fantasymapcraft_geom::MultiPolygon::from_loops(&loops, &limits, &Default::default()).unwrap();
    let islands = fantasymapcraft_region::stack_apply(
        &fantasymapcraft_brush_model::Outline::empty(),
        &islands,
        Mode::Add,
        fantasymapcraft_base::ObjectId::from_raw(1).unwrap(),
        &limits,
        &Default::default(),
    )
    .unwrap()
    .outline;
    for (name, base) in if small_rings { vec![("islands", islands)] } else { vec![("coast", staircase(4000, 8))] } {
        let body = rect_mu(-6000, -40, -5960, -20);
        let (mut session, coast) = fills_world(base, vec![(body.clone(), Mode::Add), (rect_mu(-5000, -40, -4960, -20), Mode::Add)]);
        let p = stack_of(&session, coast);
        let r = Registry::with_all_tools().unwrap();
        let report = m0::deep_edit(&r, &mut session, coast, p.entries[0].id(), "delete", 0).unwrap();
        let reserved = report.value["reserved_bytes"].as_u64().unwrap();
        let packs = session.packs().to_vec();
        let recipes = |b: &fantasymapcraft_brush_model::BrushRef| brush_recipe(&packs, &[], b);
        let cx = EntryContext { recipes: &recipes, min_feature: fantasymapcraft_base::Mu(0.5), limits, max_bytes: reserved, bounds: 0 };
        let mut checkpoints = fantasymapcraft_region::Checkpoints::new(&p.base.as_ref().unwrap().outline);
        let go = CancelToken::new();
        let mut work = Work::new(Budget::default(), &go, &NoProgress);
        let before = ALLOC.allocated();
        ALLOC.set_limit(before + usize::try_from(reserved).unwrap()).unwrap();
        let done = edit_entry(&p, 0, EntryEdit::Delete, &cx, &mut checkpoints, &mut work);
        ALLOC.set_limit(usize::MAX).unwrap();
        let done = done.unwrap();
        let fresh = done.painted.outline.clone();
        // Raise the baseline to the previous high-water mark so this phase has its own peak.
        let padding = vec![0u8; ALLOC.max_allocated().saturating_sub(ALLOC.allocated()) + 1024];
        let before = ALLOC.allocated();
        let (shared, charge) = fresh.reshare_within(&p.outline, u64::MAX).unwrap();
        let measured = (ALLOC.max_allocated() - before) as u64;

        println!("{name}: measured={measured} charge={charge} engine_reservation={reserved}");
        assert!(charge >= measured, "{name}: undercharged");
        assert!(charge <= measured * 5, "{name}: charge too loose");

        assert!(shared == fresh);
        drop(padding);
    }
}

/// #418 P2-1: long diagonal sources populate thousands of buckets. A hard-capped
/// child must refuse by its bound or give the uncapped result throughout the sweep.
#[test]
fn diagonal_resolver_buckets_stay_within_the_reservation() {
    use fantasymapcraft_brush_model::Mode;
    use fantasymapcraft_derive::{Budget, Work};
    use fantasymapcraft_engine::{EntryContext, EntryEdit, brush_recipe, edit_entry};
    const TEST: &str = "diagonal_resolver_buckets_stay_within_the_reservation";
    if std::env::var_os(CHILD).is_none() {
        let (code, stdout, stderr) = fantasymapcraft_testkit::kill::process::run_test_alone(TEST, CHILD).unwrap();
        assert_eq!(code, Some(0), "the child failed (an allocation past a reservation aborts it)\n{stdout}\n{stderr}");
        return;
    }
    // The old diagonal covers thousands of dirty-area buckets, despite having
    // only one source. Low caps force the replay through the whole ring.
    let limits = fantasymapcraft_base::Limits::default();
    let triangle = fantasymapcraft_geom::MultiPolygon::from_loops(
        &[vec![GridPoint::new(-2000 * m0::MU, -2000 * m0::MU), GridPoint::new(2000 * m0::MU, 2000 * m0::MU), GridPoint::new(-2000 * m0::MU, 2000 * m0::MU)]],
        &limits,
        &Default::default(),
    )
    .unwrap();
    let base = fantasymapcraft_region::stack_apply(
        &fantasymapcraft_brush_model::Outline::empty(),
        &triangle,
        Mode::Add,
        fantasymapcraft_base::ObjectId::from_raw(1).unwrap(),
        &limits,
        &Default::default(),
    )
    .unwrap()
    .outline;
    let body = rect_mu(-1000, -1000, 1000, 1000);
    let (s, coast) = fills_world(base, vec![(rect_mu(-6000, -40, -5960, -20), Mode::Add), (body.clone(), Mode::Add)]);
    let p = stack_of(&s, coast);
    let base = &p.base.as_ref().unwrap().outline;
    let limits = s.map().unwrap().meta().limits;
    let packs = s.packs().to_vec();
    let recipes = |b: &fantasymapcraft_brush_model::BrushRef| brush_recipe(&packs, &[], b);
    // The far fill deleted, replayed alone within `max_bytes`, under a hard limit of it when `hard`.
    let run = |max_bytes: u64, hard: bool| {
        let cx = EntryContext { recipes: &recipes, min_feature: fantasymapcraft_base::Mu(0.5), limits, max_bytes, bounds: 0 };
        let mut checkpoints = fantasymapcraft_region::Checkpoints::new(base);
        let go = CancelToken::new();
        let mut work = Work::new(Budget::default(), &go, &NoProgress);
        let before = ALLOC.allocated();
        if hard {
            ALLOC.set_limit(before + usize::try_from(max_bytes).unwrap()).unwrap();
        }
        let done = edit_entry(&p, 0, EntryEdit::Delete, &cx, &mut checkpoints, &mut work);
        ALLOC.set_limit(usize::MAX).unwrap();
        done
    };
    let expected = fantasymapcraft_region::stack_apply(base, &body, Mode::Add, p.entries[1].id(), &limits, &Default::default()).unwrap().outline;
    let roomy = run(u64::MAX, false).unwrap();
    assert!(roomy.painted.outline == expected, "with no cap, the replay gives another outline than the whole ring");
    let mut refused = 0;
    let mut succeeded = 0;
    let mut whole = 0;
    // The low end cannot hold the index and exposes bucket growth in the whole-ring
    // fallback; the upper end admits it. Both refusal and whole-ring success are required.
    for cap in (10_000..=1_000_000).step_by(10_000).chain([2_000_000]) {
        match run(cap, true) {
            Ok(d) => {
                assert!(d.painted.outline == expected, "at {cap}: differs from uncapped");
                succeeded += 1;
                whole += usize::from(d.work.whole > 0 && d.work.indexed == 0);
            }
            Err(e) => {
                let (needed, reserved) = refusal_bytes(&fantasymapcraft_base::Explain::message(&e).english());
                assert!(reserved == cap && needed > cap, "at {cap}: refused for {needed} past {reserved}");
                refused += 1;
            }
        }
    }
    assert!(refused > 0, "no cap bound the replay");
    assert!(succeeded > 0 && whole > 0, "with room the whole-ring replay never succeeded");
}

/// #402: a step in the cells whose splice, not its boolean, is what passes its room. A settled
/// coast of 2,003 vertices ([`staircase`], every edge with four owner spans) under two fills, one
/// far away, which is deleted, and a small square across one of its corners, which the replay
/// applies again in the cells after it builds its index. The square's boolean reads a few edges,
/// but the splice that makes the next version reads and copies the vertices and spans within a
/// window of the change, hundreds of each, past what the step has left beside the index. From the
/// least reservation at which the replay builds its index (found with no limit), the replay alone
/// (`edit_entry`, from no checkpoint) runs under a hard allocator limit of exactly its reservation
/// at rising reservations, until its step goes in the cells: an allocation past the limit aborts
/// the child. Each gives the outline the replay gives with no cap, which is the whole ring's
/// (`stack_apply`); below that, through the whole ring after the splice was refused by what it is
/// charged before it allocates (without the charge, the first one aborts in the splice).
#[test]
fn a_splice_past_what_its_step_has_left_falls_back_within_the_reservation() {
    use fantasymapcraft_brush_model::Mode;
    use fantasymapcraft_derive::{Budget, Work};
    use fantasymapcraft_engine::{EntryContext, EntryEdit, brush_recipe, edit_entry};
    const TEST: &str = "a_splice_past_what_its_step_has_left_falls_back_within_the_reservation";
    if std::env::var_os(CHILD).is_none() {
        let (code, stdout, stderr) = fantasymapcraft_testkit::kill::process::run_test_alone(TEST, CHILD).unwrap();
        assert_eq!(code, Some(0), "the child failed (an allocation past a reservation aborts it)\n{stdout}\n{stderr}");
        return;
    }
    // A square across the corner at the staircase's middle step.
    let corner = 500 * STAIR_MU;
    let body = rect_mu(corner - 4, corner - 20, corner + 20, corner + 4);
    let (s, coast) = fills_world(staircase(1_000, 4), vec![(rect_mu(-6_000, -40, -5_960, -20), Mode::Add), (body.clone(), Mode::Add)]);
    let p = stack_of(&s, coast);
    let base = &p.base.as_ref().unwrap().outline;
    let limits = s.map().unwrap().meta().limits;
    let packs = s.packs().to_vec();
    let recipes = |b: &fantasymapcraft_brush_model::BrushRef| brush_recipe(&packs, &[], b);
    // The far fill deleted, replayed alone within `max_bytes`, under a hard limit of it when `hard`.
    let run = |max_bytes: u64, hard: bool| {
        let cx = EntryContext { recipes: &recipes, min_feature: fantasymapcraft_base::Mu(0.5), limits, max_bytes, bounds: 0 };
        let mut checkpoints = fantasymapcraft_region::Checkpoints::new(base);
        let go = CancelToken::new();
        let mut work = Work::new(Budget::default(), &go, &NoProgress);
        let before = ALLOC.allocated();
        if hard {
            ALLOC.set_limit(before + usize::try_from(max_bytes).unwrap()).unwrap();
        }
        let done = edit_entry(&p, 0, EntryEdit::Delete, &cx, &mut checkpoints, &mut work);
        ALLOC.set_limit(usize::MAX).unwrap();
        done
    };
    let expected = fantasymapcraft_region::stack_apply(base, &body, Mode::Add, p.entries[1].id(), &limits, &Default::default()).unwrap().outline;
    let roomy = run(u64::MAX, false).unwrap();
    assert_eq!(roomy.work.whole, 0, "with no cap, the step goes in the cells: {:?}", roomy.work);
    assert!(roomy.painted.outline == expected, "with no cap, the replay gives another outline than the whole ring");
    // The least reservation at which the replay builds its index.
    let builds = |cap: u64| run(cap, false).is_ok_and(|d| d.work.indexed > 0);
    let (mut lo, mut hi) = (0u64, 1u64 << 32);
    assert!(builds(hi), "the replay builds no index at {hi}");
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if builds(mid) { hi = mid } else { lo = mid }
    }
    let (mut fell_back, mut in_cells) = (0, None);
    for cap in (0..64).map(|k| hi + k * hi.div_ceil(32)) {
        match run(cap, true) {
            Ok(d) => {
                assert!(d.painted.outline == expected, "at {cap}: another outline than the whole ring's");
                if d.work.whole == 0 {
                    in_cells = Some(cap);
                    break;
                }
                if d.work.indexed > 0 {
                    fell_back += 1;
                }
            }
            Err(e) => {
                let (needed, reserved) = refusal_bytes(&fantasymapcraft_base::Explain::message(&e).english());
                assert!(reserved == cap && needed > cap, "at {cap}: refused for {needed} past {reserved}");
            }
        }
    }
    assert!(fell_back > 0, "no reservation from {hi} built the index and went through the whole ring");
    assert!(in_cells.is_some(), "no reservation from {hi} took the step in the cells");
}

/// The side of a [`staircase`]'s steps, in map units.
const STAIR_MU: i64 = 16;

/// A coast whose ring climbs `steps` steps of [`STAIR_MU`] (every vertex a corner, a few to a cell
/// of the index) and closes by two long edges, `spans` owner spans on every edge.
fn staircase(steps: i64, spans: i64) -> fantasymapcraft_brush_model::Outline {
    use fantasymapcraft_brush_model::{Outline, Owner, OwnerInterval, OwnerSpan};
    let (mu, side) = (m0::MU, STAIR_MU * m0::MU);
    let mut ring = vec![GridPoint::new(0, 0)];
    for i in 0..steps {
        ring.extend([GridPoint::new((i + 1) * side, i * side), GridPoint::new((i + 1) * side, (i + 1) * side)]);
    }
    ring.extend([GridPoint::new(-64 * mu, steps * side), GridPoint::new(-64 * mu, -64 * mu)]);
    let region =
        fantasymapcraft_geom::MultiPolygon::from_loops(&[ring], &fantasymapcraft_base::Limits::default(), &fantasymapcraft_geom::BooleanBudget::default())
            .unwrap();
    let owner = Owner::Entry(fantasymapcraft_base::ObjectId::from_raw(1).unwrap());
    let lists = region
        .rings()
        .map(|r| {
            let points = r.points();
            let mut out = Vec::new();
            for (segment, (&a, &b)) in points.iter().zip(points.iter().cycle().skip(1)).enumerate() {
                for j in 0..spans {
                    let from = GridPoint::new(a.x + (b.x - a.x) * j / spans, a.y + (b.y - a.y) * j / spans);
                    let t = [j as f64 / spans as f64, (j + 1) as f64 / spans as f64];
                    out.push(OwnerSpan { from, interval: OwnerInterval { owner, segment: u32::try_from(segment).unwrap(), t } });
                }
            }
            out
        })
        .collect();
    Outline::new(region, lists).unwrap()
}

/// The land stack of `coast`.
fn stack_of(s: &Session, coast: fantasymapcraft_base::ObjectId) -> fantasymapcraft_brush_model::Painted {
    match s.map().unwrap().object(coast).unwrap().payload() {
        fantasymapcraft_doc::Payload::Painted { painted, .. } => painted.clone(),
        _ => unreachable!(),
    }
}

/// The reservation a deep edit's refusal past it names (`engine::REPLAY_PAST_RESERVATION`:
/// "… ({needed} bytes, past {reserved}); …"), and what it needed.
fn refusal_bytes(said: &str) -> (u64, u64) {
    let number = |s: &str| s.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<u64>().ok();
    let needed = said.split_once("than was set aside for it (").and_then(|(_, r)| number(r));
    let reserved = said.split_once("bytes, past ").and_then(|(_, r)| number(r));
    match (needed, reserved) {
        (Some(n), Some(r)) => (n, r),
        _ => panic!("not a refusal past a reservation: {said}"),
    }
}

/// The deep edit `edit` of entry `k` of `p` (the stack of `s`'s object) alone (`edit_entry`, from
/// no checkpoint: every step), its context's reservation `reserved`, under a hard limit of exactly
/// that above what was allocated before it (an allocation past it aborts the process): its result
/// and the most it allocated, when it raised the high-water mark.
fn alone(
    s: &Session,
    p: &fantasymapcraft_brush_model::Painted,
    k: usize,
    edit: fantasymapcraft_engine::EntryEdit,
    reserved: u64,
) -> (Result<fantasymapcraft_engine::EntryEdited, fantasymapcraft_engine::ToolError>, Option<usize>) {
    alone_within(s, p, k, edit, reserved, reserved)
}

/// [`alone`] under a hard limit of `limit` above what was allocated before it.
fn alone_within(
    s: &Session,
    p: &fantasymapcraft_brush_model::Painted,
    k: usize,
    edit: fantasymapcraft_engine::EntryEdit,
    reserved: u64,
    limit: u64,
) -> (Result<fantasymapcraft_engine::EntryEdited, fantasymapcraft_engine::ToolError>, Option<usize>) {
    use fantasymapcraft_derive::{Budget, Work};
    use fantasymapcraft_engine::{EntryContext, brush_recipe, edit_entry};
    let packs = s.packs().to_vec();
    let recipes = |b: &fantasymapcraft_brush_model::BrushRef| brush_recipe(&packs, &[], b);
    let meta = s.map().unwrap().meta().clone();
    let cx =
        EntryContext { recipes: &recipes, min_feature: fantasymapcraft_base::Mu(meta.min_feature_mu), limits: meta.limits, max_bytes: reserved, bounds: 0 };
    let base = p.base.as_ref().map_or_else(fantasymapcraft_brush_model::Outline::empty, |b| b.outline.clone());
    let mut checkpoints = fantasymapcraft_region::Checkpoints::new(&base);
    let go = CancelToken::new();
    let mut work = Work::new(Budget::default(), &go, &NoProgress);
    let before = ALLOC.allocated();
    let high_before = ALLOC.max_allocated();
    ALLOC.set_limit(before + usize::try_from(limit).unwrap()).unwrap();
    let done = edit_entry(p, k, edit, &cx, &mut checkpoints, &mut work);
    ALLOC.set_limit(usize::MAX).unwrap();
    let high = ALLOC.max_allocated();
    (done, (high > high_before).then(|| high - before))
}

/// The line a refused deep edit's child reports on.
const REFUSED_REPORT: &str = "refused-edit:";

/// Asserts that the deep edit `edit` of entry `k` of `p` alone (`alone`), its reservation
/// `reserved`, is refused past it by name, under a hard limit of it; reports
/// `{case, reserved, needed, peak}`; gives what it needed.
fn refused_under(case: &str, s: &Session, p: &fantasymapcraft_brush_model::Painted, k: usize, edit: fantasymapcraft_engine::EntryEdit, reserved: u64) -> u64 {
    let (done, peak) = alone(s, p, k, edit, reserved);
    let needed = match done {
        Err(fantasymapcraft_engine::ToolError::Failed(m)) if m.english().contains("working memory") => refusal_bytes(&m.english()).0,
        other => panic!("{case}: the edit alone was not refused past its reservation of {reserved}: {:?}", other.map(|d| d.peak_bytes)),
    };
    println!("{REFUSED_REPORT} {}", json!({ "case": case, "reserved": reserved, "needed": needed, "peak": peak }));
    needed
}

/// A reservation under a body's or a step's edge term (`geom::BYTES_PER_EDGE` an input edge) but
/// above everything else these edits hold before it: the edge term is refused before the bound is
/// counted, whose counting alone allocates up to about 200 B an edge (#277), past this.
const UNDER_THE_EDGE_TERM: u64 = 4 << 20;

/// The rows of #277's long edges (`testkit/tests/geom_memory`): a serpentine of `edges` edges whose
/// rows run 4,096 map units across, so that past 32,000 segments the boolean's column layout keeps
/// a fragment per edge per column, about √n columns.
fn serpentine(edges: i64) -> Vec<GridPoint> {
    let mu = m0::MU;
    let rows = (edges - 2) / 2;
    let mut points: Vec<GridPoint> = (0..rows)
        .flat_map(|r| {
            let (l, r_) = (GridPoint::new(0, r * 4 * mu), GridPoint::new(4096 * mu, r * 4 * mu));
            if r % 2 == 0 { [l, r_] } else { [r_, l] }
        })
        .collect();
    points.extend([GridPoint::new(-2 * mu, rows * 4 * mu), GridPoint::new(-2 * mu, -2 * mu)]);
    points
}

/// A world session whose land is three polygon fills: the long-edge serpentine of `edges` edges,
/// then two squares across its first rows; its outline their fold.
fn serpentine_world(edges: i64) -> (Session, fantasymapcraft_base::ObjectId) {
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Outline, Painted, PolygonEntry};
    use fantasymapcraft_geom::{MultiPolygon, Polygon, Ring};
    m0::world_of(|bk, limits| {
        let mu = m0::MU;
        let square = |x: i64, s: i64| {
            let ring =
                Ring::new([(x, -10 * mu), (x + s, -10 * mu), (x + s, s - 10 * mu), (x, s - 10 * mu)].map(|(x, y)| GridPoint::new(x, y)), limits).unwrap();
            MultiPolygon::new([Polygon::new(ring, [])])
        };
        let long = MultiPolygon::new([Polygon::new(Ring::new(serpentine(edges), limits).unwrap(), [])]);
        let bodies = [long, square(1000 * mu, 100 * mu), square(2000 * mu, 100 * mu)];
        let entries: Vec<Entry> = bodies
            .into_iter()
            .map(|body| {
                Entry::polygon(PolygonEntry {
                    id: bk.ids.allocate().unwrap(),
                    brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
                    seed: fantasymapcraft_base::Seed(9),
                    mode: Mode::Add,
                    body,
                    tips: None,
                })
                .unwrap()
            })
            .collect();
        let mut outline = Outline::empty();
        for e in &entries {
            outline = fantasymapcraft_engine::apply_entry(&outline, e, None, fantasymapcraft_base::Mu(0.5), limits).unwrap().outline;
        }
        Painted { base: None, entries, outline }
    })
}

/// #277's long edges past the column threshold, as edges of a step: 33,000.
const SERPENTINE_EDGES: i64 = 33_000;

/// A deep delete of the first square of `serpentine_world(edges)`, scheduled `via`: inline at its
/// command's commit (`None`), or admitted and run on `Some(p)`'s workers first, then committed.
/// Its outcome (the map's hash, or the refusal), and the edits staged again on the way.
fn serpentine_delete(r: &Registry, edges: i64, budget: Option<u64>, via: Option<&dyn fantasymapcraft_base::Parallel>) -> (Result<String, String>, u64) {
    use fantasymapcraft_engine::{Admission, Call, MemoryLimits, Settled, WorkBudget};
    let (mut s, coast) = serpentine_world(edges);
    if let Some(budget) = budget {
        let limits = MemoryLimits { budget, history_cap: budget / 2, ..s.memory_limits() };
        s.set_memory_limits(limits).unwrap();
    }
    let entry = stack_of(&s, coast).entries[1].id();
    let restaged = s.restaged_edits();
    let outcome = match via {
        None => m0::deep_edit(r, &mut s, coast, entry, "delete", 0).map(|_| s.map().unwrap().semantic_hash().to_string()),
        Some(p) => {
            let (authority, go) = (Authority::without_files(Caller::Ui), CancelToken::new());
            let call = Call { invocation: None, authority: &authority, cancel: &go, progress: &NoProgress };
            let Admission::Pending { .. } = r.admit(&mut s, "stroke.delete", json!({ "object": coast.raw(), "stroke": entry.raw() }), &call).unwrap() else {
                panic!("not pending")
            };
            let mut settled: Vec<Settled> = Vec::new();
            for _ in 0..8 {
                s.work(p, WorkBudget::default()).unwrap();
                settled.extend(s.commit_ready());
                if !settled.is_empty() {
                    break;
                }
            }
            settled.extend(s.commit_next());
            match settled.into_iter().next() {
                Some(Settled::Committed(_)) => Ok(s.map().unwrap().semantic_hash().to_string()),
                Some(Settled::Failed { error, .. }) => Err(fantasymapcraft_base::Explain::message(&error).english()),
                other => panic!("not settled: {other:?}"),
            }
        }
    };
    (outcome, s.restaged_edits() - restaged)
}

/// #271b, review rounds 1 and 2: an estimate is never why a deep edit is refused, and a refusal
/// does not depend on how the work was scheduled. On the serpentine world ([`serpentine_world`]),
/// the first square is deleted: the replay starts from the base, and its first step unites the
/// serpentine with the empty outline, a boolean whose column layout's bound (179 MB at 33,000
/// edges, #277) is far past the edit's estimate (about 67 MB). At 33,000, 36,000 and 40,000 edges
/// the command stages the edit again, once (`Session::restaged_edits`), its estimate's allowance
/// for that step replaced by the step's need (not added to it), and replays it; at 33,000 the same comes of it
/// admitted to one worker and to three first. The same edit alone under a hard allocator limit of
/// its estimate is refused before the step's boolean allocates (an allocation past the limit aborts
/// the child), and again under [`UNDER_THE_EDGE_TERM`] (the step's edge term is refused before its
/// bound is counted); under a limit of the reservation it was staged again with, it runs. At
/// 64,000 edges, under a budget of 300 MiB, its real need (about 350 MB) is past what the budget
/// leaves beside the committed document, and the edit is staged again and refused by name, the
/// same inline and through a worker. A child process of its own.
#[test]
fn a_deep_edit_past_its_estimate_is_restaged_once() {
    const TEST: &str = "a_deep_edit_past_its_estimate_is_restaged_once";
    if std::env::var_os(CHILD).is_some() {
        let r = m0::registry();
        for edges in [SERPENTINE_EDGES, 36_000, 40_000] {
            let (out, restaged) = serpentine_delete(&r, edges, None, None);
            assert!(out.is_ok() && restaged == 1, "{edges} edges: {out:?}, staged again {restaged} times");
        }
        let inline = serpentine_delete(&r, SERPENTINE_EDGES, None, None);
        for workers in [1usize, 3] {
            let threads = fantasymapcraft_testkit::determinism::Threads::new(workers);
            assert_eq!(serpentine_delete(&r, SERPENTINE_EDGES, None, Some(&threads)), inline, "on {workers} workers first");
        }
        // The edit alone: its estimate, under its edge term, and the reservation staged again.
        let (mut s, coast) = serpentine_world(SERPENTINE_EDGES);
        let p = stack_of(&s, coast);
        let out = m0::deep_edit(&r, &mut s, coast, p.entries[1].id(), "delete", 0).unwrap_or_else(|e| panic!("refused: {e}"));
        assert_eq!((out.value["replayed"].as_bool(), out.value["restaged"].as_bool()), (Some(true), Some(true)), "{:?}", out.value);
        let (estimated, reserved) = (out.value["estimated_bytes"].as_u64().unwrap(), out.value["reserved_bytes"].as_u64().unwrap());
        assert!(reserved > estimated, "{:?}", out.value);
        m0::undo(&r, &mut s).unwrap();
        let needed = refused_under("serpentine step, its estimate", &s, &p, 1, fantasymapcraft_engine::EntryEdit::Delete, estimated);
        // Staged again with the step's need in place of the estimate's allowance for it (more than
        // half the estimate here), not on top of it (review round 2, P1).
        assert!(reserved < needed + estimated / 2, "staged again with {reserved}: the step's need {needed} counted on top of the estimate {estimated}");
        refused_under("serpentine step, under its edge term", &s, &p, 1, fantasymapcraft_engine::EntryEdit::Delete, UNDER_THE_EDGE_TERM);
        let (done, peak) = alone(&s, &p, 1, fantasymapcraft_engine::EntryEdit::Delete, reserved);
        let done = done.unwrap_or_else(|e| panic!("staged again, the edit alone was refused: {e:?}"));
        println!(
            "{DEEP_REPORT} {}",
            json!({ "case": "serpentine step, staged again", "reserved": reserved, "estimated": estimated, "charged": done.peak_bytes, "peak": peak })
        );
        // Past what the budget leaves: refused by name, inline and through a worker alike.
        let budget = Some(300 << 20);
        let (said, restaged) = serpentine_delete(&r, 64_000, budget, None);
        let said = said.err().unwrap_or_else(|| panic!("past the budget, not refused"));
        assert!(said.contains("budget leaves it") && restaged == 1, "refused for another reason: {said}");
        let threads = fantasymapcraft_testkit::determinism::Threads::new(3);
        assert_eq!(serpentine_delete(&r, 64_000, budget, Some(&threads)), (Err(said.clone()), 1), "through a worker");
        println!("{REFUSED_REPORT} {}", json!({ "case": "serpentine 64k step, past the budget", "said": said }));
        return;
    }
    refused_child(TEST, 3);
}

/// #271b with T4: settling folds through the same capped replay as a deep edit, its estimate as
/// advisory. An ordinary settle (the 3,000-vertex comb under six strokes, all but the latest two)
/// runs within its estimate. Settling the 64,000-edge serpentine world ([`serpentine_world`])
/// under a budget of 300 MiB folds the serpentine first, a step whose bound (about 347 MB) is past
/// what the budget leaves beside the committed document: the settle is staged again once, then
/// refused by name, the map unchanged. A child process of its own.
#[test]
fn a_settle_runs_or_is_refused_past_its_room() {
    const TEST: &str = "a_settle_runs_or_is_refused_past_its_room";
    if std::env::var_os(CHILD).is_some() {
        use fantasymapcraft_brush_model::Mode;
        use fantasymapcraft_engine::MemoryLimits;
        let r = m0::registry();
        let settle = |s: &mut Session, coast: fantasymapcraft_base::ObjectId, keep: u64| {
            r.invoke(
                s,
                "painted.settle",
                json!({ "object": coast.raw(), "keep_latest": keep }),
                &Authority::without_files(Caller::Cli),
                &CancelToken::new(),
                &NoProgress,
            )
            .map_err(|e| fantasymapcraft_base::Explain::message(&e).english())
        };
        let (mut s, coast) = m0::world(3_000);
        let mut rng = m0::Rng::new(0x5E77);
        for _ in 0..6 {
            let path = m0::land_path(&mut rng, m0::Place::Window);
            m0::land_stroke(&r, &mut s, coast, Mode::Add, &path).unwrap();
        }
        let out = settle(&mut s, coast, 2).unwrap_or_else(|e| panic!("an ordinary settle was refused: {e}"));
        assert!(out.value["settled"].as_u64() > Some(0) && out.value["restaged"] == false, "{:?}", out.value);
        let (mut s, coast) = serpentine_world(64_000);
        let limits = MemoryLimits { budget: 300 << 20, history_cap: 150 << 20, ..s.memory_limits() };
        s.set_memory_limits(limits).unwrap();
        let hash = s.map().unwrap().semantic_hash().to_string();
        let restaged = s.restaged_edits();
        let said = settle(&mut s, coast, 1).err().unwrap_or_else(|| panic!("a settle past the budget was not refused"));
        assert!(said.contains("budget leaves it") && s.restaged_edits() == restaged + 1, "refused for another reason: {said}");
        assert_eq!(s.map().unwrap().semantic_hash().to_string(), hash, "a refused settle changed the map");
        println!("{REFUSED_REPORT} {}", json!({ "case": "a settle past the budget", "said": said }));
        return;
    }
    refused_child(TEST, 1);
}

/// The redraw of [`a_body_union_past_its_room_is_refused_first`]:
/// a scribble of 128 legs back and forth across the same 40 map units, so that every hull of its
/// body overlaps nearly every other.
fn scribble() -> Vec<(f64, f64)> {
    (0..=128u32).map(|i| (if i % 2 == 0 { 600.0 } else { 640.0 }, 0.5 * f64::from(i % 5))).collect()
}

/// #271b: a deep edit whose body union needs more than what is left of its reservation is refused
/// by name before it allocates. On the 3,000-vertex comb under four strokes, the second is
/// redrawn as a [`scribble`] (its union's bound about 93 MB; its own edit reserves about 125 MB
/// and replays), given only the reservation of an ordinary edit, the same stroke moved (about
/// 5 MB): alone under a hard allocator limit of that reservation, it is refused by its bound
/// (without the cap it runs, its peak under the limit). And [`ZIGZAG`]'s redraw alone under four times
/// [`UNDER_THE_EDGE_TERM`] (its union's input, about 660,000 edges, is past that at
/// `geom::BYTES_PER_EDGE` an edge): refused before its hulls are made, whose polygons and the
/// bound's counting would pass it (without the edge term or the cap the child aborts). Each replacement is the command's: the same input conditioned
/// by the same brush (a stroke painted with it, then undone). A child process of its own.
#[test]
fn a_body_union_past_its_room_is_refused_first() {
    const TEST: &str = "a_body_union_past_its_room_is_refused_first";
    if std::env::var_os(CHILD).is_some() {
        use fantasymapcraft_brush_model::{Entry, EntryContent, Mode};
        let r = m0::registry();
        let (mut s, coast) = m0::world(3_000);
        let mut rng = m0::Rng::new(0x2161);
        for _ in 0..4 {
            let path = m0::land_path(&mut rng, m0::Place::Window);
            m0::land_stroke(&r, &mut s, coast, Mode::Add, &path).unwrap();
        }
        let p = stack_of(&s, coast);
        let moved = m0::deep_edit(&r, &mut s, coast, p.entries[1].id(), "reshape", 3 * m0::MU).unwrap().value["reserved_bytes"].as_u64().unwrap();
        m0::undo(&r, &mut s).unwrap();
        // The replacement a redraw along `path` makes: the old stroke with the input's knots.
        let redrawn = |s: &mut Session, path: &[(f64, f64)]| {
            m0::land_stroke(&r, s, coast, Mode::Add, path).unwrap();
            let Some(EntryContent::Ribbon(drawn)) = stack_of(s, coast).entries.last().map(Entry::to_content) else { panic!("the redrawn stroke") };
            m0::undo(&r, s).unwrap();
            let Some(EntryContent::Ribbon(mut new)) = p.entries.get(1).map(Entry::to_content) else { panic!("a stroke") };
            let old = new.knots().count();
            (new.parts, new.draw_scale, new.lattice_pitch, new.device) = (drawn.parts, drawn.draw_scale, drawn.lattice_pitch, drawn.device);
            assert!(new.knots().count() > 2 * old, "the redraw is longer than the stroke");
            fantasymapcraft_engine::EntryEdit::Replace(Entry::ribbon(new).unwrap())
        };
        let scribbled = redrawn(&mut s, &scribble());
        let fantasymapcraft_engine::EntryEdit::Replace(e) = &scribbled else { unreachable!() };
        let edge_term = fantasymapcraft_geom::BYTES_PER_EDGE * union_input(&s, e);
        let needed = refused_under("scribble union, under a moved stroke's reservation", &s, &p, 1, scribbled, moved);
        // Refused by geom's bound, not the brush's edge term: what it held before the union is
        // within the reservation, so its need is past both (review round 1, P2-3).
        assert!(needed > moved + edge_term, "the scribble's need {needed} is the edge term's ({edge_term}), not its bound's");
        let DeepCase::Redraw { legs, along, across } = ZIGZAG else { unreachable!() };
        let zigzag: Vec<(f64, f64)> = (0..=legs).map(|i| (600.0 + along * f64::from(i), if i % 2 == 0 { -across } else { across })).collect();
        let zigzag = redrawn(&mut s, &zigzag);
        refused_under("zigzag union, under its edge term", &s, &p, 1, zigzag, 4 * UNDER_THE_EDGE_TERM);
        return;
    }
    refused_child(TEST, 2);
}

/// Runs `test`'s child alone and checks it ended (no allocation past a limit) and reported its
/// `cases` refusals.
fn refused_child(test: &str, cases: usize) {
    let (code, stdout, stderr) = fantasymapcraft_testkit::kill::process::run_test_alone(test, CHILD).unwrap();
    assert_eq!(code, Some(0), "the child failed (an allocation past a reservation aborts it)\n{stderr}");
    let reports: Vec<&str> = stdout.lines().filter_map(|l| l.split_once(REFUSED_REPORT)).map(|(_, r)| r.trim()).collect();
    assert_eq!(reports.len(), cases, "the child reported every refusal\n{stdout}");
    for r in reports {
        let _ = writeln!(std::io::stderr(), "refused: {r}");
    }
}

/// Review of T4, P2, and its verify: a settle's copy of the entries it keeps above is bounded
/// before the fold starts, every buffer of it, so it is never allocated past what the job may
/// hold. Each stack is a small fill settled under what it keeps. Under eight large fills (their
/// bodies some 250 KB), given less than its peak by half those bodies, the settle is refused.
/// Under 512 short strokes, each with a pressure-curve override (one their brush reads nowhere, so
/// their bodies are the same) and a brush id of 64 bytes, its peak is past that of the same strokes
/// with a short id and no curve by those bytes at least (some 90 KB); given the plain stack's peak
/// and half those bytes, it is refused. Each refusal is run under a hard allocator limit of exactly
/// what it was given, and returns: it allocated within it (before the fixes these settles passed
/// their checks, folded and copied the kept entries past the limit). A child process of its own:
/// an allocation past the limit aborts it.
#[test]
fn a_settles_kept_entries_are_refused_before_they_are_copied_past_its_reservation() {
    const TEST: &str = "a_settles_kept_entries_are_refused_before_they_are_copied_past_its_reservation";
    if std::env::var_os(CHILD).is_some() {
        let (fills, copy) = kept_fills();
        refused_within("large fills", &fills, peak_of(&fills) - copy / 2);
        let (plain, rich, extra) = kept_ribbons();
        let (plain_peak, rich_peak) = (peak_of(&plain), peak_of(&rich));
        assert!(rich_peak >= plain_peak + extra, "the ids and curves are charged: peak {rich_peak}, without them {plain_peak}, their bytes {extra}");
        refused_within("strokes with curves and long ids", &rich, plain_peak + extra / 2);
        return;
    }
    let (code, stdout, stderr) = fantasymapcraft_testkit::kill::process::run_test_alone(TEST, CHILD).unwrap();
    assert_eq!(code, Some(0), "the child failed (an allocation past the limit aborts it)\n{stderr}");
    assert_eq!(stdout.matches(SETTLE_REPORT).count(), 2, "both stacks reported\n{stdout}");
}

/// Review of T4, verify: a polygon fill's body is charged before it is copied, so a body larger
/// than what the job has left is refused before its copy is allocated. A settle of a small fill
/// under a fill whose body is some 600 KB, given half that body: under a hard allocator
/// limit of exactly what it was given, it returns the refusal (before the fix it copied the body,
/// past the limit, and the process aborted). A child process of its own.
#[test]
fn a_polygon_body_past_what_is_left_is_refused_before_it_is_copied() {
    const TEST: &str = "a_polygon_body_past_what_is_left_is_refused_before_it_is_copied";
    if std::env::var_os(CHILD).is_some() {
        body_under_its_limit();
        return;
    }
    let (code, _, stderr) = fantasymapcraft_testkit::kill::process::run_test_alone(TEST, CHILD).unwrap();
    assert_eq!(code, Some(0), "the child failed (an allocation past the limit aborts it)\n{stderr}");
}

/// The line [`refused_within`] reports on.
const SETTLE_REPORT: &str = "settle under its limit:";

/// A polygon fill's body: a disc of `n` vertices of radius `r` quanta about `(cx, 0)`.
fn fill_disc(cx: i64, r: f64, n: usize) -> fantasymapcraft_geom::MultiPolygon {
    use fantasymapcraft_geom::{MultiPolygon, Polygon, Ring};
    let points = (0..n).map(|i| {
        let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(i as f64 / n as f64);
        GridPoint::new(cx + (r * cos).round() as i64, (r * sin).round() as i64)
    });
    MultiPolygon::new([Polygon::new(Ring::new(points, &fantasymapcraft_base::Limits::default()).unwrap(), [])])
}

/// A stack of `entries` (the oldest first), its stored outline their stack's, their bodies made as
/// a settle makes them (any brush id as the development pack's `land-rough`).
fn stack_from(entries: Vec<fantasymapcraft_brush_model::Entry>) -> fantasymapcraft_brush_model::Painted {
    use fantasymapcraft_brush_model::{Outline, Painted};
    use fantasymapcraft_region::stack_apply;
    let limits = fantasymapcraft_base::Limits::default();
    let packs = [Arc::new(fantasymapcraft_engine::looks::development_pack().unwrap())];
    let recipes = |_: &fantasymapcraft_brush_model::BrushRef| fantasymapcraft_engine::brush_recipe(&packs, &[], &land_rough());
    let cx = fantasymapcraft_engine::EntryContext { recipes: &recipes, min_feature: fantasymapcraft_base::Mu(0.5), limits, max_bytes: u64::MAX, bounds: 0 };
    let mut outline = Outline::empty();
    for e in &entries {
        let (body, budget) = fantasymapcraft_engine::entry_body(e, &cx).unwrap();
        outline = stack_apply(&outline, &body, e.mode(), e.id(), &limits, &budget).unwrap().outline;
    }
    Painted { base: None, entries, outline }
}

fn land_rough() -> fantasymapcraft_brush_model::BrushRef {
    fantasymapcraft_brush_model::BrushRef { id: fantasymapcraft_brush_model::BrushId::new("land-rough").unwrap(), version: 1 }
}

fn fill_entry(k: u64, body: fantasymapcraft_geom::MultiPolygon) -> fantasymapcraft_brush_model::Entry {
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, PolygonEntry};
    let id = fantasymapcraft_base::ObjectId::from_raw(100 + k).unwrap();
    Entry::polygon(PolygonEntry {
        id,
        brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
        seed: fantasymapcraft_base::Seed(k),
        mode: Mode::Add,
        body,
        tips: None,
    })
    .unwrap()
}

/// A small fill under eight large ones, and the bytes of the large ones' bodies.
fn kept_fills() -> (fantasymapcraft_brush_model::Painted, u64) {
    let mut bodies = vec![fill_disc(0, 4_096.0, 16)];
    bodies.extend((1..=8).map(|k| fill_disc(200_000 * k, 60_000.0, 2_000)));
    let copy: u64 = bodies[1..].iter().map(|b| b.heap_bytes().unwrap()).sum();
    (stack_from(bodies.into_iter().enumerate().map(|(k, b)| fill_entry(k as u64, b)).collect()), copy)
}

/// A small fill under 512 copies of a short land stroke, apart: as painted (brush id `land-rough`,
/// no overrides), and each with a pressure curve of the most points and a brush id of 64 bytes;
/// and the bytes the second's ids and curves add.
fn kept_ribbons() -> (fantasymapcraft_brush_model::Painted, fantasymapcraft_brush_model::Painted, u64) {
    use fantasymapcraft_brush_model::recipe::{Curve, MAX_CURVE_POINTS};
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, EntryContent, Mode, Ribbon};
    // The stroke, painted through the command on a coast of its own.
    let (mut s, coast) =
        m0::world_of(|_, _| fantasymapcraft_brush_model::Painted { base: None, entries: Vec::new(), outline: fantasymapcraft_brush_model::Outline::empty() });
    m0::land_stroke(&m0::registry(), &mut s, coast, Mode::Add, &[(100.0, 100.0), (106.0, 101.0)]).unwrap();
    let stroke = match s.map().unwrap().object(coast).unwrap().payload() {
        fantasymapcraft_doc::Payload::Painted { painted, .. } => painted.entries.last().cloned(),
        _ => None,
    };
    let Some(EntryContent::Ribbon(stroke)) = stroke.map(|e| e.to_content()) else { panic!("the stroke was painted as a ribbon") };
    assert!(stroke.brush == land_rough() && stroke.overrides.pressure.is_none());
    let long = BrushId::new(format!("land-rough.{}", "x".repeat(53))).unwrap();
    let n = MAX_CURVE_POINTS as usize;
    let curve = Curve { points: (0..n).map(|i| [i as f64 / (n - 1) as f64, (i as f64 / (n - 1) as f64).sqrt()]).collect() };
    let copies = |rich: bool| {
        let mut entries = vec![fill_entry(0, fill_disc(0, 4_096.0, 16))];
        entries.extend((0..512i64).map(|k| {
            let mut r: Ribbon = stroke.clone();
            r.id = fantasymapcraft_base::ObjectId::from_raw(1_000 + k as u64).unwrap();
            if rich {
                r.brush = BrushRef { id: long.clone(), version: 1 };
                r.overrides.pressure = Some(curve.clone());
            }
            let (dx, dy) = ((k % 32) * 40 * m0::MU, (k / 32) * 40 * m0::MU);
            for knot in r.parts.iter_mut().flat_map(|p| &mut p.knots) {
                (knot.x, knot.y) = (knot.x + dx, knot.y + dy);
            }
            Entry::ribbon(r).unwrap()
        }));
        stack_from(entries)
    };
    let (plain, rich) = (copies(false), copies(true));
    assert!(plain.outline == rich.outline, "the curve changes no body");
    let extra = 512 * (long.as_str().len() - land_rough().id.as_str().len() + n * size_of::<[f64; 2]>()) as u64;
    (plain, rich, extra)
}

/// The peak `painted`'s oldest entry is settled with, given no limit.
fn peak_of(painted: &fantasymapcraft_brush_model::Painted) -> u64 {
    let packs = [Arc::new(fantasymapcraft_engine::looks::development_pack().unwrap())];
    let recipes = |_: &fantasymapcraft_brush_model::BrushRef| fantasymapcraft_engine::brush_recipe(&packs, &[], &land_rough());
    let open = fantasymapcraft_engine::EntryContext {
        recipes: &recipes,
        min_feature: fantasymapcraft_base::Mu(0.5),
        limits: fantasymapcraft_base::Limits::default(),
        max_bytes: u64::MAX,
        bounds: 0,
    };
    let go = CancelToken::new();
    let mut checkpoints = fantasymapcraft_region::Checkpoints::new(&fantasymapcraft_brush_model::Outline::empty());
    let settled =
        fantasymapcraft_engine::settle_stack(painted, 1, &open, &mut checkpoints, &mut fantasymapcraft_derive::Work::new(Default::default(), &go, &NoProgress))
            .unwrap();
    assert_eq!(settled.report.settled, 1);
    settled.edited.peak_bytes
}

/// The child of [`a_settles_kept_entries_are_refused_before_they_are_copied_past_its_reservation`]
/// for one stack: its oldest entry's settle given `max_bytes`, under a hard allocator limit of
/// exactly that, refused.
fn refused_within(name: &str, painted: &fantasymapcraft_brush_model::Painted, max_bytes: u64) {
    use fantasymapcraft_brush_model::Outline;
    use fantasymapcraft_derive::{Budget, Work};
    use fantasymapcraft_engine::{EntryContext, settle_stack};
    use fantasymapcraft_region::Checkpoints;
    let packs = [Arc::new(fantasymapcraft_engine::looks::development_pack().unwrap())];
    let recipes = |_: &fantasymapcraft_brush_model::BrushRef| fantasymapcraft_engine::brush_recipe(&packs, &[], &land_rough());
    let tight =
        EntryContext { recipes: &recipes, min_feature: fantasymapcraft_base::Mu(0.5), limits: fantasymapcraft_base::Limits::default(), max_bytes, bounds: 0 };
    let go = CancelToken::new();
    let mut checkpoints = Checkpoints::new(&Outline::empty());
    let mut work = Work::new(Budget::default(), &go, &NoProgress);
    let before = ALLOC.allocated();
    ALLOC.set_limit(before + usize::try_from(max_bytes).unwrap()).unwrap();
    let refused = settle_stack(painted, 1, &tight, &mut checkpoints, &mut work);
    ALLOC.set_limit(usize::MAX).unwrap();
    let said = match refused {
        Ok(_) => panic!("{name}: a settle given {max_bytes} bytes was not refused"),
        Err(e) => fantasymapcraft_base::Explain::message(&e).english(),
    };
    assert!(said.contains("working memory"), "{name}: {said}");
    println!("{SETTLE_REPORT} {name}: refused within {max_bytes} bytes");
}

/// The child of [`a_polygon_body_past_what_is_left_is_refused_before_it_is_copied`].
fn body_under_its_limit() {
    use fantasymapcraft_brush_model::Outline;
    use fantasymapcraft_derive::{Budget, Work};
    use fantasymapcraft_engine::{EntryContext, settle_stack};
    use fantasymapcraft_region::Checkpoints;
    let large = fill_disc(10_000_000, 4_000_000.0, 50_000);
    let bytes = large.heap_bytes().unwrap();
    let painted = stack_from(vec![fill_entry(0, fill_disc(0, 4_096.0, 16)), fill_entry(1, large)]);
    let recipes = |_: &fantasymapcraft_brush_model::BrushRef| Err(fantasymapcraft_engine::invalid!("brush", "is not needed by polygon fills"));
    let max_bytes = bytes / 2;
    let cx =
        EntryContext { recipes: &recipes, min_feature: fantasymapcraft_base::Mu(0.5), limits: fantasymapcraft_base::Limits::default(), max_bytes, bounds: 0 };
    let go = CancelToken::new();
    let mut checkpoints = Checkpoints::new(&Outline::empty());
    let mut work = Work::new(Budget::default(), &go, &NoProgress);
    let before = ALLOC.allocated();
    ALLOC.set_limit(before + usize::try_from(max_bytes).unwrap()).unwrap();
    let refused = settle_stack(&painted, 1, &cx, &mut checkpoints, &mut work);
    ALLOC.set_limit(usize::MAX).unwrap();
    let said = match refused {
        Ok(_) => panic!("a settle given {max_bytes} bytes under a body of {bytes} was not refused"),
        Err(e) => fantasymapcraft_base::Explain::message(&e).english(),
    };
    assert!(said.contains("working memory"), "{said}");
}

/// P1b-M1c (F2, F3): under the engine's default memory limits, the open land tail runs in every
/// frame of strokes in §5's window on combs of 15k and 60k vertices, the first stroke's included
/// (its first revision is whole, beside the look: (c)), and after the first stroke (whose worker
/// builds the object's cell index, kept for the next) neither the room reserved for a revision nor
/// the stored chunks its derivation reads grow with the coast: on a coast four times as long, its
/// spine and teeth longer, the median at most 1.10 times, each at most 1.25 times plus 64 KiB (64
/// chunks). Before, a revision was reserved along the whole coast's length: past the 256 MiB
/// derived cap from 15k on, so the tail paused at every stroke and was drawn by its plain edge;
/// and a revision near the comb's long straight back edge read along all of it (its corner's
/// sample in the change's influence, the edge checked, covered and its index read along the coast:
/// 3.4 times the chunks at the 95th percentile).
#[test]
fn under_the_default_limits_the_land_tail_runs_and_its_room_does_not_grow_with_the_coast() {
    use fantasymapcraft_base::{Parallel, Sample, Tool};
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Mode};
    use fantasymapcraft_engine::{Class, StrokeSession, StrokeStart, StrokeTarget, WorkBudget};
    struct InOrder;
    impl Parallel for InOrder {
        fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
            (0..n).for_each(job);
        }
    }
    let ui = Authority::without_files(Caller::Ui);
    let reserved = |coast: usize| -> Vec<(u64, Option<u64>)> {
        let (mut s, id) = m0::world(coast);
        s.request_looks([id]);
        let idle = |s: &mut Session| {
            for _ in 0..64 {
                let r = s.work(&InOrder, WorkBudget { max_jobs: 8, backlog: 1024 }).unwrap();
                if r.backlog == 0 && r.ran == [0, 0, 0] {
                    break;
                }
            }
        };
        idle(&mut s);
        let mut rng = m0::Rng::new(0xF2);
        let mut out = Vec::new();
        for k in 0..4 {
            let mode = if k == 2 { Mode::Remove } else { Mode::Add };
            let start = StrokeStart {
                target: StrokeTarget::Object(id),
                brush: BrushRef { id: BrushId::new("land-rough").unwrap(), version: 1 },
                mode,
                device: Device::Mouse,
                seed: None,
                roughness: None,
            };
            let mut stroke = StrokeSession::begin(&mut s, start, &ui).unwrap();
            let path = m0::land_path(&mut rng, m0::Place::Window);
            let mut samples = vec![path[0]];
            for w in path.windows(2) {
                let n = ((w[1].0 - w[0].0).abs().max((w[1].1 - w[0].1).abs()) / 4.0).ceil().max(1.0) as usize;
                samples.extend((1..=n).map(|i| (w[0].0 + (w[1].0 - w[0].0) * i as f64 / n as f64, w[0].1 + (w[1].1 - w[0].1) * i as f64 / n as f64)));
            }
            let samples: Vec<Sample> = samples
                .iter()
                .enumerate()
                .map(|(i, &(x, y))| Sample { t_ms: 8.0 * i as f64, x, y, scale: m0::LAND_SCALE, pressure: None, tilt: None, twist: None, tool: Tool::Mouse })
                .collect();
            for batch in samples.chunks(2) {
                let grew = stroke.push(&mut s, batch).unwrap();
                let report = s.work(&InOrder, WorkBudget { max_jobs: 1, backlog: 64 }).unwrap();
                assert_eq!(report.ran[Class::Open as usize], 1, "{coast} vertices, stroke {k}: the tail did not run (paused {})", s.work_trace().paused);
                // The stored chunks the revision's derivation read.
                let tag = grew.open().map(|o| fantasymapcraft_engine::TailTag { tx: grew.tx, revision: o.revision });
                let chunks = tag.and_then(|t| s.open_tail(t)).map(|(_, r)| r.detailed.stats.work.chunks);
                if k > 0 {
                    out.push((report.reserved, chunks));
                }
            }
            let tx = stroke.tx();
            stroke.seal(&mut s).unwrap();
            assert!(s.settle().iter().any(|c| c.tx() == tx));
            idle(&mut s);
        }
        out
    };
    let (small, large) = (reserved(15_000), reserved(60_000));
    assert_eq!(small.len(), large.len(), "the same strokes at both sizes");
    let median = |v: &[u64]| {
        let mut v = v.to_vec();
        v.sort_unstable();
        v[v.len() / 2]
    };
    let room = |v: &[(u64, Option<u64>)]| v.iter().map(|x| x.0).collect::<Vec<_>>();
    let (a, b) = (room(&small), room(&large));
    assert!(median(&b) * 100 <= median(&a) * 110, "the median room grew from {} to {}", median(&a), median(&b));
    for (n, (a, b)) in a.iter().zip(&b).enumerate() {
        assert!(*b <= a + a / 4 + (64 << 10), "frame {n}: {a} at 15k against {b} at 60k");
    }
    let read: Vec<(u64, u64)> = small.iter().zip(&large).filter_map(|(a, b)| Some((a.1?, b.1?))).collect();
    assert!(read.len() * 10 >= small.len() * 9, "{} of {} frames showed the revision they ran", read.len(), small.len());
    let (a, b): (Vec<u64>, Vec<u64>) = read.iter().copied().unzip();
    assert!(median(&b) * 100 <= median(&a) * 110, "the median chunks read grew from {} to {}", median(&a), median(&b));
    for (n, (a, b)) in read.iter().enumerate() {
        assert!(*b <= a + a / 4 + 64, "frame {n}: {a} chunks read at 15k against {b} at 60k");
    }
}

/// A world session as `m0::world(vertices)`'s whose comb is settled into the base (one run, no
/// entry): an outline the session's prefix checkpoints start from, so its strokes' appends keep
/// checkpoints of their stack (P1b-O5b), as on a coast painted or settled in the session.
fn settled_world(vertices: usize) -> (Session, fantasymapcraft_base::ObjectId) {
    let (comb, coast) = m0::world(vertices);
    settled(stack_of(&comb, coast).outline)
}

/// A square 2,048 map units across, its lower edge on the comb's first tooth's (y = 0), under 32
/// strokes across that edge, all settled into the base (`painted.settle`): an outline whose cell
/// index is large a vertex.
fn settled_square(r: &Registry, rng: &mut m0::Rng) -> (Session, fantasymapcraft_base::ObjectId) {
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Outline, Painted, PolygonEntry};
    use fantasymapcraft_geom::{BooleanBudget, MultiPolygon};
    let (square, coast) = m0::world_of(|bk, limits| {
        let side = 2_048 * m0::MU;
        let ring = vec![GridPoint::new(0, 0), GridPoint::new(side, 0), GridPoint::new(side, side), GridPoint::new(0, side)];
        let body = MultiPolygon::from_loops(&[ring], limits, &BooleanBudget::default()).unwrap();
        let fill = Entry::polygon(PolygonEntry {
            id: bk.ids.allocate().unwrap(),
            brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
            seed: fantasymapcraft_base::Seed(3),
            mode: Mode::Add,
            body,
            tips: None,
        })
        .unwrap();
        let outline = fantasymapcraft_engine::apply_entry(&Outline::empty(), &fill, None, fantasymapcraft_base::Mu(0.5), limits).unwrap().outline;
        Painted { base: None, entries: vec![fill], outline }
    });
    let mut square = square;
    for _ in 0..32 {
        let path: Vec<(f64, f64)> = m0::land_path(rng, m0::Place::Window).into_iter().map(|(x, y)| (x, y.min(30.0))).collect();
        m0::land_stroke(r, &mut square, coast, Mode::Add, &path).unwrap();
    }
    r.invoke(
        &mut square,
        "painted.settle",
        json!({ "object": coast.raw(), "keep_latest": 0 }),
        &Authority::without_files(Caller::Cli),
        &CancelToken::new(),
        &NoProgress,
    )
    .unwrap();
    assert!(stack_of(&square, coast).entries.is_empty(), "the square and its strokes settled");
    (square, coast)
}

/// A world whose land is `outline` settled into the base (one base run), no entry above it.
fn settled(outline: fantasymapcraft_brush_model::Outline) -> (Session, fantasymapcraft_base::ObjectId) {
    use fantasymapcraft_brush_model::{Base, BaseRun, BaseRunContent, BrushId, BrushRef, Owner, Painted};
    let comb = outline;
    m0::world_of(move |bk, _| {
        let run = bk.ids.allocate().unwrap();
        let outline = comb.with_owners(&|_| Owner::BaseRun(run));
        let content = BaseRunContent {
            id: run,
            brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
            seed: fantasymapcraft_base::Seed(3),
            overrides: Default::default(),
            channels: Vec::new(),
            settled: None,
        };
        Painted { base: Some(Base { outline: outline.clone(), runs: vec![BaseRun::new(content).unwrap()] }), entries: Vec::new(), outline }
    })
}

/// The coast size and derived cap of the scheduler tests of F12 (#302): 250k under the default
/// limits in a release build (`RELEASE_TESTS`); in a debug build 60k under a derived cap of 72 MiB,
/// between what a delete ten deep was reserved there before (80 MB from a checkpoint, 145 MB from
/// the empty base) and now (53 and 62 MB).
fn f12_scale() -> (usize, Option<u64>) {
    if cfg!(debug_assertions) { (60_000, Some(72 << 20)) } else { (250_000, None) }
}

/// Sixteen land strokes on `coast` in the window, from `seed`.
fn sixteen_strokes(r: &Registry, s: &mut Session, coast: fantasymapcraft_base::ObjectId, seed: u64) {
    let mut rng = m0::Rng::new(seed);
    for _ in 0..16 {
        let path = m0::land_path(&mut rng, m0::Place::Window);
        m0::land_stroke(r, s, coast, fantasymapcraft_brush_model::Mode::Add, &path).unwrap();
    }
}

/// The delete of entry `k` of `coast` admitted through its command and committed once the
/// scheduler has run it, within 64 calls of `Session::work` (none commits it inline): its result,
/// or `None` if it was still waiting (F12). Its replay's progress reached its total.
fn scheduled_delete(r: &Registry, s: &mut Session, coast: fantasymapcraft_base::ObjectId, k: usize) -> Option<Value> {
    use fantasymapcraft_engine::{Admission, Call, Settled, WorkBudget};
    struct InOrder;
    impl fantasymapcraft_base::Parallel for InOrder {
        fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
            (0..n).for_each(job);
        }
    }
    let (authority, go) = (Authority::without_files(Caller::Ui), CancelToken::new());
    let call = Call { invocation: None, authority: &authority, cancel: &go, progress: &NoProgress };
    let params = json!({ "object": coast.raw(), "stroke": stack_of(s, coast).entries[k].id().raw() });
    let Admission::Pending { admitted, .. } = r.admit(s, "stroke.delete", params, &call).unwrap() else { panic!("not pending") };
    let progress = s.edit_progress(admitted.tx).unwrap();
    for _ in 0..64 {
        s.work(&InOrder, WorkBudget::default()).unwrap();
        let done = s.commit_ready().into_iter().find_map(|c| match c {
            Settled::Committed(c) if c.tx == admitted.tx => Some(c.outcome.value),
            _ => None,
        });
        if let Some(done) = done {
            let (steps, total) = progress.get();
            assert!(total > 0 && steps == total, "the scheduler's replay did not run to its end: {steps} of {total}");
            return Some(done);
        }
    }
    s.settle();
    None
}

/// D146 PR 2 (F12, #302): a deep edit's replay is reserved by what it touches (`hold::deep`), the
/// larger of its phases, so on a 250k-vertex coast under the engine's default limits the
/// scheduler runs it. A delete ten deep under sixteen land strokes, admitted through its command,
/// runs on the scheduler within 64 calls of `Session::work` (its progress reaches its total), not
/// staged again, and leaves the edited stack folded afresh:
/// - on the comb as loaded (its own fill the stack's first entry, no checkpoint yet): replayed
///   from the empty base, the fill through the whole ring and the index built of its result
///   (reserved about 594 MB before, now about 219);
/// - on the comb settled into the base: replayed from a checkpoint (about 310 MB before, now
///   about 177).
///
/// Before, every call left both waiting, and their commits ran them. At [`f12_scale`].
#[test]
fn under_the_default_limits_the_scheduler_runs_a_deep_edit_on_a_250k_coast() {
    use fantasymapcraft_engine::MemoryLimits;
    let (vertices, derived_cap) = f12_scale();
    let r = m0::registry();
    for (case, (mut s, coast)) in [("as loaded", m0::world(vertices)), ("settled", settled_world(vertices))] {
        if let Some(derived_cap) = derived_cap {
            s.set_memory_limits(MemoryLimits { derived_cap, ..s.memory_limits() }).unwrap();
        }
        sixteen_strokes(&r, &mut s, coast, 0xF12);
        let p = stack_of(&s, coast);
        let k = p.entries.len() - 10;
        let Some(done) = scheduled_delete(&r, &mut s, coast, k) else { panic!("{vertices} vertices, {case}: 64 calls left the deep edit waiting (F12)") };
        assert_eq!(done["restaged"], false, "{case}: {done}");
        assert_eq!(done["from"].as_u64() > Some(0), case == "settled", "{case}: not replayed from where it should be: {done}");
        // The stack as the edit leaves it, folded afresh.
        let (fresh, _) = alone(&s, &p, k, fantasymapcraft_engine::EntryEdit::Delete, u64::MAX >> 1);
        assert!(fresh.unwrap().painted.outline == stack_of(&s, coast).outline, "{case}: the stack is not its fold");
    }
}

/// D146 PR 2, review round 1 (F12's own repro, M1b's `deep_figures`): a deep edit done again after
/// it was undone is reserved from the checkpoint its replay starts from, not from the base. On the
/// comb as loaded, two strokes, a reshape of the first (which starts the object's checkpoints),
/// sixteen more strokes; then a delete ten deep, undone, and done again: both run on the
/// scheduler from a checkpoint, the second reserved no more than the first (plus an eighth).
/// The undo leaves the set the edit handed back, made for the stack without the entry: its
/// checkpoints below the entry are trusted by the stack's handles (`Checkpoints::stack`), where
/// the set's top is no longer the stored outline. At [`f12_scale`].
#[test]
fn a_deep_edit_done_again_after_undo_is_reserved_from_its_checkpoint() {
    use fantasymapcraft_engine::MemoryLimits;
    let (vertices, derived_cap) = f12_scale();
    let r = m0::registry();
    let (mut s, coast) = m0::world(vertices);
    if let Some(derived_cap) = derived_cap {
        s.set_memory_limits(MemoryLimits { derived_cap, ..s.memory_limits() }).unwrap();
    }
    let mut rng = m0::Rng::new(0xF120);
    for _ in 0..2 {
        let path = m0::land_path(&mut rng, m0::Place::Window);
        m0::land_stroke(&r, &mut s, coast, fantasymapcraft_brush_model::Mode::Add, &path).unwrap();
    }
    let first = stack_of(&s, coast).entries[1].id();
    m0::deep_edit(&r, &mut s, coast, first, "reshape", 3 * m0::MU).unwrap();
    sixteen_strokes(&r, &mut s, coast, 0xF121);
    let k = stack_of(&s, coast).entries.len() - 11;
    let mut reserved = Vec::new();
    for round in ["first", "again"] {
        let Some(done) = scheduled_delete(&r, &mut s, coast, k) else { panic!("{vertices} vertices, {round}: 64 calls left the deep edit waiting (F12)") };
        assert!(done["from"].as_u64() > Some(0) && done["restaged"] == false, "{round}: {done}");
        reserved.push(done["reserved_bytes"].as_u64().unwrap());
        m0::undo(&r, &mut s).unwrap();
    }
    assert!(reserved[1] <= reserved[0] + reserved[0] / 8, "done again it was reserved {} against {} the first time", reserved[1], reserved[0]);
}

/// Review of #324, verify: an append the object's checkpoints back records the stack's handles
/// (`Checkpoints::set_stack`), so a deep edit after appends alone is reserved from the checkpoint
/// its replay starts from. On the 15k comb settled into the base under forty land strokes and no
/// deep edit, a delete 3 deep (from a checkpoint 4 deep or less) is reserved less than a delete 30
/// deep (from one 32 deep or less), each run by its command and undone. Without the handles both
/// would be reserved from the base.
#[test]
fn a_shallow_edit_after_appends_is_reserved_less() {
    let r = m0::registry();
    let (mut s, coast) = settled_world(15_000);
    let mut rng = m0::Rng::new(0x40);
    for _ in 0..40 {
        let path = m0::land_path(&mut rng, m0::Place::Window);
        m0::land_stroke(&r, &mut s, coast, fantasymapcraft_brush_model::Mode::Add, &path).unwrap();
    }
    let n = stack_of(&s, coast).entries.len();
    let mut reserved = Vec::new();
    // The shallower first: the deeper one's handles, recorded by its own edit, would hold it.
    for depth in [3, 30] {
        let entry = stack_of(&s, coast).entries[n - depth].id();
        let out = m0::deep_edit(&r, &mut s, coast, entry, "delete", 0).unwrap();
        reserved.push((out.value["reserved_bytes"].as_u64().unwrap(), out.value["from"].as_u64().unwrap()));
        m0::undo(&r, &mut s).unwrap();
    }
    let (shallow, deep) = (reserved[0], reserved[1]);
    let _ = writeln!(std::io::stderr(), "after appends alone: 3 deep (reserved, from) {shallow:?}, 30 deep {deep:?}");
    assert!(shallow.1 > deep.1 && shallow.0 < deep.0, "3 deep (reserved, from) {shallow:?} against 30 deep {deep:?}");
}

/// The overshoot `hold::deep` states (D146 PR 2, ruling 1(b)), with a margin: one step's output
/// past its window's estimate, 2.94 MB at most, measured on an 80,000-vertex bite at 60k and 250k
/// vertices.
const STATED_OVERSHOOT: u64 = 3 << 20;

/// The margin the whole-step cases of
/// [`growth_or_a_whole_step_stays_within_the_reservation`]
/// get past their reservation (they peaked 0.2 to 1.5 MB under it): none is stated for them.
const WHOLE_STEP_MARGIN: u64 = 1 << 20;

/// A world session whose land is polygon fills over a settled base: `base` (the comb of
/// `m0::world(vertices)`, owned by one run, holes and all), then `fills` (body, mode) in order;
/// its outline their fold.
fn fills_world(
    base: fantasymapcraft_brush_model::Outline,
    fills: Vec<(fantasymapcraft_geom::MultiPolygon, fantasymapcraft_brush_model::Mode)>,
) -> (Session, fantasymapcraft_base::ObjectId) {
    use fantasymapcraft_brush_model::{Base, BaseRun, BaseRunContent, BrushId, BrushRef, Entry, Owner, Painted, PolygonEntry};
    m0::world_of(move |bk, limits| {
        let brush = BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 };
        let run = bk.ids.allocate().unwrap();
        let base = base.with_owners(&|_| Owner::BaseRun(run));
        let content = BaseRunContent {
            id: run,
            brush: brush.clone(),
            seed: fantasymapcraft_base::Seed(3),
            overrides: Default::default(),
            channels: Vec::new(),
            settled: None,
        };
        let mut outline = base.clone();
        let mut entries = Vec::new();
        for (body, mode) in fills {
            let e = Entry::polygon(PolygonEntry {
                id: bk.ids.allocate().unwrap(),
                brush: brush.clone(),
                seed: fantasymapcraft_base::Seed(9),
                mode,
                body,
                tips: None,
            })
            .unwrap();
            outline = fantasymapcraft_engine::apply_entry(&outline, &e, None, fantasymapcraft_base::Mu(0.5), limits).unwrap().outline;
            entries.push(e);
        }
        Painted { base: Some(Base { outline: base, runs: vec![BaseRun::new(content).unwrap()] }), entries, outline }
    })
}

/// A rectangle in map units, as a polygon.
fn rect_mu(x0: i64, y0: i64, x1: i64, y1: i64) -> fantasymapcraft_geom::MultiPolygon {
    let mu = m0::MU;
    let ring = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| GridPoint::new(x * mu, y * mu)).to_vec();
    fantasymapcraft_geom::MultiPolygon::from_loops(&[ring], &fantasymapcraft_base::Limits::default(), &fantasymapcraft_geom::BooleanBudget::default()).unwrap()
}

/// A seeded island far west of the comb whose last step the cells refuse (#243): a triangle with a
/// long side, a lake whose tip is a grid point less than a quantum inside that side, and a small
/// body across the side far from it, added or taken away (`region`'s `beside_a_long_edge`, moved
/// 20,000 map units west).
fn beside_a_long_edge(seed: u64) -> Vec<(fantasymapcraft_geom::MultiPolygon, fantasymapcraft_brush_model::Mode)> {
    use fantasymapcraft_brush_model::Mode;
    let mu = m0::MU;
    let poly = |v: &[(i64, i64)]| {
        let ring: Vec<GridPoint> = v.iter().map(|&(x, y)| GridPoint::new(x - 20_000 * mu, y)).collect();
        fantasymapcraft_geom::MultiPolygon::from_loops(&[ring], &fantasymapcraft_base::Limits::default(), &fantasymapcraft_geom::BooleanBudget::default())
            .unwrap()
    };
    let mut rng = m0::Rng::new(seed);
    loop {
        let a = (rng.int(-300 * mu, -200 * mu), rng.int(-300 * mu, -200 * mu));
        let (dx, dy) = (rng.int(300 * mu, 500 * mu), rng.int(150 * mu, 450 * mu));
        let (b, c) = ((a.0 + dx, a.1 + dy), (a.0 + dx / 2 - dy, a.1 + dy / 2 + dx));
        let across = |p: (i64, i64)| i128::from(dx) * i128::from(p.1 - a.1) - i128::from(dy) * i128::from(p.0 - a.0);
        let length = (((dx * dx + dy * dy) as f64).sqrt()) as i128;
        let s = rng.int(200, 500);
        let (px, py) = (a.0 + dx * s / 1000, a.1 + dy * s / 1000);
        let near = (-2..=2).flat_map(|i| (-2..=2).map(move |j| (px + i, py + j))).filter(|&p| across(p) > 0 && across(p) < length);
        let Some(v) = near.min_by_key(|&p| across(p)) else { continue };
        let (nx, ny) = (-dy * 30 * mu / length as i64, dx * 30 * mu / length as i64);
        let (tx, ty) = (dx * 10 * mu / length as i64, dy * 10 * mu / length as i64);
        let lake = poly(&[v, (v.0 + nx + tx, v.1 + ny + ty), (v.0 + nx - tx, v.1 + ny - ty)]);
        let t = rng.int(750, 900);
        let (qx, qy) = (a.0 + dx * t / 1000, a.1 + dy * t / 1000);
        let (w, h) = (rng.int(4 * mu, 20 * mu), rng.int(4 * mu, 20 * mu));
        let body = poly(&[(qx - w, qy - h), (qx + w, qy - h), (qx + w, qy + h), (qx - w, qy + h)]);
        let mode = if rng.int(0, 2) == 0 { Mode::Add } else { Mode::Remove };
        return vec![(poly(&[a, b, c]), Mode::Add), (lake, Mode::Remove), (body, mode)];
    }
}

/// The first seed whose island ([`beside_a_long_edge`]) the cells refuse at its last step
/// (`region::Whole::Refused`), applied over the empty outline.
fn refused_island() -> Vec<(fantasymapcraft_geom::MultiPolygon, fantasymapcraft_brush_model::Mode)> {
    let limits = fantasymapcraft_base::Limits::default();
    let owner = |n: u64| fantasymapcraft_base::ObjectId::from_raw(100 + n).unwrap();
    (0..64u64)
        .map(|seed| beside_a_long_edge(0x243_0000 + seed))
        .find(|bodies| {
            let budget = fantasymapcraft_region::RegionBudget::default();
            let mut outline = fantasymapcraft_brush_model::Outline::empty();
            for (n, (b, m)) in bodies.iter().take(2).enumerate() {
                outline = fantasymapcraft_region::stack_apply(&outline, b, *m, owner(n as u64), &limits, &budget).unwrap().outline;
            }
            let mut cells = fantasymapcraft_region::region_cells(&outline, &limits).unwrap();
            let (b, m) = &bodies[2];
            fantasymapcraft_region::stack_apply_in(&mut cells, b, *m, owner(2), &limits, &budget)
                .is_ok_and(|(_, w)| w.why == Some(fantasymapcraft_region::Whole::Refused))
        })
        .unwrap_or_else(|| panic!("no seed the cells refuse"))
}

/// D146 PR 2, ruling 1(c) and review round 1: a deep edit's replay stays within its reservation
/// and the overshoot `hold::deep` states ([`STATED_OVERSHOOT`]), counted by the process's
/// allocator under a hard limit (the replay given its reservation), where a step's
/// outline grows past what its window's estimate read and where a step goes through the whole
/// ring, whose stack rule's maps are not charged. On combs settled into the base, the first fill
/// deleted, so each replays from the base:
/// - **Intermediate growth** (15k): a bite of 20,000 vertices taken out of a tooth, six thin fills
///   over it and one hiding it, so that the steps over the bite rewrite detail neither the start nor
///   the stored outline has. Admitted by its command at its estimate (not staged again), alone it
///   takes the bite through the whole ring (its body outnumbers the start) and every later step in
///   the cells, the index built of the bite's result: its growth reserved.
/// - **An unpaired start** (15k, 20k, 30k): the comb with two holes touching at a point, stored as
///   two (as before the pairing rule), under three fills. Its first step goes through the whole
///   ring (`region::Whole::Unpaired`).
/// - **A step the cells refuse** (30k): an island far west of the comb whose last step is #243's
///   (`region::Whole::Refused`), under two fills.
///
/// A step through the whole ring is held beside the index only where both fit, and the reservation
/// holds the larger of the two, so none passes it by its coast: those cases are held to their
/// reservation and [`WHOLE_STEP_MARGIN`], the growth case to its reservation and the stated
/// overshoot. Each result equals what its command
/// committed. A child process of its own: an allocation past the limit aborts it.
#[test]
fn growth_or_a_whole_step_stays_within_the_reservation() {
    use fantasymapcraft_brush_model::{Mode, Outline, Owner, OwnerInterval, OwnerSpan};
    use fantasymapcraft_geom::{MultiPolygon, Polygon, Ring};
    const TEST: &str = "growth_or_a_whole_step_stays_within_the_reservation";
    if std::env::var_os(CHILD).is_none() {
        let (code, stdout, stderr) = fantasymapcraft_testkit::kill::process::run_test_alone(TEST, CHILD).unwrap();
        assert_eq!(code, Some(0), "the child failed (an allocation past the limit aborts it)\n{stdout}\n{stderr}");
        return;
    }
    let r = m0::registry();
    let limits = fantasymapcraft_base::Limits::default();
    let mu = m0::MU;
    let comb = |n: usize| {
        let (s, coast) = m0::world(n);
        stack_of(&s, coast).outline
    };
    // The bite: a sawtooth top of 20,000 vertices between y 90 and 110, x 300 to 700.
    let mut saw = vec![GridPoint::new(300 * mu, 20 * mu), GridPoint::new(700 * mu, 20 * mu)];
    saw.extend((0..20_000i64).map(|i| GridPoint::new(700 * mu - 400 * mu * i / 20_000, if i % 2 == 0 { 90 * mu } else { 110 * mu })));
    let saw = MultiPolygon::from_loops(&[saw], &limits, &fantasymapcraft_geom::BooleanBudget::default()).unwrap();
    let mut growth = vec![(rect_mu(3000, 140, 3100, 200), Mode::Add), (saw, Mode::Remove)];
    growth.extend((0..6).map(|k| (rect_mu(320 + 60 * k, 60, 340 + 60 * k, 115), Mode::Add)));
    growth.push((rect_mu(280, 10, 720, 120), Mode::Add));
    // The unpaired start: two triangular holes in the first tooth touching at (2000, 64).
    let unpaired = |comb: Outline| {
        let ring = |v: &[(i64, i64)]| Ring::new(v.iter().map(|&(x, y)| GridPoint::new(x * mu, y * mu)), &limits).unwrap();
        let outer = comb.rings().next().unwrap().to_ring().unwrap();
        let holes = [ring(&[(2000, 64), (1990, 64), (1990, 60)]), ring(&[(2000, 64), (2010, 60), (2010, 64)])];
        let region = MultiPolygon::new([Polygon::new(outer, holes)]);
        let owner = Owner::Entry(fantasymapcraft_base::ObjectId::from_raw(1).unwrap());
        let spans: Vec<Vec<OwnerSpan>> = region
            .rings()
            .map(|r| {
                r.edges().enumerate().map(|(n, (a, _))| OwnerSpan { from: a, interval: OwnerInterval { owner, segment: n as u32, t: [0.0, 1.0] } }).collect()
            })
            .collect();
        Outline::new(region, spans).unwrap()
    };
    let paired = || {
        vec![
            (rect_mu(3000, 140, 3100, 200), Mode::Add),
            (rect_mu(1000, 40, 1100, 100), Mode::Remove),
            (rect_mu(2500, -20, 2600, 20), Mode::Add),
            (rect_mu(3500, 100, 3600, 140), Mode::Remove),
        ]
    };
    let mut refused = vec![(rect_mu(3000, 140, 3100, 200), Mode::Add)];
    refused.extend(refused_island());
    refused.extend([(rect_mu(1000, 40, 1100, 100), Mode::Remove), (rect_mu(2500, -20, 2600, 20), Mode::Add)]);
    let cases = [
        ("growth 15k", comb(15_000), growth),
        ("unpaired 15k", unpaired(comb(15_000)), paired()),
        ("unpaired 20k", unpaired(comb(20_000)), paired()),
        ("unpaired 30k", unpaired(comb(30_000)), paired()),
        ("refused 30k", comb(30_000), refused),
    ];
    for (case, base, fills) in cases {
        let (mut s, coast) = fills_world(base, fills);
        let p = stack_of(&s, coast);
        let out = m0::deep_edit(&r, &mut s, coast, p.entries[0].id(), "delete", 0).unwrap_or_else(|e| panic!("{case}: refused: {e}"));
        assert_eq!(out.value["restaged"], false, "{case}: past its estimate: {:?}", out.value);
        let reserved = out.value["reserved_bytes"].as_u64().unwrap();
        let committed = stack_of(&s, coast).outline;
        m0::undo(&r, &mut s).unwrap();
        let (now, mark) = (ALLOC.allocated(), ALLOC.max_allocated());
        let pad: Vec<u8> = Vec::with_capacity(mark.saturating_sub(now));
        // A step through the whole ring is reserved for (the larger of it and the index): those
        // cases get no overshoot, but a mebibyte of margin; the growth case gets the stated one.
        let slack = if case.starts_with("growth") { STATED_OVERSHOOT } else { WHOLE_STEP_MARGIN };
        let (done, _) = alone_within(&s, &p, 0, fantasymapcraft_engine::EntryEdit::Delete, reserved, reserved + slack);
        let peak = ALLOC.max_allocated().saturating_sub(mark);
        drop(pad);
        let done = done.unwrap_or_else(|e| panic!("{case}: alone, refused: {e:?}"));
        let w = done.work;
        println!(
            "{DEEP_REPORT} {}",
            json!({ "case": case, "reserved": reserved, "charged": done.peak_bytes, "peak": peak, "whole": w.whole, "indexed": w.indexed, "rebuilt": w.cells.carry.rebuilt })
        );
        assert!(done.painted.outline == committed, "{case}: not what its command committed");
        if case.starts_with("growth") {
            // The bite, whose body outnumbers the start's vertices, goes through the whole ring
            // before the index is built of its result; every later step is taken in the cells.
            assert!(w.whole == 1 && w.indexed > p.base.as_ref().map_or(0, |b| b.outline.vertex_count()) as u64, "{case}: {w:?}");
        } else {
            assert!(w.whole >= 1, "{case}: no step through the whole ring: {w:?}");
        }
    }
}

const TAIL_REPORT: &str = "TAIL_PEAK";

/// What a tail revision's call of `Session::work` may allocate beside the room it reserved: an
/// empirical tolerance, measured, not an accounted bound. It covers the scheduler's own counting on
/// the calling thread (the union and its merges: two of its tables are kept out of the room by the
/// allowance, none is in `WorkReport::reserved`) and a new worker's making there, at most about
/// 0.7 MB at 60k.
const TAIL_BOOKKEEPING: u64 = 1 << 20;

/// P1b-M1c (review of M1c, P2-1 and (c)): every call of `Session::work` that runs a land tail's
/// revision allocates, at its peak, no more than the room it reserved for that revision (beside
/// [`TAIL_BOOKKEEPING`]): the first rough stroke on a fresh comb, whose first revision is whole
/// (its look has no rough owner, so the edge cannot be derived locally) and is reserved twice the
/// look and a local revision's room, and the local revisions after it, on combs of 15k and 60k
/// vertices under the default limits. The first stroke's tail runs at both sizes. A child process
/// of its own: the peak is the counting allocator's high-water mark over a pad that brings it to
/// the mark before each call.
#[test]
fn a_land_tail_revision_peaks_within_the_room_reserved_for_it() {
    const TEST: &str = "a_land_tail_revision_peaks_within_the_room_reserved_for_it";
    if std::env::var_os(CHILD).is_some() {
        run_tail_peaks();
        return;
    }
    let (code, stdout, stderr) = fantasymapcraft_testkit::kill::process::run_test_alone(TEST, CHILD).unwrap();
    assert_eq!(code, Some(0), "the child failed\n{stderr}");
    let reports: Vec<Value> = stdout.lines().filter_map(|l| l.split_once(TAIL_REPORT)).filter_map(|(_, r)| serde_json::from_str(r.trim()).ok()).collect();
    assert!(!reports.is_empty(), "nothing reported\n{stdout}");
    for coast in [15_000u64, 60_000] {
        let first: Vec<&Value> = reports.iter().filter(|r| r["coast"] == coast && r["stroke"] == 0).collect();
        assert!(first.iter().all(|r| r["ran"] == 1), "{coast}: the first stroke's tail did not run in every call");
        let ratio = |r: &Value| r["peak"].as_f64().unwrap_or(0.0) / r["reserved"].as_f64().unwrap_or(1.0).max(1.0);
        let worst = reports.iter().filter(|r| r["coast"] == coast && r["ran"] == 1).map(ratio).fold(0.0, f64::max);
        let whole = first.first().map(|r| ratio(r)).unwrap_or(0.0);
        let _ = writeln!(std::io::stderr(), "{coast}: the first (whole) revision's peak ÷ its room {whole:.3}; the worst of all {worst:.3}");
    }
    for r in &reports {
        let (peak, reserved) = (r["peak"].as_u64().unwrap(), r["reserved"].as_u64().unwrap());
        if peak > reserved {
            let _ = writeln!(std::io::stderr(), "past its room, within the bookkeeping: {r}");
        }
        assert!(peak <= reserved + TAIL_BOOKKEEPING, "a revision allocated past its room: {r}");
    }
}

/// The child of [`a_land_tail_revision_peaks_within_the_room_reserved_for_it`]: prints
/// `{coast, stroke, call, ran, reserved, peak}` for every call of two strokes' frames.
fn run_tail_peaks() {
    use fantasymapcraft_base::{Parallel, Sample, Tool};
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Mode};
    use fantasymapcraft_engine::{Class, StrokeSession, StrokeStart, StrokeTarget, WorkBudget};
    struct InOrder;
    impl Parallel for InOrder {
        fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
            (0..n).for_each(job);
        }
    }
    let ui = Authority::without_files(Caller::Ui);
    for coast in [15_000usize, 60_000] {
        let (mut s, id) = m0::world(coast);
        s.request_looks([id]);
        let idle = |s: &mut Session| {
            for _ in 0..64 {
                let r = s.work(&InOrder, WorkBudget { max_jobs: 8, backlog: 1024 }).unwrap();
                if r.backlog == 0 && r.ran == [0, 0, 0] {
                    break;
                }
            }
        };
        idle(&mut s);
        let mut rng = m0::Rng::new(0x7A11);
        for k in 0..2 {
            let start = StrokeStart {
                target: StrokeTarget::Object(id),
                brush: BrushRef { id: BrushId::new("land-rough").unwrap(), version: 1 },
                mode: Mode::Add,
                device: Device::Mouse,
                seed: None,
                roughness: None,
            };
            let mut stroke = StrokeSession::begin(&mut s, start, &ui).unwrap();
            let path = m0::land_path(&mut rng, m0::Place::Window);
            let samples: Vec<Sample> = path
                .iter()
                .enumerate()
                .map(|(i, &(x, y))| Sample { t_ms: 8.0 * i as f64, x, y, scale: m0::LAND_SCALE, pressure: None, tilt: None, twist: None, tool: Tool::Mouse })
                .collect();
            for (call, batch) in samples.chunks(1).enumerate() {
                stroke.push(&mut s, batch).unwrap();
                // A pad up to the high-water mark: what the call allocates raises the mark from it.
                let (now, mark) = (ALLOC.allocated(), ALLOC.max_allocated());
                let pad: Vec<u8> = Vec::with_capacity(mark.saturating_sub(now));
                let report = s.work(&InOrder, WorkBudget { max_jobs: 1, backlog: 64 }).unwrap();
                let peak = ALLOC.max_allocated().saturating_sub(mark);
                drop(pad);
                println!(
                    "{TAIL_REPORT} {}",
                    json!({ "coast": coast, "stroke": k, "call": call, "ran": report.ran[Class::Open as usize], "reserved": report.reserved, "peak": peak })
                );
            }
            stroke.seal(&mut s).unwrap();
            s.settle();
            idle(&mut s);
        }
    }
}

const LOOK_REPORT: &str = "LOOK_PEAK";

/// #485: every call of `Session::work` that derives a land look locally beside its previous look
/// allocates, at its peak, no more than the room it reserved for it (beside [`TAIL_BOOKKEEPING`],
/// the call's own counting), and what the scheduler holds after it grows by no more than that room:
/// on a large coast (the 60k comb, §5's window strokes), on a small edit (the 15k comb, a short
/// stroke across a tooth's edge) and on many rings (an archipelago of [`ISLANDS`] islands, a short
/// stroke across one's edge: the rings' bookkeeping, `RING_ENTRY`). Those looks are drawn without
/// a water line ([`LOOK`]); after the first stroke (a new owner's field, never local: tried, nothing
/// made, then derived whole) each is derived locally, none afresh. A look whose water line the call
/// derives takes the whole room instead (#508: the water line's working memory is bounded by no
/// reservation yet): on the small edit drawn in the development look, which has a water line, no
/// look is admitted locally and each after the first reserves more than the same stroke's look
/// without one. A child process of its own, the peak measured as in
/// `a_land_tail_revision_peaks_within_the_room_reserved_for_it`.
#[test]
fn an_incremental_look_peaks_within_the_room_reserved_for_it() {
    const TEST: &str = "an_incremental_look_peaks_within_the_room_reserved_for_it";
    if std::env::var_os(CHILD).is_some() {
        run_look_peaks();
        return;
    }
    let (code, stdout, stderr) = fantasymapcraft_testkit::kill::process::run_test_alone(TEST, CHILD).unwrap();
    assert_eq!(code, Some(0), "the child failed\n{stderr}");
    let reports: Vec<Value> = stdout.lines().filter_map(|l| l.split_once(LOOK_REPORT)).filter_map(|(_, r)| serde_json::from_str(r.trim()).ok()).collect();
    let of = |case: &str| -> Vec<&Value> { reports.iter().filter(|r| r["case"] == case).collect() };
    for case in ["large coast", "small edit", "many rings"] {
        let looks = of(case);
        let first: Vec<&&Value> = looks.iter().filter(|r| r["stroke"] == 0).collect();
        assert!(first.iter().any(|r| r["not_local"] == 1) && first.last().is_some_and(|r| r["fresh"] == true), "{case}: {first:?}");
        let later: Vec<&&Value> = looks.iter().filter(|r| r["stroke"] != 0).collect();
        assert!(later.len() >= 3, "{case}: too few looks derived\n{stdout}");
        for r in later {
            assert!(r["local"] == 1 && r["not_local"] == 0 && r["fresh"] == false, "{case}: not derived locally: {r}");
        }
        for r in looks {
            let (peak, reserved) = (r["peak"].as_u64().unwrap(), r["reserved"].as_u64().unwrap());
            assert!(peak <= reserved + TAIL_BOOKKEEPING, "{case}: a look allocated past its room: {r}");
            assert!(r["held_after"].as_u64().unwrap() <= r["held_before"].as_u64().unwrap() + reserved, "{case}: what is held grew past the room: {r}");
        }
    }
    let (water, plain) = (of("water line"), of("small edit"));
    assert!(water.iter().filter(|r| r["stroke"] != 0).count() >= 3, "too few looks with a water line derived\n{stdout}");
    for r in &water {
        assert!(r["local"] == 0 && r["not_local"] == 0, "a look with its water line due was admitted locally: {r}");
        // The same stroke's last look without a water line: derived locally after the first.
        let same = plain.iter().rev().find(|p| p["stroke"] == r["stroke"]).unwrap();
        if r["stroke"] != 0 {
            assert!(r["reserved"].as_u64() > same["reserved"].as_u64(), "a look with a water line reserved no more than the local room: {r} against {same}");
        }
    }
}

/// The islands of the archipelago [`an_incremental_look_peaks_within_the_room_reserved_for_it`]
/// strokes: a square grid of this many a side, [`ISLAND_PITCH`] map units apart.
const ISLANDS: i64 = 64;
const ISLAND_PITCH: i64 = 192;

/// A world whose land is [`ISLANDS`]² square islands 64 map units across, each side cut into four
/// jagged steps, a polygon fill applied by the stack rule.
fn archipelago() -> (Session, fantasymapcraft_base::ObjectId) {
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Outline, Painted, PolygonEntry};
    use fantasymapcraft_geom::{BooleanBudget, MultiPolygon};
    m0::world_of(|bk, limits| {
        let mu = m0::MU;
        let mut loops = Vec::new();
        for i in 0..ISLANDS {
            for j in 0..ISLANDS {
                let (x, y) = (i * ISLAND_PITCH * mu, j * ISLAND_PITCH * mu);
                let side = |k: i64| 16 * k * mu;
                let mut ring = Vec::new();
                ring.extend((0..4).map(|k| GridPoint::new(x + side(k), y + (k % 2) * mu)));
                ring.extend((0..4).map(|k| GridPoint::new(x + side(4) - (k % 2) * mu, y + side(k))));
                ring.extend((0..4).map(|k| GridPoint::new(x + side(4) - side(k), y + side(4) - (k % 2) * mu)));
                ring.extend((0..4).map(|k| GridPoint::new(x + (k % 2) * mu, y + side(4) - side(k))));
                loops.push(ring);
            }
        }
        let body = MultiPolygon::from_loops(&loops, limits, &BooleanBudget::default()).unwrap();
        let fill = Entry::polygon(PolygonEntry {
            id: bk.ids.allocate().unwrap(),
            brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
            seed: fantasymapcraft_base::Seed(3),
            mode: Mode::Add,
            body,
            tips: None,
        })
        .unwrap();
        let outline = fantasymapcraft_engine::apply_entry(&Outline::empty(), &fill, None, fantasymapcraft_base::Mu(0.5), limits).unwrap().outline;
        Painted { base: None, entries: vec![fill], outline }
    })
}

/// The child of [`an_incremental_look_peaks_within_the_room_reserved_for_it`]: prints
/// `{case, stroke, local, not_local, fresh, reserved, peak, held_before, held_after, samples,
/// rings}` for every call of `Session::work` that derived the coast's look after a stroke.
fn run_look_peaks() {
    use fantasymapcraft_base::{Parallel, Sample, Tool};
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Mode};
    use fantasymapcraft_engine::{Class, Drawing, StrokeSession, StrokeStart, StrokeTarget, WorkBudget};
    struct InOrder;
    impl Parallel for InOrder {
        fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
            (0..n).for_each(job);
        }
    }
    #[derive(Clone, Copy, PartialEq)]
    enum Strokes {
        Window,
        Short,
        Island,
    }
    let ui = Authority::without_files(Caller::Ui);
    // §5's window strokes on the large coast; on the small one, a short stroke across a tooth's
    // edge; on the archipelago, one across an island's left edge.
    let path = |strokes: Strokes, rng: &mut m0::Rng| match strokes {
        Strokes::Short => {
            let x = rng.int(200, 900) as f64;
            vec![(x, -12.0), (x + 8.0, 12.0)]
        }
        Strokes::Window => m0::land_path(rng, m0::Place::Window),
        Strokes::Island => {
            let (i, j) = (rng.int(0, ISLANDS), rng.int(0, ISLANDS));
            let (x, y) = ((i * ISLAND_PITCH) as f64, (j * ISLAND_PITCH + 32) as f64);
            vec![(x - 12.0, y), (x + 12.0, y + 8.0)]
        }
    };
    let plain = || read_look(LOOK.as_bytes(), &PackLimits::default()).unwrap();
    type World = fn() -> (Session, fantasymapcraft_base::ObjectId);
    let cases: [(&str, World, bool, Strokes); 4] = [
        ("large coast", || m0::world(60_000), true, Strokes::Window),
        ("small edit", || m0::world(15_000), true, Strokes::Short),
        ("many rings", archipelago, true, Strokes::Island),
        ("water line", || m0::world(15_000), false, Strokes::Short),
    ];
    for (case, world, without_water, strokes) in cases {
        let (s, id) = world();
        let mut s = if without_water { s.with_look(plain()) } else { s };
        s.request_looks([id]);
        let idle = |s: &mut Session| {
            for _ in 0..64 {
                let r = s.work(&InOrder, WorkBudget { max_jobs: 8, backlog: 1024 }).unwrap();
                if r.backlog == 0 && r.ran == [0, 0, 0] {
                    break;
                }
            }
        };
        idle(&mut s);
        let mut rng = m0::Rng::new(0x485);
        for k in 0..4 {
            let start = StrokeStart {
                target: StrokeTarget::Object(id),
                brush: BrushRef { id: BrushId::new("land-rough").unwrap(), version: 1 },
                mode: Mode::Add,
                device: Device::Mouse,
                seed: None,
                roughness: None,
            };
            let mut stroke = StrokeSession::begin(&mut s, start, &ui).unwrap();
            let path = path(strokes, &mut rng);
            let mut points = vec![path[0]];
            for w in path.windows(2) {
                let n = ((w[1].0 - w[0].0).abs().max((w[1].1 - w[0].1).abs()) / 4.0).ceil().max(1.0) as usize;
                points.extend((1..=n).map(|i| (w[0].0 + (w[1].0 - w[0].0) * i as f64 / n as f64, w[0].1 + (w[1].1 - w[0].1) * i as f64 / n as f64)));
            }
            let samples: Vec<Sample> = points
                .iter()
                .enumerate()
                .map(|(i, &(x, y))| Sample { t_ms: 8.0 * i as f64, x, y, scale: m0::LAND_SCALE, pressure: None, tilt: None, twist: None, tool: Tool::Mouse })
                .collect();
            stroke.push(&mut s, &samples).unwrap();
            stroke.seal(&mut s).unwrap();
            s.settle();
            for _ in 0..8 {
                let (trace, held_before) = (s.work_trace(), s.scheduler_charge());
                let (now, mark) = (ALLOC.allocated(), ALLOC.max_allocated());
                let pad: Vec<u8> = Vec::with_capacity(mark.saturating_sub(now));
                let report = s.work(&InOrder, WorkBudget { max_jobs: 1, backlog: 64 }).unwrap();
                let peak = ALLOC.max_allocated().saturating_sub(mark);
                drop(pad);
                if report.ran[Class::Derived as usize] == 1 {
                    let (fresh, samples, rings) = match s.look_of(id).map(|l| &l.drawing) {
                        Some(Drawing::Region { detailed, .. }) => (detailed.stats.fresh, detailed.stats.work.samples, detailed.rings().count()),
                        _ => (true, 0, 0),
                    };
                    let now = s.work_trace();
                    let (local, not_local) = (now.local_looks - trace.local_looks, now.not_local - trace.not_local);
                    println!(
                        "{LOOK_REPORT} {}",
                        json!({ "case": case, "stroke": k, "local": local, "not_local": not_local, "fresh": fresh, "reserved": report.reserved, "peak": peak, "held_before": held_before, "held_after": s.scheduler_charge(), "samples": samples, "rings": rings })
                    );
                }
                if report.backlog == 0 && report.ran == [0, 0, 0] {
                    break;
                }
            }
        }
    }
}

const COAST_REPORT: &str = "COAST_HELD";

/// The land style both sessions of [`the_derived_account_holds_what_a_coast_treatment_holds`]
/// draw in: a water line, and in one of them a coast table (World Parchment's ripples, HP-02's
/// shallows and hatching) beside it.
const WATER_LOOK: &str = r##"
id = "water"
name = "Water"
mode = "world"

[styles."world.land"]
fill = "#d8c49a"
water_line = { distance = 1.5, width = 0.15 }
"##;

const COAST_TABLE: &str = r##"coast = { smoothing = 0.5, ripples = { count = 3, first = 3.0, spacing = 3.0, growth = 1.2, fade = 0.5, pen = { width = 0.3, swell = 0.4, wobble = 0.3, breaks = 0.0 } }, shallows = { distance = 8.0, bands = 4, opacity = 0.6, colour = "#a8d3d6" }, hatching = { near = 2.0, far = 6.0, spacing = 1.0, jitter = 0.5, pen = { width = 0.25, swell = 0.3, wobble = 0.1, breaks = 0.0 } } }
"##;

/// R5 CO1b B2: what the derived account charges for a land look's coast treatment is what the
/// treatment holds, by the counting allocator, when the look is first derived, when a stroke
/// across its coast replaces it with the next revision's (the set's unchanged areas shared), and
/// when it is evicted. Two sessions of the same island and the same stroke, one in a look whose
/// land style has a coast table and one without: at each step, the difference of what the
/// allocator holds after it and before (`Session::work` alone, the stroke committed outside it)
/// equals the difference of the derived account (`Session::measure_memory`), byte for byte:
/// everything but the treatment (the edge, the water line, the scheduler's maps and tables) is
/// the same in both, so it cancels, and every allocation of the treatment (its regions, the set's
/// lists, the shared empty spine) is charged by its size. A child process of its own, as the
/// other peaks here.
#[test]
fn the_derived_account_holds_what_a_coast_treatment_holds() {
    const TEST: &str = "the_derived_account_holds_what_a_coast_treatment_holds";
    if std::env::var_os(CHILD).is_some() {
        run_coast_held();
        return;
    }
    let (code, stdout, stderr) = fantasymapcraft_testkit::kill::process::run_test_alone(TEST, CHILD).unwrap();
    assert_eq!(code, Some(0), "the child failed\n{stderr}");
    let reports: Vec<Value> = stdout.lines().filter_map(|l| l.split_once(COAST_REPORT)).filter_map(|(_, r)| serde_json::from_str(r.trim()).ok()).collect();
    let of = |session: &str, phase: &str| {
        reports.iter().find(|r| r["session"] == session && r["phase"] == phase).cloned().unwrap_or_else(|| panic!("no {session} {phase}\n{stdout}"))
    };
    for phase in ["first", "stroke", "evicted"] {
        let (coast, plain) = (of("coast", phase), of("plain", phase));
        let delta = |key: &str| coast[key].as_i64().unwrap() - plain[key].as_i64().unwrap();
        let (held, charged) = (delta("alloc"), delta("derived"));
        let _ = writeln!(std::io::stderr(), "{phase}: the treatment held {held} bytes more, and was charged {charged}");
        assert!(coast["treated"] == (phase != "evicted") && plain["treated"] == false, "{phase}: {coast} {plain}");
        // The treatment is there to count: a first look holds it, an eviction frees it.
        let moved = if phase == "evicted" { -held } else { held };
        assert!(phase == "stroke" || moved > 64 << 10, "{phase}: the treatment held only {held} bytes");
        assert_eq!(held, charged, "{phase}: what the treatment holds and what is charged for it");
    }
}

/// The island of [`run_coast_held`]: a jagged polygon some 200 map units across.
fn coast_island(bk: &mut Bookkeeping, limits: &fantasymapcraft_base::Limits) -> fantasymapcraft_brush_model::Painted {
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Outline, Painted, PolygonEntry};
    use fantasymapcraft_geom::{BooleanBudget, MultiPolygon};
    let ring: Vec<GridPoint> =
        [(0, 0), (80, 10), (120, -20), (160, 30), (150, 90), (180, 140), (120, 170), (90, 130), (40, 180), (-10, 140), (10, 90), (-30, 40)]
            .into_iter()
            .map(|(x, y)| GridPoint::new(x * m0::MU, y * m0::MU))
            .collect();
    let body = MultiPolygon::from_loops(&[ring], limits, &BooleanBudget::default()).unwrap();
    let brush = BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 };
    let fill =
        Entry::polygon(PolygonEntry { id: bk.ids.allocate().unwrap(), brush, seed: fantasymapcraft_base::Seed(3), mode: Mode::Add, body, tips: None }).unwrap();
    let outline = fantasymapcraft_engine::apply_entry(&Outline::empty(), &fill, None, fantasymapcraft_base::Mu(0.5), limits).unwrap().outline;
    Painted { base: None, entries: vec![fill], outline }
}

/// The child of [`the_derived_account_holds_what_a_coast_treatment_holds`]: prints `{session,
/// phase, alloc, derived, treated}` for each step of each session.
fn run_coast_held() {
    use fantasymapcraft_base::{Parallel, Sample, Tool};
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Mode};
    use fantasymapcraft_engine::memory::MemoryLimits;
    use fantasymapcraft_engine::{Drawing, StrokeSession, StrokeStart, StrokeTarget, WorkBudget};
    struct InOrder;
    impl Parallel for InOrder {
        fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
            (0..n).for_each(job);
        }
    }
    let idle = |s: &mut Session| {
        for _ in 0..64 {
            let r = s.work(&InOrder, WorkBudget { max_jobs: 8, backlog: 1024 }).unwrap();
            if r.backlog == 0 && r.ran == [0, 0, 0] {
                break;
            }
        }
    };
    let ui = Authority::without_files(Caller::Ui);
    for (session, text) in [("coast", format!("{WATER_LOOK}{COAST_TABLE}")), ("plain", WATER_LOOK.to_owned())] {
        let (s, id) = m0::world_of(coast_island);
        let mut s = s.with_look(read_look(text.as_bytes(), &PackLimits::default()).unwrap()).with_coast_treatments(true);
        // What one step of the scheduler adds to what the allocator holds and to the derived
        // account, measured around it alone.
        let step = |s: &mut Session, phase: &str, act: &dyn Fn(&mut Session)| {
            let derived = s.measure_memory().accounts.derived;
            let alloc = ALLOC.allocated();
            act(s);
            let alloc = ALLOC.allocated() as i64 - alloc as i64;
            let derived = s.measure_memory().accounts.derived as i64 - derived as i64;
            let treated = matches!(s.look_of(id).map(|l| &l.drawing), Some(Drawing::Region { water: Some(w), .. }) if w.coast.is_some());
            println!("{COAST_REPORT} {}", json!({ "session": session, "phase": phase, "alloc": alloc, "derived": derived, "treated": treated }));
        };
        step(&mut s, "first", &idle);
        // A stroke across the island's east coast: the look of the next revision replaces it.
        let start = StrokeStart {
            target: StrokeTarget::Object(id),
            brush: BrushRef { id: BrushId::new("land-rough").unwrap(), version: 1 },
            mode: Mode::Add,
            device: Device::Mouse,
            seed: None,
            roughness: None,
        };
        let mut stroke = StrokeSession::begin(&mut s, start, &ui).unwrap();
        let samples: Vec<Sample> = (0..40)
            .map(|i| {
                let t = f64::from(i);
                Sample { t_ms: 8.0 * t, x: 140.0 + 2.0 * t, y: 60.0 + t, scale: m0::LAND_SCALE, pressure: None, tilt: None, twist: None, tool: Tool::Mouse }
            })
            .collect();
        stroke.push(&mut s, &samples).unwrap();
        stroke.seal(&mut s).unwrap();
        s.settle();
        step(&mut s, "stroke", &idle);
        // No room for any look: it is evicted.
        step(&mut s, "evicted", &|s: &mut Session| {
            s.set_memory_limits(MemoryLimits { derived_cap: 0, ..s.memory_limits() }).unwrap();
            idle(s);
        });
    }
}

#[test]
fn comb_pdf() {
    case("comb_pdf", "comb", "export.pdf");
}
#[test]
fn small_pdf() {
    case("small_pdf", "small", "export.pdf");
}

/// Per-use symbol expansion and pattern resources must fit the measured writer estimate.
#[test]
fn instances_patterns_pdf() {
    case("instances_patterns_pdf", "instances", "export.pdf");
}
