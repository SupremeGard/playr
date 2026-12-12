//! TMDB metadata client (movies / TV), with no fake data.
//!
//! The API key comes from the environment (`TMDB_API_KEY`, falling back to
//! `PLAYR_TMDB_API_KEY`). When neither is set every network function is a
//! no-op: [`search`], [`trending`] and [`popular`] return an empty vector
//! and [`details`] returns `None`. Callers must render that as "no
//! metadata configured", never substitute placeholder titles.
//!
//! All network functions are blocking; run them on a background executor.
//! Failures (transport, HTTP status, malformed JSON) are logged at
//! `debug!` and collapse to empty/`None` — they never panic and never
//! fabricate a result.

use serde_json::Value;
use tracing::debug;

use crate::search::{get_text, percent_encode};

/// TMDB API base for v3 endpoints.
const API_BASE: &str = "https://api.themoviedb.org/3";
/// Poster image base (w500).
const POSTER_BASE: &str = "https://image.tmdb.org/t/p/w500";
/// Backdrop image base (w780).
const BACKDROP_BASE: &str = "https://image.tmdb.org/t/p/w780";
/// Maximum number of top-billed cast names kept on a [`TmdbTitle`].
const MAX_CAST_NAMES: usize = 10;

// ---------------------------------------------------------------------------
// DTO
// ---------------------------------------------------------------------------

/// One TMDB movie or TV title as the UI sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct TmdbTitle {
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

// ---------------------------------------------------------------------------
// Pure parsing (unit-testable, no network)
// ---------------------------------------------------------------------------

