//! Theme tokens: the editor's colours and sizes, read by every panel from the active theme
//! (AGENTS.md rule 14), so a theme switch applies everywhere. Adapted from
//! storytold/craft-anything @ 44c89ba, `crates/ui-egui/src/theme.rs` (`Tokens`, `Tokens::get`,
//! the token set and how it is kept in the context), MIT OR Apache-2.0; see
//! `third_party/vendored.toml`.
//!
//! Changed from upstream: this editor's themes (Paper, the light default of the mockups, Studio
//! dark, and a light and a dark one of high contrast) with colours of our own, the editor's sizes (bars, tabs, tray, sheets), no confidence
//! palette and egui's default window fonts. Text on
//! every surface is at least 4.5:1 and controls 3:1 against it (rule 21).

use egui::{Color32, CornerRadius, Stroke, Visuals};

pub use fantasymapcraft_engine::settings::{Appearance, TEXT_SIZES, Theme as ThemeKind};

fn dark(kind: ThemeKind) -> bool {
    matches!(kind, ThemeKind::StudioDark | ThemeKind::ContrastDark)
}

/// Colour and size tokens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tokens {
    pub kind: ThemeKind,
    /// Title bar, context bar, tabs and tray.
    pub chrome: Color32,
    /// Around the map on the canvas.
    pub backdrop: Color32,
    /// Sheets and cards.
    pub card: Color32,
    pub card_border: Color32,
    /// The active tab, raised and joined to the tray.
    pub raised: Color32,
    pub field: Color32,
    pub field_border: Color32,
    pub hover: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    /// What an empty field shows of what goes in it: fainter than anything typed.
    pub hint: Color32,
    pub accent: Color32,
    /// Text drawn on an `accent` fill.
    pub on_accent: Color32,
    /// Pending work: a transaction not yet committed, a job running.
    pub pending: Color32,
    pub danger: Color32,
    pub success: Color32,
    /// The viewport rectangle in the navigator and the polygon being placed on the canvas.
    pub marker: Color32,
    /// What a stroke will take off the map is crossed out in this, over the thin edge beside it: the map's colours are the same in every
    /// theme, and so are these.
    pub crossed_out: Color32,
    pub crossed_out_edge: Color32,
    /// The tint over a picture of older choices (the start screen's "Updating…"): the picture at
    /// a fixed opacity over its card, so both themes dim it alike. Premultiplied.
    pub stale: Color32,
    pub radius: f32,
}

/// The app colour: a deep blue that white text passes AA on.
pub const BRAND: Color32 = Color32::from_rgb(0x16, 0x59, 0xc4);

/// The title bar's height (03-editor §4).
pub const TITLE_BAR: f32 = 40.0;
/// The smallest text's size: explanations, a symbol's name on its tile.
pub const SMALL_TEXT: f32 = 12.0;
/// How high a control is at least: what can be hit without care (WCAG 2.5.8).
pub const TARGET: f32 = 24.0;
/// The context bar's height.
pub const CONTEXT_BAR: f32 = 48.0;
/// The layer tabs' height.
pub const TABS: f32 = 44.0;
/// The tool tray's height.
pub const TRAY: f32 = 62.0;
/// The status line's height: a control's, and the line round its panel. It is the same whether a button stands on it or
/// not, so the canvas keeps its place.
pub const STATUS: f32 = TARGET + 2.0;
/// A window narrower than this (the desktop app's least width, or a wider one with large text) keeps only the title bar's
/// most needed actions.
pub const NARROW: f32 = 800.0;
/// The part of a window's height its bars may take together; the map has the rest. In a low window, or one with large
/// text, a bar that needs more rows scrolls to them.
pub const BARS: f32 = 0.6;
/// A right sheet's width; one is open at a time and it pushes the map.
pub const SHEET: f32 = 340.0;
/// The room round what is in a sheet.
pub const SHEET_MARGIN: f32 = 12.0;
/// The strip at the right sheet's left edge that changes its width, inside the sheet's margin.
pub const SHEET_EDGE: f32 = 10.0;
/// The navigator's longer side, where that is less than half the canvas's.
pub const NAVIGATOR: f32 = 160.0;
/// The height of a layer tab's picture of its layer (R5 V3g); its width follows the map's shape,
/// at most twice the height.
pub const LAYER_PICTURE: f32 = 20.0;
/// The start screen's left column (New map, Open a map…, your maps).
pub const START_COLUMN: f32 = 240.0;
/// The start screen's column of steps and Start.
pub const START_CONTROLS: f32 = 400.0;
/// The start screen's gutter: around its main area and between its steps and the picture.
pub const START_GUTTER: f32 = 24.0;
/// The Start button's height.
pub const START_HEIGHT: f32 = 40.0;
/// The padding inside the start screen's left column.
pub const START_PADDING: f32 = 12.0;
/// The room round the text of a question, and that between its title and its text.
pub const QUESTION_PADDING: f32 = 16.0;
pub const QUESTION_TITLE_GAP: f32 = 8.0;

