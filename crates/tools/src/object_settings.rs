//! What can be changed of an object, as it is now: `object.describe`'s `settings`, in the very form the command that changes it takes, so
//! that an agent reads one, changes a part and sends it back. Sent back as it is, it changes nothing.
//!
//! A line's and a wall's `steps` stand beside them, since their commands take changes to steps, counted from 0.
//!
//! Bounded: an area, an outline, a line or a wall of more than [`MAX_POINTS`] points and a street of more than [`MAX_ROWS`] rows are counted in
//! `left_out`, not told, and what stands in a fill is not read.

use fantasymapcraft_doc::object::{ROTATION_STEPS, SCALE_ONE, SourceRole};
use fantasymapcraft_doc::{
    FillArea, FillSource, HouseStyle, Line, LineEnd, LineShape, LineSide, Map, MixItem, Object, Payload, Quarter, RiverPreset, RouteClass, RouteCurve,
    RouteStyle, StreetHouses, StyleOverrides, SymbolChoice, TownWall,
};
use fantasymapcraft_geom::{GridPoint, MultiPolygon};
use serde_json::{Map as Json, Value, json};

use crate::houses::side_name;
use crate::transform::MAX_DEGREES;

/// The most points of an area, an outline, a line or a wall that are told.
pub const MAX_POINTS: usize = 512;
/// The most rows of houses of a street that are told.
pub const MAX_ROWS: usize = 64;

/// Adds to `v`, what is told of `object`, what can be changed of it.
pub(crate) fn tell(v: &mut Value, map: &Map, object: &Object) {
    let raw = object.id().raw();
    let mut left_out = Json::new();
    match object.payload() {
        Payload::FillArea(f) => v["settings"] = fill(map, raw, f, &mut left_out),
        Payload::Quarter(q) => {
            let mut told = quarter(raw, q, &object.content().style, &mut left_out);
            told["name"] = json!(object.content().name);
            v["settings"] = told;
        }
        Payload::Wall(w) => {
            let mut told = wall(raw, w);
            told["name"] = json!(object.content().name);
            v["settings"] = told;
            match points(&w.steps) {
                Some(steps) => v["steps"] = steps,
                None => count(&mut left_out, "steps", w.steps.len()),
            }
        }
        Payload::Line(line) => {
            let mut told = match &line.shape {
                LineShape::River { preset, mouth, .. } => river(map, (raw, line), preset, *mouth),
                LineShape::Route { class, style, curve } => route(map, (raw, line), *class, style, *curve),
            };
            told["name"] = json!(object.content().name);
            v["settings"] = told;
            match points(&line.steps) {
                Some(steps) => v["steps"] = steps,
                None => count(&mut left_out, "steps", line.steps.len()),
            }
            if let Some(houses) = line.houses.as_ref().filter(|h| !h.rows.is_empty()) {
                v["houses"] = rows(raw, line, houses);
                if houses.rows.len() > MAX_ROWS {
                    count(&mut left_out, "houses", houses.rows.len() - MAX_ROWS);
                }
            }
        }
        _ => {}
    }
    if !left_out.is_empty() {
        v["left_out"] = Value::Object(left_out);
    }
}

fn count(left_out: &mut Json<String, Value>, what: &str, n: usize) {
    left_out.insert(what.to_owned(), json!(n));
}

fn point(p: &GridPoint) -> Value {
    let (x, y) = p.to_mu();
    json!([x.0, y.0])
}

/// The points in map units, when they are few enough to tell.
fn points(p: &[GridPoint]) -> Option<Value> {
    (p.len() <= MAX_POINTS).then(|| p.iter().map(point).collect())
}

fn vertices(area: &MultiPolygon) -> usize {
    area.rings().map(|r| r.points().len()).sum()
}

/// A symbol as a mix and a wall's `tower` and `gate` name it.
fn symbol(s: &SymbolChoice) -> Value {
    match s {
        SymbolChoice::Slot { slot, .. } => json!({ "slot": slot.as_str() }),
        SymbolChoice::Pinned { pack, symbol } => json!({ "item": symbol.as_str(), "pack": pack.id.as_str() }),
    }
}

