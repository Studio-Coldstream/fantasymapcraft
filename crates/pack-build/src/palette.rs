//! Palettes: a mode's colours as numbers, and the checks that keep a map readable ([`check`]; R4 plan §3.7.3, E7). It
//! reads the palette `pack` reads, whoever made it: packtool authors ours in Oklab, from theme files of its own.
//!
//! **The relations** ([`Relation`]), each against a floor stated here, never in the theme file, so
//! a theme cannot lower it; the role pairs per mode are [`Rules::of`]:
//!
//! - every role of the mode is painted (coverage);
//! - WCAG 2.2 contrast (relative luminance, §1.4.3 and §1.4.11): each label colour on each surface
//!   it is set on at least [`LABEL`] without a halo, and on the mode's halo colour at least
//!   [`LABEL`] with one; each mark a reader must find (a coast, a wall, a door, a town: the
//!   graphical objects §1.4.11 calls controls) at least [`CONTROL`] on its ground;
//! - colour-vision separation: the tints of each group (a world's realm bands and biomes; a city's
//!   areas and roofs; a battle map's floors) pairwise at least [`FLOOR`] apart in Oklab ΔE, seen
//!   normally and under protanopia, deuteranopia and tritanopia, simulated with the severity-1.0
//!   matrices of Machado, Oliveira and Fernandes, "A Physiologically-based Model for Simulation of
//!   Color Vision Deficiency", IEEE TVCG 15(6), 2009, applied to linear sRGB and clamped;
//! - print without colour: in the print mapping, the same groups pairwise either have different
//!   patterns or greys at least [`PRINT_STEP`] apart in Oklab lightness; and the label and mark
//!   pairs hold their contrast in the print greys as well.
//!
//! **Surfaces as drawn.** A colour is measured where the map shows it ([`Surface`]), in `derive`'s
//! order: World's layers draw paper, land, water, terrain, places, realms, then names (`doc`'s
//! `CoreKind` order), and a realm fills its area at `FILL_TONE`, then strokes its band at
//! `BAND_TONE` over the area (`derive/src/build/realms.rs`, `draw`), each composited source-over in
//! sRGB as `render` blends. So names are held on the land, forests, mountain shade and paper, and
//! on every realm's area and band over each of those; towns are held under every realm's area.
//! What cannot be held is **shown, not held**, with its numbers ([`not_held`]): names over a
//! crown's shade side (darker than black can clear), towns under a band, and the realms' areas
//! apart from one another (eight 30 % washes cannot all clear the floor in every view; realms are
//! held apart at their bands, where two meet across their ink border). And the Print palette is
//! held for its mapping but not yet drawn grey: `derive` draws a pattern paint in a stand-in.
//!
//! The arithmetic is `+ − × ÷` only, roots by Newton's method ([`root`]), so the sRGB bytes a theme
//! gives are the same on every target, as a derived pack file's must be (rule 6).

use fantasymapcraft_derive::build::{BAND_TONE, FILL_TONE};
use fantasymapcraft_pack::{Colour, Mode, Paint, Palette, Role};

/// A label's least contrast on its ground, and on its halo (WCAG 2.2 §1.4.3, AA).
pub const LABEL: f64 = 4.5;
/// A mark's least contrast on its ground (WCAG 2.2 §1.4.11).
pub const CONTROL: f64 = 3.0;
/// The least Oklab ΔE between two tints of a group, in each view: about two and a half times
/// the Oklab difference a viewer just notices side by side (≈ 0.02), so neighbours read as
/// different at a glance, not only under study.
pub const FLOOR: f64 = 0.05;
/// The least Oklab lightness step between two greys of a group that share a pattern (or have
/// none): twice [`FLOOR`], since print has no hue to help and cheap printers band greys.
pub const PRINT_STEP: f64 = 0.10;
/// The roles a theme may give an `alpha`: those `pack` lets a palette paint translucent by design
/// (`pack::TRANSLUCENT`). Battle's grid (05-themes §4.3: "present but quiet"; derive draws no
/// grid yet) is held to no relation; Battle's cast shadow (D125) is measured as it lies over the
/// floors (see [`Rules::of`]). Realms are drawn translucent by `derive` at its own tones
/// (`FILL_TONE`, `BAND_TONE`), which the checks apply; a palette alpha would scale them
/// unmeasured, so it is refused there too.
pub const TRANSLUCENT: &[Role] = fantasymapcraft_pack::TRANSLUCENT;
/// The World roles a theme may also give an `alpha` (gap 2 of the pencil note, D141, as D125 did
/// for Battle's `shadow`): the pencil's smudge, the `shade` that overlapping bands build into a
/// gradient. It is measured as it lies over the land ([`seen_of`]); `pack` already lets a World
/// palette carry an alpha.
pub const SMUDGES: &[Role] = &[Role::Shade];

/// The roles a theme may paint with a pattern instead of a colour: World's shading (Pencil's Ink
/// stipple, D142), which the relations do not measure and labels and marks do not stand on
/// unhaloed. A pattern on any other role would skip its contrast checks, so it is refused.
pub const PATTERNED: &[Role] = &[Role::Shade];

/// Whether a `mode` palette may paint `role` with a pattern ([`PATTERNED`], World only).
pub fn patterned(mode: Mode, role: Role) -> bool {
    mode == Mode::World && PATTERNED.contains(&role)
}

