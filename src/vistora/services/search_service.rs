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

use super::error::{Result, ServiceError};
use super::query_translation::StructuredQuery;
use super::{ExternalIds, MediaKind, MediaRef};

/// Hits kept per search (mirrors `run::SEARCH_LIMIT` headroom for the UI).
const LIMIT: usize = 24;

/// Search the catalog engines for `query`, best matches first.
///
/// # Errors
/// Propagates the archive engine's error (as `ServiceError::Message`)
/// when it was the only engine that could run (torrent engines instead
/// log-and-skip, exactly as on the CLI).
pub fn search_catalog(
    query: &str,
    quality_cap: Option<u32>,
    allow_adult: bool,
) -> Result<Vec<MediaRef>> {
    search_catalog_with(query, None, None, quality_cap, allow_adult)
}

/// Shared engine run: torrent group, archive only when it came back
/// empty, then the episode-tier sort (a no-op without a season).
fn search_catalog_with(
    query: &str,
    season: Option<u32>,
    episode: Option<u32>,
    quality_cap: Option<u32>,
    allow_adult: bool,
) -> Result<Vec<MediaRef>> {
    let context = SearchContext {
        quality: quality_cap.and_then(Height::new),
        limit: LIMIT,
        season,
        episode,
        allow_adult,
    };
    let mut hits = search_torrent_group(&context, query);
    if hits.is_empty() {
        hits = search_archive(&context, query)
            .map_err(|error| ServiceError::Message(error.to_string()))?;
    }
    prefer_episode_hits(&mut hits, season, episode);
    Ok(hits.iter().map(to_media_ref).collect())
}

/// Structured catalog search (issue #64): the query's season/episode
/// ride in the engine context and the hits are tier-ordered exactly
/// like the CLI's `run::prefer_episode`. The engine text is the
/// query's `search_text` (translated terms, raw fallback when every
/// word was consumed). Genre/person/year/kind constraints do NOT
/// filter catalog hits here: engine hits carry no genre/cast fields
/// to satisfy them with, and the engines already ranked by text —
/// those constraints compose afterwards via the Search page filters.
///
/// # Errors
/// Propagates the archive engine's error (as `ServiceError::Message`)
/// when it was the only engine that could run (same contract as
/// [`search_catalog`]).
pub fn search_catalog_structured(
    query: &StructuredQuery,
    raw: &str,
    quality_cap: Option<u32>,
    allow_adult: bool,
) -> Result<Vec<MediaRef>> {
    let text = query.search_text(raw);
    search_catalog_with(&text, query.season, query.episode, quality_cap, allow_adult)
}

/// Stable episode-tier sort, mirroring `run::prefer_episode` exactly
/// (issue #64 GUI/CLI parity): with an episode requested, exact
/// episode > episode range containing it > matching-season pack >
/// covering pack > rest; season-only: matching season first, then
/// covering packs, then rest. No season requested: order untouched
/// (the movie path). Ranking within a tier is preserved (stable sort
/// by tier key).
pub(crate) fn prefer_episode_hits(hits: &mut [Hit], season: Option<u32>, episode: Option<u32>) {
    let Some(season) = season else {
        return;
    };
    hits.sort_by_key(|hit| episode_tier(hit, season, episode));
}

/// Tier for one hit under a requested season (and episode, when
/// given); lower sorts first. Mirrors `run::episode_tier` tier for
/// tier, including the covering-pack reading of `episode_end` — see
/// the note there for why that encoding is best-effort.
fn episode_tier(hit: &Hit, season: u32, episode: Option<u32>) -> u8 {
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
    let kind = kind_for_hit(hit);
    let mut external_ids = ExternalIds::default();
    match &hit.source {
        HitSource::Archive { identifier } => {
            external_ids.archive = Some(identifier.clone());
        }
        HitSource::Magnet { magnet, .. } => {
            external_ids.infohash = infohash_from_magnet(magnet);
        }
        // A Page hit's URL is a locator, not an external identifier, and
        // its magnet is only fetched when the hit is chosen: no id.
        HitSource::Page { .. } => {}
    }
    MediaRef {
        id: format!("{}|{:?}", hit.title, hit.source),
        title: hit.title.clone(),
        year: hit.year,
        kind,
        external_ids,
        kind_label: super::kind_label_for(kind).to_string(),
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
        // Catalog/stream hits have no local file to lose (issue #60).
        available: true,
    }
}

/// Structured kind for a search hit, from the fields the hit already
/// carries. Season/episode take precedence (they produced the legacy
/// `series` label); a direct magnet with neither is an unstructured
/// external reference; anything else is a movie, as labelled before.
const fn kind_for_hit(hit: &Hit) -> MediaKind {
    if hit.episode.is_some() {
        MediaKind::Episode
    } else if hit.season.is_some() {
        // Includes whole-season packs (`is_pack`): season known, no
        // episode — shim-labelled `series` either way.
        MediaKind::Season
    } else if matches!(hit.source, HitSource::Magnet { .. }) {
        MediaKind::ExternalRef
    } else {
        MediaKind::Movie
    }
}

