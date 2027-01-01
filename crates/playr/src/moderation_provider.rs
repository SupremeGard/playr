#![cfg(any(feature = "frontend-api", test))]

#[cfg(test)]
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use tracing::debug;

const DEFAULT_THRESHOLD: f64 = 0.5;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

const MAX_RESPONSE_BYTES: u64 = 1024 * 1024;

const MAX_CACHE_ENTRIES: usize = 4096;

#[cfg(feature = "frontend-api")]
const ENDPOINT_ENV: &str = "PLAYR_NSFW_ENDPOINT";
#[cfg(feature = "frontend-api")]
const API_KEY_ENV: &str = "PLAYR_NSFW_API_KEY";
#[cfg(feature = "frontend-api")]
const THRESHOLD_ENV: &str = "PLAYR_NSFW_THRESHOLD";

/// Image moderation verdict for a URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageVerdict {
    /// The image is considered safe.
    Safe,
    /// The image is considered NSFW.
    Nsfw,
    /// The image could not be classified.
    Uncertain,
    /// No image moderator is configured.
    NotConfigured,
}

impl ImageVerdict {
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn is_blocking(self) -> bool {
        matches!(self, Self::Nsfw | Self::Uncertain)
    }
}

/// Image moderation backend.
pub trait ImageModerator: Send + Sync {
    /// Classify the image at `url`.
    fn verdict_for_url(&self, url: &str) -> ImageVerdict;

    /// Classify a local image file.
    #[cfg(test)]
    fn verdict_for_image_file(&self, _path: &Path) -> ImageVerdict {
        ImageVerdict::Uncertain
    }

    /// Whether this moderator has an active endpoint configuration.
    fn is_configured(&self) -> bool {
        false
    }
}

pub(crate) struct NoopModerator;

impl ImageModerator for NoopModerator {
    fn verdict_for_url(&self, _url: &str) -> ImageVerdict {
        ImageVerdict::NotConfigured
    }

    #[cfg(test)]
    fn verdict_for_image_file(&self, _path: &Path) -> ImageVerdict {
        ImageVerdict::NotConfigured
    }
}

pub(crate) struct HttpModerator {
    endpoint: String,
    api_key: Option<String>,
    threshold: f64,
}

fn shared_agent() -> &'static ureq::Agent {
    static SHARED_AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    SHARED_AGENT.get_or_init(|| {
        ureq::Agent::new_with_config(
            ureq::Agent::config_builder()
                .timeout_global(Some(REQUEST_TIMEOUT))
                .build(),
        )
    })
}

impl HttpModerator {
    fn new(endpoint: &str, api_key: Option<&str>, threshold: f64) -> Self {
        Self {
            endpoint: endpoint.trim().to_string(),
            api_key: api_key.and_then(trim_non_empty),
            threshold: sanitise_threshold(threshold),
        }
    }

    #[cfg(feature = "frontend-api")]
    pub(crate) fn from_env() -> Box<dyn ImageModerator> {
        let endpoint = std::env::var(ENDPOINT_ENV).ok();
        let api_key = std::env::var(API_KEY_ENV).ok();
        let threshold = std::env::var(THRESHOLD_ENV).ok();
        let moderator = moderator_from(
            endpoint.as_deref(),
            api_key.as_deref(),
            threshold.as_deref(),
        );
        if !moderator.is_configured() {
            debug!(
                "image moderation not configured ({ENDPOINT_ENV} unset); poster/frame moderation layer absent"
            );
        }
        moderator
    }

