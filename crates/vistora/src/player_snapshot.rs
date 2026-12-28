use std::time::{Duration, Instant};

use super::services::playback_decision::{self, FallbackReason, MediaErrorKind};
use super::state::player_ui_state::{
    AudioObserved, AudioOutputDevice, AudioOutputDeviceSelection, BackendRecordingState, ChapterUi,
    MediaInfo, PlayerTrack, PlayerUiState, TrackId, TrackKind, clamp_speed,
};

const MAX_SNAPSHOT_TRACKS: usize = 64;
const MAX_SNAPSHOT_CHAPTERS: usize = 512;

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "guarded finite and >= 0 above; millisecond truncation is fine for an idle timestamp"
)]
pub(crate) fn activity_instant_from_idle(now: Instant, idle_ms: f64) -> Option<Instant> {
    if !idle_ms.is_finite() || idle_ms < 0.0 {
        return None;
    }
    now.checked_sub(Duration::from_millis(idle_ms as u64))
}

pub(crate) fn fold_page_activity(last_activity: &mut Instant, idle_ms: Option<f64>) {
    if let Some(activity) =
        idle_ms.and_then(|idle| activity_instant_from_idle(Instant::now(), idle))
        && activity > *last_activity
    {
        *last_activity = activity;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ErrorSurface {
    None,
    Unsupported { note: String, reason: String },
    Temporary { note: String },
}

pub(crate) fn snapshot_has_no_video(snapshot: &PlayerSnapshot) -> bool {
    snapshot.error_code == 0
        && snapshot.video_tracks == 0
        && snapshot.video_width <= 0.0
        && snapshot.position.is_some_and(|t| t > 2.0)
}

pub(crate) fn snapshot_is_empty(
    position: Option<f64>,
    duration: Option<f64>,
    buffered: Option<f64>,
) -> bool {
    let zero_or_missing = |value: Option<f64>| value.is_none_or(|v| !v.is_finite() || v <= 0.0);
    zero_or_missing(duration) && zero_or_missing(position) && zero_or_missing(buffered)
}

pub(crate) fn error_surface_for(code: i64, message: &str) -> ErrorSurface {
    if code == 0 {
        return ErrorSurface::None;
    }
    match playback_decision::classify_webview_error(code) {
        MediaErrorKind::UnsupportedMedia | MediaErrorKind::DecoderFailure => {
            let trimmed = message.trim();
            let note = if trimmed.is_empty() {
                "The integrated player can't play this file.".to_string()
            } else {
                format!("The integrated player can't play this file ({trimmed}).")
            };
            ErrorSurface::Unsupported {
                note,
                reason: FallbackReason::UnsupportedMedia.to_string(),
            }
        }
        MediaErrorKind::TemporaryNetwork | MediaErrorKind::Aborted | MediaErrorKind::Unknown => {
            ErrorSurface::Temporary {
                note: "The stream is having trouble loading…".to_string(),
            }
        }
    }
}

pub(crate) const IPC_KIND_BACK: u8 = 0;
pub(crate) const IPC_KIND_FULLSCREEN: u8 = 1;
pub(crate) const IPC_KIND_SPEED_CYCLE: u8 = 2;
pub(crate) const IPC_KIND_NEXT_EPISODE: u8 = 3;
pub(crate) const IPC_KIND_PREV_EPISODE: u8 = 4;

pub(crate) const IPC_DEDUP_WINDOW: Duration = Duration::from_millis(1500);

pub(crate) const COMMAND_DEBOUNCE: Duration = Duration::from_millis(600);

pub(crate) fn debounce_allows(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|at| {
        now.checked_duration_since(at)
            .is_some_and(|elapsed| elapsed >= COMMAND_DEBOUNCE)
    })
}

#[must_use]
pub(crate) const fn command_should_fire(last_seq: u64, now_seq: u64) -> bool {
    now_seq > last_seq
}

#[must_use]
pub(crate) fn ipc_recent(last: Option<(u8, Instant)>, kind: u8, now: Instant) -> bool {
    last.is_some_and(|(last_kind, at)| {
        last_kind == kind
            && now
                .checked_duration_since(at)
                .is_some_and(|elapsed| elapsed <= IPC_DEDUP_WINDOW)
    })
}

/// One bounded menu action queued by the page and delivered through `state().me`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MenuActionEvent {
    /// Page-assigned monotonic event id.
    pub(crate) id: u64,
    /// Page menu action name (for example `toggle_subtitles` or `chapter:12.5`).
    pub(crate) action: String,
}

