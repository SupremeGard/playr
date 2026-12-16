//! Title search: the torrent indexes ([`crate::torrent`]: YTS, then 1337x
//! Movies) are the main engine, with the Internet Archive as a fallback.
//!
//! `playr find` needs something yt-dlp cannot provide: turning a title into a
//! playable source. The torrent engines from [`crate::torrent`] turn a title
//! into a magnet link, which `run` plays through the embedded torrent
//! engine behind its VPN gate; the
//! Internet Archive exposes a JSON search API, so this module queries it over
//! HTTPS (ureq) and picks the best playable file from the entry's metadata for
//! when no torrent match exists. No DRM.

use std::fmt::Write as _;
use std::time::Duration;

use serde_json::Value;
use tracing::debug;

use crate::error::{Engine, Error, Result};
use crate::media::Height;
use crate::util::normalize;

/// Endpoint that returns matching catalog entries.
const SEARCH_API: &str = "https://archive.org/advancedsearch.php";
/// Endpoint that lists the files inside one catalog entry.
const METADATA_API: &str = "https://archive.org/metadata";

/// Curated collections whose contents are public domain or openly licensed.
///
/// This is a positive allowlist on purpose. Self-declared `licenseurl` values
/// are not evidence: unlicensed uploads in `opensource_movies` and
/// `folksoundomy_movies_y2k` carry public-domain marks nobody verified.
const LICENSED_COLLECTIONS: &str = concat!(
    "collection:feature_films OR collection:prelinger OR collection:classic_tv ",
    "OR collection:open-film-trust OR collection:silent_films ",
    "OR collection:fedflix OR collection:universal_newsreels OR collection:avgeeks"
);

/// Container extensions a player can open directly.
const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mkv", "webm", "ogv", "avi", "mov", "mpg", "mpeg", "ts",
];

/// Where a hit's playable source comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub(crate) enum HitSource {
    /// An Internet Archive entry; the identifier fetches its metadata.
    Archive {
        /// Internet Archive identifier.
        identifier: String,
    },
    /// A magnet link already known without another request (YTS).
    Magnet {
        /// Full `magnet:?xt=...` URI.
        magnet: String,
        /// Engine that produced it, for display.
        engine: Engine,
    },
    /// A torrent detail page carrying the magnet link (1337x); the magnet is
    /// fetched only once this hit is actually chosen.
    Page {
        /// Absolute URL of the detail page.
        url: String,
        /// Engine that produced it, for display.
        engine: Engine,
    },
}

/// One matching entry, from whichever engine found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Hit {
    /// Display title (for torrent hits, the release/movie name).
    pub title: String,
    /// Publication year, when the source knows it.
    pub year: Option<i64>,
    /// Download count (archive.org), used to break ties between similar titles.
    pub downloads: i64,
    /// Seed count (torrent engines), used to break ties like `downloads`.
    pub seeds: i64,
    /// Video height in pixels when the source advertises one (e.g. `1080p`).
    pub quality: Option<u32>,
    /// Season number parsed from the release name, when present.
    pub season: Option<u32>,
    /// Episode number within the season, when present.
    pub episode: Option<u32>,
    /// Last episode of a parsed episode range, when present.
    pub episode_end: Option<u32>,
    /// Whole-season pack (season present, no episode).
    pub is_pack: bool,
    /// Tracker/site name as reported by the aggregating engine
    /// (Knaben `tracker`, e.g. `"1337x"` / `"YTS"`), for moderation
    /// source checks. `None` for archive hits and for direct-engine
    /// hits, whose engine is already carried by [`HitSource`].
    pub source_name: Option<String>,
    /// Where the playable source comes from.
    pub source: HitSource,
}

