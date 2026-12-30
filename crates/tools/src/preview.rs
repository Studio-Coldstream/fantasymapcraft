//! Previews before commit (r5-plan §3.4, U4): the [`Stamp`] a preview returns and its Keep sends
//! back, so a generated result is committed exactly as it was shown, or refused.
//!
//! A generator's result is a pure function of its request, its seed, its recipe, the packs it
//! reads and the objects it reads (the land it adds to, the generated land it replaces). A stamp
//! records each of them: the **resolved seed**; the **recipe** id and version; the **request**, a
//! digest of the resolved parameters; the content hashes of the **packs** read; the **map** it was
//! computed for (a digest of its metadata: identity, kind, extent, seed, minimum feature size,
//! limits; everything but the title); and the **base** it was computed on, its read set: each
//! object read by id and `Generation`, each core layer read by the ids of the objects in it.
//! Generations are never reissued in a session (architecture §2.6), so an unchanged stamp means
//! unchanged inputs.
//!
//! **Keep.** The command is sent with the stamp and the same parameters. It takes the stamp's
//! seed, computes the stamp again on the view it stages on, and refuses unless the two are equal
//! ([`keep`]): a stamp for other parameters is a bad parameter, anything else that differs is
//! [`ToolError::BaseChanged`] (preview again). The held base is checked first, on what the stamp
//! itself names ([`hold`]), before the command resolves its target, so a target deleted, locked or
//! changed since the preview is `base_changed`, not the refusal a fresh request would get. The engine stages a transaction again whenever
//! something it reads changes before it commits, so the check is made on the base it commits on,
//! not only at admission.
//!
//! **Many reads.** A command that reads more objects than a stamp lists (a fill's instances, the
//! regions of a core layer it keeps to or off) records them as one digest of every (id,
//! generation) pair, with their count ([`ManyRead`]); it is left out when there are none, so WG2's
//! stamps are as they were.
//!
//! The stamp is not a secret: it binds nothing the command does not compute again, so an altered
//! stamp can only be refused. Commands that use it: `world.generate` and `land.outline` (WG2);
//! `scatter.fill`, `scatter.update`, `scatter.rederive` and `scatter.spray` (SC4); `world.dress`, whose
//! caller shows it on a copy of the map.

use std::collections::BTreeSet;

use fantasymapcraft_base::blake3::Hasher;
use fantasymapcraft_base::{Message, ObjectId, Seed};
use fantasymapcraft_doc::{CoreKind, Map};
use fantasymapcraft_engine::ToolError;
use fantasymapcraft_geom::MultiPolygon;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The most objects a stamp reads, and the most ids it lists for one core layer.
pub const MAX_READS: usize = 1024;
/// The most core layers a stamp reads.
pub const MAX_LAYERS: usize = 32;

const REQUEST_CONTEXT: &[u8] = b"FantasyMapCraft 2026-11-26 preview stamp request.";
const SEED_CONTEXT: &[u8] = b"FantasyMapCraft 2026-11-26 preview default seed.";
const LAND_CONTEXT: &[u8] = b"FantasyMapCraft 2026-11-26 generated land digest.";
const MAP_CONTEXT: &[u8] = b"FantasyMapCraft 2026-11-26 preview stamp map.";
const MANY_CONTEXT: &[u8] = b"FantasyMapCraft 2026-11-27 preview stamp many reads.";
const LOCKS_CONTEXT: &[u8] = b"FantasyMapCraft 2026-12-18 preview stamp locks.";

/// What a preview was computed from (see the [module](self) docs). Sent back unchanged with the
/// command that keeps it, so its schema is that of any object: what is in it is for [`Stamp::check`] and the reader.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stamp {
    /// The resolved seed.
    pub seed: u64,
    /// The recipe's id, at most 64 bytes, and its version.
    pub recipe: String,
    /// Recipe version; return the stamp unchanged.
    pub recipe_version: u32,
    /// The digest of the resolved parameters: 64 lowercase hexadecimal digits.
    pub request: String,
    /// The digest of the map's metadata but its title: 64 lowercase hexadecimal digits.
    pub map: String,
    /// The content hashes of the packs read, each 64 hexadecimal digits, sorted; at most 256.
    #[serde(default)]
    pub packs: Vec<String>,
    /// The objects read, by id, each with its generation; at most 1024, by id.
    #[serde(default)]
    pub objects: Vec<ObjectRead>,
    /// The core layers read, each with the ids of the objects in it; at most 32.
    #[serde(default)]
    pub layers: Vec<LayerRead>,
    /// The objects read in bulk, as one digest; left out when there are none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub many: Option<ManyRead>,
    /// What the fills that adapt read, the loaded packs among it, as one digest (R5 AD1a), and the ground of the symbols this fill keeps off as
    /// they are drawn (#840): the edit commits with the fills it
    /// re-arranges, so a Keep is `base_changed` when any of it changed, even from no fill
    /// adapting. 64 hexadecimal digits; left out by stamps of edits that re-arrange nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapting: Option<String>,
    /// The locks of the core layers read, as one digest: what is locked keeps its place, so a Keep is
    /// `base_changed` when a lock changed. 64 hexadecimal digits; left out by stamps whose result no lock changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locks: Option<String>,
}

