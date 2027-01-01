use playr::backend::download::{SeedingPolicy, VpnPolicy, VpnProtection};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TorrentStartIntent {
    Manual,
    Automatic,
}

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
pub(crate) const fn is_unprotected(protection: Option<&VpnProtection>) -> bool {
    matches!(protection, Some(VpnProtection::Unprotected))
}

#[must_use]
pub(crate) const fn must_stop_unprotected(
    protection: Option<&VpnProtection>,
    allow_torrents_without_vpn: bool,
) -> bool {
    !allow_torrents_without_vpn && is_unprotected(protection)
}

#[must_use]
pub(crate) const fn must_stop_share_start(
    protection: Option<&VpnProtection>,
    allow_torrents_without_vpn: bool,
) -> bool {
    !allow_torrents_without_vpn && !matches!(protection, Some(VpnProtection::Protected { .. }))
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

    #[test]
    fn is_unprotected_matches_only_explicit_unprotected() {
        let protected = VpnProtection::Protected {
            interface: "tun0".to_string(),
        };
        assert!(is_unprotected(Some(&VpnProtection::Unprotected)));
        assert!(!is_unprotected(Some(&protected)));
        assert!(!is_unprotected(None));
    }

    #[test]
    fn must_stop_unprotected_only_stops_unprotected_when_opt_out_off() {
        let protected = VpnProtection::Protected {
            interface: "tun0".to_string(),
        };
        assert!(!must_stop_unprotected(Some(&protected), false));
        assert!(!must_stop_unprotected(Some(&protected), true));
        assert!(must_stop_unprotected(
            Some(&VpnProtection::Unprotected),
            false
        ));
        assert!(!must_stop_unprotected(None, false));
        assert!(!must_stop_unprotected(
            Some(&VpnProtection::Unprotected),
            true
        ));
        assert!(!must_stop_unprotected(None, true));
        assert!(must_stop_share_start(
            Some(&VpnProtection::Unprotected),
            false
        ));
        assert!(must_stop_share_start(None, false));
        assert!(!must_stop_share_start(Some(&protected), false));
        assert!(!must_stop_share_start(
            Some(&VpnProtection::Unprotected),
            true
        ));
    }

    #[test]
    fn policy_matrix_covers_all_protection_and_opt_in_states() {
        let protected = VpnProtection::Protected {
            interface: "tun0".to_string(),
        };
        let unprotected = VpnProtection::Unprotected;
        let known = [
            (Some(&protected), false),
            (Some(&protected), true),
            (Some(&unprotected), false),
            (Some(&unprotected), true),
            (None, false),
            (None, true),
        ];
        for (protection, allow) in known {
            let unprotected_known = matches!(protection, Some(VpnProtection::Unprotected));
            assert_eq!(
                must_stop_unprotected(protection, allow),
                !allow && unprotected_known,
                "must_stop_unprotected({protection:?}, allow={allow})"
            );
            let protected_known = matches!(protection, Some(VpnProtection::Protected { .. }));
            assert_eq!(
                must_stop_share_start(protection, allow),
                !allow && !protected_known,
                "must_stop_share_start({protection:?}, allow={allow})"
            );
        }
        assert!(
            must_stop_share_start(None, false) && !must_stop_unprotected(None, false),
            "share start stays stricter than active and seed starts for unknown protection"
        );
    }
}
