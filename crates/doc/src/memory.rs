//! What a map version holds in memory, node by shared node (architecture §3.3, retained
//! ownership).
//!
//! A version is a tree of `Arc` nodes: the meta, the pack list, the layer list, the paper sheet,
//! the reference picture and its file,
//! the generation records, the look, the object store's root and its chunks, each object, and
//! below a painted object each of its stack's entries and its base's runs (shared and immutable since P1b-M1a,
//! `brush-model`'s `Entry` and `BaseRun`, each counted once however many versions hold it), then
//! each of its outlines (the stack's, then the base's): its index, the nodes of the tree
//! over its rings, each ring, the nodes of its tree over its chunks and the chunks, each counted
//! once however many versions share it (`brush-model`'s outline chunks, plan P1b O3), so a walk
//! that skips what it has seen reads of a new version only what changed and the paths above it.
//! Versions share every node an edit did not touch (§3.4). [`Map::visit_nodes`] hands each node to
//! a visitor with its identity (its address while it is alive) and the bytes it owns, top down;
//! the visitor says whether to go below it, so a walk over many versions with one visited set
//! sees each distinct node once and never descends into a shared subtree twice.
//!
//! **Cost.** Sizes are measured only when the visitor asks, so a node seen before costs a pointer.
//! Measuring is constant time except the layer list, which walks its nodes (not their objects),
//! and the generation records, which walk their records: [`Node::cost`] says so, for a meter to
//! charge before measuring. An object's bytes are recorded when the object is made
//! ([`crate::Object`]), so contents are never walked; an outline index's, a
//! tree node's and a chunk's are their buffers' capacities. [`Visit::Stop`] ends the walk at
//! once, so a meter bounds the work actually done. A walk over one version is at most 264 nodes
//! plus one per object, per entry and base run, per outline, per tree node, per ring and per chunk.
//!
//! **What a size is.** The `Arc` header and the node's inline size, plus the buffers it owns by
//! capacity (strings, lists, geometry through `geom`'s `heap_bytes`). Allocator overhead and the
//! ordered maps' node overhead are not counted; small bounded fields (a brush's pressure curve)
//! count by their inline size. Sums saturate at `u64::MAX`.

use std::mem::size_of;
use std::sync::Arc;

use fantasymapcraft_brush_model::outline::NodeVisit;
use fantasymapcraft_brush_model::{BaseRun, Entry, Outline, Painted};
use fantasymapcraft_geom::GridPoint;

use crate::{
    CoreLayer, FillArea, GenerationRecord, LayerNode, LookGroup, Map, MapLook, MapMeta, MixItem, NodeKind, Object, ObjectContent, PackRef, PaperSheet, Payload,
    RecipeParam, RoleColour, SymbolChoice,
};
use crate::{Decoration, LabelAnchor};

/// The bytes of an `Arc`'s reference counts, before its value.
pub const ARC_HEADER: u64 = 2 * size_of::<usize>() as u64;

/// One shared node of a map version, handed to a visitor ([`Map::visit_nodes`]).
pub struct Node<'a> {
    /// The node's address: the same for every version that shares it, and unique among nodes
    /// alive at the same time.
    pub addr: usize,
    /// The work [`Node::bytes`] does, in elements looked at: 1, or for the layer list 1 plus its
    /// node count, for the records 1 plus their count. A metered walk charges it before measuring.
    pub cost: u64,
    size: &'a dyn Fn() -> u64,
}

impl Node<'_> {
    /// The bytes the node owns (see the [module](self) docs), not counting nodes below it.
    pub fn bytes(&self) -> u64 {
        (self.size)()
    }
}

/// What a visitor wants after a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visit {
    /// Go below it.
    Descend,
    /// Not below it (seen before), but on to the next.
    Skip,
    /// End the walk now.
    Stop,
}

fn size<T>() -> u64 {
    u64::try_from(size_of::<T>()).unwrap_or(u64::MAX)
}

fn times(count: usize, each: u64) -> u64 {
    u64::try_from(count).unwrap_or(u64::MAX).saturating_mul(each)
}

/// A node's identity: its address ([`Node::addr`]).
fn addr<T: ?Sized>(arc: &Arc<T>) -> usize {
    Arc::as_ptr(arc).cast::<()>().addr()
}

fn node<'a, T: ?Sized>(arc: &Arc<T>, cost: u64, size: &'a dyn Fn() -> u64) -> Node<'a> {
    Node { addr: addr(arc), cost, size }
}

