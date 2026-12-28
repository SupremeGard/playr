use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use super::super::services::MediaRef;
use super::super::services::library_service;
use super::load_state::LoadState;

pub(crate) const fn library_generation_is_current(captured: u64, current: u64) -> bool {
    captured == current
}

pub(crate) const fn duplicate_hash_generation_is_current(captured: u64, current: u64) -> bool {
    captured == current
}

#[derive(Debug)]
#[expect(
    clippy::struct_field_names,
    reason = "the `library_` prefix separates library control state from duplicate-hash and view state"
)]
pub(crate) struct LibraryState {
    pub(crate) library: Vec<MediaRef>,
    pub(crate) library_dirs: Vec<String>,
    pub(crate) library_state: LoadState,
    pub(crate) library_generation: u64,
    pub(crate) library_scan_report: library_service::ScanReport,
    pub(crate) library_scan_progress: library_service::ScanProgress,
    pub(crate) library_scan_cancel: Option<library_service::CancelToken>,
    pub(crate) library_sizes: BTreeMap<String, u64>,
    pub(crate) duplicate_view: bool,
    pub(crate) duplicate_hashes: library_service::HashCache,
    pub(crate) duplicate_hash_running: bool,
    pub(crate) duplicate_hash_progress: library_service::HashProgress,
    pub(crate) duplicate_hash_generation: u64,
    pub(crate) duplicate_hash_cancel: Option<library_service::CancelToken>,
    pub(crate) duplicate_hash_message: Option<String>,
    pub(crate) duplicate_hash_playback_blocked: std::sync::Arc<AtomicBool>,
    pub(crate) pool_rev: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HashStartGate {
    pub(crate) locked: bool,
    pub(crate) opted_in: bool,
    pub(crate) playback_active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HashStart {
    RefusedSilently,
    RefusedWithMessage,
    Ready(Vec<library_service::HashTarget>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScanApplied {
    Stale,
    Complete,
    Cancelled,
}

impl LibraryState {
    pub(crate) const fn bump_pool_rev(&mut self) {
        self.pool_rev = self.pool_rev.wrapping_add(1);
    }

    pub(crate) fn note_scan_progress(&mut self, snapshot: library_service::ScanProgress) -> bool {
        std::mem::replace(&mut self.library_scan_progress, snapshot) != snapshot
    }

    pub(crate) const fn hash_poll_active(&self, generation: u64) -> bool {
        duplicate_hash_generation_is_current(generation, self.duplicate_hash_generation)
            && self.duplicate_hash_running
    }

    pub(crate) fn note_hash_progress(&mut self, snapshot: library_service::HashProgress) -> bool {
        std::mem::replace(&mut self.duplicate_hash_progress, snapshot) != snapshot
    }

    pub(crate) fn hash_start(&mut self, gate: HashStartGate) -> HashStart {
        if gate.locked || !gate.opted_in || self.duplicate_hash_running {
            return HashStart::RefusedSilently;
        }
        if gate.playback_active {
            self.duplicate_hash_message = Some(
                "Hashing will not run while playback is active \u{2014} stop playback, then choose Hash candidates."
                    .to_string(),
            );
            return HashStart::RefusedWithMessage;
        }
        if self.library_state == LoadState::Loading {
            self.duplicate_hash_message =
                Some("Wait for the library scan to finish, then hash candidates.".to_string());
            return HashStart::RefusedWithMessage;
        }
        let targets = self.hash_targets();
        if targets.is_empty() {
            self.duplicate_hash_message =
                Some("No same-size duplicate candidates to hash.".to_string());
            HashStart::RefusedWithMessage
        } else {
            HashStart::Ready(targets)
        }
    }

    pub(crate) fn cancel_scan(&mut self) {
        if let Some(token) = &self.library_scan_cancel {
            token.cancel();
        }
    }

    pub(crate) fn begin_scan(&mut self) -> (u64, library_service::CancelToken) {
        self.library_state = LoadState::Loading;
        self.library_generation += 1;
        let generation = self.library_generation;
        if let Some(previous) = self.library_scan_cancel.take() {
            previous.cancel();
        }
        let cancel = library_service::CancelToken::new();
        self.library_scan_cancel = Some(cancel.clone());
        self.library_scan_progress = library_service::ScanProgress::default();
        (generation, cancel)
    }

    pub(crate) fn is_scan_current(&self, generation: u64) -> bool {
        library_generation_is_current(generation, self.library_generation)
            && self.library_state == LoadState::Loading
    }

    pub(crate) fn apply_scan_outcome(
        &mut self,
        generation: u64,
        dirs: Vec<String>,
        outcome: library_service::IndexedScanOutcome,
    ) -> ScanApplied {
        if !library_generation_is_current(generation, self.library_generation) {
            return ScanApplied::Stale;
        }
        self.library_scan_cancel = None;
        self.library_scan_progress = library_service::ScanProgress::default();
        match outcome {
            library_service::IndexedScanOutcome::Complete(items, scan_report, sizes) => {
                self.library_dirs = dirs;
                self.library = items;
                self.library_sizes = sizes;
                self.library_scan_report = scan_report;
                library_service::prune_stale_hashes(
                    &mut self.duplicate_hashes,
                    &self.library,
                    &self.library_sizes,
                );
                self.library_state = LoadState::Ready;
                ScanApplied::Complete
            }
            library_service::IndexedScanOutcome::Cancelled => {
                self.library_state = LoadState::Ready;
                ScanApplied::Cancelled
            }
        }
    }

    pub(crate) fn set_duplicate_hash_playback_blocked(&self, blocked: bool) {
        self.duplicate_hash_playback_blocked
            .store(blocked, Ordering::Relaxed);
    }

    pub(crate) const fn toggle_duplicate_view(&mut self) {
        self.duplicate_view = !self.duplicate_view;
    }

    pub(crate) fn stop_hashing(&mut self) {
        let was_running = self.duplicate_hash_running;
        self.duplicate_hash_generation = self.duplicate_hash_generation.saturating_add(1);
        if let Some(token) = self.duplicate_hash_cancel.take() {
            token.cancel();
        }
        self.duplicate_hash_running = false;
        self.duplicate_hash_message = was_running.then(|| "Hashing cancelled.".to_string());
    }

    pub(crate) fn cancel_hashing(&mut self) {
        if let Some(token) = &self.duplicate_hash_cancel {
            token.cancel();
        }
    }

    pub(crate) fn hash_targets(&self) -> Vec<library_service::HashTarget> {
        let groups = library_service::group_duplicates(
            &self.library,
            &self.library_sizes,
            &self.duplicate_hashes,
        );
        library_service::duplicate_hash_targets(&groups, &self.duplicate_hashes)
    }

    pub(crate) fn begin_hashing(&mut self, total: usize) -> (u64, library_service::CancelToken) {
        self.duplicate_hash_generation = self.duplicate_hash_generation.saturating_add(1);
        let generation = self.duplicate_hash_generation;
        let cancel = library_service::CancelToken::new();
        self.duplicate_hash_cancel = Some(cancel.clone());
        self.duplicate_hash_running = true;
        self.duplicate_hash_message = None;
        self.duplicate_hash_progress = library_service::HashProgress {
            completed: 0,
            total,
        };
        (generation, cancel)
    }

    pub(crate) fn apply_duplicate_hash_outcome(
        &mut self,
        generation: u64,
        outcome: library_service::HashJobOutcome,
        total: usize,
    ) {
        if !duplicate_hash_generation_is_current(generation, self.duplicate_hash_generation) {
            return;
        }
        self.duplicate_hash_running = false;
        self.duplicate_hash_cancel = None;
        self.duplicate_hash_progress = library_service::HashProgress {
            completed: outcome.completed_files,
            total,
        };
        let hashed = outcome.hashes.len();
        for hash in outcome.hashes {
            self.duplicate_hashes.insert(hash.path.clone(), hash);
        }
        library_service::prune_stale_hashes(
            &mut self.duplicate_hashes,
            &self.library,
            &self.library_sizes,
        );
        self.duplicate_hash_message = Some(if outcome.cancelled {
            format!("Hashing cancelled \u{2014} {hashed} of {total} files hashed.")
        } else if outcome.aborted_for_playback {
            format!(
                "Hashing stopped because playback started \u{2014} {hashed} of {total} files hashed."
            )
        } else if outcome.failed_files > 0 {
            format!(
                "Hashing complete \u{2014} {hashed} files hashed, {} skipped.",
                outcome.failed_files
            )
        } else {
            format!("Hashing complete \u{2014} {hashed} files hashed.")
        });
    }
}

#[cfg(test)]
mod tests;
