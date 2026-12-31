use std::collections::HashMap;
#[cfg(all(test, feature = "vistora-tests"))]
use std::future::Future;
use std::path::PathBuf;
#[cfg(all(test, feature = "vistora-tests"))]
use std::pin::Pin;
use std::sync::mpsc::{self, Receiver, SendError, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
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

impl RuntimeShared {
    fn lock_running(&self) -> Option<MutexGuard<'_, RuntimeState>> {
        let state = self.state.lock().expect("download runtime lock poisoned");
        if state.shutting_down {
            return None;
        }
        Some(state)
    }

    fn active_torrent_bytes(&self, id: &str) -> Option<Vec<u8>> {
        let state = self.state.lock().expect("download runtime lock poisoned");
        state.active.get(id)?.torrent_bytes()
    }

    fn share_torrent_bytes(&self, id: &str) -> Option<Vec<u8>> {
        let state = self.state.lock().expect("download runtime lock poisoned");
        state.shares.get(id).map(ShareHandle::torrent_bytes)
    }
}

struct RuntimeInner {
    shared: Arc<RuntimeShared>,
    #[cfg(not(all(test, feature = "vistora-tests")))]
    sender: Sender<WorkerCommand>,
    #[cfg(all(test, feature = "vistora-tests"))]
    sender: Option<Sender<WorkerCommand>>,
    #[cfg(all(test, feature = "vistora-tests"))]
    worker: Option<thread::JoinHandle<()>>,
    #[cfg(all(test, feature = "vistora-tests"))]
    fallback_threads: Mutex<Vec<thread::JoinHandle<()>>>,
}

impl RuntimeInner {
    const fn sender(&self) -> &Sender<WorkerCommand> {
        #[cfg(all(test, feature = "vistora-tests"))]
        {
            match &self.sender {
                Some(sender) => sender,
                None => panic!("download runtime sender present"),
            }
        }
        #[cfg(not(all(test, feature = "vistora-tests")))]
        {
            &self.sender
        }
    }
}

#[cfg(all(test, feature = "vistora-tests"))]
impl Drop for RuntimeInner {
    fn drop(&mut self) {
        drop(self.sender.take());
        let current = thread::current().id();
        if let Some(worker) = self.worker.take()
            && worker.thread().id() != current
        {
            let _ = worker.join();
        }
        let fallback_threads = {
            let mut threads = self
                .fallback_threads
                .lock()
                .expect("download runtime fallback thread lock poisoned");
            std::mem::take(&mut *threads)
        };
        for fallback in fallback_threads {
            if fallback.thread().id() != current {
                let _ = fallback.join();
            }
        }
        self.shared.deferred.wake_all();
    }
}

#[derive(Clone)]
pub(crate) struct DownloadRuntime {
    inner: Arc<RuntimeInner>,
}

#[derive(Clone)]
pub(crate) struct TorrentBytesSource {
    shared: Arc<RuntimeShared>,
}

impl TorrentBytesSource {
    pub(crate) fn active_torrent_bytes(&self, id: &str) -> Option<Vec<u8>> {
        self.shared.active_torrent_bytes(id)
    }

    pub(crate) fn share_torrent_bytes(&self, id: &str) -> Option<Vec<u8>> {
        self.shared.share_torrent_bytes(id)
    }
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
        #[cfg(not(all(test, feature = "vistora-tests")))]
        drop(worker);
        #[cfg(all(test, feature = "vistora-tests"))]
        let worker = Some(worker);
        Self {
            inner: Arc::new(RuntimeInner {
                shared,
                #[cfg(not(all(test, feature = "vistora-tests")))]
                sender,
                #[cfg(all(test, feature = "vistora-tests"))]
                sender: Some(sender),
                #[cfg(all(test, feature = "vistora-tests"))]
                worker,
                #[cfg(all(test, feature = "vistora-tests"))]
                fallback_threads: Mutex::new(Vec::new()),
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, RuntimeState> {
        self.inner
            .shared
            .state
            .lock()
            .expect("download runtime lock poisoned")
    }

    fn lock_running(&self) -> Option<MutexGuard<'_, RuntimeState>> {
        self.inner.shared.lock_running()
    }

    #[cfg_attr(
        not(all(test, feature = "vistora-tests")),
        expect(
            clippy::unused_self,
            reason = "test builds retain fallback thread handles for owner-thread cleanup"
        )
    )]
    fn spawn_fallback<F>(&self, job: F) -> bool
    where
        F: FnOnce() + Send + 'static,
    {
        thread::Builder::new()
            .name(FALLBACK_NAME.to_string())
            .spawn(job)
            .is_ok_and(|handle| {
                #[cfg(all(test, feature = "vistora-tests"))]
                self.inner
                    .fallback_threads
                    .lock()
                    .expect("download runtime fallback thread lock poisoned")
                    .push(handle);
                #[cfg(not(all(test, feature = "vistora-tests")))]
                drop(handle);
                true
            })
    }

