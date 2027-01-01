use std::sync::atomic::{AtomicBool, Ordering};

use playr::backend::engine::{
    SearchContext, search_archive_cancellable, search_torrent_group_cancellable,
};
use playr::backend::media::Height;
use playr::backend::search::{Hit, HitSource, prefer_episode};

use super::super::error::{Result, ServiceError};
use super::super::query_translation::StructuredQuery;
use super::super::{ExternalIds, MediaKind, MediaRef};
use super::display_title::clean_display_title;
use super::episode_label::episode_label_for;

const LIMIT: usize = 24;

fn search_catalog_with(
    query: &str,
    context: SearchContext,
    cancelled: &AtomicBool,
) -> Result<Vec<MediaRef>> {
    if cancelled.load(Ordering::Relaxed) {
        return Ok(Vec::new());
    }
    let mut hits = search_torrent_group_cancellable(&context, query, cancelled);
    if cancelled.load(Ordering::Relaxed) {
        return Ok(Vec::new());
    }
    if hits.is_empty() {
        hits = search_archive_cancellable(&context, query, cancelled)
            .map_err(|error| ServiceError::External(error.to_string()))?;
        if cancelled.load(Ordering::Relaxed) {
            return Ok(Vec::new());
        }
    }
    prefer_episode(&mut hits, context.season, context.episode);
    Ok(hits.iter().map(to_media_ref).collect())
}

pub(crate) fn search_catalog_structured(
    query: &StructuredQuery,
    raw: &str,
    quality_cap: Option<u32>,
    allow_adult: bool,
    cancelled: &AtomicBool,
) -> Result<Vec<MediaRef>> {
    let text = query.search_text(raw);
    let context = SearchContext {
        quality: quality_cap.and_then(Height::new),
        limit: LIMIT,
        season: query.season,
        episode: query.episode,
        allow_adult,
    };
    search_catalog_with(&text, context, cancelled)
}

fn to_media_ref(hit: &Hit) -> MediaRef {
    let (source_label, play_target) = match &hit.source {
        HitSource::Magnet { magnet, .. } => ("Stream", Some(magnet.clone())),
        _ => ("Catalog", Some(hit.title.clone())),
    };
    let episode_label = episode_label_for(hit.season, hit.episode);
    let kind = kind_for_hit(hit);
    let mut external_ids = ExternalIds::default();
    match &hit.source {
        HitSource::Archive { identifier } => {
            external_ids.archive = Some(identifier.clone());
        }
        HitSource::Magnet { magnet, .. } => {
            external_ids.infohash = infohash_from_magnet(magnet);
        }
        _ => {}
    }
    let display_title = clean_display_title(&hit.title);
    let title = if display_title.is_empty() {
        hit.title.clone()
    } else {
        display_title
    };
    MediaRef {
        id: format!("{}|{:?}", hit.title, hit.source),
        title,
        year: hit.year,
        kind,
        external_ids,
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
        director: Vec::new(),
        runtime_secs: None,
        subtitle_sidecars: Vec::new(),
        added_at: None,
        progress: None,
        resume_position_secs: None,
        torrent_file_index: None,
        available: true,
    }
}

const fn kind_for_hit(hit: &Hit) -> MediaKind {
    if hit.episode.is_some() {
        MediaKind::Episode
    } else if hit.season.is_some() {
        MediaKind::Season
    } else if matches!(hit.source, HitSource::Magnet { .. }) {
        MediaKind::ExternalRef
    } else {
        MediaKind::Movie
    }
}

fn infohash_from_magnet(magnet: &str) -> Option<String> {
    let lower = magnet.to_ascii_lowercase();
    let start = lower.find("xt=urn:btih:")? + "xt=urn:btih:".len();
    let hash = magnet[start..].split('&').next()?.trim();
    if hash.is_empty() {
        None
    } else {
        Some(hash.to_string())
    }
}

#[cfg(feature = "vistora-tests")]
pub(crate) fn test_media_ref_from_release(release: &str, magnet: &str) -> MediaRef {
    let info = playr::backend::release::parse(release);
    let hit = Hit {
        title: release.to_string(),
        year: info.year,
        downloads: 0,
        seeds: 0,
        quality: info.quality,
        season: info.season,
        episode: info.episode,
        episode_end: info.episode_end,
        is_pack: info.is_pack,
        source_name: None,
        source: HitSource::Magnet {
            magnet: magnet.to_string(),
            engine: playr::backend::error::Engine::Knaben,
        },
    };
    to_media_ref(&hit)
}

#[cfg(test)]
mod tests;
