//! Embedded-player fallback/remux regression test: external-only direct
//! targets (`.avi`) still show the precise container token and mode
//! semantics; remuxable direct `.mkv` targets enter loading and remux on a
//! background worker, surfacing remux failures or the local-MP4 open path
//! rather than the old `(mkv)` container fallback.
#![cfg(feature = "vistora-tests")]
#![cfg_attr(
    all(test, target_os = "macos"),
    allow(
        linker_messages,
        reason = "ld64 warns when the vistora-tests __eh_frame exceeds its 16MB compact-unwind offset limit; DWARF unwinding still works and -no_compact_unwind breaks panics"
    )
)]

use std::path::Path;

use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, ElementId, Entity, TestAppContext, WindowHandle};
use serde_json::json;
use vistora::test_api::profile_service::{self, Avatar};
use vistora::test_api::{Page, VistoraView};

#[path = "common/mod.rs"]
mod common;
#[path = "vistora_player_fallback/progressive.rs"]
mod progressive;

fn write_settings(state_root: &Path, slug: &str, playback_mode: &str) {
    let dir = state_root.join("playr").join("profiles").join(slug);
    std::fs::create_dir_all(&dir).expect("create profile settings dir");
    let value = json!({
        "profile": slug,
        "playback_mode": playback_mode,
        "embedded_player": playback_mode != "always_external",
        "library_dirs": [],
    });
    let text = serde_json::to_string_pretty(&value).expect("serialize settings fixture");
    std::fs::write(dir.join("vistora-settings.json"), format!("{text}\n"))
        .expect("write settings fixture");
}

fn open_shell_window(cx: &mut TestAppContext) -> (WindowHandle<Root>, Entity<VistoraView>) {
    let (handle, view) = common::open_shell_window_raw_sized(cx, 1280., 800.);
    cx.run_until_parked();
    (handle, view)
}

fn assert_visible(window: &gpui_kit::Window, id: &str, message: &str) {
    assert!(
        window.find(ElementId::from(id.to_owned())).visible(),
        "{message}; id: {id:?}"
    );
}

fn assert_absent(window: &gpui_kit::Window, id: &str, message: &str) {
    assert!(
        window.find_all(ElementId::from(id.to_owned())).is_empty(),
        "{message}; id: {id:?} was present"
    );
}

fn drive_direct_play(window: &mut gpui_kit::Window, query: &str, cx: &mut gpui_kit::App) {
    window.render_frame(cx);
    window.click("search-input", cx);
    window.render_frame(cx);
    window.input(query, cx);
    window.render_frame(cx);
    assert_visible(window, "search-panel-play-link", "direct play link visible");
    window.click("search-panel-play-link", cx);
    window.render_frame(cx);
}

