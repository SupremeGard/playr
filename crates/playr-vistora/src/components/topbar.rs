use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, Selectable as _, ThemeStyled as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    Window, div, rems,
};

use crate::components::nav::{NavDestination, PRIMARY_NAV, is_active};
use crate::components::sidebar::SelectHandler;
use crate::navigation::Page;
use crate::services::profile_service::Profile;
use crate::theme::{
    FONT_DISPLAY, HEADER_HEIGHT_REMS, HEADER_PANEL_MAX_WIDTH_REMS, RADIUS_CARD_REMS, REM_BASE_PX,
    SEARCH_HEIGHT_REMS, SEARCH_TABLET_WIDTH_REMS, SEARCH_WIDTH_REMS, TABLET_BREAKPOINT_PX,
    TONAL_ALPHA, TONAL_HOVER_ALPHA, avatar_color, is_narrow, page_padding_rems,
};

const CAPTION_CONTROLS_WIDTH_REMS: f32 = 5.0;
const AVATAR_SIZE_REMS: f32 = 2.25;

#[must_use]
const fn search_width_rems(viewport_width: f32) -> f32 {
    if viewport_width >= TABLET_BREAKPOINT_PX {
        SEARCH_WIDTH_REMS
    } else {
        SEARCH_TABLET_WIDTH_REMS
    }
}

#[must_use]
pub(crate) fn search_panel_metrics_rems(viewport_width: f32) -> (f32, f32) {
    let padding = page_padding_rems(viewport_width);
    let content_rems = (viewport_width / REM_BASE_PX - padding * 2.).max(8.);
    if is_narrow(viewport_width) {
        return (content_rems, padding);
    }
    let gap = if viewport_width >= TABLET_BREAKPOINT_PX {
        1.875
    } else {
        1.0
    };
    let width = search_width_rems(viewport_width).min(HEADER_PANEL_MAX_WIDTH_REMS);
    let right = padding + CAPTION_CONTROLS_WIDTH_REMS + gap + AVATAR_SIZE_REMS + gap;
    (width, right)
}

#[must_use]
pub(crate) fn search_panel_top_rems() -> f32 {
    HEADER_HEIGHT_REMS.midpoint(SEARCH_HEIGHT_REMS) + 0.5
}

#[must_use]
pub(crate) fn profile_menu_right_offset_rems(viewport_width: f32) -> f32 {
    let padding = page_padding_rems(viewport_width);
    if is_narrow(viewport_width) {
        return padding;
    }
    let gap = if viewport_width >= TABLET_BREAKPOINT_PX {
        1.875
    } else {
        1.0
    };
    padding + CAPTION_CONTROLS_WIDTH_REMS + gap
}

pub(crate) type NotificationsHandler = Rc<dyn Fn(&mut Window, &mut App)>;

pub(crate) type ProfileMenuHandler = Rc<dyn Fn(&mut Window, &mut App)>;

pub(crate) struct HeaderInputs<'a> {
    pub(crate) search: &'a Entity<InputState>,
    pub(crate) profile: &'a Profile,
    pub(crate) current_page: Page,
    pub(crate) viewport_width: f32,
    pub(crate) search_focused: bool,
    pub(crate) profile_menu_open: bool,
    pub(crate) avatar_focus: &'a gpui_kit::FocusHandle,
}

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
        button = button.occlude();
    }
    #[cfg(not(target_os = "windows"))]
    {
        button = contain_header_button(button.on_click(move |_, window, _cx| action(window)));
    }
    button
}

fn caption_controls() -> impl IntoElement {
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .child(caption_button(
            "window-minimize",
            IconName::Minus,
            "Minimize",
            |window| {
                window.minimize_window();
            },
        ))
        .child(caption_button(
            "window-zoom",
            IconName::Square,
            "Zoom",
            |window| {
                window.zoom_window();
            },
        ))
        .child(caption_button(
            "window-close",
            IconName::X,
            "Close",
            |window| {
                window.remove_window();
            },
        ))
}

fn wordmark(on_navigate: SelectHandler, cx: &mut App) -> Button {
    Button::new("header-logo")
        .ghost()
        .h(rems(2.5))
        .px(rems(0.0))
        .rounded(cx.theme().radius)
        .accessibility_label("Vistora home")
        .child(
            h_flex()
                .items_center()
                .gap(rems(0.5))
                .child(
                    div()
                        .w(rems(0.1875))
                        .h(rems(1.25))
                        .rounded_full_style(cx)
                        .flex_shrink_0()
                        .bg(cx.theme().primary),
                )
                .child(
                    div()
                        .font_family(FONT_DISPLAY)
                        .text_size(rems(1.1875))
                        .font_bold()
                        .text_color(cx.theme().foreground)
                        .child("VISTORA"),
                ),
        )
        .on_click(move |_, window, cx| on_navigate(Page::Home, window, cx))
}

fn nav_link(
    destination: &NavDestination,
    id: String,
    active: bool,
    on_navigate: SelectHandler,
    cx: &mut App,
) -> Button {
    let color = if active {
        cx.theme().foreground
    } else {
        cx.theme().muted_foreground
    };
    let underline = if active {
        cx.theme().primary
    } else {
        cx.theme().transparent
    };
    let page = destination.page;
    Button::new(id)
        .ghost()
        .h(rems(2.25))
        .px(rems(0.25))
        .rounded(cx.theme().radius)
        .toggled(active)
        .accessibility_label(destination.label)
        .child(
            v_flex()
                .items_center()
                .gap(rems(0.25))
                .child(
                    div()
                        .text_size(rems(0.90625))
                        .font_semibold()
                        .text_color(color)
                        .whitespace_nowrap()
                        .child(destination.label),
                )
                .child(
                    div()
                        .w(rems(2.25))
                        .h(rems(0.125))
                        .rounded_full_style(cx)
                        .bg(underline),
                ),
        )
        .on_click(move |_, window, cx| on_navigate(page, window, cx))
}

