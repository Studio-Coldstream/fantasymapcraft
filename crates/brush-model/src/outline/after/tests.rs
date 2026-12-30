//! Outlines no constructor makes (each checks its seams), put together chunk by chunk: what the
//! short check says of them is what the whole check says.

use std::sync::Arc;

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Limits, ObjectId};
use fantasymapcraft_geom::GridPoint;

use crate::outline::chunk::{Nodes, OutlineChunk, OutlineIndex, RingNode, tree};
use crate::outline::compare::CompareWork;
use crate::painted::CheckWork;
use crate::{BrushModelError, Outline, Owner, OwnerInterval, OwnerSpan};

/// The vertices of one chunk here: enough chunks for trees several levels high from few vertices.
const RUN: usize = 4;

type Chunks = Vec<Arc<OutlineChunk>>;

fn span(from: GridPoint) -> OwnerSpan {
    let owner = Owner::Entry(ObjectId::from_raw(1).unwrap());
    OwnerSpan { from, interval: OwnerInterval { owner, segment: 0, t: [0.0, 1.0] } }
}

fn middle(a: GridPoint, b: GridPoint) -> GridPoint {
    GridPoint::new((a.x + b.x) / 2, (a.y + b.y) / 2)
}

/// The chunk of `points`, whose last edge goes to `next`, every edge changing owner half-way.
fn chunk(points: &[GridPoint], next: GridPoint) -> Arc<OutlineChunk> {
    let ends = points.iter().copied().skip(1).chain([next]);
    let spans: Vec<OwnerSpan> = points.iter().zip(ends).flat_map(|(&a, b)| [span(a), span(middle(a, b))]).collect();
    Arc::new(OutlineChunk::new(points, &spans))
}

/// A ring of `chunks` chunks: a circuit of an ellipse at `(x, 0)`, its vertices on even quanta so
/// that each edge's middle is on the grid.
fn ring(x: i64, chunks: usize) -> Chunks {
    let n = chunks * RUN;
    let points: Vec<GridPoint> = (0..n)
        .map(|i| {
            let (sin, cos) = canon_sin_cos(i as f64 / n as f64);
            GridPoint::new(x + 2 * (cos * 60_000.0) as i64, 2 * (sin * 40_000.0) as i64)
        })
        .collect();
    (0..chunks).map(|k| chunk(&points[k * RUN..(k + 1) * RUN], points[(k + 1) * RUN % n])).collect()
}

/// The outline of `rings`, its tree nodes shared with every outline made with the same `nodes`.
fn outline(rings: &[Chunks], nodes: &mut Nodes<OutlineChunk>) -> Outline {
    let polygons = rings.len();
    let rings = rings.iter().map(|c| Arc::new(RingNode::over(tree(c.clone(), nodes), true))).collect();
    Outline { index: Arc::new(OutlineIndex::from_parts(tree(rings, &mut Nodes::new()), polygons)) }
}

/// What the short check says of `new` made from `old`, after checking that it says what the whole
/// one does (but for outlines that cannot be compared, which it never accepts).
fn verdict(new: &Outline, old: &Outline, what: &str) -> Result<(), BrushModelError> {
    let limits = Limits::default();
    let mut work = CheckWork::default();
    let short = new.adds_only_valid(old, &limits, &mut |_, _| true, &mut work);
    let whole = new.validate(&limits);
    let comparable = new.compare(old, &mut CompareWork::default()).is_some();
    assert_eq!(short, comparable && whole.is_ok(), "{what}: the whole check says {whole:?}");
    whole
}

