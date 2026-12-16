use serde_json::Value;

pub(super) const API_BASE: &str = "https://api.themoviedb.org/3";
/// Poster image base (w500).
pub(super) const POSTER_BASE: &str = "https://image.tmdb.org/t/p/w500";
/// Backdrop image base (w780).
pub(super) const BACKDROP_BASE: &str = "https://image.tmdb.org/t/p/w780";
/// Maximum number of top-billed cast names kept on a [`TmdbTitle`].
const MAX_CAST_NAMES: usize = 10;

// ---------------------------------------------------------------------------
// DTO
// ---------------------------------------------------------------------------

/// One TMDB movie or TV title as the UI sees it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TmdbTitle {
    /// TMDB id (unique within `media_type`).
    pub id: i64,
    /// `movie` or `tv` (the `series` alias is normalised to `tv`).
    pub media_type: String,
    /// Display title (`title` for movies, `name` for TV).
    pub title: String,
    /// Release / first-air year, when TMDB reports a usable date.
    pub year: Option<i64>,
    /// Synopsis, empty when TMDB has none.
    pub overview: String,
    /// Absolute poster URL (w500), `None` when TMDB has no poster path.
    pub poster_url: Option<String>,
    /// Absolute backdrop URL (w780), `None` when TMDB has no backdrop path.
    pub backdrop_url: Option<String>,
    /// `vote_average`, or `0.0` when absent.
    pub rating: f64,
    /// TMDB genre ids (see [`genre_name`]).
    pub genre_ids: Vec<i64>,
    /// Top-billed cast names (up to 10), empty when unknown.
    pub cast: Vec<String>,
}

/// One page of a TMDB list response (issue #37): the parsed titles plus
/// the server-reported paging fields. `page`/`total_pages` are TMDB's
/// 1-based values; when the payload omits them, `page` defaults to 1 and
/// `total_pages` to that page, so [`TmdbPage::has_next`] is false rather
/// than paging blindly. Titles are already adult-filtered at parse time
/// ([`parse_title`] rejects `adult == true`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TmdbPage {
    /// Parsed (non-adult) titles on this page, in server order.
    pub titles: Vec<TmdbTitle>,
    /// 1-based page number this payload reports (1 when absent).
    pub page: u32,
    /// Total pages the server reports for this list (the fetched page
    /// when absent).
    pub total_pages: u32,
}

impl TmdbPage {
    /// Whether a further page exists after this one.
    #[must_use]
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "used only by this module's unit tests")
    )]
    pub const fn has_next(&self) -> bool {
        self.page < self.total_pages
    }
}

// ---------------------------------------------------------------------------
// Pure parsing (unit-testable, no network)
// ---------------------------------------------------------------------------

/// Normalise a caller-supplied media type to TMDB's `movie` / `tv`.
///
/// Accepts `movie`, `tv` and the UI's `series` alias (case-insensitive,
/// surrounding whitespace ignored). Anything else is `None`.
pub(super) fn normalize_media_type(media_type: &str) -> Option<&'static str> {
    match media_type.trim().to_ascii_lowercase().as_str() {
        "movie" => Some("movie"),
        "tv" | "series" => Some("tv"),
        _ => None,
    }
}

/// Integer id from a JSON value (`id` / genre ids arrive as numbers,
/// occasionally as unsigned or numeric strings in fixtures).
fn json_i64(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_u64().and_then(|number| i64::try_from(number).ok()))
        .or_else(|| {
            value
                .as_str()
                .and_then(|text| text.trim().parse::<i64>().ok())
        })
}

/// First non-empty string among `value[key]` for `keys`, in order.
fn first_non_empty_str<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .filter_map(|key| value.get(*key))
        .filter_map(Value::as_str)
        .map(str::trim)
        .find(|text| !text.is_empty())
}

/// Join an image base with a TMDB image path (`/abc.jpg`); `None` when the
/// path is absent, null, or empty.
fn image_url(path: Option<&Value>, base: &str) -> Option<String> {
    let path = path.and_then(Value::as_str)?.trim();
    if path.is_empty() {
        return None;
    }
    if path.starts_with('/') {
        Some(format!("{base}{path}"))
    } else {
        Some(format!("{base}/{path}"))
    }
}

