use super::*;

#[test]
fn embed_html_has_video_bridge_and_dataset() {
    let html = build_embed_html(
        "Sintel",
        "https://cdn.example.com/sintel.mp4?token=1&sig=2",
        Some("video/mp4"),
    );
    assert!(html.starts_with("<!DOCTYPE html>"));
    assert!(html.contains("background:#000"), "black background: {html}");
    assert!(html.contains("<video id=\"v\""), "video id: {html}");
    assert!(html.contains("playsinline"), "playsinline: {html}");
    assert!(html.contains("preload=\"metadata\""), "preload: {html}");
    assert!(
        html.contains(
            "<source src=\"https://cdn.example.com/sintel.mp4?token=1&amp;sig=2\" \
                 type=\"video/mp4\">"
        ),
        "source element: {html}"
    );
    assert!(html.contains("window.__vistora"), "bridge: {html}");
    for member in [
        "play()",
        "pause()",
        "loadSource(url, autoplay, token)",
        "seek(t)",
        "setCrop(crop)",
        "setVolume(v)",
        "toggleMute()",
        "ready()",
        "state()",
    ] {
        assert!(html.contains(member), "bridge member {member}: {html}");
    }
    assert!(html.contains("t: el.currentTime"), "state t: {html}");
    assert!(html.contains("d: isFinite(el.duration)"), "state d: {html}");
    assert!(html.contains("paused: el.paused"), "state paused: {html}");
    assert!(
        html.contains("buffered: bufferedEnd()"),
        "state buffered: {html}"
    );
    assert!(html.contains("error: el.error"), "state error: {html}");
    assert!(
        html.contains("errorMessage: el.error"),
        "state errorMessage: {html}"
    );
    assert!(html.contains("vw: el.videoWidth"), "state vw: {html}");
    assert!(
        html.contains("idle: Date.now() - lastActivity"),
        "state idle: {html}"
    );
    assert!(html.contains("vt: (el.videoTracks"), "state vt: {html}");
    assert!(html.contains("vol: el.volume"), "state vol: {html}");
    assert!(html.contains("muted: el.muted"), "state muted: {html}");
    assert!(html.contains("ended: el.ended"), "state ended: {html}");
    assert!(html.contains("rate: el.playbackRate"), "state rate: {html}");
    assert!(
        html.contains("st: sourceToken"),
        "state source token: {html}"
    );
    assert!(
        html.contains("rs: el.readyState"),
        "state readyState: {html}"
    );
    assert!(
        html.contains("sourceToken = Number(token) || 0"),
        "loadSource switches and tags source: {html}"
    );
    assert!(
        html.contains("el.load()"),
        "loadSource reloads the element: {html}"
    );
    for attribute in [
        "data-wx-ready=",
        "data-wx-time=",
        "data-wx-duration=",
        "data-wx-paused=",
        "data-wx-error=\"0\"",
        "data-wx-error-message=",
        "wxReady",
        "wxTime",
        "wxDuration",
        "wxPaused",
        "wxBuffered",
        "wxError",
        "wxErrorMessage",
    ] {
        assert!(html.contains(attribute), "dataset {attribute}: {html}");
    }
    assert!(html.contains("addEventListener"), "listeners: {html}");
    assert!(
        html.contains("addEventListener('error', sync, true)"),
        "capture error listener: {html}"
    );
    assert!(html.contains("'timeupdate'"), "timeupdate listener: {html}");
    assert!(
        html.contains("'loadedmetadata'"),
        "metadata listener: {html}"
    );
}

#[test]
fn embed_html_omits_type_hint_without_mime() {
    let html = build_embed_html("T", "https://cdn.example.com/a.webm", None);
    assert!(html.contains("<source src=\"https://cdn.example.com/a.webm\">"));
    assert!(!html.contains("type=\"video"), "no type hint: {html}");

    let blank = build_embed_html("T", "https://cdn.example.com/a.webm", Some("  "));
    assert!(
        !blank.contains("type=\"video"),
        "blank mime omitted: {blank}"
    );
}

