use serde_json::Value;
use tracing::debug;

use super::super::super::super::ProfileContext;
use super::ttl::{details_cache, list_cache};
use playr::backend::search::{get_text, percent_encode};

#[must_use]
pub(crate) fn has_api_key(ctx: &ProfileContext) -> bool {
    api_key(ctx).is_some()
}

#[must_use]
pub(super) fn has_api_key_from(
    configured: Option<&str>,
    env_tmdb: Option<&str>,
    env_playr: Option<&str>,
) -> bool {
    let non_blank = |value: Option<&str>| value.is_some_and(|text| !text.trim().is_empty());
    non_blank(configured) || non_blank(env_tmdb.or(env_playr))
}

#[must_use]
pub(crate) fn has_api_key_in_settings(configured: Option<&str>) -> bool {
    let (env_tmdb, env_playr) = env_api_keys();
    has_api_key_from(configured, env_tmdb.as_deref(), env_playr.as_deref())
}

pub(super) fn resolve_api_key(configured: Option<&String>, env: Option<String>) -> Option<String> {
    let pick = |value: &str| {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    };
    configured
        .and_then(|value| pick(value))
        .or_else(|| env.and_then(|value| pick(&value)))
}

pub(super) fn resolve_api_key_from(
    configured: Option<&String>,
    env_tmdb: Option<String>,
    env_playr: Option<String>,
) -> Option<String> {
    resolve_api_key(configured, env_tmdb.or(env_playr))
}

#[derive(Debug, Default)]
pub(super) enum CachedKey {
    #[default]
    Unresolved,
    Resolved {
        slug: Option<String>,
        key: Option<String>,
    },
}

#[derive(Debug, Default)]
pub(super) struct ApiKeyCache {
    resolved: std::sync::Mutex<CachedKey>,
}

impl ApiKeyCache {
    pub(super) fn get_or_load_for(
        &self,
        slug: Option<&str>,
        load: impl FnOnce() -> Option<String>,
    ) -> Option<String> {
        let mut slot = self
            .resolved
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let CachedKey::Resolved {
            slug: cached_slug,
            key,
        } = &*slot
            && cached_slug.as_deref() == slug
        {
            return key.clone();
        }
        let resolved = load();
        *slot = CachedKey::Resolved {
            slug: slug.map(ToOwned::to_owned),
            key: resolved.clone(),
        };
        resolved
    }

    pub(super) fn invalidate(&self) {
        let mut slot = self
            .resolved
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *slot = CachedKey::Unresolved;
    }
}

pub(super) static API_KEY_CACHE: std::sync::OnceLock<ApiKeyCache> = std::sync::OnceLock::new();

pub(super) fn api_key_cache() -> &'static ApiKeyCache {
    API_KEY_CACHE.get_or_init(ApiKeyCache::default)
}

pub(super) fn env_api_keys() -> &'static (Option<String>, Option<String>) {
    static ENV_KEYS: std::sync::OnceLock<(Option<String>, Option<String>)> =
        std::sync::OnceLock::new();
    ENV_KEYS.get_or_init(|| {
        (
            std::env::var("TMDB_API_KEY").ok(),
            std::env::var("PLAYR_TMDB_API_KEY").ok(),
        )
    })
}

pub(crate) fn invalidate_api_key_cache() {
    api_key_cache().invalidate();
    list_cache().invalidate();
    details_cache().invalidate();
}

