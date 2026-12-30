//! A golem: a giant put together from rough blocks of stone, moss hanging from it and small trees grown on its shoulders, so
//! long has it stood. Its poses: striding; down on one knee, leaning on its fist; holding a boulder aloft; sunk to its breast
//! in the ground like a ruin, only its eyes awake.

use super::super::form::{Space, oval};
use super::super::sea::leviathan_tree as tree;
use super::{Figure, Flesh, HandError, Own, Stream, V, add, dark, faint, ground, locks, mark, only, smooth, stone};

/// Blocks from the furthest to the nearest: their corners, and whether they stand in shade.
fn blocks(sea: Space, rng: &mut Stream, of: &[(&[V], bool)]) -> Result<Vec<Figure>, HandError> {
    of.iter().map(|(ring, dim)| stone(sea, rng, ring, 0.64, *dim)).collect()
}

/// The head: a block with a heavy brow, two eyes awake in the dark under it, a crack for a mouth.
fn head(sea: Space, rng: &mut Stream, own: Own) -> Result<Vec<Figure>, HandError> {
    let mut out =
        vec![stone(sea, rng, &own.to(&[[-8.6, -5.0], [-9.4, 3.0], [-6.0, 9.0], [2.0, 10.4], [8.4, 7.4], [9.6, 0.0], [7.4, -7.0], [-1.0, -9.0]]), 0.86, false)?];
    // Two hollows under the brow, an eye awake in each.
    for (x, socket) in
        [(-4.1, [[-6.9, 1.6], [-2.0, 0.4], [-2.3, -2.4], [-4.4, -3.1], [-6.2, -2.2]]), (4.7, [[7.6, 1.6], [2.8, 0.4], [3.0, -2.4], [5.0, -3.1], [6.9, -2.2]])]
    {
        out.push(dark(sea, &own.to(&socket))?);
        out.push(awake(sea, own.one([x, -0.9]), 1.25 * own.size)?);
    }
    let brow = [[-8.8, 3.6], [-4.6, 2.7], [-1.0, 0.9], [0.5, 1.6], [1.8, 0.9], [5.4, 2.7], [9.0, 3.4]];
    out.push(only(vec![
        super::line(sea.path(&own.to(&brow)), 1.25, super::Nib::Edge),
        // The bridge of its nose, and the seam of its mouth.
        mark(sea, &own.to(&[[1.6, 0.6], [1.9, -2.9], [-0.6, -3.3]]), 0.6),
        super::line(sea.path(&own.to(&[[-7.0, -4.4], [-4.0, -5.3], [-1.0, -4.8], [2.4, -5.5], [7.6, -4.4]])), 1.2, super::Nib::Stroke),
        mark(sea, &own.to(&[[-2.6, -5.0], [-2.4, -6.4]]), 0.6),
        mark(sea, &own.to(&[[3.4, -5.2], [3.0, -6.8]]), 0.6),
        super::line(sea.path(&own.to(&[[-3.6, 8.8], [-2.0, 6.4], [-3.4, 4.6]])), 0.6, super::Nib::Stroke),
        super::line(sea.path(&own.to(&[[-2.0, 6.4], [0.6, 5.6]])), 0.5, super::Nib::Stroke),
    ]));
    Ok(out)
}

/// An eye awake in a dark hollow, `r` its half.
fn awake(sea: Space, at: V, r: f64) -> Result<Figure, HandError> {
    let ball = super::poly(&sea.path(&oval(at, r, 0.94)))?;
    let pupil = super::poly(&sea.path(&oval(add(at, [0.3 * r, -0.05 * r]), 0.42 * r, 1.1)))?;
    Ok(Figure { body: Some(ball.clone()), faces: vec![(super::Tone::Pale, ball), (super::Tone::Black, pupil)], ..Figure::default() })
}

