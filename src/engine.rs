//! Search-engine seams: one trait, a small ordered registry, and the
//! aggregation `run::find` drives.
//!
//! Engines are tried in registry order and their hits concatenated. A
//! failing torrent engine contributes no hits (the error is logged at
//! `debug!` and skipped); the archive engine is the exception, because it
//! is the fallback of last resort and its error must still surface when
//! nothing else ran.
//!
//! A `PlayerBackend` trait is deliberately deferred: `player.rs` has a
//! single concrete backend and no second implementation to abstract over
//! yet, so extracting it now would be speculative.

use tracing::debug;

use crate::error::Result;
use crate::media::Height;
use crate::search::Hit;

/// Everything an engine needs from the command line.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SearchContext<'a> {
    /// curl executable used for every HTTP fetch.
    pub curl_bin: &'a str,
    /// FlareSolverr endpoint for Cloudflare-challenged pages.
    pub flaresolverr_url: &'a str,
    /// Resolution cap honoured by the torrent engines.
    pub quality: Option<Height>,
    /// How many hits to keep.
    pub limit: usize,
}

/// One title-search engine.
pub(crate) trait SearchEngine {
    /// Short engine name for `debug!` logs (e.g. `"YTS"`).
    fn name(&self) -> &'static str;

    /// Search for `query`.
    ///
    /// # Errors
    ///
    /// Torrent-backed implementations may return an error for a failed
    /// request; the registry logs and skips them. The archive
    /// implementation propagates its error to the caller.
    fn search(&self, context: &SearchContext<'_>, query: &str) -> Result<Vec<Hit>>;
}

/// The torrent group: YTS, then 1337x Movies (see [`crate::torrent`]).
///
/// Its failures are already handled per-engine inside
/// [`crate::torrent::search_all`], so this wrapper never errors.
pub(crate) struct TorrentGroup;

impl SearchEngine for TorrentGroup {
    fn name(&self) -> &'static str {
        "torrent"
    }

    fn search(&self, context: &SearchContext<'_>, query: &str) -> Result<Vec<Hit>> {
        Ok(crate::torrent::search_all(
            context.curl_bin,
            context.flaresolverr_url,
            query,
            context.limit,
            context.quality,
        ))
    }
}

/// The Internet Archive film collection (see [`crate::search`]).
pub(crate) struct ArchiveEngine;

impl SearchEngine for ArchiveEngine {
    fn name(&self) -> &'static str {
        "archive.org"
    }

    fn search(&self, context: &SearchContext<'_>, query: &str) -> Result<Vec<Hit>> {
        crate::search::search(context.curl_bin, query, context.limit)
    }
}

/// Torrent engines in the order they are tried: Knaben first (it
/// aggregates the other trackers, series included), then the
/// YTS/1337x group. Ranking runs over the concatenation, so order
/// here is fetch order, not display priority.
fn torrent_engines() -> Vec<Box<dyn SearchEngine>> {
    vec![
        Box::new(crate::knaben::KnabenEngine),
        Box::new(TorrentGroup),
    ]
}

/// Run every torrent engine in registry order, best match first.
///
/// A failing engine is logged and skipped, exactly as the individual
/// YTS/1337x engines behave inside [`crate::torrent`]: an empty result
/// means "no torrent match anywhere" and the caller falls back to the
/// archive. Ranking/capping are re-applied over the concatenation so
/// engines rank against each other rather than behind the group; both
/// steps are idempotent for the group, which already applied them.
pub(crate) fn search_torrent_group(context: &SearchContext<'_>, query: &str) -> Vec<Hit> {
    let mut hits = Vec::new();
    for engine in torrent_engines() {
        match engine.search(context, query) {
            Ok(found) => hits.extend(found),
            Err(error) => {
                debug!(%error, engine = engine.name(), "torrent search failed; skipping");
            }
        }
    }
    crate::torrent::rank(&mut hits, query);
    crate::torrent::apply_quality_cap(&mut hits, context.quality);
    hits.truncate(context.limit.max(1));
    hits
}

/// Search only the archive engine.
///
/// # Errors
///
/// Propagates [`crate::search::search`]'s errors (curl missing/failed,
/// unreadable response, no result list); the archive is fatal when it is
/// the only engine asked.
pub(crate) fn search_archive(context: &SearchContext<'_>, query: &str) -> Result<Vec<Hit>> {
    ArchiveEngine.search(context, query)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_names_are_stable() {
        assert_eq!(TorrentGroup.name(), "torrent");
        assert_eq!(ArchiveEngine.name(), "archive.org");
        assert_eq!(torrent_engines().len(), 2);
    }
}
