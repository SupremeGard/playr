use std::time::Duration;

use serde_json::Value;

use crate::error::{Error, Result};

use super::{METADATA_API, SEARCH_API};

/// User-agent header sent with HTTP search requests.
pub const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0 Safari/537.36";

pub(super) fn get_json(url: &str) -> Result<Value> {
    let text = get_text(url)?;
    serde_json::from_str(&text).map_err(|source| Error::SearchJson {
        service: "archive.org",
        source,
    })
}

pub(crate) fn env_or(name: &str, default: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

pub(super) fn search_api() -> String {
    env_or("PLAYR_ARCHIVE_API", SEARCH_API)
}

pub(super) fn metadata_api() -> String {
    env_or("PLAYR_ARCHIVE_METADATA", METADATA_API)
}

const MAX_RESPONSE_BYTES: u64 = 10 * 1024 * 1024;

/// Shared HTTP agent configured for search and metadata requests.
pub fn shared_agent() -> &'static ureq::Agent {
    static SHARED_AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    SHARED_AGENT.get_or_init(|| {
        ureq::Agent::new_with_config(
            ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(30)))
                .build(),
        )
    })
}

/// Fetch the response body of `url` as text.
///
/// # Errors
///
/// Returns [`Error::SearchRequestFailed`] when the request or body read fails.
pub fn get_text(url: &str) -> Result<String> {
    let mut response = shared_agent()
        .get(url)
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|error| Error::SearchRequestFailed {
            detail: match error {
                ureq::Error::StatusCode(code) => {
                    format!("request to {url} failed with HTTP {code}")
                }
                other => format!("request to {url} failed: {other}"),
            },
        })?;
    response
        .body_mut()
        .with_config()
        .limit(MAX_RESPONSE_BYTES)
        .lossy_utf8(true)
        .read_to_string()
        .map_err(|error| Error::SearchRequestFailed {
            detail: format!("request to {url} failed: {error}"),
        })
}
