//! Off-thread coalescing persistence queue for profile-scoped Vistora
//! state (issue #112).
//!
//! UI action handlers update controller state optimistically and
//! enqueue a snapshot or mutation batch here. One worker per
//! `(profile, state file)` key writes on the GPUI background executor:
//! repeated schedules for the same key coalesce while a write is
//! pending, and a strictly serialized per-key generation order ensures
//! an older in-flight write can never overwrite a newer one. Flushes
//! drain pending writes in schedule order for profile switches and
//! application shutdown; a blocked profile drops pending writes instead
//! of persisting anything.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};

use gpui_kit::AppContext as _;

use super::services::error::Result;
use super::services::profile::settings_service::{self, UserSettings};
use super::services::ratings_service::{self, RatingChange};
use super::services::watchlist_service::{self, WatchlistChange};
use super::services::{ProfileContext, command_palette, history_service, search_recents};
use crate::history::HistoryEntry;

/// One profile-scoped state file served by the persistence queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum StateFile {
    Settings,
    SearchRecents,
    CommandRecents,
    Watchlist,
    Ratings,
    History,
}

impl StateFile {
    const fn label(self) -> &'static str {
        match self {
            Self::Settings => "settings",
            Self::SearchRecents => "search recents",
            Self::CommandRecents => "command recents",
            Self::Watchlist => "watchlist",
            Self::Ratings => "ratings",
            Self::History => "history",
        }
    }
}

/// Whether a persistence failure should be surfaced on the shell's
/// status line (`Silent` failures are only logged).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PersistErrorReport {
    /// Log only (playback prefs, recents, settings quiet saves).
    #[default]
    Silent,
    /// Show the watchlist error message.
    Watchlist,
    /// Show the rating error message.
    Rating,
    /// Show the settings-form save error message.
    SettingsForm,
}

/// A coalescible state snapshot or mutation batch queued for a write.
#[derive(Debug)]
pub(crate) enum PersistPayload {
    Settings(Box<UserSettings>),
    SearchRecents(Vec<String>),
    CommandRecents(Vec<String>),
    Watchlist(Vec<WatchlistChange>),
    Ratings(Vec<RatingChange>),
    History(Vec<HistoryEntry>),
}

impl PersistPayload {
    const fn state_file(&self) -> StateFile {
        match self {
            Self::Settings(_) => StateFile::Settings,
            Self::SearchRecents(_) => StateFile::SearchRecents,
            Self::CommandRecents(_) => StateFile::CommandRecents,
            Self::Watchlist(_) => StateFile::Watchlist,
            Self::Ratings(_) => StateFile::Ratings,
            Self::History(_) => StateFile::History,
        }
    }

    /// Merge a newer queued payload for the same key into this older
    /// pending one. Snapshot files keep only the latest snapshot
    /// (last-write-wins); ordered mutation batches append so no newer
    /// item intent is lost.
    fn merge(self, newer: Self) -> Self {
        match (self, newer) {
            (Self::Watchlist(mut older), Self::Watchlist(new)) => {
                older.extend(new);
                Self::Watchlist(older)
            }
            (Self::Ratings(mut older), Self::Ratings(new)) => {
                older.extend(new);
                Self::Ratings(older)
            }
            (Self::History(mut older), Self::History(new)) => {
                older.extend(new);
                Self::History(older)
            }
            (_, newer) => newer,
        }
    }
}

/// Whether a flush may write pending state or must drop it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FlushMode {
    /// Write pending state (profile switch, application shutdown).
    Write,
    /// Drop pending state without writing (blocked/locked profile).
    Drop,
}

/// Coalescing key: profile identity (slug + carried state root) plus
/// the state file kind, so writes can never cross profiles or files.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PersistKey {
    slug: Option<String>,
    state_root: Option<PathBuf>,
    file: StateFile,
}

impl PersistKey {
    fn new(ctx: &ProfileContext, file: StateFile) -> Self {
        Self {
            slug: ctx.slug().map(ToString::to_string),
            state_root: ctx.state_root().map(std::path::Path::to_path_buf),
            file,
        }
    }
}

