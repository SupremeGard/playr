use super::*;

fn names(ifaces: &[&str]) -> Vec<String> {
    ifaces.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn vpn_present_honours_a_configured_name_over_the_defaults() {
    assert!(vpn_present(&names(&["myvpn"]), Some("myvpn")));
    assert!(!vpn_present(&names(&["tun0"]), Some("myvpn")));
    assert!(!vpn_present(&names(&[]), Some("wg0")));
    assert!(vpn_present(
        &names(&["SurfsharkWireGuard"]),
        Some("surfshark")
    ));
    assert!(vpn_present(
        &names(&["SurfsharkWireGuard"]),
        Some("SURFSHARK")
    ));
    assert!(vpn_present(
        &names(&["SurfsharkWireGuard"]),
        Some("SurfsharkWireGuard")
    ));
    assert!(!vpn_present(
        &names(&["SurfsharkWireGuard"]),
        Some("nordvpn")
    ));
    assert!(!vpn_present(&names(&["Ethernet"]), Some("surfshark")));
}

#[test]
fn vpn_present_pinned_match_is_exact_or_a_long_prefix_or_suffix() {
    for (iface, wanted) in [
        ("wg0", "wg"),
        ("wg1", "wg"),
        ("wg0", "wg0garbage"),
        ("tun0", "tun0garbage"),
        ("Surfshark", "surfsharkwireguard"),
        ("SurfsharkWireGuard", "shark"),
        ("tun0", ""),
        ("tun0", "   "),
        ("wg0", "---"),
    ] {
        assert!(
            !vpn_present(&names(&[iface]), Some(wanted)),
            "pin {wanted:?} must not match {iface:?}"
        );
    }
    for (iface, wanted) in [
        ("wg0", "wg0"),
        ("wg0", "WG0"),
        ("wg", "wg"),
        ("tun0", "tun0"),
        ("NordLynx", "nordlynx"),
        ("NordLynx", "NORDLYNX"),
        ("NordLynx", "Nord Lynx"),
        ("NordLynx", " nordlynx "),
        ("WireGuard Tunnel", "wireguardtunnel"),
        ("myvpn", "myvpn"),
    ] {
        assert!(
            vpn_present(&names(&[iface]), Some(wanted)),
            "pin {wanted:?} must match {iface:?}"
        );
    }
    for (iface, wanted) in [
        ("NordLynx Tunnel", "nordlynx"),
        ("NordLynx Tunnel", "nord"),
        ("SurfsharkWireGuard", "surfshark"),
        ("SurfsharkWireGuard", "wireguard"),
        ("SurfsharkWireGuard", "guard"),
        ("OpenVPN Data Channel Offload for Surfshark", "surfshark"),
    ] {
        assert!(
            vpn_present(&names(&[iface]), Some(wanted)),
            "pin {wanted:?} must match {iface:?}"
        );
    }
}

#[test]
fn vpn_present_defaults_to_the_usual_tunnel_names() {
    for iface in ["tun0", "tun1", "wg0", "wg1", "tailscale0", "tun2", "wg7"] {
        assert!(vpn_present(&names(&[iface]), None), "{iface}");
    }
    for iface in ["eth0", "wlan0", "lo", "docker0", "tun", "wgx"] {
        assert!(!vpn_present(&names(&[iface]), None), "{iface}");
    }
    assert!(!vpn_present(&names(&[]), None));
}

#[test]
fn vpn_present_recognises_known_desktop_vpn_adapter_names() {
    for iface in [
        "OpenVPN Data Channel Offload for Surfshark",
        "Surfshark",
        "NordLynx",
        "NordVPN",
        "Mullvad",
        "ProtonVPN",
        "Proton VPN",
        "ExpressVPN Tunnel",
        "WireGuard Tunnel",
        "Tailscale",
    ] {
        assert!(vpn_present(&names(&[iface]), None), "{iface}");
    }
    for iface in [
        "Ethernet",
        "Wi-Fi",
        "Teredo Tunneling Pseudo-Interface",
        "VMware Network Adapter VMnet8",
        "vEthernet (Default Switch)",
    ] {
        assert!(!vpn_present(&names(&[iface]), None), "{iface}");
    }
}

#[test]
fn parse_adapter_names_trims_skips_blanks_and_dedups_preserving_order() {
    let output = "  Ethernet\r\n\nWi-Fi\nEthernet\n  tun0  \nWi-Fi\n";
    assert_eq!(
        parse_adapter_names(output),
        names(&["Ethernet", "Wi-Fi", "tun0"])
    );
}

#[test]
fn parse_adapter_names_returns_empty_for_empty_or_blank_output() {
    assert_eq!(parse_adapter_names(""), names(&[]));
    assert_eq!(parse_adapter_names("\r\n  \n\t\n"), names(&[]));
}

#[test]
fn parse_adapter_names_keeps_only_up_adapters_when_status_present() {
    let output = "NordLynx|Up\nEthernet|Disconnected\nWi-Fi|Up\nMullvad|Down\n";
    assert_eq!(parse_adapter_names(output), names(&["NordLynx", "Wi-Fi"]));
}

#[test]
fn parse_adapter_names_keeps_names_with_spaces_intact() {
    let output = "Local Area Connection\nTailscale\n";
    assert_eq!(
        parse_adapter_names(output),
        names(&["Local Area Connection", "Tailscale"])
    );
}

#[test]
fn parse_flags_up_reads_the_iff_up_bit_from_sysfs_flags() {
    for (flags, expected) in [
        ("0x1003\n", Some(true)),
        ("0x1002\n", Some(false)),
        ("0x1", Some(true)),
        ("0x0", Some(false)),
        (" 0X91 \n", Some(true)),
        ("0x90", Some(false)),
        ("", None),
        ("  \n", None),
        ("garbage", None),
        ("0x", None),
        ("-1", None),
        ("0x1_0000_0000_0000_0000", None),
    ] {
        assert_eq!(parse_flags_up(flags), expected, "{flags:?}");
    }
}

#[test]
fn iface_up_from_prefers_operstate_up_down_and_falls_back_to_flags() {
    for ((flags, operstate), expected) in [
        ((Some("0x91"), Some("up")), true),
        ((Some("0x90"), Some("up")), true),
        ((Some("0x91"), Some("down")), false),
        ((Some("0x91"), Some("unknown")), true),
        ((Some("0x90"), Some("unknown")), false),
        ((Some("0x91"), None), true),
        ((Some("0x90"), None), false),
        ((None, Some("up")), true),
        ((None, Some("down")), false),
        ((None, Some("unknown")), false),
        ((None, None), false),
        ((Some("garbage"), None), false),
        ((Some("0x90"), Some("  UP\n")), true),
        ((Some("0x91"), Some("Down")), false),
        ((Some("garbage"), Some("unknown")), false),
    ] {
        assert_eq!(
            iface_up_from(flags, operstate),
            expected,
            "flags={flags:?} operstate={operstate:?}"
        );
    }
}

fn write_fake_iface(
    root: &std::path::Path,
    name: &str,
    flags: Option<&str>,
    operstate: Option<&str>,
) {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).expect("fake iface dir");
    if let Some(flags) = flags {
        std::fs::write(dir.join("flags"), flags).expect("write flags");
    }
    if let Some(operstate) = operstate {
        std::fs::write(dir.join("operstate"), operstate).expect("write operstate");
    }
}

