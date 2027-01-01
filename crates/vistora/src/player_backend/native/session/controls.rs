use super::super::observed::parse_tracks;
use super::{
    NativeSession, TrackPropertyChange, external_audio_add_args, frame_step_command,
    log_command_error, loop_file_value, loop_properties, seek_command_args, speed_to_mpv,
    subtitle_delay_value, subtitle_margin_for_inset, subtitle_style_properties_for_mpv,
    track_selection_change, volume_to_mpv_with_ceiling,
};
use crate::player_backend::{PlayerLoopAction, TrackSelection};
use crate::services::player_audio::validate_external_audio_path;
use crate::state::player_ui_state::{
    AudioOutputDeviceSelection, AudioPreferences, FrameStepDirection, PlayerTrack, RepeatMode,
    SeekMode, SubtitleStyle, TrackKind, audio_channel_layout_mpv_value, audio_device_mpv_value,
    audio_passthrough_mpv_value, clamp_speed, clamp_volume, replay_gain_mpv_value,
    sanitize_audio_delay, sanitize_volume_ceiling,
};

impl NativeSession {
    pub(super) fn apply_subtitle_margin(&self) {
        log_command_error(
            "set subtitle margin",
            self.mpv.set_property_i64(
                "sub-margin-y",
                subtitle_margin_for_inset(self.controls_inset_px),
            ),
        );
    }

    pub(super) fn apply_subtitle_style_properties(&self) {
        let Some(style) = &self.subtitle_style else {
            return;
        };
        for (property, value) in subtitle_style_properties_for_mpv(&self.mpv, style) {
            if let Err(error) = self.mpv.set_property_string(property, &value) {
                tracing::warn!("native player subtitle style {property}={value} failed: {error}");
            }
        }
    }

    pub(super) fn apply_subtitle_style(&mut self, style: &SubtitleStyle) {
        self.subtitle_style = Some(style.sanitized());
        self.apply_subtitle_style_properties();
    }

    pub(super) fn handle_seek(&mut self, secs: f64, mode: SeekMode) {
        let Some(args) = seek_command_args(secs, mode) else {
            return;
        };
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        log_command_error("seek", self.mpv.command(&arg_refs));
    }

    pub(super) fn handle_set_speed(&mut self, speed: f32) {
        self.speed = clamp_speed(speed);
        log_command_error(
            "set speed",
            self.mpv.set_property_f64("speed", speed_to_mpv(self.speed)),
        );
    }

    pub(super) fn handle_set_repeat_file(&mut self, repeat: RepeatMode) {
        self.repeat_file = repeat;
        log_command_error(
            "set repeat file",
            self.mpv
                .set_property_string("loop-file", loop_file_value(repeat)),
        );
    }

    pub(super) fn handle_frame_step(&mut self, direction: FrameStepDirection) {
        log_command_error(
            "pause for frame step",
            self.mpv.set_property_flag("pause", true),
        );
        log_command_error(
            "frame step",
            self.mpv.command(&[frame_step_command(direction)]),
        );
    }

    pub(super) fn handle_toggle_mute(&mut self) {
        let current = self
            .properties
            .mute
            .or_else(|| self.mpv.get_property_flag("mute"))
            .unwrap_or(false);
        log_command_error("toggle mute", self.mpv.set_property_flag("mute", !current));
    }

    pub(super) fn handle_set_volume(&mut self, volume: f32) {
        self.volume_fraction = clamp_volume(volume);
        log_command_error(
            "set volume",
            self.mpv.set_property_f64(
                "volume",
                volume_to_mpv_with_ceiling(self.volume_fraction, self.volume_ceiling_percent),
            ),
        );
    }

    pub(super) fn handle_set_volume_ceiling(&mut self, percent: u32) {
        let ceiling = sanitize_volume_ceiling(percent);
        self.volume_ceiling_percent = ceiling;
        log_command_error(
            "set volume ceiling",
            self.mpv.set_property_f64("volume-max", f64::from(ceiling)),
        );
        log_command_error(
            "reapply volume for ceiling",
            self.mpv.set_property_f64(
                "volume",
                volume_to_mpv_with_ceiling(self.volume_fraction, ceiling),
            ),
        );
    }

    pub(super) fn handle_set_audio_device(&mut self, selection: AudioOutputDeviceSelection) {
        log_command_error(
            "set audio device",
            self.mpv
                .set_property_string("audio-device", audio_device_mpv_value(&selection)),
        );
    }

    pub(super) fn handle_set_audio_delay(&mut self, secs: f64) {
        log_command_error(
            "set audio delay",
            self.mpv
                .set_property_f64("audio-delay", sanitize_audio_delay(secs)),
        );
    }

