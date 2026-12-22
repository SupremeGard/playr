use super::super::app_helpers::grid_columns;
use super::super::player_shell::should_autoplay_next_episode;
use super::super::services::MediaKind;
use super::super::services::episode_service::episode_media_ref;
use super::remux_service::CodecProbe;
use super::{
    CHROME_IDLE_HIDE, PlayerKeyAction, PlayerUiState, SEARCH_DEBOUNCE, STALL_POLL_THRESHOLD,
    SeekDragEvent, UpNextDecision, UpNextPending, UpNextTick, apply_seek_drag, chrome_visible,
    close_player_should_record_history, external_handoff_should_close_player, is_audio_only_target,
    is_same_play_request, mark_unavailable_by_id, mini_player_should_show,
    navigation_away_should_close_player, player_key_action, probed_direct_external_reason,
    resolve_player_return_page, search_debounce_should_fire, seeded_player_prefs,
    should_record_outgoing_facts, stall_should_flag, toggle_autoplay_next_episode,
    up_next_arm_action, up_next_should_play_now, up_next_tick,
};
use super::{FallbackReason, MediaRef};
use std::time::{Duration, Instant};

fn autoplay_series_ref(episode_label: Option<&str>) -> MediaRef {
    MediaRef {
        id: "tmdb-tv-1".to_string(),
        title: "Dark".to_string(),
        kind: MediaKind::Series,
        episode_label: episode_label.map(str::to_string),
        play_target: Some("Dark".to_string()),
        ..MediaRef::default()
    }
}

mod playback;
mod shell;
