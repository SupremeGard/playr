use std::time::Instant;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{Context, Window};

use super::super::app::VistoraView;
use super::super::app_helpers::{
    apply_seek_drag, external_handoff_should_close_player, resolve_player_return_page,
};
use super::super::navigation::Page;
use super::super::player_backend::PlayerLoopAction;
use super::super::state::player_ui_state::{PlayerCommand, SeekDragEvent};

enum TransportCommand {
    TogglePlay,
    SeekTo(f64),
    SeekDrag(SeekDragEvent),
    SetVolume(f32),
    ToggleMute,
    ToggleSubtitles,
    AdjustSubtitleOffset(f64),
    CycleSubtitleSize,
}

#[derive(Clone, Copy)]
enum PrefsCommand {
    CycleSpeed,
    CycleAudioTrack,
    ToggleChapterList,
    SetLoopA,
    SetLoopB,
    ClearLoop,
}

#[derive(Clone, Copy)]
enum EpisodeNavCommand {
    CancelUpNext,
    PlayUpNextNow,
    NextEpisode,
    PrevEpisode,
}

enum PlayerCommandGroup {
    Transport(TransportCommand),
    Prefs(PrefsCommand),
    EpisodeNav(EpisodeNavCommand),
    OpenEpisodes,
    Fullscreen,
    Expand,
    Close,
    Back,
    Escape,
    Retry,
    OpenExternal,
}

impl PlayerCommandGroup {
    const fn from_command(command: PlayerCommand) -> Self {
        match command {
            PlayerCommand::TogglePlay => Self::Transport(TransportCommand::TogglePlay),
            PlayerCommand::SeekTo(secs) => Self::Transport(TransportCommand::SeekTo(secs)),
            PlayerCommand::SeekDrag(event) => Self::Transport(TransportCommand::SeekDrag(event)),
            PlayerCommand::SetVolume(volume) => {
                Self::Transport(TransportCommand::SetVolume(volume))
            }
            PlayerCommand::ToggleMute => Self::Transport(TransportCommand::ToggleMute),
            PlayerCommand::ToggleSubtitles => Self::Transport(TransportCommand::ToggleSubtitles),
            PlayerCommand::AdjustSubtitleOffset(delta) => {
                Self::Transport(TransportCommand::AdjustSubtitleOffset(delta))
            }
            PlayerCommand::CycleSubtitleSize => {
                Self::Transport(TransportCommand::CycleSubtitleSize)
            }
            PlayerCommand::CycleSpeed => Self::Prefs(PrefsCommand::CycleSpeed),
            PlayerCommand::CycleAudioTrack => Self::Prefs(PrefsCommand::CycleAudioTrack),
            PlayerCommand::ToggleChapterList => Self::Prefs(PrefsCommand::ToggleChapterList),
            PlayerCommand::SetLoopA => Self::Prefs(PrefsCommand::SetLoopA),
            PlayerCommand::SetLoopB => Self::Prefs(PrefsCommand::SetLoopB),
            PlayerCommand::ClearLoop => Self::Prefs(PrefsCommand::ClearLoop),
            PlayerCommand::CancelUpNext => Self::EpisodeNav(EpisodeNavCommand::CancelUpNext),
            PlayerCommand::PlayUpNextNow => Self::EpisodeNav(EpisodeNavCommand::PlayUpNextNow),
            PlayerCommand::NextEpisode => Self::EpisodeNav(EpisodeNavCommand::NextEpisode),
            PlayerCommand::PrevEpisode => Self::EpisodeNav(EpisodeNavCommand::PrevEpisode),
            PlayerCommand::OpenEpisodes => Self::OpenEpisodes,
            PlayerCommand::Fullscreen => Self::Fullscreen,
            PlayerCommand::Expand => Self::Expand,
            PlayerCommand::Close => Self::Close,
            PlayerCommand::Back => Self::Back,
            PlayerCommand::Escape => Self::Escape,
            PlayerCommand::Retry => Self::Retry,
            PlayerCommand::OpenExternal => Self::OpenExternal,
        }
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
        if !self.player_ctl.admit_command(&command, Instant::now()) {
            tracing::debug!("debounced duplicate {command:?}");
            return;
        }
        match PlayerCommandGroup::from_command(command) {
            PlayerCommandGroup::Transport(command) => self.player_command_transport(command, cx),
            PlayerCommandGroup::Prefs(command) => self.player_command_prefs(command, cx),
            PlayerCommandGroup::EpisodeNav(command) => {
                self.player_command_episode_nav(command, window, cx);
            }
            PlayerCommandGroup::OpenEpisodes => self.open_player_episodes(window, cx),
            PlayerCommandGroup::Fullscreen => self.player_command_fullscreen(window, cx),
            PlayerCommandGroup::Expand => {
                if self.player_ctl.backend.is_mounted() {
                    self.page = Page::Player;
                    self.claim_player_root_focus(window, cx);
                }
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
        self.sync_player_viewport_fill(window, cx);
        cx.notify();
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

    fn player_command_transport(&mut self, command: TransportCommand, cx: &mut Context<Self>) {
        match command {
            TransportCommand::TogglePlay => {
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
                if !self.seek_progressive_stream(secs, cx) {
                    self.player_ctl.backend.seek(secs, cx);
                    self.player_ctl.ui.seek_to(secs);
                }
            }
            TransportCommand::SeekDrag(event) => {
                if let Some(secs) = apply_seek_drag(&mut self.player_ctl.ui, event)
                    && !self.seek_progressive_stream(secs, cx)
                {
                    self.player_ctl.backend.seek(secs, cx);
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
            TransportCommand::ToggleSubtitles => {
                let enabled = self.player_ctl.toggle_subtitles();
                self.player_ctl.backend.set_subtitles(enabled, cx);
            }
            TransportCommand::AdjustSubtitleOffset(delta) => {
                let next = self.player_ctl.adjust_subtitle_offset(delta);
                self.player_ctl.backend.set_subtitle_offset(next, cx);
                self.persist_subtitle_delay(next, cx);
            }
            TransportCommand::CycleSubtitleSize => {
                let next = self.player_ctl.cycle_subtitle_size();
                self.player_ctl.backend.set_subtitle_size(next, cx);
                self.persist_subtitle_size(next, cx);
            }
        }
    }

    fn player_command_prefs(&mut self, command: PrefsCommand, cx: &mut Context<Self>) {
        match command {
            PrefsCommand::CycleSpeed => {
                let next = self.player_ctl.cycle_speed();
                self.player_ctl.backend.set_speed(next, cx);
                self.persist_playback_speed(next, cx);
            }
            PrefsCommand::CycleAudioTrack => {
                if let Some(index) = self.player_ctl.cycle_audio_track() {
                    self.player_ctl.backend.select_audio_track(index, cx);
                    self.persist_audio_track(index, cx);
                }
            }
            PrefsCommand::ToggleChapterList => {
                self.player_ctl.ui.toggle_chapter_list();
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
