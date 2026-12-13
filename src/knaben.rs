//! Knaben meta-search engine (<https://api.knaben.org/v2/search>).
//!
//! Knaben aggregates many trackers behind one JSON API. Hits carry a
//! `magnetUrl` on most trackers; when only the infohash is present the
//! magnet is built with the same [`crate::torrent::magnet_from_hash`]
//! helper YTS uses. Season/episode come from the release parser
//! ([`crate::release`]).
//!
//! Like the YTS and 1337x engines, every failure here is logged and
//! skipped by the registry (`crate::engine`) — never fatal: one dead
//! mirror must not make titles unfindable, and a caller whose fake
//! an HTTP failure here still gets the other
//! engines' results.

use serde_json::Value;

use crate::engine::{SearchContext, SearchEngine};
use crate::error::{Engine, Error, Result};
use crate::search::{env_or, get_text, number, percent_encode, Hit, HitSource};
use crate::torrent::magnet_from_hash;

/// Knaben search API (v2; see <https://knaben.org/api/v2>).
const KNABEN_API: &str = "https://api.knaben.org/v2/search";

/// The Knaben engine: a [`SearchEngine`] over the v2 search API.
pub(crate) struct KnabenEngine;

impl SearchEngine for KnabenEngine {
    fn name(&self) -> &'static str {
        "Knaben"
    }

    fn search(&self, context: &SearchContext, query: &str) -> Result<Vec<Hit>> {
        search(query, context.limit, context.season, context.episode)
    }
}

/// Search Knaben, seeders first. Hits are returned unranked; the
/// registry ranks the concatenation of all torrent engines.
///
/// # Errors
///
/// Returns [`Error::SearchRequestFailed`] when
/// the request fails and [`Error::SearchJson`] when the response is not
/// readable JSON; a well-formed response with an unexpected shape is an
/// empty result, not an error. Callers (the registry) log and skip.
pub(crate) fn search(
    query: &str,
    limit: usize,
    season: Option<u32>,
    episode: Option<u32>,
) -> Result<Vec<Hit>> {
    let text = get_text(&search_url(query, limit, season, episode))?;
    let value: Value = serde_json::from_str(&text).map_err(|source| Error::SearchJson {
        service: "Knaben",
        source,
    })?;
    Ok(parse_hits(&value))
}

/// Knaben query URL: title search, most-seeded first, a few pages'
/// worth of rows so ranking has something to choose from.
///
/// Knaben's index holds per-episode releases, so when both a season and
/// an episode were requested the `sXXeXX` token is appended to the
/// (already token-stripped) query text; without both, the query is sent
/// unchanged, keeping movie searches byte-identical.
fn search_url(query: &str, limit: usize, season: Option<u32>, episode: Option<u32>) -> String {
    let rows = limit.max(1).saturating_mul(4).min(100);
    format!(
        "{}?q={}&o=seeders&d=desc&s={rows}",
        env_or("PLAYR_KNABEN_URL", KNABEN_API),
        percent_encode(&query_with_episode(query, season, episode), false)
    )
}

/// Query text for Knaben: the trimmed title plus the `sXXeXX` token iff
/// both season and episode are known.
fn query_with_episode(query: &str, season: Option<u32>, episode: Option<u32>) -> String {
    let query = query.trim();
    match (season, episode) {
        (Some(season), Some(episode)) if query.is_empty() => format!("s{season:02}e{episode:02}"),
        (Some(season), Some(episode)) => format!("{query} s{season:02}e{episode:02}"),
        _ => query.to_string(),
    }
}

/// Parse a Knaben v2 response (`{"hits": [...]}`) into hits. Hits with
/// neither a magnet URL nor an infohash cannot be played and are
/// skipped. A response with no `hits` array is an empty result.
fn parse_hits(value: &Value) -> Vec<Hit> {
    let Some(hits) = value.get("hits").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut found = Vec::new();
    for hit in hits {
        let Some(title) = hit
            .get("title")
            .and_then(Value::as_str)
            .filter(|title| !title.trim().is_empty())
        else {
            continue;
        };
        let Some(magnet) = magnet_for(hit, title) else {
            continue;
        };
        let info = crate::release::parse(title);
        found.push(Hit {
            title: title.to_string(),
            year: info.year,
            downloads: 0,
            seeds: seeds(hit),
            quality: info.quality,
            season: info.season,
            episode: info.episode,
            episode_end: info.episode_end,
            is_pack: info.is_pack,
            source_name: tracker_name(hit),
            source: HitSource::Magnet {
                magnet,
                engine: Engine::Knaben,
            },
        });
    }
    found
}

/// The hit's magnet: its `magnetUrl` when provided, else a magnet built
/// from the bare infohash. Field spellings vary by tracker era, so the
/// common variants are all accepted; defensively, anything that is not
/// a `magnet:?` URI is not trusted as one.
fn magnet_for(hit: &Value, title: &str) -> Option<String> {
    for key in ["magnetUrl", "magnet_url", "magnet"] {
        if let Some(magnet) = hit.get(key).and_then(Value::as_str) {
            if magnet.starts_with("magnet:?") {
                return Some(magnet.to_string());
            }
        }
    }
    for key in ["hash", "infoHash", "infohash"] {
        if let Some(hash) = hit.get(key).and_then(Value::as_str) {
            if !hash.trim().is_empty() {
                return Some(magnet_from_hash(hash.trim(), title));
            }
        }
    }
    None
}

