use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};

use super::super::ffi::{Event, NodeValue};
use super::super::observed::{ObservedProperties, node_string, observe_properties};
use super::super::recording::{RecordingCause, RecordingCoordinator};
use super::super::render::RenderThread;
use super::super::rotation::RotationMechanism;
use super::{
    MPV_END_FILE_REASON_EOF, MPV_END_FILE_REASON_ERROR, NativeCommand, NativeFailure,
    NativeSession, NativeSource, POLL_INTERVAL, RENDER_READY_TIMEOUT, SECONDARY_SUB_SCALE_PROPERTY,
    SUBTITLE_REMOVE_ARGS, ScalerBaseline, SessionConfig, create_mpv, log_command_error,
    loop_file_value, mpv_log_level_is_warn, recording_failure_log, render_failure, send_reply,
    speed_to_mpv, subtitle_add_args, subtitle_delay_value, subtitle_scale_for_percent,
    subtitle_source_path, supports_secondary_sub_scale,
};
use crate::player_backend::PlayerPrefsApply;
use crate::services::stream_format_service::mpv_source_path;
use crate::state::player_ui_state::{
    AudioEffects, PlaybackExtras, RepeatMode, VideoAdjustments, audio_channel_layout_mpv_value,
    audio_passthrough_mpv_value, replay_gain_mpv_value,
};

impl NativeSession {
    pub(super) fn start(
        config: SessionConfig,
        capture_cancel: Arc<AtomicBool>,
    ) -> Result<Self, NativeFailure> {
        let SessionConfig {
            initial,
            render: backend,
            fatal,
            controls_inset_px,
        } = config;
        let decode_mode = backend.decode_mode();
        let rotation_mechanism = backend.rotation_mechanism();
        let source_control = backend.source_control();
        let mpv = create_mpv(decode_mode)?;
        if rotation_mechanism == RotationMechanism::VideoRotateProperty {
            mpv.set_property_string("video-rotate", "0")
                .map_err(NativeFailure::decoder_init)?;
        }
        let scaler_baseline = ScalerBaseline {
            scale: mpv.get_property_string("scale"),
            dscale: mpv.get_property_string("dscale"),
            cscale: mpv.get_property_string("cscale"),
        };
        observe_properties(&mpv);
        let render =
            RenderThread::spawn(mpv.handle_addr(), backend).map_err(NativeFailure::decoder_init)?;
        tracing::info!(
            hwdec = decode_mode.hwdec(),
            rotation_mechanism = ?rotation_mechanism,
            "native libmpv decode mode"
        );
        let mut session = Self {
            render: Some(render),
            mpv,
            fatal,
            source_control,
            properties: ObservedProperties::default(),
            source_token: 0,
            file_loaded: false,
            load_error: None,
            subtitle_path: None,
            subtitle_applied: false,
            subtitle_style: None,
            controls_inset_px,
            volume_ceiling_percent: 100,
            volume_fraction: 1.0,
            speed: 1.0,
            repeat_file: RepeatMode::Off,
            ended: false,
            hwdec_current: None,
            rotation_mechanism,
            base_decode_mode: decode_mode,
            active_decode_mode: decode_mode,
            video_adjustments: VideoAdjustments::default(),
            applied_video_plan: None,
            audio_effects: AudioEffects::default(),
            applied_audio_plan: None,
            high_quality_scaler_active: false,
            scaler_baseline,
            recording: RecordingCoordinator::new(),
            capture_cancel,
        };
        if let Err(error) = session.wait_render_ready() {
            if let Err(cleanup) = session.shutdown_render() {
                tracing::warn!("native renderer shutdown failed: {cleanup}");
            }
            return Err(NativeFailure::decoder_init(error));
        }
        session.load_source(initial);
        Ok(session)
    }

    fn wait_render_ready(&mut self) -> Result<(), String> {
        let Some(render) = self.render.as_mut() else {
            return Err("native renderer was not started".to_string());
        };
        render.wait_ready(RENDER_READY_TIMEOUT)
    }

    pub(super) fn shutdown_render(&mut self) -> Result<(), String> {
        self.render
            .take()
            .map_or(Ok(()), |mut render| render.stop_and_join())
    }

