//! `sheet palette THEME`: a theme's palettes on one review sheet for the owner, drawn by `render`.
//!
//! **Sections**, top to bottom, each measured as [`palette::check`] measures it and marked "pass"
//! or "FAIL" in words (colour is never the only signal): every role's swatch with its name, sRGB
//! and Oklab; each role moved from the colour 05-themes described, with what that colour breaks; each
//! label colour on each of its grounds, without and with its halo; each mark on its ground; each
//! group of tints side by side in normal vision and under the three simulations, with its closest
//! pair; and the print mapping (or the Print palette, when the theme has one) as greys with their
//! patterns. Patterns are names until the pack format has them (FL1): the sheet draws a simple
//! stand-in for the ones it knows, and names every one.
//!
//! The PNG is drawn at [`PX_PER_MU`] pixels per map unit; the sheet is [`WIDTH`] map units wide.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use fantasymapcraft_base::io::{IoRefusal, Sink};
use fantasymapcraft_base::{Limits, Mu, QUANTA_PER_MU, Quanta};
use fantasymapcraft_derive::{CancelToken, Defs, DisplayList, Item, Lod, NoProgress, Paint, PathStyle, Target, ViewId};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::{Colour, Palette, Role};
use fantasymapcraft_text::{Align, Anchor, FontSet, TextBudget, TextStyle, layout};

use crate::Error;
use crate::out::Out;
use crate::palette::{self, CONTROL, FLOOR, LABEL, Label, Mark, PRINT_STEP, Palettes, Relation, Rules, View};

/// The sheet's width, in map units.
pub const WIDTH: f64 = 320.0;
/// The PNG's pixels per map unit.
pub const PX_PER_MU: i64 = 4;

const BACK: Colour = Colour([0xfb, 0xfa, 0xf7, 255]);
const TEXT: Colour = Colour([0x1f, 0x1c, 0x19, 255]);
const QUIET: Colour = Colour([0x5b, 0x55, 0x4e, 255]);
const RULE: Colour = Colour([0xc9, 0xc3, 0xb9, 255]);
const BAD: Colour = Colour([0xb0, 0x1e, 0x14, 255]);
const MARGIN: f64 = 10.0;

/// The sheet: its display list over its area, and how many relations it found broken.
#[derive(Debug)]
pub struct PaletteSheet {
    pub list: DisplayList,
    pub area: GridRect,
    pub findings: usize,
}

fn draw(e: impl std::fmt::Display) -> Error {
    Error::Draw(e.to_string())
}

fn q(mu: f64) -> i64 {
    (mu * QUANTA_PER_MU as f64).round() as i64
}

struct Canvas {
    fonts: FontSet,
    items: Vec<Item>,
    y: f64,
}

