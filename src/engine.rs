use std::sync::atomic::{AtomicBool, Ordering};

use tracing::debug;

use crate::error::Result;
use crate::media::Height;
use crate::search::Hit;

/// Parameters for a catalog search across torrent and archive engines.
#[derive(Debug, Clone, Copy)]
pub struct SearchContext {
    /// Maximum quality height in pixels.
    pub quality: Option<Height>,
    /// Maximum number of hits to return.
    pub limit: usize,
    /// Wanted season number.
    pub season: Option<u32>,
    /// Wanted episode number.
    pub episode: Option<u32>,
    /// Whether adult content is explicitly allowed.
    pub allow_adult: bool,
}

pub(crate) trait SearchEngine {
    fn name(&self) -> &'static str;

    fn search(&self, context: &SearchContext, query: &str) -> Result<Vec<Hit>>;
}

pub(crate) struct TorrentGroup;

impl SearchEngine for TorrentGroup {
    fn name(&self) -> &'static str {
        "torrent"
    }

    fn search(&self, context: &SearchContext, query: &str) -> Result<Vec<Hit>> {
        Ok(crate::torrent::search_all(
            query,
            context.limit,
            context.quality,
        ))
    }
}

pub(crate) struct ArchiveEngine;

impl SearchEngine for ArchiveEngine {
    fn name(&self) -> &'static str {
        "archive.org"
    }

    fn search(&self, context: &SearchContext, query: &str) -> Result<Vec<Hit>> {
        crate::search::search(query, context.limit)
    }
}

fn torrent_engines() -> Vec<Box<dyn SearchEngine + Send + Sync>> {
    vec![
        Box::new(crate::knaben::KnabenEngine),
        Box::new(TorrentGroup),
    ]
}

fn is_cancelled(cancelled: Option<&AtomicBool>) -> bool {
    cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed))
}

fn search_engines_parallel_with(
    engines: &[Box<dyn SearchEngine + Send + Sync>],
    context: &SearchContext,
    query: &str,
    cancelled: Option<&AtomicBool>,
) -> Vec<Hit> {
    let names: Vec<&'static str> = engines.iter().map(|engine| engine.name()).collect();
    let outcomes: Vec<Option<Result<Vec<Hit>>>> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(engines.len());
        for engine in engines {
            if is_cancelled(cancelled) {
                handles.push(None);
                continue;
            }
            handles.push(Some(scope.spawn(move || {
                if is_cancelled(cancelled) {
                    return Ok(Vec::new());
                }
                engine.search(context, query)
            })));
        }
        handles
            .into_iter()
            .map(|handle| handle.map_or_else(|| Some(Ok(Vec::new())), |handle| handle.join().ok()))
            .collect()
    });
    let mut hits = Vec::new();
    for (name, outcome) in names.into_iter().zip(outcomes) {
        match outcome {
            Some(Ok(found)) => hits.extend(found),
            Some(Err(error)) => {
                debug!(%error, engine = name, "torrent search failed; skipping");
            }
            None => {
                debug!(engine = name, "torrent search panicked; skipping");
            }
        }
    }
    hits
}

/// Search all torrent engines and rank the combined hits.
pub fn search_torrent_group(context: &SearchContext, query: &str) -> Vec<Hit> {
    search_torrent_group_with_cancel(context, query, None)
}

/// Search all torrent engines with cancellation support.
#[cfg(feature = "frontend-api")]
pub fn search_torrent_group_cancellable(
    context: &SearchContext,
    query: &str,
    cancelled: &AtomicBool,
) -> Vec<Hit> {
    search_torrent_group_with_cancel(context, query, Some(cancelled))
}

fn search_torrent_group_with_cancel(
    context: &SearchContext,
    query: &str,
    cancelled: Option<&AtomicBool>,
) -> Vec<Hit> {
    if is_cancelled(cancelled) {
        return Vec::new();
    }
    let engines = torrent_engines();
    let mut hits = search_engines_parallel_with(&engines, context, query, cancelled);
    if is_cancelled(cancelled) {
        return Vec::new();
    }
    crate::torrent::rank(&mut hits, query);
    crate::torrent::apply_quality_cap(&mut hits, context.quality);
    apply_moderation(&mut hits, context.allow_adult);
    hits.truncate(context.limit.max(1));
    hits
}

fn apply_moderation(hits: &mut Vec<Hit>, requested: bool) {
    apply_moderation_with(hits, crate::moderation::effective_allow_adult(requested));
}

fn apply_moderation_with(hits: &mut Vec<Hit>, effective_allow: bool) {
    if effective_allow {
        return;
    }
    let before = hits.len();
    hits.retain(|hit| crate::moderation::check_hit(hit) == crate::moderation::Verdict::Allow);
    let filtered = before - hits.len();
    if filtered > 0 {
        debug!(filtered, "filtered hits by moderation from search results");
    }
}

/// Search the Internet Archive film collection.
///
/// # Errors
///
/// Propagates archive search request and JSON errors as [`crate::error::Error`].
pub fn search_archive(context: &SearchContext, query: &str) -> Result<Vec<Hit>> {
    search_archive_with_cancel(context, query, None)
}

/// Search the Internet Archive film collection with cancellation support.
///
/// # Errors
///
/// Propagates archive search request and JSON errors as [`crate::error::Error`].
#[cfg(feature = "frontend-api")]
pub fn search_archive_cancellable(
    context: &SearchContext,
    query: &str,
    cancelled: &AtomicBool,
) -> Result<Vec<Hit>> {
    search_archive_with_cancel(context, query, Some(cancelled))
}

fn search_archive_with_cancel(
    context: &SearchContext,
    query: &str,
    cancelled: Option<&AtomicBool>,
) -> Result<Vec<Hit>> {
    if is_cancelled(cancelled) {
        return Ok(Vec::new());
    }
    let mut hits = ArchiveEngine.search(context, query)?;
    if is_cancelled(cancelled) {
        return Ok(Vec::new());
    }
    apply_moderation(&mut hits, context.allow_adult);
    Ok(hits)
}

#[cfg(test)]
mod tests;
