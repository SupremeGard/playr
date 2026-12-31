use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::InteractiveElement as _;
use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::TitleBar;
use gpui_kit::component::WindowExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Bounds, Context, FocusHandle, IntoElement, ParentElement as _, Pixels, Render, Styled as _,
    Subscription, Task, Window,
};

#[cfg(test)]
use super::app_helpers::{
    CHROME_IDLE_HIDE, SEARCH_DEBOUNCE, STALL_POLL_THRESHOLD, apply_seek_drag, chrome_visible,
    external_handoff_should_close_player, is_same_play_request, mark_unavailable_by_id,
    navigation_away_should_close_player, player_chrome_desired, resolve_player_return_page,
    search_debounce_should_fire, seeded_player_prefs, toggle_autoplay_next_episode,
};
use super::app_helpers::{STATUS_TOAST_DURATION, StatusMessage, mini_player_should_show};
pub(crate) use super::app_helpers::{
    UpNextDecision, UpNextPending, UpNextTick, close_player_should_record_history,
    is_audio_only_target, should_record_outgoing_facts, stall_should_flag, up_next_arm_action,
    up_next_should_play_now, up_next_tick,
};
use super::components;
use super::navigation::Page;
use super::pages;
use super::persistence::PersistQueue;
use super::player_shell::PlayerShellState;
#[cfg(test)]
use super::services::MediaRef;
use super::services::ProfileContext;
use super::services::downloads_service::DownloadRuntime;
#[cfg(test)]
use super::services::playback_decision::FallbackReason;
#[cfg(test)]
use super::services::remux_service;
use super::services::settings_service::VpnProtection;
use super::services::system_integration::SystemIntegration;
use super::state::collections_state::CollectionsState;
use super::state::details_state::DetailsState;
use super::state::downloads_state::DownloadsState;
use super::state::explore_state::ExploreState;
use super::state::history_state::HistoryState;
use super::state::home_state::HomeState;
use super::state::library_state::LibraryState;
use super::state::navigation_state::NavigationHistory;
use super::state::palette_state::PaletteShellState;
#[cfg(test)]
use super::state::player_ui_state::{PlayerUiState, SeekDragEvent};
use super::state::profiles_state::ProfilesState;
use super::state::search_state::ShellSearchState;
use super::state::settings_form_state::SettingsFormState;
use super::state::trending_state::TrendingState;
use super::state::watchlist_state::WatchlistState;

/// Root application view.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent window/overlay boolean flags for runtime presentation and accessibility state"
)]
pub struct VistoraView {
    pub(crate) page: Page,
    pub(crate) focus: FocusHandle,
    pub(crate) avatar_focus: FocusHandle,
    pub(crate) profile_menu_focus: FocusHandle,
    pub(crate) details_back_focus: FocusHandle,
    pub(crate) allow_no_vpn_focus: FocusHandle,
    pub(crate) navigation: NavigationHistory,
    pub(crate) env_reduce_motion: bool,
    pub(crate) system_reduce_motion: bool,
    pub(crate) root_underlay_active: bool,
    pub(crate) window_was_active: bool,
    pub(crate) shortcuts_overlay_open: bool,
    pub(crate) shortcuts_overlay_prior_focus: Option<FocusHandle>,
    pub(crate) shortcuts_overlay_focus: FocusHandle,
    pub(crate) shortcuts_overlay_scroll: gpui_kit::ScrollHandle,
    pub(crate) player_chrome_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(crate) player_page_height: Rc<Cell<Option<Pixels>>>,
    pub(crate) player_seek_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(crate) _subscriptions: Vec<Subscription>,
    pub(crate) search_debounce_task: Option<Task<()>>,
    pub(crate) history_ctl: HistoryState,
    pub(crate) downloads_ctl: DownloadsState,
    pub(crate) downloads_runtime: DownloadRuntime,
    pub(crate) library_ctl: LibraryState,
    pub(crate) search_ctl: ShellSearchState,
    pub(crate) palette_ctl: PaletteShellState,
    pub(crate) details_ctl: DetailsState,
    pub(crate) trending_ctl: TrendingState,
    pub(crate) explore_ctl: ExploreState,
    pub(crate) settings_ctl: SettingsFormState,
    pub(crate) player_ctl: PlayerShellState,
    pub(crate) watchlist_ctl: WatchlistState,
    pub(crate) collections_ctl: CollectionsState,
    pub(crate) home_ctl: HomeState,
    pub(crate) status: Option<StatusMessage>,
    pub(crate) status_generation: u64,
    pub(crate) status_task: Option<Task<()>>,
    pub(crate) profiles_ctl: ProfilesState,
    pub(crate) persistence: PersistQueue,
    pub(crate) system_integration: SystemIntegration,
    pub(crate) media_commands_task: Option<Task<()>>,
    #[cfg(all(test, feature = "vistora-tests"))]
    pub(crate) test_quit_requests: Rc<Cell<usize>>,
    #[cfg(all(test, feature = "vistora-tests"))]
    pub(crate) test_share_start: Option<crate::app_downloads::test_support::ShareStartFactory>,
}

