//! Drawing a part of a raster allocates no more than [`Raster::part_bytes`] says, before it is
//! drawn: every allocation is counted by a counting global allocator. Each case is a test that runs
//! itself again, alone, in a process of its own (`run_test_alone`); in that child, every part of a 4096-pixel image is
//! drawn under a hard limit of exactly its bound above what was allocated before (an allocation
//! past it fails, and the process aborts), and the first part's peak is reported against its bound. Whole exports drawn on
//! eight threads are held to what `write_png_within` says they hold, too.
//!
//! A binary of its own, not a module of `tests/it` (AGENTS.md rule 30): a global allocator counts
//! every allocation of its process, so it must not run beside other tests.

use std::io::Write;
use std::sync::Arc;

use cap::Cap;
use fantasymapcraft_base::Limits;
use fantasymapcraft_base::io::{IoRefusal, Sink};
use fantasymapcraft_base::parallel::Threads;
use fantasymapcraft_derive::{CancelToken, DisplayList, Item, Lod, NoProgress, Opacity, Paint, PathStyle, Target, ViewId};
use fantasymapcraft_doc::CoreKind;
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring, Winding};
use fantasymapcraft_pack::Colour;
use fantasymapcraft_render::{ExportError, PixelRect, Raster, write_png_within};

#[global_allocator]
static ALLOC: Cap<std::alloc::System> = Cap::new(std::alloc::System, usize::MAX);

/// Quanta per pixel at 4096 pixels across a 4096-unit square.
const Q: i64 = 1024;
const SIDE: u32 = 4096;

fn polygon(points: &[(f64, f64)]) -> Arc<MultiPolygon> {
    let ring = Ring::new(points.iter().map(|&(x, y)| GridPoint::new((x * Q as f64) as i64, (y * Q as f64) as i64)), &Limits::default()).unwrap();
    Arc::new(MultiPolygon::new([Polygon::new(ring.with_winding(Winding::CounterClockwise), [])]))
}

fn fill(points: &[(f64, f64)], c: u8) -> Item {
    Item::Path { geom: polygon(points), style: PathStyle::Fill, paint: Paint::Solid(Colour([c, 0x80, 0x40, 0xff])) }
}

/// The display list of each case, on a 4096-unit square.
fn items(case: &str) -> Vec<Item> {
    match case {
        // Tall teeth: many vertical edges, each across every band.
        "comb" => {
            let mut ring = vec![(8.0, 4090.0)];
            for k in 0..900 {
                let x = 8.0 + 4.5 * f64::from(k);
                ring.extend([(x, 4080.0), (x, 8.0), (x + 2.25, 8.0), (x + 2.25, 4080.0)]);
            }
            ring.push((8.0 + 4.5 * 900.0, 4090.0));
            vec![fill(&ring, 0x30)]
        }
        // Large shapes over each other: every pixel covered many times.
        "dense" => (0..120)
            .map(|k| {
                let d = f64::from(k) * 15.0;
                fill(&[(d, 0.0), (4096.0, d), (4096.0 - d, 4096.0), (0.0, 4096.0 - d)], k as u8)
            })
            .collect(),
        // Many small objects, each its own group (as the display list draws objects).
        "small" => (0..2500)
            .map(|k| {
                let (x, y) = (8.0 + 81.0 * f64::from(k % 50), 8.0 + 81.0 * f64::from(k / 50));
                Item::Group {
                    layer: CoreKind::WorldLand,
                    object: None,
                    consequence: false,
                    opacity: Opacity::OPAQUE,
                    clip: None,
                    items: vec![fill(&[(x, y), (x + 60.0, y), (x + 60.0, y + 60.0), (x, y + 60.0)], k as u8)],
                }
            })
            .collect(),
        // Translucent groups, nested: blending buffers.
        "groups" => (0..40)
            .map(|k| {
                let d = f64::from(k) * 50.0;
                let inner = Item::Group {
                    layer: CoreKind::WorldLand,
                    object: None,
                    consequence: false,
                    opacity: Opacity::new(0.5).unwrap(),
                    clip: None,
                    items: vec![fill(&[(d, d), (4000.0, d), (4000.0, 4000.0), (d, 4000.0)], k as u8)],
                };
                Item::Group {
                    layer: CoreKind::WorldWater,
                    object: None,
                    consequence: false,
                    opacity: Opacity::new(0.7).unwrap(),
                    clip: None,
                    items: vec![inner],
                }
            })
            .collect(),
        // A hundred thousand empty translucent groups: what each group costs however little it
        // draws.
        "empty" => (0..100_000)
            .map(|_| Item::Group {
                layer: CoreKind::WorldLand,
                object: None,
                consequence: false,
                opacity: Opacity::new(0.5).unwrap(),
                clip: None,
                items: vec![],
            })
            .collect(),
        other => panic!("no case {other}"),
    }
}

/// Set in the child process that runs a case (see [`case`]).
const CHILD: &str = "FMC_MEMORY_CASE_CHILD";
/// The line the child reports its figures on.
const REPORT: &str = "memory-report:";

/// A file nobody keeps.
struct Nowhere;

