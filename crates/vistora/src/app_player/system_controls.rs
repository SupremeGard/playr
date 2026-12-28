use gpui_kit::{Context, Window};

use super::super::app::VistoraView;
use super::super::services::media_controls::{
    MediaControlSnapshot, MediaMetadata, MediaPlaybackStatus, MediaRemoteAction,
    MediaRemoteCommand, map_remote_command,
};
use super::super::state::player_ui_state::PlayerCommand;

impl VistoraView {
    pub(crate) fn sync_system_integration(&mut self) {
        let snapshot = self.media_control_snapshot();
        self.system_integration.sync(&snapshot);
    }

    fn media_control_snapshot(&self) -> MediaControlSnapshot {
        let Some(media) = self.player_ctl.player_media.as_ref() else {
            return MediaControlSnapshot::default();
        };
        let ui = &self.player_ctl.ui;
        let title = if media.title.trim().is_empty() {
            ui.title.clone()
        } else {
            media.title.clone()
        };
        let metadata = MediaMetadata {
            title,
            artist: media.episode_label.clone().unwrap_or_default(),
            album: media.source_label.clone(),
        };
        let stopped = !ui.can_embed || self.player_ctl.player_completed || ui.error_note.is_some();
        let status = if stopped {
            MediaPlaybackStatus::Stopped
        } else if ui.playing {
            MediaPlaybackStatus::Playing
        } else {
            MediaPlaybackStatus::Paused
        };
        let duration =
            (ui.duration_secs.is_finite() && ui.duration_secs > 0.0).then_some(ui.duration_secs);
        MediaControlSnapshot {
            active: true,
            status,
            metadata,
            duration_secs: duration,
            position_secs: ui.position_secs,
            speed: f64::from(ui.speed),
            volume: f64::from(ui.volume),
            can_go_next: ui.has_next_episode && !stopped,
            can_go_previous: ui.has_prev_episode && !stopped,
            can_seek: !stopped && duration.is_some(),
            can_play: !stopped,
            can_pause: !stopped,
        }
    }

    pub(crate) fn handle_media_remote_command(
        &mut self,
        command: MediaRemoteCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.player_ctl.player_media.is_none() || !self.player_ctl.ui.can_embed {
            return;
        }
        match map_remote_command(command) {
            MediaRemoteAction::TogglePlay => {
                self.handle_player_command(PlayerCommand::TogglePlay, window, cx);
            }
            MediaRemoteAction::EnsurePlaying => {
                if !self.player_ctl.ui.playing {
                    self.handle_player_command(PlayerCommand::TogglePlay, window, cx);
                }
            }
            MediaRemoteAction::EnsurePaused => {
                if self.player_ctl.ui.playing {
                    self.handle_player_command(PlayerCommand::TogglePlay, window, cx);
                }
            }
            MediaRemoteAction::Stop => {
                if self.player_ctl.ui.playing {
                    self.handle_player_command(PlayerCommand::TogglePlay, window, cx);
                }
                if self.player_ctl.ui.position_secs > 0.0 {
                    self.handle_player_command(PlayerCommand::SeekTo(0.0), window, cx);
                }
            }
            MediaRemoteAction::NextEpisode => {
                if self.player_ctl.ui.has_next_episode {
                    self.handle_player_command(PlayerCommand::NextEpisode, window, cx);
                }
            }
            MediaRemoteAction::PrevEpisode => {
                if self.player_ctl.ui.has_prev_episode {
                    self.handle_player_command(PlayerCommand::PrevEpisode, window, cx);
                }
            }
            MediaRemoteAction::SeekBySeconds(delta) => {
                if delta.is_finite() && delta.abs() > f64::EPSILON {
                    self.handle_player_command(PlayerCommand::SeekBy(delta), window, cx);
                }
            }
            MediaRemoteAction::SeekToSeconds(position) => {
                if position.is_finite() {
                    self.handle_player_command(PlayerCommand::SeekTo(position), window, cx);
                }
            }
        }
        self.sync_system_integration();
    }
}
