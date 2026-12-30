//! PNG export: the streamed file against the raster, the ceiling, cancellation and sink failure.

use std::sync::atomic::{AtomicU64, Ordering};

use fantasymapcraft_base::parallel::Threads;
use fantasymapcraft_derive::{CancelToken, Defs, DisplayList, MAX_RASTER_SIDE, NoProgress, Progress, RenderError, Target};
use fantasymapcraft_doc::CoreKind;
use fantasymapcraft_render::{BAND_ROWS, ExportError, write_png};

use super::*;

/// Decodes a PNG as straight RGBA8.
pub(crate) fn decode(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    assert_eq!((info.color_type, info.bit_depth), (png::ColorType::Rgba, png::BitDepth::Eight));
    buf.truncate(info.buffer_size());
    (info.width, info.height, buf)
}

/// Straight RGBA8 premultiplied, rounded to nearest: the inverse of export's unpremultiplying.
fn premultiply(straight: &[u8]) -> Vec<u8> {
    straight
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|px| {
            let a = u32::from(px[3]);
            let m = |c: u8| ((u32::from(c) * a + 127) / 255) as u8;
            [m(px[0]), m(px[1]), m(px[2]), px[3]]
        })
        .collect()
}

/// Translucent and anti-aliased content over several bands.
fn scene() -> DisplayList {
    let mut defs = Defs::default();
    let clip = defs.add_clip(px_rect(3, 10, 70, 1290)).unwrap();
    list(
        vec![
            group(CoreKind::WorldLand, 0.6, Some(clip), vec![fill(rect(5, 7, 61 * Q + 9, 1201 * Q + 3), LAND)]),
            fill(rect(31 * Q + 3, 2, 77 * Q + 11, 1299 * Q), fantasymapcraft_pack::Colour([200, 30, 30, 120])),
        ],
        defs,
    )
}

#[test]
fn the_streamed_png_is_the_rendered_image() {
    let (w, h) = (80, 1300);
    assert!(h > 2 * BAND_ROWS, "several bands");
    let dl = scene();
    let image = raster(&dl, w, h);
    let mut sink = VecSink::default();
    write_png(&dl, Target::raster(area(w, h), w, h).unwrap(), &mut sink, &CancelToken::new(), &NoProgress).unwrap();
    let (dw, dh, straight) = decode(&sink.0);
    assert_eq!((dw, dh), (w, h));
    assert!(image.rgba().as_chunks::<4>().0.iter().any(|px| px[3] != 0 && px[3] != 255), "the scene has partial alpha to round-trip");
    assert_eq!(premultiply(&straight), image.rgba());
}

#[test]
fn an_image_at_the_ceiling_streams_and_stops_within_one_band() {
    // The widest image there is: export holds one band of it, never the whole.
    struct CancelAtFirst<'a>(&'a CancelToken, AtomicU64);
    impl Progress for CancelAtFirst<'_> {
        fn report(&self, _: u64, _: u64) {
            self.1.fetch_add(1, Ordering::Relaxed);
            self.0.cancel();
        }
    }
    let token = CancelToken::new();
    let progress = CancelAtFirst(&token, AtomicU64::new(0));
    let side = MAX_RASTER_SIDE;
    let target = Target::raster(area(side, side), side, side).unwrap();
    let mut sink = VecSink::default();
    let dl = list(vec![fill(px_rect(0, 0, 100, 100), LAND)], Defs::default());
    assert_eq!(write_png(&dl, target, &mut sink, &token, &progress), Err(ExportError::Render(RenderError::Cancelled)));
    assert_eq!(progress.1.load(Ordering::Relaxed), 1, "one band, then the cancel");
    assert!(!sink.0.is_empty(), "the first band was streamed out");
}

#[test]
fn a_sink_that_refuses_is_reported_as_a_write_failure() {
    let dl = scene();
    let target = Target::raster(area(80, 1300), 80, 1300).unwrap();
    let err = write_png(&dl, target, &mut FullSink { room: 100 }, &CancelToken::new(), &NoProgress).unwrap_err();
    assert!(matches!(err, ExportError::Write { .. }), "{err:?}");
}

