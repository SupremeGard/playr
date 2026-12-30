use std::collections::HashMap;
#[cfg(all(test, feature = "vistora-tests"))]
use std::future::Future;
use std::path::PathBuf;
#[cfg(all(test, feature = "vistora-tests"))]
use std::pin::Pin;
use std::sync::mpsc::{self, Receiver, SendError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::task::Waker;
#[cfg(all(test, feature = "vistora-tests"))]
use std::task::{Context, Poll};
use std::thread;

use super::handles::{ActiveHandle, ShareHandle};
use super::{
    DownloadEntry, DownloadProgress, ShareProgress, ShareState, cleanup_empty_folder,
    cleanup_entry_torrent_state, remove_download_folder, remove_stored_torrent_for_id,
};
use crate::services::ProfileContext;
use crate::services::playback_service::ServeCancel;

const WORKER_NAME: &str = "vistora-download-runtime";
const FALLBACK_NAME: &str = "vistora-download-fallback";

type WorkerJob = Box<dyn FnOnce() + Send + 'static>;

enum WorkerCommand {
    Job(WorkerJob),
    Shutdown,
}

struct DeferredWakers {
    #[cfg(all(test, feature = "vistora-tests"))]
    pending: Mutex<Vec<Waker>>,
}

impl DeferredWakers {
    const fn new() -> Self {
        Self {
            #[cfg(all(test, feature = "vistora-tests"))]
            pending: Mutex::new(Vec::new()),
        }
    }

    #[cfg_attr(
        not(all(test, feature = "vistora-tests")),
        expect(
            clippy::unused_self,
            reason = "test builds queue wakers on the shared deferred list"
        )
    )]
    fn wake(&self, waker: Waker) {
        #[cfg(all(test, feature = "vistora-tests"))]
        {
            self.pending
                .lock()
                .expect("deferred waker lock poisoned")
                .push(waker);
        }
        #[cfg(not(all(test, feature = "vistora-tests")))]
        {
            waker.wake();
        }
    }

    #[cfg(all(test, feature = "vistora-tests"))]
    fn wake_all(&self) {
        let wakers = {
            let mut pending = self.pending.lock().expect("deferred waker lock poisoned");
            std::mem::take(&mut *pending)
        };
        for waker in wakers {
            waker.wake();
        }
    }
}

mod protection;
mod starts;

pub(crate) use starts::{
    ActiveStartOutcome, ActiveStartSubmission, PreparedShare, SeedStartFailure, SeedStartOutcome,
    SeedStartSubmission, ShareStartOutcome, ShareStartSubmission, StartedShare,
};
use starts::{
    StartCancelMode, finish_active_start, finish_seed_start, mark_canceled, mark_pending_canceled,
};

struct RuntimeShared {
    state: Mutex<RuntimeState>,
    jobs_cv: Condvar,
    deferred: Arc<DeferredWakers>,
}

#[derive(Clone, Copy)]
struct PendingStart {
    token: u64,
    canceled: Option<StartCancelMode>,
}

#[derive(Default)]
struct RuntimeState {
    active: HashMap<String, ActiveHandle>,
    seeds: HashMap<String, ShareHandle>,
    shares: HashMap<String, ShareHandle>,
    pending_titles: HashMap<String, ServeCancel>,
    pending_active_starts: HashMap<String, PendingStart>,
    pending_seed_starts: HashMap<String, PendingStart>,
    pending_share_cleanups: HashMap<String, ProfileContext>,
    next_start_token: u64,
    pending_jobs: usize,
    shutting_down: bool,
    shutdown: Option<Arc<ShutdownSignal>>,
}

impl RuntimeState {
    fn is_idle(&self) -> bool {
        self.active.is_empty()
            && self.seeds.is_empty()
            && self.shares.is_empty()
            && self.pending_titles.is_empty()
            && self.pending_active_starts.is_empty()
            && self.pending_seed_starts.is_empty()
            && self.pending_share_cleanups.is_empty()
            && self.pending_jobs == 0
    }

    fn allocate_start_token(&mut self) -> u64 {
        self.next_start_token = self.next_start_token.wrapping_add(1).max(1);
        self.next_start_token
    }
}

struct RuntimeInner {
    shared: Arc<RuntimeShared>,
    sender: Sender<WorkerCommand>,
}

#[derive(Clone)]
pub(crate) struct DownloadRuntime {
    inner: Arc<RuntimeInner>,
}

pub(crate) struct EntryCleanup {
    pub(crate) root: PathBuf,
    pub(crate) folder: PathBuf,
    pub(crate) profile_ctx: Option<ProfileContext>,
    pub(crate) entry: DownloadEntry,
}

struct SignalState {
    done: bool,
    wakers: Vec<Waker>,
}

struct ShutdownSignal {
    state: Mutex<SignalState>,
    cv: Condvar,
    deferred: Arc<DeferredWakers>,
}