impl Canvas {
    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, c: Colour) -> Result<(), Error> {
        let (a, b) = (GridPoint::new(q(x), q(y)), GridPoint::new(q(x + w), q(y + h)));
        let ring = Ring::new([a, GridPoint::new(b.x, a.y), b, GridPoint::new(a.x, b.y)], &Limits::default()).map_err(draw)?;
        self.items.push(Item::Path { geom: Arc::new(MultiPolygon::new([Polygon::new(ring, [])])), style: PathStyle::Fill, paint: Paint::Solid(c) });
        Ok(())
    }

    fn frame(&mut self, x: f64, y: f64, w: f64, h: f64, c: Colour) -> Result<(), Error> {
        let (a, b) = (GridPoint::new(q(x), q(y)), GridPoint::new(q(x + w), q(y + h)));
        let ring = Ring::new([a, GridPoint::new(b.x, a.y), b, GridPoint::new(a.x, b.y)], &Limits::default()).map_err(draw)?;
        let geom = Arc::new(MultiPolygon::new([Polygon::new(ring, [])]));
        self.items.push(Item::Path { geom, style: PathStyle::Stroke { width: Quanta(q(0.25)) }, paint: Paint::Solid(c) });
        Ok(())
    }

    /// `text` with its baseline's start at (`x`, `y`); with `halo`, haloed in it.
    fn text(&mut self, x: f64, y: f64, size: f64, c: Colour, text: &str, halo: Option<Colour>) -> Result<(), Error> {
        let style = TextStyle { size: Mu(size), align: Align::Start, halo: if halo.is_some() { 0.18 } else { 0.0 }, ..TextStyle::default() };
        let anchor = Anchor::Point(GridPoint::new(q(x), q(y)));
        let l = layout(text, &style, &self.fonts, &anchor, &Limits::default(), &TextBudget::default()).map_err(|e| Error::Draw(format!("{text:?}: {e}")))?;
        if let (Some(region), Some(h)) = (l.halo, halo) {
            self.items.push(Item::Path { geom: Arc::new(region), style: PathStyle::Fill, paint: Paint::Solid(h) });
        }
        if !l.ink.is_empty() {
            self.items.push(Item::Path { geom: Arc::new(l.ink), style: PathStyle::Fill, paint: Paint::Solid(c) });
        }
        Ok(())
    }

    fn heading(&mut self, title: &str, note: &str) -> Result<(), Error> {
        self.y += 8.0;
        self.rect(MARGIN, self.y - 6.5, WIDTH - 2.0 * MARGIN, 0.3, RULE)?;
        self.text(MARGIN, self.y, 5.5, TEXT, title, None)?;
        if !note.is_empty() {
            self.text(MARGIN, self.y + 5.0, 3.2, QUIET, note, None)?;
            self.y += 4.0;
        }
        self.y += 5.0;
        Ok(())
    }

    /// A swatch of `c` (over white and the text colour when translucent, so its opacity shows).
    fn swatch(&mut self, x: f64, y: f64, w: f64, h: f64, c: Colour) -> Result<(), Error> {
        if c.0[3] < 255 {
            self.rect(x, y, w, h, Colour([255, 255, 255, 255]))?;
            self.rect(x, y + h / 2.0, w, h / 2.0, TEXT)?;
        }
        self.rect(x, y, w, h, c)?;
        self.frame(x, y, w, h, RULE)
    }
}

fn verdict(ok: bool) -> &'static str {
    if ok { "pass" } else { "FAIL" }
}

fn hex(c: Colour) -> String {
    c.to_string()
}

/// The sheet of a theme's palettes (see the [module](self) docs).
pub fn build(p: &Palettes) -> Result<PaletteSheet, Error> {
    let colour = &p.colour;
    let rules = Rules::of(colour.mode);
    let findings = palette::check(colour, p.print.as_ref());
    let not_held = palette::not_held(colour, p.print.as_ref());
    let mut c = Canvas { fonts: crate::text_sheet::fonts()?, items: Vec::new(), y: MARGIN + 6.0 };
    let title = format!("{} — palette review ({} mode)", p.theme.name, colour.mode.id());
    c.text(MARGIN, c.y, 8.0, TEXT, &title, None)?;
    c.y += 6.0;
    let result = if findings.is_empty() {
        format!("Result: pass — every held relation holds; {} shown, not held (below).", not_held.len())
    } else {
        format!("Result: FAIL — {} relation(s) broken, each marked FAIL below; {} shown, not held.", findings.len(), not_held.len())
    };
    c.text(MARGIN, c.y, 4.0, if findings.is_empty() { TEXT } else { BAD }, &result, None)?;
    c.y += 5.0;
    for n in &not_held {
        c.text(MARGIN + 3.0, c.y, 3.0, BAD, &format!("Not held — {}: {}", n.what, n.measured), None)?;
        c.text(MARGIN + 6.0, c.y + 3.8, 2.7, QUIET, &format!("Why: {}.", n.why), None)?;
        c.y += 8.5;
    }
    let floors = format!(
        "Floors: labels {LABEL}:1 without and with halo; marks {CONTROL}:1 (WCAG 2.2); tints Oklab ΔE {FLOOR} in every view (Machado et al. 2009); print greys {PRINT_STEP} in Oklab L."
    );
    c.text(MARGIN, c.y, 3.0, QUIET, &floors, None)?;
    roles(&mut c, p)?;
    moved(&mut c, p)?;
    labels(&mut c, colour, &rules)?;
    controls(&mut c, colour, &rules)?;
    separation(&mut c, colour, &rules)?;
    print(&mut c, p, &rules)?;
    if !findings.is_empty() {
        c.heading("Broken relations", "")?;
        for f in &findings {
            c.text(MARGIN, c.y, 3.2, BAD, &f.to_string(), None)?;
            c.y += 4.5;
        }
    }
    let height = c.y + MARGIN;
    let area = GridRect::new(GridPoint::new(0, 0), GridPoint::new(q(WIDTH), q(height)));
    let mut items = Vec::with_capacity(c.items.len() + 1);
    let mut back = Canvas { fonts: c.fonts, items: Vec::new(), y: 0.0 };
    back.rect(0.0, 0.0, WIDTH, height, BACK)?;
    items.append(&mut back.items);
    items.append(&mut c.items);
    let list = DisplayList::new(items, Defs::default(), ViewId(0), Lod::FULL)?;
    Ok(PaletteSheet { list, area, findings: findings.len() })
}