/// Whether a `mode` palette may paint `role` with an alpha: [`TRANSLUCENT`] and World's [`SMUDGES`].
pub fn translucent(mode: Mode, role: Role) -> bool {
    TRANSLUCENT.contains(&role) || (mode == Mode::World && SMUDGES.contains(&role))
}
/// How a colour is seen: normally, or as the three dichromacies simulate it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Normal,
    Protan,
    Deutan,
    Tritan,
}

impl View {
    pub const ALL: [View; 4] = [View::Normal, View::Protan, View::Deutan, View::Tritan];

    pub fn name(self) -> &'static str {
        match self {
            View::Normal => "normal vision",
            View::Protan => "protanopia",
            View::Deutan => "deuteranopia",
            View::Tritan => "tritanopia",
        }
    }

    /// Machado et al. 2009, severity 1.0 (see the [module](self) docs), on linear sRGB.
    fn matrix(self) -> Option<[[f64; 3]; 3]> {
        match self {
            View::Normal => None,
            View::Protan => Some([[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]]),
            View::Deutan => Some([[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.011820, 0.042940, 0.968881]]),
            View::Tritan => Some([[1.255528, -0.076749, -0.178779], [-0.078411, 0.930809, 0.147602], [0.004733, 0.691367, 0.303900]]),
        }
    }

    /// `rgb` (linear sRGB) as this view sees it, clamped to the display.
    pub fn see(self, rgb: [f64; 3]) -> [f64; 3] {
        let Some(m) = self.matrix() else { return rgb };
        m.map(|row| (row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2]).clamp(0.0, 1.0))
    }
}

/// The `n`th root of `x ≥ 0` by Newton's method from above, in `+ − × ÷` only (so every target
/// gives the same bits): it stops when a step no longer decreases.
pub fn root(x: f64, n: u32) -> f64 {
    if x <= 0.0 || !x.is_finite() {
        return 0.0;
    }
    let pow = |y: f64, k: u32| (0..k).fold(1.0, |p, _| p * y);
    let mut y = x.max(1.0);
    for _ in 0..400 {
        let next = ((n - 1) as f64 * y + x / pow(y, n - 1)) / n as f64;
        if next >= y {
            break;
        }
        y = next;
    }
    y
}

/// An sRGB channel byte as linear light (IEC 61966-2-1).
pub fn linear(c: u8) -> f64 {
    let s = c as f64 / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        // ((s + 0.055) / 1.055)^2.4 = x² · (x^⅕)²
        let x = (s + 0.055) / 1.055;
        let fifth = root(x, 5);
        x * x * fifth * fifth
    }
}

/// Linear light as an sRGB channel, 0 to 255 unrounded (may lie outside when out of gamut).
pub fn encode(l: f64) -> f64 {
    let s = if l <= 0.0031308 {
        12.92 * l
    } else {
        // 1.055 · l^(1/2.4) − 0.055, l^(1/2.4) = (l^(1/12))⁵
        let r = root(l, 12);
        1.055 * (r * r * r * r * r) - 0.055
    };
    s * 255.0
}

/// A colour's linear sRGB.
pub fn rgb(c: Colour) -> [f64; 3] {
    [linear(c.0[0]), linear(c.0[1]), linear(c.0[2])]
}

/// WCAG relative luminance of linear sRGB.
pub fn luminance(rgb: [f64; 3]) -> f64 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

