use std::path::Path;

use super::super::Player;
use super::{IpcWatcher, VlcRcWatcher};

pub(crate) enum PositionWatcher {
    Mpv(IpcWatcher),
    Vlc(VlcRcWatcher),
}

impl PositionWatcher {
    pub(crate) fn start(player: &Player, socket_path: &Path) -> Self {
        if player.is_vlc() {
            Self::Vlc(VlcRcWatcher::start(socket_path))
        } else {
            Self::Mpv(IpcWatcher::start(socket_path))
        }
    }

    pub(crate) fn finish(self) -> Option<u64> {
        match self {
            Self::Mpv(watcher) => watcher.finish(),
            Self::Vlc(watcher) => watcher.finish(),
        }
    }
}
