//! Headless VISTORA UI integration coverage grouped by feature.
//!
//! Both top-level flows share process-wide test environment and GPUI state, so
//! a static mutex serializes them inside this single test binary.

mod downloads;
mod harness;
mod library;
mod player;
mod search;
mod settings;
mod shell;

use std::sync::Mutex;

use gpui_kit::TestAppContext;

static E2E_LOCK: Mutex<()> = Mutex::new(());

#[gpui_kit::test]
fn shell_navigation_search_and_settings_flow(cx: &mut TestAppContext) {
    let _guard = E2E_LOCK.lock().expect("vistora e2e lock poisoned");
    let state = tempfile::tempdir().expect("state tempdir");
    harness::common::set_process_env("XDG_STATE_HOME", Some(&state.path().display().to_string()));
    harness::common::set_process_env("PLAYR_LIBRARY", Some(&state.path().display().to_string()));
    harness::common::set_process_env("PLAYR_TEST_DIRECT_REMOTE_PROBE", Some("ok"));
    harness::common::init_app(cx);

    let (handle, view) = harness::ui_helpers::open_shell_window(cx);

    shell::desktop_shell_navigation_flow(cx, handle, &view);
    shell::header_search_flow(cx, handle, &view);
    shell::sidebar_and_notifications_flow(cx, handle, &view);

    shell::palette_open_filter_enter(cx, handle, &view);
    shell::palette_escape_and_click(cx, handle, &view);

    settings::pin_gate_flow(cx, state.path());

    search::search_idle_duplicate_input(cx);

    library::watchlist::watchlist_toggle_flow(cx, state.path());
    settings::settings_save_flow(cx);
    settings::settings_capture_flow(cx);
    settings::settings_transfer_flow(cx);

    player::player_command_flow(cx);

    shell::narrow_shell_flow(cx);
    shell::narrow_tiled_palette_keeps_player_video_height(cx);
    settings::shortcuts_accessibility_flow(cx, state.path());
}

#[gpui_kit::test]
fn shell_home_catalog_player_and_downloads_flow(cx: &mut TestAppContext) {
    let _guard = E2E_LOCK.lock().expect("vistora e2e lock poisoned");
    let state = tempfile::tempdir().expect("state tempdir");
    let library_empty = tempfile::tempdir().expect("empty library tempdir");
    let library_seeded = tempfile::tempdir().expect("seeded library tempdir");
    harness::support::set_process_env("XDG_STATE_HOME", Some(&state.path().display().to_string()));
    harness::support::set_process_env(
        "PLAYR_LIBRARY",
        Some(&library_empty.path().display().to_string()),
    );
    harness::support::set_process_env("PLAYR_PROFILE", None);
    harness::support::set_process_env("TMDB_API_KEY", None);
    harness::support::set_process_env("VISTORA_REDUCE_MOTION", None);
    harness::support::set_process_env("PLAYR_TEST_DIRECT_REMOTE_PROBE", Some("ok"));

    harness::support::init_app(cx);
    harness::seed::create_profile(state.path(), "shell", "Shell Tester");
    harness::seed::create_profile(state.path(), "empty", "Empty Tester");
    harness::seed::create_profile(state.path(), "finished", "Finished Tester");
    harness::seed::create_profile(state.path(), "seeded", "Seeded Tester");
    harness::seed::create_profile(state.path(), "tv", "TV Tester");
    harness::seed::create_profile(state.path(), "scroll", "Scroll Tester");
    harness::seed::create_profile(state.path(), "movies", "Movies Tester");
    harness::seed::create_profile(state.path(), "movies-kb", "Movies Keyboard Tester");
    harness::seed::create_profile(state.path(), "movies-layout", "Movies Layout Tester");
    harness::seed::create_profile(state.path(), "movies-tmdb", "Movies TMDB Tester");
    harness::seed::create_profile(
        state.path(),
        harness::seed::DOWNLOADS_FEATURES_PROFILE,
        "Downloads Features Tester",
    );
    harness::seed::create_profile(
        state.path(),
        harness::seed::DOWNLOADS_RESTORE_PROFILE,
        "Downloads Restore Tester",
    );
    harness::seed::create_profile(
        state.path(),
        harness::seed::DOWNLOADS_RESTORE_ASK_PROFILE,
        "Downloads Restore Ask Tester",
    );
    let library_tv = tempfile::tempdir().expect("tv library tempdir");
    let library_tv_core = tempfile::tempdir().expect("tv core library tempdir");
    let library_movies = tempfile::tempdir().expect("movies library tempdir");
    harness::seed::seed_shell_profile(state.path());
    harness::seed::seed_finished_profile(state.path());
    harness::seed::seed_seeded_profile(state.path(), library_seeded.path());
    harness::seed::seed_tv_profile(state.path(), library_tv.path());
    harness::seed::seed_scroll_profile(state.path());
    harness::seed::seed_movies_library(library_movies.path());
    for slug in ["movies", "movies-kb", "movies-layout"] {
        harness::seed::seed_movies_profile(state.path(), slug, library_movies.path());
    }
    harness::seed::seed_movies_tmdb_profile(state.path());

    shell::shell_navigation_and_avatar_menus(cx, state.path());
    harness::seed::select_profile(state.path(), "shell");
    shell::search_width_and_header_controls_flow(cx, state.path());
    shell::search_task_handles_bounded_and_debounce_canceled(cx, state.path());
    shell::narrow_resize_flow(cx);
    shell::phone_search_flow(cx);
    shell::inline_search_flow(cx, state.path());
    settings::settings_status_toast_flow(cx, state.path());
    settings::tmdb_key_snapshot_avoids_disk_reads(cx, state.path());
    shell::search_via_palette_flow(cx);
    player::player_search_flow(cx, state.path(), library_seeded.path());
    player::player_back_flow(cx, state.path());
    player::player_fullscreen_flow(cx, state.path());
    player::player_feel_flow(cx, state.path());

    library::home::home_loading_and_empty_flow(cx, state.path());
    library::home::home_finished_flow(cx, state.path());
    library::home::home_seeded_sections_flow(cx, state.path(), library_seeded.path());
    library::home::home_seeded_actions_flow(cx, state.path());
    library::home::home_search_local_flow(cx, state.path(), library_seeded.path());
    library::home::home_overlay_and_scroll_flow(cx, state.path());
    library::home::home_reduced_motion_flow(cx, state.path());

    harness::seed::select_profile(state.path(), "tv");
    library::tv_shows::tv_shows_flow(cx, state.path(), library_tv.path());
    library::tv_shows::tv_shows_responsive_flow(cx, state.path(), library_tv.path());
    library::tv_details::tv_details_flow(cx, state.path());

    library::movies::movies_flow(cx, state.path(), library_movies.path());
    library::movies::filters_panel_flow(cx, state.path(), library_movies.path());

    library::back_navigation::back_navigation_flow(
        cx,
        state.path(),
        library_seeded.path(),
        library_movies.path(),
    );

    search::search_latency_flow(cx, state.path(), library_seeded.path());

    harness::core::core_flows(
        cx,
        state.path(),
        library_movies.path(),
        library_tv_core.path(),
        library_seeded.path(),
    );

    downloads::downloads_flow(cx, state.path());
    downloads::downloads_features_flow(cx, state.path());
    downloads::downloads_restore_flow(cx, state.path());

    harness::seed::select_profile(state.path(), "");
    cx.run_until_parked();
}
