//! Realms and their borders (R5 LI3; HP-04 model P, r5-plan R13; N-W-11 at its fallback level or
//! better, PG-1): what a realm shows is derived from its stored intent and the land, so it follows
//! every land edit with no realm edit.
//!
//! **The area** is `intent ∩ land` (`build/land.rs`: the land regions as drawn, less visible lakes),
//! worked out on every build by one boolean, so it lies inside the land whatever the land was
//! edited to (E4.3). It is filled in the realm's colour at [`FILL_TONE`] of its opacity:
//! translucent, so the land's drawing shows through. A realm with no land inside it is not drawn
//! and is reported ([`Notice::EmptyRealms`]) by a build whose region (grown by the land's margin)
//! holds its whole intent, so a tile never reports a realm whose land lies outside it; it keeps its intent and shows again when land
//! returns (HP-04 rule 6).
//!
//! **Bands.** Inside its area, along every edge of its intent that lies on land, a realm has a band
//! [`BAND_MU`] wide in its colour at [`BAND_TONE`]: its intent's rings stroked twice that wide in a
//! group clipped to its area, so only the inner half shows, and none along the coast.
//!
//! **Borders** are drawn once along each edge (E4.3): the edges of every realm drawn in the layer
//! are gathered, an edge two realms share (as `realm.split` makes them, vertex for vertex) counted
//! once whatever its direction, and an edge one realm has twice (two of its parts touching) left
//! out as inside it. The edges are joined into chains that stop wherever three or more meet or the
//! realms on either side change, each chain started at its smaller end, so a chain is the same
//! whichever realm is drawn first; each is drawn as the band `lines::route` makes of it
//! [`BORDER_MU`] wide, in the layer's ink, clipped to land. A chain is drawn in the group of the
//! last realm drawn that has it, above both realms' areas, so a shared border looks the same from
//! both sides with no double line.
//!
//! **Colours.** A realm names its colour role (`realm_1` to `realm_8`); the look's palette paints
//! it. A role it paints with a pattern (a print look's) is drawn in the role's print grey until
//! patterns are drawn (`crate::pattern_grey`), reported ([`Notice::PatternGrey`]). A role the
//! palette does not paint (or a look without a palette) is drawn in a stand-in colour of the role
//! ([`FALLBACK_REALMS`]) and reported ([`Notice::RealmColour`]).
//!
//! **Bounds.** An intent holds at most `doc`'s `MAX_REALM_VERTICES`; the area is one boolean of it
//! with the land around it (`land::around`: the coast near the intent, cut far enough out that
//! the result is the whole land's, bit for bit; #337) under [`area_budget`], charged before it
//! runs. A layer's borders are counted before they are gathered: past [`MAX_BORDER_EDGES`] edges
//! they are not drawn, reported ([`Notice::BordersNotDrawn`]); each chain is built by `lines` in
//! pieces of at most its step limit. A refusal is a notice, never a panic or a silent drop; a realm whose area is refused
//! still draws the borders it owns, so its neighbour's shared border is not lost.
//!
//! **Culling.** A realm is kept when its area or a border it draws meets the region (a band lies
//! inside its area; a border's band carries its width). Its area is worked out only when its
//! intent meets the region grown by the land's margin: an area lies inside its intent, and only
//! such a build may say it is empty (#337).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::{Explain, Mu, ObjectId, QUANTA_PER_MU, Quanta};
use fantasymapcraft_doc::{CoreKind, Payload, PayloadKind, Realm, RefId};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint as P, GridRect, MultiPolygon, Polygon, boolean};
use fantasymapcraft_lines::RouteStyle;
use fantasymapcraft_pack::{Colour, Paint as PackPaint, Role as PaintRole};

use super::land::{self, Land, visible_in};
use super::plumbing::{Cx, Layer, Notes, ask_room, grown, ring_bounds, steps, toned, vertices};
use super::{Notice, Role};
use crate::list::{Item, Opacity, Paint, PathStyle};
use crate::{DeriveError, Work};

