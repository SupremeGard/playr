//! Title search: the torrent indexes ([`crate::torrent`]: YTS, then 1337x
//! Movies) are the main engine, with the Internet Archive as a fallback.
//!
//! `playr find` needs something yt-dlp cannot provide: turning a title into a
//! playable source. The torrent engines from [`crate::torrent`] turn a title
//! into a magnet link, which `run` plays through the embedded torrent
//! engine behind its VPN gate; the
//! Internet Archive exposes a JSON search API, so this module queries it with
//! `curl` and picks the best playable file from the entry's metadata for when
//! no torrent match exists. No DRM.

use std::fmt::Write as _;
use std::process::Command;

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
/// Returns [`Error::CurlMissing`] / [`Error::SearchRequestFailed`] when
/// curl is missing or the request fails, [`Error::SearchNoResultList`] when the
/// response is not the expected result list, [`Error::SearchJson`] when the
/// response is not readable JSON, and [`Error::Io`] for other subprocess
/// failures.
pub(crate) fn search(curl: &str, query: &str, limit: usize) -> Result<Vec<Hit>> {
    let rows = limit.max(1).saturating_mul(4).min(100);
    let url = search_url(query, rows);

    let value = get_json(curl, &url)?;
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
    let mut url = String::from(SEARCH_API);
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
/// Returns [`Error::SearchRequestFailed`] / [`Error::CurlMissing`] when a
/// needed page/metadata request fails, [`Error::NoMagnetOnPage`] when a
/// detail page carries no magnet link, [`Error::NoMatch`] when an archive
/// entry has no playable file, and [`Error::Io`] for other subprocess failures.
pub(crate) fn best_source(
    curl: &str,
    flaresolverr_url: &str,
    hit: &Hit,
    quality: Option<Height>,
) -> Result<Source> {
    match &hit.source {
        HitSource::Magnet { magnet, engine } => {
            debug!(engine = %engine, "torrent match");
            Ok(Source {
                url: magnet.clone(),
                title: hit.title.clone(),
            })
        }
        HitSource::Page { url, engine } => {
            let html = crate::torrent::get_1337x_page(curl, flaresolverr_url, url)?;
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
        HitSource::Archive { identifier } => archive_source(curl, hit, identifier, quality),
    }
}

fn archive_source(
    curl: &str,
    hit: &Hit,
    identifier: &str,
    quality: Option<Height>,
) -> Result<Source> {
    let url = format!("{METADATA_API}/{}", percent_encode(identifier, false));
    let value = get_json(curl, &url)?;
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
            std::cmp::Reverse(crate::util::title_score(&hit.title, &needle, false)),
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

/// Pick the tallest file, preferring the largest rip within the same height.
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

    choices.into_iter().max_by_key(|c| (c.height, c.size))
}

/// Browser user agent sent by every search engine. 1337x sits behind a
/// bot check that refuses curl's own UA outright; a plain browser UA at
/// least gets the request considered, and the other engines ignore it.
pub(crate) const USER_AGENT: &str =
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0 Safari/537.36";

/// Read a JSON document from `url` with curl, which every Arch install has.
fn get_json(curl: &str, url: &str) -> Result<Value> {
    let text = get_text(curl, url)?;
    serde_json::from_str(&text).map_err(|source| Error::SearchJson {
        service: "archive.org",
        source,
    })
}

/// Read `url` as text with curl. Shared by the archive search and the torrent
/// engines in [`crate::torrent`], so every engine fails the same way.
pub(crate) fn get_text(curl: &str, url: &str) -> Result<String> {
    get_text_with(curl, url, None, None)
}

/// Like [`get_text`], with an explicit cookie header and user agent. Used
/// for 1337x once `FlareSolverr` has produced a Cloudflare clearance: the
/// cookie is bound to the user agent that earned it, so both travel
/// together and replace the defaults instead of sitting alongside them.
pub(crate) fn get_text_with(
    curl: &str,
    url: &str,
    cookie: Option<&str>,
    user_agent: Option<&str>,
) -> Result<String> {
    let mut args: Vec<String> = [
        "--fail",
        "--silent",
        "--show-error",
        "--location",
        "--max-time",
        "30",
        "--retry",
        "2",
        "--user-agent",
        user_agent.unwrap_or(USER_AGENT),
    ]
    .iter()
    .map(|arg| (*arg).to_string())
    .collect();
    if let Some(cookie) = cookie {
        args.push("--header".to_string());
        args.push(format!("Cookie: {cookie}"));
    }
    args.push(url.to_string());

    let output = Command::new(curl).args(&args).output().map_err(|source| {
        if source.kind() == std::io::ErrorKind::NotFound {
            Error::CurlMissing {
                bin: curl.to_string(),
            }
        } else {
            Error::Io(source)
        }
    })?;

    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        let detail = detail.trim();
        return Err(Error::SearchRequestFailed {
            detail: if detail.is_empty() {
                format!("request to {url} failed")
            } else {
                detail.to_string()
            },
        });
    }

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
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
            source: HitSource::Archive {
                identifier: identifier.to_string(),
            },
        }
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