impl Tokens {
    /// These for what is drawn over a map to mark it: the map's colours are the same in every theme, so on a dark one the marks are the
    /// light one's, with their white edges.
    pub fn over_map(&self) -> Tokens {
        if self.kind != ThemeKind::StudioDark {
            return *self;
        }
        let light = Tokens::for_kind(ThemeKind::Paper);
        Tokens { raised: light.raised, marker: light.marker, danger: light.danger, ..*self }
    }

    pub fn for_kind(kind: ThemeKind) -> Tokens {
        match kind {
            ThemeKind::System | ThemeKind::Paper => Tokens {
                kind,
                chrome: Color32::from_rgb(0xf7, 0xf6, 0xf2),
                backdrop: Color32::from_rgb(0xe4, 0xe2, 0xdc),
                card: Color32::from_rgb(0xfb, 0xfa, 0xf7),
                card_border: Color32::from_rgb(0xc9, 0xc6, 0xbe),
                raised: Color32::WHITE,
                field: Color32::WHITE,
                field_border: Color32::from_rgb(0x80, 0x7c, 0x74),
                hover: Color32::from_rgb(0xec, 0xea, 0xe4),
                text: Color32::from_rgb(0x1d, 0x1b, 0x17),
                text_dim: Color32::from_rgb(0x4a, 0x47, 0x41),
                hint: Color32::from_rgb(0x72, 0x6e, 0x66),
                accent: BRAND,
                on_accent: Color32::WHITE,
                pending: Color32::from_rgb(0x8a, 0x5a, 0x00),
                danger: Color32::from_rgb(0xb3, 0x26, 0x1e),
                success: Color32::from_rgb(0x12, 0x6b, 0x34),
                marker: Color32::from_rgb(0x16, 0x59, 0xc4),
                crossed_out: Color32::from_rgb(0x96, 0x14, 0x0e),
                crossed_out_edge: Color32::WHITE,
                stale: Color32::from_white_alpha(0x60),
                radius: 6.0,
            },
            ThemeKind::StudioDark => Tokens {
                kind,
                chrome: Color32::from_rgb(0x16, 0x17, 0x1a),
                backdrop: Color32::from_rgb(0x0f, 0x10, 0x12),
                card: Color32::from_rgb(0x1d, 0x1e, 0x21),
                card_border: Color32::from_rgb(0x3a, 0x3b, 0x3e),
                raised: Color32::from_rgb(0x26, 0x27, 0x2a),
                field: Color32::from_rgb(0x24, 0x25, 0x28),
                field_border: Color32::from_rgb(0x7a, 0x7a, 0x7a),
                hover: Color32::from_rgb(0x2c, 0x2d, 0x30),
                text: Color32::from_rgb(0xf2, 0xf1, 0xee),
                text_dim: Color32::from_rgb(0xb8, 0xb7, 0xb4),
                hint: Color32::from_rgb(0x90, 0x8f, 0x8c),
                accent: BRAND,
                on_accent: Color32::WHITE,
                pending: Color32::from_rgb(0xe8, 0xb0, 0x4a),
                danger: Color32::from_rgb(0xff, 0x7a, 0x70),
                success: Color32::from_rgb(0x6c, 0xd0, 0x9c),
                marker: Color32::from_rgb(0x74, 0xaa, 0xff),
                crossed_out: Color32::from_rgb(0x96, 0x14, 0x0e),
                crossed_out_edge: Color32::WHITE,
                stale: Color32::from_white_alpha(0x60),
                radius: 6.0,
            },
            ThemeKind::ContrastLight => Tokens {
                kind,
                chrome: Color32::WHITE,
                backdrop: Color32::from_rgb(0xf0, 0xf0, 0xf0),
                card: Color32::WHITE,
                card_border: Color32::BLACK,
                raised: Color32::WHITE,
                field: Color32::WHITE,
                field_border: Color32::BLACK,
                hover: Color32::from_rgb(0xe0, 0xe0, 0xe0),
                text: Color32::BLACK,
                text_dim: Color32::from_rgb(0x20, 0x20, 0x20),
                hint: Color32::from_rgb(0x57, 0x57, 0x57),
                accent: Color32::from_rgb(0x00, 0x32, 0x8f),
                on_accent: Color32::WHITE,
                pending: Color32::from_rgb(0x5c, 0x3a, 0x00),
                danger: Color32::from_rgb(0x8a, 0x00, 0x00),
                success: Color32::from_rgb(0x00, 0x4d, 0x1c),
                marker: Color32::from_rgb(0x00, 0x32, 0x8f),
                crossed_out: Color32::from_rgb(0x96, 0x14, 0x0e),
                crossed_out_edge: Color32::WHITE,
                stale: Color32::from_white_alpha(0x60),
                radius: 6.0,
            },
            ThemeKind::ContrastDark => Tokens {
                kind,
                chrome: Color32::BLACK,
                backdrop: Color32::from_rgb(0x14, 0x14, 0x14),
                card: Color32::BLACK,
                card_border: Color32::WHITE,
                raised: Color32::BLACK,
                field: Color32::BLACK,
                field_border: Color32::WHITE,
                hover: Color32::from_rgb(0x30, 0x30, 0x30),
                text: Color32::WHITE,
                text_dim: Color32::from_rgb(0xe6, 0xe6, 0xe6),
                hint: Color32::from_rgb(0x9a, 0x9a, 0x9a),
                accent: Color32::from_rgb(0xff, 0xd6, 0x00),
                on_accent: Color32::BLACK,
                pending: Color32::from_rgb(0xff, 0xc9, 0x66),
                danger: Color32::from_rgb(0xff, 0xa8, 0xa0),
                success: Color32::from_rgb(0x8c, 0xf0, 0xb4),
                marker: Color32::from_rgb(0xff, 0xd6, 0x00),
                crossed_out: Color32::from_rgb(0x96, 0x14, 0x0e),
                crossed_out_edge: Color32::WHITE,
                stale: Color32::from_white_alpha(0x60),
                radius: 6.0,
            },
        }
    }

