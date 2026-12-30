//! The map's look and the overrides on it (R4 K1; themes design §1.4, §1.6; architecture §2.1).
//!
//! **The look, by group.** A [`MapLook`] names one exact look per group, the six groups "Apply
//! only…" offers ([`LookGroup`]): colours, paper and frame, edges, lines, text, symbols. A full
//! apply sets all six to one look; a partial apply sets some, and the others keep theirs. A group
//! left out is the app's default look for the map's kind, but for `text` and `symbols` beside a look that the four others name
//! ([`MapLook::uniform_look`]): that look's pack has no text style, or no symbol, for the map's kind, and is not asked for one. Without
//! that pack a program then knows that nothing of the sort is missing. No group is implied by another: each is
//! stored, hashed and restored on its own. A group names its look by [`PackItemRef`] (pack id and
//! look id); the exact pack (version and content hash) is the map's own entry of that id in
//! `Map::packs`, which every group's pack must be in (checked by every edit and on reading) but
//! for the one look of a map from before K1 (below).
//!
//! **Before K1** a map stored one look reference, `look`, or none. That is the case of a
//! [`MapLook`] whose six groups name one look and that has no overrides ([`MapLook::single`]),
//! or the default ([`MapLook::is_default`]); such a look is still written and hashed exactly as
//! before (`crate::map`, `crate::hash`), so maps from before K1 keep their bytes and hash.
//! Before K1 that reference was opaque: a map could name a look whose pack it did not list, and
//! still be saved and opened. So the single form keeps that meaning on every route, an edit, a
//! journal record and reading alike: its pack need not be listed (resolving it is `pack`'s, as it
//! was). Every other look, a partial apply or any overrides, names only listed packs, whatever
//! route made it; a command that applies one look in full lists its pack as it did before K1. One
//! value, one rule, one written form, whichever route it comes by.
//!
//! **What its own pack has not** comes from the packs the look is filled from, in their order
//! ([`MapLook::filled_from`]), so what a symbol slot or a text style draws is the map's to say, not
//! that of the packs a program happens to have loaded.
//!
//! **Overrides.** [`LookOverrides`] are the map's own changes on top of its look (level 1 of §1.4):
//! a colour per role and the grid's opacity, for now. [`StyleOverrides`] are one object's (level
//! 2; architecture §2.1's `Object::look`, stored as `ObjectContent::style`): a colour per role,
//! so a recoloured symbol changes only its role paints. A label's own size, spacing and offset are
//! its [`crate::LabelOverrides`] (R5 DM2), and an object's or layer's size its own (D181), not
//! repeated here. Deferred, not stored yet: a text style's font or size and a line style per map,
//! a coast treatment's numbers per map or per island.
//!
//! Colours are document-owned values (`doc` names no `pack` type): sRGB with straight alpha, 8
//! bits a channel, as `pack`'s `Colour`; roles are [`RefId`]s, as a realm's colour role is, which
//! `pack` resolves against its fixed role vocabulary (a role it does not know is its refusal).
//!
//! **Status: provisional** (R4 K1, K2). Stored, validated, hashed and journalled. A map whose six
//! groups name one look is drawn in it (`derive::map_look`); one that names different looks for
//! different groups is not drawn yet. Of [`LookOverrides`], the map's own colours are drawn over its
//! look's (`derive::map_colours`); `grid_opacity` is not drawn yet. An object's [`StyleOverrides`]
//! colours are drawn, on placed symbols.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::check::{bounded_list, count, int, stored_struct};
use crate::layer::FULL_OPACITY;
use crate::{DocError, PackItemRef, PackRef, RefId};

/// The most role colours one override list holds: more than every mode's role vocabulary.
pub const MAX_ROLE_COLOURS: u64 = 64;

bounded_list!(max_role_colours, "role colours", MAX_ROLE_COLOURS);

/// The most packs a map's look is filled from ([`MapLook::filled_from`]).
pub const MAX_FILLED_FROM: u64 = 16;

bounded_list!(max_filled_from, "packs a look is filled from", MAX_FILLED_FROM);

/// One colour role painted in another colour: sRGB with straight alpha, 8 bits a channel.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoleColour {
    pub role: RefId,
    pub rgba: [u8; 4],
}