/// Moss over the top of a block: `top` its upper edge from left to right, hanging `long` below it in locks.
fn moss(sea: Space, rng: &mut Stream, top: &[V], long: f64) -> Result<Figure, HandError> {
    let over: Vec<V> = smooth(top, 6).into_iter().map(|q| add(q, [0.0, 0.7])).collect();
    let n = (over.len() / 4).max(3) as u32;
    let under: Vec<V> = over
        .iter()
        .enumerate()
        .map(|(i, &q)| {
            let t = i as f64 / (over.len() - 1) as f64;
            add(q, [0.0, -long * 4.0 * t * (1.0 - t) * 0.7 - 0.5])
        })
        .collect();
    let hanging = locks(rng, &under, n, -1.0, 1.5, -0.2);
    let ring: Vec<V> = hanging.into_iter().chain(over.into_iter().rev()).collect();
    let mut f = Flesh { weight: 0.65, hatch: None, ..Flesh::small(sea, 0.8) }.shape(&ring)?.drawn(rng)?;
    let body = f.body.clone().unwrap_or_else(super::MultiPolygon::empty);
    f.faces.push((super::Tone::Round(1), body));
    Ok(f)
}

/// Cracks in the stone.
fn cracks(sea: Space, of: &[&[V]]) -> Figure {
    only(of.iter().map(|c| super::line(sea.path(c), 0.6, super::Nib::Stroke)).collect())
}

/// Grass at `places`, a few blades each, leaning.
fn grass(sea: Space, rng: &mut Stream, places: &[V]) -> Figure {
    let mut lines = Vec::new();
    for &c in places {
        for (lean, long) in [(-1.2, 2.2), (-0.2, 3.2), (1.0, 2.6)] {
            lines.push(faint(sea, &[c, add(c, [0.35 * lean, 0.55 * long]), add(c, [lean, long * rng.range(0.85, 1.15)])], 0.75));
        }
    }
    only(lines)
}

/// The golem in its `pose`.
pub(super) fn golem(sea: Space, rng: &mut Stream, pose: u32) -> Result<Vec<Figure>, HandError> {
    match pose {
        0 => striding(sea, rng),
        1 => kneeling(sea, rng),
        2 => lifting(sea, rng),
        _ => sunk(sea, rng),
    }
}