    /// The tokens of the active theme.
    pub fn get(ctx: &egui::Context) -> Tokens {
        ctx.data(|d| d.get_temp::<Tokens>(id())).unwrap_or_else(|| Tokens::for_kind(ThemeKind::default()))
    }

    pub fn r(&self) -> CornerRadius {
        CornerRadius::same(u8::try_from(self.radius as i64).unwrap_or(6))
    }
}

fn id() -> egui::Id {
    egui::Id::unique("fantasymapcraft-theme")
}

/// Draws the editor with these looks from now on, on a system that is dark, light or does not say.
pub fn show(ctx: &egui::Context, looks: &Appearance, system_dark: Option<bool>) {
    apply(ctx, looks.theme.drawn(system_dark));
    ctx.set_zoom_factor(f32::from(looks.text_size) / 100.0);
    // What moved before comes back with it, and not what never did: the window may have been given no motion.
    let kept = egui::Id::unique("fmc-usual-motion");
    let before = ctx.data(|d| d.get_temp::<(f32, egui::style::ScrollAnimation, bool)>(kept));
    let now = if looks.less_motion {
        if before.is_none() {
            let s = ctx.global_style();
            let usual = (s.animation_time, s.scroll_animation, s.visuals.text_cursor.blink);
            ctx.data_mut(|d| d.insert_temp(kept, usual));
        }
        Some((0.0, egui::style::ScrollAnimation::none(), false))
    } else {
        ctx.data_mut(|d| d.remove::<(f32, egui::style::ScrollAnimation, bool)>(kept));
        before
    };
    if let Some((time, scroll, blink)) = now {
        ctx.all_styles_mut(|s| {
            s.animation_time = time;
            s.scroll_animation = scroll;
            s.visuals.text_cursor.blink = blink;
        });
    }
}

