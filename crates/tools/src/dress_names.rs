//! The settlements and names of `world.dress` (R5.7): where `worldgen::dress_land` says, each
//! settlement as a symbol placed in the Places layer, and each name as a label in the Names layer,
//! then the names arranged as `label.arrange` does (D203), so none covers another or a town.
//!
//! A city, a town and a village take the slots `settlement.city`, `settlement.town` and
//! `settlement.village`; a settlement's object is called by its name. Settlements' names take the
//! text style `names.default` (villages `names.small`), ranges' and forests' `names.region`, and
//! waters' and rivers' `names.water`. A river's name runs along the middle of its drawn course, on
//! a curve, reading left to right, above the water; the others stand at a point, and are the ones
//! arranged. A slot no loaded pack has, or a style the look does not, is said, and what needs it is
//! left out: nothing stands in for it.
//!
//! All of it is ordinary: symbols to move and labels to edit, rename or delete.

use std::collections::BTreeSet;
use std::sync::Arc;

use fantasymapcraft_base::units::{Mu, QUANTA_PER_MU};
use fantasymapcraft_base::{Arg, Message, ObjectId, Seed};
use fantasymapcraft_doc::{Align, CoreKind, Label, LabelAnchor, LabelOverrides, LineShape, Map, ObjectContent, Payload, SymbolChoice, Xform};
use fantasymapcraft_engine::{Authority, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_pack::{Pack, SlotId};
use fantasymapcraft_worldgen::{Dress, Named, SettlementSize};
use serde_json::{Value, json};

use crate::line::{failed, target_layer};
use crate::symbol::{check_slot, mode_of, seed_for, slot_ref};

/// The names given, and how they were arranged.
pub(crate) struct Placed {
    pub names: Vec<ObjectId>,
    /// `label.arrange`'s outcome over the names at a point.
    pub arranged: Value,
}

fn slot(size: SettlementSize) -> &'static str {
    match size {
        SettlementSize::City => "settlement.city",
        SettlementSize::Town => "settlement.town",
        SettlementSize::Village => "settlement.village",
    }
}

/// How wide a city, a town and a village are drawn on `map` with `packs`, in map units: the widest
/// symbol of each one's slot, its height counted if it is taller than wide, at the Places layer's
/// symbol size; 0 for a slot no pack has. Settlements stand apart by these.
pub(crate) fn widths(map: &Map, packs: &[Arc<Pack>]) -> Result<[Mu; 3], ToolError> {
    let layer = target_layer(map, CoreKind::WorldPlaces, None)?;
    let scale = map.effective_scale(layer, false);
    let mode = mode_of(map.kind());
    Ok([SettlementSize::City, SettlementSize::Town, SettlementSize::Village].map(|size| {
        let widest = packs
            .iter()
            .flat_map(|p| p.symbols())
            .filter(|s| s.mode() == mode && s.slot().as_str() == slot(size))
            .map(|s| {
                let (wide, drawn) = (s.size().x.max(1) as f64, s.info().default_size as f64);
                drawn * (s.size().y as f64 / wide).max(1.0)
            })
            .fold(0.0, f64::max);
        Mu(widest * scale / QUANTA_PER_MU as f64)
    }))
}

/// The settlements of `dress`, shifted by `min`, at the map's symbol size.
pub(crate) fn lay_towns(tx: &mut Tx<'_>, dress: &Dress, min: GridPoint, seed: Seed, notices: &mut Vec<Message>) -> Result<Vec<Option<ObjectId>>, ToolError> {
    // Nothing to place: the Places layer is not touched, so it may be locked.
    if dress.settlements.is_empty() {
        return Ok(Vec::new());
    }
    let map = tx.map()?.clone();
    let core = CoreKind::WorldPlaces;
    let layer = target_layer(&map, core, None)?;
    let mut missing = BTreeSet::new();
    let mut out = Vec::new();
    for (n, s) in dress.settlements.iter().enumerate() {
        let id = SlotId::new(slot(s.size)).map_err(|e| failed(&e))?;
        if check_slot(&map, tx.packs(), &id).is_err() {
            missing.insert(slot(s.size));
            out.push(None);
            continue;
        }
        let xform = Xform::at(GridPoint::new(s.at.x + min.x, s.at.y + min.y));
        let choice = SymbolChoice::Slot { slot: slot_ref(&id)?, variant_seed: seed_for(seed, n) };
        let name = name_of(dress, Named::Settlement(n)).unwrap_or(match s.size {
            SettlementSize::City => "City",
            SettlementSize::Town => "Town",
            SettlementSize::Village => "Village",
        });
        let object = tx.allocate()?;
        let content = ObjectContent::new(name, Payload::Instance { choice, xform, area: None, placement: Default::default() });
        tx.apply(Patch::ObjectInsert { core, layer: Some(layer), id: object, content })?;
        out.push(Some(object));
    }
    for slot in missing {
        notices.push(
            Message::new("No loaded package has a symbol for {slot}, so those settlements were left out, with their names.")
                .with("slot", Arg::Literal(slot.to_owned())),
        );
    }
    Ok(out)
}

