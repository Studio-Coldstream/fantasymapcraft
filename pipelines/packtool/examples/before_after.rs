//! A theme's drawings beside the ones its pack has now, for a change to drawings that are already in it: a row a drawing, and on
//! each ground (bare land, grass, sand, snow and a colour of a person's own) the pack's on the left and the theme's on the right,
//! at three times map size and at map size. A symbol's ground takes the colour it stands on, as the app draws it. A sheet a look.
//!
//! `cargo run -p fantasymapcraft-packtool --example before_after -- <theme> <pack> <out folder> <slot>...`
//!
//! It prints, for each drawing, whether the two are the same shapes and what is painted in another role, or which parts differ.

use std::sync::Arc;

use fantasymapcraft_base::Limits;
use fantasymapcraft_base::io::{IoRefusal, Sink};
use fantasymapcraft_derive::{CancelToken, Defs, DisplayList, Item, Lod, NoProgress, Paint as Ink, PathStyle, Target, ViewId};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_pack::{Colour, Geometry, Paint, Palette, Role, Symbol};
use packtool::policy::Repo;
use packtool::{generators, palette, pencil_sheet};

type Error = Box<dyn std::error::Error>;

/// The room round each drawing, in map units, and how much larger than on a map it is drawn.
const GAP: f64 = 0.8;
const LARGE: i64 = 3;
/// Pixels to a map unit.
const PX: f64 = 12.0;
/// A ground no look has: what a person might give a land of their own.
const OWN: Colour = Colour([0xb8, 0x9c, 0xc8, 255]);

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

fn q(mu: f64) -> i64 {
    (mu * 1024.0).round() as i64
}

fn fill(region: MultiPolygon, colour: Colour) -> Item {
    Item::Path { geom: Arc::new(region), style: PathStyle::Fill, paint: Ink::Solid(colour) }
}

fn shape(loops: &[Vec<GridPoint>]) -> Result<MultiPolygon, Error> {
    Ok(MultiPolygon::from_loops(loops, &Limits::default(), &BooleanBudget::default())?)
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Result<MultiPolygon, Error> {
    shape(&[vec![GridPoint::new(q(x0), q(y0)), GridPoint::new(q(x0), q(y1)), GridPoint::new(q(x1), q(y1)), GridPoint::new(q(x1), q(y0))]])
}

fn colour(palette: &Palette, role: Role) -> Colour {
    match palette.paint(role) {
        Some(Paint::Colour(c)) => *c,
        _ => Colour([0x80, 0x80, 0x80, 255]),
    }
}

/// `symbol` with its box's upper left corner at `at`, `times` its map size, its ground painted `ground`.
fn place(symbol: &Symbol, at: [f64; 2], times: i64, (palette, dots): (&Palette, Colour), ground: Colour, items: &mut Vec<Item>) -> Result<(), Error> {
    let (w, size) = (symbol.info().default_size * times, symbol.size().x);
    let to = |p: &GridPoint| GridPoint::new(q(at[0]) + p.x * w / size, q(at[1]) + p.y * w / size);
    for part in symbol.parts() {
        let Geometry::Fill(region) = &part.geometry else { continue };
        let (region, paint) = match palette.paint(part.role) {
            Some(Paint::Pattern(_)) => (pencil_sheet::stipple(region)?, dots),
            _ if part.role == Role::Ground => (region.clone(), ground),
            _ => (region.clone(), colour(palette, part.role)),
        };
        let region = shape(&region.rings().map(|r| r.points().iter().map(to).collect()).collect::<Vec<_>>())?;
        if !region.is_empty() {
            items.push(fill(region, paint));
        }
    }
    Ok(())
}

/// What `after` has otherwise than `before`.
fn told(before: &Symbol, after: &Symbol) -> String {
    let same_box = before.size() == after.size() && before.anchor() == after.anchor() && before.footprint() == after.footprint();
    let (a, b) = (before.parts(), after.parts());
    let shapes = a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.kind == b.kind && a.geometry == b.geometry);
    let place = if same_box { "" } else { "; its box, anchor or footprint differs" };
    if shapes {
        let roles: Vec<String> =
            a.iter().zip(b).filter(|(a, b)| a.role != b.role).map(|(a, b)| format!("{:?} {:?} is now {:?}", a.role, a.kind, b.role)).collect();
        return format!("the same shapes; {}{place}", if roles.is_empty() { "nothing changed".to_owned() } else { roles.join(", ") });
    }
    let gone: Vec<String> = a.iter().filter(|x| !b.iter().any(|y| x.geometry == y.geometry)).map(|x| format!("{:?} {:?}", x.role, x.kind)).collect();
    format!("redrawn: {}{place}", gone.join(", "))
}