/// The look of every menu: egui's, with the entry that has the keyboard ringed, which egui's leaves to a shade of grey.
pub fn menus() -> egui::containers::menu::MenuConfig {
    egui::containers::menu::MenuConfig::new().style(|style: &mut egui::Style| {
        let ring = style.visuals.widgets.active.bg_stroke;
        egui::containers::menu::menu_style(style);
        // Room between an entry's text and its ring.
        style.spacing.button_padding.x = 6.0;
        style.visuals.widgets.active.bg_stroke = ring;
    })
}

/// The look of the menu bar's names: words with no edge, shaded under the pointer and while their menu is open, ringed
/// with the keyboard.
pub fn bar(style: &mut egui::Style) {
    let (ring, padding) = (style.visuals.widgets.active.bg_stroke, style.spacing.button_padding);
    egui::containers::menu::menu_style(style);
    style.spacing.button_padding = padding;
    let w = &mut style.visuals.widgets;
    w.active.bg_stroke = ring;
    w.open.weak_bg_fill = w.hovered.weak_bg_fill;
}

/// A check box or radio button in a menu, whose circle or square has its outline there too (3:1, rule 21).
pub fn menu_choice(ui: &mut egui::Ui, on: bool, enabled: bool, radio: bool, text: &str) -> egui::Response {
    let edge = Tokens::get(ui.ctx()).field_border;
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        w.inactive.bg_stroke = Stroke::new(1.0, edge);
        w.hovered.bg_stroke = Stroke::new(1.5, edge);
        let mut on = on;
        if radio { ui.add_enabled(enabled, egui::RadioButton::new(on, text)) } else { ui.add_enabled(enabled, egui::Checkbox::new(&mut on, text)) }
    })
    .inner
}

/// A field for one line of text, the text in the middle of its height ([`TARGET`]).
pub fn text_field(text: &mut dyn egui::TextBuffer) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(text).align(egui::Align2::LEFT_CENTER)
}

/// What `add` draws, a slider's rail in it 3:1 against the sheet (rule 21).
pub fn railed(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> egui::Response) -> egui::Response {
    let rail = Tokens::get(ui.ctx()).field_border;
    let was = std::mem::replace(&mut ui.visuals_mut().widgets.inactive.bg_fill, rail);
    let r = add(ui);
    ui.visuals_mut().widgets.inactive.bg_fill = was;
    r
}

/// `field` added to `ui`, what it shows while it is empty in the hint's ink: an example is not to be taken for something typed.
pub fn add_field(ui: &mut egui::Ui, field: egui::TextEdit<'_>) -> egui::Response {
    let ink = Tokens::get(ui.ctx()).hint;
    let was = ui.visuals_mut().weak_text_color.replace(ink);
    let r = ui.add(field);
    ui.visuals_mut().weak_text_color = was;
    r
}

