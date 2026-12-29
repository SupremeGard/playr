use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::{self, ThreadId};

use super::handles::{ActiveHandle, ShareHandle};
use super::{DownloadProgress, EngineDownloadState, ShareProgress, ShareState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlockingOp {
    ClassifyInput,
    ExistingPathProbe,
    CreateFolder,
    StartTorrent,
    StartLink,
    CanSeedFromStored,
    LoadStoredTorrentBytes,
    StartStoredSeed,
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
            Self::CanSeedFromStored => "inspect stored seed eligibility",
            Self::LoadStoredTorrentBytes => "load stored torrent bytes",
            Self::StartStoredSeed => "start stored seed",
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
}

struct BlockingProbeState {
    violations: Vec<String>,
    events: Vec<BlockingEvent>,
    entered: Vec<BlockingEvent>,
    completed: Vec<BlockingEvent>,
    gate_closed: bool,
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

pub(crate) fn observe(op: BlockingOp, key: &str) {
    let probes: Vec<Arc<BlockingProbeInner>> = {
        let registry = blocking_probe_registry()
            .lock()
            .expect("blocking probe registry lock poisoned");
        registry
            .iter()
            .filter(|probe| probe.op == op && key.starts_with(&probe.key_prefix))
            .cloned()
            .collect()
    };
    for probe in probes {
        probe.hit(op, key);
    }
}

impl BlockingProbeInner {
    fn hit(&self, op: BlockingOp, key: &str) {
        let event = BlockingEvent {
            op,
            key: key.to_string(),
            thread: thread::current().id(),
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
            return;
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
        drop(state);
        self.ready.notify_all();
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

pub(crate) struct FakeDownloadHandle {
    probe: Option<HandleProbe>,
    torrent: bool,
}

impl FakeDownloadHandle {
    pub(crate) const fn new(probe: HandleProbe, torrent: bool) -> Self {
        Self {
            probe: Some(probe),
            torrent,
        }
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
}

impl FakeShareHandle {
    pub(crate) const fn new(probe: HandleProbe) -> Self {
        Self { probe: Some(probe) }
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

pub(crate) const fn fake_active_handle(probe: HandleProbe, torrent: bool) -> ActiveHandle {
    ActiveHandle::Test(FakeDownloadHandle::new(probe, torrent))
}

pub(crate) const fn fake_share_handle(probe: HandleProbe) -> ShareHandle {
    ShareHandle::Test(FakeShareHandle::new(probe))
}