fn roles(c: &mut Canvas, p: &Palettes) -> Result<(), Error> {
    c.heading(
        "Roles",
        "Each role of the mode: its swatch, name, sRGB and Oklab. Roles moved from the colour 05-themes §4 described are listed under the next heading.",
    )?;
    let (cols, w, h) = (4, 75.0, 24.0);
    let mode_roles = p.colour.mode.roles();
    for (i, &role) in mode_roles.iter().enumerate() {
        let (x, y) = (MARGIN + (i % cols) as f64 * w, c.y + (i / cols) as f64 * h);
        let Some(col) = palette::colour_of(&p.colour, role) else {
            c.frame(x, y, 18.0, 16.0, BAD)?;
            c.text(x + 21.0, y + 5.0, 3.6, BAD, &format!("{role}: FAIL, not painted"), None)?;
            continue;
        };
        c.swatch(x, y, 18.0, 16.0, col)?;
        c.text(x + 21.0, y + 4.5, 3.8, TEXT, role.as_str(), None)?;
        let authored = p.theme.palette.roles.get(&role);
        let alpha = if col.0[3] < 255 { format!(" at {} %", (col.0[3] as f64 / 2.55).round()) } else { String::new() };
        c.text(x + 21.0, y + 9.0, 3.0, QUIET, &format!("{}{alpha}", hex(Colour([col.0[0], col.0[1], col.0[2], 255]))), None)?;
        if let Some(a) = authored {
            let [l, aa, b] = a.oklab;
            c.text(x + 21.0, y + 12.8, 2.6, QUIET, &format!("Oklab {l:.3} {aa:+.3} {b:+.3}"), None)?;
            if let Some(was) = a.described.as_deref().and_then(|d| Colour::parse(d).ok()) {
                if [was.0[0], was.0[1], was.0[2]] != [col.0[0], col.0[1], col.0[2]] {
                    c.text(x + 21.0, y + 16.8, 2.6, BAD, &format!("moved from 05's {}", hex(was)), None)?;
                } else {
                    c.text(x + 21.0, y + 16.8, 2.6, QUIET, "as 05 describes", None)?;
                }
            } else {
                c.text(x + 21.0, y + 16.8, 2.6, QUIET, "chosen here (05 gives none)", None)?;
            }
        }
    }
    c.y += mode_roles.len().div_ceil(cols) as f64 * h;
    Ok(())
}

