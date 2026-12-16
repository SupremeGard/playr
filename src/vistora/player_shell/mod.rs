//! Playback-session shell state (issue #84 slices 6/16/19/20/22/28/29/30:
//! extracted from `VistoraView`; GPUI spawn/poll/IPC/command
//! dispatch stays on the shell in app.rs).
//!
//! Issue #99 split the former single `player_shell_state.rs` into this
//! folder module: `fullscreen`, `chrome`, `snapshot`, `fallback`,
//! `autoplay`, and `prefs` hold move-only slices; this module keeps
//! `PlayerShellState` itself and the session-lifecycle methods.

mod autoplay;
mod chrome;
mod fallback;
mod fullscreen;
mod prefs;
mod snapshot;

use std::sync::mpsc;
use std::time::{Duration, Instant};

use gpui_kit::Entity;

use super::app::{UpNextPending, close_player_should_record_history, should_record_outgoing_facts};
use super::navigation::Page;
use super::player_snapshot::{
    IPC_KIND_BACK, IPC_KIND_FULLSCREEN, IPC_KIND_NEXT_EPISODE, IPC_KIND_PREV_EPISODE,
    IPC_KIND_SPEED_CYCLE, debounce_allows, ipc_recent,
};
use super::services::MediaRef;
use super::services::diagnostics_service;
use super::services::history_service;
use super::services::playback_service;
use super::services::remux_service;
use super::state::player_ui_state::{PlayerCommand, PlayerUiState};

pub(crate) use autoplay::{
    AutoplayAttempt, UpNextArm, autoplay_episode_coords, autoplay_episode_media_ref,
    autoplay_generation_consumed, episode_nav_flags_from_list, loaded_series_for,
    should_autoplay_next_episode,
};
pub(crate) use chrome::ChromePhase;
pub(crate) use prefs::AudioSeed;
pub(crate) use snapshot::SnapshotTracker;