/// A realm's area is drawn at this fraction of its colour's opacity.
pub const FILL_TONE: f64 = 0.3;
/// A realm's bands are drawn at this fraction of its colour's opacity.
pub const BAND_TONE: f64 = 0.6;
/// How wide a realm's band is, inside its area, in map units.
pub const BAND_MU: f64 = 1.2;
/// How wide a border is drawn, in map units.
pub const BORDER_MU: f64 = 0.3;
/// The most edges a layer's borders are gathered from.
pub const MAX_BORDER_EDGES: usize = 1 << 20;
/// The stand-in colours of the realm roles `realm_1` to `realm_8`, for a look that does not
/// paint them: our own choice, eight hues apart.
pub const FALLBACK_REALMS: [Colour; 8] = [
    Colour([0xc0, 0x50, 0x4d, 0xff]),
    Colour([0x4f, 0x81, 0xbd, 0xff]),
    Colour([0x7f, 0xa0, 0x3c, 0xff]),
    Colour([0x80, 0x64, 0xa2, 0xff]),
    Colour([0xe0, 0x8a, 0x3c, 0xff]),
    Colour([0x3c, 0xa0, 0xb4, 0xff]),
    Colour([0xc8, 0xa0, 0x1e, 0xff]),
    Colour([0x96, 0x5a, 0x32, 0xff]),
];

const REALM_ROLES: [PaintRole; 8] =
    [PaintRole::Realm1, PaintRole::Realm2, PaintRole::Realm3, PaintRole::Realm4, PaintRole::Realm5, PaintRole::Realm6, PaintRole::Realm7, PaintRole::Realm8];

/// The budget of the boolean that gives a realm its area.
pub(super) fn area_budget() -> BooleanBudget {
    BooleanBudget::default()
}

/// What a build has found of realms so far.
#[derive(Debug, Default)]
pub(super) struct State {
    /// Per layer, once gathered: each realm's border bands.
    borders: BTreeMap<CoreKind, BTreeMap<ObjectId, Vec<Polygon>>>,
    /// Per layer: realms with no land inside them.
    empty: BTreeMap<CoreKind, u64>,
    /// Realm roles drawn in a stand-in colour.
    stand_ins: BTreeSet<String>,
    /// Realm roles painted with a pattern, drawn in their print grey.
    greyed: BTreeSet<PaintRole>,
    /// Per layer: how many border chains were not drawn, and the first reason.
    borders_refused: BTreeMap<CoreKind, (u64, String)>,
}

impl State {
    /// The reports of the realms drawn, without the borders and what was found of them, once a layer.
    pub(super) fn reports(&self) -> State {
        State { empty: self.empty.clone(), stand_ins: self.stand_ins.clone(), greyed: self.greyed.clone(), ..State::default() }
    }

    /// Back to the reports `before` ([`super::plumbing::Notes::back_to`]).
    pub(super) fn back_to(&mut self, before: State) {
        (self.empty, self.stand_ins, self.greyed) = (before.empty, before.stand_ins, before.greyed);
    }

    /// What this build reports of realms.
    pub(super) fn notices(&self) -> impl Iterator<Item = Notice> + '_ {
        let empty = self.empty.iter().map(|(&layer, &count)| Notice::EmptyRealms { layer, count });
        let stand_ins = self.stand_ins.iter().map(|role| Notice::RealmColour { role: role.clone() });
        let greyed = self.greyed.iter().map(|&role| Notice::PatternGrey { role });
        let borders = self.borders_refused.iter().map(|(&layer, (count, reason))| Notice::BordersNotDrawn { layer, count: *count, reason: reason.clone() });
        empty.chain(stand_ins).chain(greyed).chain(borders)
    }

    fn refuse_border(&mut self, layer: CoreKind, n: u64, why: impl FnOnce() -> String) {
        let entry = self.borders_refused.entry(layer).or_insert_with(|| (0, why()));
        entry.0 = entry.0.saturating_add(n);
    }
}

/// The colour realm role `colour` is painted in, its print grey for a pattern, or its stand-in
/// (each but the first reported).
fn colour_of(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, colour: &RefId) -> Colour {
    let at = REALM_ROLES.iter().position(|r| r.as_str() == colour.as_str());
    let role = at.and_then(|i| REALM_ROLES.get(i)).copied();
    let painted = role.zip(cx.palette).and_then(|(r, p)| p.paint(r).map(|paint| (r, p, paint)));
    let grey = match painted {
        Some((_, _, PackPaint::Colour(c))) => return *c,
        Some((r, p, PackPaint::Pattern(_))) => crate::pattern_grey(p, r).map(|grey| (r, grey)),
        None => None,
    };
    match grey {
        Some((r, grey)) => {
            notes.realms.greyed.insert(r);
            grey
        }
        None => {
            notes.realms.stand_ins.insert(colour.as_str().to_owned());
            FALLBACK_REALMS.get(at.unwrap_or(0)).copied().unwrap_or(super::FALLBACK_FILL)
        }
    }
}

