use std::path::Path;

use gpui_kit::test::{ElementSnapshot, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AppContext as _, ElementId, TestAppContext, Window};

use super::super::pages::settings::ProfileAction;
use super::super::services::profile::settings_service;
use super::super::services::profile_service::{self, Avatar, PinStatus, PinVerify};
use super::test_support::{
    ShellHarness, click_revealed, open_shell, open_shell_with, open_shell_with_held_state_lock,
    reveal_element, set_field,
};

fn write_corrupt_pin_metadata(root: &Path, slug: &str, display_name: &str) {
    let path = root
        .join("playr")
        .join("profiles")
        .join(slug)
        .join("profile.json");
    std::fs::write(
        path,
        format!(
            r#"{{"display_name":"{display_name}","avatar":"orbit","created_at":1,"pin_phc":42}}"#
        ),
    )
    .expect("write corrupt profile metadata");
}

fn seed_corrupt_active_alice(root: &Path) {
    profile_service::create(Some(root), "alice", "Alice", Avatar::Orbit).expect("seed alice");
    profile_service::set_default(Some(root), "alice").expect("select alice");
    write_corrupt_pin_metadata(root, "alice", "Alice");
}

fn seed_corrupt_bob(root: &Path) {
    profile_service::create(Some(root), "bob", "Bob", Avatar::Orbit).expect("seed bob");
    write_corrupt_pin_metadata(root, "bob", "Bob");
}

fn seed_pin_bob(root: &Path) {
    profile_service::create(Some(root), "bob", "Bob", Avatar::Orbit).expect("seed bob");
    profile_service::set_pin(Some(root), "bob", "2468").expect("protect bob with PIN");
}

fn click_settings_tab(window: &mut Window, cx: &mut gpui_kit::App, label: &str) {
    window.render_frame(cx);
    let snapshot = window.find_by_label(label);
    let id = snapshot
        .path()
        .last()
        .cloned()
        .expect("settings tab snapshot path is nonempty");
    window.click(id, cx);
    window.render_frame(cx);
}

fn open_settings_and_pin_panel(harness: &ShellHarness, cx: &mut TestAppContext, target_slug: &str) {
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("header-profile-menu", cx);
        window.render_frame(cx);
        window.click("profile-menu-settings", cx);
        click_settings_tab(window, cx, "Profiles");
        click_revealed(window, cx, &format!("profile-pin-{target_slug}"));
    })
    .expect("open settings PIN panel");
}

fn set_pin_inputs(
    harness: &ShellHarness,
    window: &mut Window,
    cx: &mut gpui_kit::App,
    new_pin: &str,
    confirm: &str,
) {
    harness.view.update(cx, |view, cx| {
        let new_input = view.profiles_ctl.profile_pin_new.clone();
        let confirm_input = view.profiles_ctl.profile_pin_confirm.clone();
        set_field(&new_input, new_pin, window, cx);
        set_field(&confirm_input, confirm, window, cx);
    });
}

fn assert_pin_inputs(harness: &ShellHarness, cx: &gpui_kit::App, expected: (&str, &str, &str)) {
    let view = harness.view.read(cx);
    assert_eq!(
        view.profiles_ctl
            .profile_pin_current
            .read(cx)
            .value()
            .trim(),
        expected.0,
        "current PIN input value"
    );
    assert_eq!(
        view.profiles_ctl.profile_pin_new.read(cx).value().trim(),
        expected.1,
        "new PIN input value"
    );
    assert_eq!(
        view.profiles_ctl
            .profile_pin_confirm
            .read(cx)
            .value()
            .trim(),
        expected.2,
        "confirm PIN input value"
    );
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
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            view.profiles_ctl.pin_panel_busy,
            "create claims the busy guard before spawning"
        );
        assert_eq!(
            view.profiles_ctl.profile_message, None,
            "create success message is set only on completion"
        );
        assert_eq!(
            view.profiles_ctl.profile_new_slug.read(cx).value().trim(),
            "bob",
            "slug input is cleared only on completion"
        );
        assert_eq!(
            view.profiles_ctl.profile_new_name.read(cx).value().trim(),
            "Bob",
            "name input is cleared only on completion"
        );
        assert!(
            view.profiles_ctl
                .profiles
                .iter()
                .all(|profile| profile.slug != "bob"),
            "profile list refreshes only on completion"
        );
    });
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
        assert!(
            view.profiles_ctl
                .profile_new_name
                .read(cx)
                .value()
                .is_empty(),
            "successful create clears the name input"
        );
        assert!(
            !view.profiles_ctl.pin_panel_busy,
            "create completion releases the busy guard"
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
    cx.update(|cx| {
        assert!(
            harness.view.read(cx).profiles_ctl.pin_panel_busy,
            "in-flight create keeps the busy guard"
        );
    });
    let (foreground, _) = cx.dispatcher.scheduler().pending_task_counts();
    assert_eq!(
        foreground, 1,
        "the ignored duplicate submit must not spawn a second task"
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
            view.profiles_ctl.profile_message = Some("stale".to_string());
            view.handle_profile_action(ProfileAction::CycleAvatar("bob".to_string()), window, cx);
            view.handle_profile_action(ProfileAction::CycleAvatar("bob".to_string()), window, cx);
            assert!(
                view.profiles_ctl.pin_panel_busy,
                "avatar cycle claims the busy guard before spawning"
            );
            assert_eq!(
                view.profiles_ctl.profile_message.as_deref(),
                Some("stale"),
                "avatar completion resets the message only off-thread"
            );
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
        assert_eq!(
            view.profiles_ctl.profile_message, None,
            "successful avatar cycle resets a stale message"
        );
        assert!(
            !view.profiles_ctl.pin_panel_busy,
            "avatar completion releases the busy guard"
        );
    });
}