/// The heap bytes an object's content owns, measured when the object is made: its own buffers,
/// not its outlines' shared nodes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ObjectHeap {
    own: u64,
}

impl ObjectHeap {
    pub(crate) fn of(content: &ObjectContent) -> ObjectHeap {
        let mut own = times(content.name.capacity(), 1).saturating_add(colours_bytes(&content.style.colours));
        match &content.payload {
            Payload::Painted { painted, .. } => own = own.saturating_add(painted_bytes(painted)),
            Payload::Instance { choice, .. } => own = own.saturating_add(symbol_bytes(choice)),
            Payload::FillArea(f) => own = own.saturating_add(fill_bytes(f)),
            Payload::Line(l) => {
                own = own
                    .saturating_add(times(l.steps.capacity(), size::<GridPoint>()))
                    .saturating_add(times(l.junctions.capacity(), size::<crate::StepJunction>()))
                    .saturating_add(l.houses.as_ref().map_or(0, houses_bytes))
                    .saturating_add(l.bridges.as_ref().map_or(0, |b| times(b.over.capacity(), size::<crate::RiverBridge>())));
            }
            Payload::Label(l) => {
                let curve = match &l.anchor {
                    LabelAnchor::Point(_) => 0,
                    LabelAnchor::Curve(c) => times(c.capacity(), size::<GridPoint>()),
                };
                own = own.saturating_add(times(l.text.capacity(), 1)).saturating_add(times(l.style.as_str().len(), 1)).saturating_add(curve);
            }
            Payload::Realm(r) => {
                own = own.saturating_add(times(r.colour.as_str().len(), 1)).saturating_add(r.intent.heap_bytes().unwrap_or(u64::MAX));
            }
            Payload::Decoration(d) => own = own.saturating_add(decoration_bytes(d)),
            Payload::Junction(_) => {}
            Payload::Biome(b) => {
                own = own.saturating_add(times(b.colour.as_str().len(), 1)).saturating_add(b.area.heap_bytes().unwrap_or(u64::MAX));
            }
            Payload::Surface(s) => own = own.saturating_add(s.area.heap_bytes().unwrap_or(u64::MAX)).saturating_add(s.drawn_as.as_ref().map_or(0, item_bytes)),
            Payload::Quarter(q) => {
                own = [&q.style.mix, &q.backs.mix, &q.trees.mix].into_iter().fold(own, |t, m| t.saturating_add(mix_bytes(m)));
                own = own.saturating_add(q.area.heap_bytes().unwrap_or(u64::MAX));
            }
            Payload::Wall(w) => {
                own = own.saturating_add(times(w.steps.capacity(), size::<fantasymapcraft_geom::GridPoint>()));
                own = own.saturating_add(times(w.keys.capacity(), size::<u32>()));
                own = [&w.tower, &w.gate].into_iter().fold(own, |t, c| t.saturating_add(symbol_bytes(c)));
                own = own.saturating_add(w.body.heap_bytes().unwrap_or(u64::MAX));
            }
            Payload::WallPlan(p) => {
                own = own.saturating_add(times(p.walls.capacity(), size::<crate::PlanWall>()));
                own = own.saturating_add(times(p.rooms.capacity(), size::<crate::PlanRoom>()));
                own = own.saturating_add(times(p.openings.capacity(), size::<crate::PlanOpening>()));
                own = p.drawing_refs().fold(own, |n, r| n.saturating_add(item_bytes(r)));
            }
        }
        ObjectHeap { own }
    }
}

fn item_bytes(r: &crate::PackItemRef) -> u64 {
    times(r.pack.as_str().len() + r.id.as_str().len(), 1)
}

/// A role colour list's buffer and its roles' texts.
fn colours_bytes(colours: &Vec<RoleColour>) -> u64 {
    colours.iter().fold(times(colours.capacity(), size::<RoleColour>()), |t, c| t.saturating_add(times(c.role.as_str().len(), 1)))
}

/// The bytes a look owns: its groups' texts and its overrides' colours and outlines.
fn look_bytes(l: &MapLook) -> u64 {
    let groups = LookGroup::ALL
        .iter()
        .filter_map(|&g| l.group(g))
        .fold(0u64, |t, r| t.saturating_add(times(r.pack.as_str().len(), 1)).saturating_add(times(r.id.as_str().len(), 1)));
    let outlines = &l.overrides.outlines;
    let outlined = outlines.iter().fold(times(outlines.capacity(), size::<crate::StyleOutline>()), |t, o| t.saturating_add(times(o.style.as_str().len(), 1)));
    groups.saturating_add(colours_bytes(&l.overrides.colours)).saturating_add(outlined)
}