fn play_direct_external_only_fallback(
    cx: &mut TestAppContext,
    query: &str,
    token: &str,
    expect_external_offer: bool,
) {
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        drive_direct_play(window, query, cx);
        let state = view.read(cx);
        assert_eq!(
            state.page(),
            Page::Player,
            "direct target {query} opens the Player page"
        );
        let ui = state.player_state();
        assert!(!ui.can_embed, "external-only target cannot embed");
        let note = ui.embed_note.as_deref().unwrap_or("");
        let expected = if expect_external_offer {
            format!(
                "the container ({token}) can't be played by the integrated player. \
                 Open it in your external player instead."
            )
        } else {
            format!("the container ({token}) can't be played by the integrated player.")
        };
        assert_eq!(
            note, expected,
            "fallback note for {query} names the real container token"
        );
        assert!(
            !note.contains("(this container)"),
            "fallback note must never show the placeholder: {note:?}"
        );
        assert_eq!(
            ui.external_allowed, expect_external_offer,
            "external_allowed matches the playback mode for {query}"
        );
        assert_eq!(
            ui.fallback_reason.is_some(),
            expect_external_offer,
            "fallback_reason is latched only where an external offer is allowed"
        );
        if expect_external_offer {
            assert_visible(
                window,
                "player-open-external-embed",
                "IntegratedFallback shows the external-player button",
            );
        } else {
            assert_absent(
                window,
                "player-open-external-embed",
                "IntegratedOnly hides the external-player button",
            );
        }
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

fn play_direct_mkv_remux_failure(
    cx: &mut TestAppContext,
    query: &str,
    error: &str,
    expect_external_offer: bool,
) {
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        view.update(cx, |view, _| {
            view.test_queue_stream_remux_result("error", error);
        });
        drive_direct_play(window, query, cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player, "MKV enters Player loading");
        let ui = state.player_state();
        assert!(ui.can_embed, "loading page stays embeddable");
        assert!(ui.buffering, "stream remux shows the buffering spinner");
        assert_eq!(ui.error_note, None, "loading is not an error state");
        assert!(
            state
                .status_text()
                .is_some_and(|text| text.contains("Preparing")),
            "status names preparation: {:?}",
            state.status_text()
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        let ui = state.player_state();
        assert!(!ui.can_embed, "failed remux shows fallback/error page");
        let note = ui.embed_note.as_deref().unwrap_or("");
        assert!(note.contains("Couldn’t prepare"), "note: {note:?}");
        assert!(note.contains(error), "note keeps failure detail: {note:?}");
        assert!(
            !note.contains("(mkv)") && !note.contains("(this container)"),
            "remux failure must not show container fallback: {note:?}"
        );
        assert_eq!(
            note.contains("Open it in your external player instead."),
            expect_external_offer,
            "offer sentence respects mode: {note:?}"
        );
        assert_eq!(ui.external_allowed, expect_external_offer);
        assert_eq!(ui.fallback_reason.is_some(), expect_external_offer);
        if expect_external_offer {
            assert_visible(
                window,
                "player-open-external-embed",
                "IntegratedFallback shows external offer",
            );
        } else {
            assert_absent(
                window,
                "player-open-external-embed",
                "IntegratedOnly hides external offer",
            );
        }
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

const WEBVIEW_OK_ENV: &str = "PLAYR_TEST_EMBEDDED_WEBVIEW_OK";
const DIRECT_PROBE_ENV: &str = "PLAYR_TEST_DIRECT_REMOTE_PROBE";
const LOCAL_DIRECT_PROBE_VIDEO_ENV: &str = "PLAYR_TEST_LOCAL_DIRECT_PROBE_VIDEO";
const LOCAL_DIRECT_PROBE_AUDIO_ENV: &str = "PLAYR_TEST_LOCAL_DIRECT_PROBE_AUDIO";

fn set_test_env(key: &str, value: Option<&str>) {
    common::set_process_env(key, value);
}

fn local_direct_mp4_with_unsupported_codec_remuxes_instead_of_offering_external(
    cx: &mut TestAppContext,
) {
    set_test_env(WEBVIEW_OK_ENV, Some("1"));
    set_test_env(LOCAL_DIRECT_PROBE_VIDEO_ENV, Some("hevc"));
    set_test_env(LOCAL_DIRECT_PROBE_AUDIO_ENV, Some("aac"));
    let dir = tempfile::tempdir().expect("local media tempdir");
    let video = dir.path().join("unsupported-codec.mp4");
    std::fs::write(&video, b"fixture bytes").expect("write local fixture");
    let path = video.display().to_string();
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        view.update(cx, |view, cx| {
            view.test_play_local_media_path("Local HEVC MP4", &path, window, cx);
        });
    })
    .expect("local direct play");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        let ui = state.player_state();
        let note = ui.embed_note.as_deref().unwrap_or("");
        assert!(
            !note.contains("video codec (hevc)")
                && !note.contains("can't be decoded by the integrated player"),
            "unsupported local MP4 codec must enter remux instead of the external fallback: {note:?}"
        );
        if note.is_empty() {
            assert!(
                ui.can_embed && ui.buffering,
                "local direct probe redirects into preparing state"
            );
            assert!(
                state
                    .status_text()
                    .is_some_and(|text| text.contains("Preparing")),
                "status shows preparation: {:?}",
                state.status_text()
            );
        } else {
            assert!(
                note.contains("Couldn’t prepare"),
                "remux failure keeps remux-specific copy: {note:?}"
            );
            assert!(ui.external_allowed);
            assert!(ui.fallback_reason.is_some());
        }
    })
    .expect("local direct update");
    cx.run_until_parked();
    set_test_env(LOCAL_DIRECT_PROBE_VIDEO_ENV, None);
    set_test_env(LOCAL_DIRECT_PROBE_AUDIO_ENV, None);
    set_test_env(WEBVIEW_OK_ENV, None);
}