#[gpui_kit::test]
fn profile_rename_runs_off_thread_and_applies_result(cx: &mut TestAppContext) {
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
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            view.profiles_ctl.pin_panel_busy,
            "rename claims the busy guard before spawning"
        );
        assert_eq!(
            view.profiles_ctl.profile_rename_target.as_deref(),
            Some("bob"),
            "rename keeps the target pending while in flight"
        );
        assert_eq!(
            view.profiles_ctl
                .profile_rename_input
                .read(cx)
                .value()
                .trim(),
            "Robert",
            "rename input is cleared only on completion"
        );
        assert_eq!(
            view.profiles_ctl.profile_message, None,
            "rename message is set only on completion"
        );
        assert!(
            view.profiles_ctl
                .profiles
                .iter()
                .any(|profile| profile.slug == "bob" && profile.label() == "Bob"),
            "profile list refresh waits for completion"
        );
    });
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
        assert!(
            view.profiles_ctl
                .profile_rename_input
                .read(cx)
                .value()
                .is_empty(),
            "successful rename clears the rename input"
        );
        assert!(
            !view.profiles_ctl.pin_panel_busy,
            "rename completion releases the busy guard"
        );
    });
}

#[gpui_kit::test]
fn profile_delete_runs_off_thread_and_applies_result(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, |root| {
        profile_service::create(Some(root), "bob", "Bob", Avatar::Orbit).expect("seed bob");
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
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            view.profiles_ctl.pin_panel_busy,
            "delete claims the busy guard before spawning"
        );
        assert_eq!(
            view.profiles_ctl.profile_delete_target.as_deref(),
            Some("bob"),
            "delete keeps the target pending while in flight"
        );
        assert_eq!(
            view.profiles_ctl
                .profile_delete_input
                .read(cx)
                .value()
                .trim(),
            "bob",
            "delete input is cleared only on completion"
        );
        assert!(
            view.profiles_ctl
                .profiles
                .iter()
                .any(|profile| profile.slug == "bob"),
            "profile list refresh waits for completion"
        );
    });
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
        assert!(
            !view.profiles_ctl.pin_panel_busy,
            "delete completion releases the busy guard"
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
        let view = harness.view.read(cx);
        assert_eq!(
            view.profiles_ctl.profile_message, None,
            "profile errors surface only after the background completion"
        );
        assert!(
            view.profiles_ctl.pin_panel_busy,
            "failed-path create claims the busy guard first"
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
        assert_eq!(
            view.profiles_ctl.profile_new_slug.read(cx).value().trim(),
            "bob",
            "failed create keeps the slug input for retry"
        );
        assert_eq!(
            view.profiles_ctl.profile_new_name.read(cx).value().trim(),
            "Duplicate",
            "failed create keeps the name input for retry"
        );
        assert!(
            !view.profiles_ctl.pin_panel_busy,
            "failed create releases the busy guard for the retry"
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

#[gpui_kit::test]
fn profile_actions_are_refused_while_pin_locked(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, seed_locked_alice);
    let state_root = harness.state_root().to_path_buf();
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let slug = view.profiles_ctl.profile_new_slug.clone();
            let name = view.profiles_ctl.profile_new_name.clone();
            set_field(&slug, "bob", window, cx);
            set_field(&name, "Bob", window, cx);
            view.handle_profile_action(ProfileAction::Create, window, cx);
            view.handle_profile_action(ProfileAction::BeginRename("alice".to_string()), window, cx);
            view.handle_profile_action(ProfileAction::BeginDelete("alice".to_string()), window, cx);
            view.handle_profile_action(ProfileAction::CycleAvatar("alice".to_string()), window, cx);
            view.handle_profile_action(ProfileAction::BeginPin("alice".to_string()), window, cx);
            assert_eq!(
                view.profiles_ctl.profile_message.as_deref(),
                Some("Unlock the profile PIN first"),
                "locked profile actions report the unlock-first guard"
            );
            assert!(
                !view.profiles_ctl.pin_panel_busy,
                "locked profile actions never claim the busy guard"
            );
            assert_eq!(view.profiles_ctl.profile_rename_target, None);
            assert_eq!(view.profiles_ctl.profile_delete_target, None);
            assert_eq!(view.profiles_ctl.profile_pin_target, None);
            assert_eq!(
                view.profiles_ctl.profile_new_slug.read(cx).value().trim(),
                "bob",
                "locked profile actions leave inputs untouched"
            );
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();
    assert!(
        !harness.profile_dir("bob").exists(),
        "locked create writes nothing"
    );
    let alice = profile_service::load(Some(&state_root), "alice").expect("alice");
    assert_eq!(
        alice.avatar,
        Avatar::Orbit,
        "locked avatar cycle writes nothing"
    );
    assert_eq!(
        profile_service::verify_pin(Some(&state_root), "alice", "2468").expect("verify alice PIN"),
        PinVerify::Correct,
        "locked PIN action leaves the stored PIN unchanged"
    );
}

#[gpui_kit::test]
fn profile_rename_target_change_skips_ui_completion_but_refreshes_list(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, |root| {
        profile_service::create(Some(root), "alice", "Alice", Avatar::Orbit).expect("seed alice");
        profile_service::create(Some(root), "bob", "Bob", Avatar::Orbit).expect("seed bob");
    });
    let state_root = harness.state_root().to_path_buf();
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_profile_action(ProfileAction::BeginRename("bob".to_string()), window, cx);
            let rename = view.profiles_ctl.profile_rename_input.clone();
            set_field(&rename, "Robert", window, cx);
            view.handle_profile_action(ProfileAction::ApplyRename, window, cx);
            view.profiles_ctl.profile_rename_target = Some("alice".to_string());
            view.profiles_ctl.profile_message = Some("kept".to_string());
            assert!(
                view.profiles_ctl.pin_panel_busy,
                "rename is still in flight"
            );
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();
    assert_eq!(
        profile_service::load(Some(&state_root), "bob")
            .expect("renamed bob")
            .display_name,
        "Robert",
        "service completes the rename for the original target"
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert_eq!(
            view.profiles_ctl.profile_rename_target.as_deref(),
            Some("alice"),
            "changed target skips rename completion and stays pending"
        );
        assert_eq!(
            view.profiles_ctl.profile_message.as_deref(),
            Some("kept"),
            "changed target skips the rename completion message"
        );
        assert_eq!(
            view.profiles_ctl
                .profile_rename_input
                .read(cx)
                .value()
                .trim(),
            "Robert",
            "changed target keeps the rename input"
        );
        assert!(
            view.profiles_ctl
                .profiles
                .iter()
                .any(|profile| profile.slug == "bob" && profile.label() == "Robert"),
            "successful result still refreshes the profile list"
        );
        assert!(!view.profiles_ctl.pin_panel_busy);
    });
}

