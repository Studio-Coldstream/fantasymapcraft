//! A mimic: a thing that is not what it seems, with teeth. Its poses: a treasure chest, its lid the upper jaw; a small house,
//! its door a mouth; a barrel, its lid thrown up; and a little stone bridge, whose arch has a tongue in it.

use super::super::form::{Space, eye, oval, smooth, teeth};
use super::{Figure, Flesh, HandError, Nib, Own, Stream, Tone, V, add, closed, dark, faint, ground, lerp, line, mark, mul, only, pane, poly, rounded};

/// The mimic in its `pose`.
pub(super) fn mimic(sea: Space, rng: &mut Stream, pose: u32) -> Result<Vec<Figure>, HandError> {
    match pose {
        0 => chest(sea, rng),
        1 => house(sea, rng),
        2 => barrel(sea, rng),
        _ => bridge(sea, rng),
    }
}

/// An eye that has woken where no eye should be: its ball under a heavy lid that slants down towards `inward`.
fn woken(sea: Space, at: V, r: f64, inward: f64, look: V) -> Result<Vec<Figure>, HandError> {
    let to = |points: &[V]| points.iter().map(|&[x, y]| add(at, mul([x * inward, y], r))).collect::<Vec<V>>();
    let look = [if sea.flip { -look[0] } else { look[0] }, -look[1]];
    let ball = eye(sea.to(at), r * sea.unit, look)?;
    let low = smooth(&to(&[[-1.35, 0.72], [0.0, 0.4], [1.3, -0.3]]), 5);
    let high = smooth(&to(&[[1.5, 0.1], [0.5, 1.3], [-1.0, 1.4], [-1.5, 0.9]]), 5);
    let ring: Vec<V> = low.iter().copied().chain(high).collect();
    let body = poly(&sea.path(&ring))?;
    let lines = vec![line(sea.path(&low), 1.6, Nib::Stroke), line(sea.path(&ring[low.len()..]), 0.8, Nib::Stroke)];
    Ok(vec![ball, Figure { body: Some(body.clone()), faces: vec![(Tone::Pale, body.clone()), (Tone::Round(1), body)], lines, ..Figure::default() }])
}

/// A tongue along `knots`, a furrow down its middle.
fn tongue(sea: Space, rng: &mut Stream, knots: &[[f64; 3]]) -> Result<Figure, HandError> {
    let mut f = Flesh { hatch: Some(1.6), ..Flesh::new(sea, 1.8) }.limb(knots)?.drawn(rng)?;
    let last = knots.len() - 1;
    let path: Vec<V> = knots[..last].iter().map(|k| [k[0], k[1] + 0.12 * k[2]]).collect();
    f.lines.push(mark(sea, &path, 0.8));
    if let Some(body) = f.body.clone() {
        f.faces.push((Tone::Round(1), body));
    }
    Ok(f)
}

/// `n` teeth along `path` in the pose's space, on its left (`s` = 1) or its right (−1).
fn row(sea: Space, rng: &mut Stream, path: &[V], n: u32, long: f64, s: f64) -> Result<Figure, HandError> {
    teeth(sea, rng, &sea.path(path), n, long, if sea.flip { s } else { -s })
}

/// A clawed foot under a thing that should have none: three toes forward.
fn claw(sea: Space, rng: &mut Stream, at: V, size: f64, ahead: f64) -> Result<Vec<Figure>, HandError> {
    let to = |points: &[V]| points.iter().map(|&[x, y]| add(at, mul([x * ahead, y], size))).collect::<Vec<V>>();
    let mut out = vec![
        Flesh { weight: 0.85, ..Flesh::small(sea, 1.2) }
            .shape(&rounded(&to(&[[-3.0, 1.0], [-2.4, 5.0], [1.6, 5.4], [3.4, 2.6], [2.0, 0.2]]), 5))?
            .drawn(rng)?,
    ];
    for (x, y) in [(-1.6, 0.2), (1.6, 0.0), (4.6, 0.8)] {
        out.push(
            Flesh { weight: 0.85, ..Flesh::small(sea, 0.8) }
                .shape(&rounded(&to(&[[x - 1.5, y], [x - 1.4, y + 2.4], [x + 0.6, y + 2.6], [x + 1.9, y + 1.0], [x + 1.2, y - 0.3]]), 4))?
                .drawn(rng)?,
        );
        out.push(dark(sea, &to(&[[x + 1.0, y + 1.5], [x + 3.3, y - 0.5], [x + 0.9, y - 0.2]]))?);
    }
    Ok(out)
}

