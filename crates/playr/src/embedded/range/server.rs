use std::io::Write as _;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use std::net::{Shutdown, SocketAddr, TcpListener};
use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::{Arc, Mutex};

use tracing::debug;

use crate::media_limit::MediaByteBudget;

use super::http::{
    HEAD_READ_TIMEOUT, SHUTDOWN_POLL_INTERVAL, WRITE_TIMEOUT, configure_stream, read_request_head,
    resolve_range, respond_status, response_head,
};
use super::{RangeAuth, ServedFile, parse_request_head};

pub(in crate::embedded) const CHUNK_BYTES: usize = 64 * 1024;
pub(super) const MAX_CONCURRENT_CONNECTIONS: usize = 12;
const WAKE_CONNECT_TIMEOUT: Duration = Duration::from_millis(500);
const ACCEPT_ERROR_BACKOFF: Duration = Duration::from_millis(50);

struct RangeShared {
    handle: tokio::runtime::Handle,
    torrent: Arc<librqbit::ManagedTorrent>,
    file: ServedFile,
    auth: Arc<RangeAuth>,
    budget: Arc<MediaByteBudget>,
    shutdown: Arc<AtomicBool>,
}

impl RangeShared {
    fn is_shutdown(&self) -> bool {
        self.shutdown.load(Ordering::Acquire)
    }
}

pub(in crate::embedded) struct RangeServerConfig {
    pub(in crate::embedded) handle: tokio::runtime::Handle,
    pub(in crate::embedded) torrent: Arc<librqbit::ManagedTorrent>,
    pub(in crate::embedded) file: ServedFile,
    pub(in crate::embedded) auth: Arc<RangeAuth>,
    pub(in crate::embedded) budget: Arc<MediaByteBudget>,
}

pub(in crate::embedded) struct RangeServer {
    addr: SocketAddr,
    shutdown: Arc<AtomicBool>,
    workers: Arc<RangeWorkers>,
    accept: Option<std::thread::JoinHandle<()>>,
    #[cfg(test)]
    listener_closed: Arc<AtomicBool>,
}

impl RangeServer {
    pub(in crate::embedded) fn spawn(
        listener: TcpListener,
        config: RangeServerConfig,
    ) -> std::io::Result<Self> {
        let shutdown = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(RangeShared {
            handle: config.handle,
            torrent: config.torrent,
            file: config.file,
            auth: config.auth,
            budget: config.budget,
            shutdown: Arc::clone(&shutdown),
        });
        let handler = move |stream: TcpStream| serve_connection(stream, &shared);
        Self::spawn_with_handler(listener, shutdown, handler)
    }

    pub(super) fn spawn_with_handler<F>(
        listener: TcpListener,
        shutdown: Arc<AtomicBool>,
        handler: F,
    ) -> std::io::Result<Self>
    where
        F: Fn(TcpStream) + Send + Sync + 'static,
    {
        let addr = listener.local_addr()?;
        let workers = Arc::new(RangeWorkers::default());
        let handler = Arc::new(handler);
        #[cfg(test)]
        let listener_closed = Arc::new(AtomicBool::new(false));
        #[cfg(test)]
        let accept_listener_closed = Arc::clone(&listener_closed);
        let accept = {
            let shutdown = Arc::clone(&shutdown);
            let workers = Arc::clone(&workers);
            std::thread::Builder::new()
                .name("playr-range-accept".to_string())
                .spawn(move || {
                    accept_loop(&listener, &shutdown, &workers, &handler);
                    drop(listener);
                    #[cfg(test)]
                    accept_listener_closed.store(true, Ordering::Release);
                })?
        };
        Ok(Self {
            addr,
            shutdown,
            workers,
            accept: Some(accept),
            #[cfg(test)]
            listener_closed,
        })
    }

    pub(in crate::embedded) fn stop(&mut self) {
        if self.accept.is_none() {
            return;
        }
        self.shutdown.store(true, Ordering::SeqCst);
        if let Some(accept) = self.accept.take() {
            if let Err(error) = TcpStream::connect_timeout(&self.addr, WAKE_CONNECT_TIMEOUT) {
                debug!(%error, "could not wake torrent range server accept loop");
            }
            if accept.join().is_err() {
                debug!("torrent range server accept thread panicked");
            }
        }
        self.workers.stop_and_join();
    }

