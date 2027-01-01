use std::fmt;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::AtomicBool;
#[cfg(feature = "vistora-tests")]
use std::sync::atomic::AtomicUsize;
#[cfg(any(test, feature = "vistora-tests"))]
use std::sync::atomic::Ordering;
#[cfg(any(test, feature = "vistora-tests"))]
use std::sync::{Condvar, Mutex};
use std::thread;
use std::time::Duration;
#[cfg(feature = "vistora-tests")]
use std::time::Instant;

use crate::services::error::ServiceError;

use super::loopback_http;
#[cfg(test)]
use super::worker_join::GatedJoinProbe;
use super::worker_join::WorkerJoin;

mod http;
mod playlist;
mod server;
mod shared;
#[cfg(test)]
mod tests;
mod upstream;
mod url;

use self::shared::Shared;

const WAKE_TIMEOUT: Duration = Duration::from_millis(50);

#[cfg(feature = "vistora-tests")]
static LIVE_SESSIONS: AtomicUsize = AtomicUsize::new(0);

#[cfg(feature = "vistora-tests")]
fn note_session_started() {
    LIVE_SESSIONS.fetch_add(1, Ordering::AcqRel);
}

#[cfg(not(feature = "vistora-tests"))]
const fn note_session_started() {}

#[cfg(feature = "vistora-tests")]
static LIVE_SESSIONS_CHANGED: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

#[cfg(feature = "vistora-tests")]
static REAPERS_IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

#[cfg(feature = "vistora-tests")]
fn note_reaper_started() {
    REAPERS_IN_FLIGHT.fetch_add(1, Ordering::AcqRel);
}

#[cfg(not(feature = "vistora-tests"))]
const fn note_reaper_started() {}

#[cfg(feature = "vistora-tests")]
fn note_reaper_finished() {
    let _ = REAPERS_IN_FLIGHT.fetch_sub(1, Ordering::AcqRel);
    note_session_ended();
}

#[cfg(not(feature = "vistora-tests"))]
const fn note_reaper_finished() {}

#[cfg(feature = "vistora-tests")]
fn note_session_ended() {
    let _ = LIVE_SESSIONS.fetch_sub(1, Ordering::AcqRel);
    let _guard = LIVE_SESSIONS_CHANGED
        .0
        .lock()
        .expect("live session wait lock poisoned");
    LIVE_SESSIONS_CHANGED.1.notify_all();
}

#[cfg(not(feature = "vistora-tests"))]
const fn note_session_ended() {}

#[cfg(feature = "vistora-tests")]
const LIVE_SESSION_WAIT_TIMEOUT: Duration = Duration::from_secs(10);

#[cfg(feature = "vistora-tests")]
fn wait_for_live_sessions(label: &str, mut ready: impl FnMut() -> bool) {
    let mut guard = LIVE_SESSIONS_CHANGED
        .0
        .lock()
        .expect("live session wait lock poisoned");
    let deadline = Instant::now() + LIVE_SESSION_WAIT_TIMEOUT;
    while !ready() {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        let (next_guard, wait) = LIVE_SESSIONS_CHANGED
            .1
            .wait_timeout(guard, remaining)
            .expect("live session wait lock poisoned");
        guard = next_guard;
        if wait.timed_out() && !ready() {
            break;
        }
    }
    if !ready() {
        let live = LIVE_SESSIONS.load(Ordering::Acquire);
        let reapers = REAPERS_IN_FLIGHT.load(Ordering::Acquire);
        panic!("timed out waiting for {label}: live sessions {live}, reapers in flight {reapers}");
    }
    drop(guard);
}

#[cfg(feature = "vistora-tests")]
pub(crate) fn wait_for_live_sessions_at_most(max_live: usize) {
    let label = format!("live sessions at most {max_live}");
    wait_for_live_sessions(&label, || {
        LIVE_SESSIONS.load(Ordering::Acquire) <= max_live
            && REAPERS_IN_FLIGHT.load(Ordering::Acquire) == 0
    });
}

#[cfg(feature = "vistora-tests")]
pub(crate) fn wait_for_live_sessions_settled() -> usize {
    wait_for_live_sessions("live sessions to settle", || {
        REAPERS_IN_FLIGHT.load(Ordering::Acquire) == 0
    });
    LIVE_SESSIONS.load(Ordering::Acquire)
}

#[cfg(test)]
pub(crate) struct ListenerClosed {
    closed: AtomicBool,
    ready: (Mutex<()>, Condvar),
}

#[cfg(test)]
impl ListenerClosed {
    fn new() -> Self {
        Self {
            closed: AtomicBool::new(false),
            ready: (Mutex::new(()), Condvar::new()),
        }
    }

