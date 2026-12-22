use serde_json::Value;
use std::fmt::Write as _;
use tracing::debug;

use crate::error::{Engine, Error, Result};
use crate::media::Height;
use crate::util::normalize;

mod archive;
use archive::archive_source;

const SEARCH_API: &str = "https://archive.org/advancedsearch.php";
const METADATA_API: &str = "https://archive.org/metadata";

const LICENSED_COLLECTIONS: &str = concat!(
    "collection:feature_films OR collection:prelinger OR collection:classic_tv ",
    "OR collection:open-film-trust OR collection:silent_films ",
    "OR collection:fedflix OR collection:universal_newsreels OR collection:avgeeks"
);

/// Where a search result came from.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum HitSource {
    /// A matching item from the Internet Archive film collection.
    Archive {
        /// Internet Archive identifier.
        identifier: String,
    },
    /// A BitTorrent magnet link from a search engine.
    Magnet {
        /// Magnet URI.
        magnet: String,
        /// Engine that returned the hit.
        engine: Engine,
    },
}

/// A single search result from a torrent engine or the Internet Archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// Display title of the result.
    pub title: String,
    /// Release year, when known.
    pub year: Option<i64>,
    /// Download count, when reported by the source.
    pub downloads: i64,
    /// Seed count, when reported by the source.
    pub seeds: i64,
    /// Advertised quality height in pixels.
    pub quality: Option<u32>,
    /// Season number, when parsed from the title.
    pub season: Option<u32>,
    /// Episode number, when parsed from the title.
    pub episode: Option<u32>,
    /// Last episode covered by a range or pack.
    pub episode_end: Option<u32>,
    /// Whether the result is a season or series pack.
    pub is_pack: bool,
    /// Source feed name, when supplied.
    pub source_name: Option<String>,
    /// Magnet or archive origin of the result.
    pub source: HitSource,
}

impl Hit {
    #[must_use]
    pub(crate) fn describe(&self) -> String {
        let base = match self.year {
            Some(year) if !self.title.contains(&year.to_string()) => {
                format!("{} ({year})", self.title)
            }
            _ => self.title.clone(),
        };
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
            HitSource::Magnet { engine, .. } => Some(*engine),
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

    /// One-line log summary describing the hit and its resolved source.
    #[must_use]
    pub fn source_log_line(&self, source: &Source) -> String {
        match &self.source {
            HitSource::Archive { identifier } => {
                format!("engine=Archive id={identifier} url={}", source.url)
            }
            HitSource::Magnet { engine, .. } => {
                format!("engine={engine} kind=magnet url={}", source.url)
            }
        }
    }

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

/// A resolved playable source for a [`Hit`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// Playable URL or magnet URI.
    pub url: String,
    /// Title to use when playing the source.
    pub title: String,
}

/// Sort hits so the best season/episode match comes first.
///
/// A missing requested season leaves the input order unchanged. Ties keep their
/// prior order because the sort is stable.
pub fn prefer_episode(hits: &mut [Hit], season: Option<u32>, episode: Option<u32>) {
    let Some(season) = season else {
        return;
    };
    hits.sort_by_key(|hit| episode_tier(hit, season, episode));
}

/// Rank a hit's match quality for a requested season and episode from `0` (best).
#[must_use]
pub fn episode_tier(hit: &Hit, season: u32, episode: Option<u32>) -> u8 {
    let covering_pack = hit.is_pack
        && hit.episode.is_none()
        && matches!(hit.season, Some(start) if start <= season)
        && hit.episode_end.is_some_and(|end| end >= season);
    episode.map_or_else(
        || {
            if hit.season == Some(season) {
                0
            } else if covering_pack {
                1
            } else {
                2
            }
        },
        |wanted| {
            if hit.season == Some(season)
                && hit.episode == Some(wanted)
                && hit.episode_end.is_none()
            {
                0
            } else if hit.season == Some(season)
                && matches!(
                    (hit.episode, hit.episode_end),
                    (Some(start), Some(end)) if (start..=end).contains(&wanted)
                )
            {
                1
            } else if covering_pack {
                3
            } else if hit.is_pack && hit.season == Some(season) && hit.episode.is_none() {
                2
            } else {
                4
            }
        },
    )
}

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

fn search_url(query: &str, rows: usize) -> String {
    let expression = format!("title:({query}) AND mediatype:(movies) AND ({LICENSED_COLLECTIONS})");
    let mut url = search_api();
    let _ = write!(
        url,
        "?q={}&fl[]=identifier&fl[]=title&fl[]=year&fl[]=downloads&rows={rows}&page=1&output=json",
        percent_encode(&expression, false)
    );
    url
}

/// Resolve the playable source for a hit, applying the requested quality cap.
///
/// # Errors
///
/// Returns [`Error::SearchRequestFailed`] or another [`Error`] when an
/// archive.org source cannot be resolved.
pub fn best_source(hit: &Hit, quality: Option<Height>) -> Result<Source> {
    match &hit.source {
        HitSource::Magnet { magnet, engine } => {
            debug!(engine = %engine, "torrent match");
            Ok(Source {
                url: magnet.clone(),
                title: hit.title.clone(),
            })
        }
        HitSource::Archive { identifier } => archive_source(hit, identifier, quality),
    }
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

fn rank(hits: &mut [Hit], query: &str) {
    let needle = normalize(query);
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

/// Percent-encode a string for use in a URL query or path.
pub fn percent_encode(value: &str, keep_slash: bool) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(byte));
            }
            b'/' if keep_slash => out.push('/'),
            _ => {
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

mod http;
#[cfg(feature = "frontend-api")]
pub use http::USER_AGENT;
pub(crate) use http::env_or;
pub use http::get_text;
#[cfg(any(feature = "frontend-api", test))]
pub use http::shared_agent;
use http::{get_json, search_api};

#[cfg(test)]
mod tests;
