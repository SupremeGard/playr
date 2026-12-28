use std::path::Path;

use crate::error::{Error, Result};
use tracing::warn;

#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(any(target_os = "linux", target_os = "windows", test))]
mod routes;
#[cfg(any(target_os = "windows", test))]
mod windows;

/// Policy for requiring a VPN interface before torrent traffic.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum VpnPolicy {
    /// Require a VPN interface.
    #[default]
    Required,
    /// Allow torrent traffic without a VPN interface.
    AllowAbsent,
}

const DEFAULT_VPN_IFACES: &[&str] = &["tun0", "tun1", "wg0", "wg1", "tailscale0"];

/// Snapshot of the torrent VPN gate's active-route verification.
///
/// `connected` is true only when every evaluated active egress route exits
/// through the same up interface whose name matches the pinned interface or
/// the default VPN name rules. Interface presence alone never sets `connected`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VpnGateStatus {
    /// Whether every active egress route uses one matching up VPN interface.
    pub connected: bool,
    /// Verified VPN interface carrying all active egress routes when connected.
    pub matched_interface: Option<String>,
    /// Distinct interfaces selected by evaluated active routes, sorted for diagnostics.
    pub egress_interfaces: Vec<String>,
    /// Whether any up interface matches the pinned interface or default VPN names.
    pub interface_up: bool,
    /// Whether the platform probe itself failed (unreadable system data,
    /// query failure, or unsupported platform), rather than a completed
    /// probe finding no matching interface or an unverified route.
    pub probe_failed: bool,
    /// Honest reason when the gate is disconnected or route verification failed.
    pub failure: Option<String>,
}

impl VpnGateStatus {
    fn disconnected(failure: String, interface_up: bool, egress_interfaces: Vec<String>) -> Self {
        Self::disconnected_with(failure, interface_up, egress_interfaces, false)
    }

    fn probe_failure(failure: String, interface_up: bool, egress_interfaces: Vec<String>) -> Self {
        Self::disconnected_with(failure, interface_up, egress_interfaces, true)
    }

    fn disconnected_with(
        failure: String,
        interface_up: bool,
        mut egress_interfaces: Vec<String>,
        probe_failed: bool,
    ) -> Self {
        egress_interfaces.sort_unstable();
        egress_interfaces.dedup();
        Self {
            connected: false,
            matched_interface: None,
            egress_interfaces,
            interface_up,
            probe_failed,
            failure: Some(failure),
        }
    }
}

/// Whether `ifaces` contains a name matching the VPN interface rules.
///
/// This is diagnostic name matching only, not the torrent gate; the gate uses
/// [`vpn_gate_status`] to verify active egress routes through a matching up
/// interface.
#[must_use]
pub fn vpn_present(ifaces: &[String], wanted: Option<&str>) -> bool {
    ifaces.iter().any(|iface| vpn_name_matches(iface, wanted))
}

pub(super) fn vpn_name_matches(iface: &str, wanted: Option<&str>) -> bool {
    if let Some(wanted) = wanted {
        return wanted_matches(iface, wanted);
    }
    DEFAULT_VPN_IFACES.contains(&iface)
        || numbered_tunnel(iface, "tun")
        || numbered_tunnel(iface, "wg")
        || known_desktop_vpn(iface)
}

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
        "tailscale",
    ];
    let compact = compact_name(iface);
    MARKERS.iter().any(|marker| compact.contains(marker))
}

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

#[cfg(any(target_os = "linux", test))]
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

#[cfg(any(target_os = "linux", test))]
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

#[cfg(any(target_os = "linux", test))]
fn iface_is_up_at(root: &Path, name: &str) -> bool {
    let dir = root.join(name);
    let flags = std::fs::read_to_string(dir.join("flags")).ok();
    let operstate = std::fs::read_to_string(dir.join("operstate")).ok();
    iface_up_from(flags.as_deref(), operstate.as_deref())
}

