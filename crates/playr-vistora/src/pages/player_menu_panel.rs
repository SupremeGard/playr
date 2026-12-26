use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, ElementId, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Role, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, div, px, rems,
};

use crate::motion;
use crate::pages::player::{
    AudioEffectsInputs, PlayerHandler, PlayerPresentation, SubtitleSearchInputs,
};
use crate::state::player_ui_state::{
    AUDIO_DELAY_STEP_SECS, AUDIO_EARLIER_LABEL, AUDIO_LATER_LABEL, AudioEffectControl,
    AudioEffectsCommand, AudioOutputDeviceSelection, CUSTOM_AUDIO_FILTERS_INVALID_NOTE,
    CUSTOM_VIDEO_FILTERS_INVALID_NOTE, EQ_DB_STEP, FIND_SUBTITLES_LABEL, FIND_SUBTITLES_ROW_LABEL,
    FrameStepDirection, INFO_EMPTY_MESSAGE, INFO_PANEL_TITLE, PITCH_STEP_SEMITONES, PREAMP_DB_STEP,
    PlayerCommand, PlayerMenuAudioDevice, PlayerMenuAudioEffects, PlayerMenuAudioTrack,
    PlayerMenuBookmark, PlayerMenuChapter, PlayerMenuInfo, PlayerMenuInfoRow, PlayerMenuKind,
    PlayerMenuModel, PlayerMenuSleepTimerChoice, PlayerMenuSpeedPreset,
    PlayerMenuSubtitleSearchResult, PlayerMenuSubtitleTrack, PlayerMenuVideo, STEREO_AMOUNT_STEP,
    SUBTITLE_EARLIER_LABEL, SUBTITLE_LATER_LABEL, SUBTITLE_OFFSET_STEP_SECS,
    SUBTITLE_SEARCH_BACK_LABEL, SUBTITLE_SEARCH_CANCEL_LABEL, SUBTITLE_SEARCH_CLOSE_LABEL,
    SUBTITLE_SEARCH_IDLE_HINT, SUBTITLE_SEARCH_PANEL_LABEL, SUBTITLE_SEARCH_RETRY_LABEL,
    SUBTITLE_SEARCH_SETTINGS_LABEL, SUBTITLE_SEARCH_SUBMIT_LABEL, SubtitleSearchPhaseKind,
    VIDEO_BRIGHTNESS_STEP, VIDEO_CONTRAST_STEP, VIDEO_GAMMA_STEP, VIDEO_HUE_STEP, VIDEO_PAN_STEP,
    VIDEO_SATURATION_STEP, VideoAdjustControl, format_clock, subtitle_search_result_aria_label,
    subtitle_search_result_detail,
};

mod style;

#[derive(Clone, Copy)]
struct MenuPlacement {
    chrome_height: Pixels,
    width: Pixels,
}

struct ActionRowSpec<'a> {
    id: ElementId,
    aria_label: String,
    command: PlayerCommand,
    selected: bool,
    toggle: bool,
    enabled: bool,
    on_command: &'a PlayerHandler,
}

struct IconButtonSpec<'a> {
    id: ElementId,
    icon: IconName,
    aria_label: String,
    command: PlayerCommand,
    enabled: bool,
    on_command: &'a PlayerHandler,
}

struct HeaderSpec<'a> {
    title: &'static str,
    icon: IconName,
    meta: Option<(&'static str, String)>,
    close_id: &'static str,
    close_label: &'static str,
    on_command: &'a PlayerHandler,
}

enum LoopMarker {
    A,
    B,
}

pub(crate) fn menu_elements(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    presentation: &PlayerPresentation,
    cx: &App,
) -> Vec<AnyElement> {
    let placement = MenuPlacement {
        chrome_height: presentation
            .chrome_bounds
            .get()
            .map_or(px(0.), |bounds| bounds.size.height),
        width: panel_width(presentation),
    };
    let panel = match model.kind {
        PlayerMenuKind::Tracks if model.subtitle_search_open => subtitle_search_panel(
            model,
            on_command,
            placement,
            presentation.subtitle_search_inputs.as_ref(),
            cx,
        ),
        PlayerMenuKind::Tracks => tracks_panel(model, on_command, placement, cx),
        PlayerMenuKind::Options => options_panel(model, on_command, placement, cx),
        PlayerMenuKind::Chapters => chapters_panel(model, on_command, placement, cx),
        PlayerMenuKind::Video => video_panel(
            model,
            on_command,
            placement,
            presentation.video_filter_input.as_ref(),
            cx,
        ),
        PlayerMenuKind::AudioEffects => {
            let effects = model
                .audio_effects
                .as_ref()
                .expect("audio effects menu model includes effects");
            audio_effects_panel(
                model,
                effects,
                on_command,
                placement,
                presentation.audio_effects_inputs.as_ref(),
                cx,
            )
        }
        PlayerMenuKind::Info => {
            let info = model
                .info
                .as_ref()
                .expect("info menu model includes media information");
            info_panel(info, on_command, placement, cx)
        }
        PlayerMenuKind::Bookmarks => bookmarks_panel(model, on_command, placement, cx),
    };
    vec![backdrop(on_command, placement.chrome_height), panel]
}

fn panel_width(presentation: &PlayerPresentation) -> Pixels {
    let preferred = px(style::MENU_WIDTH_PX);
    presentation
        .chrome_bounds
        .get()
        .map_or(preferred, |bounds| {
            let available = (bounds.size.width - px(style::MENU_HORIZONTAL_MARGIN_PX)).max(px(0.0));
            preferred.min(available)
        })
}

fn backdrop(on_command: &PlayerHandler, chrome_height: Pixels) -> AnyElement {
    let handler = on_command.clone();
    div()
        .id("player-menu-backdrop")
        .occlude()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom(chrome_height)
        .on_click(move |_, window, cx| handler(PlayerCommand::CloseMenu, window, cx))
        .test_support()
        .into_any_element()
}

fn panel_root(
    id: &'static str,
    aria_label: &'static str,
    placement: MenuPlacement,
    children: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    let panel = v_flex()
        .id(id)
        .role(Role::Dialog)
        .aria_label(aria_label)
        .focusable()
        .occlude()
        .absolute()
        .right(px(style::MENU_EDGE_PX))
        .bottom(placement.chrome_height + px(style::MENU_GAP_PX))
        .w(placement.width)
        .max_h(px(style::MENU_MAX_HEIGHT_PX))
        .overflow_y_scroll()
        .rounded(rems(style::MENU_PANEL_RADIUS_REMS))
        .bg(cx.theme().popover)
        .border_1()
        .border_color(cx.theme().border)
        .shadow_lg()
        .p(rems(style::MENU_PANEL_PADDING_REMS))
        .text_size(rems(style::MENU_TEXT_REMS))
        .text_color(cx.theme().foreground)
        .children(children)
        .test_support();
    panel
        .with_animation(
            "player-menu-enter",
            Animation::new(Duration::from_millis(120)).with_easing(motion::ease_out),
            gpui_kit::Styled::opacity,
        )
        .into_any_element()
}

fn panel_header(spec: HeaderSpec<'_>, cx: &App) -> AnyElement {
    let HeaderSpec {
        title,
        icon: icon_name,
        meta,
        close_id,
        close_label,
        on_command,
    } = spec;
    let mut header = h_flex()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .gap(rems(style::MENU_HEADER_GAP_REMS))
        .pt(rems(style::MENU_HEADER_TOP_REMS))
        .pr(rems(style::MENU_HEADER_SIDE_REMS))
        .pb(rems(style::MENU_HEADER_BOTTOM_REMS))
        .pl(rems(style::MENU_HEADER_LEFT_REMS))
        .child(
            h_flex()
                .flex_shrink_0()
                .justify_center()
                .size(rems(style::MENU_BADGE_SIZE_REMS))
                .rounded(rems(style::MENU_BADGE_RADIUS_REMS))
                .bg(cx.theme().primary.alpha(style::MENU_BADGE_ALPHA))
                .child(menu_icon(icon_name, cx.theme().primary)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .line_clamp(1)
                .text_size(rems(style::MENU_TEXT_REMS))
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(title),
        );
    if let Some((meta_id, meta)) = meta {
        header = header.child(
            div()
                .id(meta_id)
                .role(Role::Label)
                .aria_label(meta.clone())
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_size(rems(style::MENU_SMALL_TEXT_REMS))
                .text_color(cx.theme().muted_foreground)
                .child(meta)
                .test_support(),
        );
    }
    header
        .child(close_button(close_id, close_label, on_command, cx))
        .into_any_element()
}

fn close_button(
    id: &'static str,
    aria_label: &'static str,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let handler = on_command.clone();
    let muted = cx.theme().muted_foreground;
    let hover_bg = cx.theme().foreground.alpha(style::MENU_CLOSE_HOVER_ALPHA);
    Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(cx.theme().transparent)
                .foreground(muted)
                .hover(hover_bg)
                .hover_foreground(cx.theme().foreground)
                .active(hover_bg),
        )
        .flex_shrink_0()
        .justify_center()
        .size(rems(style::MENU_CLOSE_SIZE_REMS))
        .p_0()
        .rounded(px(style::MENU_ROW_RADIUS_REMS * crate::theme::REM_BASE_PX))
        .accessibility_label(aria_label)
        .tooltip(aria_label.to_string())
        .on_click(move |_, window, cx| handler(PlayerCommand::CloseMenu, window, cx))
        .child(menu_icon(IconName::X, muted))
        .into_any_element()
}

fn icon_button(spec: IconButtonSpec<'_>, cx: &App) -> AnyElement {
    let IconButtonSpec {
        id,
        icon: icon_name,
        aria_label,
        command,
        enabled,
        on_command,
    } = spec;
    let foreground = cx.theme().foreground;
    let background = foreground.alpha(style::MENU_ICON_BUTTON_BG_ALPHA);
    let hover_bg = foreground.alpha(style::MENU_ICON_BUTTON_HOVER_ALPHA);
    let mut button = Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(background)
                .foreground(foreground)
                .hover(hover_bg)
                .hover_foreground(foreground)
                .active(hover_bg),
        )
        .flex_shrink_0()
        .justify_center()
        .size(rems(style::MENU_ICON_BUTTON_SIZE_REMS))
        .p_0()
        .rounded(px(style::MENU_ROW_RADIUS_REMS * crate::theme::REM_BASE_PX))
        .border_1()
        .border_color(foreground.alpha(style::MENU_ICON_BUTTON_BORDER_ALPHA))
        .accessibility_label(aria_label.clone())
        .tooltip(aria_label)
        .child(menu_icon(icon_name, foreground));
    if enabled {
        let handler = on_command.clone();
        button = button.on_click(move |_, window, cx| handler(command.clone(), window, cx));
    } else {
        button = button.disabled(true).opacity(style::MENU_DISABLED_OPACITY);
    }
    button.into_any_element()
}

fn action_row(spec: ActionRowSpec<'_>, children: Vec<AnyElement>, cx: &App) -> AnyElement {
    let ActionRowSpec {
        id,
        aria_label,
        command,
        selected,
        toggle,
        enabled,
        on_command,
    } = spec;
    let foreground = cx.theme().foreground;
    let primary = cx.theme().primary;
    let ink = if selected { primary } else { foreground };
    let rest = if selected {
        primary.alpha(style::MENU_SELECTED_ALPHA)
    } else {
        cx.theme().transparent
    };
    let hover_bg = if selected {
        primary.alpha(style::MENU_SELECTED_HOVER_ALPHA)
    } else {
        foreground.alpha(style::MENU_HOVER_ALPHA)
    };
    let mut row = Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(rest)
                .foreground(ink)
                .hover(hover_bg)
                .hover_foreground(ink)
                .active(if selected { rest } else { hover_bg }),
        )
        .w_full()
        .min_w_0()
        .h_auto()
        .min_h(rems(style::MENU_ROW_MIN_HEIGHT_REMS))
        .flex_shrink_0()
        .justify_start()
        .p(rems(style::MENU_ROW_PADDING_REMS))
        .rounded(px(style::MENU_ROW_RADIUS_REMS * crate::theme::REM_BASE_PX))
        .text_size(rems(style::MENU_TEXT_REMS))
        .text_color(ink)
        .when(toggle, |this| this.toggled(selected))
        .accessibility_label(aria_label)
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(rems(style::MENU_ROW_GAP_REMS))
                .children(children),
        );
    if enabled {
        let handler = on_command.clone();
        row = row.on_click(move |_, window, cx| handler(command.clone(), window, cx));
    } else {
        row = row.disabled(true).opacity(style::MENU_DISABLED_OPACITY);
    }
    row.into_any_element()
}