#[cfg(feature = "vistora-tests")]
static API_KEY_DISK_LOADS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(feature = "vistora-tests")]
pub(crate) fn reset_api_key_disk_loads() {
    API_KEY_DISK_LOADS.store(0, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(feature = "vistora-tests")]
#[must_use]
pub(crate) fn api_key_disk_loads() -> usize {
    API_KEY_DISK_LOADS.load(std::sync::atomic::Ordering::Relaxed)
}

pub(super) fn load_resolved_api_key(ctx: &ProfileContext) -> Option<String> {
    #[cfg(feature = "vistora-tests")]
    API_KEY_DISK_LOADS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let configured = crate::services::settings_service::load(ctx).tmdb_api_key;
    let (env_tmdb, env_playr) = env_api_keys();
    resolve_api_key_from(configured.as_ref(), env_tmdb.clone(), env_playr.clone())
}

pub(crate) fn api_key(ctx: &ProfileContext) -> Option<String> {
    api_key_cache().get_or_load_for(ctx.slug(), || load_resolved_api_key(ctx))
}

pub(crate) fn with_api_key(url: &str, key: &str) -> String {
    let separator = if url.contains('?') { '&' } else { '?' };
    format!("{url}{separator}api_key={}", percent_encode(key, false))
}

pub(super) const REDACTED: &str = "REDACTED";

pub(super) fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let hex_value = |byte: u8| -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    };
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let decoded = if bytes[index] == b'%' && index + 2 < bytes.len() {
            match (hex_value(bytes[index + 1]), hex_value(bytes[index + 2])) {
                (Some(high), Some(low)) => Some(high << 4 | low),
                _ => None,
            }
        } else {
            None
        };
        if let Some(byte) = decoded {
            out.push(byte);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(super) fn is_api_key_name(raw_name: &str) -> bool {
    percent_decode(raw_name).eq_ignore_ascii_case("api_key")
}

pub(crate) fn redact_api_key(url: &str) -> String {
    let fragment_at = url.find('#').unwrap_or(url.len());
    let Some(query_at) = url[..fragment_at].find('?') else {
        return url.to_string();
    };
    let (head, rest) = url.split_at(query_at + 1);
    let (query, fragment) = rest.split_at(rest.find('#').unwrap_or(rest.len()));
    let mut redacted = String::with_capacity(url.len());
    redacted.push_str(head);
    for (index, segment) in query.split('&').enumerate() {
        if index > 0 {
            redacted.push('&');
        }
        let name = segment.split('=').next().unwrap_or_default();
        if is_api_key_name(name) {
            redacted.push_str("api_key=");
            redacted.push_str(REDACTED);
        } else {
            redacted.push_str(segment);
        }
    }
    redacted.push_str(fragment);
    redacted
}

pub(crate) fn redact_api_key_in_text(text: &str) -> String {
    const fn is_delimiter(byte: u8) -> bool {
        matches!(
            byte,
            b'&' | b' '
                | b'\t'
                | b'\r'
                | b'\n'
                | b'\''
                | b'"'
                | b'<'
                | b'>'
                | b'`'
                | b','
                | b';'
                | b')'
                | b']'
                | b'}'
        )
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut copied_up_to = 0;
    let mut search_from = 0;
    while let Some(relative) = text[search_from..].find('=') {
        let eq = search_from + relative;
        let mut start = eq;
        while start > 0 && !is_delimiter(bytes[start - 1]) && bytes[start - 1] != b'?' {
            start -= 1;
        }
        if start < copied_up_to || !is_api_key_name(&text[start..eq]) {
            search_from = eq + 1;
            continue;
        }
        let value_start = eq + 1;
        let mut value_end = value_start;
        while value_end < bytes.len() && !is_delimiter(bytes[value_end]) {
            value_end += 1;
        }
        out.push_str(&text[copied_up_to..=eq]);
        out.push_str(REDACTED);
        copied_up_to = value_end;
        search_from = value_end;
    }
    out.push_str(&text[copied_up_to..]);
    out
}

pub(crate) fn get_json(url: &str) -> Option<Value> {
    let text = match get_text(url) {
        Ok(text) => text,
        Err(error) => {
            debug!(
                error = %redact_api_key_in_text(&error.to_string()),
                url = %redact_api_key(url),
                "metadata: TMDB request failed"
            );
            return None;
        }
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(value) => Some(value),
        Err(error) => {
            debug!(
                error = %redact_api_key_in_text(&error.to_string()),
                url = %redact_api_key(url),
                "metadata: TMDB response was not JSON"
            );
            None
        }
    }
}