#[gpui_kit::test]
fn profile_delete_target_change_skips_ui_completion_but_refreshes_list(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, |root| {
        profile_service::create(Some(root), "alice", "Alice", Avatar::Orbit).expect("seed alice");
        profile_service::create(Some(root), "bob", "Bob", Avatar::Orbit).expect("seed bob");
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_profile_action(ProfileAction::BeginDelete("bob".to_string()), window, cx);
            let delete = view.profiles_ctl.profile_delete_input.clone();
            set_field(&delete, "bob", window, cx);
            view.handle_profile_action(ProfileAction::ConfirmDelete, window, cx);
            view.profiles_ctl.profile_delete_target = Some("alice".to_string());
            view.profiles_ctl.profile_message = Some("kept".to_string());
            assert!(
                view.profiles_ctl.pin_panel_busy,
                "delete is still in flight"
            );
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();
    assert!(
        !harness.profile_dir("bob").exists(),
        "service completes the delete for the original target"
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert_eq!(
            view.profiles_ctl.profile_delete_target.as_deref(),
            Some("alice"),
            "changed target skips delete completion and stays pending"
        );
        assert_eq!(
            view.profiles_ctl.profile_message.as_deref(),
            Some("kept"),
            "changed target skips the delete completion message"
        );
        assert_eq!(
            view.profiles_ctl
                .profile_delete_input
                .read(cx)
                .value()
                .trim(),
            "bob",
            "changed target keeps the delete input"
        );
        assert!(
            view.profiles_ctl
                .profiles
                .iter()
                .any(|profile| profile.slug == "alice")
        );
        assert!(
            view.profiles_ctl
                .profiles
                .iter()
                .all(|profile| profile.slug != "bob"),
            "successful result still refreshes the profile list"
        );
        assert!(!view.profiles_ctl.pin_panel_busy);
    });
}

#[gpui_kit::test]
fn profile_rename_failure_keeps_target_and_input_without_refreshing_list(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, |root| {
        profile_service::create(Some(root), "bob", "Bob", Avatar::Orbit).expect("seed bob");
    });
    std::fs::remove_dir_all(harness.profile_dir("bob")).expect("remove seeded profile");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_profile_action(ProfileAction::BeginRename("bob".to_string()), window, cx);
            let rename = view.profiles_ctl.profile_rename_input.clone();
            set_field(&rename, "Robert", window, cx);
            view.handle_profile_action(ProfileAction::ApplyRename, window, cx);
            assert!(
                view.profiles_ctl.pin_panel_busy,
                "failing rename still claims the busy guard"
            );
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        let message = view
            .profiles_ctl
            .profile_message
            .as_deref()
            .expect("rename failure message");
        assert!(
            message.contains("does not exist"),
            "rename failure reports the service error: {message}"
        );
        assert_eq!(
            view.profiles_ctl.profile_rename_target.as_deref(),
            Some("bob"),
            "failed rename keeps the target pending for retry"
        );
        assert_eq!(
            view.profiles_ctl
                .profile_rename_input
                .read(cx)
                .value()
                .trim(),
            "Robert",
            "failed rename keeps the input for retry"
        );
        assert!(
            view.profiles_ctl
                .profiles
                .iter()
                .any(|profile| profile.slug == "bob"),
            "failed rename does not refresh the list"
        );
        assert!(!view.profiles_ctl.pin_panel_busy);
    });
}

#[gpui_kit::test]
fn profile_delete_failure_keeps_target_and_input_without_refreshing_list(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, |root| {
        profile_service::create(Some(root), "bob", "Bob", Avatar::Orbit).expect("seed bob");
    });
    std::fs::remove_dir_all(harness.profile_dir("bob")).expect("remove seeded profile");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_profile_action(ProfileAction::BeginDelete("bob".to_string()), window, cx);
            let delete = view.profiles_ctl.profile_delete_input.clone();
            set_field(&delete, "bob", window, cx);
            view.handle_profile_action(ProfileAction::ConfirmDelete, window, cx);
            assert!(
                view.profiles_ctl.pin_panel_busy,
                "failing delete still claims the busy guard"
            );
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        let message = view
            .profiles_ctl
            .profile_message
            .as_deref()
            .expect("delete failure message");
        assert!(
            message.contains("does not exist"),
            "delete failure reports the service error: {message}"
        );
        assert_eq!(
            view.profiles_ctl.profile_delete_target.as_deref(),
            Some("bob"),
            "failed delete keeps the target pending for retry"
        );
        assert_eq!(
            view.profiles_ctl
                .profile_delete_input
                .read(cx)
                .value()
                .trim(),
            "bob",
            "failed delete keeps the input for retry"
        );
        assert!(
            view.profiles_ctl
                .profiles
                .iter()
                .any(|profile| profile.slug == "bob"),
            "failed delete does not refresh the list"
        );
        assert!(!view.profiles_ctl.pin_panel_busy);
    });
}