#[test]
fn vpn_present_linux_at_requires_an_up_matching_interface() {
    let root = tempfile::tempdir().expect("tempdir");
    write_fake_iface(root.path(), "tun0", Some("0x90\n"), Some("down\n"));
    write_fake_iface(root.path(), "eth0", Some("0x1003\n"), Some("up\n"));
    assert!(!vpn_present_linux_at(root.path(), None));
    assert!(!vpn_present_linux_at(root.path(), Some("tun0")));
    let mut listed = list_up_interfaces_at(root.path());
    listed.sort();
    assert_eq!(listed, names(&["eth0"]));
}

#[test]
fn vpn_present_linux_at_falls_back_to_flags_and_fails_closed_on_unreadable_sysfs() {
    let root = tempfile::tempdir().expect("tempdir");
    write_fake_iface(root.path(), "tun0", Some("0x91\n"), Some("unknown\n"));
    assert!(vpn_present_linux_at(root.path(), None));
    assert!(vpn_present_linux_at(root.path(), Some("tun0")));

    let unreadable = tempfile::tempdir().expect("tempdir");
    write_fake_iface(unreadable.path(), "tun0", None, None);
    assert!(!vpn_present_linux_at(unreadable.path(), None));
    assert!(!vpn_present_linux_at(unreadable.path(), Some("tun0")));

    let missing = unreadable.path().join("no-such-dir");
    assert!(!vpn_present_linux_at(&missing, None));
}

#[test]
fn vpn_present_linux_at_any_up_match_passes_but_pinned_down_does_not() {
    let root = tempfile::tempdir().expect("tempdir");
    write_fake_iface(root.path(), "tun0", Some("0x90\n"), Some("down\n"));
    write_fake_iface(root.path(), "wg0", Some("0x1003\n"), None);
    assert!(vpn_present_linux_at(root.path(), None));
    assert!(!vpn_present_linux_at(root.path(), Some("tun0")));
    assert!(vpn_present_linux_at(root.path(), Some("wg0")));
    assert!(!vpn_present_linux_at(root.path(), Some("wg")));
}

fn proc_ipv4(octets: [u8; 4]) -> String {
    format!("{:08X}", u32::from_ne_bytes(octets))
}

fn proc_mask(prefix_len: u8) -> String {
    let mut mask = [0_u8; 4];
    for bit in 0..usize::from(prefix_len) {
        mask[bit / 8] |= 0x80_u8 >> (bit % 8);
    }
    proc_ipv4(mask)
}

fn v4_route_line(
    iface: &str,
    destination: [u8; 4],
    prefix_len: u8,
    flags: &str,
    metric: u32,
) -> String {
    format!(
        "{iface}\t{}\t00000000\t{flags}\t0\t0\t{metric}\t{}\t0\t0\t0",
        proc_ipv4(destination),
        proc_mask(prefix_len)
    )
}

const V4_HEADER: &str =
    "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT";

fn v4_split_default(iface: &str) -> String {
    format!(
        "{V4_HEADER}\n{}\n{}\n",
        v4_route_line(iface, [0, 0, 0, 0], 1, "0003", 0),
        v4_route_line(iface, [128, 0, 0, 0], 1, "0003", 0)
    )
}

fn v4_with_physical_default(vpn_iface: &str, physical_iface: &str) -> String {
    format!(
        "{V4_HEADER}\n{}\n{}\n{}\n",
        v4_route_line(vpn_iface, [0, 0, 0, 0], 1, "0003", 0),
        v4_route_line(vpn_iface, [128, 0, 0, 0], 1, "0003", 0),
        v4_route_line(physical_iface, [0, 0, 0, 0], 0, "0003", 600),
    )
}

const V6_ZERO: &str = "00000000000000000000000000000000";

