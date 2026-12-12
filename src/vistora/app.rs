//! Application shell: owns navigation, the search field, and the page
//! state machines. Business logic lives in `services/`; this view only
//! dispatches typed requests and renders the resulting state.

use std::rc::Rc;
use std::sync::mpsc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::TitleBar;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    div, App, AppContext as _, Context, Entity, FocusHandle, IntoElement, ParentElement as _,
    Render, Styled as _, Subscription, Task, Window,
};
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};

use super::components;
use super::navigation::{FocusSearch, Page, Quit, ToggleSidebar};
use super::pages;
use super::pages::history::LoadState;
use super::pages::search::SearchState;
use super::services::catalog_service::CatalogFilters;
use super::services::diagnostics_service::{self, Diagnostics};
use super::services::episode_service::{self, SeriesEpisodes};
use super::services::history_service::{self, HistoryItem};
use super::services::library_service::{self, TargetKind};
use super::services::playback_service::{PlayRequest, PlaybackEvent};
use super::services::settings_service::{self, UserSettings};
use super::services::watchlist_service::WatchlistItem;
use super::services::{
    artwork_service, metadata_service, playback_service, search_service, watchlist_service,
    MediaRef,
};

/// Poster-grid column count for the current window width: cards are
/// `w_48` (12rem) plus gaps, and the sidebar consumes part of the width,
/// so budget 260px per column against the full viewport (2..=8).
fn grid_columns(window: &Window) -> usize {
    let available = window.viewport_size().width;
    let mut columns: usize = 2;
    let mut threshold = gpui_kit::px(260.);
    while columns < 8 && threshold < available {
        columns += 1;
        threshold += gpui_kit::px(260.);
    }
    columns
}

/// Strip release-name noise ("Batman.1989.<quality...>") down to a title
/// TMDB can match: cut at the first year or quality/codec token.
fn clean_title_for_lookup(title: &str) -> String {
    const STOP_TOKENS: &[&str] = &[
        "480p", "720p", "1080p", "2160p", "bluray", "brrip", "webrip", "hdrip", "bdrip", "x264",
        "x265", "hevc", "av1", "hdr", "dts", "aac", "proper", "repack", "amzn", "nf",
    ];
    let cleaned: String = title
        .chars()
        .map(|c| if c == '.' || c == '_' { ' ' } else { c })
        .collect();
    let mut kept: Vec<&str> = Vec::new();
    for token in cleaned.split_whitespace() {
        let lower = token.to_ascii_lowercase();
        let bare = lower.trim_matches(|c: char| !c.is_alphanumeric());
        let is_year = bare.len() == 4 && bare.bytes().all(|b| b.is_ascii_digit());
        if is_year || STOP_TOKENS.contains(&lower.as_str()) {
            break;
        }
        kept.push(token);
    }
    let joined = kept.join(" ");
    if joined.is_empty() {
        title.trim().to_string()
    } else {
        joined
    }
}

/// Best-effort remote poster enrichment for hits without artwork.
/// Chain: TMDB (year-matched, when a key is configured) -> TVMaze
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

