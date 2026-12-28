use std::time::{Duration, Instant};

use gpui_kit::component::WindowExt as _;
use gpui_kit::{Context, Window};

use super::super::app::VistoraView;
use super::super::app_helpers::{
    apply_seek_drag, external_handoff_should_close_player, resolve_player_return_page,
    seek_step_feedback,
};
use super::super::navigation::Page;
use super::super::player_backend::{PlayerLoopAction, TrackSelection};
use super::super::player_shell::{ChromePhase, HoldClick, HoldInput};
use super::super::services::player_audio;
use super::super::state::player_ui_state::{
    AUDIO_DEVICE_GONE_MESSAGE, AUDIO_PRESET_DELETED_NOTE, AUDIO_PRESET_MISSING_NOTE,
    ActiveSleepTimer, AudioEffects, AudioEffectsCommand, AudioOutputDeviceSelection,
    BookmarkAddOutcome, BookmarkSourceKey, FrameStepDirection, PlayerCommand, PlayerMenu,
    SeekDragEvent, SeekMode, ShuttleAction, SleepTimerAction, SleepTimerBoundaryOutcome,
    SleepTimerBoundaryState, SleepTimerChoice, SleepTimerEffect, SleepTimerTick, SleepTimerUi,
    TrackId, VideoAdjustControl, WHEEL_VOLUME_STEP, adjust_audio_effect, adjust_video_control,
    audio_device_selection_available, bookmark_source_key, current_chapter_index, display_fraction,
    feedback_duration, feedback_should_clear, format_clock, format_speed_label,
    next_chapter_target, next_stereo_mode, next_subtitle_ass_override,
    next_subtitle_background_color, next_subtitle_outline_px, next_subtitle_position,
    next_subtitle_shadow_px, next_subtitle_text_color, next_video_aspect, next_video_crop,
    next_video_deinterlace, next_video_flip, next_video_rotation, next_video_zoom,
    prev_chapter_target, sanitize_custom_audio_filters, sanitize_custom_video_filters,
    seek_controls_enabled, shuttle_feedback, shuttle_transition, sleep_timer_at_boundary,
    sleep_timer_effect, sleep_timer_tick, sleep_timer_wake_delay, validate_audio_filter_chain,
    validate_filter_chain, volume_after_step,
};
use super::capture::CaptureUiCommand;

enum TransportCommand {
    TogglePlay,
    SeekTo(f64),
    SeekBy(f64),
    SeekDrag(SeekDragEvent),
    SetVolume(f32),
    ToggleMute,
    SetSpeed(f32),
    ToggleRepeatFile,
    FrameStep(FrameStepDirection),
    Shuttle(ShuttleAction),
    PrevChapter,
    NextChapter,
    GoToTime(f64),
    Wheel { delta_x: f32, delta_y: f32 },
}

enum GoToTimeCommand {
    Open,
    Close,
    Submit,
}

enum SubtitleTransportCommand {
    ToggleSubtitles,
    SelectTrack(Option<TrackId>),
    SelectSecondaryTrack(Option<TrackId>),
    AdjustOffset(f64),
    CycleSize,
}

enum SubtitleStyleCommand {
    TextColor,
    Background,
    Position,
    Outline,
    Shadow,
    AssOverride,
    Reset,
}

#[derive(Clone, Copy)]
enum PrefsCommand {
    CycleSpeed,
    CycleAudioTrack,
    ToggleChapterList,
    ToggleOptions,
    ToggleTracks,
    ToggleInfo,
    SetLoopA,
    SetLoopB,
    ClearLoop,
}

#[derive(Clone, Copy)]
enum VideoCommand {
    ToggleMenu,
    CycleAspect,
    CycleCrop,
    CycleZoom,
    CycleRotation,
    CycleFlip,
    CycleDeinterlace,
    ToggleHighQualityScaling,
    Adjust(VideoAdjustControl, f32),
    ApplyCustomFilters,
    Reset,
}

#[derive(Clone, Copy)]
enum EpisodeNavCommand {
    CancelUpNext,
    PlayUpNextNow,
    NextEpisode,
    PrevEpisode,
}

enum AudioCommand {
    SelectTrack(usize),
    AdjustDelay(f64),
    ToggleDevicePicker,
    SelectDevice(AudioOutputDeviceSelection),
    CycleVolumeCeiling,
    CycleReplayGain,
    CycleAudioChannels,
    CycleAudioPassthrough,
    PickFile,
}

enum SubtitleSearchCommand {
    Open,
    Close,
    Run,
    Cancel,
    Result(usize),
    OpenSettings,
}

enum SleepTimerCommand {
    Set(SleepTimerChoice),
    Clear,
    CycleAction,
}

enum BookmarkCommand {
    ToggleMenu,
    Add,
    Jump(usize),
    Remove(usize),
}

enum PlayerCommandGroup {
    Transport(TransportCommand),
    GoToTime(GoToTimeCommand),
    SubtitleTransport(SubtitleTransportCommand),
    SubtitleStyle(SubtitleStyleCommand),
    SubtitleSearch(SubtitleSearchCommand),
    SpeedHoldPress,
    SpeedHoldCancel,
    Prefs(PrefsCommand),
    Audio(AudioCommand),
    AudioEffects(AudioEffectsCommand),
    EpisodeNav(EpisodeNavCommand),
    SleepTimer(SleepTimerCommand),
    Bookmarks(BookmarkCommand),
    Video(VideoCommand),
    Capture(CaptureUiCommand),
    PickSubtitleFile,
    OpenEpisodes,
    Fullscreen,
    Expand,
    CloseMenu,
    Close,
    Back,
    Escape,
    Retry,
    OpenExternal,
}