/// Objects a preview read in bulk: how many, and the digest of each one's id and generation, in
/// order of id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManyRead {
    /// Number of objects read.
    pub count: u64,
    /// 64 lowercase hexadecimal digits.
    pub digest: String,
}

/// An object a preview read, and the generation it read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectRead {
    /// Object ID read by the preview.
    pub id: u64,
    /// Object generation read by the preview.
    pub generation: u64,
}

/// A core layer a preview read, and the objects it held, in order; at most 1024.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayerRead {
    /// Core layer ID read by the preview.
    pub core: String,
    /// Object IDs read in this layer, in order.
    pub objects: Vec<u64>,
}

impl JsonSchema for Stamp {
    fn inline_schema() -> bool {
        true
    }
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Stamp".into()
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "type": "object", "description": "A preview's stamp, sent back unchanged." })
    }
}

fn is_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Stamp {
    /// Refuses a stamp no preview could have made, before any work.
    pub fn check(&self) -> Result<(), ToolError> {
        if self.recipe.is_empty() || self.recipe.len() > 64 {
            return Err(fantasymapcraft_engine::invalid!("stamp", "has a recipe id of 1 to 64 bytes"));
        }
        if !is_hex(&self.request) || !is_hex(&self.map) {
            return Err(fantasymapcraft_engine::invalid!("stamp", "has a request and a map of 64 hexadecimal digits"));
        }
        if self.packs.len() > 256 || !self.packs.iter().all(|p| is_hex(p)) {
            return Err(fantasymapcraft_engine::invalid!("stamp", "lists at most 256 pack hashes of 64 hexadecimal digits"));
        }
        if self.objects.len() > MAX_READS || self.layers.len() > MAX_LAYERS || self.layers.iter().any(|l| l.objects.len() > MAX_READS) {
            return Err(fantasymapcraft_engine::invalid!("stamp", "reads at most 1024 objects and 32 core layers"));
        }
        if self.many.as_ref().is_some_and(|m| !is_hex(&m.digest)) {
            return Err(fantasymapcraft_engine::invalid!("stamp", "has a digest of many reads of 64 hexadecimal digits"));
        }
        if self.adapting.as_ref().is_some_and(|d| !is_hex(d)) {
            return Err(fantasymapcraft_engine::invalid!("stamp", "has a digest of adapting fills of 64 hexadecimal digits"));
        }
        if self.locks.as_ref().is_some_and(|d| !is_hex(d)) {
            return Err(fantasymapcraft_engine::invalid!("stamp", "has a digest of locks of 64 hexadecimal digits"));
        }
        Ok(())
    }
}

