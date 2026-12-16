//! Torrent title search: YTS first, then 1337x's Movies category.
//!
//! These are `playr`'s main search engines. A hit becomes a magnet link,
//! which `run` plays through the embedded torrent engine exactly like a
//! magnet typed on the command line, so the VPN gate, the session and
//! the purge-on-exit stay in one place. Nothing here talks to a tracker
//! itself; no bytes move until the engine adds the magnet.
//!
//! YTS exposes a JSON API (`list_movies.json`). Each torrent variant it
//! returns carries an infohash but no magnet link, so the magnet is built
//! from the hash the way every YTS client does it, with the public trackers
//! YTS itself advertises.
//!
//! 1337x has no API to speak of. Its Movies category search
//! (`sort-category-search/<title>/Movies/seeders/desc/1/`, the search behind
//! <https://1337x.to/cat/Movies/>) returns an HTML table sorted by seeders;
//! each row links to a detail page whose first magnet href is the download.
//! Only the listing is fetched for `--list`; the detail page is fetched
//! once, when a hit is actually chosen.
//!
//! 1337x sits behind a Cloudflare challenge that often refuses bots
//! outright (HTTP 403, `cf-mitigated: challenge`). Fetches are direct;
//! when challenged, 1337x is simply skipped for that search and the
//! other engines (Knaben covering many of the same trackers, then YTS,
//! then the Archive) still run.
//!
//! A failing engine (site down, Cloudflare challenge, timeout) is logged
//! and skipped rather than failing the search: the caller falls back to
//! the next engine, and finally to the Internet Archive. One dead mirror
//! must not make titles unfindable.

use serde_json::Value;
use tracing::debug;

use crate::error::{Engine, Result};
use crate::media::Height;
use crate::search::{Hit, HitSource, get_text, number, percent_encode};
use crate::util::normalize;

/// YTS movie list API (the JSON endpoint behind <https://yts.pw/>).
const YTS_API: &str = "https://yts.pw/api/v2/list_movies.json";
/// 1337x base URL; its Movies category lives at `/cat/Movies/`.
const X1337_BASE: &str = "https://1337x.to";
/// Public trackers appended to YTS magnets built from a bare infohash.
/// These are the trackers in the `.torrent` files and magnet links YTS
/// itself serves (e.g. on a movie page); the classic `coppersurfer` /
/// `glotorrents` / `openbittorrent` entries older magnet templates carry
/// are dead and only slow peer discovery down.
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

/// Search YTS and 1337x Movies concurrently, best match first within
/// each engine.
///
/// The two fetches overlap (issue #11) instead of stacking their
/// timeouts, but their results are concatenated in order — YTS first,
/// then 1337x — exactly as the old serial loop did: YTS is the main
/// engine, 1337x fills in what YTS does not carry, and `rank`'s stable
/// sort keeps full-key ties in concatenation order. A failed (or
/// panicking) engine contributes no hits instead of an error, so an
/// empty result here means "no torrent match anywhere"; the caller then
/// falls back to the archive.
pub(crate) fn search_all(query: &str, limit: usize, quality: Option<Height>) -> Vec<Hit> {
    let mut hits = search_two_parallel(
        ("YTS", move || search_yts(query, limit)),
        ("1337x", move || search_1337x(query)),
    );

    rank(&mut hits, query);
    apply_quality_cap(&mut hits, quality);
    hits.truncate(limit.max(1));
    hits
}

/// Run two engine searches on scoped threads and concatenate their hits
/// in argument order, whatever order they finish in.
///
/// A search that returns `Err` is logged and skipped, exactly as the
/// serial loop did; a panicking search thread is treated the same way
/// (join failure → logged, contributes nothing) rather than crashing
/// the search. `None` below marks the panicked case.
fn search_two_parallel<F, G>(first: (&'static str, F), second: (&'static str, G)) -> Vec<Hit>
where
    F: FnOnce() -> Result<Vec<Hit>> + Send,
    G: FnOnce() -> Result<Vec<Hit>> + Send,
{
    let (first_name, first) = first;
    let (second_name, second) = second;
    let (first_outcome, second_outcome) = std::thread::scope(|scope| {
        let first_handle = scope.spawn(first);
        let second_handle = scope.spawn(second);
        (first_handle.join().ok(), second_handle.join().ok())
    });
    let mut hits = Vec::new();
    for (name, outcome) in [(first_name, first_outcome), (second_name, second_outcome)] {
        match outcome {
            Some(Ok(found)) => hits.extend(found),
            Some(Err(error)) => {
                debug!(%error, engine = name, "torrent search failed; skipping");
            }
            None => {
                debug!(engine = name, "torrent search panicked; skipping");
            }
        }
    }
    hits
}