impl PlayerCommandGroup {
    #[expect(
        clippy::too_many_lines,
        reason = "flat command mapping keeps every PlayerCommand variant routed in one place"
    )]
    fn from_command(command: PlayerCommand) -> Option<Self> {
        Some(match command {
            PlayerCommand::HoldSpeedPress => Self::SpeedHoldPress,
            PlayerCommand::HoldSpeedCancel => Self::SpeedHoldCancel,
            PlayerCommand::TogglePlay => Self::Transport(TransportCommand::TogglePlay),
            PlayerCommand::SeekTo(secs) => Self::Transport(TransportCommand::SeekTo(secs)),
            PlayerCommand::SeekBy(delta) => Self::Transport(TransportCommand::SeekBy(delta)),
            PlayerCommand::SeekHover(_) => return None,
            PlayerCommand::SeekDrag(event) => Self::Transport(TransportCommand::SeekDrag(event)),
            PlayerCommand::SetVolume(volume) => {
                Self::Transport(TransportCommand::SetVolume(volume))
            }
            PlayerCommand::ToggleMute => Self::Transport(TransportCommand::ToggleMute),
            PlayerCommand::ToggleSubtitles => {
                Self::SubtitleTransport(SubtitleTransportCommand::ToggleSubtitles)
            }
            PlayerCommand::SelectSubtitleTrack(track_id) => {
                Self::SubtitleTransport(SubtitleTransportCommand::SelectTrack(track_id))
            }
            PlayerCommand::SelectSecondarySubtitleTrack(track_id) => {
                Self::SubtitleTransport(SubtitleTransportCommand::SelectSecondaryTrack(track_id))
            }
            PlayerCommand::AdjustSubtitleOffset(delta) => {
                Self::SubtitleTransport(SubtitleTransportCommand::AdjustOffset(delta))
            }
            PlayerCommand::CycleSubtitleSize => {
                Self::SubtitleTransport(SubtitleTransportCommand::CycleSize)
            }
            PlayerCommand::CycleSubtitleTextColor => {
                Self::SubtitleStyle(SubtitleStyleCommand::TextColor)
            }
            PlayerCommand::CycleSubtitleBackground => {
                Self::SubtitleStyle(SubtitleStyleCommand::Background)
            }
            PlayerCommand::CycleSubtitlePosition => {
                Self::SubtitleStyle(SubtitleStyleCommand::Position)
            }
            PlayerCommand::CycleSubtitleOutline => {
                Self::SubtitleStyle(SubtitleStyleCommand::Outline)
            }
            PlayerCommand::CycleSubtitleShadow => Self::SubtitleStyle(SubtitleStyleCommand::Shadow),
            PlayerCommand::CycleSubtitleAssOverride => {
                Self::SubtitleStyle(SubtitleStyleCommand::AssOverride)
            }
            PlayerCommand::ResetSubtitleStyle => Self::SubtitleStyle(SubtitleStyleCommand::Reset),
            PlayerCommand::OpenSubtitleSearch => Self::SubtitleSearch(SubtitleSearchCommand::Open),
            PlayerCommand::CloseSubtitleSearch => {
                Self::SubtitleSearch(SubtitleSearchCommand::Close)
            }
            PlayerCommand::RunSubtitleSearch => Self::SubtitleSearch(SubtitleSearchCommand::Run),
            PlayerCommand::CancelSubtitleSearch => {
                Self::SubtitleSearch(SubtitleSearchCommand::Cancel)
            }
            PlayerCommand::SubtitleSearchResult(index) => {
                Self::SubtitleSearch(SubtitleSearchCommand::Result(index))
            }
            PlayerCommand::OpenSubtitleSettings => {
                Self::SubtitleSearch(SubtitleSearchCommand::OpenSettings)
            }
            PlayerCommand::CycleSpeed => Self::Prefs(PrefsCommand::CycleSpeed),
            PlayerCommand::SetSpeed(speed) => Self::Transport(TransportCommand::SetSpeed(speed)),
            PlayerCommand::ToggleRepeatFile => Self::Transport(TransportCommand::ToggleRepeatFile),
            PlayerCommand::FrameStep(direction) => {
                Self::Transport(TransportCommand::FrameStep(direction))
            }
            PlayerCommand::Shuttle(action) => Self::Transport(TransportCommand::Shuttle(action)),
            PlayerCommand::PrevChapter => Self::Transport(TransportCommand::PrevChapter),
            PlayerCommand::NextChapter => Self::Transport(TransportCommand::NextChapter),
            PlayerCommand::GoToTime(secs) => Self::Transport(TransportCommand::GoToTime(secs)),
            PlayerCommand::OpenGoToTime => Self::GoToTime(GoToTimeCommand::Open),
            PlayerCommand::CloseGoToTime => Self::GoToTime(GoToTimeCommand::Close),
            PlayerCommand::SubmitGoToTime => Self::GoToTime(GoToTimeCommand::Submit),
            PlayerCommand::Wheel { delta_x, delta_y } => {
                Self::Transport(TransportCommand::Wheel { delta_x, delta_y })
            }
            PlayerCommand::CycleAudioTrack => Self::Prefs(PrefsCommand::CycleAudioTrack),
            PlayerCommand::SelectAudioTrack(index) => Self::Audio(AudioCommand::SelectTrack(index)),
            PlayerCommand::AdjustAudioDelay(delta) => Self::Audio(AudioCommand::AdjustDelay(delta)),
            PlayerCommand::ToggleAudioDevicePicker => Self::Audio(AudioCommand::ToggleDevicePicker),
            PlayerCommand::SelectAudioDevice(device) => {
                Self::Audio(AudioCommand::SelectDevice(device))
            }
            PlayerCommand::CycleVolumeCeiling => Self::Audio(AudioCommand::CycleVolumeCeiling),
            PlayerCommand::CycleReplayGain => Self::Audio(AudioCommand::CycleReplayGain),
            PlayerCommand::CycleAudioChannels => Self::Audio(AudioCommand::CycleAudioChannels),
            PlayerCommand::CycleAudioPassthrough => {
                Self::Audio(AudioCommand::CycleAudioPassthrough)
            }
            PlayerCommand::PickAudioFile => Self::Audio(AudioCommand::PickFile),
            PlayerCommand::AudioEffects(command) => Self::AudioEffects(command),
            PlayerCommand::ToggleChapterList => Self::Prefs(PrefsCommand::ToggleChapterList),
            PlayerCommand::ToggleOptions => Self::Prefs(PrefsCommand::ToggleOptions),
            PlayerCommand::ToggleTracks => Self::Prefs(PrefsCommand::ToggleTracks),
            PlayerCommand::ToggleInfo => Self::Prefs(PrefsCommand::ToggleInfo),
            PlayerCommand::SetLoopA => Self::Prefs(PrefsCommand::SetLoopA),
            PlayerCommand::SetLoopB => Self::Prefs(PrefsCommand::SetLoopB),
            PlayerCommand::ClearLoop => Self::Prefs(PrefsCommand::ClearLoop),
            PlayerCommand::ToggleVideoAdjustments => Self::Video(VideoCommand::ToggleMenu),
            PlayerCommand::CycleVideoAspect => Self::Video(VideoCommand::CycleAspect),
            PlayerCommand::CycleVideoCrop => Self::Video(VideoCommand::CycleCrop),
            PlayerCommand::CycleVideoZoom => Self::Video(VideoCommand::CycleZoom),
            PlayerCommand::CycleVideoRotation => Self::Video(VideoCommand::CycleRotation),
            PlayerCommand::CycleVideoFlip => Self::Video(VideoCommand::CycleFlip),
            PlayerCommand::CycleVideoDeinterlace => Self::Video(VideoCommand::CycleDeinterlace),
            PlayerCommand::ToggleVideoHighQualityScaling => {
                Self::Video(VideoCommand::ToggleHighQualityScaling)
            }
            PlayerCommand::AdjustVideo(control, delta) => {
                Self::Video(VideoCommand::Adjust(control, delta))
            }
            PlayerCommand::ApplyVideoCustomFilters => Self::Video(VideoCommand::ApplyCustomFilters),
            PlayerCommand::ResetVideoAdjustments => Self::Video(VideoCommand::Reset),
            PlayerCommand::TakeScreenshot => Self::Capture(CaptureUiCommand::Screenshot),
            PlayerCommand::CopyFrame => Self::Capture(CaptureUiCommand::CopyFrame),
            PlayerCommand::ToggleRecording => Self::Capture(CaptureUiCommand::ToggleRecording),
            PlayerCommand::CancelUpNext => Self::EpisodeNav(EpisodeNavCommand::CancelUpNext),
            PlayerCommand::PlayUpNextNow => Self::EpisodeNav(EpisodeNavCommand::PlayUpNextNow),
            PlayerCommand::NextEpisode => Self::EpisodeNav(EpisodeNavCommand::NextEpisode),
            PlayerCommand::PrevEpisode => Self::EpisodeNav(EpisodeNavCommand::PrevEpisode),
            PlayerCommand::SetSleepTimer(choice) => {
                Self::SleepTimer(SleepTimerCommand::Set(choice))
            }
            PlayerCommand::ClearSleepTimer => Self::SleepTimer(SleepTimerCommand::Clear),
            PlayerCommand::CycleSleepTimerAction => {
                Self::SleepTimer(SleepTimerCommand::CycleAction)
            }
            PlayerCommand::ToggleBookmarks => Self::Bookmarks(BookmarkCommand::ToggleMenu),
            PlayerCommand::AddBookmark => Self::Bookmarks(BookmarkCommand::Add),
            PlayerCommand::JumpBookmark(index) => Self::Bookmarks(BookmarkCommand::Jump(index)),
            PlayerCommand::RemoveBookmark(index) => Self::Bookmarks(BookmarkCommand::Remove(index)),
            PlayerCommand::PickSubtitleFile => Self::PickSubtitleFile,
            PlayerCommand::OpenEpisodes => Self::OpenEpisodes,
            PlayerCommand::Fullscreen => Self::Fullscreen,
            PlayerCommand::Expand => Self::Expand,
            PlayerCommand::CloseMenu => Self::CloseMenu,
            PlayerCommand::Close => Self::Close,
            PlayerCommand::Back => Self::Back,
            PlayerCommand::Escape => Self::Escape,
            PlayerCommand::Retry => Self::Retry,
            PlayerCommand::OpenExternal => Self::OpenExternal,
        })
    }
}