fn search_field(
    search: &Entity<InputState>,
    focused: bool,
    narrow: bool,
    width_rems: f32,
    cx: &mut App,
) -> impl IntoElement {
    let background = if focused {
        cx.theme().popover
    } else if narrow {
        cx.theme().transparent
    } else {
        cx.theme().foreground.alpha(TONAL_ALPHA)
    };
    let border = if focused {
        cx.theme().primary
    } else {
        cx.theme().transparent
    };
    let icon_color = if focused {
        cx.theme().foreground
    } else {
        cx.theme().muted_foreground
    };
    let field = h_flex()
        .h(rems(SEARCH_HEIGHT_REMS))
        .items_center()
        .gap(rems(0.5))
        .px(rems(0.875))
        .rounded(rems(RADIUS_CARD_REMS))
        .bg(background)
        .border_1()
        .border_color(border)
        .overflow_hidden()
        .when(narrow, |this| this.flex_1().min_w_0())
        .when(!narrow, |this| this.w(rems(width_rems)))
        .child(
            div().flex_1().min_w_0().overflow_hidden().child(
                Input::new(search)
                    .id("search-input")
                    .aria_label("Search titles or paste a link")
                    .appearance(false)
                    .bordered(false)
                    .h_full()
                    .prefix(Icon::new(IconName::Search).small().text_color(icon_color))
                    .cleanable(true),
            ),
        )
        .occlude()
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        });
    field.when(!narrow, |this| {
        this.child(
            h_flex()
                .items_center()
                .justify_center()
                .h(rems(1.25))
                .min_w(rems(1.25))
                .px(rems(0.25))
                .border_1()
                .border_color(cx.theme().border)
                .rounded(rems(0.375))
                .text_size(rems(0.75))
                .font_semibold()
                .text_color(cx.theme().muted_foreground)
                .when(focused, |this| this.opacity(0.))
                .child("/"),
        )
    })
}

fn contain_header_button(mut button: Button) -> Button {
    button = button
        .occlude()
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        });
    button
}

fn avatar_button(
    profile: &Profile,
    open: bool,
    focus_handle: &gpui_kit::FocusHandle,
    on_profile_menu: ProfileMenuHandler,
    cx: &mut App,
) -> Button {
    let initial = profile.initial();
    let color_index = profile.avatar.color_index();
    Button::new("header-profile-menu")
        .ghost()
        .size(rems(2.25))
        .p_0()
        .rounded_full_style(cx)
        .track_focus(focus_handle)
        .selected(open)
        .aria_expanded(open)
        .accessibility_label(format!("{} profile menu", profile.label()))
        .tooltip("Profile menu")
        .when(open, |this| {
            this.bg(cx.theme().foreground.alpha(TONAL_HOVER_ALPHA))
        })
        .child(
            div()
                .size(rems(2.25))
                .rounded_full_style(cx)
                .flex()
                .items_center()
                .justify_center()
                .bg(avatar_color(color_index))
                .text_color(cx.theme().background)
                .text_size(rems(0.875))
                .font_bold()
                .child(initial),
        )
        .on_click(move |_, window, cx| on_profile_menu(window, cx))
}

pub(crate) fn render_header(
    inputs: &HeaderInputs<'_>,
    on_navigate: SelectHandler,
    on_profile_menu: ProfileMenuHandler,
    cx: &mut App,
) -> AnyElement {
    let narrow = is_narrow(inputs.viewport_width);
    let wide = inputs.viewport_width >= TABLET_BREAKPOINT_PX;
    let padding_rems = page_padding_rems(inputs.viewport_width);
    let search_width = search_width_rems(inputs.viewport_width);
    let on_logo = on_navigate.clone();
    let on_avatar = on_profile_menu.clone();
    let show_captions = !cx.platform_info().is_mac() && !narrow;
    let header_gap = if narrow {
        0.625
    } else if wide {
        1.875
    } else {
        1.0
    };

    h_flex()
        .size_full()
        .h(rems(HEADER_HEIGHT_REMS))
        .items_center()
        .gap(rems(header_gap))
        .px(rems(padding_rems))
        .child(contain_header_button(wordmark(on_logo, cx)))
        .when(!narrow, |this| {
            this.child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(rems(if wide { 1.125 } else { 0.875 }))
                    .children(PRIMARY_NAV.iter().map(|destination| {
                        contain_header_button(nav_link(
                            destination,
                            format!("header-nav-{}", destination.id),
                            is_active(destination, inputs.current_page),
                            on_navigate.clone(),
                            cx,
                        ))
                    })),
            )
        })
        .child(search_field(
            inputs.search,
            inputs.search_focused,
            narrow,
            search_width,
            cx,
        ))
        .child(contain_header_button(avatar_button(
            inputs.profile,
            inputs.profile_menu_open,
            inputs.avatar_focus,
            on_avatar,
            cx,
        )))
        .when(show_captions, |this| this.child(caption_controls()))
        .into_any_element()
}
