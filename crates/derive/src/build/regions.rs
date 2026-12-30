//! Painted regions: fills of the detailed outline, the coast treatment (R5 CO1b, D187) and the
//! water line (moved from `build.rs`; the body of the region arm).

use std::sync::Arc;

use fantasymapcraft_base::{Explain, ObjectId, Quanta};
use fantasymapcraft_brush::BrushError;
use fantasymapcraft_brush_model::{Outline, Painted};
use fantasymapcraft_geom::{Account, GridRect, MultiPolygon, Ring};
use fantasymapcraft_region::{CoastTreatment, Lod as EdgeLod, Meter, Treated, treat_in, treated_in};

use super::coast::{GivenCoast, GivenFor, fits_flat, flat_budget};
use super::given::GivenSet;
use super::kept::WaterKey;
use super::plumbing::{Cx, Layer, Notes, drawn_outline, group, grown, ring_bounds, scan_outline, steps, vertices, water_layer};
use super::{Notice, Role};
use crate::list::{ClipRef, Item, Paint, PathStyle};
use crate::painted::{Found, water};
use crate::{DeriveError, Work};

/// Draws one painted region of the layer `lay` into its items and consequence groups.
pub(super) fn draw(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>, id: ObjectId, painted: &Painted) -> Result<(), DeriveError> {
    let outline = &painted.outline;
    // With brushes, the detail may reach past the outline: culled on the result.
    let bounds = scan_outline(outline, work)?;
    if cx.brushes.is_none() && !bounds.is_some_and(|b| grown(b, lay.water_reach.max(lay.coast_reach)).intersects(&cx.region)) {
        return Ok(());
    }
    let mut found = Found::default();
    let mut plain: Option<String> = None;
    // A consequence set given for this land (#328), taken when made for its edge as drawn and this
    // layer's look (`build/given.rs`). One whose whole treatment was refused (its budget or step
    // cap) is not taken: the region's own `treat_in` pays only for the coast near it and may draw
    // its part, as with nothing given.
    let mut given_set: Option<&GivenSet> = None;
    // Whether a host's list draws the land from a rough edge given for it.
    let mut rough = false;
    let drawn: Arc<MultiPolygon> = match cx.brushes {
        Some(b) => {
            // R5 LI3's seam: the detail is worked out once per build and shared with the land rivers
            // and realms are drawn against (`build/land.rs`).
            let detail = super::land::detail(cx, notes, work, id, painted, b)?;
            if let (Some(lands), Some(edge), Some(set)) = (cx.lands, &detail.key, &lay.set) {
                given_set = lands.set(id).filter(|g| g.key().is(edge, set) && (cx.host || !matches!(g.coast(), Some(Err(_)))));
                notes.lands_used.entry(id).or_default().set = given_set.is_some();
            }
            rough = cx.host && detail.refused.is_none() && notes.lands_used.get(&id).is_some_and(|u| u.edge);
            found.refused = detail.refused_brushes;
            found.plain = detail.plain;
            plain = detail.refused;
            detail.drawn
        }
        None => {
            notes.colours.notices.insert(Notice::FlatRegions { layer: lay.kind });
            drawn_outline(outline, work)?
        }
    };
    notes.brushes_refused(&found.refused);
    if let Some((treatment, shallows)) = lay.coast
        && !drawn.is_empty()
    {
        // Its ink lies within its reach of the coast: with no edge of the coast within twice that
        // of the region, none of it shows here, so it is not worked out (as the water line, #337).
        let near = grown(cx.region, lay.coast_reach.saturating_mul(2));
        if drawn.rings().flat_map(Ring::edges).any(|(p, q)| GridRect::new(p, q).intersects(&near)) {
            work.spend(vertices(&drawn))?;
            // The level of detail the edges are drawn at (full for export) thins its lines too.
            let lod = cx.brushes.map_or(EdgeLod::FULL, |b| b.edge_lod);
            // Charged to this derivation's work as it goes, before each stage where it can be
            // counted ahead, so what the budget has left (or a cancel) stops it there, paid for.
            // Worked out from the coast near the region (`region::treat_in`): a tile pays for the
            // coast near it, not the whole coast, and draws what the whole coast draws there; an
            // export whose region holds the land (grown by the treatment's margin) draws the whole
            // coast's treatment, uncut (cut to the map near its edge).
            // A treatment given ahead is taken where it was made from what this one would be
            // made from (`build/coast.rs`), cut as `treat_in` would cut its own.
            let mut meter = Metered::within(cx, notes, work);
            let treated = treated_here(cx, (id, outline, given_set, rough), &drawn, &treatment, lod, &mut meter);
            if let Some(e) = meter.stopped {
                return Err(e);
            }
            match treated {
                // Left out by a list that draws only what is given: said when the host said why.
                Ok(Here::Left(Left::Unsaid)) => {}
                Ok(Here::Left(Left::Refused(why))) => {
                    let entry = notes.coast_left_out.entry(lay.kind).or_insert((0, why));
                    entry.0 = entry.0.saturating_add(1);
                }
                Ok(Here::Left(Left::NearLimits)) => {
                    let count = notes.coast_near_limits.entry(lay.kind).or_insert(0);
                    *count = count.saturating_add(1);
                }
                Ok(Here::Drawn(treated)) => {
                    let ink = *lay.line_ink.get_or_insert_with(|| match water_layer(cx.map.kind()) {
                        Some(w) => notes.colours.role(w, Role::Ink),
                        None => notes.colours.role(lay.kind, Role::Ink),
                    });
                    let shown = treated.areas().filter_map(|a| ring_bounds(a)).reduce(GridRect::union).is_some_and(|b| b.intersects(&cx.region));
                    if treated.coarsened > 0 {
                        plain = plain.or_else(|| Some("its coast treatment is drawn coarser than its style asks, to stay within its budget".to_owned()));
                    }
                    let parts = super::coast::coast_item_count(&treated);
                    if shown && parts > 0 {
                        // Its items (an `Arc` of each part's area) and their group charged and
                        // counted once, before they are made.
                        notes.count_items(steps(parts).saturating_add(1), work)?;
                        let items = super::coast::coast_items(&treated, &super::coast::CoastPaints { ink, shallows: shallows.unwrap_or(ink) });
                        notes.keep_treated(&items);
                        // River mouths cut its inked lines as they cut the water line (D189): the
                        // ripples and hatching in a group of their own, clipped; the shallows run
                        // on into the mouth, unclipped, below. With no mouth near, one group.
                        let inked = treated.hatching.iter().chain(&treated.ripples).filter_map(|l| ring_bounds(&l.ink)).reduce(GridRect::union);
                        let cut = match inked {
                            Some(b) => super::lines::coast_cut(cx, notes, work, id, b)?,
                            None => None,
                        };
                        let bands = super::coast::band_item_count(&treated);
                        match cut {
                            Some(c) if bands < items.len() => {
                                let mut lines = items;
                                let shallows = lines.drain(..bands).collect::<Vec<_>>();
                                if !shallows.is_empty() {
                                    notes.count_items(1, work)?;
                                    lay.lines.push(group(lay.kind, id, true, shallows));
                                }
                                lay.lines.push(clipped(group(lay.kind, id, true, lines), c));
                            }
                            // Under the water line, which is drawn over the shallows.
                            _ => lay.lines.push(group(lay.kind, id, true, items)),
                        }
                    }
                }
                Err(e) => plain = plain.or_else(|| Some(format!("its coast treatment could not be drawn ({})", e.message().english()))),
            }
        }
    }
    if let Some(style) = lay.water_style
        && !drawn.is_empty()
    {
        work.spend(vertices(&drawn))?;
        // The line lies within its distance of the coast and its ink within its reach of that
        // (`lay.water_reach`, distance and width): with no edge of the coast within twice that of
        // the region, none of it shows here, so it is not worked out (#337).
        let near = grown(cx.region, lay.water_reach.saturating_mul(2));
        let shows = drawn.rings().flat_map(Ring::edges).any(|(p, q)| GridRect::new(p, q).intersects(&near));
        let line = match given_set.and_then(GivenSet::water) {
            _ if !shows => Ok(Arc::new(MultiPolygon::empty())),
            Some(given) => given.clone(),
            None => {
                let budget = cx.settings.set_budget.water;
                let make = || water(&drawn, &style, &cx.limits, &budget).map(Arc::new);
                match cx.given.and_then(|g| g.sheets()) {
                    Some(kept) => kept.water(WaterKey { land: Arc::clone(&drawn), style, limits: cx.limits, budget }, make),
                    None => make(),
                }
            }
        };
        match line {
            Ok(line) if let Some(bounds) = ring_bounds(&line).filter(|b| grown(*b, lay.water_reach).intersects(&cx.region)) => {
                // R5 LI3's seam: river mouths cut out of the coast's line (`build/lines.rs`).
                let mouths = super::lines::coast_cut(cx, notes, work, id, grown(bounds, lay.water_reach))?;
                notes.count_items(2, work)?;
                let colour = *lay.line_ink.get_or_insert_with(|| match water_layer(cx.map.kind()) {
                    Some(w) => notes.colours.role(w, Role::Ink),
                    None => notes.colours.role(lay.kind, Role::Ink),
                });
                let width = Quanta((style.width * 1024.0).round().max(1.0) as i64);
                let path = Item::Path { geom: line, style: PathStyle::Stroke { width }, paint: Paint::Solid(colour) };
                let line = group(lay.kind, id, true, vec![path]);
                lay.lines.push(match mouths {
                    Some(c) => clipped(line, c),
                    None => line,
                });
            }
            Ok(_) => {}
            Err(e) => plain = plain.or_else(|| Some(format!("its water line could not be drawn ({})", e.message().english()))),
        }
    }
    if let Some(why) = plain.or(found.plain) {
        notes.plain_by(lay.kind, why);
    }
    if ring_bounds(&drawn).is_some_and(|b| b.intersects(&cx.region)) {
        notes.count_items(2, work)?;
        let own = cx.map.object(id).filter(|_| water_layer(cx.map.kind()) == Some(lay.kind));
        let own = own.and_then(|o| super::looks::line_colour(&o.content().style, lay.kind, Role::Fill));
        let paint = own.map_or_else(|| *lay.fill.get_or_insert_with(|| Paint::Solid(notes.colours.fill(lay.kind))), Paint::Solid);
        lay.items.push(group(lay.kind, id, false, vec![Item::Path { geom: drawn, style: PathStyle::Fill, paint }]));
    }
    Ok(())
}

