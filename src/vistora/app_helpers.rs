//! Pure shell helpers extracted from `app.rs` (issue #126): player-HTML
//! naming/writing, grid/file-URL/embedded-note helpers, status messages,
//! chrome/stall predicates, IPC/key mapping, Up-Next countdown logic and
//! small DTO conversions. No `VistoraView` state lives here; `app.rs`
//! re-exports the externally used items so existing paths are unchanged.

use std::fmt::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui_kit::Entity;
use gpui_kit::component::input::InputState;

use super::navigation::Page;
use super::player_shell::serve_generation_is_current;
use super::services::MediaRef;
use super::services::collections_service::Collection;
use super::services::playback_decision::{CompatStatus, FallbackReason, assess};
use super::services::remux_service;
use super::services::settings_service::{self, UserSettings};
use super::services::storage_service;
use super::services::stream_format_service;
use super::services::stream_format_service::EmbedPlan;
use super::services::watchlist_service::WatchlistItem;
use super::state::player_ui_state::{
    ChapterUi, PlayerCommand, PlayerUiState, SeekDragEvent, SeekDragOutcome, reduce_seek_drag,
    seek_controls_enabled,
};

/// Process-wide sequence for embedded-player HTML files: every play
/// claims the next value (mirrors `artwork_service::TEMP_COUNTER`), so
/// successive plays never share a temp path.
static PLAYER_HTML_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Pure leaf-name construction behind [`player_html_path`]:
/// `vistora-player-<pid>-<nanos>-<seq>.html`.
pub(crate) fn player_html_name(pid: u32, nanos: u128, seq: usize) -> String {
    format!("vistora-player-{pid}-{nanos}-{seq}.html")
}

/// Unpredictable per-play embedded-player HTML path (issue #17, audit
/// §15): `temp_dir()/vistora-player-<pid>-<nanos>-<seq>.html`. The
/// former pid-only name was predictable on a shared multi-user `/tmp`
/// and `fs::write` would follow a pre-planted symlink there (truncating
/// its target); a unique-per-play path plus `create_new` in
/// [`write_player_html`] removes symlink-following by construction.
/// Mirrors the remux output naming (`remux_service::remux_output_path`).
pub(crate) fn player_html_path() -> std::path::PathBuf {
    let seq = PLAYER_HTML_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    std::env::temp_dir().join(player_html_name(std::process::id(), nanos, seq))
}

/// Write `html` to a fresh unique path with `create_new` semantics, so
/// a (hypothetical) pre-existing entry at that name — symlink included —
/// fails instead of being followed/truncated.
///
/// # Errors
///
/// Propagates the open/write failure.
pub(crate) fn write_player_html(path: &std::path::Path, html: &str) -> std::io::Result<()> {
    use std::io::Write as _;

    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(html.as_bytes())
}

/// Width (px) of the expanded sidebar lane: the frame's 148px
/// (issue #80 B2/B7b), set as an absolute pixel width in
/// `components::sidebar` (the only form the crate reads).
pub(crate) const SIDEBAR_EXPANDED_WIDTH_PX: f32 = 148.;
/// Width (px) of the collapsed custom rail (`w_12` in
/// `components::sidebar`, issue #80 B7b).
pub(crate) const SIDEBAR_COLLAPSED_WIDTH_PX: f32 = 48.;

/// Per-column pitch of the poster grids (px): the B7c landscape card
/// (`rems(15.375)` = 246px, `poster_card`) plus the `gap_3` row gap
/// (12px).
pub(crate) const GRID_CARD_PITCH_PX: f32 = 258.;

/// Poster-grid column count budgeted against the *content* width:
/// viewport width minus the sidebar lane minus page padding (`p_6` =
/// 24px per side on the grid pages), at a 258px pitch per column
/// (246px landscape cards + 12px gap, issue #80 B7c), clamped to
/// 2..=8. At 1280px that is 4 columns expanded (1280 − 148 − 48 =
/// 1084px of content), 4 collapsed (1184px) and 4 fullscreen (1232px).
pub(crate) fn grid_columns(
    viewport_width: gpui_kit::Pixels,
    sidebar_width: gpui_kit::Pixels,
) -> usize {
    let content_width = (viewport_width - sidebar_width - gpui_kit::px(48.)).max(gpui_kit::px(0.));
    let mut columns = 0;
    let mut used = gpui_kit::px(0.);
    while columns < 8 && used + gpui_kit::px(GRID_CARD_PITCH_PX) <= content_width {
        columns += 1;
        used += gpui_kit::px(GRID_CARD_PITCH_PX);
    }
    columns.clamp(2, 8)
}