fn main() -> Result<(), Error> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [id, pack, out, slots @ ..] = args.as_slice() else { return Err("before_after <theme> <pack> <out folder> <slot>...".into()) };
    let repo = Repo::here()?;
    let theme = generators::theme(&repo, id)?;
    let palettes = palette::load(&repo, id)?;
    let looks: Vec<(String, Palette, Colour)> = if palettes.looks.is_empty() {
        vec![(id.clone(), theme.palette.clone().ok_or("the theme has no palette")?, Colour([0, 0, 0, 255]))]
    } else {
        pencil_sheet::looks(&palettes)?.into_iter().map(|l| (l.palette.id.as_str().to_owned(), l.palette, l.dots)).collect()
    };
    let mut rows = Vec::new();
    for slot in slots {
        for c in generators::generate_default(&theme, Some(slot))? {
            let name = c.symbol.id().as_str().to_owned();
            let bytes = std::fs::read_to_string(format!("packs/{pack}/symbols/{name}.toml"))?;
            let before: Symbol = toml::from_str(&bytes)?;
            println!("{name}: {}", told(&before, &c.symbol));
            rows.push((before, c.symbol));
        }
    }
    let size = |s: &Symbol, times: i64| {
        let w = (s.info().default_size * times) as f64 / 1024.0;
        [w, w * s.size().y as f64 / s.size().x as f64]
    };
    let wide = rows.iter().map(|(s, _)| size(s, LARGE)[0] + size(s, 1)[0]).fold(0.0, f64::max) + 2.0 * GAP;
    for (look, palette, dots) in &looks {
        let grounds = [Role::Ground, Role::BiomeGrass, Role::BiomeDesert, Role::BiomeTundra].map(|r| colour(palette, r)).into_iter().chain([OWN]);
        let grounds: Vec<Colour> = grounds.collect();
        let total: f64 = rows.iter().map(|(s, _)| size(s, LARGE)[1] + GAP).sum::<f64>() + GAP;
        let across = 2.0 * wide * grounds.len() as f64;
        let mut items = Vec::new();
        for (g, ground) in grounds.iter().enumerate() {
            let x = 2.0 * wide * g as f64;
            items.push(fill(rect(x, 0.0, x + 2.0 * wide, total)?, *ground));
            items.push(fill(rect(x + wide - 0.02, 0.0, x + wide + 0.02, total)?, Colour([0, 0, 0, 90])));
            let mut y = GAP;
            for (before, after) in &rows {
                for (k, s) in [before, after].into_iter().enumerate() {
                    let (left, [w, h]) = (x + wide * k as f64 + GAP / 2.0, size(s, LARGE));
                    place(s, [left, y], LARGE, (palette, *dots), *ground, &mut items)?;
                    place(s, [left + w + GAP / 2.0, y + h - size(s, 1)[1]], 1, (palette, *dots), *ground, &mut items)?;
                }
                y += size(before, LARGE)[1] + GAP;
            }
        }
        let list = DisplayList::new(items, Defs::default(), ViewId(0), Lod::FULL)?;
        let area = GridRect::new(GridPoint::new(0, 0), GridPoint::new(q(across), q(total)));
        let mut png = Bytes(Vec::new());
        fantasymapcraft_render::write_png(&list, Target::raster(area, (across * PX) as u32, (total * PX) as u32)?, &mut png, &CancelToken::new(), &NoProgress)?;
        std::fs::create_dir_all(out)?;
        let path = format!("{out}/{look}-{}.png", slots.join("-").replace('.', "_"));
        std::fs::write(&path, png.0)?;
        println!("wrote {path}");
    }
    Ok(())
}
