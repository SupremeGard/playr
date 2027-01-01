use std::fs;
use std::path::{Path, PathBuf};

use gpui_kit::{AppContext as _, Context, TestAppContext, Window};
use serde_json::{Value, json};

use crate::app::VistoraView;
use crate::app_profiles::test_support::{ShellHarness, open_shell, open_shell_with, set_field};
use crate::pages::settings::{ProfileAction, StorageAction};
use crate::persistence::{PersistErrorReport, PersistPayload};
use crate::services::profile::settings_service::{self, UserSettings};
use crate::services::profile_service::{self, Avatar, PinStatus};
use crate::services::ratings_service::RatingValue;
use crate::services::{
    MediaKind, MediaRef, ProfileContext, collections_service, command_palette, history_service,
    metadata_service, ratings_service, search_recents, watchlist_service,
};

fn write_backup(path: &Path, settings: Value) {
    let envelope = json!({
        "app": "playr",
        "version": 2,
        "created_at": 0,
        "history": null,
        "watchlist": null,
        "settings": settings,
        "search_recents": null,
        "collections": null,
        "ratings": null,
        "command_recents": null,
        "profile": null,
    });
    fs::write(
        path,
        serde_json::to_string_pretty(&envelope).expect("backup JSON"),
    )
    .expect("write backup");
}

fn write_backup_without_settings(path: &Path) {
    let envelope = json!({
        "app": "playr",
        "version": 2,
        "created_at": 0,
        "history": null,
        "watchlist": null,
        "search_recents": null,
        "collections": null,
        "ratings": null,
        "command_recents": null,
        "profile": null,
    });
    fs::write(
        path,
        serde_json::to_string_pretty(&envelope).expect("backup JSON"),
    )
    .expect("write backup");
}

fn set_backup_path(
    view: &mut VistoraView,
    window: &mut Window,
    cx: &mut Context<VistoraView>,
    path: &Path,
) {
    let input = view.settings_ctl.settings_backup_path.clone();
    set_field(
        &input,
        path.to_str().expect("temp paths are UTF-8"),
        window,
        cx,
    );
}

fn run_import(harness: &ShellHarness, backup: &Path, cx: &mut TestAppContext) {
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            set_backup_path(view, window, cx, backup);
            view.handle_storage_action(StorageAction::BeginImport, window, cx);
            view.handle_storage_action(StorageAction::ConfirmImport, window, cx);
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

fn canonical_settings(root: &Path) -> PathBuf {
    root.join("playr").join("vistora-settings.json")
}

fn seed_keycache_profile(root: &Path) {
    profile_service::create(Some(root), "keycache", "Key Cache", Avatar::Orbit)
        .expect("seed keycache profile");
    profile_service::set_default(Some(root), "keycache").expect("select keycache");
    let ctx =
        ProfileContext::with_state_root(Some("keycache".to_string()), Some(root.to_path_buf()));
    settings_service::save(
        &ctx,
        &UserSettings {
            profile: "keycache".to_string(),
            player: "vlc".to_string(),
            library_dirs: vec![root.join("library").display().to_string()],
            ..UserSettings::default()
        },
    )
    .expect("seed keycache settings");
}

#[gpui_kit::test]
fn import_into_default_profile_normalizes_profile_selector_and_snapshot(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = harness.state_root().to_path_buf();
    let backup = root.join("alice-backup.json");
    write_backup(
        &backup,
        json!({
            "profile": "alice",
            "player": "imported-player",
            "allow_torrents_without_vpn": true,
        }),
    );

    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            set_backup_path(view, window, cx, &backup);
            view.handle_storage_action(StorageAction::BeginImport, window, cx);
            view.handle_storage_action(StorageAction::ConfirmImport, window, cx);
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();

    let canonical = canonical_settings(&root);
    let raw: Value = serde_json::from_str(
        &fs::read_to_string(&canonical).expect("canonical settings exists after import"),
    )
    .expect("canonical settings JSON");
    assert_eq!(
        raw.get("profile").and_then(Value::as_str),
        Some(""),
        "importing a named-profile backup into the default profile must keep the selector default: {raw}"
    );
    assert_eq!(
        raw.get("player").and_then(Value::as_str),
        Some("imported-player"),
        "imported settings fields land in canonical settings"
    );
    let boot = settings_service::load_for_boot(Some(&root)).expect("next boot loads");
    assert_eq!(
        boot.profile, "",
        "next boot must select the default profile"
    );
    assert_eq!(boot.player, "imported-player");
    assert!(boot.allow_torrents_without_vpn);
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert_eq!(view.settings_ctl.settings.profile, "");
        assert_eq!(view.settings_ctl.settings.player, "imported-player");
        assert!(view.settings_ctl.settings.allow_torrents_without_vpn);
        assert!(
            view.settings_ctl
                .storage_message
                .as_deref()
                .is_some_and(|message| message.starts_with("Restored backup")),
            "import success result remains surfaced: {:?}",
            view.settings_ctl.storage_message
        );
    });
}

