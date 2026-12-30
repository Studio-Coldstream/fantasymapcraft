//! `land.outline` and `land.outline_preview`: outline to land (D64, E2.2). A rough closed outline,
//! sketched by hand or sent by an agent, becomes a landmass with a natural coast (`worldgen`'s
//! coast synthesiser: long beach arcs, jagged rocky runs, inlets at river mouths), stored as
//! ordinary land, the same way as generated land ([`crate::world`]): one polygon entry in a new
//! region or on top of an existing one, with a generation record (its recipe, seed and shore
//! settings; the sketch itself is not recorded). The brush and the eraser edit it like any land.
//!
//! One closed sketch gives one region; the same sketch, settings and seed give the same land.
//! The preview and its stamp work as `world.preview`'s ([`crate::preview`]).
//!
//! **Shore tips** (R5 CO2a a4, D193). The entry's edge is drawn with a tip per stretch
//! ([`tips`]): beach stretches with `land-beach` and rocky ones with `land-rocky`, the built-in
//! `shores` pack's (version 1), unless `shores` names others. A tip named in `shores` that no
//! loaded pack resolves (missing, or defined differently by two packs) is refused before any
//! work; the default tips not loaded leave the land smooth, said. Land past
//! [`MAX_TIPPED_VERTICES`] is stored smooth, said: "Coast too long for shore tips; drawn smooth."
//! (the edge's own budget, which draws a plain edge and says so, stays the fallback below it).
//! The record gains the tips: its `tips` parameter is the stored table's runs (0 when smooth) and
//! its packs are those the tips were taken from; a preview's stamp reads those packs too.
//! `world.generate` stages through the same path ([`crate::world::stage`]) but its land has no
//! beach or rocky stretches, so it stays smooth.

use fantasymapcraft_base::units::Mu;
use fantasymapcraft_base::{Explain, Limits, Message, Seed};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Tips};
use fantasymapcraft_doc::{CoreKind, Map, PackRef, RefId};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::tools::brush::BrushParam;
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_geom::{GridPoint, MultiPolygon};
use fantasymapcraft_pack::{BrushRefusal, Pack, resolve_brush_source};
use fantasymapcraft_worldgen::outline::{MAX_SKETCH_POINTS, OutlineParams};
use fantasymapcraft_worldgen::{Coast, OUTLINE_RECIPE, Shore, outline_to_land, ragged_lake};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::line::{Point, failed, grid, lit, target_layer};
use crate::preview::{self, Basis, Stamp};
use crate::symbol::LineColours;
use crate::world::{Made, Target, bad_params, check_target, deps, land_json, stage, target};

pub mod tips;

/// Sketches of up to 4,096 points and their mouths, written out.
const LIMITS: ParamLimits = ParamLimits { max_bytes: 512 << 10, max_depth: 8 };

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "land.outline",
        title: "Outline to land",
        summary: "Turns a rough closed outline into a landmass with a natural coast (beach arcs, rocky runs, inlets at river mouths) within a band of it, as ordinary land with a record of how it was made; with `lake`, into a lake on the land instead, in a colour of its own if given, its bank smooth or as ragged as `rockiness` says. With a stamp from land.outline_preview, commits exactly that preview.",
        beginner: "Sketch a rough shape and get a coastline, or a lake.",
        area: Area::Land,
        modes: ModeSet::WORLD,
        effects: Effects::EDITS,
        params: Params::of::<OutlineLand>(),
        limits: LIMITS,
        status: Status::Ready,
        deps: outline_deps,
        run: outline,
    },
    ToolSpec {
        id: "land.outline_preview",
        title: "Preview outline to land",
        summary: "Preview land-outline without changing the map. Use the same outline settings, but no stamp. The result contains a resolved seed and stamp; pass that stamp and the same outline settings to land-outline to keep it. Omit `geometry` from that call. Set `geometry: true` to return the resulting rings. This tool returns no image.",
        beginner: "See the coast an outline makes before keeping it.",
        area: Area::Land,
        modes: ModeSet::WORLD,
        effects: Effects::READ_ONLY,
        params: Params::of::<PreviewOutline>(),
        limits: LIMITS,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: outline_preview,
    },
];

/// The shore settings when none are given.
const BAND: f64 = 12.0;
const ROCKINESS: f64 = 0.4;
const DETAIL: u32 = 4;
const INLETS: u32 = 1;