/// Tracker/site name as reported by Knaben (`tracker`), trimmed;
/// blank or non-string values become `None`. Kept for moderation
/// source-denylist checks (see [`crate::moderation`]).
fn tracker_name(hit: &Value) -> Option<String> {
    hit.get("tracker")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(ToString::to_string)
}

/// Seed count, preferring the aggregate `seeders` over a tracker's
/// `liveSeeders` snapshot.
fn seeds(hit: &Value) -> i64 {
    ["seeders", "seeds", "liveSeeders"]
        .iter()
        .find_map(|key| hit.get(*key).and_then(number))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Trimmed live-shaped fixture: one `magnetUrl` hit, one hash-only
    /// hit (range episode), one hit with neither (skipped).
    const KNABEN_RESPONSE: &str = r#"{
        "hits": [
            {"title": "Breaking Bad S01E02 1080p WEBRip",
             "hash": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
             "magnetUrl": "magnet:?xt=urn:btih:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&dn=Breaking+Bad",
             "seeders": 42, "peers": 3, "bytes": 123456789,
             "tracker": "1337x", "date": "2013-11-02T10:00:00+00:00"},
            {"title": "Some Show S02E03-E04 720p",
             "hash": "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB",
             "magnetUrl": null, "seeders": 7, "tracker": "YTS"},
            {"title": "Unplayable 2020 1080p", "seeders": 5}
        ],
        "total": {"relation": "eq", "value": 3}
    }"#;

    #[test]
    fn knaben_url_targets_the_search_api_by_seeders() {
        let url = search_url("breaking bad", 10, None, None);
        assert_eq!(
            url,
            "https://api.knaben.org/v2/search?q=breaking%20bad&o=seeders&d=desc&s=40"
        );
    }

    #[test]
    fn knaben_url_carries_the_episode_token_when_season_and_episode_are_known() {
        let url = search_url("breaking bad", 10, Some(1), Some(2));
        assert_eq!(
            url,
            "https://api.knaben.org/v2/search?q=breaking%20bad%20s01e02&o=seeders&d=desc&s=40"
        );
        // Season alone sends no token (unchanged query).
        let url = search_url("breaking bad", 10, Some(1), None);
        assert_eq!(
            url,
            "https://api.knaben.org/v2/search?q=breaking%20bad&o=seeders&d=desc&s=40"
        );
    }

    #[test]
    fn knaben_hits_become_magnet_hits_with_parsed_episodes() {
        let value: Value = serde_json::from_str(KNABEN_RESPONSE).expect("fixture parses");
        let hits = parse_hits(&value);
        assert_eq!(hits.len(), 2, "{hits:?}");

        assert_eq!((hits[0].season, hits[0].episode), (Some(1), Some(2)));
        assert_eq!(hits[0].quality, Some(1080));
        assert_eq!(hits[0].seeds, 42);
        // The reported tracker is kept for moderation source checks.
        assert_eq!(hits[0].source_name.as_deref(), Some("1337x"));
        assert_eq!(hits[1].source_name.as_deref(), Some("YTS"));
        assert!(matches!(
            &hits[0].source,
            HitSource::Magnet { magnet, engine: Engine::Knaben }
                if magnet.contains("dn=Breaking+Bad")
        ));
        assert_eq!(
            hits[0].describe(),
            "Breaking Bad S01E02 1080p WEBRip [1080p · Knaben · 42 seeds]"
        );

        // Hash-only hit: magnet built from the hash, range parsed.
        assert_eq!(
            (hits[1].season, hits[1].episode, hits[1].episode_end),
            (Some(2), Some(3), Some(4))
        );
        assert!(matches!(
            &hits[1].source,
            HitSource::Magnet { magnet, engine: Engine::Knaben }
                if magnet.starts_with("magnet:?xt=urn:btih:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
                    && magnet.contains("&dn=Some%20Show")
        ));
    }

    #[test]
    fn unexpected_shapes_are_empty_not_errors() {
        assert_eq!(parse_hits(&json!({"total": 0})).len(), 0);
        assert_eq!(parse_hits(&json!([])).len(), 0);
        assert_eq!(parse_hits(&json!({"hits": [{"title": "  "}]})).len(), 0);
    }

    #[test]
    fn missing_or_blank_tracker_is_no_source_name() {
        for payload in [
            json!({"title": "Old Film", "hash": "CCCC"}),
            json!({"title": "Old Film", "hash": "CCCC", "tracker": "  "}),
            json!({"title": "Old Film", "hash": "CCCC", "tracker": null}),
            json!({"title": "Old Film", "hash": "CCCC", "tracker": 42}),
        ] {
            let hits = parse_hits(&json!({"hits": [payload]}));
            assert_eq!(hits[0].source_name, None, "{hits:?}");
        }
        // Surrounding whitespace is trimmed, case preserved as reported.
        let hits = parse_hits(&json!({"hits": [
            {"title": "Old Film", "hash": "CCCC", "tracker": "  YTS  "}
        ]}));
        assert_eq!(hits[0].source_name.as_deref(), Some("YTS"));
    }

    #[test]
    fn date_field_does_not_invent_a_title_year() {
        // The API date is the torrent's upload date, not a release year;
        // the year stays whatever the title itself advertises.
        let hit = json!({"title": "Old Film", "hash": "CCCC", "date": "1999-01-01T00:00:00Z"});
        let hits = parse_hits(&json!({"hits": [hit]}));
        assert_eq!(hits[0].year, None);
    }
}