    #[cfg(test)]
    pub(super) fn listener_closed(&self) -> bool {
        self.listener_closed.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(super) fn active_connections(&self) -> usize {
        self.workers.active.load(Ordering::Acquire)
    }
}

impl Drop for RangeServer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Default)]
struct RangeWorkers {
    active: AtomicUsize,
    state: Mutex<WorkerState>,
    next_id: AtomicU64,
}

#[derive(Default)]
struct WorkerState {
    sockets: Vec<(u64, TcpStream)>,
    handles: Vec<std::thread::JoinHandle<()>>,
}

impl RangeWorkers {
    fn try_acquire(self: &Arc<Self>, stream: &TcpStream) -> Option<ConnectionSlot> {
        let acquired = self
            .active
            .try_update(Ordering::AcqRel, Ordering::Acquire, |active| {
                (active < MAX_CONCURRENT_CONNECTIONS).then_some(active + 1)
            })
            .is_ok();
        if !acquired {
            return None;
        }
        let Ok(cancel_socket) = stream.try_clone() else {
            self.active.fetch_sub(1, Ordering::AcqRel);
            return None;
        };
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.state
            .lock()
            .expect("range worker state poisoned")
            .sockets
            .push((id, cancel_socket));
        Some(ConnectionSlot {
            workers: Arc::clone(self),
            id,
        })
    }

    fn register_handle(&self, handle: std::thread::JoinHandle<()>) {
        let finished = {
            let mut state = self.state.lock().expect("range worker state poisoned");
            let mut finished = Vec::new();
            let mut running = Vec::with_capacity(state.handles.len() + 1);
            for handle in state.handles.drain(..) {
                if handle.is_finished() {
                    finished.push(handle);
                } else {
                    running.push(handle);
                }
            }
            running.push(handle);
            state.handles = running;
            finished
        };
        for handle in finished {
            if handle.join().is_err() {
                debug!("torrent range connection worker panicked");
            }
        }
    }

    fn stop_and_join(&self) {
        let handles = {
            let mut state = self.state.lock().expect("range worker state poisoned");
            for (_, socket) in &state.sockets {
                if let Err(error) = socket.shutdown(Shutdown::Both) {
                    debug!(%error, "could not shut down range connection socket");
                }
            }
            state.sockets.clear();
            std::mem::take(&mut state.handles)
        };
        for handle in handles {
            if handle.join().is_err() {
                debug!("torrent range connection worker panicked");
            }
        }
    }
}

struct ConnectionSlot {
    workers: Arc<RangeWorkers>,
    id: u64,
}

impl Drop for ConnectionSlot {
    fn drop(&mut self) {
        {
            let mut state = self
                .workers
                .state
                .lock()
                .expect("range worker state poisoned");
            if let Some(index) = state.sockets.iter().position(|(id, _)| *id == self.id) {
                state.sockets.swap_remove(index);
            }
        }
        self.workers.active.fetch_sub(1, Ordering::AcqRel);
    }
}

fn accept_loop<F>(
    listener: &TcpListener,
    shutdown: &Arc<AtomicBool>,
    workers: &Arc<RangeWorkers>,
    handler: &Arc<F>,
) where
    F: Fn(TcpStream) + Send + Sync + 'static,
{
    while !shutdown.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                if shutdown.load(Ordering::Acquire) {
                    break;
                }
                spawn_worker(stream, workers, handler);
            }
            Err(error) => {
                if shutdown.load(Ordering::Acquire) {
                    break;
                }
                debug!(%error, "torrent range server accept failed; retrying");
                std::thread::sleep(ACCEPT_ERROR_BACKOFF);
            }
        }
    }
}

fn spawn_worker<F>(stream: TcpStream, workers: &Arc<RangeWorkers>, handler: &Arc<F>)
where
    F: Fn(TcpStream) + Send + Sync + 'static,
{
    let Some(slot) = workers.try_acquire(&stream) else {
        return;
    };
    let handler = Arc::clone(handler);
    let spawned = std::thread::Builder::new()
        .name("playr-range-conn".to_string())
        .spawn(move || {
            let _slot = slot;
            handler(stream);
        });
    match spawned {
        Ok(handle) => workers.register_handle(handle),
        Err(error) => debug!(%error, "could not spawn torrent range connection worker"),
    }
}

