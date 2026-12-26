use std::time::Instant;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{Context, Window};

use super::super::app::VistoraView;
use super::super::app_helpers::{
    apply_seek_drag, external_handoff_should_close_player, resolve_player_return_page,
};
use super::super::navigation::Page;
use super::super::player_backend::{PlayerLoopAction, TrackSelection};
use super::super::player_shell::{ChromePhase, HoldClick, HoldInput};
use super::super::services::player_audio;
use super::super::state::player_ui_state::{
    AUDIO_DEVICE_GONE_MESSAGE, AUDIO_PRESET_DELETED_NOTE, AUDIO_PRESET_MISSING_NOTE, AudioEffects,
    AudioEffectsCommand, AudioOutputDeviceSelection, PlayerCommand, PlayerMenu, SeekDragEvent,
    TrackId, VideoAdjustControl, adjust_audio_effect, adjust_video_control,
    audio_device_selection_available, display_fraction, next_stereo_mode,
    next_subtitle_ass_override, next_subtitle_background_color, next_subtitle_outline_px,
    next_subtitle_position, next_subtitle_shadow_px, next_subtitle_text_color, next_video_aspect,
    next_video_crop, next_video_deinterlace, next_video_flip, next_video_rotation, next_video_zoom,
    sanitize_custom_audio_filters, sanitize_custom_video_filters, validate_audio_filter_chain,
    validate_filter_chain,
};
use super::capture::CaptureUiCommand;

enum TransportCommand {
    TogglePlay,
    SeekTo(f64),
    SeekBy(f64),
    SeekDrag(SeekDragEvent),
    SetVolume(f32),
    ToggleMute,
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

enum PlayerCommandGroup {
    Transport(TransportCommand),
    SubtitleTransport(SubtitleTransportCommand),
    SubtitleStyle(SubtitleStyleCommand),
    SubtitleSearch(SubtitleSearchCommand),
    SpeedHoldPress,
    SpeedHoldCancel,
    Prefs(PrefsCommand),
    Audio(AudioCommand),
    AudioEffects(AudioEffectsCommand),
    EpisodeNav(EpisodeNavCommand),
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
                if self.player_ctl.ui.subtitle_search.open {
                    self.close_player_subtitle_search(window, cx);
                    return;
                }
                if self.close_player_menus(cx) {
                    return;
                }
                if self.player_ctl.up_next_pending.is_some() || self.player_ctl.ui.up_next.is_some()
                {
                    self.clear_up_next();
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
                if !self.seek_progressive_stream(secs, cx) {
                    self.player_ctl.backend.seek(secs, cx);
                    self.player_ctl.ui.seek_to(secs);
                }
            }
            TransportCommand::SeekBy(delta) => {
                let now = Instant::now();
                let position = self.player_ctl.ui.position_secs;
                let duration = self.player_ctl.ui.duration_secs;
                let target = self
                    .player_ctl
                    .seek_run
                    .step(position, delta, duration, now);
                if !self.seek_progressive_stream(target, cx) {
                    self.player_ctl.backend.seek(target, cx);
                    self.player_ctl.ui.seek_to(target);
                }
            }
            TransportCommand::SeekDrag(event) => {
                let was_dragging = self.player_ctl.ui.seek_drag.is_some();
                if let Some(secs) = apply_seek_drag(&mut self.player_ctl.ui, event) {
                    self.player_ctl.seek_run.reset();
                    if !self.seek_progressive_stream(secs, cx) {
                        self.player_ctl.backend.seek(secs, cx);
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
        }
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
            EpisodeNavCommand::CancelUpNext => self.clear_up_next(),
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
