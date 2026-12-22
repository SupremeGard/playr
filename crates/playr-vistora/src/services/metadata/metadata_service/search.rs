use std::time::Instant;

use tracing::debug;

use super::super::super::ProfileContext;
use super::cache::{
    CacheKey, CacheRequest, LIST_TTL, api_key, get_json, key_fingerprint, list_cache, with_api_key,
};
use super::details::details;
use super::model::{
    TmdbPage, TmdbTitle, api_base, normalize_media_type, normalize_page, parse_page,
    parse_person_results, parse_results,
};
use playr::backend::search::percent_encode;

#[must_use]
pub(crate) fn search(ctx: &ProfileContext, query: &str, media_type: &str) -> Vec<TmdbTitle> {
    search_with_year(ctx, query, media_type, None)
}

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

#[must_use]
pub(crate) fn title_matches(
    title: &TmdbTitle,
    query: &str,
    year: Option<i64>,
    media_type: &str,
) -> bool {
    let Some(wanted_kind) = normalize_media_type(media_type) else {
        return false;
    };
    let wanted_title = playr::backend::normalize(query);
    if wanted_title.is_empty() {
        return false;
    }
    normalize_media_type(&title.media_type) == Some(wanted_kind)
        && playr::backend::normalize(&title.title) == wanted_title
        && match (year, title.year) {
            (Some(want), Some(got)) => want == got,
            _ => true,
        }
}

#[must_use]
pub(crate) fn exact_title<'a>(
    results: &'a [TmdbTitle],
    query: &str,
    year: Option<i64>,
    media_type: &str,
) -> Option<&'a TmdbTitle> {
    results
        .iter()
        .find(|title| title.poster_url.is_some() && title_matches(title, query, year, media_type))
        .or_else(|| {
            results
                .iter()
                .find(|title| title_matches(title, query, year, media_type))
        })
}

#[must_use]
pub(crate) fn details_for_title(
    ctx: &ProfileContext,
    query: &str,
    year: Option<i64>,
    media_type: &str,
) -> Option<TmdbTitle> {
    let kind = normalize_media_type(media_type)?;
    let results = search(ctx, query, kind);
    let matched = exact_title(&results, query, year, kind)?;
    Some(details(ctx, kind, matched.id).unwrap_or_else(|| matched.clone()))
}

fn search_url(kind: &str, query: &str, year: Option<i64>, key: &str) -> String {
    let base = api_base();
    let mut url = format!(
        "{base}/search/{kind}?query={}&include_adult=false",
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

fn person_search_url(name: &str, key: &str) -> String {
    let api = api_base();
    let base = format!(
        "{api}/search/person?query={}&include_adult=false&page=1",
        percent_encode(name.trim(), false)
    );
    with_api_key(&base, key)
}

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

fn trending_url(kind: &str, key: &str, page: u32) -> String {
    let api = api_base();
    let base = format!("{api}/trending/{kind}/day?page={}", normalize_page(page));
    with_api_key(&base, key)
}

#[must_use]
pub(crate) fn trending(ctx: &ProfileContext, media_type: &str) -> Vec<TmdbTitle> {
    trending_page(ctx, media_type, 1).map_or_else(Vec::new, |page| page.titles)
}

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

fn popular_url(kind: &str, key: &str, page: u32) -> String {
    let api = api_base();
    let base = format!("{api}/{kind}/popular?page={}", normalize_page(page));
    with_api_key(&base, key)
}

#[must_use]
pub(crate) fn popular(ctx: &ProfileContext, media_type: &str) -> Vec<TmdbTitle> {
    popular_page(ctx, media_type, 1).map_or_else(Vec::new, |page| page.titles)
}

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
        assert_eq!(
            trending_url("tv", "KEY", 0),
            "https://api.themoviedb.org/3/trending/tv/day?page=1&api_key=KEY"
        );
    }

    fn tmdb_fixture(
        id: i64,
        media_type: &str,
        title: &str,
        year: Option<i64>,
        poster: Option<&str>,
    ) -> TmdbTitle {
        TmdbTitle {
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
    }

    #[test]
    fn exact_title_prefers_poster_match_and_rejects_wrong_kind_year_or_title() {
        let results = vec![
            tmdb_fixture(1, "tv", "Wrong Show", Some(2003), Some("wrong.jpg")),
            tmdb_fixture(2, "movie", "The O.C.", Some(2003), Some("movie.jpg")),
            tmdb_fixture(3, "tv", "The O.C.", Some(1999), Some("year.jpg")),
            tmdb_fixture(4, "tv", "The O.C.", Some(2003), None),
            tmdb_fixture(5, "series", "the o c", Some(2003), Some("exact.jpg")),
        ];
        let picked =
            exact_title(&results, "The O.C.", Some(2003), "tv").expect("exact clean-title match");
        assert_eq!(picked.id, 5);
        assert!(
            exact_title(&results[..4], "The O.C.", Some(2003), "tv")
                .is_some_and(|title| title.id == 4),
            "poster-less exact match still supports details enrichment"
        );
        assert!(exact_title(&results[..3], "The O.C.", Some(2003), "tv").is_none());
        assert!(exact_title(&results, "The O.C.", Some(2003), "movie").is_some());
        assert!(exact_title(&results, "  ", Some(2003), "tv").is_none());
        let undated = vec![tmdb_fixture(6, "tv", "The O.C.", None, None)];
        assert_eq!(
            exact_title(&undated, "The O.C.", Some(2003), "tv").map(|title| title.id),
            Some(6)
        );
    }
}
