#[cfg(feature = "vistora-tests")]
use std::time::Duration;

use tracing::debug;

use super::{ARTWORK_USER_AGENT, MAX_ARTWORK_BYTES, MAX_REDIRECTS};
use playr::backend::moderation_provider::{
    ImageVerdict, default_moderator, ip_is_blocked, is_http_url, url_is_fetchable,
};

#[derive(Debug, Default)]
struct PublicResolver {
    inner: ureq::unversioned::resolver::DefaultResolver,
}

fn require_public_addrs(
    addrs: ureq::unversioned::resolver::ResolvedSocketAddrs,
) -> Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
    if addrs.iter().any(|addr| ip_is_blocked(addr.ip())) {
        return Err(ureq::Error::HostNotFound);
    }
    Ok(addrs)
}

impl ureq::unversioned::resolver::Resolver for PublicResolver {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: ureq::unversioned::transport::NextTimeout,
    ) -> Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
        let addrs = self.inner.resolve(uri, config, timeout)?;
        require_public_addrs(addrs).inspect_err(|_| {
            debug!(uri = %uri, "artwork: DNS answer contains a blocked address");
        })
    }
}

fn artwork_agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(30)))
            .build();
        ureq::Agent::with_parts(
            config,
            ureq::unversioned::transport::DefaultConnector::default(),
            PublicResolver::default(),
        )
    })
}

#[cfg(feature = "vistora-tests")]
pub(super) fn test_fetch_hook() -> bool {
    let enabled = std::env::var("PLAYR_TEST_ARTWORK_HOOK").is_ok_and(|value| !value.is_empty());
    if !enabled {
        return false;
    }
    if let Some(millis) = std::env::var("PLAYR_TEST_ARTWORK_DELAY_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
    {
        std::thread::sleep(Duration::from_millis(millis));
    }
    true
}

pub(super) fn can_fetch(url: &str) -> bool {
    url_is_fetchable(url)
}

pub(super) fn moderation_blocks(url: &str) -> bool {
    let moderator = default_moderator();
    if !moderator.is_configured() || !is_http_url(url) {
        return false;
    }
    match moderator.verdict_for_url(url) {
        ImageVerdict::Safe | ImageVerdict::NotConfigured => false,
        verdict => {
            debug!(url, ?verdict, "artwork: poster blocked by image moderation");
            true
        }
    }
}

pub(super) fn download(url: &str) -> Option<Vec<u8>> {
    let mut current = url.to_string();
    for hop in 0..=MAX_REDIRECTS {
        if !can_fetch(&current) {
            debug!(url = %current, "artwork: refusing to request URL rejected by SSRF guard");
            return None;
        }
        let mut response = match artwork_agent()
            .get(&current)
            .config()
            .max_redirects(0)
            .max_redirects_will_error(false)
            .build()
            .header("User-Agent", ARTWORK_USER_AGENT)
            .call()
        {
            Ok(response) => response,
            Err(error) => {
                debug!(%error, url = %current, "artwork: download failed");
                return None;
            }
        };
        let status = response.status();
        if status.is_redirection()
            && status.as_u16() != 304
            && let Some(location) = response.headers().get(ureq::http::header::LOCATION)
        {
            let location = match location.to_str() {
                Ok(location) => location.to_string(),
                Err(error) => {
                    debug!(%error, url = %current, "artwork: redirect Location is not valid text");
                    return None;
                }
            };
            if hop == MAX_REDIRECTS {
                debug!(url = %current, "artwork: too many redirects");
                return None;
            }
            drop(response);
            let Some(next) = resolve_redirect(&current, &location) else {
                debug!(url = %current, location, "artwork: redirect Location not resolvable");
                return None;
            };
            current = next;
            continue;
        }
        return match response
            .body_mut()
            .with_config()
            .limit(MAX_ARTWORK_BYTES)
            .read_to_vec()
        {
            Ok(bytes) => Some(bytes),
            Err(error) => {
                debug!(%error, url = %current, "artwork: reading body failed");
                None
            }
        };
    }
    None
}

pub(super) fn resolve_redirect(current: &str, location: &str) -> Option<String> {
    let location = location.trim();
    if location.is_empty() || location.starts_with('#') {
        return None;
    }
    if location.contains("://") {
        return Some(location.to_string());
    }
    let (scheme, rest) = current.trim().split_once("://")?;
    if scheme.is_empty() {
        return None;
    }
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return None;
    }
    if let Some(after_slashes) = location.strip_prefix("//") {
        if after_slashes.is_empty() {
            return None;
        }
        return Some(format!("{scheme}://{after_slashes}"));
    }
    let origin = format!("{scheme}://{authority}");
    if let Some(query) = location.strip_prefix('?') {
        let path = rest[authority_end..].split(['?', '#']).next().unwrap_or("");
        let path = if path.is_empty() { "/" } else { path };
        return Some(format!("{origin}{path}?{query}"));
    }
    let (location_path, suffix) = location
        .find(['?', '#'])
        .map_or((location, ""), |index| location.split_at(index));
    let merged = if location_path.starts_with('/') {
        location_path.to_string()
    } else {
        let current_path = rest[authority_end..].split(['?', '#']).next().unwrap_or("");
        let directory = current_path
            .rfind('/')
            .map_or("/", |index| &current_path[..=index]);
        format!("{directory}{location_path}")
    };
    Some(format!("{origin}{}{suffix}", normalize_path(&merged)))
}

