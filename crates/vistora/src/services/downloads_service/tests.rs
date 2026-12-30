use std::fs;

use serde_json::Value;

use super::paths::{resolve_download_root, shorten_home};
use super::storage::{entry_to_json, load_from, save_to};
use super::*;
use crate::services::{StateHomeGuard, corrupt_backups, settings_service};

fn magnet_link(name: &str) -> String {
    format!("magnet:?xt=urn:btih:{}&dn={name}", "a".repeat(40))
}

fn sample_entry(id: &str, status: DownloadStatus) -> DownloadEntry {
    DownloadEntry {
        id: id.to_string(),
        title: format!("Title {id}"),
        origin: DownloadOrigin::Magnet {
            magnet: magnet_link("Title"),
        },
        kind: DownloadKind::Torrent,
        season: Some(1),
        episode: Some(2),
        episode_label: Some("S01E02".to_string()),
        poster_path: Some(PathBuf::from("/tmp/poster.jpg")),
        folder: PathBuf::from(format!("/tmp/downloads/{id}")),
        status,
        session: TorrentSessionMeta::default(),
        seeding_prompt: false,
    }
}

#[test]
fn download_root_resolution_prefers_override_then_home_then_temp() {
    let home = Path::new("/home/alice");
    let temp = Path::new("/tmp");
    assert_eq!(
        resolve_download_root(Some(Path::new("/custom/dir")), Some(home), temp),
        PathBuf::from("/custom/dir")
    );
    assert_eq!(
        resolve_download_root(None, Some(home), temp),
        PathBuf::from("/home/alice/Downloads/Vistora")
    );
    assert_eq!(
        resolve_download_root(Some(Path::new("")), None, temp),
        PathBuf::from("/tmp/vistora-downloads")
    );
    assert_eq!(
        shorten_home(Path::new("/home/alice/Downloads/Vistora"), Some(home)),
        "~/Downloads/Vistora"
    );
    assert_eq!(
        shorten_home(Path::new("/srv/downloads"), Some(home)),
        "/srv/downloads"
    );
    assert_eq!(shorten_home(Path::new("/home/alice"), Some(home)), "~");
    assert_eq!(shorten_home(Path::new("/srv"), None), "/srv");
}

#[test]
fn download_id_is_short_lowercase_hex_and_varies() {
    let first = new_download_id();
    let second = new_download_id();
    assert_eq!(first.len(), 8, "id should be 8 hex characters");
    assert!(
        first
            .chars()
            .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase()),
        "id should be lowercase hex: {first}"
    );
    assert_ne!(first, second);
}

#[test]
fn folder_component_sanitizes_titles_and_falls_back() {
    assert_eq!(
        sanitize_folder_component("  Severance  S01E02 "),
        "Severance-S01E02"
    );
    assert_eq!(sanitize_folder_component("A/B: C*D?"), "A-B-C-D");
    assert_eq!(sanitize_folder_component("   "), "Download");
    assert_eq!(
        sanitize_folder_component(&"x".repeat(80)).chars().count(),
        MAX_FOLDER_TITLE_CHARS
    );
}

#[test]
fn dedicated_folder_allocates_unique_paths_for_colliding_names() {
    let root = tempfile::tempdir().expect("tempdir");
    let planned = planned_download_folder(root.path(), "Movie", "abcd1234");
    assert_eq!(planned, root.path().join("Movie-abcd1234"));
    let first = create_dedicated_folder(root.path(), "Movie", "abcd1234").expect("first folder");
    let second = create_dedicated_folder(root.path(), "Movie", "abcd1234").expect("second folder");
    assert_eq!(first, root.path().join("Movie-abcd1234"));
    assert_eq!(second, root.path().join("Movie-abcd1234-2"));
    assert!(first.is_dir());
    assert!(second.is_dir());
}

#[test]
fn remove_download_folder_refuses_paths_outside_root() {
    let root = tempfile::tempdir().expect("root");
    let other = tempfile::tempdir().expect("other");
    let inside = root.path().join("Movie-abcd1234");
    fs::create_dir_all(&inside).expect("inside");
    fs::write(inside.join("partial.bin"), b"x").expect("partial");
    assert!(remove_download_folder(root.path(), &inside).is_ok());
    assert!(!inside.exists());
    assert!(
        remove_download_folder(root.path(), other.path()).is_err(),
        "outside folder must be refused"
    );
    assert!(other.path().is_dir());
    assert!(remove_download_folder(root.path(), root.path()).is_err());
}

#[test]
fn classifies_magnet_links_titles_and_local_paths() {
    let magnet = magnet_link("Severance%20S01E02%201080p");
    let classified = classify_download_input(&magnet).expect("magnet");
    assert!(matches!(classified.kind, DownloadInputKind::Magnet { .. }));
    assert_eq!(classified.title, "Severance");
    assert_eq!((classified.season, classified.episode), (Some(1), Some(2)));
    assert_eq!(classified.episode_label.as_deref(), Some("S01E02"));

    let link = classify_download_input("https://example.com/harbor.mp4").expect("link");
    assert!(matches!(link.kind, DownloadInputKind::Link { .. }));
    assert_eq!(link.title, "harbor");
    let host_link =
        classify_download_input("https://www.example.com/watch?v=abc").expect("host link");
    assert_eq!(host_link.title, "example.com");
    let episode_link =
        classify_download_input("https://cdn.example.com/Show.S01E02.mkv").expect("episode link");
    assert_eq!(episode_link.title, "Show");
    assert_eq!(episode_link.episode_label.as_deref(), Some("S01E02"));

    let title = classify_download_input("Severance S01E02").expect("title");
    assert!(matches!(title.kind, DownloadInputKind::Title { .. }));
    assert_eq!(title.title, "Severance");
    assert_eq!(title.episode_label.as_deref(), Some("S01E02"));
    assert!(classify_download_input("   ").is_none());

    let local = tempfile::NamedTempFile::new().expect("local temp file");
    let path = local.path().display().to_string();
    let classified = classify_download_input(&path).expect("local path");
    assert_eq!(classified.kind, DownloadInputKind::LocalFile);
    assert_eq!(
        classify_download_input("film.mp4")
            .expect("bare filename")
            .kind,
        DownloadInputKind::LocalFile
    );
}