fn v6_route_line(
    destination: &str,
    prefix_len: &str,
    metric: &str,
    flags: &str,
    iface: &str,
) -> String {
    format!(
        "{destination} {prefix_len} {V6_ZERO} 00 {V6_ZERO} {metric} 00000001 00000000 {flags} {iface}"
    )
}

fn write_proc_routes(proc_root: &std::path::Path, v4: &str, v6: Option<&str>) {
    let net = proc_root.join("net");
    std::fs::create_dir_all(&net).expect("fake proc net dir");
    std::fs::write(net.join("route"), v4).expect("write proc route");
    if let Some(v6) = v6 {
        std::fs::write(net.join("ipv6_route"), v6).expect("write proc ipv6 route");
    }
}

#[test]
fn parse_proc_route_handles_header_down_routes_native_endian_masks_and_malformed_lines() {
    let content = format!(
        "{V4_HEADER}\n{}\n{}\n{}\n",
        v4_route_line("eth0", [0, 0, 0, 0], 0, "0002", 10),
        v4_route_line("tun0", [0, 0, 0, 0], 1, "0003", 7),
        v4_route_line("tun0", [128, 0, 0, 0], 1, "0001", 0),
    );
    let routes = super::linux::parse_proc_route(&content).expect("valid proc route");
    assert_eq!(routes.len(), 2, "down route must be skipped");
    assert_eq!(routes[0].iface, "tun0");
    assert_eq!(routes[0].destination, [0, 0, 0, 0]);
    assert_eq!(routes[0].prefix_len, 1);
    assert_eq!(routes[0].metric, 7);
    assert_eq!(routes[1].destination, [128, 0, 0, 0]);
    assert_eq!(routes[1].prefix_len, 1);

    for malformed in [
        "tun0 00000000 00000000 0003 0 0 not-a-number 00000080 0 0 0".to_string(),
        format!(
            "tun0 00000000 00000000 0003 0 0 0 {} 0 0 0",
            proc_ipv4([0xF0, 0x0F, 0, 0])
        ),
        "tun0 0000000 00000000 0003 0 0 0 00000080 0 0 0".to_string(),
        "tun0 00000000 00000000 0003".to_string(),
    ] {
        let error = super::linux::parse_proc_route(&malformed)
            .expect_err("malformed route line must fail closed");
        assert!(!error.is_empty(), "failure reason must be honest");
    }
}

#[test]
fn parse_proc_ipv6_route_parses_hex_fields_ignores_unreachable_lo_and_rejects_bad_rows() {
    let up_default = v6_route_line(V6_ZERO, "00", "00000100", "00000001", "tun0");
    let unreachable_lo = v6_route_line(V6_ZERO, "00", "ffffffff", "00200200", "lo");
    let global = v6_route_line(
        "26064700470000000000000000001111",
        "80",
        "0000000a",
        "00000001",
        "eth0",
    );
    let content = format!("{up_default}\n{unreachable_lo}\n{global}\n");
    let routes = super::linux::parse_proc_ipv6_route(&content).expect("valid ipv6 route data");
    assert_eq!(routes.len(), 2);
    assert_eq!(routes[0].iface, "tun0");
    assert_eq!(routes[0].prefix_len, 0);
    assert_eq!(routes[0].metric, 0x100);
    assert_eq!(routes[1].iface, "eth0");
    assert_eq!(routes[1].prefix_len, 128);
    assert_eq!(routes[1].metric, 0x0a);

    for malformed in [
        format!("{up_default} extra"),
        v6_route_line(V6_ZERO, "81", "00000100", "00000001", "tun0"),
        v6_route_line("zzzz", "00", "00000100", "00000001", "tun0"),
        v6_route_line(V6_ZERO, "00", "xyz", "00000001", "tun0"),
    ] {
        let error = super::linux::parse_proc_ipv6_route(&malformed)
            .expect_err("malformed ipv6 route line must fail closed");
        assert!(!error.is_empty(), "failure reason must be honest");
    }
}

#[test]
fn gate_status_verifies_split_default_routes_and_reports_egress() {
    let sys = tempfile::tempdir().expect("tempdir");
    let proc = tempfile::tempdir().expect("tempdir");
    write_fake_iface(sys.path(), "tun0", Some("0x1003\n"), Some("up\n"));
    write_fake_iface(sys.path(), "wlan0", Some("0x1003\n"), Some("up\n"));
    write_proc_routes(
        proc.path(),
        &v4_with_physical_default("tun0", "wlan0"),
        None,
    );

    let status = super::linux::gate_status_at(sys.path(), proc.path(), None);
    assert_eq!(
        status,
        VpnGateStatus {
            connected: true,
            matched_interface: Some("tun0".to_string()),
            egress_interfaces: names(&["tun0"]),
            interface_up: true,
            probe_failed: false,
            failure: None,
        }
    );
    ensure_vpn_linux_at(sys.path(), proc.path(), None, VpnPolicy::Required)
        .expect("split default routes via tun0 pass the gate");
}