/// WCAG contrast ratio of two colours, 1 to 21.
pub fn contrast(a: Colour, b: Colour) -> f64 {
    let (la, lb) = (luminance(rgb(a)), luminance(rgb(b)));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Linear sRGB to Oklab.
pub fn oklab(rgb: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = rgb;
    let l = root(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b, 3);
    let m = root(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b, 3);
    let s = root(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b, 3);
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

/// Oklab to linear sRGB (outside 0 to 1 when out of gamut).
pub fn from_oklab([lightness, a, b]: [f64; 3]) -> [f64; 3] {
    let cube = |x: f64| x * x * x;
    let l = cube(lightness + 0.3963377774 * a + 0.2158037573 * b);
    let m = cube(lightness - 0.1055613458 * a - 0.0638541728 * b);
    let s = cube(lightness - 0.0894841775 * a - 1.2914855480 * b);
    [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    ]
}

/// The colour `view` shows for `c`, as sRGB bytes (for the sheet).
pub fn seen(c: Colour, view: View) -> Colour {
    let [r, g, b] = view.see(rgb(c)).map(|l| encode(l).round().clamp(0.0, 255.0) as u8);
    Colour([r, g, b, c.0[3]])
}

/// Oklab ΔE between two colours as `view` sees them.
pub fn delta_e(a: Colour, b: Colour, view: View) -> f64 {
    let (p, q) = (oklab(view.see(rgb(a))), oklab(view.see(rgb(b))));
    let d = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
    root(d[0] * d[0] + d[1] * d[1] + d[2] * d[2], 2)
}

/// The Oklab lightness of a print grey.
pub fn grey_lightness(grey: u8) -> f64 {
    oklab([linear(grey); 3])[0]
}

/// `top` over `under`, source-over in sRGB bytes (a translucent role on its ground).
pub fn over(top: Colour, under: Colour) -> Colour {
    let a = top.0[3] as f64 / 255.0;
    let mix = |i: usize| (top.0[i] as f64 * a + under.0[i] as f64 * (1.0 - a)).round() as u8;
    Colour([mix(0), mix(1), mix(2), 255])
}

/// Where a colour is seen: a role's paint with the washes `derive` draws over it, in order
/// (each a role at a tone, a fraction of its opacity), composited source-over in sRGB as `render`
/// blends. A realm's area is its colour at `FILL_TONE` over what lies under it, and its band the
/// same colour at `BAND_TONE` over the area (`derive/src/build/realms.rs`, `draw`: the area is
/// filled, then the band stroked inside the area's clip).
#[derive(Clone, Debug, PartialEq)]
pub struct Surface {
    pub base: Role,
    pub washes: Vec<(Role, f64)>,
}

impl Surface {
    pub fn solid(base: Role) -> Surface {
        Surface { base, washes: Vec::new() }
    }

    /// `realm`'s area over `under`.
    pub fn area(realm: Role, under: Role) -> Surface {
        Surface { base: under, washes: vec![(realm, FILL_TONE)] }
    }

    /// `realm`'s band over its area over `under`.
    pub fn band(realm: Role, under: Role) -> Surface {
        Surface { base: under, washes: vec![(realm, FILL_TONE), (realm, BAND_TONE)] }
    }

    /// The colour seen, given each role's colour.
    pub fn in_(&self, paint: impl Fn(Role) -> Option<Colour>) -> Option<Colour> {
        let mut seen = paint(self.base)?;
        for &(role, tone) in &self.washes {
            let c = paint(role)?;
            seen = over(Colour([c.0[0], c.0[1], c.0[2], (c.0[3] as f64 * tone).round() as u8]), seen);
        }
        Some(seen)
    }

    /// Every role it is made of, the base first.
    pub fn roles(&self) -> Vec<Role> {
        let mut roles = vec![self.base];
        roles.extend(self.washes.iter().map(|&(r, _)| r).filter(|r| *r != self.base));
        roles.dedup();
        roles
    }

    /// The colour seen with `base` painted `instead` (black, to ask whether any colour would clear).
    pub fn in_with(&self, paint: impl Fn(Role) -> Option<Colour>, instead: Colour) -> Option<Colour> {
        let base = self.base;
        self.in_(|r| if r == base { Some(instead) } else { paint(r) })
    }

    /// How a mark's ground is named: `forest`, `forest under realm_3's area`, `… band`.
    pub fn under_name(&self) -> String {
        match self.washes.as_slice() {
            [] => self.base.to_string(),
            [(r, _)] => format!("{} under {r}'s area", self.base),
            [(r, _), ..] => format!("{} under {r}'s band", self.base),
        }
    }

    /// How reports and sheets name it: `forest`, `realm_3 area over forest`, `realm_3 band over forest`.
    pub fn name(&self) -> String {
        match self.washes.as_slice() {
            [] => self.base.to_string(),
            [(r, _)] => format!("{r} area over {}", self.base),
            [(r, _), ..] => format!("{r} band over {}", self.base),
        }
    }
}

/// A label colour on a surface. With `if_clear`, it is held where the colours clear the floor and
/// otherwise shown, not held, with its numbers and whether black would clear it ([`not_held`]).
#[derive(Clone, Debug)]
pub struct Label {
    pub text: Role,
    pub on: Surface,
    pub if_clear: bool,
}

/// A mark a reader must find, seen on its ground (each under the same washes); `if_clear` as for
/// [`Label`].
#[derive(Clone, Debug)]
pub struct Mark {
    pub mark: Surface,
    pub ground: Surface,
    pub if_clear: bool,
}

impl Label {
    pub fn name(&self) -> String {
        format!("{} on {}", self.text, self.on.name())
    }
}

impl Mark {
    pub fn name(&self) -> String {
        format!("{} on {}", self.mark.base, self.ground.under_name())
    }
}

/// A group of surfaces that must stay apart, and what it is called.
#[derive(Clone, Debug)]
pub struct Group {
    pub name: &'static str,
    pub members: Vec<Surface>,
    /// Why the group is shown on the sheet but not held, if it is not.
    pub not_held: Option<&'static str>,
}

/// What a mode's palettes are held to (see the [module](self) docs).
#[derive(Clone, Debug)]
pub struct Rules {
    pub labels: Vec<Label>,
    /// What labels are haloed in.
    pub halo: Role,
    pub controls: Vec<Mark>,
    /// Tints that must stay apart (and groups only shown, with the reason).
    pub groups: Vec<Group>,
}

use Role as R;

const BIOMES: [Role; 8] = [R::BiomeGrass, R::BiomeForest, R::BiomeFarmland, R::BiomeMarsh, R::BiomeDesert, R::BiomeHighland, R::BiomeTundra, R::BiomeWaste];
const REALMS: [Role; 8] = [R::Realm1, R::Realm2, R::Realm3, R::Realm4, R::Realm5, R::Realm6, R::Realm7, R::Realm8];

/// Why the realms' areas are shown but not held.
pub const AREAS_NOT_HELD: &str = "eight areas at the 30 % fill tone cannot all be 0.05 apart in every view (a search over the \
     whole sRGB gamut found 0.048 at best); realms are held where they meet, at their bands";
/// Why a label surface held where it clears is not held: only a darker ink would clear it.
pub const LABEL_DARKER_INK: &str = "only an ink darker than this one clears 4.5:1 there (black's ratio is shown): the owner's choice of ink; \
     until then the halo carries these names";
/// Why a label surface held where it clears is not held: no ink would.
pub const LABEL_NO_INK: &str = "no ink clears 4.5:1 there, black included; the halo carries these names";
/// Why a town held where it clears is not held: only a darker town colour would.
pub const MARK_DARKER: &str = "only a darker town colour clears 3:1 there (black's ratio is shown); a town is also found by its name";
/// Why a town held where it clears is not held: no colour would.
pub const MARK_NONE: &str = "no town colour clears 3:1 there, black included (what lies over it covers too much); a town is found by its name";
/// Why the water's edge on grass, held where it clears, is not held: only a darker edge would clear it.
pub const BANK_DARKER: &str = "only a darker bank clears 3:1 there (black's ratio is shown); water on grass is found by its blue, held apart from the \
     grass in every view";
/// Why it is not held where no edge would clear it.
pub const BANK_NONE: &str = "no bank clears 3:1 there, black included; water on grass is found by its blue, held apart from the grass in every view";
/// Why stone props are shown beside grass but not held apart from it.
pub const STONE_ON_GRASS: &str = "stone props are found by their ink outline and cast shadow, not by their grey: the owner's choice of green (D327)";
/// Why a colour palette's patterned role is not measured (see [`not_held`]).
pub const PATTERN_NOT_MEASURED: &str = "a pattern has no one colour to measure, and derive cannot draw one yet (issue #216, FL1); \
     labels on it carry the halo";
/// Why the Print palette is not yet drawn grey (see [`not_held`]).
pub const PRINT_NOT_DRAWN_GREY: &str = "derive cannot draw a pattern paint yet: it draws a realm's in its stand-in colour \
     (FALLBACK_REALMS) and other patterned roles not at all, until it draws a pattern in its role's grey (issue #216)";

/// World. The layers draw paper, land, water, terrain, places, realms, then names (doc's
/// `CoreKind` order), so a realm's area and band lie over the land, the terrain's forests and
/// mountain shade and the places' towns, and names over all of them; borders are the layer's ink.
/// Names are held on the land, forests, mountain shade and paper, on the sea, on each realm's
/// area over each of those and on its band over them and over a crown's shade side; halo in the
/// paper role (05 §4.1). Names on a crown's shade side, bare or under a realm's area, are shown. Realms are told apart where
/// they meet, at their bands; their areas are shown, not held.
fn world() -> Rules {
    let terrain = [R::Ground, R::Forest, R::Shade];
    let label = |on, if_clear| Label { text: R::Ink, on, if_clear };
    let mut labels: Vec<Label> = terrain.iter().chain([&R::Paper]).chain(&BIOMES).map(|&g| label(Surface::solid(g), false)).collect();
    labels.push(Label { text: R::WaterInk, on: Surface::solid(R::Sea), if_clear: false });
    labels.push(label(Surface::solid(R::ForestShade), true));
    let town = |mark, ground, if_clear| Mark { mark, ground, if_clear };
    let mut controls = vec![
        Mark { mark: Surface::solid(R::Ink), ground: Surface::solid(R::Sea), if_clear: false },
        town(Surface::solid(R::Settlement), Surface::solid(R::Ground), false),
    ];
    // Towns lie on the land or on the terrain over it (places above terrain).
    for under in [R::Forest, R::Shade, R::ForestShade] {
        controls.push(town(Surface::solid(R::Settlement), Surface::solid(under), true));
    }
    for realm in REALMS {
        for under in terrain.into_iter().chain([R::ForestShade]) {
            labels.push(label(Surface::area(realm, under), under == R::ForestShade));
            labels.push(label(Surface::band(realm, under), false));
        }
        for under in terrain.into_iter().chain([R::ForestShade]) {
            let (mark, ground) = (Surface::area(realm, R::Settlement), Surface::area(realm, under));
            controls.push(town(mark, ground, under != R::Ground));
            let (mark, ground) = (Surface::band(realm, R::Settlement), Surface::band(realm, under));
            controls.push(town(mark, ground, true));
        }
    }
    let land = || std::iter::once(Surface::solid(R::Ground));
    Rules {
        labels,
        halo: R::Paper,
        controls,
        groups: vec![
            Group { name: "realm bands", members: land().chain(REALMS.map(|r| Surface::band(r, R::Ground))).collect(), not_held: None },
            Group { name: "biomes", members: [R::Ground, R::Sea, R::Forest, R::Shade].map(Surface::solid).to_vec(), not_held: None },
            Group { name: "biome colours", members: land().chain(BIOMES.map(Surface::solid)).collect(), not_held: None },
            Group { name: "realm areas", members: land().chain(REALMS.map(|r| Surface::area(r, R::Ground))).collect(), not_held: Some(AREAS_NOT_HELD) },
        ],
    }
}

/// The pairs of a mode with no washes: labels, marks on grounds, groups.
fn plain(labels: &[(Role, Role)], halo: Role, controls: &[(Role, Role)], groups: &[(&'static str, &[Role])]) -> Rules {
    Rules {
        labels: labels.iter().map(|&(text, on)| Label { text, on: Surface::solid(on), if_clear: false }).collect(),
        halo,
        controls: controls.iter().map(|&(m, g)| Mark { mark: Surface::solid(m), ground: Surface::solid(g), if_clear: false }).collect(),
        groups: groups.iter().map(|&(name, roles)| Group { name, members: roles.iter().map(|&r| Surface::solid(r)).collect(), not_held: None }).collect(),
    }
}

impl Rules {
    pub fn of(mode: Mode) -> Rules {
        match mode {
            Mode::World => world(),
            // Street, district and water names; the vocabulary has one label colour (`ink`).
            // Buildings must be found on ground and street; banks are inked over water.
            Mode::City => plain(
                &[(R::Ink, R::Ground), (R::Ink, R::Street), (R::Ink, R::Water), (R::Ink, R::Green), (R::Ink, R::Quay), (R::Ink, R::Landmark)],
                R::Street,
                &[(R::RoofTile, R::Ground), (R::RoofSlate, R::Ground), (R::RoofTile, R::Street), (R::RoofSlate, R::Street), (R::Ink, R::Water)],
                &[("areas", &[R::Ground, R::Street, R::Water, R::Green, R::Quay]), ("roofs", &[R::RoofTile, R::RoofSlate, R::Landmark])],
            ),
            // Room numbers and notes on stone and timber floors, haloed in the wall cap's colour
            // (the vocabulary has no halo role). Walls, doors, the water's edge and marked traps
            // must be found on both floors. The grid is quiet by design and is not held to 3:1.
            // A prop's wood stays apart from both floors, and a cast shadow from the floor it
            // falls on (D125): seen in every view and in print. Grass (`green`, D314) is held as the floors are, but
            // where the owner's deeper green (D327) leaves it to what is drawn: beside timber ([`DRAWN_APART`]), under
            // stone props and at a pool's bank, each shown with its numbers. A crown (`forest`, D338) stands on grass and over
            // floors, timber and pools, and is told from each, and its shaded side from its lit one; a bare tree is told from it by shape.
            Mode::Battle => battle(plain(
                &[(R::Ink, R::Floor), (R::Ink, R::Planks), (R::Ink, R::Green)],
                R::WallCap,
                &[
                    (R::Wall, R::Floor),
                    (R::Wall, R::Planks),
                    (R::WallCap, R::Wall),
                    (R::WallCap, R::Surround),
                    (R::Door, R::Floor),
                    (R::Door, R::Planks),
                    (R::WaterEdge, R::Floor),
                    (R::Accent, R::Floor),
                    (R::Accent, R::Planks),
                    (R::Wall, R::Green),
                    (R::Door, R::Green),
                    (R::Accent, R::Green),
                ],
                &[
                    ("floors", &[R::Floor, R::Planks, R::Green, R::Water, R::Surround]),
                    ("wood on the floors", &[R::Wood, R::Planks, R::Floor]),
                    ("wood on grass", &[R::Wood, R::Green]),
                    ("crowns on grass", &[R::Forest, R::Green]),
                    ("crowns over the floors", &[R::Forest, R::Floor]),
                    ("crowns over timber", &[R::Forest, R::Planks]),
                    ("crowns over water", &[R::Forest, R::Water]),
                    ("crowns, lit and in shade", &[R::Forest, R::ForestShade]),
                ],
            )),
        }
    }
}

/// Battle's rules with its shadows: a cast shadow over each floor stays apart from that floor. And what grass is shown with, not
/// held to: stone props on it, and water's edge where it does not clear.
fn battle(mut rules: Rules) -> Rules {
    rules.controls.push(Mark { mark: Surface::solid(R::WaterEdge), ground: Surface::solid(R::Green), if_clear: true });
    let stone = [R::Stone, R::Green].map(Surface::solid).to_vec();
    rules.groups.push(Group { name: "stone on grass", members: stone, not_held: Some(STONE_ON_GRASS) });
    for (floor, name) in [(R::Floor, "a shadow on flagstones"), (R::Planks, "a shadow on timber"), (R::Green, "a shadow on grass")] {
        let shadowed = Surface { base: floor, washes: vec![(R::Shadow, 1.0)] };
        rules.groups.push(Group { name, members: vec![Surface::solid(floor), shadowed], not_held: None });
    }
    rules
}

/// A relation a palette is held to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relation {
    Coverage,
    Label,
    Halo,
    Control,
    Separation,
    Print,
}

impl Relation {
    pub fn name(self) -> &'static str {
        match self {
            Relation::Coverage => "every role of the mode is painted",
            Relation::Label => "labels on their grounds, without a halo",
            Relation::Halo => "labels on their halo",
            Relation::Control => "marks on their grounds",
            Relation::Separation => "tints apart in every view",
            Relation::Print => "print greys and patterns distinct",
        }
    }
}

/// A relation broken: by which palette and roles, in which view, by how much.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub relation: Relation,
    pub palette: String,
    pub roles: Vec<Role>,
    /// What was measured, in words: `ink on realm_1 band over forest`.
    pub what: String,
    pub view: Option<View>,
    pub value: f64,
    pub needed: f64,
}

impl std::fmt::Display for Finding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({}): {}", self.relation.name(), self.palette, self.what)?;
        if let Some(v) = self.view {
            write!(f, ", {}", v.name())?;
        }
        match self.relation {
            Relation::Coverage => write!(f, " not painted"),
            Relation::Label | Relation::Halo | Relation::Control => write!(f, " {:.2}:1, needs {:.1}:1", self.value, self.needed),
            Relation::Separation => write!(f, " ΔE {:.3}, needs {:.2}", self.value, self.needed),
            Relation::Print => write!(f, " one pattern and greys {:.3} apart in lightness, needs {:.2}", self.value, self.needed),
        }
    }
}

