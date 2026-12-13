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
pub(crate) struct SearchContext {
    /// Resolution cap honoured by the torrent engines.
    pub quality: Option<Height>,
    /// How many hits to keep.
    pub limit: usize,
    /// Requested season, when the search targets a series episode.
    pub season: Option<u32>,
    /// Requested episode, when the search targets a series episode.
    pub episode: Option<u32>,
    /// Requested allowance of adult/pornographic titles in the results.
    ///
    /// Adult blocking is strict (see [`crate::moderation`]): this request
    /// only takes effect when the operator admin override
    /// (`PLAYR_MODERATION_ADMIN=1`) is present — the engine re-checks
    /// via [`crate::moderation::effective_allow_adult`]. Otherwise hits
    /// whose moderation verdict is not `Allow` (blocked, or uncertain
    /// metadata) are dropped — even when the query itself names blocked
    /// terms. There is no user-facing way to disable moderation.
    pub allow_adult: bool,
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
    fn search(&self, context: &SearchContext, query: &str) -> Result<Vec<Hit>>;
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

    fn search(&self, context: &SearchContext, query: &str) -> Result<Vec<Hit>> {
        Ok(crate::torrent::search_all(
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

    fn search(&self, context: &SearchContext, query: &str) -> Result<Vec<Hit>> {
        crate::search::search(query, context.limit)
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
pub(crate) fn search_torrent_group(context: &SearchContext, query: &str) -> Vec<Hit> {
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
    // Moderate before truncating so the limit still fills with legit hits.
    apply_moderation(&mut hits, context.allow_adult);
    hits.truncate(context.limit.max(1));
    hits
}

/// Apply strict moderation to `hits`.
///
/// `requested` is the caller's `allow_adult` request; it only keeps
/// everything when [`crate::moderation::effective_allow_adult`] also
/// passes (admin override present). Otherwise a hit survives iff
/// [`crate::moderation::check_hit`] is `Allow` — both `Block` and
/// `Uncertain` are dropped, fail-closed, with no query exemption.
fn apply_moderation(hits: &mut Vec<Hit>, requested: bool) {
    apply_moderation_with(hits, crate::moderation::effective_allow_adult(requested));
}

/// [`apply_moderation`] with an already-resolved effective allowance.
/// Split out so the filtering itself is testable without mutating the
/// `PLAYR_MODERATION_ADMIN` environment variable.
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

/// Search only the archive engine.
///
/// # Errors
///
/// Propagates [`crate::search::search`]'s errors (request failed,
/// unreadable response, no result list); the archive is fatal when it is
/// the only engine asked.
pub(crate) fn search_archive(context: &SearchContext, query: &str) -> Result<Vec<Hit>> {
    let mut hits = ArchiveEngine.search(context, query)?;
    // The archive engine already truncated to the limit (see
    // `crate::search::search`), so this can only shrink the result;
    // moderation still keeps adult titles out of the fallback path.
    apply_moderation(&mut hits, context.allow_adult);
    Ok(hits)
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

    fn hit(title: &str) -> Hit {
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
            source: crate::search::HitSource::Archive {
                identifier: title.to_string(),
            },
        }
    }

    #[test]
    fn moderation_drops_adult_and_uncertain_hits_and_keeps_legit_ones() {
        let mut hits = vec![
            hit("Sintel 2010 1080p"),
            hit("Hot.Porn.Stars.XXX.2023"),
            hit("Sex and the City S01E01"),
            // Blank titles are Uncertain, hence dropped fail-closed.
            hit("   "),
        ];
        apply_moderation_with(&mut hits, false);
        let titles: Vec<&str> = hits.iter().map(|hit| hit.title.as_str()).collect();
        assert_eq!(titles, ["Sintel 2010 1080p", "Sex and the City S01E01"]);
    }

    #[test]
    fn moderation_drops_denylisted_sources_even_with_clean_titles() {
        let mut tainted = hit("Clean Title 2024");
        tainted.source_name = Some("PornHub".to_string());
        let mut hits = vec![tainted, hit("Clean Title 2024")];
        apply_moderation_with(&mut hits, false);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].source_name, None);
    }

    #[test]
    fn moderation_passes_everything_only_when_effectively_allowed() {
        let adult = vec![hit("Hot.Porn.Stars.XXX.2023"), hit("xXx 2002 1080p")];

        // Effective allowance (admin override resolved by the caller /
        // `apply_moderation`) keeps every hit, blocked or not.
        let mut hits = adult.clone();
        apply_moderation_with(&mut hits, true);
        assert_eq!(hits.len(), 2);

        // Without it, a mere `allow_adult` request does nothing: the
        // public wrapper resolves through `effective_allow_adult`, so
        // `requested = true` still drops (no admin env in tests).
        let mut hits = adult.clone();
        apply_moderation(&mut hits, true);
        assert_eq!(hits.len(), 0);

        // No query exemption survives into moderation: blocked titles
        // are dropped regardless of what was searched for.
        let mut hits = adult;
        apply_moderation_with(&mut hits, false);
        assert_eq!(hits.len(), 0);
    }
}