fn name_of(dress: &Dress, named: Named) -> Option<&str> {
    dress.names.iter().find(|n| n.named == named).map(|n| n.text.as_str())
}

/// The names of `dress`, shifted by `min`: of the settlements in `towns` that were placed, of the
/// rivers in `rivers` that were drawn, and of the rest; then those at a point arranged.
pub(crate) fn lay_names(
    tx: &mut Tx<'_>,
    authority: &Authority,
    dress: &Dress,
    min: GridPoint,
    towns: &[Option<ObjectId>],
    rivers: &[Option<ObjectId>],
    notices: &mut Vec<Message>,
) -> Result<Placed, ToolError> {
    // Nothing to name: the Names layer is not touched, so it may be locked.
    if dress.names.is_empty() {
        return Ok(Placed { names: Vec::new(), arranged: json!({ "moved": [], "crowded": [] }) });
    }
    let map = tx.map()?.clone();
    let core = CoreKind::WorldNames;
    let layer = target_layer(&map, core, None)?;
    let scale = map.effective_scale(layer, true);
    // The sizes below are of a map whose names are made for the whole page; where they are made for one place among many, these
    // differ less from them.
    let beside = if map.is_fitted() { 1.5 } else { 1.0 };
    let mut missing = BTreeSet::new();
    let (mut names, mut at_point, mut along) = (Vec::new(), Vec::new(), Vec::new());
    for name in &dress.names {
        let size = match name.named {
            Named::Settlement(n) => dress.settlements.get(n).map(|s| s.size),
            _ => None,
        };
        // The style's own size suits a name across a region of a map this large; these are smaller.
        let (style, size_scale) = match (name.named, size) {
            (Named::Settlement(_), Some(SettlementSize::City)) => ("names.default", 0.8),
            (Named::Settlement(_), Some(SettlementSize::Town)) => ("names.default", 0.62),
            (Named::Settlement(_), _) => ("names.small", 0.85),
            (Named::Range | Named::Forest, _) => ("names.region", 0.5),
            (Named::River(_), _) => ("names.water", 0.6),
            (Named::Sea, _) => ("names.water", 0.8),
            (Named::Lake, _) => ("names.water", 0.6),
        };
        let placed = match name.named {
            Named::Settlement(n) => towns.get(n).copied().flatten().is_some(),
            Named::River(n) => rivers.get(n).copied().flatten().is_some(),
            _ => true,
        };
        if !placed {
            continue;
        }
        let Ok(style_ref) = crate::label::style(tx, style) else {
            missing.insert(style);
            continue;
        };
        let at = GridPoint::new(name.at.x + min.x, name.at.y + min.y);
        let mut label = Label {
            text: name.text.clone(),
            style: style_ref,
            anchor: LabelAnchor::Point(at),
            align: Align::Centre,
            overrides: LabelOverrides { size_scale: Some(size_scale * beside), ..LabelOverrides::default() },
            leader: None,
        };
        let river = match name.named {
            Named::River(n) => rivers.get(n).copied().flatten(),
            _ => None,
        };
        let course = match name.named {
            Named::River(n) => dress.rivers.get(n).map(|r| r.steps.iter().map(|p| GridPoint::new(p.x + min.x, p.y + min.y)).collect::<Vec<_>>()),
            _ => None,
        };
        let curved = match (river, &course) {
            (Some(id), Some(course)) => along_river(tx, &mut label, id, course, at, scale)?,
            _ => false,
        };
        label.validate().map_err(|e| failed(&e))?;
        let object = tx.allocate()?;
        tx.apply(Patch::ObjectInsert { core, layer: Some(layer), id: object, content: ObjectContent::new("Label", Payload::Label(label)) })?;
        names.push(object);
        match (curved, river, course) {
            (true, Some(river), Some(course)) => along.push((object, river, course)),
            _ => at_point.push(object.raw()),
        }
    }
    for style in missing {
        notices
            .push(Message::new("The look has no text style {style}, so the names that take it were left out.").with("style", Arg::Literal(style.to_owned())));
    }
    // First the names along rivers, which arranging leaves on their curves, each moved along its own;
    // then the names at a point arranged round them and all else.
    for (object, river, course) in &along {
        if tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        along_clear(tx, *object, *river, course, scale)?;
    }
    let mut arranged = if at_point.is_empty() {
        json!({ "moved": [], "crowded": [] })
    } else {
        let out = crate::label_arrange::arrange(tx, authority, &json!({ "ids": at_point }))?;
        notices.extend(out.notices);
        out.value
    };
    let mut covering = 0u64;
    for (object, _, _) in along {
        let Some(Payload::Label(label)) = tx.map()?.object(object).map(|o| o.payload().clone()) else { continue };
        let covered = covers(tx, object, around(&label))?;
        if covered.0 + covered.1 > 0.0 {
            covering += 1;
            if let Some(crowded) = arranged.get_mut("crowded").and_then(Value::as_array_mut) {
                crowded.push(json!(object.raw()));
            }
        }
    }
    if covering > 0 {
        notices.push(Message::plural(
            "{n} river's name still covers another name or a placed symbol: there is no clear place along its river.",
            "{n} rivers' names still cover other names or placed symbols: there is no clear place along their rivers.",
            covering,
        ));
    }
    Ok(Placed { names, arranged })
}

