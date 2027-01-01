pub(super) const MENU_STYLE: &str = r#"
#wx-menu-backdrop{position:fixed;inset:0;z-index:2147483600;display:none;background:transparent}
#wx-menu-backdrop.open{display:block}
#wx-menu{position:fixed;right:16px;bottom:calc(var(--wx-controls-inset,0px) + 8px);width:min(320px,calc(100vw - 24px));max-height:min(420px,calc(100vh - var(--wx-controls-inset,0px) - 24px));overflow-y:auto;box-sizing:border-box;z-index:2147483601;display:none;background:#14110e;border:1px solid rgba(245,239,230,.14);border-radius:14px;box-shadow:0 16px 48px rgba(0,0,0,.55);color:#f5efe6;font:13px/1.4 system-ui,-apple-system,"Manrope",sans-serif;padding:8px}
#wx-menu.open{display:block;animation:wxMenuIn 100ms ease-out}
#wx-menu *{box-sizing:border-box}
#wx-menu [hidden]{display:none!important}
#wx-menu svg{display:block;width:16px;height:16px}
@keyframes wxMenuIn{from{opacity:0;transform:translateY(6px)}to{opacity:1;transform:translateY(0)}}
@media (prefers-reduced-motion:reduce){#wx-menu.open{animation:none}}
#wx-menu .wx-menu-panel{display:block}
#wx-menu .wx-menu-head{display:flex;align-items:center;gap:8px;min-width:0;padding:2px 2px 8px 4px}
#wx-menu .wx-menu-badge{display:inline-flex;align-items:center;justify-content:center;width:24px;height:24px;border-radius:8px;background:rgba(242,169,59,.14);color:#f2a93b;flex:0 0 24px}
#wx-menu .wx-menu-title{margin:0;flex:1;min-width:0;font-size:13px;font-weight:600;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
#wx-menu .wx-menu-head-meta{flex:0 0 auto;font-size:11px;color:#a0968a;white-space:nowrap}
#wx-menu .wx-menu-close{display:inline-flex;align-items:center;justify-content:center;width:28px;height:28px;padding:0;border:0;border-radius:8px;background:transparent;color:#a0968a;flex:0 0 28px;cursor:pointer}
#wx-menu .wx-menu-close:hover{background:rgba(245,239,230,.08);color:#f5efe6}
#wx-menu .wx-menu-close:focus-visible,#wx-menu .wx-menu-row:focus-visible,#wx-menu .wx-menu-icon-button:focus-visible,#wx-menu .wx-chapter:focus-visible{outline:2px solid #f2a93b;outline-offset:-2px}
#wx-menu .wx-menu-section-label{padding:8px 8px 4px;font-size:11px;font-weight:600;color:rgba(160,150,138,.95)}
#wx-menu .wx-menu-row{display:flex;align-items:center;gap:10px;width:100%;min-width:0;min-height:34px;padding:8px;border:0;border-radius:8px;background:transparent;color:#f5efe6;font:inherit;text-align:left}
#wx-menu .wx-menu-action{cursor:pointer}
#wx-menu .wx-menu-action:hover:not(:disabled){background:rgba(245,239,230,.07)}
#wx-menu .wx-menu-action:disabled{opacity:.45;cursor:default}
#wx-menu .wx-menu-static{cursor:default}
#wx-menu .wx-menu-muted{color:#a0968a}
#wx-menu .wx-menu-icon{display:inline-flex;align-items:center;justify-content:center;width:16px;height:16px;flex:0 0 16px;color:#a0968a}
#wx-menu .wx-menu-label{flex:1;min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
#wx-menu .wx-menu-label-group{display:flex;flex-direction:column;gap:2px;flex:1;min-width:0}
#wx-menu .wx-menu-sublabel{font-size:11px;color:#a0968a;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
#wx-menu .wx-menu-value{flex:0 0 auto;font-size:12px;font-weight:600;color:#a0968a;font-variant-numeric:tabular-nums;white-space:nowrap}
#wx-menu .wx-menu-chevron{display:inline-flex;align-items:center;justify-content:center;width:16px;height:16px;flex:0 0 16px;color:#a0968a}
#wx-menu .wx-menu-check{display:none;align-items:center;justify-content:center;width:16px;height:16px;flex:0 0 16px;color:#f2a93b}
#wx-menu .wx-menu-row.selected .wx-menu-check,#wx-menu .wx-menu-check-always .wx-menu-check,#wx-menu .wx-chapter.current .wx-menu-check{display:inline-flex}
#wx-menu .wx-menu-row.selected{background:rgba(242,169,59,.12)}
#wx-menu .wx-menu-row.selected .wx-menu-label,#wx-menu .wx-menu-row.selected .wx-menu-value,#wx-menu .wx-menu-row.selected .wx-menu-icon,#wx-menu .wx-menu-row.selected .wx-menu-letter{color:#f2a93b}
#wx-menu .wx-menu-pill{display:inline-flex;align-items:center;justify-content:center;min-width:36px;height:20px;padding:0 8px;border-radius:999px;background:rgba(245,239,230,.08);color:#a0968a;font-size:11px;font-weight:600;flex:0 0 auto}
#wx-menu .wx-menu-row.selected .wx-menu-pill{background:rgba(242,169,59,.16);color:#f2a93b}
#wx-menu .wx-menu-sep{height:1px;margin:6px 4px;background:rgba(245,239,230,.1)}
#wx-menu .wx-menu-delay{gap:6px}
#wx-menu .wx-menu-delay-value{min-width:44px;text-align:center;font-size:12px;font-weight:600;color:#a0968a;font-variant-numeric:tabular-nums;white-space:nowrap}
#wx-menu .wx-menu-icon-button{display:inline-flex;align-items:center;justify-content:center;width:26px;height:26px;padding:0;border:1px solid rgba(245,239,230,.12);border-radius:8px;background:rgba(245,239,230,.04);color:#f5efe6;flex:0 0 26px;cursor:pointer}
#wx-menu .wx-menu-icon-button:hover:not(:disabled){background:rgba(245,239,230,.1)}
#wx-menu .wx-menu-icon-button:disabled{opacity:.45;cursor:default}
#wx-menu .wx-menu-note{margin:6px 4px 0;padding:6px 8px;border-radius:8px;background:rgba(248,113,113,.12);color:#fca5a5;font-size:11px;line-height:1.35;word-break:break-word}
#wx-menu .wx-menu-letter{display:inline-flex;align-items:center;justify-content:center;width:24px;height:24px;border-radius:7px;background:rgba(245,239,230,.08);color:#a0968a;font-size:11px;font-weight:700;flex:0 0 24px}
#wx-menu .wx-menu-status{margin:6px 4px 2px;padding:6px 8px;border-radius:8px;font-size:11px;line-height:1.35;color:#a0968a}
#wx-menu .wx-menu-status.active{background:rgba(242,169,59,.12);color:#f2a93b;font-weight:600}
#wx-menu .wx-menu-status.hint{color:#a0968a}
#wx-menu .wx-chapter-list{display:flex;flex-direction:column;gap:2px;max-height:330px;overflow-y:auto}
#wx-menu .wx-chapter{display:flex;align-items:center;gap:10px;width:100%;min-width:0;min-height:34px;padding:8px;border:0;border-radius:8px;background:transparent;color:#f5efe6;font:inherit;text-align:left;cursor:pointer}
#wx-menu .wx-chapter:hover{background:rgba(245,239,230,.07)}
#wx-menu .wx-chapter:disabled{opacity:.45;cursor:default}
#wx-menu .wx-chapter-time{flex:0 0 auto;min-width:48px;font-size:12px;font-weight:600;color:#a0968a;font-variant-numeric:tabular-nums}
#wx-menu .wx-chapter-title{flex:1;min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
#wx-menu .wx-chapter.current{background:rgba(242,169,59,.12)}
#wx-menu .wx-chapter.current .wx-chapter-time,#wx-menu .wx-chapter.current .wx-chapter-title{color:#f2a93b}
#wx-menu .wx-chapter.current .wx-chapter-title{font-weight:600}
"#;

pub(super) const MENU_MARKUP: &str = r#"<div id="wx-menu-backdrop" aria-hidden="true"></div>
<div id="wx-menu" aria-hidden="true">
<section id="player-tracks-panel" class="wx-menu-panel" role="dialog" aria-modal="false" aria-label="Audio &amp; subtitles" tabindex="-1" hidden>
<header class="wx-menu-head"><span class="wx-menu-badge" aria-hidden="true"><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="5" width="18" height="14" rx="2"/><path d="M7 15h4M13 15h4M7 11h2M11 11h6"/></svg></span><h2 class="wx-menu-title">Audio &amp; subtitles</h2><button id="player-tracks-close" type="button" class="wx-menu-close" aria-label="Close audio &amp; subtitles"><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6 6l12 12M18 6 6 18"/></svg></button></header>
<div class="wx-menu-section-label">Audio</div>
<button id="player-cycle-audio-track" type="button" class="wx-menu-row wx-menu-action" aria-label="Audio track" hidden><span class="wx-menu-icon" aria-hidden="true"><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M2 10v4M6 6v12M10 3v18M14 8v8M18 5v14M22 10v4"/></svg></span><span class="wx-menu-label">Audio track</span><span id="player-audio-track-value" class="wx-menu-value"></span><span class="wx-menu-chevron" aria-hidden="true"><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m9 6 6 6-6 6"/></svg></span></button>
<div id="player-audio-default" class="wx-menu-row wx-menu-static wx-menu-check-always" role="note" aria-label="Default audio track"><span class="wx-menu-icon" aria-hidden="true"><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M2 10v4M6 6v12M10 3v18M14 8v8M18 5v14M22 10v4"/></svg></span><span class="wx-menu-label">Default audio track</span><span class="wx-menu-check" aria-hidden="true"><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m5 13 4 4L19 7"/></svg></span></div>
<div class="wx-menu-sep" role="separator"></div>
<div class="wx-menu-section-label">Subtitles</div>
<div id="player-subtitle-controls">
<button id="player-toggle-subtitles" type="button" class="wx-menu-row wx-menu-action" aria-label="Subtitles on" aria-pressed="true"><span class="wx-menu-icon" aria-hidden="true"><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="5" width="18" height="14" rx="2"/><path d="M7 15h4M13 15h4M7 11h2M11 11h6"/></svg></span><span class="wx-menu-label">Subtitles</span><span id="player-subtitles-state" class="wx-menu-pill">On</span></button>
<div class="wx-menu-row wx-menu-static wx-menu-delay" role="group" aria-label="Subtitle delay"><span class="wx-menu-label">Subtitle delay</span><span id="player-sub-offset-value" class="wx-menu-delay-value">0.0s</span><button id="player-sub-offset-earlier" type="button" class="wx-menu-icon-button" aria-label="Subtitles earlier (0.1s)"><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 12h14"/></svg></button><button id="player-sub-offset-later" type="button" class="wx-menu-icon-button" aria-label="Subtitles later (0.1s)"><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 5v14M5 12h14"/></svg></button></div>
<button id="player-sub-size" type="button" class="wx-menu-row wx-menu-action" aria-label="Subtitle size"><span class="wx-menu-icon" aria-hidden="true"><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 7V4h16v3M9 20h6M12 4v16"/></svg></span><span class="wx-menu-label">Text size</span><span id="player-sub-size-value" class="wx-menu-value">100%</span></button>
</div>
<div id="player-subtitles-unavailable" class="wx-menu-row wx-menu-static wx-menu-muted" role="note" aria-label="No subtitles for this video." hidden><span class="wx-menu-icon" aria-hidden="true"><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m2 2 20 20"/><rect x="3" y="5" width="18" height="14" rx="2"/><path d="M7 15h4M13 15h4"/></svg></span><span class="wx-menu-label">No subtitles for this video.</span></div>
<div id="player-subtitle-note" class="wx-menu-note" role="note" hidden></div>
<div id="player-subtitle-capability-note" class="wx-menu-row wx-menu-static wx-menu-muted" role="note" aria-label="Subtitle style and a second track need the native player."><span class="wx-menu-label">Subtitle style and a second track need the native player.</span></div>
<div class="wx-menu-sep" role="separator"></div>
<button id="player-load-subtitle" type="button" class="wx-menu-row wx-menu-action" aria-label="Load subtitle file"><span class="wx-menu-icon" aria-hidden="true"><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h7a2 2 0 0 1 2 2"/><path d="M3 9h18l-2 8H5z"/></svg></span><span class="wx-menu-label-group"><span class="wx-menu-label">Load subtitle file…</span><span class="wx-menu-sublabel">SRT, VTT, ASS, SSA, or SUB</span></span></button>
</section>
<section id="player-options-panel" class="wx-menu-panel" role="dialog" aria-modal="false" aria-label="Playback options" tabindex="-1" hidden>
<header class="wx-menu-head"><span class="wx-menu-badge" aria-hidden="true"><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 21v-7M4 10V3M12 21v-9M12 8V3M20 21v-5M20 12V3M1 14h6M9 8h6M17 16h6"/></svg></span><h2 class="wx-menu-title">Playback options</h2><button id="player-options-close" type="button" class="wx-menu-close" aria-label="Close playback options"><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6 6l12 12M18 6 6 18"/></svg></button></header>
<div class="wx-menu-section-label">A–B loop</div>
<button id="player-loop-set-a" type="button" class="wx-menu-row wx-menu-action" aria-label="Set loop A" aria-pressed="false"><span class="wx-menu-letter" aria-hidden="true">A</span><span class="wx-menu-label">Set A</span><span id="player-loop-a-value" class="wx-menu-value"></span><span class="wx-menu-check" aria-hidden="true"><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m5 13 4 4L19 7"/></svg></span></button>
<button id="player-loop-set-b" type="button" class="wx-menu-row wx-menu-action" aria-label="Set loop B" aria-pressed="false"><span class="wx-menu-letter" aria-hidden="true">B</span><span class="wx-menu-label">Set B</span><span id="player-loop-b-value" class="wx-menu-value"></span><span class="wx-menu-check" aria-hidden="true"><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m5 13 4 4L19 7"/></svg></span></button>
<button id="player-loop-clear" type="button" class="wx-menu-row wx-menu-action" aria-label="Clear loop" disabled><span class="wx-menu-icon" aria-hidden="true"><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 6l12 12M18 6 6 18"/></svg></span><span class="wx-menu-label">Clear loop</span></button>
<div id="player-loop-status" class="wx-menu-status hint" role="status" aria-live="polite" aria-label="Set A, then B, to repeat a section.">Set A, then B, to repeat a section.</div>
</section>
<section id="player-chapter-list" class="wx-menu-panel" role="dialog" aria-modal="false" aria-label="Chapters" tabindex="-1" hidden>
<header class="wx-menu-head"><span class="wx-menu-badge" aria-hidden="true"><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01"/></svg></span><h2 class="wx-menu-title">Chapters</h2><span id="player-chapters-count" class="wx-menu-head-meta">0 chapters</span><button id="player-chapters-close" type="button" class="wx-menu-close" aria-label="Close chapters"><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6 6l12 12M18 6 6 18"/></svg></button></header>
<div id="player-chapters-rows" class="wx-chapter-list"></div>
</section>
</div>
"#;

pub(super) const MENU_SCRIPT: &str = r"function createPlayerMenu() {
    var menuModel = null;
    var menuKey = '';
    var menuChapterKey = '';
    var menuSeq = 0;
    var menuAnchorCenter = null;
    var menuEvents = [];
    var MENU_ICON_PATHS = { check: ['M5 13l4 4L19 7'] };
    function queueMenuAction(action) {
      menuSeq += 1;
      menuEvents.push([menuSeq, String(action)]);
      if (menuEvents.length > 32) {
        menuEvents.splice(0, menuEvents.length - 32);
      }
    }
    function pendingEvents() {
      return menuEvents;
    }
    function menuClock(secs) {
      var n = Number(secs);
      if (!isFinite(n) || n < 0) { n = 0; }
      n = Math.floor(n);
      var h = Math.floor(n / 3600);
      var m = Math.floor((n % 3600) / 60);
      var s = n % 60;
      function pad(v) { return (v < 10 ? '0' : '') + v; }
      return h > 0 ? h + ':' + pad(m) + ':' + pad(s) : m + ':' + pad(s);
    }
    function menuIcon(name) {
      var ns = 'http://www.w3.org/2000/svg';
      var svg = document.createElementNS(ns, 'svg');
      svg.setAttribute('viewBox', '0 0 24 24');
      svg.setAttribute('width', '16');
      svg.setAttribute('height', '16');
      svg.setAttribute('fill', 'none');
      svg.setAttribute('stroke', 'currentColor');
      svg.setAttribute('stroke-width', '2');
      svg.setAttribute('stroke-linecap', 'round');
      svg.setAttribute('stroke-linejoin', 'round');
      svg.setAttribute('aria-hidden', 'true');
      var paths = MENU_ICON_PATHS[name] || [];
      for (var i = 0; i < paths.length; i++) {
        var path = document.createElementNS(ns, 'path');
        path.setAttribute('d', paths[i]);
        svg.appendChild(path);
      }
      return svg;
    }
    function bindMenuAction(id, action) {
      var node = document.getElementById(id);
      if (node) {
        node.addEventListener('click', function () { queueMenuAction(action); });
      }
    }
    function hideMenuPanels() {
      var ids = ['player-tracks-panel', 'player-options-panel', 'player-chapter-list'];
      for (var i = 0; i < ids.length; i++) {
        var panel = document.getElementById(ids[i]);
        if (panel) { panel.hidden = true; }
      }
    }
    function setText(id, text) {
      var node = document.getElementById(id);
      if (node) { node.textContent = text; }
    }
    function setSelected(row, selected) {
      if (!row) { return; }
      if (selected) { row.classList.add('selected'); } else { row.classList.remove('selected'); }
      row.setAttribute('aria-pressed', selected ? 'true' : 'false');
    }
    function renderTracksMenu(model) {
      var audioLabel = (model.audio_label === null || model.audio_label === undefined) ? '' : String(model.audio_label);
      var hasAudioChoices = audioLabel !== '';
      var audioRow = document.getElementById('player-cycle-audio-track');
      var audioDefault = document.getElementById('player-audio-default');
      if (audioRow) {
        audioRow.hidden = !hasAudioChoices;
        audioRow.disabled = !model.can_embed;
      }
      setText('player-audio-track-value', audioLabel);
      if (audioDefault) { audioDefault.hidden = hasAudioChoices; }
      var hasSubtitles = !!model.subtitle_available;
      var subtitleControls = document.getElementById('player-subtitle-controls');
      var subtitleUnavailable = document.getElementById('player-subtitles-unavailable');
      if (subtitleControls) { subtitleControls.hidden = !hasSubtitles; }
      if (subtitleUnavailable) { subtitleUnavailable.hidden = hasSubtitles; }
      if (hasSubtitles) {
        var enabled = !!model.subtitles_enabled;
        var toggle = document.getElementById('player-toggle-subtitles');
        if (toggle) {
          setSelected(toggle, enabled);
          toggle.disabled = !model.can_embed;
          toggle.setAttribute('aria-label', enabled ? 'Subtitles on' : 'Subtitles off');
        }
        setText('player-subtitles-state', enabled ? 'On' : 'Off');
        setText('player-sub-offset-value', model.subtitle_offset_label ? String(model.subtitle_offset_label) : '0.0s');
        var earlier = document.getElementById('player-sub-offset-earlier');
        if (earlier) { earlier.disabled = !!model.subtitle_offset_earlier_disabled; }
        var later = document.getElementById('player-sub-offset-later');
        if (later) { later.disabled = !!model.subtitle_offset_later_disabled; }
        var sizeButton = document.getElementById('player-sub-size');
        if (sizeButton) { sizeButton.disabled = !model.can_embed || !enabled; }
        setText('player-sub-size-value', model.subtitle_size_label ? String(model.subtitle_size_label) : (Number(model.subtitle_size_percent) || 0) + '%');
      }
      var note = model.subtitle_note;
      var noteEl = document.getElementById('player-subtitle-note');
      if (noteEl) {
        if (note) {
          noteEl.hidden = false;
          noteEl.textContent = String(note);
          noteEl.setAttribute('aria-label', String(note));
        } else {
          noteEl.hidden = true;
          noteEl.textContent = '';
          noteEl.removeAttribute('aria-label');
        }
      }
      var loadButton = document.getElementById('player-load-subtitle');
      if (loadButton) { loadButton.disabled = !model.can_embed; }
    }
    function renderLoopMarker(rowId, valueId, label, clockLabel, selected) {
      var row = document.getElementById(rowId);
      if (row) { setSelected(row, selected); }
      var display = label ? String(label) : (typeof clockLabel === 'number' && isFinite(clockLabel) ? menuClock(clockLabel) : '');
      setText(valueId, selected ? display : '');
    }
    function renderOptionsMenu(model) {
      var aSet = typeof model.loop_a === 'number' && isFinite(model.loop_a);
      var bSet = typeof model.loop_b === 'number' && isFinite(model.loop_b);
      renderLoopMarker('player-loop-set-a', 'player-loop-a-value', model.loop_a_label, model.loop_a, aSet);
      renderLoopMarker('player-loop-set-b', 'player-loop-b-value', model.loop_b_label, model.loop_b, bSet);
      var clear = document.getElementById('player-loop-clear');
      if (clear) { clear.disabled = !(model.can_embed && (aSet || bSet)); }
      var status = model.loop_status ? String(model.loop_status) : '';
      var statusText = status || 'Set A, then B, to repeat a section.';
      var statusEl = document.getElementById('player-loop-status');
      if (statusEl) {
        statusEl.textContent = statusText;
        statusEl.setAttribute('aria-label', statusText);
        if (status) { statusEl.classList.add('active'); } else { statusEl.classList.remove('active'); }
        if (status) { statusEl.classList.remove('hint'); } else { statusEl.classList.add('hint'); }
      }
    }
    function applyChapterCurrent(model, count) {
      var current = (model && typeof model.current_chapter === 'number' && isFinite(model.current_chapter)) ? model.current_chapter : -1;
      for (var i = 0; i < count; i++) {
        var row = document.getElementById('player-chapter-' + i);
        if (!row) { continue; }
        var active = i === current;
        if (active) { row.classList.add('current'); row.setAttribute('aria-current', 'true'); }
        else { row.classList.remove('current'); row.removeAttribute('aria-current'); }
      }
    }
    function renderChaptersMenu(model) {
      var chapters = Array.isArray(model.chapters) ? model.chapters : [];
      setText('player-chapters-count', chapters.length + (chapters.length === 1 ? ' chapter' : ' chapters'));
      var list = document.getElementById('player-chapters-rows');
      if (!list) { return; }
      var chaptersKey = JSON.stringify(chapters);
      if (chaptersKey !== menuChapterKey) {
        menuChapterKey = chaptersKey;
        while (list.firstChild) { list.removeChild(list.firstChild); }
        for (var i = 0; i < chapters.length; i++) {
          (function (index, chapter) {
            var row = document.createElement('button');
            row.type = 'button';
            row.className = 'wx-chapter';
            row.id = 'player-chapter-' + index;
            var start = (chapter && typeof chapter.start_secs === 'number' && isFinite(chapter.start_secs) && chapter.start_secs >= 0) ? chapter.start_secs : null;
            var titleText = String(chapter && chapter.title !== null && chapter.title !== undefined ? chapter.title : '');
            var timeLabel = menuClock(start === null ? 0 : start);
            var time = document.createElement('span');
            time.className = 'wx-chapter-time';
            time.textContent = timeLabel;
            var title = document.createElement('span');
            title.className = 'wx-chapter-title';
            title.textContent = titleText;
            var check = document.createElement('span');
            check.className = 'wx-menu-check';
            check.setAttribute('aria-hidden', 'true');
            check.appendChild(menuIcon('check'));
            row.appendChild(time);
            row.appendChild(title);
            row.appendChild(check);
            row.setAttribute('aria-label', timeLabel + ' ' + titleText);
            row.disabled = start === null || !model.can_embed;
            if (start !== null && model.can_embed) {
              row.addEventListener('click', function () { queueMenuAction('chapter:' + start); });
            }
            list.appendChild(row);
          })(i, chapters[i]);
        }
      }
      applyChapterCurrent(model, chapters.length);
    }
    function positionMenu() {
      var panel = document.getElementById('wx-menu');
      if (!panel) { return; }
      if (menuAnchorCenter === null || !isFinite(menuAnchorCenter)) {
        panel.style.left = '';
        panel.style.right = '';
        return;
      }
      var margin = 12;
      var viewport = Math.max(0, Number(window.innerWidth) || 0);
      var width = Math.min(320, Math.max(0, viewport - margin * 2));
      var left = Math.max(margin, Math.min(menuAnchorCenter - width / 2, viewport - width - margin));
      panel.style.left = left + 'px';
      panel.style.right = 'auto';
    }
    function renderMenu() {
      var panel = document.getElementById('wx-menu');
      var backdrop = document.getElementById('wx-menu-backdrop');
      if (!panel || !backdrop) { return; }
      var model = menuModel;
      if (!model || !model.kind) {
        var focused = document.activeElement;
        if (focused && panel.contains(focused) && focused.blur) { focused.blur(); }
        panel.classList.remove('open');
        panel.setAttribute('aria-hidden', 'true');
        backdrop.classList.remove('open');
        hideMenuPanels();
        return;
      }
      var wasOpen = panel.classList.contains('open');
      hideMenuPanels();
      var activePanel = null;
      if (model.kind === 'tracks') {
        activePanel = document.getElementById('player-tracks-panel');
        renderTracksMenu(model);
      } else if (model.kind === 'options') {
        activePanel = document.getElementById('player-options-panel');
        renderOptionsMenu(model);
      } else if (model.kind === 'chapters') {
        activePanel = document.getElementById('player-chapter-list');
        renderChaptersMenu(model);
      }
      if (activePanel) { activePanel.hidden = false; }
      panel.classList.add('open');
      positionMenu();
      panel.setAttribute('aria-hidden', 'false');
      backdrop.classList.add('open');
      if (!wasOpen && activePanel && activePanel.focus) {
        try { activePanel.focus({ preventScroll: true }); } catch (e) { activePanel.focus(); }
      }
    }
    function setMenu(model) {
      var key = model ? JSON.stringify(model) : 'null';
      if (key === menuKey) { return; }
      menuKey = key;
      menuModel = model || null;
      renderMenu();
    }
    function setMenuAnchor(center) {
      var n = Number(center);
      menuAnchorCenter = (center === null || center === undefined || !isFinite(n) || n < 0) ? null : n;
      positionMenu();
    }
    function handleEscape() {
      if (!menuModel) { return false; }
      queueMenuAction('close');
      return true;
    }
    bindMenuAction('player-tracks-close', 'close');
    bindMenuAction('player-options-close', 'close');
    bindMenuAction('player-chapters-close', 'close');
    bindMenuAction('player-cycle-audio-track', 'cycle_audio_track');
    bindMenuAction('player-toggle-subtitles', 'toggle_subtitles');
    bindMenuAction('player-sub-offset-earlier', 'sub_offset_earlier');
    bindMenuAction('player-sub-offset-later', 'sub_offset_later');
    bindMenuAction('player-sub-size', 'cycle_subtitle_size');
    bindMenuAction('player-load-subtitle', 'load_subtitle');
    bindMenuAction('player-loop-set-a', 'loop_set_a');
    bindMenuAction('player-loop-set-b', 'loop_set_b');
    bindMenuAction('player-loop-clear', 'loop_clear');
    var menuBackdrop = document.getElementById('wx-menu-backdrop');
    if (menuBackdrop) {
      menuBackdrop.addEventListener('click', function () { queueMenuAction('close'); });
    }
    window.addEventListener('resize', positionMenu);
    return { setMenu, setMenuAnchor, handleEscape, pendingEvents };
  }
";
