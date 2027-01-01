use gpui_kit::TestSupportExt as _;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    AnyElement, App, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, deferred, div, rems,
};

use crate::components::controls::popover_panel;
use crate::components::sidebar::SelectHandler;
use crate::components::topbar::NotificationsHandler;
use crate::navigation::Page;
use crate::services::profile_service::Profile;
use crate::state::settings_form_state::{SettingsNavigationState, SettingsTab};
use crate::state::ui_copy::CONTINUE_WATCHING_LABEL;
use crate::theme::PROFILE_MENU_WIDTH_REMS;

pub(crate) struct ProfileMenuInputs<'a> {
    pub(crate) profile: &'a Profile,
    pub(crate) on_navigate: SelectHandler,
    pub(crate) on_notifications: NotificationsHandler,
    pub(crate) first_item_focus: &'a FocusHandle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ProfileNavItem {
    id: &'static str,
    label: &'static str,
    page: Page,
}

const PROFILE_NAV_ITEMS: &[ProfileNavItem] = &[
    ProfileNavItem {
        id: "profile-menu-activity",
        label: "Activity and stats",
        page: Page::Statistics,
    },
    ProfileNavItem {
        id: "profile-menu-continue",
        label: CONTINUE_WATCHING_LABEL,
        page: Page::ContinueWatching,
    },
    ProfileNavItem {
        id: "profile-menu-history",
        label: "History",
        page: Page::History,
    },
    ProfileNavItem {
        id: "profile-menu-library",
        label: "Local library",
        page: Page::Library,
    },
];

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
        .children(PROFILE_NAV_ITEMS.iter().enumerate().map(|(index, item)| {
            let button = nav_item(item, inputs.on_navigate.clone(), cx);
            if index == 0 {
                button.track_focus(inputs.first_item_focus)
            } else {
                button
            }
        }))
        .child(separator(cx))
        .child(
            menu_item("header-notifications", "Notifications", cx).on_click({
                let on_notifications = inputs.on_notifications.clone();
                move |_, window, cx| on_notifications(window, cx)
            }),
        )
        .child(
            menu_item("profile-menu-settings", "My settings", cx).on_click({
                let on_navigate = inputs.on_navigate.clone();
                move |_, window, cx| {
                    SettingsNavigationState::request_tab(cx, SettingsTab::General);
                    on_navigate(Page::Settings, window, cx);
                }
            }),
        )
        .child(
            menu_item("profile-menu-switch", "Switch profile", cx).on_click({
                let on_navigate = inputs.on_navigate.clone();
                move |_, window, cx| {
                    SettingsNavigationState::request_profiles_with_focus(cx);
                    on_navigate(Page::Settings, window, cx);
                }
            }),
        );
    deferred(panel).with_priority(1).into_any_element()
}

