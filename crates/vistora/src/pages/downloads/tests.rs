use std::path::PathBuf;

use super::cards::{below_card_actions, play_action, status_actions};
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
