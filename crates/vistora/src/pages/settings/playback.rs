use gpui_kit::base::{StyledExt as _, h_flex};
use gpui_kit::component::button::Button;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::{
    AnyElement, App, Entity, IntoElement, ParentElement as _, ScrollAnchor, Styled as _, div, rems,
};

use crate::services::settings_service::{
    UserSettings, sanitize_autoplay_countdown_secs, sanitize_subtitle_size,
};
use crate::state::player_ui_state::{
    AudioChannelLayout, AudioPassthrough, ReplayGainMode, SUBTITLE_EARLIER_LABEL,
    SUBTITLE_LATER_LABEL, SUBTITLE_SIZE_LABEL, ScreenshotFormat, SubtitleStyle,
    audio_channel_layout_label, audio_output_device_label_for, audio_passthrough_label,
    exact_seek_label, format_subtitle_offset, format_subtitle_px, format_subtitle_size_percent,
    format_volume_ceiling, repeat_mode_label, replay_gain_label, seek_step_label,
    subtitle_ass_override_label, subtitle_background_color_label, subtitle_position_label,
    subtitle_text_color_label,
};

use super::SettingsHandler;
use super::section;

pub(super) const PLAYBACK_HELP: &str = "Player may embed arguments (e.g. “mpv --fs”; split on whitespace, so quoted paths with spaces will break). Quality cycles Auto → 720p → 1080p → 2160p. Playback cycles Integrated only → Integrated + VLC fallback → Always external: the integrated player plays first, VLC is only offered when the integrated player can’t play the stream, and Always external is the compatibility mode that always launches the external player. Autoplay next episode applies to integrated playback only and plays the verified next episode when playback ends. Repeat file, seek step (5/10/15/30 s), and exact vs keyframe seeking are saved defaults applied at native playback start; native playback supports 0.25×–16× speed, repeat file, frame stepping, J/K/L shuttle, go-to-time, and chapter keys, while the WebView fallback clamps speed to 0.25×–4× and hides unsupported transport controls. On Linux, the WebView needs an X11 window; PLAYR_VISTORA_WAYLAND=1 opts into native Wayland (the WebView integrated player falls back to the external offer), and a Linux build with the native-player feature uses the platform default (Wayland when available) when PLAYR_VISTORA_NATIVE_PLAYER selects the native player.";
pub(super) const SUBTITLES_HELP: &str = "Subtitle language applies to torrent plays and same-stem sidecar subtitles for local videos, including direct and remuxed playback: a matching language sidecar is used when present, otherwise an untagged sidecar, and no subtitles are attached when neither exists. When set, it overrides any per-title remembered choice. Subtitle size cycles 100% → 125% → 150% and subtitle delay steps within ±10s in 0.1s steps; both are starting defaults for each player session. Style, delay, and secondary-track changes made during playback stay with that video. Subtitle color, background, position, outline, shadow, and ASS override defaults apply to native playback; the WebView fallback keeps the size and delay subset. The OpenSubtitles API key enables “Find subtitles online…” in the native player panel; it is stored in plaintext in vistora-settings.json, the PLAYR_VISTORA_OPENSUBTITLES_KEY environment variable works too without being saved, and backups strip the key.";
pub(super) const AUDIO_HELP: &str = "Output device, volume ceiling (100% → 150% → 200%), ReplayGain, channel layout, and passthrough are saved defaults applied at native playback start; choose the output device in the player audio menu. Audio delay (±10s in 50ms steps) is per-video and resets on each new load. Equalizer presets, effects, stereo mode, pitch, and custom audio filters are saved defaults changed live from the player Audio effects panel. The WebView fallback keeps the volume, mute, and basic audio-track subset and hides these native-only controls.";
pub(super) const CAPTURE_HELP: &str = "Screenshots save at the video source resolution and recordings capture the current stream to Matroska (MKV). Leave a folder blank to use Pictures/Vistora and Videos/Vistora (honouring XDG user folders). Include subtitles applies to saved screenshots and copied frames. Show capture buttons controls screenshot, clipboard, and idle recording controls in the player transport and Capture menu; an active or stopping recording keeps its stop control visible so it can always be ended. Capture is native-player only and stays hidden in the WebView fallback.";

