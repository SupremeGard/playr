use std::fs;

use gpui_kit::component::input::InputState;
use gpui_kit::{AppContext as _, Context, Entity, TestAppContext, Window};

use super::super::super::app::VistoraView;
use super::super::super::app_helpers::StatusKind;
use super::super::super::app_profiles::test_support::open_shell;
use super::super::super::components::collections::CollectionAction;
use super::super::super::services::{MediaKind, MediaRef};

fn set_field(
    input: &Entity<InputState>,
    value: &str,
    window: &mut Window,
    cx: &mut Context<VistoraView>,
) {
    input.update(cx, |state, cx| state.set_value(value, window, cx));
}

fn media(id: &str, title: &str) -> MediaRef {
    MediaRef {
        id: id.to_string(),
        title: title.to_string(),
        kind: MediaKind::Movie,
        play_target: Some(title.to_string()),
        ..MediaRef::default()
    }
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn collection_create_runs_off_thread_and_applies_loaded_list(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let collections_file = harness
        .state_root()
        .join("playr")
        .join("vistora-collections.json");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let input = view.collections_ctl.collection_new_name_input.clone();
            set_field(&input, "Favorites", window, cx);
            view.handle_collection_action(CollectionAction::Create, window, cx);
        });
    })
    .expect("update_window failed");
    assert!(
        !collections_file.exists(),
        "collection create must not write synchronously on the UI path"
    );
    cx.update(|cx| {
        assert!(
            harness.view.read(cx).collections_ctl.collections.is_empty(),
            "controller state updates only when the background result applies"
        );
    });
    cx.run_until_parked();
    let text = fs::read_to_string(&collections_file).expect("collections file written");
    let rows: Vec<serde_json::Value> = serde_json::from_str(&text).expect("collections JSON");
    assert_eq!(
        rows.len(),
        1,
        "one background create writes one collection: {text}"
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert_eq!(view.collections_ctl.collections.len(), 1);
        assert_eq!(view.collections_ctl.collections[0].name, "Favorites");
        assert!(
            view.collections_ctl
                .collection_new_name_input
                .read(cx)
                .value()
                .is_empty(),
            "successful create clears the name input"
        );
        assert_eq!(
            view.status.as_ref().map(|status| status.text.as_str()),
            Some("Created collection “Favorites”")
        );
    });
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn collection_create_double_submit_is_ignored_while_in_flight(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let collections_file = harness
        .state_root()
        .join("playr")
        .join("vistora-collections.json");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let input = view.collections_ctl.collection_new_name_input.clone();
            set_field(&input, "Once", window, cx);
            view.handle_collection_action(CollectionAction::Create, window, cx);
            view.handle_collection_action(CollectionAction::Create, window, cx);
        });
    })
    .expect("update_window failed");
    assert!(
        !collections_file.exists(),
        "rapid collection submits must not write synchronously"
    );
    cx.run_until_parked();
    let text = fs::read_to_string(&collections_file).expect("collections file written");
    let rows: Vec<serde_json::Value> = serde_json::from_str(&text).expect("collections JSON");
    assert_eq!(
        rows.len(),
        1,
        "the second rapid submit must be refused: {text}"
    );
    cx.update(|cx| {
        assert_eq!(harness.view.read(cx).collections_ctl.collections.len(), 1);
    });
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn collection_toggle_rapid_repeat_does_not_race_disk_or_state(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let input = view.collections_ctl.collection_new_name_input.clone();
            set_field(&input, "Favorites", window, cx);
            view.handle_collection_action(CollectionAction::Create, window, cx);
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();
    let collection_id = cx.update(|cx| {
        let view = harness.view.read(cx);
        assert_eq!(view.collections_ctl.collections.len(), 1);
        view.collections_ctl.collections[0].id.clone()
    });
    let movie = media("movie-1", "Movie One");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_collection_action(
                CollectionAction::ToggleMember(movie.clone(), collection_id.clone()),
                window,
                cx,
            );
            view.handle_collection_action(
                CollectionAction::ToggleMember(movie.clone(), collection_id.clone()),
                window,
                cx,
            );
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        let collection = &view.collections_ctl.collections[0];
        assert!(
            collection.contains_member("movie-1"),
            "the ignored second click must not toggle the title back out"
        );
        assert_eq!(
            view.status.as_ref().map(|status| status.text.as_str()),
            Some("Added “Movie One” to “Favorites”")
        );
    });
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn collection_mutation_failure_surfaces_error_and_releases_busy_for_retry(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let collections_file = harness
        .state_root()
        .join("playr")
        .join("vistora-collections.json");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let input = view.collections_ctl.collection_new_name_input.clone();
            set_field(&input, "   ", window, cx);
            view.handle_collection_action(CollectionAction::Create, window, cx);
        });
    })
    .expect("update_window failed");
    cx.update(|cx| {
        assert!(
            harness.view.read(cx).status.is_none(),
            "validation failure must be reported by the background completion, not synchronously"
        );
    });
    cx.run_until_parked();
    assert!(!collections_file.exists());
    cx.update(|cx| {
        let view = harness.view.read(cx);
        let status = view.status.as_ref().expect("validation error status");
        assert_eq!(status.kind, StatusKind::Error);
        assert_eq!(status.text, "Collection name must not be empty");
        assert_eq!(
            view.collections_ctl.collections,
            Vec::new(),
            "failed create leaves collections untouched"
        );
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let input = view.collections_ctl.collection_new_name_input.clone();
            set_field(&input, "Retry", window, cx);
            view.handle_collection_action(CollectionAction::Create, window, cx);
        });
    })
    .expect("update_window failed");
    assert!(
        !collections_file.exists(),
        "retry runs off-thread after the failure released the busy guard"
    );
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert_eq!(view.collections_ctl.collections.len(), 1);
        assert_eq!(view.collections_ctl.collections[0].name, "Retry");
        assert_eq!(
            view.status.as_ref().map(|status| status.text.as_str()),
            Some("Created collection “Retry”")
        );
    });
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn collection_rename_completion_preserves_a_newer_rename_panel(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    for name in ["First", "Second"] {
        cx.update_window(harness.handle.into(), |_, window, cx| {
            harness.view.update(cx, |view, cx| {
                let input = view.collections_ctl.collection_new_name_input.clone();
                set_field(&input, name, window, cx);
                view.handle_collection_action(CollectionAction::Create, window, cx);
            });
        })
        .expect("update_window failed");
        cx.run_until_parked();
    }
    let (first_id, second_id) = cx.update(|cx| {
        let view = harness.view.read(cx);
        assert_eq!(view.collections_ctl.collections.len(), 2);
        (
            view.collections_ctl.collections[0].id.clone(),
            view.collections_ctl.collections[1].id.clone(),
        )
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_collection_action(
                CollectionAction::BeginRename(first_id.clone()),
                window,
                cx,
            );
            let input = view.collections_ctl.collection_rename_input.clone();
            set_field(&input, "Renamed First", window, cx);
            view.handle_collection_action(CollectionAction::ApplyRename, window, cx);
            view.handle_collection_action(
                CollectionAction::BeginRename(second_id.clone()),
                window,
                cx,
            );
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        let first = view
            .collections_ctl
            .collections
            .iter()
            .find(|collection| collection.id == first_id)
            .expect("renamed first collection");
        assert_eq!(first.name, "Renamed First");
        assert_eq!(
            view.collections_ctl.collection_rename_target.as_deref(),
            Some(second_id.as_str()),
            "a stale completion must not close the newer rename panel"
        );
        assert_eq!(
            view.collections_ctl
                .collection_rename_input
                .read(cx)
                .value(),
            "Second",
            "the newer panel's prefilled name must not be cleared"
        );
    });
}