impl VistoraView {
    #[expect(
        clippy::too_many_lines,
        reason = "player command dispatch groups transport, subtitle, menu, and search commands together"
    )]
    pub(crate) fn handle_player_command(
        &mut self,
        command: PlayerCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_sheet(cx) {
            if matches!(&command, PlayerCommand::Escape) {
                window.close_sheet(cx);
                cx.notify();
            }
            return;
        }
        if let PlayerCommand::SeekHover(fraction) = &command {
            let hover = (*fraction)
                .filter(|value| value.is_finite())
                .map(|value| value.clamp(0.0, 1.0));
            let changed = self.player_ctl.seek_hover != hover;
            if changed || (hover.is_some() && self.player_ctl.last_seek_preview.is_none()) {
                self.player_ctl.seek_hover = hover;
                self.update_seek_preview(hover, window.scale_factor(), cx);
                cx.notify();
            }
            return;
        }
        tracing::debug!("player command {command:?}");
        if matches!(&command, PlayerCommand::Expand | PlayerCommand::Fullscreen)
            && self.header_search_focused(window, cx)
        {
            self.dismiss_header_search(window, cx);
        }
        let countdown_visible_before = self.sleep_timer_countdown_visible();
        let now = Instant::now();
        if !self.player_ctl.admit_command(&command, now) {
            tracing::debug!("debounced duplicate {command:?}");
            return;
        }
        if self.page == Page::Player {
            self.wake_player_controls(now, cx);
        }
        let Some(group) = PlayerCommandGroup::from_command(command) else {
            return;
        };
        match group {
            PlayerCommandGroup::Transport(command) => {
                self.player_command_transport(command, window, cx);
            }
            PlayerCommandGroup::GoToTime(command) => {
                self.player_command_goto_time(command, window, cx);
            }
            PlayerCommandGroup::SubtitleTransport(command) => {
                self.player_command_subtitle_transport(command, cx);
            }
            PlayerCommandGroup::SubtitleStyle(command) => {
                self.player_command_subtitle_style(command, cx);
            }
            PlayerCommandGroup::SubtitleSearch(command) => match command {
                SubtitleSearchCommand::Open => {
                    self.open_player_subtitle_search(window, cx);
                }
                SubtitleSearchCommand::Close => {
                    self.close_player_subtitle_search(window, cx);
                }
                SubtitleSearchCommand::Run => {
                    self.start_player_subtitle_search(window, cx);
                }
                SubtitleSearchCommand::Cancel => {
                    self.cancel_player_subtitle_search(window, cx);
                }
                SubtitleSearchCommand::Result(index) => {
                    self.download_player_subtitle_result(index, window, cx);
                }
                SubtitleSearchCommand::OpenSettings => {
                    self.open_player_subtitle_settings(window, cx);
                }
            },
            PlayerCommandGroup::SpeedHoldPress => {
                self.press_player_speed_hold(HoldInput::Pointer, cx);
            }
            PlayerCommandGroup::SpeedHoldCancel => self.interrupt_player_speed_hold(cx),
            PlayerCommandGroup::Prefs(command) => self.player_command_prefs(command, cx),
            PlayerCommandGroup::Audio(command) => self.player_command_audio(command, cx),
            PlayerCommandGroup::AudioEffects(command) => {
                self.player_command_audio_effects(command, window, cx);
            }
            PlayerCommandGroup::EpisodeNav(command) => {
                self.player_command_episode_nav(command, window, cx);
            }
            PlayerCommandGroup::SleepTimer(command) => {
                self.player_command_sleep_timer(command, cx);
            }
            PlayerCommandGroup::Bookmarks(command) => {
                self.player_command_bookmarks(command, cx);
            }
            PlayerCommandGroup::Video(command) => {
                self.player_command_video(command, window, cx);
            }
            PlayerCommandGroup::Capture(command) => {
                self.player_command_capture(command, cx);
            }
            PlayerCommandGroup::PickSubtitleFile => Self::pick_player_subtitle_file(cx),
            PlayerCommandGroup::OpenEpisodes => self.open_player_episodes(window, cx),
            PlayerCommandGroup::Fullscreen => self.player_command_fullscreen(window, cx),
            PlayerCommandGroup::Expand => {
                if self.player_ctl.backend.is_mounted() {
                    self.page = Page::Player;
                    self.claim_player_root_focus(window, cx);
                }
            }
            PlayerCommandGroup::CloseMenu => {
                self.close_player_menus(cx);
                self.refresh_sleep_timer_countdown_if_changed(countdown_visible_before, cx);
                return;
            }
            PlayerCommandGroup::Close => {
                self.close_player(cx);
            }
            PlayerCommandGroup::Back => {
                if self.player_ctl.player_fullscreen {
                    self.set_player_fullscreen(window, false);
                } else {
                    let return_page =
                        resolve_player_return_page(self.player_ctl.take_return_page());
                    self.close_player(cx);
                    self.page = return_page;
                }
            }
            PlayerCommandGroup::Escape => {
                if self.player_ctl.ui.goto_time_open {
                    self.close_player_goto_time(window, cx);
                    self.refresh_sleep_timer_countdown_if_changed(countdown_visible_before, cx);
                    return;
                }
                if self.player_ctl.ui.subtitle_search.open {
                    self.close_player_subtitle_search(window, cx);
                    self.refresh_sleep_timer_countdown_if_changed(countdown_visible_before, cx);
                    return;
                }
                if self.close_player_menus(cx) {
                    self.refresh_sleep_timer_countdown_if_changed(countdown_visible_before, cx);
                    return;
                }
                if self.player_ctl.up_next_pending.is_some() || self.player_ctl.ui.up_next.is_some()
                {
                    self.clear_up_next();
                    self.trigger_sleep_timer_at_stop(cx);
                } else if self.player_ctl.player_fullscreen {
                    self.set_player_fullscreen(window, false);
                }
            }
            PlayerCommandGroup::Retry => {
                if !self.retry_player_playback(window, cx) {
                    self.player_ctl.ui.clear_error_for_retry();
                    self.player_ctl.backend.retry(cx);
                }
            }
            PlayerCommandGroup::OpenExternal => self.player_command_open_external(cx),
        }
        self.sync_player_menu(cx);
        self.refresh_sleep_timer_countdown_if_changed(countdown_visible_before, cx);
        self.sync_system_integration();
        cx.notify();
    }

    fn close_player_menus(&mut self, cx: &mut Context<Self>) -> bool {
        let had_subtitle_search = self.player_ctl.ui.subtitle_search.open;
        self.reset_player_subtitle_search();
        if !self.player_ctl.ui.close_menus() {
            if had_subtitle_search {
                self.sync_player_menu(cx);
                cx.notify();
            }
            return had_subtitle_search;
        }
        self.sync_player_menu(cx);
        cx.notify();
        true
    }

    pub(crate) fn wake_player_controls(&mut self, now: Instant, cx: &mut Context<Self>) {
        self.player_ctl.last_pointer_activity = now;
        let hidden = self.player_ctl.ui.chrome_progress <= 0.0
            && match self.player_ctl.chrome_phase {
                ChromePhase::Hidden => true,
                ChromePhase::Animating { to, .. } => to <= 0.0,
                ChromePhase::Visible => false,
            };
        if hidden {
            self.player_ctl.chrome_phase = ChromePhase::Visible;
            self.player_ctl.ui.chrome_progress = 1.0;
            self.sync_player_controls_inset(cx);
        }
    }

    fn pick_player_subtitle_file(cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Load subtitle".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = receiver.await;
            let path = match result {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    let _ = this.update(cx, |view, cx| {
                        view.player_ctl.ui.subtitle_note =
                            Some(format!("Couldn’t open the subtitle picker: {error}"));
                        view.sync_player_menu(cx);
                        cx.notify();
                    });
                    return;
                }
            };
            let Some(path) = path else { return };
            let _ = this.update(cx, |view, cx| {
                let _ = view.load_subtitle_path(&path, cx);
            });
        })
        .detach();
    }

    fn player_command_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.page, Page::Player) && self.player_ctl.backend.is_mounted() {
            self.page = Page::Player;
            self.claim_player_root_focus(window, cx);
        } else {
            self.set_player_fullscreen(window, !self.player_ctl.player_fullscreen);
            if matches!(self.page, Page::Player) {
                self.claim_player_root_focus(window, cx);
            }
        }
    }

    fn claim_player_root_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.profiles_ctl.pin_locked()
            && !self.palette_ctl.palette.is_open()
            && !self.header_search_focused(window, cx)
        {
            self.focus.focus(window, cx);
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "transport dispatch owns seek, wheel, speed, repeat, frame, shuttle, and chapter actions in one place"
    )]
    fn player_command_transport(
        &mut self,
        command: TransportCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            TransportCommand::TogglePlay => {
                match self.player_ctl.speed_hold.release_click() {
                    HoldClick::Restore(previous) => {
                        self.restore_player_speed(previous, cx);
                        return;
                    }
                    HoldClick::Swallow => return,
                    HoldClick::Toggle => {}
                }
                if self.player_ctl.backend.progressive_at_end() {
                    self.player_ctl.ui.playing = true;
                    let _ = self.seek_progressive_stream(0.0, cx);
                } else {
                    let to_play = self.player_ctl.ui.toggle_play();
                    if to_play {
                        self.player_ctl.backend.play(cx);
                    } else {
                        self.player_ctl.backend.pause(cx);
                    }
                }
            }
            TransportCommand::SeekTo(secs) => {
                self.player_ctl.seek_run.reset();
                let mode = self.player_ctl.ui.seek_mode();
                if !self.seek_progressive_stream(secs, cx) {
                    self.player_ctl.backend.seek(secs, mode, cx);
                    self.player_ctl.ui.seek_to(secs);
                }
            }
            TransportCommand::SeekBy(delta) => {
                if self.seek_player_by(delta, cx).is_some() {
                    self.show_player_feedback(seek_step_feedback(delta), cx);
                }
            }
            TransportCommand::SeekDrag(event) => {
                let was_dragging = self.player_ctl.ui.seek_drag.is_some();
                if let Some(secs) = apply_seek_drag(&mut self.player_ctl.ui, event) {
                    self.player_ctl.seek_run.reset();
                    let mode = self.player_ctl.ui.seek_mode();
                    if !self.seek_progressive_stream(secs, cx) {
                        self.player_ctl.backend.seek(secs, mode, cx);
                    }
                }
                if self.player_ctl.ui.seek_drag.is_some() {
                    let drag = self.player_ctl.ui.seek_drag;
                    let fraction = display_fraction(&self.player_ctl.ui, drag);
                    self.update_seek_preview(Some(fraction), window.scale_factor(), cx);
                } else if was_dragging {
                    self.clear_seek_preview(cx);
                    self.player_ctl.seek_hover = None;
                }
            }
            TransportCommand::SetVolume(volume) => {
                self.player_ctl.backend.set_volume(volume, cx);
                self.player_ctl.ui.apply_volume(volume);
            }
            TransportCommand::ToggleMute => {
                self.player_ctl.backend.toggle_mute(cx);
                self.player_ctl.ui.toggle_mute();
            }
            TransportCommand::SetSpeed(speed) => {
                let range = self.player_ctl.backend.capabilities().speed_range();
                let next = range.clamp(speed);
                self.player_ctl.speed_hold.forget();
                self.apply_player_speed(next, cx);
                self.persist_playback_speed(next, cx);
                self.show_player_feedback(
                    format!("Playback speed {}", format_speed_label(next)),
                    cx,
                );
            }
            TransportCommand::ToggleRepeatFile => {
                let transport = self.player_ctl.backend.capabilities().transport();
                if !self.player_ctl.ui.can_embed {
                    return;
                }
                if !transport.repeat_file {
                    self.show_player_feedback("Repeat file needs the native player.", cx);
                    return;
                }
                let enabled = self.player_ctl.toggle_repeat_file();
                self.player_ctl.backend.set_repeat_file(enabled, cx);
                self.show_player_feedback(
                    if enabled {
                        "Repeat file on"
                    } else {
                        "Repeat file off"
                    },
                    cx,
                );
            }
            TransportCommand::FrameStep(direction) => {
                let transport = self.player_ctl.backend.capabilities().transport();
                if !self.player_ctl.ui.can_embed {
                    return;
                }
                if !transport.frame_step {
                    self.show_player_feedback("Frame stepping needs the native player.", cx);
                    return;
                }
                self.player_ctl.backend.frame_step(direction, cx);
                self.player_ctl.ui.playing = false;
                self.player_ctl.ui.buffering = false;
                self.show_player_feedback(
                    match direction {
                        FrameStepDirection::Back => "Previous frame",
                        FrameStepDirection::Forward => "Next frame",
                    },
                    cx,
                );
            }
            TransportCommand::Shuttle(action) => {
                let transport = self.player_ctl.backend.capabilities().transport();
                if !self.player_ctl.ui.can_embed {
                    return;
                }
                if !transport.shuttle {
                    self.show_player_feedback("Shuttle needs the native player.", cx);
                    return;
                }
                let transition = shuttle_transition(
                    action,
                    self.player_ctl.ui.playing,
                    self.player_ctl.ui.speed,
                    transport.speed_range,
                );
                if let Some(speed) = transition.speed {
                    let next = transport.speed_range.clamp(speed);
                    if (self.player_ctl.ui.speed - next).abs() > 0.001 {
                        self.player_ctl.speed_hold.forget();
                        self.apply_player_speed(next, cx);
                        self.persist_playback_speed(next, cx);
                    }
                }
                if let Some(play) = transition.play {
                    self.player_ctl.ui.playing = play;
                    self.player_ctl.ui.buffering = false;
                    if play {
                        self.player_ctl.backend.play(cx);
                    } else {
                        self.player_ctl.backend.pause(cx);
                    }
                }
                if let Some(delta) = transition.seek_delta_secs {
                    let _ = self.seek_player_by(delta, cx);
                }
                self.show_player_feedback(shuttle_feedback(action, &transition), cx);
            }
            command @ (TransportCommand::PrevChapter | TransportCommand::NextChapter) => {
                if !self.player_ctl.ui.can_embed {
                    return;
                }
                let next = matches!(command, TransportCommand::NextChapter);
                let position = self.player_ctl.ui.position_secs;
                let target = if next {
                    next_chapter_target(&self.player_ctl.ui.chapters, position)
                } else {
                    prev_chapter_target(&self.player_ctl.ui.chapters, position)
                };
                let Some(secs) = target else {
                    let message = if self.player_ctl.ui.chapters.is_empty() {
                        "No chapters available."
                    } else if next {
                        "No next chapter."
                    } else {
                        "No previous chapter."
                    };
                    self.show_player_feedback(message, cx);
                    return;
                };
                let mode = self.player_ctl.ui.seek_mode();
                if !self.seek_progressive_stream(secs, cx) {
                    self.player_ctl.backend.seek(secs, mode, cx);
                }
                self.player_ctl.ui.seek_to(secs);
                let feedback = current_chapter_index(&self.player_ctl.ui.chapters, secs)
                    .map_or_else(
                        || format!("Seek to {}", format_clock(secs)),
                        |index| {
                            let title = self.player_ctl.ui.chapters[index].title.trim();
                            if title.is_empty() {
                                format!("Chapter {}", index + 1)
                            } else {
                                format!("Chapter {} · {}", index + 1, title)
                            }
                        },
                    );
                self.show_player_feedback(feedback, cx);
            }
            TransportCommand::GoToTime(secs) => {
                self.player_go_to_time(secs, cx);
            }
            TransportCommand::Wheel { delta_x, delta_y } => {
                if !self.player_ctl.ui.can_embed {
                    return;
                }
                let outcome = self.player_ctl.player_wheel.push(delta_x, delta_y);
                if outcome.seek_steps != 0 && seek_controls_enabled(&self.player_ctl.ui) {
                    let step = self.player_ctl.ui.seek_step_secs();
                    let delta = step * f64::from(outcome.seek_steps);
                    if self.seek_player_by(delta, cx).is_some() {
                        self.show_player_feedback(seek_step_feedback(delta), cx);
                    }
                }
                if outcome.volume_steps != 0 {
                    let steps = f32::from(outcome.volume_steps);
                    let delta = WHEEL_VOLUME_STEP * steps;
                    let target = volume_after_step(self.player_ctl.ui.volume, delta);
                    self.player_ctl.backend.set_volume(target, cx);
                    self.player_ctl.ui.apply_volume(target);
                    self.show_player_feedback(format!("Volume {:.0}%", target * 100.0), cx);
                }
            }
        }
    }

    fn seek_player_by(&mut self, delta: f64, cx: &mut Context<Self>) -> Option<f64> {
        if !delta.is_finite() {
            return None;
        }
        let now = Instant::now();
        let position = self.player_ctl.ui.position_secs;
        let duration = self.player_ctl.ui.duration_secs;
        let target = self
            .player_ctl
            .seek_run
            .step(position, delta, duration, now);
        let mode = self.player_ctl.ui.seek_mode();
        if !self.seek_progressive_stream(target, cx) {
            self.player_ctl.backend.seek(target, mode, cx);
            self.player_ctl.ui.seek_to(target);
        }
        Some(target)
    }

    fn player_go_to_time(&mut self, secs: f64, cx: &mut Context<Self>) {
        if !secs.is_finite() {
            return;
        }
        let target = secs.max(0.0);
        self.player_ctl.seek_run.reset();
        if !self.seek_progressive_stream(target, cx) {
            self.player_ctl.backend.seek(target, SeekMode::Exact, cx);
        }
        self.player_ctl.ui.seek_to(target);
        self.show_player_feedback(format!("Seek to {}", format_clock(target)), cx);
    }

    fn player_command_goto_time(
        &mut self,
        command: GoToTimeCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            GoToTimeCommand::Open => {
                if !self.player_ctl.ui.can_embed || self.player_ctl.ui.goto_time_open {
                    return;
                }
                self.reset_player_subtitle_search();
                self.player_ctl.ui.close_menus();
                self.player_ctl.ui.open_goto_time();
                if let Some(input) = self.player_ctl.goto_time_input.clone() {
                    input.update(cx, |state, cx| state.set_value(String::new(), window, cx));
                }
                self.focus_player_goto_input(window, cx);
                self.sync_player_menu(cx);
                cx.notify();
            }
            GoToTimeCommand::Close => self.close_player_goto_time(window, cx),
            GoToTimeCommand::Submit => {
                if !self.player_ctl.ui.goto_time_open {
                    return;
                }
                let value = self.player_ctl.goto_time_input.as_ref().map_or_else(
                    || self.player_ctl.ui.goto_time_draft.clone(),
                    |input| input.read(cx).value().to_string(),
                );
                self.player_ctl.ui.goto_time_draft = value;
                match self.player_ctl.ui.submit_goto_time() {
                    Ok(target) => {
                        if let Some(input) = self.player_ctl.goto_time_input.clone() {
                            input
                                .update(cx, |state, cx| state.set_value(String::new(), window, cx));
                        }
                        self.focus.focus(window, cx);
                        self.handle_player_command(PlayerCommand::GoToTime(target), window, cx);
                        return;
                    }
                    Err(_) => {
                        self.focus_player_goto_input(window, cx);
                    }
                }
                cx.notify();
            }
        }
    }

    fn close_player_goto_time(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.player_ctl.ui.close_goto_time();
        if let Some(input) = self.player_ctl.goto_time_input.clone() {
            input.update(cx, |state, cx| state.set_value(String::new(), window, cx));
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn focus_player_goto_input(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(input) = self.player_ctl.goto_time_input.as_ref() {
            let handle = gpui_kit::Focusable::focus_handle(input.read(cx), cx);
            handle.focus(window, cx);
            return;
        }
        self.focus.focus(window, cx);
    }

    pub(crate) fn show_player_feedback(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.player_ctl.ui.set_feedback(text);
        self.player_ctl.player_feedback_generation =
            self.player_ctl.player_feedback_generation.wrapping_add(1);
        let generation = self.player_ctl.player_feedback_generation;
        self.player_ctl.player_feedback_task.take();
        let duration = feedback_duration();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(duration).await;
            let _ = this.update(cx, |view, cx| {
                if feedback_should_clear(generation, view.player_ctl.player_feedback_generation) {
                    view.player_ctl.ui.clear_feedback();
                    cx.notify();
                }
            });
        });
        self.player_ctl.player_feedback_task = Some(task);
    }

    fn player_command_subtitle_transport(
        &mut self,
        command: SubtitleTransportCommand,
        cx: &mut Context<Self>,
    ) {
        match command {
            SubtitleTransportCommand::ToggleSubtitles => {
                let enabled = self.player_ctl.toggle_subtitles();
                if enabled && let Some(track_id) = self.player_ctl.ensure_subtitle_track_selected()
                {
                    self.player_ctl.backend.select_track(
                        TrackSelection::Subtitle {
                            track_id: Some(track_id),
                        },
                        cx,
                    );
                }
                self.player_ctl.backend.set_subtitles(enabled, cx);
            }
            SubtitleTransportCommand::SelectTrack(track_id) => {
                let enabled = self.player_ctl.select_subtitle_track(track_id);
                self.player_ctl
                    .backend
                    .select_track(TrackSelection::Subtitle { track_id }, cx);
                self.player_ctl.backend.set_subtitles(enabled, cx);
            }
            SubtitleTransportCommand::SelectSecondaryTrack(track_id) => {
                let enabled = self.player_ctl.select_secondary_subtitle_track(track_id);
                self.player_ctl
                    .backend
                    .select_track(TrackSelection::SecondarySubtitle { track_id }, cx);
                if enabled {
                    self.player_ctl.backend.set_subtitles(true, cx);
                }
            }
            SubtitleTransportCommand::AdjustOffset(delta) => {
                let next = self.player_ctl.adjust_subtitle_offset(delta);
                self.player_ctl.backend.set_subtitle_offset(next, cx);
            }
            SubtitleTransportCommand::CycleSize => {
                let next = self.player_ctl.cycle_subtitle_size();
                self.player_ctl.backend.set_subtitle_size(next, cx);
            }
        }
    }

    fn player_command_subtitle_style(
        &mut self,
        command: SubtitleStyleCommand,
        cx: &mut Context<Self>,
    ) {
        let style = match command {
            SubtitleStyleCommand::TextColor => self.player_ctl.mutate_subtitle_style(|style| {
                style.text_color = next_subtitle_text_color(style.text_color);
            }),
            SubtitleStyleCommand::Background => self.player_ctl.mutate_subtitle_style(|style| {
                style.background_color = next_subtitle_background_color(style.background_color);
            }),
            SubtitleStyleCommand::Position => self.player_ctl.mutate_subtitle_style(|style| {
                style.position = next_subtitle_position(style.position);
            }),
            SubtitleStyleCommand::Outline => self.player_ctl.mutate_subtitle_style(|style| {
                style.outline_px = next_subtitle_outline_px(style.outline_px);
            }),
            SubtitleStyleCommand::Shadow => self.player_ctl.mutate_subtitle_style(|style| {
                style.shadow_px = next_subtitle_shadow_px(style.shadow_px);
            }),
            SubtitleStyleCommand::AssOverride => self.player_ctl.mutate_subtitle_style(|style| {
                style.ass_override = next_subtitle_ass_override(style.ass_override);
            }),
            SubtitleStyleCommand::Reset => self.player_ctl.reset_subtitle_style(),
        };
        self.player_ctl.backend.set_subtitle_style(&style, cx);
    }

    fn player_command_prefs(&mut self, command: PrefsCommand, cx: &mut Context<Self>) {
        match command {
            PrefsCommand::CycleSpeed => {
                let next = self.player_ctl.cycle_speed();
                self.player_ctl.speed_hold.forget();
                self.apply_player_speed(next, cx);
                self.persist_playback_speed(next, cx);
                self.show_player_feedback(
                    format!("Playback speed {}", format_speed_label(next)),
                    cx,
                );
            }
            PrefsCommand::CycleAudioTrack => {
                if let Some(index) = self.player_ctl.cycle_audio_track() {
                    self.player_ctl
                        .backend
                        .select_track(TrackSelection::Audio { index }, cx);
                    self.persist_audio_track(index, cx);
                }
            }
            PrefsCommand::ToggleChapterList => {
                self.reset_player_subtitle_search();
                self.player_ctl.ui.toggle_menu(PlayerMenu::Chapters);
            }
            PrefsCommand::ToggleOptions => {
                self.reset_player_subtitle_search();
                self.player_ctl.ui.toggle_menu(PlayerMenu::Options);
            }
            PrefsCommand::ToggleTracks => {
                self.reset_player_subtitle_search();
                self.player_ctl.ui.toggle_menu(PlayerMenu::Tracks);
            }
            PrefsCommand::ToggleInfo => {
                self.reset_player_subtitle_search();
                self.player_ctl.ui.toggle_menu(PlayerMenu::Info);
            }
            PrefsCommand::SetLoopA | PrefsCommand::SetLoopB => {
                let is_b = matches!(command, PrefsCommand::SetLoopB);
                let (a, b) = self.player_ctl.ui.set_loop_marker(is_b);
                self.player_ctl
                    .backend
                    .apply_loop(PlayerLoopAction::from_markers(a, b), cx);
            }
            PrefsCommand::ClearLoop => {
                self.player_ctl.ui.clear_loop();
                self.player_ctl
                    .backend
                    .apply_loop(PlayerLoopAction::Clear, cx);
            }
        }
    }

    fn player_command_audio(&mut self, command: AudioCommand, cx: &mut Context<Self>) {
        match command {
            AudioCommand::SelectTrack(index) => {
                if self.player_ctl.select_audio_track(index) {
                    self.player_ctl
                        .backend
                        .select_track(TrackSelection::Audio { index }, cx);
                    self.persist_audio_track(index, cx);
                }
            }
            AudioCommand::AdjustDelay(delta) => {
                let next = self.player_ctl.adjust_audio_delay(delta);
                self.player_ctl.backend.set_audio_delay(next, cx);
            }
            AudioCommand::ToggleDevicePicker => {
                self.player_ctl.ui.audio_device_picker_open =
                    !self.player_ctl.ui.audio_device_picker_open;
                self.player_ctl.ui.audio_note = None;
            }
            AudioCommand::SelectDevice(selection) => {
                let selection = selection.sanitized();
                if !audio_device_selection_available(
                    &selection,
                    self.player_ctl.ui.audio_observed.devices.as_deref(),
                ) {
                    self.player_ctl.ui.audio_note = Some(AUDIO_DEVICE_GONE_MESSAGE.to_string());
                    return;
                }
                let stored = self.player_ctl.set_audio_output_device(selection);
                self.player_ctl.ui.audio_device_picker_open = false;
                self.player_ctl.backend.set_audio_device(&stored, cx);
                self.persist_player_audio_preferences(cx);
            }
            AudioCommand::CycleVolumeCeiling => {
                let ceiling = self.player_ctl.cycle_volume_ceiling();
                self.player_ctl.backend.set_volume_ceiling(ceiling, cx);
                self.persist_player_audio_preferences(cx);
            }
            AudioCommand::CycleReplayGain => {
                let mode = self.player_ctl.cycle_replay_gain();
                self.player_ctl.backend.set_replay_gain(mode, cx);
                self.persist_player_audio_preferences(cx);
            }
            AudioCommand::CycleAudioChannels => {
                let layout = self.player_ctl.cycle_audio_channels();
                self.player_ctl.backend.set_audio_channels(layout, cx);
                self.persist_player_audio_preferences(cx);
            }
            AudioCommand::CycleAudioPassthrough => {
                let mode = self.player_ctl.cycle_audio_passthrough();
                self.player_ctl.backend.set_audio_passthrough(mode, cx);
                self.persist_player_audio_preferences(cx);
            }
            AudioCommand::PickFile => Self::pick_player_audio_file(cx),
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "audio effects command dispatch keeps every persisted effect mutation and input sync in one owner"
    )]
    fn player_command_audio_effects(
        &mut self,
        command: AudioEffectsCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            AudioEffectsCommand::ToggleMenu => {
                self.reset_player_subtitle_search();
                self.player_ctl.ui.toggle_menu(PlayerMenu::AudioEffects);
                if self.player_ctl.ui.is_menu_open(PlayerMenu::AudioEffects) {
                    let filters = self.player_ctl.ui.effective_audio_effects().custom_filters;
                    self.player_ctl.ui.audio_filter_draft.clone_from(&filters);
                    self.player_ctl.ui.audio_preset_name_draft.clear();
                    self.player_ctl.ui.audio_effects_note = None;
                    self.sync_player_audio_filter_input(window, cx, filters);
                    self.sync_player_audio_preset_name_input(window, cx, String::new());
                }
            }
            AudioEffectsCommand::ToggleEqualizer => {
                let effects = self.player_ctl.mutate_audio_effects(|effects| {
                    effects.equalizer.enabled = !effects.equalizer.enabled;
                });
                self.commit_player_audio_effects(effects, cx);
            }
            AudioEffectsCommand::ToggleHeadroom => {
                let effects = self.player_ctl.mutate_audio_effects(|effects| {
                    effects.equalizer.headroom = !effects.equalizer.headroom;
                });
                self.commit_player_audio_effects(effects, cx);
            }
            AudioEffectsCommand::SelectPreset(name) => {
                let mut effects = self.player_ctl.ui.effective_audio_effects();
                if let Some(preset) = effects.equalizer.lookup_preset(&name) {
                    effects.equalizer.apply_preset(&preset);
                    let effects = self.player_ctl.ui.set_session_audio_effects(effects);
                    self.player_ctl.ui.audio_effects_note = None;
                    self.commit_player_audio_effects(effects, cx);
                } else {
                    self.player_ctl.ui.audio_effects_note =
                        Some(AUDIO_PRESET_MISSING_NOTE.to_string());
                }
            }
            AudioEffectsCommand::SavePreset => {
                let name = self.player_ctl.ui.audio_preset_name_draft.clone();
                let mut effects = self.player_ctl.ui.effective_audio_effects();
                match effects.equalizer.save_preset(&name) {
                    Ok(saved) => {
                        let effects = self.player_ctl.ui.set_session_audio_effects(effects);
                        self.player_ctl.ui.audio_effects_note = None;
                        self.player_ctl.ui.audio_preset_name_draft.clear();
                        self.sync_player_audio_preset_name_input(window, cx, String::new());
                        tracing::debug!(preset = %saved, "saved equalizer preset");
                        self.commit_player_audio_effects(effects, cx);
                    }
                    Err(error) => {
                        self.player_ctl.ui.audio_effects_note = Some(error.message().to_string());
                    }
                }
            }
            AudioEffectsCommand::DeletePreset(name) => {
                let mut effects = self.player_ctl.ui.effective_audio_effects();
                if effects.equalizer.delete_preset(&name) {
                    let effects = self.player_ctl.ui.set_session_audio_effects(effects);
                    self.player_ctl.ui.audio_effects_note =
                        Some(AUDIO_PRESET_DELETED_NOTE.to_string());
                    self.commit_player_audio_effects(effects, cx);
                } else {
                    self.player_ctl.ui.audio_effects_note =
                        Some(AUDIO_PRESET_MISSING_NOTE.to_string());
                }
            }
            AudioEffectsCommand::ToggleCompressor => {
                let effects = self
                    .player_ctl
                    .mutate_audio_effects(|effects| effects.compressor = !effects.compressor);
                self.commit_player_audio_effects(effects, cx);
            }
            AudioEffectsCommand::ToggleNormalizer => {
                let effects = self
                    .player_ctl
                    .mutate_audio_effects(|effects| effects.normalizer = !effects.normalizer);
                self.commit_player_audio_effects(effects, cx);
            }
            AudioEffectsCommand::ToggleSpatializer => {
                let effects = self
                    .player_ctl
                    .mutate_audio_effects(|effects| effects.spatializer = !effects.spatializer);
                self.commit_player_audio_effects(effects, cx);
            }
            AudioEffectsCommand::CycleStereoMode => {
                let effects = self.player_ctl.mutate_audio_effects(|effects| {
                    effects.stereo_mode = next_stereo_mode(effects.stereo_mode);
                });
                self.commit_player_audio_effects(effects, cx);
            }
            AudioEffectsCommand::TogglePitchCorrection => {
                let effects = self.player_ctl.mutate_audio_effects(|effects| {
                    effects.pitch_correction = !effects.pitch_correction;
                });
                self.commit_player_audio_effects(effects, cx);
            }
            AudioEffectsCommand::Adjust(control, delta) => {
                let effects = self
                    .player_ctl
                    .mutate_audio_effects(|effects| adjust_audio_effect(effects, control, delta));
                self.commit_player_audio_effects(effects, cx);
            }
            AudioEffectsCommand::ApplyCustomFilters => {
                let sanitized =
                    sanitize_custom_audio_filters(&self.player_ctl.ui.audio_filter_draft);
                match validate_audio_filter_chain(&sanitized) {
                    Ok(()) => {
                        let effects = self.player_ctl.mutate_audio_effects(|effects| {
                            effects.custom_filters.clone_from(&sanitized);
                        });
                        self.sync_player_audio_filter_input(window, cx, sanitized);
                        self.commit_player_audio_effects(effects, cx);
                    }
                    Err(error) => {
                        self.player_ctl.ui.audio_effects_note =
                            Some(format!("Custom audio filters were not applied: {error}."));
                    }
                }
            }
            AudioEffectsCommand::Reset => {
                let effects = self.player_ctl.reset_audio_effects();
                self.sync_player_audio_filter_input(window, cx, String::new());
                self.sync_player_audio_preset_name_input(window, cx, String::new());
                self.commit_player_audio_effects(effects, cx);
            }
        }
    }

    fn commit_player_audio_effects(&mut self, effects: AudioEffects, cx: &mut Context<Self>) {
        let effects = self.player_ctl.ui.set_session_audio_effects(effects);
        self.player_ctl.ui.preferences.audio_effects = effects.clone();
        self.player_ctl.backend.set_audio_effects(&effects, cx);
        self.persist_player_audio_effects(cx);
    }

    fn sync_player_audio_filter_input(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        value: String,
    ) {
        let Some(input) = self.player_ctl.audio_filter_input.clone() else {
            return;
        };
        input.update(cx, |state, cx| state.set_value(value, window, cx));
    }

    fn sync_player_audio_preset_name_input(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        value: String,
    ) {
        let Some(input) = self.player_ctl.audio_preset_name_input.clone() else {
            return;
        };
        input.update(cx, |state, cx| state.set_value(value, window, cx));
    }

    fn pick_player_audio_file(cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Load audio file".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = receiver.await;
            let path = match result {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    let _ = this.update(cx, |view, cx| {
                        view.player_ctl.ui.audio_note =
                            Some(format!("Couldn’t open the audio file picker: {error}"));
                        view.sync_player_menu(cx);
                        cx.notify();
                    });
                    return;
                }
            };
            let Some(path) = path else { return };
            let _ = this.update(cx, |view, cx| {
                let path_text = path.to_string_lossy().into_owned();
                match player_audio::validate_external_audio_path(&path_text) {
                    Ok(path) => {
                        view.player_ctl.ui.audio_note = None;
                        view.player_ctl.backend.load_external_audio(&path, cx);
                    }
                    Err(error) => {
                        tracing::warn!(path = %path_text, %error, "external audio file rejected");
                        view.player_ctl.ui.audio_note =
                            Some(format!("Couldn’t load audio: {error}."));
                    }
                }
                view.sync_player_menu(cx);
                cx.notify();
            });
        })
        .detach();
    }

    #[expect(
        clippy::too_many_lines,
        reason = "video command dispatch keeps every adjustment mutation and input sync in one owner"
    )]
    fn player_command_video(
        &mut self,
        command: VideoCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            VideoCommand::ToggleMenu => {
                self.reset_player_subtitle_search();
                self.player_ctl.ui.toggle_menu(PlayerMenu::Video);
                if self.player_ctl.ui.is_menu_open(PlayerMenu::Video) {
                    let filters = self
                        .player_ctl
                        .ui
                        .effective_video_adjustments()
                        .custom_filters;
                    self.player_ctl.ui.video_filter_draft.clone_from(&filters);
                    self.sync_player_video_filter_input(window, cx, filters);
                }
            }
            VideoCommand::CycleAspect => {
                let adjustments = self.player_ctl.mutate_video_adjustments(|video| {
                    video.aspect = next_video_aspect(video.aspect);
                });
                self.player_ctl
                    .backend
                    .set_video_adjustments(&adjustments, cx);
            }
            VideoCommand::CycleCrop => {
                let adjustments = self.player_ctl.mutate_video_adjustments(|video| {
                    video.crop = next_video_crop(video.crop);
                });
                self.player_ctl
                    .backend
                    .set_video_adjustments(&adjustments, cx);
            }
            VideoCommand::CycleZoom => {
                let adjustments = self.player_ctl.mutate_video_adjustments(|video| {
                    video.zoom = next_video_zoom(video.zoom);
                });
                self.player_ctl
                    .backend
                    .set_video_adjustments(&adjustments, cx);
            }
            VideoCommand::CycleRotation => {
                let adjustments = self.player_ctl.mutate_video_adjustments(|video| {
                    video.rotation = next_video_rotation(video.rotation);
                });
                self.player_ctl
                    .backend
                    .set_video_adjustments(&adjustments, cx);
            }
            VideoCommand::CycleFlip => {
                let adjustments = self.player_ctl.mutate_video_adjustments(|video| {
                    video.flip = next_video_flip(video.flip);
                });
                self.player_ctl
                    .backend
                    .set_video_adjustments(&adjustments, cx);
            }
            VideoCommand::CycleDeinterlace => {
                let adjustments = self.player_ctl.mutate_video_adjustments(|video| {
                    video.deinterlace = next_video_deinterlace(video.deinterlace);
                });
                self.player_ctl
                    .backend
                    .set_video_adjustments(&adjustments, cx);
            }
            VideoCommand::ToggleHighQualityScaling => {
                let adjustments = self.player_ctl.mutate_video_adjustments(|video| {
                    video.high_quality_scaling = !video.high_quality_scaling;
                });
                self.player_ctl
                    .backend
                    .set_video_adjustments(&adjustments, cx);
            }
            VideoCommand::Adjust(control, delta) => {
                let adjustments = self.player_ctl.mutate_video_adjustments(|video| {
                    adjust_video_control(video, control, delta);
                });
                self.player_ctl
                    .backend
                    .set_video_adjustments(&adjustments, cx);
            }
            VideoCommand::ApplyCustomFilters => {
                let sanitized =
                    sanitize_custom_video_filters(&self.player_ctl.ui.video_filter_draft);
                match validate_filter_chain(&sanitized) {
                    Ok(()) => {
                        let adjustments =
                            self.player_ctl.set_video_custom_filters(sanitized.clone());
                        self.sync_player_video_filter_input(window, cx, sanitized);
                        self.player_ctl
                            .backend
                            .set_video_adjustments(&adjustments, cx);
                    }
                    Err(error) => {
                        self.player_ctl.ui.video_note =
                            Some(format!("Custom filters were not applied: {error}."));
                    }
                }
            }
            VideoCommand::Reset => {
                let adjustments = self.player_ctl.reset_video_adjustments();
                self.sync_player_video_filter_input(window, cx, String::new());
                self.player_ctl
                    .backend
                    .set_video_adjustments(&adjustments, cx);
            }
        }
    }

    fn sync_player_video_filter_input(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        value: String,
    ) {
        let Some(input) = self.player_ctl.video_filter_input.clone() else {
            return;
        };
        input.update(cx, |state, cx| state.set_value(value, window, cx));
    }

    fn player_command_episode_nav(
        &mut self,
        command: EpisodeNavCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            EpisodeNavCommand::CancelUpNext => {
                if self.player_ctl.up_next_pending.is_some() || self.player_ctl.ui.up_next.is_some()
                {
                    self.clear_up_next();
                    self.trigger_sleep_timer_at_stop(cx);
                }
            }
            EpisodeNavCommand::PlayUpNextNow => self.fire_up_next(window, cx),
            EpisodeNavCommand::NextEpisode => {
                if self.player_ctl.ui.has_next_episode {
                    self.navigate_episode(true, window, cx);
                } else if let Some(media) = &self.player_ctl.player_media {
                    self.set_status(format!("No next episode listed for “{}”", media.title), cx);
                }
            }
            EpisodeNavCommand::PrevEpisode => {
                if self.player_ctl.ui.has_prev_episode {
                    self.navigate_episode(false, window, cx);
                } else if let Some(media) = &self.player_ctl.player_media {
                    self.set_status(
                        format!("No previous episode listed for “{}”", media.title),
                        cx,
                    );
                }
            }
        }
    }

    fn player_command_open_external(&mut self, cx: &mut Context<Self>) {
        let media = self.player_ctl.player_media.clone();
        let has_target = media
            .as_ref()
            .is_some_and(|media| media.play_target.is_some());
        if external_handoff_should_close_player(
            media.is_some(),
            has_target,
            self.player_ctl.external_launch_in_progress,
        ) {
            self.player_ctl
                .stash_fallback_position(media.is_some(), self.player_ctl.ui.position_secs);
            let return_page = resolve_player_return_page(self.player_ctl.take_return_page());
            self.persist_player_volume_muted(cx);
            self.page = return_page;
        }
        if let Some(media) = media {
            self.play_external(&media, cx);
        }
    }

    pub(crate) fn sync_sleep_timer_view(&mut self) {
        let view = self.player_ctl.sleep_timer_active.as_ref().map(|active| {
            (
                SleepTimerUi::from_active(active, Instant::now()),
                active.action,
            )
        });
        match view {
            Some((timer, action)) => {
                self.player_ctl.ui.sleep_timer = Some(timer);
                self.player_ctl.ui.sleep_timer_action = action;
            }
            None => self.player_ctl.ui.sleep_timer = None,
        }
    }

    pub(crate) fn sleep_timer_countdown_visible(&self) -> bool {
        self.page == Page::Player
            && self.player_ctl.ui.is_menu_open(PlayerMenu::Options)
            && self.player_ctl.ui.can_embed
            && self.player_ctl.ui.sleep_timer_available
    }

    fn refresh_sleep_timer_countdown_if_changed(
        &mut self,
        was_visible: bool,
        cx: &mut Context<Self>,
    ) {
        if self.sleep_timer_countdown_visible() != was_visible {
            self.refresh_sleep_timer_task(cx);
        }
    }

    pub(crate) fn refresh_sleep_timer_task(&mut self, cx: &mut Context<Self>) {
        let Some(active) = self.player_ctl.sleep_timer_active.clone() else {
            self.cancel_sleep_timer_task();
            return;
        };
        if self.sleep_timer_countdown_visible() {
            self.player_ctl.ui.sleep_timer =
                Some(SleepTimerUi::from_active(&active, Instant::now()));
            self.player_ctl.ui.sleep_timer_action = active.action;
        }
        self.schedule_sleep_timer(cx);
    }

    fn cancel_sleep_timer_task(&mut self) {
        self.player_ctl.sleep_timer_task = None;
        self.player_ctl.sleep_timer_generation =
            self.player_ctl.sleep_timer_generation.wrapping_add(1);
    }

    fn schedule_sleep_timer(&mut self, cx: &mut Context<Self>) {
        self.cancel_sleep_timer_task();
        let Some(active) = self.player_ctl.sleep_timer_active.clone() else {
            return;
        };
        let countdown_visible = self.sleep_timer_countdown_visible();
        let Some(delay) = sleep_timer_wake_delay(&active, Instant::now(), countdown_visible) else {
            return;
        };
        let generation = self.player_ctl.sleep_timer_generation;
        let task = cx.spawn(async move |this, cx| {
            let mut wake = delay;
            loop {
                cx.background_executor().timer(wake).await;
                let next = this
                    .update(cx, |view, cx| view.tick_sleep_timer(generation, cx))
                    .ok()
                    .flatten();
                let Some(next) = next else {
                    break;
                };
                wake = next;
            }
        });
        self.player_ctl.sleep_timer_task = Some(task);
    }

    pub(crate) fn tick_sleep_timer(
        &mut self,
        generation: u64,
        cx: &mut Context<Self>,
    ) -> Option<Duration> {
        if self.player_ctl.sleep_timer_generation != generation {
            return None;
        }
        let now = Instant::now();
        match sleep_timer_tick(self.player_ctl.sleep_timer_active.as_ref(), now) {
            SleepTimerTick::Idle | SleepTimerTick::EventOnly => None,
            SleepTimerTick::Due => {
                self.expire_sleep_timer(cx);
                None
            }
            SleepTimerTick::Remaining(secs) => {
                let countdown_visible = self.sleep_timer_countdown_visible();
                let next = {
                    let active = self.player_ctl.sleep_timer_active.as_ref()?;
                    sleep_timer_wake_delay(active, now, countdown_visible)?
                };
                if countdown_visible {
                    if let Some(timer) = self.player_ctl.ui.sleep_timer.as_mut() {
                        timer.remaining_secs = Some(secs);
                    }
                    cx.notify();
                }
                Some(next)
            }
        }
    }

    pub(crate) fn expire_sleep_timer(&mut self, cx: &mut Context<Self>) {
        self.cancel_sleep_timer_task();
        let Some(active) = self.player_ctl.sleep_timer_active.take() else {
            self.player_ctl.ui.sleep_timer = None;
            return;
        };
        self.player_ctl.ui.sleep_timer = None;
        self.apply_sleep_timer_action(active.action, cx);
    }

    fn apply_sleep_timer_action(&mut self, action: SleepTimerAction, cx: &mut Context<Self>) {
        match sleep_timer_effect(action, self.player_ctl.ui.playing) {
            SleepTimerEffect::Pause { was_playing } => {
                if was_playing {
                    self.player_ctl.backend.pause(cx);
                }
                self.player_ctl.ui.playing = false;
                self.player_ctl.ui.buffering = false;
                self.show_player_feedback(
                    if was_playing {
                        "Sleep timer · playback paused"
                    } else {
                        "Sleep timer · already paused"
                    },
                    cx,
                );
            }
            SleepTimerEffect::Quit => self.quit_vistora(cx),
        }
        self.sync_player_menu(cx);
        cx.notify();
    }

    pub(crate) fn trigger_sleep_timer_boundary(&mut self, cx: &mut Context<Self>) -> bool {
        let boundary = SleepTimerBoundaryState {
            has_next_episode: self.player_ctl.ui.has_next_episode,
            autoplay_enabled: self.page == Page::Player
                && self.settings_ctl.settings.autoplay_next_episode,
            up_next_pending: self.player_ctl.up_next_pending.is_some()
                || self.player_ctl.ui.up_next.is_some(),
        };
        self.trigger_sleep_timer_at_boundary_state(boundary, cx)
    }

    pub(crate) fn trigger_sleep_timer_at_stop(&mut self, cx: &mut Context<Self>) -> bool {
        self.trigger_sleep_timer_at_boundary_state(SleepTimerBoundaryState::default(), cx)
    }

    fn trigger_sleep_timer_at_boundary_state(
        &mut self,
        boundary: SleepTimerBoundaryState,
        cx: &mut Context<Self>,
    ) -> bool {
        match sleep_timer_at_boundary(self.player_ctl.sleep_timer_active.as_ref(), boundary) {
            SleepTimerBoundaryOutcome::Idle | SleepTimerBoundaryOutcome::Keep => false,
            SleepTimerBoundaryOutcome::Fire { action } => {
                let _ = self.player_ctl.sleep_timer_active.take();
                self.cancel_sleep_timer_task();
                self.player_ctl.ui.sleep_timer = None;
                self.apply_sleep_timer_action(action, cx);
                true
            }
        }
    }

    fn player_command_sleep_timer(&mut self, command: SleepTimerCommand, cx: &mut Context<Self>) {
        if !self.player_ctl.ui.sleep_timer_available || !self.player_ctl.ui.can_embed {
            return;
        }
        match command {
            SleepTimerCommand::Set(choice) => {
                let now = Instant::now();
                let action = self.player_ctl.ui.sleep_timer_action;
                let Some(active) = ActiveSleepTimer::start(choice, action, now) else {
                    return;
                };
                let choice = active.choice;
                self.player_ctl.sleep_timer_active = Some(active.clone());
                self.player_ctl.ui.sleep_timer = Some(SleepTimerUi::from_active(&active, now));
                self.schedule_sleep_timer(cx);
                self.show_player_feedback(format!("Sleep timer · {}", choice.display_label()), cx);
            }
            SleepTimerCommand::Clear => {
                if self.player_ctl.sleep_timer_active.is_none() {
                    return;
                }
                self.player_ctl.clear_sleep_timer();
                self.show_player_feedback("Sleep timer cleared", cx);
            }
            SleepTimerCommand::CycleAction => {
                let next = self.player_ctl.ui.sleep_timer_action.next();
                self.player_ctl.ui.sleep_timer_action = next;
                if let Some(active) = self.player_ctl.sleep_timer_active.as_mut() {
                    active.action = next;
                }
                if let Some(timer) = self.player_ctl.ui.sleep_timer.as_mut() {
                    timer.action = next;
                }
                self.persist_sleep_timer_action(next, cx);
                self.show_player_feedback(format!("Sleep timer action · {}", next.label()), cx);
            }
        }
        self.sync_player_menu(cx);
        cx.notify();
    }

    fn current_bookmark_key(&self) -> Option<BookmarkSourceKey> {
        bookmark_source_key(
            self.player_ctl
                .player_media
                .as_ref()
                .and_then(|media| media.play_target.as_deref()),
        )
    }

    fn sync_ui_bookmarks(&mut self) {
        let key = self.current_bookmark_key();
        let bookmarks = key.as_ref().map_or_else(Vec::new, |key| {
            self.settings_ctl
                .settings
                .bookmarks
                .for_source(key)
                .to_vec()
        });
        self.player_ctl.ui.bookmark_source_available = key.is_some();
        self.player_ctl.ui.bookmarks = bookmarks;
    }

    fn player_command_bookmarks(&mut self, command: BookmarkCommand, cx: &mut Context<Self>) {
        if !self.player_ctl.ui.bookmarks_available || !self.player_ctl.ui.can_embed {
            return;
        }
        match command {
            BookmarkCommand::ToggleMenu => {
                self.reset_player_subtitle_search();
                self.player_ctl.ui.toggle_menu(PlayerMenu::Bookmarks);
                if self.player_ctl.ui.is_menu_open(PlayerMenu::Bookmarks) {
                    self.player_ctl.ui.bookmark_note = None;
                    self.sync_ui_bookmarks();
                }
            }
            BookmarkCommand::Add => self.add_player_bookmark(cx),
            BookmarkCommand::Jump(index) => self.jump_player_bookmark(index, cx),
            BookmarkCommand::Remove(index) => self.remove_player_bookmark(index, cx),
        }
        self.sync_player_menu(cx);
        cx.notify();
    }

    fn add_player_bookmark(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.current_bookmark_key() else {
            let note = "No playing source to bookmark.".to_string();
            self.player_ctl.ui.bookmark_source_available = false;
            self.player_ctl.ui.bookmarks.clear();
            self.player_ctl.ui.bookmark_note = Some(note.clone());
            self.show_player_feedback(note, cx);
            return;
        };
        let position = self.player_ctl.ui.position_secs;
        let chapter = current_chapter_index(&self.player_ctl.ui.chapters, position)
            .and_then(|index| self.player_ctl.ui.chapters.get(index))
            .map(|chapter| chapter.title.clone());
        let created_at_unix_secs = crate::services::now_unix_secs().unwrap_or(0);
        let outcome = self.settings_ctl.settings.bookmarks.add(
            &key,
            position,
            chapter.as_deref(),
            created_at_unix_secs,
        );
        let message = bookmark_add_note(&outcome);
        if matches!(outcome, BookmarkAddOutcome::Added { .. }) {
            self.persist_bookmarks(cx);
        }
        self.sync_ui_bookmarks();
        self.player_ctl.ui.bookmark_note = Some(message.clone());
        self.show_player_feedback(message, cx);
    }

    fn jump_player_bookmark(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(bookmark) = self.player_ctl.ui.bookmarks.get(index).cloned() else {
            return;
        };
        if !bookmark.position_secs.is_finite() || bookmark.position_secs < 0.0 {
            return;
        }
        let mut target = bookmark.position_secs;
        if self.player_ctl.ui.duration_secs.is_finite() && self.player_ctl.ui.duration_secs > 0.0 {
            target = target.min(self.player_ctl.ui.duration_secs);
        }
        self.player_ctl.seek_run.reset();
        let mode = self.player_ctl.ui.seek_mode();
        if !self.seek_progressive_stream(target, cx) {
            self.player_ctl.backend.seek(target, mode, cx);
        }
        self.player_ctl.ui.seek_to(target);
        let message = format!(
            "Jumped to bookmark · {} · {}",
            format_clock(target),
            bookmark.label
        );
        self.player_ctl.ui.bookmark_note = Some(message.clone());
        self.show_player_feedback(message, cx);
    }

    fn remove_player_bookmark(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(key) = self.current_bookmark_key() else {
            return;
        };
        let Some(removed) = self.settings_ctl.settings.bookmarks.remove(&key, index) else {
            return;
        };
        self.persist_bookmarks(cx);
        self.sync_ui_bookmarks();
        let message = format!(
            "Bookmark removed · {} · {}",
            format_clock(removed.position_secs),
            removed.label
        );
        self.player_ctl.ui.bookmark_note = Some(message.clone());
        self.show_player_feedback(message, cx);
    }
}

fn bookmark_add_note(outcome: &BookmarkAddOutcome) -> String {
    match outcome {
        BookmarkAddOutcome::Added { bookmark, .. } => format!(
            "Bookmark saved · {} · {}",
            format_clock(bookmark.position_secs),
            bookmark.label
        ),
        BookmarkAddOutcome::Duplicate { bookmark, .. } => format!(
            "Bookmark already saved · {} · {}",
            format_clock(bookmark.position_secs),
            bookmark.label
        ),
        BookmarkAddOutcome::LimitReached { limit } => {
            format!("Bookmark limit reached ({limit}).")
        }
        BookmarkAddOutcome::InvalidPosition => {
            "Couldn’t save bookmark: invalid playback position.".to_string()
        }
    }
}