impl Hit {
    /// One-line description for `--list`.
    #[must_use]
    pub(crate) fn describe(&self) -> String {
        // Release names carry their year already ("Sintel 2010 1080p ...");
        // appending it again would only stutter.
        let base = match self.year {
            Some(year) if !self.title.contains(&year.to_string()) => {
                format!("{} ({year})", self.title)
            }
            _ => self.title.clone(),
        };
        // Show the parsed SxxExx unless the title already carries it
        // (1337x/Knaben release names usually spell it out).
        let base = match self.episode_label() {
            Some(label)
                if !base
                    .to_ascii_lowercase()
                    .contains(&label.to_ascii_lowercase()) =>
            {
                format!("{base} {label}")
            }
            _ => base,
        };
        let engine = match &self.source {
            HitSource::Archive { .. } => None,
            HitSource::Magnet { engine, .. } | HitSource::Page { engine, .. } => Some(*engine),
        };
        let Some(engine) = engine else {
            return base;
        };
        let mut tags = Vec::new();
        if let Some(quality) = self.quality {
            tags.push(format!("{quality}p"));
        }
        tags.push(engine.to_string());
        if self.seeds > 0 {
            tags.push(format!("{} seeds", self.seeds));
        }
        format!("{base} [{}]", tags.join(" · "))
    }

    /// One-line chosen-source log: which website/engine supplied this
    /// hit and the playable URL it resolved to (page URL included for
    /// detail-page engines, whose resolved source differs from the
    /// listing the user picked from).
    #[must_use]
    pub(crate) fn source_log_line(&self, source: &Source) -> String {
        match &self.source {
            HitSource::Archive { identifier } => {
                format!("engine=Archive id={identifier} url={}", source.url)
            }
            HitSource::Magnet { engine, .. } => {
                format!("engine={engine} kind=magnet url={}", source.url)
            }
            HitSource::Page { url, engine } => {
                format!("engine={engine} page={url} source={}", source.url)
            }
        }
    }

    /// `S01E02` (or `S01E02-E03` / bare `S01`) label for [`Hit::describe`].
    fn episode_label(&self) -> Option<String> {
        match (self.season, self.episode) {
            (Some(season), Some(episode)) => {
                let range = self
                    .episode_end
                    .map_or_else(String::new, |end| format!("-E{end:02}"));
                Some(format!("S{season:02}E{episode:02}{range}"))
            }
            (Some(season), None) => Some(format!("S{season:02}")),
            (None, Some(episode)) => Some(format!("E{episode:02}")),
            (None, None) => None,
        }
    }
}

/// A playable file inside a catalog entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Source {
    /// Direct HTTP URL the player can open.
    pub url: String,
    /// Catalog title, for logging.
    pub title: String,
}

/// Search the film collection, best match first.
///
/// `limit` caps how many hits are returned; the request asks for more than that
/// so that ranking by title relevance and popularity has something to choose
/// from.
///
/// # Errors
///
/// Returns [`Error::SearchRequestFailed`] when
/// the request fails, [`Error::SearchNoResultList`] when the
/// response is not the expected result list, [`Error::SearchJson`] when the
/// response is not readable JSON, and [`Error::Io`] for other subprocess
/// failures.
pub(crate) fn search(query: &str, limit: usize) -> Result<Vec<Hit>> {
    let rows = limit.max(1).saturating_mul(4).min(100);
    let url = search_url(query, rows);

    let value = get_json(&url)?;
    let docs = value
        .get("response")
        .and_then(|response| response.get("docs"))
        .and_then(Value::as_array)
        .ok_or(Error::SearchNoResultList)?;

    let mut hits: Vec<Hit> = docs.iter().filter_map(parse_hit).collect();
    rank(&mut hits, query);
    hits.truncate(limit.max(1));
    Ok(hits)
}