/// The beach stretches' tip and the rocky stretches', when `shores` names none: the built-in
/// `shores` pack's (`engine::looks::shores_pack`), at [`TIP_VERSION`].
pub const BEACH_TIP: &str = "land-beach";
pub const ROCKY_TIP: &str = "land-rocky";
pub const TIP_VERSION: u32 = 1;

/// The most vertices land made from an outline is given shore tips at: past it, the land is
/// stored smooth and the command says so (the guard of CO2 plan §2.4, finding 7).
///
/// **Per command.** It counts the land one command makes, not the map's coast: many tipped
/// islands, each under it, add up in the look of the object they share (and a map's other land
/// objects are looked at too), so a map can hold far more tipped coast than this. What bounds
/// that is the edge's own budget (a plain edge, said), as for painted land.
///
/// **Measured** (`engine`'s `examples/p1b_budgets.rs --parts tips`, release, 2fe9f4cf, a Ryzen 9
/// 5900X): the look job (a fresh look's derivation, on the development look) of
/// `testkit::land::LARGE`, untipped and with each tile's edge tipped (`testkit::land::Tipping`),
/// p50 of 3:
///
/// | vertices | untipped | Beach | Rocky | Beach and Rocky in turn |
/// |---|---|---|---|---|
/// | 7,370 | 110 ms | 128 ms | 422 ms | 267 ms |
/// | 15,952 | 250 ms | 294 ms | 1,002 ms | 645 ms |
/// | 31,290 | 528 ms | 620 ms | 2,080 ms | 1,318 ms |
/// | 63,696 | 1,149 ms | 1,348 ms | refused after 1,680 ms | refused after 1,272 ms |
///
/// A tipped look grows with the coast as the untipped one does, about 1.2 times it with Beach
/// throughout, 2.6 times with runs in turn and 4 times all Rocky (rockiness 1); at 63,696 the
/// rocky variants pass the edge's boolean budget and draw plain. At 16,384 vertices the worst
/// case (all Rocky) is about a second on this machine, the time an untipped coast of about 64k
/// takes today and less than the look after each stroke on a painted 60k coast (1.3 to 1.8 s with
/// any land brush, `--parts budgets`); past it the look would be slower than any untipped one up
/// to that size, so the guard is set there. Below it the edge's own budget (a plain edge, said)
/// stays the fallback.
pub const MAX_TIPPED_VERTICES: usize = 16_384;

/// `land.outline`'s parameters.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OutlineLand {
    /// The outline: a closed polyline of 3 to 4,096 points `[x, y]` in map units.
    pub sketch: Vec<Point>,
    /// How far the coast may stray from the outline, 0.25 to 10,000 map units; 12 when left out.
    #[serde(default)]
    pub band: Option<f64>,
    /// The share of the coast that is rocky rather than beach, 0 to 1; 0.4 when left out. For a lake, how
    /// ragged its bank is, the corners of the outline rounded and moved too; 0, smooth, when left out.
    #[serde(default)]
    pub rockiness: Option<f64>,
    /// Points per band along the coast and the finest rocky detail, 1 to 8; 4 when left out.
    #[serde(default)]
    pub detail: Option<u32>,
    /// Inlets to open at seeded bays, 0 to 16; 1 when left out.
    #[serde(default)]
    pub inlets: Option<u32>,
    /// River mouths `[x, y]` in map units, at most 64, each within two bands of the outline: an
    /// inlet opens on the coast nearest each.
    #[serde(default)]
    pub mouths: Vec<Point>,
    /// Other shore tips: the brush the beach stretches' edge is drawn with, the rocky ones', or
    /// both; `land-beach` and `land-rocky` (version 1) when left out. A tip no loaded pack has is
    /// refused.
    #[serde(default)]
    pub shores: Option<ShoreTips>,
    /// Makes a lake of the outline: water lying on the land, an object of its own in the Water layer, which `layer` then
    /// means. Its bank has no beaches, rocks, shore tips or inlets; `rockiness` makes it ragged. A river whose end lies in it runs into it.
    #[serde(default)]
    pub lake: bool,
    /// The lake's own colours by role, `#rrggbb`: `{"sea": "#7f9aa8"}`. The look's sea when left out; only with `lake`.
    #[serde(default)]
    pub colours: LineColours,
    /// The seed; the stamp's when a stamp is given, else derived from the transaction.
    #[serde(default)]
    pub seed: Option<u64>,
    /// A land region to add the land to; a new region when left out.
    #[serde(default)]
    pub into: Option<u64>,
    /// The user layer of the land layer a new region goes into; the current one when left out.
    #[serde(default)]
    pub layer: Option<u64>,
    /// The stamp from land.outline_preview with these parameters, unchanged: commit exactly that preview, or
    /// be refused with `base_changed` if what it read changed.
    #[serde(default)]
    pub stamp: Option<Stamp>,
}

