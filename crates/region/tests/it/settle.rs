//! Settling (P1b-O6, CONCEPT B.5, H11): the oldest entries folded into the base as runs that keep
//! their owners' look. E8's four checks at settling, what holds after it, and K3's property test
//! over random stacks, settles, deletions and reshapes, each against the same stack never settled.

mod golden;
mod moved;

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::blake3::Hasher;
use fantasymapcraft_base::{Limits, Mu, ObjectId, Seed};
use fantasymapcraft_brush::BodyBudget;
use fantasymapcraft_brush_model::painted::RunOutput;
use fantasymapcraft_brush_model::{BrushRef, Device, Entry, EntryContent, Mode, Outline, Overrides, Owner, Painted, PolygonEntry, Recipe};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, MultiPolygon};
use fantasymapcraft_region::{
    Checkpoints, DeepEdit, Detailed, EdgeBudget, EdgeStyle, EdgeStyles, Flow, Lod, Progress, RegionBudget, SettleError, Settled, StackOp, StackOps,
    WaterBudget, WaterLine, deep_edit, derive, edge_styles, ribbon_entry_body, settle, stack_apply, water_line,
};

use crate::{Q, knots, land_rough, ribbon};

fn id(n: u64) -> ObjectId {
    ObjectId::from_raw(n).unwrap()
}

fn go_on(_: Progress) -> Flow {
    Flow::Continue
}

fn land() -> Recipe {
    land_rough()
}

fn land_ref() -> BrushRef {
    let r = land();
    BrushRef { id: r.id.clone(), version: r.version }
}

fn poly(points: &[(i64, i64)]) -> Option<MultiPolygon> {
    let ring: Vec<GridPoint> = points.iter().map(|&(x, y)| GridPoint::new(x, y)).collect();
    MultiPolygon::from_loops(&[ring], &Limits::default(), &BooleanBudget::default()).ok().filter(|m| !m.is_empty())
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo) as u64) as i64
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// A stack: its entries and their bodies, one each.
#[derive(Clone)]
struct Scene {
    entries: Vec<Entry>,
    bodies: Vec<MultiPolygon>,
}

/// A Land-rough ribbon through `points` (quanta), its body.
fn ribbon_entry(owner: ObjectId, points: &[(i64, i64)], mode: Mode, seed: u64, roughness: Option<f64>) -> Option<(Entry, MultiPolygon)> {
    let recipe = land();
    // Draw scales of 0.5 to 2 map units per pixel, so a run's edge depends on the one it keeps.
    let draw_scale = 0.5 + (seed % 4) as f64 * 0.5;
    let mut r = ribbon(knots(points, |_| 50_000), draw_scale, Device::Pen);
    r.id = owner;
    r.brush = land_ref();
    r.seed = Seed(seed);
    r.mode = mode;
    r.overrides = Overrides { roughness, ..Overrides::default() };
    let body = ribbon_entry_body(&r, &recipe, Mu(0.0), None, &Limits::default(), &BodyBudget::of(&recipe.budget)).ok().filter(|b| !b.is_empty())?;
    Some((Entry::ribbon(r).unwrap(), body))
}

fn polygon_entry(owner: ObjectId, body: MultiPolygon, mode: Mode, seed: u64) -> (Entry, MultiPolygon) {
    let brush = BrushRef { id: fantasymapcraft_brush_model::BrushId::new("land.fill").unwrap(), version: 1 };
    (Entry::polygon(PolygonEntry { id: owner, brush, seed: Seed(seed), mode, body: body.clone(), tips: None }).unwrap(), body)
}

impl Rng {
    /// An entry owned by `owner` within `±span` units: a Land-rough stroke (two in three, some with
    /// a roughness override), else a rectangle or a triangle; a third of them `Remove`.
    fn entry(&mut self, owner: ObjectId, span: i64) -> (Entry, MultiPolygon) {
        loop {
            let mode = if self.next().is_multiple_of(3) { Mode::Remove } else { Mode::Add };
            let point = |rng: &mut Rng| (rng.range(-span * Q, span * Q), rng.range(-span * Q, span * Q));
            let seed = self.next();
            let made = match self.next() % 6 {
                0 => {
                    let (x, y) = point(self);
                    let (w, h) = (Q * self.range(20, 120), Q * self.range(20, 120));
                    poly(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)]).map(|b| polygon_entry(owner, b, mode, seed))
                }
                1 => poly(&[point(self), point(self), point(self)]).map(|b| polygon_entry(owner, b, mode, seed)),
                k => {
                    let roughness = (k == 5).then(|| self.range(1, 100) as f64 / 100.0);
                    ribbon_entry(owner, &[point(self), point(self), point(self)], mode, seed, roughness)
                }
            };
            if let Some(m) = made {
                return m;
            }
        }
    }
}

impl Scene {
    fn random(seed: u64, depth: usize, span: i64) -> Self {
        let mut rng = Rng(seed);
        let (entries, bodies) = (0..depth).map(|i| rng.entry(id(i as u64 + 1), span)).unzip();
        Self { entries, bodies }
    }

    fn ops(&self) -> Vec<StackOp<'_>> {
        self.entries.iter().zip(&self.bodies).map(|(e, body)| StackOp::Body { body, mode: e.mode(), owner: e.id(), budget: RegionBudget::default() }).collect()
    }

    /// The object: the stack folded over `base` by appends, with the checkpoints they leave.
    fn painted_over(&self, base: Option<fantasymapcraft_brush_model::Base>) -> Result<(Painted, Checkpoints), String> {
        let limits = Limits::default();
        let mut outline = base.as_ref().map_or_else(Outline::empty, |b| b.outline.clone());
        let mut checkpoints = Checkpoints::new(&outline);
        for op in self.ops() {
            let StackOp::Body { body, mode, owner, budget } = op;
            outline = stack_apply(&outline, body, mode, owner, &limits, &budget).map_err(|e| format!("{e:?}"))?.outline;
            checkpoints.appended(&op, &outline);
        }
        Ok((Painted { base, entries: self.entries.clone(), outline }, checkpoints))
    }

    fn painted(&self) -> Result<(Painted, Checkpoints), String> {
        self.painted_over(None)
    }
}