/// Query restricted to entries with a declared licence or a curated public
/// domain collection.
///
/// Only curated collections are searched.
///
/// The Archive hosts unlicensed copies of commercial films in user-upload
/// buckets, some with a self-declared public-domain mark. A `licenseurl` filter
/// therefore proves nothing, so the query is limited to collections with an
/// editorial or rights review. A title search must not turn into a piracy
/// search by accident, even at the cost of missing some legitimate items.
fn search_url(query: &str, rows: usize) -> String {
    let expression = format!("title:({query}) AND mediatype:(movies) AND ({LICENSED_COLLECTIONS})");
    let mut url = search_api();
    // Writing to a String is infallible; the Result is intentionally ignored.
    let _ = write!(
        url,
        "?q={}&fl[]=identifier&fl[]=title&fl[]=year&fl[]=downloads&rows={rows}&page=1&output=json",
        percent_encode(&expression, false)
    );
    url
}

/// Resolve the playable source for one hit, whatever engine produced it.
///
/// For an archive hit, `quality` is a height cap in pixels; when every file
/// is taller than the cap the cap is ignored rather than returning nothing.
/// Torrent hits already had the cap applied by [`crate::torrent`]: a magnet
/// hit needs no further request, stub-page hits fetch their detail page here.
///
/// # Errors
///
/// Returns [`Error::SearchRequestFailed`] when a
/// needed page/metadata request fails, [`Error::NoMagnetOnPage`] when a
/// detail page carries no magnet link, [`Error::NoMatch`] when an archive
/// entry has no playable file, and [`Error::Io`] for other subprocess failures.
pub(crate) fn best_source(hit: &Hit, quality: Option<Height>) -> Result<Source> {
    match &hit.source {
        HitSource::Magnet { magnet, engine } => {
            debug!(engine = %engine, "torrent match");
            Ok(Source {
                url: magnet.clone(),
                title: hit.title.clone(),
            })
        }
        HitSource::Page { url, engine } => {
            let html = crate::torrent::fetch_page(url)?;
            let magnet =
                crate::torrent::extract_magnet(&html).ok_or_else(|| Error::NoMagnetOnPage {
                    engine: *engine,
                    url: url.clone(),
                })?;
            debug!(engine = %engine, "torrent match");
            Ok(Source {
                url: magnet,
                title: hit.title.clone(),
            })
        }
        HitSource::Archive { identifier } => archive_source(hit, identifier, quality),
    }
}

fn archive_source(hit: &Hit, identifier: &str, quality: Option<Height>) -> Result<Source> {
    let url = format!("{}/{}", metadata_api(), percent_encode(identifier, false));
    let value = get_json(&url)?;
    let files = value
        .get("files")
        .and_then(Value::as_array)
        .ok_or_else(|| Error::SearchNoFileList {
            identifier: identifier.to_string(),
        })?;

    let choice = choose_file(files, quality).ok_or_else(|| Error::NoMatch(hit.title.clone()))?;
    debug!(file = %choice.name, height = choice.height, bytes = choice.size, "catalog file");

    let mut source = String::from("https://archive.org/download/");
    // Writing to a String is infallible; the Result is intentionally ignored.
    let _ = write!(
        source,
        "{}/{}",
        percent_encode(identifier, false),
        percent_encode(&choice.name, true)
    );

    Ok(Source {
        url: source,
        title: hit.title.clone(),
    })
}

/// A video file inside a catalog entry.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Choice {
    name: String,
    height: u32,
    size: u64,
}

fn parse_hit(doc: &Value) -> Option<Hit> {
    let identifier = doc.get("identifier")?.as_str()?.to_owned();
    let title = doc
        .get("title")
        .and_then(Value::as_str)
        .map_or_else(|| identifier.clone(), str::to_owned);
    Some(Hit {
        title,
        year: doc.get("year").and_then(number),
        downloads: doc.get("downloads").and_then(number).unwrap_or(0),
        seeds: 0,
        quality: None,
        season: None,
        episode: None,
        episode_end: None,
        is_pack: false,
        source_name: None,
        source: HitSource::Archive { identifier },
    })
}