#[test]
fn gate_status_refuses_tailscale_when_active_route_defaults_to_physical() {
    let sys = tempfile::tempdir().expect("tempdir");
    let proc = tempfile::tempdir().expect("tempdir");
    write_fake_iface(sys.path(), "tailscale0", Some("0x1003\n"), Some("up\n"));
    write_fake_iface(sys.path(), "eth0", Some("0x1003\n"), Some("up\n"));
    write_proc_routes(proc.path(), &v4_split_default("eth0"), None);

    let status = super::linux::gate_status_at(sys.path(), proc.path(), None);
    assert!(!status.connected);
    assert_eq!(status.matched_interface, None);
    assert_eq!(status.egress_interfaces, names(&["eth0"]));
    assert!(status.interface_up);
    assert!(
        status
            .failure
            .as_deref()
            .is_some_and(|failure| failure.contains("eth0")),
        "{status:?}"
    );
    let error = ensure_vpn_linux_at(sys.path(), proc.path(), None, VpnPolicy::Required)
        .expect_err("an up tunnel that is not the egress route must fail");
    assert!(
        matches!(error, Error::TorrentVpnNotRouted { ref detail } if detail.contains("eth0")),
        "{error:?}"
    );
    let pinned = ensure_vpn_linux_at(
        sys.path(),
        proc.path(),
        Some("tailscale0"),
        VpnPolicy::Required,
    )
    .expect_err("pinning an up tunnel does not bypass egress verification");
    assert!(matches!(pinned, Error::TorrentVpnNotRouted { .. }));
}

#[test]
fn gate_status_accepts_tailscale_exit_path_and_refuses_mismatched_pin() {
    let sys = tempfile::tempdir().expect("tempdir");
    let proc = tempfile::tempdir().expect("tempdir");
    write_fake_iface(sys.path(), "tailscale0", Some("0x1003\n"), Some("up\n"));
    write_fake_iface(sys.path(), "eth0", Some("0x1003\n"), Some("up\n"));
    write_proc_routes(
        proc.path(),
        &v4_with_physical_default("tailscale0", "eth0"),
        None,
    );

    let status = super::linux::gate_status_at(sys.path(), proc.path(), None);
    assert!(status.connected, "{status:?}");
    assert_eq!(status.matched_interface.as_deref(), Some("tailscale0"));
    assert_eq!(status.egress_interfaces, names(&["tailscale0"]));

    write_fake_iface(sys.path(), "wg0", Some("0x1003\n"), Some("up\n"));
    write_proc_routes(proc.path(), &v4_split_default("wg0"), None);
    let status = super::linux::gate_status_at(sys.path(), proc.path(), Some("tun0"));
    assert!(!status.connected);
    assert!(status.failure.is_some(), "{status:?}");
    let error = ensure_vpn_linux_at(sys.path(), proc.path(), Some("tun0"), VpnPolicy::Required)
        .expect_err("pinning tun0 with egress via wg0 must fail");
    assert!(matches!(error, Error::TorrentVpnDown { .. }), "{error:?}");

    write_fake_iface(sys.path(), "tun0", Some("0x1003\n"), Some("up\n"));
    let error = ensure_vpn_linux_at(sys.path(), proc.path(), Some("tun0"), VpnPolicy::Required)
        .expect_err("tun0 up with egress via wg0 must fail route verification");
    assert!(
        matches!(error, Error::TorrentVpnNotRouted { .. }),
        "{error:?}"
    );
}

#[test]
fn gate_status_fails_closed_on_missing_malformed_or_route_less_proc_files() {
    let sys = tempfile::tempdir().expect("tempdir");
    let proc = tempfile::tempdir().expect("tempdir");
    write_fake_iface(sys.path(), "tun0", Some("0x1003\n"), Some("up\n"));
    let missing_status = super::linux::gate_status_at(sys.path(), proc.path(), None);
    assert!(!missing_status.connected);
    assert!(missing_status.interface_up);
    assert!(missing_status.probe_failed, "{missing_status:?}");
    assert!(
        missing_status
            .failure
            .as_deref()
            .is_some_and(|failure| failure.contains("could not read")),
        "{missing_status:?}"
    );
    let missing_error = ensure_vpn_linux_at(sys.path(), proc.path(), None, VpnPolicy::Required)
        .expect_err("missing /proc/net/route must fail closed");
    assert!(
        matches!(missing_error, Error::TorrentVpnNotRouted { ref detail } if detail.contains("could not read")),
        "{missing_error:?}"
    );

    write_proc_routes(proc.path(), "not a route\n", None);
    let status = super::linux::gate_status_at(sys.path(), proc.path(), None);
    assert!(!status.connected);
    assert!(status.interface_up);
    assert!(status.probe_failed, "{status:?}");
    assert!(
        status
            .failure
            .as_deref()
            .is_some_and(|failure| failure.contains("malformed")),
        "{status:?}"
    );

    write_proc_routes(proc.path(), &format!("{V4_HEADER}\n"), None);
    let status = super::linux::gate_status_at(sys.path(), proc.path(), None);
    assert!(!status.connected);
    assert!(!status.probe_failed, "{status:?}");
    assert!(
        status
            .failure
            .as_deref()
            .is_some_and(|failure| failure.contains("no active IPv4 route")),
        "{status:?}"
    );
}

#[test]
fn gate_status_fails_closed_on_ambiguous_ties_and_honours_metric_tiebreak() {
    let sys = tempfile::tempdir().expect("tempdir");
    let proc = tempfile::tempdir().expect("tempdir");
    write_fake_iface(sys.path(), "tun0", Some("0x1003\n"), Some("up\n"));
    write_fake_iface(sys.path(), "wg0", Some("0x1003\n"), Some("up\n"));
    let split_with_metrics = |tun_metric: u32, wg_metric: u32| {
        format!(
            "{V4_HEADER}\n{}\n{}\n{}\n{}\n",
            v4_route_line("tun0", [0, 0, 0, 0], 1, "0003", tun_metric),
            v4_route_line("tun0", [128, 0, 0, 0], 1, "0003", tun_metric),
            v4_route_line("wg0", [0, 0, 0, 0], 1, "0003", wg_metric),
            v4_route_line("wg0", [128, 0, 0, 0], 1, "0003", wg_metric),
        )
    };

    write_proc_routes(proc.path(), &split_with_metrics(100, 50), None);
    let status = super::linux::gate_status_at(sys.path(), proc.path(), None);
    assert!(status.connected, "{status:?}");
    assert_eq!(status.matched_interface.as_deref(), Some("wg0"));

    write_proc_routes(proc.path(), &split_with_metrics(50, 50), None);
    let status = super::linux::gate_status_at(sys.path(), proc.path(), None);
    assert!(!status.connected);
    assert_eq!(status.egress_interfaces, names(&["tun0", "wg0"]));
    assert!(
        status
            .failure
            .as_deref()
            .is_some_and(|failure| failure.contains("ambiguous IPv4 route")),
        "{status:?}"
    );
    let error = ensure_vpn_linux_at(sys.path(), proc.path(), None, VpnPolicy::Required)
        .expect_err("equal prefix and metric on distinct interfaces must fail closed");
    assert!(
        matches!(error, Error::TorrentVpnNotRouted { .. }),
        "{error:?}"
    );
}

