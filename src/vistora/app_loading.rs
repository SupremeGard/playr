//! Search, catalog/library loads, details hydration and collection actions
//! extracted from `app.rs` (issue #126). Inherent impl placement in a
//! sibling module changes no behaviour; state ownership stays in the
//! `*_ctl` cluster states.

use std::sync::atomic::Ordering;
use std::time::Duration;

use gpui_kit::{AppContext as _, Context, Window};

use super::app::VistoraView;
use super::app_helpers::{
    SEARCH_DEBOUNCE, collection_member_title, collection_name_lookup,
    navigation_away_should_close_player, parse_tmdb_id, search_debounce_should_fire,
};
use super::components;
use super::components::states::LoadState;
use super::navigation::Page;
use super::services::catalog_service::ExploreSource;
use super::services::collections_service;
use super::services::diagnostics_service;
use super::services::{
    MediaKind, MediaRef, ProfileContext, artwork_service, episode_service, history_service,
    library_service, metadata_service, visibility_service,
};
use super::state::collections_state::{
    member_moved_message, member_removed_message, member_toggle_message,
};
use super::state::explore_state::{FetchApplied, FetchGate, LoadMorePlan};
use super::state::library_state::{HashStart, HashStartGate, ScanApplied};
use super::state::search_state::{
    SearchApplied, SearchSubmitPlan, plan_search_submit, run_title_search, visible_indexed_outcome,
};

impl VistoraView {
    pub(crate) fn load_trending(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() {
            return; // issue #58: locked profiles load nothing
        }
        let visibility = self.profiles_ctl.visibility;
        // Boot-blocked (no ctx) mirrors `load_library`: fall back to
        // the default-profile ctx at the boot-captured root so the
        // TMDB key read uses the same paths (issue #85).
        let ctx = self.profiles_ctl.profile_ctx_or_fallback();
        let task = cx.spawn(async move |this, cx| {
            let (movies, tv, popular_movies, popular_tv) = cx
                .background_spawn(async move {
                    if !metadata_service::has_api_key(&ctx) {
                        return (Vec::new(), Vec::new(), Vec::new(), Vec::new());
                    }
                    let convert = |titles: Vec<metadata_service::TmdbTitle>| {
                        titles
                            .into_iter()
                            .filter(|title| {
                                visibility_service::tmdb_title_is_visible(title, visibility)
                            })
                            .take(12)
                            .map(|title| {
                                let poster = title
                                    .poster_url
                                    .as_deref()
                                    .and_then(|url| artwork_service::fetch(&ctx, url));
                                MediaRef::from_tmdb(&title, poster, None)
                            })
                            .collect::<Vec<_>>()
                    };
                    (
                        convert(metadata_service::trending(&ctx, "movie")),
                        convert(metadata_service::trending(&ctx, "tv")),
                        convert(metadata_service::popular(&ctx, "movie")),
                        convert(metadata_service::popular(&ctx, "tv")),
                    )
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.trending_ctl
                    .apply_trending(movies, tv, popular_movies, popular_tv);
                view.library_ctl.bump_pool_rev();
                cx.notify();
            });
        });
        self.tasks.push(task);
    }

