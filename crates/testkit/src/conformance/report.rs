//! The report: per brush and zoom, then per case and handoff, against C5; as Markdown for people and
//! JSON for tools.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::measure::{BOUNDARY_PX, Criterion, MEAN, REGION_PX, TAU_REGION, WORST};
use super::run::{CaseResult, Event, Handoff};

/// Where and on what the run was made.
#[derive(Clone, Debug)]
pub struct Header {
    /// The adapter's name and back end, and whether it is a software one.
    pub adapter: String,
    pub software: bool,
    /// The commit measured, if the caller knows it.
    pub commit: Option<String>,
    /// The corpus: what ran.
    pub corpus: Vec<String>,
    /// How land was drawn wet, and the build.
    pub land: String,
}

/// The worst of each measure over some handoffs.
#[derive(Clone, Copy, Debug, Default)]
struct Worst {
    handoffs: usize,
    failing: usize,
    worst: f64,
    edge_worst: f64,
    region: usize,
    mean: f64,
    /// The largest boundary displacement over its bound.
    boundary_ratio: f64,
    boundary_px: f64,
    one_sided: usize,
}

impl Worst {
    fn add(&mut self, h: &Handoff) {
        self.handoffs += 1;
        self.failing += usize::from(!h.failures.is_empty());
        if h.event == Event::Flush {
            // A flush is bounded by its distance only (its own table row); its colour measures are not
            // C5's.
            return;
        }
        let m = &h.measures;
        self.worst = self.worst.max(m.worst);
        self.edge_worst = self.edge_worst.max(m.edge_worst);
        self.region = self.region.max(m.region);
        self.mean = self.mean.max(m.tile_mean);
        let b = m.boundary();
        let r = if b.is_finite() { b / h.boundary_bound.max(1e-9) } else { f64::INFINITY };
        if r > self.boundary_ratio {
            self.boundary_ratio = r;
            self.boundary_px = b;
        }
        self.one_sided += m.one_sided.components + m.one_sided.holes;
    }
}

fn num(v: f64, digits: usize) -> String {
    if v.is_finite() { format!("{v:.digits$}") } else { "∞".to_owned() }
}

/// Which C5 criteria fail in `handoffs`, with how many handoffs fail each.
fn criteria(handoffs: &[&Handoff]) -> BTreeMap<Criterion, usize> {
    let mut out = BTreeMap::new();
    for h in handoffs {
        for c in &h.failures {
            *out.entry(*c).or_default() += 1;
        }
    }
    out
}

/// The verdict of each brush and zoom: every case measured and every handoff within C5.
pub fn verdicts(results: &[CaseResult]) -> BTreeMap<(String, u32), bool> {
    let mut out: BTreeMap<(String, u32), bool> = BTreeMap::new();
    for r in results {
        let e = out.entry((r.brush.clone(), r.zoom)).or_insert(true);
        *e = *e && r.passes();
    }
    out
}

/// The verdict of each brush and zoom on B.3a and B.3 item 4: every case's consequence layer
/// within its checks and no tile flipping within `T_min` without input; `None` where no case of it
/// has either.
pub fn mechanical_verdicts(results: &[CaseResult]) -> BTreeMap<(String, u32), bool> {
    let mut out: BTreeMap<(String, u32), bool> = BTreeMap::new();
    for r in results.iter().filter(|r| r.consequence.is_some() || r.temporal.is_some()) {
        let pass = r.consequence.as_ref().is_none_or(|c| c.passes()) && r.temporal.as_ref().is_none_or(|t| t.flips.is_empty());
        let e = out.entry((r.brush.clone(), r.zoom)).or_insert(true);
        *e = *e && pass;
    }
    out
}