impl ShutdownSignal {
    fn new(deferred: Arc<DeferredWakers>) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(SignalState {
                done: false,
                wakers: Vec::new(),
            }),
            cv: Condvar::new(),
            deferred,
        })
    }

    fn completed(deferred: Arc<DeferredWakers>) -> Arc<Self> {
        let signal = Self::new(deferred);
        signal.complete();
        signal
    }

    fn complete(&self) {
        let wakers = {
            let mut state = self.state.lock().expect("shutdown signal lock poisoned");
            if state.done {
                return;
            }
            state.done = true;
            std::mem::take(&mut state.wakers)
        };
        for waker in wakers {
            self.deferred.wake(waker);
        }
        self.cv.notify_all();
    }
}

struct CompletionState<T> {
    value: Option<T>,
    closed: bool,
    waker: Option<Waker>,
}

struct CompletionInner<T> {
    state: Mutex<CompletionState<T>>,
    cv: Condvar,
}

struct CompletionSender<T> {
    inner: Arc<CompletionInner<T>>,
    deferred: Arc<DeferredWakers>,
    sent: bool,
}

impl<T> CompletionSender<T> {
    fn send(mut self, value: T) {
        let waker = {
            let mut state = self.inner.state.lock().expect("completion lock poisoned");
            state.value = Some(value);
            state.closed = true;
            state.waker.take()
        };
        self.sent = true;
        if let Some(waker) = waker {
            self.deferred.wake(waker);
        }
        self.inner.cv.notify_all();
    }
}

impl<T> Drop for CompletionSender<T> {
    fn drop(&mut self) {
        if self.sent {
            return;
        }
        let waker = {
            let mut state = self.inner.state.lock().expect("completion lock poisoned");
            state.closed = true;
            state.waker.take()
        };
        if let Some(waker) = waker {
            self.deferred.wake(waker);
        }
        self.inner.cv.notify_all();
    }
}

pub(crate) struct CompletionReceiver<T> {
    inner: Arc<CompletionInner<T>>,
}

impl<T> CompletionReceiver<T> {
    #[cfg_attr(
        all(test, feature = "vistora-tests"),
        expect(
            dead_code,
            reason = "unit-test builds await completion receivers with deferred wakers"
        )
    )]
    pub(crate) fn wait_blocking(self) -> Result<T, ()> {
        let mut state = self.inner.state.lock().expect("completion lock poisoned");
        loop {
            if let Some(value) = state.value.take() {
                return Ok(value);
            }
            if state.closed {
                return Err(());
            }
            state = self.inner.cv.wait(state).expect("completion lock poisoned");
        }
    }
}

#[cfg(all(test, feature = "vistora-tests"))]
impl<T> Future for CompletionReceiver<T> {
    type Output = Result<T, ()>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut state = self.inner.state.lock().expect("completion lock poisoned");
        if let Some(value) = state.value.take() {
            return Poll::Ready(Ok(value));
        }
        if state.closed {
            return Poll::Ready(Err(()));
        }
        state.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

#[derive(Clone)]
pub(crate) struct ShutdownWaiter {
    signal: Arc<ShutdownSignal>,
}

impl ShutdownWaiter {
    pub(crate) fn wait(self) {
        let mut state = self
            .signal
            .state
            .lock()
            .expect("shutdown signal lock poisoned");
        while !state.done {
            state = self
                .signal
                .cv
                .wait(state)
                .expect("shutdown signal lock poisoned");
        }
        drop(state);
    }
}

#[cfg(all(test, feature = "vistora-tests"))]
impl Future for ShutdownWaiter {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut state = self
            .signal
            .state
            .lock()
            .expect("shutdown signal lock poisoned");
        if state.done {
            return Poll::Ready(());
        }
        state.wakers.push(cx.waker().clone());
        Poll::Pending
    }
}

