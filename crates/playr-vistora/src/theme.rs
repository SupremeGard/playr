use std::borrow::Cow;

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Fill, Rgba, Styled as _, Window, px, rgb, transparent_black};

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

/// Base rem size in px (the theme's `font_size` default, used by pure
/// layout math that shares the rem design scale).
pub const REM_BASE_PX: f32 = 16.;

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

/// Whether the viewport uses the phone/narrow layout.
#[must_use]
pub fn is_narrow(viewport_width: f32) -> bool {
    viewport_width < NARROW_BREAKPOINT_PX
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

/// Cream fill for hero/featured play-resume buttons (design primary button).
pub const CREAM_BUTTON: u32 = PRIMARY_BUTTON;

/// Foreground on [`CREAM_BUTTON`] (dark text on cream).
pub const CREAM_BUTTON_FOREGROUND: u32 = PRIMARY_BUTTON_FOREGROUND;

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
///
/// Palette values are `RRGGBB` hex by definition — grouping digits would
/// obscure the brand colors, hence the targeted allow.
#[expect(
    clippy::unreadable_literal,
    reason = "palette values are RRGGBB hex by definition; grouping the digits would obscure the brand colours (see apply doc)"
)]
pub fn apply(cx: &mut App) {
    register_fonts(cx);
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        theme.background = rgb(BG).into();
        theme.sidebar = rgb(SURFACE_1).into();
        theme.secondary = rgb(SURFACE_1).into();
        theme.secondary_foreground = rgb(TEXT).into();
        theme.popover = rgb(SURFACE_2).into();
        theme.title_bar = rgb(BG).into();
        theme.muted = rgb(SURFACE_2).into();
        theme.foreground = rgb(TEXT).into();
        theme.sidebar_foreground = rgb(TEXT).into();
        theme.popover_foreground = rgb(TEXT).into();
        theme.muted_foreground = rgb(MUTED).into();
        theme.primary = rgb(ACCENT).into();
        theme.primary_foreground = rgb(ACCENT_FOREGROUND).into();
        theme.primary_hover = rgb(0xF4B65A).into();
        theme.primary_active = rgb(0xD99A35).into();
        theme.button_primary = rgb(CREAM_BUTTON).into();
        theme.button_primary_foreground = rgb(CREAM_BUTTON_FOREGROUND).into();
        theme.button_primary_hover = rgb(0xFFFFFF).into();
        theme.button_primary_active = rgb(0xE9E2D8).into();
        theme.danger = rgb(0xF87171).into();
        theme.danger_foreground = rgb(0xDC2626).into();
        theme.button_danger = rgb(0xF87171).into();
        theme.button_danger_foreground = rgb(0x14100A).into();
        theme.button_danger_hover = rgb(0xF87171).into();
        theme.button_danger_active = rgb(0xEF4444).into();
        theme.sidebar_primary = rgb(ACCENT).into();
        theme.sidebar_primary_foreground = rgb(ACCENT_FOREGROUND).into();
        theme.link = rgb(ACCENT).into();
        theme.ring = rgb(ACCENT).into();
        theme.accent = rgb(SURFACE_2).into();
        theme.accent_foreground = rgb(TEXT).into();
        theme.sidebar_accent = rgb(SURFACE_2).into();
        theme.sidebar_accent_foreground = rgb(TEXT).into();
        let hairline = rgb(0xFFFFFF).alpha(HAIRLINE_ALPHA);
        theme.border = hairline.into();
        theme.input = hairline.into();
        theme.sidebar_border = hairline.into();
        theme.title_bar_border = hairline.into();
        theme.caret = theme.primary;
        theme.font_family = FONT_UI.into();
        theme.radius = px(12.);
        theme.radius_lg = px(18.);
        theme.sheet.margin_top = px(0.);
    });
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