/// The B.3a and B.3 item 4 section.
fn mechanical(s: &mut String, results: &[CaseResult]) {
    use super::consequence::{FINAL_TOLERANCE, SEAM_TOLERANCE, T_MIN_MS};
    let rs: Vec<&CaseResult> = results.iter().filter(|r| r.consequence.is_some() || r.temporal.is_some()).collect();
    if rs.is_empty() {
        return;
    }
    let _ = writeln!(s, "\n## B.3a (consequences) and B.3 item 4 (temporal), mechanical\n");
    let _ = writeln!(
        s,
        "B.3a on a land case: each new result's water line (the development look's, 1.5 map units out, 0.15 wide), and a new-coverage case's coast treatment when its file has a coast table, taken as the next consequence set, drawn tile by tile by `render`, published whole and cross-faded in over T_form on `gpu`'s compositor, every frame composited and read back. Seam: every frame against the same sets drawn whole and mixed at its weights, on the pixels either side of every tile border, worst channel ≤ {SEAM_TOLERANCE}. Spontaneous: tiles that changed between consecutive sets with no edge of the land changed within the set style's change reach (the line's reach, or the treatment's change reach). Settled: after the commit's set has faded in, the frame against the painted builder's consequences of the committed document, worst channel ≤ {FINAL_TOLERANCE}. B.3 item 4: a tile's two state changes less than {T_MIN_MS} ms apart with no new input reaching it after the first, up to the second (the first change's own input does not excuse the second; new input is only what the frame adds: newly final segments, provisional segments the last frame did not have, a tip that moved; changes counted between presentations, pen-up's flush and seal being one; marks: the ink-swap model's dries and re-wettings, a tile held wet for T_min after a change before it dries; land: the tiles the zone near the pen keeps wet, held as the marks' are).\n"
    );
    let _ = writeln!(
        s,
        "| Brush | Zoom | Cases | Frames composited | Sets (published) | Seam worst (pixels over) | Tiles changed / spontaneous | Settled worst (pixels over) | Not measured | Tile changes | Flips within T_min without input | Verdict |"
    );
    let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|---|---|---|");
    let mut groups: BTreeMap<(String, u32), Vec<&CaseResult>> = BTreeMap::new();
    for r in &rs {
        groups.entry((r.brush.clone(), r.zoom)).or_default().push(r);
    }
    let verdicts = mechanical_verdicts(results);
    let mut details: Vec<String> = Vec::new();
    for ((brush, zoom), rs) in &groups {
        let cs: Vec<&super::consequence::ConsequenceStats> = rs.iter().filter_map(|r| r.consequence.as_ref()).collect();
        let ts: Vec<&super::consequence::TemporalStats> = rs.iter().filter_map(|r| r.temporal.as_ref()).collect();
        let b3a = if cs.is_empty() {
            "— | — | — | — | — | —".to_owned()
        } else {
            let seam_worst = cs.iter().map(|c| c.seam.worst).max().unwrap_or(0);
            let seam_px: usize = cs.iter().map(|c| c.seam.pixels).sum();
            let settled = cs.iter().filter_map(|c| c.settled).fold((0u8, 0usize), |(w, p), d| (w.max(d.worst), p + d.pixels));
            format!(
                "{} | {} ({}) | {seam_worst} ({seam_px}) | {} / {} | {} ({}) | {}",
                cs.iter().map(|c| c.frames).sum::<usize>(),
                cs.iter().map(|c| c.sets).sum::<usize>(),
                cs.iter().map(|c| c.published).sum::<usize>(),
                cs.iter().map(|c| c.changed_tiles).sum::<usize>(),
                cs.iter().map(|c| c.spontaneous.len()).sum::<usize>(),
                settled.0,
                settled.1,
                cs.iter().filter(|c| c.error.is_some()).count()
            )
        };
        let temporal = if ts.is_empty() {
            "— | —".to_owned()
        } else {
            format!("{} | {}", ts.iter().map(|t| t.changes).sum::<usize>(), ts.iter().map(|t| t.flips.len()).sum::<usize>())
        };
        let pass = verdicts.get(&(brush.clone(), *zoom)).copied().unwrap_or(true);
        let _ = writeln!(s, "| {brush} | {zoom}× | {} | {b3a} | {temporal} | **{}** |", rs.len(), if pass { "pass" } else { "fail" });
        for r in rs {
            if let Some(c) = &r.consequence {
                if let Some(e) = &c.error {
                    details.push(format!("- {} ({brush}, {zoom}×): B.3a not measured: {e}", r.scene));
                }
                if c.seam.pixels > 0 {
                    details.push(format!(
                        "- {} ({brush}, {zoom}×): a seam, worst {} in frame {:?}, {} pixels",
                        r.scene, c.seam.worst, c.seam_frame, c.seam.pixels
                    ));
                }
                if c.settled.is_some_and(|d| d.pixels > 0) {
                    details.push(format!("- {} ({brush}, {zoom}×): the settled line differs from the dry derivation: {:?}", r.scene, c.settled));
                }
                details.extend(c.spontaneous.iter().take(3).map(|w| format!("- {} ({brush}, {zoom}×): {w}", r.scene)));
            }
            if let Some(t) = &r.temporal {
                details.extend(t.flips.iter().take(3).map(|f| {
                    format!(
                        "- {} ({brush}, {zoom}×): tile {:?} changed at {:.0} and {:.0} ms with no new input reaching it in between",
                        r.scene, f.cell, f.first_ms, f.second_ms
                    )
                }));
            }
        }
    }
    if !details.is_empty() {
        let _ = writeln!(s);
        for d in details {
            let _ = writeln!(s, "{d}");
        }
    }
}

