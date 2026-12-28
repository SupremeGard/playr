use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use playr::backend::search::USER_AGENT;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};

use super::http::{self, LocalRequest};
use super::playlist;
use super::shared::Shared;
use super::url;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const SEND_REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const RESPONSE_HEADER_TIMEOUT: Duration = Duration::from_secs(30);
#[cfg(not(test))]
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(10);
#[cfg(test)]
const RESOLVE_TIMEOUT: Duration = Duration::from_millis(250);
#[cfg(not(test))]
const PER_READ_TIMEOUT: Duration = Duration::from_secs(30);
#[cfg(test)]
const PER_READ_TIMEOUT: Duration = Duration::from_millis(250);
const MAX_REDIRECTS: usize = 10;
const STREAM_CHUNK_BYTES: usize = 16 * 1024;
const MAX_PLAYLIST_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlaylistBodyError {
    BudgetExceeded,
    TooLarge,
    ReadError,
}

#[derive(Debug)]
struct LoopbackGuardingResolver {
    inner: DefaultResolver,
    allow_literal_loopback: bool,
}

impl LoopbackGuardingResolver {
    fn new(allow_literal_loopback: bool) -> Self {
        Self {
            inner: DefaultResolver::default(),
            allow_literal_loopback,
        }
    }
}

fn host_is_literal_loopback(uri: &ureq::http::Uri) -> bool {
    uri.host()
        .and_then(url::literal_ip_host)
        .is_some_and(url::ip_is_loopback_or_unspecified)
}

fn guard_resolved_addrs(
    addrs: ResolvedSocketAddrs,
    allow_loopback: bool,
) -> Result<ResolvedSocketAddrs, ureq::Error> {
    if allow_loopback {
        return Ok(addrs);
    }
    if addrs
        .iter()
        .any(|addr| url::ip_is_loopback_or_unspecified(addr.ip()))
    {
        return Err(ureq::Error::HostNotFound);
    }
    Ok(addrs)
}

impl Resolver for LoopbackGuardingResolver {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: ureq::unversioned::transport::NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let addrs = self.inner.resolve(uri, config, timeout)?;
        let allow_loopback = self.allow_literal_loopback && host_is_literal_loopback(uri);
        guard_resolved_addrs(addrs, allow_loopback)
    }
}

struct GetResponseInfo {
    status: u16,
    content_type: Option<String>,
    content_length: Option<u64>,
    final_url: String,
    forwarded: Vec<(String, String)>,
}

struct FetchOutcome {
    response: ureq::http::Response<ureq::Body>,
    final_url: String,
}

pub(super) fn build_agent(allow_literal_loopback: bool) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_resolve(Some(RESOLVE_TIMEOUT))
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_send_request(Some(SEND_REQUEST_TIMEOUT))
        .timeout_recv_response(Some(RESPONSE_HEADER_TIMEOUT))
        .timeout_per_read(Some(PER_READ_TIMEOUT))
        .user_agent(USER_AGENT)
        .accept_encoding("identity")
        .build();
    ureq::Agent::with_parts(
        config,
        ureq::unversioned::transport::DefaultConnector::default(),
        LoopbackGuardingResolver::new(allow_literal_loopback),
    )
}

fn fetch_hop(
    shared: &Shared,
    method: &str,
    upstream_url: &str,
    range: Option<&str>,
) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
    let mut builder = if method == "HEAD" {
        shared.agent.head(upstream_url)
    } else {
        shared.agent.get(upstream_url)
    };
    builder = builder
        .header("User-Agent", USER_AGENT)
        .header("Accept-Encoding", "identity");
    if let Some(range) = range {
        builder = builder.header("Range", range);
    }
    builder.call()
}