impl DownloadRuntime {
    pub(crate) fn new() -> Self {
        let shared = Arc::new(RuntimeShared {
            state: Mutex::new(RuntimeState::default()),
            jobs_cv: Condvar::new(),
            deferred: Arc::new(DeferredWakers::new()),
        });
        let (sender, receiver) = mpsc::channel();
        let worker_shared = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name(WORKER_NAME.to_string())
            .spawn(move || run_worker(&receiver, &worker_shared))
            .expect("spawn download runtime worker");
        drop(worker);
        Self {
            inner: Arc::new(RuntimeInner { shared, sender }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, RuntimeState> {
        self.inner
            .shared
            .state
            .lock()
            .expect("download runtime lock poisoned")
    }

    fn enqueue_job_locked(&self, state: &mut RuntimeState, job: WorkerJob) {
        if state.shutting_down {
            let _ = thread::Builder::new()
                .name(FALLBACK_NAME.to_string())
                .spawn(job);
            return;
        }
        state.pending_jobs = state.pending_jobs.saturating_add(1);
        if let Err(SendError(WorkerCommand::Job(job))) =
            self.inner.sender.send(WorkerCommand::Job(job))
        {
            let shared = Arc::clone(&self.inner.shared);
            if thread::Builder::new()
                .name(FALLBACK_NAME.to_string())
                .spawn(move || {
                    job();
                    finish_job(&shared);
                })
                .is_err()
            {
                finish_job(&self.inner.shared);
            }
        }
    }

    fn dispatch_shutdown(&self) {
        if let Err(SendError(WorkerCommand::Shutdown)) =
            self.inner.sender.send(WorkerCommand::Shutdown)
        {
            let shared = Arc::clone(&self.inner.shared);
            let _ = thread::Builder::new()
                .name(FALLBACK_NAME.to_string())
                .spawn(move || run_shutdown_cleanup(&shared));
        }
    }

    #[cfg(all(test, feature = "vistora-tests"))]
    pub(crate) fn insert_active(&self, id: String, handle: ActiveHandle) -> bool {
        let mut state = self.lock();
        if state.shutting_down || state.active.contains_key(&id) {
            drop(state);
            drop_off_thread(handle);
            return false;
        }
        state.active.insert(id, handle);
        true
    }

    #[cfg(all(test, feature = "vistora-tests"))]
    pub(crate) fn insert_seed(&self, id: String, handle: ShareHandle) -> bool {
        let mut state = self.lock();
        if state.shutting_down || state.seeds.contains_key(&id) {
            drop(state);
            drop_off_thread(handle);
            return false;
        }
        state.seeds.insert(id, handle);
        true
    }

    #[cfg(all(test, feature = "vistora-tests"))]
    pub(crate) fn insert_share(&self, id: String, handle: ShareHandle) -> bool {
        let mut state = self.lock();
        if state.shutting_down || state.shares.contains_key(&id) {
            drop(state);
            drop_off_thread(handle);
            return false;
        }
        state.shares.insert(id, handle);
        true
    }

    pub(crate) fn spawn_share_start<F>(
        &self,
        id: String,
        profile_ctx: ProfileContext,
        start: F,
    ) -> ShareStartSubmission
    where
        F: FnOnce() -> Result<PreparedShare, String> + Send + 'static,
    {
        let mut state = self.lock();
        if state.shutting_down {
            drop(state);
            return ShareStartSubmission::Unavailable;
        }
        let (tx, rx) = self.completion();
        let shared = Arc::clone(&self.inner.shared);
        self.enqueue_job_locked(
            &mut state,
            Box::new(move || {
                let outcome = starts::run_share_start(&shared, &id, &profile_ctx, start);
                tx.send(outcome);
            }),
        );
        drop(state);
        ShareStartSubmission::Submitted(rx)
    }

    pub(crate) fn confirm_share(&self, id: &str) -> bool {
        let mut state = self.lock();
        if state.shutting_down || !state.shares.contains_key(id) {
            return false;
        }
        state.pending_share_cleanups.remove(id);
        true
    }

    pub(crate) fn discard_pending_share(&self, id: &str) -> bool {
        let mut state = self.lock();
        if state.shutting_down {
            drop(state);
            return false;
        }
        let cleanup_ctx = state.pending_share_cleanups.remove(id);
        let handle = state.shares.remove(id);
        if cleanup_ctx.is_none() && handle.is_none() {
            drop(state);
            return false;
        }
        let id_owned = id.to_string();
        self.enqueue_job_locked(
            &mut state,
            Box::new(move || {
                if let Some(handle) = handle {
                    handle.stop();
                }
                if let Some(profile_ctx) = cleanup_ctx {
                    remove_share_torrent(&profile_ctx, &id_owned);
                }
            }),
        );
        drop(state);
        true
    }

    pub(crate) fn spawn_blocking<T, F>(&self, job: F) -> Option<CompletionReceiver<T>>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        let mut state = self.lock();
        if state.shutting_down {
            drop(state);
            return None;
        }
        let (tx, rx) = self.completion();
        self.enqueue_job_locked(
            &mut state,
            Box::new(move || {
                let value = job();
                tx.send(value);
            }),
        );
        drop(state);
        Some(rx)
    }

    pub(crate) fn spawn_detached<F>(&self, job: F) -> bool
    where
        F: FnOnce() + Send + 'static,
    {
        let mut state = self.lock();
        if state.shutting_down {
            drop(state);
            return false;
        }
        self.enqueue_job_locked(&mut state, Box::new(job));
        drop(state);
        true
    }

    pub(crate) fn spawn_active_start<F>(&self, id: String, start: F) -> ActiveStartSubmission
    where
        F: FnOnce() -> Result<ActiveHandle, String> + Send + 'static,
    {
        let mut state = self.lock();
        if state.shutting_down {
            drop(state);
            return ActiveStartSubmission::Unavailable;
        }
        if state.active.contains_key(&id) {
            drop(state);
            return ActiveStartSubmission::AlreadyRunning;
        }
        if state.pending_active_starts.contains_key(&id) {
            drop(state);
            return ActiveStartSubmission::AlreadyStarting;
        }
        let token = state.allocate_start_token();
        state.pending_active_starts.insert(
            id.clone(),
            PendingStart {
                token,
                canceled: None,
            },
        );
        let (tx, rx) = self.completion();
        let shared = Arc::clone(&self.inner.shared);
        self.enqueue_job_locked(
            &mut state,
            Box::new(move || {
                let result = start();
                let outcome = finish_active_start(&shared, &id, token, result);
                tx.send(outcome);
            }),
        );
        drop(state);
        ActiveStartSubmission::Submitted(rx)
    }

    pub(crate) fn spawn_seed_start<F>(&self, id: String, start: F) -> SeedStartSubmission
    where
        F: FnOnce() -> Result<ShareHandle, SeedStartFailure> + Send + 'static,
    {
        let mut state = self.lock();
        if state.shutting_down {
            drop(state);
            return SeedStartSubmission::Unavailable;
        }
        if state.seeds.contains_key(&id) {
            drop(state);
            return SeedStartSubmission::AlreadyRunning;
        }
        if state.pending_seed_starts.contains_key(&id) {
            drop(state);
            return SeedStartSubmission::AlreadyStarting;
        }
        let token = state.allocate_start_token();
        state.pending_seed_starts.insert(
            id.clone(),
            PendingStart {
                token,
                canceled: None,
            },
        );
        let (tx, rx) = self.completion();
        let shared = Arc::clone(&self.inner.shared);
        self.enqueue_job_locked(
            &mut state,
            Box::new(move || {
                let result = start();
                let outcome = finish_seed_start(&shared, &id, token, result);
                tx.send(outcome);
            }),
        );
        drop(state);
        SeedStartSubmission::Submitted(rx)
    }

    pub(crate) fn cancel_pending_seed_starts(&self) {
        let mut state = self.lock();
        for pending in state.pending_seed_starts.values_mut() {
            mark_canceled(pending, StartCancelMode::StopPreserving);
        }
    }

    pub(crate) fn cleanup_entry_torrent_state(
        &self,
        ctx: ProfileContext,
        entry: DownloadEntry,
    ) -> bool {
        self.spawn_detached(move || cleanup_entry_torrent_state(&ctx, &entry))
    }

    pub(crate) fn cleanup_empty_folder(&self, folder: PathBuf) -> bool {
        self.spawn_detached(move || cleanup_empty_folder(&folder))
    }

    pub(crate) fn remove_stored_torrent_for_id(&self, ctx: ProfileContext, id: String) -> bool {
        self.spawn_detached(move || remove_share_torrent(&ctx, &id))
    }

    pub(crate) fn has_active(&self, id: &str) -> bool {
        self.lock().active.contains_key(id)
    }

    pub(crate) fn has_seed(&self, id: &str) -> bool {
        self.lock().seeds.contains_key(id)
    }

    pub(crate) fn active_ids(&self) -> Vec<String> {
        self.lock().active.keys().cloned().collect()
    }

    pub(crate) fn seed_ids(&self) -> Vec<String> {
        self.lock().seeds.keys().cloned().collect()
    }

    #[cfg(all(test, feature = "vistora-tests"))]
    pub(crate) fn share_ids(&self) -> Vec<String> {
        self.lock().shares.keys().cloned().collect()
    }

    pub(crate) fn active_snapshots(&self) -> Vec<(String, DownloadProgress)> {
        let state = self.lock();
        state
            .active
            .iter()
            .map(|(id, handle)| (id.clone(), handle.progress()))
            .collect()
    }

    pub(crate) fn seed_snapshots(&self) -> Vec<(String, ShareProgress)> {
        let state = self.lock();
        state
            .seeds
            .iter()
            .map(|(id, handle)| (id.clone(), handle.progress()))
            .collect()
    }

    pub(crate) fn share_progress(&self, id: &str) -> Option<ShareProgress> {
        self.lock()
            .shares
            .get(id)
            .map(super::handles::ShareHandle::progress)
    }

    pub(crate) fn pause_active(&self, id: &str) -> Option<DownloadProgress> {
        let state = self.lock();
        let result = state
            .active
            .get(id)
            .and_then(|handle| handle.pause_torrent().then(|| handle.progress()));
        drop(state);
        result
    }

    pub(crate) fn resume_active(&self, id: &str) -> Option<DownloadProgress> {
        let state = self.lock();
        let result = state
            .active
            .get(id)
            .and_then(|handle| handle.resume_torrent().then(|| handle.progress()));
        drop(state);
        result
    }

    pub(crate) fn pause_seed(&self, id: &str) -> Option<ShareProgress> {
        let state = self.lock();
        let result = state.seeds.get(id).map(|handle| {
            handle.pause();
            handle.progress()
        });
        drop(state);
        result
    }

    pub(crate) fn resume_seed(&self, id: &str) -> Option<ShareProgress> {
        let state = self.lock();
        let result = state.seeds.get(id).map(|handle| {
            handle.resume();
            handle.progress()
        });
        drop(state);
        result
    }

    pub(crate) fn pause_share(&self, id: &str) -> Option<ShareProgress> {
        let state = self.lock();
        let result = state.shares.get(id).map(|handle| {
            handle.pause();
            handle.progress()
        });
        drop(state);
        result
    }

    pub(crate) fn resume_share(&self, id: &str) -> Option<ShareProgress> {
        let state = self.lock();
        let result = state.shares.get(id).map(|handle| {
            handle.resume();
            handle.progress()
        });
        drop(state);
        result
    }

    pub(crate) fn active_torrent_bytes(&self, id: &str) -> Option<Vec<u8>> {
        self.lock().active.get(id)?.torrent_bytes()
    }

    pub(crate) fn share_torrent_bytes(&self, id: &str) -> Option<Vec<u8>> {
        self.lock().shares.get(id).map(ShareHandle::torrent_bytes)
    }

    pub(crate) fn set_transfer_limits(
        &self,
        download_limit_bps: Option<u32>,
        upload_limit_bps: Option<u32>,
    ) {
        let state = self.lock();
        for handle in state.active.values() {
            handle.set_limits(download_limit_bps, upload_limit_bps);
        }
        for handle in state.seeds.values() {
            handle.set_limits(download_limit_bps, upload_limit_bps);
        }
        for handle in state.shares.values() {
            handle.set_limits(download_limit_bps, upload_limit_bps);
        }
    }

    pub(crate) fn stop_active_seeding(&self, id: &str) -> bool {
        let state = self.lock();
        state.active.get(id).is_some_and(ActiveHandle::stop_seeding)
    }

    pub(crate) fn stop_active_preserving(&self, id: &str) -> bool {
        let mut state = self.lock();
        if state.shutting_down {
            drop(state);
            return false;
        }
        mark_pending_canceled(
            &mut state.pending_active_starts,
            id,
            StartCancelMode::StopPreserving,
        );
        let Some(handle) = state.active.remove(id) else {
            drop(state);
            return false;
        };
        self.enqueue_job_locked(&mut state, Box::new(move || handle.stop_preserving_files()));
        drop(state);
        true
    }

    pub(crate) fn stop_seed(&self, id: &str) -> bool {
        let mut state = self.lock();
        if state.shutting_down {
            drop(state);
            return false;
        }
        let pending_stopped = mark_pending_canceled(
            &mut state.pending_seed_starts,
            id,
            StartCancelMode::StopPreserving,
        );
        let Some(handle) = state.seeds.remove(id) else {
            drop(state);
            return pending_stopped;
        };
        self.enqueue_job_locked(&mut state, Box::new(move || handle.stop()));
        drop(state);
        true
    }

    pub(crate) fn stop_share(&self, id: &str) -> bool {
        let mut state = self.lock();
        if state.shutting_down {
            drop(state);
            return false;
        }
        let Some(handle) = state.shares.remove(id) else {
            drop(state);
            return false;
        };
        self.enqueue_job_locked(&mut state, Box::new(move || handle.stop()));
        drop(state);
        true
    }

    pub(crate) fn release_active(&self, id: &str) -> bool {
        let mut state = self.lock();
        if state.shutting_down {
            drop(state);
            return false;
        }
        let Some(handle) = state.active.remove(id) else {
            drop(state);
            return false;
        };
        self.enqueue_job_locked(&mut state, Box::new(move || drop(handle)));
        drop(state);
        true
    }

    pub(crate) fn release_seed(&self, id: &str) -> bool {
        let mut state = self.lock();
        if state.shutting_down {
            drop(state);
            return false;
        }
        let Some(handle) = state.seeds.remove(id) else {
            drop(state);
            return false;
        };
        self.enqueue_job_locked(&mut state, Box::new(move || drop(handle)));
        drop(state);
        true
    }

    pub(crate) fn cancel_active(&self, id: &str, cleanup: EntryCleanup) -> CompletionReceiver<()> {
        let (tx, rx) = self.completion();
        let mut state = self.lock();
        mark_pending_canceled(
            &mut state.pending_active_starts,
            id,
            StartCancelMode::Cancel,
        );
        let handle = if state.shutting_down {
            None
        } else {
            state.active.remove(id)
        };
        let job: WorkerJob = Box::new(move || {
            if let Some(handle) = handle {
                handle.cancel();
            }
            run_entry_cleanup(&cleanup);
            tx.send(());
        });
        self.enqueue_job_locked(&mut state, job);
        rx
    }

    fn completion<T>(&self) -> (CompletionSender<T>, CompletionReceiver<T>) {
        let inner = Arc::new(CompletionInner {
            state: Mutex::new(CompletionState {
                value: None,
                closed: false,
                waker: None,
            }),
            cv: Condvar::new(),
        });
        (
            CompletionSender {
                inner: Arc::clone(&inner),
                deferred: Arc::clone(&self.inner.shared.deferred),
                sent: false,
            },
            CompletionReceiver { inner },
        )
    }

    pub(crate) fn cleanup_entry(&self, cleanup: EntryCleanup) {
        let mut state = self.lock();
        self.enqueue_job_locked(&mut state, Box::new(move || run_entry_cleanup(&cleanup)));
    }

    pub(crate) fn remove_folder(&self, root: PathBuf, folder: PathBuf) {
        let mut state = self.lock();
        self.enqueue_job_locked(
            &mut state,
            Box::new(move || {
                if let Err(error) = remove_download_folder(&root, &folder) {
                    tracing::debug!(%error, "downloads: folder cleanup failed");
                }
            }),
        );
    }

    pub(crate) fn stop_entry_handles_then<T, F>(&self, id: &str, task: F) -> CompletionReceiver<T>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        let (tx, rx) = self.completion();
        let mut state = self.lock();
        mark_pending_canceled(
            &mut state.pending_active_starts,
            id,
            StartCancelMode::StopPreserving,
        );
        mark_pending_canceled(
            &mut state.pending_seed_starts,
            id,
            StartCancelMode::StopPreserving,
        );
        let (active, seed) = if state.shutting_down {
            (None, None)
        } else {
            (state.active.remove(id), state.seeds.remove(id))
        };
        let job: WorkerJob = Box::new(move || {
            if let Some(active) = active {
                active.stop_preserving_files();
            }
            if let Some(seed) = seed {
                seed.stop();
            }
            let result = task();
            tx.send(result);
        });
        self.enqueue_job_locked(&mut state, job);
        rx
    }

    pub(crate) fn begin_title_resolution(&self, id: &str) -> ServeCancel {
        let mut state = self.lock();
        if let Some(previous) = state.pending_titles.remove(id) {
            previous.cancel();
        }
        let cancel = ServeCancel::new();
        state.pending_titles.insert(id.to_string(), cancel.clone());
        cancel
    }

    pub(crate) fn has_pending_title(&self, id: &str) -> bool {
        self.lock().pending_titles.contains_key(id)
    }

    pub(crate) fn is_shutting_down(&self) -> bool {
        self.lock().shutting_down
    }

    pub(crate) fn finish_title_resolution(&self, id: &str) -> bool {
        self.lock()
            .pending_titles
            .remove(id)
            .is_some_and(|token| token.is_cancelled())
    }

    pub(crate) fn cancel_pending_title(&self, id: &str) -> bool {
        self.lock().pending_titles.remove(id).is_some_and(|token| {
            token.cancel();
            true
        })
    }

    pub(crate) fn has_active_work(&self) -> bool {
        let state = self.lock();
        if !state.active.is_empty()
            || !state.seeds.is_empty()
            || !state.pending_titles.is_empty()
            || !state.pending_active_starts.is_empty()
            || !state.pending_seed_starts.is_empty()
        {
            return true;
        }
        state.shares.values().any(|handle| {
            matches!(
                handle.progress().state,
                ShareState::Checking | ShareState::Seeding | ShareState::Paused
            )
        })
    }

    pub(crate) fn shutdown(&self) -> ShutdownWaiter {
        let mut state = self.lock();
        if let Some(signal) = &state.shutdown {
            let waiter = ShutdownWaiter {
                signal: Arc::clone(signal),
            };
            drop(state);
            return waiter;
        }
        if state.is_idle() {
            let signal = ShutdownSignal::completed(Arc::clone(&self.inner.shared.deferred));
            state.shutting_down = true;
            state.shutdown = Some(Arc::clone(&signal));
            drop(state);
            return ShutdownWaiter { signal };
        }
        let signal = ShutdownSignal::new(Arc::clone(&self.inner.shared.deferred));
        state.shutting_down = true;
        state.shutdown = Some(Arc::clone(&signal));
        for token in state.pending_titles.values() {
            token.cancel();
        }
        self.dispatch_shutdown();
        drop(state);
        ShutdownWaiter { signal }
    }

    #[cfg(all(test, feature = "vistora-tests"))]
    pub(crate) fn test_wait_for_jobs(&self) {
        let mut state = self.lock();
        while state.pending_jobs > 0 {
            state = self
                .inner
                .shared
                .jobs_cv
                .wait(state)
                .expect("download runtime lock poisoned");
        }
        drop(state);
    }

    #[cfg(all(test, feature = "vistora-tests"))]
    pub(crate) fn test_wait_for_shutdown(&self) {
        self.shutdown().wait();
    }

    #[cfg(all(test, feature = "vistora-tests"))]
    pub(crate) fn test_wake_pending(&self) {
        self.inner.shared.deferred.wake_all();
    }
}

impl Default for DownloadRuntime {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(all(test, feature = "vistora-tests"))]
fn drop_off_thread<T: Send + 'static>(value: T) {
    if let Err(error) = thread::Builder::new()
        .name(FALLBACK_NAME.to_string())
        .spawn(move || drop(value))
    {
        tracing::error!(%error, "downloads: failed to start cleanup worker");
    }
}

