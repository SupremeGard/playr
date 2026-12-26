use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::Entity;
use gpui_kit::Task;
use gpui_kit::component::input::InputState;

use crate::services::downloads_service::{
    DownloadProgress, LinkDownloadHandle, TorrentDownloadHandle,
};
use crate::services::playback_service::ServeCancel;

pub(crate) use crate::services::downloads_service::{
    DownloadEntry, DownloadKind, DownloadOrigin, DownloadStatus,
};

pub(crate) enum ActiveDownload {
    Torrent(TorrentDownloadHandle),
    Link(LinkDownloadHandle),
}

impl ActiveDownload {
    pub(crate) fn progress(&self) -> DownloadProgress {
        match self {
            Self::Torrent(handle) => handle.progress(),
            Self::Link(handle) => handle.progress(),
        }
    }

    pub(crate) fn pause_torrent(&self) -> bool {
        if let Self::Torrent(handle) = self {
            handle.pause();
            true
        } else {
            false
        }
    }

    pub(crate) fn resume_torrent(&self) -> bool {
        if let Self::Torrent(handle) = self {
            handle.resume();
            true
        } else {
            false
        }
    }

    pub(crate) fn cancel(self) {
        match self {
            Self::Torrent(handle) => handle.cancel(),
            Self::Link(handle) => handle.cancel(),
        }
    }
}

pub(crate) struct DownloadsState {
    pub(crate) entries: Vec<DownloadEntry>,
    pub(crate) active: HashMap<String, ActiveDownload>,
    pub(crate) pending_titles: HashMap<String, ServeCancel>,
    pub(crate) add_input: Entity<InputState>,
    pub(crate) add_error: Option<String>,
    pub(crate) download_dir_label: String,
    pub(crate) download_root: PathBuf,
    pub(crate) poll_task: Option<Task<()>>,
}

impl DownloadsState {
    pub(crate) fn new(
        add_input: Entity<InputState>,
        download_root: PathBuf,
        download_dir_label: String,
    ) -> Self {
        Self {
            entries: Vec::new(),
            active: HashMap::new(),
            pending_titles: HashMap::new(),
            add_input,
            add_error: None,
            download_dir_label,
            download_root,
            poll_task: None,
        }
    }

    pub(crate) fn insert_entry(&mut self, entry: DownloadEntry) {
        self.entries.insert(0, entry);
    }

    pub(crate) fn remove_entry(&mut self, id: &str) -> Option<DownloadEntry> {
        let index = self.entry_index(id)?;
        Some(self.entries.remove(index))
    }

    pub(crate) fn entry(&self, id: &str) -> Option<&DownloadEntry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    pub(crate) fn entry_mut(&mut self, id: &str) -> Option<&mut DownloadEntry> {
        self.entries.iter_mut().find(|entry| entry.id == id)
    }

    pub(crate) fn entry_index(&self, id: &str) -> Option<usize> {
        self.entries.iter().position(|entry| entry.id == id)
    }

    pub(crate) fn has_active_work(&self) -> bool {
        !self.active.is_empty() || !self.pending_titles.is_empty()
    }

    pub(crate) fn take_active(&mut self, id: &str) -> Option<ActiveDownload> {
        self.active.remove(id)
    }

    pub(crate) fn take_pending(&mut self, id: &str) -> Option<ServeCancel> {
        self.pending_titles.remove(id)
    }
}

pub(crate) const fn can_pause_status(status: &DownloadStatus) -> bool {
    matches!(status, DownloadStatus::Downloading { .. })
}

pub(crate) const fn can_resume_status(status: &DownloadStatus) -> bool {
    matches!(
        status,
        DownloadStatus::Paused { .. } | DownloadStatus::Failed { .. }
    )
}

pub(crate) const fn can_cancel_status(status: &DownloadStatus) -> bool {
    matches!(
        status,
        DownloadStatus::Resolving
            | DownloadStatus::Downloading { .. }
            | DownloadStatus::Paused { .. }
    )
}

pub(crate) const fn can_retry_status(status: &DownloadStatus) -> bool {
    matches!(status, DownloadStatus::Failed { .. })
}

pub(crate) const fn can_remove_status(status: &DownloadStatus) -> bool {
    matches!(
        status,
        DownloadStatus::Completed { .. }
            | DownloadStatus::Failed { .. }
            | DownloadStatus::Paused { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_predicates_gate_each_download_action() {
        let resolving = DownloadStatus::Resolving;
        let downloading = DownloadStatus::Downloading {
            progress_bytes: 1,
            total_bytes: 2,
            download_bps: 3,
            peers: Some(4),
        };
        let paused = DownloadStatus::Paused {
            progress_bytes: 1,
            total_bytes: 2,
        };
        let completed = DownloadStatus::Completed {
            path: PathBuf::from("/tmp/movie.mkv"),
        };
        let failed = DownloadStatus::Failed {
            message: "boom".to_string(),
        };
        let cancelling = DownloadStatus::Cancelling;

        assert!(can_pause_status(&downloading));
        assert!(!can_pause_status(&paused));
        assert!(can_resume_status(&paused));
        assert!(can_resume_status(&failed));
        assert!(!can_resume_status(&downloading));
        for status in [&resolving, &downloading, &paused] {
            assert!(can_cancel_status(status), "{status:?}");
        }
        for status in [&completed, &failed, &cancelling] {
            assert!(!can_cancel_status(status), "{status:?}");
        }
        assert!(can_retry_status(&failed));
        assert!(!can_retry_status(&paused));
        assert!(can_remove_status(&completed));
        assert!(can_remove_status(&failed));
        assert!(can_remove_status(&paused));
        assert!(!can_remove_status(&resolving));
        assert!(!can_remove_status(&downloading));
    }

    #[test]
    fn status_badges_and_terminal_predicate_cover_all_variants() {
        assert_eq!(DownloadStatus::Resolving.badge_label(), "Finding peers…");
        assert_eq!(
            DownloadStatus::Downloading {
                progress_bytes: 0,
                total_bytes: 0,
                download_bps: 0,
                peers: None,
            }
            .badge_label(),
            "Downloading"
        );
        assert_eq!(
            DownloadStatus::Paused {
                progress_bytes: 0,
                total_bytes: 0,
            }
            .badge_label(),
            "Paused"
        );
        assert_eq!(
            DownloadStatus::Completed {
                path: PathBuf::from("x"),
            }
            .badge_label(),
            "Completed"
        );
        assert_eq!(
            DownloadStatus::Failed {
                message: "x".to_string(),
            }
            .badge_label(),
            "Failed"
        );
        assert_eq!(DownloadStatus::Cancelling.badge_label(), "Stopping");
        assert!(
            DownloadStatus::Completed {
                path: PathBuf::from("x")
            }
            .is_terminal()
        );
        assert!(
            DownloadStatus::Failed {
                message: "x".to_string()
            }
            .is_terminal()
        );
        assert!(!DownloadStatus::Resolving.is_terminal());
        assert!(!DownloadStatus::Cancelling.is_terminal());
    }

    #[test]
    fn origin_and_kind_labels_name_the_download_source() {
        assert_eq!(DownloadKind::Torrent.label(), "Torrent");
        assert_eq!(DownloadKind::Link.label(), "Link");
        assert_eq!(
            DownloadOrigin::Title {
                query: "x".to_string()
            }
            .label(),
            "Title search"
        );
        assert_eq!(
            DownloadOrigin::Magnet {
                magnet: "m".to_string()
            }
            .label(),
            "Magnet"
        );
        assert_eq!(
            DownloadOrigin::Link {
                url: "u".to_string()
            }
            .label(),
            "Video link"
        );
    }
}
