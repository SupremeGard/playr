use std::path::Path;

use gpui_kit::component::input::InputState;
use gpui_kit::{AppContext as _, Context, Entity, TestAppContext, Window};

use super::super::app::VistoraView;
use super::super::pages::settings::ProfileAction;
use super::super::services::profile_service::{self, Avatar};
use super::test_support::{open_shell, open_shell_with, open_shell_with_held_state_lock};

fn set_field(
    input: &Entity<InputState>,
    value: &str,
    window: &mut Window,
    cx: &mut Context<VistoraView>,
) {
    input.update(cx, |state, cx| state.set_value(value, window, cx));
}

#[gpui_kit::test]
fn profile_create_runs_off_thread_and_refreshes_the_list_after_completion(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let state_root = harness.state_root().to_path_buf();
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let slug = view.profiles_ctl.profile_new_slug.clone();
            let name = view.profiles_ctl.profile_new_name.clone();
            set_field(&slug, "bob", window, cx);
            set_field(&name, "Bob", window, cx);
            view.handle_profile_action(ProfileAction::Create, window, cx);
        });
    })
    .expect("update_window failed");
    assert!(
        !profile_service::list(Some(&state_root))
            .profiles
            .iter()
            .any(|profile| profile.slug == "bob"),
        "profile create must not mutate disk synchronously on the UI path"
    );
    cx.run_until_parked();
    let listed = profile_service::list(Some(&state_root));
    assert!(
        listed
            .profiles
            .iter()
            .any(|profile| profile.slug == "bob" && profile.label() == "Bob"),
        "created profile should appear on disk after the background task: {listed:?}"
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            view.profiles_ctl
                .profiles
                .iter()
                .any(|profile| profile.slug == "bob" && profile.label() == "Bob"),
            "background completion should refresh the listed profiles"
        );
        assert_eq!(
            view.profiles_ctl.profile_message.as_deref(),
            Some("Created profile Bob")
        );
        assert!(
            view.profiles_ctl
                .profile_new_slug
                .read(cx)
                .value()
                .is_empty(),
            "successful create clears the slug input"
        );
    });
}

#[gpui_kit::test]
fn profile_create_double_submit_is_ignored_while_in_flight(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let state_root = harness.state_root().to_path_buf();
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let slug = view.profiles_ctl.profile_new_slug.clone();
            let name = view.profiles_ctl.profile_new_name.clone();
            set_field(&slug, "bob", window, cx);
            set_field(&name, "Bob", window, cx);
            view.handle_profile_action(ProfileAction::Create, window, cx);
            view.handle_profile_action(ProfileAction::Create, window, cx);
        });
    })
    .expect("update_window failed");
    assert!(
        !harness.profile_dir("bob").exists(),
        "neither rapid click may mutate disk synchronously"
    );
    cx.run_until_parked();
    let listed = profile_service::list(Some(&state_root));
    assert_eq!(
        listed
            .profiles
            .iter()
            .filter(|profile| profile.slug == "bob")
            .count(),
        1,
        "the second rapid submit must be refused while the first is in flight"
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert_eq!(
            view.profiles_ctl.profile_message.as_deref(),
            Some("Created profile Bob"),
            "the ignored duplicate must not overwrite the success message"
        );
    });
}

#[gpui_kit::test]
fn profile_avatar_cycle_runs_off_thread_and_ignores_rapid_repeat(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, |root| {
        profile_service::create(Some(root), "bob", "Bob", Avatar::Orbit).expect("seed bob");
    });
    let state_root = harness.state_root().to_path_buf();
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_profile_action(ProfileAction::CycleAvatar("bob".to_string()), window, cx);
            view.handle_profile_action(ProfileAction::CycleAvatar("bob".to_string()), window, cx);
        });
    })
    .expect("update_window failed");
    assert_eq!(
        profile_service::load(Some(&state_root), "bob")
            .expect("seeded bob")
            .avatar,
        Avatar::Orbit,
        "avatar cycling must not write synchronously"
    );
    cx.run_until_parked();
    let stored = profile_service::load(Some(&state_root), "bob").expect("bob still exists");
    assert_eq!(
        stored.avatar,
        Avatar::Ember,
        "only the first rapid click cycles the avatar"
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        let listed = view
            .profiles_ctl
            .profiles
            .iter()
            .find(|profile| profile.slug == "bob")
            .expect("bob listed");
        assert_eq!(listed.avatar, Avatar::Ember);
        assert_eq!(view.profiles_ctl.profile_message, None);
    });
}

