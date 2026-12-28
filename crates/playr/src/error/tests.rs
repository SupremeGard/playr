use std::error::Error as _;

use super::*;

#[test]
fn search_json_keeps_the_parse_error_as_source() {
    let source: serde_json::Error =
        serde_json::from_str::<serde_json::Value>("{").expect_err("invalid JSON");
    let error = Error::SearchJson {
        service: "archive.org",
        source,
    };
    assert!(
        error
            .to_string()
            .starts_with("search failed: unreadable response from archive.org: "),
        "{error}"
    );
    assert!(error.source().is_some());
    assert_eq!(error.exit_code(), ExitCode::from(EXIT_FAILURE));
}

#[cfg(test)]
mod classification {
    use super::*;

    fn assert_classified(error: &Error, class: ErrorClass) {
        let code = match class {
            ErrorClass::Usage => EXIT_USAGE,
            ErrorClass::Unsupported => EXIT_UNSUPPORTED,
            ErrorClass::Runtime => EXIT_FAILURE,
        };
        assert_eq!(error.exit_code(), ExitCode::from(code), "{error:?}");
        assert_eq!(error.is_usage(), class == ErrorClass::Usage, "{error:?}");
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "exhaustive classification pin over every Error variant"
    )]
    fn every_variant_maps_to_its_exit_class() {
        let usage = [
            Error::EmptyPlayer,
            Error::NothingToPlay,
            Error::MagnetFlagsUnsupported,
            Error::InvalidPick { pick: 0 },
            Error::PickOutOfRange {
                pick: 1,
                available: 0,
            },
            Error::SubtitlePickOutOfRange {
                pick: 1,
                available: 0,
            },
            Error::StreamNeedsMerge,
            Error::NoWatchHistory,
            Error::InvalidHeight {
                value: "1".to_string(),
            },
            Error::TorrentVpnDown {
                wanted: "tun0".to_string(),
            },
            Error::TorrentVpnNotRouted {
                detail: "x".to_string(),
            },
            Error::BackupInvalid {
                detail: "x".to_string(),
            },
        ];
        for error in usage {
            assert_classified(&error, ErrorClass::Usage);
        }

        let unsupported = [
            Error::SeriesFinished {
                title: "x".to_string(),
                season: 1,
                episode: 1,
            },
            Error::NoVerifiedNextEpisode {
                title: "x".to_string(),
                season: 1,
                episode: 1,
            },
            Error::Unsupported {
                target: "x".to_string(),
                detail: "x".to_string(),
            },
            Error::NoMatch("x".to_string()),
            Error::ModerationBlocked {
                detail: "x".to_string(),
            },
        ];
        for error in unsupported {
            assert_classified(&error, ErrorClass::Unsupported);
        }

        let parse_error = serde_json::from_str::<serde_json::Value>("{").expect_err("invalid JSON");
        let runtime = [
            Error::PlayerMissing("vlc".to_string()),
            Error::YtDlpMissing,
            Error::YtDlpFailed {
                detail: "x".to_string(),
            },
            Error::YtDlpNoUrl,
            Error::YtDlpFormatsFailed,
            Error::YtDlpDownloadFailed,
            Error::YtDlpStreamCapture,
            Error::SearchNoResultList,
            Error::NoMagnetOnPage {
                engine: Engine::Yts,
                url: "x".to_string(),
            },
            Error::SearchNoFileList {
                identifier: "x".to_string(),
            },
            Error::SearchRequestFailed {
                detail: "x".to_string(),
            },
            Error::SearchJson {
                service: "archive.org",
                source: parse_error,
            },
            Error::InvalidMagnet {
                detail: "x".to_string(),
            },
            Error::TorrentMetadataTimeout,
            Error::TorrentNoPlayableFile,
            Error::RemoteVideoTooLarge {
                file: "x".to_string(),
                bytes: 1,
                limit_bytes: 1,
            },
            Error::InsufficientDiskSpace {
                path: std::path::PathBuf::from("/tmp/x"),
                required_bytes: 1,
                available_bytes: 1,
            },
            Error::TorrentFileNotFound {
                hint: "x".to_string(),
            },
            Error::TorrentFailed {
                detail: "x".to_string(),
            },
            Error::EmbeddedTorrentDisabled,
            Error::PlayerFailed {
                player: "vlc".to_string(),
                status: "1".to_string(),
            },
            Error::MissingOutput,
            Error::ToolDownloadFailed {
                tool: "yt-dlp",
                detail: "x".to_string(),
            },
            Error::ToolChecksumMismatch { tool: "yt-dlp" },
            Error::TempDir {
                path: std::path::PathBuf::from("/tmp/x"),
                source: std::io::Error::other("x"),
            },
            Error::Directory {
                path: std::path::PathBuf::from("/tmp/x"),
                source: std::io::Error::other("x"),
            },
            Error::StateInUse {
                path: std::path::PathBuf::from("/tmp/x"),
            },
            Error::Io(std::io::Error::other("x")),
        ];
        for error in runtime {
            assert_classified(&error, ErrorClass::Runtime);
        }
    }
}

