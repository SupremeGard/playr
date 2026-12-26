//! Sequential headless UI integration coverage for the redesigned VISTORA shell.

mod back_navigation;
#[path = "../common/mod.rs"]
mod common;
mod core_flows;
mod downloads;
mod home;
mod mock_http;
mod movies;
mod player_back;
mod player_feel;
mod player_fullscreen;
mod player_search;
mod search_latency;
mod seed;
mod shell;
mod support;
mod tv_details;
mod tv_shows;

use gpui_kit::TestAppContext;

#[gpui_kit::test]
fn vistora_redesign_shell_and_home(cx: &mut TestAppContext) {
    let state = tempfile::tempdir().expect("state tempdir");
    let library_empty = tempfile::tempdir().expect("empty library tempdir");
    let library_seeded = tempfile::tempdir().expect("seeded library tempdir");
    support::set_process_env("XDG_STATE_HOME", Some(&state.path().display().to_string()));
    support::set_process_env(
        "PLAYR_LIBRARY",
        Some(&library_empty.path().display().to_string()),
    );
    support::set_process_env("PLAYR_PROFILE", None);
    support::set_process_env("TMDB_API_KEY", None);
    support::set_process_env("VISTORA_REDUCE_MOTION", None);
    support::set_process_env("PLAYR_TEST_DIRECT_REMOTE_PROBE", Some("ok"));

    support::init_app(cx);
    seed::create_profile(state.path(), "shell", "Shell Tester");
    seed::create_profile(state.path(), "empty", "Empty Tester");
    seed::create_profile(state.path(), "finished", "Finished Tester");
    seed::create_profile(state.path(), "seeded", "Seeded Tester");
    seed::create_profile(state.path(), "tv", "TV Tester");
    seed::create_profile(state.path(), "scroll", "Scroll Tester");
    seed::create_profile(state.path(), "movies", "Movies Tester");
    seed::create_profile(state.path(), "movies-kb", "Movies Keyboard Tester");
    seed::create_profile(state.path(), "movies-layout", "Movies Layout Tester");
    seed::create_profile(state.path(), "movies-tmdb", "Movies TMDB Tester");
    seed::create_profile(
        state.path(),
        seed::DOWNLOADS_FEATURES_PROFILE,
        "Downloads Features Tester",
    );
    seed::create_profile(
        state.path(),
        seed::DOWNLOADS_RESTORE_PROFILE,
        "Downloads Restore Tester",
    );
    seed::create_profile(
        state.path(),
        seed::DOWNLOADS_RESTORE_ASK_PROFILE,
        "Downloads Restore Ask Tester",
    );
    let library_tv = tempfile::tempdir().expect("tv library tempdir");
    let library_tv_core = tempfile::tempdir().expect("tv core library tempdir");
    let library_movies = tempfile::tempdir().expect("movies library tempdir");
    seed::seed_shell_profile(state.path());
    seed::seed_finished_profile(state.path());
    seed::seed_seeded_profile(state.path(), library_seeded.path());
    seed::seed_tv_profile(state.path(), library_tv.path());
    seed::seed_scroll_profile(state.path());
    seed::seed_movies_library(library_movies.path());
    for slug in ["movies", "movies-kb", "movies-layout"] {
        seed::seed_movies_profile(state.path(), slug, library_movies.path());
    }
    seed::seed_movies_tmdb_profile(state.path());

    shell::shell_navigation_and_avatar_menus(cx, state.path());
    seed::select_profile(state.path(), "shell");
    shell::search_width_and_header_controls_flow(cx, state.path());
    shell::search_task_handles_bounded_and_debounce_canceled(cx, state.path());
    shell::narrow_resize_flow(cx);
    shell::phone_search_flow(cx);
    shell::inline_search_flow(cx, state.path());
    shell::settings_status_toast_flow(cx, state.path());
    shell::tmdb_key_snapshot_avoids_disk_reads(cx, state.path());
    shell::legacy_search_via_palette_flow(cx);
    player_search::player_search_flow(cx, state.path(), library_seeded.path());
    player_back::player_back_flow(cx, state.path());
    player_fullscreen::player_fullscreen_flow(cx, state.path());
    player_feel::player_feel_flow(cx, state.path());

    home::home_loading_and_empty_flow(cx, state.path());
    home::home_finished_flow(cx, state.path());
    home::home_seeded_sections_flow(cx, state.path(), library_seeded.path());
    home::home_seeded_actions_flow(cx, state.path());
    home::home_search_local_flow(cx, state.path(), library_seeded.path());
    home::home_overlay_and_scroll_flow(cx, state.path());
    home::home_reduced_motion_flow(cx, state.path());

    seed::select_profile(state.path(), "tv");
    tv_shows::tv_shows_flow(cx, state.path(), library_tv.path());
    tv_shows::tv_shows_responsive_flow(cx, state.path(), library_tv.path());
    tv_details::tv_details_flow(cx, state.path());

    movies::movies_flow(cx, state.path(), library_movies.path());
    movies::filters_panel_flow(cx, state.path(), library_movies.path());

    back_navigation::back_navigation_flow(
        cx,
        state.path(),
        library_seeded.path(),
        library_movies.path(),
    );

    search_latency::search_latency_flow(cx, state.path(), library_seeded.path());

    core_flows::core_flows(
        cx,
        state.path(),
        library_movies.path(),
        library_tv_core.path(),
        library_seeded.path(),
    );

    downloads::downloads_flow(cx, state.path());
    downloads::downloads_features_flow(cx, state.path());
    downloads::downloads_restore_flow(cx, state.path());

    seed::select_profile(state.path(), "");
    cx.run_until_parked();
}