/// `colours` with `role` painted `rgba`, in its place by role (replacing its colour if it had
/// one); refused past [`MAX_ROLE_COLOURS`].
fn with_colour(colours: &[RoleColour], role: RefId, rgba: [u8; 4]) -> Result<Vec<RoleColour>, DocError> {
    let mut out = colours.to_vec();
    match out.binary_search_by(|c| c.role.cmp(&role)) {
        Ok(i) => {
            if let Some(c) = out.get_mut(i) {
                c.rgba = rgba;
            }
        }
        Err(i) => out.insert(i, RoleColour { role, rgba }),
    }
    check_colours(&out)?;
    Ok(out)
}

/// `colours` without `role`.
fn without_colour(colours: &[RoleColour], role: &RefId) -> Vec<RoleColour> {
    colours.iter().filter(|c| &c.role != role).cloned().collect()
}

/// `Ok` if `colours` are at most [`MAX_ROLE_COLOURS`], in increasing role order, each role once.
fn check_colours(colours: &[RoleColour]) -> Result<(), DocError> {
    count("role colours", colours.len(), 0, MAX_ROLE_COLOURS)?;
    if colours.windows(2).all(|w| matches!(w, [a, b] if a.role < b.role)) { Ok(()) } else { Err(DocError::OutOfRange { field: "role colours" }) }
}

stored_struct! {
    /// The map's own changes on top of its look (see the [module](self) docs). Empty by default.
    #[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct LookOverrides via RawLookOverrides = "RawLookOverrides", checked |o| o.validate();
    {
        /// Colour roles painted otherwise than the look's palette paints them: at most
        /// [`MAX_ROLE_COLOURS`], by role, each role once.
        #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_role_colours")]
        #[schemars(length(max = MAX_ROLE_COLOURS))]
        pub colours: Vec<RoleColour>,
        /// The grid's opacity, in percent, 0 to 100; the look's when left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(range(min = 0, max = FULL_OPACITY))]
        pub grid_opacity: Option<u8>,
        /// Text styles whose names have another outline than the look gives them: at most [`MAX_STYLE_OUTLINES`], by style,
        /// each style once.
        #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_style_outlines")]
        #[schemars(length(max = MAX_STYLE_OUTLINES))]
        pub outlines: Vec<StyleOutline>,
    }
}

/// The outline (the halo) of the names in one text style: how wide it is, its colour, or both. One that says neither is refused.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StyleOutline {
    pub style: RefId,
    /// In thousandths of the letters' size (their em): 0 for none, at most [`MAX_OUTLINE`].
    /// The look's when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0, max = MAX_OUTLINE))]
    pub width: Option<u16>,
    /// sRGB with straight alpha, 8 bits a channel; the look's when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<[u8; 4]>,
}

/// The most text styles a map changes the outline of.
pub const MAX_STYLE_OUTLINES: u64 = 64;
/// The widest a style's outline is made: half the letters' size.
pub const MAX_OUTLINE: u16 = 500;

bounded_list!(max_style_outlines, "text style outlines", MAX_STYLE_OUTLINES);

impl LookOverrides {
    fn outline_of(&self, style: &RefId) -> Option<&StyleOutline> {
        self.outlines.iter().find(|o| o.style == *style)
    }

    /// How wide an outline this map gives the names in `style`, in ems; `None` leaves it to the look.
    pub fn outline(&self, style: &RefId) -> Option<f64> {
        self.outline_of(style)?.width.map(|w| f64::from(w) / 1000.0)
    }

    /// The colour this map gives the outline of the names in `style`; `None` leaves it to the look.
    pub fn outline_colour(&self, style: &RefId) -> Option<[u8; 4]> {
        self.outline_of(style)?.colour
    }

    /// These overrides with `style`'s names outlined `width` thousandths of an em wide in `colour`, each as the look has it for
    /// `None`.
    pub fn with_outline(&self, style: &RefId, width: Option<u16>, colour: Option<[u8; 4]>) -> Result<LookOverrides, DocError> {
        let mut outlines: Vec<StyleOutline> = self.outlines.iter().filter(|o| o.style != *style).cloned().collect();
        outlines.extend((width.is_some() || colour.is_some()).then(|| StyleOutline { style: style.clone(), width, colour }));
        outlines.sort();
        let out = LookOverrides { outlines, ..self.clone() };
        out.validate()?;
        Ok(out)
    }

