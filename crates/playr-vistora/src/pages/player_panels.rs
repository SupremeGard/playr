use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::{App, IntoElement, ParentElement as _, Styled as _, div};

use crate::components::states::{empty_state, empty_state_with_icon};
use crate::state::player_ui_state::{
    BUFFERING_LABEL, OPEN_EXTERNAL_PLAYER_LABEL, PlayerCommand, PlayerUiState, UpNextCard,
    up_next_label,
};
use crate::state::ui_copy::EXTERNAL_PLAYER_SUFFIX;

use crate::pages::player::PlayerHandler;

pub(crate) fn not_embeddable(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    let body = state.embed_note.clone().unwrap_or_else(|| {
        format!("This format can't be played in the embedded player. {EXTERNAL_PLAYER_SUFFIX}")
    });
    let handler = on_command.clone();
    let mut panel = v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_3()
        .p_6()
        .child(empty_state_with_icon(
            "This title can't be embedded",
            &body,
            IconName::MonitorX,
            None,
            cx,
        ));
    if state.external_allowed && state.fallback_reason.is_some() {
        panel = panel.child(
            Button::new("player-open-external-embed")
                .primary()
                .icon(IconName::ExternalLink)
                .label(OPEN_EXTERNAL_PLAYER_LABEL)
                .on_click(move |_, window, cx| {
                    handler(PlayerCommand::OpenExternal, window, cx);
                }),
        );
    }
    div().absolute().inset_0().child(panel)
}

pub(crate) fn temporary_error_panel(
    note: &str,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    let handler = on_command.clone();
    div().absolute().inset_0().child(
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .p_6()
            .child(empty_state("The stream is having trouble", note, cx))
            .child(
                Button::new("player-retry")
                    .primary()
                    .icon(IconName::RotateCw)
                    .label("TRY AGAIN")
                    .on_click(move |_, window, cx| {
                        handler(PlayerCommand::Retry, window, cx);
                    }),
            ),
    )
}

pub(crate) fn buffering_indicator(cx: &mut App) -> impl IntoElement {
    div().absolute().inset_0().child(
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .child(Spinner::new())
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(BUFFERING_LABEL),
            ),
    )
}

pub(crate) fn up_next_card(
    card: &UpNextCard,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    let cancel_handler = on_command.clone();
    let play_handler = on_command.clone();
    h_flex()
        .items_center()
        .gap_2()
        .px_4()
        .py_2()
        .bg(cx.theme().secondary)
        .border_t_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .line_clamp(1)
                .child(up_next_label(card)),
        )
        .child(
            Button::new("player-up-next-cancel")
                .ghost()
                .small()
                .label("CANCEL")
                .tooltip("Don't play the next episode")
                .on_click(move |_, window, cx| {
                    cancel_handler(PlayerCommand::CancelUpNext, window, cx);
                }),
        )
        .child(
            Button::new("player-up-next-play-now")
                .primary()
                .small()
                .label("PLAY NOW")
                .tooltip("Play the next episode now")
                .on_click(move |_, window, cx| {
                    play_handler(PlayerCommand::PlayUpNextNow, window, cx);
                }),
        )
}