#[test]
fn classification_treats_existing_relative_filename_as_local() {
    let file = tempfile::Builder::new()
        .prefix("vistora-relative-")
        .tempfile_in(".")
        .expect("temp file in cwd");
    let name = file
        .path()
        .file_name()
        .and_then(|name| name.to_str())
        .expect("file name");
    let classified = classify_download_input(name).expect("relative filename classifies");
    assert_eq!(
        classified.kind,
        DownloadInputKind::LocalFile,
        "an existing relative filename must stay classified as local"
    );
}

#[test]
fn media_download_plan_maps_targets_and_rejects_local_items() {
    let magnet = magnet_link("Severance");
    let mut episode = MediaRef {
        title: "Severance".to_string(),
        kind: MediaKind::Episode,
        source_label: "Catalog".to_string(),
        episode_label: Some("S01E02".to_string()),
        play_target: Some(magnet.clone()),
        ..MediaRef::default()
    };
    let plan = media_download_plan(&episode).expect("magnet plan");
    assert_eq!(plan.title, "Severance");
    assert_eq!((plan.season, plan.episode), (Some(1), Some(2)));
    assert_eq!(
        plan.source,
        MediaDownloadSource::Magnet {
            magnet: magnet.clone()
        }
    );

    episode.play_target = Some("https://example.com/harbor.mp4".to_string());
    let link_plan = media_download_plan(&episode).expect("link plan");
    assert_eq!(
        link_plan.source,
        MediaDownloadSource::Link {
            url: "https://example.com/harbor.mp4".to_string()
        }
    );

    let metadata = MediaRef {
        title: "Fallback Film".to_string(),
        kind: MediaKind::Movie,
        source_label: "Catalog".to_string(),
        play_target: None,
        ..MediaRef::default()
    };
    let title_plan = media_download_plan(&metadata).expect("title plan");
    assert_eq!(
        title_plan.source,
        MediaDownloadSource::Title {
            query: "Fallback Film".to_string()
        }
    );
    let mut series = metadata.clone();
    series.kind = MediaKind::Series;
    series.title = "Dark".to_string();
    series.episode_label = Some("S02E03".to_string());
    let series_plan = media_download_plan(&series).expect("series plan");
    assert_eq!(
        series_plan.source,
        MediaDownloadSource::Title {
            query: "Dark S02E03".to_string()
        }
    );
    assert_eq!(
        (series_plan.season, series_plan.episode),
        (Some(2), Some(3))
    );

    let local = MediaRef {
        title: "Local".to_string(),
        kind: MediaKind::LocalVideo,
        source_label: "Local Library".to_string(),
        play_target: Some("/tmp/Local.mkv".to_string()),
        ..MediaRef::default()
    };
    assert!(media_download_plan(&local).is_none());
    let mut local_path = metadata;
    local_path.play_target = Some("/tmp/Elsewhere/Film.mkv".to_string());
    assert!(media_download_plan(&local_path).is_none());
    assert!(media_can_download(&local_path).eq(&false));
}

#[test]
fn media_can_download_uses_syntactic_local_checks_and_preserves_targets() {
    let magnet = magnet_link("Severance");
    let mut media = MediaRef {
        title: "Fallback Film".to_string(),
        kind: MediaKind::Movie,
        source_label: "Catalog".to_string(),
        play_target: Some(magnet),
        ..MediaRef::default()
    };
    assert!(media_can_download(&media), "magnet remains downloadable");
    media.play_target = Some("https://example.com/film.mp4".to_string());
    assert!(media_can_download(&media), "http link remains downloadable");
    for local in [
        "/tmp/Film.mkv",
        "~/Film.mkv",
        "sub/Film.mkv",
        "sub\\Film.mkv",
        "Film.mp4",
    ] {
        media.play_target = Some(local.to_string());
        assert!(
            !media_can_download(&media),
            "local-looking target must not be downloadable: {local}"
        );
    }
    media.play_target = None;
    assert!(
        media_can_download(&media),
        "metadata title fallback remains downloadable"
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one table-driven test covers every engine state and upload/checking field mapping"
)]
fn status_from_progress_maps_every_engine_state() {
    let base = DownloadProgress {
        state: EngineDownloadState::Resolving,
        progress_bytes: 0,
        total_bytes: 0,
        download_bps: 0,
        upload_bps: 0,
        uploaded_bytes: 0,
        peers: None,
        file_index: None,
        file_len: None,
        file_path: None,
        error: None,
    };
    assert_eq!(
        DownloadStatus::from_progress(&base),
        Some(DownloadStatus::Resolving)
    );
    let mut progress = base.clone();
    progress.state = EngineDownloadState::Downloading;
    progress.progress_bytes = 10;
    progress.total_bytes = 20;
    progress.download_bps = 5;
    progress.peers = Some(3);
    assert_eq!(
        DownloadStatus::from_progress(&progress),
        Some(DownloadStatus::Downloading {
            progress_bytes: 10,
            total_bytes: 20,
            download_bps: 5,
            upload_bps: 0,
            uploaded_bytes: 0,
            peers: Some(3),
        })
    );
    progress.state = EngineDownloadState::Paused;
    assert_eq!(
        DownloadStatus::from_progress(&progress),
        Some(DownloadStatus::Paused {
            progress_bytes: 10,
            total_bytes: 20,
        })
    );
    progress.state = EngineDownloadState::Checking;
    progress.progress_bytes = 7;
    progress.total_bytes = 14;
    assert_eq!(
        DownloadStatus::from_progress(&progress),
        Some(DownloadStatus::Checking {
            progress_bytes: 7,
            total_bytes: 14,
        })
    );
    progress.state = EngineDownloadState::Downloading;
    progress.progress_bytes = 10;
    progress.total_bytes = 20;
    progress.upload_bps = 512;
    progress.uploaded_bytes = 4096;
    progress.peers = Some(3);
    assert_eq!(
        DownloadStatus::from_progress(&progress),
        Some(DownloadStatus::Downloading {
            progress_bytes: 10,
            total_bytes: 20,
            download_bps: 5,
            upload_bps: 512,
            uploaded_bytes: 4096,
            peers: Some(3),
        })
    );
    progress.state = EngineDownloadState::Completed;
    let temp = tempfile::tempdir().expect("tempdir");
    let completed_path = temp.path().join("Movie.mkv");
    fs::write(&completed_path, b"video").expect("write completed");
    progress.file_path = Some(completed_path.clone());
    progress.file_len = Some(5);
    assert_eq!(
        DownloadStatus::from_progress(&progress),
        Some(DownloadStatus::Completed {
            path: completed_path.clone()
        })
    );
    progress.file_len = Some(6);
    assert!(matches!(
        DownloadStatus::from_progress(&progress),
        Some(DownloadStatus::Failed { .. })
    ));
    progress.file_len = Some(5);
    progress.file_path = None;
    assert!(matches!(
        DownloadStatus::from_progress(&progress),
        Some(DownloadStatus::Failed { .. })
    ));
    progress.state = EngineDownloadState::Failed;
    progress.error = Some("network down".to_string());
    assert_eq!(
        DownloadStatus::from_progress(&progress),
        Some(DownloadStatus::Failed {
            message: "network down".to_string()
        })
    );
    progress.error = None;
    assert!(matches!(
        DownloadStatus::from_progress(&progress),
        Some(DownloadStatus::Failed { .. })
    ));
    progress.state = EngineDownloadState::Cancelled;
    assert_eq!(DownloadStatus::from_progress(&progress), None);
}