/// Sets `label` on a curve along the middle of a river's `course` (its steps, not its winding: letters
/// do not bend round meanders), nearest `near`, reading left to right, above the water of river `id` as
/// drawn, meanders and all. False, and the label left at its point, where the course is too short to
/// hold it.
fn along_river(tx: &Tx<'_>, label: &mut Label, id: ObjectId, course: &[GridPoint], near: GridPoint, scale: f64) -> Result<bool, ToolError> {
    let map = tx.map()?;
    let Some(Payload::Line(line)) = map.object(id).map(|o| o.payload()) else { return Ok(false) };
    let LineShape::River { preset, .. } = &line.shape else { return Ok(false) };
    let drawn = crate::line::drawn_river(map, line)?;
    let size = crate::label::effective_size(tx, label, scale)?;
    let mut curve = crate::label_along::along_course(course, Some(near), &label.text, size);
    if curve.len() < 2 || curve.len() > fantasymapcraft_doc::label::MAX_CURVE_POINTS as usize {
        return Ok(false);
    }
    if curve.first().zip(curve.last()).is_some_and(|(a, b)| a.x > b.x) {
        curve.reverse();
    }
    // Above the river where its name is: as far as it wanders, half its width there and a fifth of the letters' size.
    let off = |p: &GridPoint| (i128::from(p.x - near.x)).pow(2) + (i128::from(p.y - near.y)).pow(2);
    let half = drawn.centreline.iter().zip(&drawn.half_widths).min_by_key(|(p, _)| off(p)).map_or(0.0, |(_, h)| h.0 as f64 / QUANTA_PER_MU as f64);
    label.anchor = LabelAnchor::Curve(curve);
    label.overrides.offset_mu = preset.amplitude_mu + half + 0.2 * size;
    Ok(true)
}

/// Where along its course a river's name is tried, as shares of its steps: the middle first, then the
/// quarters, then as near each end as it fits, then between.
const ALONG: [f64; 9] = [0.5, 0.25, 0.75, 0.0, 1.0, 0.4, 0.6, 0.15, 0.85];