#[gpui_kit::test]
fn import_without_settings_leaves_settings_file_and_ui_untouched(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = harness.state_root().to_path_buf();
    let settings_path = canonical_settings(&root);
    let before = fs::read(&settings_path).expect("seed settings bytes");
    let backup = root.join("null-settings-backup.json");
    write_backup(&backup, Value::Null);
    let generation_before = cx.update(|cx| {
        harness.view.update(cx, |view, _cx| {
            view.settings_ctl.settings.player = "local-untouched".to_string();
            view.trending_ctl.trending_movies = vec![MediaRef {
                id: "sentinel-movie".to_string(),
                title: "Sentinel Movie".to_string(),
                ..MediaRef::default()
            }];
            view.library_ctl.library_generation
        })
    });
    let explore_before = cx.update(|cx| harness.view.read(cx).explore_query_field_value(cx));
    run_import(&harness, &backup, cx);

    assert_eq!(
        fs::read(&settings_path).expect("settings after import"),
        before,
        "absent settings must leave vistora-settings.json byte-identical"
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert_eq!(view.settings_ctl.settings.player, "local-untouched");
        assert_eq!(
            view.explore_query_field_value(cx),
            explore_before,
            "Explore query input stays untouched without restored settings"
        );
        assert_eq!(
            view.trending_ctl.trending_movies.len(),
            1,
            "trending does not reload without restored settings"
        );
        assert_eq!(
            view.library_ctl.library_generation, generation_before,
            "library does not rescan without restored settings"
        );
        let message = view
            .settings_ctl
            .storage_message
            .as_deref()
            .expect("import message");
        assert!(
            message.starts_with("Restored backup") && message.contains("settings: absent"),
            "{message}"
        );
    });
}

#[gpui_kit::test]
fn import_without_settings_does_not_create_missing_settings_file(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, |root| {
        fs::remove_file(root.join("playr").join("vistora-settings.json"))
            .expect("remove seeded settings before boot");
    });
    let root = harness.state_root().to_path_buf();
    let settings_path = canonical_settings(&root);
    assert!(!settings_path.exists(), "settings file missing at boot");
    let backup = root.join("absent-settings-backup.json");
    write_backup_without_settings(&backup);
    cx.update(|cx| {
        harness.view.update(cx, |view, _cx| {
            view.settings_ctl.settings.player = "missing-file-sentinel".to_string();
        });
    });
    run_import(&harness, &backup, cx);
    assert!(
        !settings_path.exists(),
        "import without a settings section must not create vistora-settings.json"
    );
    cx.update(|cx| {
        assert_eq!(
            harness.view.read(cx).settings_ctl.settings.player,
            "missing-file-sentinel"
        );
    });
}

#[gpui_kit::test]
fn import_with_settings_updates_ui_explore_query_and_reloads_library_and_trending(
    cx: &mut TestAppContext,
) {
    let harness = open_shell(cx);
    let root = harness.state_root().to_path_buf();
    let new_library = root.join("imported-library");
    fs::create_dir_all(&new_library).expect("create imported library dir");
    let new_library_display = new_library.display().to_string();
    let backup = root.join("settings-reload-backup.json");
    write_backup(
        &backup,
        json!({
            "player": "mpv",
            "profile": "",
            "library_dirs": [new_library_display],
            "catalog_filters": {"query": "imported query"},
        }),
    );
    let generation_before = cx.update(|cx| {
        harness.view.update(cx, |view, _cx| {
            view.trending_ctl.trending_movies = vec![MediaRef {
                id: "sentinel-movie".to_string(),
                title: "Sentinel Movie".to_string(),
                ..MediaRef::default()
            }];
            view.library_ctl.library_generation
        })
    });
    run_import(&harness, &backup, cx);

    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert_eq!(view.settings_ctl.settings.player, "mpv");
        assert_eq!(view.settings_ctl.settings.profile, "");
        assert_eq!(
            view.settings_ctl.settings.library_dirs,
            vec![new_library_display.clone()]
        );
        assert_eq!(
            view.settings_ctl.settings.catalog_filters.query,
            "imported query"
        );
        assert_eq!(
            view.settings_ctl
                .settings_library
                .read(cx)
                .value()
                .to_string(),
            new_library_display,
            "settings inputs reseeded from imported settings"
        );
        assert_eq!(view.explore_ctl.catalog_filters.query, "imported query");
        assert_eq!(
            view.explore_query_field_value(cx),
            "imported query",
            "Explore query input updated from imported catalog filters"
        );
        assert!(
            view.library_ctl.library_generation > generation_before,
            "library rescan triggered after settings restore"
        );
        assert_eq!(
            view.library_ctl.library_dirs,
            vec![new_library_display],
            "library scan applied the imported library dirs"
        );
        assert!(
            view.trending_ctl.trending_movies.is_empty(),
            "trending reload replaced the sentinel rows"
        );
    });
}