/// The report as Markdown.
pub fn markdown(header: &Header, results: &[CaseResult]) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "# Conformance report (B.3, C5)\n");
    let _ = writeln!(s, "- Adapter: **{}**{}", header.adapter, if header.software { " (software: a regression run, not parity evidence)" } else { "" });
    if let Some(c) = &header.commit {
        let _ = writeln!(s, "- Commit: `{c}`");
    }
    let _ = writeln!(s, "- Corpus: {}", header.corpus.join("; "));
    let _ = writeln!(
        s,
        "- C5 as D58 amends it: every pixel that is not an edge pixel (no level's coverage strictly between 0 and 1 on either side) ΔE2000 ≤ {WORST}, and its regions above {TAU_REGION} ≤ {REGION_PX} px; edge pixels judged by the boundary and topology clauses only (their worst ΔE is shown, not judged); mean ≤ {MEAN} per {}-px tile and border; boundary ≤ {BOUNDARY_PX} px at the drawing zoom per tone level; no ink component or hole on one side only. A flush is held to the Hand's lag distance + {BOUNDARY_PX} px (CONCEPT §2.8).",
        super::measure::TILE_PX
    );
    if !header.land.is_empty() {
        let _ = writeln!(s, "- Land wet: {}", header.land);
    }
    let _ = writeln!(
        s,
        "- B.3a (the land's water line, and a case's coast treatment, on P1-G3's compositor: seam, no spontaneous change, final equality) and B.3 item 4 (`T_min` = {} ms) run: their own section and verdicts. Not run (D76 B, before release with P1-R2 and P1-R3): B.3a's lag and forming review, item 4's 60 fps capture and blind review.",
        super::consequence::T_MIN_MS
    );
    let _ = writeln!(
        s,
        "- Drying is a model, not P1-G3's compositor: ink tiles dry and wet again by brush's ink-swap predicate (`brush::ready`), a dry tile drawn by the wet overlay from its own dry contours by exact area (P1-C1) and the swap to `render`'s tiles measured at the commit; a re-wetting is measured on the frame shown before the new samples are drawn.\n"
    );

    let _ = writeln!(s, "## Verdict per brush and zoom\n");
    let _ = writeln!(
        s,
        "| Brush | Zoom | Cases (pass/all) | Handoffs failing | Worst ΔE | Edge ΔE (not judged) | Largest region px | Tile mean | Boundary px (× bound) | One-sided | Failing criteria (handoffs) | Verdict |"
    );
    let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|---|---|---|");
    let mut groups: BTreeMap<(String, u32), Vec<&CaseResult>> = BTreeMap::new();
    for r in results {
        groups.entry((r.brush.clone(), r.zoom)).or_default().push(r);
    }
    for ((brush, zoom), rs) in &groups {
        let mut w = Worst::default();
        let hs: Vec<&Handoff> = rs.iter().flat_map(|r| r.handoffs.iter()).collect();
        for h in &hs {
            w.add(h);
        }
        let pass = rs.iter().filter(|r| r.passes()).count();
        let errors = rs.iter().filter(|r| r.error.is_some()).count();
        let crit: Vec<String> = criteria(&hs).iter().map(|(c, n)| format!("{} ({n})", c.name())).collect();
        let _ = writeln!(
            s,
            "| {brush} | {zoom}× | {pass}/{}{} | {}/{} | {} | {} | {} | {} | {} ({}×) | {} | {} | **{}** |",
            rs.len(),
            if errors > 0 { format!(", {errors} not measured") } else { String::new() },
            w.failing,
            w.handoffs,
            num(w.worst, 1),
            num(w.edge_worst, 1),
            w.region,
            num(w.mean, 3),
            num(w.boundary_px, 2),
            num(w.boundary_ratio, 1),
            w.one_sided,
            if crit.is_empty() { "—".to_owned() } else { crit.join(", ") },
            if pass == rs.len() { "pass" } else { "fail" }
        );
    }

    let _ = writeln!(s, "\n## By handoff event\n");
    let _ = writeln!(
        s,
        "| Brush | Zoom | Event | Handoffs failing | Worst ΔE | Edge ΔE (not judged) | Largest region px | Tile mean | Boundary px (× bound) | One-sided |"
    );
    let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|---|");
    for ((brush, zoom), rs) in &groups {
        for event in Event::ALL {
            let hs: Vec<&Handoff> = rs.iter().flat_map(|r| r.handoffs.iter()).filter(|h| h.event == event).collect();
            if hs.is_empty() {
                continue;
            }
            let mut w = Worst::default();
            for h in &hs {
                w.add(h);
            }
            if event == Event::Flush {
                let worst = hs.iter().map(|h| h.measures.boundary() / h.boundary_bound.max(1e-9)).fold(0.0, f64::max);
                let _ = writeln!(s, "| {brush} | {zoom}× | flush | {}/{} | — | — | — | — | (× lag bound {}) | — |", w.failing, w.handoffs, num(worst, 2));
                continue;
            }
            let _ = writeln!(
                s,
                "| {brush} | {zoom}× | {} | {}/{} | {} | {} | {} | {} | {} ({}×) | {} |",
                event.name(),
                w.failing,
                w.handoffs,
                num(w.worst, 1),
                num(w.edge_worst, 1),
                w.region,
                num(w.mean, 3),
                num(w.boundary_px, 2),
                num(w.boundary_ratio, 1),
                w.one_sided
            );
        }
    }

    mechanical(&mut s, results);

    let iso: Vec<&CaseResult> = results.iter().filter(|r| !r.isolation.is_empty()).collect();
    if !iso.is_empty() {
        let _ = writeln!(s, "\n## Isolation (diagnostic, not judged)\n");
        let _ = writeln!(
            s,
            "Land (P1-C2), at the committed wet→dry handoff: the worker's edge drawn by `render` against the painted builder's dry edge (whether both draw the same polygons), and the wet fill against the worker's edge drawn by `render` (the coverage rule alone: eight samples a pixel against area). Marks, at seal:\n"
        );
        let _ = writeln!(
            s,
            "Each side's sealed frame against an exact-area reference of the contour both draw (brush's crossings and saddle decider on the stored samples; each pixel's area of each level's polygons, computed analytically). The wet pass composes the levels at each sample, then resolves (the pointwise reference); `render` lays each level's fill at its tone of its area coverage (the by-area reference, C10's dry reference). So the lattice (what the wet pass draws before a tile dries, on overlays of its own) against the pointwise reference is its antialiasing alone; the dried tiles' contours, drawn by the overlay (P1-C1) or by `render`, against the by-area reference are fitting, grid rounding and that side's area coverage; the two drawings of the contours against each other are rasterisation alone; and the two references differ by the composition alone (only where two level edges cross a pixel).\n"
        );
        let _ = writeln!(
            s,
            "| Brush | Zoom | Comparison | Cases | Worst ΔE p50 / p90 / max (edge pixels aside, D58) | Worst ≤ 10 | Edge ΔE max | Largest region px | Tile mean max | Boundary px p90 / max |"
        );
        let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|---|");
        let mut by: BTreeMap<(String, u32, String), Vec<&super::measure::Measures>> = BTreeMap::new();
        for r in &iso {
            for (what, m) in &r.isolation {
                by.entry((r.brush.clone(), r.zoom, what.clone())).or_default().push(m);
            }
        }
        let pct = |mut v: Vec<f64>, p: f64| -> f64 {
            v.sort_by(f64::total_cmp);
            v.get(((v.len() as f64 * p) as usize).min(v.len().saturating_sub(1))).copied().unwrap_or(0.0)
        };
        for ((brush, zoom, what), ms) in by {
            let worst: Vec<f64> = ms.iter().map(|m| m.worst).collect();
            let bound: Vec<f64> = ms.iter().map(|m| m.boundary()).collect();
            let _ = writeln!(
                s,
                "| {brush} | {zoom}× | {what} | {} | {} / {} / {} | {}/{} | {} | {} | {} | {} / {} |",
                ms.len(),
                num(pct(worst.clone(), 0.5), 1),
                num(pct(worst.clone(), 0.9), 1),
                num(pct(worst.clone(), 1.0), 1),
                worst.iter().filter(|w| **w <= WORST).count(),
                ms.len(),
                num(ms.iter().map(|m| m.edge_worst).fold(0.0, f64::max), 1),
                ms.iter().map(|m| m.region).max().unwrap_or(0),
                num(ms.iter().map(|m| m.tile_mean).fold(0.0, f64::max), 3),
                num(pct(bound.clone(), 0.9), 2),
                num(pct(bound, 1.0), 2)
            );
        }
    }

    let presses: Vec<&CaseResult> = results.iter().filter(|r| r.press.is_some()).collect();
    if !presses.is_empty() {
        let _ = writeln!(s, "\n## The existing coast at the press (D64)\n");
        let _ = writeln!(
            s,
            "On each of the first {} frames with input of a land stroke: the drawn frame against the land drawn dry before the stroke, outside the land the stroke changes grown by its amplitude and a pixel. Moved: the silhouettes' Hausdorff distance there, in pixels at the drawing zoom. Topology: parts or holes on one side only there. Drawn: the overlay alone, and as the feel rig shows it: laid source-over on the canvas tiles, which leave the land out while a land stroke's overlay draws it (fix round 6).\n",
            super::run::PRESS_FRAMES
        );
        let _ = writeln!(
            s,
            "| Brush | Zoom | Drawn | Cases | Frames | Moved px p50 / p95 / max | Frames moved > 0.5 px | Frames with a topology change | Cases with one |"
        );
        let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|");
        let mut by: BTreeMap<(String, u32), Vec<&CaseResult>> = BTreeMap::new();
        for r in &presses {
            by.entry((r.brush.clone(), r.zoom)).or_default().push(r);
        }
        for ((brush, zoom), rs) in by {
            let ps: Vec<&super::run::PressStats> = rs.iter().filter_map(|r| r.press.as_ref()).collect();
            for (what, moved_of, topo_of) in [
                (
                    "the overlay alone",
                    (|p: &super::run::PressStats| p.moved_px.clone()) as fn(&super::run::PressStats) -> Vec<f64>,
                    (|p: &super::run::PressStats| p.topology.clone()) as fn(&super::run::PressStats) -> Vec<usize>,
                ),
                (
                    "source-over on the canvas without the land, as the rig shows it",
                    |p: &super::run::PressStats| p.shown_moved_px.clone(),
                    |p: &super::run::PressStats| p.shown_topology.clone(),
                ),
            ] {
                let mut moved: Vec<f64> = ps.iter().flat_map(|p| moved_of(p)).collect();
                moved.sort_by(f64::total_cmp);
                let at = |q: f64| moved.get(((moved.len() as f64 * q) as usize).min(moved.len().saturating_sub(1))).copied().unwrap_or(0.0);
                let over = moved.iter().filter(|v| **v > 0.5).count();
                let topo = ps.iter().flat_map(|p| topo_of(p)).filter(|t| *t > 0).count();
                let cases = ps.iter().filter(|p| topo_of(p).iter().any(|t| *t > 0)).count();
                let _ = writeln!(
                    s,
                    "| {brush} | {zoom}× | {what} | {} | {} | {} / {} / {} | {over} | {topo} | {cases} |",
                    rs.len(),
                    moved.len(),
                    num(at(0.5), 2),
                    num(at(0.95), 2),
                    num(moved.last().copied().unwrap_or(0.0), 2)
                );
            }
        }
    }

    let tails: Vec<&CaseResult> = results.iter().filter(|r| r.tail.is_some()).collect();
    if !tails.is_empty() {
        let _ = writeln!(s, "\n## The worker tail: lag (P1-C2)\n");
        let _ = writeln!(
            s,
            "Per frame while the pen moved and at the flush: how far the rough edge shown was behind the frame's speculative outline (revisions are frames; milliseconds on the recording's clock). Compute: each result's time on the worker in this build. Pen-up: from pen-up to the worker's last result (the smooth tip roughened). Smooth tip: from the shown result's last stable vertex to the pen, in pixels at the drawing zoom (the result is calmed over its own provisional tail, at least the taper's length, and fades in over two amplitudes behind it).\n"
        );
        let _ = writeln!(
            s,
            "| Brush | Zoom | Cases | Frames | Lag frames p50 / p95 / max | Lag ms p50 / p95 / max | Compute ms p50 / p95 / max | Pen-up ms p50 / p95 / max | Smooth tip px p50 / p95 / max |"
        );
        let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|");
        let mut by: BTreeMap<(String, u32), Vec<&CaseResult>> = BTreeMap::new();
        for r in &tails {
            by.entry((r.brush.clone(), r.zoom)).or_default().push(r);
        }
        let three = |mut v: Vec<f64>, digits: usize| -> String {
            v.sort_by(f64::total_cmp);
            let at = |p: f64| v.get(((v.len() as f64 * p) as usize).min(v.len().saturating_sub(1))).copied().unwrap_or(0.0);
            format!("{} / {} / {}", num(at(0.5), digits), num(at(0.95), digits), num(v.last().copied().unwrap_or(0.0), digits))
        };
        let mut joins: Vec<String> = Vec::new();
        for ((brush, zoom), rs) in by {
            let ts: Vec<&super::run::TailStats> = rs.iter().filter_map(|r| r.tail.as_ref()).collect();
            let frames: Vec<f64> = ts.iter().flat_map(|t| t.lags.iter().map(|l| l.0 as f64)).collect();
            let ms: Vec<f64> = ts.iter().flat_map(|t| t.lags.iter().map(|l| l.1)).collect();
            let compute: Vec<f64> = ts.iter().flat_map(|t| t.compute_ms.iter().copied()).collect();
            let penup: Vec<f64> = ts.iter().filter_map(|t| t.penup_ms).collect();
            let tip: Vec<f64> = ts.iter().flat_map(|t| t.tip_px.iter().copied()).collect();
            let _ = writeln!(
                s,
                "| {brush} | {zoom}× | {} | {} | {} | {} | {} | {} | {} |",
                rs.len(),
                frames.len(),
                three(frames.clone(), 0),
                three(ms, 1),
                three(compute, 1),
                three(penup, 1),
                three(tip, 0)
            );
            let zone: Vec<f64> = ts.iter().flat_map(|t| t.zone_ms.iter().copied()).collect();
            if !zone.is_empty() {
                let ui: Vec<f64> = ts.iter().flat_map(|t| t.ui_ms.iter().copied()).collect();
                let vertices: Vec<f64> = ts.iter().flat_map(|t| t.zone_vertices.iter().map(|v| *v as f64)).collect();
                let capped: usize = ts.iter().map(|t| t.zone_capped).sum();
                let unchecked: usize = ts.iter().map(|t| t.zone_unchecked).sum();
                let draw: Vec<f64> = ts.iter().flat_map(|t| t.land_draw_ms.iter().copied()).collect();
                let rim: Vec<f64> = ts.iter().flat_map(|t| t.rim_px.iter().copied()).collect();
                let within = |b: f64| rim.iter().filter(|v| **v <= b).count();
                let (frames, topology): (usize, usize) = ts.iter().fold((0, 0), |(f, t), s| (f + s.rim_frames, t + s.rim_topology));
                let pinches: usize = ts.iter().map(|t| t.rim_pinches).sum();
                let drawn: usize = ts.iter().map(|t| t.rim_drawn_parts).sum();
                let unfactored: usize = ts.iter().map(|t| t.unfactored).sum();
                let degraded_cases = ts.iter().filter(|t| t.unfactored > 0).count();
                joins.push(format!(
                    "| {brush} | {zoom}× | {} | {} | {} | {capped} / {unchecked} | {} | {} | {} / {} | {topology} / {frames} ({pinches} pinches; drawn {drawn}) | {unfactored} ({degraded_cases} cases) | {} |",
                    zone.len(),
                    three(zone, 2),
                    three(vertices, 0),
                    three(ui, 1),
                    three(rim.clone(), 2),
                    within(0.5),
                    rim.len(),
                    three(draw, 2)
                ));
            }
        }
        if !joins.is_empty() {
            let _ = writeln!(s, "\n## The join (land edge v2)\n");
            let _ = writeln!(
                s,
                "Per frame while the pen moved: the zone near the pen (the chain past the result shown and its provisional tail, hulls grown by 8 amplitudes of the land's largest edge style; past {} vertices a rectangle), its union on the UI thread, and the speculative outline with its edge geometry for the GPU on the UI thread (the displaced edge's own cost). Rim jumps: every crossing of the zone's rim by the displaced edge (inside) or the validated edge (outside), its distance to the other edge, in pixels at the drawing zoom; D58's boundary bound is 0.5 px. A part or hole of the rim's: the joined land (validated outside the zone, displaced inside, as polygons) has more parts or holes than either edge alone; polygons that only touch (a pinch, where the rim meets a coast it nearly follows) count as one part, as the drawn frame shows them, and the pinches are counted apart; Drawn: of the frames the polygons flag, those whose drawn frame has more parts at half coverage than either edge drawn alone. Unfactored: frames whose result's factors did not fit the GPU, so the displaced edge was drawn, and measured, without the result's validation. Whole-land draw: each frame drawn, the overlay's update with the whole land (fix round 6: it takes the land tiles' place), the CPU's preparation and the GPU's work waited for.\n",
                fantasymapcraft_region::tail::MAX_ZONE_VERTICES
            );
            let _ = writeln!(
                s,
                "| Brush | Zoom | Frames | Zone union ms p50 / p95 / max | Zone vertices p50 / p95 / max | Capped / capsules unchecked | UI outline + geometry ms p50 / p95 / max | Rim jump px p50 / p95 / max | Jumps ≤ 0.5 px | Frames with a part or hole of the rim's | Frames drawn unfactored | Whole-land draw ms p50 / p95 / max |"
            );
            let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|---|---|---|");
            for j in joins {
                let _ = writeln!(s, "{j}");
            }
        }
    }

    let _ = writeln!(s, "\n## Cases\n");
    let _ =
        writeln!(s, "| Case | Brush | Zoom | Handoffs (failing) | Worst ΔE | Edge ΔE | Region px | Tile mean | Boundary px (bound) | One-sided | Failing |");
    let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|---|---|");
    for r in results {
        if let Some(e) = &r.error {
            let _ = writeln!(s, "| {} | {} | {}× | not measured: {} | | | | | | | |", r.scene, r.brush, r.zoom, e.replace('|', "/"));
            continue;
        }
        let mut w = Worst::default();
        let hs: Vec<&Handoff> = r.handoffs.iter().collect();
        for h in &hs {
            w.add(h);
        }
        let bound = hs.iter().filter(|h| h.event != Event::Flush).map(|h| h.boundary_bound).fold(f64::INFINITY, f64::min);
        let crit: Vec<String> = criteria(&hs).iter().map(|(c, n)| format!("{} ({n})", c.name())).collect();
        let _ = writeln!(
            s,
            "| {} | {} | {}× | {} ({}) | {} | {} | {} | {} | {} ({}) | {} | {} |",
            r.scene,
            r.brush,
            r.zoom,
            w.handoffs,
            w.failing,
            num(w.worst, 1),
            num(w.edge_worst, 1),
            w.region,
            num(w.mean, 3),
            num(w.boundary_px, 2),
            num(bound, 2),
            w.one_sided,
            if crit.is_empty() { "—".to_owned() } else { crit.join(", ") }
        );
    }
    let notes: Vec<&CaseResult> = results.iter().filter(|r| !r.notes.is_empty()).collect();
    if !notes.is_empty() {
        let _ = writeln!(s, "\n## The dry side's notices\n");
        for r in notes {
            let mut seen = Vec::new();
            for n in &r.notes {
                if !seen.contains(&n) {
                    seen.push(n);
                    let _ = writeln!(s, "- {} ({}, {}×): {n}", r.scene, r.brush, r.zoom);
                }
            }
        }
    }
    s
}