/// Lines of the grain along a board from `a` to `b`.
fn grain(sea: Space, rng: &mut Stream, a: V, b: V, off: f64) -> Vec<super::Line> {
    let (from, to) = (rng.range(0.08, 0.3), rng.range(0.6, 0.92));
    let across = crate::hand::unit([a[1] - b[1], b[0] - a[0]]).unwrap_or([0.0, 1.0]);
    let at = |t: f64| add(lerp(a, b, t), mul(across, off));
    vec![faint(sea, &[at(from), add(at((from + to) / 2.0), mul(across, 0.35)), at(to)], 0.6)]
}

fn chest(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let mut out = vec![ground(sea, rng, &[([44.0, 0.4], 27.0), ([82.0, 2.0], 8.0)], &[[95.0, 1.2], [5.0, 0.6]])];
    // Its front runs from the left to the right, its end goes back on the right. The lid is thrown up on its hinge behind.
    let (fl, fr, br) = ([12.0, 6.0], [66.0, 4.0], [84.0, 13.0]);
    let up = |q: V, h: f64| [q[0], q[1] + h];
    // The inside of the lid, dark, and what is in the mouth.
    let lid_l = [15.0, 51.0];
    let lid_r = [71.0, 53.0];
    let maw = [up(fl, 24.0), up(fr, 24.0), up(br, 23.0), [84.0, 41.0], lid_r, lid_l, [22.0, 40.0]];
    out.push(dark(sea, &maw)?);
    // Its eyes, in the dark under the lid.
    for (x, y, r) in [(29.0, 40.4, 4.4), (63.6, 41.0, 4.6)] {
        out.extend(woken(sea, [x, y], r, if x < 44.0 { 1.0 } else { -1.0 }, [0.35, -0.5])?);
    }
    // The lid with the upper teeth.
    let lid = smooth(&[lid_l, [12.0, 60.0], [15.6, 70.0], [24.0, 77.0], [34.0, 78.6]], 6)
        .into_iter()
        .chain(smooth(&[[34.0, 78.6], [60.0, 80.0], [86.0, 80.0]], 3))
        .chain(smooth(&[[86.0, 80.0], [95.0, 75.0], [97.6, 65.0], [94.0, 55.0], [86.0, 46.0]], 6))
        .chain([lid_r])
        .collect::<Vec<V>>();
    let mut top = Flesh::new(sea, 5.0).shape(&lid)?.drawn(rng)?;
    // The round end of the lid, its boards and its iron bands.
    let end = smooth(&[lid_r, [68.6, 62.0], [71.0, 72.0], [78.0, 78.6], [86.0, 80.0]], 6);
    top.lines.push(line(sea.path(&end), 0.9, Nib::Edge));
    let face: Vec<V> = end.iter().copied().chain(smooth(&[[86.0, 80.0], [95.0, 75.0], [97.6, 65.0], [94.0, 55.0], [86.0, 46.0]], 6)).collect();
    top.faces.push((Tone::Round(1), poly(&sea.path(&face))?));
    for (a, b) in [([12.4, 58.6], [69.0, 60.6]), ([15.0, 68.6], [70.0, 69.6]), ([22.4, 75.8], [76.0, 77.0])] {
        top.lines.push(line(sea.path(&[a, b]), 0.6, Nib::Edge));
        top.lines.extend(grain(sea, rng, a, b, -2.6));
        top.lines.extend(grain(sea, rng, a, b, 2.4));
    }
    out.push(top);
    for x in [0.16, 0.76] {
        let at = |t: f64| lerp(lerp(lid_l, lid_r, x), lerp(lid_l, lid_r, x + 0.1), t);
        let bow = |t: f64| -> Vec<V> {
            let foot = at(t);
            smooth(&[foot, add(foot, [-2.6, 9.0]), add(foot, [0.4, 18.6]), add(foot, [8.4, 25.4]), add(foot, [17.4, 27.0])], 5)
        };
        let ring: Vec<V> = bow(0.0).into_iter().chain(bow(1.0).into_iter().rev()).collect();
        let mut iron = pane(sea, &ring, 0.8, true)?;
        for k in [3, 9, 15] {
            let c = lerp(bow(0.0)[k], bow(1.0)[k], 0.5);
            iron.lines.push(line(sea.path(&[add(c, [-0.5, 0.0]), add(c, [0.5, 0.0])]), 1.2, Nib::Edge));
        }
        out.push(iron);
    }
    out.push(row(sea, rng, &[lid_l, lid_r], 9, 8.4, -1.0)?);
    out.push(row(sea, rng, &[lid_r, [85.4, 46.6]], 3, 5.4, -1.0)?);
    // The tongue lolls out over the front.
    let drool = tongue(sea, rng, &[[52.0, 36.0, 6.0], [45.0, 32.0, 6.4], [38.0, 25.0, 6.4], [35.0, 14.0, 5.8], [38.0, 5.0, 4.8], [46.0, 1.4, 3.4]])?;
    // The box: front and end.
    let front = [fl, up(fl, 25.0), up(fr, 25.0), fr];
    let side = [fr, up(fr, 25.0), up(br, 24.0), br];
    let mut end = pane(sea, &side, 1.0, true)?;
    let mut hatch = super::toned(sea, rng, &poly(&sea.path(&side))?, 2.0)?;
    end.lines.append(&mut hatch);
    out.push(end);
    let mut face = Flesh { hatch: None, ..Flesh::new(sea, 2.0) }.shape(&front)?.drawn(rng)?;
    for h in [8.4, 16.8] {
        face.lines.push(line(sea.path(&[up(fl, h), up(fr, h)]), 0.6, Nib::Edge));
    }
    for h in [4.0, 12.4, 21.0] {
        face.lines.extend(grain(sea, rng, up(fl, h), up(fr, h), 0.6));
        face.lines.extend(grain(sea, rng, up(fr, h), up(br, h), -0.6));
    }
    out.push(face);
    for (a, b) in [(0.0, 0.1), (0.9, 1.0)] {
        let (p, q) = (lerp(fl, fr, a), lerp(fl, fr, b));
        let mut iron = pane(sea, &[p, up(p, 25.0), up(q, 25.0), q], 0.8, true)?;
        for h in [4.0, 12.5, 21.0] {
            let c = add(lerp(p, q, 0.5), [0.0, h]);
            iron.lines.push(line(sea.path(&[add(c, [-0.5, 0.0]), add(c, [0.5, 0.0])]), 1.2, Nib::Edge));
        }
        out.push(iron);
    }
    // Its lock, sprung.
    let mut lock = pane(sea, &rounded(&[[52.0, 14.6], [51.6, 24.0], [55.6, 26.6], [59.6, 24.0], [59.2, 14.6], [55.6, 12.6]], 4), 0.9, false)?;
    lock.faces.push((Tone::Black, poly(&sea.path(&oval([55.6, 20.8], 1.4, 1.0)))?));
    lock.faces.push((Tone::Black, poly(&sea.path(&[[55.0, 20.6], [56.2, 20.6], [56.8, 16.0], [54.4, 16.0]]))?));
    out.push(lock);
    out.push(row(sea, rng, &[up(fl, 25.0), [32.0, 30.2]], 3, 6.4, 1.0)?);
    out.push(row(sea, rng, &[[46.0, 29.8], up(fr, 25.0)], 3, 6.4, 1.0)?);
    out.push(row(sea, rng, &[up(fr, 25.0), up(br, 24.0)], 3, 5.4, 1.0)?);
    out.push(drool);
    // A coin it has let fall, for whoever comes by.
    for (at, r) in [([76.0, 3.0], 2.9), ([90.0, 5.0], 2.4), ([24.0, 0.4], 2.5)] {
        let mut coin = pane(sea, &oval(at, r, 0.55), 0.7, false)?;
        coin.lines.push(line(sea.path(&closed(&oval(at, 0.6 * r, 0.5))), 0.5, Nib::Texture));
        out.push(coin);
    }
    out.extend(claw(sea, rng, [18.0, 0.8], 1.25, -1.0)?);
    out.extend(claw(sea, rng, [64.0, -0.6], 1.25, 1.0)?);
    Ok(out)
}