/// What [`treated_here`] gives: the treatment to draw, or none, with why when the host said why
/// (a list that draws only what is given: `build/coast.rs`).
enum Here {
    Drawn(Treated),
    Left(Left),
}

/// Why a list of only given treatments leaves a land's out.
enum Left {
    /// None given yet: the host says so itself.
    Unsaid,
    /// Refused by the host, for this reason.
    Refused(String),
    /// Given, but the land lies within its reach of the edge of the map's limits.
    NearLimits,
}

/// The treatment of object `id`'s land as drawn, `drawn` (from its stored `outline`), in the region
/// built: the one given for it when it was made from the same, cut to the region, else worked out
/// (`region::treat_in`); in a flat list that draws only what is given, never worked out but left
/// out. In a painted list, the treatment of the consequence set `set` given for it (its key
/// checked by the caller, and one refused whole never taken), cut to the region; worked out near
/// the map's limits, as a flat list's. In a host's list, never worked out: a land drawn `rough`
/// has the treatment of the set given for its edge, any other the one given for the stored
/// outline.
fn treated_here(
    cx: &Cx<'_, '_>,
    (id, outline, set, rough): (ObjectId, &Outline, Option<&GivenSet>, bool),
    drawn: &MultiPolygon,
    t: &CoastTreatment,
    lod: EdgeLod,
    meter: &mut dyn Meter,
) -> Result<Here, BrushError> {
    // A host's list (#328) draws only treatments given, as a flat list that draws only what is
    // given: a rough land's made from its edge, so its ripples follow the coast drawn.
    if cx.host && rough {
        return Ok(match set.and_then(GivenSet::coast) {
            Some(Ok(given)) => treated_in(given, cx.region, meter)?.map_or(Here::Left(Left::NearLimits), Here::Drawn),
            Some(Err(why)) => Here::Left(Left::Refused(why.message().english())),
            None => Here::Left(Left::Unsaid),
        });
    }
    if cx.host {
        let given = cx.given.and_then(|g| g.for_outline(id, outline));
        return Ok(match given {
            Some(GivenFor::Coast(g)) if fits_flat(g, outline, t, &cx.limits) => match treated_in(g.given(), cx.region, meter)? {
                Some(treated) => Here::Drawn(treated),
                None => Here::Left(Left::NearLimits),
            },
            Some(GivenFor::Refused(why)) => Here::Left(Left::Refused(why.to_owned())),
            _ => Here::Left(Left::Unsaid),
        });
    }
    // A painted list's lands are worked out at its settings (the defaults but when given lands).
    let budget = if cx.brushes.is_some() { cx.settings.set_budget.treatment } else { flat_budget() };
    if let Some(Ok(given)) = set.and_then(GivenSet::coast)
        && let Some(treated) = treated_in(given, cx.region, meter)?
    {
        return Ok(Here::Drawn(treated));
    }
    // Only a flat list draws the land a given treatment is made from, its stored outline's region.
    if cx.brushes.is_none()
        && let Some(given) = cx.given
    {
        // The one test a host reads too (`GivenCoasts::for_land`): a flat list draws at full
        // detail (`lod` is the full level here) under the map's limits (`cx.limits`).
        let fits = |g: &GivenCoast| fits_flat(g, outline, t, &cx.limits);
        match given.for_outline(id, outline) {
            Some(GivenFor::Coast(g)) if fits(g) => match treated_in(g.given(), cx.region, meter)? {
                Some(treated) => return Ok(Here::Drawn(treated)),
                None if given.only() => return Ok(Here::Left(Left::NearLimits)),
                None => {}
            },
            Some(GivenFor::Refused(why)) if given.only() => return Ok(Here::Left(Left::Refused(why.to_owned()))),
            // None given, or one given for this outline but made otherwise (a host's
            // `GivenCoasts::for_land` reads it as missing, so it works it out again).
            _ if given.only() => return Ok(Here::Left(Left::Unsaid)),
            _ => {}
        }
    }
    Ok(Here::Drawn(treat_in(drawn, cx.region, t, lod, &cx.limits, &budget, meter)?))
}

