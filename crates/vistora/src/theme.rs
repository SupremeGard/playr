use std::borrow::Cow;

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Fill, Rgba, Styled as _, Window, px, rgb, transparent_black};

use crate::services::playback::player_accessibility::{
    AccessibilitySettings, sanitize_text_scale_percent,
};

/// Base background token (`#080706`).
#[expect(
    clippy::unreadable_literal,
    reason = "palette values are RRGGBB hex by definition; grouping the digits would obscure the brand colours (see module doc)"
)]
pub const BG: u32 = 0x080706;

/// Primary panel surface (`#13110f`).
#[expect(
    clippy::unreadable_literal,
    reason = "palette values are RRGGBB hex by definition; grouping the digits would obscure the brand colours (see module doc)"
)]
pub const SURFACE_1: u32 = 0x13110F;

/// Raised surface / input / menu surface (`#1d1a16`).
#[expect(
    clippy::unreadable_literal,
    reason = "palette values are RRGGBB hex by definition; grouping the digits would obscure the brand colours (see module doc)"
)]
pub const SURFACE_2: u32 = 0x1D1A16;

/// Primary text token (`#f5efe6`).
#[expect(
    clippy::unreadable_literal,
    reason = "palette values are RRGGBB hex by definition; grouping the digits would obscure the brand colours (see module doc)"
)]
pub const TEXT: u32 = 0xF5EFE6;

/// Muted text token (`#a0968a`).
#[expect(
    clippy::unreadable_literal,
    reason = "palette values are RRGGBB hex by definition; grouping the digits would obscure the brand colours (see module doc)"
)]
pub const MUTED: u32 = 0xA0968A;

/// Amber accent token (`#f2a93b`).
#[expect(
    clippy::unreadable_literal,
    reason = "palette values are RRGGBB hex by definition; grouping the digits would obscure the brand colours (see module doc)"
)]
pub const ACCENT: u32 = 0xF2A93B;

/// Text on amber accent surfaces (`#1a1005`).
#[expect(
    clippy::unreadable_literal,
    reason = "palette values are RRGGBB hex by definition; grouping the digits would obscure the brand colours (see module doc)"
)]
pub const ACCENT_FOREGROUND: u32 = 0x1A1005;

/// Cream primary button fill (`#f5efe6`).
pub const PRIMARY_BUTTON: u32 = TEXT;

/// Dark text on the cream primary button (`#14100a`).
#[expect(
    clippy::unreadable_literal,
    reason = "palette values are RRGGBB hex by definition; grouping the digits would obscure the brand colours (see module doc)"
)]
pub const PRIMARY_BUTTON_FOREGROUND: u32 = 0x14100A;

/// Hairline overlay opacity (`rgba(255,255,255,.08)`).
pub const HAIRLINE_ALPHA: f32 = 0.08;

/// Display typography family (bundled; falls back to system serif).
pub const FONT_DISPLAY: &str = "Fraunces";

/// UI typography family (bundled; falls back to system sans).
pub const FONT_UI: &str = "Manrope";

/// Card corner radius in rem (12px at the 16px base).
pub const RADIUS_CARD_REMS: f32 = 0.75;

/// Panel corner radius in rem (18px at the 16px base).
pub const RADIUS_PANEL_REMS: f32 = 1.125;

/// Pill button/chip radius in rem.
pub const RADIUS_PILL_REMS: f32 = 99.;

/// Horizontal page padding on wide windows, in rem (56px at 16px).
pub const PAGE_PADDING_WIDE_REMS: f32 = 3.5;

/// Horizontal page padding on tablet windows, in rem.
pub const PAGE_PADDING_TABLET_REMS: f32 = 2.;

/// Horizontal page padding on phone windows, in rem.
pub const PAGE_PADDING_NARROW_REMS: f32 = 1.;

/// Fixed page frame padding on every side, in rem (matches `p_6`).
pub const PAGE_PADDING_FIXED_REMS: f32 = 1.5;

/// Base rem size in px (the theme's `font_size` default, used by pure
/// layout math that shares the rem design scale).
pub const REM_BASE_PX: f32 = 16.;

