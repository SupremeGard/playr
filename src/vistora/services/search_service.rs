//! Catalog search over `crate::engine` (Knaben → torrent group → archive).
//!
//! Mirrors `run::find`'s order: torrent engines first, the Internet Archive
//! only as a fallback when they return nothing. All of it is network work —
//! run on a background executor. Torrent hits keep their magnet/page source
//! inside the DTO (`play_target`) but are labelled `Stream`; archive hits
//! are `Catalog`. Nothing here claims a metadata hit is playable before
//! `search::best_source` / playback confirms it.

use crate::engine::{search_archive, search_torrent_group, SearchContext};
use crate::media::Height;
use crate::search::{Hit, HitSource};

use super::MediaRef;

/// Hits kept per search (mirrors `run::SEARCH_LIMIT` headroom for the UI).
const LIMIT: usize = 24;

/// Search the catalog engines for `query`, best matches first.
///
/// # Errors
/// Propagates the archive engine's error when it was the only engine that
/// could run (torrent engines instead log-and-skip, exactly as on the CLI).
pub fn search_catalog(query: &str, quality_cap: Option<u32>) -> Result<Vec<MediaRef>, String> {
    let context = SearchContext {
        quality: quality_cap.and_then(Height::new),
        limit: LIMIT,
        season: None,
        episode: None,
    };
    let mut hits = search_torrent_group(&context, query);
    if hits.is_empty() {
        hits = search_archive(&context, query).map_err(|error| error.to_string())?;
    }
    Ok(hits.iter().map(to_media_ref).collect())
}

fn to_media_ref(hit: &Hit) -> MediaRef {
    let (source_label, play_target) = match &hit.source {
        HitSource::Magnet { magnet, .. } => ("Stream", Some(magnet.clone())),
        HitSource::Page { .. } => ("Stream", None),
        HitSource::Archive { .. } => ("Catalog", None),
    };
    let episode_label = match (hit.season, hit.episode) {
        (Some(season), Some(episode)) => Some(format!("S{season:02}E{episode:02}")),
        (Some(season), None) => Some(format!("S{season:02}")),
        _ => None,
    };
    MediaRef {
        id: format!("{}|{:?}", hit.title, hit.source),
        title: hit.title.clone(),
        year: hit.year,
        kind_label: if hit.season.is_some() {
            "series".to_string()
        } else {
            "movie".to_string()
        },
        source_label: source_label.to_string(),
        quality: hit.quality,
        seeds: hit.seeds,
        episode_label,
        play_target,
        poster_path: None,
        backdrop_path: None,
        overview: String::new(),
        rating: None,
        genres: Vec::new(),
        cast: Vec::new(),
    }
}
