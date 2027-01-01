use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::{
    App, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, rems,
};

use crate::components::states::empty_state_with_icon;
use crate::state::player_ui_state::{
    BUFFERING_LABEL, OPEN_EXTERNAL_PLAYER_LABEL, PlayerCommand, PlayerErrorAction, PlayerUiState,
    UpNextCard, up_next_label,
};
use crate::state::ui_copy::EXTERNAL_PLAYER_SUFFIX;

pub(crate) const PLAY_WITHOUT_VPN_TITLE: &str = "Play without VPN?";
pub(crate) const PLAY_WITHOUT_VPN_BODY: &str = "Other people in the torrent can see your IP address and associate it with torrents you play. This turns on “Allow torrents without VPN” for this profile: manual torrent starts can run without a VPN, automatic starts still require one, and if the VPN drops during a torrent where a VPN was detected, Vistora stops it instead of continuing without a VPN.";
pub(crate) const PLAY_WITHOUT_VPN_CONFIRM: &str = "Allow and play";
const ERROR_CARD_MAX_WIDTH_REMS: f32 = 34.0;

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
    error_action: Option<PlayerErrorAction>,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    let retry_handler = on_command.clone();
    let allow_handler = on_command.clone();
    let vpn_required = matches!(error_action, Some(PlayerErrorAction::PlayWithoutVpn));
    let title = if vpn_required {
        "VPN required to play"
    } else {
        "The stream is having trouble"
    };
    let mut actions = h_flex()
        .flex_wrap()
        .items_center()
        .justify_center()
        .gap_2()
        .child(
            Button::new("player-retry")
                .primary()
                .icon(IconName::RotateCw)
                .label("TRY AGAIN")
                .on_click(move |_, window, cx| {
                    retry_handler(PlayerCommand::Retry, window, cx);
                }),
        );
    if vpn_required {
        actions = actions.child(
            Button::new("player-error-play-without-vpn")
                .secondary()
                .label("PLAY WITHOUT VPN")
                .on_click(move |_, window, cx| {
                    allow_handler(PlayerCommand::RequestPlayWithoutVpn, window, cx);
                }),
        );
    }
    div().absolute().inset_0().child(
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .p_6()
            .child(
                v_flex()
                    .id("player-error-card")
                    .role(Role::Group)
                    .aria_label(title)
                    .test_support()
                    .w_full()
                    .max_w(rems(ERROR_CARD_MAX_WIDTH_REMS))
                    .max_h_full()
                    .min_w_0()
                    .items_center()
                    .text_center()
                    .gap_3()
                    .p_6()
                    .rounded(rems(crate::theme::RADIUS_PANEL_REMS))
                    .bg(cx.theme().secondary)
                    .border_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .id("player-error-title")
                            .test_support()
                            .text_size(rems(1.125))
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child(title),
                    )
                    .child(
                        div()
                            .id("player-error-message")
                            .role(Role::Note)
                            .aria_label(note.to_string())
                            .test_support()
                            .w_full()
                            .min_w_0()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .whitespace_normal()
                            .line_clamp(8)
                            .child(note.to_string()),
                    )
                    .child(actions),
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
                .on_click(move |_, window, cx| {
                    cancel_handler(PlayerCommand::CancelUpNext, window, cx);
                }),
        )
        .child(
            Button::new("player-up-next-play-now")
                .primary()
                .small()
                .label("PLAY NOW")
                .on_click(move |_, window, cx| {
                    play_handler(PlayerCommand::PlayUpNextNow, window, cx);
                }),
        )
}
