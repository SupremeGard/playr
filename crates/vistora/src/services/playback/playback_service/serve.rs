use std::thread;

use super::ServeTitleRequest;
use super::attempts::{
    AcceptedHit, AttemptProgress, AttemptSequenceOutcome, HitAttemptConfig, ServeCandidate,
    attempt_candidate, attempt_infohash, final_serve_outcome, run_attempt_sequence,
    serve_candidates,
};
use super::magnet::hold_served;
use super::requests::{
    ServeCancel, ServeCloseHandle, ServeFailure, ServeOutcome, ServeRoute, serve_title_query,
};
use super::title_hits::prepare_title_hits;

pub(crate) fn serve_title(
    request: ServeTitleRequest,
    cancel: ServeCancel,
    on_done: impl FnOnce(ServeOutcome) + Send + 'static,
) {
    thread::spawn(move || serve_title_on_thread(request, cancel, on_done));
}

fn serve_title_on_thread(
    request: ServeTitleRequest,
    cancel: ServeCancel,
    on_done: impl FnOnce(ServeOutcome) + Send,
) {
    if cancel.is_cancelled() {
        return;
    }
    let (query, season, episode) = serve_title_query(&request);
    let context = title_search_context(&request, season, episode);
    let subtitles = playr::backend::embedded::ServeSubtitleOptions {
        include_subtitles: request.include_subtitles,
        sub_lang: request.subtitle_lang.as_deref(),
        sub_pick: request.subtitle_pick,
    };
    let mut attempt_config = HitAttemptConfig {
        quality: context.quality,
        season,
        episode,
        query: query.as_str(),
        vpn_iface: request.vpn_iface.as_deref(),
        vpn_policy: request.vpn_policy,
        allow_adult: context.allow_adult,
        subtitles: &subtitles,
        discovery: request.discovery.clone(),
    };
    let mut progress = AttemptProgress::default();
    let preferred_attempted = request.preferred_magnet.is_some();
    let preferred = run_candidates(
        serve_candidates(request.preferred_magnet, Vec::new()),
        &mut attempt_config,
        &mut progress,
        &cancel,
    );
    if let Some(stop) = sequence_stop(preferred, &cancel) {
        emit_stop(stop, &cancel, on_done);
        return;
    }
    if query.trim().is_empty() {
        finalize_without_query(&query, progress, &cancel, on_done);
        return;
    }
    let (hits, had_torrent_hits) = match search_title_hits(
        &context,
        &query,
        preferred_attempted,
        &mut progress,
        &cancel,
    ) {
        Ok(found) => found,
        Err(error) => {
            if !cancel.is_cancelled() {
                on_done(ServeOutcome::Failed {
                    failure: ServeFailure::other(error),
                });
            }
            return;
        }
    };
    if cancel.is_cancelled() {
        return;
    }
    let outcome = run_candidates(
        serve_candidates(None, hits),
        &mut attempt_config,
        &mut progress,
        &cancel,
    );
    if let Some(stop) = sequence_stop(outcome, &cancel) {
        emit_stop(stop, &cancel, on_done);
        return;
    }
    if had_torrent_hits
        && let Some(stop) = run_archive_fallback(
            &context,
            &query,
            &mut attempt_config,
            &mut progress,
            &cancel,
        )
    {
        emit_stop(stop, &cancel, on_done);
        return;
    }
    if cancel.is_cancelled() {
        return;
    }
    on_done(final_serve_outcome(
        progress.fallback_url,
        progress.last_error,
        progress.too_large_error,
        &query,
    ));
}

pub(super) fn title_search_context(
    request: &ServeTitleRequest,
    season: Option<u32>,
    episode: Option<u32>,
) -> playr::backend::engine::SearchContext {
    let quality = request
        .quality_cap
        .and_then(playr::backend::media::Height::new);
    playr::backend::engine::SearchContext {
        quality,
        limit: 10,
        season,
        episode,
        allow_adult: playr::backend::moderation::effective_allow_adult(request.allow_adult),
    }
}

enum SequenceStop {
    Cancelled,
    Fatal(ServeFailure),
    Accepted(AcceptedHit),
}

fn sequence_stop(
    outcome: AttemptSequenceOutcome<AcceptedHit>,
    cancel: &ServeCancel,
) -> Option<SequenceStop> {
    if cancel.is_cancelled() {
        if let Some(accepted) = outcome.accepted {
            close_accepted(accepted);
        }
        return Some(SequenceStop::Cancelled);
    }
    if let Some(fatal) = outcome.fatal {
        Some(SequenceStop::Fatal(fatal))
    } else {
        outcome.accepted.map(SequenceStop::Accepted)
    }
}

fn close_accepted(accepted: AcceptedHit) {
    if let AcceptedHit::Served { served, .. } = accepted {
        served.close();
    }
}

fn emit_stop(stop: SequenceStop, cancel: &ServeCancel, on_done: impl FnOnce(ServeOutcome) + Send) {
    match stop {
        SequenceStop::Cancelled => {}
        SequenceStop::Fatal(failure) => {
            if !cancel.is_cancelled() {
                on_done(ServeOutcome::Failed { failure });
            }
        }
        SequenceStop::Accepted(accepted) => emit_accepted(accepted, cancel, on_done),
    }
}