/// A role's colour in `p`, if it paints it with one (alpha kept).
pub fn colour_of(p: &Palette, role: Role) -> Option<Colour> {
    match p.paint(role) {
        Some(Paint::Colour(c)) => Some(*c),
        _ => None,
    }
}

/// A role's colour in `p` as the relations measure it: [`colour_of`], but a World smudge
/// ([`SMUDGES`]) with an alpha as it lies over the land (`ground`), where terrain is drawn.
pub fn seen_of(p: &Palette, role: Role) -> Option<Colour> {
    let c = colour_of(p, role)?;
    if p.mode == Mode::World && SMUDGES.contains(&role) && c.0[3] < 255 { Some(over(c, colour_of(p, Role::Ground)?)) } else { Some(c) }
}

/// Holds `colour` (and its Print palette) to every held relation; the findings, empty when it
/// passes. What is shown but not held is [`not_held`].
pub fn check(colour: &Palette, print: Option<&Palette>) -> Vec<Finding> {
    let rules = Rules::of(colour.mode);
    let mut out = Vec::new();
    let id = colour.id.to_string();
    for &role in colour.mode.roles().iter().filter(|r| colour.paint(**r).is_none()) {
        let what = role.to_string();
        out.push(Finding { relation: Relation::Coverage, palette: id.clone(), roles: vec![role], what, view: None, value: 0.0, needed: 0.0 });
    }
    // Contrast in colour, then in print: the Print palette's greys, or the print mapping's when
    // the theme has no Print look (they are the same mapping; the Print palette is checked as made).
    let printed = print.unwrap_or(colour);
    let name = if print.is_some() { printed.id.to_string() } else { format!("{id}, print mapping") };
    let in_colour = |r| seen_of(colour, r);
    let in_grey = |r| grey_of(printed, r);
    // A surface held where it clears is held only when it clears; otherwise [`not_held`] lists it.
    let sets: [(String, &Paints); 2] = [(id.clone(), &in_colour), (name, &in_grey)];
    for (name, paint) in sets {
        let mut ratio = |relation, roles: Vec<Role>, what: String, top: Option<Colour>, under: Option<Colour>, needed, if_clear: bool| {
            if let (Some(t), Some(u)) = (top, under) {
                let value = contrast(over(t, u), u);
                if value < needed && !if_clear {
                    out.push(Finding { relation, palette: name.clone(), roles, what, view: None, value, needed });
                }
            }
        };
        for l in &rules.labels {
            let roles = std::iter::once(l.text).chain(l.on.roles()).collect();
            ratio(Relation::Label, roles, l.name(), paint(l.text), l.on.in_(paint), LABEL, l.if_clear);
        }
        for text in rules.labels.iter().map(|l| l.text).collect::<std::collections::BTreeSet<_>>() {
            let what = format!("{text} on its halo ({})", rules.halo);
            ratio(Relation::Halo, vec![text, rules.halo], what, paint(text), paint(rules.halo), LABEL, false);
        }
        for m in &rules.controls {
            let mut roles = m.mark.roles();
            roles.extend(m.ground.roles().into_iter().filter(|r| !roles.contains(r)).collect::<Vec<_>>());
            ratio(Relation::Control, roles, m.name(), m.mark.in_(paint), m.ground.in_(paint), CONTROL, m.if_clear);
        }
    }
    for group in rules.groups.iter().filter(|g| g.not_held.is_none()) {
        for (i, a) in group.members.iter().enumerate() {
            for b in &group.members[i + 1..] {
                if outlined(colour, group, a, b) {
                    continue;
                }
                let roles = vec![a.washes.first().map_or(a.base, |w| w.0), b.washes.first().map_or(b.base, |w| w.0)];
                let what = format!("{} / {}", a.name(), b.name());
                if let (Some(ca), Some(cb)) = (a.in_(in_colour), b.in_(in_colour)) {
                    for view in View::ALL.into_iter().filter(|&v| !drawn_apart(colour, group, a, b, v)) {
                        let value = delta_e(ca, cb, view);
                        if value < FLOOR {
                            out.push(Finding {
                                relation: Relation::Separation,
                                palette: id.clone(),
                                roles: roles.clone(),
                                what: what.clone(),
                                view: Some(view),
                                value,
                                needed: FLOOR,
                            });
                        }
                    }
                }
                out.extend(print_apart(printed, a, b, &roles, &what));
            }
        }
    }
    out
}

