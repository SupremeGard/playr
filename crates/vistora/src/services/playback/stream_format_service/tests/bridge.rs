use super::*;

#[test]
fn embed_html_bridge_handles_mouse_keyboard_and_posts_ipc() {
    assert_eq!(IPC_FULLSCREEN, "vistora-fullscreen");
    assert_eq!(IPC_BACK, "vistora-back");

    let html = build_embed_html(
        "Sintel",
        "https://cdn.example.com/sintel.mp4",
        Some("video/mp4"),
    );
    assert!(html.contains(IPC_FULLSCREEN), "fullscreen IPC: {html}");
    assert!(html.contains(IPC_BACK), "back IPC: {html}");
    assert!(
        html.contains("function postToHost(msg)"),
        "postToHost helper: {html}"
    );
    assert!(
        html.contains("window.ipc && window.ipc.postMessage"),
        "postMessage guard: {html}"
    );
    assert!(
        html.contains("window.ipc.postMessage(msg)"),
        "postMessage call: {html}"
    );
    assert!(html.contains("pendingClick"), "pendingClick: {html}");
    assert!(
        html.contains("addEventListener('click'"),
        "click listener: {html}"
    );
    assert!(
        html.contains("addEventListener('dblclick'"),
        "dblclick listener: {html}"
    );
    assert!(html.contains("setTimeout"), "debounce timer: {html}");
    assert!(
        html.contains("addEventListener('keydown'"),
        "keydown listener: {html}"
    );
    assert!(html.contains("'Escape'"), "Escape key: {html}");
    assert!(html.contains("'ArrowLeft'"), "ArrowLeft key: {html}");
    assert!(html.contains("'ArrowRight'"), "ArrowRight key: {html}");
    assert!(html.contains("'f'"), "f key: {html}");
    assert!(html.contains("'F'"), "F key: {html}");
    assert!(html.contains("'m'"), "m key: {html}");
    assert!(html.contains("'M'"), "M key: {html}");
    assert!(html.contains("preventDefault"), "preventDefault: {html}");
    assert!(html.contains("seekBy(-10)"), "seek back 10s: {html}");
    assert!(html.contains("seekBy(10)"), "seek fwd 10s: {html}");
    assert!(html.contains("'INPUT'"), "input guard: {html}");
    assert!(html.contains("'TEXTAREA'"), "textarea guard: {html}");
    assert!(
        html.contains("isContentEditable"),
        "contentEditable guard: {html}"
    );
    let hls = build_embed_html("Live", "https://cdn.example.com/live.m3u8", None);
    assert!(hls.contains("pendingClick"), "hls pendingClick missing");
    assert!(hls.contains(IPC_FULLSCREEN), "hls fullscreen IPC missing");
    assert!(hls.contains(IPC_BACK), "hls back IPC missing");
}

#[test]
fn embed_html_click_disambiguation_waits_for_double_click() {
    let html = build_embed_html(
        "Sintel",
        "https://cdn.example.com/sintel.mp4",
        Some("video/mp4"),
    );
    assert!(html.contains("var CLICK_DELAY_MS = 500;"), "{html}");
    assert!(html.contains("var detail = event.detail || 1;"), "{html}");
    assert!(html.contains("detail % 2 === 0"), "{html}");
    assert!(html.contains("function cancelPendingClick()"), "{html}");
    assert!(html.contains("function postFullscreen()"), "{html}");
    assert!(html.contains("fullscreenPostedFromClick"), "{html}");

    let click_start = html
        .find("el.addEventListener('click'")
        .expect("click listener start");
    let dblclick_start = html
        .find("el.addEventListener('dblclick'")
        .expect("dblclick listener start");
    let click_handler = &html[click_start..dblclick_start];
    let detail_pos = click_handler
        .find("var detail = event.detail || 1;")
        .expect("detail read");
    let cancel_pos = click_handler
        .find("cancelPendingClick();")
        .expect("pending cancel");
    let even_pos = click_handler
        .find("if (detail % 2 === 0)")
        .expect("even branch");
    let posted_flag_pos = click_handler
        .find("fullscreenPostedFromClick = true;")
        .expect("even marks posted");
    let post_pos = click_handler.find("postFullscreen();").expect("even posts");
    let return_pos = click_handler.find("return;").expect("even returns");
    let odd_pos = click_handler
        .find("fullscreenPostedFromClick = false;")
        .expect("odd clears posted");
    let timer_pos = click_handler
        .find("setTimeout(function ()")
        .expect("odd arms timer");
    assert!(
        detail_pos < cancel_pos
            && cancel_pos < even_pos
            && even_pos < posted_flag_pos
            && posted_flag_pos < post_pos
            && post_pos < return_pos
            && return_pos < odd_pos
            && odd_pos < timer_pos,
        "even-detail double-click cancels/returns before arming play: {click_handler}"
    );
}

#[test]
fn embed_html_dblclick_fallback_only_posts_when_second_click_did_not() {
    let html = build_embed_html(
        "Sintel",
        "https://cdn.example.com/sintel.mp4",
        Some("video/mp4"),
    );
    let dblclick_start = html
        .find("el.addEventListener('dblclick'")
        .expect("dblclick listener start");
    let keydown_start = html
        .find("window.addEventListener('keydown'")
        .expect("keydown listener start");
    let handler = &html[dblclick_start..keydown_start];
    let cancel_pos = handler
        .find("cancelPendingClick();")
        .expect("dblclick cancels pending timer");
    let guard_pos = handler
        .find("if (fullscreenPostedFromClick)")
        .expect("dblclick checks posted guard");
    let clear_pos = handler
        .find("fullscreenPostedFromClick = false;")
        .expect("dblclick clears consumed guard");
    let return_pos = handler
        .find("return;")
        .expect("dblclick returns after consumed second click");
    let post_pos = handler
        .find("postFullscreen();")
        .expect("dblclick fallback posts");
    assert!(
        cancel_pos < guard_pos
            && guard_pos < clear_pos
            && clear_pos < return_pos
            && return_pos < post_pos,
        "dblclick fallback posts only when the second click did not: {handler}"
    );
}