#[gpui_kit::test]
fn profile_avatar_failure_reports_error_and_keeps_list(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, |root| {
        profile_service::create(Some(root), "bob", "Bob", Avatar::Orbit).expect("seed bob");
    });
    std::fs::remove_dir_all(harness.profile_dir("bob")).expect("remove seeded profile");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.profiles_ctl.profile_message = Some("stale".to_string());
            view.handle_profile_action(ProfileAction::CycleAvatar("bob".to_string()), window, cx);
            assert!(
                view.profiles_ctl.pin_panel_busy,
                "failing avatar cycle still claims the busy guard"
            );
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        let message = view
            .profiles_ctl
            .profile_message
            .as_deref()
            .expect("avatar failure message");
        assert!(
            message.contains("does not exist"),
            "avatar failure replaces the stale message with the service error: {message}"
        );
        let bob = view
            .profiles_ctl
            .profiles
            .iter()
            .find(|profile| profile.slug == "bob")
            .expect("stale list keeps bob");
        assert_eq!(
            bob.avatar,
            Avatar::Orbit,
            "failed avatar cycle does not refresh the list"
        );
        assert!(!view.profiles_ctl.pin_panel_busy);
    });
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
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.toggle_watchlist_direct("blocked-movie", cx);
            view.rate_media_direct("blocked-movie", true, cx);
            view.save_settings_direct(cx);
            let slug = view.profiles_ctl.profile_new_slug.clone();
            let name = view.profiles_ctl.profile_new_name.clone();
            set_field(&slug, "bob", window, cx);
            set_field(&name, "Bob", window, cx);
            view.handle_profile_action(ProfileAction::Create, window, cx);
            assert!(
                !view.profiles_ctl.pin_panel_busy,
                "boot-blocked profile create never claims the busy guard"
            );
            assert_eq!(
                view.profiles_ctl.profile_new_slug.read(cx).value().trim(),
                "bob",
                "boot-blocked profile create leaves inputs untouched"
            );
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
    assert!(
        !harness.profile_dir("bob").exists(),
        "boot-blocked profile create writes no profile directory"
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

#[gpui_kit::test]
fn corrupt_boot_gate_switches_to_another_profile_without_touching_corrupt_metadata(
    cx: &mut TestAppContext,
) {
    let harness = open_shell_with(cx, seed_corrupt_active_alice);
    let root = harness.state_root().to_path_buf();
    let metadata_path = harness.profile_dir("alice").join("profile.json");
    let corrupt_before = std::fs::read(&metadata_path).expect("seeded corrupt metadata");

    cx.update(|cx| {
        let view = harness.view.read(cx);
        let gate = view
            .profiles_ctl
            .pin_gate
            .as_ref()
            .expect("corrupt active profile must gate boot");
        assert!(gate.corrupt, "boot gate is corrupt");
        assert_eq!(gate.slug, "alice");
    });

    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let default_switch = ElementId::from("pin-gate-switch-default");
        let snapshots = window.find_all(default_switch);
        assert!(
            !snapshots.is_empty(),
            "corrupt boot gate must offer a switch to the default profile; rendered ids: {:?}",
            window
                .elements()
                .into_iter()
                .filter_map(|element| element.path().last().cloned())
                .collect::<Vec<_>>()
        );
        assert!(
            snapshots.iter().any(ElementSnapshot::visible),
            "default profile switch control must be visible"
        );
        assert!(
            snapshots.iter().any(|snapshot| snapshot
                .label()
                .is_some_and(|label| label.contains("Default"))),
            "switch button label must name the default profile: {:?}",
            snapshots
                .iter()
                .map(ElementSnapshot::label)
                .collect::<Vec<_>>()
        );
        assert!(
            window
                .find_all(ElementId::from("pin-gate-switch-alice"))
                .is_empty(),
            "the gated corrupt profile must not be offered as a switch target"
        );
        window.click("pin-gate-switch-default", cx);
    })
    .expect("update_window failed");

    cx.update(|cx| {
        assert!(
            harness.view.read(cx).profiles_ctl.pin_panel_busy,
            "switch click claims the busy guard before background persistence"
        );
    });
    cx.run_until_parked();

    let boot = settings_service::load_for_boot(Some(&root)).expect("boot after switch");
    assert_eq!(
        boot.profile, "",
        "switching to Default persists the default profile through set_default"
    );
    assert_eq!(
        std::fs::read(&metadata_path).expect("corrupt metadata still readable"),
        corrupt_before,
        "switching profiles must not modify the corrupt profile's metadata"
    );
    assert_eq!(
        profile_service::load(Some(&root), "alice")
            .expect("reload corrupt profile")
            .pin_status,
        PinStatus::Corrupt,
        "corrupt profile metadata must stay corrupt on a fresh reload"
    );
    cx.update(|cx| {
        assert!(
            !harness.view.read(cx).profiles_ctl.pin_panel_busy,
            "switch completion releases the busy guard in the test platform"
        );
        let gate = harness
            .view
            .read(cx)
            .profiles_ctl
            .pin_gate
            .as_ref()
            .expect("gate remains until restart");
        assert!(
            gate.corrupt,
            "switching never unlocks the corrupt profile in-place"
        );
    });
}

