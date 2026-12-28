use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::Entity;
use gpui_kit::Task;
use gpui_kit::component::input::InputState;

use crate::services::downloads_service::{
    DownloadProgress, LinkDownloadHandle, SeedingPolicy, ShareProgress, ShareState,
    TorrentDownloadHandle, TorrentShareHandle,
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

    pub(crate) fn set_limits(
        &self,
        download_limit_bps: Option<u32>,
        upload_limit_bps: Option<u32>,
    ) {
        if let Self::Torrent(handle) = self {
            handle.set_limits(download_limit_bps, upload_limit_bps);
        }
    }

    pub(crate) fn set_seed_after_complete(&self, keep_seeding: bool) {
        if let Self::Torrent(handle) = self {
            handle.set_seed_after_complete(keep_seeding);
        }
    }

    pub(crate) fn stop_seeding(&self) -> bool {
        if let Self::Torrent(handle) = self {
            handle.stop_seeding();
            true
        } else {
            false
        }
    }

    pub(crate) fn torrent_bytes(&self) -> Option<Vec<u8>> {
        match self {
            Self::Torrent(handle) => handle.torrent_bytes(),
            Self::Link(_) => None,
        }
    }

    pub(crate) fn stop_preserving_files(&self) {
        match self {
            Self::Torrent(handle) => handle.stop_preserving_files(),
            Self::Link(handle) => handle.cancel(),
        }
    }

    pub(crate) fn cancel(self) {
        match self {
            Self::Torrent(handle) => handle.cancel(),
            Self::Link(handle) => handle.cancel(),
        }
    }
}

pub(crate) struct ShareEntry {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) source: PathBuf,
    pub(crate) infohash: String,
    pub(crate) magnet: String,
    pub(crate) handle: TorrentShareHandle,
    pub(crate) progress: ShareProgress,
}