/// Rings the field that is typed in: egui edges it in the colour of selected text, which a light field hides (3:1, rule 21).
pub fn ring_field(ctx: &egui::Context) {
    let field = ctx.memory(|m| m.focused()).filter(|_| ctx.text_edit_focused()).and_then(|id| ctx.read_response(id));
    if let Some(r) = field {
        let ring = ctx.global_style().visuals.widgets.active.bg_stroke;
        let painter = ctx.layer_painter(r.layer_id).with_clip_rect(r.interact_rect.expand(ring.width));
        painter.rect_stroke(r.rect, Tokens::get(ctx).r(), ring, egui::StrokeKind::Inside);
    }
}

/// Makes `kind` the active theme: its tokens, and egui's visuals from them.
pub fn apply(ctx: &egui::Context, kind: ThemeKind) {
    let t = Tokens::for_kind(kind);
    ctx.data_mut(|d| d.insert_temp(id(), t));
    let mut v = if dark(kind) { Visuals::dark() } else { Visuals::light() };
    v.panel_fill = t.chrome;
    v.window_fill = t.card;
    v.extreme_bg_color = t.field;
    // Not `override_text_color`: it would also take a selected control's text from `selection`.
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.open] {
        w.fg_stroke.color = t.text;
    }
    v.selection.bg_fill = t.accent;
    v.selection.stroke = Stroke::new(1.0, t.on_accent);
    v.hyperlink_color = t.accent;
    v.weak_text_color = Some(t.text_dim);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, t.card_border);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, t.field_border);
    v.widgets.hovered.weak_bg_fill = t.hover;
    v.widgets.active.weak_bg_fill = t.hover;
    v.widgets.active.bg_fill = t.accent;
    v.widgets.active.bg_stroke = Stroke::new(2.0, t.text);
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = t.r();
    }
    // Focus is drawn as a ring, never by colour alone.
    v.widgets.hovered.bg_stroke = Stroke::new(1.5, t.field_border);
    v.text_cursor.blink = ctx.global_style().visuals.text_cursor.blink;
    // Both of egui's styles: which of them it uses follows the system, not this choice.
    ctx.all_styles_mut(|s| s.visuals = v.clone());
    // A scroll bar shows before the pointer is over it: there is more than is seen.
    ctx.all_styles_mut(|s| {
        s.spacing.interact_size.y = TARGET;
        s.text_styles.insert(egui::TextStyle::Small, egui::FontId::proportional(SMALL_TEXT));
        s.spacing.scroll = egui::style::ScrollStyle { floating_width: 4.0, dormant_handle_opacity: 0.6, ..egui::style::ScrollStyle::floating() };
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn window_fonts_keep_ukrainian_names_drawable() {
        let ctx = egui::Context::default();
        let text = "ҐЄІЇґєії ß i Є";
        let mut output = ctx.run_ui(egui::RawInput::default(), |ctx| {
            ctx.fonts_mut(|fonts| {
                for font in [egui::FontId::proportional(18.0), egui::FontId::monospace(18.0)] {
                    assert!(fonts.has_glyphs(&font, text), "{font:?}: {text}");
                    let galley = fonts.layout_no_wrap(text.to_owned(), font, egui::Color32::WHITE);
                    assert!(galley.size().x > 0.0 && !galley.elided);
                }
            });
        });
        output.textures_delta.clear();
    }

    use super::*;

    /// `x^(12/5)` for 0 ≤ x ≤ 1 by Newton's method on `y^5 = x^12` (the maths library's `powf` is
    /// not used in this crate).
    fn pow_2_4(x: f64) -> f64 {
        if x <= 0.0 {
            return 0.0;
        }
        let target = x.powi_exact(12);
        let mut y = x;
        for _ in 0..200 {
            y -= (y.powi_exact(5) - target) / (5.0 * y.powi_exact(4));
        }
        y
    }

    trait Pow {
        fn powi_exact(self, n: u32) -> f64;
    }

    impl Pow for f64 {
        fn powi_exact(self, n: u32) -> f64 {
            (0..n).fold(1.0, |v, _| v * self)
        }
    }

    /// WCAG 2 relative luminance.
    fn luminance(c: Color32) -> f64 {
        let lin = |v: u8| {
            let s = f64::from(v) / 255.0;
            if s <= 0.04045 { s / 12.92 } else { pow_2_4((s + 0.055) / 1.055) }
        };
        0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
    }

    fn contrast(a: Color32, b: Color32) -> f64 {
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// Rule 21: text 4.5:1 on every surface it sits on, controls and markers 3:1, in every theme; a high-contrast one
    /// has 7:1 and 4.5:1.
    #[test]
    fn text_and_controls_keep_their_contrast_in_every_theme() {
        for kind in ThemeKind::ALL {
            let t = Tokens::for_kind(kind);
            let (text, controls) = if matches!(kind, ThemeKind::ContrastLight | ThemeKind::ContrastDark) { (7.0, 4.5) } else { (4.5, 3.0) };
            for (fg, bg, what) in [
                (t.text, t.chrome, "text on chrome"),
                (t.text, t.card, "text on cards"),
                (t.text, t.backdrop, "text on the backdrop"),
                (t.text, t.raised, "text on the active tab"),
                (t.text_dim, t.chrome, "dim text on chrome"),
                (t.text_dim, t.card, "dim text on cards"),
                (t.text_dim, t.raised, "dim text on the brush picker"),
                (t.hint, t.field, "an empty field's example"),
                (t.pending, t.card, "pending entries"),
                (t.pending, t.chrome, "pending notes"),
                (t.danger, t.chrome, "errors"),
                (t.danger, t.card, "errors on cards"),
                (t.danger, t.backdrop, "errors on the start screen"),
                (t.success, t.chrome, "the saved state"),
                (t.on_accent, t.accent, "text on the accent"),
            ] {
                assert!(contrast(fg, bg) >= text, "{kind:?}: {what} is {:.2}:1", contrast(fg, bg));
            }
            assert!(contrast(t.hint, t.field) < contrast(t.text_dim, t.field), "{kind:?}: an example is fainter than what is typed");
            for (fg, bg, what) in [
                (t.field_border, t.field, "field borders"),
                (t.field_border, t.card, "slider rails on the sheet"),
                (t.field_border, t.chrome, "slider rails on the context bar"),
                (t.marker, t.card, "markers on the sheet"),
                (t.marker, t.chrome, "the active tab's bar"),
                (t.marker, t.raised, "the brush picker's focus ring"),
                (t.text_dim, t.raised, "resting symbol tile borders"),
                (t.text_dim, t.hover, "hovered symbol tile borders"),
            ] {
                assert!(contrast(fg, bg) >= controls, "{kind:?}: {what} is {:.2}:1", contrast(fg, bg));
            }
        }
    }

    /// What marks things on the map looks the same in every theme, as the map does, and stands out of any ground: the line or its edge
    /// is 3:1 against it, and the one against the other.
    #[test]
    fn crosses_on_the_map_are_alike_in_every_theme_and_seen_on_any_ground() {
        let of = |kind| (Tokens::for_kind(kind).crossed_out, Tokens::for_kind(kind).crossed_out_edge);
        let (line, edge) = of(ThemeKind::Paper);
        assert!(ThemeKind::ALL.into_iter().all(|kind| of(kind) == (line, edge)));
        assert!(contrast(line, edge) >= 3.0);
        // Parchment, a sea, grass, a wood and its ink.
        let grounds = [[0xd8, 0xc4, 0x9a], [0xbe, 0xd0, 0xc6], [0x8f, 0xa8, 0x6c], [0x4f, 0x6d, 0x45], [0x33, 0x2a, 0x20]];
        for [r, g, b] in grounds {
            let ground = Color32::from_rgb(r, g, b);
            assert!(contrast(line, ground).max(contrast(edge, ground)) >= 3.0, "{ground:?}");
        }
        let parchment = Color32::from_rgb(0xd8, 0xc4, 0x9a);
        assert!(contrast(line, parchment) >= 3.0, "on parchment the line itself");
    }
}
