use std::net::{Ipv4Addr, Ipv6Addr};

use super::super::VpnGateStatus;
use super::{vpn_name_matches, vpn_present};

const IPV4_PROBES: [[u8; 4]; 2] = [
    Ipv4Addr::new(1, 1, 1, 1).octets(),
    Ipv4Addr::new(151, 101, 1, 69).octets(),
];

const IPV6_PROBES: [[u8; 16]; 2] = [
    Ipv6Addr::new(0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1111).octets(),
    Ipv6Addr::new(0x2001, 0x4860, 0x4860, 0, 0, 0, 0, 0x8888).octets(),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Route<const N: usize> {
    pub(super) destination: [u8; N],
    pub(super) prefix_len: u8,
    pub(super) metric: u32,
    pub(super) iface: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Lookup {
    Missing,
    Selected {
        iface: String,
    },
    Ambiguous {
        ifaces: Vec<String>,
        prefix_len: u8,
        metric: u32,
    },
}

pub(super) fn parse_decimal_u32(text: &str) -> Result<u32, String> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("expected a decimal number, got {text:?}"));
    }
    text.parse::<u32>()
        .map_err(|error| format!("decimal number {text:?} is out of range: {error}"))
}

fn prefix_matches<const N: usize>(probe: &[u8; N], destination: &[u8; N], prefix_len: u8) -> bool {
    if usize::from(prefix_len) > N * 8 {
        return false;
    }
    let full = usize::from(prefix_len) / 8;
    let remainder = prefix_len % 8;
    if probe[..full] != destination[..full] {
        return false;
    }
    if remainder == 0 {
        return true;
    }
    let Some(probe_byte) = probe.get(full) else {
        return false;
    };
    let Some(destination_byte) = destination.get(full) else {
        return false;
    };
    let mask = 0xFF_u8 << (8 - remainder);
    (probe_byte ^ destination_byte) & mask == 0
}

fn lookup_route<const N: usize>(probe: &[u8; N], routes: &[Route<N>]) -> Lookup {
    let mut best: Option<(u8, u32, Vec<String>)> = None;
    for route in routes {
        if !prefix_matches(probe, &route.destination, route.prefix_len) {
            continue;
        }
        match &mut best {
            None => {
                best = Some((route.prefix_len, route.metric, vec![route.iface.clone()]));
            }
            Some((prefix_len, metric, ifaces)) => {
                if route.prefix_len > *prefix_len
                    || (route.prefix_len == *prefix_len && route.metric < *metric)
                {
                    *prefix_len = route.prefix_len;
                    *metric = route.metric;
                    ifaces.clear();
                    ifaces.push(route.iface.clone());
                } else if route.prefix_len == *prefix_len
                    && route.metric == *metric
                    && !ifaces.iter().any(|iface| iface == &route.iface)
                {
                    ifaces.push(route.iface.clone());
                }
            }
        }
    }
    match best {
        None => Lookup::Missing,
        Some((_prefix_len, _metric, mut ifaces)) if ifaces.len() == 1 => {
            let iface = ifaces.swap_remove(0);
            Lookup::Selected { iface }
        }
        Some((prefix_len, metric, mut ifaces)) => {
            ifaces.sort_unstable();
            Lookup::Ambiguous {
                ifaces,
                prefix_len,
                metric,
            }
        }
    }
}

struct RouteEvaluation<'a> {
    up_interfaces: &'a [String],
    wanted: Option<&'a str>,
    egress: Vec<String>,
}

impl RouteEvaluation<'_> {
    fn verify_egress(&mut self, family: &str, probe: &str, iface: &str) -> Result<(), String> {
        if !self.egress.iter().any(|seen| seen == iface) {
            self.egress.push(iface.to_string());
        }
        if !self.up_interfaces.iter().any(|up| up == iface) {
            return Err(format!(
                "{family} route for {probe} uses non-up interface {iface}"
            ));
        }
        if !vpn_name_matches(iface, self.wanted) {
            return Err(format!(
                "{family} route for {probe} uses {iface}, which does not match a VPN interface"
            ));
        }
        Ok(())
    }
}

fn evaluate_ipv4(evaluation: &mut RouteEvaluation<'_>, routes: &[Route<4>]) -> Result<(), String> {
    for probe in IPV4_PROBES {
        let label = Ipv4Addr::from(probe).to_string();
        match lookup_route(&probe, routes) {
            Lookup::Selected { iface, .. } => evaluation.verify_egress("IPv4", &label, &iface)?,
            Lookup::Missing => return Err(format!("no active IPv4 route for {label}")),
            Lookup::Ambiguous {
                ifaces,
                prefix_len,
                metric,
            } => {
                evaluation.egress.extend(ifaces.iter().cloned());
                return Err(format!(
                    "ambiguous IPv4 route for {label}: /{prefix_len} metric {metric} via {}",
                    ifaces.join(", ")
                ));
            }
        }
    }
    Ok(())
}

fn evaluate_ipv6(evaluation: &mut RouteEvaluation<'_>, routes: &[Route<16>]) -> Result<(), String> {
    for probe in IPV6_PROBES {
        let label = Ipv6Addr::from(probe).to_string();
        match lookup_route(&probe, routes) {
            Lookup::Selected { iface, .. } => evaluation.verify_egress("IPv6", &label, &iface)?,
            Lookup::Missing => {}
            Lookup::Ambiguous {
                ifaces,
                prefix_len,
                metric,
            } => {
                evaluation.egress.extend(ifaces.iter().cloned());
                return Err(format!(
                    "ambiguous IPv6 route for {label}: /{prefix_len} metric {metric} via {} (IPv6 leak)",
                    ifaces.join(", ")
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn evaluate_routes(
    up_interfaces: &[String],
    wanted: Option<&str>,
    ipv4_routes: &[Route<4>],
    ipv6_routes: &[Route<16>],
) -> VpnGateStatus {
    let interface_up = vpn_present(up_interfaces, wanted);
    let mut evaluation = RouteEvaluation {
        up_interfaces,
        wanted,
        egress: Vec::new(),
    };
    if let Err(failure) = evaluate_ipv4(&mut evaluation, ipv4_routes) {
        return VpnGateStatus::disconnected(failure, interface_up, evaluation.egress);
    }
    if let Err(failure) = evaluate_ipv6(&mut evaluation, ipv6_routes) {
        return VpnGateStatus::disconnected(failure, interface_up, evaluation.egress);
    }
    evaluation.egress.sort_unstable();
    evaluation.egress.dedup();
    let Some(first) = evaluation.egress.first() else {
        return VpnGateStatus::disconnected(
            "no active egress route could be verified".to_string(),
            interface_up,
            evaluation.egress,
        );
    };
    if evaluation.egress.iter().any(|iface| iface != first) {
        return VpnGateStatus::disconnected(
            format!(
                "active routes use different interfaces: {}",
                evaluation.egress.join(", ")
            ),
            interface_up,
            evaluation.egress,
        );
    }
    VpnGateStatus {
        connected: true,
        matched_interface: Some(first.clone()),
        egress_interfaces: evaluation.egress,
        interface_up: true,
        probe_failed: false,
        failure: None,
    }
}
