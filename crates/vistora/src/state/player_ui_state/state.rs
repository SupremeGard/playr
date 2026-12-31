//! Player UI state types, defaults, and state transitions.

use serde::{Deserialize, Serialize};

use super::audio_effects::AudioEffectsCommand;
use super::subtitle_search::SubtitleSearchUi;
use super::video_adjust::VideoAdjustControl;
use super::{
    ActiveSleepTimer, AudioCapabilities, AudioObserved, AudioOutputDeviceSelection, Bookmark,
    CaptureCapabilities, CaptureNote, FrameStepDirection, MediaInfo, PlayerFeedback,
    PlayerPreferences, PlayerSessionOverrides, PlayerTrack, RecordingUi, SeekDragEvent,
    SeekDragState, ShuttleAction, SleepTimerAction, SleepTimerChoice, TrackId,
    TransportCapabilities, ab_marker_after_set,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlayerErrorAction {
    PlayWithoutVpn,
}

/// Transport command emitted by the player controls (shell executes it).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PlayerCommand {
    /// Play when paused, pause when playing.
    TogglePlay,
    HoldSpeedPress,
    HoldSpeedCancel,
    /// Seek to this absolute position, in seconds.
    SeekTo(f64),
    SeekBy(f64),
    SeekHover(Option<f32>),
    /// Seek-bar drag gesture: shell reduces against
    /// `PlayerUiState::seek_drag` at current duration; `Seek` outcome
    /// seeks, `Preview`/`None` only repaint.
    SeekDrag(SeekDragEvent),
    /// Set volume, normalized to `0.0..=1.0`.
    SetVolume(f32),
    /// Mute or unmute.
    ToggleMute,
    /// Toggle fullscreen for the video area.
    Fullscreen,
    /// Leave the player and return to the previous page.
    Back,
    Escape,
    /// Open the current media in the external player.
    OpenExternal,
    /// Retry loading/playing after a temporary failure (the error
    /// panel shown while `error_note` is set).
    Retry,
    RequestPlayWithoutVpn,
    /// Show or hide the embedded subtitle track.
    ToggleSubtitles,
    /// Shift subtitle cues by this delta in seconds (the shell
    /// clamps/snaps to ±10s in 0.1s steps).
    AdjustSubtitleOffset(f64),
    TakeScreenshot,
    CopyFrame,
    ToggleRecording,
    /// Cycle the subtitle text size (100% → 125% → 150%).
    CycleSubtitleSize,
    CycleSubtitleTextColor,
    CycleSubtitleBackground,
    CycleSubtitlePosition,
    CycleSubtitleOutline,
    CycleSubtitleShadow,
    CycleSubtitleAssOverride,
    /// Drop session subtitle style overrides and reapply defaults.
    ResetSubtitleStyle,
    PickSubtitleFile,
    OpenSubtitleSearch,
    CloseSubtitleSearch,
    RunSubtitleSearch,
    /// Cancel an in-flight subtitle search or download.
    CancelSubtitleSearch,
    /// Download and load the result at this index in the current result list.
    SubtitleSearchResult(usize),
    /// Open Settings to configure the `OpenSubtitles` API key.
    OpenSubtitleSettings,
    CycleSpeed,
    SetSpeed(f32),
    ToggleRepeatFile,
    FrameStep(FrameStepDirection),
    Shuttle(ShuttleAction),
    PrevChapter,
    NextChapter,
    GoToTime(f64),
    OpenGoToTime,
    CloseGoToTime,
    SubmitGoToTime,
    Wheel {
        delta_x: f32,
        delta_y: f32,
    },
    /// Cycle to the next audio track (only when more than one exists).
    CycleAudioTrack,
    SelectAudioTrack(usize),
    AdjustAudioDelay(f64),
    ToggleAudioDevicePicker,
    SelectAudioDevice(AudioOutputDeviceSelection),
    CycleVolumeCeiling,
    CycleReplayGain,
    CycleAudioChannels,
    CycleAudioPassthrough,
    PickAudioFile,
    AudioEffects(AudioEffectsCommand),
    SelectSubtitleTrack(Option<TrackId>),
    SelectSecondarySubtitleTrack(Option<TrackId>),
    /// Play the verified next episode (only for episode items with a
    /// verified next in the loaded/resolved list).
    NextEpisode,
    /// Play the verified previous episode (same verified-list rule).
    PrevEpisode,
    OpenEpisodes,
    /// Expand the mini-player back to the full Player page. The shell
    /// only changes the page — the same `WebView` session keeps
    /// playing at the same position, no reload.
    Expand,
    /// Cancel the pending Up-Next countdown: stay on the
    /// completed episode; the verified next episode is not played.
    CancelUpNext,
    /// Play the pending Up-Next episode now, skipping the
    /// rest of the countdown. Only valid while a countdown is armed
    /// for the current session generation.
    PlayUpNextNow,
    CloseMenu,
    ToggleChapterList,
    ToggleOptions,
    ToggleTracks,
    ToggleInfo,
    ToggleVideoAdjustments,
    CycleVideoAspect,
    CycleVideoCrop,
    CycleVideoZoom,
    CycleVideoRotation,
    CycleVideoFlip,
    CycleVideoDeinterlace,
    ToggleVideoHighQualityScaling,
    AdjustVideo(VideoAdjustControl, f32),
    ApplyVideoCustomFilters,
    ResetVideoAdjustments,
    /// Set loop point A at the current position.
    /// Rejected (state unchanged) when it would not stay strictly
    /// before an existing B.
    SetLoopA,
    /// Set loop point B at the current position.
    /// Rejected when it would not stay strictly after an existing A.
    SetLoopB,
    /// Clear both A–B loop points.
    ClearLoop,
    /// Arm or replace the sleep timer with this choice.
    SetSleepTimer(SleepTimerChoice),
    /// Disarm the sleep timer.
    ClearSleepTimer,
    /// Toggle whether the sleep timer pauses or quits at expiry.
    CycleSleepTimerAction,
    /// Show or hide the per-source bookmarks panel.
    ToggleBookmarks,
    /// Save a bookmark at the current position.
    AddBookmark,
    /// Seek to the bookmark at this sorted index.
    JumpBookmark(usize),
    /// Remove the bookmark at this sorted index.
    RemoveBookmark(usize),
    /// Close the mini-player: stop playback and end the
    /// session (history recorded by the shell's `close_player`
    /// rules) while *staying on the current page*. Unlike [`Self::Back`]
    /// this never navigates — the return-page logic applies only
    /// to the full player's Back/OpenExternal.
    Close,
}