fn house(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let mut out = vec![ground(sea, rng, &[([40.0, 0.0], 26.0), ([78.0, 3.0], 12.0)], &[[97.0, 4.0], [4.0, 0.6], [92.0, 2.0]])];
    // A gable end to the front and the long side going back to the right.
    let (l, r, b) = ([13.0, 3.0], [61.0, 2.0], [90.0, 10.0]);
    let (wall, top) = (31.0, [37.0, 72.0]);
    let up = |q: V, h: f64| [q[0], q[1] + h];
    let ridge = [70.0, 74.0];
    // A crooked chimney, smoking like a breath.
    let stack = [[70.0, 60.0], [69.0, 80.0], [77.0, 81.0], [79.0, 60.0]];
    out.push(pane(sea, &stack, 0.9, true)?);
    out.push(pane(sea, &[[67.6, 79.0], [67.4, 82.4], [78.6, 83.4], [78.8, 80.0]], 0.8, false)?);
    let side = [r, up(r, wall), up(b, 30.0), b];
    let mut long = pane(sea, &side, 1.0, true)?;
    long.lines.extend(super::toned(sea, rng, &poly(&sea.path(&side))?, 2.2)?);
    out.push(long);
    out.push(pane(sea, &[[71.0, 17.0], [71.0, 27.0], [80.0, 29.0], [80.0, 19.0]], 0.8, false)?);
    out.push(only(vec![line(sea.path(&[[75.5, 18.0], [75.5, 28.0]]), 0.7, Nib::Edge), line(sea.path(&[[71.0, 22.0], [80.0, 24.0]]), 0.7, Nib::Edge)]));
    // The roof's long side, sagging, its thatch ragged at the eaves.
    let eaves = super::locks(rng, &smooth(&[[96.0, 34.0], [80.0, 29.0], [66.0, 27.4]], 6), 7, 1.0, 1.8, 0.0);
    let roof: Vec<V> = smooth(&[top, [53.0, 70.6], ridge], 5)
        .into_iter()
        .chain(smooth(&[ridge, [85.0, 55.0], [96.0, 34.0]], 6))
        .chain(eaves)
        .chain(smooth(&[[66.0, 27.4], [53.0, 47.0], top], 6))
        .collect();
    let mut thatch = Flesh { hatch: Some(2.2), ..Flesh::new(sea, 3.0) }.shape(&roof)?.drawn(rng)?;
    let whole = poly(&sea.path(&roof))?;
    thatch.faces.push((Tone::Roof, whole));
    for t in [0.16, 0.34, 0.52, 0.7, 0.88] {
        for (from, to) in [(0.08, 0.36), (0.46, 0.66), (0.74, 0.94)] {
            let at = |d: f64| lerp(lerp(top, ridge, t), lerp([66.0, 27.4], [96.0, 34.0], t), d + 0.04 * t);
            thatch.lines.push(line(sea.path(&[at(from), at(to)]), 0.6, Nib::Texture));
        }
    }
    out.push(thatch);
    let gable = [l, up(l, wall), top, up(r, wall), r];
    let mut face = Flesh { hatch: None, ..Flesh::new(sea, 2.0) }.shape(&gable)?.drawn(rng)?;
    // Its timbers.
    face.lines.push(line(sea.path(&[up(l, wall), up(r, wall)]), 0.7, Nib::Edge));
    face.lines.push(line(sea.path(&[up(l, wall - 2.4), up(r, wall - 2.4)]), 0.7, Nib::Edge));
    for [a, b] in [[[35.6, 53.0], [35.8, 66.0]], [[38.4, 53.0], [38.4, 66.0]]] {
        face.lines.push(line(sea.path(&[a, b]), 0.6, Nib::Edge));
    }
    out.push(face);
    // The windows are its eyes.
    for (x, s) in [(26.0, 1.0), (49.0, -1.0)] {
        let frame = [[x - 6.0, 35.4], [x - 6.0, 46.6], [x + 6.0, 46.6], [x + 6.0, 35.4]];
        out.push(pane(sea, &frame, 1.0, true)?);
        out.extend(woken(sea, [x, 40.6], 4.4, s, [0.3, -0.5])?);
    }
    // Barge boards along the gable.
    for (a, b) in [([8.6, 28.6], top), ([65.6, 27.6], top)] {
        let w = if a[0] < 30.0 { [-0.6, 5.0] } else { [0.6, 5.0] };
        out.push(pane(sea, &[a, add(a, w), add(b, [0.0, 5.4]), b], 0.9, false)?);
    }
    // The door stands open on a gullet: a round-headed mouth, teeth all round it.
    let arch = smooth(&[[20.0, 2.0], [19.0, 15.0], [24.0, 25.4], [37.0, 29.4], [50.0, 25.4], [55.4, 15.0], [54.6, 1.4]], 7);
    out.push(pane(sea, &arch.iter().map(|q| add(mul([q[0] - 37.2, q[1]], 1.09), [37.2, 0.0])).collect::<Vec<V>>(), 0.9, false)?);
    let hole = dark(sea, &arch)?;
    out.push(Figure { body: Some(poly(&sea.path(&arch))?), ..hole });
    out.push(row(sea, rng, &arch[3..40], 9, 8.0, -1.0)?);
    out.push(row(sea, rng, &[[21.0, 1.6], [32.0, 1.6]], 2, 6.4, 1.0)?);
    out.push(row(sea, rng, &[[46.0, 1.4], [54.0, 1.4]], 2, 6.0, 1.0)?);
    // The door itself, hanging by a hinge, and the tongue laid out for a mat.
    out.push(tongue(sea, rng, &[[38.0, 11.0, 5.4], [38.6, 5.0, 6.0], [36.0, -1.0, 6.6], [28.0, -4.6, 5.0], [21.0, -5.4, 3.6]])?);
    let board = [[55.6, 2.0], [56.4, 24.0], [66.4, 21.0], [68.0, -2.6]];
    let mut door = pane(sea, &board, 1.0, false)?;
    for t in [0.33, 0.66] {
        door.lines.push(line(sea.path(&[lerp(board[0], board[3], t), lerp(board[1], board[2], t)]), 0.6, Nib::Edge));
    }
    door.lines.push(line(sea.path(&[[56.4, 17.0], [63.0, 15.0]]), 1.5, Nib::Edge));
    door.lines.push(line(sea.path(&[[56.0, 7.0], [63.4, 4.6]]), 1.5, Nib::Edge));
    out.push(door);
    Ok(out)
}

