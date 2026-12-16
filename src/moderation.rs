//! Central adult-content moderation service.
//!
//! Adult blocking is STRICT: it is always on and not user-disableable.
//! The only escape hatch is an operator-set environment variable
//! (`PLAYR_MODERATION_ADMIN=1`, see [`admin_override`]); a user-facing
//! `--allow-adult` flag or setting toggle on its own has no effect
//! unless that override is present (see [`effective_allow_adult`]).
//!
//! Callers ask for a [`Verdict`] per title/hit and must treat both
//! `Block` and [`Verdict::Uncertain`] as "drop" (fail-closed):
//! `Uncertain` means there was not enough metadata to classify (for
//! example a blank title), and guessing "allow" there would leak
//! unclassified results.
//!
//! Classification itself is delegated to [`crate::content_filter`]
//! (depended on only via `blocked_reason` / `is_blocked_for_query`);
//! this module adds, on top of the title classifier:
//!
//! * checks over extra texts (descriptions, genre lists, …),
//! * a source denylist (built-in adult site/tracker tokens plus an
//!   operator-configured list — see below),
//! * a per-process verdict cache.
//!
//! # Source denylist loading
//!
//! Built-in tokens are matched case-insensitively as substrings of the
//! source string (tracker name / engine name / tracker host).
//! Operator entries come from two places, loaded once per process
//! ([`std::sync::OnceLock`]) — restart the process to reload them,
//! which is acceptable for a desktop app:
//!
//! * `$XDG_STATE_HOME/playr/blocked-sources.txt` (fallback
//!   `~/.local/state/playr/blocked-sources.txt`, resolved via the
//!   parent of [`crate::history::canonical_history_path`] — global
//!   across profiles): one entry per line, blank lines and `#`
//!   comments ignored.
//! * `PLAYR_BLOCKED_SOURCES`: colon-separated entries.
//!
//! A missing/unreadable admin file is ignored (logged at `debug!`);
//! the built-ins still apply. Loading never panics.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, OnceLock};

use tracing::debug;

use crate::search::{Hit, HitSource};
use crate::util::normalize;

/// Moderation outcome for one title/hit.
///
/// Callers must drop both `Block` and `Uncertain` (fail-closed).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Verdict {
    /// Safe to show.
    Allow,
    /// Adult/blocked content — must be hidden.
    Block,
    /// Not enough metadata to classify — must be hidden (fail-closed).
    Uncertain,
}

/// Built-in adult domain/site tokens matched (case-insensitively, as a
/// substring) against the source string.
const BUILTIN_SOURCE_TOKENS: &[&str] = &[
    "pornhub",
    "xvideos",
    "xhamster",
    "brazzers",
    "bangbros",
    "realitykings",
    "pornbox",
    "pornworld",
    "onlyfans",
    "spankbang",
    "youporn",
];

/// Operator-configured denylist entries (admin file + env), loaded
/// once per process. Restart to reload.
static CONFIGURED_SOURCES: OnceLock<Vec<String>> = OnceLock::new();

/// Per-process verdict cache, keyed by normalized title, extra texts
/// and source. Unbounded but per-process: it dies with the process,
/// and a desktop session classifies a bounded working set of titles.
static VERDICT_CACHE: LazyLock<Mutex<HashMap<String, Verdict>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Parse admin-file lines into denylist entries (pure).
///
/// Lines are trimmed and lower-cased; blank lines and lines starting
/// with `#` (after trimming) are ignored. Duplicates are dropped so
/// [`status_summary`]'s configured count stays meaningful. An entry
/// that is only `#…` mid-line is kept whole (no inline comments).
fn parse_blocked_source_lines(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let entry = line.trim();
        if entry.is_empty() || entry.starts_with('#') {
            continue;
        }
        let entry = entry.to_lowercase();
        if !out.contains(&entry) {
            out.push(entry);
        }
    }
    out
}

/// Parse `PLAYR_BLOCKED_SOURCES` (colon-separated) into entries (pure).
fn parse_blocked_source_env(value: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in value.split(':') {
        let entry = part.trim().to_lowercase();
        if entry.is_empty() || out.contains(&entry) {
            continue;
        }
        out.push(entry);
    }
    out
}