#[test]
fn embed_html_includes_hls_only_for_m3u8() {
    let banner = "/*! hls.js 1.5.13 | Apache-2.0 | https://github.com/video-dev/hls.js */";
    let hls = build_embed_html(
        "Live",
        "https://cdn.example.com/live.m3u8?sig=1",
        Some("application/vnd.apple.mpegurl"),
    );
    assert!(
        hls.contains("<script>/*! hls.js 1.5.13"),
        "inline hls.js banner missing"
    );
    assert!(hls.contains(banner), "hls.js version banner missing");
    assert!(
        hls.contains("r||self).Hls=i()}"),
        "inline hls.js bundle missing"
    );
    assert!(
        !hls.contains("<script src="),
        "external script tag present on HLS page"
    );
    assert!(
        !hls.contains("cdnjs.cloudflare.com"),
        "cdnjs reference present on HLS page"
    );
    assert!(hls.contains("window.Hls"), "Hls bootstrap missing");
    assert!(hls.contains("loadSource(sourceUrl)"), "loadSource missing");
    assert!(hls.contains("attachMedia(el)"), "attachMedia missing");
    assert!(
        hls.contains("canPlayType('application/vnd.apple.mpegurl')"),
        "native fallback missing"
    );
    assert!(!hls.contains("<source"), "no <source> under hls.js");

    let by_mime = build_embed_html(
        "Live",
        "https://cdn.example.com/live",
        Some("application/vnd.apple.mpegurl"),
    );
    assert!(
        by_mime.contains(banner),
        "hls by mime missing inline bundle"
    );
    assert!(
        !by_mime.contains("<script src="),
        "hls by mime has external script tag"
    );
    assert!(!by_mime.contains("<source"), "hls by mime has no source");

    for (url, mime) in [
        ("https://cdn.example.com/a.mp4", Some("video/mp4")),
        ("https://cdn.example.com/a.webm", None),
        ("https://cdn.example.com/a.mkv", Some("video/x-matroska")),
    ] {
        let html = build_embed_html("T", url, mime);
        assert!(!html.contains(banner), "no hls.js bundle for {url}");
        assert!(!html.contains("window.Hls"), "no Hls for {url}");
        assert!(
            !html.contains("loadSource(sourceUrl)"),
            "no HLS bootstrap for {url}"
        );
        assert!(
            !html.contains("<script src="),
            "no external script for {url}"
        );
    }
}

#[test]
fn embed_html_escapes_title_and_url_markup() {
    let html = build_embed_html(
        "\"><script>alert(1)</script>",
        "https://cdn.example.com/a.mp4?q=\"x>&y=<z>",
        Some("video/mp4"),
    );
    assert!(
        html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"),
        "escaped title: {html}"
    );
    assert!(
        !html.contains("<script>alert(1)</script>"),
        "title breakout: {html}"
    );
    assert!(!html.contains("\"><script>"), "attr breakout: {html}");
    assert!(
        html.contains("a.mp4?q=&quot;x&gt;&amp;y=&lt;z&gt;"),
        "escaped src attr: {html}"
    );
}

#[test]
fn embed_html_escapes_js_string_for_hls() {
    let url = "https://cdn.example.com/live.m3u8?x=\"</script><script>alert(1)</script>";
    let html = build_embed_html("T", url, None);
    let has_bundle = html.contains("<script>/*! hls.js 1.5.13");
    let has_escaped_close = html.contains("\\u003c/script\\u003e");
    let has_escaped_quote = html.contains("\\\"");
    let has_breakout = html.contains("</script><script>alert(1)");
    assert!(has_bundle, "inline hls.js bundle missing");
    assert!(has_escaped_close, "source URL `<` not escaped in JS string");
    assert!(
        has_escaped_quote,
        "source URL quote not escaped in JS string"
    );
    assert!(!has_breakout, "source URL broke out of inline script");
}

#[test]
fn embed_html_tolerates_empty_source() {
    let html = build_embed_html("T", "   ", None);
    assert!(!html.contains("<source"), "no source element: {html}");
    assert!(
        html.contains("window.__vistora"),
        "bridge still present: {html}"
    );
}

#[test]
fn embed_html_bridge_exposes_speed_and_audio_track_api() {
    let html = build_embed_html("Sintel", "https://cdn.example.com/sintel.mp4", None);
    for member in ["setSpeed(r)", "selectAudioTrack(i)", "el.playbackRate"] {
        assert!(html.contains(member), "bridge member {member}: {html}");
    }
    assert!(
        html.contains("Math.min(Math.max(n, 0.25), 4)"),
        "speed clamp: {html}"
    );
    assert!(
        html.contains("typeof el.audioTracks !== 'undefined'"),
        "audioTracks feature-detect: {html}"
    );
    assert!(html.contains("ac:"), "state audio count: {html}");
    assert!(html.contains("aa:"), "state audio active: {html}");
    assert!(html.contains("enabled"), "enabled flags: {html}");
    assert!(
        html.contains("typeof el.audioTracks === 'undefined'"),
        "selectAudioTrack guard: {html}"
    );
    let hls = build_embed_html("Live", "https://cdn.example.com/live.m3u8", None);
    assert!(hls.contains("setSpeed(r)"), "hls setSpeed missing");
    assert!(hls.contains("ac:"), "hls audio count missing");
}

