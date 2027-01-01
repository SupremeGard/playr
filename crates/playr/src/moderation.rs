use std::collections::{HashMap, VecDeque};
use std::sync::{LazyLock, Mutex, OnceLock};

use tracing::debug;

use crate::search::{Hit, HitSource};
use crate::util::normalize;

/// Outcome of adult-content moderation for a title or source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Verdict {
    /// The title or source is allowed.
    Allow,
    /// The title or source is blocked.
    Block,
    /// The title or source could not be classified.
    Uncertain,
}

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

static CONFIGURED_SOURCES: OnceLock<Vec<String>> = OnceLock::new();

const MAX_VERDICT_CACHE_ENTRIES: usize = 4096;

struct VerdictCache {
    entries: HashMap<String, Verdict>,
    order: VecDeque<String>,
}

impl VerdictCache {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn get(&self, key: &str) -> Option<Verdict> {
        self.entries.get(key).copied()
    }

    fn insert(&mut self, key: String, verdict: Verdict) {
        if let Some(slot) = self.entries.get_mut(&key) {
            *slot = verdict;
            return;
        }
        if self.entries.len() >= MAX_VERDICT_CACHE_ENTRIES
            && let Some(oldest) = self.order.pop_front()
        {
            self.entries.remove(&oldest);
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, verdict);
    }

    #[cfg(any(feature = "frontend-api", test))]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

static VERDICT_CACHE: LazyLock<Mutex<VerdictCache>> =
    LazyLock::new(|| Mutex::new(VerdictCache::new()));

#[cfg(test)]
static MODERATION_ADMIN_ENV_LOCK: Mutex<()> = Mutex::new(());

/// Serialize `PLAYR_MODERATION_ADMIN` reads and writes across unit-test modules.
#[cfg(test)]
pub(crate) fn lock_moderation_admin_env() -> std::sync::MutexGuard<'static, ()> {
    MODERATION_ADMIN_ENV_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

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

fn load_configured_sources() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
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

fn configured_sources() -> &'static Vec<String> {
    CONFIGURED_SOURCES.get_or_init(load_configured_sources)
}

fn source_is_denied(source: &str, tokens: &[String]) -> bool {
    let haystack = source.to_lowercase();
    tokens
        .iter()
        .any(|token| !token.is_empty() && haystack.contains(token.as_str()))
}

#[must_use]
pub(crate) fn is_source_blocked(source: &str) -> bool {
    !source.trim().is_empty() && source_denied(source)
}

fn source_denied(source: &str) -> bool {
    if BUILTIN_SOURCE_TOKENS
        .iter()
        .any(|token| source.to_lowercase().contains(token))
    {
        return true;
    }
    source_is_denied(source, configured_sources())
}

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

/// Compute the moderation verdict for a title, extra text, and optional source.
#[must_use]
pub fn check(title: &str, extra_texts: &[&str], source: Option<&str>) -> Verdict {
    let sources: Vec<String> = source.map_or_else(Vec::new, |s| vec![s.to_string()]);
    let source_refs: Vec<&str> = sources.iter().map(String::as_str).collect();
    check_inner(title, extra_texts, &sources, &source_refs)
}

/// Compute the moderation verdict for a search hit.
#[must_use]
pub fn check_hit(hit: &Hit) -> Verdict {
    let mut sources: Vec<String> = Vec::new();
    if let Some(name) = &hit.source_name
        && !name.trim().is_empty()
    {
        sources.push(name.clone());
    }
    let engine_name = match &hit.source {
        HitSource::Magnet { engine, .. } => Some(engine.to_string()),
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
    let mut guard = match VERDICT_CACHE.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if let Some(cached) = guard.get(&key) {
        return cached;
    }
    let verdict = classify(title, extra_texts, source_refs);
    guard.insert(key, verdict);
    verdict
}

/// Whether the admin moderation override is enabled.
#[must_use]
pub fn admin_override() -> bool {
    std::env::var("PLAYR_MODERATION_ADMIN").is_ok_and(|value| value == "1")
}

/// Effective adult allowance after the admin override is applied.
#[must_use]
pub fn effective_allow_adult(requested: bool) -> bool {
    requested && admin_override()
}

#[must_use]
#[cfg(test)]
pub(crate) fn is_visible(title: &str, extra_texts: &[&str], source: Option<&str>) -> bool {
    is_visible_with_override(title, extra_texts, source, admin_override())
}

/// Whether a title is visible given an explicit override flag.
#[must_use]
pub fn is_visible_with_override(
    title: &str,
    extra_texts: &[&str],
    source: Option<&str>,
    allow_override: bool,
) -> bool {
    allow_override || check(title, extra_texts, source) == Verdict::Allow
}

/// Number of entries currently stored in the moderation verdict cache.
#[must_use]
#[cfg(any(feature = "frontend-api", test))]
pub fn verdict_cache_len() -> usize {
    match VERDICT_CACHE.lock() {
        Ok(guard) => guard.len(),
        Err(poisoned) => poisoned.into_inner().len(),
    }
}

/// Human-readable summary of the moderation configuration.
#[must_use]
#[cfg(any(feature = "frontend-api", test))]
pub fn status_summary() -> String {
    let override_state = if admin_override() { "on" } else { "off" };
    format!(
        "Adult blocking: always on · admin override: {override_state} · blocked sources: {} built-in + {} configured",
        BUILTIN_SOURCE_TOKENS.len(),
        configured_sources().len()
    )
}

#[cfg(test)]
mod tests;