/// A vertex that begins a chunk moved, with that chunk's own spans right: the shared chunk before
/// it ends an edge that is no longer there. Refused wherever the seam lies: after one chunk, after
/// a shared subtree, and from the ring's end to its start; accepted once the chunk before fits too.
#[test]
fn a_seam_between_a_shared_chunk_and_a_new_one_is_checked() {
    let mut nodes = Nodes::new();
    let rings = [ring(0, 64)];
    let old = outline(&rings, &mut nodes);
    old.validate(&Limits::default()).unwrap();
    for k in [0usize, 1, 31, 32, 63] {
        let mut chunks = rings[0].clone();
        let mut points = chunks[k].points().to_vec();
        points[0].x += 64;
        points[0].y += 32;
        let after = chunks[(k + 1) % 64].points()[0];
        chunks[k] = chunk(&points, after);
        let bad = outline(&[chunks.clone()], &mut nodes);
        assert_eq!(verdict(&bad, &old, &format!("chunk {k}")), Err(BrushModelError::SpansMisaligned), "chunk {k}");
        let before = (k + 63) % 64;
        chunks[before] = chunk(chunks[before].points(), points[0]);
        assert_eq!(verdict(&outline(&[chunks], &mut nodes), &old, &format!("chunks {before} and {k}")), Ok(()));
    }
}

/// Chunks replaced, dropped, repeated, swapped, turned round the ring and taken to another ring, with
/// vertices, spans, parameters and limits wrong in new ones: the short check says what the whole
/// one says, over edits on edits.
#[test]
fn chunks_put_together_at_random_get_the_whole_checks_verdict() {
    let (mut valid, mut refused) = (0, 0);
    for seed in 0..200u64 {
        let mut z = seed.wrapping_mul(0x2545_F491_4F6C_DD1D) ^ 0x3C3;
        let mut next = |m: usize| {
            z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut v = z;
            v = (v ^ (v >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            v = (v ^ (v >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            ((v ^ (v >> 31)) % m.max(1) as u64) as usize
        };
        let mut nodes = Nodes::new();
        let mut rings = vec![ring(0, 24 + next(24)), ring(400_000, 8 + next(8)), ring(800_000, 3)];
        let mut old = outline(&rings, &mut nodes);
        for step in 0..12 {
            let mut edited = rings.clone();
            let r = next(edited.len());
            let n = edited[r].len();
            let k = next(n);
            let follows = edited[r][(k + 1) % n].points()[0];
            let op = next(12);
            match op {
                // A chunk made anew, with or without the one before it made to fit.
                0..=3 => {
                    let mut points = edited[r][k].points().to_vec();
                    points[next(RUN)].x += 2 * next(40) as i64;
                    edited[r][k] = chunk(&points, follows);
                    if n > 1 && op > 0 {
                        let before = (k + n - 1) % n;
                        edited[r][before] = chunk(edited[r][before].points(), points[0]);
                    }
                }
                4 => drop(edited[r].remove(k)),
                5 => edited[r].swap(k, next(n)),
                6 => edited[r].rotate_left(k),
                7 => {
                    let again = Arc::clone(&edited[r][k]);
                    edited[r].insert(k, again);
                }
                8 => {
                    let moved = edited[r].remove(k);
                    let to = next(edited.len());
                    let at = next(edited[to].len() + 1);
                    edited[to].insert(at, moved);
                }
                9 => {
                    let (points, mut spans) = (edited[r][k].points().to_vec(), edited[r][k].spans().to_vec());
                    let s = next(spans.len());
                    match next(4) {
                        0 => drop(spans.remove(s)),
                        1 => spans[s].from.y += 2,
                        2 => spans[s].interval.t = [0.5, 0.5],
                        _ => spans[s].interval.t[1] = 1.5,
                    }
                    edited[r][k] = Arc::new(OutlineChunk::new(&points, &spans));
                }
                10 => {
                    // A spike past the limits, its spans right.
                    let mut points = edited[r][k].points().to_vec();
                    points[1].y = 1 << 40;
                    edited[r][k] = chunk(&points, follows);
                }
                _ => drop(edited.remove(r)),
            }
            edited.retain(|c| !c.is_empty());
            let new = outline(&edited, &mut nodes);
            if verdict(&new, &old, &format!("seed {seed}, step {step}, op {op}")).is_ok() {
                valid += 1;
                (rings, old) = (edited, new);
                if rings.is_empty() {
                    break;
                }
            } else {
                refused += 1;
            }
        }
    }
    assert!(valid > 400 && refused > 400, "{valid} valid, {refused} refused");
}
