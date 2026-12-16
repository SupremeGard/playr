use std::time::Instant;

use tracing::debug;

use super::super::super::ProfileContext;
use super::cache::{
    CacheKey, CacheRequest, LIST_TTL, api_key, get_json, key_fingerprint, list_cache, with_api_key,
};
use super::model::{
    API_BASE, TmdbPage, TmdbTitle, normalize_media_type, normalize_page, parse_page,
    parse_person_results, parse_results,
};
use crate::search::percent_encode;

/// Search TMDB for `query` within `media_type` (`movie` or `tv`; `series`
/// is accepted as an alias for `tv`).
///
/// Blocking network work — call from a background executor. Results are
/// cached in memory for `LIST_TTL`; a failed refetch serves the stale
/// cached list when one exists. Returns an empty vec when no API key is
/// configured, the media type or query is unusable, or the request fails
/// with nothing cached.
#[must_use]
pub(crate) fn search(ctx: &ProfileContext, query: &str, media_type: &str) -> Vec<TmdbTitle> {
    search_with_year(ctx, query, media_type, None)
}

/// [`search`] with an optional single-year filter (issue #64): `year`
/// rides TMDB's own year parameter (see `search_url`) and is part of
/// the cache key, so a year-filtered search never serves an unfiltered
/// cache entry. `None` is exactly [`search`].
#[must_use]
pub(crate) fn search_with_year(
    ctx: &ProfileContext,
    query: &str,
    media_type: &str,
    year: Option<i64>,
) -> Vec<TmdbTitle> {
    let Some(kind) = normalize_media_type(media_type) else {
        debug!(
            media_type,
            "metadata: ignoring search for unknown media type"
        );
        return Vec::new();
    };
    if query.trim().is_empty() {
        return Vec::new();
    }
    let Some(key) = api_key(ctx) else {
        debug!("metadata: no TMDB API key configured; search skipped");
        return Vec::new();
    };
    let url = search_url(kind, query, year, &key);
    // Cache the parsed (post-adult-filter) list only; a `None` from
    // `get_json` is a fetch failure, so the cache serves any stale entry
    // instead and `unwrap_or_default` keeps the empty-on-failure contract.
    list_cache()
        .get(
            CacheRequest {
                key: CacheKey::Search {
                    media_type: kind,
                    query: query.trim().to_string(),
                    year,
                },
                now: Instant::now(),
                ttl: LIST_TTL,
                fingerprint: key_fingerprint(&key),
            },
            || {
                get_json(&url).map(|value| TmdbPage {
                    titles: parse_results(&value, kind),
                    page: 1,
                    total_pages: 1,
                })
            },
        )
        .map_or_else(Vec::new, |page| page.titles)
}

/// URL for the title-search endpoint (issue #64): `year` adds TMDB's
/// year filter (`year=` for movies, `first_air_date_year=` for TV)
/// when set, and is omitted entirely otherwise so [`search`] URLs are
/// byte-identical to before. `kind` is the normalised `movie`/`tv`.
/// Pure.
fn search_url(kind: &str, query: &str, year: Option<i64>, key: &str) -> String {
    let mut url = format!(
        "{API_BASE}/search/{kind}?query={}&include_adult=false",
        percent_encode(query.trim(), false)
    );
    if let Some(year) = year {
        let param = if kind == "movie" {
            "year"
        } else {
            "first_air_date_year"
        };
        url.push('&');
        url.push_str(param);
        url.push('=');
        url.push_str(&year.to_string());
    }
    url.push_str("&page=1");
    with_api_key(&url, key)
}

/// URL for the person-search endpoint (issue #64), with the API key
/// appended via [`with_api_key`]. Pure.
fn person_search_url(name: &str, key: &str) -> String {
    let base = format!(
        "{API_BASE}/search/person?query={}&include_adult=false&page=1",
        percent_encode(name.trim(), false)
    );
    with_api_key(&base, key)
}

