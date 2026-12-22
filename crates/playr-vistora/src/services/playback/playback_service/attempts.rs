use std::collections::HashSet;

use playr::backend::embedded::VpnPolicy;

use super::super::playback_decision::{CompatStatus, assess};
use super::super::title_match::magnet_matches_request_title;
use super::magnet::{MagnetServeOptions, ServeAttemptError, start_served_magnet};
use super::requests::{ServeCancel, ServeFailure, ServeOutcome};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ServedDisposition {
    Playable,
    Defer,
}

pub(super) fn served_disposition(url: &str) -> ServedDisposition {
    match assess(url, None).compat {
        CompatStatus::Unchecked | CompatStatus::Embeddable | CompatStatus::Remuxable => {
            ServedDisposition::Playable
        }
        CompatStatus::ExternalOnly | CompatStatus::Unknown => ServedDisposition::Defer,
    }
}

pub(super) fn remember_fallback(slot: &mut Option<String>, url: &str) {
    if slot.is_none() {
        *slot = Some(url.to_string());
    }
}

pub(super) fn final_serve_outcome(
    fallback_url: Option<String>,
    last_error: Option<String>,
    too_large_error: Option<String>,
    query: &str,
) -> ServeOutcome {
    if let Some(url) = fallback_url {
        return ServeOutcome::ExternalOnly { url };
    }
    if let Some(error) = last_error {
        return ServeOutcome::Failed {
            failure: ServeFailure::other(error),
        };
    }
    if let Some(error) = too_large_error {
        return ServeOutcome::TooLarge { error };
    }
    ServeOutcome::Failed {
        failure: ServeFailure::no_match(format!("no match for \"{query}\"")),
    }
}

pub(super) enum AcceptedHit {
    Served(Box<playr::backend::embedded::ServedMagnet>),
    Direct(String),
}

pub(super) struct HitAttemptConfig<'a> {
    pub(super) quality: Option<playr::backend::media::Height>,
    pub(super) season: Option<u32>,
    pub(super) episode: Option<u32>,
    pub(super) query: &'a str,
    pub(super) vpn_iface: Option<&'a str>,
    pub(super) vpn_policy: VpnPolicy,
    pub(super) allow_adult: bool,
    pub(super) subtitles: &'a playr::backend::embedded::ServeSubtitleOptions<'a>,
}

