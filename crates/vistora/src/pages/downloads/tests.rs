use std::path::PathBuf;

use gpui_kit::assets::IconName;

use super::cards::{action_presentation, below_card_actions, play_action, status_actions};
use super::formatting::{
    clamp_percent, format_download_bytes, format_speed, share_status_text, status_text,
};
use super::*;
use crate::services::downloads_service::ShareProgress;
use crate::services::text::collapse_and_truncate;
use crate::state::downloads_state::{DownloadKind, DownloadOrigin, DownloadStatus};

#[test]
fn byte_and_speed_formatting_use_decimal_units() {
    assert_eq!(format_download_bytes(0), "0 B");
    assert_eq!(format_download_bytes(1023), "1023 B");
    assert_eq!(format_download_bytes(1024), "1.0 KB");
    assert_eq!(format_download_bytes(1_258_291), "1.2 MB");
    assert_eq!(format_download_bytes(1_395_864_371), "1.3 GB");
    assert_eq!(format_speed(1_258_291), "1.2 MB/s");
    assert_eq!(format_speed(0), "0 B/s");
}

#[test]
fn byte_and_speed_formatting_promote_at_rounded_unit_boundaries() {
    assert_eq!(format_download_bytes(1_048_524), "1023.9 KB");
    assert_eq!(format_download_bytes(1_048_575), "1.0 MB");
    assert_eq!(format_download_bytes(1_073_741_823), "1.0 GB");
    assert_eq!(format_download_bytes(1_099_511_627_775), "1.0 TB");
    assert_eq!(format_speed(1_048_575), "1.0 MB/s");
    assert_eq!(format_download_bytes(u64::MAX), "16777216.0 TB");
}

#[test]
fn percent_clamps_to_zero_through_one_hundred() {
    assert_eq!(clamp_percent(0, 0), 0);
    assert_eq!(clamp_percent(5, 0), 0);
    assert_eq!(clamp_percent(0, 100), 0);
    assert_eq!(clamp_percent(42, 100), 42);
    assert_eq!(clamp_percent(100, 100), 100);
    assert_eq!(clamp_percent(150, 100), 100);
    assert_eq!(clamp_percent(u64::MAX, u64::MAX), 100);
}

#[test]
fn rate_limit_formatting_and_policy_labels_cover_steps() {
    assert_eq!(format_rate_limit(0), "Unlimited");
    assert_eq!(format_rate_limit(256 * 1024), "256.0 KB/s");
    assert_eq!(format_rate_limit(32 * 1024 * 1024), "32.0 MB/s");
    assert_eq!(seeding_policy_label(SeedingPolicy::Ask), "Ask");
    assert_eq!(seeding_policy_label(SeedingPolicy::Seed), "Always");
    assert_eq!(seeding_policy_label(SeedingPolicy::Stop), "Off");
}

#[test]
fn status_text_lines_cover_every_download_state() {
    assert_eq!(status_text(&DownloadStatus::Resolving), "Finding peers…");
    assert_eq!(
        status_text(&DownloadStatus::Failed {
            message: "torrent failed: metadata timed out after 5 minutes; check your connection, confirm seeders, then Retry".to_string(),
        }),
        "Failed · torrent failed: metadata timed out after 5 minutes; check your connection, confirm seeders, then Retry"
    );
    assert_eq!(
        status_text(&DownloadStatus::Checking {
            progress_bytes: 12_582_912,
            total_bytes: 31_457_280,
        }),
        "Checking… · 40% · 12.0 MB of 30.0 MB"
    );
    assert_eq!(
        status_text(&DownloadStatus::Downloading {
            progress_bytes: 12_582_912,
            total_bytes: 31_457_280,
            download_bps: 1_258_291,
            upload_bps: 512 * 1024,
            uploaded_bytes: 6_291_456,
            peers: Some(2),
        }),
        "Downloading · 40% · ↓ 1.2 MB/s · uploaded 6.0 MB (20%) · ↑ 512.0 KB/s · 2 peers · 12.0 MB of 30.0 MB"
    );
    assert_eq!(
        status_text(&DownloadStatus::Downloading {
            progress_bytes: 0,
            total_bytes: 0,
            download_bps: 0,
            upload_bps: 0,
            uploaded_bytes: 0,
            peers: Some(1),
        }),
        "Downloading · 0% · ↓ 0 B/s · uploaded 0 B · ↑ 0 B/s · 1 peer · 0 B downloaded"
    );
    assert_eq!(
        status_text(&DownloadStatus::Paused {
            progress_bytes: 420,
            total_bytes: 1000,
        }),
        "Paused · 42%"
    );
    assert_eq!(
        status_text(&DownloadStatus::Seeding {
            path: PathBuf::from("/tmp/downloads/Film/Movie.mkv"),
            total_bytes: 31_457_280,
            uploaded_bytes: 12_582_912,
            upload_bps: 512 * 1024,
            peers: Some(1),
        }),
        "Seeding · uploaded 12.0 MB (40%) · ↑ 512.0 KB/s · 1 peer"
    );
    assert_eq!(
        status_text(&DownloadStatus::Completed {
            path: PathBuf::from("/tmp/downloads/Film/Movie.mkv"),
        }),
        "Completed · Movie.mkv"
    );
    assert_eq!(
        status_text(&DownloadStatus::Failed {
            message: "VPN is required".to_string(),
        }),
        "Failed · VPN is required"
    );
    assert_eq!(status_text(&DownloadStatus::Cancelling), "Stopping…");
}

