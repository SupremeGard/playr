use std::collections::BTreeMap;
use std::net::{Ipv4Addr, Ipv6Addr};

#[cfg(target_os = "windows")]
use super::super::VpnGateStatus;
#[cfg(target_os = "windows")]
use super::routes::evaluate_routes;
use super::routes::{Route, parse_decimal_u32};

pub(super) const WINDOWS_QUERY_MAX_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct WindowsSnapshot {
    pub(super) up_interfaces: Vec<String>,
    pub(super) ipv4_routes: Vec<Route<4>>,
    pub(super) ipv6_routes: Vec<Route<16>>,
}

struct AdapterMeta {
    name: String,
    interface_metric: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RouteFamily {
    V4,
    V6,
}

struct RawRoute {
    family: RouteFamily,
    destination_prefix: String,
    if_index: u32,
    route_metric: u32,
}

pub(super) fn parse_windows_query(output: &[u8]) -> Result<WindowsSnapshot, String> {
    if output.len() > WINDOWS_QUERY_MAX_BYTES {
        return Err(format!(
            "output truncated at {WINDOWS_QUERY_MAX_BYTES} bytes"
        ));
    }
    let text = std::str::from_utf8(output)
        .map_err(|error| format!("output is not valid UTF-8: {error}"))?;
    parse_windows_snapshot(text)
}

fn parse_windows_snapshot(text: &str) -> Result<WindowsSnapshot, String> {
    let mut adapters = BTreeMap::new();
    let mut up_interfaces = Vec::new();
    let mut raw_routes = Vec::new();
    let mut saw_line = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        saw_line = true;
        if let Some(rest) = line.strip_prefix("ADAPTER|") {
            parse_adapter_line(rest, &mut adapters, &mut up_interfaces)?;
        } else if let Some(rest) = line.strip_prefix("ROUTE|") {
            parse_route_line(rest, &mut raw_routes)?;
        } else {
            return Err(format!("unexpected adapter/route line: {line:?}"));
        }
    }
    if !saw_line {
        return Err("empty adapter/route query output".to_string());
    }
    let (ipv4_routes, ipv6_routes) = resolve_routes(&adapters, &raw_routes)?;
    Ok(WindowsSnapshot {
        up_interfaces,
        ipv4_routes,
        ipv6_routes,
    })
}

fn parse_adapter_line(
    rest: &str,
    adapters: &mut BTreeMap<u32, AdapterMeta>,
    up_interfaces: &mut Vec<String>,
) -> Result<(), String> {
    let parts: Vec<&str> = rest.split('|').collect();
    if parts.len() != 4 {
        return Err(format!(
            "malformed adapter line: expected 4 fields, got {}",
            parts.len()
        ));
    }
    let name = parts[0].trim();
    if name.is_empty() {
        return Err("adapter line has an empty name".to_string());
    }
    let status = parts[1].trim();
    if status.is_empty() {
        return Err(format!("adapter {name} has an empty status"));
    }
    let if_index = parse_decimal_u32(parts[2].trim())
        .map_err(|error| format!("adapter {name} ifIndex: {error}"))?;
    let interface_metric = parse_decimal_u32(parts[3].trim())
        .map_err(|error| format!("adapter {name} InterfaceMetric: {error}"))?;
    if adapters.contains_key(&if_index) {
        return Err(format!("duplicate adapter ifIndex {if_index}"));
    }
    let up = status.eq_ignore_ascii_case("up");
    if up && !up_interfaces.iter().any(|seen| seen == name) {
        up_interfaces.push(name.to_string());
    }
    adapters.insert(
        if_index,
        AdapterMeta {
            name: name.to_string(),
            interface_metric,
        },
    );
    Ok(())
}

fn parse_route_line(rest: &str, raw_routes: &mut Vec<RawRoute>) -> Result<(), String> {
    let parts: Vec<&str> = rest.split('|').collect();
    if parts.len() != 4 {
        return Err(format!(
            "malformed route line: expected 4 fields, got {}",
            parts.len()
        ));
    }
    let family = match parts[0].trim() {
        "4" => RouteFamily::V4,
        "6" => RouteFamily::V6,
        other => return Err(format!("unknown route address family {other:?}")),
    };
    let destination_prefix = parts[1].trim();
    if destination_prefix.is_empty() {
        return Err("route line has an empty destination prefix".to_string());
    }
    let if_index = parse_decimal_u32(parts[2].trim())
        .map_err(|error| format!("route {destination_prefix} ifIndex: {error}"))?;
    let route_metric = parse_decimal_u32(parts[3].trim())
        .map_err(|error| format!("route {destination_prefix} RouteMetric: {error}"))?;
    raw_routes.push(RawRoute {
        family,
        destination_prefix: destination_prefix.to_string(),
        if_index,
        route_metric,
    });
    Ok(())
}

