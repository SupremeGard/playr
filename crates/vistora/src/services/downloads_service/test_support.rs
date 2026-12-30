use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::{self, ThreadId};

use super::handles::{ActiveHandle, ShareHandle};
use super::{
    DownloadProgress, EngineDownloadState, ShareProgress, ShareState, VpnPolicy, VpnProtection,
};

pub(crate) const START_INTERCEPTED: &str = "test start intercepted";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlockingOp {
    ClassifyInput,
    ExistingPathProbe,
    CreateFolder,
    StartTorrent,
    StartLink,
    StartStoredSeed,
    StartShare,
    CanSeedFromStored,
    LoadStoredTorrentBytes,
    CleanupEmptyFolder,
    RemoveDownloadFolder,
    CleanupEntryTorrentState,
    RemoveStoredTorrentForId,
    CleanupOrphanTorrentFiles,
    StoreTorrentBytes,
    EntryTorrentBytes,
    ExportTorrentFile,
    DefaultExportPath,
    DeletionCandidates,
    PlanEntryDeletion,
    PlanListedDeletion,
    ExecuteEntryDeletion,
    VerifiedCompletionStatus,
    LoadDownloads,
    SaveDownloads,
}

impl BlockingOp {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::ClassifyInput => "classify download input",
            Self::ExistingPathProbe => "probe existing relative path",
            Self::CreateFolder => "create download folder",
            Self::StartTorrent => "start torrent download",
            Self::StartLink => "start link download",
            Self::StartStoredSeed => "start stored seed",
            Self::StartShare => "start share",
            Self::CanSeedFromStored => "inspect stored seed eligibility",
            Self::LoadStoredTorrentBytes => "load stored torrent bytes",
            Self::CleanupEmptyFolder => "clean up empty download folder",
            Self::RemoveDownloadFolder => "remove download folder",
            Self::CleanupEntryTorrentState => "clean up entry torrent state",
            Self::RemoveStoredTorrentForId => "remove stored torrent for id",
            Self::CleanupOrphanTorrentFiles => "clean up orphan torrent files",
            Self::StoreTorrentBytes => "store torrent bytes",
            Self::EntryTorrentBytes => "read entry torrent bytes",
            Self::ExportTorrentFile => "export torrent file",
            Self::DefaultExportPath => "resolve default export path",
            Self::DeletionCandidates => "list deletion candidates",
            Self::PlanEntryDeletion => "plan entry deletion",
            Self::PlanListedDeletion => "plan listed deletion",
            Self::ExecuteEntryDeletion => "execute entry deletion",
            Self::VerifiedCompletionStatus => "verify completion metadata",
            Self::LoadDownloads => "load downloads",
            Self::SaveDownloads => "save downloads",
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct BlockingEvent {
    pub(crate) op: BlockingOp,
    pub(crate) key: String,
    pub(crate) thread: ThreadId,
    pub(crate) policy: Option<VpnPolicy>,
}

struct BlockingProbeState {
    violations: Vec<String>,
    events: Vec<BlockingEvent>,
    entered: Vec<BlockingEvent>,
    completed: Vec<BlockingEvent>,
    gate_closed: bool,
    intercept_starts: bool,
}

struct BlockingProbeInner {
    label: String,
    op: BlockingOp,
    key_prefix: String,
    ui_thread: ThreadId,
    state: Mutex<BlockingProbeState>,
    ready: Condvar,
}

static BLOCKING_PROBES: OnceLock<Mutex<Vec<Arc<BlockingProbeInner>>>> = OnceLock::new();

fn blocking_probe_registry() -> &'static Mutex<Vec<Arc<BlockingProbeInner>>> {
    BLOCKING_PROBES.get_or_init(|| Mutex::new(Vec::new()))
}

fn matching_probes(op: BlockingOp, key: &str) -> Vec<Arc<BlockingProbeInner>> {
    let registry = blocking_probe_registry()
        .lock()
        .expect("blocking probe registry lock poisoned");
    registry
        .iter()
        .filter(|probe| probe.op == op && key.starts_with(&probe.key_prefix))
        .cloned()
        .collect()
}