/// Up-Next countdown card content: the verified next
/// episode the shell armed, with whole seconds left on the countdown.
/// Rendered in the player overlay above the video;
/// `None` in [`PlayerUiState`] means no card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpNextCard {
    /// Clean series title of the next episode.
    pub title: String,
    /// `SxxExx` label of the next episode, when known.
    pub episode_label: Option<String>,
    /// Whole seconds remaining (ceiling), updated by the shell poll.
    pub remaining_secs: u32,
}

/// Up-Next card headline: `Up next: Dark · S01E03 — 10s` (episode
/// segment omitted when the label is unknown). Pure.
#[must_use]
pub(crate) fn up_next_label(card: &UpNextCard) -> String {
    card.episode_label
        .as_deref()
        .filter(|label| !label.trim().is_empty())
        .map_or_else(
            || format!("Up next: {} — {}s", card.title, card.remaining_secs),
            |label| {
                format!(
                    "Up next: {} · {} — {}s",
                    card.title, label, card.remaining_secs
                )
            },
        )
}

/// One chapter for display: start time and title.
/// Empty in [`PlayerUiState`] means no chapter UI at all — never faked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChapterUi {
    /// Chapter start time in seconds.
    pub start_secs: f64,
    /// Chapter title (`Chapter N` fallback applied by the parser).
    pub title: String,
}

impl Default for ChapterUi {
    fn default() -> Self {
        Self {
            start_secs: 0.0,
            title: String::new(),
        }
    }
}

/// Which floating player menu panel is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerMenu {
    /// Audio track selection, subtitle controls, and subtitle file picker.
    Tracks,
    /// A–B loop and sleep-timer controls and their current state.
    Options,
    /// Probed chapter list.
    Chapters,
    /// Per-video geometry, color, and custom filter adjustments.
    Video,
    /// Equalizer, audio effects, stereo mode, pitch, and custom audio filters.
    AudioEffects,
    /// Container, codec, color, decoder, buffering, and A/V health rows.
    Info,
    /// Per-source saved playback positions.
    Bookmarks,
}

