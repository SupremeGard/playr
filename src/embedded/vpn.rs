//! Fail-closed VPN gate and interface probing for torrent traffic.
//!
//! Every engine entry point checks this gate before adding a torrent.
//! Linux reads `/sys/class/net` and requires a matching interface to be
//! up; Windows enumerates adapters via PowerShell and keeps only Up
//! ones; other platforms fail closed. See [`ensure_vpn`].

use crate::error::{Error, Result};
use tracing::warn;

/// Whether torrent traffic requires a VPN interface or may proceed
/// without one: the semantic replacement for an `allow_no_vpn`
/// boolean. Fail-closed by construction — [`VpnPolicy::Required`] is
/// the default, and only an explicit [`VpnPolicy::AllowAbsent`]
/// bypasses the gate (with a warning).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum VpnPolicy {
    /// Fail-closed: refuse unless a matching VPN interface is up.
    #[default]
    Required,
    /// Explicit opt-in (`--allow-no-vpn`): proceed with no VPN check.
    AllowAbsent,
}

/// Interfaces that count as "a VPN is up" when no name is configured.
const DEFAULT_VPN_IFACES: &[&str] = &["tun0", "tun1", "wg0", "wg1", "tailscale0"];

/// Whether a VPN interface is present among `ifaces`.
///
/// A configured `wanted` name wins and must satisfy
/// [`wanted_matches`] (see there for the tightened pinned rule);
/// otherwise any of the usual tunnel names (`tun0`/`tun1`, `wg0`/`wg1`,
/// `tailscale0`, and numbered `tun<N>`/`wg<N>` beyond those) counts,
/// as does a known desktop-VPN adapter name (see
/// [`known_desktop_vpn`]) at any vendor spelling — e.g. Surfshark's
/// `OpenVPN Data Channel Offload for Surfshark` when it is Up.
#[must_use]
pub(crate) fn vpn_present(ifaces: &[String], wanted: Option<&str>) -> bool {
    if let Some(wanted) = wanted {
        return ifaces.iter().any(|iface| wanted_matches(iface, wanted));
    }
    ifaces.iter().any(|iface| {
        DEFAULT_VPN_IFACES.contains(&iface.as_str())
            || numbered_tunnel(iface, "tun")
            || numbered_tunnel(iface, "wg")
            || known_desktop_vpn(iface)
    })
}

/// Whether an adapter *name* belongs to a known desktop VPN product
/// (Surfshark, NordVPN/NordLynx, Mullvad, ProtonVPN, ExpressVPN,
/// WireGuard, OpenVPN, …). Matching is on the compacted lowercase
/// alphanumeric name, so spacing/punctuation variants all count
/// (`WireGuard Tunnel`, `Proton VPN`, `OpenVPN Data Channel Offload
/// for Surfshark`). This is still a *name* heuristic like the
/// `tun*`/`wg*` defaults; on Windows it is paired with the Up-only
/// enumeration in [`list_interfaces`], so a disconnected vendor
/// adapter (which Windows keeps listed) does not satisfy the gate.
fn known_desktop_vpn(iface: &str) -> bool {
    const MARKERS: &[&str] = &[
        "surfshark",
        "nordlynx",
        "nordvpn",
        "mullvad",
        "protonvpn",
        "expressvpn",
        "strongvpn",
        "tunnelbear",
        "vyprvpn",
        "privateinternetaccess",
        "purevpn",
        "windscribe",
        "fastestvpn",
        "privadovpn",
        "openvpn",
        "wireguard",
    ];
    let compact = compact_name(iface);
    MARKERS.iter().any(|marker| compact.contains(marker))
}

/// Whether `iface` satisfies a configured (pinned) `wanted` name.
///
/// Tightened rule (#15): exact match wins, then case-insensitive
/// equality, then *compact* equality (lowercase alphanumeric only, so
/// casing/spacing/punctuation variants of the full name match at any
/// length). Failing that, spaceless prefix/suffix containment counts
/// only when the compact pin is at least 3 bytes long — so
/// `surfshark` matches the `SurfsharkWireGuard` adapter Windows
/// actually creates, and `nordlynx`/`wg0` pins keep working, but a
/// short pin such as `wg` cannot be satisfied by `wg0`. There is no
/// reverse containment (the iface compact *inside* the pin) and no
/// mid-name containment, so a typo'd pin such as `wg0garbage` is not
/// silently satisfied by `wg0`. An empty/whitespace pin never matches
/// (unpinned is `None` at this layer; blank settings are normalised
/// to `None` by callers). The unpinned default matching in
/// [`vpn_present`] is unaffected.
fn wanted_matches(iface: &str, wanted: &str) -> bool {
    let wanted = wanted.trim();
    if wanted.is_empty() {
        return false;
    }
    if iface == wanted || iface.eq_ignore_ascii_case(wanted) {
        return true;
    }
    let iface_compact = compact_name(iface);
    let wanted_compact = compact_name(wanted);
    !wanted_compact.is_empty()
        && (iface_compact == wanted_compact
            || (wanted_compact.len() >= 3
                && (iface_compact.starts_with(&wanted_compact)
                    || iface_compact.ends_with(&wanted_compact))))
}

