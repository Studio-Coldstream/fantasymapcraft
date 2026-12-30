//! The two great deer of the north, each a kind of its own. An **elk**: broad antlers, high in the shoulder, a long nose and
//! the bell of skin at its throat, standing, grazing, wading in shallow water and lying. A **stag**: branching antlers and a
//! mane, two with locked antlers, drinking, calling and stepping out.

use super::super::form::Space;
use super::super::sea::ripples;
use super::super::{Figure, Line, Nib, Room, line};
use super::{Beast, FINE, POSES, ear, grass, seat, seated, smooth};
use crate::hand::{HandError, V};
use crate::rng::Stream;

/// A broad antler from where it grows, looking along x: a beam, a blade spreading back and up, points along its edge. The far
/// one is behind the head.
fn blade(b: &mut Beast<'_>, at: V, turn: f64, size: f64, far: bool) -> Result<(), HandError> {
    let palm = seat(&[[-1.0, 2.0], [-4.0, 9.5], [-12.0, 15.0], [-21.0, 17.6], [-26.0, 14.6], [-22.0, 9.6], [-13.0, 5.6], [-4.6, 1.0]], at, turn, size);
    let points = [
        [[0.0, -0.6, 1.7], [-1.6, 2.4, 1.8], [-4.0, 5.0, 1.9]],
        [[0.4, 1.4, 1.5], [6.4, 4.4, 1.3], [9.6, 11.0, 0.3]],
        [[-4.0, 8.0, 1.9], [-1.8, 14.6, 1.5], [0.6, 20.6, 0.3]],
        [[-11.0, 12.0, 1.9], [-10.0, 19.0, 1.5], [-8.4, 25.4, 0.3]],
        [[-18.6, 15.0, 1.9], [-19.0, 21.0, 1.5], [-18.6, 27.2, 0.3]],
        [[-23.6, 14.0, 1.8], [-29.0, 17.4, 1.3], [-33.4, 22.4, 0.3]],
    ];
    let limbs: Vec<Vec<[f64; 3]>> = points.iter().map(|p| seated(p, at, turn, size)).collect();
    if far {
        b.lump(true, &palm)?;
        return limbs.iter().try_for_each(|p| b.part(true, p));
    }
    b.laid(&limbs, &[&palm], 2.4)?;
    for (from, to) in [([-7.0, 6.0], [-10.0, 12.0]), ([-12.0, 8.0], [-16.4, 14.0]), ([-16.6, 10.4], [-21.4, 14.0])] {
        b.over_mark(&seat(&[from, to], at, turn, size), FINE);
    }
    Ok(())
}

/// A branching antler: a long beam sweeping back and up, its points rising from it; the far one has fewer that show.
fn branch(b: &mut Beast<'_>, at: V, turn: f64, size: f64, far: bool) -> Result<(), HandError> {
    let limbs: [&[[f64; 3]]; 5] = [
        &[[0.0, -1.0, 2.0], [-4.6, 5.6, 1.9], [-11.6, 13.0, 1.75], [-18.0, 22.0, 1.5], [-20.6, 32.0, 1.2], [-19.0, 41.0, 0.3]],
        &[[-0.6, 0.6, 1.6], [6.4, 4.0, 1.4], [10.6, 11.4, 0.3]],
        &[[-7.0, 8.6, 1.6], [-0.6, 14.4, 1.4], [2.6, 23.0, 0.3]],
        &[[-14.6, 17.0, 1.6], [-9.0, 24.0, 1.4], [-7.0, 33.0, 0.3]],
        &[[-19.0, 25.0, 1.5], [-27.0, 30.6, 1.3], [-31.0, 38.6, 0.3]],
    ];
    let limbs: Vec<Vec<[f64; 3]>> = limbs.iter().map(|p| seated(p, at, turn, size)).collect();
    if far { limbs.iter().step_by(2).try_for_each(|p| b.part(true, p)) } else { b.laid(&limbs, &[], 1.4) }
}

/// Where a hoof begins above a `foot`.
fn hoof(b: &mut Beast<'_>, foot: V) {
    b.mark(&[[foot[0] - 1.8, foot[1] + 2.6], [foot[0] + 1.6, foot[1] + 2.2]], FINE);
}

