use std::time::Duration;

use gpui_kit::Entity;
use gpui_kit::component::input::InputState;

use super::navigation::Page;
use super::player_backend::BackendCapabilities;
use super::services::collections_service::Collection;
use super::services::remux_service;
use super::services::settings_service::{self, UserSettings};
use super::services::storage_service;
use super::services::{MediaRef, episode_label, episode_service};
use super::state::player_ui_state::{
    ChapterUi, PlayerUiState, SeekDragEvent, SeekDragOutcome, bookmark_source_key,
    reduce_seek_drag, seek_controls_enabled,
};

mod player_wiring;
mod up_next;
pub(crate) use player_wiring::{
    AutoRemuxRoute, ProbedDirectAction, auto_remux_route_after_runtime_error,
    details_tmdb_media_type, grid_columns, mark_unavailable_by_id, parse_tmdb_id,
    probed_direct_action,
};
pub(crate) use up_next::{
    UpNextDecision, UpNextPending, UpNextTick, up_next_arm_action, up_next_should_play_now,
    up_next_tick,
};

pub(crate) const GRID_CARD_PITCH_PX: f32 = 258.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StatusKind {
    Info,
    Error,
}

pub(crate) const STATUS_TOAST_DURATION: Duration = Duration::from_secs(3);

#[derive(Clone, Debug)]
pub(crate) struct StatusMessage {
    pub(crate) text: String,
    pub(crate) kind: StatusKind,
}

impl StatusMessage {
    pub(crate) fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            kind: StatusKind::Info,
        }
    }

    pub(crate) fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            kind: StatusKind::Error,
        }
    }
}

pub(crate) const STALL_POLL_THRESHOLD: u32 = 20;

pub(crate) const CHROME_IDLE_HIDE: Duration = Duration::from_secs(3);

pub(crate) const fn chrome_visible(can_embed: bool, idle: Duration) -> bool {
    !can_embed || idle.as_secs_f64() < CHROME_IDLE_HIDE.as_secs_f64()
}

#[must_use]
pub(crate) const fn player_chrome_desired(
    can_embed: bool,
    idle: Duration,
    menu_open: bool,
) -> bool {
    chrome_visible(can_embed, idle) || (can_embed && menu_open)
}

pub(crate) const fn stall_should_flag(consecutive_empty_polls: u32) -> bool {
    consecutive_empty_polls >= STALL_POLL_THRESHOLD
}

