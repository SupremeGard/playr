#[cfg(any(feature = "embedded-torrent", test))]
use super::discovery::DiscoveryMode;
#[cfg(any(feature = "embedded-torrent", test))]
use std::collections::HashSet;
#[cfg(any(feature = "embedded-torrent", test))]
use std::net::{Ipv4Addr, Ipv6Addr};

pub(crate) const FALLBACK_TRACKERS: &[&str] = &[
    "udp://tracker.opentrackr.org:1337/announce",
    "udp://tracker.torrent.eu.org:451/announce",
    "udp://tracker.dler.org:6969/announce",
    "udp://open.stealth.si:80/announce",
    "udp://open.demonii.com:1337/announce",
    "udp://open.dstud.io:6969/announce",
    "udp://tracker.srv00.com:6969/announce",
    "https://tracker.moeblog.cn:443/announce",
    "https://tracker.zhuqiy.com:443/announce",
    "https://tracker.pmman.tech:443/announce",
];

#[cfg(any(feature = "embedded-torrent", test))]
const MAX_TRACKER_URL_CHARS: usize = 512;

#[must_use]
pub(crate) const fn fallback_trackers() -> &'static [&'static str] {
    FALLBACK_TRACKERS
}

#[cfg(any(feature = "embedded-torrent", test))]
#[must_use]
pub(crate) fn normalize_tracker_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_TRACKER_URL_CHARS
        || trimmed
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return None;
    }
    let (scheme, rest) = trimmed.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https" | "udp") {
        return None;
    }
    if rest.is_empty() || rest.starts_with('/') || rest.contains('@') || rest.contains('#') {
        return None;
    }
    let (authority, path) = rest.split_once('/')?;
    let path = format!("/{path}");
    let (host, port) = split_authority(authority)?;
    if scheme == "udp" && port.is_none() {
        return None;
    }
    let host = canonical_host(host)?;
    let port_part = port.map_or_else(String::new, |port| format!(":{port}"));
    Some(format!("{scheme}://{host}{port_part}{path}"))
}

#[cfg(any(feature = "embedded-torrent", test))]
fn split_authority(authority: &str) -> Option<(&str, Option<u16>)> {
    if authority.is_empty() {
        return None;
    }
    if let Some(rest) = authority.strip_prefix('[') {
        let (host, tail) = rest.split_once(']')?;
        if host.is_empty() {
            return None;
        }
        let port = if tail.is_empty() {
            None
        } else {
            let raw = tail.strip_prefix(':')?;
            Some(parse_port(raw)?)
        };
        return Some((host, port));
    }
    let mut parts = authority.rsplitn(2, ':');
    let tail = parts.next()?;
    match parts.next() {
        Some(host) => {
            if host.is_empty() {
                return None;
            }
            Some((host, Some(parse_port(tail)?)))
        }
        None => Some((tail, None)),
    }
}

#[cfg(any(feature = "embedded-torrent", test))]
fn parse_port(raw: &str) -> Option<u16> {
    if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let port: u16 = raw.parse().ok()?;
    (port != 0).then_some(port)
}

#[cfg(any(feature = "embedded-torrent", test))]
fn canonical_host(host: &str) -> Option<String> {
    if host.is_empty() || host.len() > 253 {
        return None;
    }
    if host.contains(':') {
        let ipv6: Ipv6Addr = host.parse().ok()?;
        return Some(format!("[{ipv6}]"));
    }
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty()
        || !host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.'))
        || host.starts_with('.')
        || host.contains("..")
        || host
            .split('.')
            .any(|label| label.is_empty() || label.starts_with('-') || label.ends_with('-'))
    {
        return None;
    }
    Some(host)
}

#[cfg(any(feature = "embedded-torrent", test))]
#[must_use]
pub(crate) fn dedupe_trackers<I, S>(trackers: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in trackers {
        let Some(normalized) = normalize_tracker_url(raw.as_ref()) else {
            continue;
        };
        if seen.insert(normalized.clone()) {
            out.push(normalized);
        }
    }
    out
}

#[cfg(any(feature = "embedded-torrent", test))]
fn decode_query_value(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        match byte {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' => {
                if let (Some(high), Some(low)) = (
                    bytes.get(index + 1).copied().and_then(hex_digit),
                    bytes.get(index + 2).copied().and_then(hex_digit),
                ) {
                    out.push((high << 4) | low);
                    index += 3;
                } else {
                    out.push(byte);
                    index += 1;
                }
            }
            _ => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(any(feature = "embedded-torrent", test))]
const fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(any(feature = "embedded-torrent", test))]
#[must_use]
pub(crate) fn magnet_trackers(magnet: &str) -> Vec<String> {
    let trimmed = magnet.trim();
    let Some((scheme, rest)) = trimmed.split_once(':') else {
        return Vec::new();
    };
    if !scheme.eq_ignore_ascii_case("magnet") {
        return Vec::new();
    }
    let Some((_, query)) = rest.split_once('?') else {
        return Vec::new();
    };
    let query = query.split('#').next().unwrap_or(query);
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .filter_map(|pair| {
            let (raw_key, raw_value) = pair.split_once('=').unwrap_or((pair, ""));
            decode_query_value(raw_key)
                .eq_ignore_ascii_case("tr")
                .then(|| decode_query_value(raw_value))
        })
        .filter(|tracker| !tracker.is_empty())
        .collect()
}

#[cfg(any(feature = "embedded-torrent", test))]
#[must_use]
pub(crate) fn filter_magnet_trackers(magnet: &str, mut keep: impl FnMut(&str) -> bool) -> String {
    let trimmed = magnet.trim();
    let Some((scheme, rest)) = trimmed.split_once(':') else {
        return trimmed.to_string();
    };
    if !scheme.eq_ignore_ascii_case("magnet") {
        return trimmed.to_string();
    }
    let Some((_, query)) = rest.split_once('?') else {
        return trimmed.to_string();
    };
    let (query, fragment) = query
        .split_once('#')
        .map_or((query, None), |(q, f)| (q, Some(f)));
    let mut changed = false;
    let mut kept = Vec::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (raw_key, raw_value) = pair.split_once('=').unwrap_or((pair, ""));
        if decode_query_value(raw_key).eq_ignore_ascii_case("tr") {
            let decoded = decode_query_value(raw_value);
            if !keep(&decoded) {
                changed = true;
                continue;
            }
        }
        kept.push(pair.to_string());
    }
    if !changed {
        return trimmed.to_string();
    }
    let mut rebuilt = format!("{scheme}:?{}", kept.join("&"));
    if let Some(fragment) = fragment {
        rebuilt.push('#');
        rebuilt.push_str(fragment);
    }
    rebuilt
}

#[cfg(any(feature = "embedded-torrent", test))]
#[must_use]
pub(crate) fn is_loopback_tracker(raw: &str) -> bool {
    let Some(normalized) = normalize_tracker_url(raw) else {
        return false;
    };
    let Some(authority) = normalized.split_once("://").map(|(_, rest)| rest) else {
        return false;
    };
    let authority = authority.split('/').next().unwrap_or_default();
    if let Some(rest) = authority.strip_prefix('[') {
        let Some((host, _)) = rest.split_once(']') else {
            return false;
        };
        return host
            .parse::<Ipv6Addr>()
            .is_ok_and(|addr| addr.is_loopback());
    }
    let host = authority
        .rsplit_once(':')
        .filter(|(_, port)| port.bytes().all(|byte| byte.is_ascii_digit()))
        .map_or(authority, |(host, _)| host);
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<Ipv4Addr>()
            .is_ok_and(|addr| addr.is_loopback())
}

#[cfg(any(feature = "embedded-torrent", test))]
#[must_use]
pub(crate) fn effective_trackers(mode: DiscoveryMode, magnet: &str) -> Vec<String> {
    let magnet_trackers = magnet_trackers(magnet);
    match mode {
        DiscoveryMode::Public => dedupe_trackers(
            magnet_trackers
                .iter()
                .map(String::as_str)
                .chain(fallback_trackers().iter().copied()),
        ),
        DiscoveryMode::Local => dedupe_trackers(
            magnet_trackers
                .iter()
                .filter(|tracker| is_loopback_tracker(tracker)),
        ),
    }
}

