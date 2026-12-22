use serde_json::Value;

const API_BASE: &str = "https://api.themoviedb.org/3";

#[cfg(feature = "vistora-tests")]
fn api_base_with_override(override_value: Option<&str>) -> String {
    override_value
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(API_BASE)
        .to_string()
}

#[cfg(not(feature = "vistora-tests"))]
fn api_base_with_override(_override_value: Option<&str>) -> String {
    API_BASE.to_string()
}

pub(super) fn api_base() -> String {
    #[cfg(feature = "vistora-tests")]
    {
        api_base_with_override(std::env::var("PLAYR_TMDB_API").ok().as_deref())
    }
    #[cfg(not(feature = "vistora-tests"))]
    {
        api_base_with_override(None)
    }
}
pub(super) const POSTER_BASE: &str = "https://image.tmdb.org/t/p/w500";
pub(super) const BACKDROP_BASE: &str = "https://image.tmdb.org/t/p/w780";
const MAX_CAST_NAMES: usize = 10;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TmdbTitle {
    pub id: i64,
    pub media_type: String,
    pub title: String,
    pub year: Option<i64>,
    pub overview: String,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
    pub rating: f64,
    pub genre_ids: Vec<i64>,
    pub cast: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TmdbPage {
    pub titles: Vec<TmdbTitle>,
    pub page: u32,
    pub total_pages: u32,
}

impl TmdbPage {
    #[must_use]
    #[cfg(test)]
    pub const fn has_next(&self) -> bool {
        self.page < self.total_pages
    }
}

pub(super) fn normalize_media_type(media_type: &str) -> Option<&'static str> {
    match media_type.trim().to_ascii_lowercase().as_str() {
        "movie" => Some("movie"),
        "tv" | "series" => Some("tv"),
        _ => None,
    }
}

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

fn first_non_empty_str<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .filter_map(|key| value.get(*key))
        .filter_map(Value::as_str)
        .map(str::trim)
        .find(|text| !text.is_empty())
}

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
        if prefix.chars().count() == 4
            && prefix.chars().all(|ch| ch.is_ascii_digit())
            && let Ok(year) = prefix.parse::<i64>()
        {
            return Some(year);
        }
    }
    None
}

fn parse_genre_ids(value: &Value) -> Vec<i64> {
    let mut ids: Vec<i64> = value
        .get("genre_ids")
        .and_then(Value::as_array)
        .map_or_default(|items| items.iter().filter_map(json_i64).collect());
    if ids.is_empty()
        && let Some(genres) = value.get("genres").and_then(Value::as_array)
    {
        ids = genres
            .iter()
            .filter_map(|genre| genre.get("id"))
            .filter_map(json_i64)
            .collect();
    }
    ids
}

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
    cast.sort_by_key(|(order, _name)| (order.is_none(), *order));
    cast.truncate(MAX_CAST_NAMES);
    cast.into_iter().map(|(_order, name)| name).collect()
}

#[must_use]
pub(crate) fn parse_title(value: &Value, media_type: &str) -> Option<TmdbTitle> {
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

pub(super) const fn normalize_page(page: u32) -> u32 {
    if page == 0 { 1 } else { page }
}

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

#[must_use]
pub(crate) fn genre_name(id: i64, media_type: &str) -> Option<&'static str> {
    let kind = normalize_media_type(media_type);
    match (kind, id) {
        (Some("tv"), 10759) => Some("Action & Adventure"),
        (Some("tv"), 10765) => Some("Sci-Fi & Fantasy"),
        (Some("tv"), 10768) => Some("War & Politics"),
        (Some("movie"), 878) => Some("Science Fiction"),
        (Some("movie"), 10770) => Some("TV Movie"),
        _ => combined_genre_name(id),
    }
}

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
        878 => "Science Fiction",
        10759 => "Action & Adventure",
        10765 => "Sci-Fi & Fantasy",
        10768 => "War & Politics",
        10770 => "TV Movie",
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