#[test]
fn blank_engine_errors_use_fallback_messages() {
    let progress = DownloadProgress {
        state: EngineDownloadState::Failed,
        progress_bytes: 0,
        total_bytes: 0,
        download_bps: 0,
        upload_bps: 0,
        uploaded_bytes: 0,
        peers: None,
        file_index: None,
        file_len: None,
        file_path: None,
        error: Some("   ".to_string()),
    };
    assert_eq!(
        DownloadStatus::from_progress(&progress),
        Some(DownloadStatus::Failed {
            message: "Download failed".to_string(),
        })
    );
    let share = ShareProgress {
        state: ShareState::Failed,
        total_bytes: 0,
        verified_bytes: 0,
        uploaded_bytes: 0,
        upload_bps: 0,
        peers: None,
        error: Some(String::new()),
    };
    assert_eq!(
        DownloadStatus::from_share_progress(&share, Path::new("/tmp/Movie.mkv")),
        DownloadStatus::Failed {
            message: "Seeding failed".to_string(),
        }
    );
}

#[test]
fn persistence_round_trips_entries_and_load_normalizes_pending_status() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state_home = tempfile::tempdir().expect("state home");
    let _guard = StateHomeGuard::set(state_home.path());
    let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
    let completed_file = dir.path().join("completed.mkv");
    fs::write(&completed_file, b"video").expect("write completed");
    let entries = vec![
        DownloadEntry {
            title: "Completed Film".to_string(),
            origin: DownloadOrigin::Title {
                query: "Completed Film".to_string(),
            },
            kind: DownloadKind::Torrent,
            ..sample_entry(
                "done1234",
                DownloadStatus::Completed {
                    path: completed_file.clone(),
                },
            )
        },
        DownloadEntry {
            origin: DownloadOrigin::Link {
                url: "https://example.com/a.mp4".to_string(),
            },
            kind: DownloadKind::Link,
            status: DownloadStatus::Failed {
                message: "VPN required".to_string(),
            },
            ..sample_entry("fail5678", DownloadStatus::Resolving)
        },
        DownloadEntry {
            status: DownloadStatus::Downloading {
                progress_bytes: 5,
                total_bytes: 10,
                download_bps: 3,
                upload_bps: 0,
                uploaded_bytes: 0,
                peers: Some(2),
            },
            ..sample_entry("pending9", DownloadStatus::Resolving)
        },
    ];
    save(&ctx, &entries).expect("save");
    assert!(ctx.path(DOWNLOADS_FILE).components().count() > 2);
    let loaded = load(&ctx);
    assert_eq!(loaded.len(), 3);
    assert_eq!(
        loaded[0].status,
        DownloadStatus::Completed {
            path: completed_file
        }
    );
    assert_eq!(
        loaded[0].origin,
        DownloadOrigin::Title {
            query: "Completed Film".to_string()
        }
    );
    assert_eq!(
        loaded[1].status,
        DownloadStatus::Failed {
            message: "VPN required".to_string()
        }
    );
    assert_eq!(
        loaded[2].status,
        DownloadStatus::Paused {
            progress_bytes: 5,
            total_bytes: 10,
        },
        "in-flight status becomes a resumable paused entry with persisted progress"
    );
    assert!(
        loaded[2].session.resume_on_load,
        "active pending entry is marked for recheck/resume on load"
    );
    assert_eq!(loaded[0].season, Some(1));
    assert_eq!(loaded[0].episode_label.as_deref(), Some("S01E02"));
    assert_eq!(
        loaded[0].poster_path,
        Some(PathBuf::from("/tmp/poster.jpg"))
    );
}

#[test]
fn persistence_marks_missing_completed_files_and_quarantines_wrong_shape() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(DOWNLOADS_FILE);
    let missing = dir.path().join("gone.mkv");
    let entry = DownloadEntry {
        origin: DownloadOrigin::Link {
            url: "https://example.com/gone.mp4".to_string(),
        },
        kind: DownloadKind::Link,
        ..sample_entry("gone1234", DownloadStatus::Completed { path: missing })
    };
    save_to(&path, &[entry]).expect("save");
    let loaded = load_from(&path);
    assert_eq!(
        loaded[0].status,
        DownloadStatus::Failed {
            message: "File missing".to_string()
        }
    );

    fs::write(&path, r#"{"not":"an array"}"#).expect("wrong shape");
    assert_eq!(load_from(&path), Vec::<DownloadEntry>::new());
    assert_eq!(corrupt_backups(dir.path(), DOWNLOADS_FILE).len(), 1);
    assert_eq!(load_from(&path), Vec::<DownloadEntry>::new());
    assert_eq!(corrupt_backups(dir.path(), DOWNLOADS_FILE).len(), 1);
}