fn striding(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let mut out = vec![ground(sea, rng, &[([33.0, 1.6], 12.0), ([74.0, 0.0], 14.0)], &[[52.0, 0.6], [95.0, 1.0], [12.0, 1.6]])];
    // The leg and the arm behind.
    out.extend(blocks(
        sea,
        rng,
        &[
            (&[[28.0, 23.0], [32.0, 40.0], [50.0, 40.0], [50.0, 24.0], [38.0, 19.0]], true),
            (&[[20.0, 8.0], [25.0, 25.0], [44.0, 25.0], [41.0, 8.0]], true),
            (&[[15.0, 1.6], [18.0, 9.0], [28.0, 12.0], [43.0, 9.0], [45.0, 1.6]], true),
            (&[[72.0, 60.0], [74.0, 78.0], [90.0, 76.0], [92.0, 60.0], [82.0, 55.0]], true),
            (&[[76.0, 39.0], [75.0, 58.0], [92.0, 60.0], [97.0, 44.0], [90.0, 36.0]], true),
            (&[[77.0, 28.0], [75.0, 38.0], [84.0, 43.0], [96.0, 40.0], [98.0, 29.0], [88.0, 23.0]], true),
        ],
    )?);
    out.extend(tree(sea, [31.0, 86.0], 1.3, 0.02)?);
    out.extend(tree(sea, [22.0, 86.0], 0.95, 0.03)?);
    out.extend(blocks(
        sea,
        rng,
        &[
            (&[[38.0, 34.0], [37.0, 46.0], [52.0, 49.0], [68.0, 46.0], [70.0, 35.0], [54.0, 28.0]], false),
            (&[[39.0, 44.0], [36.0, 57.0], [52.0, 62.0], [70.0, 58.0], [68.0, 45.0], [54.0, 41.0]], false),
            (&[[29.0, 64.0], [28.0, 80.0], [38.0, 90.0], [56.0, 93.0], [74.0, 88.0], [81.0, 73.0], [73.0, 59.0], [54.0, 54.0], [38.0, 55.0]], false),
            (&[[55.0, 23.0], [54.0, 39.0], [66.0, 43.0], [77.0, 38.0], [79.0, 24.0], [68.0, 19.0]], false),
            (&[[60.0, 7.0], [58.0, 24.0], [70.0, 28.0], [80.0, 24.0], [83.0, 8.0]], false),
            (&[[56.0, 0.0], [58.0, 8.0], [70.0, 12.0], [84.0, 9.0], [91.0, 3.6], [90.0, 0.0]], false),
        ],
    )?);
    out.extend(head(sea, rng, Own::new([60.0, 86.0], -0.015, 1.12))?);
    out.extend(blocks(
        sea,
        rng,
        &[
            (&[[10.0, 56.0], [11.0, 73.0], [26.0, 74.0], [30.0, 58.0], [20.0, 52.0]], false),
            (&[[7.0, 33.0], [7.0, 52.0], [18.0, 58.0], [29.0, 53.0], [31.0, 35.0], [18.0, 30.0]], false),
            (&[[7.0, 22.0], [6.0, 33.0], [16.0, 38.0], [30.0, 35.0], [32.0, 23.0], [22.0, 15.0], [12.0, 16.0]], false),
            (&[[9.0, 72.0], [10.0, 83.0], [20.0, 91.0], [34.0, 90.0], [40.0, 78.0], [34.0, 67.0], [20.0, 64.0]], false),
        ],
    )?);
    out.push(moss(sea, rng, &[[10.6, 83.0], [20.0, 91.0], [34.0, 90.0], [38.6, 81.0]], 5.0)?);
    out.push(moss(sea, rng, &[[69.0, 89.6], [75.0, 87.0], [80.4, 74.6]], 3.4)?);
    out.push(cracks(
        sea,
        &[
            &[[14.0, 20.0], [16.0, 26.0], [15.0, 30.0]],
            &[[20.0, 18.4], [21.4, 25.0]],
            &[[26.0, 21.0], [25.6, 26.0]],
            &[[46.0, 72.0], [50.0, 66.0], [48.0, 60.0]],
            &[[50.0, 66.0], [56.0, 65.0]],
            &[[66.0, 34.0], [69.0, 30.0], [68.0, 26.0]],
        ],
    ));
    out.push(grass(sea, rng, &[[15.0, 88.6], [27.0, 91.6], [72.0, 89.0]]));
    Ok(out)
}