    fn enqueue_job_locked(&self, state: &mut RuntimeState, job: WorkerJob) {
        if state.shutting_down {
            let _ = self.spawn_fallback(job);
            return;
        }
        state.pending_jobs = state.pending_jobs.saturating_add(1);
        if let Err(SendError(WorkerCommand::Job(job))) =
            self.inner.sender().send(WorkerCommand::Job(job))
        {
            let shared = Arc::clone(&self.inner.shared);
            if !self.spawn_fallback(move || {
                job();
                finish_job(&shared);
            }) {
                finish_job(&self.inner.shared);
            }
        }
    }

    fn dispatch_shutdown(&self) {
        if let Err(SendError(WorkerCommand::Shutdown)) =
            self.inner.sender().send(WorkerCommand::Shutdown)
        {
            let shared = Arc::clone(&self.inner.shared);
            let _ = self.spawn_fallback(move || run_shutdown_cleanup(&shared));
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
        let Some(mut state) = self.lock_running() else {
            return ShareStartSubmission::Unavailable;
        };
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
        let Some(mut state) = self.lock_running() else {
            return false;
        };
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
        let mut state = self.lock_running()?;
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
        let Some(mut state) = self.lock_running() else {
            return false;
        };
        self.enqueue_job_locked(&mut state, Box::new(job));
        drop(state);
        true
    }

    pub(crate) fn spawn_active_start<F>(&self, id: String, start: F) -> ActiveStartSubmission
    where
        F: FnOnce() -> Result<ActiveHandle, String> + Send + 'static,
    {
        let Some(mut state) = self.lock_running() else {
            return ActiveStartSubmission::Unavailable;
        };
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
        let Some(mut state) = self.lock_running() else {
            return SeedStartSubmission::Unavailable;
        };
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
        self.inner.shared.active_torrent_bytes(id)
    }

    pub(crate) fn torrent_bytes_source(&self) -> TorrentBytesSource {
        TorrentBytesSource {
            shared: Arc::clone(&self.inner.shared),
        }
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
        let Some(mut state) = self.lock_running() else {
            return false;
        };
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
        let Some(mut state) = self.lock_running() else {
            return false;
        };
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
        let Some(mut state) = self.lock_running() else {
            return false;
        };
        let Some(handle) = state.shares.remove(id) else {
            drop(state);
            return false;
        };
        self.enqueue_job_locked(&mut state, Box::new(move || handle.stop()));
        drop(state);
        true
    }

    pub(crate) fn release_active(&self, id: &str) -> bool {
        let Some(mut state) = self.lock_running() else {
            return false;
        };
        let Some(handle) = state.active.remove(id) else {
            drop(state);
            return false;
        };
        self.enqueue_job_locked(&mut state, Box::new(move || drop(handle)));
        drop(state);
        true
    }

    pub(crate) fn release_seed(&self, id: &str) -> bool {
        let Some(mut state) = self.lock_running() else {
            return false;
        };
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
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::task::Wake;
    use std::time::Duration;

    use super::super::test_support::{
        BlockingOp, BlockingProbe, FakeEvent, FakeOp, HandleProbe, fake_active_handle,
        fake_active_handle_with_protection, fake_share_handle, fake_share_handle_with_protection,
    };
    use super::super::{ShareProgress, ShareState, VpnProtection};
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

    fn started_share() -> StartedShare {
        StartedShare {
            name: "Share".to_string(),
            source: PathBuf::from("/tmp/share.mkv"),
            infohash: "a".repeat(40),
            magnet: format!("magnet:?xt=urn:btih:{}", "a".repeat(40)),
            progress: ShareProgress {
                state: ShareState::Checking,
                total_bytes: 0,
                verified_bytes: 0,
                uploaded_bytes: 0,
                upload_bps: 0,
                peers: None,
                error: None,
            },
        }
    }

    fn test_profile_ctx(state_root: &std::path::Path) -> ProfileContext {
        ProfileContext::with_state_root(Some("alice".to_string()), Some(state_root.to_path_buf()))
    }

    fn start_blocked_job(runtime: &DownloadRuntime) -> (mpsc::Sender<()>, CompletionReceiver<()>) {
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let blocker = runtime
            .spawn_blocking(move || {
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
            })
            .expect("blocking job accepted");
        entered_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("blocker started");
        (release_tx, blocker)
    }

    #[derive(Default)]
    struct WakerRecord {
        wakes: Mutex<Vec<std::thread::ThreadId>>,
        drops: Mutex<Vec<std::thread::ThreadId>>,
    }

    struct OwnerThreadWaker {
        owner: std::thread::ThreadId,
        record: Arc<WakerRecord>,
    }

    impl Wake for OwnerThreadWaker {
        fn wake(self: Arc<Self>) {
            self.record
                .wakes
                .lock()
                .expect("waker record poisoned")
                .push(thread::current().id());
        }
    }

    impl Drop for OwnerThreadWaker {
        fn drop(&mut self) {
            let current = thread::current().id();
            self.record
                .drops
                .lock()
                .expect("waker record poisoned")
                .push(current);
            assert_eq!(
                current, self.owner,
                "deferred waker must be dropped on the owner thread"
            );
        }
    }

    #[test]
    fn runtime_drop_wakes_and_drops_pending_waker_on_owner_thread() {
        let runtime = DownloadRuntime::new();
        let (release, blocker) = start_blocked_job(&runtime);
        let waiter = runtime.shutdown();
        let owner = thread::current().id();
        let record = Arc::new(WakerRecord::default());
        let probe = Arc::new(OwnerThreadWaker {
            owner,
            record: Arc::clone(&record),
        });
        let waker = Waker::from(Arc::clone(&probe));
        drop(probe);
        let mut waiter_for_poll = waiter.clone();
        let mut cx = Context::from_waker(&waker);
        assert!(
            Pin::new(&mut waiter_for_poll).poll(&mut cx).is_pending(),
            "shutdown waiter is pending while the worker is blocked"
        );
        drop(waker);
        release.send(()).expect("release blocking job");
        assert!(blocker.wait_blocking().is_ok(), "blocking job completes");
        waiter.clone().wait();
        assert!(
            record
                .wakes
                .lock()
                .expect("waker record poisoned")
                .is_empty(),
            "worker queues the waker instead of waking it"
        );
        drop(runtime);
        assert_eq!(
            *record.wakes.lock().expect("waker record poisoned"),
            vec![owner],
            "pending deferred waker wakes on the owner thread"
        );
        assert_eq!(
            *record.drops.lock().expect("waker record poisoned"),
            vec![owner],
            "pending deferred waker drops on the owner thread"
        );
    }

    #[test]
    fn dropping_runtime_with_active_job_and_shutdown_joins() {
        let runtime = DownloadRuntime::new();
        let (release, blocker) = start_blocked_job(&runtime);
        let waiter = runtime.shutdown();
        let (started_tx, started_rx) = mpsc::channel();
        let (dropped_tx, dropped_rx) = mpsc::channel();
        let dropper = thread::spawn(move || {
            let _ = started_tx.send(());
            drop(runtime);
            let _ = dropped_tx.send(());
        });
        started_rx.recv().expect("dropper starts");
        release.send(()).expect("release blocking job");
        assert!(blocker.wait_blocking().is_ok(), "blocking job completes");
        waiter.wait();
        dropped_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("runtime drop joins the worker after shutdown");
        dropper.join().expect("runtime dropper thread exits");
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
        let (dropped_tx, dropped_rx) = mpsc::channel();
        let dropper = thread::spawn(move || {
            drop(runtime);
            let _ = dropped_tx.send(());
        });
        probe.wait_for_entered(FakeOp::StopPreservingFiles, 1);
        assert_eq!(probe.violations(), Vec::<String>::new());
        assert!(
            dropped_rx.try_recv().is_err(),
            "runtime drop waits for worker cleanup"
        );
        probe.open_gate();
        probe.wait_for_completed(FakeOp::StopPreservingFiles, 1);
        dropper.join().expect("runtime dropper thread exits");
        dropped_rx.recv().expect("runtime drop completes");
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

    #[test]
    fn shutdown_rejects_new_work_and_lifecycle_calls() {
        let runtime = DownloadRuntime::new();
        runtime.shutdown().wait();
        let state_dir = tempfile::tempdir().expect("state dir");
        let profile_ctx = test_profile_ctx(state_dir.path());

        assert!(runtime.spawn_blocking(|| 7_u32).is_none());
        assert!(!runtime.spawn_detached(|| {}));
        assert!(matches!(
            runtime.spawn_share_start(
                "share-id".to_string(),
                profile_ctx,
                || -> Result<PreparedShare, String> {
                    panic!("share start must not run after shutdown")
                }
            ),
            ShareStartSubmission::Unavailable
        ));
        assert!(matches!(
            runtime.spawn_active_start(
                "active-id".to_string(),
                || -> Result<ActiveHandle, String> {
                    panic!("active start must not run after shutdown")
                }
            ),
            ActiveStartSubmission::Unavailable
        ));
        assert!(matches!(
            runtime.spawn_seed_start(
                "seed-id".to_string(),
                || -> Result<ShareHandle, SeedStartFailure> {
                    panic!("seed start must not run after shutdown")
                }
            ),
            SeedStartSubmission::Unavailable
        ));
        assert!(!runtime.discard_pending_share("share-id"));
        assert!(!runtime.stop_share("share-id"));
        assert!(!runtime.stop_seed("seed-id"));
        assert!(!runtime.stop_active_preserving("active-id"));
        assert!(!runtime.release_active("active-id"));
        assert!(!runtime.release_seed("seed-id"));
        assert!(!runtime.confirm_share("share-id"));
    }

    #[test]
    fn running_runtime_spawns_jobs_and_discard_pending_share_cleans_up() {
        let runtime = DownloadRuntime::new();
        let receiver = runtime
            .spawn_blocking(|| 7_u32)
            .expect("running runtime accepts blocking job");
        assert_eq!(receiver.wait_blocking().expect("blocking job completes"), 7);

        let (done_tx, done_rx) = mpsc::channel();
        assert!(runtime.spawn_detached(move || {
            let _ = done_tx.send(());
        }));
        done_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("detached job runs");

        assert!(!runtime.discard_pending_share("missing-share-id"));

        let share_probe = HandleProbe::new("discard-share-handle");
        share_probe.close_gate();
        assert!(runtime.insert_share(
            "discard-share-id".to_string(),
            fake_share_handle(share_probe.clone()),
        ));
        let cleanup_probe = BlockingProbe::new(
            "discard-share-cleanup",
            BlockingOp::RemoveStoredTorrentForId,
            "discard-share-id",
        );
        let state_dir = tempfile::tempdir().expect("state dir");
        {
            let mut state = runtime.lock();
            state.pending_share_cleanups.insert(
                "discard-share-id".to_string(),
                test_profile_ctx(state_dir.path()),
            );
        }

        assert!(runtime.discard_pending_share("discard-share-id"));
        share_probe.wait_for_entered(FakeOp::Stop, 1);
        assert!(
            cleanup_probe.events().is_empty(),
            "torrent cleanup runs after handle stop"
        );
        assert_eq!(runtime.share_ids(), Vec::<String>::new());
        assert!(runtime.lock().pending_share_cleanups.is_empty());

        share_probe.open_gate();
        share_probe.wait_for_completed(FakeOp::Stop, 1);
        cleanup_probe.wait_for_completed(BlockingOp::RemoveStoredTorrentForId, 1);
        assert_off_ui_op(&share_probe, FakeOp::Stop);
        assert_eq!(cleanup_probe.violations(), Vec::<String>::new());
        let cleanup_events = cleanup_probe.events();
        assert_eq!(cleanup_events.len(), 1);
        assert_eq!(cleanup_events[0].key, "discard-share-id");

        runtime.shutdown().wait();
    }

    #[test]
    fn insert_helpers_reject_shutdown_and_duplicates_off_thread() {
        let runtime = DownloadRuntime::new();

        let existing_active = HandleProbe::new("insert-existing-active");
        assert!(runtime.insert_active(
            "insert-active-id".to_string(),
            fake_active_handle(existing_active, true),
        ));
        let duplicate_active = HandleProbe::new("insert-duplicate-active");
        assert!(!runtime.insert_active(
            "insert-active-id".to_string(),
            fake_active_handle(duplicate_active.clone(), true),
        ));
        duplicate_active.wait_for_completed(FakeOp::Drop, 1);
        assert_off_ui_op(&duplicate_active, FakeOp::Drop);

        let existing_seed = HandleProbe::new("insert-existing-seed");
        assert!(runtime.insert_seed(
            "insert-seed-id".to_string(),
            fake_share_handle(existing_seed),
        ));
        let duplicate_seed = HandleProbe::new("insert-duplicate-seed");
        assert!(!runtime.insert_seed(
            "insert-seed-id".to_string(),
            fake_share_handle(duplicate_seed.clone()),
        ));
        duplicate_seed.wait_for_completed(FakeOp::Drop, 1);
        assert_off_ui_op(&duplicate_seed, FakeOp::Drop);

        let existing_share = HandleProbe::new("insert-existing-share");
        assert!(runtime.insert_share(
            "insert-share-id".to_string(),
            fake_share_handle(existing_share),
        ));
        let duplicate_share = HandleProbe::new("insert-duplicate-share");
        assert!(!runtime.insert_share(
            "insert-share-id".to_string(),
            fake_share_handle(duplicate_share.clone()),
        ));
        duplicate_share.wait_for_completed(FakeOp::Drop, 1);
        assert_off_ui_op(&duplicate_share, FakeOp::Drop);

        runtime.shutdown().wait();

        let shutdown_active = HandleProbe::new("insert-shutdown-active");
        assert!(!runtime.insert_active(
            "insert-after-shutdown-active".to_string(),
            fake_active_handle(shutdown_active.clone(), true),
        ));
        shutdown_active.wait_for_completed(FakeOp::Drop, 1);
        assert_off_ui_op(&shutdown_active, FakeOp::Drop);

        let shutdown_seed = HandleProbe::new("insert-shutdown-seed");
        assert!(!runtime.insert_seed(
            "insert-after-shutdown-seed".to_string(),
            fake_share_handle(shutdown_seed.clone()),
        ));
        shutdown_seed.wait_for_completed(FakeOp::Drop, 1);
        assert_off_ui_op(&shutdown_seed, FakeOp::Drop);

        let shutdown_share = HandleProbe::new("insert-shutdown-share");
        assert!(!runtime.insert_share(
            "insert-after-shutdown-share".to_string(),
            fake_share_handle(shutdown_share.clone()),
        ));
        shutdown_share.wait_for_completed(FakeOp::Drop, 1);
        assert_off_ui_op(&shutdown_share, FakeOp::Drop);
    }

    #[test]
    fn confirm_share_requires_running_share_and_clears_pending_cleanup() {
        let runtime = DownloadRuntime::new();
        assert!(!runtime.confirm_share("missing-share-id"));

        let probe = HandleProbe::new("confirm-share-handle");
        assert!(runtime.insert_share("confirm-share-id".to_string(), fake_share_handle(probe),));
        let state_dir = tempfile::tempdir().expect("state dir");
        {
            let mut state = runtime.lock();
            state.pending_share_cleanups.insert(
                "confirm-share-id".to_string(),
                test_profile_ctx(state_dir.path()),
            );
        }
        assert!(runtime.confirm_share("confirm-share-id"));
        assert!(runtime.lock().pending_share_cleanups.is_empty());
        runtime.shutdown().wait();
        assert!(!runtime.confirm_share("confirm-share-id"));
    }

    #[test]
    fn stop_share_and_release_seed_clean_up_off_thread() {
        let runtime = DownloadRuntime::new();

        let share_probe = HandleProbe::new("stop-share-handle");
        share_probe.close_gate();
        assert!(runtime.insert_share(
            "stop-share-id".to_string(),
            fake_share_handle(share_probe.clone()),
        ));
        assert!(runtime.stop_share("stop-share-id"));
        assert_eq!(runtime.share_ids(), Vec::<String>::new());
        share_probe.wait_for_entered(FakeOp::Stop, 1);
        assert_eq!(share_probe.violations(), Vec::<String>::new());
        share_probe.open_gate();
        share_probe.wait_for_completed(FakeOp::Stop, 1);
        assert_off_ui_op(&share_probe, FakeOp::Stop);
        assert!(!runtime.stop_share("stop-share-id"));

        let seed_probe = HandleProbe::new("release-seed-handle");
        seed_probe.close_gate();
        assert!(runtime.insert_seed(
            "release-seed-id".to_string(),
            fake_share_handle(seed_probe.clone()),
        ));
        assert!(runtime.release_seed("release-seed-id"));
        assert_eq!(runtime.seed_ids(), Vec::<String>::new());
        seed_probe.wait_for_entered(FakeOp::Drop, 1);
        assert_eq!(seed_probe.violations(), Vec::<String>::new());
        seed_probe.open_gate();
        seed_probe.wait_for_completed(FakeOp::Drop, 1);
        assert_off_ui_op(&seed_probe, FakeOp::Drop);
        assert!(!runtime.release_seed("release-seed-id"));

        runtime.shutdown().wait();
    }

    #[test]
    fn stop_active_preserving_and_stop_seed_clean_up_off_thread() {
        let runtime = DownloadRuntime::new();

        let active_probe = HandleProbe::new("stop-active-preserving-handle");
        active_probe.close_gate();
        assert!(runtime.insert_active(
            "stop-active-id".to_string(),
            fake_active_handle(active_probe.clone(), true),
        ));
        assert!(runtime.stop_active_preserving("stop-active-id"));
        assert_eq!(runtime.active_ids(), Vec::<String>::new());
        active_probe.wait_for_entered(FakeOp::StopPreservingFiles, 1);
        assert_eq!(active_probe.violations(), Vec::<String>::new());
        active_probe.open_gate();
        active_probe.wait_for_completed(FakeOp::StopPreservingFiles, 1);
        assert_off_ui_op(&active_probe, FakeOp::StopPreservingFiles);
        assert!(!runtime.stop_active_preserving("stop-active-id"));

        let seed_probe = HandleProbe::new("stop-seed-handle");
        seed_probe.close_gate();
        assert!(runtime.insert_seed(
            "stop-seed-id".to_string(),
            fake_share_handle(seed_probe.clone()),
        ));
        assert!(runtime.stop_seed("stop-seed-id"));
        assert_eq!(runtime.seed_ids(), Vec::<String>::new());
        seed_probe.wait_for_entered(FakeOp::Stop, 1);
        assert_eq!(seed_probe.violations(), Vec::<String>::new());
        seed_probe.open_gate();
        seed_probe.wait_for_completed(FakeOp::Stop, 1);
        assert_off_ui_op(&seed_probe, FakeOp::Stop);
        assert!(!runtime.stop_seed("stop-seed-id"));

        runtime.shutdown().wait();
    }

    #[test]
    fn run_share_start_skips_start_when_shutdown_preceded_job() {
        let runtime = DownloadRuntime::new();
        let (release, blocker) = start_blocked_job(&runtime);
        let started = Arc::new(AtomicBool::new(false));
        let started_in_start = Arc::clone(&started);
        let probe = HandleProbe::new("gated-share-handle");
        let start_probe = probe.clone();
        let state_dir = tempfile::tempdir().expect("state dir");
        let submission = runtime.spawn_share_start(
            "gated-share-id".to_string(),
            test_profile_ctx(state_dir.path()),
            move || -> Result<PreparedShare, String> {
                started_in_start.store(true, Ordering::SeqCst);
                Ok(PreparedShare {
                    handle: fake_share_handle(start_probe),
                    started: started_share(),
                })
            },
        );
        let ShareStartSubmission::Submitted(rx) = submission else {
            panic!("expected submitted share start");
        };
        drop(runtime.shutdown());
        release.send(()).expect("release blocker");
        assert!(blocker.wait_blocking().is_ok());
        let outcome = rx.wait_blocking().expect("share start completes");
        assert!(matches!(outcome, ShareStartOutcome::Unavailable));
        assert!(
            !started.load(Ordering::SeqCst),
            "start closure must not run after shutdown"
        );
        assert_eq!(probe.events(), Vec::<FakeEvent>::new());
        runtime.shutdown().wait();
    }

    #[test]
    fn finish_share_start_stops_new_handle_when_share_id_exists() {
        let runtime = DownloadRuntime::new();
        let existing_probe = HandleProbe::new("existing-share-handle");
        assert!(runtime.insert_share(
            "existing-share-id".to_string(),
            fake_share_handle(existing_probe),
        ));
        let new_probe = HandleProbe::new("existing-share-new-handle");
        let new_probe_for_start = new_probe.clone();
        let state_dir = tempfile::tempdir().expect("state dir");
        let submission = runtime.spawn_share_start(
            "existing-share-id".to_string(),
            test_profile_ctx(state_dir.path()),
            move || -> Result<PreparedShare, String> {
                Ok(PreparedShare {
                    handle: fake_share_handle(new_probe_for_start),
                    started: started_share(),
                })
            },
        );
        let ShareStartSubmission::Submitted(rx) = submission else {
            panic!("expected submitted share start");
        };
        let outcome = rx.wait_blocking().expect("share start completes");
        assert!(matches!(outcome, ShareStartOutcome::Unavailable));
        new_probe.wait_for_completed(FakeOp::Stop, 1);
        assert_off_ui_op(&new_probe, FakeOp::Stop);
        assert_eq!(runtime.share_ids(), vec!["existing-share-id".to_string()]);
        runtime.shutdown().wait();
    }

    #[test]
    fn finish_share_start_stops_handle_when_shutdown_starts_during_start() {
        let runtime = DownloadRuntime::new();
        let shutdown_runtime = runtime.clone();
        let probe = HandleProbe::new("shutdown-share-start-handle");
        let start_probe = probe.clone();
        let state_dir = tempfile::tempdir().expect("state dir");
        let submission = runtime.spawn_share_start(
            "shutdown-share-start-id".to_string(),
            test_profile_ctx(state_dir.path()),
            move || -> Result<PreparedShare, String> {
                drop(shutdown_runtime.shutdown());
                Ok(PreparedShare {
                    handle: fake_share_handle(start_probe),
                    started: started_share(),
                })
            },
        );
        let ShareStartSubmission::Submitted(rx) = submission else {
            panic!("expected submitted share start");
        };
        let outcome = rx.wait_blocking().expect("share start completes");
        assert!(matches!(outcome, ShareStartOutcome::Unavailable));
        probe.wait_for_completed(FakeOp::Stop, 1);
        assert_off_ui_op(&probe, FakeOp::Stop);
        assert_eq!(runtime.share_ids(), Vec::<String>::new());
        runtime.shutdown().wait();
    }

    #[test]
    fn finish_active_start_discards_when_active_id_appeared_during_start() {
        let runtime = DownloadRuntime::new();
        let (release, blocker) = start_blocked_job(&runtime);
        let new_probe = HandleProbe::new("active-start-collision-handle");
        let start_probe = new_probe.clone();
        let submission = runtime.spawn_active_start(
            "active-collision-id".to_string(),
            move || -> Result<ActiveHandle, String> { Ok(fake_active_handle(start_probe, true)) },
        );
        let ActiveStartSubmission::Submitted(rx) = submission else {
            panic!("expected submitted active start");
        };
        let existing_probe = HandleProbe::new("active-collision-existing-handle");
        assert!(runtime.insert_active(
            "active-collision-id".to_string(),
            fake_active_handle(existing_probe, true),
        ));
        release.send(()).expect("release blocker");
        assert!(blocker.wait_blocking().is_ok());
        let outcome = rx.wait_blocking().expect("active start completes");
        assert!(matches!(outcome, ActiveStartOutcome::Discarded));
        new_probe.wait_for_completed(FakeOp::StopPreservingFiles, 1);
        assert_off_ui_op(&new_probe, FakeOp::StopPreservingFiles);
        runtime.shutdown().wait();
    }

    #[test]
    fn finish_active_start_discards_handle_when_shutdown_starts_during_start() {
        let runtime = DownloadRuntime::new();
        let shutdown_runtime = runtime.clone();
        let probe = HandleProbe::new("active-start-shutdown-handle");
        let start_probe = probe.clone();
        let submission = runtime.spawn_active_start(
            "active-shutdown-id".to_string(),
            move || -> Result<ActiveHandle, String> {
                drop(shutdown_runtime.shutdown());
                Ok(fake_active_handle(start_probe, true))
            },
        );
        let ActiveStartSubmission::Submitted(rx) = submission else {
            panic!("expected submitted active start");
        };
        let outcome = rx.wait_blocking().expect("active start completes");
        assert!(matches!(outcome, ActiveStartOutcome::Discarded));
        probe.wait_for_completed(FakeOp::StopPreservingFiles, 1);
        assert_off_ui_op(&probe, FakeOp::StopPreservingFiles);
        assert_eq!(runtime.active_ids(), Vec::<String>::new());
        runtime.shutdown().wait();
    }

    #[test]
    fn finish_seed_start_discards_when_seed_id_appeared_during_start() {
        let runtime = DownloadRuntime::new();
        let (release, blocker) = start_blocked_job(&runtime);
        let new_probe = HandleProbe::new("seed-start-collision-handle");
        let start_probe = new_probe.clone();
        let submission = runtime.spawn_seed_start(
            "seed-collision-id".to_string(),
            move || -> Result<ShareHandle, SeedStartFailure> { Ok(fake_share_handle(start_probe)) },
        );
        let SeedStartSubmission::Submitted(rx) = submission else {
            panic!("expected submitted seed start");
        };
        let existing_probe = HandleProbe::new("seed-collision-existing-handle");
        assert!(runtime.insert_seed(
            "seed-collision-id".to_string(),
            fake_share_handle(existing_probe),
        ));
        release.send(()).expect("release blocker");
        assert!(blocker.wait_blocking().is_ok());
        let outcome = rx.wait_blocking().expect("seed start completes");
        assert!(matches!(outcome, SeedStartOutcome::Discarded));
        new_probe.wait_for_completed(FakeOp::Stop, 1);
        assert_off_ui_op(&new_probe, FakeOp::Stop);
        runtime.shutdown().wait();
    }

    #[test]
    fn finish_seed_start_discards_handle_when_shutdown_starts_during_start() {
        let runtime = DownloadRuntime::new();
        let shutdown_runtime = runtime.clone();
        let probe = HandleProbe::new("seed-start-shutdown-handle");
        let start_probe = probe.clone();
        let submission = runtime.spawn_seed_start(
            "seed-shutdown-id".to_string(),
            move || -> Result<ShareHandle, SeedStartFailure> {
                drop(shutdown_runtime.shutdown());
                Ok(fake_share_handle(start_probe))
            },
        );
        let SeedStartSubmission::Submitted(rx) = submission else {
            panic!("expected submitted seed start");
        };
        let outcome = rx.wait_blocking().expect("seed start completes");
        assert!(matches!(outcome, SeedStartOutcome::Discarded));
        probe.wait_for_completed(FakeOp::Stop, 1);
        assert_off_ui_op(&probe, FakeOp::Stop);
        runtime.shutdown().wait();
    }

    #[test]
    fn post_shutdown_jobs_run_on_fallback_worker() {
        let runtime = DownloadRuntime::new();
        runtime.shutdown().wait();
        let receiver = runtime.stop_entry_handles_then("fallback-entry-id", || {
            std::thread::current().name().map(ToString::to_string)
        });
        let thread_name = receiver.wait_blocking().expect("fallback job completes");
        assert_eq!(thread_name.as_deref(), Some(FALLBACK_NAME));
    }

    #[test]
    fn lock_running_keeps_download_runtime_lock_poison_expectation() {
        let shared = RuntimeShared {
            state: Mutex::new(RuntimeState::default()),
            jobs_cv: Condvar::new(),
            deferred: Arc::new(DeferredWakers::new()),
        };
        let poison = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = shared.state.lock().expect("test state lock");
            panic!("poison runtime state");
        }));
        assert!(poison.is_err(), "test lock guard must poison state");
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = shared.lock_running();
        }))
        .expect_err("poisoned runtime state must panic");
        let message = panic_payload_message(panic.as_ref());
        assert!(
            message.contains("download runtime lock poisoned"),
            "unexpected panic message: {message}"
        );
    }

    fn panic_payload_message(payload: &(dyn std::any::Any + Send)) -> String {
        if let Some(message) = payload.downcast_ref::<String>() {
            return message.clone();
        }
        payload
            .downcast_ref::<&str>()
            .map_or_default(|message| (*message).to_string())
    }
}