fn remove_share_torrent(ctx: &ProfileContext, id: &str) {
    if let Err(error) = remove_stored_torrent_for_id(ctx, id) {
        tracing::debug!(%error, share = id, "downloads: could not remove share .torrent state");
    }
}

fn run_entry_cleanup(cleanup: &EntryCleanup) {
    if let Err(error) = remove_download_folder(&cleanup.root, &cleanup.folder) {
        tracing::debug!(%error, "downloads: cancel cleanup failed");
    }
    if let Some(ctx) = cleanup.profile_ctx.as_ref() {
        cleanup_entry_torrent_state(ctx, &cleanup.entry);
    }
}

fn run_worker(receiver: &Receiver<WorkerCommand>, shared: &RuntimeShared) {
    while let Ok(command) = receiver.recv() {
        match command {
            WorkerCommand::Job(job) => {
                job();
                finish_job(shared);
            }
            WorkerCommand::Shutdown => run_shutdown_cleanup(shared),
        }
    }
    run_shutdown_cleanup(shared);
}

fn finish_job(shared: &RuntimeShared) {
    let mut state = shared.state.lock().expect("download runtime lock poisoned");
    state.pending_jobs = state.pending_jobs.saturating_sub(1);
    drop(state);
    shared.jobs_cv.notify_all();
}