impl ShareEntry {
    pub(crate) const fn is_active(&self) -> bool {
        matches!(
            self.progress.state,
            ShareState::Checking | ShareState::Seeding | ShareState::Paused
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ExportTarget {
    Entry(String),
    Share(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExportDialog {
    pub(crate) target: ExportTarget,
    pub(crate) title: String,
    pub(crate) error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RemoveConfirm {
    pub(crate) entry_id: String,
    pub(crate) title: String,
    pub(crate) paths: Vec<PathBuf>,
    pub(crate) error: Option<String>,
}

pub(crate) struct DownloadsState {
    pub(crate) entries: Vec<DownloadEntry>,
    pub(crate) active: HashMap<String, ActiveDownload>,
    pub(crate) active_seeds: HashMap<String, TorrentShareHandle>,
    pub(crate) shares: Vec<ShareEntry>,
    pub(crate) pending_titles: HashMap<String, ServeCancel>,
    pub(crate) add_input: Entity<InputState>,
    pub(crate) share_input: Entity<InputState>,
    pub(crate) export_input: Entity<InputState>,
    pub(crate) share_dialog_open: bool,
    pub(crate) share_busy: bool,
    pub(crate) share_error: Option<String>,
    pub(crate) share_feedback: Option<String>,
    pub(crate) export_dialog: Option<ExportDialog>,
    pub(crate) export_feedback: Option<String>,
    pub(crate) remove_confirm: Option<RemoveConfirm>,
    pub(crate) add_error: Option<String>,
    pub(crate) applied_seeding_policy: SeedingPolicy,
    pub(crate) download_dir_label: String,
    pub(crate) download_root: PathBuf,
    pub(crate) poll_task: Option<Task<()>>,
}

impl DownloadsState {
    pub(crate) fn new(
        add_input: Entity<InputState>,
        share_input: Entity<InputState>,
        export_input: Entity<InputState>,
        download_root: PathBuf,
        download_dir_label: String,
    ) -> Self {
        Self {
            entries: Vec::new(),
            active: HashMap::new(),
            active_seeds: HashMap::new(),
            shares: Vec::new(),
            pending_titles: HashMap::new(),
            add_input,
            share_input,
            export_input,
            share_dialog_open: false,
            share_busy: false,
            share_error: None,
            share_feedback: None,
            export_dialog: None,
            export_feedback: None,
            remove_confirm: None,
            add_error: None,
            applied_seeding_policy: SeedingPolicy::Ask,
            download_dir_label,
            download_root,
            poll_task: None,
        }
    }

    pub(crate) fn share(&self, id: &str) -> Option<&ShareEntry> {
        self.shares.iter().find(|share| share.id == id)
    }

    pub(crate) fn share_mut(&mut self, id: &str) -> Option<&mut ShareEntry> {
        self.shares.iter_mut().find(|share| share.id == id)
    }

    pub(crate) fn remove_share(&mut self, id: &str) -> Option<ShareEntry> {
        let index = self.shares.iter().position(|share| share.id == id)?;
        Some(self.shares.remove(index))
    }

    pub(crate) fn share_sources(&self) -> Vec<PathBuf> {
        self.shares
            .iter()
            .filter(|share| share.is_active())
            .map(|share| share.source.clone())
            .collect()
    }

    pub(crate) fn has_active_work(&self) -> bool {
        !self.active.is_empty()
            || !self.active_seeds.is_empty()
            || !self.pending_titles.is_empty()
            || self.shares.iter().any(ShareEntry::is_active)
    }

    pub(crate) fn take_active(&mut self, id: &str) -> Option<ActiveDownload> {
        self.active.remove(id)
    }

    pub(crate) fn take_active_seed(&mut self, id: &str) -> Option<TorrentShareHandle> {
        self.active_seeds.remove(id)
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

    pub(crate) fn take_pending(&mut self, id: &str) -> Option<ServeCancel> {
        self.pending_titles.remove(id)
    }
}

pub(crate) const fn can_pause_status(status: &DownloadStatus) -> bool {
    matches!(
        status,
        DownloadStatus::Checking { .. }
            | DownloadStatus::Downloading { .. }
            | DownloadStatus::Seeding { .. }
    )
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
            | DownloadStatus::Checking { .. }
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
        DownloadStatus::Seeding { .. }
            | DownloadStatus::Completed { .. }
            | DownloadStatus::Failed { .. }
            | DownloadStatus::Paused { .. }
    )
}

pub(crate) const fn can_cancel_entry(entry: &DownloadEntry) -> bool {
    can_cancel_status(&entry.status) && entry.session.completed_path.is_none()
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
            upload_bps: 4,
            uploaded_bytes: 5,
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
        let checking = DownloadStatus::Checking {
            progress_bytes: 1,
            total_bytes: 2,
        };
        let seeding = DownloadStatus::Seeding {
            path: PathBuf::from("/tmp/movie.mkv"),
            total_bytes: 2,
            uploaded_bytes: 1,
            upload_bps: 3,
            peers: Some(1),
        };
        assert!(can_pause_status(&checking));
        assert!(can_pause_status(&seeding));
        assert!(can_cancel_status(&checking));
        assert!(!can_cancel_status(&seeding));
        assert!(can_remove_status(&seeding));
        for status in [&resolving, &checking, &downloading, &paused] {
            assert!(can_cancel_status(status), "{status:?}");
        }
        for status in [&completed, &failed, &cancelling] {
            assert!(!can_cancel_status(status), "{status:?}");
        }
        let entry = crate::services::downloads_service::DownloadEntry {
            id: "active1".to_string(),
            title: "Active".to_string(),
            origin: crate::services::downloads_service::DownloadOrigin::Magnet {
                magnet: format!("magnet:?xt=urn:btih:{}", "a".repeat(40)),
            },
            kind: crate::services::downloads_service::DownloadKind::Torrent,
            season: None,
            episode: None,
            episode_label: None,
            poster_path: None,
            folder: PathBuf::from("/tmp/downloads/active1"),
            status: checking.clone(),
            session: crate::services::downloads_service::TorrentSessionMeta::default(),
            seeding_prompt: false,
        };
        assert!(can_cancel_entry(&entry));
        let stored_seed = crate::services::downloads_service::DownloadEntry {
            session: crate::services::downloads_service::TorrentSessionMeta {
                torrent_path: Some(PathBuf::from("/tmp/state/vistora-torrent-active1.torrent")),
                completed_path: Some(PathBuf::from("/tmp/downloads/active1/Movie.mkv")),
                ..crate::services::downloads_service::TorrentSessionMeta::default()
            },
            ..entry
        };
        assert!(
            !can_cancel_entry(&stored_seed),
            "stored torrent verification cannot be cancelled safely"
        );
        assert!(can_retry_status(&failed));
        assert!(!can_retry_status(&paused));
        assert!(can_remove_status(&completed));
        assert!(can_remove_status(&failed));
        assert!(can_remove_status(&paused));
        assert!(!can_remove_status(&resolving));
        assert!(!can_remove_status(&downloading));
        assert!(!can_remove_status(&checking));
    }

    #[test]
    fn status_badges_and_terminal_predicate_cover_all_variants() {
        assert_eq!(DownloadStatus::Resolving.badge_label(), "Finding peers…");
        assert_eq!(
            DownloadStatus::Downloading {
                progress_bytes: 0,
                total_bytes: 0,
                download_bps: 0,
                upload_bps: 0,
                uploaded_bytes: 0,
                peers: None,
            }
            .badge_label(),
            "Downloading"
        );
        assert_eq!(
            DownloadStatus::Checking {
                progress_bytes: 0,
                total_bytes: 0,
            }
            .badge_label(),
            "Checking"
        );
        assert_eq!(
            DownloadStatus::Seeding {
                path: PathBuf::from("x"),
                total_bytes: 1,
                uploaded_bytes: 0,
                upload_bps: 0,
                peers: None,
            }
            .badge_label(),
            "Seeding"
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