/// Whole seconds elapsed since an embedded session started (issue
/// #53), for the `watched_secs` recorded at `close_player`.
///
/// Timing unavailable (`None` start) records `0` — never a guess — and
/// a start after `now` (clock quirk) also clamps to `0` via
/// `checked_duration_since`.
pub(crate) fn watched_secs_since(started_at: Option<Instant>, now: Instant) -> u64 {
    started_at
        .and_then(|started| now.checked_duration_since(started))
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// The player-reported duration in whole seconds (issue #53), or
/// `None` when unknown: non-finite, non-positive, sub-second, or
/// out-of-range durations record no duration rather than a fabricated
/// one. The state default `0.0` ("unknown") therefore stays absent.
pub(crate) fn known_duration_secs(duration_secs: f64) -> Option<u64> {
    if !duration_secs.is_finite() || duration_secs <= 0.0 {
        return None;
    }
    let secs = Duration::try_from_secs_f64(duration_secs).ok()?.as_secs();
    (secs > 0).then_some(secs)
}

/// Playback-session state (issue #84 slice 6: extracted
/// verbatim from VistoraView; GPUI-spawning
/// playback/polling/IPC methods stay on the shell for now).
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent playback-session flags, not interrelated states"
)]
pub(crate) struct PlayerShellState {
    /// Session-ended latch: set by an `ended` bridge snapshot (see
    /// [`crate::vistora::player_snapshot::reconcile_player_snapshot_fields`]), cleared by an
    /// `ended=false` snapshot (replay/seek-back) and on every
    /// session start/`close_player`. View-side because
    /// `PlayerUiState` has no completed field; the autoplay-next
    /// consumer (`maybe_autoplay_next_episode`, issue #25) reads the
    /// false→true transition of this latch.
    /// Completion itself surfaces via `player_state.playing`/
    /// `buffering` (both false while latched).
    pub(crate) player_completed: bool,
    /// Instant the current embedded session started (issue #53): set
    /// in `open_embedded_player_url`'s tail on every session start,
    /// cleared by `close_player` and by the non-embedded presentations
    /// that reset `player_completed`. `close_player` derives the
    /// session's `watched_secs` from it; `None` means session timing
    /// is unavailable and records `0`, never a guess.
    pub(crate) player_session_started_at: Option<Instant>,
    /// Serve generation for which autoplay-next was already consumed
    /// (issue #25): set when a completion commits to resolving the
    /// next episode, before the latch is cleared / the next play
    /// starts, so re-polled `ended=true` snapshots cannot loop.
    /// Compared against `serve_generation` (see
    /// [`autoplay_generation_consumed`]); cleared by the polling
    /// caller whenever the completion latch is false (replay).
    pub(crate) autoplay_consumed_generation: Option<u64>,
    /// Verified next episode counting down on the Up-Next card
    /// (issue #67): armed by `maybe_autoplay_next_episode` instead
    /// of playing instantly when `autoplay_countdown_secs > 0`,
    /// fired by the poll tick at its deadline or by Play-now, and
    /// cleared by Cancel/Esc, any new play (`play_media`), and
    /// `close_player`. Its `player_state.up_next` twin is display
    /// only; this field is authoritative.
    pub(crate) up_next_pending: Option<UpNextPending>,
    /// Last page-reported `playbackRate` (issue #36: also mirrors
    /// `player_state.speed`, seeded from settings at session start
    /// and driven by the CycleSpeed button via bridge `setSpeed`).
    pub(crate) player_rate: f32,
    /// Initial-prefs apply stage for a fresh player page (issue #36):
    /// `0` = nothing pending, `1` = seeded prefs not yet sent to the
    /// new page, `2` = sent, awaiting the first post-apply snapshot
    /// (whose volume/rate must reconcile normally). Prevents the
    /// fresh element's `1.0` defaults from overwriting the seeded UI
    /// state for one poll before the apply lands.
    pub(crate) player_prefs_apply_stage: u8,
    /// Pending stored audio-track seed (issue #55): set at session
    /// start when a preference is stored, applied on the first poll
    /// whose snapshot reports a positive track count (see
    /// `seeded_audio_track`), then cleared. Unknown counts keep it
    /// pending without applying anything; cleared by `close_player`.
    pub(crate) player_audio_track_seed_pending: bool,
    /// Page Back/OpenExternal returns to after playback (#38):
    /// captured in `play_media` when playback starts from a
    /// non-Player page (autoplay/next-episode supersedes from the
    /// Player page keep the original origin); `None` resolves to
    /// Home. Taken (one-shot) by the Back/OpenExternal handlers.
    pub(crate) player_return_page: Option<Page>,
    /// True while an external-player launch is in flight (set by
    /// `play_external` before spawning, cleared by its `Finished`
    /// handler on success and error alike): re-entry — e.g. an
    /// `OpenExternal` double-click — is a no-op, so no duplicate
    /// player processes spawn.
    pub(crate) external_launch_in_progress: bool,
    /// One-shot resume handshake for the `OpenExternal` fallback: the
    /// arm captures `player_state.position_secs` here *before*
    /// `close_player` resets it, and `play_external` `take()`s it into
    /// `PlayRequest::start_position_secs`. When it is `None` (fresh
    /// plays), `play_external` falls back to the saved history resume
    /// position for the title instead.
    pub(crate) pending_fallback_position: Option<f64>,
    /// Resume position (seconds) for the current embedded-player
    /// session, looked up from history in `open_embedded_player_url`'s
    /// common tail. Applied (and cleared) by `start_player_polling` on
    /// the first poll that reports a positive duration: seeked to when
    /// comfortably before the end, dropped when near the end. Cleared
    /// also by `close_player`.
    pub(crate) pending_resume_secs: Option<f64>,
    pub(crate) player_media: Option<MediaRef>,
    pub(crate) player_webview: Option<Entity<gpui_webview::WebView>>,
    pub(crate) player_polling: bool,
    /// Receiver for page-side IPC commands from the embedded
    /// player's `wry` handler (see `open_embedded_player_url`).
    /// `Some` only between a fresh WebView build and
    /// `start_player_ipc_task`, which `take()`s it into the
    /// drain task — so a second starter call (WebView reuse) is a
    /// no-op. `None` again after `close_player`.
    pub(crate) player_ipc_rx: Option<std::sync::Arc<std::sync::Mutex<mpsc::Receiver<String>>>>,
    /// Last `esc` / `fs` gesture counters seen via polling
    /// snapshots (see [`crate::vistora::player_snapshot::PlayerSnapshot::esc_seq`]). Reset to `0` on
    /// every (re)load in `open_embedded_player_url`, matching the
    /// fresh page-side counters, so the first poll is a baseline and
    /// never fires spuriously.
    pub(crate) last_esc_seq: u64,
    pub(crate) last_fs_seq: u64,
    /// Issue #67 counterparts for the `spd` / `nxt` / `prv` bridge
    /// counters, same baseline/reset discipline as `esc`/`fs`.
    pub(crate) last_spd_seq: u64,
    pub(crate) last_nxt_seq: u64,
    pub(crate) last_prv_seq: u64,
    /// Last IPC-executed player command as `(kind, instant)` —
    /// kind `0` = Escape/Back gesture family, `1` = Fullscreen,
    /// `2` = speed cycle, `3` = next episode, `4` = previous
    /// episode (issue #67; see the `IPC_KIND_*` consts). Lets the
    /// polling fallback suppress re-firing a gesture the IPC path
    /// already executed ([`ipc_recent`]).
    pub(crate) last_ipc_at: Option<(u8, Instant)>,
    /// Last executed Escape/Back / Fullscreen command instants, for
    /// the host-level debounce in `handle_player_command`: one
    /// physical Esc/F press can be delivered twice (IPC fast path +
    /// polling counter fallback, in either arrival order), and
    /// executing both turned a single Esc into "exit fullscreen AND
    /// close player". Escape and Back share the `last_back_at`
    /// slot, so a duplicate delivery across that family is likewise
    /// collapsed. Any repeat within [`super::player_snapshot::COMMAND_DEBOUNCE`] is dropped.
    pub(crate) last_back_at: Option<Instant>,
    pub(crate) last_fullscreen_at: Option<Instant>,
    /// Issue #67 host debounce slots, same dual-delivery rationale
    /// as Esc/Fullscreen above: speed-cycle presses share one slot,
    /// next/previous episode share another (the episode-nav family,
    /// like Escape/Back). A deliberate repeat within
    /// [`super::player_snapshot::COMMAND_DEBOUNCE`] is dropped — the documented tradeoff
    /// for exactly-once delivery across the IPC + polling paths.
    pub(crate) last_cycle_speed_at: Option<Instant>,
    pub(crate) last_episode_nav_at: Option<Instant>,
    /// Whether the player page is in OS fullscreen (video-only
    /// layout: no title bar, topbar, status strip, or sidebar).
    /// Synced against `window.is_fullscreen()` in `render` so a
    /// window-manager exit can't leave it stale.
    pub(crate) player_fullscreen: bool,
    /// When `player_fullscreen` last changed by our own toggle.
    /// `Window::is_fullscreen` only updates once the window manager
    /// answers the toggle request, so the sync in
    /// `sync_fullscreen_layout` trusts our flag until this is older
    /// than the grace period (and only then reconciles a
    /// WM-initiated exit).
    pub(crate) fullscreen_set_at: Option<Instant>,
    /// Transport-chrome show/hide animation phase (fullscreen idle
    /// auto-hide animates height+opacity instead of jumping).
    pub(crate) chrome_phase: ChromePhase,
    /// Last pointer activity (GPUI mouse-move over chrome, or the
    /// WebView bridge's JS idle report via polling). Drives the
    /// fullscreen transport-bar auto-hide.
    pub(crate) last_pointer_activity: Instant,
    /// Last page-reported keydown (`lastKey` in the bridge state),
    /// for change logging in polling diagnostics.
    pub(crate) last_page_key: String,
    /// Last GPUI mouse position seen, to ignore no-op move events.
    pub(crate) last_mouse_pos: Option<gpui_kit::Point<gpui_kit::Pixels>>,
    pub(crate) served_player: Option<playback_service::ServeCloseHandle>,
    /// Live torrent stats cell of the current served session
    /// (issue #68): set/cleared everywhere `served_player` is, and
    /// read (snapshot only) at diagnostics-collect time.
    pub(crate) served_live_stats: Option<playback_service::LiveStatsCell>,
    /// Last fresh WebView build outcome this session (issue #68):
    /// `NotAttempted` until the first integrated play builds one.
    pub(crate) webview_build_outcome: diagnostics_service::WebViewBuildOutcome,
    /// Successful local-remux output currently being played by the
    /// embedded player, if any. Created inside a unique owner-only
    /// `playr-remux-*` temp directory by `remux_service::remux_local_file`;
    /// deleted (best-effort) when the session ends — `close_player`,
    /// a superseding play, or quit — via
    /// `remux_service::cleanup_remux_output`, so a remuxed copy
    /// does not consume disk for the rest of the machine's uptime.
    pub(crate) remuxed_player_path: Option<std::path::PathBuf>,
    /// Embedded-player HTML written for the current play, if any.
    /// Unique per play (`player_html_path`, issue #17); tracked like
    /// `remuxed_player_path` so the previous play's file is deleted
    /// when a new play supersedes it and the current one on
    /// close/quit — unique names would otherwise leak one file per
    /// play in `/tmp` for the machine's uptime.
    pub(crate) tracked_player_html_path: Option<std::path::PathBuf>,
    /// Language tag of the current session's subtitle track, when
    /// tagged (solely for the remembered-pref derivation at close).
    pub(crate) player_subtitle_lang: Option<String>,
    /// Whether the user explicitly touched any subtitle control
    /// (toggle/delay/size) this session. Only then does close
    /// record a subtitle pref — an auto-chosen track alone records
    /// nothing (see `subtitle_service::explicit_subtitle_pref`).
    pub(crate) player_subtitle_explicit: bool,
    /// Shared async-completion guard (see
    /// [`serve_generation_is_current`]): bumped when a new player
    /// session starts (serve/remux starters, the integrated-play
    /// entry funnel, a not-embeddable presentation), when the player
    /// closes, and on quit. Background completions capturing an old
    /// value are stale no-ops.
    pub(crate) serve_generation: u64,
    /// Pure transport/UI state for the current session (issue #84
    /// follow-up slice: owned by this controller instead of a
    /// separate `VistoraView` field; `player_ui_state` stays pure).
    pub(crate) ui: PlayerUiState,
}

/// Snapshot of one embedded session's recordable facts (#84 slice 30), extracted before the background record spawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SessionFacts {
    pub(crate) title: String,
    pub(crate) episode_label: Option<String>,
    pub(crate) tmdb_id: Option<String>,
    pub(crate) genres: Vec<String>,
    pub(crate) subtitle_pref: Option<crate::history::SubtitlePref>,
    pub(crate) position: u64,
    pub(crate) facts: history_service::PlayFacts,
}