#[test]
fn share_status_text_covers_checking_seeding_paused_and_failed() {
    assert_eq!(
        share_status_text(&ShareProgress {
            state: ShareState::Checking,
            total_bytes: 1000,
            verified_bytes: 420,
            uploaded_bytes: 0,
            upload_bps: 0,
            peers: None,
            error: None,
        }),
        "Verifying… · 42% · 420 B of 1000 B"
    );
    assert_eq!(
        share_status_text(&ShareProgress {
            state: ShareState::Seeding,
            total_bytes: 1000,
            verified_bytes: 1000,
            uploaded_bytes: 250,
            upload_bps: 512,
            peers: Some(0),
            error: None,
        }),
        "Seeding · uploaded 250 B (25%) · ↑ 512 B/s · 0 peers"
    );
    assert_eq!(
        share_status_text(&ShareProgress {
            state: ShareState::Paused,
            total_bytes: 1000,
            verified_bytes: 1000,
            uploaded_bytes: 250,
            upload_bps: 0,
            peers: None,
            error: None,
        }),
        "Paused seeding · uploaded 250 B (25%) · ↑ 0 B/s"
    );
    assert_eq!(
        share_status_text(&ShareProgress {
            state: ShareState::Failed,
            total_bytes: 0,
            verified_bytes: 0,
            uploaded_bytes: 0,
            upload_bps: 0,
            peers: None,
            error: Some("refused".to_string()),
        }),
        "Failed · refused"
    );
    assert_eq!(
        share_status_text(&ShareProgress {
            state: ShareState::Stopped,
            total_bytes: 0,
            verified_bytes: 0,
            uploaded_bytes: 0,
            upload_bps: 0,
            peers: None,
            error: None,
        }),
        "Stopped"
    );
}

#[test]
fn finding_peers_status_offers_cancel_action() {
    let entry = DownloadEntry {
        id: "resolve1".to_string(),
        title: "Movie".to_string(),
        origin: DownloadOrigin::Magnet {
            magnet: format!("magnet:?xt=urn:btih:{}", "a".repeat(40)),
        },
        kind: DownloadKind::Torrent,
        season: None,
        episode: None,
        episode_label: None,
        poster_path: None,
        folder: PathBuf::from("/tmp/downloads/resolve1"),
        status: DownloadStatus::Resolving,
        session: crate::services::downloads_service::TorrentSessionMeta::default(),
        seeding_prompt: false,
    };
    assert_eq!(entry.status.badge_label(), "Finding peers…");
    assert_eq!(
        status_actions(&entry),
        vec![DownloadAction::Cancel("resolve1".to_string())]
    );
}

#[test]
fn stored_seed_checking_row_offers_pause_without_cancel() {
    let entry = DownloadEntry {
        id: "stored1".to_string(),
        title: "Stored Seed".to_string(),
        origin: DownloadOrigin::Magnet {
            magnet: format!("magnet:?xt=urn:btih:{}", "a".repeat(40)),
        },
        kind: DownloadKind::Torrent,
        season: None,
        episode: None,
        episode_label: None,
        poster_path: None,
        folder: PathBuf::from("/tmp/downloads/stored1"),
        status: DownloadStatus::Checking {
            progress_bytes: 0,
            total_bytes: 1024,
        },
        session: crate::services::downloads_service::TorrentSessionMeta::default(),
        seeding_prompt: false,
    };
    assert_eq!(
        status_actions(&entry),
        vec![
            DownloadAction::Pause("stored1".to_string()),
            DownloadAction::Cancel("stored1".to_string()),
        ]
    );
    let stored_seed = DownloadEntry {
        session: crate::services::downloads_service::TorrentSessionMeta {
            torrent_path: Some(PathBuf::from("/tmp/state/vistora-torrent-stored1.torrent")),
            completed_path: Some(PathBuf::from("/tmp/downloads/stored1/Movie.mkv")),
            ..crate::services::downloads_service::TorrentSessionMeta::default()
        },
        ..entry
    };
    assert_eq!(
        status_actions(&stored_seed),
        vec![DownloadAction::Pause("stored1".to_string())],
        "cancel is hidden when stored-seed cancel would refuse"
    );
}

