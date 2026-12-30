//! Biomes (R5 BI1; HP-03; N-W-07): soft-edged areas of ground colour, derived from their stored
//! core and the land, so they follow every land edit with no biome edit.
//!
//! **What is drawn.** In one group clipped to the land as shown (`build/land.rs`: the visible land
//! regions, less visible lakes): the fade, then the core in the full colour. The fade is the land
//! treatment's nested bands ([`fantasymapcraft_region::Shallows`]: the core grown by steps out to the biome's
//! softness, each painted at the opacity that makes the stack of them read as the band's), so it
//! has its level of detail, its locality and its metering; a band to each [`BAND_MU`], at least
//! [`FEW_BANDS`] and at most [`MAX_BANDS`], so no step shows, but none narrower than [`BAND_MIN_MU`]:
//! a softness below that is a hard edge. A fade refused by
//! its budget is left out, its core still drawn, and said ([`Notice::Simplified`]).
//!
//! **Order.** In its user layer a biome is drawn after everything else there (`build.rs`'s walk),
//! so land never covers it whichever came first; among biomes the layer's order holds, a later one
//! fading over an earlier one. It is never land itself.
//!
//! **Colours** as a realm's: the look's palette paints the biome's role; a pattern is drawn in its print grey
//! until patterns are drawn ([`Notice::PatternGrey`]); a role it does not paint gets a stand-in of
//! its own ([`FALLBACK_BIOMES`]), reported ([`Notice::BiomeColour`]).

use std::collections::BTreeSet;
use std::sync::Arc;

use fantasymapcraft_base::{Explain, Mu, ObjectId, QUANTA_PER_MU, Seed};
use fantasymapcraft_brush::BrushError;
use fantasymapcraft_doc::{Biome, LookOverrides, RefId};
use fantasymapcraft_geom::MultiPolygon;
use fantasymapcraft_pack::{Colour, Look, Pack, Paint as PackPaint, Palette, Role as PaintRole};
use fantasymapcraft_region::{CoastTreatment, Lod, MAX_BANDS, Shallows, TreatedBand, treat_in};

use super::Notice;
use super::coast::flat_budget;
use super::land;
use super::plumbing::{Cx, Layer, Notes, ask_room, grown, steps, toned, vertices};
use super::regions::Metered;
use crate::list::{Item, Opacity, Paint, PathStyle};
use crate::{DeriveError, Work};

/// The narrowest band of a fade, in map units; a softness below it is a hard edge.
pub const BAND_MIN_MU: f64 = 0.5;
/// How wide a band of a wide fade is, in map units.
pub const BAND_MU: f64 = 1.5;
/// The bands of a narrow fade, where they are not narrower than [`BAND_MIN_MU`].
pub const FEW_BANDS: f64 = 8.0;

/// The colour roles of biomes, in the order the editor shows them, each with the stand-in of a
/// look that does not paint it: our own choice.
pub const FALLBACK_BIOMES: [(PaintRole, Colour); 8] = [
    (PaintRole::BiomeGrass, Colour([0xb7, 0xbf, 0x82, 0xff])),
    (PaintRole::BiomeForest, Colour([0x8f, 0xa0, 0x6c, 0xff])),
    (PaintRole::BiomeFarmland, Colour([0xd6, 0xc0, 0x66, 0xff])),
    (PaintRole::BiomeMarsh, Colour([0x98, 0xad, 0x98, 0xff])),
    (PaintRole::BiomeDesert, Colour([0xec, 0xcf, 0x8c, 0xff])),
    (PaintRole::BiomeHighland, Colour([0xb9, 0x9f, 0x84, 0xff])),
    (PaintRole::BiomeTundra, Colour([0xe6, 0xe5, 0xda, 0xff])),
    (PaintRole::BiomeWaste, Colour([0xa3, 0x95, 0x8c, 0xff])),
];

/// What a build has found of biomes so far.
#[derive(Clone, Debug, Default)]
pub(super) struct State {
    /// Biome roles drawn in a stand-in colour.
    stand_ins: BTreeSet<String>,
    /// Biome roles painted with a pattern, drawn in their print grey.
    greyed: BTreeSet<PaintRole>,
}

impl State {
    /// What this build reports of biomes.
    pub(super) fn notices(&self) -> impl Iterator<Item = Notice> + '_ {
        let stand_ins = self.stand_ins.iter().map(|role| Notice::BiomeColour { role: role.clone() });
        stand_ins.chain(self.greyed.iter().map(|&role| Notice::PatternGrey { role }))
    }
}

/// What palette `p` paints `role` with: its colour, or a pattern's print grey with the role.
pub(super) fn painted_by(p: &Palette, role: PaintRole) -> Option<(Colour, Option<PaintRole>)> {
    match p.paint(role)? {
        PackPaint::Colour(c) => Some((*c, None)),
        PackPaint::Pattern(_) => crate::pattern_grey(p, role).map(|grey| (grey, Some(role))),
    }
}

/// The colour the ground of biome role `role` (or the plain [`PaintRole::Ground`]) is drawn in, for
/// a swatch or a brush's preview: the map's own (`changes`), the look's, else its stand-in.
pub fn ground_colour(packs: &[Arc<Pack>], look: &Look, changes: &LookOverrides, role: PaintRole) -> Colour {
    let stand_in = FALLBACK_BIOMES.iter().find(|(r, _)| *r == role).map_or(super::FALLBACK_FILL, |(_, c)| *c);
    super::looks::look_palette(packs, look, changes).and_then(|p| painted_by(&p, role)).map_or(stand_in, |(c, _)| c)
}

