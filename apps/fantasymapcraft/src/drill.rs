//! Losing the graphics device on purpose, to see the window opened again (#323): development builds only. No real card is
//! touched: the program lets go of its own device, which looks the same to it.
//!
//! `FMC_LOSE_DEVICE` names when, in seconds after the start, one after the other and with commas between: `15,40`. A word after
//! the number says how:
//!
//! - `15`: the device is lost, as after a sleep or a reset.
//! - `15-drawing`: it is lost while a frame is drawn, where egui-wgpu panics.
//! - `15-opengl`: wgpu opens no window afterwards, so OpenGL does.
//! - `15-nothing`: no window can be opened afterwards. The program says so after half a minute and ends.
//! - `15-hangs`: the next window never opens nor fails, as in a driver that does not come back. The program is ended after 45 seconds.
//!
//! Three losses within ten minutes move to a software device, as real ones do.

use egui::Context;
use fantasymapcraft_ui_egui::lost::Gpu;

use crate::again::With;

#[cfg(debug_assertions)]
pub use on_purpose::Drill;

#[cfg(not(debug_assertions))]
#[derive(Default)]
pub struct Drill;

#[cfg(not(debug_assertions))]
impl Drill {
    pub fn frame(&mut self, _ctx: &Context, _gpu: Option<&Gpu>) {}
    pub fn after(&self, _ctx: &Context, _gpu: Option<Gpu>) {}
    pub fn refuses(&self, _with: With) -> Option<String> {
        None
    }
}

#[cfg(debug_assertions)]
mod on_purpose {
    use std::collections::VecDeque;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use fantasymapcraft_base::Clock as _;
    use fantasymapcraft_platform::SystemClock;

    use super::{Context, Gpu, With};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum How {
        Lost,
        Drawing,
        OpenGl,
        Nothing,
        Hangs,
    }

    fn losses(asked: &str) -> VecDeque<(Duration, How)> {
        let one = |part: &str| {
            let (when, how) = part.trim().split_once('-').unwrap_or((part.trim(), ""));
            let how = match how {
                "" => How::Lost,
                "drawing" => How::Drawing,
                "opengl" => How::OpenGl,
                "nothing" => How::Nothing,
                "hangs" => How::Hangs,
                _ => return None,
            };
            Some((Duration::from_secs(when.parse().ok()?), how))
        };
        let all = asked.split(',').filter(|part| !part.is_empty()).map(|part| one(part).ok_or(part));
        all.filter_map(|loss| loss.map_err(|part| eprintln!("FMC_LOSE_DEVICE: {part} is not understood.")).ok()).collect()
    }

    pub struct Drill {
        clock: SystemClock,
        losses: VecDeque<(Duration, How)>,
        last: Option<How>,
        /// The device goes once the frame is handed on.
        drawing: Arc<AtomicBool>,
    }

    impl Default for Drill {
        fn default() -> Drill {
            let losses = std::env::var("FMC_LOSE_DEVICE").map(|asked| losses(&asked)).unwrap_or_default();
            Drill { clock: SystemClock::new(), losses, last: None, drawing: Arc::default() }
        }
    }

    /// After every other plugin has seen a frame: where a loss is found by egui-wgpu alone.
    #[derive(Default)]
    struct WhileDrawing(Option<Gpu>, Arc<AtomicBool>);

    impl egui::Plugin for WhileDrawing {
        fn debug_name(&self) -> &'static str {
            "a graphics device lost on purpose"
        }

        fn output_hook(&mut self, _ctx: &Context, _output: &mut egui::FullOutput) {
            if let Some(gpu) = self.0.as_ref().filter(|_| self.1.swap(false, Ordering::Relaxed)) {
                gpu.device().destroy();
            }
        }
    }

    impl Drill {
        /// After a loss with `-nothing`: no window opens any more.
        #[cfg(test)]
        pub fn that_opens_nothing() -> Drill {
            Drill { last: Some(How::Nothing), ..Drill::default() }
        }

        /// A frame begins: what is due by now is lost.
        pub fn frame(&mut self, ctx: &Context, gpu: Option<&Gpu>) {
            let Some((when, how)) = self.losses.front().copied() else { return };
            let now = self.clock.now();
            if now < when {
                return ctx.request_repaint_after(when - now);
            }
            self.losses.pop_front();
            self.last = Some(how);
            let Some(gpu) = gpu else { return eprintln!("FMC_LOSE_DEVICE: this window has no device of wgpu's to lose.") };
            eprintln!("FMC_LOSE_DEVICE: {how:?}");
            if how == How::Drawing {
                self.drawing.store(true, Ordering::Relaxed);
            } else {
                gpu.device().destroy();
            }
            // wgpu tells of it once the device has done what it was at.
            ctx.request_repaint();
        }

        /// A window was opened on `ctx`, with `gpu`; after what looks at its frames.
        pub fn after(&self, ctx: &Context, gpu: Option<Gpu>) {
            ctx.add_plugin(WhileDrawing::default());
            ctx.with_plugin(|p: &mut WhileDrawing| *p = WhileDrawing(gpu, Arc::clone(&self.drawing)));
        }

        /// Why no window opens `with` that.
        pub fn refuses(&self, with: With) -> Option<String> {
            let refused = match self.last? {
                How::Lost | How::Drawing => false,
                How::OpenGl => with != With::OpenGl,
                How::Nothing => true,
                How::Hangs => loop {
                    std::thread::park();
                },
            };
            refused.then(|| "refused on purpose (FMC_LOSE_DEVICE)".to_owned())
        }
    }

    #[test]
    fn what_is_asked_is_read_and_what_is_not_understood_left_out() {
        assert_eq!(
            losses("15, 30-drawing,x,40-sometimes,50-nothing"),
            [(Duration::from_secs(15), How::Lost), (Duration::from_secs(30), How::Drawing), (Duration::from_secs(50), How::Nothing)]
        );
    }
}