pub(crate) fn observe(op: BlockingOp, key: &str) {
    for probe in matching_probes(op, key) {
        let _ = probe.hit(op, key, None);
    }
}

pub(crate) fn observe_start(op: BlockingOp, key: &str, policy: VpnPolicy) -> bool {
    let mut intercepted = false;
    for probe in matching_probes(op, key) {
        intercepted |= probe.hit(op, key, Some(policy));
    }
    intercepted
}

impl BlockingProbeInner {
    fn hit(&self, op: BlockingOp, key: &str, policy: Option<VpnPolicy>) -> bool {
        let event = BlockingEvent {
            op,
            key: key.to_string(),
            thread: thread::current().id(),
            policy,
        };
        let mut state = self
            .state
            .lock()
            .expect("blocking probe state lock poisoned");
        state.events.push(event.clone());
        if event.thread == self.ui_thread {
            state.violations.push(format!(
                "{} ({op:?}) ran on the UI thread for {} (key {key})",
                op.label(),
                self.label
            ));
            drop(state);
            self.ready.notify_all();
            return false;
        }
        state.entered.push(event.clone());
        drop(state);
        self.ready.notify_all();
        let mut state = self
            .state
            .lock()
            .expect("blocking probe state lock poisoned");
        while state.gate_closed {
            state = self
                .ready
                .wait(state)
                .expect("blocking probe state lock poisoned");
        }
        state.completed.push(event);
        let intercept = state.intercept_starts;
        drop(state);
        self.ready.notify_all();
        intercept
    }
}

#[derive(Clone)]
pub(crate) struct BlockingProbe {
    inner: Arc<BlockingProbeInner>,
}

impl BlockingProbe {
    pub(crate) fn new(label: &str, op: BlockingOp, key_prefix: &str) -> Self {
        let inner = Arc::new(BlockingProbeInner {
            label: label.to_string(),
            op,
            key_prefix: key_prefix.to_string(),
            ui_thread: thread::current().id(),
            state: Mutex::new(BlockingProbeState {
                violations: Vec::new(),
                events: Vec::new(),
                entered: Vec::new(),
                completed: Vec::new(),
                gate_closed: false,
                intercept_starts: false,
            }),
            ready: Condvar::new(),
        });
        blocking_probe_registry()
            .lock()
            .expect("blocking probe registry lock poisoned")
            .push(Arc::clone(&inner));
        Self { inner }
    }

    pub(crate) fn ui_thread_id(&self) -> ThreadId {
        self.inner.ui_thread
    }

    pub(crate) fn close_gate(&self) {
        self.inner
            .state
            .lock()
            .expect("blocking probe state lock poisoned")
            .gate_closed = true;
    }

    pub(crate) fn open_gate(&self) {
        let mut state = self
            .inner
            .state
            .lock()
            .expect("blocking probe state lock poisoned");
        state.gate_closed = false;
        drop(state);
        self.inner.ready.notify_all();
    }

    pub(crate) fn intercept_starts(&self) {
        self.inner
            .state
            .lock()
            .expect("blocking probe state lock poisoned")
            .intercept_starts = true;
    }

    pub(crate) fn last_policy(&self) -> Option<VpnPolicy> {
        self.events().iter().rev().find_map(|event| event.policy)
    }

    pub(crate) fn violations(&self) -> Vec<String> {
        self.inner
            .state
            .lock()
            .expect("blocking probe state lock poisoned")
            .violations
            .clone()
    }

    pub(crate) fn events(&self) -> Vec<BlockingEvent> {
        self.inner
            .state
            .lock()
            .expect("blocking probe state lock poisoned")
            .events
            .clone()
    }

    pub(crate) fn wait_for_entered(&self, op: BlockingOp, count: usize) {
        let mut state = self
            .inner
            .state
            .lock()
            .expect("blocking probe state lock poisoned");
        while state.entered.iter().filter(|event| event.op == op).count() < count {
            state = self
                .inner
                .ready
                .wait(state)
                .expect("blocking probe state lock poisoned");
        }
        drop(state);
    }