/// Normalise a caller-supplied media type to TMDB's `movie` / `tv`.
///
/// Accepts `movie`, `tv` and the UI's `series` alias (case-insensitive,
/// surrounding whitespace ignored). Anything else is `None`.
fn normalize_media_type(media_type: &str) -> Option<&'static str> {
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
/// Field rules: title from `title`/`name` (plus `original_*` fallbacks),
/// year from the leading digits of `release_date` / `first_air_date`,
/// `rating` from `vote_average` (`0.0` when absent), poster/backdrop URLs
/// prefixed with the w500/w780 image bases (`None` on a null path), genre
/// ids from `genre_ids` or a details payload's `genres[].id`, and cast
/// names from a details payload's `credits.cast[]` (empty when absent).
#[must_use]
pub fn parse_title(value: &Value, media_type: &str) -> Option<TmdbTitle> {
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

/// Parse a TMDB list payload (`results` array) into titles.
fn parse_results(value: &Value, media_type: &str) -> Vec<TmdbTitle> {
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
pub fn genre_name(id: i64, media_type: &str) -> Option<&'static str> {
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

/// Whether a TMDB API key is configured (env only, no network).
///
/// Lets the UI distinguish "TMDB not configured" (hide TMDB sections,
/// show a hint) from "configured but no results".
#[must_use]
pub fn has_api_key() -> bool {
    api_key().is_some()
}

/// TMDB API key from `TMDB_API_KEY`, else `PLAYR_TMDB_API_KEY`.
///
/// Empty / whitespace-only values count as unset.
fn api_key() -> Option<String> {
    let key = std::env::var("TMDB_API_KEY")
        .ok()
        .or_else(|| std::env::var("PLAYR_TMDB_API_KEY").ok())?;
    let key = key.trim();
    if key.is_empty() {
        None
    } else {
        Some(key.to_string())
    }
}

/// Append the (percent-encoded) API key to `url`, choosing `?` or `&`
/// separator depending on whether `url` already carries a query string.
fn with_api_key(url: &str, key: &str) -> String {
    let separator = if url.contains('?') { '&' } else { '?' };
    format!("{url}{separator}api_key={}", percent_encode(key, false))
}

/// GET `url` as JSON via `crate::search::get_text` (30 s timeout, shared
/// user agent, 10 MiB cap — the same failure shape as every search engine).
/// Any failure is logged at `debug!` and becomes `None`.
fn get_json(url: &str) -> Option<Value> {
    let text = match get_text(url) {
        Ok(text) => text,
        Err(error) => {
            debug!(%error, url, "metadata: TMDB request failed");
            return None;
        }
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(value) => Some(value),
        Err(error) => {
            debug!(%error, url, "metadata: TMDB response was not JSON");
            None
        }
    }
}

/// Search TMDB for `query` within `media_type` (`movie` or `tv`; `series`
/// is accepted as an alias for `tv`).
///
/// Blocking network work — call from a background executor. Returns an
/// empty vec when no API key is configured, the media type or query is
/// unusable, or the request fails.
#[must_use]
pub fn search(query: &str, media_type: &str) -> Vec<TmdbTitle> {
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
    let Some(key) = api_key() else {
        debug!("metadata: no TMDB API key configured; search skipped");
        return Vec::new();
    };
    let url = format!(
        "{API_BASE}/search/{kind}?query={}&include_adult=false&page=1",
        percent_encode(query.trim(), false)
    );
    let url = with_api_key(&url, &key);
    get_json(&url).map_or_else(Vec::new, |value| parse_results(&value, kind))
}

/// Today's trending titles for `media_type` (`movie` or `tv`; `series` is
/// accepted as an alias for `tv`).
///
/// Blocking network work — call from a background executor. Returns an
/// empty vec when no API key is configured, the media type is unusable, or
/// the request fails.
#[must_use]
pub fn trending(media_type: &str) -> Vec<TmdbTitle> {
    let Some(kind) = normalize_media_type(media_type) else {
        debug!(
            media_type,
            "metadata: ignoring trending for unknown media type"
        );
        return Vec::new();
    };
    let Some(key) = api_key() else {
        debug!("metadata: no TMDB API key configured; trending skipped");
        return Vec::new();
    };
    let base = format!("{API_BASE}/trending/{kind}/day");
    let url = with_api_key(&base, &key);
    get_json(&url).map_or_else(Vec::new, |value| parse_results(&value, kind))
}

/// URL for the popular-titles endpoint for an already-normalised `kind`
/// (`movie` / `tv`), with the API key appended via [`with_api_key`]. Pure.
fn popular_url(kind: &str, key: &str) -> String {
    let base = format!("{API_BASE}/{kind}/popular");
    with_api_key(&base, key)
}

/// Popular titles for `media_type` (`movie` or `tv`; `series` is accepted
/// as an alias for `tv`).
///
/// Blocking network work — call from a background executor. Returns an
/// empty vec when no API key is configured, the media type is unusable, or
/// the request fails.
#[must_use]
pub fn popular(media_type: &str) -> Vec<TmdbTitle> {
    let Some(kind) = normalize_media_type(media_type) else {
        debug!(
            media_type,
            "metadata: ignoring popular for unknown media type"
        );
        return Vec::new();
    };
    let Some(key) = api_key() else {
        debug!("metadata: no TMDB API key configured; popular skipped");
        return Vec::new();
    };
    let url = popular_url(kind, &key);
    get_json(&url).map_or_else(Vec::new, |value| parse_results(&value, kind))
}

/// Full details for one title (`media_type` as in [`search`], `id` is the
/// TMDB id). Genre ids come from the details payload's `genres[].id`, and
/// cast names from its `credits.cast[]` (requested via
/// `append_to_response=credits`).
///
/// Blocking network work — call from a background executor. Returns `None`
/// when no API key is configured, the media type is unusable, or the
/// request fails.
#[must_use]
pub fn details(media_type: &str, id: i64) -> Option<TmdbTitle> {
    let kind = normalize_media_type(media_type)?;
    let key = api_key()?;
    // The `?` here means `with_api_key` appends with `&`, keeping exactly
    // one `?` separator in the final URL.
    let base = format!("{API_BASE}/{kind}/{id}?append_to_response=credits");
    let url = with_api_key(&base, &key);
    get_json(&url).and_then(|value| parse_title(&value, kind))
}

// ---------------------------------------------------------------------------
// iTunes artwork fallback (no API key required)
// ---------------------------------------------------------------------------

/// Normalise a title for equality matching: lowercase alphanumerics and
/// single spaces only ("Batman Begins (2005)" -> "batman begins 2005").
fn normalize_title_key(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut last_space = true;
    for ch in title.chars() {
        if ch == '\'' || ch == '’' {
            // Apostrophes join rather than separate: "Elephant's" -> "elephants".
            continue;
        }
        if ch.is_alphanumeric() {
            out.extend(ch.to_lowercase());
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim().to_string()
}

/// Spaceless comparison key: "Spider-Man" and "Spiderman" both become
/// "spiderman", so hyphenation/word-split differences cannot miss.
fn compact_title_key(title: &str) -> String {
    normalize_title_key(title).replace(' ', "")
}

/// Year from an iTunes `releaseDate` in ISO (`2005-06-15T…`) or US
/// (`06/15/2005`) format.
fn itunes_release_year(date: &str) -> Option<i64> {
    let first_four = date.get(..4)?;
    if first_four.bytes().all(|b| b.is_ascii_digit()) {
        return first_four.parse().ok();
    }
    date.rsplit('/')
        .next()
        .and_then(|year| year.get(..4))
        .and_then(|year| year.parse().ok())
}

/// Upgrade an iTunes artwork URL (`…/100x100bb.jpg`) to 600px.
fn upgrade_itunes_artwork(url: &str) -> String {
    url.replace("100x100bb", "600x600bb")
}

/// Pick the best poster URL from an iTunes Search payload for `want_title`
/// (already-looked-up query; matched normalised, year- and kind-preferred).
/// Pure. `want_kind` is the normalised TMDB kind (`movie`/`tv`); iTunes
/// kinds are `feature-movie` and `tv-episode`/`tv-season`.
fn parse_itunes_poster(
    value: &Value,
    want_title: &str,
    want_year: Option<i64>,
    want_kind: &str,
) -> Option<String> {
    fn kind_matches(itunes_kind: &str, want_kind: &str) -> bool {
        match want_kind {
            "movie" => itunes_kind == "feature-movie",
            _ => itunes_kind == "tv-episode" || itunes_kind == "tv-season",
        }
    }
    let want_key = compact_title_key(want_title);
    let candidates: Vec<(String, Option<i64>, String, String)> = value
        .get("results")
        .and_then(Value::as_array)?
        .iter()
        .filter_map(|item| {
            let name = ["collectionName", "trackName", "artistName"]
                .iter()
                .find_map(|key| item.get(*key).and_then(Value::as_str))?;
            let year = item
                .get("releaseDate")
                .and_then(Value::as_str)
                .and_then(itunes_release_year);
            let artwork = item.get("artworkUrl100").and_then(Value::as_str)?;
            let kind = item.get("kind").and_then(Value::as_str).unwrap_or("");
            Some((
                compact_title_key(name),
                year,
                artwork.to_string(),
                kind.to_string(),
            ))
        })
        .collect();
    let pick = candidates
        .iter()
        .find(|(name, year, _, kind)| {
            *name == want_key && *year == want_year && kind_matches(kind, want_kind)
        })
        .or_else(|| {
            candidates
                .iter()
                .find(|(name, _, _, kind)| *name == want_key && kind_matches(kind, want_kind))
        })
        .or_else(|| candidates.iter().find(|(name, _, _, _)| *name == want_key))
        .or_else(|| {
            // Last resort: first kind-matching candidate whose name
            // overlaps the query — never an unrelated title's artwork.
            let core = want_key
                .split_whitespace()
                .filter(|token| !(token.len() == 4 && token.bytes().all(|b| b.is_ascii_digit())))
                .collect::<Vec<_>>()
                .join("");
            candidates.iter().find(|(name, _, _, kind)| {
                kind_matches(kind, want_kind)
                    && !name.is_empty()
                    && !core.is_empty()
                    && (name.contains(&core) || core.contains(name.as_str()))
            })
        });
    pick.map(|(_, _, artwork, _)| upgrade_itunes_artwork(artwork))
}

/// Best-effort poster URL from the iTunes Search API (no key needed) for
/// `title` in `media_type` (`movie`/`tv`/`series`).
///
/// The `media=` query parameter returns no movie results anymore, so the
/// search runs unfiltered and [`parse_itunes_poster`] prefers entries
/// whose iTunes `kind` matches (`feature-movie` / `tv-episode`).
///
/// Blocking network work — call from a background executor. Returns `None`
/// on any failure or when nothing matches with artwork.
#[must_use]
pub fn itunes_poster_url(title: &str, year: Option<i64>, media_type: &str) -> Option<String> {
    let kind = normalize_media_type(media_type)?;
    let query = percent_encode(title, false);
    let url = format!("https://itunes.apple.com/search?term={query}&limit=8&country=US");
    let value = get_json(&url)?;
    parse_itunes_poster(&value, title, year, kind)
}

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
        assert!(parsed.genre_ids.is_empty());
        assert!(parsed.cast.is_empty());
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
            assert!(parsed.cast.is_empty());
        }
    }

    #[test]
    fn popular_url_builds_expected_endpoint() {
        assert_eq!(
            popular_url("movie", "KEY"),
            "https://api.themoviedb.org/3/movie/popular?api_key=KEY"
        );
        assert_eq!(
            popular_url("tv", "KEY"),
            "https://api.themoviedb.org/3/tv/popular?api_key=KEY"
        );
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
    fn with_api_key_keeps_single_question_mark_for_details_url() {
        let base = "https://api.themoviedb.org/3/movie/603?append_to_response=credits";
        let url = with_api_key(base, "KEY");
        assert_eq!(
            url,
            "https://api.themoviedb.org/3/movie/603?append_to_response=credits&api_key=KEY"
        );
        assert_eq!(url.matches('?').count(), 1);
    }

    #[test]
    fn itunes_poster_prefers_exact_title_and_year_and_upgrades_artwork() {
        let value = json!({
            "results": [
                {"collectionName": "Batman Begins", "releaseDate": "2005-06-15T07:00:00Z",
                 "artworkUrl100": "https://example.com/batman100x100bb.jpg"},
                {"collectionName": "Batman Begins (2006)", "releaseDate": "2006-01-01T00:00:00Z",
                 "artworkUrl100": "https://example.com/other100x100bb.jpg"}
            ]
        });
        assert_eq!(
            parse_itunes_poster(&value, "Batman Begins", Some(2005), "movie").as_deref(),
            Some("https://example.com/batman600x600bb.jpg")
        );
        // Year mismatch still falls back to the title match.
        assert_eq!(
            parse_itunes_poster(&value, "batman begins", Some(1999), "movie").as_deref(),
            Some("https://example.com/batman600x600bb.jpg")
        );
        // No title overlap: no poster rather than an unrelated title's art.
        assert_eq!(
            parse_itunes_poster(&value, "Something Else", None, "movie"),
            None
        );
        // Apostrophe-insensitive overlap fallback picks the right film.
        let elephants = json!({
            "results": [
                {"kind": "feature-movie", "trackName": "Elephant's Dream",
                 "releaseDate": "2006-03-24T00:00:00Z",
                 "artworkUrl100": "https://example.com/elephants100x100bb.jpg"}
            ]
        });
        assert_eq!(
            parse_itunes_poster(&elephants, "Elephants Dream (2006)", Some(2006), "movie")
                .as_deref(),
            Some("https://example.com/elephants600x600bb.jpg")
        );
        assert_eq!(
            parse_itunes_poster(&json!({"results": []}), "X", None, "movie"),
            None
        );
        assert_eq!(parse_itunes_poster(&json!({}), "X", None, "movie"), None);
        // Kind preference: a feature-movie entry beats an earlier song.
        let mixed = json!({
            "results": [
                {"kind": "song", "trackName": "Batman Begins",
                 "artworkUrl100": "https://example.com/song100x100bb.jpg"},
                {"kind": "feature-movie", "trackName": "Batman Begins",
                 "releaseDate": "2005-06-15T07:00:00Z",
                 "artworkUrl100": "https://example.com/movie100x100bb.jpg"}
            ]
        });
        assert_eq!(
            parse_itunes_poster(&mixed, "Batman Begins", Some(2005), "movie").as_deref(),
            Some("https://example.com/movie600x600bb.jpg")
        );
        // Hyphenation + extended-version suffix + US date format: the
        // torrent-cleaned query has no hyphen, iTunes spells it with one.
        let spidey = json!({
            "results": [
                {"kind": "feature-movie", "trackName": "Spider-Man: No Way Home (Extended Version)",
                 "releaseDate": "09/02/2022 07:00:00",
                 "artworkUrl100": "https://example.com/spidey100x100bb.jpg"}
            ]
        });
        assert_eq!(
            parse_itunes_poster(&spidey, "Spiderman No Way Home", Some(2021), "movie").as_deref(),
            Some("https://example.com/spidey600x600bb.jpg")
        );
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
