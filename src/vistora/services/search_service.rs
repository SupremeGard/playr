//! Catalog search over `crate::engine` (Knaben → torrent group → archive).
//!
//! Mirrors `run::find`'s order: torrent engines first, the Internet Archive
//! only as a fallback when they return nothing. All of it is network work —
//! run on a background executor. Torrent hits keep their magnet/page source
//! inside the DTO (`play_target`) but are labelled `Stream`; archive hits
//! are `Catalog`. Archive and page hits carry the plain hit title as
//! `play_target`: the playback path resolves titles today (local library
//! via `serve_title` when the embedded engine is on, otherwise an external
//! `run` title search), so every row offers Play instead of dead-ending on
//! "No playable source confirmed". Magnet hits keep their magnet verbatim.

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
pub fn search_catalog(
    query: &str,
    quality_cap: Option<u32>,
    allow_adult: bool,
) -> Result<Vec<MediaRef>, String> {
    let context = SearchContext {
        quality: quality_cap.and_then(Height::new),
        limit: LIMIT,
        season: None,
        episode: None,
        allow_adult,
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
        // Page (1337x) and Archive hits have no confirmed direct source
        // here, but the plain title resolves through the same title path
        // at play time (see the module docs), so Play is offered on them.
        HitSource::Page { .. } => ("Stream", Some(hit.title.clone())),
        HitSource::Archive { .. } => ("Catalog", Some(hit.title.clone())),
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

#[cfg(test)]
mod tests {
    use super::to_media_ref;
    use crate::error::Engine;
    use crate::search::{Hit, HitSource};

    fn hit(source: HitSource) -> Hit {
        Hit {
            title: "Sintel".to_string(),
            year: Some(2010),
            downloads: 0,
            seeds: 0,
            quality: None,
            season: None,
            episode: None,
            episode_end: None,
            is_pack: false,
            source,
            source_name: None,
        }
    }

    #[test]
    fn archive_and_page_hits_get_the_title_as_play_target() {
        let archive = to_media_ref(&hit(HitSource::Archive {
            identifier: "sintel".to_string(),
        }));
        assert_eq!(archive.play_target.as_deref(), Some("Sintel"));
        assert_eq!(archive.source_label, "Catalog");

        let page = to_media_ref(&hit(HitSource::Page {
            url: "https://1337x.to/example".to_string(),
            engine: Engine::X1337,
        }));
        assert_eq!(page.play_target.as_deref(), Some("Sintel"));
        assert_eq!(page.source_label, "Stream");
    }

    #[test]
    fn magnet_hits_keep_the_magnet_as_play_target() {
        let magnet = to_media_ref(&hit(HitSource::Magnet {
            magnet: "magnet:?xt=urn:btih:abc".to_string(),
            engine: Engine::Yts,
        }));
        assert_eq!(
            magnet.play_target.as_deref(),
            Some("magnet:?xt=urn:btih:abc")
        );
    }
}