/// Each role moved from the colour 05-themes described: both swatches, and what the described
/// colour breaks, measured by putting it back.
fn moved(c: &mut Canvas, p: &Palettes) -> Result<(), Error> {
    let mut first = true;
    for (&role, a) in &p.theme.palette.roles {
        let (Some(was), Some(now)) = (a.described.as_deref().and_then(|d| Colour::parse(d).ok()), palette::colour_of(&p.colour, role)) else { continue };
        if [was.0[0], was.0[1], was.0[2]] == [now.0[0], now.0[1], now.0[2]] {
            continue;
        }
        if first {
            c.heading(
                "Moved from 05-themes §4",
                "Colours that could not pass as described: the described colour, the one chosen, and what the described one breaks (measured, not quoted).",
            )?;
            first = false;
        }
        let mut with = p.colour.clone();
        with.roles.insert(role, fantasymapcraft_pack::Paint::Colour(was));
        let broken: Vec<String> = palette::check(&with, p.print.as_ref())
            .into_iter()
            .filter(|f| f.roles.contains(&role))
            .map(|f| f.to_string().replacen(&format!(" ({})", f.palette), "", 1))
            .collect();
        let y = c.y;
        c.swatch(MARGIN, y, 14.0, 12.0, was)?;
        c.text(MARGIN + 16.0, y + 7.5, 4.0, TEXT, "→", None)?;
        c.swatch(MARGIN + 22.0, y, 14.0, 12.0, now)?;
        c.text(MARGIN + 40.0, y + 4.0, 3.8, TEXT, &format!("{role}: 05's {} → {}; with 05's colour:", hex(was), hex(now)), None)?;
        if broken.is_empty() {
            c.text(MARGIN + 40.0, y + 8.5, 3.0, BAD, "nothing breaks now (moved for another role's sake)", None)?;
        }
        const SHOWN: usize = 6;
        let mut lines: Vec<String> = broken.iter().take(SHOWN).cloned().collect();
        if broken.len() > SHOWN {
            lines.push(format!("and {} more of the same kind", broken.len() - SHOWN));
        }
        for (i, b) in lines.iter().enumerate() {
            c.text(MARGIN + 40.0, y + 8.5 + 4.0 * i as f64, 3.0, BAD, b, None)?;
        }
        c.y += 16.0_f64.max(8.0 + 4.0 * lines.len() as f64);
    }
    Ok(())
}

fn labels(c: &mut Canvas, colour: &Palette, rules: &Rules) -> Result<(), Error> {
    let note = format!("Each label colour on each surface it is set on: left without a halo, right on its halo ({}).", rules.halo);
    c.heading("Labels on their grounds", &note)?;
    let paint = |r| palette::colour_of(colour, r);
    let halo = paint(rules.halo);
    let (w, h) = (150.0, 24.0);
    let plain: Vec<&Label> = rules.labels.iter().filter(|l| l.on.washes.is_empty()).collect();
    for (i, l) in plain.iter().enumerate() {
        let (x, y) = (MARGIN + (i % 2) as f64 * w, c.y + (i / 2) as f64 * h);
        let (Some(t), Some(g)) = (paint(l.text), l.on.in_(paint)) else { continue };
        c.rect(x, y, w - 6.0, 13.0, g)?;
        c.text(x + 3.0, y + 8.5, 5.0, t, "Harrowgate Fells", None)?;
        c.text(x + 74.0, y + 8.5, 5.0, t, "Harrowgate Fells", halo)?;
        let bare = palette::contrast(t, g);
        let mut caption = format!("{} on {}: {bare:.2}:1 {}", l.text, l.on.name(), held(l.if_clear, bare >= LABEL));
        if let Some(hc) = halo {
            let on = palette::contrast(t, hc);
            caption.push_str(&format!("   ·   on halo {on:.2}:1 {}", verdict(on >= LABEL)));
        }
        c.text(x, y + 17.5, 3.0, TEXT, &caption, None)?;
    }
    c.y += plain.len().div_ceil(2) as f64 * h;
    // Labels on washes as a table: a row per wash role, a column per kind of wash and surface.
    let washed: Vec<&Label> = rules.labels.iter().filter(|l| !l.on.washes.is_empty()).collect();
    let mut cols: Vec<(usize, Role)> = Vec::new();
    let mut rows: Vec<Role> = Vec::new();
    for l in &washed {
        let col = (l.on.washes.len(), l.on.base);
        if !cols.contains(&col) {
            cols.push(col);
        }
        if let Some(&(r, _)) = l.on.washes.first().filter(|(r, _)| !rows.contains(r)) {
            rows.push(r);
        }
    }
    if washed.is_empty() {
        return Ok(());
    }
    cols.sort_by_key(|&(n, _)| n);
    c.y += 2.0;
    c.text(
        MARGIN,
        c.y,
        3.4,
        TEXT,
        "Names over realms, as drawn: each realm's area (30 %) and its band over the area (60 %), over each surface it covers; without a halo.",
        None,
    )?;
    c.y += 6.0;
    let cw = (WIDTH - 2.0 * MARGIN - 22.0) / cols.len() as f64;
    for (k, &(n, base)) in cols.iter().enumerate() {
        let kind = if n == 1 { "area" } else { "band" };
        c.text(MARGIN + 22.0 + k as f64 * cw, c.y, 2.6, TEXT, &format!("{kind} over {base}"), None)?;
    }
    c.y += 2.5;
    for realm in rows {
        c.text(MARGIN, c.y + 5.5, 3.0, TEXT, realm.as_str(), None)?;
        for (k, &(n, base)) in cols.iter().enumerate() {
            let Some(l) = washed.iter().find(|l| l.on.washes.len() == n && l.on.base == base && l.on.washes.first().is_some_and(|w| w.0 == realm)) else {
                continue;
            };
            let (Some(t), Some(g)) = (paint(l.text), l.on.in_(paint)) else { continue };
            let x = MARGIN + 22.0 + k as f64 * cw;
            c.rect(x, c.y, cw - 1.5, 7.5, g)?;
            c.text(x + 1.5, c.y + 5.3, 3.6, t, "Harrowgate", None)?;
            let r = palette::contrast(t, g);
            let colour = if !l.if_clear && r < LABEL { BAD } else { QUIET };
            c.text(x, c.y + 10.3, 2.4, colour, &format!("{r:.2}:1 {}", held(l.if_clear, r >= LABEL)), None)?;
        }
        c.y += 13.0;
    }
    Ok(())
}