#[test]
fn completed_torrent_actions_include_export_and_safe_remove() {
    let entry = DownloadEntry {
        id: "done1".to_string(),
        title: "Movie".to_string(),
        origin: DownloadOrigin::Magnet {
            magnet: format!("magnet:?xt=urn:btih:{}", "a".repeat(40)),
        },
        kind: DownloadKind::Torrent,
        season: None,
        episode: None,
        episode_label: None,
        poster_path: None,
        folder: PathBuf::from("/tmp/downloads/done1"),
        status: DownloadStatus::Completed {
            path: PathBuf::from("/tmp/downloads/done1/Movie.mkv"),
        },
        session: crate::services::downloads_service::TorrentSessionMeta::default(),
        seeding_prompt: true,
    };
    let actions = status_actions(&entry);
    assert!(actions.contains(&DownloadAction::Play("done1".to_string())));
    assert!(actions.contains(&DownloadAction::ExportTorrent("done1".to_string())));
    assert!(actions.contains(&DownloadAction::RequestRemove("done1".to_string())));
}

fn download_entry(id: &str, kind: DownloadKind, status: DownloadStatus) -> DownloadEntry {
    DownloadEntry {
        id: id.to_string(),
        title: format!("Title {id}"),
        origin: DownloadOrigin::Title {
            query: "Test query".to_string(),
        },
        kind,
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

type PresentationCase = (DownloadAction, &'static str, &'static str, IconName);

fn static_presentation_cases() -> Vec<PresentationCase> {
    vec![
        (
            DownloadAction::Submit,
            "add",
            "DOWNLOAD",
            IconName::Download,
        ),
        (
            DownloadAction::CancelRemoveConfirm,
            "remove-cancel",
            "Cancel",
            IconName::X,
        ),
        (
            DownloadAction::OpenShare,
            "share-open",
            "Share…",
            IconName::FolderOpen,
        ),
        (
            DownloadAction::CloseShare,
            "share-close",
            "Close",
            IconName::X,
        ),
        (
            DownloadAction::SubmitShare,
            "share-submit",
            "Share",
            IconName::FolderOpen,
        ),
        (
            DownloadAction::ConfirmExport,
            "export-confirm",
            "Export",
            IconName::Download,
        ),
        (
            DownloadAction::CancelExport,
            "export-cancel",
            "Cancel",
            IconName::X,
        ),
        (
            DownloadAction::PauseAll,
            "pause-all",
            "Pause all",
            IconName::Pause,
        ),
        (
            DownloadAction::ResumeAll,
            "resume-all",
            "Resume all",
            IconName::Play,
        ),
        (
            DownloadAction::CycleSeedingPolicy,
            "seeding-policy",
            "Seeding policy",
            IconName::Magnet,
        ),
        (
            DownloadAction::AdjustDownloadLimit(false),
            "download-limit",
            "Download limit",
            IconName::Minus,
        ),
        (
            DownloadAction::AdjustUploadLimit(true),
            "upload-limit",
            "Upload limit",
            IconName::Plus,
        ),
    ]
}

fn row_presentation_cases(id: &str) -> Vec<PresentationCase> {
    let id = id.to_string();
    vec![
        (
            DownloadAction::Play(id.clone()),
            "play",
            "Play",
            IconName::Play,
        ),
        (
            DownloadAction::Pause(id.clone()),
            "pause",
            "Pause",
            IconName::Pause,
        ),
        (
            DownloadAction::Resume(id.clone()),
            "resume",
            "Resume",
            IconName::Play,
        ),
        (
            DownloadAction::Cancel(id.clone()),
            "cancel",
            "Cancel",
            IconName::X,
        ),
        (
            DownloadAction::Retry(id.clone()),
            "retry",
            "Retry",
            IconName::RotateCw,
        ),
        (
            DownloadAction::ExportTorrent(id.clone()),
            "export",
            "Export .torrent",
            IconName::Download,
        ),
        (
            DownloadAction::RequestRemove(id.clone()),
            "remove",
            "Remove",
            IconName::Trash,
        ),
        (
            DownloadAction::RemoveKeep(id.clone()),
            "remove-keep",
            "Keep files",
            IconName::Check,
        ),
        (
            DownloadAction::RemoveDelete(id.clone()),
            "remove-delete",
            "Delete files",
            IconName::Trash,
        ),
        (
            DownloadAction::CopyShareMagnet(id.clone()),
            "share-copy",
            "Copy magnet",
            IconName::Copy,
        ),
        (
            DownloadAction::PauseShare(id.clone()),
            "share-pause",
            "Pause",
            IconName::Pause,
        ),
        (
            DownloadAction::ResumeShare(id.clone()),
            "share-resume",
            "Resume",
            IconName::Play,
        ),
        (
            DownloadAction::StopShare(id.clone()),
            "share-stop",
            "Stop",
            IconName::X,
        ),
        (
            DownloadAction::ExportShare(id.clone()),
            "share-export",
            "Export .torrent",
            IconName::Download,
        ),
        (
            DownloadAction::SeedPromptAccept(id.clone()),
            "seed-yes",
            "Seed",
            IconName::Play,
        ),
        (
            DownloadAction::SeedPromptDecline(id.clone()),
            "seed-no",
            "Stop seeding",
            IconName::X,
        ),
    ]
}

fn assert_presentation_cases(cases: &[PresentationCase]) {
    for (action, prefix, label, icon) in cases {
        let got = action_presentation(action);
        assert_eq!(got.prefix, *prefix, "prefix for {action:?}");
        assert_eq!(got.label, *label, "label for {action:?}");
        assert_eq!(got.icon, *icon, "icon for {action:?}");
    }
}

#[test]
fn action_presentation_metadata_covers_every_download_action() {
    assert_presentation_cases(&static_presentation_cases());
    assert_presentation_cases(&row_presentation_cases("row"));
}

#[test]
fn card_play_overlay_owns_play_action_and_leaves_secondary_actions_below() {
    let completed_torrent = download_entry(
        "done1",
        DownloadKind::Torrent,
        DownloadStatus::Completed {
            path: PathBuf::from("/tmp/downloads/done1/Movie.mkv"),
        },
    );
    assert_eq!(
        play_action(&completed_torrent),
        Some(DownloadAction::Play("done1".to_string()))
    );
    assert_eq!(
        below_card_actions(&completed_torrent),
        vec![
            DownloadAction::ExportTorrent("done1".to_string()),
            DownloadAction::RequestRemove("done1".to_string()),
        ]
    );

    let completed_link = download_entry(
        "done2",
        DownloadKind::Link,
        DownloadStatus::Completed {
            path: PathBuf::from("/tmp/downloads/done2/Movie.mp4"),
        },
    );
    assert_eq!(
        play_action(&completed_link),
        Some(DownloadAction::Play("done2".to_string()))
    );
    assert_eq!(
        below_card_actions(&completed_link),
        vec![DownloadAction::RequestRemove("done2".to_string())]
    );

    let seeding = download_entry(
        "seed1",
        DownloadKind::Torrent,
        DownloadStatus::Seeding {
            path: PathBuf::from("/tmp/downloads/seed1/Movie.mkv"),
            total_bytes: 100,
            uploaded_bytes: 10,
            upload_bps: 5,
            peers: Some(1),
        },
    );
    assert_eq!(
        play_action(&seeding),
        Some(DownloadAction::Play("seed1".to_string()))
    );
    assert_eq!(
        below_card_actions(&seeding),
        vec![
            DownloadAction::Pause("seed1".to_string()),
            DownloadAction::ExportTorrent("seed1".to_string()),
            DownloadAction::RequestRemove("seed1".to_string()),
        ]
    );

    let paused = download_entry(
        "pause1",
        DownloadKind::Link,
        DownloadStatus::Paused {
            progress_bytes: 1,
            total_bytes: 2,
        },
    );
    assert_eq!(play_action(&paused), None);
    assert_eq!(below_card_actions(&paused), status_actions(&paused));

    let failed = download_entry(
        "fail1",
        DownloadKind::Torrent,
        DownloadStatus::Failed {
            message: "VPN not detected".to_string(),
        },
    );
    assert_eq!(play_action(&failed), None);
    assert_eq!(below_card_actions(&failed), status_actions(&failed));
}

#[test]
fn bounded_display_collapses_whitespace_and_truncates() {
    assert_eq!(collapse_and_truncate("  a\n b  ", 10), "a b");
    assert_eq!(collapse_and_truncate("0123456789abcdef", 8), "0123456…");
    assert_eq!(collapse_and_truncate("short", 10), "short");
}

#[cfg(feature = "vistora-tests")]
fn visible_bounds(window: &gpui_kit::Window, id: &str) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    use gpui_kit::test::{ElementSnapshot, TestWindowExt as _};

    let element_id = gpui_kit::ElementId::from(id.to_owned());
    window
        .find_all(element_id.clone())
        .into_iter()
        .find(ElementSnapshot::visible)
        .unwrap_or_else(|| panic!("no visible element with id {id:?}"))
        .bounds()
}

#[cfg(feature = "vistora-tests")]
fn assert_play_on_artwork(window: &gpui_kit::Window, id: &str) {
    use gpui_kit::test::TestWindowExt as _;

    let artwork = visible_bounds(window, &format!("download-artwork-{id}"));
    let play = visible_bounds(window, &format!("download-play-{id}"));
    let overlay = visible_bounds(window, &format!("download-play-overlay-{id}"));
    for (name, bounds) in [("play", play), ("overlay", overlay)] {
        assert!(
            bounds.left() >= artwork.left()
                && bounds.right() <= artwork.right()
                && bounds.top() >= artwork.top()
                && bounds.bottom() <= artwork.bottom(),
            "{name} must sit inside the poster card: {name}={bounds:?} artwork={artwork:?}"
        );
    }
    let play_id = gpui_kit::ElementId::from(format!("download-play-{id}"));
    assert_eq!(
        window
            .find_all(play_id.clone())
            .iter()
            .filter(|snapshot| snapshot.visible())
            .count(),
        1,
        "exactly one Play action renders for {id}"
    );
    assert_eq!(
        window
            .try_find(play_id)
            .and_then(|snapshot| snapshot.label().map(str::to_owned)),
        Some("Play".to_string()),
        "the on-card Play control keeps its accessible name"
    );
    let export = visible_bounds(window, &format!("download-export-{id}"));
    assert!(
        export.top() >= artwork.bottom(),
        "secondary export action stays below the artwork: export={export:?} artwork={artwork:?}"
    );
    let remove = visible_bounds(window, &format!("download-remove-{id}"));
    assert!(
        remove.top() >= artwork.bottom(),
        "secondary remove action stays below the artwork: remove={remove:?} artwork={artwork:?}"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn completed_download_play_button_sits_on_card_at_desktop_and_narrow_widths(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, px, size};

    use crate::app_profiles::test_support::open_shell;
    use crate::navigation::Page;

    let harness = open_shell(cx);
    let folder = harness.state_root().join("downloads").join("done1");
    std::fs::create_dir_all(&folder).expect("create download folder");
    let file = folder.join("Movie.mkv");
    std::fs::write(&file, b"video").expect("write completed download");
    let entry = DownloadEntry {
        id: "done1".to_string(),
        title: "Downloaded Film".to_string(),
        origin: DownloadOrigin::Title {
            query: "Downloaded Film".to_string(),
        },
        kind: DownloadKind::Torrent,
        season: None,
        episode: None,
        episode_label: None,
        poster_path: None,
        folder,
        status: DownloadStatus::Completed { path: file },
        session: crate::services::downloads_service::TorrentSessionMeta::default(),
        seeding_prompt: false,
    };
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.page = Page::Downloads;
            view.downloads_ctl.insert_entry(entry);
            cx.notify();
        });
    });
    cx.run_until_parked();
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_play_on_artwork(window, "done1");
    })
    .expect("render desktop downloads");
    cx.simulate_window_resize(harness.handle.into(), size(px(390.), px(900.)));
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_play_on_artwork(window, "done1");
    })
    .expect("render narrow downloads");
}