/// Active sleep-timer summary rendered in the options panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SleepTimerUi {
    pub(crate) choice: SleepTimerChoice,
    pub(crate) action: SleepTimerAction,
    pub(crate) remaining_secs: Option<u32>,
}

impl SleepTimerUi {
    #[must_use]
    pub(crate) fn from_active(active: &ActiveSleepTimer, now: std::time::Instant) -> Self {
        Self {
            choice: active.choice,
            action: active.action,
            remaining_secs: active.remaining_secs(now),
        }
    }
}

/// Render state for the embedded player.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent transport/UI flags (can_embed/external_allowed, playing, muted, buffering, subtitle available+enabled, has_next/prev_episode), not a state machine"
)]
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerUiState {
    /// Title shown in the control bar.
    pub title: String,
    /// Whether the format can play in the embedded surface at all.
    pub can_embed: bool,
    /// Why embedding is unavailable (shown when `can_embed` is false).
    pub embed_note: Option<String>,
    /// Human-readable reason the integrated player gave up on this
    /// media (shown with the fallback/external-player offer when
    /// `can_embed` is false); `None` while embedding is viable.
    pub fallback_reason: Option<String>,
    /// Temporary loading failure text, shown with a Retry button
    /// while `can_embed` is still true. Distinct from `embed_note`:
    /// a temporary failure does not claim the media is unsupported.
    pub error_note: Option<String>,
    pub(crate) error_action: Option<PlayerErrorAction>,
    /// Whether "Open in external player" may be shown at all:
    /// false in Integrated-player-only mode (no VLC offer anywhere),
    /// true otherwise. The failure-offer panel additionally requires
    /// `fallback_reason.is_some()`.
    pub external_allowed: bool,
    /// Transport-chrome show/hide progress: `1.0` fully shown,
    /// `0.0` fully hidden, animated in between. The shell drops it
    /// after a few idle seconds so the video fills the page;
    /// pointer movement brings it back.
    pub chrome_progress: f32,
    /// Whether playback is currently running (Play/Pause icon state).
    pub playing: bool,
    /// Playback position in seconds.
    pub position_secs: f64,
    /// Total duration in seconds (`0.0` while unknown).
    pub duration_secs: f64,
    /// Volume in `0.0..=1.0`.
    pub volume: f32,
    /// Whether output is muted (independent of `volume`).
    pub muted: bool,
    /// Whether the surface is buffering (centered spinner).
    pub buffering: bool,
    /// Whether this play carries a subtitle track (controls show
    /// only then).
    pub subtitle_available: bool,
    /// Whether subtitles are currently shown.
    pub subtitles_enabled: bool,
    pub(crate) selected_subtitle_track: Option<TrackId>,
    pub(crate) secondary_subtitle_track: Option<TrackId>,
    /// Current subtitle cue offset in seconds (`±10`, 0.1 steps).
    pub subtitle_offset_secs: f64,
    /// Current subtitle size percent (mirrors the effective subtitle style).
    pub subtitle_size_percent: u32,
    /// Non-fatal subtitle load/conversion failure note, shown in the
    /// control bar while playback continues without subtitles.
    pub subtitle_note: Option<String>,
    /// Non-fatal confirmation note from the last online subtitle load.
    pub subtitle_search_note: Option<String>,
    /// Whether this session's backend can run online subtitle search.
    pub subtitle_search_available: bool,
    pub(crate) subtitle_search: SubtitleSearchUi,
    /// Whether this session's backend reports observed media information.
    pub media_info_available: bool,
    /// Whether this session's backend can apply video adjustments.
    pub video_adjust_available: bool,
    /// Whether this session exposes the sleep timer.
    pub sleep_timer_available: bool,
    /// Preferred action when the sleep timer expires (persisted setting).
    pub(crate) sleep_timer_action: SleepTimerAction,
    /// Active sleep timer summary, `None` when no timer is armed.
    pub(crate) sleep_timer: Option<SleepTimerUi>,
    /// Whether this session can list and save bookmarks.
    pub bookmarks_available: bool,
    /// Whether the current playback carries a source identity for bookmarks.
    pub(crate) bookmark_source_available: bool,
    /// Sorted bookmarks for the current source.
    pub(crate) bookmarks: Vec<Bookmark>,
    /// Non-fatal bookmark confirmation/error note for the panel.
    pub(crate) bookmark_note: Option<String>,
    pub(crate) transport_capabilities: TransportCapabilities,
    pub(crate) feedback: Option<PlayerFeedback>,
    /// Whether the go-to-time input dialog is open.
    pub goto_time_open: bool,
    pub(crate) goto_time_draft: String,
    /// Validation message shown inside the go-to-time dialog.
    pub goto_time_error: Option<String>,
    pub(crate) video_filter_draft: String,
    /// Non-fatal custom video filter validation note for this session.
    pub video_note: Option<String>,
    /// Playback speed, seeded by the shell from settings at
    /// session start and reconciled from the page's reported rate.
    pub speed: f32,
    /// Audio-track count from the bridge (`-1` unknown/unsupported:
    /// `WebKitGTK` may not expose `audioTracks`); the Audio button shows
    /// only when `> 1`.
    pub audio_track_count: i32,
    /// Active (enabled) audio-track index, when the bridge reports one.
    pub audio_active: Option<usize>,
    pub(crate) capture_capabilities: CaptureCapabilities,
    pub(crate) recording: RecordingUi,
    pub(crate) capture_note: Option<CaptureNote>,
    pub(crate) audio_delay_secs: f64,
    pub(crate) audio_device_picker_open: bool,
    pub(crate) audio_note: Option<String>,
    pub(crate) audio_effects_note: Option<String>,
    pub(crate) audio_filter_draft: String,
    pub(crate) audio_preset_name_draft: String,
    pub(crate) audio_observed: AudioObserved,
    pub(crate) audio_capabilities: AudioCapabilities,
    /// Whether a verified next episode exists (set by the shell at
    /// session start from the verified episode list; `false` while
    /// unknown, so Next is hidden rather than guessed).
    pub has_next_episode: bool,
    /// Whether a verified previous episode exists (same rule as next).
    pub has_prev_episode: bool,
    /// `SxxExx` code when this session is a verified series episode;
    /// `None` for movies, unlabeled plays, and after session reset.
    /// Drives the episodes chip in the player transport.
    pub episode_label: Option<String>,
    /// Pending Up-Next countdown card, `None` when no
    /// verified next episode is counting down. Player-page only:
    /// autoplay already required the Player page, so mini-player
    /// completion never arms a card (documented limitation).
    pub up_next: Option<UpNextCard>,
    /// Chapters for this play, sorted by start;
    /// populated by `ffprobe` probes or the native backend's observed
    /// `chapter-list` property. Drives seek-bar ticks, the chapter
    /// prev/next buttons, and the chapters menu panel.
    pub chapters: Vec<ChapterUi>,
    pub(crate) tracks: Vec<PlayerTrack>,
    pub(crate) media_info: MediaInfo,
    pub(crate) preferences: PlayerPreferences,
    pub(crate) session_overrides: PlayerSessionOverrides,
    /// Which floating player menu is open, if any. Session-only view
    /// state, reset with every new session; the enum keeps at most
    /// one menu open.
    pub active_menu: Option<PlayerMenu>,
    /// A–B loop start in seconds, `None` when unset.
    /// Pure player-side state: the bridge repeats `loop_a..loop_b`
    /// on `timeupdate`; markers never persist across sessions.
    pub loop_a: Option<f64>,
    /// A–B loop end in seconds, `None` when unset.
    /// A valid loop always has `loop_a < loop_b` (see
    /// `ab_marker_after_set`).
    pub loop_b: Option<f64>,
    /// In-flight seek-bar drag: `Some` between press and
    /// release/cancel; shell-owned single slot, page forwards pointer
    /// events as `PlayerCommand::SeekDrag`.
    pub seek_drag: Option<SeekDragState>,
}