/// Lowercase alphanumeric-only form of an interface name, for
/// spelling-insensitive matching (`WireGuard Tunnel` -> `wireguardtunnel`).
fn compact_name(name: &str) -> String {
    name.chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn numbered_tunnel(iface: &str, prefix: &str) -> bool {
    iface
        .strip_prefix(prefix)
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

/// Parse a Linux sysfs `flags` value (`0x1003\n`) and report whether
/// `IFF_UP` (0x1) is set. Returns `None` for empty, non-hex, or
/// overflowing input so callers can fail closed.
#[cfg_attr(
    not(any(target_os = "linux", test)),
    allow(
        dead_code,
        reason = "only the Linux sysfs enumeration path (and unit tests) call this; the Windows enumeration path does not"
    )
)]
fn parse_flags_up(flags: &str) -> Option<bool> {
    let trimmed = flags.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if hex.is_empty() {
        return None;
    }
    u32::from_str_radix(hex, 16)
        .ok()
        .map(|value| value & 0x1 != 0)
}

/// Whether an interface is up from its sysfs `flags`/`operstate`
/// contents. An explicit `operstate` of `up`/`down` wins; any other
/// value (`unknown` is common for tunnels, also blank/missing) falls
/// back to the `IFF_UP` flags bit. Both missing or unparseable fails
/// closed (`false`).
#[cfg_attr(
    not(any(target_os = "linux", test)),
    allow(
        dead_code,
        reason = "only the Linux sysfs enumeration path (and unit tests) call this; the Windows enumeration path does not"
    )
)]
fn iface_up_from(flags: Option<&str>, operstate: Option<&str>) -> bool {
    if let Some(operstate) = operstate {
        let operstate = operstate.trim();
        if operstate.eq_ignore_ascii_case("up") {
            return true;
        }
        if operstate.eq_ignore_ascii_case("down") {
            return false;
        }
    }
    flags.and_then(parse_flags_up).unwrap_or(false)
}

/// Whether the interface `name` under sysfs `root` is up. Unreadable
/// `flags`/`operstate` for the matched interface fails closed.
#[cfg(any(target_os = "linux", test))]
fn iface_is_up_at(root: &std::path::Path, name: &str) -> bool {
    let dir = root.join(name);
    let flags = std::fs::read_to_string(dir.join("flags")).ok();
    let operstate = std::fs::read_to_string(dir.join("operstate")).ok();
    iface_up_from(flags.as_deref(), operstate.as_deref())
}

/// Names of the up interfaces under sysfs `root` (the `/sys/class/net`
/// seam behind [`list_interfaces`], parameterised for tests).
#[cfg(any(target_os = "linux", test))]
fn list_up_interfaces_at(root: &std::path::Path) -> Vec<String> {
    match std::fs::read_dir(root) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                iface_is_up_at(root, &name).then_some(name)
            })
            .collect(),
        Err(error) => {
            tracing::debug!(%error, root = %root.display(), "could not list interfaces; assuming no VPN interface is up");
            Vec::new()
        }
    }
}

/// The Linux VPN gate against a sysfs `root`: a matching interface
/// counts only when it is up (see [`iface_up_from`]).
#[cfg(any(target_os = "linux", test))]
fn vpn_present_linux_at(root: &std::path::Path, wanted: Option<&str>) -> bool {
    vpn_present(&list_up_interfaces_at(root), wanted)
}