/// One remote poster lookup: TMDB -> TVMaze (series) -> Wikipedia.
/// Returns `(poster_url, rating)` (rating 0.0 when the source has none).
fn lookup_remote_poster(query: &str, year: Option<i64>, kind: &str) -> Option<(String, f64)> {
    if metadata_service::has_api_key() {
        let results = metadata_service::search(query, kind);
        if let Some(title) = results
            .iter()
            .find(|title| title.poster_url.is_some() && title.year == year)
            .or_else(|| results.iter().find(|title| title.poster_url.is_some()))
        {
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

/// Retained tasks (search/load/playback). Dropping a `Task` cancels it, so
/// they live here for the view's lifetime.
pub struct VistoraView {
    page: Page,
    collapsed: bool,
    focus: FocusHandle,
    search: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
    tasks: Vec<Task<()>>,

    history: Vec<HistoryItem>,
    history_state: LoadState,
    library: Vec<MediaRef>,
    library_dirs: Vec<String>,
    library_state: LoadState,

    search_state: SearchState,
    search_results: Vec<MediaRef>,
    search_revision: u64,

    selected: Option<MediaRef>,
    local_copy: Option<String>,
    episodes_state: EpisodesState,
    diagnostics: Option<Diagnostics>,
    trending_movies: Vec<MediaRef>,
    trending_tv: Vec<MediaRef>,
    popular_movies: Vec<MediaRef>,
    popular_tv: Vec<MediaRef>,
    catalog_filters: CatalogFilters,
    search_filters: CatalogFilters,
    settings: UserSettings,
    settings_player: Entity<InputState>,
    settings_subtitle: Entity<InputState>,
    settings_library: Entity<InputState>,
    settings_ytdlp: Entity<InputState>,
    settings_tmdb: Entity<InputState>,
    settings_vpn: Entity<InputState>,
    watchlist: Vec<WatchlistItem>,
    status: Option<String>,
}

impl VistoraView {
    /// Build the shell and kick off the initial background loads.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search titles, paste a URL or magnet, or name a local file…")
        });
        let focus = cx.focus_handle().tab_stop(true);
        let subscription = cx.subscribe_in(&search, window, |this, state, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                let query = state.read(cx).value().to_string();
                this.submit_search(&query, window, cx);
            }
        });

        let settings = settings_service::load();
        let settings_player =
            cx.new(|cx| InputState::new(window, cx).default_value(settings.player.clone()));
        let settings_subtitle = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(settings.subtitle_lang.clone().unwrap_or_default())
        });
        let settings_library = cx
            .new(|cx| InputState::new(window, cx).default_value(settings.library_dirs.join("; ")));
        let settings_ytdlp = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(settings.ytdlp_bin.clone().unwrap_or_default())
        });
        let settings_tmdb = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .default_value(settings.tmdb_api_key.clone().unwrap_or_default())
        });
        let settings_vpn = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(settings.vpn_iface.clone().unwrap_or_default())
        });

        let mut view = Self {
            page: Page::Home,
            collapsed: false,
            focus,
            search,
            _subscriptions: vec![subscription],
            tasks: Vec::new(),
            history: Vec::new(),
            history_state: LoadState::Loading,
            library: Vec::new(),
            library_dirs: Vec::new(),
            library_state: LoadState::Loading,
            search_state: SearchState::Idle,
            search_results: Vec::new(),
            search_revision: 0,
            selected: None,
            local_copy: None,
            episodes_state: EpisodesState::Idle,
            diagnostics: None,
            trending_movies: Vec::new(),
            trending_tv: Vec::new(),
            popular_movies: Vec::new(),
            popular_tv: Vec::new(),
            catalog_filters: CatalogFilters::default(),
            search_filters: CatalogFilters::default(),
            settings,
            settings_player,
            settings_subtitle,
            settings_library,
            settings_ytdlp,
            settings_tmdb,
            settings_vpn,
            watchlist: watchlist_service::list(),
            status: None,
        };
        view.load_history(cx);
        view.load_library(cx);
        view.load_diagnostics(cx);
        view.load_trending(cx);
        view
    }

    fn load_trending(&mut self, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |this, cx| {
            let (movies, tv, popular_movies, popular_tv) = cx
                .background_spawn(async move {
                    if !metadata_service::has_api_key() {
                        return (Vec::new(), Vec::new(), Vec::new(), Vec::new());
                    }
                    let convert = |titles: Vec<metadata_service::TmdbTitle>| {
                        titles
                            .into_iter()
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
                view.trending_movies = movies;
                view.trending_tv = tv;
                view.popular_movies = popular_movies;
                view.popular_tv = popular_tv;
                cx.notify();
            });
        });
        self.tasks.push(task);
    }

    fn load_diagnostics(&mut self, cx: &mut Context<Self>) {
        let player = self.settings.player.clone();
        let ytdlp_bin = self.settings.ytdlp_bin.clone().unwrap_or_default();
        let library_dirs = self.settings.library_dirs.clone();
        let vpn_iface = self.settings.vpn_iface.clone();
        let task = cx.spawn(async move |this, cx| {
            let diag = cx
                .background_spawn(async move {
                    diagnostics_service::collect_with(
                        &player,
                        &ytdlp_bin,
                        &library_dirs,
                        vpn_iface.as_deref(),
                    )
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.diagnostics = Some(diag);
                cx.notify();
            });
        });
        self.tasks.push(task);
    }

    fn load_history(&mut self, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |this, cx| {
            let items = cx
                .background_spawn(async move { history_service::list_recent() })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.history = items;
                view.history_state = LoadState::Ready;
                cx.notify();
            });
        });
        self.tasks.push(task);
    }

    fn load_library(&mut self, cx: &mut Context<Self>) {
        let settings_dirs = self.settings.library_dirs.clone();
        let task = cx.spawn(async move |this, cx| {
            let (dirs, items) = cx
                .background_spawn(async move {
                    let dirs: Vec<String> = library_service::directories_with(&settings_dirs)
                        .iter()
                        .map(|path| path.display().to_string())
                        .collect();
                    let mut items = library_service::list_local_with(&settings_dirs);
                    enrich_posters(&mut items, 16);
                    (dirs, items)
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.library_dirs = dirs;
                view.library = items;
                view.library_state = LoadState::Ready;
                cx.notify();
            });
        });
        self.tasks.push(task);
    }

    fn submit_search(&mut self, raw: &str, _window: &mut Window, cx: &mut Context<Self>) {
        let query = raw.trim().to_string();
        if query.is_empty() {
            return;
        }
        self.search_revision = self.search_revision.saturating_add(1);
        let revision = self.search_revision;

        // Direct targets never touch the catalog engines (mirrors run.rs).
        match library_service::classify(&query) {
            TargetKind::Title => {}
            kind => {
                let (label, item_kind) = match kind {
                    TargetKind::Magnet => ("Stream", "magnet"),
                    TargetKind::LocalFile => ("Local Library", "file"),
                    TargetKind::DirectMedia => ("Stream", "direct media"),
                    TargetKind::WebPage => ("Stream", "web page"),
                    TargetKind::Title => unreachable!(),
                };
                self.search_results = vec![MediaRef {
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
                }];
                self.search_state = SearchState::Ready {
                    query,
                    kind: "Direct target".to_string(),
                };
                self.page = Page::Search;
                cx.notify();
                return;
            }
        }

        self.search_state = SearchState::Loading {
            query: query.clone(),
        };
        self.search_results.clear();
        self.page = Page::Search;
        cx.notify();

        let quality_cap = self.settings.quality_cap;
        let settings_dirs = self.settings.library_dirs.clone();
        let task = cx.spawn(async move |this, cx| {
            let query_for_search = query.clone();
            let result = cx
                .background_spawn(async move {
                    // Local copies first, exactly like the CLI.
                    let local = library_service::find_local_with(&settings_dirs, &query_for_search);
                    match search_service::search_catalog(&query_for_search, quality_cap) {
                        Ok(mut hits) => {
                            if let Some(local) = local {
                                hits.insert(0, local);
                            }
                            if metadata_service::has_api_key() {
                                for kind in ["movie", "tv"] {
                                    for title in metadata_service::search(&query_for_search, kind) {
                                        let poster = title
                                            .poster_url
                                            .as_deref()
                                            .and_then(artwork_service::fetch);
                                        hits.push(MediaRef::from_tmdb(&title, poster, None));
                                    }
                                }
                            }
                            enrich_posters(&mut hits, 24);
                            Ok(hits)
                        }
                        Err(message) => Err(message),
                    }
                })
                .await;
            let kind = "Title search · Local Library first, then catalog".to_string();
            let _ = this.update(cx, |view, cx| {
                if view.search_revision != revision {
                    return; // stale search; a newer one owns the page
                }
                match result {
                    Ok(hits) => {
                        view.search_results = hits;
                        view.search_state = SearchState::Ready { query, kind };
                    }
                    Err(message) => {
                        view.search_state = SearchState::Failed { query, message };
                    }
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
                if let (Some(enriched), Some(selected)) = (enriched, view.selected.as_mut()) {
                    if selected.id == selected_id {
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
                        cx.notify();
                    }
                }
            });
        });
        self.tasks.push(task);
    }

    fn open_details(&mut self, media: &MediaRef, cx: &mut Context<Self>) {
        self.selected = Some(media.clone());
        self.local_copy = None;
        self.episodes_state = if media.kind_label == "series" {
            EpisodesState::Loading
        } else {
            EpisodesState::Idle
        };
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
                            Err(message) => (Err(message), None),
                        }
                    })
                    .await;
                let _ = this.update(cx, |view, cx| {
                    if view
                        .selected
                        .as_ref()
                        .is_some_and(|selected| selected.title == title)
                    {
                        if poster.is_some() {
                            if let Some(selected) = view.selected.as_mut() {
                                if selected.poster_path.is_none() {
                                    selected.poster_path = poster;
                                }
                            }
                        }
                        view.episodes_state = match result {
                            Ok(series) => EpisodesState::Ready(series),
                            Err(message) => EpisodesState::Failed(message),
                        };
                        cx.notify();
                    }
                });
            });
            self.tasks.push(task);
        }
        self.enrich_from_tmdb(media, cx);
        if media.source_label != "Local Library" {
            let title = media.title.clone();
            let settings_dirs = self.settings.library_dirs.clone();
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
                    if view
                        .selected
                        .as_ref()
                        .is_some_and(|selected| selected.title == title)
                    {
                        view.local_copy = found;
                        cx.notify();
                    }
                });
            });
            self.tasks.push(task);
        }
    }

    fn toggle_watchlist(&mut self, media: &MediaRef, cx: &mut Context<Self>) {
        let result = if self.watchlist.iter().any(|item| item.id == media.id) {
            watchlist_service::remove(&media.id)
        } else {
            watchlist_service::add(media)
        };
        match result {
            Ok(()) => {
                self.watchlist = watchlist_service::list();
                self.status = Some(if self.watchlist.iter().any(|i| i.id == media.id) {
                    format!("Saved “{}” to your watchlist", media.title)
                } else {
                    format!("Removed “{}” from your watchlist", media.title)
                });
            }
            Err(message) => {
                self.status = Some(format!("Couldn’t update watchlist: {message}"));
            }
        }
        cx.notify();
    }

    fn play_media(&mut self, media: &MediaRef, cx: &mut Context<Self>) {
        let Some(target) = media.play_target.clone() else {
            self.status = Some(format!(
                "No playable source confirmed for “{}” yet",
                media.title
            ));
            cx.notify();
            return;
        };
        self.status = Some(format!("Playing “{}” in your player…", media.title));
        cx.notify();
        let (tx, rx) = mpsc::channel::<PlaybackEvent>();
        let title = media.title.clone();
        let mut request = PlayRequest::new(target, title);
        request.quality_cap = self.settings.quality_cap;
        request.player = Some(self.settings.player.clone());
        request
            .subtitle_lang
            .clone_from(&self.settings.subtitle_lang);
        request.ytdlp_bin.clone_from(&self.settings.ytdlp_bin);
        request.vpn_iface.clone_from(&self.settings.vpn_iface);
        playback_service::play(request, move |event| {
            let _ = tx.send(event);
        });
        let task = cx.spawn(async move |this, cx| {
            let event = cx.background_spawn(async move { rx.recv() }).await;
            let _ = this.update(cx, |view, cx| {
                if let Ok(PlaybackEvent::Finished { title, outcome }) = event {
                    view.status = Some(if outcome == "Finished" {
                        format!("Finished “{title}”")
                    } else {
                        format!("Stopped “{title}”: {outcome}")
                    });
                    // The backend recorded history; refresh our snapshot.
                    view.history_state = LoadState::Loading;
                    cx.notify();
                    view.load_history(cx);
                }
            });
        });
        self.tasks.push(task);
    }

    // Quit is application-level; the listener signature still needs `&mut self`.
    #[allow(clippy::unused_self)]
    fn on_quit(&mut self, _: &Quit, _window: &mut Window, cx: &mut Context<Self>) {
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

    fn on_focus_search(&mut self, _: &FocusSearch, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Page::Search;
        let handle = gpui_kit::Focusable::focus_handle(self.search.read(cx), cx);
        handle.focus(window, cx);
        cx.notify();
    }

    fn render_settings_page(&self, handlers: &PageHandlers, cx: &mut App) -> gpui_kit::AnyElement {
        pages::settings::render(
            &self.settings,
            &self.settings_player,
            &self.settings_subtitle,
            &self.settings_library,
            &self.settings_ytdlp,
            &self.settings_tmdb,
            &self.settings_vpn,
            self.diagnostics.as_ref(),
            handlers.save_settings.clone(),
            handlers.cycle_quality.clone(),
            cx,
        )
        .into_any_element()
    }

    fn render_page(
        &self,
        handlers: &PageHandlers,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let columns = grid_columns(window);
        let watchlisted = |id: &str| self.watchlist.iter().any(|item| item.id == id);
        match self.page {
            Page::Home => pages::home::render(
                &self.history,
                &self.library,
                &self.trending_movies,
                &self.trending_tv,
                &self.popular_movies,
                &self.popular_tv,
                &watchlisted,
                handlers.open.clone(),
                handlers.watch.clone(),
                handlers.play.clone(),
                cx,
            )
            .into_any_element(),
            Page::Explore => pages::explore::render(
                &self.library,
                self.catalog_filters,
                columns,
                &watchlisted,
                handlers.open.clone(),
                handlers.watch.clone(),
                handlers.set_filters.clone(),
                cx,
            )
            .into_any_element(),
            Page::Search => pages::search::render(
                &self.search_state,
                &self.search_results,
                self.search_filters,
                columns,
                &watchlisted,
                handlers.open.clone(),
                handlers.watch.clone(),
                handlers.play.clone(),
                handlers.set_search_filters.clone(),
                cx,
            )
            .into_any_element(),
            Page::Details => pages::details::render(
                self.selected.as_ref(),
                self.selected
                    .as_ref()
                    .is_some_and(|media| self.watchlisted(&media.id)),
                self.local_copy.as_deref(),
                match &self.episodes_state {
                    EpisodesState::Ready(series) => Some(series),
                    _ => None,
                },
                matches!(self.episodes_state, EpisodesState::Loading),
                match &self.episodes_state {
                    EpisodesState::Failed(message) => Some(message.as_str()),
                    _ => None,
                },
                handlers.play.clone(),
                handlers.watch.clone(),
                cx,
            )
            .into_any_element(),
            Page::Watchlist => pages::watchlist::render(
                &self.watchlist,
                &handlers.remove,
                handlers.play.clone(),
                cx,
            )
            .into_any_element(),
            Page::ContinueWatching => pages::history::render(
                &self.history,
                &self.history_state,
                true,
                handlers.play.clone(),
                cx,
            )
            .into_any_element(),
            Page::History => pages::history::render(
                &self.history,
                &self.history_state,
                false,
                handlers.play.clone(),
                cx,
            )
            .into_any_element(),
            Page::Library => pages::library::render(
                &self.library_dirs,
                &self.library,
                &self.library_state,
                columns,
                &watchlisted,
                handlers.open.clone(),
                handlers.watch.clone(),
                cx,
            )
            .into_any_element(),
            Page::Settings => self.render_settings_page(handlers, cx),
        }
    }

    /// Build every page/shell callback from the view's entity handle.
    fn build_handlers(
        entity: &Entity<Self>,
    ) -> (
        components::sidebar::SelectHandler,
        components::topbar::ToggleHandler,
        PageHandlers,
    ) {
        let on_select: components::sidebar::SelectHandler = {
            let entity = entity.clone();
            Rc::new(move |page, _window, cx| {
                entity.update(cx, |view, cx| {
                    view.page = page;
                    cx.notify();
                });
            })
        };
        let on_toggle: components::topbar::ToggleHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.collapsed = !view.collapsed;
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
            Rc::new(move |media, _window, cx| {
                entity.update(cx, |view, cx| view.play_media(&media, cx));
            })
        };
        let on_remove: pages::watchlist::RemoveHandler = {
            let entity = entity.clone();
            Rc::new(move |id, _window, cx| {
                entity.update(cx, |view, cx| {
                    match watchlist_service::remove(&id) {
                        Ok(()) => view.watchlist = watchlist_service::list(),
                        Err(message) => view.status = Some(message),
                    }
                    cx.notify();
                });
            })
        };
        let on_set_filters: pages::explore::SetFiltersHandler = {
            let entity = entity.clone();
            Rc::new(move |filters, _window, cx| {
                entity.update(cx, |view, cx| {
                    view.catalog_filters = filters;
                    cx.notify();
                });
            })
        };
        let on_set_search_filters: pages::explore::SetFiltersHandler = {
            let entity = entity.clone();
            Rc::new(move |filters, _window, cx| {
                entity.update(cx, |view, cx| {
                    view.search_filters = filters;
                    cx.notify();
                });
            })
        };
        let on_save_settings: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, Self::save_settings);
            })
        };
        let on_cycle_quality: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.settings.quality_cap = match view.settings.quality_cap {
                        None => Some(720),
                        Some(720) => Some(1080),
                        Some(1080) => Some(2160),
                        _ => None,
                    };
                    cx.notify();
                });
            })
        };
        (
            on_select,
            on_toggle,
            PageHandlers {
                open: on_open,
                watch: on_watch,
                play: on_play,
                remove: on_remove,
                set_filters: on_set_filters,
                set_search_filters: on_set_search_filters,
                save_settings: on_save_settings,
                cycle_quality: on_cycle_quality,
            },
        )
    }

    /// Persist the settings form values (quality keeps its cycled value).
    fn save_settings(&mut self, cx: &mut Context<Self>) {
        let read = |input: &Entity<InputState>, cx: &mut Context<Self>| {
            input.read(cx).value().trim().to_string()
        };
        let library_raw = read(&self.settings_library.clone(), cx);
        let settings = UserSettings {
            player: read(&self.settings_player.clone(), cx),
            quality_cap: self.settings.quality_cap,
            subtitle_lang: {
                let value = read(&self.settings_subtitle.clone(), cx);
                if value.is_empty() {
                    None
                } else {
                    Some(value)
                }
            },
            library_dirs: library_raw
                .split(';')
                .map(|dir| dir.trim().to_string())
                .filter(|dir| !dir.is_empty())
                .collect(),
            ytdlp_bin: {
                let value = read(&self.settings_ytdlp.clone(), cx);
                if value.is_empty() {
                    None
                } else {
                    Some(value)
                }
            },
            tmdb_api_key: {
                let value = read(&self.settings_tmdb.clone(), cx);
                if value.is_empty() {
                    None
                } else {
                    Some(value)
                }
            },
            vpn_iface: {
                let value = read(&self.settings_vpn.clone(), cx);
                if value.is_empty() {
                    None
                } else {
                    Some(value)
                }
            },
        }
        .normalized();
        match settings_service::save(&settings) {
            Ok(()) => {
                self.settings = settings;
                self.status = Some("Settings saved".to_string());
                self.library_state = LoadState::Loading;
                self.load_library(cx);
            }
            Err(message) => {
                self.status = Some(format!("Couldn’t save settings: {message}"));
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
        self.search.clone()
    }

    /// Current search lifecycle state.
    #[must_use]
    pub const fn search_state(&self) -> &SearchState {
        &self.search_state
    }

    fn watchlisted(&self, id: &str) -> bool {
        self.watchlist.iter().any(|item| item.id == id)
    }
}

/// Callbacks handed to every page; built once per render from the shell's
/// entity handle so pages stay free of GPUI entity plumbing.
struct PageHandlers {
    open: components::poster_card::OpenHandler,
    watch: components::poster_card::WatchlistHandler,
    play: pages::PlayHandler,
    remove: pages::watchlist::RemoveHandler,
    set_filters: pages::explore::SetFiltersHandler,
    set_search_filters: pages::explore::SetFiltersHandler,
    save_settings: pages::settings::SettingsHandler,
    cycle_quality: pages::settings::SettingsHandler,
}

impl Render for VistoraView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity().clone();

        let (on_select, on_toggle, handlers) = Self::build_handlers(&entity);
        let content = self.render_page(&handlers, window, cx);

        v_flex()
            .track_focus(&self.focus)
            .key_context(super::navigation::CONTEXT)
            .on_action(cx.listener(Self::on_quit))
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_focus_search))
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                TitleBar::new().child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("Your movies. Your streams. One player."),
                ),
            )
            .child(components::topbar::render(
                &self.search.clone(),
                on_toggle,
                cx,
            ))
            .when_some(self.status.clone(), |this, status| {
                this.child(
                    div()
                        .px_4()
                        .py_2()
                        .text_sm()
                        .text_color(cx.theme().primary)
                        .bg(cx.theme().secondary)
                        .child(status),
                )
            })
            .child(
                h_flex()
                    .items_stretch()
                    .flex_1()
                    .min_h_0()
                    .child(components::sidebar::render(
                        self.page,
                        self.collapsed,
                        on_select,
                        cx,
                    ))
                    .child(
                        div()
                            .id("page-scroll")
                            .restrict_scroll_to_axis()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .overflow_scroll()
                            .child(content),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::clean_title_for_lookup;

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
}
