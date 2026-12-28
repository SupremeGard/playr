use std::path::{Path, PathBuf};
use std::time::Instant;

use gpui_kit::{ClipboardItem, Context, Image, ImageFormat};

use super::super::app::VistoraView;
use super::super::player_backend::{
    CaptureAction, CaptureOutcome, ClipboardRequest, RecordingRequest, ScreenshotRequest,
};
use super::super::services::playback::capture::{self, CaptureFolderKind};
use super::super::state::player_ui_state::{CapturePreferences, RecordingToggleIntent};

#[derive(Clone, Copy)]
pub(crate) enum CaptureUiCommand {
    Screenshot,
    CopyFrame,
    ToggleRecording,
}

impl VistoraView {
    pub(crate) fn player_command_capture(
        &mut self,
        command: CaptureUiCommand,
        cx: &mut Context<Self>,
    ) {
        match command {
            CaptureUiCommand::Screenshot => self.capture_screenshot_command(cx),
            CaptureUiCommand::CopyFrame => self.copy_frame_command(cx),
            CaptureUiCommand::ToggleRecording => self.toggle_recording_command(cx),
        }
        self.sync_player_menu(cx);
        cx.notify();
    }

    fn capture_preferences(&self) -> CapturePreferences {
        self.settings_ctl
            .settings
            .player_preferences
            .capture
            .sanitized()
    }