    fn request_verdict(&self, url: &str) -> (ImageVerdict, bool) {
        let mut request = shared_agent()
            .post(&self.endpoint)
            .header("Content-Type", "application/json");
        if let Some(api_key) = &self.api_key {
            request = request.header("x-api-key", api_key.as_str());
        }
        let body = serde_json::json!({ "url": url }).to_string();
        let mut response = match request.send(body) {
            Ok(response) => response,
            Err(error) => {
                debug!(%error, endpoint = %self.endpoint, "image moderation request failed; failing closed");
                return (ImageVerdict::Uncertain, false);
            }
        };
        match response
            .body_mut()
            .with_config()
            .limit(MAX_RESPONSE_BYTES)
            .read_to_string()
        {
            Ok(text) => (parse_verdict(&text, self.threshold), true),
            Err(error) => {
                debug!(%error, endpoint = %self.endpoint, "image moderation reply unreadable; failing closed");
                (ImageVerdict::Uncertain, false)
            }
        }
    }
}

impl ImageModerator for HttpModerator {
    fn verdict_for_url(&self, url: &str) -> ImageVerdict {
        if !url_is_fetchable(url) {
            debug!(
                url,
                "image moderation: URL refused by SSRF guard; failing closed"
            );
            return ImageVerdict::Uncertain;
        }
        if let Some(verdict) = cache_get(url) {
            return verdict;
        }
        let (verdict, cacheable) = self.request_verdict(url);
        if cacheable {
            cache_put(url, verdict);
        }
        verdict
    }

    fn is_configured(&self) -> bool {
        true
    }
}

fn moderator_from(
    endpoint: Option<&str>,
    api_key: Option<&str>,
    threshold: Option<&str>,
) -> Box<dyn ImageModerator> {
    let Some(endpoint) = endpoint.and_then(trim_non_empty) else {
        return Box::new(NoopModerator);
    };
    Box::new(HttpModerator::new(
        &endpoint,
        api_key,
        parse_threshold(threshold),
    ))
}

/// Shared image moderator configured from the environment.
#[cfg(feature = "frontend-api")]
pub fn default_moderator() -> &'static dyn ImageModerator {
    static DEFAULT_MODERATOR: OnceLock<Box<dyn ImageModerator>> = OnceLock::new();
    DEFAULT_MODERATOR
        .get_or_init(HttpModerator::from_env)
        .as_ref()
}

fn trim_non_empty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn parse_threshold(raw: Option<&str>) -> f64 {
    let Some(raw) = raw else {
        return DEFAULT_THRESHOLD;
    };
    raw.trim()
        .parse::<f64>()
        .map_or(DEFAULT_THRESHOLD, sanitise_threshold)
}

const fn sanitise_threshold(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        DEFAULT_THRESHOLD
    }
}

pub(crate) fn parse_verdict(body: &str, threshold: f64) -> ImageVerdict {
    let threshold = sanitise_threshold(threshold);
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return ImageVerdict::Uncertain;
    };
    if let Some(verdict) = value.get("verdict").and_then(serde_json::Value::as_str) {
        match verdict.trim().to_ascii_lowercase().as_str() {
            "safe" => return ImageVerdict::Safe,
            "nsfw" => return ImageVerdict::Nsfw,
            "uncertain" => return ImageVerdict::Uncertain,
            _ => {}
        }
    }
    if value.get("nsfw").and_then(serde_json::Value::as_bool) == Some(true) {
        return ImageVerdict::Nsfw;
    }
    if let Some(score) = value.get("score").and_then(serde_json::Value::as_f64) {
        return if score >= threshold {
            ImageVerdict::Nsfw
        } else {
            ImageVerdict::Safe
        };
    }
    if value.get("nsfw").and_then(serde_json::Value::as_bool) == Some(false) {
        return ImageVerdict::Safe;
    }
    ImageVerdict::Uncertain
}

mod cache;
#[cfg(test)]
mod frames;
mod ssrf;

#[cfg(test)]
use cache::{VerdictCache, cache_key};
use cache::{cache_get, cache_put};
#[cfg(test)]
use frames::format_seek;
#[cfg(test)]
pub(crate) use frames::{extract_frame, frame_command, verdict_for_video_frame};
pub use ssrf::{ip_is_blocked, is_http_url, url_is_fetchable};

#[cfg(test)]
mod tests;