/// The broad-antlered one's head from the neck's end: long, its nose hanging over the lip.
fn long_head(b: &mut Beast<'_>, at: V, turn: f64) -> Result<(), HandError> {
    b.limb(&seated(&[[0.0, 0.0, 5.4], [6.0, -1.6, 4.5], [12.0, -4.2, 3.5], [17.4, -7.0, 3.9], [20.6, -9.6, 3.2], [21.6, -11.6, 1.6]], at, turn, 1.0))?;
    b.limb(&seated(&ear([0.6, 3.4], [-6.6, 7.6], 4.6), at, turn, 1.0))?;
    b.mark(&seat(&[[19.4, -13.0], [15.4, -10.6], [12.4, -8.4]], at, turn, 1.0), FINE);
    b.mark(&seat(&[[1.6, -4.4], [3.4, -1.0], [2.0, 2.4]], at, turn, 1.0), FINE);
    b.spot(seat(&[[6.8, 0.2]], at, turn, 1.0)[0], 1.0, 0.9)?;
    b.spot(seat(&[[19.8, -7.8]], at, turn, 1.0)[0], 0.8, 0.6)
}

/// The stag's: finer, straight in the nose.
fn fine_head(b: &mut Beast<'_>, at: V, turn: f64, calling: bool) -> Result<(), HandError> {
    b.limb(&seated(&[[0.0, 0.0, 4.5], [5.0, 0.4, 4.0], [10.0, -1.4, 2.9], [15.0, -3.0, 2.2], [17.6, -3.8, 1.8], [18.8, -4.2, 0.9]], at, turn, 1.0))?;
    if calling {
        b.limb(&seated(&[[4.6, -2.6, 2.0], [9.6, -5.6, 1.5], [14.0, -8.4, 1.1], [15.4, -9.2, 0.5]], at, turn, 1.0))?;
    } else {
        b.mark(&seat(&[[17.6, -5.0], [13.6, -4.4], [11.0, -4.0]], at, turn, 1.0), FINE);
    }
    b.limb(&seated(&ear([-0.4, 3.0], [-7.4, 4.6], 3.8), at, turn, 1.0))?;
    b.spot(seat(&[[6.2, 1.3]], at, turn, 1.0)[0], 0.95, 0.85)?;
    b.spot(seat(&[[17.8, -3.2]], at, turn, 1.0)[0], 0.8, 0.7)
}

/// The two bodies, from the tail over the back and round under the belly.
const GREAT: [V; 14] = [
    [15.0, 50.0],
    [22.0, 55.0],
    [34.0, 55.4],
    [46.0, 58.0],
    [56.0, 63.4],
    [64.0, 62.0],
    [70.0, 53.0],
    [70.0, 43.0],
    [64.0, 36.0],
    [54.0, 33.0],
    [42.0, 34.0],
    [30.0, 37.0],
    [21.0, 38.0],
    [15.0, 42.0],
];
const STAG: [V; 13] = [
    [14.0, 51.0],
    [21.0, 56.4],
    [34.0, 56.0],
    [48.0, 56.4],
    [58.0, 58.6],
    [66.0, 55.0],
    [70.0, 47.0],
    [67.0, 39.4],
    [58.0, 36.0],
    [44.0, 37.4],
    [31.0, 40.6],
    [21.0, 41.0],
    [15.0, 44.0],
];