/// `land.outline_preview`'s parameters: land.outline's, without a stamp.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreviewOutline {
    /// The outline: a closed polyline of 3 to 4,096 points `[x, y]` in map units.
    pub sketch: Vec<Point>,
    /// How far the coast may stray from the outline, 0.25 to 10,000 map units; 12 when left out.
    #[serde(default)]
    pub band: Option<f64>,
    /// The share of the coast that is rocky rather than beach, 0 to 1; 0.4 when left out. For a lake, how
    /// ragged its bank is, the corners of the outline rounded and moved too; 0, smooth, when left out.
    #[serde(default)]
    pub rockiness: Option<f64>,
    /// Points per band along the coast and the finest rocky detail, 1 to 8; 4 when left out.
    #[serde(default)]
    pub detail: Option<u32>,
    /// Inlets to open at seeded bays, 0 to 16; 1 when left out.
    #[serde(default)]
    pub inlets: Option<u32>,
    /// River mouths `[x, y]` in map units, at most 64, each within two bands of the outline: an
    /// inlet opens on the coast nearest each.
    #[serde(default)]
    pub mouths: Vec<Point>,
    /// Other shore tips: the brush the beach stretches' edge is drawn with, the rocky ones', or
    /// both; `land-beach` and `land-rocky` (version 1) when left out. A tip no loaded pack has is
    /// refused.
    #[serde(default)]
    pub shores: Option<ShoreTips>,
    /// A lake rather than land, as land.outline makes one.
    #[serde(default)]
    pub lake: bool,
    /// The seed; derived from the map's seed and these parameters when left out.
    #[serde(default)]
    pub seed: Option<u64>,
    /// A land region to add the land to; a new region when left out.
    #[serde(default)]
    pub into: Option<u64>,
    /// The user layer of the land layer a new region goes into; the current one when left out.
    #[serde(default)]
    pub layer: Option<u64>,
    /// Also return the land's rings in map units.
    #[serde(default)]
    pub geometry: bool,
}

/// Shore tips other than the defaults: a brush, as a pack names it, for the beach stretches, the
/// rocky ones, or both.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShoreTips {
    /// The beach stretches' tip; `land-beach` version 1 when left out.
    #[serde(default)]
    pub beach: Option<BrushParam>,
    /// The rocky stretches' tip; `land-rocky` version 1 when left out.
    #[serde(default)]
    pub rocky: Option<BrushParam>,
}

/// A tip as the request names it: its id and version; `None` for the default.
type TipChoice = Option<(String, u32)>;

/// The resolved request.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct Request {
    sketch: Vec<Point>,
    band: f64,
    rockiness: f64,
    detail: u32,
    inlets: u32,
    mouths: Vec<Point>,
    into: Option<u64>,
    layer: Option<u64>,
    /// Left out of the digest of a request for land, which is as it was.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    lake: bool,
    /// Left out of the request's digest when both are the defaults, so stamps of requests without
    /// `shores` are as they were.
    #[serde(skip_serializing_if = "Option::is_none")]
    shores: Option<(TipChoice, TipChoice)>,
}

macro_rules! request_of {
    ($p:expr) => {
        Request {
            sketch: $p.sketch.clone(),
            band: $p.band.unwrap_or(BAND),
            rockiness: $p.rockiness.unwrap_or(if $p.lake { 0.0 } else { ROCKINESS }),
            detail: $p.detail.unwrap_or(DETAIL),
            inlets: $p.inlets.unwrap_or(if $p.lake { 0 } else { INLETS }),
            mouths: $p.mouths.clone(),
            into: $p.into,
            layer: $p.layer,
            lake: $p.lake,
            shores: $p.shores.as_ref().map(|s: &ShoreTips| (choice(&s.beach), choice(&s.rocky))).filter(|c| *c != (None, None)),
        }
    };
}