fn fetch_following_redirects(
    shared: &Shared,
    method: &str,
    upstream_url: &str,
    range: Option<&str>,
) -> Result<FetchOutcome, ()> {
    let mut current = upstream_url.to_string();
    for hop in 0..=MAX_REDIRECTS {
        let response = fetch_hop(shared, method, &current, range).map_err(|_| ())?;
        let status = response.status().as_u16();
        if !matches!(status, 301 | 302 | 303 | 307 | 308) {
            return Ok(FetchOutcome {
                response,
                final_url: current,
            });
        }
        if hop == MAX_REDIRECTS {
            return Err(());
        }
        let location = http::redirect_location(response.headers()).ok_or(())?;
        let next = match url::resolve_reference(&current, &location) {
            url::ReferenceResolution::Http(next) => next,
            url::ReferenceResolution::NonHttp | url::ReferenceResolution::Invalid => return Err(()),
        };
        if !shared.redirect_target_allowed(&current, &next) {
            return Err(());
        }
        current = next;
    }
    Err(())
}

fn is_playlist_response(source_url: &str, final_url: &str, content_type: Option<&str>) -> bool {
    url::has_playlist_extension(source_url)
        || url::has_playlist_extension(final_url)
        || content_type.is_some_and(|value| value.to_ascii_lowercase().contains("mpegurl"))
}

pub(super) fn serve_request(
    shared: &Shared,
    stream: &mut TcpStream,
    request: &LocalRequest,
    upstream_url: &str,
) {
    let client_range = if request.method == "GET" {
        match request.range.as_deref() {
            Some(value) if !http::valid_range_header(value) => {
                let _ = http::write_simple(stream, 400, &[], b"");
                return;
            }
            Some(value) => Some(value.to_string()),
            None => None,
        }
    } else {
        None
    };
    let initial_range = client_range
        .as_deref()
        .filter(|_| !url::has_playlist_extension(upstream_url));
    let Ok(mut outcome) =
        fetch_following_redirects(shared, &request.method, upstream_url, initial_range)
    else {
        let _ = http::write_simple(stream, 502, &[], b"");
        return;
    };
    if request.method == "HEAD" {
        serve_head(stream, &outcome.response);
        return;
    }
    if client_range.is_some() && outcome.response.status().as_u16() == 206 {
        let content_type = http::upstream_content_type(outcome.response.headers());
        if is_playlist_response(upstream_url, &outcome.final_url, content_type.as_deref()) {
            let Ok(retry) = fetch_following_redirects(shared, "GET", upstream_url, None) else {
                let _ = http::write_simple(stream, 502, &[], b"");
                return;
            };
            let retry_content_type = http::upstream_content_type(retry.response.headers());
            if retry.response.status().as_u16() != 200
                || !is_playlist_response(
                    upstream_url,
                    &retry.final_url,
                    retry_content_type.as_deref(),
                )
            {
                let _ = http::write_simple(stream, 502, &[], b"");
                return;
            }
            outcome = retry;
        }
    }
    let FetchOutcome {
        response,
        final_url,
    } = outcome;
    serve_get(shared, stream, response, upstream_url, &final_url);
}

fn serve_head(stream: &mut TcpStream, response: &ureq::http::Response<ureq::Body>) {
    let status = response.status().as_u16();
    let headers = http::forwarded_headers(response.headers(), true);
    let _ = http::write_head(stream, status, &headers);
}

fn serve_get(
    shared: &Shared,
    stream: &mut TcpStream,
    mut response: ureq::http::Response<ureq::Body>,
    source_url: &str,
    final_url: &str,
) {
    let info = {
        let headers = response.headers();
        let status = response.status().as_u16();
        GetResponseInfo {
            status,
            content_type: http::upstream_content_type(headers),
            content_length: http::content_length(headers),
            final_url: final_url.to_string(),
            forwarded: http::forwarded_headers(headers, matches!(status, 200 | 206)),
        }
    };
    if !matches!(info.status, 200 | 206) {
        write_upstream_status(stream, &info);
        return;
    }
    if !budget_permits_start(shared.budget.remaining(), info.content_length) {
        let _ = http::write_simple(stream, 503, &[], b"");
        return;
    }
    if is_playlist_response(source_url, final_url, info.content_type.as_deref()) {
        serve_playlist(shared, stream, &mut response, &info);
    } else {
        stream_media(shared, stream, &mut response, &info);
    }
}

