//! Search submit + recents state (issue #84 slices 4/15: extracted
//! from VistoraView; GPUI submit/debounce methods stay on the
//! shell in app.rs).

use gpui_kit::Entity;
use gpui_kit::component::input::InputState;

use super::super::pages::search::SearchState;
use super::super::services::library_service::clean_title_for_lookup;
use super::super::services::query_translation::{self, QueryKind};
use super::super::services::search_recents;
use super::super::services::{MediaKind, MediaRef};
use super::super::services::{
    ProfileContext, artwork_service, episode_service, library_service, metadata_service,
    search_service, visibility_service,
};

/// Search submit + recents state (issue #84 slice 4: extracted
/// verbatim from VistoraView; submit/debounce GPUI methods stay
/// on the shell for now).
#[derive(Debug)]
pub(crate) struct ShellSearchState {
    /// Retained search input entity (was `VistoraView::search`).
    pub(crate) input: Entity<InputState>,
    /// Search lifecycle (was `search_state`).
    pub(crate) state: SearchState,
    /// Latest search hits (was `search_results`).
    pub(crate) results: Vec<MediaRef>,
    /// Stale-completion guard for debounced/submitted searches
    /// (was `search_revision`).
    pub(crate) revision: u64,
    /// Recently submitted queries, most recent first (bounded in
    /// `search_recents`); loaded once at construction and persisted on
    /// every submit.
    pub(crate) recent: Vec<String>,
}

/// Search display labels for a direct (non-title) target kind, or
/// `None` for a plain title search (issue #76: exhaustive match, no
/// unreachable arm; moved from `app.rs`, issue #84).
pub(crate) const fn direct_search_label(
    kind: library_service::TargetKind,
) -> Option<(&'static str, MediaKind)> {
    match kind {
        library_service::TargetKind::Magnet | library_service::TargetKind::DirectMedia => {
            Some(("Stream", MediaKind::ExternalRef))
        }
        library_service::TargetKind::LocalFile => Some(("Local Library", MediaKind::LocalVideo)),
        library_service::TargetKind::WebPage => Some(("Stream", MediaKind::Generic)),
        library_service::TargetKind::Title => None,
    }
}

/// What one submitted search should run (#84: the trim/classify
/// preamble moved from the shell's `submit_search`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SearchSubmitPlan {
    /// Blank after trimming: the submit is a no-op.
    Empty,
    /// A direct target (magnet/file/page): one synthetic hit, no
    /// catalog engines.
    Direct {
        query: String,
        label: &'static str,
        kind: MediaKind,
    },
    /// A plain title search over the trimmed query.
    Title { query: String },
}

/// Plan one search submit (#84): trim, then classify. Pure and
/// window-free; the shell records recents, bumps the revision, and
/// spawns (or applies the direct result) from this plan.
#[must_use]
pub(crate) fn plan_search_submit(raw: &str) -> SearchSubmitPlan {
    let query = raw.trim().to_string();
    if query.is_empty() {
        return SearchSubmitPlan::Empty;
    }
    match direct_search_label(library_service::classify(&query)) {
        Some((label, kind)) => SearchSubmitPlan::Direct { query, label, kind },
        None => SearchSubmitPlan::Title { query },
    }
}

/// Outcome of [`ShellSearchState::apply_search_result`] (issue #84).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SearchApplied {
    Stale,
    Ready,
    Failed,
}

impl ShellSearchState {
    /// Bump the search revision (stale-completion guard) and return
    /// the new revision. Saturating: the guard only needs monotonicity.
    pub(crate) const fn bump_revision(&mut self) -> u64 {
        self.revision = self.revision.saturating_add(1);
        self.revision
    }

    /// Reset to idle: no search state and no results. The shell bumps
    /// the pool revision and notifies.
    pub(crate) fn reset_to_idle(&mut self) {
        self.state = SearchState::Idle;
        self.results.clear();
    }

    /// Record a query in recents via [`search_recents::record_explicit`];
    /// returns whether the list changed.
    pub(crate) fn record_explicit(&mut self, query: &str, explicit: bool) -> bool {
        search_recents::record_explicit(&mut self.recent, query, explicit)
    }

    /// Clear every recorded recent via [`search_recents::clear`];
    /// returns whether anything was dropped.
    pub(crate) fn clear_recents(&mut self) -> bool {
        search_recents::clear(&mut self.recent)
    }

    /// Replace the recorded recents (issue #84): the shell installs
    /// the persisted list on PIN unlock and after a storage import.
    pub(crate) fn set_recents(&mut self, recents: Vec<String>) {
        self.recent = recents;
    }