#[derive(Clone)]
pub(crate) struct CaptureSettingsHandlers {
    pub(crate) format: SettingsHandler,
    pub(crate) include_subtitles: SettingsHandler,
    pub(crate) show_buttons: SettingsHandler,
}

#[derive(Clone)]
pub(crate) struct PlaybackSettingsHandlers {
    pub(crate) repeat_file: SettingsHandler,
    pub(crate) exact_seek: SettingsHandler,
    pub(crate) seek_step: SettingsHandler,
}

#[derive(Clone)]
pub(crate) struct AudioSettingsHandlers {
    pub(crate) volume_ceiling: SettingsHandler,
    pub(crate) replay_gain: SettingsHandler,
    pub(crate) channel_layout: SettingsHandler,
    pub(crate) passthrough: SettingsHandler,
    pub(crate) reset_output_device: SettingsHandler,
}

#[derive(Clone)]
pub(crate) struct SubtitleStyleHandlers {
    pub(crate) text_color: SettingsHandler,
    pub(crate) background: SettingsHandler,
    pub(crate) position: SettingsHandler,
    pub(crate) outline: SettingsHandler,
    pub(crate) shadow: SettingsHandler,
    pub(crate) ass_override: SettingsHandler,
}
fn subtitle_delay_row(
    value: String,
    on_down: SettingsHandler,
    on_up: SettingsHandler,
    cx: &mut App,
) -> impl IntoElement {
    h_flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .w(rems(10.0))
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
    pub(super) opensubtitles_input: &'a Entity<InputState>,
    pub(super) screenshots_folder_input: &'a Entity<InputState>,
    pub(super) recordings_folder_input: &'a Entity<InputState>,
    pub(super) subtitle_anchor: ScrollAnchor,
    pub(super) on_cycle_playback: SettingsHandler,
    pub(super) on_toggle_autoplay: SettingsHandler,
    pub(super) on_cycle_autoplay_countdown: SettingsHandler,
    pub(super) on_playback_settings: PlaybackSettingsHandlers,
    pub(super) on_cycle_subtitle_size: SettingsHandler,
    pub(super) on_subtitle_delay_down: SettingsHandler,
    pub(super) on_subtitle_delay_up: SettingsHandler,
    pub(super) on_subtitle_style: SubtitleStyleHandlers,
    pub(super) on_audio_settings: AudioSettingsHandlers,
    pub(super) on_capture_settings: CaptureSettingsHandlers,
}

pub(super) fn playback_panel(
    inputs: &RetainedPlaybackInputs<'_>,
    cx: &mut App,
) -> impl IntoElement {
    panel_with_rows(playback_section_rows(inputs, cx), cx)
}

pub(super) fn subtitles_panel(
    inputs: &RetainedPlaybackInputs<'_>,
    cx: &mut App,
) -> impl IntoElement {
    panel_with_rows(subtitle_section_rows(inputs, cx), cx)
}

pub(super) fn audio_panel(inputs: &RetainedPlaybackInputs<'_>, cx: &mut App) -> impl IntoElement {
    panel_with_rows(audio_section_rows(inputs, cx), cx)
}

pub(super) fn capture_panel(inputs: &RetainedPlaybackInputs<'_>, cx: &mut App) -> impl IntoElement {
    panel_with_rows(capture_section_rows(inputs, cx), cx)
}

fn panel_with_rows(rows: Vec<AnyElement>, cx: &mut App) -> impl IntoElement {
    let mut panel = section::retained_panel(cx);
    for row in rows {
        panel = panel.child(row);
    }
    panel
}