/// "pass", "FAIL", or "(not held)" for a surface held only where it clears.
fn held(if_clear: bool, ok: bool) -> &'static str {
    if !ok && if_clear { "(not held)" } else { verdict(ok) }
}

fn controls(c: &mut Canvas, colour: &Palette, rules: &Rules) -> Result<(), Error> {
    c.heading(
        "Marks on their grounds",
        "Lines and fills a reader must find (coast, wall, door, town), each on its ground and under what the map draws over both.",
    )?;
    let paint = |r| palette::colour_of(colour, r);
    let (cols, w, h) = (4, 75.0, 20.0);
    let plain: Vec<&Mark> = rules.controls.iter().filter(|m| m.ground.washes.is_empty()).collect();
    for (i, m) in plain.iter().enumerate() {
        let (x, y) = (MARGIN + (i % cols) as f64 * w, c.y + (i / cols) as f64 * h);
        let (Some(mk), Some(g)) = (m.mark.in_(paint), m.ground.in_(paint)) else { continue };
        c.rect(x, y, w - 6.0, 10.0, g)?;
        c.rect(x + 4.0, y + 4.0, w - 14.0, 2.0, mk)?;
        c.rect(x + w - 24.0, y + 2.0, 6.0, 6.0, mk)?;
        let r = palette::contrast(palette::over(mk, g), g);
        let colour = if !m.if_clear && r < CONTROL { BAD } else { TEXT };
        c.text(x, y + 14.5, 2.8, colour, &format!("{}: {r:.2}:1 {}", m.name(), held(m.if_clear, r >= CONTROL)), None)?;
    }
    c.y += plain.len().div_ceil(cols) as f64 * h;
    // Towns under realms as a table: a row per realm, a column per wash and what lies below.
    let washed: Vec<&Mark> = rules.controls.iter().filter(|m| !m.ground.washes.is_empty()).collect();
    if washed.is_empty() {
        return Ok(());
    }
    let mut colsk: Vec<(usize, Role)> = Vec::new();
    let mut rows: Vec<Role> = Vec::new();
    for m in &washed {
        let col = (m.ground.washes.len(), m.ground.base);
        if !colsk.contains(&col) {
            colsk.push(col);
        }
        if let Some(&(r, _)) = m.ground.washes.first().filter(|(r, _)| !rows.contains(r)) {
            rows.push(r);
        }
    }
    colsk.sort_by_key(|&(n, _)| n);
    c.y += 2.0;
    c.text(
        MARGIN,
        c.y,
        3.4,
        TEXT,
        "Towns under realms, as drawn: a town on each surface, under each realm's area (30 %) and band (60 % over the area).",
        None,
    )?;
    c.y += 6.0;
    let cw = (WIDTH - 2.0 * MARGIN - 22.0) / colsk.len() as f64;
    for (k, &(n, base)) in colsk.iter().enumerate() {
        let kind = if n == 1 { "under area, on" } else { "under band, on" };
        c.text(MARGIN + 22.0 + k as f64 * cw, c.y, 2.4, TEXT, &format!("{kind} {base}"), None)?;
    }
    c.y += 2.5;
    for realm in rows {
        c.text(MARGIN, c.y + 5.5, 3.0, TEXT, realm.as_str(), None)?;
        for (k, &(n, base)) in colsk.iter().enumerate() {
            let Some(m) = washed.iter().find(|m| m.ground.washes.len() == n && m.ground.base == base && m.ground.washes.first().is_some_and(|w| w.0 == realm))
            else {
                continue;
            };
            let (Some(mk), Some(g)) = (m.mark.in_(paint), m.ground.in_(paint)) else { continue };
            let x = MARGIN + 22.0 + k as f64 * cw;
            c.rect(x, c.y, cw - 1.5, 7.5, g)?;
            c.rect(x + 3.0, c.y + 1.5, 4.5, 4.5, mk)?;
            let r = palette::contrast(mk, g);
            let colour = if !m.if_clear && r < CONTROL { BAD } else { QUIET };
            c.text(x, c.y + 10.3, 2.4, colour, &format!("{r:.2}:1 {}", held(m.if_clear, r >= CONTROL)), None)?;
        }
        c.y += 13.0;
    }
    Ok(())
}

