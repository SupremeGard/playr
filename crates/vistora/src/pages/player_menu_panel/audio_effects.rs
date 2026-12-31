use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::Input;
use gpui_kit::{
    AnyElement, App, ElementId, IntoElement, ParentElement as _, Role, Styled as _, div, rems,
};

use crate::pages::player::{AudioEffectsInputs, PlayerHandler};
use crate::state::player_ui_state::{
    AudioEffectControl, AudioEffectsCommand, CUSTOM_AUDIO_FILTERS_INVALID_NOTE, EQ_DB_STEP,
    PITCH_STEP_SEMITONES, PREAMP_DB_STEP, PlayerCommand, PlayerMenuAudioEffects, PlayerMenuModel,
    STEREO_AMOUNT_STEP,
};

use super::style;
use super::{
    ActionRowSpec, HeaderSpec, IconButtonSpec, MenuNoteSpec, MenuNoteTone, MenuPlacement,
    action_row, icon_button, menu_icon, menu_note_box, panel_header, panel_root, row_label_text,
    section_label, separator, static_row, value_text,
};

pub(super) struct AudioEffectsPanelContext<'a> {
    pub(super) model: &'a PlayerMenuModel,
    pub(super) effects: &'a PlayerMenuAudioEffects,
    pub(super) on_command: &'a PlayerHandler,
    pub(super) cx: &'a App,
}

struct AudioToggleSpec<'a> {
    id: ElementId,
    label: &'static str,
    aria_label: &'static str,
    value_id: &'static str,
    value: &'a str,
    selected: bool,
    icon: IconName,
    command: AudioEffectsCommand,
}