pub(crate) fn is_audio_only_target(target: &str) -> bool {
    let path = target
        .split(['?', '#'])
        .next()
        .unwrap_or(target)
        .to_ascii_lowercase();
    [
        ".mp3", ".aac", ".flac", ".ogg", ".oga", ".opus", ".wav", ".m4a", ".wma",
    ]
    .iter()
    .any(|ext| path.ends_with(ext))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlayerKeyAction {
    VolumeUp,
    VolumeDown,
    CycleSpeed,
    NextEpisode,
    PrevEpisode,
    Digit(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlayerTransportKey {
    ShuttleSlower,
    ShuttleFaster,
    FrameBack,
    FrameForward,
    PrevChapter,
    NextChapter,
    GoToTime,
    AddBookmark,
}

#[must_use]
pub(crate) fn player_transport_key_action(key: &str, shift: bool) -> Option<PlayerTransportKey> {
    match (key, shift) {
        ("j", false) => Some(PlayerTransportKey::ShuttleSlower),
        ("l", false) => Some(PlayerTransportKey::ShuttleFaster),
        ("g", false) => Some(PlayerTransportKey::GoToTime),
        ("pageup", false) => Some(PlayerTransportKey::PrevChapter),
        ("pagedown", false) => Some(PlayerTransportKey::NextChapter),
        ("left", true) => Some(PlayerTransportKey::FrameBack),
        ("right", true) => Some(PlayerTransportKey::FrameForward),
        ("b" | "B", true) => Some(PlayerTransportKey::AddBookmark),
        _ => None,
    }
}

#[must_use]
pub(crate) fn seek_step_feedback(delta_secs: f64) -> String {
    if !delta_secs.is_finite() {
        return "Seek".to_string();
    }
    let magnitude = delta_secs.abs();
    let seconds = if (magnitude - magnitude.round()).abs() < 0.05 {
        format!("{magnitude:.0}")
    } else {
        format!("{magnitude:.1}")
    };
    if delta_secs < 0.0 {
        format!("Back {seconds} seconds")
    } else {
        format!("Forward {seconds} seconds")
    }
}

#[must_use]
pub(crate) fn player_key_action(key: &str) -> Option<PlayerKeyAction> {
    match key {
        "up" | "ArrowUp" => Some(PlayerKeyAction::VolumeUp),
        "down" | "ArrowDown" => Some(PlayerKeyAction::VolumeDown),
        "comma" | "period" | "," | "." | "<" | ">" => Some(PlayerKeyAction::CycleSpeed),
        "n" | "N" => Some(PlayerKeyAction::NextEpisode),
        "p" | "P" => Some(PlayerKeyAction::PrevEpisode),
        "1" => Some(PlayerKeyAction::Digit(1)),
        "2" => Some(PlayerKeyAction::Digit(2)),
        "3" => Some(PlayerKeyAction::Digit(3)),
        "4" => Some(PlayerKeyAction::Digit(4)),
        "5" => Some(PlayerKeyAction::Digit(5)),
        "6" => Some(PlayerKeyAction::Digit(6)),
        "7" => Some(PlayerKeyAction::Digit(7)),
        "8" => Some(PlayerKeyAction::Digit(8)),
        "9" => Some(PlayerKeyAction::Digit(9)),
        _ => None,
    }
}

pub(crate) const SEARCH_DEBOUNCE: Duration = Duration::from_millis(300);

pub(crate) const fn search_debounce_should_fire(
    captured_revision: u64,
    current_revision: u64,
    query_empty: bool,
) -> bool {
    !query_empty && captured_revision == current_revision
}

#[must_use]
pub(crate) const fn external_handoff_should_close_player(
    has_media: bool,
    has_target: bool,
    launch_in_progress: bool,
) -> bool {
    has_media && has_target && !launch_in_progress
}

#[must_use]
pub(crate) const fn resolve_player_return_page(origin: Option<Page>) -> Page {
    match origin {
        Some(page) if !matches!(page, Page::Player) => page,
        _ => Page::Home,
    }
}

#[must_use]
pub(crate) const fn mini_player_should_show(session_live: bool, page: Page) -> bool {
    session_live && !matches!(page, Page::Player)
}

#[must_use]
pub(crate) const fn navigation_away_should_close_player(session_live: bool, target: Page) -> bool {
    !session_live && !matches!(target, Page::Player)
}

#[must_use]
pub(crate) fn should_record_outgoing_facts(
    session_started: bool,
    served_player_active: bool,
    player_webview_open: bool,
    position_secs: f64,
) -> bool {
    session_started
        && close_player_should_record_history(
            served_player_active,
            player_webview_open,
            position_secs,
        )
}

#[must_use]
pub(crate) fn close_player_should_record_history(
    served_player_active: bool,
    player_webview_open: bool,
    position_secs: f64,
) -> bool {
    served_player_active || (player_webview_open && position_secs > 0.0)
}

pub(crate) fn chapter_uis(chapters: Vec<remux_service::Chapter>) -> Vec<ChapterUi> {
    chapters
        .into_iter()
        .map(|chapter| ChapterUi {
            start_secs: chapter.start_secs,
            title: chapter.title,
        })
        .collect()
}

pub(crate) fn storage_clear_message(label: &str, report: &storage_service::ClearReport) -> String {
    let failed = if report.failed > 0 {
        format!("; {} could not be removed", report.failed)
    } else {
        String::new()
    };
    format!(
        "{label}: removed {} files ({} freed){failed}",
        report.removed_files,
        storage_service::format_bytes(report.removed_bytes)
    )
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SeededPlayerPrefs {
    pub(crate) volume: f32,
    pub(crate) muted: bool,
    pub(crate) speed: f32,
    pub(crate) audio_track: Option<usize>,
    pub(crate) subtitle_size_percent: u32,
    pub(crate) subtitle_offset_secs: f64,
}

#[derive(Debug)]
pub(crate) struct SeededPlayerUi {
    pub(crate) ui: PlayerUiState,
    pub(crate) audio_track: Option<usize>,
    pub(crate) speed: f32,
}

#[must_use]
pub(crate) fn seeded_player_prefs(settings: &UserSettings) -> SeededPlayerPrefs {
    SeededPlayerPrefs {
        volume: settings_service::sanitize_player_volume(settings.player_volume),
        muted: settings.player_muted,
        speed: settings_service::sanitize_playback_speed(settings.playback_speed),
        audio_track: settings.audio_track,
        subtitle_size_percent: settings_service::sanitize_subtitle_size(settings.subtitle_size),
        subtitle_offset_secs: settings_service::sanitize_subtitle_delay_secs(
            settings.subtitle_delay_secs,
        ),
    }
}

#[must_use]
pub(crate) fn seeded_player_ui(
    media: &MediaRef,
    settings: &UserSettings,
    (has_next_episode, has_prev_episode): (bool, bool),
    capabilities: BackendCapabilities,
) -> SeededPlayerUi {
    let shell = capabilities.shell();
    let prefs = seeded_player_prefs(settings);
    let episode_label = episode_service::autoplay_episode_coords(media)
        .map(|(season, episode)| episode_label::episode_code(season, episode));
    let mut preferences = settings.player_preferences.clone().sanitized();
    preferences.subtitle_style.size_percent = prefs.subtitle_size_percent;
    let bookmark_key = bookmark_source_key(media.play_target.as_deref());
    let bookmarks = bookmark_key
        .as_ref()
        .map_or_else(Vec::new, |key| settings.bookmarks.for_source(key).to_vec());
    SeededPlayerUi {
        ui: PlayerUiState {
            title: media.title.clone(),
            subtitle_offset_secs: prefs.subtitle_offset_secs,
            subtitle_size_percent: prefs.subtitle_size_percent,
            volume: prefs.volume,
            muted: prefs.muted,
            speed: prefs.speed,
            preferences,
            has_next_episode,
            has_prev_episode,
            episode_label,
            sleep_timer_available: shell.sleep_timer,
            bookmarks_available: shell.bookmarks,
            sleep_timer_action: settings.sleep_timer_action,
            bookmark_source_available: bookmark_key.is_some(),
            bookmarks,
            ..PlayerUiState::default()
        },
        audio_track: prefs.audio_track,
        speed: prefs.speed,
    }
}

pub(crate) const fn toggle_autoplay_next_episode(settings: &mut UserSettings) {
    settings.autoplay_next_episode = !settings.autoplay_next_episode;
}

#[must_use]
pub(crate) fn is_same_play_request(current: &MediaRef, candidate: &MediaRef) -> bool {
    current.id == candidate.id
        && current.episode_label == candidate.episode_label
        && current.play_target == candidate.play_target
}

pub(crate) fn collection_name_lookup(collections: &[Collection], id: &str) -> Option<String> {
    collections
        .iter()
        .find(|collection| collection.id == id)
        .map(|collection| collection.name.clone())
}

pub(crate) fn collection_member_title(
    collections: &[Collection],
    collection_id: &str,
    member_id: &str,
) -> Option<String> {
    collections
        .iter()
        .find(|collection| collection.id == collection_id)
        .and_then(|collection| {
            collection
                .members
                .iter()
                .find(|member| member.id == member_id)
        })
        .map(|member| member.title.clone())
}

pub(crate) struct SettingsInputs {
    pub(crate) player: Entity<InputState>,
    pub(crate) subtitle: Entity<InputState>,
    pub(crate) library: Entity<InputState>,
    pub(crate) ytdlp: Entity<InputState>,
    pub(crate) tmdb_key: Entity<InputState>,
    pub(crate) opensubtitles_key: Entity<InputState>,
    pub(crate) vpn: Entity<InputState>,
    pub(crate) artwork_cap: Entity<InputState>,
    pub(crate) backup_path: Entity<InputState>,
    pub(crate) capture_screenshots_folder: Entity<InputState>,
    pub(crate) capture_recordings_folder: Entity<InputState>,
}

pub(crate) struct ProfileInputs {
    pub(crate) new_slug: Entity<InputState>,
    pub(crate) new_name: Entity<InputState>,
    pub(crate) rename: Entity<InputState>,
    pub(crate) delete: Entity<InputState>,
    pub(crate) pin_current: Entity<InputState>,
    pub(crate) pin_new: Entity<InputState>,
    pub(crate) pin_confirm: Entity<InputState>,
}

pub(crate) fn apply_seek_drag(ui: &mut PlayerUiState, event: SeekDragEvent) -> Option<f64> {
    if seek_controls_enabled(ui) {
        match reduce_seek_drag(&mut ui.seek_drag, event, ui.duration_secs) {
            SeekDragOutcome::Seek(secs) => {
                ui.position_secs = secs;
                Some(secs)
            }
            _ => None,
        }
    } else {
        ui.seek_drag = None;
        None
    }
}

#[cfg(test)]
mod tests;
