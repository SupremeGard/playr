use futures_channel::mpsc::UnboundedReceiver;

use super::media_controls::{
    MediaControlSnapshot, MediaControlsController, MediaPlaybackStatus, MediaRemoteCommand,
};
use super::playback_awake::{PlatformPlaybackAwake, new_platform_controller};

pub(crate) struct SystemIntegration {
    media: MediaControlsController,
    awake: PlatformPlaybackAwake,
}

impl std::fmt::Debug for SystemIntegration {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SystemIntegration")
            .field("media", &self.media)
            .field("awake", &self.awake)
            .finish()
    }
}

impl SystemIntegration {
    pub(crate) fn new() -> (Self, Option<UnboundedReceiver<MediaRemoteCommand>>) {
        let (media, receiver) = MediaControlsController::new();
        let awake = new_platform_controller();
        (Self { media, awake }, receiver)
    }

    pub(crate) fn sync(&mut self, snapshot: &MediaControlSnapshot) {
        let clean = snapshot.sanitized();
        let playing = clean.active && clean.status == MediaPlaybackStatus::Playing;
        self.awake.sync(playing);
        self.media.sync(&clean);
    }

    pub(crate) fn shutdown(&mut self) {
        self.awake.release();
        self.media.clear();
    }

    #[cfg(test)]
    pub(crate) const fn snapshot(&self) -> &MediaControlSnapshot {
        self.media.snapshot()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::system::media_controls::MediaMetadata;

    fn playing() -> MediaControlSnapshot {
        MediaControlSnapshot {
            active: true,
            status: MediaPlaybackStatus::Playing,
            metadata: MediaMetadata {
                title: "Film".to_string(),
                ..MediaMetadata::default()
            },
            duration_secs: Some(60.0),
            can_play: true,
            can_pause: true,
            can_seek: true,
            ..MediaControlSnapshot::default()
        }
    }

    #[test]
    fn system_integration_tracks_playback_and_clears_on_shutdown() {
        let (mut integration, receiver) = SystemIntegration::new();
        assert!(receiver.is_none());
        integration.sync(&playing());
        assert_eq!(integration.snapshot().status, MediaPlaybackStatus::Playing);
        let mut paused = playing();
        paused.status = MediaPlaybackStatus::Paused;
        integration.sync(&paused);
        assert_eq!(integration.snapshot().status, MediaPlaybackStatus::Paused);
        integration.shutdown();
        assert_eq!(integration.snapshot().status, MediaPlaybackStatus::Stopped);
        assert!(!integration.snapshot().active);
    }
}