pub const HIT_TARGET_MIN_PX: f32 = 44.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ThemePalette {
    pub(crate) background: u32,
    pub(crate) surface_1: u32,
    pub(crate) surface_2: u32,
    pub(crate) text: u32,
    pub(crate) muted: u32,
    pub(crate) accent: u32,
    pub(crate) accent_foreground: u32,
    pub(crate) primary_hover: u32,
    pub(crate) primary_active: u32,
    pub(crate) primary_button: u32,
    pub(crate) primary_button_foreground: u32,
    pub(crate) primary_button_hover: u32,
    pub(crate) primary_button_active: u32,
    pub(crate) danger: u32,
    pub(crate) danger_foreground: u32,
    pub(crate) button_danger: u32,
    pub(crate) button_danger_foreground: u32,
    pub(crate) button_danger_hover: u32,
    pub(crate) button_danger_active: u32,
    pub(crate) border_alpha: f32,
    pub(crate) input_alpha: f32,
}

#[must_use]
#[expect(
    clippy::unreadable_literal,
    reason = "palette values are RRGGBB hex by definition; grouping digits obscures brand colours"
)]
pub(crate) const fn default_palette() -> ThemePalette {
    ThemePalette {
        background: BG,
        surface_1: SURFACE_1,
        surface_2: SURFACE_2,
        text: TEXT,
        muted: MUTED,
        accent: ACCENT,
        accent_foreground: ACCENT_FOREGROUND,
        primary_hover: 0xF4B65A,
        primary_active: 0xD99A35,
        primary_button: PRIMARY_BUTTON,
        primary_button_foreground: PRIMARY_BUTTON_FOREGROUND,
        primary_button_hover: 0xFFFFFF,
        primary_button_active: 0xE9E2D8,
        danger: 0xF87171,
        danger_foreground: 0xF87171,
        button_danger: 0xF87171,
        button_danger_foreground: 0x14100A,
        button_danger_hover: 0xF87171,
        button_danger_active: 0xEF4444,
        border_alpha: HAIRLINE_ALPHA,
        input_alpha: HAIRLINE_ALPHA,
    }
}

#[must_use]
#[expect(
    clippy::unreadable_literal,
    reason = "palette values are RRGGBB hex by definition; grouping digits obscures brand colours"
)]
pub(crate) const fn high_contrast_palette() -> ThemePalette {
    ThemePalette {
        background: 0x000000,
        surface_1: 0x0E0D0B,
        surface_2: 0x191612,
        text: 0xFFFFFF,
        muted: 0xE2DAD0,
        accent: 0xFFC857,
        accent_foreground: 0x000000,
        primary_hover: 0xFFD97A,
        primary_active: 0xE6AE3E,
        primary_button: 0xFFFFFF,
        primary_button_foreground: 0x000000,
        primary_button_hover: 0xFFFFFF,
        primary_button_active: 0xE8E8E8,
        danger: 0xFF8A8A,
        danger_foreground: 0xFF8A8A,
        button_danger: 0xFF8A8A,
        button_danger_foreground: 0x000000,
        button_danger_hover: 0xFFA6A6,
        button_danger_active: 0xFF6B6B,
        border_alpha: 0.45,
        input_alpha: 0.55,
    }
}

#[must_use]
pub(crate) const fn palette_for(high_contrast: bool) -> ThemePalette {
    if high_contrast {
        high_contrast_palette()
    } else {
        default_palette()
    }
}

#[must_use]
pub(crate) fn text_scale_font_px(percent: u32) -> f32 {
    let clamped = sanitize_text_scale_percent(percent);
    let percent = u8::try_from(clamped)
        .expect("sanitize_text_scale_percent clamps into the u8 range 85..=150");
    REM_BASE_PX * f32::from(percent) / 100.0
}

/// Window width breakpoint (px) below which the phone layout is used.
pub const NARROW_BREAKPOINT_PX: f32 = 760.;

/// Window width breakpoint (px) below which tablet padding is used.
pub const TABLET_BREAKPOINT_PX: f32 = 1100.;

/// Horizontal page padding for a viewport width, using the design scale.
#[must_use]
pub fn page_padding_rems(viewport_width: f32) -> f32 {
    if viewport_width < NARROW_BREAKPOINT_PX {
        PAGE_PADDING_NARROW_REMS
    } else if viewport_width < TABLET_BREAKPOINT_PX {
        PAGE_PADDING_TABLET_REMS
    } else {
        PAGE_PADDING_WIDE_REMS
    }
}