fn choice(b: &Option<BrushParam>) -> TipChoice {
    b.as_ref().map(|b| (b.id.clone(), b.version))
}

impl Request {
    fn params(&self, mouths: Vec<GridPoint>) -> OutlineParams {
        OutlineParams { band: Mu(self.band), rockiness: self.rockiness, detail: self.detail, inlets: self.inlets, mouths }
    }

    /// Refuses a sketch or settings out of bounds before any work, by `worldgen`'s own bounds.
    fn check(&self) -> Result<(), ToolError> {
        if !(3..=MAX_SKETCH_POINTS).contains(&self.sketch.len()) {
            return Err(fantasymapcraft_engine::invalid!("sketch", "must have 3 to 4096 points"));
        }
        if self.sketch.iter().chain(&self.mouths).flatten().any(|v| !v.is_finite()) {
            return Err(fantasymapcraft_engine::invalid!("sketch", "and `mouths` must have finite coordinates"));
        }
        // The mouths' count is checked here, their place on the map's grid at run.
        let counted = vec![GridPoint::new(0, 0); self.mouths.len()];
        self.params(counted).check(&Limits::default()).map_err(|e| bad_params(&e))?;
        let (beach, rocky) = self.shores.clone().unwrap_or_default();
        for (name, tip) in [("shores.beach", beach), ("shores.rocky", rocky)] {
            if let Some((id, _)) = tip {
                BrushId::new(id).map_err(|_| fantasymapcraft_engine::invalid!(name, "is not a brush id"))?;
            }
        }
        if self.lake && (self.into.is_some() || self.shores.is_some() || !self.mouths.is_empty() || self.inlets > 0) {
            return Err(fantasymapcraft_engine::invalid!(
                "lake",
                "takes no `into`, `shores`, `mouths` or `inlets`: it is a new area whose bank only `rockiness` makes ragged"
            ));
        }
        check_target(self.into, self.layer, false)
    }

    /// The beach and rocky tips asked for, defaults filled in.
    fn tips(&self) -> Result<(BrushRef, BrushRef), ToolError> {
        let (beach, rocky) = self.shores.clone().unwrap_or_default();
        let named = |tip: TipChoice, default: &str| -> Result<BrushRef, ToolError> {
            let (id, version) = tip.unwrap_or_else(|| (default.to_owned(), TIP_VERSION));
            Ok(BrushRef { id: BrushId::new(id).map_err(|e| failed(&e))?, version })
        };
        Ok((named(beach, BEACH_TIP)?, named(rocky, ROCKY_TIP)?))
    }
}

/// The tips a request draws its land with, as the map and the loaded packs resolve them.
struct Chosen {
    /// The beach and rocky tips, when both resolved.
    tips: Option<(BrushRef, BrushRef)>,
    /// The packs they were taken from, by id.
    packs: Vec<PackRef>,
    /// Why the land is smooth though tips were asked for, if it is.
    smooth: Vec<Message>,
}

impl Chosen {
    /// The packs' content hashes, which a preview's stamp reads.
    fn hashes(&self) -> Vec<[u8; 32]> {
        self.packs.iter().map(|p| p.content_hash).collect()
    }
}