fn playback_section_rows(inputs: &RetainedPlaybackInputs<'_>, cx: &mut App) -> Vec<AnyElement> {
    let settings = inputs.settings;
    let playback_prefs = settings.player_preferences.playback.sanitized();
    vec![
        section::section_header(section::SECTION_TITLES[1], PLAYBACK_HELP, cx).into_any_element(),
        section::edit_row("Default player", inputs.player_input, cx).into_any_element(),
        section::cycle_row(
            "settings-playback",
            "Playback",
            settings.playback_mode.label().to_string(),
            inputs.on_cycle_playback.clone(),
            cx,
        )
        .into_any_element(),
        section::cycle_row(
            "settings-autoplay-next",
            "Autoplay next episode",
            autoplay_next_label(settings.autoplay_next_episode).to_string(),
            inputs.on_toggle_autoplay.clone(),
            cx,
        )
        .into_any_element(),
        section::cycle_row(
            "settings-autoplay-countdown",
            "Autoplay countdown",
            autoplay_countdown_label(settings.autoplay_countdown_secs),
            inputs.on_cycle_autoplay_countdown.clone(),
            cx,
        )
        .into_any_element(),
        section::cycle_row(
            "settings-repeat-file",
            "Repeat file",
            repeat_mode_label(playback_prefs.repeat).to_string(),
            inputs.on_playback_settings.repeat_file.clone(),
            cx,
        )
        .into_any_element(),
        section::cycle_row(
            "settings-exact-seek",
            "Seeking",
            exact_seek_label(playback_prefs.exact_seek).to_string(),
            inputs.on_playback_settings.exact_seek.clone(),
            cx,
        )
        .into_any_element(),
        section::cycle_row(
            "settings-seek-step",
            "Seek step",
            seek_step_label(playback_prefs.seek_step_secs),
            inputs.on_playback_settings.seek_step.clone(),
            cx,
        )
        .into_any_element(),
    ]
}

fn subtitle_section_rows(inputs: &RetainedPlaybackInputs<'_>, cx: &mut App) -> Vec<AnyElement> {
    let settings = inputs.settings;
    let subtitle_style = settings.player_preferences.subtitle_style.sanitized();
    let mut rows = vec![
        section::section_header(section::SECTION_TITLES[2], SUBTITLES_HELP, cx).into_any_element(),
        section::anchored_row(
            "settings-row-subtitle-language",
            inputs.subtitle_anchor.clone(),
            section::edit_row("Subtitle language", inputs.subtitle_input, cx),
        )
        .into_any_element(),
        section::edit_row("OpenSubtitles API key", inputs.opensubtitles_input, cx)
            .into_any_element(),
        section::cycle_row(
            "settings-subtitle-size",
            SUBTITLE_SIZE_LABEL,
            subtitle_size_label(settings.subtitle_size),
            inputs.on_cycle_subtitle_size.clone(),
            cx,
        )
        .into_any_element(),
        subtitle_delay_row(
            subtitle_delay_label(settings.subtitle_delay_secs),
            inputs.on_subtitle_delay_down.clone(),
            inputs.on_subtitle_delay_up.clone(),
            cx,
        )
        .into_any_element(),
    ];
    rows.extend(subtitle_style_settings_rows(
        &inputs.on_subtitle_style,
        &subtitle_style,
        cx,
    ));
    rows
}