    /// Switch the Explore source tab (issue #37). Remote sources start
    /// a fresh page-1 fetch for the current kind filter; Library just
    /// renders the local vec again (accumulated remote pages are kept
    /// only until the next remote fetch resets them).
    pub(crate) fn select_explore_source(&mut self, source: ExploreSource, cx: &mut Context<Self>) {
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
    pub(crate) fn load_more_explore(&mut self, cx: &mut Context<Self>) {
        // No ctx (boot-blocked) reads as "no key": TMDB sections stay
        // hidden on the boot-blocked surface (explore is unreachable
        // there in practice). The plan decision lives on the
        // controller (#84); this shell only starts the fetch.
        let has_key = self
            .profile_ctx()
            .is_some_and(metadata_service::has_api_key);
        match self.explore_ctl.load_more_plan(has_key) {
            Some(LoadMorePlan::FirstPage) => {
                self.start_explore_fetch(1, false, cx);
            }
            Some(LoadMorePlan::Next(page)) => {
                self.start_explore_fetch(page, true, cx);
            }
            None => {}
        }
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
    pub(crate) fn start_explore_fetch(
        &mut self,
        page: u32,
        load_more: bool,
        cx: &mut Context<Self>,
    ) {
        // The remote/key gate lives on the controller (#84). No
        // ctx (boot-blocked) reads as "no key" (see
        // `load_more_explore`): the no-key branch hides TMDB
        // sections; `Begin` therefore implies a ctx exists.
        let ctx = self.profile_ctx().cloned();
        let has_key = ctx.as_ref().is_some_and(metadata_service::has_api_key);
        let (generation, reset) = match self.explore_ctl.begin_remote_fetch(has_key, load_more) {
            FetchGate::NotRemote => return,
            FetchGate::NoKey => {
                cx.notify();
                return;
            }
            FetchGate::Begin { generation, reset } => (generation, reset),
        };
        if reset {
            self.library_ctl.bump_pool_rev();
        }
        let Some(ctx) = ctx else {
            return; // unreachable: Begin implies has_key implies a ctx
        };
        let source = self.explore_ctl.explore_source;
        let media_types = source.tmdb_media_types(self.explore_ctl.catalog_filters.kind);
        let visibility = self.profiles_ctl.visibility;
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let mut items: Vec<MediaRef> = Vec::new();
                    let mut total_pages = page;
                    let mut any_ok = false;
                    for media_type in media_types {
                        let fetched = match source {
                            ExploreSource::Trending => {
                                metadata_service::trending_page(&ctx, media_type, page)
                            }
                            ExploreSource::Popular => {
                                metadata_service::popular_page(&ctx, media_type, page)
                            }
                            ExploreSource::Library => None,
                        };
                        if let Some(fetched) = fetched {
                            any_ok = true;
                            total_pages = total_pages.max(fetched.total_pages);
                            for title in fetched.titles {
                                if !visibility_service::tmdb_title_is_visible(&title, visibility) {
                                    continue;
                                }
                                let poster = title
                                    .poster_url
                                    .as_deref()
                                    .and_then(|url| artwork_service::fetch(&ctx, url));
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
                    FetchApplied::Complete => view.library_ctl.bump_pool_rev(),
                    FetchApplied::Failed => {}
                }
                cx.notify();
            });
        });
        self.tasks.push(task);
    }