#[test]
fn gate_status_checks_ipv6_routes_ignores_unreachable_lo_and_fails_closed_on_leaks() {
    let sys = tempfile::tempdir().expect("tempdir");
    let proc = tempfile::tempdir().expect("tempdir");
    write_fake_iface(sys.path(), "tun0", Some("0x1003\n"), Some("up\n"));
    write_fake_iface(sys.path(), "eth0", Some("0x1003\n"), Some("up\n"));
    let v4 = v4_with_physical_default("tun0", "eth0");

    write_proc_routes(proc.path(), &v4, None);
    let status = super::linux::gate_status_at(sys.path(), proc.path(), None);
    assert!(
        status.connected,
        "missing ipv6 route allows IPv4-only: {status:?}"
    );

    let unreachable_lo = v6_route_line(V6_ZERO, "00", "ffffffff", "00200200", "lo");
    write_proc_routes(proc.path(), &v4, Some(&format!("{unreachable_lo}\n")));
    let status = super::linux::gate_status_at(sys.path(), proc.path(), None);
    assert!(
        status.connected,
        "unreachable lo default must be ignored: {status:?}"
    );

    let physical_default = v6_route_line(V6_ZERO, "00", "00000100", "00000001", "eth0");
    write_proc_routes(proc.path(), &v4, Some(&format!("{physical_default}\n")));
    let status = super::linux::gate_status_at(sys.path(), proc.path(), None);
    assert!(!status.connected);
    assert_eq!(status.egress_interfaces, names(&["eth0", "tun0"]));
    assert!(
        status
            .failure
            .as_deref()
            .is_some_and(|failure| failure.contains("IPv6 route")),
        "{status:?}"
    );
    let error = ensure_vpn_linux_at(sys.path(), proc.path(), None, VpnPolicy::Required)
        .expect_err("IPv6 leak through a physical interface must fail closed");
    assert!(
        matches!(error, Error::TorrentVpnNotRouted { .. }),
        "{error:?}"
    );

    let vpn_default = v6_route_line(V6_ZERO, "00", "00000100", "00000001", "tun0");
    write_proc_routes(proc.path(), &v4, Some(&format!("{vpn_default}\n")));
    let status = super::linux::gate_status_at(sys.path(), proc.path(), None);
    assert!(
        status.connected,
        "IPv6 via the VPN interface passes: {status:?}"
    );

    write_proc_routes(proc.path(), &v4, Some("not an ipv6 route\n"));
    let status = super::linux::gate_status_at(sys.path(), proc.path(), None);
    assert!(!status.connected);
    assert!(status.probe_failed, "{status:?}");
    assert!(
        status
            .failure
            .as_deref()
            .is_some_and(|failure| failure.contains("malformed")),
        "{status:?}"
    );

    let net = proc.path().join("net");
    std::fs::remove_file(net.join("ipv6_route")).expect("remove fake ipv6 route");
    std::fs::create_dir(net.join("ipv6_route")).expect("make ipv6 route unreadable directory");
    let status = super::linux::gate_status_at(sys.path(), proc.path(), None);
    assert!(!status.connected);
    assert!(status.probe_failed, "{status:?}");
    assert!(
        status
            .failure
            .as_deref()
            .is_some_and(|failure| failure.contains("could not read")),
        "{status:?}"
    );
}

#[test]
fn gate_status_fails_closed_on_unreadable_sysfs_and_route_family_mismatch() {
    let proc = tempfile::tempdir().expect("tempdir");
    write_proc_routes(proc.path(), &v4_split_default("tun0"), None);
    let missing_sys = proc.path().join("no-such-sys");
    let status = super::linux::gate_status_at(&missing_sys, proc.path(), None);
    assert!(!status.connected);
    assert!(!status.interface_up);
    assert!(status.probe_failed, "{status:?}");
    assert!(status.matched_interface.is_none());
    assert!(
        status
            .failure
            .as_deref()
            .is_some_and(|failure| failure.contains("could not read")),
        "{status:?}"
    );
    let error = ensure_vpn_linux_at(&missing_sys, proc.path(), None, VpnPolicy::Required)
        .expect_err("unreadable sysfs fails closed");
    assert!(
        matches!(error, Error::TorrentVpnNotRouted { ref detail } if detail.contains("could not read")),
        "{error:?}"
    );

    let sys = tempfile::tempdir().expect("tempdir");
    write_fake_iface(sys.path(), "tun0", Some("0x1003\n"), Some("up\n"));
    write_fake_iface(sys.path(), "wg0", Some("0x1003\n"), Some("up\n"));
    let v4 = format!(
        "{V4_HEADER}\n{}\n{}\n",
        v4_route_line("tun0", [0, 0, 0, 0], 1, "0003", 0),
        v4_route_line("tun0", [128, 0, 0, 0], 1, "0003", 0),
    );
    let v6 = v6_route_line(V6_ZERO, "00", "00000100", "00000001", "wg0");
    write_proc_routes(proc.path(), &v4, Some(&format!("{v6}\n")));
    let status = super::linux::gate_status_at(sys.path(), proc.path(), None);
    assert!(!status.connected);
    assert!(!status.probe_failed, "{status:?}");
    assert_eq!(status.egress_interfaces, names(&["tun0", "wg0"]));
    assert!(
        status
            .failure
            .as_deref()
            .is_some_and(|failure| failure.contains("different interfaces")),
        "{status:?}"
    );
}