    /// Apply a direct-target result (issue #76): one synthetic hit for
    /// the classified target plus the `Ready` state. The shell bumps
    /// the pool revision, runs the close-player check, switches to the
    /// Search page, and notifies.
    pub(crate) fn apply_direct_result(&mut self, query: String, label: &str, kind: MediaKind) {
        self.results = vec![MediaRef {
            id: query.clone(),
            title: query.clone(),
            year: None,
            kind,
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
    pub(crate) fn begin_loading(&mut self, query: String) {
        self.state = SearchState::Loading { query };
        self.results.clear();
    }

    /// Apply a finished title search (issue #84): a stale `revision`
    /// (a newer edit or submit intervened) changes nothing; otherwise
    /// `Ok` installs the hits and the `Ready` state, and `Err` states
    /// the failure (results unchanged). The shell bumps the pool
    /// revision on `Ready` and notifies on `Ready`/`Failed`.
    pub(crate) fn apply_search_result(
        &mut self,
        revision: u64,
        query: String,
        kind: String,
        result: super::super::services::error::Result<Vec<MediaRef>>,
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
pub(crate) fn run_title_search(
    ctx: &ProfileContext,
    query: &str,
    quality_cap: Option<u32>,
    safe_filter: bool,
    settings_dirs: &[String],
) -> super::super::services::error::Result<Vec<MediaRef>> {
    let structured = query_translation::translate(query, &query_translation::genre_vocab());
    let local = library_service::search_local_structured(settings_dirs, &structured, query);
    let catalog =
        search_service::search_catalog_structured(&structured, query, quality_cap, !safe_filter)?;
    let mut tmdb_refs: Vec<MediaRef> = Vec::new();
    if metadata_service::has_api_key(ctx) {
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
                metadata_service::search_with_year(ctx, text.as_str(), kind.tmdb_media_type(), year)
            {
                let poster = title
                    .poster_url
                    .as_deref()
                    .and_then(|url| artwork_service::fetch(ctx, url));
                tmdb_refs.push(MediaRef::from_tmdb(&title, poster, None));
            }
        }
        for person in &structured.person_terms {
            for title in metadata_service::search_person(ctx, person) {
                let poster = title
                    .poster_url
                    .as_deref()
                    .and_then(|url| artwork_service::fetch(ctx, url));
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
    visibility_service::retain_visible_media_refs(
        &mut hits,
        visibility_service::VisibilityPolicy::new(if safe_filter {
            visibility_service::Visibility::Enforce
        } else {
            visibility_service::Visibility::Allow
        }),
    );
    enrich_posters(ctx, &mut hits, 24);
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
pub(crate) fn enrich_posters(ctx: &ProfileContext, hits: &mut [MediaRef], budget: usize) {
    let mut remaining = budget;
    let mut cache: std::collections::HashMap<String, Option<(String, f64)>> =
        std::collections::HashMap::new();
    for hit in hits.iter_mut() {
        if hit.poster_path.is_some() {
            continue;
        }
        let kind = if matches!(
            hit.kind,
            MediaKind::Series | MediaKind::Season | MediaKind::Episode
        ) {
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
            let found = lookup_remote_poster(ctx, &query, hit.year, kind);
            cache.insert(key, found.clone());
            found
        };
        if let Some((url, rating)) = resolved {
            hit.poster_path = artwork_service::fetch(ctx, &url);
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
pub(crate) fn exact_tmdb_poster<'a>(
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
pub(crate) fn lookup_remote_poster(
    ctx: &ProfileContext,
    query: &str,
    year: Option<i64>,
    kind: &str,
) -> Option<(String, f64)> {
    if metadata_service::has_api_key(ctx) {
        let results = metadata_service::search(ctx, query, kind);
        if let Some(title) = exact_tmdb_poster(&results, query, year, kind)
            && let Some(url) = &title.poster_url
        {
            return Some((url.clone(), title.rating));
        }
    }
    if kind == "tv"
        && let Some(url) = episode_service::show_poster_url(query)
    {
        return Some((url, 0.0));
    }
    metadata_service::wikipedia_poster_url(query, year, kind).map(|url| (url, 0.0))
}

/// Moderation-filter a finished indexed scan for display
/// (issues #58/#62): adult file names stay out of the library page,
/// posters enrich, and the scan sizes are pruned to the visible
/// rows' ids so duplicate grouping only ever sees display-filtered
/// files. Runs on the background executor (poster enrichment does
/// network/filesystem work); a cancelled scan passes through.
pub(crate) fn visible_indexed_outcome(
    ctx: &ProfileContext,
    outcome: library_service::IndexedScanOutcome,
    visibility: visibility_service::VisibilityPolicy,
) -> library_service::IndexedScanOutcome {
    match outcome {
        library_service::IndexedScanOutcome::Complete(mut items, scan_report, mut sizes) => {
            visibility_service::retain_visible_media_refs(&mut items, visibility);
            enrich_posters(ctx, &mut items, 16);
            let visible_ids: std::collections::HashSet<&str> =
                items.iter().map(|item| item.id.as_str()).collect();
            sizes.retain(|id, _size| visible_ids.contains(id.as_str()));
            library_service::IndexedScanOutcome::Complete(items, scan_report, sizes)
        }
        cancelled @ library_service::IndexedScanOutcome::Cancelled => cancelled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_search_submit_trims_classifies_and_empties() {
        use super::{MediaKind, SearchSubmitPlan};
        assert_eq!(
            super::plan_search_submit("   "),
            SearchSubmitPlan::Empty,
            "a blank submit plans nothing"
        );
        assert_eq!(
            super::plan_search_submit("  sintel 2020  "),
            SearchSubmitPlan::Title {
                query: "sintel 2020".to_string()
            },
            "a plain title trims and plans a title search"
        );
        assert_eq!(
            super::plan_search_submit(
                "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"
            ),
            SearchSubmitPlan::Direct {
                query: "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_string(),
                label: "Stream",
                kind: MediaKind::ExternalRef,
            },
            "a magnet plans a direct stream hit without touching catalog engines"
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
        state.apply_direct_result(query.to_string(), "Stream", MediaKind::ExternalRef);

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
            hit.kind,
            MediaKind::ExternalRef,
            "direct hit kind is the structured item kind"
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
            Err(crate::vistora::services::error::ServiceError::External(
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
        assert!(
            exact_tmdb_poster(
                &results[..3],
                "Spider-Man: No Way Home",
                Some(2021),
                "movie"
            )
            .is_none()
        );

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
}
