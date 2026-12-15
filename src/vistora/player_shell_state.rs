//! Playback-session shell state (issue #84 slices 6/16/19/20/22/28/29/30:
//! extracted from `VistoraView`; GPUI spawn/poll/IPC/command
//! dispatch stays on the shell in app.rs).

use std::sync::mpsc;
use std::time::{Duration, Instant};

use gpui_kit::Entity;

use super::app::{
    close_player_should_record_history, is_audio_only_target, should_record_outgoing_facts,
    stall_should_flag, up_next_arm_action, up_next_should_play_now, up_next_tick, UpNextDecision,
    UpNextPending, UpNextTick,
};
use super::details_state::EpisodesState;
use super::navigation::Page;
use super::pages::player::{
    next_audio_track, next_speed, next_subtitle_offset, next_subtitle_size, PlayerCommand,
    PlayerUiState, UpNextCard,
};
use super::player_snapshot::{
    command_should_fire, debounce_allows, error_surface_for, fold_page_activity, ipc_recent,
    reconcile_player_snapshot_fields, snapshot_has_no_video, snapshot_is_empty, ErrorSurface,
    PlayerSnapshot, IPC_KIND_BACK, IPC_KIND_FULLSCREEN, IPC_KIND_NEXT_EPISODE,
    IPC_KIND_PREV_EPISODE, IPC_KIND_SPEED_CYCLE,
};
use super::services::diagnostics_service;
use super::services::episode_service::{self, SeriesEpisodes};
use super::services::history_service;
use super::services::playback_decision::FallbackReason;
use super::services::playback_service;
use super::services::remux_service;
use super::services::settings_service;
use super::services::{MediaKind, MediaRef};

/// Duration of the transport-chrome show/hide animation.
pub(crate) const CHROME_ANIM: Duration = Duration::from_millis(220);

/// Grace period after our own fullscreen toggle during which
/// `Window::is_fullscreen` may still report the pre-toggle state
/// (the X11/Wayland toggle is a request to the window manager,
/// applied asynchronously) and must not be trusted over our flag.
pub(crate) const FULLSCREEN_GRACE: Duration = Duration::from_millis(750);

/// Transport-chrome animation phase. `Animating` carries the eased
/// endpoints so reversing mid-flight starts from the current
/// progress instead of snapping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ChromePhase {
    /// Fully shown (progress 1).
    Visible,
    /// Fully hidden (progress 0).
    Hidden,
    /// Animating between `from` and `to` (0.0/1.0) since `started`.
    Animating {
        /// Progress at animation start.
        from: f32,
        /// Target progress (0.0 or 1.0).
        to: f32,
        /// When the animation started.
        started: Instant,
    },
}

/// Eased chrome progress `elapsed` after an animation from `from`
/// to `to` started at `started` (easeOutQuad, clamped).
#[allow(
    clippy::cast_precision_loss,
    reason = "millisecond counts are small; precision loss is irrelevant for animation progress"
)]
pub(crate) fn chrome_anim_progress(from: f32, to: f32, started: Instant, now: Instant) -> f32 {
    let t = (now.duration_since(started).as_secs_f32() / CHROME_ANIM.as_secs_f32()).clamp(0.0, 1.0);
    let eased = 1.0 - (1.0 - t) * (1.0 - t);
    from + (to - from) * eased
}

/// The stored audio-track preference (issue #55) to apply in a
/// session whose bridge reports `count` tracks: `Some(index)` only
/// when that index exists in the reported tracks. `None` (auto) and
/// unknown/zero counts (`-1`/0, e.g. WebKitGTK without
/// `audioTracks`, where the Audio button hides) never apply and
/// never invent a track.
pub(crate) fn seeded_audio_track(preferred: Option<usize>, count: i32) -> Option<usize> {
    let preferred = preferred?;
    let count = usize::try_from(count).ok()?;
    (preferred < count).then_some(preferred)
}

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
#[allow(
    clippy::struct_field_names,
    reason = "field names extracted verbatim from VistoraView (issue #84 slice 6)"
)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent playback-session flags, not interrelated states"
)]
pub(crate) struct PlayerShellState {
    /// Session-ended latch: set by an `ended` bridge snapshot (see
    /// [`reconcile_player_snapshot_fields`]), cleared by an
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
    /// snapshots (see [`PlayerSnapshot::esc_seq`]). Reset to `0` on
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
    /// embedded player, if any. Created under
    /// `temp_dir()/playr-remux/` by `remux_service::remux_local_file`;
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

/// Outcome of consuming a pending stored audio-track seed on a
/// polled snapshot (#84): `Pending` keeps the seed armed,
/// `Applied(index)` selected that track, `Cleared` consumed the
/// seed without a usable index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AudioSeed {
    Pending,
    Applied(usize),
    Cleared,
}

