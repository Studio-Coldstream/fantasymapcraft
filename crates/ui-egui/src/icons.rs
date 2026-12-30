//! The editor's icons (D148, research 10 §5): one catalogue of id → SVG bytes for both sets,
//! prepared once by craft-ui's `SvgIconSet` and rasterised by egui_extras' SVG loader (resvg).
//!
//! - Lucide 1.84.0's glyphs, the files unchanged in `assets/icons/lucide/` (ISC AND MIT; see
//!   `third_party/vendored.toml`), under our ids (research 10 §1): only the ones the editor shows.
//! - Our own icons in `assets/icons/map/`, drawn on Lucide's grid (`ATTRIBUTION.md`).
//!
//! Every icon is drawn `currentColor` → white and tinted at draw time from the theme's tokens
//! (AGENTS.md rule 14). Lucide's stroke of 2 is drawn at the suite's 1.75; ours are 1.75 already.
//! An icon never stands alone for its meaning: the control beside or under it carries the words,
//! and its accessible name is those words (01-ux U5, §11).

use std::sync::OnceLock;

use craft_ui::icons::{SvgIconSet, SvgStyle};
use egui::{ImageSource, Vec2};

use crate::theme::Tokens;

/// A Lucide glyph by our id and its upstream file name.
macro_rules! lucide {
    ($id:literal, $file:literal) => {
        ($id, include_bytes!(concat!("../assets/icons/lucide/", $file, ".svg")))
    };
}

/// One of our map icons, whose file is named by its id.
macro_rules! map {
    ($id:literal) => {
        ($id, include_bytes!(concat!("../assets/icons/map/", $id, ".svg")))
    };
}

/// The Lucide glyphs, by our id: the ones V2 shows first (research 10 §1).
const LUCIDE: [(&str, &[u8]); 15] = [
    lucide!("chevron-left", "chevron-left"),
    lucide!("chevron-right", "chevron-right"),
    lucide!("close", "x"),
    lucide!("crosshair", "crosshair"),
    lucide!("delete", "trash"),
    lucide!("duplicate", "copy"),
    lucide!("more", "ellipsis"),
    lucide!("paste", "clipboard-paste"),
    lucide!("properties", "sliders-horizontal"),
    lucide!("rename", "pencil"),
    lucide!("select", "mouse-pointer-2"),
    lucide!("select-box", "square-dashed-mouse-pointer"),
    lucide!("select-lasso", "lasso"),
    lucide!("select-polygon", "lasso-select"),
    lucide!("use-for-new", "stamp"),
];

/// Our map icons (research 10 §1, ✱).
const MAP: [(&str, &[u8]); 35] = [
    map!("biome"),
    map!("bold-hills"),
    map!("border"),
    map!("cartouche"),
    map!("compass-rose"),
    map!("curved-label"),
    map!("eraser"),
    map!("fine-mountains"),
    map!("forests"),
    map!("hatched-mountains"),
    map!("hills"),
    map!("junction"),
    map!("lake"),
    map!("land"),
    map!("landmark"),
    map!("low-mountains"),
    map!("mountains"),
    map!("open-trees"),
    map!("outline-to-land"),
    map!("pan"),
    map!("pines"),
    map!("realm"),
    map!("river"),
    map!("river-brush"),
    map!("road"),
    map!("rocks"),
    map!("scale-bar"),
    map!("scatter"),
    map!("sea"),
    map!("sea-route"),
    map!("settlement"),
    map!("shallows"),
    map!("slender-conifers"),
    map!("soft-hills"),
    map!("wear-brush"),
];

const COUNT: usize = LUCIDE.len() + MAP.len();

/// Both sets in one catalogue.
static ICONS: [(&str, &[u8]); COUNT] = {
    let mut all: [(&str, &[u8]); COUNT] = [("", &[]); COUNT];
    let mut i = 0;
    while i < LUCIDE.len() {
        all[i] = LUCIDE[i];
        i += 1;
    }
    let mut j = 0;
    while j < MAP.len() {
        all[LUCIDE.len() + j] = MAP[j];
        j += 1;
    }
    all
};

/// Shown for an id the catalogue lacks: a neutral glyph rather than nothing.
const FALLBACK: &str = "more";

fn set() -> &'static SvgIconSet {
    static SET: OnceLock<SvgIconSet> = OnceLock::new();
    SET.get_or_init(|| SvgIconSet::new(&ICONS, SvgStyle { current_color: "white", stroke_width: Some("1.75") }, "bytes://fantasymapcraft/icons/", FALLBACK))
}

/// The app's logo (D238): a brass sextant on stitched leather, drawn as vector paths, our own
/// work (`ATTRIBUTION.md`). The full drawing, for large sizes.
pub const LOGO: &[u8] = include_bytes!("../assets/logo/sextant.svg");

/// The logo drawn plainer for small sizes: the window's and the task bar's icon.
pub const LOGO_SMALL: &[u8] = include_bytes!("../assets/logo/sextant-small.svg");

/// The window's icon: [`LOGO_SMALL`] drawn `size` pixels square; `None` when it cannot be drawn
/// (the window then has the system's own).
pub fn window_icon(size: u32) -> Option<egui::IconData> {
    logo(LOGO_SMALL, size)
}