/// Percent-encoded `file:///` URL for a local path (Windows-safe:
/// backslashes become slashes, spaces/non-ASCII are encoded).
pub(crate) fn file_url_for_path(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    let mut out = String::from("file://");
    if !normalized.starts_with('/') {
        out.push('/');
    }
    for ch in normalized.chars() {
        match ch {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '-' | '_' | '.' | '~' | '/' | ':' => {
                out.push(ch);
            }
            _ => {
                let mut buf = [0u8; 4];
                for byte in ch.encode_utf8(&mut buf).bytes() {
                    let _ = write!(out, "%{byte:02X}");
                }
            }
        }
    }
    out
}

/// Explanation shown on the Player page when a target cannot play in
/// the built-in player. `detail` (e.g. a remux failure reason) is
/// appended when present and non-blank.
pub(crate) fn not_embeddable_note(target: &str, detail: Option<&str>) -> String {
    let base = match assess(target, None).plan {
        EmbedPlan::RemuxCandidate => {
            "This file can't play in the built-in player — its codecs can't be \
             copied into an MP4 the browser can play (for example MKV with \
             HEVC/DTS)."
        }
        EmbedPlan::Direct | EmbedPlan::ExternalOnly => {
            "This format can't be played in the built-in player."
        }
        EmbedPlan::Unknown => {
            "The built-in player couldn't find a playable stream for this target."
        }
    };
    detail
        .map(str::trim)
        .filter(|detail| !detail.is_empty())
        .map_or_else(
            || format!("{base} Open it in your external player instead."),
            |detail| format!("{base} {detail} Open it in your external player instead."),
        )
}

/// Mark every ref with `id` in `items` unavailable (issue #60): used
/// when a play-time existence recheck finds a local file gone, so
/// the row that just failed to play stops presenting as playable.
/// Pure slice work; the caller applies it to each vec it owns.
pub(crate) fn mark_unavailable_by_id(items: &mut [MediaRef], id: &str) {
    for item in items.iter_mut() {
        if item.id == id {
            item.available = false;
        }
    }
}

/// Disposition of a finished local `Direct` codec probe: `Some` is
/// the precise [`FallbackReason`] an [`CompatStatus::ExternalOnly`]
/// verdict carries — the caller transitions to the not-embeddable /
/// offer page with it, exactly as the former synchronous probe did.
/// `None` keeps integrated playback: the codecs are eligible, the
/// probe failed or was absent (`probe` is `None` — no ffprobe), or
/// the verdict somehow carries no reason. That preserves the sync
/// path's fall-through outcomes verbatim; runtime media-error
/// detection remains the backstop for the unprobed/failed cases.
pub(crate) fn probed_direct_external_reason(
    target: &str,
    probe: Option<&remux_service::CodecProbe>,
) -> Option<FallbackReason> {
    let probed = assess(target, Some(probe?));
    if probed.compat == CompatStatus::ExternalOnly {
        probed.reason
    } else {
        None
    }
}

/// Parse a `tmdb-{movie|tv}-{id}` MediaRef id into (kind, tmdb id).
pub(crate) fn parse_tmdb_id(id: &str) -> Option<(String, i64)> {
    let rest = id.strip_prefix("tmdb-")?;
    let (kind, num) = rest.split_once('-')?;
    if kind != "movie" && kind != "tv" {
        return None;
    }
    Some((kind.to_string(), num.parse().ok()?))
}

/// Severity of a shell status-line message: `Info` renders in the theme
/// primary colour, `Error` in the theme danger colour (V2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StatusKind {
    Info,
    Error,
}

/// A status-line message with its severity.
#[derive(Clone, Debug)]
pub(crate) struct StatusMessage {
    pub(crate) text: String,
    pub(crate) kind: StatusKind,
}

