//! Stream-format classification and embedded-player `HTML` generation.
//!
//! Pure string work: no filesystem probes, no network, no `GPUI` types, so
//! every function here is safe on the UI thread and trivially unit-testable.
//! The integrator still decides *where* a classified target is played:
//!
//! * [`EmbedCapability::Embeddable`] — load [`build_embed_html`] output in
//!   the embedded web view and drive it through the `window.__vistora`
//!   bridge.
//! * [`EmbedCapability::ExternalOnly`] — hand the target to the external
//!   player pipeline (`mpv`/`VLC` via the playback service); a browser
//!   `<video>` element will not decode these containers.
//! * [`EmbedCapability::Unknown`] — the string alone does not reveal a
//!   playable container. This covers magnet URIs (see below), web-page
//!   URLs such as `YouTube` watch pages (resolve through `yt-dlp`), bare
//!   titles, and extensionless streams. The integrator picks the
//!   fallback (resolve first, then re-classify the resolved URL).
//!
//! Container knowledge is lexical, following the extension list already
//! used by `crate::media::is_direct_media`, split by what browsers can
//! decode. It assumes common codecs inside the container (for example
//! `H.264`/`AAC` inside `.mp4`): an `.mp4` carrying `AV1` video or an
//! `.mov` carrying `HEVC` may still fail in a given browser (`.mov` is
//! deliberately classified [`EmbedCapability::Embeddable`] despite that
//! `HEVC` caveat, because `QuickTime` files with `H.264` are common and
//! `Safari` plays `HEVC` in `.mov`).
//!
//! Magnet streams need one extra round trip. `crate::embedded` serves
//! the chosen torrent file from a localhost range server at
//! `http://127.0.0.1:{port}/{filename}`, where `{filename}` is the
//! percent-encoded `file_name()` of the chosen torrent file (the `.`
//! before the extension is an unreserved character and survives
//! percent-encoding). So a magnet itself is
//! [`EmbedCapability::Unknown`], but the *resolved* localhost URL can be
//! classified again by its preserved extension: `…/Sintel.mp4` is
//! embeddable, `…/Sintel.mkv` is external-only, and the extensionless
//! fallback name stays unknown.

use std::fmt::Write as _;

use crate::media;

/// Whether an embedded browser `<video>` element can play a target.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum EmbedCapability {
    /// The browser can play it (with the generated `hls.js` bootstrap
    /// filled in for `.m3u8` playlists).
    Embeddable,
    /// A known container browsers cannot decode natively; use the
    /// external player.
    ExternalOnly,
    /// Not decidable from the target string alone (magnet URI, web
    /// page, bare title, extensionless or unrecognised extension).
    /// The caller decides the fallback.
    #[default]
    Unknown,
}

/// Extensions a browser `<video>`/`<audio>` element can play, assuming
/// common codecs. `.m3u8` is included because [`build_embed_html`]
/// injects `hls.js` for it (native `HLS` also works in `Safari`).
const EMBEDDABLE_EXTENSIONS: &[&str] = &[
    "aac", "flac", "m3u8", "m4a", "m4v", "mov", "mp3", "mp4", "oga", "ogg", "ogv", "opus", "wav",
    "webm",
];

/// Extensions that are definitely media containers but that browsers
/// cannot decode without help we do not inject (`.mpd`/DASH would need
/// a player library such as `dash.js`).
const EXTERNAL_ONLY_EXTENSIONS: &[&str] = &[
    "avi", "flv", "m2ts", "mkv", "mpd", "mpeg", "mpg", "mts", "ts", "wma", "wmv",
];

/// Extension to `MIME` type for the common containers, embeddable and
/// external-only alike. Used for the `<source type="…">` hint and by
/// callers that hand a stream to an external player.
const MIME_TABLE: &[(&str, &str)] = &[
    ("aac", "audio/aac"),
    ("avi", "video/x-msvideo"),
    ("flac", "audio/flac"),
    ("flv", "video/x-flv"),
    ("m2ts", "video/mp2t"),
    ("m3u8", "application/vnd.apple.mpegurl"),
    ("m4a", "audio/mp4"),
    ("m4v", "video/mp4"),
    ("mkv", "video/x-matroska"),
    ("mov", "video/quicktime"),
    ("mp3", "audio/mpeg"),
    ("mp4", "video/mp4"),
    ("mpd", "application/dash+xml"),
    ("mpeg", "video/mpeg"),
    ("mpg", "video/mpeg"),
    ("mts", "video/mp2t"),
    ("oga", "audio/ogg"),
    ("ogg", "audio/ogg"),
    ("ogv", "video/ogg"),
    ("opus", "audio/ogg"),
    ("ts", "video/mp2t"),
    ("wav", "audio/wav"),
    ("webm", "video/webm"),
    ("wma", "audio/x-ms-wma"),
    ("wmv", "video/x-ms-wmv"),
];

/// `hls.js` `CDN` build injected only for `HLS` (`.m3u8`) sources. Needs
/// network access at playback time; `Safari` falls back to native `HLS`
/// when the script is unavailable.
const HLS_CDN_URL: &str = "https://cdnjs.cloudflare.com/ajax/libs/hls.js/1.5.13/hls.min.js";

/// `IPC` message body posted by the embedded page (via `window.ipc.postMessage`,
/// available when the host sets `wry`'s `with_ipc_handler` — `WebKitGTK` and
/// `WebView2` both expose it) when the user double-clicks the video or
/// presses `f`/`F`: the host should toggle fullscreen.
///
/// The message body is exactly this string, with no payload. The host
/// owns what fullscreen means (enter/exit) and must handle the message
/// from its `IPC` handler; the page itself cannot enter OS fullscreen
/// reliably. See [`build_embed_html`] for the full interaction contract.
pub(crate) const IPC_FULLSCREEN: &str = "vistora-fullscreen";

/// `IPC` message body posted by the embedded page (via `window.ipc.postMessage`,
/// available when the host sets `wry`'s `with_ipc_handler`) when the user
/// presses `Esc`.
///
/// The message body is exactly this string, with no payload. Mirroring
/// the `GPUI` `Esc` behaviour, the host should exit fullscreen first if
/// fullscreen, and otherwise leave the player. See [`build_embed_html`]
/// for the full interaction contract.
pub(crate) const IPC_BACK: &str = "vistora-back";

/// `IPC` message body posted by the embedded page when the user
/// presses `</>` or `,</>.`: the host should cycle playback speed
/// (issue #67). Host-owned like fullscreen because the cycle list
/// and its persistence live in the shell; the page also bumps the
/// `spd` polling counter so a lost post still fires exactly once.
pub(crate) const IPC_SPEED_CYCLE: &str = "vistora-speed-cycle";

/// `IPC` message body posted by the embedded page when the user
/// presses `n`: the host should play the verified next episode
/// (issue #67; the shell gates on its verified-neighbour flags).
/// The page also bumps the `nxt` polling counter.
pub(crate) const IPC_NEXT_EPISODE: &str = "vistora-next-episode";

/// `IPC` message body posted by the embedded page when the user
/// presses `p`: the host should play the verified previous episode
/// (issue #67; same verified-flag gate as [`IPC_NEXT_EPISODE`]).
/// The page also bumps the `prv` polling counter.
pub(crate) const IPC_PREV_EPISODE: &str = "vistora-prev-episode";