/// The parts of a stamp a command computes: everything but the map's own state.
pub struct Basis<'a> {
    pub recipe: &'a str,
    pub recipe_version: u32,
    pub request: [u8; 32],
    pub packs: &'a [[u8; 32]],
    pub objects: &'a [ObjectId],
    pub layers: &'a [CoreKind],
    /// Objects read in bulk ([`ManyRead`]).
    pub many: &'a [ObjectId],
    /// The edit commits with the fills it re-arranges (R5 AD1a): bind what they read
    /// ([`Stamp::adapting`]), the packs they are arranged with among it.
    pub adapting: Option<&'a [std::sync::Arc<fantasymapcraft_pack::Pack>]>,
    /// Core layers whose locks (the core layer's and each of its nodes') the result depends on ([`Stamp::locks`]).
    pub locks: &'a [CoreKind],
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The stamp of `basis` with `seed`, on `map`; refused only if the map's metadata cannot be
/// written out ([`map_digest`]). An object `map` does not hold is left out of the
/// read set (the command refuses it by name anyway).
pub fn stamp(map: &Map, seed: Seed, basis: &Basis<'_>) -> Result<Stamp, ToolError> {
    let ids: BTreeSet<ObjectId> = basis.objects.iter().copied().collect();
    let objects = ids.into_iter().filter_map(|id| map.object(id).map(|o| ObjectRead { id: id.raw(), generation: o.generation().get() })).collect();
    let cores: BTreeSet<CoreKind> = basis.layers.iter().copied().collect();
    let layers = cores
        .into_iter()
        .filter_map(|k| {
            map.layer(k).map(|c| LayerRead { core: k.id().to_owned(), objects: c.nodes.iter().flat_map(|n| n.objects()).map(|o| o.raw()).collect() })
        })
        .collect();
    let mut packs: Vec<String> = basis.packs.iter().map(|p| hex(p)).collect();
    packs.sort_unstable();
    packs.dedup();
    let map_digest = map_digest(map)?;
    let many = many(map, basis.many);
    Ok(Stamp {
        seed: seed.0,
        recipe: basis.recipe.to_owned(),
        recipe_version: basis.recipe_version,
        request: hex(&basis.request),
        map: map_digest,
        packs,
        objects,
        layers,
        many,
        adapting: basis.adapting.map(|packs| hex(&crate::scatter::adapt::binding(map, packs))),
        locks: locks(map, basis.locks),
    })
}

/// The digest of the locks of the core layers `cores` as `map` holds them: each core layer's, then each of its
/// nodes' by id, in order of core; `None` for none.
fn locks(map: &Map, cores: &[CoreKind]) -> Option<String> {
    if cores.is_empty() {
        return None;
    }
    let cores: BTreeSet<CoreKind> = cores.iter().copied().collect();
    let mut h = Hasher::new_derive_key(LOCKS_CONTEXT);
    for c in cores.into_iter().filter_map(|k| map.layer(k)) {
        h.update(c.kind.id().as_bytes()).update(&[u8::from(c.locked)]);
        for n in &c.nodes {
            h.update(&n.id.0.raw().to_le_bytes()).update(&[u8::from(n.locked)]);
        }
    }
    Some(hex(&h.finalize()))
}

/// The digest of `ids` as `map` holds them: each id it holds and its generation, in order of id;
/// `None` for none.
fn many(map: &Map, ids: &[ObjectId]) -> Option<ManyRead> {
    if ids.is_empty() {
        return None;
    }
    let ids: BTreeSet<ObjectId> = ids.iter().copied().collect();
    let mut h = Hasher::new_derive_key(MANY_CONTEXT);
    let mut count = 0u64;
    for (id, o) in ids.into_iter().filter_map(|id| map.object(id).map(|o| (id, o))) {
        h.update(&id.raw().to_le_bytes()).update(&o.generation().get().to_le_bytes());
        count += 1;
    }
    Some(ManyRead { count, digest: hex(&h.finalize()) })
}

/// The digest of everything in `map`'s metadata but its title, which nothing generated reads.
/// Fails closed: metadata that cannot be written out refuses the stamp, never shares a digest.
fn map_digest(map: &Map) -> Result<String, ToolError> {
    let unreadable = || ToolError::Failed(Message::new("The map's settings could not be written into a preview stamp."));
    let mut meta = serde_json::to_value(map.meta()).map_err(|_| unreadable())?;
    let Value::Object(fields) = &mut meta else { return Err(unreadable()) };
    fields.remove("title");
    if let Some(scale) = map.settings().content_scale {
        fields.insert("content_scale".into(), scale.into());
    }
    // D217's two numbers stamp a preview apart as the anchor does (a symbol placement or a
    // fill's sizes read them), each only when stored, in step with the anchor above.
    if let Some(scale) = map.settings().map_scale {
        fields.insert("map_scale".into(), scale.into());
    }
    if let Some(scale) = map.settings().symbol_scale {
        fields.insert("symbol_scale".into(), scale.into());
    }
    if map.layers().iter().flat_map(|c| &c.nodes).any(|n| n.size_multiplier.is_some()) {
        let sizes: Vec<_> = map.layers().iter().flat_map(|c| &c.nodes).map(|n| (n.id.0.raw(), n.parent.map(|p| p.0.raw()), n.size_multiplier)).collect();
        fields.insert("layer_sizes".into(), serde_json::to_value(sizes).map_err(|_| unreadable())?);
    }
    let bytes = serde_json::to_vec(&meta).map_err(|_| unreadable())?;
    let mut h = Hasher::new_derive_key(MAP_CONTEXT);
    h.update(&bytes);
    Ok(hex(&h.finalize()))
}