#[test]
fn embed_html_video_fits_its_actual_player_surface() {
    let html = build_embed_html(
        "Sintel",
        "https://cdn.example.com/sintel.mp4",
        Some("video/mp4"),
    );
    assert!(
        html.contains(
            "video{display:block;width:100%;height:100%;object-fit:contain;background:#000;outline:none}"
        ),
        "video fills and contains within the WebView surface: {html}"
    );
    for forbidden in ["wx-fs-fill", "setViewportFill", "--wx-fs-height"] {
        assert!(
            !html.contains(forbidden),
            "player HTML must not pin the video past its surface ({forbidden}): {html}"
        );
    }
    let hls = build_embed_html("Live", "https://cdn.example.com/live.m3u8", None);
    assert!(
        hls.contains("object-fit:contain"),
        "hls video fits its surface"
    );
    assert!(
        !hls.contains("wx-fs-fill") && !hls.contains("setViewportFill"),
        "hls code omits viewport-fill overrides"
    );
}

#[test]
fn embed_html_crops_detected_baked_bars_without_overflowing_the_surface() {
    let html = build_embed_html(
        "The O.C.",
        "https://cdn.example.com/the-oc.mp4",
        Some("video/mp4"),
    );
    assert!(
        html.contains("html,body{margin:0;width:100%;height:100%;overflow:hidden;background:#000}"),
        "page clips the cropped video inside its surface: {html}"
    );
    for expected in [
        "function applyCropLayout()",
        "function positionCroppedNode(node, vw, vh)",
        "var cropRect = null;",
        "node.style.objectFit = 'fill'",
        "el.addEventListener('resize', applyCropLayout)",
        "window.addEventListener('resize', applyCropLayout)",
        "setCrop(crop)",
        "cropRect = next",
        "applyCropLayout();",
    ] {
        assert!(html.contains(expected), "crop behavior {expected}: {html}");
    }
    assert!(
        html.contains("var activeAspect = (vw * fw) / (vh * fh);"),
        "crop layout preserves the active display aspect: {html}"
    );
}

#[test]
fn embed_html_includes_webview_seek_preview_card_and_bridge() {
    let html = build_embed_html(
        "Sintel",
        "https://cdn.example.com/sintel.mp4?token=1&sig=2",
        Some("video/mp4"),
    );
    for expected in [
        "<canvas id=\"wx-freeze\" aria-hidden=\"true\"></canvas>",
        "id=\"wx-preview\" class=\"compact\" aria-hidden=\"true\"",
        "<video id=\"wx-preview-video\" muted playsinline preload=\"auto\"></video>",
        "<div id=\"wx-preview-label\"></div>",
        "#wx-preview{position:fixed",
        "pointer-events:none",
        "background:#14110e",
        "border:1px solid rgba(245,239,230,.18)",
        "#wx-preview.compact{border-radius:999px}",
        "#wx-preview.compact #wx-preview-video{",
        "#wx-preview-label{",
        "preview(spec)",
        "var pvWanted = null;",
        "var pvSeeking = false;",
        "var pvHaveFrame = false;",
        "var pvSource = '';",
        "var pvHls = null;",
        "var cropRect = null;",
        "function previewSource()",
        "function isSingleUseStream(src)",
        "isSingleUseStream(src)",
        "function resetPreviewSource()",
        "function attachPreviewSource()",
        "function positionPreview()",
        "positionPreview();",
        "function seekPreview()",
        "function captureFreeze()",
        "function hideFreeze()",
        "freezeCtx.drawImage(el, 0, 0, cw, ch)",
        "captureFreeze();",
        "pvCard.classList.remove('compact')",
        "pvCard.classList.add('compact')",
        "pvCard.style.display = 'none'",
        "pvCard.style.display = 'block'",
        "pv.currentTime = target",
        "if (!spec || !isFinite(want))",
    ] {
        assert!(html.contains(expected), "preview {expected}: {html}");
    }
    assert_eq!(
        html.matches("id=\"v\"").count(),
        1,
        "preview must not duplicate the main video id: {html}"
    );
    assert_eq!(
        html.matches("<video ").count(),
        2,
        "page has the main video and one muted preview video: {html}"
    );
    let hls = build_embed_html("Live", "https://cdn.example.com/live.m3u8", None);
    assert!(
        hls.contains("id=\"wx-preview\""),
        "hls page includes preview card: {hls}"
    );
    assert!(
        hls.contains("window.Hls"),
        "hls bootstrap remains present: {hls}"
    );
    assert!(
        hls.contains("loadSource(sourceUrl)"),
        "hls bootstrap loadSource remains present: {hls}"
    );
    assert!(
        hls.contains("pvHls.loadSource(src)"),
        "preview attaches its own hls instance: {hls}"
    );
}

