use gpui_kit::base::{StyledExt as _, h_flex};
use gpui_kit::component::button::Button;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::{App, Entity, IntoElement, ParentElement as _, ScrollAnchor, Styled as _, div};

use crate::services::settings_service::{
    UserSettings, sanitize_autoplay_countdown_secs, sanitize_subtitle_size,
};
use crate::state::player_ui_state::{
    SUBTITLE_EARLIER_LABEL, SUBTITLE_LATER_LABEL, SUBTITLE_SIZE_LABEL, format_subtitle_offset,
    format_subtitle_size_percent,
};

use super::SettingsHandler;
use super::section;

pub(super) const PLAYBACK_HELP: &str = "Player may embed arguments (e.g. “mpv --fs”; split on whitespace, so quoted paths with spaces will break). Quality cycles Auto → 720p → 1080p → 2160p. Playback cycles Integrated only → Integrated + VLC fallback → Always external: the integrated player plays first, VLC is only offered when the integrated player can’t play the stream, and Always external is the compatibility mode that always launches the external player. Autoplay next episode applies to integrated playback only and plays the verified next episode when playback ends. On Linux, the WebView needs an X11 window; PLAYR_VISTORA_WAYLAND=1 opts into native Wayland (the WebView integrated player falls back to the external offer), and a Linux build with the native-player feature uses the platform default (Wayland when available) when PLAYR_VISTORA_NATIVE_PLAYER selects the native player.";
pub(super) const SUBTITLES_HELP: &str = "Subtitle language applies to torrent plays and same-stem sidecar subtitles for local videos, including direct and remuxed playback: a matching language sidecar is used when present, otherwise an untagged sidecar, and no subtitles are attached when neither exists. When set, it overrides any per-title remembered choice. Subtitle size cycles 100% → 125% → 150% and subtitle delay steps within ±10s in 0.5s steps; both are starting defaults for each player session and can also be changed during playback.";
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
                .tooltip(SUBTITLE_EARLIER_LABEL)
                .accessibility_label(SUBTITLE_EARLIER_LABEL)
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
                .tooltip(SUBTITLE_LATER_LABEL)
                .accessibility_label(SUBTITLE_LATER_LABEL)
                .on_click(move |_, window, cx| on_up(window, cx)),
        )
}
#[must_use]
pub(crate) const fn on_off_label(enabled: bool) -> &'static str {
    if enabled { "On" } else { "Off" }
}

#[must_use]
pub(crate) const fn autoplay_next_label(enabled: bool) -> &'static str {
    on_off_label(enabled)
}

#[must_use]
pub(crate) fn autoplay_countdown_label(secs: u32) -> String {
    let secs = sanitize_autoplay_countdown_secs(secs);
    if secs == 0 {
        "Immediate (0s)".to_string()
    } else {
        format!("{secs}s")
    }
}

#[must_use]
pub(crate) fn subtitle_size_label(size: u32) -> String {
    format_subtitle_size_percent(sanitize_subtitle_size(size))
}

#[must_use]
pub(crate) fn subtitle_delay_label(secs: f64) -> String {
    format_subtitle_offset(secs)
}
pub(super) struct RetainedPlaybackInputs<'a> {
    pub(super) settings: &'a UserSettings,
    pub(super) player_input: &'a Entity<InputState>,
    pub(super) subtitle_input: &'a Entity<InputState>,
    pub(super) subtitle_anchor: ScrollAnchor,
    pub(super) on_cycle_playback: SettingsHandler,
    pub(super) on_toggle_autoplay: SettingsHandler,
    pub(super) on_cycle_autoplay_countdown: SettingsHandler,
    pub(super) on_cycle_subtitle_size: SettingsHandler,
    pub(super) on_subtitle_delay_down: SettingsHandler,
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
            SUBTITLE_SIZE_LABEL,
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
