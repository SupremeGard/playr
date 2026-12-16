//! Bridge player snapshot parse/reconcile + gesture dedup
//! primitives (issue #84 slice 38; polling/IPC loops stay in
//! app.rs/player_shell_state.rs).

use std::time::{Duration, Instant};

use super::player_ui_state::{clamp_speed, PlayerUiState};
use super::services::playback_decision::{self, FallbackReason, MediaErrorKind};

/// The activity instant implied by a JS-reported idle duration:
/// `now - idle`. `None` for non-finite or negative reports.
#[allow(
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

/// Fold a snapshot's `idle` report into the last-activity instant
/// (pointer activity inside the WebView never reaches GPUI
/// mouse-move, so the bridge reports its own idle time; taking the
/// max keeps whichever source is fresher).
pub(crate) fn fold_page_activity(last_activity: &mut Instant, idle_ms: Option<f64>) {
    if let Some(activity) =
        idle_ms.and_then(|idle| activity_instant_from_idle(Instant::now(), idle))
    {
        if activity > *last_activity {
            *last_activity = activity;
        }
    }
}

/// How a WebView media error should surface in the player UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ErrorSurface {
    /// No media error (`code == 0`).
    None,
    /// Genuinely unplayable media: latch the fallback offer
    /// (`can_embed = false` with `fallback_reason`/`embed_note`).
    Unsupported {
        /// Human-readable explanation for the offer panel (`embed_note`).
        note: String,
        /// `FallbackReason::UnsupportedMedia` display text (stored as
        /// `PlayerUiState::fallback_reason`).
        reason: String,
    },
    /// Temporary network/loading problem (or unrecognised code):
    /// show `error_note` with Retry; never claim unsupported.
    Temporary {
        /// Human-readable explanation shown with the Retry button.
        note: String,
    },
}

/// Whether playback is advancing (position past the buffering
/// warm-up) with no decoded video: no video tracks and zero video
/// width. Some engines silently drop an undecodable video track and
/// play only the audio — no media error fires, the picture stays
/// black — so the host must detect it from the snapshot instead.
/// Engines that don't report tracks (`video_tracks < 0`) never match.
pub(crate) fn snapshot_has_no_video(snapshot: &PlayerSnapshot) -> bool {
    snapshot.error_code == 0
        && snapshot.video_tracks == 0
        && snapshot.video_width <= 0.0
        && snapshot.position.is_some_and(|t| t > 2.0)
}

/// Whether a `state()` snapshot has received no media at all:
/// duration unknown/zero, position `0`, nothing buffered, and not
/// playing. Missing fields (bridge not ready yet) count as empty.
pub(crate) fn snapshot_is_empty(
    position: Option<f64>,
    duration: Option<f64>,
    paused: Option<bool>,
    buffered: Option<f64>,
) -> bool {
    let zero_or_missing = |value: Option<f64>| value.is_none_or(|v| !v.is_finite() || v <= 0.0);
    zero_or_missing(duration)
        && zero_or_missing(position)
        && zero_or_missing(buffered)
        && paused != Some(false)
}

/// Map a WebView media error code (`HTMLMediaElement.error.code`, as
/// surfaced by the bridge's `state().error`) to its UI surface via
/// `playback_decision::classify_webview_error`: unsupported/decoder
/// failures latch the fallback offer, everything else (temporary
/// network, aborted, unknown codes) is a temporary failure.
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
        // Never claim unsupported for a temporary or unrecognised code.
        MediaErrorKind::TemporaryNetwork | MediaErrorKind::Aborted | MediaErrorKind::Unknown => {
            ErrorSurface::Temporary {
                note: "The stream is having trouble loading…".to_string(),
            }
        }
    }
}

/// `last_ipc_at` kind for an Escape command — the Escape/Back
/// gesture family (IPC dedup, see [`ipc_recent`]).
pub(crate) const IPC_KIND_BACK: u8 = 0;
/// `last_ipc_at` kind for a Fullscreen command (IPC dedup).
pub(crate) const IPC_KIND_FULLSCREEN: u8 = 1;
/// `last_ipc_at` kind for a speed-cycle gesture (issue #67 IPC dedup).
pub(crate) const IPC_KIND_SPEED_CYCLE: u8 = 2;
/// `last_ipc_at` kind for a next-episode gesture (issue #67 IPC dedup).
pub(crate) const IPC_KIND_NEXT_EPISODE: u8 = 3;
/// `last_ipc_at` kind for a previous-episode gesture (issue #67 IPC dedup).
pub(crate) const IPC_KIND_PREV_EPISODE: u8 = 4;