fn runtime_media_error_on_direct_remote_retries_through_remux(cx: &mut TestAppContext) {
    let (handle, view) = open_shell_window(cx);
    let session = cx.update(|cx| {
        view.update(cx, |view, _| {
            view.test_seed_direct_remote_embedded_session(
                "Remote Runtime Error",
                "https://example.com/runtime-error.mp4",
            );
            view.test_queue_stream_remux_result("pending", "");
            view.test_embedded_session_generation()
        })
    });
    cx.update_window(handle.into(), |_, window, cx| {
        view.update(cx, |view, cx| {
            view.test_apply_polled_error_for_session(session, 4, "decoder failed", window, cx);
        });
    })
    .expect("runtime media error snapshot");
    cx.run_until_parked();
    cx.update(|cx| {
        let state = view.read(cx);
        let ui = state.player_state();
        assert_eq!(state.page(), Page::Player);
        assert!(
            ui.can_embed,
            "runtime decode error retries through remux instead of latching unsupported"
        );
        assert!(ui.buffering, "remux retry shows preparing state");
        assert_eq!(ui.embed_note, None, "no external fallback while retrying");
        assert!(
            state
                .status_text()
                .is_some_and(|text| text.contains("Preparing")),
            "status shows remux preparation: {:?}",
            state.status_text()
        );
    });
    cx.update(|cx| {
        view.update(cx, |view, _| {
            view.test_deliver_pending_stream_remux_outcome("error", "fixture retry failure");
        });
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let state = view.read(cx);
        let ui = state.player_state();
        assert!(
            !ui.can_embed,
            "failed runtime remux retry surfaces fallback/error"
        );
        let note = ui.embed_note.as_deref().unwrap_or("");
        assert!(
            note.contains("Couldn’t prepare") && note.contains("fixture retry failure"),
            "retry failure surfaces remux detail: {note:?}"
        );
        assert!(note.contains("Open it in your external player instead."));
        assert!(ui.external_allowed);
    });
    cx.update(|cx| {
        view.update(cx, |view, _| view.test_reset_serve_outcomes());
    });
}

fn play_direct_mkv_progressive_live_flow(cx: &mut TestAppContext, query: &str) {
    set_test_env(WEBVIEW_OK_ENV, Some("1"));
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        view.update(cx, |view, _| {
            view.test_queue_stream_remux_result("progressive", "");
        });
        drive_direct_play(window, query, cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert!(
            state.player_state().buffering,
            "progressive stream starts in loading state"
        );
        assert!(
            !state.test_progressive_stream_live(),
            "progressive server starts off-thread after pending state"
        );
    })
    .expect("progressive pending update failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert_eq!(
            state.player_state().duration_secs,
            120.0,
            "probed source duration seeds the progressive timeline"
        );
        assert!(
            state.player_state().can_embed,
            "fake WebView accepts the progressive loopback URL"
        );
        assert!(
            state.player_state().buffering,
            "player waits for the first media snapshot"
        );
        assert!(
            state.test_progressive_stream_live(),
            "live progressive loopback session is tracked"
        );
        assert!(
            state.test_progressive_monitor_present(),
            "progressive monitor task handle is stored"
        );
        assert!(
            state.test_embedded_session_started(),
            "embedded session started for the progressive stream"
        );
        let back_count = window
            .find_all(ElementId::from("player-back".to_owned()))
            .iter()
            .filter(|element| element.visible())
            .count();
        assert_eq!(back_count, 1, "progressive Player has one Back control");
        let session = state.test_embedded_session_generation();
        view.update(cx, |view, cx| {
            view.test_apply_polled_snapshot_for_session(session, 2.0, window, cx);
        });
        window.render_frame(cx);
        let state = view.read(cx);
        let ui = state.player_state();
        assert!(!ui.buffering, "advancing progression clears the spinner");
        assert!(ui.playing, "media snapshot transitions loading to playing");
        assert!(state.test_progressive_stream_live());
    })
    .expect("progressive playing update failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("player-back", cx);
    })
    .expect("progressive Back click failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Home, "single Back returns to origin");
        assert!(
            !state.test_progressive_stream_live(),
            "Back shuts down the progressive loopback session"
        );
        assert!(
            !state.test_progressive_monitor_present(),
            "Back clears the progressive monitor task handle"
        );
        assert!(
            state.player_media_title().is_none(),
            "Back closes the player session"
        );
    });
    set_test_env(WEBVIEW_OK_ENV, None);
}