impl PlayerUiState {
    /// A player for `title`, embeddable, paused at 0:00, full volume.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            can_embed: true,
            embed_note: None,
            fallback_reason: None,
            error_note: None,
            error_action: None,
            external_allowed: true,
            chrome_progress: 1.0,
            playing: false,
            position_secs: 0.0,
            duration_secs: 0.0,
            volume: 1.0,
            muted: false,
            buffering: false,
            subtitle_available: false,
            subtitles_enabled: true,
            selected_subtitle_track: None,
            secondary_subtitle_track: None,
            subtitle_offset_secs: 0.0,
            subtitle_size_percent: 100,
            subtitle_note: None,
            subtitle_search_note: None,
            subtitle_search_available: false,
            subtitle_search: SubtitleSearchUi::default(),
            media_info_available: false,
            video_adjust_available: false,
            sleep_timer_available: false,
            sleep_timer_action: SleepTimerAction::Pause,
            sleep_timer: None,
            bookmarks_available: false,
            bookmark_source_available: false,
            bookmarks: Vec::new(),
            bookmark_note: None,
            transport_capabilities: TransportCapabilities::webview(),
            feedback: None,
            goto_time_open: false,
            goto_time_draft: String::new(),
            goto_time_error: None,
            video_filter_draft: String::new(),
            video_note: None,
            speed: 1.0,
            audio_track_count: -1,
            audio_active: None,
            capture_capabilities: CaptureCapabilities::default(),
            recording: RecordingUi::default(),
            capture_note: None,
            audio_delay_secs: 0.0,
            audio_device_picker_open: false,
            audio_note: None,
            audio_effects_note: None,
            audio_filter_draft: String::new(),
            audio_preset_name_draft: String::new(),
            audio_observed: AudioObserved::default(),
            audio_capabilities: AudioCapabilities::default(),
            has_next_episode: false,
            has_prev_episode: false,
            episode_label: None,
            up_next: None,
            chapters: Vec::new(),
            tracks: Vec::new(),
            media_info: MediaInfo::default(),
            preferences: PlayerPreferences::default(),
            session_overrides: PlayerSessionOverrides::default(),
            active_menu: None,
            loop_a: None,
            loop_b: None,
            seek_drag: None,
        }
    }

    #[must_use]
    pub(crate) fn effective_preferences(&self) -> PlayerPreferences {
        self.session_overrides.resolved(&self.preferences)
    }

    #[must_use]
    pub(crate) fn effective_audio_preferences(&self) -> super::AudioPreferences {
        self.effective_preferences().audio
    }

    #[must_use]
    pub(crate) const fn audio_effects_available(&self) -> bool {
        self.audio_capabilities.effects
    }

    /// Latch the unsupported-media failure page: embedding is dead
    /// for this session. The shell computes `offer` from
    /// `playback_mode`, and the external offer/reason are present only
    /// when it is true.
    pub fn latch_embed_failure(&mut self, offer: bool, note: String, reason: Option<String>) {
        self.can_embed = false;
        self.embed_note = Some(note);
        self.external_allowed = offer;
        self.fallback_reason = if offer { reason } else { None };
        self.error_note = None;
        self.error_action = None;
        self.buffering = false;
    }

    /// Toggle play/pause: flip `playing`, clear `buffering`, and return
    /// the new playing state.
    pub const fn toggle_play(&mut self) -> bool {
        let to_play = !self.playing;
        self.playing = to_play;
        self.buffering = false;
        to_play
    }

    /// Record a seek to `secs` as the current position.
    pub const fn seek_to(&mut self, secs: f64) {
        self.position_secs = secs;
    }

    /// Set the volume and unmute.
    pub const fn apply_volume(&mut self, volume: f32) {
        self.volume = volume;
        self.muted = false;
    }

    /// Flip the muted flag.
    pub const fn toggle_mute(&mut self) {
        self.muted = !self.muted;
    }

    /// Whether `menu` is the open floating player menu.
    #[must_use]
    pub const fn is_menu_open(&self, menu: PlayerMenu) -> bool {
        matches!(
            (self.active_menu, menu),
            (Some(PlayerMenu::Tracks), PlayerMenu::Tracks)
                | (Some(PlayerMenu::Options), PlayerMenu::Options)
                | (Some(PlayerMenu::Chapters), PlayerMenu::Chapters)
                | (Some(PlayerMenu::Video), PlayerMenu::Video)
                | (Some(PlayerMenu::AudioEffects), PlayerMenu::AudioEffects)
                | (Some(PlayerMenu::Info), PlayerMenu::Info)
                | (Some(PlayerMenu::Bookmarks), PlayerMenu::Bookmarks)
        )
    }

    /// Toggle `menu`; switches from any other open menu, closes when
    /// already open, and is a no-op for an empty chapter list or when the
    /// backend does not support video adjustments, audio effects, media info,
    /// or bookmarks.
    pub const fn toggle_menu(&mut self, menu: PlayerMenu) {
        if matches!(menu, PlayerMenu::Chapters) && self.chapters.is_empty() {
            return;
        }
        if matches!(menu, PlayerMenu::Video) && !self.video_adjust_available {
            return;
        }
        if matches!(menu, PlayerMenu::AudioEffects) && !self.audio_capabilities.effects {
            return;
        }
        if matches!(menu, PlayerMenu::Info) && !self.media_info_available {
            return;
        }
        if matches!(menu, PlayerMenu::Bookmarks) && !self.bookmarks_available {
            return;
        }
        self.audio_device_picker_open = false;
        self.active_menu = if self.is_menu_open(menu) {
            None
        } else {
            Some(menu)
        };
    }

    /// Close any open player menu and report whether one was open.
    pub const fn close_menus(&mut self) -> bool {
        let was_open = self.active_menu.is_some();
        self.active_menu = None;
        self.audio_device_picker_open = false;
        was_open
    }

    /// Set loop marker A (`is_b == false`) or B at the current
    /// position, validated by [`ab_marker_after_set`]; returns the
    /// resulting markers.
    pub fn set_loop_marker(&mut self, is_b: bool) -> (Option<f64>, Option<f64>) {
        let (a, b) = ab_marker_after_set(
            self.loop_a,
            self.loop_b,
            self.position_secs,
            self.duration_secs,
            is_b,
        );
        self.loop_a = a;
        self.loop_b = b;
        (a, b)
    }

    /// Clear both A–B loop markers.
    pub const fn clear_loop(&mut self) {
        self.loop_a = None;
        self.loop_b = None;
    }

    /// Clear the temporary error note for a retry and show buffering
    /// again.
    pub fn clear_error_for_retry(&mut self) {
        self.error_note = None;
        self.error_action = None;
        self.buffering = true;
    }

    #[must_use]
    pub(crate) const fn play_without_vpn_offered(&self) -> bool {
        self.error_note.is_some()
            && matches!(self.error_action, Some(PlayerErrorAction::PlayWithoutVpn))
    }

    #[must_use]
    pub(crate) const fn screenshot_controls_available(&self) -> bool {
        self.can_embed
            && self.preferences.capture.show_buttons
            && self.capture_capabilities.screenshots
    }

    #[must_use]
    pub(crate) const fn clipboard_controls_available(&self) -> bool {
        self.can_embed
            && self.preferences.capture.show_buttons
            && self.capture_capabilities.clipboard
    }

    #[must_use]
    pub(crate) const fn recording_controls_available(&self) -> bool {
        self.can_embed
            && (self.preferences.capture.show_buttons || self.recording.is_active())
            && self.capture_capabilities.recording
    }

    pub(crate) fn set_capture_note_info(&mut self, message: impl Into<String>) {
        self.capture_note = Some(CaptureNote::Info(message.into()));
    }

    pub(crate) fn set_capture_note_error(&mut self, message: impl Into<String>) {
        self.capture_note = Some(CaptureNote::Error(message.into()));
    }

    pub(crate) fn clear_capture_note(&mut self) {
        self.capture_note = None;
    }

    pub(crate) fn set_feedback(&mut self, text: impl Into<String>) {
        self.feedback = Some(PlayerFeedback::new(text));
    }

    pub(crate) fn clear_feedback(&mut self) {
        self.feedback = None;
    }

    pub(crate) const fn clear_sleep_timer(&mut self) {
        self.sleep_timer = None;
    }
}

impl Default for PlayerUiState {
    /// Untitled player; see [`PlayerUiState::new`] for the defaults.
    fn default() -> Self {
        Self::new(String::new())
    }
}