impl VistoraView {
    pub(crate) fn apply_accessibility_settings(&mut self, cx: &mut Context<Self>) {
        let accessibility = self.settings_ctl.settings.accessibility.clone().sanitized();
        self.settings_ctl.settings.accessibility = accessibility.clone();
        super::theme::apply_accessibility(cx, &accessibility);
        let effective = accessibility
            .reduce_motion
            .effective(self.system_reduce_motion, self.env_reduce_motion);
        cx.set_reduce_motion(effective);
    }

    fn prepare_native_player_surface(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        pin_gate_active: bool,
    ) -> (bool, bool) {
        let sheet_open = window.has_active_sheet(cx);
        let show_mini_player = !pin_gate_active
            && mini_player_should_show(self.player_ctl.backend.is_mounted(), self.page);
        let native_underlay = self.player_ctl.backend.uses_native_underlay() && !sheet_open;
        let player_underlay = native_underlay
            && self.page == Page::Player
            && self.player_ctl.ui.can_embed
            && !pin_gate_active;
        let mini_underlay = native_underlay && show_mini_player;
        let underlay_visible = player_underlay || mini_underlay;
        if self.root_underlay_active != underlay_visible {
            self.root_underlay_active = underlay_visible;
            super::theme::set_root_underlay(window, cx, underlay_visible);
        }
        self.player_ctl
            .backend
            .sync_native_underlay_visible(underlay_visible);
        let presentation_visible =
            !pin_gate_active && !sheet_open && (self.page == Page::Player || show_mini_player);
        self.player_ctl
            .backend
            .sync_presentation_visible(presentation_visible, cx);
        (show_mini_player, underlay_visible)
    }

    fn render_header_chrome(
        &self,
        entity: &gpui_kit::Entity<Self>,
        handlers: &PageHandlers,
        inputs: HeaderChromeInputs<'_>,
        cx: &mut Context<Self>,
    ) -> (gpui_kit::AnyElement, super::app_render::HeaderOverlays) {
        let window = inputs.window;
        let on_profile_menu = Self::build_profile_menu_handler(entity);
        let no_vpn = self.no_vpn_indicator_visible();
        let header = components::topbar::render_header(
            &components::topbar::HeaderInputs {
                search: &self.search_ctl.input,
                profile: &self.profiles_ctl.current_profile,
                current_page: self.page,
                viewport_width: inputs.viewport_width,
                search_focused: inputs.search_focused,
                profile_menu_open: self.palette_ctl.profile_menu_open,
                no_vpn,
                avatar_focus: &self.avatar_focus,
            },
            Rc::clone(&inputs.on_select),
            on_profile_menu,
            window,
            cx,
        );
        let overlays = self.render_header_overlays(
            super::app_render::HeaderOverlayInputs {
                handlers,
                on_select: inputs.on_select,
                on_notifications: inputs.on_notifications,
                viewport_width: inputs.viewport_width,
                padding_rems: inputs.padding_rems,
                search_focused: inputs.search_focused,
                profile_menu_open: self.palette_ctl.profile_menu_open,
                no_vpn,
                notifications_open: self.palette_ctl.notifications_open,
                status: inputs.status,
                show_overlays: inputs.show_overlays,
            },
            window,
            cx,
        );
        (header, overlays)
    }