/// A drawing of the logo ([`LOGO`], [`LOGO_SMALL`]), `size` pixels square.
pub fn logo(drawing: &[u8], size: u32) -> Option<egui::IconData> {
    let hint = egui::SizeHint::Size { width: size, height: size, maintain_aspect_ratio: true };
    let image = egui_extras::image::load_svg_bytes_with_size(drawing, hint, &Default::default()).ok()?;
    let [width, height] = image.size;
    let rgba = image.pixels.iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
    Some(egui::IconData { rgba, width: u32::try_from(width).ok()?, height: u32::try_from(height).ok()? })
}

/// Installs egui_extras' SVG loader on `ctx`, once: a second call finds it installed.
pub fn install(ctx: &egui::Context) {
    egui_extras::install_image_loaders(ctx);
}

/// Whether the catalogue has `id` (without the fallback).
pub fn contains(id: &str) -> bool {
    set().contains(id)
}

/// The prepared SVG of `id`, or of the fallback when the catalogue lacks it.
pub fn source(id: &str) -> ImageSource<'static> {
    set().source(id)
}

/// `id` as an image `size` points square, tinted with the active theme's text colour; `.tint()`
/// takes another token.
pub fn image(ctx: &egui::Context, id: &str, size: f32) -> egui::Image<'static> {
    egui::Image::new(source(id)).tint(Tokens::get(ctx).text).fit_to_exact_size(Vec2::splat(size))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::load::{ImagePoll, SizeHint};

    fn bytes_of(id: &str) -> (String, egui::load::Bytes) {
        match source(id) {
            ImageSource::Bytes { uri, bytes } => (uri.into_owned(), bytes),
            _ => (String::new(), egui::load::Bytes::Static(&[])),
        }
    }

    /// Each icon of the catalogue is its own (not the fallback), and the loader `install` puts on
    /// a context rasterises it at the tray's and rows' sizes, with ink and with empty space.
    #[test]
    fn every_icon_rasterises_at_16_and_24_px_through_the_installed_loader() {
        let ctx = egui::Context::default();
        install(&ctx);
        install(&ctx);
        for (id, _) in ICONS {
            assert!(contains(id), "{id} falls back");
            let (uri, bytes) = bytes_of(id);
            ctx.include_bytes(uri.clone(), bytes);
            for px in [16, 24] {
                let hint = SizeHint::Size { width: px, height: px, maintain_aspect_ratio: true };
                let Ok(ImagePoll::Ready { image }) = ctx.try_load_image(&uri, hint) else {
                    panic!("{id} at {px} px did not rasterise");
                };
                assert_eq!(image.size, [px as usize; 2], "{id} at {px} px");
                assert!(image.pixels.iter().any(|p| p.a() > 0), "{id} at {px} px has no ink");
                assert!(image.pixels.iter().any(|p| p.a() == 0), "{id} at {px} px is filled solid");
            }
        }
    }

    /// Every icon is stroked at the suite's 1.75, Lucide's 2 rewritten: a re-vendored file whose
    /// stroke is spelt otherwise, or a map icon drawn at another width, would stand out in a tray.
    /// Both drawings of the logo draw (resvg reads every path of them): the window's icon is
    /// square, the leather fills its middle and its rounded corners are clear.
    #[test]
    fn the_logo_draws_and_the_window_icon_is_its_small_drawing() {
        let icon = window_icon(256).unwrap();
        assert_eq!((icon.width, icon.height, icon.rgba.len()), (256, 256, 256 * 256 * 4));
        let alpha = |x: usize, y: usize| icon.rgba[(y * 256 + x) * 4 + 3];
        assert!(alpha(128, 128) == 255 && alpha(0, 0) == 0, "opaque in the middle, clear at the corner");
        let full = egui_extras::image::load_svg_bytes_with_size(
            LOGO,
            egui::SizeHint::Size { width: 512, height: 512, maintain_aspect_ratio: true },
            &Default::default(),
        )
        .unwrap();
        assert_eq!(full.size, [512, 512]);
    }

    #[test]
    fn every_icon_is_stroked_at_1_75() {
        for (id, _) in ICONS {
            let (_, bytes) = bytes_of(id);
            let svg = String::from_utf8_lossy(&bytes);
            assert!(svg.contains("stroke-width=\"1.75\""), "{id}");
            assert!(!svg.contains("stroke-width=\"2\""), "{id}");
            assert!(!svg.contains("currentColor"), "{id} keeps currentColor, so no tint applies");
        }
    }

    /// An id the catalogue lacks is drawn as the fallback, `more`; every id it has is drawn as a
    /// glyph of its own, so none as the fallback but `more` and no two alike (an id pointed at
    /// another's file, or given twice so that the last entry wins, would share one).
    #[test]
    fn an_unknown_id_falls_back_to_more_and_every_id_has_a_glyph_of_its_own() {
        let (_, more) = bytes_of("more");
        let (_, unknown) = bytes_of("no-such-icon");
        assert!(!contains("no-such-icon"));
        assert!(!unknown.is_empty(), "an unknown id is drawn as nothing");
        assert_eq!(&*unknown, &*more);
        let mut seen: Vec<(&str, egui::load::Bytes)> = Vec::new();
        for (id, _) in ICONS {
            let (_, bytes) = bytes_of(id);
            if let Some((other, _)) = seen.iter().find(|(_, b)| **b == *bytes) {
                panic!("{id} is drawn with {other}'s glyph");
            }
            seen.push((id, bytes));
        }
    }
}