#[test]
fn embed_html_bridge_lifts_subtitle_cues_above_controls_inset() {
    let html = build_embed_html(
        "Sintel",
        "https://cdn.example.com/sintel.mp4",
        Some("video/mp4"),
    );
    for expected in [
        ":root{--wx-controls-inset:0px}",
        "video::-webkit-media-text-track-container{",
        "-webkit-transform:translateY(calc(-1 * var(--wx-controls-inset,0px)))",
        "transform:translateY(calc(-1 * var(--wx-controls-inset,0px)))",
        "var controlsInset = 0;",
        "setControlsInset(px)",
        "if (!isFinite(n) || n < 0) { n = 0; }",
        "document.documentElement.style.setProperty('--wx-controls-inset', controlsInset + 'px')",
    ] {
        assert!(
            html.contains(expected),
            "controls inset behavior {expected}: {html}"
        );
    }
    let hls = build_embed_html("Live", "https://cdn.example.com/live.m3u8", None);
    assert!(
        hls.contains("setControlsInset(px)"),
        "hls bridge includes controls inset: {hls}"
    );
}

#[test]
fn embed_html_requests_cors_only_for_single_use_progressive_streams() {
    let direct = build_embed_html(
        "Sintel",
        "http://127.0.0.1:3347/p/token/1/sintel.mp4",
        Some("video/mp4"),
    );
    assert!(
        !direct.contains("crossorigin=\"anonymous\""),
        "direct range-proxied page keeps default media fetch: {direct}"
    );
    let progressive = build_embed_html(
        "Progressive",
        "http://127.0.0.1:3347/s/token/stream.mp4",
        Some("video/mp4"),
    );
    assert!(
        progressive
            .contains("<video id=\"v\" playsinline preload=\"metadata\" crossorigin=\"anonymous\""),
        "single-use progressive page requests CORS for frame capture: {progressive}"
    );
}

