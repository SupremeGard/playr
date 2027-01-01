use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, TestAppContext};
use vistora::test_api::{Page, VistoraView};

use crate::harness::core::{
    assert_player_failed_no_source, assert_player_loading, assert_player_serving_fallback,
    back_from_player, deliver_serve, queue_serve, reset_serve,
};
use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    advance_clock, assert_id_absent, assert_id_visible, element_label, open_shell_window,
    scroll_until_visible,
};

const METADATA_SERIES_MP4_URL: &str = "https://example.com/metadata-series.mp4";

fn click_rendered(
    cx: &mut TestAppContext,
    handle: gpui_kit::WindowHandle<gpui_kit::base::Root>,
    id: &'static str,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .expect("update_window failed");
}

fn click_rendered_visible(
    cx: &mut TestAppContext,
    handle: gpui_kit::WindowHandle<gpui_kit::base::Root>,
    id: &'static str,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, id);
        window.click(id, cx);
        window.render_frame(cx);
    })
    .expect("update_window failed");
}

fn assert_metadata_loading(
    cx: &mut TestAppContext,
    handle: gpui_kit::WindowHandle<gpui_kit::base::Root>,
    view: &Entity<VistoraView>,
    title: &'static str,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_player_loading(window, view, cx, title);
        let state = view.read(cx);
        assert!(
            state
                .status_text()
                .is_some_and(|text| text.contains("Looking for a playable source")),
            "metadata resolution status is visible: {:?}",
            state.status_text()
        );
    })
    .expect("update_window failed");
}

fn assert_metadata_no_match(
    cx: &mut TestAppContext,
    handle: gpui_kit::WindowHandle<gpui_kit::base::Root>,
    view: &Entity<VistoraView>,
    title: &str,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_player_failed_no_source(window, view, cx, title);
    })
    .expect("update_window failed");
}

fn assert_metadata_serving_fallback(
    cx: &mut TestAppContext,
    handle: gpui_kit::WindowHandle<gpui_kit::base::Root>,
    view: &Entity<VistoraView>,
    title: &'static str,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_player_serving_fallback(window, view, cx, title);
    })
    .expect("update_window failed");
}

fn open_metadata_movie_details(
    cx: &mut TestAppContext,
    handle: gpui_kit::WindowHandle<gpui_kit::base::Root>,
    view: &Entity<VistoraView>,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        view.update(cx, |view, cx| {
            view.inject_catalog_rows(seed::seeded_catalog(), cx);
        });
        window.render_frame(cx);
        scroll_until_visible(window, cx, "poster-card-tmdb-movie-201");
        assert_id_absent(
            window,
            "poster-play-tmdb-movie-201",
            "metadata-only TMDB trending card offers no quick play",
        );
        window
            .within("home-rail-trending")
            .click("poster-card-tmdb-movie-201", cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).page(),
            Page::Details,
            "clicking a metadata-only trending card opens Details"
        );
        assert_eq!(view.read(cx).details_media_title(), Some("Drama Candidate"));
        assert_eq!(
            view.read(cx).status_text(),
            None,
            "opening a metadata card never triggers a serve error"
        );
        assert_eq!(
            view.read(cx).player_media_title(),
            None,
            "opening a metadata card never starts playback"
        );
        assert_id_visible(window, "details-play", "metadata-only Details Play visible");
        assert_eq!(
            element_label(window, "details-source-note").as_deref(),
            Some("No confirmed source yet — Play will search for a matching source."),
            "metadata Details shows honest on-demand resolution copy"
        );
    })
    .expect("update_window failed");
}

fn open_metadata_series_details(
    cx: &mut TestAppContext,
    handle: gpui_kit::WindowHandle<gpui_kit::base::Root>,
    view: &Entity<VistoraView>,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, "details-back");
        window.click("details-back", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Home);
        scroll_until_visible(window, cx, "poster-card-tmdb-tv-301");
        assert_id_absent(
            window,
            "poster-play-tmdb-tv-301",
            "metadata-only TMDB trending TV card offers no quick play",
        );
        window
            .within("home-rail-trending")
            .click("poster-card-tmdb-tv-301", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_eq!(view.read(cx).details_media_title(), Some("Series One"));
        assert_eq!(
            view.read(cx).player_media_title(),
            None,
            "opening the metadata series card never starts playback"
        );
        assert!(
            view.update(cx, |view, cx| view.inject_details_episodes(
                &[("Pilot", 1, 1), ("Second", 1, 2)],
                &[(1, 1)],
                cx,
            )),
            "episodes injected for metadata series"
        );
        window.render_frame(cx);
        scroll_until_visible(window, cx, "details-episode-1-1");
        assert_id_visible(window, "details-episode-1-1", "episode row visible");
        assert_id_visible(
            window,
            "episode-play-1-1",
            "metadata-only series episode Play is enabled",
        );
        scroll_until_visible(window, cx, "details-next-episode");
        assert_id_visible(
            window,
            "details-next-episode",
            "metadata-only series Next-up Play is enabled",
        );
    })
    .expect("update_window failed");
}

#[gpui_kit::test]
fn home_metadata_trending_card_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let _library = fixture.seeded();
    fixture.select("seeded");
    let (meta_handle, meta_view) = open_shell_window(cx);
    reset_serve(cx, &meta_view);
    open_metadata_movie_details(cx, meta_handle, &meta_view);

    queue_serve(cx, &meta_view, "pending", "");
    click_rendered_visible(cx, meta_handle, "details-play");
    assert_metadata_loading(cx, meta_handle, &meta_view, "Drama Candidate");
    deliver_serve(
        cx,
        &meta_view,
        "failed_no_match",
        "no match for \"Drama Candidate\"",
    );
    advance_clock(cx, Duration::from_millis(60));
    assert_metadata_no_match(cx, meta_handle, &meta_view, "Drama Candidate");
    back_from_player(
        cx,
        meta_handle,
        &meta_view,
        Page::Details,
        "Back returns to Details",
    );

    queue_serve(cx, &meta_view, "serving", METADATA_SERIES_MP4_URL);
    click_rendered(cx, meta_handle, "details-play");
    cx.run_until_parked();
    assert_metadata_serving_fallback(cx, meta_handle, &meta_view, "Drama Candidate");
    back_from_player(
        cx,
        meta_handle,
        &meta_view,
        Page::Details,
        "Back returns to Details",
    );

    open_metadata_series_details(cx, meta_handle, &meta_view);
    queue_serve(cx, &meta_view, "pending", "");
    click_rendered_visible(cx, meta_handle, "episode-play-1-1");
    assert_metadata_loading(cx, meta_handle, &meta_view, "Series One");
    deliver_serve(
        cx,
        &meta_view,
        "failed_no_match",
        "no match for \"Series One\"",
    );
    advance_clock(cx, Duration::from_millis(60));
    assert_metadata_no_match(cx, meta_handle, &meta_view, "Series One");
    back_from_player(
        cx,
        meta_handle,
        &meta_view,
        Page::Details,
        "Back returns to Details",
    );

    queue_serve(cx, &meta_view, "pending", "");
    click_rendered_visible(cx, meta_handle, "details-play");
    assert_metadata_loading(cx, meta_handle, &meta_view, "Series One");
    deliver_serve(cx, &meta_view, "serving", METADATA_SERIES_MP4_URL);
    cx.run_until_parked();
    assert_metadata_serving_fallback(cx, meta_handle, &meta_view, "Series One");
    reset_serve(cx, &meta_view);
}
