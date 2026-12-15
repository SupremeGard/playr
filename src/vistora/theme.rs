//! VISTORA palette (`docs/vistora-architecture.md`).
//!
//! This is the one sanctioned place for raw `rgb(0x…)` literals: the theme
//! definition itself (plus the cream/scrim constants below, B7a).
//! Everything else reads semantic tokens from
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
#[allow(
    clippy::unreadable_literal,
    reason = "RRGGBB brand colours by definition: the six profile-avatar accent hexes (orbit amber, ember, tide, grove, violet, slate) are raw rgb() values in this module, the sanctioned place for rgb(0x…) literals"
)]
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

/// Cream fill for hero/featured play-resume buttons (issue #80 B7a,
/// B6 A14/A15: hero scope only, amber elsewhere). Source: Figma Home
/// `node_3_2` PLAY button (`5:35`) fill rgb 0.95/0.93/0.87 =
/// `#F2EDDE`, per the `figma/bold/home-cinematic.svg` header.
/// `rgb()` is not a `const fn` in pinned gpui-pre, so the token is a
/// `u32` hex (as in [`avatar_color`]) and call sites use `rgb(...)`.
#[allow(
    clippy::unreadable_literal,
    reason = "RRGGBB by definition: #F2EDDE is the Figma Home PLAY-button fill (node_3_2 5:35), stored as u32 hex because rgb() is not a const fn in pinned gpui-pre"
)]
pub const CREAM_BUTTON: u32 = 0xF2EDDE;

/// Foreground on [`CREAM_BUTTON`]: the theme background `#0B0C10`.
/// The frame text fill is `#050506` (node `5:36`); normalised to the
/// background token here (contrast 16.70:1 on cream, B6 §3).
#[allow(
    clippy::unreadable_literal,
    reason = "RRGGBB by definition: #0B0C10 is the theme background colour used as the foreground on CREAM_BUTTON (16.70:1 contrast, B6 §3)"
)]
pub const CREAM_BUTTON_FOREGROUND: u32 = 0x0B0C10;

/// Near-black hero scrim colour (issue #80 B7a, B6 A14). Source:
/// Home hero (`node_3_2` `5:15`) gradient stops rgb
/// 0.01/0.012/0.016 = `#030304` (B1 header). Pair with the
/// `HERO_SCRIM_*_ALPHA` consts via `rgb(HERO_SCRIM).alpha(..)` at
/// `linear_gradient` call sites; pinned GPUI gradients take exactly
/// two stops, so the frame's mid stop (0.58 at 48%) has no const.
#[allow(
    clippy::unreadable_literal,
    reason = "RRGGBB by definition: #030304 is the near-black colour from the Home hero gradient stops (node_3_2 5:15), paired with HERO_SCRIM_*_ALPHA at call sites"
)]
pub const HERO_SCRIM: u32 = 0x030304;

/// Alpha at the leading edge of the hero left scrim (frame: 0.88).
pub const HERO_SCRIM_LEFT_START_ALPHA: f32 = 0.88;

/// Alpha at the trailing edge of the hero left scrim (frame: 0.10).
pub const HERO_SCRIM_LEFT_END_ALPHA: f32 = 0.10;

/// Alpha at the bottom of the hero bottom scrim (frame: 0 → 0.52).
pub const HERO_SCRIM_BOTTOM_END_ALPHA: f32 = 0.52;

/// Player bar scrim colour (issue #80 B7a). Source: B5
/// `figma/bold/player.svg` `barGrad` stops (`#050506`); the frame's
/// mid stop (0.82 at 50%) likewise has no const (two-stop API).
#[allow(
    clippy::unreadable_literal,
    reason = "RRGGBB by definition: #050506 is the B5 player.svg barGrad stop colour for the player bar scrim band"
)]
pub const PLAYER_BAR_SCRIM: u32 = 0x050506;

/// Alpha at the bottom of the player bar scrim (frame: 0 → 0.98).
pub const PLAYER_BAR_SCRIM_BOTTOM_ALPHA: f32 = 0.98;

/// Apply the VISTORA dark theme. Call once, right after `gpui_kit::init`.
///
/// Palette values are `RRGGBB` hex by definition — grouping digits would
/// obscure the brand colors, hence the targeted allow.
#[allow(
    clippy::unreadable_literal,
    reason = "palette values are RRGGBB hex by definition; grouping the digits would obscure the brand colours (see apply doc)"
)]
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
        // Danger (T9d/V4): pin the crate Dark defaults explicitly so error
        // text cannot drift with a crate change. `danger` is the Dark
        // theme's danger.background (red-400) and `danger_foreground` its
        // danger.foreground (red-600) in default-theme.json, hexes from
        // default-colors.json; `danger_hover`/`danger_active` have no JSON
        // hex (crate schema derives them) and stay untouched. The button
        // family is the approved solid danger treatment, following the
        // primary pattern above: red-400 fill, background-colour text,
        // hover = base, active one red-scale step darker (red-500).
        theme.danger = rgb(0xF87171).into();
        theme.danger_foreground = rgb(0xDC2626).into();
        theme.button_danger = rgb(0xF87171).into();
        theme.button_danger_foreground = rgb(0x0B0C10).into();
        theme.button_danger_hover = rgb(0xF87171).into();
        theme.button_danger_active = rgb(0xEF4444).into();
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
