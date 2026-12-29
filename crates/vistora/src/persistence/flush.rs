use std::time::{Duration, Instant};

use super::PersistKey;
use super::payload::{FlushMode, PersistErrorReport};
use super::queue::{PendingWrite, PersistQueue};

impl PersistQueue {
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
        let deadline = Instant::now() + self.inner.flush_timeout;
        'flush: loop {
            let job = {
                let mut state = self.lock_state();
                loop {
                    if !state.slots.values().any(|slot| slot.in_flight.is_some()) {
                        break;
                    }
                    let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                        return Some((
                            PersistErrorReport::Flush,
                            flush_timeout_message(self.inner.flush_timeout),
                        ));
                    };
                    let (next_state, wait) = self
                        .inner
                        .wake
                        .wait_timeout(state, remaining)
                        .expect("persist queue lock poisoned");
                    state = next_state;
                    if wait.timed_out() && state.slots.values().any(|slot| slot.in_flight.is_some())
                    {
                        return Some((
                            PersistErrorReport::Flush,
                            flush_timeout_message(self.inner.flush_timeout),
                        ));
                    }
                }
                if let Some(failure) = state.last_failure.take() {
                    drop(state);
                    return Some(failure);
                }
                let Some((key, _generation)) = state
                    .slots
                    .iter()
                    .filter_map(|(key, slot)| {
                        slot.pending
                            .as_ref()
                            .map(|job| (key.clone(), job.generation))
                    })
                    .min_by_key(|(_, generation)| *generation)
                else {
                    break 'flush;
                };
                let slot = state.slots.get_mut(&key).expect("pending slot exists");
                let job = slot.pending.take().expect("pending job exists");
                slot.in_flight = Some(job.generation);
                slot.worker_active = false;
                drop(state);
                job
            };
            let mut guard = JobGuard::new(self, job, false);
            let Some(job) = guard.job() else {
                drop(guard);
                return Some((
                    PersistErrorReport::Flush,
                    "persist job guard lost its job".to_string(),
                ));
            };
            let result = (self.inner.writer)(&job.ctx, &job.payload);
            match result {
                Ok(()) => drop(guard),
                Err(error) => {
                    let message = error.to_string();
                    let (report, file) =
                        guard
                            .job()
                            .map_or((PersistErrorReport::Flush, "pending write"), |job| {
                                let report = if job.report == PersistErrorReport::Silent {
                                    PersistErrorReport::Flush
                                } else {
                                    job.report
                                };
                                (report, job.payload.state_file().label())
                            });
                    tracing::warn!("could not persist {file}: {message}");
                    guard.requeue();
                    drop(guard);
                    return Some((report, message));
                }
            }
        }
        None
    }
}

fn flush_timeout_message(timeout: Duration) -> String {
    format!(
        "timed out after {}ms waiting for an in-flight save",
        timeout.as_millis()
    )
}

struct InFlightGuard<'a> {
    queue: &'a PersistQueue,
    key: PersistKey,
    generation: u64,
    worker_owned: bool,
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        let mut state = self.queue.lock_state();
        let panicking = std::thread::panicking();
        let mut changed = false;
        let mut remove = false;
        if let Some(slot) = state.slots.get_mut(&self.key) {
            if slot.in_flight == Some(self.generation) {
                slot.in_flight = None;
                changed = true;
            }
            if self.worker_owned && panicking && slot.worker_active {
                slot.worker_active = false;
                changed = true;
            }
            if slot.pending.is_none() && slot.in_flight.is_none() && !slot.worker_active {
                remove = true;
            }
        }
        if remove {
            state.slots.remove(&self.key);
        }
        drop(state);
        if changed || remove {
            self.queue.inner.wake.notify_all();
        }
    }
}

pub(super) struct JobGuard<'a> {
    queue: &'a PersistQueue,
    job: Option<PendingWrite>,
    _in_flight: InFlightGuard<'a>,
}

impl<'a> JobGuard<'a> {
    pub(super) fn new(queue: &'a PersistQueue, job: PendingWrite, worker_owned: bool) -> Self {
        let in_flight = InFlightGuard {
            queue,
            key: job.key.clone(),
            generation: job.generation,
            worker_owned,
        };
        Self {
            queue,
            job: Some(job),
            _in_flight: in_flight,
        }
    }

    pub(super) const fn job(&self) -> Option<&PendingWrite> {
        self.job.as_ref()
    }

    fn requeue(&mut self) {
        if let Some(job) = self.job.take() {
            self.queue.requeue_job(job);
        }
    }
}

impl Drop for JobGuard<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.requeue();
        }
    }
}