#[test]
fn ensure_vpn_with_preserves_probe_detail_and_only_reports_down_when_interface_is_absent() {
    let probe = ensure_vpn_with(None, VpnPolicy::Required, || VpnGateStatus {
        connected: false,
        matched_interface: None,
        egress_interfaces: Vec::new(),
        interface_up: false,
        probe_failed: true,
        failure: Some("could not read /sys/class/net: permission denied".to_string()),
    })
    .expect_err("probe failure must fail closed");
    assert!(
        matches!(
            probe,
            Error::TorrentVpnNotRouted { ref detail }
                if detail == "could not read /sys/class/net: permission denied"
        ),
        "{probe:?}"
    );

    let fallback = ensure_vpn_with(None, VpnPolicy::Required, || VpnGateStatus {
        probe_failed: true,
        ..VpnGateStatus::default()
    })
    .expect_err("probe failure without detail still fails closed");
    assert!(
        matches!(fallback, Error::TorrentVpnNotRouted { ref detail } if !detail.is_empty()),
        "{fallback:?}"
    );

    let missing = ensure_vpn_with(Some("wg0"), VpnPolicy::Required, || VpnGateStatus {
        failure: Some("no active IPv4 route for 1.1.1.1".to_string()),
        ..VpnGateStatus::default()
    })
    .expect_err("absent matching interface reports down");
    assert!(
        matches!(missing, Error::TorrentVpnDown { ref wanted } if wanted == "wg0"),
        "{missing:?}"
    );

    ensure_vpn_with(None, VpnPolicy::AllowNoVpn, || VpnGateStatus {
        probe_failed: true,
        failure: Some("probe failed".to_string()),
        ..VpnGateStatus::default()
    })
    .expect("AllowNoVpn resolves probe failure as a manual unprotected start");
}

fn connected_gate() -> VpnGateStatus {
    VpnGateStatus {
        connected: true,
        matched_interface: Some("tun0".to_string()),
        egress_interfaces: vec!["tun0".to_string()],
        interface_up: true,
        probe_failed: false,
        failure: None,
    }
}

fn disconnected_gate() -> VpnGateStatus {
    VpnGateStatus {
        connected: false,
        matched_interface: None,
        egress_interfaces: vec!["eth0".to_string()],
        interface_up: false,
        probe_failed: false,
        failure: Some("no matching VPN interface is up".to_string()),
    }
}

fn probe_failure_gate() -> VpnGateStatus {
    VpnGateStatus {
        connected: false,
        matched_interface: None,
        egress_interfaces: Vec::new(),
        interface_up: false,
        probe_failed: true,
        failure: Some("could not read /proc/net/route".to_string()),
    }
}

#[test]
fn resolve_vpn_protection_reports_protected_for_a_connected_gate_under_both_policies() {
    for policy in [VpnPolicy::Required, VpnPolicy::AllowNoVpn] {
        let protection = resolve_vpn_protection_from_status(None, policy, connected_gate())
            .expect("connected gate resolves protected");
        assert_eq!(
            protection,
            VpnProtection::Protected {
                interface: "tun0".to_string()
            },
            "policy={policy:?}"
        );
    }
}

#[test]
fn resolve_vpn_protection_required_fails_closed_on_missing_vpn_and_probe_failure() {
    let missing =
        resolve_vpn_protection_from_status(Some("wg0"), VpnPolicy::Required, disconnected_gate())
            .expect_err("Required must refuse a missing VPN");
    assert!(
        matches!(missing, Error::TorrentVpnDown { ref wanted } if wanted == "wg0"),
        "{missing:?}"
    );

    let probe = resolve_vpn_protection_from_status(None, VpnPolicy::Required, probe_failure_gate())
        .expect_err("Required must fail closed on probe failure");
    assert!(
        matches!(
            probe,
            Error::TorrentVpnNotRouted { ref detail }
                if detail == "could not read /proc/net/route"
        ),
        "{probe:?}"
    );
}

#[test]
fn resolve_vpn_protection_allow_no_vpn_resolves_unprotected_on_missing_vpn_and_probe_failure() {
    for status in [disconnected_gate(), probe_failure_gate()] {
        let protection = resolve_vpn_protection_from_status(None, VpnPolicy::AllowNoVpn, status)
            .expect("AllowNoVpn permits a manual unprotected start");
        assert_eq!(protection, VpnProtection::Unprotected);
    }
}

#[test]
fn allow_no_vpn_warning_names_ip_exposure_without_protected_wording() {
    assert!(
        ALLOW_NO_VPN_WARNING
            .contains("--allow-no-vpn allows torrent traffic without a VPN detected"),
        "{ALLOW_NO_VPN_WARNING}"
    );
    assert!(
        ALLOW_NO_VPN_WARNING.contains("see your IP address"),
        "{ALLOW_NO_VPN_WARNING}"
    );
    assert!(
        !ALLOW_NO_VPN_WARNING.contains("protected"),
        "{ALLOW_NO_VPN_WARNING}"
    );
}