/// Search TMDB people by name and return their `known_for` titles
/// (issue #64), flattened via `parse_person_results` (adult-filtered
/// at parse time, like every other TMDB path).
///
/// Blocking network work — call from a background executor. Cached in
/// the shared list cache for `LIST_TTL` under the person query; a
/// failed refetch serves the stale cached list when one exists.
/// Returns an empty vec when no API key is configured, the name is
/// blank, or the request fails with nothing cached — the honest
/// degradation when TMDB is unavailable (callers surface local hits
/// and title search only).
#[must_use]
pub(crate) fn search_person(ctx: &ProfileContext, name: &str) -> Vec<TmdbTitle> {
    if name.trim().is_empty() {
        return Vec::new();
    }
    let Some(key) = api_key(ctx) else {
        debug!("metadata: no TMDB API key configured; person search skipped");
        return Vec::new();
    };
    let url = person_search_url(name, &key);
    list_cache()
        .get(
            CacheRequest {
                key: CacheKey::PersonSearch {
                    query: name.trim().to_string(),
                },
                now: Instant::now(),
                ttl: LIST_TTL,
                fingerprint: key_fingerprint(&key),
            },
            || {
                get_json(&url).map(|value| TmdbPage {
                    titles: parse_person_results(&value),
                    page: 1,
                    total_pages: 1,
                })
            },
        )
        .map_or_else(Vec::new, |page| page.titles)
}

/// URL for the trending endpoint for an already-normalised `kind`
/// (`movie` / `tv`) and 1-based `page`, with the API key appended via
/// [`with_api_key`]. Pure.
fn trending_url(kind: &str, key: &str, page: u32) -> String {
    let base = format!(
        "{API_BASE}/trending/{kind}/day?page={}",
        normalize_page(page)
    );
    with_api_key(&base, key)
}

/// Today's trending titles, page 1 (the historical Home behaviour).
/// See [`trending_page`].
#[must_use]
pub(crate) fn trending(ctx: &ProfileContext, media_type: &str) -> Vec<TmdbTitle> {
    trending_page(ctx, media_type, 1).map_or_else(Vec::new, |page| page.titles)
}

/// One 1-based page of today's trending titles for `media_type`
/// (`movie` or `tv`; `series` is accepted as an alias for `tv`; `page`
/// 0 clamps to 1), with the server-reported `total_pages`.
///
/// Blocking network work — call from a background executor. Cached per
/// (media type, page) for `LIST_TTL`; a failed refetch serves the
/// stale cached page when one exists. Returns `None` — distinct from a
/// genuinely empty page — when no API key is configured, the media type
/// is unusable, or the request fails with nothing cached, so callers
/// doing "load more" can keep their existing items and offer a retry.
#[must_use]
pub(crate) fn trending_page(ctx: &ProfileContext, media_type: &str, page: u32) -> Option<TmdbPage> {
    let Some(kind) = normalize_media_type(media_type) else {
        debug!(
            media_type,
            "metadata: ignoring trending for unknown media type"
        );
        return None;
    };
    let Some(key) = api_key(ctx) else {
        debug!("metadata: no TMDB API key configured; trending skipped");
        return None;
    };
    let page = normalize_page(page);
    let url = trending_url(kind, &key, page);
    list_cache().get(
        CacheRequest {
            key: CacheKey::Trending {
                media_type: kind,
                page,
            },
            now: Instant::now(),
            ttl: LIST_TTL,
            fingerprint: key_fingerprint(&key),
        },
        || get_json(&url).map(|value| parse_page(&value, kind)),
    )
}

/// URL for the popular-titles endpoint for an already-normalised `kind`
/// (`movie` / `tv`) and 1-based `page`, with the API key appended via
/// [`with_api_key`]. Pure.
fn popular_url(kind: &str, key: &str, page: u32) -> String {
    let base = format!("{API_BASE}/{kind}/popular?page={}", normalize_page(page));
    with_api_key(&base, key)
}

/// Popular titles, page 1 (the historical Home behaviour).
/// See [`popular_page`].
#[must_use]
pub(crate) fn popular(ctx: &ProfileContext, media_type: &str) -> Vec<TmdbTitle> {
    popular_page(ctx, media_type, 1).map_or_else(Vec::new, |page| page.titles)
}

