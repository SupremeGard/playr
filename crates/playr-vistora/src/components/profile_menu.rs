use gpui_kit::TestSupportExt as _;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    AnyElement, App, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, div, rems,
};

use crate::components::controls::popover_panel;
use crate::components::sidebar::SelectHandler;
use crate::components::topbar::NotificationsHandler;
use crate::navigation::Page;
use crate::services::profile_service::Profile;
use crate::state::ui_copy::CONTINUE_WATCHING_LABEL;
use crate::theme::PROFILE_MENU_WIDTH_REMS;

pub(crate) struct ProfileMenuInputs<'a> {
    pub(crate) profile: &'a Profile,
    pub(crate) on_navigate: SelectHandler,
    pub(crate) on_notifications: NotificationsHandler,
    pub(crate) first_item_focus: &'a FocusHandle,
}

pub(crate) fn render(inputs: &ProfileMenuInputs<'_>, cx: &mut App) -> AnyElement {
    let profile = inputs.profile;
    let subtitle = if profile.is_default() {
        "Default profile".to_string()
    } else {
        format!("Profile · {}", profile.slug)
    };
    let panel = popover_panel(cx)
        .id("profile-menu-panel")
        .w(rems(PROFILE_MENU_WIDTH_REMS))
        .flex_shrink_0()
        .gap_0p5()
        .p_2()
        .test_support()
        .child(
            div()
                .px_2()
                .pt_1()
                .pb_2()
                .flex()
                .flex_col()
                .gap(rems(0.125))
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child(profile.label().to_string()),
                )
                .child(
                    div()
                        .text_size(rems(0.75))
                        .text_color(cx.theme().muted_foreground)
                        .child(subtitle),
                ),
        )
        .child(
            menu_item("profile-menu-activity", "Activity and stats", cx)
                .track_focus(inputs.first_item_focus)
                .on_click({
                    let on_navigate = inputs.on_navigate.clone();
                    move |_, window, cx| on_navigate(Page::Statistics, window, cx)
                }),
        )
        .child(nav_item(
            "profile-menu-continue",
            CONTINUE_WATCHING_LABEL,
            Page::ContinueWatching,
            inputs.on_navigate.clone(),
            cx,
        ))
        .child(nav_item(
            "profile-menu-history",
            "History",
            Page::History,
            inputs.on_navigate.clone(),
            cx,
        ))
        .child(nav_item(
            "profile-menu-library",
            "Local library",
            Page::Library,
            inputs.on_navigate.clone(),
            cx,
        ))
        .child(separator(cx))
        .child(
            menu_item("header-notifications", "Notifications", cx).on_click({
                let on_notifications = inputs.on_notifications.clone();
                move |_, window, cx| on_notifications(window, cx)
            }),
        )
        .child(nav_item(
            "profile-menu-settings",
            "My settings",
            Page::Settings,
            inputs.on_navigate.clone(),
            cx,
        ))
        .child(nav_item(
            "profile-menu-switch",
            "Switch profile",
            Page::Settings,
            inputs.on_navigate.clone(),
            cx,
        ));
    panel.into_any_element()
}

fn nav_item(
    id: &'static str,
    label: &'static str,
    page: Page,
    on_navigate: SelectHandler,
    cx: &mut App,
) -> Button {
    menu_item(id, label, cx).on_click(move |_, window, cx| on_navigate(page, window, cx))
}

fn menu_item(id: &'static str, label: &'static str, cx: &mut App) -> Button {
    let foreground = cx.theme().foreground;
    Button::new(id)
        .ghost()
        .w_full()
        .h(rems(2.5))
        .px_2()
        .rounded(cx.theme().radius)
        .accessibility_label(label)
        .child(
            div()
                .w_full()
                .text_sm()
                .font_semibold()
                .text_color(foreground)
                .child(label),
        )
}

fn separator(cx: &App) -> impl IntoElement {
    div().h(rems(0.0625)).w_full().my_1().bg(cx.theme().border)
}
