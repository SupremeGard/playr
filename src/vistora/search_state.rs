//! Search submit + recents state (issue #84 slices 4/15: extracted
//! from VistoraView; GPUI submit/debounce methods stay on the
//! shell in app.rs).

use gpui_kit::component::input::InputState;
use gpui_kit::Entity;

use super::pages::search::SearchState;
use super::services::library_service::clean_title_for_lookup;
use super::services::query_translation::{self, QueryKind};
use super::services::search_recents;
use super::services::{
    artwork_service, episode_service, library_service, metadata_service, search_service,
    visibility_service, ProfileContext,
};
use super::services::{MediaKind, MediaRef};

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
) -> super::services::error::Result<Vec<MediaRef>> {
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
    visibility_service::retain_visible_media_refs(&mut hits, !safe_filter);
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

/// Moderation-filter a finished indexed scan for display
/// (issues #58/#62): adult file names stay out of the library page,
/// posters enrich, and the scan sizes are pruned to the visible
/// rows' ids so duplicate grouping only ever sees display-filtered
/// files. Runs on the background executor (poster enrichment does
/// network/filesystem work); a cancelled scan passes through.
pub(crate) fn visible_indexed_outcome(
    ctx: &ProfileContext,
    outcome: library_service::IndexedScanOutcome,
    allow_override: bool,
) -> library_service::IndexedScanOutcome {
    match outcome {
        library_service::IndexedScanOutcome::Complete(mut items, scan_report, mut sizes) => {
            visibility_service::retain_visible_media_refs(&mut items, allow_override);
            enrich_posters(ctx, &mut items, 16);
            let visible_ids: std::collections::HashSet<&str> =
                items.iter().map(|item| item.id.as_str()).collect();
            sizes.retain(|id, _size| visible_ids.contains(id.as_str()));
            library_service::IndexedScanOutcome::Complete(items, scan_report, sizes)
        }
        cancelled @ library_service::IndexedScanOutcome::Cancelled => cancelled,
    }
}