fn barrel(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let mut out = vec![ground(sea, rng, &[([50.0, 0.4], 30.0)], &[[95.0, 0.8], [6.0, 0.6]])];
    // It stands, its lid flung up like the top of a head.
    let lid_at = Own::new([48.0, 62.0], 0.035, 1.0);
    let stave = |t: f64, y: f64| {
        // Half its breadth at each height, bulging in the middle.
        let bulge = 26.0 + 6.0 * (1.0 - ((y - 24.0) / 26.0) * ((y - 24.0) / 26.0));
        [48.0 + t * bulge, y - 4.6 * (1.0 - t * t).max(0.0).sqrt() * bulge / 30.0]
    };
    let across = |y: f64| -> Vec<V> { (0..=20).map(|k| -1.0 + f64::from(k) / 10.0).map(|t| stave(t, y)).collect() };
    let up = |t: f64, a: f64, b: f64| -> Vec<V> { (0..=8).map(|k| a + (b - a) * f64::from(k) / 8.0).map(|y| stave(t, y)).collect() };
    // The dark between the barrel and its lid.
    let rim = 47.0;
    let mouth: Vec<V> = across(rim).into_iter().chain(lid_at.to(&[[27.0, 2.0], [0.0, -2.0], [-27.0, 2.0]])).collect();
    out.push(dark(sea, &mouth)?);
    // The lid, seen a little from below: its staves, its hoop.
    let cap: Vec<V> = smooth(&[[-27.6, 1.0], [-27.0, 8.0], [-23.0, 15.0]], 5)
        .into_iter()
        .chain(smooth(&[[-23.0, 15.0], [0.0, 20.0], [23.0, 15.0]], 6))
        .chain(smooth(&[[23.0, 15.0], [27.0, 8.0], [27.6, 1.0]], 5))
        .chain(smooth(&[[27.6, 1.0], [14.0, -2.6], [0.0, -3.6], [-14.0, -2.6], [-27.6, 1.0]], 5))
        .collect();
    let mut cap = Flesh::new(sea, 4.0).shape(&lid_at.to(&cap))?.drawn(rng)?;
    for x in [-19.0, -10.0, 0.0, 10.0, 19.0] {
        cap.lines.push(line(sea.path(&lid_at.to(&[[x, -3.2 + 0.006 * x * x], [0.86 * x, 18.6 - 0.007 * x * x]])), 0.6, Nib::Edge));
    }
    out.push(cap);
    let hoop: Vec<V> = lid_at
        .to(&smooth(&[[-27.6, 3.4], [0.0, -0.6], [27.6, 3.4]], 8).into_iter().chain(smooth(&[[27.0, 8.0], [0.0, 4.2], [-27.0, 8.0]], 8)).collect::<Vec<V>>());
    out.push(pane(sea, &hoop, 0.8, true)?);
    for (x, r) in [(-11.0, 4.4), (11.6, 4.8)] {
        let at = lid_at.one([x, 11.4]);
        out.push(pane(sea, &oval(at, 1.32 * r, 0.96), 0.9, true)?);
        out.extend(woken(sea, at, r, if x < 0.0 { 1.0 } else { -1.0 }, [0.3, -0.4])?);
    }
    let gum = lid_at.to(&smooth(&[[-25.6, 0.6], [-14.0, -2.6], [0.0, -3.6], [14.0, -2.6], [25.6, 0.6]], 6));
    out.push(row(sea, rng, &gum, 9, 8.6, -1.0)?);
    // The tongue comes out over the staves.
    let lick = tongue(
        sea,
        rng,
        &[[42.0, 46.0, 6.6], [50.0, 45.0, 6.6], [60.0, 40.0, 6.4], [66.0, 29.0, 5.8], [73.0, 20.0, 4.6], [83.0, 20.0, 3.4], [89.0, 26.0, 1.8]],
    )?;
    let hull: Vec<V> = across(0.0)
        .into_iter()
        .chain(up(1.0, 0.0, rim))
        .chain(across(rim).into_iter().rev())
        .chain(up(-1.0, 0.0, rim).into_iter().rev())
        .map(|q| add(q, [0.0, 4.0]))
        .collect();
    let mut cask = Flesh::new(sea, 7.0).shape(&hull)?.drawn(rng)?;
    let lift = |path: Vec<V>| path.into_iter().map(|q| add(q, [0.0, 4.0])).collect::<Vec<V>>();
    for t in [-0.8, -0.5, -0.17, 0.17, 0.5, 0.8] {
        cask.lines.push(line(sea.path(&lift(up(t, 0.4, rim - 0.4))), 0.6, Nib::Edge));
        let y = rng.range(18.0, 28.0);
        cask.lines.push(line(sea.path(&lift(up(t + 0.13, y - 5.0, y + 4.0))), 0.55, Nib::Texture));
    }
    out.push(cask);
    for y in [3.4, 14.0, 33.0, 42.0] {
        let ring: Vec<V> = lift(across(y).into_iter().chain(across(y + 4.0).into_iter().rev()).collect());
        let mut hoop = pane(sea, &ring, 0.85, true)?;
        for t in [-0.62, 0.3] {
            let c = add(stave(t, y + 2.0), [0.0, 4.0]);
            hoop.lines.push(line(sea.path(&[add(c, [-0.5, 0.0]), add(c, [0.5, 0.0])]), 1.2, Nib::Edge));
        }
        out.push(hoop);
    }
    let lip = lift(across(rim));
    out.push(row(sea, rng, &lip[1..8], 3, 7.6, 1.0)?);
    out.push(row(sea, rng, &lip[13..20], 3, 7.6, 1.0)?);
    out.push(lick);
    out.extend(claw(sea, rng, [27.0, 0.0], 1.35, -1.0)?);
    out.extend(claw(sea, rng, [68.0, 0.0], 1.35, 1.0)?);
    out.extend(claw(sea, rng, [45.0, -2.4], 1.35, 1.0)?);
    Ok(out)
}