impl StatusMessage {
    pub(crate) fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            kind: StatusKind::Info,
        }
    }

    pub(crate) fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            kind: StatusKind::Error,
        }
    }
}

/// Consecutive empty player polls (at ~700ms each) after which a
/// stream that has produced no media at all is surfaced as a
/// temporary "still loading" failure instead of an endless spinner.
pub(crate) const STALL_POLL_THRESHOLD: u32 = 20;

/// Idle time after which the transport chrome hides during
/// fullscreen playback (mouse activity brings it back).
pub(crate) const CHROME_IDLE_HIDE: Duration = Duration::from_secs(3);

/// Whether player chrome (control bar + Back overlay) should be
/// shown: always outside fullscreen, while paused, and on
/// failure/offer pages (which need their buttons); only
/// idle-while-playing fullscreen playback hides it. This is the
/// *target* state; [`ChromePhase`] animates toward it.
pub(crate) const fn chrome_visible(
    fullscreen: bool,
    playing: bool,
    can_embed: bool,
    idle: Duration,
) -> bool {
    !fullscreen || !playing || !can_embed || idle.as_secs_f64() < CHROME_IDLE_HIDE.as_secs_f64()
}

/// Whether `consecutive_empty_polls` empty snapshots (no duration,
/// position, buffered data, or playback) should flag a stall.
pub(crate) const fn stall_should_flag(consecutive_empty_polls: u32) -> bool {
    consecutive_empty_polls >= STALL_POLL_THRESHOLD
}

/// Whether `target` names an audio-only file (by extension, query
/// stripped). Such targets legitimately have no video track, so
/// [`super::player_snapshot::snapshot_has_no_video`] must not latch an
/// unsupported failure
/// for them.
pub(crate) fn is_audio_only_target(target: &str) -> bool {
    let path = target
        .split(['?', '#'])
        .next()
        .unwrap_or(target)
        .to_ascii_lowercase();
    [
        ".mp3", ".aac", ".flac", ".ogg", ".oga", ".opus", ".wav", ".m4a", ".wma",
    ]
    .iter()
    .any(|ext| path.ends_with(ext))
}

/// Map one page-side WebView IPC message body to the player
/// command it requests: the embedded page posts
/// `stream_format_service::IPC_FULLSCREEN` (fullscreen toggle /
/// Esc-in-fullscreen handling lives in
/// [`VistoraView::handle_player_command`]) or
/// `stream_format_service::IPC_BACK`, which is the page's Escape
/// gesture and maps to [`PlayerCommand::Escape`] (exit fullscreen
/// only, never leaves the player). Surrounding whitespace is
/// trimmed; anything else (including empty bodies) maps to `None`
/// and is only debug-logged by the drain task, so future page-side
/// messages stay forward-compatible.
#[must_use]
pub(crate) fn player_command_for_ipc(body: &str) -> Option<PlayerCommand> {
    match body.trim() {
        stream_format_service::IPC_FULLSCREEN => Some(PlayerCommand::Fullscreen),
        stream_format_service::IPC_BACK => Some(PlayerCommand::Escape),
        // Issue #67 host-owned shortcut gestures (posted by the
        // bridge keydown for `</>`, `n`, `p`; see
        // `stream_format_service`). Execution still goes through
        // `handle_player_command`, so verified-flag gating for
        // episodes and speed persistence apply identically to the
        // GPUI-layer deliveries of the same keys.
        stream_format_service::IPC_SPEED_CYCLE => Some(PlayerCommand::CycleSpeed),
        stream_format_service::IPC_NEXT_EPISODE => Some(PlayerCommand::NextEpisode),
        stream_format_service::IPC_PREV_EPISODE => Some(PlayerCommand::PrevEpisode),
        _ => None,
    }
}

/// Extra player shortcuts (issue #67), mapped from a key name by
/// [`player_key_action`] — the single classification both delivery
/// layers mirror: GPUI unit actions (`navigation.rs`) for volume/
/// speed/episodes, the shell's digit `on_key_down` for the
/// parameterized digits, and the bridge's JS `keydown` branches in
/// `stream_format_service` (page-local for volume/digits,
/// `IPC`+counter for speed/episodes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlayerKeyAction {
    VolumeUp,
    VolumeDown,
    CycleSpeed,
    NextEpisode,
    PrevEpisode,
    Digit(u32),
}