fn recipes<'r>(recipe: &'r Recipe) -> impl Fn(&BrushRef) -> Option<&'r Recipe> {
    move |b: &BrushRef| (b.id == recipe.id && b.version == recipe.version).then_some(recipe)
}

fn settle_scene(scene: &Scene, painted: &Painted, len: usize, checkpoints: &Checkpoints) -> Result<Settled, SettleError> {
    let recipe = land();
    settle(painted, &scene.ops(), len, checkpoints, recipes(&recipe), &Limits::default(), &mut go_on)
}

/// The hash of every ring's vertices (E8 (a)).
fn vertex_hash(o: &Outline) -> [u8; 32] {
    let mut h = Hasher::new();
    for ring in o.to_region().rings() {
        h.update(&(ring.points().len() as u64).to_le_bytes());
        for p in ring.points() {
            h.update(&p.x.to_le_bytes()).update(&p.y.to_le_bytes());
        }
    }
    h.finalize()
}

/// The polygons' hole counts in order: rings, holes and nesting as canonical order gives them.
fn topology(m: &MultiPolygon) -> Vec<usize> {
    m.polygons().iter().map(|p| p.holes().len()).collect()
}

/// The symmetric Hausdorff distance between two boundaries, in quanta: every vertex and edge
/// middle of each against the nearest edge of the other (0 for equal regions).
fn boundary_distance(a: &MultiPolygon, b: &MultiPolygon) -> f64 {
    if a == b {
        return 0.0;
    }
    one_way(a, b).max(one_way(b, a))
}

fn one_way(a: &MultiPolygon, b: &MultiPolygon) -> f64 {
    const CELL: i64 = 1 << 12;
    let mut grid: BTreeMap<(i64, i64), Vec<(GridPoint, GridPoint)>> = BTreeMap::new();
    for ring in b.rings() {
        for (p, q) in ring.edges() {
            for cx in p.x.min(q.x).div_euclid(CELL)..=p.x.max(q.x).div_euclid(CELL) {
                for cy in p.y.min(q.y).div_euclid(CELL)..=p.y.max(q.y).div_euclid(CELL) {
                    grid.entry((cx, cy)).or_default().push((p, q));
                }
            }
        }
    }
    let nearest = |x: [f64; 2]| {
        let (cx, cy) = ((x[0] as i64).div_euclid(CELL), (x[1] as i64).div_euclid(CELL));
        let mut best = f64::INFINITY;
        for k in 0..64i64 {
            for dx in -k..=k {
                for dy in -k..=k {
                    if dx.abs() != k && dy.abs() != k {
                        continue;
                    }
                    for &(p, q) in grid.get(&(cx + dx, cy + dy)).map_or(&[][..], Vec::as_slice) {
                        best = best.min(segment_distance(x, p, q));
                    }
                }
            }
            if best <= (k * CELL) as f64 {
                break;
            }
        }
        best
    };
    let mut worst: f64 = 0.0;
    for ring in a.rings() {
        for (p, q) in ring.edges() {
            for x in [[p.x as f64, p.y as f64], [(p.x as f64 + q.x as f64) / 2.0, (p.y as f64 + q.y as f64) / 2.0]] {
                worst = worst.max(nearest(x));
            }
        }
    }
    worst
}

