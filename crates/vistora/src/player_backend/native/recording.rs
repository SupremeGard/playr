use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

use crate::services::playback::capture::{self, CaptureError};
use crate::state::player_ui_state::{BackendRecordingOutcome, BackendRecordingState};

use super::super::CaptureOutcome;

pub(super) type CaptureReply = gpui_kit::base::async_util::Sender<CaptureOutcome>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RecordingCause {
    UserStop,
    SourceChange,
    StreamEnd,
    SessionClose,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RecordingJob {
    pub(super) path: PathBuf,
    pub(super) seq: u64,
}

#[derive(Default)]
struct RecordingShared {
    active: Option<PathBuf>,
    outcome: Option<BackendRecordingOutcome>,
    next_seq: u64,
}

#[derive(Clone, Default)]
pub(super) struct RecordingCoordinator {
    shared: Arc<Mutex<RecordingShared>>,
}

impl RecordingCoordinator {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn is_active(&self) -> bool {
        self.lock().active.is_some()
    }

    pub(super) fn mark_active(&self, path: PathBuf) {
        self.lock().active = Some(path);
    }

    pub(super) fn detach_active(&self) -> Option<RecordingJob> {
        let mut shared = self.lock();
        let path = shared.active.take()?;
        shared.next_seq = shared.next_seq.saturating_add(1);
        let seq = shared.next_seq;
        drop(shared);
        Some(RecordingJob { path, seq })
    }

    pub(super) fn snapshot(&self) -> BackendRecordingState {
        let shared = self.lock();
        BackendRecordingState {
            active: shared.active.is_some(),
            path: shared
                .active
                .as_ref()
                .map(|path| path.display().to_string()),
            outcome: shared.outcome.clone(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, RecordingShared> {
        self.shared
            .lock()
            .expect("native recording state mutex poisoned")
    }

    fn publish(&self, outcome: BackendRecordingOutcome) {
        let mut shared = self.lock();
        if shared
            .outcome
            .as_ref()
            .is_none_or(|existing| outcome.seq > existing.seq)
        {
            shared.outcome = Some(outcome);
        }
    }

    pub(super) fn spawn_open_finalize(
        &self,
        job: RecordingJob,
        stop_error: Option<String>,
        cause: RecordingCause,
        reply: Option<CaptureReply>,
    ) {
        let coordinator = self.clone();
        let thread_job = job.clone();
        let thread_reply = reply.clone();
        let spawn = thread::Builder::new()
            .name("vistora-recording-finalize".to_string())
            .spawn(move || {
                let validation = if stop_error.is_some() {
                    Ok(0)
                } else {
                    capture::wait_for_stable_file(
                        &thread_job.path,
                        capture::RECORDING_STOP_TIMEOUT,
                        capture::RECORDING_STOP_POLL,
                    )
                    .and_then(|_| capture::validate_recording_file(&thread_job.path))
                };
                let outcome = complete_recording(&thread_job, cause, stop_error, validation);
                coordinator.publish(outcome.clone());
                if let Some(reply) = thread_reply {
                    send_stop_reply(reply, outcome);
                }
            });
        if let Err(error) = spawn {
            tracing::warn!(%error, "recording finalizer thread could not start");
            capture::cleanup_recording_file(&job.path);
            let outcome = BackendRecordingOutcome::failed(
                job.seq,
                &job.path,
                format!("recording finalizer unavailable: {error}"),
            );
            self.publish(outcome.clone());
            if let Some(reply) = reply {
                send_stop_reply(reply, outcome);
            }
        }
    }

    pub(super) fn spawn_failed_cleanup(&self, job: RecordingJob, note: impl Into<String>) {
        let note = note.into();
        let coordinator = self.clone();
        let thread_job = job.clone();
        let thread_note = note.clone();
        let spawn = thread::Builder::new()
            .name("vistora-recording-failure".to_string())
            .spawn(move || {
                capture::cleanup_recording_file(&thread_job.path);
                let outcome =
                    BackendRecordingOutcome::failed(thread_job.seq, &thread_job.path, thread_note);
                coordinator.publish(outcome);
            });
        if let Err(error) = spawn {
            tracing::warn!(%error, "recording failure cleanup thread could not start");
            capture::cleanup_recording_file(&job.path);
            let outcome = BackendRecordingOutcome::failed(
                job.seq,
                &job.path,
                format!("{note}; cleanup unavailable: {error}"),
            );
            self.publish(outcome);
        }
    }

    pub(super) fn spawn_closed_finalize(
        &self,
        job: RecordingJob,
        stop_error: Option<String>,
        cause: RecordingCause,
    ) {
        let coordinator = self.clone();
        let thread_job = job.clone();
        let spawn = thread::Builder::new()
            .name("vistora-recording-cleanup".to_string())
            .spawn(move || {
                let validation = if stop_error.is_some() {
                    Ok(0)
                } else {
                    capture::validate_recording_file(&thread_job.path)
                };
                let outcome = complete_recording(&thread_job, cause, stop_error, validation);
                coordinator.publish(outcome);
            });
        if let Err(error) = spawn {
            tracing::warn!(%error, "recording cleanup thread could not start");
            capture::cleanup_recording_file(&job.path);
            let outcome = BackendRecordingOutcome::failed(
                job.seq,
                &job.path,
                format!("recording cleanup unavailable: {error}"),
            );
            self.publish(outcome);
        }
    }
}

fn send_stop_reply(reply: CaptureReply, outcome: BackendRecordingOutcome) {
    if reply
        .try_send(CaptureOutcome::RecordingStop {
            result: Ok(outcome),
        })
        .is_err()
    {
        tracing::debug!("recording stop reply receiver dropped");
    }
}

pub(super) fn complete_recording(
    job: &RecordingJob,
    cause: RecordingCause,
    stop_error: Option<String>,
    validation: Result<u64, CaptureError>,
) -> BackendRecordingOutcome {
    if let Some(error) = stop_error {
        capture::cleanup_recording_file(&job.path);
        let note = match validation {
            Ok(_) => error,
            Err(validation_error) => format!("{error}; {validation_error}"),
        };
        return BackendRecordingOutcome::failed(job.seq, &job.path, note);
    }
    match validation {
        Ok(_) if cause == RecordingCause::SessionClose => {
            BackendRecordingOutcome::cancelled(job.seq, &job.path)
        }
        Ok(_) => BackendRecordingOutcome::saved(job.seq, &job.path),
        Err(error) => {
            capture::cleanup_recording_file(&job.path);
            BackendRecordingOutcome::failed(job.seq, &job.path, error.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::player_ui_state::BackendRecordingOutcomeStatus;
    use std::fs;

    fn job(path: PathBuf, seq: u64) -> RecordingJob {
        RecordingJob { path, seq }
    }

    #[test]
    fn complete_recording_classifies_saved_cancelled_and_stop_errors() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("saved.mkv");
        let saved =
            complete_recording(&job(path.clone(), 1), RecordingCause::UserStop, None, Ok(8));
        assert_eq!(saved.status, BackendRecordingOutcomeStatus::Saved);

        let cancelled = complete_recording(
            &job(path.clone(), 2),
            RecordingCause::SessionClose,
            None,
            Ok(8),
        );
        assert_eq!(cancelled.status, BackendRecordingOutcomeStatus::Cancelled);

        fs::write(&path, b"valid").expect("write recording");
        let stop_failed = complete_recording(
            &job(path.clone(), 3),
            RecordingCause::UserStop,
            Some("mpv rejected stop".to_string()),
            Ok(5),
        );
        assert_eq!(stop_failed.status, BackendRecordingOutcomeStatus::Failed);
        assert_eq!(stop_failed.note.as_deref(), Some("mpv rejected stop"));
        assert!(
            !path.exists(),
            "stop-property failure reports failure and attempts cleanup"
        );
    }

    #[test]
    fn complete_recording_removes_invalid_files_and_reports_failure() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("partial.mkv");
        fs::write(&path, b"header only").expect("write partial");
        let outcome = complete_recording(
            &job(path.clone(), 4),
            RecordingCause::UserStop,
            None,
            Err(CaptureError::EmptyRecording {
                path: path.display().to_string(),
            }),
        );
        assert_eq!(outcome.status, BackendRecordingOutcomeStatus::Failed);
        assert!(
            outcome
                .note
                .as_deref()
                .is_some_and(|note| note.contains("recording contained no playable media")),
            "failure note records validation failure"
        );
        assert!(
            !path.exists(),
            "invalid/empty recording file is cleaned up explicitly"
        );
    }

    #[test]
    fn coordinator_publishes_newest_outcome_and_detaches_active_once() {
        let coordinator = RecordingCoordinator::new();
        assert_eq!(coordinator.snapshot(), BackendRecordingState::default());
        coordinator.mark_active(PathBuf::from("/tmp/a.mkv"));
        let snapshot = coordinator.snapshot();
        assert!(snapshot.active);
        assert_eq!(snapshot.path.as_deref(), Some("/tmp/a.mkv"));
        let first = coordinator.detach_active().expect("active job");
        assert_eq!(first.seq, 1);
        assert!(coordinator.detach_active().is_none());
        coordinator.mark_active(PathBuf::from("/tmp/b.mkv"));
        let second = coordinator.detach_active().expect("second job");
        assert_eq!(second.seq, 2);
        coordinator.publish(BackendRecordingOutcome::failed(
            second.seq,
            &second.path,
            "stop failed",
        ));
        coordinator.publish(BackendRecordingOutcome::saved(first.seq, &first.path));
        assert_eq!(
            coordinator.snapshot().outcome.expect("outcome").seq,
            2,
            "older finalizer results cannot overwrite newer outcomes"
        );
    }

    #[test]
    fn failed_cleanup_transitions_active_recording_to_terminal_failure() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("broken.mkv");
        fs::write(&path, b"partial header").expect("write partial recording");
        let coordinator = RecordingCoordinator::new();
        coordinator.mark_active(path.clone());
        let job = coordinator.detach_active().expect("active job");
        coordinator.spawn_failed_cleanup(job, "Writing header failed.");
        let snapshot = wait_for_outcome(&coordinator);
        assert!(!snapshot.active);
        assert_eq!(snapshot.path, None);
        let outcome = snapshot.outcome.expect("failure outcome");
        assert_eq!(outcome.status, BackendRecordingOutcomeStatus::Failed);
        assert_eq!(outcome.note.as_deref(), Some("Writing header failed."));
        assert_eq!(outcome.path, path.display().to_string());
        assert!(
            !path.exists(),
            "recorder failure cleanup removes the partial output file"
        );
    }

    fn wait_for_outcome(coordinator: &RecordingCoordinator) -> BackendRecordingState {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            let snapshot = coordinator.snapshot();
            if snapshot.outcome.is_some() {
                return snapshot;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for recording failure outcome"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}
