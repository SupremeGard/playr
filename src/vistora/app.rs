//! Application shell: owns navigation, the search field, and the page
//! state machines. Business logic lives in `services/`; this view only
//! dispatches typed requests and renders the resulting state.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex, StyledExt as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::component::TitleBar;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    div, App, AppContext as _, Context, Entity, FocusHandle, IntoElement, ParentElement as _,
    Render, Styled as _, Subscription, Task, TestSupportExt as _, Window,
};
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};

use super::components;
use super::navigation::{
    FocusPalette, FocusSearch, Page, PlayerBack, PlayerCycleSpeed, PlayerFullscreen, PlayerMute,
    PlayerNextEpisode, PlayerPrevEpisode, PlayerSeekBack, PlayerSeekForward, PlayerToggle,
    PlayerVolumeDown, PlayerVolumeUp, Quit, ToggleSidebar,
};
use super::pages;
use super::pages::collection::CollectionSummary;
use super::pages::history::LoadState;
use super::pages::player::{
    ab_loop_js, clamp_speed, next_audio_track, next_speed, next_subtitle_offset,
    next_subtitle_size, percent_seek_target, reduce_seek_drag, seek_controls_enabled,
    volume_after_step, ChapterUi, PlayerCommand, PlayerUiState, SeekDragEvent, SeekDragOutcome,
    UpNextCard,
};
use super::pages::search::SearchState;
use super::services::catalog_service::{
    remove_filter_preset, upsert_filter_preset, CatalogFilters, ExploreSource, PagedCatalog,
};
use super::services::collections_service::{self, Collection};
use super::services::command_palette::{
    self as palette_service, PaletteAction, PaletteCommand, PaletteEffect, PaletteKey, PaletteState,
};
use super::services::diagnostics_service::{self, Diagnostics};
use super::services::episode_service::{self, SeriesEpisodes};
use super::services::history_service::{self, HistoryItem};
use super::services::library_service::{self, clean_title_for_lookup, TargetKind};
use super::services::playback_decision::{
    self, assess, decide, CompatStatus, Decision, FallbackReason, MediaErrorKind, PlaybackMode,
};
use super::services::playback_service::{PlayRequest, PlaybackEvent};
use super::services::profile_service::{self, Avatar, PinStatus, PinThrottle, PinVerify, Profile};
use super::services::query_translation::{self, QueryKind};
use super::services::ratings_service::{self, RatingItem, RatingValue};
use super::services::remux_service;
use super::services::report_service;
use super::services::search_recents;
use super::services::settings_service::{self, UserSettings};
use super::services::stats_service;
use super::services::storage_service;
use super::services::stream_format_service::{self, EmbedPlan};
use super::services::watchlist_service::WatchlistItem;
use super::services::{
    artwork_service, metadata_service, playback_service, search_service, visibility_service,
    watchlist_service, MediaRef,
};

/// Process-wide sequence for embedded-player HTML files: every play
/// claims the next value (mirrors `artwork_service::TEMP_COUNTER`), so
/// successive plays never share a temp path.
static PLAYER_HTML_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Pure leaf-name construction behind [`player_html_path`]:
/// `vistora-player-<pid>-<nanos>-<seq>.html`.
fn player_html_name(pid: u32, nanos: u128, seq: usize) -> String {
    format!("vistora-player-{pid}-{nanos}-{seq}.html")
}

/// Unpredictable per-play embedded-player HTML path (issue #17, audit
/// §15): `temp_dir()/vistora-player-<pid>-<nanos>-<seq>.html`. The
/// former pid-only name was predictable on a shared multi-user `/tmp`
/// and `fs::write` would follow a pre-planted symlink there (truncating
/// its target); a unique-per-play path plus `create_new` in
/// [`write_player_html`] removes symlink-following by construction.
/// Mirrors the remux output naming (`remux_service::remux_output_path`).
fn player_html_path() -> std::path::PathBuf {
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
fn write_player_html(path: &std::path::Path, html: &str) -> std::io::Result<()> {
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
const SIDEBAR_EXPANDED_WIDTH_PX: f32 = 148.;
/// Width (px) of the collapsed custom rail (`w_12` in
/// `components::sidebar`, issue #80 B7b).
const SIDEBAR_COLLAPSED_WIDTH_PX: f32 = 48.;

/// Per-column pitch of the poster grids (px): the B7c landscape card
/// (`rems(15.375)` = 246px, `poster_card`) plus the `gap_3` row gap
/// (12px).
const GRID_CARD_PITCH_PX: f32 = 258.;

/// Poster-grid column count budgeted against the *content* width:
/// viewport width minus the sidebar lane minus page padding (`p_6` =
/// 24px per side on the grid pages), at a 258px pitch per column
/// (246px landscape cards + 12px gap, issue #80 B7c), clamped to
/// 2..=8. At 1280px that is 4 columns expanded (1280 − 148 − 48 =
/// 1084px of content), 4 collapsed (1184px) and 4 fullscreen (1232px).
fn grid_columns(viewport_width: gpui_kit::Pixels, sidebar_width: gpui_kit::Pixels) -> usize {
    let content_width = (viewport_width - sidebar_width - gpui_kit::px(48.)).max(gpui_kit::px(0.));
    let mut columns = 0;
    let mut used = gpui_kit::px(0.);
    while columns < 8 && used + gpui_kit::px(GRID_CARD_PITCH_PX) <= content_width {
        columns += 1;
        used += gpui_kit::px(GRID_CARD_PITCH_PX);
    }
    columns.clamp(2, 8)
}

/// Title-search workhorse (background executor only): structured
/// query (issue #64) drives local matches, the catalog engines (with
/// episode context) and TMDB (title search with the single-year
/// filter, person search for `with`/`starring`/`directed by` terms),
/// per-source rankings preserved, then cross-source merge/dedup
/// (local card survives a same-film collapse), safe-filtered when
/// asked (engine hits arrive pre-filtered; this covers local copies
/// and TMDB rows — person-search rows included, having already passed
/// TMDB parse-time adult filtering), posters enriched last.
///
/// Degradations, honestly: without a TMDB key there are no TMDB rows
/// at all (title or person); genre constraints apply post-hoc to TMDB
/// title rows (no discover client in this slice — see
/// `query_translation` docs); catalog hits carry no genre/cast fields,
/// so genre/person constraints never filter them.
fn run_title_search(
    query: &str,
    quality_cap: Option<u32>,
    safe_filter: bool,
    settings_dirs: &[String],
) -> super::services::error::Result<Vec<MediaRef>> {
    let structured = query_translation::translate(query, &query_translation::genre_vocab());
    let local = library_service::search_local_structured(settings_dirs, &structured, query);
    let catalog =
        search_service::search_catalog_structured(&structured, query, quality_cap, !safe_filter)?;
    let mut tmdb_refs: Vec<MediaRef> = Vec::new();
    if metadata_service::has_api_key() {
        let kinds: &[QueryKind] = match structured.kind {
            Some(kind) => match kind {
                QueryKind::Movie => &[QueryKind::Movie],
                QueryKind::Series => &[QueryKind::Series],
            },
            None => &[QueryKind::Movie, QueryKind::Series],
        };
        let text = structured.search_text(query);
        let year = structured.single_year();
        for kind in kinds {
            for title in
                metadata_service::search_with_year(text.as_str(), kind.tmdb_media_type(), year)
            {
                let poster = title.poster_url.as_deref().and_then(artwork_service::fetch);
                tmdb_refs.push(MediaRef::from_tmdb(&title, poster, None));
            }
        }
        for person in &structured.person_terms {
            for title in metadata_service::search_person(person) {
                let poster = title.poster_url.as_deref().and_then(artwork_service::fetch);
                tmdb_refs.push(MediaRef::from_tmdb(&title, poster, None));
            }
        }
        // Post-hoc structured constraints for TMDB rows: year (ranges
        // TMDB's single-year param cannot express), kind (person rows
        // come from both catalogues), genre (title rows carry genre
        // ids; there is no discover endpoint in this client yet).
        tmdb_refs.retain(|media| structured.tmdb_passes(media));
    }
    let mut hits = query_translation::merge_search_results(local, catalog, tmdb_refs);
    // Display moderation (fail-closed): `safe_filter` is the caller's
    // `!admin_override()`, so `!safe_filter` is the admin lift; engine
    // hits it pre-filtered cover the catalog, this covers the local
    // copies and TMDB rows (blank/denylisted/tainted rows included).
    visibility_service::retain_visible_media_refs(&mut hits, !safe_filter);
    enrich_posters(&mut hits, 24);
    Ok(hits)
}

/// Best-effort remote poster enrichment for hits without artwork.
/// Chain: TMDB (exact title/kind/year match, when a key is configured) -> TVMaze
/// (series, keyless) -> Wikipedia lead image (keyless). Local sidecars
/// (already resolved by the library service) always win over all three.
///
/// `budget` counts *unique* lookups: torrent variants of the same film
/// (dozens of "Spider-Man: No Way Home" releases) share one lookup and
/// one artwork download via the cache keyed by (kind, year, clean
/// title). Blocking network — background executor only.
fn enrich_posters(hits: &mut [MediaRef], budget: usize) {
    let mut remaining = budget;
    let mut cache: std::collections::HashMap<String, Option<(String, f64)>> =
        std::collections::HashMap::new();
    for hit in hits.iter_mut() {
        if hit.poster_path.is_some() {
            continue;
        }
        let kind = if hit.kind_label == "series" {
            "tv"
        } else {
            "movie"
        };
        let query = clean_title_for_lookup(&hit.title);
        if query.is_empty() {
            continue;
        }
        let key = format!("{kind}|{:?}|{}", hit.year, query.to_lowercase());
        let resolved = if let Some(cached) = cache.get(&key) {
            cached.clone()
        } else {
            if remaining == 0 {
                continue;
            }
            remaining -= 1;
            let found = lookup_remote_poster(&query, hit.year, kind);
            cache.insert(key, found.clone());
            found
        };
        if let Some((url, rating)) = resolved {
            hit.poster_path = artwork_service::fetch(&url);
            if hit.rating.is_none() && rating > 0.0 {
                hit.rating = Some(rating);
            }
        }
    }
}

/// The poster-bearing TMDB result that is exactly the queried title:
/// normalized-title equality (via [`crate::util::normalize`], the same
/// helper the recommender keys on), kind equality (`series` counts as
/// `tv`), and year equality when both sides know a year. Anything else
/// — a poster-bearing result for a different title, year, or kind — is
/// not a fallback (issue #50); the caller stays monogram instead of
/// showing the wrong poster. Pure: no network.
fn exact_tmdb_poster<'a>(
    results: &'a [metadata_service::TmdbTitle],
    query: &str,
    year: Option<i64>,
    kind: &str,
) -> Option<&'a metadata_service::TmdbTitle> {
    fn normalized_kind(value: &str) -> Option<&'static str> {
        match value.trim().to_ascii_lowercase().as_str() {
            "movie" => Some("movie"),
            "tv" | "series" => Some("tv"),
            _ => None,
        }
    }
    let wanted_kind = normalized_kind(kind)?;
    let wanted_title = crate::util::normalize(query);
    if wanted_title.is_empty() {
        return None;
    }
    results.iter().find(|title| {
        title.poster_url.is_some()
            && normalized_kind(&title.media_type) == Some(wanted_kind)
            && crate::util::normalize(&title.title) == wanted_title
            && match (year, title.year) {
                (Some(want), Some(got)) => want == got,
                _ => true,
            }
    })
}

/// One remote poster lookup: TMDB -> TVMaze (series) -> Wikipedia.
/// Returns `(poster_url, rating)` (rating 0.0 when the source has none).
fn lookup_remote_poster(query: &str, year: Option<i64>, kind: &str) -> Option<(String, f64)> {
    if metadata_service::has_api_key() {
        let results = metadata_service::search(query, kind);
        if let Some(title) = exact_tmdb_poster(&results, query, year, kind) {
            if let Some(url) = &title.poster_url {
                return Some((url.clone(), title.rating));
            }
        }
    }
    if kind == "tv" {
        if let Some(url) = episode_service::show_poster_url(query) {
            return Some((url, 0.0));
        }
    }
    metadata_service::wikipedia_poster_url(query, year, kind).map(|url| (url, 0.0))
}

/// Percent-encoded `file:///` URL for a local path (Windows-safe:
/// backslashes become slashes, spaces/non-ASCII are encoded).
fn file_url_for_path(path: &str) -> String {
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
fn not_embeddable_note(target: &str, detail: Option<&str>) -> String {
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

/// Whether background work captured at serve generation `captured`
/// still owns the current player session. This is the one shared
/// guard for every background completion that can change the player
/// page (serve results, local remux, local Direct codec probe): any
/// newer play, player close, not-embeddable presentation, or quit
/// bumps `serve_generation`, making older captured work stale.
/// Search display labels for a direct (non-title) target kind, or
/// `None` for a plain title search (issue #76: exhaustive match, no
/// unreachable arm).
const fn direct_search_label(kind: TargetKind) -> Option<(&'static str, &'static str)> {
    match kind {
        TargetKind::Magnet => Some(("Stream", "magnet")),
        TargetKind::LocalFile => Some(("Local Library", "file")),
        TargetKind::DirectMedia => Some(("Stream", "direct media")),
        TargetKind::WebPage => Some(("Stream", "web page")),
        TargetKind::Title => None,
    }
}

const fn serve_generation_is_current(captured: u64, current: u64) -> bool {
    captured == current
}

/// Whether a library scan captured at `captured` still owns the
/// library page. Every `load_library` start bumps `library_generation`
/// (mirroring the explore/search guards), so a slower earlier scan
/// finishing after a fresher one is stale and must not overwrite it.
const fn library_generation_is_current(captured: u64, current: u64) -> bool {
    captured == current
}

/// Whether a duplicate-hashing job captured at `captured` still owns
/// the Duplicates view (issue #62). Every hashing start and every
/// toggle-off bumps `duplicate_hash_generation`; completions (and
/// the progress poller) capturing an old value are no-ops, exactly
/// like the library scan guard above.
const fn duplicate_hash_generation_is_current(captured: u64, current: u64) -> bool {
    captured == current
}

/// Mark every ref with `id` in `items` unavailable (issue #60): used
/// when a play-time existence recheck finds a local file gone, so
/// the row that just failed to play stops presenting as playable.
/// Pure slice work; the caller applies it to each vec it owns.
fn mark_unavailable_by_id(items: &mut [MediaRef], id: &str) {
    for item in items.iter_mut() {
        if item.id == id {
            item.available = false;
        }
    }
}

/// Moderation-filter a finished indexed scan for display
/// (issues #58/#62): adult file names stay out of the library page,
/// posters enrich, and the scan sizes are pruned to the visible
/// rows' ids so duplicate grouping only ever sees display-filtered
/// files. Runs on the background executor (poster enrichment does
/// network/filesystem work); a cancelled scan passes through.
fn visible_indexed_outcome(
    outcome: library_service::IndexedScanOutcome,
    allow_override: bool,
) -> library_service::IndexedScanOutcome {
    match outcome {
        library_service::IndexedScanOutcome::Complete(mut items, scan_report, mut sizes) => {
            visibility_service::retain_visible_media_refs(&mut items, allow_override);
            enrich_posters(&mut items, 16);
            let visible_ids: std::collections::HashSet<&str> =
                items.iter().map(|item| item.id.as_str()).collect();
            sizes.retain(|id, _size| visible_ids.contains(id.as_str()));
            library_service::IndexedScanOutcome::Complete(items, scan_report, sizes)
        }
        cancelled @ library_service::IndexedScanOutcome::Cancelled => cancelled,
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
fn probed_direct_external_reason(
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
fn parse_tmdb_id(id: &str) -> Option<(String, i64)> {
    let rest = id.strip_prefix("tmdb-")?;
    let (kind, num) = rest.split_once('-')?;
    if kind != "movie" && kind != "tv" {
        return None;
    }
    Some((kind.to_string(), num.parse().ok()?))
}

/// Episode-list lifecycle for the currently selected series.
#[derive(Clone)]
enum EpisodesState {
    Idle,
    Loading,
    Ready(SeriesEpisodes),
    Failed(String),
}

/// Severity of a shell status-line message: `Info` renders in the theme
/// primary colour, `Error` in the theme danger colour (V2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StatusKind {
    Info,
    Error,
}

/// A status-line message with its severity.
#[derive(Clone, Debug)]
struct StatusMessage {
    text: String,
    kind: StatusKind,
}

impl StatusMessage {
    fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            kind: StatusKind::Info,
        }
    }

    fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            kind: StatusKind::Error,
        }
    }
}

/// Retained tasks (search/load/playback). Dropping a `Task` cancels it, so
/// they live here for the view's lifetime.
pub struct VistoraView {
    page: Page,
    collapsed: bool,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
    tasks: Vec<Task<()>>,

    /// History-cluster state (issue #84 slice 11: extracted
    /// verbatim from this view; GPUI-spawning history load / stats
    /// methods stay on the shell for now).
    history_ctl: HistoryState,
    /// Library scan + duplicates state (issue #84 slice 1: extracted
    /// from this view; only the state lives in `LibraryState`, the
    /// GPUI-spawning load/scan methods stay on the shell for now).
    library_ctl: LibraryState,
    /// Bumped at every pool mutation (`library`, the trending/popular
    /// catalog vecs, `search_ctl.results`, `explore_catalog`); the
    /// pool-cache key for collection summaries and the enriched
    /// watchlist — see `summaries_cache` / `enriched_cache`.
    pool_rev: u64,

    /// Search submit + recents state (issue #84 slice 4: extracted
    /// from this view; only the state lives in `ShellSearchState`, the
    /// submit/debounce GPUI methods stay on the shell for now).
    search_ctl: ShellSearchState,

    /// Palette-shell state (issue #84 slice 11: extracted
    /// verbatim from this view; GPUI-spawning palette
    /// focus/open/close and command-execution methods stay on the
    /// shell for now).
    palette_ctl: PaletteShellState,
    /// Notifications popover visibility (issue #80 B7b, B6 A17): honest
    /// empty-state panel under the header; no notification backend
    /// exists yet. Closed by the bell toggle, any page navigation,
    /// opening the palette, or Esc off the Player page.
    notifications_open: bool,
    /// Tracked scroll handle for the `page-scroll` container
    /// (issue #80 B7f): cloned into the Settings render so its frame
    /// pills can scroll retained rows into view via `ScrollAnchor`.
    page_scroll: gpui_kit::ScrollHandle,

    /// Details-cluster state (issue #84 slice 11: extracted
    /// verbatim from this view; GPUI-spawning details/episodes
    /// fetch methods stay on the shell for now).
    details_ctl: DetailsState,
    /// Trending-catalog state (issue #84 slice 11: extracted
    /// verbatim from this view; GPUI-spawning trending load methods
    /// stay on the shell for now).
    trending_ctl: TrendingState,
    /// Explore/filter-cluster state (issue #84 slice 5: extracted
    /// verbatim from this view; GPUI-spawning fetch/filter methods
    /// stay on the shell for now).
    explore_ctl: ExploreState,
    /// Settings-form state (issue #84 slice 7: extracted
    /// verbatim from this view; GPUI-spawning settings
    /// save/storage methods stay on the shell for now).
    settings_ctl: SettingsFormState,
    player_state: PlayerUiState,
    /// Playback-session state (issue #84 slice 6: extracted
    /// from this view; only the state lives in
    /// `PlayerShellState`, the GPUI-spawning
    /// playback/polling/IPC methods stay on the shell for
    /// now).
    player_ctl: PlayerShellState,
    /// Watchlist-cluster state (issue #84 slice 8: extracted
    /// verbatim from this view; GPUI-spawning watchlist
    /// toggle/reload methods stay on the shell for now).
    watchlist_ctl: WatchlistState,
    /// Collections/ratings-cluster state (issue #84 slice 9: extracted
    /// verbatim from this view; GPUI-spawning collection/rating
    /// methods stay on the shell for now).
    collections_ctl: CollectionsState,
    status: Option<StatusMessage>,
    /// Profiles/PIN-cluster state (issue #84 slice 10: extracted
    /// verbatim from this view; GPUI-spawning profile/PIN
    /// methods stay on the shell for now).
    profiles_ctl: ProfilesState,
}

/// Boot PIN-gate state (issue #58): which profile is locked, the in-memory
/// attempt throttle, and the generic surface message. Holds no credential
/// material — verification re-reads the stored Argon2id PHC via
/// `profile_service::verify_pin`.
struct PinGateState {
    slug: String,
    label: String,
    corrupt: bool,
    throttle: PinThrottle,
    message: Option<String>,
    /// A background verification is in flight (issue #58 follow-up):
    /// repeat submits are ignored until it completes, so the Argon2id
    /// hash never runs on the UI thread.
    verifying: bool,
}

impl PinGateState {
    /// State the throttle refusal at `now` (issue #58): when the
    /// backoff is still running, set the generic wait message and
    /// return the whole seconds remaining (rounded up); otherwise
    /// return `None` and leave the message untouched.
    fn throttled_message(&mut self, now: std::time::Instant) -> Option<u64> {
        let retry_after = self.throttle.retry_after(now);
        if retry_after.is_zero() {
            return None;
        }
        let secs = retry_after.as_secs() + u64::from(retry_after.subsec_millis() > 0);
        self.message = Some(format!(
            "Too many incorrect attempts. Try again in {secs}s."
        ));
        Some(secs)
    }

    /// Mark a background verification in flight and clear any stale
    /// gate message (issue #58).
    fn begin_verifying(&mut self) {
        self.verifying = true;
        self.message = None;
    }

    /// Apply a finished verification outcome to the gate (issue #58).
    ///
    /// The shell handles the unlock arms (`Correct`/`Unprotected`)
    /// before delegating here, so those arms change nothing. An
    /// incorrect PIN records a throttle failure; a corrupt credential
    /// block locks the gate permanently. Errors (containment/IO
    /// trouble verifying) stay behind the same generic message with no
    /// throttle escalation, so service detail — which could carry
    /// credential material — never reaches the surface.
    fn apply_failure_outcome(&mut self, result: &super::services::error::Result<PinVerify>) {
        match result {
            Ok(PinVerify::Incorrect) => {
                self.verifying = false;
                self.throttle.record_failure(Instant::now());
                self.message = Some(profile_service::PIN_INCORRECT_MESSAGE.to_string());
            }
            Ok(PinVerify::Corrupt) => {
                self.verifying = false;
                self.corrupt = true;
                self.message =
                    Some("This profile's PIN data is damaged and it stays locked.".to_string());
            }
            Err(_) => {
                self.verifying = false;
                self.message = Some(profile_service::PIN_INCORRECT_MESSAGE.to_string());
            }
            Ok(PinVerify::Correct | PinVerify::Unprotected) => {}
        }
    }
}

/// Consecutive empty player polls (at ~700ms each) after which a
/// stream that has produced no media at all is surfaced as a
/// temporary "still loading" failure instead of an endless spinner.
const STALL_POLL_THRESHOLD: u32 = 20;

/// Idle time after which the transport chrome hides during
/// fullscreen playback (mouse activity brings it back).
const CHROME_IDLE_HIDE: Duration = Duration::from_secs(3);

/// Whether player chrome (control bar + Back overlay) should be
/// shown: always outside fullscreen, while paused, and on
/// failure/offer pages (which need their buttons); only
/// idle-while-playing fullscreen playback hides it. This is the
/// *target* state; [`ChromePhase`] animates toward it.
const fn chrome_visible(fullscreen: bool, playing: bool, can_embed: bool, idle: Duration) -> bool {
    !fullscreen || !playing || !can_embed || idle.as_secs_f64() < CHROME_IDLE_HIDE.as_secs_f64()
}

/// Duration of the transport-chrome show/hide animation.
const CHROME_ANIM: Duration = Duration::from_millis(220);

/// Grace period after our own fullscreen toggle during which
/// `Window::is_fullscreen` may still report the pre-toggle state
/// (the X11/Wayland toggle is a request to the window manager,
/// applied asynchronously) and must not be trusted over our flag.
const FULLSCREEN_GRACE: Duration = Duration::from_millis(750);

/// Transport-chrome animation phase. `Animating` carries the eased
/// endpoints so reversing mid-flight starts from the current
/// progress instead of snapping.
#[derive(Debug, Clone, Copy, PartialEq)]
enum ChromePhase {
    /// Fully shown (progress 1).
    Visible,
    /// Fully hidden (progress 0).
    Hidden,
    /// Animating between `from` and `to` (0.0/1.0) since `started`.
    Animating {
        /// Progress at animation start.
        from: f32,
        /// Target progress (0.0 or 1.0).
        to: f32,
        /// When the animation started.
        started: Instant,
    },
}

/// Eased chrome progress `elapsed` after an animation from `from`
/// to `to` started at `started` (easeOutQuad, clamped).
#[allow(
    clippy::cast_precision_loss,
    reason = "millisecond counts are small; precision loss is irrelevant for animation progress"
)]
fn chrome_anim_progress(from: f32, to: f32, started: Instant, now: Instant) -> f32 {
    let t = (now.duration_since(started).as_secs_f32() / CHROME_ANIM.as_secs_f32()).clamp(0.0, 1.0);
    let eased = 1.0 - (1.0 - t) * (1.0 - t);
    from + (to - from) * eased
}

/// The activity instant implied by a JS-reported idle duration:
/// `now - idle`. `None` for non-finite or negative reports.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "guarded finite and >= 0 above; millisecond truncation is fine for an idle timestamp"
)]
fn activity_instant_from_idle(now: Instant, idle_ms: f64) -> Option<Instant> {
    if !idle_ms.is_finite() || idle_ms < 0.0 {
        return None;
    }
    now.checked_sub(Duration::from_millis(idle_ms as u64))
}

/// Fold a snapshot's `idle` report into the last-activity instant
/// (pointer activity inside the WebView never reaches GPUI
/// mouse-move, so the bridge reports its own idle time; taking the
/// max keeps whichever source is fresher).
fn fold_page_activity(last_activity: &mut Instant, idle_ms: Option<f64>) {
    if let Some(activity) =
        idle_ms.and_then(|idle| activity_instant_from_idle(Instant::now(), idle))
    {
        if activity > *last_activity {
            *last_activity = activity;
        }
    }
}

/// How a WebView media error should surface in the player UI.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ErrorSurface {
    /// No media error (`code == 0`).
    None,
    /// Genuinely unplayable media: latch the fallback offer
    /// (`can_embed = false` with `fallback_reason`/`embed_note`).
    Unsupported {
        /// Human-readable explanation for the offer panel (`embed_note`).
        note: String,
        /// `FallbackReason::UnsupportedMedia` display text (stored as
        /// `PlayerUiState::fallback_reason`).
        reason: String,
    },
    /// Temporary network/loading problem (or unrecognised code):
    /// show `error_note` with Retry; never claim unsupported.
    Temporary {
        /// Human-readable explanation shown with the Retry button.
        note: String,
    },
}

/// Whether `consecutive_empty_polls` empty snapshots (no duration,
/// position, buffered data, or playback) should flag a stall.
const fn stall_should_flag(consecutive_empty_polls: u32) -> bool {
    consecutive_empty_polls >= STALL_POLL_THRESHOLD
}

/// Whether playback is advancing (position past the buffering
/// warm-up) with no decoded video: no video tracks and zero video
/// width. Some engines silently drop an undecodable video track and
/// play only the audio — no media error fires, the picture stays
/// black — so the host must detect it from the snapshot instead.
/// Engines that don't report tracks (`video_tracks < 0`) never match.
fn snapshot_has_no_video(snapshot: &PlayerSnapshot) -> bool {
    snapshot.error_code == 0
        && snapshot.video_tracks == 0
        && snapshot.video_width <= 0.0
        && snapshot.position.is_some_and(|t| t > 2.0)
}

/// Whether `target` names an audio-only file (by extension, query
/// stripped). Such targets legitimately have no video track, so
/// [`snapshot_has_no_video`] must not latch an unsupported failure
/// for them.
fn is_audio_only_target(target: &str) -> bool {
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

/// Whether a `state()` snapshot has received no media at all:
/// duration unknown/zero, position `0`, nothing buffered, and not
/// playing. Missing fields (bridge not ready yet) count as empty.
fn snapshot_is_empty(
    position: Option<f64>,
    duration: Option<f64>,
    paused: Option<bool>,
    buffered: Option<f64>,
) -> bool {
    let zero_or_missing = |value: Option<f64>| value.is_none_or(|v| !v.is_finite() || v <= 0.0);
    zero_or_missing(duration)
        && zero_or_missing(position)
        && zero_or_missing(buffered)
        && paused != Some(false)
}

/// Map a WebView media error code (`HTMLMediaElement.error.code`, as
/// surfaced by the bridge's `state().error`) to its UI surface via
/// `playback_decision::classify_webview_error`: unsupported/decoder
/// failures latch the fallback offer, everything else (temporary
/// network, aborted, unknown codes) is a temporary failure.
fn error_surface_for(code: i64, message: &str) -> ErrorSurface {
    if code == 0 {
        return ErrorSurface::None;
    }
    match playback_decision::classify_webview_error(code) {
        MediaErrorKind::UnsupportedMedia | MediaErrorKind::DecoderFailure => {
            let trimmed = message.trim();
            let note = if trimmed.is_empty() {
                "The integrated player can't play this file.".to_string()
            } else {
                format!("The integrated player can't play this file ({trimmed}).")
            };
            ErrorSurface::Unsupported {
                note,
                reason: FallbackReason::UnsupportedMedia.to_string(),
            }
        }
        // Never claim unsupported for a temporary or unrecognised code.
        MediaErrorKind::TemporaryNetwork | MediaErrorKind::Aborted | MediaErrorKind::Unknown => {
            ErrorSurface::Temporary {
                note: "The stream is having trouble loading…".to_string(),
            }
        }
    }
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
fn player_command_for_ipc(body: &str) -> Option<PlayerCommand> {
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
enum PlayerKeyAction {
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
fn player_key_action(key: &str) -> Option<PlayerKeyAction> {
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

/// `last_ipc_at` kind for an Escape command — the Escape/Back
/// gesture family (IPC dedup, see [`ipc_recent`]).
const IPC_KIND_BACK: u8 = 0;
/// `last_ipc_at` kind for a Fullscreen command (IPC dedup).
const IPC_KIND_FULLSCREEN: u8 = 1;
/// `last_ipc_at` kind for a speed-cycle gesture (issue #67 IPC dedup).
const IPC_KIND_SPEED_CYCLE: u8 = 2;
/// `last_ipc_at` kind for a next-episode gesture (issue #67 IPC dedup).
const IPC_KIND_NEXT_EPISODE: u8 = 3;
/// `last_ipc_at` kind for a previous-episode gesture (issue #67 IPC dedup).
const IPC_KIND_PREV_EPISODE: u8 = 4;

/// Window during which a polling-counter gesture is suppressed
/// when the IPC path already executed the same command. Polling
/// runs every ~700ms, so 1500ms covers a gesture whose IPC post
/// and next poll both land for the same press (poll up to one tick
/// late, plus dispatch latency) without suppressing a deliberate
/// repeat press moments later for long.
const IPC_DEDUP_WINDOW: Duration = Duration::from_millis(1500);

/// Host-level debounce for Escape/Back/Fullscreen commands in
/// `handle_player_command`. One physical Esc/F press can arrive
/// twice (IPC fast path and polling-counter fallback, in either
/// order — the polling-side dedup only covers polling-after-IPC).
/// Executing both turned a single Esc into "exit fullscreen AND
/// close player". Escape and Back share one debounce slot, so a
/// duplicate delivery across that family is also collapsed. A
/// repeat within this window is dropped; a deliberate second press
/// after a beat still works.
const COMMAND_DEBOUNCE: Duration = Duration::from_millis(600);

/// Whether a debounced command may execute: always when it never
/// ran, or when the last execution is at least
/// [`COMMAND_DEBOUNCE`] ago. A future-dated record (clock games)
/// counts as recent.
fn debounce_allows(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|at| {
        now.checked_duration_since(at)
            .is_some_and(|elapsed| elapsed >= COMMAND_DEBOUNCE)
    })
}

/// Idle time after the last search-field edit before a debounced
/// search fires.
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(300);

/// Whether a debounced search captured at `captured_revision` may fire
/// against `current_revision`: only when no newer edit (or explicit
/// submit) has bumped the revision since it was scheduled, and the
/// query is non-empty.
const fn search_debounce_should_fire(
    captured_revision: u64,
    current_revision: u64,
    query_empty: bool,
) -> bool {
    !query_empty && captured_revision == current_revision
}

/// Whether a polling gesture counter (`esc`/`fs`, monotonic per
/// page load) advanced since the last snapshot: fire only on a
/// strict increase. Equal counts (no new gesture) and decreases
/// (page reload reset the counters without our reset landing
/// first) never fire.
#[must_use]
const fn command_should_fire(last_seq: u64, now_seq: u64) -> bool {
    now_seq > last_seq
}

/// Whether `last` is an IPC execution of the same `kind` within
/// [`IPC_DEDUP_WINDOW`] of `now` — i.e. a polling-counter fire for
/// that gesture would double-execute a command the page already
/// posted over IPC. Different kinds, stale timestamps, and
/// timestamps in the future relative to `now` never match.
#[must_use]
fn ipc_recent(last: Option<(u8, Instant)>, kind: u8, now: Instant) -> bool {
    last.is_some_and(|(last_kind, at)| {
        last_kind == kind
            && now
                .checked_duration_since(at)
                .is_some_and(|elapsed| elapsed <= IPC_DEDUP_WINDOW)
    })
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
const fn external_handoff_should_close_player(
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
const fn resolve_player_return_page(origin: Option<Page>) -> Page {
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
const fn mini_player_should_show(session_live: bool, page: Page) -> bool {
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
const fn navigation_away_should_close_player(session_live: bool, target: Page) -> bool {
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
fn should_record_outgoing_facts(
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
fn close_player_should_record_history(
    served_player_active: bool,
    player_webview_open: bool,
    position_secs: f64,
) -> bool {
    served_player_active || (player_webview_open && position_secs > 0.0)
}

/// Whether integrated playback completion may autoplay the next
/// episode (issue #25): only when the user opted in
/// (`autoplay_next_episode`, default off), this snapshot is the
/// false→true completion transition (not a re-polled latched
/// `ended`), a verified next episode exists in the TVMaze list, and
/// the series has a playable source (the same `play_target` gate as
/// the details Next-up row).
#[must_use]
#[allow(
    clippy::fn_params_excessive_bools,
    reason = "the four independent autoplay gates as a decision table"
)]
const fn should_autoplay_next_episode(
    autoplay_enabled: bool,
    completed_transition: bool,
    has_verified_next: bool,
    has_playable_source: bool,
) -> bool {
    autoplay_enabled && completed_transition && has_verified_next && has_playable_source
}

/// Whether autoplay was already consumed for player session
/// `generation`: the one-shot guard against `ended` re-fire loops
/// (re-polled `ended=true` snapshots, or a stale snapshot landing
/// after the latch was consumed). A new session bumps
/// `serve_generation`, so its completion may autoplay again; a
/// replay (`ended=false`) clears the consumed marker in the polling
/// caller, so re-ending after a replay may autoplay again too.
#[must_use]
const fn autoplay_generation_consumed(consumed: Option<u64>, generation: u64) -> bool {
    match consumed {
        Some(consumed_generation) => consumed_generation == generation,
        None => false,
    }
}

/// What a verified autoplay-next resolution should do (issue #67):
/// nothing (a legacy gate failed), play immediately (countdown `0`,
/// legacy behaviour), or arm the cancelable Up-Next countdown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UpNextDecision {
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
const fn up_next_arm_action(would_autoplay: bool, countdown_secs: u32) -> UpNextDecision {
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
struct UpNextPending {
    media: MediaRef,
    generation: u64,
    deadline: Instant,
}

impl UpNextPending {
    fn new(media: MediaRef, generation: u64, now: Instant, countdown_secs: u32) -> Self {
        Self {
            media,
            generation,
            deadline: now + Duration::from_secs(u64::from(countdown_secs)),
        }
    }

    /// Whole seconds left, ceiling-rounded (`10` at arm, `0` at/past
    /// the deadline). Pure given `now`.
    fn remaining_secs(&self, now: Instant) -> u32 {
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
enum UpNextTick {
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
fn up_next_tick(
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
const fn up_next_should_play_now(pending: &UpNextPending, current_generation: u64) -> bool {
    serve_generation_is_current(pending.generation, current_generation)
}

/// Map probed `ffprobe` chapters to player-page rows (issue #67).
/// Order/titles/fallbacks are the parser's job
/// (`remux_service::parse_ffprobe_chapters`); this is display
/// plumbing only.
fn chapter_uis(chapters: Vec<remux_service::Chapter>) -> Vec<ChapterUi> {
    chapters
        .into_iter()
        .map(|chapter| ChapterUi {
            start_secs: chapter.start_secs,
            title: chapter.title,
        })
        .collect()
}

/// Current-episode `(season, episode)` for autoplay, from the played
/// series ref's `episode_label` (`S01E02`, as details episode refs
/// carry). `None` for movies, label-less plays (e.g. local files,
/// whose refs carry no clean series label) and season-only labels —
/// no verifiable current episode, so no autoplay guess is made.
#[must_use]
fn autoplay_episode_coords(media: &MediaRef) -> Option<(u32, u32)> {
    if media.kind_label != "series" {
        return None;
    }
    let info = crate::release::parse(media.episode_label.as_deref()?);
    Some((info.season?, info.episode?))
}

/// Result line for a cache clear (issue #68): removed count, bytes
/// freed, and honest failure count when some entries could not go.
fn storage_clear_message(label: &str, report: &storage_service::ClearReport) -> String {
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

/// The playable ref for the autoplay-next episode. Mirrors
/// `episode_media_ref` in `pages/details.rs` (read-only there): the
/// clean series title stays (history/resume key on it), the episode's
/// own `SxxExx` label replaces any stale one, and only `play_target`
/// carries the `sxxexx` token the backend uses to pick the file.
#[must_use]
fn autoplay_episode_media_ref(media: &MediaRef, season: u32, episode: u32) -> MediaRef {
    let mut next = media.clone();
    next.episode_label = Some(format!("S{season:02}E{episode:02}"));
    next.play_target = Some(format!("{} s{season:02}e{episode:02}", media.title));
    next
}

/// `(volume, muted, speed, audio_track, subtitle_size,
/// subtitle_delay_secs)` seeding every new integrated player
/// session (issues #36/#55), sanitized from the persisted settings.
/// The audio index is carried as a preference only; see
/// [`seeded_audio_track`] for when it actually applies.
fn seeded_player_prefs(settings: &UserSettings) -> (f32, bool, f32, Option<usize>, u32, f64) {
    (
        settings_service::sanitize_player_volume(settings.player_volume),
        settings.player_muted,
        settings_service::sanitize_playback_speed(settings.playback_speed),
        settings.audio_track,
        settings_service::sanitize_subtitle_size(settings.subtitle_size),
        settings_service::sanitize_subtitle_delay_secs(settings.subtitle_delay_secs),
    )
}

/// The stored audio-track preference (issue #55) to apply in a
/// session whose bridge reports `count` tracks: `Some(index)` only
/// when that index exists in the reported tracks. `None` (auto) and
/// unknown/zero counts (`-1`/0, e.g. WebKitGTK without
/// `audioTracks`, where the Audio button hides) never apply and
/// never invent a track.
fn seeded_audio_track(preferred: Option<usize>, count: i32) -> Option<usize> {
    let preferred = preferred?;
    let count = usize::try_from(count).ok()?;
    (preferred < count).then_some(preferred)
}

/// Store an explicit audio-cycle choice into `settings` (issue #55);
/// the caller persists immediately, mirroring `persist_playback_speed`.
const fn store_audio_track_pref(settings: &mut UserSettings, index: usize) {
    settings.audio_track = Some(index);
}

/// Store an explicit subtitle-size choice, sanitized (issue #55).
const fn store_subtitle_size_pref(settings: &mut UserSettings, size: u32) {
    settings.subtitle_size = settings_service::sanitize_subtitle_size(size);
}

/// Store an explicit subtitle-delay choice, sanitized (issue #55).
fn store_subtitle_delay_pref(settings: &mut UserSettings, delay: f64) {
    settings.subtitle_delay_secs = settings_service::sanitize_subtitle_delay_secs(delay);
}

/// Flip the autoplay-next setting (issue #55 Settings toggle). The
/// autoplay gate reads this same field (`should_autoplay_next_episode`
/// via `maybe_autoplay_next_episode`); the settings form's Save
/// persists it.
const fn toggle_autoplay_next_episode(settings: &mut UserSettings) {
    settings.autoplay_next_episode = !settings.autoplay_next_episode;
}

/// `(has_next, has_prev)` for `(season, episode)` against an
/// already-loaded verified episode list (issue #36). Pure:
/// verified-list only, never a guessed `±1`.
fn episode_nav_flags_from_list(series: &SeriesEpisodes, season: u32, episode: u32) -> (bool, bool) {
    (
        episode_service::next_after_episode(series, season, episode).is_some(),
        episode_service::prev_before_episode(series, season, episode).is_some(),
    )
}

/// The already-loaded verified episode list for `media`, when the
/// details-page list (`episodes_state`) is for this series (issue
/// #25/#36 fast path). Mirrors the matching rule in
/// [`VistoraView::maybe_autoplay_next_episode`].
fn loaded_series_for<'a>(
    episodes_state: &'a EpisodesState,
    selected: Option<&MediaRef>,
    media: &MediaRef,
) -> Option<&'a SeriesEpisodes> {
    let EpisodesState::Ready(series) = episodes_state else {
        return None;
    };
    let loaded_for_series = series
        .show_name
        .trim()
        .eq_ignore_ascii_case(media.title.trim())
        || selected.is_some_and(|selected| selected.title == media.title);
    loaded_for_series.then_some(series)
}

/// Whether `candidate` is the exact play already showing on the
/// Player page (the re-click guard in `play_media`). Episode plays
/// share the series `id`, so identity also requires the same episode
/// label and play target: autoplay-next (same id, next episode's
/// label/target) is a new play, not a re-click.
#[must_use]
fn is_same_play_request(current: &MediaRef, candidate: &MediaRef) -> bool {
    current.id == candidate.id
        && current.episode_label == candidate.episode_label
        && current.play_target == candidate.play_target
}

/// A display ref from a stored watchlist-shaped row (watchlist item or
/// collection-member snapshot), mirroring the watchlist page's
/// construction exactly: no artwork is ever invented here.
fn media_ref_from_snapshot(item: &WatchlistItem, source_label: &str) -> MediaRef {
    MediaRef {
        id: item.id.clone(),
        title: item.title.clone(),
        year: item.year,
        kind_label: item.kind_label.clone(),
        source_label: source_label.to_string(),
        play_target: item.play_target.clone(),
        ..MediaRef::default()
    }
}

/// Watchlist display refs (issue #80 B7d, B6 A20): each saved item
/// matched against the shell pools by id first, then normalized
/// title; the pool clone lends artwork/rating/genres, then the
/// watchlist identity overwrites (id/title/kind/year/play target,
/// empty source so the caption leads with the year). Resume facts
/// come from the first matching history row carrying a position —
/// history always wins over any pool progress, and no row means no
/// resume segment (never fabricated).
///
/// Indexes by id, by normalized title, and by normalized history
/// title are built once per call (issue #82); first-pool-wins on
/// duplicate id/title and id precedence over title are unchanged.
fn watchlist_enriched_items(
    watchlist: &[WatchlistItem],
    pool: &[&MediaRef],
    history: &[HistoryItem],
) -> Vec<MediaRef> {
    let mut by_id: std::collections::HashMap<&str, &MediaRef> = std::collections::HashMap::new();
    let mut by_title: std::collections::HashMap<String, &MediaRef> =
        std::collections::HashMap::new();
    for media in pool {
        by_id.entry(media.id.as_str()).or_insert(media);
        by_title
            .entry(crate::util::normalize(&media.title))
            .or_insert(media);
    }
    let mut history_by_title: std::collections::HashMap<String, &HistoryItem> =
        std::collections::HashMap::new();
    for row in history {
        if row.position_secs.is_some() {
            history_by_title
                .entry(crate::util::normalize(&row.title))
                .or_insert(row);
        }
    }
    watchlist
        .iter()
        .map(|item| {
            let needle = crate::util::normalize(&item.title);
            let matched = by_id.get(item.id.as_str()).or_else(|| {
                if needle.is_empty() {
                    None
                } else {
                    by_title.get(&needle)
                }
            });
            let mut media = matched.map_or_else(
                || components::poster_card::media_from_title(&item.title, ""),
                |m| (*m).clone(),
            );
            media.id.clone_from(&item.id);
            media.title.clone_from(&item.title);
            media.kind_label.clone_from(&item.kind_label);
            media.year = item.year;
            media.play_target.clone_from(&item.play_target);
            media.source_label = String::new();
            let needle = crate::util::normalize(&item.title);
            let resume = history_by_title.get(&needle);
            media.resume_position_secs = resume.and_then(|row| row.position_secs);
            media.progress = resume.and_then(|row| {
                pages::home::progress_fraction(row.position_secs, row.duration_secs)
            });
            media
        })
        .collect()
}

/// Resolve a collection's curated members to display refs (issue
/// #59), in stored order. Resolution runs only through already
/// display-filtered pools (the shell's loaded library/catalog/search
/// vecs, indexed by id — re-checked here against moderation), then
/// the shell's equally filtered watchlist, then the member's own
/// stored snapshot (filtered by the watchlist predicate). A member
/// resolving nowhere visible is omitted from display (never deleted,
/// never shown raw): a pool hit that fails the re-check does NOT fall
/// back to its snapshot, so blocked art/text can never leak through
/// the fallback path.
#[allow(clippy::implicit_hasher)]
fn resolve_collection_members(
    collection: &Collection,
    pool_index: &std::collections::HashMap<&str, &MediaRef>,
    watchlist: &[WatchlistItem],
    allow_override: bool,
) -> Vec<MediaRef> {
    let mut resolved = Vec::new();
    for member in &collection.members {
        if let Some(pool_media) = pool_index.get(member.id.as_str()) {
            if visibility_service::media_ref_is_visible(pool_media, allow_override) {
                resolved.push((*pool_media).clone());
            }
            continue;
        }
        if let Some(item) = watchlist.iter().find(|item| item.id == member.id) {
            if visibility_service::watchlist_item_is_visible(item, allow_override) {
                resolved.push(media_ref_from_snapshot(item, "Watchlist"));
            }
            continue;
        }
        let snapshot = WatchlistItem::from(member);
        if visibility_service::watchlist_item_is_visible(&snapshot, allow_override) {
            resolved.push(media_ref_from_snapshot(&snapshot, "Collection"));
        }
    }
    resolved
}

/// Home/Library collection cards (issue #59): the collection name,
/// its first *visible* member's cached artwork (poster, else
/// backdrop — `None` when the first member has none, never borrowed
/// from a later member), and the visible member count.
#[allow(clippy::implicit_hasher)]
fn collection_summaries(
    collections: &[Collection],
    pool_index: &std::collections::HashMap<&str, &MediaRef>,
    watchlist: &[WatchlistItem],
    allow_override: bool,
) -> Vec<CollectionSummary> {
    collections
        .iter()
        .map(|collection| {
            let members =
                resolve_collection_members(collection, pool_index, watchlist, allow_override);
            CollectionSummary {
                id: collection.id.clone(),
                name: collection.name.clone(),
                poster_path: members.first().and_then(|member| {
                    member
                        .poster_path
                        .clone()
                        .or_else(|| member.backdrop_path.clone())
                }),
                member_count: members.len(),
            }
        })
        .collect()
}

/// Display name of the collection `id`, if the shell holds it.
fn collection_name_lookup(collections: &[Collection], id: &str) -> Option<String> {
    collections
        .iter()
        .find(|collection| collection.id == id)
        .map(|collection| collection.name.clone())
}

/// Stored member title for status messages (`None` when either the
/// collection or the member is unknown to the shell).
fn collection_member_title(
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

/// One parsed `window.__vistora.state()` snapshot from the bridge.
struct PlayerSnapshot {
    /// `t` — current time in seconds, if reported.
    position: Option<f64>,
    /// `d` — duration in seconds, if reported.
    duration: Option<f64>,
    /// `paused` — whether the element reports paused, if reported.
    paused: Option<bool>,
    /// `buffered` — buffered-ahead end in seconds, if reported.
    buffered: Option<f64>,
    /// `error` — media error code (`0` when there is none).
    error_code: i64,
    /// `errorMessage` — media error message (empty when there is none).
    error_message: String,
    /// `vw` — decoded video width in pixels (`0` when no video frame
    /// has been decoded / no video track).
    video_width: f64,
    /// `vt` — video track count (`-1` when the engine does not
    /// report it).
    video_tracks: i64,
    /// `idle` — milliseconds since the last in-page pointer/key
    /// activity, when reported.
    idle_ms: Option<f64>,
    /// `esc` — count of Esc gestures in the page since load
    /// (`0` when unreported). Polling fallback for `IPC_BACK`
    /// posts that never reach the host.
    esc_seq: u64,
    /// `fs` — count of fullscreen gestures in the page since load
    /// (double-click or `F` key; `0` when unreported). Polling
    /// fallback for `IPC_FULLSCREEN` posts that never reach the
    /// host.
    fs_seq: u64,
    /// `spd` — count of speed-cycle gestures in the page since load
    /// (issue #67; `0` when unreported). Polling fallback for
    /// `IPC_SPEED_CYCLE` posts that never reach the host.
    spd_seq: u64,
    /// `nxt` — count of next-episode (`n`) gestures in the page
    /// since load (issue #67; `0` when unreported). Polling
    /// fallback for `IPC_NEXT_EPISODE`.
    nxt_seq: u64,
    /// `prv` — count of previous-episode (`p`) gestures in the page
    /// since load (issue #67; `0` when unreported). Polling
    /// fallback for `IPC_PREV_EPISODE`.
    prv_seq: u64,
    /// `lastKey` — the most recent keydown the page received (empty
    /// until the first). Diagnostic for whether page-side keyboard
    /// handling runs at all when focus is in the WebView.
    last_key: String,
    /// `vol` — element volume (`0..=1`), if reported. `Option` like
    /// `position`/`paused`: a missing field (older cached page, or
    /// the `{}` not-ready poll) leaves the UI volume untouched
    /// instead of resetting it to a default every poll.
    volume: Option<f32>,
    /// `muted` — element muted flag, if reported (page-side `m` key
    /// flips this JS-only; without it the UI volume icon desyncs).
    muted: Option<bool>,
    /// `ended` — element ended flag, if reported. `Some(true)`
    /// latches session completion (see
    /// [`reconcile_player_snapshot_fields`]); `Some(false)` (replay /
    /// seek back) clears it; missing leaves it unchanged.
    ended: Option<bool>,
    /// `rate` — element `playbackRate`, if reported.
    rate: Option<f32>,
    /// `ac` — audio-track count (`-1` when the engine does not
    /// expose `audioTracks`), if reported; `None` when missing.
    audio_count: Option<i32>,
    /// `aa` — active audio-track index (`-1` when none/unknown,
    /// parsed to `None`), if reported; `None` when missing.
    audio_active: Option<usize>,
}

/// Parse one decoded `window.__vistora.state()` JSON object into a
/// [`PlayerSnapshot`]. Missing fields fall back to the pre-feature
/// defaults (notably the gesture counters read as `0`, which never
/// fires the polling fallback; the `vol`/`muted`/`ended`/`rate`
/// fields read as `None`, which preserves current UI state).
#[allow(
    clippy::cast_possible_truncation,
    reason = "volume/rate precision beyond f32 is irrelevant for UI state"
)]
fn parse_player_snapshot(state: &serde_json::Value) -> PlayerSnapshot {
    PlayerSnapshot {
        position: state.get("t").and_then(serde_json::Value::as_f64),
        duration: state.get("d").and_then(serde_json::Value::as_f64),
        paused: state.get("paused").and_then(serde_json::Value::as_bool),
        buffered: state.get("buffered").and_then(serde_json::Value::as_f64),
        error_code: state
            .get("error")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(0),
        error_message: state
            .get("errorMessage")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string(),
        video_width: state
            .get("vw")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.0),
        video_tracks: state
            .get("vt")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(-1),
        idle_ms: state.get("idle").and_then(serde_json::Value::as_f64),
        esc_seq: state
            .get("esc")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0),
        fs_seq: state
            .get("fs")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0),
        spd_seq: state
            .get("spd")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0),
        nxt_seq: state
            .get("nxt")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0),
        prv_seq: state
            .get("prv")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0),
        last_key: state
            .get("lastKey")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string(),
        volume: state
            .get("vol")
            .and_then(serde_json::Value::as_f64)
            .map(|v| v as f32),
        muted: state.get("muted").and_then(serde_json::Value::as_bool),
        ended: state.get("ended").and_then(serde_json::Value::as_bool),
        rate: state
            .get("rate")
            .and_then(serde_json::Value::as_f64)
            .map(|v| v as f32),
        audio_count: state
            .get("ac")
            .and_then(serde_json::Value::as_i64)
            .and_then(|count| i32::try_from(count).ok())
            .filter(|count| *count >= -1),
        audio_active: state
            .get("aa")
            .and_then(serde_json::Value::as_i64)
            .filter(|index| *index >= 0)
            .and_then(|index| usize::try_from(index).ok()),
    }
}

/// Reconcile the page-authoritative snapshot fields (`vol`,
/// `muted`, `ended`, `rate`) into the UI state, mirroring how
/// position/duration/paused are reconciled in
/// [`PlayerShellState::apply_player_snapshot`]: when a field is present
/// the page wins (overwriting optimistic Rust writes from transport
/// buttons); when it is missing (`None` — older cached page or the
/// `{}` not-ready poll) the current UI value is left untouched.
///
/// * `volume`: finite values clamp to `0.0..=1.0` into
///   `PlayerUiState::volume`; non-finite values are ignored.
/// * `muted`: overwrites `PlayerUiState::muted`, so a page-side
///   `m`-key mute reaches the volume icon/label.
/// * `rate`: stored into `rate` and clamped into
///   `PlayerUiState::speed` when finite and positive; anything else
///   keeps the last value.
/// * `ac`/`aa` (issue #36): overwrite `audio_track_count` /
///   `audio_active` when present; missing preserves both.
/// * `ended`: `Some(true)` latches `completed` (the session-ended
///   flag a later autoplay-next/watched-completion consumer reads)
///   and presents completion via existing `PlayerUiState` fields —
///   `playing = false`, `buffering = false` (transport chrome also
///   shows while paused). It is *not* a failure: `can_embed` and the
///   error/fallback notes are untouched. `Some(false)` (replay or
///   seek back from the end) clears the latch.
fn reconcile_player_snapshot_fields(
    state: &mut PlayerUiState,
    snapshot: &PlayerSnapshot,
    completed: &mut bool,
    rate: &mut f32,
    sync_prefs: bool,
) {
    // `sync_prefs` is false for the one snapshot captured before the
    // seeded initial prefs were applied to a fresh page (issue #36):
    // its element defaults (vol/rate 1.0) must not overwrite the
    // seeded UI state; the next snapshot reconciles normally.
    if sync_prefs {
        if let Some(volume) = snapshot.volume {
            if volume.is_finite() {
                state.volume = volume.clamp(0.0, 1.0);
            }
        }
        if let Some(muted) = snapshot.muted {
            state.muted = muted;
        }
        if let Some(new_rate) = snapshot.rate {
            if new_rate.is_finite() && new_rate > 0.0 {
                *rate = new_rate;
                state.speed = clamp_speed(new_rate);
            }
        }
        if let Some(count) = snapshot.audio_count {
            state.audio_track_count = count;
        }
        if let Some(active) = snapshot.audio_active {
            state.audio_active = Some(active);
        }
    }
    if let Some(ended) = snapshot.ended {
        if ended != *completed {
            tracing::debug!(
                "playback {} (ended={} rate={})",
                if ended { "completed" } else { "resumed" },
                ended,
                *rate,
            );
        }
        *completed = ended;
        if ended {
            state.playing = false;
            state.buffering = false;
        }
    }
}

/// Whole seconds elapsed since an embedded session started (issue
/// #53), for the `watched_secs` recorded at `close_player`.
///
/// Timing unavailable (`None` start) records `0` — never a guess — and
/// a start after `now` (clock quirk) also clamps to `0` via
/// `checked_duration_since`.
fn watched_secs_since(started_at: Option<Instant>, now: Instant) -> u64 {
    started_at
        .and_then(|started| now.checked_duration_since(started))
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// The player-reported duration in whole seconds (issue #53), or
/// `None` when unknown: non-finite, non-positive, sub-second, or
/// out-of-range durations record no duration rather than a fabricated
/// one. The state default `0.0` ("unknown") therefore stays absent.
fn known_duration_secs(duration_secs: f64) -> Option<u64> {
    if !duration_secs.is_finite() || duration_secs <= 0.0 {
        return None;
    }
    let secs = Duration::try_from_secs_f64(duration_secs).ok()?.as_secs();
    (secs > 0).then_some(secs)
}

/// Retained Settings form fields, built by `VistoraView::new_settings_inputs`.
struct SettingsInputs {
    player: Entity<InputState>,
    subtitle: Entity<InputState>,
    library: Entity<InputState>,
    ytdlp: Entity<InputState>,
    tmdb_key: Entity<InputState>,
    vpn: Entity<InputState>,
    /// Artwork-cache cap field (issue #68).
    artwork_cap: Entity<InputState>,
    /// Backup path field (issue #68).
    backup_path: Entity<InputState>,
}

/// Retained Profiles form fields (issue #57), built by
/// `VistoraView::new_profile_inputs`.
struct ProfileInputs {
    new_slug: Entity<InputState>,
    new_name: Entity<InputState>,
    rename: Entity<InputState>,
    delete: Entity<InputState>,
    /// Masked PIN-panel fields (issue #58).
    pin_current: Entity<InputState>,
    pin_new: Entity<InputState>,
    pin_confirm: Entity<InputState>,
}

/// Library scan + duplicates state (issue #84 slice 1: extracted
/// verbatim from VistoraView; GPUI-spawning load/scan methods stay
/// on the shell for now, this struct owns only the state).
#[derive(Debug)]
#[allow(
    clippy::struct_field_names,
    reason = "field names extracted verbatim from VistoraView (issue #84 slice 1)"
)]
struct LibraryState {
    library: Vec<MediaRef>,
    library_dirs: Vec<String>,
    library_state: LoadState,
    /// Stale-completion guard for library scans: bumped on every
    /// `load_library` start; completions capturing an old value are
    /// no-ops (issue #49, mirroring `explore_generation`).
    library_generation: u64,
    /// What the latest completed scan could not cover (missing or
    /// unreadable configured folders, depth-cap hits), rendered as
    /// one line on the Library page instead of the empty state.
    library_scan_report: library_service::ScanReport,
    /// Running counts from the in-flight library scan (issue #60),
    /// fed by a bounded polling task while `library_state` is
    /// `Loading`; reset when a scan completes or is cancelled.
    library_scan_progress: library_service::ScanProgress,
    /// Cancellation token of the in-flight library scan (issue #60):
    /// `Some` only between `load_library` start and its completion
    /// applying. The Library page's Cancel button cancels it; the
    /// walk then stops and its completion keeps the previous library
    /// contents and previous on-disk index untouched.
    library_scan_cancel: Option<library_service::CancelToken>,
    /// Per-file sizes from the latest completed scan (issue #62),
    /// keyed by each library ref's id; feeds duplicate grouping
    /// without any render-path filesystem access. Replaced only by a
    /// completed scan (a cancelled scan keeps the previous map).
    library_sizes: BTreeMap<String, u64>,
    /// Whether the Library page shows the Duplicates view instead of
    /// the poster grid (issue #62). Session-only view state, like
    /// the sidebar collapse; the persisted opt-in is
    /// `UserSettings::hash_duplicates`.
    duplicate_view: bool,
    /// In-memory validated content hashes by member path
    /// (issue #62): never persisted, revalidated against each
    /// member's scan stamp at grouping time, and pruned of stale
    /// entries whenever a scan completes.
    duplicate_hashes: library_service::HashCache,
    /// Whether an opt-in hashing job is currently running.
    duplicate_hash_running: bool,
    /// Latest mirrored progress of the running hashing job.
    duplicate_hash_progress: library_service::HashProgress,
    /// Stale-completion guard for hashing jobs (issue #62), bumped
    /// on every job start and toggle-off.
    duplicate_hash_generation: u64,
    /// Cancellation token of the running hashing job, if any.
    duplicate_hash_cancel: Option<library_service::CancelToken>,
    /// Latest hashing outcome line for the Duplicates view
    /// (blocked-by-playback, cancelled, complete, …).
    duplicate_hash_message: Option<String>,
    /// Shared playback block for the hashing job (issue #62):
    /// mirrors `player_webview.is_some()` (updated at the three
    /// assignment sites) so the background hasher — which cannot
    /// read view state — aborts promptly if playback starts
    /// mid-job. The shell additionally refuses to START a job while
    /// a session is active.
    duplicate_hash_playback_blocked: std::sync::Arc<AtomicBool>,
}

/// Outcome of [`LibraryState::apply_scan_outcome`] (issue #84).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScanApplied {
    Stale,
    Complete,
    Cancelled,
}

impl LibraryState {
    /// Cancel the in-flight library scan (issue #60), if any. The
    /// walk polls the token per entry and its completion applies the
    /// `Cancelled` arm (previous contents kept); this only flips the
    /// flag — it never blocks the UI thread.
    fn cancel_scan(&mut self) {
        if let Some(token) = &self.library_scan_cancel {
            token.cancel();
        }
    }

    /// Begin a library scan (issue #60): mark the page loading, bump
    /// the scan generation (stale completions/pollers become no-ops),
    /// install a fresh cancellation token, and reset the progress
    /// mirror. Returns the new generation and the token for the
    /// background scan.
    fn begin_scan(&mut self) -> (u64, library_service::CancelToken) {
        self.library_state = LoadState::Loading;
        self.library_generation += 1;
        let generation = self.library_generation;
        let cancel = library_service::CancelToken::new();
        self.library_scan_cancel = Some(cancel.clone());
        self.library_scan_progress = library_service::ScanProgress::default();
        (generation, cancel)
    }

    /// Whether a scan captured at `generation` still owns the page:
    /// generation current and still loading (issue #60 progress
    /// poller condition).
    fn is_scan_current(&self, generation: u64) -> bool {
        library_generation_is_current(generation, self.library_generation)
            && self.library_state == LoadState::Loading
    }

    /// Apply a finished library scan (issue #60): stale generations
    /// change nothing; otherwise clear the token/progress mirror and
    /// either replace the library (complete, pruning stale duplicate
    /// hashes) or keep the previous contents (cancelled). The shell
    /// states the cancellation and bumps the pool revision on
    /// complete, so this only transitions state.
    fn apply_scan_outcome(
        &mut self,
        generation: u64,
        dirs: Vec<String>,
        outcome: library_service::IndexedScanOutcome,
    ) -> ScanApplied {
        if !library_generation_is_current(generation, self.library_generation) {
            return ScanApplied::Stale;
        }
        self.library_scan_cancel = None;
        self.library_scan_progress = library_service::ScanProgress::default();
        match outcome {
            library_service::IndexedScanOutcome::Complete(items, scan_report, sizes) => {
                self.library_dirs = dirs;
                self.library = items;
                self.library_sizes = sizes;
                self.library_scan_report = scan_report;
                // Issue #62: duplicate groups derive from the
                // fresh library/sizes on every render, and
                // hashes whose stamp no longer matches (file
                // touched/resized/vanished) are dropped now.
                library_service::prune_stale_hashes(
                    &mut self.duplicate_hashes,
                    &self.library,
                    &self.library_sizes,
                );
                self.library_state = LoadState::Ready;
                ScanApplied::Complete
            }
            library_service::IndexedScanOutcome::Cancelled => {
                // Issue #60: keep the previous library, dirs,
                // and scan report exactly as they were.
                self.library_state = LoadState::Ready;
                ScanApplied::Cancelled
            }
        }
    }

    /// Mirror embedded-playback activity into the shared hashing
    /// block (issue #62). Called at every `player_webview`
    /// assignment site (`Some` on fresh WebView build, `None` in
    /// `close_player`/`show_not_embeddable`; the reuse branch keeps
    /// an existing `Some`, so the flag stays set). The background
    /// hasher polls this flag and aborts mid-job if playback starts.
    fn set_duplicate_hash_playback_blocked(&self, blocked: bool) {
        self.duplicate_hash_playback_blocked
            .store(blocked, Ordering::Relaxed);
    }

    /// Toggle the Library page between the poster grid and the
    /// Duplicates view (issue #62). Session-only view state.
    const fn toggle_duplicate_view(&mut self) {
        self.duplicate_view = !self.duplicate_view;
    }

    /// Stop the running hashing job (issue #62): bump the job
    /// generation (stale completions become no-ops), cancel and
    /// drop any running job's token, and state the cancellation
    /// when a job was actually running.
    fn stop_hashing(&mut self) {
        let was_running = self.duplicate_hash_running;
        self.duplicate_hash_generation = self.duplicate_hash_generation.saturating_add(1);
        if let Some(token) = self.duplicate_hash_cancel.take() {
            token.cancel();
        }
        self.duplicate_hash_running = false;
        self.duplicate_hash_message = was_running.then(|| "Hashing cancelled.".to_string());
    }

    /// Cancel the running hashing job (issue #62), if any. The job
    /// polls the token per file/chunk and its completion (kept
    /// generation-current) applies the partial hashes plus the
    /// cancelled line.
    fn cancel_hashing(&mut self) {
        if let Some(token) = &self.duplicate_hash_cancel {
            token.cancel();
        }
    }

    /// The files worth hashing (issue #62):
    /// [`library_service::duplicate_hash_targets`] over the current
    /// duplicate groups (same-size group members without a
    /// validated hash).
    fn hash_targets(&self) -> Vec<library_service::HashTarget> {
        let groups = library_service::group_duplicates(
            &self.library,
            &self.library_sizes,
            &self.duplicate_hashes,
        );
        library_service::duplicate_hash_targets(&groups, &self.duplicate_hashes)
    }

    /// Begin a hashing job over `total` targets (issue #62): bump
    /// the job generation, install a fresh cancellation token, and
    /// reset the running/message/progress state. Returns the new
    /// generation and the token for the background job.
    fn begin_hashing(&mut self, total: usize) -> (u64, library_service::CancelToken) {
        self.duplicate_hash_generation = self.duplicate_hash_generation.saturating_add(1);
        let generation = self.duplicate_hash_generation;
        let cancel = library_service::CancelToken::new();
        self.duplicate_hash_cancel = Some(cancel.clone());
        self.duplicate_hash_running = true;
        self.duplicate_hash_message = None;
        self.duplicate_hash_progress = library_service::HashProgress {
            completed: 0,
            total,
        };
        (generation, cancel)
    }

    /// Apply a finished hashing job (issue #62): stale generations
    /// (toggle-off/newer job) are no-ops; otherwise merge the hashes,
    /// prune any whose stamp no longer matches the current library
    /// (a rescan may have landed mid-job), and state the outcome.
    fn apply_duplicate_hash_outcome(
        &mut self,
        generation: u64,
        outcome: library_service::HashJobOutcome,
        total: usize,
    ) {
        if !duplicate_hash_generation_is_current(generation, self.duplicate_hash_generation) {
            return;
        }
        self.duplicate_hash_running = false;
        self.duplicate_hash_cancel = None;
        self.duplicate_hash_progress = library_service::HashProgress {
            completed: outcome.completed_files,
            total,
        };
        let hashed = outcome.hashes.len();
        for hash in outcome.hashes {
            self.duplicate_hashes.insert(hash.path.clone(), hash);
        }
        library_service::prune_stale_hashes(
            &mut self.duplicate_hashes,
            &self.library,
            &self.library_sizes,
        );
        self.duplicate_hash_message = Some(if outcome.cancelled {
            format!("Hashing cancelled \u{2014} {hashed} of {total} files hashed.")
        } else if outcome.aborted_for_playback {
            format!(
                "Hashing stopped because playback started \u{2014} {hashed} of {total} files hashed."
            )
        } else if outcome.failed_files > 0 {
            format!(
                "Hashing complete \u{2014} {hashed} files hashed, {} skipped.",
                outcome.failed_files
            )
        } else {
            format!("Hashing complete \u{2014} {hashed} files hashed.")
        });
    }
}

/// Search submit + recents state (issue #84 slice 4: extracted
/// verbatim from VistoraView; submit/debounce GPUI methods stay
/// on the shell for now).
#[derive(Debug)]
struct ShellSearchState {
    /// Retained search input entity (was `VistoraView::search`).
    input: Entity<InputState>,
    /// Search lifecycle (was `search_state`).
    state: SearchState,
    /// Latest search hits (was `search_results`).
    results: Vec<MediaRef>,
    /// Stale-completion guard for debounced/submitted searches
    /// (was `search_revision`).
    revision: u64,
    /// Recently submitted queries, most recent first (bounded in
    /// `search_recents`); loaded once at construction and persisted on
    /// every submit.
    recent: Vec<String>,
}

/// Outcome of [`ShellSearchState::apply_search_result`] (issue #84).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SearchApplied {
    Stale,
    Ready,
    Failed,
}

impl ShellSearchState {
    /// Bump the search revision (stale-completion guard) and return
    /// the new revision. Saturating: the guard only needs monotonicity.
    const fn bump_revision(&mut self) -> u64 {
        self.revision = self.revision.saturating_add(1);
        self.revision
    }

    /// Reset to idle: no search state and no results. The shell bumps
    /// the pool revision and notifies.
    fn reset_to_idle(&mut self) {
        self.state = SearchState::Idle;
        self.results.clear();
    }

    /// Record a query in recents via [`search_recents::record_explicit`];
    /// returns whether the list changed.
    fn record_explicit(&mut self, query: &str, explicit: bool) -> bool {
        search_recents::record_explicit(&mut self.recent, query, explicit)
    }

    /// Clear every recorded recent via [`search_recents::clear`];
    /// returns whether anything was dropped.
    fn clear_recents(&mut self) -> bool {
        search_recents::clear(&mut self.recent)
    }

    /// Replace the recorded recents (issue #84): the shell installs
    /// the persisted list on PIN unlock and after a storage import.
    fn set_recents(&mut self, recents: Vec<String>) {
        self.recent = recents;
    }

    /// Apply a direct-target result (issue #76): one synthetic hit for
    /// the classified target plus the `Ready` state. The shell bumps
    /// the pool revision, runs the close-player check, switches to the
    /// Search page, and notifies.
    fn apply_direct_result(&mut self, query: String, label: &str, item_kind: &str) {
        self.results = vec![MediaRef {
            id: query.clone(),
            title: query.clone(),
            year: None,
            kind_label: item_kind.to_string(),
            source_label: label.to_string(),
            quality: None,
            seeds: 0,
            episode_label: None,
            play_target: Some(query.clone()),
            poster_path: None,
            backdrop_path: None,
            overview: String::new(),
            rating: None,
            genres: Vec::new(),
            cast: Vec::new(),
            ..MediaRef::default()
        }];
        self.state = SearchState::Ready {
            query,
            kind: "Direct target".to_string(),
        };
    }

    /// Begin a title search: state `Loading` for `query` and clear any
    /// previous results. The shell bumps the pool revision, runs the
    /// close-player check, and spawns the search.
    fn begin_loading(&mut self, query: String) {
        self.state = SearchState::Loading { query };
        self.results.clear();
    }

    /// Apply a finished title search (issue #84): a stale `revision`
    /// (a newer edit or submit intervened) changes nothing; otherwise
    /// `Ok` installs the hits and the `Ready` state, and `Err` states
    /// the failure (results unchanged). The shell bumps the pool
    /// revision on `Ready` and notifies on `Ready`/`Failed`.
    fn apply_search_result(
        &mut self,
        revision: u64,
        query: String,
        kind: String,
        result: super::services::error::Result<Vec<MediaRef>>,
    ) -> SearchApplied {
        if self.revision != revision {
            return SearchApplied::Stale;
        }
        match result {
            Ok(hits) => {
                self.results = hits;
                self.state = SearchState::Ready { query, kind };
                SearchApplied::Ready
            }
            Err(error) => {
                self.state = SearchState::Failed {
                    query,
                    message: error.to_string(),
                };
                SearchApplied::Failed
            }
        }
    }
}

/// Explore/filter-cluster state (issue #84 slice 5: extracted
/// verbatim from VistoraView; GPUI-spawning fetch/filter methods stay
/// on the shell for now).
#[derive(Debug)]
#[allow(
    clippy::struct_field_names,
    reason = "field names extracted verbatim from VistoraView (issue #84 slice 5)"
)]
struct ExploreState {
    /// Explore search-within field; its text mirrors
    /// `catalog_filters.query` (subscription writes in, the filter
    /// handler writes back on Clear so the field empties with it).
    explore_query: Entity<InputState>,
    /// Preset-name field for the filter-bar preset row (issue #61);
    /// retained like `explore_query`, shared by Explore and Library.
    filter_preset_name: Entity<InputState>,
    catalog_filters: CatalogFilters,
    /// Explore source tab (issue #37): Library by default.
    explore_source: ExploreSource,
    /// Whether the Explore filter bar is shown (issue #80 B7d, B6
    /// A21: the frame's Filters button toggles it). Session-only
    /// view state, shown by default like the pre-B7d always-inline bar.
    explore_filters_visible: bool,
    /// Accumulated TMDB pages for the remote Explore sources.
    explore_catalog: PagedCatalog,
    /// Initial remote-page load state for Explore.
    explore_remote_state: LoadState,
    /// A "load more" fetch is in flight.
    explore_loading_more: bool,
    /// Last remote Explore fetch failure note (items are kept).
    explore_load_error: Option<String>,
    /// Stale-completion guard for remote Explore fetches: bumped on
    /// every fetch start and source switch; completions capturing an
    /// old value are no-ops.
    explore_generation: u64,
    search_filters: CatalogFilters,
}

/// Outcome of [`ExploreState::apply_fetch_outcome`] (issue #84).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FetchApplied {
    Stale,
    Complete,
    Failed,
}

impl ExploreState {
    /// Begin a remote Explore fetch (issue #37): bump the generation
    /// (stale completions become no-ops) and state the loading side.
    /// A first-page fetch (`load_more == false`) resets the
    /// accumulated catalog and clears any stale load error; a
    /// load-more fetch keeps the items on screen. Returns the new
    /// generation and whether the catalog was reset (the shell bumps
    /// the pool revision on reset).
    fn begin_fetch(&mut self, load_more: bool) -> (u64, bool) {
        self.explore_generation += 1;
        let generation = self.explore_generation;
        if load_more {
            self.explore_loading_more = true;
            (generation, false)
        } else {
            self.explore_loading_more = false;
            self.explore_remote_state = LoadState::Loading;
            self.explore_catalog.reset();
            self.explore_load_error = None;
            (generation, true)
        }
    }

    /// Apply a finished remote Explore fetch (issue #37): a stale
    /// generation (a newer fetch or a source switch intervened)
    /// changes nothing; otherwise clear the loading flags and either
    /// append the fetched page or state the failure (accumulated
    /// items are kept either way). The shell bumps the pool revision
    /// on `Complete` and notifies on `Complete`/`Failed`.
    fn apply_fetch_outcome(
        &mut self,
        generation: u64,
        result: Result<(Vec<MediaRef>, u32, u32), ()>,
    ) -> FetchApplied {
        if self.explore_generation != generation {
            return FetchApplied::Stale;
        }
        self.explore_loading_more = false;
        self.explore_remote_state = LoadState::Ready;
        if let Ok((items, total_pages, fetched_page)) = result {
            self.explore_load_error = None;
            self.explore_catalog
                .append_page(fetched_page, total_pages, items);
            FetchApplied::Complete
        } else {
            // Keep any accumulated items; the page re-offers
            // the same button as Retry.
            self.explore_load_error =
                Some("TMDB could not be reached. Check your connection and try again.".to_string());
            FetchApplied::Failed
        }
    }

    /// State the no-TMDB-key outcome (issue #37): the remote page is
    /// ready (not loading), no load-more is in flight, and no stale
    /// load error survives. The shell notifies.
    fn note_no_api_key(&mut self) {
        self.explore_remote_state = LoadState::Ready;
        self.explore_loading_more = false;
        self.explore_load_error = None;
    }

    /// Whether "load more" may fetch another page (issue #37): a
    /// remote source with no fetch already running. The shell adds
    /// the TMDB-key check.
    fn can_load_more(&self) -> bool {
        self.explore_source.is_remote()
            && !self.explore_loading_more
            && self.explore_remote_state != LoadState::Loading
    }

    /// The next TMDB page to fetch (issue #37): the catalog's next
    /// page, or one past the highest loaded page when at/past the
    /// last known page (the load-more retry shape).
    fn next_page(&self) -> u32 {
        self.explore_catalog
            .next_page()
            .unwrap_or_else(|| self.explore_catalog.page() + 1)
    }

    /// Switch the Explore source tab (issue #37): assign the new
    /// source; for the local Library, invalidate any in-flight
    /// remote fetch (generation bump + clear the fetch state, so a
    /// late completion becomes a no-op in
    /// [`Self::apply_fetch_outcome`]). Remote sources leave the
    /// fetch state to [`Self::begin_fetch`] via the shell's fetch
    /// start. Returns whether the source actually changed.
    fn switch_source(&mut self, source: ExploreSource) -> bool {
        let changed = self.explore_source != source;
        self.explore_source = source;
        if !source.is_remote() {
            self.explore_generation += 1;
            self.explore_loading_more = false;
            self.explore_remote_state = LoadState::Ready;
            self.explore_load_error = None;
        }
        changed
    }
}

/// Playback-session state (issue #84 slice 6: extracted
/// verbatim from VistoraView; GPUI-spawning
/// playback/polling/IPC methods stay on the shell for now).
#[derive(Debug)]
#[allow(
    clippy::struct_field_names,
    reason = "field names extracted verbatim from VistoraView (issue #84 slice 6)"
)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent playback-session flags, not interrelated states"
)]
struct PlayerShellState {
    /// Session-ended latch: set by an `ended` bridge snapshot (see
    /// [`reconcile_player_snapshot_fields`]), cleared by an
    /// `ended=false` snapshot (replay/seek-back) and on every
    /// session start/`close_player`. View-side because
    /// `PlayerUiState` has no completed field; the autoplay-next
    /// consumer (`maybe_autoplay_next_episode`, issue #25) reads the
    /// false→true transition of this latch.
    /// Completion itself surfaces via `player_state.playing`/
    /// `buffering` (both false while latched).
    player_completed: bool,
    /// Instant the current embedded session started (issue #53): set
    /// in `open_embedded_player_url`'s tail on every session start,
    /// cleared by `close_player` and by the non-embedded presentations
    /// that reset `player_completed`. `close_player` derives the
    /// session's `watched_secs` from it; `None` means session timing
    /// is unavailable and records `0`, never a guess.
    player_session_started_at: Option<Instant>,
    /// Serve generation for which autoplay-next was already consumed
    /// (issue #25): set when a completion commits to resolving the
    /// next episode, before the latch is cleared / the next play
    /// starts, so re-polled `ended=true` snapshots cannot loop.
    /// Compared against `serve_generation` (see
    /// [`autoplay_generation_consumed`]); cleared by the polling
    /// caller whenever the completion latch is false (replay).
    autoplay_consumed_generation: Option<u64>,
    /// Verified next episode counting down on the Up-Next card
    /// (issue #67): armed by `maybe_autoplay_next_episode` instead
    /// of playing instantly when `autoplay_countdown_secs > 0`,
    /// fired by the poll tick at its deadline or by Play-now, and
    /// cleared by Cancel/Esc, any new play (`play_media`), and
    /// `close_player`. Its `player_state.up_next` twin is display
    /// only; this field is authoritative.
    up_next_pending: Option<UpNextPending>,
    /// Last page-reported `playbackRate` (issue #36: also mirrors
    /// `player_state.speed`, seeded from settings at session start
    /// and driven by the CycleSpeed button via bridge `setSpeed`).
    player_rate: f32,
    /// Initial-prefs apply stage for a fresh player page (issue #36):
    /// `0` = nothing pending, `1` = seeded prefs not yet sent to the
    /// new page, `2` = sent, awaiting the first post-apply snapshot
    /// (whose volume/rate must reconcile normally). Prevents the
    /// fresh element's `1.0` defaults from overwriting the seeded UI
    /// state for one poll before the apply lands.
    player_prefs_apply_stage: u8,
    /// Pending stored audio-track seed (issue #55): set at session
    /// start when a preference is stored, applied on the first poll
    /// whose snapshot reports a positive track count (see
    /// `seeded_audio_track`), then cleared. Unknown counts keep it
    /// pending without applying anything; cleared by `close_player`.
    player_audio_track_seed_pending: bool,
    /// Page Back/OpenExternal returns to after playback (#38):
    /// captured in `play_media` when playback starts from a
    /// non-Player page (autoplay/next-episode supersedes from the
    /// Player page keep the original origin); `None` resolves to
    /// Home. Taken (one-shot) by the Back/OpenExternal handlers.
    player_return_page: Option<Page>,
    /// True while an external-player launch is in flight (set by
    /// `play_external` before spawning, cleared by its `Finished`
    /// handler on success and error alike): re-entry — e.g. an
    /// `OpenExternal` double-click — is a no-op, so no duplicate
    /// player processes spawn.
    external_launch_in_progress: bool,
    /// One-shot resume handshake for the `OpenExternal` fallback: the
    /// arm captures `player_state.position_secs` here *before*
    /// `close_player` resets it, and `play_external` `take()`s it into
    /// `PlayRequest::start_position_secs`. When it is `None` (fresh
    /// plays), `play_external` falls back to the saved history resume
    /// position for the title instead.
    pending_fallback_position: Option<f64>,
    /// Resume position (seconds) for the current embedded-player
    /// session, looked up from history in `open_embedded_player_url`'s
    /// common tail. Applied (and cleared) by `start_player_polling` on
    /// the first poll that reports a positive duration: seeked to when
    /// comfortably before the end, dropped when near the end. Cleared
    /// also by `close_player`.
    pending_resume_secs: Option<f64>,
    player_media: Option<MediaRef>,
    player_webview: Option<Entity<gpui_webview::WebView>>,
    player_polling: bool,
    /// Receiver for page-side IPC commands from the embedded
    /// player's `wry` handler (see `open_embedded_player_url`).
    /// `Some` only between a fresh WebView build and
    /// [`Self::start_player_ipc_task`], which `take()`s it into the
    /// drain task — so a second starter call (WebView reuse) is a
    /// no-op. `None` again after `close_player`.
    player_ipc_rx: Option<std::sync::Arc<std::sync::Mutex<mpsc::Receiver<String>>>>,
    /// Last `esc` / `fs` gesture counters seen via polling
    /// snapshots (see [`PlayerSnapshot::esc_seq`]). Reset to `0` on
    /// every (re)load in `open_embedded_player_url`, matching the
    /// fresh page-side counters, so the first poll is a baseline and
    /// never fires spuriously.
    last_esc_seq: u64,
    last_fs_seq: u64,
    /// Issue #67 counterparts for the `spd` / `nxt` / `prv` bridge
    /// counters, same baseline/reset discipline as `esc`/`fs`.
    last_spd_seq: u64,
    last_nxt_seq: u64,
    last_prv_seq: u64,
    /// Last IPC-executed player command as `(kind, instant)` —
    /// kind `0` = Escape/Back gesture family, `1` = Fullscreen,
    /// `2` = speed cycle, `3` = next episode, `4` = previous
    /// episode (issue #67; see the `IPC_KIND_*` consts). Lets the
    /// polling fallback suppress re-firing a gesture the IPC path
    /// already executed ([`ipc_recent`]).
    last_ipc_at: Option<(u8, Instant)>,
    /// Last executed Escape/Back / Fullscreen command instants, for
    /// the host-level debounce in `handle_player_command`: one
    /// physical Esc/F press can be delivered twice (IPC fast path +
    /// polling counter fallback, in either arrival order), and
    /// executing both turned a single Esc into "exit fullscreen AND
    /// close player". Escape and Back share the `last_back_at`
    /// slot, so a duplicate delivery across that family is likewise
    /// collapsed. Any repeat within [`COMMAND_DEBOUNCE`] is dropped.
    last_back_at: Option<Instant>,
    last_fullscreen_at: Option<Instant>,
    /// Issue #67 host debounce slots, same dual-delivery rationale
    /// as Esc/Fullscreen above: speed-cycle presses share one slot,
    /// next/previous episode share another (the episode-nav family,
    /// like Escape/Back). A deliberate repeat within
    /// [`COMMAND_DEBOUNCE`] is dropped — the documented tradeoff
    /// for exactly-once delivery across the IPC + polling paths.
    last_cycle_speed_at: Option<Instant>,
    last_episode_nav_at: Option<Instant>,
    /// Whether the player page is in OS fullscreen (video-only
    /// layout: no title bar, topbar, status strip, or sidebar).
    /// Synced against `window.is_fullscreen()` in `render` so a
    /// window-manager exit can't leave it stale.
    player_fullscreen: bool,
    /// When `player_fullscreen` last changed by our own toggle.
    /// `Window::is_fullscreen` only updates once the window manager
    /// answers the toggle request, so the sync in
    /// `sync_fullscreen_layout` trusts our flag until this is older
    /// than the grace period (and only then reconciles a
    /// WM-initiated exit).
    fullscreen_set_at: Option<Instant>,
    /// Transport-chrome show/hide animation phase (fullscreen idle
    /// auto-hide animates height+opacity instead of jumping).
    chrome_phase: ChromePhase,
    /// Last pointer activity (GPUI mouse-move over chrome, or the
    /// WebView bridge's JS idle report via polling). Drives the
    /// fullscreen transport-bar auto-hide.
    last_pointer_activity: Instant,
    /// Last page-reported keydown (`lastKey` in the bridge state),
    /// for change logging in polling diagnostics.
    last_page_key: String,
    /// Last GPUI mouse position seen, to ignore no-op move events.
    last_mouse_pos: Option<gpui_kit::Point<gpui_kit::Pixels>>,
    served_player: Option<playback_service::ServeCloseHandle>,
    /// Live torrent stats cell of the current served session
    /// (issue #68): set/cleared everywhere `served_player` is, and
    /// read (snapshot only) at diagnostics-collect time.
    served_live_stats: Option<playback_service::LiveStatsCell>,
    /// Last fresh WebView build outcome this session (issue #68):
    /// `NotAttempted` until the first integrated play builds one.
    webview_build_outcome: diagnostics_service::WebViewBuildOutcome,
    /// Successful local-remux output currently being played by the
    /// embedded player, if any. Created under
    /// `temp_dir()/playr-remux/` by `remux_service::remux_local_file`;
    /// deleted (best-effort) when the session ends — `close_player`,
    /// a superseding play, or quit — via
    /// `remux_service::cleanup_remux_output`, so a remuxed copy
    /// does not consume disk for the rest of the machine's uptime.
    remuxed_player_path: Option<std::path::PathBuf>,
    /// Embedded-player HTML written for the current play, if any.
    /// Unique per play (`player_html_path`, issue #17); tracked like
    /// `remuxed_player_path` so the previous play's file is deleted
    /// when a new play supersedes it and the current one on
    /// close/quit — unique names would otherwise leak one file per
    /// play in `/tmp` for the machine's uptime.
    tracked_player_html_path: Option<std::path::PathBuf>,
    /// Language tag of the current session's subtitle track, when
    /// tagged (solely for the remembered-pref derivation at close).
    player_subtitle_lang: Option<String>,
    /// Whether the user explicitly touched any subtitle control
    /// (toggle/delay/size) this session. Only then does close
    /// record a subtitle pref — an auto-chosen track alone records
    /// nothing (see `subtitle_service::explicit_subtitle_pref`).
    player_subtitle_explicit: bool,
    /// Shared async-completion guard (see
    /// [`serve_generation_is_current`]): bumped when a new player
    /// session starts (serve/remux starters, the integrated-play
    /// entry funnel, a not-embeddable presentation), when the player
    /// closes, and on quit. Background completions capturing an old
    /// value are stale no-ops.
    serve_generation: u64,
}

/// Snapshot of one embedded session's recordable facts (#84 slice 30), extracted before the background record spawn.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SessionFacts {
    title: String,
    episode_label: Option<String>,
    tmdb_id: Option<String>,
    genres: Vec<String>,
    subtitle_pref: Option<crate::history::SubtitlePref>,
    position: u64,
    facts: history_service::PlayFacts,
}

/// Outcome of consuming a pending stored audio-track seed on a
/// polled snapshot (#84): `Pending` keeps the seed armed,
/// `Applied(index)` selected that track, `Cleared` consumed the
/// seed without a usable index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AudioSeed {
    Pending,
    Applied(usize),
    Cleared,
}

/// Outcome of [`PlayerShellState::arm_up_next`] (issue #84).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UpNextArm {
    None,
    PlayNow,
    Countdown,
}

impl PlayerShellState {
    /// Reset the playback-session fields for a closed player
    /// (#84 slice 16: the shell records the session's facts first,
    /// then resets; the returned handle is closed by the shell).
    /// Fields not reset here are exactly those `close_player` never
    /// reset — see the shell's `close_player`.
    fn reset_session(&mut self, rate: f32) -> Option<playback_service::ServeCloseHandle> {
        self.serve_generation = self.serve_generation.saturating_add(1);
        let served = self.served_player.take();
        self.served_live_stats = None;
        self.player_webview = None;
        self.player_subtitle_lang = None;
        self.player_subtitle_explicit = false;
        self.pending_resume_secs = None;
        self.player_ipc_rx = None;
        self.player_media = None;
        self.player_polling = false;
        self.player_completed = false;
        self.up_next_pending = None;
        self.player_session_started_at = None;
        self.player_prefs_apply_stage = 0;
        self.player_audio_track_seed_pending = false;
        self.player_rate = rate;
        served
    }

    /// Delete the tracked remux output of the current session, if
    /// any (best-effort; only paths under `temp_dir()/playr-remux/`
    /// are ever removed — see `remux_service::cleanup_remux_output`).
    /// Idempotent: the tracked path is taken, so repeat calls no-op.
    fn cleanup_tracked_remux(&mut self) {
        if let Some(path) = self.remuxed_player_path.take() {
            remux_service::cleanup_remux_output(&path);
        }
    }

    /// Delete the tracked per-play player HTML, if any (best-effort).
    /// Only paths this view itself created via [`player_html_path`]
    /// are ever tracked, and `take` makes repeat calls no-ops. Called
    /// from `close_player`/`on_quit`; a superseding play deletes the
    /// previous file in `open_embedded_player_url`.
    fn cleanup_tracked_player_html(&mut self) {
        if let Some(path) = self.tracked_player_html_path.take() {
            if path.parent() == Some(std::env::temp_dir().as_path()) {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    /// Host debounce slot for `command` (#84 slice 23): one
    /// physical press can arrive twice (IPC fast path + polling
    /// fallback, either order), so related commands share a slot —
    /// Escape/Back and Next/PrevEpisode are families — and a repeat
    /// within [`COMMAND_DEBOUNCE`] is dropped.
    const fn debounce_slot(&mut self, command: &PlayerCommand) -> Option<&mut Option<Instant>> {
        match command {
            PlayerCommand::Back | PlayerCommand::Escape => Some(&mut self.last_back_at),
            PlayerCommand::Fullscreen => Some(&mut self.last_fullscreen_at),
            PlayerCommand::CycleSpeed => Some(&mut self.last_cycle_speed_at),
            PlayerCommand::NextEpisode | PlayerCommand::PrevEpisode => {
                Some(&mut self.last_episode_nav_at)
            }
            _ => None,
        }
    }

    /// Whether `command` may execute at `now` (#84 slice 23):
    /// commands without a debounce slot are always admitted;
    /// slotted commands are admitted only when [`debounce_allows`]
    /// and stamp their slot with `now`.
    fn admit_command(&mut self, command: &PlayerCommand, now: Instant) -> bool {
        let Some(slot) = self.debounce_slot(command) else {
            return true;
        };
        if !debounce_allows(*slot, now) {
            return false;
        }
        *slot = Some(now);
        true
    }

    /// Record an IPC-executed `command` at `now` (#84 slice 23),
    /// stamping `last_ipc_at` with its dedup kind. The shell calls
    /// this *before* handling the command so the polling fallback
    /// suppresses its duplicate delivery of the same gesture.
    const fn note_ipc_command(&mut self, command: &PlayerCommand, now: Instant) {
        let kind = match command {
            PlayerCommand::Escape => Some(IPC_KIND_BACK),
            PlayerCommand::Fullscreen => Some(IPC_KIND_FULLSCREEN),
            PlayerCommand::CycleSpeed => Some(IPC_KIND_SPEED_CYCLE),
            PlayerCommand::NextEpisode => Some(IPC_KIND_NEXT_EPISODE),
            PlayerCommand::PrevEpisode => Some(IPC_KIND_PREV_EPISODE),
            _ => None,
        };
        if let Some(kind) = kind {
            self.last_ipc_at = Some((kind, now));
        }
    }

    /// Whether an IPC execution of `kind` is still within
    /// [`IPC_DEDUP_WINDOW`] of `now` (#84 slice 23); see the free
    /// `ipc_recent` fn.
    fn ipc_recent(&self, kind: u8, now: Instant) -> bool {
        ipc_recent(self.last_ipc_at, kind, now)
    }

    /// Install a freshly serving session's close handle and live
    /// stats cell (#84 slice 23), replacing whatever supersede left.
    fn install_served_session(
        &mut self,
        close: playback_service::ServeCloseHandle,
        live_stats: Option<playback_service::LiveStatsCell>,
    ) {
        self.served_player = Some(close);
        self.served_live_stats = live_stats;
    }

    /// Stash the `OpenExternal` fallback position (#84 slice 29):
    /// only when there is media to launch, so the one-shot value
    /// cannot leak into a later fresh play; positions `<= 1.0`
    /// capture nothing.
    fn stash_fallback_position(&mut self, has_media: bool, pos: f64) {
        if has_media {
            self.pending_fallback_position = (pos > 1.0).then_some(pos);
        }
    }

    /// Claim an external launch (#84 slice 29): `false` when one is
    /// already in flight (e.g. an `OpenExternal` double-click), so
    /// no duplicate player processes spawn.
    const fn begin_external_launch(&mut self) -> bool {
        if self.external_launch_in_progress {
            return false;
        }
        self.external_launch_in_progress = true;
        true
    }

    /// Release the external-launch claim (#84 slice 29), called on
    /// every completion path so the guard can never stick.
    const fn finish_external_launch(&mut self) {
        self.external_launch_in_progress = false;
    }

    /// Record our own fullscreen toggle (#84 slice 29): the flag
    /// plus its instant, which gates trusting the window's report.
    const fn apply_fullscreen_toggle(&mut self, value: bool, now: Instant) {
        self.player_fullscreen = value;
        self.fullscreen_set_at = Some(now);
    }

    /// Whether fullscreen must exit because the shell left the
    /// player page (#84 slice 29).
    const fn should_exit_fullscreen_off_page(&self, on_player_page: bool) -> bool {
        self.player_fullscreen && !on_player_page
    }

    /// Trust a window-manager fullscreen exit (#84 slice 29): when
    /// our flag says fullscreen, the window says it is not, and the
    /// toggle settled longer ago than [`FULLSCREEN_GRACE`], clear
    /// the flag and report the trust. Until the grace elapses,
    /// `is_fullscreen` may merely report the pre-toggle state.
    fn trust_window_exit(&mut self, window_fullscreen: bool, now: Instant) -> bool {
        if self.player_fullscreen
            && !window_fullscreen
            && self
                .fullscreen_set_at
                .is_some_and(|at| now.duration_since(at) > FULLSCREEN_GRACE)
        {
            self.player_fullscreen = false;
            self.fullscreen_set_at = None;
            true
        } else {
            false
        }
    }

    /// Advance the chrome animation toward `desired` visibility and
    /// return the current progress (1 = fully shown, 0 = hidden).
    /// Reversals start from the in-flight progress, never snap.
    ///
    /// Moved verbatim from `VistoraView::sync_chrome` (#84 slice 29);
    /// fields are unqualified here, and `now` is caller-supplied.
    fn sync_chrome(&mut self, desired: bool, now: Instant) -> f32 {
        let target = if desired { 1.0 } else { 0.0 };
        let (current, settled) = match self.chrome_phase {
            ChromePhase::Visible => (1.0, true),
            ChromePhase::Hidden => (0.0, true),
            ChromePhase::Animating { from, to, started } => {
                let progress = chrome_anim_progress(from, to, started, now);
                let done = now.duration_since(started) >= CHROME_ANIM;
                (progress, done)
            }
        };
        if settled {
            let done = (desired && current >= 1.0) || (!desired && current <= 0.0);
            if done {
                self.chrome_phase = if desired {
                    ChromePhase::Visible
                } else {
                    ChromePhase::Hidden
                };
            } else {
                self.chrome_phase = ChromePhase::Animating {
                    from: current,
                    to: target,
                    started: now,
                };
            }
            return current;
        }
        // Mid-animation: keep heading to `target`; reverse if flipped.
        let heading_to_target = match self.chrome_phase {
            ChromePhase::Animating { to, .. } => (to - target).abs() < f32::EPSILON,
            ChromePhase::Visible | ChromePhase::Hidden => false,
        };
        if !heading_to_target {
            self.chrome_phase = ChromePhase::Animating {
                from: current,
                to: target,
                started: now,
            };
        }
        current
    }

    /// Decode `esc`/`fs` counter increases into fallback commands
    /// (the page may have eaten the keydown or the IPC post may
    /// have no-opped, so an increased counter is the reliable
    /// signal). A counter whose IPC execution is still recent
    /// ([`ipc_recent`]) is suppressed; the recorded counters
    /// always advance to the snapshot values, so a suppressed
    /// fire is not retried and a reload-reset decrease simply
    /// re-baselines without firing.
    ///
    /// Moved verbatim from `VistoraView` (issue #84); fields are
    /// unqualified here.
    fn gesture_fallback_commands(
        &mut self,
        snapshot: &PlayerSnapshot,
        now: Instant,
    ) -> Vec<PlayerCommand> {
        let mut pending: Vec<PlayerCommand> = Vec::new();
        if command_should_fire(self.last_esc_seq, snapshot.esc_seq)
            && !self.ipc_recent(IPC_KIND_BACK, now)
        {
            pending.push(PlayerCommand::Escape);
        }
        self.last_esc_seq = snapshot.esc_seq;
        if command_should_fire(self.last_fs_seq, snapshot.fs_seq)
            && !self.ipc_recent(IPC_KIND_FULLSCREEN, now)
        {
            pending.push(PlayerCommand::Fullscreen);
        }
        self.last_fs_seq = snapshot.fs_seq;
        // Issue #67 host-owned shortcut gestures, identical
        // discipline: increase fires once unless the IPC fast path
        // already executed this kind within the dedup window; the
        // baselines always advance (suppressed fires never retry,
        // reload resets re-baseline silently). Volume ↑/↓ and digit
        // seeks are page-local in the bridge and have no counters —
        // they reconcile via the `vol`/`t` snapshot fields instead.
        if command_should_fire(self.last_spd_seq, snapshot.spd_seq)
            && !self.ipc_recent(IPC_KIND_SPEED_CYCLE, now)
        {
            pending.push(PlayerCommand::CycleSpeed);
        }
        self.last_spd_seq = snapshot.spd_seq;
        if command_should_fire(self.last_nxt_seq, snapshot.nxt_seq)
            && !self.ipc_recent(IPC_KIND_NEXT_EPISODE, now)
        {
            pending.push(PlayerCommand::NextEpisode);
        }
        self.last_nxt_seq = snapshot.nxt_seq;
        if command_should_fire(self.last_prv_seq, snapshot.prv_seq)
            && !self.ipc_recent(IPC_KIND_PREV_EPISODE, now)
        {
            pending.push(PlayerCommand::PrevEpisode);
        }
        self.last_prv_seq = snapshot.prv_seq;
        pending
    }

    /// Apply one polling snapshot to `ui` (see the error state
    /// machine documented on `VistoraView::start_player_polling`).
    /// `empty_polls`/`had_error_note` are the polling closure's stall
    /// tracking, passed in because Retry clears `error_note` from
    /// `handle_player_command` where the counter is unreachable.
    /// `fallback_offer` is the shell-computed
    /// `playback_mode.allows_fallback_offer()` latch input (#84).
    ///
    /// Returns gesture-fallback commands decoded from the `esc`/`fs`
    /// counters (see [`PlayerSnapshot::esc_seq`]) for the caller to
    /// execute via `VistoraView::handle_player_command`: this fn has no
    /// `&mut Window`, which the Fullscreen/Back arms need. A counter
    /// increase fires its command unless the IPC path already
    /// executed the same gesture within [`IPC_DEDUP_WINDOW`]
    /// ([`ipc_recent`]); the recorded counters always advance to
    /// the snapshot values, so a suppressed fire is not retried and
    /// a reload-reset decrease simply re-baselines without firing.
    ///
    /// Moved verbatim from `VistoraView` (issue #84); playback-session
    /// fields are unqualified here and the UI fields go through `ui`.
    fn apply_player_snapshot(
        &mut self,
        ui: &mut PlayerUiState,
        snapshot: &PlayerSnapshot,
        empty_polls: &mut u32,
        had_error_note: &mut bool,
        sync_prefs: bool,
        fallback_offer: bool,
    ) -> Vec<PlayerCommand> {
        fold_page_activity(&mut self.last_pointer_activity, snapshot.idle_ms);
        // Diagnostic: a changed page-side lastKey proves keydowns
        // reach the WebView page (vs. swallowed before it).
        if !snapshot.last_key.is_empty() && snapshot.last_key != self.last_page_key {
            tracing::trace!(
                "page keydown lastKey={:?} esc={} fs={}",
                snapshot.last_key,
                snapshot.esc_seq,
                snapshot.fs_seq
            );
            self.last_page_key.clone_from(&snapshot.last_key);
        }
        // Gesture counters before every other section — including
        // the latched-unsupported skip below: Esc must still leave
        // (or exit fullscreen on) a latched failure page.
        let pending = self.gesture_fallback_commands(snapshot, Instant::now());
        // Retry clears `error_note`; detect the transition and
        // restart the stall count so the retry gets a full threshold
        // before re-flagging.
        if *had_error_note && ui.error_note.is_none() && ui.can_embed {
            *empty_polls = 0;
        }
        if let Some(t) = snapshot.position {
            ui.position_secs = t;
        }
        if let Some(d) = snapshot.duration {
            if d > 0.0 {
                ui.duration_secs = d;
            }
        }
        // Page-authoritative volume/muted/ended/rate (like position/
        // duration above): page `m` mute + natural end reach the UI
        // within one poll; `ended` latches `player_completed`.
        reconcile_player_snapshot_fields(
            ui,
            snapshot,
            &mut self.player_completed,
            &mut self.player_rate,
            sync_prefs,
        );
        // Latched unsupported failure: position/duration above are the
        // only fields still applied. Skip everything else so the
        // latched notes are not overwritten every tick.
        let latched_unsupported = !ui.can_embed;
        if !latched_unsupported {
            if let Some(paused) = snapshot.paused {
                ui.playing = !paused;
            }
            if snapshot.error_code != 0 {
                *empty_polls = 0;
                match error_surface_for(snapshot.error_code, &snapshot.error_message) {
                    ErrorSurface::Unsupported { note, reason } => {
                        // Genuine unsupported media: latch the failure
                        // page. The external offer (and button) exists
                        // only in IntegratedFallback mode.
                        ui.latch_embed_failure(fallback_offer, note, Some(reason));
                    }
                    ErrorSurface::Temporary { note } => {
                        ui.error_note = Some(note);
                        ui.buffering = false;
                    }
                    ErrorSurface::None => {}
                }
            } else if snapshot_has_no_video(snapshot)
                && !self
                    .player_media
                    .as_ref()
                    .and_then(|media| media.play_target.as_deref())
                    .is_some_and(is_audio_only_target)
            {
                // Audio is playing but no video track was decoded
                // (the engine dropped an undecodable video track
                // without firing a media error): latch the same
                // unsupported-failure page as a decoder error. Audio
                // files legitimately have no video track and skip this.
                *empty_polls = 0;
                ui.latch_embed_failure(
                    fallback_offer,
                    "The integrated player is playing audio but no video                      track could be decoded."
                        .to_string(),
                    Some(FallbackReason::UnsupportedMedia.to_string()),
                );
            } else if snapshot_is_empty(
                snapshot.position,
                snapshot.duration,
                snapshot.paused,
                snapshot.buffered,
            ) {
                *empty_polls = empty_polls.saturating_add(1);
                if stall_should_flag(*empty_polls) {
                    ui.error_note = Some(
                        "Still loading — the integrated player hasn't \
                         received any media yet."
                            .to_string(),
                    );
                    ui.buffering = false;
                } else if ui.error_note.is_none() {
                    if let (Some(t), Some(buffered)) = (snapshot.position, snapshot.buffered) {
                        ui.buffering = buffered < t + 2.0;
                    }
                }
            } else {
                // Media has arrived: reset the stall count and clear
                // any temporary-failure note.
                *empty_polls = 0;
                ui.error_note = None;
                if let (Some(t), Some(buffered)) = (snapshot.position, snapshot.buffered) {
                    ui.buffering = buffered < t + 2.0;
                }
            }
        }
        *had_error_note = ui.error_note.is_some();
        pending
    }

    /// Whether seeded prefs still await their one apply to a fresh
    /// player page (issue #84: moved from the shell's stage read).
    const fn prefs_apply_pending(&self) -> bool {
        self.player_prefs_apply_stage == 1
    }

    /// Mark the seeded prefs as sent (stage `1` → `2`); the first
    /// post-apply snapshot reconciles normally and clears the stage
    /// (issue #84: moved from the shell's stage write).
    const fn mark_prefs_applied(&mut self) {
        self.player_prefs_apply_stage = 2;
    }

    /// Clear the prefs-apply stage after a post-apply snapshot,
    /// unless that snapshot is the one the apply just preceded
    /// (issue #84: moved from the shell's stage clear).
    const fn clear_prefs_stage_after_snapshot(&mut self, prefs_just_applied: bool) {
        if self.player_prefs_apply_stage == 2 && !prefs_just_applied {
            self.player_prefs_apply_stage = 0;
        }
    }

    /// Consume the pending stored audio-track seed against the
    /// track count a snapshot reports (issue #84: moved from the
    /// shell's seed block). Unknown/non-positive counts keep the
    /// seed pending; a positive count clears it whether the
    /// configured index applies or is out of range.
    fn consume_audio_seed(&mut self, count: Option<i32>, configured: Option<usize>) -> AudioSeed {
        if !self.player_audio_track_seed_pending {
            return AudioSeed::Pending;
        }
        let Some(count) = count.filter(|c| *c > 0) else {
            return AudioSeed::Pending;
        };
        self.player_audio_track_seed_pending = false;
        seeded_audio_track(configured, count).map_or(AudioSeed::Cleared, AudioSeed::Applied)
    }

    /// Clear the autoplay consumed-generation marker whenever the
    /// completion latch is false (replay / fresh session), re-arming
    /// a later completion (issue #84: moved from the shell).
    const fn clear_autoplay_marker_if_not_completed(&mut self) {
        if !self.player_completed {
            self.autoplay_consumed_generation = None;
        }
    }

    /// Take the pending history resume position once the bridge
    /// reports a positive duration: seekable (comfortably before
    /// the end) returns it, near-end drops it, and an unknown
    /// duration keeps it pending (issue #84: moved from the shell;
    /// the duration check precedes the clear, the near-end check
    /// follows it, matching the original order).
    fn take_resume_seek(&mut self, duration: Option<f64>) -> Option<f64> {
        let pos = self.pending_resume_secs?;
        let duration = duration.filter(|d| *d > 0.0)?;
        self.pending_resume_secs = None;
        (pos < duration - 5.0).then_some(pos)
    }

    /// Drop any armed Up-Next countdown and its card (issue #67).
    /// Idempotent; called on cancel/Esc, every new play, and close.
    fn clear_up_next(&mut self, ui: &mut PlayerUiState) {
        self.up_next_pending = None;
        ui.up_next = None;
    }

    /// Start (or count down to) a verified next episode (issue #84:
    /// moved from the shell, which passes the autoplay setting and
    /// raw countdown in and acts on the returned [`UpNextArm`] —
    /// playing now via `play_media`, or notifying for the card).
    ///
    /// Callers have already passed the legacy autoplay gates via
    /// [`should_autoplay_next_episode`] and consumed this
    /// generation's one attempt. With a `0s` countdown setting this
    /// is the exact legacy behaviour (consume the latch, play now);
    /// otherwise the play is armed generation-guarded and the poll
    /// tick ([`Self::tick_up_next`]) fires it at the deadline. The
    /// completion latch stays set while counting, so re-polled
    /// `ended=true` snapshots cannot re-arm, and a replay
    /// (`ended=false`) cancels via the tick.
    fn arm_up_next(
        &mut self,
        ui: &mut PlayerUiState,
        next_media: &MediaRef,
        generation: u64,
        autoplay_enabled: bool,
        countdown_raw: u32,
    ) -> UpNextArm {
        let countdown_secs = settings_service::sanitize_autoplay_countdown_secs(countdown_raw);
        match up_next_arm_action(
            should_autoplay_next_episode(
                autoplay_enabled,
                true,
                true,
                next_media.play_target.is_some(),
            ),
            countdown_secs,
        ) {
            UpNextDecision::None => UpNextArm::None,
            UpNextDecision::PlayNow => {
                self.player_completed = false;
                self.clear_up_next(ui);
                UpNextArm::PlayNow
            }
            UpNextDecision::Countdown => {
                self.up_next_pending = Some(UpNextPending::new(
                    next_media.clone(),
                    generation,
                    Instant::now(),
                    countdown_secs,
                ));
                ui.up_next = Some(UpNextCard {
                    title: next_media.title.clone(),
                    episode_label: next_media.episode_label.clone(),
                    remaining_secs: countdown_secs,
                });
                UpNextArm::Countdown
            }
        }
    }

    /// Fire the armed Up-Next play now (expiry or Play-now): takes
    /// the pending play, clears its card, and returns it for the
    /// shell to route through the normal `play_media` path
    /// (moderation/PIN gates included). Stale-generation pendings
    /// are dropped, never played. Moved from the shell (issue #84);
    /// shared by the tick's Fire path and the Play-now command.
    fn fire_up_next(&mut self, ui: &mut PlayerUiState) -> Option<MediaRef> {
        let pending = self.up_next_pending.take()?;
        ui.up_next = None;
        if !up_next_should_play_now(&pending, self.serve_generation) {
            return None;
        }
        self.player_completed = false;
        Some(pending.media)
    }

    /// Poll-tick the Up-Next countdown (issue #84: moved from the
    /// shell): update the card's remaining seconds, cancel
    /// stale/replayed pendings, or fire at the deadline. The shell
    /// routes a `Some(media)` return through `play_media`; stale
    /// pendings are dropped silently, as the shell's `fire_up_next`
    /// did.
    fn tick_up_next(&mut self, ui: &mut PlayerUiState, now: Instant) -> Option<MediaRef> {
        match up_next_tick(
            self.up_next_pending.as_ref(),
            self.serve_generation,
            self.player_completed,
            now,
        ) {
            UpNextTick::None => None,
            UpNextTick::Cancel => {
                self.clear_up_next(ui);
                None
            }
            UpNextTick::Remaining(secs) => {
                if let Some(card) = &mut ui.up_next {
                    card.remaining_secs = secs;
                }
                None
            }
            UpNextTick::Fire => self.fire_up_next(ui),
        }
    }

    /// Present the not-embeddable player-page session state (#84
    /// slice 21: moved verbatim from
    /// `VistoraView::show_not_embeddable`).
    ///
    /// Presenting this page is a new player-page session: bump the
    /// shared generation so a still-pending background completion
    /// for the previous session (serve, remux, or the local Direct
    /// probe) cannot later overwrite it. Callers that captured the
    /// generation have already checked it before calling (the
    /// serve/remux failure paths), and the probe reconciliation
    /// calls this only after its own check, so the bump never
    /// invalidates the caller's own verdict. `rate` is the seeded
    /// playback speed the shell derived from settings.
    fn present_not_embeddable(&mut self, media: &MediaRef, rate: f32) {
        self.serve_generation = self.serve_generation.saturating_add(1);
        self.player_webview = None;
        self.player_polling = false;
        self.player_media = Some(media.clone());
        self.player_completed = false;
        self.up_next_pending = None;
        self.player_session_started_at = None;
        self.player_rate = rate;
        self.player_subtitle_lang = None;
        self.player_subtitle_explicit = false;
    }

    /// Supersede the previous served session (#84 slice 22):
    /// take its close handle for the shell to close, drop its
    /// live-stats cell, and bump the serve generation
    /// (saturating), returning the handle and the new generation.
    ///
    /// The shell closes the returned handle, cleans the tracked
    /// remux, and records the outgoing session's facts — which
    /// read the still-old `player_media` — before seeding the new
    /// session, so the generation bump stays before that
    /// recording and the captured generation is read after the
    /// bump, exactly as the inline remux head did.
    fn supersede_previous(&mut self) -> (Option<playback_service::ServeCloseHandle>, u64) {
        let served = self.served_player.take();
        self.served_live_stats = None;
        self.serve_generation = self.serve_generation.saturating_add(1);
        (served, self.serve_generation)
    }

    /// Finish starting an embedded session (#84 slice 22: the
    /// tail of `open_embedded_player_url` after the `player_state`
    /// assignment, moved verbatim).
    ///
    /// Arms the audio-track seed and the fresh subtitle-session
    /// state, re-baselines every gesture counter and IPC/debounce
    /// record for the fresh page, clears the completion latch and
    /// any armed Up-Next, stamps the session start, applies the
    /// seeded rate, arms the prefs apply (stage `1`), and stores
    /// the pending resume position the shell looked up.
    fn finish_embedded_start(
        &mut self,
        audio_seed_pending: bool,
        subtitle_lang: Option<String>,
        rate: f32,
        pending_resume: Option<f64>,
    ) {
        // Audio seed (issue #55): applied lazily on the first poll
        // reporting a positive track count (see the polling handler);
        // unknown counts never apply it.
        self.player_audio_track_seed_pending = audio_seed_pending;
        // Fresh subtitle session state (see the view fields): the
        // auto-chosen track alone must not record a pref at close.
        self.player_subtitle_lang = subtitle_lang;
        self.player_subtitle_explicit = false;
        // Fresh page (fresh-build or `load_url` reuse alike: both
        // funnel through this tail): its gesture counters restart
        // at 0, so re-baseline here and drop any IPC dedup record
        // from the previous page. The first poll then compares
        // against 0 and cannot phantom-fire.
        self.last_esc_seq = 0;
        self.last_fs_seq = 0;
        self.last_spd_seq = 0;
        self.last_nxt_seq = 0;
        self.last_prv_seq = 0;
        self.player_completed = false;
        self.up_next_pending = None;
        // Session start for the `watched_secs` recorded at close
        // (#53): stamped here, in the common tail every embedded
        // session start funnels through, before polling begins.
        self.player_session_started_at = Some(Instant::now());
        self.player_rate = rate;
        self.last_ipc_at = None;
        self.last_back_at = None;
        self.last_fullscreen_at = None;
        self.last_cycle_speed_at = None;
        self.last_episode_nav_at = None;
        // Apply the seeded volume/muted/speed to the fresh page on
        // the first poll (see `handle_polled_player_snapshot`).
        self.player_prefs_apply_stage = 1;
        self.pending_resume_secs = pending_resume;
    }

    /// Toggle subtitles (#84 slice 28): flip the enabled flag, mark
    /// the subtitle pref explicit, and return the new state.
    const fn toggle_subtitles(&mut self, ui: &mut PlayerUiState) -> bool {
        let enabled = !ui.subtitles_enabled;
        ui.subtitles_enabled = enabled;
        self.player_subtitle_explicit = true;
        enabled
    }

    /// Shift the subtitle offset by `delta` (#84 slice 28): clamp via
    /// [`next_subtitle_offset`], mark the pref explicit, and return
    /// the new offset.
    fn adjust_subtitle_offset(&mut self, ui: &mut PlayerUiState, delta: f64) -> f64 {
        let next = next_subtitle_offset(ui.subtitle_offset_secs, delta);
        ui.subtitle_offset_secs = next;
        self.player_subtitle_explicit = true;
        next
    }

    /// Cycle the subtitle size (#84 slice 28): advance via
    /// [`next_subtitle_size`], mark the pref explicit, and return
    /// the new size percent.
    const fn cycle_subtitle_size(&mut self, ui: &mut PlayerUiState) -> u32 {
        let next = next_subtitle_size(ui.subtitle_size_percent);
        ui.subtitle_size_percent = next;
        self.player_subtitle_explicit = true;
        next
    }

    /// Cycle playback speed (#84 slice 28): advance via
    /// [`next_speed`], mirror it into [`Self::player_rate`], and
    /// return the new speed.
    fn cycle_speed(&mut self, ui: &mut PlayerUiState) -> f32 {
        let next = next_speed(ui.speed);
        ui.speed = next;
        self.player_rate = next;
        next
    }

    /// Cycle to the next audio track (#84 slice 28): `None` when
    /// there is nothing to cycle; otherwise record the new active
    /// track, supersede any pending seed, and return its index.
    fn cycle_audio_track(&mut self, ui: &mut PlayerUiState) -> Option<usize> {
        let index = next_audio_track(ui.audio_track_count, ui.audio_active)?;
        ui.audio_active = Some(index);
        self.player_audio_track_seed_pending = false;
        Some(index)
    }

    /// Snapshot this session's recordable facts (#84 slice 30):
    /// `None` without media. Verbatim from `record_facts_inner`:
    /// duration only when the player reported a positive one,
    /// completion only when the ended latch fired (external
    /// sessions never reach the recording hook, so no completion is
    /// ever inferred from process exit), and watched time from the
    /// session start instant (`0` when unavailable).
    fn session_facts(&self, ui: &PlayerUiState, now: Instant) -> Option<SessionFacts> {
        let media = self.player_media.as_ref()?;
        // Explicit subtitle intent this session (toggle/delay/size
        // touches only; an auto-chosen track records nothing).
        let subtitle_pref = super::services::subtitle_service::explicit_subtitle_pref(
            self.player_subtitle_explicit,
            ui.subtitles_enabled,
            self.player_subtitle_lang.as_deref(),
        );
        let position =
            Duration::try_from_secs_f64(ui.position_secs.clamp(0.0, Duration::MAX.as_secs_f64()))
                .map_or(0, |duration| duration.as_secs());
        Some(SessionFacts {
            title: media.title.clone(),
            episode_label: media.episode_label.clone(),
            tmdb_id: media.external_ids.tmdb.clone(),
            genres: media.genres.clone(),
            subtitle_pref,
            position,
            facts: history_service::PlayFacts {
                duration_secs: known_duration_secs(ui.duration_secs),
                completed: self.player_completed.then_some(true),
                watched_secs: watched_secs_since(self.player_session_started_at, now),
            },
        })
    }

    /// Whether this session's facts should be recorded (#84 slice 30):
    /// superseding plays additionally require a session start, via
    /// [`should_record_outgoing_facts`]; closes use
    /// [`close_player_should_record_history`].
    fn is_recordable(&self, ui: &PlayerUiState, superseding: bool) -> bool {
        if superseding {
            should_record_outgoing_facts(
                self.player_session_started_at.is_some(),
                self.served_player.is_some(),
                self.player_webview.is_some(),
                ui.position_secs,
            )
        } else {
            close_player_should_record_history(
                self.served_player.is_some(),
                self.player_webview.is_some(),
                ui.position_secs,
            )
        }
    }

    /// Capture the page Back should return to (#84 slice 30): a
    /// Player page never overwrites the original origin, so
    /// superseding plays keep where playback first started.
    const fn capture_return_page(&mut self, current: Page) {
        if !matches!(current, Page::Player) {
            self.player_return_page = Some(current);
        }
    }

    /// Take the captured return page (#84 slice 30), one-shot.
    const fn take_return_page(&mut self) -> Option<Page> {
        self.player_return_page.take()
    }
}

/// Reduce one seek-bar drag event (#84 slice 28): when seek
/// controls are disabled the drag is dropped; otherwise a
/// `Seek` outcome records the new position and returns it.
fn apply_seek_drag(ui: &mut PlayerUiState, event: SeekDragEvent) -> Option<f64> {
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

/// Settings-form state (issue #84 slice 7: extracted
/// verbatim from VistoraView; GPUI-spawning settings
/// save/storage methods stay on the shell for now).
#[derive(Debug)]
#[allow(
    clippy::struct_field_names,
    reason = "field names extracted verbatim from VistoraView (issue #84 slice 7)"
)]
struct SettingsFormState {
    settings: UserSettings,
    settings_player: Entity<InputState>,
    settings_subtitle: Entity<InputState>,
    settings_library: Entity<InputState>,
    settings_ytdlp: Entity<InputState>,
    settings_tmdb: Entity<InputState>,
    settings_vpn: Entity<InputState>,
    /// Artwork-cache cap (MiB) field (issue #68), saved with the
    /// settings form.
    settings_artwork_cap: Entity<InputState>,
    /// Backup destination/source path field (issue #68), prefilled
    /// beside the state files; blank resolves to the default.
    settings_backup_path: Entity<InputState>,
    /// Pending Storage confirmation (issue #68).
    storage_confirm: Option<pages::settings::StorageConfirm>,
    /// Last storage-operation result line (issue #68).
    storage_message: Option<String>,
}

impl SettingsFormState {
    /// Build the settings to persist from the form field strings
    /// (issue #84 slice 17).
    ///
    /// Moved verbatim from `VistoraView::save_settings`: the string
    /// parameters replace the entity reads (the shell reads and trims
    /// each input, then passes the trimmed text here), every
    /// in-memory field the form does not edit is preserved from
    /// `self.settings`, and the result is `normalized()`. The cap
    /// parameter arrives already trimmed by the shell and is parsed
    /// as-is. Returns the normalized settings together with whether
    /// the cap failed to parse (an unparseable cap keeps the current
    /// value and is reported in the saved-status line, never silent).
    #[allow(
        clippy::too_many_arguments,
        reason = "one parameter per retained settings-form field, mirroring the shell's entity reads (issue #84 slice 17)"
    )]
    fn collect_form(
        &self,
        player: &str,
        subtitle: &str,
        library_raw: &str,
        ytdlp: &str,
        tmdb: &str,
        vpn: &str,
        artwork_cap_raw: &str,
    ) -> (UserSettings, bool) {
        // Issue #68: an unparseable cap keeps the current value and
        // is reported in the saved-status line below (never silent).
        let cap_parsed = artwork_cap_raw.parse::<u32>();
        let cap_invalid = cap_parsed.is_err();
        let settings = UserSettings {
            player: player.to_string(),
            quality_cap: self.settings.quality_cap,
            subtitle_lang: if subtitle.is_empty() {
                None
            } else {
                Some(subtitle.to_string())
            },
            library_dirs: library_raw
                .split(';')
                .map(|dir| dir.trim().to_string())
                .filter(|dir| !dir.is_empty())
                .collect(),
            ytdlp_bin: if ytdlp.is_empty() {
                None
            } else {
                Some(ytdlp.to_string())
            },
            tmdb_api_key: if tmdb.is_empty() {
                None
            } else {
                Some(tmdb.to_string())
            },
            vpn_iface: if vpn.is_empty() {
                None
            } else {
                Some(vpn.to_string())
            },
            playback_mode: self.settings.playback_mode,
            embedded_player: self.settings.embedded_player,
            // Legacy/ignored field (see settings_service): blocking is
            // always on, so saves always write `true`.
            safe_filter: true,
            // Issue #55: toggled on the settings page above (the
            // handler flips this same field); the form save writes it.
            autoplay_next_episode: self.settings.autoplay_next_episode,
            autoplay_countdown_secs: self.settings.autoplay_countdown_secs,
            // No profile switcher UI this slice: preserve the active
            // profile so a form save stays in the profile's own file.
            profile: self.settings.profile.clone(),
            // Playback prefs (issues #36/#55): speed/volume/muted are
            // changed only in the player, audio/subtitle defaults in
            // the player or the settings rows above — preserve the
            // in-memory values so a form save never silently resets
            // any of them (normalized() sanitizes on the way out).
            playback_speed: self.settings.playback_speed,
            player_volume: self.settings.player_volume,
            player_muted: self.settings.player_muted,
            audio_track: self.settings.audio_track,
            subtitle_size: self.settings.subtitle_size,
            subtitle_delay_secs: self.settings.subtitle_delay_secs,
            // Issue #61: preserve the in-memory filter set/presets so
            // a form save never silently resets them (normalized()
            // sanitizes on the way out).
            catalog_filters: self.settings.catalog_filters.clone(),
            filter_presets: self.settings.filter_presets.clone(),
            // Issue #62: preserve the in-memory hashing opt-in (the
            // Duplicates-view toggle persists it immediately; the
            // Settings row flips this same field for the next save).
            hash_duplicates: self.settings.hash_duplicates,
            // Issue #68: the cap is a form field like the others; an
            // unparseable entry keeps the current value (sanitized
            // on the way out) rather than failing the whole save.
            artwork_cache_cap_mib: cap_parsed.map_or(
                self.settings.artwork_cache_cap_mib,
                settings_service::sanitize_artwork_cache_cap_mib,
            ),
        }
        .normalized();
        (settings, cap_invalid)
    }

    /// The `(input, value)` pairs that seed the retained settings
    /// form fields from `self.settings` (issue #84 slice 17).
    ///
    /// Moved verbatim from `VistoraView::seed_settings_inputs`: the
    /// shell applies each pair with `set_value`, in this order.
    fn seed_pairs(&self) -> Vec<(Entity<InputState>, String)> {
        vec![
            (self.settings_player.clone(), self.settings.player.clone()),
            (
                self.settings_subtitle.clone(),
                self.settings.subtitle_lang.clone().unwrap_or_default(),
            ),
            (
                self.settings_library.clone(),
                self.settings.library_dirs.join("; "),
            ),
            (
                self.settings_ytdlp.clone(),
                self.settings.ytdlp_bin.clone().unwrap_or_default(),
            ),
            (
                self.settings_tmdb.clone(),
                self.settings.tmdb_api_key.clone().unwrap_or_default(),
            ),
            (
                self.settings_vpn.clone(),
                self.settings.vpn_iface.clone().unwrap_or_default(),
            ),
            (
                self.settings_artwork_cap.clone(),
                self.settings.artwork_cache_cap_mib.to_string(),
            ),
        ]
    }

    /// Begin a pending storage confirmation and clear any stale
    /// result message (issue #84 slice 25).
    ///
    /// Moved verbatim from the `Begin*` arms of
    /// `VistoraView::handle_storage_action`.
    fn begin_confirm(&mut self, confirm: pages::settings::StorageConfirm) {
        self.storage_confirm = Some(confirm);
        self.storage_message = None;
    }

    /// Cancel any pending storage confirmation, leaving the last
    /// result message untouched (issue #84 slice 25).
    ///
    /// Moved verbatim from the `CancelConfirm` arm of
    /// `VistoraView::handle_storage_action`.
    const fn cancel_confirm(&mut self) {
        self.storage_confirm = None;
    }

    /// Mark a storage operation as running: clear the pending
    /// confirmation and post the working message (issue #84 slice 25).
    ///
    /// Moved verbatim from the head of
    /// `VistoraView::spawn_storage_op`.
    fn begin_storage_op(&mut self) {
        self.storage_confirm = None;
        self.storage_message = Some("Working…".to_string());
    }

    /// Apply a finished storage operation's result to the message
    /// and return whether it succeeded (issue #84 slice 25).
    ///
    /// Moved verbatim from the completion closure of
    /// `VistoraView::spawn_storage_op`: an `Ok` posts its message,
    /// an `Err` posts the failure line.
    fn apply_storage_result(&mut self, result: &super::services::error::Result<String>) -> bool {
        self.storage_message = Some(match result {
            Ok(message) => message.clone(),
            Err(error) => format!("Storage operation failed: {error}"),
        });
        result.is_ok()
    }

    /// Apply a session's volume/muted to settings (#84 slice 30),
    /// sanitizing the volume exactly as the shell's
    /// `persist_player_volume_muted` did.
    const fn apply_volume_muted(&mut self, volume: f32, muted: bool) {
        self.settings.player_volume = settings_service::sanitize_player_volume(volume);
        self.settings.player_muted = muted;
    }

    /// Apply a newly cycled playback speed to settings (#84 slice 30),
    /// sanitizing it exactly as `persist_playback_speed` did.
    const fn apply_playback_speed(&mut self, speed: f32) {
        self.settings.playback_speed = settings_service::sanitize_playback_speed(speed);
    }

    /// Store an explicit subtitle-size choice (#84 slice 30) via
    /// [`store_subtitle_size_pref`].
    const fn apply_subtitle_size_pref(&mut self, size: u32) {
        store_subtitle_size_pref(&mut self.settings, size);
    }

    /// Store an explicit subtitle-delay choice (#84 slice 30) via
    /// [`store_subtitle_delay_pref`].
    fn apply_subtitle_delay_pref(&mut self, delay: f64) {
        store_subtitle_delay_pref(&mut self.settings, delay);
    }

    /// Store an explicit audio-track choice (#84 slice 30) via
    /// [`store_audio_track_pref`].
    const fn apply_audio_track_pref(&mut self, index: usize) {
        store_audio_track_pref(&mut self.settings, index);
    }

    /// Store the active catalog filters (#84 slice 30), normalized
    /// exactly as `persist_catalog_filters` did.
    fn apply_catalog_filters(&mut self, filters: &CatalogFilters) {
        self.settings.catalog_filters = filters.normalized();
    }

    /// Save `filters` as a named preset (#84 slice 30), returning
    /// whether the preset list changed — exactly the
    /// [`upsert_filter_preset`] result the shell's
    /// `persist_filter_preset` gated its quiet save on.
    fn apply_filter_preset(&mut self, name: &str, filters: CatalogFilters) -> bool {
        upsert_filter_preset(&mut self.settings.filter_presets, name, filters)
    }
}

/// Watchlist-cluster state (issue #84 slice 8: extracted
/// verbatim from VistoraView; GPUI-spawning watchlist
/// toggle/reload methods stay on the shell for now).
struct WatchlistState {
    watchlist: Vec<WatchlistItem>,
    /// Bumped at every `watchlist` assignment; the visible-items
    /// cache key — see `visible_watchlist_cache`.
    watchlist_rev: u64,
    /// Watchlist tab filter (issue #80 B7d, B6 A20): session-only
    /// view state like the sidebar collapse; the tab enum lives with
    /// the page (`pages::watchlist::WatchlistTab`).
    watchlist_tab: pages::watchlist::WatchlistTab,
    /// Memoizes `visible_watchlist` per `(watchlist_rev, tab)`
    /// (issue #82): render calls it every Watchlist frame, but the
    /// filtered/sorted vec only changes when the watchlist reloads
    /// or the tab changes.
    visible_watchlist_cache: std::cell::RefCell<Option<VisibleWatchlistCache>>,
    /// Memoizes `enriched_watchlist` per `(watchlist_rev, history_rev,
    /// pool_rev, tab)` (issue #82): render calls it every Watchlist
    /// frame, but the enriched refs only change when one of those
    /// inputs changes.
    enriched_cache: std::cell::RefCell<Option<EnrichedWatchlistCache>>,
}

impl WatchlistState {
    /// Replace the watchlist and bump `watchlist_rev` (issue #84): the
    /// visible-items cache key, so every reload invalidates it.
    fn replace_watchlist(&mut self, items: Vec<WatchlistItem>) {
        self.watchlist = items;
        self.watchlist_rev = self.watchlist_rev.wrapping_add(1);
    }

    /// Visible watchlist items for the current tab (issue #82):
    /// cached by `(watchlist_rev, tab)` so the Watchlist frame does
    /// not re-clone/filter/sort on every render. The computation
    /// itself stays the pure `pages::watchlist::visible_items`.
    ///
    /// Moved verbatim onto `WatchlistState` (issue #84 slice 14);
    /// fields are unqualified here.
    fn visible_watchlist(&self) -> Vec<WatchlistItem> {
        if let Some(hit) = self
            .visible_watchlist_cache
            .borrow()
            .as_ref()
            .filter(|c| c.is_current(self.watchlist_rev, self.watchlist_tab))
        {
            return hit.items.clone();
        }
        let items = pages::watchlist::visible_items(&self.watchlist, self.watchlist_tab);
        *self.visible_watchlist_cache.borrow_mut() = Some(VisibleWatchlistCache {
            watchlist_rev: self.watchlist_rev,
            tab: self.watchlist_tab,
            items: items.clone(),
        });
        items
    }

    /// Enriched watchlist display refs for the current tab (issue
    /// #82): cached by `(watchlist_rev, history_rev, pool_rev, tab)`
    /// so the Watchlist frame does not re-join against the pools on
    /// every render. The computation itself stays the pure
    /// `watchlist_enriched_items`.
    ///
    /// Moved onto `WatchlistState` (issue #84 slice 14): the
    /// history rows/rev and the enrichment pool are passed in by
    /// the shell, which still owns their sources (history load,
    /// `pool_rev` bumps, and `enrichment_refs` pool assembly).
    fn enriched_watchlist(
        &self,
        history: &[HistoryItem],
        history_rev: u64,
        pool_rev: u64,
        pool: &[&MediaRef],
    ) -> Vec<MediaRef> {
        if let Some(hit) = self.enriched_cache.borrow().as_ref().filter(|cache| {
            cache.is_current(
                self.watchlist_rev,
                history_rev,
                pool_rev,
                self.watchlist_tab,
            )
        }) {
            return hit.items.clone();
        }
        let visible = self.visible_watchlist();
        let items = watchlist_enriched_items(&visible, pool, history);
        *self.enriched_cache.borrow_mut() = Some(EnrichedWatchlistCache {
            watchlist_rev: self.watchlist_rev,
            history_rev,
            pool_rev,
            tab: self.watchlist_tab,
            items: items.clone(),
        });
        items
    }
}

/// Collections/ratings-cluster state (issue #84 slice 9: extracted
/// verbatim from VistoraView; GPUI-spawning collection/rating
/// methods stay on the shell for now).
struct CollectionsState {
    /// Manual collections (issue #59) for the active profile, loaded
    /// like the watchlist (name-visible only) and refreshed after
    /// every mutation; empty while PIN-locked or boot-blocked.
    collections: Vec<Collection>,
    /// Bumped at every `collections` assignment after boot
    /// (`reload_collections`, PIN unlock); the summaries-cache key —
    /// see `summaries_cache`.
    collections_rev: u64,
    /// Memoizes `collection_summaries_now` per `(collections_rev,
    /// watchlist_rev, pool_rev, allow_override)` (issue #82): render
    /// calls it several times per frame, but the cards only change
    /// when collections, the watchlist, or a pool changes.
    summaries_cache: std::cell::RefCell<Option<CollectionSummariesCache>>,
    /// Like/dislike ratings (issue #65) for the active profile,
    /// loaded like the watchlist (visible titles only) and refreshed
    /// after every mutation; empty while PIN-locked or boot-blocked,
    /// and never loaded while `pin_gate.is_some()`.
    ratings: Vec<RatingItem>,
    /// Collection id open on the Collection page, when any.
    selected_collection: Option<String>,
    /// Retained new-collection name field (Library create row +
    /// Details create-and-add share this one entity — the pages are
    /// never mounted together).
    collection_new_name_input: Entity<InputState>,
    /// Retained rename field for the Collection page panel.
    collection_rename_input: Entity<InputState>,
    /// Pending rename target (collection id), mirroring Profiles.
    collection_rename_target: Option<String>,
    /// Pending delete-confirmation target (collection id).
    collection_delete_target: Option<String>,
}

impl CollectionsState {
    /// Replace the collections and bump `collections_rev` (issue
    /// #84): the summaries-cache key, so every reload invalidates it.
    fn replace_collections(&mut self, collections: Vec<Collection>) {
        self.collections = collections;
        self.collections_rev = self.collections_rev.wrapping_add(1);
    }

    /// Replace the ratings (issue #84); no revision is keyed on them.
    fn apply_ratings(&mut self, ratings: Vec<RatingItem>) {
        self.ratings = ratings;
    }
}

/// Profiles/PIN-cluster state (issue #84 slice 10: extracted
/// verbatim from VistoraView; GPUI-spawning profile/PIN
/// methods stay on the shell for now).
struct ProfilesState {
    /// Active profile metadata (issue #57) for the topbar chip: display
    /// name/avatar loaded from the profile selected at boot.
    current_profile: Profile,
    /// Listed profiles (default first) and the count of non-conforming
    /// entries in `profiles/`, refreshed after every profile operation.
    profiles: Vec<Profile>,
    profiles_ignored: usize,
    /// Avatar choice applied to the next created profile.
    profile_new_avatar: Avatar,
    /// Retained profile form fields.
    profile_new_slug: Entity<InputState>,
    profile_new_name: Entity<InputState>,
    profile_rename_input: Entity<InputState>,
    profile_delete_input: Entity<InputState>,
    /// Pending rename/delete-confirmation targets (slug).
    profile_rename_target: Option<String>,
    profile_delete_target: Option<String>,
    /// Last profile-operation outcome (validation errors included).
    profile_message: Option<String>,
    /// Issue #51 fail-closed boot: `Some(message)` when the explicit
    /// profile (env or canonical settings) was invalid or its dir
    /// failed symlink containment. While set, no profile state is
    /// loaded or written this boot (history/watchlist/recents/settings
    /// saves are refused); the message is shown via `status`.
    profile_boot_error: Option<String>,
    /// Issue #58 PIN gate: `Some` while the boot-selected profile is
    /// PIN-protected (or its credential block is corrupt) and unverified.
    /// While set, the gate surface replaces the shell and no profile
    /// history/settings/recents/watchlist load and no save runs — the
    /// same fail-closed shape as `profile_boot_error`, with an unlock
    /// path. Cleared only by a correct PIN (see `submit_pin_gate`).
    pin_gate: Option<PinGateState>,
    /// Retained masked PIN field for the boot gate.
    pin_gate_input: Entity<InputState>,
    /// Retained masked PIN-panel fields (Settings → Profiles, #58).
    profile_pin_current: Entity<InputState>,
    profile_pin_new: Entity<InputState>,
    profile_pin_confirm: Entity<InputState>,
    /// Pending PIN-panel target slug.
    profile_pin_target: Option<String>,
}

impl ProfilesState {
    /// Apply a freshly listed profile set (issue #84): replace the
    /// listed profiles and the ignored-entry count.
    fn apply_profile_list(&mut self, list: profile_service::ProfileList) {
        self.profiles = list.profiles;
        self.profiles_ignored = list.ignored_entries;
    }

    /// Advance the avatar choice for the next created profile (issue #84).
    const fn cycle_new_avatar(&mut self) {
        self.profile_new_avatar = self.profile_new_avatar.next();
    }

    /// Begin renaming `slug`, clearing any stale outcome message.
    fn begin_rename(&mut self, slug: String) {
        self.profile_rename_target = Some(slug);
        self.profile_message = None;
    }

    /// Begin deleting `slug`, clearing any stale outcome message.
    fn begin_delete(&mut self, slug: String) {
        self.profile_delete_target = Some(slug);
        self.profile_message = None;
    }

    /// Begin the PIN panel for `slug`, clearing any stale outcome message.
    fn begin_pin(&mut self, slug: String) {
        self.profile_pin_target = Some(slug);
        self.profile_message = None;
    }

    /// Cancel a pending rename, leaving the outcome message untouched.
    fn cancel_rename(&mut self) {
        self.profile_rename_target = None;
    }

    /// Cancel a pending delete, leaving the outcome message untouched.
    fn cancel_delete(&mut self) {
        self.profile_delete_target = None;
    }

    /// Cancel the pending PIN panel, leaving the outcome message untouched.
    fn cancel_pin_target(&mut self) {
        self.profile_pin_target = None;
    }

    /// Complete a rename of `slug`: close the panel and report it.
    fn complete_rename(&mut self, slug: &str) {
        self.profile_rename_target = None;
        self.profile_message = Some(format!("Renamed {slug}"));
    }

    /// Refuse a delete whose typed slug does not match the target.
    fn refuse_delete_mismatch(&mut self, slug: &str) {
        self.profile_message = Some(format!("Type {slug} exactly to delete it"));
    }

    /// Complete a delete of `slug`: close the panel and report it.
    fn complete_delete(&mut self, slug: &str) {
        self.profile_delete_target = None;
        self.profile_message = Some(format!("Deleted profile {slug}"));
    }

    /// Apply a successful PIN-panel operation: refresh the current
    /// profile when the panel targeted it, close the panel, and
    /// report `success` with the profile label.
    fn apply_pin_success(&mut self, profile: &Profile, success: &str) {
        if profile.slug == self.current_profile.slug {
            self.current_profile = profile.clone();
        }
        self.profile_pin_target = None;
        self.profile_message = Some(format!("{success} {}", profile.label()));
    }

    /// Take the pending PIN gate (issue #84): a correct PIN clears it
    /// for the unlock reload; a second take yields `None`.
    const fn take_pin_gate(&mut self) -> Option<PinGateState> {
        self.pin_gate.take()
    }

    /// Fail the boot closed (issue #84): record `message` as the boot
    /// error and return it for the status surface.
    fn fail_boot(&mut self, message: String) -> String {
        self.profile_boot_error = Some(message.clone());
        message
    }
}

/// History-cluster state (issue #84 slice 11: extracted verbatim
/// from VistoraView; GPUI-spawning history load / stats methods stay
/// on the shell for now).
#[allow(
    clippy::struct_field_names,
    reason = "field names extracted verbatim from VistoraView (issue #84 slice 11)"
)]
struct HistoryState {
    history: Vec<HistoryItem>,
    /// Bumped at every `history` assignment (the `load_history`
    /// completion); the stats-cache key — see `stats_cache`.
    history_rev: u64,
    /// Memoizes `stats_now` per `(history_rev, month)`: render calls
    /// it several times per frame (issue #82), but the snapshot only
    /// changes when history reloads or the UTC month rolls over.
    stats_cache: std::cell::RefCell<Option<StatsCache>>,
    history_state: LoadState,
}

impl HistoryState {
    /// Apply a loaded history (issue #84): replace the rows, bump
    /// `history_rev` (the stats-cache key), and mark the load ready.
    /// The shell recomputes the selected title's resume positions
    /// from the new rows after applying, before notifying.
    fn apply_loaded_history(&mut self, items: Vec<HistoryItem>) {
        self.history = items;
        self.history_rev = self.history_rev.wrapping_add(1);
        self.history_state = LoadState::Ready;
    }

    /// Stats snapshot computed on render (issue #66, B7d reuse): the
    /// Statistics page's pattern shared by Explore's popular panel
    /// and the History/Library stat cards. Profile invariant: see
    /// `stats_service::compute` — `self.history` only ever holds the
    /// active profile's rows.
    ///
    /// Cached by `(history_rev, month)` (issue #82): recomputed only
    /// when history reloads or the UTC month rolls over. A cache hit
    /// returns the snapshot as of its compute-time `now_secs` — in
    /// particular `compute`'s future-dated gating (`played_at <=
    /// now_secs`) is frozen at compute time, so a future-dated row
    /// that becomes past within the same month stays excluded until
    /// the next history reload or month rollover. Month (not day) is
    /// the key because every bucket label derives from the month;
    /// the only intra-month `now`-dependence is that gating.
    fn stats_now(&self) -> stats_service::StatsSnapshot {
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_secs());
        let month_key = stats_service::month_key(now_secs);
        if let Some(hit) = self
            .stats_cache
            .borrow()
            .as_ref()
            .filter(|cache| cache.is_current(self.history_rev, month_key))
        {
            return hit.snapshot.clone();
        }
        let snapshot = stats_service::compute(&self.history, now_secs);
        *self.stats_cache.borrow_mut() = Some(StatsCache {
            history_rev: self.history_rev,
            month_key,
            snapshot: snapshot.clone(),
        });
        snapshot
    }
}

/// Palette-shell state (issue #84 slice 11: extracted verbatim
/// from VistoraView; GPUI-spawning palette focus/open/close and
/// command-execution methods stay on the shell for now).
#[derive(Debug)]
struct PaletteShellState {
    /// Command-palette filter field (issue #54); retained like
    /// `search_ctl.input`, focused only while the palette is open.
    palette_input: Entity<InputState>,
    /// Palette open/close/query/selection reducer (pure state in
    /// `services::command_palette`); the shell owns focus around it.
    palette: PaletteState,
    /// Command list built from current shell state at palette open
    /// (recent plays snapshot the history loaded by then).
    palette_commands: Vec<PaletteCommand>,
    /// Recently run command ids, most recent first (bounded in
    /// `palette_service`); loaded once at construction like recents.
    recent_commands: Vec<String>,
    /// Focus handle captured when the palette opened, restored on close
    /// (Esc) or on commands that stay on the current page.
    palette_prior_focus: Option<FocusHandle>,
}

impl PaletteShellState {
    /// Visible palette command ids for `query` against the built list and
    /// the recent-commands order (pure scoring lives in the service).
    fn visible_ids(&self, query: &str) -> Vec<String> {
        palette_service::filter_commands(&self.palette_commands, query, &self.recent_commands)
            .iter()
            .map(|command| command.id.clone())
            .collect()
    }

    /// Rebuild the command list from the shell's current history.
    fn rebuild_commands(&mut self, history: &[HistoryItem]) {
        self.palette_commands = palette_service::build_commands(history);
    }

    /// Record a run command id in the bounded recents; returns whether
    /// the list changed (an id already at the front changes nothing).
    fn record_recent(&mut self, id: &str) -> bool {
        palette_service::record_recent(&mut self.recent_commands, id)
    }

    /// Replace the recent command ids (issue #84): the shell installs
    /// the persisted list on PIN unlock.
    fn set_recent_commands(&mut self, commands: Vec<String>) {
        self.recent_commands = commands;
    }

    /// Take the command `id` for running: when the palette is open and
    /// the id is known, close the palette and hand back the command
    /// with the captured prior focus. An unknown id (or a closed
    /// palette) returns `None` and leaves both the palette and the
    /// prior focus untouched (issue #84).
    fn take_command_for_run(&mut self, id: &str) -> Option<(PaletteCommand, Option<FocusHandle>)> {
        if !self.palette.is_open() {
            return None;
        }
        let command = self
            .palette_commands
            .iter()
            .find(|candidate| candidate.id == id)?
            .clone();
        let prior = self.palette_prior_focus.take();
        self.palette.close();
        Some((command, prior))
    }
}

/// Details-cluster state (issue #84 slice 11: extracted verbatim
/// from VistoraView; GPUI-spawning details/episodes fetch methods
/// stay on the shell for now).
struct DetailsState {
    selected: Option<MediaRef>,
    /// Resume positions for the selected title, keyed as in
    /// `history_service::resume_positions_from_items`: precomputed in
    /// `open_details`, refreshed when a history load completes, and
    /// read-only during rendering (issue #82) — rendering must not
    /// load history from disk.
    selected_resume_positions: std::collections::HashMap<String, u64>,
    local_copy: Option<String>,
    episodes_state: EpisodesState,
    diagnostics: Option<Diagnostics>,
}

/// Outcome of [`DetailsState::loaded_neighbour`] (issue #84).
#[derive(Debug, PartialEq)]
enum LoadedNeighbour {
    /// No loaded list matches this media (resolve in background).
    NotLoaded,
    /// A matching list is loaded but has no episode on that side.
    NoNeighbour,
    /// The verified neighbouring episode ref.
    Neighbour(Box<MediaRef>),
}

impl DetailsState {
    /// Open `media` on the details page (issue #84): install it as
    /// the selection with its precomputed resume positions, clear any
    /// stale local copy, and start the episodes load only for a
    /// series. Page navigation and notification stay on the shell.
    fn open(&mut self, media: &MediaRef, resume_positions: std::collections::HashMap<String, u64>) {
        self.selected = Some(media.clone());
        self.selected_resume_positions = resume_positions;
        self.local_copy = None;
        self.episodes_state = if media.kind_label == "series" {
            EpisodesState::Loading
        } else {
            EpisodesState::Idle
        };
    }

    /// Merge TMDB enrichment into the selection when it still has
    /// id `selected_id` (issue #84): only non-empty overview/cast/
    /// genres and present rating/poster/backdrop replace the stored
    /// fields. Returns whether the merge applied; the caller
    /// notifies on `true`.
    fn apply_enrichment(&mut self, selected_id: &str, enriched: MediaRef) -> bool {
        let Some(selected) = self.selected.as_mut() else {
            return false;
        };
        if selected.id != selected_id {
            return false;
        }
        if !enriched.overview.is_empty() {
            selected.overview = enriched.overview;
        }
        if !enriched.cast.is_empty() {
            selected.cast = enriched.cast;
        }
        if !enriched.genres.is_empty() {
            selected.genres = enriched.genres;
        }
        if enriched.rating.is_some() {
            selected.rating = enriched.rating;
        }
        if enriched.poster_path.is_some() {
            selected.poster_path = enriched.poster_path;
        }
        if enriched.backdrop_path.is_some() {
            selected.backdrop_path = enriched.backdrop_path;
        }
        true
    }

    /// Apply a finished episodes load for the selected title
    /// (issue #84): fill a missing poster from `poster`, then store
    /// the loaded list or the failure message. Returns whether the
    /// title still matches the selection; a mismatch leaves the
    /// state untouched.
    fn apply_episodes_result(
        &mut self,
        title: &str,
        result: Result<SeriesEpisodes, super::services::error::ServiceError>,
        poster: Option<std::path::PathBuf>,
    ) -> bool {
        if self
            .selected
            .as_ref()
            .is_some_and(|selected| selected.title == title)
        {
            if poster.is_some() {
                if let Some(selected) = self.selected.as_mut() {
                    if selected.poster_path.is_none() {
                        selected.poster_path = poster;
                    }
                }
            }
            self.episodes_state = match result {
                Ok(series) => EpisodesState::Ready(series),
                Err(error) => EpisodesState::Failed(error.to_string()),
            };
            true
        } else {
            false
        }
    }

    /// The verified neighbour of `media` in the already-loaded
    /// episode list (#84 slice 29): the next (`next == true`) or
    /// previous listed episode via `episode_service`, wrapped in
    /// [`autoplay_episode_media_ref`]. `NotLoaded` when `media`
    /// has no verifiable coordinates or no loaded list matches this
    /// series (the caller falls back to resolving in the
    /// background); `NoNeighbour` when a matching list is loaded but
    /// has no episode on that side (the caller states it directly
    /// instead of resolving again).
    fn loaded_neighbour(&self, media: &MediaRef, next: bool) -> LoadedNeighbour {
        let Some(coords) = autoplay_episode_coords(media) else {
            return LoadedNeighbour::NotLoaded;
        };
        let Some(series) = loaded_series_for(&self.episodes_state, self.selected.as_ref(), media)
        else {
            return LoadedNeighbour::NotLoaded;
        };
        let target = if next {
            episode_service::next_after_episode(series, coords.0, coords.1)
        } else {
            episode_service::prev_before_episode(series, coords.0, coords.1)
        };
        match target {
            Some((season, episode)) => LoadedNeighbour::Neighbour(Box::new(
                autoplay_episode_media_ref(media, season, episode),
            )),
            None => LoadedNeighbour::NoNeighbour,
        }
    }

    /// Store the local-library lookup result when it still belongs
    /// to the selected title (issue #84). Returns whether it applied.
    fn apply_local_copy(&mut self, title: &str, found: Option<String>) -> bool {
        if self
            .selected
            .as_ref()
            .is_some_and(|selected| selected.title == title)
        {
            self.local_copy = found;
            true
        } else {
            false
        }
    }
}

/// Trending-catalog state (issue #84 slice 11: extracted verbatim
/// from VistoraView; GPUI-spawning trending load methods stay on
/// the shell for now).
#[derive(Debug)]
#[allow(
    clippy::struct_field_names,
    reason = "field names extracted verbatim from VistoraView (issue #84 slice 11)"
)]
struct TrendingState {
    trending_movies: Vec<MediaRef>,
    trending_tv: Vec<MediaRef>,
    popular_movies: Vec<MediaRef>,
    popular_tv: Vec<MediaRef>,
    /// Catalog-row load lifecycle (#56): `Loading` from view creation
    /// until the TMDB fetch (or its API-key early return) completes, so
    /// Home can show honest skeleton rows instead of silently empty
    /// sections.
    trending_state: LoadState,
}

impl TrendingState {
    /// Apply a finished trending load (issue #84): assign the four
    /// catalog rows in load order and mark the load ready. The shell
    /// bumps the pool revision after applying (issue #82), so the
    /// summaries/enriched caches recompute.
    fn apply_trending(
        &mut self,
        movies: Vec<MediaRef>,
        tv: Vec<MediaRef>,
        popular_movies: Vec<MediaRef>,
        popular_tv: Vec<MediaRef>,
    ) {
        self.trending_movies = movies;
        self.trending_tv = tv;
        self.popular_movies = popular_movies;
        self.popular_tv = popular_tv;
        self.trending_state = LoadState::Ready;
    }
}

/// Memoized [`stats_service::StatsSnapshot`] for `stats_now`
/// (issue #82): current only for the `history_rev` and UTC month it
/// was computed in.
struct StatsCache {
    history_rev: u64,
    month_key: (i64, u32),
    snapshot: stats_service::StatsSnapshot,
}

impl StatsCache {
    fn is_current(&self, history_rev: u64, month_key: (i64, u32)) -> bool {
        self.history_rev == history_rev && self.month_key == month_key
    }
}

/// Memoized visible watchlist items for `visible_watchlist`
/// (issue #82): current only for the `watchlist_rev` and tab it was
/// computed in.
struct VisibleWatchlistCache {
    watchlist_rev: u64,
    tab: pages::watchlist::WatchlistTab,
    items: Vec<WatchlistItem>,
}

impl VisibleWatchlistCache {
    fn is_current(&self, watchlist_rev: u64, tab: pages::watchlist::WatchlistTab) -> bool {
        self.watchlist_rev == watchlist_rev && self.tab == tab
    }
}

/// Memoized collection summaries for `collection_summaries_now`
/// (issue #82): current only for the `collections_rev`,
/// `watchlist_rev`, `pool_rev`, and admin override it was computed in.
struct CollectionSummariesCache {
    collections_rev: u64,
    watchlist_rev: u64,
    pool_rev: u64,
    allow_override: bool,
    summaries: Vec<CollectionSummary>,
}

impl CollectionSummariesCache {
    const fn is_current(
        &self,
        collections_rev: u64,
        watchlist_rev: u64,
        pool_rev: u64,
        allow_override: bool,
    ) -> bool {
        self.collections_rev == collections_rev
            && self.watchlist_rev == watchlist_rev
            && self.pool_rev == pool_rev
            && self.allow_override == allow_override
    }
}

/// Memoized enriched watchlist items for `enriched_watchlist`
/// (issue #82): current only for the `watchlist_rev`, `history_rev`,
/// `pool_rev`, and tab it was computed in.
struct EnrichedWatchlistCache {
    watchlist_rev: u64,
    history_rev: u64,
    pool_rev: u64,
    tab: pages::watchlist::WatchlistTab,
    items: Vec<MediaRef>,
}

impl EnrichedWatchlistCache {
    fn is_current(
        &self,
        watchlist_rev: u64,
        history_rev: u64,
        pool_rev: u64,
        tab: pages::watchlist::WatchlistTab,
    ) -> bool {
        self.watchlist_rev == watchlist_rev
            && self.history_rev == history_rev
            && self.pool_rev == pool_rev
            && self.tab == tab
    }
}

impl VistoraView {
    /// Bump the pool revision (issue #82): call at every pool
    /// mutation so the summaries/enriched caches recompute.
    const fn bump_pool_rev(&mut self) {
        self.pool_rev = self.pool_rev.wrapping_add(1);
    }

    /// Set an informational status-line message (theme primary).
    fn set_status(&mut self, text: impl Into<String>) {
        self.status = Some(StatusMessage::info(text));
    }

    /// Set an error status-line message (theme danger).
    fn set_status_error(&mut self, text: impl Into<String>) {
        self.status = Some(StatusMessage::error(text));
    }

    /// Explore search-within field and its subscription: every edit
    /// mirrors the text into `catalog_filters.query` (the pure service
    /// trims/matches it in `apply`).
    fn new_explore_query(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search within your library…"));
        let subscription = cx.subscribe_in(&input, window, |this, state, event, _window, cx| {
            if matches!(event, InputEvent::Change | InputEvent::PressEnter { .. }) {
                this.explore_ctl.catalog_filters.query = state.read(cx).value().to_string();
                cx.notify();
            }
        });
        (input, subscription)
    }

    /// Retained Settings form fields, seeded from the loaded settings.
    fn new_settings_inputs(
        window: &mut Window,
        cx: &mut Context<Self>,
        settings: &UserSettings,
    ) -> SettingsInputs {
        let player =
            cx.new(|cx| InputState::new(window, cx).default_value(settings.player.clone()));
        let subtitle = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(settings.subtitle_lang.clone().unwrap_or_default())
        });
        let library = cx
            .new(|cx| InputState::new(window, cx).default_value(settings.library_dirs.join("; ")));
        let ytdlp = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(settings.ytdlp_bin.clone().unwrap_or_default())
        });
        let tmdb_key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .default_value(settings.tmdb_api_key.clone().unwrap_or_default())
        });
        let vpn = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(settings.vpn_iface.clone().unwrap_or_default())
        });
        let artwork_cap = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.artwork_cache_cap_mib.to_string())
        });
        let backup_path = cx.new(|cx| {
            InputState::new(window, cx).default_value(
                storage_service::default_backup_path(&crate::backup::default_state_dir())
                    .display()
                    .to_string(),
            )
        });
        SettingsInputs {
            player,
            subtitle,
            library,
            ytdlp,
            tmdb_key,
            vpn,
            artwork_cap,
            backup_path,
        }
    }

    /// Retained Profiles form fields (issue #57).
    fn new_profile_inputs(window: &mut Window, cx: &mut Context<Self>) -> ProfileInputs {
        let new_slug =
            cx.new(|cx| InputState::new(window, cx).placeholder("New profile slug (e.g. alice)"));
        let new_name =
            cx.new(|cx| InputState::new(window, cx).placeholder("Display name (optional)"));
        let rename = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Display name (blank shows the slug)")
        });
        let delete =
            cx.new(|cx| InputState::new(window, cx).placeholder("Type the slug to confirm"));
        let pin_current = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("Current PIN")
        });
        let pin_new = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("New PIN")
        });
        let pin_confirm = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("Confirm new PIN")
        });
        ProfileInputs {
            new_slug,
            new_name,
            rename,
            delete,
            pin_current,
            pin_new,
            pin_confirm,
        }
    }

    /// Build the shell and kick off the initial background loads.
    #[allow(clippy::too_many_lines)]
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search titles, paste a URL or magnet, or name a local file…")
        });
        let focus = cx.focus_handle().tab_stop(true);
        let subscription =
            cx.subscribe_in(
                &search,
                window,
                |this, state, event, _window, cx| match event {
                    InputEvent::PressEnter { .. } => {
                        let query = state.read(cx).value().to_string();
                        this.submit_search(&query, true, cx);
                    }
                    InputEvent::Change => {
                        let query = state.read(cx).value().to_string();
                        this.on_search_text_changed(&query, cx);
                    }
                    _ => {}
                },
            );
        // Command-palette filter field (issue #54): same retained-input
        // pattern as the topbar search. Typing only re-filters (Change);
        // Enter arrives as PressEnter and runs the selected command.
        // Up/Down/Escape are handled by the root key-down listener.
        let palette_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Type a command…  ↑↓ to move, Enter to run, Esc to close")
        });
        let palette_subscription = cx.subscribe_in(
            &palette_input,
            window,
            |this, state, event, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    this.run_selected_palette_command(window, cx);
                }
                InputEvent::Change => {
                    let query = state.read(cx).value().to_string();
                    this.on_palette_query_changed(&query, cx);
                }
                _ => {}
            },
        );
        let (explore_query, explore_query_subscription) = Self::new_explore_query(window, cx);
        // Preset-name field (issue #61): Enter saves the current
        // Explore/Library filter set under the typed name.
        let filter_preset_name =
            cx.new(|cx| InputState::new(window, cx).placeholder("Preset name"));
        let filter_preset_subscription = cx.subscribe_in(
            &filter_preset_name,
            window,
            |this, _state, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit_filter_preset_name(window, cx);
                }
            },
        );
        // Boot PIN-gate field (issue #58): masked, Enter submits. Only
        // rendered while `pin_gate` is set; created unconditionally like
        // every other retained input.
        let pin_gate_input =
            cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("PIN"));
        let pin_gate_subscription = cx.subscribe_in(
            &pin_gate_input,
            window,
            |this, _state, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit_pin_gate(window, cx);
                }
            },
        );

        // Profile boot (issue #32 core slice; issue #51 fail-closed):
        // `$PLAYR_PROFILE` wins, else the canonical settings file's
        // `profile` field selects a named profile (see
        // `settings_service::load_for_boot`). Mirror a
        // settings-selected slug into the env var *before* any other
        // state loads below (recents/watchlist here, history/settings
        // on background threads), so every `*_path()` resolution —
        // including services this slice does not own — agrees on the
        // active profile's `profiles/<slug>/` directory. An explicitly
        // invalid profile (env or canonical settings) or a symlinked
        // `profiles/<slug>` fails closed: `profile_boot_error` carries
        // the message (surfaced via `status`), no profile state is
        // loaded, and every profile save path in this shell refuses
        // for the rest of the boot — history is never silently
        // recorded into the default profile. The legitimate
        // profile-less default (nothing explicit set) boots normally.
        let (settings, profile_boot_error) = match settings_service::load_for_boot() {
            Ok(settings) => {
                let env_blank = std::env::var_os(crate::history::PROFILE_ENV)
                    .is_none_or(|value| value.to_string_lossy().trim().is_empty());
                if env_blank && !settings.profile.is_empty() {
                    std::env::set_var(crate::history::PROFILE_ENV, &settings.profile);
                }
                (settings, None)
            }
            Err(error) => (UserSettings::default(), Some(error.to_string())),
        };
        // Issue #58 PIN gate, layered on the #51 fail-closed boot above:
        // when the boot-selected profile requires a PIN (protected, or a
        // corrupt credential block — both fail closed), the gate replaces
        // the shell and *nothing* of that profile loads into the view:
        // the settings just loaded are discarded for a blank default
        // carrying only the slug (the real settings reload on unlock in
        // `finish_pin_unlock`), recents/watchlist stay empty, and the
        // history/library/diagnostics/trending loads below are deferred
        // until a correct PIN. A boot error (#51) takes precedence and
        // never shows a gate. Switching to a protected profile persists
        // the selection and restarts, so it lands here too.
        let boot_profile = profile_service::load(&settings.profile)
            .unwrap_or_else(|_| Profile::new(&settings.profile));
        let pin_gate = if profile_boot_error.is_none() && boot_profile.pin_status.requires_unlock()
        {
            let corrupt = boot_profile.pin_status == PinStatus::Corrupt;
            Some(PinGateState {
                slug: settings.profile.clone(),
                label: boot_profile.label().to_string(),
                corrupt,
                throttle: PinThrottle::new(),
                verifying: false,
                message: corrupt
                    .then(|| "This profile's PIN data is damaged and it stays locked.".to_string()),
            })
        } else {
            None
        };
        let pin_locked = pin_gate.is_some();
        let settings = if pin_locked {
            UserSettings {
                profile: settings.profile.clone(),
                ..UserSettings::default()
            }
        } else {
            settings
        };
        let initial_recents = if profile_boot_error.is_some() || pin_locked {
            Vec::new()
        } else {
            search_recents::list()
        };
        let initial_recent_commands = if profile_boot_error.is_some() || pin_locked {
            Vec::new()
        } else {
            palette_service::list()
        };
        let initial_watchlist = if profile_boot_error.is_some() || pin_locked {
            Vec::new()
        } else {
            visibility_service::visible_watchlist_items(
                watchlist_service::list(),
                crate::moderation::admin_override(),
            )
        };
        // Issue #59: collections follow the watchlist's boot rules —
        // nothing loads while boot-blocked or PIN-locked; the real
        // load happens in `finish_pin_unlock` (issue #58).
        let initial_collections = if profile_boot_error.is_some() || pin_locked {
            Vec::new()
        } else {
            visibility_service::visible_collections(
                collections_service::list(),
                crate::moderation::admin_override(),
            )
        };
        // Issue #65: ratings follow the watchlist's boot rules —
        // nothing loads while boot-blocked or PIN-locked (never while
        // pin_gate.is_some()); the real load happens in
        // `finish_pin_unlock` (issue #58).
        let initial_ratings = if profile_boot_error.is_some() || pin_locked {
            Vec::new()
        } else {
            visibility_service::visible_rating_items(
                ratings_service::list(),
                crate::moderation::admin_override(),
            )
        };
        let collection_new_name =
            cx.new(|cx| InputState::new(window, cx).placeholder("New collection name"));
        let collection_rename =
            cx.new(|cx| InputState::new(window, cx).placeholder("Collection name"));
        let settings_inputs = Self::new_settings_inputs(window, cx, &settings);
        // Profiles (issue #57): the active profile's metadata feeds the
        // topbar chip; the list feeds Settings → Profiles. A boot error
        // still lists profiles so a bad selection can be deleted/switched
        // away from, but the chip falls back to the default entry.
        let current_profile = profile_service::load(&settings.profile)
            .unwrap_or_else(|_| Profile::new(&settings.profile));
        let profile_list = profile_service::list();
        let profile_inputs = Self::new_profile_inputs(window, cx);

        let mut view = Self {
            page: Page::Home,
            collapsed: false,
            focus,
            _subscriptions: vec![
                subscription,
                explore_query_subscription,
                filter_preset_subscription,
                palette_subscription,
                pin_gate_subscription,
            ],
            tasks: Vec::new(),
            history_ctl: HistoryState {
                history: Vec::new(),
                history_rev: 0,
                stats_cache: std::cell::RefCell::new(None),
                history_state: if profile_boot_error.is_some() || pin_locked {
                    LoadState::Ready
                } else {
                    LoadState::Loading
                },
            },
            library_ctl: LibraryState {
                library: Vec::new(),
                library_dirs: Vec::new(),
                library_state: if pin_locked {
                    LoadState::Ready
                } else {
                    LoadState::Loading
                },
                library_generation: 0,
                library_scan_report: library_service::ScanReport::default(),
                library_scan_progress: library_service::ScanProgress::default(),
                library_scan_cancel: None,
                library_sizes: BTreeMap::new(),
                duplicate_view: false,
                duplicate_hashes: library_service::HashCache::new(),
                duplicate_hash_running: false,
                duplicate_hash_progress: library_service::HashProgress::default(),
                duplicate_hash_generation: 0,
                duplicate_hash_cancel: None,
                duplicate_hash_message: None,
                duplicate_hash_playback_blocked: std::sync::Arc::new(AtomicBool::new(false)),
            },
            pool_rev: 0,
            search_ctl: ShellSearchState {
                input: search,
                state: SearchState::Idle,
                results: Vec::new(),
                revision: 0,
                recent: initial_recents,
            },
            palette_ctl: PaletteShellState {
                palette_input,
                palette: PaletteState::new(),
                palette_commands: Vec::new(),
                recent_commands: initial_recent_commands,
                palette_prior_focus: None,
            },
            notifications_open: false,
            page_scroll: gpui_kit::ScrollHandle::new(),
            details_ctl: DetailsState {
                selected: None,
                selected_resume_positions: std::collections::HashMap::new(),
                local_copy: None,
                episodes_state: EpisodesState::Idle,
                diagnostics: None,
            },
            trending_ctl: TrendingState {
                trending_movies: Vec::new(),
                trending_state: if pin_locked {
                    LoadState::Ready
                } else {
                    LoadState::Loading
                },
                trending_tv: Vec::new(),
                popular_movies: Vec::new(),
                popular_tv: Vec::new(),
            },
            // Issue #61: restored from the loaded settings (already
            // blanked to defaults while PIN-locked or boot-blocked
            // above, so no filter state loads behind the gate).
            explore_ctl: ExploreState {
                explore_query,
                filter_preset_name,
                catalog_filters: settings.catalog_filters.clone(),
                explore_source: ExploreSource::Library,
                explore_filters_visible: true,
                explore_catalog: PagedCatalog::new(),
                explore_remote_state: LoadState::Ready,
                explore_loading_more: false,
                explore_load_error: None,
                explore_generation: 0,
                search_filters: CatalogFilters::default(),
            },
            settings_ctl: SettingsFormState {
                settings,
                settings_player: settings_inputs.player,
                settings_subtitle: settings_inputs.subtitle,
                settings_library: settings_inputs.library,
                settings_ytdlp: settings_inputs.ytdlp,
                settings_tmdb: settings_inputs.tmdb_key,
                settings_vpn: settings_inputs.vpn,
                settings_artwork_cap: settings_inputs.artwork_cap,
                settings_backup_path: settings_inputs.backup_path,
                storage_confirm: None,
                storage_message: None,
            },
            player_state: PlayerUiState::default(),
            player_ctl: PlayerShellState {
                player_completed: false,
                player_session_started_at: None,
                autoplay_consumed_generation: None,
                up_next_pending: None,
                player_rate: 1.0,
                player_prefs_apply_stage: 0,
                player_audio_track_seed_pending: false,
                player_return_page: None,
                external_launch_in_progress: false,
                pending_fallback_position: None,
                pending_resume_secs: None,
                player_media: None,
                player_webview: None,
                player_polling: false,
                player_ipc_rx: None,
                last_esc_seq: 0,
                last_fs_seq: 0,
                last_spd_seq: 0,
                last_nxt_seq: 0,
                last_prv_seq: 0,
                last_ipc_at: None,
                last_back_at: None,
                last_fullscreen_at: None,
                last_cycle_speed_at: None,
                last_episode_nav_at: None,
                player_fullscreen: false,
                fullscreen_set_at: None,
                chrome_phase: ChromePhase::Visible,
                last_pointer_activity: Instant::now(),
                last_page_key: String::new(),
                last_mouse_pos: None,
                served_player: None,
                served_live_stats: None,
                webview_build_outcome: diagnostics_service::WebViewBuildOutcome::NotAttempted,
                remuxed_player_path: None,
                tracked_player_html_path: None,
                player_subtitle_lang: None,
                player_subtitle_explicit: false,
                serve_generation: 0,
            },
            watchlist_ctl: WatchlistState {
                watchlist: initial_watchlist,
                watchlist_rev: 0,
                watchlist_tab: pages::watchlist::WatchlistTab::All,
                visible_watchlist_cache: std::cell::RefCell::new(None),
                enriched_cache: std::cell::RefCell::new(None),
            },
            collections_ctl: CollectionsState {
                collections: initial_collections,
                collections_rev: 0,
                summaries_cache: std::cell::RefCell::new(None),
                ratings: initial_ratings,
                selected_collection: None,
                collection_new_name_input: collection_new_name,
                collection_rename_input: collection_rename,
                collection_rename_target: None,
                collection_delete_target: None,
            },
            status: profile_boot_error.clone().map(StatusMessage::error),
            profiles_ctl: ProfilesState {
                current_profile,
                profiles: profile_list.profiles,
                profiles_ignored: profile_list.ignored_entries,
                profile_new_avatar: Avatar::default(),
                profile_new_slug: profile_inputs.new_slug,
                profile_new_name: profile_inputs.new_name,
                profile_rename_input: profile_inputs.rename,
                profile_delete_input: profile_inputs.delete,
                profile_rename_target: None,
                profile_delete_target: None,
                profile_message: None,
                profile_boot_error,
                pin_gate,
                pin_gate_input,
                profile_pin_current: profile_inputs.pin_current,
                profile_pin_new: profile_inputs.pin_new,
                profile_pin_confirm: profile_inputs.pin_confirm,
                profile_pin_target: None,
            },
        };
        // Issue #61: seed the search-within field from the restored
        // filter set's query (`set_value` emits no `Change`, so the
        // subscription does not echo it back).
        let boot_query = view.explore_ctl.catalog_filters.query.clone();
        if !boot_query.is_empty() {
            let explore_query = view.explore_ctl.explore_query.clone();
            explore_query.update(cx, |state, cx| {
                state.set_value(boot_query, window, cx);
            });
        }
        if view.profiles_ctl.profile_boot_error.is_none() && view.profiles_ctl.pin_gate.is_none() {
            view.load_history(cx);
        }
        // Issue #58: while PIN-locked, every load stays deferred until
        // `finish_pin_unlock` runs them after a correct PIN. (The
        // boot-error path keeps its existing library/diagnostics/
        // trending loads in the branch below — unchanged by this gate.)
        if view.profiles_ctl.pin_gate.is_none() {
            view.load_library(cx);
            view.load_diagnostics(cx);
            view.load_trending(cx);
        } else {
            let handle =
                gpui_kit::Focusable::focus_handle(view.profiles_ctl.pin_gate_input.read(cx), cx);
            handle.focus(window, cx);
        }
        // Issue #68 startup orphan sweep: background and
        // unconditional — PIN/boot gates do not apply because it
        // touches only machine temp space under our own known temp
        // names, never profile data (see `storage_service`).
        let sweep_task = cx.spawn(async move |_this, cx| {
            let report = cx
                .background_spawn(async { storage_service::sweep_expired_temps() })
                .await;
            if report.removed_entries > 0 || report.refused_roots > 0 {
                tracing::info!(
                    removed = report.removed_entries,
                    refused = report.refused_roots,
                    "storage: startup expired-temp sweep"
                );
            }
        });
        view.tasks.push(sweep_task);
        view
    }

    fn load_trending(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_gate.is_some() {
            return; // issue #58: locked profiles load nothing
        }
        let allow_override = crate::moderation::admin_override();
        let task = cx.spawn(async move |this, cx| {
            let (movies, tv, popular_movies, popular_tv) = cx
                .background_spawn(async move {
                    if !metadata_service::has_api_key() {
                        return (Vec::new(), Vec::new(), Vec::new(), Vec::new());
                    }
                    let convert = |titles: Vec<metadata_service::TmdbTitle>| {
                        titles
                            .into_iter()
                            .filter(|title| {
                                visibility_service::tmdb_title_is_visible(title, allow_override)
                            })
                            .take(12)
                            .map(|title| {
                                let poster =
                                    title.poster_url.as_deref().and_then(artwork_service::fetch);
                                MediaRef::from_tmdb(&title, poster, None)
                            })
                            .collect::<Vec<_>>()
                    };
                    (
                        convert(metadata_service::trending("movie")),
                        convert(metadata_service::trending("tv")),
                        convert(metadata_service::popular("movie")),
                        convert(metadata_service::popular("tv")),
                    )
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.trending_ctl
                    .apply_trending(movies, tv, popular_movies, popular_tv);
                view.bump_pool_rev();
                cx.notify();
            });
        });
        self.tasks.push(task);
    }

    /// Switch the Explore source tab (issue #37). Remote sources start
    /// a fresh page-1 fetch for the current kind filter; Library just
    /// renders the local vec again (accumulated remote pages are kept
    /// only until the next remote fetch resets them).
    fn select_explore_source(&mut self, source: ExploreSource, cx: &mut Context<Self>) {
        self.explore_ctl.switch_source(source);
        if source.is_remote() {
            self.start_explore_fetch(1, false, cx);
        }
        cx.notify();
    }

    /// "Load more" for the remote Explore sources: fetch the next
    /// TMDB page (`next_page`, or page 1 as the retry when nothing
    /// loaded yet). No-op while a fetch runs, off-remote, without a
    /// TMDB key, or at the last page without a prior error to retry.
    fn load_more_explore(&mut self, cx: &mut Context<Self>) {
        if !self.explore_ctl.can_load_more() || !metadata_service::has_api_key() {
            return;
        }
        if self.explore_ctl.explore_catalog.is_empty() {
            self.start_explore_fetch(1, false, cx);
            return;
        }
        if !self.explore_ctl.explore_catalog.has_next()
            && self.explore_ctl.explore_load_error.is_none()
        {
            return;
        }
        let page = self.explore_ctl.next_page();
        self.start_explore_fetch(page, true, cx);
    }

    /// Start one remote Explore fetch for `page` of the current source
    /// and kind filter. `load_more` keeps the accumulated items on
    /// screen (and on failure); a first-page fetch resets them.
    /// Blocking TMDB work (one request per mapped media type, posters
    /// fetched like Home) runs on the background executor; failures
    /// collapse to `Err` only when no media type produced a page, so a
    /// partial success still appends what arrived. Adult rows are
    /// rejected at TMDB parse time and re-checked here via
    /// `visibility_service::tmdb_title_is_visible` before accumulation (same as Home).
    fn start_explore_fetch(&mut self, page: u32, load_more: bool, cx: &mut Context<Self>) {
        if !self.explore_ctl.explore_source.is_remote() {
            return;
        }
        if !metadata_service::has_api_key() {
            self.explore_ctl.note_no_api_key();
            cx.notify();
            return;
        }
        let (generation, reset) = self.explore_ctl.begin_fetch(load_more);
        if reset {
            self.bump_pool_rev();
        }
        let source = self.explore_ctl.explore_source;
        let media_types = source.tmdb_media_types(self.explore_ctl.catalog_filters.kind);
        let allow_override = crate::moderation::admin_override();
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let mut items: Vec<MediaRef> = Vec::new();
                    let mut total_pages = page;
                    let mut any_ok = false;
                    for media_type in media_types {
                        let fetched = match source {
                            ExploreSource::Trending => {
                                metadata_service::trending_page(media_type, page)
                            }
                            ExploreSource::Popular => {
                                metadata_service::popular_page(media_type, page)
                            }
                            ExploreSource::Library => None,
                        };
                        if let Some(fetched) = fetched {
                            any_ok = true;
                            total_pages = total_pages.max(fetched.total_pages);
                            for title in fetched.titles {
                                if !visibility_service::tmdb_title_is_visible(
                                    &title,
                                    allow_override,
                                ) {
                                    continue;
                                }
                                let poster =
                                    title.poster_url.as_deref().and_then(artwork_service::fetch);
                                items.push(MediaRef::from_tmdb(&title, poster, None));
                            }
                        }
                    }
                    if any_ok {
                        Ok((items, total_pages, page))
                    } else {
                        Err(())
                    }
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                match view.explore_ctl.apply_fetch_outcome(generation, result) {
                    FetchApplied::Stale => return,
                    FetchApplied::Complete => view.bump_pool_rev(),
                    FetchApplied::Failed => {}
                }
                cx.notify();
            });
        });
        self.tasks.push(task);
    }

    fn load_diagnostics(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_gate.is_some() {
            return; // issue #58: locked profiles load nothing
        }
        let player = self.settings_ctl.settings.player.clone();
        let ytdlp_bin = self
            .settings_ctl
            .settings
            .ytdlp_bin
            .clone()
            .unwrap_or_default();
        let library_dirs = self.settings_ctl.settings.library_dirs.clone();
        let vpn_iface = self.settings_ctl.settings.vpn_iface.clone();
        // Issue #68: the tracked WebView build outcome (no probe
        // build) and the live served-session summary from the real
        // engine stats cell when a torrent session is active.
        let webview_outcome = self.player_ctl.webview_build_outcome.clone();
        let torrent_summary = self.player_ctl.served_live_stats.as_ref().and_then(|cell| {
            let snapshot = cell
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            snapshot.map(|stats| {
                diagnostics_service::torrent_live_summary(
                    stats.progress_bytes,
                    stats.total_bytes,
                    stats.live_peers,
                    stats.finished,
                )
            })
        });
        let task = cx.spawn(async move |this, cx| {
            let diag = cx
                .background_spawn(async move {
                    diagnostics_service::collect_with(
                        &player,
                        &ytdlp_bin,
                        &library_dirs,
                        vpn_iface.as_deref(),
                        &webview_outcome,
                        torrent_summary.as_deref(),
                    )
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.details_ctl.diagnostics = Some(diag);
                cx.notify();
            });
        });
        self.tasks.push(task);
    }

    fn load_history(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.profile_boot_error.is_some() || self.profiles_ctl.pin_gate.is_some() {
            // Issue #51: a blocked boot loads no profile history.
            // Issue #58: a PIN-locked profile loads none either.
            self.history_ctl.history_state = LoadState::Ready;
            return;
        }
        let allow_override = crate::moderation::admin_override();
        let task = cx.spawn(async move |this, cx| {
            let items = cx
                .background_spawn(async move {
                    let mut items = history_service::list_recent();
                    // Hide (do not delete) adult titles already in
                    // history so they don't resurface on Home.
                    visibility_service::retain_visible_history_items(&mut items, allow_override);
                    items
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.history_ctl.apply_loaded_history(items);
                let selected_title = view.details_ctl.selected.as_ref().map(|s| s.title.clone());
                let resume_positions = match selected_title {
                    Some(title) => history_service::resume_positions_from_items(
                        &view.history_ctl.history,
                        &title,
                    ),
                    None => std::collections::HashMap::new(),
                };
                view.details_ctl.selected_resume_positions = resume_positions;
                cx.notify();
            });
        });
        self.tasks.push(task);
    }

    fn load_library(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_gate.is_some() {
            // Issue #58: a PIN-locked profile loads nothing (the gate
            // surface replaces the shell, so this is defense in depth).
            // This guard also covers the library index: no index file
            // is read or written while locked (issue #60).
            self.library_ctl.library_state = LoadState::Ready;
            return;
        }
        // Set here (not only by callers) so every entry path — boot,
        // rescan, palette, PIN unlock — drives the progress polling
        // task and the page's scanning state identically.
        let (generation, cancel) = self.library_ctl.begin_scan();
        let settings_dirs = self.settings_ctl.settings.library_dirs.clone();
        let allow_override = crate::moderation::admin_override();
        // Issue #60: the walk writes counts into this progress cell
        // from the background executor; a bounded polling task (below)
        // mirrors them into view state, exiting as soon as the scan
        // settles.
        let shared_progress = std::sync::Arc::new(std::sync::Mutex::new(
            library_service::ScanProgress::default(),
        ));
        {
            let poll_progress = std::sync::Arc::clone(&shared_progress);
            let poll_task = cx.spawn(async move |this, cx| loop {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let keep_polling = this
                    .update(cx, |view, cx| {
                        if !view.library_ctl.is_scan_current(generation) {
                            return false;
                        }
                        let snapshot = *poll_progress
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        if snapshot != view.library_ctl.library_scan_progress {
                            view.library_ctl.library_scan_progress = snapshot;
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or_default();
                if !keep_polling {
                    break;
                }
            });
            self.tasks.push(poll_task);
        }
        let task = cx.spawn(async move |this, cx| {
            let (dirs, outcome) = cx
                .background_spawn(async move {
                    let dirs: Vec<String> = library_service::directories_with(&settings_dirs)
                        .iter()
                        .map(|path| path.display().to_string())
                        .collect();
                    let outcome = library_service::list_local_indexed_with_report(
                        &settings_dirs,
                        &cancel,
                        &move |progress| {
                            if let Ok(mut slot) = shared_progress.lock() {
                                *slot = progress;
                            }
                        },
                    );
                    // Adult file names stay out of the library page.
                    let outcome = visible_indexed_outcome(outcome, allow_override);
                    (dirs, outcome)
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                match view
                    .library_ctl
                    .apply_scan_outcome(generation, dirs, outcome)
                {
                    ScanApplied::Stale => return,
                    ScanApplied::Complete => view.bump_pool_rev(),
                    ScanApplied::Cancelled => {
                        view.set_status("Library scan cancelled — showing the previous results.");
                    }
                }
                cx.notify();
            });
        });
        self.tasks.push(task);
    }

    /// Cancel the in-flight library scan (issue #60), if any. The
    /// walk polls the token per entry and its completion applies the
    /// `Cancelled` arm above (previous contents kept); this only
    /// flips the flag — it never blocks the UI thread.
    fn cancel_library_scan(&mut self, cx: &mut Context<Self>) {
        self.library_ctl.cancel_scan();
        cx.notify();
    }

    /// Persist the hashing opt-in immediately and quietly
    /// (issue #62), like the filter-set persistence: behind the PIN
    /// gate / boot block this writes nothing at all.
    fn persist_hash_duplicates_setting(&mut self) {
        if self.profiles_ctl.pin_gate.is_some() || self.profiles_ctl.profile_boot_error.is_some() {
            return;
        }
        self.save_player_settings_quiet();
    }

    /// Toggle the Library page between the poster grid and the
    /// Duplicates view (issue #62). Session-only view state.
    fn toggle_duplicate_view(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_gate.is_some() {
            return;
        }
        self.library_ctl.toggle_duplicate_view();
        cx.notify();
    }

    /// Flip the per-profile hashing opt-in from the Duplicates view
    /// (issue #62): turning it on persists it and starts the
    /// background hashing job right away (unless playback/a scan
    /// blocks, which the view states); turning it off persists it,
    /// bumps the job generation (stale completions become no-ops),
    /// and cancels any running job.
    fn toggle_hash_duplicates(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_gate.is_some() || self.profiles_ctl.profile_boot_error.is_some() {
            return;
        }
        self.settings_ctl.settings.hash_duplicates = !self.settings_ctl.settings.hash_duplicates;
        self.persist_hash_duplicates_setting();
        if self.settings_ctl.settings.hash_duplicates {
            self.start_duplicate_hashing(cx);
        } else {
            self.library_ctl.stop_hashing();
        }
        cx.notify();
    }

    /// The Duplicates view's Hash/Cancel button (issue #62): cancels
    /// the running job, or starts one when idle. The start itself
    /// re-checks every guard (opt-in, playback, scan state).
    fn hash_duplicate_action(&mut self, cx: &mut Context<Self>) {
        if self.library_ctl.duplicate_hash_running {
            self.cancel_duplicate_hashing(cx);
        } else {
            self.start_duplicate_hashing(cx);
        }
    }

    /// Cancel the running hashing job (issue #62), if any. The job
    /// polls the token per file/chunk and its completion (kept
    /// generation-current) applies the partial hashes plus the
    /// cancelled line.
    fn cancel_duplicate_hashing(&mut self, cx: &mut Context<Self>) {
        self.library_ctl.cancel_hashing();
        cx.notify();
    }

    /// Start hashing the same-size duplicate candidates in the
    /// background (issue #62). Refuses — stating why on the view —
    /// while PIN-locked/boot-blocked, while hashing is opted out,
    /// while a job is already running, while a library scan is in
    /// flight, and above all while an embedded playback session is
    /// active (never hash during playback). The job hashes only
    /// [`library_service::duplicate_hash_targets`] — same-size group
    /// members without a validated hash — streaming SHA-256 on the
    /// background executor with progress mirrored like a scan.
    fn start_duplicate_hashing(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_gate.is_some() || self.profiles_ctl.profile_boot_error.is_some() {
            return;
        }
        if !self.settings_ctl.settings.hash_duplicates || self.library_ctl.duplicate_hash_running {
            return;
        }
        if self.player_ctl.player_webview.is_some() {
            self.library_ctl.duplicate_hash_message = Some(
                "Hashing will not run while playback is active \u{2014} stop playback, then choose Hash candidates."
                    .to_string(),
            );
            cx.notify();
            return;
        }
        if self.library_ctl.library_state == LoadState::Loading {
            self.library_ctl.duplicate_hash_message =
                Some("Wait for the library scan to finish, then hash candidates.".to_string());
            cx.notify();
            return;
        }
        let targets = self.library_ctl.hash_targets();
        if targets.is_empty() {
            self.library_ctl.duplicate_hash_message =
                Some("No same-size duplicate candidates to hash.".to_string());
            cx.notify();
            return;
        }
        let total = targets.len();
        let (generation, cancel) = self.library_ctl.begin_hashing(total);
        let shared_progress = std::sync::Arc::new(std::sync::Mutex::new(
            self.library_ctl.duplicate_hash_progress,
        ));
        let blocked = std::sync::Arc::clone(&self.library_ctl.duplicate_hash_playback_blocked);
        self.spawn_duplicate_hash_progress_poller(cx, generation, shared_progress.clone());
        let task = cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_spawn(async move {
                    let abort_flag = std::sync::Arc::clone(&blocked);
                    library_service::hash_candidate_files(
                        &targets,
                        &cancel,
                        &move || abort_flag.load(Ordering::Relaxed),
                        &move |progress| {
                            if let Ok(mut slot) = shared_progress.lock() {
                                *slot = progress;
                            }
                        },
                    )
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.library_ctl
                    .apply_duplicate_hash_outcome(generation, outcome, total);
                cx.notify();
            });
        });
        self.tasks.push(task);
    }

    /// Mirror a running hashing job's shared progress cell into
    /// view state (issue #62), like the scan progress poller: exits
    /// when the job's generation goes stale or it stops running.
    fn spawn_duplicate_hash_progress_poller(
        &mut self,
        cx: &mut Context<Self>,
        generation: u64,
        shared_progress: std::sync::Arc<std::sync::Mutex<library_service::HashProgress>>,
    ) {
        let poll_task = cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            let keep_polling = this
                .update(cx, |view, cx| {
                    if !duplicate_hash_generation_is_current(
                        generation,
                        view.library_ctl.duplicate_hash_generation,
                    ) || !view.library_ctl.duplicate_hash_running
                    {
                        return false;
                    }
                    let snapshot = *shared_progress
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if snapshot != view.library_ctl.duplicate_hash_progress {
                        view.library_ctl.duplicate_hash_progress = snapshot;
                        cx.notify();
                    }
                    true
                })
                .unwrap_or_default();
            if !keep_polling {
                break;
            }
        });
        self.tasks.push(poll_task);
    }

    /// Record a submitted query in the recents list and persist it.
    /// Only explicit submits (Enter, the search button paths, a
    /// recent-click) record — debounced auto-searches as the user
    /// types pass `explicit = false` and never touch recents
    /// (issue #64). Save failures are non-fatal (the in-memory list
    /// still updates): a search must never fail because its history
    /// could not be written.
    fn record_recent_search(&mut self, query: &str, explicit: bool) {
        if self.profiles_ctl.profile_boot_error.is_some() || self.profiles_ctl.pin_gate.is_some() {
            return; // issue #51/#58: blocked/locked boot persists no recents
        }
        if !self.search_ctl.record_explicit(query, explicit) {
            return;
        }
        if let Err(message) = search_recents::save(&self.search_ctl.recent) {
            tracing::warn!("could not save search recents: {message}");
        }
    }

    /// Clear every recorded recent search and persist the empty list
    /// (issue #64, the Search page's clear-recents button). Same
    /// blocked/locked-boot guard as recording: nothing persists while
    /// the profile is booting blocked or PIN-locked.
    fn clear_recent_searches(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.profile_boot_error.is_some() || self.profiles_ctl.pin_gate.is_some() {
            return; // issue #51/#58: blocked/locked boot persists no recents
        }
        if !self.search_ctl.clear_recents() {
            return;
        }
        if let Err(message) = search_recents::save(&self.search_ctl.recent) {
            tracing::warn!("could not save search recents: {message}");
        }
        cx.notify();
    }

    /// Search-field edit handler (debounce): bump the revision so any
    /// pending debounce timer and any in-flight search completion go
    /// stale, then schedule a search after [`SEARCH_DEBOUNCE`] of idle.
    /// The timer task re-checks the revision via
    /// [`search_debounce_should_fire`] before submitting, so an Enter
    /// submit (which bumps the revision in [`Self::submit_search`])
    /// cancels the pending debounced search. An emptied field clears
    /// the results back to idle instead of searching.
    fn on_search_text_changed(&mut self, raw: &str, cx: &mut Context<Self>) {
        let revision = self.search_ctl.bump_revision();
        let query = raw.trim().to_string();
        if query.is_empty() {
            self.search_ctl.reset_to_idle();
            self.bump_pool_rev();
            cx.notify();
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SEARCH_DEBOUNCE).await;
            let _ = this.update(cx, |view, cx| {
                if !search_debounce_should_fire(
                    revision,
                    view.search_ctl.revision,
                    query.is_empty(),
                ) {
                    return; // superseded by a newer edit or an Enter submit
                }
                // Debounced auto-search: never recorded in recents (#64).
                view.submit_search(&query, false, cx);
            });
        });
        self.tasks.push(task);
    }

    /// Run one search. `explicit` marks a deliberate submit (Enter,
    /// recent-click, palette-driven focus + Enter): only those enter
    /// the recents list; debounced auto-searches pass `false`
    /// (issue #64).
    fn submit_search(&mut self, raw: &str, explicit: bool, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_gate.is_some() {
            return; // issue #58: the gate surface owns the shell while locked
        }
        let query = raw.trim().to_string();
        if query.is_empty() {
            return;
        }
        self.record_recent_search(&query, explicit);
        let revision = self.search_ctl.bump_revision();

        // Direct targets never touch the catalog engines (mirrors run.rs).
        let kind = library_service::classify(&query);
        if let Some((label, item_kind)) = direct_search_label(kind) {
            self.search_ctl.apply_direct_result(query, label, item_kind);
            self.bump_pool_rev();
            // Issue #34: a live session keeps playing in the
            // mini-player while browsing the results.
            if navigation_away_should_close_player(
                self.player_ctl.player_webview.is_some(),
                Page::Search,
            ) {
                self.close_player(cx);
            }
            self.page = Page::Search;
            cx.notify();
            return;
        }

        self.search_ctl.begin_loading(query.clone());
        self.bump_pool_rev();
        if navigation_away_should_close_player(
            self.player_ctl.player_webview.is_some(),
            Page::Search,
        ) {
            self.close_player(cx);
        }
        self.page = Page::Search;
        cx.notify();

        let quality_cap = self.settings_ctl.settings.quality_cap;
        let settings_dirs = self.settings_ctl.settings.library_dirs.clone();
        let safe_filter = !crate::moderation::admin_override();
        let task = cx.spawn(async move |this, cx| {
            let query_for_search = query.clone();
            let result = cx
                .background_spawn(async move {
                    run_title_search(&query_for_search, quality_cap, safe_filter, &settings_dirs)
                })
                .await;
            let kind = "Title search · Local Library first, then catalog".to_string();
            let _ = this.update(cx, |view, cx| {
                match view
                    .search_ctl
                    .apply_search_result(revision, query, kind, result)
                {
                    SearchApplied::Stale => return,
                    SearchApplied::Ready => view.bump_pool_rev(),
                    SearchApplied::Failed => {}
                }
                cx.notify();
            });
        });
        self.tasks.push(task);
    }

    /// Fetch TMDB details (cast/overview/artwork) for a TMDB-sourced item
    /// and merge them into the selection when they arrive.
    fn enrich_from_tmdb(&mut self, media: &MediaRef, cx: &mut Context<Self>) {
        let Some((kind, tmdb_id)) = parse_tmdb_id(&media.id) else {
            return;
        };
        let selected_id = media.id.clone();
        let task = cx.spawn(async move |this, cx| {
            let enriched = cx
                .background_spawn(async move {
                    let title = metadata_service::details(&kind, tmdb_id)?;
                    let poster = title.poster_url.as_deref().and_then(artwork_service::fetch);
                    let backdrop = title
                        .backdrop_url
                        .as_deref()
                        .and_then(artwork_service::fetch);
                    Some(MediaRef::from_tmdb(&title, poster, backdrop))
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                if let Some(enriched) = enriched {
                    if view.details_ctl.apply_enrichment(&selected_id, enriched) {
                        cx.notify();
                    }
                }
            });
        });
        self.tasks.push(task);
    }

    fn open_details(&mut self, media: &MediaRef, cx: &mut Context<Self>) {
        let resume_positions =
            history_service::resume_positions_from_items(&self.history_ctl.history, &media.title);
        self.details_ctl.open(media, resume_positions);
        self.page = Page::Details;
        cx.notify();
        if media.kind_label == "series" {
            let title = media.title.clone();
            let task = cx.spawn(async move |this, cx| {
                let bg_title = title.clone();
                let (result, poster) = cx
                    .background_spawn(async move {
                        let watched = history_service::watched_episodes(&bg_title);
                        match episode_service::load_episodes(&bg_title, &watched) {
                            Ok(series) => {
                                let poster = series
                                    .poster_url
                                    .as_deref()
                                    .and_then(artwork_service::fetch);
                                (Ok(series), poster)
                            }
                            Err(error) => (Err(error), None),
                        }
                    })
                    .await;
                let _ = this.update(cx, |view, cx| {
                    if view
                        .details_ctl
                        .apply_episodes_result(&title, result, poster)
                    {
                        cx.notify();
                    }
                });
            });
            self.tasks.push(task);
        }
        self.enrich_from_tmdb(media, cx);
        if media.source_label != "Local Library" {
            let title = media.title.clone();
            let settings_dirs = self.settings_ctl.settings.library_dirs.clone();
            let task = cx.spawn(async move |this, cx| {
                let bg_title = title.clone();
                let bg_dirs = settings_dirs.clone();
                let found = cx
                    .background_spawn(async move {
                        library_service::find_local_with(&bg_dirs, &bg_title)
                            .and_then(|local| local.play_target)
                    })
                    .await;
                let _ = this.update(cx, |view, cx| {
                    if view.details_ctl.apply_local_copy(&title, found) {
                        cx.notify();
                    }
                });
            });
            self.tasks.push(task);
        }
    }

    fn toggle_watchlist(&mut self, media: &MediaRef, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_gate.is_some() {
            cx.notify();
            return; // issue #58: locked profiles persist nothing
        }
        if let Some(error) = self.profiles_ctl.profile_boot_error.clone() {
            self.set_status_error(error);
            cx.notify();
            return;
        }
        let result = if self
            .watchlist_ctl
            .watchlist
            .iter()
            .any(|item| item.id == media.id)
        {
            watchlist_service::remove(&media.id)
        } else {
            watchlist_service::add(media)
        };
        match result {
            Ok(()) => {
                self.watchlist_ctl
                    .replace_watchlist(visibility_service::visible_watchlist_items(
                        watchlist_service::list(),
                        crate::moderation::admin_override(),
                    ));
                self.set_status(
                    if self
                        .watchlist_ctl
                        .watchlist
                        .iter()
                        .any(|i| i.id == media.id)
                    {
                        format!("Saved “{}” to your watchlist", media.title)
                    } else {
                        format!("Removed “{}” from your watchlist", media.title)
                    },
                );
            }
            Err(error) => {
                self.set_status_error(format!("Couldn’t update watchlist: {error}"));
            }
        }
        cx.notify();
    }

    /// Refresh the shell's ratings from disk (issue #65),
    /// display-filtered exactly like the boot load.
    fn reload_ratings(&mut self) {
        self.collections_ctl
            .apply_ratings(visibility_service::visible_rating_items(
                ratings_service::list(),
                crate::moderation::admin_override(),
            ));
    }

    /// Like/dislike `media` (issue #65): rating the active value
    /// again clears it; the other value replaces it. PIN- and
    /// boot-guards mirror `toggle_watchlist`: while locked or
    /// boot-blocked, nothing loads or persists.
    fn rate_media(&mut self, media: &MediaRef, value: RatingValue, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_gate.is_some() {
            self.set_status("Unlock the profile PIN first");
            cx.notify();
            return; // issue #58: locked profiles persist nothing
        }
        if let Some(error) = self.profiles_ctl.profile_boot_error.clone() {
            self.set_status_error(error);
            cx.notify();
            return;
        }
        let current = ratings_service::rating_for(&self.collections_ctl.ratings, media);
        let result: super::services::error::Result<()> = if current == Some(value) {
            ratings_service::clear(media)
        } else {
            ratings_service::set(media, value).map(|_| ())
        };
        match result {
            Ok(()) => {
                self.reload_ratings();
                self.set_status(if current == Some(value) {
                    format!("Removed your rating for “{}”", media.title)
                } else if value == RatingValue::Like {
                    format!(
                        "Liked “{}” — similar titles will be recommended",
                        media.title
                    )
                } else {
                    format!("Marked “{}” as not recommended", media.title)
                });
            }
            Err(error) => {
                self.set_status_error(format!("Couldn’t update your rating: {error}"));
            }
        }
        cx.notify();
    }

    /// Id → pool-ref index over every already display-filtered vec
    /// the shell holds (issue #59), first pool wins (library first:
    /// local artwork precedence). Built per render only by callers
    /// that need collection resolution.
    fn collection_pool_index(&self) -> std::collections::HashMap<&str, &MediaRef> {
        let mut index = std::collections::HashMap::new();
        for pool in [
            &self.library_ctl.library,
            &self.trending_ctl.trending_movies,
            &self.trending_ctl.trending_tv,
            &self.trending_ctl.popular_movies,
            &self.trending_ctl.popular_tv,
            &self.search_ctl.results,
        ] {
            for media in pool {
                index.entry(media.id.as_str()).or_insert(media);
            }
        }
        for media in self.explore_ctl.explore_catalog.items() {
            index.entry(media.id.as_str()).or_insert(media);
        }
        index
    }

    /// Home/Library collection cards for the current state (issue
    /// #59); empty without touching the pools when there are no
    /// collections. Callers invoke it lazily only on Home/Library arms (#82).
    fn collection_summaries_now(&self) -> Vec<CollectionSummary> {
        let allow_override = crate::moderation::admin_override();
        if self.collections_ctl.collections.is_empty() {
            return Vec::new();
        }
        if let Some(hit) = self
            .collections_ctl
            .summaries_cache
            .borrow()
            .as_ref()
            .filter(|cache| {
                cache.is_current(
                    self.collections_ctl.collections_rev,
                    self.watchlist_ctl.watchlist_rev,
                    self.pool_rev,
                    allow_override,
                )
            })
        {
            return hit.summaries.clone();
        }
        let summaries = collection_summaries(
            &self.collections_ctl.collections,
            &self.collection_pool_index(),
            &self.watchlist_ctl.watchlist,
            allow_override,
        );
        *self.collections_ctl.summaries_cache.borrow_mut() = Some(CollectionSummariesCache {
            collections_rev: self.collections_ctl.collections_rev,
            watchlist_rev: self.watchlist_ctl.watchlist_rev,
            pool_rev: self.pool_rev,
            allow_override,
            summaries: summaries.clone(),
        });
        summaries
    }

    /// Refresh the shell's collections from disk (issue #59),
    /// display-filtered exactly like the boot load.
    fn reload_collections(&mut self) {
        let collections = visibility_service::visible_collections(
            collections_service::list(),
            crate::moderation::admin_override(),
        );
        self.collections_ctl.replace_collections(collections);
    }

    /// Handle a collections action (issue #59) from Home/Library
    /// cards, the Details add/remove rows, or the Collection page.
    /// PIN- and boot-guards mirror `toggle_watchlist`: while locked
    /// or boot-blocked, nothing loads or persists.
    #[allow(
        clippy::too_many_lines,
        reason = "one match arm per CollectionAction; collections_ctl prefix (issue #84 slice 9) pushed it over the limit"
    )]
    fn handle_collection_action(
        &mut self,
        action: pages::collection::CollectionAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use collections_service::MoveDirection;
        use pages::collection::CollectionAction;
        if self.profiles_ctl.pin_gate.is_some() {
            self.set_status("Unlock the profile PIN first");
            cx.notify();
            return; // issue #58: locked profiles persist nothing
        }
        if let Some(error) = self.profiles_ctl.profile_boot_error.clone() {
            self.set_status_error(error);
            cx.notify();
            return;
        }
        match action {
            CollectionAction::Create => {
                self.create_collection_from_input(None, window, cx);
            }
            CollectionAction::CreateAndAdd(media) => {
                self.create_collection_from_input(Some(&media), window, cx);
            }
            CollectionAction::ToggleMember(media, collection_id) => {
                match collections_service::toggle_member(&collection_id, &media) {
                    Ok(collection) => {
                        let added = collection.contains_member(&media.id);
                        self.reload_collections();
                        self.set_status(if added {
                            format!("Added “{}” to “{}”", media.title, collection.name)
                        } else {
                            format!("Removed “{}” from “{}”", media.title, collection.name)
                        });
                    }
                    Err(message) => self.set_status_error(message.to_string()),
                }
            }
            CollectionAction::Open(collection_id) => {
                if self
                    .collections_ctl
                    .collections
                    .iter()
                    .any(|collection| collection.id == collection_id)
                {
                    self.collections_ctl.selected_collection = Some(collection_id);
                    self.collections_ctl.collection_rename_target = None;
                    self.collections_ctl.collection_delete_target = None;
                    self.navigate_to_page(Page::Collection, cx);
                    return;
                }
                self.set_status_error("Collection not found");
            }
            CollectionAction::BackToLibrary => {
                self.navigate_to_page(Page::Library, cx);
                return;
            }
            CollectionAction::BeginRename(collection_id) => {
                self.collections_ctl.collection_rename_target = Some(collection_id.clone());
                self.collections_ctl.collection_delete_target = None;
                // Seed the panel with the current name (the profile
                // rename panel starts blank; here the name being
                // replaced is one click away, so prefill it).
                if let Some(name) =
                    collection_name_lookup(&self.collections_ctl.collections, &collection_id)
                {
                    let input = self.collections_ctl.collection_rename_input.clone();
                    input.update(cx, |state, cx| state.set_value(name, window, cx));
                }
            }
            CollectionAction::ApplyRename => {
                self.apply_collection_rename(window, cx);
            }
            CollectionAction::CancelRename => self.collections_ctl.collection_rename_target = None,
            CollectionAction::BeginDelete(collection_id) => {
                self.collections_ctl.collection_delete_target = Some(collection_id);
                self.collections_ctl.collection_rename_target = None;
            }
            CollectionAction::ConfirmDelete(collection_id) => {
                self.confirm_collection_delete(&collection_id, cx);
            }
            CollectionAction::CancelDelete => self.collections_ctl.collection_delete_target = None,
            CollectionAction::RemoveMember(collection_id, member_id) => {
                let title = collection_member_title(
                    &self.collections_ctl.collections,
                    &collection_id,
                    &member_id,
                )
                .unwrap_or_else(|| member_id.clone());
                match collections_service::remove_member(&collection_id, &member_id) {
                    Ok(collection) => {
                        self.reload_collections();
                        self.set_status(format!("Removed “{title}” from “{}”", collection.name));
                    }
                    Err(message) => self.set_status_error(message.to_string()),
                }
            }
            CollectionAction::MoveMember(collection_id, member_id, direction) => {
                let title = collection_member_title(
                    &self.collections_ctl.collections,
                    &collection_id,
                    &member_id,
                )
                .unwrap_or_else(|| member_id.clone());
                match collections_service::move_member(&collection_id, &member_id, direction) {
                    Ok(collection) => {
                        self.reload_collections();
                        let verb = match direction {
                            MoveDirection::Up => "up",
                            MoveDirection::Down => "down",
                        };
                        self.set_status(format!("Moved “{title}” {verb} in “{}”", collection.name));
                    }
                    Err(message) => self.set_status_error(message.to_string()),
                }
            }
        }
        cx.notify();
    }

    /// Create a collection from the retained new-name input (issue
    /// #59), optionally seeded with one title (Details page).
    fn create_collection_from_input(
        &mut self,
        seed: Option<&MediaRef>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = Self::input_value(&self.collections_ctl.collection_new_name_input.clone(), cx);
        let result = seed.map_or_else(
            || collections_service::create(&name),
            |media| collections_service::create_with_member(&name, media),
        );
        match result {
            Ok(created) => {
                Self::clear_input(
                    &self.collections_ctl.collection_new_name_input.clone(),
                    window,
                    cx,
                );
                self.reload_collections();
                self.set_status(match seed {
                    Some(media) => format!(
                        "Created collection “{}” and added “{}”",
                        created.name, media.title
                    ),
                    None => format!("Created collection “{}”", created.name),
                });
            }
            Err(message) => self.set_status_error(message.to_string()),
        }
    }

    /// Apply the Collection-page rename panel (issue #59).
    fn apply_collection_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(collection_id) = self.collections_ctl.collection_rename_target.clone() else {
            return;
        };
        let name = Self::input_value(&self.collections_ctl.collection_rename_input.clone(), cx);
        match collections_service::rename(&collection_id, &name) {
            Ok(renamed) => {
                self.collections_ctl.collection_rename_target = None;
                Self::clear_input(
                    &self.collections_ctl.collection_rename_input.clone(),
                    window,
                    cx,
                );
                self.reload_collections();
                self.set_status(format!("Renamed collection to “{}”", renamed.name));
            }
            Err(message) => self.set_status_error(message.to_string()),
        }
    }

    /// Confirm-delete the pending collection (issue #59): only the
    /// BeginDelete target may be confirmed; deleting the open
    /// collection returns the shell to the Library page.
    fn confirm_collection_delete(&mut self, collection_id: &str, cx: &mut Context<Self>) {
        if self.collections_ctl.collection_delete_target.as_deref() == Some(collection_id) {
            let name = collection_name_lookup(&self.collections_ctl.collections, collection_id)
                .unwrap_or_default();
            match collections_service::delete(collection_id) {
                Ok(()) => {
                    self.collections_ctl.collection_delete_target = None;
                    if self.collections_ctl.collection_rename_target.as_deref()
                        == Some(collection_id)
                    {
                        self.collections_ctl.collection_rename_target = None;
                    }
                    let was_selected =
                        self.collections_ctl.selected_collection.as_deref() == Some(collection_id);
                    self.reload_collections();
                    self.set_status(format!(
                        "Deleted collection “{name}” — its titles were not deleted"
                    ));
                    if was_selected {
                        self.collections_ctl.selected_collection = None;
                        self.navigate_to_page(Page::Library, cx);
                    }
                }
                Err(message) => self.set_status_error(message.to_string()),
            }
        } else {
            self.set_status("Choose “Delete collection” first");
        }
    }

    /// Playback Manager entry point: route one Play request by mode
    /// (`settings.playback_mode`, Track B; the legacy
    /// `embedded_player` bool is only its mirror now) and target kind,
    /// with Track A's pure [`decide`] as the decision point for every
    /// integrated attempt. Integrated playback is always tried first
    /// in the integrated modes; the external player is launched
    /// directly only in [`PlaybackMode::AlwaysExternal`] (the user's
    /// explicit choice) or for web-page targets (below). Everything
    /// else that the integrated player cannot play becomes an
    /// explicit fallback offer — never a silent external launch.
    #[allow(
        clippy::too_many_lines,
        reason = "one linear play dispatch: gates, then external/serve/embedded routing"
    )]
    fn play_media(&mut self, media: &MediaRef, window: &mut Window, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_gate.is_some() {
            cx.notify();
            return; // issue #58: nothing plays from a locked profile
        }
        let Some(target) = media.play_target.clone() else {
            self.set_status_error(format!(
                "No playable source confirmed for “{}” yet",
                media.title
            ));
            cx.notify();
            return;
        };
        // Defense-in-depth playback gate, before any routing at all
        // (issue #83: the gate now lives in
        // `visibility_service::VisibilityPolicy::play_path_allowed`):
        // only an :Allow verdict passes (blocked and uncertain both
        // refuse), and the safe filter can only be lifted by the admin
        // env override — never by a user setting. For Title targets
        // the target text is the title itself.
        if !visibility_service::VisibilityPolicy::from_env().play_path_allowed(
            &media.title,
            &target,
            Some(&media.source_label),
        ) {
            self.set_status_error(format!("Blocked by adult-content filter: {}", media.title));
            cx.notify();
            return;
        }
        // Issue #60 availability revalidation: a local file deleted
        // (or moved) after the scan refuses here, at press time, with
        // the reason on the status line — before any routing can hand
        // the stale path to a player. The row is also flipped to
        // unavailable so it stops presenting as playable. One stat;
        // the same probe class other handlers already run here.
        if let Some(reason) = library_service::missing_local_file_reason(media) {
            mark_unavailable_by_id(&mut self.library_ctl.library, &media.id);
            mark_unavailable_by_id(&mut self.search_ctl.results, &media.id);
            if let Some(selected) = self.details_ctl.selected.as_mut() {
                let selected = std::slice::from_mut(selected);
                mark_unavailable_by_id(selected, &media.id);
            }
            self.bump_pool_rev();
            self.set_status_error(reason);
            cx.notify();
            return;
        }
        // Re-click guard: the Player page already showing this exact
        // media must not relaunch a serve/external session. (Serve
        // paths are generation-guarded and `play_external` has its
        // own launch guard; this covers the page already open here.)
        if self.page == Page::Player
            && self
                .player_ctl
                .player_media
                .as_ref()
                .is_some_and(|current| is_same_play_request(current, media))
        {
            return;
        }
        // A new play cancels any armed Up-Next countdown (issue
        // #67): the expiry/play-now paths pre-take their pending, so
        // reaching here with one armed means a superseding play.
        self.clear_up_next();
        // Remember where Back should land (#38): the page playback
        // starts from. Superseding plays from the Player page itself
        // (autoplay-next, Next/Prev) keep the original origin.
        self.player_ctl.capture_return_page(self.page);
        let mode = self.settings_ctl.settings.playback_mode;
        // Unprobed at dispatch: an embeddable container reads
        // `Unchecked` here, never verified-`Embeddable` (see
        // `playback_decision::assess`). Local files get their codec
        // pre-flight later, in `open_embedded_player`.
        let assessment = assess(&target, None);
        tracing::debug!(
            "play target={target:?} mode={mode:?} embedded_player={} kind={:?} compat={:?} container={:?} plan={:?}",
            self.settings_ctl.settings.embedded_player,
            library_service::classify(&target),
            assessment.compat,
            assessment.container,
            assessment.plan,
        );
        // Compat mode: the user's explicit choice to always use the
        // external player, whatever the format.
        if mode == PlaybackMode::AlwaysExternal {
            self.play_external(media, cx);
            return;
        }
        let kind = library_service::classify(&target);
        if crate::media::is_magnet(&target) {
            self.start_serve_play(media, cx);
            return;
        }
        if kind == TargetKind::Title {
            self.start_serve_title_play(media, cx);
            return;
        }
        if kind == TargetKind::WebPage {
            // A web page (watch page, article URL) has no integrated
            // path at all: it must be resolved by the external
            // yt-dlp pipeline, so this is not a fallback launch for
            // integrated-capable media — it is the only path that can
            // play the target. `play_external` announces it on the
            // status line ("Playing … in your player…").
            self.play_external(media, cx);
            return;
        }
        // LocalFile / DirectMedia (including extensionless direct
        // streams, whose plan is Unknown): let `decide` pick, on the
        // assessment's lexical plan — identical to the former direct
        // `embed_plan` call, so every decision here is preserved.
        match decide(mode, assessment.plan, None, None) {
            Decision::PlayIntegrated => {
                self.open_embedded_player(media, &target, window, cx);
            }
            Decision::RemuxThenIntegrate => {
                if kind == TargetKind::LocalFile {
                    // Local MKV/TS file: try a fast copy-remux to MP4
                    // in the background instead of silently handing
                    // the file to an external player.
                    self.start_local_remux(media, &target, cx);
                } else {
                    // A remote remux candidate cannot be remuxed off
                    // disk here; present it as unsupported instead of
                    // launching externally.
                    self.show_reason(
                        media,
                        FallbackReason::UnsupportedContainer("this container".to_string()),
                        mode,
                        cx,
                    );
                }
            }
            decision @ (Decision::OfferFallback { .. } | Decision::IntegratedFailed { .. }) => {
                self.apply_decision(media, decision, cx);
            }
            // Unreachable for the integrated modes with no probe or
            // runtime error (`decide` handled AlwaysExternal above),
            // but stay total: ExternalNow keeps the mode's explicit
            // meaning, TemporaryFailure asks the user to retry.
            Decision::ExternalNow => self.play_external(media, cx),
            Decision::TemporaryFailure => {
                self.set_status_error(format!(
                    "Couldn’t play “{}” right now — please try again",
                    media.title
                ));
                cx.notify();
            }
        }
    }

    /// Serve a magnet via the embedded torrent engine and play the
    /// served URL in-app when it arrives (or show the
    /// not-embeddable Player page when the served file cannot embed).
    fn start_serve_play(&mut self, media: &MediaRef, cx: &mut Context<Self>) {
        let Some(target) = media.play_target.clone() else {
            self.set_status_error(format!(
                "No playable source confirmed for “{}” yet",
                media.title
            ));
            cx.notify();
            return;
        };
        let title = media.title.clone();
        let vpn_iface = self.settings_ctl.settings.vpn_iface.clone();
        let subtitle_lang = self.settings_ctl.settings.subtitle_lang.clone();
        self.begin_serve(
            media,
            cx,
            format!("Starting “{}” over the torrent engine…", media.title),
            move |tx| {
                let mut request = playback_service::ServeRequest::new(target, title);
                request.vpn_iface = vpn_iface;
                request.include_subtitles = true;
                request.subtitle_lang = subtitle_lang;
                playback_service::serve_magnet(request, move |outcome| {
                    let _ = tx.send(outcome);
                });
            },
        );
    }

    /// Resolve a bare title over the catalog, then serve the first
    /// embeddable workable match in-app (later hits are preferred
    /// over an external-only first hit; if none embed, the
    /// not-embeddable Player page is shown).
    fn start_serve_title_play(&mut self, media: &MediaRef, cx: &mut Context<Self>) {
        let Some(target) = media.play_target.clone() else {
            self.set_status_error(format!(
                "No playable source confirmed for “{}” yet",
                media.title
            ));
            cx.notify();
            return;
        };
        let title = media.title.clone();
        let quality_cap = self.settings_ctl.settings.quality_cap;
        let vpn_iface = self.settings_ctl.settings.vpn_iface.clone();
        let subtitle_lang = self.settings_ctl.settings.subtitle_lang.clone();
        // The safe filter is no longer user-disableable: only the
        // admin env override lifts it (settings are ignored here).
        let allow_adult = crate::moderation::admin_override();
        self.begin_serve(
            media,
            cx,
            format!("Resolving “{}” over the torrent engine…", media.title),
            move |tx| {
                let mut request = playback_service::ServeTitleRequest::new(target, title);
                request.quality_cap = quality_cap;
                request.vpn_iface = vpn_iface;
                request.allow_adult = allow_adult;
                request.include_subtitles = true;
                request.subtitle_lang = subtitle_lang;
                playback_service::serve_title(request, move |outcome| {
                    let _ = tx.send(outcome);
                });
            },
        );
    }

    /// Show the Player page in its not-embeddable state:
    /// `can_embed = false` with an explanation. When
    /// `offer_external` is set, `fallback_reason` carries the same
    /// text so the page renders the explicit "Open in external
    /// player" offer (which works via `player_media` →
    /// [`Self::play_external`] on click — never triggered
    /// automatically here); otherwise `fallback_reason` stays `None`
    /// and no external offer is presented. `player_media` is always
    /// set so the explicit offer keeps working. Any embedded
    /// surface/polling is dropped so no stale native surface
    /// overlays the page.
    fn show_not_embeddable(
        &mut self,
        media: &MediaRef,
        note: String,
        offer_external: bool,
        cx: &mut Context<Self>,
    ) {
        // Seed persisted playback prefs + verified episode-nav flags
        // like every other session start (issue #36/#55). These are
        // pure reads of settings/media, so computing them before the
        // state sequence below changes nothing observable.
        let (volume, muted, speed, _audio_track, subtitle_size, subtitle_delay) =
            seeded_player_prefs(&self.settings_ctl.settings);
        let (has_next_episode, has_prev_episode) = self.episode_nav_flags_for(media);
        self.player_ctl.present_not_embeddable(media, speed);
        self.library_ctl.set_duplicate_hash_playback_blocked(false);
        self.player_ctl.cleanup_tracked_remux();
        self.player_state = PlayerUiState {
            title: media.title.clone(),
            can_embed: false,
            embed_note: Some(note.clone()),
            fallback_reason: offer_external.then_some(note),
            external_allowed: offer_external,
            buffering: false,
            subtitle_offset_secs: subtitle_delay,
            subtitle_size_percent: subtitle_size,
            volume,
            muted,
            speed,
            has_next_episode,
            has_prev_episode,
            ..PlayerUiState::default()
        };
        self.page = Page::Player;
        cx.notify();
    }

    /// Show the not-embeddable page for a [`FallbackReason`] under
    /// `mode`: the reason's `Display` text becomes the note, with the
    /// external-player offer appended only where the mode allows one
    /// ([`PlaybackMode::IntegratedFallback`]).
    fn show_reason(
        &mut self,
        media: &MediaRef,
        reason: FallbackReason,
        mode: PlaybackMode,
        cx: &mut Context<Self>,
    ) {
        let offer = mode.allows_fallback_offer();
        let note = if offer {
            format!("{reason}. Open it in your external player instead.")
        } else {
            format!("{reason}.")
        };
        self.show_not_embeddable(media, note, offer, cx);
    }

    /// Present a [`Decision`] that needs no further integrated
    /// attempt: `OfferFallback`/`IntegratedFailed` show the
    /// not-embeddable page (with/without the external offer) and
    /// `TemporaryFailure` sets a retry status. Returns `false` for
    /// decisions the caller must still act on itself
    /// (`PlayIntegrated`, `RemuxThenIntegrate`, `ExternalNow`).
    fn apply_decision(
        &mut self,
        media: &MediaRef,
        decision: Decision,
        cx: &mut Context<Self>,
    ) -> bool {
        match decision {
            Decision::OfferFallback { reason } => {
                self.show_reason(media, reason, PlaybackMode::IntegratedFallback, cx);
                true
            }
            Decision::IntegratedFailed { reason } => {
                self.show_reason(media, reason, PlaybackMode::IntegratedOnly, cx);
                true
            }
            Decision::TemporaryFailure => {
                self.set_status_error(format!(
                    "Couldn’t play “{}” right now — please try again",
                    media.title
                ));
                cx.notify();
                true
            }
            Decision::PlayIntegrated | Decision::RemuxThenIntegrate | Decision::ExternalNow => {
                false
            }
        }
    }

    /// Try a fast copy-remux (`ffmpeg -c copy`) of a local
    /// remux-candidate file to a temp `MP4` on a background thread.
    /// Success opens the embedded player on the remuxed file. On
    /// failure the codecs are probed in the same background pass and
    /// re-assessed via `assess(target, Some(probe))` and re-decided
    /// via `decide(mode, assessment.plan, Some(probe), _)`,
    /// so an ineligible file shows the precise codec reason as a
    /// fallback offer / integrated-failure page — never a silent
    /// external launch. When no probe is available (or the probe was
    /// eligible but `ffmpeg` itself failed) the detailed remux error
    /// is shown instead. Bumping the serve generation makes a stale
    /// completion (player closed / another play started meanwhile) a
    /// no-op.
    fn start_local_remux(&mut self, media: &MediaRef, target: &str, cx: &mut Context<Self>) {
        let (served, generation) = self.player_ctl.supersede_previous();
        if let Some(handle) = served {
            handle.close();
        }
        // Superseding the previous session: its remux output is done.
        self.player_ctl.cleanup_tracked_remux();
        self.record_outgoing_session_facts(cx);
        self.player_ctl.player_media = Some(media.clone());
        self.player_ctl.player_completed = false;
        self.player_ctl.player_session_started_at = None;
        let (volume, muted, speed, _audio_track, subtitle_size, subtitle_delay) =
            seeded_player_prefs(&self.settings_ctl.settings);
        let (has_next_episode, has_prev_episode) = self.episode_nav_flags_for(media);
        self.player_ctl.player_rate = speed;
        self.player_state = PlayerUiState {
            title: media.title.clone(),
            buffering: true,
            subtitle_offset_secs: subtitle_delay,
            subtitle_size_percent: subtitle_size,
            volume,
            muted,
            speed,
            has_next_episode,
            has_prev_episode,
            ..PlayerUiState::default()
        };
        self.page = Page::Player;
        self.set_status(format!(
            "Preparing “{}” for the built-in player…",
            media.title
        ));
        cx.notify();
        let media = media.clone();
        let target = target.to_string();
        let path = std::path::PathBuf::from(&target);
        let mode = self.settings_ctl.settings.playback_mode;
        let task = cx.spawn(async move |this, cx| {
            // Probe alongside the remux attempt (the remux re-probes
            // internally before running `ffmpeg`) so a failure can be
            // re-decided with the precise codec reason below.
            let (probe, result, chapters) = cx
                .background_spawn(async move {
                    let probe = remux_service::probe_codecs(&path);
                    let result = remux_service::remux_local_file(&path);
                    // Chapters of the ORIGINAL file (issue #67):
                    // the copy-remux preserves timing, so these
                    // starts/titles apply verbatim to the remuxed
                    // MP4 session that opens below.
                    let chapters = remux_service::probe_chapters(&path);
                    (probe, result, chapters)
                })
                .await;
            let _ = this.update_in(cx, move |view, window, cx| {
                if !serve_generation_is_current(generation, view.player_ctl.serve_generation) {
                    // Stale completion (player closed / superseded
                    // while `ffmpeg` ran): nobody will play this
                    // output, so delete it instead of leaking a
                    // full copy under `playr-remux/`.
                    if let Ok(mp4_path) = result {
                        remux_service::cleanup_remux_output(&mp4_path);
                    }
                    return;
                }
                match result {
                    Ok(mp4_path) => {
                        tracing::debug!(
                            "remuxed local file to {} for “{}”",
                            mp4_path.display(),
                            media.title
                        );
                        // Track the output so `close_player` (and
                        // superseding plays) delete it when this
                        // session ends instead of leaking it.
                        view.player_ctl.cleanup_tracked_remux();
                        view.player_ctl.remuxed_player_path = Some(mp4_path.clone());
                        let source_url = file_url_for_path(&mp4_path.to_string_lossy());
                        view.open_embedded_player_url(
                            &media,
                            &source_url,
                            None,
                            None,
                            None,
                            window,
                            cx,
                        );
                        // Attach the original file's chapters
                        // (issue #67) when the session actually
                        // opened; a failed build already presented
                        // the failure page with a reset state.
                        if view.player_state.can_embed {
                            view.player_state.chapters = chapter_uis(chapters);
                        }
                    }
                    Err(error) => {
                        tracing::warn!(
                            "local remux failed for “{}” ({target}): {error}",
                            media.title
                        );
                        // Probe-ineligible files are re-decided with
                        // the probed codecs (precise reason text);
                        // anything else (no probe, or eligible codecs
                        // but `ffmpeg` failed) keeps the detailed
                        // remux error. Either way: offer/failure
                        // page only, never an automatic external
                        // launch.
                        let handled = probe.as_ref().is_ok_and(|probe| {
                            // assessment.plan is RemuxCandidate for
                            // this target, as hardcoded before; its
                            // compat/reason carry the same probed
                            // verdict `decide` re-derives below.
                            let assessment = assess(&target, Some(probe));
                            view.apply_decision(
                                &media,
                                decide(mode, assessment.plan, Some(probe), None),
                                cx,
                            )
                        });
                        if !handled {
                            let detail = error.to_string();
                            let note = not_embeddable_note(&target, Some(&detail));
                            let offer = mode.allows_fallback_offer();
                            view.show_not_embeddable(&media, note, offer, cx);
                        }
                    }
                }
            });
        });
        self.tasks.push(task);
    }

    /// Common serve machinery: close any live session, bump the
    /// generation, run `start` to produce an outcome on the channel,
    /// then play/fail from it when it arrives.
    #[allow(
        clippy::too_many_lines,
        reason = "one linear serve-outcome dispatch (playing/external/failure presentations)"
    )]
    fn begin_serve(
        &mut self,
        media: &MediaRef,
        cx: &mut Context<Self>,
        status: String,
        start: impl FnOnce(mpsc::Sender<playback_service::ServeOutcome>) + Send + 'static,
    ) {
        self.record_outgoing_session_facts(cx);
        let (served, generation) = self.player_ctl.supersede_previous();
        if let Some(handle) = served {
            handle.close();
        }
        // Superseding the previous session: its remux output is done.
        self.player_ctl.cleanup_tracked_remux();
        self.set_status(status);
        cx.notify();
        let (tx, rx) = mpsc::channel::<playback_service::ServeOutcome>();
        start(tx);
        let media = media.clone();
        let mode = self.settings_ctl.settings.playback_mode;
        let task = cx.spawn(async move |this, cx| {
            let outcome = cx.background_spawn(async move { rx.recv() }).await;
            let _ = this.update_in(cx, move |view, window, cx| {
                if !serve_generation_is_current(generation, view.player_ctl.serve_generation) {
                    return; // stale; dropping `outcome` closes any session
                }
                match outcome {
                    Ok(playback_service::ServeOutcome::Serving {
                        url,
                        close,
                        subtitle_path,
                        subtitle_lang,
                        subtitle_error,
                        live_stats,
                        ..
                    }) => {
                        // Served URLs are unprobed: a `.mp4` here is
                        // `Unchecked`, not verified `Embeddable`, but
                        // still takes the integrated path below
                        // exactly as a lexical `Direct` plan did.
                        let assessment = assess(&url, None);
                        let plan = assessment.plan;
                        tracing::debug!(
                            "serving {url} compat={:?} container={:?} plan={plan:?} for “{}”",
                            assessment.compat,
                            assessment.container,
                            media.title
                        );
                        match plan {
                            EmbedPlan::Direct => {
                                view.player_ctl.install_served_session(close, live_stats);
                                let subtitle_track = subtitle_path.as_ref().map(|path| {
                                    stream_format_service::SubtitleTrack {
                                        src: file_url_for_path(&path.to_string_lossy()),
                                        lang: subtitle_lang.clone(),
                                        label: subtitle_lang.clone(),
                                        // Seeded subtitle size (issue #55).
                                        size_percent: settings_service::sanitize_subtitle_size(
                                            view.settings_ctl.settings.subtitle_size,
                                        ),
                                    }
                                });
                                view.open_embedded_player_url(
                                    &media,
                                    &url,
                                    subtitle_track,
                                    subtitle_lang,
                                    subtitle_error,
                                    window,
                                    cx,
                                );
                            }
                            // Served files are not remuxed (they may
                            // only be partly streamed); `decide`
                            // turns the plan into a fallback offer /
                            // integrated-failure page — never a
                            // silent external launch. A
                            // RemuxCandidate decision cannot be
                            // acted on for a served stream, so it is
                            // presented as an unsupported container.
                            // The session is closed first.
                            EmbedPlan::RemuxCandidate
                            | EmbedPlan::ExternalOnly
                            | EmbedPlan::Unknown => {
                                drop(close);
                                let decision = decide(mode, plan, None, None);
                                if !view.apply_decision(&media, decision, cx) {
                                    view.show_reason(
                                        &media,
                                        FallbackReason::UnsupportedContainer(
                                            "this container".to_string(),
                                        ),
                                        mode,
                                        cx,
                                    );
                                }
                            }
                        }
                    }
                    Ok(playback_service::ServeOutcome::ExternalOnly { url, .. }) => {
                        tracing::debug!("serve external-only {url} for “{}”", media.title);
                        // Every workable hit was external-only (the
                        // backend already closed the session, so the
                        // URL is not live): `decide` the served plan
                        // into an offer/failure page — never a
                        // silent external launch, and never
                        // PlayIntegrated for a dead URL.
                        let plan = assess(&url, None).plan;
                        let decision = decide(mode, plan, None, None);
                        if !view.apply_decision(&media, decision, cx) {
                            view.show_reason(
                                &media,
                                FallbackReason::UnsupportedContainer("this container".to_string()),
                                mode,
                                cx,
                            );
                        }
                    }
                    Ok(playback_service::ServeOutcome::Failed { error, .. }) => {
                        tracing::warn!("serve failed for “{}”: {error}", media.title);
                        view.set_status_error(format!("Couldn’t start “{}”: {error}", media.title));
                        cx.notify();
                    }
                    Err(_) => {
                        view.set_status_error(format!(
                            "Torrent engine stopped before “{}” was ready",
                            media.title
                        ));
                        cx.notify();
                    }
                }
            });
        });
        self.tasks.push(task);
    }

    /// Open the in-app WebView player for an embeddable target.
    /// A local remux-candidate file takes the background-remux path
    /// and any other non-direct local target the not-embeddable
    /// page, so this entry point never builds player `HTML` for a
    /// container a browser cannot decode. A local `Direct` file
    /// opens optimistically (like an unprobed remote source) and its
    /// codec probe runs in the background — see
    /// [`Self::start_local_direct_probe`].
    fn open_embedded_player(
        &mut self,
        media: &MediaRef,
        target: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Superseding the previous session: its remux output is done
        // (the remux-success path calls `open_embedded_player_url`
        // directly and tracks its own output instead).
        self.player_ctl.cleanup_tracked_remux();
        // This entry funnel covers every direct integrated play
        // (local and remote alike), so bump the shared serve
        // generation here: any background completion still in flight
        // for the previous session (serve, remux, or a local Direct
        // probe) becomes a stale no-op. Served/remuxed plays bump in
        // their own starters (`begin_serve`/`start_local_remux`),
        // and every player-page presentation or close bumps too, so
        // no session-start path leaves the generation untouched.
        self.player_ctl.serve_generation = self.player_ctl.serve_generation.saturating_add(1);
        let mut local_direct_generation: Option<u64> = None;
        if library_service::classify(target) == TargetKind::LocalFile {
            // Lexical plan first (unprobed): only a `Direct` plan
            // earns the background codec probe below, as before.
            let assessment = assess(target, None);
            match assessment.plan {
                EmbedPlan::RemuxCandidate => {
                    self.start_local_remux(media, target, cx);
                    return;
                }
                EmbedPlan::ExternalOnly | EmbedPlan::Unknown => {
                    let mode = self.settings_ctl.settings.playback_mode;
                    let decision = decide(mode, assessment.plan, None, None);
                    if !self.apply_decision(media, decision, cx) {
                        self.show_reason(
                            media,
                            FallbackReason::UnsupportedContainer("this container".to_string()),
                            mode,
                            cx,
                        );
                    }
                    return;
                }
                EmbedPlan::Direct => {
                    // The container is embeddable, but its codecs may
                    // not be (e.g. an `.mp4` carrying HEVC): integrated
                    // playback then degrades to audio-only/black
                    // instead of a media error. The probe that routes
                    // browser-undecodable codecs to the offer/failure
                    // page now runs in the background after the player
                    // opens (never on the UI thread); a failed probe
                    // (no ffprobe) still proceeds as before.
                    local_direct_generation = Some(self.player_ctl.serve_generation);
                }
            }
        }
        let source_url = if library_service::classify(target) == TargetKind::LocalFile {
            file_url_for_path(target)
        } else {
            target.to_string()
        };
        self.open_embedded_player_url(media, &source_url, None, None, None, window, cx);
        if let Some(generation) = local_direct_generation {
            self.start_local_direct_probe(media, target, generation, cx);
        }
    }

    /// Probe a local `Direct` file's codecs off the UI thread and
    /// reconcile with the optimistically opened player.
    ///
    /// Mirrors [`Self::start_local_remux`]'s background pattern,
    /// minus the remux: `probe_codecs` (the `ffprobe`/`ffmpeg`
    /// subprocesses) runs via `cx.background_spawn`, and the landing
    /// completion is discarded unless the shared serve generation is
    /// still the one captured when this session opened (the player
    /// was closed, or another play/presentation superseded it
    /// meanwhile). When the generation still matches and
    /// `assess(target, Some(probe))` is `ExternalOnly` with a reason,
    /// the player transitions to the exact not-embeddable/offer page
    /// the former synchronous probe produced (`show_reason` with the
    /// assess reason). Eligible codecs and probe failure leave the
    /// already-open player untouched — the former sync fall-through
    /// outcomes, with runtime media-error detection as backstop.
    /// Resume is unaffected: `pending_resume_secs` was already set by
    /// `open_embedded_player_url` and still applies via polling.
    fn start_local_direct_probe(
        &mut self,
        media: &MediaRef,
        target: &str,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        let media = media.clone();
        let target = target.to_string();
        let path = std::path::PathBuf::from(&target);
        let mode = self.settings_ctl.settings.playback_mode;
        let task = cx.spawn(async move |this, cx| {
            // Codecs (existing reconciliation) plus chapters
            // (issue #67) in the same background pass: one extra
            // `ffprobe -show_chapters` spawn, best-effort empty.
            let (probe, chapters) = cx
                .background_spawn(async move {
                    let probe = remux_service::probe_codecs(&path);
                    let chapters = remux_service::probe_chapters(&path);
                    (probe, chapters)
                })
                .await;
            let _ = this.update(cx, move |view, cx| {
                if !serve_generation_is_current(generation, view.player_ctl.serve_generation) {
                    return; // stale; a newer session owns the player page
                }
                if let Some(reason) = probed_direct_external_reason(&target, probe.ok().as_ref())
                {
                    tracing::debug!(
                        "probed local file “{}” is not browser-decodable ({target}); showing the fallback offer",
                        media.title
                    );
                    view.show_reason(&media, reason, mode, cx);
                } else {
                    // Eligible codecs or a failed probe: the optimistic
                    // player is already playing it; leave it alone —
                    // except for attaching any probed chapters
                    // (issue #67; empty = no chapter UI, unchanged).
                    if view.player_state.can_embed {
                        view.player_state.chapters = chapter_uis(chapters);
                        cx.notify();
                    }
                }
            });
        });
        self.tasks.push(task);
    }

    /// Open the in-app WebView player for a ready-to-load source URL,
    /// optionally with a subtitle track (torrent-serve plays) and/or
    /// a non-fatal subtitle failure note (shown in the control bar
    /// and status while playback continues without subtitles).
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "the subtitle track/lang/note triple is threaded verbatim from the serve outcome; one linear session-start tail"
    )]
    fn open_embedded_player_url(
        &mut self,
        media: &MediaRef,
        source_url: &str,
        subtitle_track: Option<stream_format_service::SubtitleTrack>,
        subtitle_lang: Option<String>,
        subtitle_error: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let html = stream_format_service::build_embed_html_with_subtitles(
            &media.title,
            source_url,
            stream_format_service::mime_for(source_url),
            subtitle_track.as_ref(),
        );
        // Unique per play (pid+nanos+counter, issue #17) so concurrent
        // instances — and a symlink pre-planted at a predicted pid-only
        // name — can never be followed/truncated; written `create_new`.
        // The previous play's HTML is deleted once this write lands
        // (tracked like `remuxed_player_path`), so unique names do not
        // leak one file per play.
        let html_path = player_html_path();
        if let Err(error) = write_player_html(&html_path, &html) {
            self.set_status_error(format!("Couldn’t prepare embedded player: {error}"));
            cx.notify();
            return;
        }
        if let Some(previous) = self
            .player_ctl
            .tracked_player_html_path
            .replace(html_path.clone())
        {
            let _ = std::fs::remove_file(previous);
        }
        let file_url = file_url_for_path(&html_path.to_string_lossy());
        if let Some(existing) = &self.player_ctl.player_webview {
            existing.update(cx, |view, _| {
                view.load_url(&file_url);
            });
        } else {
            // Fresh WebView: fresh IPC channel. The handler owns the
            // sender for the WebView's lifetime; dropping the
            // WebView (close_player) drops the sender, which ends
            // the drain task below. The reuse branch above keeps
            // the original handler/channel untouched.
            let (ipc_tx, ipc_rx) = mpsc::channel::<String>();
            let builder = wry::WebViewBuilder::new()
                .with_autoplay(true)
                .with_url(file_url)
                .with_ipc_handler(move |request| {
                    tracing::info!("ipc message={:?}", request.body());
                    let _ = ipc_tx.send(request.body().clone());
                });
            match gpui_webview::WebView::build(builder, window, cx) {
                Ok(webview) => {
                    tracing::error!("embedded WebView ready");
                    self.player_ctl.webview_build_outcome =
                        diagnostics_service::WebViewBuildOutcome::BuiltOk;
                    self.player_ctl.player_ipc_rx =
                        Some(std::sync::Arc::new(std::sync::Mutex::new(ipc_rx)));
                    self.player_ctl.player_webview = Some(cx.new(|_| webview));
                    self.library_ctl.set_duplicate_hash_playback_blocked(true);
                }
                Err(error) => {
                    tracing::error!("embedded WebView build failed: {error}");
                    if let Some(handle) = self.player_ctl.served_player.take() {
                        handle.close();
                    }
                    self.player_ctl.served_live_stats = None;
                    self.player_ctl.webview_build_outcome =
                        diagnostics_service::WebViewBuildOutcome::Failed(error.to_string());
                    // Decoder-init failure: the integrated player
                    // could not even start. Present the
                    // fallback-offer page (the explicit external
                    // button) in IntegratedFallback mode, or the
                    // buttonless integrated-failure page in
                    // IntegratedOnly mode — never a silent external
                    // launch. AlwaysExternal never reaches the
                    // embedded path; keep its explicit meaning.
                    let mode = self.settings_ctl.settings.playback_mode;
                    if mode == PlaybackMode::AlwaysExternal {
                        self.play_external(media, cx);
                    } else {
                        self.set_status_error(format!("Embedded player unavailable ({error})"));
                        self.show_reason(media, FallbackReason::DecoderInitFailed, mode, cx);
                    }
                    return;
                }
            }
        }
        // A superseding play (autoplay-next, Next/Prev, a fresh play
        // started over a live session) ends the previous session:
        // record its playback facts and persist its volume/mute
        // choices before reseeding, exactly as `close_player` does
        // (issues #53/#73; the completion latch is still set here —
        // it clears in the tail below). No-ops without a previous
        // session.
        self.record_outgoing_session_facts(cx);
        self.persist_player_volume_muted();
        self.player_ctl.player_media = Some(media.clone());
        let subtitle_available = subtitle_track.is_some();
        let (volume, muted, speed, audio_track, subtitle_size, subtitle_delay) =
            seeded_player_prefs(&self.settings_ctl.settings);
        let (has_next_episode, has_prev_episode) = self.episode_nav_flags_for(media);
        self.player_state = PlayerUiState {
            title: media.title.clone(),
            can_embed: true,
            external_allowed: self.settings_ctl.settings.playback_mode
                != PlaybackMode::IntegratedOnly,
            buffering: true,
            subtitle_available,
            subtitle_note: subtitle_error.clone(),
            subtitle_offset_secs: subtitle_delay,
            subtitle_size_percent: subtitle_size,
            volume,
            muted,
            speed,
            has_next_episode,
            has_prev_episode,
            ..PlayerUiState::default()
        };
        // Saved resume position for this title/episode, applied by the
        // polling loop once a positive duration arrives (see
        // `pending_resume_secs`). The lookup is a synchronous read +
        // parse of the small history JSON (a few KB), acceptable on
        // the UI thread here like the settings load; positions of 3s
        // or less already come back as `None`, and the filter repeats
        // the guard in case that ever changes. Positions beyond
        // `u32::MAX` seconds are ignored rather than wrapping.
        let pending_resume =
            history_service::resume_position_secs(&media.title, media.episode_label.as_deref())
                .filter(|secs| *secs > 3)
                .and_then(|secs| u32::try_from(secs).ok().map(f64::from));
        self.player_ctl.finish_embedded_start(
            audio_track.is_some(),
            subtitle_lang,
            speed,
            pending_resume,
        );
        if let Some(note) = &subtitle_error {
            tracing::warn!("subtitles unavailable for “{}”: {note}", media.title);
            self.set_status_error(format!("Subtitles unavailable: {note}"));
        }
        self.page = Page::Player;
        // Root track_focus handle must hold GPUI focus for
        // PLAYER_CONTEXT keys (space/arrows/f/m/escape) to dispatch;
        // otherwise they only work after chrome takes focus.
        self.focus.focus(window, cx);
        // Verified-list flags are seeded above from the loaded list
        // when available; otherwise resolve them in the background
        // (issue #36) — unknown stays hidden until verified.
        self.maybe_spawn_episode_nav_flag_resolve(cx);
        self.start_player_polling(cx);
        self.start_player_ipc_task(cx);
        cx.notify();
    }

    /// Evaluate JavaScript in the embedded player (no-op without one).
    fn eval_player_js(&self, cx: &mut App, js: &str) {
        if let Some(webview) = &self.player_ctl.player_webview {
            let js = js.to_string();
            webview.update(cx, |view, _| {
                let _ = view.raw().evaluate_script(&js);
            });
        }
    }

    /// Drop the embedded player entirely, ending the session (history
    /// recorded per [`close_player_should_record_history`]).
    ///
    /// This is the *only* place the `WebView` entity is dropped while
    /// a session exists. Navigation away from the Player page no
    /// longer calls it when a session is live (issue #34): the mini-
    /// player keeps the same entity mounted every frame (full-size
    /// on the Player page, mini box in the root strip elsewhere —
    /// see [`mini_player_should_show`]), because a `WebView` element
    /// simply omitted from the tree never gets gpui-webview's
    /// prepaint and would leave its last native child surface on
    /// screen over the new page (Windows). Dropping the entity here
    /// hides that surface via `WebView::drop`.
    fn close_player(&mut self, cx: &mut Context<Self>) {
        // Persist this session's volume/muted before any reset
        // (issue #36; speed is persisted on cycle instead — see
        // `persist_playback_speed` — because the speed button is the
        // only speed changer and can save immediately, while volume
        // also changes page-side and is only final here).
        self.persist_player_volume_muted();
        self.record_session_facts(cx);
        let served = self
            .player_ctl
            .reset_session(self.settings_ctl.settings.playback_speed);
        if let Some(handle) = served {
            handle.close();
        }
        self.library_ctl.set_duplicate_hash_playback_blocked(false);
        self.player_ctl.cleanup_tracked_remux();
        self.player_ctl.cleanup_tracked_player_html();
        self.player_state = PlayerUiState::default();
    }

    /// Record this embedded session's history row + playback facts
    /// (#53) — the shared tail of `close_player` and of every
    /// superseding play (#73), so the two paths cannot drift. The
    /// played `MediaRef` is authoritative for title + episode label
    /// (every path that sets `player_state.title` copies it from
    /// `media.title`), so episode plays record under the clean series
    /// title with their own season/episode coordinates.
    fn record_session_facts(&mut self, cx: &mut Context<Self>) {
        self.record_facts_inner(cx, false);
    }

    /// Record the outgoing session's facts before a superseding play
    /// overwrites media/state. No-op unless an embedded session
    /// actually began (see `should_record_outgoing_facts`).
    fn record_outgoing_session_facts(&mut self, cx: &mut Context<Self>) {
        self.record_facts_inner(cx, true);
    }

    fn record_facts_inner(&mut self, cx: &mut Context<Self>, superseding: bool) {
        if self.profiles_ctl.profile_boot_error.is_some() {
            return;
        }
        if !self
            .player_ctl
            .is_recordable(&self.player_state, superseding)
        {
            return;
        }
        let Some(facts) = self
            .player_ctl
            .session_facts(&self.player_state, Instant::now())
        else {
            return;
        };
        let task = cx.spawn(async move |this, cx| {
            cx.background_spawn(async move {
                history_service::record_play_with_facts(
                    &facts.title,
                    facts.episode_label.as_deref(),
                    facts.position,
                    facts.tmdb_id.as_deref(),
                    &facts.genres,
                    facts.subtitle_pref,
                    facts.facts,
                );
            })
            .await;
            let _ = this.update(cx, |view, cx| {
                view.history_ctl.history_state = LoadState::Loading;
                view.load_history(cx);
            });
        });
        self.tasks.push(task);
    }

    /// `(has_next, has_prev)` for `media` from the already-loaded
    /// verified episode list (issue #36); `(false, false)` for movies,
    /// label-less plays, target-less series, or when no verified list
    /// for the series is loaded (the background resolve may fill the
    /// flags in after session start — see
    /// [`Self::maybe_spawn_episode_nav_flag_resolve`]).
    fn episode_nav_flags_for(&self, media: &MediaRef) -> (bool, bool) {
        if media.play_target.is_none() {
            return (false, false);
        }
        let Some(coords) = autoplay_episode_coords(media) else {
            return (false, false);
        };
        loaded_series_for(
            &self.details_ctl.episodes_state,
            self.details_ctl.selected.as_ref(),
            media,
        )
        .map_or((false, false), |series| {
            episode_nav_flags_from_list(series, coords.0, coords.1)
        })
    }

    /// Save the in-memory settings, logging (never surfacing) a
    /// failure: playback-pref persistence must not interrupt play.
    fn save_player_settings_quiet(&self) {
        if self.profiles_ctl.profile_boot_error.is_some() {
            return; // issue #51: blocked boot writes no settings
        }
        if let Err(error) = settings_service::save(&self.settings_ctl.settings) {
            tracing::warn!("could not persist playback prefs: {error}");
        }
    }

    /// Persist the current session's volume/muted (issue #36).
    ///
    /// Persistence points, documented choice: volume/muted are saved
    /// when a session ends — `close_player`, and the superseding
    /// `open_embedded_player_url` reseeding (autoplay-next/Next/Prev
    /// start the next episode without an intervening close) — because
    /// volume also changes page-side (bridge `m` key, snapshot
    /// reconciled) and only the final UI state is authoritative.
    /// Speed instead saves on every CycleSpeed press (the button is
    /// its only changer), in [`Self::persist_playback_speed`]. No-op
    /// without a live session (`player_media`), so a stray close can
    /// never overwrite stored prefs with idle defaults.
    fn persist_player_volume_muted(&mut self) {
        if self.player_ctl.player_media.is_none() {
            return;
        }
        let (volume, muted) = (self.player_state.volume, self.player_state.muted);
        self.settings_ctl.apply_volume_muted(volume, muted);
        self.save_player_settings_quiet();
    }

    /// Persist a newly cycled playback speed (issue #36): immediate,
    /// on the CycleSpeed press (see [`Self::persist_player_volume_muted`]
    /// for why speed differs from volume/muted).
    fn persist_playback_speed(&mut self, speed: f32) {
        self.settings_ctl.apply_playback_speed(speed);
        self.save_player_settings_quiet();
    }

    /// Persist a newly chosen subtitle size/delay or audio track
    /// (issue #55): immediate, on the explicit player change only
    /// (mirroring [`Self::persist_playback_speed`]), never
    /// speculatively on session open. The per-title subtitle-pref
    /// intent flag is set by the command handlers, unchanged.
    fn persist_subtitle_size(&mut self, size: u32) {
        self.settings_ctl.apply_subtitle_size_pref(size);
        self.save_player_settings_quiet();
    }

    fn persist_subtitle_delay(&mut self, delay: f64) {
        self.settings_ctl.apply_subtitle_delay_pref(delay);
        self.save_player_settings_quiet();
    }

    fn persist_audio_track(&mut self, index: usize) {
        self.settings_ctl.apply_audio_track_pref(index);
        self.save_player_settings_quiet();
    }

    /// Persist the active Explore/Library filter set (issue #61) into
    /// settings and save quietly. Called from the filter-bar handler
    /// only — never per search-within keystroke (the query rides
    /// along on the next bar change). While PIN-locked or
    /// boot-blocked this writes nothing at all (issue #58/#51):
    /// no filter state persists behind the gate.
    fn persist_catalog_filters(&mut self) {
        if self.profiles_ctl.pin_gate.is_some() || self.profiles_ctl.profile_boot_error.is_some() {
            return;
        }
        self.settings_ctl
            .apply_catalog_filters(&self.explore_ctl.catalog_filters);
        self.save_player_settings_quiet();
    }

    /// Save `filters` as a named preset in settings (issue #61),
    /// guarded exactly like [`persist_catalog_filters`](Self::persist_catalog_filters).
    fn persist_filter_preset(&mut self, name: &str, filters: CatalogFilters) {
        if self.profiles_ctl.pin_gate.is_some() || self.profiles_ctl.profile_boot_error.is_some() {
            return;
        }
        if self.settings_ctl.apply_filter_preset(name, filters) {
            self.save_player_settings_quiet();
        }
    }

    /// Delete a named preset from settings (issue #61), guarded
    /// exactly like [`persist_catalog_filters`](Self::persist_catalog_filters).
    fn remove_filter_preset_by_name(&mut self, name: &str) {
        if self.profiles_ctl.pin_gate.is_some() || self.profiles_ctl.profile_boot_error.is_some() {
            return;
        }
        if remove_filter_preset(&mut self.settings_ctl.settings.filter_presets, name) {
            self.save_player_settings_quiet();
        }
    }

    /// Enter in the preset-name field (issue #61): snapshot the
    /// current Explore/Library filter set under the typed name and
    /// clear the field. Blank names change nothing (the pure upsert
    /// rejects them); the field is cleared either way.
    fn submit_filter_preset_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = Self::raw_input_value(&self.explore_ctl.filter_preset_name.clone(), cx);
        let filters = self.explore_ctl.catalog_filters.clone();
        self.persist_filter_preset(&name, filters);
        Self::clear_input(&self.explore_ctl.filter_preset_name.clone(), window, cx);
        cx.notify();
    }

    /// Resolve verified episode-nav flags in the background when the
    /// loaded list could not seed them (issue #36): one TVMaze fetch
    /// via [`episode_service::episode_neighbors`], guarded by the
    /// serve generation and the session's media/coords so a stale
    /// completion never flags buttons for a newer play. Failures and
    /// `Ok` nones simply leave the buttons hidden.
    fn maybe_spawn_episode_nav_flag_resolve(&mut self, cx: &mut Context<Self>) {
        let Some(media) = self.player_ctl.player_media.clone() else {
            return;
        };
        if media.play_target.is_none() {
            return;
        }
        let Some(coords) = autoplay_episode_coords(&media) else {
            return;
        };
        if loaded_series_for(
            &self.details_ctl.episodes_state,
            self.details_ctl.selected.as_ref(),
            &media,
        )
        .is_some()
        {
            return;
        }
        let generation = self.player_ctl.serve_generation;
        let title = media.title.clone();
        let (season, episode) = coords;
        let task = cx.spawn(async move |this, cx| {
            let bg_title = title.clone();
            let resolved = cx
                .background_spawn(async move {
                    episode_service::episode_neighbors(&bg_title, season, episode)
                })
                .await;
            let _ = this.update(cx, move |view, cx| {
                // No page gate (issue #34): the generation + media
                // identity checks below already scope this to the
                // live session, and the mini-player's episode
                // buttons need the flags while browsing too.
                if !serve_generation_is_current(generation, view.player_ctl.serve_generation) {
                    return;
                }
                let Some(current) = view.player_ctl.player_media.as_ref() else {
                    return;
                };
                if current.title != title
                    || autoplay_episode_coords(current) != Some((season, episode))
                {
                    return;
                }
                if let Ok((next, prev)) = resolved {
                    view.player_state.has_next_episode = next.is_some();
                    view.player_state.has_prev_episode = prev.is_some();
                    cx.notify();
                }
            });
        });
        self.tasks.push(task);
    }

    /// Play the verified next (`next == true`) or previous episode
    /// (issue #36), mirroring [`Self::maybe_autoplay_next_episode`]'s
    /// verified-only resolution: the loaded list when it matches the
    /// series, else [`episode_service::episode_neighbors`] in the
    /// background. The neighbour ref is built by
    /// [`autoplay_episode_media_ref`] (clean title + `SxxExx` label +
    /// `sxxexx` play target, as in details' episode rows). No verified
    /// neighbour (final/first episode, unknown show, fetch error)
    /// keeps the current play and notes it in the status line.
    fn navigate_episode(&mut self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(media) = self.player_ctl.player_media.clone() else {
            return;
        };
        let Some(coords) = autoplay_episode_coords(&media) else {
            return;
        };
        if media.play_target.is_none() {
            return;
        }
        let direction = if next { "next" } else { "previous" };
        match self.details_ctl.loaded_neighbour(&media, next) {
            LoadedNeighbour::Neighbour(neighbour) => {
                self.play_media(&neighbour, window, cx);
                return;
            }
            LoadedNeighbour::NoNeighbour => {
                self.set_status(format!(
                    "No {direction} episode listed for “{}”",
                    media.title
                ));
                cx.notify();
                return;
            }
            LoadedNeighbour::NotLoaded => {}
        }
        let generation = self.player_ctl.serve_generation;
        let title = media.title.clone();
        let (season, episode) = coords;
        let task = cx.spawn(async move |this, cx| {
            let bg_title = title.clone();
            let resolved = cx
                .background_spawn(async move {
                    episode_service::episode_neighbors(&bg_title, season, episode)
                })
                .await;
            let _ = this.update_in(cx, move |view, window, cx| {
                if !serve_generation_is_current(generation, view.player_ctl.serve_generation) {
                    return; // stale; a newer session owns the player
                }
                let Some(current) = view.player_ctl.player_media.clone() else {
                    return;
                };
                if current.title != title
                    || autoplay_episode_coords(&current) != Some((season, episode))
                {
                    return;
                }
                let target = match resolved {
                    Ok((next_episode, _prev_episode)) if next => next_episode,
                    Ok((_next_episode, prev_episode)) => prev_episode,
                    Err(_) => None,
                };
                if let Some((target_season, target_episode)) = target {
                    let neighbour =
                        autoplay_episode_media_ref(&current, target_season, target_episode);
                    view.play_media(&neighbour, window, cx);
                } else {
                    view.set_status(format!("No {direction} episode listed for “{title}”"));
                    cx.notify();
                }
            });
        });
        self.tasks.push(task);
    }

    /// Apply a player-page command to the WebView and optimistic UI state.
    #[allow(
        clippy::too_many_lines,
        reason = "one match over every PlayerCommand variant, each arm a few lines"
    )]
    fn handle_player_command(
        &mut self,
        command: PlayerCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        tracing::debug!("player command {command:?}");
        // Host-level debounce (see `PlayerShellState::admit_command`):
        // collapse duplicate deliveries of one physical press (IPC +
        // polling fallback, either order); related commands share a
        // slot, so an Esc that exits fullscreen cannot be immediately
        // followed by a duplicate-delivery Back closing the player.
        if !self.player_ctl.admit_command(&command, Instant::now()) {
            tracing::debug!("debounced duplicate {command:?}");
            return;
        }
        match command {
            PlayerCommand::TogglePlay => {
                let to_play = self.player_state.toggle_play();
                self.eval_player_js(
                    cx,
                    if to_play {
                        "window.__vistora?.play()"
                    } else {
                        "window.__vistora?.pause()"
                    },
                );
            }
            PlayerCommand::SeekTo(secs) => {
                self.eval_player_js(cx, &format!("window.__vistora?.seek({secs:.3})"));
                self.player_state.seek_to(secs);
            }
            PlayerCommand::SeekDrag(event) => {
                if let Some(secs) = apply_seek_drag(&mut self.player_state, event) {
                    self.eval_player_js(cx, &format!("window.__vistora?.seek({secs:.3})"));
                }
            }
            PlayerCommand::SetVolume(volume) => {
                self.eval_player_js(cx, &format!("window.__vistora?.setVolume({volume:.3})"));
                self.player_state.apply_volume(volume);
            }
            PlayerCommand::ToggleMute => {
                self.eval_player_js(cx, "window.__vistora?.toggleMute()");
                self.player_state.toggle_mute();
            }
            PlayerCommand::ToggleSubtitles => {
                let enabled = self.player_ctl.toggle_subtitles(&mut self.player_state);
                self.eval_player_js(cx, &format!("window.__vistora?.setSubtitles({enabled})"));
            }
            PlayerCommand::AdjustSubtitleOffset(delta) => {
                let next = self
                    .player_ctl
                    .adjust_subtitle_offset(&mut self.player_state, delta);
                self.eval_player_js(cx, &format!("window.__vistora?.setSubOffset({next:.3})"));
                // Persist the delay default immediately (issue #55).
                self.persist_subtitle_delay(next);
            }
            PlayerCommand::CycleSubtitleSize => {
                let next = self.player_ctl.cycle_subtitle_size(&mut self.player_state);
                self.eval_player_js(cx, &format!("window.__vistora?.setSubSize({next})"));
                // Persist the size default immediately (issue #55).
                self.persist_subtitle_size(next);
            }
            PlayerCommand::CycleSpeed => {
                let next = self.player_ctl.cycle_speed(&mut self.player_state);
                self.eval_player_js(cx, &format!("window.__vistora?.setSpeed({next:.3})"));
                // Speed persists immediately on cycle (issue #36).
                self.persist_playback_speed(next);
            }
            PlayerCommand::CycleAudioTrack => {
                if let Some(index) = self.player_ctl.cycle_audio_track(&mut self.player_state) {
                    self.eval_player_js(
                        cx,
                        &format!("window.__vistora?.selectAudioTrack({index})"),
                    );
                    // Persist the audio preference immediately
                    // (issue #55); a manual cycle also supersedes
                    // any pending seed for this session.
                    self.persist_audio_track(index);
                }
            }
            PlayerCommand::ToggleChapterList => {
                // Issue #67: flips only when probed chapters exist;
                // the button itself renders only then, so this is
                // belt-and-braces for stale command deliveries.
                self.player_state.toggle_chapter_list();
            }
            PlayerCommand::SetLoopA | PlayerCommand::SetLoopB => {
                // Issue #67: markers validate against the current
                // position/duration in the pure setter (B <= A and
                // A >= B rejected unchanged), then mirror to the
                // bridge, which repeats the range on `timeupdate`.
                // A rejected set re-evals the unchanged markers —
                // harmless and keeps bridge/host from drifting.
                let is_b = matches!(command, PlayerCommand::SetLoopB);
                let (a, b) = self.player_state.set_loop_marker(is_b);
                let js = ab_loop_js(a, b);
                self.eval_player_js(cx, &js);
            }
            PlayerCommand::ClearLoop => {
                self.player_state.clear_loop();
                let js = ab_loop_js(None, None);
                self.eval_player_js(cx, &js);
            }
            PlayerCommand::CancelUpNext => self.clear_up_next(),
            PlayerCommand::PlayUpNextNow => self.fire_up_next(window, cx),
            PlayerCommand::NextEpisode => {
                // Issue #67 key gate: episode shortcuts (and the
                // buttons, which only render when verified) fire
                // only when the shell verified that neighbour —
                // never a guessed ±1. Resolution itself stays
                // verified-list-only inside `navigate_episode`.
                if self.player_state.has_next_episode {
                    self.navigate_episode(true, window, cx);
                } else if let Some(media) = &self.player_ctl.player_media {
                    self.set_status(format!("No next episode listed for “{}”", media.title));
                }
            }
            PlayerCommand::PrevEpisode => {
                if self.player_state.has_prev_episode {
                    self.navigate_episode(false, window, cx);
                } else if let Some(media) = &self.player_ctl.player_media {
                    self.set_status(format!("No previous episode listed for “{}”", media.title));
                }
            }
            PlayerCommand::Fullscreen => {
                // OS fullscreen is a full-Player-page layout (the
                // sync in `sync_fullscreen_layout` exits it off-page),
                // so a fullscreen gesture aimed at the mini surface
                // (page double-click/`F` via IPC or polling) expands
                // to the full player instead of flashing fullscreen.
                if !matches!(self.page, Page::Player) && self.player_ctl.player_webview.is_some() {
                    self.page = Page::Player;
                } else {
                    self.set_player_fullscreen(window, !self.player_ctl.player_fullscreen);
                }
            }
            PlayerCommand::Expand => {
                // Mini expand (issue #34): back to the full Player
                // page with the same WebView session untouched — no
                // reload, same position. No-op without a live session.
                if self.player_ctl.player_webview.is_some() {
                    self.page = Page::Player;
                }
            }
            PlayerCommand::Close => {
                // Mini close (issue #34): end the session (history
                // rules unchanged in `close_player`) but STAY on the
                // current page. The #38 return-page navigation is
                // exclusive to the full player's Back/OpenExternal.
                self.close_player(cx);
            }
            PlayerCommand::Back => {
                if self.player_ctl.player_fullscreen {
                    // First Back leaves fullscreen and stays on
                    // the player; a second one leaves the player.
                    self.set_player_fullscreen(window, false);
                } else {
                    let return_page =
                        resolve_player_return_page(self.player_ctl.take_return_page());
                    self.close_player(cx);
                    self.page = return_page;
                }
            }
            PlayerCommand::Escape => {
                // Escape dismisses the Up-Next card first (issue
                // #67), then only exits fullscreen; it never leaves
                // the player (that is the Back button's job). Outside
                // fullscreen/card this is a deliberate no-op.
                if self.player_ctl.up_next_pending.is_some() || self.player_state.up_next.is_some()
                {
                    self.clear_up_next();
                } else if self.player_ctl.player_fullscreen {
                    self.set_player_fullscreen(window, false);
                }
            }
            PlayerCommand::Retry => {
                // Temporary failure only: clear the note, show the
                // spinner again, and re-issue play. The stall counter
                // lives in the polling closure, which detects this
                // cleared note and resets itself — resetting it here
                // is not possible (and not needed once media flows,
                // since any non-empty snapshot resets it too).
                self.player_state.clear_error_for_retry();
                self.eval_player_js(cx, "window.__vistora?.play()");
            }
            PlayerCommand::OpenExternal => {
                // Capture before `close_player` clears `player_media`
                // and resets `player_state`: stash the position for
                // `play_external` to resume from (only when there is a
                // media to launch, so the one-shot value cannot leak
                // into a later fresh play).
                let media = self.player_ctl.player_media.clone();
                self.player_ctl
                    .stash_fallback_position(media.is_some(), self.player_state.position_secs);
                // Tear the integrated session down for *every*
                // session kind (served, local/direct, remuxed, and a
                // latched runtime failure over a live WebView), not
                // just served ones: otherwise the WebView keeps
                // playing (and polling) alongside the external
                // player and the page stays on Player. The position
                // was captured above, before `close_player` resets
                // it, and `play_external` still owns the
                // duplicate-launch guard (set before spawn, cleared
                // on every completion path).
                let has_target = media
                    .as_ref()
                    .is_some_and(|media| media.play_target.is_some());
                if external_handoff_should_close_player(
                    media.is_some(),
                    has_target,
                    self.player_ctl.external_launch_in_progress,
                ) {
                    let return_page =
                        resolve_player_return_page(self.player_ctl.take_return_page());
                    self.close_player(cx);
                    self.page = return_page;
                }
                if let Some(media) = media {
                    self.play_external(&media, cx);
                }
            }
        }
        cx.notify();
    }

    /// Drain page-side IPC messages from the embedded player's
    /// `wry` handler and dispatch them through
    /// [`Self::handle_player_command`] (mirrors the polling task's
    /// `mpsc` + `background_spawn(recv)` pattern). Started once per
    /// WebView creation: the starter `take()`s `player_ipc_rx`, so
    /// on the WebView-reuse path (or any second call) it sees `None`
    /// and spawns nothing. The task ends when the channel closes —
    /// dropping `player_webview` in `close_player` drops the sole
    /// sender in the `wry` handler, `recv` errors, and the loop
    /// breaks. Unknown bodies are debug-logged only (see
    /// [`player_command_for_ipc`]).
    fn start_player_ipc_task(&mut self, cx: &mut Context<Self>) {
        let Some(rx) = self.player_ctl.player_ipc_rx.take() else {
            return;
        };
        let task = cx.spawn(async move |this, cx| {
            loop {
                let rx2 = rx.clone();
                let received = cx
                    .background_spawn(async move {
                        rx2.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .recv()
                    })
                    .await;
                let Ok(body) = received else {
                    break; // channel closed: WebView gone, end task
                };
                let _ =
                    this.update_in(cx, |view, window, cx| match player_command_for_ipc(&body) {
                        Some(command) => {
                            view.player_ctl.note_ipc_command(&command, Instant::now());
                            view.handle_player_command(command, window, cx);
                        }
                        None => {
                            tracing::debug!(body = %body.trim(), "player: unknown ipc message");
                        }
                    });
            }
        });
        self.tasks.push(task);
    }

    /// Poll the embedded player's `state()` snapshot ~every 700ms while
    /// it exists, keeping position/duration/playing UI state truthful.
    ///
    /// Error state machine, driven by the bridge's `error` /
    /// `errorMessage` fields (see `stream_format_service`):
    ///
    /// * Unsupported/decoder codes latch `can_embed = false` with
    ///   `fallback_reason`/`embed_note` set (the external-player
    ///   offer). Once latched, snapshots only update position/
    ///   duration — re-applying them would churn the latched notes
    ///   every tick, and `Retry` is not offered in that state.
    /// * Temporary/unknown codes set `error_note` (Retry panel) and
    ///   stop the spinner; polling continues so a later recovery (or
    ///   the user pressing Retry) is picked up.
    /// * No error but no media at all (`snapshot_is_empty`) for
    ///   [`STALL_POLL_THRESHOLD`] consecutive polls is also a
    ///   temporary failure ("still loading"), never a fallback offer;
    ///   any non-empty snapshot resets the counter and clears the note.
    fn start_player_polling(&mut self, cx: &mut Context<Self>) {
        if self.player_ctl.player_polling {
            return;
        }
        self.player_ctl.player_polling = true;
        let (tx, rx) = mpsc::channel::<String>();
        let rx = std::sync::Arc::new(std::sync::Mutex::new(rx));
        let task = cx.spawn(async move |this, cx| {
            let mut started = false;
            let mut empty_polls: u32 = 0;
            let mut had_error_note = false;
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(700))
                    .await;
                let webview = this
                    .update(cx, |view, cx| {
                        let Some(webview) = view.player_ctl.player_webview.clone() else {
                            view.player_ctl.player_polling = false;
                            return None;
                        };
                        if !started {
                            view.eval_player_js(cx, "window.__vistora?.play()");
                        }
                        Some(webview)
                    })
                    .unwrap_or_default();
                let Some(webview) = webview else {
                    break;
                };
                started = true;
                let txc = tx.clone();
                webview.update(cx, |view, _| {
                    let _ = view.raw().evaluate_script_with_callback(
                        "JSON.stringify(window.__vistora ? window.__vistora.state() : {})",
                        move |json| {
                            let _ = txc.send(json);
                        },
                    );
                });
                let rx2 = rx.clone();
                let received = cx
                    .background_spawn(async move {
                        rx2.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .recv()
                    })
                    .await;
                let Ok(json) = received else {
                    continue;
                };
                let Ok(outer) = serde_json::from_str::<serde_json::Value>(&json) else {
                    continue;
                };
                // `evaluate_script_with_callback` JSON-encodes its result,
                // so a `JSON.stringify(...)` payload arrives double-encoded
                // (a JSON string containing JSON): unwrap one layer.
                let state = match &outer {
                    serde_json::Value::String(inner) => {
                        serde_json::from_str::<serde_json::Value>(inner)
                            .unwrap_or(serde_json::Value::Null)
                    }
                    other => other.clone(),
                };
                let snapshot = parse_player_snapshot(&state);
                let _ = this.update_in(cx, |view, window, cx| {
                    view.handle_polled_player_snapshot(
                        &snapshot,
                        &mut empty_polls,
                        &mut had_error_note,
                        window,
                        cx,
                    );
                });
            }
        });
        self.tasks.push(task);
    }

    /// Apply one polled bridge snapshot inside the polling loop:
    /// reconcile it, execute gesture-fallback commands, run the
    /// autoplay-next completion transition (issue #25), then apply a
    /// pending history resume. Split out of `start_player_polling`
    /// (which has no `Window`) so this `Window`-needing tail lives in
    /// a named method.
    fn handle_polled_player_snapshot(
        &mut self,
        snapshot: &PlayerSnapshot,
        empty_polls: &mut u32,
        had_error_note: &mut bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let generation_before = self.player_ctl.serve_generation;
        let was_completed = self.player_ctl.player_completed;
        // Apply seeded prefs to a fresh page once (issue #36, stage
        // 1 → 2): this snapshot was captured before the apply, so its
        // volume/muted/rate/audio must not reconcile this tick; the
        // next snapshot (stage 2) reflects the applied values and
        // reconciles normally, clearing the stage.
        let prefs_just_applied = self.player_ctl.prefs_apply_pending();
        if prefs_just_applied {
            let volume = self.player_state.volume;
            let muted = self.player_state.muted;
            let speed = self.player_state.speed;
            let subtitle_size = self.player_state.subtitle_size_percent;
            let subtitle_delay = self.player_state.subtitle_offset_secs;
            self.eval_player_js(cx, &format!("window.__vistora?.setVolume({volume:.3})"));
            self.eval_player_js(cx, &format!("window.__vistora?.setSpeed({speed:.3})"));
            // Seeded subtitle defaults (issue #55); bridge calls are
            // safe no-ops when no subtitle track is present.
            self.eval_player_js(
                cx,
                &format!("window.__vistora?.setSubSize({subtitle_size})"),
            );
            self.eval_player_js(
                cx,
                &format!("window.__vistora?.setSubOffset({subtitle_delay:.3})"),
            );
            if muted {
                // The fresh element starts unmuted; one toggle lands it.
                self.eval_player_js(cx, "window.__vistora?.toggleMute()");
            }
            self.player_ctl.mark_prefs_applied();
        }
        // `apply_player_snapshot` has no `Window`, so it
        // returns counter-fallback commands for the
        // caller (which has one) to execute.
        let pending = self.player_ctl.apply_player_snapshot(
            &mut self.player_state,
            snapshot,
            empty_polls,
            had_error_note,
            !prefs_just_applied,
            self.settings_ctl
                .settings
                .playback_mode
                .allows_fallback_offer(),
        );
        self.player_ctl
            .clear_prefs_stage_after_snapshot(prefs_just_applied);
        // Stored audio-track seed (issue #55): apply on the first
        // poll reporting a positive track count, then clear the
        // pending flag whether it applied or the index is out of
        // range for this session. Unknown counts (-1) keep it
        // pending and apply nothing — no UI pretends otherwise.
        if let AudioSeed::Applied(index) = self
            .player_ctl
            .consume_audio_seed(snapshot.audio_count, self.settings_ctl.settings.audio_track)
        {
            self.eval_player_js(cx, &format!("window.__vistora?.selectAudioTrack({index})"));
            self.player_state.audio_active = Some(index);
        }
        for command in pending {
            self.handle_player_command(command, window, cx);
        }
        // Autoplay-next (issue #25): only the false→true
        // completion transition in this snapshot can
        // start an attempt (the consumed-marker inside
        // makes it one-shot per session; see
        // `maybe_autoplay_next_episode`). Runs after the
        // gesture commands above, so an Escape/Back that
        // closed the player wins. The marker clears
        // whenever the latch is false (replay / fresh
        // session), re-arming a later completion.
        self.player_ctl.clear_autoplay_marker_if_not_completed();
        self.maybe_autoplay_next_episode(
            !was_completed && self.player_ctl.player_completed,
            window,
            cx,
        );
        // Up-Next countdown tick (issue #67): after autoplay above
        // (its consumed-marker suppresses re-arming while armed), so
        // an expiry fire bumps the generation and the resume guard
        // below (`generation_before`) correctly skips this snapshot.
        self.tick_up_next(window, cx);
        // Apply a pending history resume once the bridge
        // reports a positive duration (on the first poll
        // the `started` play above may already have fired —
        // that is fine, the seek lands within a poll or
        // two). Near the end (`pos >= d - 5`) the resume is
        // dropped deliberately and playback continues from
        // the beginning. Duration still unknown: keep the
        // pending position for the next poll.
        // Skipped when autoplay just started the next
        // episode (generation changed: this snapshot's
        // duration belongs to the previous episode) and
        // while ended (no resume seek on a finished
        // session; the next session's first poll applies
        // its own resume).
        // Live-session gate instead of a page gate (issue #34): the
        // resume seek is a bridge call on the same single session, so
        // it applies identically from the mini-player strip.
        if self.player_ctl.player_webview.is_some()
            && self.player_state.can_embed
            && !self.player_ctl.player_completed
            && serve_generation_is_current(generation_before, self.player_ctl.serve_generation)
        {
            if let Some(pos) = self.player_ctl.take_resume_seek(snapshot.duration) {
                self.eval_player_js(cx, &format!("window.__vistora?.seek({pos:.3})"));
                self.eval_player_js(cx, "window.__vistora?.play()");
            }
        }
        cx.notify();
    }

    /// Drop any armed Up-Next countdown and its card (issue #67).
    /// Idempotent; called on cancel/Esc, every new play, and close.
    fn clear_up_next(&mut self) {
        self.player_ctl.clear_up_next(&mut self.player_state);
    }

    /// Start (or count down to) a verified next episode (issue #67).
    ///
    /// Callers have already passed the legacy autoplay gates via
    /// [`should_autoplay_next_episode`] and consumed this
    /// generation's one attempt. With a `0s` countdown setting this
    /// is the exact legacy behaviour (consume the latch, play now);
    /// otherwise the play is armed generation-guarded and the poll
    /// tick ([`Self::tick_up_next`]) fires it at the deadline. The
    /// completion latch stays set while counting, so re-polled
    /// `ended=true` snapshots cannot re-arm, and a replay
    /// (`ended=false`) cancels via the tick.
    fn start_up_next(
        &mut self,
        next_media: MediaRef,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.player_ctl.arm_up_next(
            &mut self.player_state,
            &next_media,
            generation,
            self.settings_ctl.settings.autoplay_next_episode,
            self.settings_ctl.settings.autoplay_countdown_secs,
        ) {
            UpNextArm::None => {}
            UpNextArm::PlayNow => self.play_media(&next_media, window, cx),
            UpNextArm::Countdown => cx.notify(),
        }
    }

    /// Fire the armed Up-Next play now (expiry or Play-now): takes
    /// the pending play, clears its card, and routes it through the
    /// normal `play_media` path (moderation/PIN gates included).
    /// Stale-generation pendings are dropped, never played.
    fn fire_up_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(media) = self.player_ctl.fire_up_next(&mut self.player_state) {
            self.play_media(&media, window, cx);
        }
    }

    /// Poll-tick the Up-Next countdown (issue #67): update the
    /// card's remaining seconds, cancel stale/replayed pendings, or
    /// fire at the deadline. Runs after
    /// [`Self::maybe_autoplay_next_episode`] in the poll handler,
    /// whose consumed-marker keeps it from re-arming while a
    /// countdown is pending for this generation.
    fn tick_up_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(media) = self
            .player_ctl
            .tick_up_next(&mut self.player_state, Instant::now())
        {
            self.play_media(&media, window, cx);
        }
    }

    /// Autoplay the next episode after integrated playback ends
    /// (issue #25), called from the polling loop when the
    /// `player_completed` latch transitions false→true.
    ///
    /// Integrated only: `ended` exists only in the embedded bridge's
    /// snapshots, so external-player plays never latch completion
    /// and never reach here — the GUI cannot observe an external
    /// player's end (accepted residual for this slice).
    ///
    /// Verified-list only: the next episode comes from
    /// [`episode_service::next_after_episode`] over the already-loaded
    /// verified TVMaze list when it matches the playing series, else
    /// from [`episode_service::next_episode`] resolved in the
    /// background (TVMaze search + cached episode list +
    /// `next_after` — season rollover included). No episode number is
    /// ever guessed from history (the same verified-list-only rule CLI
    /// `--next` follows since issue #52): no verified next (final
    /// episode, unknown show, fetch error) simply stops with the
    /// completed state intact and no error shown.
    ///
    /// Up-Next countdown (issue #67): a resolved verified next goes
    /// through [`Self::start_up_next`] — played instantly only when
    /// the countdown setting is `0s`, otherwise armed for the
    /// cancelable card. The Player-page gate above is unchanged, so
    /// mini-player completion never arms a countdown (the card is a
    /// Player-page surface; expanding after the end does not re-arm,
    /// exactly as autoplay never fired from the mini strip).
    ///
    /// Loop safety (one autoplay per completion): the attempt is
    /// consumed for the current `serve_generation` before resolving
    /// (`autoplay_consumed_generation`), and the latch is cleared
    /// before the next play starts, whose session start bumps the
    /// generation and resets `ended` state again. Re-polled
    /// `ended=true` snapshots therefore cannot re-trigger.
    fn maybe_autoplay_next_episode(
        &mut self,
        completed_transition: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.settings_ctl.settings.autoplay_next_episode || !completed_transition {
            return;
        }
        if self.page != Page::Player
            || autoplay_generation_consumed(
                self.player_ctl.autoplay_consumed_generation,
                self.player_ctl.serve_generation,
            )
        {
            return;
        }
        let Some(media) = self.player_ctl.player_media.clone() else {
            return;
        };
        let Some(coords) = autoplay_episode_coords(&media) else {
            return;
        };
        // Same playable-source gate as the details Next-up row: the
        // series ref must carry a confirmed `play_target`.
        if media.play_target.is_none() {
            return;
        }
        // Commit to exactly one attempt for this completion/session
        // before any resolution or play, so neither re-polled
        // `ended=true` snapshots nor a stale background completion
        // can start a second one.
        let generation = self.player_ctl.serve_generation;
        self.player_ctl.autoplay_consumed_generation = Some(generation);

        // Fast path: the verified list for this series is already
        // loaded (details page state) — resolve purely, no network.
        if let EpisodesState::Ready(series) = &self.details_ctl.episodes_state {
            let loaded_for_series = series
                .show_name
                .trim()
                .eq_ignore_ascii_case(media.title.trim())
                || self
                    .details_ctl
                    .selected
                    .as_ref()
                    .is_some_and(|selected| selected.title == media.title);
            if loaded_for_series {
                if let Some(next) = episode_service::next_after_episode(series, coords.0, coords.1)
                {
                    if should_autoplay_next_episode(
                        self.settings_ctl.settings.autoplay_next_episode,
                        completed_transition,
                        true,
                        media.play_target.is_some(),
                    ) {
                        // Consume the latch before playing/arm­ing:
                        // the next session's start resets it again,
                        // and a stale `ended=true` poll in between
                        // must not re-fire (issue #67: with a
                        // countdown the latch stays set while armed).
                        let next_media = autoplay_episode_media_ref(&media, next.0, next.1);
                        self.start_up_next(next_media, generation, window, cx);
                    }
                }
                return;
            }
        }

        // Slow path: resolve the verified next episode in the
        // background over the TVMaze list (cached on disk by
        // `tvmaze::episodes`). Never guess S/E+1 from history.
        let title = media.title.clone();
        let (season, episode) = coords;
        let task = cx.spawn(async move |this, cx| {
            let bg_title = title.clone();
            let resolved = cx
                .background_spawn(async move {
                    episode_service::next_episode(&bg_title, season, episode)
                })
                .await;
            let _ = this.update_in(cx, move |view, window, cx| {
                // Stale attempt: a newer session owns the player, or
                // this completion was already consumed/replayed
                // (the polling caller clears the marker when the
                // latch goes false), or playback is no longer ended.
                if !serve_generation_is_current(generation, view.player_ctl.serve_generation)
                    || !autoplay_generation_consumed(
                        view.player_ctl.autoplay_consumed_generation,
                        generation,
                    )
                    || !view.player_ctl.player_completed
                {
                    return;
                }
                let Some(current) = view.player_ctl.player_media.clone() else {
                    return;
                };
                if current.title != title
                    || autoplay_episode_coords(&current) != Some((season, episode))
                {
                    return;
                }
                // Any resolution failure (unknown show, transport)
                // and `Ok(None)` (final listed episode) stop here:
                // completed state stays, no error is shown.
                if let Some(next) = resolved.ok().flatten() {
                    if should_autoplay_next_episode(
                        view.settings_ctl.settings.autoplay_next_episode,
                        true,
                        true,
                        current.play_target.is_some(),
                    ) {
                        let next_media = autoplay_episode_media_ref(&current, next.0, next.1);
                        view.start_up_next(next_media, generation, window, cx);
                    }
                }
            });
        });
        self.tasks.push(task);
    }

    fn play_external(&mut self, media: &MediaRef, cx: &mut Context<Self>) {
        self.record_outgoing_session_facts(cx);
        // Consume the one-shot fallback position first so a blocked or
        // target-less launch cannot leak it into a later fresh play.
        let pending_fallback_position = self.player_ctl.pending_fallback_position.take();
        // Start-position precedence: a mid-playback `OpenExternal`
        // handoff (`pending_fallback_position`, the live embedded
        // position captured before `close_player`) always wins.
        // Fresh plays — AlwaysExternal mode, web-page targets resolved
        // by yt-dlp, and direct files/URLs/magnets, where `run()`
        // passes no start position of its own (`play`/`magnet` get
        // `None`) — resume from history instead, mirroring the
        // embedded player's conversion; `resume_position_secs` already
        // filters positions `<= 3s`, and no history entry yields `None`
        // (beginning). Direct files: `media.title` is the file stem,
        // the same stem-ish title CLI/GUI plays of that file record,
        // so the normalized history match finds it when present.
        //
        // Title targets are the one path where `run()` also resumes
        // internally (`find_with_episode` looks up `hit.title` in
        // history, `> 0` only) — harmless duplication: that arg is
        // emitted by `build_full` before `player_args`, and ours
        // travels as `player_args`, so ours lands later and wins
        // (and carries the `> 3s`/episode-aware filtering). The GUI
        // never passes `--continue`; no near-end guard is possible
        // here (no duration is known), so a near-end resume simply
        // plays the tail in VLC/mpv.
        let start_position = pending_fallback_position.or_else(|| {
            history_service::resume_position_secs(&media.title, media.episode_label.as_deref())
                .and_then(|secs| u32::try_from(secs).ok())
                .map(f64::from)
        });
        // Duplicate-launch guard: a launch is already in flight (e.g.
        // an `OpenExternal` double-click). Status stays untouched.
        if !self.player_ctl.begin_external_launch() {
            return;
        }
        let Some(target) = media.play_target.clone() else {
            self.player_ctl.finish_external_launch();
            self.set_status_error(format!(
                "No playable source confirmed for “{}” yet",
                media.title
            ));
            cx.notify();
            return;
        };
        self.set_status(format!("Playing “{}” in your player…", media.title));
        cx.notify();
        let (tx, rx) = mpsc::channel::<PlaybackEvent>();
        let title = media.title.clone();
        let mut request = PlayRequest::new(target, title);
        request.quality_cap = self.settings_ctl.settings.quality_cap;
        request.player = Some(self.settings_ctl.settings.player.clone());
        request
            .subtitle_lang
            .clone_from(&self.settings_ctl.settings.subtitle_lang);
        request
            .ytdlp_bin
            .clone_from(&self.settings_ctl.settings.ytdlp_bin);
        request
            .vpn_iface
            .clone_from(&self.settings_ctl.settings.vpn_iface);
        // `start_position` above already encodes the precedence
        // (pending fallback > history resume > beginning);
        // `start_args` re-checks finiteness/`> 1.0` downstream.
        request.start_position_secs = start_position;
        playback_service::play(request, move |event| {
            let _ = tx.send(event);
        });
        let task = cx.spawn(async move |this, cx| {
            let event = cx.background_spawn(async move { rx.recv() }).await;
            let _ = this.update(cx, |view, cx| {
                // Cleared on every completion path — success, playback
                // error, and even a dead channel — so the guard can
                // never stick.
                view.player_ctl.finish_external_launch();
                if let Ok(PlaybackEvent::Finished { title, outcome }) = event {
                    if outcome == "Finished" {
                        view.set_status(format!("Finished “{title}”"));
                    } else if outcome.contains("player not found") {
                        view.set_status_error(format!(
                            "Stopped “{title}”: {outcome} Install VLC or choose mpv in Settings."
                        ));
                    } else {
                        view.set_status_error(format!("Stopped “{title}”: {outcome}"));
                    }
                    // The backend recorded history; refresh our snapshot.
                    view.history_ctl.history_state = LoadState::Loading;
                    cx.notify();
                    view.load_history(cx);
                }
            });
        });
        self.tasks.push(task);
    }

    fn on_quit(&mut self, _: &Quit, _window: &mut Window, cx: &mut Context<Self>) {
        self.player_ctl.serve_generation = self.player_ctl.serve_generation.saturating_add(1);
        if let Some(handle) = self.player_ctl.served_player.take() {
            handle.close();
        }
        self.player_ctl.served_live_stats = None;
        self.player_ctl.cleanup_tracked_remux();
        self.player_ctl.cleanup_tracked_player_html();
        cx.quit();
    }

    fn on_toggle_sidebar(
        &mut self,
        _: &ToggleSidebar,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.collapsed = !self.collapsed;
        cx.notify();
    }

    fn on_player_toggle(&mut self, _: &PlayerToggle, window: &mut Window, cx: &mut Context<Self>) {
        self.handle_player_command(PlayerCommand::TogglePlay, window, cx);
    }

    fn on_player_seek_back(
        &mut self,
        _: &PlayerSeekBack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = (self.player_state.position_secs - 10.0).max(0.0);
        self.handle_player_command(PlayerCommand::SeekTo(target), window, cx);
    }

    fn on_player_seek_forward(
        &mut self,
        _: &PlayerSeekForward,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut target = self.player_state.position_secs + 10.0;
        if self.player_state.duration_secs > 0.0 {
            target = target.min(self.player_state.duration_secs);
        }
        self.handle_player_command(PlayerCommand::SeekTo(target), window, cx);
    }

    fn on_player_fullscreen(
        &mut self,
        _: &PlayerFullscreen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_player_command(PlayerCommand::Fullscreen, window, cx);
    }

    fn on_player_mute(&mut self, _: &PlayerMute, window: &mut Window, cx: &mut Context<Self>) {
        self.handle_player_command(PlayerCommand::ToggleMute, window, cx);
    }

    fn on_player_back(&mut self, _: &PlayerBack, window: &mut Window, cx: &mut Context<Self>) {
        // Keyboard Esc: exit fullscreen only — never leave the
        // player (that is the Back button's job).
        self.handle_player_command(PlayerCommand::Escape, window, cx);
    }

    /// ↑ volume (issue #67 GPUI layer): the same `SetVolume`
    /// command the −/+ buttons emit, stepped/clamped by
    /// [`volume_after_step`] (which also unmutes via the handler,
    /// mirroring the bridge's page-local branch).
    fn on_player_volume_up(
        &mut self,
        _: &PlayerVolumeUp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = volume_after_step(self.player_state.volume, 0.1);
        self.handle_player_command(PlayerCommand::SetVolume(target), window, cx);
    }

    /// ↓ volume (issue #67 GPUI layer); see [`Self::on_player_volume_up`].
    fn on_player_volume_down(
        &mut self,
        _: &PlayerVolumeDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = volume_after_step(self.player_state.volume, -0.1);
        self.handle_player_command(PlayerCommand::SetVolume(target), window, cx);
    }

    /// `</>` speed cycle (issue #67 GPUI layer): the existing
    /// `CycleSpeed` handler (bridge `setSpeed` + persisted), so the
    /// GPUI and WebView-focus paths share one cycle/persistence.
    fn on_player_cycle_speed(
        &mut self,
        _: &PlayerCycleSpeed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_player_command(PlayerCommand::CycleSpeed, window, cx);
    }

    /// `n` next episode (issue #67 GPUI layer): gated on the
    /// verified-neighbour flag inside `handle_player_command`.
    fn on_player_next_episode(
        &mut self,
        _: &PlayerNextEpisode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_player_command(PlayerCommand::NextEpisode, window, cx);
    }

    /// `p` previous episode (issue #67 GPUI layer); same gate as next.
    fn on_player_prev_episode(
        &mut self,
        _: &PlayerPrevEpisode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_player_command(PlayerCommand::PrevEpisode, window, cx);
    }

    /// Digit seeks 1-9 (issue #67 GPUI layer): parameterized keys
    /// have no unit action, so they route here (the palette-key
    /// precedent), classified by the same [`player_key_action`]
    /// mapping the bridge mirrors in JS. Guards: Player page only,
    /// palette closed, PIN gate clear (issue #58), no
    /// ctrl/alt/platform/shift modifiers, and the root focus handle
    /// itself must hold focus — digits typed into a search field
    /// while the Player page is up must type, not seek. Only fires
    /// when the duration is known ([`percent_seek_target`]).
    fn on_player_digit_key_down(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.profiles_ctl.pin_gate.is_some()
            || self.palette_ctl.palette.is_open()
            || !matches!(self.page, Page::Player)
        {
            return;
        }
        let modifiers = event.keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform || modifiers.shift {
            return;
        }
        let Some(PlayerKeyAction::Digit(digit)) = player_key_action(&event.keystroke.key) else {
            return;
        };
        if !matches!(window.focused(cx), Some(handle) if handle == self.focus) {
            return;
        }
        let Some(target) = percent_seek_target(digit, self.player_state.duration_secs) else {
            return;
        };
        self.handle_player_command(PlayerCommand::SeekTo(target), window, cx);
        cx.stop_propagation();
    }

    /// Toggle OS fullscreen for the player, recording the change
    /// time. Our flag is authoritative: the platform toggle is an
    /// async request to the window manager whose effect
    /// `is_fullscreen` only reflects after its reply, so reading it
    /// back immediately (the old code) intermittently desynced the
    /// flag and broke Esc-exits-fullscreen.
    fn set_player_fullscreen(&mut self, window: &Window, value: bool) {
        if value == self.player_ctl.player_fullscreen {
            return;
        }
        window.toggle_fullscreen();
        self.player_ctl
            .apply_fullscreen_toggle(value, Instant::now());
    }

    /// Pointer press anywhere in the shell (GPUI receives these
    /// even over the WebView: gpui-webview forwards presses to
    /// GPUI). On the player page, reclaim GPUI focus for the root
    /// handle: gpui-webview's press forwarding gives the page X
    /// focus + GPUI focus to the WebView handle, after which keys
    /// reach neither GPUI dispatch (wrong focus chain) nor,
    /// under XWayland, the web content reliably — Esc/arrows/
    /// space all went dead until GPUI chrome was clicked. Taking
    /// root focus here hands X focus back to the GPUI window
    /// (gpui-webview releases the page when GPUI focus moves), so
    /// PLAYER_CONTEXT bindings receive every key. The page-local
    /// JS handlers (click toggle etc.) still get the native press
    /// on the surface itself; both paths coexist.
    fn on_player_pointer_down(
        &mut self,
        _: &gpui_kit::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page == Page::Player {
            self.focus.focus(window, cx);
        }
    }

    /// GPUI-side pointer activity (moves over chrome; moves over
    /// the WebView surface itself arrive via the bridge idle report
    /// in polling instead). Refreshes the fullscreen chrome timer.
    fn on_pointer_move(
        &mut self,
        event: &gpui_kit::MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.player_ctl.last_mouse_pos == Some(event.position) {
            return;
        }
        self.player_ctl.last_mouse_pos = Some(event.position);
        self.player_ctl.last_pointer_activity = Instant::now();
        if self.player_ctl.player_fullscreen {
            cx.notify();
        }
    }

    /// Sync fullscreen layout state for this frame and compute the
    /// transport-chrome visibility. Returns whether the chromeless
    /// fullscreen player layout applies.
    ///
    /// Fullscreen is a player-only layout: the video fills the
    /// window with no app chrome around it. The flag stays truthful:
    /// a window-manager exit clears it, and navigating away from the
    /// player exits fullscreen instead of stranding the shell
    /// chromeless. Transport chrome auto-hides while idle during
    /// fullscreen playback (polling notifies every ~700ms, so the
    /// timeout lands without timer plumbing) and returns on the
    /// next pointer move.
    fn sync_fullscreen_layout(&mut self, window: &Window) -> bool {
        if self
            .player_ctl
            .should_exit_fullscreen_off_page(matches!(self.page, Page::Player))
        {
            // Leaving the player always exits fullscreen. Toggle
            // unconditionally on our flag: a still-pending enter
            // request is cancelled by the paired toggle, and a
            // settled window simply toggles off.
            self.set_player_fullscreen(window, false);
        } else {
            // Our toggle settled long ago but the window is not
            // fullscreen: the WM exited it behind our back. Trust
            // the window now (until the grace elapses, is_fullscreen
            // may merely be reporting the pre-toggle state).
            self.player_ctl
                .trust_window_exit(window.is_fullscreen(), Instant::now());
        }
        let fullscreen_player = self.page == Page::Player && self.player_ctl.player_fullscreen;
        let desired = chrome_visible(
            fullscreen_player,
            self.player_state.playing,
            self.player_state.can_embed,
            self.player_ctl.last_pointer_activity.elapsed(),
        );
        self.player_state.chrome_progress = self.player_ctl.sync_chrome(desired, Instant::now());
        fullscreen_player
    }

    fn on_focus_search(&mut self, _: &FocusSearch, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_search(window, cx);
    }

    /// The pre-palette Ctrl+K behaviour, now dispatched by the palette's
    /// "Search…" command (and kept as the keyless `FocusSearch` handler):
    /// browse to Search and focus the topbar search field. Browsing to
    /// Search keeps a live session in the mini-player (issue #34); only a
    /// session with no WebView to mini-mount is closed, exactly as before.
    fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_gate.is_some() {
            return; // issue #58: no shell surface is reachable while locked
        }
        if navigation_away_should_close_player(
            self.player_ctl.player_webview.is_some(),
            Page::Search,
        ) {
            self.close_player(cx);
        }
        self.page = Page::Search;
        let handle = gpui_kit::Focusable::focus_handle(self.search_ctl.input.read(cx), cx);
        handle.focus(window, cx);
        cx.notify();
    }

    /// Page switch shared by the sidebar and the palette's Go-to commands
    /// (issue #34): with a live WebView session the session stays mounted
    /// as the mini-player; without one, navigation closes it as before.
    fn navigate_to_page(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_gate.is_some() {
            return; // issue #58: sidebar/palette navigation stays locked
        }
        if navigation_away_should_close_player(self.player_ctl.player_webview.is_some(), page) {
            self.close_player(cx);
        }
        self.page = page;
        // Any navigation (sidebar, palette Go-to, header gear/pill)
        // closes the notifications popover (issue #80 B7b).
        self.notifications_open = false;
        cx.notify();
    }

    /// Palette filter edit: re-filter and reset the selection to the top.
    fn on_palette_query_changed(&mut self, query: &str, cx: &mut Context<Self>) {
        if !self.palette_ctl.palette.is_open() {
            return; // stray input event after close: typing must not reopen
        }
        let visible = self.palette_ctl.visible_ids(query);
        self.palette_ctl.palette.set_query(query, visible);
        cx.notify();
    }

    /// Open the palette over the current page (no page switch): snapshot
    /// the command list from current state, remember prior focus, clear
    /// the filter field, and focus it. The panel renders as a row in the
    /// root column (see `Render`), outside every WebView rect.
    fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_gate.is_some() || self.palette_ctl.palette.is_open() {
            return; // issue #58: the palette cannot open over the gate
        }
        self.palette_ctl.rebuild_commands(&self.history_ctl.history);
        let visible = self.palette_ctl.visible_ids("");
        // Opening the palette closes the notifications popover (B7b).
        self.notifications_open = false;
        self.palette_ctl.palette_prior_focus = window.focused(cx);
        self.palette_ctl.palette.open(visible);
        self.palette_ctl.palette_input.update(cx, |state, cx| {
            state.set_value(String::new(), window, cx);
        });
        let handle = gpui_kit::Focusable::focus_handle(self.palette_ctl.palette_input.read(cx), cx);
        handle.focus(window, cx);
        cx.notify();
    }

    /// Close the palette. With `restore`, focus returns to the element
    /// captured at open (or the root handle when nothing was focused).
    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>, restore: bool) {
        if !self.palette_ctl.palette.is_open() {
            return;
        }
        self.palette_ctl.palette.close();
        let prior = self.palette_ctl.palette_prior_focus.take();
        if restore {
            self.focus_prior_or_root(prior, window, cx);
        }
        cx.notify();
    }

    fn focus_prior_or_root(
        &mut self,
        prior: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match prior {
            Some(handle) => handle.focus(window, cx),
            None => self.focus.focus(window, cx),
        }
    }

    fn on_focus_palette(&mut self, _: &FocusPalette, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette_ctl.palette.is_open() {
            self.close_palette(window, cx, true);
        } else {
            self.open_palette(window, cx);
        }
    }

    /// Palette keys while open (issue #54): ↑/↓ move the selection, Esc
    /// closes and restores prior focus — and because the root carries
    /// `PALETTE_CONTEXT` while open, this Esc can never reach the player
    /// (it never leaves the player, let alone exits fullscreen). Enter is
    /// deliberately not handled here: the palette input's `PressEnter`
    /// subscription runs the selection, exactly like the search field.
    /// Handled keys stop propagating so nothing underneath sees them.
    fn on_palette_key_down(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.palette_ctl.palette.is_open() {
            // Notifications popover (issue #80 B7b): Esc closes it —
            // except on the Player page, where `PlayerBack` owns
            // Escape in `PLAYER_CONTEXT` and must not be stolen from.
            if self.notifications_open
                && event.keystroke.key == "escape"
                && !matches!(self.page, Page::Player)
            {
                self.notifications_open = false;
                cx.notify();
                cx.stop_propagation();
            }
            return;
        }
        let key = match event.keystroke.key.as_str() {
            "up" => PaletteKey::Up,
            "down" => PaletteKey::Down,
            "escape" => PaletteKey::Escape,
            _ => return,
        };
        match self.palette_ctl.palette.handle_key(key) {
            PaletteEffect::Close => {
                // handle_key already closed the reducer state; restore
                // focus like close_palette(restore=true) without the
                // already-closed early return swallowing it.
                let prior = self.palette_ctl.palette_prior_focus.take();
                self.focus_prior_or_root(prior, window, cx);
                cx.notify();
            }
            PaletteEffect::Activate(id) => {
                self.run_palette_command_by_id(&id, window, cx);
            }
            PaletteEffect::None => {}
        }
        cx.stop_propagation();
    }

    /// Run the currently selected palette command (Enter path).
    fn run_selected_palette_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.palette_ctl.palette.is_open() {
            return; // a queued PressEnter after close must not re-run
        }
        let Some(id) = self
            .palette_ctl
            .palette
            .selected_id()
            .map(ToString::to_string)
        else {
            return;
        };
        self.run_palette_command_by_id(&id, window, cx);
    }

    /// Record a run command id in the bounded recents (best-effort save,
    /// mirroring `record_recent_search`).
    fn record_recent_command(&mut self, id: &str) {
        if self.profiles_ctl.profile_boot_error.is_some() {
            return; // issue #51: blocked boot persists no recents
        }
        if !self.palette_ctl.record_recent(id) {
            return;
        }
        if let Err(message) = palette_service::save(&self.palette_ctl.recent_commands) {
            tracing::warn!("could not save command recents: {message}");
        }
    }

    /// Close the palette and dispatch one command through the existing
    /// shell actions only — page switches via [`Self::navigate_to_page`],
    /// search focus via [`Self::focus_search`], recent plays via the same
    /// `play_media` path (and `media_from_title` construction) as the
    /// History page, scan via `load_library`, diagnostics via the
    /// Settings page that hosts the section, sidebar via the toggle.
    fn run_palette_command_by_id(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((command, prior)) = self.palette_ctl.take_command_for_run(id) else {
            return;
        };
        self.record_recent_command(&command.id);
        match command.action {
            PaletteAction::GoTo(page) => {
                self.navigate_to_page(page, cx);
                self.focus.focus(window, cx);
            }
            PaletteAction::OpenDiagnostics => {
                self.navigate_to_page(Page::Settings, cx);
                self.focus.focus(window, cx);
            }
            PaletteAction::FocusSearch => self.focus_search(window, cx),
            PaletteAction::ToggleSidebar => {
                self.collapsed = !self.collapsed;
                self.focus_prior_or_root(prior, window, cx);
                cx.notify();
            }
            PaletteAction::ScanLibrary => {
                // Same guard as the Library page's rescan button: never
                // overlap a scan already in flight.
                if self.library_ctl.library_state != LoadState::Loading {
                    self.library_ctl.library_state = LoadState::Loading;
                    self.load_library(cx);
                }
                self.focus_prior_or_root(prior, window, cx);
                cx.notify();
            }
            PaletteAction::PlayRecent {
                title,
                episode_label,
            } => {
                // Mirror the History page's play construction exactly,
                // plus the episode label the history row carries.
                let mut media = components::poster_card::media_from_title(&title, "History");
                if episode_label.is_some() {
                    media.kind_label = "series".to_string();
                    media.episode_label.clone_from(&episode_label);
                }
                self.play_media(&media, window, cx);
            }
        }
    }

    /// Root key context for this frame: the palette context while the
    /// palette is open (focus trap, issue #54), else the player context
    /// on the Player page, else the general shell context.
    const fn root_key_context(&self) -> &'static str {
        if self.palette_ctl.palette.is_open() {
            super::navigation::PALETTE_CONTEXT
        } else if matches!(self.page, Page::Player) {
            pages::player::PLAYER_CONTEXT
        } else {
            super::navigation::CONTEXT
        }
    }

    /// Whether the command palette is open (test/UI-state access).
    #[must_use]
    pub const fn palette_is_open(&self) -> bool {
        self.palette_ctl.palette.is_open()
    }

    /// Whether the notifications popover is open (test/UI-state access).
    #[must_use]
    pub const fn notifications_is_open(&self) -> bool {
        self.notifications_open
    }

    /// Whether the boot PIN gate is up (issue #58; test/UI-state access).
    #[must_use]
    pub const fn pin_gate_is_active(&self) -> bool {
        self.profiles_ctl.pin_gate.is_some()
    }

    /// The PIN gate's surface message, if any (issue #58; never carries
    /// PIN material — wrong guesses and corrupt blocks are generic).
    #[must_use]
    pub fn pin_gate_message(&self) -> Option<&str> {
        self.profiles_ctl
            .pin_gate
            .as_ref()
            .and_then(|gate| gate.message.as_deref())
    }

    /// The retained palette filter input (test access; rendering uses it).
    #[must_use]
    pub fn palette_input(&self) -> Entity<InputState> {
        self.palette_ctl.palette_input.clone()
    }

    /// Row-click handler for the palette panel, built from the shell's
    /// entity handle like every other page callback (see `build_handlers`).
    fn build_palette_run_handler(
        entity: &Entity<Self>,
    ) -> components::command_palette::PaletteRunHandler {
        let entity = entity.clone();
        Rc::new(move |id, window, cx| {
            entity.update(cx, |view, cx| {
                view.run_palette_command_by_id(&id, window, cx);
            });
        })
    }

    /// The palette panel itself (issue #54) — video-bounds solution: the
    /// root render mounts this as a full-width layout row directly
    /// below the header (issue #80 B7b frame stacking; placement is
    /// key-context driven, so Esc behaviour is unchanged in every
    /// state), NEVER as an
    /// absolutely-positioned overlay over the page. A native WebView
    /// surface occludes GPUI content inside its bounds, so an overlay
    /// over live video would be invisible; a layout row instead
    /// *shrinks* the video's bounds (the gpui-webview prepaint
    /// re-geometries the surface every frame without reloading — see
    /// `mini_player_should_show`). Above the page scroll (the full
    /// player) and disjoint from the mini strip below the shell row,
    /// the panel never overlaps a WebView rect in any state while the
    /// exactly-one-mount invariant is untouched. Closing the palette
    /// simply gives the video its space back.
    fn render_palette_panel(
        &self,
        on_run: components::command_palette::PaletteRunHandler,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        components::command_palette::render(
            &self.palette_ctl.palette_input.clone(),
            &self.palette_ctl.palette_commands,
            &self.palette_ctl.palette,
            on_run,
            cx,
        )
        .into_any_element()
    }

    /// Notifications popover panel (issue #80 B7b, B6 A17): an honest
    /// empty state — no notification backend exists yet, so the panel
    /// says so instead of inventing items. Mounted by the root render
    /// as a right-aligned row directly under the header (before the
    /// palette row). Copy is the B2 `shell-states.svg` spec verbatim.
    fn render_notifications_panel(cx: &mut App) -> gpui_kit::AnyElement {
        h_flex()
            .w_full()
            .justify_end()
            .px_4()
            .pb_2()
            .child(
                h_flex()
                    .id("notifications-panel")
                    .w_80()
                    .flex_shrink_0()
                    .items_start()
                    .gap_3()
                    .p_4()
                    .rounded_lg()
                    .bg(cx.theme().secondary)
                    .border_1()
                    .border_color(cx.theme().border)
                    // `StyledExt` shadow helper (gpui-pre box-shadow
                    // style methods: shadow_sm/md/lg/…).
                    .shadow_md()
                    .test_support()
                    .child(
                        Icon::new(IconName::Bell)
                            .size_5()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(cx.theme().foreground)
                                    .child("No notifications yet"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Activity and alerts will show up here."),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// Boot PIN gate element (issue #58), or `None` when unlocked. The
    /// page renders presentationally; the unlock handler funnels back
    /// into `submit_pin_gate` through the shell's entity handle.
    fn render_pin_gate(&self, entity: &Entity<Self>, cx: &mut App) -> Option<gpui_kit::AnyElement> {
        let gate = self.profiles_ctl.pin_gate.as_ref()?;
        let on_unlock: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |window, cx| {
                entity.update(cx, |view, cx| view.submit_pin_gate(window, cx));
            })
        };
        Some(
            pages::settings::render_pin_gate(
                &gate.label,
                gate.message.as_deref(),
                gate.corrupt,
                gate.verifying,
                &self.profiles_ctl.pin_gate_input.clone(),
                on_unlock,
                cx,
            )
            .into_any_element(),
        )
    }

    /// Page content for the root render: empty while PIN-locked (issue
    /// #58 — the page is not even built), otherwise the current page,
    /// with the player height fix-up.
    fn render_gated_content(
        &self,
        handlers: &PageHandlers,
        window: &mut Window,
        cx: &mut App,
        pin_gate_active: bool,
    ) -> gpui_kit::AnyElement {
        if pin_gate_active {
            return div().into_any_element();
        }
        let content = self.render_page(handlers, window, cx);
        // The player needs a definite height: inside the scroll container
        // its flex-1 video area would otherwise collapse to the WebView's
        // intrinsic (zero) size. Other pages size to their content.
        if self.page == Page::Player {
            div().h_full().child(content).into_any_element()
        } else {
            content
        }
    }

    fn render_settings_page(&self, handlers: &PageHandlers, cx: &mut App) -> gpui_kit::AnyElement {
        let profiles = pages::settings::ProfilesSection {
            profiles: &self.profiles_ctl.profiles,
            current_slug: &self.profiles_ctl.current_profile.slug,
            ignored_entries: self.profiles_ctl.profiles_ignored,
            new_avatar: self.profiles_ctl.profile_new_avatar,
            rename_target: self.profiles_ctl.profile_rename_target.as_deref(),
            delete_target: self.profiles_ctl.profile_delete_target.as_deref(),
            message: self.profiles_ctl.profile_message.as_deref(),
            new_slug_input: &self.profiles_ctl.profile_new_slug,
            new_name_input: &self.profiles_ctl.profile_new_name,
            rename_input: &self.profiles_ctl.profile_rename_input,
            delete_input: &self.profiles_ctl.profile_delete_input,
            pin_target: self.profiles_ctl.profile_pin_target.as_deref(),
            pin_current_input: &self.profiles_ctl.profile_pin_current,
            pin_new_input: &self.profiles_ctl.profile_pin_new,
            pin_confirm_input: &self.profiles_ctl.profile_pin_confirm,
            on_action: handlers.profile_action.clone(),
        };
        let storage = pages::settings::StorageSection {
            cap_input: &self.settings_ctl.settings_artwork_cap,
            backup_input: &self.settings_ctl.settings_backup_path,
            confirm: self.settings_ctl.storage_confirm,
            message: self.settings_ctl.storage_message.as_deref(),
            on_action: handlers.storage_action.clone(),
        };
        pages::settings::render(
            &self.settings_ctl.settings,
            &self.settings_ctl.settings_player,
            &self.settings_ctl.settings_subtitle,
            &self.settings_ctl.settings_library,
            &self.settings_ctl.settings_ytdlp,
            &self.settings_ctl.settings_tmdb,
            &self.settings_ctl.settings_vpn,
            self.details_ctl.diagnostics.as_ref(),
            &profiles,
            &storage,
            handlers.save_settings.clone(),
            handlers.cycle_quality.clone(),
            handlers.cycle_playback.clone(),
            handlers.toggle_autoplay.clone(),
            handlers.cycle_autoplay_countdown.clone(),
            handlers.toggle_hash_setting.clone(),
            handlers.cycle_subtitle_size.clone(),
            handlers.subtitle_delay_down.clone(),
            handlers.subtitle_delay_up.clone(),
            self.page_scroll.clone(),
            handlers.select_page.clone(),
            cx,
        )
        .into_any_element()
    }

    fn render_player_page(&self, handlers: &PageHandlers, cx: &mut App) -> gpui_kit::AnyElement {
        let video_slot: gpui_kit::AnyElement = self.player_ctl.player_webview.as_ref().map_or_else(
            || div().into_any_element(),
            |webview| webview.clone().into_any_element(),
        );
        pages::player::render(&self.player_state, video_slot, handlers.player.clone(), cx)
            .into_any_element()
    }

    /// Mini-player strip (issue #34): mounted by the root render on
    /// every non-Player page while a WebView session is live, so the
    /// same entity stays in the tree (and keeps receiving bounds
    /// prepaints) across page switches — see
    /// [`mini_player_should_show`]. Placed in the root column, never
    /// inside the scrolling page container, so the native surface's
    /// bounds always match its painted box.
    fn render_mini_strip(&self, handlers: &PageHandlers, cx: &mut App) -> gpui_kit::AnyElement {
        let video_slot: gpui_kit::AnyElement = self.player_ctl.player_webview.as_ref().map_or_else(
            || div().into_any_element(),
            |webview| webview.clone().into_any_element(),
        );
        let poster_path = self
            .player_ctl
            .player_media
            .as_ref()
            .and_then(|media| media.poster_path.clone());
        pages::player::render_mini(
            &self.player_state,
            poster_path.as_deref(),
            video_slot,
            handlers.player.clone(),
            cx,
        )
        .into_any_element()
    }

    /// Borrowed enrichment refs for the B7d joins (issue #82): the
    /// display-filtered library + catalog vecs Home's hero matches
    /// against, without cloning the refs. Used by the Watchlist and
    /// Continue Watching arms.
    fn enrichment_refs(&self) -> Vec<&MediaRef> {
        self.library_ctl
            .library
            .iter()
            .chain(&self.trending_ctl.trending_movies)
            .chain(&self.trending_ctl.trending_tv)
            .chain(&self.trending_ctl.popular_movies)
            .chain(&self.trending_ctl.popular_tv)
            .collect()
    }

    /// Explore page: library scan state + search-within field wired in,
    /// plus the issue #37 source tab and accumulated remote pages.
    fn render_explore_page(
        &self,
        handlers: &PageHandlers,
        columns: usize,
        watchlisted: &dyn Fn(&str) -> bool,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let watched_keys = history_service::completed_watched_keys(&self.history_ctl.history);
        let stats = self.history_ctl.stats_now();
        pages::explore::render(
            &self.library_ctl.library,
            &self.library_ctl.library_state,
            self.explore_ctl.catalog_filters.clone(),
            &watched_keys,
            &self.settings_ctl.settings.filter_presets,
            &self.explore_ctl.filter_preset_name,
            &handlers.save_filter_preset,
            &handlers.delete_filter_preset,
            columns,
            watchlisted,
            handlers.open.clone(),
            handlers.watch.clone(),
            &self.explore_ctl.explore_query,
            handlers.set_filters.clone(),
            self.explore_ctl.explore_source,
            &pages::explore::RemoteExplore {
                catalog: &self.explore_ctl.explore_catalog,
                state: &self.explore_ctl.explore_remote_state,
                loading_more: self.explore_ctl.explore_loading_more,
                load_error: self.explore_ctl.explore_load_error.as_deref(),
                has_key: metadata_service::has_api_key(),
            },
            handlers.set_explore_source.clone(),
            handlers.load_more_explore.clone(),
            &self.history_ctl.history,
            &stats.most_watched,
            self.explore_ctl.explore_filters_visible,
            &handlers.toggle_explore_filters,
            handlers.play.clone(),
            cx,
        )
        .into_any_element()
    }

    /// Search page: results narrowed through the shared filter bar.
    fn render_search_page(
        &self,
        handlers: &PageHandlers,
        columns: usize,
        watchlisted: &dyn Fn(&str) -> bool,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let watched_keys = history_service::completed_watched_keys(&self.history_ctl.history);
        pages::search::render(
            &self.search_ctl.state,
            &self.search_ctl.results,
            &self.search_ctl.recent,
            self.explore_ctl.search_filters.clone(),
            &watched_keys,
            columns,
            watchlisted,
            handlers.open.clone(),
            handlers.watch.clone(),
            handlers.play.clone(),
            handlers.set_search_filters.clone(),
            handlers.recent_search.clone(),
            handlers.clear_search_recents.clone(),
            &self.search_ctl.input,
            cx,
        )
        .into_any_element()
    }

    /// Collection detail page (issue #59): the selected collection
    /// resolved through the filtered pools at render time.
    fn render_collection_page(
        &self,
        handlers: &PageHandlers,
        watchlisted: &dyn Fn(&str) -> bool,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let collection = self.collections_ctl.collections.iter().find(|collection| {
            self.collections_ctl.selected_collection.as_deref() == Some(collection.id.as_str())
        });
        let members = collection.map_or_else(Vec::new, |collection| {
            resolve_collection_members(
                collection,
                &self.collection_pool_index(),
                &self.watchlist_ctl.watchlist,
                crate::moderation::admin_override(),
            )
        });
        pages::collection::render(
            collection,
            &members,
            self.collections_ctl.collection_rename_target.as_deref(),
            self.collections_ctl.collection_delete_target.as_deref(),
            &self.collections_ctl.collection_rename_input,
            watchlisted,
            handlers.open.clone(),
            handlers.watch.clone(),
            &handlers.collection_action,
            cx,
        )
        .into_any_element()
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one match arm per page; mechanical arg additions (#60) should not force a split"
    )]
    fn render_page(
        &self,
        handlers: &PageHandlers,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        // Sidebar lane actually mounted this frame: none in OS
        // fullscreen (same predicate `sync_fullscreen_layout`
        // returns, already run by the root render), the 64px rail
        // when collapsed, else the expanded sidebar's 255px.
        let fullscreen_player = self.page == Page::Player && self.player_ctl.player_fullscreen;
        let sidebar_width = if fullscreen_player {
            gpui_kit::px(0.)
        } else if self.collapsed {
            gpui_kit::px(SIDEBAR_COLLAPSED_WIDTH_PX)
        } else {
            gpui_kit::px(SIDEBAR_EXPANDED_WIDTH_PX)
        };
        let columns = grid_columns(window.viewport_size().width, sidebar_width);
        let watchlisted = |id: &str| {
            self.watchlist_ctl
                .watchlist
                .iter()
                .any(|item| item.id == id)
        };
        // Issue #65: the recommender's self-moderation guard gets
        // the same display policy every other row uses.
        let allow_override = crate::moderation::admin_override();
        let visibility_policy = visibility_service::VisibilityPolicy::new(allow_override);
        match self.page {
            Page::Home => {
                // Issue #80 B7g: Home's metrics strip reads the same
                // render-time snapshot as Statistics (profile
                // invariant on `stats_service::compute`), and its
                // SEE ALL button navigates through the sidebar's
                // select handler.
                let stats = self.history_ctl.stats_now();
                // Issue #59: Home/Library collection cards, resolved through
                // the filtered pools; empty (and pool-free) with no collections.
                // Issue #82: computed lazily here, not on every page.
                let collection_summaries = self.collection_summaries_now();
                pages::home::render(
                    &self.history_ctl.history,
                    &self.library_ctl.library,
                    &self.trending_ctl.trending_movies,
                    &self.trending_ctl.trending_tv,
                    &self.trending_ctl.popular_movies,
                    &self.trending_ctl.popular_tv,
                    self.trending_ctl.trending_state == LoadState::Loading,
                    &watchlisted,
                    &self.watchlist_ctl.watchlist,
                    &self.collections_ctl.ratings,
                    &visibility_policy,
                    &collection_summaries,
                    &handlers.collection_action,
                    handlers.open.clone(),
                    handlers.watch.clone(),
                    handlers.play.clone(),
                    &stats,
                    handlers.select_page.clone(),
                    cx,
                )
                .into_any_element()
            }
            Page::Explore => self.render_explore_page(handlers, columns, &watchlisted, cx),
            Page::Search => self.render_search_page(handlers, columns, &watchlisted, cx),
            Page::Details => pages::details::render(
                self.details_ctl.selected.as_ref(),
                self.details_ctl
                    .selected
                    .as_ref()
                    .is_some_and(|media| self.watchlisted(&media.id)),
                self.details_ctl.selected.as_ref().and_then(|media| {
                    ratings_service::rating_for(&self.collections_ctl.ratings, media)
                }),
                self.details_ctl.local_copy.as_deref(),
                match &self.details_ctl.episodes_state {
                    EpisodesState::Ready(series) => Some(series),
                    _ => None,
                },
                matches!(self.details_ctl.episodes_state, EpisodesState::Loading),
                match &self.details_ctl.episodes_state {
                    EpisodesState::Failed(message) => Some(message.as_str()),
                    _ => None,
                },
                &self.details_ctl.selected_resume_positions,
                &self.collections_ctl.collections,
                &self.collections_ctl.collection_new_name_input,
                &handlers.collection_action,
                handlers.play.clone(),
                handlers.watch.clone(),
                handlers.rate.clone(),
                handlers.report.clone(),
                cx,
            )
            .into_any_element(),
            Page::Collection => self.render_collection_page(handlers, &watchlisted, cx),
            Page::Watchlist => {
                let pool = self.enrichment_refs();
                let enriched = self.watchlist_ctl.enriched_watchlist(
                    &self.history_ctl.history,
                    self.history_ctl.history_rev,
                    self.pool_rev,
                    &pool,
                );
                pages::watchlist::render(
                    &enriched,
                    self.watchlist_ctl.watchlist_tab,
                    &handlers.set_watchlist_tab,
                    columns,
                    &watchlisted,
                    handlers.open.clone(),
                    handlers.watch.clone(),
                    handlers.play.clone(),
                    cx,
                )
                .into_any_element()
            }
            Page::ContinueWatching => {
                let pool = self.enrichment_refs();
                let stats = self.history_ctl.stats_now();
                pages::history::render(
                    &self.history_ctl.history,
                    &self.history_ctl.history_state,
                    true,
                    &pool,
                    &stats,
                    &watchlisted,
                    handlers.open.clone(),
                    handlers.watch.clone(),
                    handlers.play.clone(),
                    cx,
                )
                .into_any_element()
            }
            Page::History => {
                let stats = self.history_ctl.stats_now();
                pages::history::render(
                    &self.history_ctl.history,
                    &self.history_ctl.history_state,
                    false,
                    &[],
                    &stats,
                    &watchlisted,
                    handlers.open.clone(),
                    handlers.watch.clone(),
                    handlers.play.clone(),
                    cx,
                )
                .into_any_element()
            }
            // Issue #66: statistics are computed on render from the
            // shell's history vec — nothing derived is persisted.
            // Profile invariant (see `stats_service::compute`): this
            // vec only ever holds the active profile's history
            // (load_history never runs while the PIN gate is up, and
            // gated content is not rendered while locked), so the
            // snapshot can never mix profiles.
            Page::Statistics => {
                let stats = self.history_ctl.stats_now();
                pages::statistics::render(&stats, &self.history_ctl.history_state, cx)
                    .into_any_element()
            }
            Page::Library => {
                let stats = self.history_ctl.stats_now();
                // Issue #82: collection cards are computed lazily on
                // this arm only (see Page::Home for the #59 note).
                let collection_summaries = self.collection_summaries_now();
                // Issue #62: groups derive from the current
                // (moderation-filtered, PIN-gated) library vec plus
                // scan sizes and in-memory hashes — pure, no IO, and
                // only computed while the Duplicates view shows.
                let duplicate_groups = if self.library_ctl.duplicate_view {
                    library_service::group_duplicates(
                        &self.library_ctl.library,
                        &self.library_ctl.library_sizes,
                        &self.library_ctl.duplicate_hashes,
                    )
                } else {
                    Vec::new()
                };
                pages::library::render(
                    &self.library_ctl.library_dirs,
                    &self.library_ctl.library,
                    &self.library_ctl.library_state,
                    &self.library_ctl.library_scan_report,
                    &self.library_ctl.library_scan_progress,
                    &self.explore_ctl.catalog_filters,
                    &history_service::completed_watched_keys(&self.history_ctl.history),
                    &history_service::completed_episode_coords(&self.history_ctl.history),
                    &self.settings_ctl.settings.filter_presets,
                    &self.explore_ctl.filter_preset_name,
                    &handlers.set_filters,
                    &handlers.save_filter_preset,
                    &handlers.delete_filter_preset,
                    columns,
                    &watchlisted,
                    &collection_summaries,
                    &self.collections_ctl.collection_new_name_input,
                    &handlers.collection_action,
                    handlers.open.clone(),
                    handlers.watch.clone(),
                    handlers.rescan_library.clone(),
                    handlers.cancel_library_scan.clone(),
                    &pages::library::DuplicatesView {
                        showing: self.library_ctl.duplicate_view,
                        groups: &duplicate_groups,
                        hash_enabled: self.settings_ctl.settings.hash_duplicates,
                        hash_running: self.library_ctl.duplicate_hash_running,
                        hash_progress: self.library_ctl.duplicate_hash_progress,
                        hash_message: self.library_ctl.duplicate_hash_message.as_deref(),
                        on_toggle_view: handlers.toggle_duplicate_view.clone(),
                        on_toggle_hashing: handlers.toggle_hash_duplicates.clone(),
                        on_hash_action: handlers.hash_duplicate_action.clone(),
                    },
                    &stats,
                    &self.history_ctl.history,
                    &handlers.select_page,
                    cx,
                )
                .into_any_element()
            }
            Page::Player => self.render_player_page(handlers, cx),
            Page::Settings => self.render_settings_page(handlers, cx),
        }
    }

    /// Player-page and playback-mode cycle callbacks.
    fn build_player_handlers(
        entity: &Entity<Self>,
    ) -> (
        pages::player::PlayerHandler,
        pages::settings::SettingsHandler,
    ) {
        let on_player: pages::player::PlayerHandler = {
            let entity = entity.clone();
            Rc::new(move |command, window, cx| {
                entity.update(cx, |view, cx| {
                    view.handle_player_command(command, window, cx);
                });
            })
        };
        let on_cycle_playback: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.settings_ctl.settings.playback_mode =
                        view.settings_ctl.settings.playback_mode.next();
                    view.settings_ctl.settings.embedded_player =
                        view.settings_ctl.settings.playback_mode != PlaybackMode::AlwaysExternal;
                    cx.notify();
                });
            })
        };
        (on_player, on_cycle_playback)
    }

    /// Explore/Search filter-state callbacks. The Explore handler also
    /// mirrors the dispatched query back into the search-within input
    /// (only differs on Clear, which resets the filters wholesale), so
    /// the retained field and `catalog_filters.query` never drift.
    #[allow(clippy::too_many_lines)]
    fn build_filter_handlers(
        entity: &Entity<Self>,
        explore_query: &Entity<InputState>,
        preset_name_input: &Entity<InputState>,
    ) -> (
        pages::explore::SetFiltersHandler,
        pages::explore::SetFiltersHandler,
        pages::explore::SetSourceHandler,
        pages::explore::LoadMoreHandler,
        components::filter_bar::SavePresetHandler,
        components::filter_bar::DeletePresetHandler,
    ) {
        let on_set_filters: pages::explore::SetFiltersHandler = {
            let entity = entity.clone();
            let explore_query = explore_query.clone();
            Rc::new(move |filters, window, cx| {
                let query = filters.query.clone();
                entity.update(cx, |view, cx| {
                    // Issue #37: on a remote source the kind filter maps
                    // to the fetched TMDB media_type, so changing it
                    // restarts paging at page 1 (other filters/sort/query
                    // stay client-side over the accumulated pages).
                    let kind_changed = filters.kind != view.explore_ctl.catalog_filters.kind;
                    view.explore_ctl.catalog_filters = filters;
                    // Issue #61: the Explore/Library set persists on
                    // every bar change (PIN/boot guarded inside).
                    view.persist_catalog_filters();
                    if kind_changed && view.explore_ctl.explore_source.is_remote() {
                        view.start_explore_fetch(1, false, cx);
                    }
                    cx.notify();
                });
                explore_query.update(cx, |state, cx| {
                    if &*state.value() != query.as_str() {
                        state.set_value(query, window, cx);
                    }
                });
            })
        };
        let on_set_search_filters: pages::explore::SetFiltersHandler = {
            let entity = entity.clone();
            Rc::new(move |filters, _window, cx| {
                entity.update(cx, |view, cx| {
                    view.explore_ctl.search_filters = filters;
                    cx.notify();
                });
            })
        };
        let on_set_explore_source: pages::explore::SetSourceHandler = {
            let entity = entity.clone();
            Rc::new(move |source, _window, cx| {
                entity.update(cx, |view, cx| {
                    view.select_explore_source(source, cx);
                });
            })
        };
        let on_load_more_explore: pages::explore::LoadMoreHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.load_more_explore(cx);
                });
            })
        };
        // Issue #61 preset save/delete: mutate the persisted preset
        // list (PIN/boot guarded inside the view methods) and clear
        // the name field after a save attempt.
        let on_save_filter_preset: components::filter_bar::SavePresetHandler = {
            let entity = entity.clone();
            let preset_name_input = preset_name_input.clone();
            Rc::new(move |name, filters, window, cx| {
                entity.update(cx, |view, cx| {
                    view.persist_filter_preset(&name, filters);
                    cx.notify();
                });
                preset_name_input.update(cx, |state, cx| {
                    if !state.value().is_empty() {
                        state.set_value(String::new(), window, cx);
                    }
                });
            })
        };
        let on_delete_filter_preset: components::filter_bar::DeletePresetHandler = {
            let entity = entity.clone();
            Rc::new(move |name, _window, cx| {
                entity.update(cx, |view, cx| {
                    view.remove_filter_preset_by_name(name);
                    cx.notify();
                });
            })
        };
        (
            on_set_filters,
            on_set_search_filters,
            on_set_explore_source,
            on_load_more_explore,
            on_save_filter_preset,
            on_delete_filter_preset,
        )
    }

    /// Build every page/shell callback from the view's entity handle.
    #[allow(clippy::too_many_lines)]
    fn build_handlers(
        entity: &Entity<Self>,
        explore_query: &Entity<InputState>,
        preset_name_input: &Entity<InputState>,
        search_input: &Entity<InputState>,
    ) -> (
        components::sidebar::SelectHandler,
        components::topbar::NotificationsHandler,
        PageHandlers,
    ) {
        let on_select: components::sidebar::SelectHandler = {
            let entity = entity.clone();
            Rc::new(move |page, _window, cx| {
                entity.update(cx, |view, cx| {
                    view.navigate_to_page(page, cx);
                });
            })
        };
        // Header bell (issue #80 B7b): toggles the notifications popover.
        // (The sidebar toggle button left the header with the frame
        // restructure; Ctrl/Cmd+B still drives `on_toggle_sidebar`.)
        let on_notifications: components::topbar::NotificationsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.notifications_open = !view.notifications_open;
                    cx.notify();
                });
            })
        };
        let on_open: components::poster_card::OpenHandler = {
            let entity = entity.clone();
            Rc::new(move |media, _window, cx| {
                entity.update(cx, |view, cx| view.open_details(&media, cx));
            })
        };
        let on_watch: components::poster_card::WatchlistHandler = {
            let entity = entity.clone();
            Rc::new(move |media, _window, cx| {
                entity.update(cx, |view, cx| view.toggle_watchlist(&media, cx));
            })
        };
        let on_play: pages::PlayHandler = {
            let entity = entity.clone();
            Rc::new(move |media, window, cx| {
                entity.update(cx, |view, cx| view.play_media(&media, window, cx));
            })
        };
        let (on_player, on_cycle_playback) = Self::build_player_handlers(entity);
        let on_report: pages::details::ReportHandler = {
            let entity = entity.clone();
            Rc::new(move |media, _window, cx| {
                entity.update(cx, |view, cx| {
                    match report_service::report_title(&media.title, &media.source_label) {
                        Ok(()) => {
                            view.set_status(format!("Reported “{}” for admin review", media.title));
                        }
                        Err(message) => {
                            view.set_status_error(format!(
                                "Couldn’t report “{}”: {message}",
                                media.title
                            ));
                        }
                    }
                    cx.notify();
                });
            })
        };
        let on_rate: pages::details::RatingHandler = {
            let entity = entity.clone();
            Rc::new(move |media, value, _window, cx| {
                entity.update(cx, |view, cx| view.rate_media(&media, value, cx));
            })
        };
        // B7d: no remove handler — the Watchlist page removes through
        // the card bookmark toggle (`toggle_watchlist`), which keeps
        // the PIN/boot guards and status feedback above.
        let (
            on_set_filters,
            on_set_search_filters,
            on_set_explore_source,
            on_load_more_explore,
            on_save_filter_preset,
            on_delete_filter_preset,
        ) = Self::build_filter_handlers(entity, explore_query, preset_name_input);
        let on_recent_search: pages::search::RecentHandler = {
            let entity = entity.clone();
            let search_input = search_input.clone();
            Rc::new(move |query, window, cx| {
                let query = query.to_string();
                // `set_value` does not emit `InputEvent::Change`, so no
                // debounced search is scheduled for the filled text; the
                // explicit submit below is the only search.
                search_input.update(cx, |state, cx| {
                    state.set_value(query.clone(), window, cx);
                });
                entity.update(cx, |view, cx| {
                    // Clicking a recent is an explicit submit (#64).
                    view.submit_search(&query, true, cx);
                });
            })
        };
        // Clear search recents (issue #64): distinct from the
        // palette's own recent commands (#54) — this clears only the
        // search-query recents list.
        let on_clear_search_recents: pages::search::ClearRecentsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.clear_recent_searches(cx);
                });
            })
        };
        let on_save_settings: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, Self::save_settings);
            })
        };
        let on_rescan_library: pages::library::RescanHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    // The button is disabled while a scan runs; stay
                    // guarded here too so a stray activation can never
                    // spawn a second overlapping scan.
                    if view.library_ctl.library_state != LoadState::Loading {
                        view.library_ctl.library_state = LoadState::Loading;
                        view.load_library(cx);
                        cx.notify();
                    }
                });
            })
        };
        let on_cancel_library_scan: pages::library::RescanHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.cancel_library_scan(cx);
                });
            })
        };
        // Issue #62 Library duplicates handlers: the shell owns the
        // view toggle, the hashing opt-in toggle, and the hash job.
        let on_toggle_duplicate_view: pages::library::RescanHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.toggle_duplicate_view(cx);
                });
            })
        };
        let on_toggle_hash_duplicates: pages::library::RescanHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.toggle_hash_duplicates(cx);
                });
            })
        };
        let on_hash_duplicate_action: pages::library::RescanHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.hash_duplicate_action(cx);
                });
            })
        };
        // Settings-page row (issue #62): flip in-memory like the
        // autoplay toggle; the form's Save persists it.
        let on_toggle_hash_setting: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.settings_ctl.settings.hash_duplicates =
                        !view.settings_ctl.settings.hash_duplicates;
                    cx.notify();
                });
            })
        };
        let on_cycle_quality: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.settings_ctl.settings.quality_cap =
                        match view.settings_ctl.settings.quality_cap {
                            None => Some(720),
                            Some(720) => Some(1080),
                            Some(1080) => Some(2160),
                            _ => None,
                        };
                    cx.notify();
                });
            })
        };
        // Issue #55 Settings rows: toggle/cycle/step handlers mutate
        // the in-memory settings like the quality/playback cycles
        // above; the form's Save persists them (see `save_settings`).
        let on_toggle_autoplay: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    toggle_autoplay_next_episode(&mut view.settings_ctl.settings);
                    cx.notify();
                });
            })
        };
        let on_cycle_autoplay_countdown: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.settings_ctl.settings.autoplay_countdown_secs =
                        settings_service::next_autoplay_countdown_secs(
                            view.settings_ctl.settings.autoplay_countdown_secs,
                        );
                    cx.notify();
                });
            })
        };
        let on_cycle_subtitle_size: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    let next = next_subtitle_size(view.settings_ctl.settings.subtitle_size);
                    store_subtitle_size_pref(&mut view.settings_ctl.settings, next);
                    cx.notify();
                });
            })
        };
        let on_subtitle_delay_down: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    let next =
                        next_subtitle_offset(view.settings_ctl.settings.subtitle_delay_secs, -0.5);
                    store_subtitle_delay_pref(&mut view.settings_ctl.settings, next);
                    cx.notify();
                });
            })
        };
        let on_subtitle_delay_up: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    let next =
                        next_subtitle_offset(view.settings_ctl.settings.subtitle_delay_secs, 0.5);
                    store_subtitle_delay_pref(&mut view.settings_ctl.settings, next);
                    cx.notify();
                });
            })
        };
        let on_profile_action: pages::settings::ProfileActionHandler = {
            let entity = entity.clone();
            Rc::new(move |action, window, cx| {
                entity.update(cx, |view, cx| {
                    view.handle_profile_action(action, window, cx);
                });
            })
        };
        let on_storage_action: pages::settings::StorageActionHandler = {
            let entity = entity.clone();
            Rc::new(move |action, window, cx| {
                entity.update(cx, |view, cx| {
                    view.handle_storage_action(action, window, cx);
                });
            })
        };
        let on_collection_action: pages::collection::CollectionActionHandler = {
            let entity = entity.clone();
            Rc::new(move |action, window, cx| {
                entity.update(cx, |view, cx| {
                    view.handle_collection_action(action, window, cx);
                });
            })
        };
        // B7d session view state: Watchlist tab + Explore filters
        // visibility, same entity-update shape as the toggles above.
        let on_set_watchlist_tab: pages::watchlist::SetTabHandler = {
            let entity = entity.clone();
            Rc::new(move |tab, _window, cx| {
                entity.update(cx, |view, cx| {
                    view.watchlist_ctl.watchlist_tab = tab;
                    cx.notify();
                });
            })
        };
        let on_toggle_explore_filters: pages::explore::ToggleFiltersHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.explore_ctl.explore_filters_visible =
                        !view.explore_ctl.explore_filters_visible;
                    cx.notify();
                });
            })
        };
        (
            on_select.clone(),
            on_notifications,
            PageHandlers {
                open: on_open,
                watch: on_watch,
                play: on_play,

                set_filters: on_set_filters,
                set_search_filters: on_set_search_filters,
                set_explore_source: on_set_explore_source,
                load_more_explore: on_load_more_explore,
                save_filter_preset: on_save_filter_preset,
                delete_filter_preset: on_delete_filter_preset,
                recent_search: on_recent_search,
                clear_search_recents: on_clear_search_recents,
                profile_action: on_profile_action,
                storage_action: on_storage_action,
                collection_action: on_collection_action,
                save_settings: on_save_settings,
                cycle_quality: on_cycle_quality,
                cycle_playback: on_cycle_playback,
                toggle_autoplay: on_toggle_autoplay,
                cycle_autoplay_countdown: on_cycle_autoplay_countdown,
                cycle_subtitle_size: on_cycle_subtitle_size,
                subtitle_delay_down: on_subtitle_delay_down,
                subtitle_delay_up: on_subtitle_delay_up,
                report: on_report,
                rate: on_rate,
                player: on_player,
                rescan_library: on_rescan_library,
                cancel_library_scan: on_cancel_library_scan,
                toggle_duplicate_view: on_toggle_duplicate_view,
                toggle_hash_duplicates: on_toggle_hash_duplicates,
                hash_duplicate_action: on_hash_duplicate_action,
                toggle_hash_setting: on_toggle_hash_setting,
                set_watchlist_tab: on_set_watchlist_tab,
                toggle_explore_filters: on_toggle_explore_filters,
                select_page: on_select.clone(),
            },
        )
    }

    /// Refresh the profile list from disk after a mutation (#57).
    fn refresh_profiles(&mut self) {
        let list = profile_service::list();
        self.profiles_ctl.apply_profile_list(list);
    }

    /// Raw (untrimmed) retained-input value: PINs are compared verbatim,
    /// unlike the trimmed form fields (`input_value`).
    fn raw_input_value(input: &Entity<InputState>, cx: &mut Context<Self>) -> String {
        input.read(cx).value().to_string()
    }

    /// Submit the boot PIN gate (issue #58): enforce the in-memory
    /// exponential-backoff throttle first (refused attempts during the
    /// wait neither hash nor escalate it), then verify via
    /// `profile_service`. The typed PIN is cleared from the field
    /// immediately and never logged. Wrong PINs get the generic
    /// `PIN_INCORRECT_MESSAGE`; a correct PIN (or a profile whose PIN
    /// was removed externally mid-boot) unlocks via `finish_pin_unlock`.
    /// Like every other profile mutation in this shell, verification
    /// runs synchronously on this explicit user action — the throttle
    /// above is what keeps repeated hashing off the UI thread.
    fn submit_pin_gate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        {
            let Some(gate) = &self.profiles_ctl.pin_gate else {
                return;
            };
            if gate.corrupt || gate.verifying {
                return; // nothing can verify against a corrupt block; one
                        // verification at a time (issue #58 follow-up)
            }
        }
        let now = Instant::now();
        if self
            .profiles_ctl
            .pin_gate
            .as_mut()
            .is_some_and(|gate| gate.throttled_message(now).is_some())
        {
            // Never leave a refused guess sitting in the field.
            Self::clear_input(&self.profiles_ctl.pin_gate_input.clone(), window, cx);
            cx.notify();
            return;
        }
        let Some(slug) = self
            .profiles_ctl
            .pin_gate
            .as_ref()
            .map(|gate| gate.slug.clone())
        else {
            return;
        };
        let pin = Self::raw_input_value(&self.profiles_ctl.pin_gate_input.clone(), cx);
        Self::clear_input(&self.profiles_ctl.pin_gate_input.clone(), window, cx);
        if let Some(gate) = &mut self.profiles_ctl.pin_gate {
            gate.begin_verifying();
        }
        cx.notify();
        // Verify off the UI thread (issue #58 follow-up): Argon2id
        // costs ~10^2 ms by design and must not hitch the GPUI thread.
        // The throttle was already consulted above, so refused
        // attempts never reach the hasher; completion records the
        // outcome (failure backoff starts at completion time).
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { profile_service::verify_pin(&slug, &pin) })
                .await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.complete_pin_gate(result, window, cx);
            });
        });
        self.tasks.push(task);
    }

    /// Apply a finished background PIN verification (issue #58).
    fn complete_pin_gate(
        &mut self,
        result: super::services::error::Result<PinVerify>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(PinVerify::Correct | PinVerify::Unprotected) => {
                self.finish_pin_unlock(window, cx);
                return;
            }
            rest => {
                if let Some(gate) = &mut self.profiles_ctl.pin_gate {
                    gate.apply_failure_outcome(&rest);
                }
            }
        }
        cx.notify();
    }

    /// Complete a correct-PIN unlock (issue #58): drop the gate, load the
    /// real boot settings (replacing the blank locked placeholder), seed
    /// the settings form from them, populate the deferred recents and
    /// watchlist, and only now run the deferred background loads. If the
    /// boot settings unexpectedly fail closed now (the profile changed
    /// under us), degrade to the #51 boot-error surface instead of
    /// loading anything.
    fn finish_pin_unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(gate) = self.profiles_ctl.take_pin_gate() else {
            return;
        };
        match settings_service::load_for_boot() {
            Ok(loaded) => {
                self.settings_ctl.settings = loaded;
                self.seed_settings_inputs(window, cx);
                // Issue #61: only now (gate cleared) does the persisted
                // filter set load into the view; re-seed the
                // search-within field from its restored query.
                self.explore_ctl.catalog_filters =
                    self.settings_ctl.settings.catalog_filters.clone();
                let query = self.explore_ctl.catalog_filters.query.clone();
                let explore_query = self.explore_ctl.explore_query.clone();
                explore_query.update(cx, |state, cx| {
                    state.set_value(query, window, cx);
                });
            }
            Err(error) => {
                let message = self.profiles_ctl.fail_boot(error.to_string());
                self.settings_ctl.settings = UserSettings {
                    profile: gate.slug.clone(),
                    ..UserSettings::default()
                };
                self.set_status_error(message);
                cx.notify();
                return;
            }
        }
        self.search_ctl.set_recents(search_recents::list());
        self.palette_ctl
            .set_recent_commands(palette_service::list());
        self.watchlist_ctl
            .replace_watchlist(visibility_service::visible_watchlist_items(
                watchlist_service::list(),
                crate::moderation::admin_override(),
            ));
        // Issue #59: collections load only now that the PIN gate is
        // cleared (the gate was taken above), like the watchlist.
        self.collections_ctl
            .replace_collections(visibility_service::visible_collections(
                collections_service::list(),
                crate::moderation::admin_override(),
            ));
        // Issue #65: ratings load only now that the PIN gate is
        // cleared (the gate was taken above), like the watchlist.
        self.collections_ctl
            .apply_ratings(visibility_service::visible_rating_items(
                ratings_service::list(),
                crate::moderation::admin_override(),
            ));
        self.load_history(cx);
        self.load_library(cx);
        self.load_diagnostics(cx);
        self.load_trending(cx);
    }

    /// Re-seed the retained settings form fields from `self.settings_ctl.settings`
    /// (used when the PIN gate unlocks: the form was built from the
    /// blank locked placeholder). `set_value` emits no `Change` event,
    /// so no debounce/search side effects fire.
    fn seed_settings_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (input, value) in self.settings_ctl.seed_pairs() {
            input.update(cx, |state, cx| {
                state.set_value(value, window, cx);
            });
        }
    }

    /// Clear the three masked PIN-panel fields.
    fn clear_pin_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        Self::clear_input(&self.profiles_ctl.profile_pin_current.clone(), window, cx);
        Self::clear_input(&self.profiles_ctl.profile_pin_new.clone(), window, cx);
        Self::clear_input(&self.profiles_ctl.profile_pin_confirm.clone(), window, cx);
    }

    /// Shared Settings PIN-panel completion: on success refresh the
    /// profile list (and the current-profile chip when the panel targeted
    /// it) and close the panel; the caller clears the masked fields.
    fn finish_pin_panel_op(
        &mut self,
        result: super::services::error::Result<Profile>,
        success: &str,
    ) {
        match result {
            Ok(profile) => {
                self.profiles_ctl.apply_pin_success(&profile, success);
                self.refresh_profiles();
            }
            Err(error) => self.profiles_ctl.profile_message = Some(error.to_string()),
        }
    }

    /// Apply the PIN panel (issue #58): set for an unprotected profile,
    /// reset for a corrupt one, change (current PIN required) for a
    /// protected one. New/confirm mismatch is refused before any hashing.
    fn apply_profile_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slug) = self.profiles_ctl.profile_pin_target.clone() else {
            return;
        };
        let new_pin = Self::raw_input_value(&self.profiles_ctl.profile_pin_new.clone(), cx);
        let confirm = Self::raw_input_value(&self.profiles_ctl.profile_pin_confirm.clone(), cx);
        if new_pin != confirm {
            self.profiles_ctl.profile_message = Some("PINs do not match".to_string());
            cx.notify();
            return;
        }
        let status = self
            .profiles_ctl
            .profiles
            .iter()
            .find(|profile| profile.slug == slug)
            .map(|profile| profile.pin_status);
        let result = match status {
            Some(PinStatus::Protected) => {
                let current =
                    Self::raw_input_value(&self.profiles_ctl.profile_pin_current.clone(), cx);
                profile_service::change_pin(&slug, &current, &new_pin)
            }
            // Unprotected sets, corrupt resets — both are `set_pin`;
            // a stale status is still guarded inside the service.
            _ => profile_service::set_pin(&slug, &new_pin),
        };
        let cleared = result.is_ok();
        self.finish_pin_panel_op(result, "PIN updated for");
        if cleared {
            self.clear_pin_inputs(window, cx);
        }
    }

    /// Remove the pending target's PIN (issue #58; current PIN required).
    fn remove_profile_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slug) = self.profiles_ctl.profile_pin_target.clone() else {
            return;
        };
        let current = Self::raw_input_value(&self.profiles_ctl.profile_pin_current.clone(), cx);
        let result = profile_service::remove_pin(&slug, &current);
        let cleared = result.is_ok();
        self.finish_pin_panel_op(result, "PIN removed for");
        if cleared {
            self.clear_pin_inputs(window, cx);
        }
    }

    /// Handle a Profiles-section action (#57). CRUD goes through
    /// `profile_service`; switching persists the boot selection and
    /// restarts the process (a live swap of the load-once view state is
    /// unsafe — selection is a process-global env mirrored at boot).
    fn handle_profile_action(
        &mut self,
        action: pages::settings::ProfileAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use pages::settings::ProfileAction;
        if let Some(error) = self.profiles_ctl.profile_boot_error.clone() {
            self.set_status_error(error);
            cx.notify();
            return;
        }
        if self.profiles_ctl.pin_gate.is_some() {
            // Issue #58: the gate surface replaces the shell while
            // locked, so profile actions are unreachable — defense in
            // depth, mirroring the boot-error refusal above.
            self.profiles_ctl.profile_message = Some("Unlock the profile PIN first".to_string());
            cx.notify();
            return;
        }
        match action {
            ProfileAction::Create => self.create_profile_from_inputs(window, cx),
            ProfileAction::NextAvatar => self.profiles_ctl.cycle_new_avatar(),
            ProfileAction::BeginRename(slug) => self.profiles_ctl.begin_rename(slug),
            ProfileAction::ApplyRename => self.apply_profile_rename(window, cx),
            ProfileAction::CancelRename => self.profiles_ctl.cancel_rename(),
            ProfileAction::BeginDelete(slug) => self.profiles_ctl.begin_delete(slug),
            ProfileAction::ConfirmDelete => self.confirm_profile_delete(window, cx),
            ProfileAction::CancelDelete => self.profiles_ctl.cancel_delete(),
            ProfileAction::CycleAvatar(slug) => self.cycle_profile_avatar(&slug),
            ProfileAction::BeginPin(slug) => self.profiles_ctl.begin_pin(slug),
            ProfileAction::CancelPin => {
                self.profiles_ctl.cancel_pin_target();
                self.clear_pin_inputs(window, cx);
            }
            ProfileAction::ApplyPin => self.apply_profile_pin(window, cx),
            ProfileAction::RemovePin => self.remove_profile_pin(window, cx),
            ProfileAction::Switch(slug) => match profile_service::set_default(&slug) {
                Ok(()) => {
                    cx.restart();
                    return;
                }
                Err(error) => self.profiles_ctl.profile_message = Some(error.to_string()),
            },
        }
        cx.notify();
    }

    /// Handle a Storage-section action (issue #68): two-step
    /// confirmations for the destructive ops, background execution
    /// (never the UI thread), count-reporting result messages, and
    /// the same PIN/boot guards as every other mutation. Clears and
    /// the sweep refresh the diagnostics snapshot so sizes update;
    /// a successful import reloads the restored state files.
    fn handle_storage_action(
        &mut self,
        action: pages::settings::StorageAction,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use pages::settings::{StorageAction, StorageConfirm};
        if let Some(error) = self.profiles_ctl.profile_boot_error.clone() {
            self.settings_ctl.storage_message = Some(error);
            cx.notify();
            return;
        }
        if self.profiles_ctl.pin_gate.is_some() {
            self.settings_ctl.storage_message = Some("Unlock the profile PIN first".to_string());
            cx.notify();
            return;
        }
        match action {
            StorageAction::BeginClearArtwork => {
                self.settings_ctl
                    .begin_confirm(StorageConfirm::ClearArtwork);
            }
            StorageAction::BeginClearTvmaze => {
                self.settings_ctl.begin_confirm(StorageConfirm::ClearTvmaze);
            }
            StorageAction::BeginCleanTemps => {
                self.settings_ctl.begin_confirm(StorageConfirm::CleanTemps);
            }
            StorageAction::BeginImport => {
                self.settings_ctl
                    .begin_confirm(StorageConfirm::ImportBackup);
            }
            StorageAction::CancelConfirm => self.settings_ctl.cancel_confirm(),
            StorageAction::ConfirmClearArtwork => {
                self.spawn_storage_op(cx, false, move || {
                    storage_service::clear_artwork_cache()
                        .map(|report| storage_clear_message("Artwork cache cleared", &report))
                });
            }
            StorageAction::ConfirmClearTvmaze => {
                self.spawn_storage_op(cx, false, move || {
                    storage_service::clear_tvmaze_cache()
                        .map(|report| storage_clear_message("TVMaze cache cleared", &report))
                });
            }
            StorageAction::ConfirmCleanTemps => {
                self.spawn_storage_op(cx, false, move || {
                    let report = storage_service::sweep_expired_temps();
                    let refused = if report.refused_roots > 0 {
                        format!(" ({} symlinked roots refused)", report.refused_roots)
                    } else {
                        String::new()
                    };
                    Ok(format!(
                        "Expired temps cleaned: removed {} entries{refused}",
                        report.removed_entries
                    ))
                });
            }
            StorageAction::ExportBackup => {
                let state_dir = crate::backup::default_state_dir();
                let destination = self.backup_path_from_input(cx);
                self.spawn_storage_op(cx, false, move || {
                    storage_service::export_to(&state_dir, &destination)
                });
            }
            StorageAction::ConfirmImport => {
                let state_dir = crate::backup::default_state_dir();
                let source = self.backup_path_from_input(cx);
                self.spawn_storage_op(cx, true, move || {
                    storage_service::import_from(&state_dir, &source, true)
                });
            }
        }
        cx.notify();
    }

    /// The backup path field resolved against the active state dir
    /// (blank means the default beside the state files).
    fn backup_path_from_input(&self, cx: &mut Context<Self>) -> std::path::PathBuf {
        let input = Self::input_value(&self.settings_ctl.settings_backup_path.clone(), cx);
        storage_service::resolve_backup_path(&input, &crate::backup::default_state_dir())
    }

    /// Run one confirmed storage operation on the background
    /// executor; completion clears the pending confirmation, posts
    /// the result message, refreshes diagnostics (sizes changed),
    /// and — after a successful import (`reload_state`) — reloads
    /// the restored settings/history/watchlist/recents so no stale
    /// in-memory copy can overwrite the import on the next save.
    fn spawn_storage_op(
        &mut self,
        cx: &mut Context<Self>,
        reload_state: bool,
        work: impl FnOnce() -> super::services::error::Result<String> + Send + 'static,
    ) {
        self.settings_ctl.begin_storage_op();
        let task = cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { work() }).await;
            let _ = this.update_in(cx, move |view, window, cx| {
                let succeeded = view.settings_ctl.apply_storage_result(&result);
                if reload_state && succeeded {
                    // The active boot profile stays authoritative
                    // this process even if the imported settings
                    // file names another profile (backups are
                    // active-profile state; see storage docs).
                    let active_slug = view.settings_ctl.settings.profile.clone();
                    let mut loaded = settings_service::load();
                    loaded.profile = active_slug;
                    view.settings_ctl.settings = loaded;
                    view.seed_settings_inputs(window, cx);
                    view.explore_ctl.catalog_filters =
                        view.settings_ctl.settings.catalog_filters.clone();
                    view.search_ctl.set_recents(search_recents::list());
                    view.watchlist_ctl.replace_watchlist(
                        visibility_service::visible_watchlist_items(
                            watchlist_service::list(),
                            crate::moderation::admin_override(),
                        ),
                    );
                    view.load_history(cx);
                }
                view.load_diagnostics(cx);
                cx.notify();
            });
        });
        self.tasks.push(task);
    }

    fn input_value(input: &Entity<InputState>, cx: &mut Context<Self>) -> String {
        input.read(cx).value().trim().to_string()
    }

    fn clear_input(input: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        input.update(cx, |state, cx| {
            state.set_value(String::new(), window, cx);
        });
    }

    fn create_profile_from_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let slug = Self::input_value(&self.profiles_ctl.profile_new_slug.clone(), cx);
        let name = Self::input_value(&self.profiles_ctl.profile_new_name.clone(), cx);
        match profile_service::create(&slug, &name, self.profiles_ctl.profile_new_avatar) {
            Ok(profile) => {
                Self::clear_input(&self.profiles_ctl.profile_new_slug.clone(), window, cx);
                Self::clear_input(&self.profiles_ctl.profile_new_name.clone(), window, cx);
                self.refresh_profiles();
                self.profiles_ctl.profile_message =
                    Some(format!("Created profile {}", profile.label()));
            }
            Err(error) => self.profiles_ctl.profile_message = Some(error.to_string()),
        }
    }

    fn apply_profile_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slug) = self.profiles_ctl.profile_rename_target.clone() else {
            return;
        };
        let name = Self::input_value(&self.profiles_ctl.profile_rename_input.clone(), cx);
        match profile_service::rename_display(&slug, &name) {
            Ok(_profile) => {
                self.profiles_ctl.complete_rename(&slug);
                Self::clear_input(&self.profiles_ctl.profile_rename_input.clone(), window, cx);
                self.refresh_profiles();
            }
            Err(error) => self.profiles_ctl.profile_message = Some(error.to_string()),
        }
    }

    fn confirm_profile_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slug) = self.profiles_ctl.profile_delete_target.clone() else {
            return;
        };
        let typed = Self::input_value(&self.profiles_ctl.profile_delete_input.clone(), cx);
        if typed != slug {
            self.profiles_ctl.refuse_delete_mismatch(&slug);
            return;
        }
        match profile_service::delete(&slug) {
            Ok(()) => {
                self.profiles_ctl.complete_delete(&slug);
                Self::clear_input(&self.profiles_ctl.profile_delete_input.clone(), window, cx);
                self.refresh_profiles();
            }
            Err(error) => self.profiles_ctl.profile_message = Some(error.to_string()),
        }
    }

    fn cycle_profile_avatar(&mut self, slug: &str) {
        let current = self
            .profiles_ctl
            .profiles
            .iter()
            .find(|profile| profile.slug == slug)
            .map(|profile| profile.avatar);
        if let Some(current) = current {
            match profile_service::set_avatar(slug, current.next()) {
                Ok(_) => {
                    self.refresh_profiles();
                    self.profiles_ctl.profile_message = None;
                }
                Err(error) => self.profiles_ctl.profile_message = Some(error.to_string()),
            }
        }
    }

    /// Persist the settings form values (quality keeps its cycled value).
    fn save_settings(&mut self, cx: &mut Context<Self>) {
        if let Some(error) = self.profiles_ctl.profile_boot_error.clone() {
            self.set_status_error(error);
            cx.notify();
            return;
        }
        if self.profiles_ctl.pin_gate.is_some() {
            self.set_status("Unlock the profile PIN first");
            cx.notify();
            return; // issue #58: a locked profile writes nothing
        }
        let read = |input: &Entity<InputState>, cx: &mut Context<Self>| {
            input.read(cx).value().trim().to_string()
        };
        let player = read(&self.settings_ctl.settings_player.clone(), cx);
        let subtitle = read(&self.settings_ctl.settings_subtitle.clone(), cx);
        let library_raw = read(&self.settings_ctl.settings_library.clone(), cx);
        let ytdlp = read(&self.settings_ctl.settings_ytdlp.clone(), cx);
        let tmdb = read(&self.settings_ctl.settings_tmdb.clone(), cx);
        let vpn = read(&self.settings_ctl.settings_vpn.clone(), cx);
        let artwork_cap_raw = read(&self.settings_ctl.settings_artwork_cap.clone(), cx);
        let (settings, cap_invalid) = self.settings_ctl.collect_form(
            &player,
            &subtitle,
            &library_raw,
            &ytdlp,
            &tmdb,
            &vpn,
            &artwork_cap_raw,
        );
        match settings_service::save(&settings) {
            Ok(()) => {
                self.settings_ctl.settings = settings;
                self.set_status(if cap_invalid {
                    "Settings saved (artwork cap kept: not a number)"
                } else {
                    "Settings saved"
                });
                self.library_ctl.library_state = LoadState::Loading;
                self.load_library(cx);
            }
            Err(message) => {
                self.set_status_error(format!("Couldn’t save settings: {message}"));
            }
        }
        cx.notify();
    }

    /// Current page (test/UI-state access; rendering uses the field).
    #[must_use]
    pub const fn page(&self) -> Page {
        self.page
    }

    /// Whether the sidebar is collapsed to icons.
    #[must_use]
    pub const fn collapsed(&self) -> bool {
        self.collapsed
    }

    /// The retained search input state (top bar owns rendering).
    #[must_use]
    pub fn search_input(&self) -> Entity<InputState> {
        self.search_ctl.input.clone()
    }

    /// Current search lifecycle state.
    #[must_use]
    pub const fn search_state(&self) -> &SearchState {
        &self.search_ctl.state
    }

    fn watchlisted(&self, id: &str) -> bool {
        self.watchlist_ctl
            .watchlist
            .iter()
            .any(|item| item.id == id)
    }
}

/// Callbacks handed to every page; built once per render from the shell's
/// entity handle so pages stay free of GPUI entity plumbing.
struct PageHandlers {
    open: components::poster_card::OpenHandler,
    watch: components::poster_card::WatchlistHandler,
    play: pages::PlayHandler,
    set_filters: pages::explore::SetFiltersHandler,
    set_search_filters: pages::explore::SetFiltersHandler,
    set_explore_source: pages::explore::SetSourceHandler,
    load_more_explore: pages::explore::LoadMoreHandler,
    save_filter_preset: components::filter_bar::SavePresetHandler,
    delete_filter_preset: components::filter_bar::DeletePresetHandler,
    recent_search: pages::search::RecentHandler,
    clear_search_recents: pages::search::ClearRecentsHandler,
    profile_action: pages::settings::ProfileActionHandler,
    storage_action: pages::settings::StorageActionHandler,
    collection_action: pages::collection::CollectionActionHandler,
    save_settings: pages::settings::SettingsHandler,
    cycle_quality: pages::settings::SettingsHandler,
    cycle_playback: pages::settings::SettingsHandler,
    toggle_autoplay: pages::settings::SettingsHandler,
    cycle_autoplay_countdown: pages::settings::SettingsHandler,
    cycle_subtitle_size: pages::settings::SettingsHandler,
    subtitle_delay_down: pages::settings::SettingsHandler,
    subtitle_delay_up: pages::settings::SettingsHandler,
    report: pages::details::ReportHandler,
    rate: pages::details::RatingHandler,
    player: pages::player::PlayerHandler,
    rescan_library: pages::library::RescanHandler,
    cancel_library_scan: pages::library::RescanHandler,
    toggle_duplicate_view: pages::library::RescanHandler,
    toggle_hash_duplicates: pages::library::RescanHandler,
    hash_duplicate_action: pages::library::RescanHandler,
    toggle_hash_setting: pages::settings::SettingsHandler,
    /// Watchlist tab setter + Explore filters toggle (B7d session
    /// view state) and the shell's page-select handler (Library's
    /// MANAGE SOURCES navigates to Settings through it).
    set_watchlist_tab: pages::watchlist::SetTabHandler,
    toggle_explore_filters: pages::explore::ToggleFiltersHandler,
    select_page: components::sidebar::SelectHandler,
}

impl Render for VistoraView {
    #[allow(
        clippy::too_many_lines,
        reason = "one shell render; mechanical wiring additions (issue #61) should not force a split"
    )]
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity().clone();

        let (on_select, on_notifications, handlers) = Self::build_handlers(
            &entity,
            &self.explore_ctl.explore_query,
            &self.explore_ctl.filter_preset_name,
            &self.search_ctl.input,
        );

        let fullscreen_player = self.sync_fullscreen_layout(window);
        // Issue #58 PIN gate: while locked, the gate surface below is the
        // only child — header/sidebar/content/mini-player are all
        // suppressed, and the page content is not even built.
        let pin_gate_active = self.profiles_ctl.pin_gate.is_some();
        let show_mini_player = !pin_gate_active
            && mini_player_should_show(self.player_ctl.player_webview.is_some(), self.page);
        let status_to_show = if fullscreen_player || pin_gate_active {
            None
        } else {
            self.status.clone()
        };

        let on_palette_run = Self::build_palette_run_handler(&entity);

        // Boot PIN gate element (issue #58), prebuilt as an owned element
        // so the `when` below can mount it without borrowing the gate.
        let pin_gate_element = self.render_pin_gate(&entity, cx);

        let content = self.render_gated_content(&handlers, window, cx, pin_gate_active);

        // Global header content (issue #80 B7b frame stacking): built
        // here as an owned element for the `TitleBar` below. The gear
        // and profile pill navigate through a clone of `on_select`;
        // the bell toggles the notifications popover.
        let header = components::topbar::render_header(
            &self.search_ctl.input.clone(),
            &self.profiles_ctl.current_profile,
            Rc::clone(&on_select),
            on_notifications,
            cx,
        );

        v_flex()
            .track_focus(&self.focus)
            .key_context(self.root_key_context())
            .on_action(cx.listener(Self::on_quit))
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_focus_search))
            .on_action(cx.listener(Self::on_focus_palette))
            .on_key_down(cx.listener(Self::on_palette_key_down))
            .on_action(cx.listener(Self::on_player_toggle))
            .on_action(cx.listener(Self::on_player_seek_back))
            .on_action(cx.listener(Self::on_player_seek_forward))
            .on_action(cx.listener(Self::on_player_fullscreen))
            .on_action(cx.listener(Self::on_player_mute))
            .on_action(cx.listener(Self::on_player_volume_up))
            .on_action(cx.listener(Self::on_player_volume_down))
            .on_action(cx.listener(Self::on_player_cycle_speed))
            .on_action(cx.listener(Self::on_player_next_episode))
            .on_action(cx.listener(Self::on_player_prev_episode))
            .on_action(cx.listener(Self::on_player_back))
            .on_key_down(cx.listener(Self::on_player_digit_key_down))
            .on_mouse_move(cx.listener(Self::on_pointer_move))
            .on_mouse_down(
                gpui_kit::MouseButton::Left,
                cx.listener(Self::on_player_pointer_down),
            )
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            // Frame stacking (issue #80 B7b, B6 A13/B2 A′): the crate
            // `TitleBar` element itself is the 70px global header —
            // `window_controls(false)` (app-drawn caption buttons ride
            // trailing in the header children), height refined 34→70px
            // (`refine_style` runs after the crate's `TITLE_BAR_HEIGHT`
            // in its render, so the instance height wins), solid
            // background over the crate's title-bar gradient. Drag /
            // double-click zoom stay the crate's built-in bar handling.
            // Hidden in fullscreen and behind the PIN gate as before.
            .when(!fullscreen_player && !pin_gate_active, |this| {
                this.child(
                    TitleBar::new()
                        .window_controls(false)
                        .h(gpui_kit::px(70.))
                        .bg(cx.theme().background)
                        .child(header),
                )
            })
            // Boot PIN gate (issue #58): the only surface while locked.
            .when_some(pin_gate_element, gpui_kit::ParentElement::child)
            // Notifications popover row (issue #80 B7b): right-aligned
            // panel directly under the header, before the palette row.
            .when(!pin_gate_active && self.notifications_open, |this| {
                this.child(Self::render_notifications_panel(cx))
            })
            // Command palette panel (issue #54): a full-width layout
            // row below the header, outside every WebView rect — see
            // `render_palette_panel` for the video-bounds rationale.
            // In fullscreen the header is hidden, so this row sits at
            // the top of the root column above the (full-width) shell
            // row; key handling is `root_key_context`-driven and
            // placement-independent, so player Esc behaviour is
            // unchanged.
            .when(!pin_gate_active && self.palette_ctl.palette.is_open(), |this| {
                this.child(self.render_palette_panel(on_palette_run, cx))
            })
            // Status strip: full-width root row (kind colours as in
            // the T9a right-column placement this replaces).
            .when_some(status_to_show, |this, status| {
                this.child(
                    div()
                        .px_4()
                        .py_2()
                        .text_sm()
                        .text_color(match status.kind {
                            StatusKind::Info => cx.theme().primary,
                            StatusKind::Error => cx.theme().danger,
                        })
                        .bg(cx.theme().secondary)
                        .child(status.text),
                )
            })
            .when(!pin_gate_active, |this| {
                this.child(
                    h_flex()
                        .items_stretch()
                        .flex_1()
                        .min_h_0()
                        .when(!fullscreen_player, |this| {
                            this.child(components::sidebar::render(
                                self.page,
                                self.collapsed,
                                on_select,
                                cx,
                            ))
                        })
                        .child(
                            div()
                                .id("page-scroll")
                                .restrict_scroll_to_axis()
                                .flex_1()
                                .min_w_0()
                                .min_h_0()
                                .overflow_scroll()
                                .track_scroll(&self.page_scroll)
                                .child(content),
                        ),
                )
            })
            // Mini-player strip (issue #34): while a WebView session
            // is live on a non-Player page, the SAME entity is mounted
            // here instead of in the page content. Exactly one mount
            // per frame (full player XOR mini) keeps gpui-webview's
            // bounds prepaint driving the native surface with no
            // unmount and no reload — see `mini_player_should_show`.
            .when(show_mini_player, |this| {
                this.child(self.render_mini_strip(&handlers, cx))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::remux_service::CodecProbe;
    use super::{
        activity_instant_from_idle, autoplay_episode_coords, autoplay_episode_media_ref,
        autoplay_generation_consumed, chrome_anim_progress, chrome_visible, clean_title_for_lookup,
        close_player_should_record_history, collection_summaries, command_should_fire,
        debounce_allows, episode_nav_flags_from_list, error_surface_for, exact_tmdb_poster,
        external_handoff_should_close_player, fold_page_activity, grid_columns, ipc_recent,
        is_audio_only_target, is_same_play_request, known_duration_secs,
        library_generation_is_current, mark_unavailable_by_id, parse_player_snapshot,
        player_command_for_ipc, player_html_name, player_html_path, probed_direct_external_reason,
        reconcile_player_snapshot_fields, resolve_collection_members, search_debounce_should_fire,
        seeded_audio_track, seeded_player_prefs, serve_generation_is_current,
        should_autoplay_next_episode, should_record_outgoing_facts, snapshot_has_no_video,
        snapshot_is_empty, stall_should_flag, store_audio_track_pref, store_subtitle_delay_pref,
        store_subtitle_size_pref, toggle_autoplay_next_episode, watched_secs_since,
        watchlist_enriched_items, CollectionSummariesCache, EnrichedWatchlistCache, ErrorSurface,
        LoadedNeighbour, PlayerCommand, PlayerSnapshot, PlayerUiState, StatsCache,
        VisibleWatchlistCache, CHROME_ANIM, CHROME_IDLE_HIDE, COMMAND_DEBOUNCE, IPC_DEDUP_WINDOW,
        IPC_KIND_BACK, IPC_KIND_FULLSCREEN, IPC_KIND_NEXT_EPISODE, IPC_KIND_PREV_EPISODE,
        IPC_KIND_SPEED_CYCLE, SEARCH_DEBOUNCE, SIDEBAR_COLLAPSED_WIDTH_PX,
        SIDEBAR_EXPANDED_WIDTH_PX, STALL_POLL_THRESHOLD,
    };
    use super::{
        history_service::HistoryItem, metadata_service, FallbackReason, MediaRef, WatchlistItem,
    };
    use std::time::{Duration, Instant};

    #[test]
    fn duplicate_hashing_begin_and_stop_transitions_on_library_state() {
        let mut state = super::LibraryState {
            library: Vec::new(),
            library_dirs: Vec::new(),
            library_state: super::LoadState::Ready,
            library_generation: 0,
            library_scan_report: super::library_service::ScanReport::default(),
            library_scan_progress: super::library_service::ScanProgress::default(),
            library_scan_cancel: None,
            library_sizes: std::collections::BTreeMap::new(),
            duplicate_view: false,
            duplicate_hashes: super::library_service::HashCache::new(),
            duplicate_hash_running: false,
            duplicate_hash_progress: super::library_service::HashProgress::default(),
            duplicate_hash_generation: 0,
            duplicate_hash_cancel: None,
            duplicate_hash_message: Some("stale".to_string()),
            duplicate_hash_playback_blocked: std::sync::Arc::new(
                std::sync::atomic::AtomicBool::new(false),
            ),
        };

        let (generation, cancel) = state.begin_hashing(3);
        assert_eq!(generation, 1, "begin_hashing bumps the generation once");
        assert_eq!(
            state.duplicate_hash_generation, 1,
            "state generation matches the returned generation"
        );
        assert!(
            state.duplicate_hash_running,
            "begin_hashing marks the job running"
        );
        assert_eq!(
            state.duplicate_hash_progress,
            super::library_service::HashProgress {
                completed: 0,
                total: 3,
            },
            "begin_hashing resets progress to 0 of total"
        );
        assert!(
            state.duplicate_hash_message.is_none(),
            "begin_hashing clears the stale message"
        );
        assert!(
            !cancel.is_cancelled(),
            "a fresh begin_hashing token is not cancelled"
        );

        state.stop_hashing();
        assert_eq!(
            state.duplicate_hash_generation, 2,
            "stop_hashing bumps the generation again"
        );
        assert!(
            !state.duplicate_hash_running,
            "stop_hashing marks the job not running"
        );
        assert!(
            cancel.is_cancelled(),
            "stop_hashing cancels the running job's token"
        );
        assert!(
            state.duplicate_hash_cancel.is_none(),
            "stop_hashing drops the job's token"
        );
        assert_eq!(
            state.duplicate_hash_message.as_deref(),
            Some("Hashing cancelled."),
            "stop_hashing states the cancellation when a job was running"
        );

        state.stop_hashing();
        assert_eq!(
            state.duplicate_hash_generation, 3,
            "a second stop_hashing still bumps the generation"
        );
        assert!(
            state.duplicate_hash_message.is_none(),
            "stop_hashing with no job running clears the message"
        );
    }

    #[cfg(feature = "vistora-tests")]
    fn explore_test_media(id: &str, title: &str) -> MediaRef {
        MediaRef {
            id: id.to_string(),
            title: title.to_string(),
            ..MediaRef::default()
        }
    }

    /// Build an `ExploreState` with dummy input entities in a
    /// headless GPUI window (the two `Entity<InputState>` fields
    /// cannot be constructed without a context; same harness shape
    /// as `tests/vistora_ui.rs`). Gated on `vistora-tests`, which
    /// enables gpui-kit's `test-support`.
    #[cfg(feature = "vistora-tests")]
    fn explore_state_fixture(cx: &mut gpui_kit::TestAppContext) -> super::ExploreState {
        use gpui_kit::AppContext as _;

        struct FixtureView;
        impl gpui_kit::Render for FixtureView {
            fn render(
                &mut self,
                _window: &mut gpui_kit::Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl gpui_kit::IntoElement {
                gpui_kit::div()
            }
        }

        let mut created = None;
        let _handle = cx.open_window(
            gpui_kit::size(gpui_kit::px(320.), gpui_kit::px(240.)),
            |window, cx| {
                let view = cx.new(|_| FixtureView);
                created = Some((
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                ));
                gpui_kit::base::Root::new(view, window, cx)
            },
        );
        let (explore_query, filter_preset_name) = created.expect("window builder ran");
        super::ExploreState {
            explore_query,
            filter_preset_name,
            catalog_filters: super::CatalogFilters::default(),
            explore_source: super::ExploreSource::Library,
            explore_filters_visible: true,
            explore_catalog: super::PagedCatalog::new(),
            explore_remote_state: super::LoadState::Ready,
            explore_loading_more: false,
            explore_load_error: None,
            explore_generation: 0,
            search_filters: super::CatalogFilters::default(),
        }
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn explore_fetch_begin_first_page_and_stale(cx: &mut gpui_kit::TestAppContext) {
        let mut state = explore_state_fixture(cx);
        state.explore_source = super::ExploreSource::Trending;
        state
            .explore_catalog
            .append_page(1, 3, vec![explore_test_media("a", "A")]);
        state.explore_load_error = Some("stale".to_string());

        let (generation, reset) = state.begin_fetch(false);
        assert_eq!(
            (generation, reset),
            (1, true),
            "a first-page begin bumps generation 0 -> 1 and resets"
        );
        assert_eq!(
            state.explore_generation, 1,
            "state generation matches the returned generation"
        );
        assert!(
            !state.explore_loading_more,
            "a first-page begin is not a load-more"
        );
        assert_eq!(
            state.explore_remote_state,
            super::LoadState::Loading,
            "a first-page begin marks the remote page loading"
        );
        assert!(
            state.explore_catalog.is_empty() && state.explore_catalog.page() == 0,
            "a first-page begin resets the accumulated catalog"
        );
        assert!(
            state.explore_load_error.is_none(),
            "a first-page begin clears the stale load error"
        );

        let applied = state.apply_fetch_outcome(0, Ok((vec![explore_test_media("b", "B")], 3, 1)));
        assert_eq!(
            applied,
            super::FetchApplied::Stale,
            "a superseded generation applies as Stale"
        );
        assert_eq!(
            state.explore_generation, 1,
            "a stale outcome leaves the generation alone"
        );
        assert_eq!(
            state.explore_remote_state,
            super::LoadState::Loading,
            "a stale outcome leaves the loading state alone"
        );
        assert!(
            state.explore_catalog.is_empty(),
            "a stale outcome appends nothing"
        );
        assert!(
            state.explore_load_error.is_none(),
            "a stale outcome leaves the load error alone"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn explore_fetch_apply_complete_and_failed(cx: &mut gpui_kit::TestAppContext) {
        let mut state = explore_state_fixture(cx);
        state.explore_source = super::ExploreSource::Trending;
        state.begin_fetch(false);

        let (generation, reset) = state.begin_fetch(true);
        assert_eq!(
            (generation, reset),
            (2, false),
            "a load-more begin bumps generation 1 -> 2 without resetting"
        );
        assert!(
            state.explore_loading_more,
            "a load-more begin marks the load-more in flight"
        );

        let failed = state.apply_fetch_outcome(generation, Err(()));
        assert_eq!(
            failed,
            super::FetchApplied::Failed,
            "a current failure applies as Failed"
        );
        assert!(
            !state.explore_loading_more,
            "a failed outcome clears the load-more flag"
        );
        assert_eq!(
            state.explore_remote_state,
            super::LoadState::Ready,
            "a failed outcome marks the remote page ready"
        );
        assert_eq!(
            state.explore_load_error.as_deref(),
            Some("TMDB could not be reached. Check your connection and try again."),
            "a failed outcome states the TMDB-unreachable error"
        );

        let (generation, _) = state.begin_fetch(true);
        let complete =
            state.apply_fetch_outcome(generation, Ok((vec![explore_test_media("b", "B")], 3, 1)));
        assert_eq!(
            complete,
            super::FetchApplied::Complete,
            "a current success applies as Complete"
        );
        assert!(!state.explore_loading_more, "completion clears load-more");
        assert_eq!(
            state.explore_remote_state,
            super::LoadState::Ready,
            "completion marks the remote page ready"
        );
        assert!(
            state.explore_load_error.is_none(),
            "completion clears the load error"
        );
        assert_eq!(
            state.explore_catalog.page(),
            1,
            "completion appends the fetched page"
        );
        assert_eq!(
            state.explore_catalog.items().len(),
            1,
            "completion keeps the fetched item"
        );
        assert_eq!(
            state.explore_catalog.items()[0].id,
            "b",
            "completion appends the fetched item"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn explore_fetch_no_api_key_can_load_more_and_next_page(cx: &mut gpui_kit::TestAppContext) {
        let mut state = explore_state_fixture(cx);
        assert!(
            !state.can_load_more(),
            "the Library source never loads more"
        );

        state.explore_source = super::ExploreSource::Popular;
        assert!(
            state.can_load_more(),
            "a remote, ready, idle state can load more"
        );
        state.explore_remote_state = super::LoadState::Loading;
        assert!(
            !state.can_load_more(),
            "a loading first page blocks load-more"
        );
        state.explore_remote_state = super::LoadState::Ready;
        state.explore_loading_more = true;
        assert!(
            !state.can_load_more(),
            "an in-flight load-more blocks another load-more"
        );

        state.explore_load_error = Some("stale".to_string());
        state.note_no_api_key();
        assert_eq!(
            state.explore_remote_state,
            super::LoadState::Ready,
            "the no-key note marks the remote page ready"
        );
        assert!(
            !state.explore_loading_more,
            "the no-key note clears the load-more flag"
        );
        assert!(
            state.explore_load_error.is_none(),
            "the no-key note clears the load error"
        );

        assert_eq!(state.next_page(), 1, "an empty catalog retries from page 1");
        state
            .explore_catalog
            .append_page(1, 3, vec![explore_test_media("a", "A")]);
        assert_eq!(state.next_page(), 2, "page 1 of 3 continues at page 2");
        state
            .explore_catalog
            .append_page(3, 3, vec![explore_test_media("c", "C")]);
        assert_eq!(
            state.next_page(),
            4,
            "at the last page the fallback is one past the loaded page"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn explore_switch_source_transitions(cx: &mut gpui_kit::TestAppContext) {
        let mut state = explore_state_fixture(cx);
        state.explore_generation = 5;
        state.explore_loading_more = true;
        state.explore_remote_state = super::LoadState::Loading;
        state.explore_load_error = Some("stale".to_string());

        let changed = state.switch_source(super::ExploreSource::Library);
        assert!(!changed, "re-selecting Library reports no change");
        assert_eq!(
            state.explore_source,
            super::ExploreSource::Library,
            "switching to Library assigns the source"
        );
        assert_eq!(
            state.explore_generation, 6,
            "switching to Library still bumps the generation (current semantics)"
        );
        assert!(
            !state.explore_loading_more,
            "switching to Library clears the load-more flag"
        );
        assert_eq!(
            state.explore_remote_state,
            super::LoadState::Ready,
            "switching to Library marks the remote page ready"
        );
        assert!(
            state.explore_load_error.is_none(),
            "switching to Library clears the load error"
        );

        let changed = state.switch_source(super::ExploreSource::Trending);
        assert!(changed, "Library -> Trending reports a change");
        assert_eq!(
            state.explore_source,
            super::ExploreSource::Trending,
            "switching to Trending assigns the source"
        );
        assert_eq!(
            state.explore_generation, 6,
            "switching to a remote source leaves the generation to begin_fetch"
        );

        state.explore_loading_more = true;
        state.explore_remote_state = super::LoadState::Loading;
        state.explore_load_error = Some("stale".to_string());
        let changed = state.switch_source(super::ExploreSource::Trending);
        assert!(!changed, "re-selecting Trending reports no change");
        assert_eq!(
            state.explore_generation, 6,
            "re-selecting a remote source does not bump the generation here"
        );
        assert!(
            state.explore_loading_more,
            "re-selecting a remote source leaves the fetch flags to begin_fetch"
        );
        assert_eq!(
            state.explore_remote_state,
            super::LoadState::Loading,
            "re-selecting a remote source leaves the remote state alone"
        );

        let changed = state.switch_source(super::ExploreSource::Popular);
        assert!(changed, "Trending -> Popular reports a change");
        assert_eq!(
            state.explore_generation, 6,
            "a remote-to-remote switch still leaves the generation alone"
        );
    }

    /// Build a `ShellSearchState` with a dummy input entity in a
    /// headless GPUI window (the `Entity<InputState>` field cannot be
    /// constructed without a context; same harness shape as
    /// `explore_state_fixture`). Gated on `vistora-tests`, which
    /// enables gpui-kit's `test-support`.
    #[cfg(feature = "vistora-tests")]
    fn search_state_fixture(cx: &mut gpui_kit::TestAppContext) -> super::ShellSearchState {
        use gpui_kit::AppContext as _;

        struct FixtureView;
        impl gpui_kit::Render for FixtureView {
            fn render(
                &mut self,
                _window: &mut gpui_kit::Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl gpui_kit::IntoElement {
                gpui_kit::div()
            }
        }

        let mut created = None;
        let _handle = cx.open_window(
            gpui_kit::size(gpui_kit::px(320.), gpui_kit::px(240.)),
            |window, cx| {
                let view = cx.new(|_| FixtureView);
                created = Some(cx.new(|cx| super::InputState::new(window, cx)));
                gpui_kit::base::Root::new(view, window, cx)
            },
        );
        let input = created.expect("window builder ran");
        super::ShellSearchState {
            input,
            state: super::SearchState::Idle,
            results: Vec::new(),
            revision: 0,
            recent: Vec::new(),
        }
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn search_bump_revision_increments_returns_new_and_saturates(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = search_state_fixture(cx);
        assert_eq!(
            state.bump_revision(),
            1,
            "first bump returns the new revision"
        );
        assert_eq!(
            state.revision, 1,
            "state revision matches the returned value"
        );
        assert_eq!(state.bump_revision(), 2, "second bump increments again");
        assert_eq!(state.revision, 2, "state revision matches the second bump");

        state.revision = u64::MAX;
        assert_eq!(
            state.bump_revision(),
            u64::MAX,
            "bumping at u64::MAX saturates instead of wrapping"
        );
        assert_eq!(
            state.revision,
            u64::MAX,
            "saturated revision stays at u64::MAX"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn search_reset_to_idle_and_begin_loading_transition(cx: &mut gpui_kit::TestAppContext) {
        let mut state = search_state_fixture(cx);
        state.results = vec![explore_test_media("a", "A")];
        state.state = super::SearchState::Ready {
            query: "dune".to_string(),
            kind: "Title search".to_string(),
        };

        state.reset_to_idle();
        assert_eq!(
            state.state,
            super::SearchState::Idle,
            "reset_to_idle states Idle"
        );
        assert!(state.results.is_empty(), "reset_to_idle clears results");

        state.results = vec![explore_test_media("a", "A")];
        state.begin_loading("dune".to_string());
        assert_eq!(
            state.state,
            super::SearchState::Loading {
                query: "dune".to_string()
            },
            "begin_loading states Loading for the query"
        );
        assert!(state.results.is_empty(), "begin_loading clears results");
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn search_apply_direct_result_sets_hit_and_ready(cx: &mut gpui_kit::TestAppContext) {
        let mut state = search_state_fixture(cx);
        let query = "magnet:?xt=urn:btih:abc";
        state.apply_direct_result(query.to_string(), "Stream", "magnet");

        assert_eq!(state.results.len(), 1, "a direct result is a single hit");
        let hit = &state.results[0];
        assert_eq!(hit.id, query, "direct hit id is the query");
        assert_eq!(hit.title, query, "direct hit title is the query");
        assert_eq!(
            hit.play_target.as_deref(),
            Some(query),
            "direct hit play_target is the query"
        );
        assert_eq!(
            hit.source_label, "Stream",
            "direct hit source_label is the label"
        );
        assert_eq!(
            hit.kind_label, "magnet",
            "direct hit kind_label is the item kind"
        );
        assert_eq!(
            state.state,
            super::SearchState::Ready {
                query: query.to_string(),
                kind: "Direct target".to_string(),
            },
            "a direct result states Ready with the Direct target kind"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn search_apply_search_result_stale_ok_and_failed(cx: &mut gpui_kit::TestAppContext) {
        let mut state = search_state_fixture(cx);
        state.revision = 1;
        state.results = vec![explore_test_media("keep", "Keep")];
        state.state = super::SearchState::Loading {
            query: "dune".to_string(),
        };

        let applied = state.apply_search_result(
            0,
            "dune".to_string(),
            "Title search".to_string(),
            Ok(vec![explore_test_media("stale", "Stale")]),
        );
        assert_eq!(
            applied,
            super::SearchApplied::Stale,
            "a superseded revision applies as Stale"
        );
        assert_eq!(
            state.revision, 1,
            "a stale outcome leaves the revision alone"
        );
        assert_eq!(
            state.state,
            super::SearchState::Loading {
                query: "dune".to_string()
            },
            "a stale outcome leaves the loading state alone"
        );
        assert_eq!(
            state.results.len(),
            1,
            "a stale outcome keeps the prior results"
        );
        assert_eq!(
            state.results[0].id, "keep",
            "a stale outcome mutates nothing"
        );

        let applied = state.apply_search_result(
            1,
            "dune".to_string(),
            "Title search".to_string(),
            Ok(vec![explore_test_media("hit", "Hit")]),
        );
        assert_eq!(
            applied,
            super::SearchApplied::Ready,
            "a current Ok applies as Ready"
        );
        assert_eq!(state.results.len(), 1, "a Ready outcome installs the hits");
        assert_eq!(
            state.results[0].id, "hit",
            "a Ready outcome installs the fetched hit"
        );
        assert_eq!(
            state.state,
            super::SearchState::Ready {
                query: "dune".to_string(),
                kind: "Title search".to_string(),
            },
            "a Ready outcome states Ready with query and kind"
        );

        state.results = vec![explore_test_media("keep", "Keep")];
        state.state = super::SearchState::Loading {
            query: "dune".to_string(),
        };
        let applied = state.apply_search_result(
            1,
            "dune".to_string(),
            "Title search".to_string(),
            Err(crate::vistora::services::error::ServiceError::Message(
                "boom".to_string(),
            )),
        );
        assert_eq!(
            applied,
            super::SearchApplied::Failed,
            "a current Err applies as Failed"
        );
        assert_eq!(
            state.state,
            super::SearchState::Failed {
                query: "dune".to_string(),
                message: "boom".to_string(),
            },
            "a Failed outcome states the error message"
        );
        assert_eq!(
            state.results.len(),
            1,
            "a Failed outcome keeps the prior results"
        );
        assert_eq!(
            state.results[0].id, "keep",
            "a Failed outcome mutates no results"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn search_recents_delegation_records_and_clears(cx: &mut gpui_kit::TestAppContext) {
        let mut state = search_state_fixture(cx);
        assert!(
            !state.record_explicit("dune", false),
            "a non-explicit submit records nothing"
        );
        assert!(
            state.recent.is_empty(),
            "non-explicit recording leaves recents empty"
        );

        assert!(
            state.record_explicit("dune", true),
            "an explicit submit records the query"
        );
        assert_eq!(
            state.recent,
            vec!["dune".to_string()],
            "the explicit query lands in recents"
        );

        assert!(
            state.clear_recents(),
            "clearing a non-empty list reports a change"
        );
        assert!(state.recent.is_empty(), "clear_recents empties the list");
        assert!(
            !state.clear_recents(),
            "clearing an empty list reports no change"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn search_set_recents_replaces_preset(cx: &mut gpui_kit::TestAppContext) {
        let mut state = search_state_fixture(cx);
        state.recent = vec!["stale".to_string()];

        state.set_recents(vec!["dune".to_string(), "arrival".to_string()]);

        assert_eq!(
            state.recent,
            vec!["dune".to_string(), "arrival".to_string()],
            "set_recents replaces the preset recents"
        );
    }

    /// Build a `PaletteShellState` with a dummy input entity in a
    /// headless GPUI window (the `Entity<InputState>` field cannot be
    /// constructed without a context; same harness shape as
    /// `search_state_fixture`). Also returns the input's own focus
    /// handle, so prior-focus tests can install a real
    /// `palette_prior_focus`. Gated on `vistora-tests`, which
    /// enables gpui-kit's `test-support`.
    #[cfg(feature = "vistora-tests")]
    fn palette_state_fixture(
        cx: &mut gpui_kit::TestAppContext,
    ) -> (super::PaletteShellState, super::FocusHandle) {
        use gpui_kit::AppContext as _;

        struct FixtureView;
        impl gpui_kit::Render for FixtureView {
            fn render(
                &mut self,
                _window: &mut gpui_kit::Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl gpui_kit::IntoElement {
                gpui_kit::div()
            }
        }

        let mut created = None;
        let _handle = cx.open_window(
            gpui_kit::size(gpui_kit::px(320.), gpui_kit::px(240.)),
            |window, cx| {
                let view = cx.new(|_| FixtureView);
                let input = cx.new(|cx| super::InputState::new(window, cx));
                let focus = gpui_kit::Focusable::focus_handle(input.read(cx), cx);
                created = Some((input, focus));
                gpui_kit::base::Root::new(view, window, cx)
            },
        );
        let (input, focus) = created.expect("window builder ran");
        (
            super::PaletteShellState {
                palette_input: input,
                palette: super::PaletteState::new(),
                palette_commands: Vec::new(),
                recent_commands: Vec::new(),
                palette_prior_focus: None,
            },
            focus,
        )
    }

    #[cfg(feature = "vistora-tests")]
    fn palette_test_command(
        id: &str,
        title: &str,
        category: super::palette_service::PaletteCategory,
        keywords: &str,
        action: super::PaletteAction,
    ) -> super::PaletteCommand {
        super::PaletteCommand {
            id: id.to_string(),
            title: title.to_string(),
            category,
            keywords: keywords.to_string(),
            action,
        }
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn palette_visible_ids_recents_first_then_query_filtering(cx: &mut gpui_kit::TestAppContext) {
        use super::palette_service::PaletteCategory;

        let (mut state, _focus) = palette_state_fixture(cx);
        state.palette_commands = vec![
            palette_test_command(
                "a-cmd",
                "Alpha",
                PaletteCategory::GoTo,
                "apple fruit",
                super::PaletteAction::GoTo(super::Page::Home),
            ),
            palette_test_command(
                "b-cmd",
                "Beta",
                PaletteCategory::Action,
                "banana doctor",
                super::PaletteAction::ToggleSidebar,
            ),
        ];
        state.recent_commands = vec!["b-cmd".to_string()];

        assert_eq!(
            state.visible_ids(""),
            ["b-cmd", "a-cmd"],
            "an empty query lists recent commands first, then build order"
        );
        assert_eq!(
            state.visible_ids("alp"),
            ["a-cmd"],
            "a title-prefix query keeps only the matching command"
        );
        assert_eq!(
            state.visible_ids("doctor"),
            ["b-cmd"],
            "a keyword-only query keeps only the keyword-matching command"
        );
        assert!(
            state.visible_ids("zzzznope").is_empty(),
            "a query with no matches yields no visible ids"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn palette_rebuild_commands_from_empty_history(cx: &mut gpui_kit::TestAppContext) {
        let (mut state, _focus) = palette_state_fixture(cx);
        state.palette_commands = vec![palette_test_command(
            "stale-cmd",
            "Stale",
            super::palette_service::PaletteCategory::Action,
            "stale",
            super::PaletteAction::ToggleSidebar,
        )];

        state.rebuild_commands(&[]);

        assert_eq!(
            state.palette_commands,
            super::palette_service::build_commands(&[]),
            "empty-history rebuild installs exactly the service command list"
        );
        let go_home = state
            .palette_commands
            .iter()
            .find(|command| command.id == "go-home")
            .expect("go-home command present");
        assert_eq!(
            go_home.action,
            super::PaletteAction::GoTo(super::Page::Home),
            "go-home dispatches the Home page switch"
        );
        assert!(
            !state
                .palette_commands
                .iter()
                .any(|command| command.id.starts_with("play-recent-")),
            "empty history rebuilds no play-recent commands"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn palette_record_recent_move_to_front_and_change_reporting(cx: &mut gpui_kit::TestAppContext) {
        let (mut state, _focus) = palette_state_fixture(cx);

        assert!(state.record_recent("x"), "first record reports a change");
        assert_eq!(
            state.recent_commands,
            ["x"],
            "the recorded id lands in recents"
        );
        assert!(
            !state.record_recent("x"),
            "re-recording the front id changes nothing and reports no change"
        );
        assert_eq!(
            state.recent_commands,
            ["x"],
            "re-recording the front id leaves recents untouched"
        );

        assert!(state.record_recent("y"), "a new id reports a change");
        assert_eq!(
            state.recent_commands,
            ["y", "x"],
            "the newest id lands at the front"
        );
        assert!(
            state.record_recent("x"),
            "re-recording a non-front id moves it and reports a change"
        );
        assert_eq!(
            state.recent_commands,
            ["x", "y"],
            "the re-recorded id moves to the front without duplicating"
        );
        assert!(
            !state.record_recent("  "),
            "a blank id records nothing and reports no change"
        );
        assert_eq!(
            state.recent_commands,
            ["x", "y"],
            "a blank id leaves recents untouched"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn palette_set_recent_commands_replaces_preset(cx: &mut gpui_kit::TestAppContext) {
        let (mut state, _focus) = palette_state_fixture(cx);
        state.recent_commands = vec!["stale-cmd".to_string()];

        state.set_recent_commands(vec!["go-home".to_string(), "toggle-sidebar".to_string()]);

        assert_eq!(
            state.recent_commands,
            vec!["go-home".to_string(), "toggle-sidebar".to_string()],
            "set_recent_commands replaces the preset recent commands"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn palette_take_command_for_run_guards_unknown_and_closes(cx: &mut gpui_kit::TestAppContext) {
        use super::palette_service::PaletteCategory;

        let (mut state, focus) = palette_state_fixture(cx);
        state.palette_commands = vec![
            palette_test_command(
                "a-cmd",
                "Alpha",
                PaletteCategory::GoTo,
                "apple",
                super::PaletteAction::GoTo(super::Page::Home),
            ),
            palette_test_command(
                "b-cmd",
                "Beta",
                PaletteCategory::Action,
                "banana",
                super::PaletteAction::ToggleSidebar,
            ),
        ];
        state.palette_prior_focus = Some(focus.clone());

        assert!(
            state.take_command_for_run("a-cmd").is_none(),
            "a closed palette takes no command for running"
        );
        assert!(
            !state.palette.is_open(),
            "the closed-palette guard leaves the palette closed"
        );
        assert_eq!(
            state.palette_prior_focus,
            Some(focus.clone()),
            "the closed-palette guard leaves the prior focus untouched"
        );

        state
            .palette
            .open(vec!["a-cmd".to_string(), "b-cmd".to_string()]);

        assert!(
            state.take_command_for_run("nope").is_none(),
            "an unknown id takes no command for running"
        );
        assert!(
            state.palette.is_open(),
            "an unknown id leaves the palette open"
        );
        assert_eq!(
            state.palette_prior_focus,
            Some(focus.clone()),
            "an unknown id leaves the prior focus untouched"
        );

        let taken = state
            .take_command_for_run("b-cmd")
            .expect("a known id while open is taken for running");
        assert_eq!(taken.0.id, "b-cmd", "the known command is handed back");
        assert_eq!(
            taken.0.action,
            super::PaletteAction::ToggleSidebar,
            "the handed-back command carries its built action"
        );
        assert_eq!(
            taken.1,
            Some(focus.clone()),
            "the captured prior focus is handed back with the command"
        );
        assert!(
            !state.palette.is_open(),
            "taking a command for running closes the palette"
        );
        assert!(
            state.palette_prior_focus.is_none(),
            "taking the command consumes the stored prior focus"
        );
        assert!(
            state.take_command_for_run("a-cmd").is_none(),
            "a second take after close returns None"
        );
    }

    /// Build a `CollectionsState` with dummy input entities in a
    /// headless GPUI window (the two `Entity<InputState>` fields
    /// cannot be constructed without a context; same harness shape as
    /// `search_state_fixture`). Presets one stale collection and one
    /// stale rating at rev 3 so replacement is observable. Gated on
    /// `vistora-tests`, which enables gpui-kit's `test-support`.
    #[cfg(feature = "vistora-tests")]
    fn collections_state_fixture(cx: &mut gpui_kit::TestAppContext) -> super::CollectionsState {
        use gpui_kit::AppContext as _;

        struct FixtureView;
        impl gpui_kit::Render for FixtureView {
            fn render(
                &mut self,
                _window: &mut gpui_kit::Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl gpui_kit::IntoElement {
                gpui_kit::div()
            }
        }

        let mut created = None;
        let _handle = cx.open_window(
            gpui_kit::size(gpui_kit::px(320.), gpui_kit::px(240.)),
            |window, cx| {
                let view = cx.new(|_| FixtureView);
                created = Some((
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                ));
                gpui_kit::base::Root::new(view, window, cx)
            },
        );
        let (collection_new_name_input, collection_rename_input) =
            created.expect("window builder ran");
        super::CollectionsState {
            collections: vec![super::collections_service::Collection {
                id: "stale".to_string(),
                name: "Stale".to_string(),
                members: Vec::new(),
                created_at: None,
            }],
            collections_rev: 3,
            summaries_cache: std::cell::RefCell::new(None),
            ratings: vec![super::ratings_service::RatingItem {
                id: "stale-1".to_string(),
                title: "Stale One".to_string(),
                kind_label: "movie".to_string(),
                year: Some(2001),
                play_target: Some("Stale One".to_string()),
                tmdb_id: None,
                genres: Vec::new(),
                episode_label: None,
                value: super::ratings_service::RatingValue::Like,
            }],
            selected_collection: None,
            collection_new_name_input,
            collection_rename_input,
            collection_rename_target: None,
            collection_delete_target: None,
        }
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn collections_replace_collections_swaps_and_bumps_rev(cx: &mut gpui_kit::TestAppContext) {
        let mut state = collections_state_fixture(cx);
        let replacement = vec![super::collections_service::Collection {
            id: "c1".to_string(),
            name: "Favorites".to_string(),
            members: Vec::new(),
            created_at: None,
        }];

        state.replace_collections(replacement.clone());

        assert_eq!(
            state.collections, replacement,
            "replace_collections swaps in the replacement collections"
        );
        assert_eq!(
            state.collections_rev, 4,
            "replace_collections bumps the rev 3 -> 4"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn collections_apply_ratings_swaps_and_leaves_rev(cx: &mut gpui_kit::TestAppContext) {
        let mut state = collections_state_fixture(cx);
        let replacement = vec![super::ratings_service::RatingItem {
            id: "movie-1".to_string(),
            title: "Movie One".to_string(),
            kind_label: "movie".to_string(),
            year: Some(2001),
            play_target: Some("Movie One".to_string()),
            tmdb_id: None,
            genres: Vec::new(),
            episode_label: None,
            value: super::ratings_service::RatingValue::Dislike,
        }];

        state.apply_ratings(replacement.clone());

        assert_eq!(
            state.ratings, replacement,
            "apply_ratings swaps in the replacement ratings"
        );
        assert_eq!(
            state.collections_rev, 3,
            "apply_ratings leaves the collections rev untouched"
        );
    }

    /// Build a `SettingsFormState` with dummy input entities in a
    /// headless GPUI window (the eight `Entity<InputState>` fields
    /// cannot be constructed without a context; same harness shape
    /// as `explore_state_fixture`). The eight entities are distinct
    /// so `seed_pairs` entity identity is observable by index.
    /// Gated on `vistora-tests`, which enables gpui-kit's
    /// `test-support`.
    #[cfg(feature = "vistora-tests")]
    fn settings_form_state_fixture(cx: &mut gpui_kit::TestAppContext) -> super::SettingsFormState {
        use gpui_kit::AppContext as _;

        struct FixtureView;
        impl gpui_kit::Render for FixtureView {
            fn render(
                &mut self,
                _window: &mut gpui_kit::Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl gpui_kit::IntoElement {
                gpui_kit::div()
            }
        }

        let mut created = None;
        let _handle = cx.open_window(
            gpui_kit::size(gpui_kit::px(320.), gpui_kit::px(240.)),
            |window, cx| {
                let view = cx.new(|_| FixtureView);
                created = Some((
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                ));
                gpui_kit::base::Root::new(view, window, cx)
            },
        );
        let (
            settings_player,
            settings_subtitle,
            settings_library,
            settings_ytdlp,
            settings_tmdb,
            settings_vpn,
            settings_artwork_cap,
            settings_backup_path,
        ) = created.expect("window builder ran");
        super::SettingsFormState {
            settings: super::UserSettings {
                player: "mpv".to_string(),
                subtitle_lang: None,
                library_dirs: vec!["/a".to_string(), "/b".to_string()],
                ytdlp_bin: Some("yt-dlp".to_string()),
                tmdb_api_key: None,
                vpn_iface: Some("wg0".to_string()),
                artwork_cache_cap_mib: 256,
                ..super::UserSettings::default()
            },
            settings_player,
            settings_subtitle,
            settings_library,
            settings_ytdlp,
            settings_tmdb,
            settings_vpn,
            settings_artwork_cap,
            settings_backup_path,
            storage_confirm: None,
            storage_message: None,
        }
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_collect_form_maps_field_strings(cx: &mut gpui_kit::TestAppContext) {
        let state = settings_form_state_fixture(cx);

        let (settings, cap_invalid) =
            state.collect_form("mpv --fs", "en", "a; ;b ;", "yt-dlp", "", "wg0", "1024");

        assert!(!cap_invalid, "a numeric cap parses cleanly");
        assert_eq!(settings.player, "mpv --fs", "player comes from the field");
        assert_eq!(
            settings.subtitle_lang.as_deref(),
            Some("en"),
            "a present subtitle language maps to Some"
        );
        assert_eq!(
            settings.library_dirs,
            vec!["a".to_string(), "b".to_string()],
            "blank library entries are dropped, order kept"
        );
        assert_eq!(
            settings.ytdlp_bin.as_deref(),
            Some("yt-dlp"),
            "a present yt-dlp override maps to Some"
        );
        assert_eq!(
            settings.tmdb_api_key, None,
            "an empty TMDB key maps to None"
        );
        assert_eq!(
            settings.vpn_iface.as_deref(),
            Some("wg0"),
            "a present VPN iface maps to Some"
        );
        assert_eq!(
            settings.artwork_cache_cap_mib, 1024,
            "a valid cap is taken from the field"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_collect_form_preserves_in_memory_fields(cx: &mut gpui_kit::TestAppContext) {
        let mut state = settings_form_state_fixture(cx);
        state.settings.quality_cap = Some(720);
        state.settings.playback_mode = super::PlaybackMode::AlwaysExternal;
        state.settings.profile = "kids".to_string();
        state.settings.playback_speed = 2.0;
        state.settings.player_volume = 0.5;
        state.settings.player_muted = true;
        state.settings.autoplay_next_episode = true;
        state.settings.autoplay_countdown_secs = 5;
        state.settings.audio_track = Some(2);
        state.settings.subtitle_size = 150;
        state.settings.subtitle_delay_secs = 1.5;
        state.settings.catalog_filters = super::CatalogFilters {
            genres: vec!["Drama".to_string()],
            min_rating: Some(7.0),
            ..super::CatalogFilters::default()
        };
        state.settings.hash_duplicates = true;
        let filters_before = state.settings.catalog_filters.clone();

        let (settings, cap_invalid) = state.collect_form("mpv", "", "", "", "", "", "256");

        assert!(!cap_invalid, "a numeric cap parses cleanly");
        assert_eq!(
            settings.quality_cap,
            Some(720),
            "the cycled quality cap is preserved"
        );
        assert_eq!(
            settings.playback_mode,
            super::PlaybackMode::AlwaysExternal,
            "the playback mode is preserved"
        );
        assert!(
            !settings.embedded_player,
            "normalized derives embedded_player from the mode"
        );
        assert!(settings.safe_filter, "safe_filter always saves true");
        assert_eq!(settings.profile, "kids", "the active profile is preserved");
        assert_eq!(
            settings.playback_speed, 2.0,
            "the in-memory speed is preserved"
        );
        assert_eq!(
            settings.player_volume, 0.5,
            "the in-memory volume is preserved"
        );
        assert!(
            settings.player_muted,
            "the in-memory muted flag is preserved"
        );
        assert!(
            settings.autoplay_next_episode,
            "the autoplay-next toggle is preserved"
        );
        assert_eq!(
            settings.autoplay_countdown_secs, 5,
            "the autoplay countdown is preserved"
        );
        assert_eq!(
            settings.audio_track,
            Some(2),
            "the preferred audio track is preserved"
        );
        assert_eq!(
            settings.subtitle_size, 150,
            "the preferred subtitle size is preserved"
        );
        assert_eq!(
            settings.subtitle_delay_secs, 1.5,
            "the preferred subtitle delay is preserved"
        );
        assert_eq!(
            settings.catalog_filters, filters_before,
            "the in-memory filter set is preserved"
        );
        assert_eq!(
            settings.filter_presets, state.settings.filter_presets,
            "the in-memory filter presets are preserved"
        );
        assert!(settings.hash_duplicates, "the hashing opt-in is preserved");
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_collect_form_empty_optionals_invalid_cap_and_normalized(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = settings_form_state_fixture(cx);
        state.settings.playback_speed = 99.0;
        state.settings.subtitle_size = 10;

        let (settings, cap_invalid) = state.collect_form("mpv", "", "", "", "", "", "abc");

        assert!(cap_invalid, "a non-numeric cap is reported invalid");
        assert_eq!(
            settings.artwork_cache_cap_mib, 256,
            "an unparseable cap keeps the current value"
        );
        assert_eq!(settings.subtitle_lang, None, "empty subtitle maps to None");
        assert_eq!(settings.ytdlp_bin, None, "empty yt-dlp maps to None");
        assert_eq!(settings.tmdb_api_key, None, "empty TMDB key maps to None");
        assert_eq!(settings.vpn_iface, None, "empty VPN iface maps to None");
        assert!(
            settings.library_dirs.is_empty(),
            "an empty library field yields no dirs"
        );
        assert_eq!(
            settings.playback_speed, 4.0,
            "normalized clamps the preserved speed to the bridge range"
        );
        assert_eq!(
            settings.subtitle_size, 50,
            "normalized clamps the preserved subtitle size to the bridge range"
        );

        let (settings, cap_invalid) = state.collect_form("mpv", "", "", "", "", "", "1");
        assert!(!cap_invalid, "a numeric cap parses cleanly");
        assert_eq!(
            settings.artwork_cache_cap_mib, 16,
            "a valid cap is sanitized up to the minimum"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_seed_pairs_values_and_entities_in_order(cx: &mut gpui_kit::TestAppContext) {
        let state = settings_form_state_fixture(cx);

        let pairs = state.seed_pairs();

        assert_eq!(pairs.len(), 7, "seven form fields are seeded");
        assert_eq!(pairs[0].1, "mpv", "player seeds first");
        assert_eq!(pairs[1].1, "", "a missing subtitle language seeds empty");
        assert_eq!(pairs[2].1, "/a; /b", "library dirs join with '; '");
        assert_eq!(pairs[3].1, "yt-dlp", "the yt-dlp override seeds");
        assert_eq!(pairs[4].1, "", "a missing TMDB key seeds empty");
        assert_eq!(pairs[5].1, "wg0", "the VPN iface seeds");
        assert_eq!(pairs[6].1, "256", "the artwork cap seeds as its decimal");
        assert_eq!(pairs[0].0, state.settings_player, "pair 0 targets player");
        assert_eq!(
            pairs[1].0, state.settings_subtitle,
            "pair 1 targets subtitle"
        );
        assert_eq!(pairs[2].0, state.settings_library, "pair 2 targets library");
        assert_eq!(pairs[3].0, state.settings_ytdlp, "pair 3 targets yt-dlp");
        assert_eq!(pairs[4].0, state.settings_tmdb, "pair 4 targets TMDB");
        assert_eq!(pairs[5].0, state.settings_vpn, "pair 5 targets VPN");
        assert_eq!(
            pairs[6].0, state.settings_artwork_cap,
            "pair 6 targets the artwork cap"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_storage_begin_confirm_sets_confirm_and_clears_message(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = settings_form_state_fixture(cx);
        state.storage_message = Some("stale".to_string());

        state.begin_confirm(super::pages::settings::StorageConfirm::ClearArtwork);

        assert_eq!(
            state.storage_confirm,
            Some(super::pages::settings::StorageConfirm::ClearArtwork),
            "begin_confirm records the pending confirmation"
        );
        assert!(
            state.storage_message.is_none(),
            "begin_confirm clears the stale message"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_storage_cancel_confirm_clears_confirm_and_keeps_message(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = settings_form_state_fixture(cx);
        state.storage_confirm = Some(super::pages::settings::StorageConfirm::ClearArtwork);
        state.storage_message = Some("keep".to_string());

        state.cancel_confirm();

        assert!(
            state.storage_confirm.is_none(),
            "cancel_confirm clears the pending confirmation"
        );
        assert_eq!(
            state.storage_message.as_deref(),
            Some("keep"),
            "cancel_confirm leaves the message untouched"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_storage_begin_storage_op_clears_confirm_and_sets_working_message(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = settings_form_state_fixture(cx);
        state.storage_confirm = Some(super::pages::settings::StorageConfirm::ClearArtwork);
        state.storage_message = Some("stale".to_string());

        state.begin_storage_op();

        assert!(
            state.storage_confirm.is_none(),
            "begin_storage_op clears the pending confirmation"
        );
        assert_eq!(
            state.storage_message.as_deref(),
            Some("Working…"),
            "begin_storage_op posts the working message"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_storage_apply_storage_result_ok_sets_message_and_true(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = settings_form_state_fixture(cx);

        let succeeded = state.apply_storage_result(&Ok("done".to_string()));

        assert!(succeeded, "an Ok result reports success");
        assert_eq!(
            state.storage_message.as_deref(),
            Some("done"),
            "an Ok result posts its message"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_storage_apply_storage_result_err_sets_failure_message_and_false(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = settings_form_state_fixture(cx);

        let succeeded = state.apply_storage_result(&Err(
            crate::vistora::services::error::ServiceError::Message("boom".to_string()),
        ));

        assert!(!succeeded, "an Err result reports failure");
        assert_eq!(
            state.storage_message.as_deref(),
            Some("Storage operation failed: boom"),
            "an Err result posts the failure line"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_apply_volume_muted_sanitizes_and_sets_muted(cx: &mut gpui_kit::TestAppContext) {
        let mut state = settings_form_state_fixture(cx);

        state.apply_volume_muted(2.0, true);
        assert_eq!(
            state.settings.player_volume, 1.0,
            "volume above 1.0 clamps to 1.0"
        );
        assert!(state.settings.player_muted, "muted is stored verbatim");

        state.apply_volume_muted(f32::NAN, false);
        assert_eq!(
            state.settings.player_volume, 1.0,
            "non-finite volume falls back to the 1.0 default"
        );
        assert!(!state.settings.player_muted, "unmuted is stored verbatim");

        state.apply_volume_muted(-1.0, false);
        assert_eq!(
            state.settings.player_volume, 0.0,
            "negative volume clamps to 0.0"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_apply_playback_speed_sanitizes(cx: &mut gpui_kit::TestAppContext) {
        let mut state = settings_form_state_fixture(cx);

        state.apply_playback_speed(99.0);
        assert_eq!(
            state.settings.playback_speed, 4.0,
            "speed above the bridge range clamps to 4.0"
        );
        state.apply_playback_speed(0.0);
        assert_eq!(
            state.settings.playback_speed, 0.25,
            "speed below the bridge range clamps to 0.25"
        );
        state.apply_playback_speed(f32::NAN);
        assert_eq!(
            state.settings.playback_speed, 1.0,
            "non-finite speed falls back to the 1.0 default"
        );
        state.apply_playback_speed(1.5);
        assert_eq!(
            state.settings.playback_speed, 1.5,
            "an in-range speed is stored verbatim"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_apply_subtitle_and_audio_prefs_store_sanitized(cx: &mut gpui_kit::TestAppContext) {
        let mut state = settings_form_state_fixture(cx);

        state.apply_subtitle_size_pref(999);
        assert_eq!(
            state.settings.subtitle_size, 300,
            "subtitle size clamps to the 300 ceiling"
        );
        state.apply_subtitle_size_pref(10);
        assert_eq!(
            state.settings.subtitle_size, 50,
            "subtitle size clamps to the 50 floor"
        );

        state.apply_subtitle_delay_pref(0.26);
        assert_eq!(
            state.settings.subtitle_delay_secs, 0.5,
            "subtitle delay snaps to the 0.5s grid"
        );
        state.apply_subtitle_delay_pref(-99.0);
        assert_eq!(
            state.settings.subtitle_delay_secs, -10.0,
            "subtitle delay clamps to -10.0"
        );

        state.apply_audio_track_pref(2);
        assert_eq!(
            state.settings.audio_track,
            Some(2),
            "the chosen audio track index is stored"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_apply_catalog_filters_normalizes(cx: &mut gpui_kit::TestAppContext) {
        let mut state = settings_form_state_fixture(cx);
        let filters = super::CatalogFilters {
            genres: vec![
                " Drama ".to_string(),
                " ".to_string(),
                "drama".to_string(),
                "Comedy".to_string(),
            ],
            min_rating: Some(99.0),
            min_seeds: -5,
            query: " dark ".to_string(),
            ..super::CatalogFilters::default()
        };

        state.apply_catalog_filters(&filters);

        assert_eq!(
            state.settings.catalog_filters.genres,
            ["Drama".to_string(), "Comedy".to_string()],
            "genres are trimmed, blank-dropped, and case-insensitively deduped"
        );
        assert_eq!(
            state.settings.catalog_filters.min_rating,
            Some(10.0),
            "min_rating clamps to 10.0"
        );
        assert_eq!(
            state.settings.catalog_filters.min_seeds, 0,
            "a negative min_seeds floor raises to 0"
        );
        assert_eq!(
            state.settings.catalog_filters.query, " dark ",
            "the query is preserved verbatim by normalization"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_apply_filter_preset_upserts_and_reports_change(cx: &mut gpui_kit::TestAppContext) {
        let mut state = settings_form_state_fixture(cx);
        let drama = super::CatalogFilters {
            genres: vec![" Drama ".to_string()],
            ..super::CatalogFilters::default()
        };

        assert!(
            state.apply_filter_preset("  Movie Night ", drama),
            "a new preset reports a change"
        );
        assert_eq!(
            state.settings.filter_presets.len(),
            1,
            "the new preset is stored"
        );
        assert_eq!(
            state.settings.filter_presets[0].name, "Movie Night",
            "the preset name is trimmed"
        );
        assert_eq!(
            state.settings.filter_presets[0].filters.genres,
            ["Drama".to_string()],
            "the preset filters are normalized on save"
        );

        let comedy = super::CatalogFilters {
            genres: vec!["Comedy".to_string()],
            ..super::CatalogFilters::default()
        };
        assert!(
            state.apply_filter_preset("movie night", comedy.clone()),
            "re-saving under a differently cased same name reports a change"
        );
        assert_eq!(
            state.settings.filter_presets.len(),
            1,
            "a case-insensitive duplicate replaces, latest casing wins"
        );
        assert_eq!(
            state.settings.filter_presets[0].name, "movie night",
            "the latest casing is kept"
        );

        assert!(
            !state.apply_filter_preset("movie night", comedy),
            "re-saving the identical preset reports no change"
        );
        assert!(
            !state.apply_filter_preset("   ", super::CatalogFilters::default()),
            "a blank name changes nothing"
        );
        assert_eq!(
            state.settings.filter_presets.len(),
            1,
            "blank and unchanged saves leave the list alone"
        );
    }

    fn pin_gate_fixture() -> super::PinGateState {
        super::PinGateState {
            slug: "alice".to_string(),
            label: "Alice".to_string(),
            corrupt: false,
            throttle: super::PinThrottle::new(),
            message: None,
            verifying: false,
        }
    }

    #[test]
    fn pin_gate_throttled_message_none_when_fresh_and_sets_message_when_throttled() {
        let mut gate = pin_gate_fixture();
        gate.message = Some("keep".to_string());
        let now = Instant::now();
        assert_eq!(
            gate.throttled_message(now),
            None,
            "a fresh gate is not throttled"
        );
        assert_eq!(
            gate.message.as_deref(),
            Some("keep"),
            "an unthrottled check leaves the message untouched"
        );

        gate.throttle.record_failure(now);
        let retry_after = gate.throttle.retry_after(now);
        let expected_secs = retry_after.as_secs() + u64::from(retry_after.subsec_millis() > 0);
        assert_eq!(
            gate.throttled_message(now),
            Some(expected_secs),
            "a throttled gate returns the seconds remaining"
        );
        assert!(
            expected_secs >= 1,
            "the throttled wait is at least one second: {expected_secs}"
        );
        let expected_message =
            format!("Too many incorrect attempts. Try again in {expected_secs}s.");
        assert_eq!(
            gate.message.as_deref(),
            Some(expected_message.as_str()),
            "a throttled gate states the generic wait"
        );
    }

    #[test]
    fn pin_gate_begin_verifying_sets_flag_and_clears_message() {
        let mut gate = pin_gate_fixture();
        gate.message = Some("stale".to_string());

        gate.begin_verifying();

        assert!(
            gate.verifying,
            "begin_verifying marks verification in flight"
        );
        assert!(
            gate.message.is_none(),
            "begin_verifying clears the stale message"
        );
    }

    #[test]
    fn pin_gate_apply_failure_incorrect_records_throttle_and_generic_message() {
        let mut gate = pin_gate_fixture();
        gate.verifying = true;

        gate.apply_failure_outcome(&Ok(super::PinVerify::Incorrect));

        assert!(!gate.verifying, "an incorrect PIN ends verification");
        assert_eq!(
            gate.throttle.failures(),
            1,
            "an incorrect PIN escalates the throttle once"
        );
        assert_eq!(
            gate.message.as_deref(),
            Some(super::profile_service::PIN_INCORRECT_MESSAGE),
            "an incorrect PIN shows the generic message"
        );
    }

    #[test]
    fn pin_gate_apply_failure_corrupt_marks_corrupt_without_throttle() {
        let mut gate = pin_gate_fixture();
        gate.verifying = true;

        gate.apply_failure_outcome(&Ok(super::PinVerify::Corrupt));

        assert!(!gate.verifying, "a corrupt credential ends verification");
        assert!(gate.corrupt, "a corrupt credential locks the gate");
        assert_eq!(
            gate.message.as_deref(),
            Some("This profile's PIN data is damaged and it stays locked."),
            "a corrupt credential states the damaged message"
        );
        assert_eq!(
            gate.throttle.failures(),
            0,
            "a corrupt credential does not escalate the throttle"
        );
    }

    #[test]
    fn pin_gate_apply_failure_err_stays_generic_without_throttle() {
        let mut gate = pin_gate_fixture();
        gate.verifying = true;

        gate.apply_failure_outcome(&Err(
            crate::vistora::services::error::ServiceError::Message("boom".to_string()),
        ));

        assert!(!gate.verifying, "an error ends verification");
        assert_eq!(
            gate.message.as_deref(),
            Some(super::profile_service::PIN_INCORRECT_MESSAGE),
            "an error stays behind the generic message"
        );
        assert_eq!(
            gate.throttle.failures(),
            0,
            "an error does not escalate the throttle"
        );
    }

    /// Build a `ProfilesState` with dummy input entities in a
    /// headless GPUI window (the eight `Entity<InputState>` fields
    /// cannot be constructed without a context; same harness shape
    /// as `explore_state_fixture`). Gated on `vistora-tests`, which
    /// enables gpui-kit's `test-support`.
    #[cfg(feature = "vistora-tests")]
    fn profiles_state_fixture(cx: &mut gpui_kit::TestAppContext) -> super::ProfilesState {
        use gpui_kit::AppContext as _;

        struct FixtureView;
        impl gpui_kit::Render for FixtureView {
            fn render(
                &mut self,
                _window: &mut gpui_kit::Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl gpui_kit::IntoElement {
                gpui_kit::div()
            }
        }

        let mut created = None;
        let _handle = cx.open_window(
            gpui_kit::size(gpui_kit::px(320.), gpui_kit::px(240.)),
            |window, cx| {
                let view = cx.new(|_| FixtureView);
                created = Some((
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                ));
                gpui_kit::base::Root::new(view, window, cx)
            },
        );
        let (
            profile_new_slug,
            profile_new_name,
            profile_rename_input,
            profile_delete_input,
            pin_gate_input,
            profile_pin_current,
            profile_pin_new,
            profile_pin_confirm,
        ) = created.expect("window builder ran");
        super::ProfilesState {
            current_profile: super::Profile::new("alice"),
            profiles: vec![super::Profile::new("stale")],
            profiles_ignored: 99,
            profile_new_avatar: super::Avatar::default(),
            profile_new_slug,
            profile_new_name,
            profile_rename_input,
            profile_delete_input,
            profile_rename_target: None,
            profile_delete_target: None,
            profile_message: None,
            profile_boot_error: None,
            pin_gate: None,
            pin_gate_input,
            profile_pin_current,
            profile_pin_new,
            profile_pin_confirm,
            profile_pin_target: None,
        }
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_apply_profile_list_replaces_profiles_and_ignored(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = profiles_state_fixture(cx);

        state.apply_profile_list(super::profile_service::ProfileList {
            profiles: vec![super::Profile::new("alice"), super::Profile::new("")],
            ignored_entries: 2,
        });

        let slugs: Vec<&str> = state
            .profiles
            .iter()
            .map(|profile| profile.slug.as_str())
            .collect();
        assert_eq!(
            slugs,
            vec!["alice", ""],
            "apply_profile_list replaces the listed profiles"
        );
        assert_eq!(
            state.profiles_ignored, 2,
            "apply_profile_list replaces the ignored-entry count"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_begin_and_cancel_rename_transitions(cx: &mut gpui_kit::TestAppContext) {
        let mut state = profiles_state_fixture(cx);
        state.profile_message = Some("stale".to_string());

        state.begin_rename("alice".to_string());

        assert_eq!(
            state.profile_rename_target.as_deref(),
            Some("alice"),
            "begin_rename sets the rename target"
        );
        assert_eq!(
            state.profile_message, None,
            "begin_rename clears the message"
        );

        state.profile_message = Some("keep".to_string());
        state.cancel_rename();

        assert_eq!(
            state.profile_rename_target, None,
            "cancel_rename clears the target"
        );
        assert_eq!(
            state.profile_message.as_deref(),
            Some("keep"),
            "cancel_rename preserves the message"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_begin_and_cancel_delete_transitions(cx: &mut gpui_kit::TestAppContext) {
        let mut state = profiles_state_fixture(cx);
        state.profile_message = Some("stale".to_string());

        state.begin_delete("alice".to_string());

        assert_eq!(
            state.profile_delete_target.as_deref(),
            Some("alice"),
            "begin_delete sets the delete target"
        );
        assert_eq!(
            state.profile_message, None,
            "begin_delete clears the message"
        );

        state.profile_message = Some("keep".to_string());
        state.cancel_delete();

        assert_eq!(
            state.profile_delete_target, None,
            "cancel_delete clears the target"
        );
        assert_eq!(
            state.profile_message.as_deref(),
            Some("keep"),
            "cancel_delete preserves the message"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_begin_and_cancel_pin_transitions(cx: &mut gpui_kit::TestAppContext) {
        let mut state = profiles_state_fixture(cx);
        state.profile_message = Some("stale".to_string());

        state.begin_pin("alice".to_string());

        assert_eq!(
            state.profile_pin_target.as_deref(),
            Some("alice"),
            "begin_pin sets the PIN target"
        );
        assert_eq!(state.profile_message, None, "begin_pin clears the message");

        state.profile_message = Some("keep".to_string());
        state.cancel_pin_target();

        assert_eq!(
            state.profile_pin_target, None,
            "cancel_pin_target clears the target"
        );
        assert_eq!(
            state.profile_message.as_deref(),
            Some("keep"),
            "cancel_pin_target preserves the message"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_cycle_new_avatar_advances(cx: &mut gpui_kit::TestAppContext) {
        let mut state = profiles_state_fixture(cx);
        let before = state.profile_new_avatar;

        state.cycle_new_avatar();

        assert_ne!(
            state.profile_new_avatar, before,
            "cycle_new_avatar advances the avatar"
        );
        assert_eq!(
            state.profile_new_avatar,
            before.next(),
            "cycle_new_avatar moves to the next avatar"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_complete_rename_clears_target_and_reports(cx: &mut gpui_kit::TestAppContext) {
        let mut state = profiles_state_fixture(cx);
        state.profile_rename_target = Some("alice".to_string());

        state.complete_rename("alice");

        assert_eq!(
            state.profile_rename_target, None,
            "complete_rename clears the target"
        );
        assert_eq!(
            state.profile_message.as_deref(),
            Some("Renamed alice"),
            "complete_rename reports the rename"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_complete_and_refuse_delete_transitions(cx: &mut gpui_kit::TestAppContext) {
        let mut state = profiles_state_fixture(cx);
        state.profile_delete_target = Some("alice".to_string());

        state.refuse_delete_mismatch("alice");

        assert_eq!(
            state.profile_message.as_deref(),
            Some("Type alice exactly to delete it"),
            "refuse_delete_mismatch reports the exact typed slug required"
        );
        assert_eq!(
            state.profile_delete_target.as_deref(),
            Some("alice"),
            "refuse_delete_mismatch leaves the delete target pending"
        );

        state.complete_delete("alice");

        assert_eq!(
            state.profile_delete_target, None,
            "complete_delete clears the target"
        );
        assert_eq!(
            state.profile_message.as_deref(),
            Some("Deleted profile alice"),
            "complete_delete reports the deletion"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_apply_pin_success_matching_slug_replaces_current(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = profiles_state_fixture(cx);
        state.profile_pin_target = Some("alice".to_string());
        let mut updated = super::Profile::new("alice");
        updated.display_name = "Alice A.".to_string();
        updated.avatar = super::profile_service::Avatar::Ember;

        state.apply_pin_success(&updated, "PIN updated for");

        assert_eq!(
            state.current_profile, updated,
            "apply_pin_success replaces the current profile on a matching slug"
        );
        assert_eq!(
            state.profile_pin_target, None,
            "apply_pin_success clears the PIN target"
        );
        assert_eq!(
            state.profile_message.as_deref(),
            Some("PIN updated for Alice A."),
            "apply_pin_success reports success with the profile label"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_apply_pin_success_non_matching_slug_keeps_current(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = profiles_state_fixture(cx);
        let before = state.current_profile.clone();
        state.profile_pin_target = Some("bob".to_string());
        let mut other = super::Profile::new("bob");
        other.display_name = "Bob".to_string();

        state.apply_pin_success(&other, "PIN updated for");

        assert_eq!(
            state.current_profile, before,
            "apply_pin_success keeps the current profile on a non-matching slug"
        );
        assert_eq!(
            state.profile_pin_target, None,
            "apply_pin_success clears the PIN target"
        );
        assert_eq!(
            state.profile_message.as_deref(),
            Some("PIN updated for Bob"),
            "apply_pin_success reports success with the profile label"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_take_pin_gate_takes_once_then_none(cx: &mut gpui_kit::TestAppContext) {
        let mut state = profiles_state_fixture(cx);
        assert!(
            state.take_pin_gate().is_none(),
            "take_pin_gate on an absent gate returns None"
        );

        state.pin_gate = Some(pin_gate_fixture());
        let gate = state
            .take_pin_gate()
            .expect("take_pin_gate hands back the pending gate");
        assert_eq!(gate.slug, "alice", "the taken gate is the pending gate");
        assert!(
            state.pin_gate.is_none(),
            "take_pin_gate clears the pending gate"
        );
        assert!(
            state.take_pin_gate().is_none(),
            "a second take_pin_gate returns None"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_fail_boot_sets_and_returns_message(cx: &mut gpui_kit::TestAppContext) {
        let mut state = profiles_state_fixture(cx);
        state.profile_boot_error = Some("stale".to_string());

        let returned = state.fail_boot("boom".to_string());

        assert_eq!(
            returned, "boom",
            "fail_boot returns the message it recorded"
        );
        assert_eq!(
            state.profile_boot_error.as_deref(),
            Some("boom"),
            "fail_boot records the message as the boot error"
        );
    }

    fn library_state_fixture() -> super::LibraryState {
        super::LibraryState {
            library: Vec::new(),
            library_dirs: Vec::new(),
            library_state: super::LoadState::Ready,
            library_generation: 0,
            library_scan_report: super::library_service::ScanReport::default(),
            library_scan_progress: super::library_service::ScanProgress::default(),
            library_scan_cancel: None,
            library_sizes: std::collections::BTreeMap::new(),
            duplicate_view: false,
            duplicate_hashes: super::library_service::HashCache::new(),
            duplicate_hash_running: false,
            duplicate_hash_progress: super::library_service::HashProgress::default(),
            duplicate_hash_generation: 0,
            duplicate_hash_cancel: None,
            duplicate_hash_message: None,
            duplicate_hash_playback_blocked: std::sync::Arc::new(
                std::sync::atomic::AtomicBool::new(false),
            ),
        }
    }

    fn scan_test_file_hash(
        path: &str,
        sha256: &str,
        size: u64,
    ) -> super::library_service::FileHash {
        super::library_service::FileHash {
            path: path.to_string(),
            sha256: sha256.to_string(),
            size: Some(size),
            modified: None,
        }
    }

    #[test]
    fn library_scan_begin_scan_bumps_generation_and_installs_token() {
        let mut state = library_state_fixture();
        state.library_scan_progress = super::library_service::ScanProgress {
            files_seen: 7,
            dirs_seen: 3,
        };

        let (generation, cancel) = state.begin_scan();
        assert_eq!(generation, 1, "begin_scan bumps generation 0 -> 1");
        assert_eq!(
            state.library_generation, 1,
            "state generation matches the returned generation"
        );
        assert_eq!(
            state.library_state,
            super::LoadState::Loading,
            "begin_scan marks the scan loading"
        );
        assert!(
            state
                .library_scan_cancel
                .as_ref()
                .is_some_and(|token| !token.is_cancelled()),
            "begin_scan installs a fresh, uncancelled token"
        );
        assert!(
            !cancel.is_cancelled(),
            "the returned begin_scan token is not cancelled"
        );
        assert_eq!(
            state.library_scan_progress,
            super::library_service::ScanProgress::default(),
            "begin_scan resets the progress mirror"
        );
        assert!(
            state.is_scan_current(generation),
            "the fresh generation is scan-current while loading"
        );
        assert!(
            !state.is_scan_current(0),
            "the previous generation is no longer scan-current"
        );

        state.library_scan_progress = super::library_service::ScanProgress {
            files_seen: 9,
            dirs_seen: 4,
        };
        let (generation, cancel) = state.begin_scan();
        assert_eq!(generation, 2, "a second begin_scan bumps generation to 2");
        assert_eq!(
            state.library_generation, 2,
            "state generation matches the second returned generation"
        );
        assert!(
            !cancel.is_cancelled(),
            "the second begin_scan token is fresh and uncancelled"
        );
        assert_eq!(
            state.library_scan_progress,
            super::library_service::ScanProgress::default(),
            "the second begin_scan resets the progress mirror again"
        );
        assert!(
            state.is_scan_current(2),
            "the second generation is scan-current while loading"
        );
        assert!(
            !state.is_scan_current(1),
            "the first generation is stale after the second begin_scan"
        );
    }

    #[test]
    fn library_scan_apply_complete_replaces_library_and_prunes_hashes() {
        let mut state = library_state_fixture();
        let (generation, _) = state.begin_scan();
        state.library = vec![MediaRef {
            id: "/lib/Old (2000).mkv".to_string(),
            title: "Old".to_string(),
            ..MediaRef::default()
        }];
        state.library_scan_progress = super::library_service::ScanProgress {
            files_seen: 4,
            dirs_seen: 2,
        };
        state.duplicate_hashes.insert(
            "/lib/Stale (1999).mkv".to_string(),
            scan_test_file_hash("/lib/Stale (1999).mkv", "stale", 999),
        );
        state.duplicate_hashes.insert(
            "/lib/New (2024).mkv".to_string(),
            scan_test_file_hash("/lib/New (2024).mkv", "valid", 123),
        );

        let report = super::library_service::ScanReport {
            missing_dirs: vec![std::path::PathBuf::from("/missing")],
            ..Default::default()
        };
        let sizes = std::collections::BTreeMap::from([("/lib/New (2024).mkv".to_string(), 123)]);
        let applied = state.apply_scan_outcome(
            generation,
            vec!["/lib".to_string()],
            super::library_service::IndexedScanOutcome::Complete(
                vec![MediaRef {
                    id: "/lib/New (2024).mkv".to_string(),
                    title: "New".to_string(),
                    ..MediaRef::default()
                }],
                report.clone(),
                sizes.clone(),
            ),
        );

        assert_eq!(
            applied,
            super::ScanApplied::Complete,
            "a current completion applies as Complete"
        );
        assert_eq!(
            state.library_dirs,
            vec!["/lib".to_string()],
            "a complete scan replaces the library dirs"
        );
        assert_eq!(
            state.library.len(),
            1,
            "a complete scan replaces the library"
        );
        assert_eq!(
            state.library[0].id, "/lib/New (2024).mkv",
            "a complete scan installs the scanned ref"
        );
        assert_eq!(
            state.library_sizes, sizes,
            "a complete scan replaces the size map"
        );
        assert_eq!(
            state.library_scan_report, report,
            "a complete scan replaces the scan report"
        );
        assert!(
            state.library_scan_cancel.is_none(),
            "applying a completion clears the scan token"
        );
        assert_eq!(
            state.library_scan_progress,
            super::library_service::ScanProgress::default(),
            "applying a completion resets the progress mirror"
        );
        assert_eq!(
            state.library_state,
            super::LoadState::Ready,
            "applying a completion marks the library ready"
        );
        assert!(
            !state.is_scan_current(generation),
            "a ready scan is no longer scan-current"
        );
        assert_eq!(
            state.duplicate_hashes.len(),
            1,
            "pruning keeps only the hash still matching the new library"
        );
        assert!(
            state.duplicate_hashes.contains_key("/lib/New (2024).mkv"),
            "the stamp-matching hash survives pruning"
        );
        assert!(
            !state.duplicate_hashes.contains_key("/lib/Stale (1999).mkv"),
            "the stale hash is pruned on completion"
        );
    }

    #[test]
    fn library_scan_apply_cancelled_keeps_previous_library() {
        let mut state = library_state_fixture();
        let (generation, _) = state.begin_scan();
        let old_report = super::library_service::ScanReport {
            missing_dirs: vec![std::path::PathBuf::from("/old-missing")],
            ..Default::default()
        };
        let old_sizes = std::collections::BTreeMap::from([("/lib/Old (2000).mkv".to_string(), 42)]);
        state.library = vec![MediaRef {
            id: "/lib/Old (2000).mkv".to_string(),
            title: "Old".to_string(),
            ..MediaRef::default()
        }];
        state.library_dirs = vec!["/old".to_string()];
        state.library_scan_report = old_report.clone();
        state.library_sizes = old_sizes.clone();
        state.library_scan_progress = super::library_service::ScanProgress {
            files_seen: 6,
            dirs_seen: 2,
        };

        let applied = state.apply_scan_outcome(
            generation,
            vec!["/new".to_string()],
            super::library_service::IndexedScanOutcome::Cancelled,
        );

        assert_eq!(
            applied,
            super::ScanApplied::Cancelled,
            "a current cancellation applies as Cancelled"
        );
        assert_eq!(
            state.library.len(),
            1,
            "a cancelled scan keeps the previous library"
        );
        assert_eq!(
            state.library[0].id, "/lib/Old (2000).mkv",
            "a cancelled scan keeps the previous ref"
        );
        assert_eq!(
            state.library_dirs,
            vec!["/old".to_string()],
            "a cancelled scan keeps the previous dirs"
        );
        assert_eq!(
            state.library_scan_report, old_report,
            "a cancelled scan keeps the previous report"
        );
        assert_eq!(
            state.library_sizes, old_sizes,
            "a cancelled scan keeps the previous size map"
        );
        assert!(
            state.library_scan_cancel.is_none(),
            "applying a cancellation clears the scan token"
        );
        assert_eq!(
            state.library_scan_progress,
            super::library_service::ScanProgress::default(),
            "applying a cancellation resets the progress mirror"
        );
        assert_eq!(
            state.library_state,
            super::LoadState::Ready,
            "applying a cancellation marks the library ready"
        );
        assert!(
            !state.is_scan_current(generation),
            "a ready (cancelled) scan is no longer scan-current"
        );
    }

    #[test]
    fn library_scan_apply_stale_changes_nothing() {
        let mut state = library_state_fixture();
        let (generation, _) = state.begin_scan();
        let old_report = super::library_service::ScanReport {
            missing_dirs: vec![std::path::PathBuf::from("/old-missing")],
            ..Default::default()
        };
        let old_sizes = std::collections::BTreeMap::from([("/lib/Old (2000).mkv".to_string(), 42)]);
        let progress = super::library_service::ScanProgress {
            files_seen: 5,
            dirs_seen: 1,
        };
        state.library = vec![MediaRef {
            id: "/lib/Old (2000).mkv".to_string(),
            title: "Old".to_string(),
            ..MediaRef::default()
        }];
        state.library_dirs = vec!["/old".to_string()];
        state.library_scan_report = old_report.clone();
        state.library_sizes = old_sizes.clone();
        state.library_scan_progress = progress;

        let applied = state.apply_scan_outcome(
            generation + 1,
            vec!["/new".to_string()],
            super::library_service::IndexedScanOutcome::Complete(
                vec![MediaRef {
                    id: "/lib/New (2024).mkv".to_string(),
                    title: "New".to_string(),
                    ..MediaRef::default()
                }],
                super::library_service::ScanReport::default(),
                std::collections::BTreeMap::from([("/lib/New (2024).mkv".to_string(), 123)]),
            ),
        );

        assert_eq!(
            applied,
            super::ScanApplied::Stale,
            "a wrong generation applies as Stale"
        );
        assert_eq!(
            state.library.len(),
            1,
            "a stale completion keeps the library intact"
        );
        assert_eq!(
            state.library[0].id, "/lib/Old (2000).mkv",
            "a stale completion does not install its ref"
        );
        assert_eq!(
            state.library_dirs,
            vec!["/old".to_string()],
            "a stale completion keeps the previous dirs"
        );
        assert_eq!(
            state.library_scan_report, old_report,
            "a stale completion keeps the previous report"
        );
        assert_eq!(
            state.library_sizes, old_sizes,
            "a stale completion keeps the previous size map"
        );
        assert!(
            state
                .library_scan_cancel
                .as_ref()
                .is_some_and(|token| !token.is_cancelled()),
            "a stale completion leaves the in-flight token installed"
        );
        assert_eq!(
            state.library_scan_progress, progress,
            "a stale completion leaves the progress mirror untouched"
        );
        assert_eq!(
            state.library_state,
            super::LoadState::Loading,
            "a stale completion leaves the scan loading"
        );
        assert!(
            state.is_scan_current(generation),
            "the current generation is still scan-current after a stale apply"
        );
    }

    #[test]
    fn stats_cache_is_current_only_for_the_same_rev_and_month() {
        let cache = StatsCache {
            history_rev: 3,
            month_key: (2026, 1),
            snapshot: super::stats_service::StatsSnapshot::default(),
        };
        assert!(cache.is_current(3, (2026, 1)), "same rev + month hits");
        assert!(!cache.is_current(4, (2026, 1)), "history reload must miss");
        assert!(!cache.is_current(3, (2026, 2)), "month rollover must miss");
        assert!(!cache.is_current(2, (2025, 12)), "any other key must miss");
    }

    #[test]
    fn history_apply_loaded_history_replaces_rows_bumps_rev_and_marks_ready() {
        let mut state = super::HistoryState {
            history: vec![watchlist_enrichment_history("Old Title", None, None)],
            history_rev: 7,
            stats_cache: std::cell::RefCell::new(None),
            history_state: super::LoadState::Loading,
        };

        state.apply_loaded_history(vec![watchlist_enrichment_history(
            "New Title",
            Some(10),
            Some(100),
        )]);

        assert_eq!(state.history.len(), 1, "apply replaces the previous rows");
        assert_eq!(
            state.history[0].title, "New Title",
            "apply installs the loaded rows"
        );
        assert_eq!(state.history_rev, 8, "apply bumps history_rev 7 -> 8");
        assert_eq!(
            state.history_state,
            super::LoadState::Ready,
            "apply marks the history load ready"
        );
    }

    #[test]
    fn history_stats_now_caches_by_rev_and_recomputes_after_rev_bump() {
        let mut state = super::HistoryState {
            history: Vec::new(),
            history_rev: 7,
            stats_cache: std::cell::RefCell::new(None),
            history_state: super::LoadState::Ready,
        };

        let first = state.stats_now();
        {
            let cache = state.stats_cache.borrow();
            let stored = cache
                .as_ref()
                .expect("the first stats_now call populates the cache");
            assert_eq!(
                stored.history_rev, 7,
                "the cache is keyed by the rev it was computed in"
            );
            assert_eq!(
                stored.snapshot, first,
                "the cache stores the returned snapshot"
            );
        }

        let second = state.stats_now();
        assert_eq!(
            second, first,
            "a second call at the same rev returns the cached snapshot"
        );

        state.history_rev = 8;
        let third = state.stats_now();
        assert_eq!(
            third, first,
            "empty history recomputes to the same snapshot after a rev bump"
        );
        let cache = state.stats_cache.borrow();
        let stored = cache
            .as_ref()
            .expect("the rev-bumped call repopulates the cache");
        assert_eq!(
            stored.history_rev, 8,
            "the rev bump misses the old cache and stores the new rev"
        );
        assert_eq!(
            stored.snapshot, third,
            "the cache stores the recomputed snapshot"
        );
    }

    #[test]
    fn trending_apply_trending_assigns_rows_and_marks_ready() {
        let mut state = super::TrendingState {
            trending_movies: Vec::new(),
            trending_tv: Vec::new(),
            popular_movies: Vec::new(),
            popular_tv: Vec::new(),
            trending_state: super::LoadState::Loading,
        };
        let row = |id: &str| MediaRef {
            id: id.to_string(),
            ..MediaRef::default()
        };

        state.apply_trending(
            vec![row("movie-1")],
            vec![row("tv-1"), row("tv-2")],
            vec![row("popular-movie-1")],
            vec![row("popular-tv-1"), row("popular-tv-2")],
        );

        assert_eq!(
            state.trending_movies.len(),
            1,
            "apply assigns the trending movies"
        );
        assert_eq!(
            state.trending_movies[0].id, "movie-1",
            "apply installs the trending movie rows"
        );
        assert_eq!(state.trending_tv.len(), 2, "apply assigns the trending TV");
        assert_eq!(
            state.trending_tv[1].id, "tv-2",
            "apply installs the trending TV rows"
        );
        assert_eq!(
            state.popular_movies.len(),
            1,
            "apply assigns the popular movies"
        );
        assert_eq!(
            state.popular_movies[0].id, "popular-movie-1",
            "apply installs the popular movie rows"
        );
        assert_eq!(state.popular_tv.len(), 2, "apply assigns the popular TV");
        assert_eq!(
            state.popular_tv[1].id, "popular-tv-2",
            "apply installs the popular TV rows"
        );
        assert_eq!(
            state.trending_state,
            super::LoadState::Ready,
            "apply marks the trending load ready"
        );
    }

    fn details_state_fixture(selected: Option<MediaRef>) -> super::DetailsState {
        super::DetailsState {
            selected,
            selected_resume_positions: std::collections::HashMap::new(),
            local_copy: Some("stale".to_string()),
            episodes_state: super::EpisodesState::Idle,
            diagnostics: None,
        }
    }

    #[test]
    fn details_open_series_installs_selection_resume_and_loading() {
        let mut state = details_state_fixture(None);
        let media = MediaRef {
            id: "tmdb-tv-1".to_string(),
            title: "Dark".to_string(),
            kind_label: "series".to_string(),
            ..MediaRef::default()
        };

        state.open(
            &media,
            std::collections::HashMap::from([(String::new(), 42)]),
        );

        assert_eq!(
            state.selected.as_ref(),
            Some(&media),
            "open installs the opened media as the selection"
        );
        assert_eq!(
            state.selected_resume_positions.get(""),
            Some(&42),
            "open stores the precomputed resume positions"
        );
        assert_eq!(state.local_copy, None, "open clears any stale local copy");
        assert!(
            matches!(state.episodes_state, super::EpisodesState::Loading),
            "open starts the episodes load for a series"
        );
    }

    #[test]
    fn details_open_movie_installs_selection_and_idle() {
        let mut state = details_state_fixture(None);
        let media = MediaRef {
            id: "tmdb-movie-1".to_string(),
            title: "Film".to_string(),
            kind_label: "movie".to_string(),
            ..MediaRef::default()
        };

        state.open(
            &media,
            std::collections::HashMap::from([(String::new(), 42)]),
        );

        assert_eq!(
            state.selected.as_ref(),
            Some(&media),
            "open installs the opened movie as the selection"
        );
        assert_eq!(
            state.selected_resume_positions.get(""),
            Some(&42),
            "open stores the precomputed resume positions"
        );
        assert_eq!(state.local_copy, None, "open clears any stale local copy");
        assert!(
            matches!(state.episodes_state, super::EpisodesState::Idle),
            "open leaves episodes idle for a movie"
        );
    }

    #[test]
    fn details_apply_enrichment_merges_only_non_empty_and_present_fields() {
        let mut state = details_state_fixture(Some(MediaRef {
            id: "tmdb-movie-1".to_string(),
            title: "Film".to_string(),
            overview: "old overview".to_string(),
            cast: vec!["Old Cast".to_string()],
            genres: vec!["Old Genre".to_string()],
            rating: Some(1.0),
            poster_path: Some(std::path::PathBuf::from("/old-poster.jpg")),
            backdrop_path: Some(std::path::PathBuf::from("/old-backdrop.jpg")),
            ..MediaRef::default()
        }));
        let enriched = MediaRef {
            id: "tmdb-movie-1".to_string(),
            title: "Film".to_string(),
            overview: String::new(),
            cast: vec!["New Cast".to_string()],
            genres: Vec::new(),
            rating: Some(8.5),
            poster_path: None,
            backdrop_path: Some(std::path::PathBuf::from("/new-backdrop.jpg")),
            ..MediaRef::default()
        };

        assert!(
            state.apply_enrichment("tmdb-movie-1", enriched),
            "matching enrichment applies"
        );

        let selected = state
            .selected
            .as_ref()
            .expect("the selection stays installed");
        assert_eq!(
            selected.overview, "old overview",
            "empty enriched overview keeps the stored overview"
        );
        assert_eq!(
            selected.cast,
            vec!["New Cast".to_string()],
            "non-empty enriched cast replaces the stored cast"
        );
        assert_eq!(
            selected.genres,
            vec!["Old Genre".to_string()],
            "empty enriched genres keep the stored genres"
        );
        assert_eq!(
            selected.rating,
            Some(8.5),
            "present enriched rating replaces the stored rating"
        );
        assert_eq!(
            selected.poster_path,
            Some(std::path::PathBuf::from("/old-poster.jpg")),
            "missing enriched poster keeps the stored poster"
        );
        assert_eq!(
            selected.backdrop_path,
            Some(std::path::PathBuf::from("/new-backdrop.jpg")),
            "present enriched backdrop replaces the stored backdrop"
        );
    }

    #[test]
    fn details_apply_enrichment_mismatched_id_leaves_selection_unchanged() {
        let mut state = details_state_fixture(Some(MediaRef {
            id: "tmdb-movie-1".to_string(),
            title: "Film".to_string(),
            overview: "old overview".to_string(),
            rating: Some(1.0),
            ..MediaRef::default()
        }));
        let before = state.selected.clone();
        let enriched = MediaRef {
            id: "tmdb-movie-2".to_string(),
            title: "Other".to_string(),
            overview: "new overview".to_string(),
            cast: vec!["New Cast".to_string()],
            rating: Some(8.5),
            ..MediaRef::default()
        };

        assert!(
            !state.apply_enrichment("tmdb-movie-2", enriched),
            "enrichment for another id does not apply"
        );
        assert_eq!(
            state.selected, before,
            "mismatched enrichment leaves the selection unchanged"
        );
    }

    #[test]
    fn details_apply_enrichment_without_selection_returns_false() {
        let mut state = details_state_fixture(None);

        assert!(
            !state.apply_enrichment(
                "tmdb-movie-1",
                MediaRef {
                    id: "tmdb-movie-1".to_string(),
                    overview: "new overview".to_string(),
                    ..MediaRef::default()
                }
            ),
            "enrichment without a selection does not apply"
        );
        assert_eq!(
            state.selected, None,
            "enrichment without a selection installs nothing"
        );
    }

    #[test]
    fn details_apply_episodes_result_ok_sets_poster_and_ready() {
        let mut state = details_state_fixture(Some(MediaRef {
            id: "tmdb-tv-1".to_string(),
            title: "Dark".to_string(),
            kind_label: "series".to_string(),
            ..MediaRef::default()
        }));
        state.episodes_state = super::EpisodesState::Loading;
        let series = crate::vistora::services::episode_service::SeriesEpisodes {
            show_name: "Dark".to_string(),
            show_id: 1,
            poster_url: None,
            seasons: Vec::new(),
        };
        let expected = series.clone();

        assert!(
            state.apply_episodes_result(
                "Dark",
                Ok(series),
                Some(std::path::PathBuf::from("/tmp/poster.jpg")),
            ),
            "episodes result for the selected title applies"
        );

        let selected = state
            .selected
            .as_ref()
            .expect("the selection stays installed");
        assert_eq!(
            selected.poster_path,
            Some(std::path::PathBuf::from("/tmp/poster.jpg")),
            "a missing poster is filled from the episodes result"
        );
        assert!(
            matches!(&state.episodes_state, super::EpisodesState::Ready(ready) if ready == &expected),
            "episodes result stores the loaded series"
        );
    }

    #[test]
    fn details_apply_episodes_result_err_sets_failed() {
        let mut state = details_state_fixture(Some(MediaRef {
            id: "tmdb-tv-1".to_string(),
            title: "Dark".to_string(),
            kind_label: "series".to_string(),
            ..MediaRef::default()
        }));
        state.episodes_state = super::EpisodesState::Loading;

        assert!(
            state.apply_episodes_result(
                "Dark",
                Err(crate::vistora::services::error::ServiceError::Message(
                    "boom".to_string(),
                )),
                None,
            ),
            "episodes failure for the selected title applies"
        );
        assert!(
            matches!(&state.episodes_state, super::EpisodesState::Failed(message) if message == "boom"),
            "episodes failure stores the error message"
        );
    }

    #[test]
    fn details_apply_episodes_result_title_mismatch_leaves_state_unchanged() {
        let mut state = details_state_fixture(Some(MediaRef {
            id: "tmdb-tv-1".to_string(),
            title: "Dark".to_string(),
            kind_label: "series".to_string(),
            ..MediaRef::default()
        }));
        state.episodes_state = super::EpisodesState::Loading;
        let series = crate::vistora::services::episode_service::SeriesEpisodes {
            show_name: "Other".to_string(),
            show_id: 2,
            poster_url: None,
            seasons: Vec::new(),
        };

        assert!(
            !state.apply_episodes_result(
                "Other",
                Ok(series),
                Some(std::path::PathBuf::from("/tmp/poster.jpg")),
            ),
            "episodes result for another title does not apply"
        );
        assert!(
            matches!(state.episodes_state, super::EpisodesState::Loading),
            "mismatched episodes result leaves the episodes state unchanged"
        );
        let selected = state
            .selected
            .as_ref()
            .expect("the selection stays installed");
        assert_eq!(
            selected.poster_path, None,
            "mismatched episodes result does not set a poster"
        );
    }

    #[test]
    fn details_apply_local_copy_match_sets_and_mismatch_keeps() {
        let mut state = details_state_fixture(Some(MediaRef {
            id: "tmdb-movie-1".to_string(),
            title: "Film".to_string(),
            ..MediaRef::default()
        }));

        assert!(
            !state.apply_local_copy("Other", Some("/other.mkv".to_string())),
            "local copy for another title does not apply"
        );
        assert_eq!(
            state.local_copy,
            Some("stale".to_string()),
            "mismatched local copy leaves the stored copy unchanged"
        );

        assert!(
            state.apply_local_copy("Film", Some("/film.mkv".to_string())),
            "local copy for the selected title applies"
        );
        assert_eq!(
            state.local_copy,
            Some("/film.mkv".to_string()),
            "matching local copy replaces the stored copy"
        );
    }

    #[test]
    fn details_loaded_neighbour_next_and_prev_from_loaded_list() {
        use crate::vistora::services::episode_service::{
            EpisodeView, SeasonEpisodes, SeriesEpisodes,
        };
        let view = |season: u32, episode: u32| EpisodeView {
            season,
            episode,
            title: None,
            watched: false,
            image: None,
            runtime: None,
        };
        let series = SeriesEpisodes {
            show_name: "Dark".to_string(),
            show_id: 1,
            poster_url: None,
            seasons: vec![SeasonEpisodes {
                season: 1,
                episodes: vec![view(1, 1), view(1, 2)],
            }],
        };
        let mut state = details_state_fixture(Some(autoplay_series_ref(Some("S01E01"))));
        state.episodes_state = super::EpisodesState::Ready(series);

        let first = autoplay_series_ref(Some("S01E01"));
        let LoadedNeighbour::Neighbour(next) = state.loaded_neighbour(&first, true) else {
            panic!("next neighbour is listed");
        };
        assert_eq!(next.title, "Dark", "neighbour keeps the clean series title");
        assert_eq!(
            next.episode_label.as_deref(),
            Some("S01E02"),
            "next neighbour carries the following episode label"
        );
        assert_eq!(
            next.play_target.as_deref(),
            Some("Dark s01e02"),
            "next neighbour carries the sxxexx play target"
        );
        assert_eq!(
            state.loaded_neighbour(&first, false),
            LoadedNeighbour::NoNeighbour,
            "no listed episode before the first"
        );

        let second = autoplay_series_ref(Some("S01E02"));
        let LoadedNeighbour::Neighbour(prev) = state.loaded_neighbour(&second, false) else {
            panic!("prev neighbour is listed");
        };
        assert_eq!(
            prev.episode_label.as_deref(),
            Some("S01E01"),
            "prev neighbour carries the preceding episode label"
        );
        assert_eq!(
            prev.play_target.as_deref(),
            Some("Dark s01e01"),
            "prev neighbour carries the sxxexx play target"
        );
        assert_eq!(
            state.loaded_neighbour(&second, true),
            LoadedNeighbour::NoNeighbour,
            "no listed episode after the last"
        );
    }

    #[test]
    fn details_loaded_neighbour_none_without_loaded_matching_series() {
        use crate::vistora::services::episode_service::{
            EpisodeView, SeasonEpisodes, SeriesEpisodes,
        };
        let media = autoplay_series_ref(Some("S01E01"));
        // No loaded list at all (the fixture stays Idle).
        let state = details_state_fixture(Some(media.clone()));
        assert_eq!(
            state.loaded_neighbour(&media, true),
            LoadedNeighbour::NotLoaded,
            "no loaded series yields no next neighbour"
        );
        assert_eq!(
            state.loaded_neighbour(&media, false),
            LoadedNeighbour::NotLoaded,
            "no loaded series yields no prev neighbour"
        );
        // Loaded list for a different series, and the selection does
        // not match the media title either.
        let series = SeriesEpisodes {
            show_name: "Dark".to_string(),
            show_id: 1,
            poster_url: None,
            seasons: vec![SeasonEpisodes {
                season: 1,
                episodes: vec![EpisodeView {
                    season: 1,
                    episode: 2,
                    title: None,
                    watched: false,
                    image: None,
                    runtime: None,
                }],
            }],
        };
        let mut state = details_state_fixture(Some(media.clone()));
        state.episodes_state = super::EpisodesState::Ready(series);
        let mut other = autoplay_series_ref(Some("S01E01"));
        other.title = "Other".to_string();
        assert_eq!(
            state.loaded_neighbour(&other, true),
            LoadedNeighbour::NotLoaded,
            "loaded list for another series yields no neighbour"
        );
        // A movie has no verifiable episode coordinates.
        let mut movie = autoplay_series_ref(Some("S01E01"));
        movie.kind_label = "movie".to_string();
        assert_eq!(
            state.loaded_neighbour(&movie, true),
            LoadedNeighbour::NotLoaded,
            "movie media yields no neighbour"
        );
    }

    #[test]
    fn watchlist_replace_watchlist_swaps_and_bumps_rev() {
        let mut state = super::WatchlistState {
            watchlist: vec![WatchlistItem {
                id: "stale-1".to_string(),
                title: "Stale One".to_string(),
                kind_label: "movie".to_string(),
                year: Some(2001),
                play_target: Some("Stale One".to_string()),
                added_at: 10,
            }],
            watchlist_rev: 3,
            watchlist_tab: super::pages::watchlist::WatchlistTab::All,
            visible_watchlist_cache: std::cell::RefCell::new(None),
            enriched_cache: std::cell::RefCell::new(None),
        };
        let replacement = vec![WatchlistItem {
            id: "movie-1".to_string(),
            title: "Movie One".to_string(),
            kind_label: "movie".to_string(),
            year: Some(2001),
            play_target: Some("Movie One".to_string()),
            added_at: 10,
        }];

        state.replace_watchlist(replacement.clone());

        assert_eq!(
            state.watchlist, replacement,
            "replace_watchlist swaps in the replacement items"
        );
        assert_eq!(
            state.watchlist_rev, 4,
            "replace_watchlist bumps the rev 3 -> 4"
        );
    }

    #[test]
    fn watchlist_visible_watchlist_filters_by_tab_and_caches_by_rev_and_tab() {
        let mut state = super::WatchlistState {
            watchlist: vec![
                WatchlistItem {
                    id: "movie-1".to_string(),
                    title: "Movie One".to_string(),
                    kind_label: "movie".to_string(),
                    year: Some(2001),
                    play_target: Some("Movie One".to_string()),
                    added_at: 10,
                },
                WatchlistItem {
                    id: "series-1".to_string(),
                    title: "Series One".to_string(),
                    kind_label: "series".to_string(),
                    year: Some(2002),
                    play_target: Some("Series One".to_string()),
                    added_at: 20,
                },
            ],
            watchlist_rev: 3,
            watchlist_tab: super::pages::watchlist::WatchlistTab::Movies,
            visible_watchlist_cache: std::cell::RefCell::new(None),
            enriched_cache: std::cell::RefCell::new(None),
        };

        let first = state.visible_watchlist();
        assert_eq!(first.len(), 1, "the Movies tab keeps only movie rows");
        assert_eq!(first[0].id, "movie-1", "the Movies tab keeps the movie row");
        {
            let cache = state.visible_watchlist_cache.borrow();
            let stored = cache
                .as_ref()
                .expect("the first visible_watchlist call populates the cache");
            assert!(
                stored.is_current(3, super::pages::watchlist::WatchlistTab::Movies),
                "the cache is keyed by the rev + tab it was computed in"
            );
            assert_eq!(stored.items, first, "the cache stores the returned items");
        }

        let second = state.visible_watchlist();
        assert_eq!(
            second, first,
            "a second call at the same rev + tab returns the cached items"
        );

        state.watchlist_tab = super::pages::watchlist::WatchlistTab::All;
        let all = state.visible_watchlist();
        assert_eq!(all.len(), 2, "the tab change recomputes for the new tab");
        assert_eq!(all[0].id, "movie-1", "All keeps the stored order (movie)");
        assert_eq!(all[1].id, "series-1", "All keeps the stored order (series)");
        let cache = state.visible_watchlist_cache.borrow();
        let stored = cache
            .as_ref()
            .expect("the tab-changed call repopulates the cache");
        assert!(
            stored.is_current(3, super::pages::watchlist::WatchlistTab::All),
            "the recomputed cache is keyed by the new tab"
        );
        assert_eq!(
            stored.items, all,
            "the recomputed cache stores the recomputed items"
        );
    }

    #[test]
    fn visible_watchlist_cache_is_current_only_for_the_same_rev_and_tab() {
        let cache = VisibleWatchlistCache {
            watchlist_rev: 3,
            tab: super::pages::watchlist::WatchlistTab::Movies,
            items: Vec::new(),
        };
        assert!(
            cache.is_current(3, super::pages::watchlist::WatchlistTab::Movies),
            "same rev + tab hits"
        );
        assert!(
            !cache.is_current(4, super::pages::watchlist::WatchlistTab::Movies),
            "watchlist reload must miss"
        );
        assert!(
            !cache.is_current(3, super::pages::watchlist::WatchlistTab::All),
            "tab change must miss"
        );
        assert!(
            !cache.is_current(2, super::pages::watchlist::WatchlistTab::Recent),
            "any other key must miss"
        );
    }

    #[test]
    fn collection_summaries_cache_is_current_only_for_the_same_keys() {
        let cache = CollectionSummariesCache {
            collections_rev: 3,
            watchlist_rev: 5,
            pool_rev: 7,
            allow_override: false,
            summaries: Vec::new(),
        };
        assert!(
            cache.is_current(3, 5, 7, false),
            "same collections/watchlist/pool revs + override hits"
        );
        assert!(
            !cache.is_current(4, 5, 7, false),
            "collections reload must miss"
        );
        assert!(
            !cache.is_current(3, 6, 7, false),
            "watchlist reload must miss"
        );
        assert!(!cache.is_current(3, 5, 8, false), "pool change must miss");
        assert!(
            !cache.is_current(3, 5, 7, true),
            "admin override change must miss"
        );
        assert!(!cache.is_current(2, 4, 6, true), "any other key must miss");
    }

    #[test]
    fn enriched_watchlist_cache_is_current_only_for_the_same_keys() {
        let cache = EnrichedWatchlistCache {
            watchlist_rev: 3,
            history_rev: 5,
            pool_rev: 7,
            tab: super::pages::watchlist::WatchlistTab::Movies,
            items: Vec::new(),
        };
        assert!(
            cache.is_current(3, 5, 7, super::pages::watchlist::WatchlistTab::Movies),
            "same watchlist/history/pool revs + tab hits"
        );
        assert!(
            !cache.is_current(4, 5, 7, super::pages::watchlist::WatchlistTab::Movies),
            "watchlist reload must miss"
        );
        assert!(
            !cache.is_current(3, 6, 7, super::pages::watchlist::WatchlistTab::Movies),
            "history reload must miss"
        );
        assert!(
            !cache.is_current(3, 5, 8, super::pages::watchlist::WatchlistTab::Movies),
            "pool change must miss"
        );
        assert!(
            !cache.is_current(3, 5, 7, super::pages::watchlist::WatchlistTab::All),
            "tab change must miss"
        );
        assert!(
            !cache.is_current(2, 4, 6, super::pages::watchlist::WatchlistTab::Recent),
            "any other key must miss"
        );
    }

    #[test]
    fn player_html_path_is_unique_per_play() {
        assert_eq!(player_html_name(7, 42, 3), "vistora-player-7-42-3.html");
        let first = player_html_path();
        let second = player_html_path();
        assert_ne!(first, second);
        for path in [&first, &second] {
            let leaf = path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            assert!(
                leaf.starts_with(&format!("vistora-player-{}-", std::process::id()))
                    && std::path::Path::new(&leaf)
                        .extension()
                        .is_some_and(|ext| ext == "html"),
                "{leaf}"
            );
        }
    }

    #[test]
    fn grid_columns_budgets_content_width() {
        // 1280px viewport at the 258px landscape pitch (B7c): the
        // expanded 148px sidebar leaves 1084px of content (4 cards),
        // the collapsed 48px rail 1184px (still 4), and fullscreen the
        // full width minus padding 1232px (still 4).
        assert_eq!(
            grid_columns(gpui_kit::px(1280.), gpui_kit::px(SIDEBAR_EXPANDED_WIDTH_PX)),
            4
        );
        assert_eq!(
            grid_columns(
                gpui_kit::px(1280.),
                gpui_kit::px(SIDEBAR_COLLAPSED_WIDTH_PX)
            ),
            4
        );
        assert_eq!(grid_columns(gpui_kit::px(1280.), gpui_kit::px(0.)), 4);
        // Narrow windows clamp to the 2-column floor, wide ones to 8.
        assert_eq!(
            grid_columns(gpui_kit::px(600.), gpui_kit::px(SIDEBAR_EXPANDED_WIDTH_PX)),
            2
        );
        assert_eq!(
            grid_columns(gpui_kit::px(200.), gpui_kit::px(SIDEBAR_EXPANDED_WIDTH_PX)),
            2
        );
        assert_eq!(
            grid_columns(gpui_kit::px(2400.), gpui_kit::px(SIDEBAR_EXPANDED_WIDTH_PX)),
            8
        );
    }

    #[test]
    fn clean_title_cuts_at_year_and_quality_tokens() {
        assert_eq!(
            clean_title_for_lookup("Batman.1989.AIUP.2160p.BluRay.60FPS"),
            "Batman"
        );
        assert_eq!(
            clean_title_for_lookup("Batman Begins 2005 Bluray IMAX 2160p"),
            "Batman Begins"
        );
        assert_eq!(clean_title_for_lookup("Sintel"), "Sintel");
        assert_eq!(
            clean_title_for_lookup("Spiderman No Way Home (2021)"),
            "Spiderman No Way Home"
        );
        assert_eq!(clean_title_for_lookup("  "), "  ".trim());
    }

    #[test]
    fn remote_poster_requires_exact_title_kind_and_year_when_known() {
        // Issue #50: a poster-bearing wrong-title/wrong-year/wrong-kind
        // result listed first must never be used as the remote poster;
        // only an exact normalized-title (+kind, +year when both known)
        // match with a poster qualifies.
        let candidate = |id, media_type: &str, title: &str, year, poster: Option<&str>| {
            metadata_service::TmdbTitle {
                id,
                media_type: media_type.to_string(),
                title: title.to_string(),
                year,
                overview: String::new(),
                poster_url: poster.map(ToString::to_string),
                backdrop_url: None,
                rating: 0.0,
                genre_ids: Vec::new(),
                cast: Vec::new(),
            }
        };
        let results = vec![
            candidate(
                1,
                "movie",
                "Wrong Title",
                Some(2021),
                Some("wrong-title.jpg"),
            ),
            candidate(
                2,
                "movie",
                "Spider-Man: No Way Home",
                Some(2019),
                Some("wrong-year.jpg"),
            ),
            candidate(
                3,
                "tv",
                "Spider-Man: No Way Home",
                Some(2021),
                Some("wrong-kind.jpg"),
            ),
            candidate(4, "movie", "Spider-Man: No Way Home", Some(2021), None),
            candidate(
                5,
                "movie",
                "spider man no way home",
                Some(2021),
                Some("exact.jpg"),
            ),
        ];
        let picked = exact_tmdb_poster(&results, "Spider-Man: No Way Home", Some(2021), "movie")
            .expect("exact match enriches poster");
        assert_eq!(picked.id, 5);
        assert_eq!(picked.poster_url.as_deref(), Some("exact.jpg"));

        // No exact candidate at all: the poster-bearing wrong ones are
        // not a fallback.
        assert!(exact_tmdb_poster(
            &results[..3],
            "Spider-Man: No Way Home",
            Some(2021),
            "movie"
        )
        .is_none());

        // Year unknown on the candidate side still accepts an exact
        // title+kind match. With no query year there is nothing to
        // disambiguate by, so the first exact title+kind poster wins.
        let undated = vec![candidate(
            6,
            "movie",
            "Spider-Man: No Way Home",
            None,
            Some("undated.jpg"),
        )];
        assert_eq!(
            exact_tmdb_poster(&undated, "Spider-Man: No Way Home", Some(2021), "movie")
                .map(|title| title.id),
            Some(6)
        );
        assert_eq!(
            exact_tmdb_poster(&results, "Spider-Man: No Way Home", None, "movie")
                .map(|title| title.id),
            Some(2)
        );

        // The `series` alias counts as `tv` (mirroring TMDB parsing).
        let series = vec![candidate(
            7,
            "series",
            "Some Show",
            Some(2020),
            Some("tv.jpg"),
        )];
        assert_eq!(
            exact_tmdb_poster(&series, "Some Show", Some(2020), "tv").map(|title| title.id),
            Some(7)
        );

        // A blank query never matches.
        assert!(exact_tmdb_poster(&results, "  ", Some(2021), "movie").is_none());
    }

    #[test]
    fn search_debounce_fires_only_for_the_latest_revision_with_a_query() {
        // No newer edit/submit bumped the revision: the idle timer wins.
        assert!(search_debounce_should_fire(7, 7, false));
        // A newer keystroke (or an Enter submit) bumped it: stale, skip.
        assert!(!search_debounce_should_fire(7, 8, false));
        assert!(!search_debounce_should_fire(7, 9, false));
        // Empty queries never fire a search.
        assert!(!search_debounce_should_fire(7, 7, true));
        assert_eq!(SEARCH_DEBOUNCE, Duration::from_millis(300));
    }

    fn snapshot(
        position: Option<f64>,
        error_code: i64,
        video_width: f64,
        video_tracks: i64,
    ) -> PlayerSnapshot {
        PlayerSnapshot {
            position,
            duration: None,
            paused: None,
            buffered: None,
            error_code,
            error_message: String::new(),
            video_width,
            video_tracks,
            idle_ms: None,
            esc_seq: 0,
            fs_seq: 0,
            spd_seq: 0,
            nxt_seq: 0,
            prv_seq: 0,
            last_key: String::new(),
            volume: None,
            muted: None,
            ended: None,
            rate: None,
            audio_count: None,
            audio_active: None,
        }
    }

    #[test]
    fn parse_player_snapshot_reads_volume_muted_ended_rate() {
        let snap = parse_player_snapshot(&serde_json::json!({
            "t": 12.0, "d": 100.0, "paused": false,
            "vol": 0.4, "muted": true, "ended": false, "rate": 1.5,
        }));
        assert_eq!(snap.volume, Some(0.4));
        assert_eq!(snap.muted, Some(true));
        assert_eq!(snap.ended, Some(false));
        assert_eq!(snap.rate, Some(1.5));

        let ended = parse_player_snapshot(&serde_json::json!({ "ended": true }));
        assert_eq!(ended.ended, Some(true));
    }

    #[test]
    fn parse_player_snapshot_missing_new_fields_fall_back_to_none() {
        // Older/cached bridge pages (and the `{}` not-ready poll) omit
        // the new fields: parse must not break, and `None` preserves
        // whatever UI state the host already has.
        let snap = parse_player_snapshot(&serde_json::json!({}));
        assert_eq!(snap.volume, None);
        assert_eq!(snap.muted, None);
        assert_eq!(snap.ended, None);
        assert_eq!(snap.rate, None);
        let nulls = parse_player_snapshot(&serde_json::Value::Null);
        assert_eq!(nulls.volume, None);
        assert_eq!(nulls.muted, None);
        assert_eq!(nulls.ended, None);
        assert_eq!(nulls.rate, None);
    }

    #[test]
    fn snapshot_reconciles_page_mute_volume_and_rate_into_ui() {
        // Default UI state: full volume, unmuted.
        let mut ui = PlayerUiState::default();
        let mut completed = false;
        let mut rate = 1.0_f32;
        let snap = PlayerSnapshot {
            volume: Some(0.4),
            muted: Some(true),
            ended: Some(false),
            rate: Some(1.5),
            ..snapshot(None, 0, 0.0, -1)
        };
        reconcile_player_snapshot_fields(&mut ui, &snap, &mut completed, &mut rate, true);
        // Page is authority: its `m`-key mute reaches the Rust UI.
        assert!((ui.volume - 0.4).abs() < f32::EPSILON);
        assert!(ui.muted);
        assert!((rate - 1.5).abs() < f32::EPSILON);
        assert!(!completed);

        // Out-of-range/garbage page values are clamped or ignored.
        let snap = PlayerSnapshot {
            volume: Some(9.0),
            muted: Some(false),
            ended: None,
            rate: Some(f32::NAN),
            ..snapshot(None, 0, 0.0, -1)
        };
        reconcile_player_snapshot_fields(&mut ui, &snap, &mut completed, &mut rate, true);
        assert_eq!(ui.volume, 1.0);
        assert!(!ui.muted);
        assert!((rate - 1.5).abs() < f32::EPSILON, "NaN rate ignored");
    }

    #[test]
    fn snapshot_ended_latches_completion_and_clears_on_replay() {
        let mut ui = PlayerUiState {
            playing: true,
            buffering: true,
            ..PlayerUiState::default()
        };
        let mut completed = false;
        let mut rate = 1.0_f32;
        let ended = PlayerSnapshot {
            ended: Some(true),
            ..snapshot(None, 0, 0.0, -1)
        };
        reconcile_player_snapshot_fields(&mut ui, &ended, &mut completed, &mut rate, true);
        assert!(completed, "ended latches the session-completed flag");
        assert!(!ui.playing, "completed presentation: not playing");
        assert!(!ui.buffering, "completed presentation: not buffering");
        assert!(ui.can_embed, "ended is completion, not a failure latch");

        // Replaying/seeking back reports ended=false: latch clears.
        let replay = PlayerSnapshot {
            ended: Some(false),
            ..snapshot(None, 0, 0.0, -1)
        };
        reconcile_player_snapshot_fields(&mut ui, &replay, &mut completed, &mut rate, true);
        assert!(!completed);
    }

    #[test]
    fn snapshot_missing_new_fields_leave_ui_state_untouched() {
        let mut ui = PlayerUiState {
            volume: 0.3,
            muted: true,
            playing: true,
            ..PlayerUiState::default()
        };
        let mut completed = true;
        let mut rate = 1.5_f32;
        let snap = snapshot(None, 0, 0.0, -1);
        reconcile_player_snapshot_fields(&mut ui, &snap, &mut completed, &mut rate, true);
        assert!((ui.volume - 0.3).abs() < f32::EPSILON);
        assert!(ui.muted);
        assert!(ui.playing);
        assert!(completed, "missing ended must not clear the latch");
        assert!((rate - 1.5).abs() < f32::EPSILON);
    }

    #[test]
    fn session_watched_secs_measures_elapsed_and_never_fabricates() {
        let now = Instant::now();
        // No session start recorded (timing unavailable): 0, never a guess.
        assert_eq!(watched_secs_since(None, now), 0);
        // Real elapsed whole seconds since the session start.
        assert_eq!(
            watched_secs_since(
                Some(now.checked_sub(Duration::from_secs(90)).expect("90s ago")),
                now,
            ),
            90
        );
        assert_eq!(watched_secs_since(Some(now), now), 0);
        // A start "in the future" (clock quirk) clamps to 0, never wraps.
        assert_eq!(
            watched_secs_since(Some(now + Duration::from_secs(5)), now),
            0
        );
    }

    #[test]
    fn known_duration_secs_accepts_only_positive_finite_durations() {
        assert_eq!(known_duration_secs(3661.9), Some(3661));
        assert_eq!(known_duration_secs(0.0), None);
        assert_eq!(known_duration_secs(-5.0), None);
        assert_eq!(known_duration_secs(0.5), None);
        assert_eq!(known_duration_secs(f64::NAN), None);
        assert_eq!(known_duration_secs(f64::INFINITY), None);
    }

    #[test]
    fn no_video_snapshot_detects_audio_only_playback() {
        // Advancing position, no tracks, no decoded frames: latched.
        assert!(snapshot_has_no_video(&snapshot(Some(3.0), 0, 0.0, 0)));
        // Warm-up, real video, unreported tracks, and media errors
        // must never latch from this signal.
        assert!(!snapshot_has_no_video(&snapshot(Some(1.0), 0, 0.0, 0)));
        assert!(!snapshot_has_no_video(&snapshot(Some(3.0), 0, 1920.0, 1)));
        assert!(!snapshot_has_no_video(&snapshot(Some(3.0), 0, 0.0, -1)));
        assert!(!snapshot_has_no_video(&snapshot(Some(3.0), 4, 0.0, 0)));
        assert!(!snapshot_has_no_video(&snapshot(None, 0, 0.0, 0)));
    }

    #[test]
    fn audio_only_targets_are_recognised_by_extension() {
        for target in [
            "/home/u/song.mp3",
            "track.FLAC?token=1",
            "https://cdn.example.com/a.opus",
            "/music/album.m4a",
        ] {
            assert!(is_audio_only_target(target), "{target:?}");
        }
        for target in [
            "/films/morphology.mp4",
            "Sintel",
            "https://x.test/movie.mkv",
        ] {
            assert!(!is_audio_only_target(target), "{target:?}");
        }
    }

    #[test]
    fn chrome_hides_only_when_fullscreen_playing_and_idle() {
        let idle = CHROME_IDLE_HIDE + Duration::from_secs(1);
        let fresh = Duration::from_millis(10);
        // Fullscreen + playing + idle past the threshold: hidden.
        assert!(!chrome_visible(true, true, true, idle));
        // Any recent activity: shown.
        assert!(chrome_visible(true, true, true, fresh));
        assert!(chrome_visible(
            true,
            true,
            true,
            Duration::from_millis(2900)
        ));
        assert!(!chrome_visible(
            true,
            true,
            true,
            CHROME_IDLE_HIDE + Duration::from_millis(1)
        ));
        // Paused, windowed, and failure/offer pages always show.
        assert!(chrome_visible(true, false, true, idle));
        assert!(chrome_visible(false, true, true, idle));
        assert!(chrome_visible(true, true, false, idle));
    }

    #[test]
    fn chrome_animation_eases_between_endpoints() {
        let start = Instant::now();
        // Hide: 1 -> 0 over CHROME_ANIM (easeOutQuad: fast start).
        assert_eq!(chrome_anim_progress(1.0, 0.0, start, start), 1.0);
        assert_eq!(
            chrome_anim_progress(1.0, 0.0, start, start + CHROME_ANIM),
            0.0
        );
        assert_eq!(
            chrome_anim_progress(1.0, 0.0, start, start + CHROME_ANIM * 4),
            0.0
        );
        let mid = chrome_anim_progress(1.0, 0.0, start, start + CHROME_ANIM / 2);
        assert!((mid - 0.25).abs() < 0.01, "easeOutQuad midpoint: {mid}");
        // Show: 0 -> 1.
        assert_eq!(chrome_anim_progress(0.0, 1.0, start, start), 0.0);
        assert_eq!(
            chrome_anim_progress(0.0, 1.0, start, start + CHROME_ANIM),
            1.0
        );
        // Reversal midpoint: from mid-progress toward the other end.
        let reversed = chrome_anim_progress(0.25, 1.0, start, start + CHROME_ANIM);
        assert_eq!(reversed, 1.0);
    }

    #[test]
    fn command_debounce_collapses_duplicate_deliveries() {
        let t0 = Instant::now();
        // Never ran: allowed. Duplicate inside the window: dropped.
        assert!(debounce_allows(None, t0));
        assert!(!debounce_allows(Some(t0), t0));
        assert!(!debounce_allows(Some(t0), t0 + Duration::from_millis(599)));
        // After the window, a deliberate repeat press goes through.
        assert!(debounce_allows(Some(t0), t0 + COMMAND_DEBOUNCE));
        assert!(debounce_allows(
            Some(t0),
            t0 + COMMAND_DEBOUNCE + Duration::from_secs(5)
        ));
        // A future-dated record counts as recent (blocked).
        assert!(!debounce_allows(Some(t0 + Duration::from_secs(1)), t0));
    }

    #[test]
    fn activity_instant_from_idle_rejects_garbage() {
        let now = Instant::now();
        let at = activity_instant_from_idle(now, 1500.0).expect("valid idle");
        assert!(at < now);
        assert!(now.duration_since(at) >= Duration::from_millis(1500));
        assert_eq!(activity_instant_from_idle(now, -1.0), None);
        assert_eq!(activity_instant_from_idle(now, f64::NAN), None);
        assert_eq!(activity_instant_from_idle(now, f64::INFINITY), None);
    }

    #[test]
    fn fold_page_activity_keeps_freshest_instant() {
        let old = Instant::now()
            .checked_sub(Duration::from_secs(10))
            .expect("10s ago is representable");
        let mut last = old;
        // Missing/garbage idle reports leave the instant untouched.
        fold_page_activity(&mut last, None);
        assert_eq!(last, old);
        fold_page_activity(&mut last, Some(-1.0));
        assert_eq!(last, old);
        // A fresh page-activity report (small idle) advances it.
        fold_page_activity(&mut last, Some(100.0));
        assert!(last > old);
        assert!(last <= Instant::now());
        // A stale report (large idle) never moves it backwards.
        let fresh = last;
        fold_page_activity(&mut last, Some(3_600_000.0));
        assert_eq!(last, fresh);
    }

    #[test]
    fn ipc_bodies_map_to_player_commands() {
        use crate::vistora::services::stream_format_service::{
            IPC_BACK, IPC_FULLSCREEN, IPC_NEXT_EPISODE, IPC_PREV_EPISODE, IPC_SPEED_CYCLE,
        };

        // Exact page-side bodies.
        assert_eq!(
            player_command_for_ipc(IPC_FULLSCREEN),
            Some(PlayerCommand::Fullscreen)
        );
        assert_eq!(
            player_command_for_ipc(IPC_BACK),
            Some(PlayerCommand::Escape)
        );
        // Issue #67 host-owned shortcut gestures.
        assert_eq!(
            player_command_for_ipc(IPC_SPEED_CYCLE),
            Some(PlayerCommand::CycleSpeed)
        );
        assert_eq!(
            player_command_for_ipc(IPC_NEXT_EPISODE),
            Some(PlayerCommand::NextEpisode)
        );
        assert_eq!(
            player_command_for_ipc(IPC_PREV_EPISODE),
            Some(PlayerCommand::PrevEpisode)
        );
        // Surrounding whitespace is trimmed.
        assert_eq!(
            player_command_for_ipc(&format!("  {IPC_FULLSCREEN}\n")),
            Some(PlayerCommand::Fullscreen)
        );
        assert_eq!(
            player_command_for_ipc(&format!("\t{IPC_BACK} ")),
            Some(PlayerCommand::Escape)
        );
        // Unknown and empty bodies are not commands.
        assert_eq!(player_command_for_ipc("vistora-play"), None);
        assert_eq!(player_command_for_ipc(""), None);
        assert_eq!(player_command_for_ipc("   "), None);
    }

    #[test]
    fn gesture_seq_fires_only_on_increase() {
        // Baseline and steady state: no gesture, no fire.
        assert!(!command_should_fire(0, 0));
        assert!(!command_should_fire(3, 3));
        // Each new gesture increments the counter exactly once.
        assert!(command_should_fire(0, 1));
        assert!(command_should_fire(3, 4));
        // A jump (gestures between polls) still fires once.
        assert!(command_should_fire(3, 7));
        // Counter reset (page reload) decreases: re-baseline, no fire.
        assert!(!command_should_fire(5, 0));
        assert!(!command_should_fire(5, 3));
    }

    #[test]
    fn ipc_recent_matches_same_kind_within_dedup_window() {
        let t0 = Instant::now();
        // No IPC execution recorded yet.
        assert!(!ipc_recent(None, IPC_KIND_BACK, t0));
        // Same kind, now and just inside the window edge.
        assert!(ipc_recent(Some((IPC_KIND_BACK, t0)), IPC_KIND_BACK, t0));
        assert!(ipc_recent(
            Some((IPC_KIND_BACK, t0)),
            IPC_KIND_BACK,
            t0 + IPC_DEDUP_WINDOW,
        ));
        assert!(ipc_recent(
            Some((IPC_KIND_FULLSCREEN, t0)),
            IPC_KIND_FULLSCREEN,
            t0 + Duration::from_millis(700),
        ));
        // Past the window the record is stale: fire again.
        assert!(!ipc_recent(
            Some((IPC_KIND_BACK, t0)),
            IPC_KIND_BACK,
            t0 + IPC_DEDUP_WINDOW + Duration::from_millis(1),
        ));
        assert!(!ipc_recent(
            Some((IPC_KIND_BACK, t0)),
            IPC_KIND_BACK,
            t0 + Duration::from_secs(60),
        ));
        // A different kind never suppresses, however fresh.
        assert!(!ipc_recent(
            Some((IPC_KIND_FULLSCREEN, t0)),
            IPC_KIND_BACK,
            t0 + Duration::from_millis(10),
        ));
        assert!(!ipc_recent(
            Some((IPC_KIND_BACK, t0)),
            IPC_KIND_FULLSCREEN,
            t0 + Duration::from_millis(10),
        ));
        // A timestamp ahead of `now` is not "recent".
        assert!(!ipc_recent(
            Some((IPC_KIND_BACK, t0 + Duration::from_secs(1))),
            IPC_KIND_BACK,
            t0,
        ));
    }

    #[test]
    fn extra_shortcut_key_mapping_covers_gpui_and_js_key_names() {
        use super::{player_key_action, PlayerKeyAction};
        // Volume (↑/↓): GPUI key names and JS `event.key` values.
        for key in ["up", "ArrowUp"] {
            assert_eq!(
                player_key_action(key),
                Some(PlayerKeyAction::VolumeUp),
                "{key}"
            );
        }
        for key in ["down", "ArrowDown"] {
            assert_eq!(
                player_key_action(key),
                Some(PlayerKeyAction::VolumeDown),
                "{key}"
            );
        }
        // Speed cycle (<1005 keys): GPUI names and JS values, both
        // physical keys cycle forward (the existing CycleSpeed).
        for key in ["comma", ",", "<", "period", ".", ">"] {
            assert_eq!(
                player_key_action(key),
                Some(PlayerKeyAction::CycleSpeed),
                "{key}"
            );
        }
        // Episode neighbours.
        for key in ["n", "N"] {
            assert_eq!(
                player_key_action(key),
                Some(PlayerKeyAction::NextEpisode),
                "{key}"
            );
        }
        for key in ["p", "P"] {
            assert_eq!(
                player_key_action(key),
                Some(PlayerKeyAction::PrevEpisode),
                "{key}"
            );
        }
        // Digits 1-9 seek by percent; 0 is not a seek.
        for digit in 1..=9_u32 {
            assert_eq!(
                player_key_action(&digit.to_string()),
                Some(PlayerKeyAction::Digit(digit)),
                "{digit}"
            );
        }
        for key in ["0", "x", "", "f", "m", "escape", "space"] {
            assert_eq!(player_key_action(key), None, "{key}");
        }
    }

    #[test]
    fn extra_shortcut_ipc_kinds_dedup_like_back_and_fullscreen() {
        use super::{IPC_KIND_NEXT_EPISODE, IPC_KIND_PREV_EPISODE, IPC_KIND_SPEED_CYCLE};
        let t0 = Instant::now();
        let soon = t0 + Duration::from_millis(700);
        for kind in [
            IPC_KIND_SPEED_CYCLE,
            IPC_KIND_NEXT_EPISODE,
            IPC_KIND_PREV_EPISODE,
        ] {
            assert!(
                ipc_recent(Some((kind, t0)), kind, soon),
                "kind {kind} recent"
            );
            assert!(
                !ipc_recent(
                    Some((kind, t0)),
                    kind,
                    t0 + IPC_DEDUP_WINDOW + Duration::from_millis(1)
                ),
                "kind {kind} stale"
            );
            assert!(
                !ipc_recent(Some((IPC_KIND_BACK, t0)), kind, soon),
                "other kind must not suppress {kind}"
            );
        }
    }

    #[test]
    fn external_handoff_closes_player_only_when_launch_proceeds() {
        // Normal handoff: media with a target, no launch in flight.
        assert!(external_handoff_should_close_player(true, true, false));
        // No media to launch, or no target for `play_external`:
        // keep the integrated session rather than stranding the user.
        assert!(!external_handoff_should_close_player(false, true, false));
        assert!(!external_handoff_should_close_player(true, false, false));
        assert!(!external_handoff_should_close_player(false, false, false));
        // A launch is already in flight (duplicate-launch guard in
        // `play_external` will bail): do not tear the player down.
        assert!(!external_handoff_should_close_player(true, true, true));
    }

    #[test]
    fn played_entry_with_pref_carries_pref_and_derived_coords() {
        use crate::history::{HistoryKind, SubtitlePref};
        use crate::vistora::services::history_service::{play_entry_with_facts, PlayFacts};
        // Explicit language pref on an episode play: pref lands on
        // the episode entry with the played media's metadata.
        let entry = play_entry_with_facts(
            "Dark",
            Some("S01E02"),
            1200,
            Some("1399"),
            &["Drama".to_string()],
            Some(SubtitlePref::Lang("en".to_string())),
            PlayFacts::default(),
        );
        assert_eq!(entry.kind, HistoryKind::Episode);
        assert_eq!((entry.season, entry.episode), (Some(1), Some(2)));
        assert_eq!(entry.position_secs, Some(1200));
        assert_eq!(entry.tmdb_id.as_deref(), Some("1399"));
        assert_eq!(entry.genres, ["Drama"]);
        assert_eq!(
            entry.subtitle_pref,
            Some(SubtitlePref::Lang("en".to_string()))
        );
        // Explicit-off pref, and the no-pref plain path unchanged.
        let off = play_entry_with_facts(
            "Sintel",
            None,
            42,
            None,
            &[],
            Some(SubtitlePref::None),
            PlayFacts::default(),
        );
        assert_eq!(off.kind, HistoryKind::Movie);
        assert_eq!(off.subtitle_pref, Some(SubtitlePref::None));
        let plain =
            play_entry_with_facts("Sintel", None, 42, None, &[], None, PlayFacts::default());
        assert_eq!(plain.subtitle_pref, None);
    }

    #[test]
    fn resolve_player_return_page_keeps_origin_and_falls_back_home() {
        use super::resolve_player_return_page;
        use crate::vistora::navigation::Page;
        // #38: Back returns to wherever playback started from.
        assert_eq!(
            resolve_player_return_page(Some(Page::Explore)),
            Page::Explore
        );
        assert_eq!(
            resolve_player_return_page(Some(Page::Details)),
            Page::Details
        );
        assert_eq!(resolve_player_return_page(Some(Page::Search)), Page::Search);
        assert_eq!(resolve_player_return_page(Some(Page::Home)), Page::Home);
        // Issue #59: playback started from a collection returns there.
        assert_eq!(
            resolve_player_return_page(Some(Page::Collection)),
            Page::Collection
        );
        // No recorded origin (or a stale Player origin) falls back
        // to the pre-#38 unconditional Home.
        assert_eq!(resolve_player_return_page(None), Page::Home);
        assert_eq!(resolve_player_return_page(Some(Page::Player)), Page::Home);
    }

    #[test]
    fn close_player_records_every_integrated_kind_but_not_external_only() {
        // Served torrent session (the legacy path): records even before
        // any position was reported.
        assert!(close_player_should_record_history(true, false, 0.0));
        assert!(close_player_should_record_history(true, true, 120.0));
        // Local direct, local remux and remote-direct embedded plays:
        // no served handle, but the WebView session is live and a
        // position has been captured.
        assert!(close_player_should_record_history(false, true, 120.0));
        // A WebView session with no captured position yet (still
        // preparing): recording would only pollute history.
        assert!(!close_player_should_record_history(false, true, 0.0));
        // External-only plays and fallback-offer pages: no served
        // handle and no WebView. External plays are recorded by the
        // backend `run()` path instead, never here.
        assert!(!close_player_should_record_history(false, false, 120.0));
        assert!(!close_player_should_record_history(false, false, 0.0));
    }

    fn player_shell_state_fixture() -> super::PlayerShellState {
        super::PlayerShellState {
            player_completed: false,
            player_session_started_at: None,
            autoplay_consumed_generation: None,
            up_next_pending: None,
            player_rate: 1.0,
            player_prefs_apply_stage: 0,
            player_audio_track_seed_pending: false,
            player_return_page: None,
            external_launch_in_progress: false,
            pending_fallback_position: None,
            pending_resume_secs: None,
            player_media: None,
            player_webview: None,
            player_polling: false,
            player_ipc_rx: None,
            last_esc_seq: 0,
            last_fs_seq: 0,
            last_spd_seq: 0,
            last_nxt_seq: 0,
            last_prv_seq: 0,
            last_ipc_at: None,
            last_back_at: None,
            last_fullscreen_at: None,
            last_cycle_speed_at: None,
            last_episode_nav_at: None,
            player_fullscreen: false,
            fullscreen_set_at: None,
            chrome_phase: super::ChromePhase::Visible,
            last_pointer_activity: Instant::now(),
            last_page_key: String::new(),
            last_mouse_pos: None,
            served_player: None,
            served_live_stats: None,
            webview_build_outcome: super::diagnostics_service::WebViewBuildOutcome::NotAttempted,
            remuxed_player_path: None,
            tracked_player_html_path: None,
            player_subtitle_lang: None,
            player_subtitle_explicit: false,
            serve_generation: 0,
        }
    }

    #[test]
    fn player_ctl_session_facts_none_without_media_and_snapshots_media() {
        use crate::history::SubtitlePref;

        let now = Instant::now();
        let mut state = player_shell_state_fixture();
        let ui = PlayerUiState::default();
        assert!(
            state.session_facts(&ui, now).is_none(),
            "no media means no facts to record"
        );

        let mut media = MediaRef {
            title: "Dark".to_string(),
            episode_label: Some("S01E02".to_string()),
            genres: vec!["Drama".to_string(), "Sci-Fi".to_string()],
            ..MediaRef::default()
        };
        media.external_ids.tmdb = Some("1399".to_string());
        state.player_media = Some(media);
        state.player_subtitle_explicit = true;
        state.player_subtitle_lang = Some("en".to_string());
        state.player_completed = true;
        state.player_session_started_at = Some(
            now.checked_sub(Duration::from_secs(90))
                .expect("ninety seconds before now is representable"),
        );

        let ui = PlayerUiState {
            position_secs: 65.5,
            duration_secs: 0.0,
            subtitles_enabled: true,
            ..PlayerUiState::default()
        };
        let facts = state
            .session_facts(&ui, now)
            .expect("media present yields facts");
        assert_eq!(facts.title, "Dark", "title cloned from the media");
        assert_eq!(
            facts.episode_label.as_deref(),
            Some("S01E02"),
            "episode label cloned from the media"
        );
        assert_eq!(
            facts.tmdb_id.as_deref(),
            Some("1399"),
            "tmdb id cloned from the media external ids"
        );
        assert_eq!(
            facts.genres,
            ["Drama".to_string(), "Sci-Fi".to_string()],
            "genres cloned from the media"
        );
        assert_eq!(
            facts.subtitle_pref,
            Some(SubtitlePref::Lang("en".to_string())),
            "explicit enabled subtitles with a lang record that lang"
        );
        assert_eq!(facts.position, 65, "position floors to whole seconds");
        assert_eq!(
            facts.facts,
            super::history_service::PlayFacts {
                duration_secs: None,
                completed: Some(true),
                watched_secs: 90,
            },
            "unknown duration stays absent, completion is latched, watched is elapsed"
        );
    }

    #[test]
    fn player_ctl_is_recordable_matrix() {
        let mut state = player_shell_state_fixture();
        let ui = PlayerUiState {
            position_secs: 120.0,
            ..PlayerUiState::default()
        };
        let ui_zero = PlayerUiState {
            position_secs: 0.0,
            ..PlayerUiState::default()
        };
        // Close with neither a served handle nor a WebView is an
        // external-only/fallback page: never records here. The
        // WebView-plus-position branch cannot be built in this
        // fixture (an Entity needs a context) and is covered by the
        // `close_player_should_record_history` tests above.
        assert!(
            !state.is_recordable(&ui, false),
            "close with neither served nor webview records nothing"
        );
        assert!(
            !state.is_recordable(&ui, true),
            "superseding without a session start records nothing"
        );

        state.served_player = Some(super::playback_service::ServeCloseHandle::none());
        assert!(
            state.is_recordable(&ui_zero, false),
            "close with a served session records even at position 0"
        );
        assert!(
            !state.is_recordable(&ui_zero, true),
            "superseding a served session still needs the session start"
        );
        state.player_session_started_at = Some(Instant::now());
        assert!(
            state.is_recordable(&ui_zero, true),
            "superseding requires (and is satisfied by) start plus served"
        );
        assert!(
            state.is_recordable(&ui, true),
            "superseding served session with a position records"
        );

        state.served_player = None;
        assert!(
            !state.is_recordable(&ui, true),
            "superseding with a start but neither served nor webview records nothing"
        );
        assert!(
            !state.is_recordable(&ui, false),
            "close with neither served nor webview records nothing"
        );
    }

    #[test]
    fn player_ctl_capture_and_take_return_page() {
        use crate::vistora::navigation::Page;

        let mut state = player_shell_state_fixture();
        state.capture_return_page(Page::Player);
        assert_eq!(
            state.player_return_page, None,
            "capturing the Player page is a no-op"
        );

        state.capture_return_page(Page::Details);
        assert_eq!(
            state.player_return_page,
            Some(Page::Details),
            "a non-Player page is captured as the return origin"
        );
        state.capture_return_page(Page::Player);
        assert_eq!(
            state.player_return_page,
            Some(Page::Details),
            "a Player capture keeps the preset origin"
        );

        assert_eq!(
            state.take_return_page(),
            Some(Page::Details),
            "take returns the captured origin"
        );
        assert_eq!(state.player_return_page, None, "take empties the slot");
        assert_eq!(state.take_return_page(), None, "a second take yields None");
    }

    #[test]
    fn player_ctl_stash_fallback_position_only_with_media_and_past_one_second() {
        let mut state = player_shell_state_fixture();
        state.pending_fallback_position = Some(5.0);
        state.stash_fallback_position(false, 42.0);
        assert_eq!(
            state.pending_fallback_position,
            Some(5.0),
            "no media preserves the preset fallback position"
        );
        state.stash_fallback_position(true, 1.0);
        assert_eq!(
            state.pending_fallback_position, None,
            "position at 1.0s captures nothing"
        );
        state.pending_fallback_position = Some(5.0);
        state.stash_fallback_position(true, 0.5);
        assert_eq!(
            state.pending_fallback_position, None,
            "position below 1.0s captures nothing"
        );
        state.stash_fallback_position(true, 42.0);
        assert_eq!(
            state.pending_fallback_position,
            Some(42.0),
            "position past 1.0s is stashed verbatim"
        );
    }

    #[test]
    fn player_ctl_external_launch_begin_finish_cycle() {
        let mut state = player_shell_state_fixture();
        assert!(
            state.begin_external_launch(),
            "first begin claims the launch"
        );
        assert!(state.external_launch_in_progress, "begin sets the flag");
        assert!(
            !state.begin_external_launch(),
            "second begin while in flight is refused"
        );
        assert!(
            state.external_launch_in_progress,
            "refused begin leaves the flag set"
        );
        state.finish_external_launch();
        assert!(!state.external_launch_in_progress, "finish clears the flag");
        assert!(
            state.begin_external_launch(),
            "begin claims again after finish"
        );
        assert!(state.external_launch_in_progress, "re-begin sets the flag");
    }

    #[test]
    fn player_ctl_apply_fullscreen_toggle_sets_flag_and_instant() {
        let mut state = player_shell_state_fixture();
        let now = Instant::now();
        state.apply_fullscreen_toggle(true, now);
        assert!(state.player_fullscreen, "toggle to true sets the flag");
        assert_eq!(
            state.fullscreen_set_at,
            Some(now),
            "toggle stamps the supplied instant"
        );
        let later = now + Duration::from_secs(1);
        state.apply_fullscreen_toggle(false, later);
        assert!(!state.player_fullscreen, "toggle to false clears the flag");
        assert_eq!(
            state.fullscreen_set_at,
            Some(later),
            "toggle restamps with the supplied instant"
        );
    }

    #[test]
    fn player_ctl_should_exit_fullscreen_off_page_matrix() {
        let mut state = player_shell_state_fixture();
        assert!(
            !state.should_exit_fullscreen_off_page(false),
            "not fullscreen: no exit off-page"
        );
        assert!(
            !state.should_exit_fullscreen_off_page(true),
            "not fullscreen: no exit on-page"
        );
        state.player_fullscreen = true;
        assert!(
            state.should_exit_fullscreen_off_page(false),
            "fullscreen off-page must exit"
        );
        assert!(
            !state.should_exit_fullscreen_off_page(true),
            "fullscreen on-page stays"
        );
    }

    #[test]
    fn player_ctl_trust_window_exit_respects_grace_and_window_state() {
        let now = Instant::now();
        // Within grace (FULLSCREEN_GRACE is 750ms): the window may
        // still report the pre-toggle state, so never trust it.
        let mut state = player_shell_state_fixture();
        state.player_fullscreen = true;
        state.fullscreen_set_at = Some(now);
        assert!(
            !state.trust_window_exit(false, now),
            "within grace the window exit is not trusted"
        );
        assert!(state.player_fullscreen, "within grace flag unchanged");
        assert_eq!(
            state.fullscreen_set_at,
            Some(now),
            "within grace instant unchanged"
        );
        // Past grace and the window is not fullscreen: trust it.
        let settled_at = now
            .checked_sub(super::FULLSCREEN_GRACE + Duration::from_secs(1))
            .expect("grace plus one second before now is representable");
        state.fullscreen_set_at = Some(settled_at);
        assert!(
            state.trust_window_exit(false, now),
            "past grace the window exit is trusted"
        );
        assert!(
            !state.player_fullscreen,
            "trusted exit clears the fullscreen flag"
        );
        assert_eq!(
            state.fullscreen_set_at, None,
            "trusted exit clears the toggle instant"
        );
        // Past grace but the window still reports fullscreen: no trust.
        let mut state = player_shell_state_fixture();
        state.player_fullscreen = true;
        state.fullscreen_set_at = Some(settled_at);
        assert!(
            !state.trust_window_exit(true, now),
            "window fullscreen is never overridden"
        );
        assert!(state.player_fullscreen, "window-fullscreen flag unchanged");
        assert_eq!(
            state.fullscreen_set_at,
            Some(settled_at),
            "window-fullscreen instant unchanged"
        );
        // No toggle instant recorded: nothing to trust against.
        let mut state = player_shell_state_fixture();
        state.player_fullscreen = true;
        assert!(
            !state.trust_window_exit(false, now),
            "missing toggle instant never trusts the window"
        );
        assert!(state.player_fullscreen, "missing-instant flag unchanged");
        // Not fullscreen at all: no trust, whatever the window says.
        let mut state = player_shell_state_fixture();
        state.fullscreen_set_at = Some(settled_at);
        assert!(
            !state.trust_window_exit(false, now),
            "not fullscreen: window exit is not trusted"
        );
        assert_eq!(
            state.fullscreen_set_at,
            Some(settled_at),
            "not-fullscreen instant unchanged"
        );
    }

    #[test]
    fn player_ctl_sync_chrome_settled_and_animating_starts() {
        let now = Instant::now();
        let mut state = player_shell_state_fixture();
        state.chrome_phase = super::ChromePhase::Visible;
        assert_eq!(
            state.sync_chrome(true, now),
            1.0,
            "Visible + desired stays fully shown"
        );
        assert_eq!(
            state.chrome_phase,
            super::ChromePhase::Visible,
            "Visible + desired stays settled Visible"
        );
        let mut state = player_shell_state_fixture();
        state.chrome_phase = super::ChromePhase::Visible;
        assert_eq!(
            state.sync_chrome(false, now),
            1.0,
            "Visible + undesired starts from fully shown"
        );
        assert_eq!(
            state.chrome_phase,
            super::ChromePhase::Animating {
                from: 1.0,
                to: 0.0,
                started: now,
            },
            "Visible + undesired animates 1 -> 0 from now"
        );
        let mut state = player_shell_state_fixture();
        state.chrome_phase = super::ChromePhase::Hidden;
        assert_eq!(
            state.sync_chrome(true, now),
            0.0,
            "Hidden + desired starts from fully hidden"
        );
        assert_eq!(
            state.chrome_phase,
            super::ChromePhase::Animating {
                from: 0.0,
                to: 1.0,
                started: now,
            },
            "Hidden + desired animates 0 -> 1 from now"
        );
        let mut state = player_shell_state_fixture();
        state.chrome_phase = super::ChromePhase::Hidden;
        assert_eq!(
            state.sync_chrome(false, now),
            0.0,
            "Hidden + undesired stays fully hidden"
        );
        assert_eq!(
            state.chrome_phase,
            super::ChromePhase::Hidden,
            "Hidden + undesired stays settled Hidden"
        );
    }

    #[test]
    fn player_ctl_toggle_subtitles_flips_and_marks_explicit() {
        let mut ctl = player_shell_state_fixture();
        let mut ui = PlayerUiState {
            subtitles_enabled: true,
            ..PlayerUiState::default()
        };
        assert!(!ctl.toggle_subtitles(&mut ui));
        assert!(!ui.subtitles_enabled);
        assert!(ctl.player_subtitle_explicit);
        assert!(ctl.toggle_subtitles(&mut ui));
        assert!(ui.subtitles_enabled);
        assert!(ctl.player_subtitle_explicit);
    }

    #[test]
    fn player_ctl_adjust_subtitle_offset_clamps_via_oracle_and_marks_explicit() {
        let mut ctl = player_shell_state_fixture();
        let mut ui = PlayerUiState {
            subtitle_offset_secs: 9.5,
            ..PlayerUiState::default()
        };
        let expected = super::next_subtitle_offset(9.5, 5.0);
        assert_eq!(ctl.adjust_subtitle_offset(&mut ui, 5.0), expected);
        assert_eq!(ui.subtitle_offset_secs, expected);
        assert_eq!(ui.subtitle_offset_secs, 10.0);
        assert!(ctl.player_subtitle_explicit);
    }

    #[test]
    fn player_ctl_cycle_subtitle_size_advances_and_marks_explicit() {
        let mut ctl = player_shell_state_fixture();
        let mut ui = PlayerUiState {
            subtitle_size_percent: 100,
            ..PlayerUiState::default()
        };
        assert_eq!(ctl.cycle_subtitle_size(&mut ui), 125);
        assert_eq!(ui.subtitle_size_percent, 125);
        assert!(ctl.player_subtitle_explicit);
    }

    #[test]
    fn player_ctl_cycle_speed_sets_ui_and_ctl_rate_equal() {
        let mut ctl = player_shell_state_fixture();
        let mut ui = PlayerUiState {
            speed: 1.0,
            ..PlayerUiState::default()
        };
        let next = ctl.cycle_speed(&mut ui);
        assert_eq!(next, 1.25);
        assert_eq!(ui.speed, next);
        assert_eq!(ctl.player_rate, next);
    }

    #[test]
    fn player_ctl_cycle_audio_track_noop_without_tracks_and_advances_with_them() {
        let mut ctl = player_shell_state_fixture();
        ctl.player_audio_track_seed_pending = true;
        let mut ui = PlayerUiState {
            audio_track_count: -1,
            audio_active: None,
            ..PlayerUiState::default()
        };
        assert_eq!(ctl.cycle_audio_track(&mut ui), None);
        assert_eq!(ui.audio_active, None);
        assert!(ctl.player_audio_track_seed_pending);
        ui.audio_track_count = 0;
        assert_eq!(ctl.cycle_audio_track(&mut ui), None);
        assert_eq!(ui.audio_active, None);
        assert!(ctl.player_audio_track_seed_pending);
        ui.audio_track_count = 3;
        ui.audio_active = Some(0);
        assert_eq!(ctl.cycle_audio_track(&mut ui), Some(1));
        assert_eq!(ui.audio_active, Some(1));
        assert!(!ctl.player_audio_track_seed_pending);
    }

    #[test]
    fn player_ctl_apply_seek_drag_disabled_clears_drag_and_enabled_seeks() {
        use super::{apply_seek_drag, SeekDragEvent};
        // Disabled (unknown duration): any drag is dropped.
        let mut ui = PlayerUiState {
            seek_drag: Some(crate::vistora::pages::player::SeekDragState {
                down_fraction: 0.25,
                preview_fraction: Some(0.5),
            }),
            ..PlayerUiState::default()
        };
        assert_eq!(ui.duration_secs, 0.0);
        assert_eq!(
            apply_seek_drag(&mut ui, SeekDragEvent::Move(Some(0.75))),
            None
        );
        assert_eq!(ui.seek_drag, None);
        // Enabled: Down seeks immediately and records the position.
        ui.duration_secs = 120.0;
        ui.position_secs = 0.0;
        assert_eq!(
            apply_seek_drag(&mut ui, SeekDragEvent::Down(Some(0.5))),
            Some(60.0)
        );
        assert_eq!(ui.position_secs, 60.0);
        assert!(ui.seek_drag.is_some());
        // Enabled: Move only previews, returns None, position unchanged.
        assert_eq!(
            apply_seek_drag(&mut ui, SeekDragEvent::Move(Some(0.75))),
            None
        );
        assert_eq!(ui.position_secs, 60.0);
        assert_eq!(
            ui.seek_drag.map(|drag| drag.preview_fraction),
            Some(Some(0.75))
        );
    }

    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "reset inventory test enumerates every owned and excluded field verbatim"
    )]
    fn player_shell_state_reset_session_clears_owned_fields_and_preserves_excluded() {
        use crate::vistora::navigation::Page;
        let now = Instant::now();
        let mut state = player_shell_state_fixture();
        state.serve_generation = 5;
        state.served_live_stats = Some(std::sync::Arc::new(std::sync::Mutex::new(None)));
        state.player_subtitle_lang = Some("en".to_string());
        state.player_subtitle_explicit = true;
        state.pending_resume_secs = Some(42.0);
        let (_tx, rx) = std::sync::mpsc::channel::<String>();
        state.player_ipc_rx = Some(std::sync::Arc::new(std::sync::Mutex::new(rx)));
        state.player_media = Some(MediaRef::default());
        state.player_polling = true;
        state.player_completed = true;
        state.up_next_pending = Some(super::UpNextPending::new(MediaRef::default(), 5, now, 10));
        state.player_session_started_at = Some(now);
        state.player_prefs_apply_stage = 2;
        state.player_audio_track_seed_pending = true;
        state.player_rate = 3.0;
        // Excluded fields: reset_session must NOT touch these (they are
        // reset elsewhere, or owned by the cleanup fns / shell).
        state.last_esc_seq = 3;
        state.last_fs_seq = 4;
        state.last_spd_seq = 5;
        state.last_nxt_seq = 6;
        state.last_prv_seq = 7;
        state.last_ipc_at = Some((1, now));
        state.last_back_at = Some(now);
        state.last_fullscreen_at = Some(now);
        state.last_cycle_speed_at = Some(now);
        state.last_episode_nav_at = Some(now);
        state.player_fullscreen = true;
        state.fullscreen_set_at = Some(now);
        state.chrome_phase = super::ChromePhase::Hidden;
        state.last_pointer_activity = now;
        state.last_page_key = "k".to_string();
        state.pending_fallback_position = Some(9.0);
        state.player_return_page = Some(Page::Home);
        state.external_launch_in_progress = true;
        state.remuxed_player_path = Some(std::path::PathBuf::from("/tmp/playr-remux/x.mp4"));
        state.tracked_player_html_path = Some(std::path::PathBuf::from("/tmp/player.html"));
        state.webview_build_outcome = super::diagnostics_service::WebViewBuildOutcome::BuiltOk;
        state.autoplay_consumed_generation = Some(5);

        let served = state.reset_session(1.5);

        assert!(served.is_none(), "no served player to return");
        assert_eq!(state.serve_generation, 6, "generation bumps once");
        assert!(state.served_player.is_none(), "served player taken");
        assert!(state.served_live_stats.is_none(), "live stats cleared");
        assert!(state.player_webview.is_none(), "webview cleared");
        assert!(
            state.player_subtitle_lang.is_none(),
            "subtitle lang cleared"
        );
        assert!(!state.player_subtitle_explicit, "subtitle explicit cleared");
        assert!(
            state.pending_resume_secs.is_none(),
            "pending resume cleared"
        );
        assert!(state.player_ipc_rx.is_none(), "ipc receiver cleared");
        assert!(state.player_media.is_none(), "media cleared");
        assert!(!state.player_polling, "polling cleared");
        assert!(!state.player_completed, "completed cleared");
        assert!(state.up_next_pending.is_none(), "up-next pending cleared");
        assert!(
            state.player_session_started_at.is_none(),
            "session start cleared"
        );
        assert_eq!(state.player_prefs_apply_stage, 0, "prefs stage cleared");
        assert!(
            !state.player_audio_track_seed_pending,
            "audio seed pending cleared"
        );
        assert_eq!(state.player_rate, 1.5, "rate param applied");
        // Excluded: preserved verbatim.
        assert_eq!(state.last_esc_seq, 3, "last_esc_seq preserved");
        assert_eq!(state.last_fs_seq, 4, "last_fs_seq preserved");
        assert_eq!(state.last_spd_seq, 5, "last_spd_seq preserved");
        assert_eq!(state.last_nxt_seq, 6, "last_nxt_seq preserved");
        assert_eq!(state.last_prv_seq, 7, "last_prv_seq preserved");
        assert_eq!(state.last_ipc_at, Some((1, now)), "last_ipc_at preserved");
        assert_eq!(state.last_back_at, Some(now), "last_back_at preserved");
        assert_eq!(
            state.last_fullscreen_at,
            Some(now),
            "last_fullscreen_at preserved"
        );
        assert_eq!(
            state.last_cycle_speed_at,
            Some(now),
            "last_cycle_speed_at preserved"
        );
        assert_eq!(
            state.last_episode_nav_at,
            Some(now),
            "last_episode_nav_at preserved"
        );
        assert!(state.player_fullscreen, "fullscreen preserved");
        assert_eq!(
            state.fullscreen_set_at,
            Some(now),
            "fullscreen_set_at preserved"
        );
        assert_eq!(
            state.chrome_phase,
            super::ChromePhase::Hidden,
            "chrome phase preserved"
        );
        assert_eq!(
            state.last_pointer_activity, now,
            "last pointer activity preserved"
        );
        assert_eq!(state.last_page_key, "k", "last page key preserved");
        assert_eq!(
            state.pending_fallback_position,
            Some(9.0),
            "pending fallback position preserved"
        );
        assert_eq!(
            state.player_return_page,
            Some(Page::Home),
            "return page preserved"
        );
        assert!(
            state.external_launch_in_progress,
            "external launch preserved"
        );
        assert_eq!(
            state.remuxed_player_path,
            Some(std::path::PathBuf::from("/tmp/playr-remux/x.mp4")),
            "remuxed path preserved (cleanup fn owns it)"
        );
        assert_eq!(
            state.tracked_player_html_path,
            Some(std::path::PathBuf::from("/tmp/player.html")),
            "tracked html path preserved (cleanup fn owns it)"
        );
        assert_eq!(
            state.webview_build_outcome,
            super::diagnostics_service::WebViewBuildOutcome::BuiltOk,
            "webview build outcome preserved"
        );
        assert_eq!(
            state.autoplay_consumed_generation,
            Some(5),
            "autoplay consumed generation preserved"
        );
    }

    #[test]
    fn player_shell_state_reset_session_returns_served_handle() {
        let mut state = player_shell_state_fixture();
        state.serve_generation = 5;
        state.served_player = Some(super::playback_service::ServeCloseHandle::none());

        let served = state.reset_session(2.0);

        let handle = served.expect("served handle returned to the shell");
        handle.close();
        assert!(state.served_player.is_none(), "served player taken");
        assert_eq!(state.serve_generation, 6, "generation bumps once");
        assert_eq!(state.player_rate, 2.0, "rate param applied");
    }

    #[test]
    fn player_shell_state_supersede_previous_returns_handle_and_bumps_generation() {
        let mut state = player_shell_state_fixture();
        state.serve_generation = 5;
        state.served_player = Some(super::playback_service::ServeCloseHandle::none());
        state.served_live_stats = Some(std::sync::Arc::new(std::sync::Mutex::new(None)));
        state.player_media = Some(MediaRef::default());

        let (served, generation) = state.supersede_previous();

        let handle = served.expect("served handle returned to the shell");
        handle.close();
        assert_eq!(generation, 6, "returned generation is the bumped one");
        assert_eq!(state.serve_generation, 6, "generation bumps once");
        assert!(state.served_player.is_none(), "served player taken");
        assert!(state.served_live_stats.is_none(), "live stats cleared");
        assert!(
            state.player_media.is_some(),
            "still-old media preserved for the outgoing-facts recording"
        );
    }

    #[test]
    fn player_shell_state_supersede_previous_without_handle_returns_none_and_bumps() {
        let mut state = player_shell_state_fixture();
        state.serve_generation = 5;

        let (served, generation) = state.supersede_previous();

        assert!(served.is_none(), "no served player to return");
        assert_eq!(generation, 6, "returned generation is the bumped one");
        assert_eq!(state.serve_generation, 6, "generation bumps once");
        assert!(state.served_player.is_none(), "served player stays taken");
        assert!(state.served_live_stats.is_none(), "live stats stay None");
    }

    #[test]
    fn player_shell_state_admit_command_debounces_by_family_slot() {
        let t0 = Instant::now();
        let mut state = player_shell_state_fixture();
        // Commands without a debounce slot are always admitted and
        // stamp nothing.
        assert!(state.admit_command(&PlayerCommand::TogglePlay, t0));
        assert!(state.admit_command(&PlayerCommand::TogglePlay, t0));
        assert_eq!(state.last_back_at, None, "TogglePlay stamps no slot");
        assert_eq!(state.last_fullscreen_at, None, "TogglePlay stamps no slot");
        assert_eq!(state.last_cycle_speed_at, None, "TogglePlay stamps no slot");
        assert_eq!(state.last_episode_nav_at, None, "TogglePlay stamps no slot");
        // First Escape is admitted and stamps the shared Back slot;
        // an immediate repeat (same family, same instant or within
        // the window) is dropped.
        assert!(state.admit_command(&PlayerCommand::Escape, t0));
        assert_eq!(state.last_back_at, Some(t0), "Escape stamps last_back_at");
        assert!(!state.admit_command(&PlayerCommand::Escape, t0));
        assert!(!state.admit_command(&PlayerCommand::Back, t0 + Duration::from_millis(599)));
        assert_eq!(
            state.last_back_at,
            Some(t0),
            "debounced repeats do not restamp"
        );
        // Fullscreen has its own slot: admitted within the Back window.
        let fs_at = t0 + Duration::from_millis(599);
        assert!(state.admit_command(&PlayerCommand::Fullscreen, fs_at));
        assert_eq!(state.last_fullscreen_at, Some(fs_at));
        // After the window a deliberate repeat goes through and restamps.
        let later = t0 + COMMAND_DEBOUNCE;
        assert!(state.admit_command(&PlayerCommand::Escape, later));
        assert_eq!(state.last_back_at, Some(later), "admitted repeat restamps");
    }

    #[test]
    fn player_shell_state_note_ipc_command_maps_kinds() {
        let t0 = Instant::now();
        let cases = [
            (PlayerCommand::Escape, IPC_KIND_BACK),
            (PlayerCommand::Fullscreen, IPC_KIND_FULLSCREEN),
            (PlayerCommand::CycleSpeed, IPC_KIND_SPEED_CYCLE),
            (PlayerCommand::NextEpisode, IPC_KIND_NEXT_EPISODE),
            (PlayerCommand::PrevEpisode, IPC_KIND_PREV_EPISODE),
        ];
        for (command, kind) in &cases {
            let mut state = player_shell_state_fixture();
            state.note_ipc_command(command, t0);
            assert_eq!(
                state.last_ipc_at,
                Some((*kind, t0)),
                "{command:?} stamps its dedup kind"
            );
        }
        // Commands with no dedup kind leave the record untouched.
        let mut state = player_shell_state_fixture();
        state.note_ipc_command(&PlayerCommand::TogglePlay, t0);
        assert_eq!(state.last_ipc_at, None, "TogglePlay has no dedup kind");
    }

    #[test]
    fn player_shell_state_ipc_recent_method_matches_kind_and_window() {
        let t0 = Instant::now();
        let mut state = player_shell_state_fixture();
        assert!(!state.ipc_recent(IPC_KIND_BACK, t0), "no IPC record yet");
        state.note_ipc_command(&PlayerCommand::Escape, t0);
        assert!(state.ipc_recent(IPC_KIND_BACK, t0), "same kind is recent");
        assert!(
            !state.ipc_recent(IPC_KIND_FULLSCREEN, t0),
            "different kind does not match"
        );
        assert!(!state.ipc_recent(
            IPC_KIND_BACK,
            t0 + IPC_DEDUP_WINDOW + Duration::from_millis(1)
        ));
    }

    #[test]
    fn player_shell_state_install_served_session_installs_handle_and_stats() {
        let mut state = player_shell_state_fixture();
        assert!(state.served_player.is_none(), "no served handle yet");
        assert!(state.served_live_stats.is_none(), "no live stats yet");

        state.install_served_session(
            super::playback_service::ServeCloseHandle::none(),
            Some(std::sync::Arc::new(std::sync::Mutex::new(None))),
        );

        assert!(state.served_player.is_some(), "close handle installed");
        assert!(state.served_live_stats.is_some(), "live stats installed");
        let handle = state
            .served_player
            .take()
            .expect("installed handle is taken back");
        handle.close();

        // A non-torrent (direct) serving outcome carries no stats
        // cell: installing `None` clears the previous cell while the
        // handle is still installed.
        state.install_served_session(super::playback_service::ServeCloseHandle::none(), None);
        assert!(state.served_player.is_some(), "close handle installed");
        assert!(
            state.served_live_stats.is_none(),
            "no stats cell for a direct hit"
        );
    }

    #[test]
    fn player_shell_state_finish_embedded_start_applies_some_params_and_resets_marks() {
        let now = Instant::now();
        let mut state = player_shell_state_fixture();
        state.last_esc_seq = 3;
        state.last_fs_seq = 4;
        state.last_spd_seq = 5;
        state.last_nxt_seq = 6;
        state.last_prv_seq = 7;
        state.last_ipc_at = Some((1, now));
        state.last_back_at = Some(now);
        state.last_fullscreen_at = Some(now);
        state.last_cycle_speed_at = Some(now);
        state.last_episode_nav_at = Some(now);
        state.player_completed = true;
        state.up_next_pending = Some(super::UpNextPending::new(MediaRef::default(), 5, now, 10));
        state.player_prefs_apply_stage = 2;
        state.player_rate = 9.9;
        state.player_subtitle_lang = Some("en".to_string());
        state.player_subtitle_explicit = true;
        state.player_audio_track_seed_pending = false;
        state.pending_resume_secs = None;
        state.player_session_started_at = None;

        state.finish_embedded_start(true, Some("fr".to_string()), 1.25, Some(42.0));

        assert!(
            state.player_audio_track_seed_pending,
            "audio seed pending param applied"
        );
        assert_eq!(
            state.player_subtitle_lang,
            Some("fr".to_string()),
            "subtitle lang param applied"
        );
        assert!(
            !state.player_subtitle_explicit,
            "subtitle explicit cleared for the fresh session"
        );
        assert_eq!(state.last_esc_seq, 0, "last_esc_seq re-baselined");
        assert_eq!(state.last_fs_seq, 0, "last_fs_seq re-baselined");
        assert_eq!(state.last_spd_seq, 0, "last_spd_seq re-baselined");
        assert_eq!(state.last_nxt_seq, 0, "last_nxt_seq re-baselined");
        assert_eq!(state.last_prv_seq, 0, "last_prv_seq re-baselined");
        assert!(!state.player_completed, "completion latch cleared");
        assert!(state.up_next_pending.is_none(), "up-next pending cleared");
        assert!(
            state.player_session_started_at.is_some(),
            "session start stamped"
        );
        assert_eq!(state.player_rate, 1.25, "rate param applied");
        assert!(state.last_ipc_at.is_none(), "ipc dedup record cleared");
        assert!(state.last_back_at.is_none(), "back debounce cleared");
        assert!(
            state.last_fullscreen_at.is_none(),
            "fullscreen debounce cleared"
        );
        assert!(
            state.last_cycle_speed_at.is_none(),
            "cycle-speed debounce cleared"
        );
        assert!(
            state.last_episode_nav_at.is_none(),
            "episode-nav debounce cleared"
        );
        assert_eq!(state.player_prefs_apply_stage, 1, "prefs stage armed");
        assert_eq!(
            state.pending_resume_secs,
            Some(42.0),
            "pending resume param applied"
        );
    }

    #[test]
    fn player_shell_state_finish_embedded_start_applies_none_params_and_clears_old_values() {
        let now = Instant::now();
        let mut state = player_shell_state_fixture();
        state.last_esc_seq = 3;
        state.last_fs_seq = 4;
        state.last_spd_seq = 5;
        state.last_nxt_seq = 6;
        state.last_prv_seq = 7;
        state.last_ipc_at = Some((1, now));
        state.last_back_at = Some(now);
        state.last_fullscreen_at = Some(now);
        state.last_cycle_speed_at = Some(now);
        state.last_episode_nav_at = Some(now);
        state.player_completed = true;
        state.up_next_pending = Some(super::UpNextPending::new(MediaRef::default(), 5, now, 10));
        state.player_prefs_apply_stage = 2;
        state.player_rate = 9.9;
        state.player_subtitle_lang = Some("en".to_string());
        state.player_subtitle_explicit = true;
        state.player_audio_track_seed_pending = true;
        state.pending_resume_secs = Some(99.0);
        state.player_session_started_at = None;

        state.finish_embedded_start(false, None, 2.5, None);

        assert!(
            !state.player_audio_track_seed_pending,
            "audio seed pending param applied"
        );
        assert!(
            state.player_subtitle_lang.is_none(),
            "subtitle lang param applied"
        );
        assert!(
            !state.player_subtitle_explicit,
            "subtitle explicit cleared for the fresh session"
        );
        assert_eq!(
            (
                state.last_esc_seq,
                state.last_fs_seq,
                state.last_spd_seq,
                state.last_nxt_seq,
                state.last_prv_seq
            ),
            (0, 0, 0, 0, 0),
            "gesture counters re-baselined"
        );
        assert!(!state.player_completed, "completion latch cleared");
        assert!(state.up_next_pending.is_none(), "up-next pending cleared");
        assert!(
            state.player_session_started_at.is_some(),
            "session start stamped"
        );
        assert_eq!(state.player_rate, 2.5, "rate param applied");
        assert!(state.last_ipc_at.is_none(), "ipc dedup record cleared");
        assert!(state.last_back_at.is_none(), "back debounce cleared");
        assert!(
            state.last_fullscreen_at.is_none(),
            "fullscreen debounce cleared"
        );
        assert!(
            state.last_cycle_speed_at.is_none(),
            "cycle-speed debounce cleared"
        );
        assert!(
            state.last_episode_nav_at.is_none(),
            "episode-nav debounce cleared"
        );
        assert_eq!(state.player_prefs_apply_stage, 1, "prefs stage armed");
        assert!(
            state.pending_resume_secs.is_none(),
            "pending resume param applied"
        );
    }

    #[test]
    fn player_shell_state_cleanup_tracked_remux_deletes_file_and_clears_path() {
        let dir = super::remux_service::remux_temp_dir();
        std::fs::create_dir_all(&dir).expect("create remux temp dir");
        let path = super::remux_service::remux_output_path(std::path::Path::new(
            "/films/cleanup-test.mkv",
        ));
        std::fs::write(&path, b"remuxed").expect("write tracked remux output");
        assert!(path.exists(), "tracked remux output exists before cleanup");

        let mut state = player_shell_state_fixture();
        state.remuxed_player_path = Some(path.clone());
        state.cleanup_tracked_remux();

        assert!(!path.exists(), "tracked remux output deleted");
        assert!(
            state.remuxed_player_path.is_none(),
            "tracked remux path cleared"
        );
        // Idempotent: a repeat call no-ops.
        state.cleanup_tracked_remux();
        assert!(state.remuxed_player_path.is_none());
    }

    #[test]
    fn player_shell_state_cleanup_tracked_player_html_deletes_file_and_clears_path() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let path = std::env::temp_dir().join(format!(
            "playr-player-html-cleanup-test-{}-{stamp}.html",
            std::process::id()
        ));
        std::fs::write(&path, b"<html></html>").expect("write tracked player html");
        assert!(path.exists(), "tracked player html exists before cleanup");

        let mut state = player_shell_state_fixture();
        state.tracked_player_html_path = Some(path.clone());
        state.cleanup_tracked_player_html();

        assert!(!path.exists(), "tracked player html deleted");
        assert!(
            state.tracked_player_html_path.is_none(),
            "tracked player html path cleared"
        );
        state.cleanup_tracked_player_html();
        assert!(state.tracked_player_html_path.is_none());
    }

    #[test]
    fn player_shell_state_gesture_fallback_fires_on_esc_increase_and_advances_baseline() {
        let mut state = player_shell_state_fixture();
        let snap = PlayerSnapshot {
            esc_seq: 1,
            ..snapshot(None, 0, 0.0, -1)
        };

        let commands = state.gesture_fallback_commands(&snap, Instant::now());

        assert_eq!(commands, vec![PlayerCommand::Escape]);
        assert_eq!(state.last_esc_seq, 1, "baseline advanced to the snapshot");
    }

    #[test]
    fn player_shell_state_gesture_fallback_suppresses_recent_ipc_but_advances_baseline() {
        let mut state = player_shell_state_fixture();
        state.last_ipc_at = Some((IPC_KIND_BACK, Instant::now()));
        let snap = PlayerSnapshot {
            esc_seq: 2,
            ..snapshot(None, 0, 0.0, -1)
        };

        let commands = state.gesture_fallback_commands(&snap, Instant::now());

        assert!(
            commands.is_empty(),
            "the IPC fast path already executed this gesture"
        );
        assert_eq!(state.last_esc_seq, 2, "suppressed fires never retry");
    }

    #[test]
    fn player_shell_state_gesture_fallback_no_increase_fires_nothing() {
        let mut state = player_shell_state_fixture();
        let snap = snapshot(None, 0, 0.0, -1);

        let commands = state.gesture_fallback_commands(&snap, Instant::now());

        assert!(commands.is_empty(), "no gesture counter increased");
        assert_eq!(state.last_esc_seq, 0);
    }

    #[test]
    fn player_shell_state_apply_snapshot_applies_position_and_duration_to_ui() {
        let mut state = player_shell_state_fixture();
        let mut ui = PlayerUiState::default();
        let mut empty_polls = 0;
        let mut had_error_note = false;
        let snap = PlayerSnapshot {
            position: Some(12.0),
            duration: Some(100.0),
            paused: Some(false),
            buffered: Some(120.0),
            ..snapshot(None, 0, 0.0, -1)
        };

        let commands = state.apply_player_snapshot(
            &mut ui,
            &snap,
            &mut empty_polls,
            &mut had_error_note,
            true,
            true,
        );

        assert!(commands.is_empty(), "no gesture counters increased");
        assert_eq!(ui.position_secs, 12.0);
        assert_eq!(ui.duration_secs, 100.0);
        assert!(ui.playing);
        assert_eq!(empty_polls, 0);
        assert!(!had_error_note);
    }

    #[test]
    fn player_shell_state_apply_snapshot_ended_latches_completed() {
        let mut state = player_shell_state_fixture();
        let mut ui = PlayerUiState {
            playing: true,
            buffering: true,
            ..PlayerUiState::default()
        };
        let mut empty_polls = 0;
        let mut had_error_note = false;
        // `paused`/`buffered` stay missing so the later branches do
        // not recompute `playing`/`buffering`: only the reconcile
        // `ended` handling can clear them here.
        let snap = PlayerSnapshot {
            duration: Some(100.0),
            ended: Some(true),
            ..snapshot(None, 0, 0.0, -1)
        };

        state.apply_player_snapshot(
            &mut ui,
            &snap,
            &mut empty_polls,
            &mut had_error_note,
            true,
            true,
        );

        assert!(state.player_completed, "ended latches completion");
        assert!(!ui.playing);
        assert!(!ui.buffering);
        assert!(ui.can_embed, "ended is completion, not a failure latch");
    }

    #[test]
    fn player_shell_state_apply_snapshot_empty_increments_empty_polls() {
        let mut state = player_shell_state_fixture();
        let mut ui = PlayerUiState::default();
        let mut empty_polls = 0;
        let mut had_error_note = false;
        let snap = snapshot(None, 0, 0.0, -1);

        state.apply_player_snapshot(
            &mut ui,
            &snap,
            &mut empty_polls,
            &mut had_error_note,
            true,
            true,
        );

        assert_eq!(empty_polls, 1);
        assert!(!had_error_note);
    }

    #[test]
    fn player_shell_state_apply_snapshot_unsupported_error_latches_embed_failure() {
        let mut state = player_shell_state_fixture();
        let mut ui = PlayerUiState::default();
        let mut empty_polls = 3;
        let mut had_error_note = false;
        // HTMLMediaElement code 4 (src-not-supported): unsupported.
        let snap = snapshot(None, 4, 0.0, -1);

        state.apply_player_snapshot(
            &mut ui,
            &snap,
            &mut empty_polls,
            &mut had_error_note,
            true,
            true,
        );

        assert!(!ui.can_embed);
        assert_eq!(
            ui.embed_note.as_deref(),
            Some("The integrated player can't play this file.")
        );
        assert!(ui.external_allowed, "fallback offer was passed in");
        assert!(ui.fallback_reason.is_some());
        assert_eq!(ui.error_note, None);
        assert_eq!(empty_polls, 0);
    }

    #[test]
    fn player_shell_state_prefs_stage_helpers_follow_stage_transitions() {
        let mut state = player_shell_state_fixture();
        assert!(!state.prefs_apply_pending(), "stage 0: nothing pending");
        assert_eq!(state.player_prefs_apply_stage, 0);

        state.player_prefs_apply_stage = 1;
        assert!(state.prefs_apply_pending());

        state.mark_prefs_applied();
        assert_eq!(state.player_prefs_apply_stage, 2);
        assert!(!state.prefs_apply_pending());

        state.clear_prefs_stage_after_snapshot(true);
        assert_eq!(
            state.player_prefs_apply_stage, 2,
            "just-applied keeps stage"
        );

        state.clear_prefs_stage_after_snapshot(false);
        assert_eq!(
            state.player_prefs_apply_stage, 0,
            "next snapshot clears stage"
        );
    }

    #[test]
    fn player_shell_state_consume_audio_seed_pending_applied_and_cleared() {
        // Not pending: nothing to consume, even with a usable count.
        let mut state = player_shell_state_fixture();
        assert_eq!(
            state.consume_audio_seed(Some(3), Some(1)),
            super::AudioSeed::Pending
        );

        // Unknown/non-positive counts keep the seed pending.
        let mut state = player_shell_state_fixture();
        state.player_audio_track_seed_pending = true;
        assert_eq!(
            state.consume_audio_seed(None, Some(1)),
            super::AudioSeed::Pending
        );
        assert!(state.player_audio_track_seed_pending);
        assert_eq!(
            state.consume_audio_seed(Some(-1), Some(1)),
            super::AudioSeed::Pending
        );
        assert!(
            state.player_audio_track_seed_pending,
            "unknown count keeps the seed pending"
        );

        // Positive count with an in-range configured index applies.
        let mut state = player_shell_state_fixture();
        state.player_audio_track_seed_pending = true;
        assert_eq!(
            state.consume_audio_seed(Some(3), Some(1)),
            super::AudioSeed::Applied(1)
        );
        assert!(!state.player_audio_track_seed_pending);

        // Positive count with an out-of-range (or unset) index clears.
        let mut state = player_shell_state_fixture();
        state.player_audio_track_seed_pending = true;
        assert_eq!(
            state.consume_audio_seed(Some(3), Some(5)),
            super::AudioSeed::Cleared
        );
        assert!(!state.player_audio_track_seed_pending);

        let mut state = player_shell_state_fixture();
        state.player_audio_track_seed_pending = true;
        assert_eq!(
            state.consume_audio_seed(Some(3), None),
            super::AudioSeed::Cleared
        );
        assert!(!state.player_audio_track_seed_pending);
    }

    #[test]
    fn player_shell_state_take_resume_seek_waits_for_duration_and_drops_near_end() {
        // No pending resume: nothing to take.
        let mut state = player_shell_state_fixture();
        assert_eq!(state.take_resume_seek(Some(100.0)), None);

        // Duration unknown/non-positive: keep the pending position.
        let mut state = player_shell_state_fixture();
        state.pending_resume_secs = Some(30.0);
        assert_eq!(state.take_resume_seek(None), None);
        assert_eq!(state.pending_resume_secs, Some(30.0));
        assert_eq!(state.take_resume_seek(Some(0.0)), None);
        assert_eq!(state.pending_resume_secs, Some(30.0));

        // Seekable: returns the position and clears it.
        assert_eq!(state.take_resume_seek(Some(100.0)), Some(30.0));
        assert_eq!(state.pending_resume_secs, None);

        // Near the end: clears without seeking.
        let mut state = player_shell_state_fixture();
        state.pending_resume_secs = Some(96.0);
        assert_eq!(state.take_resume_seek(Some(100.0)), None);
        assert_eq!(state.pending_resume_secs, None);
    }

    #[test]
    fn player_shell_state_clear_autoplay_marker_only_when_not_completed() {
        let mut state = player_shell_state_fixture();
        state.autoplay_consumed_generation = Some(7);
        state.clear_autoplay_marker_if_not_completed();
        assert_eq!(state.autoplay_consumed_generation, None);

        let mut state = player_shell_state_fixture();
        state.player_completed = true;
        state.autoplay_consumed_generation = Some(7);
        state.clear_autoplay_marker_if_not_completed();
        assert_eq!(
            state.autoplay_consumed_generation,
            Some(7),
            "completed latch keeps the consumed marker"
        );
    }

    fn player_ui_with_up_next_card(episode_label: &str) -> PlayerUiState {
        PlayerUiState {
            up_next: Some(super::UpNextCard {
                title: "Dark".to_string(),
                episode_label: Some(episode_label.to_string()),
                remaining_secs: 5,
            }),
            ..Default::default()
        }
    }

    #[test]
    fn player_shell_state_arm_up_next_play_now_clears_completed_pending_and_card() {
        use super::UpNextArm;
        let mut state = player_shell_state_fixture();
        state.player_completed = true;
        state.up_next_pending = Some(super::UpNextPending::new(
            autoplay_series_ref(Some("S01E02")),
            0,
            Instant::now(),
            5,
        ));
        let mut ui = player_ui_with_up_next_card("S01E02");
        let media = autoplay_series_ref(Some("S01E03"));
        assert!(
            media.play_target.is_some(),
            "fixture media carries a playable source"
        );
        // Raw countdown 0 (sanitize keeps 0) is the legacy play-now.
        let outcome = state.arm_up_next(&mut ui, &media, 0, true, 0);
        assert_eq!(outcome, UpNextArm::PlayNow);
        assert!(!state.player_completed, "play-now consumes the latch");
        assert!(state.up_next_pending.is_none(), "pending cleared");
        assert!(ui.up_next.is_none(), "card cleared");
    }

    #[test]
    fn player_shell_state_arm_up_next_countdown_arms_pending_and_card() {
        use super::UpNextArm;
        let mut state = player_shell_state_fixture();
        state.player_completed = true;
        let mut ui = PlayerUiState::default();
        let media = autoplay_series_ref(Some("S01E03"));
        // `sanitize_autoplay_countdown_secs` clamps to `0..=30`, so
        // raw 5 stays 5.
        let outcome = state.arm_up_next(&mut ui, &media, 7, true, 5);
        assert_eq!(outcome, UpNextArm::Countdown);
        assert!(
            state.player_completed,
            "latch stays set while counting down"
        );
        let pending = state
            .up_next_pending
            .as_ref()
            .expect("countdown arms a pending play");
        assert_eq!(pending.generation, 7, "pending keeps the armed generation");
        assert_eq!(pending.media, media, "pending keeps the armed media");
        let card = ui.up_next.as_ref().expect("countdown shows the card");
        assert_eq!(card.title, "Dark");
        assert_eq!(card.episode_label.as_deref(), Some("S01E03"));
        assert_eq!(card.remaining_secs, 5);
    }

    #[test]
    fn player_shell_state_arm_up_next_none_leaves_state_untouched() {
        use super::UpNextArm;
        let mut state = player_shell_state_fixture();
        state.player_completed = true;
        state.up_next_pending = Some(super::UpNextPending::new(
            autoplay_series_ref(Some("S01E02")),
            3,
            Instant::now(),
            5,
        ));
        let mut ui = player_ui_with_up_next_card("S01E02");
        let card_before = ui.up_next.clone();
        let media = autoplay_series_ref(Some("S01E03"));
        let outcome = state.arm_up_next(&mut ui, &media, 3, false, 5);
        assert_eq!(outcome, UpNextArm::None);
        assert!(
            state.player_completed,
            "autoplay-off arm must not consume the latch"
        );
        let pending = state
            .up_next_pending
            .as_ref()
            .expect("autoplay-off arm keeps the existing pending");
        assert_eq!(pending.generation, 3);
        assert_eq!(pending.media.episode_label.as_deref(), Some("S01E02"));
        assert_eq!(ui.up_next, card_before, "autoplay-off arm keeps the card");
    }

    #[test]
    fn player_shell_state_tick_up_next_remaining_updates_card_and_keeps_pending() {
        let now = Instant::now();
        let mut state = player_shell_state_fixture();
        state.player_completed = true;
        // Fixture `serve_generation` is 0; armed for 5s, ticked 1s in.
        state.up_next_pending = Some(super::UpNextPending::new(
            autoplay_series_ref(Some("S01E03")),
            0,
            now,
            5,
        ));
        let mut ui = player_ui_with_up_next_card("S01E03");
        assert_eq!(
            state.tick_up_next(&mut ui, now + Duration::from_secs(1)),
            None
        );
        assert!(
            state.up_next_pending.is_some(),
            "still counting, pending kept"
        );
        assert_eq!(
            ui.up_next
                .as_ref()
                .expect("card kept while counting")
                .remaining_secs,
            4,
            "1s elapsed of 5s (ceiling-rounded)"
        );
        assert!(
            state.player_completed,
            "latch stays set while counting down"
        );
    }

    #[test]
    fn player_shell_state_tick_up_next_cancel_clears_stale_pending_and_card() {
        let now = Instant::now();
        let mut state = player_shell_state_fixture();
        state.player_completed = true;
        state.up_next_pending = Some(super::UpNextPending::new(
            autoplay_series_ref(Some("S01E03")),
            0,
            now,
            5,
        ));
        let mut ui = player_ui_with_up_next_card("S01E03");
        // A newer session superseded the armed generation.
        state.serve_generation = 1;
        assert_eq!(state.tick_up_next(&mut ui, now), None);
        assert!(state.up_next_pending.is_none(), "stale pending dropped");
        assert!(ui.up_next.is_none(), "stale card dropped");
    }

    #[test]
    fn player_shell_state_tick_up_next_fire_returns_media_and_clears() {
        let now = Instant::now();
        let mut state = player_shell_state_fixture();
        state.player_completed = true;
        // Armed for 5s, ticked 10s in: the deadline has passed.
        state.up_next_pending = Some(super::UpNextPending::new(
            autoplay_series_ref(Some("S01E03")),
            0,
            now,
            5,
        ));
        let mut ui = player_ui_with_up_next_card("S01E03");
        let fired = state
            .tick_up_next(&mut ui, now + Duration::from_secs(10))
            .expect("deadline passed, armed play fires");
        assert_eq!(fired, autoplay_series_ref(Some("S01E03")));
        assert!(state.up_next_pending.is_none(), "fired pending taken");
        assert!(ui.up_next.is_none(), "fired card cleared");
        assert!(!state.player_completed, "fire consumes the latch");
    }

    #[test]
    fn player_shell_state_fire_up_next_stale_generation_drops_without_playing() {
        let mut state = player_shell_state_fixture();
        state.player_completed = true;
        // Pending armed for generation 8; fixture session is 0.
        state.up_next_pending = Some(super::UpNextPending::new(
            autoplay_series_ref(Some("S01E03")),
            8,
            Instant::now(),
            5,
        ));
        let mut ui = player_ui_with_up_next_card("S01E03");
        assert_eq!(state.fire_up_next(&mut ui), None);
        assert!(state.up_next_pending.is_none(), "stale pending taken");
        assert!(ui.up_next.is_none(), "stale card cleared");
        assert!(
            state.player_completed,
            "stale fire leaves the completion latch unchanged"
        );
    }

    #[test]
    fn player_shell_state_present_not_embeddable_applies_sequence_and_bumps_generation_once() {
        let now = Instant::now();
        let mut state = player_shell_state_fixture();
        state.serve_generation = 5;
        state.player_polling = true;
        state.player_media = Some(MediaRef::default());
        state.player_completed = true;
        state.up_next_pending = Some(super::UpNextPending::new(MediaRef::default(), 5, now, 10));
        state.player_session_started_at = Some(now);
        state.player_rate = 9.9;
        state.player_subtitle_lang = Some("en".to_string());
        state.player_subtitle_explicit = true;
        // Spot-check fields the sequence must not touch.
        state.player_prefs_apply_stage = 2;
        state.autoplay_consumed_generation = Some(5);
        state.last_esc_seq = 3;

        let media = MediaRef {
            title: "Not Embeddable".to_string(),
            ..MediaRef::default()
        };
        state.present_not_embeddable(&media, 1.25);

        assert_eq!(state.serve_generation, 6, "generation bumps exactly once");
        assert!(!state.player_polling, "polling cleared");
        assert!(state.player_webview.is_none(), "webview cleared");
        let presented = state
            .player_media
            .as_ref()
            .expect("presented media is stored");
        assert_eq!(
            presented.title, "Not Embeddable",
            "presented media title kept"
        );
        assert!(!state.player_completed, "completed cleared");
        assert!(state.up_next_pending.is_none(), "up-next pending cleared");
        assert!(
            state.player_session_started_at.is_none(),
            "session start cleared"
        );
        assert_eq!(state.player_rate, 1.25, "rate param applied");
        assert!(
            state.player_subtitle_lang.is_none(),
            "subtitle lang cleared"
        );
        assert!(!state.player_subtitle_explicit, "subtitle explicit cleared");
        // Untouched spot-checks: only the named sequence changed.
        assert_eq!(state.player_prefs_apply_stage, 2, "prefs stage untouched");
        assert_eq!(
            state.autoplay_consumed_generation,
            Some(5),
            "autoplay marker untouched"
        );
        assert_eq!(state.last_esc_seq, 3, "gesture baseline untouched");
    }

    #[test]
    fn outgoing_facts_record_only_after_a_session_actually_began() {
        // Issue #73: supersede recording additionally requires the
        // session-start stamp the embedded-open tail sets. Without
        // it (first play ever, or right after close_player) even a
        // recordable-looking state must not record — that is what
        // makes the supersede call sites safe to invoke blindly.
        assert!(should_record_outgoing_facts(true, false, true, 120.0));
        assert!(should_record_outgoing_facts(true, true, false, 0.0));
        assert!(!should_record_outgoing_facts(false, true, true, 120.0));
        assert!(!should_record_outgoing_facts(false, false, true, 120.0));
        // And the close predicate still applies on top of the gate.
        assert!(!should_record_outgoing_facts(true, false, true, 0.0));
        assert!(!should_record_outgoing_facts(true, false, false, 120.0));
    }

    #[test]
    fn mini_player_shows_only_for_a_live_session_off_the_player_page() {
        use super::mini_player_should_show;
        use crate::vistora::navigation::Page;
        // Live session (WebView built) on every browsing page: mini on.
        for page in [
            Page::Home,
            Page::Explore,
            Page::Search,
            Page::Watchlist,
            Page::ContinueWatching,
            Page::History,
            Page::Statistics,
            Page::Library,
            Page::Settings,
            Page::Details,
            Page::Collection,
        ] {
            assert!(mini_player_should_show(true, page), "{page:?}");
        }
        // The full Player page owns the surface: never mini there.
        assert!(!mini_player_should_show(true, Page::Player));
        // No live session (preparing, failed-offer, or closed): no mini,
        // whatever the page.
        for page in [Page::Home, Page::Player, Page::Details] {
            assert!(!mini_player_should_show(false, page), "{page:?}");
        }
    }

    #[test]
    fn navigation_away_closes_player_only_without_a_live_session() {
        use super::navigation_away_should_close_player;
        use crate::vistora::navigation::Page;
        // Browsing away with a live WebView keeps the single session
        // alive in the mini-player: never close.
        for target in [Page::Home, Page::Explore, Page::Search, Page::Details] {
            assert!(
                !navigation_away_should_close_player(true, target),
                "{target:?}"
            );
        }
        // No live session: navigating away closes any preparing/served
        // player state exactly as before the mini-player existed.
        for target in [Page::Home, Page::Explore, Page::Search, Page::Details] {
            assert!(
                navigation_away_should_close_player(false, target),
                "{target:?}"
            );
        }
        // Navigating *to* the Player page never closes it.
        assert!(!navigation_away_should_close_player(false, Page::Player));
        assert!(!navigation_away_should_close_player(true, Page::Player));
    }

    fn autoplay_series_ref(episode_label: Option<&str>) -> MediaRef {
        MediaRef {
            id: "tmdb-tv-1".to_string(),
            title: "Dark".to_string(),
            kind_label: "series".to_string(),
            episode_label: episode_label.map(str::to_string),
            play_target: Some("Dark".to_string()),
            ..MediaRef::default()
        }
    }

    #[test]
    fn should_autoplay_requires_setting_transition_verified_next_and_source() {
        // Only the all-true row plays the next episode.
        assert!(should_autoplay_next_episode(true, true, true, true));
        for (setting, transition, verified, source) in [
            (false, true, true, true),
            (true, false, true, true),
            (true, true, false, true),
            (true, true, true, false),
            (false, false, false, false),
        ] {
            assert!(
                !should_autoplay_next_episode(setting, transition, verified, source),
                "setting={setting} transition={transition} verified={verified} source={source}"
            );
        }
    }

    #[test]
    fn autoplay_generation_consumed_only_for_the_same_generation() {
        assert!(!autoplay_generation_consumed(None, 3));
        assert!(autoplay_generation_consumed(Some(3), 3));
        assert!(!autoplay_generation_consumed(Some(3), 4));
    }

    #[test]
    fn up_next_arm_decision_preserves_autoplay_gates() {
        use super::{up_next_arm_action, UpNextDecision};
        // Issue #67: countdown arms only when legacy autoplay would
        // have fired (setting + transition + verified next + source).
        assert_eq!(up_next_arm_action(true, 10), UpNextDecision::Countdown);
        // 0s is the legacy immediate behaviour.
        assert_eq!(up_next_arm_action(true, 0), UpNextDecision::PlayNow);
        assert_eq!(up_next_arm_action(false, 10), UpNextDecision::None);
        assert_eq!(up_next_arm_action(false, 0), UpNextDecision::None);
        // Gate interaction: composing with the legacy four-gate
        // predicate keeps autoplay-off / no-transition / unverified /
        // source-less rows at None for both countdown settings.
        for (setting, transition, verified, source) in [
            (false, true, true, true),
            (true, false, true, true),
            (true, true, false, true),
            (true, true, true, false),
        ] {
            let would = should_autoplay_next_episode(setting, transition, verified, source);
            assert!(
                !would,
                "legacy gate row must not fire: {setting} {transition} {verified} {source}"
            );
            assert_eq!(up_next_arm_action(would, 10), UpNextDecision::None);
            assert_eq!(up_next_arm_action(would, 0), UpNextDecision::None);
        }
    }

    #[test]
    fn up_next_pending_ticks_expires_cancels_and_guards_generation() {
        use super::{up_next_should_play_now, up_next_tick, UpNextPending, UpNextTick};
        let media = autoplay_series_ref(Some("S01E03"));
        let now = Instant::now();
        let pending = UpNextPending::new(media, 7, now, 10);
        assert_eq!(pending.remaining_secs(now), 10);
        assert_eq!(pending.remaining_secs(now + Duration::from_millis(900)), 10);
        assert_eq!(pending.remaining_secs(now + Duration::from_secs(1)), 9);
        assert_eq!(pending.remaining_secs(now + Duration::from_secs(10)), 0);
        // Pending: remaining counts down (ceil to whole seconds).
        assert_eq!(
            up_next_tick(Some(&pending), 7, true, now),
            UpNextTick::Remaining(10)
        );
        assert_eq!(
            up_next_tick(Some(&pending), 7, true, now + Duration::from_secs(1)),
            UpNextTick::Remaining(9)
        );
        // Expiry at/past the deadline fires exactly the armed play.
        assert_eq!(
            up_next_tick(Some(&pending), 7, true, now + Duration::from_secs(10)),
            UpNextTick::Fire
        );
        assert_eq!(
            up_next_tick(Some(&pending), 7, true, now + Duration::from_secs(11)),
            UpNextTick::Fire
        );
        // Stale generation (a newer play/close superseded it) cancels,
        // even past the deadline; a replay (latch cleared) cancels too.
        assert_eq!(
            up_next_tick(Some(&pending), 8, true, now + Duration::from_secs(11)),
            UpNextTick::Cancel
        );
        assert_eq!(
            up_next_tick(Some(&pending), 7, false, now),
            UpNextTick::Cancel
        );
        assert_eq!(up_next_tick(None, 7, true, now), UpNextTick::None);
        // Play-now is generation-guarded the same way.
        assert!(up_next_should_play_now(&pending, 7));
        assert!(!up_next_should_play_now(&pending, 8));
    }

    #[test]
    fn autoplay_episode_coords_need_a_series_episode_label() {
        assert_eq!(
            autoplay_episode_coords(&autoplay_series_ref(Some("S01E02"))),
            Some((1, 2))
        );
        assert_eq!(
            autoplay_episode_coords(&autoplay_series_ref(Some("S02E10"))),
            Some((2, 10))
        );
        // No label / season-only label: no verifiable current episode.
        assert_eq!(autoplay_episode_coords(&autoplay_series_ref(None)), None);
        assert_eq!(
            autoplay_episode_coords(&autoplay_series_ref(Some("S01"))),
            None
        );
        // Movies never autoplay into a next episode.
        let mut movie = autoplay_series_ref(Some("S01E02"));
        movie.kind_label = "movie".to_string();
        assert_eq!(autoplay_episode_coords(&movie), None);
    }

    #[test]
    fn autoplay_episode_media_ref_mirrors_details_next_up_construction() {
        let base = autoplay_series_ref(Some("S01E02"));
        let next = autoplay_episode_media_ref(&base, 2, 1);
        assert_eq!(next.title, "Dark", "clean series title is kept");
        assert_eq!(next.episode_label.as_deref(), Some("S02E01"));
        assert_eq!(next.play_target.as_deref(), Some("Dark s02e01"));
        assert_eq!(next.id, base.id, "same series identity as details rows");
    }

    #[test]
    fn same_play_request_distinguishes_autoplay_next_from_reclick() {
        let current = autoplay_series_ref(Some("S01E02"));
        // True re-click: identical id, label and target.
        assert!(is_same_play_request(&current, &current));
        // Autoplay-next shares the series id but carries the next
        // episode's label/target: a new play, not a re-click.
        let next = autoplay_episode_media_ref(&current, 1, 3);
        assert!(!is_same_play_request(&current, &next));
    }

    #[test]
    fn resolve_collection_members_prefers_pools_then_watchlist_then_snapshot() {
        use std::collections::HashMap;

        use crate::vistora::services::collections_service::{Collection, CollectionMember};
        let member = |id: &str, title: &str| CollectionMember {
            id: id.to_string(),
            title: title.to_string(),
            kind_label: "movie".to_string(),
            year: None,
            play_target: Some(title.to_string()),
        };
        let collection = Collection {
            id: "c1".to_string(),
            name: "List".to_string(),
            members: vec![
                member("pool", "Stale Snapshot Name"),
                member("pool-bad", "Clean Snapshot Name"),
                member("wl", "Old Snapshot Name"),
                member("snap", "Snapshot Title"),
                member("bad", "Hot.Porn.Stars.XXX.2023"),
            ],
            created_at: None,
        };
        let pool_media = MediaRef {
            id: "pool".to_string(),
            title: "Pool Title".to_string(),
            kind_label: "movie".to_string(),
            play_target: Some("Pool Title".to_string()),
            poster_path: Some(std::path::PathBuf::from("/posters/pool.jpg")),
            ..MediaRef::default()
        };
        // The pool row for this id is itself blocked: the clean-looking
        // snapshot must NOT leak through as a fallback.
        let pool_bad = MediaRef {
            id: "pool-bad".to_string(),
            title: "Hot.Porn.Stars.XXX.2023".to_string(),
            kind_label: "movie".to_string(),
            play_target: Some("Hot.Porn.Stars.XXX.2023".to_string()),
            ..MediaRef::default()
        };
        let mut pool_index: HashMap<&str, &MediaRef> = HashMap::new();
        pool_index.insert("pool", &pool_media);
        pool_index.insert("pool-bad", &pool_bad);
        let watchlist = vec![WatchlistItem {
            id: "wl".to_string(),
            title: "Watchlist Title".to_string(),
            kind_label: "movie".to_string(),
            year: Some(2011),
            play_target: Some("Watchlist Title".to_string()),
            added_at: 0,
        }];

        let resolved = resolve_collection_members(&collection, &pool_index, &watchlist, false);
        let titles: Vec<&str> = resolved.iter().map(|m| m.title.as_str()).collect();
        assert_eq!(titles, ["Pool Title", "Watchlist Title", "Snapshot Title"]);
        // Pool artwork wins; snapshot/watchlist fallbacks carry none.
        assert_eq!(
            resolved[0].poster_path,
            Some(std::path::PathBuf::from("/posters/pool.jpg"))
        );
        assert_eq!(resolved[1].source_label, "Watchlist");
        assert_eq!(resolved[1].poster_path, None);
        assert_eq!(resolved[2].source_label, "Collection");
        assert_eq!(resolved[2].poster_path, None);

        // The admin override shows the blocked snapshot member too
        // (and still never the blocked pool row's clean snapshot).
        let resolved = resolve_collection_members(&collection, &pool_index, &watchlist, true);
        let titles: Vec<&str> = resolved.iter().map(|m| m.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Pool Title",
                "Hot.Porn.Stars.XXX.2023",
                "Watchlist Title",
                "Snapshot Title",
                "Hot.Porn.Stars.XXX.2023"
            ]
        );
    }

    #[test]
    fn collection_summaries_use_first_visible_member_artwork_and_count() {
        use std::collections::HashMap;

        use crate::vistora::services::collections_service::{Collection, CollectionMember};
        let member = |id: &str, title: &str| CollectionMember {
            id: id.to_string(),
            title: title.to_string(),
            kind_label: "movie".to_string(),
            year: None,
            play_target: Some(title.to_string()),
        };
        let pool_media = MediaRef {
            id: "pool".to_string(),
            title: "Pool Title".to_string(),
            kind_label: "movie".to_string(),
            play_target: Some("Pool Title".to_string()),
            poster_path: Some(std::path::PathBuf::from("/posters/pool.jpg")),
            ..MediaRef::default()
        };
        let mut pool_index: HashMap<&str, &MediaRef> = HashMap::new();
        pool_index.insert("pool", &pool_media);

        // First member has no artwork: the card shows none (later
        // members' art is never borrowed as "first member artwork").
        let snapshot_first = Collection {
            id: "c1".to_string(),
            name: "Snapshot First".to_string(),
            members: vec![
                member("snap", "Snapshot Title"),
                member("pool", "Pool Title"),
            ],
            created_at: None,
        };
        // A blocked first member is skipped: the pool member becomes
        // the first visible one and supplies the artwork.
        let blocked_first = Collection {
            id: "c2".to_string(),
            name: "Blocked First".to_string(),
            members: vec![
                member("bad", "Hot.Porn.Stars.XXX.2023"),
                member("pool", "Pool Title"),
            ],
            created_at: None,
        };
        let empty = Collection {
            id: "c3".to_string(),
            name: "Empty".to_string(),
            members: Vec::new(),
            created_at: None,
        };

        let summaries = collection_summaries(
            &[snapshot_first, blocked_first, empty],
            &pool_index,
            &[],
            false,
        );
        assert_eq!(summaries.len(), 3);
        assert_eq!(summaries[0].poster_path, None);
        assert_eq!(summaries[0].member_count, 2);
        assert_eq!(
            summaries[1].poster_path,
            Some(std::path::PathBuf::from("/posters/pool.jpg"))
        );
        assert_eq!(summaries[1].member_count, 1, "blocked member not counted");
        assert_eq!(summaries[2].poster_path, None);
        assert_eq!(summaries[2].member_count, 0);
    }

    #[test]
    fn stall_flags_only_at_threshold() {
        assert!(!stall_should_flag(0));
        assert!(!stall_should_flag(STALL_POLL_THRESHOLD - 1));
        assert!(stall_should_flag(STALL_POLL_THRESHOLD));
        assert!(stall_should_flag(STALL_POLL_THRESHOLD + 5));
    }

    #[test]
    fn snapshot_emptiness() {
        // Nothing received yet (and bridge-not-ready missing fields).
        assert!(snapshot_is_empty(None, None, None, None));
        assert!(snapshot_is_empty(
            Some(0.0),
            Some(0.0),
            Some(true),
            Some(0.0)
        ));
        // Any sign of media makes it non-empty.
        assert!(!snapshot_is_empty(
            Some(0.0),
            Some(42.0),
            Some(true),
            Some(0.0)
        ));
        assert!(!snapshot_is_empty(
            Some(0.0),
            Some(0.0),
            Some(true),
            Some(3.0)
        ));
        assert!(!snapshot_is_empty(
            Some(0.0),
            Some(0.0),
            Some(false),
            Some(0.0)
        ));
        assert!(!snapshot_is_empty(
            Some(1.5),
            Some(0.0),
            Some(true),
            Some(0.0)
        ));
    }

    #[test]
    fn media_error_codes_surface() {
        // HTMLMediaElement codes: 1 aborted, 2 network, 3 decode,
        // 4 src-not-supported.
        assert_eq!(error_surface_for(0, ""), ErrorSurface::None);
        for code in [3, 4] {
            assert!(
                matches!(
                    error_surface_for(code, ""),
                    ErrorSurface::Unsupported { .. }
                ),
                "code {code} should latch unsupported"
            );
        }
        for code in [1, 2, 99] {
            assert!(
                matches!(error_surface_for(code, ""), ErrorSurface::Temporary { .. }),
                "code {code} should be temporary, never unsupported"
            );
        }
        // Unsupported note names the browser's message when present.
        match error_surface_for(4, "MEDIA_ERR_SRC_NOT_SUPPORTED") {
            ErrorSurface::Unsupported { note, reason } => {
                assert!(note.contains("MEDIA_ERR_SRC_NOT_SUPPORTED"), "{note}");
                assert!(note.contains("can't play this file"), "{note}");
                assert!(
                    reason.contains("can't be played by the integrated player"),
                    "{reason}"
                );
            }
            other => panic!("expected Unsupported, got {other:?}"),
        }
        match error_surface_for(4, "  ") {
            ErrorSurface::Unsupported { note, .. } => {
                assert_eq!(note, "The integrated player can't play this file.");
            }
            other => panic!("expected Unsupported, got {other:?}"),
        }
    }

    #[test]
    fn probed_direct_disposition_maps_probe_to_external_reason_or_play() {
        fn probe(video: Option<&str>, audio: &[&str]) -> CodecProbe {
            CodecProbe {
                video: video.map(str::to_string),
                audio: audio.iter().map(|codec| (*codec).to_string()).collect(),
            }
        }
        let target = "/films/movie.mp4";
        // Eligible codecs: keep integrated playback (no verdict to show).
        assert_eq!(
            probed_direct_external_reason(target, Some(&probe(Some("h264"), &["aac"]))),
            None
        );
        // One supported audio stream is enough (mirrors the sync path).
        assert_eq!(
            probed_direct_external_reason(target, Some(&probe(Some("h264"), &["dts", "aac"]))),
            None
        );
        // Audio-only probes have no picture to lose.
        assert_eq!(
            probed_direct_external_reason(target, Some(&probe(None, &["mp3"]))),
            None
        );
        // Ineligible video/audio: the precise assess reason, unchanged.
        assert_eq!(
            probed_direct_external_reason(target, Some(&probe(Some("hevc"), &["aac"]))),
            Some(FallbackReason::UnsupportedVideoCodec("hevc".to_string()))
        );
        assert_eq!(
            probed_direct_external_reason(target, Some(&probe(Some("h264"), &["dts"]))),
            Some(FallbackReason::UnsupportedAudioCodec("dts".to_string()))
        );
        // Video problems take precedence over audio problems.
        assert_eq!(
            probed_direct_external_reason(target, Some(&probe(Some("hevc"), &["dts"]))),
            Some(FallbackReason::UnsupportedVideoCodec("hevc".to_string()))
        );
    }

    #[test]
    fn probed_direct_disposition_treats_probe_failure_as_play() {
        // No ffprobe available (the probe `Err`ed): the former sync
        // path fell through to integrated playback, and the async
        // reconciliation must do the same (runtime detection backstops).
        assert_eq!(
            probed_direct_external_reason("/films/movie.mp4", None),
            None
        );
    }

    #[test]
    fn snapshot_parses_audio_fields_defensively() {
        let snap = parse_player_snapshot(&serde_json::json!({
            "ac": 2, "aa": 1, "rate": 1.5,
        }));
        assert_eq!(snap.audio_count, Some(2));
        assert_eq!(snap.audio_active, Some(1));
        // -1 sentinels: unknown count, no active track.
        let unknown = parse_player_snapshot(&serde_json::json!({ "ac": -1, "aa": -1 }));
        assert_eq!(unknown.audio_count, Some(-1));
        assert_eq!(unknown.audio_active, None);
        // Missing fields -> None (preserve UI), never a reset.
        let missing = parse_player_snapshot(&serde_json::json!({}));
        assert_eq!(missing.audio_count, None);
        assert_eq!(missing.audio_active, None);
        // Wrong-typed / absurd values -> None.
        let garbage = parse_player_snapshot(&serde_json::json!({
            "ac": "many", "aa": -7,
        }));
        assert_eq!(garbage.audio_count, None);
        assert_eq!(garbage.audio_active, None);
    }

    #[test]
    fn reconcile_applies_audio_and_rate_to_ui_state() {
        let mut state = PlayerUiState::new("Dark");
        let mut completed = false;
        let mut rate = 1.0f32;
        let snap = parse_player_snapshot(&serde_json::json!({
            "ac": 3, "aa": 2, "rate": 1.25,
        }));
        reconcile_player_snapshot_fields(&mut state, &snap, &mut completed, &mut rate, true);
        assert_eq!(state.audio_track_count, 3);
        assert_eq!(state.audio_active, Some(2));
        assert_eq!(state.speed, 1.25);
        assert_eq!(rate, 1.25);
        // Missing audio fields preserve the current UI values.
        let missing = parse_player_snapshot(&serde_json::json!({}));
        reconcile_player_snapshot_fields(&mut state, &missing, &mut completed, &mut rate, true);
        assert_eq!(state.audio_track_count, 3);
        assert_eq!(state.audio_active, Some(2));
        // Unknown count (-1) hides the audio button via count.
        let unknown = parse_player_snapshot(&serde_json::json!({ "ac": -1, "aa": -1 }));
        reconcile_player_snapshot_fields(&mut state, &unknown, &mut completed, &mut rate, true);
        assert_eq!(state.audio_track_count, -1);
    }

    #[test]
    fn seeded_player_prefs_come_from_settings_sanitized() {
        use crate::vistora::services::settings_service::UserSettings;
        let settings = UserSettings {
            playback_speed: 1.5,
            player_volume: 0.4,
            player_muted: true,
            audio_track: Some(2),
            subtitle_size: 150,
            subtitle_delay_secs: -1.5,
            ..UserSettings::default()
        };
        assert_eq!(
            seeded_player_prefs(&settings),
            (0.4, true, 1.5, Some(2), 150, -1.5)
        );
        let garbage = UserSettings {
            playback_speed: 99.0,
            player_volume: f32::NAN,
            player_muted: false,
            audio_track: Some(9999),
            subtitle_size: 0,
            subtitle_delay_secs: f64::NAN,
            ..UserSettings::default()
        };
        // Huge audio index is retained as a preference (seeded_audio_track
        // decides applicability); size/delay sanitize.
        assert_eq!(
            seeded_player_prefs(&garbage),
            (1.0, false, 4.0, Some(9999), 50, 0.0)
        );
        let fresh = UserSettings::default();
        assert_eq!(
            seeded_player_prefs(&fresh),
            (1.0, false, 1.0, None, 100, 0.0)
        );
    }

    #[test]
    fn seeded_audio_track_applies_only_when_reported_track_exists() {
        // Issue #55: None = auto/first; never invent a track.
        assert_eq!(seeded_audio_track(Some(1), 3), Some(1));
        assert_eq!(seeded_audio_track(Some(0), 1), Some(0));
        assert_eq!(seeded_audio_track(Some(5), 3), None);
        assert_eq!(seeded_audio_track(None, 3), None);
        // Unknown count (-1, WebKitGTK without audioTracks) or zero:
        // the stored preference simply does not apply (hidden button).
        assert_eq!(seeded_audio_track(Some(0), -1), None);
        assert_eq!(seeded_audio_track(Some(0), 0), None);
        assert_eq!(seeded_audio_track(Some(0), -2), None);
    }

    #[test]
    fn player_change_store_helpers_sanitize_into_settings() {
        use crate::vistora::services::settings_service::UserSettings;
        let mut settings = UserSettings::default();
        store_audio_track_pref(&mut settings, 4);
        assert_eq!(settings.audio_track, Some(4));
        store_subtitle_size_pref(&mut settings, 0);
        assert_eq!(settings.subtitle_size, 50);
        store_subtitle_size_pref(&mut settings, 999);
        assert_eq!(settings.subtitle_size, 300);
        store_subtitle_delay_pref(&mut settings, 0.26);
        assert_eq!(settings.subtitle_delay_secs, 0.5);
        store_subtitle_delay_pref(&mut settings, f64::INFINITY);
        assert_eq!(settings.subtitle_delay_secs, 0.0);
        store_subtitle_delay_pref(&mut settings, -99.0);
        assert_eq!(settings.subtitle_delay_secs, -10.0);
    }

    #[test]
    fn autoplay_toggle_flips_the_field_the_gate_reads() {
        use crate::vistora::services::settings_service::UserSettings;
        let mut settings = UserSettings::default();
        assert!(!settings.autoplay_next_episode);
        assert!(!should_autoplay_next_episode(
            settings.autoplay_next_episode,
            true,
            true,
            true
        ));
        toggle_autoplay_next_episode(&mut settings);
        assert!(settings.autoplay_next_episode);
        assert!(should_autoplay_next_episode(
            settings.autoplay_next_episode,
            true,
            true,
            true
        ));
        toggle_autoplay_next_episode(&mut settings);
        assert!(!settings.autoplay_next_episode);
        assert!(!should_autoplay_next_episode(
            settings.autoplay_next_episode,
            true,
            true,
            true
        ));
    }

    #[test]
    fn episode_nav_flags_from_loaded_list_only() {
        use crate::vistora::services::episode_service::{
            EpisodeView, SeasonEpisodes, SeriesEpisodes,
        };
        let view = |season: u32, episode: u32| EpisodeView {
            season,
            episode,
            title: None,
            watched: false,
            image: None,
            runtime: None,
        };
        let series = SeriesEpisodes {
            show_name: "Dark".to_string(),
            show_id: 1,
            poster_url: None,
            seasons: vec![
                SeasonEpisodes {
                    season: 1,
                    episodes: vec![view(1, 1), view(1, 2)],
                },
                SeasonEpisodes {
                    season: 2,
                    episodes: vec![view(2, 1)],
                },
            ],
        };
        assert_eq!(episode_nav_flags_from_list(&series, 1, 1), (true, false));
        assert_eq!(episode_nav_flags_from_list(&series, 1, 2), (true, true));
        assert_eq!(episode_nav_flags_from_list(&series, 2, 1), (false, true));
        let empty = SeriesEpisodes {
            seasons: vec![],
            ..series.clone()
        };
        assert_eq!(episode_nav_flags_from_list(&empty, 1, 1), (false, false));
    }

    #[test]
    fn overlapping_library_loads_keep_only_the_fresh_generation() {
        // Two overlapping loads: the first captures generation 1, the
        // second bumps to 2 before the first finishes. The stale
        // completion must not overwrite the fresher load's state.
        let first_load = 1_u64;
        let second_load = 2_u64;
        assert!(!library_generation_is_current(first_load, second_load));
        assert!(library_generation_is_current(second_load, second_load));
        assert!(library_generation_is_current(0, 0));
        assert!(!library_generation_is_current(0, u64::MAX));
    }

    #[test]
    fn mark_unavailable_by_id_only_marks_the_matching_ref() {
        // Issue #60: a failed play-time recheck flips only the ref
        // whose file vanished; neighbours stay available.
        let mut items = vec![
            MediaRef {
                id: "/lib/Gone (2021).mkv".to_string(),
                ..MediaRef::default()
            },
            MediaRef {
                id: "/lib/Present (2020).mkv".to_string(),
                ..MediaRef::default()
            },
        ];
        mark_unavailable_by_id(&mut items, "/lib/Gone (2021).mkv");
        assert!(!items[0].available);
        assert!(items[1].available);
        mark_unavailable_by_id(&mut items, "/no/such/id.mkv");
        assert!(items[1].available, "unknown id marks nothing");
    }

    #[test]
    fn serve_generation_current_only_when_unchanged() {
        assert!(serve_generation_is_current(0, 0));
        assert!(serve_generation_is_current(7, 7));
        assert!(serve_generation_is_current(u64::MAX, u64::MAX));
        // Any newer session (bumped once or more) makes it stale, in
        // either comparison direction.
        assert!(!serve_generation_is_current(7, 8));
        assert!(!serve_generation_is_current(8, 7));
        assert!(!serve_generation_is_current(0, u64::MAX));
    }

    fn watchlist_enrichment_item(id: &str, title: &str) -> WatchlistItem {
        WatchlistItem {
            id: id.to_string(),
            title: title.to_string(),
            kind_label: "movie".to_string(),
            year: Some(2000),
            play_target: Some(format!("play:{id}")),
            added_at: 7,
        }
    }

    fn watchlist_enrichment_history(
        title: &str,
        position_secs: Option<u64>,
        duration_secs: Option<u64>,
    ) -> HistoryItem {
        HistoryItem {
            title: title.to_string(),
            kind_label: "movie".to_string(),
            episode_label: None,
            position_secs,
            played_at: 100,
            tmdb_id: None,
            genres: Vec::new(),
            duration_secs,
            completed: None,
            watched_secs: 0,
            play_count: 0,
        }
    }

    #[test]
    fn watchlist_enriched_items_prefers_id_then_normalized_title_first_pool_wins() {
        // Id match beats title match: the item's id hits the second
        // pool ref, its title hits the first; the id ref's markers win.
        let title_match = MediaRef {
            id: "title-match".to_string(),
            title: "Shared Title".to_string(),
            overview: "title overview".to_string(),
            rating: Some(1.0),
            poster_path: Some(std::path::PathBuf::from("/posters/title.jpg")),
            ..MediaRef::default()
        };
        let id_match = MediaRef {
            id: "id-match".to_string(),
            title: "Other Title".to_string(),
            overview: "id overview".to_string(),
            rating: Some(9.0),
            poster_path: Some(std::path::PathBuf::from("/posters/id.jpg")),
            ..MediaRef::default()
        };
        let pool = [title_match, id_match];
        let pool_refs: Vec<&MediaRef> = pool.iter().collect();
        let enriched = watchlist_enriched_items(
            &[watchlist_enrichment_item("id-match", "Shared Title")],
            &pool_refs,
            &[],
        );
        assert_eq!(enriched[0].overview, "id overview", "id match wins");
        assert_eq!(enriched[0].rating, Some(9.0), "id match wins");
        assert_eq!(
            enriched[0].poster_path,
            Some(std::path::PathBuf::from("/posters/id.jpg")),
            "id match wins"
        );
        // Identity still comes from the watchlist item.
        assert_eq!(enriched[0].id, "id-match");
        assert_eq!(enriched[0].title, "Shared Title");
        assert_eq!(enriched[0].play_target, Some("play:id-match".to_string()));
        assert_eq!(enriched[0].source_label, "");

        // First pool ref wins on duplicate id and on duplicate title.
        let first = MediaRef {
            id: "dup".to_string(),
            title: "Dup Title".to_string(),
            overview: "first overview".to_string(),
            ..MediaRef::default()
        };
        let second = MediaRef {
            id: "dup".to_string(),
            title: "dup title".to_string(),
            overview: "second overview".to_string(),
            ..MediaRef::default()
        };
        let pool = [first, second];
        let pool_refs: Vec<&MediaRef> = pool.iter().collect();
        let enriched = watchlist_enriched_items(
            &[watchlist_enrichment_item("dup", "Unrelated")],
            &pool_refs,
            &[],
        );
        assert_eq!(enriched[0].overview, "first overview", "first id wins");
        let enriched = watchlist_enriched_items(
            &[watchlist_enrichment_item("unmatched", "Dup Title")],
            &pool_refs,
            &[],
        );
        assert_eq!(enriched[0].overview, "first overview", "first title wins");

        // Title fallback is normalized: "Dark 2024" == "dark (2024)".
        let dark = MediaRef {
            id: "dark".to_string(),
            title: "dark (2024)".to_string(),
            overview: "dark overview".to_string(),
            rating: Some(8.5),
            ..MediaRef::default()
        };
        let pool = [dark];
        let pool_refs: Vec<&MediaRef> = pool.iter().collect();
        let enriched = watchlist_enriched_items(
            &[watchlist_enrichment_item("unmatched", "Dark 2024")],
            &pool_refs,
            &[],
        );
        assert_eq!(
            enriched[0].overview, "dark overview",
            "normalized title matches"
        );
        assert_eq!(enriched[0].rating, Some(8.5));
        assert_eq!(enriched[0].title, "Dark 2024", "watchlist title overwrites");
        assert_eq!(enriched[0].id, "unmatched", "watchlist id overwrites");
    }

    #[test]
    fn watchlist_enriched_items_fallback_and_first_positioned_history_wins() {
        // No pool match: title fallback carries the watchlist identity.
        let pool = [MediaRef {
            id: "other".to_string(),
            title: "Other".to_string(),
            overview: "other overview".to_string(),
            ..MediaRef::default()
        }];
        let pool_refs: Vec<&MediaRef> = pool.iter().collect();
        let enriched = watchlist_enriched_items(
            &[watchlist_enrichment_item("orphan", "Orphan Title")],
            &pool_refs,
            &[],
        );
        assert_eq!(enriched[0].id, "orphan");
        assert_eq!(enriched[0].title, "Orphan Title");
        assert_eq!(enriched[0].kind_label, "movie");
        assert_eq!(enriched[0].year, Some(2000));
        assert_eq!(enriched[0].play_target, Some("play:orphan".to_string()));
        assert_eq!(enriched[0].source_label, "");
        assert_eq!(enriched[0].overview, "");
        assert_eq!(enriched[0].rating, None);
        assert_eq!(enriched[0].poster_path, None);
        assert_eq!(enriched[0].resume_position_secs, None);
        assert_eq!(enriched[0].progress, None);

        // A position-less row does not shadow the first positioned row,
        // and a later positioned row does not replace it.
        let history = vec![
            watchlist_enrichment_history("Dark 2024", None, Some(100)),
            watchlist_enrichment_history("dark (2024)", Some(25), Some(100)),
            watchlist_enrichment_history("Dark 2024", Some(99), Some(100)),
        ];
        let enriched = watchlist_enriched_items(
            &[watchlist_enrichment_item("unmatched", "Dark 2024")],
            &[],
            &history,
        );
        assert_eq!(enriched[0].resume_position_secs, Some(25));
        assert_eq!(enriched[0].progress, Some(0.25));

        // No positioned row: no resume segment is fabricated.
        let history = vec![watchlist_enrichment_history("Dark 2024", None, Some(100))];
        let enriched = watchlist_enriched_items(
            &[watchlist_enrichment_item("unmatched", "Dark 2024")],
            &[],
            &history,
        );
        assert_eq!(enriched[0].resume_position_secs, None);
        assert_eq!(enriched[0].progress, None);
    }
}