    pub(crate) fn wait_for_completed(&self, op: BlockingOp, count: usize) {
        let mut state = self
            .inner
            .state
            .lock()
            .expect("blocking probe state lock poisoned");
        while state
            .completed
            .iter()
            .filter(|event| event.op == op)
            .count()
            < count
        {
            state = self
                .inner
                .ready
                .wait(state)
                .expect("blocking probe state lock poisoned");
        }
        drop(state);
    }
}

impl Drop for BlockingProbe {
    fn drop(&mut self) {
        let mut registry = blocking_probe_registry()
            .lock()
            .expect("blocking probe registry lock poisoned");
        registry.retain(|probe| !Arc::ptr_eq(probe, &self.inner));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FakeOp {
    StopPreservingFiles,
    Cancel,
    Stop,
    Drop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FakeEvent {
    pub(crate) op: FakeOp,
    pub(crate) thread: ThreadId,
}

struct ProbeState {
    violations: Vec<String>,
    events: Vec<FakeEvent>,
    entered: Vec<FakeEvent>,
    completed: Vec<FakeEvent>,
    gate_closed: bool,
    download: DownloadProgress,
    share: ShareProgress,
    vpn_protection: Option<VpnProtection>,
    seed_after_complete: Option<bool>,
}

struct ProbeInner {
    label: String,
    ui_thread: ThreadId,
    state: Mutex<ProbeState>,
    ready: Condvar,
}

#[derive(Clone)]
pub(crate) struct HandleProbe {
    inner: Arc<ProbeInner>,
}

impl std::fmt::Debug for HandleProbe {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HandleProbe")
            .field("label", &self.inner.label)
            .field("ui_thread", &self.inner.ui_thread)
            .finish_non_exhaustive()
    }
}

const fn default_download_progress() -> DownloadProgress {
    DownloadProgress {
        state: EngineDownloadState::Downloading,
        progress_bytes: 0,
        total_bytes: 0,
        download_bps: 0,
        upload_bps: 0,
        uploaded_bytes: 0,
        peers: None,
        file_index: None,
        file_len: None,
        file_path: None,
        error: None,
    }
}

const fn default_share_progress() -> ShareProgress {
    ShareProgress {
        state: ShareState::Checking,
        total_bytes: 0,
        verified_bytes: 0,
        uploaded_bytes: 0,
        upload_bps: 0,
        peers: None,
        error: None,
    }
}

impl HandleProbe {
    pub(crate) fn new(label: &str) -> Self {
        Self {
            inner: Arc::new(ProbeInner {
                label: label.to_string(),
                ui_thread: thread::current().id(),
                state: Mutex::new(ProbeState {
                    violations: Vec::new(),
                    events: Vec::new(),
                    entered: Vec::new(),
                    completed: Vec::new(),
                    gate_closed: false,
                    download: default_download_progress(),
                    share: default_share_progress(),
                    vpn_protection: None,
                    seed_after_complete: None,
                }),
                ready: Condvar::new(),
            }),
        }
    }

    pub(crate) fn ui_thread_id(&self) -> ThreadId {
        self.inner.ui_thread
    }

    pub(crate) fn close_gate(&self) {
        let mut state = self.inner.state.lock().expect("probe state lock poisoned");
        state.gate_closed = true;
    }

    pub(crate) fn open_gate(&self) {
        let mut state = self.inner.state.lock().expect("probe state lock poisoned");
        state.gate_closed = false;
        drop(state);
        self.inner.ready.notify_all();
    }

    pub(crate) fn violations(&self) -> Vec<String> {
        self.inner
            .state
            .lock()
            .expect("probe state lock poisoned")
            .violations
            .clone()
    }

    pub(crate) fn events(&self) -> Vec<FakeEvent> {
        self.inner
            .state
            .lock()
            .expect("probe state lock poisoned")
            .events
            .clone()
    }

    pub(crate) fn wait_for_entered(&self, op: FakeOp, count: usize) {
        let mut state = self.inner.state.lock().expect("probe state lock poisoned");
        while state.entered.iter().filter(|event| event.op == op).count() < count {
            state = self
                .inner
                .ready
                .wait(state)
                .expect("probe state lock poisoned");
        }
        drop(state);
    }

    pub(crate) fn wait_for_completed(&self, op: FakeOp, count: usize) {
        let mut state = self.inner.state.lock().expect("probe state lock poisoned");
        while state
            .completed
            .iter()
            .filter(|event| event.op == op)
            .count()
            < count
        {
            state = self
                .inner
                .ready
                .wait(state)
                .expect("probe state lock poisoned");
        }
        drop(state);
    }

    pub(crate) fn set_download_progress(&self, progress: DownloadProgress) {
        self.inner
            .state
            .lock()
            .expect("probe state lock poisoned")
            .download = progress;
    }

    pub(crate) fn download_progress(&self) -> DownloadProgress {
        self.inner
            .state
            .lock()
            .expect("probe state lock poisoned")
            .download
            .clone()
    }

    pub(crate) fn set_share_progress(&self, progress: ShareProgress) {
        self.inner
            .state
            .lock()
            .expect("probe state lock poisoned")
            .share = progress;
    }

    pub(crate) fn share_progress(&self) -> ShareProgress {
        self.inner
            .state
            .lock()
            .expect("probe state lock poisoned")
            .share
            .clone()
    }

    pub(crate) fn set_vpn_protection(&self, protection: Option<VpnProtection>) {
        self.inner
            .state
            .lock()
            .expect("probe state lock poisoned")
            .vpn_protection = protection;
    }

    pub(crate) fn vpn_protection(&self) -> Option<VpnProtection> {
        self.inner
            .state
            .lock()
            .expect("probe state lock poisoned")
            .vpn_protection
            .clone()
    }

    pub(crate) fn set_seed_after_complete(&self, keep_seeding: bool) {
        self.inner
            .state
            .lock()
            .expect("probe state lock poisoned")
            .seed_after_complete = Some(keep_seeding);
    }

    pub(crate) fn seed_after_complete(&self) -> Option<bool> {
        self.inner
            .state
            .lock()
            .expect("probe state lock poisoned")
            .seed_after_complete
    }

    fn run_blocking(&self, op: FakeOp) {
        let current = thread::current().id();
        let mut state = self.inner.state.lock().expect("probe state lock poisoned");
        state.events.push(FakeEvent {
            op,
            thread: current,
        });
        if current == self.inner.ui_thread {
            state.violations.push(format!(
                "{op:?} called on UI thread for {}",
                self.inner.label
            ));
            drop(state);
            self.inner.ready.notify_all();
            return;
        }
        state.entered.push(FakeEvent {
            op,
            thread: current,
        });
        drop(state);
        self.inner.ready.notify_all();
        let mut state = self.inner.state.lock().expect("probe state lock poisoned");
        while state.gate_closed {
            state = self
                .inner
                .ready
                .wait(state)
                .expect("probe state lock poisoned");
        }
        state.completed.push(FakeEvent {
            op,
            thread: current,
        });
        drop(state);
        self.inner.ready.notify_all();
    }
}

fn default_torrent_protection() -> VpnProtection {
    VpnProtection::Protected {
        interface: "tun0".to_string(),
    }
}

pub(crate) struct FakeDownloadHandle {
    probe: Option<HandleProbe>,
    torrent: bool,
    protection: Option<VpnProtection>,
}

impl FakeDownloadHandle {
    pub(crate) fn new(probe: HandleProbe, torrent: bool) -> Self {
        let protection = if torrent {
            Some(
                probe
                    .vpn_protection()
                    .unwrap_or_else(default_torrent_protection),
            )
        } else {
            None
        };
        Self {
            probe: Some(probe),
            torrent,
            protection,
        }
    }

    pub(crate) const fn with_protection(
        probe: HandleProbe,
        protection: Option<VpnProtection>,
    ) -> Self {
        Self {
            probe: Some(probe),
            torrent: protection.is_some(),
            protection,
        }
    }

    pub(crate) fn vpn_protection(&self) -> Option<VpnProtection> {
        self.protection.clone()
    }

    pub(crate) fn set_seed_after_complete(&self, keep_seeding: bool) {
        self.probe().set_seed_after_complete(keep_seeding);
    }

    const fn probe(&self) -> &HandleProbe {
        self.probe.as_ref().expect("fake download handle consumed")
    }

    pub(crate) fn progress(&self) -> DownloadProgress {
        self.probe().download_progress()
    }

    pub(crate) const fn pause_torrent(&self) -> bool {
        self.torrent
    }

    pub(crate) const fn resume_torrent(&self) -> bool {
        self.torrent
    }

    pub(crate) const fn stop_seeding(&self) -> bool {
        self.torrent
    }

    #[expect(clippy::unused_self, reason = "matches backend handle API")]
    pub(crate) const fn torrent_bytes(&self) -> Option<Vec<u8>> {
        None
    }

    pub(crate) fn stop_preserving_files(mut self) {
        if let Some(probe) = self.probe.take() {
            probe.run_blocking(FakeOp::StopPreservingFiles);
        }
    }

    pub(crate) fn cancel(mut self) {
        if let Some(probe) = self.probe.take() {
            probe.run_blocking(FakeOp::Cancel);
        }
    }
}

impl Drop for FakeDownloadHandle {
    fn drop(&mut self) {
        if let Some(probe) = self.probe.take() {
            probe.run_blocking(FakeOp::Drop);
        }
    }
}

pub(crate) struct FakeShareHandle {
    probe: Option<HandleProbe>,
    protection: VpnProtection,
}

impl FakeShareHandle {
    pub(crate) fn new(probe: HandleProbe) -> Self {
        let protection = probe
            .vpn_protection()
            .unwrap_or_else(default_torrent_protection);
        Self {
            probe: Some(probe),
            protection,
        }
    }

    pub(crate) const fn with_protection(probe: HandleProbe, protection: VpnProtection) -> Self {
        Self {
            probe: Some(probe),
            protection,
        }
    }

    pub(crate) fn vpn_protection(&self) -> VpnProtection {
        self.protection.clone()
    }

    const fn probe(&self) -> &HandleProbe {
        self.probe.as_ref().expect("fake share handle consumed")
    }

    pub(crate) fn progress(&self) -> ShareProgress {
        self.probe().share_progress()
    }

    #[expect(clippy::unused_self, reason = "matches backend handle API")]
    pub(crate) const fn pause(&self) {}

    #[expect(clippy::unused_self, reason = "matches backend handle API")]
    pub(crate) const fn resume(&self) {}

    #[expect(clippy::unused_self, reason = "matches backend handle API")]
    pub(crate) const fn torrent_bytes(&self) -> Vec<u8> {
        Vec::new()
    }

    pub(crate) fn stop(mut self) {
        if let Some(probe) = self.probe.take() {
            probe.run_blocking(FakeOp::Stop);
        }
    }
}

impl Drop for FakeShareHandle {
    fn drop(&mut self) {
        if let Some(probe) = self.probe.take() {
            probe.run_blocking(FakeOp::Drop);
        }
    }
}

#[must_use]
pub(crate) fn fake_active_handle(probe: HandleProbe, torrent: bool) -> ActiveHandle {
    ActiveHandle::Test(FakeDownloadHandle::new(probe, torrent))
}

#[must_use]
pub(crate) const fn fake_active_handle_with_protection(
    probe: HandleProbe,
    protection: Option<VpnProtection>,
) -> ActiveHandle {
    ActiveHandle::Test(FakeDownloadHandle::with_protection(probe, protection))
}

#[must_use]
pub(crate) fn fake_share_handle(probe: HandleProbe) -> ShareHandle {
    ShareHandle::Test(FakeShareHandle::new(probe))
}

#[must_use]
pub(crate) const fn fake_share_handle_with_protection(
    probe: HandleProbe,
    protection: VpnProtection,
) -> ShareHandle {
    ShareHandle::Test(FakeShareHandle::with_protection(probe, protection))
}
