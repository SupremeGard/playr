use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use super::super::super::services::display_title::clean_display_title;
use super::super::super::services::query_translation::{self, QueryKind};
use super::super::super::services::{
    MediaKind, MediaRef, ProfileContext, artwork_service, catalog_service, episode_service,
    library_service, metadata_service, visibility_service,
};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SearchPosterUpdate {
    pub(crate) poster_path: Option<PathBuf>,
    pub(crate) rating: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct SearchEnrichment {
    pub(crate) tmdb_rows: Vec<MediaRef>,
    pub(crate) poster_updates: HashMap<String, SearchPosterUpdate>,
}

pub(super) const fn visibility_policy(safe_filter: bool) -> visibility_service::VisibilityPolicy {
    visibility_service::VisibilityPolicy::new(if safe_filter {
        visibility_service::Visibility::Enforce
    } else {
        visibility_service::Visibility::Allow
    })
}

pub(super) fn apply_poster_updates(
    results: &mut [MediaRef],
    updates: HashMap<String, SearchPosterUpdate>,
) {
    for (id, update) in updates {
        if let Some(hit) = results.iter_mut().find(|hit| hit.id == id) {
            if hit.poster_path.is_none() && update.poster_path.is_some() {
                hit.poster_path = update.poster_path;
            }
            if hit.rating.is_none()
                && let Some(rating) = update.rating
                && rating > 0.0
            {
                hit.rating = Some(rating);
            }
        }
    }
}

pub(crate) fn enrich_title_search(
    ctx: &ProfileContext,
    query: &str,
    safe_filter: bool,
    core_hits: &[MediaRef],
    cancelled: &AtomicBool,
) -> Option<SearchEnrichment> {
    let is_cancelled = || cancelled.load(Ordering::Relaxed);
    if is_cancelled() {
        return None;
    }
    #[cfg(feature = "vistora-tests")]
    if !super::enrichment_test_hook::test_wait_for_enrichment_hold(&is_cancelled) {
        return None;
    }
    let structured = query_translation::translate(query, &query_translation::genre_vocab());
    let (tmdb_rows, pending) =
        collect_tmdb_search_refs(ctx, &structured, query, safe_filter, &is_cancelled)?;
    let mut tmdb_rows = filter_new_tmdb_rows(core_hits, tmdb_rows);
    for row in &mut tmdb_rows {
        if row.poster_path.is_some() {
            continue;
        }
        let Some(url) = pending.get(&row.id) else {
            continue;
        };
        if is_cancelled() {
            return None;
        }
        row.poster_path = artwork_service::fetch_with_cancel(ctx, url, &is_cancelled);
        if is_cancelled() {
            return None;
        }
    }
    let tmdb_offset = core_hits.len();
    let mut combined = Vec::with_capacity(tmdb_offset + tmdb_rows.len());
    combined.extend(core_hits.iter().cloned());
    combined.extend(tmdb_rows);
    if !enrich_posters_in_place(ctx, &mut combined, 24, &is_cancelled) {
        return None;
    }
    let tmdb_rows = combined.split_off(tmdb_offset);
    let mut poster_updates = HashMap::new();
    for (original, updated) in core_hits.iter().zip(combined) {
        if original.poster_path != updated.poster_path || original.rating != updated.rating {
            poster_updates.insert(
                original.id.clone(),
                SearchPosterUpdate {
                    poster_path: updated.poster_path,
                    rating: updated.rating,
                },
            );
        }
    }
    Some(SearchEnrichment {
        tmdb_rows,
        poster_updates,
    })
}

fn collect_tmdb_search_refs(
    ctx: &ProfileContext,
    structured: &query_translation::StructuredQuery,
    query: &str,
    safe_filter: bool,
    cancelled: &dyn Fn() -> bool,
) -> Option<(Vec<MediaRef>, HashMap<String, String>)> {
    let mut tmdb_refs: Vec<MediaRef> = Vec::new();
    let mut pending: HashMap<String, String> = HashMap::new();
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
            if cancelled() {
                return None;
            }
            for title in
                metadata_service::search_with_year(ctx, text.as_str(), kind.tmdb_media_type(), year)
            {
                if cancelled() {
                    return None;
                }
                push_tmdb_ref(&title, &mut tmdb_refs, &mut pending);
            }
        }
        for person in &structured.person_terms {
            if cancelled() {
                return None;
            }
            for title in metadata_service::search_person(ctx, person) {
                if cancelled() {
                    return None;
                }
                push_tmdb_ref(&title, &mut tmdb_refs, &mut pending);
            }
        }
        tmdb_refs.retain(|media| structured.tmdb_passes(media));
    }
    visibility_service::retain_visible_media_refs(&mut tmdb_refs, visibility_policy(safe_filter));
    pending.retain(|id, _| tmdb_refs.iter().any(|media| media.id == *id));
    Some((tmdb_refs, pending))
}