#[test]
fn persistence_skips_bad_rows_without_quarantining_the_array() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(DOWNLOADS_FILE);
    let good = entry_to_json(&sample_entry(
        "good1234",
        DownloadStatus::Failed {
            message: "boom".to_string(),
        },
    ));
    let value = Value::Array(vec![
        good,
        Value::String("bad row".to_string()),
        serde_json::json!({"id": "missing fields"}),
    ]);
    fs::write(&path, serde_json::to_string(&value).expect("json")).expect("write");
    let loaded = load_from(&path);
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].id, "good1234");
    assert!(path.exists());
    assert_eq!(corrupt_backups(dir.path(), DOWNLOADS_FILE).len(), 0);
}

#[test]
fn profile_path_uses_state_root_and_settings_service_canonical_path() {
    let state_home = tempfile::tempdir().expect("state home");
    let state_root = Some(state_home.path().to_path_buf());
    let ctx = ProfileContext::with_state_root(Some("bob".to_string()), state_root);
    let expected = settings_service::canonical_settings_path(Some(state_home.path()))
        .parent()
        .expect("state dir")
        .join("profiles")
        .join("bob")
        .join(DOWNLOADS_FILE);
    assert_eq!(ctx.path(DOWNLOADS_FILE), expected);
}
#[test]
fn pending_entries_round_trip_metadata_and_paused_state() {
    let state_home = tempfile::tempdir().expect("state home");
    let _guard = StateHomeGuard::set(state_home.path());
    let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
    let active = DownloadEntry {
        session: TorrentSessionMeta {
            infohash: Some("0123456789abcdef0123456789abcdef01234567".to_string()),
            file_index: Some(3),
            file_len: Some(4096),
            torrent_path: None,
            completed_path: None,
            ..TorrentSessionMeta::default()
        },
        status: DownloadStatus::Downloading {
            progress_bytes: 1024,
            total_bytes: 4096,
            download_bps: 100,
            upload_bps: 0,
            uploaded_bytes: 0,
            peers: Some(2),
        },
        ..sample_entry("active01", DownloadStatus::Resolving)
    };
    let paused = DownloadEntry {
        session: TorrentSessionMeta {
            infohash: Some("0123456789abcdef0123456789abcdef01234567".to_string()),
            file_index: Some(3),
            file_len: Some(4096),
            torrent_path: None,
            completed_path: None,
            ..TorrentSessionMeta::default()
        },
        status: DownloadStatus::Paused {
            progress_bytes: 2048,
            total_bytes: 4096,
        },
        ..sample_entry("paused02", DownloadStatus::Resolving)
    };
    save(&ctx, &[active, paused]).expect("save pending entries");
    let loaded = load(&ctx);
    assert_eq!(loaded.len(), 2);
    assert_eq!(
        loaded[0].status,
        DownloadStatus::Paused {
            progress_bytes: 1024,
            total_bytes: 4096,
        }
    );
    assert!(
        loaded[0].session.resume_on_load,
        "active entry auto-resumes"
    );
    assert_eq!(
        loaded[0].session.infohash.as_deref(),
        Some("0123456789abcdef0123456789abcdef01234567")
    );
    assert_eq!(loaded[0].session.file_index, Some(3));
    assert_eq!(loaded[0].session.file_len, Some(4096));
    assert_eq!(
        loaded[1].status,
        DownloadStatus::Paused {
            progress_bytes: 2048,
            total_bytes: 4096,
        }
    );
    assert!(
        !loaded[1].session.resume_on_load,
        "explicitly paused entry stays paused after restart"
    );
}

#[test]
fn completed_entries_are_verified_against_persisted_length() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state_home = tempfile::tempdir().expect("state home");
    let _guard = StateHomeGuard::set(state_home.path());
    let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
    let path = dir.path().join("Movie.mkv");
    fs::write(&path, b"video").expect("write completed");
    let entry = DownloadEntry {
        session: TorrentSessionMeta {
            file_len: Some(5),
            ..TorrentSessionMeta::default()
        },
        ..sample_entry("done0001", DownloadStatus::Completed { path: path.clone() })
    };
    save(&ctx, &[entry]).expect("save completed");
    let loaded = load(&ctx);
    assert_eq!(
        loaded[0].status,
        DownloadStatus::Completed { path: path.clone() }
    );

    fs::write(&path, b"vid").expect("truncate completed file");
    let loaded = load(&ctx);
    match &loaded[0].status {
        DownloadStatus::Failed { message } => {
            assert!(message.contains("File incomplete"), "{message}");
            assert!(message.contains("3 of 5 bytes"), "{message}");
            assert!(message.contains("Retry to recheck"), "{message}");
        }
        other => panic!("truncated completed file must fail verification: {other:?}"),
    }

    fs::remove_file(&path).expect("remove completed file");
    let loaded = load(&ctx);
    assert_eq!(
        loaded[0].status,
        DownloadStatus::Failed {
            message: "File missing".to_string()
        }
    );

    let legacy = DownloadEntry {
        session: TorrentSessionMeta::default(),
        ..sample_entry("legacy01", DownloadStatus::Completed { path: path.clone() })
    };
    save(&ctx, &[legacy]).expect("save legacy completed");
    fs::write(&path, b"short").expect("write legacy file");
    assert!(matches!(
        load(&ctx)[0].status,
        DownloadStatus::Completed { .. }
    ));
}

#[test]
fn torrent_session_meta_extracts_and_validates_resume_identity() {
    let magnet = format!("magnet:?xt=urn:btih:{}&dn=Movie", "A".repeat(40));
    let infohash = TorrentSessionMeta::infohash_from_magnet(&magnet).expect("infohash");
    assert_eq!(infohash, "a".repeat(40));
    let meta = TorrentSessionMeta {
        infohash: Some(infohash),
        file_index: Some(2),
        ..TorrentSessionMeta::default()
    };
    assert_eq!(
        meta.resume_identity(),
        Some((meta.infohash.as_deref().expect("hash"), 2))
    );
    assert_eq!(TorrentSessionMeta::default().resume_identity(), None);
    assert_eq!(normalize_infohash("not-a-hash"), None);
    assert_eq!(
        normalize_infohash("A".repeat(40).as_str()),
        Some("a".repeat(40))
    );
}

