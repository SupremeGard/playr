use std::collections::HashMap;
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use playr::backend::media_limit::MediaByteBudget;

use super::playlist::PlaylistRewriteError;
use super::url;
use crate::services::error::ServiceError;

pub(super) const MAX_UPSTREAM_SOURCES: usize = 100_000;
const MAX_CONCURRENT_CONNECTIONS: usize = 16;

struct Registry {
    next_id: u64,
    entries: HashMap<u64, String>,
    ids: HashMap<String, u64>,
}

impl Registry {
    fn new() -> Self {
        Self {
            next_id: 1,
            entries: HashMap::new(),
            ids: HashMap::new(),
        }
    }
}

pub(super) struct Limiter {
    active: AtomicUsize,
    max: usize,
}

impl Limiter {
    const fn new(max: usize) -> Self {
        Self {
            active: AtomicUsize::new(0),
            max,
        }
    }

    #[cfg(test)]
    pub(super) fn active(&self) -> usize {
        self.active.load(Ordering::Acquire)
    }

    pub(super) fn try_acquire(self: &Arc<Self>) -> Option<ConnectionSlot> {
        let mut active = self.active.load(Ordering::Acquire);
        loop {
            if active >= self.max {
                return None;
            }
            match self.active.compare_exchange_weak(
                active,
                active + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    return Some(ConnectionSlot {
                        limiter: Arc::clone(self),
                    });
                }
                Err(current) => active = current,
            }
        }
    }
}

pub(super) struct ConnectionSlot {
    limiter: Arc<Limiter>,
}

impl Drop for ConnectionSlot {
    fn drop(&mut self) {
        let _ = self.limiter.active.fetch_sub(1, Ordering::AcqRel);
    }
}

pub(super) struct SocketGuard<'a> {
    shared: &'a Shared,
    id: u64,
}

impl Drop for SocketGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut sockets) = self.shared.active_sockets.lock() {
            sockets.remove(&self.id);
        }
    }
}

pub(super) struct Shared {
    pub(super) port: u16,
    pub(super) token: String,
    pub(super) budget: Arc<MediaByteBudget>,
    pub(super) shutdown: AtomicBool,
    pub(super) agent: ureq::Agent,
    pub(super) limiter: Arc<Limiter>,
    allow_loopback_references: bool,
    upstreams: Mutex<Registry>,
    active_sockets: Mutex<HashMap<u64, TcpStream>>,
    next_connection_id: AtomicU64,
}

impl Shared {
    pub(super) fn new(
        port: u16,
        token: String,
        limit: u64,
        allow_loopback_references: bool,
    ) -> Self {
        Self {
            port,
            token,
            budget: Arc::new(MediaByteBudget::new(limit)),
            shutdown: AtomicBool::new(false),
            agent: super::upstream::build_agent(allow_loopback_references),
            limiter: Arc::new(Limiter::new(MAX_CONCURRENT_CONNECTIONS)),
            allow_loopback_references,
            upstreams: Mutex::new(Registry::new()),
            active_sockets: Mutex::new(HashMap::new()),
            next_connection_id: AtomicU64::new(1),
        }
    }

    fn proxy_url(&self, id: u64, filename: &str) -> String {
        format!(
            "http://127.0.0.1:{}/p/{}/{id}/{filename}",
            self.port, self.token
        )
    }

    fn insert_upstream(&self, source_url: &str) -> Result<String, ServiceError> {
        let filename = url::safe_filename(source_url);
        let id = {
            let mut registry = self
                .upstreams
                .lock()
                .expect("range proxy source map lock poisoned");
            if let Some(&id) = registry.ids.get(source_url) {
                id
            } else {
                if registry.entries.len() >= MAX_UPSTREAM_SOURCES {
                    return Err(ServiceError::External(
                        "too many proxied media sources".to_string(),
                    ));
                }
                let id = registry.next_id;
                registry.next_id = id.checked_add(1).ok_or_else(|| {
                    ServiceError::External("proxied media source ids exhausted".to_string())
                })?;
                registry.entries.insert(id, source_url.to_string());
                registry.ids.insert(source_url.to_string(), id);
                id
            }
        };
        Ok(self.proxy_url(id, &filename))
    }

    pub(super) fn register_remote_source(&self, source_url: &str) -> Result<String, ServiceError> {
        if !url::should_proxy(source_url) {
            return Err(ServiceError::Validation(
                "media proxy only accepts remote HTTP(S) sources".to_string(),
            ));
        }
        self.insert_upstream(source_url)
    }

    #[cfg(test)]
    pub(super) fn register_fixture_source(&self, source_url: &str) -> Result<String, ServiceError> {
        if !url::validate_http_url(source_url) {
            return Err(ServiceError::Validation(
                "media proxy only accepts HTTP(S) sources".to_string(),
            ));
        }
        self.insert_upstream(source_url)
    }

    pub(super) fn register_playlist_reference(
        &self,
        base_url: &str,
        resolved_url: &str,
    ) -> Result<String, PlaylistRewriteError> {
        if !url::validate_http_url(resolved_url) {
            return Err(PlaylistRewriteError::InvalidReference);
        }
        if url::is_loopback_target(resolved_url)
            && !(self.allow_loopback_references && url::same_origin(base_url, resolved_url))
        {
            return Err(PlaylistRewriteError::LoopbackReference);
        }
        self.insert_upstream(resolved_url)
            .map_err(|_| PlaylistRewriteError::RegistrationFailed)
    }

    pub(super) fn redirect_target_allowed(&self, from: &str, target: &str) -> bool {
        url::redirect_target_allowed(from, target, self.allow_loopback_references)
    }

    pub(super) fn lookup_upstream(&self, id: u64) -> Option<String> {
        self.upstreams
            .lock()
            .expect("range proxy source map lock poisoned")
            .entries
            .get(&id)
            .cloned()
    }

    pub(super) fn shutdown_requested(&self) -> bool {
        self.shutdown.load(Ordering::SeqCst)
    }

    pub(super) fn request_shutdown(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
    }

    pub(super) fn shutdown_active_sockets(&self) {
        let Ok(mut active) = self.active_sockets.lock() else {
            return;
        };
        let sockets = std::mem::take(&mut *active);
        drop(active);
        for socket in sockets.into_values() {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }

    pub(super) fn clear_upstreams(&self) {
        if let Ok(mut registry) = self.upstreams.lock() {
            registry.entries.clear();
            registry.ids.clear();
        }
    }

    #[cfg(test)]
    pub(super) fn upstream_count(&self) -> usize {
        self.upstreams
            .lock()
            .expect("range proxy source map lock poisoned")
            .entries
            .len()
    }

    #[cfg(test)]
    pub(super) fn active_connections(&self) -> usize {
        self.limiter.active()
    }

    pub(super) fn track_socket<'a>(&'a self, stream: &TcpStream) -> Option<SocketGuard<'a>> {
        let clone = stream.try_clone().ok()?;
        let id = self.next_connection_id.fetch_add(1, Ordering::Relaxed);
        let mut sockets = self
            .active_sockets
            .lock()
            .expect("range proxy socket map lock poisoned");
        if self.shutdown_requested() {
            drop(sockets);
            let _ = clone.shutdown(Shutdown::Both);
            return None;
        }
        sockets.insert(id, clone);
        drop(sockets);
        Some(SocketGuard { shared: self, id })
    }
}