#[gpui_kit::test]
fn corrupt_boot_gate_switch_failure_is_shown_on_the_gate(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, |root| {
        profile_service::create(Some(root), "bob", "Bob", Avatar::Orbit).expect("seed bob");
        profile_service::create(Some(root), "alice", "Alice", Avatar::Orbit).expect("seed alice");
        profile_service::set_default(Some(root), "alice").expect("select alice");
        write_corrupt_pin_metadata(root, "alice", "Alice");
    });
    let root = harness.state_root().to_path_buf();
    let metadata_path = harness.profile_dir("alice").join("profile.json");
    let corrupt_before = std::fs::read(&metadata_path).expect("seeded corrupt metadata");
    std::fs::remove_dir_all(harness.profile_dir("bob")).expect("remove bob after boot list load");

    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let bob_switch = ElementId::from("pin-gate-switch-bob");
        assert!(
            !window.find_all(bob_switch).is_empty(),
            "corrupt boot gate lists the other profile even before switch validation"
        );
        window.click("pin-gate-switch-bob", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();

    assert_eq!(
        settings_service::load_for_boot(Some(&root))
            .expect("boot settings after failed switch")
            .profile,
        "alice",
        "failed switch keeps the corrupt active profile"
    );
    assert_eq!(
        std::fs::read(&metadata_path).expect("corrupt metadata still readable"),
        corrupt_before,
        "failed switch leaves corrupt metadata untouched"
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        let gate = view
            .profiles_ctl
            .pin_gate
            .as_ref()
            .expect("corrupt boot gate stays up after failed switch");
        assert!(gate.corrupt);
        let message = gate
            .message
            .as_deref()
            .expect("failed switch must show a visible gate error");
        assert!(
            message.contains("switch") && message.contains("bob"),
            "gate error explains why the switch failed: {message}"
        );
    });
}

#[gpui_kit::test]
fn protected_boot_gate_still_shows_no_profile_switches(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, seed_locked_alice);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            !window
                .find_all(ElementId::from("pin-gate-input"))
                .is_empty(),
            "protected gate keeps the PIN entry field"
        );
        assert!(
            window
                .find_all(ElementId::from("pin-gate-switch-default"))
                .is_empty(),
            "protected gate must not offer profile switching"
        );
    })
    .expect("update_window failed");
}