#[test]
fn seeding_policy_defaults_safe_and_maps_completion_prompt() {
    assert_eq!(SeedingPolicy::default(), SeedingPolicy::Ask);
    assert_eq!(SeedingPolicy::Ask.decision(), SeedingDecision::Prompt);
    assert_eq!(SeedingPolicy::Seed.decision(), SeedingDecision::Seed);
    assert_eq!(SeedingPolicy::Stop.decision(), SeedingDecision::Stop);
}

#[test]
fn seeding_prompt_and_stored_torrent_path_persist_across_reload() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state_home = tempfile::tempdir().expect("state home");
    let _guard = StateHomeGuard::set(state_home.path());
    let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
    let completed = dir.path().join("Movie.mkv");
    fs::write(&completed, b"video").expect("write video");
    let plan = plan_share_source(&completed, &TorrentDiscoveryConfig::local()).expect("plan");
    let stored = store_torrent_bytes(&ctx, "prompt01", plan.torrent_bytes()).expect("store");
    let entry = DownloadEntry {
        folder: dir.path().to_path_buf(),
        session: TorrentSessionMeta {
            torrent_path: Some(stored.clone()),
            completed_path: Some(completed.clone()),
            ..TorrentSessionMeta::default()
        },
        seeding_prompt: true,
        ..sample_entry(
            "prompt01",
            DownloadStatus::Completed {
                path: completed.clone(),
            },
        )
    };
    save(&ctx, &[entry]).expect("save prompt entry");
    let loaded = load(&ctx);
    assert_eq!(loaded.len(), 1);
    assert!(loaded[0].seeding_prompt, "pending seeding prompt persists");
    assert_eq!(
        loaded[0].session.torrent_path.as_deref(),
        Some(stored.as_path())
    );
    assert_eq!(
        loaded[0].session.completed_path.as_deref(),
        Some(completed.as_path())
    );
    assert!(loaded[0].can_seed_from_stored(&ctx));

    let legacy = DownloadEntry {
        folder: dir.path().to_path_buf(),
        seeding_prompt: false,
        ..sample_entry(
            "legacy02",
            DownloadStatus::Completed {
                path: completed.clone(),
            },
        )
    };
    save(&ctx, &[legacy]).expect("save legacy entry");
    let loaded = load(&ctx);
    assert!(
        !loaded[0].seeding_prompt,
        "legacy entries default prompt off"
    );
    assert_eq!(
        loaded[0].session.completed_path.as_deref(),
        Some(completed.as_path()),
        "completed path is derived from legacy outcome"
    );
}

#[test]
fn stored_seed_eligibility_verifies_all_torrent_files() {
    let root = tempfile::tempdir().expect("root");
    let state_home = tempfile::tempdir().expect("state home");
    let _guard = StateHomeGuard::set(state_home.path());
    let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));

    let single_folder = root.path().join("single");
    fs::create_dir_all(&single_folder).expect("single folder");
    let video = single_folder.join("Movie.mkv");
    fs::write(&video, b"single video bytes").expect("write single video");
    let plan = plan_share_source(&video, &TorrentDiscoveryConfig::local()).expect("single plan");
    let single_torrent =
        store_torrent_bytes(&ctx, "single0001", plan.torrent_bytes()).expect("store single");
    let single = DownloadEntry {
        folder: single_folder.clone(),
        session: TorrentSessionMeta {
            torrent_path: Some(single_torrent),
            completed_path: Some(video.clone()),
            ..TorrentSessionMeta::default()
        },
        ..sample_entry(
            "single0001",
            DownloadStatus::Completed {
                path: video.clone(),
            },
        )
    };
    assert!(can_seed_from_stored(&ctx, &single));
    fs::remove_file(&video).expect("remove video");
    assert!(
        !can_seed_from_stored(&ctx, &single),
        "missing torrent file is not seedable"
    );
    fs::write(&video, b"short").expect("write short video");
    assert!(
        !can_seed_from_stored(&ctx, &single),
        "size mismatch is not seedable"
    );
    fs::write(&video, b"single video bytes").expect("restore video");
    assert!(can_seed_from_stored(&ctx, &single));
    #[cfg(unix)]
    {
        let replacement = root.path().join("replacement.mkv");
        fs::write(&replacement, b"single video bytes").expect("write replacement");
        fs::remove_file(&video).expect("remove video for symlink");
        std::os::unix::fs::symlink(&replacement, &video).expect("symlink video");
        assert!(
            !can_seed_from_stored(&ctx, &single),
            "symlinked torrent file is not seedable"
        );
        fs::remove_file(&video).expect("remove symlink");
        fs::write(&video, b"single video bytes").expect("restore real video");
    }
    let no_torrent = DownloadEntry {
        session: TorrentSessionMeta {
            torrent_path: None,
            completed_path: Some(video.clone()),
            ..TorrentSessionMeta::default()
        },
        ..single.clone()
    };
    assert!(!can_seed_from_stored(&ctx, &no_torrent));

    let show_folder = root.path().join("show");
    let season = show_folder.join("Season 1");
    fs::create_dir_all(&season).expect("season folder");
    let episode_one = season.join("Show.S01E01.mkv");
    let episode_two = season.join("Show.S01E02.mkv");
    fs::write(&episode_one, b"episode one video").expect("write episode one");
    fs::write(&episode_two, b"episode two video").expect("write episode two");
    let folder_plan =
        plan_share_source(&show_folder, &TorrentDiscoveryConfig::local()).expect("folder plan");
    let folder_torrent =
        store_torrent_bytes(&ctx, "folder0001", folder_plan.torrent_bytes()).expect("store folder");
    let folder = DownloadEntry {
        folder: show_folder.clone(),
        session: TorrentSessionMeta {
            torrent_path: Some(folder_torrent),
            completed_path: Some(episode_one.clone()),
            ..TorrentSessionMeta::default()
        },
        ..sample_entry(
            "folder0001",
            DownloadStatus::Completed {
                path: episode_one.clone(),
            },
        )
    };
    assert!(can_seed_from_stored(&ctx, &folder));
    fs::remove_file(&episode_two).expect("remove unselected placeholder");
    assert!(
        !can_seed_from_stored(&ctx, &folder),
        "partial multi-file download with removed placeholders is not seedable"
    );
    fs::write(&episode_two, b"episode two video").expect("restore episode two");
    assert!(can_seed_from_stored(&ctx, &folder));
}