/// What is shown but not held, with what was measured: one line each. `roles` names the roles
/// it concerns where that is a list (the Print palette's patterned roles).
#[derive(Clone, Debug, PartialEq)]
pub struct NotHeld {
    pub what: String,
    pub measured: String,
    pub why: &'static str,
    pub roles: Vec<Role>,
}

impl std::fmt::Display for NotHeld {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {} ({})", self.what, self.measured, self.why)
    }
}

/// `lo to hi`, or one number when they agree.
fn span((lo, hi): (f64, f64)) -> String {
    if (hi - lo).abs() < 0.005 { format!("{lo:.2}") } else { format!("{lo:.2} to {hi:.2}") }
}

/// Surfaces held where they clear that do not, gathered by why: (what, ratio, black's ratio).
fn uncleared(found: Vec<(String, f64, f64)>, needed: f64, kind: &str, darker: &'static str, none: &'static str) -> Vec<NotHeld> {
    let mut out = Vec::new();
    for (why, by_black) in [(darker, true), (none, false)] {
        let some: Vec<&(String, f64, f64)> = found.iter().filter(|(_, r, b)| *r < needed && (*b >= needed) == by_black).collect();
        let Some(first) = some.first() else { continue };
        let range = |f: fn(&(String, f64, f64)) -> f64| some.iter().map(|x| f(x)).fold((f64::MAX, 0.0_f64), |(lo, hi), v| (lo.min(v), hi.max(v)));
        let what = if some.len() == 1 { format!("{kind} {}", first.0) } else { format!("{} {kind}s such as {}", some.len(), first.0) };
        let measured = format!("{}:1; black would reach {}:1 (needs {needed}:1)", span(range(|x| x.1)), span(range(|x| x.2)));
        out.push(NotHeld { what, measured, why, roles: Vec::new() });
    }
    out
}