#[gpui_kit::test]
#[expect(
    clippy::too_many_lines,
    reason = "one end-to-end test drives persistence, rescan, and filter barriers while a storage operation is in flight"
)]
fn storage_operation_blocks_persistence_writes_until_completion(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = harness.state_root().to_path_buf();
    let handlers = cx.update(|cx| {
        let view = harness.view.read(cx);
        let explore_query = view.explore_ctl.explore_query.clone();
        let filter_preset_name = view.explore_ctl.filter_preset_name.clone();
        let search_input = view.search_ctl.input.clone();
        VistoraView::build_handlers(
            &harness.view,
            &explore_query,
            &filter_preset_name,
            &search_input,
        )
        .2
    });
    let settings_path = canonical_settings(&root);
    let before_settings = fs::read(&settings_path).expect("seed settings");
    let destination = root.join("barrier-export.json");
    let media = MediaRef {
        id: "barrier-movie".to_string(),
        title: "Barrier Movie".to_string(),
        kind: MediaKind::Movie,
        play_target: Some("Barrier Movie".to_string()),
        ..MediaRef::default()
    };
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            set_backup_path(view, window, cx, &destination);
            view.handle_storage_action(StorageAction::ExportBackup, window, cx);
            assert!(view.profiles_ctl.storage_operation_in_progress);
            assert!(view.profiles_ctl.writes_blocked());
            let watchlist_before = view.watchlist_ctl.watchlist.clone();
            let ratings_before = view.collections_ctl.ratings.clone();
            let settings_before = view.settings_ctl.settings.clone();
            let player_input = view.settings_ctl.settings_player.clone();
            set_field(&player_input, "blocked-player", window, cx);
            view.toggle_watchlist(&media, cx);
            view.rate_media(&media, RatingValue::Like, cx);
            view.save_settings(cx);
            assert_eq!(view.watchlist_ctl.watchlist, watchlist_before);
            assert_eq!(view.collections_ctl.ratings, ratings_before);
            assert_eq!(view.settings_ctl.settings, settings_before);
            assert_eq!(view.queued_persist_count(), 0);
            assert!(!view.watchlist_ctl.contains("barrier-movie"));
        });
        let (
            library_state_before,
            library_generation_before,
            library_dirs_before,
            catalog_filters_before,
            explore_query_before,
        ) = {
            let view = harness.view.read(cx);
            (
                view.library_ctl.library_state.clone(),
                view.library_ctl.library_generation,
                view.library_ctl.library_dirs.clone(),
                view.explore_ctl.catalog_filters.clone(),
                view.explore_query_field_value(cx),
            )
        };
        (handlers.rescan_library)(window, cx);
        let mut requested_filters = catalog_filters_before.clone();
        requested_filters.kind = crate::services::catalog_service::KindFilter::Movies;
        requested_filters.query = "blocked filter change".to_string();
        (handlers.set_filters)(requested_filters, window, cx);
        let view = harness.view.read(cx);
        assert_eq!(
            view.library_ctl.library_state, library_state_before,
            "blocked rescan leaves library state unchanged"
        );
        assert_eq!(
            view.library_ctl.library_generation, library_generation_before,
            "blocked rescan does not start a new scan"
        );
        assert_eq!(
            view.library_ctl.library_dirs, library_dirs_before,
            "blocked rescan leaves scanned directories unchanged"
        );
        assert_eq!(
            view.explore_ctl.catalog_filters, catalog_filters_before,
            "blocked filter change leaves local catalog filters unchanged"
        );
        assert_eq!(
            view.explore_query_field_value(cx),
            explore_query_before,
            "blocked filter change leaves the Explore query input unchanged"
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();

    assert!(destination.exists(), "export runs to completion");
    assert_eq!(
        fs::read(&settings_path).expect("settings after blocked save"),
        before_settings,
        "blocked settings save must not rewrite settings file"
    );
    for file in ["vistora-watchlist.json", "vistora-ratings.json"] {
        assert!(
            !root.join("playr").join(file).exists(),
            "blocked action must not create {file}"
        );
    }
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(!view.profiles_ctl.storage_operation_in_progress);
        assert!(!view.profiles_ctl.writes_blocked());
        assert_eq!(
            view.settings_ctl.settings.player, "vlc",
            "blocked settings save leaves local settings unchanged"
        );
    });

    cx.update_window(harness.handle.into(), |_, _window, cx| {
        harness.view.update(cx, |view, cx| {
            view.toggle_watchlist(&media, cx);
            view.rate_media(&media, RatingValue::Like, cx);
            view.save_settings(cx);
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(view.watchlist_ctl.contains("barrier-movie"));
        assert!(
            view.collections_ctl
                .ratings
                .iter()
                .any(|item| item.id == "barrier-movie")
        );
        assert_eq!(view.settings_ctl.settings.player, "blocked-player");
    });
    let ctx = ProfileContext::with_state_root(None, Some(root));
    assert_eq!(
        settings_service::load(&ctx).player,
        "blocked-player",
        "settings action persists after storage completion"
    );
    assert_eq!(watchlist_service::list(&ctx).len(), 1);
    assert_eq!(ratings_service::list(&ctx).len(), 1);
}

#[gpui_kit::test]
fn import_with_settings_resets_stale_remote_explore_catalog(cx: &mut TestAppContext) {
    use crate::services::catalog_service::KindFilter;
    use crate::test_api::{
        TestCatalogKind, TestCatalogRow, TestExploreRemoteSeed, TestExploreSource,
    };

    let harness = open_shell(cx);
    let root = harness.state_root().to_path_buf();
    let backup = root.join("remote-reset-backup.json");
    write_backup(
        &backup,
        json!({
            "profile": "",
            "catalog_filters": {"kind": "movies"},
        }),
    );
    let generation_before = cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.inject_explore_remote(
                TestExploreRemoteSeed {
                    source: TestExploreSource::Trending,
                    rows: vec![TestCatalogRow::new(
                        "tmdb-movie-701",
                        "Remote Drama",
                        TestCatalogKind::Movie,
                    )],
                    page: 1,
                    total_pages: 3,
                    loading: false,
                    error: None,
                },
                cx,
            );
            assert_eq!(view.explore_ctl.catalog_filters.kind, KindFilter::All);
            assert_eq!(view.explore_ctl.explore_catalog.items().len(), 1);
            view.explore_ctl.explore_generation
        })
    });
    run_import(&harness, &backup, cx);

    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert_eq!(view.explore_ctl.catalog_filters.kind, KindFilter::Movies);
        assert_eq!(
            view.explore_ctl.explore_catalog.items().len(),
            0,
            "imported filters must clear stale remote rows from the old kind"
        );
        assert_eq!(
            view.explore_ctl.explore_catalog.page(),
            0,
            "catalog restarts from empty page zero"
        );
        assert!(
            view.explore_ctl.explore_generation > generation_before,
            "import triggers an Explore refresh/invalidation from page 1"
        );
        assert_eq!(
            view.explore_ctl.explore_remote_state,
            crate::components::states::LoadState::Ready
        );
        assert!(view.explore_ctl.explore_load_error.is_none());
    });
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.test_trigger_explore_load_more(cx);
            assert!(
                view.explore_ctl.explore_catalog.is_empty(),
                "Load more cannot append page 2 of the new kind onto old rows"
            );
            assert_eq!(view.explore_ctl.explore_catalog.page(), 0);
        });
    });
}