/// Resolves `r`'s tips on `map` among `loaded` (`pack::resolve_brush`, the map's pins first). A
/// tip `shores` names that does not resolve is refused, before any work; a default tip that
/// does not resolve leaves the land smooth, said, and says that a tip `shores` chose is not drawn
/// either. Two tips from two builds of one pack (one id, another version or content) are refused:
/// a record names each pack once.
fn choose(map: &Map, loaded: &[std::sync::Arc<Pack>], r: &Request) -> Result<Chosen, ToolError> {
    if r.lake {
        return Ok(Chosen { tips: None, packs: Vec::new(), smooth: Vec::new() });
    }
    let (beach, rocky) = r.tips()?;
    let (asked_beach, asked_rocky) = r.shores.clone().map_or((false, false), |(b, k)| (b.is_some(), k.is_some()));
    let pinned = fantasymapcraft_derive::pinned_packs(map);
    let mut packs: Vec<PackRef> = Vec::new();
    let mut missing = None;
    for (tip, asked) in [(&beach, asked_beach), (&rocky, asked_rocky)] {
        match resolve_brush_source(&pinned, loaded, tip) {
            Ok((_, pack)) => {
                let m = pack.manifest();
                if fantasymapcraft_engine::looks::left_behind(map, m.id.as_str()) {
                    return Err(fantasymapcraft_engine::looks::brush_left_behind(map, loaded, tip.id.as_str()));
                }
                let key = PackRef { id: RefId::new(m.id.as_str()).map_err(|e| failed(&e))?, version: m.version, content_hash: pack.content_hash(), name: None };
                match packs.iter().find(|p| p.id == key.id) {
                    Some(p) if *p == key => {}
                    Some(_) => {
                        return Err(ToolError::Failed(
                            Message::new("The beach and rocky tips come from two builds of the package {pack}: choose both from one.")
                                .with("pack", lit(m.id.as_str())),
                        ));
                    }
                    None => packs.push(key),
                }
            }
            Err(why) if asked => return Err(ToolError::Failed(refused_tip(&why))),
            Err(why) => missing = missing.or(Some(why)),
        }
    }
    if let Some(why) = missing {
        let mut smooth = vec![refused_tip(&why), Message::new("Shore tips are not drawn: the coast is drawn smooth.")];
        for (tip, asked) in [(&beach, asked_beach), (&rocky, asked_rocky)] {
            if asked {
                smooth.push(
                    Message::new("The chosen shore tip {brush} version {version} is not drawn either.")
                        .with("brush", lit(tip.id.as_str()))
                        .with("version", lit(tip.version.to_string())),
                );
            }
        }
        return Ok(Chosen { tips: None, packs: Vec::new(), smooth });
    }
    packs.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(Chosen { tips: Some((beach, rocky)), packs, smooth: Vec::new() })
}

/// Why tip `why` names cannot be used.
fn refused_tip(why: &BrushRefusal) -> Message {
    match why {
        BrushRefusal::Missing { brush } => Message::new("The shore tip {brush} version {version} is in no loaded package.")
            .with("brush", lit(brush.id.as_str()))
            .with("version", lit(brush.version.to_string())),
        conflict => conflict.message(),
    }
}

/// The notice for land past [`MAX_TIPPED_VERTICES`] (or past `brush-model`'s most tip runs).
fn too_long() -> Message {
    Message::new("Coast too long for shore tips; drawn smooth.")
}

/// The tip table for `coast` drawn as `r` asks with `chosen`'s tips, and why it is smooth when it
/// is: tips not resolved, or the land past the guard.
fn tipped(coast: &Coast, r: &Request, chosen: &Chosen) -> (Option<Tips>, Vec<Message>) {
    let Some((beach, rocky)) = &chosen.tips else { return (None, chosen.smooth.clone()) };
    if tips::segments(&coast.land) > MAX_TIPPED_VERTICES {
        return (None, vec![too_long()]);
    }
    match tips::of(coast, r.rockiness, r.band, beach, rocky) {
        Some(t) => (Some(t), Vec::new()),
        None => (None, vec![too_long()]),
    }
}

/// What a result says of the tips: the table's draw scale, runs and brushes, or `null` when the
/// land is smooth.
fn tips_json(t: Option<&Tips>) -> Value {
    t.map_or(Value::Null, |t| {
        let mut brushes: Vec<String> = t.runs.iter().map(|r| format!("{} {}", r.brush.id.as_str(), r.brush.version)).collect();
        brushes.sort();
        brushes.dedup();
        json!({ "draw_scale": t.draw_scale, "runs": t.runs.len(), "brushes": brushes })
    })
}

impl ParamType for OutlineLand {
    fn check(&self) -> Result<(), ToolError> {
        request_of!(self).check()?;
        if !self.lake && !self.colours.is_empty() {
            return Err(fantasymapcraft_engine::invalid!("colours", "are a lake's: give `lake` too"));
        }
        self.colours.check()?;
        self.stamp.as_ref().map_or(Ok(()), Stamp::check)
    }
}

impl ParamType for PreviewOutline {
    fn check(&self) -> Result<(), ToolError> {
        request_of!(self).check()
    }
}