fn normalize_path(path: &str) -> String {
    let mut segments: Vec<&str> = Vec::new();
    let mut trailing_slash = false;
    for segment in path.split('/') {
        match segment {
            "" | "." => trailing_slash = true,
            ".." => {
                segments.pop();
                trailing_slash = true;
            }
            segment => {
                segments.push(segment);
                trailing_slash = false;
            }
        }
    }
    let mut normalized = format!("/{}", segments.join("/"));
    if trailing_slash && !normalized.ends_with('/') {
        normalized.push('/');
    }
    normalized
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addrs(raw: &[&str]) -> ureq::unversioned::resolver::ResolvedSocketAddrs {
        let mut out = ureq::unversioned::resolver::ResolvedSocketAddrs::from_fn(|_| {
            "0.0.0.0:0".parse().expect("placeholder addr")
        });
        for addr in raw {
            let endpoint = if addr.contains(':') {
                format!("[{addr}]:443")
            } else {
                format!("{addr}:443")
            };
            out.push(endpoint.parse().expect("test addr"));
        }
        out
    }

    #[test]
    fn dns_answers_with_blocked_addresses_are_rejected() {
        for blocked in [
            "127.0.0.1",
            "100.64.0.1",
            "192.0.2.1",
            "198.18.0.1",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
            "::1",
            "ff02::1",
            "fec0::1",
            "100::1",
            "2001:2::1",
            "2001:10::1",
            "2001:20::1",
            "2001::1",
            "2001:db8::1",
            "3fff::1",
            "64:ff9b:1::1",
            "64:ff9b::7f00:1",
            "2002:7f00:1::1",
            "::ffff:127.0.0.1",
            "::ffff:0:7f00:1",
            "::8.8.8.8",
        ] {
            assert!(
                require_public_addrs(addrs(&[blocked])).is_err(),
                "blocked DNS answer accepted: {blocked}"
            );
        }
        assert!(require_public_addrs(addrs(&["8.8.8.8", "10.0.0.1"])).is_err());
        assert!(require_public_addrs(addrs(&["8.8.8.8"])).is_ok());
        assert!(require_public_addrs(addrs(&["2606:4700:4700::1111"])).is_ok());
        assert!(require_public_addrs(addrs(&["8.8.8.8", "2606:4700:4700::1111"])).is_ok());
    }
}
