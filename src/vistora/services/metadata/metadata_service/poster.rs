use serde_json::Value;
use tracing::debug;

use super::cache::{redact_api_key, redact_api_key_in_text};
use super::model::normalize_media_type;
use crate::search::{percent_encode, shared_agent};

/// Spaceless comparison key for title matching ("Spider-Man" == "Spiderman").
fn compact_title_key(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    for ch in title.chars() {
        if ch == '\'' || ch == '’' {
            continue;
        }
        if ch.is_alphanumeric() {
            out.extend(ch.to_lowercase());
        }
    }
    out
}

/// Page titles from a Wikipedia `list=search` payload, in rank order. Pure.
fn parse_wikipedia_titles(value: &Value) -> Vec<String> {
    value
        .get("query")
        .and_then(|query| query.get("search"))
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |rows| {
            rows.iter()
                .filter_map(|row| row.get("title").and_then(Value::as_str))
                .map(ToString::to_string)
                .collect()
        })
}

/// Best page title for `want_title`: first exact compact match, else the
/// top search hit whose compact title overlaps the query, else the first
/// hit. Pure.
fn pick_wikipedia_title(titles: &[String], want_title: &str) -> Option<String> {
    let want = compact_title_key(want_title);
    titles
        .iter()
        .find(|title| compact_title_key(title) == want)
        .or_else(|| {
            titles.iter().find(|title| {
                let key = compact_title_key(title);
                !key.is_empty() && (key.contains(&want) || want.contains(&key))
            })
        })
        .or_else(|| titles.first())
        .cloned()
}

/// Lead-image URL from a Wikipedia `prop=pageimages` payload. Pure.
fn parse_wikipedia_image(value: &Value) -> Option<String> {
    value
        .get("query")?
        .get("pages")?
        .as_object()?
        .values()
        .find_map(|page| {
            page.get("thumbnail")
                .and_then(|thumb| thumb.get("source"))
                .and_then(Value::as_str)
        })
        .map(ToString::to_string)
}

/// GET a Wikipedia API URL as JSON with a descriptive User-Agent.
///
/// Wikimedia's robot policy requires an identifying UA (app name +
/// contact URL); the shared browser UA used by `get_text` gets HTTP 429
/// from `en.wikipedia.org`. Verified live: descriptive UA 200, browser
/// UA 429 (2026-12-12). Any failure becomes `None` (debug-logged).
fn get_wikipedia_json(url: &str) -> Option<Value> {
    const WIKIPEDIA_USER_AGENT: &str = "Vistora/1.9.0 (https://github.com/SupremeGard/playr)";
    // Wikipedia URLs carry no key, but log them through the same
    // redaction as the TMDB paths so no request URL is ever logged raw.
    let mut response = match shared_agent()
        .get(url)
        .header("User-Agent", WIKIPEDIA_USER_AGENT)
        .call()
    {
        Ok(response) => response,
        Err(error) => {
            debug!(
                error = %redact_api_key_in_text(&error.to_string()),
                url = %redact_api_key(url),
                "metadata: Wikipedia request failed"
            );
            return None;
        }
    };
    let bytes = match response
        .body_mut()
        .with_config()
        .limit(2_000_000)
        .read_to_vec()
    {
        Ok(bytes) => bytes,
        Err(error) => {
            debug!(
                error = %redact_api_key_in_text(&error.to_string()),
                url = %redact_api_key(url),
                "metadata: Wikipedia body read failed"
            );
            return None;
        }
    };
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(value) => Some(value),
        Err(error) => {
            debug!(
                error = %redact_api_key_in_text(&error.to_string()),
                url = %redact_api_key(url),
                "metadata: Wikipedia response was not JSON"
            );
            None
        }
    }
}

/// Poster URL from Wikipedia's lead image for `title`, no API key needed.
///
/// Two requests (search, then page image); blocking network work \u2014 call
/// from a background executor. Returns `None` on any failure or when no
/// page/image matches. Images come from `upload.wikimedia.org` via the
/// shared artwork cache when fetched by the caller.
#[must_use]
pub(crate) fn wikipedia_poster_url(
    title: &str,
    year: Option<i64>,
    media_type: &str,
) -> Option<String> {
    let kind = normalize_media_type(media_type)?;
    let qualifier = if kind == "movie" {
        "film"
    } else {
        "television series"
    };
    let term = year.map_or_else(
        || format!("{title} {qualifier}"),
        |year| format!("{title} {year} {qualifier}"),
    );
    let search_url = format!(
        "https://en.wikipedia.org/w/api.php?action=query&list=search&srsearch={}&srlimit=5&format=json",
        percent_encode(&term, false)
    );
    let search = get_wikipedia_json(&search_url)?;
    let page_title = pick_wikipedia_title(&parse_wikipedia_titles(&search), title)?;
    let image_url = format!(
        "https://en.wikipedia.org/w/api.php?action=query&prop=pageimages&piprop=thumbnail&pithumbsize=600&titles={}&format=json",
        percent_encode(&page_title, false)
    );
    let images = get_wikipedia_json(&image_url)?;
    parse_wikipedia_image(&images)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn wikipedia_parsers_pick_title_and_lead_image() {
        let search = json!({
            "query": {"search": [
                {"title": "Spider-Man"},
                {"title": "Spider-Man: No Way Home"},
                {"title": "Spider-Man: Homecoming"}
            ]}
        });
        let titles = parse_wikipedia_titles(&search);
        assert_eq!(titles.len(), 3);
        // Compact exact match beats rank order.
        assert_eq!(
            pick_wikipedia_title(&titles, "Spiderman No Way Home").as_deref(),
            Some("Spider-Man: No Way Home")
        );
        // Overlap fallback when nothing matches exactly.
        assert_eq!(
            pick_wikipedia_title(&titles, "No Way Home").as_deref(),
            Some("Spider-Man: No Way Home")
        );
        assert_eq!(pick_wikipedia_title(&[], "X"), None);

        let images = json!({
            "query": {"pages": {"123": {"thumbnail": {
                "source": "https://upload.wikimedia.org/poster.jpg",
                "width": 600
            }}}}
        });
        assert_eq!(
            parse_wikipedia_image(&images).as_deref(),
            Some("https://upload.wikimedia.org/poster.jpg")
        );
        assert_eq!(
            parse_wikipedia_image(&json!({"query": {"pages": {}}})),
            None
        );
        assert_eq!(
            compact_title_key("Spider-Man: No Way Home"),
            "spidermannowayhome"
        );
    }

    #[test]
    #[ignore = "live network: run manually to debug Wikipedia artwork"]
    fn wikipedia_live_debug() {
        crate::vistora::ensure_tls_provider_for_test();
        let url = wikipedia_poster_url("Elephants Dream", Some(2006), "movie");
        eprintln!("wikipedia poster url: {url:?}");
        assert!(url.is_some());
        // Commercial-film posters are non-free images: Wikipedia's API
        // returns no thumbnail for e.g. Spider-Man: No Way Home. Those
        // titles need TMDB (key) or a local sidecar instead.
        let spidey = wikipedia_poster_url("Spiderman No Way Home", Some(2021), "movie");
        eprintln!("spiderman poster url (expected None): {spidey:?}");
    }
}