#[test]
fn engine_vpn_gate_fails_closed_when_no_vpn_is_present() {
    let sys = tempfile::tempdir().expect("tempdir");
    let proc = tempfile::tempdir().expect("tempdir");
    write_fake_iface(sys.path(), "tun0", Some("0x90\n"), Some("down\n"));
    write_fake_iface(sys.path(), "eth0", Some("0x1003\n"), Some("up\n"));
    write_proc_routes(proc.path(), &v4_split_default("eth0"), None);
    let err = ensure_vpn_linux_at(sys.path(), proc.path(), None, VpnPolicy::Required)
        .expect_err("no up VPN iface must fail the gate");
    assert!(
        matches!(err, Error::TorrentVpnDown { .. }),
        "expected TorrentVpnDown, got {err:?}"
    );
    let err = ensure_vpn_linux_at(sys.path(), proc.path(), Some("tun0"), VpnPolicy::Required)
        .expect_err("a pinned down iface must fail the gate");
    assert!(
        matches!(err, Error::TorrentVpnDown { ref wanted } if wanted == "tun0"),
        "expected TorrentVpnDown for tun0, got {err:?}"
    );
}

#[test]
fn engine_vpn_gate_bypasses_only_with_explicit_allow_no_vpn() {
    let sys = tempfile::tempdir().expect("tempdir");
    let proc_empty = tempfile::tempdir().expect("tempdir");
    write_fake_iface(sys.path(), "tun0", Some("0x90\n"), Some("down\n"));
    ensure_vpn_linux_at(sys.path(), proc_empty.path(), None, VpnPolicy::AllowNoVpn)
        .expect("AllowNoVpn bypasses the gate before route checks");
    ensure_vpn_linux_at(
        sys.path(),
        proc_empty.path(),
        Some("tun0"),
        VpnPolicy::AllowNoVpn,
    )
    .expect("AllowNoVpn bypasses even a pinned iface");

    let proc = tempfile::tempdir().expect("tempdir");
    write_fake_iface(sys.path(), "wg0", Some("0x1003\n"), Some("up\n"));
    write_proc_routes(proc.path(), &v4_split_default("wg0"), None);
    ensure_vpn_linux_at(sys.path(), proc.path(), Some("wg0"), VpnPolicy::Required)
        .expect("an up pinned iface carrying the active egress routes passes the gate");
}

#[test]
fn served_vpn_watch_recheck_fails_closed_on_a_mid_session_drop() {
    let sys = tempfile::tempdir().expect("tempdir");
    let proc = tempfile::tempdir().expect("tempdir");
    write_fake_iface(sys.path(), "tun0", Some("0x1003\n"), Some("up\n"));
    write_proc_routes(proc.path(), &v4_split_default("tun0"), None);
    let protected_tun0 = VpnProtection::Protected {
        interface: "tun0".to_string(),
    };
    let pinned = VpnWatch::new(Some("tun0"), protected_tun0.clone());
    pinned
        .recheck_linux_at(sys.path(), proc.path())
        .expect("up pinned interface carrying egress routes passes the re-check");

    write_fake_iface(sys.path(), "tun0", Some("0x90\n"), Some("down\n"));
    write_fake_iface(sys.path(), "wg0", Some("0x1003\n"), Some("up\n"));
    let err = pinned
        .recheck_linux_at(sys.path(), proc.path())
        .expect_err("down pinned interface must fail the re-check");
    assert!(
        matches!(err, Error::TorrentVpnDown { ref wanted } if wanted == "tun0"),
        "expected pinned tun0 failure, got {err:?}"
    );

    write_proc_routes(proc.path(), &v4_split_default("wg0"), None);
    VpnWatch::new(None, protected_tun0)
        .recheck_linux_at(sys.path(), proc.path())
        .expect("unpinned re-check accepts wg0 carrying the active egress routes");

    let unpinned = VpnWatch::new(
        None,
        VpnProtection::Protected {
            interface: "tun0".to_string(),
        },
    );
    write_proc_routes(
        proc.path(),
        &format!(
            "{V4_HEADER}\n{}\n{}\n",
            v4_route_line("eth0", [0, 0, 0, 0], 1, "0003", 0),
            v4_route_line("eth0", [128, 0, 0, 0], 1, "0003", 0),
        ),
        None,
    );
    write_fake_iface(sys.path(), "eth0", Some("0x1003\n"), Some("up\n"));
    let err = unpinned
        .recheck_linux_at(sys.path(), proc.path())
        .expect_err("an up tunnel that stops being the egress route must fail");
    assert!(
        matches!(err, Error::TorrentVpnNotRouted { .. }),
        "expected TorrentVpnNotRouted, got {err:?}"
    );

    let unprotected = VpnWatch::new(Some("tun0"), VpnProtection::Unprotected);
    unprotected
        .recheck_linux_at(
            &sys.path().join("missing-sys"),
            &proc.path().join("missing-proc"),
        )
        .expect("Unprotected returns Ok without probing");
    unprotected
        .recheck()
        .expect("Unprotected recheck returns Ok without probing");
}