/// Maximum menu events the page keeps in its pending log.
const MENU_EVENT_LOG_LIMIT: usize = 32;

fn parse_menu_events(state: &serde_json::Value) -> Vec<MenuActionEvent> {
    let Some(entries) = state.get("me").and_then(serde_json::Value::as_array) else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|entry| {
            let pair = entry.as_array()?;
            if pair.len() != 2 {
                return None;
            }
            let id = pair[0].as_u64()?;
            let action = pair[1].as_str()?;
            Some(MenuActionEvent {
                id,
                action: action.to_string(),
            })
        })
        .take(MENU_EVENT_LOG_LIMIT)
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SecondarySubtitleSnapshot {
    #[default]
    Unreported,
    Off,
    Active(TrackId),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlayerSnapshot {
    pub(crate) source_token: u64,
    pub(crate) ready_state: Option<u8>,
    pub(crate) position: Option<f64>,
    pub(crate) duration: Option<f64>,
    pub(crate) paused: Option<bool>,
    pub(crate) buffered: Option<f64>,
    pub(crate) error_code: i64,
    pub(crate) error_message: String,
    pub(crate) video_width: f64,
    pub(crate) video_tracks: i64,
    pub(crate) idle_ms: Option<f64>,
    pub(crate) esc_seq: u64,
    pub(crate) fs_seq: u64,
    pub(crate) spd_seq: u64,
    pub(crate) nxt_seq: u64,
    pub(crate) prv_seq: u64,
    pub(crate) last_key: String,
    pub(crate) volume: Option<f32>,
    pub(crate) muted: Option<bool>,
    pub(crate) ended: Option<bool>,
    pub(crate) rate: Option<f32>,
    pub(crate) audio_count: Option<i32>,
    pub(crate) audio_active: Option<usize>,
    pub(crate) audio_device: Option<AudioOutputDeviceSelection>,
    pub(crate) audio_devices: Option<Vec<AudioOutputDevice>>,
    pub(crate) subtitle_count: Option<i32>,
    pub(crate) subtitle_active: Option<usize>,
    pub(crate) subtitle_available: Option<bool>,
    pub(crate) subtitle_visible: Option<bool>,
    pub(crate) secondary_subtitle: SecondarySubtitleSnapshot,
    pub(crate) tracks: Option<Vec<PlayerTrack>>,
    pub(crate) chapters: Option<Vec<ChapterUi>>,
    pub(crate) media_info: Option<MediaInfo>,
    pub(crate) recording: Option<BackendRecordingState>,
    pub(crate) menu_events: Vec<MenuActionEvent>,
}

#[cfg(any(test, feature = "vistora-tests"))]
pub(crate) const fn snapshot_fixture(
    position: Option<f64>,
    error_code: i64,
    video_width: f64,
    video_tracks: i64,
) -> PlayerSnapshot {
    PlayerSnapshot {
        source_token: 0,
        ready_state: None,
        position,
        duration: None,
        paused: None,
        buffered: None,
        error_code,
        error_message: String::new(),
        video_width,
        video_tracks,
        idle_ms: None,
        esc_seq: 0,
        fs_seq: 0,
        spd_seq: 0,
        nxt_seq: 0,
        prv_seq: 0,
        last_key: String::new(),
        volume: None,
        muted: None,
        ended: None,
        rate: None,
        audio_count: None,
        audio_active: None,
        audio_device: None,
        audio_devices: None,
        subtitle_count: None,
        subtitle_active: None,
        subtitle_available: None,
        subtitle_visible: None,
        secondary_subtitle: SecondarySubtitleSnapshot::Unreported,
        tracks: None,
        chapters: None,
        media_info: None,
        recording: None,
        menu_events: Vec::new(),
    }
}

struct ParsedSubtitleSnapshot {
    count: Option<i32>,
    active: Option<usize>,
    available: Option<bool>,
    visible: Option<bool>,
}

fn parse_subtitle_snapshot(state: &serde_json::Value) -> ParsedSubtitleSnapshot {
    let count = state
        .get("sc")
        .and_then(serde_json::Value::as_i64)
        .and_then(|count| i32::try_from(count).ok())
        .filter(|count| *count >= -1);
    let mode = state.get("subs").and_then(serde_json::Value::as_str);
    let available = match count {
        Some(count) if count >= 0 => Some(count > 0),
        _ => mode.filter(|mode| !mode.is_empty()).map(|_| true),
    };
    let visible = state
        .get("subEnabled")
        .and_then(serde_json::Value::as_bool)
        .or(match mode {
            Some("showing") => Some(true),
            Some("hidden") => Some(false),
            _ => None,
        });
    ParsedSubtitleSnapshot {
        count,
        active: state
            .get("sa")
            .and_then(serde_json::Value::as_i64)
            .filter(|index| *index >= 0)
            .and_then(|index| usize::try_from(index).ok()),
        available,
        visible,
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "volume/rate precision beyond f32 is irrelevant for UI state"
)]
pub(crate) fn parse_player_snapshot(state: &serde_json::Value) -> PlayerSnapshot {
    let subtitles = parse_subtitle_snapshot(state);
    PlayerSnapshot {
        source_token: state
            .get("st")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0),
        ready_state: state
            .get("rs")
            .and_then(serde_json::Value::as_u64)
            .and_then(|ready| u8::try_from(ready).ok()),
        position: state.get("t").and_then(serde_json::Value::as_f64),
        duration: state.get("d").and_then(serde_json::Value::as_f64),
        paused: state.get("paused").and_then(serde_json::Value::as_bool),
        buffered: state.get("buffered").and_then(serde_json::Value::as_f64),
        error_code: state
            .get("error")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(0),
        error_message: state
            .get("errorMessage")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string(),
        video_width: state
            .get("vw")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.0),
        video_tracks: state
            .get("vt")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(-1),
        idle_ms: state.get("idle").and_then(serde_json::Value::as_f64),
        esc_seq: state
            .get("esc")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0),
        fs_seq: state
            .get("fs")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0),
        spd_seq: state
            .get("spd")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0),
        nxt_seq: state
            .get("nxt")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0),
        prv_seq: state
            .get("prv")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0),
        last_key: state
            .get("lastKey")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string(),
        volume: state
            .get("vol")
            .and_then(serde_json::Value::as_f64)
            .map(|v| v as f32),
        muted: state.get("muted").and_then(serde_json::Value::as_bool),
        ended: state.get("ended").and_then(serde_json::Value::as_bool),
        rate: state
            .get("rate")
            .and_then(serde_json::Value::as_f64)
            .map(|v| v as f32),
        audio_count: state
            .get("ac")
            .and_then(serde_json::Value::as_i64)
            .and_then(|count| i32::try_from(count).ok())
            .filter(|count| *count >= -1),
        audio_active: state
            .get("aa")
            .and_then(serde_json::Value::as_i64)
            .filter(|index| *index >= 0)
            .and_then(|index| usize::try_from(index).ok()),
        audio_device: state.get("audioDevice").and_then(|value| {
            serde_json::from_value::<AudioOutputDeviceSelection>(value.clone()).ok()
        }),
        audio_devices: parse_snapshot_audio_devices(state),
        subtitle_count: subtitles.count,
        subtitle_active: subtitles.active,
        subtitle_available: subtitles.available,
        subtitle_visible: subtitles.visible,
        secondary_subtitle: parse_secondary_subtitle_snapshot(state),
        tracks: parse_snapshot_tracks(state),
        chapters: parse_snapshot_chapters(state),
        media_info: parse_snapshot_media_info(state),
        recording: state
            .get("recording")
            .and_then(BackendRecordingState::from_json),
        menu_events: parse_menu_events(state),
    }
}

