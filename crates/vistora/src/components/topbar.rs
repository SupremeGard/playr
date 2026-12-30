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
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div, px, rems,
};

use crate::components::nav::{NavDestination, PRIMARY_NAV, is_active};
use crate::components::no_vpn::{NO_VPN_BADGE_WIDTH_REMS, no_vpn_badge};
use crate::components::sidebar::SelectHandler;
use crate::navigation::Page;
use crate::services::profile_service::Profile;
use crate::theme::{
    FONT_DISPLAY, HEADER_HEIGHT_REMS, HEADER_PANEL_MAX_WIDTH_REMS, HIT_TARGET_MIN_PX,
    RADIUS_CARD_REMS, REM_BASE_PX, SEARCH_HEIGHT_REMS, SEARCH_TABLET_WIDTH_REMS, SEARCH_WIDTH_REMS,
    TABLET_BREAKPOINT_PX, TONAL_ALPHA, TONAL_HOVER_ALPHA, avatar_color, is_narrow,
    page_padding_rems,
};

pub(crate) const HEADER_HEIGHT_PX: f32 = HEADER_HEIGHT_REMS * REM_BASE_PX;
const HEADER_GAP_WIDE_PX: f32 = 1.875 * REM_BASE_PX;
const HEADER_GAP_COMPACT_PX: f32 = 0.75 * REM_BASE_PX;
const HEADER_GAP_NARROW_PX: f32 = 0.625 * REM_BASE_PX;
const NAV_GAP_WIDE_PX: f32 = 1.125 * REM_BASE_PX;
const NAV_GAP_COMPACT_PX: f32 = 0.5 * REM_BASE_PX;
/// Minimum width the five primary nav labels and padding need at base scale,
/// excluding the gaps between them.
const PRIMARY_NAV_LINKS_WIDTH_REMS: f32 = 24.;
/// Gaps between the five primary nav links.
const PRIMARY_NAV_GAP_COUNT: f32 = 4.;
const SEARCH_WIDTH_WIDE_PX: f32 = if SEARCH_WIDTH_REMS < HEADER_PANEL_MAX_WIDTH_REMS {
    SEARCH_WIDTH_REMS * REM_BASE_PX
} else {
    HEADER_PANEL_MAX_WIDTH_REMS * REM_BASE_PX
};
const SEARCH_WIDTH_COMPACT_PX: f32 = if SEARCH_TABLET_WIDTH_REMS < HEADER_PANEL_MAX_WIDTH_REMS {
    SEARCH_TABLET_WIDTH_REMS * REM_BASE_PX
} else {
    HEADER_PANEL_MAX_WIDTH_REMS * REM_BASE_PX
};
const SEARCH_HEIGHT_PX: f32 = SEARCH_HEIGHT_REMS * REM_BASE_PX;
const AVATAR_SIZE_PX: f32 = HIT_TARGET_MIN_PX;
const CAPTION_BUTTON_PX: f32 = HIT_TARGET_MIN_PX;
const CAPTION_GAP_PX: f32 = 4.;
const CAPTION_CONTROLS_WIDTH_PX: f32 = CAPTION_BUTTON_PX * 3. + CAPTION_GAP_PX * 2.;
const SEARCH_PANEL_TOP_GAP_PX: f32 = 8.;
const WORDMARK_WIDTH_REMS: f32 = 5.9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HeaderLayout {
    pub(crate) narrow: bool,
    pub(crate) wide: bool,
    pub(crate) padding_px: f32,
    pub(crate) gap_px: f32,
    pub(crate) nav_gap_px: f32,
    pub(crate) search_width_px: f32,
    pub(crate) search_right_px: f32,
    pub(crate) profile_right_px: f32,
    pub(crate) nav_width_px: f32,
    pub(crate) no_vpn_width_px: f32,
}

#[must_use]
pub(crate) fn header_layout(
    viewport_width: f32,
    font_size_px: f32,
    captions_visible: bool,
    no_vpn: bool,
) -> HeaderLayout {
    let narrow = is_narrow(viewport_width);
    let scale = (font_size_px / REM_BASE_PX).max(0.01);
    let logical_width = viewport_width / scale;
    let wide = !narrow && logical_width >= TABLET_BREAKPOINT_PX;
    let padding_px = page_padding_rems(viewport_width) * font_size_px;
    let gap_px = if narrow {
        HEADER_GAP_NARROW_PX
    } else if wide {
        HEADER_GAP_WIDE_PX
    } else {
        HEADER_GAP_COMPACT_PX
    };
    let mut nav_gap_px = if wide {
        NAV_GAP_WIDE_PX
    } else {
        NAV_GAP_COMPACT_PX
    };
    let mut search_width_px = if wide {
        SEARCH_WIDTH_WIDE_PX
    } else {
        SEARCH_WIDTH_COMPACT_PX
    };
    let caption_offset = if captions_visible && !narrow {
        gap_px + CAPTION_CONTROLS_WIDTH_PX
    } else {
        0.
    };
    let profile_right_px = if narrow {
        padding_px
    } else {
        padding_px + caption_offset
    };
    let search_right_px = if narrow {
        padding_px
    } else {
        padding_px + caption_offset + gap_px + AVATAR_SIZE_PX
    };
    let captions_width_px = if captions_visible && !narrow {
        CAPTION_CONTROLS_WIDTH_PX
    } else {
        0.0
    };
    let gap_count = if narrow {
        2.0
    } else if captions_visible {
        4.0
    } else {
        3.0
    };
    let gap_count = if no_vpn { gap_count + 1.0 } else { gap_count };
    let no_vpn_width_px = if no_vpn {
        NO_VPN_BADGE_WIDTH_REMS * font_size_px
    } else {
        0.
    };
    let logo_width_px = WORDMARK_WIDTH_REMS * font_size_px;
    let fixed_without_nav_px = padding_px * 2.0
        + logo_width_px
        + no_vpn_width_px
        + AVATAR_SIZE_PX
        + captions_width_px
        + gap_px * gap_count;
    let mut nav_width_px = (viewport_width - fixed_without_nav_px - search_width_px).max(0.0);
    if wide && no_vpn {
        let links_width_px = PRIMARY_NAV_LINKS_WIDTH_REMS * font_size_px;
        if nav_width_px < links_width_px + nav_gap_px * PRIMARY_NAV_GAP_COUNT {
            search_width_px = SEARCH_WIDTH_COMPACT_PX;
            nav_width_px = (viewport_width - fixed_without_nav_px - search_width_px).max(0.0);
        }
        if nav_width_px < links_width_px + nav_gap_px * PRIMARY_NAV_GAP_COUNT {
            nav_gap_px = NAV_GAP_COMPACT_PX;
        }
    }
    HeaderLayout {
        narrow,
        wide,
        padding_px,
        gap_px,
        nav_gap_px,
        search_width_px,
        search_right_px,
        profile_right_px,
        nav_width_px,
        no_vpn_width_px,
    }
}