/// The elk in its `pose` (0 to [`POSES`] − 1).
pub(in super::super) fn elk(rng: &mut Stream, r: Room, pose: u32) -> Result<Vec<Figure>, HandError> {
    let pose = pose % POSES;
    let at = Space::new(r, if pose == 3 { 78.0 } else { 96.0 }, pose % 2 == 1);
    if pose == 2 {
        return wading(at, rng);
    }
    let sway = rng.range(-0.8, 0.8);
    let turf = grass(at, rng, &[[10.0, 0.2], [44.0, -0.6], [76.0, 0.4]]);
    let mut b = Beast::new(at, rng);
    match pose {
        0 => {
            b.far_limb(&[[29.0, 44.0, 6.0], [31.0, 34.0, 4.2], [27.6, 26.0, 2.6], [26.0, 20.0, 2.1], [28.6, 10.0, 1.7], [29.0, 3.4, 1.8], [30.2, 0.8, 2.3]])?;
            b.far_limb(&[[63.0, 42.0, 5.0], [65.4, 30.0, 3.2], [66.4, 21.0, 2.4], [66.0, 11.0, 1.7], [66.4, 3.6, 1.8], [67.6, 0.8, 2.3]])?;
            blade(&mut b, [82.0, 66.0], -0.03, 0.9, true)?;
            b.mass(&GREAT)?;
            b.limb(&[[22.0, 46.0, 7.6], [23.4, 35.0, 5.4], [18.6, 26.4, 3.0], [16.6, 20.4, 2.4], [19.0, 10.0, 1.8], [19.4, 3.4, 2.0], [20.6, 0.8, 2.6]])?;
            b.limb(&[[59.0, 44.0, 6.6], [58.6, 32.0, 4.2], [57.6, 21.6, 2.8], [57.0, 11.0, 1.9], [57.4, 3.6, 2.0], [58.6, 0.8, 2.6]])?;
            b.limb(&[[60.0, 52.0, 10.0], [68.0, 56.0, 8.0], [76.0 + sway, 60.6, 5.8]])?;
            // The bell at its throat.
            b.limb(&[[78.4 + sway, 55.6, 2.4], [77.4 + sway, 48.4, 1.7], [77.0 + sway, 42.4, 0.3]])?;
            b.limb(&[[15.4, 50.0, 1.8], [12.8, 45.6, 1.2], [12.6, 42.0, 0.3]])?;
            long_head(&mut b, [75.0 + sway, 61.0], 0.0)?;
            blade(&mut b, [76.0 + sway, 65.6], 0.0, 1.0, false)?;
            b.mark(&[[64.0, 55.0], [66.4, 47.0], [63.6, 39.0]], FINE);
            b.mark(&[[29.4, 50.0], [31.0, 43.0], [28.4, 36.6]], FINE);
            hoof(&mut b, [20.6, 0.8]);
            hoof(&mut b, [58.6, 0.8]);
            b.hair(&[[52.0, 59.4], [56.0, 60.4], [60.4, 59.0]], [-0.6, -0.8], 4.0);
        }
        1 => {
            // Grazing, one foreleg before the other.
            b.far_limb(&[[29.0, 44.0, 6.0], [32.0, 34.0, 4.2], [30.0, 26.0, 2.6], [29.6, 20.0, 2.1], [33.0, 10.0, 1.7], [34.0, 3.4, 1.8], [35.2, 0.8, 2.3]])?;
            b.far_limb(&[[60.0, 42.0, 5.0], [58.4, 30.0, 3.2], [55.0, 21.0, 2.4], [52.0, 11.0, 1.7], [50.4, 3.6, 1.8], [51.0, 0.8, 2.3]])?;
            blade(&mut b, [84.0, 30.4], -0.2, 0.86, true)?;
            b.mass(&GREAT)?;
            b.limb(&[[22.0, 46.0, 7.6], [22.4, 35.0, 5.4], [16.6, 26.4, 3.0], [14.0, 20.4, 2.4], [15.0, 10.0, 1.8], [14.6, 3.4, 2.0], [15.6, 0.8, 2.6]])?;
            b.limb(&[[60.0, 44.0, 6.6], [62.0, 32.0, 4.2], [64.0, 21.6, 2.8], [65.4, 11.0, 1.9], [66.6, 3.6, 2.0], [68.0, 0.8, 2.6]])?;
            b.limb(&[[60.0, 52.0, 10.0], [68.0, 47.0, 8.4], [76.0, 36.0, 6.0], [79.0, 29.0, 5.2]])?;
            b.limb(&[[73.0, 31.0, 2.4], [70.6, 25.4, 1.7], [69.6, 20.4, 0.3]])?;
            b.limb(&[[15.4, 50.0, 1.8], [12.8, 45.6, 1.2], [12.6, 42.0, 0.3]])?;
            long_head(&mut b, [79.0, 28.6], -0.115)?;
            blade(&mut b, [82.0, 32.6], -0.13, 0.94, false)?;
            b.mark(&[[64.0, 54.0], [66.0, 46.0], [63.6, 39.0]], FINE);
            b.mark(&[[29.4, 50.0], [31.0, 43.0], [28.4, 36.6]], FINE);
            hoof(&mut b, [15.6, 0.8]);
            hoof(&mut b, [68.0, 0.8]);
            b.hair(&[[52.0, 59.4], [56.0, 60.4], [61.0, 58.0]], [-0.6, -0.8], 4.0);
        }
        _ => lying(&mut b)?,
    }
    let mut out = b.done(4.6)?;
    out.push(turf);
    Ok(out)
}