/// The coast for `request` on `map` with `seed`.
fn coast_for(tx: &Tx<'_>, map: &Map, r: &Request, seed: Seed) -> Result<Coast, ToolError> {
    let sketch = r.sketch.iter().map(|&p| grid(map, p)).collect::<Result<Vec<_>, _>>()?;
    let mouths = r.mouths.iter().map(|&p| grid(map, p)).collect::<Result<Vec<_>, _>>()?;
    if tx.cancel().is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let (params, limits) = (r.params(mouths), &map.meta().limits);
    // A lake's bank is its own, not a coast's, once it is ragged at all; a smooth one is as it was.
    let coast = if r.lake && r.rockiness > 0.0 {
        ragged_lake(&sketch, &params, seed, limits).map(|land| Coast { land, runs: Vec::new(), inlets: Vec::new(), lost_mouths: Vec::new() })
    } else {
        outline_to_land(&sketch, &params, seed, limits)
    }
    .map_err(|e| failed(&e))?;
    if tx.cancel().is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    Ok(coast)
}

fn mu(p: GridPoint) -> Value {
    let (x, y) = p.to_mu();
    json!([x.0, y.0])
}

/// What the coast is made of, and the rule 15 notice for river mouths left without an inlet.
fn report(c: &Coast) -> (Value, Option<Message>) {
    let runs = |s: Shore| c.runs.iter().filter(|r| r.shore == s).count();
    let value = json!({
        "beach_runs": runs(Shore::Beach),
        "rocky_runs": runs(Shore::Rocky),
        "inlets": c.inlets.iter().map(|i| json!({ "mouth": mu(i.mouth), "head": mu(i.head), "river": i.river })).collect::<Vec<_>>(),
        "lost_mouths": c.lost_mouths,
    });
    let notice = (!c.lost_mouths.is_empty()).then(|| {
        let list = c.lost_mouths.iter().map(usize::to_string).collect::<Vec<_>>().join(", ");
        Message::new("River mouths {mouths} have no inlet: the coast there was cut off or too small to keep.")
            .with("mouths", fantasymapcraft_base::Arg::Literal(list))
    });
    (value, notice)
}

fn params_of(r: &Request) -> Vec<(&'static str, f64)> {
    vec![
        ("band", r.band),
        ("rockiness", r.rockiness),
        ("detail", f64::from(r.detail)),
        ("inlets", f64::from(r.inlets)),
        ("sketch_points", r.sketch.len() as f64),
        ("mouths", r.mouths.len() as f64),
    ]
}

/// `packs` are those the tips were taken from; `loaded` all there are, which the fills it re-arranges are drawn by.
fn basis<'a>(request: &'a [u8; 32], reads: &'a [fantasymapcraft_base::ObjectId], packs: &'a [[u8; 32]], loaded: &'a [std::sync::Arc<Pack>]) -> Basis<'a> {
    Basis {
        recipe: OUTLINE_RECIPE.id,
        recipe_version: OUTLINE_RECIPE.version,
        request: *request,
        packs,
        objects: reads,
        layers: &[],
        many: &[],
        locks: &[],
        adapting: Some(loaded),
    }
}

fn outline_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    match parse_params::<OutlineLand>(p) {
        Ok(p) => {
            let mut set = deps(map, OUTLINE_RECIPE.id, p.into, p.layer, false, p.stamp.is_some());
            if p.lake {
                set.writes.insert(Key::Core(CoreKind::WorldWater));
                set.reads.insert(Key::Core(CoreKind::WorldWater));
            }
            set
        }
        Err(_) => ReadWriteSet::edits(Keys::of([Key::Core(CoreKind::WorldLand)]), 2),
    }
}

fn outline(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<OutlineLand>(params)?;
    let r = request_of!(p);
    let digest = preview::request(OUTLINE_RECIPE.id, &r)?;
    let map = tx.map()?.clone();
    let seed = match preview::seed_of(p.seed, p.stamp.as_ref())? {
        Some(s) => s,
        None => tx.transaction_seed()?,
    };
    let chosen = choose(&map, tx.packs(), &r)?;
    let packs = chosen.hashes();
    if let Some(held) = &p.stamp {
        preview::hold(held, &map, &basis(&digest, &[], &packs, tx.packs()))?;
    }
    let target: Target = preview::resolved(p.stamp.as_ref(), place(&map, &r))?;
    if let Some(held) = &p.stamp {
        let reads = target.reads();
        preview::keep(held, &preview::stamp(&map, seed, &basis(&digest, &reads, &packs, tx.packs()))?)?;
    }
    let coast = coast_for(tx, &map, &r, seed)?;
    let (report, notice) = report(&coast);
    let (tips, smooth) = tipped(&coast, &r, &chosen);
    let land = land_json(&coast.land);
    let where_ = target.json();
    let said = tips_json(tips.as_ref());
    let made = made(target, coast.land, seed, &r, tips, &chosen);
    let (object, _) = stage(tx, made)?;
    p.colours.give(tx, object)?;
    let mut outcome = Outcome::value(json!({ "object": object.raw(), "target": where_, "land": land, "coast": report, "tips": said }));
    outcome.notices.extend(notice);
    outcome.notices.extend(smooth);
    Ok(outcome)
}