/// Window during which a polling-counter gesture is suppressed
/// when the IPC path already executed the same command. Polling
/// runs every ~700ms, so 1500ms covers a gesture whose IPC post
/// and next poll both land for the same press (poll up to one tick
/// late, plus dispatch latency) without suppressing a deliberate
/// repeat press moments later for long.
pub(crate) const IPC_DEDUP_WINDOW: Duration = Duration::from_millis(1500);

/// Host-level debounce for Escape/Back/Fullscreen commands in
/// `handle_player_command`. One physical Esc/F press can arrive
/// twice (IPC fast path and polling-counter fallback, in either
/// order — the polling-side dedup only covers polling-after-IPC).
/// Executing both turned a single Esc into "exit fullscreen AND
/// close player". Escape and Back share one debounce slot, so a
/// duplicate delivery across that family is also collapsed. A
/// repeat within this window is dropped; a deliberate second press
/// after a beat still works.
pub(crate) const COMMAND_DEBOUNCE: Duration = Duration::from_millis(600);

/// Whether a debounced command may execute: always when it never
/// ran, or when the last execution is at least
/// [`COMMAND_DEBOUNCE`] ago. A future-dated record (clock games)
/// counts as recent.
pub(crate) fn debounce_allows(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|at| {
        now.checked_duration_since(at)
            .is_some_and(|elapsed| elapsed >= COMMAND_DEBOUNCE)
    })
}

/// Whether a polling gesture counter (`esc`/`fs`, monotonic per
/// page load) advanced since the last snapshot: fire only on a
/// strict increase. Equal counts (no new gesture) and decreases
/// (page reload reset the counters without our reset landing
/// first) never fire.
#[must_use]
pub(crate) const fn command_should_fire(last_seq: u64, now_seq: u64) -> bool {
    now_seq > last_seq
}

/// Whether `last` is an IPC execution of the same `kind` within
/// [`IPC_DEDUP_WINDOW`] of `now` — i.e. a polling-counter fire for
/// that gesture would double-execute a command the page already
/// posted over IPC. Different kinds, stale timestamps, and
/// timestamps in the future relative to `now` never match.
#[must_use]
pub(crate) fn ipc_recent(last: Option<(u8, Instant)>, kind: u8, now: Instant) -> bool {
    last.is_some_and(|(last_kind, at)| {
        last_kind == kind
            && now
                .checked_duration_since(at)
                .is_some_and(|elapsed| elapsed <= IPC_DEDUP_WINDOW)
    })
}