fn bridge(sea: Space, rng: &mut Stream) -> Result<Vec<Figure>, HandError> {
    let mut out = Vec::new();
    // The far parapet, then the road over it.
    let deck = |x: f64| 44.0 - 0.0104 * (x - 50.0) * (x - 50.0);
    let along = |a: f64, b: f64, off: f64| -> Vec<V> { (0..=24).map(|k| a + (b - a) * f64::from(k) / 24.0).map(|x| [x, deck(x) + off]).collect() };
    let far: Vec<V> = along(8.0, 92.0, 6.4).into_iter().chain(along(8.0, 92.0, 15.0).into_iter().rev()).map(|q| add(q, [3.6, 0.0])).collect();
    out.push(pane(sea, &far, 0.8, true)?);
    let road: Vec<V> = along(2.0, 98.0, 0.0).into_iter().chain(along(2.0, 98.0, 7.6).into_iter().rev()).collect();
    out.push(pane(sea, &road, 0.7, false)?);
    // Its face: a great arch of a mouth between two feet of stone.
    let arch = smooth(&[[21.0, 0.0], [22.0, 13.0], [32.0, 26.0], [50.0, 31.4], [68.0, 26.0], [78.0, 13.0], [79.0, 0.0]], 8);
    let whole: Vec<V> = along(2.0, 98.0, 7.4).into_iter().chain([[97.0, 0.0]]).chain(arch.iter().rev().copied()).chain([[3.0, 0.0]]).collect();
    // The gullet under it, and the water that runs out for a tongue.
    out.push(dark(sea, &arch)?);
    out.push(tongue(sea, rng, &[[50.0, 14.0, 7.6], [50.0, 8.0, 9.0], [47.0, 2.0, 8.6], [39.0, -2.6, 6.6], [30.0, -4.4, 4.6]])?);
    let mut wall = Flesh::new(sea, 4.0).shape(&whole)?.drawn(rng)?;
    // The arch's own stones, and courses in the wall.
    for k in 0..=12 {
        let i = (arch.len() - 1) * k / 12;
        let q = arch[i];
        let out_of = crate::hand::unit([q[0] - 50.0, q[1] - 2.0]).unwrap_or([0.0, 1.0]);
        wall.lines.push(line(sea.path(&[q, add(q, mul(out_of, 5.6))]), 0.65, Nib::Edge));
    }
    let outer: Vec<V> = arch.iter().map(|&q| add(q, mul(crate::hand::unit([q[0] - 50.0, q[1] - 2.0]).unwrap_or([0.0, 1.0]), 5.6))).collect();
    wall.lines.push(line(sea.path(&outer), 0.7, Nib::Edge));
    for (a, b) in [
        ([2.4, 9.0], [13.0, 9.0]),
        ([8.0, 18.4], [15.0, 18.4]),
        ([17.0, 28.6], [24.6, 28.6]),
        ([87.0, 9.0], [97.6, 9.0]),
        ([85.0, 18.4], [92.0, 18.4]),
        ([75.4, 28.6], [83.0, 28.6]),
    ] {
        wall.lines.push(line(sea.path(&[a, b]), 0.6, Nib::Stroke));
    }
    for [x, y, h] in [[8.0, 9.4, 8.6], [11.0, 0.6, 8.0], [13.6, 18.8, 6.4], [92.0, 9.4, 8.6], [89.0, 0.6, 8.0], [86.4, 18.8, 6.4]] {
        wall.lines.push(line(sea.path(&[[x, y], [x + 0.3, y + h]]), 0.6, Nib::Stroke));
    }
    out.push(wall);
    // Teeth hang from the arch and stand up from the stream's bed.
    out.push(row(sea, rng, &arch[4..arch.len() - 4], 11, 8.0, -1.0)?);
    out.push(row(sea, rng, &[[23.0, -0.4], [37.0, -0.4]], 3, 6.0, 1.0)?);
    out.push(row(sea, rng, &[[64.0, -0.4], [77.6, -0.4]], 3, 6.0, 1.0)?);
    // The near parapet, a row of rough stones, two of them eyes.
    let mut stones = Vec::new();
    let n = 9;
    for k in 0..n {
        let (a, b) = (4.0 + 92.0 * f64::from(k) / f64::from(n), 4.0 + 92.0 * (f64::from(k) + 0.94) / f64::from(n));
        let tall = 9.0 + rng.range(-0.8, 1.2);
        let base = 6.6;
        let ring = [
            [a, deck(a) + base],
            [a + 0.4, deck(a) + base + tall],
            [(a + b) / 2.0, deck((a + b) / 2.0) + base + tall + 0.7],
            [b - 0.4, deck(b) + base + tall],
            [b, deck(b) + base],
        ];
        stones.push(super::stone(sea, rng, &ring, 0.74, false)?);
    }
    out.extend(stones);
    for (x, s) in [(35.0, 1.0), (65.0, -1.0)] {
        let socket = oval([x, 47.4], 7.0, 0.92);
        out.push(pane(sea, &socket, 1.0, true)?);
        out.extend(woken(sea, [x, 47.0], 5.2, s, [0.3, -0.6])?);
    }
    // A post with a stone cap at either end, and the road that comes down from it.
    for s in [-1.0, 1.0] {
        let to = |q: V| [50.0 + s * q[0], q[1]];
        let mut shaft = vec![to([39.6, -0.4]), to([39.6, 41.0]), to([48.6, 41.0]), to([48.6, -0.8])];
        if s < 0.0 {
            shaft.reverse();
        }
        out.push(super::stone(sea, rng, &shaft, 0.76, false)?);
        let mut cap = vec![to([38.0, 40.4]), to([38.6, 45.0]), to([44.0, 49.4]), to([49.4, 45.0]), to([50.0, 40.4])];
        if s < 0.0 {
            cap.reverse();
        }
        out.push(super::stone(sea, rng, &cap, 0.7, false)?);
        for (y, a, b) in [(12.0, 40.4, 47.6), (25.0, 40.6, 48.0)] {
            out.push(only(vec![line(sea.path(&[to([a, y]), to([b, y])]), 0.6, Nib::Stroke)]));
        }
    }
    // The banks it lies between, and ripples where the stream runs on.
    let mut lines = vec![
        mark(sea, &[[-1.0, 0.0], [8.0, -0.8], [18.0, -1.4], [22.0, -3.4], [20.0, -7.0]], 1.0),
        mark(sea, &[[101.0, 0.0], [92.0, -0.8], [82.0, -1.4], [77.0, -4.0], [79.0, -7.0]], 1.0),
        mark(sea, &[[56.0, -5.0], [62.0, -5.8], [69.0, -5.0]], 0.7),
        mark(sea, &[[60.0, -7.0], [66.0, -7.6], [72.0, -7.0]], 0.6),
    ];
    lines.extend(ground(sea, rng, &[], &[[8.0, -0.4], [93.0, -0.4], [88.0, -1.0]]).lines);
    out.push(only(lines));
    Ok(out)
}