/// The texts a symbol choice owns.
fn symbol_bytes(s: &SymbolChoice) -> u64 {
    match s {
        SymbolChoice::Slot { slot, .. } => times(slot.as_str().len(), 1),
        SymbolChoice::Pinned { pack, symbol } => times(pack.id.as_str().len(), 1).saturating_add(times(symbol.as_str().len(), 1)),
    }
}

/// The texts a decoration owns.
fn decoration_bytes(d: &Decoration) -> u64 {
    match d {
        Decoration::ScaleBar(s) => times(s.style.as_str().len(), 1),
        Decoration::Frame(f) => times(f.frame.pack.as_str().len(), 1)
            .saturating_add(times(f.frame.id.as_str().len(), 1))
            .saturating_add(f.corners.as_ref().map_or(0, |c| times(c.slot.as_str().len(), 1))),
        Decoration::PlaceKey(k) => times(k.style.as_str().len(), 1)
            .saturating_add(times(k.title.as_ref().map_or(0, String::capacity), 1))
            .saturating_add(times(k.order.capacity(), size::<fantasymapcraft_base::ObjectId>())),
        Decoration::Title(t) => times(t.style.as_str().len(), 1)
            .saturating_add(t.drawn_as.as_ref().map_or(0, |r| times(r.pack.as_str().len() + r.id.as_str().len(), 1)))
            .saturating_add(times(t.text.capacity(), 1))
            .saturating_add(times(t.subtitle.as_ref().map_or(0, String::capacity), 1)),
    }
}

/// A street's rows of houses: its step keys, its rows and their mixes.
fn houses_bytes(h: &crate::StreetHouses) -> u64 {
    let own = times(h.keys.capacity(), size::<u32>()).saturating_add(times(h.rows.capacity(), size::<crate::HouseRow>()));
    h.rows.iter().fold(own, |t, r| t.saturating_add(mix_bytes(&r.style.mix)))
}

/// A mix's own buffer and its choices' texts.
fn mix_bytes(mix: &Vec<MixItem>) -> u64 {
    mix.iter().fold(times(mix.capacity(), size::<MixItem>()), |t, m| t.saturating_add(symbol_bytes(&m.symbol)).saturating_add(colours_bytes(&m.style.colours)))
}

/// A fill area's own buffers: its shape's geometry and its mix.
fn fill_bytes(f: &FillArea) -> u64 {
    f.shape.heap_bytes().unwrap_or(u64::MAX).saturating_add(mix_bytes(&f.mix)).saturating_add(times(f.sources.capacity(), size::<crate::FillSource>()))
}

/// The names a list of packs has.
fn pack_names(packs: &[PackRef]) -> u64 {
    packs.iter().filter_map(|p| p.name.as_ref()).fold(0, |t, name| t.saturating_add(times(name.capacity(), 1)))
}

fn records_bytes(records: &[GenerationRecord]) -> u64 {
    records.iter().fold(times(records.len(), size::<GenerationRecord>()), |t, r| {
        t.saturating_add(times(r.recipe.as_str().len(), 1))
            .saturating_add(r.params.iter().fold(times(r.params.capacity(), size::<RecipeParam>()), |t, p| t.saturating_add(times(p.name.as_str().len(), 1))))
            .saturating_add(r.packs.iter().fold(times(r.packs.capacity(), size::<PackRef>()), |t, p| t.saturating_add(times(p.id.as_str().len(), 1))))
            .saturating_add(times(r.outputs.capacity(), size::<fantasymapcraft_base::ObjectId>()))
    })
}

/// A stack's own buffers: its entry list and its base's run list, a pointer per entry or run;
/// not the entries and runs, which are shared allocations of their own (P1b-M1a, visited by
/// address below the object), nor its outlines' shared nodes.
fn painted_bytes(p: &Painted) -> u64 {
    let runs = p.base.as_ref().map_or(0, |b| times(b.runs.capacity(), size::<BaseRun>()));
    times(p.entries.capacity(), size::<Entry>()).saturating_add(runs)
}