/// Classify a playback target (local path, `http(s)` URL, magnet URI,
/// web page, or bare title) by whether the embedded player can play it.
///
/// The decision is purely lexical and mirrors the ordering in
/// `library_service::classify`: magnets first, then the container
/// extension of whatever remains. Query strings and fragments are
/// stripped before the extension is read (signed `CDN` links still
/// classify, and a `.mp4` hiding in a watch-page query does not), and
/// matching is case-insensitive. No filesystem existence probe is made,
/// unlike `library_service::classify`'s local-file branch: a local path
/// ending in `.mp4` is embeddable whether or not it exists yet, so the
/// caller should confirm existence before building player `HTML`.
#[must_use]
pub(crate) fn classify_embeddable(target: &str) -> EmbedCapability {
    let target = target.trim();
    if target.is_empty() || media::is_magnet(target) {
        return EmbedCapability::Unknown;
    }
    let Some(ext) = container_extension(target) else {
        return EmbedCapability::Unknown;
    };
    if EMBEDDABLE_EXTENSIONS.contains(&ext.as_str()) {
        EmbedCapability::Embeddable
    } else if EXTERNAL_ONLY_EXTENSIONS.contains(&ext.as_str()) {
        EmbedCapability::ExternalOnly
    } else {
        EmbedCapability::Unknown
    }
}

/// What the embedded player should do with a target: play it directly,
/// try a fast copy-remux first (codec probe decides), or report it as
/// not embeddable. Derived purely from the container via
/// [`classify_embeddable`]; whether a plan is *actionable* for a given
/// source (a local file can be remuxed on disk; a magnet-served
/// localhost URL may not be) is the caller's decision.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum EmbedPlan {
    /// Browser-playable container: load it in the embedded player.
    Direct,
    /// A container browsers cannot decode, but which often carries
    /// `H.264`/`AAC` that can be copy-remuxed into `MP4` without
    /// re-encoding (Matroska / MPEG-TS family). Eligibility still
    /// depends on the probed codecs.
    RemuxCandidate,
    /// A known container browsers cannot decode and which is not a
    /// plausible copy-remux source (e.g. `.avi`, `.wmv`, `.mpd`).
    ExternalOnly,
    /// Not decidable from the target string (magnet, web page, bare
    /// title, extensionless or unrecognised extension).
    #[default]
    Unknown,
}

/// Containers that often carry `H.264`/`AAC` and can be copy-remuxed
/// to `MP4` with `ffmpeg -c copy` when the codecs allow.
const REMUX_CANDIDATE_EXTENSIONS: &[&str] = &["m2ts", "mkv", "mts", "ts"];

/// Plan how (or whether) the embedded player can play `target`.
///
/// [`EmbedCapability::Embeddable`] maps to [`EmbedPlan::Direct`],
/// [`EmbedCapability::Unknown`] to [`EmbedPlan::Unknown`], and
/// [`EmbedCapability::ExternalOnly`] splits by container: the
/// Matroska/MPEG-TS family (`REMUX_CANDIDATE_EXTENSIONS`) becomes
/// [`EmbedPlan::RemuxCandidate`], everything else
/// [`EmbedPlan::ExternalOnly`]. The extension is read from the last
/// path segment with query/fragment stripped, so both local paths
/// (`/films/Sintel.mkv`) and served localhost URLs
/// (`http://127.0.0.1:3347/Sintel.mkv`) classify alike; magnets and
/// web pages stay [`EmbedPlan::Unknown`].
#[must_use]
pub(crate) fn embed_plan(target: &str) -> EmbedPlan {
    match classify_embeddable(target) {
        EmbedCapability::Embeddable => EmbedPlan::Direct,
        EmbedCapability::Unknown => EmbedPlan::Unknown,
        EmbedCapability::ExternalOnly => {
            let is_candidate = container_extension(target)
                .is_some_and(|ext| REMUX_CANDIDATE_EXTENSIONS.contains(&ext.as_str()));
            if is_candidate {
                EmbedPlan::RemuxCandidate
            } else {
                EmbedPlan::ExternalOnly
            }
        }
    }
}

/// The lowercased container token for `target` when the container is
/// *known* — i.e. [`classify_embeddable`] reaches a verdict other than
/// [`EmbedCapability::Unknown`] — and `None` otherwise (magnet, web
/// page, bare title, extensionless, or unrecognised extension).
///
/// This is the accessor behind `playback_decision::assess`'s
/// `SourceAssessment::container`: the raw [`container_extension`]
/// helper also returns tokens for unknown bare words (`"watch"`,
/// `"sintel"`), which are not containers and must not be presented
/// as such.
#[must_use]
pub(crate) fn known_container_token(target: &str) -> Option<String> {
    if matches!(classify_embeddable(target), EmbedCapability::Unknown) {
        return None;
    }
    container_extension(target)
}

/// Whether `container` names a container a browser can play natively
/// (or, for `.m3u8`, with the `hls.js` bootstrap from
/// [`build_embed_html`]).
///
/// `container` may be a bare extension (`"mp4"`, `".MP4"`), a full path
/// or URL (its extension is used, query and fragment stripped), or a
/// `MIME` type (`"video/mp4"`, `"audio/mpeg"`,
/// `"application/vnd.apple.mpegurl"`). This is a container-level
/// judgement only; exotic codecs inside a playable container (for
/// example `HEVC` in `.mov`) can still fail in a given browser.
#[must_use]
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "used only by this module's unit tests")
)]
pub(crate) fn is_browser_playable_container(container: &str) -> bool {
    container_extension(container).is_some_and(|ext| EMBEDDABLE_EXTENSIONS.contains(&ext.as_str()))
}

/// The `MIME` type for a target's container, if it is a common one.
///
/// `url` may equally be a local path or a bare extension/`MIME` type;
/// the same normalisation as [`is_browser_playable_container`] applies.
/// Returns `None` for extensionless targets, web pages, magnets, and
/// unrecognised extensions. External-only containers (for example
/// `.mkv`) still map to their well-known type.
#[must_use]
pub(crate) fn mime_for(url: &str) -> Option<&'static str> {
    let ext = container_extension(url)?;
    MIME_TABLE
        .iter()
        .find(|(candidate, _)| *candidate == ext.as_str())
        .map(|(_, mime)| *mime)
}

