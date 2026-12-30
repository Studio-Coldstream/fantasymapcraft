//! The display list as a cached derivation (moved unchanged from `build.rs`).

use fantasymapcraft_base::blake3;
use fantasymapcraft_doc::{LayerId, Map, NodeKind};
use fantasymapcraft_geom::GridRect;
use fantasymapcraft_pack::{ItemId, Pack};

use super::plumbing::steps;
use super::{Built, Notice, Partition, Run, View, build_display_list};
use crate::cache::{Derivation, Stamp};
use crate::graph::Spec;
use crate::list::{Lod, Tally};
use crate::{DeriveError, Work};

/// A digest of everything the builder reads from the layer tree and the objects: each core layer
/// (kind, visibility), each node (id, parent, visibility, opacity, kind) and each listed object by id and
/// **generation**, with the generation's session (§2.6: equal generations from the same source
/// name equal content, so the digest never hashes geometry). Charges a step per core layer, node
/// and object before reading it.
fn layer_digest(map: &Map, work: &mut Work<'_>) -> Result<[u8; 32], DeriveError> {
    let mut h = blake3::Hasher::new_derive_key(b"fantasymapcraft derive display_list layers v1");
    let opt = |id: Option<LayerId>| id.map_or(0, |l| l.0.raw());
    for core in map.layers() {
        work.spend(1)?;
        h.update(&steps(core.kind.id().len()).to_le_bytes()).update(core.kind.id().as_bytes()).update(&[u8::from(core.visible)]);
        h.update(&steps(core.nodes.len()).to_le_bytes());
        for node in &core.nodes {
            work.spend(1)?;
            h.update(&node.id.0.raw().to_le_bytes()).update(&opt(node.parent).to_le_bytes()).update(&[u8::from(node.visible), node.opacity]);
            if let Some(scale) = node.size_multiplier {
                h.update(&[2]).update(&scale.to_bits().to_le_bytes());
            }
            match &node.kind {
                NodeKind::Group => {
                    h.update(&[0]);
                }
                NodeKind::Layer { objects } => {
                    h.update(&[1]).update(&steps(objects.len()).to_le_bytes());
                    for &id in objects {
                        work.spend(1)?;
                        let object = map.object(id).ok_or(DeriveError::MissingObject { id })?;
                        let g = object.generation();
                        h.update(&id.raw().to_le_bytes()).update(&g.session().to_le_bytes()).update(&g.get().to_le_bytes());
                    }
                }
            }
        }
    }
    Ok(h.finalize())
}

/// The input of [`DisplayListDerivation`]: the look is named by its pack and id, so the cache key
/// can name it by the pack's content hash.
#[derive(Clone, Copy, Debug)]
pub struct ListInput<'a> {
    pub view: View<'a>,
    pub pack: &'a Pack,
    pub look: &'a ItemId,
    pub lod: Lod,
    pub region: GridRect,
    pub partition: &'a Partition,
}

/// The display list as a cached derivation, keyed by exactly what the builder reads: the view id,
/// the map's id, a digest of its layer tree with every listed object's id and generation, a digest
/// of its paper (every parameter, seed and recipe version) and whether it clips to it, its extent and limits, the pack's content hash and the look's id,
/// the view's loaded packs (each one's id, version and content hash, in order: placed symbols
/// resolve in them), the faces given for labels (each one's family, version and SHA-256), the level of detail, the region and the targets. Computing the key costs one step per layer
/// node and object, never the size of their geometry.
///
/// Generations are cache identity (§2.6): each source of them has a session number unique in the
/// process (a clone of a map's bookkeeping, or a map read again, is a new source), and a source
/// never reissues one, so an object with the same id, session and generation has the same
/// content. The view id keeps lists of
/// different views apart, so a hit never carries another view's tag.
#[derive(Clone, Copy, Debug)]
pub struct DisplayListDerivation;

impl Derivation for DisplayListDerivation {
    const SPEC: Spec = Spec { id: "display_list", version: 1, reads: &[] };
    type Input<'a> = ListInput<'a>;
    type Output = Built;

