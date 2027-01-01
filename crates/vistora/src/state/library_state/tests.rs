use super::*;
fn library_state_fixture() -> super::LibraryState {
    super::LibraryState {
        library: Vec::new(),
        library_dirs: Vec::new(),
        library_state: super::LoadState::Ready,
        library_generation: 0,
        library_scan_report: super::library_service::ScanReport::default(),
        library_scan_progress: super::library_service::ScanProgress::default(),
        library_scan_cancel: None,
        library_sizes: std::collections::BTreeMap::new(),
        duplicate_view: false,
        duplicate_hashes: super::library_service::HashCache::new(),
        duplicate_hash_running: false,
        duplicate_hash_progress: super::library_service::HashProgress::default(),
        duplicate_hash_generation: 0,
        duplicate_hash_cancel: None,
        duplicate_hash_message: None,
        duplicate_hash_playback_blocked: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
            false,
        )),
        pool_rev: 0,
    }
}
fn scan_test_file_hash(path: &str, sha256: &str, size: u64) -> super::library_service::FileHash {
    super::library_service::FileHash {
        path: path.to_string(),
        sha256: sha256.to_string(),
        size: Some(size),
        modified: None,
    }
}

mod hashing;
mod scan;