/// Moves river name `object` along river `river`'s `course` to the place of [`ALONG`] where it covers
/// least, a place whose bend tears its letters apart, or that is too short for it, coming last: placed symbols first, then other names (those at a point may yet move out of its way),
/// then a fill's symbols (as `label.arrange` counts them least); the first that covers nothing at
/// all ends the search.
fn along_clear(tx: &mut Tx<'_>, object: ObjectId, river: ObjectId, course: &[GridPoint], scale: f64) -> Result<(), ToolError> {
    let Some(original) = tx.map()?.object(object).map(|o| o.content().clone()) else { return Ok(()) };
    let Payload::Label(first) = &original.payload else { return Ok(()) };
    let mut best: Option<([f64; 4], Label)> = None;
    let last = course.len().saturating_sub(1);
    for share in ALONG {
        let Some(&near) = course.get((last as f64 * share).round() as usize) else { continue };
        let mut label = first.clone();
        if share != ALONG[0] && !along_river(tx, &mut label, river, course, near, scale)? {
            continue;
        }
        let mut content = original.clone();
        content.payload = Payload::Label(label.clone());
        let (told, _, _) = crate::label::drawn_alone(tx, object, content.clone())?;
        // One trouble is told of a name: one too long for its stretch may be bent there too.
        let torn = told.iter().any(|n| {
            use fantasymapcraft_derive::Trouble;
            matches!(n, fantasymapcraft_derive::Notice::LabelWarnings { labels, .. } if labels.iter().any(|l| matches!(l.trouble, Trouble::Sharp | Trouble::Long(_))))
        });
        tx.apply(Patch::ObjectReplace { id: object, content })?;
        let (placed, names, soft) = covers(tx, object, around(&label))?;
        // What is worst first.
        let ills = [if torn { 1.0 } else { 0.0 }, placed, names, soft];
        if best.as_ref().is_none_or(|(b, _)| ills.iter().zip(b).find(|(x, y)| x != y).is_some_and(|(x, y)| x < y)) {
            best = Some((ills, label));
        }
        if ills == [0.0; 4] {
            return Ok(());
        }
    }
    let Some((_, label)) = best else { return Ok(()) };
    let mut content = original;
    content.payload = Payload::Label(label);
    tx.apply(Patch::ObjectReplace { id: object, content })?;
    Ok(())
}

/// The part of the map a name on a curve may be drawn in: its curve's box, grown by half its longer
/// side and twice the name's offset from it, on the map.
fn around(label: &Label) -> fantasymapcraft_geom::GridRect {
    let LabelAnchor::Curve(curve) = &label.anchor else { return fantasymapcraft_geom::GridRect::new(GridPoint::new(0, 0), GridPoint::new(0, 0)) };
    let b = fantasymapcraft_geom::GridRect::bounding(curve.iter().copied())
        .unwrap_or(fantasymapcraft_geom::GridRect::new(GridPoint::new(0, 0), GridPoint::new(0, 0)));
    let grow = (b.max().x - b.min().x).max(b.max().y - b.min().y) / 2 + (2.0 * label.overrides.offset_mu * QUANTA_PER_MU as f64) as i64;
    fantasymapcraft_geom::GridRect::new(
        GridPoint::new(b.min().x.saturating_sub(grow), b.min().y.saturating_sub(grow)),
        GridPoint::new(b.max().x.saturating_add(grow), b.max().y.saturating_add(grow)),
    )
}

/// The boxes of what a symbol draws, where it is drawn: of each part's points, without what only lies over its surroundings
/// ([`fantasymapcraft_pack::Mode::laid_over`]: the shadow a prop casts); a stand-in's whole box.
pub(crate) fn inked_parts(def: &fantasymapcraft_derive::SymbolDef, xform: fantasymapcraft_derive::Xform) -> Vec<fantasymapcraft_geom::GridRect> {
    let fantasymapcraft_derive::SymbolDef::Art(symbol) = def else { return vec![crate::interact::select::quad(xform, def.size()).1] };
    let over = symbol.mode().laid_over();
    symbol.parts().iter().filter(|p| !over.contains(&p.role)).filter_map(|p| laid(points(p), xform)).collect()
}

/// The box of what a symbol draws, where it is drawn: its parts' points, not its whole box, which
/// leaves room round them; a stand-in's whole box.
fn inked(def: &fantasymapcraft_derive::SymbolDef, xform: fantasymapcraft_derive::Xform) -> Option<fantasymapcraft_geom::GridRect> {
    let fantasymapcraft_derive::SymbolDef::Art(symbol) = def else { return Some(crate::interact::select::quad(xform, def.size()).1) };
    laid(symbol.parts().iter().flat_map(points), xform)
}