#[cfg(test)]
mod structured_variants {
    use super::*;

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "table-driven Display/exit-code pin covering representative structured variants"
    )]
    fn structured_variants_preserve_messages_and_exit_codes() {
        let cases: [(Error, &str, u8); 22] = [
            (Error::EmptyPlayer, "--player is empty", EXIT_USAGE),
            (
                Error::NothingToPlay,
                "nothing to play\n  give a URL, a file, or a title: playr \"film title\"",
                EXIT_USAGE,
            ),
            (
                Error::MagnetFlagsUnsupported,
                "--print-url, --list-formats and --download are not supported for magnet links\n  \
                 play the magnet instead, or use find --list to browse torrent matches",
                EXIT_USAGE,
            ),
            (
                Error::TorrentVpnDown {
                    wanted: "tun0".to_string(),
                },
                "VPN is not connected: no tun0 interface found\n  \
                 connect your VPN, pass --vpn-iface <name>, or pass --allow-no-vpn to proceed without one",
                EXIT_USAGE,
            ),
            (
                Error::TorrentVpnNotRouted {
                    detail:
                        "IPv4 route for 1.1.1.1 uses eth0, which does not match a VPN interface"
                            .to_string(),
                },
                "VPN is not protecting traffic: IPv4 route for 1.1.1.1 uses eth0, which does not match a VPN interface\n  \
                 connect your VPN and make it the default route, pass --vpn-iface <name>, or pass --allow-no-vpn to proceed without one",
                EXIT_USAGE,
            ),
            (
                Error::InvalidPick { pick: 0 },
                "--pick 0 is not a valid match number",
                EXIT_USAGE,
            ),
            (
                Error::PickOutOfRange {
                    pick: 9,
                    available: 2,
                },
                "--pick 9: only 2 match(es) found; try --list",
                EXIT_USAGE,
            ),
            (
                Error::SubtitlePickOutOfRange {
                    pick: 9,
                    available: 2,
                },
                "--sub-pick 9: only 2 subtitle(s) found",
                EXIT_USAGE,
            ),
            (
                Error::StreamNeedsMerge,
                "this stream needs video+audio merging, so it has no single URL",
                EXIT_USAGE,
            ),
            (
                Error::InvalidHeight {
                    value: "99999".to_string(),
                },
                "invalid quality height \"99999\": expected 144..=4320 (e.g. 720, 1080, 2160)",
                EXIT_USAGE,
            ),
            (
                Error::YtDlpFailed {
                    detail: "boom".to_string(),
                },
                "yt-dlp failed: boom",
                EXIT_FAILURE,
            ),
            (
                Error::YtDlpNoUrl,
                "yt-dlp failed: yt-dlp returned no URL",
                EXIT_FAILURE,
            ),
            (
                Error::YtDlpFormatsFailed,
                "yt-dlp failed: format listing failed",
                EXIT_FAILURE,
            ),
            (
                Error::YtDlpDownloadFailed,
                "yt-dlp failed: download failed",
                EXIT_FAILURE,
            ),
            (
                Error::YtDlpStreamCapture,
                "yt-dlp failed: cannot capture yt-dlp output",
                EXIT_FAILURE,
            ),
            (
                Error::SearchNoResultList,
                "search failed: archive.org returned no result list",
                EXIT_FAILURE,
            ),
            (
                Error::NoMagnetOnPage {
                    engine: Engine::X1337,
                    url: "https://1337x.to/torrent/1/x/".to_string(),
                },
                "search failed: no magnet link found on the 1337x page https://1337x.to/torrent/1/x/",
                EXIT_FAILURE,
            ),
            (
                Error::TorrentFailed {
                    detail: "boom".to_string(),
                },
                "torrent failed: boom",
                EXIT_FAILURE,
            ),
            (
                Error::TorrentFileNotFound {
                    hint: "S01E03".to_string(),
                },
                "torrent failed: no file matching \"S01E03\" in this torrent",
                EXIT_FAILURE,
            ),
            (
                Error::BackupInvalid {
                    detail: "backup version 3 is not supported (expected 1 or 2)".to_string(),
                },
                "invalid backup file: backup version 3 is not supported (expected 1 or 2)",
                EXIT_USAGE,
            ),
            (
                Error::ModerationBlocked {
                    detail: "\"Hot.Porn.Stars.XXX.2023\"".to_string(),
                },
                "blocked by adult-content filter: \"Hot.Porn.Stars.XXX.2023\"\n  \
                 strict family-safe mode does not allow this title",
                EXIT_UNSUPPORTED,
            ),
            (
                Error::NoVerifiedNextEpisode {
                    title: "Dark".to_string(),
                    season: 1,
                    episode: 2,
                },
                "no verified next episode for \"Dark\" after S01E02\n  \
                 TVMaze did not provide a verified episode list for this series; \
                 playr does not guess episode numbers",
                EXIT_UNSUPPORTED,
            ),
        ];
        for (error, message, code) in cases {
            assert_eq!(error.to_string(), message, "{error:?}");
            assert_eq!(error.exit_code(), ExitCode::from(code), "{error:?}");
            assert_eq!(error.is_usage(), code == EXIT_USAGE, "{error:?}");
        }
        assert_eq!(
            Error::TorrentMetadataTimeout.to_string(),
            "torrent failed: metadata timed out after 5 minutes; check your connection, confirm seeders, then Retry"
        );
        assert!(
            Error::TorrentVpnDown {
                wanted: "wg0".to_string()
            }
            .is_usage()
        );
        assert_eq!(
            Error::NoWatchHistory.to_string(),
            "no watched episode to continue from\n  play a series episode first (e.g. playr \"show s01e01\")"
        );
        assert!(Error::NoWatchHistory.is_usage());
        assert_eq!(
            Error::SeriesFinished {
                title: "Dark".to_string(),
                season: 3,
                episode: 8,
            }
            .to_string(),
            "no next episode after \"Dark\" S03E08 (the series has ended)"
        );
        assert!(
            !Error::SeriesFinished {
                title: "Dark".to_string(),
                season: 3,
                episode: 8,
            }
            .is_usage()
        );
        assert_eq!(
            Error::NoWatchHistory.exit_code(),
            ExitCode::from(EXIT_USAGE)
        );
    }
}