fn kneeling(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let mut out = vec![ground(sea, rng, &[([24.0, 1.0], 20.0), ([62.0, 0.0], 12.0), ([88.0, 0.6], 8.0)], &[[46.0, 0.8], [3.0, 1.0]])];
    out.extend(blocks(
        sea,
        rng,
        &[
            // The far leg, its knee up and its foot forward.
            (&[[46.0, 26.0], [48.0, 40.0], [66.0, 42.0], [76.0, 32.0], [66.0, 24.0]], true),
            (&[[60.0, 8.0], [58.0, 26.0], [68.0, 34.0], [77.0, 30.0], [75.0, 8.0]], true),
            (&[[56.0, 1.0], [58.0, 9.0], [74.0, 11.0], [82.0, 4.0], [80.0, 1.0]], true),
        ],
    )?);
    out.extend(tree(sea, [34.0, 76.0], 1.45, 0.02)?);
    out.extend(tree(sea, [23.0, 70.0], 1.05, 0.04)?);
    out.extend(blocks(
        sea,
        rng,
        &[
            // The near leg, folded under it.
            (&[[6.0, 1.0], [8.0, 11.0], [20.0, 15.0], [40.0, 12.0], [43.0, 1.0]], false),
            (&[[14.0, 22.0], [15.0, 40.0], [30.0, 44.0], [48.0, 38.0], [48.0, 24.0], [32.0, 18.0]], false),
            (&[[30.0, 4.0], [28.0, 21.0], [40.0, 28.0], [51.0, 22.0], [52.0, 2.0]], false),
            // The trunk, bent forward.
            (&[[16.0, 38.0], [15.0, 52.0], [30.0, 58.0], [48.0, 52.0], [50.0, 40.0], [34.0, 34.0]], false),
            (&[[18.0, 54.0], [16.0, 66.0], [26.0, 76.0], [44.0, 80.0], [62.0, 74.0], [70.0, 58.0], [60.0, 47.0], [40.0, 45.0], [26.0, 47.0]], false),
        ],
    )?);
    out.extend(blocks(sea, rng, &[(&[[60.0, 58.0], [60.0, 74.0], [72.0, 78.0], [78.0, 66.0], [72.0, 56.0]], true)])?);
    out.extend(head(sea, rng, Own::new([77.0, 70.0], -0.04, 1.12))?);
    out.extend(blocks(
        sea,
        rng,
        &[
            (&[[59.0, 36.0], [54.0, 53.0], [70.0, 57.0], [80.0, 41.0], [72.0, 34.0]], false),
            (&[[66.0, 14.0], [63.0, 34.0], [73.0, 42.0], [85.0, 36.0], [88.0, 16.0], [78.0, 11.0]], false),
            (&[[66.0, 0.6], [64.0, 10.0], [70.0, 17.0], [86.0, 18.0], [95.0, 11.0], [94.0, 0.6]], false),
            (&[[42.0, 52.0], [42.0, 66.0], [52.0, 75.0], [66.0, 72.0], [73.0, 58.0], [66.0, 47.0], [52.0, 45.0]], false),
        ],
    )?);
    out.push(moss(sea, rng, &[[42.6, 66.0], [52.0, 75.0], [66.0, 72.0], [71.0, 62.0]], 5.0)?);
    out.push(moss(sea, rng, &[[17.0, 66.4], [26.0, 76.0], [38.0, 79.0]], 4.4)?);
    out.push(cracks(
        sea,
        &[
            &[[74.0, 4.0], [75.0, 9.0], [73.6, 13.0]],
            &[[81.0, 3.0], [82.0, 9.0], [81.4, 13.0]],
            &[[88.0, 3.6], [88.0, 9.0]],
            &[[30.0, 62.0], [34.0, 56.0], [31.0, 51.0]],
            &[[34.0, 56.0], [39.0, 55.0]],
        ],
    ));
    out.push(grass(sea, rng, &[[46.0, 72.0], [58.0, 74.8], [20.0, 71.0]]));
    Ok(out)
}