#[gpui_kit::test]
fn import_invalidates_a_cached_tmdb_key_stripped_from_the_backup(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, seed_keycache_profile);
    let root = harness.state_root().to_path_buf();
    let ctx = ProfileContext::with_state_root(Some("keycache".to_string()), Some(root.clone()));
    let mut settings = settings_service::load(&ctx);
    settings.tmdb_api_key = Some("old-cached-key".to_string());
    settings.opensubtitles_api_key = Some("old-opensubtitles-key".to_string());
    settings_service::save(&ctx, &settings).expect("seed old TMDB key");
    assert!(
        metadata_service::has_api_key(&ctx),
        "old key is cached before import"
    );

    let backup = root.join("keycache-backup.json");
    write_backup(
        &backup,
        json!({
            "profile": "keycache",
            "player": "imported-player",
            "opensubtitles_api_key": "smuggled-opensubtitles-key",
        }),
    );
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            set_backup_path(view, window, cx, &backup);
            view.handle_storage_action(StorageAction::BeginImport, window, cx);
            view.handle_storage_action(StorageAction::ConfirmImport, window, cx);
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();

    let loaded = settings_service::load(&ctx);
    assert_eq!(loaded.profile, "keycache");
    assert_eq!(loaded.player, "imported-player");
    assert_eq!(loaded.tmdb_api_key, None, "backup strips the API key");
    assert_eq!(
        loaded.opensubtitles_api_key, None,
        "backup strips the OpenSubtitles API key"
    );
    assert!(
        !metadata_service::has_api_key(&ctx),
        "import must invalidate the old cached TMDB key"
    );
}