#[test]
fn a_refusal_at_any_write_fails_the_export_including_the_last() {
    let dl = scene();
    let target = Target::raster(area(80, 1300), 80, 1300).unwrap();
    let mut counting = FailAt { fail_at: usize::MAX, calls: 0 };
    write_png(&dl, target, &mut counting, &CancelToken::new(), &NoProgress).unwrap();
    assert!(counting.calls > 2, "the file is written in several calls");
    for fail_at in 0..counting.calls {
        let err = write_png(&dl, target, &mut FailAt { fail_at, calls: 0 }, &CancelToken::new(), &NoProgress).unwrap_err();
        assert!(matches!(err, ExportError::Write { .. }), "write {fail_at} of {}: {err:?}", counting.calls);
    }
}

#[test]
fn a_refusal_at_any_write_fails_the_svg_export() {
    // Enough vertices for several chunks.
    let ring = |i: i64| {
        let points = (0..20_000).map(|k| GridPoint::new(i * 64 + k, (k % 2) * 7 + 100)).chain([GridPoint::new(i * 64 + 20_000, 0), GridPoint::new(i * 64, 0)]);
        Arc::new(MultiPolygon::new([Polygon::new(Ring::new(points, &fantasymapcraft_base::Limits::default()).unwrap(), [])]))
    };
    let dl = list((0..4).map(|i| fill(ring(i), LAND)).collect(), Defs::default());
    let mut counting = FailAt { fail_at: usize::MAX, calls: 0 };
    fantasymapcraft_render::write_svg(&dl, area(64, 64), &mut counting, &CancelToken::new(), &NoProgress).unwrap();
    assert!(counting.calls > 2, "the document is written in several chunks");
    for fail_at in 0..counting.calls {
        let err = fantasymapcraft_render::write_svg(&dl, area(64, 64), &mut FailAt { fail_at, calls: 0 }, &CancelToken::new(), &NoProgress).unwrap_err();
        assert!(matches!(err, ExportError::Write { .. }), "write {fail_at}: {err:?}");
    }
}

#[test]
fn a_refusal_at_any_byte_fails_the_export_and_never_panics() {
    // Small enough to refuse at every byte offset of the file.
    let dl = list(vec![fill(rect(5, 7, 30 * Q + 3, 21 * Q + 9), Colour([200, 30, 30, 120]))], Defs::default());
    let target = Target::raster(area(40, 24), 40, 24).unwrap();
    let mut whole = VecSink::default();
    write_png(&dl, target, &mut whole, &CancelToken::new(), &NoProgress).unwrap();
    for at in 0..whole.0.len() {
        let err = write_png(&dl, target, &mut FailAtByte { at, taken: 0 }, &CancelToken::new(), &NoProgress).unwrap_err();
        assert!(matches!(err, ExportError::Write { .. }), "byte {at}: {err:?}");
    }
    // Several chunks of compressed data: the final bytes, where the compressor finishes.
    let mut seed: u64 = 1;
    let mut next = |m: i64| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((seed >> 33) % m as u64) as i64
    };
    let items = (0..3000)
        .map(|_| {
            let (x, y) = (next(76 * Q), next(1296 * Q));
            let colour = Colour([next(256) as u8, next(256) as u8, next(256) as u8, 255]);
            fill(rect(x, y, x + 1 + next(4 * Q), y + 1 + next(4 * Q)), colour)
        })
        .collect();
    let dl = list(items, Defs::default());
    let target = Target::raster(area(80, 1300), 80, 1300).unwrap();
    let mut whole = VecSink::default();
    write_png(&dl, target, &mut whole, &CancelToken::new(), &NoProgress).unwrap();
    assert!(whole.0.len() > 3 * 4096, "several chunks");
    for at in whole.0.len().saturating_sub(64)..whole.0.len() {
        let err = write_png(&dl, target, &mut FailAtByte { at, taken: 0 }, &CancelToken::new(), &NoProgress).unwrap_err();
        assert!(matches!(err, ExportError::Write { .. }), "byte {at}: {err:?}");
    }
}