/// Classify a key name as an extra-shortcut action: accepts both
/// GPUI key names (`up`, `comma`, …) and JS `event.key` values
/// (`ArrowUp`, `<`, …) so the pure mapping is testable against both
/// layers. Modifier gating is the caller's job (GPUI bindings match
/// modifiers by construction; the JS branch and the digit handler
/// reject ctrl/meta/alt explicitly). Keys owned by pre-existing
/// handlers (`f`, `m`, `escape`, `space`, arrows left/right) map to
/// `None` here. Pure.
#[must_use]
pub(crate) fn player_key_action(key: &str) -> Option<PlayerKeyAction> {
    match key {
        "up" | "ArrowUp" => Some(PlayerKeyAction::VolumeUp),
        "down" | "ArrowDown" => Some(PlayerKeyAction::VolumeDown),
        "comma" | "period" | "," | "." | "<" | ">" => Some(PlayerKeyAction::CycleSpeed),
        "n" | "N" => Some(PlayerKeyAction::NextEpisode),
        "p" | "P" => Some(PlayerKeyAction::PrevEpisode),
        "1" => Some(PlayerKeyAction::Digit(1)),
        "2" => Some(PlayerKeyAction::Digit(2)),
        "3" => Some(PlayerKeyAction::Digit(3)),
        "4" => Some(PlayerKeyAction::Digit(4)),
        "5" => Some(PlayerKeyAction::Digit(5)),
        "6" => Some(PlayerKeyAction::Digit(6)),
        "7" => Some(PlayerKeyAction::Digit(7)),
        "8" => Some(PlayerKeyAction::Digit(8)),
        "9" => Some(PlayerKeyAction::Digit(9)),
        _ => None,
    }
}

/// Idle time after the last search-field edit before a debounced
/// search fires.
pub(crate) const SEARCH_DEBOUNCE: Duration = Duration::from_millis(300);

/// Whether a debounced search captured at `captured_revision` may fire
/// against `current_revision`: only when no newer edit (or explicit
/// submit) has bumped the revision since it was scheduled, and the
/// query is non-empty.
pub(crate) const fn search_debounce_should_fire(
    captured_revision: u64,
    current_revision: u64,
    query_empty: bool,
) -> bool {
    !query_empty && captured_revision == current_revision
}

/// Whether an `OpenExternal` handoff must tear the integrated
/// session down before launching the external player: only with a
/// media to launch that actually has a target, and only while no
/// external launch is already in flight ([`play_external`]'s
/// duplicate-launch guard would bail, so closing the WebView then
/// would strand the user with no player at all). Applies to every
/// integrated session — served, local-file, direct, and remuxed
/// alike — not just served ones, so the WebView can never keep
/// playing alongside the external player.
#[must_use]
pub(crate) const fn external_handoff_should_close_player(
    has_media: bool,
    has_target: bool,
    launch_in_progress: bool,
) -> bool {
    has_media && has_target && !launch_in_progress
}

/// Where Back/OpenExternal lands after playback (#38): the page the
/// play started from, recorded at `play_media` entry. A missing
/// origin (or a stale `Player` origin, which can never be a return
/// target) falls back to Home — the pre-#38 unconditional behavior.
#[must_use]
pub(crate) const fn resolve_player_return_page(origin: Option<Page>) -> Page {
    match origin {
        Some(page) if !matches!(page, Page::Player) => page,
        _ => Page::Home,
    }
}

