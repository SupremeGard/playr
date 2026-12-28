use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ReferenceResolution {
    Http(String),
    NonHttp,
    Invalid,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ParsedHost {
    Ip(IpAddr),
    Domain(String),
}

struct UrlParts<'a> {
    scheme: &'a str,
    authority: &'a str,
    path: &'a str,
    query: Option<&'a str>,
    fragment: Option<&'a str>,
}

struct ReferenceParts<'a> {
    path: &'a str,
    query: Option<&'a str>,
    fragment: Option<&'a str>,
}

fn url_has_safe_chars(url: &str) -> bool {
    !url.chars().any(|character| {
        character.is_control()
            || character.is_whitespace()
            || character == '\\'
            || matches!(character, '"' | '<' | '>' | '^' | '`' | '{' | '|' | '}')
    })
}

fn split_host_port(host_port: &str) -> Option<(&str, bool, Option<&str>)> {
    if let Some(bracketed) = host_port.strip_prefix('[') {
        let (host, after) = bracketed.split_once(']')?;
        if host.is_empty() || host.contains('[') {
            return None;
        }
        let port = match after {
            "" => None,
            _ => Some(after.strip_prefix(':')?),
        };
        return Some((host, true, port));
    }
    if host_port.contains(['[', ']']) {
        return None;
    }
    match host_port.split_once(':') {
        Some((host, port)) if !port.contains(':') => Some((host, false, Some(port))),
        Some(_) => None,
        None => Some((host_port, false, None)),
    }
}

fn is_plain_number(component: &str) -> bool {
    !component.is_empty() && component.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_hex_number(component: &str) -> bool {
    component
        .strip_prefix("0x")
        .or_else(|| component.strip_prefix("0X"))
        .is_some_and(|digits| {
            !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}

fn looks_like_numeric_host(host: &str) -> bool {
    host.split('.')
        .all(|component| is_plain_number(component) || is_hex_number(component))
}

fn parse_canonical_ipv4(host: &str) -> Option<Ipv4Addr> {
    let mut octets = [0_u8; 4];
    let mut parts = host.split('.');
    for octet in &mut octets {
        let part = parts.next()?;
        if part.is_empty() || (part.len() > 1 && part.starts_with('0')) {
            return None;
        }
        if !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        *octet = part.parse::<u8>().ok()?;
    }
    if parts.next().is_some() {
        return None;
    }
    Some(Ipv4Addr::from(octets))
}

fn valid_domain_name(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && !host.contains("..")
        && !host.starts_with('.')
        && !host.ends_with('.')
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        })
}

fn parse_host(host: &str, bracketed: bool) -> Option<ParsedHost> {
    if bracketed {
        let address = host.parse::<Ipv6Addr>().ok()?;
        return Some(ParsedHost::Ip(IpAddr::V6(address)));
    }
    if host.is_empty() || !host.is_ascii() || host.contains([':', '[', ']']) {
        return None;
    }
    let lowered = host.to_ascii_lowercase();
    let normalized = lowered.strip_suffix('.').unwrap_or(&lowered);
    if normalized.ends_with('.') {
        return None;
    }
    if looks_like_numeric_host(normalized) {
        return parse_canonical_ipv4(normalized).map(|address| ParsedHost::Ip(IpAddr::V4(address)));
    }
    if !valid_domain_name(normalized) {
        return None;
    }
    Some(ParsedHost::Domain(normalized.to_string()))
}

const fn ipv4_is_loopback_or_unspecified(address: Ipv4Addr) -> bool {
    let octets = address.octets();
    octets[0] == 0 || octets[0] == 127
}

const fn embedded_ipv4(high: u16, low: u16) -> Ipv4Addr {
    let [a, b] = high.to_be_bytes();
    let [c, d] = low.to_be_bytes();
    Ipv4Addr::new(a, b, c, d)
}

fn ipv6_is_loopback_or_unspecified(address: Ipv6Addr) -> bool {
    if address.is_loopback() || address.is_unspecified() {
        return true;
    }
    let segments = address.segments();
    let mapped = segments[..5] == [0, 0, 0, 0, 0] && segments[5] == 0xffff;
    let compatible = segments[..6] == [0, 0, 0, 0, 0, 0];
    let translated = segments[..4] == [0, 0, 0, 0] && segments[4] == 0xffff && segments[5] == 0;
    let nat64 = segments[0] == 0x0064 && segments[1] == 0xff9b && segments[2..6] == [0, 0, 0, 0];
    let embedded = if mapped || compatible || translated || nat64 {
        Some(embedded_ipv4(segments[6], segments[7]))
    } else if segments[0] == 0x2002 {
        Some(embedded_ipv4(segments[1], segments[2]))
    } else {
        None
    };
    embedded.is_some_and(ipv4_is_loopback_or_unspecified)
}

pub(super) fn ip_is_loopback_or_unspecified(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => ipv4_is_loopback_or_unspecified(address),
        IpAddr::V6(address) => ipv6_is_loopback_or_unspecified(address),
    }
}