fn audio_toggle_row(
    spec: AudioToggleSpec<'_>,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let AudioToggleSpec {
        id,
        label,
        aria_label,
        value_id,
        value,
        selected,
        icon,
        command,
    } = spec;
    let children = vec![
        menu_icon(
            icon,
            if selected {
                cx.theme().primary
            } else {
                cx.theme().muted_foreground
            },
        ),
        row_label_text(label, selected, cx),
        value_text(value_id, value.to_string(), selected, cx),
    ];
    action_row(
        ActionRowSpec {
            id,
            aria_label: aria_label.to_string(),
            command: PlayerCommand::AudioEffects(command),
            selected,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

struct AudioStepSpec {
    row_id: ElementId,
    label: String,
    aria_label: String,
    value_id: ElementId,
    value: String,
    decrement_id: ElementId,
    decrement_label: String,
    increment_id: ElementId,
    increment_label: String,
    icon: IconName,
    control: AudioEffectControl,
    step: f32,
    decrement_disabled: bool,
    increment_disabled: bool,
}

fn audio_step_row(
    spec: AudioStepSpec,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let AudioStepSpec {
        row_id,
        label,
        aria_label,
        value_id,
        value,
        decrement_id,
        decrement_label,
        increment_id,
        increment_label,
        icon,
        control,
        step,
        decrement_disabled,
        increment_disabled,
    } = spec;
    let children = vec![
        menu_icon(icon, cx.theme().muted_foreground),
        row_label_text(label, false, cx),
        value_text(value_id, value, false, cx),
        icon_button(
            IconButtonSpec {
                id: decrement_id,
                icon: IconName::Minus,
                aria_label: decrement_label,
                command: PlayerCommand::AudioEffects(AudioEffectsCommand::Adjust(control, -step)),
                enabled: model.can_embed && !decrement_disabled,
                on_command,
            },
            cx,
        ),
        icon_button(
            IconButtonSpec {
                id: increment_id,
                icon: IconName::Plus,
                aria_label: increment_label,
                command: PlayerCommand::AudioEffects(AudioEffectsCommand::Adjust(control, step)),
                enabled: model.can_embed && !increment_disabled,
                on_command,
            },
            cx,
        ),
    ];
    static_row(row_id, aria_label, children, cx)
}

pub(super) fn audio_effects_panel(
    context: AudioEffectsPanelContext<'_>,
    placement: MenuPlacement,
    inputs: Option<&AudioEffectsInputs>,
) -> AnyElement {
    let cx = context.cx;
    let mut children = vec![panel_header(
        HeaderSpec {
            title: "Audio effects",
            icon: IconName::AudioLines,
            meta: None,
            close_id: "player-audio-effects-close",
            close_label: "Close audio effects",
            on_command: context.on_command,
        },
        cx,
    )];
    children.extend(audio_effects_equalizer_rows(&context, inputs));
    audio_dynamics_rows(&context, &mut children);
    audio_stereo_pitch_rows(&context, &mut children);
    audio_custom_filter_rows(&context, inputs, &mut children);
    children.push(separator(cx));
    children.push(audio_reset_row(&context));
    panel_root(
        "player-audio-effects-panel",
        "Audio effects",
        placement,
        children,
        cx,
    )
}

fn audio_dynamics_rows(context: &AudioEffectsPanelContext<'_>, children: &mut Vec<AnyElement>) {
    let AudioEffectsPanelContext {
        model,
        effects,
        on_command,
        cx,
    } = context;
    children.push(section_label("Dynamics & stereo", cx));
    children.push(audio_toggle_row(
        AudioToggleSpec {
            id: "player-audio-compressor".into(),
            label: "Compressor",
            aria_label: "Audio compressor",
            value_id: "player-audio-compressor-value",
            value: &effects.compressor_label,
            selected: effects.compressor,
            icon: IconName::SlidersHorizontal,
            command: AudioEffectsCommand::ToggleCompressor,
        },
        model,
        on_command,
        cx,
    ));
    children.push(audio_toggle_row(
        AudioToggleSpec {
            id: "player-audio-normalizer".into(),
            label: "Volume normalizer",
            aria_label: "Volume normalizer",
            value_id: "player-audio-normalizer-value",
            value: &effects.normalizer_label,
            selected: effects.normalizer,
            icon: IconName::Volume2,
            command: AudioEffectsCommand::ToggleNormalizer,
        },
        model,
        on_command,
        cx,
    ));
    children.push(audio_step_row(
        AudioStepSpec {
            row_id: "player-audio-stereo-widen".into(),
            label: "Stereo widen".to_string(),
            aria_label: "Stereo widen".to_string(),
            value_id: "player-audio-stereo-widen-value".into(),
            value: effects.stereo_widen_label.clone(),
            decrement_id: "player-audio-stereo-widen-decrement".into(),
            decrement_label: "Decrease stereo widen".to_string(),
            increment_id: "player-audio-stereo-widen-increment".into(),
            increment_label: "Increase stereo widen".to_string(),
            icon: IconName::SlidersHorizontal,
            control: AudioEffectControl::StereoWiden,
            step: STEREO_AMOUNT_STEP,
            decrement_disabled: effects.stereo_widen_decrement_disabled,
            increment_disabled: effects.stereo_widen_increment_disabled,
        },
        model,
        on_command,
        cx,
    ));
    children.push(audio_step_row(
        AudioStepSpec {
            row_id: "player-audio-crossfeed".into(),
            label: "Headphone crossfeed".to_string(),
            aria_label: "Headphone crossfeed".to_string(),
            value_id: "player-audio-crossfeed-value".into(),
            value: effects.crossfeed_label.clone(),
            decrement_id: "player-audio-crossfeed-decrement".into(),
            decrement_label: "Decrease headphone crossfeed".to_string(),
            increment_id: "player-audio-crossfeed-increment".into(),
            increment_label: "Increase headphone crossfeed".to_string(),
            icon: IconName::Volume2,
            control: AudioEffectControl::Crossfeed,
            step: STEREO_AMOUNT_STEP,
            decrement_disabled: effects.crossfeed_decrement_disabled,
            increment_disabled: effects.crossfeed_increment_disabled,
        },
        model,
        on_command,
        cx,
    ));
}

fn audio_stereo_pitch_rows(context: &AudioEffectsPanelContext<'_>, children: &mut Vec<AnyElement>) {
    let AudioEffectsPanelContext {
        model,
        effects,
        on_command,
        cx,
    } = context;
    children.push(audio_toggle_row(
        AudioToggleSpec {
            id: "player-audio-spatializer".into(),
            label: "Spatializer",
            aria_label: "Spatializer",
            value_id: "player-audio-spatializer-value",
            value: &effects.spatializer_label,
            selected: effects.spatializer,
            icon: IconName::AudioLines,
            command: AudioEffectsCommand::ToggleSpatializer,
        },
        model,
        on_command,
        cx,
    ));
    children.push(section_label("Stereo mode", cx));
    let mode_children = vec![
        menu_icon(IconName::AudioLines, cx.theme().muted_foreground),
        row_label_text("Stereo mode", false, cx),
        value_text(
            "player-audio-stereo-mode-value",
            effects.stereo_mode_label.clone(),
            false,
            cx,
        ),
    ];
    children.push(action_row(
        ActionRowSpec {
            id: "player-audio-stereo-mode".into(),
            aria_label: "Stereo mode".to_string(),
            command: PlayerCommand::AudioEffects(AudioEffectsCommand::CycleStereoMode),
            selected: false,
            toggle: false,
            enabled: model.can_embed,
            on_command,
        },
        mode_children,
        cx,
    ));
    children.push(section_label("Pitch", cx));
    children.push(audio_step_row(
        AudioStepSpec {
            row_id: "player-audio-pitch".into(),
            label: "Pitch".to_string(),
            aria_label: "Pitch".to_string(),
            value_id: "player-audio-pitch-value".into(),
            value: effects.pitch_label.clone(),
            decrement_id: "player-audio-pitch-decrement".into(),
            decrement_label: "Pitch down one semitone".to_string(),
            increment_id: "player-audio-pitch-increment".into(),
            increment_label: "Pitch up one semitone".to_string(),
            icon: IconName::SlidersHorizontal,
            control: AudioEffectControl::Pitch,
            step: PITCH_STEP_SEMITONES,
            decrement_disabled: effects.pitch_decrement_disabled,
            increment_disabled: effects.pitch_increment_disabled,
        },
        model,
        on_command,
        cx,
    ));
    children.push(audio_toggle_row(
        AudioToggleSpec {
            id: "player-audio-pitch-correction".into(),
            label: "Pitch correction",
            aria_label: "Pitch correction",
            value_id: "player-audio-pitch-correction-value",
            value: &effects.pitch_correction_label,
            selected: effects.pitch_correction,
            icon: IconName::SlidersHorizontal,
            command: AudioEffectsCommand::TogglePitchCorrection,
        },
        model,
        on_command,
        cx,
    ));
}

fn audio_custom_filter_rows(
    context: &AudioEffectsPanelContext<'_>,
    inputs: Option<&AudioEffectsInputs>,
    children: &mut Vec<AnyElement>,
) {
    let AudioEffectsPanelContext {
        model,
        effects,
        on_command,
        cx,
    } = context;
    children.push(section_label("Custom filters", cx));
    if let Some(inputs) = inputs {
        children.push(audio_input_block(
            "player-audio-filters-input",
            "FFmpeg audio filters",
            "Custom audio filters",
            &inputs.filter,
            cx,
        ));
    }
    let apply_children = vec![
        menu_icon(IconName::Check, cx.theme().muted_foreground),
        row_label_text("Apply custom filters", false, cx),
    ];
    children.push(action_row(
        ActionRowSpec {
            id: "player-audio-filters-apply".into(),
            aria_label: "Apply custom audio filters".to_string(),
            command: PlayerCommand::AudioEffects(AudioEffectsCommand::ApplyCustomFilters),
            selected: false,
            toggle: false,
            enabled: model.can_embed,
            on_command,
        },
        apply_children,
        cx,
    ));
    if !effects.custom_filters.is_empty() {
        children.push(menu_note_box(
            MenuNoteSpec::new(
                "player-audio-filters-current",
                Role::Note,
                MenuNoteTone::Subtle,
                &format!("Applied: {}", effects.custom_filters),
            ),
            cx,
        ));
    }
    if !effects.custom_filters_valid {
        children.push(menu_note_box(
            MenuNoteSpec::new(
                "player-audio-filters-invalid",
                Role::Note,
                MenuNoteTone::Subtle,
                CUSTOM_AUDIO_FILTERS_INVALID_NOTE,
            ),
            cx,
        ));
    }
    if let Some(note) = effects.note.as_deref() {
        children.push(menu_note_box(
            MenuNoteSpec::new(
                "player-audio-effects-note",
                Role::Note,
                MenuNoteTone::Subtle,
                note,
            ),
            cx,
        ));
    }
}

fn audio_reset_row(context: &AudioEffectsPanelContext<'_>) -> AnyElement {
    let AudioEffectsPanelContext {
        model,
        effects,
        on_command,
        cx,
    } = context;
    let reset_children = vec![
        menu_icon(IconName::RotateCcw, cx.theme().muted_foreground),
        row_label_text("Reset all", false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: "player-audio-effects-reset".into(),
            aria_label: "Reset all audio effects".to_string(),
            command: PlayerCommand::AudioEffects(AudioEffectsCommand::Reset),
            selected: false,
            toggle: false,
            enabled: model.can_embed && effects.reset_enabled,
            on_command,
        },
        reset_children,
        cx,
    )
}

fn audio_effects_equalizer_rows(
    context: &AudioEffectsPanelContext<'_>,
    inputs: Option<&AudioEffectsInputs>,
) -> Vec<AnyElement> {
    let AudioEffectsPanelContext {
        model,
        effects,
        on_command,
        cx,
    } = context;
    let mut children = vec![section_label("Equalizer", cx)];
    children.push(audio_toggle_row(
        AudioToggleSpec {
            id: "player-audio-eq-enabled".into(),
            label: "Equalizer",
            aria_label: "Equalizer",
            value_id: "player-audio-eq-enabled-value",
            value: &effects.equalizer_label,
            selected: effects.equalizer_enabled,
            icon: IconName::SlidersHorizontal,
            command: AudioEffectsCommand::ToggleEqualizer,
        },
        model,
        on_command,
        cx,
    ));
    children.extend(audio_equalizer_preset_rows(context, inputs));
    children.push(audio_toggle_row(
        AudioToggleSpec {
            id: "player-audio-eq-headroom".into(),
            label: "Headroom",
            aria_label: "Equalizer headroom",
            value_id: "player-audio-eq-headroom-value",
            value: &effects.headroom_label,
            selected: effects.headroom,
            icon: IconName::Volume2,
            command: AudioEffectsCommand::ToggleHeadroom,
        },
        model,
        on_command,
        cx,
    ));
    children.push(audio_step_row(
        AudioStepSpec {
            row_id: "player-audio-eq-preamp".into(),
            label: "Preamp".to_string(),
            aria_label: "Equalizer preamp".to_string(),
            value_id: "player-audio-eq-preamp-value".into(),
            value: effects.preamp_label.clone(),
            decrement_id: "player-audio-eq-preamp-decrement".into(),
            decrement_label: "Decrease preamp".to_string(),
            increment_id: "player-audio-eq-preamp-increment".into(),
            increment_label: "Increase preamp".to_string(),
            icon: IconName::SlidersHorizontal,
            control: AudioEffectControl::Preamp,
            step: PREAMP_DB_STEP,
            decrement_disabled: effects.preamp_decrement_disabled,
            increment_disabled: effects.preamp_increment_disabled,
        },
        model,
        on_command,
        cx,
    ));
    children.push(section_label("Bands", cx));
    children.extend(audio_equalizer_band_rows(context));
    children
}

fn audio_equalizer_preset_rows(
    context: &AudioEffectsPanelContext<'_>,
    inputs: Option<&AudioEffectsInputs>,
) -> Vec<AnyElement> {
    let AudioEffectsPanelContext {
        model,
        effects,
        on_command,
        cx,
    } = context;
    let mut children = vec![static_row(
        "player-audio-eq-preset",
        "Equalizer preset",
        vec![
            menu_icon(IconName::AudioLines, cx.theme().muted_foreground),
            row_label_text("Preset", false, cx),
            value_text(
                "player-audio-eq-preset-value",
                effects.preset_label.clone(),
                false,
                cx,
            ),
        ],
        cx,
    )];
    for preset in effects.presets.iter().filter(|preset| preset.built_in) {
        children.push(audio_preset_row(preset, model, on_command, cx));
    }
    let saved: Vec<&crate::state::player_ui_state::PlayerMenuEqualizerPreset> = effects
        .presets
        .iter()
        .filter(|preset| !preset.built_in)
        .collect();
    if !saved.is_empty() {
        children.push(section_label("Saved presets", cx));
        for preset in saved {
            children.push(audio_preset_row(preset, model, on_command, cx));
            children.push(audio_delete_preset_row(preset, model, on_command, cx));
        }
    }
    if let Some(inputs) = inputs {
        children.push(audio_input_block(
            "player-audio-eq-preset-name-input",
            "Save preset as",
            "Custom preset name",
            &inputs.preset_name,
            cx,
        ));
    }
    let save_children = vec![
        menu_icon(IconName::Check, cx.theme().muted_foreground),
        row_label_text("Save preset", false, cx),
    ];
    children.push(action_row(
        ActionRowSpec {
            id: "player-audio-eq-preset-save".into(),
            aria_label: "Save equalizer preset".to_string(),
            command: PlayerCommand::AudioEffects(AudioEffectsCommand::SavePreset),
            selected: false,
            toggle: false,
            enabled: model.can_embed,
            on_command,
        },
        save_children,
        cx,
    ));
    children
}

fn audio_equalizer_band_rows(context: &AudioEffectsPanelContext<'_>) -> Vec<AnyElement> {
    let AudioEffectsPanelContext {
        model,
        effects,
        on_command,
        cx,
    } = context;
    let mut children = Vec::new();
    for band in &effects.bands {
        let index = band.index;
        children.push(audio_step_row(
            AudioStepSpec {
                row_id: format!("player-audio-eq-band-{index}").into(),
                label: band.label.clone(),
                aria_label: format!("Equalizer band {}", band.label),
                value_id: format!("player-audio-eq-band-{index}-value").into(),
                value: band.value_label.clone(),
                decrement_id: format!("player-audio-eq-band-{index}-decrement").into(),
                decrement_label: format!("Decrease {}", band.label),
                increment_id: format!("player-audio-eq-band-{index}-increment").into(),
                increment_label: format!("Increase {}", band.label),
                icon: IconName::Type,
                control: AudioEffectControl::Band(index),
                step: EQ_DB_STEP,
                decrement_disabled: band.decrement_disabled,
                increment_disabled: band.increment_disabled,
            },
            model,
            on_command,
            cx,
        ));
    }
    children
}

fn audio_preset_row(
    preset: &crate::state::player_ui_state::PlayerMenuEqualizerPreset,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let selected = preset.selected;
    let mut children = vec![
        menu_icon(
            IconName::SlidersHorizontal,
            if selected {
                cx.theme().primary
            } else {
                cx.theme().muted_foreground
            },
        ),
        row_label_text(preset.name.clone(), selected, cx),
    ];
    if selected {
        children.push(menu_icon(IconName::Check, cx.theme().primary));
    }
    action_row(
        ActionRowSpec {
            id: format!("player-audio-eq-preset-{}", preset.slug).into(),
            aria_label: format!("Equalizer preset {}", preset.name),
            command: PlayerCommand::AudioEffects(AudioEffectsCommand::SelectPreset(
                preset.name.clone(),
            )),
            selected,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn audio_delete_preset_row(
    preset: &crate::state::player_ui_state::PlayerMenuEqualizerPreset,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let children = vec![
        menu_icon(IconName::Trash, cx.theme().muted_foreground),
        row_label_text(format!("Delete “{}”", preset.name), false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: format!("player-audio-eq-preset-delete-{}", preset.slug).into(),
            aria_label: format!("Delete preset {}", preset.name),
            command: PlayerCommand::AudioEffects(AudioEffectsCommand::DeletePreset(
                preset.name.clone(),
            )),
            selected: false,
            toggle: false,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn audio_input_block(
    id: &'static str,
    label: &'static str,
    aria_label: &'static str,
    input: &gpui_kit::Entity<gpui_kit::component::input::InputState>,
    cx: &App,
) -> AnyElement {
    v_flex()
        .flex_shrink_0()
        .w_full()
        .min_w_0()
        .gap(rems(style::MENU_FOOTNOTE_GAP_REMS))
        .px(rems(style::MENU_SECTION_SIDE_REMS))
        .pt(rems(style::MENU_SECTION_TOP_REMS))
        .child(
            div()
                .text_size(rems(style::MENU_SMALL_TEXT_REMS))
                .font_semibold()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(Input::new(input).id(id).aria_label(aria_label))
        .into_any_element()
}