/// Content width in px for a viewport width, after horizontal page padding.
#[must_use]
pub fn page_content_width_px(viewport_width_px: f32) -> f32 {
    (viewport_width_px - page_padding_rems(viewport_width_px) * 2.0 * REM_BASE_PX).max(0.0)
}

/// Content width in rem for a viewport width, after horizontal page padding.
#[must_use]
pub fn page_content_width_rems(viewport_width_px: f32) -> f32 {
    page_content_width_px(viewport_width_px) / REM_BASE_PX
}

/// Whether the viewport uses the phone/narrow layout.
#[must_use]
pub fn is_narrow(viewport_width: f32) -> bool {
    viewport_width < NARROW_BREAKPOINT_PX
}

/// Bottom page padding for a viewport width, in rem.
#[must_use]
pub fn page_bottom_padding_rems(viewport_width: f32) -> f32 {
    if is_narrow(viewport_width) { 2.5 } else { 4.0 }
}

/// Share of viewport height a layout-row panel may occupy before its body scrolls.
pub const LAYOUT_ROW_PANEL_MAX_HEIGHT_FRACTION: f32 = 1.0 / 3.0;

/// Maximum height in rem for a layout-row panel at `viewport_height_px`.
#[must_use]
pub fn layout_row_panel_max_height_rems(viewport_height_px: f32) -> f32 {
    (viewport_height_px / REM_BASE_PX).max(0.0) * LAYOUT_ROW_PANEL_MAX_HEIGHT_FRACTION
}

/// Translucent wash over text/overlaid surfaces (`rgba(255,255,255, .08)`).
pub const TONAL_ALPHA: f32 = 0.08;

/// Stronger translucent wash for hover/open states.
pub const TONAL_HOVER_ALPHA: f32 = 0.16;

/// Secondary (translucent) button fill alpha.
pub const SECONDARY_BUTTON_ALPHA: f32 = 0.12;

/// Secondary button hover/active fill alpha.
pub const SECONDARY_BUTTON_HOVER_ALPHA: f32 = 0.2;

/// Top header height in rem (68px at the 16px base).
pub const HEADER_HEIGHT_REMS: f32 = 4.25;

/// Desktop/wide inline header search field width in rem (320px), shared
/// by rest and focused states.
pub const SEARCH_WIDTH_REMS: f32 = 20.;

/// Tablet inline header search field width in rem, shared by rest and
/// focused states while keeping room for five nav links, avatar and captions.
pub const SEARCH_TABLET_WIDTH_REMS: f32 = 11.;

/// Inline header search field height in rem (40px).
pub const SEARCH_HEIGHT_REMS: f32 = 2.5;

/// Maximum width of a constrained header row panel in rem.
pub const HEADER_PANEL_MAX_WIDTH_REMS: f32 = 44.;

/// Profile menu panel width in rem.
pub const PROFILE_MENU_WIDTH_REMS: f32 = 14.;

/// Notifications panel width in rem.
pub const NOTIFICATIONS_PANEL_WIDTH_REMS: f32 = 20.;

/// Default card/panel interior padding in rem (24px).
pub const PANEL_PADDING_REMS: f32 = 1.5;

/// Bottom navigation tab bar height in rem (56px).
pub const BOTTOM_NAV_HEIGHT_REMS: f32 = 3.5;

/// Search result poster thumb width in rem (34px).
pub const SEARCH_THUMB_WIDTH_REMS: f32 = 2.125;

/// Search result poster thumb height in rem (50px).
pub const SEARCH_THUMB_HEIGHT_REMS: f32 = 3.125;

/// Bundled profile-avatar accent colours, indexed by
/// `profile_service::Avatar::color_index`. Kept here because this module is
/// the one sanctioned place for raw `rgb(0x…)` literals; avatars are
/// cosmetic monogram backgrounds, never network images.
#[must_use]
#[expect(
    clippy::unreadable_literal,
    reason = "RRGGBB brand colours by definition: the six profile-avatar accent hexes (orbit amber, ember, tide, grove, violet, slate) are raw rgb() values in this module, the sanctioned place for rgb(0x…) literals"
)]
pub fn avatar_color(index: usize) -> Rgba {
    const COLORS: [u32; 6] = [0xE5A84B, 0xD96A5A, 0x5A9BD6, 0x5FAE7E, 0xA97BD6, 0x8C93A3];
    rgb(COLORS[index % COLORS.len()])
}