    fn capture_title(&self) -> String {
        self.player_ctl
            .player_media
            .as_ref()
            .map(|media| media.title.clone())
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| self.player_ctl.ui.title.clone())
    }

    fn set_capture_error(&mut self, message: String) {
        tracing::warn!(%message, "player capture error");
        self.player_ctl.ui.set_capture_note_error(message);
    }

    fn capture_screenshot_command(&mut self, cx: &mut Context<Self>) {
        if !self.player_ctl.ui.screenshot_controls_available() {
            return;
        }
        let prefs = self.capture_preferences();
        let folder = match prepare_capture_folder(
            prefs.screenshots_folder.as_deref(),
            CaptureFolderKind::Screenshots,
        ) {
            Ok(folder) => folder,
            Err(error) => {
                self.set_capture_error(format!("Couldn’t save screenshot: {error}"));
                return;
            }
        };
        let title = self.capture_title();
        let path = capture::screenshot_path(&folder, &title, prefs.format, Path::exists);
        self.player_ctl.ui.clear_capture_note();
        self.begin_capture_action(
            CaptureAction::Screenshot(ScreenshotRequest {
                path,
                format: prefs.format,
                include_subtitles: prefs.include_subtitles,
            }),
            cx,
        );
    }

    fn copy_frame_command(&mut self, cx: &mut Context<Self>) {
        if !self.player_ctl.ui.clipboard_controls_available() {
            return;
        }
        let prefs = self.capture_preferences();
        let temp_path = capture::fresh_clipboard_temp_png_path();
        self.player_ctl.ui.clear_capture_note();
        self.begin_capture_action(
            CaptureAction::ClipboardFrame(ClipboardRequest {
                temp_path,
                include_subtitles: prefs.include_subtitles,
            }),
            cx,
        );
    }

    fn toggle_recording_command(&mut self, cx: &mut Context<Self>) {
        if !self.player_ctl.ui.recording_controls_available() {
            return;
        }
        let Some(intent) = self.player_ctl.ui.recording.toggle_intent() else {
            return;
        };
        match intent {
            RecordingToggleIntent::Start => {
                let prefs = self.capture_preferences();
                let folder = match prepare_capture_folder(
                    prefs.recordings_folder.as_deref(),
                    CaptureFolderKind::Recordings,
                ) {
                    Ok(folder) => folder,
                    Err(error) => {
                        self.set_capture_error(format!("Couldn’t start recording: {error}"));
                        return;
                    }
                };
                let title = self.capture_title();
                let path = capture::recording_path(&folder, &title, Path::exists);
                self.player_ctl.ui.recording.begin_start(path.clone());
                self.player_ctl.ui.clear_capture_note();
                self.begin_capture_action(
                    CaptureAction::StartRecording(RecordingRequest { path }),
                    cx,
                );
            }
            RecordingToggleIntent::Stop => {
                self.player_ctl.ui.recording.begin_stop();
                self.player_ctl.ui.clear_capture_note();
                self.begin_capture_action(CaptureAction::StopRecording, cx);
            }
        }
    }

    fn begin_capture_action(&mut self, action: CaptureAction, cx: &mut Context<Self>) {
        let unavailable = action.failure_outcome("capture is unavailable");
        let cancelled = action.failure_outcome("capture request was cancelled");
        let Some(receiver) = self.player_ctl.backend.capture(action) else {
            self.finish_capture_action(unavailable, cx);
            return;
        };
        let generation = self.player_ctl.embedded_session_generation;
        let task = cx.spawn(async move |this, cx| {
            let outcome = receiver.recv().await.unwrap_or(cancelled);
            let _ = this.update(cx, |view, cx| {
                if !view.player_ctl.embedded_session_is_current(generation) {
                    return;
                }
                view.finish_capture_action(outcome, cx);
            });
        });
        task.detach();
    }

    fn finish_capture_action(&mut self, outcome: CaptureOutcome, cx: &mut Context<Self>) {
        match outcome {
            CaptureOutcome::Screenshot { path, result } => match result {
                Ok(saved) => {
                    let name = display_file_name(&path);
                    self.player_ctl.ui.set_capture_note_info(format!(
                        "Saved screenshot {name} ({}×{})",
                        saved.width, saved.height
                    ));
                    tracing::info!(
                        path = %path.display(),
                        width = saved.width,
                        height = saved.height,
                        "player screenshot saved"
                    );
                }
                Err(message) => {
                    self.set_capture_error(format!("Couldn’t save screenshot: {message}"));
                }
            },
            CaptureOutcome::Clipboard { result } => match result {
                Ok(image) => {
                    let width = image.width;
                    let height = image.height;
                    let png = Image::from_bytes(ImageFormat::Png, image.png);
                    cx.write_to_clipboard(ClipboardItem::new_image(&png));
                    self.player_ctl.ui.set_capture_note_info(format!(
                        "Copied frame to clipboard ({width}×{height})"
                    ));
                    tracing::info!(width, height, "player frame copied to clipboard");
                }
                Err(message) => {
                    self.set_capture_error(format!("Couldn’t copy frame: {message}"));
                }
            },
            CaptureOutcome::RecordingStart { path, result } => match result {
                Ok(()) => {
                    if self.player_ctl.ui.recording.start_succeeded(Instant::now()) {
                        self.player_ctl.ui.clear_capture_note();
                        tracing::info!(path = %path.display(), "player recording started");
                    }
                }
                Err(message) => {
                    self.player_ctl.ui.recording.start_failed();
                    self.set_capture_error(format!("Couldn’t start recording: {message}"));
                }
            },
            CaptureOutcome::RecordingStop { result } => match result {
                Ok(recording) => {
                    if let Some(note) = self
                        .player_ctl
                        .ui
                        .recording
                        .apply_backend_outcome(&recording)
                    {
                        tracing::info!(
                            seq = recording.seq,
                            status = recording.status.as_str(),
                            path = %recording.path,
                            "player recording finished"
                        );
                        self.player_ctl.ui.capture_note = Some(note);
                    }
                }
                Err(message) => {
                    self.player_ctl.ui.recording.stop_failed();
                    self.set_capture_error(format!("Couldn’t save recording: {message}"));
                }
            },
        }
        self.sync_player_menu(cx);
        cx.notify();
    }
}