fn parse_snapshot_audio_devices(state: &serde_json::Value) -> Option<Vec<AudioOutputDevice>> {
    let entries = state.get("audioDevices")?.as_array()?;
    let mut devices = Vec::new();
    for entry in entries.iter().take(64) {
        let Ok(device) = serde_json::from_value::<AudioOutputDevice>(entry.clone()) else {
            continue;
        };
        let Some(device) = device.sanitized() else {
            continue;
        };
        if devices
            .iter()
            .any(|existing: &AudioOutputDevice| existing.name == device.name)
        {
            continue;
        }
        devices.push(device);
    }
    Some(devices)
}

fn parse_secondary_subtitle_snapshot(state: &serde_json::Value) -> SecondarySubtitleSnapshot {
    match state.get("ssid") {
        None => SecondarySubtitleSnapshot::Unreported,
        Some(serde_json::Value::Number(number)) => number
            .as_i64()
            .filter(|track_id| *track_id >= 0)
            .map_or(SecondarySubtitleSnapshot::Off, |track_id| {
                SecondarySubtitleSnapshot::Active(TrackId(track_id))
            }),
        Some(_) => SecondarySubtitleSnapshot::Off,
    }
}

fn parse_snapshot_tracks(state: &serde_json::Value) -> Option<Vec<PlayerTrack>> {
    let entries = state.get("tracks")?.as_array()?;
    let mut tracks = Vec::with_capacity(entries.len().min(MAX_SNAPSHOT_TRACKS));
    for entry in entries.iter().take(MAX_SNAPSHOT_TRACKS) {
        let Ok(track) = serde_json::from_value::<PlayerTrack>(entry.clone()) else {
            continue;
        };
        let track = track.sanitized();
        if track.kind != TrackKind::Other {
            tracks.push(track);
        }
    }
    Some(tracks)
}

