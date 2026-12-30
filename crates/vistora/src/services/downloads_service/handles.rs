#[cfg(all(test, feature = "vistora-tests"))]
use super::test_support::{FakeDownloadHandle, FakeShareHandle};
use super::{
    DownloadProgress, LinkDownloadHandle, ShareProgress, TorrentDownloadHandle, TorrentShareHandle,
    VpnProtection,
};

pub(crate) enum ActiveHandle {
    Torrent(TorrentDownloadHandle),
    Link(LinkDownloadHandle),
    #[cfg(all(test, feature = "vistora-tests"))]
    Test(FakeDownloadHandle),
}

impl ActiveHandle {
    pub(crate) fn progress(&self) -> DownloadProgress {
        match self {
            Self::Torrent(handle) => handle.progress(),
            Self::Link(handle) => handle.progress(),
            #[cfg(all(test, feature = "vistora-tests"))]
            Self::Test(handle) => handle.progress(),
        }
    }

    pub(crate) fn vpn_protection(&self) -> Option<VpnProtection> {
        match self {
            Self::Torrent(handle) => Some(handle.vpn_protection()),
            Self::Link(_) => None,
            #[cfg(all(test, feature = "vistora-tests"))]
            Self::Test(handle) => handle.vpn_protection(),
        }
    }

    pub(crate) fn pause_torrent(&self) -> bool {
        match self {
            Self::Torrent(handle) => {
                handle.pause();
                true
            }
            Self::Link(_) => false,
            #[cfg(all(test, feature = "vistora-tests"))]
            Self::Test(handle) => handle.pause_torrent(),
        }
    }

    pub(crate) fn resume_torrent(&self) -> bool {
        match self {
            Self::Torrent(handle) => {
                handle.resume();
                true
            }
            Self::Link(_) => false,
            #[cfg(all(test, feature = "vistora-tests"))]
            Self::Test(handle) => handle.resume_torrent(),
        }
    }

    pub(crate) fn set_limits(
        &self,
        download_limit_bps: Option<u32>,
        upload_limit_bps: Option<u32>,
    ) {
        match self {
            Self::Torrent(handle) => handle.set_limits(download_limit_bps, upload_limit_bps),
            Self::Link(_) => {}
            #[cfg(all(test, feature = "vistora-tests"))]
            Self::Test(_) => {}
        }
    }

    pub(crate) fn set_seed_after_complete(&self, keep_seeding: bool) {
        match self {
            Self::Torrent(handle) => handle.set_seed_after_complete(keep_seeding),
            Self::Link(_) => {}
            #[cfg(all(test, feature = "vistora-tests"))]
            Self::Test(handle) => handle.set_seed_after_complete(keep_seeding),
        }
    }

    pub(crate) fn stop_seeding(&self) -> bool {
        match self {
            Self::Torrent(handle) => {
                handle.stop_seeding();
                true
            }
            Self::Link(_) => false,
            #[cfg(all(test, feature = "vistora-tests"))]
            Self::Test(handle) => handle.stop_seeding(),
        }
    }

    pub(crate) fn torrent_bytes(&self) -> Option<Vec<u8>> {
        match self {
            Self::Torrent(handle) => handle.torrent_bytes(),
            Self::Link(_) => None,
            #[cfg(all(test, feature = "vistora-tests"))]
            Self::Test(handle) => handle.torrent_bytes(),
        }
    }

    pub(crate) fn stop_preserving_files(self) {
        match self {
            Self::Torrent(handle) => handle.stop_preserving_files(),
            Self::Link(handle) => handle.cancel(),
            #[cfg(all(test, feature = "vistora-tests"))]
            Self::Test(handle) => handle.stop_preserving_files(),
        }
    }

    pub(crate) fn cancel(self) {
        match self {
            Self::Torrent(handle) => handle.cancel(),
            Self::Link(handle) => handle.cancel(),
            #[cfg(all(test, feature = "vistora-tests"))]
            Self::Test(handle) => handle.cancel(),
        }
    }
}

pub(crate) enum ShareHandle {
    Engine(TorrentShareHandle),
    #[cfg(all(test, feature = "vistora-tests"))]
    Test(FakeShareHandle),
}

impl ShareHandle {
    pub(crate) fn progress(&self) -> ShareProgress {
        match self {
            Self::Engine(handle) => handle.progress(),
            #[cfg(all(test, feature = "vistora-tests"))]
            Self::Test(handle) => handle.progress(),
        }
    }

    pub(crate) fn vpn_protection(&self) -> VpnProtection {
        match self {
            Self::Engine(handle) => handle.vpn_protection(),
            #[cfg(all(test, feature = "vistora-tests"))]
            Self::Test(handle) => handle.vpn_protection(),
        }
    }

    pub(crate) fn pause(&self) {
        match self {
            Self::Engine(handle) => handle.pause(),
            #[cfg(all(test, feature = "vistora-tests"))]
            Self::Test(handle) => handle.pause(),
        }
    }

    pub(crate) fn resume(&self) {
        match self {
            Self::Engine(handle) => handle.resume(),
            #[cfg(all(test, feature = "vistora-tests"))]
            Self::Test(handle) => handle.resume(),
        }
    }

    pub(crate) fn set_limits(
        &self,
        download_limit_bps: Option<u32>,
        upload_limit_bps: Option<u32>,
    ) {
        match self {
            Self::Engine(handle) => handle.set_limits(download_limit_bps, upload_limit_bps),
            #[cfg(all(test, feature = "vistora-tests"))]
            Self::Test(_) => {}
        }
    }

    pub(crate) fn torrent_bytes(&self) -> Vec<u8> {
        match self {
            Self::Engine(handle) => handle.torrent_bytes(),
            #[cfg(all(test, feature = "vistora-tests"))]
            Self::Test(handle) => handle.torrent_bytes(),
        }
    }

    pub(crate) fn stop(self) {
        match self {
            Self::Engine(handle) => handle.stop(),
            #[cfg(all(test, feature = "vistora-tests"))]
            Self::Test(handle) => handle.stop(),
        }
    }
}