/// Sort by title match, then popularity, so an exact title beats a trailer.
fn rank(hits: &mut [Hit], query: &str) {
    let needle = normalize(query);
    // Cached keys: each title is normalised and scored once, not on every
    // comparison. Ordering (score desc, downloads desc, title asc) is
    // unchanged, and the sort is stable for full ties.
    hits.sort_by_cached_key(|hit| {
        (
            std::cmp::Reverse(crate::util::title_score(
                &hit.title,
                &needle,
                crate::util::PreviewPolicy::Allow,
            )),
            std::cmp::Reverse(hit.downloads),
            hit.title.clone(),
        )
    });
}

fn parse_file(file: &Value) -> Option<Choice> {
    let name = file.get("name")?.as_str()?.to_owned();
    if file.get("private").and_then(Value::as_str) == Some("true") {
        return None;
    }

    let extension = name.rsplit_once('.')?.1.to_ascii_lowercase();
    if !VIDEO_EXTENSIONS.contains(&extension.as_str()) {
        return None;
    }

    Some(Choice {
        name,
        height: file
            .get("height")
            .and_then(number)
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0),
        size: file
            .get("size")
            .and_then(number)
            .and_then(|n| u64::try_from(n).ok())
            .unwrap_or(0),
    })
}

/// File-name tokens advertising a trailer/sample/teaser preview rather
/// than the feature itself. Archive entries bundle previews next to the
/// film, and a preview rip can be taller than the feature's own file.
const PREVIEW_TOKENS: &[&str] = &[
    "sample", "samples", "trailer", "trailers", "teaser", "teasers", "proof", "proofs", "preview",
    "previews",
];

/// Whether `token` (already normalised) is release junk with no title
/// meaning (year, resolution, codec, episode code). Used only by
/// [`is_preview_name`]'s title-start guard.
fn is_release_junk_token(token: &str) -> bool {
    if token.bytes().all(|byte| byte.is_ascii_digit()) {
        return true;
    }
    if token.len() > 1
        && token.ends_with('p')
        && token[..token.len() - 1]
            .bytes()
            .all(|byte| byte.is_ascii_digit())
    {
        return true;
    }
    if let Some(rest) = token.strip_prefix('s') {
        let all_digits =
            |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
        if all_digits(rest) {
            return true;
        }
        if let Some((season_digits, episode_digits)) = rest.split_once('e') {
            return all_digits(season_digits) && all_digits(episode_digits);
        }
    }
    token
        .strip_prefix('e')
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()))
        || matches!(
            token,
            "4k" | "uhd"
                | "bluray"
                | "brrip"
                | "bdrip"
                | "dvdrip"
                | "webrip"
                | "web"
                | "hdtv"
                | "x264"
                | "x265"
                | "h264"
                | "h265"
                | "hevc"
                | "aac"
                | "ac3"
                | "dts"
                | "proper"
                | "repack"
        )
}

/// Whether the file name `name` advertises a preview. Whole tokens only,
/// matched on the stem. Title-start guard: a sole marker in first
/// position followed by at least two further title tokens reads as part
/// of the title (`Trailer Park Boys S01E01`), not as a preview marker,
/// so a series so named is never skipped in favour of an extra.
fn is_preview_name(name: &str) -> bool {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let normalized = normalize(stem);
    let tokens: Vec<&str> = normalized.split_whitespace().collect();
    let markers: Vec<usize> = tokens
        .iter()
        .enumerate()
        .filter(|(_, token)| PREVIEW_TOKENS.contains(token))
        .map(|(index, _)| index)
        .collect();
    if markers.is_empty() {
        return false;
    }
    if markers == [0] {
        let title_tokens_after = tokens[1..]
            .iter()
            .filter(|token| !is_release_junk_token(token))
            .count();
        if title_tokens_after >= 2 {
            return false;
        }
    }
    true
}