/// Build a complete standalone `HTML` document embedding one stream in
/// a black, full-viewport `<video id="v" playsinline
/// preload="metadata">` element, plus the `window.__vistora` bridge the
/// `Rust` side drives through `JavaScript` evaluation in the web view:
///
/// * `play()`, `pause()` — transport controls (`play()` swallows the
///   promise rejection a `getUserMedia`-less autoplay/`NotAllowedError`
///   would otherwise surface as an unhandled rejection).
/// * `seek(t)` — seek to `t` seconds, clamped to `[0, duration]` when
///   the duration is known; non-finite input is ignored.
/// * `setVolume(v)` — set volume, clamped to `[0, 1]`.
/// * `toggleMute()` — flip the muted flag.
/// * `setSpeed(r)` — set `playbackRate`, clamped to `0.25..=4.0`
///   (non-finite input ignored).
/// * `setLoop(a, b)` / `clearLoop()` — A–B loop (issue #67): a
///   `timeupdate` listener seeks back to A when playback reaches
///   B (only for a valid `a < b` range; invalid B clears bridge-
///   side, mirroring the host's marker validation). `state()`
///   reports `loopA`/`loopB` (`null` when unset).
/// * `selectAudioTrack(i)` — enable audio track `i` (and disable the
///   others) when the engine exposes `el.audioTracks`; a safe no-op
///   otherwise. `state()` reports `ac` (audio-track count, `-1` when
///   unsupported — WebKitGTK may not expose `audioTracks` at all) and
///   `aa` (active/enabled index, `-1` when none/unsupported).
/// * `setSubtitles(enabled)` / `setSubOffset(sec)` /
///   `setSubSize(pct)` — subtitle track mode, cue-time offset
///   (clamped `±10s`), and `::cue` size (clamped `50..=300%`);
///   no-ops when no track is present (see
///   [`build_embed_html_with_subtitles`]).
/// * `ready()` — whether metadata has loaded (`readyState >= 1`).
/// * `state()` — `{ t, d, paused, buffered, error, errorMessage }`:
///   current time, duration (`0` while unknown/`NaN`), paused flag,
///   buffered-ahead end in seconds (`0` when nothing is buffered),
///   the media error code (`0` when `el.error` is null), and its
///   message (`''` when null), plus `vol` (element volume, `0..=1`),
///   `muted`, `ended`, and `rate` (`playbackRate`) so page-side
///   mute/seek/ending reconcile into the host UI, plus `esc`/`fs`
///   command counters and
///   `lastKey` (see "Command counters (polling fallback)" below),
///   `vw` (video width) and `vt`
///   (video-track count, `-1` when
///   unsupported) — `vt == 0` with playback advancing means audio is
///   playing but no video track was decoded. The error fields are
///   how the host distinguishes genuinely unplayable media (for
///   example an unsupported codec) from a temporary
///   network/loading failure.
///
/// Mouse and keyboard interaction is handled by the page itself,
/// because the native web-view surface owns focus and events over the
/// video while it is playing: `GPUI` keybindings and clicks never
/// reach the host app during playback. The bridge therefore owns:
///
/// * Single click on the video toggles play/pause *locally* in the
///   page. The first click arms a `pendingClick` debounce timer
///   (`260ms`); only when it expires does the toggle happen, with the
///   same `el.play()` promise-catch semantics as the `play()` bridge
///   member. The toggle is page-local — the host `UI` learns about it
///   on its next state poll (within ~`700ms`) and reconciles its
///   transport icons from `state()`/dataset.
/// * Double-click must not double-toggle: a second click within the
///   debounce window cancels the pending timer (`clearTimeout`) and
///   posts [`IPC_FULLSCREEN`] to the host (exactly one post per
///   double-click gesture; the `dblclick` listener likewise clears a
///   still-pending timer and posts, as a fallback for environments
///   where the second `click` is not delivered). The host toggles
///   fullscreen in response.
/// * Keyboard, via a capture-phase `window` `keydown` listener that
///   ignores events whose target is an `input`, `textarea`, or
///   `contentEditable` element (so embedded page fields keep working),
///   and refreshes `lastActivity` like the existing activity listener
///   (which also covers `keydown`):
///   `Esc` → `preventDefault()` + post [`IPC_BACK`] (the host exits
///   fullscreen first, then leaves the player, mirroring `GPUI`
///   `Esc`); `f`/`F` with no `ctrl`/`meta`/`alt` → post
///   [`IPC_FULLSCREEN`]; `Space` → `preventDefault()` + local
///   play/pause toggle; `ArrowLeft`/`ArrowRight` → local seek of
///   `currentTime ∓/+ 10s`, clamped to `[0, duration]` when the
///   duration is finite (same clamp as the `seek(t)` bridge member);
///   `m`/`M` → local `toggleMute` (`el.muted` flip + `sync()`);
///   `ArrowUp`/`ArrowDown` → local volume `±0.1` (unmuting, like the
///   host `SetVolume` handler); digits `1`-`9` → local seek to that
///   tenth of the duration (only when finite/positive);
///   `</>`/`,`/`.` (no ctrl/meta/alt) → post [`IPC_SPEED_CYCLE`]
///   (the host's `CycleSpeed`, persisted shell-side), `n`/`N` →
///   [`IPC_NEXT_EPISODE`], `p`/`P` → [`IPC_PREV_EPISODE`] (issue
///   #67; the host gates episodes on its verified-neighbour flags).
///   Volume/digit seeks stay page-local like `ArrowLeft`/`Space`
///   (no IPC, no counter — the host reconciles `vol`/`t`/`d` by
///   polling, and the two focus surfaces are exclusive), while the
///   three host-owned gestures also bump `spd`/`nxt`/`prv` counters
///   so the polling fallback fires them exactly once (deduped
///   against the `IPC` fast path host-side).
///
/// `IPC` posts go through a guarded `postToHost(msg)` helper that calls
/// `window.ipc.postMessage(msg)` when the host's `with_ipc_handler`
/// (`wry`; `WebKitGTK` and `WebView2`) provided it, and silently no-ops
/// otherwise (for example when the generated `HTML` is opened in a
/// plain browser). Message bodies are exactly [`IPC_FULLSCREEN`] /
/// [`IPC_BACK`] with no payload; routing them (fullscreen toggle,
/// back/exit-player) is the host's responsibility. Local actions
/// (play/pause toggle, seek, mute) never post: the host observes them
/// through its normal `state()`/dataset polling.
///
/// Command counters (polling fallback): `IPC` delivery from the page
/// is best-effort — `WebKitGTK`/`GTK` may not deliver a keydown to page
/// `JavaScript` reliably, and `window.ipc.postMessage` can silently
/// no-op — so the `Esc`/fullscreen gestures also bump plain-number
/// counters that the host reads back through its existing `state()`
/// poll, which is known to reach the host. `state()` therefore
/// additionally returns `esc`, `fs`, and `lastKey`: `esc` increments
/// by one every time the `Esc` branch runs (in addition to its
/// [`IPC_BACK`] post), and `fs` increments by one every time a
/// fullscreen toggle is triggered from the page — a double-click
/// gesture that posts [`IPC_FULLSCREEN`] (either the second-click
/// debounce-cancel post or the `dblclick` fallback post, which are
/// mutually exclusive per gesture) and the `f`/`F` key branch.
/// Click-toggle, seek, and mute stay page-local and have no counters.
/// The host polls `state()`, compares `esc`/`fs` against the counts
/// it has already acted on (deduplicated against the `IPC` fast path,
/// so a gesture delivered both ways fires only once), and fires any
/// missing command itself. Both counters start at `0` on a fresh page
/// load and reset to `0` on every page reload, so the host must
/// re-baseline its seen counts on (re)load — a value going backwards
/// means the page reloaded, not that commands were un-fired.
/// `lastKey` is the `event.key` of the most recent `keydown` the page
/// received (`''` before any, and unchanged by keys ignored because
/// their target is a form field/`contentEditable` element) — a
/// diagnostic for the host logs showing whether keydowns arrive at
/// all, and as what.
///
/// The video element also mirrors progress onto dataset attributes for
/// polling without a return-value channel: `data-wx-ready`,
/// `data-wx-time`, `data-wx-duration`, `data-wx-paused`,
/// `data-wx-buffered`, `data-wx-error`, and `data-wx-error-message`
/// (readable in `JavaScript` as `dataset.wxReady` etc.), refreshed on
/// `loadedmetadata`, `timeupdate`, `play`, `pause`, `seeked`, `error`,
/// and related events. The `error` listener is registered in capture
/// phase on the video element, because an error on a child `<source>`
/// element does not bubble in all browsers. There are deliberately no
/// native `controls`: the host `UI` owns transport and polls the
/// bridge/dataset.
///
/// `title` fills the document `<title>` and `source_url` the stream
/// `src`; `mime`, when non-empty after trimming, becomes the
/// `<source type="…">` hint. Both are escaped for their contexts
/// (title as `HTML` text, URL as an attribute and, for `HLS`, as a
/// `JavaScript` string literal that cannot break out of its `<script>`
/// block), so hostile titles/URLs cannot inject markup. For `.m3u8`
/// sources (by extension, or by an `HLS` `mime`) the `hls.js` `CDN`
/// script and its `loadSource`/`attachMedia` bootstrap are included,
/// with native `HLS` as the fallback where `hls.js` is unavailable; no
/// `<source>` element is emitted then, because `hls.js` must own the
/// element's `src`.
/// One subtitle `<track>` for [`build_embed_html_with_subtitles`].
/// `src` is a ready-to-use URL (the shell builds `file:///` URLs for
/// on-disk WebVTT exactly like local video sources); it is
/// attribute-escaped here regardless. `size_percent` seeds the
/// `::cue` font size and is clamped to `50..=300`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SubtitleTrack {
    /// Track source URL (already resolved, e.g. a `file:///` URL).
    pub src: String,
    /// BCP-47 language tag for `srclang`, when known.
    pub lang: Option<String>,
    /// Human-readable track label; defaults to `"Subtitles"`.
    pub label: Option<String>,
    /// Initial `::cue` font size in percent (clamped `50..=300`).
    pub size_percent: u32,
}

