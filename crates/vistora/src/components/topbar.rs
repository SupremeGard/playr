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
    AnyElement, App, Entity, Font, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, TextRun,
    Window, div, px, rems,
};

use crate::components::nav::{NavDestination, PRIMARY_NAV, is_active};
use crate::components::no_vpn::{NO_VPN_BADGE_WIDTH_REMS, NO_VPN_TEXT, no_vpn_badge};
use crate::components::sidebar::SelectHandler;
use crate::navigation::Page;
use crate::services::profile_service::Profile;
use crate::theme::{
    FONT_DISPLAY, FONT_UI, HEADER_HEIGHT_REMS, HEADER_PANEL_MAX_WIDTH_REMS, HIT_TARGET_MIN_PX,
    PAGE_PADDING_NARROW_REMS, PAGE_PADDING_TABLET_REMS, RADIUS_CARD_REMS, REM_BASE_PX,
    SEARCH_HEIGHT_REMS, SEARCH_TABLET_WIDTH_REMS, SEARCH_WIDTH_REMS, TABLET_BREAKPOINT_PX,
    TONAL_ALPHA, TONAL_HOVER_ALPHA, avatar_color, is_narrow, page_padding_rems,
};

pub(crate) const HEADER_HEIGHT_PX: f32 = HEADER_HEIGHT_REMS * REM_BASE_PX;
const HEADER_GAP_WIDE_PX: f32 = 1.875 * REM_BASE_PX;
const HEADER_GAP_COMPACT_PX: f32 = 0.75 * REM_BASE_PX;
const HEADER_GAP_NARROW_PX: f32 = 0.625 * REM_BASE_PX;
const HEADER_GAP_TIGHT_PX: f32 = 0.25 * REM_BASE_PX;
const NAV_GAP_WIDE_PX: f32 = 1.125 * REM_BASE_PX;
const NAV_GAP_COMPACT_PX: f32 = 0.5 * REM_BASE_PX;
const NAV_GAP_TIGHT_PX: f32 = 0.25 * REM_BASE_PX;
const NAV_LINK_PADDING_X_PX: f32 = 8.0;
const NAV_LINK_PADDING_TIGHT_PX: f32 = 4.0;
const NAV_LABEL_TEXT_SIZE_REMS: f32 = 0.90625;
const NAV_UNDERLINE_WIDTH_REMS: f32 = 2.25;
const PRIMARY_NAV_LINK_COUNT: usize = PRIMARY_NAV.len();
const PRIMARY_NAV_GAP_COUNT: f32 = 4.;
const WORDMARK_TEXT: &str = "VISTORA";
const WORDMARK_TEXT_SIZE_REMS: f32 = 1.1875;
const WORDMARK_BAR_WIDTH_REMS: f32 = 0.1875;
const WORDMARK_GAP_REMS: f32 = 0.5;
const NO_VPN_TEXT_SIZE_REMS: f32 = 0.75;
const NO_VPN_HORIZONTAL_PADDING_REMS: f32 = 1.0;
const NO_VPN_BORDER_PX: f32 = 2.0;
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
const SEARCH_WIDTH_MIN_PX: f32 = 4. * REM_BASE_PX;
const SEARCH_HEIGHT_PX: f32 = SEARCH_HEIGHT_REMS * REM_BASE_PX;
const AVATAR_SIZE_PX: f32 = HIT_TARGET_MIN_PX;
const CAPTION_BUTTON_PX: f32 = HIT_TARGET_MIN_PX;
const CAPTION_GAP_PX: f32 = 4.;
const CAPTION_CONTROLS_WIDTH_PX: f32 = CAPTION_BUTTON_PX * 3. + CAPTION_GAP_PX * 2.;
const SEARCH_PANEL_TOP_GAP_PX: f32 = 8.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HeaderLayout {
    pub(crate) narrow: bool,
    pub(crate) wide: bool,
    pub(crate) padding_px: f32,
    pub(crate) gap_px: f32,
    pub(crate) nav_gap_px: f32,
    pub(crate) nav_link_padding_px: f32,
    pub(crate) search_width_px: f32,
    pub(crate) search_right_px: f32,
    pub(crate) profile_right_px: f32,
    pub(crate) no_vpn_width_px: f32,
}

#[derive(Clone, Copy, Debug)]
struct HeaderTextMetrics {
    wordmark_width: f32,
    nav_content_widths: [f32; PRIMARY_NAV_LINK_COUNT],
    no_vpn_width: f32,
}