/// Keep's first check, before the command resolves its target: `held` against `map` as it is,
/// on the objects and core layers `held` itself names (the request, recipe, packs and map from
/// `basis`). [`ToolError::BaseChanged`] when anything it read is gone or changed.
pub fn hold(held: &Stamp, map: &Map, basis: &Basis<'_>) -> Result<(), ToolError> {
    let objects = held.objects.iter().map(|o| ObjectId::from_raw(o.id).ok_or(ToolError::BaseChanged)).collect::<Result<Vec<_>, _>>()?;
    let layers = held.layers.iter().map(|l| CoreKind::from_id(&l.core).ok_or(ToolError::BaseChanged)).collect::<Result<Vec<_>, _>>()?;
    keep(held, &stamp(map, Seed(held.seed), &Basis { objects: &objects, layers: &layers, ..*basis })?)
}

/// Keep's second check, once the target is resolved: the stamp of what the command reads now.
/// With a held stamp, a target that no longer resolves means the base changed: the preview
/// resolved the same request on the base it held.
pub fn resolved<T>(held: Option<&Stamp>, target: Result<T, ToolError>) -> Result<T, ToolError> {
    match (held, target) {
        (Some(_), Err(_)) => Err(ToolError::BaseChanged),
        (_, t) => t,
    }
}

/// Keep: `held`, the stamp the caller sent, against `now`, the one computed on the base the
/// command stages on with the held seed.
pub fn keep(held: &Stamp, now: &Stamp) -> Result<(), ToolError> {
    if held.request != now.request {
        return Err(fantasymapcraft_engine::invalid!("stamp", "was made for other parameters: send the parameters it was previewed with, or preview again"));
    }
    if held != now {
        return Err(ToolError::BaseChanged);
    }
    Ok(())
}

/// The digest of a request: the recipe and the resolved parameters, written as JSON.
pub fn request<T: Serialize>(recipe: &str, resolved: &T) -> Result<[u8; 32], ToolError> {
    let bytes = serde_json::to_vec(resolved).map_err(|_| ToolError::Failed(Message::new("A request could not be written.")))?;
    let mut h = Hasher::new_derive_key(REQUEST_CONTEXT);
    h.update(&(recipe.len() as u64).to_le_bytes()).update(recipe.as_bytes()).update(&bytes);
    Ok(h.finalize())
}

/// The seed a request takes when none is given and none is held: from the map's seed and the
/// request, so the same map and request preview the same result. A Keep sends the stamp, so it
/// commits that seed; "try another" sends a seed of its own.
pub fn default_seed(map: Seed, request: &[u8; 32]) -> Seed {
    let mut h = Hasher::new_derive_key(SEED_CONTEXT);
    h.update(&map.0.to_le_bytes()).update(request);
    let d = h.finalize();
    Seed(u64::from_le_bytes([d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]))
}

/// The seed given, or the stamp's: refused when both are given and differ.
pub fn seed_of(given: Option<u64>, stamp: Option<&Stamp>) -> Result<Option<Seed>, ToolError> {
    match (given, stamp) {
        (Some(g), Some(s)) if g != s.seed => Err(fantasymapcraft_engine::invalid!("seed", "differs from the stamp's seed; leave it out to keep the preview")),
        (Some(g), _) => Ok(Some(Seed(g))),
        (None, Some(s)) => Ok(Some(Seed(s.seed))),
        (None, None) => Ok(None),
    }
}

/// A digest of land exactly as stored (its rings in order, every vertex), so a preview and the
/// land it commits can be compared: 64 hexadecimal digits.
pub fn land_digest(land: &MultiPolygon) -> String {
    let mut h = Hasher::new_derive_key(LAND_CONTEXT);
    for polygon in land.polygons() {
        h.update(&(polygon.holes().len() as u64).to_le_bytes());
        for ring in polygon.rings() {
            h.update(&(ring.points().len() as u64).to_le_bytes());
            for p in ring.points() {
                h.update(&p.x.to_le_bytes()).update(&p.y.to_le_bytes());
            }
        }
    }
    hex(&h.finalize())
}

/// Land as rings of `[x, y]` points in map units, outer rings and holes as `land.fill_polygon`
/// takes them.
pub fn rings_json(land: &MultiPolygon) -> Value {
    Value::Array(
        land.rings()
            .map(|r| {
                Value::Array(
                    r.points()
                        .iter()
                        .map(|p| {
                            let (x, y) = p.to_mu();
                            json!([x.0, y.0])
                        })
                        .collect(),
                )
            })
            .collect(),
    )
}