/// Lying with its legs folded, chewing the cud.
fn lying(b: &mut Beast<'_>) -> Result<(), HandError> {
    b.far_limb(&[[62.0, 14.0, 5.0], [73.0, 8.6, 3.6], [79.0, 4.6, 2.7]])?;
    blade(b, [82.0, 46.0], -0.03, 0.9, true)?;
    b.mass(&[
        [8.0, 11.0],
        [10.0, 23.0],
        [18.0, 30.4],
        [31.0, 32.0],
        [44.0, 34.0],
        [54.0, 39.6],
        [62.0, 39.0],
        [69.0, 31.0],
        [70.0, 18.0],
        [62.0, 7.0],
        [42.0, 2.6],
        [18.0, 1.6],
    ])?;
    b.limb(&[[59.0, 28.0, 10.0], [67.0, 34.0, 8.0], [75.0, 40.0, 5.8]])?;
    b.limb(&[[77.4, 35.0, 2.4], [76.4, 28.0, 1.7], [76.0, 22.4, 0.3]])?;
    b.limb(&[[8.6, 21.0, 1.8], [6.0, 16.6, 1.2], [5.6, 13.0, 0.3]])?;
    long_head(b, [74.0, 40.4], 0.0)?;
    // The haunch with its shank under it, the foreleg doubled.
    b.mass(&[[9.0, 11.0], [13.0, 21.0], [22.0, 23.6], [31.0, 18.0], [34.0, 8.0], [30.0, 1.8], [18.0, 1.0]])?;
    b.limb(&[[31.0, 4.0, 3.0], [22.0, 2.4, 2.2], [13.0, 2.0, 1.9], [7.0, 1.8, 2.2], [4.0, 1.6, 0.9]])?;
    b.limb(&[[58.0, 16.0, 5.4], [65.0, 9.0, 3.9], [72.0, 4.4, 3.2]])?;
    b.limb(&[[72.0, 3.0, 2.8], [63.0, 2.0, 2.0], [54.0, 1.8, 1.9], [49.6, 1.8, 2.2], [46.6, 1.6, 0.9]])?;
    b.mark(&[[13.0, 21.0], [22.0, 23.6], [31.0, 18.0], [34.0, 8.0]], 0.5);
    b.mark(&[[31.0, 5.8], [22.0, 4.8], [12.0, 4.4]], 0.5);
    b.mark(&[[54.0, 19.0], [60.0, 11.4], [69.0, 6.0]], 0.5);
    b.mark(&[[70.0, 4.6], [62.0, 4.2], [54.0, 4.2]], 0.5);
    b.hair(&[[50.0, 35.6], [54.0, 36.6], [58.4, 35.4]], [-0.6, -0.8], 4.0);
    blade(b, [75.0, 45.0], 0.0, 1.0, false)
}