#[gpui_kit::test]
fn profile_rename_and_delete_run_off_thread_and_apply_results(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, |root| {
        profile_service::create(Some(root), "bob", "Bob", Avatar::Orbit).expect("seed bob");
    });
    let state_root = harness.state_root().to_path_buf();
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_profile_action(ProfileAction::BeginRename("bob".to_string()), window, cx);
            let rename = view.profiles_ctl.profile_rename_input.clone();
            set_field(&rename, "Robert", window, cx);
            view.handle_profile_action(ProfileAction::ApplyRename, window, cx);
        });
    })
    .expect("update_window failed");
    assert_eq!(
        profile_service::load(Some(&state_root), "bob")
            .expect("seeded bob")
            .display_name,
        "Bob",
        "rename must not mutate disk synchronously"
    );
    cx.run_until_parked();
    assert_eq!(
        profile_service::load(Some(&state_root), "bob")
            .expect("renamed bob")
            .display_name,
        "Robert"
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert_eq!(view.profiles_ctl.profile_rename_target, None);
        assert_eq!(
            view.profiles_ctl.profile_message.as_deref(),
            Some("Renamed bob")
        );
        assert!(
            view.profiles_ctl
                .profiles
                .iter()
                .any(|profile| profile.slug == "bob" && profile.label() == "Robert")
        );
    });

    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_profile_action(ProfileAction::BeginDelete("bob".to_string()), window, cx);
            let delete = view.profiles_ctl.profile_delete_input.clone();
            set_field(&delete, "bob", window, cx);
            view.handle_profile_action(ProfileAction::ConfirmDelete, window, cx);
        });
    })
    .expect("update_window failed");
    assert!(
        harness.profile_dir("bob").is_dir(),
        "delete must not mutate disk synchronously"
    );
    cx.run_until_parked();
    assert!(
        !harness.profile_dir("bob").exists(),
        "profile directory should be deleted after background completion"
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert_eq!(view.profiles_ctl.profile_delete_target, None);
        assert_eq!(
            view.profiles_ctl.profile_message.as_deref(),
            Some("Deleted profile bob")
        );
        assert!(
            view.profiles_ctl
                .profiles
                .iter()
                .all(|profile| profile.slug != "bob")
        );
        assert!(
            view.profiles_ctl
                .profile_delete_input
                .read(cx)
                .value()
                .is_empty()
        );
    });
}

#[gpui_kit::test]
fn profile_failure_surfaces_message_and_releases_busy_for_retry(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, |root| {
        profile_service::create(Some(root), "bob", "Bob", Avatar::Orbit).expect("seed bob");
    });
    let state_root = harness.state_root().to_path_buf();
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let slug = view.profiles_ctl.profile_new_slug.clone();
            let name = view.profiles_ctl.profile_new_name.clone();
            set_field(&slug, "bob", window, cx);
            set_field(&name, "Duplicate", window, cx);
            view.handle_profile_action(ProfileAction::Create, window, cx);
        });
    })
    .expect("update_window failed");
    cx.update(|cx| {
        assert_eq!(
            harness.view.read(cx).profiles_ctl.profile_message,
            None,
            "profile errors surface only after the background completion"
        );
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        let message = view
            .profiles_ctl
            .profile_message
            .as_deref()
            .expect("duplicate error message");
        assert!(
            message.contains("already exists"),
            "duplicate create reports the service error: {message}"
        );
        assert_eq!(
            view.profiles_ctl
                .profiles
                .iter()
                .filter(|profile| profile.slug == "bob")
                .count(),
            1,
            "failed create leaves the existing profile untouched"
        );
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let slug = view.profiles_ctl.profile_new_slug.clone();
            let name = view.profiles_ctl.profile_new_name.clone();
            set_field(&slug, "carol", window, cx);
            set_field(&name, "Carol", window, cx);
            view.handle_profile_action(ProfileAction::Create, window, cx);
        });
    })
    .expect("update_window failed");
    assert!(
        !harness.profile_dir("carol").exists(),
        "retry runs off-thread after the failure released the busy guard"
    );
    cx.run_until_parked();
    assert!(
        profile_service::list(Some(&state_root))
            .profiles
            .iter()
            .any(|profile| profile.slug == "carol" && profile.label() == "Carol"),
        "retry create succeeds after failure"
    );
}

fn seed_locked_alice(root: &Path) {
    use super::super::services::collections_service;
    use super::super::services::command_palette;
    use super::super::services::profile::settings_service::{self, UserSettings};
    use super::super::services::ratings_service::{self, RatingChange, RatingValue};
    use super::super::services::search_recents;
    use super::super::services::watchlist_service::{self, WatchlistChange, WatchlistItem};
    use super::super::services::{MediaKind, MediaRef, ProfileContext};

    profile_service::create(Some(root), "alice", "Alice", Avatar::Orbit).expect("seed alice");
    profile_service::set_pin(Some(root), "alice", "2468").expect("seed alice PIN");
    profile_service::set_default(Some(root), "alice").expect("select alice");
    let ctx = ProfileContext::with_state_root(Some("alice".to_string()), Some(root.to_path_buf()));
    settings_service::save(
        &ctx,
        &UserSettings {
            profile: "alice".to_string(),
            player: "alice-player-sentinel".to_string(),
            library_dirs: vec![root.join("library").display().to_string()],
            ..UserSettings::default()
        },
    )
    .expect("seed alice settings");
    search_recents::save(&ctx, &["alice-query".to_string()]).expect("seed recents");
    command_palette::save(&ctx, &["alice-command".to_string()]).expect("seed palette");
    let media = MediaRef {
        id: "alice-movie".to_string(),
        title: "Alice Movie".to_string(),
        kind: MediaKind::Movie,
        play_target: Some("Alice Movie".to_string()),
        ..MediaRef::default()
    };
    watchlist_service::apply_changes(&ctx, &[WatchlistChange::Add(WatchlistItem::from(&media))])
        .expect("seed watchlist");
    ratings_service::apply_changes(
        &ctx,
        &[RatingChange::Set {
            media: media.clone(),
            value: RatingValue::Like,
        }],
    )
    .expect("seed rating");
    collections_service::create_with_member(&ctx, "Alice Faves", &media).expect("seed collection");
}

