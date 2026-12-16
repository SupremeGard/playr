//! Library scan + duplicates state (issue #84 slices 1-3: extracted
//! from VistoraView; GPUI-spawning load/scan methods stay on the
//! shell in app.rs).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use super::super::components::states::LoadState;
use super::super::services::MediaRef;
use super::super::services::library_service;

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
#[expect(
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
    /// Bumped at every pool mutation (`library`, the trending/popular
    /// catalog vecs, `search_ctl.results`, `explore_catalog`); the
    /// pool-cache key for collection summaries and the enriched
    /// watchlist — see `summaries_cache` / `enriched_cache`
    /// (issue #84: moved from `VistoraView`, whose pool mutations
    /// arrive through this controller's scan/search/explore paths).
    pub(crate) pool_rev: u64,
}

/// Inputs to [`LibraryState::hash_start`] (#84): the shell reads
/// these from profile/settings/player state it owns; the controller
/// owns the refusal decision and its message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HashStartGate {
    /// PIN-locked or boot-blocked: hashing persists/runs nothing.
    pub(crate) locked: bool,
    /// The persisted per-profile opt-in (`UserSettings`).
    pub(crate) opted_in: bool,
    /// An embedded playback session is active (never hash then).
    pub(crate) playback_active: bool,
}

/// Outcome of [`LibraryState::hash_start`] (#84).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HashStart {
    /// Refused without a message (locked, opted out, already running).
    RefusedSilently,
    /// Refused with `duplicate_hash_message` set for the view.
    RefusedWithMessage,
    /// Start approved over these targets.
    Ready(Vec<library_service::HashTarget>),
}

/// Outcome of [`LibraryState::apply_scan_outcome`] (issue #84).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScanApplied {
    Stale,
    Complete,
    Cancelled,
}

impl LibraryState {
    /// Bump the pool revision (issue #82): call at every pool
    /// mutation so the summaries/enriched caches recompute (#84:
    /// moved from the shell).
    pub(crate) const fn bump_pool_rev(&mut self) {
        self.pool_rev = self.pool_rev.wrapping_add(1);
    }

    /// Mirror one polled scan-progress snapshot (#84): store it and
    /// return whether it changed, for the shell poller's notify
    /// decision. Generation currency stays the caller's check via
    /// [`Self::is_scan_current`].
    pub(crate) fn note_scan_progress(&mut self, snapshot: library_service::ScanProgress) -> bool {
        std::mem::replace(&mut self.library_scan_progress, snapshot) != snapshot
    }

    /// Whether the hashing progress poller should keep running
    /// (#84): the job's generation is still current and a job is
    /// still running.
    pub(crate) const fn hash_poll_active(&self, generation: u64) -> bool {
        duplicate_hash_generation_is_current(generation, self.duplicate_hash_generation)
            && self.duplicate_hash_running
    }

    /// Mirror one polled hash-progress snapshot (#84): store it and
    /// return whether it changed, for the poller's notify decision.
    pub(crate) fn note_hash_progress(&mut self, snapshot: library_service::HashProgress) -> bool {
        std::mem::replace(&mut self.duplicate_hash_progress, snapshot) != snapshot
    }

