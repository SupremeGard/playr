mod audio_effects;
mod bookmarks;
mod sleep_timer;
mod transport;
mod video;

use std::time::Instant;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{Context, Window};

use super::super::app::VistoraView;
use super::super::app_helpers::{external_handoff_should_close_player, resolve_player_return_page};
use super::super::navigation::Page;
use super::super::player_backend::{PlayerLoopAction, TrackSelection};
use super::super::player_shell::{ChromePhase, HoldInput};
use super::super::state::player_ui_state::{
    AudioEffectsCommand, AudioOutputDeviceSelection, FrameStepDirection, PlayerCommand, PlayerMenu,
    SeekDragEvent, ShuttleAction, SleepTimerChoice, TrackId, VideoAdjustControl, feedback_duration,
    feedback_should_clear, format_speed_label, next_subtitle_ass_override,
    next_subtitle_background_color, next_subtitle_outline_px, next_subtitle_position,
    next_subtitle_shadow_px, next_subtitle_text_color,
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
    RequestPlayWithoutVpn,
    OpenExternal,
}

impl PlayerCommandGroup {
    const fn subtitle(command: SubtitleTransportCommand) -> Self {
        Self::SubtitleTransport(command)
    }

    const fn wheel(delta_x: f32, delta_y: f32) -> Self {
        Self::Transport(TransportCommand::Wheel { delta_x, delta_y })
    }

    const fn toggle_subtitles() -> Self {
        Self::SubtitleTransport(SubtitleTransportCommand::ToggleSubtitles)
    }

    const fn video_quality_scaling() -> Self {
        Self::Video(VideoCommand::ToggleHighQualityScaling)
    }