fn static_row(
    id: impl Into<ElementId>,
    aria_label: impl Into<gpui_kit::SharedString>,
    children: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    h_flex()
        .id(id.into())
        .role(Role::Note)
        .aria_label(aria_label)
        .w_full()
        .min_w_0()
        .min_h(rems(style::MENU_ROW_MIN_HEIGHT_REMS))
        .flex_shrink_0()
        .gap(rems(style::MENU_ROW_GAP_REMS))
        .p(rems(style::MENU_ROW_PADDING_REMS))
        .rounded(rems(style::MENU_ROW_RADIUS_REMS))
        .text_size(rems(style::MENU_TEXT_REMS))
        .text_color(cx.theme().foreground)
        .children(children)
        .test_support()
        .into_any_element()
}

fn section_label(label: &'static str, cx: &App) -> AnyElement {
    div()
        .flex_shrink_0()
        .pt(rems(style::MENU_SECTION_TOP_REMS))
        .pb(rems(style::MENU_SECTION_BOTTOM_REMS))
        .px(rems(style::MENU_SECTION_SIDE_REMS))
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .font_semibold()
        .text_color(cx.theme().muted_foreground)
        .child(label)
        .into_any_element()
}

fn separator(cx: &App) -> AnyElement {
    div()
        .flex_shrink_0()
        .h(rems(style::MENU_SEPARATOR_HEIGHT_REMS))
        .my(rems(style::MENU_SEPARATOR_VERTICAL_REMS))
        .mx(rems(style::MENU_SEPARATOR_SIDE_REMS))
        .bg(cx.theme().border)
        .into_any_element()
}

fn menu_icon(icon: IconName, color: Hsla) -> AnyElement {
    Icon::new(icon)
        .size_4()
        .text_color(color)
        .into_any_element()
}

fn row_label_text(
    label: impl Into<gpui_kit::SharedString>,
    selected: bool,
    cx: &App,
) -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .line_clamp(1)
        .text_color(if selected {
            cx.theme().primary
        } else {
            cx.theme().foreground
        })
        .child(label.into())
        .into_any_element()
}

fn value_text(
    id: impl Into<ElementId>,
    value: impl Into<gpui_kit::SharedString>,
    selected: bool,
    cx: &App,
) -> AnyElement {
    let value = value.into();
    div()
        .id(id.into())
        .role(Role::Label)
        .aria_label(value.clone())
        .flex_shrink_0()
        .whitespace_nowrap()
        .text_size(rems(style::MENU_VALUE_TEXT_REMS))
        .font_semibold()
        .text_color(if selected {
            cx.theme().primary
        } else {
            cx.theme().muted_foreground
        })
        .child(value)
        .test_support()
        .into_any_element()
}