/// One parsed `window.__vistora.state()` snapshot from the bridge.
pub(crate) struct PlayerSnapshot {
    /// `t` — current time in seconds, if reported.
    pub(crate) position: Option<f64>,
    /// `d` — duration in seconds, if reported.
    pub(crate) duration: Option<f64>,
    /// `paused` — whether the element reports paused, if reported.
    pub(crate) paused: Option<bool>,
    /// `buffered` — buffered-ahead end in seconds, if reported.
    pub(crate) buffered: Option<f64>,
    /// `error` — media error code (`0` when there is none).
    pub(crate) error_code: i64,
    /// `errorMessage` — media error message (empty when there is none).
    pub(crate) error_message: String,
    /// `vw` — decoded video width in pixels (`0` when no video frame
    /// has been decoded / no video track).
    pub(crate) video_width: f64,
    /// `vt` — video track count (`-1` when the engine does not
    /// report it).
    pub(crate) video_tracks: i64,
    /// `idle` — milliseconds since the last in-page pointer/key
    /// activity, when reported.
    pub(crate) idle_ms: Option<f64>,
    /// `esc` — count of Esc gestures in the page since load
    /// (`0` when unreported). Polling fallback for `IPC_BACK`
    /// posts that never reach the host.
    pub(crate) esc_seq: u64,
    /// `fs` — count of fullscreen gestures in the page since load
    /// (double-click or `F` key; `0` when unreported). Polling
    /// fallback for `IPC_FULLSCREEN` posts that never reach the
    /// host.
    pub(crate) fs_seq: u64,
    /// `spd` — count of speed-cycle gestures in the page since load
    /// (issue #67; `0` when unreported). Polling fallback for
    /// `IPC_SPEED_CYCLE` posts that never reach the host.
    pub(crate) spd_seq: u64,
    /// `nxt` — count of next-episode (`n`) gestures in the page
    /// since load (issue #67; `0` when unreported). Polling
    /// fallback for `IPC_NEXT_EPISODE`.
    pub(crate) nxt_seq: u64,
    /// `prv` — count of previous-episode (`p`) gestures in the page
    /// since load (issue #67; `0` when unreported). Polling
    /// fallback for `IPC_PREV_EPISODE`.
    pub(crate) prv_seq: u64,
    /// `lastKey` — the most recent keydown the page received (empty
    /// until the first). Diagnostic for whether page-side keyboard
    /// handling runs at all when focus is in the WebView.
    pub(crate) last_key: String,
    /// `vol` — element volume (`0..=1`), if reported. `Option` like
    /// `position`/`paused`: a missing field (older cached page, or
    /// the `{}` not-ready poll) leaves the UI volume untouched
    /// instead of resetting it to a default every poll.
    pub(crate) volume: Option<f32>,
    /// `muted` — element muted flag, if reported (page-side `m` key
    /// flips this JS-only; without it the UI volume icon desyncs).
    pub(crate) muted: Option<bool>,
    /// `ended` — element ended flag, if reported. `Some(true)`
    /// latches session completion (see
    /// [`reconcile_player_snapshot_fields`]); `Some(false)` (replay /
    /// seek back) clears it; missing leaves it unchanged.
    pub(crate) ended: Option<bool>,
    /// `rate` — element `playbackRate`, if reported.
    pub(crate) rate: Option<f32>,
    /// `ac` — audio-track count (`-1` when the engine does not
    /// expose `audioTracks`), if reported; `None` when missing.
    pub(crate) audio_count: Option<i32>,
    /// `aa` — active audio-track index (`-1` when none/unknown,
    /// parsed to `None`), if reported; `None` when missing.
    pub(crate) audio_active: Option<usize>,
}

/// Parse one decoded `window.__vistora.state()` JSON object into a
/// [`PlayerSnapshot`]. Missing fields fall back to the pre-feature
/// defaults (notably the gesture counters read as `0`, which never
/// fires the polling fallback; the `vol`/`muted`/`ended`/`rate`
/// fields read as `None`, which preserves current UI state).
#[allow(
    clippy::cast_possible_truncation,
    reason = "volume/rate precision beyond f32 is irrelevant for UI state"
)]
pub(crate) fn parse_player_snapshot(state: &serde_json::Value) -> PlayerSnapshot {
    PlayerSnapshot {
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
    }
}