/// The one pair a palette may leave unseparated, and only by giving both roles the same colour
/// and the same print grey and pattern: World's land and tree crowns, for a theme whose crowns are
/// outlines on the paper (Pencil's), told from the land by their line, not a fill. Any other pair,
/// or crowns merely close to the land, is held as before.
pub const OUTLINED: (&str, Role, Role) = ("biomes", Role::Ground, Role::Forest);
/// Why [`OUTLINED`] is shown, not held, when a palette uses it.
pub const OUTLINED_WHY: &str = "the crowns are paper-white outlines on the land, told apart by their line rather than a fill (this pair only)";

/// The one pair of floors a palette may leave to what is drawn on them, in the two views without red or green only, and only by giving
/// each a print pattern of its own: Battle's timber and grass, told there by the boards and the tufts. Between timber and flagstones no
/// green is told from both by its colour alone in those views, but for one paler than either (D327: the owner chose the deeper green).
/// By who sees all colours, or no blue, they are held apart as before.
pub const DRAWN_APART: (&str, Role, Role) = ("floors", Role::Planks, Role::Green);
/// Why [`DRAWN_APART`] is shown, not held, where a palette uses it.
pub const DRAWN_APART_WHY: &str = "to who sees no red or no green, grass and timber are told apart by the tufts and the boards drawn on them, not by \
     their colour: the owner's choice of green (D327; this pair only)";