fn lifting(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let mut out = vec![ground(sea, rng, &[([29.0, 0.0], 13.0), ([71.0, 0.0], 13.0)], &[[50.0, 0.4], [92.0, 0.4], [8.0, 0.4]])];
    // The boulder over its head, on both hands.
    let boulder =
        [[24.0, 82.0], [21.0, 91.0], [29.0, 100.0], [45.0, 104.6], [62.0, 104.0], [76.0, 98.0], [80.0, 88.0], [73.0, 79.0], [52.0, 75.6], [35.0, 77.0]];
    out.push(stone(sea, rng, &boulder, 0.7, false)?);
    out.push(cracks(sea, &[&[[40.0, 98.0], [44.0, 92.0], [41.0, 87.0]], &[[44.0, 92.0], [51.0, 91.0]], &[[62.0, 96.0], [64.0, 91.0]]]));
    out.push(moss(sea, rng, &[[29.0, 99.6], [45.0, 104.6], [62.0, 104.0], [70.0, 100.6]], 4.6)?);
    out.extend(blocks(
        sea,
        rng,
        &[
            (&[[20.0, 21.0], [24.0, 36.0], [42.0, 36.0], [43.0, 20.0], [31.0, 16.0]], false),
            (&[[18.0, 7.0], [19.0, 22.0], [31.0, 26.0], [42.0, 21.0], [41.0, 7.0]], false),
            (&[[11.0, 0.0], [15.0, 8.0], [28.0, 11.0], [42.0, 8.0], [45.0, 0.0]], false),
            (&[[57.0, 20.0], [58.0, 36.0], [76.0, 36.0], [80.0, 21.0], [69.0, 16.0]], false),
            (&[[59.0, 7.0], [58.0, 21.0], [69.0, 26.0], [81.0, 22.0], [82.0, 7.0]], false),
            (&[[55.0, 0.0], [58.0, 8.0], [72.0, 11.0], [85.0, 8.0], [89.0, 0.0]], false),
            (&[[33.0, 29.0], [31.0, 38.0], [50.0, 42.0], [69.0, 38.0], [67.0, 29.0], [50.0, 23.0]], false),
            (&[[35.0, 37.0], [32.0, 46.0], [50.0, 51.0], [68.0, 46.0], [65.0, 37.0], [50.0, 34.0]], false),
            // The upper arms reach up past the head.
            (&[[8.0, 58.0], [6.0, 71.0], [14.0, 76.0], [25.0, 70.0], [27.0, 57.0], [17.0, 52.0]], false),
            (&[[73.0, 57.0], [75.0, 70.0], [86.0, 76.0], [94.0, 71.0], [92.0, 58.0], [83.0, 52.0]], false),
            (
                &[[24.0, 50.0], [22.0, 62.0], [34.0, 70.0], [50.0, 72.0], [66.0, 70.0], [78.0, 62.0], [76.0, 50.0], [64.0, 43.0], [50.0, 41.0], [36.0, 43.0]],
                false,
            ),
        ],
    )?);
    out.extend(head(sea, rng, Own::new([50.0, 67.0], 0.0, 1.08))?);
    out.extend(blocks(
        sea,
        rng,
        &[
            (&[[10.0, 71.0], [12.0, 84.0], [22.0, 86.0], [29.0, 74.0], [22.0, 67.0]], false),
            (&[[14.0, 81.0], [15.0, 91.0], [24.0, 94.0], [33.0, 88.0], [32.0, 80.0], [23.0, 77.0]], false),
            (&[[71.0, 74.0], [78.0, 86.0], [88.0, 84.0], [90.0, 71.0], [78.0, 67.0]], false),
            (&[[68.0, 80.0], [67.0, 88.0], [76.0, 94.0], [85.0, 91.0], [86.0, 81.0], [77.0, 77.0]], false),
            (&[[14.0, 50.0], [13.0, 60.0], [22.0, 66.0], [33.0, 62.0], [35.0, 51.0], [25.0, 45.0]], false),
            (&[[65.0, 51.0], [67.0, 62.0], [78.0, 66.0], [87.0, 60.0], [86.0, 50.0], [75.0, 45.0]], false),
        ],
    )?);
    out.push(moss(sea, rng, &[[13.6, 60.0], [22.0, 66.0], [32.0, 62.6]], 4.6)?);
    out.push(moss(sea, rng, &[[68.0, 62.4], [78.0, 66.0], [86.4, 60.4]], 4.6)?);
    out.push(cracks(
        sea,
        &[
            &[[22.0, 82.0], [22.6, 88.0]],
            &[[27.0, 81.0], [27.4, 87.0]],
            &[[74.0, 81.0], [73.6, 87.0]],
            &[[79.0, 82.0], [79.0, 88.0]],
            &[[44.0, 58.0], [47.0, 52.0], [45.0, 47.0]],
            &[[47.0, 52.0], [53.0, 50.0]],
        ],
    ));
    Ok(out)
}