#[test]
fn embed_html_includes_floating_menu_style_and_markup() {
    let html = build_embed_html(
        "Sintel",
        "https://cdn.example.com/sintel.mp4",
        Some("video/mp4"),
    );
    for expected in [
        "#wx-menu-backdrop{position:fixed;inset:0;z-index:2147483600;display:none;background:transparent}",
        "#wx-menu-backdrop.open{display:block}",
        "#wx-menu{position:fixed;right:16px;bottom:calc(var(--wx-controls-inset,0px) + 8px);width:min(320px,calc(100vw - 24px));max-height:min(420px,calc(100vh - var(--wx-controls-inset,0px) - 24px));overflow-y:auto;box-sizing:border-box;z-index:2147483601;display:none;background:#14110e;border:1px solid rgba(245,239,230,.14);border-radius:14px;box-shadow:0 16px 48px rgba(0,0,0,.55);color:#f5efe6;font:13px/1.4 system-ui,-apple-system,\"Manrope\",sans-serif;padding:8px}",
        "#wx-menu.open{display:block;animation:wxMenuIn 100ms ease-out}",
        "@media (prefers-reduced-motion:reduce){#wx-menu.open{animation:none}}",
        "#wx-menu .wx-menu-badge{",
        "background:rgba(242,169,59,.14);color:#f2a93b",
        "#wx-menu .wx-menu-row.selected{background:rgba(242,169,59,.12)}",
        "outline:2px solid #f2a93b",
        "#wx-menu .wx-menu-action:disabled{opacity:.45;cursor:default}",
        "#wx-menu .wx-menu-close{",
        "width:28px;height:28px",
        "stroke=\"currentColor\"",
    ] {
        assert!(html.contains(expected), "menu style {expected}: {html}");
    }
    for expected in [
        "id=\"wx-menu-backdrop\"",
        "id=\"wx-menu\"",
        "id=\"player-tracks-panel\"",
        "role=\"dialog\" aria-modal=\"false\" aria-label=\"Audio &amp; subtitles\"",
        ">Audio &amp; subtitles</h2>",
        "id=\"player-tracks-close\"",
        "aria-label=\"Close audio &amp; subtitles\"",
        "id=\"player-cycle-audio-track\"",
        "aria-label=\"Audio track\"",
        "id=\"player-audio-default\"",
        "aria-label=\"Default audio track\"",
        "id=\"player-toggle-subtitles\"",
        "id=\"player-subtitles-state\"",
        "aria-label=\"Subtitles earlier (0.1s)\"",
        "aria-label=\"Subtitles later (0.1s)\"",
        "id=\"player-sub-offset-earlier\"",
        "id=\"player-sub-offset-later\"",
        "id=\"player-sub-size\"",
        "aria-label=\"Subtitle size\"",
        "id=\"player-subtitles-unavailable\"",
        "aria-label=\"No subtitles for this video.\"",
        "id=\"player-subtitle-note\"",
        "id=\"player-subtitle-capability-note\"",
        "Subtitle style and a second track need the native player.",
        "id=\"player-load-subtitle\"",
        "aria-label=\"Load subtitle file\"",
        "Load subtitle file…",
        "SRT, VTT, ASS, SSA, or SUB",
        "id=\"player-options-panel\"",
        "role=\"dialog\" aria-modal=\"false\" aria-label=\"Playback options\"",
        ">Playback options</h2>",
        "id=\"player-options-close\"",
        "aria-label=\"Close playback options\"",
        ">A–B loop<",
        "id=\"player-loop-set-a\"",
        "aria-label=\"Set loop A\"",
        "id=\"player-loop-set-b\"",
        "aria-label=\"Set loop B\"",
        "id=\"player-loop-clear\"",
        "aria-label=\"Clear loop\"",
        "id=\"player-loop-status\"",
        "Set A, then B, to repeat a section.",
        "id=\"player-chapter-list\"",
        "role=\"dialog\" aria-modal=\"false\" aria-label=\"Chapters\"",
        ">Chapters</h2>",
        "id=\"player-chapters-count\"",
        "id=\"player-chapters-close\"",
        "aria-label=\"Close chapters\"",
        "id=\"player-chapters-rows\"",
    ] {
        assert!(html.contains(expected), "menu markup {expected}: {html}");
    }
    for unsupported in [
        "player-sub-text-color",
        "player-sub-background",
        "player-sub-position",
        "player-sub-outline",
        "player-sub-shadow",
        "player-sub-ass-override",
        "player-sub-style-reset",
        "player-secondary-subtitle-off",
        "player-secondary-subtitle-track-",
    ] {
        assert!(
            !html.contains(unsupported),
            "WebView menu must not fake unsupported style/secondary control {unsupported}"
        );
    }
}