type WriteFn = dyn Fn(&ProfileContext, &PersistPayload) -> Result<()> + Send + Sync;

#[derive(Debug)]
struct PendingWrite {
    key: PersistKey,
    generation: u64,
    ctx: ProfileContext,
    payload: PersistPayload,
    report: PersistErrorReport,
}

#[derive(Default)]
struct Slot {
    pending: Option<PendingWrite>,
    in_flight: Option<u64>,
    worker_active: bool,
}

struct QueueState {
    next_generation: u64,
    slots: HashMap<PersistKey, Slot>,
}

struct QueueShared {
    state: Mutex<QueueState>,
    wake: Condvar,
    writer: Arc<WriteFn>,
}

/// Outcome returned by one background worker drain: the last explicit
/// failure still in effect (a later successful write clears it).
#[derive(Debug, Default)]
pub(crate) struct WorkerOutcome {
    pub(crate) last_report: Option<(PersistErrorReport, String)>,
}

/// Cloneable handle to the coalescing persistence queue.
#[derive(Clone)]
pub(crate) struct PersistQueue {
    inner: Arc<QueueShared>,
}

impl PersistQueue {
    /// Production queue writing through the profile-scoped services.
    pub(crate) fn new() -> Self {
        let writer: Arc<WriteFn> = Arc::new(default_write);
        Self::from_writer(writer)
    }

    #[cfg(test)]
    fn with_writer(
        writer: impl Fn(&ProfileContext, &PersistPayload) -> Result<()> + Send + Sync + 'static,
    ) -> Self {
        Self::from_writer(Arc::new(writer))
    }