#[test]
fn loaded_seeding_action_applies_restored_policy_and_persisted_seeding() {
    assert_eq!(
        loaded_seeding_action(SeedingPolicy::Seed, true, false, false),
        LoadedSeedingAction::StartSeed
    );
    assert_eq!(
        loaded_seeding_action(SeedingPolicy::Ask, true, true, false),
        LoadedSeedingAction::StartSeed,
        "a persisted seeding entry resumes automatically"
    );
    assert_eq!(
        loaded_seeding_action(SeedingPolicy::Ask, true, false, true),
        LoadedSeedingAction::Prompt
    );
    assert_eq!(
        loaded_seeding_action(SeedingPolicy::Ask, true, false, false),
        LoadedSeedingAction::None
    );
    assert_eq!(
        loaded_seeding_action(SeedingPolicy::Stop, true, true, true),
        LoadedSeedingAction::ClearPrompt
    );
    assert_eq!(
        loaded_seeding_action(SeedingPolicy::Ask, false, true, true),
        LoadedSeedingAction::ClearPrompt
    );
    assert_eq!(
        loaded_seeding_action(SeedingPolicy::Seed, false, false, false),
        LoadedSeedingAction::None
    );
    assert!(should_prompt_after_completion(SeedingPolicy::Ask, true));
    assert!(!should_prompt_after_completion(SeedingPolicy::Ask, false));
    assert!(!should_prompt_after_completion(SeedingPolicy::Seed, true));
    assert!(!should_prompt_after_completion(SeedingPolicy::Stop, true));
}

#[test]
fn apply_loaded_seeding_action_updates_entry_and_reports_changes() {
    let completed = DownloadStatus::Completed {
        path: PathBuf::from("/tmp/downloads/seed0001/Movie.mkv"),
    };
    let mut entry = sample_entry("seed0001", completed.clone());
    entry.seeding_prompt = true;
    entry.session.was_seeding = true;
    let update = apply_loaded_seeding_action(&mut entry, LoadedSeedingAction::StartSeed);
    assert_eq!(
        update,
        LoadedSeedingUpdate {
            changed: true,
            should_start: true,
        }
    );
    assert!(!entry.seeding_prompt);
    assert!(!entry.session.was_seeding);

    let mut entry = sample_entry("prompt01", completed.clone());
    let update = apply_loaded_seeding_action(&mut entry, LoadedSeedingAction::Prompt);
    assert_eq!(
        update,
        LoadedSeedingUpdate {
            changed: true,
            should_start: false,
        }
    );
    assert!(entry.seeding_prompt);
    let update = apply_loaded_seeding_action(&mut entry, LoadedSeedingAction::Prompt);
    assert_eq!(
        update,
        LoadedSeedingUpdate {
            changed: false,
            should_start: false,
        }
    );
    assert!(entry.seeding_prompt);

    let mut entry = sample_entry("prompt02", completed.clone());
    entry.seeding_prompt = true;
    let update = apply_loaded_seeding_action(&mut entry, LoadedSeedingAction::ClearPrompt);
    assert_eq!(
        update,
        LoadedSeedingUpdate {
            changed: true,
            should_start: false,
        }
    );
    assert!(!entry.seeding_prompt);
    let update = apply_loaded_seeding_action(&mut entry, LoadedSeedingAction::ClearPrompt);
    assert_eq!(
        update,
        LoadedSeedingUpdate {
            changed: false,
            should_start: false,
        }
    );

    let mut entry = sample_entry("seed0002", completed.clone());
    let update = apply_loaded_seeding_action(&mut entry, LoadedSeedingAction::StartSeed);
    assert_eq!(
        update,
        LoadedSeedingUpdate {
            changed: false,
            should_start: true,
        }
    );
    assert!(!entry.seeding_prompt);

    let mut entry = sample_entry("skip0001", completed);
    entry.seeding_prompt = true;
    entry.session.was_seeding = true;
    let update = apply_loaded_seeding_action(&mut entry, LoadedSeedingAction::None);
    assert_eq!(
        update,
        LoadedSeedingUpdate {
            changed: false,
            should_start: false,
        }
    );
    assert!(entry.seeding_prompt);
    assert!(!entry.session.was_seeding);
}

#[test]
fn start_options_carry_explicit_vpn_policy() {
    let dir = tempfile::tempdir().expect("tempdir");
    let video = dir.path().join("Film.mkv");
    fs::write(&video, vec![b'x'; 32 * 1024]).expect("write source");
    let discovery = TorrentDiscoveryConfig::local();
    let plan = plan_share_source(&video, &discovery).expect("share plan");
    let download_request = TorrentStartRequest {
        magnet: &magnet_link("Film"),
        output_dir: dir.path(),
        season: None,
        episode: None,
        file_hint: None,
        vpn_iface: Some("wg0"),
        vpn_policy: VpnPolicy::AllowNoVpn,
        discovery: discovery.clone(),
        download_limit_bps: None,
        upload_limit_bps: None,
        seed_after_complete: false,
    };
    assert_eq!(
        torrent_download_options(&download_request).vpn_policy,
        VpnPolicy::AllowNoVpn
    );
    assert_eq!(
        torrent_download_options(&download_request).vpn_iface,
        Some("wg0")
    );

    let share_request = ShareStartRequest {
        plan: &plan,
        discovery: discovery.clone(),
        vpn_iface: None,
        vpn_policy: VpnPolicy::Required,
        download_limit_bps: 0,
        upload_limit_bps: 0,
    };
    assert_eq!(
        share_start_options(&share_request).vpn_policy,
        VpnPolicy::Required
    );

    let seed_request = SeedStartRequest {
        torrent_bytes: plan.torrent_bytes(),
        output_dir: dir.path(),
        discovery,
        vpn_iface: None,
        vpn_policy: VpnPolicy::AllowNoVpn,
        download_limit_bps: 0,
        upload_limit_bps: 0,
    };
    assert_eq!(
        seed_start_options(&seed_request).vpn_policy,
        VpnPolicy::AllowNoVpn
    );
}