/// Reconcile the page-authoritative snapshot fields (`vol`,
/// `muted`, `ended`, `rate`) into the UI state, mirroring how
/// position/duration/paused are reconciled in
/// [`super::player_shell_state::PlayerShellState::apply_player_snapshot`]: when a field is present
/// the page wins (overwriting optimistic Rust writes from transport
/// buttons); when it is missing (`None` — older cached page or the
/// `{}` not-ready poll) the current UI value is left untouched.
///
/// * `volume`: finite values clamp to `0.0..=1.0` into
///   `PlayerUiState::volume`; non-finite values are ignored.
/// * `muted`: overwrites `PlayerUiState::muted`, so a page-side
///   `m`-key mute reaches the volume icon/label.
/// * `rate`: stored into `rate` and clamped into
///   `PlayerUiState::speed` when finite and positive; anything else
///   keeps the last value.
/// * `ac`/`aa` (issue #36): overwrite `audio_track_count` /
///   `audio_active` when present; missing preserves both.
/// * `ended`: `Some(true)` latches `completed` (the session-ended
///   flag a later autoplay-next/watched-completion consumer reads)
///   and presents completion via existing `PlayerUiState` fields —
///   `playing = false`, `buffering = false` (transport chrome also
///   shows while paused). It is *not* a failure: `can_embed` and the
///   error/fallback notes are untouched. `Some(false)` (replay or
///   seek back from the end) clears the latch.
pub(crate) fn reconcile_player_snapshot_fields(
    state: &mut PlayerUiState,
    snapshot: &PlayerSnapshot,
    completed: &mut bool,
    rate: &mut f32,
    sync_prefs: bool,
) {
    // `sync_prefs` is false for the one snapshot captured before the
    // seeded initial prefs were applied to a fresh page (issue #36):
    // its element defaults (vol/rate 1.0) must not overwrite the
    // seeded UI state; the next snapshot reconciles normally.
    if sync_prefs {
        if let Some(volume) = snapshot.volume {
            if volume.is_finite() {
                state.volume = volume.clamp(0.0, 1.0);
            }
        }
        if let Some(muted) = snapshot.muted {
            state.muted = muted;
        }
        if let Some(new_rate) = snapshot.rate {
            if new_rate.is_finite() && new_rate > 0.0 {
                *rate = new_rate;
                state.speed = clamp_speed(new_rate);
            }
        }
        if let Some(count) = snapshot.audio_count {
            state.audio_track_count = count;
        }
        if let Some(active) = snapshot.audio_active {
            state.audio_active = Some(active);
        }
    }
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
mod tests {
    use super::*;
    fn snapshot(
        position: Option<f64>,
        error_code: i64,
        video_width: f64,
        video_tracks: i64,
    ) -> PlayerSnapshot {
        PlayerSnapshot {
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
        }
    }
    #[test]
    fn parse_player_snapshot_reads_volume_muted_ended_rate() {
        let snap = parse_player_snapshot(&serde_json::json!({
            "t": 12.0, "d": 100.0, "paused": false,
            "vol": 0.4, "muted": true, "ended": false, "rate": 1.5,
        }));
        assert_eq!(snap.volume, Some(0.4));
        assert_eq!(snap.muted, Some(true));
        assert_eq!(snap.ended, Some(false));
        assert_eq!(snap.rate, Some(1.5));

        let ended = parse_player_snapshot(&serde_json::json!({ "ended": true }));
        assert_eq!(ended.ended, Some(true));
    }
    #[test]
    fn parse_player_snapshot_missing_new_fields_fall_back_to_none() {
        // Older/cached bridge pages (and the `{}` not-ready poll) omit
        // the new fields: parse must not break, and `None` preserves
        // whatever UI state the host already has.
        let snap = parse_player_snapshot(&serde_json::json!({}));
        assert_eq!(snap.volume, None);
        assert_eq!(snap.muted, None);
        assert_eq!(snap.ended, None);
        assert_eq!(snap.rate, None);
        let nulls = parse_player_snapshot(&serde_json::Value::Null);
        assert_eq!(nulls.volume, None);
        assert_eq!(nulls.muted, None);
        assert_eq!(nulls.ended, None);
        assert_eq!(nulls.rate, None);
    }
    #[test]
    fn snapshot_reconciles_page_mute_volume_and_rate_into_ui() {
        // Default UI state: full volume, unmuted.
        let mut ui = PlayerUiState::default();
        let mut completed = false;
        let mut rate = 1.0_f32;
        let snap = PlayerSnapshot {
            volume: Some(0.4),
            muted: Some(true),
            ended: Some(false),
            rate: Some(1.5),
            ..snapshot(None, 0, 0.0, -1)
        };
        reconcile_player_snapshot_fields(&mut ui, &snap, &mut completed, &mut rate, true);
        // Page is authority: its `m`-key mute reaches the Rust UI.
        assert!((ui.volume - 0.4).abs() < f32::EPSILON);
        assert!(ui.muted);
        assert!((rate - 1.5).abs() < f32::EPSILON);
        assert!(!completed);

        // Out-of-range/garbage page values are clamped or ignored.
        let snap = PlayerSnapshot {
            volume: Some(9.0),
            muted: Some(false),
            ended: None,
            rate: Some(f32::NAN),
            ..snapshot(None, 0, 0.0, -1)
        };
        reconcile_player_snapshot_fields(&mut ui, &snap, &mut completed, &mut rate, true);
        assert_eq!(ui.volume, 1.0);
        assert!(!ui.muted);
        assert!((rate - 1.5).abs() < f32::EPSILON, "NaN rate ignored");
    }
    #[test]
    fn snapshot_ended_latches_completion_and_clears_on_replay() {
        let mut ui = PlayerUiState {
            playing: true,
            buffering: true,
            ..PlayerUiState::default()
        };
        let mut completed = false;
        let mut rate = 1.0_f32;
        let ended = PlayerSnapshot {
            ended: Some(true),
            ..snapshot(None, 0, 0.0, -1)
        };
        reconcile_player_snapshot_fields(&mut ui, &ended, &mut completed, &mut rate, true);
        assert!(completed, "ended latches the session-completed flag");
        assert!(!ui.playing, "completed presentation: not playing");
        assert!(!ui.buffering, "completed presentation: not buffering");
        assert!(ui.can_embed, "ended is completion, not a failure latch");

        // Replaying/seeking back reports ended=false: latch clears.
        let replay = PlayerSnapshot {
            ended: Some(false),
            ..snapshot(None, 0, 0.0, -1)
        };
        reconcile_player_snapshot_fields(&mut ui, &replay, &mut completed, &mut rate, true);
        assert!(!completed);
    }
    #[test]
    fn snapshot_missing_new_fields_leave_ui_state_untouched() {
        let mut ui = PlayerUiState {
            volume: 0.3,
            muted: true,
            playing: true,
            ..PlayerUiState::default()
        };
        let mut completed = true;
        let mut rate = 1.5_f32;
        let snap = snapshot(None, 0, 0.0, -1);
        reconcile_player_snapshot_fields(&mut ui, &snap, &mut completed, &mut rate, true);
        assert!((ui.volume - 0.3).abs() < f32::EPSILON);
        assert!(ui.muted);
        assert!(ui.playing);
        assert!(completed, "missing ended must not clear the latch");
        assert!((rate - 1.5).abs() < f32::EPSILON);
    }
    #[test]
    fn no_video_snapshot_detects_audio_only_playback() {
        // Advancing position, no tracks, no decoded frames: latched.
        assert!(snapshot_has_no_video(&snapshot(Some(3.0), 0, 0.0, 0)));
        // Warm-up, real video, unreported tracks, and media errors
        // must never latch from this signal.
        assert!(!snapshot_has_no_video(&snapshot(Some(1.0), 0, 0.0, 0)));
        assert!(!snapshot_has_no_video(&snapshot(Some(3.0), 0, 1920.0, 1)));
        assert!(!snapshot_has_no_video(&snapshot(Some(3.0), 0, 0.0, -1)));
        assert!(!snapshot_has_no_video(&snapshot(Some(3.0), 4, 0.0, 0)));
        assert!(!snapshot_has_no_video(&snapshot(None, 0, 0.0, 0)));
    }
    #[test]
    fn command_debounce_collapses_duplicate_deliveries() {
        let t0 = Instant::now();
        // Never ran: allowed. Duplicate inside the window: dropped.
        assert!(debounce_allows(None, t0));
        assert!(!debounce_allows(Some(t0), t0));
        assert!(!debounce_allows(Some(t0), t0 + Duration::from_millis(599)));
        // After the window, a deliberate repeat press goes through.
        assert!(debounce_allows(Some(t0), t0 + COMMAND_DEBOUNCE));
        assert!(debounce_allows(
            Some(t0),
            t0 + COMMAND_DEBOUNCE + Duration::from_secs(5)
        ));
        // A future-dated record counts as recent (blocked).
        assert!(!debounce_allows(Some(t0 + Duration::from_secs(1)), t0));
    }
    #[test]
    fn activity_instant_from_idle_rejects_garbage() {
        let now = Instant::now();
        let at = activity_instant_from_idle(now, 1500.0).expect("valid idle");
        assert!(at < now);
        assert!(now.duration_since(at) >= Duration::from_millis(1500));
        assert_eq!(activity_instant_from_idle(now, -1.0), None);
        assert_eq!(activity_instant_from_idle(now, f64::NAN), None);
        assert_eq!(activity_instant_from_idle(now, f64::INFINITY), None);
    }
    #[test]
    fn fold_page_activity_keeps_freshest_instant() {
        let old = Instant::now()
            .checked_sub(Duration::from_secs(10))
            .expect("10s ago is representable");
        let mut last = old;
        // Missing/garbage idle reports leave the instant untouched.
        fold_page_activity(&mut last, None);
        assert_eq!(last, old);
        fold_page_activity(&mut last, Some(-1.0));
        assert_eq!(last, old);
        // A fresh page-activity report (small idle) advances it.
        fold_page_activity(&mut last, Some(100.0));
        assert!(last > old);
        assert!(last <= Instant::now());
        // A stale report (large idle) never moves it backwards.
        let fresh = last;
        fold_page_activity(&mut last, Some(3_600_000.0));
        assert_eq!(last, fresh);
    }
    #[test]
    fn gesture_seq_fires_only_on_increase() {
        // Baseline and steady state: no gesture, no fire.
        assert!(!command_should_fire(0, 0));
        assert!(!command_should_fire(3, 3));
        // Each new gesture increments the counter exactly once.
        assert!(command_should_fire(0, 1));
        assert!(command_should_fire(3, 4));
        // A jump (gestures between polls) still fires once.
        assert!(command_should_fire(3, 7));
        // Counter reset (page reload) decreases: re-baseline, no fire.
        assert!(!command_should_fire(5, 0));
        assert!(!command_should_fire(5, 3));
    }
    #[test]
    fn ipc_recent_matches_same_kind_within_dedup_window() {
        let t0 = Instant::now();
        // No IPC execution recorded yet.
        assert!(!ipc_recent(None, IPC_KIND_BACK, t0));
        // Same kind, now and just inside the window edge.
        assert!(ipc_recent(Some((IPC_KIND_BACK, t0)), IPC_KIND_BACK, t0));
        assert!(ipc_recent(
            Some((IPC_KIND_BACK, t0)),
            IPC_KIND_BACK,
            t0 + IPC_DEDUP_WINDOW,
        ));
        assert!(ipc_recent(
            Some((IPC_KIND_FULLSCREEN, t0)),
            IPC_KIND_FULLSCREEN,
            t0 + Duration::from_millis(700),
        ));
        // Past the window the record is stale: fire again.
        assert!(!ipc_recent(
            Some((IPC_KIND_BACK, t0)),
            IPC_KIND_BACK,
            t0 + IPC_DEDUP_WINDOW + Duration::from_millis(1),
        ));
        assert!(!ipc_recent(
            Some((IPC_KIND_BACK, t0)),
            IPC_KIND_BACK,
            t0 + Duration::from_secs(60),
        ));
        // A different kind never suppresses, however fresh.
        assert!(!ipc_recent(
            Some((IPC_KIND_FULLSCREEN, t0)),
            IPC_KIND_BACK,
            t0 + Duration::from_millis(10),
        ));
        assert!(!ipc_recent(
            Some((IPC_KIND_BACK, t0)),
            IPC_KIND_FULLSCREEN,
            t0 + Duration::from_millis(10),
        ));
        // A timestamp ahead of `now` is not "recent".
        assert!(!ipc_recent(
            Some((IPC_KIND_BACK, t0 + Duration::from_secs(1))),
            IPC_KIND_BACK,
            t0,
        ));
    }
    #[test]
    fn extra_shortcut_ipc_kinds_dedup_like_back_and_fullscreen() {
        use super::{IPC_KIND_NEXT_EPISODE, IPC_KIND_PREV_EPISODE, IPC_KIND_SPEED_CYCLE};
        let t0 = Instant::now();
        let soon = t0 + Duration::from_millis(700);
        for kind in [
            IPC_KIND_SPEED_CYCLE,
            IPC_KIND_NEXT_EPISODE,
            IPC_KIND_PREV_EPISODE,
        ] {
            assert!(
                ipc_recent(Some((kind, t0)), kind, soon),
                "kind {kind} recent"
            );
            assert!(
                !ipc_recent(
                    Some((kind, t0)),
                    kind,
                    t0 + IPC_DEDUP_WINDOW + Duration::from_millis(1)
                ),
                "kind {kind} stale"
            );
            assert!(
                !ipc_recent(Some((IPC_KIND_BACK, t0)), kind, soon),
                "other kind must not suppress {kind}"
            );
        }
    }
    #[test]
    fn snapshot_emptiness() {
        // Nothing received yet (and bridge-not-ready missing fields).
        assert!(snapshot_is_empty(None, None, None, None));
        assert!(snapshot_is_empty(
            Some(0.0),
            Some(0.0),
            Some(true),
            Some(0.0)
        ));
        // Any sign of media makes it non-empty.
        assert!(!snapshot_is_empty(
            Some(0.0),
            Some(42.0),
            Some(true),
            Some(0.0)
        ));
        assert!(!snapshot_is_empty(
            Some(0.0),
            Some(0.0),
            Some(true),
            Some(3.0)
        ));
        assert!(!snapshot_is_empty(
            Some(0.0),
            Some(0.0),
            Some(false),
            Some(0.0)
        ));
        assert!(!snapshot_is_empty(
            Some(1.5),
            Some(0.0),
            Some(true),
            Some(0.0)
        ));
    }
    #[test]
    fn media_error_codes_surface() {
        // HTMLMediaElement codes: 1 aborted, 2 network, 3 decode,
        // 4 src-not-supported.
        assert_eq!(error_surface_for(0, ""), ErrorSurface::None);
        for code in [3, 4] {
            assert!(
                matches!(
                    error_surface_for(code, ""),
                    ErrorSurface::Unsupported { .. }
                ),
                "code {code} should latch unsupported"
            );
        }
        for code in [1, 2, 99] {
            assert!(
                matches!(error_surface_for(code, ""), ErrorSurface::Temporary { .. }),
                "code {code} should be temporary, never unsupported"
            );
        }
        // Unsupported note names the browser's message when present.
        match error_surface_for(4, "MEDIA_ERR_SRC_NOT_SUPPORTED") {
            ErrorSurface::Unsupported { note, reason } => {
                assert!(note.contains("MEDIA_ERR_SRC_NOT_SUPPORTED"), "{note}");
                assert!(note.contains("can't play this file"), "{note}");
                assert!(
                    reason.contains("can't be played by the integrated player"),
                    "{reason}"
                );
            }
            other => panic!("expected Unsupported, got {other:?}"),
        }
        match error_surface_for(4, "  ") {
            ErrorSurface::Unsupported { note, .. } => {
                assert_eq!(note, "The integrated player can't play this file.");
            }
            other => panic!("expected Unsupported, got {other:?}"),
        }
    }
    #[test]
    fn snapshot_parses_audio_fields_defensively() {
        let snap = parse_player_snapshot(&serde_json::json!({
            "ac": 2, "aa": 1, "rate": 1.5,
        }));
        assert_eq!(snap.audio_count, Some(2));
        assert_eq!(snap.audio_active, Some(1));
        // -1 sentinels: unknown count, no active track.
        let unknown = parse_player_snapshot(&serde_json::json!({ "ac": -1, "aa": -1 }));
        assert_eq!(unknown.audio_count, Some(-1));
        assert_eq!(unknown.audio_active, None);
        // Missing fields -> None (preserve UI), never a reset.
        let missing = parse_player_snapshot(&serde_json::json!({}));
        assert_eq!(missing.audio_count, None);
        assert_eq!(missing.audio_active, None);
        // Wrong-typed / absurd values -> None.
        let garbage = parse_player_snapshot(&serde_json::json!({
            "ac": "many", "aa": -7,
        }));
        assert_eq!(garbage.audio_count, None);
        assert_eq!(garbage.audio_active, None);
    }
    #[test]
    fn reconcile_applies_audio_and_rate_to_ui_state() {
        let mut state = PlayerUiState::new("Dark");
        let mut completed = false;
        let mut rate = 1.0f32;
        let snap = parse_player_snapshot(&serde_json::json!({
            "ac": 3, "aa": 2, "rate": 1.25,
        }));
        reconcile_player_snapshot_fields(&mut state, &snap, &mut completed, &mut rate, true);
        assert_eq!(state.audio_track_count, 3);
        assert_eq!(state.audio_active, Some(2));
        assert_eq!(state.speed, 1.25);
        assert_eq!(rate, 1.25);
        // Missing audio fields preserve the current UI values.
        let missing = parse_player_snapshot(&serde_json::json!({}));
        reconcile_player_snapshot_fields(&mut state, &missing, &mut completed, &mut rate, true);
        assert_eq!(state.audio_track_count, 3);
        assert_eq!(state.audio_active, Some(2));
        // Unknown count (-1) hides the audio button via count.
        let unknown = parse_player_snapshot(&serde_json::json!({ "ac": -1, "aa": -1 }));
        reconcile_player_snapshot_fields(&mut state, &unknown, &mut completed, &mut rate, true);
        assert_eq!(state.audio_track_count, -1);
    }
}