/// Wading to its knees, its head up from the water with weed hanging from its mouth.
fn wading(at: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    // Its own ground lies under the water: where its legs meet the surface they end.
    let own = at.within([48.0, -17.0], 1.0);
    let (rings, reeds) = {
        let mut rings: Vec<Figure> = [([17.4, 0.0], 5.0), ([55.4, 0.0], 5.4)].iter().map(|&(c, half)| ripples(at, rng, c, half, 1)).collect();
        rings.iter_mut().flat_map(|f| f.lines.iter_mut()).for_each(|l| l.weight = 0.5);
        for (x0, x1, y) in
            [(1.0, 11.0, 1.4), (4.0, 27.0, -5.0), (24.0, 48.0, 1.0), (36.0, 66.0, -6.0), (64.0, 84.0, 1.2), (72.0, 96.0, -3.8), (88.0, 98.0, 1.0)]
        {
            rings.push(super::sand(at, rng, &[[x0, x1, y]]));
        }
        // A few reeds stand at the side.
        let mut reeds = Vec::new();
        for (x, tall, lean) in [(3.0, 23.0, -1.4), (7.0, 30.0, 1.0), (94.0, 17.0, 1.4)] {
            reeds.push(line(at.path(&smooth(&[[x, -1.0], [x + 0.3 * lean, 0.5 * tall], [x + lean, tall]], 5)), 0.4, Nib::Edge));
            reeds.push(line(at.path(&[[x + 0.8 * lean, 0.84 * tall], [x + 1.1 * lean, 1.08 * tall]]), 1.6, Nib::Stroke));
            reeds.push(line(at.path(&smooth(&[[x, -1.0], [x + 1.6, 0.3 * tall], [x + 4.0, 0.46 * tall]], 5)), 0.55, Nib::Stroke));
        }
        (rings, Figure { lines: reeds, ..Figure::default() })
    };
    let mut b = Beast::new(own, rng);
    b.far_limb(&[[29.0, 44.0, 6.0], [31.0, 34.0, 4.2], [28.4, 26.0, 2.6], [27.4, 17.6, 2.0]])?;
    b.far_limb(&[[63.0, 42.0, 5.0], [65.0, 30.0, 3.2], [65.6, 18.2, 2.2]])?;
    blade(&mut b, [81.0, 63.0], -0.05, 0.9, true)?;
    b.mass(&GREAT)?;
    b.limb(&[[22.0, 46.0, 7.6], [23.4, 35.0, 5.4], [19.6, 26.4, 3.0], [19.0, 16.6, 2.3]])?;
    b.limb(&[[59.0, 44.0, 6.6], [58.6, 32.0, 4.2], [57.4, 16.6, 2.6]])?;
    b.limb(&[[60.0, 52.0, 10.0], [68.0, 54.0, 8.0], [75.6, 57.0, 5.8]])?;
    b.limb(&[[78.0, 52.0, 2.4], [77.0, 45.0, 1.7], [76.6, 39.4, 0.3]])?;
    b.limb(&[[15.4, 50.0, 1.8], [12.8, 45.6, 1.2], [12.6, 42.0, 0.3]])?;
    long_head(&mut b, [74.6, 57.4], -0.03)?;
    blade(&mut b, [75.8, 62.0], -0.03, 1.0, false)?;
    b.mark(&[[64.0, 55.0], [66.4, 47.0], [63.6, 39.0]], FINE);
    b.mark(&[[29.4, 50.0], [31.0, 43.0], [28.4, 36.6]], FINE);
    b.hair(&[[52.0, 59.4], [56.0, 60.4], [60.4, 59.0]], [-0.6, -0.8], 4.0);
    // Weed, and the water running off it.
    for (x, long, bend) in [(88.4, 8.0, -2.0), (91.4, 12.0, -0.6), (94.0, 8.6, 2.0)] {
        b.over_mark(&[[x, 44.4], [x + bend, 44.4 - 0.5 * long], [x + 0.3 * bend, 44.4 - long]], 0.62);
    }
    for (x, y) in [(88.0, 31.0), (94.0, 30.0), (91.0, 26.0)] {
        b.over_mark(&[[x, y + 1.8], [x, y]], 0.7);
    }
    let mut out = vec![reeds];
    out.extend(b.done(4.6)?);
    out.extend(rings);
    Ok(out)
}