/// All configured entries: admin file first, then the env var.
/// Never panics; an unreadable admin file contributes nothing.
fn load_configured_sources() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    // Canonical state home (NOT profile-aware): blocked-sources.txt is
    // a machine-admin file and must stay global across profiles (#32).
    let path = crate::history::canonical_history_path()
        .parent()
        .map_or_else(
            || std::path::PathBuf::from("blocked-sources.txt"),
            |parent| parent.join("blocked-sources.txt"),
        );
    match std::fs::read_to_string(&path) {
        Ok(text) => out.extend(parse_blocked_source_lines(&text)),
        Err(error) => {
            debug!(path = %path.display(), %error, "moderation: blocked-sources file not readable; ignoring it");
        }
    }
    if let Ok(value) = std::env::var("PLAYR_BLOCKED_SOURCES") {
        for entry in parse_blocked_source_env(&value) {
            if !out.contains(&entry) {
                out.push(entry);
            }
        }
    }
    out
}

/// The operator-configured denylist entries, loaded once per process.
fn configured_sources() -> &'static Vec<String> {
    CONFIGURED_SOURCES.get_or_init(load_configured_sources)
}

/// Whether `source` matches any denylist token as a case-insensitive
/// substring. Pure over the supplied tokens.
fn source_is_denied(source: &str, tokens: &[String]) -> bool {
    let haystack = source.to_lowercase();
    tokens
        .iter()
        .any(|token| !token.is_empty() && haystack.contains(token.as_str()))
}

/// Whether `source` (tracker name, site/engine name, or tracker host)
/// is denylisted by the built-in or configured source tokens.
/// Case-insensitive substring match; blank sources never match.
#[must_use]
pub(crate) fn is_source_blocked(source: &str) -> bool {
    !source.trim().is_empty() && source_denied(source)
}

/// Whether `source` is denylisted by the built-ins or the configured
/// entries.
fn source_denied(source: &str) -> bool {
    if BUILTIN_SOURCE_TOKENS
        .iter()
        .any(|token| source.to_lowercase().contains(token))
    {
        return true;
    }
    source_is_denied(source, configured_sources())
}

/// Cache key: normalized title + extra texts + sources, so a clean
/// classification never masks a tainted extra text (or vice versa).
fn cache_key(title: &str, extra_texts: &[&str], sources: &[String]) -> String {
    let mut key = normalize(title);
    for extra in extra_texts {
        key.push('|');
        key.push_str(&normalize(extra));
    }
    for source in sources {
        key.push('|');
        key.push_str(&normalize(source));
    }
    key
}

/// Uncached classification core shared by [`check`] and [`check_hit`].
fn classify(title: &str, extra_texts: &[&str], sources: &[&str]) -> Verdict {
    if title.trim().is_empty() || normalize(title).is_empty() {
        return Verdict::Uncertain;
    }
    let mut texts: Vec<&str> = Vec::with_capacity(extra_texts.len() + 1);
    texts.push(title);
    texts.extend(extra_texts.iter().copied());
    if crate::content_filter::blocked_for_texts(&texts).is_some() {
        return Verdict::Block;
    }
    if sources.iter().any(|source| source_denied(source)) {
        return Verdict::Block;
    }
    Verdict::Allow
}

/// Classify `title` (plus `extra_texts` such as a description or genre
/// list) from `source` (tracker/site/engine name, when known).
///
/// * Blank title → [`Verdict::Uncertain`].
/// * [`crate::content_filter`] blocks the title or any extra text →
///   [`Verdict::Block`] (no query exemption, ever).
/// * `source` hits the source denylist → [`Verdict::Block`].
/// * Otherwise [`Verdict::Allow`].
///
/// Results are cached per process (see [`VERDICT_CACHE`]).
#[must_use]
pub(crate) fn check(title: &str, extra_texts: &[&str], source: Option<&str>) -> Verdict {
    let sources: Vec<String> = source.map_or_else(Vec::new, |s| vec![s.to_string()]);
    let source_refs: Vec<&str> = sources.iter().map(String::as_str).collect();
    check_inner(title, extra_texts, &sources, &source_refs)
}