    fn shell_root(&self, window: &Window, cx: &mut Context<Self>) -> gpui_kit::Div {
        v_flex()
            .relative()
            .track_focus(&self.focus)
            .key_context(self.root_key_context(window, cx))
            .on_action(cx.listener(Self::on_quit))
            .on_action(cx.listener(Self::on_focus_palette))
            .on_key_down(cx.listener(Self::on_palette_key_down))
            .on_key_down(cx.listener(Self::on_shell_key_down))
            .on_key_down(cx.listener(Self::on_player_shortcut_key_down))
            .on_key_up(cx.listener(Self::on_player_shortcut_key_up))
            .on_mouse_move(cx.listener(Self::on_pointer_move))
            .on_mouse_down(
                gpui_kit::MouseButton::Left,
                cx.listener(Self::on_player_pointer_down),
            )
    }

    pub(crate) fn set_status(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.show_status(StatusMessage::info(text), cx);
    }

    pub(crate) fn set_status_error(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.show_status(StatusMessage::error(text), cx);
    }

    fn show_status(&mut self, status: StatusMessage, cx: &mut Context<Self>) {
        self.status = Some(status);
        self.schedule_status_dismiss(cx);
    }

    pub(crate) fn schedule_status_dismiss(&mut self, cx: &mut Context<Self>) {
        self.status_generation = self.status_generation.wrapping_add(1);
        let generation = self.status_generation;
        self.status_task.take();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(STATUS_TOAST_DURATION).await;
            let _ = this.update(cx, |view, cx| {
                if view.status_generation == generation && view.status.take().is_some() {
                    cx.notify();
                }
            });
        });
        self.status_task = Some(task);
    }

    /// The boot-resolved explicit profile context, or `None` while boot-blocked.
    #[must_use]
    pub const fn profile_ctx(&self) -> Option<&ProfileContext> {
        self.profiles_ctl.profile_ctx.as_ref()
    }

    #[must_use]
    pub(crate) fn has_tmdb_key_snapshot(&self) -> bool {
        self.profile_ctx().is_some() && self.settings_ctl.has_tmdb_key_snapshot()
    }

    #[must_use]
    pub(crate) fn has_active_unprotected_torrents(&self) -> bool {
        !self.downloads_ctl.unprotected_entries.is_empty()
            || !self.downloads_ctl.unprotected_shares.is_empty()
            || matches!(
                self.player_ctl.served_vpn_protection,
                Some(VpnProtection::Unprotected)
            )
    }

    #[must_use]
    pub(crate) fn no_vpn_indicator_visible(&self) -> bool {
        self.has_active_unprotected_torrents()
            || (self.settings_ctl.settings.allow_torrents_without_vpn
                && self
                    .details_ctl
                    .diagnostics
                    .as_ref()
                    .is_some_and(|diagnostics| !diagnostics.vpn_connected))
    }
}

struct HeaderChromeInputs<'a> {
    window: &'a Window,
    on_select: components::sidebar::SelectHandler,
    on_notifications: components::topbar::NotificationsHandler,
    viewport_width: f32,
    padding_rems: f32,
    search_focused: bool,
    status: Option<StatusMessage>,
    show_overlays: bool,
}

