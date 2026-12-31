use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::{
    App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div, px, rems,
};

use super::super::app::{PageHandlers, VistoraView};
use super::super::app_helpers::{StatusKind, StatusMessage};
use super::super::components;
use super::super::components::controls::{ToastKind, popover_panel, status_toast};
use super::super::navigation::Page;
use super::super::pages;
use super::super::theme::{NOTIFICATIONS_PANEL_WIDTH_REMS, is_narrow};
use super::{HeaderOverlayInputs, HeaderOverlays};

impl VistoraView {
    pub(crate) fn render_header_overlays(
        &self,
        inputs: HeaderOverlayInputs<'_>,
        window: &Window,
        cx: &mut App,
    ) -> HeaderOverlays {
        let show_captions = !cx.platform_info().is_mac() && !is_narrow(inputs.viewport_width);
        let font_size_px = cx.theme().font_size.as_f32();
        let header_height = px(components::topbar::HEADER_HEIGHT_PX);
        let search_top = px(components::topbar::search_panel_top_px());
        let (search_width_px, search_right_px) = components::topbar::search_panel_metrics_px(
            window,
            inputs.viewport_width,
            font_size_px,
            show_captions,
            inputs.no_vpn,
        );
        let profile_right_px = components::topbar::profile_menu_right_px(
            window,
            inputs.viewport_width,
            font_size_px,
            show_captions,
            inputs.no_vpn,
        );
        let search = (inputs.show_overlays && inputs.search_focused && self.page != Page::Player)
            .then(|| {
                div()
                    .absolute()
                    .top(search_top)
                    .right(px(search_right_px))
                    .w(px(search_width_px))
                    .child(self.render_search_panel_row(inputs.handlers, cx))
                    .into_any_element()
            });
        let profile_menu = (inputs.show_overlays && inputs.profile_menu_open).then(|| {
            div()
                .absolute()
                .top(header_height)
                .right(px(profile_right_px))
                .child(self.render_profile_menu_row(
                    inputs.on_select,
                    inputs.on_notifications.clone(),
                    cx,
                ))
                .into_any_element()
        });
        let notifications = (inputs.show_overlays && inputs.notifications_open).then(|| {
            div()
                .absolute()
                .top(header_height)
                .right(px(profile_right_px))
                .child(Self::render_notifications_panel(cx))
                .into_any_element()
        });
        let status = if inputs.show_overlays {
            inputs.status.map(|status| {
                div()
                    .absolute()
                    .bottom(rems(5.5))
                    .left_0()
                    .right_0()
                    .child(Self::render_status_row(&status, inputs.padding_rems, cx))
                    .into_any_element()
            })
        } else {
            None
        };
        HeaderOverlays {
            search,
            profile_menu,
            notifications,
            status,
        }
    }

    pub(crate) fn render_palette_panel(
        &self,
        on_run: components::command_palette::PaletteRunHandler,
        viewport_height: f32,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        components::command_palette::render(
            &components::command_palette::PaletteInputs {
                input: &self.palette_ctl.palette_input,
                commands: &self.palette_ctl.palette_commands,
                state: &self.palette_ctl.palette,
                scroll: &self.palette_ctl.palette_scroll,
                viewport_height,
            },
            on_run,
            cx,
        )
        .into_any_element()
    }

    pub(crate) fn render_notifications_panel(cx: &mut App) -> gpui_kit::AnyElement {
        let panel = popover_panel(cx)
            .id("notifications-panel")
            .role(gpui_kit::Role::Status)
            .aria_label("No notifications yet. Activity and alerts will show up here.")
            .flex_row()
            .w(rems(NOTIFICATIONS_PANEL_WIDTH_REMS))
            .flex_shrink_0()
            .items_start()
            .gap_3()
            .p_4()
            .test_support()
            .child(
                Icon::new(IconName::Bell)
                    .size_5()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child("No notifications yet"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Activity and alerts will show up here."),
                    ),
            );
        panel.into_any_element()
    }