#[gpui_kit::test]
fn repeated_export_is_refused_while_storage_op_is_in_flight(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let destination = harness.state_root().join("export.json");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            set_backup_path(view, window, cx, &destination);
            view.handle_storage_action(StorageAction::ExportBackup, window, cx);
            view.handle_storage_action(StorageAction::ExportBackup, window, cx);
        });
    })
    .expect("update_window failed");
    cx.update(|cx| {
        assert!(
            harness.view.read(cx).profiles_ctl.pin_panel_busy,
            "storage operation claims the shared busy guard before spawning"
        );
    });
    let (foreground, _) = cx.dispatcher.scheduler().pending_task_counts();
    assert_eq!(
        foreground, 1,
        "the repeated export click must not spawn a second task"
    );
    cx.run_until_parked();
    assert!(
        destination.exists(),
        "the accepted export runs to completion"
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            !view.profiles_ctl.pin_panel_busy,
            "completion releases the guard"
        );
        assert!(
            view.settings_ctl
                .storage_message
                .as_deref()
                .is_some_and(|message| message.starts_with("Backup written to")),
            "accepted export reports its result: {:?}",
            view.settings_ctl.storage_message
        );
    });
}

#[gpui_kit::test]
fn storage_failure_releases_busy_guard_for_retry(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = harness.state_root().to_path_buf();
    let blocker = root.join("blocking-file");
    fs::write(&blocker, "not a directory").expect("write blocker");
    let bad_destination = blocker.join("backup.json");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            set_backup_path(view, window, cx, &bad_destination);
            view.handle_storage_action(StorageAction::ExportBackup, window, cx);
        });
    })
    .expect("update_window failed");
    cx.update(|cx| {
        assert!(
            harness.view.read(cx).profiles_ctl.pin_panel_busy,
            "failed-path export still claims the guard first"
        );
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            !view.profiles_ctl.pin_panel_busy,
            "failure releases the guard"
        );
        assert!(
            view.settings_ctl
                .storage_message
                .as_deref()
                .is_some_and(|message| message.starts_with("Storage operation failed:")),
            "failure is surfaced honestly: {:?}",
            view.settings_ctl.storage_message
        );
    });

    let retry_destination = root.join("retry.json");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            set_backup_path(view, window, cx, &retry_destination);
            view.handle_storage_action(StorageAction::ExportBackup, window, cx);
        });
    })
    .expect("update_window failed");
    cx.update(|cx| {
        assert!(
            harness.view.read(cx).profiles_ctl.pin_panel_busy,
            "retry is accepted after failure released the guard"
        );
    });
    cx.run_until_parked();
    assert!(retry_destination.exists(), "retry export completes");
}

#[gpui_kit::test]
fn storage_and_profile_switch_mutually_block_each_other(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = harness.state_root().to_path_buf();
    profile_service::create(Some(&root), "alice", "Alice", Avatar::Orbit).expect("seed alice");
    let export = root.join("blocked-switch-export.json");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            set_backup_path(view, window, cx, &export);
            view.handle_storage_action(StorageAction::ExportBackup, window, cx);
            view.handle_profile_action(ProfileAction::Switch("alice".to_string()), window, cx);
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();
    assert_eq!(
        settings_service::load_for_boot(Some(&root))
            .expect("boot")
            .profile,
        "",
        "a profile switch cannot race an in-flight storage operation"
    );

    let switch_export = root.join("blocked-storage-export.json");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            set_backup_path(view, window, cx, &switch_export);
            view.handle_profile_action(ProfileAction::Switch("alice".to_string()), window, cx);
            view.handle_storage_action(StorageAction::ExportBackup, window, cx);
        });
    })
    .expect("update_window failed");
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            view.profiles_ctl.pin_panel_busy,
            "profile switch claims the shared guard"
        );
    });
    cx.run_until_parked();
    assert!(
        !switch_export.exists(),
        "storage export cannot race an in-flight profile switch"
    );
    assert_eq!(
        settings_service::load_for_boot(Some(&root))
            .expect("boot")
            .profile,
        "alice",
        "the accepted switch persists its selection"
    );
}