    /// Gate a hashing-job start (#84: the refusal chain moved from
    /// the shell's `start_duplicate_hashing`). Silent refusals
    /// (locked, opted out, already running) set no message; the
    /// with-message refusals (playback active, scan in flight, no
    /// candidates) set `duplicate_hash_message` exactly as the
    /// shell did. Approval returns the targets for `begin_hashing`.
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

#[cfg(test)]
mod tests {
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
            duplicate_hash_playback_blocked: std::sync::Arc::new(
                std::sync::atomic::AtomicBool::new(false),
            ),
            pool_rev: 0,
        }
    }
    fn scan_test_file_hash(
        path: &str,
        sha256: &str,
        size: u64,
    ) -> super::library_service::FileHash {
        super::library_service::FileHash {
            path: path.to_string(),
            sha256: sha256.to_string(),
            size: Some(size),
            modified: None,
        }
    }
    #[test]
    fn duplicate_hashing_begin_and_stop_transitions_on_library_state() {
        let mut state = super::LibraryState {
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
            duplicate_hash_message: Some("stale".to_string()),
            duplicate_hash_playback_blocked: std::sync::Arc::new(
                std::sync::atomic::AtomicBool::new(false),
            ),
            pool_rev: 0,
        };

        let (generation, cancel) = state.begin_hashing(3);
        assert_eq!(generation, 1, "begin_hashing bumps the generation once");
        assert_eq!(
            state.duplicate_hash_generation, 1,
            "state generation matches the returned generation"
        );
        assert!(
            state.duplicate_hash_running,
            "begin_hashing marks the job running"
        );
        assert_eq!(
            state.duplicate_hash_progress,
            super::library_service::HashProgress {
                completed: 0,
                total: 3,
            },
            "begin_hashing resets progress to 0 of total"
        );
        assert!(
            state.duplicate_hash_message.is_none(),
            "begin_hashing clears the stale message"
        );
        assert!(
            !cancel.is_cancelled(),
            "a fresh begin_hashing token is not cancelled"
        );

        state.stop_hashing();
        assert_eq!(
            state.duplicate_hash_generation, 2,
            "stop_hashing bumps the generation again"
        );
        assert!(
            !state.duplicate_hash_running,
            "stop_hashing marks the job not running"
        );
        assert!(
            cancel.is_cancelled(),
            "stop_hashing cancels the running job's token"
        );
        assert!(
            state.duplicate_hash_cancel.is_none(),
            "stop_hashing drops the job's token"
        );
        assert_eq!(
            state.duplicate_hash_message.as_deref(),
            Some("Hashing cancelled."),
            "stop_hashing states the cancellation when a job was running"
        );

        state.stop_hashing();
        assert_eq!(
            state.duplicate_hash_generation, 3,
            "a second stop_hashing still bumps the generation"
        );
        assert!(
            state.duplicate_hash_message.is_none(),
            "stop_hashing with no job running clears the message"
        );
    }
    #[test]
    fn library_scan_begin_scan_bumps_generation_and_installs_token() {
        let mut state = library_state_fixture();
        state.library_scan_progress = super::library_service::ScanProgress {
            files_seen: 7,
            dirs_seen: 3,
        };

        let (generation, cancel) = state.begin_scan();
        assert_eq!(generation, 1, "begin_scan bumps generation 0 -> 1");
        assert_eq!(
            state.library_generation, 1,
            "state generation matches the returned generation"
        );
        assert_eq!(
            state.library_state,
            super::LoadState::Loading,
            "begin_scan marks the scan loading"
        );
        assert!(
            state
                .library_scan_cancel
                .as_ref()
                .is_some_and(|token| !token.is_cancelled()),
            "begin_scan installs a fresh, uncancelled token"
        );
        assert!(
            !cancel.is_cancelled(),
            "the returned begin_scan token is not cancelled"
        );
        assert_eq!(
            state.library_scan_progress,
            super::library_service::ScanProgress::default(),
            "begin_scan resets the progress mirror"
        );
        assert!(
            state.is_scan_current(generation),
            "the fresh generation is scan-current while loading"
        );
        assert!(
            !state.is_scan_current(0),
            "the previous generation is no longer scan-current"
        );

        state.library_scan_progress = super::library_service::ScanProgress {
            files_seen: 9,
            dirs_seen: 4,
        };
        let (generation, cancel) = state.begin_scan();
        assert_eq!(generation, 2, "a second begin_scan bumps generation to 2");
        assert_eq!(
            state.library_generation, 2,
            "state generation matches the second returned generation"
        );
        assert!(
            !cancel.is_cancelled(),
            "the second begin_scan token is fresh and uncancelled"
        );
        assert_eq!(
            state.library_scan_progress,
            super::library_service::ScanProgress::default(),
            "the second begin_scan resets the progress mirror again"
        );
        assert!(
            state.is_scan_current(2),
            "the second generation is scan-current while loading"
        );
        assert!(
            !state.is_scan_current(1),
            "the first generation is stale after the second begin_scan"
        );
    }
    #[test]
    fn library_scan_apply_complete_replaces_library_and_prunes_hashes() {
        let mut state = library_state_fixture();
        let (generation, _) = state.begin_scan();
        state.library = vec![MediaRef {
            id: "/lib/Old (2000).mkv".to_string(),
            title: "Old".to_string(),
            ..MediaRef::default()
        }];
        state.library_scan_progress = super::library_service::ScanProgress {
            files_seen: 4,
            dirs_seen: 2,
        };
        state.duplicate_hashes.insert(
            "/lib/Stale (1999).mkv".to_string(),
            scan_test_file_hash("/lib/Stale (1999).mkv", "stale", 999),
        );
        state.duplicate_hashes.insert(
            "/lib/New (2024).mkv".to_string(),
            scan_test_file_hash("/lib/New (2024).mkv", "valid", 123),
        );

        let report = super::library_service::ScanReport {
            missing_dirs: vec![std::path::PathBuf::from("/missing")],
            ..Default::default()
        };
        let sizes = std::collections::BTreeMap::from([("/lib/New (2024).mkv".to_string(), 123)]);
        let applied = state.apply_scan_outcome(
            generation,
            vec!["/lib".to_string()],
            super::library_service::IndexedScanOutcome::Complete(
                vec![MediaRef {
                    id: "/lib/New (2024).mkv".to_string(),
                    title: "New".to_string(),
                    ..MediaRef::default()
                }],
                report.clone(),
                sizes.clone(),
            ),
        );

        assert_eq!(
            applied,
            super::ScanApplied::Complete,
            "a current completion applies as Complete"
        );
        assert_eq!(
            state.library_dirs,
            vec!["/lib".to_string()],
            "a complete scan replaces the library dirs"
        );
        assert_eq!(
            state.library.len(),
            1,
            "a complete scan replaces the library"
        );
        assert_eq!(
            state.library[0].id, "/lib/New (2024).mkv",
            "a complete scan installs the scanned ref"
        );
        assert_eq!(
            state.library_sizes, sizes,
            "a complete scan replaces the size map"
        );
        assert_eq!(
            state.library_scan_report, report,
            "a complete scan replaces the scan report"
        );
        assert!(
            state.library_scan_cancel.is_none(),
            "applying a completion clears the scan token"
        );
        assert_eq!(
            state.library_scan_progress,
            super::library_service::ScanProgress::default(),
            "applying a completion resets the progress mirror"
        );
        assert_eq!(
            state.library_state,
            super::LoadState::Ready,
            "applying a completion marks the library ready"
        );
        assert!(
            !state.is_scan_current(generation),
            "a ready scan is no longer scan-current"
        );
        assert_eq!(
            state.duplicate_hashes.len(),
            1,
            "pruning keeps only the hash still matching the new library"
        );
        assert!(
            state.duplicate_hashes.contains_key("/lib/New (2024).mkv"),
            "the stamp-matching hash survives pruning"
        );
        assert!(
            !state.duplicate_hashes.contains_key("/lib/Stale (1999).mkv"),
            "the stale hash is pruned on completion"
        );
    }
    #[test]
    fn library_scan_apply_cancelled_keeps_previous_library() {
        let mut state = library_state_fixture();
        let (generation, _) = state.begin_scan();
        let old_report = super::library_service::ScanReport {
            missing_dirs: vec![std::path::PathBuf::from("/old-missing")],
            ..Default::default()
        };
        let old_sizes = std::collections::BTreeMap::from([("/lib/Old (2000).mkv".to_string(), 42)]);
        state.library = vec![MediaRef {
            id: "/lib/Old (2000).mkv".to_string(),
            title: "Old".to_string(),
            ..MediaRef::default()
        }];
        state.library_dirs = vec!["/old".to_string()];
        state.library_scan_report = old_report.clone();
        state.library_sizes = old_sizes.clone();
        state.library_scan_progress = super::library_service::ScanProgress {
            files_seen: 6,
            dirs_seen: 2,
        };

        let applied = state.apply_scan_outcome(
            generation,
            vec!["/new".to_string()],
            super::library_service::IndexedScanOutcome::Cancelled,
        );

        assert_eq!(
            applied,
            super::ScanApplied::Cancelled,
            "a current cancellation applies as Cancelled"
        );
        assert_eq!(
            state.library.len(),
            1,
            "a cancelled scan keeps the previous library"
        );
        assert_eq!(
            state.library[0].id, "/lib/Old (2000).mkv",
            "a cancelled scan keeps the previous ref"
        );
        assert_eq!(
            state.library_dirs,
            vec!["/old".to_string()],
            "a cancelled scan keeps the previous dirs"
        );
        assert_eq!(
            state.library_scan_report, old_report,
            "a cancelled scan keeps the previous report"
        );
        assert_eq!(
            state.library_sizes, old_sizes,
            "a cancelled scan keeps the previous size map"
        );
        assert!(
            state.library_scan_cancel.is_none(),
            "applying a cancellation clears the scan token"
        );
        assert_eq!(
            state.library_scan_progress,
            super::library_service::ScanProgress::default(),
            "applying a cancellation resets the progress mirror"
        );
        assert_eq!(
            state.library_state,
            super::LoadState::Ready,
            "applying a cancellation marks the library ready"
        );
        assert!(
            !state.is_scan_current(generation),
            "a ready (cancelled) scan is no longer scan-current"
        );
    }
    #[test]
    fn library_scan_apply_stale_changes_nothing() {
        let mut state = library_state_fixture();
        let (generation, _) = state.begin_scan();
        let old_report = super::library_service::ScanReport {
            missing_dirs: vec![std::path::PathBuf::from("/old-missing")],
            ..Default::default()
        };
        let old_sizes = std::collections::BTreeMap::from([("/lib/Old (2000).mkv".to_string(), 42)]);
        let progress = super::library_service::ScanProgress {
            files_seen: 5,
            dirs_seen: 1,
        };
        state.library = vec![MediaRef {
            id: "/lib/Old (2000).mkv".to_string(),
            title: "Old".to_string(),
            ..MediaRef::default()
        }];
        state.library_dirs = vec!["/old".to_string()];
        state.library_scan_report = old_report.clone();
        state.library_sizes = old_sizes.clone();
        state.library_scan_progress = progress;

        let applied = state.apply_scan_outcome(
            generation + 1,
            vec!["/new".to_string()],
            super::library_service::IndexedScanOutcome::Complete(
                vec![MediaRef {
                    id: "/lib/New (2024).mkv".to_string(),
                    title: "New".to_string(),
                    ..MediaRef::default()
                }],
                super::library_service::ScanReport::default(),
                std::collections::BTreeMap::from([("/lib/New (2024).mkv".to_string(), 123)]),
            ),
        );

        assert_eq!(
            applied,
            super::ScanApplied::Stale,
            "a wrong generation applies as Stale"
        );
        assert_eq!(
            state.library.len(),
            1,
            "a stale completion keeps the library intact"
        );
        assert_eq!(
            state.library[0].id, "/lib/Old (2000).mkv",
            "a stale completion does not install its ref"
        );
        assert_eq!(
            state.library_dirs,
            vec!["/old".to_string()],
            "a stale completion keeps the previous dirs"
        );
        assert_eq!(
            state.library_scan_report, old_report,
            "a stale completion keeps the previous report"
        );
        assert_eq!(
            state.library_sizes, old_sizes,
            "a stale completion keeps the previous size map"
        );
        assert!(
            state
                .library_scan_cancel
                .as_ref()
                .is_some_and(|token| !token.is_cancelled()),
            "a stale completion leaves the in-flight token installed"
        );
        assert_eq!(
            state.library_scan_progress, progress,
            "a stale completion leaves the progress mirror untouched"
        );
        assert_eq!(
            state.library_state,
            super::LoadState::Loading,
            "a stale completion leaves the scan loading"
        );
        assert!(
            state.is_scan_current(generation),
            "the current generation is still scan-current after a stale apply"
        );
    }
    #[test]
    fn library_pool_rev_bumps_and_wraps() {
        let mut state = library_state_fixture();
        assert_eq!(state.pool_rev, 0, "fixture starts at revision 0");
        state.bump_pool_rev();
        assert_eq!(state.pool_rev, 1, "bump increments by one");
        state.pool_rev = u64::MAX;
        state.bump_pool_rev();
        assert_eq!(state.pool_rev, 0, "bump wraps instead of overflowing");
    }

    #[test]
    fn library_progress_mirroring_reports_change_and_poll_activity() {
        let mut state = library_state_fixture();
        let (generation, _cancel) = state.begin_scan();
        let snapshot = super::library_service::ScanProgress {
            files_seen: 3,
            dirs_seen: 0,
        };
        assert!(
            state.note_scan_progress(snapshot),
            "a differing snapshot is a change"
        );
        assert_eq!(state.library_scan_progress, snapshot, "snapshot stored");
        assert!(
            !state.note_scan_progress(snapshot),
            "repeating the same snapshot is not a change"
        );
        assert!(state.is_scan_current(generation), "scan still current");
        assert!(
            !state.is_scan_current(generation + 1),
            "a newer generation supersedes the poller"
        );

        // Hash poller: active only while current generation + running.
        let (hash_gen, _hash_cancel) = state.begin_hashing(2);
        assert!(
            state.hash_poll_active(hash_gen),
            "current running job polls"
        );
        assert!(
            !state.hash_poll_active(hash_gen + 1),
            "stale generation stops polling"
        );
        let hash_snapshot = super::library_service::HashProgress {
            completed: 1,
            total: 2,
        };
        assert!(
            state.note_hash_progress(hash_snapshot),
            "differing hash progress is a change"
        );
        assert!(
            !state.note_hash_progress(hash_snapshot),
            "repeated hash progress is not a change"
        );
        state.stop_hashing();
        assert!(
            !state.hash_poll_active(hash_gen),
            "a stopped job stops polling"
        );
    }

    #[test]
    fn library_hash_start_gates_refusals_and_ready_targets() {
        let gate = |locked: bool, opted_in: bool, playback_active: bool| super::HashStartGate {
            locked,
            opted_in,
            playback_active,
        };
        let mut state = library_state_fixture();
        // Silent refusals set no message.
        assert_eq!(
            state.hash_start(gate(true, true, false)),
            super::HashStart::RefusedSilently,
            "locked profile refuses silently"
        );
        assert_eq!(
            state.hash_start(gate(false, false, false)),
            super::HashStart::RefusedSilently,
            "opted-out refuses silently"
        );
        state.duplicate_hash_running = true;
        assert_eq!(
            state.hash_start(gate(false, true, false)),
            super::HashStart::RefusedSilently,
            "already running refuses silently"
        );
        state.duplicate_hash_running = false;
        assert_eq!(
            state.duplicate_hash_message, None,
            "silent refusals state nothing"
        );

        // Playback-active refusal states why.
        assert_eq!(
            state.hash_start(gate(false, true, true)),
            super::HashStart::RefusedWithMessage,
            "playback active refuses with a message"
        );
        assert!(
            state
                .duplicate_hash_message
                .as_deref()
                .is_some_and(|m| m.starts_with("Hashing will not run while playback")),
            "playback message states the block"
        );

        // Scan-in-flight refusal states why.
        state.library_state = super::LoadState::Loading;
        assert_eq!(
            state.hash_start(gate(false, true, false)),
            super::HashStart::RefusedWithMessage,
            "scan in flight refuses with a message"
        );
        assert!(
            state
                .duplicate_hash_message
                .as_deref()
                .is_some_and(|m| m.starts_with("Wait for the library scan")),
            "scan message states the wait"
        );
        state.library_state = super::LoadState::Ready;

        // No candidates refusal (empty library).
        assert_eq!(
            state.hash_start(gate(false, true, false)),
            super::HashStart::RefusedWithMessage,
            "no candidates refuses with a message"
        );
        assert_eq!(
            state.duplicate_hash_message.as_deref(),
            Some("No same-size duplicate candidates to hash.")
        );

        // Ready: two same-size local candidates become targets.
        let local_ref = |path: &str| super::MediaRef {
            id: path.to_string(),
            title: "Sintel".to_string(),
            kind: crate::vistora::services::MediaKind::Movie,
            source_label: "Local Library".to_string(),
            play_target: Some(path.to_string()),
            ..super::MediaRef::default()
        };
        state.library = vec![local_ref("/films/a.mp4"), local_ref("/films/b.mp4")];
        state.library_sizes = std::collections::BTreeMap::from([
            ("/films/a.mp4".to_string(), 100_u64),
            ("/films/b.mp4".to_string(), 100_u64),
        ]);
        match state.hash_start(gate(false, true, false)) {
            super::HashStart::Ready(targets) => {
                assert_eq!(targets.len(), 2, "both same-size members are targets");
            }
            other => panic!("expected Ready targets, got {other:?}"),
        }
    }

    #[test]
    fn overlapping_library_loads_keep_only_the_fresh_generation() {
        // Two overlapping loads: the first captures generation 1, the
        // second bumps to 2 before the first finishes. The stale
        // completion must not overwrite the fresher load's state.
        let first_load = 1_u64;
        let second_load = 2_u64;
        assert!(!library_generation_is_current(first_load, second_load));
        assert!(library_generation_is_current(second_load, second_load));
        assert!(library_generation_is_current(0, 0));
        assert!(!library_generation_is_current(0, u64::MAX));
    }
}