    fn from_command(command: PlayerCommand) -> Option<Self> {
        use PlayerCommand as Cmd;
        use SubtitleTransportCommand::{AdjustOffset, SelectSecondaryTrack, SelectTrack};

        Some(match command {
            Cmd::HoldSpeedPress => Self::SpeedHoldPress,
            Cmd::HoldSpeedCancel => Self::SpeedHoldCancel,
            Cmd::TogglePlay => Self::Transport(TransportCommand::TogglePlay),
            Cmd::SeekTo(secs) => Self::Transport(TransportCommand::SeekTo(secs)),
            Cmd::SeekBy(delta) => Self::Transport(TransportCommand::SeekBy(delta)),
            Cmd::SeekHover(_) => return None,
            Cmd::SeekDrag(event) => Self::Transport(TransportCommand::SeekDrag(event)),
            Cmd::SetVolume(volume) => Self::Transport(TransportCommand::SetVolume(volume)),
            Cmd::ToggleMute => Self::Transport(TransportCommand::ToggleMute),
            Cmd::ToggleSubtitles => Self::toggle_subtitles(),
            Cmd::SelectSubtitleTrack(track_id) => Self::SubtitleTransport(SelectTrack(track_id)),
            Cmd::SelectSecondarySubtitleTrack(id) => Self::subtitle(SelectSecondaryTrack(id)),
            Cmd::AdjustSubtitleOffset(delta) => Self::SubtitleTransport(AdjustOffset(delta)),
            Cmd::CycleSubtitleSize => Self::SubtitleTransport(SubtitleTransportCommand::CycleSize),
            Cmd::CycleSubtitleTextColor => Self::SubtitleStyle(SubtitleStyleCommand::TextColor),
            Cmd::CycleSubtitleBackground => Self::SubtitleStyle(SubtitleStyleCommand::Background),
            Cmd::CycleSubtitlePosition => Self::SubtitleStyle(SubtitleStyleCommand::Position),
            Cmd::CycleSubtitleOutline => Self::SubtitleStyle(SubtitleStyleCommand::Outline),
            Cmd::CycleSubtitleShadow => Self::SubtitleStyle(SubtitleStyleCommand::Shadow),
            Cmd::CycleSubtitleAssOverride => Self::SubtitleStyle(SubtitleStyleCommand::AssOverride),
            Cmd::ResetSubtitleStyle => Self::SubtitleStyle(SubtitleStyleCommand::Reset),
            Cmd::OpenSubtitleSearch => Self::SubtitleSearch(SubtitleSearchCommand::Open),
            Cmd::CloseSubtitleSearch => Self::SubtitleSearch(SubtitleSearchCommand::Close),
            Cmd::RunSubtitleSearch => Self::SubtitleSearch(SubtitleSearchCommand::Run),
            Cmd::CancelSubtitleSearch => Self::SubtitleSearch(SubtitleSearchCommand::Cancel),
            Cmd::SubtitleSearchResult(i) => Self::SubtitleSearch(SubtitleSearchCommand::Result(i)),
            Cmd::OpenSubtitleSettings => Self::SubtitleSearch(SubtitleSearchCommand::OpenSettings),
            Cmd::CycleSpeed => Self::Prefs(PrefsCommand::CycleSpeed),
            Cmd::SetSpeed(speed) => Self::Transport(TransportCommand::SetSpeed(speed)),
            Cmd::ToggleRepeatFile => Self::Transport(TransportCommand::ToggleRepeatFile),
            Cmd::FrameStep(direction) => Self::Transport(TransportCommand::FrameStep(direction)),
            Cmd::Shuttle(action) => Self::Transport(TransportCommand::Shuttle(action)),
            Cmd::PrevChapter => Self::Transport(TransportCommand::PrevChapter),
            Cmd::NextChapter => Self::Transport(TransportCommand::NextChapter),
            Cmd::GoToTime(secs) => Self::Transport(TransportCommand::GoToTime(secs)),
            Cmd::OpenGoToTime => Self::GoToTime(GoToTimeCommand::Open),
            Cmd::CloseGoToTime => Self::GoToTime(GoToTimeCommand::Close),
            Cmd::SubmitGoToTime => Self::GoToTime(GoToTimeCommand::Submit),
            Cmd::Wheel { delta_x, delta_y } => Self::wheel(delta_x, delta_y),
            Cmd::CycleAudioTrack => Self::Prefs(PrefsCommand::CycleAudioTrack),
            Cmd::SelectAudioTrack(index) => Self::Audio(AudioCommand::SelectTrack(index)),
            Cmd::AdjustAudioDelay(delta) => Self::Audio(AudioCommand::AdjustDelay(delta)),
            Cmd::ToggleAudioDevicePicker => Self::Audio(AudioCommand::ToggleDevicePicker),
            Cmd::SelectAudioDevice(device) => Self::Audio(AudioCommand::SelectDevice(device)),
            Cmd::CycleVolumeCeiling => Self::Audio(AudioCommand::CycleVolumeCeiling),
            Cmd::CycleReplayGain => Self::Audio(AudioCommand::CycleReplayGain),
            Cmd::CycleAudioChannels => Self::Audio(AudioCommand::CycleAudioChannels),
            Cmd::CycleAudioPassthrough => Self::Audio(AudioCommand::CycleAudioPassthrough),
            Cmd::PickAudioFile => Self::Audio(AudioCommand::PickFile),
            Cmd::AudioEffects(command) => Self::AudioEffects(command),
            Cmd::ToggleChapterList => Self::Prefs(PrefsCommand::ToggleChapterList),
            Cmd::ToggleOptions => Self::Prefs(PrefsCommand::ToggleOptions),
            Cmd::ToggleTracks => Self::Prefs(PrefsCommand::ToggleTracks),
            Cmd::ToggleInfo => Self::Prefs(PrefsCommand::ToggleInfo),
            Cmd::SetLoopA => Self::Prefs(PrefsCommand::SetLoopA),
            Cmd::SetLoopB => Self::Prefs(PrefsCommand::SetLoopB),
            Cmd::ClearLoop => Self::Prefs(PrefsCommand::ClearLoop),
            Cmd::ToggleVideoAdjustments => Self::Video(VideoCommand::ToggleMenu),
            Cmd::CycleVideoAspect => Self::Video(VideoCommand::CycleAspect),
            Cmd::CycleVideoCrop => Self::Video(VideoCommand::CycleCrop),
            Cmd::CycleVideoZoom => Self::Video(VideoCommand::CycleZoom),
            Cmd::CycleVideoRotation => Self::Video(VideoCommand::CycleRotation),
            Cmd::CycleVideoFlip => Self::Video(VideoCommand::CycleFlip),
            Cmd::CycleVideoDeinterlace => Self::Video(VideoCommand::CycleDeinterlace),
            Cmd::ToggleVideoHighQualityScaling => Self::video_quality_scaling(),
            Cmd::AdjustVideo(control, delta) => Self::Video(VideoCommand::Adjust(control, delta)),
            Cmd::ApplyVideoCustomFilters => Self::Video(VideoCommand::ApplyCustomFilters),
            Cmd::ResetVideoAdjustments => Self::Video(VideoCommand::Reset),
            Cmd::TakeScreenshot => Self::Capture(CaptureUiCommand::Screenshot),
            Cmd::CopyFrame => Self::Capture(CaptureUiCommand::CopyFrame),
            Cmd::ToggleRecording => Self::Capture(CaptureUiCommand::ToggleRecording),
            Cmd::CancelUpNext => Self::EpisodeNav(EpisodeNavCommand::CancelUpNext),
            Cmd::PlayUpNextNow => Self::EpisodeNav(EpisodeNavCommand::PlayUpNextNow),
            Cmd::NextEpisode => Self::EpisodeNav(EpisodeNavCommand::NextEpisode),
            Cmd::PrevEpisode => Self::EpisodeNav(EpisodeNavCommand::PrevEpisode),
            Cmd::SetSleepTimer(choice) => Self::SleepTimer(SleepTimerCommand::Set(choice)),
            Cmd::ClearSleepTimer => Self::SleepTimer(SleepTimerCommand::Clear),
            Cmd::CycleSleepTimerAction => Self::SleepTimer(SleepTimerCommand::CycleAction),
            Cmd::ToggleBookmarks => Self::Bookmarks(BookmarkCommand::ToggleMenu),
            Cmd::AddBookmark => Self::Bookmarks(BookmarkCommand::Add),
            Cmd::JumpBookmark(index) => Self::Bookmarks(BookmarkCommand::Jump(index)),
            Cmd::RemoveBookmark(index) => Self::Bookmarks(BookmarkCommand::Remove(index)),
            Cmd::PickSubtitleFile => Self::PickSubtitleFile,
            Cmd::OpenEpisodes => Self::OpenEpisodes,
            Cmd::Fullscreen => Self::Fullscreen,
            Cmd::Expand => Self::Expand,
            Cmd::CloseMenu => Self::CloseMenu,
            Cmd::Close => Self::Close,
            Cmd::Back => Self::Back,
            Cmd::Escape => Self::Escape,
            Cmd::Retry => Self::Retry,
            Cmd::RequestPlayWithoutVpn => Self::RequestPlayWithoutVpn,
            Cmd::OpenExternal => Self::OpenExternal,
        })
    }
}