fn host_is_loopback(host: &ParsedHost) -> bool {
    match host {
        ParsedHost::Ip(address) => ip_is_loopback_or_unspecified(*address),
        ParsedHost::Domain(name) => name == "localhost" || name.ends_with(".localhost"),
    }
}

fn parse_authority(authority: &str) -> Option<ParsedHost> {
    if authority.is_empty() || authority.matches('@').count() > 1 {
        return None;
    }
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let (host, bracketed, port) = split_host_port(host_port)?;
    if host.is_empty() {
        return None;
    }
    if let Some(port) = port
        && (port.is_empty()
            || !port.bytes().all(|byte| byte.is_ascii_digit())
            || port.parse::<u16>().is_err())
    {
        return None;
    }
    parse_host(host, bracketed)
}

fn parse_http_url(url: &str) -> Option<UrlParts<'_>> {
    if !url_has_safe_chars(url) {
        return None;
    }
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    parse_authority(authority)?;
    let remainder = &rest[authority_end..];
    let (before_fragment, fragment) = remainder.find('#').map_or((remainder, None), |index| {
        (&remainder[..index], Some(&remainder[index + 1..]))
    });
    let (path, query) = before_fragment
        .find('?')
        .map_or((before_fragment, None), |index| {
            (
                &before_fragment[..index],
                Some(&before_fragment[index + 1..]),
            )
        });
    Some(UrlParts {
        scheme,
        authority,
        path,
        query,
        fragment,
    })
}

fn host_of(parts: &UrlParts<'_>) -> Option<ParsedHost> {
    let host_port = parts
        .authority
        .rsplit_once('@')
        .map_or(parts.authority, |(_, host)| host);
    let (host, bracketed, _) = split_host_port(host_port)?;
    parse_host(host, bracketed)
}

pub(super) fn validate_http_url(url: &str) -> bool {
    parse_http_url(url).is_some()
}

pub(super) fn is_loopback_target(url: &str) -> bool {
    let Some(parts) = parse_http_url(url) else {
        return true;
    };
    host_of(&parts).is_none_or(|host| host_is_loopback(&host))
}

pub(super) fn should_proxy(url: &str) -> bool {
    let Some(parts) = parse_http_url(url) else {
        return false;
    };
    host_of(&parts).is_some_and(|host| !host_is_loopback(&host))
}

pub(super) fn literal_ip_host(host: &str) -> Option<IpAddr> {
    let trimmed = host
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .unwrap_or(host);
    if trimmed.contains(':') {
        return trimmed.parse::<Ipv6Addr>().ok().map(IpAddr::V6);
    }
    parse_canonical_ipv4(trimmed).map(IpAddr::V4)
}

const fn default_port(scheme: &str) -> Option<u16> {
    if scheme.eq_ignore_ascii_case("http") {
        Some(80)
    } else if scheme.eq_ignore_ascii_case("https") {
        Some(443)
    } else {
        None
    }
}

fn url_origin(url: &str) -> Option<(String, ParsedHost, u16)> {
    let parts = parse_http_url(url)?;
    let host_port = parts
        .authority
        .rsplit_once('@')
        .map_or(parts.authority, |(_, host)| host);
    let (_, _, port) = split_host_port(host_port)?;
    let port = match port {
        Some(port) => port.parse::<u16>().ok()?,
        None => default_port(parts.scheme)?,
    };
    let host = host_of(&parts)?;
    Some((parts.scheme.to_ascii_lowercase(), host, port))
}

pub(super) fn same_origin(first: &str, second: &str) -> bool {
    url_origin(first)
        .zip(url_origin(second))
        .is_some_and(|(left, right)| left == right)
}

pub(super) fn redirect_target_allowed(
    from: &str,
    target: &str,
    allow_fixture_loopback: bool,
) -> bool {
    let Some(parts) = parse_http_url(target) else {
        return false;
    };
    let Some(host) = host_of(&parts) else {
        return false;
    };
    if !host_is_loopback(&host) {
        return true;
    }
    allow_fixture_loopback && same_origin(from, target)
}

fn is_safe_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment.len() <= 128
        && !segment.starts_with('.')
        && segment
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}

fn is_safe_extension(extension: &str) -> bool {
    !extension.is_empty()
        && extension.len() <= 12
        && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

pub(super) fn safe_filename(url: &str) -> String {
    let path = parse_http_url(url).map_or("", |parts| parts.path);
    let segment = path.rsplit('/').next().unwrap_or("").trim();
    if is_safe_segment(segment) {
        return segment.to_string();
    }
    if let Some((stem, extension)) = segment.rsplit_once('.')
        && !stem.is_empty()
        && is_safe_extension(extension)
    {
        return format!("media.{extension}");
    }
    "media".to_string()
}

pub(super) fn has_playlist_extension(url: &str) -> bool {
    let path = parse_http_url(url).map_or_else(
        || url.split(['?', '#']).next().unwrap_or(url),
        |parts| parts.path,
    );
    path.rsplit('/')
        .next()
        .is_some_and(|name| name.to_ascii_lowercase().ends_with(".m3u8"))
}

fn reference_scheme(reference: &str) -> Option<&str> {
    let before_separator = reference.split(['/', '?', '#']).next().unwrap_or(reference);
    let (scheme, _) = before_separator.split_once(':')?;
    let mut characters = scheme.chars();
    let first = characters.next()?;
    if !first.is_ascii_alphabetic()
        || !characters.all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.')
        })
    {
        return None;
    }
    Some(scheme)
}

