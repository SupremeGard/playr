use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, ThreadId};

use super::handles::{ActiveHandle, ShareHandle};
use super::{DownloadProgress, EngineDownloadState, ShareProgress, ShareState};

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