/// Where what `r` makes goes: as [`target`] says for land; a lake into the Water layer.
fn place(map: &Map, r: &Request) -> Result<Target, ToolError> {
    if r.lake {
        let layer = target_layer(map, CoreKind::WorldWater, r.layer)?;
        return Ok(Target::New { layer, explicit: r.layer.is_some() });
    }
    target(map, OUTLINE_RECIPE.id, r.into, r.layer, false)
}

/// What `land.outline` stages: the land with its tips, and its record (the tips' runs among its
/// parameters, their packs).
fn made<'a>(target: Target, body: MultiPolygon, seed: Seed, r: &Request, tips: Option<Tips>, chosen: &Chosen) -> Made<'a> {
    let mut params = params_of(r);
    if r.lake {
        params.push(("lake", 1.0));
    }
    params.push(("tips", tips.as_ref().map_or(0.0, |t| t.runs.len() as f64)));
    let packs = if tips.is_some() { chosen.packs.clone() } else { Vec::new() };
    Made { target, body, seed, recipe: OUTLINE_RECIPE.id, recipe_version: OUTLINE_RECIPE.version, lake: r.lake, params, tips, packs }
}

/// The stamp `land.outline` with `params` (its seed among them) commits by on `map` with the packs `loaded`, as
/// [`crate::world::stamp_for`] gives `world.generate`'s.
pub fn stamp_for(map: &Map, loaded: &[std::sync::Arc<Pack>], params: &Value) -> Result<Stamp, ToolError> {
    let p = parse_params::<OutlineLand>(params)?;
    let r = request_of!(p);
    let digest = preview::request(OUTLINE_RECIPE.id, &r)?;
    let chosen = choose(map, loaded, &r)?;
    let target = place(map, &r)?;
    let seed = p.seed.map(Seed).ok_or(fantasymapcraft_engine::invalid!("seed", "must be given"))?;
    preview::stamp(map, seed, &basis(&digest, &target.reads(), &chosen.hashes(), loaded))
}

fn outline_preview(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<PreviewOutline>(params)?;
    let r = request_of!(p);
    let digest = preview::request(OUTLINE_RECIPE.id, &r)?;
    let map = tx.map()?.clone();
    let chosen = choose(&map, tx.packs(), &r)?;
    let target = place(&map, &r)?;
    let seed = p.seed.map_or_else(|| preview::default_seed(map.meta().seed, &digest), Seed);
    let coast = coast_for(tx, &map, &r, seed)?;
    let reads = target.reads();
    let stamp = preview::stamp(&map, seed, &basis(&digest, &reads, &chosen.hashes(), tx.packs()))?;
    let (report, notice) = report(&coast);
    let (tips, smooth) = tipped(&coast, &r, &chosen);
    let mut value = json!({
        "seed": seed.0, "recipe": { "id": OUTLINE_RECIPE.id, "version": OUTLINE_RECIPE.version }, "target": target.json(),
        "land": land_json(&coast.land), "coast": report, "tips": tips_json(tips.as_ref()), "stamp": stamp,
    });
    if p.geometry {
        value["geometry"] = preview::rings_json(&coast.land);
    }
    // What the land would re-arrange as it commits, staged as its Keep stages it (R5 AD1a).
    let made = made(target, coast.land, seed, &r, tips, &chosen);
    let (step, said) = crate::world::rearranged(tx, &map, made)?;
    let mut outcome = Outcome::value(crate::scatter::with_rearranged(value, &(step, Vec::new())));
    outcome.notices.extend(notice);
    outcome.notices.extend(smooth);
    outcome.notices.extend(said);
    Ok(outcome)
}