/// The stag in its `pose` (0 to [`POSES`] − 1).
pub(in super::super) fn stag(rng: &mut Stream, r: Room, pose: u32) -> Result<Vec<Figure>, HandError> {
    let pose = pose % POSES;
    let at = Space::new(r, if pose == 0 { 72.0 } else { 96.0 }, pose % 2 == 1);
    if pose == 0 {
        return locked(at, rng);
    }
    // As much is drawn by lot as for an elk, whose company it kept.
    rng.next_u64();
    let mut turf = grass(at, rng, &[[10.0, 0.2], [44.0, -0.6], [76.0, 0.4]]);
    if pose == 1 {
        // At the water's edge: the rings about its lips instead of the tuft there.
        turf.lines.truncate(6);
        turf.lines.extend(super::sand(at, rng, &[[76.0, 99.0, -1.6], [68.0, 90.0, -3.8]]).lines);
        turf.lines.extend(ripples(at, rng, [90.0, 4.6], 6.0, 1).lines.into_iter().map(|l| Line { weight: 0.5, ..l }));
    }
    let mut b = Beast::new(at, rng);
    match pose {
        1 => drinking(&mut b)?,
        2 => {
            // Calling, its head thrown up.
            b.far_limb(&[[27.0, 46.0, 5.6], [29.6, 36.0, 3.9], [26.6, 27.4, 2.4], [25.4, 21.0, 1.9], [28.0, 10.0, 1.5], [28.4, 3.4, 1.6], [29.6, 0.8, 2.1]])?;
            b.far_limb(&[[61.0, 44.0, 4.6], [64.0, 32.0, 2.9], [65.0, 22.0, 2.1], [64.6, 11.0, 1.5], [65.0, 3.6, 1.6], [66.2, 0.8, 2.1]])?;
            branch(&mut b, [77.4, 73.6], -0.02, 0.5, true)?;
            b.mass(&STAG)?;
            b.limb(&[[21.0, 48.0, 7.2], [22.6, 37.0, 5.0], [17.6, 27.6, 2.7], [15.4, 21.4, 2.2], [18.0, 10.4, 1.6], [18.4, 3.4, 1.8], [19.6, 0.8, 2.3]])?;
            b.limb(&[[59.0, 46.0, 6.0], [58.6, 33.0, 3.7], [58.0, 22.4, 2.5], [57.4, 11.0, 1.7], [57.8, 3.6, 1.8], [59.0, 0.8, 2.3]])?;
            b.limb(&[[60.0, 50.0, 9.0], [67.4, 57.0, 7.4], [72.0, 65.6, 5.6], [74.4, 71.0, 4.8]])?;
            b.limb(&[[14.4, 50.6, 1.6], [12.0, 47.0, 1.1], [11.6, 44.0, 0.3]])?;
            fine_head(&mut b, [74.0, 71.4], 0.085, true)?;
            branch(&mut b, [73.4, 74.6], 0.05, 0.56, false)?;
            // The mane down its throat.
            b.hair(&[[72.6, 61.4], [71.6, 57.0], [70.0, 52.4], [68.4, 48.4], [67.4, 60.6], [66.0, 55.0]], [0.15, -0.98], 5.0);
            b.mark(&[[62.6, 54.0], [64.6, 47.0], [62.6, 40.6]], FINE);
            b.mark(&[[27.6, 52.0], [29.6, 45.0], [27.0, 39.0]], FINE);
            hoof(&mut b, [19.6, 0.8]);
            hoof(&mut b, [59.0, 0.8]);
        }
        _ => {
            // Stepping out, a foreleg lifted.
            b.far_limb(&[[26.0, 46.0, 5.6], [30.6, 36.0, 3.9], [30.6, 27.4, 2.4], [31.0, 21.0, 1.9], [35.6, 10.6, 1.5], [37.0, 3.4, 1.6], [38.4, 0.8, 2.1]])?;
            b.far_limb(&[[60.0, 44.0, 4.6], [59.4, 32.0, 2.9], [58.0, 22.0, 2.1], [55.6, 11.0, 1.5], [54.6, 3.6, 1.6], [55.6, 0.8, 2.1]])?;
            branch(&mut b, [79.6, 71.0], -0.09, 0.56, true)?;
            b.mass(&STAG)?;
            b.limb(&[[21.0, 48.0, 7.2], [20.6, 37.0, 5.0], [14.0, 28.4, 2.7], [10.6, 22.6, 2.2], [9.6, 11.6, 1.6], [8.6, 3.8, 1.8], [9.4, 0.8, 2.3]])?;
            b.limb(&[[61.0, 46.0, 6.0], [66.0, 35.0, 3.8], [72.4, 28.6, 2.6], [71.4, 19.0, 1.7], [68.4, 13.0, 1.6], [67.0, 10.4, 2.1]])?;
            b.limb(&[[60.0, 50.0, 9.0], [67.6, 57.0, 7.0], [73.0, 63.0, 5.4], [76.0, 67.6, 4.8]])?;
            b.limb(&[[14.4, 50.6, 1.6], [12.0, 47.0, 1.1], [11.6, 44.0, 0.3]])?;
            fine_head(&mut b, [75.6, 68.0], -0.02, false)?;
            branch(&mut b, [75.8, 71.0], -0.0, 0.62, false)?;
            b.hair(&[[74.0, 59.0], [72.0, 56.0], [70.0, 52.4], [68.4, 48.4], [68.4, 59.6], [66.0, 55.0]], [0.05, -1.0], 4.6);
            b.mark(&[[62.6, 54.0], [65.0, 47.6], [64.0, 41.0]], FINE);
            b.mark(&[[27.0, 52.0], [28.6, 45.0], [26.0, 39.0]], FINE);
            hoof(&mut b, [9.4, 0.8]);
        }
    }
    let mut out = b.done(4.6)?;
    out.push(turf);
    Ok(out)
}

