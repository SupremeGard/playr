#[cfg(any(target_os = "linux", test))]
use std::path::Path;

use crate::error::{Error, Result};

#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(any(target_os = "linux", target_os = "windows", test))]
mod routes;
#[cfg(any(target_os = "windows", test))]
mod windows;

/// Policy for requiring a VPN detected before torrent traffic.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum VpnPolicy {
    /// Require a VPN detected before any torrent traffic starts (fail closed).
    #[default]
    Required,
    /// Permit a direct manual start when no VPN is detected.
    ///
    /// Only direct user actions may choose this policy. Automatic resume,
    /// seeding, next-episode, and other unattended callers must use
    /// [`VpnPolicy::Required`].
    AllowNoVpn,
}

/// Resolved VPN state for one torrent session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VpnProtection {
    /// The gate verified active egress routes through the named VPN interface.
    Protected {
        /// Verified VPN interface carrying active egress routes.
        interface: String,
    },
    /// A direct manual opt-in started this session without a detected VPN.
    Unprotected,
}

/// Warning printed when a manual opt-in starts unprotected torrent traffic.
pub(crate) const ALLOW_NO_VPN_WARNING: &str = "playr: warning: --allow-no-vpn allows torrent traffic without a VPN detected. Other people in the torrent can see your IP address.";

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
    #[cfg(any(target_os = "linux", target_os = "windows", test))]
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

/// Inspect active egress routes and report whether the VPN gate detected a VPN.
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

/// Resolve the VPN protection one torrent session starts with in one probe.
///
/// A connected gate resolves [`VpnProtection::Protected`] for both policies.
/// Under [`VpnPolicy::Required`], a missing or failed VPN fails closed with the
/// gate error. Under [`VpnPolicy::AllowNoVpn`], a missing or failed VPN
/// resolves [`VpnProtection::Unprotected`] for a direct manual start and prints
/// an IP-exposure warning.
///
/// # Errors
///
/// Returns [`Error::TorrentVpnDown`] when the VPN probe completed and no
/// matching VPN interface is up, or [`Error::TorrentVpnNotRouted`] when a
/// matching interface is up or the VPN probe itself failed, preserving the
/// verification failure detail.
pub fn resolve_vpn_protection(wanted: Option<&str>, policy: VpnPolicy) -> Result<VpnProtection> {
    #[cfg(all(test, feature = "embedded-torrent"))]
    if let Some(status) = test_override::status() {
        return finish_vpn_resolution(wanted, policy, status);
    }
    finish_vpn_resolution(wanted, policy, vpn_gate_status(wanted))
}

fn finish_vpn_resolution(
    wanted: Option<&str>,
    policy: VpnPolicy,
    status: VpnGateStatus,
) -> Result<VpnProtection> {
    let protection = resolve_vpn_protection_from_status(wanted, policy, status)?;
    if matches!(protection, VpnProtection::Unprotected) {
        eprintln!("{ALLOW_NO_VPN_WARNING}");
    }
    Ok(protection)
}