/// Pick the tallest file, preferring the largest rip within the same
/// height. Preview-named files (sample/trailer/…) are skipped while any
/// non-preview choice survives the height cap; when only previews exist
/// the old tallest-wins behaviour is kept rather than failing, so an
/// archive entry carrying nothing else still yields a playable file.
fn choose_file(files: &[Value], quality: Option<Height>) -> Option<Choice> {
    let mut choices: Vec<Choice> = files.iter().filter_map(parse_file).collect();
    if choices.is_empty() {
        return None;
    }

    if let Some(cap) = quality {
        let capped: Vec<Choice> = choices
            .iter()
            .filter(|choice| choice.height > 0 && choice.height <= cap.get())
            .cloned()
            .collect();
        if !capped.is_empty() {
            choices = capped;
        }
    }

    let real_features: Vec<Choice> = choices
        .iter()
        .filter(|choice| !is_preview_name(&choice.name))
        .cloned()
        .collect();
    let pool = if real_features.is_empty() {
        choices
    } else {
        real_features
    };

    pool.into_iter().max_by_key(|c| (c.height, c.size))
}

/// Browser user agent sent by every search engine. 1337x sits behind a
/// bot check that refuses non-browser UAs outright; a plain browser UA at
/// least gets the request considered, and the other engines ignore it.
pub(crate) const USER_AGENT: &str =
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0 Safari/537.36";

/// Read a JSON document from `url`.
fn get_json(url: &str) -> Result<Value> {
    let text = get_text(url)?;
    serde_json::from_str(&text).map_err(|source| Error::SearchJson {
        service: "archive.org",
        source,
    })
}

/// Environment override for an engine endpoint URL (tests point these at
/// a local fixture server; unset/empty means the built-in default).
pub(crate) fn env_or(name: &str, default: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

/// archive.org search endpoint (PLAYR_ARCHIVE_API override).
fn search_api() -> String {
    env_or("PLAYR_ARCHIVE_API", SEARCH_API)
}

/// archive.org metadata endpoint (PLAYR_ARCHIVE_METADATA override).
fn metadata_api() -> String {
    env_or("PLAYR_ARCHIVE_METADATA", METADATA_API)
}

/// Largest response body read for a search page, in bytes. Search/list
/// pages are small; anything bigger is not a search result we can use.
const MAX_RESPONSE_BYTES: u64 = 10 * 1024 * 1024;

/// Process-wide shared ureq agent, built once and reused so its
/// connection pool survives across requests (mirrors the `OnceLock`
/// precedent in `crate::moderation_provider::default_moderator`).
///
/// Configuration equivalence: the three former per-request sites
/// (`get_text`, `vistora::services::artwork_service::download`, and
/// `vistora::services::metadata_service::get_wikipedia_json`) each set
/// only `timeout_global(30s)` over ureq defaults — no explicit redirect
/// or TLS config — so this agent is identical to each of them. In
/// particular the rustls provider is not captured here: ureq resolves
/// the process-wide default provider lazily at connect time, so the
/// ring provider installed by the binary / Vistora entry points is
/// unaffected. User-Agent headers stay per-request at the call sites;
/// an `Agent` pools connections only. Agent construction from this
/// config is infallible, so sharing adds no new error path.
pub(crate) fn shared_agent() -> &'static ureq::Agent {
    static SHARED_AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    SHARED_AGENT.get_or_init(|| {
        ureq::Agent::new_with_config(
            ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(30)))
                .build(),
        )
    })
}

/// Read `url` as text over HTTPS with ureq. Shared by every search engine
/// (archive, Knaben, YTS, 1337x), so every engine fails the same way:
/// non-2xx and transport errors become [`Error::SearchRequestFailed`].
pub(crate) fn get_text(url: &str) -> Result<String> {
    let mut response = shared_agent()
        .get(url)
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|error| Error::SearchRequestFailed {
            detail: match error {
                ureq::Error::StatusCode(code) => {
                    format!("request to {url} failed with HTTP {code}")
                }
                other => format!("request to {url} failed: {other}"),
            },
        })?;
    response
        .body_mut()
        .with_config()
        .limit(MAX_RESPONSE_BYTES)
        .lossy_utf8(true)
        .read_to_string()
        .map_err(|error| Error::SearchRequestFailed {
            detail: format!("request to {url} failed: {error}"),
        })
}