fn colour([r, g, b, a]: [u8; 4]) -> String {
    if a == u8::MAX { format!("#{r:02x}{g:02x}{b:02x}") } else { format!("#{r:02x}{g:02x}{b:02x}{a:02x}") }
}

fn mix(items: &[MixItem]) -> Value {
    let one = |m: &MixItem| {
        let mut v = symbol(&m.symbol);
        v["weight"] = json!(m.weight);
        if !m.style.is_empty() {
            v["colours"] = m.style.colours.iter().map(|c| (c.role.as_str().to_owned(), json!(colour(c.rgba)))).collect::<Json<_, _>>().into();
        }
        v
    };
    items.iter().map(one).collect()
}

/// Degrees clockwise from the first to the second, 360 apart for a whole turn.
fn degrees([from, to]: [u16; 2]) -> Value {
    let of = |steps: u16| f64::from(steps) * MAX_DEGREES / f64::from(ROTATION_STEPS);
    if to == from.wrapping_sub(1) { json!([of(from) - MAX_DEGREES, of(from)]) } else { json!([of(from), of(to)]) }
}

/// A source or an area that is gone is left out: the command would refuse it, and the fill keeps to nothing by it.
fn fill(map: &Map, raw: u64, f: &FillArea, left_out: &mut Json<String, Value>) -> Value {
    let sources = |role: SourceRole| -> Value {
        {
            let there = |s: &&FillSource| s.role == role && crate::scatter::sources::check_given(map, **s).is_ok();
            f.sources.iter().filter(there).map(crate::scatter::source_json).collect()
        }
    };
    let mut v = json!({
        "fill": raw,
        "visible": !f.hidden,
        "mix": mix(&f.mix),
        "spacing": f.spacing_mu,
        "density": f.density,
        "size": f.size.map(|s| f64::from(s) / f64::from(SCALE_ONE)),
        "rotation": degrees(f.rotation),
        "flip": f.flip,
        "edge_falloff": f.edge_falloff,
        "keep_on_land": f.keep_on_land,
        "avoid": sources(SourceRole::Avoid),
        "bound": sources(SourceRole::Bound),
        "places": f.off_places,
        "seed": f.seed.0,
    });
    if let Some(roads) = f.roads {
        v["roads"] = json!(roads);
    }
    if let Some(water) = f.water {
        v["water"] = json!(water);
    }
    let n = vertices(&f.shape);
    if let Some(of) = f.area_source().filter(|of| map.object(*of).is_some()) {
        v["object"] = json!(of.raw());
    } else if n <= MAX_POINTS {
        v["polygon"] = f.shape.rings().map(|r| r.points().iter().map(point).collect::<Value>()).collect();
    } else {
        count(left_out, "polygon", n);
    }
    v
}

/// What rows of houses have in common, as `houses.row` and `houses.quarter` take it.
fn style(s: &HouseStyle) -> Value {
    json!({
        "mix": mix(&s.mix),
        "density": s.density,
        "variety": s.variety,
        "yards": s.yards,
        "yard_depth": s.yard_mu,
        "gap": s.gap_mu,
        "set_back": s.set_back_mu,
        "stagger": s.stagger_mu,
        "terraced": s.terraced,
        "seed": s.seed.0,
    })
}

fn rows(raw: u64, line: &Line, houses: &StreetHouses) -> Value {
    let at = |key: u32| houses.keys.iter().position(|k| *k == key).and_then(|i| line.steps.get(i)).map(point);
    let row = |r: &fantasymapcraft_doc::HouseRow| {
        let mut v = style(&r.style);
        v["street"] = json!(raw);
        v["side"] = json!(side_name(r.side));
        if let Some([Some(a), Some(b)]) = r.between.map(|ends| ends.map(at)) {
            v["between"] = json!([a, b]);
        }
        v
    };
    houses.rows.iter().take(MAX_ROWS).map(row).collect()
}