/// The colour biome role `colour` is painted in, its print grey for a pattern, or its stand-in
/// (each but the first reported).
pub(super) fn colour_of(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, colour: &RefId) -> Colour {
    let known = FALLBACK_BIOMES.iter().find(|(r, _)| r.as_str() == colour.as_str()).copied();
    let painted = known.zip(cx.palette).and_then(|((role, _), p)| painted_by(p, role));
    match painted {
        Some((c, greyed)) => {
            notes.biomes.greyed.extend(greyed);
            c
        }
        None => {
            notes.biomes.stand_ins.insert(colour.as_str().to_owned());
            known.map_or(super::FALLBACK_FILL, |(_, c)| c)
        }
    }
}

/// The bands of a fade `softness` quanta wide; none for a hard edge.
fn bands_of(softness: u32) -> u8 {
    let softness = f64::from(softness) / QUANTA_PER_MU as f64;
    (softness / BAND_MIN_MU).min((softness / BAND_MU).max(FEW_BANDS)).min(f64::from(MAX_BANDS)).floor() as u8
}

/// How strong a biome of `softness` shows `distance` quanta outside its core, 0 to 1: full in the
/// core, then its band's share, as [`fade`]'s stack reads at full detail.
pub(super) fn alpha_at(softness: u32, distance: f64) -> f64 {
    let bands = f64::from(bands_of(softness));
    if distance <= 0.0 {
        return 1.0;
    }
    if bands == 0.0 || distance >= f64::from(softness) {
        return 0.0;
    }
    let band = (distance * bands / f64::from(softness)).ceil().max(1.0);
    (bands + 1.0 - band) / (bands + 1.0)
}

/// The fade around `biome`'s core near the view, outermost band first; none for a hard edge, nor in a list that leaves fades out.
fn fade(cx: &Cx<'_, '_>, notes: &Notes<'_>, work: &mut Work<'_>, biome: &Biome) -> Result<Result<Vec<TreatedBand>, BrushError>, DeriveError> {
    let softness = f64::from(biome.softness) / QUANTA_PER_MU as f64;
    let bands = if cx.leave.fades { 0 } else { bands_of(biome.softness) };
    if bands == 0 {
        return Ok(Ok(Vec::new()));
    }
    // The band at the core reads as a step below the full colour, as each does to the next.
    let opacity = f64::from(bands) / (f64::from(bands) + 1.0);
    let treatment = Shallows::new(Mu(softness), bands, opacity).and_then(|s| CoastTreatment::new(Mu(0.0), None, Some(s), None, Seed(0)));
    let treatment = match treatment {
        Ok(t) => t,
        Err(e) => return Ok(Err(e)),
    };
    let lod = cx.brushes.map_or(Lod::FULL, |b| b.edge_lod);
    let budget = if cx.brushes.is_some() { cx.settings.set_budget.treatment } else { flat_budget() };
    let mut meter = Metered::within(cx, notes, work);
    let treated = treat_in(&biome.area, cx.region, &treatment, lod, &cx.limits, &budget, &mut meter);
    match meter.stopped {
        Some(e) => Err(e),
        None => Ok(treated.map(|t| t.shallows)),
    }
}

/// Draws one biome of the layer `lay` (see the [module](self) docs).
pub(super) fn draw(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>, id: ObjectId, biome: &Biome) -> Result<(), DeriveError> {
    work.spend(steps(biome.area.polygons().len()))?;
    let Some(bounds) = biome.area.bounds() else { return Ok(()) };
    if !grown(bounds, i64::from(biome.softness).saturating_add(1)).intersects(&cx.region) {
        return Ok(());
    }
    // On a map with no land, or none near the view, there is nothing to colour.
    let Some(clip) = land::shown_clip(cx, notes, work)? else { return Ok(()) };
    ask_room(work, || 4096.0 * vertices(&biome.area) as f64)?;
    let bands = match fade(cx, notes, work, biome)? {
        Ok(bands) => bands,
        Err(e) => {
            notes.plain_by(lay.kind, format!("a biome's soft edge could not be drawn ({})", e.message().english()));
            Vec::new()
        }
    };
    let near: Vec<_> = biome.area.polygons().iter().filter(|p| p.outer().bounds().intersects(&cx.region)).cloned().collect();
    let core = MultiPolygon::new(near);
    work.spend(vertices(&core))?;
    let colour = colour_of(cx, notes, &biome.colour);
    let fill = |geom, alpha| Item::Path { geom, style: PathStyle::Fill, paint: Paint::Solid(toned(colour, alpha)) };
    let mut items: Vec<Item> = bands.into_iter().filter(|b| !b.area.is_empty()).map(|b| fill(b.area, b.alpha)).collect();
    notes.keep_treated(&items);
    if !core.is_empty() {
        items.push(fill(Arc::new(core), 1.0));
    }
    if !items.is_empty() {
        notes.count_items(steps(items.len()).saturating_add(1), work)?;
        lay.items.push(Item::Group { layer: lay.kind, object: Some(id), consequence: false, opacity: Opacity::OPAQUE, clip: Some(clip), items });
    }
    Ok(())
}