fn parse_snapshot_chapters(state: &serde_json::Value) -> Option<Vec<ChapterUi>> {
    let entries = state.get("chapters")?.as_array()?;
    let mut chapters: Vec<ChapterUi> = entries
        .iter()
        .take(MAX_SNAPSHOT_CHAPTERS)
        .filter_map(parse_snapshot_chapter)
        .collect();
    chapters.sort_by(|left, right| left.start_secs.total_cmp(&right.start_secs));
    chapters.dedup_by(|next, kept| {
        next.start_secs.total_cmp(&kept.start_secs) == std::cmp::Ordering::Equal
    });
    for (index, chapter) in chapters.iter_mut().enumerate() {
        if chapter.title.is_empty() {
            chapter.title = format!("Chapter {}", index + 1);
        }
    }
    Some(chapters)
}

fn parse_snapshot_chapter(entry: &serde_json::Value) -> Option<ChapterUi> {
    let object = entry.as_object()?;
    let start_secs = object
        .get("start_secs")
        .or_else(|| object.get("time"))?
        .as_f64()?;
    if !start_secs.is_finite() || start_secs < 0.0 {
        return None;
    }
    let title = object
        .get("title")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map_or_else(String::new, str::to_string);
    Some(ChapterUi { start_secs, title })
}

fn parse_snapshot_media_info(state: &serde_json::Value) -> Option<MediaInfo> {
    let object = state.get("media")?.as_object()?;
    let value = serde_json::Value::Object(object.clone());
    serde_json::from_value::<MediaInfo>(value)
        .ok()
        .map(|info| info.sanitized())
}

pub(crate) fn reconcile_player_snapshot_fields(
    state: &mut PlayerUiState,
    snapshot: &PlayerSnapshot,
    completed: &mut bool,
    rate: &mut f32,
    sync_prefs: bool,
) {
    let snapshot_tracks_have_subtitles = reconcile_snapshot_tracks(state, snapshot);
    if let Some(chapters) = &snapshot.chapters {
        state.chapters.clone_from(chapters);
    }
    reconcile_snapshot_secondary_subtitle(state, snapshot.secondary_subtitle);
    if let Some(media_info) = &snapshot.media_info {
        state.media_info.clone_from(media_info);
    }
    state.audio_observed = AudioObserved {
        device: snapshot.audio_device.clone(),
        devices: snapshot.audio_devices.clone(),
    };
    if sync_prefs {
        reconcile_snapshot_preferences(state, snapshot, rate, snapshot_tracks_have_subtitles);
    }
    reconcile_snapshot_ended(state, snapshot, completed, rate);
}