/// Classify a whole [`Hit`]: its title, its `source_name` (Knaben
/// tracker) and the engine name derived from its [`HitSource`].
#[must_use]
pub(crate) fn check_hit(hit: &Hit) -> Verdict {
    let mut sources: Vec<String> = Vec::new();
    if let Some(name) = &hit.source_name
        && !name.trim().is_empty()
    {
        sources.push(name.clone());
    }
    let engine_name = match &hit.source {
        HitSource::Magnet { engine, .. } | HitSource::Page { engine, .. } => {
            Some(engine.to_string())
        }
        HitSource::Archive { .. } => None,
    };
    if let Some(name) = engine_name {
        sources.push(name);
    }
    let source_refs: Vec<&str> = sources.iter().map(String::as_str).collect();
    check_inner(&hit.title, &[], &sources, &source_refs)
}

fn check_inner(
    title: &str,
    extra_texts: &[&str],
    sources: &[String],
    source_refs: &[&str],
) -> Verdict {
    let key = cache_key(title, extra_texts, sources);
    // A poisoned cache lock must never panic the moderation path:
    // recover the inner map and carry on.
    let mut guard = match VERDICT_CACHE.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if let Some(cached) = guard.get(&key) {
        return *cached;
    }
    let verdict = classify(title, extra_texts, source_refs);
    guard.insert(key, verdict);
    verdict
}

/// Whether the operator admin override is present:
/// `PLAYR_MODERATION_ADMIN=1`. This is the ONLY way an `allow_adult`
/// request takes effect; there is no user-facing toggle.
#[must_use]
pub(crate) fn admin_override() -> bool {
    std::env::var("PLAYR_MODERATION_ADMIN").is_ok_and(|value| value == "1")
}

/// Effective `allow_adult`: the request only counts when the admin
/// override is set. Wire this where `SearchContext.allow_adult` is
/// populated (CLI `run` path, Vistora playback) — the engine itself
/// also re-checks via this function, fail-closed.
#[must_use]
pub(crate) fn effective_allow_adult(requested: bool) -> bool {
    requested && admin_override()
}

/// Whether `title` (plus `extra_texts`, from `source` when known) may
/// be *shown*: `true` only when the admin override is present or
/// [`check`] returns [`Verdict::Allow`]. Display gating fails closed
/// exactly like playback: a blank title ([`Verdict::Uncertain`]),
/// a blocked title/extra text, or a denylisted source all hide the
/// row. Mirrors [`check`]'s signature.
#[must_use]
#[cfg(test)]
pub(crate) fn is_visible(title: &str, extra_texts: &[&str], source: Option<&str>) -> bool {
    is_visible_with_override(title, extra_texts, source, admin_override())
}

/// `is_visible` over an explicit override flag (the
/// `resolved_moderation_detail` pattern): `allow_override` must
/// already be [`admin_override`]-gated by the caller. Lets tests and
/// call sites that captured the override once stay deterministic.
#[must_use]
pub(crate) fn is_visible_with_override(
    title: &str,
    extra_texts: &[&str],
    source: Option<&str>,
    allow_override: bool,
) -> bool {
    allow_override || check(title, extra_texts, source) == Verdict::Allow
}

/// Number of entries in the per-process verdict cache (issue #68):
/// a diagnostics count only — the cache is in-memory and dies with
/// the process, so there is nothing to clear. A poisoned lock
/// recovers the inner map like [`check_inner`] does.
#[must_use]
#[cfg_attr(
    not(feature = "vistora"),
    allow(
        dead_code,
        reason = "consumed only by the feature-gated Vistora diagnostics UI; CLI-only builds never call it"
    )
)]
pub(crate) fn verdict_cache_len() -> usize {
    match VERDICT_CACHE.lock() {
        Ok(guard) => guard.len(),
        Err(poisoned) => poisoned.into_inner().len(),
    }
}

