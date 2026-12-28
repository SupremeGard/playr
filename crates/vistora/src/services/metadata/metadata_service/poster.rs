use serde_json::Value;
use tracing::debug;

use super::cache::{redact_api_key, redact_api_key_in_text};
use super::model::normalize_media_type;
use playr::backend::search::{percent_encode, shared_agent};

const WIKIPEDIA_API: &str = "https://en.wikipedia.org/w/api.php";

#[cfg(feature = "vistora-tests")]
fn wikipedia_api_with_override(override_value: Option<&str>) -> String {
    override_value
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(WIKIPEDIA_API)
        .to_string()
}

#[cfg(not(feature = "vistora-tests"))]
fn wikipedia_api_with_override(_override_value: Option<&str>) -> String {
    WIKIPEDIA_API.to_string()
}

fn wikipedia_api() -> String {
    #[cfg(feature = "vistora-tests")]
    {
        wikipedia_api_with_override(std::env::var("PLAYR_WIKIPEDIA_API").ok().as_deref())
    }
    #[cfg(not(feature = "vistora-tests"))]
    {
        wikipedia_api_with_override(None)
    }
}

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

fn get_wikipedia_json(url: &str) -> Option<Value> {
    const WIKIPEDIA_USER_AGENT: &str = "Vistora/1.9.0 (https://github.com/SupremeGard/playr)";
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

#[cfg(test)]
#[must_use]
pub(crate) fn wikipedia_poster_url(
    title: &str,
    year: Option<i64>,
    media_type: &str,
) -> Option<String> {
    wikipedia_poster_url_with_cancel(title, year, media_type, &|| false)
}

#[must_use]
pub(crate) fn wikipedia_poster_url_with_cancel(
    title: &str,
    year: Option<i64>,
    media_type: &str,
    cancelled: &dyn Fn() -> bool,
) -> Option<String> {
    if cancelled() {
        return None;
    }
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
    let api = wikipedia_api();
    let search_url = format!(
        "{api}?action=query&list=search&srsearch={}&srlimit=5&format=json",
        percent_encode(&term, false)
    );
    let search = get_wikipedia_json(&search_url)?;
    if cancelled() {
        return None;
    }
    let page_title = pick_wikipedia_title(&parse_wikipedia_titles(&search), title)?;
    let image_url = format!(
        "{api}?action=query&prop=pageimages&piprop=thumbnail&pithumbsize=600&titles={}&format=json",
        percent_encode(&page_title, false)
    );
    if cancelled() {
        return None;
    }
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
        assert_eq!(
            pick_wikipedia_title(&titles, "Spiderman No Way Home").as_deref(),
            Some("Spider-Man: No Way Home")
        );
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
        crate::ensure_tls_provider_for_test();
        let url = wikipedia_poster_url("Elephants Dream", Some(2006), "movie");
        eprintln!("wikipedia poster url: {url:?}");
        assert!(url.is_some());
        let spidey = wikipedia_poster_url("Spiderman No Way Home", Some(2021), "movie");
        eprintln!("spiderman poster url (expected None): {spidey:?}");
    }

    #[cfg(not(feature = "vistora-tests"))]
    #[test]
    fn wikipedia_api_production_ignores_test_override_argument() {
        assert_eq!(
            wikipedia_api_with_override(Some("http://attacker.invalid/wiki")),
            WIKIPEDIA_API,
            "production Vistora builds ignore any test override argument"
        );
        assert_eq!(wikipedia_api_with_override(None), WIKIPEDIA_API);
        assert_eq!(wikipedia_api(), WIKIPEDIA_API);
    }

    #[cfg(feature = "vistora-tests")]
    #[test]
    fn wikipedia_api_test_override_argument_is_used_by_test_builds() {
        assert_eq!(
            wikipedia_api_with_override(Some("http://127.0.0.1:9/w/api.php")),
            "http://127.0.0.1:9/w/api.php"
        );
        assert_eq!(wikipedia_api_with_override(None), WIKIPEDIA_API);
        assert_eq!(wikipedia_api_with_override(Some("  ")), WIKIPEDIA_API);
    }
}