/// Percent-encode a query value; `/` survives when `keep_slash` is set so file
/// paths inside a catalog entry stay paths.
pub(crate) fn percent_encode(value: &str, keep_slash: bool) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(byte));
            }
            b'/' if keep_slash => out.push('/'),
            _ => {
                // Writing to a String is infallible.
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

pub(crate) fn number(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    fn hit(identifier: &str, title: &str, downloads: i64) -> Hit {
        Hit {
            title: title.to_string(),
            year: None,
            downloads,
            seeds: 0,
            quality: None,
            season: None,
            episode: None,
            episode_end: None,
            is_pack: false,
            source_name: None,
            source: HitSource::Archive {
                identifier: identifier.to_string(),
            },
        }
    }

    #[test]
    fn source_log_line_names_engine_page_and_resolved_url() {
        let resolved = Source {
            url: "https://vz.example.net/uuid/playlist.m3u8".to_string(),
            title: "Fixture Film".to_string(),
        };
        // Archive: identifier + resolved file URL.
        let archive = hit("sintel", "Sintel", 7);
        assert_eq!(
            archive.source_log_line(&resolved),
            "engine=Archive id=sintel url=https://vz.example.net/uuid/playlist.m3u8"
        );
        // Magnet engines: engine + kind + magnet URL.
        let mut magnet = hit("sintel", "Sintel", 7);
        magnet.source = HitSource::Magnet {
            magnet: "magnet:?xt=urn:btih:abc".to_string(),
            engine: Engine::Knaben,
        };
        let magnet_source = Source {
            url: "magnet:?xt=urn:btih:abc".to_string(),
            title: "Sintel".to_string(),
        };
        assert_eq!(
            magnet.source_log_line(&magnet_source),
            "engine=Knaben kind=magnet url=magnet:?xt=urn:btih:abc"
        );
        // Page engines (1337x): listing page + resolved source.
        let mut page = hit("sintel", "Sintel", 7);
        page.source = HitSource::Page {
            url: "https://1337x.to/torrent/13952/sintel/".to_string(),
            engine: Engine::X1337,
        };
        assert_eq!(
            page.source_log_line(&resolved),
            "engine=1337x page=https://1337x.to/torrent/13952/sintel/ \
             source=https://vz.example.net/uuid/playlist.m3u8"
        );
    }

    #[test]
    fn shared_agent_is_process_wide_singleton() {
        assert!(
            std::ptr::eq(shared_agent(), shared_agent()),
            "shared_agent() must return the same process-wide Agent (connection reuse)"
        );
    }

    #[test]
    fn search_is_limited_to_curated_collections() {
        let url = search_url("avengers endgame", 40);
        assert!(url.contains("collection%3Afeature_films"), "{url}");
        assert!(url.contains("collection%3Aopen-film-trust"), "{url}");
        assert!(
            !url.contains("licenseurl"),
            "a self-declared licence must not be enough: {url}"
        );
    }

    #[test]
    fn encodes_queries_and_keeps_path_slashes() {
        assert_eq!(
            percent_encode("night of the living dead", false),
            "night%20of%20the%20living%20dead"
        );
        assert_eq!(percent_encode("a/b(c).mp4", true), "a/b%28c%29.mp4");
        assert_eq!(percent_encode("a/b", false), "a%2Fb");
    }

    #[test]
    fn exact_title_beats_a_popular_trailer() {
        let mut hits = vec![
            hit("trailer", "Sintel Trailer", 9000),
            hit("film", "Sintel", 10),
            hit("vodo", "Sintel / VODO / 138", 800),
        ];
        rank(&mut hits, "sintel");
        assert!(
            matches!(&hits[0].source, HitSource::Archive { identifier } if identifier == "film")
        );
        // Both remaining titles start with the query; popularity breaks the tie.
        assert!(
            matches!(&hits[1].source, HitSource::Archive { identifier } if identifier == "trailer")
        );
    }

    #[test]
    fn taller_file_wins_and_cap_is_respected() {
        let files = vec![
            json!({"name": "film-240.mp4", "size": "100", "height": "240"}),
            json!({"name": "film-1080.mp4", "size": "500", "height": "1080"}),
            json!({"name": "film.en.srt", "size": "1"}),
            json!({"name": "poster.jpg", "size": "9"}),
        ];

        let best = choose_file(&files, None).expect("a video");
        assert_eq!(best.name, "film-1080.mp4");

        let capped = choose_file(&files, Height::new(720)).expect("a video");
        assert_eq!(capped.name, "film-240.mp4");
    }

    #[test]
    fn preview_files_lose_to_a_real_feature_even_when_taller_and_bigger() {
        let files = vec![
            json!({"name": "movie-1080.mp4", "size": "500", "height": "1080"}),
            json!({"name": "sample-1080.mp4", "size": "9999", "height": "2160"}),
            json!({"name": "movie-trailer.mp4", "size": "8888", "height": "2160"}),
            json!({"name": "movie.en.srt", "size": "1"}),
        ];
        let best = choose_file(&files, None).expect("a video");
        assert_eq!(best.name, "movie-1080.mp4");
    }

    #[test]
    fn preview_files_still_win_when_they_are_the_only_choice() {
        let files = vec![
            json!({"name": "sample-720.mp4", "size": "100", "height": "720"}),
            json!({"name": "sample-1080.mp4", "size": "50", "height": "1080"}),
        ];
        let best = choose_file(&files, None).expect("a video");
        assert_eq!(best.name, "sample-1080.mp4");
    }

    #[test]
    fn title_start_trailer_series_is_not_a_preview() {
        let files = vec![
            json!({"name": "Trailer Park Boys S01E01-1080.mp4", "size": "10", "height": "720"}),
            json!({"name": "Trailer Park Boys S01E01-sample.mp4", "size": "9999", "height": "1080"}),
        ];
        let best = choose_file(&files, None).expect("a video");
        assert_eq!(best.name, "Trailer Park Boys S01E01-1080.mp4");
    }

    #[test]
    fn skips_private_and_subtitle_files() {
        let files = vec![
            json!({"name": "film.mkv", "size": "10", "private": "true"}),
            json!({"name": "film.en.srt", "size": "1"}),
        ];
        assert!(choose_file(&files, None).is_none());
    }

    fn percent_decode(encoded: &str) -> Vec<u8> {
        let bytes = encoded.as_bytes();
        let mut decoded = Vec::with_capacity(bytes.len());
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%' {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).expect("hex pair");
                decoded.push(u8::from_str_radix(hex, 16).expect("hex byte"));
                index += 3;
            } else {
                decoded.push(bytes[index]);
                index += 1;
            }
        }
        decoded
    }

    proptest::proptest! {
        #[test]
        fn percent_encode_roundtrips(text in ".*", keep_slash in any::<bool>()) {
            let encoded = percent_encode(&text, keep_slash);
            prop_assert_eq!(percent_decode(&encoded), text.as_bytes().to_vec());
            if !keep_slash {
                prop_assert!(!encoded.contains('/'));
            }
            prop_assert!(encoded.is_ascii());
        }

        #[test]
        fn percent_encode_leaves_unreserved_untouched(text in "[A-Za-z0-9_.~-]*") {
            prop_assert_eq!(percent_encode(&text, false), text);
        }
    }
}
