//! The cost scenarios (#328 3c-1, plan §2.10 step 1): what each part of a frame takes while land is
//! painted, and which part the slow frames spend their time in. See the program's docs for the
//! scenarios, and `Phase` and `FramePart` for what each part covers.
//!
//! A frame's time is `Editor::ui`'s, as everywhere in the program. Frames at rest (a stroke drawn,
//! the next not due) are left out of the quantiles, which they would flatter; those over 4 ms are
//! counted beside them.

use fantasymapcraft_engine::{MemoryLimits, Phase};
use fantasymapcraft_testkit::conformance::corpus::Gesture;
use fantasymapcraft_testkit::land::World;
use fantasymapcraft_testkit::memfs::MemFs;
use fantasymapcraft_ui_egui::FramePart;

use super::{Args, Bench, FrameTimes, RAPID_GAP_MS, Recovery, Run, STEADY_GAP_MS, Style, WAIT_S, Zoom, ms, open_rotating, paint, pct, strokes_in_view};

/// The slow frames' bounds, in milliseconds: the bars of plan §3 (p95 and worst).
const SLOW_MS: [f64; 2] = [4.0, 12.0];
/// The slowest frames listed for each row.
const LISTED: usize = 5;

/// Every part, with what the sheet calls it; the last, `None`, is what no part covers.
const PARTS: [(Option<FramePart>, &str); FramePart::COUNT + 1] = [
    (Some(FramePart::Engine(Phase::Finish)), "finish a batch"),
    (Some(FramePart::Engine(Phase::Publish)), "publish results"),
    (Some(FramePart::Engine(Phase::Rebase)), "rebase"),
    (Some(FramePart::Engine(Phase::Evict)), "evict looks"),
    (Some(FramePart::Engine(Phase::Measure)), "measure memory"),
    (Some(FramePart::Engine(Phase::Take)), "take, the rest"),
    (Some(FramePart::Engine(Phase::TakeRoom)), "take: room"),
    (Some(FramePart::Engine(Phase::TakeEstimate)), "take: estimates"),
    (Some(FramePart::Engine(Phase::TakeEvict)), "take: evict, free"),
    (Some(FramePart::Engine(Phase::Object)), "check the object"),
    (Some(FramePart::Engine(Phase::Commit)), "commit, the rest"),
    (Some(FramePart::Engine(Phase::Append)), "commit: append"),
    (Some(FramePart::Engine(Phase::Rotate)), "commit: rotation"),
    (Some(FramePart::Engine(Phase::CommitMemory)), "commit: memory"),
    (Some(FramePart::Engine(Phase::Seal)), "pen-up: append"),
    (Some(FramePart::Strokes), "feed the pen"),
    (Some(FramePart::Canvas), "canvas, the rest"),
    (Some(FramePart::Uploads), "canvas: uploads"),
    (Some(FramePart::Coasts), "canvas: coasts"),
    (Some(FramePart::Selection), "canvas: selection"),
    (Some(FramePart::Tiles), "canvas: tiles"),
    (Some(FramePart::Picture), "canvas: picture"),
    (None, "rest of the frame"),
];

/// One frame: its time, and each part's own, in [`PARTS`]' order.
#[derive(Clone, Copy)]
pub struct Frame {
    ms: f64,
    parts: [f64; PARTS.len()],
    commits: u32,
    /// The rotations that were due in it, and those of them that were refused.
    rotations: u32,
    refused: u32,
    resting: bool,
}

impl Frame {
    /// The frame of `took` milliseconds that `passes` of `Editor::ui` made.
    pub fn new(took: f64, passes: &[FrameTimes], resting: bool) -> Frame {
        let sum = |part: FramePart| passes.iter().map(|p| ms(p.time(part))).sum::<f64>();
        let mut parts = PARTS.map(|(part, _)| part.map_or(0.0, sum));
        let covered: f64 = parts.iter().sum();
        if let Some(rest) = parts.last_mut() {
            *rest = (took - covered).max(0.0);
        }
        Frame {
            ms: took,
            parts,
            // Measured once in every commit; its append may be off the frame (3c-2c).
            commits: passes.iter().map(|p| p.entered(FramePart::Engine(Phase::CommitMemory))).sum(),
            rotations: passes.iter().map(|p| p.entered(FramePart::Engine(Phase::Rotate))).sum(),
            refused: passes.iter().map(|p| p.rotations_refused).sum(),
            resting,
        }
    }

    fn rotated(&self) -> bool {
        self.rotations > 0
    }

    /// The part it spent the most time in, by place in [`PARTS`].
    fn largest(&self) -> usize {
        (0..self.parts.len()).max_by(|&a, &b| self.parts[a].total_cmp(&self.parts[b])).unwrap_or(0)
    }