/// Names of the up network interfaces on this machine.
///
/// Linux reads `/sys/class/net` and keeps only interfaces that are up
/// (sysfs `operstate`, falling back to the `IFF_UP` flags bit; a
/// present-but-down `tun0` must not satisfy the gate, issue #12);
/// Windows enumerates adapters with their status via PowerShell
/// (`Get-NetAdapter -IncludeHidden`) and keeps only `Up` ones
/// (disconnected desktop-VPN adapters remain listed by Windows and
/// must not satisfy the gate); other platforms have no enumeration
/// and return an empty list. Desktop-VPN adapter names are recognised
/// by [`vpn_present`] when Up, and a specific interface can always be
/// configured as `wanted`; the gate semantics are unchanged (an empty
/// or unmatched list fails closed).
#[must_use]
#[cfg_attr(
    not(any(target_os = "linux", target_os = "windows")),
    allow(
        clippy::missing_const_for_fn,
        reason = "the remaining-platform body is a trivial empty-Vec stub (plus a debug note); the Linux body reads /sys/class/net and the Windows body enumerates adapters via PowerShell"
    )
)]
pub(crate) fn list_interfaces() -> Vec<String> {
    #[cfg(target_os = "linux")]
    {
        list_up_interfaces_at(std::path::Path::new("/sys/class/net"))
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;

        // CREATE_NO_WINDOW: never flash a PowerShell console window.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = std::process::Command::new("powershell");
        command
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Get-NetAdapter -IncludeHidden | ForEach-Object { \"$($_.Name)|$($_.Status)\" }",
            ])
            .creation_flags(CREATE_NO_WINDOW);
        let bounds = crate::subprocess::Bounds::deadline(
            std::time::Duration::from_secs(10),
            crate::subprocess::Capture::Head(256 * 1024),
            crate::subprocess::Capture::Discard,
        );
        match crate::subprocess::run(&mut command, bounds) {
            Ok(output) if output.status.success() => {
                let text = String::from_utf8_lossy(&output.stdout);
                parse_adapter_names(&text)
            }
            Ok(output) => {
                tracing::debug!(status = %output.status, "powershell adapter enumeration failed; assuming no VPN interface");
                Vec::new()
            }
            Err(error) => {
                tracing::debug!(%error, "could not run powershell to list adapters; assuming no VPN interface");
                Vec::new()
            }
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        tracing::debug!(
            "interface enumeration is not implemented on this platform; assuming no VPN interface"
        );
        Vec::new()
    }
}

/// Parse adapter names from `Get-NetAdapter` output lines formatted
/// `Name|Status`: only adapters whose status is `Up` are kept (a
/// disconnected desktop-VPN TAP/Wintun adapter must not satisfy the
/// gate). Bare names without a `|` are kept for compatibility. Blank
/// lines skipped; duplicates dropped after first occurrence.
#[must_use]
#[cfg_attr(
    not(target_os = "windows"),
    allow(
        dead_code,
        reason = "only the Windows enumeration path calls this outside tests; on other platforms it is exercised by the unit tests"
    )
)]
fn parse_adapter_names(output: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for line in output.lines() {
        let (name, status) = match line.trim().rsplit_once('|') {
            Some((name, status)) => (name.trim(), Some(status.trim())),
            None => (line.trim(), None),
        };
        let is_up = status.is_none_or(|status| status.eq_ignore_ascii_case("up"));
        if is_up && !name.is_empty() && !names.iter().any(|seen| seen.as_str() == name) {
            names.push(name.to_string());
        }
    }
    names
}

/// The fail-closed VPN gate: refuse to add any torrent unless a VPN
/// interface is up, unless the caller explicitly bypassed it. On
/// Linux the matching interface must be up per sysfs (see
/// [`iface_up_from`]); Windows enumeration already keeps only Up
/// adapters; other platforms enumerate nothing and fail closed. This
/// is a startup check only: there is no mid-stream re-check and no
/// route-metric check, and pinned librqbit 8.1.1 offers no interface
/// binding to pin traffic to the tunnel (see the session site). The
/// engine entry points enforce this themselves at the top of
/// `start_embedded` (issue #16), so callers need not pre-check —
/// production callers keep their pre-check for earlier, clearer
/// failure, and the double check is a cheap interface read.
///
/// # Errors
///
/// Returns [`Error::TorrentVpnDown`] (a usage error: no copy can work,
/// so `find` treats it as fatal rather than trying the next hit).
pub(crate) fn ensure_vpn(wanted: Option<&str>, policy: VpnPolicy) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        ensure_vpn_linux_at(std::path::Path::new("/sys/class/net"), wanted, policy)
    }
    #[cfg(not(target_os = "linux"))]
    {
        ensure_vpn_with_present(wanted, policy, vpn_present(&list_interfaces(), wanted))
    }
}

/// The VPN gate decision given whether a matching interface is
/// present: the explicit [`VpnPolicy::AllowAbsent`] opt-in bypasses
/// (with a warning), a present interface passes, and anything else fails
/// closed with [`Error::TorrentVpnDown`]. Split from [`ensure_vpn`]
/// so the engine entry points and their tests share one decision.
fn ensure_vpn_with_present(wanted: Option<&str>, policy: VpnPolicy, present: bool) -> Result<()> {
    if matches!(policy, VpnPolicy::AllowAbsent) {
        warn!("--allow-no-vpn given: starting torrent traffic without a VPN interface check");
        return Ok(());
    }
    if present {
        Ok(())
    } else {
        Err(Error::TorrentVpnDown {
            wanted: wanted.map_or_else(
                || "tun/wg/tailscale/desktop-VPN".to_string(),
                ToOwned::to_owned,
            ),
        })
    }
}