/// Release year from the leading `YYYY` of a TMDB date field.
fn parse_year(value: &Value, media_type: &str) -> Option<i64> {
    let keys: [&str; 2] = if media_type == "tv" {
        ["first_air_date", "release_date"]
    } else {
        ["release_date", "first_air_date"]
    };
    for key in keys {
        let Some(text) = value.get(key).and_then(Value::as_str) else {
            continue;
        };
        let prefix: String = text.trim().chars().take(4).collect();
        if prefix.chars().count() == 4 && prefix.chars().all(|ch| ch.is_ascii_digit()) {
            if let Ok(year) = prefix.parse::<i64>() {
                return Some(year);
            }
        }
    }
    None
}

/// Genre ids from `genre_ids` (search/trending), falling back to the
/// `genres[].id` objects a details payload carries.
fn parse_genre_ids(value: &Value) -> Vec<i64> {
    let mut ids: Vec<i64> = value
        .get("genre_ids")
        .and_then(Value::as_array)
        .map_or_default(|items| items.iter().filter_map(json_i64).collect());
    if ids.is_empty() {
        if let Some(genres) = value.get("genres").and_then(Value::as_array) {
            ids = genres
                .iter()
                .filter_map(|genre| genre.get("id"))
                .filter_map(json_i64)
                .collect();
        }
    }
    ids
}