#[cfg(any(target_os = "linux", test))]
fn list_up_interfaces_at(root: &Path) -> Vec<String> {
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

#[cfg(test)]
fn vpn_present_linux_at(root: &Path, wanted: Option<&str>) -> bool {
    vpn_present(&list_up_interfaces_at(root), wanted)
}

#[must_use]
/// List network interfaces that are currently up.
pub fn list_interfaces() -> Vec<String> {
    #[cfg(target_os = "linux")]
    {
        list_up_interfaces_at(Path::new("/sys/class/net"))
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;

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

#[must_use]
#[cfg(any(target_os = "windows", test))]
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

/// Inspect active egress routes and report whether the VPN gate is protected.
///
/// `connected` is true only when every evaluated active egress route uses one
/// up interface whose name matches `wanted` (or the default VPN name rules).
/// Platform probe failures and unverifiable routes fail closed with `failure`
/// populated and `connected` false; `probe_failed` distinguishes probe, query,
/// and parse failures from a completed route evaluation.
#[must_use]
pub fn vpn_gate_status(wanted: Option<&str>) -> VpnGateStatus {
    #[cfg(target_os = "linux")]
    {
        linux::gate_status_at(Path::new("/sys/class/net"), Path::new("/proc"), wanted)
    }
    #[cfg(target_os = "windows")]
    {
        windows::gate_status(wanted)
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = wanted;
        VpnGateStatus::probe_failure(
            "route verification not implemented on this platform".to_string(),
            false,
            Vec::new(),
        )
    }
}

/// Enforce the VPN gate for torrent traffic.
///
/// # Errors
///
/// Returns [`Error::TorrentVpnDown`] when the VPN probe completed and no
/// matching VPN interface is up, or [`Error::TorrentVpnNotRouted`] when a
/// matching interface is up or the VPN probe itself failed, preserving the
/// verification failure detail.
pub fn ensure_vpn(wanted: Option<&str>, policy: VpnPolicy) -> Result<()> {
    #[cfg(all(test, feature = "embedded-torrent"))]
    if let Some(status) = test_override::status() {
        return ensure_vpn_with(wanted, policy, || status);
    }
    ensure_vpn_with(wanted, policy, || vpn_gate_status(wanted))
}

fn ensure_vpn_with(
    wanted: Option<&str>,
    policy: VpnPolicy,
    status: impl FnOnce() -> VpnGateStatus,
) -> Result<()> {
    if matches!(policy, VpnPolicy::AllowAbsent) {
        warn!("--allow-no-vpn given: starting torrent traffic without a VPN interface check");
        return Ok(());
    }
    let status = status();
    if status.connected {
        return Ok(());
    }
    if status.interface_up || status.probe_failed {
        return Err(Error::TorrentVpnNotRouted {
            detail: status.failure.unwrap_or_else(|| {
                "active traffic is not verifiably routed through a VPN interface".to_string()
            }),
        });
    }
    Err(Error::TorrentVpnDown {
        wanted: wanted.map_or_else(
            || "tun/wg/tailscale/desktop-VPN".to_string(),
            ToOwned::to_owned,
        ),
    })
}

#[cfg(test)]
fn ensure_vpn_linux_at(
    root: &Path,
    proc_root: &Path,
    wanted: Option<&str>,
    policy: VpnPolicy,
) -> Result<()> {
    ensure_vpn_with(wanted, policy, || {
        linux::gate_status_at(root, proc_root, wanted)
    })
}

/// Interval between VPN rechecks while serving a torrent.
pub const SERVED_VPN_RECHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);

/// Recheck the VPN on each interval tick until the wait predicate completes.
///
/// # Errors
///
/// Propagates the error from `recheck`.
pub fn wait_served_vpn(
    interval: std::time::Duration,
    mut wait_tick: impl FnMut(std::time::Duration) -> bool,
    mut recheck: impl FnMut() -> Result<()>,
) -> Result<()> {
    while !wait_tick(interval) {
        recheck()?;
    }
    Ok(())
}

#[cfg(any(feature = "embedded-torrent", test))]
pub(crate) struct VpnWatch {
    iface: Option<String>,
    policy: VpnPolicy,
}

#[cfg(any(feature = "embedded-torrent", test))]
impl VpnWatch {
    pub(crate) fn new(iface: Option<&str>, policy: VpnPolicy) -> Self {
        Self {
            iface: iface.map(ToOwned::to_owned),
            policy,
        }
    }

    pub(crate) fn recheck(&self) -> Result<()> {
        if matches!(self.policy, VpnPolicy::AllowAbsent) {
            return Ok(());
        }
        ensure_vpn(self.iface.as_deref(), self.policy)
    }

    #[cfg(test)]
    fn recheck_linux_at(&self, root: &Path, proc_root: &Path) -> Result<()> {
        if matches!(self.policy, VpnPolicy::AllowAbsent) {
            return Ok(());
        }
        ensure_vpn_linux_at(root, proc_root, self.iface.as_deref(), self.policy)
    }
}

#[cfg(all(test, feature = "embedded-torrent"))]
mod test_override {
    use super::VpnGateStatus;
    use std::sync::{Mutex, MutexGuard, PoisonError};

    static SERIAL: Mutex<()> = Mutex::new(());
    static STATUS: Mutex<Option<VpnGateStatus>> = Mutex::new(None);

    /// Serialized test-only VPN gate override, cleared when the guard drops.
    pub(crate) struct TestVpnGate {
        _serial: MutexGuard<'static, ()>,
        status: &'static Mutex<Option<VpnGateStatus>>,
    }

    impl TestVpnGate {
        pub(crate) fn connected() -> Self {
            let serial = lock(&SERIAL);
            let status = &STATUS;
            *lock(status) = Some(connected_status());
            Self {
                _serial: serial,
                status,
            }
        }

        pub(crate) fn set_disconnected(&self) {
            *lock(self.status) = Some(disconnected_status());
        }
    }

    impl Drop for TestVpnGate {
        fn drop(&mut self) {
            *lock(self.status) = None;
        }
    }

    pub(super) fn status() -> Option<VpnGateStatus> {
        lock(&STATUS).clone()
    }

    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn connected_status() -> VpnGateStatus {
        VpnGateStatus {
            connected: true,
            matched_interface: Some("tun0".to_string()),
            egress_interfaces: vec!["tun0".to_string()],
            interface_up: true,
            probe_failed: false,
            failure: None,
        }
    }

    fn disconnected_status() -> VpnGateStatus {
        VpnGateStatus {
            connected: false,
            matched_interface: None,
            egress_interfaces: vec!["eth0".to_string()],
            interface_up: false,
            probe_failed: false,
            failure: Some("no matching VPN interface is up".to_string()),
        }
    }
}

#[cfg(all(test, feature = "embedded-torrent"))]
pub(crate) use test_override::TestVpnGate;

#[cfg(test)]
mod tests;