#[test]
fn a_cancel_from_the_final_progress_report_is_honoured() {
    let dl = scene();
    let (w, h) = (80, 1300);
    let token = CancelToken::new();
    let raster = fantasymapcraft_derive::Backend::render(
        &fantasymapcraft_render::CpuBackend,
        &dl,
        Target::raster(area(w, h), w, h).unwrap(),
        &token,
        &CancelAtEnd(&token),
    );
    assert_eq!(raster, Err(RenderError::Cancelled), "raster");
    let token = CancelToken::new();
    let png = write_png(&dl, Target::raster(area(w, h), w, h).unwrap(), &mut VecSink::default(), &token, &CancelAtEnd(&token));
    assert_eq!(png, Err(ExportError::Render(RenderError::Cancelled)), "png");
    let token = CancelToken::new();
    let svg = fantasymapcraft_render::write_svg(&dl, area(w, h), &mut VecSink::default(), &token, &CancelAtEnd(&token));
    assert_eq!(svg, Err(ExportError::Render(RenderError::Cancelled)), "svg");
}

/// Cancelling while the bands are planned (after the scene is prepared, before anything is drawn
/// or written) stops the planning at its next check, and nothing reaches the sink.
#[test]
fn a_cancel_while_bands_are_planned_stops_it_and_writes_nothing() {
    struct CancelWhenPlanning<'a> {
        cancel: &'a CancelToken,
        prepared: u64,
        seen: AtomicU64,
        after: AtomicU64,
    }
    impl Progress for CancelWhenPlanning<'_> {
        fn report(&self, done: u64, _: u64) {
            // Preparing ends at its count once; planning then reports that count as a sign of
            // life: cancel at its first such report.
            if done == self.prepared && self.seen.fetch_add(1, Ordering::Relaxed) == 1 {
                self.cancel.cancel();
                return;
            }
            if self.cancel.is_cancelled() {
                self.after.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    // Many long rings, so planning has many checks to make.
    let items: Vec<Item> = (0..200)
        .map(|k| {
            let mut ring: Vec<GridPoint> = (0..400).map(|i| GridPoint::new(i * 2 * Q + k, ((i % 2) * 300 + k) * Q)).collect();
            ring.extend([GridPoint::new(800 * Q, -10 * Q), GridPoint::new(k, -10 * Q)]);
            let ring = fantasymapcraft_geom::Ring::new(ring, &Limits::default()).unwrap();
            fill(
                Arc::new(fantasymapcraft_geom::MultiPolygon::new([fantasymapcraft_geom::Polygon::new(
                    ring.with_winding(fantasymapcraft_geom::Winding::CounterClockwise),
                    [],
                )])),
                LAND,
            )
        })
        .collect();
    let dl = list(items, Defs::default());
    let target = Target::raster(area(1024, 1024), 1024, 1024).unwrap();
    let probe = fantasymapcraft_render::Raster::prepare(&dl, target, &CancelToken::new(), &NoProgress).unwrap();
    let prepared = probe.progress_total() - u64::from(probe.bands());
    let cancel = CancelToken::new();
    let progress = CancelWhenPlanning { cancel: &cancel, prepared, seen: AtomicU64::new(0), after: AtomicU64::new(0) };
    let mut sink = VecSink(Vec::new());
    let e = fantasymapcraft_render::write_png_within(&dl, target, &mut sink, &Threads(1), &cancel, &progress, u64::MAX).unwrap_err();
    assert_eq!(e, fantasymapcraft_render::ExportError::Render(fantasymapcraft_render::RenderError::Cancelled));
    assert!(sink.0.is_empty(), "nothing is written before the plan is made");
    assert!(progress.seen.load(Ordering::Relaxed) >= 2, "the cancel came while planning");
    assert!(progress.after.load(Ordering::Relaxed) == 0, "the cancel was seen at the next check, before another report");
}

/// `write_png_within` plans before writing and counts the encoder beside drawing: an
/// allowance that exactly fits the thinnest (four-row) parts' drawing still refuses,
/// because the encoder needs room too, and nothing reaches the sink; the allowance the
/// refusal names fits, and what the export reports needing stays within it.
#[test]
fn write_png_within_refuses_over_budget_before_writing_and_counts_the_encoder() {
    let dl = scene();
    let target = Target::raster(area(80, 1300), 80, 1300).unwrap();
    let probe = fantasymapcraft_render::Raster::prepare(&dl, target, &CancelToken::new(), &NoProgress).unwrap();
    let drawing = match probe.plan(0, 0, &CancelToken::new(), &NoProgress) {
        Err(ExportError::OverBudget { needed, allowance }) => {
            assert_eq!(allowance, 0);
            needed
        }
        other => panic!("expected an OverBudget refusal at no allowance, got {other:?}"),
    };
    assert!(drawing > 0, "four rows of drawing need some memory");
    let mut sink = VecSink::default();
    let (needed, allowance) = match fantasymapcraft_render::write_png_within(&dl, target, &mut sink, &Threads(2), &CancelToken::new(), &NoProgress, drawing) {
        Err(ExportError::OverBudget { needed, allowance }) => (needed, allowance),
        other => panic!("expected the encoder to put it over budget, got {other:?}"),
    };
    assert_eq!(allowance, drawing);
    assert!(needed > allowance, "with the encoder counted, four rows need {needed} of {allowance}");
    assert!(sink.0.is_empty(), "the plan refuses before anything is written");
    let mut sink = VecSink::default();
    let most = fantasymapcraft_render::write_png_within(&dl, target, &mut sink, &Threads(2), &CancelToken::new(), &NoProgress, needed).unwrap();
    assert!(most <= needed, "the most a part needed ({most}) stays within the allowance ({needed})");
    assert!(most > drawing, "the most a part needed ({most}) counts the encoder beside drawing ({drawing})");
    assert!(!sink.0.is_empty(), "the export is written once it fits");
}

/// Parts drawn at once, on however many threads and within whatever allowance, make the file the bands drawn one after
/// another make, and what is held at most hangs on the allowance alone.
#[test]
fn a_picture_drawn_on_several_threads_is_the_same_file() {
    let dl = scene();
    let target = Target::raster(area(80, 1300), 80, 1300).unwrap();
    let mut plain = VecSink::default();
    write_png(&dl, target, &mut plain, &CancelToken::new(), &NoProgress).unwrap();
    let run = |threads: usize, allowance: u64| {
        let (told, mut sink) = (Rising::default(), VecSink::default());
        let most = fantasymapcraft_render::write_png_within(&dl, target, &mut sink, &Threads(threads), &CancelToken::new(), &told, allowance).unwrap();
        assert!(sink.0 == plain.0, "{threads} threads within {allowance}: the same file");
        assert!(most <= allowance, "{most} held of {allowance}");
        assert!(!told.fell.load(Ordering::Relaxed), "progress never falls");
        most
    };
    // More parts are drawn at once than there are bands to plan.
    let most_at_once = Widest(std::sync::atomic::AtomicUsize::new(0));
    let mut sink = VecSink::default();
    fantasymapcraft_render::write_png_within(&dl, target, &mut sink, &most_at_once, &CancelToken::new(), &NoProgress, u64::MAX).unwrap();
    assert!(most_at_once.0.load(Ordering::Relaxed) > 1300_usize.div_ceil(BAND_ROWS as usize));
    let roomy = run(1, u64::MAX);
    assert_eq!(run(5, u64::MAX), roomy);
    let tight = run(5, roomy / 2);
    assert_eq!(run(1, roomy / 2), tight);
    assert!(tight < roomy, "fewer at once where less fits");
}

/// The most jobs asked for at once.
struct Widest(std::sync::atomic::AtomicUsize);

impl fantasymapcraft_base::Parallel for Widest {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        self.0.fetch_max(n, Ordering::Relaxed);
        Threads(n).for_each_index(n, job);
    }
}

/// Whether what was told ever fell.
#[derive(Default)]
struct Rising {
    last: AtomicU64,
    fell: std::sync::atomic::AtomicBool,
}

impl Progress for Rising {
    fn report(&self, done: u64, _total: u64) {
        if self.last.swap(done, Ordering::Relaxed) > done {
            self.fell.store(true, Ordering::Relaxed);
        }
    }
}
