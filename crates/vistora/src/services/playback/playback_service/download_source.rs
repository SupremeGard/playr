use playr::backend::media::Height;
use playr::backend::release::query_episode;
use playr::backend::search::Hit;

use super::super::title_match::magnet_matches_request_title;
use super::requests::{ServeCancel, ServeTitleRequest};
use super::serve::{search_torrent_title_hits, title_search_context};
use super::title_hits::prepare_title_hits;

const CANCELLED: &str = "cancelled";

fn download_source_request(
    target: &str,
    quality_cap: Option<u32>,
    allow_adult: bool,
) -> (ServeTitleRequest, String, Option<u32>, Option<u32>) {
    let (query, season, episode) = query_episode(target.trim());
    let mut request = ServeTitleRequest::new(query.clone(), query.clone());
    request.season = season;
    request.episode = episode;
    request.quality_cap = quality_cap;
    request.allow_adult = allow_adult;
    (request, query, season, episode)
}

fn non_magnet_source_allowed(hit: &Hit, allow_adult: bool) -> bool {
    allow_adult
        || playr::backend::moderation::check_hit(hit) == playr::backend::moderation::Verdict::Allow
}

fn download_source_from_hit(
    hit: &Hit,
    query: &str,
    quality: Option<Height>,
    allow_adult: bool,
) -> Option<String> {
    let source = playr::backend::search::best_source(hit, quality).ok()?;
    if playr::backend::media::is_magnet(&source.url) {
        if !magnet_matches_request_title(&source.url, query) {
            return None;
        }
    } else if !non_magnet_source_allowed(hit, allow_adult) {
        return None;
    }
    Some(source.url)
}

fn select_download_source(
    hits: &[Hit],
    query: &str,
    quality: Option<Height>,
    allow_adult: bool,
    cancel: &ServeCancel,
) -> Option<String> {
    for hit in hits {
        if cancel.is_cancelled() {
            return None;
        }
        if let Some(source) = download_source_from_hit(hit, query, quality, allow_adult) {
            return Some(source);
        }
    }
    None
}

/// Resolve a raw title query into the first downloadable magnet or direct URL.
///
/// # Errors
///
/// Returns the cancellation marker, an archive search failure, or a no-match
/// message when no title source can be downloaded.
pub(crate) fn resolve_download_source(
    target: &str,
    quality_cap: Option<u32>,
    allow_adult: bool,
    cancel: &ServeCancel,
) -> std::result::Result<String, String> {
    if cancel.is_cancelled() {
        return Err(CANCELLED.to_string());
    }
    let (request, query, season, episode) =
        download_source_request(target, quality_cap, allow_adult);
    if query.trim().is_empty() {
        return Err("No title to search for".to_string());
    }
    let context = title_search_context(&request, season, episode);
    let (hits, _had_torrent_hits) = search_torrent_title_hits(&context, &query, |ctx, query| {
        playr::backend::engine::search_torrent_group_cancellable(ctx, query, cancel.flag())
    });
    if cancel.is_cancelled() {
        return Err(CANCELLED.to_string());
    }
    if let Some(source) =
        select_download_source(&hits, &query, context.quality, context.allow_adult, cancel)
    {
        return Ok(source);
    }
    if cancel.is_cancelled() {
        return Err(CANCELLED.to_string());
    }
    let archive =
        match playr::backend::engine::search_archive_cancellable(&context, &query, cancel.flag()) {
            Ok(hits) => hits,
            Err(_) if cancel.is_cancelled() => return Err(CANCELLED.to_string()),
            Err(error) => return Err(error.to_string()),
        };
    if cancel.is_cancelled() {
        return Err(CANCELLED.to_string());
    }
    let mut archive_hits = archive;
    prepare_title_hits(&mut archive_hits, &query, season, episode);
    if let Some(source) = select_download_source(
        &archive_hits,
        &query,
        context.quality,
        context.allow_adult,
        cancel,
    ) {
        return Ok(source);
    }
    if cancel.is_cancelled() {
        return Err(CANCELLED.to_string());
    }
    Err(format!("No downloadable source found for \"{query}\""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use playr::backend::error::Engine;
    use playr::backend::search::HitSource;

    fn magnet(ch: char) -> String {
        format!("magnet:?xt=urn:btih:{}", ch.to_string().repeat(40))
    }

    fn magnet_hit(title: &str, link: String) -> Hit {
        Hit {
            title: title.to_string(),
            year: None,
            downloads: 0,
            seeds: 10,
            quality: None,
            season: None,
            episode: None,
            episode_end: None,
            is_pack: false,
            source_name: None,
            source: HitSource::Magnet {
                magnet: link,
                engine: Engine::Knaben,
            },
        }
    }

    fn archive_hit(title: &str) -> Hit {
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
            source: HitSource::Archive {
                identifier: "sintel".to_string(),
            },
        }
    }

    #[test]
    fn download_source_request_cleans_title_and_keeps_episode_coordinates() {
        let (request, query, season, episode) =
            download_source_request("Severance S01E02", Some(1080), false);
        assert_eq!(query, "Severance");
        assert_eq!((season, episode), (Some(1), Some(2)));
        assert_eq!(request.title, "Severance");
        assert_eq!(request.quality_cap, Some(1080));
        assert_eq!(request.season, Some(1));
        assert_eq!(request.episode, Some(2));
        assert!(!request.allow_adult);
    }

    #[test]
    fn selection_skips_mismatched_magnet_dn_and_picks_first_matching_magnet() {
        let wanted = "Severance";
        let good = magnet('b');
        let wrong_dn = format!("{}&dn=Other.Show.S01E02", magnet('a'));
        let hits = vec![
            magnet_hit("Severance S01E02", wrong_dn),
            magnet_hit("Severance S01E02", good.clone()),
        ];
        let selected = select_download_source(&hits, wanted, None, false, &ServeCancel::new());
        assert_eq!(selected.as_deref(), Some(good.as_str()));
    }

    #[test]
    fn selection_rejects_non_magnet_sources_blocked_by_moderation_unless_allowed() {
        let mut hit = archive_hit("Sintel");
        assert!(non_magnet_source_allowed(&hit, false));
        hit.source_name = Some("pornhub".to_string());
        assert!(!non_magnet_source_allowed(&hit, false));
        assert!(non_magnet_source_allowed(&hit, true));
    }

    #[test]
    fn selection_checks_cancel_before_accepting_hits() {
        let cancel = ServeCancel::new();
        cancel.cancel();
        let hits = vec![magnet_hit("Severance", magnet('a'))];
        assert_eq!(
            select_download_source(&hits, "Severance", None, false, &cancel),
            None
        );
    }

    #[test]
    fn resolve_download_source_cancels_before_network_and_rejects_empty_queries() {
        let cancel = ServeCancel::new();
        cancel.cancel();
        assert_eq!(
            resolve_download_source("Severance", None, false, &cancel),
            Err("cancelled".to_string())
        );
        let err = resolve_download_source("   ", None, false, &ServeCancel::new())
            .expect_err("empty query must fail");
        assert!(err.contains("No title"), "{err}");
    }
}