/// One-line moderation status for a Settings UI, e.g.
/// `"Adult blocking: always on · admin override: off · blocked sources: 11 built-in + 2 configured"`.
#[must_use]
#[cfg_attr(
    not(feature = "vistora"),
    allow(
        dead_code,
        reason = "consumed only by the feature-gated Vistora diagnostics/settings UI; CLI-only builds never call it"
    )
)]
pub(crate) fn status_summary() -> String {
    let override_state = if admin_override() { "on" } else { "off" };
    format!(
        "Adult blocking: always on · admin override: {override_state} · blocked sources: {} built-in + {} configured",
        BUILTIN_SOURCE_TOKENS.len(),
        configured_sources().len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Engine;
    use crate::search::HitSource;

    fn hit(title: &str, source_name: Option<&str>, source: HitSource) -> Hit {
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
            source_name: source_name.map(ToString::to_string),
            source,
        }
    }

    #[test]
    fn blank_title_is_uncertain() {
        assert_eq!(check("", &[], None), Verdict::Uncertain);
        assert_eq!(check("   ", &[], None), Verdict::Uncertain);
        assert_eq!(
            check_hit(&hit(
                " ",
                None,
                HitSource::Archive {
                    identifier: "x".to_string()
                }
            )),
            Verdict::Uncertain
        );
    }

    #[test]
    fn blocked_title_is_block() {
        assert_eq!(
            check("Hot.Porn.Stars.XXX.2023 1080p", &[], None),
            Verdict::Block
        );
        assert_eq!(check("Sintel 2010 1080p", &[], None), Verdict::Allow);
    }

    #[test]
    fn tainted_extra_text_is_block() {
        assert_eq!(
            check("Clean Title 2024", &["a pornographic description"], None),
            Verdict::Block
        );
        assert_eq!(
            check("Clean Title 2024", &["a wholesome description"], None),
            Verdict::Allow
        );
    }

    #[test]
    fn denylisted_source_substring_is_block() {
        // Case-insensitive substring of the source string.
        assert_eq!(
            check("Clean Title 2024", &[], Some("PornHub mirror")),
            Verdict::Block
        );
        assert_eq!(
            check("Clean Title 2024", &[], Some("xvideos.example")),
            Verdict::Block
        );
        assert_eq!(
            check("Clean Title 2024", &[], Some("1337x")),
            Verdict::Allow
        );
        assert_eq!(check("Clean Title 2024", &[], Some("YTS")), Verdict::Allow);
    }

    #[test]
    fn check_hit_uses_source_name_and_engine() {
        let magnet = || HitSource::Magnet {
            magnet: "magnet:?xt=urn:btih:deadbeef".to_string(),
            engine: Engine::Knaben,
        };
        // Denylisted Knaben tracker blocks even a clean title.
        assert_eq!(
            check_hit(&hit("Clean Title 2024", Some("spankbang"), magnet())),
            Verdict::Block
        );
        // Ordinary tracker + clean title allows.
        assert_eq!(
            check_hit(&hit("Clean Title 2024", Some("1337x"), magnet())),
            Verdict::Allow
        );
        // Archive hits have no engine/source_name to deny.
        assert_eq!(
            check_hit(&hit(
                "Clean Title 2024",
                None,
                HitSource::Archive {
                    identifier: "sintel".to_string()
                }
            )),
            Verdict::Allow
        );
    }

    #[test]
    fn verdicts_are_cached_consistently() {
        for _ in 0..2 {
            assert_eq!(check("Sintel 2010 1080p", &[], Some("YTS")), Verdict::Allow);
            assert_eq!(
                check("Sintel 2010 1080p", &["porn"], Some("YTS")),
                Verdict::Block
            );
        }
    }

    #[test]
    fn admin_file_lines_parser_skips_comments_blanks_and_dupes() {
        let text = "# comment\n\n  Example.COM  \n#another\nfoo.example\n\nEXAMPLE.com\n  # indented comment\n";
        assert_eq!(
            parse_blocked_source_lines(text),
            ["example.com", "foo.example"]
        );
        assert_eq!(parse_blocked_source_lines("").len(), 0);
        assert_eq!(parse_blocked_source_lines("# only comments\n\n").len(), 0);
    }

    #[test]
    fn env_sources_parser_splits_colons_and_skips_empties() {
        assert_eq!(
            parse_blocked_source_env("Example.com: foo.example ::EXAMPLE.com:"),
            ["example.com", "foo.example"]
        );
        assert_eq!(parse_blocked_source_env("").len(), 0);
        assert_eq!(parse_blocked_source_env("::").len(), 0);
    }

    #[test]
    fn source_denylist_matching_is_case_insensitive_substring() {
        let tokens = vec!["bad.example".to_string()];
        assert!(source_is_denied("BAD.EXAMPLE", &tokens));
        assert!(source_is_denied("mirror.bad.example.org", &tokens));
        assert!(!source_is_denied("badexample", &tokens));
        assert!(!source_is_denied("anything", &tokens));
        assert!(!source_is_denied("anything", &[]));
    }

    #[test]
    fn unrequested_allow_adult_never_takes_effect() {
        // Only the false side is env-independent; the true side needs
        // PLAYR_MODERATION_ADMIN=1, which tests must not mutate.
        assert!(!effective_allow_adult(false));
    }

    #[test]
    fn is_visible_hides_blank_blocked_denylisted_and_tainted_without_override() {
        // Blank -> Uncertain -> hidden (fail-closed), even with extras.
        assert!(!is_visible_with_override("", &[], None, false));
        assert!(!is_visible_with_override("   ", &[], None, false));
        // Clean -> visible.
        assert!(is_visible_with_override(
            "Sintel 2010 1080p",
            &[],
            None,
            false
        ));
        assert!(is_visible_with_override(
            "Clean Title 2024",
            &["a wholesome description"],
            Some("YTS"),
            false
        ));
        // Adult title -> hidden; tainted extra text -> hidden.
        assert!(!is_visible_with_override(
            "Hot.Porn.Stars.XXX.2023 1080p",
            &[],
            None,
            false
        ));
        assert!(!is_visible_with_override(
            "Clean Title 2024",
            &["a pornographic description"],
            None,
            false
        ));
        // Denylisted source with a clean title -> hidden.
        assert!(!is_visible_with_override(
            "Clean Title 2024",
            &[],
            Some("PornHub mirror"),
            false
        ));
    }

    #[test]
    fn is_visible_override_lifts_every_direction() {
        // The admin override (PLAYR_MODERATION_ADMIN=1) is the only lift.
        assert!(is_visible_with_override("", &[], None, true));
        assert!(is_visible_with_override(
            "Hot.Porn.Stars.XXX.2023 1080p",
            &["a pornographic description"],
            Some("PornHub mirror"),
            true
        ));
    }

    #[test]
    fn is_visible_delegates_to_inner_with_current_admin_env() {
        let cases: &[(&str, &[&str], Option<&str>)] = &[
            ("", &[], None),
            ("Sintel 2010 1080p", &[], Some("YTS")),
            ("Clean Title 2024", &["a pornographic description"], None),
            ("Clean Title 2024", &[], Some("xvideos.example")),
        ];
        for (title, extras, source) in cases {
            assert_eq!(
                is_visible(title, extras, *source),
                is_visible_with_override(title, extras, *source, admin_override()),
                "title={title:?} source={source:?}"
            );
        }
    }

    #[test]
    fn verdict_cache_len_counts_cached_verdicts() {
        // Issue #68 diagnostics: the count is process-global, so
        // only monotonicity after a fresh classification is asserted.
        let before = verdict_cache_len();
        let _verdict = check("A Genuinely Unique Title For Cache Len 987654", &[], None);
        assert!(verdict_cache_len() > before);
    }

    #[test]
    fn status_summary_reports_always_on_and_counts() {
        let summary = status_summary();
        assert!(
            summary.starts_with("Adult blocking: always on"),
            "{summary}"
        );
        assert!(summary.contains("admin override:"), "{summary}");
        assert!(summary.contains("built-in"), "{summary}");
        assert!(summary.contains("configured"), "{summary}");
    }
}