/// `group` drawn in `clip` (a river mouth's cut out of a coast's lines).
fn clipped(group: Item, clip: ClipRef) -> Item {
    match group {
        Item::Group { layer, object, consequence, opacity, items, .. } => Item::Group { layer, object, consequence, opacity, clip: Some(clip), items },
        other => other,
    }
}

/// A treatment's [`Meter`] on a derivation's [`Work`]: the error that stopped it, kept for the
/// derivation to return (over its budget, or cancelled). Past `left` steps of its own it says no
/// without charging, so the treatment alone is refused (`LandSettings::coast_steps`); past its
/// run's byte account's cap (`LandSettings::coast_bytes`, #673), `geom` refuses it the same way.
pub(super) struct Metered<'w, 'a> {
    work: &'w mut Work<'a>,
    pub(super) stopped: Option<DeriveError>,
    left: u64,
    account: Account,
}

impl<'w, 'a> Metered<'w, 'a> {
    pub(super) fn new(work: &'w mut Work<'a>, steps: u64, bytes: u64) -> Self {
        Metered { work, stopped: None, left: steps, account: Account::new(bytes) }
    }

    /// The meter of a treatment the build works out: its settings' steps, and what the treatments
    /// the list already keeps leave of its settings' bytes, so however many coasts a map has,
    /// their treatments together stay within them.
    pub(super) fn within(cx: &Cx<'_, '_>, notes: &Notes<'_>, work: &'w mut Work<'a>) -> Self {
        Metered::new(work, cx.settings.coast_steps, cx.settings.coast_bytes.saturating_sub(notes.treated_bytes))
    }
}

impl Meter for Metered<'_, '_> {
    fn spend(&mut self, steps: u64) -> bool {
        if steps > self.left {
            return false;
        }
        match self.work.spend(steps) {
            Ok(()) => {
                self.left -= steps;
                // A refusal that work side by side ran into is gone once it goes on, one after another.
                self.stopped = None;
                true
            }
            Err(e) => {
                self.stopped = Some(e);
                false
            }
        }
    }

    fn reserve(&mut self, _steps: u64) -> bool {
        // The byte account bounds the operation; what it gives is charged once it has run.
        self.spend(0)
    }

    fn settle(&mut self, _reserved: u64, made: u64) -> bool {
        self.spend(made)
    }

    fn at_once(&self) -> usize {
        super::coast::treatment_threads()
    }

    fn refund(&mut self, steps: u64) {
        self.left = self.left.saturating_add(steps);
        self.work.refund(steps);
    }

    fn account(&mut self) -> Option<&mut Account> {
        Some(&mut self.account)
    }
}