    pub(super) fn handle_load_external_audio(&mut self, path: &str) {
        match validate_external_audio_path(path) {
            Ok(path) => match self.mpv.command(&external_audio_add_args(&path)) {
                Ok(()) => tracing::info!(audio = %path, "native external audio track loaded"),
                Err(error) => {
                    tracing::warn!(audio = %path, %error, "native external audio track rejected");
                }
            },
            Err(error) => {
                tracing::warn!(audio = %path, %error, "native external audio path rejected");
            }
        }
    }

    pub(super) fn apply_audio_preferences(
        &mut self,
        audio: &AudioPreferences,
        volume: f32,
        audio_delay_secs: f64,
    ) {
        let audio = audio.sanitized();
        self.volume_ceiling_percent = sanitize_volume_ceiling(audio.volume_ceiling_percent);
        log_command_error(
            "prefs volume ceiling",
            self.mpv
                .set_property_f64("volume-max", f64::from(self.volume_ceiling_percent)),
        );
        self.handle_set_volume(volume);
        log_command_error(
            "prefs audio device",
            self.mpv
                .set_property_string("audio-device", audio_device_mpv_value(&audio.output_device)),
        );
        log_command_error(
            "prefs replaygain",
            self.mpv
                .set_property_string("replaygain", replay_gain_mpv_value(audio.replay_gain)),
        );
        log_command_error(
            "prefs audio channels",
            self.mpv.set_property_string(
                "audio-channels",
                audio_channel_layout_mpv_value(audio.channel_layout),
            ),
        );
        log_command_error(
            "prefs audio passthrough",
            self.mpv.set_property_string(
                "audio-spdif",
                audio_passthrough_mpv_value(audio.passthrough),
            ),
        );
        self.handle_set_audio_delay(audio_delay_secs);
    }

    pub(super) fn handle_subtitle_offset(&mut self, secs: f64) {
        let Some(value) = subtitle_delay_value(secs) else {
            return;
        };
        log_command_error(
            "set subtitle offset",
            self.mpv.set_property_f64("sub-delay", value),
        );
    }

    pub(super) fn handle_select_track(&mut self, selection: TrackSelection) {
        let audio_ids = match selection {
            TrackSelection::Audio { .. } => self
                .cached_tracks()
                .into_iter()
                .filter(|track| track.kind == TrackKind::Audio)
                .map(|track| track.id.0)
                .collect(),
            TrackSelection::Subtitle { .. } | TrackSelection::SecondarySubtitle { .. } => {
                Vec::new()
            }
        };
        let Some(change) = track_selection_change(selection, &audio_ids) else {
            tracing::debug!("native track selection is unavailable: {selection:?}");
            return;
        };
        let result = match change {
            TrackPropertyChange::Set { property, track_id } => {
                let result = self.mpv.set_property_i64(property, track_id);
                if result.is_ok() {
                    self.update_observed_track(property, Some(track_id));
                }
                result
            }
            TrackPropertyChange::Clear { property } => {
                let result = self.mpv.set_property_string(property, "no");
                if result.is_ok() {
                    self.update_observed_track(property, None);
                }
                result
            }
        };
        log_command_error("select track", result);
    }

    fn update_observed_track(&mut self, property: &str, track_id: Option<i64>) {
        match property {
            "aid" => self.properties.aid = track_id,
            "sid" => self.properties.sid = track_id,
            "secondary-sid" => self.properties.secondary_sid = track_id,
            _ => {}
        }
    }

    fn cached_tracks(&mut self) -> Vec<PlayerTrack> {
        if self.properties.track_list.is_none()
            && let Some(node) = self.mpv.get_property_node("track-list")
        {
            self.properties.apply("track-list", node);
        }
        parse_tracks(
            self.properties.track_list.as_ref(),
            self.properties.vid,
            self.properties.aid,
            self.properties.sid,
        )
    }

    pub(super) fn handle_loop(&mut self, action: PlayerLoopAction) {
        let properties = loop_properties(action);
        log_command_error(
            "set loop start",
            self.set_loop_marker("ab-loop-a", properties.a),
        );
        log_command_error(
            "set loop end",
            self.set_loop_marker("ab-loop-b", properties.b),
        );
    }

    fn set_loop_marker(&self, name: &str, value: Option<f64>) -> Result<(), String> {
        value.map_or_else(
            || self.mpv.set_property_string(name, "no"),
            |secs| self.mpv.set_property_f64(name, secs),
        )
    }
}