fn write_upstream_status(stream: &mut TcpStream, info: &GetResponseInfo) {
    let mut headers = info.forwarded.clone();
    if info.status != 204 {
        headers.push(("Content-Length".to_string(), "0".to_string()));
    }
    let _ = http::write_head(stream, info.status, &headers);
}

const fn budget_permits_start(remaining: u64, content_length: Option<u64>) -> bool {
    if remaining == 0 {
        return false;
    }
    match content_length {
        Some(length) => length <= remaining,
        None => true,
    }
}

fn serve_playlist(
    shared: &Shared,
    stream: &mut TcpStream,
    response: &mut ureq::http::Response<ureq::Body>,
    info: &GetResponseInfo,
) {
    let body = match read_playlist_body(response, shared, info.content_length) {
        Ok(body) => body,
        Err(PlaylistBodyError::BudgetExceeded) => {
            let _ = http::write_simple(stream, 503, &[], b"");
            return;
        }
        Err(PlaylistBodyError::TooLarge | PlaylistBodyError::ReadError) => {
            let _ = http::write_simple(stream, 502, &[], b"");
            return;
        }
    };
    let Ok(rewritten) = playlist::rewrite_playlist(&info.final_url, &body, |reference| {
        shared.register_playlist_reference(&info.final_url, reference)
    }) else {
        let _ = http::write_simple(stream, 502, &[], b"");
        return;
    };
    let content_type = info
        .content_type
        .clone()
        .unwrap_or_else(|| "application/vnd.apple.mpegurl".to_string());
    let headers = vec![
        ("Content-Type".to_string(), content_type),
        ("Content-Length".to_string(), rewritten.len().to_string()),
    ];
    if http::write_head(stream, 200, &headers).is_ok() {
        let _ = stream.write_all(&rewritten);
        let _ = stream.flush();
    }
}