fn sunk(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let low = super::part_of(sea, [50.0, 0.0], 1.0);
    let mut out = Vec::new();
    // Broken pieces of it lie about, half in the earth.
    out.extend(blocks(low, rng, &[(&[[84.0, 1.0], [82.0, 10.0], [89.0, 15.0], [97.0, 11.0], [98.0, 1.0]], false)])?);
    out.extend(tree(low, [30.0, 46.0], 2.2, 0.03)?);
    out.extend(tree(low, [16.0, 34.0], 1.5, 0.05)?);
    out.extend(tree(low, [83.4, 34.0], 1.3, -0.04)?);
    out.extend(blocks(
        low,
        rng,
        &[
            (&[[18.0, 0.0], [16.0, 24.0], [24.0, 42.0], [44.0, 50.0], [66.0, 48.0], [82.0, 38.0], [86.0, 18.0], [84.0, 0.0]], false),
            (&[[4.0, 0.0], [4.0, 18.0], [12.0, 32.0], [26.0, 34.0], [35.0, 22.0], [34.0, 0.0]], false),
        ],
    )?);
    out.push(moss(low, rng, &[[5.0, 19.0], [12.0, 32.0], [26.0, 34.0], [33.0, 24.0]], 7.0)?);
    out.push(moss(low, rng, &[[60.0, 48.6], [72.0, 44.0], [82.0, 37.6], [85.0, 26.0]], 6.0)?);
    out.extend(head(low, rng, Own::new([56.0, 36.0], 0.035, 2.05))?);
    out.push(moss(low, rng, &[[40.0, 53.0], [49.0, 57.4], [60.0, 58.0], [69.0, 53.4]], 4.0)?);
    // A hand laid flat on the ground before it.
    out.extend(blocks(
        low,
        rng,
        &[
            (&[[58.0, 0.0], [59.0, 9.0], [68.0, 14.0], [80.0, 12.0], [86.0, 5.0], [86.0, -1.0]], false),
            (&[[43.0, -1.6], [44.0, 4.0], [58.0, 6.0], [62.0, 1.0], [60.0, -2.0]], false),
            (&[[45.0, -5.4], [46.0, 0.0], [62.0, 2.6], [66.0, -2.0], [64.0, -5.6]], false),
            (&[[53.0, -8.6], [54.0, -3.4], [70.0, 0.0], [76.0, -4.0], [72.0, -8.6]], false),
        ],
    )?);
    out.push(cracks(low, &[&[[22.0, 14.0], [26.0, 9.0], [23.0, 3.0]], &[[74.0, 30.0], [71.0, 24.0], [74.0, 18.0]], &[[71.0, 24.0], [77.0, 22.0]]]));
    let mut lines = vec![
        mark(low, &[[-1.0, 0.0], [10.0, 0.8], [22.0, -0.6], [36.0, 0.4], [43.0, -0.6]], 1.1),
        mark(low, &[[78.0, -4.0], [86.0, -1.0], [95.0, 0.4], [101.0, 0.0]], 1.1),
        mark(low, &[[12.0, -3.0], [22.0, -3.4], [32.0, -2.8]], 0.7),
        mark(low, &[[30.0, -6.0], [38.0, -6.4], [45.0, -6.0]], 0.6),
    ];
    lines.extend(
        [[8.0, 0.4], [28.0, 0.0], [40.0, 0.0], [88.0, -0.2], [95.0, 0.4]]
            .iter()
            .flat_map(|&c: &V| [(-1.4, 2.8), (-0.3, 4.0), (1.0, 3.2)].map(|(x, y)| mark(low, &[c, add(c, [0.3 * x, 0.6 * y]), add(c, [x, y])], 0.7))),
    );
    out.push(only(lines));
    // A bird has found it, and does not know what it sits on.
    let bird = Own::new([47.0, 58.0], 0.0, 1.0);
    let shape = smooth(&[[-3.4, 1.4], [-0.8, 3.0], [0.8, 5.0], [2.6, 4.8], [4.2, 4.0], [2.4, 3.4], [1.6, 0.8], [-0.6, 0.0], [-4.6, 0.6], [-3.4, 1.4]], 3);
    out.push(dark(low, &bird.to(&shape))?);
    Ok(out)
}