/// Whether the mini-player strip (issue #34) should be mounted this
/// frame: a live embedded session (the `WebView` entity exists) on
/// any page other than the full Player page.
///
/// Feasibility (gpui-webview 0.13.0, registry `src/lib.rs`): the
/// native surface is bounds-driven — `WebViewElement::prepaint`
/// (lib.rs:543-588) calls `WebView::set_geometry(bounds, clip)` every
/// frame, and `set_geometry` (lib.rs:248-296) resizes/hides the wry
/// surface *without* reloading the document ("Empty clips hide the
/// native surface while preserving the loaded document", lib.rs:244).
/// The same entity can therefore stay mounted across page switches:
/// full-size on the Player page, mini-sized in the root strip
/// elsewhere. The one hard rule is that it must be mounted *somewhere*
/// every frame while it exists — an element omitted from the tree
/// never gets a prepaint, so its last native bounds would stay on
/// screen (the Windows bug behind `close_player`'s invariant). The
/// root render guarantees exactly one mount (see `Render::render`).
#[must_use]
pub(crate) const fn mini_player_should_show(session_live: bool, page: Page) -> bool {
    session_live && !matches!(page, Page::Player)
}

/// Whether navigating to `target` must tear the player session down
/// (issue #34): only when no live WebView session exists to keep
/// mounted as the mini-player. With a live session, browsing away
/// (sidebar, search focus/submit) keeps the single session playing
/// in the mini strip; the explicit exits are the mini Close button
/// ([`PlayerCommand::Close`], which stays on the current page) and
/// the full-player Back/OpenExternal (#38 return-page rules). Without
/// a live session (still preparing, fallback offer, or already
/// closed) navigation closes exactly as before, so a pending
/// serve/remux completion is generation-staled by `close_player`.
#[must_use]
pub(crate) const fn navigation_away_should_close_player(session_live: bool, target: Page) -> bool {
    !session_live && !matches!(target, Page::Player)
}

/// Whether a superseding play should record the outgoing session's
/// facts first (issue #73): only when an embedded session actually
/// began (`player_session_started_at` stamped at open) AND the close
/// predicate passes for the outgoing state. The started-at gate is
/// what makes supersede-time recording safe to call unconditionally
/// at every new-play entry point: after `close_player` (or before any
/// session) it is `None`, so a close-then-play sequence cannot
/// double-record.
#[must_use]
pub(crate) fn should_record_outgoing_facts(
    session_started: bool,
    served_player_active: bool,
    player_webview_open: bool,
    position_secs: f64,
) -> bool {
    session_started
        && close_player_should_record_history(
            served_player_active,
            player_webview_open,
            position_secs,
        )
}

/// Whether closing the player should record the integrated session in
/// history: every embedded session kind records — a served torrent
/// session (`served_player_active`, the legacy path, recorded even at
/// position 0) and a WebView session with a captured position (local
/// direct, local remux and remote-direct plays have no served handle,
/// so they previously recorded nothing). A WebView session with no
/// captured position is still preparing and records nothing, and
/// external-only plays / fallback-offer pages (neither flag) never
/// record here: external plays are recorded by the `run()` backend
/// path, so this guard is what keeps the two from double-recording.
#[must_use]
pub(crate) fn close_player_should_record_history(
    served_player_active: bool,
    player_webview_open: bool,
    position_secs: f64,
) -> bool {
    served_player_active || (player_webview_open && position_secs > 0.0)
}

/// What a verified autoplay-next resolution should do (issue #67):
/// nothing (a legacy gate failed), play immediately (countdown `0`,
/// legacy behaviour), or arm the cancelable Up-Next countdown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UpNextDecision {
    None,
    PlayNow,
    Countdown,
}

/// Resolve [`UpNextDecision`] from whether legacy autoplay would
/// fire (the caller evaluates [`should_autoplay_next_episode`]'s
/// four gates: setting on, completion transition, verified next
/// exists, playable source) plus the persisted countdown setting.
/// The decision only splits the would-fire row on
/// `countdown_secs == 0` (sanitized). Pure.
#[must_use]
pub(crate) const fn up_next_arm_action(
    would_autoplay: bool,
    countdown_secs: u32,
) -> UpNextDecision {
    if !would_autoplay {
        return UpNextDecision::None;
    }
    if settings_service::sanitize_autoplay_countdown_secs(countdown_secs) == 0 {
        UpNextDecision::PlayNow
    } else {
        UpNextDecision::Countdown
    }
}

/// A verified next episode armed on the Up-Next countdown (issue
/// #67): the exact play to start on expiry/play-now, the session
/// generation it was armed for, and its deadline. Generation-guarded:
/// any new play or close bumps `serve_generation` (and clears this),
/// so a stale pending can never fire into a newer session.
#[derive(Clone, Debug)]
pub(crate) struct UpNextPending {
    pub(crate) media: MediaRef,
    pub(crate) generation: u64,
    deadline: Instant,
}

