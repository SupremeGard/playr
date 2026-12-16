//! Playback and Subtitles sections for the Settings page: player,
//! playback mode, autoplay rows, and subtitle size/delay rows, plus
//! the label helpers those rows (and the retained hash toggle in
//! `general`) display.

use gpui_kit::base::{StyledExt as _, h_flex};
use gpui_kit::component::button::Button;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::{App, Entity, IntoElement, ParentElement as _, ScrollAnchor, Styled as _, div};

use crate::vistora::services::settings_service::{
    UserSettings, sanitize_autoplay_countdown_secs, sanitize_subtitle_size,
};
use crate::vistora::state::player_ui_state::format_subtitle_offset;

use super::SettingsHandler;
use super::section;

/// Per-section help, split out of the former single help paragraph;
/// every factual claim from it is preserved under its owning section.
pub(super) const PLAYBACK_HELP: &str = "Player may embed arguments (e.g. “mpv --fs”; split on whitespace, so quoted paths with spaces will break). Quality cycles Auto → 720p → 1080p → 2160p. Playback cycles Integrated only → Integrated + VLC fallback → Always external: the integrated player plays first, VLC is only offered when the integrated player can’t play the stream, and Always external is the compatibility mode that always launches the external player. Autoplay next episode applies to integrated playback only and plays the verified next episode when playback ends. On Linux, PLAYR_VISTORA_WAYLAND=1 opts into a native Wayland window, where the integrated player is unavailable and playback falls back to the external offer.";
/// Torrent-only scope and the override of per-title remembered choices.
pub(super) const SUBTITLES_HELP: &str = "Subtitle language applies to torrent plays only, and when set it overrides any per-title remembered choice. Subtitle size cycles 100% → 125% → 150% and subtitle delay steps within ±10s in 0.5s steps; both are starting defaults for each player session and can also be changed during playback.";
/// Subtitle-delay stepper row (issue #55): "-" / value / "+"
/// buttons stepping the stored default in 0.5s steps.
fn subtitle_delay_row(
    value: String,
    on_down: SettingsHandler,
    on_up: SettingsHandler,
    cx: &mut App,
) -> impl IntoElement {
    h_flex()
        .items_center()
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .w_56()
                .flex_shrink_0()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child("Subtitle delay"),
        )
        .child(
            Button::new("settings-subtitle-delay-down")
                .small()
                .label("-")
                .tooltip("Subtitles earlier (0.5s)")
                .accessibility_label("Subtitles earlier (0.5s)")
                .on_click(move |_, window, cx| on_down(window, cx)),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(value),
        )
        .child(
            Button::new("settings-subtitle-delay-up")
                .small()
                .label("+")
                .tooltip("Subtitles later (0.5s)")
                .accessibility_label("Subtitles later (0.5s)")
                .on_click(move |_, window, cx| on_up(window, cx)),
        )
}
/// Generic On/Off toggle label (issues #55/#62).
#[must_use]
pub(crate) const fn on_off_label(enabled: bool) -> &'static str {
    if enabled { "On" } else { "Off" }
}

/// Autoplay-next toggle label (issue #55).
#[must_use]
pub(crate) const fn autoplay_next_label(enabled: bool) -> &'static str {
    on_off_label(enabled)
}

/// Autoplay-next countdown label (issue #67): sanitized seconds,
/// with `0` named honestly as the immediate legacy behaviour.
#[must_use]
pub(crate) fn autoplay_countdown_label(secs: u32) -> String {
    let secs = sanitize_autoplay_countdown_secs(secs);
    if secs == 0 {
        "Immediate (0s)".to_string()
    } else {
        format!("{secs}s")
    }
}

/// Subtitle-size default label (issue #55), sanitized to `50..=300%`.
#[must_use]
pub(crate) fn subtitle_size_label(size: u32) -> String {
    format!("{}%", sanitize_subtitle_size(size))
}