    fn from_writer(writer: Arc<WriteFn>) -> Self {
        Self {
            inner: Arc::new(QueueShared {
                state: Mutex::new(QueueState {
                    next_generation: 0,
                    slots: HashMap::new(),
                }),
                wake: Condvar::new(),
                writer,
            }),
        }
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, QueueState> {
        self.inner
            .state
            .lock()
            .expect("persist queue lock poisoned")
    }

    /// Enqueue a payload for `ctx`'s profile. Returns `Some(key)` only
    /// when the caller must spawn a worker for that key (no worker or
    /// flush currently owns it).
    pub(crate) fn schedule(
        &self,
        ctx: &ProfileContext,
        payload: PersistPayload,
        report: PersistErrorReport,
    ) -> Option<PersistKey> {
        let key = PersistKey::new(ctx, payload.state_file());
        let mut state = self.lock_state();
        state.next_generation = state.next_generation.saturating_add(1);
        let generation = state.next_generation;
        let slot = state.slots.entry(key.clone()).or_default();
        let payload = match slot.pending.take() {
            Some(older) => older.payload.merge(payload),
            None => payload,
        };
        slot.pending = Some(PendingWrite {
            key: key.clone(),
            generation,
            ctx: ctx.clone(),
            payload,
            report,
        });
        if slot.worker_active || slot.in_flight.is_some() {
            drop(state);
            return None;
        }
        slot.worker_active = true;
        drop(state);
        Some(key)
    }

    /// Drain everything queued for `key` on a background thread,
    /// writing sequentially in generation order. Flushes any queued
    /// payload that arrived while the current write was in flight.
    pub(crate) fn run_worker(&self, key: &PersistKey) -> WorkerOutcome {
        let mut outcome = WorkerOutcome::default();
        while let Some(job) = self.claim_next(key) {
            let result = (self.inner.writer)(&job.ctx, &job.payload);
            Self::handle_result(&job, result, &mut outcome.last_report);
            self.finish_job(&job.key, job.generation);
        }
        outcome
    }

    fn claim_next(&self, key: &PersistKey) -> Option<PendingWrite> {
        let mut state = self.lock_state();
        let remove = {
            let slot = state.slots.get_mut(key)?;
            if slot.in_flight.is_some() {
                // A synchronous flush owns the key's current write; the
                // flush loop drains any pending job this worker saw.
                slot.worker_active = false;
                return None;
            }
            if let Some(job) = slot.pending.take() {
                slot.in_flight = Some(job.generation);
                return Some(job);
            }
            slot.worker_active = false;
            true
        };
        if remove {
            state.slots.remove(key);
        }
        drop(state);
        self.inner.wake.notify_all();
        None
    }

    fn finish_job(&self, key: &PersistKey, generation: u64) {
        let mut state = self.lock_state();
        if let Some(slot) = state.slots.get_mut(key)
            && slot.in_flight == Some(generation)
        {
            slot.in_flight = None;
        }
        drop(state);
        self.inner.wake.notify_all();
    }

    fn handle_result(
        job: &PendingWrite,
        result: Result<()>,
        last_report: &mut Option<(PersistErrorReport, String)>,
    ) {
        match result {
            Ok(()) => *last_report = None,
            Err(error) => {
                let message = error.to_string();
                let file = job.payload.state_file().label();
                tracing::warn!("could not persist {file}: {message}");
                if job.report != PersistErrorReport::Silent {
                    *last_report = Some((job.report, message));
                }
            }
        }
    }

    /// Drain all pending writes immediately in schedule-generation
    /// order, waiting for any in-flight background write first so a
    /// newer snapshot can never be overwritten by an older one.
    /// `FlushMode::Drop` discards pending writes instead (blocked or
    /// locked profile: nothing persists).
    pub(crate) fn flush_pending(&self, mode: FlushMode) -> Option<(PersistErrorReport, String)> {
        if mode == FlushMode::Drop {
            let mut state = self.lock_state();
            for slot in state.slots.values_mut() {
                slot.pending = None;
            }
            state.slots.retain(|_, slot| slot.in_flight.is_some());
            drop(state);
            self.inner.wake.notify_all();
            return None;
        }
        let mut last_report = None;
        loop {
            let jobs = {
                let mut state = self.lock_state();
                while state.slots.values().any(|slot| slot.in_flight.is_some()) {
                    state = self
                        .inner
                        .wake
                        .wait(state)
                        .expect("persist queue lock poisoned");
                }
                let mut jobs = Vec::new();
                for slot in state.slots.values_mut() {
                    if let Some(job) = slot.pending.take() {
                        slot.in_flight = Some(job.generation);
                        jobs.push(job);
                    }
                }
                state
                    .slots
                    .retain(|_, slot| slot.in_flight.is_some() || slot.pending.is_some());
                jobs
            };
            if jobs.is_empty() {
                break;
            }
            let mut jobs = jobs;
            jobs.sort_by_key(|job| job.generation);
            for job in jobs {
                let result = (self.inner.writer)(&job.ctx, &job.payload);
                Self::handle_result(&job, result, &mut last_report);
                let mut state = self.lock_state();
                if let Some(slot) = state.slots.get_mut(&job.key)
                    && slot.in_flight == Some(job.generation)
                {
                    slot.in_flight = None;
                }
                drop(state);
                self.inner.wake.notify_all();
            }
        }
        last_report
    }

    /// Number of queued (not yet in-flight) payloads; test/accessor seam.
    pub(crate) fn pending_count(&self) -> usize {
        let state = self.lock_state();
        state
            .slots
            .values()
            .filter(|slot| slot.pending.is_some())
            .count()
    }
}

fn default_write(ctx: &ProfileContext, payload: &PersistPayload) -> Result<()> {
    match payload {
        PersistPayload::Settings(settings) => settings_service::save(ctx, settings.as_ref()),
        PersistPayload::SearchRecents(recents) => search_recents::save(ctx, recents),
        PersistPayload::CommandRecents(recents) => command_palette::save(ctx, recents),
        PersistPayload::Watchlist(changes) => watchlist_service::apply_changes(ctx, changes),
        PersistPayload::Ratings(changes) => ratings_service::apply_changes(ctx, changes),
        PersistPayload::History(entries) => history_service::apply_plays(ctx, entries),
    }
}

/// Register the app-quit flush observer (issue #112): pending profile
/// state writes drain on the background executor before shutdown,
/// within GPUI's quit-handler timeout.
pub(crate) fn register_quit_flush(
    queue: PersistQueue,
    cx: &mut gpui_kit::Context<'_, super::app::VistoraView>,
) -> gpui_kit::Subscription {
    cx.on_app_quit(move |_view, cx| {
        let queue = queue.clone();
        let flush = cx.background_spawn(async move {
            let _ = queue.flush_pending(FlushMode::Write);
        });
        async move {
            flush.await;
        }
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::super::services::MediaKind;
    use super::super::services::error::ServiceError;
    use super::super::services::ratings_service::RatingValue;
    use super::super::services::watchlist_service::{WatchlistChange, WatchlistItem};
    use super::*;

    fn test_ctx(slug: &str, root: &str) -> ProfileContext {
        ProfileContext::with_state_root(Some(slug.to_string()), Some(PathBuf::from(root)))
    }

    fn settings(player: &str) -> PersistPayload {
        PersistPayload::Settings(Box::new(UserSettings {
            player: player.to_string(),
            ..UserSettings::default()
        }))
    }

    fn payload_label(payload: &PersistPayload) -> String {
        match payload {
            PersistPayload::Settings(settings) => settings.player.clone(),
            PersistPayload::SearchRecents(rows) | PersistPayload::CommandRecents(rows) => {
                rows.first().cloned().unwrap_or_default()
            }
            PersistPayload::History(entries) => entries
                .iter()
                .map(|entry| entry.title.as_str())
                .collect::<Vec<_>>()
                .join(","),
            PersistPayload::Watchlist(_) | PersistPayload::Ratings(_) => String::new(),
        }
    }

    #[test]
    fn schedule_coalesces_pending_snapshot_to_latest_value() {
        let writes = Arc::new(Mutex::new(Vec::new()));
        let recorded = writes.clone();
        let queue = PersistQueue::with_writer(move |_ctx, payload| {
            recorded
                .lock()
                .expect("writes lock")
                .push(payload_label(payload));
            Ok(())
        });
        let ctx = test_ctx("alice", "/root-a");

        let key = queue
            .schedule(&ctx, settings("v1"), PersistErrorReport::Silent)
            .expect("first schedule starts worker");
        assert!(
            queue
                .schedule(&ctx, settings("v2"), PersistErrorReport::Silent)
                .is_none(),
            "pending key coalesces instead of spawning another worker"
        );
        assert!(
            queue
                .schedule(&ctx, settings("v3"), PersistErrorReport::Silent)
                .is_none()
        );
        assert_eq!(queue.pending_count(), 1, "one merged pending snapshot");

        let outcome = queue.run_worker(&key);
        assert!(outcome.last_report.is_none());
        assert_eq!(
            *writes.lock().expect("writes lock"),
            vec!["v3".to_string()],
            "only the latest snapshot is written"
        );
        assert_eq!(queue.pending_count(), 0);
    }

    #[test]
    fn payload_merge_keeps_latest_snapshot_and_appends_watchlist_changes() {
        let merged = settings("v1").merge(settings("v2"));
        assert_eq!(payload_label(&merged), "v2");
        let item = WatchlistItem {
            id: "a".to_string(),
            title: "Alpha".to_string(),
            kind_label: "movie".to_string(),
            kind: MediaKind::Movie,
            year: None,
            play_target: None,
            added_at: 1,
        };
        let merged = PersistPayload::Watchlist(vec![WatchlistChange::Add(item.clone())]).merge(
            PersistPayload::Watchlist(vec![WatchlistChange::Remove("a".to_string())]),
        );
        match merged {
            PersistPayload::Watchlist(changes) => assert_eq!(
                changes,
                vec![
                    WatchlistChange::Add(item),
                    WatchlistChange::Remove("a".to_string())
                ],
                "ordered mutation batches preserve earlier intents"
            ),
            other => panic!("expected watchlist payload, got {other:?}"),
        }
    }

    #[test]
    fn worker_serializes_in_flight_and_newer_generations_without_loss() {
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let release_rx = Mutex::new(release_rx);
        let writes = Arc::new(Mutex::new(Vec::new()));
        let recorded = writes.clone();
        let queue = PersistQueue::with_writer(move |_ctx, payload| {
            let label = payload_label(payload);
            if label == "v1" {
                entered_tx.send(()).expect("send entered");
                release_rx
                    .lock()
                    .expect("release lock")
                    .recv()
                    .expect("recv release");
            }
            recorded.lock().expect("writes lock").push(label);
            Ok(())
        });
        let ctx = test_ctx("alice", "/root-a");
        let key = queue
            .schedule(
                &ctx,
                PersistPayload::SearchRecents(vec!["v1".to_string()]),
                PersistErrorReport::Silent,
            )
            .expect("start worker");
        let worker_queue = queue.clone();
        let worker_key = key.clone();
        let handle = std::thread::spawn(move || worker_queue.run_worker(&worker_key));
        entered_rx.recv().expect("worker entered writer");

        assert!(
            queue
                .schedule(
                    &ctx,
                    PersistPayload::SearchRecents(vec!["v2".to_string()]),
                    PersistErrorReport::Silent,
                )
                .is_none(),
            "schedule during an in-flight write queues on the same worker"
        );
        release_tx.send(()).expect("send release");
        let outcome = handle.join().expect("worker thread joins");
        assert!(outcome.last_report.is_none());
        assert_eq!(
            *writes.lock().expect("writes lock"),
            vec!["v1".to_string(), "v2".to_string()],
            "in-flight older write lands before the newer generation"
        );
        assert_eq!(queue.pending_count(), 0);
    }

    #[test]
    fn flush_orders_profile_scoped_writes_and_drains_newer_schedules() {
        let writes = Arc::new(Mutex::new(Vec::new()));
        let recorded = writes.clone();
        let queue_holder: Arc<Mutex<Option<PersistQueue>>> = Arc::new(Mutex::new(None));
        let holder = queue_holder.clone();
        let queue = PersistQueue::with_writer(move |ctx, payload| {
            let label = payload_label(payload);
            recorded
                .lock()
                .expect("writes lock")
                .push((ctx.slug().map(ToString::to_string), label.clone()));
            if label == "alice-v1"
                && let Some(queue) = holder.lock().expect("holder lock").as_ref()
            {
                queue.schedule(
                    &test_ctx("alice", "/root-a"),
                    settings("alice-v2"),
                    PersistErrorReport::Silent,
                );
            }
            Ok(())
        });
        *queue_holder.lock().expect("holder lock") = Some(queue.clone());

        let alice = test_ctx("alice", "/root-a");
        let bob = test_ctx("bob", "/root-b");
        let alice_key = queue
            .schedule(&alice, settings("alice-v1"), PersistErrorReport::Silent)
            .expect("alice key");
        let bob_key = queue
            .schedule(&bob, settings("bob-final"), PersistErrorReport::Silent)
            .expect("bob key");
        assert_ne!(
            alice_key, bob_key,
            "different profiles get independent coalescing keys"
        );

        let report = queue.flush_pending(FlushMode::Write);
        assert!(report.is_none());
        assert_eq!(
            *writes.lock().expect("writes lock"),
            vec![
                (Some("alice".to_string()), "alice-v1".to_string()),
                (Some("bob".to_string()), "bob-final".to_string()),
                (Some("alice".to_string()), "alice-v2".to_string()),
            ],
            "writes preserve profile context and drain a newer schedule without loss"
        );
        assert_eq!(queue.pending_count(), 0);
    }

    #[test]
    fn keys_isolate_state_files_and_state_roots() {
        let alice = test_ctx("alice", "/root-a");
        let alice_other_root = test_ctx("alice", "/root-b");
        let key = PersistKey::new(&alice, StateFile::Settings);
        assert_ne!(key, PersistKey::new(&alice, StateFile::Watchlist));
        assert_ne!(key, PersistKey::new(&alice_other_root, StateFile::Settings));
        assert_ne!(
            PersistKey::new(&test_ctx("alice", "/root-a"), StateFile::Settings),
            PersistKey::new(&test_ctx("bob", "/root-a"), StateFile::Settings)
        );
    }

    #[test]
    fn blocked_flush_drops_pending_without_writing() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let queue = PersistQueue::with_writer(move |_ctx, _payload| {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(())
        });
        let ctx = test_ctx("alice", "/root-a");
        let key = queue
            .schedule(&ctx, settings("blocked"), PersistErrorReport::Silent)
            .expect("start worker");
        drop(key);

        assert!(queue.flush_pending(FlushMode::Drop).is_none());
        assert_eq!(calls.load(Ordering::SeqCst), 0, "drop writes nothing");
        assert_eq!(queue.pending_count(), 0, "pending payload dropped");
        assert!(queue.flush_pending(FlushMode::Write).is_none());
        assert_eq!(calls.load(Ordering::SeqCst), 0, "no later write either");
    }

    #[test]
    fn failing_writer_is_logged_reported_and_queue_stays_usable() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let queue = PersistQueue::with_writer(move |_ctx, _payload| {
            counter.fetch_add(1, Ordering::SeqCst);
            Err(ServiceError::Validation("disk full".to_string()))
        });
        let ctx = test_ctx("alice", "/root-a");
        let key = queue
            .schedule(
                &ctx,
                PersistPayload::Watchlist(vec![WatchlistChange::Remove("x".to_string())]),
                PersistErrorReport::Watchlist,
            )
            .expect("start worker");
        let outcome = queue.run_worker(&key);
        assert_eq!(
            outcome.last_report,
            Some((PersistErrorReport::Watchlist, "disk full".to_string())),
            "explicit failures report their message without panicking"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(queue.pending_count(), 0);

        let quiet_key = queue
            .schedule(&ctx, settings("quiet"), PersistErrorReport::Silent)
            .expect("queue accepts later writes");
        let outcome = queue.run_worker(&quiet_key);
        assert!(
            outcome.last_report.is_none(),
            "silent writes only log their failure"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn history_payloads_coalesce_as_an_ordered_batch_in_one_write() {
        let writes = Arc::new(Mutex::new(Vec::new()));
        let recorded = writes.clone();
        let queue = PersistQueue::with_writer(move |_ctx, payload| {
            recorded
                .lock()
                .expect("writes lock")
                .push(payload_label(payload));
            Ok(())
        });
        let ctx = test_ctx("alice", "/root-a");
        let first = HistoryEntry::movie("First", 100);
        let second = HistoryEntry::movie("Second", 200);
        let key = queue
            .schedule(
                &ctx,
                PersistPayload::History(vec![first]),
                PersistErrorReport::Silent,
            )
            .expect("first schedule starts worker");
        assert!(
            queue
                .schedule(
                    &ctx,
                    PersistPayload::History(vec![second]),
                    PersistErrorReport::Silent,
                )
                .is_none(),
            "second play coalesces into the pending history batch"
        );
        let outcome = queue.run_worker(&key);
        assert!(outcome.last_report.is_none());
        assert_eq!(
            *writes.lock().expect("writes lock"),
            vec!["First,Second".to_string()],
            "both plays ride one write in schedule order"
        );
    }

    #[test]
    fn rating_payload_uses_same_latest_state_merge() {
        let media = super::super::services::MediaRef {
            id: "movie-1".to_string(),
            title: "Movie One".to_string(),
            kind: MediaKind::Movie,
            ..super::super::services::MediaRef::default()
        };
        let merged = PersistPayload::Ratings(vec![RatingChange::Set {
            media: media.clone(),
            value: RatingValue::Like,
        }])
        .merge(PersistPayload::Ratings(vec![RatingChange::Clear {
            media: media.clone(),
        }]));
        match merged {
            PersistPayload::Ratings(changes) => {
                assert_eq!(changes.len(), 2, "ordered rating batch kept");
                assert!(matches!(changes[1], RatingChange::Clear { .. }));
            }
            other => panic!("expected ratings payload, got {other:?}"),
        }
    }
}