fn play_direct_mkv_progressive_failure(cx: &mut TestAppContext, query: &str, error: &str) {
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        view.update(cx, |view, _| {
            view.test_queue_stream_remux_result("progressive-error", error);
        });
        drive_direct_play(window, query, cx);
        assert!(view.read(cx).player_state().buffering);
    })
    .expect("progressive failure pending update failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        let ui = state.player_state();
        assert!(!ui.buffering, "progressive failure stops the spinner");
        assert!(!ui.can_embed, "progressive failure shows the fallback page");
        let note = ui.embed_note.as_deref().unwrap_or("");
        assert!(note.contains("Couldn’t prepare"), "note: {note:?}");
        assert!(note.contains(error), "note keeps failure detail: {note:?}");
        assert!(
            !state.test_progressive_stream_live(),
            "failed progressive start leaves no live stream session"
        );
    })
    .expect("progressive failure update failed");
    cx.run_until_parked();
}

fn play_direct_mkv_remux_open(cx: &mut TestAppContext, query: &str) {
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        view.update(cx, |view, _| {
            view.test_queue_stream_remux_result("ok", "/tmp/playr-player-fallback-remux.mp4");
        });
        drive_direct_play(window, query, cx);
        let ui = view.read(cx).player_state();
        assert!(ui.buffering, "MKV remux starts in loading state");
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        let ui = state.player_state();
        assert!(!ui.can_embed, "headless WebView build fails after remux");
        let note = ui.embed_note.as_deref().unwrap_or("");
        assert!(
            note.contains("the integrated player couldn't be started"),
            "remuxed local MP4 open path ran; note={note:?}"
        );
        assert!(
            !note.contains("(mkv)"),
            "opened remuxed MP4 must not show MKV fallback: {note:?}"
        );
        assert!(
            state
                .status_text()
                .is_some_and(|text| text.contains("Embedded player unavailable")),
            "status: {:?}",
            state.status_text()
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn player_fallback_names_real_container_and_respects_mode(cx: &mut TestAppContext) {
    let state = tempfile::tempdir().expect("state tempdir");
    let library = tempfile::tempdir().expect("library tempdir");
    set_test_env("XDG_STATE_HOME", Some(&state.path().display().to_string()));
    set_test_env("PLAYR_LIBRARY", Some(&library.path().display().to_string()));
    set_test_env("PLAYR_PROFILE", Some(""));
    set_test_env("TMDB_API_KEY", None);
    set_test_env(DIRECT_PROBE_ENV, Some("ok"));
    common::init_app(cx);
    for (slug, name) in [
        ("fallback", "Fallback Tester"),
        ("fallback-only", "Fallback Only Tester"),
    ] {
        profile_service::create(Some(state.path()), slug, name, Avatar::Orbit)
            .expect("create profile");
    }
    write_settings(state.path(), "fallback", "integrated_fallback");
    write_settings(state.path(), "fallback-only", "integrated_only");

    profile_service::set_default(Some(state.path()), "fallback").expect("select fallback");
    play_direct_external_only_fallback(cx, "https://example.com/film.avi", "avi", true);
    play_direct_mkv_remux_failure(
        cx,
        "https://example.com/batman-gotham-by-gaslight.mkv",
        "fixture remux failure",
        true,
    );
    play_direct_mkv_remux_open(cx, "https://example.com/dune-part-two.mkv");
    play_direct_mkv_progressive_live_flow(cx, "https://example.com/spiderman-progressive.mkv");
    progressive::progressive_seek_flow(cx, "https://example.com/spiderman-seek.mkv");
    progressive::progressive_seek_end_flow(cx, "https://example.com/spiderman-end.mkv");
    play_direct_mkv_progressive_failure(
        cx,
        "https://example.com/broken-progressive.mkv",
        "progressive fixture failed",
    );
    local_direct_mp4_with_unsupported_codec_remuxes_instead_of_offering_external(cx);
    runtime_media_error_on_direct_remote_retries_through_remux(cx);

    profile_service::set_default(Some(state.path()), "fallback-only")
        .expect("select integrated-only");
    play_direct_external_only_fallback(cx, "https://example.com/film.avi", "avi", false);
    play_direct_mkv_remux_failure(
        cx,
        "https://example.com/batman-gotham-by-gaslight.mkv",
        "fixture remux failure",
        false,
    );
}
