use serde_json::Value;

use crate::engine::{SearchContext, SearchEngine};
use crate::error::{Engine, Error, Result};
use crate::media_limit::should_hide_oversized_movie;
use crate::search::{Hit, HitSource, env_or, get_text, number, percent_encode};
use crate::torrent::magnet_from_hash;

const KNABEN_API: &str = "https://api.knaben.org/v2/search";

pub(crate) struct KnabenEngine;

impl SearchEngine for KnabenEngine {
    fn name(&self) -> &'static str {
        "Knaben"
    }

    fn search(&self, context: &SearchContext, query: &str) -> Result<Vec<Hit>> {
        search(query, context.limit, context.season, context.episode)
    }
}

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

fn search_url(query: &str, limit: usize, season: Option<u32>, episode: Option<u32>) -> String {
    let rows = limit.max(1).saturating_mul(4).min(100);
    format!(
        "{}?q={}&o=seeders&d=desc&s={rows}",
        env_or("PLAYR_KNABEN_URL", KNABEN_API),
        percent_encode(&query_with_episode(query, season, episode), false)
    )
}

fn query_with_episode(query: &str, season: Option<u32>, episode: Option<u32>) -> String {
    let query = query.trim();
    match (season, episode) {
        (Some(season), Some(episode)) if query.is_empty() => format!("s{season:02}e{episode:02}"),
        (Some(season), Some(episode)) => format!("{query} s{season:02}e{episode:02}"),
        _ => query.to_string(),
    }
}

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
        let advertised_bytes = hit
            .get("bytes")
            .and_then(number)
            .and_then(|bytes| u64::try_from(bytes).ok());
        if should_hide_oversized_movie(info.season, info.episode, info.is_pack, advertised_bytes) {
            continue;
        }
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

fn magnet_for(hit: &Value, title: &str) -> Option<String> {
    for key in ["magnetUrl", "magnet_url", "magnet"] {
        if let Some(magnet) = hit.get(key).and_then(Value::as_str)
            && magnet.starts_with("magnet:?")
        {
            return Some(magnet.to_string());
        }
    }
    for key in ["hash", "infoHash", "infohash"] {
        if let Some(hash) = hit.get(key).and_then(Value::as_str)
            && !hash.trim().is_empty()
        {
            return Some(magnet_from_hash(hash.trim(), title));
        }
    }
    None
}

fn tracker_name(hit: &Value) -> Option<String> {
    hit.get("tracker")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(ToString::to_string)
}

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
        let hits = parse_hits(&json!({"hits": [
            {"title": "Old Film", "hash": "CCCC", "tracker": "  YTS  "}
        ]}));
        assert_eq!(hits[0].source_name.as_deref(), Some("YTS"));
    }

    #[test]
    fn date_field_does_not_invent_a_title_year() {
        let hit = json!({"title": "Old Film", "hash": "CCCC", "date": "1999-01-01T00:00:00Z"});
        let hits = parse_hits(&json!({"hits": [hit]}));
        assert_eq!(hits[0].year, None);
    }

    #[test]
    fn oversized_movie_hits_are_skipped_at_the_parse_boundary() {
        let cap = crate::media_limit::MAX_REMOTE_VIDEO_BYTES;
        let value = json!({"hits": [
            {"title": "The Odyssey 2026 2160p", "hash": "AAAA",
             "bytes": 78_300_000_000u64},
            {"title": "Small Film 2024 1080p", "hash": "BBBB",
             "bytes": 1_400_000_000u64},
            {"title": "Boundary Film 2024 1080p", "hash": "CCCC", "bytes": cap},
            {"title": "One Byte Over 2024 1080p", "hash": "DDDD", "bytes": cap + 1},
            {"title": "String Size 2024 1080p", "hash": "EEEE",
             "bytes": (cap + 1).to_string()},
            {"title": "Unknown Size 2024 1080p", "hash": "FFFF"},
            {"title": "Negative Size 2024 1080p", "hash": "GGGG", "bytes": -1}
        ]});
        let hits = parse_hits(&value);
        let titles: Vec<&str> = hits.iter().map(|hit| hit.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Small Film 2024 1080p",
                "Boundary Film 2024 1080p",
                "Unknown Size 2024 1080p",
                "Negative Size 2024 1080p",
            ],
            "{hits:?}"
        );
    }

    #[test]
    fn oversized_totals_on_episode_and_pack_hits_are_kept() {
        let huge = 78_300_000_000u64;
        let value = json!({"hits": [
            {"title": "Breaking Bad S01E02 1080p WEBRip", "hash": "AAAA",
             "bytes": huge},
            {"title": "Breaking Bad S01 1080p WEBRip", "hash": "BBBB",
             "bytes": huge},
            {"title": "Some Show Season 1 Complete 720p", "hash": "CCCC",
             "bytes": "78300000000"}
        ]});
        let hits = parse_hits(&value);
        assert_eq!(hits.len(), 3, "{hits:?}");
        assert_eq!((hits[0].season, hits[0].episode), (Some(1), Some(2)));
        assert!(hits[1].is_pack, "{hits:?}");
        assert!(hits[2].is_pack, "{hits:?}");
    }
}