fn run_shutdown_cleanup(shared: &RuntimeShared) {
    let (active_handles, seed_handles, share_handles, pending_tokens, share_cleanups, signal) = {
        let mut state = shared.state.lock().expect("download runtime lock poisoned");
        let active_handles: Vec<ActiveHandle> =
            state.active.drain().map(|(_, handle)| handle).collect();
        let seed_handles: Vec<ShareHandle> =
            state.seeds.drain().map(|(_, handle)| handle).collect();
        let share_handles: Vec<ShareHandle> =
            state.shares.drain().map(|(_, handle)| handle).collect();
        let pending_tokens: Vec<ServeCancel> = state
            .pending_titles
            .drain()
            .map(|(_, token)| token)
            .collect();
        let share_cleanups: Vec<(ProfileContext, String)> = state
            .pending_share_cleanups
            .drain()
            .map(|(id, ctx)| (ctx, id))
            .collect();
        let signal = state.shutdown.clone();
        drop(state);
        (
            active_handles,
            seed_handles,
            share_handles,
            pending_tokens,
            share_cleanups,
            signal,
        )
    };
    for token in pending_tokens {
        token.cancel();
    }
    for handle in active_handles {
        handle.stop_preserving_files();
    }
    for handle in seed_handles {
        handle.stop();
    }
    for handle in share_handles {
        handle.stop();
    }
    for (profile_ctx, id) in share_cleanups {
        remove_share_torrent(&profile_ctx, &id);
    }
    if let Some(signal) = signal {
        signal.complete();
    }
}