    /// Its parts of at least 0.1 ms, largest first.
    fn spent(&self) -> String {
        shares(&self.parts, |ms| (ms >= 0.1).then(|| format!("{ms:.1}")), PARTS.len())
    }
}

/// The first `most` of `of`, largest first, each named with what `say` makes of it (none: left out).
fn shares(of: &[f64; PARTS.len()], say: impl Fn(f64) -> Option<String>, most: usize) -> String {
    let mut order: Vec<usize> = (0..of.len()).collect();
    order.sort_by(|&a, &b| of[b].total_cmp(&of[a]));
    let said: Vec<String> = order.into_iter().take(most).filter_map(|i| Some(format!("{} {}", PARTS[i].1, say(of[i])?))).collect();
    if said.is_empty() { "–".to_owned() } else { said.join(", ") }
}

/// A scenario's frames, or the part of them that rotated.
struct Row {
    /// Coast, style and zoom, then wet tails, then the scenario.
    what: [String; 3],
    size: usize,
    strokes: usize,
    frames: Vec<Frame>,
    stopped: Option<String>,
}

impl Row {
    /// The frames not at rest.
    fn active(&self) -> Vec<Frame> {
        self.frames.iter().filter(|f| !f.resting).copied().collect()
    }

    fn head(&self) -> String {
        format!("| {} |", self.what.join(" | "))
    }

    /// The line of the first table.
    fn line(&self) -> String {
        let frames = self.active();
        let times: Vec<f64> = frames.iter().map(|f| f.ms).collect();
        let over = |bound: f64| frames.iter().filter(move |f| f.ms > bound);
        let spent = |bound: f64| {
            let mut sum = [0.0; PARTS.len()];
            for f in over(bound) {
                for (s, p) in sum.iter_mut().zip(f.parts) {
                    *s += p;
                }
            }
            let all: f64 = sum.iter().sum();
            shares(&sum, |ms| (all > 0.0 && ms / all >= 0.05).then(|| format!("{:.0} %", ms / all * 100.0)), 3)
        };
        let resting: Vec<f64> = self.frames.iter().filter(|f| f.resting && f.ms > SLOW_MS[0]).map(|f| f.ms).collect();
        format!(
            "{} {} / {} | {} / {} / {} | {:.1} / {:.1} / {:.1} | {} | {} | {} | {} | {} |\n{}",
            self.head(),
            self.strokes,
            self.frames.iter().map(|f| f.commits).sum::<u32>(),
            frames.len(),
            self.frames.len() - frames.len(),
            self.frames.len(),
            pct(&times, 0.5),
            pct(&times, 0.95),
            pct(&times, 1.0),
            over(SLOW_MS[0]).count(),
            spent(SLOW_MS[0]),
            over(SLOW_MS[1]).count(),
            spent(SLOW_MS[1]),
            if resting.is_empty() { "0".to_owned() } else { format!("{} (worst {:.1})", resting.len(), pct(&resting, 1.0)) },
            self.stopped.as_ref().map(|w| format!("| ↳ {w} |\n")).unwrap_or_default(),
        )
    }

    /// Each part's own time over the frames it took any of, at rest or not.
    fn parts_line(&self) -> String {
        let cells: Vec<String> = (0..PARTS.len())
            .map(|i| {
                let v: Vec<f64> = self.frames.iter().map(|f| f.parts[i]).filter(|&ms| ms > 0.0).collect();
                if v.is_empty() { "–".to_owned() } else { format!("{:.2} / {:.2} / {:.2} ({})", pct(&v, 0.5), pct(&v, 0.95), pct(&v, 1.0), v.len()) }
            })
            .collect();
        format!("{} {} |\n", self.head(), cells.join(" | "))
    }

    /// Its slowest frames, each with its parts.
    fn slowest(&self) -> String {
        let mut frames: Vec<(usize, &Frame)> = self.frames.iter().enumerate().collect();
        frames.sort_by(|a, b| b.1.ms.total_cmp(&a.1.ms));
        let line = |(at, f): &(usize, &Frame)| {
            let marks = [(f.resting, "at rest"), (f.rotated(), "rotation"), (f.refused > 0, "rotation refused"), (f.commits > 0, "commit")];
            let marks: Vec<&str> = marks.iter().filter(|(on, _)| *on).map(|(_, m)| *m).collect();
            format!("{} {at} | {} | {:.1} | {} |\n", self.head(), marks.join(", "), f.ms, f.spent())
        };
        frames.iter().take(LISTED).map(line).collect()
    }
}

