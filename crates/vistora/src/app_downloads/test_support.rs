use std::path::PathBuf;

use crate::services::downloads_service::test_support::{
    HandleProbe, fake_active_handle, fake_active_handle_with_protection, fake_share_handle,
    fake_share_handle_with_protection,
};
use crate::services::downloads_service::{ShareHandle, VpnProtection};
use crate::services::playback_service::ServeCancel;
use crate::state::downloads_state::ShareEntry;

use super::VistoraView;

pub(crate) type ShareStartFactory = Box<dyn FnOnce() -> ShareHandle + Send + 'static>;

impl VistoraView {
    pub(crate) fn test_set_share_start(&mut self, factory: ShareStartFactory) {
        self.test_share_start = Some(factory);
    }

    pub(crate) fn test_attach_active_download(
        &mut self,
        id: &str,
        probe: HandleProbe,
        torrent: bool,
    ) {
        if torrent && matches!(probe.vpn_protection(), Some(VpnProtection::Unprotected)) {
            self.downloads_ctl
                .unprotected_entries
                .insert(id.to_string());
        }
        let _ = self
            .downloads_runtime
            .insert_active(id.to_string(), fake_active_handle(probe, torrent));
    }

    pub(crate) fn test_attach_active_download_with_protection(
        &mut self,
        id: &str,
        probe: HandleProbe,
        protection: Option<VpnProtection>,
    ) {
        if matches!(protection, Some(VpnProtection::Unprotected)) {
            self.downloads_ctl
                .unprotected_entries
                .insert(id.to_string());
        }
        let _ = self.downloads_runtime.insert_active(
            id.to_string(),
            fake_active_handle_with_protection(probe, protection),
        );
    }

    pub(crate) fn test_attach_active_seed(&mut self, id: &str, probe: HandleProbe) {
        if matches!(probe.vpn_protection(), Some(VpnProtection::Unprotected)) {
            self.downloads_ctl
                .unprotected_entries
                .insert(id.to_string());
        }
        let _ = self
            .downloads_runtime
            .insert_seed(id.to_string(), fake_share_handle(probe));
    }

    pub(crate) fn test_attach_active_seed_with_protection(
        &mut self,
        id: &str,
        probe: HandleProbe,
        protection: VpnProtection,
    ) {
        if matches!(protection, VpnProtection::Unprotected) {
            self.downloads_ctl
                .unprotected_entries
                .insert(id.to_string());
        }
        let _ = self.downloads_runtime.insert_seed(
            id.to_string(),
            fake_share_handle_with_protection(probe, protection),
        );
    }

    pub(crate) fn test_attach_share(&mut self, id: &str, probe: HandleProbe, name: &str) {
        self.test_attach_share_with_protection(
            id,
            probe,
            name,
            VpnProtection::Protected {
                interface: "tun0".to_string(),
            },
        );
    }

    pub(crate) fn test_attach_share_with_protection(
        &mut self,
        id: &str,
        probe: HandleProbe,
        name: &str,
        protection: VpnProtection,
    ) {
        let progress = probe.share_progress();
        if matches!(protection, VpnProtection::Unprotected) {
            self.downloads_ctl.unprotected_shares.insert(id.to_string());
        }

        let _ = self.downloads_runtime.insert_share(
            id.to_string(),
            fake_share_handle_with_protection(probe, protection),
        );
        let infohash = "a".repeat(40);
        self.downloads_ctl.shares.insert(
            0,
            ShareEntry {
                id: id.to_string(),
                name: name.to_string(),
                source: PathBuf::from(format!("/tmp/test-share-source-{id}")),
                infohash: infohash.clone(),
                magnet: format!("magnet:?xt=urn:btih:{infohash}"),
                progress,
            },
        );
    }

    pub(crate) fn test_insert_pending_title(&mut self, id: &str) -> ServeCancel {
        self.downloads_runtime.begin_title_resolution(id)
    }

    pub(crate) fn test_wait_for_download_jobs(&self) {
        self.downloads_runtime.test_wait_for_jobs();
    }

    pub(crate) fn test_wait_for_download_shutdown(&self) {
        self.downloads_runtime.test_wait_for_shutdown();
    }

    pub(crate) fn test_wake_download_waiters(&self) {
        self.downloads_runtime.test_wake_pending();
    }
}