/// Subtitle-delay default label (issue #55): snapped/clamped like
/// the player UI (`0.0s`, `+0.5s`, `-1.0s`).
#[must_use]
pub(crate) fn subtitle_delay_label(secs: f64) -> String {
    format_subtitle_offset(secs)
}
/// Retained Playback + Subtitles panel (issue #80 B7f): every code
/// row in code order with handlers unchanged; the quality row lives
/// in the frame panel instead (no duplicate here).
/// Inputs for the retained Playback + Subtitles panel, bundled so
/// the helper stays within the argument budget: the stored settings
/// and retained player/subtitle inputs (subtitle anchor included),
/// plus one shell-owned handler per cycle/toggle/stepper row.
pub(super) struct RetainedPlaybackInputs<'a> {
    /// Stored settings driving every row label/value.
    pub(super) settings: &'a UserSettings,
    /// Retained default-player input.
    pub(super) player_input: &'a Entity<InputState>,
    /// Retained subtitle-language input.
    pub(super) subtitle_input: &'a Entity<InputState>,
    /// Scroll anchor for the retained subtitle-language row.
    pub(super) subtitle_anchor: ScrollAnchor,
    /// Playback-mode cycle handler.
    pub(super) on_cycle_playback: SettingsHandler,
    /// Autoplay-next toggle handler.
    pub(super) on_toggle_autoplay: SettingsHandler,
    /// Autoplay-countdown cycle handler.
    pub(super) on_cycle_autoplay_countdown: SettingsHandler,
    /// Subtitle-size cycle handler.
    pub(super) on_cycle_subtitle_size: SettingsHandler,
    /// Subtitle-delay step-down handler.
    pub(super) on_subtitle_delay_down: SettingsHandler,
    /// Subtitle-delay step-up handler.
    pub(super) on_subtitle_delay_up: SettingsHandler,
}

pub(super) fn retained_playback_panel(
    inputs: RetainedPlaybackInputs<'_>,
    cx: &mut App,
) -> impl IntoElement {
    let RetainedPlaybackInputs {
        settings,
        player_input,
        subtitle_input,
        subtitle_anchor,
        on_cycle_playback,
        on_toggle_autoplay,
        on_cycle_autoplay_countdown,
        on_cycle_subtitle_size,
        on_subtitle_delay_down,
        on_subtitle_delay_up,
    } = inputs;
    section::retained_panel(cx)
        .child(section::section_header(
            section::SECTION_TITLES[1],
            PLAYBACK_HELP,
            cx,
        ))
        .child(section::edit_row("Default player", player_input, cx))
        .child(section::cycle_row(
            "settings-playback",
            "Playback",
            settings.playback_mode.label().to_string(),
            on_cycle_playback,
            cx,
        ))
        .child(section::cycle_row(
            "settings-autoplay-next",
            "Autoplay next episode",
            autoplay_next_label(settings.autoplay_next_episode).to_string(),
            on_toggle_autoplay,
            cx,
        ))
        .child(section::cycle_row(
            "settings-autoplay-countdown",
            "Autoplay countdown",
            autoplay_countdown_label(settings.autoplay_countdown_secs),
            on_cycle_autoplay_countdown,
            cx,
        ))
        .child(section::section_header(
            section::SECTION_TITLES[2],
            SUBTITLES_HELP,
            cx,
        ))
        .child(section::anchored_row(
            "settings-row-subtitle-language",
            subtitle_anchor,
            section::edit_row("Subtitle language", subtitle_input, cx),
        ))
        .child(section::cycle_row(
            "settings-subtitle-size",
            "Subtitle size",
            subtitle_size_label(settings.subtitle_size),
            on_cycle_subtitle_size,
            cx,
        ))
        .child(subtitle_delay_row(
            subtitle_delay_label(settings.subtitle_delay_secs),
            on_subtitle_delay_down,
            on_subtitle_delay_up,
            cx,
        ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue55_playback_row_labels_reflect_stored_values() {
        assert_eq!(autoplay_next_label(true), "On");
        assert_eq!(autoplay_next_label(false), "Off");
        assert_eq!(autoplay_countdown_label(0), "Immediate (0s)");
        assert_eq!(autoplay_countdown_label(10), "10s");
        assert_eq!(autoplay_countdown_label(999), "30s");
        assert_eq!(subtitle_size_label(100), "100%");
        assert_eq!(subtitle_size_label(0), "50%");
        assert_eq!(subtitle_size_label(999), "300%");
        assert_eq!(subtitle_delay_label(0.0), "0.0s");
        assert_eq!(subtitle_delay_label(-1.5), "-1.5s");
        assert_eq!(subtitle_delay_label(99.0), "+10.0s");
    }
}
