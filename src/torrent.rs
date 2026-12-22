use serde_json::Value;
use tracing::debug;

use crate::error::{Engine, Result};
use crate::media::Height;
use crate::search::{Hit, HitSource, get_text, number, percent_encode};
use crate::util::normalize;

mod size_filter;

const YTS_API: &str = "https://yts.pw/api/v2/list_movies.json";
const TRACKERS: &[&str] = &[
    "udp://tracker.opentrackr.org:1337/announce",
    "udp://tracker.torrent.eu.org:451/announce",
    "udp://tracker.dler.org:6969/announce",
    "udp://open.stealth.si:80/announce",
    "udp://open.demonii.com:1337/announce",
    "udp://open.dstud.io:6969/announce",
    "udp://tracker.srv00.com:6969/announce",
    "https://tracker.moeblog.cn:443/announce",
    "https://tracker.zhuqiy.com:443/announce",
    "https://tracker.pmman.tech:443/announce",
];

pub(crate) fn search_all(query: &str, limit: usize, quality: Option<Height>) -> Vec<Hit> {
    let mut hits = match search_yts(query, limit) {
        Ok(found) => found,
        Err(error) => {
            debug!(%error, engine = "YTS", "torrent search failed; skipping");
            Vec::new()
        }
    };

    rank(&mut hits, query);
    apply_quality_cap(&mut hits, quality);
    hits.truncate(limit.max(1));
    hits
}

#[must_use]
pub(crate) fn magnet_from_hash(hash: &str, display_name: &str) -> String {
    let mut magnet = format!(
        "magnet:?xt=urn:btih:{}&dn={}",
        hash.to_ascii_lowercase(),
        percent_encode(display_name, false)
    );
    for tracker in TRACKERS {
        magnet.push_str("&tr=");
        magnet.push_str(&percent_encode(tracker, false));
    }
    magnet
}

fn yts_search_url(query: &str, limit: usize) -> String {
    let rows = limit.max(1).saturating_mul(2).min(50);
    format!(
        "{}?query_term={}&limit={rows}&page=1&sort_by=seeds&order_by=desc",
        crate::search::env_or("PLAYR_YTS_URL", YTS_API),
        percent_encode(query.trim(), false)
    )
}

fn search_yts(query: &str, limit: usize) -> Result<Vec<Hit>> {
    let text = get_text(&yts_search_url(query, limit))?;
    let value: Value =
        serde_json::from_str(&text).map_err(|source| crate::error::Error::SearchJson {
            service: "YTS",
            source,
        })?;
    Ok(parse_yts_movies(&value))
}

fn yts_genres_blocked(movie: &Value) -> bool {
    movie
        .get("genres")
        .and_then(Value::as_array)
        .is_some_and(|genres| {
            genres
                .iter()
                .filter_map(Value::as_str)
                .any(|genre| crate::content_filter::is_blocked_for_query(genre, ""))
        })
}

fn parse_yts_movies(value: &Value) -> Vec<Hit> {
    let Some(movies) = value
        .get("data")
        .and_then(|data| data.get("movies"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };

    let mut hits = Vec::new();
    for movie in movies {
        let title = movie
            .get("title_english")
            .and_then(Value::as_str)
            .or_else(|| movie.get("title").and_then(Value::as_str))
            .unwrap_or("Unknown title")
            .to_string();
        let display = movie
            .get("title_long")
            .and_then(Value::as_str)
            .map_or_else(|| title.clone(), str::to_owned);
        let year = movie.get("year").and_then(number);
        if yts_genres_blocked(movie) {
            continue;
        }
        let Some(torrents) = movie.get("torrents").and_then(Value::as_array) else {
            continue;
        };
        for torrent in torrents {
            let Some(hash) = torrent.get("hash").and_then(Value::as_str) else {
                continue;
            };
            if hash.is_empty() {
                continue;
            }
            if size_filter::hide_oversized_yts_torrent(torrent) {
                continue;
            }
            hits.push(Hit {
                title: title.clone(),
                year,
                downloads: 0,
                seeds: torrent.get("seeds").and_then(number).unwrap_or(0),
                quality: torrent
                    .get("quality")
                    .and_then(Value::as_str)
                    .and_then(parse_quality_height),
                season: None,
                episode: None,
                episode_end: None,
                is_pack: false,
                source_name: None,
                source: HitSource::Magnet {
                    magnet: magnet_from_hash(hash, &display),
                    engine: Engine::Yts,
                },
            });
        }
    }
    hits
}

fn parse_quality_height(label: &str) -> Option<u32> {
    let digits: String = label.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

pub(crate) fn rank(hits: &mut [Hit], query: &str) {
    let needle = normalize(query);
    hits.sort_by_cached_key(|hit| {
        (
            std::cmp::Reverse(crate::util::title_score(
                &hit.title,
                &needle,
                crate::util::PreviewPolicy::Reject,
            )),
            std::cmp::Reverse(hit.quality.unwrap_or(0)),
            std::cmp::Reverse(hit.seeds),
            hit.title.clone(),
        )
    });
}

pub(crate) fn apply_quality_cap(hits: &mut Vec<Hit>, quality: Option<Height>) {
    let Some(cap) = quality else {
        return;
    };
    let capped: Vec<Hit> = hits
        .iter()
        .filter(|hit| hit.quality.is_none_or(|height| height <= cap.get()))
        .cloned()
        .collect();
    if !capped.is_empty() {
        *hits = capped;
    }
}

#[cfg(test)]
mod size_filter_tests;
#[cfg(test)]
mod tests;