impl<'a> HitAttemptConfig<'a> {
    pub(super) const fn magnet_options(&self) -> MagnetServeOptions<'a> {
        MagnetServeOptions {
            vpn_iface: self.vpn_iface,
            vpn_policy: self.vpn_policy,
            season: self.season,
            episode: self.episode,
            subtitles: self.subtitles,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum AttemptOutcome<T> {
    Playable(T),
    Deferred(String),
    TooLarge(String),
    Retry(String),
    Fatal(ServeFailure),
}

#[derive(Debug, Default)]
pub(super) struct AttemptProgress {
    pub(super) fallback_url: Option<String>,
    pub(super) last_error: Option<String>,
    pub(super) too_large_error: Option<String>,
    pub(super) attempted_infohashes: HashSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct AttemptSequenceOutcome<T> {
    pub(super) accepted: Option<T>,
    pub(super) fatal: Option<ServeFailure>,
}

pub(super) fn run_attempt_sequence<C, T>(
    candidates: impl IntoIterator<Item = C>,
    progress: &mut AttemptProgress,
    cancel: &ServeCancel,
    mut infohash_of: impl FnMut(&C) -> Option<String>,
    mut attempt: impl FnMut(C) -> AttemptOutcome<T>,
) -> AttemptSequenceOutcome<T> {
    for candidate in candidates {
        if cancel.is_cancelled() {
            break;
        }
        if let Some(hash) = infohash_of(&candidate) {
            let normalized = hash.to_ascii_lowercase();
            if !progress.attempted_infohashes.insert(normalized) {
                continue;
            }
        }
        match attempt(candidate) {
            AttemptOutcome::Playable(value) => {
                return AttemptSequenceOutcome {
                    accepted: Some(value),
                    fatal: None,
                };
            }
            AttemptOutcome::Deferred(url) => remember_fallback(&mut progress.fallback_url, &url),
            AttemptOutcome::TooLarge(error) => progress.too_large_error = Some(error),
            AttemptOutcome::Retry(error) => progress.last_error = Some(error),
            AttemptOutcome::Fatal(failure) => {
                return AttemptSequenceOutcome {
                    accepted: None,
                    fatal: Some(failure),
                };
            }
        }
    }
    AttemptSequenceOutcome {
        accepted: None,
        fatal: None,
    }
}

#[derive(Debug, Clone)]
pub(super) enum ServeCandidate {
    PreferredMagnet(String),
    Hit(playr::backend::search::Hit),
}

pub(super) fn serve_candidates(
    preferred_magnet: Option<String>,
    hits: Vec<playr::backend::search::Hit>,
) -> Vec<ServeCandidate> {
    let mut candidates = Vec::with_capacity(hits.len() + usize::from(preferred_magnet.is_some()));
    if let Some(magnet) = preferred_magnet {
        candidates.push(ServeCandidate::PreferredMagnet(magnet));
    }
    candidates.extend(hits.into_iter().map(ServeCandidate::Hit));
    candidates
}

fn magnet_infohash(magnet: &str) -> Option<String> {
    playr::backend::embedded::parse_magnet(magnet)
        .ok()
        .map(|parsed| parsed.infohash.to_ascii_lowercase())
}

pub(super) fn attempt_infohash(candidate: &ServeCandidate) -> Option<String> {
    match candidate {
        ServeCandidate::PreferredMagnet(magnet) => magnet_infohash(magnet),
        ServeCandidate::Hit(hit) => match &hit.source {
            playr::backend::search::HitSource::Magnet { magnet, .. } => magnet_infohash(magnet),
            _ => None,
        },
    }
}

pub(super) fn attempt_candidate(
    candidate: ServeCandidate,
    config: &mut HitAttemptConfig<'_>,
) -> AttemptOutcome<AcceptedHit> {
    match candidate {
        ServeCandidate::PreferredMagnet(magnet) => attempt_magnet(&magnet, config),
        ServeCandidate::Hit(hit) => attempt_hit(&hit, config),
    }
}

fn served_candidate_outcome(
    served: playr::backend::embedded::ServedMagnet,
) -> AttemptOutcome<AcceptedHit> {
    let url = served.url().to_owned();
    match served_disposition(&url) {
        ServedDisposition::Playable => {
            AttemptOutcome::Playable(AcceptedHit::Served(Box::new(served)))
        }
        ServedDisposition::Defer => {
            served.close();
            AttemptOutcome::Deferred(url)
        }
    }
}

pub(super) fn attempt_magnet(
    magnet: &str,
    config: &mut HitAttemptConfig<'_>,
) -> AttemptOutcome<AcceptedHit> {
    let options = config.magnet_options();
    match start_served_magnet(magnet, &options) {
        Ok(served) => served_candidate_outcome(served),
        Err(ServeAttemptError::TooLarge(error)) => AttemptOutcome::TooLarge(error),
        Err(ServeAttemptError::Retry(error)) => AttemptOutcome::Retry(error),
        Err(ServeAttemptError::Fatal(failure)) => AttemptOutcome::Fatal(failure),
    }
}

fn best_source_failure(error: playr::backend::error::Error) -> AttemptOutcome<AcceptedHit> {
    if matches!(
        error,
        playr::backend::error::Error::RemoteVideoTooLarge { .. }
    ) {
        AttemptOutcome::TooLarge(error.to_string())
    } else {
        AttemptOutcome::Retry(error.to_string())
    }
}

fn attempt_hit(
    hit: &playr::backend::search::Hit,
    config: &mut HitAttemptConfig<'_>,
) -> AttemptOutcome<AcceptedHit> {
    use playr::backend::moderation::Verdict;

    let source = match playr::backend::search::best_source(hit, config.quality) {
        Ok(source) => source,
        Err(error) => return best_source_failure(error),
    };
    if playr::backend::media::is_magnet(&source.url)
        && !magnet_matches_request_title(&source.url, config.query)
    {
        return AttemptOutcome::Retry(format!("source title does not match \"{}\"", config.query));
    }
    if !playr::backend::media::is_magnet(&source.url)
        && !config.allow_adult
        && playr::backend::moderation::check_hit(hit) != Verdict::Allow
    {
        return AttemptOutcome::Retry(format!(
            "blocked by adult-content filter: \"{}\"",
            hit.title
        ));
    }
    tracing::info!("watching from {}", hit.source_log_line(&source));
    if playr::backend::media::is_magnet(&source.url) {
        attempt_magnet(&source.url, config)
    } else {
        match served_disposition(&source.url) {
            ServedDisposition::Playable => {
                AttemptOutcome::Playable(AcceptedHit::Direct(source.url))
            }
            ServedDisposition::Defer => AttemptOutcome::Deferred(source.url),
        }
    }
}