fn audio_section_rows(inputs: &RetainedPlaybackInputs<'_>, cx: &mut App) -> Vec<AnyElement> {
    let audio_prefs = inputs.settings.player_preferences.audio.sanitized();
    vec![
        section::section_header("Audio", AUDIO_HELP, cx).into_any_element(),
        section::cycle_row(
            "settings-audio-output-device",
            "Output device",
            audio_output_device_label_for(&audio_prefs.output_device, None),
            inputs.on_audio_settings.reset_output_device.clone(),
            cx,
        )
        .into_any_element(),
        section::cycle_row(
            "settings-audio-volume-ceiling",
            "Volume ceiling",
            audio_volume_ceiling_label(audio_prefs.volume_ceiling_percent),
            inputs.on_audio_settings.volume_ceiling.clone(),
            cx,
        )
        .into_any_element(),
        section::cycle_row(
            "settings-audio-replay-gain",
            "ReplayGain",
            audio_replay_gain_label(audio_prefs.replay_gain),
            inputs.on_audio_settings.replay_gain.clone(),
            cx,
        )
        .into_any_element(),
        section::cycle_row(
            "settings-audio-channels",
            "Channel layout",
            audio_channel_label(audio_prefs.channel_layout),
            inputs.on_audio_settings.channel_layout.clone(),
            cx,
        )
        .into_any_element(),
        section::cycle_row(
            "settings-audio-passthrough",
            "Passthrough",
            audio_passthrough_mode_label(audio_prefs.passthrough),
            inputs.on_audio_settings.passthrough.clone(),
            cx,
        )
        .into_any_element(),
        section::row("Audio delay", "Per-video in the audio menu", cx).into_any_element(),
        section::row(
            "Audio effects",
            "Equalizer, effects, and pitch in the player",
            cx,
        )
        .into_any_element(),
    ]
}

fn capture_section_rows(inputs: &RetainedPlaybackInputs<'_>, cx: &mut App) -> Vec<AnyElement> {
    let capture_prefs = inputs.settings.player_preferences.capture.sanitized();
    vec![
        section::section_header("Capture", CAPTURE_HELP, cx).into_any_element(),
        section::cycle_row(
            "settings-capture-format",
            "Screenshot format",
            capture_format_label(capture_prefs.format).to_string(),
            inputs.on_capture_settings.format.clone(),
            cx,
        )
        .into_any_element(),
        section::cycle_row(
            "settings-capture-subtitles",
            "Include subtitles",
            capture_include_subtitles_label(capture_prefs.include_subtitles).to_string(),
            inputs.on_capture_settings.include_subtitles.clone(),
            cx,
        )
        .into_any_element(),
        section::cycle_row(
            "settings-capture-buttons",
            "Show capture buttons",
            capture_buttons_label(capture_prefs.show_buttons).to_string(),
            inputs.on_capture_settings.show_buttons.clone(),
            cx,
        )
        .into_any_element(),
        section::edit_row_with_id(
            "Screenshots folder",
            "settings-capture-screenshots-folder",
            inputs.screenshots_folder_input,
            cx,
        )
        .into_any_element(),
        section::edit_row_with_id(
            "Recordings folder",
            "settings-capture-recordings-folder",
            inputs.recordings_folder_input,
            cx,
        )
        .into_any_element(),
        section::row(
            "Capture output",
            "Native player only; WebView hides capture controls",
            cx,
        )
        .into_any_element(),
    ]
}

#[must_use]
pub(crate) const fn capture_format_label(format: ScreenshotFormat) -> &'static str {
    format.label()
}

#[must_use]
pub(crate) const fn capture_include_subtitles_label(include: bool) -> &'static str {
    on_off_label(include)
}

#[must_use]
pub(crate) const fn capture_buttons_label(show: bool) -> &'static str {
    on_off_label(show)
}

#[must_use]
pub(crate) fn audio_volume_ceiling_label(percent: u32) -> String {
    format_volume_ceiling(percent)
}

#[must_use]
pub(crate) fn audio_replay_gain_label(mode: ReplayGainMode) -> String {
    replay_gain_label(mode).to_string()
}

#[must_use]
pub(crate) fn audio_channel_label(layout: AudioChannelLayout) -> String {
    audio_channel_layout_label(layout).to_string()
}

#[must_use]
pub(crate) fn audio_passthrough_mode_label(mode: AudioPassthrough) -> String {
    audio_passthrough_label(mode).to_string()
}