fn nav_item(item: &ProfileNavItem, on_navigate: SelectHandler, cx: &mut App) -> Button {
    let page = item.page;
    menu_item(item.id, item.label, cx).on_click(move |_, window, cx| on_navigate(page, window, cx))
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

#[cfg(all(test, feature = "vistora-tests"))]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use gpui_kit::base::Root;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Bounds, Context, ElementId, Entity, IntoElement, Pixels, Render,
        TestAppContext, Window, WindowHandle, canvas, div, px, size,
    };

    use super::*;
    use crate::services::profile_service::Profile;

    const PROFILE_MENU_TOP_INSET_PX: f32 = 68.0;
    const PROFILE_MENU_RIGHT_INSET_PX: f32 = 16.0;

    #[test]
    fn profile_nav_items_keep_exact_order_ids_labels_and_pages() {
        let items: Vec<(&str, &str, Page)> = PROFILE_NAV_ITEMS
            .iter()
            .map(|item| (item.id, item.label, item.page))
            .collect();
        assert_eq!(
            items,
            [
                (
                    "profile-menu-activity",
                    "Activity and stats",
                    Page::Statistics
                ),
                (
                    "profile-menu-continue",
                    CONTINUE_WATCHING_LABEL,
                    Page::ContinueWatching
                ),
                ("profile-menu-history", "History", Page::History),
                ("profile-menu-library", "Local library", Page::Library),
            ]
        );
    }

    fn layer_probe(target: &'static str, observed: Rc<Cell<Option<bool>>>) -> impl IntoElement {
        canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                let visible =
                    gpui_kit::base::test_support::find(window, &[], &ElementId::from(target))
                        .is_some_and(|snapshot| snapshot.visible());
                observed.set(Some(visible));
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .w(px(1.0))
        .h(px(1.0))
    }

    struct ProfileMenuHarness {
        profile: Profile,
        first_item_focus: FocusHandle,
        navigated: Rc<RefCell<Vec<Page>>>,
        notifications: Rc<Cell<u32>>,
        layer_probe_saw_panel_in_base: Rc<Cell<Option<bool>>>,
    }

    impl Render for ProfileMenuHarness {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let navigated = Rc::clone(&self.navigated);
            let on_navigate: SelectHandler = Rc::new(move |page, _, _| {
                navigated.borrow_mut().push(page);
            });
            let notifications = Rc::clone(&self.notifications);
            let on_notifications: NotificationsHandler = Rc::new(move |_, _| {
                notifications.set(notifications.get() + 1);
            });
            let inputs = ProfileMenuInputs {
                profile: &self.profile,
                on_navigate,
                on_notifications,
                first_item_focus: &self.first_item_focus,
            };
            div()
                .size_full()
                .child(
                    div()
                        .absolute()
                        .top(px(PROFILE_MENU_TOP_INSET_PX))
                        .right(px(PROFILE_MENU_RIGHT_INSET_PX))
                        .child(render(&inputs, cx)),
                )
                .child(layer_probe(
                    "profile-menu-panel",
                    Rc::clone(&self.layer_probe_saw_panel_in_base),
                ))
        }
    }

    struct ProfileMenuWindow {
        handle: WindowHandle<Root>,
        view: Entity<ProfileMenuHarness>,
    }

    fn open_profile_menu_window(
        cx: &mut TestAppContext,
        width: f32,
        height: f32,
    ) -> ProfileMenuWindow {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::apply(cx);
            cx.set_reduce_motion(true);
        });
        let window_size = size(px(width), px(height));
        let mut slot = None;
        let handle = cx.open_window(window_size, |window, cx| {
            let view = cx.new(|cx| ProfileMenuHarness {
                profile: Profile::new(""),
                first_item_focus: cx.focus_handle(),
                navigated: Rc::new(RefCell::new(Vec::new())),
                notifications: Rc::new(Cell::new(0)),
                layer_probe_saw_panel_in_base: Rc::new(Cell::new(None)),
            });
            slot = Some(view.clone());
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        ProfileMenuWindow {
            handle,
            view: slot.expect("profile menu harness view"),
        }
    }

    fn render_profile_frames(window: &mut Window, cx: &mut App) {
        window.render_frame(cx);
        window.render_frame(cx);
    }

    fn assert_profile_menu_fits(window: &Window, context: &str) -> Bounds<Pixels> {
        let viewport = window.viewport_size();
        let panel = window.find("profile-menu-panel").bounds();
        assert!(
            window.find("profile-menu-panel").visible(),
            "{context}: profile menu panel must paint"
        );
        assert!(
            panel.left() >= px(0.0)
                && panel.top() >= px(PROFILE_MENU_TOP_INSET_PX - 1.0)
                && panel.right() <= viewport.width
                && panel.bottom() <= viewport.height,
            "{context}: profile menu panel must fit inside the viewport; panel={panel:?} viewport={viewport:?}"
        );
        panel
    }

    #[gpui_kit::test]
    fn profile_menu_paints_in_overlay_layer_and_items_remain_clickable(cx: &mut TestAppContext) {
        let harness = open_profile_menu_window(cx, 1024.0, 640.0);
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_profile_frames(window, cx);
            let panel = assert_profile_menu_fits(window, "1024x640");
            assert_eq!(
                harness.view.read(cx).layer_probe_saw_panel_in_base.get(),
                Some(false),
                "profile menu panel must paint in the deferred overlay layer above native video"
            );
            window.click("profile-menu-settings", cx);
            assert_eq!(
                harness.view.read(cx).navigated.borrow().as_slice(),
                [Page::Settings],
                "profile menu items receive clicks while painted in the overlay layer"
            );
            assert!(panel.right() <= px(1024.0) && panel.bottom() <= px(640.0));
        })
        .expect("render profile menu overlay test");
    }

    #[gpui_kit::test]
    fn profile_menu_fits_compact_viewport(cx: &mut TestAppContext) {
        let harness = open_profile_menu_window(cx, 390.0, 800.0);
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_profile_frames(window, cx);
            let panel = assert_profile_menu_fits(window, "390x800");
            assert_eq!(
                harness.view.read(cx).layer_probe_saw_panel_in_base.get(),
                Some(false),
                "compact profile menu panel still paints in the deferred overlay layer"
            );
            assert!(
                panel.left() >= px(0.0) && panel.right() <= px(390.0),
                "compact profile menu stays horizontally inside the window; panel={panel:?}"
            );
        })
        .expect("render compact profile menu test");
    }
}