/// One 1-based page of popular titles for `media_type` (`movie` or
/// `tv`; `series` is accepted as an alias for `tv`; `page` 0 clamps to
/// 1), with the server-reported `total_pages`.
///
/// Blocking network work — call from a background executor. Cached per
/// (media type, page) for `LIST_TTL`; a failed refetch serves the
/// stale cached page when one exists. Returns `None` — distinct from a
/// genuinely empty page — when no API key is configured, the media type
/// is unusable, or the request fails with nothing cached, so callers
/// doing "load more" can keep their existing items and offer a retry.
#[must_use]
pub(crate) fn popular_page(ctx: &ProfileContext, media_type: &str, page: u32) -> Option<TmdbPage> {
    let Some(kind) = normalize_media_type(media_type) else {
        debug!(
            media_type,
            "metadata: ignoring popular for unknown media type"
        );
        return None;
    };
    let Some(key) = api_key(ctx) else {
        debug!("metadata: no TMDB API key configured; popular skipped");
        return None;
    };
    let page = normalize_page(page);
    let url = popular_url(kind, &key, page);
    list_cache().get(
        CacheRequest {
            key: CacheKey::Popular {
                media_type: kind,
                page,
            },
            now: Instant::now(),
            ttl: LIST_TTL,
            fingerprint: key_fingerprint(&key),
        },
        || get_json(&url).map(|value| parse_page(&value, kind)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_url_adds_the_year_filter_per_kind() {
        // Movie: `year=`; TV: `first_air_date_year=`; none: no year param.
        let movie = search_url("movie", "Dune", Some(2021), "KEY");
        assert!(movie.contains("year=2021"), "{movie}");
        assert!(movie.contains("/search/movie?query=Dune"), "{movie}");
        let tv = search_url("tv", "Dune", Some(2021), "KEY");
        assert!(tv.contains("first_air_date_year=2021"), "{tv}");
        assert!(tv.contains("/search/tv?query=Dune"), "{tv}");
        let plain = search_url("movie", "Dune", None, "KEY");
        assert!(!plain.contains("year="), "{plain}");
        assert_eq!(
            plain,
            "https://api.themoviedb.org/3/search/movie?query=Dune&include_adult=false&page=1&api_key=KEY"
        );
    }

    #[test]
    fn person_search_url_builds_expected_endpoint() {
        let url = person_search_url("Timothee Chalamet", "KEY");
        assert!(
            url.starts_with("https://api.themoviedb.org/3/search/person?query=Timothee%20Chalamet"),
            "{url}"
        );
        assert!(url.contains("include_adult=false"), "{url}");
        assert!(url.contains("&api_key=KEY"), "{url}");
    }

    #[test]
    fn popular_url_builds_expected_endpoint() {
        assert_eq!(
            popular_url("movie", "KEY", 1),
            "https://api.themoviedb.org/3/movie/popular?page=1&api_key=KEY"
        );
        assert_eq!(
            popular_url("tv", "KEY", 1),
            "https://api.themoviedb.org/3/tv/popular?page=1&api_key=KEY"
        );
    }

    #[test]
    fn paged_urls_carry_page_param_and_popular_page1_shape() {
        assert_eq!(
            popular_url("movie", "KEY", 1),
            "https://api.themoviedb.org/3/movie/popular?page=1&api_key=KEY"
        );
        assert_eq!(
            popular_url("tv", "KEY", 3),
            "https://api.themoviedb.org/3/tv/popular?page=3&api_key=KEY"
        );
        assert_eq!(
            trending_url("movie", "KEY", 2),
            "https://api.themoviedb.org/3/trending/movie/day?page=2&api_key=KEY"
        );
        // Page 0 is clamped to TMDB's 1-based first page.
        assert_eq!(
            trending_url("tv", "KEY", 0),
            "https://api.themoviedb.org/3/trending/tv/day?page=1&api_key=KEY"
        );
    }
}