#[cfg(any(feature = "embedded-torrent", test))]
fn encode_query_value(value: &str) -> String {
    use std::fmt::Write as _;

    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(byte));
            }
            _ => {
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

#[cfg(any(feature = "embedded-torrent", test))]
fn append_public_fallback_trackers(magnet: &str) -> String {
    let trimmed = magnet.trim();
    let Some((base, query)) = trimmed.split_once('?') else {
        return trimmed.to_string();
    };
    let (query, fragment) = query
        .split_once('#')
        .map_or((query, None), |(query, fragment)| (query, Some(fragment)));
    let existing: HashSet<String> = magnet_trackers(trimmed)
        .iter()
        .filter_map(|tracker| normalize_tracker_url(tracker))
        .collect();
    let missing: Vec<String> = fallback_trackers()
        .iter()
        .copied()
        .filter_map(normalize_tracker_url)
        .filter(|tracker| !existing.contains(tracker))
        .collect();
    if missing.is_empty() {
        return trimmed.to_string();
    }
    let mut out = format!("{base}?{}", query.trim_end_matches('&'));
    for tracker in missing {
        if !out.ends_with('?') && !out.ends_with('&') {
            out.push('&');
        }
        out.push_str("tr=");
        out.push_str(&encode_query_value(&tracker));
    }
    if let Some(fragment) = fragment {
        out.push('#');
        out.push_str(fragment);
    }
    out
}

#[cfg(any(feature = "embedded-torrent", test))]
#[must_use]
pub(crate) fn probe_magnet(mode: DiscoveryMode, magnet: &str) -> String {
    match mode {
        DiscoveryMode::Public => append_public_fallback_trackers(magnet),
        DiscoveryMode::Local => filter_magnet_trackers(magnet, is_loopback_tracker),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::torrent::discovery::DiscoveryMode;

    #[test]
    fn fallback_trackers_are_valid_and_unique() {
        let sanitized = dedupe_trackers(FALLBACK_TRACKERS.iter().copied());
        assert_eq!(sanitized.len(), FALLBACK_TRACKERS.len());
        assert!(FALLBACK_TRACKERS.len() >= 8);
        for tracker in FALLBACK_TRACKERS {
            assert_eq!(
                normalize_tracker_url(tracker).as_deref(),
                Some(*tracker),
                "fallback tracker {tracker}"
            );
        }
    }

    #[test]
    fn tracker_url_validation_rejects_invalid_schemes_hosts_and_ports() {
        let valid = [
            "udp://tracker.opentrackr.org:1337/announce",
            "http://tracker.example.com:8080/announce",
            "https://tracker.example.com/announce",
            "udp://127.0.0.1:6969/announce",
            "http://[::1]:9000/announce",
        ];
        for tracker in valid {
            assert!(
                normalize_tracker_url(tracker).is_some(),
                "valid tracker rejected: {tracker}"
            );
        }
        let invalid = [
            "",
            "   ",
            "wss://tracker.example.com/announce",
            "file:///tmp/tracker",
            "tracker.example.com/announce",
            "udp://tracker.example.com/announce",
            "udp://:1337/announce",
            "udp://tracker.example.com:0/announce",
            "udp://tracker.example.com:99999/announce",
            "http://user:pass@tracker.example.com/announce",
            "http://tracker.example.com",
            "http://tracker example.com/announce",
            "http://tracker.example.com/announce#fragment",
            "http://[::1/announce",
        ];
        for tracker in invalid {
            assert_eq!(
                normalize_tracker_url(tracker),
                None,
                "invalid tracker accepted: {tracker:?}"
            );
        }
    }

    #[test]
    fn tracker_urls_normalize_case_and_dedupe_keeping_first_order() {
        let trackers = [
            "UDP://Tracker.Example.COM:1337/announce",
            "udp://tracker.example.com:1337/announce",
            "not a url",
            "https://Tracker.Example.com:443/announce",
            "http://tracker.example.com:80/announce",
            "udp://[::1]:6969/announce",
            "udp://[0:0:0:0:0:0:0:1]:6969/announce",
        ];
        assert_eq!(
            dedupe_trackers(trackers),
            vec![
                "udp://tracker.example.com:1337/announce",
                "https://tracker.example.com:443/announce",
                "http://tracker.example.com:80/announce",
                "udp://[::1]:6969/announce",
            ]
        );
    }

    #[test]
    fn loopback_tracker_detection_covers_localhost_and_loopback_addresses() {
        for tracker in [
            "http://localhost:8080/announce",
            "udp://127.0.0.1:6969/announce",
            "udp://127.5.6.7:6969/announce",
            "http://[::1]:9000/announce",
        ] {
            assert!(is_loopback_tracker(tracker), "{tracker}");
        }
        for tracker in [
            "udp://tracker.example.com:1337/announce",
            "http://localhost.example.com/announce",
            "udp://128.0.0.1:6969/announce",
            "bad",
        ] {
            assert!(!is_loopback_tracker(tracker), "{tracker}");
        }
    }

    #[test]
    fn magnet_trackers_and_local_filter_preserve_other_parameters() {
        let magnet = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Movie&tr=udp%3A%2F%2Ftracker.example.com%3A1337%2Fannounce&tr=http%3A%2F%2F127.0.0.1%3A8080%2Fannounce&so=0&so=1";
        assert_eq!(
            magnet_trackers(magnet),
            vec![
                "udp://tracker.example.com:1337/announce",
                "http://127.0.0.1:8080/announce",
            ]
        );
        let local = probe_magnet(DiscoveryMode::Local, magnet);
        assert_eq!(
            local,
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Movie&tr=http%3A%2F%2F127.0.0.1%3A8080%2Fannounce&so=0&so=1"
        );
        let public = probe_magnet(DiscoveryMode::Public, magnet);
        let public_trackers = magnet_trackers(&public);
        assert!(
            public_trackers
                .iter()
                .any(|tracker| tracker == "udp://tracker.example.com:1337/announce"),
            "{public_trackers:?}"
        );
        for fallback in fallback_trackers() {
            assert!(
                public_trackers.iter().any(|tracker| tracker == fallback),
                "public probe must include fallback {fallback}: {public_trackers:?}"
            );
        }
        let no_trackers = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Movie";
        assert_eq!(probe_magnet(DiscoveryMode::Local, no_trackers), no_trackers);
        let public_no_trackers = probe_magnet(DiscoveryMode::Public, no_trackers);
        let added = magnet_trackers(&public_no_trackers);
        assert_eq!(added.len(), fallback_trackers().len());
        assert!(
            fallback_trackers()
                .iter()
                .all(|fallback| added.iter().any(|tracker| tracker == fallback)),
            "{added:?}"
        );
        assert!(
            public_no_trackers.contains("%3A%2F%2F"),
            "fallback tr params must be percent-encoded: {public_no_trackers}"
        );
    }

    #[test]
    fn percent_encoded_tracker_keys_and_values_cannot_bypass_local_filtering() {
        let magnet = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Movie&t%72=udp%3A%2F%2Ftracker.example.com%3A1337%2Fannounce&%74%72=http%3A%2F%2F127.0.0.1%3A8080%2Fannounce&%74%72=udp%3A%2F%2Ftracker.example.com%3A1337%2Fannounce&tr=udp%3A%2F%2Ftracker.opentrackr.org%3A1337%2Fannounce&tr=bad%ZZ&tr&so=0";
        assert_eq!(
            magnet_trackers(magnet),
            vec![
                "udp://tracker.example.com:1337/announce",
                "http://127.0.0.1:8080/announce",
                "udp://tracker.example.com:1337/announce",
                "udp://tracker.opentrackr.org:1337/announce",
                "bad%ZZ",
            ]
        );
        let local = probe_magnet(DiscoveryMode::Local, magnet);
        assert_eq!(
            magnet_trackers(&local),
            vec!["http://127.0.0.1:8080/announce"]
        );
        assert_eq!(
            effective_trackers(DiscoveryMode::Local, magnet),
            vec!["http://127.0.0.1:8080/announce"]
        );
        assert_eq!(
            effective_trackers(
                DiscoveryMode::Local,
                "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&t%72=udp%3A%2F%2Ftracker.example.com%3A1337%2Fannounce"
            ),
            Vec::<String>::new()
        );
        let public = probe_magnet(DiscoveryMode::Public, magnet);
        let public_trackers = magnet_trackers(&public);
        assert!(
            public_trackers
                .iter()
                .any(|tracker| tracker == "udp://tracker.example.com:1337/announce")
        );
        assert!(
            fallback_trackers()
                .iter()
                .all(|fallback| public_trackers.iter().any(|tracker| tracker == fallback))
        );
    }

    #[test]
    fn effective_trackers_combine_fallback_and_magnet_trackers_by_mode() {
        let magnet = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&tr=udp%3A%2F%2Ftracker.example.com%3A1337%2Fannounce&tr=http%3A%2F%2F127.0.0.1%3A8080%2Fannounce";
        let public = effective_trackers(DiscoveryMode::Public, magnet);
        assert_eq!(
            public.first().map(String::as_str),
            Some("udp://tracker.example.com:1337/announce")
        );
        assert!(
            public
                .iter()
                .any(|tracker| tracker == "http://127.0.0.1:8080/announce")
        );
        assert!(
            public
                .iter()
                .any(|tracker| tracker == "udp://tracker.opentrackr.org:1337/announce")
        );
        assert_eq!(
            public.iter().collect::<HashSet<_>>().len(),
            public.len(),
            "public trackers dedupe"
        );
        assert_eq!(
            effective_trackers(DiscoveryMode::Local, magnet),
            vec!["http://127.0.0.1:8080/announce"]
        );
        assert!(
            effective_trackers(
                DiscoveryMode::Local,
                "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&tr=udp%3A%2F%2Ftracker.example.com%3A1337%2Fannounce"
            )
            .is_empty(),
            "local mode strips public trackers"
        );
    }
}
