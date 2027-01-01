mod back;
mod episodes;
mod mkv;
mod mock;
mod play;
mod responsive;
mod result;

use std::time::Duration;

use gpui_kit::TestAppContext;

use self::back::{
    tv_play_stale_outcome_after_back_flow, tv_stale_poll_and_ipc_after_supersede_flow,
};
use self::episodes::{assert_episodes_and_actions, wait_for_episodes};
use self::mkv::tv_play_mkv_external_only_and_dropped_flow;
use self::mock::{MockTvMaze, assert_clean_mock_queries};
use self::play::{tv_episode_row_play_flow, tv_play_pending_failed_and_retry_flow};
use self::responsive::{assert_phone_layout_and_empty_state, open_long_title_result};
use self::result::open_reported_result;
use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{advance_clock, open_shell_window, set_process_env};

#[gpui_kit::test]
fn tv_details_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let _library = fixture.tv();
    let state_root = fixture.state();
    let mock = MockTvMaze::start();
    set_process_env("PLAYR_TVMAZE_API", Some(&mock.base));
    set_process_env(
        "PLAYR_TVMAZE_CACHE_DIR",
        Some(&fixture.tv_cache().display().to_string()),
    );

    seed::select_profile(state_root, "tv");
    let (handle, view) = open_shell_window(cx);
    let result_id = open_reported_result(cx, handle, &view);
    tv_play_pending_failed_and_retry_flow(cx, handle, &view);
    tv_stale_poll_and_ipc_after_supersede_flow(cx, handle, &view);
    tv_play_mkv_external_only_and_dropped_flow(cx, handle, &view);
    tv_play_stale_outcome_after_back_flow(cx, handle, &view);
    wait_for_episodes(cx, &view);
    tv_episode_row_play_flow(cx, handle, &view);
    assert_episodes_and_actions(cx, handle, &view, &result_id);
    advance_clock(cx, Duration::from_secs(4));

    open_long_title_result(cx, handle, &view);
    assert_phone_layout_and_empty_state(cx, handle, &view);
    assert_clean_mock_queries(&mock);
    set_process_env("PLAYR_TVMAZE_API", None);
    set_process_env("PLAYR_TVMAZE_CACHE_DIR", None);
}
