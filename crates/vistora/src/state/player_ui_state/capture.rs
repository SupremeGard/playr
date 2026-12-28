use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CaptureNote {
    Info(String),
    Error(String),
}

impl CaptureNote {
    #[must_use]
    pub(crate) fn message(&self) -> &str {
        match self {
            Self::Info(message) | Self::Error(message) => message,
        }
    }

    #[must_use]
    pub(crate) const fn is_error(&self) -> bool {
        matches!(self, Self::Error(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BackendRecordingOutcomeStatus {
    Saved,
    Failed,
    Cancelled,
}

impl BackendRecordingOutcomeStatus {
    #[must_use]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Saved => "saved",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    #[must_use]
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "saved" => Some(Self::Saved),
            "failed" => Some(Self::Failed),
            "cancelled" => Some(Self::Cancelled),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BackendRecordingOutcome {
    pub(crate) seq: u64,
    pub(crate) status: BackendRecordingOutcomeStatus,
    pub(crate) path: String,
    pub(crate) note: Option<String>,
}

impl BackendRecordingOutcome {
    #[cfg_attr(
        not(any(feature = "native-player", all(test, feature = "vistora-tests"))),
        allow(
            dead_code,
            reason = "recording outcomes are constructed by the native player backend and capture tests"
        )
    )]
    #[must_use]
    pub(crate) fn saved(seq: u64, path: &Path) -> Self {
        Self {
            seq,
            status: BackendRecordingOutcomeStatus::Saved,
            path: path.display().to_string(),
            note: None,
        }
    }

    #[cfg_attr(
        not(any(feature = "native-player", all(test, feature = "vistora-tests"))),
        allow(
            dead_code,
            reason = "recording outcomes are constructed by the native player backend and capture tests"
        )
    )]
    #[must_use]
    pub(crate) fn failed(seq: u64, path: &Path, note: impl Into<String>) -> Self {
        Self {
            seq,
            status: BackendRecordingOutcomeStatus::Failed,
            path: path.display().to_string(),
            note: Some(note.into()),
        }
    }

    #[cfg_attr(
        not(any(feature = "native-player", all(test, feature = "vistora-tests"))),
        allow(
            dead_code,
            reason = "recording outcomes are constructed by the native player backend and capture tests"
        )
    )]
    #[must_use]
    pub(crate) fn cancelled(seq: u64, path: &Path) -> Self {
        Self {
            seq,
            status: BackendRecordingOutcomeStatus::Cancelled,
            path: path.display().to_string(),
            note: None,
        }
    }

    #[must_use]
    pub(crate) fn file_name(&self) -> String {
        Path::new(&self.path).file_name().map_or_else(
            || self.path.clone(),
            |name| name.to_string_lossy().into_owned(),
        )
    }

    #[must_use]
    pub(crate) fn capture_note(&self) -> CaptureNote {
        match self.status {
            BackendRecordingOutcomeStatus::Saved => {
                CaptureNote::Info(format!("Recording saved to {}", self.file_name()))
            }
            BackendRecordingOutcomeStatus::Failed => {
                let note = self.note.as_deref().unwrap_or("recording failed");
                CaptureNote::Error(format!("Couldn’t save recording: {note}"))
            }
            BackendRecordingOutcomeStatus::Cancelled => {
                CaptureNote::Info("Recording cancelled".to_string())
            }
        }
    }

    #[cfg_attr(
        not(any(test, feature = "native-player")),
        allow(
            dead_code,
            reason = "recording snapshots are serialized by the native player backend"
        )
    )]
    fn to_json(&self) -> Value {
        json!({
            "seq": self.seq,
            "status": self.status.as_str(),
            "path": self.path,
            "note": self.note,
        })
    }

    fn from_json(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let status = BackendRecordingOutcomeStatus::parse(object.get("status")?.as_str()?)?;
        let seq = object.get("seq")?.as_u64()?;
        let path = object.get("path")?.as_str()?.to_string();
        let note = object
            .get("note")
            .and_then(Value::as_str)
            .map(str::to_string);
        Some(Self {
            seq,
            status,
            path,
            note,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BackendRecordingState {
    pub(crate) active: bool,
    pub(crate) path: Option<String>,
    pub(crate) outcome: Option<BackendRecordingOutcome>,
}

impl BackendRecordingState {
    #[cfg_attr(
        not(any(test, feature = "native-player")),
        allow(
            dead_code,
            reason = "recording snapshots are serialized by the native player backend"
        )
    )]
    #[must_use]
    pub(crate) fn to_json(&self) -> Value {
        json!({
            "active": self.active,
            "path": self.path,
            "outcome": self.outcome.as_ref().map(BackendRecordingOutcome::to_json),
        })
    }

    #[must_use]
    pub(crate) fn from_json(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let active = object
            .get("active")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let path = object
            .get("path")
            .and_then(Value::as_str)
            .map(str::to_string);
        let outcome = object
            .get("outcome")
            .filter(|value| !value.is_null())
            .and_then(BackendRecordingOutcome::from_json);
        Some(Self {
            active,
            path,
            outcome,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RecordingPhase {
    #[default]
    Idle,
    Starting,
    Recording,
    Stopping,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RecordingToggleIntent {
    Start,
    Stop,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordingUi {
    phase: RecordingPhase,
    path: Option<PathBuf>,
    started_at: Option<Instant>,
    elapsed_secs: f64,
    last_outcome_seq: Option<u64>,
    backend_active_seen: bool,
}

impl RecordingUi {
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn phase(&self) -> RecordingPhase {
        self.phase
    }

    #[must_use]
    pub(crate) const fn is_recording(&self) -> bool {
        matches!(self.phase, RecordingPhase::Recording)
    }

    #[must_use]
    pub(crate) const fn is_active(&self) -> bool {
        !matches!(self.phase, RecordingPhase::Idle)
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) const fn is_busy(&self) -> bool {
        matches!(
            self.phase,
            RecordingPhase::Starting | RecordingPhase::Stopping
        )
    }

    #[must_use]
    pub(crate) const fn can_toggle(&self) -> bool {
        matches!(self.phase, RecordingPhase::Idle | RecordingPhase::Recording)
    }

    #[must_use]
    pub(crate) const fn toggle_intent(&self) -> Option<RecordingToggleIntent> {
        match self.phase {
            RecordingPhase::Idle => Some(RecordingToggleIntent::Start),
            RecordingPhase::Recording => Some(RecordingToggleIntent::Stop),
            RecordingPhase::Starting | RecordingPhase::Stopping => None,
        }
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn file_name(&self) -> Option<String> {
        self.path
            .as_deref()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) const fn elapsed_secs(&self) -> f64 {
        self.elapsed_secs
    }

    pub(crate) fn begin_start(&mut self, path: PathBuf) {
        debug_assert_eq!(self.phase, RecordingPhase::Idle);
        self.phase = RecordingPhase::Starting;
        self.path = Some(path);
        self.started_at = None;
        self.elapsed_secs = 0.0;
        self.backend_active_seen = false;
    }

    pub(crate) fn begin_stop(&mut self) {
        debug_assert_eq!(self.phase, RecordingPhase::Recording);
        self.phase = RecordingPhase::Stopping;
    }

    pub(crate) fn start_succeeded(&mut self, now: Instant) -> bool {
        if self.phase != RecordingPhase::Starting {
            return false;
        }
        self.phase = RecordingPhase::Recording;
        self.started_at = Some(now);
        self.elapsed_secs = 0.0;
        true
    }

    pub(crate) fn start_failed(&mut self) {
        if self.phase == RecordingPhase::Starting {
            self.clear_active();
        }
    }

    pub(crate) fn stop_failed(&mut self) {
        if self.phase == RecordingPhase::Stopping {
            self.clear_active();
        }
    }

    pub(crate) fn reset(&mut self) {
        self.clear_active();
    }

    fn clear_active(&mut self) {
        self.phase = RecordingPhase::Idle;
        self.path = None;
        self.started_at = None;
        self.elapsed_secs = 0.0;
        self.backend_active_seen = false;
    }

    pub(crate) fn tick(&mut self, now: Instant) {
        if let Some(started_at) = self.started_at
            && matches!(
                self.phase,
                RecordingPhase::Recording | RecordingPhase::Stopping
            )
        {
            self.elapsed_secs = now.saturating_duration_since(started_at).as_secs_f64();
        }
    }

    pub(crate) fn apply_backend_state(
        &mut self,
        state: Option<&BackendRecordingState>,
    ) -> Option<CaptureNote> {
        let state = state?;
        let new_outcome = state
            .outcome
            .as_ref()
            .filter(|outcome| self.last_outcome_seq.is_none_or(|seq| outcome.seq > seq));
        match self.phase {
            RecordingPhase::Idle => {
                if let Some(outcome) = new_outcome {
                    self.last_outcome_seq = Some(outcome.seq);
                }
                None
            }
            RecordingPhase::Starting => {
                if state.active {
                    self.backend_active_seen = true;
                    if let Some(outcome) = new_outcome {
                        self.last_outcome_seq = Some(outcome.seq);
                    }
                }
                None
            }
            RecordingPhase::Recording => {
                if state.active {
                    self.backend_active_seen = true;
                    if let Some(outcome) = new_outcome {
                        self.last_outcome_seq = Some(outcome.seq);
                    }
                    return None;
                }
                if let Some(outcome) = new_outcome {
                    self.last_outcome_seq = Some(outcome.seq);
                    let note = outcome.capture_note();
                    self.clear_active();
                    return Some(note);
                }
                if self.backend_active_seen {
                    self.phase = RecordingPhase::Stopping;
                }
                None
            }
            RecordingPhase::Stopping => {
                let outcome = new_outcome?;
                self.last_outcome_seq = Some(outcome.seq);
                let note = outcome.capture_note();
                self.clear_active();
                Some(note)
            }
        }
    }

    pub(crate) fn apply_backend_outcome(
        &mut self,
        outcome: &BackendRecordingOutcome,
    ) -> Option<CaptureNote> {
        if self.last_outcome_seq.is_some_and(|seq| outcome.seq <= seq) {
            return None;
        }
        self.last_outcome_seq = Some(outcome.seq);
        if !matches!(
            self.phase,
            RecordingPhase::Recording | RecordingPhase::Stopping
        ) {
            return None;
        }
        let note = outcome.capture_note();
        self.clear_active();
        Some(note)
    }

    #[must_use]
    pub(crate) fn indicator_label(&self) -> Option<String> {
        self.is_recording()
            .then(|| format!("REC {}", format_recording_elapsed(self.elapsed_secs)))
    }

    #[must_use]
    pub(crate) fn menu_label(&self) -> Option<String> {
        match self.phase {
            RecordingPhase::Idle => None,
            RecordingPhase::Starting => Some("Starting…".to_string()),
            RecordingPhase::Recording => self.indicator_label(),
            RecordingPhase::Stopping => Some("Stopping…".to_string()),
        }
    }

    #[must_use]
    pub(crate) const fn toggle_label(&self) -> &'static str {
        match self.phase {
            RecordingPhase::Idle => "Start recording",
            RecordingPhase::Starting => "Starting recording",
            RecordingPhase::Recording => "Stop recording",
            RecordingPhase::Stopping => "Stopping recording",
        }
    }
}

#[must_use]
pub(crate) fn format_recording_elapsed(elapsed_secs: f64) -> String {
    let total = if elapsed_secs.is_finite() && elapsed_secs > 0.0 {
        std::time::Duration::try_from_secs_f64(elapsed_secs)
            .map_or(0, |duration| duration.as_secs())
    } else {
        0
    };
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn backend_outcome(seq: u64, status: BackendRecordingOutcomeStatus) -> BackendRecordingOutcome {
        BackendRecordingOutcome {
            seq,
            status,
            path: "/tmp/Vistora Recording.mkv".to_string(),
            note: (status == BackendRecordingOutcomeStatus::Failed)
                .then(|| "recording contained no playable media".to_string()),
        }
    }

    #[test]
    fn backend_recording_state_json_roundtrips_outcomes() {
        let state = BackendRecordingState {
            active: true,
            path: Some("/tmp/live.mkv".to_string()),
            outcome: Some(backend_outcome(3, BackendRecordingOutcomeStatus::Failed)),
        };
        let json = state.to_json();
        assert_eq!(json["active"], true);
        assert_eq!(json["outcome"]["status"], "failed");
        assert_eq!(json["outcome"]["seq"], 3);
        assert_eq!(BackendRecordingState::from_json(&json), Some(state));
        assert_eq!(
            BackendRecordingState::from_json(&json!({"active": true})),
            Some(BackendRecordingState {
                active: true,
                path: None,
                outcome: None,
            })
        );
        assert_eq!(BackendRecordingState::from_json(&json!("bad")), None);
    }

    #[test]
    fn recording_ui_all_phases_toggle_intent_and_labels() {
        let scenario = |phase: RecordingPhase| {
            let mut recording = RecordingUi::default();
            match phase {
                RecordingPhase::Idle => {}
                RecordingPhase::Starting => {
                    recording.begin_start(PathBuf::from("/tmp/a.mkv"));
                }
                RecordingPhase::Recording => {
                    recording.begin_start(PathBuf::from("/tmp/a.mkv"));
                    assert!(recording.start_succeeded(Instant::now()));
                }
                RecordingPhase::Stopping => {
                    recording.begin_start(PathBuf::from("/tmp/a.mkv"));
                    assert!(recording.start_succeeded(Instant::now()));
                    recording.begin_stop();
                }
            }
            recording
        };
        for (phase, intent, can_toggle, toggle_label, menu_label) in [
            (
                RecordingPhase::Idle,
                Some(RecordingToggleIntent::Start),
                true,
                "Start recording",
                None,
            ),
            (
                RecordingPhase::Starting,
                None,
                false,
                "Starting recording",
                Some("Starting…"),
            ),
            (
                RecordingPhase::Recording,
                Some(RecordingToggleIntent::Stop),
                true,
                "Stop recording",
                Some("REC 0:00"),
            ),
            (
                RecordingPhase::Stopping,
                None,
                false,
                "Stopping recording",
                Some("Stopping…"),
            ),
        ] {
            let recording = scenario(phase);
            assert_eq!(recording.phase(), phase);
            assert_eq!(recording.toggle_intent(), intent);
            assert_eq!(recording.can_toggle(), can_toggle);
            assert_eq!(recording.toggle_label(), toggle_label);
            assert_eq!(recording.menu_label().as_deref(), menu_label);
            assert_eq!(
                recording.is_busy(),
                matches!(phase, RecordingPhase::Starting | RecordingPhase::Stopping)
            );
            assert_eq!(recording.is_recording(), phase == RecordingPhase::Recording);
            assert_eq!(recording.is_active(), phase != RecordingPhase::Idle);
        }
    }

    #[test]
    fn recording_ui_start_and_stop_transitions_handle_every_phase() {
        let path = PathBuf::from("/tmp/Vistora Recording.mkv");
        let mut recording = RecordingUi::default();
        recording.begin_start(path.clone());
        assert_eq!(recording.phase(), RecordingPhase::Starting);
        let started = Instant::now();
        assert!(
            recording
                .apply_backend_state(Some(&BackendRecordingState {
                    active: true,
                    path: Some(path.display().to_string()),
                    outcome: Some(backend_outcome(1, BackendRecordingOutcomeStatus::Saved)),
                }))
                .is_none(),
            "starting ignores terminal outcomes as notes"
        );
        assert_eq!(recording.phase(), RecordingPhase::Starting);
        assert!(recording.start_succeeded(started));
        assert!(!recording.start_succeeded(started));
        recording.tick(started + Duration::from_secs(65));
        assert_eq!(recording.elapsed_secs(), 65.0);
        assert_eq!(recording.indicator_label().as_deref(), Some("REC 1:05"));
        assert_eq!(
            recording.file_name().as_deref(),
            Some("Vistora Recording.mkv")
        );

        recording.begin_stop();
        assert_eq!(recording.phase(), RecordingPhase::Stopping);
        let note = recording
            .apply_backend_outcome(&backend_outcome(2, BackendRecordingOutcomeStatus::Saved))
            .expect("saved outcome note");
        assert_eq!(note.message(), "Recording saved to Vistora Recording.mkv");
        assert!(!note.is_error());
        assert_eq!(recording.phase(), RecordingPhase::Idle);
        assert_eq!(recording.path(), None);

        let mut failed_start = RecordingUi::default();
        failed_start.begin_start(path.clone());
        failed_start.start_failed();
        assert_eq!(failed_start.phase(), RecordingPhase::Idle);
        let mut failed_stop = RecordingUi::default();
        failed_stop.begin_start(path.clone());
        failed_stop.start_succeeded(Instant::now());
        failed_stop.begin_stop();
        failed_stop.stop_failed();
        assert_eq!(failed_stop.phase(), RecordingPhase::Idle);
        failed_stop.stop_failed();
        assert_eq!(failed_stop.phase(), RecordingPhase::Idle);
        failed_stop.start_failed();
        assert_eq!(failed_stop.phase(), RecordingPhase::Idle);
    }

    #[test]
    fn recording_ui_backend_state_distinguishes_saved_failed_and_cancelled() {
        let path = "/tmp/Vistora Recording.mkv";
        for (status, expected, is_error) in [
            (
                BackendRecordingOutcomeStatus::Saved,
                "Recording saved to Vistora Recording.mkv",
                false,
            ),
            (
                BackendRecordingOutcomeStatus::Failed,
                "Couldn’t save recording: recording contained no playable media",
                true,
            ),
            (
                BackendRecordingOutcomeStatus::Cancelled,
                "Recording cancelled",
                false,
            ),
        ] {
            let mut recording = RecordingUi::default();
            recording.begin_start(PathBuf::from(path));
            assert!(recording.start_succeeded(Instant::now()));
            let note = recording
                .apply_backend_state(Some(&BackendRecordingState {
                    active: false,
                    path: None,
                    outcome: Some(backend_outcome(4, status)),
                }))
                .expect("terminal backend outcome produces note");
            assert_eq!(note.message(), expected);
            assert_eq!(note.is_error(), is_error);
            assert_eq!(recording.phase(), RecordingPhase::Idle);
        }

        let mut stale = RecordingUi::default();
        stale.begin_start(PathBuf::from(path));
        assert!(stale.start_succeeded(Instant::now()));
        assert_eq!(
            stale.apply_backend_state(Some(&BackendRecordingState {
                active: true,
                path: Some(path.to_string()),
                outcome: Some(backend_outcome(1, BackendRecordingOutcomeStatus::Saved)),
            })),
            None,
            "a stale outcome while backend is active is consumed without ending the recording"
        );
        assert_eq!(stale.phase(), RecordingPhase::Recording);
        assert_eq!(
            stale.apply_backend_state(Some(&BackendRecordingState::default())),
            None
        );
        assert_eq!(
            stale.phase(),
            RecordingPhase::Stopping,
            "confirmed backend inactive moves a recording into stopping until the terminal outcome arrives"
        );
        let note = stale
            .apply_backend_state(Some(&BackendRecordingState {
                active: false,
                path: None,
                outcome: Some(backend_outcome(2, BackendRecordingOutcomeStatus::Saved)),
            }))
            .expect("new outcome resolves stopping");
        assert_eq!(note.message(), "Recording saved to Vistora Recording.mkv");
    }

    #[test]
    fn recording_ui_ignores_unconfirmed_inactive_snapshot_until_backend_confirms() {
        let path = PathBuf::from("/tmp/race.mkv");
        let mut recording = RecordingUi::default();
        recording.begin_start(path.clone());
        assert!(recording.start_succeeded(Instant::now()));
        assert_eq!(
            recording.apply_backend_state(Some(&BackendRecordingState::default())),
            None,
            "a poll taken before start confirmation must not end the new recording"
        );
        assert_eq!(recording.phase(), RecordingPhase::Recording);
        assert_eq!(
            recording.apply_backend_state(Some(&BackendRecordingState {
                active: true,
                path: Some(path.display().to_string()),
                outcome: None,
            })),
            None
        );
        assert_eq!(
            recording.apply_backend_state(Some(&BackendRecordingState {
                active: false,
                path: None,
                outcome: None,
            })),
            None
        );
        assert_eq!(recording.phase(), RecordingPhase::Stopping);
    }

    #[test]
    fn recording_ui_deduplicates_backend_outcomes_by_sequence() {
        let mut recording = RecordingUi::default();
        recording.begin_start(PathBuf::from("/tmp/a.mkv"));
        assert!(recording.start_succeeded(Instant::now()));
        recording.begin_stop();
        let outcome = backend_outcome(5, BackendRecordingOutcomeStatus::Saved);
        let first = recording
            .apply_backend_outcome(&outcome)
            .expect("first note");
        assert_eq!(first.message(), "Recording saved to Vistora Recording.mkv");
        assert_eq!(recording.apply_backend_outcome(&outcome), None);
        let mut idle = RecordingUi::default();
        assert_eq!(idle.apply_backend_outcome(&outcome), None);
        assert_eq!(idle.phase(), RecordingPhase::Idle);
    }

    #[test]
    fn recording_elapsed_formats_minutes_and_hours() {
        assert_eq!(format_recording_elapsed(0.0), "0:00");
        assert_eq!(format_recording_elapsed(-3.0), "0:00");
        assert_eq!(format_recording_elapsed(f64::NAN), "0:00");
        assert_eq!(format_recording_elapsed(5.9), "0:05");
        assert_eq!(format_recording_elapsed(65.0), "1:05");
        assert_eq!(format_recording_elapsed(3661.0), "1:01:01");
    }
}