#[gpui_kit::test]
#[expect(
    clippy::too_many_lines,
    reason = "one in-flight storage operation covers all four blocked profile mutation actions"
)]
fn storage_operation_blocks_all_profile_mutation_actions(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, |root| {
        profile_service::create(Some(root), "bob", "Bob", Avatar::Orbit).expect("seed bob");
    });
    let root = harness.state_root().to_path_buf();
    let export = root.join("blocked-profile-actions-export.json");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let slug = view.profiles_ctl.profile_new_slug.clone();
            let name = view.profiles_ctl.profile_new_name.clone();
            let rename = view.profiles_ctl.profile_rename_input.clone();
            let delete = view.profiles_ctl.profile_delete_input.clone();
            set_field(&slug, "carol", window, cx);
            set_field(&name, "Carol", window, cx);
            set_field(&rename, "Robert", window, cx);
            set_field(&delete, "bob", window, cx);
            view.profiles_ctl.profile_rename_target = Some("bob".to_string());
            view.profiles_ctl.profile_delete_target = Some("bob".to_string());
            set_backup_path(view, window, cx, &export);
            view.handle_storage_action(StorageAction::ExportBackup, window, cx);
            assert!(view.profiles_ctl.pin_panel_busy);
            view.handle_profile_action(ProfileAction::Create, window, cx);
            view.handle_profile_action(ProfileAction::ApplyRename, window, cx);
            view.handle_profile_action(ProfileAction::ConfirmDelete, window, cx);
            view.handle_profile_action(ProfileAction::CycleAvatar("bob".to_string()), window, cx);
            assert!(
                view.profiles_ctl.pin_panel_busy,
                "storage operation still holds the shared guard"
            );
            assert_eq!(
                view.profiles_ctl.profile_rename_target.as_deref(),
                Some("bob"),
                "blocked rename keeps its pending target"
            );
            assert_eq!(
                view.profiles_ctl.profile_delete_target.as_deref(),
                Some("bob"),
                "blocked delete keeps its pending target"
            );
            assert_eq!(
                view.profiles_ctl.profile_message, None,
                "blocked profile mutations leave the message untouched"
            );
            assert_eq!(
                view.profiles_ctl.profile_new_slug.read(cx).value().trim(),
                "carol",
                "blocked create leaves its slug input"
            );
            assert_eq!(
                view.profiles_ctl
                    .profile_rename_input
                    .read(cx)
                    .value()
                    .trim(),
                "Robert",
                "blocked rename leaves its input"
            );
            assert_eq!(
                view.profiles_ctl
                    .profile_delete_input
                    .read(cx)
                    .value()
                    .trim(),
                "bob",
                "blocked delete leaves its input"
            );
            let bob = view
                .profiles_ctl
                .profiles
                .iter()
                .find(|profile| profile.slug == "bob")
                .expect("bob listed");
            assert_eq!(
                bob.avatar,
                Avatar::Orbit,
                "blocked avatar cycle leaves the listed avatar"
            );
        });
    })
    .expect("update_window failed");
    let (foreground, _) = cx.dispatcher.scheduler().pending_task_counts();
    assert_eq!(
        foreground, 1,
        "blocked profile mutations spawn no background tasks"
    );
    cx.run_until_parked();
    assert!(export.exists(), "export runs to completion");
    assert!(
        !harness.profile_dir("carol").exists(),
        "blocked create writes no profile directory"
    );
    let bob = profile_service::load(Some(&root), "bob").expect("bob remains");
    assert_eq!(bob.display_name, "Bob", "blocked rename writes nothing");
    assert_eq!(
        bob.avatar,
        Avatar::Orbit,
        "blocked avatar cycle writes nothing"
    );
    assert!(
        harness.profile_dir("bob").is_dir(),
        "blocked delete removes nothing"
    );
}

fn imported_backup_envelope() -> Value {
    json!({
        "app": "playr",
        "version": 2,
        "created_at": 0,
        "history": {
            "version": 1,
            "entries": [{ "title": "Imported Film", "kind": "movie", "played_at": 100 }],
        },
        "watchlist": [{
            "id": "imported-movie",
            "title": "Imported Movie",
            "kind_label": "movie",
            "year": 2024,
            "play_target": "Imported Movie",
            "added_at": 1,
        }],
        "settings": { "player": "mpv", "profile": "" },
        "search_recents": ["imported-query"],
        "collections": [{
            "id": "collection-imported",
            "name": "Imported Collection",
            "member_ids": ["imported-movie"],
            "members": [{
                "id": "imported-movie",
                "title": "Imported Movie",
                "kind_label": "movie",
                "year": 2024,
                "play_target": "Imported Movie",
            }],
            "created_at": 10,
        }],
        "ratings": [{
            "id": "imported-movie",
            "title": "Imported Movie",
            "kind_label": "movie",
            "year": 2024,
            "play_target": "Imported Movie",
            "tmdb_id": null,
            "genres": [],
            "episode_label": null,
            "value": "like",
        }],
        "command_recents": ["go-home", "open-search"],
        "profile": {
            "display_name": "Imported Name",
            "avatar": "violet",
            "created_at": 42,
            "pin_phc": "SMUGGLED-PIN",
            "extra": "DROP",
        },
    })
}