/// Drinking, its forelegs set apart.
fn drinking(b: &mut Beast<'_>) -> Result<(), HandError> {
    b.far_limb(&[[27.0, 46.0, 5.6], [30.0, 36.0, 3.9], [28.0, 27.4, 2.4], [27.4, 21.0, 1.9], [30.4, 10.0, 1.5], [31.0, 3.4, 1.6], [32.2, 0.8, 2.1]])?;
    b.far_limb(&[[61.0, 42.0, 4.6], [58.4, 30.0, 2.9], [55.4, 20.0, 2.1], [52.6, 10.0, 1.5], [51.4, 3.6, 1.6], [52.2, 0.8, 2.1]])?;
    branch(b, [87.0, 21.0], -0.2, 0.56, true)?;
    b.mass(&[
        [14.0, 52.0],
        [21.0, 57.4],
        [34.0, 56.0],
        [48.0, 55.0],
        [58.0, 55.6],
        [66.0, 51.0],
        [69.0, 43.0],
        [66.0, 36.0],
        [57.0, 34.0],
        [44.0, 36.4],
        [31.0, 40.6],
        [21.0, 42.0],
        [15.0, 45.0],
    ])?;
    b.limb(&[[21.0, 49.0, 7.2], [22.0, 38.0, 5.0], [16.6, 28.6, 2.7], [14.2, 22.4, 2.2], [15.6, 11.0, 1.6], [15.6, 3.4, 1.8], [16.8, 0.8, 2.3]])?;
    b.limb(&[[60.0, 44.0, 6.0], [62.6, 32.0, 3.7], [65.6, 21.4, 2.5], [67.4, 10.6, 1.7], [68.6, 3.6, 1.8], [69.8, 0.8, 2.3]])?;
    b.limb(&[[61.0, 48.0, 8.4], [70.0, 41.0, 6.6], [77.0, 30.0, 5.0], [80.4, 21.6, 4.4]])?;
    b.limb(&[[14.4, 51.6, 1.6], [12.0, 48.0, 1.1], [11.6, 45.0, 0.3]])?;
    fine_head(b, [80.4, 20.4], -0.12, false)?;
    branch(b, [83.0, 23.4], -0.13, 0.62, false)?;
    b.hair(&[[66.0, 40.0], [69.6, 37.0], [72.6, 33.0], [68.0, 44.0], [72.6, 40.0]], [-0.1, -1.0], 4.6);
    b.mark(&[[62.0, 52.0], [64.6, 45.0], [63.0, 38.0]], FINE);
    b.mark(&[[27.6, 53.0], [29.6, 46.0], [27.0, 40.0]], FINE);
    hoof(b, [16.8, 0.8]);
    hoof(b, [69.8, 0.8]);
    Ok(())
}