impl PlayerShellState {
    /// Reset the playback-session fields for a closed player
    /// (#84 slice 16: the shell records the session's facts first,
    /// then resets; the returned handle is closed by the shell).
    /// Fields not reset here are exactly those `close_player` never
    /// reset — see the shell's `close_player`.
    pub(crate) fn reset_session(
        &mut self,
        rate: f32,
    ) -> Option<playback_service::ServeCloseHandle> {
        self.serve_generation = self.serve_generation.saturating_add(1);
        let served = self.served_player.take();
        self.served_live_stats = None;
        self.player_webview = None;
        self.player_subtitle_lang = None;
        self.player_subtitle_explicit = false;
        self.pending_resume_secs = None;
        self.player_ipc_rx = None;
        self.player_media = None;
        self.player_polling = false;
        self.player_completed = false;
        self.up_next_pending = None;
        self.player_session_started_at = None;
        self.player_prefs_apply_stage = 0;
        self.player_audio_track_seed_pending = false;
        self.player_rate = rate;
        self.ui = PlayerUiState::default();
        served
    }

    /// Delete the tracked remux output of the current session, if
    /// any (best-effort; only paths inside a tracked per-remux session
    /// directory are ever removed — see
    /// `remux_service::cleanup_remux_output`).
    /// Idempotent: the tracked path is taken, so repeat calls no-op.
    pub(crate) fn cleanup_tracked_remux(&mut self) {
        if let Some(path) = self.remuxed_player_path.take() {
            remux_service::cleanup_remux_output(&path);
        }
    }

