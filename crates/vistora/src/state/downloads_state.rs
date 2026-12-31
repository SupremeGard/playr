use std::collections::HashSet;
use std::path::PathBuf;

use gpui_kit::Entity;
use gpui_kit::Task;
use gpui_kit::component::input::InputState;

use crate::services::downloads_service::{
    DownloadProgress, SeedingPolicy, ShareProgress, ShareState,
};

pub(crate) use crate::services::downloads_service::{
    DownloadEntry, DownloadKind, DownloadOrigin, DownloadStatus,
};

pub(crate) struct ShareEntry {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) source: PathBuf,
    pub(crate) infohash: String,
    pub(crate) magnet: String,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EntryStatusUpdate {
    pub(crate) old_status: DownloadStatus,
    pub(crate) new_status: DownloadStatus,
    pub(crate) title: String,
    pub(crate) kind: DownloadKind,
    pub(crate) session_changed: bool,
    pub(crate) status_changed: bool,
    pub(crate) terminal: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EntryStatusOutcome {
    Updated(EntryStatusUpdate),
    MissingEntry,
    StatusNotDerivable,
}

pub(crate) struct DownloadsState {
    pub(crate) entries: Vec<DownloadEntry>,
    pub(crate) shares: Vec<ShareEntry>,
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
    pub(crate) remove_in_progress: Option<String>,
    pub(crate) remove_plan_generation: u64,
    pub(crate) export_generation: u64,
    pub(crate) pending_completion_checks: HashSet<String>,
    pub(crate) pending_torrent_stores: HashSet<String>,
    pub(crate) pending_completed_seed_checks: HashSet<String>,
    pub(crate) unprotected_entries: HashSet<String>,
    pub(crate) unprotected_shares: HashSet<String>,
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
            shares: Vec::new(),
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
            remove_in_progress: None,
            remove_plan_generation: 0,
            export_generation: 0,
            pending_completion_checks: HashSet::new(),
            pending_torrent_stores: HashSet::new(),
            pending_completed_seed_checks: HashSet::new(),
            unprotected_entries: HashSet::new(),
            unprotected_shares: HashSet::new(),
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

    pub(crate) fn set_share_unprotected(&mut self, id: &str, unprotected: bool) {
        if unprotected {
            self.unprotected_shares.insert(id.to_string());
        } else {
            self.unprotected_shares.remove(id);
        }
    }

    pub(crate) fn remove_share(&mut self, id: &str) -> Option<ShareEntry> {
        self.set_share_unprotected(id, false);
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

    pub(crate) fn insert_entry(&mut self, entry: DownloadEntry) {
        self.entries.insert(0, entry);
    }

    pub(crate) fn set_entry_unprotected(&mut self, id: &str, unprotected: bool) {
        if unprotected {
            self.unprotected_entries.insert(id.to_string());
        } else {
            self.unprotected_entries.remove(id);
        }
    }

    pub(crate) fn remove_entry(&mut self, id: &str) -> Option<DownloadEntry> {
        self.set_entry_unprotected(id, false);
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

    pub(crate) fn apply_entry_status_progress(
        &mut self,
        id: &str,
        progress: &DownloadProgress,
        derive_status: impl FnOnce(&DownloadEntry) -> Option<DownloadStatus>,
    ) -> EntryStatusOutcome {
        let Some(index) = self.entry_index(id) else {
            return EntryStatusOutcome::MissingEntry;
        };
        let old_entry = &self.entries[index];
        let Some(new_status) = derive_status(old_entry) else {
            return EntryStatusOutcome::StatusNotDerivable;
        };
        let old_status = old_entry.status.clone();
        let old_session = old_entry.session.clone();
        let title = old_entry.title.clone();
        let kind = old_entry.kind;
        let entry = &mut self.entries[index];
        entry.session.apply_progress(progress);
        if let DownloadStatus::Completed { path } | DownloadStatus::Seeding { path, .. } =
            &new_status
        {
            entry.session.completed_path = Some(path.clone());
        }
        let session_changed = entry.session != old_session;
        let status_changed = entry.status != new_status;
        if status_changed {
            entry.status = new_status.clone();
        }
        let terminal = new_status.is_terminal();
        if terminal {
            self.set_entry_unprotected(id, false);
        }
        EntryStatusOutcome::Updated(EntryStatusUpdate {
            old_status,
            new_status,
            title,
            kind,
            session_changed,
            status_changed,
            terminal,
        })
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

    #[cfg(feature = "vistora-tests")]
    fn downloads_state_fixture(cx: &mut gpui_kit::TestAppContext) -> DownloadsState {
        use gpui_kit::AppContext as _;

        struct FixtureView;
        impl gpui_kit::Render for FixtureView {
            fn render(
                &mut self,
                _window: &mut gpui_kit::Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl gpui_kit::IntoElement {
                gpui_kit::div()
            }
        }

        let mut created = None;
        let _handle = cx.open_window(
            gpui_kit::size(gpui_kit::px(320.), gpui_kit::px(240.)),
            |window, cx| {
                let view = cx.new(|_| FixtureView);
                created = Some(DownloadsState::new(
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    PathBuf::from("/tmp/downloads"),
                    "Downloads".to_string(),
                ));
                gpui_kit::base::Root::new(view, window, cx)
            },
        );
        created.expect("window builder ran")
    }

    #[cfg(feature = "vistora-tests")]
    fn entry(id: &str, status: DownloadStatus) -> DownloadEntry {
        DownloadEntry {
            id: id.to_string(),
            title: format!("Title {id}"),
            origin: DownloadOrigin::Title {
                query: "query".to_string(),
            },
            kind: DownloadKind::Torrent,
            season: None,
            episode: None,
            episode_label: None,
            poster_path: None,
            folder: PathBuf::from("/tmp/downloads").join(id),
            status,
            session: crate::services::downloads_service::TorrentSessionMeta::default(),
            seeding_prompt: false,
        }
    }

    #[cfg(feature = "vistora-tests")]
    fn progress(file_len: Option<u64>) -> DownloadProgress {
        DownloadProgress {
            state: crate::services::downloads_service::EngineDownloadState::Downloading,
            progress_bytes: 0,
            total_bytes: 0,
            download_bps: 0,
            upload_bps: 0,
            uploaded_bytes: 0,
            peers: None,
            file_index: Some(2),
            file_len,
            file_path: None,
            error: None,
        }
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn apply_entry_status_progress_updates_session_completed_path_and_flags(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = downloads_state_fixture(cx);
        let old_status = DownloadStatus::Checking {
            progress_bytes: 1,
            total_bytes: 2,
        };
        state.insert_entry(entry("dl-1", old_status.clone()));
        let path = PathBuf::from("/tmp/downloads/dl-1/Movie.mkv");
        let new_status = DownloadStatus::Seeding {
            path: path.clone(),
            total_bytes: 2,
            uploaded_bytes: 0,
            upload_bps: 0,
            peers: Some(1),
        };

        let outcome = state
            .apply_entry_status_progress("dl-1", &progress(Some(64)), |_| Some(new_status.clone()));

        let EntryStatusOutcome::Updated(update) = outcome else {
            panic!("expected updated status, got {outcome:?}");
        };
        assert_eq!(update.old_status, old_status);
        assert_eq!(update.new_status, new_status);
        assert!(update.session_changed);
        assert!(update.status_changed);
        assert!(!update.terminal);
        let current = state.entry("dl-1").expect("entry exists");
        assert_eq!(current.status, new_status);
        assert_eq!(current.session.file_index, Some(2));
        assert_eq!(current.session.file_len, Some(64));
        assert_eq!(
            current.session.completed_path.as_deref(),
            Some(path.as_path())
        );

        let outcome = state
            .apply_entry_status_progress("dl-1", &progress(None), |_| Some(new_status.clone()));
        let EntryStatusOutcome::Updated(update) = outcome else {
            panic!("expected repeated update, got {outcome:?}");
        };
        assert!(!update.session_changed);
        assert!(!update.status_changed);
        assert!(!update.terminal);
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn apply_entry_status_progress_handles_missing_non_derivable_and_terminal(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = downloads_state_fixture(cx);
        state.insert_entry(entry(
            "dl-2",
            DownloadStatus::Downloading {
                progress_bytes: 1,
                total_bytes: 2,
                download_bps: 0,
                upload_bps: 0,
                uploaded_bytes: 0,
                peers: None,
            },
        ));
        state.unprotected_entries.insert("dl-2".to_string());
        state.unprotected_entries.insert("other".to_string());

        let outcome = state.apply_entry_status_progress("dl-2", &progress(None), |_| None);
        assert_eq!(outcome, EntryStatusOutcome::StatusNotDerivable);
        assert!(state.unprotected_entries.contains("dl-2"));
        assert!(matches!(
            state.entry("dl-2").map(|entry| &entry.status),
            Some(DownloadStatus::Downloading { .. })
        ));

        let completed = DownloadStatus::Completed {
            path: PathBuf::from("/tmp/downloads/dl-2/Movie.mkv"),
        };
        let outcome = state
            .apply_entry_status_progress("dl-2", &progress(Some(8)), |_| Some(completed.clone()));
        let EntryStatusOutcome::Updated(update) = outcome else {
            panic!("expected terminal update, got {outcome:?}");
        };
        assert!(update.terminal);
        assert!(update.session_changed);
        assert!(update.status_changed);
        assert!(!state.unprotected_entries.contains("dl-2"));
        assert!(state.unprotected_entries.contains("other"));
        assert_eq!(
            state.entry("dl-2").map(|entry| &entry.status),
            Some(&completed)
        );

        let missing = state.apply_entry_status_progress("missing", &progress(None), |_| {
            panic!("missing entry must not derive status")
        });
        assert_eq!(missing, EntryStatusOutcome::MissingEntry);
    }

    #[cfg(feature = "vistora-tests")]
    fn share_entry(id: &str) -> ShareEntry {
        ShareEntry {
            id: id.to_string(),
            name: format!("Share {id}"),
            source: PathBuf::from(format!("/tmp/downloads/{id}")),
            infohash: "a".repeat(40),
            magnet: format!("magnet:?xt=urn:btih:{}", "a".repeat(40)),
            progress: ShareProgress {
                state: ShareState::Seeding,
                total_bytes: 1,
                verified_bytes: 1,
                uploaded_bytes: 0,
                upload_bps: 0,
                peers: None,
                error: None,
            },
        }
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn removal_clears_unprotected_registry_entries_for_only_the_removed_id(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = downloads_state_fixture(cx);
        for id in ["entry-a", "entry-b"] {
            state.insert_entry(entry(
                id,
                DownloadStatus::Completed {
                    path: PathBuf::from(format!("/tmp/downloads/{id}/Movie.mkv")),
                },
            ));
            state.unprotected_entries.insert(id.to_string());
        }
        state.unprotected_entries.insert("orphan".to_string());

        let removed = state.remove_entry("entry-a").expect("entry removed");
        assert_eq!(removed.id, "entry-a");
        assert!(!state.unprotected_entries.contains("entry-a"));
        assert!(state.unprotected_entries.contains("entry-b"));
        assert!(state.unprotected_entries.contains("orphan"));

        for id in ["share-a", "share-b"] {
            state.shares.push(share_entry(id));
            state.unprotected_shares.insert(id.to_string());
        }
        state.unprotected_shares.insert("share-orphan".to_string());

        let removed = state.remove_share("share-a").expect("share removed");
        assert_eq!(removed.id, "share-a");
        assert!(!state.unprotected_shares.contains("share-a"));
        assert!(state.unprotected_shares.contains("share-b"));
        assert!(state.unprotected_shares.contains("share-orphan"));
        assert!(state.remove_share("missing").is_none());
        assert!(state.unprotected_shares.contains("share-orphan"));
    }
}