pub(crate) struct PageHandlers {
    pub(crate) open: components::poster_card::OpenHandler,
    pub(crate) watch: components::poster_card::WatchlistHandler,
    pub(crate) play: components::poster_card::PlayHandler,
    pub(crate) set_filters: components::filter_bar::SetFiltersHandler,
    pub(crate) set_search_filters: components::filter_bar::SetFiltersHandler,
    pub(crate) set_explore_source: pages::explore::SetSourceHandler,
    pub(crate) load_more_explore: pages::explore::LoadMoreHandler,
    pub(crate) save_filter_preset: components::filter_bar::SavePresetHandler,
    pub(crate) delete_filter_preset: components::filter_bar::DeletePresetHandler,
    pub(crate) recent_search: components::search_panel::RecentHandler,
    pub(crate) clear_search_recents: components::search_panel::ClearRecentsHandler,
    pub(crate) profile_action: pages::settings::ProfileActionHandler,
    pub(crate) storage_action: pages::settings::StorageActionHandler,
    pub(crate) collection_action: components::collections::CollectionActionHandler,
    pub(crate) save_settings: pages::settings::SettingsHandler,
    pub(crate) cycle_quality: pages::settings::SettingsHandler,
    pub(crate) cycle_playback: pages::settings::SettingsHandler,
    pub(crate) toggle_autoplay: pages::settings::SettingsHandler,
    pub(crate) cycle_autoplay_countdown: pages::settings::SettingsHandler,
    pub(crate) playback_settings: pages::settings::PlaybackSettingsHandlers,
    pub(crate) cycle_subtitle_size: pages::settings::SettingsHandler,
    pub(crate) subtitle_delay_down: pages::settings::SettingsHandler,
    pub(crate) subtitle_delay_up: pages::settings::SettingsHandler,
    pub(crate) subtitle_style: pages::settings::SubtitleStyleHandlers,
    pub(crate) audio_settings: pages::settings::AudioSettingsHandlers,
    pub(crate) capture_settings: pages::settings::CaptureSettingsHandlers,
    pub(crate) accessibility_settings: pages::settings::AccessibilitySettingsHandlers,
    pub(crate) shortcut_settings: pages::settings::ShortcutSettingsHandlers,
    pub(crate) transfer_settings: pages::settings::TransferSettingsHandlers,
    pub(crate) report: pages::details::ReportHandler,
    pub(crate) rate: pages::details::RatingHandler,
    pub(crate) player: pages::player::PlayerHandler,
    pub(crate) rescan_library: pages::library::RescanHandler,
    pub(crate) cancel_library_scan: pages::library::RescanHandler,
    pub(crate) toggle_duplicate_view: pages::library::RescanHandler,
    pub(crate) toggle_hash_duplicates: pages::library::RescanHandler,
    pub(crate) hash_duplicate_action: pages::library::RescanHandler,
    pub(crate) toggle_hash_setting: pages::settings::SettingsHandler,
    pub(crate) toggle_torrent_discovery: pages::settings::SettingsHandler,
    pub(crate) toggle_allow_no_vpn: pages::settings::SettingsHandler,
    pub(crate) set_watchlist_tab: pages::watchlist::SetTabHandler,
    pub(crate) toggle_explore_filters: pages::explore::ToggleFiltersHandler,
    pub(crate) select_page: components::sidebar::SelectHandler,
    pub(crate) play_search_link: components::search_panel::PlayLinkHandler,
    pub(crate) download_search_link: components::search_panel::DownloadLinkHandler,
    pub(crate) download_details: pages::details::DownloadHandler,
    pub(crate) downloads_action: pages::downloads::ActionHandler,
    pub(crate) search_open: components::poster_card::OpenHandler,
    pub(crate) search_play: components::poster_card::PlayHandler,
    pub(crate) details_back: pages::details::BackHandler,
}

impl Drop for VistoraView {
    fn drop(&mut self) {
        self.system_integration.shutdown();
        drop(self.downloads_runtime.shutdown());
    }
}