fn serve_connection(mut stream: TcpStream, shared: &RangeShared) {
    if shared.is_shutdown() || configure_stream(&stream, HEAD_READ_TIMEOUT, WRITE_TIMEOUT).is_err()
    {
        return;
    }
    let Some(head_text) = read_request_head(&mut stream, &shared.shutdown, HEAD_READ_TIMEOUT)
    else {
        return;
    };
    let Some(request) = parse_request_head(&head_text) else {
        respond_status(&mut stream, "400 Bad Request");
        return;
    };
    if request.method != "GET" && request.method != "HEAD" {
        respond_status(&mut stream, "405 Method Not Allowed");
        return;
    }
    if let Err(status) = shared.auth.authorize(&request) {
        respond_status(&mut stream, status);
        return;
    }
    let Some((status, start, end)) =
        resolve_range(&mut stream, request.range.as_deref(), shared.file.len)
    else {
        return;
    };
    let length = end.saturating_sub(start);
    if request.method == "GET" && length > 0 && shared.budget.remaining() == 0 {
        respond_status(&mut stream, "503 Service Unavailable");
        return;
    }
    let response = response_head(status, start, end, shared.file.len);
    if stream.write_all(response.as_bytes()).is_err() {
        return;
    }
    if request.method == "HEAD" || length == 0 || shared.is_shutdown() {
        return;
    }
    stream_body(stream, shared, start, length);
}

enum ChunkRead {
    Bytes(usize),
    TimedOut,
    Stop,
}

async fn read_budgeted_chunk(
    reader: &mut (impl tokio::io::AsyncRead + Unpin),
    buf: &mut [u8],
    budget: &MediaByteBudget,
    want: u64,
) -> ChunkRead {
    use tokio::io::AsyncReadExt as _;

    let Ok(grant) = budget.try_reserve(want) else {
        return ChunkRead::Stop;
    };
    let len = usize::try_from(grant).unwrap_or(buf.len());
    match tokio::time::timeout(SHUTDOWN_POLL_INTERVAL, reader.read(&mut buf[..len])).await {
        Ok(Ok(0)) => {
            budget.refund(grant);
            ChunkRead::Stop
        }
        Ok(Ok(n)) => {
            budget.refund(grant.saturating_sub(n as u64));
            ChunkRead::Bytes(n)
        }
        Ok(Err(error)) => {
            debug!(%error, "torrent stream read failed");
            budget.refund(grant);
            ChunkRead::Stop
        }
        Err(_) => {
            budget.refund(grant);
            ChunkRead::TimedOut
        }
    }
}

fn stream_body(mut writer: TcpStream, shared: &RangeShared, start: u64, length: u64) {
    use tokio::io::AsyncSeekExt as _;

    let handle = shared.handle.clone();
    let torrent = Arc::clone(&shared.torrent);
    let shutdown = Arc::clone(&shared.shutdown);
    let budget = Arc::clone(&shared.budget);
    let file = shared.file;
    handle.block_on(async move {
        let mut file_stream = match torrent.stream(file.id).await {
            Ok(stream) => stream,
            Err(e) => {
                debug!(%e, "could not open torrent stream");
                return;
            }
        };
        if start > 0 {
            let mut seeked = false;
            while !shutdown.load(Ordering::Acquire) {
                match tokio::time::timeout(
                    SHUTDOWN_POLL_INTERVAL,
                    file_stream.seek(std::io::SeekFrom::Start(start)),
                )
                .await
                {
                    Ok(Ok(_)) => {
                        seeked = true;
                        break;
                    }
                    Ok(Err(e)) => {
                        debug!(%e, "torrent stream seek failed");
                        return;
                    }
                    Err(_) => {}
                }
            }
            if !seeked {
                return;
            }
        }
        let mut remaining = length;
        let mut buf = vec![0u8; CHUNK_BYTES];
        while remaining > 0 && !shutdown.load(Ordering::Acquire) {
            let want = remaining.min(buf.len() as u64);
            match read_budgeted_chunk(&mut file_stream, &mut buf, &budget, want).await {
                ChunkRead::Bytes(n) => {
                    if shutdown.load(Ordering::Acquire) || writer.write_all(&buf[..n]).is_err() {
                        break;
                    }
                    remaining -= n as u64;
                }
                ChunkRead::TimedOut => {}
                ChunkRead::Stop => break,
            }
        }
    });
}