/// Whether `a` and `b` of `group` are [`DRAWN_APART`]'s pair, `view` one of its two and their print patterns their own.
pub fn drawn_apart(p: &Palette, group: &Group, a: &Surface, b: &Surface, view: View) -> bool {
    let (name, x, y) = DRAWN_APART;
    let solid = |s: &Surface, r: Role| *s == Surface::solid(r);
    let pattern = |r| p.print(r).and_then(|g| g.pattern.as_ref());
    p.mode == Mode::Battle
        && group.name == name
        && matches!(view, View::Protan | View::Deutan)
        && ((solid(a, x) && solid(b, y)) || (solid(a, y) && solid(b, x)))
        && pattern(x).is_some()
        && pattern(y).is_some()
        && pattern(x) != pattern(y)
}

/// Whether `a` and `b` of `group` are [`OUTLINED`]'s pair and `p` paints both alike, in colour
/// and in print.
fn outlined(p: &Palette, group: &Group, a: &Surface, b: &Surface) -> bool {
    let (name, x, y) = OUTLINED;
    let solid = |s: &Surface, r: Role| *s == Surface::solid(r);
    group.name == name
        && ((solid(a, x) && solid(b, y)) || (solid(a, y) && solid(b, x)))
        && p.mode == Mode::World
        && p.paint(x).is_some()
        && p.paint(x) == p.paint(y)
        && p.print(x) == p.print(y)
}