    fn mark(&self) {
        self.closed.store(true, Ordering::Release);
        let _guard = self
            .ready
            .0
            .lock()
            .expect("listener closed wait lock poisoned");
        self.ready.1.notify_all();
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    pub(crate) fn wait_closed(&self) {
        let mut guard = self
            .ready
            .0
            .lock()
            .expect("listener closed wait lock poisoned");
        while !self.closed.load(Ordering::Acquire) {
            guard = self
                .ready
                .1
                .wait(guard)
                .expect("listener closed wait lock poisoned");
        }
        drop(guard);
    }
}

#[must_use]
pub(crate) fn should_proxy(source_url: &str) -> bool {
    url::should_proxy(source_url)
}

#[must_use]
pub(crate) const fn remote_video_limit() -> u64 {
    playr::backend::media_limit::remote_video_limit()
}

pub(crate) struct RangeProxySession {
    shared: Arc<Shared>,
    accept_join: Option<WorkerJoin>,
    #[cfg(test)]
    listener_closed: Arc<ListenerClosed>,
}

const _: () = {
    const fn assert_send<T: Send>() {}
    assert_send::<RangeProxySession>();
};

impl RangeProxySession {
    pub(crate) fn start(limit: u64) -> Result<Self, ServiceError> {
        Self::start_with(limit, false)
    }

    #[cfg(test)]
    pub(crate) fn start_fixture(limit: u64) -> Result<Self, ServiceError> {
        Self::start_with(limit, true)
    }

    fn start_with(limit: u64, allow_loopback_references: bool) -> Result<Self, ServiceError> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|error| {
            ServiceError::io_with_context(
                format!("could not bind media proxy listener: {error}"),
                &error,
            )
        })?;
        let port = listener
            .local_addr()
            .map_err(|error| {
                ServiceError::io_with_context(
                    format!("could not read media proxy address: {error}"),
                    &error,
                )
            })?
            .port();
        let _ = listener.set_nonblocking(true);
        let token = loopback_http::random_token()?;
        let shared = Arc::new(Shared::new(port, token, limit, allow_loopback_references));
        let accept_shared = Arc::clone(&shared);
        #[cfg(test)]
        let listener_closed = Arc::new(ListenerClosed::new());
        #[cfg(test)]
        let accept_listener_closed = Arc::clone(&listener_closed);
        let accept_join = thread::Builder::new()
            .name("vistora-media-proxy".to_string())
            .spawn(move || {
                server::accept_loop(accept_shared, listener);
                #[cfg(test)]
                accept_listener_closed.mark();
            })
            .map_err(|error| {
                ServiceError::io_with_context(
                    format!("could not start media proxy accept thread: {error}"),
                    &error,
                )
            })?;
        note_session_started();
        Ok(Self {
            shared,
            accept_join: Some(WorkerJoin::new(accept_join)),
            #[cfg(test)]
            listener_closed,
        })
    }

    pub(crate) fn register_source(&self, source_url: &str) -> Result<String, ServiceError> {
        self.shared.register_remote_source(source_url)
    }

    #[cfg(test)]
    pub(super) fn register_fixture_source(&self, source_url: &str) -> Result<String, ServiceError> {
        self.shared.register_fixture_source(source_url)
    }

    #[cfg(test)]
    pub(super) fn active_connections(&self) -> usize {
        self.shared.active_connections()
    }

    #[cfg(test)]
    pub(super) fn upstream_count(&self) -> usize {
        self.shared.upstream_count()
    }

    #[cfg(test)]
    pub(super) fn budget_used(&self) -> u64 {
        self.shared.budget.used()
    }

    #[cfg(test)]
    pub(crate) fn listener_closed_flag(&self) -> Arc<ListenerClosed> {
        Arc::clone(&self.listener_closed)
    }

    #[cfg(test)]
    pub(crate) fn test_attach_join_probe(&mut self, probe: Arc<GatedJoinProbe>) {
        self.accept_join
            .as_mut()
            .expect("range proxy accept thread active")
            .attach_probe(probe);
    }

    #[cfg(all(test, feature = "vistora-tests"))]
    pub(crate) fn port(&self) -> u16 {
        self.shared.port
    }
}

impl Drop for RangeProxySession {
    fn drop(&mut self) {
        self.shared.request_shutdown();
        let address = SocketAddr::from(([127, 0, 0, 1], self.shared.port));
        let _ = TcpStream::connect_timeout(&address, WAKE_TIMEOUT);
        self.shared.shutdown_active_sockets();
        self.shared.clear_upstreams();
        if let Some(join) = self.accept_join.take() {
            note_reaper_started();
            join.retire("vistora-media-proxy-reaper", |_| note_reaper_finished());
        } else {
            note_session_ended();
        }
    }
}

impl fmt::Debug for RangeProxySession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = formatter.debug_struct("RangeProxySession");
        debug
            .field("port", &self.shared.port)
            .field("token", &"<redacted>")
            .field("upstreams", &"<redacted>")
            .field("budget", &self.shared.budget)
            .field("shutdown", &self.shared.shutdown_requested())
            .field(
                "accept_thread",
                &self.accept_join.as_ref().map(|_| "<thread>"),
            );
        #[cfg(test)]
        debug.field("listener_closed", &self.listener_closed.is_closed());
        debug.finish()
    }
}
