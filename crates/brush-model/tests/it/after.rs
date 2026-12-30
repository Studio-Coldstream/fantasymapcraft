//! The short check of an edited stack (`Painted::validate_after`, #328): the whole check's verdict,
//! error for error, over edits of every kind; what the whole one refuses it refuses; and it reads
//! what an edit changed, not the coast.

use std::collections::BTreeMap;

use fantasymapcraft_base::{Limits, ObjectId, Seed};
use fantasymapcraft_brush_model::outline::{OutlineEdit, OwnerInterval};
use fantasymapcraft_brush_model::{
    Base, BaseRun, BaseRunContent, BrushModelError, CheckWork, Entry, EntryContent, Mode, Outline, Overrides, Owner, OwnerSpan, Painted, PolygonEntry,
    SettledRun, TipRun, Tips,
};
use fantasymapcraft_geom::{BoolOp, GridPoint, MultiPolygon};

use crate::splice::{apply, assert_flat, bites, comb, round, sized};
use crate::{brush, id, owned, ribbon, square};

const MU: i64 = 1024;

fn fill(n: ObjectId, body: MultiPolygon) -> Entry {
    Entry::polygon(PolygonEntry { id: n, brush: brush("land.fill"), seed: Seed(1), mode: Mode::Add, body, tips: None }).unwrap()
}

/// The segments a span of `e` may name: a ribbon's are not known, so any few.
fn segments(e: &Entry) -> u32 {
    match e.content() {
        EntryContent::Ribbon(_) => 1 << 20,
        EntryContent::Polygon(p) => p.body.rings().map(|r| r.points().len() as u32).sum(),
    }
}

/// `before` spliced into the outline of `region`: an edge both have keeps its spans, a new one's is
/// what `owner` gives its number (counted over the new edges).
fn spliced(before: &Outline, region: &MultiPolygon, mut owner: impl FnMut(u32) -> (Owner, u32)) -> Outline {
    let mut kept: BTreeMap<(GridPoint, GridPoint), Vec<OwnerSpan>> = BTreeMap::new();
    for ring in before.rings() {
        for (a, b, spans) in ring.edge_spans() {
            kept.insert((a, b), spans.to_vec());
        }
    }
    let mut fresh = 0;
    let mut spans_of = |a: GridPoint, b: GridPoint| {
        kept.get(&(a, b)).cloned().unwrap_or_else(|| {
            let (owner, segment) = owner(fresh);
            fresh += 1;
            vec![OwnerSpan { from: a, interval: OwnerInterval { owner, segment, t: [0.0, 1.0] } }]
        })
    };
    let spans = region.rings().map(|r| r.edges().flat_map(|(a, b)| spans_of(a, b)).collect()).collect();
    let wanted = Outline::new(region.clone(), spans).unwrap();
    before.splice(&OutlineEdit::between(before, &wanted)).unwrap().0
}

/// A stack whose one fill is `region` and owns all of its coast.
fn stack(region: &MultiPolygon) -> Painted {
    Painted { base: None, entries: vec![fill(id(1), region.clone())], outline: owned(region.clone(), Owner::Entry(id(1))) }
}

/// The run settling makes of `e`, its segments or `segments`.
fn run_of(e: &Entry, segments: Option<u64>) -> BaseRun {
    let settled = segments.map(|segments| SettledRun { draw_scale: None, segments, tips: None });
    BaseRun::new(BaseRunContent { id: e.id(), brush: brush("land.fill"), seed: Seed(1), overrides: Overrides::default(), channels: vec![], settled }).unwrap()
}

/// The short check's verdict on `new` made from `old`, which must be the whole check's.
fn verdict(new: &Painted, old: &Painted, limits: &Limits, work: &mut CheckWork, what: &str) -> Result<(), BrushModelError> {
    let short = new.validate_after(old, limits, work);
    assert_eq!(short, new.validate(limits), "{what}: the short check (left) against the whole one");
    short
}