impl HeaderTextMetrics {
    #[must_use]
    fn measure(window: &Window, font_size_px: f32, no_vpn: bool) -> Self {
        let ui_semibold = Font {
            family: FONT_UI.into(),
            weight: FontWeight::SEMIBOLD,
            ..Default::default()
        };
        let wordmark_text_px = measure_text_px(
            window,
            WORDMARK_TEXT,
            Font {
                family: FONT_DISPLAY.into(),
                weight: FontWeight::BOLD,
                ..Default::default()
            },
            WORDMARK_TEXT_SIZE_REMS * font_size_px,
        );
        let wordmark_width =
            wordmark_text_px + (WORDMARK_BAR_WIDTH_REMS + WORDMARK_GAP_REMS) * font_size_px;
        let underline_width_px = NAV_UNDERLINE_WIDTH_REMS * font_size_px;
        let nav_content_widths = std::array::from_fn(|index| {
            let label_px = measure_text_px(
                window,
                PRIMARY_NAV[index].label,
                ui_semibold.clone(),
                NAV_LABEL_TEXT_SIZE_REMS * font_size_px,
            );
            label_px.max(underline_width_px)
        });
        let no_vpn_width = if no_vpn {
            let text_px = measure_text_px(
                window,
                NO_VPN_TEXT,
                ui_semibold,
                NO_VPN_TEXT_SIZE_REMS * font_size_px,
            );
            (text_px + NO_VPN_HORIZONTAL_PADDING_REMS * font_size_px + NO_VPN_BORDER_PX)
                .max(NO_VPN_BADGE_WIDTH_REMS * font_size_px)
        } else {
            0.0
        };
        Self {
            wordmark_width,
            nav_content_widths,
            no_vpn_width,
        }
    }
}