fn split_reference(reference: &str) -> ReferenceParts<'_> {
    let (before_fragment, fragment) = reference.find('#').map_or((reference, None), |index| {
        (&reference[..index], Some(&reference[index + 1..]))
    });
    let (path, query) = before_fragment
        .find('?')
        .map_or((before_fragment, None), |index| {
            (
                &before_fragment[..index],
                Some(&before_fragment[index + 1..]),
            )
        });
    ReferenceParts {
        path,
        query,
        fragment,
    }
}

fn remove_last_segment(output: &mut String) {
    if let Some(index) = output.rfind('/') {
        output.truncate(index);
    } else {
        output.clear();
    }
}

fn remove_dot_segments(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut remaining = input;
    while !remaining.is_empty() {
        if let Some(rest) = remaining.strip_prefix("../") {
            remaining = rest;
        } else if let Some(rest) = remaining.strip_prefix("./") {
            remaining = rest;
        } else if remaining.starts_with("/./") {
            remaining = &remaining[2..];
        } else if remaining == "/." {
            remaining = "/";
        } else if remaining.starts_with("/../") {
            remaining = &remaining[3..];
            remove_last_segment(&mut output);
        } else if remaining == "/.." {
            remaining = "/";
            remove_last_segment(&mut output);
        } else if remaining == "." || remaining == ".." {
            remaining = "";
        } else {
            let start = usize::from(remaining.starts_with('/'));
            let end = remaining[start..]
                .find('/')
                .map_or(remaining.len(), |offset| start + offset);
            output.push_str(&remaining[..end]);
            remaining = &remaining[end..];
        }
    }
    output
}

fn rebuild_normalized(parts: &UrlParts<'_>) -> String {
    let path = remove_dot_segments(parts.path);
    let mut output = format!("{}://{}{}", parts.scheme, parts.authority, path);
    if let Some(query) = parts.query {
        output.push('?');
        output.push_str(query);
    }
    if let Some(fragment) = parts.fragment {
        output.push('#');
        output.push_str(fragment);
    }
    output
}

fn finish_http(
    scheme: &str,
    authority: &str,
    path: &str,
    query: Option<&str>,
    fragment: Option<&str>,
) -> ReferenceResolution {
    let mut output = format!("{scheme}://{authority}{path}");
    if let Some(query) = query {
        output.push('?');
        output.push_str(query);
    }
    if let Some(fragment) = fragment {
        output.push('#');
        output.push_str(fragment);
    }
    if parse_http_url(&output).is_some() {
        ReferenceResolution::Http(output)
    } else {
        ReferenceResolution::Invalid
    }
}

fn base_directory(base_path: &str) -> &str {
    base_path
        .rfind('/')
        .map_or("/", |index| &base_path[..=index])
}

pub(super) fn resolve_reference(base: &str, reference: &str) -> ReferenceResolution {
    if reference.is_empty() || !url_has_safe_chars(reference) {
        return ReferenceResolution::Invalid;
    }
    if reference.starts_with("//") {
        let Some(base_parts) = parse_http_url(base) else {
            return ReferenceResolution::Invalid;
        };
        let built = format!("{}:{}", base_parts.scheme, reference);
        return parse_http_url(&built).map_or(ReferenceResolution::Invalid, |parts| {
            ReferenceResolution::Http(rebuild_normalized(&parts))
        });
    }
    if let Some(scheme) = reference_scheme(reference) {
        if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
            return ReferenceResolution::NonHttp;
        }
        return parse_http_url(reference).map_or(ReferenceResolution::Invalid, |parts| {
            ReferenceResolution::Http(rebuild_normalized(&parts))
        });
    }
    let Some(base_parts) = parse_http_url(base) else {
        return ReferenceResolution::Invalid;
    };
    let reference_parts = split_reference(reference);
    if reference.starts_with('/') {
        let path = remove_dot_segments(reference_parts.path);
        return finish_http(
            base_parts.scheme,
            base_parts.authority,
            &path,
            reference_parts.query,
            reference_parts.fragment,
        );
    }
    let base_path = if base_parts.path.is_empty() {
        "/"
    } else {
        base_parts.path
    };
    let (path, query) = if reference_parts.path.is_empty() {
        (
            base_path.to_string(),
            if reference_parts.query.is_some() {
                reference_parts.query
            } else {
                base_parts.query
            },
        )
    } else {
        let merged = format!("{}{}", base_directory(base_path), reference_parts.path);
        (remove_dot_segments(&merged), reference_parts.query)
    };
    finish_http(
        base_parts.scheme,
        base_parts.authority,
        &path,
        query,
        reference_parts.fragment,
    )
}
