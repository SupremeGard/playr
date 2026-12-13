//! Search-engine seams: one trait, a small ordered registry, and the
//! aggregation `run::find` drives.
//!
//! Engines run concurrently and their hits are concatenated in registry
//! order, so fetch timing never changes the result (see
//! [`search_engines_parallel`]). A failing torrent engine contributes
//! no hits (the error is logged at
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
fn torrent_engines() -> Vec<Box<dyn SearchEngine + Send + Sync>> {
    vec![
        Box::new(crate::knaben::KnabenEngine),
        Box::new(TorrentGroup),
    ]
}

/// Run every engine concurrently — one scoped thread per engine — and
/// concatenate the hits in registry order.
///
/// Concurrency is the whole point (issue #11): each engine's fetch has
/// its own 30 s timeout, so running them serially could stack those into
/// a ~90 s ceiling before the archive fallback. Results are collected by
/// registry index and joined in that order regardless of completion
/// order, so the concatenation fed to ranking is byte-identical to the
/// old serial loop's: `torrent::rank` is a stable sort whose key ends in
/// the title, and full-key ties keep concatenation order.
///
/// Failure semantics are exactly the serial loop's: a failing engine is
/// logged and skipped (the torrent-group policy). A panicking engine
/// thread is treated the same way — joining it yields `Err`, the panic
/// is logged and that engine contributes no hits instead of crashing
/// the search (or silently yielding wrong results).
fn search_engines_parallel(
    engines: &[Box<dyn SearchEngine + Send + Sync>],
    context: &SearchContext,
    query: &str,
) -> Vec<Hit> {
    let names: Vec<&'static str> = engines.iter().map(|engine| engine.name()).collect();
    // `None` marks a panicked thread (join failed); `Some(Err(_))` an
    // engine that reported its own failure.
    let outcomes: Vec<Option<Result<Vec<Hit>>>> = std::thread::scope(|scope| {
        let handles: Vec<_> = engines
            .iter()
            .map(|engine| scope.spawn(|| engine.search(context, query)))
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().ok())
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

/// Run every torrent engine concurrently (concatenated in registry
/// order), best match first.
///
/// A failing (or panicking) engine is logged and skipped, exactly as the
/// individual YTS/1337x engines behave inside [`crate::torrent`]: an
/// empty result means "no torrent match anywhere" and the caller falls
/// back to the archive. Ranking/capping are re-applied over the
/// concatenation so engines rank against each other rather than behind
/// the group; both steps are idempotent for the group, which already
/// applied them.
pub(crate) fn search_torrent_group(context: &SearchContext, query: &str) -> Vec<Hit> {
    let engines = torrent_engines();
    let mut hits = search_engines_parallel(&engines, context, query);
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
    use std::time::{Duration, Instant};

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

    /// Test double: sleeps `delay`, then yields the scripted outcome.
    enum FakeOutcome {
        Hits(Vec<Hit>),
        Fail,
        Panic,
    }

    struct FakeEngine {
        name: &'static str,
        delay: Duration,
        outcome: FakeOutcome,
    }

    impl FakeEngine {
        fn ok(name: &'static str, delay_ms: u64, titles: &[&str]) -> Self {
            Self {
                name,
                delay: Duration::from_millis(delay_ms),
                outcome: FakeOutcome::Hits(titles.iter().map(|title| hit(title)).collect()),
            }
        }

        fn fail(name: &'static str) -> Self {
            Self {
                name,
                delay: Duration::ZERO,
                outcome: FakeOutcome::Fail,
            }
        }

        fn panicking(name: &'static str) -> Self {
            Self {
                name,
                delay: Duration::ZERO,
                outcome: FakeOutcome::Panic,
            }
        }
    }

    impl SearchEngine for FakeEngine {
        fn name(&self) -> &'static str {
            self.name
        }

        fn search(&self, _context: &SearchContext, _query: &str) -> Result<Vec<Hit>> {
            if !self.delay.is_zero() {
                std::thread::sleep(self.delay);
            }
            match &self.outcome {
                FakeOutcome::Hits(hits) => Ok(hits.clone()),
                FakeOutcome::Fail => Err(crate::error::Error::SearchRequestFailed {
                    detail: "fake engine failure".to_string(),
                }),
                FakeOutcome::Panic => panic!("fake engine {} panicked", self.name),
            }
        }
    }

    fn test_context() -> SearchContext {
        SearchContext {
            quality: None,
            limit: 10,
            season: None,
            episode: None,
            allow_adult: false,
        }
    }

    fn titles(hits: &[Hit]) -> Vec<&str> {
        hits.iter().map(|hit| hit.title.as_str()).collect()
    }

    /// The pre-#11 serial registry loop, kept as the reference model the
    /// parallel runner must match exactly.
    fn run_serial(
        engines: &[Box<dyn SearchEngine + Send + Sync>],
        context: &SearchContext,
        query: &str,
    ) -> Vec<Hit> {
        let mut hits = Vec::new();
        for engine in engines {
            match engine.search(context, query) {
                Ok(found) => hits.extend(found),
                Err(error) => debug!(%error, engine = engine.name(), "skipped"),
            }
        }
        hits
    }

    #[test]
    fn parallel_engines_overlap_instead_of_summing_delays() {
        // Baseline (issue #11, measured before the change): the same
        // three 200 ms fakes through the serial loop took 600.9 ms.
        // Parallel they must cost roughly one delay, not the sum. The
        // 500 ms bound leaves generous headroom over the serial 600 ms
        // (and the >=150 ms floor proves the delays really elapsed).
        let engines: Vec<Box<dyn SearchEngine + Send + Sync>> = vec![
            Box::new(FakeEngine::ok("knaben", 200, &["Sintel Knaben"])),
            Box::new(FakeEngine::ok("yts", 200, &["Sintel YTS"])),
            Box::new(FakeEngine::ok("x1337", 200, &["Sintel 1337x"])),
        ];
        let context = test_context();
        let start = Instant::now();
        let hits = search_engines_parallel(&engines, &context, "sintel");
        let elapsed = start.elapsed();
        eprintln!("parallel (3x200ms fakes): {elapsed:?}");
        assert_eq!(
            titles(&hits),
            ["Sintel Knaben", "Sintel YTS", "Sintel 1337x"]
        );
        assert!(
            elapsed >= Duration::from_millis(150),
            "delays should have elapsed: {elapsed:?}"
        );
        assert!(
            elapsed < Duration::from_millis(500),
            "parallel must beat the 600 ms serial sum: {elapsed:?}"
        );
    }

    #[test]
    fn parallel_matches_serial_on_mixed_success_and_failure() {
        // Completion order is the reverse of registry order (the last
        // engine answers instantly, the first after 150 ms) and the
        // middle engine fails: the concatenation must still be registry
        // order with the failure contributing nothing.
        let engines: Vec<Box<dyn SearchEngine + Send + Sync>> = vec![
            Box::new(FakeEngine::ok("first", 150, &["Sintel A"])),
            Box::new(FakeEngine::fail("broken")),
            Box::new(FakeEngine::ok("third", 0, &["Sintel C1", "Sintel C2"])),
        ];
        let context = test_context();
        let parallel = search_engines_parallel(&engines, &context, "sintel");
        let serial = run_serial(&engines, &context, "sintel");
        assert_eq!(parallel, serial);
        assert_eq!(titles(&parallel), ["Sintel A", "Sintel C1", "Sintel C2"]);
    }

    #[test]
    fn parallel_output_is_deterministic_across_runs() {
        // Descending delays: engines finish in reverse registry order
        // every run, yet the concatenation must be identical each time.
        let engines: Vec<Box<dyn SearchEngine + Send + Sync>> = vec![
            Box::new(FakeEngine::ok("slow", 120, &["Sintel Slow"])),
            Box::new(FakeEngine::ok("mid", 60, &["Sintel Mid"])),
            Box::new(FakeEngine::ok("fast", 0, &["Sintel Fast"])),
        ];
        let context = test_context();
        let expected = search_engines_parallel(&engines, &context, "sintel");
        for _ in 0..4 {
            assert_eq!(
                search_engines_parallel(&engines, &context, "sintel"),
                expected
            );
        }
        assert_eq!(
            titles(&expected),
            ["Sintel Slow", "Sintel Mid", "Sintel Fast"]
        );
    }

    #[test]
    fn panicking_engine_is_skipped_like_a_failing_one() {
        let engines: Vec<Box<dyn SearchEngine + Send + Sync>> = vec![
            Box::new(FakeEngine::panicking("panicky")),
            Box::new(FakeEngine::ok("steady", 10, &["Sintel Steady"])),
        ];
        let context = test_context();
        let hits = search_engines_parallel(&engines, &context, "sintel");
        assert_eq!(titles(&hits), ["Sintel Steady"]);
    }
}