/// Draws one realm of the layer `lay`: its area, bands and the borders it draws.
pub(super) fn draw(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>, id: ObjectId, realm: &Realm) -> Result<(), DeriveError> {
    if !notes.realms.borders.contains_key(&lay.kind) {
        let gathered = borders(cx, notes, lay.kind, work)?;
        notes.realms.borders.insert(lay.kind, gathered);
    }
    let owned = notes.realms.borders.get_mut(&lay.kind).and_then(|b| b.remove(&id)).unwrap_or_default();
    work.spend(vertices(&realm.intent))?;
    let mut refused = false;
    // Said only when this build looked at all the land the intent could hold: the land it reads
    // reaches `land::MARGIN` past the region.
    let whole = grown(cx.region, land::MARGIN);
    // An area lies inside its intent: one whose intent misses `whole` is neither drawn here nor
    // said to be empty (#337).
    let wanted = realm.intent.bounds().is_some_and(|b| b.intersects(&whole));
    let area = match land::land(cx, notes, work)? {
        Land::None => MultiPolygon::empty(),
        Land::Area { area, .. } => match realm.intent.bounds() {
            Some(bounds) if wanted && !area.is_empty() => {
                let near = land::around(&area, bounds, &cx.limits, work)?;
                ask_room(work, || 3072.0 * vertices(&realm.intent) as f64 + 512.0 * vertices(&near) as f64)?;
                match boolean(&realm.intent, &near, BoolOp::Intersection, &cx.limits, &area_budget()) {
                    Ok(a) => a,
                    Err(e) => {
                        // Its area is not drawn, but the borders it draws are: a neighbour's
                        // shared border is not lost with it.
                        notes.lines.undrawable(lay.kind, PayloadKind::Realm, || e.message().english());
                        refused = true;
                        MultiPolygon::empty()
                    }
                }
            }
            _ => MultiPolygon::empty(),
        },
    };
    if area.is_empty() && !refused && realm.intent.bounds().is_some_and(|b| whole.contains(b.min()) && whole.contains(b.max())) {
        let n = notes.realms.empty.entry(lay.kind).or_default();
        *n = n.saturating_add(1);
    }
    let group = |clip, items| Item::Group { layer: lay.kind, object: Some(id), consequence: false, opacity: Opacity::OPAQUE, clip, items };
    let mut items = Vec::new();
    if ring_bounds(&area).is_some_and(|b| b.intersects(&cx.region)) {
        let colour = colour_of(cx, notes, &realm.colour);
        let area = Arc::new(area);
        let clip = notes.defs.add_clip(Arc::clone(&area))?;
        let band = Quanta((2.0 * BAND_MU * QUANTA_PER_MU as f64).round() as i64);
        let rings =
            Item::Path { geom: Arc::new(realm.intent.clone()), style: PathStyle::Stroke { width: band }, paint: Paint::Solid(toned(colour, BAND_TONE)) };
        items.push(Item::Path { geom: area, style: PathStyle::Fill, paint: Paint::Solid(toned(colour, FILL_TONE)) });
        items.push(group(Some(clip), vec![rings]));
    }
    let owned = MultiPolygon::new(owned);
    if ring_bounds(&owned).is_some_and(|b| b.intersects(&cx.region))
        && let Some(Some(clip)) = land::land_clip(cx, notes, work)?
    {
        let ink = notes.colours.role(lay.kind, Role::Ink);
        items.push(group(Some(clip), vec![Item::Path { geom: Arc::new(owned), style: PathStyle::Fill, paint: Paint::Solid(ink) }]));
    }
    if !items.is_empty() {
        // The items, the paths inside the band's and borders' groups, and the realm's own group.
        notes.count_items(steps(items.len()).saturating_add(3), work)?;
        lay.items.push(group(None, items));
    }
    Ok(())
}

/// One edge of the layer's realms, by its ends in order: the first and last realm (in drawing
/// order) that have it, and how many times it occurs.
#[derive(Clone, Copy, Debug)]
struct Edge {
    first: usize,
    last: usize,
    count: u32,
}