#[test]
fn directory_errors_report_path_and_runtime_failure() {
    let error = Error::Directory {
        path: std::path::PathBuf::from("/tmp/playr/state"),
        source: std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied"),
    };
    assert_eq!(error.to_string(), "directory /tmp/playr/state: denied");
    assert_eq!(error.exit_code(), ExitCode::from(EXIT_FAILURE));
    assert!(!error.is_usage());
}

#[test]
fn state_in_use_reports_runtime_failure_with_lock_path() {
    let error = Error::StateInUse {
        path: std::path::PathBuf::from("/tmp/playr/playr-state.lock"),
    };
    assert_eq!(
        error.to_string(),
        "another playr process is using this state directory (lock file /tmp/playr/playr-state.lock)"
    );
    assert_eq!(error.exit_code(), ExitCode::from(EXIT_FAILURE));
    assert!(!error.is_usage());
}

#[test]
fn state_lock_errors_map_to_state_in_use_and_contextual_io() {
    let busy = crate::state_lock::StateLockError::Busy {
        path: std::path::PathBuf::from("/tmp/playr/playr-state.lock"),
    };
    let mapped = Error::from(busy);
    assert!(
        matches!(&mapped, Error::StateInUse { path } if path == &std::path::PathBuf::from("/tmp/playr/playr-state.lock")),
        "{mapped:?}"
    );

    let io = crate::state_lock::StateLockError::Io {
        path: std::path::PathBuf::from("/tmp/playr/playr-state.lock"),
        source: std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied"),
    };
    let mapped = Error::from(io);
    assert!(
        matches!(&mapped, Error::Io(inner) if inner.kind() == std::io::ErrorKind::PermissionDenied),
        "{mapped:?}"
    );
    let text = mapped.to_string();
    assert!(text.contains("/tmp/playr/playr-state.lock"), "{text}");
    assert!(text.contains("denied"), "{text}");
    assert_eq!(mapped.exit_code(), ExitCode::from(EXIT_FAILURE));
}

#[cfg(test)]
mod size_and_disk_guards {
    use super::*;
    use crate::media_limit::MAX_REMOTE_VIDEO_BYTES;

    #[test]
    fn remote_video_too_large_is_runtime_error_with_both_units() {
        let error = Error::RemoteVideoTooLarge {
            file: "Movie.2025.2160p.mkv".to_string(),
            bytes: 78_275_778_970,
            limit_bytes: MAX_REMOTE_VIDEO_BYTES,
        };
        let message = error.to_string();
        assert!(message.contains("Movie.2025.2160p.mkv"), "{message}");
        assert!(message.contains("72.9 GiB (78.3 GB)"), "{message}");
        assert!(message.contains("30 GiB (32.2 GB)"), "{message}");
        assert!(
            message.contains("typical 4-hour streaming limit"),
            "{message}"
        );
        assert!(
            !message.starts_with("torrent failed:"),
            "size cap applies to every remote source, not only torrents: {message}"
        );
        assert!(!error.is_usage());
        assert_eq!(error.exit_code(), ExitCode::from(EXIT_FAILURE));
    }

    #[test]
    fn insufficient_disk_space_is_runtime_error_with_needed_and_available() {
        let error = Error::InsufficientDiskSpace {
            path: std::path::PathBuf::from("/tmp/playr-session"),
            required_bytes: 600 * 1024 * 1024,
            available_bytes: 100 * 1024 * 1024,
        };
        let message = error.to_string();
        assert!(message.contains("/tmp/playr-session"), "{message}");
        assert!(message.contains("needed 600 MiB (629.1 MB)"), "{message}");
        assert!(
            message.contains("available 100 MiB (104.9 MB)"),
            "{message}"
        );
        assert!(!error.is_usage());
        assert_eq!(error.exit_code(), ExitCode::from(EXIT_FAILURE));
    }
}