fn pill(id: &'static str, on: bool, cx: &App) -> AnyElement {
    let color = if on {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let background = if on {
        cx.theme().primary.alpha(style::MENU_PILL_SELECTED_ALPHA)
    } else {
        cx.theme().foreground.alpha(style::MENU_PILL_ALPHA)
    };
    h_flex()
        .id(id)
        .role(Role::Label)
        .aria_label(if on { "On" } else { "Off" })
        .flex_shrink_0()
        .justify_center()
        .min_w(rems(style::MENU_PILL_MIN_WIDTH_REMS))
        .h(rems(style::MENU_PILL_HEIGHT_REMS))
        .px(rems(0.5))
        .rounded_full()
        .bg(background)
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .font_semibold()
        .text_color(color)
        .child(if on { "On" } else { "Off" })
        .test_support()
        .into_any_element()
}

fn letter_badge(letter: &'static str, selected: bool, cx: &App) -> AnyElement {
    h_flex()
        .flex_shrink_0()
        .justify_center()
        .size(rems(style::MENU_LETTER_SIZE_REMS))
        .rounded(rems(style::MENU_LETTER_RADIUS_REMS))
        .bg(cx.theme().foreground.alpha(style::MENU_PILL_ALPHA))
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .font_bold()
        .text_color(if selected {
            cx.theme().primary
        } else {
            cx.theme().muted_foreground
        })
        .child(letter)
        .into_any_element()
}

fn tracks_panel(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    placement: MenuPlacement,
    cx: &App,
) -> AnyElement {
    let mut children = vec![
        panel_header(
            HeaderSpec {
                title: "Audio & subtitles",
                icon: IconName::Captions,
                meta: None,
                close_id: "player-tracks-close",
                close_label: "Close audio & subtitles",
                on_command,
            },
            cx,
        ),
        section_label("Audio", cx),
        tracks_audio_row(model, on_command, cx),
    ];
    for track in &model.audio_tracks {
        children.push(audio_track_row(track, model, on_command, cx));
    }
    children.extend(tracks_audio_detail_rows(model, on_command, cx));
    children.extend([separator(cx), section_label("Subtitles", cx)]);
    children.extend(tracks_subtitle_rows(model, on_command, cx));
    children.push(separator(cx));
    if model.subtitle_search_available {
        children.push(tracks_find_subtitles_row(model, on_command, cx));
    }
    children.push(tracks_load_row(model, on_command, cx));
    if let Some(note) = model.subtitle_search_note.as_deref() {
        children.push(subtitle_search_note_row(note, cx));
    }
    panel_root(
        "player-tracks-panel",
        "Audio & subtitles",
        placement,
        children,
        cx,
    )
}

fn tracks_audio_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let Some(label) = model.audio_label.as_deref() else {
        let children = vec![
            menu_icon(IconName::AudioLines, cx.theme().muted_foreground),
            row_label_text("Default audio track", false, cx),
            menu_icon(IconName::Check, cx.theme().primary),
        ];
        return static_row("player-audio-default", "Default audio track", children, cx);
    };
    let children = vec![
        menu_icon(IconName::AudioLines, cx.theme().muted_foreground),
        row_label_text("Audio track", false, cx),
        value_text("player-audio-track-value", label.to_string(), false, cx),
        menu_icon(IconName::ChevronRight, cx.theme().muted_foreground),
    ];
    action_row(
        ActionRowSpec {
            id: "player-cycle-audio-track".into(),
            aria_label: "Audio track".to_string(),
            command: PlayerCommand::CycleAudioTrack,
            selected: false,
            toggle: false,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn audio_track_row(
    track: &PlayerMenuAudioTrack,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let selected = track.selected;
    let icon_color = if selected {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let mut children = vec![
        menu_icon(IconName::AudioLines, icon_color),
        v_flex()
            .flex_1()
            .min_w_0()
            .gap(rems(style::MENU_FOOTNOTE_GAP_REMS))
            .child(
                div()
                    .line_clamp(1)
                    .text_color(if selected {
                        cx.theme().primary
                    } else {
                        cx.theme().foreground
                    })
                    .child(track.label.clone())
                    .into_any_element(),
            )
            .child(
                div()
                    .line_clamp(1)
                    .text_size(rems(style::MENU_SMALL_TEXT_REMS))
                    .text_color(cx.theme().muted_foreground)
                    .child(track.detail.clone())
                    .into_any_element(),
            )
            .into_any_element(),
    ];
    if selected {
        children.push(menu_icon(IconName::Check, cx.theme().primary));
    }
    action_row(
        ActionRowSpec {
            id: format!("player-audio-track-{}", track.id.0).into(),
            aria_label: track.aria_label(),
            command: PlayerCommand::SelectAudioTrack(track.index),
            selected,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn tracks_audio_detail_rows(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    if model.audio_delay_available {
        rows.push(audio_delay_row(model, on_command, cx));
    }
    if model.audio_device_available {
        rows.push(audio_device_row(model, on_command, cx));
        if model.audio_device_picker_open {
            if let Some(message) = model.audio_device_message.as_deref() {
                rows.push(audio_device_message_row(message, cx));
            }
            for option in &model.audio_device_options {
                rows.push(audio_device_option_row(option, model, on_command, cx));
            }
        }
    }
    if model.volume_ceiling_available {
        rows.push(audio_cycle_row(
            AudioCycleSpec {
                id: "player-audio-volume-ceiling",
                label: "Volume ceiling",
                aria_label: "Volume ceiling",
                value_id: "player-audio-volume-ceiling-value",
                value: &model.volume_ceiling_label,
                icon: IconName::Volume2,
                command: PlayerCommand::CycleVolumeCeiling,
            },
            model,
            on_command,
            cx,
        ));
    }
    if model.replay_gain_available {
        rows.push(audio_cycle_row(
            AudioCycleSpec {
                id: "player-audio-replay-gain",
                label: "ReplayGain",
                aria_label: "ReplayGain",
                value_id: "player-audio-replay-gain-value",
                value: &model.replay_gain_label,
                icon: IconName::SlidersHorizontal,
                command: PlayerCommand::CycleReplayGain,
            },
            model,
            on_command,
            cx,
        ));
    }
    if model.channel_layout_available {
        rows.push(audio_cycle_row(
            AudioCycleSpec {
                id: "player-audio-channels",
                label: "Channels",
                aria_label: "Audio channels",
                value_id: "player-audio-channels-value",
                value: &model.channel_layout_label,
                icon: IconName::SlidersHorizontal,
                command: PlayerCommand::CycleAudioChannels,
            },
            model,
            on_command,
            cx,
        ));
    }
    if model.passthrough_available {
        rows.push(audio_cycle_row(
            AudioCycleSpec {
                id: "player-audio-passthrough",
                label: "Passthrough",
                aria_label: "Audio passthrough",
                value_id: "player-audio-passthrough-value",
                value: &model.passthrough_label,
                icon: IconName::AudioLines,
                command: PlayerCommand::CycleAudioPassthrough,
            },
            model,
            on_command,
            cx,
        ));
    }
    if model.external_audio_available {
        rows.push(load_audio_row(model, on_command, cx));
    }
    if let Some(note) = model.audio_note.as_deref() {
        rows.push(audio_note_row(note, cx));
    }
    rows
}

fn audio_delay_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let value = div()
        .id("player-audio-delay-value")
        .role(Role::Label)
        .aria_label(model.audio_delay_label.clone())
        .flex_shrink_0()
        .min_w(rems(style::MENU_DELAY_VALUE_MIN_WIDTH_REMS))
        .text_center()
        .text_size(rems(style::MENU_VALUE_TEXT_REMS))
        .font_semibold()
        .text_color(cx.theme().muted_foreground)
        .child(model.audio_delay_label.clone())
        .test_support()
        .into_any_element();
    let earlier = icon_button(
        IconButtonSpec {
            id: "player-audio-delay-earlier".into(),
            icon: IconName::Minus,
            aria_label: AUDIO_EARLIER_LABEL.to_string(),
            command: PlayerCommand::AdjustAudioDelay(-AUDIO_DELAY_STEP_SECS),
            enabled: !model.audio_delay_earlier_disabled,
            on_command,
        },
        cx,
    );
    let later = icon_button(
        IconButtonSpec {
            id: "player-audio-delay-later".into(),
            icon: IconName::Plus,
            aria_label: AUDIO_LATER_LABEL.to_string(),
            command: PlayerCommand::AdjustAudioDelay(AUDIO_DELAY_STEP_SECS),
            enabled: !model.audio_delay_later_disabled,
            on_command,
        },
        cx,
    );
    let children = vec![
        row_label_text("Audio delay", false, cx),
        value,
        earlier,
        later,
    ];
    static_row("player-audio-delay", "Audio delay", children, cx)
}

fn audio_device_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let selected = model.audio_device_picker_open;
    let icon_color = if selected {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let children = vec![
        menu_icon(IconName::Volume2, icon_color),
        row_label_text("Output device", selected, cx),
        value_text(
            "player-audio-device-value",
            model.audio_device_label.clone(),
            selected,
            cx,
        ),
        menu_icon(IconName::ChevronRight, cx.theme().muted_foreground),
    ];
    action_row(
        ActionRowSpec {
            id: "player-audio-device".into(),
            aria_label: "Output device".to_string(),
            command: PlayerCommand::ToggleAudioDevicePicker,
            selected,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn audio_device_message_row(message: &str, cx: &App) -> AnyElement {
    let children = vec![
        menu_icon(IconName::VolumeX, cx.theme().muted_foreground),
        div()
            .flex_1()
            .min_w_0()
            .text_color(cx.theme().muted_foreground)
            .child(message.to_string())
            .into_any_element(),
    ];
    static_row("player-audio-device-message", message, children, cx)
}

fn audio_device_option_row(
    option: &PlayerMenuAudioDevice,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let selected = option.selected;
    let icon_color = if selected {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let mut children = vec![
        menu_icon(IconName::Volume2, icon_color),
        row_label_text(option.label.clone(), selected, cx),
    ];
    if selected {
        children.push(menu_icon(IconName::Check, cx.theme().primary));
    }
    let id = match &option.selection {
        AudioOutputDeviceSelection::Auto => "player-audio-device-auto".to_string(),
        AudioOutputDeviceSelection::Named(name) => {
            format!("player-audio-device-{name}")
        }
    };
    action_row(
        ActionRowSpec {
            id: id.into(),
            aria_label: format!("Output device {}", option.label),
            command: PlayerCommand::SelectAudioDevice(option.selection.clone()),
            selected,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

struct AudioCycleSpec<'a> {
    id: &'static str,
    label: &'static str,
    aria_label: &'static str,
    value_id: &'static str,
    value: &'a str,
    icon: IconName,
    command: PlayerCommand,
}

fn audio_cycle_row(
    spec: AudioCycleSpec<'_>,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let AudioCycleSpec {
        id,
        label,
        aria_label,
        value_id,
        value,
        icon,
        command,
    } = spec;
    let children = vec![
        menu_icon(icon, cx.theme().muted_foreground),
        row_label_text(label, false, cx),
        value_text(value_id, value.to_string(), false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: id.into(),
            aria_label: aria_label.to_string(),
            command,
            selected: false,
            toggle: false,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn load_audio_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let children = vec![
        menu_icon(IconName::FolderOpen, cx.theme().muted_foreground),
        v_flex()
            .flex_1()
            .min_w_0()
            .gap(rems(style::MENU_FOOTNOTE_GAP_REMS))
            .child(
                div()
                    .line_clamp(1)
                    .text_color(cx.theme().foreground)
                    .child("Load audio file…"),
            )
            .child(
                div()
                    .line_clamp(1)
                    .text_size(rems(style::MENU_SMALL_TEXT_REMS))
                    .text_color(cx.theme().muted_foreground)
                    .child("MP3, AAC, FLAC, AC3, or DTS"),
            )
            .into_any_element(),
    ];
    action_row(
        ActionRowSpec {
            id: "player-load-audio".into(),
            aria_label: "Load audio file".to_string(),
            command: PlayerCommand::PickAudioFile,
            selected: false,
            toggle: false,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn audio_note_row(note: &str, cx: &App) -> AnyElement {
    div()
        .id("player-audio-note")
        .role(Role::Note)
        .aria_label(note.to_string())
        .flex_shrink_0()
        .mt(rems(style::MENU_NOTE_TOP_REMS))
        .mx(rems(style::MENU_NOTE_SIDE_REMS))
        .px(rems(style::MENU_NOTE_PADDING_X_REMS))
        .py(rems(style::MENU_NOTE_PADDING_Y_REMS))
        .rounded(rems(style::MENU_ROW_RADIUS_REMS))
        .bg(cx.theme().danger.alpha(style::MENU_DANGER_ALPHA))
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .text_color(cx.theme().danger)
        .child(note.to_string())
        .test_support()
        .into_any_element()
}

fn tracks_subtitle_rows(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> Vec<AnyElement> {
    if model.subtitle_tracks.is_empty() && !model.subtitle_available {
        let children = vec![
            menu_icon(IconName::CaptionsOff, cx.theme().muted_foreground),
            div()
                .flex_1()
                .min_w_0()
                .line_clamp(1)
                .text_color(cx.theme().muted_foreground)
                .child("No subtitles for this video.")
                .into_any_element(),
        ];
        let mut rows = vec![static_row(
            "player-subtitles-unavailable",
            "No subtitles for this video.",
            children,
            cx,
        )];
        if let Some(note) = model.subtitle_note.as_deref() {
            rows.push(subtitle_note_row(note, cx));
        }
        return rows;
    }
    let mut rows = Vec::new();
    if !model.subtitle_tracks.is_empty() {
        rows.push(subtitle_off_row(model, on_command, cx));
        for track in &model.subtitle_tracks {
            rows.push(subtitle_track_row(track, model, on_command, cx));
        }
    }
    rows.push(subtitles_toggle_row(model, on_command, cx));
    rows.push(subtitle_delay_row(model, on_command, cx));
    rows.push(subtitle_size_row(model, on_command, cx));
    rows.push(section_label("Subtitle style", cx));
    rows.extend(subtitle_style_rows(model, on_command, cx));
    if !model.secondary_subtitle_tracks.is_empty() {
        rows.push(section_label("Second subtitle", cx));
        rows.push(secondary_subtitle_off_row(model, on_command, cx));
        for track in &model.secondary_subtitle_tracks {
            rows.push(secondary_subtitle_track_row(track, model, on_command, cx));
        }
    }
    if let Some(note) = model.subtitle_note.as_deref() {
        rows.push(subtitle_note_row(note, cx));
    }
    rows
}

fn subtitle_off_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let selected = model.subtitle_off_selected;
    let icon_color = if selected {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let mut children = vec![
        menu_icon(IconName::CaptionsOff, icon_color),
        row_label_text("Off", selected, cx),
    ];
    if selected {
        children.push(menu_icon(IconName::Check, cx.theme().primary));
    }
    action_row(
        ActionRowSpec {
            id: "player-subtitle-off".into(),
            aria_label: "Subtitles off".to_string(),
            command: PlayerCommand::SelectSubtitleTrack(None),
            selected,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn subtitle_track_row_content(track: &PlayerMenuSubtitleTrack, cx: &App) -> Vec<AnyElement> {
    let selected = track.selected;
    let icon_color = if selected {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let mut children = vec![
        menu_icon(IconName::Captions, icon_color),
        v_flex()
            .flex_1()
            .min_w_0()
            .gap(rems(style::MENU_FOOTNOTE_GAP_REMS))
            .child(
                div()
                    .line_clamp(1)
                    .text_color(if selected {
                        cx.theme().primary
                    } else {
                        cx.theme().foreground
                    })
                    .child(track.label.clone())
                    .into_any_element(),
            )
            .child(
                div()
                    .line_clamp(1)
                    .text_size(rems(style::MENU_SMALL_TEXT_REMS))
                    .text_color(cx.theme().muted_foreground)
                    .child(track.detail.clone())
                    .into_any_element(),
            )
            .into_any_element(),
    ];
    if selected {
        children.push(menu_icon(IconName::Check, cx.theme().primary));
    }
    children
}

fn subtitle_track_aria_label(track: &PlayerMenuSubtitleTrack) -> String {
    if track.detail.is_empty() {
        track.label.clone()
    } else {
        format!("{} · {}", track.label, track.detail)
    }
}

fn subtitle_track_row(
    track: &PlayerMenuSubtitleTrack,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    action_row(
        ActionRowSpec {
            id: format!("player-subtitle-track-{}", track.id.0).into(),
            aria_label: subtitle_track_aria_label(track),
            command: PlayerCommand::SelectSubtitleTrack(Some(track.id)),
            selected: track.selected,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        subtitle_track_row_content(track, cx),
        cx,
    )
}

fn secondary_subtitle_off_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let selected = model.secondary_subtitle_off_selected;
    let icon_color = if selected {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let mut children = vec![
        menu_icon(IconName::CaptionsOff, icon_color),
        row_label_text("Off", selected, cx),
    ];
    if selected {
        children.push(menu_icon(IconName::Check, cx.theme().primary));
    }
    action_row(
        ActionRowSpec {
            id: "player-secondary-subtitle-off".into(),
            aria_label: "Second subtitle off".to_string(),
            command: PlayerCommand::SelectSecondarySubtitleTrack(None),
            selected,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn secondary_subtitle_track_row(
    track: &PlayerMenuSubtitleTrack,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let aria_label = format!("Second subtitle {}", subtitle_track_aria_label(track));
    action_row(
        ActionRowSpec {
            id: format!("player-secondary-subtitle-track-{}", track.id.0).into(),
            aria_label,
            command: PlayerCommand::SelectSecondarySubtitleTrack(Some(track.id)),
            selected: track.selected,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        subtitle_track_row_content(track, cx),
        cx,
    )
}

fn subtitles_toggle_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let enabled = model.subtitles_enabled;
    let aria_label = if enabled {
        "Subtitles on"
    } else {
        "Subtitles off"
    };
    let icon_color = if enabled {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let children = vec![
        menu_icon(IconName::Captions, icon_color),
        row_label_text("Subtitles", enabled, cx),
        pill("player-subtitles-state", enabled, cx),
    ];
    action_row(
        ActionRowSpec {
            id: "player-toggle-subtitles".into(),
            aria_label: aria_label.to_string(),
            command: PlayerCommand::ToggleSubtitles,
            selected: enabled,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn subtitle_delay_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let offset_value = div()
        .id("player-sub-offset-value")
        .role(Role::Label)
        .aria_label(model.subtitle_offset_label.clone())
        .flex_shrink_0()
        .min_w(rems(style::MENU_DELAY_VALUE_MIN_WIDTH_REMS))
        .text_center()
        .text_size(rems(style::MENU_VALUE_TEXT_REMS))
        .font_semibold()
        .text_color(cx.theme().muted_foreground)
        .child(model.subtitle_offset_label.clone())
        .test_support()
        .into_any_element();
    let earlier = icon_button(
        IconButtonSpec {
            id: "player-sub-offset-earlier".into(),
            icon: IconName::Minus,
            aria_label: SUBTITLE_EARLIER_LABEL.to_string(),
            command: PlayerCommand::AdjustSubtitleOffset(-SUBTITLE_OFFSET_STEP_SECS),
            enabled: !model.subtitle_offset_earlier_disabled,
            on_command,
        },
        cx,
    );
    let later = icon_button(
        IconButtonSpec {
            id: "player-sub-offset-later".into(),
            icon: IconName::Plus,
            aria_label: SUBTITLE_LATER_LABEL.to_string(),
            command: PlayerCommand::AdjustSubtitleOffset(SUBTITLE_OFFSET_STEP_SECS),
            enabled: !model.subtitle_offset_later_disabled,
            on_command,
        },
        cx,
    );
    let children = vec![
        row_label_text("Subtitle delay", false, cx),
        offset_value,
        earlier,
        later,
    ];
    static_row("player-subtitle-delay", "Subtitle delay", children, cx)
}

fn subtitle_size_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let children = vec![
        menu_icon(IconName::Type, cx.theme().muted_foreground),
        row_label_text("Text size", false, cx),
        value_text(
            "player-sub-size-value",
            model.subtitle_size_label.clone(),
            false,
            cx,
        ),
    ];
    action_row(
        ActionRowSpec {
            id: "player-sub-size".into(),
            aria_label: "Subtitle size".to_string(),
            command: PlayerCommand::CycleSubtitleSize,
            selected: false,
            toggle: false,
            enabled: model.can_embed && model.subtitles_enabled,
            on_command,
        },
        children,
        cx,
    )
}

struct StyleRowSpec<'a> {
    id: &'static str,
    label: &'static str,
    aria_label: &'static str,
    value_id: &'static str,
    value: &'a str,
    icon: IconName,
    command: PlayerCommand,
    enabled: bool,
}

fn subtitle_style_row(spec: StyleRowSpec<'_>, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let StyleRowSpec {
        id,
        label,
        aria_label,
        value_id,
        value,
        icon,
        command,
        enabled,
    } = spec;
    let children = vec![
        menu_icon(icon, cx.theme().muted_foreground),
        row_label_text(label, false, cx),
        value_text(value_id, value.to_string(), false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: id.into(),
            aria_label: aria_label.to_string(),
            command,
            selected: false,
            toggle: false,
            enabled,
            on_command,
        },
        children,
        cx,
    )
}

fn subtitle_style_rows(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> Vec<AnyElement> {
    let enabled = model.can_embed && model.subtitles_enabled;
    let specs = [
        (
            "player-sub-text-color",
            "Text color",
            "Subtitle text color",
            "player-sub-text-color-value",
            model.subtitle_text_color_label.as_str(),
            IconName::Type,
            PlayerCommand::CycleSubtitleTextColor,
        ),
        (
            "player-sub-background",
            "Background",
            "Subtitle background",
            "player-sub-background-value",
            model.subtitle_background_label.as_str(),
            IconName::Type,
            PlayerCommand::CycleSubtitleBackground,
        ),
        (
            "player-sub-position",
            "Position",
            "Subtitle position",
            "player-sub-position-value",
            model.subtitle_position_label.as_str(),
            IconName::SlidersHorizontal,
            PlayerCommand::CycleSubtitlePosition,
        ),
        (
            "player-sub-outline",
            "Outline",
            "Subtitle outline",
            "player-sub-outline-value",
            model.subtitle_outline_label.as_str(),
            IconName::SlidersHorizontal,
            PlayerCommand::CycleSubtitleOutline,
        ),
        (
            "player-sub-shadow",
            "Shadow",
            "Subtitle shadow",
            "player-sub-shadow-value",
            model.subtitle_shadow_label.as_str(),
            IconName::SlidersHorizontal,
            PlayerCommand::CycleSubtitleShadow,
        ),
        (
            "player-sub-ass-override",
            "ASS override",
            "Subtitle ASS override",
            "player-sub-ass-override-value",
            model.subtitle_ass_override_label.as_str(),
            IconName::Type,
            PlayerCommand::CycleSubtitleAssOverride,
        ),
    ];
    let mut rows: Vec<AnyElement> = specs
        .into_iter()
        .map(|(id, label, aria_label, value_id, value, icon, command)| {
            subtitle_style_row(
                StyleRowSpec {
                    id,
                    label,
                    aria_label,
                    value_id,
                    value,
                    icon,
                    command,
                    enabled,
                },
                on_command,
                cx,
            )
        })
        .collect();
    let reset_children = vec![
        menu_icon(IconName::SlidersHorizontal, cx.theme().muted_foreground),
        row_label_text("Reset style", false, cx),
    ];
    rows.push(action_row(
        ActionRowSpec {
            id: "player-sub-style-reset".into(),
            aria_label: "Reset subtitle style".to_string(),
            command: PlayerCommand::ResetSubtitleStyle,
            selected: false,
            toggle: false,
            enabled: enabled && model.subtitle_style_reset_enabled,
            on_command,
        },
        reset_children,
        cx,
    ));
    rows
}

fn subtitle_note_row(note: &str, cx: &App) -> AnyElement {
    div()
        .id("player-subtitle-note")
        .role(Role::Note)
        .aria_label(note.to_string())
        .flex_shrink_0()
        .mt(rems(style::MENU_NOTE_TOP_REMS))
        .mx(rems(style::MENU_NOTE_SIDE_REMS))
        .px(rems(style::MENU_NOTE_PADDING_X_REMS))
        .py(rems(style::MENU_NOTE_PADDING_Y_REMS))
        .rounded(rems(style::MENU_ROW_RADIUS_REMS))
        .bg(cx.theme().danger.alpha(style::MENU_DANGER_ALPHA))
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .text_color(cx.theme().danger)
        .child(note.to_string())
        .test_support()
        .into_any_element()
}

fn tracks_find_subtitles_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let children = vec![
        menu_icon(IconName::Search, cx.theme().muted_foreground),
        v_flex()
            .flex_1()
            .min_w_0()
            .gap(rems(style::MENU_FOOTNOTE_GAP_REMS))
            .child(
                div()
                    .line_clamp(1)
                    .text_color(cx.theme().foreground)
                    .child(FIND_SUBTITLES_ROW_LABEL),
            )
            .child(
                div()
                    .line_clamp(1)
                    .text_size(rems(style::MENU_SMALL_TEXT_REMS))
                    .text_color(cx.theme().muted_foreground)
                    .child("Search OpenSubtitles"),
            )
            .into_any_element(),
    ];
    action_row(
        ActionRowSpec {
            id: "player-find-subtitles".into(),
            aria_label: FIND_SUBTITLES_LABEL.to_string(),
            command: PlayerCommand::OpenSubtitleSearch,
            selected: false,
            toggle: false,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn subtitle_search_note_row(note: &str, cx: &App) -> AnyElement {
    div()
        .id("player-subtitle-search-note")
        .role(Role::Note)
        .aria_label(note.to_string())
        .flex_shrink_0()
        .mt(rems(style::MENU_NOTE_TOP_REMS))
        .mx(rems(style::MENU_NOTE_SIDE_REMS))
        .px(rems(style::MENU_NOTE_PADDING_X_REMS))
        .py(rems(style::MENU_NOTE_PADDING_Y_REMS))
        .rounded(rems(style::MENU_ROW_RADIUS_REMS))
        .bg(cx.theme().primary.alpha(style::MENU_SELECTED_ALPHA))
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .text_color(cx.theme().primary)
        .child(note.to_string())
        .test_support()
        .into_any_element()
}

#[derive(Clone, Copy)]
enum SubtitleSearchMessageTone {
    Status,
    Error,
}

fn subtitle_search_message_box(
    id: &'static str,
    message: &str,
    tone: SubtitleSearchMessageTone,
    cx: &App,
) -> AnyElement {
    let (role, background, text_color) = match tone {
        SubtitleSearchMessageTone::Status => (
            Role::Status,
            cx.theme().primary.alpha(style::MENU_SELECTED_ALPHA),
            cx.theme().primary,
        ),
        SubtitleSearchMessageTone::Error => (
            Role::Note,
            cx.theme().danger.alpha(style::MENU_DANGER_ALPHA),
            cx.theme().danger,
        ),
    };
    div()
        .id(id)
        .role(role)
        .aria_label(message.to_string())
        .flex_shrink_0()
        .mt(rems(style::MENU_NOTE_TOP_REMS))
        .mx(rems(style::MENU_NOTE_SIDE_REMS))
        .px(rems(style::MENU_NOTE_PADDING_X_REMS))
        .py(rems(style::MENU_NOTE_PADDING_Y_REMS))
        .rounded(rems(style::MENU_ROW_RADIUS_REMS))
        .bg(background)
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .text_color(text_color)
        .child(message.to_string())
        .test_support()
        .into_any_element()
}

fn exact_match_badge(id: ElementId, cx: &App) -> AnyElement {
    h_flex()
        .id(id)
        .role(Role::Label)
        .aria_label("Exact match")
        .flex_shrink_0()
        .justify_center()
        .px(rems(0.5))
        .py(rems(0.125))
        .rounded_full()
        .bg(cx.theme().primary.alpha(style::MENU_PILL_SELECTED_ALPHA))
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .font_semibold()
        .text_color(cx.theme().primary)
        .child("Exact")
        .test_support()
        .into_any_element()
}

#[expect(
    clippy::too_many_lines,
    reason = "the search panel renders every phase and its accessible rows in one place"
)]
fn subtitle_search_panel(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    placement: MenuPlacement,
    inputs: Option<&SubtitleSearchInputs>,
    cx: &App,
) -> AnyElement {
    let mut children = vec![
        panel_header(
            HeaderSpec {
                title: SUBTITLE_SEARCH_PANEL_LABEL,
                icon: IconName::Search,
                meta: None,
                close_id: "player-subtitle-search-close",
                close_label: SUBTITLE_SEARCH_CLOSE_LABEL,
                on_command,
            },
            cx,
        ),
        subtitle_search_action_row(
            "player-subtitle-search-back",
            SUBTITLE_SEARCH_BACK_LABEL,
            SUBTITLE_SEARCH_BACK_LABEL,
            IconName::ArrowLeft,
            PlayerCommand::CloseSubtitleSearch,
            model.can_embed,
            on_command,
            cx,
        ),
    ];
    let phase = model.subtitle_search_phase;
    if matches!(phase, SubtitleSearchPhaseKind::KeyMissing) {
        let message = model.subtitle_search_message();
        children.push(subtitle_search_message_box(
            "player-subtitle-search-key-missing",
            message,
            SubtitleSearchMessageTone::Status,
            cx,
        ));
        children.push(subtitle_search_action_row(
            "player-subtitle-search-settings",
            SUBTITLE_SEARCH_SETTINGS_LABEL,
            SUBTITLE_SEARCH_SETTINGS_LABEL,
            IconName::SlidersHorizontal,
            PlayerCommand::OpenSubtitleSettings,
            model.can_embed,
            on_command,
            cx,
        ));
        return panel_root(
            "player-subtitle-search-panel",
            SUBTITLE_SEARCH_PANEL_LABEL,
            placement,
            children,
            cx,
        );
    }
    if let Some(inputs) = inputs {
        children.extend(subtitle_search_form(model, inputs, cx));
    }
    match phase {
        SubtitleSearchPhaseKind::Idle => {
            children.push(subtitle_search_action_row(
                "player-subtitle-search-submit",
                "Search OpenSubtitles",
                SUBTITLE_SEARCH_SUBMIT_LABEL,
                IconName::Search,
                PlayerCommand::RunSubtitleSearch,
                model.can_embed,
                on_command,
                cx,
            ));
            children.push(subtitle_search_hint_row(cx));
        }
        SubtitleSearchPhaseKind::Searching => {
            let message = model.subtitle_search_message();
            children.push(subtitle_search_message_box(
                "player-subtitle-search-status",
                message,
                SubtitleSearchMessageTone::Status,
                cx,
            ));
            children.push(subtitle_search_action_row(
                "player-subtitle-search-cancel",
                "Cancel subtitle search",
                SUBTITLE_SEARCH_CANCEL_LABEL,
                IconName::X,
                PlayerCommand::CancelSubtitleSearch,
                true,
                on_command,
                cx,
            ));
        }
        SubtitleSearchPhaseKind::Results => {
            children.push(section_label("Results", cx));
            for (index, result) in model.subtitle_search_results.iter().enumerate() {
                children.push(subtitle_search_result_row(
                    index, result, model, on_command, cx,
                ));
            }
            children.push(subtitle_search_action_row(
                "player-subtitle-search-submit",
                "Search OpenSubtitles",
                SUBTITLE_SEARCH_SUBMIT_LABEL,
                IconName::Search,
                PlayerCommand::RunSubtitleSearch,
                model.can_embed,
                on_command,
                cx,
            ));
        }
        SubtitleSearchPhaseKind::Empty => {
            let message = model.subtitle_search_message();
            children.push(subtitle_search_message_box(
                "player-subtitle-search-status",
                message,
                SubtitleSearchMessageTone::Status,
                cx,
            ));
            children.push(subtitle_search_action_row(
                "player-subtitle-search-retry",
                "Retry subtitle search",
                SUBTITLE_SEARCH_RETRY_LABEL,
                IconName::RotateCw,
                PlayerCommand::RunSubtitleSearch,
                model.can_embed,
                on_command,
                cx,
            ));
        }
        SubtitleSearchPhaseKind::Downloading => {
            let message = model.subtitle_search_message();
            children.push(subtitle_search_message_box(
                "player-subtitle-search-status",
                message,
                SubtitleSearchMessageTone::Status,
                cx,
            ));
            children.push(subtitle_search_action_row(
                "player-subtitle-search-cancel",
                "Cancel subtitle download",
                SUBTITLE_SEARCH_CANCEL_LABEL,
                IconName::X,
                PlayerCommand::CancelSubtitleSearch,
                true,
                on_command,
                cx,
            ));
        }
        SubtitleSearchPhaseKind::Failed => {
            let message = model.subtitle_search_message();
            children.push(subtitle_search_message_box(
                "player-subtitle-search-status",
                message,
                SubtitleSearchMessageTone::Error,
                cx,
            ));
            children.push(subtitle_search_action_row(
                "player-subtitle-search-retry",
                "Retry subtitle search",
                SUBTITLE_SEARCH_RETRY_LABEL,
                IconName::RotateCw,
                PlayerCommand::RunSubtitleSearch,
                model.can_embed,
                on_command,
                cx,
            ));
        }
        SubtitleSearchPhaseKind::KeyMissing => {}
    }
    panel_root(
        "player-subtitle-search-panel",
        SUBTITLE_SEARCH_PANEL_LABEL,
        placement,
        children,
        cx,
    )
}

fn subtitle_search_form(
    model: &PlayerMenuModel,
    inputs: &SubtitleSearchInputs,
    cx: &App,
) -> Vec<AnyElement> {
    let busy = matches!(
        model.subtitle_search_phase,
        SubtitleSearchPhaseKind::Searching | SubtitleSearchPhaseKind::Downloading
    );
    let field_label = |label: &'static str| {
        div()
            .text_size(rems(style::MENU_SMALL_TEXT_REMS))
            .font_semibold()
            .text_color(cx.theme().muted_foreground)
            .child(label)
    };
    vec![
        v_flex()
            .flex_shrink_0()
            .w_full()
            .min_w_0()
            .gap(rems(style::MENU_FOOTNOTE_GAP_REMS))
            .px(rems(style::MENU_SECTION_SIDE_REMS))
            .pt(rems(style::MENU_SECTION_TOP_REMS))
            .child(field_label("Title"))
            .child(
                Input::new(&inputs.title)
                    .id("player-subtitle-search-title")
                    .aria_label("Subtitle search title")
                    .disabled(busy),
            )
            .child(field_label("Language"))
            .child(
                Input::new(&inputs.language)
                    .id("player-subtitle-search-language")
                    .aria_label("Subtitle search language")
                    .disabled(busy),
            )
            .into_any_element(),
    ]
}

fn subtitle_search_hint_row(cx: &App) -> AnyElement {
    div()
        .id("player-subtitle-search-hint")
        .role(Role::Note)
        .aria_label(SUBTITLE_SEARCH_IDLE_HINT)
        .flex_shrink_0()
        .mt(rems(style::MENU_NOTE_TOP_REMS))
        .mx(rems(style::MENU_NOTE_SIDE_REMS))
        .px(rems(style::MENU_NOTE_PADDING_X_REMS))
        .py(rems(style::MENU_NOTE_PADDING_Y_REMS))
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .text_color(cx.theme().muted_foreground)
        .child(SUBTITLE_SEARCH_IDLE_HINT)
        .test_support()
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "private row helper threads the shared action-row spec fields from static call sites"
)]
fn subtitle_search_action_row(
    id: &'static str,
    aria_label: &'static str,
    label: &'static str,
    icon: IconName,
    command: PlayerCommand,
    enabled: bool,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let children = vec![
        menu_icon(icon, cx.theme().muted_foreground),
        row_label_text(label, false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: id.into(),
            aria_label: aria_label.to_string(),
            command,
            selected: false,
            toggle: false,
            enabled,
            on_command,
        },
        children,
        cx,
    )
}

fn subtitle_search_result_row(
    index: usize,
    result: &PlayerMenuSubtitleSearchResult,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let accent = result.exact_match;
    let mut children = vec![
        menu_icon(
            if accent {
                IconName::Check
            } else {
                IconName::Download
            },
            if accent {
                cx.theme().primary
            } else {
                cx.theme().muted_foreground
            },
        ),
        v_flex()
            .flex_1()
            .min_w_0()
            .gap(rems(style::MENU_FOOTNOTE_GAP_REMS))
            .child(
                div()
                    .line_clamp(1)
                    .text_color(if accent {
                        cx.theme().primary
                    } else {
                        cx.theme().foreground
                    })
                    .child(result.file_name.clone())
                    .into_any_element(),
            )
            .child(
                div()
                    .line_clamp(1)
                    .text_size(rems(style::MENU_SMALL_TEXT_REMS))
                    .text_color(cx.theme().muted_foreground)
                    .child(subtitle_search_result_detail(result))
                    .into_any_element(),
            )
            .into_any_element(),
    ];
    if result.exact_match {
        children.push(exact_match_badge(
            format!("player-subtitle-search-exact-{}", result.file_id).into(),
            cx,
        ));
    }
    action_row(
        ActionRowSpec {
            id: format!("player-subtitle-search-result-{}", result.file_id).into(),
            aria_label: subtitle_search_result_aria_label(result),
            command: PlayerCommand::SubtitleSearchResult(index),
            selected: result.exact_match,
            toggle: false,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn tracks_load_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let children = vec![
        menu_icon(IconName::FolderOpen, cx.theme().muted_foreground),
        v_flex()
            .flex_1()
            .min_w_0()
            .gap(rems(style::MENU_FOOTNOTE_GAP_REMS))
            .child(
                div()
                    .line_clamp(1)
                    .text_color(cx.theme().foreground)
                    .child("Load subtitle file…"),
            )
            .child(
                div()
                    .line_clamp(1)
                    .text_size(rems(style::MENU_SMALL_TEXT_REMS))
                    .text_color(cx.theme().muted_foreground)
                    .child("SRT, VTT, ASS, SSA, or SUB"),
            )
            .into_any_element(),
    ];
    action_row(
        ActionRowSpec {
            id: "player-load-subtitle".into(),
            aria_label: "Load subtitle file".to_string(),
            command: PlayerCommand::PickSubtitleFile,
            selected: false,
            toggle: false,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn options_panel(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    placement: MenuPlacement,
    cx: &App,
) -> AnyElement {
    let mut children = vec![
        panel_header(
            HeaderSpec {
                title: "Playback options",
                icon: IconName::SlidersHorizontal,
                meta: None,
                close_id: "player-options-close",
                close_label: "Close playback options",
                on_command,
            },
            cx,
        ),
        section_label("A–B loop", cx),
        loop_marker_row(model, on_command, LoopMarker::A, cx),
        loop_marker_row(model, on_command, LoopMarker::B, cx),
        loop_clear_row(model, on_command, cx),
        loop_status_box(model, cx),
    ];
    if model.sleep_timer_available {
        children.push(separator(cx));
        children.push(section_label("Sleep timer", cx));
        children.push(sleep_timer_action_row(model, on_command, cx));
        for choice in &model.sleep_timer_choices {
            children.push(sleep_timer_choice_row(choice, model, on_command, cx));
        }
        children.push(sleep_timer_clear_row(model, on_command, cx));
        children.push(sleep_timer_status_box(model, cx));
    }
    if model.can_embed && !model.speed_presets.is_empty() {
        children.push(separator(cx));
        children.push(section_label("Speed", cx));
        for preset in &model.speed_presets {
            children.push(speed_preset_row(preset, model, on_command, cx));
        }
        if model.repeat_file_available {
            children.push(repeat_file_row(model, on_command, cx));
        }
    }
    let show_transport = model.frame_step_available
        || model.chapter_navigation_available
        || model.go_to_time_available;
    if show_transport {
        children.push(separator(cx));
        children.push(section_label("Transport", cx));
        if model.frame_step_available {
            children.push(frame_step_row(
                model,
                on_command,
                FrameStepDirection::Back,
                cx,
            ));
            children.push(frame_step_row(
                model,
                on_command,
                FrameStepDirection::Forward,
                cx,
            ));
        }
        if model.chapter_navigation_available {
            children.push(chapter_nav_row(model, on_command, ChapterNav::Previous, cx));
            children.push(chapter_nav_row(model, on_command, ChapterNav::Next, cx));
        }
        if model.go_to_time_available {
            children.push(goto_time_row(model, on_command, cx));
        }
        if model.shuttle_available {
            children.push(transport_hint_row(cx));
        }
    }
    let has_capture_controls =
        model.screenshot_available || model.clipboard_available || model.recording_available;
    if has_capture_controls || model.capture_note.is_some() {
        children.push(separator(cx));
        children.push(section_label("Capture", cx));
        if model.screenshot_available {
            children.push(capture_screenshot_row(model, on_command, cx));
        }
        if model.clipboard_available {
            children.push(capture_clipboard_row(model, on_command, cx));
        }
        if model.recording_available {
            children.push(capture_recording_row(model, on_command, cx));
        }
        if let Some(note) = model.capture_note.as_deref() {
            children.push(capture_menu_note_row(note, model.capture_note_error, cx));
        }
    }
    panel_root(
        "player-options-panel",
        "Playback options",
        placement,
        children,
        cx,
    )
}

fn speed_preset_row(
    preset: &PlayerMenuSpeedPreset,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let mut children = vec![
        menu_icon(IconName::Gauge, cx.theme().muted_foreground),
        row_label_text(preset.label.clone(), preset.selected, cx),
    ];
    if preset.selected {
        children.push(menu_icon(IconName::Check, cx.theme().primary));
    }
    action_row(
        ActionRowSpec {
            id: format!("player-speed-{}", preset.slug).into(),
            aria_label: preset.aria_label.clone(),
            command: PlayerCommand::SetSpeed(preset.speed),
            selected: preset.selected,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn repeat_file_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let selected = model.repeat_file;
    let mut children = vec![
        menu_icon(
            if selected {
                IconName::Repeat
            } else {
                IconName::RepeatOff
            },
            if selected {
                cx.theme().primary
            } else {
                cx.theme().muted_foreground
            },
        ),
        row_label_text("Repeat file", selected, cx),
        value_text(
            "player-repeat-file-value",
            model.repeat_file_label.clone(),
            selected,
            cx,
        ),
    ];
    if selected {
        children.push(menu_icon(IconName::Check, cx.theme().primary));
    }
    action_row(
        ActionRowSpec {
            id: "player-repeat-file".into(),
            aria_label: format!("Repeat file {}", model.repeat_file_label),
            command: PlayerCommand::ToggleRepeatFile,
            selected,
            toggle: true,
            enabled: model.can_embed && model.repeat_file_available,
            on_command,
        },
        children,
        cx,
    )
}

fn frame_step_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    direction: FrameStepDirection,
    cx: &App,
) -> AnyElement {
    let (id, label, aria_label, icon) = match direction {
        FrameStepDirection::Back => (
            "player-frame-back",
            "Frame back",
            "Previous frame",
            IconName::SkipBack,
        ),
        FrameStepDirection::Forward => (
            "player-frame-forward",
            "Frame forward",
            "Next frame",
            IconName::SkipForward,
        ),
    };
    let children = vec![
        menu_icon(icon, cx.theme().muted_foreground),
        row_label_text(label, false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: id.into(),
            aria_label: aria_label.to_string(),
            command: PlayerCommand::FrameStep(direction),
            selected: false,
            toggle: false,
            enabled: model.can_embed && model.frame_step_available,
            on_command,
        },
        children,
        cx,
    )
}

enum ChapterNav {
    Previous,
    Next,
}

fn chapter_nav_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    nav: ChapterNav,
    cx: &App,
) -> AnyElement {
    let (id, label, aria_label, icon, disabled, command) = match nav {
        ChapterNav::Previous => (
            "player-chapter-prev",
            "Previous chapter",
            "Previous chapter",
            IconName::ChevronLeft,
            model.prev_chapter_disabled,
            PlayerCommand::PrevChapter,
        ),
        ChapterNav::Next => (
            "player-chapter-next",
            "Next chapter",
            "Next chapter",
            IconName::ChevronRight,
            model.next_chapter_disabled,
            PlayerCommand::NextChapter,
        ),
    };
    let children = vec![
        menu_icon(icon, cx.theme().muted_foreground),
        row_label_text(label, false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: id.into(),
            aria_label: aria_label.to_string(),
            command,
            selected: false,
            toggle: false,
            enabled: model.can_embed && model.chapter_navigation_available && !disabled,
            on_command,
        },
        children,
        cx,
    )
}

fn goto_time_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let children = vec![
        menu_icon(IconName::Clock, cx.theme().muted_foreground),
        row_label_text("Go to time…", false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: "player-open-goto-time".into(),
            aria_label: "Go to time".to_string(),
            command: PlayerCommand::OpenGoToTime,
            selected: false,
            toggle: false,
            enabled: model.can_embed && model.go_to_time_available,
            on_command,
        },
        children,
        cx,
    )
}

fn transport_hint_row(cx: &App) -> AnyElement {
    div()
        .id("player-transport-hint")
        .role(Role::Note)
        .aria_label("J slower, K pause and normal speed, L faster; Shift+Left or Shift+Right frames; Page Up or Page Down chapters; Shift+B adds a bookmark")
        .flex_shrink_0()
        .mt(rems(style::MENU_NOTE_TOP_REMS))
        .mx(rems(style::MENU_NOTE_SIDE_REMS))
        .px(rems(style::MENU_NOTE_PADDING_X_REMS))
        .py(rems(style::MENU_NOTE_PADDING_Y_REMS))
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .text_color(cx.theme().muted_foreground)
        .line_clamp(3)
        .child("J slower · K pause & 1× · L faster · Shift+←/→ frames · PgUp/PgDn chapters · Shift+B bookmark")
        .test_support()
        .into_any_element()
}

fn capture_screenshot_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let children = vec![
        menu_icon(IconName::Camera, cx.theme().muted_foreground),
        row_label_text("Save screenshot", false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: "player-save-screenshot".into(),
            aria_label: "Save screenshot".to_string(),
            command: PlayerCommand::TakeScreenshot,
            selected: false,
            toggle: false,
            enabled: model.screenshot_available,
            on_command,
        },
        children,
        cx,
    )
}

fn capture_clipboard_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let children = vec![
        menu_icon(IconName::Copy, cx.theme().muted_foreground),
        row_label_text("Copy frame", false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: "player-copy-frame".into(),
            aria_label: "Copy frame to clipboard".to_string(),
            command: PlayerCommand::CopyFrame,
            selected: false,
            toggle: false,
            enabled: model.clipboard_available,
            on_command,
        },
        children,
        cx,
    )
}

fn capture_recording_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let active = model.recording_active;
    let icon_color = if active {
        cx.theme().danger
    } else {
        cx.theme().muted_foreground
    };
    let mut children = vec![
        menu_icon(
            if active {
                IconName::Square
            } else {
                IconName::Circle
            },
            icon_color,
        ),
        row_label_text(model.recording_toggle_label.clone(), active, cx),
    ];
    if let Some(label) = model.recording_label.as_deref() {
        children.push(value_text(
            "player-recording-status",
            label.to_string(),
            active,
            cx,
        ));
    }
    action_row(
        ActionRowSpec {
            id: "player-menu-toggle-recording".into(),
            aria_label: model.recording_toggle_label.clone(),
            command: PlayerCommand::ToggleRecording,
            selected: active,
            toggle: true,
            enabled: model.recording_can_toggle,
            on_command,
        },
        children,
        cx,
    )
}

fn capture_menu_note_row(note: &str, is_error: bool, cx: &App) -> AnyElement {
    let (role, background, text_color) = if is_error {
        (
            Role::Note,
            cx.theme().danger.alpha(style::MENU_DANGER_ALPHA),
            cx.theme().danger,
        )
    } else {
        (
            Role::Status,
            cx.theme().primary.alpha(style::MENU_SELECTED_ALPHA),
            cx.theme().primary,
        )
    };
    div()
        .id("player-capture-menu-note")
        .role(role)
        .aria_label(note.to_string())
        .flex_shrink_0()
        .mt(rems(style::MENU_NOTE_TOP_REMS))
        .mx(rems(style::MENU_NOTE_SIDE_REMS))
        .px(rems(style::MENU_NOTE_PADDING_X_REMS))
        .py(rems(style::MENU_NOTE_PADDING_Y_REMS))
        .rounded(rems(style::MENU_ROW_RADIUS_REMS))
        .bg(background)
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .text_color(text_color)
        .child(note.to_string())
        .test_support()
        .into_any_element()
}

fn loop_marker_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    marker: LoopMarker,
    cx: &App,
) -> AnyElement {
    let (id, letter, label, aria_label, value_id, value, selected, command) = match marker {
        LoopMarker::A => (
            "player-loop-set-a",
            "A",
            "Set A",
            "Set loop A",
            "player-loop-a-value",
            model.loop_a_label.clone(),
            model.loop_a.is_some(),
            PlayerCommand::SetLoopA,
        ),
        LoopMarker::B => (
            "player-loop-set-b",
            "B",
            "Set B",
            "Set loop B",
            "player-loop-b-value",
            model.loop_b_label.clone(),
            model.loop_b.is_some(),
            PlayerCommand::SetLoopB,
        ),
    };
    let mut children = vec![
        letter_badge(letter, selected, cx),
        row_label_text(label, selected, cx),
    ];
    if let Some(value) = value {
        children.push(value_text(value_id, value, selected, cx));
    }
    if selected {
        children.push(menu_icon(IconName::Check, cx.theme().primary));
    }
    action_row(
        ActionRowSpec {
            id: id.into(),
            aria_label: aria_label.to_string(),
            command,
            selected,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn loop_clear_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let children = vec![
        menu_icon(IconName::X, cx.theme().muted_foreground),
        row_label_text("Clear loop", false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: "player-loop-clear".into(),
            aria_label: "Clear loop".to_string(),
            command: PlayerCommand::ClearLoop,
            selected: false,
            toggle: false,
            enabled: model.can_embed && (model.loop_a.is_some() || model.loop_b.is_some()),
            on_command,
        },
        children,
        cx,
    )
}

fn loop_status_box(model: &PlayerMenuModel, cx: &App) -> AnyElement {
    let active = model.loop_status.is_some();
    let text = model
        .loop_status
        .clone()
        .unwrap_or_else(|| "Set A, then B, to repeat a section.".to_string());
    let text_color = if active {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    div()
        .id("player-loop-status")
        .role(Role::Status)
        .aria_label(text.clone())
        .flex_shrink_0()
        .mt(rems(style::MENU_NOTE_TOP_REMS))
        .mx(rems(style::MENU_NOTE_SIDE_REMS))
        .px(rems(style::MENU_NOTE_PADDING_X_REMS))
        .py(rems(style::MENU_NOTE_PADDING_Y_REMS))
        .rounded(rems(style::MENU_ROW_RADIUS_REMS))
        .when(active, |this| {
            this.bg(cx.theme().primary.alpha(style::MENU_SELECTED_ALPHA))
        })
        .when(active, gpui_kit::base::StyledExt::font_semibold)
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .text_color(text_color)
        .child(text)
        .test_support()
        .into_any_element()
}

fn sleep_timer_action_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let children = vec![
        menu_icon(IconName::AlarmClock, cx.theme().muted_foreground),
        row_label_text("When timer ends", false, cx),
        value_text(
            "player-sleep-timer-action-value",
            model.sleep_timer_action_label.clone(),
            false,
            cx,
        ),
    ];
    action_row(
        ActionRowSpec {
            id: "player-sleep-timer-action".into(),
            aria_label: format!("Sleep timer action {}", model.sleep_timer_action_label),
            command: PlayerCommand::CycleSleepTimerAction,
            selected: false,
            toggle: false,
            enabled: model.can_embed && model.sleep_timer_available,
            on_command,
        },
        children,
        cx,
    )
}

fn sleep_timer_choice_row(
    choice: &PlayerMenuSleepTimerChoice,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let selected = choice.selected;
    let mut children = vec![
        menu_icon(
            IconName::AlarmClock,
            if selected {
                cx.theme().primary
            } else {
                cx.theme().muted_foreground
            },
        ),
        row_label_text(choice.label.clone(), selected, cx),
    ];
    if selected {
        children.push(menu_icon(IconName::Check, cx.theme().primary));
    }
    action_row(
        ActionRowSpec {
            id: format!("player-sleep-timer-{}", choice.slug).into(),
            aria_label: choice.aria_label.clone(),
            command: PlayerCommand::SetSleepTimer(choice.choice),
            selected,
            toggle: true,
            enabled: model.can_embed && model.sleep_timer_available,
            on_command,
        },
        children,
        cx,
    )
}

fn sleep_timer_clear_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let children = vec![
        menu_icon(IconName::X, cx.theme().muted_foreground),
        row_label_text("Clear timer", false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: "player-sleep-timer-clear".into(),
            aria_label: "Clear sleep timer".to_string(),
            command: PlayerCommand::ClearSleepTimer,
            selected: false,
            toggle: false,
            enabled: model.can_embed
                && model.sleep_timer_available
                && model.sleep_timer_clear_enabled,
            on_command,
        },
        children,
        cx,
    )
}

fn sleep_timer_status_box(model: &PlayerMenuModel, cx: &App) -> AnyElement {
    let active = model.sleep_timer_active;
    let text = model.sleep_timer_status.clone();
    let text_color = if active {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    div()
        .id("player-sleep-timer-status")
        .role(Role::Status)
        .aria_label(text.clone())
        .flex_shrink_0()
        .mt(rems(style::MENU_NOTE_TOP_REMS))
        .mx(rems(style::MENU_NOTE_SIDE_REMS))
        .px(rems(style::MENU_NOTE_PADDING_X_REMS))
        .py(rems(style::MENU_NOTE_PADDING_Y_REMS))
        .rounded(rems(style::MENU_ROW_RADIUS_REMS))
        .when(active, |this| {
            this.bg(cx.theme().primary.alpha(style::MENU_SELECTED_ALPHA))
        })
        .when(active, gpui_kit::base::StyledExt::font_semibold)
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .text_color(text_color)
        .child(text)
        .test_support()
        .into_any_element()
}

fn bookmarks_panel(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    placement: MenuPlacement,
    cx: &App,
) -> AnyElement {
    let count = model.bookmarks.len();
    let suffix = if count == 1 { "bookmark" } else { "bookmarks" };
    let meta = format!("{count} {suffix}");
    let mut children = vec![
        panel_header(
            HeaderSpec {
                title: "Bookmarks",
                icon: IconName::Bookmark,
                meta: Some(("player-bookmarks-count", meta)),
                close_id: "player-bookmarks-close",
                close_label: "Close bookmarks",
                on_command,
            },
            cx,
        ),
        bookmark_add_row(model, on_command, cx),
    ];
    if let Some(note) = model.bookmark_note.as_deref() {
        children.push(bookmark_note_row(note, cx));
    }
    if model.bookmarks.is_empty() {
        let empty_text = if model.bookmark_source_available {
            "No bookmarks for this video."
        } else {
            "No source to bookmark."
        };
        let empty_children = vec![
            menu_icon(IconName::Bookmark, cx.theme().muted_foreground),
            div()
                .flex_1()
                .min_w_0()
                .line_clamp(2)
                .text_color(cx.theme().muted_foreground)
                .child(empty_text)
                .into_any_element(),
        ];
        children.push(static_row(
            "player-bookmarks-empty",
            empty_text,
            empty_children,
            cx,
        ));
    } else {
        for bookmark in &model.bookmarks {
            children.push(bookmark_row(bookmark, model, on_command, cx));
        }
    }
    children.push(bookmarks_hint_row(model, cx));
    panel_root(
        "player-bookmarks-panel",
        "Bookmarks",
        placement,
        children,
        cx,
    )
}

fn bookmark_add_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let children = vec![
        menu_icon(IconName::BookmarkPlus, cx.theme().muted_foreground),
        row_label_text("Add bookmark", false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: "player-bookmark-add".into(),
            aria_label: model.bookmark_add_aria_label.clone(),
            command: PlayerCommand::AddBookmark,
            selected: false,
            toggle: false,
            enabled: model.can_embed
                && model.bookmarks_panel_available
                && model.bookmark_source_available,
            on_command,
        },
        children,
        cx,
    )
}

fn bookmark_row(
    bookmark: &PlayerMenuBookmark,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let jump_children = vec![
        div()
            .flex_shrink_0()
            .min_w(rems(style::MENU_CHAPTER_TIME_MIN_WIDTH_REMS))
            .whitespace_nowrap()
            .text_size(rems(style::MENU_VALUE_TEXT_REMS))
            .font_semibold()
            .text_color(cx.theme().muted_foreground)
            .child(bookmark.time_label.clone())
            .into_any_element(),
        div()
            .flex_1()
            .min_w_0()
            .line_clamp(1)
            .text_color(cx.theme().foreground)
            .child(bookmark.label.clone())
            .into_any_element(),
    ];
    let jump = action_row(
        ActionRowSpec {
            id: format!("player-bookmark-{}", bookmark.index).into(),
            aria_label: bookmark.aria_label.clone(),
            command: PlayerCommand::JumpBookmark(bookmark.index),
            selected: false,
            toggle: false,
            enabled: model.can_embed,
            on_command,
        },
        jump_children,
        cx,
    );
    let remove = icon_button(
        IconButtonSpec {
            id: format!("player-bookmark-remove-{}", bookmark.index).into(),
            icon: IconName::Trash,
            aria_label: bookmark.remove_aria_label(),
            command: PlayerCommand::RemoveBookmark(bookmark.index),
            enabled: model.can_embed,
            on_command,
        },
        cx,
    );
    h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap(rems(style::MENU_FOOTNOTE_GAP_REMS))
        .child(div().flex_1().min_w_0().child(jump))
        .child(remove)
        .into_any_element()
}

fn bookmark_note_row(note: &str, cx: &App) -> AnyElement {
    div()
        .id("player-bookmarks-note")
        .role(Role::Note)
        .aria_label(note.to_string())
        .flex_shrink_0()
        .mt(rems(style::MENU_NOTE_TOP_REMS))
        .mx(rems(style::MENU_NOTE_SIDE_REMS))
        .px(rems(style::MENU_NOTE_PADDING_X_REMS))
        .py(rems(style::MENU_NOTE_PADDING_Y_REMS))
        .rounded(rems(style::MENU_ROW_RADIUS_REMS))
        .bg(cx.theme().primary.alpha(style::MENU_SELECTED_ALPHA))
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .text_color(cx.theme().primary)
        .child(note.to_string())
        .test_support()
        .into_any_element()
}

fn bookmarks_hint_row(model: &PlayerMenuModel, cx: &App) -> AnyElement {
    let hint = if model.bookmark_source_available {
        "Press Shift+B or choose Add bookmark to save the current position."
    } else {
        "Start playback to add bookmarks."
    };
    div()
        .id("player-bookmarks-hint")
        .role(Role::Note)
        .aria_label(hint.to_string())
        .flex_shrink_0()
        .mt(rems(style::MENU_NOTE_TOP_REMS))
        .mx(rems(style::MENU_NOTE_SIDE_REMS))
        .px(rems(style::MENU_NOTE_PADDING_X_REMS))
        .py(rems(style::MENU_NOTE_PADDING_Y_REMS))
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .text_color(cx.theme().muted_foreground)
        .line_clamp(3)
        .child(hint)
        .test_support()
        .into_any_element()
}

fn chapters_panel(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    placement: MenuPlacement,
    cx: &App,
) -> AnyElement {
    let count = model.chapters.len();
    let suffix = if count == 1 { "chapter" } else { "chapters" };
    let meta = format!("{count} {suffix}");
    let mut children = vec![panel_header(
        HeaderSpec {
            title: "Chapters",
            icon: IconName::List,
            meta: Some(("player-chapters-count", meta)),
            close_id: "player-chapters-close",
            close_label: "Close chapters",
            on_command,
        },
        cx,
    )];
    if model.chapters.is_empty() {
        let empty_children = vec![
            div()
                .flex_1()
                .min_w_0()
                .line_clamp(1)
                .text_color(cx.theme().muted_foreground)
                .child("No chapters available.")
                .into_any_element(),
        ];
        children.push(static_row(
            "player-chapters-empty",
            "No chapters available.",
            empty_children,
            cx,
        ));
    } else {
        for (index, chapter) in model.chapters.iter().enumerate() {
            children.push(chapter_row(index, chapter, model, on_command, cx));
        }
    }
    panel_root("player-chapter-list", "Chapters", placement, children, cx)
}

fn chapter_row(
    index: usize,
    chapter: &PlayerMenuChapter,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let current = model.current_chapter == Some(index);
    let time_label = format_clock(chapter.start_secs);
    let aria_label = format!("{time_label} {}", chapter.title);
    let time_color = if current {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let mut children = vec![
        div()
            .flex_shrink_0()
            .min_w(rems(style::MENU_CHAPTER_TIME_MIN_WIDTH_REMS))
            .whitespace_nowrap()
            .text_size(rems(style::MENU_VALUE_TEXT_REMS))
            .font_semibold()
            .text_color(time_color)
            .child(time_label)
            .into_any_element(),
        div()
            .flex_1()
            .min_w_0()
            .line_clamp(1)
            .when(current, gpui_kit::base::StyledExt::font_semibold)
            .text_color(if current {
                cx.theme().primary
            } else {
                cx.theme().foreground
            })
            .child(chapter.title.clone())
            .into_any_element(),
    ];
    if current {
        children.push(menu_icon(IconName::Check, cx.theme().primary));
    }
    action_row(
        ActionRowSpec {
            id: format!("player-chapter-{index}").into(),
            aria_label,
            command: PlayerCommand::SeekTo(chapter.start_secs),
            selected: current,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

struct VideoChoiceSpec<'a> {
    id: &'static str,
    label: &'static str,
    aria_label: &'static str,
    value_id: &'static str,
    value: &'a str,
    selected: bool,
    icon: IconName,
    command: PlayerCommand,
}

fn video_choice_row(
    spec: VideoChoiceSpec<'_>,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let VideoChoiceSpec {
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
        menu_icon(icon, cx.theme().muted_foreground),
        row_label_text(label, selected, cx),
        value_text(value_id, value.to_string(), selected, cx),
    ];
    action_row(
        ActionRowSpec {
            id: id.into(),
            aria_label: aria_label.to_string(),
            command,
            selected,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

struct VideoStepSpec<'a> {
    row_id: &'static str,
    label: &'static str,
    aria_label: &'static str,
    value_id: &'static str,
    value: &'a str,
    decrement_id: &'static str,
    decrement_label: String,
    increment_id: &'static str,
    increment_label: String,
    icon: IconName,
    control: VideoAdjustControl,
    step: f32,
}

fn video_step_row(
    spec: VideoStepSpec<'_>,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let VideoStepSpec {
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
    } = spec;
    let children = vec![
        menu_icon(icon, cx.theme().muted_foreground),
        row_label_text(label, false, cx),
        value_text(value_id, value.to_string(), false, cx),
        icon_button(
            IconButtonSpec {
                id: decrement_id.into(),
                icon: IconName::Minus,
                aria_label: decrement_label,
                command: PlayerCommand::AdjustVideo(control, -step),
                enabled: model.can_embed,
                on_command,
            },
            cx,
        ),
        icon_button(
            IconButtonSpec {
                id: increment_id.into(),
                icon: IconName::Plus,
                aria_label: increment_label,
                command: PlayerCommand::AdjustVideo(control, step),
                enabled: model.can_embed,
                on_command,
            },
            cx,
        ),
    ];
    static_row(row_id, aria_label.to_string(), children, cx)
}

#[expect(
    clippy::too_many_lines,
    reason = "video panel composes every adjustment section, notes, and reset row in one declarative builder"
)]
fn video_panel(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    placement: MenuPlacement,
    filter_input: Option<&gpui_kit::Entity<gpui_kit::component::input::InputState>>,
    cx: &App,
) -> AnyElement {
    let mut children = vec![panel_header(
        HeaderSpec {
            title: "Video adjustments",
            icon: IconName::Clapperboard,
            meta: None,
            close_id: "player-video-close",
            close_label: "Close video adjustments",
            on_command,
        },
        cx,
    )];
    let Some(video) = model.video.as_ref() else {
        children.push(static_row(
            "player-video-unavailable",
            "Video adjustments are not available.",
            vec![
                menu_icon(IconName::Clapperboard, cx.theme().muted_foreground),
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(cx.theme().muted_foreground)
                    .child("Video adjustments are not available.")
                    .into_any_element(),
            ],
            cx,
        ));
        return panel_root(
            "player-video-panel",
            "Video adjustments",
            placement,
            children,
            cx,
        );
    };
    children.push(section_label("Framing", cx));
    children.push(video_choice_row(
        VideoChoiceSpec {
            id: "player-video-aspect",
            label: "Aspect ratio",
            aria_label: "Aspect ratio",
            value_id: "player-video-aspect-value",
            value: &video.aspect_label,
            selected: video.aspect_selected,
            icon: IconName::MonitorPlay,
            command: PlayerCommand::CycleVideoAspect,
        },
        model,
        on_command,
        cx,
    ));
    children.push(video_choice_row(
        VideoChoiceSpec {
            id: "player-video-crop",
            label: "Crop",
            aria_label: "Crop",
            value_id: "player-video-crop-value",
            value: &video.crop_label,
            selected: video.crop_selected,
            icon: IconName::Square,
            command: PlayerCommand::CycleVideoCrop,
        },
        model,
        on_command,
        cx,
    ));
    children.push(video_choice_row(
        VideoChoiceSpec {
            id: "player-video-zoom",
            label: "Zoom",
            aria_label: "Zoom",
            value_id: "player-video-zoom-value",
            value: &video.zoom_label,
            selected: video.zoom_selected,
            icon: IconName::Maximize,
            command: PlayerCommand::CycleVideoZoom,
        },
        model,
        on_command,
        cx,
    ));
    children.push(video_choice_row(
        VideoChoiceSpec {
            id: "player-video-rotation",
            label: "Rotate",
            aria_label: "Rotate",
            value_id: "player-video-rotation-value",
            value: &video.rotation_label,
            selected: video.rotation_selected,
            icon: IconName::RotateCw,
            command: PlayerCommand::CycleVideoRotation,
        },
        model,
        on_command,
        cx,
    ));
    children.push(video_choice_row(
        VideoChoiceSpec {
            id: "player-video-flip",
            label: "Flip / mirror",
            aria_label: "Flip or mirror",
            value_id: "player-video-flip-value",
            value: &video.flip_label,
            selected: video.flip_selected,
            icon: IconName::SlidersHorizontal,
            command: PlayerCommand::CycleVideoFlip,
        },
        model,
        on_command,
        cx,
    ));
    children.push(section_label("Pan", cx));
    children.push(video_step_row(
        VideoStepSpec {
            row_id: "player-video-pan-x",
            label: "Pan X",
            aria_label: "Pan X",
            value_id: "player-video-pan-x-value",
            value: &video.pan_x_label,
            decrement_id: "player-video-pan-x-decrement",
            decrement_label: "Pan left".to_string(),
            increment_id: "player-video-pan-x-increment",
            increment_label: "Pan right".to_string(),
            icon: IconName::SlidersHorizontal,
            control: VideoAdjustControl::PanX,
            step: VIDEO_PAN_STEP,
        },
        model,
        on_command,
        cx,
    ));
    children.push(video_step_row(
        VideoStepSpec {
            row_id: "player-video-pan-y",
            label: "Pan Y",
            aria_label: "Pan Y",
            value_id: "player-video-pan-y-value",
            value: &video.pan_y_label,
            decrement_id: "player-video-pan-y-decrement",
            decrement_label: "Pan up".to_string(),
            increment_id: "player-video-pan-y-increment",
            increment_label: "Pan down".to_string(),
            icon: IconName::SlidersHorizontal,
            control: VideoAdjustControl::PanY,
            step: VIDEO_PAN_STEP,
        },
        model,
        on_command,
        cx,
    ));
    children.push(section_label("Deinterlace & scaling", cx));
    children.push(video_choice_row(
        VideoChoiceSpec {
            id: "player-video-deinterlace",
            label: "Deinterlace",
            aria_label: "Deinterlace",
            value_id: "player-video-deinterlace-value",
            value: &video.deinterlace_label,
            selected: video.deinterlace_selected,
            icon: IconName::SlidersHorizontal,
            command: PlayerCommand::CycleVideoDeinterlace,
        },
        model,
        on_command,
        cx,
    ));
    let high_quality_children = vec![
        menu_icon(IconName::Maximize, cx.theme().muted_foreground),
        row_label_text("High-quality scaling", video.high_quality_scaling, cx),
        value_text(
            "player-video-high-quality-value",
            video.high_quality_label.clone(),
            video.high_quality_scaling,
            cx,
        ),
    ];
    children.push(action_row(
        ActionRowSpec {
            id: "player-video-high-quality".into(),
            aria_label: "High-quality scaling".to_string(),
            command: PlayerCommand::ToggleVideoHighQualityScaling,
            selected: video.high_quality_scaling,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        high_quality_children,
        cx,
    ));
    children.push(section_label("Color", cx));
    for spec in video_color_rows(video) {
        children.push(video_step_row(spec, model, on_command, cx));
    }
    children.push(section_label("Custom filters", cx));
    if let Some(input) = filter_input {
        children.push(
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
                        .child("FFmpeg filters"),
                )
                .child(
                    Input::new(input)
                        .id("player-video-filters-input")
                        .aria_label("Custom video filters"),
                )
                .into_any_element(),
        );
    }
    let apply_children = vec![
        menu_icon(IconName::Check, cx.theme().muted_foreground),
        row_label_text("Apply custom filters", false, cx),
    ];
    children.push(action_row(
        ActionRowSpec {
            id: "player-video-filters-apply".into(),
            aria_label: "Apply custom video filters".to_string(),
            command: PlayerCommand::ApplyVideoCustomFilters,
            selected: false,
            toggle: false,
            enabled: model.can_embed,
            on_command,
        },
        apply_children,
        cx,
    ));
    if !video.custom_filters.is_empty() {
        children.push(video_note_box(
            "player-video-filters-current",
            &format!("Applied: {}", video.custom_filters),
            cx,
        ));
    }
    if !video.custom_filters_valid {
        children.push(video_note_box(
            "player-video-filters-invalid",
            CUSTOM_VIDEO_FILTERS_INVALID_NOTE,
            cx,
        ));
    }
    if let Some(note) = video.note.as_deref() {
        children.push(video_note_box("player-video-note", note, cx));
    }
    children.push(separator(cx));
    let reset_children = vec![
        menu_icon(IconName::RotateCcw, cx.theme().muted_foreground),
        row_label_text("Reset all", false, cx),
    ];
    children.push(action_row(
        ActionRowSpec {
            id: "player-video-reset".into(),
            aria_label: "Reset all video adjustments".to_string(),
            command: PlayerCommand::ResetVideoAdjustments,
            selected: false,
            toggle: false,
            enabled: model.can_embed && video.reset_enabled,
            on_command,
        },
        reset_children,
        cx,
    ));
    panel_root(
        "player-video-panel",
        "Video adjustments",
        placement,
        children,
        cx,
    )
}

fn video_color_rows(video: &PlayerMenuVideo) -> [VideoStepSpec<'_>; 5] {
    [
        VideoStepSpec {
            row_id: "player-video-brightness",
            label: "Brightness",
            aria_label: "Brightness",
            value_id: "player-video-brightness-value",
            value: &video.brightness_label,
            decrement_id: "player-video-brightness-decrement",
            decrement_label: "Decrease brightness".to_string(),
            increment_id: "player-video-brightness-increment",
            increment_label: "Increase brightness".to_string(),
            icon: IconName::Type,
            control: VideoAdjustControl::Brightness,
            step: VIDEO_BRIGHTNESS_STEP,
        },
        VideoStepSpec {
            row_id: "player-video-contrast",
            label: "Contrast",
            aria_label: "Contrast",
            value_id: "player-video-contrast-value",
            value: &video.contrast_label,
            decrement_id: "player-video-contrast-decrement",
            decrement_label: "Decrease contrast".to_string(),
            increment_id: "player-video-contrast-increment",
            increment_label: "Increase contrast".to_string(),
            icon: IconName::Type,
            control: VideoAdjustControl::Contrast,
            step: VIDEO_CONTRAST_STEP,
        },
        VideoStepSpec {
            row_id: "player-video-saturation",
            label: "Saturation",
            aria_label: "Saturation",
            value_id: "player-video-saturation-value",
            value: &video.saturation_label,
            decrement_id: "player-video-saturation-decrement",
            decrement_label: "Decrease saturation".to_string(),
            increment_id: "player-video-saturation-increment",
            increment_label: "Increase saturation".to_string(),
            icon: IconName::Type,
            control: VideoAdjustControl::Saturation,
            step: VIDEO_SATURATION_STEP,
        },
        VideoStepSpec {
            row_id: "player-video-gamma",
            label: "Gamma",
            aria_label: "Gamma",
            value_id: "player-video-gamma-value",
            value: &video.gamma_label,
            decrement_id: "player-video-gamma-decrement",
            decrement_label: "Decrease gamma".to_string(),
            increment_id: "player-video-gamma-increment",
            increment_label: "Increase gamma".to_string(),
            icon: IconName::Type,
            control: VideoAdjustControl::Gamma,
            step: VIDEO_GAMMA_STEP,
        },
        VideoStepSpec {
            row_id: "player-video-hue",
            label: "Hue",
            aria_label: "Hue",
            value_id: "player-video-hue-value",
            value: &video.hue_label,
            decrement_id: "player-video-hue-decrement",
            decrement_label: "Decrease hue".to_string(),
            increment_id: "player-video-hue-increment",
            increment_label: "Increase hue".to_string(),
            icon: IconName::Type,
            control: VideoAdjustControl::Hue,
            step: VIDEO_HUE_STEP,
        },
    ]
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

#[expect(
    clippy::too_many_lines,
    reason = "audio effects panel composes equalizer, dynamics, stereo, pitch, custom filters, notes, and reset in one declarative builder"
)]
fn audio_effects_panel(
    model: &PlayerMenuModel,
    effects: &PlayerMenuAudioEffects,
    on_command: &PlayerHandler,
    placement: MenuPlacement,
    inputs: Option<&AudioEffectsInputs>,
    cx: &App,
) -> AnyElement {
    let mut children = vec![panel_header(
        HeaderSpec {
            title: "Audio effects",
            icon: IconName::AudioLines,
            meta: None,
            close_id: "player-audio-effects-close",
            close_label: "Close audio effects",
            on_command,
        },
        cx,
    )];
    children.extend(audio_effects_equalizer_rows(
        effects, inputs, model, on_command, cx,
    ));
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
        children.push(video_note_box(
            "player-audio-filters-current",
            &format!("Applied: {}", effects.custom_filters),
            cx,
        ));
    }
    if !effects.custom_filters_valid {
        children.push(video_note_box(
            "player-audio-filters-invalid",
            CUSTOM_AUDIO_FILTERS_INVALID_NOTE,
            cx,
        ));
    }
    if let Some(note) = effects.note.as_deref() {
        children.push(video_note_box("player-audio-effects-note", note, cx));
    }
    children.push(separator(cx));
    let reset_children = vec![
        menu_icon(IconName::RotateCcw, cx.theme().muted_foreground),
        row_label_text("Reset all", false, cx),
    ];
    children.push(action_row(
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
    ));
    panel_root(
        "player-audio-effects-panel",
        "Audio effects",
        placement,
        children,
        cx,
    )
}

#[expect(
    clippy::too_many_lines,
    reason = "equalizer section composes preset rows, saved preset actions, preamp, headroom, and all ten bands"
)]
fn audio_effects_equalizer_rows(
    effects: &PlayerMenuAudioEffects,
    inputs: Option<&AudioEffectsInputs>,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> Vec<AnyElement> {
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
    let preset_value = value_text(
        "player-audio-eq-preset-value",
        effects.preset_label.clone(),
        false,
        cx,
    );
    children.push(static_row(
        "player-audio-eq-preset",
        "Equalizer preset",
        vec![
            menu_icon(IconName::AudioLines, cx.theme().muted_foreground),
            row_label_text("Preset", false, cx),
            preset_value,
        ],
        cx,
    ));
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

fn info_panel(
    info: &PlayerMenuInfo,
    on_command: &PlayerHandler,
    placement: MenuPlacement,
    cx: &App,
) -> AnyElement {
    let mut children = vec![panel_header(
        HeaderSpec {
            title: INFO_PANEL_TITLE,
            icon: IconName::Info,
            meta: None,
            close_id: "player-info-close",
            close_label: "Close media information",
            on_command,
        },
        cx,
    )];
    if info.is_empty() {
        children.push(info_empty_row(cx));
    } else {
        for group in &info.groups {
            children.push(section_label(group.title, cx));
            for row in &group.rows {
                children.push(info_row(row, cx));
            }
        }
    }
    panel_root(
        "player-info-panel",
        INFO_PANEL_TITLE,
        placement,
        children,
        cx,
    )
}

fn info_row(row: &PlayerMenuInfoRow, cx: &App) -> AnyElement {
    h_flex()
        .id(format!("player-info-row-{}", row.id))
        .role(Role::Label)
        .aria_label(row.aria_label.clone())
        .w_full()
        .min_w_0()
        .min_h(rems(style::MENU_INFO_ROW_MIN_HEIGHT_REMS))
        .flex_shrink_0()
        .items_start()
        .gap(rems(style::MENU_INFO_ROW_GAP_REMS))
        .px(rems(style::MENU_ROW_PADDING_REMS))
        .py(rems(style::MENU_INFO_ROW_PADDING_Y_REMS))
        .text_size(rems(style::MENU_VALUE_TEXT_REMS))
        .child(
            div()
                .flex_shrink_0()
                .text_color(cx.theme().muted_foreground)
                .child(row.label),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(row.value.clone()),
        )
        .test_support()
        .into_any_element()
}

fn info_empty_row(cx: &App) -> AnyElement {
    h_flex()
        .id("player-info-empty")
        .role(Role::Note)
        .aria_label(INFO_EMPTY_MESSAGE)
        .w_full()
        .min_w_0()
        .min_h(rems(style::MENU_INFO_ROW_MIN_HEIGHT_REMS))
        .flex_shrink_0()
        .items_center()
        .px(rems(style::MENU_ROW_PADDING_REMS))
        .py(rems(style::MENU_INFO_ROW_PADDING_Y_REMS))
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .text_color(cx.theme().muted_foreground)
        .child(INFO_EMPTY_MESSAGE)
        .test_support()
        .into_any_element()
}

fn video_note_box(id: &'static str, text: &str, cx: &App) -> AnyElement {
    div()
        .id(id)
        .role(Role::Note)
        .aria_label(text.to_string())
        .flex_shrink_0()
        .mt(rems(style::MENU_NOTE_TOP_REMS))
        .mx(rems(style::MENU_NOTE_SIDE_REMS))
        .px(rems(style::MENU_NOTE_PADDING_X_REMS))
        .py(rems(style::MENU_NOTE_PADDING_Y_REMS))
        .rounded(rems(style::MENU_ROW_RADIUS_REMS))
        .bg(cx.theme().muted.alpha(style::MENU_SELECTED_ALPHA))
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .text_color(cx.theme().muted_foreground)
        .child(text.to_string())
        .test_support()
        .into_any_element()
}