/// Build the magnet link for a YTS torrent from its infohash and title.
/// (Covered by unit tests; this module is crate-private, so no doctest.)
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

/// URL of the YTS list query: movies matching `query`, best seeded first.
fn yts_search_url(query: &str, limit: usize) -> String {
    let rows = limit.max(1).saturating_mul(2).min(50);
    format!(
        "{}?query_term={}&limit={rows}&page=1&sort_by=seeds&order_by=desc",
        crate::search::env_or("PLAYR_YTS_URL", YTS_API),
        percent_encode(query.trim(), false)
    )
}

/// Search YTS. One hit per torrent variant (quality), so a 720p and a 1080p
/// rip of the same film are separate, pickable matches.
fn search_yts(query: &str, limit: usize) -> Result<Vec<Hit>> {
    let text = get_text(&yts_search_url(query, limit))?;
    let value: Value =
        serde_json::from_str(&text).map_err(|source| crate::error::Error::SearchJson {
            service: "YTS",
            source,
        })?;
    Ok(parse_yts_movies(&value))
}

/// Whether any YTS `genres` string on `movie` is adult-blocked by
/// [`crate::content_filter`] (pure; missing/non-string genres are clean).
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

/// Parse a YTS `list_movies.json` response into one hit per torrent variant.
/// A response with no `movies` key is an empty result, not an error.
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
        // YTS is a mainstream movies-only index; a movie whose reported
        // genres are themselves adult-blocked never becomes a hit (the
        // engine's moderation title/source check still applies on top).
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

/// URL of the 1337x Movies category search, seeders first: the search form
/// behind <https://1337x.to/cat/Movies/> restricted to a title.
fn x1337_search_url(query: &str) -> String {
    format!(
        "{}/sort-category-search/{}/Movies/seeders/desc/1/",
        x1337_base(),
        percent_encode(query.trim(), false)
    )
}

/// Search 1337x's Movies category. Hits carry the detail-page URL; the
/// magnet is read from that page only if the hit is chosen.
fn search_1337x(query: &str) -> Result<Vec<Hit>> {
    let text = fetch_page(&x1337_search_url(query))?;
    let hits = parse_1337x_listing(&text);
    if hits.is_empty() {
        // Usually a Cloudflare challenge page or a listing-shape change:
        // logged so `-vv` shows why this engine contributed nothing,
        // while the search still falls through to the next engine.
        debug!(query, "1337x listing yielded no hits");
    }
    Ok(hits)
}

/// Fetch one 1337x page directly.
///
/// 1337x often refuses non-browser clients outright with a Cloudflare
/// challenge; that failure simply propagates (the engine is skipped,
/// the next one tried), exactly like any other failed fetch. Knaben
/// covers the same trackers without a challenge.
///
/// # Errors
///
/// Returns [`crate::error::Error::SearchRequestFailed`] when the fetch fails.
pub(crate) fn fetch_page(url: &str) -> Result<String> {
    get_text(url)
}

/// 1337x base URL (PLAYR_X1337_BASE override, used by tests).
fn x1337_base() -> String {
    crate::search::env_or("PLAYR_X1337_BASE", X1337_BASE)
}