#[gpui_kit::test]
#[expect(
    clippy::too_many_lines,
    reason = "one end-to-end test covers validation, arming, cancel, confirm mismatch, and confirmed reset"
)]
fn corrupt_profile_pin_reset_requires_confirmation_and_validates_inputs(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, seed_corrupt_bob);
    let root = harness.state_root().to_path_buf();
    let metadata_path = harness.profile_dir("bob").join("profile.json");
    let corrupt_before = std::fs::read(&metadata_path).expect("seeded corrupt metadata");

    open_settings_and_pin_panel(&harness, cx, "bob");

    cx.update_window(harness.handle.into(), |_, window, cx| {
        set_pin_inputs(&harness, window, cx, "12", "12");
        click_revealed(window, cx, "profile-pin-apply");
    })
    .expect("update_window failed");
    cx.run_until_parked();
    assert_eq!(
        std::fs::read(&metadata_path).expect("metadata"),
        corrupt_before,
        "invalid PIN reset must not rewrite corrupt metadata"
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            view.profiles_ctl
                .profile_message
                .as_deref()
                .is_some_and(|message| message.contains("at least 4")),
            "short PIN shows the policy validation error: {:?}",
            view.profiles_ctl.profile_message
        );
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .find_all(ElementId::from("profile-pin-reset-confirm"))
                .is_empty(),
            "invalid PIN must not arm reset confirmation"
        );
    })
    .expect("update_window failed");

    cx.update_window(harness.handle.into(), |_, window, cx| {
        set_pin_inputs(&harness, window, cx, "1357", "2468");
        click_revealed(window, cx, "profile-pin-apply");
    })
    .expect("update_window failed");
    cx.run_until_parked();
    assert_eq!(
        std::fs::read(&metadata_path).expect("metadata"),
        corrupt_before,
        "mismatched PIN reset must not rewrite corrupt metadata"
    );
    cx.update(|cx| {
        assert_eq!(
            harness
                .view
                .read(cx)
                .profiles_ctl
                .profile_message
                .as_deref(),
            Some("PINs do not match"),
            "mismatched inputs show the existing mismatch error"
        );
    });

    cx.update_window(harness.handle.into(), |_, window, cx| {
        set_pin_inputs(&harness, window, cx, "1357", "1357");
        click_revealed(window, cx, "profile-pin-apply");
    })
    .expect("update_window failed");
    cx.run_until_parked();
    assert_eq!(
        std::fs::read(&metadata_path).expect("metadata"),
        corrupt_before,
        "arming reset confirmation must not rewrite corrupt metadata"
    );
    cx.update_window(harness.handle.into(), |_, window, cx| {
        reveal_element(window, cx, &ElementId::from("profile-pin-reset-confirm"));
        assert_eq!(
            harness.view.read(cx).profiles_ctl.profile_message,
            None,
            "valid reset arming clears stale errors"
        );
        assert!(
            !window
                .find_all(ElementId::from("profile-pin-reset-confirm"))
                .is_empty(),
            "first Reset PIN action renders the explicit confirmation buttons"
        );
        assert!(
            !window
                .find_all(ElementId::from("profile-pin-reset-cancel"))
                .is_empty(),
            "confirmation step offers cancel"
        );
    })
    .expect("update_window failed");

    cx.update_window(harness.handle.into(), |_, window, cx| {
        click_revealed(window, cx, "profile-pin-reset-cancel");
        window.render_frame(cx);
        assert!(
            window
                .find_all(ElementId::from("profile-pin-reset-confirm"))
                .is_empty(),
            "cancel clears the confirmation step"
        );
    })
    .expect("update_window failed");
    assert_eq!(
        std::fs::read(&metadata_path).expect("metadata"),
        corrupt_before,
        "cancelled reset leaves corrupt metadata untouched"
    );

    cx.update_window(harness.handle.into(), |_, window, cx| {
        click_revealed(window, cx, "profile-pin-apply");
        reveal_element(window, cx, &ElementId::from("profile-pin-reset-confirm"));
        set_pin_inputs(&harness, window, cx, "1357", "0000");
        click_revealed(window, cx, "profile-pin-reset-confirm");
    })
    .expect("update_window failed");
    cx.run_until_parked();
    assert_eq!(
        std::fs::read(&metadata_path).expect("metadata"),
        corrupt_before,
        "confirm with mismatched inputs must not rewrite corrupt metadata"
    );
    cx.update(|cx| {
        assert_eq!(
            harness
                .view
                .read(cx)
                .profiles_ctl
                .profile_message
                .as_deref(),
            Some("PINs do not match"),
            "confirm reports mismatched inputs without resetting"
        );
    });

    cx.update_window(harness.handle.into(), |_, window, cx| {
        set_pin_inputs(&harness, window, cx, "1357", "1357");
        click_revealed(window, cx, "profile-pin-reset-confirm");
    })
    .expect("update_window failed");
    cx.update(|cx| {
        assert!(
            harness.view.read(cx).profiles_ctl.pin_panel_busy,
            "confirm claims the existing busy guard before background set_pin"
        );
    });
    cx.run_until_parked();

    let metadata_after = std::fs::read_to_string(&metadata_path).expect("metadata after reset");
    assert_ne!(
        metadata_after.as_bytes(),
        corrupt_before.as_slice(),
        "confirmed reset replaces the damaged PIN data"
    );
    assert!(
        metadata_after.contains("$argon2id$"),
        "confirmed reset stores an Argon2id hash: {metadata_after}"
    );
    assert!(
        !metadata_after.contains("1357") && !metadata_after.contains("2468"),
        "confirmed reset never stores the plaintext PIN: {metadata_after}"
    );
    assert_eq!(
        profile_service::load(Some(&root), "bob")
            .expect("reload bob")
            .pin_status,
        PinStatus::Protected,
        "confirmed reset makes the profile PIN-protected"
    );
    assert_eq!(
        profile_service::verify_pin(Some(&root), "bob", "1357").expect("verify reset PIN"),
        PinVerify::Correct,
        "confirmed reset unlocks the profile with the new PIN"
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert_eq!(
            view.profiles_ctl.profile_pin_target, None,
            "successful reset closes the PIN panel"
        );
        assert_eq!(
            view.profiles_ctl.profile_message.as_deref(),
            Some("PIN updated for Bob")
        );
        assert!(
            view.profiles_ctl
                .profile_pin_current
                .read(cx)
                .value()
                .is_empty(),
            "successful reset clears the current PIN input"
        );
        assert!(
            view.profiles_ctl
                .profile_pin_new
                .read(cx)
                .value()
                .is_empty(),
            "successful reset clears the new PIN input"
        );
        assert!(
            view.profiles_ctl
                .profile_pin_confirm
                .read(cx)
                .value()
                .is_empty(),
            "successful reset clears the confirm PIN input"
        );
        assert!(
            !view.profiles_ctl.pin_panel_busy,
            "successful reset releases the busy guard"
        );
        let listed = view
            .profiles_ctl
            .profiles
            .iter()
            .find(|profile| profile.slug == "bob")
            .expect("bob listed after reset");
        assert_eq!(
            listed.pin_status,
            PinStatus::Protected,
            "successful reset refreshes the profile list"
        );
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .find_all(ElementId::from("profile-pin-reset-confirm"))
                .is_empty(),
            "successful reset clears the confirmation state"
        );
    })
    .expect("update_window failed");
}

#[gpui_kit::test]
fn pin_panel_set_pin_success_clears_inputs_refreshes_status_and_never_stores_plaintext(
    cx: &mut TestAppContext,
) {
    let harness = open_shell_with(cx, |root| {
        profile_service::create(Some(root), "bob", "Bob", Avatar::Orbit).expect("seed bob");
    });
    let root = harness.state_root().to_path_buf();
    open_settings_and_pin_panel(&harness, cx, "bob");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        set_pin_inputs(&harness, window, cx, "2468", "2468");
        click_revealed(window, cx, "profile-pin-apply");
        let view = harness.view.read(cx);
        assert!(
            view.profiles_ctl.pin_panel_busy,
            "PIN set claims the busy guard before spawning"
        );
        assert_eq!(
            view.profiles_ctl.profile_message, None,
            "PIN submit clears stale messages synchronously"
        );
        assert_eq!(
            view.profiles_ctl.profile_pin_target.as_deref(),
            Some("bob"),
            "target stays open while in flight"
        );
        assert_pin_inputs(&harness, cx, ("", "2468", "2468"));
        let listed = view
            .profiles_ctl
            .profiles
            .iter()
            .find(|profile| profile.slug == "bob")
            .expect("bob listed");
        assert_eq!(
            listed.pin_status,
            PinStatus::Unprotected,
            "profile status refreshes only on completion"
        );
    })
    .expect("update_window failed");
    assert_eq!(
        profile_service::load(Some(&root), "bob")
            .expect("bob")
            .pin_status,
        PinStatus::Unprotected,
        "PIN set must not write synchronously"
    );
    cx.run_until_parked();
    let metadata = std::fs::read_to_string(harness.profile_dir("bob").join("profile.json"))
        .expect("read profile metadata");
    assert!(
        metadata.contains("$argon2id$"),
        "set PIN stores an Argon2id hash: {metadata}"
    );
    assert!(
        !metadata.contains("2468"),
        "plaintext PIN never reaches disk: {metadata}"
    );
    assert_eq!(
        profile_service::verify_pin(Some(&root), "bob", "2468").expect("verify PIN"),
        PinVerify::Correct
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            !view.profiles_ctl.pin_panel_busy,
            "completion releases the busy guard"
        );
        assert_eq!(
            view.profiles_ctl.profile_pin_target, None,
            "successful set closes the PIN panel"
        );
        assert_eq!(
            view.profiles_ctl.profile_message.as_deref(),
            Some("PIN updated for Bob")
        );
        assert_pin_inputs(&harness, cx, ("", "", ""));
        let listed = view
            .profiles_ctl
            .profiles
            .iter()
            .find(|profile| profile.slug == "bob")
            .expect("bob listed");
        assert_eq!(
            listed.pin_status,
            PinStatus::Protected,
            "successful PIN set refreshes the profile list"
        );
    });
}