    pub(super) fn run_loop(
        &mut self,
        cmd_rx: &Receiver<NativeCommand>,
        stop: &AtomicBool,
    ) -> Result<(), NativeFailure> {
        loop {
            if stop.load(Ordering::Acquire) || self.fatal.is_set() {
                return Ok(());
            }
            if let Some(finished) = self.render.as_mut().and_then(RenderThread::poll_finished) {
                return Err(render_failure(finished));
            }
            self.poll_events();
            if self.fatal.is_set() {
                return Ok(());
            }
            let mut received = false;
            loop {
                match cmd_rx.try_recv() {
                    Ok(command) => {
                        received = true;
                        self.handle_command(command);
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return Ok(()),
                }
                if stop.load(Ordering::Acquire) || self.fatal.is_set() {
                    return Ok(());
                }
            }
            if received {
                continue;
            }
            match cmd_rx.recv_timeout(POLL_INTERVAL) {
                Ok(command) => self.handle_command(command),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
        }
    }

    fn poll_events(&mut self) {
        while let Some(event) = self.mpv.next_event(0.0) {
            match event {
                Event::FileLoaded => self.on_file_loaded(),
                Event::EndFile { reason, error } => self.on_end_file(reason, error),
                Event::PropertyChange { name, value } => {
                    self.handle_property_change(&name, value);
                }
                Event::Log {
                    level,
                    prefix,
                    text,
                } => {
                    if mpv_log_level_is_warn(&level) {
                        tracing::warn!("mpv [{level}] {prefix}: {}", text.trim_end());
                    } else {
                        tracing::debug!("mpv [{level}] {prefix}: {}", text.trim_end());
                    }
                    if self.recording.is_active()
                        && let Some(note) = recording_failure_log(&prefix, &text)
                    {
                        self.fail_active_recording(note);
                    }
                }
                Event::Other { id, error } => {
                    if error != 0 {
                        tracing::debug!("mpv event id={id} error={error}");
                    }
                }
                Event::PlaybackRestart | Event::Shutdown => {}
            }
        }
    }

    fn on_file_loaded(&mut self) {
        self.file_loaded = true;
        self.load_error = None;
        self.ended = false;
        self.apply_playback_properties();
        self.apply_subtitle_style_properties();
        self.apply_subtitle_margin();
        self.apply_pending_subtitle();
        self.applied_video_plan = None;
        self.apply_video_plan();
        self.apply_audio_effects_plan();
    }

    fn apply_playback_properties(&self) {
        log_command_error(
            "set repeat file",
            self.mpv
                .set_property_string("loop-file", loop_file_value(self.repeat_file)),
        );
        log_command_error(
            "set speed",
            self.mpv.set_property_f64("speed", speed_to_mpv(self.speed)),
        );
    }

    fn handle_property_change(&mut self, name: &str, value: NodeValue) {
        if name == "hwdec-current" {
            let current = node_string(&value);
            if current.is_some()
                && current != self.hwdec_current
                && let Some(value) = &current
            {
                if value.eq_ignore_ascii_case("no") {
                    tracing::info!(
                        "native video hardware decode unavailable; using software decode"
                    );
                } else {
                    tracing::info!("native video hardware decode: {value}");
                }
            }
            self.hwdec_current = current;
        }
        if matches!(name, "track-list" | "chapter-list") {
            tracing::info!(property = name, "native observed property updated");
        }
        let video_plan_related = matches!(
            name,
            "track-list" | "video-params" | "vid" | "width" | "height"
        );
        self.properties.apply(name, value);
        if name == "eof-reached"
            && self.properties.eof_reached == Some(true)
            && self.recording.is_active()
        {
            self.stop_active_recording(RecordingCause::StreamEnd, None);
        }
        if video_plan_related && self.file_loaded {
            self.apply_video_plan();
        }
    }

    fn apply_pending_subtitle(&mut self) {
        if self.subtitle_applied {
            return;
        }
        let Some(path) = self.subtitle_path.clone() else {
            self.subtitle_applied = true;
            return;
        };
        match self.mpv.command(&subtitle_add_args(&path)) {
            Ok(()) => self.subtitle_applied = true,
            Err(error) => tracing::warn!("native subtitle load failed: {error}"),
        }
    }

    fn handle_set_subtitle_source(&mut self, url: Option<String>, enabled: bool) {
        log_command_error(
            "set subtitles",
            self.mpv.set_property_flag("sub-visibility", enabled),
        );
        if let Some(url) = url {
            let Some(path) = subtitle_source_path(&url) else {
                tracing::warn!("native subtitle source is empty");
                return;
            };
            self.subtitle_path = Some(path);
            self.subtitle_applied = false;
            if self.file_loaded {
                self.apply_pending_subtitle();
            }
        } else {
            self.subtitle_path = None;
            self.subtitle_applied = true;
            if self.file_loaded {
                log_command_error("remove subtitle", self.mpv.command(&SUBTITLE_REMOVE_ARGS));
            }
        }
    }

    fn on_end_file(&mut self, reason: i32, error: i32) {
        self.stop_active_recording(RecordingCause::StreamEnd, None);
        if error != 0 {
            self.load_error = Some(NativeFailure::from_mpv_error(error));
            self.file_loaded = false;
            return;
        }
        if reason == MPV_END_FILE_REASON_ERROR {
            self.load_error = Some(NativeFailure::media_load("media playback failed"));
            self.file_loaded = false;
            return;
        }
        if reason == MPV_END_FILE_REASON_EOF {
            self.ended = true;
        }
    }

    fn load_source(&mut self, source: NativeSource) {
        self.stop_active_recording(RecordingCause::SourceChange, None);
        self.source_token = source.source_token;
        self.file_loaded = false;
        self.load_error = None;
        self.ended = false;
        self.subtitle_applied = false;
        self.subtitle_path = source
            .subtitle_url
            .as_deref()
            .and_then(subtitle_source_path);
        self.properties.clear_media_metadata();
        self.properties.secondary_sid = None;
        self.applied_video_plan = None;
        self.apply_video_plan();
        self.applied_audio_plan = None;
        self.apply_audio_effects_plan();
        log_command_error(
            "clear secondary subtitle",
            self.mpv.set_property_string("secondary-sid", "no"),
        );
        log_command_error(
            "reset loop-file for new source",
            self.mpv.set_property_string("loop-file", "no"),
        );
        log_command_error(
            "reset speed for new source",
            self.mpv.set_property_f64("speed", 1.0),
        );
        let path = mpv_source_path(&source.url);
        if path.trim().is_empty() {
            self.load_error = Some(NativeFailure::media_load("empty media source"));
            self.source_control.invalidate();
            return;
        }
        let load_result = self.mpv.command(&["loadfile", &path, "replace"]);
        self.source_control.invalidate();
        if let Err(error) = load_result {
            self.load_error = Some(NativeFailure::media_load(error));
            return;
        }
        if let Err(error) = self.mpv.set_property_flag("pause", !source.autoplay) {
            tracing::warn!("native autoplay pause update failed: {error}");
        }
    }

    fn handle_command(&mut self, command: NativeCommand) {
        match command {
            NativeCommand::SetPause(paused) => {
                log_command_error("pause", self.mpv.set_property_flag("pause", paused));
            }
            NativeCommand::Seek { secs, mode } => self.handle_seek(secs, mode),
            NativeCommand::SetVolume(volume) => self.handle_set_volume(volume),
            NativeCommand::ToggleMute => self.handle_toggle_mute(),
            NativeCommand::SetAudioDevice(selection) => {
                self.handle_set_audio_device(selection);
            }
            NativeCommand::SetVolumeCeiling(percent) => self.handle_set_volume_ceiling(percent),
            NativeCommand::SetReplayGain(mode) => {
                log_command_error(
                    "set replaygain",
                    self.mpv
                        .set_property_string("replaygain", replay_gain_mpv_value(mode)),
                );
            }
            NativeCommand::SetAudioChannels(layout) => {
                log_command_error(
                    "set audio channels",
                    self.mpv.set_property_string(
                        "audio-channels",
                        audio_channel_layout_mpv_value(layout),
                    ),
                );
            }
            NativeCommand::SetAudioPassthrough(mode) => {
                log_command_error(
                    "set audio passthrough",
                    self.mpv
                        .set_property_string("audio-spdif", audio_passthrough_mpv_value(mode)),
                );
            }
            NativeCommand::SetAudioDelay(secs) => self.handle_set_audio_delay(secs),
            NativeCommand::LoadExternalAudio(path) => self.handle_load_external_audio(&path),
            NativeCommand::SetAudioEffects(effects) => self.apply_audio_effects(&effects),
            NativeCommand::SetSubtitles(enabled) => {
                log_command_error(
                    "set subtitles",
                    self.mpv.set_property_flag("sub-visibility", enabled),
                );
            }
            NativeCommand::SetSubtitleSource { url, enabled } => {
                self.handle_set_subtitle_source(url, enabled);
            }
            NativeCommand::SetSubtitleOffset(secs) => self.handle_subtitle_offset(secs),
            NativeCommand::SetSubtitleSize(percent) => {
                let percent = percent.clamp(50, 300);
                let scale = subtitle_scale_for_percent(percent);
                if let Some(style) = self.subtitle_style.as_mut() {
                    style.size_percent = percent;
                }
                log_command_error(
                    "set subtitle size",
                    self.mpv.set_property_f64("sub-scale", scale),
                );
                if supports_secondary_sub_scale(&self.mpv) {
                    log_command_error(
                        "set secondary subtitle size",
                        self.mpv
                            .set_property_f64(SECONDARY_SUB_SCALE_PROPERTY, scale),
                    );
                }
            }
            NativeCommand::SetSubtitleStyle(style) => self.apply_subtitle_style(&style),
            NativeCommand::SetVideoAdjustments(adjustments) => {
                self.apply_video_adjustments(&adjustments);
            }
            NativeCommand::SetSpeed(speed) => self.handle_set_speed(speed),
            NativeCommand::SetRepeatFile(enabled) => {
                self.handle_set_repeat_file(if enabled {
                    RepeatMode::File
                } else {
                    RepeatMode::Off
                });
            }
            NativeCommand::FrameStep(direction) => self.handle_frame_step(direction),
            NativeCommand::SelectTrack(selection) => self.handle_select_track(selection),
            NativeCommand::ApplyLoop(action) => self.handle_loop(action),
            NativeCommand::ApplyPrefs(prefs) => self.apply_prefs(&prefs),
            NativeCommand::SetControlsInset(inset_px) => {
                self.controls_inset_px = inset_px;
                if self.file_loaded {
                    self.apply_subtitle_margin();
                }
            }
            NativeCommand::LoadSource(source) => self.load_source(source),
            NativeCommand::RequestState { reply } => {
                let payload = self.observe_state().payload_json();
                send_reply(reply, payload);
            }
            NativeCommand::Capture { action, reply } => self.handle_capture(action, reply),
        }
    }

    fn apply_prefs(&mut self, prefs: &PlayerPrefsApply) {
        self.apply_audio_preferences(
            &prefs.preferences.audio,
            prefs.volume,
            prefs.audio_delay_secs,
        );
        self.apply_playback_preferences(&prefs.preferences.playback, prefs.speed);
        if let Some(delay) = subtitle_delay_value(prefs.subtitle_offset_secs) {
            log_command_error(
                "prefs subtitle offset",
                self.mpv.set_property_f64("sub-delay", delay),
            );
        }
        log_command_error(
            "prefs mute",
            self.mpv.set_property_flag("mute", prefs.muted),
        );
        let mut style = prefs.preferences.subtitle_style.clone();
        style.size_percent = prefs.subtitle_size_percent;
        self.apply_subtitle_style(&style);
        self.apply_video_adjustments(&prefs.preferences.video);
        self.apply_audio_effects(&prefs.preferences.audio_effects);
    }

    fn apply_playback_preferences(&mut self, playback: &PlaybackExtras, speed: f32) {
        let playback = playback.sanitized();
        self.handle_set_speed(speed);
        self.handle_set_repeat_file(playback.repeat);
    }
}