/// Clamp a `::cue` font-size percent to the supported range.
#[must_use]
fn clamp_subtitle_size_percent(percent: u32) -> u32 {
    percent.clamp(50, 300)
}

/// [`build_embed_html`] without a subtitle track (unchanged output).
#[must_use]
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "used only by this module's unit tests")
)]
pub(crate) fn build_embed_html(title: &str, source_url: &str, mime: Option<&str>) -> String {
    build_embed_html_with_subtitles(title, source_url, mime, None)
}

/// Like [`build_embed_html`], plus an optional subtitle `<track>`:
/// when `subtitle` is present the page gains a
/// `<track kind="subtitles" … default>` inside the `<video>`, a
/// `::cue` style rule (id `wx-sub-style`, seeded at the track's size
/// percent), and the bridge gains `setSubtitles(enabled)`,
/// `setSubOffset(sec)`, and `setSubSize(pct)` (present in every
/// page; no-ops without a track).
///
/// Delay mechanism and its honest limits: `setSubOffset` snapshots
/// each loaded cue's original start/end times on first use, then
/// rewrites them by the clamped delta (`±10s`, never before `0`) on
/// every change; `setSubtitles` toggles `textTracks[0].mode`
/// between `showing`/`hidden`. Both depend on WebKitGTK honouring
/// `VTTCue.startTime` writes and `::cue` styling for a `file://`
/// track loaded from a `file://` page — spec-supported, but not
/// verifiable headlessly; manual GUI verification is a residual.
///
/// `title`/`source_url`/`mime` are escaped exactly as in
/// [`build_embed_html`]; the track's `src`/`srclang`/`label` are
/// attribute-escaped the same way.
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

    let mut html = String::with_capacity(2048);
    html.push_str(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>",
    );
    html.push_str(&escape_html_text(title));
    html.push_str(
        "</title>\n<style>\
         html,body{margin:0;height:100%;background:#000}\
         video{display:block;width:100%;height:100%;background:#000}\
         </style>\n",
    );
    if let Some(track) = subtitle {
        let percent = clamp_subtitle_size_percent(track.size_percent);
        let _ = writeln!(
            html,
            "<style id=\"wx-sub-style\">video::cue{{font-size:{percent}%;\
             background:rgba(0,0,0,0.75);color:#fff}}</style>"
        );
    }
    if hls {
        let _ = writeln!(html, "<script src=\"{HLS_CDN_URL}\"></script>");
    }
    html.push_str(
        "</head>\n<body>\n\
         <video id=\"v\" playsinline preload=\"metadata\" \
         data-wx-ready=\"false\" data-wx-time=\"0\" data-wx-duration=\"0\" \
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
    html.push_str(BRIDGE_SCRIPT_PREFIX);
    if hls {
        html.push_str(HLS_BOOTSTRAP_PREFIX);
        html.push_str(&escape_js_string(source));
        html.push_str(HLS_BOOTSTRAP_SUFFIX);
    }
    html.push_str(BRIDGE_SCRIPT_SUFFIX);
    html
}