    /// Delete the tracked per-play player HTML, if any (best-effort).
    /// Only paths this view itself created via [`super::app_helpers::player_html_path`]
    /// are ever tracked, and `take` makes repeat calls no-ops. Called
    /// from `close_player`/`on_quit`; a superseding play deletes the
    /// previous file in `open_embedded_player_url`.
    pub(crate) fn cleanup_tracked_player_html(&mut self) {
        if let Some(path) = self.tracked_player_html_path.take()
            && path.parent() == Some(std::env::temp_dir().as_path())
        {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Host debounce slot for `command` (#84 slice 23): one
    /// physical press can arrive twice (IPC fast path + polling
    /// fallback, either order), so related commands share a slot —
    /// Escape/Back and Next/PrevEpisode are families — and a repeat
    /// within [`super::player_snapshot::COMMAND_DEBOUNCE`] is dropped.
    pub(crate) const fn debounce_slot(
        &mut self,
        command: &PlayerCommand,
    ) -> Option<&mut Option<Instant>> {
        match command {
            PlayerCommand::Back | PlayerCommand::Escape => Some(&mut self.last_back_at),
            PlayerCommand::Fullscreen => Some(&mut self.last_fullscreen_at),
            PlayerCommand::CycleSpeed => Some(&mut self.last_cycle_speed_at),
            PlayerCommand::NextEpisode | PlayerCommand::PrevEpisode => {
                Some(&mut self.last_episode_nav_at)
            }
            _ => None,
        }
    }

    /// Whether `command` may execute at `now` (#84 slice 23):
    /// commands without a debounce slot are always admitted;
    /// slotted commands are admitted only when [`debounce_allows`]
    /// and stamp their slot with `now`.
    pub(crate) fn admit_command(&mut self, command: &PlayerCommand, now: Instant) -> bool {
        let Some(slot) = self.debounce_slot(command) else {
            return true;
        };
        if !debounce_allows(*slot, now) {
            return false;
        }
        *slot = Some(now);
        true
    }

    /// Record an IPC-executed `command` at `now` (#84 slice 23),
    /// stamping `last_ipc_at` with its dedup kind. The shell calls
    /// this *before* handling the command so the polling fallback
    /// suppresses its duplicate delivery of the same gesture.
    pub(crate) const fn note_ipc_command(&mut self, command: &PlayerCommand, now: Instant) {
        let kind = match command {
            PlayerCommand::Escape => Some(IPC_KIND_BACK),
            PlayerCommand::Fullscreen => Some(IPC_KIND_FULLSCREEN),
            PlayerCommand::CycleSpeed => Some(IPC_KIND_SPEED_CYCLE),
            PlayerCommand::NextEpisode => Some(IPC_KIND_NEXT_EPISODE),
            PlayerCommand::PrevEpisode => Some(IPC_KIND_PREV_EPISODE),
            _ => None,
        };
        if let Some(kind) = kind {
            self.last_ipc_at = Some((kind, now));
        }
    }

    /// Whether an IPC execution of `kind` is still within
    /// [`super::player_snapshot::IPC_DEDUP_WINDOW`] of `now` (#84 slice 23); see the free
    /// `ipc_recent` fn.
    pub(crate) fn ipc_recent(&self, kind: u8, now: Instant) -> bool {
        ipc_recent(self.last_ipc_at, kind, now)
    }

    /// Install a freshly serving session's close handle and live
    /// stats cell (#84 slice 23), replacing whatever supersede left.
    pub(crate) fn install_served_session(
        &mut self,
        close: playback_service::ServeCloseHandle,
        live_stats: Option<playback_service::LiveStatsCell>,
    ) {
        self.served_player = Some(close);
        self.served_live_stats = live_stats;
    }

    /// Install a freshly built WebView (#84 slice 42): record its
    /// build `outcome`, take its fresh IPC receiver, and store the
    /// entity. The reuse branch (`load_url` on the existing entity)
    /// assigns none of this triple, and a build failure records
    /// only the outcome, so neither of those paths calls this.
    pub(crate) fn install_webview(
        &mut self,
        webview: Entity<gpui_webview::WebView>,
        ipc_rx: Option<std::sync::Arc<std::sync::Mutex<mpsc::Receiver<String>>>>,
        outcome: diagnostics_service::WebViewBuildOutcome,
    ) {
        self.webview_build_outcome = outcome;
        self.player_ipc_rx = ipc_rx;
        self.player_webview = Some(webview);
    }

    /// Claim an external launch (#84 slice 29): `false` when one is
    /// already in flight (e.g. an `OpenExternal` double-click), so
    /// no duplicate player processes spawn.
    pub(crate) const fn begin_external_launch(&mut self) -> bool {
        if self.external_launch_in_progress {
            return false;
        }
        self.external_launch_in_progress = true;
        true
    }

    /// Release the external-launch claim (#84 slice 29), called on
    /// every completion path so the guard can never stick.
    pub(crate) const fn finish_external_launch(&mut self) {
        self.external_launch_in_progress = false;
    }

    /// Present the not-embeddable player-page session state (#84
    /// slice 21: moved verbatim from
    /// `VistoraView::show_not_embeddable`).
    ///
    /// Presenting this page is a new player-page session: bump the
    /// shared generation so a still-pending background completion
    /// for the previous session (serve, remux, or the local Direct
    /// probe) cannot later overwrite it. Callers that captured the
    /// generation have already checked it before calling (the
    /// serve/remux failure paths), and the probe reconciliation
    /// calls this only after its own check, so the bump never
    /// invalidates the caller's own verdict. `rate` is the seeded
    /// playback speed the shell derived from settings.
    pub(crate) fn present_not_embeddable(&mut self, media: &MediaRef, rate: f32) {
        self.serve_generation = self.serve_generation.saturating_add(1);
        self.player_webview = None;
        self.player_polling = false;
        self.player_media = Some(media.clone());
        self.player_completed = false;
        self.up_next_pending = None;
        self.player_session_started_at = None;
        self.player_rate = rate;
        self.player_subtitle_lang = None;
        self.player_subtitle_explicit = false;
    }

    /// Supersede the previous served session (#84 slice 22):
    /// take its close handle for the shell to close, drop its
    /// live-stats cell, and bump the serve generation
    /// (saturating), returning the handle and the new generation.
    ///
    /// The shell closes the returned handle, cleans the tracked
    /// remux, and records the outgoing session's facts — which
    /// read the still-old `player_media` — before seeding the new
    /// session, so the generation bump stays before that
    /// recording and the captured generation is read after the
    /// bump, exactly as the inline remux head did.
    pub(crate) fn supersede_previous(
        &mut self,
    ) -> (Option<playback_service::ServeCloseHandle>, u64) {
        let served = self.served_player.take();
        self.served_live_stats = None;
        self.serve_generation = self.serve_generation.saturating_add(1);
        (served, self.serve_generation)
    }

    /// Finish starting an embedded session (#84 slice 22: the
    /// tail of `open_embedded_player_url` after the `player_state`
    /// assignment, moved verbatim).
    ///
    /// Arms the audio-track seed and the fresh subtitle-session
    /// state, re-baselines every gesture counter and IPC/debounce
    /// record for the fresh page, clears the completion latch and
    /// any armed Up-Next, stamps the session start, applies the
    /// seeded rate, arms the prefs apply (stage `1`), and stores
    /// the pending resume position the shell looked up.
    pub(crate) fn finish_embedded_start(
        &mut self,
        audio_seed_pending: bool,
        subtitle_lang: Option<String>,
        rate: f32,
        pending_resume: Option<f64>,
    ) {
        // Audio seed (issue #55): applied lazily on the first poll
        // reporting a positive track count (see the polling handler);
        // unknown counts never apply it.
        self.player_audio_track_seed_pending = audio_seed_pending;
        // Fresh subtitle session state (see the view fields): the
        // auto-chosen track alone must not record a pref at close.
        self.player_subtitle_lang = subtitle_lang;
        self.player_subtitle_explicit = false;
        // Fresh page (fresh-build or `load_url` reuse alike: both
        // funnel through this tail): its gesture counters restart
        // at 0, so re-baseline here and drop any IPC dedup record
        // from the previous page. The first poll then compares
        // against 0 and cannot phantom-fire.
        self.last_esc_seq = 0;
        self.last_fs_seq = 0;
        self.last_spd_seq = 0;
        self.last_nxt_seq = 0;
        self.last_prv_seq = 0;
        self.player_completed = false;
        self.up_next_pending = None;
        // Session start for the `watched_secs` recorded at close
        // (#53): stamped here, in the common tail every embedded
        // session start funnels through, before polling begins.
        self.player_session_started_at = Some(Instant::now());
        self.player_rate = rate;
        self.last_ipc_at = None;
        self.last_back_at = None;
        self.last_fullscreen_at = None;
        self.last_cycle_speed_at = None;
        self.last_episode_nav_at = None;
        // Apply the seeded volume/muted/speed to the fresh page on
        // the first poll (see `handle_polled_player_snapshot`).
        self.player_prefs_apply_stage = 1;
        self.pending_resume_secs = pending_resume;
    }

    /// Snapshot this session's recordable facts (#84 slice 30):
    /// `None` without media. Verbatim from `record_facts_inner`:
    /// duration only when the player reported a positive one,
    /// completion only when the ended latch fired (external
    /// sessions never reach the recording hook, so no completion is
    /// ever inferred from process exit), and watched time from the
    /// session start instant (`0` when unavailable).
    pub(crate) fn session_facts(&self, now: Instant) -> Option<SessionFacts> {
        let media = self.player_media.as_ref()?;
        // Explicit subtitle intent this session (toggle/delay/size
        // touches only; an auto-chosen track records nothing).
        let subtitle_pref = super::services::subtitle_service::explicit_subtitle_pref(
            self.player_subtitle_explicit,
            self.ui.subtitles_enabled,
            self.player_subtitle_lang.as_deref(),
        );
        let position = Duration::try_from_secs_f64(
            self.ui
                .position_secs
                .clamp(0.0, Duration::MAX.as_secs_f64()),
        )
        .map_or(0, |duration| duration.as_secs());
        Some(SessionFacts {
            title: media.title.clone(),
            episode_label: media.episode_label.clone(),
            tmdb_id: media.external_ids.tmdb.clone(),
            genres: media.genres.clone(),
            subtitle_pref,
            position,
            facts: history_service::PlayFacts {
                duration_secs: known_duration_secs(self.ui.duration_secs),
                completed: self.player_completed.then_some(true),
                watched_secs: watched_secs_since(self.player_session_started_at, now),
            },
        })
    }

    /// Whether this session's facts should be recorded (#84 slice 30):
    /// superseding plays additionally require a session start, via
    /// [`should_record_outgoing_facts`]; closes use
    /// [`close_player_should_record_history`].
    pub(crate) fn is_recordable(&self, superseding: bool) -> bool {
        if superseding {
            should_record_outgoing_facts(
                self.player_session_started_at.is_some(),
                self.served_player.is_some(),
                self.player_webview.is_some(),
                self.ui.position_secs,
            )
        } else {
            close_player_should_record_history(
                self.served_player.is_some(),
                self.player_webview.is_some(),
                self.ui.position_secs,
            )
        }
    }

    /// Capture the page Back should return to (#84 slice 30): a
    /// Player page never overwrites the original origin, so
    /// superseding plays keep where playback first started.
    pub(crate) const fn capture_return_page(&mut self, current: Page) {
        if !matches!(current, Page::Player) {
            self.player_return_page = Some(current);
        }
    }

    /// Take the captured return page (#84 slice 30), one-shot.
    pub(crate) const fn take_return_page(&mut self) -> Option<Page> {
        self.player_return_page.take()
    }
}

/// Whether background work captured at serve generation `captured`
/// still owns the current player session. This is the one shared
/// guard for every background completion that can change the player
/// page (serve results, local remux, local Direct codec probe): any
/// newer play, player close, not-embeddable presentation, or quit
/// bumps `serve_generation`, making older captured work stale.
pub(crate) const fn serve_generation_is_current(captured: u64, current: u64) -> bool {
    captured == current
}

#[cfg(test)]
use super::player_snapshot::PlayerSnapshot;

#[cfg(test)]
pub(crate) const fn snapshot_fixture(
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

#[cfg(test)]
pub(crate) fn player_shell_state_fixture() -> PlayerShellState {
    PlayerShellState {
        player_completed: false,
        player_session_started_at: None,
        autoplay_consumed_generation: None,
        up_next_pending: None,
        player_rate: 1.0,
        player_prefs_apply_stage: 0,
        player_audio_track_seed_pending: false,
        player_return_page: None,
        external_launch_in_progress: false,
        pending_fallback_position: None,
        pending_resume_secs: None,
        player_media: None,
        player_webview: None,
        player_polling: false,
        player_ipc_rx: None,
        last_esc_seq: 0,
        last_fs_seq: 0,
        last_spd_seq: 0,
        last_nxt_seq: 0,
        last_prv_seq: 0,
        last_ipc_at: None,
        last_back_at: None,
        last_fullscreen_at: None,
        last_cycle_speed_at: None,
        last_episode_nav_at: None,
        player_fullscreen: false,
        fullscreen_set_at: None,
        chrome_phase: ChromePhase::Visible,
        last_pointer_activity: Instant::now(),
        last_page_key: String::new(),
        last_mouse_pos: None,
        served_player: None,
        served_live_stats: None,
        webview_build_outcome: diagnostics_service::WebViewBuildOutcome::NotAttempted,
        remuxed_player_path: None,
        tracked_player_html_path: None,
        player_subtitle_lang: None,
        player_subtitle_explicit: false,
        serve_generation: 0,
        ui: PlayerUiState::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::player_snapshot::{COMMAND_DEBOUNCE, IPC_DEDUP_WINDOW};
    use super::*;
    #[test]
    fn session_watched_secs_measures_elapsed_and_never_fabricates() {
        let now = Instant::now();
        // No session start recorded (timing unavailable): 0, never a guess.
        assert_eq!(watched_secs_since(None, now), 0);
        // Real elapsed whole seconds since the session start.
        assert_eq!(
            watched_secs_since(
                Some(now.checked_sub(Duration::from_secs(90)).expect("90s ago")),
                now,
            ),
            90
        );
        assert_eq!(watched_secs_since(Some(now), now), 0);
        // A start "in the future" (clock quirk) clamps to 0, never wraps.
        assert_eq!(
            watched_secs_since(Some(now + Duration::from_secs(5)), now),
            0
        );
    }

    #[test]
    fn known_duration_secs_accepts_only_positive_finite_durations() {
        assert_eq!(known_duration_secs(3661.9), Some(3661));
        assert_eq!(known_duration_secs(0.0), None);
        assert_eq!(known_duration_secs(-5.0), None);
        assert_eq!(known_duration_secs(0.5), None);
        assert_eq!(known_duration_secs(f64::NAN), None);
        assert_eq!(known_duration_secs(f64::INFINITY), None);
    }

    #[test]
    fn player_ctl_session_facts_none_without_media_and_snapshots_media() {
        use crate::history::SubtitlePref;

        let now = Instant::now();
        let mut state = player_shell_state_fixture();
        assert!(
            state.session_facts(now).is_none(),
            "no media means no facts to record"
        );

        let mut media = MediaRef {
            title: "Dark".to_string(),
            episode_label: Some("S01E02".to_string()),
            genres: vec!["Drama".to_string(), "Sci-Fi".to_string()],
            ..MediaRef::default()
        };
        media.external_ids.tmdb = Some("1399".to_string());
        state.player_media = Some(media);
        state.player_subtitle_explicit = true;
        state.player_subtitle_lang = Some("en".to_string());
        state.player_completed = true;
        state.player_session_started_at = Some(
            now.checked_sub(Duration::from_secs(90))
                .expect("ninety seconds before now is representable"),
        );

        state.ui = PlayerUiState {
            position_secs: 65.5,
            duration_secs: 0.0,
            subtitles_enabled: true,
            ..PlayerUiState::default()
        };
        let facts = state
            .session_facts(now)
            .expect("media present yields facts");
        assert_eq!(facts.title, "Dark", "title cloned from the media");
        assert_eq!(
            facts.episode_label.as_deref(),
            Some("S01E02"),
            "episode label cloned from the media"
        );
        assert_eq!(
            facts.tmdb_id.as_deref(),
            Some("1399"),
            "tmdb id cloned from the media external ids"
        );
        assert_eq!(
            facts.genres,
            ["Drama".to_string(), "Sci-Fi".to_string()],
            "genres cloned from the media"
        );
        assert_eq!(
            facts.subtitle_pref,
            Some(SubtitlePref::Lang("en".to_string())),
            "explicit enabled subtitles with a lang record that lang"
        );
        assert_eq!(facts.position, 65, "position floors to whole seconds");
        assert_eq!(
            facts.facts,
            super::history_service::PlayFacts {
                duration_secs: None,
                completed: Some(true),
                watched_secs: 90,
            },
            "unknown duration stays absent, completion is latched, watched is elapsed"
        );
    }

    #[test]
    fn player_ctl_session_facts_movie_records_no_episode_label_or_completion() {
        // Issue #92: the movie counterpart of the episode facts test
        // above — a film session (no episode label, ended latch never
        // fired) records no episode/completion, but does record a
        // known duration and the elapsed watched time.
        let now = Instant::now();
        let mut state = player_shell_state_fixture();
        let media = MediaRef {
            title: "Sintel".to_string(),
            genres: vec!["Fantasy".to_string()],
            ..MediaRef::default()
        };
        state.player_media = Some(media);
        state.player_session_started_at = Some(
            now.checked_sub(Duration::from_secs(45))
                .expect("45 seconds before now is representable"),
        );

        state.ui = PlayerUiState {
            position_secs: 125.5,
            duration_secs: 3661.9,
            ..PlayerUiState::default()
        };
        let facts = state
            .session_facts(now)
            .expect("media present yields facts");
        assert_eq!(facts.title, "Sintel", "movie title cloned from the media");
        assert_eq!(
            facts.episode_label, None,
            "a movie has no episode label to record"
        );
        assert_eq!(facts.tmdb_id, None, "no tmdb id on the fixture media");
        assert_eq!(facts.genres, ["Fantasy".to_string()], "genres cloned");
        assert_eq!(
            facts.subtitle_pref, None,
            "no explicit subtitle intent this session records no preference"
        );
        assert_eq!(facts.position, 125, "position floors to whole seconds");
        assert_eq!(
            facts.facts,
            super::history_service::PlayFacts {
                duration_secs: Some(3661),
                completed: None,
                watched_secs: 45,
            },
            "known duration floors, unlatched completion stays absent, watched is elapsed"
        );
    }

    #[test]
    fn player_ctl_is_recordable_matrix() {
        let mut state = player_shell_state_fixture();
        state.ui = PlayerUiState {
            position_secs: 120.0,
            ..PlayerUiState::default()
        };
        // Close with neither a served handle nor a WebView is an
        // external-only/fallback page: never records here. The
        // WebView-plus-position branch cannot be built in this
        // fixture (an Entity needs a context) and is covered by the
        // `close_player_should_record_history` tests above.
        assert!(
            !state.is_recordable(false),
            "close with neither served nor webview records nothing"
        );
        assert!(
            !state.is_recordable(true),
            "superseding without a session start records nothing"
        );

        state.served_player = Some(super::playback_service::ServeCloseHandle::none());
        state.ui.position_secs = 0.0;
        assert!(
            state.is_recordable(false),
            "close with a served session records even at position 0"
        );
        assert!(
            !state.is_recordable(true),
            "superseding a served session still needs the session start"
        );
        state.player_session_started_at = Some(Instant::now());
        assert!(
            state.is_recordable(true),
            "superseding requires (and is satisfied by) start plus served"
        );
        state.ui.position_secs = 120.0;
        assert!(
            state.is_recordable(true),
            "superseding served session with a position records"
        );

        state.served_player = None;
        assert!(
            !state.is_recordable(true),
            "superseding with a start but neither served nor webview records nothing"
        );
        assert!(
            !state.is_recordable(false),
            "close with neither served nor webview records nothing"
        );
    }

    #[test]
    fn player_ctl_capture_and_take_return_page() {
        use crate::vistora::navigation::Page;

        let mut state = player_shell_state_fixture();
        state.capture_return_page(Page::Player);
        assert_eq!(
            state.player_return_page, None,
            "capturing the Player page is a no-op"
        );

        state.capture_return_page(Page::Details);
        assert_eq!(
            state.player_return_page,
            Some(Page::Details),
            "a non-Player page is captured as the return origin"
        );
        state.capture_return_page(Page::Player);
        assert_eq!(
            state.player_return_page,
            Some(Page::Details),
            "a Player capture keeps the preset origin"
        );

        assert_eq!(
            state.take_return_page(),
            Some(Page::Details),
            "take returns the captured origin"
        );
        assert_eq!(state.player_return_page, None, "take empties the slot");
        assert_eq!(state.take_return_page(), None, "a second take yields None");
    }

    #[test]
    fn player_ctl_external_launch_begin_finish_cycle() {
        let mut state = player_shell_state_fixture();
        assert!(
            state.begin_external_launch(),
            "first begin claims the launch"
        );
        assert!(state.external_launch_in_progress, "begin sets the flag");
        assert!(
            !state.begin_external_launch(),
            "second begin while in flight is refused"
        );
        assert!(
            state.external_launch_in_progress,
            "refused begin leaves the flag set"
        );
        state.finish_external_launch();
        assert!(!state.external_launch_in_progress, "finish clears the flag");
        assert!(
            state.begin_external_launch(),
            "begin claims again after finish"
        );
        assert!(state.external_launch_in_progress, "re-begin sets the flag");
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "reset inventory test enumerates every owned and excluded field verbatim; shrink tracked by the size-budget.toml ratchet (scripts/size-budget.py)"
    )]
    fn player_shell_state_reset_session_clears_owned_fields_and_preserves_excluded() {
        use crate::vistora::navigation::Page;
        let now = Instant::now();
        let mut state = player_shell_state_fixture();
        state.serve_generation = 5;
        state.served_live_stats = Some(std::sync::Arc::new(std::sync::Mutex::new(None)));
        state.player_subtitle_lang = Some("en".to_string());
        state.player_subtitle_explicit = true;
        state.pending_resume_secs = Some(42.0);
        let (_tx, rx) = std::sync::mpsc::channel::<String>();
        state.player_ipc_rx = Some(std::sync::Arc::new(std::sync::Mutex::new(rx)));
        state.player_media = Some(MediaRef::default());
        state.player_polling = true;
        state.player_completed = true;
        state.up_next_pending = Some(super::UpNextPending::new(MediaRef::default(), 5, now, 10));
        state.player_session_started_at = Some(now);
        state.player_prefs_apply_stage = 2;
        state.player_audio_track_seed_pending = true;
        state.player_rate = 3.0;
        // Excluded fields: reset_session must NOT touch these (they are
        // reset elsewhere, or owned by the cleanup fns / shell).
        state.last_esc_seq = 3;
        state.last_fs_seq = 4;
        state.last_spd_seq = 5;
        state.last_nxt_seq = 6;
        state.last_prv_seq = 7;
        state.last_ipc_at = Some((1, now));
        state.last_back_at = Some(now);
        state.last_fullscreen_at = Some(now);
        state.last_cycle_speed_at = Some(now);
        state.last_episode_nav_at = Some(now);
        state.player_fullscreen = true;
        state.fullscreen_set_at = Some(now);
        state.chrome_phase = super::ChromePhase::Hidden;
        state.last_pointer_activity = now;
        state.last_page_key = "k".to_string();
        state.pending_fallback_position = Some(9.0);
        state.player_return_page = Some(Page::Home);
        state.external_launch_in_progress = true;
        state.remuxed_player_path = Some(std::path::PathBuf::from("/tmp/playr-remux/x.mp4"));
        state.tracked_player_html_path = Some(std::path::PathBuf::from("/tmp/player.html"));
        state.webview_build_outcome = super::diagnostics_service::WebViewBuildOutcome::BuiltOk;
        state.autoplay_consumed_generation = Some(5);

        let served = state.reset_session(1.5);

        assert!(served.is_none(), "no served player to return");
        assert_eq!(state.serve_generation, 6, "generation bumps once");
        assert!(state.served_player.is_none(), "served player taken");
        assert!(state.served_live_stats.is_none(), "live stats cleared");
        assert!(state.player_webview.is_none(), "webview cleared");
        assert!(
            state.player_subtitle_lang.is_none(),
            "subtitle lang cleared"
        );
        assert!(!state.player_subtitle_explicit, "subtitle explicit cleared");
        assert!(
            state.pending_resume_secs.is_none(),
            "pending resume cleared"
        );
        assert!(state.player_ipc_rx.is_none(), "ipc receiver cleared");
        assert!(state.player_media.is_none(), "media cleared");
        assert!(!state.player_polling, "polling cleared");
        assert!(!state.player_completed, "completed cleared");
        assert!(state.up_next_pending.is_none(), "up-next pending cleared");
        assert!(
            state.player_session_started_at.is_none(),
            "session start cleared"
        );
        assert_eq!(state.player_prefs_apply_stage, 0, "prefs stage cleared");
        assert!(
            !state.player_audio_track_seed_pending,
            "audio seed pending cleared"
        );
        assert_eq!(state.player_rate, 1.5, "rate param applied");
        // Excluded: preserved verbatim.
        assert_eq!(state.last_esc_seq, 3, "last_esc_seq preserved");
        assert_eq!(state.last_fs_seq, 4, "last_fs_seq preserved");
        assert_eq!(state.last_spd_seq, 5, "last_spd_seq preserved");
        assert_eq!(state.last_nxt_seq, 6, "last_nxt_seq preserved");
        assert_eq!(state.last_prv_seq, 7, "last_prv_seq preserved");
        assert_eq!(state.last_ipc_at, Some((1, now)), "last_ipc_at preserved");
        assert_eq!(state.last_back_at, Some(now), "last_back_at preserved");
        assert_eq!(
            state.last_fullscreen_at,
            Some(now),
            "last_fullscreen_at preserved"
        );
        assert_eq!(
            state.last_cycle_speed_at,
            Some(now),
            "last_cycle_speed_at preserved"
        );
        assert_eq!(
            state.last_episode_nav_at,
            Some(now),
            "last_episode_nav_at preserved"
        );
        assert!(state.player_fullscreen, "fullscreen preserved");
        assert_eq!(
            state.fullscreen_set_at,
            Some(now),
            "fullscreen_set_at preserved"
        );
        assert_eq!(
            state.chrome_phase,
            super::ChromePhase::Hidden,
            "chrome phase preserved"
        );
        assert_eq!(
            state.last_pointer_activity, now,
            "last pointer activity preserved"
        );
        assert_eq!(state.last_page_key, "k", "last page key preserved");
        assert_eq!(
            state.pending_fallback_position,
            Some(9.0),
            "pending fallback position preserved"
        );
        assert_eq!(
            state.player_return_page,
            Some(Page::Home),
            "return page preserved"
        );
        assert!(
            state.external_launch_in_progress,
            "external launch preserved"
        );
        assert_eq!(
            state.remuxed_player_path,
            Some(std::path::PathBuf::from("/tmp/playr-remux/x.mp4")),
            "remuxed path preserved (cleanup fn owns it)"
        );
        assert_eq!(
            state.tracked_player_html_path,
            Some(std::path::PathBuf::from("/tmp/player.html")),
            "tracked html path preserved (cleanup fn owns it)"
        );
        assert_eq!(
            state.webview_build_outcome,
            super::diagnostics_service::WebViewBuildOutcome::BuiltOk,
            "webview build outcome preserved"
        );
        assert_eq!(
            state.autoplay_consumed_generation,
            Some(5),
            "autoplay consumed generation preserved"
        );
    }

    #[test]
    fn player_shell_state_reset_session_returns_served_handle() {
        let mut state = player_shell_state_fixture();
        state.serve_generation = 5;
        state.served_player = Some(super::playback_service::ServeCloseHandle::none());

        let served = state.reset_session(2.0);

        let handle = served.expect("served handle returned to the shell");
        handle.close();
        assert!(state.served_player.is_none(), "served player taken");
        assert_eq!(state.serve_generation, 6, "generation bumps once");
        assert_eq!(state.player_rate, 2.0, "rate param applied");
    }

    #[test]
    fn player_shell_state_supersede_previous_returns_handle_and_bumps_generation() {
        let mut state = player_shell_state_fixture();
        state.serve_generation = 5;
        state.served_player = Some(super::playback_service::ServeCloseHandle::none());
        state.served_live_stats = Some(std::sync::Arc::new(std::sync::Mutex::new(None)));
        state.player_media = Some(MediaRef::default());

        let (served, generation) = state.supersede_previous();

        let handle = served.expect("served handle returned to the shell");
        handle.close();
        assert_eq!(generation, 6, "returned generation is the bumped one");
        assert_eq!(state.serve_generation, 6, "generation bumps once");
        assert!(state.served_player.is_none(), "served player taken");
        assert!(state.served_live_stats.is_none(), "live stats cleared");
        assert!(
            state.player_media.is_some(),
            "still-old media preserved for the outgoing-facts recording"
        );
    }

    #[test]
    fn player_shell_state_supersede_previous_without_handle_returns_none_and_bumps() {
        let mut state = player_shell_state_fixture();
        state.serve_generation = 5;

        let (served, generation) = state.supersede_previous();

        assert!(served.is_none(), "no served player to return");
        assert_eq!(generation, 6, "returned generation is the bumped one");
        assert_eq!(state.serve_generation, 6, "generation bumps once");
        assert!(state.served_player.is_none(), "served player stays taken");
        assert!(state.served_live_stats.is_none(), "live stats stay None");
    }

    #[test]
    fn player_shell_state_admit_command_debounces_by_family_slot() {
        let t0 = Instant::now();
        let mut state = player_shell_state_fixture();
        // Commands without a debounce slot are always admitted and
        // stamp nothing.
        assert!(state.admit_command(&PlayerCommand::TogglePlay, t0));
        assert!(state.admit_command(&PlayerCommand::TogglePlay, t0));
        assert_eq!(state.last_back_at, None, "TogglePlay stamps no slot");
        assert_eq!(state.last_fullscreen_at, None, "TogglePlay stamps no slot");
        assert_eq!(state.last_cycle_speed_at, None, "TogglePlay stamps no slot");
        assert_eq!(state.last_episode_nav_at, None, "TogglePlay stamps no slot");
        // First Escape is admitted and stamps the shared Back slot;
        // an immediate repeat (same family, same instant or within
        // the window) is dropped.
        assert!(state.admit_command(&PlayerCommand::Escape, t0));
        assert_eq!(state.last_back_at, Some(t0), "Escape stamps last_back_at");
        assert!(!state.admit_command(&PlayerCommand::Escape, t0));
        assert!(!state.admit_command(&PlayerCommand::Back, t0 + Duration::from_millis(599)));
        assert_eq!(
            state.last_back_at,
            Some(t0),
            "debounced repeats do not restamp"
        );
        // Fullscreen has its own slot: admitted within the Back window.
        let fs_at = t0 + Duration::from_millis(599);
        assert!(state.admit_command(&PlayerCommand::Fullscreen, fs_at));
        assert_eq!(state.last_fullscreen_at, Some(fs_at));
        // After the window a deliberate repeat goes through and restamps.
        let later = t0 + COMMAND_DEBOUNCE;
        assert!(state.admit_command(&PlayerCommand::Escape, later));
        assert_eq!(state.last_back_at, Some(later), "admitted repeat restamps");
    }

    #[test]
    fn player_shell_state_note_ipc_command_maps_kinds() {
        let t0 = Instant::now();
        let cases = [
            (PlayerCommand::Escape, IPC_KIND_BACK),
            (PlayerCommand::Fullscreen, IPC_KIND_FULLSCREEN),
            (PlayerCommand::CycleSpeed, IPC_KIND_SPEED_CYCLE),
            (PlayerCommand::NextEpisode, IPC_KIND_NEXT_EPISODE),
            (PlayerCommand::PrevEpisode, IPC_KIND_PREV_EPISODE),
        ];
        for (command, kind) in &cases {
            let mut state = player_shell_state_fixture();
            state.note_ipc_command(command, t0);
            assert_eq!(
                state.last_ipc_at,
                Some((*kind, t0)),
                "{command:?} stamps its dedup kind"
            );
        }
        // Commands with no dedup kind leave the record untouched.
        let mut state = player_shell_state_fixture();
        state.note_ipc_command(&PlayerCommand::TogglePlay, t0);
        assert_eq!(state.last_ipc_at, None, "TogglePlay has no dedup kind");
    }

    #[test]
    fn player_shell_state_ipc_recent_method_matches_kind_and_window() {
        let t0 = Instant::now();
        let mut state = player_shell_state_fixture();
        assert!(!state.ipc_recent(IPC_KIND_BACK, t0), "no IPC record yet");
        state.note_ipc_command(&PlayerCommand::Escape, t0);
        assert!(state.ipc_recent(IPC_KIND_BACK, t0), "same kind is recent");
        assert!(
            !state.ipc_recent(IPC_KIND_FULLSCREEN, t0),
            "different kind does not match"
        );
        assert!(!state.ipc_recent(
            IPC_KIND_BACK,
            t0 + IPC_DEDUP_WINDOW + Duration::from_millis(1)
        ));
    }

    #[test]
    fn player_shell_state_install_served_session_installs_handle_and_stats() {
        let mut state = player_shell_state_fixture();
        assert!(state.served_player.is_none(), "no served handle yet");
        assert!(state.served_live_stats.is_none(), "no live stats yet");

        state.install_served_session(
            super::playback_service::ServeCloseHandle::none(),
            Some(std::sync::Arc::new(std::sync::Mutex::new(None))),
        );

        assert!(state.served_player.is_some(), "close handle installed");
        assert!(state.served_live_stats.is_some(), "live stats installed");
        let handle = state
            .served_player
            .take()
            .expect("installed handle is taken back");
        handle.close();

        // A non-torrent (direct) serving outcome carries no stats
        // cell: installing `None` clears the previous cell while the
        // handle is still installed.
        state.install_served_session(super::playback_service::ServeCloseHandle::none(), None);
        assert!(state.served_player.is_some(), "close handle installed");
        assert!(
            state.served_live_stats.is_none(),
            "no stats cell for a direct hit"
        );
    }

    #[test]
    fn player_shell_state_finish_embedded_start_applies_some_params_and_resets_marks() {
        let now = Instant::now();
        let mut state = player_shell_state_fixture();
        state.last_esc_seq = 3;
        state.last_fs_seq = 4;
        state.last_spd_seq = 5;
        state.last_nxt_seq = 6;
        state.last_prv_seq = 7;
        state.last_ipc_at = Some((1, now));
        state.last_back_at = Some(now);
        state.last_fullscreen_at = Some(now);
        state.last_cycle_speed_at = Some(now);
        state.last_episode_nav_at = Some(now);
        state.player_completed = true;
        state.up_next_pending = Some(super::UpNextPending::new(MediaRef::default(), 5, now, 10));
        state.player_prefs_apply_stage = 2;
        state.player_rate = 9.9;
        state.player_subtitle_lang = Some("en".to_string());
        state.player_subtitle_explicit = true;
        state.player_audio_track_seed_pending = false;
        state.pending_resume_secs = None;
        state.player_session_started_at = None;

        state.finish_embedded_start(true, Some("fr".to_string()), 1.25, Some(42.0));

        assert!(
            state.player_audio_track_seed_pending,
            "audio seed pending param applied"
        );
        assert_eq!(
            state.player_subtitle_lang,
            Some("fr".to_string()),
            "subtitle lang param applied"
        );
        assert!(
            !state.player_subtitle_explicit,
            "subtitle explicit cleared for the fresh session"
        );
        assert_eq!(state.last_esc_seq, 0, "last_esc_seq re-baselined");
        assert_eq!(state.last_fs_seq, 0, "last_fs_seq re-baselined");
        assert_eq!(state.last_spd_seq, 0, "last_spd_seq re-baselined");
        assert_eq!(state.last_nxt_seq, 0, "last_nxt_seq re-baselined");
        assert_eq!(state.last_prv_seq, 0, "last_prv_seq re-baselined");
        assert!(!state.player_completed, "completion latch cleared");
        assert!(state.up_next_pending.is_none(), "up-next pending cleared");
        assert!(
            state.player_session_started_at.is_some(),
            "session start stamped"
        );
        assert_eq!(state.player_rate, 1.25, "rate param applied");
        assert!(state.last_ipc_at.is_none(), "ipc dedup record cleared");
        assert!(state.last_back_at.is_none(), "back debounce cleared");
        assert!(
            state.last_fullscreen_at.is_none(),
            "fullscreen debounce cleared"
        );
        assert!(
            state.last_cycle_speed_at.is_none(),
            "cycle-speed debounce cleared"
        );
        assert!(
            state.last_episode_nav_at.is_none(),
            "episode-nav debounce cleared"
        );
        assert_eq!(state.player_prefs_apply_stage, 1, "prefs stage armed");
        assert_eq!(
            state.pending_resume_secs,
            Some(42.0),
            "pending resume param applied"
        );
    }

    #[test]
    fn player_shell_state_finish_embedded_start_applies_none_params_and_clears_old_values() {
        let now = Instant::now();
        let mut state = player_shell_state_fixture();
        state.last_esc_seq = 3;
        state.last_fs_seq = 4;
        state.last_spd_seq = 5;
        state.last_nxt_seq = 6;
        state.last_prv_seq = 7;
        state.last_ipc_at = Some((1, now));
        state.last_back_at = Some(now);
        state.last_fullscreen_at = Some(now);
        state.last_cycle_speed_at = Some(now);
        state.last_episode_nav_at = Some(now);
        state.player_completed = true;
        state.up_next_pending = Some(super::UpNextPending::new(MediaRef::default(), 5, now, 10));
        state.player_prefs_apply_stage = 2;
        state.player_rate = 9.9;
        state.player_subtitle_lang = Some("en".to_string());
        state.player_subtitle_explicit = true;
        state.player_audio_track_seed_pending = true;
        state.pending_resume_secs = Some(99.0);
        state.player_session_started_at = None;

        state.finish_embedded_start(false, None, 2.5, None);

        assert!(
            !state.player_audio_track_seed_pending,
            "audio seed pending param applied"
        );
        assert!(
            state.player_subtitle_lang.is_none(),
            "subtitle lang param applied"
        );
        assert!(
            !state.player_subtitle_explicit,
            "subtitle explicit cleared for the fresh session"
        );
        assert_eq!(
            (
                state.last_esc_seq,
                state.last_fs_seq,
                state.last_spd_seq,
                state.last_nxt_seq,
                state.last_prv_seq
            ),
            (0, 0, 0, 0, 0),
            "gesture counters re-baselined"
        );
        assert!(!state.player_completed, "completion latch cleared");
        assert!(state.up_next_pending.is_none(), "up-next pending cleared");
        assert!(
            state.player_session_started_at.is_some(),
            "session start stamped"
        );
        assert_eq!(state.player_rate, 2.5, "rate param applied");
        assert!(state.last_ipc_at.is_none(), "ipc dedup record cleared");
        assert!(state.last_back_at.is_none(), "back debounce cleared");
        assert!(
            state.last_fullscreen_at.is_none(),
            "fullscreen debounce cleared"
        );
        assert!(
            state.last_cycle_speed_at.is_none(),
            "cycle-speed debounce cleared"
        );
        assert!(
            state.last_episode_nav_at.is_none(),
            "episode-nav debounce cleared"
        );
        assert_eq!(state.player_prefs_apply_stage, 1, "prefs stage armed");
        assert!(
            state.pending_resume_secs.is_none(),
            "pending resume param applied"
        );
    }

    #[test]
    fn player_shell_state_cleanup_tracked_remux_deletes_file_and_clears_path() {
        let dir = super::remux_service::create_remux_dir().expect("create remux temp dir");
        let path = super::remux_service::remux_output_path(
            std::path::Path::new("/films/cleanup-test.mkv"),
            &dir,
        );
        std::fs::write(&path, b"remuxed").expect("write tracked remux output");
        assert!(path.exists(), "tracked remux output exists before cleanup");

        let mut state = player_shell_state_fixture();
        state.remuxed_player_path = Some(path.clone());
        state.cleanup_tracked_remux();

        assert!(!path.exists(), "tracked remux output deleted");
        assert!(!dir.exists(), "tracked remux session dir deleted");
        assert!(
            state.remuxed_player_path.is_none(),
            "tracked remux path cleared"
        );
        // Idempotent: a repeat call no-ops.
        state.cleanup_tracked_remux();
        assert!(state.remuxed_player_path.is_none());
    }

    #[test]
    fn player_shell_state_cleanup_tracked_player_html_deletes_file_and_clears_path() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let path = std::env::temp_dir().join(format!(
            "playr-player-html-cleanup-test-{}-{stamp}.html",
            std::process::id()
        ));
        std::fs::write(&path, b"<html></html>").expect("write tracked player html");
        assert!(path.exists(), "tracked player html exists before cleanup");

        let mut state = player_shell_state_fixture();
        state.tracked_player_html_path = Some(path.clone());
        state.cleanup_tracked_player_html();

        assert!(!path.exists(), "tracked player html deleted");
        assert!(
            state.tracked_player_html_path.is_none(),
            "tracked player html path cleared"
        );
        state.cleanup_tracked_player_html();
        assert!(state.tracked_player_html_path.is_none());
    }

    #[test]
    fn player_shell_state_present_not_embeddable_applies_sequence_and_bumps_generation_once() {
        let now = Instant::now();
        let mut state = player_shell_state_fixture();
        state.serve_generation = 5;
        state.player_polling = true;
        state.player_media = Some(MediaRef::default());
        state.player_completed = true;
        state.up_next_pending = Some(super::UpNextPending::new(MediaRef::default(), 5, now, 10));
        state.player_session_started_at = Some(now);
        state.player_rate = 9.9;
        state.player_subtitle_lang = Some("en".to_string());
        state.player_subtitle_explicit = true;
        // Spot-check fields the sequence must not touch.
        state.player_prefs_apply_stage = 2;
        state.autoplay_consumed_generation = Some(5);
        state.last_esc_seq = 3;

        let media = MediaRef {
            title: "Not Embeddable".to_string(),
            ..MediaRef::default()
        };
        state.present_not_embeddable(&media, 1.25);

        assert_eq!(state.serve_generation, 6, "generation bumps exactly once");
        assert!(!state.player_polling, "polling cleared");
        assert!(state.player_webview.is_none(), "webview cleared");
        let presented = state
            .player_media
            .as_ref()
            .expect("presented media is stored");
        assert_eq!(
            presented.title, "Not Embeddable",
            "presented media title kept"
        );
        assert!(!state.player_completed, "completed cleared");
        assert!(state.up_next_pending.is_none(), "up-next pending cleared");
        assert!(
            state.player_session_started_at.is_none(),
            "session start cleared"
        );
        assert_eq!(state.player_rate, 1.25, "rate param applied");
        assert!(
            state.player_subtitle_lang.is_none(),
            "subtitle lang cleared"
        );
        assert!(!state.player_subtitle_explicit, "subtitle explicit cleared");
        // Untouched spot-checks: only the named sequence changed.
        assert_eq!(state.player_prefs_apply_stage, 2, "prefs stage untouched");
        assert_eq!(
            state.autoplay_consumed_generation,
            Some(5),
            "autoplay marker untouched"
        );
        assert_eq!(state.last_esc_seq, 3, "gesture baseline untouched");
    }

    #[test]
    fn serve_generation_current_only_when_unchanged() {
        assert!(serve_generation_is_current(0, 0));
        assert!(serve_generation_is_current(7, 7));
        assert!(serve_generation_is_current(u64::MAX, u64::MAX));
        // Any newer session (bumped once or more) makes it stale, in
        // either comparison direction.
        assert!(!serve_generation_is_current(7, 8));
        assert!(!serve_generation_is_current(8, 7));
        assert!(!serve_generation_is_current(0, u64::MAX));
    }
}