#[cfg(all(test, feature = "vistora-tests"))]
mod tests {
    use super::super::VpnProtection;
    use super::super::test_support::{
        FakeOp, HandleProbe, fake_active_handle, fake_active_handle_with_protection,
        fake_share_handle, fake_share_handle_with_protection,
    };
    use super::*;

    fn assert_off_ui_op(probe: &HandleProbe, op: FakeOp) {
        assert!(
            probe.violations().is_empty(),
            "handle op ran on UI: {:?}",
            probe.violations()
        );
        let events = probe.events();
        assert_eq!(events.len(), 1, "expected one handle op: {events:?}");
        assert_eq!(events[0].op, op);
        assert_ne!(events[0].thread, probe.ui_thread_id());
    }

    #[test]
    fn shutdown_stops_all_handles_cancels_pending_and_is_idempotent() {
        let runtime = DownloadRuntime::new();
        let active_probe = HandleProbe::new("shutdown-active");
        active_probe.close_gate();
        let seed_probe = HandleProbe::new("shutdown-seed");
        let share_probe = HandleProbe::new("shutdown-share");
        assert!(runtime.insert_active(
            "active".to_string(),
            fake_active_handle(active_probe.clone(), true)
        ));
        assert!(runtime.insert_seed("seed".to_string(), fake_share_handle(seed_probe.clone())));
        assert!(runtime.insert_share("share".to_string(), fake_share_handle(share_probe.clone())));
        let token = runtime.begin_title_resolution("pending");
        let first = runtime.shutdown();
        let second = runtime.shutdown();
        active_probe.wait_for_entered(FakeOp::StopPreservingFiles, 1);
        assert!(token.is_cancelled(), "pending title token is cancelled");
        assert_eq!(active_probe.violations(), Vec::<String>::new());
        active_probe.open_gate();
        active_probe.wait_for_completed(FakeOp::StopPreservingFiles, 1);
        seed_probe.wait_for_completed(FakeOp::Stop, 1);
        share_probe.wait_for_completed(FakeOp::Stop, 1);
        first.wait();
        second.wait();
        runtime.test_wait_for_shutdown();
        assert!(!runtime.has_active_work());
        assert_off_ui_op(&active_probe, FakeOp::StopPreservingFiles);
        assert_off_ui_op(&seed_probe, FakeOp::Stop);
        assert_off_ui_op(&share_probe, FakeOp::Stop);
    }

