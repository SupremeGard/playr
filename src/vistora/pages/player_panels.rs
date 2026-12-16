//! Extracted from `player.rs` (issue #126); see `player` module docs.

use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::{App, IntoElement, ParentElement as _, Styled as _, div};

use crate::vistora::components::states::{empty_state, empty_state_with_icon};
use crate::vistora::state::player_ui_state::{
    PlayerCommand, PlayerUiState, UpNextCard, up_next_label,
};

use crate::vistora::pages::player::PlayerHandler;

/// Centered material for the video area when the format cannot embed.
pub(crate) fn not_embeddable(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    let body = state.embed_note.clone().unwrap_or_else(|| {
        "This format can't be played in the embedded player. \
         Open it in your external player instead."
            .to_string()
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
    // The external offer exists only where the mode allows fallback
    // (`external_allowed`) and a genuine failure was latched
    // (`fallback_reason` set by the shell) — Integrated-only mode
    // shows the explanation with no VLC button anywhere.
    if state.external_allowed && state.fallback_reason.is_some() {
        panel = panel.child(
            Button::new("player-open-external-embed")
                .primary()
                .icon(IconName::ExternalLink)
                .label("OPEN IN EXTERNAL PLAYER")
                .on_click(move |_, window, cx| {
                    handler(PlayerCommand::OpenExternal, window, cx);
                }),
        );
    }
    div().absolute().inset_0().child(panel)
}

/// Centered panel for a temporary loading failure: the media itself
/// is not claimed unsupported, so the offer is Retry ([`PlayerCommand::Retry`]),
/// not the external player. Mirrors [`not_embeddable`]'s layout; the
/// transport bar stays visible underneath (see [`super::player::render`]).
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

/// Centered buffering indicator over the video area.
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
                    .child("Buffering…"),
            ),
    )
}

/// Up-Next countdown card (issue #67): a layout row above the
/// transport bar (never over the native video surface, which would
/// occlude it). Cancel dismisses without playing; Play now skips the
/// rest of the countdown. Esc dismisses via the shell's Escape arm.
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