fn reconcile_snapshot_tracks(state: &mut PlayerUiState, snapshot: &PlayerSnapshot) -> bool {
    let snapshot_tracks_have_subtitles = snapshot
        .tracks
        .as_ref()
        .is_some_and(|tracks| tracks.iter().any(|track| track.kind == TrackKind::Subtitle));
    if let Some(tracks) = &snapshot.tracks {
        state.tracks.clone_from(tracks);
        let subtitle_tracks: Vec<&PlayerTrack> = tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Subtitle)
            .collect();
        let active = subtitle_tracks
            .iter()
            .find(|track| track.selected)
            .map(|track| track.id)
            .or_else(|| {
                snapshot
                    .subtitle_active
                    .and_then(|index| subtitle_tracks.get(index).map(|track| track.id))
            });
        state.selected_subtitle_track = active;
        if !subtitle_tracks.is_empty() {
            state.subtitle_available = true;
        }
    }
    snapshot_tracks_have_subtitles
}

const fn reconcile_snapshot_secondary_subtitle(
    state: &mut PlayerUiState,
    secondary_subtitle: SecondarySubtitleSnapshot,
) {
    match secondary_subtitle {
        SecondarySubtitleSnapshot::Unreported => {}
        SecondarySubtitleSnapshot::Off => {
            state.secondary_subtitle_track = None;
            state.session_overrides.secondary_subtitle_track = None;
        }
        SecondarySubtitleSnapshot::Active(track_id) => {
            state.secondary_subtitle_track = Some(track_id);
            state.session_overrides.secondary_subtitle_track = Some(track_id);
        }
    }
}

fn reconcile_snapshot_preferences(
    state: &mut PlayerUiState,
    snapshot: &PlayerSnapshot,
    rate: &mut f32,
    snapshot_tracks_have_subtitles: bool,
) {
    if let Some(volume) = snapshot.volume
        && volume.is_finite()
    {
        state.volume = volume.clamp(0.0, 1.0);
    }
    if let Some(muted) = snapshot.muted {
        state.muted = muted;
    }
    if let Some(new_rate) = snapshot.rate
        && new_rate.is_finite()
        && new_rate > 0.0
    {
        *rate = new_rate;
        state.speed = clamp_speed(new_rate);
    }
    if let Some(count) = snapshot.audio_count {
        state.audio_track_count = count;
    }
    if let Some(active) = snapshot.audio_active {
        state.audio_active = Some(active);
    }
    if snapshot.tracks.is_none()
        && let Some(index) = snapshot.subtitle_active
    {
        state.selected_subtitle_track = state
            .tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Subtitle)
            .nth(index)
            .map(|track| track.id);
    }
    if snapshot.subtitle_available == Some(true) || snapshot_tracks_have_subtitles {
        state.subtitle_available = true;
    }
    let subtitle_track_known = snapshot.subtitle_available == Some(true)
        || snapshot.subtitle_count.is_some_and(|count| count > 0)
        || snapshot.subtitle_active.is_some()
        || snapshot_tracks_have_subtitles;
    if subtitle_track_known && let Some(visible) = snapshot.subtitle_visible {
        state.subtitles_enabled = visible;
    }
}

fn reconcile_snapshot_ended(
    state: &mut PlayerUiState,
    snapshot: &PlayerSnapshot,
    completed: &mut bool,
    rate: &mut f32,
) {
    if let Some(ended) = snapshot.ended {
        if ended != *completed {
            tracing::debug!(
                "playback {} (ended={} rate={})",
                if ended { "completed" } else { "resumed" },
                ended,
                *rate,
            );
        }
        *completed = ended;
        if ended {
            state.playing = false;
            state.buffering = false;
        }
    }
}

#[cfg(test)]
mod tests;