fn separation(c: &mut Canvas, colour: &Palette, rules: &Rules) -> Result<(), Error> {
    c.heading(
        "Tints apart in every view",
        "Each group side by side as seen normally and as protanopia, deuteranopia and tritanopia are simulated; its closest pair.",
    )?;
    let paint = |r| palette::colour_of(colour, r);
    for group in &rules.groups {
        let seen: Vec<(&palette::Surface, Colour)> = group.members.iter().filter_map(|m| m.in_(paint).map(|col| (m, col))).collect();
        let tints: Vec<(String, Colour)> = seen.iter().map(|(m, col)| (m.name(), *col)).collect();
        let title = match group.not_held {
            None => group.name.to_owned(),
            Some(_) => format!("{} (shown, not held)", group.name),
        };
        c.text(MARGIN, c.y, 4.0, TEXT, &title, None)?;
        if let Some(why) = group.not_held {
            c.y += 4.5;
            c.text(MARGIN, c.y, 3.0, QUIET, &format!("Not held: {why}."), None)?;
        }
        c.y += 3.0;
        let sw = ((WIDTH - 2.0 * MARGIN - 110.0) / tints.len().max(1) as f64).min(28.0);
        for view in View::ALL {
            c.text(MARGIN, c.y + 7.0, 3.2, TEXT, view.name(), None)?;
            for (k, (_, col)) in tints.iter().enumerate() {
                c.rect(MARGIN + 30.0 + k as f64 * sw, c.y, sw, 10.0, palette::seen(*col, view))?;
            }
            let mut closest: Option<(f64, &str, &str)> = None;
            for (i, (na, ca)) in tints.iter().enumerate() {
                for (j, (nb, cb)) in tints.iter().enumerate().skip(i + 1) {
                    // Told by what is drawn on them, and listed above with its numbers.
                    if palette::drawn_apart(colour, group, seen[i].0, seen[j].0, view) {
                        continue;
                    }
                    let d = palette::delta_e(*ca, *cb, view);
                    if closest.is_none_or(|(m, _, _)| d < m) {
                        closest = Some((d, na, nb));
                    }
                }
            }
            if let Some((d, a, b)) = closest {
                let x = MARGIN + 34.0 + tints.len() as f64 * sw;
                let short = |n: &str| n.split(' ').next().unwrap_or(n).to_owned();
                let mark = match group.not_held {
                    None => verdict(d >= FLOOR),
                    Some(_) => {
                        if d >= FLOOR {
                            "(above the floor)"
                        } else {
                            "(below the floor; not held)"
                        }
                    }
                };
                let held = group.not_held.is_none() && d < FLOOR;
                c.text(x, c.y + 7.0, 3.0, if held { BAD } else { TEXT }, &format!("closest {} / {}: ΔE {d:.3} {mark}", short(a), short(b)), None)?;
            }
            c.y += 11.0;
        }
        for (k, (n, _)) in tints.iter().enumerate() {
            let short = n.split(' ').next().unwrap_or(n).replace("realm_", "realm ");
            c.text(MARGIN + 30.0 + k as f64 * sw, c.y + 3.0, 2.4, QUIET, &short, None)?;
        }
        if let Some(m) = group.members.iter().find(|m| !m.washes.is_empty()) {
            let kind = if m.washes.len() == 1 { "each realm's area (30 %)" } else { "each realm's band (60 %) over its area (30 %)" };
            c.text(MARGIN + 30.0, c.y + 7.0, 2.6, QUIET, &format!("{kind} over {}, as the map draws it", m.base), None)?;
            c.y += 4.0;
        }
        c.y += 8.0;
    }
    Ok(())
}