fn subtitle_style_settings_rows(
    handlers: &SubtitleStyleHandlers,
    style: &SubtitleStyle,
    cx: &mut App,
) -> Vec<AnyElement> {
    vec![
        section::cycle_row(
            "settings-subtitle-text-color",
            "Subtitle color",
            subtitle_text_color_label(style.text_color),
            handlers.text_color.clone(),
            cx,
        )
        .into_any_element(),
        section::cycle_row(
            "settings-subtitle-background",
            "Subtitle background",
            subtitle_background_color_label(style.background_color),
            handlers.background.clone(),
            cx,
        )
        .into_any_element(),
        section::cycle_row(
            "settings-subtitle-position",
            "Subtitle position",
            subtitle_position_label(style.position).to_string(),
            handlers.position.clone(),
            cx,
        )
        .into_any_element(),
        section::cycle_row(
            "settings-subtitle-outline",
            "Subtitle outline",
            format_subtitle_px(style.outline_px),
            handlers.outline.clone(),
            cx,
        )
        .into_any_element(),
        section::cycle_row(
            "settings-subtitle-shadow",
            "Subtitle shadow",
            format_subtitle_px(style.shadow_px),
            handlers.shadow.clone(),
            cx,
        )
        .into_any_element(),
        section::cycle_row(
            "settings-subtitle-ass-override",
            "ASS override",
            subtitle_ass_override_label(style.ass_override).to_string(),
            handlers.ass_override.clone(),
            cx,
        )
        .into_any_element(),
    ]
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
        assert_eq!(subtitle_delay_label(0.1), "+0.1s");
        assert_eq!(subtitle_delay_label(-1.5), "-1.5s");
        assert_eq!(subtitle_delay_label(99.0), "+10.0s");
    }

    #[test]
    fn subtitle_style_default_labels_are_surfaced() {
        assert_eq!(capture_format_label(ScreenshotFormat::Png), "PNG");
        assert_eq!(capture_format_label(ScreenshotFormat::Jpeg), "JPEG");
        assert_eq!(capture_include_subtitles_label(true), "On");
        assert_eq!(capture_include_subtitles_label(false), "Off");
        assert_eq!(capture_buttons_label(true), "On");
        assert_eq!(capture_buttons_label(false), "Off");
        let style = crate::state::player_ui_state::SubtitleStyle::default();
        assert_eq!(subtitle_text_color_label(style.text_color), "White");
        assert_eq!(
            subtitle_background_color_label(style.background_color),
            "Dark"
        );
        assert_eq!(subtitle_position_label(style.position), "Bottom");
        assert_eq!(format_subtitle_px(style.outline_px), "1 px");
        assert_eq!(format_subtitle_px(style.shadow_px), "Off");
        assert_eq!(subtitle_ass_override_label(style.ass_override), "Scale");
    }

    #[test]
    fn audio_default_labels_are_surfaced() {
        assert_eq!(audio_volume_ceiling_label(100), "100%");
        assert_eq!(audio_volume_ceiling_label(999), "200%");
        assert_eq!(audio_replay_gain_label(ReplayGainMode::Track), "Track");
        assert_eq!(audio_channel_label(AudioChannelLayout::Surround51), "5.1");
        assert_eq!(
            audio_passthrough_mode_label(AudioPassthrough::Ac3Dts),
            "AC3 + DTS"
        );
        assert_eq!(
            audio_output_device_label_for(
                &crate::state::player_ui_state::AudioOutputDeviceSelection::Auto,
                None
            ),
            "Auto",
            "automatic output device renders as Auto"
        );
    }

    #[test]
    fn transport_default_labels_are_surfaced() {
        assert_eq!(
            repeat_mode_label(crate::state::player_ui_state::RepeatMode::Off),
            "Off"
        );
        assert_eq!(
            repeat_mode_label(crate::state::player_ui_state::RepeatMode::File),
            "On"
        );
        assert_eq!(exact_seek_label(true), "Exact");
        assert_eq!(exact_seek_label(false), "Keyframe");
        assert_eq!(seek_step_label(5), "5s");
        assert_eq!(seek_step_label(10), "10s");
        assert_eq!(seek_step_label(15), "15s");
        assert_eq!(seek_step_label(30), "30s");
        assert_eq!(seek_step_label(99), "10s");
    }
}