#[gpui_kit::test]
fn boot_lock_busy_blocks_state_writes_and_surfaces_boot_error(cx: &mut TestAppContext) {
    let (harness, held) = open_shell_with_held_state_lock(cx);
    let state_root = harness.state_root().to_path_buf();
    let playr_dir = state_root.join("playr");
    let settings_path = playr_dir.join("vistora-settings.json");
    let before_settings = std::fs::read_to_string(&settings_path).expect("seeded settings");
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            view.profiles_ctl.boot_blocked(),
            "lock busy is boot-blocked"
        );
        assert!(
            view.profiles_ctl.writes_blocked(),
            "lock busy blocks writes"
        );
        assert!(
            view.profile_ctx().is_none(),
            "lock busy exposes no profile context"
        );
        assert_eq!(
            view.queued_persist_count(),
            0,
            "lock busy schedules no background state writes"
        );
        let message = view.status_text().expect("boot error status shown");
        assert!(
            message.contains("already using this state directory"),
            "boot error explains the lock: {message}"
        );
    });
    cx.update_window(harness.handle.into(), |_, _window, cx| {
        harness.view.update(cx, |view, cx| {
            view.toggle_watchlist_direct("blocked-movie", cx);
            view.rate_media_direct("blocked-movie", true, cx);
            view.save_settings_direct(cx);
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(
            harness.view.read(cx).queued_persist_count(),
            0,
            "blocked boot schedules no background writes"
        );
    });
    assert_eq!(
        std::fs::read_to_string(&settings_path).expect("settings unchanged"),
        before_settings,
        "boot-blocked view must leave state files untouched"
    );
    let mut names: Vec<String> = std::fs::read_dir(&playr_dir)
        .expect("read dir")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        vec![
            "playr-state.lock".to_string(),
            "vistora-settings.json".to_string(),
        ],
        "no library index or quarantine files written while lock is busy"
    );
    let probe = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(playr_dir.join("playr-state.lock"))
        .expect("open lock file");
    assert!(
        probe.try_lock().is_err(),
        "the other process still holds the state lock"
    );
    drop(held);
}

#[gpui_kit::test]
fn pin_unlock_loads_profile_state_off_thread_then_unlocks(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, seed_locked_alice);
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            view.profiles_ctl.pin_locked(),
            "protected boot stays locked"
        );
        assert_eq!(view.settings_ctl.settings.player, "vlc");
        assert_eq!(
            view.watchlist_ctl.watchlist,
            Vec::new(),
            "gated watchlist loads nothing before unlock"
        );
        assert_eq!(
            view.collections_ctl.collections,
            Vec::new(),
            "gated collections load nothing before unlock"
        );
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let input = view.profiles_ctl.pin_gate_input.clone();
            set_field(&input, "2468", window, cx);
            view.submit_pin_gate(window, cx);
        });
    })
    .expect("update_window failed");
    assert!(
        cx.dispatcher.tick(false),
        "the PIN submit foreground task should start verification"
    );
    while cx.dispatcher.tick(true) {}
    assert!(
        cx.dispatcher.tick(false),
        "the verification continuation should be polled"
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            view.profiles_ctl.pin_locked(),
            "the gate must stay up until the off-thread unlock load completes"
        );
        assert_eq!(
            view.settings_ctl.settings.player, "vlc",
            "unlock settings must not load synchronously on the UI path"
        );
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            !view.profiles_ctl.pin_locked(),
            "correct PIN unlock completion clears the gate"
        );
        assert_eq!(
            view.settings_ctl.settings.player, "alice-player-sentinel",
            "unlock applies the profile's real settings"
        );
        assert_eq!(view.search_ctl.recent, ["alice-query".to_string()]);
        assert_eq!(
            view.palette_ctl.recent_commands,
            ["alice-command".to_string()]
        );
        assert!(
            view.watchlist_ctl
                .watchlist
                .iter()
                .any(|item| item.id == "alice-movie")
        );
        assert!(
            view.collections_ctl
                .ratings
                .iter()
                .any(|item| item.id == "alice-movie")
        );
        assert!(
            view.collections_ctl
                .collections
                .iter()
                .any(|collection| collection.name == "Alice Faves")
        );
    });
    assert!(
        harness
            .state_root()
            .join("playr")
            .join("profiles")
            .join("alice")
            .join("vistora-settings.json")
            .exists(),
        "seeded profile settings file remains on disk"
    );
}