impl UpNextPending {
    pub(crate) fn new(media: MediaRef, generation: u64, now: Instant, countdown_secs: u32) -> Self {
        Self {
            media,
            generation,
            deadline: now + Duration::from_secs(u64::from(countdown_secs)),
        }
    }

    /// Whole seconds left, ceiling-rounded (`10` at arm, `0` at/past
    /// the deadline). Pure given `now`.
    pub(crate) fn remaining_secs(&self, now: Instant) -> u32 {
        let Some(remaining) = self.deadline.checked_duration_since(now) else {
            return 0;
        };
        let secs = u32::try_from(remaining.as_secs()).unwrap_or(u32::MAX);
        if remaining.subsec_nanos() > 0 {
            secs.saturating_add(1)
        } else {
            secs
        }
    }
}

/// One countdown tick's verdict (issue #67; see [`up_next_tick`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UpNextTick {
    /// Nothing armed.
    None,
    /// Drop the pending play and its card (stale generation, or the
    /// completion latch cleared by a replay/seek-back/new session).
    Cancel,
    /// Deadline reached: start the armed play via the normal path.
    Fire,
    /// Still counting: update the card to this many seconds.
    Remaining(u32),
}

/// Advance the Up-Next state machine by one poll tick. Pure given
/// `now`: stale generation cancels first (even past the deadline),
/// then a cleared completion latch cancels (replay), then expiry
/// fires, else the card's remaining seconds update.
#[must_use]
pub(crate) fn up_next_tick(
    pending: Option<&UpNextPending>,
    current_generation: u64,
    completed: bool,
    now: Instant,
) -> UpNextTick {
    let Some(pending) = pending else {
        return UpNextTick::None;
    };
    if !serve_generation_is_current(pending.generation, current_generation) || !completed {
        return UpNextTick::Cancel;
    }
    if now >= pending.deadline {
        return UpNextTick::Fire;
    }
    UpNextTick::Remaining(pending.remaining_secs(now))
}

/// Whether Play-now may fire `pending`: only for the session
/// generation it was armed in. Pure.
#[must_use]
pub(crate) const fn up_next_should_play_now(
    pending: &UpNextPending,
    current_generation: u64,
) -> bool {
    serve_generation_is_current(pending.generation, current_generation)
}

/// Map probed `ffprobe` chapters to player-page rows (issue #67).
/// Order/titles/fallbacks are the parser's job
/// (`remux_service::parse_ffprobe_chapters`); this is display
/// plumbing only.
pub(crate) fn chapter_uis(chapters: Vec<remux_service::Chapter>) -> Vec<ChapterUi> {
    chapters
        .into_iter()
        .map(|chapter| ChapterUi {
            start_secs: chapter.start_secs,
            title: chapter.title,
        })
        .collect()
}

/// Result line for a cache clear (issue #68): removed count, bytes
/// freed, and honest failure count when some entries could not go.
pub(crate) fn storage_clear_message(label: &str, report: &storage_service::ClearReport) -> String {
    let failed = if report.failed > 0 {
        format!("; {} could not be removed", report.failed)
    } else {
        String::new()
    };
    format!(
        "{label}: removed {} files ({} freed){failed}",
        report.removed_files,
        storage_service::format_bytes(report.removed_bytes)
    )
}

/// `(volume, muted, speed, audio_track, subtitle_size,
/// subtitle_delay_secs)` seeding every new integrated player
/// session (issues #36/#55), sanitized from the persisted settings.
/// The audio index is carried as a preference only; see
/// `seeded_audio_track` (in `player_shell::prefs`) for when it
/// actually applies.
pub(crate) fn seeded_player_prefs(
    settings: &UserSettings,
) -> (f32, bool, f32, Option<usize>, u32, f64) {
    (
        settings_service::sanitize_player_volume(settings.player_volume),
        settings.player_muted,
        settings_service::sanitize_playback_speed(settings.playback_speed),
        settings.audio_track,
        settings_service::sanitize_subtitle_size(settings.subtitle_size),
        settings_service::sanitize_subtitle_delay_secs(settings.subtitle_delay_secs),
    )
}

