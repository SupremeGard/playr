use std::fmt::Write as _;

use super::embed_menu::{MENU_MARKUP, MENU_SCRIPT, MENU_STYLE};
use super::escape::{escape_html_attr, escape_html_text, escape_js_string};
use super::{
    HLS_BANNER, HLS_BUNDLE, SubtitleTrack, clamp_subtitle_size_percent, container_extension,
};

const fn embed_html_capacity(hls: bool) -> usize {
    if hls {
        HLS_BUNDLE.len()
            + HLS_BANNER.len()
            + BRIDGE_SCRIPT_PREFIX.len()
            + MENU_STYLE.len()
            + MENU_MARKUP.len()
            + MENU_SCRIPT.len()
            + BRIDGE_SCRIPT_RUNTIME.len()
            + BRIDGE_SCRIPT_SUFFIX.len()
            + HLS_BOOTSTRAP_PREFIX.len()
            + HLS_BOOTSTRAP_SUFFIX.len()
            + 2048
    } else {
        2048 + MENU_STYLE.len() + MENU_MARKUP.len() + MENU_SCRIPT.len()
    }
}

#[must_use]
pub(crate) fn build_embed_html_with_subtitles(
    title: &str,
    source_url: &str,
    mime: Option<&str>,
    subtitle: Option<&SubtitleTrack>,
) -> String {
    let source = source_url.trim();
    let mime = mime.map(str::trim).filter(|value| !value.is_empty());
    let hls = is_hls_source(source, mime);

    let mut html = String::with_capacity(embed_html_capacity(hls));
    html.push_str(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>",
    );
    html.push_str(&escape_html_text(title));
    html.push_str(
        "</title>\n<style>\
         html,body{margin:0;width:100%;height:100%;overflow:hidden;background:#000}\
         video{display:block;width:100%;height:100%;object-fit:contain;background:#000;outline:none}\
         :root{--wx-controls-inset:0px}\
         video::-webkit-media-text-track-container{\
         -webkit-transform:translateY(calc(-1 * var(--wx-controls-inset,0px)));\
         transform:translateY(calc(-1 * var(--wx-controls-inset,0px)))}\
         #wx-no-vpn{position:fixed;top:12px;left:12px;z-index:2147483599;display:none;\
         align-items:center;justify-content:center;box-sizing:border-box;padding:2px 8px;\
         border:1px solid rgba(248,113,113,.5);border-radius:999px;\
         background:rgba(248,113,113,.18);color:#f87171;\
         font:600 12px/1.4 system-ui,-apple-system,\"Manrope\",sans-serif;\
         pointer-events:none;white-space:nowrap}\
         #wx-no-vpn.open{display:inline-flex}",
    );
    html.push_str(SEEK_PREVIEW_STYLE);
    html.push_str(MENU_STYLE);
    html.push_str("</style>\n");
    if let Some(track) = subtitle {
        let percent = clamp_subtitle_size_percent(track.size_percent);
        let _ = writeln!(
            html,
            "<style id=\"wx-sub-style\">video::cue{{font-size:{percent}%;\
             background:rgba(0,0,0,0.75);color:#fff}}</style>"
        );
    }
    if hls {
        html.push_str("<script>");
        html.push_str(HLS_BANNER);
        html.push_str(HLS_BUNDLE);
        html.push_str("</script>\n");
    }
    html.push_str(
        "</head>\n<body>\n\
         <div id=\"wx-no-vpn\" role=\"status\" aria-label=\"No VPN\">No VPN</div>\n\
         <video id=\"v\" playsinline preload=\"metadata\"",
    );
    if is_progressive_stream_url(source) {
        html.push_str(" crossorigin=\"anonymous\"");
    }
    html.push_str(
        " data-wx-ready=\"false\" data-wx-time=\"0\" data-wx-duration=\"0\" \
         data-wx-paused=\"true\" data-wx-buffered=\"0\" data-wx-error=\"0\" \
         data-wx-error-message=\"\">",
    );
    if !hls && !source.is_empty() {
        let _ = write!(html, "<source src=\"{}\"", escape_html_attr(source));
        if let Some(mime) = mime {
            let _ = write!(html, " type=\"{}\"", escape_html_attr(mime));
        }
        html.push('>');
    }
    if let Some(track) = subtitle {
        let label = track
            .label
            .as_deref()
            .map(str::trim)
            .filter(|label| !label.is_empty())
            .unwrap_or("Subtitles");
        let _ = write!(
            html,
            "<track kind=\"subtitles\" src=\"{}\"",
            escape_html_attr(track.src.trim())
        );
        if let Some(lang) = track
            .lang
            .as_deref()
            .map(str::trim)
            .filter(|lang| !lang.is_empty())
        {
            let _ = write!(html, " srclang=\"{}\"", escape_html_attr(lang));
        }
        let _ = write!(html, " label=\"{}\" default>", escape_html_attr(label));
    }
    html.push_str("</video>\n");
    html.push_str(SEEK_PREVIEW_MARKUP);
    html.push_str(MENU_MARKUP);
    html.push_str(BRIDGE_SCRIPT_PREFIX);
    html.push_str(MENU_SCRIPT);
    html.push_str("  var playerMenu = createPlayerMenu();\n");
    html.push_str(BRIDGE_SCRIPT_RUNTIME);
    html.push_str("  window.__vistora.setMenu = playerMenu.setMenu;\n");
    html.push_str("  window.__vistora.setMenuAnchor = playerMenu.setMenuAnchor;\n");
    if hls {
        html.push_str(HLS_BOOTSTRAP_PREFIX);
        html.push_str(&escape_js_string(source));
        html.push_str(HLS_BOOTSTRAP_SUFFIX);
    }
    html.push_str(BRIDGE_SCRIPT_SUFFIX);
    html
}