fn push_tmdb_ref(
    title: &metadata_service::TmdbTitle,
    refs: &mut Vec<MediaRef>,
    pending: &mut HashMap<String, String>,
) {
    let cached = title
        .poster_url
        .as_deref()
        .and_then(artwork_service::cached);
    let media = MediaRef::from_tmdb(title, cached, None);
    if media.poster_path.is_none()
        && let Some(url) = title.poster_url.as_deref()
    {
        pending.insert(media.id.clone(), url.to_string());
    }
    refs.push(media);
}

fn search_title_key(
    media: &MediaRef,
) -> (String, Option<i64>, library_service::DuplicateKindFamily) {
    let cleaned = library_service::clean_title_for_lookup(&media.title);
    let mut normalized = playr::backend::normalize(&cleaned);
    if normalized.is_empty() {
        normalized = playr::backend::normalize(&media.title);
    }
    if let Some(label) = &media.episode_label {
        normalized.push(' ');
        normalized.push_str(&playr::backend::normalize(label));
    }
    (
        normalized,
        media.year,
        library_service::DuplicateKindFamily::from_media(media),
    )
}

pub(super) fn filter_new_tmdb_rows(
    existing: &[MediaRef],
    incoming: Vec<MediaRef>,
) -> Vec<MediaRef> {
    let mut seen_ids: HashSet<String> =
        existing.iter().map(catalog_service::effective_id).collect();
    let seen_core: Vec<(String, Option<i64>, library_service::DuplicateKindFamily)> =
        existing.iter().map(search_title_key).collect();
    let mut kept = Vec::new();
    for media in incoming {
        if !seen_ids.insert(catalog_service::effective_id(&media)) {
            continue;
        }
        let (title, year, family) = search_title_key(&media);
        let duplicate = seen_core
            .iter()
            .any(|(seen_title, seen_year, seen_family)| {
                *seen_family == family
                    && *seen_title == title
                    && (*seen_year == year || seen_year.is_none() || year.is_none())
            });
        if duplicate {
            continue;
        }
        kept.push(media);
    }
    kept
}

pub(crate) fn enrich_posters(ctx: &ProfileContext, hits: &mut [MediaRef], budget: usize) {
    let _ = enrich_posters_in_place(ctx, hits, budget, &|| false);
}

fn enrich_posters_in_place(
    ctx: &ProfileContext,
    hits: &mut [MediaRef],
    budget: usize,
    cancelled: &dyn Fn() -> bool,
) -> bool {
    enrich_posters_with(
        hits,
        budget,
        cancelled,
        &mut |query, year, kind| lookup_remote_poster_with(ctx, query, year, kind, cancelled),
        &mut |url| artwork_service::fetch_with_cancel(ctx, url, cancelled),
    )
}

pub(super) type PosterLookup<'a> =
    &'a mut dyn FnMut(&str, Option<i64>, &str) -> Option<(String, f64)>;
pub(super) type PosterFetch<'a> = &'a mut dyn FnMut(&str) -> Option<PathBuf>;

pub(super) fn enrich_posters_with(
    hits: &mut [MediaRef],
    budget: usize,
    cancelled: &dyn Fn() -> bool,
    lookup: PosterLookup<'_>,
    fetch: PosterFetch<'_>,
) -> bool {
    let mut remaining = budget;
    let mut cache: HashMap<String, Option<(String, f64)>> = HashMap::new();
    for hit in hits.iter_mut() {
        if cancelled() {
            return false;
        }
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
        let query = clean_display_title(&hit.title);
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
            let found = lookup(&query, hit.year, kind);
            if cancelled() {
                return false;
            }
            cache.insert(key, found.clone());
            found
        };
        if let Some((url, rating)) = resolved {
            if cancelled() {
                return false;
            }
            let path = fetch(&url);
            if cancelled() {
                return false;
            }
            hit.poster_path = path;
            if hit.rating.is_none() && rating > 0.0 {
                hit.rating = Some(rating);
            }
        }
    }
    true
}

pub(crate) fn exact_tmdb_poster<'a>(
    results: &'a [metadata_service::TmdbTitle],
    query: &str,
    year: Option<i64>,
    kind: &str,
) -> Option<&'a metadata_service::TmdbTitle> {
    results.iter().find(|title| {
        title.poster_url.is_some() && metadata_service::title_matches(title, query, year, kind)
    })
}

fn lookup_remote_poster_with(
    ctx: &ProfileContext,
    query: &str,
    year: Option<i64>,
    kind: &str,
    cancelled: &dyn Fn() -> bool,
) -> Option<(String, f64)> {
    if cancelled() {
        return None;
    }
    if metadata_service::has_api_key(ctx) {
        let results = metadata_service::search(ctx, query, kind);
        if cancelled() {
            return None;
        }
        if let Some(title) = exact_tmdb_poster(&results, query, year, kind)
            && let Some(url) = &title.poster_url
        {
            return Some((url.clone(), title.rating));
        }
    }
    if cancelled() {
        return None;
    }
    if kind == "tv" {
        let url = episode_service::show_poster_url(query);
        if cancelled() {
            return None;
        }
        if let Some(url) = url {
            return Some((url, 0.0));
        }
    }
    if cancelled() {
        return None;
    }
    metadata_service::wikipedia_poster_url_with_cancel(query, year, kind, cancelled)
        .map(|url| (url, 0.0))
}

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