/// Flip the autoplay-next setting (issue #55 Settings toggle). The
/// autoplay gate reads this same field (`should_autoplay_next_episode`
/// via `maybe_autoplay_next_episode`); the settings form's Save
/// persists it.
pub(crate) const fn toggle_autoplay_next_episode(settings: &mut UserSettings) {
    settings.autoplay_next_episode = !settings.autoplay_next_episode;
}

/// Whether `candidate` is the exact play already showing on the
/// Player page (the re-click guard in `play_media`). Episode plays
/// share the series `id`, so identity also requires the same episode
/// label and play target: autoplay-next (same id, next episode's
/// label/target) is a new play, not a re-click.
#[must_use]
pub(crate) fn is_same_play_request(current: &MediaRef, candidate: &MediaRef) -> bool {
    current.id == candidate.id
        && current.episode_label == candidate.episode_label
        && current.play_target == candidate.play_target
}

/// A display ref from a stored watchlist-shaped row (watchlist item or
/// collection-member snapshot), mirroring the watchlist page's
/// construction exactly: no artwork is ever invented here.
pub(crate) fn media_ref_from_snapshot(item: &WatchlistItem, source_label: &str) -> MediaRef {
    MediaRef {
        id: item.id.clone(),
        title: item.title.clone(),
        year: item.year,
        kind: item.kind,
        source_label: source_label.to_string(),
        play_target: item.play_target.clone(),
        ..MediaRef::default()
    }
}

/// Display name of the collection `id`, if the shell holds it.
pub(crate) fn collection_name_lookup(collections: &[Collection], id: &str) -> Option<String> {
    collections
        .iter()
        .find(|collection| collection.id == id)
        .map(|collection| collection.name.clone())
}

/// Stored member title for status messages (`None` when either the
/// collection or the member is unknown to the shell).
pub(crate) fn collection_member_title(
    collections: &[Collection],
    collection_id: &str,
    member_id: &str,
) -> Option<String> {
    collections
        .iter()
        .find(|collection| collection.id == collection_id)
        .and_then(|collection| {
            collection
                .members
                .iter()
                .find(|member| member.id == member_id)
        })
        .map(|member| member.title.clone())
}

/// Retained Settings form fields, built by `VistoraView::new_settings_inputs`.
pub(crate) struct SettingsInputs {
    pub(crate) player: Entity<InputState>,
    pub(crate) subtitle: Entity<InputState>,
    pub(crate) library: Entity<InputState>,
    pub(crate) ytdlp: Entity<InputState>,
    pub(crate) tmdb_key: Entity<InputState>,
    pub(crate) vpn: Entity<InputState>,
    /// Artwork-cache cap field (issue #68).
    pub(crate) artwork_cap: Entity<InputState>,
    /// Backup path field (issue #68).
    pub(crate) backup_path: Entity<InputState>,
}

/// Retained Profiles form fields (issue #57), built by
/// `VistoraView::new_profile_inputs`.
pub(crate) struct ProfileInputs {
    pub(crate) new_slug: Entity<InputState>,
    pub(crate) new_name: Entity<InputState>,
    pub(crate) rename: Entity<InputState>,
    pub(crate) delete: Entity<InputState>,
    /// Masked PIN-panel fields (issue #58).
    pub(crate) pin_current: Entity<InputState>,
    pub(crate) pin_new: Entity<InputState>,
    pub(crate) pin_confirm: Entity<InputState>,
}

/// Reduce one seek-bar drag event (#84 slice 28): when seek
/// controls are disabled the drag is dropped; otherwise a
/// `Seek` outcome records the new position and returns it.
pub(crate) fn apply_seek_drag(ui: &mut PlayerUiState, event: SeekDragEvent) -> Option<f64> {
    if seek_controls_enabled(ui) {
        match reduce_seek_drag(&mut ui.seek_drag, event, ui.duration_secs) {
            SeekDragOutcome::Seek(secs) => {
                ui.position_secs = secs;
                Some(secs)
            }
            _ => None,
        }
    } else {
        ui.seek_drag = None;
        None
    }
}