pub fn segment_distance(x: [f64; 2], a: GridPoint, b: GridPoint) -> f64 {
    let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
    let (dx, dy) = (bx - ax, by - ay);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((x[0] - ax) * dx + (x[1] - ay) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (ex, ey) = (ax + t * dx - x[0], ay + t * dy - x[1]);
    (ex * ex + ey * ey).sqrt()
}

/// δ, the channel-fit tolerance, and τ_settle = A · δ + 2 quanta (plan P1b §5).
fn tau(a: f64) -> f64 {
    a * fantasymapcraft_region::CHANNEL_FIT + 2.0
}

/// The largest slope-limited amplitude among `styles`.
fn largest_amp(styles: &EdgeStyles) -> f64 {
    styles.values().map(EdgeStyle::limited_amp).fold(0.0, f64::max)
}

/// The derived edge at the finest level of detail, with the styles `edge_styles` gives.
fn derived(p: &Painted) -> (Detailed, EdgeStyles) {
    let recipe = land();
    let (styles, unstyled) = edge_styles(p, recipes(&recipe)).unwrap();
    assert!(unstyled.missing.iter().all(|b| b.id.as_str() == "land.fill") && unstyled.refused.is_empty(), "{unstyled:?}");
    let d = derive(&p.outline, &styles, Lod::FULL, &Limits::default(), &EdgeBudget::default(), None).unwrap();
    (d, styles)
}

fn line() -> WaterLine {
    WaterLine::new(Mu(1.5), Mu(0.15)).unwrap()
}

fn water(d: &Detailed) -> MultiPolygon {
    water_line(&d.region_in(None), &line(), &Limits::default(), &WaterBudget::default()).unwrap()
}

/// `outline` with the entries in `settled` renamed to the runs settling makes of them.
fn renamed(outline: &Outline, settled: &BTreeSet<ObjectId>) -> Outline {
    outline.with_owners(&|o| match o {
        Owner::Entry(e) if settled.contains(&e) => Owner::BaseRun(e),
        o => o,
    })
}

/// Settling commutes exactly with later edits after owner renaming (B.5 invariant 2).
/// Check topology, owners and boundary distance first to diagnose specific failures.
fn assert_exact_commutation(what: &str, a: &Outline, b: &Outline) {
    let (ra, rb) = (a.to_region(), b.to_region());
    assert_eq!(topology(&ra), topology(&rb), "{what}: the topology differs");
    let owners = |o: &Outline| o.owners().collect::<BTreeSet<_>>();
    assert_eq!(owners(a), owners(b), "{what}: the owners differ");
    let d = boundary_distance(&ra, &rb);
    assert!(d <= 2.0, "{what}: the boundaries are {d} quanta apart");
    assert_eq!(a, b, "{what}: settling must commute with later edits bit for bit");
}

/// E8 (a) and (d): settling leaves every stored vertex as it was (the rings' hash), and the water
/// line, drawn from the derived edge, within τ_settle of the water line before, with the same
/// topology; checked on seeded random stacks of strokes and fills settled at random depths.
#[test]
fn settling_keeps_stored_coordinates_exact_and_the_water_line_within_tolerance() {
    let (mut settles, mut worst, mut lines) = (0, 0.0f64, 0);
    for seed in 0..8u64 {
        let scene = Scene::random(seed, 12, 150);
        let Ok((painted, checkpoints)) = scene.painted() else { continue };
        let len = 1 + Rng(seed + 50).below(scene.entries.len() - 1);
        let s = settle_scene(&scene, &painted, len, &checkpoints).unwrap();
        assert_eq!(s.settled, len, "seed {seed}: a fold was refused: {:?}", s.refused);
        settles += 1;
        assert_eq!(vertex_hash(&s.painted.outline), vertex_hash(&painted.outline), "seed {seed}: a stored vertex changed");
        let (before, styles) = derived(&painted);
        let (after, _) = derived(&s.painted);
        let (wb, wa) = (water(&before), water(&after));
        if !wb.is_empty() {
            lines += 1;
        }
        assert_eq!(topology(&wb), topology(&wa), "seed {seed}: the water line's topology changed");
        let d = boundary_distance(&wb, &wa);
        worst = worst.max(d);
        assert!(d <= tau(largest_amp(&styles)), "seed {seed}: the water line moved {d} quanta");
    }
    assert!(settles >= 6 && lines >= 6, "{settles} settles, {lines} water lines");
    eprintln!("E8 (d): {settles} settles, the water line at most {worst} quanta from before");
}

/// E8 (b): every span a settled entry owned is owned by the base run of that entry, with the same
/// segment and interval (its provenance), and every other span is as it was; each run carries its
/// entry's brush, seed, overrides, draw scale, body segment count and roughness channel; runs are
/// made for coast the stored outline hides, too, and an address on a settled entry is the same
/// point of its run.
#[test]
fn settling_maps_every_owner_to_a_base_run_with_its_provenance() {
    let (mut renamed_spans, mut hidden, mut channels) = (0, 0, 0);
    for seed in 0..10u64 {
        let scene = Scene::random(seed + 100, 12, 150);
        let Ok((painted, checkpoints)) = scene.painted() else { continue };
        let len = 2 + Rng(seed).below(scene.entries.len() - 2);
        let s = settle_scene(&scene, &painted, len, &checkpoints).unwrap();
        let settled: BTreeSet<ObjectId> = scene.entries.iter().take(len).map(Entry::id).collect();
        assert!(settled.iter().all(|&e| s.was_settled(e)), "seed {seed}");
        let base = s.painted.base.as_ref().unwrap();
        let runs: BTreeMap<ObjectId, _> = base.runs.iter().map(|r| (r.id, r)).collect();
        for (before, after) in painted.outline.spans().zip(s.painted.outline.spans()) {
            let (before, after): (Vec<_>, Vec<_>) = (before.copied().collect(), after.copied().collect());
            assert_eq!(before.len(), after.len(), "seed {seed}: the spans were cut otherwise");
            for (b, a) in before.iter().zip(&after) {
                assert_eq!((b.from, b.interval.segment, b.interval.t), (a.from, a.interval.segment, a.interval.t), "seed {seed}");
                match b.interval.owner {
                    Owner::Entry(e) if settled.contains(&e) => {
                        assert_eq!(a.interval.owner, Owner::BaseRun(e), "seed {seed}: a settled span's owner");
                        assert!(runs.contains_key(&e), "seed {seed}: no run for entry {e:?}");
                        renamed_spans += 1;
                    }
                    other => assert_eq!(a.interval.owner, other, "seed {seed}: a span not settled changed owner"),
                }
            }
        }
        // The runs: one per settled entry with coast in the new base, the stored outline's or not.
        let shown: BTreeSet<Owner> = s.painted.outline.owners().collect();
        let in_base: BTreeSet<Owner> = base.outline.owners().collect();
        for (k, (entry, body)) in scene.entries.iter().zip(&scene.bodies).enumerate().take(len) {
            let e = entry.id();
            assert_eq!(runs.contains_key(&e), in_base.contains(&Owner::BaseRun(e)), "seed {seed}: entry {k}'s run");
            let Some(run) = runs.get(&e) else { continue };
            if !shown.contains(&Owner::BaseRun(e)) {
                hidden += 1;
            }
            let info = run.settled.as_ref().unwrap();
            assert_eq!(info.segments, body.rings().map(|r| r.points().len() as u64).sum::<u64>(), "seed {seed}");
            match &**entry {
                EntryContent::Ribbon(r) => {
                    assert_eq!((&run.brush, run.seed, &run.overrides, info.draw_scale), (&r.brush, r.seed, &r.overrides, Some(r.draw_scale)), "seed {seed}");
                    let c = run.channels.iter().find(|c| c.output == RunOutput::Roughness).unwrap();
                    let v = r.overrides.roughness.unwrap_or(1.0);
                    assert!(c.samples.iter().all(|&[_, x]| x == v), "seed {seed}: the roughness channel");
                    channels += 1;
                }
                EntryContent::Polygon(p) => assert_eq!((&run.brush, run.seed, info.draw_scale), (&p.brush, p.seed, None), "seed {seed}"),
            }
            // An address on the entry's coast is the same point of its run.
            let addr = fantasymapcraft_region::CoastAddress { owner: Owner::Entry(e), segment: 0, t: 0.5, stamp: fantasymapcraft_region::body_stamp(body) };
            assert_eq!(s.address(&addr), fantasymapcraft_region::CoastAddress { owner: Owner::BaseRun(e), ..addr });
        }
        // The rest of the stack is the entries above the prefix, unchanged.
        assert_eq!(s.painted.entries, scene.entries[len..], "seed {seed}");
    }
    assert!(renamed_spans > 100 && hidden > 0 && channels > 0, "{renamed_spans} spans renamed, {hidden} hidden runs, {channels} channels");
    eprintln!("E8 (b): {renamed_spans} spans renamed, {hidden} runs for hidden coast, {channels} roughness channels");
}

/// A stroke rougher than its brush keeps that once settled.
#[test]
fn a_settled_stroke_keeps_a_roughness_past_the_brushs_own() {
    let (long, across) = ([(0, 0), (300 * Q, 40 * Q), (600 * Q, 0)], [(300 * Q, -200 * Q), (300 * Q, 200 * Q)]);
    let strokes = [(&long[..], 3.5), (&across[..], 1.0)];
    let made = (1..).zip(strokes).map(|(k, (path, roughness))| ribbon_entry(id(k), path, Mode::Add, k, Some(roughness)).unwrap());
    let (entries, bodies) = made.unzip();
    let scene = Scene { entries, bodies };
    let (painted, checkpoints) = scene.painted().unwrap();
    let settled = settle_scene(&scene, &painted, 1, &checkpoints).unwrap().painted;
    let recipe = land();
    let style = |p: &Painted, owner| *edge_styles(p, recipes(&recipe)).unwrap().0.get(&owner).unwrap();
    let was = style(&painted, Owner::Entry(id(1)));
    assert!(was.amp > style(&painted, Owner::Entry(id(2))).amp);
    let run = settled.base.as_ref().unwrap().runs[0].id;
    assert_eq!(style(&settled, Owner::BaseRun(run)), was);
}

/// E8 (c): the derived edge after settling is within τ_settle of the edge before, at the finest
/// level of detail, with the same topology (rings, holes, nesting) and the same validation outcome
/// in every cell (its factors and counts).
#[test]
fn the_settled_edge_stays_within_its_tolerance_with_the_same_topology() {
    let (mut settles, mut worst, mut rough) = (0, 0.0f64, 0);
    for seed in 0..8u64 {
        let scene = Scene::random(seed + 200, 12, 150);
        let Ok((painted, checkpoints)) = scene.painted() else { continue };
        let len = 1 + Rng(seed + 7).below(scene.entries.len() - 1);
        let s = settle_scene(&scene, &painted, len, &checkpoints).unwrap();
        let (before, styles) = derived(&painted);
        let (after, styles_after) = derived(&s.painted);
        // Each run has its entry's edge.
        for (owner, style) in &styles {
            if let Owner::Entry(e) = owner
                && s.was_settled(*e)
                && let Some(run) = styles_after.get(&Owner::BaseRun(*e))
            {
                assert_eq!(run, style, "seed {seed}: run {e:?}'s edge");
                if style.amp > 0.0 {
                    rough += 1;
                }
            }
        }
        let (rb, ra) = (before.region_in(None), after.region_in(None));
        assert_eq!(topology(&rb), topology(&ra), "seed {seed}: the derived edge's topology changed");
        assert_eq!(before.factors(), after.factors(), "seed {seed}: the validation outcome per cell changed");
        assert_eq!(before.stats.outcome(), after.stats.outcome(), "seed {seed}: the derivation's counts changed");
        let d = boundary_distance(&rb, &ra);
        worst = worst.max(d);
        assert!(d <= tau(largest_amp(&styles)), "seed {seed}: the derived edge moved {d} quanta");
        settles += 1;
    }
    assert!(settles >= 6 && rough > 0, "{settles} settles, {rough} rough runs");
    eprintln!("E8 (c): {settles} settles, {rough} rough runs, the derived edge at most {worst} quanta from before");
}

/// The same edit on the settled object and on the object never settled: an append of `body`, a
/// deletion of the entry `k` above the base, or its replacement by `body`.
#[derive(Clone)]
enum Later {
    Append(Entry, MultiPolygon),
    Delete(usize),
    Reshape(usize, Entry, MultiPolygon),
}

/// `scene` over `base` with the outline `outline`, edited by `later`: the new scene and outline.
fn apply_later(scene: &Scene, base: &Outline, outline: &Outline, checkpoints: &mut Checkpoints, later: &Later) -> Result<(Scene, Outline), String> {
    let limits = Limits::default();
    let mut next = scene.clone();
    match later {
        Later::Append(entry, body) => {
            let o = stack_apply(outline, body, entry.mode(), entry.id(), &limits, &RegionBudget::default()).map_err(|e| format!("{e:?}"))?.outline;
            next.entries.push(entry.clone());
            next.bodies.push(body.clone());
            let ops = next.ops();
            if let Some(op) = ops.last() {
                checkpoints.appended(op, &o);
            }
            Ok((next, o))
        }
        Later::Delete(k) | Later::Reshape(k, ..) => {
            let ops = scene.ops();
            let edit = match later {
                Later::Reshape(_, e, body) => DeepEdit::Replace(StackOp::Body { body, mode: e.mode(), owner: e.id(), budget: RegionBudget::default() }),
                _ => DeepEdit::Delete,
            };
            let done = deep_edit(StackOps { base, ops: &ops }, *k, edit, outline, checkpoints, &limits, &mut go_on).map_err(|e| format!("{e:?}"))?;
            match later {
                Later::Reshape(k, e, body) => {
                    next.entries[*k] = e.clone();
                    next.bodies[*k] = body.clone();
                }
                _ => {
                    next.entries.remove(*k);
                    next.bodies.remove(*k);
                }
            }
            Ok((next, done.outline))
        }
    }
}

/// One object followed both ways: settled (its base, its scene above it) and never settled.
struct Both {
    settled_scene: Scene,
    settled: Painted,
    checkpoints: Checkpoints,
    gone: BTreeSet<ObjectId>,
    whole: Scene,
    whole_outline: Outline,
    whole_checkpoints: Checkpoints,
}

impl Both {
    fn new(scene: &Scene) -> Option<Self> {
        let (p, c) = scene.painted().ok()?;
        Some(Self {
            settled_scene: scene.clone(),
            settled: p.clone(),
            checkpoints: c.clone(),
            gone: BTreeSet::new(),
            whole: scene.clone(),
            whole_outline: p.outline,
            whole_checkpoints: c,
        })
    }

    fn settle(&mut self, len: usize) {
        let s = settle_scene(&self.settled_scene, &self.settled, len, &self.checkpoints).unwrap();
        assert!(s.refused.is_empty(), "a fold was refused: {:?}", s.refused);
        self.gone.extend(self.settled_scene.entries.iter().take(len).map(Entry::id));
        self.settled_scene = Scene { entries: self.settled_scene.entries[len..].to_vec(), bodies: self.settled_scene.bodies[len..].to_vec() };
        self.settled = s.painted;
        self.checkpoints = s.checkpoints;
    }

    /// Applies `later` (indices of the settled stack) both ways; `false` when either refused it.
    fn apply(&mut self, later: &Later) -> bool {
        let base = self.settled.base.as_ref().map_or_else(Outline::empty, |b| b.outline.clone());
        let offset = self.whole.entries.len() - self.settled_scene.entries.len();
        let whole_later = match later {
            Later::Append(..) => later.clone(),
            Later::Delete(k) => Later::Delete(k + offset),
            Later::Reshape(k, e, b) => Later::Reshape(k + offset, e.clone(), b.clone()),
        };
        let (Ok(s), Ok(w)) = (
            apply_later(&self.settled_scene, &base, &self.settled.outline, &mut self.checkpoints, later),
            apply_later(&self.whole, &Outline::empty(), &self.whole_outline, &mut self.whole_checkpoints, &whole_later),
        ) else {
            return false;
        };
        (self.settled_scene, self.settled.outline) = s;
        self.settled.entries = self.settled_scene.entries.clone();
        (self.whole, self.whole_outline) = w;
        true
    }

    /// Assert exact commutation between the settled and never-settled stacks.
    fn compare(&self, what: &str) {
        self.settled.validate(&Limits::default()).unwrap();
        assert_exact_commutation(what, &self.settled.outline, &renamed(&self.whole_outline, &self.gone))
    }
}

/// E8, afterwards (B.5 invariant 2): appends, deletions and reshapes of the entries above a settled
/// base give exactly the outline the same edits give without settling, after owner renaming.
#[test]
fn later_edits_commute_exactly_with_settling() {
    let mut edits = 0;
    for seed in 0..6u64 {
        let scene = Scene::random(seed + 300, 14, 150);
        let Some(mut both) = Both::new(&scene) else { continue };
        both.settle(8);
        let mut rng = Rng(seed + 3000);
        let mut next = 100;
        for step in 0..8 {
            let n = both.settled_scene.entries.len();
            let later = match rng.below(3) {
                0 => {
                    next += 1;
                    let (e, b) = rng.entry(id(next), 150);
                    Later::Append(e, b)
                }
                1 if n > 1 => Later::Delete(rng.below(n - 1)),
                _ if n > 1 => {
                    let k = rng.below(n - 1);
                    let (e, body) = rng.entry(both.settled_scene.entries[k].id(), 150);
                    Later::Reshape(k, e, body)
                }
                _ => continue,
            };
            if !both.apply(&later) {
                continue;
            }
            edits += 1;
            both.compare(&format!("seed {seed}, step {step}"));
        }
    }
    assert!(edits >= 30, "{edits} edits");
    eprintln!("B.5 invariant 2: {edits} later edits commute exactly with settling");
}

/// K3 (H11): over random stacks, settles at random depths (again and again), deletions, reshapes
/// and appends, the settled object always holds what the same edits give the stack never settled.
#[test]
fn settling_never_breaks_later_edits_on_random_stacks_settles_deletions_and_reshapes() {
    let (mut edits, mut settles) = (0, 0);
    for seed in 0..12u64 {
        let mut rng = Rng(seed + 9000);
        let depth = 6 + rng.below(10);
        let scene = Scene::random(seed + 400, depth, 120 + 40 * (seed as i64 % 3));
        let Some(mut both) = Both::new(&scene) else { continue };
        let mut next = 500;
        for step in 0..14 {
            let n = both.settled_scene.entries.len();
            let pick = rng.below(5);
            if pick == 0 && n > 2 {
                both.settle(1 + rng.below(n - 2));
                settles += 1;
                both.compare(&format!("seed {seed}, step {step}, settled"));
                continue;
            }
            let later = match pick {
                1 if n > 1 => Later::Delete(rng.below(n - 1)),
                2 | 3 if n > 1 => {
                    let k = rng.below(n - 1);
                    let (e, body) = rng.entry(both.settled_scene.entries[k].id(), 120);
                    Later::Reshape(k, e, body)
                }
                _ => {
                    next += 1;
                    let (e, b) = rng.entry(id(next), 120);
                    Later::Append(e, b)
                }
            };
            if !both.apply(&later) {
                continue;
            }
            edits += 1;
            both.compare(&format!("seed {seed}, step {step}"));
        }
    }
    assert!(edits >= 80 && settles >= 15, "{edits} edits, {settles} settles");
    eprintln!("K3: {settles} settles, {edits} later edits; every comparison commutes exactly");
}

/// B.5.3: a prefix whose settled coast is not where its own fold puts it (here the stored outline
/// was made with entry 3's square 24 quanta further right than the entry now holds: a sliver at the
/// scale of the quantum, as an outline stored by another version of the body code is) is refused,
/// reported, and the next smaller prefix settled.
#[test]
fn a_sliver_prefix_is_refused_and_a_smaller_one_settled() {
    let limits = Limits::default();
    let square = |x: i64, y: i64, w: i64| poly(&[(x, y), (x + w, y), (x + w, y + w), (x, y + w)]).unwrap();
    let shift = 24;
    let stored = [square(0, 0, 100 * Q), square(60 * Q, 60 * Q, 80 * Q), square(80 * Q + shift, -20 * Q, 50 * Q), square(400 * Q, 0, 50 * Q)];
    let mut bodies = stored.to_vec();
    bodies[2] = square(80 * Q, -20 * Q, 50 * Q);
    let entries: Vec<Entry> = bodies.iter().enumerate().map(|(i, b)| polygon_entry(id(i as u64 + 1), b.clone(), Mode::Add, i as u64).0).collect();
    let scene = Scene { entries, bodies };
    let mut outline = Outline::empty();
    for (i, b) in stored.iter().enumerate() {
        outline = stack_apply(&outline, b, Mode::Add, id(i as u64 + 1), &limits, &RegionBudget::default()).unwrap().outline;
    }
    let painted = Painted { base: None, entries: scene.entries.clone(), outline };
    let s = settle_scene(&scene, &painted, 3, &Checkpoints::new(&Outline::empty())).unwrap();
    assert_eq!(s.settled, 2, "the sliver prefix was settled: {:?}", s.refused);
    assert!(s.refused.iter().all(|r| r.len == 3) && s.refused.iter().any(|r| r.entry == id(3)), "{:?}", s.refused);
    assert!(s.refused.iter().all(|r| r.distance > fantasymapcraft_region::SLIVER_TOLERANCE), "{:?}", s.refused);
    assert_eq!(vertex_hash(&s.painted.outline), vertex_hash(&painted.outline));
    s.painted.validate(&limits).unwrap();
    // The same stack stored as its fold settles all three.
    let (fold, checkpoints) = scene.painted().unwrap();
    let whole = settle_scene(&scene, &fold, 3, &checkpoints).unwrap();
    assert!(whole.settled == 3 && whole.refused.is_empty(), "{:?}", whole.refused);
    // A stack whose every candidate is refused settles nothing, and says so.
    let only = Scene { entries: scene.entries[2..3].to_vec(), bodies: scene.bodies[2..3].to_vec() };
    let lone = Painted { base: None, entries: only.entries.clone(), outline: Outline::empty() };
    let lone = Painted { outline: stack_apply(&lone.outline, &stored[2], Mode::Add, id(3), &limits, &RegionBudget::default()).unwrap().outline, ..lone };
    let refused = settle_scene(&only, &lone, 1, &Checkpoints::new(&Outline::empty()));
    assert!(matches!(&refused, Err(SettleError::Refused(r)) if !r.is_empty()), "{refused:?}");
}

/// The length of the coast `owner` owns in `outline`, in quanta.
fn owned_length(outline: &Outline, owner: Owner) -> f64 {
    let mut total = 0.0;
    for ring in outline.rings() {
        for (_, b, spans) in ring.edge_spans() {
            for (i, s) in spans.iter().enumerate() {
                if s.interval.owner == owner {
                    let end = spans.get(i + 1).map_or(b, |n| n.from);
                    total += segment_distance([s.from.x as f64, s.from.y as f64], end, end);
                }
            }
        }
    }
    total
}

/// E8, afterwards: deleting a later stroke that covered coast now settled uncovers that coast as
/// the stroke under it drew it, rough, its run's edge the stroke's own: the derived edge equals the
/// same deletion's without settling, within τ_settle, and stands off the stored outline there.
#[test]
fn deleting_a_later_stroke_uncovers_base_coast_with_its_character() {
    let mut uncovered_rough = 0;
    for (k, lift) in [(0u64, 40i64), (1, 25), (2, 55)] {
        let Some((e1, b1)) = ribbon_entry(id(1), &[(-200 * Q, 0), (0, 30 * Q), (200 * Q, 0)], Mode::Add, 5 + 4 * k, None) else { panic!() };
        let Some((e2, b2)) = ribbon_entry(id(2), &[(-60 * Q, lift * Q), (0, (lift + 10) * Q), (60 * Q, lift * Q)], Mode::Add, 9 + 4 * k, Some(0.6)) else {
            panic!()
        };
        let Some((e3, b3)) = ribbon_entry(id(3), &[(150 * Q, -80 * Q), (250 * Q, -60 * Q)], Mode::Add, 13 + 4 * k, None) else { panic!() };
        let scene = Scene { entries: vec![e1, e2, e3], bodies: vec![b1, b2, b3] };
        let mut both = Both::new(&scene).unwrap();
        both.settle(1);
        let run = Owner::BaseRun(id(1));
        let shown = owned_length(&both.settled.outline, run);
        assert!(both.apply(&Later::Delete(0)), "the deletion was refused");
        // The deletion uncovered coast of the run that the stroke had hidden.
        assert!(owned_length(&both.settled.outline, run) > shown + 10.0 * Q as f64, "case {k}: no coast uncovered");
        both.compare("after the deletion");
        let after = both.settled.clone();
        let whole = Painted { base: None, entries: both.whole.entries.clone(), outline: both.whole_outline.clone() };
        let (d_settled, styles) = derived(&after);
        let (d_whole, _) = derived(&whole);
        // The run's edge is the stroke's: the same rough edge as never settled.
        let amp = styles.get(&run).map_or(0.0, EdgeStyle::limited_amp);
        assert!(amp > 0.0, "the run is smooth");
        let d = boundary_distance(&d_settled.region_in(None), &d_whole.region_in(None));
        assert!(d <= tau(largest_amp(&styles)), "case {k}: the uncovered coast is {d} quanta from its look never settled");
        // And it has character: the derived edge stands off the stored outline along the run.
        let off = one_way(&after.outline.to_region(), &d_settled.region_in(None));
        if off > amp / 4.0 {
            uncovered_rough += 1;
        }
    }
    assert!(uncovered_rough >= 2, "{uncovered_rough} of 3 uncovered coasts rough");
}

/// A region with every edge owned by `owner`, edge `i` of the rings in order naming segment `i`.
fn owned_outline(region: MultiPolygon, owner: Owner) -> Outline {
    let mut k = 0u32;
    let spans = region
        .rings()
        .map(|r| {
            r.points()
                .iter()
                .map(|&from| {
                    k += 1;
                    fantasymapcraft_brush_model::OwnerSpan {
                        from,
                        interval: fantasymapcraft_brush_model::OwnerInterval { owner, segment: k - 1, t: [0.0, 1.0] },
                    }
                })
                .collect()
        })
        .collect();
    Outline::new(region, spans).unwrap()
}

/// Review round 1 (P2): a run an earlier base held, made otherwise than by settling, names the
/// edges of that base's outline. Settled over by a removal that leaves the new base fewer edges
/// than the segment it names, it keeps that source's bound, and the object reads back.
#[test]
fn a_legacy_base_run_keeps_its_source_bound_across_a_settle() {
    let limits = Limits::default();
    let w = 100 * Q;
    let square = poly(&[(0, 0), (w, 0), (w, w), (0, w)]).unwrap();
    let legacy = id(50);
    let base_outline = owned_outline(square, Owner::BaseRun(legacy));
    let brush = BrushRef { id: fantasymapcraft_brush_model::BrushId::new("land.fill").unwrap(), version: 1 };
    let run = fantasymapcraft_brush_model::BaseRun::new(fantasymapcraft_brush_model::BaseRunContent {
        id: legacy,
        brush,
        seed: Seed(1),
        overrides: Overrides::default(),
        channels: Vec::new(),
        settled: None,
    })
    .unwrap();
    let base = fantasymapcraft_brush_model::Base { outline: base_outline.clone(), runs: vec![run] };
    // The removal takes everything above the diagonal x + y = w: a triangle of three edges is left,
    // its left edge still the square's fourth (segment 3).
    let cut = poly(&[(w + 10 * Q, -10 * Q), (w + 10 * Q, w + 10 * Q), (-10 * Q, w + 10 * Q)]).unwrap();
    let (entry, body) = polygon_entry(id(1), cut, Mode::Remove, 2);
    let scene = Scene { entries: vec![entry], bodies: vec![body] };
    let (painted, checkpoints) = scene.painted_over(Some(base)).unwrap();
    painted.validate(&limits).unwrap();
    assert!(painted.outline.rings().flat_map(|r| r.spans().copied().collect::<Vec<_>>()).any(|s| s.interval.segment == 3));
    let s = settle_scene(&scene, &painted, 1, &checkpoints).unwrap();
    s.painted.validate(&limits).unwrap();
    let new_base = s.painted.base.as_ref().unwrap();
    assert!(new_base.outline.vertex_count() < 4, "the new base has {} edges", new_base.outline.vertex_count());
    let carried = new_base.runs.iter().find(|r| r.id == legacy).expect("the legacy run is carried");
    assert!(carried.settled.as_ref().is_some_and(|r| r.segments >= 4 && r.draw_scale.is_none()), "{:?}", carried.settled);
    assert_eq!(vertex_hash(&s.painted.outline), vertex_hash(&painted.outline));
}

/// A square of side 1,000 units whose bottom edge `m` thin teeth of one removal cut into `m + 1`
/// pieces of one source segment, the whole stack settled: what the settle-time check read.
fn fragmented(m: i64, progress: &mut dyn FnMut(Progress) -> Flow) -> Result<Settled, SettleError> {
    let limits = Limits::default();
    let w = 1000 * Q;
    let square = poly(&[(0, 0), (w, 0), (w, w), (0, w)]).unwrap();
    let pitch = w / (m + 1);
    let teeth: Vec<Vec<GridPoint>> = (1..=m)
        .map(|k| {
            let x = k * pitch;
            [(x, -Q), (x + pitch / 4, -Q), (x + pitch / 4, Q), (x, Q)].iter().map(|&(x, y)| GridPoint::new(x, y)).collect()
        })
        .collect();
    let comb = MultiPolygon::from_loops(&teeth, &limits, &BooleanBudget::default()).unwrap();
    let a = polygon_entry(id(1), square, Mode::Add, 1);
    let b = polygon_entry(id(2), comb, Mode::Remove, 2);
    let scene = Scene { entries: vec![a.0, b.0], bodies: vec![a.1, b.1] };
    let (painted, checkpoints) = scene.painted().unwrap();
    let recipe = land();
    settle(&painted, &scene.ops(), 2, &checkpoints, recipes(&recipe), &limits, progress)
}

/// Review round 1 (P2): the settle-time check reads near-linearly in the settled coast, also where
/// one source segment is cut into many pieces (each found by a search along the segment, not by
/// reading all its pieces): its count per piece grows by at most a logarithm.
#[test]
fn the_settle_time_check_reads_near_linearly_in_a_fragmented_source() {
    let per_piece = |m: i64| {
        let s = fragmented(m, &mut go_on).unwrap();
        assert!(s.settled == 2 && s.refused.is_empty(), "{:?}", s.refused);
        let pieces: usize = s.painted.outline.rings().map(|r| r.spans().count()).sum();
        (s.checked as f64 / pieces as f64, pieces)
    };
    let (small, few) = per_piece(16);
    let (large, many) = per_piece(512);
    assert!(many > 30 * few, "{few} and {many} pieces");
    assert!(large <= 2.0 * small, "per piece: {small} reads at {few} pieces, {large} at {many}");
    eprintln!("settle-time check: {small:.1} reads per piece at {few} pieces, {large:.1} at {many}");
}

/// Review round 1 (P2): settling can be cancelled at every call of its progress, in the fold,
/// between candidates and inside the settle-time check, and a cancelled settle gives nothing.
#[test]
fn settling_is_cancelled_at_any_step_of_the_fold_and_the_check() {
    let mut calls = 0;
    let mut count = |_: Progress| {
        calls += 1;
        Flow::Continue
    };
    let done = fragmented(512, &mut count).unwrap();
    assert!(calls > done.work.steps + 2, "{calls} calls for {} fold steps: the check asked too", done.work.steps);
    for stop in 1..=calls {
        let mut k = 0;
        let mut cancel = |_: Progress| {
            k += 1;
            if k == stop { Flow::Cancel } else { Flow::Continue }
        };
        let r = fragmented(512, &mut cancel);
        assert!(matches!(r, Err(SettleError::Replay(fantasymapcraft_region::ReplayError::Cancelled { .. }))), "cancelled at call {stop}: {r:?}");
    }
}

/// Verify round (P2): a large settled coast that a later entry covers entirely leaves the check
/// nothing to look up in the stored outline, but indexing it is work: settling asks `progress` while
/// it reads the base's pieces, sorts and indexes them, and once the index is built, so a cancel at
/// any of those calls gives `Cancelled`.
#[test]
fn settling_is_cancelled_while_the_check_indexes_a_covered_coast() {
    use fantasymapcraft_base::canon::canon_sin_cos;
    let limits = Limits::default();
    let n = 6000;
    let ring: Vec<GridPoint> = (0..n)
        .map(|i| {
            let (sin, cos) = canon_sin_cos(i as f64 / n as f64);
            GridPoint::new((200.0 * Q as f64 * cos).round_ties_even() as i64, (200.0 * Q as f64 * sin).round_ties_even() as i64)
        })
        .collect();
    let disc = MultiPolygon::from_loops(&[ring], &limits, &BooleanBudget::default()).unwrap();
    let cover = poly(&[(-300 * Q, -300 * Q), (300 * Q, -300 * Q), (300 * Q, 300 * Q), (-300 * Q, 300 * Q)]).unwrap();
    let a = polygon_entry(id(1), disc, Mode::Add, 1);
    let b = polygon_entry(id(2), cover, Mode::Add, 2);
    let scene = Scene { entries: vec![a.0, b.0], bodies: vec![a.1, b.1] };
    let (painted, checkpoints) = scene.painted().unwrap();
    assert!(!painted.outline.owners().any(|o| o == Owner::Entry(id(1))), "the disc is covered");
    let recipe = land();
    let run = |progress: &mut dyn FnMut(Progress) -> Flow| settle(&painted, &scene.ops(), 1, &checkpoints, recipes(&recipe), &limits, progress);
    let mut calls = 0;
    let done = run(&mut |_| {
        calls += 1;
        Flow::Continue
    })
    .unwrap();
    assert!(done.settled == 1 && done.work.steps == 0, "the fold started from the checkpoint at 1: {:?}", done.work);
    // One call between candidates, the rest while the check read, sorted and indexed the disc.
    assert!(calls >= 6, "{calls} calls while indexing a coast of {n} pieces");
    for stop in 1..=calls {
        let mut k = 0;
        let r = run(&mut |_| {
            k += 1;
            if k == stop { Flow::Cancel } else { Flow::Continue }
        });
        assert!(matches!(r, Err(SettleError::Replay(fantasymapcraft_region::ReplayError::Cancelled { .. }))), "cancelled at call {stop}: {r:?}");
    }
}

// Shore tips (R5 CO2a a3) -------------------------------------------------------------------------

/// A tipped fill of the long coast (Rocky on its first three segments, Beach on the rest), a
/// Land-rough stroke across its top and one across its bottom, folded, with its checkpoints.
fn tipped_scene() -> (Scene, Painted, Checkpoints) {
    use crate::character::{long_coast, rocky_then_beach, tipped_stack};
    let body = long_coast();
    let fill = tipped_stack(id(1), &body, Some(rocky_then_beach())).entries[0].clone();
    let (top, top_body) = ribbon_entry(id(2), &[(1000 * Q, 550 * Q), (1100 * Q, 700 * Q), (1250 * Q, 760 * Q)], Mode::Add, 4, None).unwrap();
    let (low, low_body) = ribbon_entry(id(3), &[(2300 * Q, 40 * Q), (2450 * Q, -80 * Q), (2600 * Q, -90 * Q)], Mode::Add, 5, None).unwrap();
    let scene = Scene { entries: vec![fill, top, low], bodies: vec![body, top_body, low_body] };
    let (painted, checkpoints) = scene.painted().unwrap();
    (scene, painted, checkpoints)
}

/// `n` more entries of `scene` settled over `painted`, every fold taken.
fn settle_tipped(scene: &Scene, painted: &Painted, n: usize, checkpoints: &Checkpoints) -> Settled {
    let shores = crate::character::Shores::new();
    let s = settle(painted, &scene.ops(), n, checkpoints, |b| shores.recipe(b), &Limits::default(), &mut go_on).unwrap();
    assert_eq!((s.settled, s.refused.len()), (n, 0), "every fold taken: {:?}", s.refused);
    s
}

/// The style at each of the fill's six segments, under `owner`, as `edge_styles` gives it.
fn segment_styles(p: &Painted, owner: Owner) -> Vec<EdgeStyle> {
    let shores = crate::character::Shores::new();
    let (styles, _) = edge_styles(p, |b| shores.recipe(b)).unwrap();
    (0..6).map(|seg| *styles.at(&owner, seg).unwrap()).collect()
}

/// R5 CO2a: a tipped fill settles into one run, under its id, that carries its tip table (no new
/// ids; its spans keep their segment numbers), so every segment keeps its tip: the style at each
/// of its segments is the fill's there (Rocky on the first half, Beach on the rest), and the edge
/// drawn from the settled stack is the one drawn before settling.
#[test]
fn a_settled_tipped_entry_keeps_each_segments_tip() {
    let shores = crate::character::Shores::new();
    let (scene, painted, checkpoints) = tipped_scene();
    let s = settle_tipped(&scene, &painted, 1, &checkpoints);
    let base = s.painted.base.as_ref().unwrap();
    assert_eq!(base.runs.iter().map(|r| r.id).collect::<Vec<_>>(), [id(1)], "one run, under the fill's id");
    assert_eq!(base.runs[0].settled.as_ref().and_then(|r| r.tips.clone()), Some(crate::character::rocky_then_beach()), "the run keeps the table");
    let (before, after) = (segment_styles(&painted, Owner::Entry(id(1))), segment_styles(&s.painted, Owner::BaseRun(id(1))));
    assert_eq!(after, before, "each segment keeps its tip");
    assert!(before[0] != before[3] && before[0].amp > 0.0 && before[3].amp > 0.0, "Rocky on one half, Beach on the other: {before:?}");
    let (d_before, d_after) = (crate::character::derived_with(&painted, &shores), crate::character::derived_with(&s.painted, &shores));
    assert_eq!(d_after.region_in(None), d_before.region_in(None), "the settled edge is the edge before");
}

/// R5 CO2a: a later settle over a base keeps an earlier run as it was, tips and all: settling the
/// strokes above the tipped run, once and then again, leaves its table, every segment's style and
/// the drawn edge as they were before any settle.
#[test]
fn settling_twice_keeps_the_tips() {
    let shores = crate::character::Shores::new();
    let (scene, painted, checkpoints) = tipped_scene();
    let once = settle_tipped(&scene, &painted, 1, &checkpoints);
    let rest = Scene { entries: scene.entries[1..].to_vec(), bodies: scene.bodies[1..].to_vec() };
    let twice = settle_tipped(&rest, &once.painted, 1, &once.checkpoints);
    let last = Scene { entries: rest.entries[1..].to_vec(), bodies: rest.bodies[1..].to_vec() };
    let thrice = settle_tipped(&last, &twice.painted, 1, &twice.checkpoints);
    let original = segment_styles(&painted, Owner::Entry(id(1)));
    let drawn = crate::character::derived_with(&painted, &shores).region_in(None);
    for (k, s) in [&twice, &thrice].into_iter().enumerate() {
        let base = s.painted.base.as_ref().unwrap();
        let run = base.runs.iter().find(|r| r.id == id(1)).unwrap();
        assert_eq!(run.settled.as_ref().and_then(|r| r.tips.clone()), Some(crate::character::rocky_then_beach()), "settle {}: the table", k + 2);
        assert_eq!(segment_styles(&s.painted, Owner::BaseRun(id(1))), original, "settle {}: each segment's tip", k + 2);
        assert_eq!(crate::character::derived_with(&s.painted, &shores).region_in(None), drawn, "settle {}: the edge", k + 2);
    }
}