fn assert_imported_ui(view: &VistoraView) {
    assert_eq!(view.settings_ctl.settings.player, "mpv");
    assert_eq!(view.search_ctl.recent, ["imported-query".to_string()]);
    assert_eq!(
        view.palette_ctl.recent_commands,
        ["go-home".to_string(), "open-search".to_string()]
    );
    assert!(
        view.watchlist_ctl
            .watchlist
            .iter()
            .any(|item| item.id == "imported-movie"),
        "imported watchlist reloads into UI state"
    );
    assert!(
        view.collections_ctl
            .collections
            .iter()
            .any(|collection| collection.name == "Imported Collection"),
        "imported collections reload into UI state"
    );
    assert!(
        view.collections_ctl
            .ratings
            .iter()
            .any(|item| item.id == "imported-movie"),
        "imported ratings reload into UI state"
    );
    assert_eq!(view.history_ctl.history.len(), 1);
    assert_eq!(view.history_ctl.history[0].title, "Imported Film");
    assert_eq!(
        view.profiles_ctl.current_profile.display_name,
        "Imported Name"
    );
    assert_eq!(view.profiles_ctl.current_profile.avatar, Avatar::Violet);
    assert_eq!(view.profiles_ctl.current_profile.created_at, Some(42));
    assert_eq!(
        view.profiles_ctl.current_profile.pin_status,
        PinStatus::Unprotected
    );
    assert!(
        view.profiles_ctl
            .profiles
            .iter()
            .any(|profile| profile.slug.is_empty() && profile.display_name == "Imported Name"),
        "imported profile metadata reloads into the profile list"
    );
    let message = view
        .settings_ctl
        .storage_message
        .as_deref()
        .expect("import success message");
    assert!(message.starts_with("Restored backup"), "{message}");
    for expected in [
        "collections: 1 collection",
        "ratings: 1 rating",
        "command recents: 2 recents",
        "profile: 3 fields",
    ] {
        assert!(message.contains(expected), "{expected}: {message}");
    }
}

fn assert_imported_disk_state(root: &Path) {
    let ctx = ProfileContext::with_state_root(None, Some(root.to_path_buf()));
    assert_eq!(settings_service::load(&ctx).player, "mpv");
    assert_eq!(search_recents::list(&ctx), ["imported-query"]);
    assert_eq!(command_palette::list(&ctx), ["go-home", "open-search"]);
    assert_eq!(watchlist_service::list(&ctx).len(), 1);
    assert_eq!(collections_service::list(&ctx).len(), 1);
    assert_eq!(ratings_service::list(&ctx).len(), 1);
    assert_eq!(history_service::list_recent(&ctx).len(), 1);
    let disk_profile = profile_service::load(Some(root), "").expect("load profile");
    assert_eq!(disk_profile.display_name, "Imported Name");
    assert_eq!(disk_profile.avatar, Avatar::Violet);
    assert_eq!(disk_profile.created_at, Some(42));
    assert_eq!(disk_profile.pin_status, PinStatus::Unprotected);
    let profile_raw =
        fs::read_to_string(root.join("playr").join("profile.json")).expect("profile file");
    assert!(!profile_raw.contains("pin_phc"), "{profile_raw}");
    assert!(!profile_raw.contains("SMUGGLED-PIN"), "{profile_raw}");
    assert!(!profile_raw.contains("DROP"), "{profile_raw}");
}

#[gpui_kit::test]
fn import_reloads_all_profile_state_and_profile_metadata(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = harness.state_root().to_path_buf();
    let backup = root.join("full-backup.json");
    fs::write(
        &backup,
        serde_json::to_string_pretty(&imported_backup_envelope()).expect("backup JSON"),
    )
    .expect("write backup");

    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            set_backup_path(view, window, cx, &backup);
            view.handle_storage_action(StorageAction::BeginImport, window, cx);
            view.handle_storage_action(StorageAction::ConfirmImport, window, cx);
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();

    cx.update(|cx| assert_imported_ui(harness.view.read(cx)));
    assert_imported_disk_state(&root);
}