fn quarter(raw: u64, q: &Quarter, own: &StyleOverrides, left_out: &mut Json<String, Value>) -> Value {
    let mut v = style(&q.style);
    v["quarter"] = json!(raw);
    v["backs"] = json!(q.backs.full);
    v["back_yard"] = json!(q.backs.yard_mu);
    if !q.backs.mix.is_empty() {
        v["back_mix"] = mix(&q.backs.mix);
    }
    v["trees"] = json!(q.trees.share);
    let roof = own.colours.iter().find(|c| c.role.as_str() == crate::houses::quarter::ROOF.as_str());
    v["roof"] = json!(roof.map_or_else(|| "look".to_owned(), |c| colour(c.rgba)));
    // One ring is an outline; more than one is not what the command takes.
    let rings: Vec<&[GridPoint]> = q.area.rings().map(|r| r.points()).collect();
    match rings[..] {
        [outline] if outline.len() <= MAX_POINTS => v["outline"] = outline.iter().map(point).collect(),
        _ => count(left_out, "outline", vertices(&q.area)),
    }
    v
}

fn wall(raw: u64, w: &TownWall) -> Value {
    json!({ "wall": raw, "closed": w.closed, "width": w.width_mu, "spacing": w.spacing_mu, "tower": symbol(&w.tower), "gate": symbol(&w.gate) })
}

/// What the ends of a line meet, as `ends` takes it: a road's junction, or the end. One that names what is no longer there is left out, as
/// the command would refuse it.
fn ends(map: &Map, line: &Line) -> Value {
    let mut v = json!({});
    let last = line.steps.len().saturating_sub(1);
    for (name, step, end) in [("first", 0, line.ends[0]), ("last", last, line.ends[1])] {
        v[name] = match (u32::try_from(step).ok().and_then(|s| line.junction_at(s)), end) {
            (Some(junction), _) => json!({ "junction": { "id": junction.raw() } }),
            (None, LineEnd::Joins(id)) if map.object(id).is_none() => continue,
            (None, end) => crate::line::end_json(end),
        };
    }
    v
}

fn river(map: &Map, (raw, line): (u64, &Line), p: &RiverPreset, mouth: LineSide) -> Value {
    json!({
        "id": raw,
        "preset": {
            "amplitude": p.amplitude_mu,
            "wavelength": p.wavelength_mu,
            "mouth_width": p.mouth_width_mu,
            "taper": p.taper,
            "jaggedness": p.jaggedness,
            "irregularity": p.irregularity,
            "bank": p.bank_mu.map_or_else(|| json!("look"), |w| json!(w)),
        },
        "mouth": crate::line::side_json(mouth),
        "ends": ends(map, line),
    })
}

fn route(map: &Map, (raw, line): (u64, &Line), class: RouteClass, s: &RouteStyle, curve: Option<RouteCurve>) -> Value {
    let mut style = json!({ "casing": s.casing_mu, "fill": s.fill_mu });
    if let Some(d) = &s.dash {
        style["dash"] = json!({ "width": d.width_mu, "on": d.on_mu, "off": d.off_mu });
    }
    let mut v = json!({ "id": raw, "class": crate::route::class_json(class), "style": style, "ends": ends(map, line), "bridges": bridges(map, line) });
    // A road from before roads had a curve has none to send back; that it is straight is told beside.
    if let Some(curve) = curve {
        v["curve"] = json!(curve);
    }
    v
}

/// The sizes of a road's own bridges as `bridges` takes them, in order: all of them first, then those over one river.
fn bridges(map: &Map, line: &Line) -> Value {
    let size = |s: f64| if s == 0.0 { json!("none") } else { json!(s) };
    let Some(b) = &line.bridges else { return json!([]) };
    let all = json!({ "size": b.size.map_or_else(|| json!("usual"), size) });
    let over = b.over.iter().filter(|r| map.object(r.river).is_some()).map(|r| json!({ "river": r.river.raw(), "size": size(r.size) }));
    std::iter::once(all).chain(over).collect()
}