/// A stand-in drawing of `pattern` over a swatch at (`x`, `y`), `w` × `h`, in `ink`.
fn pattern(c: &mut Canvas, id: &str, x: f64, y: f64, w: f64, h: f64, ink: Colour) -> Result<bool, Error> {
    let line = |c: &mut Canvas, y0: f64, runs: &[f64], t: f64| -> Result<(), Error> {
        let mut px = x + 1.0;
        let mut on = true;
        let mut k = 0;
        while px < x + w - 1.0 {
            let run = runs[k % runs.len()];
            if on {
                c.rect(px, y0, run.min(x + w - 1.0 - px), t, ink)?;
            }
            px += run;
            on = !on;
            k += 1;
        }
        Ok(())
    };
    match id {
        "water-lines" => (0..3).try_for_each(|i| line(c, y + 3.5 + i as f64 * 4.0, &[w], 0.35))?,
        "tufts" => (0..3).try_for_each(|i| {
            (0..3).try_for_each(|j| {
                let (tx, ty) = (x + 3.0 + j as f64 * 5.0 + (i % 2) as f64 * 2.0, y + 3.0 + i as f64 * 4.5);
                [(-0.8, 1.2), (0.0, 2.0), (0.8, 1.2)].into_iter().try_for_each(|(dx, up)| c.rect(tx + dx, ty + 2.0 - up, 0.35, up, ink))
            })
        })?,
        "planks" => (0..4).try_for_each(|i| line(c, y + 3.0 + i as f64 * 3.5, &[w], 0.3))?,
        "joints" => {
            (0..4).try_for_each(|i| line(c, y + 2.0 + i as f64 * 4.0, &[w], 0.3))?;
            (0..4)
                .try_for_each(|i| (0..5).try_for_each(|j| c.rect(x + 2.0 + j as f64 * 4.0 + (i % 2) as f64 * 2.0, y + 2.0 + i as f64 * 4.0, 0.3, 4.0, ink)))?;
        }
        "stipple" => (0..5)
            .try_for_each(|i| (0..6).try_for_each(|j| c.rect(x + 1.5 + j as f64 * 3.0 + (i % 2) as f64 * 1.5, y + 1.5 + i as f64 * 3.0, 0.6, 0.6, ink)))?,
        "hatch-sparse" | "hatch-dense" => {
            let step = if id == "hatch-sparse" { 3.0 } else { 1.5 };
            (0..((h / step) as usize)).try_for_each(|i| line(c, y + 1.0 + i as f64 * step, &[w], 0.3))?
        }
        "border-dash" => line(c, y + 7.5, &[3.0, 1.5], 0.8)?,
        "border-dot" => line(c, y + 7.5, &[0.8, 1.2], 0.8)?,
        "border-dash-dot" => line(c, y + 7.5, &[3.0, 1.0, 0.8, 1.0], 0.8)?,
        "border-long-dash" => line(c, y + 7.5, &[6.0, 1.5], 0.8)?,
        "border-dash-dot-dot" => line(c, y + 7.5, &[3.0, 1.0, 0.8, 1.0, 0.8, 1.0], 0.8)?,
        "border-double" => {
            line(c, y + 6.9, &[w], 0.5)?;
            line(c, y + 8.5, &[w], 0.5)?
        }
        "border-tick" => {
            line(c, y + 7.5, &[w], 0.6)?;
            line(c, y + 7.5, &[0.5, 2.5], 2.2)?
        }
        "border-cross" => {
            line(c, y + 7.5, &[w], 0.6)?;
            line(c, y + 6.7, &[0.5, 0.5, 1.6, 3.0], 2.0)?
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn print(c: &mut Canvas, p: &Palettes, rules: &Rules) -> Result<(), Error> {
    let printed = p.print.as_ref().unwrap_or(&p.colour);
    let what = match &p.print {
        Some(pp) => format!("Print palette `{}`, derived from the colours by `palette.print`", pp.id),
        None => "The print mapping (this theme has no Print look yet)".to_owned(),
    };
    c.heading("Without colour", &format!("{what}: each role's grey and pattern. Patterns are names until the pack format has them; drawn here as stand-ins."))?;
    let (cols, w, h) = (4, 75.0, 22.0);
    let roles = p.colour.mode.roles();
    for (i, &role) in roles.iter().enumerate() {
        let (x, y) = (MARGIN + (i % cols) as f64 * w, c.y + (i / cols) as f64 * h);
        let Some(pp) = printed.print(role) else { continue };
        let g = Colour([pp.grey, pp.grey, pp.grey, 255]);
        // A border pattern is a line in the role's grey on the (white) land; other patterns
        // are drawn over the role's grey.
        let border = pp.pattern.as_ref().is_some_and(|id| id.as_str().starts_with("border-"));
        c.swatch(x, y, 18.0, 16.0, if border { Colour([255, 255, 255, 255]) } else { g })?;
        let ink = if border {
            g
        } else if pp.grey > 128 {
            Colour([26, 26, 26, 255])
        } else {
            Colour([255, 255, 255, 255])
        };
        let drawn = match &pp.pattern {
            Some(id) => pattern(c, id.as_str(), x, y, 18.0, 16.0, ink)?,
            None => true,
        };
        c.text(x + 21.0, y + 4.5, 3.8, TEXT, role.as_str(), None)?;
        c.text(x + 21.0, y + 9.0, 3.0, QUIET, &format!("grey {}", pp.grey), None)?;
        if let Some(id) = &pp.pattern {
            let note = if drawn { format!("pattern {id}") } else { format!("pattern {id} (not drawn)") };
            c.text(x + 21.0, y + 12.8, 2.6, QUIET, &note, None)?;
        }
    }
    c.y += roles.len().div_ceil(cols) as f64 * h;
    let broken: Vec<String> = palette::check(&p.colour, p.print.as_ref())
        .iter()
        .filter(|f| f.relation == Relation::Print || f.palette != p.colour.id.as_str())
        .map(|f| f.to_string())
        .collect();
    let groups: Vec<&str> = rules.groups.iter().filter(|g| g.not_held.is_none()).map(|g| g.name).collect();
    let line = if broken.is_empty() {
        format!("pass: the {} differ by pattern or by a grey step; labels and marks keep their contrast in grey.", groups.join(" and "))
    } else {
        format!("FAIL: {}", broken.join("; "))
    };
    c.text(MARGIN, c.y + 3.0, 3.2, if broken.is_empty() { TEXT } else { BAD }, &line, None)?;
    c.y += 6.0;
    Ok(())
}

/// The sheet's files, `<out>/<theme>/palette.svg` and `palette.png`, through `out`'s checks.
pub fn write(sheet: &PaletteSheet, theme: &str, out: &Out) -> Result<Vec<PathBuf>, Error> {
    let io = |path: &Path, e: std::io::Error| Error::Io { path: path.display().to_string(), detail: e.to_string() };
    let dir = out.dir(&out.path().join(theme))?;
    let cancel = CancelToken::new();
    let svg = fantasymapcraft_render::svg::to_bytes(&sheet.list, sheet.area, &cancel, &NoProgress)?;
    let px = |quanta: i64| u32::try_from(quanta * PX_PER_MU / QUANTA_PER_MU).unwrap_or(u32::MAX);
    let size = sheet.area.max();
    let target = Target::raster(sheet.area, px(size.x), px(size.y))?;
    let mut png = Bytes(Vec::new());
    fantasymapcraft_render::write_png(&sheet.list, target, &mut png, &cancel, &NoProgress)?;
    let mut written = Vec::new();
    for (name, bytes) in [("palette.svg", svg), ("palette.png", png.0)] {
        let path = out.file(&dir.join(name))?;
        std::fs::write(&path, bytes).map_err(|e| io(&path, e))?;
        written.push(path);
    }
    Ok(written)
}

/// A PNG gathered in memory.
struct Bytes(Vec<u8>);

impl Sink for Bytes {
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), IoRefusal> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }

    fn sync_data(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }

    fn sync_all(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }
}