/// Near-black hero scrim colour (design background over artwork).
pub const HERO_SCRIM: u32 = BG;

/// Alpha at the leading edge of the hero left scrim.
pub const HERO_SCRIM_LEFT_START_ALPHA: f32 = 0.95;

/// Alpha at the trailing edge of the hero left scrim.
pub const HERO_SCRIM_LEFT_END_ALPHA: f32 = 0.0;

/// Alpha at the bottom of the hero bottom scrim.
pub const HERO_SCRIM_BOTTOM_END_ALPHA: f32 = 1.0;

/// Player bar scrim colour.
pub const PLAYER_BAR_SCRIM: u32 = BG;

/// Popover/menu surface corner radius in rem (14px at the 16px base). Shared
/// by the player go-to-time dialog and the player menu panels.
pub const RADIUS_POPOVER_REMS: f32 = 0.875;

/// Maximum width of a player overlay element in rem (960px at the 16px base):
/// the player capture-note banner and the control bar.
pub const PLAYER_OVERLAY_MAX_WIDTH_REMS: f32 = 60.0;

fn register_fonts(cx: &mut App) {
    let fonts: Vec<Cow<'static, [u8]>> = vec![
        Cow::Borrowed(include_bytes!("../assets/fonts/Fraunces.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Manrope.ttf")),
    ];
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        tracing::warn!(%error, "failed to register bundled Vistora fonts; using system fallback");
    }
}

/// Apply the VISTORA design theme. Call once, right after `gpui_kit::init`.
pub fn apply(cx: &mut App) {
    register_fonts(cx);
    Theme::change(ThemeMode::Dark, None, cx);
    apply_palette(cx, &default_palette(), 100);
}

#[expect(
    clippy::unreadable_literal,
    reason = "palette values are RRGGBB hex by definition; white hairline uses the 0xFFFFFF literal"
)]
fn apply_palette(cx: &mut App, palette: &ThemePalette, text_scale_percent: u32) {
    Theme::update(cx, |theme| {
        theme.background = rgb(palette.background).into();
        theme.sidebar = rgb(palette.surface_1).into();
        theme.secondary = rgb(palette.surface_1).into();
        theme.secondary_foreground = rgb(palette.text).into();
        theme.popover = rgb(palette.surface_2).into();
        theme.title_bar = rgb(palette.background).into();
        theme.muted = rgb(palette.surface_2).into();
        theme.foreground = rgb(palette.text).into();
        theme.sidebar_foreground = rgb(palette.text).into();
        theme.popover_foreground = rgb(palette.text).into();
        theme.muted_foreground = rgb(palette.muted).into();
        theme.primary = rgb(palette.accent).into();
        theme.primary_foreground = rgb(palette.accent_foreground).into();
        theme.primary_hover = rgb(palette.primary_hover).into();
        theme.primary_active = rgb(palette.primary_active).into();
        theme.button_primary = rgb(palette.primary_button).into();
        theme.button_primary_foreground = rgb(palette.primary_button_foreground).into();
        theme.button_primary_hover = rgb(palette.primary_button_hover).into();
        theme.button_primary_active = rgb(palette.primary_button_active).into();
        theme.danger = rgb(palette.danger).into();
        theme.danger_foreground = rgb(palette.danger_foreground).into();
        theme.button_danger = rgb(palette.button_danger).into();
        theme.button_danger_foreground = rgb(palette.button_danger_foreground).into();
        theme.button_danger_hover = rgb(palette.button_danger_hover).into();
        theme.button_danger_active = rgb(palette.button_danger_active).into();
        theme.sidebar_primary = rgb(palette.accent).into();
        theme.sidebar_primary_foreground = rgb(palette.accent_foreground).into();
        theme.link = rgb(palette.accent).into();
        theme.ring = rgb(palette.accent).into();
        theme.accent = rgb(palette.surface_2).into();
        theme.accent_foreground = rgb(palette.text).into();
        theme.sidebar_accent = rgb(palette.surface_2).into();
        theme.sidebar_accent_foreground = rgb(palette.text).into();
        theme.border = rgb(0xFFFFFF).alpha(palette.border_alpha).into();
        theme.input = rgb(0xFFFFFF).alpha(palette.input_alpha).into();
        theme.sidebar_border = rgb(0xFFFFFF).alpha(palette.border_alpha).into();
        theme.title_bar_border = rgb(0xFFFFFF).alpha(palette.border_alpha).into();
        theme.caret = theme.primary;
        theme.font_family = FONT_UI.into();
        theme.font_size = px(text_scale_font_px(text_scale_percent));
        theme.radius = px(12.);
        theme.radius_lg = px(18.);
        theme.sheet.margin_top = px(0.);
    });
}