impl VistoraView {
    pub(crate) fn handle_player_command(
        &mut self,
        command: PlayerCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_sheet(cx) {
            if matches!(&command, PlayerCommand::Escape) {
                window.close_sheet(cx);
                self.player_ctl.last_back_at = None;
                if matches!(self.page, Page::Player) {
                    self.claim_player_root_focus(window, cx);
                }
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
        let finished = self.dispatch_player_command(group, countdown_visible_before, window, cx);
        if !finished {
            return;
        }
        self.sync_player_menu(cx);
        self.refresh_sleep_timer_countdown_if_changed(countdown_visible_before, cx);
        self.sync_system_integration();
        cx.notify();
    }

    fn dispatch_player_command(
        &mut self,
        group: PlayerCommandGroup,
        countdown_visible_before: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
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
            PlayerCommandGroup::SubtitleSearch(command) => {
                self.player_command_subtitle_search(command, window, cx);
            }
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
                return false;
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
                return self.player_command_escape(countdown_visible_before, window, cx);
            }
            PlayerCommandGroup::Retry => {
                if !self.retry_player_playback(window, cx) {
                    self.player_ctl.ui.clear_error_for_retry();
                    self.player_ctl.backend.retry(cx);
                }
            }
            PlayerCommandGroup::RequestPlayWithoutVpn => {
                self.open_play_without_vpn_dialog(window, cx);
            }
            PlayerCommandGroup::OpenExternal => self.player_command_open_external(cx),
        }
        true
    }

    fn player_command_escape(
        &mut self,
        countdown_visible_before: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.player_ctl.ui.goto_time_open {
            self.close_player_goto_time(window, cx);
            self.refresh_sleep_timer_countdown_if_changed(countdown_visible_before, cx);
            return false;
        }
        if self.player_ctl.ui.subtitle_search.open {
            self.close_player_subtitle_search(window, cx);
            self.refresh_sleep_timer_countdown_if_changed(countdown_visible_before, cx);
            return false;
        }
        if self.close_player_menus(cx) {
            self.refresh_sleep_timer_countdown_if_changed(countdown_visible_before, cx);
            return false;
        }
        if self.player_ctl.up_next_pending.is_some() || self.player_ctl.ui.up_next.is_some() {
            self.clear_up_next();
            self.trigger_sleep_timer_at_stop(cx);
        } else if self.player_ctl.player_fullscreen {
            self.set_player_fullscreen(window, false);
        }
        true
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

    pub(crate) fn wake_player_controls(&mut self, now: Instant, cx: &mut Context<Self>) -> bool {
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
        hidden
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

    pub(crate) fn claim_player_root_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.profiles_ctl.pin_locked()
            && !self.palette_ctl.palette.is_open()
            && !self.header_search_focused(window, cx)
        {
            self.focus.focus(window, cx);
        }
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

    fn player_command_subtitle_search(
        &mut self,
        command: SubtitleSearchCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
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
        }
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
}