fn prepare_capture_folder(
    configured: Option<&str>,
    kind: CaptureFolderKind,
) -> Result<PathBuf, capture::CaptureError> {
    let environment = capture::CaptureFoldersEnvironment::from_process();
    let folder = capture::resolve_capture_folder(configured, kind, &environment)?;
    capture::ensure_capture_folder(&folder, kind)?;
    Ok(folder)
}

fn display_file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

#[cfg(all(test, feature = "vistora-tests"))]
mod tests {
    use gpui_kit::{AppContext as _, ClipboardEntry, Entity, ImageFormat, TestAppContext};

    use super::*;
    use crate::app_profiles::test_support::{ShellHarness, open_shell};
    use crate::player_backend::{BackendCapabilities, ClipboardImage, ScreenshotSaved};
    use crate::services::playback::capture::ScreenshotFormat;
    use crate::state::player_ui_state::{
        BackendRecordingOutcome, CaptureNote, PlayerCommand, RecordingPhase,
    };

    fn prepare_capture_shell(cx: &mut TestAppContext) -> (ShellHarness, tempfile::TempDir) {
        let harness = open_shell(cx);
        let folder = tempfile::tempdir().expect("capture tempdir");
        let folder_text = folder.path().display().to_string();
        cx.update(|cx| {
            harness.view.update(cx, |view, _| {
                view.player_ctl
                    .backend
                    .test_set_capabilities(BackendCapabilities::native());
                let capabilities = view.player_ctl.backend.capabilities();
                view.player_ctl.ui.capture_capabilities = capabilities.capture();
                view.player_ctl.ui.can_embed = true;
                view.player_ctl.ui.title = "My: Movie/Title".to_string();
                let capture = &mut view.settings_ctl.settings.player_preferences.capture;
                capture.screenshots_folder = Some(folder_text.clone());
                capture.recordings_folder = Some(folder_text.clone());
                capture.include_subtitles = true;
                capture.format = ScreenshotFormat::Jpeg;
                view.player_ctl.ui.preferences.capture = capture.clone();
            });
        });
        (harness, folder)
    }

    fn push_outcome(view: &Entity<VistoraView>, cx: &mut TestAppContext, outcome: CaptureOutcome) {
        cx.update(|cx| {
            view.update(cx, |view, _| {
                view.player_ctl.backend.test_push_capture_outcome(outcome);
            });
        });
    }

    fn dispatch(harness: &ShellHarness, cx: &mut TestAppContext, command: PlayerCommand) {
        cx.update_window(harness.handle.into(), |_, window, cx| {
            harness.view.update(cx, |view, cx| {
                view.handle_player_command(command, window, cx);
            });
        })
        .expect("capture command dispatch");
        cx.run_until_parked();
    }

    fn capture_actions(view: &Entity<VistoraView>, cx: &mut TestAppContext) -> Vec<CaptureAction> {
        cx.update(|cx| view.read(cx).player_ctl.backend.test_capture_actions())
    }

    fn capture_note(view: &Entity<VistoraView>, cx: &mut TestAppContext) -> Option<CaptureNote> {
        cx.update(|cx| view.read(cx).player_state().capture_note.clone())
    }

    fn recording_phase(view: &Entity<VistoraView>, cx: &mut TestAppContext) -> RecordingPhase {
        cx.update(|cx| view.read(cx).player_state().recording.phase())
    }

    const fn screenshot_outcome(
        path: PathBuf,
        result: Result<ScreenshotSaved, String>,
    ) -> CaptureOutcome {
        CaptureOutcome::Screenshot { path, result }
    }

