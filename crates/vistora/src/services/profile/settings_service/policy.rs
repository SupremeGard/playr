//! Manual and automatic torrent-start VPN policy mapping.

use playr::backend::download::VpnPolicy;

/// Why a torrent operation is starting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TorrentStartIntent {
    /// Direct user action; may opt in when the profile allows torrents without VPN.
    Manual,
    /// Unattended start; always requires a detected VPN.
    Automatic,
}

/// Map the profile setting and start intent to the engine VPN policy.
#[must_use]
pub(crate) const fn torrent_vpn_policy(
    allow_torrents_without_vpn: bool,
    intent: TorrentStartIntent,
) -> VpnPolicy {
    match (intent, allow_torrents_without_vpn) {
        (TorrentStartIntent::Manual, true) => VpnPolicy::AllowNoVpn,
        (TorrentStartIntent::Manual | TorrentStartIntent::Automatic, _) => VpnPolicy::Required,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_starts_always_require_vpn() {
        for allow in [false, true] {
            assert_eq!(
                torrent_vpn_policy(allow, TorrentStartIntent::Automatic),
                VpnPolicy::Required,
                "automatic start must require VPN with allow={allow}"
            );
        }
    }

    #[test]
    fn manual_starts_allow_no_vpn_only_when_profile_opts_in() {
        assert_eq!(
            torrent_vpn_policy(false, TorrentStartIntent::Manual),
            VpnPolicy::Required
        );
        assert_eq!(
            torrent_vpn_policy(true, TorrentStartIntent::Manual),
            VpnPolicy::AllowNoVpn
        );
    }
}