fn finalize_without_query(
    query: &str,
    mut progress: AttemptProgress,
    cancel: &ServeCancel,
    on_done: impl FnOnce(ServeOutcome) + Send,
) {
    if cancel.is_cancelled() {
        return;
    }
    if progress.last_error.is_none() && progress.too_large_error.is_none() {
        progress.last_error = Some("no clean title available for fallback search".to_string());
    }
    on_done(final_serve_outcome(
        progress.fallback_url,
        progress.last_error,
        progress.too_large_error,
        query,
    ));
}

fn run_candidates(
    candidates: Vec<ServeCandidate>,
    config: &mut HitAttemptConfig<'_>,
    progress: &mut AttemptProgress,
    cancel: &ServeCancel,
) -> AttemptSequenceOutcome<AcceptedHit> {
    run_attempt_sequence(
        candidates,
        progress,
        cancel,
        attempt_infohash,
        |candidate| attempt_candidate(candidate, config),
    )
}

fn run_archive_fallback(
    context: &playr::backend::engine::SearchContext,
    query: &str,
    config: &mut HitAttemptConfig<'_>,
    progress: &mut AttemptProgress,
    cancel: &ServeCancel,
) -> Option<SequenceStop> {
    if cancel.is_cancelled() {
        return Some(SequenceStop::Cancelled);
    }
    let Ok(mut archive_hits) =
        playr::backend::engine::search_archive_cancellable(context, query, cancel.flag())
    else {
        return None;
    };
    if cancel.is_cancelled() {
        return Some(SequenceStop::Cancelled);
    }
    prepare_title_hits(&mut archive_hits, query, context.season, context.episode);
    let outcome = run_candidates(
        serve_candidates(None, archive_hits),
        config,
        progress,
        cancel,
    );
    sequence_stop(outcome, cancel)
}

const TORRENT_TITLE_CANDIDATE_LIMIT: usize = 100;

pub(super) fn search_torrent_title_hits(
    context: &playr::backend::engine::SearchContext,
    query: &str,
    mut search: impl FnMut(
        &playr::backend::engine::SearchContext,
        &str,
    ) -> Vec<playr::backend::search::Hit>,
) -> (Vec<playr::backend::search::Hit>, bool) {
    let candidate_context = playr::backend::engine::SearchContext {
        limit: context.limit.max(TORRENT_TITLE_CANDIDATE_LIMIT),
        ..*context
    };
    let mut hits = search(&candidate_context, query);
    let mut had_torrent_hits = !hits.is_empty();
    prepare_title_hits(&mut hits, query, context.season, context.episode);
    if hits.is_empty()
        && let (Some(season), Some(episode)) = (context.season, context.episode)
    {
        let untagged = playr::backend::engine::SearchContext {
            season: None,
            episode: None,
            ..candidate_context
        };
        let mut untagged_hits = search(&untagged, query);
        had_torrent_hits |= !untagged_hits.is_empty();
        prepare_title_hits(&mut untagged_hits, query, Some(season), Some(episode));
        hits = untagged_hits;
    }
    hits.truncate(context.limit.max(1));
    (hits, had_torrent_hits)
}

fn search_title_hits(
    context: &playr::backend::engine::SearchContext,
    query: &str,
    preferred_attempted: bool,
    progress: &mut AttemptProgress,
    cancel: &ServeCancel,
) -> Result<(Vec<playr::backend::search::Hit>, bool), String> {
    if cancel.is_cancelled() {
        return Ok((Vec::new(), false));
    }
    let (mut hits, had_torrent_hits) = search_torrent_title_hits(context, query, |ctx, query| {
        playr::backend::engine::search_torrent_group_cancellable(ctx, query, cancel.flag())
    });
    if cancel.is_cancelled() {
        return Ok((Vec::new(), false));
    }
    if !had_torrent_hits {
        match playr::backend::engine::search_archive_cancellable(context, query, cancel.flag()) {
            Ok(archive_hits) => {
                hits = archive_hits;
                if cancel.is_cancelled() {
                    return Ok((Vec::new(), had_torrent_hits));
                }
                prepare_title_hits(&mut hits, query, context.season, context.episode);
            }
            Err(_) if cancel.is_cancelled() => return Ok((Vec::new(), had_torrent_hits)),
            Err(error) if preferred_attempted => {
                if progress.last_error.is_none() {
                    progress.last_error = Some(error.to_string());
                }
            }
            Err(error) => return Err(error.to_string()),
        }
    }
    if cancel.is_cancelled() {
        return Ok((Vec::new(), had_torrent_hits));
    }
    Ok((hits, had_torrent_hits))
}

fn emit_accepted(
    accepted: AcceptedHit,
    cancel: &ServeCancel,
    on_done: impl FnOnce(ServeOutcome) + Send,
) {
    if cancel.is_cancelled() {
        close_accepted(accepted);
        return;
    }
    match accepted {
        AcceptedHit::Served { served, route } => hold_served(*served, route, on_done),
        AcceptedHit::Direct(url) => on_done(ServeOutcome::Serving {
            url,
            route: ServeRoute::Direct,
            subtitle_path: None,
            subtitle_lang: None,
            subtitle_error: None,
            vpn_protection: None,
            close: ServeCloseHandle::none(),
            live_stats: None,
        }),
    }
}