    fn stamps(input: &ListInput<'_>, work: &mut Work<'_>) -> Result<Vec<Stamp>, DeriveError> {
        let map = input.view.map;
        let meta = map.meta();
        let (lo, hi) = (input.region.min(), input.region.max());
        let (elo, ehi) = (meta.extent.min(), meta.extent.max());
        let mut stamps = vec![
            Stamp::Value { input: "view", value: input.view.id.0.into() },
            Stamp::Hash { input: "map.id", hash: blake3::hash(meta.id.as_bytes()) },
            Stamp::Hash { input: "map.layers", hash: layer_digest(map, work)? },
            Stamp::Hash { input: "map.paper", hash: super::paper::digest(map.paper()) },
            Stamp::Value { input: "map.content_scale", value: map.settings().content_scale.map_or(0, |s| i128::from(s.to_bits())) },
            // D217's two numbers (stored bits, in step with `doc`'s hash tags 3 and 4): either
            // changing re-derives, as the anchor's change does.
            Stamp::Value { input: "map.map_scale", value: map.settings().map_scale.map_or(0, |s| i128::from(s.to_bits())) },
            Stamp::Value { input: "map.symbol_scale", value: map.settings().symbol_scale.map_or(0, |s| i128::from(s.to_bits())) },
            // What a scale bar's figures say (R5 EX3).
            Stamp::Hash { input: "map.distance", hash: super::finish::digest(map.settings().distance.as_deref()) },
            Stamp::Value { input: "map.clip_to_paper", value: i128::from(map.settings().clip_to_paper) },
            // Where the paper's marks go and whether they show (D240): 0 when the map has set none.
            Stamp::Value {
                input: "map.paper_marks",
                value: map.settings().paper_marks.map_or(0, |m| 1 + 2 * i128::from(m.over_all) + 4 * i128::from(m.visible)),
            },
            Stamp::Value { input: "map.raised_rocks", value: i128::from(map.settings().raised_rocks) },
            Stamp::Hash { input: "map.travel_grid", hash: super::travel_grid::digest(map.settings().travel_grid.as_ref()) },
            Stamp::Value {
                input: "map.ground",
                value: map.settings().ground.map_or(0, |g| match g {
                    fantasymapcraft_doc::GroundCover::Grass => 1,
                    fantasymapcraft_doc::GroundCover::Stone => 2,
                }),
            },
            Stamp::Value { input: "map.extent.min_x", value: elo.x.into() },
            Stamp::Value { input: "map.extent.min_y", value: elo.y.into() },
            Stamp::Value { input: "map.extent.max_x", value: ehi.x.into() },
            Stamp::Value { input: "map.extent.max_y", value: ehi.y.into() },
            Stamp::Value { input: "map.max_extent_mu", value: meta.limits.max_extent_mu().into() },
            Stamp::Hash { input: "pack", hash: input.pack.content_hash() },
            Stamp::Hash { input: "packs", hash: super::instances::packs_digest(input.view.packs, work)? },
            Stamp::Hash { input: "fonts", hash: input.view.fonts.digest() },
            Stamp::Hash { input: "look", hash: blake3::hash(input.look.as_str().as_bytes()) },
            Stamp::Value { input: "lod", value: input.lod.level().into() },
            Stamp::Value { input: "region.min_x", value: lo.x.into() },
            Stamp::Value { input: "region.min_y", value: lo.y.into() },
            Stamp::Value { input: "region.max_x", value: hi.x.into() },
            Stamp::Value { input: "region.max_y", value: hi.y.into() },
        ];
        stamps.extend(input.partition.targets().iter().map(|t| Stamp::Value { input: "target", value: t.raw().into() }));
        Ok(stamps)
    }

    fn derive(input: &ListInput<'_>, work: &mut Work<'_>) -> Result<Built, DeriveError> {
        let look = input.pack.look(input.look).ok_or_else(|| DeriveError::UnknownLook { id: input.look.as_str().to_owned() })?;
        build_display_list(input.view, look, input.lod, input.region, input.partition, work)
    }

    fn bytes(output: &Built) -> Option<u64> {
        Tally::new()
            .add_n(1, size_of::<Built>())
            .add(output.list.retained_bytes()?)
            .add_n(output.runs.capacity(), size_of::<Run>())
            .add_n(output.notices.capacity(), size_of::<Notice>())
            .get()
    }
}