const SEEK_PREVIEW_STYLE: &str = "\
#wx-freeze{position:absolute;left:0;top:0;width:100%;height:100%;object-fit:contain;background:#000;display:none;pointer-events:none;z-index:5}\
#wx-preview{position:fixed;z-index:2147483647;display:none;box-sizing:border-box;max-width:calc(100% - 16px);pointer-events:none;background:#14110e;border:1px solid rgba(245,239,230,.18);border-radius:12px;overflow:hidden;box-shadow:0 12px 32px rgba(0,0,0,.55)}\
#wx-preview.compact{border-radius:999px}\
#wx-preview-video{display:block;width:100%;height:auto;aspect-ratio:16/9;object-fit:contain;background:#000}\
#wx-preview.compact #wx-preview-video{position:absolute;left:-10000px;top:0;width:240px;opacity:0}\
#wx-preview-label{box-sizing:border-box;width:100%;max-width:100%;padding:6px 10px;color:#f5efe6;font:600 13px/1.3 system-ui,-apple-system,sans-serif;text-align:center;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}\
#wx-preview.compact #wx-preview-label{width:auto;padding:6px 14px}";

const SEEK_PREVIEW_MARKUP: &str = "\
<canvas id=\"wx-freeze\" aria-hidden=\"true\"></canvas>\
<div id=\"wx-preview\" class=\"compact\" aria-hidden=\"true\">\
<video id=\"wx-preview-video\" muted playsinline preload=\"auto\"></video>\
<div id=\"wx-preview-label\"></div></div>\n";

