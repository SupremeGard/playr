use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

const BLOCKED_HOST_SUFFIXES: &[&str] = &[
    ".localhost",
    ".local",
    ".internal",
    ".localdomain",
    ".lan",
    ".home",
    ".arpa",
    ".test",
    ".invalid",
    ".example",
];

/// Whether `url` uses an HTTP or HTTPS scheme.
#[must_use]
pub fn is_http_url(url: &str) -> bool {
    let Some((scheme, _)) = url.trim().split_once("://") else {
        return false;
    };
    scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
}

/// Whether `url` is an HTTP(S) URL whose host is public and safe to fetch.
#[must_use]
pub fn url_is_fetchable(url: &str) -> bool {
    let url = url.trim();
    if url.is_empty() || !is_http_url(url) {
        return false;
    }
    if url
        .chars()
        .any(|ch| ch.is_control() || ch.is_whitespace() || ch == '\\')
    {
        return false;
    }
    let Some((_, rest)) = url.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let hostport = authority.rsplit('@').next().unwrap_or("");
    hostport_is_fetchable(hostport)
}

fn hostport_is_fetchable(hostport: &str) -> bool {
    if hostport.is_empty() {
        return false;
    }
    if let Some(after_open) = hostport.strip_prefix('[') {
        return bracketed_ipv6_is_fetchable(after_open);
    }
    if hostport.contains(['[', ']']) {
        return false;
    }
    let (host, port) = match hostport.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (hostport, None),
    };
    if host.is_empty() || port.is_some_and(|port| !is_valid_port(port)) {
        return false;
    }
    hostname_is_fetchable(host)
}

fn bracketed_ipv6_is_fetchable(after_open: &str) -> bool {
    let Some((inside, tail)) = after_open.split_once(']') else {
        return false;
    };
    if inside.is_empty() || inside.contains('%') {
        return false;
    }
    if !tail.is_empty() {
        let Some(port) = tail.strip_prefix(':') else {
            return false;
        };
        if !is_valid_port(port) {
            return false;
        }
    }
    inside
        .parse::<Ipv6Addr>()
        .is_ok_and(|ip| !is_blocked_ipv6(ip))
}

fn is_valid_port(port: &str) -> bool {
    !port.is_empty()
        && port.bytes().all(|byte| byte.is_ascii_digit())
        && port.parse::<u16>().is_ok_and(|value| value > 0)
}

fn hostname_is_fetchable(host: &str) -> bool {
    if host.is_empty() || host.contains('%') {
        return false;
    }
    let host = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
    if host.is_empty() || host.starts_with('.') || host.contains("..") || host.len() > 253 {
        return false;
    }
    let mut label_count = 0usize;
    for label in host.split('.') {
        if label.is_empty()
            || label.len() > 63
            || !label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            || label.starts_with('-')
            || label.ends_with('-')
        {
            return false;
        }
        label_count += 1;
    }
    if label_count < 2
        || host == "localhost"
        || BLOCKED_HOST_SUFFIXES
            .iter()
            .any(|suffix| host.ends_with(suffix))
    {
        return false;
    }
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return !is_blocked_ipv4(ip);
    }
    let digit_dot = host
        .bytes()
        .all(|byte| byte.is_ascii_digit() || byte == b'.');
    let hex_label = host.split('.').any(|label| label.starts_with("0x"));
    !(digit_dot || hex_label)
}

/// Whether `ip` belongs to a blocked private, reserved, or non-public range.
///
/// IPv4 blocks loopback, unspecified, private-use, shared/CGNAT, link-local,
/// IETF protocol, documentation, benchmarking, 6to4 relay anycast, multicast,
/// and reserved/broadcast ranges. IPv6 blocks loopback, unspecified,
/// unique-local, link-local, site-local, multicast, discard-only,
/// benchmarking, ORCHID, Teredo, documentation, NAT64 local-use, and the
/// reserved `::/16` low prefix including IPv4-compatible and IPv4-translated
/// forms. IPv4-mapped, well-known NAT64, and 6to4 transition forms are allowed
/// only when their embedded IPv4 address is public.
#[must_use]
pub fn ip_is_blocked(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_blocked_ipv4(v4),
        IpAddr::V6(v6) => is_blocked_ipv6(v6),
    }
}

fn is_blocked_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    a == 0
        || a == 10
        || a == 127
        || (a == 100 && (64..=127).contains(&b))
        || (a == 169 && b == 254)
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 192 && b == 0 && c == 2)
        || (a == 192 && b == 88 && c == 99)
        || (a == 192 && b == 168)
        || (a == 198 && (18..=19).contains(&b))
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113)
        || (224..=239).contains(&a)
        || a >= 240
}

fn is_blocked_ipv6(ip: Ipv6Addr) -> bool {
    if ip.is_loopback() || ip.is_unspecified() {
        return true;
    }
    let segments = ip.segments();
    let first = segments[0];
    let second = segments[1];
    if first & 0xfe00 == 0xfc00
        || first & 0xffc0 == 0xfe80
        || first & 0xffc0 == 0xfec0
        || first & 0xff00 == 0xff00
    {
        return true;
    }
    if first == 0x0100 && segments[1..4] == [0, 0, 0] {
        return true;
    }
    if first == 0x2001
        && (second == 0
            || (second == 0x0002 && segments[2] == 0)
            || second == 0x0db8
            || second >> 4 == 1
            || second >> 4 == 2)
    {
        return true;
    }
    if first == 0x3fff && second < 0x1000 {
        return true;
    }
    let mapped = segments[..5] == [0, 0, 0, 0, 0] && segments[5] == 0xffff;
    if mapped {
        return is_blocked_ipv4(embedded_ipv4(segments[6], segments[7]));
    }
    if first == 0 {
        return true;
    }
    if first == 0x0064 && second == 0xff9b {
        if segments[2] == 0x0001 {
            return true;
        }
        if segments[2..6] == [0, 0, 0, 0] {
            return is_blocked_ipv4(embedded_ipv4(segments[6], segments[7]));
        }
    }
    if first == 0x2002 {
        return is_blocked_ipv4(embedded_ipv4(second, segments[2]));
    }
    false
}

const fn embedded_ipv4(high: u16, low: u16) -> Ipv4Addr {
    let [a, b] = high.to_be_bytes();
    let [c, d] = low.to_be_bytes();
    Ipv4Addr::new(a, b, c, d)
}
