use std::path::Path;

use super::super::VpnGateStatus;
use super::routes::{Route, evaluate_routes, parse_decimal_u32};

pub(super) fn gate_status_at(
    sys_root: &Path,
    proc_root: &Path,
    wanted: Option<&str>,
) -> VpnGateStatus {
    let up_interfaces = match list_up_interfaces_checked(sys_root) {
        Ok(up_interfaces) => up_interfaces,
        Err(failure) => return VpnGateStatus::probe_failure(failure, false, Vec::new()),
    };
    let interface_up = super::vpn_present(&up_interfaces, wanted);
    let ipv4_routes = match load_ipv4_routes(&proc_root.join("net/route")) {
        Ok(routes) => routes,
        Err(failure) => return VpnGateStatus::probe_failure(failure, interface_up, Vec::new()),
    };
    let ipv6_routes = match load_ipv6_routes(&proc_root.join("net/ipv6_route")) {
        Ok(routes) => routes,
        Err(failure) => return VpnGateStatus::probe_failure(failure, interface_up, Vec::new()),
    };
    evaluate_routes(&up_interfaces, wanted, &ipv4_routes, &ipv6_routes)
}

fn read_optional_text(path: &Path) -> Result<Option<String>, std::io::Error> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn iface_is_up_checked(root: &Path, name: &str) -> Result<bool, String> {
    let dir = root.join(name);
    let flags_path = dir.join("flags");
    let operstate_path = dir.join("operstate");
    let flags = read_optional_text(&flags_path)
        .map_err(|error| format!("could not read {}: {error}", flags_path.display()))?;
    let operstate = read_optional_text(&operstate_path)
        .map_err(|error| format!("could not read {}: {error}", operstate_path.display()))?;
    Ok(super::iface_up_from(flags.as_deref(), operstate.as_deref()))
}

fn list_up_interfaces_checked(root: &Path) -> Result<Vec<String>, String> {
    let entries = std::fs::read_dir(root)
        .map_err(|error| format!("could not read {}: {error}", root.display()))?;
    let mut up = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| format!("could not read {}: {error}", root.display()))?;
        let name = entry.file_name().into_string().map_err(|name| {
            format!(
                "interface name {} in {} is not valid UTF-8",
                name.to_string_lossy(),
                root.display()
            )
        })?;
        if iface_is_up_checked(root, &name)? {
            up.push(name);
        }
    }
    Ok(up)
}

fn load_ipv4_routes(path: &Path) -> Result<Vec<Route<4>>, String> {
    let content = std::fs::read_to_string(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    parse_proc_route(&content).map_err(|detail| format!("malformed {}: {detail}", path.display()))
}

fn load_ipv6_routes(path: &Path) -> Result<Vec<Route<16>>, String> {
    let content = match std::fs::read_to_string(path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("could not read {}: {error}", path.display())),
    };
    parse_proc_ipv6_route(&content)
        .map_err(|detail| format!("malformed {}: {detail}", path.display()))
}

pub(super) fn parse_proc_route(content: &str) -> Result<Vec<Route<4>>, String> {
    let mut routes = Vec::new();
    for (index, line) in content.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields
            .first()
            .is_some_and(|first| first.eq_ignore_ascii_case("iface"))
        {
            continue;
        }
        let route = parse_proc_route_line(&fields)
            .map_err(|error| format!("line {}: {error}", index + 1))?;
        if let Some(route) = route {
            routes.push(route);
        }
    }
    Ok(routes)
}