#[test]
fn seed_after_complete_requires_protected_handle() {
    let protected = VpnProtection::Protected {
        interface: "tun0".to_string(),
    };
    assert!(seed_after_complete_allowed(true, &protected));
    assert!(!seed_after_complete_allowed(false, &protected));
    assert!(!seed_after_complete_allowed(
        true,
        &VpnProtection::Unprotected
    ));
    assert!(!seed_after_complete_allowed(
        false,
        &VpnProtection::Unprotected
    ));
}

#[test]
fn limit_option_treats_zero_as_unlimited() {
    assert_eq!(limit_option(0), None);
    assert_eq!(limit_option(1), Some(1));
    assert_eq!(limit_option(u32::MAX), Some(u32::MAX));
}

#[test]
fn checking_stored_seed_persists_as_seeding_for_reload() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state_home = tempfile::tempdir().expect("state home");
    let _guard = StateHomeGuard::set(state_home.path());
    let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
    let video = dir.path().join("Movie.mkv");
    fs::write(&video, b"reload video").expect("write video");
    let plan = plan_share_source(&video, &TorrentDiscoveryConfig::local()).expect("plan");
    let stored = store_torrent_bytes(&ctx, "reload0001", plan.torrent_bytes()).expect("store");
    let entry = DownloadEntry {
        folder: dir.path().to_path_buf(),
        session: TorrentSessionMeta {
            torrent_path: Some(stored),
            completed_path: Some(video.clone()),
            was_seeding: true,
            ..TorrentSessionMeta::default()
        },
        status: DownloadStatus::Checking {
            progress_bytes: 0,
            total_bytes: 12,
        },
        ..sample_entry("reload0001", DownloadStatus::Resolving)
    };
    save(&ctx, &[entry]).expect("save checking seed");
    let loaded = load(&ctx);
    assert_eq!(loaded.len(), 1);
    assert!(
        loaded[0].session.was_seeding,
        "stored seed verification survives reload as persisted seeding"
    );
    assert!(matches!(loaded[0].status, DownloadStatus::Completed { .. }));
    assert!(can_seed_from_stored(&ctx, &loaded[0]));
    assert_eq!(
        loaded_seeding_action(
            SeedingPolicy::Ask,
            true,
            loaded[0].session.was_seeding,
            loaded[0].seeding_prompt,
        ),
        LoadedSeedingAction::StartSeed
    );
}

#[test]
fn stored_torrent_cleanup_removes_entry_and_orphan_state_without_touching_exports() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state_home = tempfile::tempdir().expect("state home");
    let _guard = StateHomeGuard::set(state_home.path());
    let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
    let video = dir.path().join("Movie.mkv");
    fs::write(&video, b"cleanup video").expect("write video");
    let plan = plan_share_source(&video, &TorrentDiscoveryConfig::local()).expect("plan");
    let keep = store_torrent_bytes(&ctx, "keep0001", plan.torrent_bytes()).expect("store keep");
    let orphan = store_torrent_bytes(&ctx, "orphan01", plan.torrent_bytes()).expect("store orphan");
    let export_dir = tempfile::tempdir().expect("export dir");
    let exported = export_dir.path().join("Movie.torrent");
    export_torrent_file(&exported, plan.torrent_bytes()).expect("export");
    let entry = DownloadEntry {
        folder: dir.path().to_path_buf(),
        session: TorrentSessionMeta {
            torrent_path: Some(keep.clone()),
            completed_path: Some(video.clone()),
            ..TorrentSessionMeta::default()
        },
        ..sample_entry(
            "keep0001",
            DownloadStatus::Completed {
                path: video.clone(),
            },
        )
    };
    cleanup_orphan_torrent_files(&ctx, std::slice::from_ref(&entry));
    assert!(keep.is_file(), "referenced torrent state is preserved");
    assert!(!orphan.exists(), "unreferenced torrent state is removed");
    assert_eq!(
        fs::read(&exported).expect("read export"),
        plan.torrent_bytes(),
        "exports are unaffected by state cleanup"
    );
    cleanup_entry_torrent_state(&ctx, &entry);
    assert!(!keep.exists(), "removed entry torrent state is deleted");
    assert!(exported.is_file(), "export outside state stays intact");

    let outside_dir = tempfile::tempdir().expect("outside dir");
    let outside = outside_dir.path().join("vistora-torrent-outside.torrent");
    fs::write(&outside, b"outside").expect("write outside");
    let untrusted = DownloadEntry {
        session: TorrentSessionMeta {
            torrent_path: Some(outside.clone()),
            ..TorrentSessionMeta::default()
        },
        ..entry
    };
    cleanup_entry_torrent_state(&ctx, &untrusted);
    assert!(outside.is_file(), "untrusted paths are never removed");
}

