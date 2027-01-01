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
    let _env = crate::moderation::lock_moderation_admin_env();
    let adult = vec![hit("Hot.Porn.Stars.XXX.2023"), hit("xXx 2002 1080p")];

    let mut hits = adult.clone();
    apply_moderation_with(&mut hits, true);
    assert_eq!(hits.len(), 2);

    let mut hits = adult.clone();
    apply_moderation(&mut hits, true);
    assert_eq!(hits.len(), 0);

    let mut hits = adult;
    apply_moderation_with(&mut hits, false);
    assert_eq!(hits.len(), 0);
}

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
    let engines: Vec<Box<dyn SearchEngine + Send + Sync>> = vec![
        Box::new(FakeEngine::ok("knaben", 200, &["Sintel Knaben"])),
        Box::new(FakeEngine::ok("yts", 200, &["Sintel YTS"])),
        Box::new(FakeEngine::ok("third", 200, &["Sintel Third"])),
    ];
    let context = test_context();
    let start = Instant::now();
    let hits = search_engines_parallel_with(&engines, &context, "sintel", None);
    let elapsed = start.elapsed();
    eprintln!("parallel (3x200ms fakes): {elapsed:?}");
    assert_eq!(
        titles(&hits),
        ["Sintel Knaben", "Sintel YTS", "Sintel Third"]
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
    let engines: Vec<Box<dyn SearchEngine + Send + Sync>> = vec![
        Box::new(FakeEngine::ok("first", 150, &["Sintel A"])),
        Box::new(FakeEngine::fail("broken")),
        Box::new(FakeEngine::ok("third", 0, &["Sintel C1", "Sintel C2"])),
    ];
    let context = test_context();
    let parallel = search_engines_parallel_with(&engines, &context, "sintel", None);
    let serial = run_serial(&engines, &context, "sintel");
    assert_eq!(parallel, serial);
    assert_eq!(titles(&parallel), ["Sintel A", "Sintel C1", "Sintel C2"]);
}

#[test]
fn parallel_output_is_deterministic_across_runs() {
    let engines: Vec<Box<dyn SearchEngine + Send + Sync>> = vec![
        Box::new(FakeEngine::ok("slow", 120, &["Sintel Slow"])),
        Box::new(FakeEngine::ok("mid", 60, &["Sintel Mid"])),
        Box::new(FakeEngine::ok("fast", 0, &["Sintel Fast"])),
    ];
    let context = test_context();
    let expected = search_engines_parallel_with(&engines, &context, "sintel", None);
    for _ in 0..4 {
        assert_eq!(
            search_engines_parallel_with(&engines, &context, "sintel", None),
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
    let hits = search_engines_parallel_with(&engines, &context, "sintel", None);
    assert_eq!(titles(&hits), ["Sintel Steady"]);
}

#[test]
fn cancelled_parallel_search_skips_launching_engines() {
    struct CountingEngine(std::sync::Arc<std::sync::atomic::AtomicUsize>);
    impl SearchEngine for CountingEngine {
        fn name(&self) -> &'static str {
            "counting"
        }

        fn search(&self, _context: &SearchContext, _query: &str) -> Result<Vec<Hit>> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(Vec::new())
        }
    }
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let engines: Vec<Box<dyn SearchEngine + Send + Sync>> = vec![
        Box::new(CountingEngine(std::sync::Arc::clone(&calls))),
        Box::new(CountingEngine(std::sync::Arc::clone(&calls))),
    ];
    let cancelled = std::sync::atomic::AtomicBool::new(true);
    let hits = search_engines_parallel_with(&engines, &test_context(), "sintel", Some(&cancelled));
    assert_eq!(hits, Vec::new());
    assert_eq!(
        calls.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "a cancelled search must not launch queued engines"
    );
}