impl Render for VistoraView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity().clone();
        let (on_select, on_notifications, handlers) = Self::build_handlers(
            &entity,
            &self.explore_ctl.explore_query,
            &self.explore_ctl.filter_preset_name,
            &self.search_ctl.input,
        );
        let fullscreen_player = self.sync_fullscreen_layout(window, cx);
        let pin_gate_active = self.profiles_ctl.pin_locked();
        let (show_mini_player, underlay_visible) =
            self.prepare_native_player_surface(window, cx, pin_gate_active);
        let status_to_show = if fullscreen_player || pin_gate_active {
            None
        } else {
            self.status.clone()
        };
        let viewport_width = window.viewport_size().width.as_f32();
        let viewport_height = window.viewport_size().height.as_f32();
        let narrow = components::topbar::header_layout(
            window,
            viewport_width,
            cx.theme().font_size.as_f32(),
            !cx.platform_info().is_mac(),
            self.no_vpn_indicator_visible(),
        )
        .narrow;
        let padding_rems = super::theme::page_padding_rems(viewport_width);
        let search_focused =
            !pin_gate_active && !fullscreen_player && self.header_search_focused(window, cx);
        let on_palette_run = Self::build_palette_run_handler(&entity);
        let pin_gate_element = self.render_pin_gate(&entity, cx);
        let content = self.render_gated_content(&handlers, window, cx, pin_gate_active);
        let shortcuts_overlay = self.shortcuts_overlay_open.then(|| {
            let on_close = Self::build_shortcuts_overlay_close_handler(&entity);
            self.render_shortcuts_overlay(viewport_height, on_close, cx)
        });
        let (header, overlays) = self.render_header_chrome(
            &entity,
            &handlers,
            HeaderChromeInputs {
                window,
                on_select: Rc::clone(&on_select),
                on_notifications,
                viewport_width,
                padding_rems,
                search_focused,
                status: status_to_show,
                show_overlays: !fullscreen_player && !pin_gate_active,
            },
            cx,
        );
        let header_height = gpui_kit::px(components::topbar::HEADER_HEIGHT_PX);

        self.shell_root(window, cx)
            .size_full()
            .when(!underlay_visible, |this| this.bg(cx.theme().background))
            .text_color(cx.theme().foreground)
            .when(!fullscreen_player && !pin_gate_active, |this| {
                this.child(
                    TitleBar::new()
                        .window_controls(false)
                        .pl(gpui_kit::rems(0.0))
                        .h(header_height)
                        .bg(cx.theme().background)
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(header),
                )
            })
            .when_some(pin_gate_element, gpui_kit::ParentElement::child)
            .when(search_focused && self.page == Page::Player, |this| {
                this.child(self.render_player_search_row(&handlers, viewport_width, window, cx))
            })
            .when(
                !pin_gate_active && self.palette_ctl.palette.is_open(),
                |this| this.child(self.render_palette_panel(on_palette_run, viewport_height, cx)),
            )
            .when(!pin_gate_active, |this| {
                let background = underlay_visible && self.page != Page::Player;
                this.child(self.render_shell_row(content, background, cx))
            })
            .when(show_mini_player, |this| {
                this.child(self.render_mini_strip(&handlers, window, cx))
            })
            .when_some(overlays.search, gpui_kit::ParentElement::child)
            .when_some(overlays.profile_menu, gpui_kit::ParentElement::child)
            .when_some(overlays.notifications, gpui_kit::ParentElement::child)
            .when_some(overlays.status, gpui_kit::ParentElement::child)
            .when(narrow && !pin_gate_active && !fullscreen_player, |this| {
                this.child(components::mobile_tabs::render(
                    self.page,
                    Rc::clone(&on_select),
                    cx,
                ))
            })
            .when_some(shortcuts_overlay, gpui_kit::ParentElement::child)
    }
}

#[cfg(test)]
mod tests;
