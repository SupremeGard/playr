use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use super::super::services::ProfileContext;
use super::super::services::error::Result;
use super::flush::JobGuard;
use super::payload::{DEFAULT_FLUSH_TIMEOUT, PersistErrorReport, PersistPayload};
use super::writer::default_write;
use super::{PersistKey, WorkerOutcome};

type WriteFn = dyn Fn(&ProfileContext, &PersistPayload) -> Result<()> + Send + Sync;

#[derive(Debug)]
pub(super) struct PendingWrite {
    pub(super) key: PersistKey,
    pub(super) generation: u64,
    pub(super) ctx: ProfileContext,
    pub(super) payload: PersistPayload,
    pub(super) report: PersistErrorReport,
}

#[derive(Default)]
pub(super) struct Slot {
    pub(super) pending: Option<PendingWrite>,
    pub(super) in_flight: Option<u64>,
    pub(super) worker_active: bool,
}

pub(super) struct QueueState {
    next_generation: u64,
    pub(super) slots: HashMap<PersistKey, Slot>,
    pub(super) last_failure: Option<(PersistErrorReport, String)>,
}

pub(super) struct QueueShared {
    pub(super) state: Mutex<QueueState>,
    pub(super) wake: Condvar,
    pub(super) writer: Arc<WriteFn>,
    pub(super) flush_timeout: Duration,
}

#[derive(Clone)]
pub(crate) struct PersistQueue {
    pub(super) inner: Arc<QueueShared>,
}

impl PersistQueue {
    pub(crate) fn new() -> Self {
        let writer: Arc<WriteFn> = Arc::new(default_write);
        Self::from_writer(writer, DEFAULT_FLUSH_TIMEOUT)
    }

    #[cfg(test)]
    pub(super) fn with_writer(
        writer: impl Fn(&ProfileContext, &PersistPayload) -> Result<()> + Send + Sync + 'static,
    ) -> Self {
        Self::with_writer_timeout(writer, DEFAULT_FLUSH_TIMEOUT)
    }

    #[cfg(test)]
    pub(super) fn with_writer_timeout(
        writer: impl Fn(&ProfileContext, &PersistPayload) -> Result<()> + Send + Sync + 'static,
        flush_timeout: Duration,
    ) -> Self {
        Self::from_writer(Arc::new(writer), flush_timeout)
    }

    fn from_writer(writer: Arc<WriteFn>, flush_timeout: Duration) -> Self {
        Self {
            inner: Arc::new(QueueShared {
                state: Mutex::new(QueueState {
                    next_generation: 0,
                    slots: HashMap::new(),
                    last_failure: None,
                }),
                wake: Condvar::new(),
                writer,
                flush_timeout,
            }),
        }
    }

    pub(super) fn lock_state(&self) -> std::sync::MutexGuard<'_, QueueState> {
        self.inner
            .state
            .lock()
            .expect("persist queue lock poisoned")
    }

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

    pub(crate) fn run_worker(&self, key: &PersistKey) -> WorkerOutcome {
        let mut outcome = WorkerOutcome::default();
        while let Some(job) = self.claim_next(key) {
            let guard = JobGuard::new(self, job, true);
            let result = {
                let Some(job) = guard.job() else {
                    drop(guard);
                    break;
                };
                (self.inner.writer)(&job.ctx, &job.payload)
            };
            if let Some(job) = guard.job() {
                self.handle_result(job, result, &mut outcome.last_report);
            }
            drop(guard);
        }
        outcome
    }

    fn claim_next(&self, key: &PersistKey) -> Option<PendingWrite> {
        let mut state = self.lock_state();
        let remove = {
            let slot = state.slots.get_mut(key)?;
            if slot.in_flight.is_some() {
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

    pub(super) fn requeue_job(&self, job: PendingWrite) {
        let mut state = self.lock_state();
        if let Some(slot) = state.slots.get_mut(&job.key) {
            slot.pending = Some(match slot.pending.take() {
                Some(newer) => PendingWrite {
                    key: newer.key,
                    generation: newer.generation,
                    ctx: newer.ctx,
                    payload: job.payload.merge(newer.payload),
                    report: newer.report,
                },
                None => job,
            });
        } else {
            let key = job.key.clone();
            state.slots.insert(
                key,
                Slot {
                    pending: Some(job),
                    in_flight: None,
                    worker_active: false,
                },
            );
        }
        drop(state);
        self.inner.wake.notify_all();
    }

    fn handle_result(
        &self,
        job: &PendingWrite,
        result: Result<()>,
        last_report: &mut Option<(PersistErrorReport, String)>,
    ) {
        match result {
            Ok(()) => {
                *last_report = None;
                let mut state = self.lock_state();
                state.last_failure = None;
                drop(state);
            }
            Err(error) => {
                let message = error.to_string();
                let file = job.payload.state_file().label();
                tracing::warn!("could not persist {file}: {message}");
                if job.report != PersistErrorReport::Silent {
                    *last_report = Some((job.report, message.clone()));
                }
                let flush_report = if job.report == PersistErrorReport::Silent {
                    PersistErrorReport::Flush
                } else {
                    job.report
                };
                let mut state = self.lock_state();
                state.last_failure = Some((flush_report, message));
                drop(state);
            }
        }
    }

    #[cfg(any(test, feature = "vistora-tests"))]
    pub(crate) fn pending_count(&self) -> usize {
        let state = self.lock_state();
        state
            .slots
            .values()
            .filter(|slot| slot.pending.is_some())
            .count()
    }
}
