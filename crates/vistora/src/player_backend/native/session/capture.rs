use std::sync::Arc;
use std::thread;

use super::super::recording::{CaptureReply, RecordingCause, RecordingJob};
use super::{
    NativeSession, capture_frame_command, finalize_clipboard_file, finalize_screenshot_file,
    log_command_error, start_stream_recording, stop_stream_recording,
};
use crate::player_backend::{
    CaptureAction, CaptureOutcome, ClipboardRequest, RecordingRequest, ScreenshotRequest,
    ScreenshotSaved,
};
use crate::services::playback::capture as capture_service;
use crate::services::playback::capture::CaptureError;

impl NativeSession {
    pub(super) fn handle_capture(&mut self, action: CaptureAction, reply: CaptureReply) {
        match action {
            CaptureAction::Screenshot(request) => self.start_screenshot_capture(request, reply),
            CaptureAction::ClipboardFrame(request) => self.start_clipboard_capture(request, reply),
            CaptureAction::StartRecording(request) => self.start_recording_request(request, reply),
            CaptureAction::StopRecording => self.stop_recording_request(reply),
        }
    }

    fn ensure_video_frame(&self) -> Result<(u32, u32), CaptureError> {
        if !self.file_loaded {
            return Err(CaptureError::NoVideoFrame);
        }
        self.observed_video_size().ok_or(CaptureError::NoVideoFrame)
    }

    fn start_screenshot_capture(&mut self, request: ScreenshotRequest, reply: CaptureReply) {
        let path = request.path.clone();
        if let Err(error) = self.ensure_video_frame() {
            send_capture_outcome(
                reply,
                CaptureOutcome::Screenshot {
                    path,
                    result: Err(error.to_string()),
                },
            );
            return;
        }
        let source_size = self.observed_video_size();
        if let Err(error) = capture_frame_command(&self.mpv, &path, request.include_subtitles) {
            tracing::warn!(
                %error,
                path = %path.display(),
                "native screenshot command failed"
            );
            send_capture_outcome(
                reply,
                CaptureOutcome::Screenshot {
                    path,
                    result: Err(error.to_string()),
                },
            );
            return;
        }
        let cancel = Arc::clone(&self.capture_cancel);
        let format = request.format;
        let thread_path = path.clone();
        let thread_reply = reply.clone();
        let spawn = thread::Builder::new()
            .name("vistora-capture-screenshot".to_string())
            .spawn(move || {
                let result = finalize_screenshot_file(&thread_path, format, &cancel);
                let result = match result {
                    Ok((width, height)) => {
                        if let Some(expected) = source_size {
                            if (width, height) == expected {
                                tracing::info!(
                                    width,
                                    height,
                                    "native screenshot saved at source resolution"
                                );
                            } else {
                                tracing::warn!(
                                    expected_width = expected.0,
                                    expected_height = expected.1,
                                    actual_width = width,
                                    actual_height = height,
                                    "screenshot dimensions differ from observed source resolution"
                                );
                            }
                        }
                        Ok(ScreenshotSaved { width, height })
                    }
                    Err(error) => {
                        tracing::warn!(
                            %error,
                            path = %thread_path.display(),
                            "native screenshot failed"
                        );
                        Err(error.to_string())
                    }
                };
                send_capture_outcome(
                    thread_reply,
                    CaptureOutcome::Screenshot {
                        path: thread_path,
                        result,
                    },
                );
            });
        if let Err(error) = spawn {
            tracing::warn!(%error, "screenshot finalizer thread could not start");
            capture_service::cleanup_capture_file(&path);
            send_capture_outcome(
                reply,
                CaptureOutcome::Screenshot {
                    path,
                    result: Err(format!("screenshot finalizer unavailable: {error}")),
                },
            );
        }
    }

    fn start_clipboard_capture(&mut self, request: ClipboardRequest, reply: CaptureReply) {
        let path = request.temp_path;
        if let Err(error) = self.ensure_video_frame() {
            capture_service::cleanup_clipboard_temp(&path);
            send_capture_outcome(
                reply,
                CaptureOutcome::Clipboard {
                    result: Err(error.to_string()),
                },
            );
            return;
        }
        if let Err(error) = capture_frame_command(&self.mpv, &path, request.include_subtitles) {
            capture_service::cleanup_clipboard_temp(&path);
            tracing::warn!(%error, "native clipboard screenshot command failed");
            send_capture_outcome(
                reply,
                CaptureOutcome::Clipboard {
                    result: Err(error.to_string()),
                },
            );
            return;
        }
        let cancel = Arc::clone(&self.capture_cancel);
        let thread_path = path.clone();
        let thread_reply = reply.clone();
        let spawn = thread::Builder::new()
            .name("vistora-capture-clipboard".to_string())
            .spawn(move || {
                let result = finalize_clipboard_file(&thread_path, &cancel);
                let result = match result {
                    Ok(image) => {
                        tracing::info!(
                            width = image.width,
                            height = image.height,
                            "native clipboard frame captured"
                        );
                        Ok(image)
                    }
                    Err(error) => {
                        tracing::warn!(%error, "native clipboard frame failed");
                        Err(error.to_string())
                    }
                };
                send_capture_outcome(thread_reply, CaptureOutcome::Clipboard { result });
            });
        if let Err(error) = spawn {
            tracing::warn!(%error, "clipboard finalizer thread could not start");
            capture_service::cleanup_clipboard_temp(&path);
            send_capture_outcome(
                reply,
                CaptureOutcome::Clipboard {
                    result: Err(format!("clipboard finalizer unavailable: {error}")),
                },
            );
        }
    }