    pub(crate) fn load_diagnostics(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() {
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
        // Display-only fallback: diagnostics also loads while
        // boot-blocked (only the PIN gate blocks it above), where no
        // ctx exists yet; the default-profile ctx at the
        // boot-captured root mirrors the paths shown (issue #85).
        let ctx = self.profiles_ctl.profile_ctx_or_fallback();
        let task = cx.spawn(async move |this, cx| {
            let diag = cx
                .background_spawn(async move {
                    diagnostics_service::collect_with(
                        &diagnostics_service::DiagnosticsProbeInputs {
                            ctx: &ctx,
                            player: &player,
                            ytdlp_bin: &ytdlp_bin,
                            library_dirs: &library_dirs,
                            vpn_iface: vpn_iface.as_deref(),
                            webview_outcome: &webview_outcome,
                            torrent_summary: torrent_summary.as_deref(),
                        },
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

    pub(crate) fn load_history(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            // Issue #51: a blocked boot loads no profile history.
            // Issue #58: a PIN-locked profile loads none either.
            self.history_ctl.history_state = LoadState::Ready;
            return;
        }
        // `ctx` is `None` only while boot-blocked, which the guard
        // above already returned on; this is defensive.
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        let visibility = self.profiles_ctl.visibility;
        let task = cx.spawn(async move |this, cx| {
            let items = cx
                .background_spawn(async move {
                    let mut items = history_service::list_recent(&ctx);
                    // Hide (do not delete) adult titles already in
                    // history so they don't resurface on Home.
                    visibility_service::retain_visible_history_items(&mut items, visibility);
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

    pub(crate) fn load_library(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() {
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
        let visibility = self.profiles_ctl.visibility;
        // Boot-blocked runs the library load with the tolerant
        // default profile as today; `ctx` is `None` only there
        // (valid named/boot-resolved profiles carry their slug
        // through), so fall back to the default-profile ctx.
        let ctx = self.profiles_ctl.profile_ctx_or_fallback();
        // Issue #60: the walk writes counts into this progress cell
        // from the background executor; a bounded polling task (below)
        // mirrors them into view state, exiting as soon as the scan
        // settles.
        let shared_progress = std::sync::Arc::new(std::sync::Mutex::new(
            library_service::ScanProgress::default(),
        ));
        {
            let poll_progress = std::sync::Arc::clone(&shared_progress);
            let poll_task = cx.spawn(async move |this, cx| {
                loop {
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
                            if view.library_ctl.note_scan_progress(snapshot) {
                                cx.notify();
                            }
                            true
                        })
                        .unwrap_or_default();
                    if !keep_polling {
                        break;
                    }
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
                        &ctx,
                        &settings_dirs,
                        &cancel,
                        &move |progress| {
                            if let Ok(mut slot) = shared_progress.lock() {
                                *slot = progress;
                            }
                        },
                    );
                    // Adult file names stay out of the library page.
                    let outcome = visible_indexed_outcome(&ctx, outcome, visibility);
                    (dirs, outcome)
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                match view
                    .library_ctl
                    .apply_scan_outcome(generation, dirs, outcome)
                {
                    ScanApplied::Stale => return,
                    ScanApplied::Complete => view.library_ctl.bump_pool_rev(),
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
    pub(crate) fn cancel_library_scan(&mut self, cx: &mut Context<Self>) {
        self.library_ctl.cancel_scan();
        cx.notify();
    }

    /// Toggle the Library page between the poster grid and the
    /// Duplicates view (issue #62). Session-only view state.
    pub(crate) fn toggle_duplicate_view(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() {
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
    pub(crate) fn toggle_hash_duplicates(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        self.settings_ctl.settings.hash_duplicates = !self.settings_ctl.settings.hash_duplicates;
        self.persist_hash_duplicates_setting(cx);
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
    pub(crate) fn hash_duplicate_action(&mut self, cx: &mut Context<Self>) {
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
        // The refusal chain lives on the controller (#84); the
        // shell only states a message refusal and notifies.
        let targets = match self.library_ctl.hash_start(HashStartGate {
            locked: self.profiles_ctl.pin_locked() || self.profiles_ctl.boot_blocked(),
            opted_in: self.settings_ctl.settings.hash_duplicates,
            playback_active: self.player_ctl.player_webview.is_some(),
        }) {
            HashStart::RefusedSilently => return,
            HashStart::RefusedWithMessage => {
                cx.notify();
                return;
            }
            HashStart::Ready(targets) => targets,
        };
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
        let poll_task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let keep_polling = this
                    .update(cx, |view, cx| {
                        if !view.library_ctl.hash_poll_active(generation) {
                            return false;
                        }
                        let snapshot = *shared_progress
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        if view.library_ctl.note_hash_progress(snapshot) {
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or_default();
                if !keep_polling {
                    break;
                }
            }
        });
        self.tasks.push(poll_task);
    }

    /// Search-field edit handler (debounce): bump the revision so any
    /// pending debounce timer and any in-flight search completion go
    /// stale, then schedule a search after [`SEARCH_DEBOUNCE`] of idle.
    /// The timer task re-checks the revision via
    /// [`search_debounce_should_fire`] before submitting, so an Enter
    /// submit (which bumps the revision in [`Self::submit_search`])
    /// cancels the pending debounced search. An emptied field clears
    /// the results back to idle instead of searching.
    pub(crate) fn on_search_text_changed(&mut self, raw: &str, cx: &mut Context<Self>) {
        let revision = self.search_ctl.bump_revision();
        let query = raw.trim().to_string();
        if query.is_empty() {
            self.search_ctl.reset_to_idle();
            self.library_ctl.bump_pool_rev();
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
    pub(crate) fn submit_search(&mut self, raw: &str, explicit: bool, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() {
            return; // issue #58: the gate surface owns the shell while locked
        }
        // Trim/classify plan lives on the search controller (#84).
        // Direct targets never touch the catalog engines (mirrors
        // run.rs); Empty is a no-op submit.
        let query = match plan_search_submit(raw) {
            SearchSubmitPlan::Empty => return,
            SearchSubmitPlan::Direct {
                query,
                label,
                kind: media_kind,
            } => {
                self.record_recent_search(&query, explicit, cx);
                self.search_ctl.bump_revision();
                self.search_ctl
                    .apply_direct_result(query, label, media_kind);
                self.library_ctl.bump_pool_rev();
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
            SearchSubmitPlan::Title { query } => query,
        };
        self.record_recent_search(&query, explicit, cx);
        let revision = self.search_ctl.bump_revision();

        // `ctx` is `None` only while boot-blocked, where the search
        // surface is unreachable; refuse before entering `Loading`
        // so no search is left hanging.
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        self.search_ctl.begin_loading(query.clone());
        self.library_ctl.bump_pool_rev();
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
        let safe_filter = self.profiles_ctl.visibility.safe_filter();
        let task = cx.spawn(async move |this, cx| {
            let query_for_search = query.clone();
            let result = cx
                .background_spawn(async move {
                    run_title_search(
                        &ctx,
                        &query_for_search,
                        quality_cap,
                        safe_filter,
                        &settings_dirs,
                    )
                })
                .await;
            let kind = "Title search · Local Library first, then catalog".to_string();
            let _ = this.update(cx, |view, cx| {
                match view
                    .search_ctl
                    .apply_search_result(revision, query, kind, result)
                {
                    SearchApplied::Stale => return,
                    SearchApplied::Ready => view.library_ctl.bump_pool_rev(),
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
        // `ctx` is `None` only while boot-blocked, where the details
        // surface is unreachable; skip the spawn defensively.
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        let selected_id = media.id.clone();
        let task = cx.spawn(async move |this, cx| {
            let enriched = cx
                .background_spawn(async move {
                    let title = metadata_service::details(&ctx, &kind, tmdb_id)?;
                    let poster = title
                        .poster_url
                        .as_deref()
                        .and_then(|url| artwork_service::fetch(&ctx, url));
                    let backdrop = title
                        .backdrop_url
                        .as_deref()
                        .and_then(|url| artwork_service::fetch(&ctx, url));
                    Some(MediaRef::from_tmdb(&title, poster, backdrop))
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                if let Some(enriched) = enriched
                    && view.details_ctl.apply_enrichment(&selected_id, enriched)
                {
                    cx.notify();
                }
            });
        });
        self.tasks.push(task);
    }

    pub(crate) fn open_details(&mut self, media: &MediaRef, cx: &mut Context<Self>) {
        let resume_positions =
            history_service::resume_positions_from_items(&self.history_ctl.history, &media.title);
        self.details_ctl.open(media, resume_positions);
        self.page = Page::Details;
        cx.notify();
        if matches!(
            media.kind,
            MediaKind::Series | MediaKind::Season | MediaKind::Episode
        ) {
            // `ctx` is `None` only while boot-blocked, where this
            // surface is unreachable; skip the spawn defensively.
            if let Some(ctx) = self.profile_ctx().cloned() {
                let title = media.title.clone();
                let task = cx.spawn(async move |this, cx| {
                    let bg_title = title.clone();
                    let (result, poster, thumbnails) = cx
                        .background_spawn(async move {
                            let watched = history_service::watched_episodes(&ctx, &bg_title);
                            match episode_service::load_episodes(&ctx, &bg_title, &watched) {
                                Ok(series) => {
                                    let poster = series
                                        .poster_url
                                        .as_deref()
                                        .and_then(|url| artwork_service::fetch(&ctx, url));
                                    // Issue #82: resolve cached stills
                                    // here (background), never in render.
                                    let thumbnails =
                                        episode_service::cached_episode_thumbnails(&series);
                                    (Ok(series), poster, thumbnails)
                                }
                                Err(error) => (Err(error), None, std::collections::HashMap::new()),
                            }
                        })
                        .await;
                    let _ = this.update(cx, |view, cx| {
                        if view
                            .details_ctl
                            .apply_episodes_result(&title, result, poster, thumbnails)
                        {
                            cx.notify();
                        }
                    });
                });
                self.tasks.push(task);
            }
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

    /// Refresh the shell's collections from disk (issue #59),
    /// display-filtered exactly like the boot load.
    fn reload_collections(&mut self, ctx: &ProfileContext) {
        let collections = visibility_service::visible_collections(
            collections_service::list(ctx),
            self.profiles_ctl.visibility,
        );
        self.collections_ctl.replace_collections(collections);
    }

    /// Handle a collections action (issue #59) from Home/Library
    /// cards, the Details add/remove rows, or the Collection page.
    /// PIN- and boot-guards mirror `toggle_watchlist`: while locked
    /// or boot-blocked, nothing loads or persists.
    pub(crate) fn handle_collection_action(
        &mut self,
        action: components::collections::CollectionAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use components::collections::CollectionAction;
        if self.profiles_ctl.pin_locked() {
            self.set_status("Unlock the profile PIN first");
            cx.notify();
            return; // issue #58: locked profiles persist nothing
        }
        if let Some(error) = self.profiles_ctl.profile_boot_error.clone() {
            self.set_status_error(error);
            cx.notify();
            return;
        }
        // Unreachable-defensive: the guards above imply `ctx` is
        // `Some` (boot Ok sets it even when PIN-locked, and the PIN
        // guard already returned).
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        match action {
            CollectionAction::Create => {
                self.create_collection_from_input(&ctx, None, window, cx);
            }
            CollectionAction::CreateAndAdd(media) => {
                self.create_collection_from_input(&ctx, Some(&media), window, cx);
            }
            CollectionAction::ToggleMember(media, collection_id) => {
                self.collection_toggle_member(&ctx, &media, &collection_id);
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
                self.apply_collection_rename(&ctx, window, cx);
            }
            CollectionAction::CancelRename => self.collections_ctl.collection_rename_target = None,
            CollectionAction::BeginDelete(collection_id) => {
                self.collections_ctl.collection_delete_target = Some(collection_id);
                self.collections_ctl.collection_rename_target = None;
            }
            CollectionAction::ConfirmDelete(collection_id) => {
                self.confirm_collection_delete(&ctx, &collection_id, cx);
            }
            CollectionAction::CancelDelete => self.collections_ctl.collection_delete_target = None,
            CollectionAction::RemoveMember(collection_id, member_id) => {
                self.collection_remove_member(&ctx, &collection_id, &member_id);
            }
            CollectionAction::MoveMember(collection_id, member_id, direction) => {
                self.collection_move_member(&ctx, &collection_id, &member_id, direction);
            }
        }
        cx.notify();
    }

    fn collection_member_title_or_id(&self, collection_id: &str, member_id: &str) -> String {
        collection_member_title(&self.collections_ctl.collections, collection_id, member_id)
            .unwrap_or_else(|| member_id.to_string())
    }

    pub(crate) fn collection_toggle_member(
        &mut self,
        ctx: &ProfileContext,
        media: &MediaRef,
        collection_id: &str,
    ) {
        match collections_service::toggle_member(ctx, collection_id, media) {
            Ok(collection) => {
                let added = collection.contains_member(&media.id);
                self.reload_collections(ctx);
                self.set_status(member_toggle_message(&media.title, &collection.name, added));
            }
            Err(message) => self.set_status_error(message.to_string()),
        }
    }

    pub(crate) fn collection_remove_member(
        &mut self,
        ctx: &ProfileContext,
        collection_id: &str,
        member_id: &str,
    ) {
        let title = self.collection_member_title_or_id(collection_id, member_id);
        match collections_service::remove_member(ctx, collection_id, member_id) {
            Ok(collection) => {
                self.reload_collections(ctx);
                self.set_status(member_removed_message(&title, &collection.name));
            }
            Err(message) => self.set_status_error(message.to_string()),
        }
    }

    pub(crate) fn collection_move_member(
        &mut self,
        ctx: &ProfileContext,
        collection_id: &str,
        member_id: &str,
        direction: super::services::collections_service::MoveDirection,
    ) {
        let title = self.collection_member_title_or_id(collection_id, member_id);
        match collections_service::move_member(ctx, collection_id, member_id, direction) {
            Ok(collection) => {
                self.reload_collections(ctx);
                self.set_status(member_moved_message(&title, direction, &collection.name));
            }
            Err(message) => self.set_status_error(message.to_string()),
        }
    }

    /// Create a collection from the retained new-name input (issue
    /// #59), optionally seeded with one title (Details page).
    fn create_collection_from_input(
        &mut self,
        ctx: &ProfileContext,
        seed: Option<&MediaRef>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = Self::input_value(&self.collections_ctl.collection_new_name_input.clone(), cx);
        let result = seed.map_or_else(
            || collections_service::create(ctx, &name),
            |media| collections_service::create_with_member(ctx, &name, media),
        );
        match result {
            Ok(created) => {
                Self::clear_input(
                    &self.collections_ctl.collection_new_name_input.clone(),
                    window,
                    cx,
                );
                self.reload_collections(ctx);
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
    fn apply_collection_rename(
        &mut self,
        ctx: &ProfileContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(collection_id) = self.collections_ctl.collection_rename_target.clone() else {
            return;
        };
        let name = Self::input_value(&self.collections_ctl.collection_rename_input.clone(), cx);
        match collections_service::rename(ctx, &collection_id, &name) {
            Ok(renamed) => {
                self.collections_ctl.collection_rename_target = None;
                Self::clear_input(
                    &self.collections_ctl.collection_rename_input.clone(),
                    window,
                    cx,
                );
                self.reload_collections(ctx);
                self.set_status(format!("Renamed collection to “{}”", renamed.name));
            }
            Err(message) => self.set_status_error(message.to_string()),
        }
    }

    /// Confirm-delete the pending collection (issue #59): only the
    /// BeginDelete target may be confirmed; deleting the open
    /// collection returns the shell to the Library page.
    fn confirm_collection_delete(
        &mut self,
        ctx: &ProfileContext,
        collection_id: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(confirmation) = self.collections_ctl.delete_confirmation(collection_id) {
            match collections_service::delete(ctx, collection_id) {
                Ok(()) => {
                    self.collections_ctl.collection_delete_target = None;
                    if self.collections_ctl.collection_rename_target.as_deref()
                        == Some(collection_id)
                    {
                        self.collections_ctl.collection_rename_target = None;
                    }
                    self.reload_collections(ctx);
                    self.set_status(format!(
                        "Deleted collection “{}” — its titles were not deleted",
                        confirmation.name
                    ));
                    if confirmation.was_selected {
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

    /// Enter in the preset-name field (issue #61): snapshot the
    /// current Explore/Library filter set under the typed name and
    /// clear the field. Blank names change nothing (the pure upsert
    /// rejects them); the field is cleared either way.
    pub(crate) fn submit_filter_preset_name(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = Self::raw_input_value(&self.explore_ctl.filter_preset_name.clone(), cx);
        let filters = self.explore_ctl.catalog_filters.clone();
        self.persist_filter_preset(&name, filters, cx);
        Self::clear_input(&self.explore_ctl.filter_preset_name.clone(), window, cx);
        cx.notify();
    }
}