fn layers_bytes(layers: &[CoreLayer]) -> u64 {
    let mut total = times(layers.len(), size::<CoreLayer>());
    for c in layers {
        total = total.saturating_add(times(c.nodes.capacity(), size::<LayerNode>()));
        for n in &c.nodes {
            total = total.saturating_add(times(n.name.capacity(), 1));
            if let NodeKind::Layer { objects } = &n.kind {
                total = total.saturating_add(times(objects.capacity(), size::<fantasymapcraft_base::ObjectId>()));
            }
        }
    }
    total
}

impl Object {
    /// The bytes this object owns, recorded when it was made: its `Arc`, its inline size and its
    /// content's buffers, not its outlines' shared nodes.
    pub fn heap_bytes(&self) -> u64 {
        ARC_HEADER.saturating_add(size::<Object>()).saturating_add(self.heap.own)
    }
}

impl Map {
    /// The identities ([`Node::addr`]) of this version's map-level nodes, as
    /// [`Map::visit_nodes`] reports them: the meta, the pack list, the layer list, the generation
    /// records, the look, then the paper sheet and what a map unit measures if it has them. A visitor that sorts nodes by what they are
    /// knows the map's own by these.
    pub fn map_node_addrs(&self) -> impl Iterator<Item = usize> + '_ {
        [addr(&self.meta), addr(&self.packs), addr(&self.layers), addr(&self.records), addr(&self.look)]
            .into_iter()
            .chain(self.paper.as_ref().map(addr))
            .chain(self.reference.as_ref().map(addr))
            .chain(self.reference.as_ref().map(|r| addr(&r.file)))
            .chain(self.settings.distance.as_ref().map(addr))
            .chain(self.settings.colours.as_ref().map(addr))
            .chain(self.settings.ground_drawn_as.iter().map(|r| r.pack.as_str().as_ptr().addr()))
    }

    /// The identities ([`Node::addr`]) of this version's object store nodes, as
    /// [`Map::visit_nodes`] reports them: its root, then each of its chunks. A visitor that sorts
    /// nodes by what they are knows the store's by these.
    pub fn store_node_addrs(&self) -> impl Iterator<Item = usize> + '_ {
        let root = self.objects.root();
        std::iter::once(addr(root)).chain(root.iter().map(addr))
    }

    /// Visits every shared node of this version, top down (see the [module](self) docs), until
    /// `visit` says [`Visit::Stop`]; returns `false` if it did. A node's size is measured only
    /// when the visitor asks ([`Node::bytes`]), at the work its [`Node::cost`] states.
    pub fn visit_nodes(&self, visit: &mut dyn FnMut(&Node<'_>) -> Visit) -> bool {
        let meta = || ARC_HEADER.saturating_add(size::<MapMeta>()).saturating_add(times(self.meta.title.capacity(), 1));
        let packs = || {
            ARC_HEADER
                .saturating_add(size::<Vec<PackRef>>())
                .saturating_add(times(self.packs.capacity(), size::<PackRef>()))
                .saturating_add(pack_names(&self.packs))
        };
        let layers = || ARC_HEADER.saturating_add(size::<Vec<CoreLayer>>()).saturating_add(layers_bytes(&self.layers));
        let layer_nodes = self.layers.iter().fold(1u64, |t, c| t.saturating_add(times(c.nodes.len(), 1)));
        let paper = || ARC_HEADER.saturating_add(size::<PaperSheet>());
        let records = || ARC_HEADER.saturating_add(size::<Vec<GenerationRecord>>()).saturating_add(records_bytes(&self.records));
        let record_count = times(self.records.len(), 1).saturating_add(1);
        let look = || ARC_HEADER.saturating_add(size::<MapLook>()).saturating_add(look_bytes(&self.look));
        let mut tops = vec![
            node(&self.meta, 1, &meta),
            node(&self.packs, 1, &packs),
            node(&self.layers, layer_nodes, &layers),
            node(&self.records, record_count, &records),
            node(&self.look, 1, &look),
        ];
        if let Some(p) = &self.paper {
            tops.push(node(p, 1, &paper));
        }
        let picture = || {
            let name = self.reference.as_ref().map_or(0, |r| times(r.name.capacity(), 1));
            ARC_HEADER.saturating_add(size::<crate::ReferencePicture>()).saturating_add(name)
        };
        let file = || {
            let bytes = self.reference.as_ref().map_or(0, |r| times(r.file.bytes().len(), 1));
            ARC_HEADER.saturating_add(size::<crate::PictureFile>()).saturating_add(bytes)
        };
        if let Some(r) = &self.reference {
            tops.push(node(r, 1, &picture));
            tops.push(node(&r.file, 1, &file));
        }
        let distance = || {
            let unit = self.settings.distance.as_ref().map_or(0, |d| times(d.unit.capacity(), 1));
            ARC_HEADER.saturating_add(size::<crate::MapDistance>()).saturating_add(unit)
        };
        if let Some(d) = &self.settings.distance {
            tops.push(node(d, 1, &distance));
        }
        let colours = || {
            let list = self.settings.colours.as_deref().map_or(0, |c| times(c.capacity(), size::<crate::OwnColour>()));
            let names = self.settings.own_colours().iter().fold(0u64, |t, c| t.saturating_add(times(c.name.capacity(), 1)));
            ARC_HEADER.saturating_add(size::<Vec<crate::OwnColour>>()).saturating_add(list).saturating_add(names)
        };
        if let Some(c) = &self.settings.colours {
            tops.push(node(c, 1, &colours));
        }
        let ground = || self.settings.ground_drawn_as.as_ref().map_or(0, item_bytes);
        if let Some(r) = &self.settings.ground_drawn_as {
            tops.push(Node { addr: r.pack.as_str().as_ptr().addr(), cost: 1, size: &ground });
        }
        for n in &tops {
            if visit(n) == Visit::Stop {
                return false;
            }
        }
        let root = self.objects.root();
        let root_bytes = || ARC_HEADER.saturating_add(size::<[Arc<crate::store::Chunk>; crate::store::CHUNKS]>());
        match visit(&node(root, 1, &root_bytes)) {
            Visit::Stop => return false,
            Visit::Skip => return true,
            Visit::Descend => {}
        }
        let entry = size::<fantasymapcraft_base::ObjectId>().saturating_add(size::<Arc<Object>>());
        for chunk in root.iter() {
            let chunk_bytes = || ARC_HEADER.saturating_add(size::<crate::store::Chunk>()).saturating_add(times(chunk.len(), entry));
            match visit(&node(chunk, 1, &chunk_bytes)) {
                Visit::Stop => return false,
                Visit::Skip => continue,
                Visit::Descend => {}
            }
            for object in chunk.values() {
                let object_bytes = || object.heap_bytes();
                match visit(&node(object, 1, &object_bytes)) {
                    Visit::Stop => return false,
                    Visit::Skip => continue,
                    Visit::Descend => {}
                }
                let Payload::Painted { painted, .. } = &object.content.payload else { continue };
                if !visit_stack(painted, visit) {
                    return false;
                }
                for outline in std::iter::once(&painted.outline).chain(painted.base.as_ref().map(|b| &b.outline)) {
                    if !visit_outline(outline, visit) {
                        return false;
                    }
                }
            }
        }
        true
    }
}

