use playr::backend::download::{SeedingPolicy, VpnPolicy};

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

#[must_use]
pub(crate) const fn next_seeding_policy(policy: SeedingPolicy) -> SeedingPolicy {
    match policy {
        SeedingPolicy::Ask => SeedingPolicy::Seed,
        SeedingPolicy::Seed => SeedingPolicy::Stop,
        SeedingPolicy::Stop => SeedingPolicy::Ask,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeding_policy_cycles_ask_seed_stop() {
        let mut policy = SeedingPolicy::Ask;
        for expected in [SeedingPolicy::Seed, SeedingPolicy::Stop, SeedingPolicy::Ask] {
            policy = next_seeding_policy(policy);
            assert_eq!(policy, expected);
        }
    }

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