/// Outcome of [`PlayerShellState::arm_up_next`] (issue #84).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpNextArm {
    None,
    PlayNow,
    Countdown,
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
        served
    }

    /// Delete the tracked remux output of the current session, if
    /// any (best-effort; only paths under `temp_dir()/playr-remux/`
    /// are ever removed — see `remux_service::cleanup_remux_output`).
    /// Idempotent: the tracked path is taken, so repeat calls no-op.
    pub(crate) fn cleanup_tracked_remux(&mut self) {
        if let Some(path) = self.remuxed_player_path.take() {
            remux_service::cleanup_remux_output(&path);
        }
    }

    /// Delete the tracked per-play player HTML, if any (best-effort).
    /// Only paths this view itself created via [`super::app::player_html_path`]
    /// are ever tracked, and `take` makes repeat calls no-ops. Called
    /// from `close_player`/`on_quit`; a superseding play deletes the
    /// previous file in `open_embedded_player_url`.
    pub(crate) fn cleanup_tracked_player_html(&mut self) {
        if let Some(path) = self.tracked_player_html_path.take() {
            if path.parent() == Some(std::env::temp_dir().as_path()) {
                let _ = std::fs::remove_file(path);
            }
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

    /// Stash the `OpenExternal` fallback position (#84 slice 29):
    /// only when there is media to launch, so the one-shot value
    /// cannot leak into a later fresh play; positions `<= 1.0`
    /// capture nothing.
    pub(crate) fn stash_fallback_position(&mut self, has_media: bool, pos: f64) {
        if has_media {
            self.pending_fallback_position = (pos > 1.0).then_some(pos);
        }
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

    /// Record our own fullscreen toggle (#84 slice 29): the flag
    /// plus its instant, which gates trusting the window's report.
    pub(crate) const fn apply_fullscreen_toggle(&mut self, value: bool, now: Instant) {
        self.player_fullscreen = value;
        self.fullscreen_set_at = Some(now);
    }

    /// Whether fullscreen must exit because the shell left the
    /// player page (#84 slice 29).
    pub(crate) const fn should_exit_fullscreen_off_page(&self, on_player_page: bool) -> bool {
        self.player_fullscreen && !on_player_page
    }

    /// Trust a window-manager fullscreen exit (#84 slice 29): when
    /// our flag says fullscreen, the window says it is not, and the
    /// toggle settled longer ago than [`FULLSCREEN_GRACE`], clear
    /// the flag and report the trust. Until the grace elapses,
    /// `is_fullscreen` may merely report the pre-toggle state.
    pub(crate) fn trust_window_exit(&mut self, window_fullscreen: bool, now: Instant) -> bool {
        if self.player_fullscreen
            && !window_fullscreen
            && self
                .fullscreen_set_at
                .is_some_and(|at| now.duration_since(at) > FULLSCREEN_GRACE)
        {
            self.player_fullscreen = false;
            self.fullscreen_set_at = None;
            true
        } else {
            false
        }
    }

    /// Advance the chrome animation toward `desired` visibility and
    /// return the current progress (1 = fully shown, 0 = hidden).
    /// Reversals start from the in-flight progress, never snap.
    ///
    /// Moved verbatim from `VistoraView::sync_chrome` (#84 slice 29);
    /// fields are unqualified here, and `now` is caller-supplied.
    pub(crate) fn sync_chrome(&mut self, desired: bool, now: Instant) -> f32 {
        let target = if desired { 1.0 } else { 0.0 };
        let (current, settled) = match self.chrome_phase {
            ChromePhase::Visible => (1.0, true),
            ChromePhase::Hidden => (0.0, true),
            ChromePhase::Animating { from, to, started } => {
                let progress = chrome_anim_progress(from, to, started, now);
                let done = now.duration_since(started) >= CHROME_ANIM;
                (progress, done)
            }
        };
        if settled {
            let done = (desired && current >= 1.0) || (!desired && current <= 0.0);
            if done {
                self.chrome_phase = if desired {
                    ChromePhase::Visible
                } else {
                    ChromePhase::Hidden
                };
            } else {
                self.chrome_phase = ChromePhase::Animating {
                    from: current,
                    to: target,
                    started: now,
                };
            }
            return current;
        }
        // Mid-animation: keep heading to `target`; reverse if flipped.
        let heading_to_target = match self.chrome_phase {
            ChromePhase::Animating { to, .. } => (to - target).abs() < f32::EPSILON,
            ChromePhase::Visible | ChromePhase::Hidden => false,
        };
        if !heading_to_target {
            self.chrome_phase = ChromePhase::Animating {
                from: current,
                to: target,
                started: now,
            };
        }
        current
    }

    /// Decode `esc`/`fs` counter increases into fallback commands
    /// (the page may have eaten the keydown or the IPC post may
    /// have no-opped, so an increased counter is the reliable
    /// signal). A counter whose IPC execution is still recent
    /// ([`ipc_recent`]) is suppressed; the recorded counters
    /// always advance to the snapshot values, so a suppressed
    /// fire is not retried and a reload-reset decrease simply
    /// re-baselines without firing.
    ///
    /// Moved verbatim from `VistoraView` (issue #84); fields are
    /// unqualified here.
    pub(crate) fn gesture_fallback_commands(
        &mut self,
        snapshot: &PlayerSnapshot,
        now: Instant,
    ) -> Vec<PlayerCommand> {
        let mut pending: Vec<PlayerCommand> = Vec::new();
        if command_should_fire(self.last_esc_seq, snapshot.esc_seq)
            && !self.ipc_recent(IPC_KIND_BACK, now)
        {
            pending.push(PlayerCommand::Escape);
        }
        self.last_esc_seq = snapshot.esc_seq;
        if command_should_fire(self.last_fs_seq, snapshot.fs_seq)
            && !self.ipc_recent(IPC_KIND_FULLSCREEN, now)
        {
            pending.push(PlayerCommand::Fullscreen);
        }
        self.last_fs_seq = snapshot.fs_seq;
        // Issue #67 host-owned shortcut gestures, identical
        // discipline: increase fires once unless the IPC fast path
        // already executed this kind within the dedup window; the
        // baselines always advance (suppressed fires never retry,
        // reload resets re-baseline silently). Volume ↑/↓ and digit
        // seeks are page-local in the bridge and have no counters —
        // they reconcile via the `vol`/`t` snapshot fields instead.
        if command_should_fire(self.last_spd_seq, snapshot.spd_seq)
            && !self.ipc_recent(IPC_KIND_SPEED_CYCLE, now)
        {
            pending.push(PlayerCommand::CycleSpeed);
        }
        self.last_spd_seq = snapshot.spd_seq;
        if command_should_fire(self.last_nxt_seq, snapshot.nxt_seq)
            && !self.ipc_recent(IPC_KIND_NEXT_EPISODE, now)
        {
            pending.push(PlayerCommand::NextEpisode);
        }
        self.last_nxt_seq = snapshot.nxt_seq;
        if command_should_fire(self.last_prv_seq, snapshot.prv_seq)
            && !self.ipc_recent(IPC_KIND_PREV_EPISODE, now)
        {
            pending.push(PlayerCommand::PrevEpisode);
        }
        self.last_prv_seq = snapshot.prv_seq;
        pending
    }

    /// Apply one polling snapshot to `ui` (see the error state
    /// machine documented on `VistoraView::start_player_polling`).
    /// `empty_polls`/`had_error_note` are the polling closure's stall
    /// tracking, passed in because Retry clears `error_note` from
    /// `handle_player_command` where the counter is unreachable.
    /// `fallback_offer` is the shell-computed
    /// `playback_mode.allows_fallback_offer()` latch input (#84).
    ///
    /// Returns gesture-fallback commands decoded from the `esc`/`fs`
    /// counters (see [`PlayerSnapshot::esc_seq`]) for the caller to
    /// execute via `VistoraView::handle_player_command`: this fn has no
    /// `&mut Window`, which the Fullscreen/Back arms need. A counter
    /// increase fires its command unless the IPC path already
    /// executed the same gesture within [`super::player_snapshot::IPC_DEDUP_WINDOW`]
    /// ([`ipc_recent`]); the recorded counters always advance to
    /// the snapshot values, so a suppressed fire is not retried and
    /// a reload-reset decrease simply re-baselines without firing.
    ///
    /// Moved verbatim from `VistoraView` (issue #84); playback-session
    /// fields are unqualified here and the UI fields go through `ui`.
    pub(crate) fn apply_player_snapshot(
        &mut self,
        ui: &mut PlayerUiState,
        snapshot: &PlayerSnapshot,
        empty_polls: &mut u32,
        had_error_note: &mut bool,
        sync_prefs: bool,
        fallback_offer: bool,
    ) -> Vec<PlayerCommand> {
        fold_page_activity(&mut self.last_pointer_activity, snapshot.idle_ms);
        // Diagnostic: a changed page-side lastKey proves keydowns
        // reach the WebView page (vs. swallowed before it).
        if !snapshot.last_key.is_empty() && snapshot.last_key != self.last_page_key {
            tracing::trace!(
                "page keydown lastKey={:?} esc={} fs={}",
                snapshot.last_key,
                snapshot.esc_seq,
                snapshot.fs_seq
            );
            self.last_page_key.clone_from(&snapshot.last_key);
        }
        // Gesture counters before every other section — including
        // the latched-unsupported skip below: Esc must still leave
        // (or exit fullscreen on) a latched failure page.
        let pending = self.gesture_fallback_commands(snapshot, Instant::now());
        // Retry clears `error_note`; detect the transition and
        // restart the stall count so the retry gets a full threshold
        // before re-flagging.
        if *had_error_note && ui.error_note.is_none() && ui.can_embed {
            *empty_polls = 0;
        }
        if let Some(t) = snapshot.position {
            ui.position_secs = t;
        }
        if let Some(d) = snapshot.duration {
            if d > 0.0 {
                ui.duration_secs = d;
            }
        }
        // Page-authoritative volume/muted/ended/rate (like position/
        // duration above): page `m` mute + natural end reach the UI
        // within one poll; `ended` latches `player_completed`.
        reconcile_player_snapshot_fields(
            ui,
            snapshot,
            &mut self.player_completed,
            &mut self.player_rate,
            sync_prefs,
        );
        // Latched unsupported failure: position/duration above are the
        // only fields still applied. Skip everything else so the
        // latched notes are not overwritten every tick.
        let latched_unsupported = !ui.can_embed;
        if !latched_unsupported {
            if let Some(paused) = snapshot.paused {
                ui.playing = !paused;
            }
            if snapshot.error_code != 0 {
                *empty_polls = 0;
                match error_surface_for(snapshot.error_code, &snapshot.error_message) {
                    ErrorSurface::Unsupported { note, reason } => {
                        // Genuine unsupported media: latch the failure
                        // page. The external offer (and button) exists
                        // only in IntegratedFallback mode.
                        ui.latch_embed_failure(fallback_offer, note, Some(reason));
                    }
                    ErrorSurface::Temporary { note } => {
                        ui.error_note = Some(note);
                        ui.buffering = false;
                    }
                    ErrorSurface::None => {}
                }
            } else if snapshot_has_no_video(snapshot)
                && !self
                    .player_media
                    .as_ref()
                    .and_then(|media| media.play_target.as_deref())
                    .is_some_and(is_audio_only_target)
            {
                // Audio is playing but no video track was decoded
                // (the engine dropped an undecodable video track
                // without firing a media error): latch the same
                // unsupported-failure page as a decoder error. Audio
                // files legitimately have no video track and skip this.
                *empty_polls = 0;
                ui.latch_embed_failure(
                    fallback_offer,
                    "The integrated player is playing audio but no video                      track could be decoded."
                        .to_string(),
                    Some(FallbackReason::UnsupportedMedia.to_string()),
                );
            } else if snapshot_is_empty(
                snapshot.position,
                snapshot.duration,
                snapshot.paused,
                snapshot.buffered,
            ) {
                *empty_polls = empty_polls.saturating_add(1);
                if stall_should_flag(*empty_polls) {
                    ui.error_note = Some(
                        "Still loading — the integrated player hasn't \
                         received any media yet."
                            .to_string(),
                    );
                    ui.buffering = false;
                } else if ui.error_note.is_none() {
                    if let (Some(t), Some(buffered)) = (snapshot.position, snapshot.buffered) {
                        ui.buffering = buffered < t + 2.0;
                    }
                }
            } else {
                // Media has arrived: reset the stall count and clear
                // any temporary-failure note.
                *empty_polls = 0;
                ui.error_note = None;
                if let (Some(t), Some(buffered)) = (snapshot.position, snapshot.buffered) {
                    ui.buffering = buffered < t + 2.0;
                }
            }
        }
        *had_error_note = ui.error_note.is_some();
        pending
    }

    /// Whether seeded prefs still await their one apply to a fresh
    /// player page (issue #84: moved from the shell's stage read).
    pub(crate) const fn prefs_apply_pending(&self) -> bool {
        self.player_prefs_apply_stage == 1
    }

    /// Mark the seeded prefs as sent (stage `1` → `2`); the first
    /// post-apply snapshot reconciles normally and clears the stage
    /// (issue #84: moved from the shell's stage write).
    pub(crate) const fn mark_prefs_applied(&mut self) {
        self.player_prefs_apply_stage = 2;
    }

    /// Clear the prefs-apply stage after a post-apply snapshot,
    /// unless that snapshot is the one the apply just preceded
    /// (issue #84: moved from the shell's stage clear).
    pub(crate) const fn clear_prefs_stage_after_snapshot(&mut self, prefs_just_applied: bool) {
        if self.player_prefs_apply_stage == 2 && !prefs_just_applied {
            self.player_prefs_apply_stage = 0;
        }
    }

    /// Consume the pending stored audio-track seed against the
    /// track count a snapshot reports (issue #84: moved from the
    /// shell's seed block). Unknown/non-positive counts keep the
    /// seed pending; a positive count clears it whether the
    /// configured index applies or is out of range.
    pub(crate) fn consume_audio_seed(
        &mut self,
        count: Option<i32>,
        configured: Option<usize>,
    ) -> AudioSeed {
        if !self.player_audio_track_seed_pending {
            return AudioSeed::Pending;
        }
        let Some(count) = count.filter(|c| *c > 0) else {
            return AudioSeed::Pending;
        };
        self.player_audio_track_seed_pending = false;
        seeded_audio_track(configured, count).map_or(AudioSeed::Cleared, AudioSeed::Applied)
    }

    /// Clear the autoplay consumed-generation marker whenever the
    /// completion latch is false (replay / fresh session), re-arming
    /// a later completion (issue #84: moved from the shell).
    pub(crate) const fn clear_autoplay_marker_if_not_completed(&mut self) {
        if !self.player_completed {
            self.autoplay_consumed_generation = None;
        }
    }

    /// Consume this session's one autoplay attempt for `generation`
    /// (#84 slice 39): `false` when already consumed, otherwise set
    /// the marker and return `true`.
    pub(crate) const fn consume_autoplay_attempt(&mut self, generation: u64) -> bool {
        if autoplay_generation_consumed(self.autoplay_consumed_generation, generation) {
            return false;
        }
        self.autoplay_consumed_generation = Some(generation);
        true
    }

    /// Current media for an episode-navigation completion (#84
    /// slice 42): `Some` clone only when `generation` is still
    /// current and the live media still matches `title`/`coords`;
    /// stale, mismatched, or media-less completions are `None`.
    pub(crate) fn nav_completion_media(
        &self,
        generation: u64,
        title: &str,
        coords: (u32, u32),
    ) -> Option<MediaRef> {
        if !serve_generation_is_current(generation, self.serve_generation) {
            return None;
        }
        let current = self.player_media.as_ref()?;
        if current.title != title || autoplay_episode_coords(current) != Some(coords) {
            return None;
        }
        Some(current.clone())
    }

    /// Apply resolved `(has_next, has_prev)` flags to `ui` (#84
    /// slice 42): only when [`Self::nav_completion_media`] matches
    /// the live session, so a stale completion never flags buttons
    /// for a newer play. Returns whether the flags applied, for the
    /// shell's notify decision.
    pub(crate) fn apply_episode_nav_flags(
        &mut self,
        ui: &mut PlayerUiState,
        generation: u64,
        title: &str,
        coords: (u32, u32),
        flags: (bool, bool),
    ) -> bool {
        if self
            .nav_completion_media(generation, title, coords)
            .is_none()
        {
            return false;
        }
        ui.has_next_episode = flags.0;
        ui.has_prev_episode = flags.1;
        true
    }

    /// Take the pending history resume position once the bridge
    /// reports a positive duration: seekable (comfortably before
    /// the end) returns it, near-end drops it, and an unknown
    /// duration keeps it pending (issue #84: moved from the shell;
    /// the duration check precedes the clear, the near-end check
    /// follows it, matching the original order).
    pub(crate) fn take_resume_seek(&mut self, duration: Option<f64>) -> Option<f64> {
        let pos = self.pending_resume_secs?;
        let duration = duration.filter(|d| *d > 0.0)?;
        self.pending_resume_secs = None;
        (pos < duration - 5.0).then_some(pos)
    }

    /// Drop any armed Up-Next countdown and its card (issue #67).
    /// Idempotent; called on cancel/Esc, every new play, and close.
    pub(crate) fn clear_up_next(&mut self, ui: &mut PlayerUiState) {
        self.up_next_pending = None;
        ui.up_next = None;
    }

    /// Start (or count down to) a verified next episode (issue #84:
    /// moved from the shell, which passes the autoplay setting and
    /// raw countdown in and acts on the returned [`UpNextArm`] —
    /// playing now via `play_media`, or notifying for the card).
    ///
    /// Callers have already passed the legacy autoplay gates via
    /// [`should_autoplay_next_episode`] and consumed this
    /// generation's one attempt. With a `0s` countdown setting this
    /// is the exact legacy behaviour (consume the latch, play now);
    /// otherwise the play is armed generation-guarded and the poll
    /// tick ([`Self::tick_up_next`]) fires it at the deadline. The
    /// completion latch stays set while counting, so re-polled
    /// `ended=true` snapshots cannot re-arm, and a replay
    /// (`ended=false`) cancels via the tick.
    pub(crate) fn arm_up_next(
        &mut self,
        ui: &mut PlayerUiState,
        next_media: &MediaRef,
        generation: u64,
        autoplay_enabled: bool,
        countdown_raw: u32,
    ) -> UpNextArm {
        let countdown_secs = settings_service::sanitize_autoplay_countdown_secs(countdown_raw);
        match up_next_arm_action(
            should_autoplay_next_episode(
                autoplay_enabled,
                true,
                true,
                next_media.play_target.is_some(),
            ),
            countdown_secs,
        ) {
            UpNextDecision::None => UpNextArm::None,
            UpNextDecision::PlayNow => {
                self.player_completed = false;
                self.clear_up_next(ui);
                UpNextArm::PlayNow
            }
            UpNextDecision::Countdown => {
                self.up_next_pending = Some(UpNextPending::new(
                    next_media.clone(),
                    generation,
                    Instant::now(),
                    countdown_secs,
                ));
                ui.up_next = Some(UpNextCard {
                    title: next_media.title.clone(),
                    episode_label: next_media.episode_label.clone(),
                    remaining_secs: countdown_secs,
                });
                UpNextArm::Countdown
            }
        }
    }

    /// Fire the armed Up-Next play now (expiry or Play-now): takes
    /// the pending play, clears its card, and returns it for the
    /// shell to route through the normal `play_media` path
    /// (moderation/PIN gates included). Stale-generation pendings
    /// are dropped, never played. Moved from the shell (issue #84);
    /// shared by the tick's Fire path and the Play-now command.
    pub(crate) fn fire_up_next(&mut self, ui: &mut PlayerUiState) -> Option<MediaRef> {
        let pending = self.up_next_pending.take()?;
        ui.up_next = None;
        if !up_next_should_play_now(&pending, self.serve_generation) {
            return None;
        }
        self.player_completed = false;
        Some(pending.media)
    }

    /// Poll-tick the Up-Next countdown (issue #84: moved from the
    /// shell): update the card's remaining seconds, cancel
    /// stale/replayed pendings, or fire at the deadline. The shell
    /// routes a `Some(media)` return through `play_media`; stale
    /// pendings are dropped silently, as the shell's `fire_up_next`
    /// did.
    pub(crate) fn tick_up_next(
        &mut self,
        ui: &mut PlayerUiState,
        now: Instant,
    ) -> Option<MediaRef> {
        match up_next_tick(
            self.up_next_pending.as_ref(),
            self.serve_generation,
            self.player_completed,
            now,
        ) {
            UpNextTick::None => None,
            UpNextTick::Cancel => {
                self.clear_up_next(ui);
                None
            }
            UpNextTick::Remaining(secs) => {
                if let Some(card) = &mut ui.up_next {
                    card.remaining_secs = secs;
                }
                None
            }
            UpNextTick::Fire => self.fire_up_next(ui),
        }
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

    /// Toggle subtitles (#84 slice 28): flip the enabled flag, mark
    /// the subtitle pref explicit, and return the new state.
    pub(crate) const fn toggle_subtitles(&mut self, ui: &mut PlayerUiState) -> bool {
        let enabled = !ui.subtitles_enabled;
        ui.subtitles_enabled = enabled;
        self.player_subtitle_explicit = true;
        enabled
    }

    /// Shift the subtitle offset by `delta` (#84 slice 28): clamp via
    /// [`next_subtitle_offset`], mark the pref explicit, and return
    /// the new offset.
    pub(crate) fn adjust_subtitle_offset(&mut self, ui: &mut PlayerUiState, delta: f64) -> f64 {
        let next = next_subtitle_offset(ui.subtitle_offset_secs, delta);
        ui.subtitle_offset_secs = next;
        self.player_subtitle_explicit = true;
        next
    }

    /// Cycle the subtitle size (#84 slice 28): advance via
    /// [`next_subtitle_size`], mark the pref explicit, and return
    /// the new size percent.
    pub(crate) const fn cycle_subtitle_size(&mut self, ui: &mut PlayerUiState) -> u32 {
        let next = next_subtitle_size(ui.subtitle_size_percent);
        ui.subtitle_size_percent = next;
        self.player_subtitle_explicit = true;
        next
    }

    /// Cycle playback speed (#84 slice 28): advance via
    /// [`next_speed`], mirror it into [`Self::player_rate`], and
    /// return the new speed.
    pub(crate) fn cycle_speed(&mut self, ui: &mut PlayerUiState) -> f32 {
        let next = next_speed(ui.speed);
        ui.speed = next;
        self.player_rate = next;
        next
    }

    /// Cycle to the next audio track (#84 slice 28): `None` when
    /// there is nothing to cycle; otherwise record the new active
    /// track, supersede any pending seed, and return its index.
    pub(crate) fn cycle_audio_track(&mut self, ui: &mut PlayerUiState) -> Option<usize> {
        let index = next_audio_track(ui.audio_track_count, ui.audio_active)?;
        ui.audio_active = Some(index);
        self.player_audio_track_seed_pending = false;
        Some(index)
    }

    /// Snapshot this session's recordable facts (#84 slice 30):
    /// `None` without media. Verbatim from `record_facts_inner`:
    /// duration only when the player reported a positive one,
    /// completion only when the ended latch fired (external
    /// sessions never reach the recording hook, so no completion is
    /// ever inferred from process exit), and watched time from the
    /// session start instant (`0` when unavailable).
    pub(crate) fn session_facts(&self, ui: &PlayerUiState, now: Instant) -> Option<SessionFacts> {
        let media = self.player_media.as_ref()?;
        // Explicit subtitle intent this session (toggle/delay/size
        // touches only; an auto-chosen track records nothing).
        let subtitle_pref = super::services::subtitle_service::explicit_subtitle_pref(
            self.player_subtitle_explicit,
            ui.subtitles_enabled,
            self.player_subtitle_lang.as_deref(),
        );
        let position =
            Duration::try_from_secs_f64(ui.position_secs.clamp(0.0, Duration::MAX.as_secs_f64()))
                .map_or(0, |duration| duration.as_secs());
        Some(SessionFacts {
            title: media.title.clone(),
            episode_label: media.episode_label.clone(),
            tmdb_id: media.external_ids.tmdb.clone(),
            genres: media.genres.clone(),
            subtitle_pref,
            position,
            facts: history_service::PlayFacts {
                duration_secs: known_duration_secs(ui.duration_secs),
                completed: self.player_completed.then_some(true),
                watched_secs: watched_secs_since(self.player_session_started_at, now),
            },
        })
    }

    /// Whether this session's facts should be recorded (#84 slice 30):
    /// superseding plays additionally require a session start, via
    /// [`should_record_outgoing_facts`]; closes use
    /// [`close_player_should_record_history`].
    pub(crate) fn is_recordable(&self, ui: &PlayerUiState, superseding: bool) -> bool {
        if superseding {
            should_record_outgoing_facts(
                self.player_session_started_at.is_some(),
                self.served_player.is_some(),
                self.player_webview.is_some(),
                ui.position_secs,
            )
        } else {
            close_player_should_record_history(
                self.served_player.is_some(),
                self.player_webview.is_some(),
                ui.position_secs,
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

/// Whether integrated playback completion may autoplay the next
/// episode (issue #25): only when the user opted in
/// (`autoplay_next_episode`, default off), this snapshot is the
/// false→true completion transition (not a re-polled latched
/// `ended`), a verified next episode exists in the TVMaze list, and
/// the series has a playable source (the same `play_target` gate as
/// the details Next-up row).
#[must_use]
#[allow(
    clippy::fn_params_excessive_bools,
    reason = "the four independent autoplay gates as a decision table"
)]
pub(crate) const fn should_autoplay_next_episode(
    autoplay_enabled: bool,
    completed_transition: bool,
    has_verified_next: bool,
    has_playable_source: bool,
) -> bool {
    autoplay_enabled && completed_transition && has_verified_next && has_playable_source
}

/// Whether autoplay was already consumed for player session
/// `generation`: the one-shot guard against `ended` re-fire loops
/// (re-polled `ended=true` snapshots, or a stale snapshot landing
/// after the latch was consumed). A new session bumps
/// `serve_generation`, so its completion may autoplay again; a
/// replay (`ended=false`) clears the consumed marker in the polling
/// caller, so re-ending after a replay may autoplay again too.
#[must_use]
pub(crate) const fn autoplay_generation_consumed(consumed: Option<u64>, generation: u64) -> bool {
    match consumed {
        Some(consumed_generation) => consumed_generation == generation,
        None => false,
    }
}

/// Current-episode `(season, episode)` for autoplay, from the played
/// series ref's `episode_label` (`S01E02`, as details episode refs
/// carry). `None` for movies, label-less plays (e.g. local files,
/// whose refs carry no clean series label) and season-only labels —
/// no verifiable current episode, so no autoplay guess is made.
#[must_use]
pub(crate) fn autoplay_episode_coords(media: &MediaRef) -> Option<(u32, u32)> {
    if !matches!(
        media.kind,
        MediaKind::Series | MediaKind::Season | MediaKind::Episode
    ) {
        return None;
    }
    let info = crate::release::parse(media.episode_label.as_deref()?);
    Some((info.season?, info.episode?))
}

/// The playable ref for the autoplay-next episode. Mirrors
/// `episode_media_ref` in `pages/details.rs` (read-only there): the
/// clean series title stays (history/resume key on it), the episode's
/// own `SxxExx` label replaces any stale one, and only `play_target`
/// carries the `sxxexx` token the backend uses to pick the file.
#[must_use]
pub(crate) fn autoplay_episode_media_ref(media: &MediaRef, season: u32, episode: u32) -> MediaRef {
    let mut next = media.clone();
    next.episode_label = Some(format!("S{season:02}E{episode:02}"));
    next.play_target = Some(format!("{} s{season:02}e{episode:02}", media.title));
    next
}

/// `(has_next, has_prev)` for `(season, episode)` against an
/// already-loaded verified episode list (issue #36). Pure:
/// verified-list only, never a guessed `±1`.
pub(crate) fn episode_nav_flags_from_list(
    series: &SeriesEpisodes,
    season: u32,
    episode: u32,
) -> (bool, bool) {
    (
        episode_service::next_after_episode(series, season, episode).is_some(),
        episode_service::prev_before_episode(series, season, episode).is_some(),
    )
}

/// The already-loaded verified episode list for `media`, when the
/// details-page list (`episodes_state`) is for this series (issue
/// #25/#36 fast path). Mirrors the matching rule in
/// [`super::app::VistoraView::maybe_autoplay_next_episode`].
pub(crate) fn loaded_series_for<'a>(
    episodes_state: &'a EpisodesState,
    selected: Option<&MediaRef>,
    media: &MediaRef,
) -> Option<&'a SeriesEpisodes> {
    let EpisodesState::Ready(series) = episodes_state else {
        return None;
    };
    let loaded_for_series = series
        .show_name
        .trim()
        .eq_ignore_ascii_case(media.title.trim())
        || selected.is_some_and(|selected| selected.title == media.title);
    loaded_for_series.then_some(series)
}