#[test]
fn embed_html_exposes_polling_command_counters() {
    let html = build_embed_html(
        "Sintel",
        "https://cdn.example.com/sintel.mp4",
        Some("video/mp4"),
    );
    assert!(html.contains("var escSeq = 0;"), "escSeq init: {html}");
    assert!(html.contains("var fsSeq = 0;"), "fsSeq init: {html}");
    assert!(html.contains("var lastKey = '';"), "lastKey init: {html}");
    assert!(html.contains("esc: escSeq"), "state esc: {html}");
    assert!(html.contains("fs: fsSeq"), "state fs: {html}");
    assert!(html.contains("lastKey: lastKey"), "state lastKey: {html}");
    assert_eq!(
        html.matches("fsSeq++").count(),
        1,
        "single shared fsSeq increment: {html}"
    );
    assert_eq!(
        html.matches("postFullscreen();").count(),
        3,
        "click, dblclick fallback and f/F branches post fullscreen: {html}"
    );
    assert_eq!(
        html.matches("escSeq++").count(),
        1,
        "escSeq increments: {html}"
    );
    assert!(html.contains(IPC_BACK), "back IPC kept: {html}");
    assert!(html.contains(IPC_FULLSCREEN), "fullscreen IPC kept: {html}");
    assert!(
        html.contains("lastKey = event.key || '';"),
        "lastKey assignment: {html}"
    );
    let guard = html.find("'INPUT'").expect("input guard");
    let assign = html
        .find("lastKey = event.key")
        .expect("lastKey assignment");
    let escape = html.find("'Escape'").expect("Escape branch");
    assert!(
        guard < assign && assign < escape,
        "lastKey set after ignore check, before branches: {html}"
    );
    let hls = build_embed_html("Live", "https://cdn.example.com/live.m3u8", None);
    assert!(hls.contains("esc: escSeq"), "hls state esc missing");
    assert!(hls.contains("fs: fsSeq"), "hls state fs missing");
    assert!(hls.contains("lastKey"), "hls lastKey missing");
}

#[test]
fn embed_html_extra_shortcuts_both_layers_with_counters() {
    let html = build_embed_html(
        "Sintel",
        "https://cdn.example.com/sintel.mp4",
        Some("video/mp4"),
    );
    for needle in [
        "'ArrowUp'",
        "'ArrowDown'",
        "'<'",
        "'>'",
        "'n'",
        "'N'",
        "'p'",
        "'P'",
        "spdSeq",
        "nxtSeq",
        "prvSeq",
        "spd: spdSeq",
        "nxt: nxtSeq",
        "prv: prvSeq",
        IPC_SPEED_CYCLE,
        IPC_NEXT_EPISODE,
        IPC_PREV_EPISODE,
    ] {
        assert!(html.contains(needle), "missing {needle}: {html}");
    }
    assert_eq!(html.matches("spdSeq++").count(), 1, "spdSeq: {html}");
    assert_eq!(html.matches("nxtSeq++").count(), 1, "nxtSeq: {html}");
    assert_eq!(html.matches("prvSeq++").count(), 1, "prvSeq: {html}");
    assert!(html.contains("'1'"), "digit branch: {html}");
    assert!(html.contains("digitSeek"), "digit seek: {html}");
    let hls = build_embed_html("Live", "https://cdn.example.com/live.m3u8", None);
    assert!(hls.contains("spd: spdSeq"), "hls spd missing");
    assert!(hls.contains("nxt: nxtSeq"), "hls nxt missing");
    assert!(hls.contains(IPC_NEXT_EPISODE), "hls next IPC missing");
}

#[test]
fn embed_html_runtime_subtitle_source_bridge() {
    let html = build_embed_html(
        "Sintel",
        "https://cdn.example.com/sintel.mp4",
        Some("video/mp4"),
    );
    for needle in [
        "setSubtitleSource(url, enabled)",
        "subOrigTimes = null;",
        "el.querySelectorAll('track')",
        "existing[i].remove()",
        "document.createElement('track')",
        "track.kind = 'subtitles'",
        "track.label = 'Subtitles'",
        "track.src = src",
        "track.default = true",
        "track.addEventListener('load'",
        "applySubtitleMode()",
        "applySubStyle()",
        "var subSize = null;",
        "video::cue{font-size:",
    ] {
        assert!(html.contains(needle), "missing {needle}: {html}");
    }
    let hls = build_embed_html("Live", "https://cdn.example.com/live.m3u8", None);
    assert!(hls.contains("setSubtitleSource(url, enabled)"));
    assert!(hls.contains("applySubtitleMode()"));
}

#[test]
fn embed_html_ab_loop_bridge() {
    let html = build_embed_html(
        "Sintel",
        "https://cdn.example.com/sintel.mp4",
        Some("video/mp4"),
    );
    for needle in [
        "setLoop(a, b)",
        "clearLoop()",
        "loopA",
        "loopB",
        "el.currentTime >= loopB",
        "el.currentTime = loopA",
    ] {
        assert!(html.contains(needle), "missing {needle}: {html}");
    }
    let hls = build_embed_html("Live", "https://cdn.example.com/live.m3u8", None);
    assert!(hls.contains("setLoop(a, b)"), "hls setLoop missing");
}