/// Top-billed cast names from a details payload's `credits.cast[]`, sorted
/// by `order` ascending (entries without an `order` go last, keeping their
/// relative order), capped at [`MAX_CAST_NAMES`]. Entries without a
/// non-empty `name` are skipped; a payload with no usable credits yields an
/// empty vec.
fn parse_cast(value: &Value) -> Vec<String> {
    let Some(entries) = value
        .get("credits")
        .and_then(|credits| credits.get("cast"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut cast: Vec<(Option<i64>, String)> = entries
        .iter()
        .filter_map(|entry| {
            let name = entry.get("name").and_then(Value::as_str)?.trim();
            if name.is_empty() {
                return None;
            }
            Some((entry.get("order").and_then(json_i64), name.to_string()))
        })
        .collect();
    // `sort_by_key` is stable, so equal keys (including two missing
    // orders) keep their payload order.
    cast.sort_by_key(|(order, _name)| (order.is_none(), *order));
    cast.truncate(MAX_CAST_NAMES);
    cast.into_iter().map(|(_order, name)| name).collect()
}

/// Parse one TMDB movie/TV JSON object into a [`TmdbTitle`]. Pure: no
/// network, no environment.
///
/// `media_type` is the caller's media type (`movie`, `tv`, or the alias
/// `series`); when it is unrecognised, a `media_type` field on the payload
/// itself (trending `all` results) is honoured. Returns `None` when there
/// is no usable id, no display title, or no recognisable media type.
///
/// Adult blocking is strict: a payload with `adult == true` is rejected
/// (`None`) here, whatever the caller asked for (see
/// `crate::moderation`); a missing or `false` flag parses normally.
///
/// Field rules: title from `title`/`name` (plus `original_*` fallbacks),
/// year from the leading digits of `release_date` / `first_air_date`,
/// `rating` from `vote_average` (`0.0` when absent), poster/backdrop URLs
/// prefixed with the w500/w780 image bases (`None` on a null path), genre
/// ids from `genre_ids` or a details payload's `genres[].id`, and cast
/// names from a details payload's `credits.cast[]` (empty when absent).
#[must_use]
pub(crate) fn parse_title(value: &Value, media_type: &str) -> Option<TmdbTitle> {
    // Strict moderation: TMDB's own adult flag is authoritative here.
    if value.get("adult").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let kind = normalize_media_type(media_type).or_else(|| {
        value
            .get("media_type")
            .and_then(Value::as_str)
            .and_then(normalize_media_type)
    })?;
    let id = json_i64(value.get("id")?)?;
    let title_keys: [&str; 4] = if kind == "tv" {
        ["name", "title", "original_name", "original_title"]
    } else {
        ["title", "name", "original_title", "original_name"]
    };
    let title = first_non_empty_str(value, &title_keys)?.to_string();
    Some(TmdbTitle {
        id,
        media_type: kind.to_string(),
        title,
        year: parse_year(value, kind),
        overview: value
            .get("overview")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        poster_url: image_url(value.get("poster_path"), POSTER_BASE),
        backdrop_url: image_url(value.get("backdrop_path"), BACKDROP_BASE),
        rating: value
            .get("vote_average")
            .and_then(Value::as_f64)
            .unwrap_or(0.0),
        genre_ids: parse_genre_ids(value),
        cast: parse_cast(value),
    })
}

/// TMDB pages are 1-based; clamp a caller-supplied 0 to the first page.
pub(super) const fn normalize_page(page: u32) -> u32 {
    if page == 0 {
        1
    } else {
        page
    }
}

/// Parse a TMDB list payload into one [`TmdbPage`]: titles via
/// [`parse_results`] (adult-filtered), `page`/`total_pages` from the
/// payload when present. Missing/invalid `page` defaults to 1 and
/// missing/invalid `total_pages` defaults to the page itself, so
/// pagination stops instead of looping on an unpaged payload. Pure.
pub(super) fn parse_page(value: &Value, media_type: &str) -> TmdbPage {
    let page = value
        .get("page")
        .and_then(json_i64)
        .and_then(|page| u32::try_from(page).ok())
        .map_or(1, normalize_page);
    let total_pages = value
        .get("total_pages")
        .and_then(json_i64)
        .and_then(|total| u32::try_from(total).ok())
        .filter(|total| *total >= page)
        .unwrap_or(page);
    TmdbPage {
        titles: parse_results(value, media_type),
        page,
        total_pages,
    }
}

/// Parse a `/search/person` payload (issue #64): every person's
/// `known_for` titles, flattened in payload order and deduplicated by
/// (media type, id). Each title goes through [`parse_title`] with an
/// unrecognised caller media type, so its media type comes from the
/// payload itself — and the parse-time adult rejection applies to
/// person results exactly as to title search. Pure.
pub(super) fn parse_person_results(value: &Value) -> Vec<TmdbTitle> {
    let mut titles: Vec<TmdbTitle> = Vec::new();
    let Some(people) = value.get("results").and_then(Value::as_array) else {
        return titles;
    };
    for person in people {
        let Some(known_for) = person.get("known_for").and_then(Value::as_array) else {
            continue;
        };
        for item in known_for {
            let Some(title) = parse_title(item, "") else {
                continue;
            };
            if !titles
                .iter()
                .any(|kept| kept.media_type == title.media_type && kept.id == title.id)
            {
                titles.push(title);
            }
        }
    }
    titles
}

/// Parse a TMDB list payload (`results` array) into titles.
pub(super) fn parse_results(value: &Value, media_type: &str) -> Vec<TmdbTitle> {
    value
        .get("results")
        .and_then(Value::as_array)
        .map_or_default(|items| {
            items
                .iter()
                .filter_map(|item| parse_title(item, media_type))
                .collect()
        })
}

// ---------------------------------------------------------------------------
// Genres
// ---------------------------------------------------------------------------

/// Display name for a TMDB genre id, or `None` when unknown.
///
/// `media_type` (`movie` / `tv` / `series`) prefers the type-specific table
/// for ids whose name differs by type; the combined movie+TV table is the
/// fallback, so an id valid in either catalogue resolves. Unknown ids —
/// including an unrecognised `media_type` with an unknown id — are `None`.
#[must_use]
pub(crate) fn genre_name(id: i64, media_type: &str) -> Option<&'static str> {
    let kind = normalize_media_type(media_type);
    match (kind, id) {
        // Ids whose TMDB name exists only in one catalogue.
        (Some("tv"), 10759) => Some("Action & Adventure"),
        (Some("tv"), 10765) => Some("Sci-Fi & Fantasy"),
        (Some("tv"), 10768) => Some("War & Politics"),
        (Some("movie"), 878) => Some("Science Fiction"),
        (Some("movie"), 10770) => Some("TV Movie"),
        _ => combined_genre_name(id),
    }
}

/// Combined TMDB genre table (movie ids and TV ids; shared ids carry the
/// same name in both catalogues).
const fn combined_genre_name(id: i64) -> Option<&'static str> {
    Some(match id {
        28 => "Action",
        12 => "Adventure",
        16 => "Animation",
        35 => "Comedy",
        80 => "Crime",
        99 => "Documentary",
        18 => "Drama",
        10751 => "Family",
        14 => "Fantasy",
        36 => "History",
        27 => "Horror",
        10762 => "Kids",
        10402 => "Music",
        9648 => "Mystery",
        10763 => "News",
        10764 => "Reality",
        10749 => "Romance",
        10766 => "Soap",
        10767 => "Talk",
        53 => "Thriller",
        37 => "Western",
        10752 => "War",
        // Type-specific ids, reachable regardless of the caller's type.
        878 => "Science Fiction",
        10759 => "Action & Adventure",
        10765 => "Sci-Fi & Fantasy",
        10768 => "War & Politics",
        10770 => "TV Movie",
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// Network (blocking: call from a background executor)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn parse_full_movie() {
        let value = json!({
            "id": 27205,
            "title": "Inception",
            "release_date": "2010-07-15",
            "overview": "A thief who steals corporate secrets.",
            "poster_path": "/9gk7adHYeDvHkCSEqAvQNLV5Uge.jpg",
            "backdrop_path": "/s3TBrRGB1iav7gFOCNx3H31MoES.jpg",
            "vote_average": 8.364,
            "genre_ids": [28, 878, 12]
        });
        let parsed = parse_title(&value, "movie").expect("full movie parses");
        assert_eq!(parsed.id, 27205);
        assert_eq!(parsed.media_type, "movie");
        assert_eq!(parsed.title, "Inception");
        assert_eq!(parsed.year, Some(2010));
        assert_eq!(parsed.overview, "A thief who steals corporate secrets.");
        assert_eq!(
            parsed.poster_url.as_deref(),
            Some("https://image.tmdb.org/t/p/w500/9gk7adHYeDvHkCSEqAvQNLV5Uge.jpg")
        );
        assert_eq!(
            parsed.backdrop_url.as_deref(),
            Some("https://image.tmdb.org/t/p/w780/s3TBrRGB1iav7gFOCNx3H31MoES.jpg")
        );
        assert!((parsed.rating - 8.364).abs() < f64::EPSILON);
        assert_eq!(parsed.genre_ids, vec![28, 878, 12]);
    }

    #[test]
    fn parse_tv_uses_name_and_first_air_date() {
        let value = json!({
            "id": 1399,
            "name": "Game of Thrones",
            "first_air_date": "2011-04-17",
            "overview": "",
            "poster_path": null,
            "backdrop_path": "/suopoADq0k8YZr7dQX8bD5J9M8L.jpg",
            "genre_ids": [10765, 18]
        });
        // The `series` alias normalises to `tv`.
        let parsed = parse_title(&value, "series").expect("tv parses");
        assert_eq!(parsed.media_type, "tv");
        assert_eq!(parsed.title, "Game of Thrones");
        assert_eq!(parsed.year, Some(2011));
        assert_eq!(parsed.poster_url, None);
        assert_eq!(
            parsed.backdrop_url.as_deref(),
            Some("https://image.tmdb.org/t/p/w780/suopoADq0k8YZr7dQX8bD5J9M8L.jpg")
        );
        // Absent vote_average defaults to 0.0.
        assert_eq!(parsed.rating, 0.0);
    }

    #[test]
    fn parse_null_images_and_missing_fields_default() {
        let value = json!({
            "id": 42,
            "title": "Minimal",
            "poster_path": null,
            "backdrop_path": null
        });
        let parsed = parse_title(&value, "movie").expect("minimal movie parses");
        assert_eq!(parsed.year, None);
        assert_eq!(parsed.overview, "");
        assert_eq!(parsed.poster_url, None);
        assert_eq!(parsed.backdrop_url, None);
        assert_eq!(parsed.rating, 0.0);
        assert_eq!(parsed.genre_ids.len(), 0);
        assert_eq!(parsed.cast.len(), 0);
    }

    #[test]
    fn parse_rejects_adult_true_but_allows_false_or_missing() {
        // Strict moderation: `adult == true` is dropped outright.
        assert_eq!(
            parse_title(
                &json!({ "id": 7, "title": "Adult Film", "adult": true }),
                "movie"
            ),
            None
        );
        assert_eq!(
            parse_title(
                &json!({ "id": 7, "name": "Adult Show", "adult": true }),
                "tv"
            ),
            None
        );
        // Explicit false and a missing flag both parse normally.
        let parsed = parse_title(
            &json!({ "id": 7, "title": "Clean Film", "adult": false }),
            "movie",
        )
        .expect("adult=false parses");
        assert_eq!(parsed.title, "Clean Film");
        let parsed = parse_title(&json!({ "id": 8, "title": "Flagless Film" }), "movie")
            .expect("missing adult flag parses");
        assert_eq!(parsed.title, "Flagless Film");
        // A non-boolean adult value is not `true`, so it does not reject.
        let parsed = parse_title(
            &json!({ "id": 9, "title": "Odd Flag Film", "adult": "true" }),
            "movie",
        )
        .expect("non-boolean adult flag does not reject");
        assert_eq!(parsed.title, "Odd Flag Film");
        // Trending-style payloads carry the flag too, via their own type.
        assert_eq!(
            parse_title(
                &json!({ "id": 10, "title": "T", "media_type": "movie", "adult": true }),
                "all"
            ),
            None
        );
    }

    #[test]
    fn parse_rejects_missing_id_or_title() {
        assert_eq!(parse_title(&json!({ "title": "No Id" }), "movie"), None);
        assert_eq!(parse_title(&json!({ "id": 7 }), "movie"), None);
        assert_eq!(
            parse_title(&json!({ "id": 7, "title": "  " }), "movie"),
            None
        );
        // Unrecognised media type with no payload media_type to fall back on.
        assert_eq!(
            parse_title(&json!({ "id": 7, "title": "Unknown" }), "book"),
            None
        );
    }

    #[test]
    fn parse_details_genres_objects() {
        let value = json!({
            "id": 603,
            "title": "The Matrix",
            "release_date": "1999-03-31",
            "genres": [{ "id": 28, "name": "Action" }, { "id": 878, "name": "Science Fiction" }]
        });
        let parsed = parse_title(&value, "movie").expect("details payload parses");
        assert_eq!(parsed.genre_ids, vec![28, 878]);
        assert_eq!(parsed.year, Some(1999));
    }

    #[test]
    fn parse_bad_year_is_none_not_panic() {
        let value = json!({ "id": 1, "title": "Dateless", "release_date": "soon" });
        assert_eq!(parse_title(&value, "movie").expect("parses").year, None);
        let empty = json!({ "id": 1, "title": "Dateless", "release_date": "" });
        assert_eq!(parse_title(&empty, "movie").expect("parses").year, None);
    }

    #[test]
    fn parse_cast_sorts_by_order_and_skips_missing_names() {
        let value = json!({
            "id": 603,
            "title": "The Matrix",
            "credits": {
                "cast": [
                    { "name": "Third", "order": 2 },
                    { "order": 0 },
                    { "name": "First", "order": 0 },
                    { "name": "   ", "order": 0 },
                    { "name": "Second", "order": 1 },
                    { "name": "No Order A" },
                    { "name": "No Order B" }
                ]
            }
        });
        let parsed = parse_title(&value, "movie").expect("details payload parses");
        // Ordered entries first by `order`; the two without an `order`
        // keep their relative payload order at the end.
        assert_eq!(
            parsed.cast,
            vec!["First", "Second", "Third", "No Order A", "No Order B"]
        );
    }

    #[test]
    fn parse_cast_caps_at_ten_after_sorting() {
        let cast: Vec<_> = (0..12)
            .rev()
            .map(|order| json!({ "name": format!("Actor {order:02}"), "order": order }))
            .collect();
        let value = json!({
            "id": 1,
            "title": "Ensemble",
            "credits": { "cast": cast }
        });
        let parsed = parse_title(&value, "movie").expect("details payload parses");
        assert_eq!(parsed.cast.len(), 10);
        assert_eq!(
            parsed.cast,
            (0..10)
                .map(|order| format!("Actor {order:02}"))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn parse_cast_missing_credits_is_empty() {
        for value in [
            json!({ "id": 1, "title": "No Credits" }),
            json!({ "id": 1, "title": "No Cast", "credits": {} }),
            json!({ "id": 1, "title": "Null Cast", "credits": { "cast": null } }),
        ] {
            let parsed = parse_title(&value, "movie").expect("payload parses");
            assert_eq!(parsed.cast.len(), 0);
        }
    }

    #[test]
    fn parse_person_results_flattens_known_for_and_rejects_adult() {
        // Moderation regression (issue #64): a blocked/adult title in
        // person results must never surface through this path — the
        // same parse-time filter as title search.
        let value = json!({
            "results": [
                {
                    "id": 1_190_668,
                    "name": "Timothee Chalamet",
                    "known_for": [
                        {"id": 693_134, "media_type": "movie", "title": "Dune: Part Two", "release_date": "2024-03-01", "genre_ids": [878, 12]},
                        {"id": 999, "media_type": "movie", "title": "Hot.Porn.Stars.XXX.2023", "adult": true, "release_date": "2023-01-01"},
                        {"id": 693_134, "media_type": "movie", "title": "Dune: Part Two", "release_date": "2024-03-01"}
                    ]
                },
                {
                    "id": 500,
                    "name": "Timothee Chalamet",
                    "known_for": [
                        {"id": 1399, "media_type": "tv", "name": "Call My Agent", "first_air_date": "2015-10-14"}
                    ]
                },
                {"id": 501, "name": "No Known For"}
            ]
        });
        let titles = parse_person_results(&value);
        let names: Vec<&str> = titles.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(names, ["Dune: Part Two", "Call My Agent"]);
        assert!(titles.iter().all(|t| t.title != "Hot.Porn.Stars.XXX.2023"));
        assert_eq!(titles[0].media_type, "movie");
        assert_eq!(titles[1].media_type, "tv");
        assert_eq!(titles[1].year, Some(2015));
    }

    #[test]
    fn parse_person_results_tolerates_junk_payloads() {
        for value in [
            json!({}),
            json!({"results": null}),
            json!({"results": [42, "x"]}),
        ] {
            assert!(parse_person_results(&value).is_empty(), "{value}");
        }
    }

    #[test]
    fn parse_page_reads_total_pages_and_filters_adult() {
        let value = json!({
            "page": 2,
            "total_pages": 7,
            "total_results": 140,
            "results": [
                { "id": 1, "title": "Keep", "release_date": "2020-01-01" },
                { "id": 2, "title": "Drop", "adult": true }
            ]
        });
        let page = parse_page(&value, "movie");
        assert_eq!(page.page, 2);
        assert_eq!(page.total_pages, 7);
        assert_eq!(page.titles.len(), 1, "adult=true rejected at parse");
        assert_eq!(page.titles[0].title, "Keep");
        assert!(page.has_next());
    }

    #[test]
    fn parse_page_defaults_when_paging_fields_missing() {
        let value = json!({ "results": [{ "id": 1, "title": "Only" }] });
        let page = parse_page(&value, "movie");
        assert_eq!(page.page, 1);
        // Unknown total defaults to the fetched page itself: listing
        // stops instead of paging blindly forever.
        assert_eq!(page.total_pages, 1);
        assert!(!page.has_next());
        let last = TmdbPage {
            titles: Vec::new(),
            page: 3,
            total_pages: 3,
        };
        assert!(!last.has_next());
    }

    #[test]
    fn popular_parse_path_via_parse_results() {
        let value = json!({
            "results": [
                { "id": 1399, "name": "Game of Thrones", "first_air_date": "2011-04-17" },
                { "id": 42, "name": "Second Show", "genre_ids": [18] }
            ]
        });
        // The `series` alias normalises to `tv` on the popular path too.
        let parsed = parse_results(&value, "series");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].media_type, "tv");
        assert_eq!(parsed[0].title, "Game of Thrones");
        assert_eq!(parsed[1].genre_ids, vec![18]);
        assert!(parsed.iter().all(|title| title.cast.is_empty()));
    }

    #[test]
    fn genre_names_resolve_and_unknown_is_none() {
        assert_eq!(genre_name(28, "movie"), Some("Action"));
        assert_eq!(genre_name(10765, "tv"), Some("Sci-Fi & Fantasy"));
        assert_eq!(genre_name(878, "movie"), Some("Science Fiction"));
        assert_eq!(genre_name(16, "series"), Some("Animation"));
        assert_eq!(genre_name(999_999, "movie"), None);
        assert_eq!(genre_name(-1, "tv"), None);
    }
}