    #[test]
    fn idle_shutdown_is_idempotent() {
        let runtime = DownloadRuntime::new();
        assert!(!runtime.has_active_work());
        runtime.shutdown().wait();
        runtime.shutdown().wait();
        assert!(!runtime.has_active_work());
    }

    #[test]
    fn dropping_runtime_stops_handles_off_the_calling_thread() {
        let runtime = DownloadRuntime::new();
        let probe = HandleProbe::new("runtime-drop");
        probe.close_gate();
        assert!(runtime.insert_active(
            "active".to_string(),
            fake_active_handle(probe.clone(), true)
        ));
        drop(runtime);
        probe.wait_for_entered(FakeOp::StopPreservingFiles, 1);
        assert_eq!(probe.violations(), Vec::<String>::new());
        probe.open_gate();
        probe.wait_for_completed(FakeOp::StopPreservingFiles, 1);
        assert_off_ui_op(&probe, FakeOp::StopPreservingFiles);
    }

    #[test]
    fn releasing_active_handle_drops_it_off_the_calling_thread() {
        let runtime = DownloadRuntime::new();
        let probe = HandleProbe::new("release-active");
        probe.close_gate();
        assert!(runtime.insert_active(
            "active".to_string(),
            fake_active_handle(probe.clone(), true)
        ));
        assert!(runtime.release_active("active"));
        probe.wait_for_entered(FakeOp::Drop, 1);
        assert_eq!(probe.violations(), Vec::<String>::new());
        probe.open_gate();
        probe.wait_for_completed(FakeOp::Drop, 1);
        runtime.test_wait_for_jobs();
        assert_off_ui_op(&probe, FakeOp::Drop);
        runtime.shutdown().wait();
    }