/// The Linux VPN gate against a sysfs `root`: the test seam behind
/// [`ensure_vpn`] (mirroring [`vpn_present_linux_at`], issue #12), so
/// the engine gate can be exercised against a fake `/sys/class/net`
/// without depending on the host's real interfaces.
#[cfg(any(target_os = "linux", test))]
fn ensure_vpn_linux_at(
    root: &std::path::Path,
    wanted: Option<&str>,
    policy: VpnPolicy,
) -> Result<()> {
    ensure_vpn_with_present(wanted, policy, vpn_present_linux_at(root, wanted))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(ifaces: &[&str]) -> Vec<String> {
        ifaces.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn vpn_present_honours_a_configured_name_over_the_defaults() {
        assert!(vpn_present(&names(&["myvpn"]), Some("myvpn")));
        assert!(!vpn_present(&names(&["tun0"]), Some("myvpn")));
        assert!(!vpn_present(&names(&[]), Some("wg0")));
        // Case/spelling-insensitive: a user-typed "surfshark" must match
        // the SurfsharkWireGuard adapter Windows creates.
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
        // Tightened pinned matching (#15): a short pin must not be
        // satisfied by prefix containment, a longer pin must not be
        // satisfied by reverse containment (the iface being inside
        // the pin), and a pin occurring only mid-name must not match.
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
        // Exact compact equality always matches, whatever the length,
        // and is spelling/case/space-insensitive.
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
        // Prefix/suffix containment still matches for pins of
        // length >= 3, so vendor adapter names keep working.
        for (iface, wanted) in [
            ("NordLynx Tunnel", "nordlynx"),
            ("SurfsharkWireGuard", "surfshark"),
            ("SurfsharkWireGuard", "wireguard"),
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
        ] {
            assert!(vpn_present(&names(&[iface]), None), "{iface}");
        }
        // Generic/tunnel-sounding non-VPN adapters do not count.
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
        // Windows adapter names commonly contain spaces.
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
        // A present-but-down tun0 must not satisfy the gate (issue #12):
        // traffic would egress via eth0 instead.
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
        // operstate `unknown` (common for tunnels) falls back to flags.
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
        // No operstate file: flags alone decide.
        write_fake_iface(root.path(), "wg0", Some("0x1003\n"), None);
        assert!(vpn_present_linux_at(root.path(), None));
        assert!(!vpn_present_linux_at(root.path(), Some("tun0")));
        assert!(vpn_present_linux_at(root.path(), Some("wg0")));
        // The tightened pinned rule (#15) is not loosened by the up check.
        assert!(!vpn_present_linux_at(root.path(), Some("wg")));
    }

    #[test]
    fn engine_vpn_gate_fails_closed_when_no_vpn_is_present() {
        // `start_embedded` runs this gate before creating its session
        // or adding any torrent (issue #16), so a down/unpinned tunnel
        // must trip `TorrentVpnDown` here, at the gate helper.
        let root = tempfile::tempdir().expect("tempdir");
        write_fake_iface(root.path(), "tun0", Some("0x90\n"), Some("down\n"));
        write_fake_iface(root.path(), "eth0", Some("0x1003\n"), Some("up\n"));
        let err = ensure_vpn_linux_at(root.path(), None, VpnPolicy::Required)
            .expect_err("no up VPN iface must fail the gate");
        assert!(
            matches!(err, Error::TorrentVpnDown { .. }),
            "expected TorrentVpnDown, got {err:?}"
        );
        let err = ensure_vpn_linux_at(root.path(), Some("tun0"), VpnPolicy::Required)
            .expect_err("a pinned down iface must fail the gate");
        assert!(
            matches!(err, Error::TorrentVpnDown { ref wanted } if wanted == "tun0"),
            "expected TorrentVpnDown for tun0, got {err:?}"
        );
    }

    #[test]
    fn engine_vpn_gate_bypasses_only_with_explicit_allow_no_vpn() {
        let root = tempfile::tempdir().expect("tempdir");
        write_fake_iface(root.path(), "tun0", Some("0x90\n"), Some("down\n"));
        // Same down/absent tunnel, explicit opt-in: the loopback test
        // fixtures rely on this bypass (issue #16).
        ensure_vpn_linux_at(root.path(), None, VpnPolicy::AllowAbsent)
            .expect("AllowAbsent bypasses the gate");
        ensure_vpn_linux_at(root.path(), Some("tun0"), VpnPolicy::AllowAbsent)
            .expect("AllowAbsent bypasses even a pinned iface");
        // And an up pinned iface passes without the bypass.
        write_fake_iface(root.path(), "wg0", Some("0x1003\n"), Some("up\n"));
        ensure_vpn_linux_at(root.path(), Some("wg0"), VpnPolicy::Required)
            .expect("an up pinned iface passes the gate");
    }
}