#[test]
fn embed_html_includes_floating_menu_script_contract() {
    let html = build_embed_html(
        "Sintel",
        "https://cdn.example.com/sintel.mp4",
        Some("video/mp4"),
    );
    for expected in [
        "function createPlayerMenu()",
        "var playerMenu = createPlayerMenu();",
        "window.__vistora.setMenu = playerMenu.setMenu;",
        "window.__vistora.setMenuAnchor = playerMenu.setMenuAnchor;",
        "return { setMenu, setMenuAnchor, handleEscape, pendingEvents };",
        "function pendingEvents()",
        "function setMenu(model)",
        "function setMenuAnchor(center)",
        "function positionMenu()",
        "panel.style.left = left + 'px';",
        "panel.style.right = 'auto';",
        "window.addEventListener('resize', positionMenu);",
        "var key = model ? JSON.stringify(model) : 'null';",
        "if (key === menuKey) { return; }",
        "window.__vistora = {",
        "function renderMenu()",
        "function renderTracksMenu(model)",
        "function renderOptionsMenu(model)",
        "function renderChaptersMenu(model)",
        "function applyChapterCurrent(model, count)",
        "var current = (model && typeof model.current_chapter === 'number' && isFinite(model.current_chapter)) ? model.current_chapter : -1;",
        "row.classList.add('current'); row.setAttribute('aria-current', 'true');",
        "applyChapterCurrent(model, chapters.length);",
        "var menuSeq = 0;",
        "var menuEvents = [];",
        "function queueMenuAction(action)",
        "menuSeq += 1;",
        "menuEvents.push([menuSeq, String(action)]);",
        "if (menuEvents.length > 32) {",
        "menuEvents.splice(0, menuEvents.length - 32);",
        "me: playerMenu.pendingEvents(),",
        "node.addEventListener('click', function () { queueMenuAction(action); });",
        "bindMenuAction('player-tracks-close', 'close')",
        "bindMenuAction('player-options-close', 'close')",
        "bindMenuAction('player-chapters-close', 'close')",
        "bindMenuAction('player-cycle-audio-track', 'cycle_audio_track')",
        "bindMenuAction('player-toggle-subtitles', 'toggle_subtitles')",
        "bindMenuAction('player-sub-offset-earlier', 'sub_offset_earlier')",
        "bindMenuAction('player-sub-offset-later', 'sub_offset_later')",
        "bindMenuAction('player-sub-size', 'cycle_subtitle_size')",
        "bindMenuAction('player-load-subtitle', 'load_subtitle')",
        "bindMenuAction('player-loop-set-a', 'loop_set_a')",
        "bindMenuAction('player-loop-set-b', 'loop_set_b')",
        "bindMenuAction('player-loop-clear', 'loop_clear')",
        "queueMenuAction('chapter:' + start)",
        "menuBackdrop.addEventListener('click', function () { queueMenuAction('close'); });",
        "if (target && target.tagName === 'BUTTON' && (event.key === ' ' || event.key === 'Enter')) { return; }",
        "if (playerMenu.handleEscape()) { return; }",
        "function handleEscape()",
        "queueMenuAction('close');",
        "document.createElement('button')",
        "document.createElement('span')",
        "document.createElementNS(ns, 'svg')",
        "title.textContent = titleText;",
        "noteEl.textContent = String(note);",
        "node.textContent = text;",
        "row.setAttribute('aria-label', timeLabel + ' ' + titleText);",
    ] {
        assert!(html.contains(expected), "menu script {expected}: {html}");
    }
    let factory_start = html
        .find("function createPlayerMenu()")
        .expect("menu factory definition");
    let factory_end = html
        .find("var playerMenu = createPlayerMenu();")
        .expect("menu factory invocation");
    let factory = &html[factory_start..factory_end];
    for forbidden in ["postToHost", "sync(", "el.currentTime", "menuHandleEscape"] {
        assert!(
            !factory.contains(forbidden),
            "menu factory must stay self-contained ({forbidden})"
        );
    }
    for forbidden in [
        "innerHTML",
        "vistora-menu:",
        "postMenuAction",
        "findMenuChapter",
        "updateMenuHighlight",
        "menuCurrentTime",
        "['timeupdate', 'seeked']",
        "me: menuEvents",
    ] {
        assert!(
            !html.contains(forbidden),
            "menu contract forbids {forbidden}: {html}"
        );
    }
    assert!(
        html.contains("if (playerMenu.handleEscape()) { return; }\n      escSeq++;"),
        "Escape closes the menu before the back IPC: {html}"
    );
}

#[test]
fn escapers_cover_quotes_controls_and_script_breakout() {
    assert_eq!(
        escape_html_text("<a href=\"x\">&'</a>"),
        "&lt;a href=&quot;x&quot;&gt;&amp;&#39;&lt;/a&gt;"
    );
    assert_eq!(escape_html_attr("a\nb\tc\rd"), "a&#10;b&#9;c&#13;d");
    assert_eq!(
        escape_js_string("a\"b\\c</script>\n\t&"),
        "a\\\"b\\\\c\\u003c/script\\u003e\\n\\t\\u0026"
    );
    assert_eq!(escape_js_string("\u{2028}\u{0001}"), "\\u2028\\u0001");
}

#[test]
fn embed_html_includes_no_vpn_overlay_contract() {
    let html = build_embed_html(
        "Sintel",
        "https://cdn.example.com/sintel.mp4",
        Some("video/mp4"),
    );
    for expected in [
        "#wx-no-vpn{",
        "#wx-no-vpn.open{display:inline-flex}",
        "<div id=\"wx-no-vpn\" role=\"status\" aria-label=\"No VPN\">No VPN</div>",
        "setNoVpnOverlay(visible)",
        "badge.classList.add('open')",
        "badge.classList.remove('open')",
    ] {
        assert!(html.contains(expected), "no-vpn overlay {expected}: {html}");
    }
}