#[test]
fn status_from_share_progress_maps_checking_seeding_paused_and_errors() {
    let path = Path::new("/tmp/Movie.mkv");
    assert_eq!(
        DownloadStatus::from_share_progress(
            &ShareProgress {
                state: ShareState::Checking,
                total_bytes: 100,
                verified_bytes: 40,
                uploaded_bytes: 0,
                upload_bps: 0,
                peers: None,
                error: None,
            },
            path,
        ),
        DownloadStatus::Checking {
            progress_bytes: 40,
            total_bytes: 100,
        }
    );
    assert_eq!(
        DownloadStatus::from_share_progress(
            &ShareProgress {
                state: ShareState::Seeding,
                total_bytes: 100,
                verified_bytes: 100,
                uploaded_bytes: 25,
                upload_bps: 128,
                peers: Some(2),
                error: None,
            },
            path,
        ),
        DownloadStatus::Seeding {
            path: path.to_path_buf(),
            total_bytes: 100,
            uploaded_bytes: 25,
            upload_bps: 128,
            peers: Some(2),
        }
    );
    assert_eq!(
        DownloadStatus::from_share_progress(
            &ShareProgress {
                state: ShareState::Paused,
                total_bytes: 100,
                verified_bytes: 100,
                uploaded_bytes: 25,
                upload_bps: 0,
                peers: None,
                error: None,
            },
            path,
        ),
        DownloadStatus::Paused {
            progress_bytes: 100,
            total_bytes: 100,
        }
    );
    assert_eq!(
        DownloadStatus::from_share_progress(
            &ShareProgress {
                state: ShareState::Failed,
                total_bytes: 0,
                verified_bytes: 0,
                uploaded_bytes: 0,
                upload_bps: 0,
                peers: None,
                error: Some("refused".to_string()),
            },
            path,
        ),
        DownloadStatus::Failed {
            message: "refused".to_string(),
        }
    );
    assert_eq!(
        DownloadStatus::from_share_progress(
            &ShareProgress {
                state: ShareState::Stopped,
                total_bytes: 100,
                verified_bytes: 100,
                uploaded_bytes: 25,
                upload_bps: 0,
                peers: None,
                error: None,
            },
            path,
        ),
        DownloadStatus::Completed {
            path: path.to_path_buf(),
        }
    );
}

#[test]
fn stored_torrent_round_trips_exports_without_overwrite_and_rejects_untrusted_path() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state_home = tempfile::tempdir().expect("state home");
    let _guard = StateHomeGuard::set(state_home.path());
    let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
    let video = dir.path().join("Shared.mkv");
    fs::write(&video, b"shared video bytes").expect("write video");
    let plan = plan_share_source(&video, &TorrentDiscoveryConfig::local()).expect("plan");
    let stored = store_torrent_bytes(&ctx, "share0001", plan.torrent_bytes()).expect("store");
    assert_eq!(stored.parent(), Some(ctx.state_dir().as_path()));
    let loaded = load_stored_torrent_bytes(&ctx, &stored).expect("load stored");
    assert_eq!(loaded, plan.torrent_bytes());
    let entry = DownloadEntry {
        folder: dir.path().to_path_buf(),
        session: TorrentSessionMeta {
            torrent_path: Some(stored.clone()),
            completed_path: Some(video.clone()),
            ..TorrentSessionMeta::default()
        },
        ..sample_entry(
            "share0001",
            DownloadStatus::Completed {
                path: video.clone(),
            },
        )
    };
    assert!(
        can_seed_from_stored(&ctx, &entry),
        "stored valid torrent with intact file is seedable"
    );
    let bytes = entry_torrent_bytes(&ctx, &entry, None).expect("entry torrent bytes");
    assert_eq!(bytes, plan.torrent_bytes());
    let export_dir = tempfile::tempdir().expect("export dir");
    let dest = default_export_path(export_dir.path(), "Shared Movie");
    assert_eq!(
        dest.file_name().and_then(|name| name.to_str()),
        Some("Shared-Movie.torrent")
    );
    export_torrent_file(&dest, &bytes).expect("export");
    assert_eq!(
        fs::read(&dest).expect("read exported"),
        plan.torrent_bytes()
    );
    assert!(matches!(
        export_torrent_file(&dest, &bytes),
        Err(ExportError::AlreadyExists(_))
    ));
    assert_eq!(
        default_export_path(export_dir.path(), "Shared Movie")
            .file_name()
            .and_then(|n| n.to_str()),
        Some("Shared-Movie-2.torrent"),
        "default export path avoids an existing destination"
    );

    let untrusted = DownloadEntry {
        session: TorrentSessionMeta {
            torrent_path: Some(dir.path().join("outside.torrent")),
            ..TorrentSessionMeta::default()
        },
        ..entry
    };
    assert!(entry_torrent_bytes(&ctx, &untrusted, None).is_err());
}

#[test]
fn deletion_candidates_list_only_download_files_and_respect_protected_sources() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("downloads");
    let folder = root.join("Movie-done");
    fs::create_dir_all(folder.join("sub")).expect("create folder");
    let video = folder.join("Movie.mkv");
    let subtitle = folder.join("sub/Movie.srt");
    fs::write(&video, b"video").expect("write video");
    fs::write(&subtitle, b"sub").expect("write sub");
    let unrelated = folder.join("notes.txt");
    fs::write(&unrelated, b"notes").expect("write unrelated");
    #[cfg(unix)]
    {
        let link = folder.join("link.mkv");
        std::os::unix::fs::symlink(&video, &link).expect("symlink");
    }
    let completed = DownloadEntry {
        folder: folder.clone(),
        session: TorrentSessionMeta {
            completed_path: Some(video.clone()),
            ..TorrentSessionMeta::default()
        },
        ..sample_entry(
            "done0002",
            DownloadStatus::Completed {
                path: video.clone(),
            },
        )
    };
    assert_eq!(deletion_candidates(&completed), vec![video.clone()]);
    let plan = plan_entry_deletion(root.as_path(), &completed, &[]).expect("plan");
    assert_eq!(plan.listed_paths(), vec![video.as_path()]);
    assert_eq!(execute_entry_deletion(&plan).expect("delete"), 1);
    assert!(!video.exists());
    assert!(subtitle.exists(), "unlisted nested file is preserved");
    assert!(unrelated.exists(), "unrelated file is preserved");
    assert!(folder.is_dir(), "parent directory is preserved");
    #[cfg(unix)]
    assert!(
        folder.join("link.mkv").symlink_metadata().is_ok(),
        "symlink is preserved"
    );

    let paused = DownloadEntry {
        folder: folder.clone(),
        status: DownloadStatus::Paused {
            progress_bytes: 10,
            total_bytes: 100,
        },
        ..sample_entry("pause002", DownloadStatus::Resolving)
    };
    let candidates = deletion_candidates(&paused);
    assert!(candidates.contains(&unrelated));
    assert!(candidates.contains(&subtitle));
    assert!(
        !candidates.iter().any(|path| path.ends_with("link.mkv")),
        "symlinks are never deletion candidates"
    );
    assert!(matches!(
        plan_entry_deletion(root.as_path(), &paused, std::slice::from_ref(&subtitle)),
        Err(DeleteError::Protected { .. })
    ));
}