/// Edits of every kind on edits, one in a few of them wrong: land painted and cut (seams, holes
/// made and moved, islands), by a fill or a ribbon; entries taken out, replaced, tipped, re-keyed
/// and doubled; stacks settled and the settling undone; bases set, changed and cleared; what lies
/// past the map's limits. The short check gives the whole one's verdict each time.
#[test]
fn an_edited_stack_gets_the_whole_checks_verdict() {
    let coast = apply(&apply(&comb(2), &round(600, 190, 70.0), BoolOp::Union), &round(1600, 300, 60.0), BoolOp::Union);
    // The comb lies within these, the far discs below do not.
    let limits = Limits::default().with_max_extent_mu(8_000).unwrap();
    let (mut short, mut whole, mut refused) = (0, 0, BTreeMap::<String, usize>::new());
    for seed in 0..24u64 {
        let mut z = seed.wrapping_mul(0x2545_F491_4F6C_DD1D) ^ 0x3C3;
        let mut next = |m: i64| {
            z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut v = z;
            v = (v ^ (v >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            v = (v ^ (v >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            ((v ^ (v >> 31)) % m.max(1) as u64) as i64
        };
        let mut region = coast.clone();
        let mut old = stack(&region);
        old.validate(&limits).unwrap();
        let mut fresh_id = 100u64;
        for step in 0..30 {
            let (mut new, mut land) = (old.clone(), None);
            let op = next(16);
            let some = |n: i64, len: usize| usize::try_from(n).unwrap() % len.max(1);
            let entry = some(next(1 << 20), old.entries.len());
            match op {
                // A stroke, its new coast owned by it; one in a few with an owner that is not so.
                0..=6 => {
                    let far = next(16) == 0;
                    let (x, y) = if far { (next(400) + 9_000, 0) } else { (next(1900) - 200, next(700) - 100) };
                    let body = round(x, y, 8.0 + next(90) as f64);
                    let grown = apply(&region, &body, if next(3) == 0 && !far { BoolOp::Difference } else { BoolOp::Union });
                    fresh_id += 1;
                    let e = if next(4) == 0 { Entry::ribbon(ribbon(fresh_id)).unwrap() } else { fill(id(fresh_id), body) };
                    let (named, count) = match next(12) {
                        0 => (Owner::Entry(id(9_999)), 1),
                        1 => (Owner::BaseRun(e.id()), 1),
                        2 => (Owner::Entry(e.id()), segments(&e) + 1),
                        _ => (Owner::Entry(e.id()), segments(&e)),
                    };
                    // The last segment first, so that one too many is named.
                    new.outline = spliced(&old.outline, &grown, |k| (named, count - 1 - k % count));
                    if next(24) != 0 {
                        new.entries.push(e);
                    }
                    land = Some(grown);
                }
                7 if !new.entries.is_empty() => drop(new.entries.remove(entry)),
                // An entry changed under its id: a body of few edges, of many, or a stroke.
                8 if !new.entries.is_empty() => {
                    let n = new.entries[entry].id();
                    new.entries[entry] = match next(3) {
                        0 => fill(n, square(0, 0, 64)),
                        1 => fill(n, apply(&region, &round(500, 500, 99.0), BoolOp::Union)),
                        _ => Entry::ribbon(ribbon(n.raw())).unwrap(),
                    };
                }
                9 if !new.entries.is_empty() => {
                    if let EntryContent::Polygon(p) = new.entries[entry].to_content() {
                        let tips = Tips { moved: [0; 2], draw_scale: 1.0, runs: vec![TipRun { first_segment: 0, brush: brush("rocky") }] };
                        new.entries[entry] = Entry::polygon(PolygonEntry { tips: Some(tips), ..p }).unwrap();
                    }
                }
                // Re-keyed, the spans with it or not, to a new id or one in use.
                10 if !new.entries.is_empty() => {
                    let from = new.entries[entry].id();
                    fresh_id += 1;
                    let to = if next(5) == 0 { new.entries[some(next(1 << 20), new.entries.len())].id() } else { id(fresh_id) };
                    new.entries[entry] = new.entries[entry].with_id(to);
                    if next(4) != 0 {
                        new.outline = old.outline.with_owners(&|o| if o == Owner::Entry(from) { Owner::Entry(to) } else { o });
                    }
                }
                11 if !new.entries.is_empty() => new.entries.push(old.entries[entry].clone()),
                // The oldest entries settled into runs beside those there are: their counts right, or
                // one too few, or none kept; their spans taken along or not.
                12 | 13 if !new.entries.is_empty() => {
                    let gone: Vec<Entry> = new.entries.drain(..=entry).collect();
                    let count = |e: &Entry, k: i64| match k {
                        0 => Some(u64::from(segments(e)).min(1 << 20).saturating_sub(1).max(1)),
                        1 => None,
                        _ => Some(u64::from(segments(e)).min(1 << 20)),
                    };
                    let mut runs = old.base.as_ref().map_or(Vec::new(), |b| b.runs.clone());
                    runs.extend(gone.iter().map(|e| run_of(e, count(e, next(12)))));
                    let outline = match &old.base {
                        Some(b) => b.outline.clone(),
                        None => owned(square(0, 0, 4096), Owner::BaseRun(gone[0].id())),
                    };
                    new.base = Some(Base { outline, runs });
                    if next(8) != 0 {
                        let settled = |o: Owner| gone.iter().any(|e| Owner::Entry(e.id()) == o);
                        new.outline = old.outline.with_owners(&|o| if settled(o) { Owner::BaseRun(o.id()) } else { o });
                    }
                }
                // The base changed alone: cleared, its coast made anew, or a run changed or taken out.
                14 | 15 => {
                    if let Some(b) = &mut new.base {
                        let run = some(next(1 << 20), b.runs.len());
                        let name = b.runs[run].id;
                        match next(6) {
                            0 => new.base = None,
                            1 => b.outline = owned(round(0, 0, 40.0), Owner::BaseRun(name)),
                            2 => b.outline = owned(square(0, 0, 4096), if next(2) == 0 { Owner::Entry(name) } else { Owner::BaseRun(id(9_999)) }),
                            3 => drop(b.runs.remove(run)),
                            4 => b.runs[run] = run_of(&fill(name, square(0, 0, 64)), Some(1 + next(1 << 20) as u64)),
                            _ => b.runs.push(b.runs[run].clone()),
                        }
                    }
                }
                _ => {}
            }
            let mut work = CheckWork::default();
            match verdict(&new, &old, &limits, &mut work, &format!("seed {seed}, step {step}, op {op}")) {
                Ok(()) => {
                    if work.whole == 0 {
                        short += 1
                    } else {
                        whole += 1
                    }
                    region = land.unwrap_or(region);
                    old = new;
                }
                Err(e) => {
                    let kind = format!("{e:?}");
                    *refused.entry(kind.split([' ', '{', '(']).next().unwrap_or_default().to_owned()).or_default() += 1;
                }
            }
        }
    }
    // The runs reached what they are for.
    assert!(short > 200 && whole > 20, "{short} accepted by the short check, {whole} by the whole one after it");
    for kind in ["UnknownOwner", "UnknownSource", "DuplicateId", "Geom"] {
        assert!(refused.contains_key(kind), "no edit was refused as {kind}: {refused:?}");
    }
}

/// What an edit of a coast can leave wrong far from where it was made, or in what it added, each
/// refused with the whole check's error: a chunk the edit did not touch naming an entry just gone,
/// one that became a run, one with fewer segments now, or a run counting the base's edges when the
/// base has fewer; a new chunk naming an id the stack lacks, an entry as a run, or a segment past
/// its owner's; a base owned by an entry, or by a run past its count; an id used twice.
#[test]
fn what_an_edit_leaves_unowned_is_refused() {
    let limits = Limits::default();
    let region = comb(2);
    let old = stack(&region);
    let cut = round(1000, 64, 30.0);
    let smaller = apply(&region, &cut, BoolOp::Difference);
    let add = |owner: Owner, segment: u32| {
        let mut new = old.clone();
        new.entries.push(fill(id(2), cut.clone()));
        new.outline = spliced(&old.outline, &smaller, |_| (owner, segment));
        new
    };
    let check = |new: &Painted, old: &Painted, what: &str| verdict(new, old, &limits, &mut CheckWork::default(), what);
    let gone = |segment: u32| Err(BrushModelError::UnknownSource { id: id(1), segment });
    assert_eq!(check(&add(Owner::Entry(id(2)), 0), &old, "a good stroke"), Ok(()));
    // New chunks.
    assert_eq!(check(&add(Owner::Entry(id(7)), 0), &old, "an unknown id"), Err(BrushModelError::UnknownOwner { id: id(7) }));
    assert_eq!(check(&add(Owner::BaseRun(id(2)), 0), &old, "an entry named as a run"), Err(BrushModelError::UnknownOwner { id: id(2) }));
    let past = cut.rings().map(|r| r.points().len() as u32).sum();
    assert_eq!(check(&add(Owner::Entry(id(2)), past), &old, "a segment past"), Err(BrushModelError::UnknownSource { id: id(2), segment: past }));
    // Old chunks, their owner gone, of another kind, or with fewer segments.
    let mut new = add(Owner::Entry(id(2)), 0);
    new.entries.remove(0);
    assert_eq!(check(&new, &old, "an entry gone"), Err(BrushModelError::UnknownOwner { id: id(1) }));
    let mut settled = old.clone();
    let run = |segments: Option<u64>| run_of(&old.entries[0], segments);
    settled.entries.clear();
    settled.base = Some(Base { outline: owned(square(0, 0, 4096), Owner::BaseRun(id(1))), runs: vec![run(Some(1 << 20))] });
    assert_eq!(check(&settled, &old, "an entry settled, its spans not"), Err(BrushModelError::UnknownOwner { id: id(1) }));
    let mut new = old.clone();
    new.entries[0] = fill(id(1), square(0, 0, 64));
    assert_eq!(check(&new, &old, "an entry with fewer segments"), gone(4));
    // A run of a settled stack: with fewer segments of its own, and with the base's edges fewer.
    settled.outline = old.outline.with_owners(&|o| Owner::BaseRun(o.id()));
    assert_eq!(check(&settled, &old, "a stack settled"), Ok(()));
    let mut new = settled.clone();
    new.base.as_mut().unwrap().runs = vec![run(Some(9))];
    assert_eq!(check(&new, &settled, "a run with fewer segments"), gone(9));
    let counted = Painted { base: Some(Base { outline: owned(region.clone(), Owner::BaseRun(id(1))), runs: vec![run(None)] }), ..settled.clone() };
    assert_eq!(check(&counted, &settled, "a run counting its base's edges"), Ok(()));
    let mut new = counted.clone();
    new.base.as_mut().unwrap().outline = owned(square(0, 0, 4096), Owner::BaseRun(id(1)));
    assert_eq!(check(&new, &counted, "a base with fewer edges"), gone(4));
    // A run of no known count, whose base's coast may name any segment of it: none once it has one.
    let shore = owned(square(0, 0, 4096), Owner::BaseRun(id(1)));
    let far = spliced(&owned(square(0, 0, 2048), Owner::BaseRun(id(1))), &square(0, 0, 4096), |_| (Owner::BaseRun(id(1)), 100));
    let uncounted = Painted { base: Some(Base { outline: far, runs: vec![run(None)] }), entries: vec![], outline: shore };
    assert_eq!(uncounted.validate(&limits), Ok(()));
    let mut new = uncounted.clone();
    new.base.as_mut().unwrap().runs = vec![run(Some(50))];
    assert_eq!(check(&new, &uncounted, "a run given a count its base's coast is past"), gone(100));
    // The base's own coast.
    for (owner, n) in [(Owner::Entry(id(1)), 1), (Owner::BaseRun(id(7)), 7)] {
        let mut new = settled.clone();
        new.base.as_mut().unwrap().outline = owned(square(0, 0, 2048), owner);
        assert_eq!(check(&new, &settled, "a base's coast not its runs'"), Err(BrushModelError::UnknownOwner { id: id(n) }));
    }
    let mut new = old.clone();
    let far = run_of(&fill(id(5), square(0, 0, 64)), Some(3));
    new.base = Some(Base { outline: owned(square(0, 0, 2048), Owner::BaseRun(id(5))), runs: vec![far] });
    assert_eq!(check(&new, &old, "a base's coast past its run's count"), Err(BrushModelError::UnknownSource { id: id(5), segment: 3 }));
    // Ids.
    let mut new = old.clone();
    new.entries.push(Entry::ribbon(ribbon(1)).unwrap());
    assert_eq!(check(&new, &old, "an id twice"), Err(BrushModelError::DuplicateId { id: id(1) }));
}

/// An entry is made under the widest limits a map can have: a new one past this map's is refused,
/// wherever its coast lies; the one the old stack holds is not read again.
#[test]
fn a_new_entry_past_the_maps_limits_is_refused() {
    let limits = Limits::default().with_max_extent_mu(8_000).unwrap();
    let old = stack(&comb(2));
    let mut new = old.clone();
    new.entries.push(fill(id(2), square(20_000 * MU, 0, 64)));
    let mut work = CheckWork::default();
    assert!(matches!(verdict(&new, &old, &limits, &mut work, "far"), Err(BrushModelError::Geom(_))));
}

/// The short check's counters, by name.
fn counters(w: &CheckWork) -> [(&'static str, u64); 7] {
    [
        ("nodes", w.nodes),
        ("vertices", w.vertices),
        ("spans", w.spans),
        ("stack", w.stack),
        ("contents", w.contents),
        ("body rings", w.body_rings),
        ("whole checks", w.whole),
    ]
}

/// The same edits on coasts of 15k and 60k vertices read about as much, counter by counter: land
/// cut and added, and an entry renewed with the outline as it is. None runs the whole check.
#[test]
fn the_short_check_reads_what_changed_and_not_the_coast() {
    let mut per_size = Vec::new();
    for vertices in [15_000usize, 60_000] {
        let region = sized(vertices);
        let old = stack(&region);
        let mut read = Vec::new();
        for (body, op) in bites() {
            let e = fill(id(2), body.clone());
            let n = segments(&e);
            let mut new = old.clone();
            new.entries.push(e);
            new.outline = spliced(&old.outline, &apply(&region, &body, op), |k| (Owner::Entry(id(2)), k % n));
            let mut work = CheckWork::default();
            verdict(&new, &old, &Limits::default(), &mut work, "a bite").unwrap();
            assert!(work.vertices > 0 && work.contents == 1 && work.whole == 0, "{work:?}");
            read.push(counters(&work));
        }
        let mut work = CheckWork::default();
        verdict(&old.clone(), &old, &Limits::default(), &mut work, "nothing changed").unwrap();
        assert!(work.vertices == 0 && work.whole == 0, "{work:?}");
        read.push(counters(&work));
        per_size.push(read);
    }
    assert_flat("60k against 15k", &per_size[0], &per_size[1]);
}