/// Visits a stack's entries and its base's runs, each a shared allocation of its own (P1b-M1a:
/// versions share every entry and run they both hold), with nothing below it; `false` if `visit`
/// said [`Visit::Stop`].
fn visit_stack(painted: &Painted, visit: &mut dyn FnMut(&Node<'_>) -> Visit) -> bool {
    let runs = painted.base.as_ref().map(|b| b.runs.as_slice()).unwrap_or_default();
    let entries = painted.entries.iter().map(|e| (e.addr(), e.bytes()));
    for (addr, bytes) in entries.chain(runs.iter().map(|r| (r.addr(), r.bytes()))) {
        let size = || bytes;
        if visit(&Node { addr, cost: 1, size: &size }) == Visit::Stop {
            return false;
        }
    }
    true
}

/// Visits an outline's nodes (`brush-model`'s `Outline::visit_nodes`: its index, the trees over
/// its rings and their chunks, the rings and the chunks), going below a node only when `visit`
/// says so; `false` if it said [`Visit::Stop`].
fn visit_outline(outline: &Outline, visit: &mut dyn FnMut(&Node<'_>) -> Visit) -> bool {
    outline.visit_nodes(&mut |n| {
        let bytes = || n.bytes();
        match visit(&Node { addr: n.addr(), cost: 1, size: &bytes }) {
            Visit::Descend => NodeVisit::Descend,
            Visit::Skip => NodeVisit::Skip,
            Visit::Stop => NodeVisit::Stop,
        }
    })
}