/// The `btih` infohash token from a magnet URI's `xt=urn:btih:` param,
/// verbatim (no shape validation — the embedded engine validates when
/// it actually adds the torrent). Case-insensitive on the param name;
/// `None` when absent or empty. Pure.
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
    fn archive_hit_populates_archive_id_and_movie_kind() {
        use crate::vistora::services::MediaKind;

        let archive = to_media_ref(&hit(HitSource::Archive {
            identifier: "sintel-2010".to_string(),
        }));
        assert_eq!(archive.external_ids.archive.as_deref(), Some("sintel-2010"));
        assert_eq!(archive.external_ids.infohash, None);
        assert_eq!(archive.external_ids.tmdb, None);
        assert_eq!(archive.kind, MediaKind::Movie);
        assert_eq!(archive.kind_label, "movie");
    }

    #[test]
    fn magnet_movie_hit_is_external_ref_with_infohash() {
        use crate::vistora::services::MediaKind;

        let hash = "a779fa758f2229586eebc2e5960eb32fe5659596";
        let magnet = to_media_ref(&hit(HitSource::Magnet {
            magnet: format!("magnet:?xt=urn:btih:{hash}&dn=Sintel"),
            engine: Engine::Yts,
        }));
        assert_eq!(magnet.kind, MediaKind::ExternalRef);
        assert_eq!(magnet.external_ids.infohash.as_deref(), Some(hash));
        assert_eq!(magnet.kind_label, "movie");
    }

    #[test]
    fn pack_and_episode_hits_become_season_and_episode() {
        use crate::vistora::services::MediaKind;

        let mut pack = hit(HitSource::Page {
            url: "https://1337x.to/example".to_string(),
            engine: Engine::X1337,
        });
        pack.season = Some(1);
        pack.is_pack = true;
        let pack = to_media_ref(&pack);
        assert_eq!(pack.kind, MediaKind::Season);
        assert_eq!(pack.kind_label, "series");
        assert_eq!(pack.episode_label.as_deref(), Some("S01"));

        let mut episode = hit(HitSource::Magnet {
            magnet: "magnet:?xt=urn:btih:abc".to_string(),
            engine: Engine::Yts,
        });
        episode.season = Some(2);
        episode.episode = Some(3);
        let episode = to_media_ref(&episode);
        assert_eq!(episode.kind, MediaKind::Episode);
        assert_eq!(episode.kind_label, "series");
        assert_eq!(episode.episode_label.as_deref(), Some("S02E03"));
    }

    #[test]
    fn infohash_from_magnet_extracts_btih_param() {
        use super::infohash_from_magnet;

        assert_eq!(
            infohash_from_magnet("magnet:?xt=urn:btih:ABC123&dn=Sintel&tr=udp://x"),
            Some("ABC123".to_string())
        );
        assert_eq!(
            infohash_from_magnet("magnet:?dn=Sintel&xt=urn:btih:DEF456"),
            Some("DEF456".to_string())
        );
        assert_eq!(
            infohash_from_magnet("magnet:?xt=URN:BTIH:abc&dn=x"),
            Some("abc".to_string())
        );
        assert_eq!(infohash_from_magnet("magnet:?dn=Sintel"), None);
        assert_eq!(infohash_from_magnet("magnet:?xt=urn:btih:&dn=x"), None);
        assert_eq!(infohash_from_magnet("Sintel"), None);
    }

    fn tier_hit(
        title: &str,
        season: Option<u32>,
        episode: Option<u32>,
        end: Option<u32>,
        is_pack: bool,
    ) -> Hit {
        Hit {
            title: title.to_string(),
            year: None,
            downloads: 0,
            seeds: 0,
            quality: None,
            season,
            episode,
            episode_end: end,
            is_pack,
            source: HitSource::Archive {
                identifier: "x".to_string(),
            },
            source_name: None,
        }
    }

    #[test]
    fn episode_tiers_mirror_the_cli_ranking() {
        use super::prefer_episode_hits;

        // Same fixture as run.rs::episode_preference_surfaces_*.
        let fixture = || {
            vec![
                tier_hit("S05 pack", Some(5), None, None, true),
                tier_hit("S01 pack", Some(1), None, None, true),
                tier_hit("S01E02 exact", Some(1), Some(2), None, false),
                tier_hit("S01E02-E03 range", Some(1), Some(2), Some(3), false),
                tier_hit("S01-S05 pack", Some(1), None, Some(5), true),
                tier_hit("movie", None, None, None, false),
            ]
        };
        let titles = |hits: &[Hit]| hits.iter().map(|hit| hit.title.clone()).collect::<Vec<_>>();

        let mut hits = fixture();
        prefer_episode_hits(&mut hits, Some(1), Some(2));
        assert_eq!(
            titles(&hits),
            [
                "S01E02 exact",
                "S01E02-E03 range",
                "S01 pack",
                "S01-S05 pack",
                "S05 pack",
                "movie",
            ]
        );

        let mut hits = fixture();
        prefer_episode_hits(&mut hits, Some(1), None);
        assert_eq!(
            titles(&hits),
            [
                "S01 pack",
                "S01E02 exact",
                "S01E02-E03 range",
                "S01-S05 pack",
                "S05 pack",
                "movie",
            ]
        );

        // No season requested: untouched (movie path).
        let mut hits = vec![
            tier_hit("movie", None, None, None, false),
            tier_hit("S02E01", Some(2), Some(1), None, false),
        ];
        prefer_episode_hits(&mut hits, None, None);
        assert_eq!(titles(&hits), ["movie", "S02E01"]);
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