    #[gpui_kit::test]
    fn capture_screenshot_routes_sanitized_path_notes_result_and_cleans_errors(
        cx: &mut TestAppContext,
    ) {
        let (harness, folder) = prepare_capture_shell(cx);
        let expected_path = folder.path().join("My Movie Title.jpg");
        push_outcome(
            &harness.view,
            cx,
            screenshot_outcome(
                expected_path.clone(),
                Ok(ScreenshotSaved {
                    width: 1920,
                    height: 1080,
                }),
            ),
        );
        dispatch(&harness, cx, PlayerCommand::TakeScreenshot);
        let notes = capture_note(&harness.view, cx).expect("screenshot status note");
        assert_eq!(
            notes.message(),
            "Saved screenshot My Movie Title.jpg (1920×1080)"
        );
        assert!(!notes.is_error());
        let actions = capture_actions(&harness.view, cx);
        assert_eq!(actions.len(), 1);
        match &actions[0] {
            CaptureAction::Screenshot(request) => {
                assert_eq!(request.path, expected_path);
                assert_eq!(request.format, ScreenshotFormat::Jpeg);
                assert!(request.include_subtitles);
            }
            other => panic!("expected screenshot action, got {other:?}"),
        }

        std::fs::write(&expected_path, b"existing").expect("preexisting screenshot");
        push_outcome(
            &harness.view,
            cx,
            screenshot_outcome(
                folder.path().join("My Movie Title (2).jpg"),
                Ok(ScreenshotSaved {
                    width: 640,
                    height: 360,
                }),
            ),
        );
        dispatch(&harness, cx, PlayerCommand::TakeScreenshot);
        let actions = capture_actions(&harness.view, cx);
        match &actions[1] {
            CaptureAction::Screenshot(request) => {
                assert_eq!(request.path, folder.path().join("My Movie Title (2).jpg"));
            }
            other => panic!("expected second screenshot action, got {other:?}"),
        }

        push_outcome(
            &harness.view,
            cx,
            screenshot_outcome(expected_path.clone(), Err("disk full".to_string())),
        );
        dispatch(&harness, cx, PlayerCommand::TakeScreenshot);
        let note = capture_note(&harness.view, cx).expect("screenshot error note");
        assert!(note.is_error());
        assert_eq!(note.message(), "Couldn’t save screenshot: disk full");

        cx.update(|cx| {
            harness.view.update(cx, |view, _| {
                view.settings_ctl
                    .settings
                    .player_preferences
                    .capture
                    .screenshots_folder = Some("relative/folder".to_string());
            });
        });
        let count_before = capture_actions(&harness.view, cx).len();
        dispatch(&harness, cx, PlayerCommand::TakeScreenshot);
        let note = capture_note(&harness.view, cx).expect("folder error note");
        assert!(note.is_error());
        assert!(
            note.message().starts_with("Couldn’t save screenshot:"),
            "{}",
            note.message()
        );
        assert_eq!(
            capture_actions(&harness.view, cx).len(),
            count_before,
            "invalid folder never reaches the backend"
        );
    }

    #[gpui_kit::test]
    fn capture_copy_frame_writes_png_image_to_gpui_clipboard(cx: &mut TestAppContext) {
        let (harness, _folder) = prepare_capture_shell(cx);
        let png = vec![
            0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, b'I', b'H', b'D', b'R',
        ];
        push_outcome(
            &harness.view,
            cx,
            CaptureOutcome::Clipboard {
                result: Ok(ClipboardImage {
                    png: png.clone(),
                    width: 640,
                    height: 360,
                }),
            },
        );
        dispatch(&harness, cx, PlayerCommand::CopyFrame);
        let item = cx.read_from_clipboard().expect("clipboard image written");
        let entries = item.entries();
        assert_eq!(entries.len(), 1);
        match &entries[0] {
            ClipboardEntry::Image(image) => {
                assert_eq!(image.format, ImageFormat::Png);
                assert_eq!(image.bytes, png);
            }
            other => panic!("expected clipboard image entry, got {other:?}"),
        }
        let note = capture_note(&harness.view, cx).expect("clipboard status note");
        assert_eq!(note.message(), "Copied frame to clipboard (640×360)");
        assert!(!note.is_error());
        let actions = capture_actions(&harness.view, cx);
        match &actions[0] {
            CaptureAction::ClipboardFrame(request) => {
                assert!(request.include_subtitles);
                assert!(
                    crate::services::playback::capture::is_managed_clipboard_temp(
                        &request.temp_path
                    ),
                    "clipboard capture uses a managed temp PNG path: {:?}",
                    request.temp_path
                );
            }
            other => panic!("expected clipboard action, got {other:?}"),
        }

        push_outcome(
            &harness.view,
            cx,
            CaptureOutcome::Clipboard {
                result: Err("no video".to_string()),
            },
        );
        dispatch(&harness, cx, PlayerCommand::CopyFrame);
        let note = capture_note(&harness.view, cx).expect("clipboard error note");
        assert!(note.is_error());
        assert_eq!(note.message(), "Couldn’t copy frame: no video");
    }