pub(crate) fn apply_accessibility(cx: &mut App, accessibility: &AccessibilitySettings) {
    let settings = accessibility.sanitized();
    apply_palette(
        cx,
        &palette_for(settings.high_contrast),
        settings.text_scale_percent,
    );
}

fn root_underlay_background(active: bool) -> Option<Fill> {
    active.then(|| transparent_black().into())
}

/// Clears the component Root wrapper background while a native Wayland video
/// underlay is exposed, and restores the component's opaque background otherwise.
pub(crate) fn set_root_underlay(window: &mut Window, cx: &mut App, active: bool) {
    gpui_kit::base::Root::update(window, cx, |root, window, cx| {
        root.style().background = root_underlay_background(active);
        cx.notify();
        window.on_next_frame(|window, _| window.refresh());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_underlay_background_is_transparent_only_when_active() {
        assert_eq!(root_underlay_background(false), None);
        let Some(Fill::Color(background)) = root_underlay_background(true) else {
            panic!("active underlay must provide a background fill");
        };
        let color = background
            .as_solid()
            .expect("underlay background must be solid");
        assert_eq!(color.a, 0.0);
        assert!(color.is_transparent());
    }

    #[test]
    fn responsive_padding_and_narrow_breakpoints_follow_design_scale() {
        assert_eq!(page_padding_rems(390.), PAGE_PADDING_NARROW_REMS);
        assert_eq!(page_padding_rems(820.), PAGE_PADDING_TABLET_REMS);
        assert_eq!(page_padding_rems(1440.), PAGE_PADDING_WIDE_REMS);
        assert!(is_narrow(759.9));
        assert!(!is_narrow(760.));
        assert!((layout_row_panel_max_height_rems(696.) - 14.5).abs() < 0.001);
        assert_eq!(layout_row_panel_max_height_rems(-10.), 0.0);
    }

    #[test]
    fn fixed_page_padding_matches_p6_at_base_and_zoom() {
        use gpui_kit::{AbsoluteLength, Styled as _, div, rems};

        let mut token = div().p(rems(PAGE_PADDING_FIXED_REMS));
        let mut p6 = div().p_6();
        let base_size = AbsoluteLength::Pixels(px(16.));
        for font_px in [text_scale_font_px(100), text_scale_font_px(150)] {
            let curve = px(font_px);
            let token_style = token.style();
            let p6_style = p6.style();
            for (token_padding, p6_padding) in [
                (token_style.padding.top, p6_style.padding.top),
                (token_style.padding.right, p6_style.padding.right),
                (token_style.padding.bottom, p6_style.padding.bottom),
                (token_style.padding.left, p6_style.padding.left),
            ] {
                assert_eq!(
                    token_padding
                        .expect("fixed token sets padding")
                        .to_pixels(base_size, curve),
                    p6_padding
                        .expect("p_6 sets padding")
                        .to_pixels(base_size, curve),
                );
            }
        }
    }

    #[test]
    fn page_content_width_and_bottom_padding_follow_the_padding_scale() {
        for viewport in [390., 820., 1440.] {
            let expected = viewport - page_padding_rems(viewport) * 2.0 * REM_BASE_PX;
            assert!(
                (page_content_width_px(viewport) - expected).abs() < 0.001,
                "content px at {viewport}"
            );
            assert!(
                (page_content_width_rems(viewport) - expected / REM_BASE_PX).abs() < 0.0001,
                "content rems at {viewport}"
            );
        }
        assert_eq!(page_content_width_px(390.), 358.0);
        assert_eq!(page_content_width_rems(390.), 22.375);
        assert_eq!(page_content_width_px(10.), 0.0);
        assert_eq!(page_content_width_rems(10.), 0.0);
        assert_eq!(page_bottom_padding_rems(390.), 2.5);
        assert_eq!(page_bottom_padding_rems(759.9), 2.5);
        assert_eq!(page_bottom_padding_rems(760.), 4.0);
        assert_eq!(page_bottom_padding_rems(1440.), 4.0);
    }

    #[test]
    fn player_overlay_geometry_constants_match_16px_base() {
        assert_eq!(RADIUS_POPOVER_REMS, 0.875);
        assert_eq!(PLAYER_OVERLAY_MAX_WIDTH_REMS, 60.0);
        assert_eq!(RADIUS_POPOVER_REMS * REM_BASE_PX, 14.0);
        assert_eq!(PLAYER_OVERLAY_MAX_WIDTH_REMS * REM_BASE_PX, 960.0);
    }

    #[test]
    fn radius_tokens_match_old_pixels_at_100_percent_and_scale_with_text_zoom() {
        use gpui_kit::{Styled as _, div, rems};

        for (token, base_px, zoom_px) in [
            (RADIUS_CARD_REMS, 12.0, 18.0),
            (RADIUS_PANEL_REMS, 18.0, 27.0),
            (RADIUS_POPOVER_REMS, 14.0, 21.0),
        ] {
            let mut surface = div().rounded(rems(token));
            let radius = surface
                .style()
                .corner_radii
                .top_left
                .expect("radius construction sets top-left corner");
            assert_eq!(
                radius.to_pixels(px(text_scale_font_px(100))),
                px(base_px),
                "radius token {token} at 100% text scale"
            );
            assert_eq!(
                radius.to_pixels(px(text_scale_font_px(150))),
                px(zoom_px),
                "radius token {token} at 150% text scale"
            );
        }
    }

    #[test]
    fn avatar_colors_cycle_the_six_brand_monograms() {
        let first = avatar_color(0);
        assert_eq!(first, rgb(0x00E5_A84B));
        assert_eq!(avatar_color(6), first);
        assert_ne!(avatar_color(1), first);
    }

    #[test]
    fn display_and_ui_font_constants_are_bundled_family_names() {
        assert_eq!(FONT_DISPLAY, "Fraunces");
        assert_eq!(FONT_UI, "Manrope");
    }
}

#[cfg(test)]
mod accessibility_tests {
    use super::*;

    fn linear_channel(value: u32) -> f64 {
        let channel = f64::from(value & 0xFF) / 255.0;
        if channel <= 0.040_45 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    }

    fn relative_luminance(color: u32) -> f64 {
        0.2126 * linear_channel(color >> 16)
            + 0.7152 * linear_channel(color >> 8)
            + 0.0722 * linear_channel(color)
    }

    fn contrast_ratio(foreground: u32, background: u32) -> f64 {
        let a = relative_luminance(foreground);
        let b = relative_luminance(background);
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn contrast_formula_matches_wcag_reference_values() {
        assert!((contrast_ratio(0x00FF_FFFF, 0x0000_0000) - 21.0).abs() < 1e-6);
        assert!((contrast_ratio(0x0080_8080, 0x0080_8080) - 1.0).abs() < 1e-6);
        assert!(
            contrast_ratio(0x00FF_FFFF, 0x0000_0000) > contrast_ratio(0x00AA_AAAA, 0x0000_0000)
        );
    }

    #[test]
    fn both_vistora_palettes_pass_wcag_aa_text_and_ui_contrast() {
        for (name, palette) in [
            ("Vistora dark", default_palette()),
            ("Vistora high contrast", high_contrast_palette()),
        ] {
            for (role, fg, bg) in [
                ("text on background", palette.text, palette.background),
                ("text on surface 1", palette.text, palette.surface_1),
                ("text on surface 2", palette.text, palette.surface_2),
                ("muted on background", palette.muted, palette.background),
                ("muted on surface 1", palette.muted, palette.surface_1),
                ("muted on surface 2", palette.muted, palette.surface_2),
                ("accent on background", palette.accent, palette.background),
                ("accent on surface 1", palette.accent, palette.surface_1),
                ("accent on surface 2", palette.accent, palette.surface_2),
                (
                    "accent foreground on accent",
                    palette.accent_foreground,
                    palette.accent,
                ),
                (
                    "primary button foreground",
                    palette.primary_button_foreground,
                    palette.primary_button,
                ),
                ("danger on background", palette.danger, palette.background),
                ("danger on surface 1", palette.danger, palette.surface_1),
                ("danger on surface 2", palette.danger, palette.surface_2),
                (
                    "danger foreground on background",
                    palette.danger_foreground,
                    palette.background,
                ),
                (
                    "danger foreground on surface 1",
                    palette.danger_foreground,
                    palette.surface_1,
                ),
                (
                    "danger foreground on surface 2",
                    palette.danger_foreground,
                    palette.surface_2,
                ),
                (
                    "danger button foreground",
                    palette.button_danger_foreground,
                    palette.button_danger,
                ),
                (
                    "danger button active foreground",
                    palette.button_danger_foreground,
                    palette.button_danger_active,
                ),
            ] {
                let ratio = contrast_ratio(fg, bg);
                assert!(
                    ratio >= 4.5,
                    "{name}: {role} ratio {ratio:.2} must reach WCAG AA 4.5:1"
                );
            }
            for (role, fg, bg) in [
                (
                    "focus ring on background",
                    palette.accent,
                    palette.background,
                ),
                ("focus ring on surface 2", palette.accent, palette.surface_2),
                (
                    "accent on background (UI)",
                    palette.accent,
                    palette.background,
                ),
                (
                    "danger on background (UI)",
                    palette.danger,
                    palette.background,
                ),
            ] {
                let ratio = contrast_ratio(fg, bg);
                assert!(
                    ratio >= 3.0,
                    "{name}: {role} ratio {ratio:.2} must reach WCAG AA non-text 3:1"
                );
            }
        }
        let normal = contrast_ratio(default_palette().muted, default_palette().background);
        let high = contrast_ratio(
            high_contrast_palette().muted,
            high_contrast_palette().background,
        );
        assert!(
            high >= normal,
            "high contrast mode must not lower muted-text contrast: {high:.2} vs {normal:.2}"
        );
        assert!(
            high_contrast_palette().border_alpha > default_palette().border_alpha,
            "high contrast mode strengthens surface boundaries"
        );
    }

    #[test]
    fn text_scale_token_stays_inside_85_to_150_percent() {
        assert_eq!(text_scale_font_px(0), 13.6_f32);
        assert_eq!(text_scale_font_px(85), 13.6_f32);
        assert_eq!(text_scale_font_px(100), 16.0_f32);
        assert_eq!(text_scale_font_px(150), 24.0_f32);
        assert_eq!(text_scale_font_px(999), 24.0_f32);
        assert!((text_scale_font_px(120) - 19.2).abs() < 1e-4);
    }

    #[test]
    fn hit_target_is_fixed_44_pixels_independent_of_text_scale() {
        assert_eq!(HIT_TARGET_MIN_PX, 44.0);
        assert!(text_scale_font_px(85) < REM_BASE_PX);
        assert_eq!(format!("{HIT_TARGET_MIN_PX}px"), "44px");
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn accessibility_settings_apply_theme_tokens_live(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::component::ActiveTheme as _;

        cx.update(|cx| {
            gpui_kit::init(cx);
            apply(cx);
            assert_eq!(cx.theme().font_size, px(16.0));
            let background: gpui_kit::Hsla = rgb(BG).into();
            assert_eq!(cx.theme().background, background);

            let accessibility = AccessibilitySettings {
                text_scale_percent: 150,
                high_contrast: true,
                reduce_motion:
                    crate::services::playback::player_accessibility::ReduceMotionSetting::Reduced,
            };
            apply_accessibility(cx, &accessibility);
            assert_eq!(cx.theme().font_size, px(24.0));
            let high_background: gpui_kit::Hsla = rgb(0x0000_0000).into();
            let high_foreground: gpui_kit::Hsla = rgb(0x00FF_FFFF).into();
            assert_eq!(cx.theme().background, high_background);
            assert_eq!(cx.theme().foreground, high_foreground);

            apply_accessibility(cx, &AccessibilitySettings::default());
            assert_eq!(cx.theme().font_size, px(16.0));
            assert_eq!(cx.theme().background, background);
        });
    }
}