#[gpui_kit::test]
fn pin_panel_change_pin_success_rotates_hash_and_clears_inputs(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, seed_pin_bob);
    let root = harness.state_root().to_path_buf();
    let metadata_path = harness.profile_dir("bob").join("profile.json");
    let metadata_before = std::fs::read_to_string(&metadata_path).expect("read metadata");
    open_settings_and_pin_panel(&harness, cx, "bob");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let current = view.profiles_ctl.profile_pin_current.clone();
            set_field(&current, "2468", window, cx);
        });
        set_pin_inputs(&harness, window, cx, "1357", "1357");
        click_revealed(window, cx, "profile-pin-apply");
        let view = harness.view.read(cx);
        assert!(
            view.profiles_ctl.pin_panel_busy,
            "PIN change claims the busy guard before spawning"
        );
        assert_eq!(
            view.profiles_ctl.profile_message, None,
            "PIN change clears stale messages synchronously"
        );
        assert_eq!(
            view.profiles_ctl.profile_pin_target.as_deref(),
            Some("bob"),
            "target stays open while in flight"
        );
        assert_pin_inputs(&harness, cx, ("2468", "1357", "1357"));
    })
    .expect("update_window failed");
    assert_eq!(
        profile_service::verify_pin(Some(&root), "bob", "2468").expect("verify old PIN"),
        PinVerify::Correct,
        "PIN change must not write synchronously"
    );
    cx.run_until_parked();
    let metadata_after = std::fs::read_to_string(&metadata_path).expect("read metadata after");
    assert_ne!(
        metadata_after, metadata_before,
        "change rewrites metadata with a new hash"
    );
    assert!(
        metadata_after.contains("$argon2id$"),
        "changed PIN stores an Argon2id hash: {metadata_after}"
    );
    assert!(
        !metadata_after.contains("1357") && !metadata_after.contains("2468"),
        "changed PIN never stores plaintext: {metadata_after}"
    );
    assert_eq!(
        profile_service::verify_pin(Some(&root), "bob", "2468").expect("verify old PIN"),
        PinVerify::Incorrect,
        "old PIN stops working after change"
    );
    assert_eq!(
        profile_service::verify_pin(Some(&root), "bob", "1357").expect("verify new PIN"),
        PinVerify::Correct,
        "new PIN works after change"
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            !view.profiles_ctl.pin_panel_busy,
            "completion releases the busy guard"
        );
        assert_eq!(
            view.profiles_ctl.profile_pin_target, None,
            "successful change closes the PIN panel"
        );
        assert_eq!(
            view.profiles_ctl.profile_message.as_deref(),
            Some("PIN updated for Bob")
        );
        assert_pin_inputs(&harness, cx, ("", "", ""));
        let listed = view
            .profiles_ctl
            .profiles
            .iter()
            .find(|profile| profile.slug == "bob")
            .expect("bob listed");
        assert_eq!(
            listed.pin_status,
            PinStatus::Protected,
            "successful PIN change refreshes the profile list"
        );
    });
}