/// Parse one row of a 1337x listing: the torrent link and its text, plus the
/// seed count from the `seeds` cell. Rows without a `/torrent/` link (the
/// header, pagination, ads) yield nothing. No HTML parser dependency: the
/// listing table's shape is stable, and the cells are read by class rather
/// than by position so column reordering does not break the parse.
fn parse_1337x_listing(html: &str) -> Vec<Hit> {
    let mut hits = Vec::new();
    for row in html.split("<tr") {
        let Some((href, raw_title)) = torrent_link(row) else {
            continue;
        };
        let title = clean_text(&raw_title);
        if title.is_empty() {
            continue;
        }
        let info = crate::release::parse(&title);
        hits.push(Hit {
            title: title.clone(),
            year: info.year,
            downloads: 0,
            seeds: seed_count(row),
            quality: info.quality,
            season: info.season,
            episode: info.episode,
            episode_end: info.episode_end,
            is_pack: info.is_pack,
            source_name: None,
            source: HitSource::Page {
                url: absolutize(&href),
                engine: Engine::X1337,
            },
        });
    }
    hits
}

/// The first `/torrent/` link in a listing row and the raw markup of its
/// text (still tagged and entity-encoded; [`clean_text`] finishes it).
fn torrent_link(row: &str) -> Option<(String, String)> {
    for (href, after) in hrefs(row) {
        if !href.contains("/torrent/") {
            continue;
        }
        // Text between the end of this anchor's opening tag and its close;
        // the icon anchor ("class=icon") has none and is skipped below.
        let text = after.split_once('>').map_or("", |(_, rest)| {
            rest.split("</a>").next().unwrap_or_default()
        });
        // The row's first torrent link is an icon with no text; the named
        // anchor follows it. Prefer the first link that actually has text.
        if clean_text(text).is_empty() {
            continue;
        }
        return Some((href, text.to_string()));
    }
    None
}

/// Every `href="..."` in `html` as (target, markup after the closing quote).
fn hrefs(html: &str) -> Vec<(String, &str)> {
    let mut found = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find("href=\"").or_else(|| rest.find("href='")) {
        let quote = &rest[start + 5..start + 6];
        let after_open = &rest[start + 6..];
        let Some(end) = after_open.find(quote) else {
            break;
        };
        let target = &after_open[..end];
        if !target.is_empty() {
            found.push((target.to_string(), &after_open[end + 1..]));
        }
        rest = &after_open[end + 1..];
    }
    found
}

/// Seed count from a listing row's seeds cell, matched by class so the
/// leechers column next to it is not mistaken for it.
fn seed_count(row: &str) -> i64 {
    for marker in ["seeds\"", "seed\""] {
        if let Some(at) = row.find(marker) {
            let after = &row[at + marker.len()..];
            let text = after.split('<').next().unwrap_or_default();
            let digits: String = text.chars().filter(char::is_ascii_digit).collect();
            if let Ok(count) = digits.parse() {
                return count;
            }
        }
    }
    0
}

/// The first magnet link in a 1337x detail page, entities decoded
/// (`&amp;` separators are how the href is written in the HTML).
#[must_use]
pub(crate) fn extract_magnet(html: &str) -> Option<String> {
    let start = html.find("magnet:?")?;
    let rest = &html[start..];
    let end = rest
        .find(['"', '\'', '<', ' ', '\t', '\n'])
        .unwrap_or(rest.len());
    let magnet = &rest[..end];
    if magnet.len() > "magnet:?".len() {
        Some(magnet.replace("&amp;", "&"))
    } else {
        None
    }
}

/// Make a possibly relative 1337x href absolute.
fn absolutize(href: &str) -> String {
    if href.starts_with("http://") || href.starts_with("https://") {
        href.to_string()
    } else if let Some(path) = href.strip_prefix('/') {
        format!("{}/{path}", x1337_base())
    } else {
        format!("{}/{href}", x1337_base())
    }
}

/// Strip tags and decode the handful of entities listing titles carry.
fn clean_text(markup: &str) -> String {
    let mut text = String::with_capacity(markup.len());
    let mut in_tag = false;
    for c in markup.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ => {
                if !in_tag {
                    text.push(c);
                }
            }
        }
    }
    text.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Height advertised in a quality label: `"720p"` → 720, `"2160p"` → 2160.
