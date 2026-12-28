use gpui_kit::{Context, Window};

use super::AudioCommand;
use crate::app::VistoraView;
use crate::player_backend::TrackSelection;
use crate::services::player_audio;
use crate::state::player_ui_state::{
    AUDIO_DEVICE_GONE_MESSAGE, AUDIO_PRESET_DELETED_NOTE, AUDIO_PRESET_MISSING_NOTE, AudioEffects,
    AudioEffectsCommand, PlayerMenu, adjust_audio_effect, audio_device_selection_available,
    next_stereo_mode, sanitize_custom_audio_filters, validate_audio_filter_chain,
};

impl VistoraView {
    pub(super) fn player_command_audio(&mut self, command: AudioCommand, cx: &mut Context<Self>) {
        match command {
            AudioCommand::SelectTrack(index) => {
                if self.player_ctl.select_audio_track(index) {
                    self.player_ctl
                        .backend
                        .select_track(TrackSelection::Audio { index }, cx);
                    self.persist_audio_track(index, cx);
                }
            }
            AudioCommand::AdjustDelay(delta) => {
                let next = self.player_ctl.adjust_audio_delay(delta);
                self.player_ctl.backend.set_audio_delay(next, cx);
            }
            AudioCommand::ToggleDevicePicker => {
                self.player_ctl.ui.audio_device_picker_open =
                    !self.player_ctl.ui.audio_device_picker_open;
                self.player_ctl.ui.audio_note = None;
            }
            AudioCommand::SelectDevice(selection) => {
                let selection = selection.sanitized();
                if !audio_device_selection_available(
                    &selection,
                    self.player_ctl.ui.audio_observed.devices.as_deref(),
                ) {
                    self.player_ctl.ui.audio_note = Some(AUDIO_DEVICE_GONE_MESSAGE.to_string());
                    return;
                }
                let stored = self.player_ctl.set_audio_output_device(selection);
                self.player_ctl.ui.audio_device_picker_open = false;
                self.player_ctl.backend.set_audio_device(&stored, cx);
                self.persist_player_audio_preferences(cx);
            }
            AudioCommand::CycleVolumeCeiling => {
                let ceiling = self.player_ctl.cycle_volume_ceiling();
                self.player_ctl.backend.set_volume_ceiling(ceiling, cx);
                self.persist_player_audio_preferences(cx);
            }
            AudioCommand::CycleReplayGain => {
                let mode = self.player_ctl.cycle_replay_gain();
                self.player_ctl.backend.set_replay_gain(mode, cx);
                self.persist_player_audio_preferences(cx);
            }
            AudioCommand::CycleAudioChannels => {
                let layout = self.player_ctl.cycle_audio_channels();
                self.player_ctl.backend.set_audio_channels(layout, cx);
                self.persist_player_audio_preferences(cx);
            }
            AudioCommand::CycleAudioPassthrough => {
                let mode = self.player_ctl.cycle_audio_passthrough();
                self.player_ctl.backend.set_audio_passthrough(mode, cx);
                self.persist_player_audio_preferences(cx);
            }
            AudioCommand::PickFile => Self::pick_player_audio_file(cx),
        }
    }