fn parse_proc_route_line(fields: &[&str]) -> Result<Option<Route<4>>, String> {
    if fields.len() < 8 {
        return Err(format!("expected at least 8 fields, got {}", fields.len()));
    }
    let iface = fields[0];
    if iface.is_empty() {
        return Err("missing interface".to_string());
    }
    let destination = parse_ne_hex_u32(fields[1])
        .map_err(|error| format!("destination: {error}"))?
        .to_ne_bytes();
    let flags = parse_hex_u32(fields[3]).map_err(|error| format!("flags: {error}"))?;
    let metric = parse_decimal_u32(fields[6]).map_err(|error| format!("metric: {error}"))?;
    let mask = parse_ne_hex_u32(fields[7])
        .map_err(|error| format!("mask: {error}"))?
        .to_ne_bytes();
    let prefix_len = prefix_len_from_mask(&mask)
        .ok_or_else(|| format!("mask {} is not a contiguous prefix", fields[7]))?;
    if flags & 0x1 == 0 {
        return Ok(None);
    }
    Ok(Some(Route {
        destination,
        prefix_len,
        metric,
        iface: iface.to_string(),
    }))
}

fn parse_ne_hex_u32(text: &str) -> Result<u32, String> {
    if text.len() != 8 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("expected 8 hexadecimal digits, got {text:?}"));
    }
    u32::from_str_radix(text, 16)
        .map_err(|error| format!("invalid hexadecimal number {text:?}: {error}"))
}

fn parse_hex_u32(text: &str) -> Result<u32, String> {
    if text.is_empty() || text.len() > 8 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("expected hexadecimal digits, got {text:?}"));
    }
    u32::from_str_radix(text, 16)
        .map_err(|error| format!("invalid hexadecimal number {text:?}: {error}"))
}

fn parse_hex_u8(text: &str) -> Result<u8, String> {
    if text.is_empty() || text.len() > 2 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("expected hexadecimal digits, got {text:?}"));
    }
    u8::from_str_radix(text, 16)
        .map_err(|error| format!("invalid hexadecimal number {text:?}: {error}"))
}

fn prefix_len_from_mask(mask: &[u8]) -> Option<u8> {
    let mut bits = 0_u16;
    let mut saw_zero = false;
    for &byte in mask {
        for position in 0..8 {
            let bit_set = byte & (0x80_u8 >> position) != 0;
            if bit_set {
                if saw_zero {
                    return None;
                }
                bits += 1;
            } else {
                saw_zero = true;
            }
        }
    }
    u8::try_from(bits).ok()
}

pub(super) fn parse_proc_ipv6_route(content: &str) -> Result<Vec<Route<16>>, String> {
    let mut routes = Vec::new();
    for (index, line) in content.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() != 10 {
            return Err(format!(
                "line {}: expected 10 fields, got {}",
                index + 1,
                fields.len()
            ));
        }
        let route = parse_proc_ipv6_route_line(&fields)
            .map_err(|error| format!("line {}: {error}", index + 1))?;
        if let Some(route) = route {
            routes.push(route);
        }
    }
    Ok(routes)
}

fn parse_proc_ipv6_route_line(fields: &[&str]) -> Result<Option<Route<16>>, String> {
    let destination = parse_ipv6_hex(fields[0]).map_err(|error| format!("destination: {error}"))?;
    let prefix_len = parse_hex_u8(fields[1]).map_err(|error| format!("prefix length: {error}"))?;
    if prefix_len > 128 {
        return Err(format!("prefix length {prefix_len} exceeds 128"));
    }
    let metric = parse_hex_u32(fields[5]).map_err(|error| format!("metric: {error}"))?;
    let flags = parse_hex_u32(fields[8]).map_err(|error| format!("flags: {error}"))?;
    if flags & 0x1 == 0 {
        return Ok(None);
    }
    let iface = fields[9];
    if iface.is_empty() {
        return Err("missing interface".to_string());
    }
    Ok(Some(Route {
        destination,
        prefix_len,
        metric,
        iface: iface.to_string(),
    }))
}

fn parse_ipv6_hex(text: &str) -> Result<[u8; 16], String> {
    if text.len() != 32 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("expected 32 hexadecimal digits, got {text:?}"));
    }
    u128::from_str_radix(text, 16)
        .map(u128::to_be_bytes)
        .map_err(|error| format!("invalid hexadecimal address {text:?}: {error}"))
}