    pub(crate) fn render_search_panel_row(
        &self,
        handlers: &PageHandlers,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let query = self.search_ctl.input.read(cx).value().to_string();
        let inputs = components::search_panel::SearchPanelInputs {
            query: &query,
            state: &self.search_ctl.state,
            results: &self.search_ctl.results,
            recents: &self.search_ctl.recent,
            local_items: &self.library_ctl.library,
            on_recent: handlers.recent_search.clone(),
            on_clear_recents: handlers.clear_search_recents.clone(),
            on_open: handlers.search_open.clone(),
            on_play: handlers.search_play.clone(),
            on_play_link: handlers.play_search_link.clone(),
            on_download_link: handlers.download_search_link.clone(),
        };
        div()
            .w_full()
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .child(components::search_panel::render(&inputs, cx))
            .into_any_element()
    }

    pub(crate) fn render_player_search_row(
        &self,
        handlers: &PageHandlers,
        viewport_width: f32,
        window: &Window,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let show_captions = !cx.platform_info().is_mac() && !is_narrow(viewport_width);
        let font_size_px = cx.theme().font_size.as_f32();
        let (search_width_px, search_right_px) = components::topbar::search_panel_metrics_px(
            window,
            viewport_width,
            font_size_px,
            show_captions,
            self.no_vpn_indicator_visible(),
        );
        h_flex()
            .w_full()
            .flex_shrink_0()
            .justify_end()
            .pr(px(search_right_px))
            .bg(cx.theme().background)
            .child(
                div()
                    .w(px(search_width_px))
                    .child(self.render_search_panel_row(handlers, cx)),
            )
            .into_any_element()
    }

    pub(crate) fn render_profile_menu_row(
        &self,
        on_navigate: components::sidebar::SelectHandler,
        on_notifications: components::topbar::NotificationsHandler,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        components::profile_menu::render(
            &components::profile_menu::ProfileMenuInputs {
                profile: &self.profiles_ctl.current_profile,
                on_navigate,
                on_notifications,
                first_item_focus: &self.profile_menu_focus,
            },
            cx,
        )
    }

    pub(crate) fn render_status_row(
        status: &StatusMessage,
        padding_rems: f32,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let kind = match status.kind {
            StatusKind::Info => ToastKind::Info,
            StatusKind::Error => ToastKind::Error,
        };
        h_flex()
            .w_full()
            .justify_center()
            .px(rems(padding_rems))
            .child(
                h_flex()
                    .w_full()
                    .max_w(rems(44.0))
                    .min_w_0()
                    .justify_center()
                    .child(status_toast(&status.text, kind, cx)),
            )
            .into_any_element()
    }

    pub(crate) fn render_pin_gate(
        &self,
        entity: &Entity<Self>,
        cx: &mut App,
    ) -> Option<gpui_kit::AnyElement> {
        let gate = self.profiles_ctl.pin_gate.as_ref()?;
        let on_unlock: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |window, cx| {
                entity.update(cx, |view, cx| view.submit_pin_gate(window, cx));
            })
        };
        let on_switch: pages::settings::PinGateSwitchHandler = {
            let entity = entity.clone();
            Rc::new(move |slug, _window, cx| {
                entity.update(cx, |view, cx| {
                    view.switch_profile_from_pin_gate(slug, cx);
                });
            })
        };
        Some(
            pages::settings::render_pin_gate(
                &pages::settings::PinGateInputs {
                    label: &gate.label,
                    message: gate.message.as_deref(),
                    corrupt: gate.corrupt,
                    verifying: gate.verifying,
                    input: &self.profiles_ctl.pin_gate_input,
                    gated_slug: &gate.slug,
                    profiles: &self.profiles_ctl.profiles,
                    on_unlock,
                    on_switch,
                },
                cx,
            )
            .into_any_element(),
        )
    }

    pub(crate) fn render_gated_content(
        &self,
        handlers: &PageHandlers,
        window: &mut Window,
        cx: &mut App,
        pin_gate_active: bool,
    ) -> gpui_kit::AnyElement {
        if pin_gate_active {
            return div().into_any_element();
        }
        let content = self.render_page(handlers, window, cx);
        if self.page == Page::Player {
            div().h_full().child(content).into_any_element()
        } else {
            content
        }
    }
}
