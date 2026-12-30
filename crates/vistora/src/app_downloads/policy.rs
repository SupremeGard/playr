use gpui_kit::Context;

use crate::services::settings_service::{TorrentStartIntent, VpnPolicy, VpnProtection};
use crate::state::downloads_state::{DownloadStatus, ExportTarget};
use crate::state::ui_copy::STOPPED_TORRENTS_WITHOUT_VPN;

use super::VistoraView;

#[must_use]
pub(super) const fn must_stop_unprotected(
    protection: Option<&VpnProtection>,
    allow_torrents_without_vpn: bool,
) -> bool {
    !allow_torrents_without_vpn && matches!(protection, Some(VpnProtection::Unprotected))
}

#[must_use]
pub(super) const fn must_stop_share_start(
    protection: Option<&VpnProtection>,
    allow_torrents_without_vpn: bool,
) -> bool {
    !allow_torrents_without_vpn && !matches!(protection, Some(VpnProtection::Protected { .. }))
}

impl VistoraView {
    #[must_use]
    pub(crate) const fn torrent_vpn_policy(&self, intent: TorrentStartIntent) -> VpnPolicy {
        self.settings_ctl.torrent_vpn_policy(intent)
    }

    #[cfg_attr(
        not(all(test, feature = "vistora-tests")),
        expect(
            dead_code,
            reason = "the follow-up settings UI wires this toggle; covered by unit tests"
        )
    )]
    pub(crate) fn set_allow_torrents_without_vpn(&mut self, allow: bool, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        let changed = self.settings_ctl.settings.allow_torrents_without_vpn != allow;
        self.settings_ctl.settings.allow_torrents_without_vpn = allow;
        if changed {
            self.persist_settings_quiet(cx);
        }
        if !allow {
            self.stop_unprotected_torrent_activity(cx);
        }
        cx.notify();
    }

    #[cfg_attr(
        not(all(test, feature = "vistora-tests")),
        expect(
            dead_code,
            reason = "the follow-up settings UI wires the opt-out toggle; covered by unit tests"
        )
    )]
    fn stop_unprotected_torrent_activity(&mut self, cx: &mut Context<Self>) {
        let mut downloads_changed = self.stop_unprotected_downloads();
        downloads_changed |= self.stop_unprotected_seeds();
        downloads_changed |= self.stop_unprotected_shares();
        self.downloads_ctl.unprotected_entries.clear();
        self.downloads_ctl.unprotected_shares.clear();
        self.stop_unprotected_playback_if_needed(cx);
        if downloads_changed {
            self.persist_downloads(cx);
        }
        if self.has_download_work() {
            self.ensure_download_poll(cx);
        }
        cx.notify();
    }

    #[cfg_attr(
        not(all(test, feature = "vistora-tests")),
        expect(
            dead_code,
            reason = "the follow-up settings UI wires the opt-out toggle; covered by unit tests"
        )
    )]
    fn stop_unprotected_downloads(&mut self) -> bool {
        let ids = self.downloads_runtime.unprotected_active_ids();
        let mut changed = false;
        for id in ids {
            if self.downloads_runtime.stop_active_preserving(&id)
                && let Some(entry) = self.downloads_ctl.entry_mut(&id)
            {
                entry.status = DownloadStatus::Failed {
                    message: STOPPED_TORRENTS_WITHOUT_VPN.to_string(),
                };
                changed = true;
            }
            self.downloads_ctl.unprotected_entries.remove(&id);
        }
        changed
    }

    #[cfg_attr(
        not(all(test, feature = "vistora-tests")),
        expect(
            dead_code,
            reason = "the follow-up settings UI wires the opt-out toggle; covered by unit tests"
        )
    )]
    fn stop_unprotected_seeds(&mut self) -> bool {
        let ids = self.downloads_runtime.unprotected_seed_ids();
        let mut changed = false;
        for id in ids {
            if self.downloads_runtime.stop_seed(&id)
                && let Some(entry) = self.downloads_ctl.entry_mut(&id)
            {
                if let Some(path) = entry.session.completed_path.clone() {
                    entry.status = DownloadStatus::Completed { path };
                } else {
                    entry.status = DownloadStatus::Failed {
                        message: STOPPED_TORRENTS_WITHOUT_VPN.to_string(),
                    };
                }
                changed = true;
            }
            self.downloads_ctl.unprotected_entries.remove(&id);
        }
        changed
    }

    #[cfg_attr(
        not(all(test, feature = "vistora-tests")),
        expect(
            dead_code,
            reason = "the follow-up settings UI wires the opt-out toggle; covered by unit tests"
        )
    )]
    fn stop_unprotected_shares(&mut self) -> bool {
        let ids = self.downloads_runtime.unprotected_share_ids();
        let profile_ctx = self.profile_ctx().cloned();
        let mut changed = false;
        for id in ids {
            self.downloads_runtime.stop_share(&id);
            if let Some(profile_ctx) = profile_ctx.clone() {
                let _ = self
                    .downloads_runtime
                    .remove_stored_torrent_for_id(profile_ctx, id.clone());
            }
            if let Some(removed) = self.downloads_ctl.remove_share(&id) {
                self.close_export_dialog_for(ExportTarget::Share(id.clone()));
                self.downloads_ctl.share_feedback = Some(format!(
                    "Stopped sharing {}: torrents without VPN were turned off",
                    removed.name
                ));
                changed = true;
            }
            self.downloads_ctl.unprotected_shares.remove(&id);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