#[cfg(feature = "vistora-tests")]
mod ui {
    use std::cell::RefCell;
    use std::collections::HashSet;
    use std::path::PathBuf;
    use std::rc::Rc;

    use gpui_kit::base::Root;
    use gpui_kit::component::input::InputState;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Role,
        Styled as _, TestAppContext, Window, WindowHandle, div, px, size,
    };

    use super::super::{ActionHandler, DownloadAction, DownloadsRenderInputs, render};
    use super::download_entry;
    use crate::components::no_vpn::NO_VPN_ACCESSIBLE_LABEL;
    use crate::services::downloads_service::{SeedingPolicy, ShareProgress, ShareState};
    use crate::state::downloads_state::{
        DownloadEntry, DownloadKind, DownloadStatus, ExportDialog, ExportTarget, RemoveConfirm,
        ShareEntry,
    };

    struct DownloadsHarness {
        entries: Vec<DownloadEntry>,
        shares: Vec<ShareEntry>,
        unprotected_entries: HashSet<String>,
        unprotected_shares: HashSet<String>,
        add_input: Entity<InputState>,
        share_input: Entity<InputState>,
        export_input: Entity<InputState>,
        add_error: Option<String>,
        share_dialog_open: bool,
        share_busy: bool,
        share_error: Option<String>,
        share_feedback: Option<String>,
        export_dialog: Option<ExportDialog>,
        export_feedback: Option<String>,
        remove_confirm: Option<RemoveConfirm>,
        seeding_policy: SeedingPolicy,
        actions: Rc<RefCell<Vec<DownloadAction>>>,
    }

    impl DownloadsHarness {
        fn open(cx: &mut TestAppContext) -> (WindowHandle<Root>, Entity<Self>) {
            cx.update(|cx| {
                gpui_kit::init(cx);
                crate::theme::apply(cx);
            });
            let mut created = None;
            let handle = cx.open_window(size(px(1280.), px(2600.)), |window, cx| {
                let add_input = cx.new(|cx| InputState::new(window, cx));
                let share_input = cx.new(|cx| InputState::new(window, cx));
                let export_input = cx.new(|cx| InputState::new(window, cx));
                let view = cx.new(|_| Self {
                    entries: Vec::new(),
                    shares: Vec::new(),
                    unprotected_entries: HashSet::new(),
                    unprotected_shares: HashSet::new(),
                    add_input,
                    share_input,
                    export_input,
                    add_error: None,
                    share_dialog_open: false,
                    share_busy: false,
                    share_error: None,
                    share_feedback: None,
                    export_dialog: None,
                    export_feedback: None,
                    remove_confirm: None,
                    seeding_policy: SeedingPolicy::Ask,
                    actions: Rc::new(RefCell::new(Vec::new())),
                });
                created = Some(view.clone());
                Root::new(view, window, cx)
            });
            cx.run_until_parked();
            (handle, created.expect("window builder ran"))
        }
    }

    impl Render for DownloadsHarness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let viewport_width = window.viewport_size().width.as_f32();
            let actions = Rc::clone(&self.actions);
            let on_action: ActionHandler =
                Rc::new(move |action, _, _| actions.borrow_mut().push(action));
            let inputs = DownloadsRenderInputs {
                entries: &self.entries,
                shares: &self.shares,
                unprotected_entries: &self.unprotected_entries,
                unprotected_shares: &self.unprotected_shares,
                add_input: &self.add_input,
                share_input: &self.share_input,
                export_input: &self.export_input,
                add_error: self.add_error.as_deref(),
                share_dialog_open: self.share_dialog_open,
                share_busy: self.share_busy,
                share_error: self.share_error.as_deref(),
                share_feedback: self.share_feedback.as_deref(),
                export_dialog: self.export_dialog.as_ref(),
                export_feedback: self.export_feedback.as_deref(),
                remove_confirm: self.remove_confirm.as_ref(),
                download_dir_label: "Downloads",
                seeding_policy: self.seeding_policy,
                download_limit_bps: 0,
                upload_limit_bps: 0,
                columns: 3,
                viewport_width,
                on_action,
            };
            div()
                .size_full()
                .child(render(&inputs, cx).into_any_element())
        }
    }

    fn completed_entry(id: &str) -> DownloadEntry {
        let mut entry = download_entry(
            id,
            DownloadKind::Torrent,
            DownloadStatus::Completed {
                path: PathBuf::from(format!("/tmp/{id}.mkv")),
            },
        );
        entry.seeding_prompt = true;
        entry
    }

    fn quiet_entry(id: &str) -> DownloadEntry {
        download_entry(
            id,
            DownloadKind::Torrent,
            DownloadStatus::Completed {
                path: PathBuf::from(format!("/tmp/{id}.mkv")),
            },
        )
    }

    fn share(id: &str, state: ShareState) -> ShareEntry {
        ShareEntry {
            id: id.to_string(),
            name: format!("Shared {id}"),
            source: PathBuf::from(format!("/tmp/{id}")),
            infohash: "a".repeat(40),
            magnet: format!("magnet:?xt=urn:btih:{}", "a".repeat(40)),
            progress: ShareProgress {
                state,
                total_bytes: 100,
                verified_bytes: 100,
                uploaded_bytes: 10,
                upload_bps: 5,
                peers: Some(1),
                error: None,
            },
        }
    }

    fn assert_button(window: &Window, id: &'static str, label: &str) {
        let snapshot = window.find(id);
        assert!(snapshot.visible(), "{id} visible");
        assert_eq!(snapshot.role(), Some(Role::Button), "{id} role");
        assert_eq!(snapshot.label(), Some(label), "{id} label");
    }

    fn assert_status(window: &Window, id: &'static str, label: &str) {
        let snapshot = window.find(id);
        assert!(snapshot.visible(), "{id} visible");
        assert_eq!(snapshot.role(), Some(Role::Status), "{id} role");
        assert_eq!(snapshot.label(), Some(label), "{id} label");
    }

    fn assert_toolbar_copy(window: &Window) {
        assert_button(window, "downloads-share-open", "Share…");
        assert_button(window, "downloads-pause-all", "Pause all");
        assert_button(window, "downloads-resume-all", "Resume all");
        assert_eq!(
            window.find("downloads-seeding-toggle").label(),
            Some("Seeding: Always")
        );
        assert_eq!(
            window.find("downloads-limit-download-down").label(),
            Some("Decrease Download limit")
        );
        assert_eq!(
            window.find("downloads-limit-download-up").label(),
            Some("Increase Download limit")
        );
        assert_eq!(
            window.find("downloads-limit-upload-down").label(),
            Some("Decrease Upload limit")
        );
        assert_eq!(
            window.find("downloads-limit-upload-up").label(),
            Some("Increase Upload limit")
        );
    }

    fn assert_card_and_prompt_copy(window: &Window) {
        assert_button(window, "download-play-done", "Play");
        assert_button(window, "download-export-done", "Export .torrent");
        assert_button(window, "download-remove-done", "Remove");
        assert_button(window, "download-seed-yes-done", "Seed");
        assert_button(window, "download-seed-no-done", "Stop seeding");
        assert_eq!(
            window.find("download-seed-prompt-done").role(),
            Some(Role::Group)
        );
        assert_eq!(
            window.find("download-seed-prompt-done").label(),
            Some("Keep seeding Title done?")
        );
        assert!(window.try_find("download-seed-prompt-quiet").is_none());
        assert_eq!(
            window.find("download-no-vpn-done").role(),
            Some(Role::Status)
        );
        assert_eq!(
            window.find("download-no-vpn-done").label(),
            Some(NO_VPN_ACCESSIBLE_LABEL)
        );
        assert!(window.try_find("download-no-vpn-quiet").is_none());
    }

    fn assert_share_copy(window: &Window) {
        assert_eq!(window.find("share-no-vpn-seed").role(), Some(Role::Status));
        assert_eq!(
            window.find("share-no-vpn-seed").label(),
            Some(NO_VPN_ACCESSIBLE_LABEL)
        );
        assert!(window.try_find("share-no-vpn-paused").is_none());
        assert_button(window, "share-copy-seed", "Copy magnet");
        assert_button(window, "share-export-seed", "Export .torrent");
        assert_button(window, "share-pause-seed", "Pause");
        assert!(window.try_find("share-resume-seed").is_none());
        assert_button(window, "share-copy-paused", "Copy magnet");
        assert_button(window, "share-resume-paused", "Resume");
        assert_button(window, "share-stop-paused", "Stop");
        assert!(window.try_find("share-pause-paused").is_none());
        assert_status(
            window,
            "share-status-seed",
            "Seeding · uploaded 10 B (10%) · ↑ 5 B/s · 1 peer",
        );
    }

    fn assert_dialog_copy(window: &Window) {
        assert_eq!(
            window.find("downloads-share-dialog").role(),
            Some(Role::Dialog)
        );
        assert_button(window, "downloads-share-submit", "Share");
        assert_button(window, "downloads-share-close", "Cancel");
        assert_status(window, "downloads-share-error", "Couldn't share");
        assert_status(window, "downloads-share-feedback", "Copied magnet");
        assert_eq!(
            window.find("downloads-export-dialog").role(),
            Some(Role::Dialog)
        );
        assert_button(window, "downloads-export-confirm", "Export");
        assert_button(window, "downloads-export-cancel", "Cancel");
        assert_status(window, "downloads-export-error", "Couldn't export");
        assert_status(window, "downloads-export-feedback", "Exported .torrent");
        assert_eq!(
            window.find("downloads-remove-confirm").role(),
            Some(Role::Dialog)
        );
        assert_button(window, "downloads-remove-keep", "Keep files");
        assert_button(window, "downloads-remove-delete", "Delete files");
        assert_eq!(
            window.find("downloads-remove-delete").disabled(),
            Some(true)
        );
        assert_button(window, "downloads-remove-cancel", "Cancel");
        assert_status(window, "downloads-remove-error", "Couldn't remove");
        assert_status(window, "downloads-add-error", "Paste a magnet or URL");
    }

    #[gpui_kit::test]
    fn rendered_download_actions_keep_ids_labels_and_policy_gates(cx: &mut TestAppContext) {
        let (handle, page) = DownloadsHarness::open(cx);
        cx.update(|cx| {
            page.update(cx, |page, _| {
                page.entries.push(completed_entry("done"));
                page.entries.push(quiet_entry("quiet"));
                page.shares.push(share("seed", ShareState::Seeding));
                page.shares.push(share("paused", ShareState::Paused));
                page.unprotected_entries.insert("done".to_string());
                page.unprotected_shares.insert("seed".to_string());
                page.share_dialog_open = true;
                page.share_error = Some("Couldn't share".to_string());
                page.share_feedback = Some("Copied magnet".to_string());
                page.add_error = Some("Paste a magnet or URL".to_string());
                page.export_dialog = Some(ExportDialog {
                    target: ExportTarget::Entry("done".to_string()),
                    title: "Downloaded Film".to_string(),
                    error: Some("Couldn't export".to_string()),
                });
                page.export_feedback = Some("Exported .torrent".to_string());
                page.remove_confirm = Some(RemoveConfirm {
                    entry_id: "done".to_string(),
                    title: "Downloaded Film".to_string(),
                    paths: vec![PathBuf::from("/tmp/done.mkv")],
                    error: Some("Couldn't remove".to_string()),
                });
                page.seeding_policy = SeedingPolicy::Seed;
            });
        });
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            assert_toolbar_copy(window);
            assert_card_and_prompt_copy(window);
            assert_share_copy(window);
            assert_dialog_copy(window);
        })
        .expect("render downloads");
    }

    #[gpui_kit::test]
    fn share_busy_status_takes_precedence_over_error_copy(cx: &mut TestAppContext) {
        let (handle, page) = DownloadsHarness::open(cx);
        cx.update(|cx| {
            page.update(cx, |page, _| {
                page.share_dialog_open = true;
                page.share_busy = true;
                page.share_error = Some("ignored while busy".to_string());
            });
        });
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            assert_status(window, "downloads-share-status", "Preparing share…");
            assert!(window.try_find("downloads-share-error").is_none());
        })
        .expect("render busy share");
    }

    #[gpui_kit::test]
    fn download_status_badge_keeps_artwork_inset_and_accessibility(cx: &mut TestAppContext) {
        let (handle, page) = DownloadsHarness::open(cx);
        cx.update(|cx| {
            page.update(cx, |page, _| {
                page.entries.push(quiet_entry("badge"));
            });
        });
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            let artwork = window.find("download-artwork-badge").bounds();
            let badge = window.find("download-badge-badge");
            assert!(badge.visible());
            assert_eq!(badge.role(), Some(Role::Label));
            assert_eq!(badge.label(), Some("Completed"));
            let bounds = badge.bounds();
            let inset = px(0.625 * window.rem_size().as_f32());
            let top_inset = bounds.top() - artwork.top();
            let right_inset = artwork.right() - bounds.right();
            assert!(
                (top_inset - inset).abs() <= px(2.),
                "badge top inset {top_inset:?} stays close to rem inset {inset:?}"
            );
            assert!(
                (right_inset - inset).abs() <= px(2.),
                "badge right inset {right_inset:?} stays close to rem inset {inset:?}"
            );
            assert!(
                bounds.left() >= artwork.left() && bounds.bottom() <= artwork.bottom(),
                "badge sits inside artwork: badge={bounds:?} artwork={artwork:?}"
            );
        })
        .expect("render download badge");
    }

    #[gpui_kit::test]
    fn downloads_page_uses_responsive_horizontal_padding(cx: &mut TestAppContext) {
        use crate::theme::{REM_BASE_PX, page_padding_rems};

        let (handle, _page) = DownloadsHarness::open(cx);
        for viewport in [1440., 820., 390.] {
            cx.simulate_window_resize(handle.into(), size(px(viewport), px(1000.)));
            cx.update_window(handle.into(), |_, window, cx| {
                window.render_frame(cx);
                let padding = px(page_padding_rems(viewport) * REM_BASE_PX);
                let toolbar = window.find("downloads-toolbar").bounds();
                assert!(
                    (toolbar.left() - padding).abs() <= px(0.5),
                    "toolbar left inset at {viewport}px: {toolbar:?} expected {padding:?}"
                );
                assert!(
                    (toolbar.right() - (px(viewport) - padding)).abs() <= px(0.5),
                    "toolbar right inset at {viewport}px: {toolbar:?} expected {:?}",
                    px(viewport) - padding
                );
            })
            .expect("render downloads padding");
        }
    }
}