fn resolve_vpn_protection_from_status(
    wanted: Option<&str>,
    policy: VpnPolicy,
    status: VpnGateStatus,
) -> Result<VpnProtection> {
    if status.connected {
        return status.matched_interface.map_or_else(
            || {
                Err(Error::TorrentVpnNotRouted {
                    detail: "VPN gate reported connected without a matched interface".to_string(),
                })
            },
            |interface| Ok(VpnProtection::Protected { interface }),
        );
    }
    if matches!(policy, VpnPolicy::AllowNoVpn) {
        return Ok(VpnProtection::Unprotected);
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

/// Enforce the VPN gate for torrent traffic.
///
/// # Errors
///
/// Returns [`Error::TorrentVpnDown`] when the VPN probe completed and no
/// matching VPN interface is up, or [`Error::TorrentVpnNotRouted`] when a
/// matching interface is up or the VPN probe itself failed, preserving the
/// verification failure detail.
pub fn ensure_vpn(wanted: Option<&str>, policy: VpnPolicy) -> Result<()> {
    resolve_vpn_protection(wanted, policy).map(|_| ())
}

#[cfg(test)]
fn ensure_vpn_with(
    wanted: Option<&str>,
    policy: VpnPolicy,
    status: impl FnOnce() -> VpnGateStatus,
) -> Result<()> {
    resolve_vpn_protection_from_status(wanted, policy, status()).map(|_| ())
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
    protection: VpnProtection,
    #[cfg(all(test, feature = "embedded-torrent"))]
    test_status: Option<std::sync::Arc<std::sync::Mutex<VpnGateStatus>>>,
}

#[cfg(any(feature = "embedded-torrent", test))]
impl VpnWatch {
    pub(crate) fn new(iface: Option<&str>, protection: VpnProtection) -> Self {
        Self {
            iface: iface.map(ToOwned::to_owned),
            protection,
            #[cfg(all(test, feature = "embedded-torrent"))]
            test_status: test_override::handle(),
        }
    }

    pub(crate) fn recheck(&self) -> Result<()> {
        if matches!(self.protection, VpnProtection::Unprotected) {
            return Ok(());
        }
        #[cfg(all(test, feature = "embedded-torrent"))]
        if let Some(status) = &self.test_status {
            return resolve_vpn_protection_from_status(
                self.iface.as_deref(),
                VpnPolicy::Required,
                test_override::snapshot(status),
            )
            .map(|_| ());
        }
        ensure_vpn(self.iface.as_deref(), VpnPolicy::Required)
    }

    #[cfg(all(feature = "embedded-torrent", any(feature = "frontend-api", test)))]
    pub(crate) fn recheck_due(&self, last_recheck: &mut std::time::Instant) -> Option<Error> {
        if matches!(self.protection, VpnProtection::Unprotected)
            || last_recheck.elapsed() < SERVED_VPN_RECHECK_INTERVAL
        {
            return None;
        }
        *last_recheck = std::time::Instant::now();
        self.recheck().err()
    }

    #[cfg(test)]
    fn recheck_linux_at(&self, root: &Path, proc_root: &Path) -> Result<()> {
        if matches!(self.protection, VpnProtection::Unprotected) {
            return Ok(());
        }
        ensure_vpn_linux_at(root, proc_root, self.iface.as_deref(), VpnPolicy::Required)
    }
}

#[cfg(all(test, feature = "embedded-torrent"))]
mod test_override {
    use super::VpnGateStatus;
    use std::cell::RefCell;
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    static SERIAL: Mutex<()> = Mutex::new(());
    thread_local! {
        static ACTIVE: RefCell<Option<Arc<Mutex<VpnGateStatus>>>> = const { RefCell::new(None) };
    }

    /// Serialized test-only VPN gate override, cleared when the guard drops.
    pub(crate) struct TestVpnGate {
        _serial: MutexGuard<'static, ()>,
        status: Arc<Mutex<VpnGateStatus>>,
    }

    /// Thread-scoped handle that installs a test gate override on another thread.
    #[cfg(unix)]
    #[derive(Clone)]
    pub(crate) struct TestVpnThread {
        status: Arc<Mutex<VpnGateStatus>>,
    }

    #[cfg(unix)]
    impl TestVpnThread {
        pub(crate) fn enter(&self) {
            ACTIVE.with(|active| {
                *active.borrow_mut() = Some(Arc::clone(&self.status));
            });
        }
    }

    impl TestVpnGate {
        fn install(status: VpnGateStatus) -> Self {
            let serial = lock(&SERIAL);
            let status = Arc::new(Mutex::new(status));
            ACTIVE.with(|active| {
                *active.borrow_mut() = Some(Arc::clone(&status));
            });
            Self {
                _serial: serial,
                status,
            }
        }

        #[cfg(unix)]
        pub(crate) fn thread(&self) -> TestVpnThread {
            TestVpnThread {
                status: Arc::clone(&self.status),
            }
        }

        pub(crate) fn connected() -> Self {
            Self::install(connected_status())
        }

        pub(crate) fn disconnected() -> Self {
            Self::install(disconnected_status())
        }

        pub(crate) fn probe_failure() -> Self {
            Self::install(probe_failure_status())
        }

        pub(crate) fn set_connected(&self) {
            self.set(connected_status());
        }

        pub(crate) fn set_disconnected(&self) {
            self.set(disconnected_status());
        }

        pub(crate) fn set_probe_failure(&self) {
            self.set(probe_failure_status());
        }

        fn set(&self, status: VpnGateStatus) {
            *lock(&self.status) = status;
        }
    }

    impl Drop for TestVpnGate {
        fn drop(&mut self) {
            ACTIVE.with(|active| {
                *active.borrow_mut() = None;
            });
        }
    }

    pub(super) fn status() -> Option<VpnGateStatus> {
        handle().map(|status| snapshot(&status))
    }

    pub(super) fn handle() -> Option<Arc<Mutex<VpnGateStatus>>> {
        ACTIVE.with(|active| active.borrow().clone())
    }

    pub(super) fn snapshot(status: &Mutex<VpnGateStatus>) -> VpnGateStatus {
        lock(status).clone()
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

    fn probe_failure_status() -> VpnGateStatus {
        VpnGateStatus {
            connected: false,
            matched_interface: None,
            egress_interfaces: Vec::new(),
            interface_up: false,
            probe_failed: true,
            failure: Some("test VPN probe failure".to_string()),
        }
    }
}

#[cfg(all(test, feature = "embedded-torrent"))]
pub(crate) use test_override::TestVpnGate;

#[cfg(test)]
mod tests;