/// What every configuration gave.
#[derive(Default)]
pub struct Sheet {
    rows: Vec<Row>,
}

impl Sheet {
    /// The slow frames of `size`'s rows by the part each spent the most time in: painting frames,
    /// and those at rest, over each bound.
    fn by_part(&self, size: usize) -> String {
        let frames = || self.rows.iter().filter(|r| r.size == size).flat_map(|r| &r.frames);
        let mut out = String::new();
        for (i, (_, name)) in PARTS.iter().enumerate() {
            let most = |bound: f64, rotated: bool| frames().filter(|f| f.ms > bound && f.rotated() == rotated && f.largest() == i).count();
            let worst = frames().map(|f| f.parts[i]).fold(0.0, f64::max);
            let counts = [most(SLOW_MS[0], false), most(SLOW_MS[1], false), most(SLOW_MS[0], true), most(SLOW_MS[1], true)];
            if counts.iter().any(|&n| n > 0) || worst > SLOW_MS[0] {
                out.push_str(&format!("| {size} | {name} | {} | {} | {} | {} | {worst:.1} |\n", counts[0], counts[1], counts[2], counts[3]));
            }
        }
        if out.is_empty() { format!("| {size} | no frame over {} ms | 0 | 0 | 0 | 0 | – |\n", SLOW_MS[0]) } else { out }
    }

    /// The sheet: the page to read first, then each part's time and the slowest frames.
    pub fn page(&self, rotate: u64) -> String {
        let mut sizes: Vec<usize> = self.rows.iter().map(|r| r.size).collect();
        sizes.dedup();
        let [p95, worst] = SLOW_MS;
        let count = |of: fn(&Frame) -> u32| self.rows.iter().flat_map(|r| &r.frames).map(of).sum::<u32>();
        let (rotations, refused) = (count(|f| f.rotations), count(|f| f.refused));
        let mut out = format!(
            "## What a frame costs (#328 3c-1)\n\n\
             The bars of plan §3: p95 at most {p95} ms, worst at most {worst} ms, rotation frames apart.\n\n\
             ### Slow frames by the part they spent the most time in, all scenarios together, frames at rest included\n\n\
             | coast | part | frames over {p95} ms | over {worst} ms | rotation frames over {p95} ms | over {worst} ms | that part's worst ms in any frame |\n|---|---|---|---|---|---|---|\n"
        );
        sizes.iter().for_each(|&s| out.push_str(&self.by_part(s)));
        out.push_str(&format!(
            "\n### By scenario\n\n\
             | coast | wet tails | scenario | strokes / commits | frames active / at rest / all | active frames' ms p50 / p95 / worst | over {p95} ms | where those spend their time | over {worst} ms | where those spend their time | at rest over {p95} ms |\n|---|---|---|---|---|---|---|---|---|---|---|\n"
        ));
        self.rows.iter().for_each(|r| out.push_str(&r.line()));
        out.push_str(&format!(
            "\nActive frames run from pen-down until the stroke is drawn, so they include the frames after pen-up that wait for it; in the rapid scenarios only until the next pen-down, if that comes first. Frames at rest (a stroke drawn, the next not due) are in neither the quantiles nor the counts over {p95} and {worst} ms, but in the last column. The rotations scenario rotates every {rotate} records (the app: 2,000); {} rotations fell in recorded frames, {refused} of them refused.\n\n\
             The parts, each its own time without the parts inside it: *finish a batch* is what the engine does with a batch that came back beside *publish results* (applying them), *rebase* (staging again the edits behind a change, at a publication or a commit) and *evict looks* (making room at the end of a call; what is evicted to admit a job is *take: evict, free*, with the memory freed). *Take: room* counts what the scheduler holds, *take: estimates* reads the coasts for what the jobs may need. *Check the object* is the changed object checked and put in the map (`Map::with_object_edited`) at every staging, so it is not in *publish results* and *rebase*. *Canvas: selection* prunes the selection and starts or takes its index; *canvas: tiles* finds which are wanted and asks for them; *canvas: picture* is the frame composited and the navigator. *Measure memory* is the ledger measured for the canvas's allowances; *commit: memory* the same at a commit. *Commit: append* encodes, writes and syncs the edit's group (without a recovery folder it only counts its size); *pen-up: append* does so for the sealed stroke. *Rest of the frame* is everything without a part of its own: the panels, the keys and egui; the editor's workers polled and their threads started (the engine's batches, files, jobs, the library, the pictures); batches whose thread was lost recovered; the canvas prepared before it is shown (its label, its allowances beside *measure memory*, its scene); and a commit's result said.\n\n",
            rotations,
        ));
        out.push_str("### Each part's own ms, p50 / p95 / worst (frames it took any), frames at rest included\n\n| coast | wet tails | scenario |");
        PARTS.iter().for_each(|(_, name)| out.push_str(&format!(" {name} |")));
        out.push_str(&format!("\n|---|---|---|{}\n", "---|".repeat(PARTS.len())));
        self.rows.iter().for_each(|r| out.push_str(&r.parts_line()));
        out.push_str(&format!(
            "\n### The {LISTED} slowest frames of each\n\n| coast | wet tails | scenario | frame | what fell in it | ms | its parts of 0.1 ms or more |\n|---|---|---|---|---|---|---|\n"
        ));
        self.rows.iter().for_each(|r| out.push_str(&r.slowest()));
        out
    }
}