#[gpui_kit::test]
fn import_reloads_profile_metadata_and_keeps_local_pin_status(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = harness.state_root().to_path_buf();
    profile_service::set_pin(Some(&root), "", "2468").expect("seed local PIN");
    let profile_path = root.join("playr").join("profile.json");
    let local_profile: Value =
        serde_json::from_str(&fs::read_to_string(&profile_path).expect("local profile exists"))
            .expect("local profile JSON");
    let local_pin = local_profile["pin_phc"].clone();

    let backup = root.join("profile-backup.json");
    let envelope = json!({
        "app": "playr",
        "version": 2,
        "created_at": 0,
        "settings": { "player": "vlc", "profile": "" },
        "profile": {
            "display_name": "Imported Name",
            "avatar": "tide",
            "created_at": 5,
            "pin_phc": "SMUGGLED-PIN",
        },
    });
    fs::write(
        &backup,
        serde_json::to_string_pretty(&envelope).expect("backup JSON"),
    )
    .expect("write backup");

    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            set_backup_path(view, window, cx, &backup);
            view.handle_storage_action(StorageAction::BeginImport, window, cx);
            view.handle_storage_action(StorageAction::ConfirmImport, window, cx);
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();

    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(!view.profiles_ctl.pin_locked());
        assert_eq!(
            view.profiles_ctl.current_profile.display_name,
            "Imported Name"
        );
        assert_eq!(view.profiles_ctl.current_profile.avatar, Avatar::Tide);
        assert_eq!(view.profiles_ctl.current_profile.created_at, Some(5));
        assert_eq!(
            view.profiles_ctl.current_profile.pin_status,
            PinStatus::Protected,
            "reloaded profile keeps the local PIN status"
        );
        assert!(
            view.profiles_ctl
                .profiles
                .iter()
                .any(|profile| profile.slug.is_empty()
                    && profile.display_name == "Imported Name"
                    && profile.pin_status == PinStatus::Protected),
            "reloaded profile list keeps local PIN status with imported metadata"
        );
    });

    let stored: Value =
        serde_json::from_str(&fs::read_to_string(&profile_path).expect("profile")).expect("JSON");
    assert_eq!(stored["pin_phc"], local_pin);
    assert_eq!(stored["display_name"], json!("Imported Name"));
    assert_eq!(stored["avatar"], json!("tide"));
    assert_eq!(stored["created_at"], json!(5));
    let raw = fs::read_to_string(&profile_path).expect("profile raw");
    assert!(!raw.contains("SMUGGLED-PIN"), "{raw}");
}

#[gpui_kit::test]
fn export_flushes_pending_state_before_writing_backup(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = harness.state_root().to_path_buf();
    let destination = root.join("flushed-export.json");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let ctx = view.profile_ctx().expect("profile ctx").clone();
            let key = view.persistence.schedule(
                &ctx,
                PersistPayload::Settings(Box::new(UserSettings {
                    player: "pending-export-player".to_string(),
                    ..UserSettings::default()
                })),
                PersistErrorReport::Silent,
            );
            assert!(
                key.is_some(),
                "idle settings file accepts a pending flush key"
            );
            set_backup_path(view, window, cx, &destination);
            view.handle_storage_action(StorageAction::ExportBackup, window, cx);
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();

    let envelope: Value = serde_json::from_str(
        &fs::read_to_string(&destination).expect("export written after flush"),
    )
    .expect("backup JSON");
    assert_eq!(
        envelope["settings"]["player"],
        json!("pending-export-player"),
        "export reads settings after flushing the pending write"
    );
    let ctx = ProfileContext::with_state_root(None, Some(root));
    assert_eq!(
        settings_service::load(&ctx).player,
        "pending-export-player",
        "pending settings write reached disk before export"
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            view.settings_ctl
                .storage_message
                .as_deref()
                .is_some_and(|message| message.starts_with("Backup written to")),
            "export success is surfaced: {:?}",
            view.settings_ctl.storage_message
        );
    });
}

#[gpui_kit::test]
fn export_aborts_without_writing_when_pending_flush_fails(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = harness.state_root().to_path_buf();
    let destination = root.join("failed-flush-export.json");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let ctx = view.profile_ctx().expect("profile ctx").clone();
            let key = view.persistence.schedule(
                &ctx,
                PersistPayload::Settings(Box::new(UserSettings {
                    profile: "wrong-profile".to_string(),
                    ..UserSettings::default()
                })),
                PersistErrorReport::Silent,
            );
            assert!(key.is_some(), "idle settings file accepts a pending key");
            set_backup_path(view, window, cx, &destination);
            view.handle_storage_action(StorageAction::ExportBackup, window, cx);
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();

    assert!(
        !destination.exists(),
        "export must not write partial stale state after a failed flush"
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            !view.profiles_ctl.pin_panel_busy,
            "failed export releases the busy guard"
        );
        let message = view
            .settings_ctl
            .storage_message
            .as_deref()
            .expect("failure message");
        assert!(
            message.starts_with("Storage operation failed:"),
            "{message}"
        );
        assert!(
            message.contains("Could not save pending changes before exporting this backup"),
            "{message}"
        );
        assert_eq!(
            view.queued_persist_count(),
            1,
            "failed flush keeps the pending write"
        );
    });
}