#[must_use]
pub(crate) fn search_panel_metrics_px(
    viewport_width: f32,
    font_size_px: f32,
    captions_visible: bool,
    no_vpn: bool,
) -> (f32, f32) {
    let layout = header_layout(viewport_width, font_size_px, captions_visible, no_vpn);
    if layout.narrow {
        let width = (viewport_width - layout.padding_px * 2.).max(8.);
        (width, layout.padding_px)
    } else {
        (layout.search_width_px, layout.search_right_px)
    }
}

#[must_use]
pub(crate) const fn search_panel_top_px() -> f32 {
    HEADER_HEIGHT_PX / 2. + SEARCH_HEIGHT_PX / 2. + SEARCH_PANEL_TOP_GAP_PX
}

#[must_use]
pub(crate) fn profile_menu_right_px(
    viewport_width: f32,
    font_size_px: f32,
    captions_visible: bool,
    no_vpn: bool,
) -> f32 {
    header_layout(viewport_width, font_size_px, captions_visible, no_vpn).profile_right_px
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
    pub(crate) no_vpn: bool,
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
        .w(px(CAPTION_BUTTON_PX))
        .h(px(CAPTION_BUTTON_PX))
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
        .gap(px(CAPTION_GAP_PX))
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
        .h(px(2.5 * REM_BASE_PX))
        .w(rems(WORDMARK_WIDTH_REMS))
        .flex_shrink_0()
        .px(px(0.0))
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
        .h(px(HIT_TARGET_MIN_PX))
        .min_w(px(HIT_TARGET_MIN_PX))
        .px(px(8.0))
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
    width_px: f32,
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
        .id("header-search-field")
        .h(px(SEARCH_HEIGHT_PX))
        .items_center()
        .gap(px(8.))
        .px(px(14.))
        .rounded(px(RADIUS_CARD_REMS * REM_BASE_PX))
        .bg(background)
        .border_1()
        .border_color(border)
        .overflow_hidden()
        .when(narrow, |this| this.flex_1().min_w_0())
        .when(!narrow, |this| this.w(px(width_px)).flex_shrink_0())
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
    field.test_support().when(!narrow, |this| {
        this.child(
            h_flex()
                .items_center()
                .justify_center()
                .h(px(20.))
                .min_w(px(20.))
                .px(px(4.))
                .border_1()
                .border_color(cx.theme().border)
                .rounded(px(6.))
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
        .size(px(AVATAR_SIZE_PX))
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
                .size(px(AVATAR_SIZE_PX))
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
    let show_captions = !cx.platform_info().is_mac() && !is_narrow(inputs.viewport_width);
    let font_size_px = cx.theme().font_size.as_f32();
    let layout = header_layout(
        inputs.viewport_width,
        font_size_px,
        show_captions,
        inputs.no_vpn,
    );
    let on_logo = on_navigate.clone();
    let on_avatar = on_profile_menu.clone();

    h_flex()
        .size_full()
        .h(px(HEADER_HEIGHT_PX))
        .flex_shrink_0()
        .items_center()
        .gap(px(layout.gap_px))
        .px(px(layout.padding_px))
        .overflow_hidden()
        .child(contain_header_button(wordmark(on_logo, cx)))
        .when(inputs.no_vpn, |this| {
            this.child(
                h_flex()
                    .w(px(layout.no_vpn_width_px))
                    .flex_none()
                    .items_center()
                    .child(no_vpn_badge("header-no-vpn", gpui_kit::Role::Status, cx)),
            )
        })
        .when(!layout.narrow, |this| {
            this.child(
                div()
                    .w(px(layout.nav_width_px))
                    .flex_none()
                    .overflow_hidden()
                    .child(
                        h_flex()
                            .id("header-nav")
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap(px(layout.nav_gap_px))
                            .restrict_scroll_to_axis()
                            .overflow_x_scroll()
                            .children(PRIMARY_NAV.iter().map(|destination| {
                                contain_header_button(nav_link(
                                    destination,
                                    format!("header-nav-{}", destination.id),
                                    is_active(destination, inputs.current_page),
                                    on_navigate.clone(),
                                    cx,
                                ))
                            }))
                            .test_support(),
                    ),
            )
        })
        .child(search_field(
            inputs.search,
            inputs.search_focused,
            layout.narrow,
            layout.search_width_px,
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