fn read_playlist_body(
    response: &mut ureq::http::Response<ureq::Body>,
    shared: &Shared,
    content_length: Option<u64>,
) -> Result<Vec<u8>, PlaylistBodyError> {
    let mut reader = response.body_mut().as_reader();
    let mut body = Vec::new();
    let mut buffer = [0_u8; STREAM_CHUNK_BYTES];
    loop {
        if shared.shutdown_requested() {
            return Err(PlaylistBodyError::ReadError);
        }
        if let Some(expected) = content_length
            && u64::try_from(body.len()).is_ok_and(|length| length >= expected)
        {
            return Ok(body);
        }
        let grant = shared
            .budget
            .try_reserve(STREAM_CHUNK_BYTES as u64)
            .map_err(|_| PlaylistBodyError::BudgetExceeded)?;
        let Ok(length) = usize::try_from(grant) else {
            shared.budget.refund(grant);
            return Err(PlaylistBodyError::ReadError);
        };
        match reader.read(&mut buffer[..length]) {
            Ok(0) => {
                shared.budget.refund(grant);
                return Ok(body);
            }
            Ok(read) => {
                let Ok(charged) = u64::try_from(read) else {
                    return Err(PlaylistBodyError::ReadError);
                };
                shared.budget.refund(grant - charged);
                body.extend_from_slice(&buffer[..read]);
                if body.len() > MAX_PLAYLIST_BYTES {
                    return Err(PlaylistBodyError::TooLarge);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                shared.budget.refund(grant);
            }
            Err(_) => {
                shared.budget.refund(grant);
                return Err(PlaylistBodyError::ReadError);
            }
        }
    }
}

fn stream_media(
    shared: &Shared,
    stream: &mut TcpStream,
    response: &mut ureq::http::Response<ureq::Body>,
    info: &GetResponseInfo,
) {
    if http::write_head(stream, info.status, &info.forwarded).is_err() {
        return;
    }
    let mut reader = response.body_mut().as_reader();
    let mut buffer = [0_u8; STREAM_CHUNK_BYTES];
    loop {
        if shared.shutdown_requested() {
            break;
        }
        let Ok(grant) = shared.budget.try_reserve(STREAM_CHUNK_BYTES as u64) else {
            break;
        };
        let Ok(length) = usize::try_from(grant) else {
            shared.budget.refund(grant);
            break;
        };
        match reader.read(&mut buffer[..length]) {
            Ok(0) => {
                shared.budget.refund(grant);
                break;
            }
            Ok(read) => {
                let Ok(charged) = u64::try_from(read) else {
                    break;
                };
                shared.budget.refund(grant - charged);
                if shared.shutdown_requested() {
                    break;
                }
                if stream.write_all(&buffer[..read]).is_err() {
                    break;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                shared.budget.refund(grant);
            }
            Err(_) => {
                shared.budget.refund(grant);
                break;
            }
        }
    }
    let _ = stream.flush();
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

    use super::*;

    fn addrs(raw: &[&str]) -> ResolvedSocketAddrs {
        let mut out = ResolvedSocketAddrs::from_fn(|_| {
            "0.0.0.0:0"
                .parse::<SocketAddr>()
                .expect("placeholder socket addr")
        });
        for entry in raw {
            let address = if entry.contains(':') {
                format!("[{entry}]:443")
            } else {
                format!("{entry}:443")
            };
            out.push(address.parse::<SocketAddr>().expect("test socket addr"));
        }
        out
    }

    #[test]
    fn resolver_filter_rejects_loopback_unspecified_and_mapped_answers() {
        for blocked in [
            "127.0.0.1",
            "127.0.0.2",
            "127.255.255.254",
            "0.0.0.0",
            "0.1.2.3",
            "::1",
            "::",
            "::ffff:127.0.0.1",
            "::ffff:0.0.0.0",
            "::127.0.0.1",
            "::ffff:7f00:1",
            "::7f00:1",
            "::ffff:0:7f00:1",
            "64:ff9b::7f00:1",
            "2002:7f00:1::1",
        ] {
            assert!(
                guard_resolved_addrs(addrs(&[blocked]), false).is_err(),
                "blocked resolver answer accepted: {blocked}"
            );
        }
        assert!(
            guard_resolved_addrs(addrs(&["8.8.8.8", "127.0.0.1"]), false).is_err(),
            "any blocked answer rejects the resolution"
        );
        for allowed in [
            "8.8.8.8",
            "10.0.0.5",
            "192.168.1.10",
            "172.16.0.1",
            "2606:4700:4700::1111",
            "::ffff:192.168.1.5",
        ] {
            assert!(
                guard_resolved_addrs(addrs(&[allowed]), false).is_ok(),
                "allowed resolver answer rejected: {allowed}"
            );
        }
        assert!(
            guard_resolved_addrs(addrs(&["127.0.0.1"]), true).is_ok(),
            "fixture mode allows literal loopback lookup results"
        );
    }

    #[test]
    fn loopback_ip_classifier_covers_ipv4_ipv6_and_embedded_forms() {
        for blocked in [
            "127.0.0.1",
            "127.1.2.3",
            "0.0.0.0",
            "0.255.255.255",
            "::1",
            "::",
            "::ffff:127.0.0.1",
            "::ffff:0.0.0.0",
            "::127.0.0.1",
            "::ffff:0:7f00:1",
            "64:ff9b::7f00:1",
            "2002:7f00:1::1",
        ] {
            let ip: IpAddr = blocked.parse().expect("test IP");
            assert!(
                url::ip_is_loopback_or_unspecified(ip),
                "must classify {blocked} as loopback or unspecified"
            );
        }
        for allowed in [
            "8.8.8.8",
            "10.1.2.3",
            "192.168.0.1",
            "::ffff:192.168.0.1",
            "2001:db8::1",
        ] {
            let ip: IpAddr = allowed.parse().expect("test IP");
            assert!(
                !url::ip_is_loopback_or_unspecified(ip),
                "must allow LAN/public {allowed}"
            );
        }
        assert!(url::ip_is_loopback_or_unspecified(IpAddr::V4(
            Ipv4Addr::LOCALHOST
        )));
        assert!(url::ip_is_loopback_or_unspecified(IpAddr::V6(
            Ipv6Addr::LOCALHOST
        )));
    }
}