    fn start_recording_request(&mut self, request: RecordingRequest, reply: CaptureReply) {
        let path = request.path;
        let result = if self.recording.is_active() {
            Err(CaptureError::AlreadyRecording)
        } else if !self.file_loaded {
            Err(CaptureError::NoMediaLoaded)
        } else {
            match start_stream_recording(&self.mpv, &path) {
                Ok(()) => {
                    self.recording.mark_active(path.clone());
                    tracing::info!(path = %path.display(), "native stream recording started");
                    Ok(())
                }
                Err(error) => {
                    capture_service::cleanup_recording_file(&path);
                    Err(error)
                }
            }
        };
        let result = match result {
            Ok(()) => Ok(()),
            Err(error) => {
                tracing::warn!(
                    %error,
                    path = %path.display(),
                    "native stream recording start failed"
                );
                Err(error.to_string())
            }
        };
        send_capture_outcome(reply, CaptureOutcome::RecordingStart { path, result });
    }

    fn stop_recording_request(&mut self, reply: CaptureReply) {
        let Some(job) = self.recording.detach_active() else {
            send_capture_outcome(
                reply,
                CaptureOutcome::RecordingStop {
                    result: Err(CaptureError::NotRecording.to_string()),
                },
            );
            return;
        };
        let stop_error = self.clear_stream_record(&job);
        self.finalize_eof_recorder();
        self.recording
            .spawn_open_finalize(job, stop_error, RecordingCause::UserStop, Some(reply));
    }

    pub(super) fn stop_active_recording(
        &mut self,
        cause: RecordingCause,
        reply: Option<CaptureReply>,
    ) {
        let Some(job) = self.recording.detach_active() else {
            if let Some(reply) = reply {
                send_capture_outcome(
                    reply,
                    CaptureOutcome::RecordingStop {
                        result: Err(CaptureError::NotRecording.to_string()),
                    },
                );
            }
            return;
        };
        let stop_error = self.clear_stream_record(&job);
        self.finalize_eof_recorder();
        self.recording
            .spawn_open_finalize(job, stop_error, cause, reply);
    }

    pub(super) fn fail_active_recording(&mut self, note: String) {
        let Some(job) = self.recording.detach_active() else {
            return;
        };
        let stop_error = self.clear_stream_record(&job);
        let note = match stop_error {
            Some(error) => format!("{note}; {error}"),
            None => note,
        };
        tracing::warn!(
            path = %job.path.display(),
            %note,
            "native recording failed"
        );
        self.recording.spawn_failed_cleanup(job, note);
    }

    fn finalize_eof_recorder(&self) {
        if self.properties.eof_reached != Some(true) {
            return;
        }
        let target = self
            .properties
            .time_pos
            .filter(|value| value.is_finite())
            .map_or_else(|| "0".to_string(), |value| format!("{value}"));
        log_command_error(
            "finalize recording at eof",
            self.mpv.command(&["seek", &target, "absolute+exact"]),
        );
    }

    pub(super) fn prepare_recording_shutdown(&mut self) -> Option<(RecordingJob, Option<String>)> {
        let job = self.recording.detach_active()?;
        let stop_error = self.clear_stream_record(&job);
        Some((job, stop_error))
    }

    fn clear_stream_record(&self, job: &RecordingJob) -> Option<String> {
        match stop_stream_recording(&self.mpv) {
            Ok(()) => None,
            Err(error) => {
                tracing::warn!(
                    %error,
                    path = %job.path.display(),
                    "native stream recording stop failed"
                );
                Some(error.to_string())
            }
        }
    }
}

fn send_capture_outcome(reply: CaptureReply, outcome: CaptureOutcome) {
    if reply.try_send(outcome).is_err() {
        tracing::debug!("capture reply receiver was dropped");
    }
}
