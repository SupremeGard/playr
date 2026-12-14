//! VISTORA palette (`docs/vistora-architecture.md`).
//!
//! This is the one sanctioned place for raw `rgb(0x…)` literals: the theme
//! definition itself. Everything else reads semantic tokens from
//! `cx.theme()`. Mode is switched first and the palette applied in a second
//! `Theme::update`, because setting `mode` inside the same edit would reload
//! the registered theme over the palette.

use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode};
use gpui_kit::{px, rgb, App, Rgba};

/// Bundled profile-avatar accent colours (issue #57), indexed by
/// `profile_service::Avatar::color_index`. Kept here because this module is
/// the one sanctioned place for raw `rgb(0x…)` literals; avatars are
/// cosmetic monogram backgrounds, never network images.
#[must_use]
#[allow(clippy::unreadable_literal)] // RRGGBB brand colours by definition.
pub fn avatar_color(index: usize) -> Rgba {
    const COLORS: [u32; 6] = [
        0xE5A84B, // orbit: the amber primary
        0xD96A5A, // ember
        0x5A9BD6, // tide
        0x5FAE7E, // grove
        0xA97BD6, // violet
        0x8C93A3, // slate
    ];
    rgb(COLORS[index % COLORS.len()])
}

/// Apply the VISTORA dark theme. Call once, right after `gpui_kit::init`.
///
/// Palette values are `RRGGBB` hex by definition — grouping digits would
/// obscure the brand colors, hence the targeted allow.
#[allow(clippy::unreadable_literal)]
pub fn apply(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        // Surfaces
        theme.background = rgb(0x0B0C10).into();
        theme.sidebar = rgb(0x101116).into();
        theme.secondary = rgb(0x17191F).into(); // card surface
        theme.popover = rgb(0x17191F).into();
        theme.title_bar = rgb(0x101116).into();
        theme.muted = rgb(0x17191F).into();
        // Text
        theme.foreground = rgb(0xF5F5F5).into();
        theme.sidebar_foreground = rgb(0xF5F5F5).into();
        theme.popover_foreground = rgb(0xF5F5F5).into();
        theme.muted_foreground = rgb(0x92949E).into();
        // Accents: amber primary, periwinkle for links/info.
        theme.primary = rgb(0xE5A84B).into();
        theme.primary_foreground = rgb(0x0B0C10).into();
        theme.primary_hover = rgb(0xE5A84B).into();
        theme.primary_active = rgb(0xD69A3E).into();
        // Button tokens are resolved from the registered theme, not live
        // from `primary`, so set them explicitly or primary Buttons paint
        // in the default theme's colors.
        theme.button_primary = rgb(0xE5A84B).into();
        theme.button_primary_foreground = rgb(0x0B0C10).into();
        theme.button_primary_hover = rgb(0xE5A84B).into();
        theme.button_primary_active = rgb(0xD69A3E).into();
        theme.sidebar_primary = rgb(0xE5A84B).into();
        theme.sidebar_primary_foreground = rgb(0x0B0C10).into();
        theme.link = rgb(0x7777FF).into();
        theme.ring = rgb(0xE5A84B).into();
        theme.accent = rgb(0x17191F).into();
        theme.accent_foreground = rgb(0xF5F5F5).into();
        theme.sidebar_accent = rgb(0x17191F).into();
        theme.sidebar_accent_foreground = rgb(0xF5F5F5).into();
        // Structure
        theme.border = rgb(0x272930).into();
        theme.input = rgb(0x272930).into();
        theme.sidebar_border = rgb(0x272930).into();
        theme.title_bar_border = rgb(0x272930).into();
        theme.caret = theme.primary;
        // Type & shape: Inter when installed; platform fallback otherwise.
        theme.font_family = "Inter".into();
        theme.radius = px(8.);
        theme.radius_lg = px(12.);
    });
    // Keep the ActiveTheme import meaningful for readers grepping cx.theme().
    let _ = cx.theme();
}
