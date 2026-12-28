use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::Input;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, rems,
};

use crate::pages::player::{PlayerHandler, SubtitleSearchInputs};
use crate::state::player_ui_state::{
    PlayerCommand, PlayerMenuModel, PlayerMenuSubtitleSearchResult, SUBTITLE_SEARCH_BACK_LABEL,
    SUBTITLE_SEARCH_CANCEL_LABEL, SUBTITLE_SEARCH_CLOSE_LABEL, SUBTITLE_SEARCH_IDLE_HINT,
    SUBTITLE_SEARCH_PANEL_LABEL, SUBTITLE_SEARCH_RETRY_LABEL, SUBTITLE_SEARCH_SETTINGS_LABEL,
    SUBTITLE_SEARCH_SUBMIT_LABEL, SubtitleSearchPhaseKind, subtitle_search_result_aria_label,
    subtitle_search_result_detail,
};

use super::style;
use super::{
    ActionRowSpec, HeaderSpec, MenuPlacement, action_row, menu_icon, panel_header, panel_root,
    row_label_text, section_label,
};

#[derive(Clone, Copy)]
enum SubtitleSearchMessageTone {
    Status,
    Error,
}

struct SubtitleSearchActionSpec {
    id: &'static str,
    aria_label: &'static str,
    label: &'static str,
    icon: IconName,
    command: PlayerCommand,
    enabled: bool,
}

impl SubtitleSearchActionSpec {
    const fn back(enabled: bool) -> Self {
        Self {
            id: "player-subtitle-search-back",
            aria_label: SUBTITLE_SEARCH_BACK_LABEL,
            label: SUBTITLE_SEARCH_BACK_LABEL,
            icon: IconName::ArrowLeft,
            command: PlayerCommand::CloseSubtitleSearch,
            enabled,
        }
    }

    const fn settings(enabled: bool) -> Self {
        Self {
            id: "player-subtitle-search-settings",
            aria_label: SUBTITLE_SEARCH_SETTINGS_LABEL,
            label: SUBTITLE_SEARCH_SETTINGS_LABEL,
            icon: IconName::SlidersHorizontal,
            command: PlayerCommand::OpenSubtitleSettings,
            enabled,
        }
    }

    const fn submit(enabled: bool) -> Self {
        Self {
            id: "player-subtitle-search-submit",
            aria_label: "Search OpenSubtitles",
            label: SUBTITLE_SEARCH_SUBMIT_LABEL,
            icon: IconName::Search,
            command: PlayerCommand::RunSubtitleSearch,
            enabled,
        }
    }

    const fn cancel(label: &'static str) -> Self {
        Self {
            id: "player-subtitle-search-cancel",
            aria_label: SUBTITLE_SEARCH_CANCEL_LABEL,
            label,
            icon: IconName::X,
            command: PlayerCommand::CancelSubtitleSearch,
            enabled: true,
        }
    }

    const fn retry(enabled: bool) -> Self {
        Self {
            id: "player-subtitle-search-retry",
            aria_label: "Retry subtitle search",
            label: SUBTITLE_SEARCH_RETRY_LABEL,
            icon: IconName::RotateCw,
            command: PlayerCommand::RunSubtitleSearch,
            enabled,
        }
    }
}

struct SubtitleSearchStatusSpec {
    message_id: &'static str,
    tone: SubtitleSearchMessageTone,
    action: SubtitleSearchActionSpec,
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

pub(super) fn subtitle_search_panel(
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
            SubtitleSearchActionSpec::back(model.can_embed),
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
            SubtitleSearchActionSpec::settings(model.can_embed),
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
    children.extend(subtitle_search_phase_rows(model, phase, on_command, cx));
    panel_root(
        "player-subtitle-search-panel",
        SUBTITLE_SEARCH_PANEL_LABEL,
        placement,
        children,
        cx,
    )
}

fn subtitle_search_phase_rows(
    model: &PlayerMenuModel,
    phase: SubtitleSearchPhaseKind,
    on_command: &PlayerHandler,
    cx: &App,
) -> Vec<AnyElement> {
    match phase {
        SubtitleSearchPhaseKind::Idle => vec![
            subtitle_search_action_row(
                SubtitleSearchActionSpec::submit(model.can_embed),
                on_command,
                cx,
            ),
            subtitle_search_hint_row(cx),
        ],
        SubtitleSearchPhaseKind::Searching => subtitle_search_status_rows(
            model,
            SubtitleSearchStatusSpec {
                message_id: "player-subtitle-search-status",
                tone: SubtitleSearchMessageTone::Status,
                action: SubtitleSearchActionSpec::cancel(SUBTITLE_SEARCH_CANCEL_LABEL),
            },
            on_command,
            cx,
        ),
        SubtitleSearchPhaseKind::Results => subtitle_search_results_rows(model, on_command, cx),
        SubtitleSearchPhaseKind::Empty => subtitle_search_status_rows(
            model,
            SubtitleSearchStatusSpec {
                message_id: "player-subtitle-search-status",
                tone: SubtitleSearchMessageTone::Status,
                action: SubtitleSearchActionSpec::retry(model.can_embed),
            },
            on_command,
            cx,
        ),
        SubtitleSearchPhaseKind::Downloading => subtitle_search_status_rows(
            model,
            SubtitleSearchStatusSpec {
                message_id: "player-subtitle-search-status",
                tone: SubtitleSearchMessageTone::Status,
                action: SubtitleSearchActionSpec::cancel("Cancel subtitle download"),
            },
            on_command,
            cx,
        ),
        SubtitleSearchPhaseKind::Failed => subtitle_search_status_rows(
            model,
            SubtitleSearchStatusSpec {
                message_id: "player-subtitle-search-status",
                tone: SubtitleSearchMessageTone::Error,
                action: SubtitleSearchActionSpec::retry(model.can_embed),
            },
            on_command,
            cx,
        ),
        SubtitleSearchPhaseKind::KeyMissing => Vec::new(),
    }
}

fn subtitle_search_status_rows(
    model: &PlayerMenuModel,
    spec: SubtitleSearchStatusSpec,
    on_command: &PlayerHandler,
    cx: &App,
) -> Vec<AnyElement> {
    let message = model.subtitle_search_message();
    vec![
        subtitle_search_message_box(spec.message_id, message, spec.tone, cx),
        subtitle_search_action_row(spec.action, on_command, cx),
    ]
}

fn subtitle_search_results_rows(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> Vec<AnyElement> {
    let mut children = vec![section_label("Results", cx)];
    for (index, result) in model.subtitle_search_results.iter().enumerate() {
        children.push(subtitle_search_result_row(
            index, result, model, on_command, cx,
        ));
    }
    children.push(subtitle_search_action_row(
        SubtitleSearchActionSpec::submit(model.can_embed),
        on_command,
        cx,
    ));
    children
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

fn subtitle_search_action_row(
    spec: SubtitleSearchActionSpec,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let children = vec![
        menu_icon(spec.icon, cx.theme().muted_foreground),
        row_label_text(spec.label, false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: spec.id.into(),
            aria_label: spec.aria_label.to_string(),
            command: spec.command,
            selected: false,
            toggle: false,
            enabled: spec.enabled,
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