    pub fn validate(&self) -> Result<(), DocError> {
        check_colours(&self.colours)?;
        count("text style outlines", self.outlines.len(), 0, MAX_STYLE_OUTLINES)?;
        if !self.outlines.windows(2).all(|w| matches!(w, [a, b] if a.style < b.style))
            || self.outlines.iter().any(|o| o.width.map_or(o.colour.is_none(), |w| w > MAX_OUTLINE))
        {
            return Err(DocError::OutOfRange { field: "text style outlines" });
        }
        match self.grid_opacity {
            Some(o) => int("grid opacity", o.into(), 0, FULL_OPACITY.into()),
            None => Ok(()),
        }
    }

    /// Whether it changes nothing.
    pub fn is_empty(&self) -> bool {
        self.colours.is_empty() && self.grid_opacity.is_none() && self.outlines.is_empty()
    }

    /// These overrides with `role` painted `rgba` (replacing its colour if it had one), checked:
    /// refused past [`MAX_ROLE_COLOURS`].
    pub fn with_colour(&self, role: RefId, rgba: [u8; 4]) -> Result<LookOverrides, DocError> {
        let out = LookOverrides { colours: with_colour(&self.colours, role, rgba)?, ..self.clone() };
        out.validate()?;
        Ok(out)
    }

    /// These overrides without a colour for `role`.
    pub fn without_colour(&self, role: &RefId) -> LookOverrides {
        LookOverrides { colours: without_colour(&self.colours, role), ..self.clone() }
    }
}

stored_struct! {
    /// One object's own changes on top of the map's look (see the [module](self) docs). Empty by
    /// default.
    #[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct StyleOverrides via RawStyleOverrides = "RawStyleOverrides", checked |o| o.validate();
    {
        /// Colour roles this object paints otherwise: at most [`MAX_ROLE_COLOURS`], by role,
        /// each role once.
        #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_role_colours")]
        #[schemars(length(max = MAX_ROLE_COLOURS))]
        pub colours: Vec<RoleColour>,
    }
}

impl StyleOverrides {
    pub fn validate(&self) -> Result<(), DocError> {
        check_colours(&self.colours)
    }

    /// Whether it changes nothing.
    pub fn is_empty(&self) -> bool {
        self.colours.is_empty()
    }

    /// These overrides with `role` painted `rgba` (replacing its colour if it had one), checked:
    /// refused past [`MAX_ROLE_COLOURS`].
    pub fn with_colour(&self, role: RefId, rgba: [u8; 4]) -> Result<StyleOverrides, DocError> {
        Ok(StyleOverrides { colours: with_colour(&self.colours, role, rgba)? })
    }

    /// These overrides without a colour for `role`.
    pub fn without_colour(&self, role: &RefId) -> StyleOverrides {
        StyleOverrides { colours: without_colour(&self.colours, role) }
    }
}

/// One of the six groups a look is applied by (themes design §1.6, "Apply only…").
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LookGroup {
    /// The palette: role to colour, and its print mapping.
    Colours,
    /// The paper offered by default, frame and ornament presets.
    PaperFrame,
    /// Coast and edge treatments, fills and patterns.
    Edges,
    /// Line styles.
    Lines,
    /// Text styles and font references.
    Text,
    /// The symbol set (slots to symbols).
    Symbols,
}

impl LookGroup {
    /// Every group, in the order a [`MapLook`] stores them.
    pub const ALL: [LookGroup; 6] = [LookGroup::Colours, LookGroup::PaperFrame, LookGroup::Edges, LookGroup::Lines, LookGroup::Text, LookGroup::Symbols];
}

stored_struct! {
    /// The map's look: one exact look per group, and the map's overrides (see the [module](self)
    /// docs). `text` and `symbols` are left out where the look the others name has no text style, or no symbol, of its own.
    #[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct MapLook via RawMapLook = "RawMapLook", checked |l| l.validate();
    {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub colours: Option<PackItemRef>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub paper_frame: Option<PackItemRef>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub edges: Option<PackItemRef>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub lines: Option<PackItemRef>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub text: Option<PackItemRef>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub symbols: Option<PackItemRef>,
        #[serde(default, skip_serializing_if = "LookOverrides::is_empty")]
        pub overrides: LookOverrides,
        /// The packs, in this order, that give a symbol slot or a text style the look's own pack has not: at most
        /// [`MAX_FILLED_FROM`], each once, each in the map's list of packs. With none named (a map from before this was
        /// stored) every loaded pack is asked, in the host's order.
        #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_filled_from")]
        #[schemars(length(max = MAX_FILLED_FROM))]
        pub filled_from: Vec<RefId>,
    }
}

