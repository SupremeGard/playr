use super::super::VpnProtection;
use super::DownloadRuntime;

impl DownloadRuntime {
    pub(crate) fn active_vpn_protection(&self, id: &str) -> Option<VpnProtection> {
        self.lock()
            .active
            .get(id)
            .and_then(super::super::handles::ActiveHandle::vpn_protection)
    }

    pub(crate) fn seed_vpn_protection(&self, id: &str) -> Option<VpnProtection> {
        self.lock()
            .seeds
            .get(id)
            .map(super::super::handles::ShareHandle::vpn_protection)
    }

    pub(crate) fn share_vpn_protection(&self, id: &str) -> Option<VpnProtection> {
        self.lock()
            .shares
            .get(id)
            .map(super::super::handles::ShareHandle::vpn_protection)
    }

    #[cfg_attr(
        not(all(test, feature = "vistora-tests")),
        expect(
            dead_code,
            reason = "opt-out stops unprotected handles through this query; covered by unit tests"
        )
    )]
    pub(crate) fn unprotected_active_ids(&self) -> Vec<String> {
        let state = self.lock();
        state
            .active
            .iter()
            .filter(|(_, handle)| {
                matches!(handle.vpn_protection(), Some(VpnProtection::Unprotected))
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    #[cfg_attr(
        not(all(test, feature = "vistora-tests")),
        expect(
            dead_code,
            reason = "opt-out stops unprotected handles through this query; covered by unit tests"
        )
    )]
    pub(crate) fn unprotected_seed_ids(&self) -> Vec<String> {
        let state = self.lock();
        state
            .seeds
            .iter()
            .filter(|(_, handle)| matches!(handle.vpn_protection(), VpnProtection::Unprotected))
            .map(|(id, _)| id.clone())
            .collect()
    }

    #[cfg_attr(
        not(all(test, feature = "vistora-tests")),
        expect(
            dead_code,
            reason = "opt-out stops unprotected handles through this query; covered by unit tests"
        )
    )]
    pub(crate) fn unprotected_share_ids(&self) -> Vec<String> {
        let state = self.lock();
        state
            .shares
            .iter()
            .filter(|(_, handle)| matches!(handle.vpn_protection(), VpnProtection::Unprotected))
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub(crate) fn set_seed_after_complete_all(&self, keep_seeding: bool) {
        let state = self.lock();
        for handle in state.active.values() {
            let protected = matches!(
                handle.vpn_protection(),
                Some(VpnProtection::Protected { .. })
            );
            handle.set_seed_after_complete(keep_seeding && protected);
        }
    }
}
