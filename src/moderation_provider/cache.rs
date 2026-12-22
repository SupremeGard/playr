use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};

use sha2::{Digest, Sha256};

use super::{ImageVerdict, MAX_CACHE_ENTRIES};

pub(super) fn cache_key(url: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(url.as_bytes());
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        hex.push(char::from(HEX[usize::from(byte >> 4)]));
        hex.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    hex
}

pub(super) struct VerdictCache {
    pub(super) entries: HashMap<String, ImageVerdict>,
    pub(super) order: VecDeque<String>,
}

impl VerdictCache {
    pub(super) fn new() -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    pub(super) fn get(&self, url: &str) -> Option<ImageVerdict> {
        self.entries.get(&cache_key(url)).copied()
    }

    pub(super) fn insert(&mut self, url: &str, verdict: ImageVerdict) {
        let key = cache_key(url);
        if let Some(slot) = self.entries.get_mut(&key) {
            *slot = verdict;
            return;
        }
        if self.entries.len() >= MAX_CACHE_ENTRIES
            && let Some(oldest) = self.order.pop_front()
        {
            self.entries.remove(&oldest);
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, verdict);
    }
}

fn verdict_cache() -> &'static Mutex<VerdictCache> {
    static CACHE: OnceLock<Mutex<VerdictCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(VerdictCache::new()))
}

pub(super) fn cache_get(url: &str) -> Option<ImageVerdict> {
    let cache = verdict_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    cache.get(url)
}

pub(super) fn cache_put(url: &str, verdict: ImageVerdict) {
    let mut cache = verdict_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    cache.insert(url, verdict);
}