const BRIDGE_SCRIPT_PREFIX: &str = r"<script>
(function () {
  var el = document.getElementById('v');
  var pvCard = document.getElementById('wx-preview');
  var pv = document.getElementById('wx-preview-video');
  var pvLabel = document.getElementById('wx-preview-label');
  var freeze = document.getElementById('wx-freeze');
  var freezeCtx = freeze && freeze.getContext ? freeze.getContext('2d') : null;
  var pvWanted = null;
  var pvFraction = 0;
  var pvSeeking = false;
  var pvHaveFrame = false;
  var pvSource = '';
  var pvHls = null;
  var cropRect = null;
  function previewSource() {
    if (typeof sourceUrl !== 'undefined' && sourceUrl) { return sourceUrl; }
    var sourceEl = el.querySelector('source');
    if (sourceEl && sourceEl.src) { return sourceEl.src; }
    if (el.currentSrc && el.currentSrc.indexOf('blob:') !== 0) { return el.currentSrc; }
    return el.src || '';
  }
  function isSingleUseStream(src) {
    return /^https?:\/\/(?:127\.0\.0\.1|localhost):\d+\/s\/[^/?#]+\/stream\.[^/?#]+/i.test(src);
  }
  function resetPreviewSource() {
    if (pvHls) {
      try { pvHls.destroy(); } catch (e) {}
      pvHls = null;
    }
    if (!pv) {
      pvSource = '';
      pvHaveFrame = false;
      pvSeeking = false;
      return;
    }
    try {
      pv.pause();
      pv.removeAttribute('src');
      pv.load();
    } catch (e) {}
    pvSource = '';
    pvHaveFrame = false;
    pvSeeking = false;
  }
  function attachPreviewSource() {
    if (!pv) { return false; }
    var src = previewSource();
    if (!src) { return false; }
    if (isSingleUseStream(src)) {
      if (pvSource) { resetPreviewSource(); }
      return false;
    }
    if (src === pvSource) { return true; }
    resetPreviewSource();
    pv.muted = true;
    pv.playsInline = true;
    pv.preload = 'auto';
    var hlsCtor = window['Hls'];
    if (typeof sourceUrl !== 'undefined' && sourceUrl && hlsCtor &&
        typeof hlsCtor.isSupported === 'function' && hlsCtor.isSupported()) {
      try {
        pvHls = new hlsCtor();
        pvHls.loadSource(src);
        pvHls.attachMedia(pv);
      } catch (e) {
        pvHls = null;
        pv.src = src;
      }
    } else {
      pv.src = src;
    }
    pvSource = src;
    return true;
  }
  function positionPreview() {
    if (!pvCard) { return; }
    var W = document.documentElement.clientWidth || window.innerWidth || 0;
    var maxW = Math.min(240, Math.max(120, W - 16));
    pvCard.style.width = pvHaveFrame ? maxW + 'px' : '';
    var cardW = pvCard.offsetWidth || maxW;
    var anchor = 16 + pvFraction * Math.max(0, W - 32);
    var left = Math.min(Math.max(anchor - cardW / 2, 8), Math.max(8, W - cardW - 8));
    pvCard.style.left = left + 'px';
  }
  function previewTarget() {
    var target = (pvWanted === null || pvWanted === undefined) ? 0 : Math.max(0, Number(pvWanted));
    if (!isFinite(target)) { target = 0; }
    if (isFinite(pv.duration) && pv.duration > 0) {
      target = Math.min(target, Math.max(0, pv.duration - 0.05));
    }
    return target;
  }
  function markPreviewFrame() {
    pvHaveFrame = true;
    if (pvCard) {
      pvCard.classList.remove('compact');
      positionPreview();
    }
  }
  function seekPreview() {
    if (!pv || pvWanted === null || pv.readyState < 1) { return; }
    if (pvSeeking) { return; }
    var target = previewTarget();
    var current = pv.currentTime || 0;
    if (Math.abs(current - target) < 0.04) {
      if (pv.readyState >= 2) { markPreviewFrame(); }
      return;
    }
    pvSeeking = true;
    try {
      pv.currentTime = target;
    } catch (e) {
      pvSeeking = false;
      if (pvCard) {
        pvCard.classList.add('compact');
        positionPreview();
      }
    }
  }
  if (pv) {
    ['loadedmetadata', 'durationchange', 'canplay'].forEach(function (name) {
      pv.addEventListener(name, function () {
        if (pvWanted !== null) { seekPreview(); }
      });
    });
    pv.addEventListener('seeked', function () {
      pvSeeking = false;
      if (pvWanted === null) { return; }
      if (Math.abs((pv.currentTime || 0) - previewTarget()) > 0.05) {
        seekPreview();
      } else {
        markPreviewFrame();
      }
    });
    pv.addEventListener('error', function () {
      pvSeeking = false;
      pvHaveFrame = false;
      if (pvCard) {
        pvCard.classList.add('compact');
        positionPreview();
      }
    });
  }
  function hideFreeze() {
    if (freeze) { freeze.style.display = 'none'; }
  }
  function captureFreeze() {
    if (!freeze || !freezeCtx || el.readyState < 2) { return; }
    var vw = el.videoWidth || 0;
    var vh = el.videoHeight || 0;
    if (!(vw > 0 && vh > 0)) { return; }
    var scale = Math.min(1, 960 / Math.max(vw, vh));
    var cw = Math.max(1, Math.round(vw * scale));
    var ch = Math.max(1, Math.round(vh * scale));
    if (freeze.width !== cw) { freeze.width = cw; }
    if (freeze.height !== ch) { freeze.height = ch; }
    try {
      freezeCtx.drawImage(el, 0, 0, cw, ch);
      freeze.style.display = 'block';
      positionCroppedNode(freeze, cw, ch);
    } catch (e) {
      freeze.style.display = 'none';
    }
  }
  ['loadeddata', 'canplay', 'playing'].forEach(function (name) {
    el.addEventListener(name, function () {
      if (el.readyState >= 2) { hideFreeze(); }
    });
  });
  el.addEventListener('error', hideFreeze);
  function positionCroppedNode(node, vw, vh) {
    if (!node) { return; }
    if (!cropRect) {
      node.style.position = '';
      node.style.left = '';
      node.style.top = '';
      node.style.width = '';
      node.style.height = '';
      node.style.objectFit = '';
      return;
    }
    var W = document.documentElement.clientWidth || window.innerWidth || 0;
    var H = document.documentElement.clientHeight || window.innerHeight || 0;
    if (!(vw > 0 && vh > 0 && W > 0 && H > 0)) { return; }
    var fw = Math.max(0.001, 1 - cropRect.l - cropRect.r);
    var fh = Math.max(0.001, 1 - cropRect.t - cropRect.b);
    var activeAspect = (vw * fw) / (vh * fh);
    var aw = W;
    var ah = W / activeAspect;
    if (ah > H) { ah = H; aw = H * activeAspect; }
    var frameW = aw / fw;
    var frameH = ah / fh;
    node.style.position = 'absolute';
    node.style.width = frameW + 'px';
    node.style.height = frameH + 'px';
    node.style.left = ((W - aw) * 0.5 - cropRect.l * frameW) + 'px';
    node.style.top = ((H - ah) * 0.5 - cropRect.t * frameH) + 'px';
    node.style.objectFit = 'fill';
  }
  function applyCropLayout() {
    positionCroppedNode(el, el.videoWidth || 0, el.videoHeight || 0);
    positionCroppedNode(freeze, freeze ? freeze.width : 0, freeze ? freeze.height : 0);
  }
  function bufferedEnd() {
    try {
      if (el.buffered && el.buffered.length > 0) {
        return el.buffered.end(el.buffered.length - 1) || 0;
      }
    } catch (e) {}
    return 0;
  }
  var lastActivity = Date.now();
  var escSeq = 0;
  var fsSeq = 0;
  var spdSeq = 0;
  var nxtSeq = 0;
  var prvSeq = 0;
  var lastKey = '';
  var sourceToken = 0;
  ['mousemove', 'touchstart', 'keydown'].forEach(function (name) {
    window.addEventListener(name, function () { lastActivity = Date.now(); }, true);
  });
  function sync() {
    el.dataset.wxReady = el.readyState >= 1 ? 'true' : 'false';
    el.dataset.wxTime = String(el.currentTime || 0);
    el.dataset.wxDuration = isFinite(el.duration) ? String(el.duration) : '0';
    el.dataset.wxPaused = el.paused ? 'true' : 'false';
    el.dataset.wxBuffered = String(bufferedEnd());
    el.dataset.wxError = el.error ? String(el.error.code) : '0';
    el.dataset.wxErrorMessage = el.error ? (el.error.message || '') : '';
  }
  function postToHost(msg) { try { if (window.ipc && window.ipc.postMessage) { window.ipc.postMessage(msg); } } catch (e) {} }
  function togglePlay() {
    if (el.paused) {
      var p = el.play();
      if (p && p.catch) { p.catch(function () {}); }
    } else {
      el.pause();
    }
    sync();
  }
  function seekBy(delta) {
    if (isSingleUseStream(previewSource())) { return; }
    var n = el.currentTime + delta;
    if (!isFinite(n)) { return; }
    n = Math.max(n, 0);
    if (isFinite(el.duration)) { n = Math.min(n, el.duration); }
    el.currentTime = n;
    sync();
  }
  function adjustVolume(delta) {
    var n = el.volume + delta;
    if (!isFinite(n)) { return; }
    el.volume = Math.min(Math.max(n, 0), 1);
    el.muted = false;
    sync();
  }
  function digitSeek(digit) {
    if (isSingleUseStream(previewSource())) { return; }
    if (!isFinite(el.duration) || el.duration <= 0) { return; }
    var n = el.duration * digit / 10;
    el.currentTime = Math.min(Math.max(n, 0), el.duration);
    sync();
  }
  var loopA = null;
  var loopB = null;
  var subEnabled = true;
  var subOffset = 0;
  var subOrigTimes = null;
  var subSize = null;
  var controlsInset = 0;
  function firstTextTrack() {
    try { return (el.textTracks && el.textTracks.length > 0) ? el.textTracks[0] : null; } catch (e) { return null; }
  }
  function subMode() { var t = firstTextTrack(); return t ? String(t.mode || '') : ''; }
  function applySubtitleMode() {
    var t = firstTextTrack();
    if (t) { try { t.mode = subEnabled ? 'showing' : 'hidden'; } catch (e) {} }
  }
  function applySubStyle() {
    if (subSize === null) { return; }
    var st = document.getElementById('wx-sub-style');
    if (!st) {
      st = document.createElement('style');
      st.id = 'wx-sub-style';
      if (document.head) { document.head.appendChild(st); }
    }
    st.textContent = 'video::cue{font-size:' + subSize + '%;background:rgba(0,0,0,0.75);color:#fff}';
  }
  function applySubOffset() {
    var t = firstTextTrack();
    if (!t || !t.cues) { return; }
    try {
      if (!subOrigTimes) {
        subOrigTimes = [];
        for (var i = 0; i < t.cues.length; i++) {
          subOrigTimes.push({ s: t.cues[i].startTime, e: t.cues[i].endTime });
        }
      }
      for (var j = 0; j < t.cues.length && j < subOrigTimes.length; j++) {
        var cue = t.cues[j];
        var ns = Math.max(0, subOrigTimes[j].s + subOffset);
        var ne = Math.max(ns + 0.001, subOrigTimes[j].e + subOffset);
        if (isFinite(ns)) { cue.startTime = ns; }
        if (isFinite(ne)) { cue.endTime = ne; }
      }
    } catch (e) {}
  }
  el.addEventListener('loadedmetadata', function () {
    applySubtitleMode();
    applySubOffset();
    applySubStyle();
    applyCropLayout();
  });
  el.addEventListener('resize', applyCropLayout);
  window.addEventListener('resize', applyCropLayout);
";

const BRIDGE_SCRIPT_RUNTIME: &str = r"  window.__vistora = {
    play() { var p = el.play(); if (p && p.catch) { p.catch(function () {}); } sync(); },
    pause() { el.pause(); sync(); },
    preview(spec) {
      if (!pv || !pvCard || !pvLabel) { return; }
      var want = (spec && spec.time !== null && spec.time !== undefined) ? Number(spec.time) : NaN;
      if (!spec || !isFinite(want)) {
        pvWanted = null;
        pvSeeking = false;
        pvCard.style.display = 'none';
        try { pv.pause(); } catch (e) {}
        return;
      }
      var t = Math.max(0, want);
      var f = Number(spec.fraction);
      if (!isFinite(f)) { f = 0; }
      pvFraction = Math.min(Math.max(f, 0), 1);
      pvLabel.textContent = String(spec.label || '');
      if (!attachPreviewSource()) {
        pvHaveFrame = false;
      }
      if (pvHaveFrame) {
        pvCard.classList.remove('compact');
      } else {
        pvCard.classList.add('compact');
      }
      pvCard.style.display = 'block';
      pvCard.style.bottom = (Math.max(0, Number(spec.bottom) || 0) + 8) + 'px';
      positionPreview();
      pvWanted = t;
      seekPreview();
    },
    loadSource(url, autoplay, token) {
      var next = String(url || '');
      if (!next) { return; }
      captureFreeze();
      pvWanted = null;
      if (pvCard) {
        pvCard.style.display = 'none';
        pvCard.classList.add('compact');
      }
      resetPreviewSource();
      sourceToken = Number(token) || 0;
      var sourceEl = el.querySelector('source');
      if (sourceEl) { sourceEl.src = next; } else { el.src = next; }
      el.load();
      if (autoplay) {
        var p = el.play();
        if (p && p.catch) { p.catch(function () {}); }
      } else {
        try { el.pause(); } catch (e) {}
      }
      sync();
    },
    seek(t) {
      var n = Number(t);
      if (!isFinite(n)) { return; }
      n = Math.max(n, 0);
      if (isFinite(el.duration)) { n = Math.min(n, el.duration); }
      el.currentTime = n;
      sync();
    },
    setCrop(crop) {
      var next = null;
      if (crop && isFinite(crop.l) && isFinite(crop.t) && isFinite(crop.r) && isFinite(crop.b)) {
        var l = Math.max(Number(crop.l), 0);
        var t = Math.max(Number(crop.t), 0);
        var r = Math.max(Number(crop.r), 0);
        var b = Math.max(Number(crop.b), 0);
        if (l + r < 0.95 && t + b < 0.95) { next = { l: l, t: t, r: r, b: b }; }
      }
      if (cropRect === null && next === null) { return; }
      if (cropRect && next && cropRect.l === next.l && cropRect.t === next.t && cropRect.r === next.r && cropRect.b === next.b) { return; }
      cropRect = next;
      applyCropLayout();
      sync();
    },
    setVolume(v) {
      var n = Number(v);
      if (!isFinite(n)) { return; }
      el.volume = Math.min(Math.max(n, 0), 1);
      sync();
    },
    toggleMute() { el.muted = !el.muted; sync(); },
    setSpeed(r) {
      var n = Number(r);
      if (!isFinite(n)) { return; }
      el.playbackRate = Math.min(Math.max(n, 0.25), 4);
      sync();
    },
    setLoop(a, b) {
      var na = (a === null || a === undefined) ? null : Number(a);
      var nb = (b === null || b === undefined) ? null : Number(b);
      loopA = (na !== null && isFinite(na)) ? Math.max(na, 0) : null;
      loopB = (nb !== null && isFinite(nb)) ? Math.max(nb, 0) : null;
      if (loopA !== null && loopB !== null && loopB <= loopA) { loopB = null; }
      sync();
    },
    clearLoop() { loopA = null; loopB = null; sync(); },
    selectAudioTrack(i) {
      try {
        if (typeof el.audioTracks === 'undefined' || !el.audioTracks) { return; }
        var n = Number(i);
        if (!isFinite(n)) { return; }
        n = Math.round(n);
        for (var k = 0; k < el.audioTracks.length; k++) {
          el.audioTracks[k].enabled = (k === n);
        }
      } catch (e) {}
      sync();
    },
    setSubtitleSource(url, enabled) {
      subEnabled = !!enabled;
      subOrigTimes = null;
      try {
        var existing = el.querySelectorAll('track');
        for (var i = 0; i < existing.length; i++) { existing[i].remove(); }
      } catch (e) {}
      var src = (url === null || url === undefined) ? '' : String(url);
      if (src) {
        var track = document.createElement('track');
        track.kind = 'subtitles';
        track.label = 'Subtitles';
        track.src = src;
        track.default = true;
        track.addEventListener('load', function () {
          subOrigTimes = null;
          applySubOffset();
          applySubtitleMode();
          sync();
        });
        el.appendChild(track);
      }
      applySubtitleMode();
      applySubStyle();
      applySubOffset();
      sync();
    },
    setSubtitles(enabled) {
      subEnabled = !!enabled;
      applySubtitleMode();
      sync();
    },
    setSubOffset(sec) {
      var n = Number(sec);
      if (!isFinite(n)) { return; }
      subOffset = Math.min(Math.max(n, -10), 10);
      applySubOffset();
      sync();
    },
    setSubSize(pct) {
      var n = Number(pct);
      if (!isFinite(n)) { return; }
      subSize = Math.round(Math.min(Math.max(n, 50), 300));
      applySubStyle();
      sync();
    },
    setControlsInset(px) {
      var n = Number(px);
      if (!isFinite(n) || n < 0) { n = 0; }
      controlsInset = n;
      if (document.documentElement && document.documentElement.style) {
        document.documentElement.style.setProperty('--wx-controls-inset', controlsInset + 'px');
      }
      sync();
    },
    setNoVpnOverlay(visible) {
      var badge = document.getElementById('wx-no-vpn');
      if (!badge) { return; }
      if (visible) { badge.classList.add('open'); } else { badge.classList.remove('open'); }
    },
    ready() { return el.readyState >= 1; },
    state() {
      return {
        t: el.currentTime || 0,
        d: isFinite(el.duration) ? el.duration : 0,
        paused: el.paused,
        buffered: bufferedEnd(),
        error: el.error ? el.error.code : 0,
        errorMessage: el.error ? (el.error.message || '') : '',
        vw: el.videoWidth || 0,
        vt: (el.videoTracks && typeof el.videoTracks.length === 'number') ? el.videoTracks.length : -1,
        ac: (typeof el.audioTracks !== 'undefined' && el.audioTracks && typeof el.audioTracks.length === 'number') ? el.audioTracks.length : -1,
        aa: (function () {
          try {
            if (typeof el.audioTracks !== 'undefined' && el.audioTracks) {
              for (var i = 0; i < el.audioTracks.length; i++) {
                if (el.audioTracks[i].enabled) { return i; }
              }
            }
          } catch (e) {}
          return -1;
        })(),
        vol: el.volume,
        muted: el.muted,
        ended: el.ended,
        rate: el.playbackRate,
        subs: subMode(),
        subEnabled: subEnabled,
        subOffset: subOffset,
        idle: Date.now() - lastActivity,
        loopA: loopA,
        loopB: loopB,
        esc: escSeq,
        fs: fsSeq,
        spd: spdSeq,
        nxt: nxtSeq,
        prv: prvSeq,
        lastKey: lastKey,
        me: playerMenu.pendingEvents(),
        st: sourceToken,
        rs: el.readyState || 0
      };
    }
  };
  ['loadedmetadata', 'durationchange', 'timeupdate', 'play', 'pause',
   'ended', 'canplay', 'seeking', 'seeked', 'progress', 'volumechange'
  ].forEach(function (name) { el.addEventListener(name, sync); });
  el.addEventListener('timeupdate', function () {
    if (loopA !== null && loopB !== null && el.currentTime >= loopB) {
      el.currentTime = loopA;
      sync();
    }
  });
  el.addEventListener('error', sync, true);
  var pendingClick = null;
  var fullscreenPostedFromClick = false;
  var CLICK_DELAY_MS = 500;
  function cancelPendingClick() {
    if (pendingClick !== null) {
      clearTimeout(pendingClick);
      pendingClick = null;
    }
  }
  function postFullscreen() {
    fsSeq++;
    postToHost('vistora-fullscreen');
  }
  el.addEventListener('click', function (event) {
    var detail = event.detail || 1;
    cancelPendingClick();
    if (detail % 2 === 0) {
      fullscreenPostedFromClick = true;
      postFullscreen();
      return;
    }
    fullscreenPostedFromClick = false;
    pendingClick = setTimeout(function () {
      pendingClick = null;
      togglePlay();
    }, CLICK_DELAY_MS);
  });
  el.addEventListener('dblclick', function () {
    cancelPendingClick();
    if (fullscreenPostedFromClick) {
      fullscreenPostedFromClick = false;
      return;
    }
    postFullscreen();
  });
  window.addEventListener('keydown', function (event) {
    var target = event.target;
    if (target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable)) { return; }
    lastKey = event.key || '';
    lastActivity = Date.now();
    if (target && target.tagName === 'BUTTON' && (event.key === ' ' || event.key === 'Enter')) { return; }
    if (event.key === 'Escape') {
      event.preventDefault();
      if (playerMenu.handleEscape()) { return; }
      escSeq++;
      postToHost('vistora-back');
    } else if ((event.key === 'f' || event.key === 'F') && !event.ctrlKey && !event.metaKey && !event.altKey) {
      postFullscreen();
    } else if (event.key === ' ') {
      event.preventDefault();
      togglePlay();
    } else if (event.key === 'ArrowLeft') {
      seekBy(-10);
    } else if (event.key === 'ArrowRight') {
      seekBy(10);
    } else if (event.key === 'ArrowUp') {
      adjustVolume(0.1);
    } else if (event.key === 'ArrowDown') {
      adjustVolume(-0.1);
    } else if ((event.key === '<' || event.key === '>' || event.key === ',' || event.key === '.') && !event.ctrlKey && !event.metaKey && !event.altKey) {
      spdSeq++;
      postToHost('vistora-speed-cycle');
    } else if ((event.key === 'n' || event.key === 'N') && !event.ctrlKey && !event.metaKey && !event.altKey) {
      nxtSeq++;
      postToHost('vistora-next-episode');
    } else if ((event.key === 'p' || event.key === 'P') && !event.ctrlKey && !event.metaKey && !event.altKey) {
      prvSeq++;
      postToHost('vistora-prev-episode');
    } else if (event.key >= '1' && event.key <= '9' && !event.ctrlKey && !event.metaKey && !event.altKey) {
      digitSeek(Number(event.key));
    } else if (event.key === 'm' || event.key === 'M') {
      el.muted = !el.muted;
      sync();
    }
  }, true);
";

const BRIDGE_SCRIPT_SUFFIX: &str = r"  sync();
})();
</script>
</body>
</html>
";

const HLS_BOOTSTRAP_PREFIX: &str = r#"  var sourceUrl = ""#;

const HLS_BOOTSTRAP_SUFFIX: &str = r#"";
  if (window.Hls && window.Hls.isSupported()) {
    var hls = new window.Hls();
    hls.loadSource(sourceUrl);
    hls.attachMedia(el);
  } else if (el.canPlayType('application/vnd.apple.mpegurl')) {
    el.src = sourceUrl;
  }
"#;

fn is_hls_source(source_url: &str, mime: Option<&str>) -> bool {
    let by_url = container_extension(source_url).is_some_and(|ext| ext == "m3u8");
    let by_mime = mime.is_some_and(mime_is_hls);
    by_url || by_mime
}

fn is_progressive_stream_url(source_url: &str) -> bool {
    let Some((_, rest)) = source_url.trim().split_once("://") else {
        return false;
    };
    let Some((authority, path)) = rest.split_once('/') else {
        return false;
    };
    let host = authority
        .rsplit_once(':')
        .map_or(authority, |(host, _)| host);
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
        && path.starts_with("s/")
        && path.contains("/stream.")
}

fn mime_is_hls(mime: &str) -> bool {
    container_extension(mime).is_some_and(|ext| ext == "m3u8")
}