    #[test]
    fn protection_queries_and_unprotected_id_lists_track_each_handle_kind() {
        let runtime = DownloadRuntime::new();
        let protected = VpnProtection::Protected {
            interface: "tun0".to_string(),
        };
        let protected_probe = HandleProbe::new("prot-active");
        let unprotected_probe = HandleProbe::new("unprot-active");
        let link_probe = HandleProbe::new("prot-link");
        assert!(runtime.insert_active(
            "active-protected".to_string(),
            fake_active_handle_with_protection(protected_probe, Some(protected.clone())),
        ));
        assert!(runtime.insert_active(
            "active-unprotected".to_string(),
            fake_active_handle_with_protection(unprotected_probe, Some(VpnProtection::Unprotected)),
        ));
        assert!(runtime.insert_active(
            "active-link".to_string(),
            fake_active_handle(link_probe, false),
        ));
        assert!(runtime.insert_seed(
            "seed-protected".to_string(),
            fake_share_handle_with_protection(HandleProbe::new("prot-seed"), protected.clone()),
        ));
        assert!(runtime.insert_seed(
            "seed-unprotected".to_string(),
            fake_share_handle_with_protection(
                HandleProbe::new("unprot-seed"),
                VpnProtection::Unprotected
            ),
        ));
        assert!(runtime.insert_share(
            "share-protected".to_string(),
            fake_share_handle_with_protection(HandleProbe::new("prot-share"), protected.clone()),
        ));
        assert!(runtime.insert_share(
            "share-unprotected".to_string(),
            fake_share_handle_with_protection(
                HandleProbe::new("unprot-share"),
                VpnProtection::Unprotected
            ),
        ));

        assert_eq!(
            runtime.active_vpn_protection("active-protected"),
            Some(protected.clone())
        );
        assert_eq!(runtime.active_vpn_protection("active-link"), None);
        assert_eq!(
            runtime.seed_vpn_protection("seed-protected"),
            Some(protected.clone())
        );
        assert_eq!(
            runtime.share_vpn_protection("share-protected"),
            Some(protected)
        );
        assert_eq!(
            runtime.unprotected_active_ids(),
            vec!["active-unprotected".to_string()]
        );
        assert_eq!(
            runtime.unprotected_seed_ids(),
            vec!["seed-unprotected".to_string()]
        );
        assert_eq!(
            runtime.unprotected_share_ids(),
            vec!["share-unprotected".to_string()]
        );
        runtime.shutdown().wait();
        runtime.test_wait_for_shutdown();
    }

    #[test]
    fn set_seed_after_complete_all_never_enables_unprotected_handles() {
        let runtime = DownloadRuntime::new();
        let protected_probe = HandleProbe::new("seed-policy-protected");
        let unprotected_probe = HandleProbe::new("seed-policy-unprotected");
        assert!(runtime.insert_active(
            "protected".to_string(),
            fake_active_handle(protected_probe.clone(), true),
        ));
        assert!(runtime.insert_active(
            "unprotected".to_string(),
            fake_active_handle_with_protection(
                unprotected_probe.clone(),
                Some(VpnProtection::Unprotected)
            ),
        ));
        runtime.set_seed_after_complete_all(true);
        assert_eq!(protected_probe.seed_after_complete(), Some(true));
        assert_eq!(
            unprotected_probe.seed_after_complete(),
            Some(false),
            "unprotected manual download must not be enabled for auto-seeding"
        );
        runtime.set_seed_after_complete_all(false);
        assert_eq!(protected_probe.seed_after_complete(), Some(false));
        assert_eq!(unprotected_probe.seed_after_complete(), Some(false));
        runtime.shutdown().wait();
        runtime.test_wait_for_shutdown();
    }
}