/// Two with their antlers locked, each braced against the other.
fn locked(at: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let turf = grass(at, rng, &[[8.0, 0.0], [50.0, -1.4], [92.0, 0.2]]);
    let mut out = Vec::new();
    for (x, y, turned) in [(75.4, 1.2, true), (24.6, 0.0, false)] {
        let mut own = at.within([x, y], 0.57);
        own.flip = at.flip != turned;
        let mut b = Beast::new(own, rng);
        // Hind legs driving from behind, forelegs planted.
        b.far_limb(&[[25.0, 42.0, 5.8], [29.0, 32.0, 4.0], [23.0, 23.6, 2.5], [19.6, 17.6, 2.0], [17.0, 8.0, 1.6], [15.4, 3.0, 1.7], [16.4, 0.8, 2.2]])?;
        b.far_limb(&[[62.0, 38.0, 4.8], [68.0, 28.0, 3.0], [70.0, 18.6, 2.2], [73.4, 9.0, 1.6], [75.4, 3.4, 1.7], [76.8, 0.8, 2.2]])?;
        b.mass(&[
            [9.0, 44.0],
            [15.0, 51.0],
            [28.0, 52.6],
            [43.0, 53.6],
            [55.0, 55.6],
            [64.0, 52.0],
            [70.0, 44.0],
            [68.0, 36.0],
            [59.0, 31.0],
            [45.0, 32.0],
            [30.0, 34.0],
            [17.0, 35.0],
        ])?;
        b.limb(&[[17.0, 42.0, 7.6], [20.0, 32.0, 5.2], [12.0, 24.0, 2.9], [8.0, 18.6, 2.3], [5.4, 8.6, 1.7], [3.4, 3.2, 1.9], [4.4, 0.8, 2.4]])?;
        b.limb(&[[59.0, 40.0, 6.4], [62.0, 28.0, 3.9], [61.0, 18.0, 2.6], [63.4, 8.6, 1.8], [65.0, 3.4, 1.9], [66.2, 0.8, 2.4]])?;
        b.limb(&[[61.0, 46.0, 9.0], [71.0, 42.6, 7.4], [79.0, 37.0, 5.6], [82.0, 34.0, 4.8]])?;
        b.limb(&[[9.4, 46.0, 1.7], [5.6, 45.0, 1.2], [3.4, 42.4, 0.3]])?;
        fine_head(&mut b, [82.0, 33.4], -0.15, false)?;
        // Only the nearer antler of each, thrown forward so that the two cross, their points on the outer side.
        let antler: [&[[f64; 3]]; 4] = [
            &[[0.0, -1.0, 2.4], [3.0, 8.0, 2.3], [10.0, 18.0, 2.1], [18.0, 26.0, 1.7], [24.0, 36.0, 0.4]],
            &[[4.6, 11.0, 1.9], [0.6, 18.0, 1.6], [1.0, 26.0, 0.4]],
            &[[11.0, 19.6, 1.9], [9.0, 28.0, 1.6], [11.0, 36.0, 0.4]],
            &[[18.0, 26.0, 1.7], [27.0, 29.0, 1.4], [34.0, 34.6, 0.4]],
        ];
        let antler: Vec<Vec<[f64; 3]>> = antler.iter().map(|p| seated(p, [84.0, 36.6], 0.0, 1.0)).collect();
        b.laid(&antler, &[], 1.4)?;
        b.hair(&[[68.0, 37.0], [72.0, 35.4], [75.6, 32.6], [70.0, 41.0], [75.0, 38.0]], [-0.15, -1.0], 5.0);
        b.mark(&[[60.0, 50.0], [63.0, 42.0], [61.0, 34.0]], FINE);
        b.mark(&[[24.4, 48.0], [27.0, 40.0], [23.6, 33.6]], FINE);
        let mut one = b.done(4.8)?;
        one.iter_mut().flat_map(|f| f.lines.iter_mut()).for_each(|l| l.weight *= 0.82);
        out.extend(one);
    }
    // The turf torn up under them.
    let clods = [[[41.0, 3.0], [39.0, 6.4]], [[45.0, 2.4], [44.6, 5.0]], [[57.0, 3.0], [58.8, 6.0]]].map(|p| line(at.path(&p), 0.6, Nib::Stroke));
    out.push(Figure { lines: clods.into(), ..Figure::default() });
    out.push(turf);
    Ok(out)
}
