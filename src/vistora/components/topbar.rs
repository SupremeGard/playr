//! Global header content (issue #80 B7b): the wordmark block, the
//! universal search field, notifications bell, settings shortcut, the
//! profile pill and (off macOS) app-drawn caption buttons. The shell
//! renders this inside a 70px `TitleBar` (`window_controls(false)`,
//! B6 A13/B2 A′); this module only builds the row.
//!
//! The search field is a retained `InputState` owned by the shell view;
//! this component only renders it (with the search affordance).
//! Submitting (Enter) and the debounced search on edits are handled by
//! the shell's subscription, not here; recent searches are listed on
//! the Search page, not in a dropdown here. The field's element id
//! (`search-input`) is load-bearing for UI tests.
//!
//! The sidebar toggle button that used to live here is gone (the frame
//! header has none); collapse/expand remains on the Ctrl/Cmd+B action.
//! The profile pill navigates to Settings (Profiles is its first
//! section post-B7f); changing profiles happens there and restarts
//! the process.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{App, Entity, IntoElement, ParentElement as _, Styled as _, Window, div, px, rems};

use crate::vistora::components::sidebar::SelectHandler;
use crate::vistora::navigation::Page;
use crate::vistora::services::profile_service::Profile;
use crate::vistora::theme::avatar_color;

/// Notifications-popover toggle callback (owned by the shell view).
pub(crate) type NotificationsHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// One app-drawn caption button (Windows/Linux only; macOS keeps its
/// traffic lights — the crate never touches those). Mirrors the crate
/// `TitleBar`'s own controls (`title_bar.rs`): on Windows the button
/// is a native caption area (`WindowControlArea::{Min,Max,Close}`)
/// and the platform acts on the press; elsewhere the click handler
/// calls the `Window` API directly (`minimize_window` /
/// `zoom_window` / `remove_window`, gpui-pre `window.rs`).
fn caption_button(
    id: &'static str,
    icon: IconName,
    label: &'static str,
    action: impl Fn(&mut Window) + 'static,
) -> Button {
    let mut button = Button::new(id)
        .ghost()
        .small()
        .icon(icon)
        .tooltip(label)
        .accessibility_label(label);
    #[cfg(target_os = "windows")]
    {
        let area = match label {
            "Minimize" => gpui_kit::WindowControlArea::Min,
            "Zoom" => gpui_kit::WindowControlArea::Max,
            _ => gpui_kit::WindowControlArea::Close,
        };
        button = gpui_kit::InteractiveElement::window_control_area(button, area);
    }
    #[cfg(not(target_os = "windows"))]
    {
        button = button.on_click(move |_, window, _cx| action(window));
    }
    button
}

/// Wordmark block: amber tick + name/tagline. No letter-spacing
/// refinement — pinned gpui-pre exposes no tracking helper
/// (grep-verified, as in T9f). The crate `TitleBar` already pads its
/// children for the macOS traffic lights (80px, `title_bar.rs`
/// TITLE_BAR_LEFT_PADDING), so no platform padding is added here.
fn wordmark(cx: &mut App) -> impl IntoElement {
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .child(
            div()
                .w(px(3.))
                .h(px(20.))
                .rounded_full()
                .flex_shrink_0()
                .bg(cx.theme().primary),
        )
        .child(
            v_flex()
                .gap_0()
                .child(
                    div()
                        .text_base()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child("VISTORA"),
                )
                .child(
                    div()
                        .text_size(rems(0.625))
                        .text_color(cx.theme().muted_foreground)
                        .whitespace_nowrap()
                        .child("YOUR MOVIES. YOUR STREAMS. ONE PLAYER."),
                ),
        )
}

/// Profile pill: a custom-content `Button` (crate `Button` takes
/// arbitrary children via `ParentElement`, `button.rs`). Instance
/// style (height/radius) is refined last at rest, so the pill keeps
/// the old chip's two-line content instead of the crate's fixed
/// `h_8` label-button height. Clicking navigates to Settings.
fn profile_pill(profile: &Profile, on_select: SelectHandler, cx: &mut App) -> Button {
    Button::new("header-profile-pill")
        .accessibility_label(format!("{} profile, open profiles", profile.label()))
        .h(px(42.))
        .rounded_full()
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .size(px(26.))
                        .rounded_full()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(avatar_color(profile.avatar.color_index()))
                        .text_color(cx.theme().background)
                        .text_sm()
                        .font_semibold()
                        .child(profile.initial()),
                )
                .child(
                    v_flex()
                        .min_w_0()
                        .gap_0()
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .text_color(cx.theme().foreground)
                                .whitespace_nowrap()
                                .child(profile.label().to_string()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .whitespace_nowrap()
                                .child(if profile.is_default() {
                                    "Default profile".to_string()
                                } else {
                                    format!("Profile · {}", profile.slug)
                                }),
                        ),
                )
                .child(
                    Icon::new(IconName::ChevronDown)
                        .size_4()
                        .text_color(cx.theme().muted_foreground),
                ),
        )
        .on_click(move |_, window, cx| on_select(Page::Settings, window, cx))
}

/// Render the header row. `profile` is the active profile's metadata;
/// `on_select` navigates (gear and profile pill both go to Settings);
/// `on_notifications` toggles the shell-owned notifications popover.
pub(crate) fn render_header(
    search: &Entity<InputState>,
    profile: &Profile,
    on_select: SelectHandler,
    on_notifications: NotificationsHandler,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let on_gear_select = Rc::clone(&on_select);
    let on_pill_select = Rc::clone(&on_select);

    // Caption buttons render only off macOS (traffic lights are the
    // system's there; `cx.platform_info().is_mac()` is runtime, so a
    // browser host on macOS follows the macOS convention too).
    let show_captions = !cx.platform_info().is_mac();

    h_flex()
        .size_full()
        .items_center()
        .gap_4()
        .px_4()
        .child(wordmark(cx))
        // Search, centred at the frame's 500px measure.
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .justify_center()
                .child(
                    div().w_full().max_w(px(500.)).child(
                        Input::new(search)
                            .id("search-input")
                            .prefix(Icon::new(IconName::Search).small())
                            .cleanable(true),
                    ),
                ),
        )
        .child(
            Button::new("header-notifications")
                .ghost()
                .icon(IconName::Bell)
                .tooltip("Notifications")
                .accessibility_label("Notifications")
                .on_click(move |_, window, cx| on_notifications(window, cx)),
        )
        .child(
            Button::new("header-settings")
                .ghost()
                .icon(IconName::Settings)
                .tooltip("Settings")
                .accessibility_label("Settings")
                .on_click(move |_, window, cx| on_gear_select(Page::Settings, window, cx)),
        )
        .child(profile_pill(profile, on_pill_select, cx))
        .when(show_captions, |this| {
            this.child(
                h_flex().flex_shrink_0().items_center().gap_1()
                    .child(caption_button("window-minimize", IconName::Minus, "Minimize", |window| {
                        window.minimize_window();
                    }))
                    .child(caption_button("window-zoom", IconName::Square, "Zoom", |window| {
                        window.zoom_window();
                    }))
                    .child(caption_button("window-close", IconName::X, "Close", |window| {
                        window.remove_window();
                    })),
            )
        })
}