#[gpui_kit::test]
fn pin_panel_change_pin_failure_keeps_panel_open_and_does_not_leak_pin(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, seed_pin_bob);
    let root = harness.state_root().to_path_buf();
    let metadata_path = harness.profile_dir("bob").join("profile.json");
    let metadata_before = std::fs::read(&metadata_path).expect("read metadata");
    open_settings_and_pin_panel(&harness, cx, "bob");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let current = view.profiles_ctl.profile_pin_current.clone();
            set_field(&current, "0000", window, cx);
        });
        set_pin_inputs(&harness, window, cx, "1357", "1357");
        click_revealed(window, cx, "profile-pin-apply");
        let view = harness.view.read(cx);
        assert!(
            view.profiles_ctl.pin_panel_busy,
            "failing PIN change claims the busy guard first"
        );
        assert_eq!(
            view.profiles_ctl.profile_message, None,
            "PIN change clears stale messages before the result arrives"
        );
        assert_pin_inputs(&harness, cx, ("0000", "1357", "1357"));
    })
    .expect("update_window failed");
    cx.run_until_parked();
    assert_eq!(
        std::fs::read(&metadata_path).expect("metadata after failure"),
        metadata_before,
        "wrong current PIN leaves metadata byte-identical"
    );
    assert_eq!(
        profile_service::verify_pin(Some(&root), "bob", "2468").expect("verify old PIN"),
        PinVerify::Correct
    );
    assert_eq!(
        profile_service::verify_pin(Some(&root), "bob", "1357").expect("verify rejected PIN"),
        PinVerify::Incorrect
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            !view.profiles_ctl.pin_panel_busy,
            "failure releases the busy guard"
        );
        assert_eq!(
            view.profiles_ctl.profile_pin_target.as_deref(),
            Some("bob"),
            "failed change keeps the PIN panel open"
        );
        let message = view
            .profiles_ctl
            .profile_message
            .as_deref()
            .expect("change failure message");
        assert_eq!(
            message,
            profile_service::PIN_INCORRECT_MESSAGE,
            "wrong current PIN reports the generic refusal"
        );
        assert!(
            !message.contains("0000") && !message.contains("1357"),
            "error message never leaks typed PIN values: {message}"
        );
        assert_pin_inputs(&harness, cx, ("0000", "1357", "1357"));
        let listed = view
            .profiles_ctl
            .profiles
            .iter()
            .find(|profile| profile.slug == "bob")
            .expect("bob listed");
        assert_eq!(
            listed.pin_status,
            PinStatus::Protected,
            "profile list status stays protected"
        );
    });
}

#[gpui_kit::test]
fn pin_panel_success_refreshes_list_before_target_guard_and_skips_ui_when_target_changed(
    cx: &mut TestAppContext,
) {
    let harness = open_shell_with(cx, |root| {
        profile_service::create(Some(root), "bob", "Bob", Avatar::Orbit).expect("seed bob");
    });
    let root = harness.state_root().to_path_buf();
    open_settings_and_pin_panel(&harness, cx, "bob");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        set_pin_inputs(&harness, window, cx, "2468", "2468");
        click_revealed(window, cx, "profile-pin-apply");
        harness.view.update(cx, |view, _cx| {
            view.profiles_ctl.profile_pin_target = Some("alice".to_string());
            view.profiles_ctl.profile_message = Some("kept".to_string());
            assert!(
                view.profiles_ctl.pin_panel_busy,
                "PIN set is still in flight"
            );
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();
    assert_eq!(
        profile_service::verify_pin(Some(&root), "bob", "2468").expect("verify PIN"),
        PinVerify::Correct,
        "service completes the PIN set for the original target"
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            !view.profiles_ctl.pin_panel_busy,
            "completion releases the busy guard"
        );
        assert_eq!(
            view.profiles_ctl.profile_pin_target.as_deref(),
            Some("alice"),
            "target guard preserves the changed target"
        );
        assert_eq!(
            view.profiles_ctl.profile_message.as_deref(),
            Some("kept"),
            "target guard skips apply_pin_success and error mapping"
        );
        assert_pin_inputs(&harness, cx, ("", "2468", "2468"));
        let listed = view
            .profiles_ctl
            .profiles
            .iter()
            .find(|profile| profile.slug == "bob")
            .expect("bob listed");
        assert_eq!(
            listed.pin_status,
            PinStatus::Protected,
            "successful result refreshes the list before the target guard"
        );
    });
}

#[gpui_kit::test]
fn pin_panel_remove_pin_success_clears_secret_and_inputs(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, seed_pin_bob);
    let root = harness.state_root().to_path_buf();
    open_settings_and_pin_panel(&harness, cx, "bob");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let current = view.profiles_ctl.profile_pin_current.clone();
            set_field(&current, "2468", window, cx);
        });
        click_revealed(window, cx, "profile-pin-remove");
        let view = harness.view.read(cx);
        assert!(
            view.profiles_ctl.pin_panel_busy,
            "PIN remove claims the busy guard before spawning"
        );
        assert_eq!(
            view.profiles_ctl.profile_message, None,
            "PIN remove clears stale messages synchronously"
        );
        assert_eq!(
            view.profiles_ctl.profile_pin_target.as_deref(),
            Some("bob"),
            "target stays open while in flight"
        );
        assert_pin_inputs(&harness, cx, ("2468", "", ""));
    })
    .expect("update_window failed");
    assert_eq!(
        profile_service::load(Some(&root), "bob")
            .expect("bob")
            .pin_status,
        PinStatus::Protected,
        "PIN remove must not write synchronously"
    );
    cx.run_until_parked();
    let metadata = std::fs::read_to_string(harness.profile_dir("bob").join("profile.json"))
        .expect("read profile metadata");
    assert!(
        !metadata.contains("pin_phc"),
        "remove deletes the stored credential: {metadata}"
    );
    assert!(
        !metadata.contains("2468"),
        "remove never writes the plaintext PIN: {metadata}"
    );
    assert_eq!(
        profile_service::verify_pin(Some(&root), "bob", "2468").expect("verify removed PIN"),
        PinVerify::Unprotected,
        "removed PIN leaves the profile unprotected"
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            !view.profiles_ctl.pin_panel_busy,
            "completion releases the busy guard"
        );
        assert_eq!(
            view.profiles_ctl.profile_pin_target, None,
            "successful remove closes the PIN panel"
        );
        assert_eq!(
            view.profiles_ctl.profile_message.as_deref(),
            Some("PIN removed for Bob")
        );
        assert_pin_inputs(&harness, cx, ("", "", ""));
        let listed = view
            .profiles_ctl
            .profiles
            .iter()
            .find(|profile| profile.slug == "bob")
            .expect("bob listed");
        assert_eq!(
            listed.pin_status,
            PinStatus::Unprotected,
            "successful PIN remove refreshes the profile list"
        );
    });
}