fn measure_text_px(window: &Window, text: &str, font: Font, font_size_px: f32) -> f32 {
    let run = TextRun {
        len: text.len(),
        font,
        ..Default::default()
    };
    window
        .text_system()
        .layout_line(text, px(font_size_px), &[run], None)
        .width
        .as_f32()
        .ceil()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HeaderMode {
    Narrow,
    Compact,
    Wide,
}

#[derive(Clone, Copy, Debug)]
struct HeaderWidths {
    viewport_width: f32,
    padding_px: f32,
    gap_px: f32,
    nav_gap_px: f32,
    nav_link_padding_px: f32,
    search_width_px: f32,
    gap_count: f32,
    logo_width_px: f32,
    no_vpn_width_px: f32,
    captions_width_px: f32,
    nav_content_widths_px: [f32; PRIMARY_NAV_LINK_COUNT],
}

struct HeaderWidthsInputs {
    viewport_width: f32,
    font_size_px: f32,
    captions_visible: bool,
    no_vpn: bool,
    metrics: HeaderTextMetrics,
    mode: HeaderMode,
}

impl HeaderWidths {
    fn new(inputs: HeaderWidthsInputs) -> Self {
        let HeaderWidthsInputs {
            viewport_width,
            font_size_px,
            captions_visible,
            no_vpn,
            metrics,
            mode,
        } = inputs;
        let narrow = mode == HeaderMode::Narrow;
        let gap_count = if narrow {
            2.0
        } else if captions_visible {
            4.0
        } else {
            3.0
        };
        let gap_count = if no_vpn { gap_count + 1.0 } else { gap_count };
        Self {
            viewport_width,
            padding_px: page_padding_rems(viewport_width) * font_size_px,
            gap_px: match mode {
                HeaderMode::Narrow => HEADER_GAP_NARROW_PX,
                HeaderMode::Compact => HEADER_GAP_COMPACT_PX,
                HeaderMode::Wide => HEADER_GAP_WIDE_PX,
            },
            nav_gap_px: match mode {
                HeaderMode::Wide => NAV_GAP_WIDE_PX,
                HeaderMode::Narrow | HeaderMode::Compact => NAV_GAP_COMPACT_PX,
            },
            nav_link_padding_px: NAV_LINK_PADDING_X_PX,
            search_width_px: match mode {
                HeaderMode::Wide => SEARCH_WIDTH_WIDE_PX,
                HeaderMode::Narrow | HeaderMode::Compact => SEARCH_WIDTH_COMPACT_PX,
            },
            gap_count,
            logo_width_px: metrics.wordmark_width,
            no_vpn_width_px: metrics.no_vpn_width,
            captions_width_px: if captions_visible && !narrow {
                CAPTION_CONTROLS_WIDTH_PX
            } else {
                0.0
            },
            nav_content_widths_px: metrics.nav_content_widths,
        }
    }

    fn fixed_without_nav_or_search_px(self) -> f32 {
        self.padding_px * 2.0
            + self.logo_width_px
            + self.no_vpn_width_px
            + AVATAR_SIZE_PX
            + self.captions_width_px
            + self.gap_px * self.gap_count
    }

    fn nav_available_px(self) -> f32 {
        self.viewport_width - self.fixed_without_nav_or_search_px() - self.search_width_px
    }

    fn nav_required_px(self) -> f32 {
        let links_px: f32 = self
            .nav_content_widths_px
            .into_iter()
            .map(|content_px| (content_px + self.nav_link_padding_px * 2.0).max(HIT_TARGET_MIN_PX))
            .sum();
        links_px + self.nav_gap_px * PRIMARY_NAV_GAP_COUNT
    }

    fn fits(self) -> bool {
        self.nav_available_px() >= self.nav_required_px()
    }

    fn search_budget_px(self) -> f32 {
        self.viewport_width - self.fixed_without_nav_or_search_px() - self.nav_required_px()
    }

    fn shrink_search_to_budget(&mut self) -> bool {
        if self.fits() {
            return true;
        }
        let budget = self.search_budget_px();
        if budget < SEARCH_WIDTH_MIN_PX {
            return false;
        }
        self.search_width_px = self.search_width_px.min(budget);
        true
    }

    fn compact_to_fit(&mut self, full_padding_px: f32, narrow_padding_px: f32) -> bool {
        if !self.fits() {
            self.search_width_px = self.search_width_px.min(SEARCH_WIDTH_COMPACT_PX);
        }
        if !self.fits() {
            self.gap_px = self.gap_px.min(HEADER_GAP_NARROW_PX);
        }
        if !self.fits() {
            self.nav_gap_px = NAV_GAP_TIGHT_PX;
        }
        if !self.fits() {
            self.nav_link_padding_px = NAV_LINK_PADDING_TIGHT_PX;
        }
        if !self.fits() {
            self.padding_px = self.padding_px.min(full_padding_px);
        }
        if self.shrink_search_to_budget() {
            return true;
        }
        self.gap_px = self.gap_px.min(HEADER_GAP_TIGHT_PX);
        if self.shrink_search_to_budget() {
            return true;
        }
        self.padding_px = self.padding_px.min(narrow_padding_px);
        self.shrink_search_to_budget()
    }

    fn into_layout(self, mode: HeaderMode) -> HeaderLayout {
        let narrow = mode == HeaderMode::Narrow;
        let wide = mode == HeaderMode::Wide;
        let caption_offset = if self.captions_width_px > 0.0 {
            self.gap_px + CAPTION_CONTROLS_WIDTH_PX
        } else {
            0.0
        };
        let profile_right_px = if narrow {
            self.padding_px
        } else {
            self.padding_px + caption_offset
        };
        let search_right_px = if narrow {
            self.padding_px
        } else {
            self.padding_px + caption_offset + self.gap_px + AVATAR_SIZE_PX
        };
        HeaderLayout {
            narrow,
            wide,
            padding_px: self.padding_px,
            gap_px: self.gap_px,
            nav_gap_px: self.nav_gap_px,
            nav_link_padding_px: self.nav_link_padding_px,
            search_width_px: self.search_width_px,
            search_right_px,
            profile_right_px,
            no_vpn_width_px: self.no_vpn_width_px,
        }
    }
}

impl HeaderLayout {
    #[must_use]
    pub(crate) fn search_panel_metrics_px(&self, viewport_width: f32) -> (f32, f32) {
        if self.narrow {
            let width = (viewport_width - self.padding_px * 2.).max(8.);
            (width, self.padding_px)
        } else {
            (
                self.search_width_px.max(SEARCH_WIDTH_COMPACT_PX),
                self.search_right_px,
            )
        }
    }
}

#[must_use]
pub(crate) fn header_layout(
    window: &Window,
    viewport_width: f32,
    font_size_px: f32,
    captions_allowed: bool,
    no_vpn: bool,
) -> HeaderLayout {
    let scale = (font_size_px / REM_BASE_PX).max(0.01);
    let logical_width = viewport_width / scale;
    let metrics = HeaderTextMetrics::measure(window, font_size_px, no_vpn);
    let mut mode = if is_narrow(logical_width) {
        HeaderMode::Narrow
    } else if logical_width >= TABLET_BREAKPOINT_PX {
        HeaderMode::Wide
    } else {
        HeaderMode::Compact
    };
    if mode != HeaderMode::Narrow {
        let mut widths = HeaderWidths::new(HeaderWidthsInputs {
            viewport_width,
            font_size_px,
            captions_visible: captions_allowed,
            no_vpn,
            metrics,
            mode,
        });
        let full_padding_px = widths
            .padding_px
            .min(PAGE_PADDING_TABLET_REMS * font_size_px);
        let narrow_padding_px = PAGE_PADDING_NARROW_REMS * font_size_px;
        if widths.compact_to_fit(full_padding_px, narrow_padding_px) {
            return widths.into_layout(mode);
        }
        mode = HeaderMode::Narrow;
    }
    let widths = HeaderWidths::new(HeaderWidthsInputs {
        viewport_width,
        font_size_px,
        captions_visible: captions_allowed && mode != HeaderMode::Narrow,
        no_vpn,
        metrics,
        mode,
    });
    widths.into_layout(mode)
}

#[must_use]
pub(crate) const fn search_panel_top_px() -> f32 {
    HEADER_HEIGHT_PX / 2. + SEARCH_HEIGHT_PX / 2. + SEARCH_PANEL_TOP_GAP_PX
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
        let _ = action;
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
        .flex_shrink_0()
        .px(px(0.0))
        .rounded(cx.theme().radius)
        .accessibility_label("Vistora home")
        .child(
            h_flex()
                .id("header-wordmark")
                .items_center()
                .gap(rems(WORDMARK_GAP_REMS))
                .test_support()
                .child(
                    div()
                        .id("header-wordmark-bar")
                        .w(rems(WORDMARK_BAR_WIDTH_REMS))
                        .h(rems(1.25))
                        .rounded_full_style(cx)
                        .flex_shrink_0()
                        .bg(cx.theme().primary)
                        .test_support(),
                )
                .child(
                    div()
                        .id("header-wordmark-text")
                        .font_family(FONT_DISPLAY)
                        .text_size(rems(WORDMARK_TEXT_SIZE_REMS))
                        .font_bold()
                        .text_color(cx.theme().foreground)
                        .child(WORDMARK_TEXT)
                        .test_support(),
                ),
        )
        .on_click(move |_, window, cx| on_navigate(Page::Home, window, cx))
}

fn nav_link(
    destination: &NavDestination,
    active: bool,
    link_padding_px: f32,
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
    let id = format!("header-nav-{}", destination.id);
    Button::new(id)
        .ghost()
        .h(px(HIT_TARGET_MIN_PX))
        .min_w(px(HIT_TARGET_MIN_PX))
        .px(px(link_padding_px))
        .rounded(cx.theme().radius)
        .toggled(active)
        .accessibility_label(destination.label)
        .child(
            v_flex()
                .items_center()
                .gap(rems(0.25))
                .child(
                    div()
                        .font_family(FONT_UI)
                        .text_size(rems(NAV_LABEL_TEXT_SIZE_REMS))
                        .font_semibold()
                        .text_color(color)
                        .whitespace_nowrap()
                        .child(destination.label),
                )
                .child(
                    div()
                        .w(rems(NAV_UNDERLINE_WIDTH_REMS))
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
) -> impl IntoElement + gpui_kit::Styled {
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
        .rounded(rems(RADIUS_CARD_REMS))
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
    field
        .test_support()
        .when(!narrow && width_px >= SEARCH_WIDTH_COMPACT_PX, |this| {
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

#[derive(Clone, Copy, Debug)]
struct AvatarMenuState {
    open: bool,
    show_tooltip: bool,
}

fn avatar_button(
    profile: &Profile,
    menu: AvatarMenuState,
    focus_handle: &gpui_kit::FocusHandle,
    on_profile_menu: ProfileMenuHandler,
    cx: &mut App,
) -> Button {
    let AvatarMenuState { open, show_tooltip } = menu;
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
        .when(show_tooltip, |this| this.tooltip("Profile menu"))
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
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let captions_allowed = !cx.platform_info().is_mac();
    let font_size_px = cx.theme().font_size.as_f32();
    let layout = header_layout(
        window,
        inputs.viewport_width,
        font_size_px,
        captions_allowed,
        inputs.no_vpn,
    );
    let show_captions = captions_allowed && !layout.narrow;
    let on_logo = on_navigate.clone();
    let on_avatar = on_profile_menu.clone();

    h_flex()
        .w(px(inputs.viewport_width))
        .min_w_0()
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
                    .min_w(px(layout.no_vpn_width_px))
                    .flex_none()
                    .items_center()
                    .child(no_vpn_badge("header-no-vpn", gpui_kit::Role::Status, cx)),
            )
        })
        .when(!layout.narrow, |this| {
            this.child(
                div().flex_1().min_w_0().overflow_hidden().child(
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
                                is_active(destination, inputs.current_page),
                                layout.nav_link_padding_px,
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
            AvatarMenuState {
                open: inputs.profile_menu_open,
                show_tooltip: inputs.current_page != Page::Player && !inputs.profile_menu_open,
            },
            inputs.avatar_focus,
            on_avatar,
            cx,
        )))
        .when(show_captions, |this| this.child(caption_controls()))
        .into_any_element()
}

#[cfg(all(test, feature = "vistora-tests"))]
mod tests {
    use std::rc::Rc;

    use gpui_kit::base::Root;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, FocusHandle, Render, TestAppContext, Window, div, size,
    };

    use super::*;

    struct AvatarHarness {
        profile: Profile,
        focus: FocusHandle,
        open: bool,
        show_tooltip: bool,
    }

    impl Render for AvatarHarness {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let on_profile_menu: ProfileMenuHandler = Rc::new(|_, _| {});
            div().size_full().child(avatar_button(
                &self.profile,
                AvatarMenuState {
                    open: self.open,
                    show_tooltip: self.show_tooltip,
                },
                &self.focus,
                on_profile_menu,
                cx,
            ))
        }
    }

    struct SearchFieldHarness;

    impl Render for SearchFieldHarness {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[gpui_kit::test]
    fn search_field_uses_rem_card_radius_that_scales_with_text_zoom(cx: &mut TestAppContext) {
        use std::cell::RefCell;

        use gpui_kit::Styled as _;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::apply(cx);
        });
        let input_slot: Rc<RefCell<Option<gpui_kit::Entity<InputState>>>> =
            Rc::new(RefCell::new(None));
        let slot = Rc::clone(&input_slot);
        let handle = cx.open_window(size(px(800.0), px(600.0)), |window, cx| {
            let input = cx.new(|cx| InputState::new(window, cx));
            *slot.borrow_mut() = Some(input);
            let view = cx.new(|_| SearchFieldHarness);
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, _window, cx| {
            let input = input_slot
                .borrow()
                .clone()
                .expect("search field test creates an input entity");
            let mut field = search_field(&input, false, false, 320.0, cx);
            let radius = field
                .style()
                .corner_radii
                .top_left
                .expect("search field top-left radius");
            assert_eq!(
                radius.to_pixels(px(crate::theme::text_scale_font_px(100))),
                px(12.0)
            );
            assert_eq!(
                radius.to_pixels(px(crate::theme::text_scale_font_px(150))),
                px(18.0)
            );
        })
        .expect("render search field");
    }

    #[gpui_kit::test]
    fn avatar_tooltip_is_suppressed_while_player_is_active_or_menu_open(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::apply(cx);
        });
        for (show_tooltip, expected) in [(true, Some("Profile menu")), (false, None)] {
            let mut slot = None;
            let handle = cx.open_window(size(px(1024.0), px(640.0)), |window, cx| {
                let view = cx.new(|cx| AvatarHarness {
                    profile: Profile::new(""),
                    focus: cx.focus_handle(),
                    open: !show_tooltip,
                    show_tooltip,
                });
                slot = Some(view.clone());
                Root::new(view, window, cx)
            });
            cx.run_until_parked();
            cx.update_window(handle.into(), |_, window, cx| {
                window.render_frame(cx);
                window.render_frame(cx);
                assert_eq!(
                    window.find("header-profile-menu").description(),
                    expected,
                    "show_tooltip={show_tooltip}: avatar tooltip visibility"
                );
            })
            .expect("render avatar tooltip test");
        }
    }
}