impl Sink for Nowhere {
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

/// The child of an export's case: `case` drawn `width` × `height` pixels on eight threads, first within what it says it needs
/// at least, then with room, each under the hard limit of what it says it holds, beside the prepared scene.
fn run_export(case: &str, (width, height): (u32, u32)) {
    let dl = DisplayList::new(items(case), Default::default(), ViewId(1), Lod::FULL).unwrap();
    let area = GridRect::new(GridPoint::new(0, 0), GridPoint::new(i64::from(width) * Q, i64::from(height) * Q));
    let target = Target::raster(area, width, height).unwrap();
    let write = |allowance: u64| write_png_within(&dl, target, &mut Nowhere, &Threads(8), &CancelToken::new(), &NoProgress, allowance);
    let Err(ExportError::OverBudget { needed, .. }) = write(0) else { panic!("nothing is drawn in no memory") };
    let before = ALLOC.allocated();
    let scene = Raster::prepare(&dl, target, &CancelToken::new(), &NoProgress).unwrap();
    // While its lists grow, the old ones and the new are alive at once.
    let scene_bytes = 2 * (ALLOC.allocated() - before);
    drop(scene);
    let mut bounds = Vec::new();
    for allowance in [needed, u64::MAX] {
        let bound = write(allowance).unwrap();
        assert!(bound <= allowance);
        let before = ALLOC.allocated();
        ALLOC.set_limit(before + scene_bytes + usize::try_from(bound).unwrap()).unwrap();
        write(allowance).unwrap();
        ALLOC.set_limit(usize::MAX).unwrap();
        bounds.push(bound);
    }
    println!("{REPORT} {} {} 0", bounds.len(), bounds[1]);
}

/// The child: draws every part of the case under the hard limit, and reports the first part's
/// bound and peak.
fn run_case(case: &str) {
    let dl = DisplayList::new(items(case), Default::default(), ViewId(1), Lod::FULL).unwrap();
    let area = GridRect::new(GridPoint::new(0, 0), GridPoint::new(i64::from(SIDE) * Q, i64::from(SIDE) * Q));
    let raster = Raster::prepare(&dl, Target::raster(area, SIDE, SIDE).unwrap(), &CancelToken::new(), &NoProgress).unwrap();
    let (mut first, mut parts) = (None, 0);
    for i in 0..raster.bands() {
        let rect: PixelRect = raster.band_rect(i).unwrap();
        let bound = raster.part_bytes(rect);
        let before = ALLOC.allocated();
        let high_before = ALLOC.max_allocated();
        ALLOC.set_limit(before + usize::try_from(bound).unwrap()).unwrap();
        let pixels = raster.draw(rect, &CancelToken::new()).unwrap();
        ALLOC.set_limit(usize::MAX).unwrap();
        drop(pixels);
        let high = ALLOC.max_allocated();
        if first.is_none() && high > high_before {
            first = Some((bound, high - before));
        }
        parts += 1;
    }
    let (bound, peak) = first.unwrap_or((0, 0));
    println!("{REPORT} {parts} {bound} {peak}");
}

/// Runs `case` in a process of its own (the test `test`, alone, as the child) and checks it: the
/// child exits cleanly (an allocation past the hard limit aborts it) and its first part's peak is
/// within its bound.
fn case(test: &str, case: &str) {
    case_of(test, case, || run_case(case));
}

/// [`case`], the child running `child`.
fn case_of(test: &str, case: &str, child: impl FnOnce()) {
    if std::env::var_os(CHILD).is_some() {
        child();
        return;
    }
    let (code, stdout, stderr) = fantasymapcraft_testkit::kill::process::run_test_alone(test, CHILD).unwrap();
    let fields: Vec<u64> =
        stdout.lines().find_map(|l| l.split_once(REPORT).map(|(_, r)| r)).unwrap_or("").split_whitespace().filter_map(|f| f.parse().ok()).collect();
    assert_eq!(code, Some(0), "{case}: the child failed (an allocation past the bound aborts it)\n{stderr}");
    let (parts, bound, peak) = (fields.first().copied().unwrap_or(0), fields.get(1).copied().unwrap_or(0), fields.get(2).copied().unwrap_or(0));
    assert!(parts > 0, "{case}: the child reported nothing\n{stdout}");
    let ratio = if peak > 0 { format!("{:.2}", bound as f64 / peak as f64) } else { "n/a".into() };
    let _ = writeln!(std::io::stderr(), "{case}: {parts} parts, first part bound {bound}, peak {peak}, bound / peak = {ratio}");
    assert!(peak <= bound, "{case}: drawing a part allocated more than its bound");
}

#[test]
fn comb() {
    case("comb", "comb");
}

#[test]
fn dense() {
    case("dense", "dense");
}

#[test]
fn small() {
    case("small", "small");
}

#[test]
fn groups() {
    case("groups", "groups");
}

#[test]
fn empty() {
    case("empty", "empty");
}

#[test]
fn an_export_of_many_shapes() {
    case_of("an_export_of_many_shapes", "small", || run_export("small", (SIDE, SIDE)));
}

/// So narrow that a part's pixels weigh less than what is kept about it.
#[test]
fn an_export_one_pixel_wide() {
    case_of("an_export_one_pixel_wide", "dense", || run_export("dense", (1, 16_384)));
}