/// How a scenario's strokes are painted.
struct Scenario {
    name: &'static str,
    count: usize,
    gap_ms: f64,
    /// Each stroke waited for until drawn.
    wait: bool,
    /// Every sample and the pen-up in one frame.
    short: bool,
    rotate: Option<u64>,
}

/// Records `s`'s frames on a map opened afresh, the first `warm` strokes (steady's) left out.
fn record(r: &mut Run, list: &[Gesture], warm: usize, s: &Scenario) -> Result<(usize, Vec<Frame>, Option<String>), String> {
    let (first, timed) = list.split_at(warm.min(list.len()));
    for g in first {
        if let Some(why) = paint(r, g, STEADY_GAP_MS, true, WAIT_S, false)?.stuck {
            return Ok((0, Vec::new(), Some(format!("stopped in the warm strokes: {why}"))));
        }
    }
    r.h.state_mut().record_frame_parts(true);
    r.cost = Some(Vec::new());
    let mut painted = 0;
    let mut stopped = None;
    for g in timed {
        let stroke = paint(r, g, s.gap_ms, s.wait, WAIT_S, s.short)?;
        painted += 1;
        if let Some(why) = stroke.stuck {
            stopped = Some(format!("stopped after {painted} strokes: {why}"));
            break;
        }
    }
    if stopped.is_none() && !s.wait {
        stopped = r.until_drawn(r.now(), &mut Vec::new(), &mut Vec::new()).err();
    }
    let frames = r.cost.take().unwrap_or_default();
    r.h.state_mut().record_frame_parts(false);
    Ok((painted, frames, stopped))
}

/// Every scenario of one configuration, wet tails off and on.
pub fn run(
    a: &Args,
    bench: &Bench,
    sheet: &mut Sheet,
    fs: &MemFs,
    (name, size, world): (&str, usize, &World),
    (style, zoom): (Style, Zoom),
) -> Result<(), String> {
    let mut scenarios = vec![
        Scenario { name: "steady", count: a.timed, gap_ms: STEADY_GAP_MS, wait: true, short: false, rotate: None },
        Scenario { name: "rapid", count: a.rapid_count, gap_ms: RAPID_GAP_MS, wait: false, short: false, rotate: None },
        Scenario { name: "rapid short", count: a.rapid_count, gap_ms: RAPID_GAP_MS, wait: false, short: true, rotate: None },
    ];
    if bench.recovery != Recovery::None {
        scenarios.push(Scenario { name: "rotations", count: a.timed, gap_ms: STEADY_GAP_MS, wait: true, short: false, rotate: Some(a.rotate_records) });
    }
    let coast = format!("{size} ({} v) {}, {} zoom", world.vertices(), style.name(), zoom.name());
    for wet in [false, true] {
        for s in &scenarios {
            eprintln!("{coast}: cost, {}, wet tails {wet}", s.name);
            let (mut r, ..) = open_rotating(fs, bench, MemoryLimits::default(), name, (zoom, Some(world)), s.rotate)?;
            r.h.state_mut().set_wet_tails_override(Some(wet));
            let list = strokes_in_view(&r, world, a.warm + s.count);
            let (strokes, frames, stopped) = record(&mut r, &list, a.warm, s)?;
            let row = |scenario: String, strokes, frames, stopped| Row {
                what: [coast.clone(), if wet { "on" } else { "off" }.to_owned(), scenario],
                size,
                strokes,
                frames,
                stopped,
            };
            if s.rotate.is_some() {
                let (rotated, others): (Vec<Frame>, Vec<Frame>) = frames.into_iter().partition(Frame::rotated);
                sheet.rows.push(row(format!("{}: the frames without one", s.name), strokes, others, stopped));
                sheet.rows.push(row(format!("{}: the rotation frames", s.name), strokes, rotated, None));
            } else {
                sheet.rows.push(row(s.name.to_owned(), strokes, frames, stopped));
            }
        }
    }
    Ok(())
}
