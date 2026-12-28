use std::path::PathBuf;

use super::cards::status_actions;
use super::formatting::{
    bounded_display, clamp_percent, format_download_bytes, format_speed, share_status_text,
    status_text,
};
use super::*;
use crate::services::downloads_service::ShareProgress;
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

#[test]
fn bounded_display_collapses_whitespace_and_truncates() {
    assert_eq!(bounded_display("  a\n b  ", 10), "a b");
    assert_eq!(bounded_display("0123456789abcdef", 8), "0123456…");
    assert_eq!(bounded_display("short", 10), "short");
}