/// What the theme's palettes are shown with but not held to (see [`Rules`]), each with its
/// numbers: the surfaces held where they clear that do not, split by whether black would clear
/// them; groups shown only; and, when the Print palette paints a role with a pattern, that it is
/// not yet drawn grey.
pub fn not_held(colour: &Palette, print: Option<&Palette>) -> Vec<NotHeld> {
    let rules = Rules::of(colour.mode);
    let printed = print.unwrap_or(colour);
    let black = Colour([0, 0, 0, 255]);
    let mut out = Vec::new();
    let in_colour = |r| seen_of(colour, r);
    let in_grey = |r| grey_of(printed, r);
    let sets: [(&str, &Paints); 2] = [("", &in_colour), (" in print", &in_grey)];
    for (suffix, paint) in sets {
        let labels = rules
            .labels
            .iter()
            .filter(|l| l.if_clear)
            .filter_map(|l| {
                let g = l.on.in_(paint)?;
                Some((format!("{}{suffix}", l.name()), contrast(paint(l.text)?, g), contrast(black, g)))
            })
            .collect();
        out.extend(uncleared(labels, LABEL, "label", LABEL_DARKER_INK, LABEL_NO_INK));
        let marks = rules
            .controls
            .iter()
            .filter(|m| m.if_clear)
            .filter_map(|m| {
                let g = m.ground.in_(paint)?;
                Some((format!("{}{suffix}", m.name()), contrast(m.mark.in_(paint)?, g), contrast(m.mark.in_with(paint, black)?, g)))
            })
            .collect();
        let (darker, none) = if colour.mode == Mode::Battle { (BANK_DARKER, BANK_NONE) } else { (MARK_DARKER, MARK_NONE) };
        out.extend(uncleared(marks, CONTROL, "mark", darker, none));
    }
    let (_, x, y) = DRAWN_APART;
    if let (Some(g), Some(cx), Some(cy)) = (rules.groups.iter().find(|g| g.name == DRAWN_APART.0), in_colour(x), in_colour(y)) {
        let (a, b) = (Surface::solid(x), Surface::solid(y));
        let below = |v: &View| drawn_apart(colour, g, &a, &b, *v) && delta_e(cx, cy, *v) < FLOOR;
        let close: Vec<String> = View::ALL.into_iter().filter(below).map(|v| format!("{} {:.3}", v.name(), delta_e(cx, cy, v))).collect();
        if !close.is_empty() {
            let measured = format!("ΔE {} (needs {FLOOR})", close.join(", "));
            out.push(NotHeld { what: format!("{} {x} / {y}", g.name), measured, why: DRAWN_APART_WHY, roles: vec![x, y] });
        }
    }
    let (_, x, y) = OUTLINED;
    if let Some(g) = rules.groups.iter().find(|g| g.name == OUTLINED.0)
        && outlined(colour, g, &Surface::solid(x), &Surface::solid(y))
    {
        let measured = format!("{} paints {x} and {y} alike", colour.id);
        out.push(NotHeld { what: format!("{} {x} / {y}", g.name), measured, why: OUTLINED_WHY, roles: vec![x, y] });
    }
    for g in rules.groups.iter() {
        let Some(why) = g.not_held else { continue };
        let tints: Vec<Colour> = g.members.iter().filter_map(|m| m.in_(in_colour)).collect();
        let closest: Vec<String> = View::ALL
            .iter()
            .map(|&v| {
                let d = tints.iter().enumerate().flat_map(|(i, a)| tints[i + 1..].iter().map(move |b| delta_e(*a, *b, v))).fold(f64::MAX, f64::min);
                format!("{} {d:.3}", v.name())
            })
            .collect();
        let measured = format!("closest ΔE {} (needs {FLOOR})", closest.join(", "));
        out.push(NotHeld { what: g.name.to_owned(), measured, why, roles: Vec::new() });
    }
    let patterned: Vec<&str> = colour.roles.iter().filter(|(_, paint)| matches!(paint, Paint::Pattern(_))).map(|(r, _)| r.as_str()).collect();
    if !patterned.is_empty() {
        let measured = format!("{} paints {} with patterns; not measured", colour.id, patterned.join(", "));
        out.push(NotHeld { what: "patterns".into(), measured, why: PATTERN_NOT_MEASURED, roles: Vec::new() });
    }
    if let Some(p) = print {
        let roles: Vec<Role> = p.roles.iter().filter(|(_, paint)| matches!(paint, Paint::Pattern(_))).map(|(&r, _)| r).collect();
        if !roles.is_empty() {
            let names: Vec<&str> = roles.iter().map(|r| r.as_str()).collect();
            let measured = format!("{} paints {} with patterns; held for its print mapping, not yet drawn grey", p.id, names.join(", "));
            out.push(NotHeld { what: "print".into(), measured, why: PRINT_NOT_DRAWN_GREY, roles });
        }
    }
    out
}

/// Each role's colour, as a function (a palette's colours or its print greys).
type Paints<'a> = dyn Fn(Role) -> Option<Colour> + 'a;

/// A role's print grey in `p`, as a colour.
pub fn grey_of(p: &Palette, role: Role) -> Option<Colour> {
    p.print(role).map(|g| Colour([g.grey, g.grey, g.grey, 255]))
}

/// A finding if `a` and `b` print alike in `p`: one pattern (or none) and greys (as seen, with
/// their washes) too close in lightness. A surface's pattern is its top role's.
fn print_apart(p: &Palette, a: &Surface, b: &Surface, roles: &[Role], what: &str) -> Option<Finding> {
    let lightness = |s: &Surface| s.in_(|r| grey_of(p, r)).map(|c| grey_lightness(c.0[0]));
    let value = (lightness(a)? - lightness(b)?).abs();
    let top = |s: &Surface| s.washes.last().map_or(s.base, |w| w.0);
    let (pa, pb) = (&p.print(top(a))?.pattern, &p.print(top(b))?.pattern);
    (pa == pb && value < PRINT_STEP).then(|| Finding {
        relation: Relation::Print,
        palette: p.id.to_string(),
        roles: roles.to_vec(),
        what: what.to_owned(),
        view: None,
        value,
        needed: PRINT_STEP,
    })
}