fn resolve_routes(
    adapters: &BTreeMap<u32, AdapterMeta>,
    raw_routes: &[RawRoute],
) -> Result<(Vec<Route<4>>, Vec<Route<16>>), String> {
    let mut ipv4_routes = Vec::new();
    let mut ipv6_routes = Vec::new();
    for raw in raw_routes {
        let Some(adapter) = adapters.get(&raw.if_index) else {
            return Err(format!(
                "route {} references unmapped ifIndex {}",
                raw.destination_prefix, raw.if_index
            ));
        };
        let metric = adapter
            .interface_metric
            .checked_add(raw.route_metric)
            .ok_or_else(|| {
                format!(
                    "route {} effective metric overflow on {}",
                    raw.destination_prefix, adapter.name
                )
            })?;
        match raw.family {
            RouteFamily::V4 => {
                let (destination, prefix_len) = parse_ipv4_prefix(&raw.destination_prefix)?;
                ipv4_routes.push(Route {
                    destination,
                    prefix_len,
                    metric,
                    iface: adapter.name.clone(),
                });
            }
            RouteFamily::V6 => {
                let (destination, prefix_len) = parse_ipv6_prefix(&raw.destination_prefix)?;
                ipv6_routes.push(Route {
                    destination,
                    prefix_len,
                    metric,
                    iface: adapter.name.clone(),
                });
            }
        }
    }
    Ok((ipv4_routes, ipv6_routes))
}

fn parse_prefix_len(text: &str) -> Result<u8, String> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("expected a decimal prefix length, got {text:?}"));
    }
    text.parse::<u8>()
        .map_err(|error| format!("prefix length {text:?} is out of range: {error}"))
}

fn parse_ipv4_prefix(text: &str) -> Result<([u8; 4], u8), String> {
    let Some((address, prefix)) = text.split_once('/') else {
        return Err(format!("destination prefix {text:?} has no '/'"));
    };
    let address: Ipv4Addr = address
        .parse()
        .map_err(|error| format!("invalid IPv4 address {address:?}: {error}"))?;
    let prefix_len = parse_prefix_len(prefix)?;
    if prefix_len > 32 {
        return Err(format!("IPv4 prefix length {prefix_len} exceeds 32"));
    }
    Ok((address.octets(), prefix_len))
}

fn parse_ipv6_prefix(text: &str) -> Result<([u8; 16], u8), String> {
    let Some((address, prefix)) = text.split_once('/') else {
        return Err(format!("destination prefix {text:?} has no '/'"));
    };
    let address: Ipv6Addr = address
        .parse()
        .map_err(|error| format!("invalid IPv6 address {address:?}: {error}"))?;
    let prefix_len = parse_prefix_len(prefix)?;
    if prefix_len > 128 {
        return Err(format!("IPv6 prefix length {prefix_len} exceeds 128"));
    }
    Ok((address.octets(), prefix_len))
}

#[cfg(target_os = "windows")]
pub(super) fn gate_status(wanted: Option<&str>) -> VpnGateStatus {
    use std::os::windows::process::CommandExt as _;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const QUERY: &str = "$ErrorActionPreference = 'Stop'; \
        Get-NetAdapter -IncludeHidden | ForEach-Object { 'ADAPTER|{0}|{1}|{2}|{3}' -f $_.Name, $_.Status, $_.ifIndex, $_.InterfaceMetric }; \
        Get-NetRoute -AddressFamily IPv4 -PolicyStore ActiveStore | ForEach-Object { 'ROUTE|4|{0}|{1}|{2}' -f $_.DestinationPrefix, $_.ifIndex, $_.RouteMetric }; \
        Get-NetRoute -AddressFamily IPv6 -PolicyStore ActiveStore | ForEach-Object { 'ROUTE|6|{0}|{1}|{2}' -f $_.DestinationPrefix, $_.ifIndex, $_.RouteMetric }";
    let mut command = std::process::Command::new("powershell");
    command
        .args(["-NoProfile", "-NonInteractive", "-Command", QUERY])
        .creation_flags(CREATE_NO_WINDOW);
    let bounds = crate::subprocess::Bounds::deadline(
        std::time::Duration::from_secs(10),
        crate::subprocess::Capture::Head(WINDOWS_QUERY_MAX_BYTES + 1),
        crate::subprocess::Capture::Discard,
    );
    let output = match crate::subprocess::run(&mut command, bounds) {
        Ok(output) => output,
        Err(error) => {
            return VpnGateStatus::probe_failure(
                format!("could not run PowerShell adapter/route query: {error}"),
                false,
                Vec::new(),
            );
        }
    };
    if !output.status.success() {
        return VpnGateStatus::probe_failure(
            format!("PowerShell adapter/route query failed: {}", output.status),
            false,
            Vec::new(),
        );
    }
    match parse_windows_query(&output.stdout) {
        Ok(snapshot) => evaluate_routes(
            &snapshot.up_interfaces,
            wanted,
            &snapshot.ipv4_routes,
            &snapshot.ipv6_routes,
        ),
        Err(failure) => VpnGateStatus::probe_failure(
            format!("PowerShell adapter/route query failed: {failure}"),
            false,
            Vec::new(),
        ),
    }
}