/// Bridge script up to (and including) the event-listener wiring. The
/// `HLS` bootstrap, when present, is spliced between this prefix and
/// [`BRIDGE_SCRIPT_SUFFIX`] so ordering stays: helpers, bridge object,
/// listeners, source attachment, final sync. Kept flush-left because
/// the contents of a raw string are emitted verbatim.
const BRIDGE_SCRIPT_PREFIX: &str = r"<script>
(function () {
  var el = document.getElementById('v');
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
  function firstTextTrack() {
    try { return (el.textTracks && el.textTracks.length > 0) ? el.textTracks[0] : null; } catch (e) { return null; }
  }
  function subMode() { var t = firstTextTrack(); return t ? String(t.mode || '') : ''; }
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
    if (subEnabled) {
      var t = firstTextTrack();
      if (t) { try { t.mode = 'showing'; } catch (e) {} }
    }
    applySubOffset();
  });
  window.__vistora = {
    play() { var p = el.play(); if (p && p.catch) { p.catch(function () {}); } sync(); },
    pause() { el.pause(); sync(); },
    seek(t) {
      var n = Number(t);
      if (!isFinite(n)) { return; }
      n = Math.max(n, 0);
      if (isFinite(el.duration)) { n = Math.min(n, el.duration); }
      el.currentTime = n;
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
    setSubtitles(enabled) {
      subEnabled = !!enabled;
      var t = firstTextTrack();
      if (t) { try { t.mode = subEnabled ? 'showing' : 'hidden'; } catch (e) {} }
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
      n = Math.round(Math.min(Math.max(n, 50), 300));
      var st = document.getElementById('wx-sub-style');
      if (st) { st.textContent = 'video::cue{font-size:' + n + '%;background:rgba(0,0,0,0.75);color:#fff}'; }
      sync();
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
        lastKey: lastKey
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
  el.addEventListener('click', function () {
    if (pendingClick !== null) {
      clearTimeout(pendingClick);
      pendingClick = null;
      fsSeq++;
      postToHost('vistora-fullscreen');
      return;
    }
    pendingClick = setTimeout(function () {
      pendingClick = null;
      togglePlay();
    }, 260);
  });
  el.addEventListener('dblclick', function () {
    if (pendingClick !== null) {
      clearTimeout(pendingClick);
      pendingClick = null;
      fsSeq++;
      postToHost('vistora-fullscreen');
    }
  });
  window.addEventListener('keydown', function (event) {
    var target = event.target;
    if (target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable)) { return; }
    lastKey = event.key || '';
    lastActivity = Date.now();
    if (event.key === 'Escape') {
      event.preventDefault();
      escSeq++;
      postToHost('vistora-back');
    } else if ((event.key === 'f' || event.key === 'F') && !event.ctrlKey && !event.metaKey && !event.altKey) {
      fsSeq++;
      postToHost('vistora-fullscreen');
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

/// Closing part of the bridge script, after any `HLS` bootstrap.
const BRIDGE_SCRIPT_SUFFIX: &str = r"  sync();
})();
</script>
</body>
</html>
";

/// Opening of the `HLS` bootstrap spliced into the bridge script: the
/// escaped source URL (a `JavaScript` string literal body) goes between
/// this prefix and [`HLS_BOOTSTRAP_SUFFIX`]. Flush-left raw string, like
/// the bridge script constants above.
const HLS_BOOTSTRAP_PREFIX: &str = r#"  var sourceUrl = ""#;

/// Remainder of the `HLS` bootstrap, after the escaped source URL.
const HLS_BOOTSTRAP_SUFFIX: &str = r#"";
  if (window.Hls && window.Hls.isSupported()) {
    var hls = new window.Hls();
    hls.loadSource(sourceUrl);
    hls.attachMedia(el);
  } else if (el.canPlayType('application/vnd.apple.mpegurl')) {
    el.src = sourceUrl;
  }
"#;

/// Whether a source is an `HLS` playlist: by `.m3u8` extension on the
/// URL, or by a caller-supplied `HLS` `MIME` type when the URL itself
/// is extensionless.
fn is_hls_source(source_url: &str, mime: Option<&str>) -> bool {
    let by_url = container_extension(source_url).is_some_and(|ext| ext == "m3u8");
    let by_mime = mime.is_some_and(mime_is_hls);
    by_url || by_mime
}

/// Whether a `MIME` type denotes `HLS` (params ignored).
fn mime_is_hls(mime: &str) -> bool {
    container_extension(mime).is_some_and(|ext| ext == "m3u8")
}

/// Map a lowercased, parameter-free `MIME` type to the container token
/// used by the extension tables. Returns `None` for types outside the
/// known tables; the caller then falls back to the subtype token.
fn mime_container_token(mime: &str) -> Option<&'static str> {
    match mime {
        "audio/mp4" => Some("m4a"),
        "video/mp4" | "video/m4v" => Some("mp4"),
        "video/webm" | "audio/webm" => Some("webm"),
        "video/quicktime" => Some("mov"),
        "video/x-matroska" => Some("mkv"),
        "video/x-msvideo" => Some("avi"),
        "video/mp2t" => Some("ts"),
        "video/x-flv" => Some("flv"),
        "video/x-ms-wmv" => Some("wmv"),
        "audio/x-ms-wma" => Some("wma"),
        "video/mpeg" => Some("mpeg"),
        "application/dash+xml" => Some("mpd"),
        "application/vnd.apple.mpegurl" | "application/x-mpegurl" => Some("m3u8"),
        "audio/mpeg" => Some("mp3"),
        "audio/aac" | "audio/x-aac" => Some("aac"),
        "audio/flac" | "audio/x-flac" => Some("flac"),
        "audio/wav" | "audio/x-wav" | "audio/wave" => Some("wav"),
        "audio/ogg" => Some("ogg"),
        "video/ogg" => Some("ogv"),
        "audio/opus" => Some("opus"),
        _ => None,
    }
}

/// Normalise a target to its lowercased container token (extension
/// without the dot), or `None` when there is no usable token.
///
/// Query strings and fragments are stripped first, so a token can
/// never leak in from `?v=film.mp4`. A bare token (`"mp4"`, `"MP4"`),
/// a dotted token (`".mp4"`), a path/URL (last segment's extension,
/// `/` or `\` separated), and a `MIME` type (`"video/mp4"`,
/// `"application/x-mpegURL; charset=utf-8"`) all normalise. A
/// percent-encoded dot (`%2E`) is honoured when the last segment has
/// no literal dot, matching the embedded torrent range server's
/// percent-encoded filenames.
fn container_extension(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_query = trimmed.split(['?', '#']).next().unwrap_or(trimmed);

    // MIME type/subtype: exactly one '/', a known top-level type, and
    // no URL scheme or Windows path separator. Relative paths such as
    // "dir/file.mp4" do not qualify (unknown top-level "dir") and fall
    // through to segment handling below.
    let is_mime_like = !without_query.contains("://")
        && !without_query.contains('\\')
        && without_query.matches('/').count() == 1
        && without_query.split_once('/').is_some_and(|(top_level, _)| {
            [
                "application",
                "audio",
                "example",
                "font",
                "image",
                "message",
                "model",
                "multipart",
                "text",
                "video",
            ]
            .iter()
            .any(|known| top_level.eq_ignore_ascii_case(known))
        });
    if is_mime_like {
        let mime = without_query
            .split(';')
            .next()
            .unwrap_or(without_query)
            .trim()
            .to_ascii_lowercase();
        if let Some(token) = mime_container_token(&mime) {
            return Some(token.to_string());
        }
        let subtype = mime.split('/').next_back().unwrap_or(&mime);
        let token = subtype.rsplit('.').next().unwrap_or(subtype);
        return (!token.is_empty()).then(|| token.to_string());
    }

    let segment = without_query
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(without_query)
        .trim();
    if segment.is_empty() {
        return None;
    }
    if let Some((_stem, ext)) = segment.rsplit_once('.') {
        return (!ext.is_empty()).then(|| ext.to_ascii_lowercase());
    }
    let lower = segment.to_ascii_lowercase();
    if let Some((_stem, ext)) = lower.rsplit_once("%2e") {
        return (!ext.is_empty()).then(|| ext.to_string());
    }
    Some(lower)
}

/// Escape text for an `HTML` text context (`<title>` body): the five
/// markup-significant characters become entities, so embedded markup
/// can never become elements.
fn escape_html_text(input: &str) -> String {
    escape_html(input, false)
}

/// Escape text for a double-quoted `HTML` attribute value: like
/// [`escape_html_text`], plus tab/newline/carriage-return as numeric
/// entities so they cannot be normalised into a delimiter.
fn escape_html_attr(input: &str) -> String {
    escape_html(input, true)
}

fn escape_html(input: &str, attribute: bool) -> String {
    let mut escaped = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            '\t' if attribute => escaped.push_str("&#9;"),
            '\n' if attribute => escaped.push_str("&#10;"),
            '\r' if attribute => escaped.push_str("&#13;"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

/// Escape a string for a double-quoted `JavaScript` string literal in
/// an inline `<script>` block. Besides the quote/backslash/control
/// escapes, `<`, `>`, and `&` become `\uXXXX` sequences, which makes a
/// `</script>` breakout impossible, and the `U+2028`/`U+2029` line
/// separators (raw `LineTerminator`s in older `JavaScript` grammars)
/// are escaped too.
fn escape_js_string(input: &str) -> String {
    let mut escaped = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' => escaped.push_str("\\\\"),
            '"' => escaped.push_str("\\\""),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            '<' => escaped.push_str("\\u003c"),
            '>' => escaped.push_str("\\u003e"),
            '&' => escaped.push_str("\\u0026"),
            '\u{2028}' => escaped.push_str("\\u2028"),
            '\u{2029}' => escaped.push_str("\\u2029"),
            ch if ch.is_control() => {
                let _ = write!(escaped, "\\u{:04x}", u32::from(ch));
            }
            _ => escaped.push(ch),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::{
        EmbedCapability, EmbedPlan, IPC_BACK, IPC_FULLSCREEN, IPC_NEXT_EPISODE, IPC_PREV_EPISODE,
        IPC_SPEED_CYCLE, build_embed_html, classify_embeddable, embed_plan, escape_html_attr,
        escape_html_text, escape_js_string, is_browser_playable_container, known_container_token,
        mime_for,
    };

    #[test]
    fn classify_embeddable_table() {
        use EmbedCapability::{Embeddable, ExternalOnly, Unknown};

        let cases: &[(&str, EmbedCapability)] = &[
            // Embeddable containers, remote and local, any case, signed
            // URLs included (query/fragment stripped before reading ext).
            (
                "https://cdn.example.com/film.mp4?token=1&sig=.mkv",
                Embeddable,
            ),
            ("https://cdn.example.com/Film.MP4#t=10", Embeddable),
            ("https://cdn.example.com/film.m4v", Embeddable),
            ("/home/user/film.m4v", Embeddable),
            (r"C:\Users\playground\Videos\clip.webm", Embeddable),
            ("movie.mov", Embeddable),
            ("movie.ogv", Embeddable),
            ("sound.ogg", Embeddable),
            ("sound.oga", Embeddable),
            ("track.mp3", Embeddable),
            ("track.m4a", Embeddable),
            ("track.aac", Embeddable),
            ("track.opus", Embeddable),
            ("track.wav", Embeddable),
            ("track.flac", Embeddable),
            ("https://cdn.example.com/live.m3u8?sig=abc", Embeddable),
            // Embedded torrent range server shape: the filename (and its
            // extension) survives, percent-encoded where needed.
            ("http://127.0.0.1:3347/Sintel.mp4", Embeddable),
            ("http://127.0.0.1:3347/My%20Film%2Emp4", Embeddable),
            ("  https://cdn.example.com/trimmed.mp4  ", Embeddable),
            // Known containers browsers cannot decode.
            ("movie.mkv", ExternalOnly),
            ("movie.avi", ExternalOnly),
            ("movie.ts", ExternalOnly),
            ("movie.m2ts", ExternalOnly),
            ("movie.mts", ExternalOnly),
            ("movie.flv", ExternalOnly),
            ("movie.wmv", ExternalOnly),
            ("movie.mpg", ExternalOnly),
            ("movie.mpeg", ExternalOnly),
            ("https://cdn.example.com/manifest.mpd?token=1", ExternalOnly),
            ("song.wma", ExternalOnly),
            ("https://cdn.example.com/FILM.MKV?x=1", ExternalOnly),
            // A resolved magnet stream in .mkv stays external-only.
            ("http://127.0.0.1:3347/Sintel.mkv", ExternalOnly),
            // Magnets: unknown even when the dn= parameter names a file.
            ("magnet:?xt=urn:btih:abc&dn=film.mp4", Unknown),
            ("MAGNET:?xt=urn:btih:abc&dn=film.mkv", Unknown),
            // Web pages, titles, and extensionless streams: unknown. A
            // media extension inside the query must not leak through.
            ("https://www.youtube.com/watch?v=abc123", Unknown),
            ("https://example.com/watch?v=film.mp4", Unknown),
            ("https://cdn.example.com/stream/12345", Unknown),
            ("http://127.0.0.1:3347/media", Unknown),
            ("Sintel", Unknown),
            ("Sintel.2010", Unknown),
            ("https://example.com/poster.jpg", Unknown),
            ("https://example.com/movie.torrent", Unknown),
            ("movie.", Unknown),
            ("https://example.com/movie.mp4/", Unknown),
            ("", Unknown),
            ("   ", Unknown),
        ];
        for (target, expected) in cases {
            assert_eq!(classify_embeddable(target), *expected, "target: {target:?}");
        }
    }

    #[test]
    fn every_direct_media_extension_is_classified() {
        // Every extension crate::media::is_direct_media accepts must land
        // in exactly one bucket, never Unknown.
        let extensions = [
            ".mp4", ".m4v", ".mkv", ".webm", ".ogv", ".mov", ".avi", ".flv", ".ts", ".m2ts",
            ".mpg", ".mpeg", ".m3u8", ".mpd", ".mp3", ".m4a", ".aac", ".flac", ".ogg", ".opus",
            ".wav", ".wma",
        ];
        for ext in extensions {
            let target = format!("https://cdn.example.com/file{ext}?token=1");
            assert_ne!(
                classify_embeddable(&target),
                EmbedCapability::Unknown,
                "extension: {ext}"
            );
        }
    }

    #[test]
    fn browser_playable_container_accepts_ext_path_and_mime() {
        for playable in [
            "mp4",
            ".MP4",
            "webm",
            "video/mp4",
            "audio/mpeg",
            "audio/mp4",
            "application/vnd.apple.mpegurl",
            "application/x-mpegURL; charset=utf-8",
            "https://cdn.example.com/a.m3u8?sig=1",
            r"C:\Videos\a.mov",
        ] {
            assert!(
                is_browser_playable_container(playable),
                "playable: {playable:?}"
            );
        }
        for not_playable in [
            "mkv",
            ".mkv",
            "video/x-matroska",
            "video/mpeg",
            "mpd",
            "",
            "   ",
            "https://www.youtube.com/watch?v=abc.mp4",
        ] {
            assert!(
                !is_browser_playable_container(not_playable),
                "not playable: {not_playable:?}"
            );
        }
    }

    #[test]
    fn mime_for_maps_common_containers() {
        let cases: &[(&str, Option<&str>)] = &[
            ("https://cdn.example.com/a.mp4?token=1", Some("video/mp4")),
            ("https://cdn.example.com/A.MKV", Some("video/x-matroska")),
            ("/home/user/a.mov", Some("video/quicktime")),
            ("a.webm", Some("video/webm")),
            ("a.ogv", Some("video/ogg")),
            ("a.ogg", Some("audio/ogg")),
            ("a.m3u8", Some("application/vnd.apple.mpegurl")),
            ("a.mpd", Some("application/dash+xml")),
            ("a.mp3", Some("audio/mpeg")),
            ("a.m4a", Some("audio/mp4")),
            ("a.aac", Some("audio/aac")),
            ("a.flac", Some("audio/flac")),
            ("a.wav", Some("audio/wav")),
            ("a.avi", Some("video/x-msvideo")),
            ("a.ts", Some("video/mp2t")),
            ("a.wmv", Some("video/x-ms-wmv")),
            ("video/mp4", Some("video/mp4")),
            ("https://example.com/watch?v=abc", None),
            ("magnet:?xt=urn:btih:abc&dn=a.mp4", None),
            ("", None),
        ];
        for (target, expected) in cases {
            assert_eq!(mime_for(target), *expected, "target: {target:?}");
        }
    }

    #[test]
    fn embed_plan_table() {
        let cases: &[(&str, EmbedPlan)] = &[
            // Direct: browser-playable containers, local and remote.
            (
                "https://cdn.example.com/film.mp4?token=1",
                EmbedPlan::Direct,
            ),
            ("https://cdn.example.com/film.webm", EmbedPlan::Direct),
            ("https://cdn.example.com/live.m3u8", EmbedPlan::Direct),
            ("/home/user/film.mp4", EmbedPlan::Direct),
            (r"C:\Users\playground\Videos\clip.webm", EmbedPlan::Direct),
            ("http://127.0.0.1:3347/Sintel.mp4", EmbedPlan::Direct),
            // Remux candidates: Matroska / MPEG-TS containers that
            // commonly carry H.264/AAC, as local paths and as served
            // localhost URLs (callers decide if a remux is feasible
            // for the latter; the plan is container-only).
            ("/home/user/film.mkv", EmbedPlan::RemuxCandidate),
            ("movie.MKV", EmbedPlan::RemuxCandidate),
            (r"C:\Videos\Film.mkv", EmbedPlan::RemuxCandidate),
            (
                "http://127.0.0.1:3347/Sintel.mkv",
                EmbedPlan::RemuxCandidate,
            ),
            (
                "http://127.0.0.1:3347/My%20Film%2Emkv",
                EmbedPlan::RemuxCandidate,
            ),
            ("/home/user/film.ts", EmbedPlan::RemuxCandidate),
            ("movie.m2ts", EmbedPlan::RemuxCandidate),
            ("movie.mts", EmbedPlan::RemuxCandidate),
            (
                "https://cdn.example.com/film.ts?sig=1",
                EmbedPlan::RemuxCandidate,
            ),
            // External only: known containers that are not plausible
            // copy-remux sources.
            ("/home/user/film.avi", EmbedPlan::ExternalOnly),
            ("movie.wmv", EmbedPlan::ExternalOnly),
            ("movie.flv", EmbedPlan::ExternalOnly),
            ("movie.mpg", EmbedPlan::ExternalOnly),
            ("movie.mpeg", EmbedPlan::ExternalOnly),
            (
                "https://cdn.example.com/manifest.mpd",
                EmbedPlan::ExternalOnly,
            ),
            ("http://127.0.0.1:3347/Sintel.avi", EmbedPlan::ExternalOnly),
            // Unknown: magnets, web pages, titles, extensionless.
            ("magnet:?xt=urn:btih:abc&dn=film.mkv", EmbedPlan::Unknown),
            ("https://www.youtube.com/watch?v=abc123", EmbedPlan::Unknown),
            ("https://example.com/watch?v=film.mp4", EmbedPlan::Unknown),
            ("http://127.0.0.1:3347/media", EmbedPlan::Unknown),
            ("Sintel", EmbedPlan::Unknown),
            ("", EmbedPlan::Unknown),
        ];
        for (target, expected) in cases {
            assert_eq!(embed_plan(target), *expected, "target: {target:?}");
        }
    }

    #[test]
    fn known_container_token_only_for_known_containers() {
        let cases: &[(&str, Option<&str>)] = &[
            ("https://cdn.example.com/Film.MP4?token=1", Some("mp4")),
            ("/home/user/film.mkv", Some("mkv")),
            ("http://127.0.0.1:3347/Sintel.avi", Some("avi")),
            ("track.mp3", Some("mp3")),
            ("video/mp4", Some("mp4")),
            // Unknown classifications carry no container token, even
            // when the last path segment looks like a word/extension.
            ("https://www.youtube.com/watch?v=abc123", None),
            ("https://cdn.example.com/stream/12345", None),
            ("magnet:?xt=urn:btih:abc&dn=film.mp4", None),
            ("Sintel", None),
            ("https://example.com/poster.jpg", None),
            ("", None),
        ];
        for (target, expected) in cases {
            assert_eq!(
                known_container_token(target).as_deref(),
                *expected,
                "target: {target:?}"
            );
        }
    }

    #[test]
    fn embed_html_with_subtitles_injects_track_and_cue_style() {
        use super::{SubtitleTrack, build_embed_html_with_subtitles};
        let track = SubtitleTrack {
            src: "file:///tmp/playr-torrent/x/subtitle.vtt".to_string(),
            lang: Some("en".to_string()),
            label: Some("English".to_string()),
            size_percent: 125,
        };
        let html = build_embed_html_with_subtitles(
            "Sintel",
            "https://cdn.example.com/sintel.mp4",
            Some("video/mp4"),
            Some(&track),
        );
        assert!(
            html.contains(
                "<track kind=\"subtitles\" src=\"file:///tmp/playr-torrent/x/subtitle.vtt\" \
                 srclang=\"en\" label=\"English\" default>"
            ),
            "track element: {html}"
        );
        assert!(html.contains("id=\"wx-sub-style\""), "cue style: {html}");
        assert!(html.contains("font-size:125%"), "cue size: {html}");
        assert!(html.contains("video::cue"), "cue rule: {html}");
        // Bridge subtitle API, present with the track.
        for member in [
            "setSubtitles(enabled)",
            "setSubOffset(sec)",
            "setSubSize(pct)",
        ] {
            assert!(html.contains(member), "bridge member {member}: {html}");
        }
        assert!(html.contains("textTracks"), "textTracks use: {html}");
        assert!(html.contains("subOffset"), "offset state: {html}");
    }

    #[test]
    fn embed_html_subtitle_track_escapes_attributes_and_clamps_size() {
        use super::{SubtitleTrack, build_embed_html_with_subtitles};
        let track = SubtitleTrack {
            src: "file:///tmp/a b\" injected=\"x.vtt".to_string(),
            lang: Some("en\" bad".to_string()),
            label: Some("Bad \"label\"".to_string()),
            size_percent: 0,
        };
        let html =
            build_embed_html_with_subtitles("T", "https://x.example/a.mp4", None, Some(&track));
        assert!(
            html.contains("&quot;"),
            "quotes must be entity-escaped: {html}"
        );
        assert!(
            !html.contains("\" injected=\"x"),
            "no attribute breakout: {html}"
        );
        assert!(html.contains("font-size:50%"), "size clamped low: {html}");

        let huge = SubtitleTrack {
            size_percent: 9999,
            ..track
        };
        let html =
            build_embed_html_with_subtitles("T", "https://x.example/a.mp4", None, Some(&huge));
        assert!(html.contains("font-size:300%"), "size clamped high: {html}");
    }

    #[test]
    fn embed_html_without_subtitles_has_no_track_or_cue_style() {
        use super::build_embed_html_with_subtitles;
        let plain = build_embed_html("Sintel", "https://cdn.example.com/sintel.mp4", None);
        let none = build_embed_html_with_subtitles(
            "Sintel",
            "https://cdn.example.com/sintel.mp4",
            None,
            None,
        );
        assert_eq!(plain, none, "absent track keeps the legacy page");
        assert!(!plain.contains("<track"), "no track element: {plain}");
        assert!(
            !plain.contains("<style id=\"wx-sub-style\">"),
            "no cue style element (the JS setters stay as no-ops): {plain}"
        );
    }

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
        // & in the query is entity-escaped in the attribute.
        assert!(
            html.contains(
                "<source src=\"https://cdn.example.com/sintel.mp4?token=1&amp;sig=2\" \
                 type=\"video/mp4\">"
            ),
            "source element: {html}"
        );
        // Bridge object with every documented member.
        assert!(html.contains("window.__vistora"), "bridge: {html}");
        for member in [
            "play()",
            "pause()",
            "seek(t)",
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
        // Page-authoritative playback fields (issue #4): the host
        // reconciles its volume/mute icons and ended/rate state from
        // these; without them a page-side `m` mute desyncs the UI.
        assert!(html.contains("vol: el.volume"), "state vol: {html}");
        assert!(html.contains("muted: el.muted"), "state muted: {html}");
        assert!(html.contains("ended: el.ended"), "state ended: {html}");
        assert!(html.contains("rate: el.playbackRate"), "state rate: {html}");
        // Dataset mirrors for polling via JS evaluation.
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
    fn embed_html_bridge_handles_mouse_keyboard_and_posts_ipc() {
        // The IPC contract strings are locked here: Track B (the host
        // `with_ipc_handler` routing) matches on exactly these bodies,
        // with no payload, so changing either side alone must fail.
        assert_eq!(IPC_FULLSCREEN, "vistora-fullscreen");
        assert_eq!(IPC_BACK, "vistora-back");

        let html = build_embed_html(
            "Sintel",
            "https://cdn.example.com/sintel.mp4",
            Some("video/mp4"),
        );
        // IPC posts: literal bodies carried in the page, sent through
        // the guarded postToHost helper (no-op without window.ipc).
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
        // Click-to-toggle with a debounce: first click arms a 260ms
        // pendingClick timer, a second click (or dblclick) cancels it
        // and posts fullscreen instead of double-toggling.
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
        assert!(html.contains("260"), "debounce window: {html}");
        assert!(
            html.contains("clearTimeout(pendingClick)"),
            "debounce cancel: {html}"
        );
        // Keyboard handling in a capture-phase window keydown listener:
        // Esc posts back, f/F fullscreen, Space toggles, arrows seek
        // by 10s, m/M mutes; editable targets are ignored.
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
        // The interaction listeners live in the shared bridge prefix,
        // so the HLS variant (bootstrap spliced after it) has them too.
        let hls = build_embed_html("Live", "https://cdn.example.com/live.m3u8", None);
        assert!(hls.contains("pendingClick"), "hls pendingClick: {hls}");
        assert!(hls.contains(IPC_FULLSCREEN), "hls fullscreen IPC: {hls}");
        assert!(hls.contains(IPC_BACK), "hls back IPC: {hls}");
    }

    #[test]
    fn embed_html_exposes_polling_command_counters() {
        let html = build_embed_html(
            "Sintel",
            "https://cdn.example.com/sintel.mp4",
            Some("video/mp4"),
        );
        // Counters start at 0 on a fresh page load (and reset on
        // reload — the host re-baselines its seen counts then).
        assert!(html.contains("var escSeq = 0;"), "escSeq init: {html}");
        assert!(html.contains("var fsSeq = 0;"), "fsSeq init: {html}");
        assert!(html.contains("var lastKey = '';"), "lastKey init: {html}");
        // state() exposes them as plain numbers/strings for polling.
        assert!(html.contains("esc: escSeq"), "state esc: {html}");
        assert!(html.contains("fs: fsSeq"), "state fs: {html}");
        assert!(html.contains("lastKey: lastKey"), "state lastKey: {html}");
        // Fullscreen increments: the second-click debounce-cancel post,
        // the dblclick fallback post (mutually exclusive with it per
        // gesture via the pendingClick guard), and the f/F key branch.
        // Click-toggle/seek/mute stay local with no counters.
        assert_eq!(
            html.matches("fsSeq++").count(),
            3,
            "fsSeq increments: {html}"
        );
        // Esc increments once per Esc branch run, in addition to the
        // (kept) IPC_BACK post.
        assert_eq!(
            html.matches("escSeq++").count(),
            1,
            "escSeq increments: {html}"
        );
        assert!(html.contains(IPC_BACK), "back IPC kept: {html}");
        assert!(html.contains(IPC_FULLSCREEN), "fullscreen IPC kept: {html}");
        // lastKey records every keydown that passes the form-field
        // ignore check, before the key branches run.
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
        // The counters live in the shared bridge prefix, so the HLS
        // variant exposes them too.
        let hls = build_embed_html("Live", "https://cdn.example.com/live.m3u8", None);
        assert!(hls.contains("esc: escSeq"), "hls state esc: {hls}");
        assert!(hls.contains("fs: fsSeq"), "hls state fs: {hls}");
        assert!(hls.contains("lastKey"), "hls lastKey: {hls}");
    }

    #[test]
    fn embed_html_extra_shortcuts_both_layers_with_counters() {
        // Issue #67: ↑/↓ volume and digit seeks are page-local in
        // the bridge (like arrows/space/m); speed and episode keys
        // are host-owned, so they post IPC AND bump polling counters
        // (the `fs` discipline) for the host's dedup.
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
        // Digits 1-9 seek by percent, only with a finite duration.
        assert!(html.contains("'1'"), "digit branch: {html}");
        assert!(html.contains("digitSeek"), "digit seek: {html}");
        // The new counters live in the shared bridge prefix.
        let hls = build_embed_html("Live", "https://cdn.example.com/live.m3u8", None);
        assert!(hls.contains("spd: spdSeq"), "hls spd: {hls}");
        assert!(hls.contains("nxt: nxtSeq"), "hls nxt: {hls}");
        assert!(hls.contains(IPC_NEXT_EPISODE), "hls next IPC: {hls}");
    }

    #[test]
    fn embed_html_ab_loop_bridge() {
        // Issue #67: A–B loop lives bridge-side — `setLoop(a, b)` /
        // `clearLoop()` plus a `timeupdate` crossing check that
        // seeks back to A at/past B. Invalid ranges clear B
        // bridge-side the same way the host validates them.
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
        assert!(hls.contains("setLoop(a, b)"), "hls setLoop: {hls}");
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
        let hls = build_embed_html(
            "Live",
            "https://cdn.example.com/live.m3u8?sig=1",
            Some("application/vnd.apple.mpegurl"),
        );
        assert!(
            hls.contains("https://cdnjs.cloudflare.com/ajax/libs/hls.js/1.5.13/hls.min.js"),
            "hls.js CDN: {hls}"
        );
        assert!(hls.contains("window.Hls"), "Hls bootstrap: {hls}");
        assert!(hls.contains("loadSource(sourceUrl)"), "loadSource: {hls}");
        assert!(hls.contains("attachMedia(el)"), "attachMedia: {hls}");
        assert!(
            hls.contains("canPlayType('application/vnd.apple.mpegurl')"),
            "native fallback: {hls}"
        );
        assert!(!hls.contains("<source"), "no <source> under hls.js: {hls}");

        // HLS by MIME alone (extensionless URL) also bootstraps.
        let by_mime = build_embed_html(
            "Live",
            "https://cdn.example.com/live",
            Some("application/vnd.apple.mpegurl"),
        );
        assert!(by_mime.contains("hls.min.js"), "hls by mime: {by_mime}");
        assert!(
            !by_mime.contains("<source"),
            "hls by mime has no source: {by_mime}"
        );

        for (url, mime) in [
            ("https://cdn.example.com/a.mp4", Some("video/mp4")),
            ("https://cdn.example.com/a.webm", None),
            ("https://cdn.example.com/a.mkv", Some("video/x-matroska")),
        ] {
            let html = build_embed_html("T", url, mime);
            assert!(!html.contains("hls.min.js"), "no hls.js for {url}: {html}");
            assert!(!html.contains("window.Hls"), "no Hls for {url}: {html}");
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
        assert!(
            !html.contains("</script><script>alert(1)"),
            "script breakout: {html}"
        );
        assert!(html.contains("\\u003c/script\\u003e"), "escaped <: {html}");
        assert!(html.contains("\\\""), "escaped quote: {html}");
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
        // Speed is clamped JS-side to 0.25..=4.0.
        assert!(
            html.contains("Math.min(Math.max(n, 0.25), 4)"),
            "speed clamp: {html}"
        );
        // Audio tracks are feature-detected (WebKitGTK may not expose
        // `audioTracks`): state reports `ac`/`aa` with -1 sentinels.
        assert!(
            html.contains("typeof el.audioTracks !== 'undefined'"),
            "audioTracks feature-detect: {html}"
        );
        assert!(html.contains("ac:"), "state audio count: {html}");
        assert!(html.contains("aa:"), "state audio active: {html}");
        assert!(html.contains("enabled"), "enabled flags: {html}");
        // selectAudioTrack must no-op safely when unsupported.
        assert!(
            html.contains("typeof el.audioTracks === 'undefined'"),
            "selectAudioTrack guard: {html}"
        );
        let hls = build_embed_html("Live", "https://cdn.example.com/live.m3u8", None);
        assert!(hls.contains("setSpeed(r)"), "hls setSpeed: {hls}");
        assert!(hls.contains("ac:"), "hls audio count: {hls}");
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
}
