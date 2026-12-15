//! Library scan + duplicates state (issue #84 slices 1-3: extracted
//! from VistoraView; GPUI-spawning load/scan methods stay on the
//! shell in app.rs).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use super::components::states::LoadState;
use super::services::library_service;
use super::services::MediaRef;

/// Whether a library scan captured at `captured` still owns the
/// library page. Every `load_library` start bumps `library_generation`
/// (mirroring the explore/search guards), so a slower earlier scan
/// finishing after a fresher one is stale and must not overwrite it.
pub(crate) const fn library_generation_is_current(captured: u64, current: u64) -> bool {
    captured == current
}

/// Whether a duplicate-hashing job captured at `captured` still owns
/// the Duplicates view (issue #62). Every hashing start and every
/// toggle-off bumps `duplicate_hash_generation`; completions (and
/// the progress poller) capturing an old value are no-ops, exactly
/// like the library scan guard above.
pub(crate) const fn duplicate_hash_generation_is_current(captured: u64, current: u64) -> bool {
    captured == current
}

/// Library scan + duplicates state (issue #84 slice 1: extracted
/// verbatim from VistoraView; GPUI-spawning load/scan methods stay
/// on the shell for now, this struct owns only the state).
#[derive(Debug)]
#[allow(
    clippy::struct_field_names,
    reason = "field names extracted verbatim from VistoraView (issue #84 slice 1)"
)]
pub(crate) struct LibraryState {
    pub(crate) library: Vec<MediaRef>,
    pub(crate) library_dirs: Vec<String>,
    pub(crate) library_state: LoadState,
    /// Stale-completion guard for library scans: bumped on every
    /// `load_library` start; completions capturing an old value are
    /// no-ops (issue #49, mirroring `explore_generation`).
    pub(crate) library_generation: u64,
    /// What the latest completed scan could not cover (missing or
    /// unreadable configured folders, depth-cap hits), rendered as
    /// one line on the Library page instead of the empty state.
    pub(crate) library_scan_report: library_service::ScanReport,
    /// Running counts from the in-flight library scan (issue #60),
    /// fed by a bounded polling task while `library_state` is
    /// `Loading`; reset when a scan completes or is cancelled.
    pub(crate) library_scan_progress: library_service::ScanProgress,
    /// Cancellation token of the in-flight library scan (issue #60):
    /// `Some` only between `load_library` start and its completion
    /// applying. The Library page's Cancel button cancels it; the
    /// walk then stops and its completion keeps the previous library
    /// contents and previous on-disk index untouched.
    pub(crate) library_scan_cancel: Option<library_service::CancelToken>,
    /// Per-file sizes from the latest completed scan (issue #62),
    /// keyed by each library ref's id; feeds duplicate grouping
    /// without any render-path filesystem access. Replaced only by a
    /// completed scan (a cancelled scan keeps the previous map).
    pub(crate) library_sizes: BTreeMap<String, u64>,
    /// Whether the Library page shows the Duplicates view instead of
    /// the poster grid (issue #62). Session-only view state, like
    /// the sidebar collapse; the persisted opt-in is
    /// `UserSettings::hash_duplicates`.
    pub(crate) duplicate_view: bool,
    /// In-memory validated content hashes by member path
    /// (issue #62): never persisted, revalidated against each
    /// member's scan stamp at grouping time, and pruned of stale
    /// entries whenever a scan completes.
    pub(crate) duplicate_hashes: library_service::HashCache,
    /// Whether an opt-in hashing job is currently running.
    pub(crate) duplicate_hash_running: bool,
    /// Latest mirrored progress of the running hashing job.
    pub(crate) duplicate_hash_progress: library_service::HashProgress,
    /// Stale-completion guard for hashing jobs (issue #62), bumped
    /// on every job start and toggle-off.
    pub(crate) duplicate_hash_generation: u64,
    /// Cancellation token of the running hashing job, if any.
    pub(crate) duplicate_hash_cancel: Option<library_service::CancelToken>,
    /// Latest hashing outcome line for the Duplicates view
    /// (blocked-by-playback, cancelled, complete, …).
    pub(crate) duplicate_hash_message: Option<String>,
    /// Shared playback block for the hashing job (issue #62):
    /// mirrors `player_webview.is_some()` (updated at the three
    /// assignment sites) so the background hasher — which cannot
    /// read view state — aborts promptly if playback starts
    /// mid-job. The shell additionally refuses to START a job while
    /// a session is active.
    pub(crate) duplicate_hash_playback_blocked: std::sync::Arc<AtomicBool>,
}

/// Outcome of [`LibraryState::apply_scan_outcome`] (issue #84).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScanApplied {
    Stale,
    Complete,
    Cancelled,
}

