//! Shared catalog hit screening and archive fallback selection.

use tracing::{debug, info};

use super::moderation::hit_moderation_detail;
use super::moderation::log_chosen_source;
use crate::engine::SearchContext;
use crate::error::{Error, Result};
use crate::media::{Height, is_magnet};
use crate::search::{self, Hit, Source};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CatalogLog {
    Play,
    Serve,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScreeningPolicy {
    SkipAll,
    PropagateUsage,
}

pub(super) fn screen_hit(
    hit: &Hit,
    quality: Option<Height>,
    allow_adult: bool,
    log: CatalogLog,
    policy: ScreeningPolicy,
) -> Result<Source> {
    let source = match search::best_source(hit, quality) {
        Ok(source) => source,
        Err(error) => {
            if policy == ScreeningPolicy::PropagateUsage && error.is_usage() {
                return Err(error);
            }
            eprintln!("playr: skipping \"{}\": {error}", hit.describe());
            return Err(error);
        }
    };
    if let Some(detail) = hit_moderation_detail(allow_adult, hit, &source.url) {
        eprintln!(
            "playr: skipping \"{}\": blocked by adult-content filter: {detail}",
            hit.describe()
        );
        return Err(Error::ModerationBlocked { detail });
    }
    log_chosen_source(hit, &source);
    match log {
        CatalogLog::Play => {
            info!(title = %source.title, magnet = is_magnet(&source.url), "catalog match");
        }
        CatalogLog::Serve => {
            info!(
                title = %source.title,
                magnet = is_magnet(&source.url),
                "catalog match (serve)"
            );
        }
    }
    Ok(source)
}

/// Outcome of screening archive fallback candidates.
pub(super) enum ScreenedArchive {
    /// First allowed candidate: its index in the hit list and resolved source.
    Selected(usize, Source),
    /// No candidate passed; carries the last screening error when present.
    Rejected(Option<Error>),
}

/// Screen archive fallback hits and return the first allowed source.
///
/// Usage errors propagate immediately; other screening failures are skipped
/// and the last failure is returned when no source passes.
pub(super) fn screen_archive_fallback(
    hits: &[Hit],
    quality: Option<Height>,
    allow_adult: bool,
    log: CatalogLog,
) -> Result<ScreenedArchive> {
    let mut last_source_error = None;
    for (index, hit) in hits.iter().enumerate() {
        match screen_hit(
            hit,
            quality,
            allow_adult,
            log,
            ScreeningPolicy::PropagateUsage,
        ) {
            Ok(source) => return Ok(ScreenedArchive::Selected(index, source)),
            Err(error) if error.is_usage() => return Err(error),
            Err(error) => last_source_error = Some(error),
        }
    }
    Ok(ScreenedArchive::Rejected(last_source_error))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PrimarySource {
    Torrent,
    Archive,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SearchHits {
    pub(super) hits: Vec<Hit>,
    pub(super) primary: PrimarySource,
}

pub(super) const fn archive_fallback_allowed(no_torrent: bool, primary: PrimarySource) -> bool {
    !no_torrent && matches!(primary, PrimarySource::Torrent)
}

pub(super) fn archive_fallback_hits(
    no_torrent: bool,
    primary: PrimarySource,
    context: &SearchContext,
    search_query: &str,
) -> Option<Vec<Hit>> {
    if !archive_fallback_allowed(no_torrent, primary) {
        return None;
    }
    match crate::engine::search_archive(context, search_query) {
        Ok(hits) if !hits.is_empty() => Some(hits),
        Ok(_) => None,
        Err(error) => {
            debug!(%error, "archive fallback search failed; reporting last torrent error");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Engine;
    use crate::search::HitSource;

    fn magnet_hit(title: &str) -> Hit {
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
                magnet: "magnet:?xt=urn:btih:abc".to_string(),
                engine: Engine::Knaben,
            },
        }
    }

    fn context() -> SearchContext {
        SearchContext {
            quality: None,
            limit: 10,
            season: None,
            episode: None,
            allow_adult: false,
        }
    }

    #[test]
    fn archive_fallback_requires_torrent_primary_and_torrent_enabled() {
        assert!(archive_fallback_allowed(false, PrimarySource::Torrent));
        assert!(!archive_fallback_allowed(false, PrimarySource::Archive));
        assert!(!archive_fallback_allowed(true, PrimarySource::Torrent));
        assert!(!archive_fallback_allowed(true, PrimarySource::Archive));
        assert!(
            archive_fallback_hits(false, PrimarySource::Archive, &context(), "sintel").is_none()
        );
        assert!(
            archive_fallback_hits(true, PrimarySource::Torrent, &context(), "sintel").is_none()
        );
    }

    #[test]
    fn archive_screening_skips_blocked_hits_and_returns_the_first_allowed() {
        let blocked = magnet_hit("Hot.Porn.Stars.XXX.2023");
        let allowed = magnet_hit("Sintel (2010)");
        let hits = vec![blocked.clone(), allowed];
        match screen_archive_fallback(&hits, None, false, CatalogLog::Play).expect("screen hits") {
            ScreenedArchive::Selected(index, source) => {
                assert_eq!(index, 1);
                assert_eq!(source.url, "magnet:?xt=urn:btih:abc");
                assert_eq!(source.title, "Sintel (2010)");
            }
            ScreenedArchive::Rejected(error) => {
                panic!("allowed fallback hit should be selected: {error:?}")
            }
        }

        match screen_archive_fallback(&[blocked], None, false, CatalogLog::Serve)
            .expect("screen blocked hit")
        {
            ScreenedArchive::Rejected(Some(error)) => {
                assert!(
                    matches!(error, Error::ModerationBlocked { .. }),
                    "unexpected error: {error:?}"
                );
            }
            ScreenedArchive::Rejected(None) => panic!("blocked hit must report its error"),
            ScreenedArchive::Selected(..) => panic!("blocked hit must not be selected"),
        }

        match screen_archive_fallback(&[], None, false, CatalogLog::Play).expect("empty hits") {
            ScreenedArchive::Rejected(None) => {}
            ScreenedArchive::Rejected(Some(error)) => {
                panic!("empty hits have no screening error: {error:?}")
            }
            ScreenedArchive::Selected(..) => panic!("empty hits cannot select a source"),
        }
    }

    #[test]
    fn screen_hit_returns_magnet_source_and_blocks_disallowed_title() {
        let clean = magnet_hit("Sintel (2010)");
        let source = screen_hit(
            &clean,
            None,
            true,
            CatalogLog::Play,
            ScreeningPolicy::SkipAll,
        )
        .expect("magnet hit resolves without network");
        assert_eq!(source.url, "magnet:?xt=urn:btih:abc");
        assert_eq!(source.title, "Sintel (2010)");

        let blocked = magnet_hit("Hot.Porn.Stars.XXX.2023");
        let error = screen_hit(
            &blocked,
            None,
            false,
            CatalogLog::Serve,
            ScreeningPolicy::PropagateUsage,
        )
        .expect_err("adult title must be blocked");
        assert!(
            matches!(error, Error::ModerationBlocked { .. }),
            "unexpected error: {error:?}"
        );
    }
}