    pub(super) fn player_command_audio_effects(
        &mut self,
        command: AudioEffectsCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            AudioEffectsCommand::ToggleMenu => self.open_audio_effects_menu(window, cx),
            AudioEffectsCommand::ToggleEqualizer => {
                let effects = self.player_ctl.mutate_audio_effects(|effects| {
                    effects.equalizer.enabled = !effects.equalizer.enabled;
                });
                self.commit_player_audio_effects(effects, cx);
            }
            AudioEffectsCommand::ToggleHeadroom => {
                let effects = self.player_ctl.mutate_audio_effects(|effects| {
                    effects.equalizer.headroom = !effects.equalizer.headroom;
                });
                self.commit_player_audio_effects(effects, cx);
            }
            AudioEffectsCommand::SelectPreset(name) => {
                self.select_audio_effects_preset(&name, cx);
            }
            AudioEffectsCommand::SavePreset => {
                self.save_audio_effects_preset(window, cx);
            }
            AudioEffectsCommand::DeletePreset(name) => {
                self.delete_audio_effects_preset(&name, cx);
            }
            AudioEffectsCommand::ToggleCompressor => {
                let effects = self
                    .player_ctl
                    .mutate_audio_effects(|effects| effects.compressor = !effects.compressor);
                self.commit_player_audio_effects(effects, cx);
            }
            AudioEffectsCommand::ToggleNormalizer => {
                let effects = self
                    .player_ctl
                    .mutate_audio_effects(|effects| effects.normalizer = !effects.normalizer);
                self.commit_player_audio_effects(effects, cx);
            }
            AudioEffectsCommand::ToggleSpatializer => {
                let effects = self
                    .player_ctl
                    .mutate_audio_effects(|effects| effects.spatializer = !effects.spatializer);
                self.commit_player_audio_effects(effects, cx);
            }
            AudioEffectsCommand::CycleStereoMode => {
                let effects = self.player_ctl.mutate_audio_effects(|effects| {
                    effects.stereo_mode = next_stereo_mode(effects.stereo_mode);
                });
                self.commit_player_audio_effects(effects, cx);
            }
            AudioEffectsCommand::TogglePitchCorrection => {
                let effects = self.player_ctl.mutate_audio_effects(|effects| {
                    effects.pitch_correction = !effects.pitch_correction;
                });
                self.commit_player_audio_effects(effects, cx);
            }
            AudioEffectsCommand::Adjust(control, delta) => {
                let effects = self
                    .player_ctl
                    .mutate_audio_effects(|effects| adjust_audio_effect(effects, control, delta));
                self.commit_player_audio_effects(effects, cx);
            }
            AudioEffectsCommand::ApplyCustomFilters => {
                self.apply_custom_audio_filters(window, cx);
            }
            AudioEffectsCommand::Reset => {
                let effects = self.player_ctl.reset_audio_effects();
                self.sync_player_audio_filter_input(window, cx, String::new());
                self.sync_player_audio_preset_name_input(window, cx, String::new());
                self.commit_player_audio_effects(effects, cx);
            }
        }
    }

    fn open_audio_effects_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_player_subtitle_search();
        self.player_ctl.ui.toggle_menu(PlayerMenu::AudioEffects);
        if self.player_ctl.ui.is_menu_open(PlayerMenu::AudioEffects) {
            let filters = self.player_ctl.ui.effective_audio_effects().custom_filters;
            self.player_ctl.ui.audio_filter_draft.clone_from(&filters);
            self.player_ctl.ui.audio_preset_name_draft.clear();
            self.player_ctl.ui.audio_effects_note = None;
            self.sync_player_audio_filter_input(window, cx, filters);
            self.sync_player_audio_preset_name_input(window, cx, String::new());
        }
    }

    fn select_audio_effects_preset(&mut self, name: &str, cx: &mut Context<Self>) {
        let mut effects = self.player_ctl.ui.effective_audio_effects();
        if let Some(preset) = effects.equalizer.lookup_preset(name) {
            effects.equalizer.apply_preset(&preset);
            let effects = self.player_ctl.ui.set_session_audio_effects(effects);
            self.player_ctl.ui.audio_effects_note = None;
            self.commit_player_audio_effects(effects, cx);
        } else {
            self.player_ctl.ui.audio_effects_note = Some(AUDIO_PRESET_MISSING_NOTE.to_string());
        }
    }

    fn save_audio_effects_preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.player_ctl.ui.audio_preset_name_draft.clone();
        let mut effects = self.player_ctl.ui.effective_audio_effects();
        match effects.equalizer.save_preset(&name) {
            Ok(saved) => {
                let effects = self.player_ctl.ui.set_session_audio_effects(effects);
                self.player_ctl.ui.audio_effects_note = None;
                self.player_ctl.ui.audio_preset_name_draft.clear();
                self.sync_player_audio_preset_name_input(window, cx, String::new());
                tracing::debug!(preset = %saved, "saved equalizer preset");
                self.commit_player_audio_effects(effects, cx);
            }
            Err(error) => {
                self.player_ctl.ui.audio_effects_note = Some(error.message().to_string());
            }
        }
    }

    fn delete_audio_effects_preset(&mut self, name: &str, cx: &mut Context<Self>) {
        let mut effects = self.player_ctl.ui.effective_audio_effects();
        if effects.equalizer.delete_preset(name) {
            let effects = self.player_ctl.ui.set_session_audio_effects(effects);
            self.player_ctl.ui.audio_effects_note = Some(AUDIO_PRESET_DELETED_NOTE.to_string());
            self.commit_player_audio_effects(effects, cx);
        } else {
            self.player_ctl.ui.audio_effects_note = Some(AUDIO_PRESET_MISSING_NOTE.to_string());
        }
    }

    fn apply_custom_audio_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sanitized = sanitize_custom_audio_filters(&self.player_ctl.ui.audio_filter_draft);
        match validate_audio_filter_chain(&sanitized) {
            Ok(()) => {
                let effects = self.player_ctl.mutate_audio_effects(|effects| {
                    effects.custom_filters.clone_from(&sanitized);
                });
                self.sync_player_audio_filter_input(window, cx, sanitized);
                self.commit_player_audio_effects(effects, cx);
            }
            Err(error) => {
                self.player_ctl.ui.audio_effects_note =
                    Some(format!("Custom audio filters were not applied: {error}."));
            }
        }
    }

    fn commit_player_audio_effects(&mut self, effects: AudioEffects, cx: &mut Context<Self>) {
        let effects = self.player_ctl.ui.set_session_audio_effects(effects);
        self.player_ctl.ui.preferences.audio_effects = effects.clone();
        self.player_ctl.backend.set_audio_effects(&effects, cx);
        self.persist_player_audio_effects(cx);
    }

    fn sync_player_audio_filter_input(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        value: String,
    ) {
        let Some(input) = self.player_ctl.audio_filter_input.clone() else {
            return;
        };
        input.update(cx, |state, cx| state.set_value(value, window, cx));
    }

    fn sync_player_audio_preset_name_input(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        value: String,
    ) {
        let Some(input) = self.player_ctl.audio_preset_name_input.clone() else {
            return;
        };
        input.update(cx, |state, cx| state.set_value(value, window, cx));
    }

    fn pick_player_audio_file(cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Load audio file".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = receiver.await;
            let path = match result {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    let _ = this.update(cx, |view, cx| {
                        view.player_ctl.ui.audio_note =
                            Some(format!("Couldn’t open the audio file picker: {error}"));
                        view.sync_player_menu(cx);
                        cx.notify();
                    });
                    return;
                }
            };
            let Some(path) = path else { return };
            let _ = this.update(cx, |view, cx| {
                let path_text = path.to_string_lossy().into_owned();
                match player_audio::validate_external_audio_path(&path_text) {
                    Ok(path) => {
                        view.player_ctl.ui.audio_note = None;
                        view.player_ctl.backend.load_external_audio(&path, cx);
                    }
                    Err(error) => {
                        tracing::warn!(path = %path_text, %error, "external audio file rejected");
                        view.player_ctl.ui.audio_note =
                            Some(format!("Couldn’t load audio: {error}."));
                    }
                }
                view.sync_player_menu(cx);
                cx.notify();
            });
        })
        .detach();
    }
}