/// The border bands of the realms drawn in `core`, each in the group of the realm that draws it
/// (see the [module](self) docs).
fn borders(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, core: CoreKind, work: &mut Work<'_>) -> Result<BTreeMap<ObjectId, Vec<Polygon>>, DeriveError> {
    let mut realms: Vec<(ObjectId, &Realm)> = Vec::new();
    for id in visible_in(cx, core, work)? {
        if let Some(Payload::Realm(r)) = cx.map.object(id).map(|o| o.payload()) {
            realms.push((id, r));
        }
    }
    let total: usize = realms.iter().map(|(_, r)| r.intent.rings().map(|ring| ring.points().len()).sum::<usize>()).fold(0, usize::saturating_add);
    if total > MAX_BORDER_EDGES {
        notes.realms.refuse_border(core, steps(realms.len()), || format!("their borders have {total} edges, more than {MAX_BORDER_EDGES}"));
        return Ok(BTreeMap::new());
    }
    work.spend(steps(total))?;
    ask_room(work, || 512.0 * total as f64)?;
    let mut edges: BTreeMap<(P, P), Edge> = BTreeMap::new();
    for (k, (_, realm)) in realms.iter().enumerate() {
        for ring in realm.intent.rings() {
            for (a, b) in ring.edges() {
                let key = if a <= b { (a, b) } else { (b, a) };
                edges
                    .entry(key)
                    .and_modify(|e| {
                        e.last = k;
                        e.count = e.count.saturating_add(1);
                    })
                    .or_insert(Edge { first: k, last: k, count: 1 });
            }
        }
    }
    // An edge one realm has twice lies inside it.
    edges.retain(|_, e| !(e.first == e.last && e.count > 1));
    let mut around: BTreeMap<P, Vec<P>> = BTreeMap::new();
    for &(a, b) in edges.keys() {
        around.entry(a).or_default().push(b);
        around.entry(b).or_default().push(a);
    }
    for next in around.values_mut() {
        next.sort_unstable();
    }
    let key = |a: P, b: P| if a <= b { (a, b) } else { (b, a) };
    let degree = |p: P| around.get(&p).map_or(0, Vec::len);
    let mut done: BTreeSet<(P, P)> = BTreeSet::new();
    let mut chains: Vec<(usize, Vec<P>)> = Vec::new();
    // Open chains from every end or junction first, then the closed ones, each from its smallest
    // vertex toward its smaller neighbour.
    for pass in [false, true] {
        for (&v, next) in &around {
            if !pass && degree(v) == 2 {
                continue;
            }
            for &w in next {
                if done.contains(&key(v, w)) {
                    continue;
                }
                let Some(owner) = edges.get(&key(v, w)).map(|e| e.last) else { continue };
                done.insert(key(v, w));
                let mut chain = vec![v, w];
                let (mut prev, mut at) = (v, w);
                while degree(at) == 2 {
                    let Some(&n) = around.get(&at).and_then(|ns| ns.iter().find(|&&n| n != prev)) else { break };
                    if done.contains(&key(at, n)) || edges.get(&key(at, n)).map(|e| e.last) != Some(owner) {
                        break;
                    }
                    done.insert(key(at, n));
                    chain.push(n);
                    (prev, at) = (at, n);
                }
                chains.push((owner, chain));
            }
        }
    }
    let near = grown(cx.region, (BORDER_MU * QUANTA_PER_MU as f64).ceil() as i64 + 1);
    let style = RouteStyle { casing: Mu(0.0), fill: Mu(BORDER_MU), dash: None };
    let step_limit = fantasymapcraft_lines::MAX_STEPS;
    let mut out: BTreeMap<ObjectId, Vec<Polygon>> = BTreeMap::new();
    for (owner, chain) in chains {
        if !GridRect::bounding(chain.iter().copied()).is_some_and(|b| b.intersects(&near)) {
            continue;
        }
        let Some(&(id, _)) = realms.get(owner) else { continue };
        let mut start = 0;
        while start + 1 < chain.len() {
            let end = (start + step_limit).min(chain.len());
            let piece = chain.get(start..end).unwrap_or_default();
            work.spend(steps(piece.len()))?;
            ask_room(work, || 3072.0 * piece.len() as f64)?;
            match fantasymapcraft_lines::route(piece, &style, &cx.limits, &super::lines::budget()) {
                Ok(r) => {
                    work.spend(vertices(&r.fill))?;
                    out.entry(id).or_default().extend(r.fill.polygons().iter().cloned());
                }
                Err(e) => notes.realms.refuse_border(core, 1, || e.message().english()),
            }
            start = end - 1;
        }
    }
    Ok(out)
}