/// Anything else (e.g. YTS's `"3D"`) has no known height.
fn parse_quality_height(label: &str) -> Option<u32> {
    let digits: String = label.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// Sort by title match, then height, then seed health, so an exact title
/// beats a trailer, and an HD rip of the film beats a heavily seeded
/// `DVDRip` of it. Quality outranks seeds deliberately: seed count is a
/// popularity measure, and the most-seeded upload of an old film is
/// routinely a DVD-era rip — ranking by seeds first played exactly that
/// (`Billu` → a 480p `DVDRip` over its 1080p copies). Seeds break ties
/// between variants of the same height. Ranking is over the concatenation
/// of both engines: titles there are release names, which normalise to
/// starting with (not equalling) the query, so the opener usually decides.
pub(crate) fn rank(hits: &mut [Hit], query: &str) {
    let needle = normalize(query);
    // Cached keys: each title is normalised and scored once, not on every
    // comparison. Ordering (score desc, height desc, seeds desc, title asc)
    // is unchanged, and the sort is stable for full ties.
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

/// Drop hits taller than the cap, when that leaves anything. Mirrors the
/// archive's rule: a cap every hit exceeds is ignored rather than
/// returning nothing. Hits with unknown height are kept either way.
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
mod tests {
    use std::time::{Duration, Instant};

    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    const YTS_RESPONSE: &str = r#"{
        "status": "ok",
        "data": {"movie_count": 1, "movies": [{
            "id": 62245, "title": "Sintel", "title_english": "Sintel",
            "title_long": "Sintel (2010)", "year": 2010,
            "torrents": [
                {"hash": "A779FA758F2229586EEBC2E5960EB32FE5659596", "quality": "720p", "seeds": 39, "peers": 8},
                {"hash": "B779FA758F2229586EEBC2E5960EB32FE5659596", "quality": "1080p", "seeds": 120, "peers": 9}
            ]
        }]}
    }"#;

    const LISTING: &str = r#"
        <table class="table-list"><tbody>
        <tr><td class="coll-1 name"><i class="flaticon-hd"></i><a href="/torrent/111/Sintel-2010-1080p/" class="icon"></a><a href="/torrent/111/Sintel-2010-1080p/">Sintel 2010 1080p BluRay x264</a></td>
        <td class="coll-2 time">Jan. 1st '24</td><td class="coll-3 seeds">1,234</td><td class="coll-4 leeches">56</td>
        <td class="coll-5 size">1.4 GB</td><td class="coll-date user"><a href="/user/x/">x</a></td></tr>
        <tr><td class="coll-1 name"><a href="https://1337x.to/torrent/222/Sintel-2010-720p/">Sintel (2010) 720p WEBRip</a></td>
        <td class="coll-2 time">Jan. 2nd '24</td><td class="coll-3 seeds">42</td><td class="coll-4 leeches">3</td>
        <td class="coll-5 size">800 MB</td></tr>
        <tr><td class="coll-1 name"><a href="/cat/Movies/">Movies</a></td></tr>
        </tbody></table>
    "#;

    #[test]
    fn yts_url_targets_the_movie_api() {
        let url = yts_search_url("night of the living dead", 10);
        assert!(
            url.starts_with("https://yts.pw/api/v2/list_movies.json?"),
            "{url}"
        );
        assert!(
            url.contains("query_term=night%20of%20the%20living%20dead"),
            "{url}"
        );
        assert!(url.contains("sort_by=seeds"), "{url}");
    }

    #[test]
    fn x1337_url_searches_the_movies_category_by_seeders() {
        let url = x1337_search_url("sintel");
        assert_eq!(
            url,
            "https://1337x.to/sort-category-search/sintel/Movies/seeders/desc/1/"
        );
    }

    #[test]
    fn yts_magnet_is_built_from_the_hash_with_trackers() {
        let magnet = magnet_from_hash("A779FA758F2229586EEBC2E5960EB32FE5659596", "Sintel (2010)");
        assert!(
            magnet.starts_with("magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596"),
            "{magnet}"
        );
        assert!(magnet.contains("&dn=Sintel%20%282010%29"), "{magnet}");
        assert!(
            magnet.contains("&tr=udp%3A%2F%2Fopen.demonii.com%3A1337%2Fannounce"),
            "{magnet}"
        );
        assert!(
            magnet.contains("&tr=udp%3A%2F%2Ftracker.dler.org%3A6969%2Fannounce"),
            "{magnet}"
        );
        assert!(
            !magnet.contains("coppersurfer"),
            "dead trackers must not be advertised: {magnet}"
        );
    }

    #[test]
    fn yts_response_becomes_one_hit_per_torrent_variant() {
        let value: Value = serde_json::from_str(YTS_RESPONSE).expect("fixture parses");
        let hits = parse_yts_movies(&value);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].title, "Sintel");
        assert_eq!(hits[0].year, Some(2010));
        assert_eq!(hits[0].quality, Some(720));
        assert_eq!(hits[0].seeds, 39);
        assert_eq!(hits[1].quality, Some(1080));
        // Direct-engine hits carry no aggregator tracker name.
        assert_eq!(hits[0].source_name, None);
        assert_eq!(hits[0].describe(), "Sintel (2010) [720p · YTS · 39 seeds]");
        assert!(matches!(
            &hits[0].source,
            HitSource::Magnet {
                engine: Engine::Yts,
                ..
            }
        ));
    }

    #[test]
    fn yts_movies_with_blocked_genres_are_skipped() {
        let value = json!({"data": {"movies": [
            {"title": "Clean Film", "year": 2020, "genres": ["Drama", "Comedy"],
             "torrents": [{"hash": "AAAA", "quality": "720p", "seeds": 1}]},
            {"title": "Shady Film", "year": 2020, "genres": ["Drama", "Porn"],
             "torrents": [{"hash": "BBBB", "quality": "720p", "seeds": 99}]},
            {"title": "Genreless Film", "year": 2020,
             "torrents": [{"hash": "CCCC", "quality": "720p", "seeds": 2}]}
        ]}});
        let hits = parse_yts_movies(&value);
        let titles: Vec<&str> = hits.iter().map(|hit| hit.title.as_str()).collect();
        assert_eq!(titles, ["Clean Film", "Genreless Film"], "{hits:?}");
        assert!(yts_genres_blocked(&value["data"]["movies"][1]));
        assert!(!yts_genres_blocked(&value["data"]["movies"][0]));
        assert!(!yts_genres_blocked(&json!({})));
        assert!(!yts_genres_blocked(&json!({"genres": "Porn"})));
    }

    #[test]
    fn yts_empty_response_is_no_hits_not_an_error() {
        let empty = json!({"status": "ok", "data": {"movie_count": 0}});
        assert_eq!(parse_yts_movies(&empty).len(), 0);
    }

    #[test]
    fn listing_rows_become_page_hits_with_seeds_and_quality() {
        let hits = parse_1337x_listing(LISTING);
        assert_eq!(hits.len(), 2, "{hits:?}");
        assert_eq!(hits[0].title, "Sintel 2010 1080p BluRay x264");
        assert_eq!(hits[0].year, Some(2010));
        assert_eq!(hits[0].quality, Some(1080));
        assert_eq!(hits[0].seeds, 1234);
        assert_eq!(
            hits[0].source,
            HitSource::Page {
                url: "https://1337x.to/torrent/111/Sintel-2010-1080p/".to_string(),
                engine: Engine::X1337,
            }
        );
        assert_eq!(
            hits[0].describe(),
            "Sintel 2010 1080p BluRay x264 [1080p · 1337x · 1234 seeds]"
        );
        assert_eq!(hits[1].seeds, 42);
        assert_eq!(hits[1].quality, Some(720));
        assert_eq!(hits[0].source_name, None);
    }

    #[test]
    fn episode_hits_carry_season_and_describe_shows_it() {
        let listing = r#"<table><tbody><tr><td class="coll-1 name"><a href="/torrent/333/Breaking-Bad-S01E02/">Breaking Bad S01E02 1080p WEBRip</a></td><td class="coll-3 seeds">77</td></tr></tbody></table>"#;
        let hits = parse_1337x_listing(listing);
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!((hits[0].season, hits[0].episode), (Some(1), Some(2)));
        // The title already spells S01E02, so describe does not repeat it.
        assert_eq!(
            hits[0].describe(),
            "Breaking Bad S01E02 1080p WEBRip [1080p · 1337x · 77 seeds]"
        );

        // A hit whose title omits the marker gets it appended.
        let mut bare = hits[0].clone();
        bare.title = "Breaking Bad 1080p WEBRip".to_string();
        assert_eq!(
            bare.describe(),
            "Breaking Bad 1080p WEBRip S01E02 [1080p · 1337x · 77 seeds]"
        );
    }

    #[test]
    fn magnet_is_extracted_and_entities_decoded() {
        let page = r#"<div class="detail magnet"><a href="magnet:?xt=urn:btih:ABC&amp;dn=Sintel&amp;tr=udp%3A%2F%2Fx">Magnet</a></div>"#;
        assert_eq!(
            extract_magnet(page).as_deref(),
            Some("magnet:?xt=urn:btih:ABC&dn=Sintel&tr=udp%3A%2F%2Fx")
        );
        assert_eq!(extract_magnet("<p>no magnet here</p>"), None);
    }

    #[test]
    fn healthy_exact_match_ranks_first_and_cap_is_respected() {
        let hit = |title: &str, seeds: i64, quality: u32| Hit {
            title: title.to_string(),
            year: None,
            downloads: 0,
            seeds,
            quality: Some(quality),
            season: None,
            episode: None,
            episode_end: None,
            is_pack: false,
            source_name: None,
            source: HitSource::Magnet {
                magnet: "magnet:?xt=urn:btih:deadbeef".to_string(),
                engine: Engine::Yts,
            },
        };
        let mut hits = vec![
            hit("Sintel Trailer 1080p", 9000, 1080),
            hit("Sintel 2010 2160p", 5, 2160),
            hit("Sintel", 120, 1080),
            hit("Sintel 2010 720p", 300, 720),
        ];
        rank(&mut hits, "sintel");
        // Exact title first regardless of seeds; among the rest, height
        // outranks seed count, so the 2160p rip beats the well-seeded 720p,
        // and the trailer (score 0) is last despite its seeds.
        assert_eq!(hits[0].title, "Sintel");
        assert_eq!(hits[1].quality, Some(2160));
        assert_eq!(hits[2].seeds, 300);
        assert_eq!(hits[3].title, "Sintel Trailer 1080p");

        apply_quality_cap(&mut hits, Height::new(720));
        assert!(hits.iter().all(|h| h.quality == Some(720)), "{hits:?}");
    }

    #[test]
    fn seeded_dvdrip_does_not_outrank_hd() {
        // Regression: `playr "Billu"` played a 480p DVDRip because it had
        // the most seeds, over the film's HD copies.
        assert_eq!(
            crate::release::parse("Billu Barber 2009 Dv Drip X264 AAC-Wanxsz").quality,
            Some(480)
        );
        let rip = Hit {
            title: "Billu Barber 2009 Dv Drip X264 AAC-Wanxsz".to_string(),
            year: Some(2009),
            downloads: 0,
            seeds: 9000,
            quality: crate::release::parse("Billu Barber 2009 Dv Drip X264 AAC-Wanxsz").quality,
            season: None,
            episode: None,
            episode_end: None,
            is_pack: false,
            source_name: None,
            source: HitSource::Magnet {
                magnet: "magnet:?xt=urn:btih:deadbeef".to_string(),
                engine: Engine::X1337,
            },
        };
        let hd = Hit {
            title: "Billu 2009 1080p BluRay x264".to_string(),
            year: Some(2009),
            downloads: 0,
            seeds: 3,
            quality: Some(1080),
            season: None,
            episode: None,
            episode_end: None,
            is_pack: false,
            source_name: None,
            source: HitSource::Magnet {
                magnet: "magnet:?xt=urn:btih:cafebabe".to_string(),
                engine: Engine::X1337,
            },
        };
        let mut hits = vec![rip, hd];
        rank(&mut hits, "billu");
        assert_eq!(hits[0].quality, Some(1080), "{hits:?}");
        assert_eq!(hits[1].quality, Some(480), "{hits:?}");
    }

    #[test]
    fn cap_above_every_hit_is_ignored() {
        let mut hits = vec![Hit {
            title: "Sintel".to_string(),
            year: None,
            downloads: 0,
            seeds: 1,
            quality: Some(2160),
            season: None,
            episode: None,
            episode_end: None,
            is_pack: false,
            source_name: None,
            source: HitSource::Magnet {
                magnet: "magnet:?xt=urn:btih:deadbeef".to_string(),
                engine: Engine::Yts,
            },
        }];
        apply_quality_cap(&mut hits, Height::new(720));
        assert_eq!(hits.len(), 1);
    }

    fn fake_hit(title: &str) -> Hit {
        Hit {
            title: title.to_string(),
            year: None,
            downloads: 0,
            seeds: 0,
            quality: None,
            season: None,
            episode: None,
            episode_end: None,
            is_pack: false,
            source_name: None,
            source: HitSource::Magnet {
                magnet: "magnet:?xt=urn:btih:deadbeef".to_string(),
                engine: Engine::Yts,
            },
        }
    }

    #[test]
    fn parallel_pair_overlaps_delays_and_keeps_argument_order() {
        // Serial baseline for 2x200 ms would be ~400 ms; overlapping
        // must land well under that (generous 350 ms bound), with the
        // slower first search still concatenated first.
        let start = Instant::now();
        let hits = search_two_parallel(
            ("YTS", || {
                std::thread::sleep(Duration::from_millis(200));
                Ok(vec![fake_hit("Sintel YTS")])
            }),
            ("1337x", || {
                std::thread::sleep(Duration::from_millis(200));
                Ok(vec![fake_hit("Sintel 1337x")])
            }),
        );
        let elapsed = start.elapsed();
        eprintln!("torrent pair parallel (2x200ms): {elapsed:?}");
        let titles: Vec<&str> = hits.iter().map(|hit| hit.title.as_str()).collect();
        assert_eq!(titles, ["Sintel YTS", "Sintel 1337x"]);
        assert!(
            elapsed >= Duration::from_millis(150),
            "delays should have elapsed: {elapsed:?}"
        );
        assert!(
            elapsed < Duration::from_millis(350),
            "parallel pair must beat the ~400 ms serial sum: {elapsed:?}"
        );
    }

    #[test]
    fn parallel_pair_skips_failures_and_panics() {
        // First engine fails, second answers instantly but must still
        // land alone; then a panicking first engine likewise.
        let hits = search_two_parallel(
            ("YTS", || {
                Err(crate::error::Error::SearchRequestFailed {
                    detail: "fake failure".to_string(),
                })
            }),
            ("1337x", || Ok(vec![fake_hit("Sintel 1337x")])),
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "Sintel 1337x");

        let hits = search_two_parallel(
            ("YTS", || panic!("fake YTS panic")),
            ("1337x", || Ok(vec![fake_hit("Sintel 1337x")])),
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "Sintel 1337x");
    }

    // The hand-rolled HTML parsers must never panic on arbitrary page
    // content (including invalid UTF-8 boundaries around href/quote scans).
    proptest::proptest! {
        #[test]
        fn parsers_never_panic_on_arbitrary_html(html in ".*") {
            let hits = parse_1337x_listing(&html);
            for hit in &hits {
                prop_assert!(!hit.title.is_empty());
            }
            let _ = extract_magnet(&html);
            let _ = hrefs(&html);
            let _ = clean_text(&html);
            let _ = seed_count(&html);
            let _ = crate::release::parse(&html).quality;
            let _ = crate::release::parse(&html).year;
        }

        #[test]
        fn extracted_magnets_decode_entities(html in ".*") {
            if let Some(magnet) = extract_magnet(&html) {
                prop_assert!(magnet.starts_with("magnet:?"));
                prop_assert!(!magnet.contains("&amp;"));
            }
        }
    }
}