#[test]
fn parse_windows_query_extracts_adapters_routes_and_effective_metrics() {
    let output = "\
ADAPTER|Tailscale|Up|12|25\n\
ADAPTER|Ethernet|Up|5|10\n\
ADAPTER|Wi-Fi|Disconnected|9|50\n\
ROUTE|4|0.0.0.0/1|12|100\n\
ROUTE|4|128.0.0.0/1|12|125\n\
ROUTE|4|0.0.0.0/0|5|10\n\
ROUTE|6|::/0|12|50\n";
    let snapshot = super::windows::parse_windows_query(output.as_bytes())
        .expect("valid combined adapter/route query");
    assert_eq!(snapshot.up_interfaces, names(&["Tailscale", "Ethernet"]));
    assert_eq!(snapshot.ipv4_routes.len(), 3);
    assert_eq!(snapshot.ipv4_routes[0].iface, "Tailscale");
    assert_eq!(snapshot.ipv4_routes[0].metric, 125);
    assert_eq!(snapshot.ipv4_routes[1].metric, 150);
    assert_eq!(snapshot.ipv4_routes[2].iface, "Ethernet");
    assert_eq!(snapshot.ipv4_routes[2].metric, 20);
    assert_eq!(snapshot.ipv6_routes.len(), 1);
    assert_eq!(snapshot.ipv6_routes[0].iface, "Tailscale");
    assert_eq!(snapshot.ipv6_routes[0].metric, 75);

    let status = super::routes::evaluate_routes(
        &snapshot.up_interfaces,
        None,
        &snapshot.ipv4_routes,
        &snapshot.ipv6_routes,
    );
    assert!(status.connected, "{status:?}");
    assert_eq!(status.matched_interface.as_deref(), Some("Tailscale"));
    assert_eq!(status.egress_interfaces, names(&["Tailscale"]));
}

#[test]
fn windows_route_evaluation_refuses_up_adapter_when_route_uses_physical_interface() {
    let output = "\
ADAPTER|Tailscale|Up|12|25\n\
ADAPTER|Ethernet|Up|5|10\n\
ROUTE|4|0.0.0.0/0|5|10\n";
    let snapshot = super::windows::parse_windows_query(output.as_bytes())
        .expect("valid combined adapter/route query");
    let status = super::routes::evaluate_routes(
        &snapshot.up_interfaces,
        None,
        &snapshot.ipv4_routes,
        &snapshot.ipv6_routes,
    );
    assert!(!status.connected);
    assert!(status.interface_up);
    assert_eq!(status.egress_interfaces, names(&["Ethernet"]));
    assert!(
        status
            .failure
            .as_deref()
            .is_some_and(|failure| failure.contains("Ethernet")),
        "{status:?}"
    );
}

#[test]
fn parse_windows_query_fails_closed_on_malformed_unmapped_overflow_and_truncation() {
    for (output, needle) in [
        ("", "empty"),
        ("\r\n  \n", "empty"),
        ("garbage\n", "unexpected"),
        ("ADAPTER|Tailscale|Up|12\n", "expected 4 fields"),
        ("ADAPTER||Up|12|25\n", "empty name"),
        ("ROUTE|5|0.0.0.0/0|1|0\n", "unknown route"),
        (
            "ADAPTER|Tailscale|Up|12|25\nROUTE|4|0.0.0.0/0|99|0\n",
            "unmapped ifIndex",
        ),
        (
            "ADAPTER|Tailscale|Up|12|4294967295\nROUTE|4|0.0.0.0/0|12|1\n",
            "overflow",
        ),
        (
            "ADAPTER|Tailscale|Up|12|25\nROUTE|4|0.0.0.0/33|12|0\n",
            "exceeds 32",
        ),
        (
            "ADAPTER|Tailscale|Up|12|25\nROUTE|6|::/129|12|0\n",
            "exceeds 128",
        ),
        (
            "ADAPTER|Tailscale|Up|12|25\nROUTE|4|not-a-prefix|12|0\n",
            "has no '/'",
        ),
    ] {
        let error = super::windows::parse_windows_query(output.as_bytes())
            .expect_err("malformed query output must fail closed");
        assert!(
            error.contains(needle),
            "error {error:?} must mention {needle:?}"
        );
    }

    let invalid_utf8 = [0xFF_u8, 0xFE];
    assert!(
        super::windows::parse_windows_query(&invalid_utf8)
            .expect_err("invalid UTF-8 must fail closed")
            .contains("UTF-8")
    );
    let truncated = vec![b'A'; super::windows::WINDOWS_QUERY_MAX_BYTES + 1];
    assert!(
        super::windows::parse_windows_query(&truncated)
            .expect_err("truncated output must fail closed")
            .contains("truncated")
    );
}

#[test]
fn wait_served_vpn_rechecks_each_tick_and_stops_on_loss_or_signal() {
    let ticks = std::cell::Cell::new(0_u32);
    let checks = std::cell::Cell::new(0_u32);
    let stopped = wait_served_vpn(
        std::time::Duration::from_millis(1),
        |_| {
            ticks.set(ticks.get() + 1);
            ticks.get() == 3
        },
        || {
            checks.set(checks.get() + 1);
            Ok(())
        },
    );
    assert!(stopped.is_ok(), "signal stop must return Ok");
    assert_eq!(
        (ticks.get(), checks.get()),
        (3, 2),
        "one re-check per timeout tick"
    );

    let ticks = std::cell::Cell::new(0_u32);
    let lost = wait_served_vpn(
        std::time::Duration::from_millis(1),
        |_| {
            ticks.set(ticks.get() + 1);
            false
        },
        || {
            if ticks.get() == 2 {
                Err(Error::TorrentVpnDown {
                    wanted: "tun0".to_string(),
                })
            } else {
                Ok(())
            }
        },
    )
    .expect_err("required VPN loss must end the wait");
    assert!(
        matches!(lost, Error::TorrentVpnDown { ref wanted } if wanted == "tun0"),
        "expected TorrentVpnDown, got {lost:?}"
    );
    assert_eq!(ticks.get(), 2, "wait stops on the first failed re-check");
}