fn json_num(v: f64) -> serde_json::Value {
    if v.is_finite() { serde_json::json!(v) } else { serde_json::Value::Null }
}

/// The report as JSON: the header, the verdicts and every handoff's measures.
pub fn json(header: &Header, results: &[CaseResult]) -> serde_json::Value {
    let verdicts: Vec<serde_json::Value> =
        verdicts(results).into_iter().map(|((brush, zoom), pass)| serde_json::json!({ "brush": brush, "zoom": zoom, "pass": pass })).collect();
    let cases: Vec<serde_json::Value> = results
        .iter()
        .map(|r| {
            let handoffs: Vec<serde_json::Value> = r
                .handoffs
                .iter()
                .map(|h| {
                    let m = &h.measures;
                    serde_json::json!({
                        "event": h.event.name(),
                        "what": h.what,
                        "frame": h.frame,
                        "view_qpp": h.view_qpp,
                        "rect": [h.rect.x0, h.rect.y0, h.rect.x1, h.rect.y1],
                        "worst": json_num(m.worst),
                        "edge_worst": json_num(m.edge_worst),
                        "edges": m.edges,
                        "region": m.region,
                        "tile_mean": json_num(m.tile_mean),
                        "hausdorff": m.hausdorff.iter().map(|v| json_num(*v)).collect::<Vec<_>>(),
                        "boundary_bound": json_num(h.boundary_bound),
                        "one_sided": { "components": m.one_sided.components, "holes": m.one_sided.holes, "largest": m.one_sided.largest },
                        "changed": m.changed,
                        "failures": h.failures.iter().map(|c| c.name()).collect::<Vec<_>>(),
                    })
                })
                .collect();
            serde_json::json!({
                "scene": r.scene, "brush": r.brush, "zoom": r.zoom, "pass": r.passes(),
                "error": r.error, "notes": r.notes, "handoffs": handoffs,
                "stack": r.stack.as_ref().map(|st| serde_json::json!({
                    "steps": st.steps.iter().map(|(what, o)| serde_json::json!([what, match o {
                        super::stack::Outcome::Built => "built".to_owned(),
                        super::stack::Outcome::NotYet(why) => format!("not yet: {why}"),
                        super::stack::Outcome::NotRun => "not run".to_owned(),
                    }])).collect::<Vec<_>>(),
                    "hash": st.hash,
                    "painted": st.painted,
                })),
                "tail": r.tail.as_ref().map(|t| serde_json::json!({
                    "lags": t.lags.iter().map(|(f, ms)| serde_json::json!([f, json_num(*ms)])).collect::<Vec<_>>(),
                    "compute_ms": t.compute_ms.iter().map(|v| json_num(*v)).collect::<Vec<_>>(),
                    "penup_ms": t.penup_ms.map(json_num),
                    "tip_px": t.tip_px.iter().map(|v| json_num(*v)).collect::<Vec<_>>(),
                    "zone_ms": t.zone_ms.iter().map(|v| json_num(*v)).collect::<Vec<_>>(),
                    "zone_vertices": t.zone_vertices,
                    "zone_capped": t.zone_capped,
                    "zone_unchecked": t.zone_unchecked,
                    "land_draw_ms": t.land_draw_ms.iter().map(|v| json_num(*v)).collect::<Vec<_>>(),
                    "ui_ms": t.ui_ms.iter().map(|v| json_num(*v)).collect::<Vec<_>>(),
                    "rim_px": t.rim_px.iter().map(|v| json_num(*v)).collect::<Vec<_>>(),
                    "rim_frames": t.rim_frames,
                    "rim_topology": t.rim_topology,
                    "rim_pinches": t.rim_pinches,
                    "rim_drawn_parts": t.rim_drawn_parts,
                    "unfactored": t.unfactored,
                    "rim_events": t.rim_events,
                })),
                "consequence": r.consequence.as_ref().map(|c| serde_json::json!({
                    "frames": c.frames, "sets": c.sets, "published": c.published, "changed_tiles": c.changed_tiles,
                    "seam": { "worst": c.seam.worst, "pixels": c.seam.pixels, "frame": c.seam_frame },
                    "spontaneous": c.spontaneous,
                    "settled": c.settled.map(|d| serde_json::json!({ "worst": d.worst, "pixels": d.pixels })),
                    "coast": { "asked": c.coast_asked, "sets_drawn": c.coast_drawn },
                    "error": c.error, "pass": c.passes(),
                })),
                "temporal": r.temporal.as_ref().map(|t| serde_json::json!({
                    "frames": t.frames, "changes": t.changes,
                    "flips": t.flips.iter().map(|f| serde_json::json!({ "cell": [f.cell.0, f.cell.1], "first_ms": json_num(f.first_ms), "second_ms": json_num(f.second_ms) })).collect::<Vec<_>>(),
                })),
                "press": r.press.as_ref().map(|p| serde_json::json!({
                    "moved_px": p.moved_px.iter().map(|v| json_num(*v)).collect::<Vec<_>>(),
                    "topology": p.topology,
                    "shown_moved_px": p.shown_moved_px.iter().map(|v| json_num(*v)).collect::<Vec<_>>(),
                    "shown_topology": p.shown_topology,
                })),
                "isolation": r.isolation.iter().map(|(what, m)| serde_json::json!({
                    "what": what, "worst": json_num(m.worst), "edge_worst": json_num(m.edge_worst), "region": m.region, "tile_mean": json_num(m.tile_mean),
                    "hausdorff": m.hausdorff.iter().map(|v| json_num(*v)).collect::<Vec<_>>(),
                    "one_sided": { "components": m.one_sided.components, "holes": m.one_sided.holes },
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    serde_json::json!({
        "adapter": header.adapter, "software": header.software, "commit": header.commit, "corpus": header.corpus, "land": header.land,
        "c5": { "worst": WORST, "tau_region": TAU_REGION, "region_px": REGION_PX, "mean": MEAN, "boundary_px": BOUNDARY_PX },
        "verdicts": verdicts, "cases": cases,
        "mechanical_verdicts": mechanical_verdicts(results).into_iter().map(|((brush, zoom), pass)| serde_json::json!({ "brush": brush, "zoom": zoom, "pass": pass })).collect::<Vec<_>>(),
    })
}