/// The points of a part of a symbol.
fn points(part: &fantasymapcraft_pack::SymbolPart) -> Box<dyn Iterator<Item = &GridPoint> + '_> {
    use fantasymapcraft_pack::symbol::Geometry;
    match &part.geometry {
        Geometry::Fill(region) => Box::new(region.rings().flat_map(|r| r.points())),
        Geometry::Line(line) => Box::new(line.points().iter()),
    }
}

/// The box of `points` through `xform`.
fn laid<'a>(points: impl Iterator<Item = &'a GridPoint>, xform: fantasymapcraft_derive::Xform) -> Option<fantasymapcraft_geom::GridRect> {
    fantasymapcraft_geom::GridRect::bounding(points.map(|p| {
        let [x, y] = xform.apply(p.x as f64, p.y as f64);
        GridPoint::new(x as i64, y as i64)
    }))
}

/// How much name `object`'s letters cover, as drawn: of placed symbols, of other names, and of a
/// fill's symbols; each the area of the boxes' overlaps, in letters' boxes.
fn covers(tx: &Tx<'_>, object: ObjectId, region: fantasymapcraft_geom::GridRect) -> Result<(f64, f64, f64), ToolError> {
    use fantasymapcraft_derive::{Budget, InOrder, Item, LeaveOut, Lod, Partition, View, Work, build_display_list_leaving_out};
    use fantasymapcraft_geom::GridRect;
    let inputs = crate::interact::select::Inputs::of_tx(tx)?;
    let map = inputs.map;
    let view = View { id: inputs.view, map, packs: inputs.packs, fonts: inputs.fonts, workers: &InOrder };
    let mut work = Work::new(Budget::default(), tx.cancel(), tx.progress());
    let refuse = |e: fantasymapcraft_derive::DeriveError| ToolError::from_explain(&e);
    let list = build_display_list_leaving_out(view, inputs.look(), LeaveOut::PICKING, Lod::FULL, region, &Partition::none(), &mut work).map_err(refuse)?.list;
    let (mut own, mut placed, mut names, mut soft): (Vec<GridRect>, Vec<GridRect>, Vec<GridRect>, Vec<GridRect>) = Default::default();
    let mut last = None;
    let mut stack: Vec<(std::slice::Iter<'_, Item>, Option<ObjectId>)> = vec![(list.items().iter(), None)];
    while let Some((items, of)) = stack.last_mut() {
        let of = *of;
        let Some(item) = items.next() else {
            stack.pop();
            continue;
        };
        work.spend(1).map_err(refuse)?;
        match item {
            Item::Group { .. } if item.clips_as_one() => {}
            Item::Group { object: inner, consequence: false, items, .. } => stack.push((items.iter(), inner.or(of))),
            Item::Glyphs { run } if of == Some(object) => own.extend(run.ink().rings().filter_map(|r| GridRect::bounding(r.points().iter().copied()))),
            Item::Glyphs { run } => names.extend(run.ink().rings().filter_map(|r| GridRect::bounding(r.points().iter().copied()))),
            Item::Instance { symbol, xform, .. } => {
                let (Some(def), Some(owner)) = (list.defs().symbol(*symbol), of.and_then(|o| map.object(o))) else { continue };
                let Some(b) = inked(def, *xform) else { continue };
                let found = if crate::object::fill_owner(map, owner).is_some() { &mut soft } else { &mut placed };
                // Of one drawn in pieces, all at one place, the first is the whole.
                if last != Some((owner.id(), *xform)) {
                    found.push(b);
                }
                last = Some((owner.id(), *xform));
            }
            _ => {}
        }
    }
    let overlap = |a: &GridRect, b: &GridRect| {
        let w = (a.max().x.min(b.max().x) - a.min().x.max(b.min().x)).max(0) as f64;
        let h = (a.max().y.min(b.max().y) - a.min().y.max(b.min().y)).max(0) as f64;
        w * h
    };
    let sum = |others: &[GridRect]| own.iter().map(|a| others.iter().map(|b| overlap(a, b)).sum::<f64>()).sum::<f64>();
    Ok((sum(&placed), sum(&names), sum(&soft)))
}