impl LibraryState {
    /// Cancel the in-flight library scan (issue #60), if any. The
    /// walk polls the token per entry and its completion applies the
    /// `Cancelled` arm (previous contents kept); this only flips the
    /// flag — it never blocks the UI thread.
    pub(crate) fn cancel_scan(&mut self) {
        if let Some(token) = &self.library_scan_cancel {
            token.cancel();
        }
    }

    /// Begin a library scan (issue #60): mark the page loading, bump
    /// the scan generation (stale completions/pollers become no-ops),
    /// install a fresh cancellation token, and reset the progress
    /// mirror. Returns the new generation and the token for the
    /// background scan.
    pub(crate) fn begin_scan(&mut self) -> (u64, library_service::CancelToken) {
        self.library_state = LoadState::Loading;
        self.library_generation += 1;
        let generation = self.library_generation;
        let cancel = library_service::CancelToken::new();
        self.library_scan_cancel = Some(cancel.clone());
        self.library_scan_progress = library_service::ScanProgress::default();
        (generation, cancel)
    }

    /// Whether a scan captured at `generation` still owns the page:
    /// generation current and still loading (issue #60 progress
    /// poller condition).
    pub(crate) fn is_scan_current(&self, generation: u64) -> bool {
        library_generation_is_current(generation, self.library_generation)
            && self.library_state == LoadState::Loading
    }

    /// Apply a finished library scan (issue #60): stale generations
    /// change nothing; otherwise clear the token/progress mirror and
    /// either replace the library (complete, pruning stale duplicate
    /// hashes) or keep the previous contents (cancelled). The shell
    /// states the cancellation and bumps the pool revision on
    /// complete, so this only transitions state.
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
                // Issue #62: duplicate groups derive from the
                // fresh library/sizes on every render, and
                // hashes whose stamp no longer matches (file
                // touched/resized/vanished) are dropped now.
                library_service::prune_stale_hashes(
                    &mut self.duplicate_hashes,
                    &self.library,
                    &self.library_sizes,
                );
                self.library_state = LoadState::Ready;
                ScanApplied::Complete
            }
            library_service::IndexedScanOutcome::Cancelled => {
                // Issue #60: keep the previous library, dirs,
                // and scan report exactly as they were.
                self.library_state = LoadState::Ready;
                ScanApplied::Cancelled
            }
        }
    }

    /// Mirror embedded-playback activity into the shared hashing
    /// block (issue #62). Called at every `player_webview`
    /// assignment site (`Some` on fresh WebView build, `None` in
    /// `close_player`/`show_not_embeddable`; the reuse branch keeps
    /// an existing `Some`, so the flag stays set). The background
    /// hasher polls this flag and aborts mid-job if playback starts.
    pub(crate) fn set_duplicate_hash_playback_blocked(&self, blocked: bool) {
        self.duplicate_hash_playback_blocked
            .store(blocked, Ordering::Relaxed);
    }

    /// Toggle the Library page between the poster grid and the
    /// Duplicates view (issue #62). Session-only view state.
    pub(crate) const fn toggle_duplicate_view(&mut self) {
        self.duplicate_view = !self.duplicate_view;
    }

    /// Stop the running hashing job (issue #62): bump the job
    /// generation (stale completions become no-ops), cancel and
    /// drop any running job's token, and state the cancellation
    /// when a job was actually running.
    pub(crate) fn stop_hashing(&mut self) {
        let was_running = self.duplicate_hash_running;
        self.duplicate_hash_generation = self.duplicate_hash_generation.saturating_add(1);
        if let Some(token) = self.duplicate_hash_cancel.take() {
            token.cancel();
        }
        self.duplicate_hash_running = false;
        self.duplicate_hash_message = was_running.then(|| "Hashing cancelled.".to_string());
    }

    /// Cancel the running hashing job (issue #62), if any. The job
    /// polls the token per file/chunk and its completion (kept
    /// generation-current) applies the partial hashes plus the
    /// cancelled line.
    pub(crate) fn cancel_hashing(&mut self) {
        if let Some(token) = &self.duplicate_hash_cancel {
            token.cancel();
        }
    }

    /// The files worth hashing (issue #62):
    /// [`library_service::duplicate_hash_targets`] over the current
    /// duplicate groups (same-size group members without a
    /// validated hash).
    pub(crate) fn hash_targets(&self) -> Vec<library_service::HashTarget> {
        let groups = library_service::group_duplicates(
            &self.library,
            &self.library_sizes,
            &self.duplicate_hashes,
        );
        library_service::duplicate_hash_targets(&groups, &self.duplicate_hashes)
    }

    /// Begin a hashing job over `total` targets (issue #62): bump
    /// the job generation, install a fresh cancellation token, and
    /// reset the running/message/progress state. Returns the new
    /// generation and the token for the background job.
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

    /// Apply a finished hashing job (issue #62): stale generations
    /// (toggle-off/newer job) are no-ops; otherwise merge the hashes,
    /// prune any whose stamp no longer matches the current library
    /// (a rescan may have landed mid-job), and state the outcome.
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