    #[gpui_kit::test]
    #[expect(
        clippy::too_many_lines,
        reason = "recording lifecycle test covers start, saved, failed, cancelled, and folder errors together"
    )]
    fn capture_recording_toggle_states_notes_and_failures(cx: &mut TestAppContext) {
        let (harness, folder) = prepare_capture_shell(cx);
        let expected = folder.path().join("My Movie Title.mkv");
        push_outcome(
            &harness.view,
            cx,
            CaptureOutcome::RecordingStart {
                path: expected.clone(),
                result: Ok(()),
            },
        );
        dispatch(&harness, cx, PlayerCommand::ToggleRecording);
        cx.update(|cx| {
            let state = harness.view.read(cx).player_state();
            assert!(state.recording.is_recording());
            assert_eq!(state.recording.path(), Some(expected.as_path()));
            assert_eq!(state.recording.toggle_label(), "Stop recording");
            assert!(state.capture_note.is_none());
        });
        let actions = capture_actions(&harness.view, cx);
        match &actions[0] {
            CaptureAction::StartRecording(request) => {
                assert_eq!(request.path, expected);
            }
            other => panic!("expected start recording action, got {other:?}"),
        }
        cx.update(|cx| {
            harness.view.update(cx, |view, _| {
                view.player_ctl
                    .ui
                    .recording
                    .tick(std::time::Instant::now() + std::time::Duration::from_secs(5));
                assert_eq!(
                    view.player_ctl.ui.recording.indicator_label().as_deref(),
                    Some("REC 0:05")
                );
            });
        });

        push_outcome(
            &harness.view,
            cx,
            CaptureOutcome::RecordingStop {
                result: Ok(BackendRecordingOutcome::saved(1, &expected)),
            },
        );
        dispatch(&harness, cx, PlayerCommand::ToggleRecording);
        cx.update(|cx| {
            let state = harness.view.read(cx).player_state();
            assert!(!state.recording.is_active());
            assert!(state.recording.path().is_none());
        });
        let note = capture_note(&harness.view, cx).expect("recording saved note");
        assert_eq!(note.message(), "Recording saved to My Movie Title.mkv");
        assert!(!note.is_error());
        assert!(matches!(
            capture_actions(&harness.view, cx).last(),
            Some(CaptureAction::StopRecording)
        ));

        push_outcome(
            &harness.view,
            cx,
            CaptureOutcome::RecordingStart {
                path: expected.clone(),
                result: Ok(()),
            },
        );
        dispatch(&harness, cx, PlayerCommand::ToggleRecording);
        assert_eq!(
            recording_phase(&harness.view, cx),
            RecordingPhase::Recording
        );
        push_outcome(
            &harness.view,
            cx,
            CaptureOutcome::RecordingStop {
                result: Ok(BackendRecordingOutcome::failed(
                    2,
                    &expected,
                    "recording contained no playable media",
                )),
            },
        );
        dispatch(&harness, cx, PlayerCommand::ToggleRecording);
        assert_eq!(recording_phase(&harness.view, cx), RecordingPhase::Idle);
        let note = capture_note(&harness.view, cx).expect("failed stop recording note");
        assert!(note.is_error());
        assert_eq!(
            note.message(),
            "Couldn’t save recording: recording contained no playable media"
        );

        push_outcome(
            &harness.view,
            cx,
            CaptureOutcome::RecordingStart {
                path: expected.clone(),
                result: Ok(()),
            },
        );
        dispatch(&harness, cx, PlayerCommand::ToggleRecording);
        push_outcome(
            &harness.view,
            cx,
            CaptureOutcome::RecordingStop {
                result: Ok(BackendRecordingOutcome::cancelled(3, &expected)),
            },
        );
        dispatch(&harness, cx, PlayerCommand::ToggleRecording);
        assert_eq!(recording_phase(&harness.view, cx), RecordingPhase::Idle);
        let note = capture_note(&harness.view, cx).expect("cancelled recording note");
        assert!(!note.is_error());
        assert_eq!(note.message(), "Recording cancelled");

        push_outcome(
            &harness.view,
            cx,
            CaptureOutcome::RecordingStart {
                path: expected.clone(),
                result: Err("recording contained no playable media".to_string()),
            },
        );
        dispatch(&harness, cx, PlayerCommand::ToggleRecording);
        let note = capture_note(&harness.view, cx).expect("recording error note");
        assert!(note.is_error());
        assert_eq!(
            note.message(),
            "Couldn’t start recording: recording contained no playable media"
        );
        cx.update(|cx| {
            assert!(!harness.view.read(cx).player_state().recording.is_active());
        });

        cx.update(|cx| {
            harness.view.update(cx, |view, _| {
                view.settings_ctl
                    .settings
                    .player_preferences
                    .capture
                    .recordings_folder = Some("relative/folder".to_string());
            });
        });
        let count_before = capture_actions(&harness.view, cx).len();
        dispatch(&harness, cx, PlayerCommand::ToggleRecording);
        let note = capture_note(&harness.view, cx).expect("recording folder error note");
        assert!(note.is_error());
        assert!(
            note.message().starts_with("Couldn’t start recording:"),
            "{}",
            note.message()
        );
        assert_eq!(capture_actions(&harness.view, cx).len(), count_before);
    }

    #[gpui_kit::test]
    fn capture_commands_gate_on_ui_availability_but_keep_active_recording_stop(
        cx: &mut TestAppContext,
    ) {
        let (harness, folder) = prepare_capture_shell(cx);
        cx.update(|cx| {
            harness.view.update(cx, |view, _| {
                view.player_ctl.ui.preferences.capture.show_buttons = false;
            });
        });
        let count_before = capture_actions(&harness.view, cx).len();
        dispatch(&harness, cx, PlayerCommand::TakeScreenshot);
        dispatch(&harness, cx, PlayerCommand::CopyFrame);
        dispatch(&harness, cx, PlayerCommand::ToggleRecording);
        assert_eq!(
            capture_actions(&harness.view, cx).len(),
            count_before,
            "hidden capture controls gate commands"
        );
        assert_eq!(recording_phase(&harness.view, cx), RecordingPhase::Idle);

        cx.update(|cx| {
            harness.view.update(cx, |view, _| {
                view.player_ctl
                    .ui
                    .recording
                    .begin_start(folder.path().join("x.mkv"));
                assert!(view.player_ctl.ui.recording.start_succeeded(Instant::now()));
            });
        });
        let expected = folder.path().join("x.mkv");
        push_outcome(
            &harness.view,
            cx,
            CaptureOutcome::RecordingStop {
                result: Ok(BackendRecordingOutcome::saved(9, &expected)),
            },
        );
        dispatch(&harness, cx, PlayerCommand::ToggleRecording);
        assert_eq!(recording_phase(&harness.view, cx), RecordingPhase::Idle);
        assert!(matches!(
            capture_actions(&harness.view, cx).last(),
            Some(CaptureAction::StopRecording)
        ));
        let note = capture_note(&harness.view, cx).expect("recording saved note");
        assert_eq!(note.message(), "Recording saved to x.mkv");

        cx.update(|cx| {
            harness.view.update(cx, |view, _| {
                view.player_ctl.ui.preferences.capture.show_buttons = true;
                view.player_ctl.ui.capture_capabilities =
                    crate::state::player_ui_state::CaptureCapabilities::default();
            });
        });
        let count_before = capture_actions(&harness.view, cx).len();
        dispatch(&harness, cx, PlayerCommand::TakeScreenshot);
        dispatch(&harness, cx, PlayerCommand::ToggleRecording);
        assert_eq!(
            capture_actions(&harness.view, cx).len(),
            count_before,
            "missing capture capabilities gate commands"
        );
    }

    #[gpui_kit::test]
    fn capture_dispatch_failure_reports_typed_errors_for_every_action(cx: &mut TestAppContext) {
        let (harness, folder) = prepare_capture_shell(cx);
        dispatch(&harness, cx, PlayerCommand::TakeScreenshot);
        let note = capture_note(&harness.view, cx).expect("screenshot dispatch error note");
        assert!(note.is_error());
        assert_eq!(
            note.message(),
            "Couldn’t save screenshot: capture is unavailable"
        );

        dispatch(&harness, cx, PlayerCommand::CopyFrame);
        let note = capture_note(&harness.view, cx).expect("clipboard dispatch error note");
        assert!(note.is_error());
        assert_eq!(
            note.message(),
            "Couldn’t copy frame: capture is unavailable"
        );

        dispatch(&harness, cx, PlayerCommand::ToggleRecording);
        let note = capture_note(&harness.view, cx).expect("start dispatch error note");
        assert!(note.is_error());
        assert_eq!(
            note.message(),
            "Couldn’t start recording: capture is unavailable"
        );
        assert_eq!(recording_phase(&harness.view, cx), RecordingPhase::Idle);

        cx.update(|cx| {
            harness.view.update(cx, |view, _| {
                view.player_ctl
                    .ui
                    .recording
                    .begin_start(folder.path().join("f.mkv"));
                assert!(view.player_ctl.ui.recording.start_succeeded(Instant::now()));
            });
        });
        dispatch(&harness, cx, PlayerCommand::ToggleRecording);
        assert_eq!(recording_phase(&harness.view, cx), RecordingPhase::Idle);
        let note = capture_note(&harness.view, cx).expect("stop dispatch error note");
        assert!(note.is_error());
        assert_eq!(
            note.message(),
            "Couldn’t save recording: capture is unavailable"
        );
    }

    #[gpui_kit::test]
    fn capture_busy_recording_phases_do_not_dispatch_toggles(cx: &mut TestAppContext) {
        let (harness, folder) = prepare_capture_shell(cx);
        let path = folder.path().join("busy.mkv");
        cx.update(|cx| {
            harness.view.update(cx, |view, _| {
                view.player_ctl.ui.recording.begin_start(path.clone());
            });
        });
        let actions_before = capture_actions(&harness.view, cx).len();
        dispatch(&harness, cx, PlayerCommand::ToggleRecording);
        assert_eq!(recording_phase(&harness.view, cx), RecordingPhase::Starting);
        assert_eq!(capture_actions(&harness.view, cx).len(), actions_before);

        cx.update(|cx| {
            harness.view.update(cx, |view, _| {
                view.player_ctl.ui.recording.start_failed();
                view.player_ctl.ui.recording.begin_start(path);
                assert!(view.player_ctl.ui.recording.start_succeeded(Instant::now()));
                view.player_ctl.ui.recording.begin_stop();
            });
        });
        dispatch(&harness, cx, PlayerCommand::ToggleRecording);
        assert_eq!(recording_phase(&harness.view, cx), RecordingPhase::Stopping);
        assert_eq!(capture_actions(&harness.view, cx).len(), actions_before);
    }
}