impl MapLook {
    /// All six groups from `look`, no overrides: a full apply, and what a map from before K1 that
    /// named one look holds.
    pub fn uniform(look: PackItemRef) -> MapLook {
        let g = || Some(look.clone());
        MapLook {
            colours: g(),
            paper_frame: g(),
            edges: g(),
            lines: g(),
            text: g(),
            symbols: g(),
            overrides: LookOverrides::default(),
            filled_from: Vec::new(),
        }
    }

    /// The look of `group`, or `None` for the app's default.
    pub fn group(&self, group: LookGroup) -> Option<&PackItemRef> {
        match group {
            LookGroup::Colours => self.colours.as_ref(),
            LookGroup::PaperFrame => self.paper_frame.as_ref(),
            LookGroup::Edges => self.edges.as_ref(),
            LookGroup::Lines => self.lines.as_ref(),
            LookGroup::Text => self.text.as_ref(),
            LookGroup::Symbols => self.symbols.as_ref(),
        }
    }

    /// This look with `group` set to `look` (`None`: the app's default), the others unchanged: a
    /// partial apply of one group.
    pub fn with_group(&self, group: LookGroup, look: Option<PackItemRef>) -> MapLook {
        let mut out = self.clone();
        let slot = match group {
            LookGroup::Colours => &mut out.colours,
            LookGroup::PaperFrame => &mut out.paper_frame,
            LookGroup::Edges => &mut out.edges,
            LookGroup::Lines => &mut out.lines,
            LookGroup::Text => &mut out.text,
            LookGroup::Symbols => &mut out.symbols,
        };
        *slot = look;
        out
    }

    /// The one look the map is drawn in: the one its groups name (whatever the overrides), with `text` and `symbols` or without
    /// (see the [module](self) docs); `None` when two groups differ or another is left out. What a caller that knows one look
    /// per map reads.
    pub fn uniform_look(&self) -> Option<&PackItemRef> {
        let first = self.colours.as_ref()?;
        let same = |g: LookGroup| self.group(g).map_or(matches!(g, LookGroup::Text | LookGroup::Symbols), |l| l == first);
        LookGroup::ALL.iter().all(|&g| same(g)).then_some(first)
    }

    /// The one look of a map from before K1: all six groups the same look, no overrides and no packs named to fill it.
    pub fn single(&self) -> Option<&PackItemRef> {
        let whole = self.text.is_some() && self.symbols.is_some();
        self.uniform_look().filter(|_| whole && self.overrides.is_empty() && self.filled_from.is_empty())
    }

    /// Whether every group is the default, nothing is overridden and no pack is named to fill it: a map with no look.
    pub fn is_default(&self) -> bool {
        LookGroup::ALL.iter().all(|&g| self.group(g).is_none()) && self.overrides.is_empty() && self.filled_from.is_empty()
    }

    pub fn validate(&self) -> Result<(), DocError> {
        self.overrides.validate()?;
        count("packs a look is filled from", self.filled_from.len(), 0, MAX_FILLED_FROM)?;
        let once = self.filled_from.iter().enumerate().all(|(i, p)| !self.filled_from.iter().skip(i + 1).any(|q| p == q));
        if once { Ok(()) } else { Err(DocError::OutOfRange { field: "packs a look is filled from" }) }
    }

    /// `Ok` if every group's pack is one of `packs` (sorted by id, ids unique), or if this is the
    /// one look of a map from before K1 ([`MapLook::single`]), which never had to be listed (see
    /// the [module](self) docs).
    pub fn check_packs(&self, packs: &[PackRef]) -> Result<(), DocError> {
        if self.single().is_some() {
            return Ok(());
        }
        for pack in LookGroup::ALL.iter().filter_map(|&g| self.group(g)).map(|r| &r.pack).chain(&self.filled_from) {
            if packs.binary_search_by(|p| p.id.cmp(pack)).is_err() {
                return Err(DocError::LookPack { pack: pack.clone() });
            }
        }
        Ok(())
    }
}
