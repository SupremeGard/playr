//! Application shell: owns navigation, the search field, and the page
//! state machines. Business logic lives in `services/`; this view only
//! dispatches typed requests and renders the resulting state.

use std::rc::Rc;

use gpui_kit::InteractiveElement as _;
use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::TitleBar;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FocusHandle, IntoElement, ParentElement as _, Render, Styled as _, Subscription, Task,
    Window, div,
};

#[cfg(test)]
use super::app_helpers::{
    CHROME_IDLE_HIDE, PlayerKeyAction, SEARCH_DEBOUNCE, STALL_POLL_THRESHOLD, apply_seek_drag,
    chrome_visible, external_handoff_should_close_player, is_same_play_request,
    mark_unavailable_by_id, navigation_away_should_close_player, player_command_for_ipc,
    player_html_name, player_html_path, player_key_action, probed_direct_external_reason,
    resolve_player_return_page, search_debounce_should_fire, seeded_player_prefs,
    toggle_autoplay_next_episode,
};
use super::app_helpers::{StatusKind, StatusMessage, mini_player_should_show};
pub(crate) use super::app_helpers::{
    UpNextDecision, UpNextPending, UpNextTick, close_player_should_record_history,
    is_audio_only_target, media_ref_from_snapshot, should_record_outgoing_facts, stall_should_flag,
    up_next_arm_action, up_next_should_play_now, up_next_tick,
};
use super::components;
use super::navigation::Page;
use super::pages;
use super::persistence::PersistQueue;
use super::player_shell::PlayerShellState;
#[cfg(test)]
use super::services::MediaRef;
use super::services::ProfileContext;
#[cfg(test)]
use super::services::playback_decision::FallbackReason;
#[cfg(test)]
use super::services::remux_service;
use super::state::collections_state::CollectionsState;
use super::state::details_state::DetailsState;
use super::state::explore_state::ExploreState;
use super::state::history_state::HistoryState;
use super::state::home_state::HomeState;
use super::state::library_state::LibraryState;
use super::state::palette_state::PaletteShellState;
#[cfg(test)]
use super::state::player_ui_state::{PlayerCommand, PlayerUiState, SeekDragEvent};
use super::state::profiles_state::ProfilesState;
use super::state::search_state::ShellSearchState;
use super::state::settings_form_state::SettingsFormState;
use super::state::trending_state::TrendingState;
use super::state::watchlist_state::WatchlistState;

/// Retained tasks (search/load/playback). Dropping a `Task` cancels it, so
/// they live here for the view's lifetime. Each `*_ctl` field below holds
/// only that cluster's state (extracted under issue #84); cohesive
/// `VistoraView` method clusters live in the sibling `app_*.rs` modules
/// (issue #126), leaving this shell with state, status helpers, handlers
/// and the root render.
pub struct VistoraView {
    pub(crate) page: Page,
    pub(crate) collapsed: bool,
    pub(crate) focus: FocusHandle,
    pub(crate) _subscriptions: Vec<Subscription>,
    pub(crate) tasks: Vec<Task<()>>,

    /// History-cluster state (issue #84 slice 11).
    pub(crate) history_ctl: HistoryState,
    /// Library scan + duplicates state (issue #84 slice 1).
    pub(crate) library_ctl: LibraryState,
    /// Search submit + recents state (issue #84 slice 4).
    pub(crate) search_ctl: ShellSearchState,
    /// Palette-shell state (issue #84 slice 11).
    pub(crate) palette_ctl: PaletteShellState,
    /// Details-cluster state (issue #84 slice 11).
    pub(crate) details_ctl: DetailsState,
    /// Trending-catalog state (issue #84 slice 11).
    pub(crate) trending_ctl: TrendingState,
    /// Explore/filter-cluster state (issue #84 slice 5).
    pub(crate) explore_ctl: ExploreState,
    /// Settings-form state (issue #84 slice 7).
    pub(crate) settings_ctl: SettingsFormState,
    /// Playback-session state (issue #84 slice 6).
    pub(crate) player_ctl: PlayerShellState,
    /// Watchlist-cluster state (issue #84 slice 8).
    pub(crate) watchlist_ctl: WatchlistState,
    /// Collections/ratings-cluster state (issue #84 slice 9).
    pub(crate) collections_ctl: CollectionsState,
    /// Home derived-rows memo (issue #125): hero/continue/
    /// recommendation/recently-added derivations by input revision.
    pub(crate) home_ctl: HomeState,
    pub(crate) status: Option<StatusMessage>,
    /// Profiles/PIN-cluster state (issue #84 slice 10).
    pub(crate) profiles_ctl: ProfilesState,
    /// Off-thread coalescing writer for user-action persistence (issue #112).
    pub(crate) persistence: PersistQueue,
}

impl VistoraView {
    /// Set an informational status-line message (theme primary).
    pub(crate) fn set_status(&mut self, text: impl Into<String>) {
        self.status = Some(StatusMessage::info(text));
    }

    /// Set an error status-line message (theme danger).
    pub(crate) fn set_status_error(&mut self, text: impl Into<String>) {
        self.status = Some(StatusMessage::error(text));
    }

    /// The boot-resolved explicit profile context (issue #85), or
    /// `None` while boot-blocked (no profile state may load/write).
    #[must_use]
    pub const fn profile_ctx(&self) -> Option<&ProfileContext> {
        self.profiles_ctl.profile_ctx.as_ref()
    }
}

/// Callbacks handed to every page; built once per render from the shell's
/// entity handle so pages stay free of GPUI entity plumbing.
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
    pub(crate) recent_search: pages::search::RecentHandler,
    pub(crate) clear_search_recents: pages::search::ClearRecentsHandler,
    pub(crate) profile_action: pages::settings::ProfileActionHandler,
    pub(crate) storage_action: pages::settings::StorageActionHandler,
    pub(crate) collection_action: components::collections::CollectionActionHandler,
    pub(crate) save_settings: pages::settings::SettingsHandler,
    pub(crate) cycle_quality: pages::settings::SettingsHandler,
    pub(crate) cycle_playback: pages::settings::SettingsHandler,
    pub(crate) toggle_autoplay: pages::settings::SettingsHandler,
    pub(crate) cycle_autoplay_countdown: pages::settings::SettingsHandler,
    pub(crate) cycle_subtitle_size: pages::settings::SettingsHandler,
    pub(crate) subtitle_delay_down: pages::settings::SettingsHandler,
    pub(crate) subtitle_delay_up: pages::settings::SettingsHandler,
    pub(crate) report: pages::details::ReportHandler,
    pub(crate) rate: pages::details::RatingHandler,
    pub(crate) player: pages::player::PlayerHandler,
    pub(crate) rescan_library: pages::library::RescanHandler,
    pub(crate) cancel_library_scan: pages::library::RescanHandler,
    pub(crate) toggle_duplicate_view: pages::library::RescanHandler,
    pub(crate) toggle_hash_duplicates: pages::library::RescanHandler,
    pub(crate) hash_duplicate_action: pages::library::RescanHandler,
    pub(crate) toggle_hash_setting: pages::settings::SettingsHandler,
    /// Watchlist tab setter + Explore filters toggle (B7d session
    /// view state) and the shell's page-select handler (Library's
    /// MANAGE SOURCES navigates to Settings through it).
    pub(crate) set_watchlist_tab: pages::watchlist::SetTabHandler,
    pub(crate) toggle_explore_filters: pages::explore::ToggleFiltersHandler,
    pub(crate) select_page: components::sidebar::SelectHandler,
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

        let fullscreen_player = self.sync_fullscreen_layout(window);
        // Issue #58 PIN gate: while locked, the gate surface below is the
        // only child — header/sidebar/content/mini-player are all
        // suppressed, and the page content is not even built.
        let pin_gate_active = self.profiles_ctl.pin_locked();
        let show_mini_player = !pin_gate_active
            && mini_player_should_show(self.player_ctl.player_webview.is_some(), self.page);
        let status_to_show = if fullscreen_player || pin_gate_active {
            None
        } else {
            self.status.clone()
        };

        let on_palette_run = Self::build_palette_run_handler(&entity);

        // Boot PIN gate element (issue #58), prebuilt as an owned element
        // so the `when` below can mount it without borrowing the gate.
        let pin_gate_element = self.render_pin_gate(&entity, cx);

        let content = self.render_gated_content(&handlers, window, cx, pin_gate_active);

        // Global header content (issue #80 B7b frame stacking): built
        // here as an owned element for the `TitleBar` below. The gear
        // and profile pill navigate through a clone of `on_select`;
        // the bell toggles the notifications popover.
        let header = components::topbar::render_header(
            &self.search_ctl.input.clone(),
            &self.profiles_ctl.current_profile,
            Rc::clone(&on_select),
            on_notifications,
            cx,
        );

        v_flex()
            .track_focus(&self.focus)
            .key_context(self.root_key_context())
            .on_action(cx.listener(Self::on_quit))
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_focus_search))
            .on_action(cx.listener(Self::on_focus_palette))
            .on_key_down(cx.listener(Self::on_palette_key_down))
            .on_action(cx.listener(Self::on_player_toggle))
            .on_action(cx.listener(Self::on_player_seek_back))
            .on_action(cx.listener(Self::on_player_seek_forward))
            .on_action(cx.listener(Self::on_player_fullscreen))
            .on_action(cx.listener(Self::on_player_mute))
            .on_action(cx.listener(Self::on_player_volume_up))
            .on_action(cx.listener(Self::on_player_volume_down))
            .on_action(cx.listener(Self::on_player_cycle_speed))
            .on_action(cx.listener(Self::on_player_next_episode))
            .on_action(cx.listener(Self::on_player_prev_episode))
            .on_action(cx.listener(Self::on_player_back))
            .on_key_down(cx.listener(Self::on_player_digit_key_down))
            .on_mouse_move(cx.listener(Self::on_pointer_move))
            .on_mouse_down(
                gpui_kit::MouseButton::Left,
                cx.listener(Self::on_player_pointer_down),
            )
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            // Frame stacking (issue #80 B7b, B6 A13/B2 A′): the crate
            // `TitleBar` element itself is the 70px global header —
            // `window_controls(false)` (app-drawn caption buttons ride
            // trailing in the header children), height refined 34→70px
            // (`refine_style` runs after the crate's `TITLE_BAR_HEIGHT`
            // in its render, so the instance height wins), solid
            // background over the crate's title-bar gradient. Drag /
            // double-click zoom stay the crate's built-in bar handling.
            // Hidden in fullscreen and behind the PIN gate as before.
            .when(!fullscreen_player && !pin_gate_active, |this| {
                this.child(
                    TitleBar::new()
                        .window_controls(false)
                        .h(gpui_kit::px(70.))
                        .bg(cx.theme().background)
                        .child(header),
                )
            })
            // Boot PIN gate (issue #58): the only surface while locked.
            .when_some(pin_gate_element, gpui_kit::ParentElement::child)
            // Notifications popover row (issue #80 B7b): right-aligned
            // panel directly under the header, before the palette row.
            .when(!pin_gate_active && self.palette_ctl.notifications_open, |this| {
                this.child(Self::render_notifications_panel(cx))
            })
            // Command palette panel (issue #54): a full-width layout
            // row below the header, outside every WebView rect — see
            // `render_palette_panel` for the video-bounds rationale.
            // In fullscreen the header is hidden, so this row sits at
            // the top of the root column above the (full-width) shell
            // row; key handling is `root_key_context`-driven and
            // placement-independent, so player Esc behaviour is
            // unchanged.
            .when(!pin_gate_active && self.palette_ctl.palette.is_open(), |this| {
                this.child(self.render_palette_panel(on_palette_run, cx))
            })
            // Status strip: full-width root row (kind colours as in
            // the T9a right-column placement this replaces).
            .when_some(status_to_show, |this, status| {
                this.child(
                    div()
                        .px_4()
                        .py_2()
                        .text_sm()
                        .text_color(match status.kind {
                            StatusKind::Info => cx.theme().primary,
                            StatusKind::Error => cx.theme().danger})
                        .bg(cx.theme().secondary)
                        .child(status.text),
                )
            })
            .when(!pin_gate_active, |this| {
                this.child(self.render_shell_row(&handlers, content, fullscreen_player, cx))
            })
            // Mini-player strip (issue #34): while a WebView session
            // is live on a non-Player page, the SAME entity is mounted
            // here instead of in the page content. Exactly one mount
            // per frame (full player XOR mini) keeps gpui-webview's
            // bounds prepaint driving the native surface with no
            // unmount and no reload — see `mini_player_should_show`.
            .when(show_mini_player, |this| {
                this.child(self.render_mini_strip(&handlers, cx))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::super::app_helpers::{
        SIDEBAR_COLLAPSED_WIDTH_PX, SIDEBAR_EXPANDED_WIDTH_PX, grid_columns,
    };
    use super::super::player_shell::{autoplay_episode_media_ref, should_autoplay_next_episode};
    use super::super::services::MediaKind;
    use super::remux_service::CodecProbe;
    use super::{
        CHROME_IDLE_HIDE, PlayerCommand, PlayerUiState, SEARCH_DEBOUNCE, STALL_POLL_THRESHOLD,
        chrome_visible, close_player_should_record_history, external_handoff_should_close_player,
        is_audio_only_target, is_same_play_request, mark_unavailable_by_id, player_command_for_ipc,
        player_html_name, player_html_path, probed_direct_external_reason,
        search_debounce_should_fire, seeded_player_prefs, should_record_outgoing_facts,
        stall_should_flag, toggle_autoplay_next_episode,
    };
    use super::{FallbackReason, MediaRef};
    use std::time::{Duration, Instant};

    #[test]
    fn direct_search_label_maps_each_target_kind_to_its_structured_kind() {
        use super::super::services::library_service::TargetKind;

        assert_eq!(
            crate::vistora::state::search_state::direct_search_label(TargetKind::Magnet),
            Some(("Stream", MediaKind::ExternalRef)),
            "magnet direct hits are unstructured external refs"
        );
        assert_eq!(
            crate::vistora::state::search_state::direct_search_label(TargetKind::LocalFile),
            Some(("Local Library", MediaKind::LocalVideo)),
            "local-file direct hits are local videos"
        );
        assert_eq!(
            crate::vistora::state::search_state::direct_search_label(TargetKind::DirectMedia),
            Some(("Stream", MediaKind::ExternalRef)),
            "direct-media hits are unstructured external refs"
        );
        assert_eq!(
            crate::vistora::state::search_state::direct_search_label(TargetKind::WebPage),
            Some(("Stream", MediaKind::Generic)),
            "web-page direct hits carry no structured kind"
        );
        assert_eq!(
            crate::vistora::state::search_state::direct_search_label(TargetKind::Title),
            None,
            "plain title searches are not direct targets"
        );
    }

    #[test]
    fn player_html_path_is_unique_per_play() {
        assert_eq!(player_html_name(7, 42, 3), "vistora-player-7-42-3.html");
        let first = player_html_path();
        let second = player_html_path();
        assert_ne!(first, second);
        for path in [&first, &second] {
            let leaf = path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            assert!(
                leaf.starts_with(&format!("vistora-player-{}-", std::process::id()))
                    && std::path::Path::new(&leaf)
                        .extension()
                        .is_some_and(|ext| ext == "html"),
                "{leaf}"
            );
        }
    }

    #[test]
    fn grid_columns_budgets_content_width() {
        // 1280px viewport at the 258px landscape pitch (B7c): the
        // expanded 148px sidebar leaves 1084px of content (4 cards),
        // the collapsed 48px rail 1184px (still 4), and fullscreen the
        // full width minus padding 1232px (still 4).
        assert_eq!(
            grid_columns(gpui_kit::px(1280.), gpui_kit::px(SIDEBAR_EXPANDED_WIDTH_PX)),
            4
        );
        assert_eq!(
            grid_columns(
                gpui_kit::px(1280.),
                gpui_kit::px(SIDEBAR_COLLAPSED_WIDTH_PX)
            ),
            4
        );
        assert_eq!(grid_columns(gpui_kit::px(1280.), gpui_kit::px(0.)), 4);
        // Narrow windows clamp to the 2-column floor, wide ones to 8.
        assert_eq!(
            grid_columns(gpui_kit::px(600.), gpui_kit::px(SIDEBAR_EXPANDED_WIDTH_PX)),
            2
        );
        assert_eq!(
            grid_columns(gpui_kit::px(200.), gpui_kit::px(SIDEBAR_EXPANDED_WIDTH_PX)),
            2
        );
        assert_eq!(
            grid_columns(gpui_kit::px(2400.), gpui_kit::px(SIDEBAR_EXPANDED_WIDTH_PX)),
            8
        );
    }

    #[test]
    fn search_debounce_fires_only_for_the_latest_revision_with_a_query() {
        // No newer edit/submit bumped the revision: the idle timer wins.
        assert!(search_debounce_should_fire(7, 7, false));
        // A newer keystroke (or an Enter submit) bumped it: stale, skip.
        assert!(!search_debounce_should_fire(7, 8, false));
        assert!(!search_debounce_should_fire(7, 9, false));
        // Empty queries never fire a search.
        assert!(!search_debounce_should_fire(7, 7, true));
        assert_eq!(SEARCH_DEBOUNCE, Duration::from_millis(300));
    }

    #[test]
    fn audio_only_targets_are_recognised_by_extension() {
        for target in [
            "/home/u/song.mp3",
            "track.FLAC?token=1",
            "https://cdn.example.com/a.opus",
            "/music/album.m4a",
        ] {
            assert!(is_audio_only_target(target), "{target:?}");
        }
        for target in [
            "/films/morphology.mp4",
            "Sintel",
            "https://x.test/movie.mkv",
        ] {
            assert!(!is_audio_only_target(target), "{target:?}");
        }
    }

    #[test]
    fn chrome_hides_only_when_fullscreen_playing_and_idle() {
        let idle = CHROME_IDLE_HIDE + Duration::from_secs(1);
        let fresh = Duration::from_millis(10);
        // Fullscreen + playing + idle past the threshold: hidden.
        assert!(!chrome_visible(true, true, true, idle));
        // Any recent activity: shown.
        assert!(chrome_visible(true, true, true, fresh));
        assert!(chrome_visible(
            true,
            true,
            true,
            Duration::from_millis(2900)
        ));
        assert!(!chrome_visible(
            true,
            true,
            true,
            CHROME_IDLE_HIDE + Duration::from_millis(1)
        ));
        // Paused, windowed, and failure/offer pages always show.
        assert!(chrome_visible(true, false, true, idle));
        assert!(chrome_visible(false, true, true, idle));
        assert!(chrome_visible(true, true, false, idle));
    }

    #[test]
    fn ipc_bodies_map_to_player_commands() {
        use crate::vistora::services::stream_format_service::{
            IPC_BACK, IPC_FULLSCREEN, IPC_NEXT_EPISODE, IPC_PREV_EPISODE, IPC_SPEED_CYCLE,
        };

        // Exact page-side bodies.
        assert_eq!(
            player_command_for_ipc(IPC_FULLSCREEN),
            Some(PlayerCommand::Fullscreen)
        );
        assert_eq!(
            player_command_for_ipc(IPC_BACK),
            Some(PlayerCommand::Escape)
        );
        // Issue #67 host-owned shortcut gestures.
        assert_eq!(
            player_command_for_ipc(IPC_SPEED_CYCLE),
            Some(PlayerCommand::CycleSpeed)
        );
        assert_eq!(
            player_command_for_ipc(IPC_NEXT_EPISODE),
            Some(PlayerCommand::NextEpisode)
        );
        assert_eq!(
            player_command_for_ipc(IPC_PREV_EPISODE),
            Some(PlayerCommand::PrevEpisode)
        );
        // Surrounding whitespace is trimmed.
        assert_eq!(
            player_command_for_ipc(&format!("  {IPC_FULLSCREEN}\n")),
            Some(PlayerCommand::Fullscreen)
        );
        assert_eq!(
            player_command_for_ipc(&format!("\t{IPC_BACK} ")),
            Some(PlayerCommand::Escape)
        );
        // Unknown and empty bodies are not commands.
        assert_eq!(player_command_for_ipc("vistora-play"), None);
        assert_eq!(player_command_for_ipc(""), None);
        assert_eq!(player_command_for_ipc("   "), None);
    }

    #[test]
    fn extra_shortcut_key_mapping_covers_gpui_and_js_key_names() {
        use super::{PlayerKeyAction, player_key_action};
        // Volume (↑/↓): GPUI key names and JS `event.key` values.
        for key in ["up", "ArrowUp"] {
            assert_eq!(
                player_key_action(key),
                Some(PlayerKeyAction::VolumeUp),
                "{key}"
            );
        }
        for key in ["down", "ArrowDown"] {
            assert_eq!(
                player_key_action(key),
                Some(PlayerKeyAction::VolumeDown),
                "{key}"
            );
        }
        // Speed cycle (<1005 keys): GPUI names and JS values, both
        // physical keys cycle forward (the existing CycleSpeed).
        for key in ["comma", ",", "<", "period", ".", ">"] {
            assert_eq!(
                player_key_action(key),
                Some(PlayerKeyAction::CycleSpeed),
                "{key}"
            );
        }
        // Episode neighbours.
        for key in ["n", "N"] {
            assert_eq!(
                player_key_action(key),
                Some(PlayerKeyAction::NextEpisode),
                "{key}"
            );
        }
        for key in ["p", "P"] {
            assert_eq!(
                player_key_action(key),
                Some(PlayerKeyAction::PrevEpisode),
                "{key}"
            );
        }
        // Digits 1-9 seek by percent; 0 is not a seek.
        for digit in 1..=9_u32 {
            assert_eq!(
                player_key_action(&digit.to_string()),
                Some(PlayerKeyAction::Digit(digit)),
                "{digit}"
            );
        }
        for key in ["0", "x", "", "f", "m", "escape", "space"] {
            assert_eq!(player_key_action(key), None, "{key}");
        }
    }

    #[test]
    fn external_handoff_closes_player_only_when_launch_proceeds() {
        // Normal handoff: media with a target, no launch in flight.
        assert!(external_handoff_should_close_player(true, true, false));
        // No media to launch, or no target for `play_external`:
        // keep the integrated session rather than stranding the user.
        assert!(!external_handoff_should_close_player(false, true, false));
        assert!(!external_handoff_should_close_player(true, false, false));
        assert!(!external_handoff_should_close_player(false, false, false));
        // A launch is already in flight (duplicate-launch guard in
        // `play_external` will bail): do not tear the player down.
        assert!(!external_handoff_should_close_player(true, true, true));
    }

    #[test]
    fn resolve_player_return_page_keeps_origin_and_falls_back_home() {
        use super::resolve_player_return_page;
        use crate::vistora::navigation::Page;
        // #38: Back returns to wherever playback started from.
        assert_eq!(
            resolve_player_return_page(Some(Page::Explore)),
            Page::Explore
        );
        assert_eq!(
            resolve_player_return_page(Some(Page::Details)),
            Page::Details
        );
        assert_eq!(resolve_player_return_page(Some(Page::Search)), Page::Search);
        assert_eq!(resolve_player_return_page(Some(Page::Home)), Page::Home);
        // Issue #59: playback started from a collection returns there.
        assert_eq!(
            resolve_player_return_page(Some(Page::Collection)),
            Page::Collection
        );
        // No recorded origin (or a stale Player origin) falls back
        // to the pre-#38 unconditional Home.
        assert_eq!(resolve_player_return_page(None), Page::Home);
        assert_eq!(resolve_player_return_page(Some(Page::Player)), Page::Home);
    }

    #[test]
    fn close_player_records_every_integrated_kind_but_not_external_only() {
        // Served torrent session (the legacy path): records even before
        // any position was reported.
        assert!(close_player_should_record_history(true, false, 0.0));
        assert!(close_player_should_record_history(true, true, 120.0));
        // Local direct, local remux and remote-direct embedded plays:
        // no served handle, but the WebView session is live and a
        // position has been captured.
        assert!(close_player_should_record_history(false, true, 120.0));
        // A WebView session with no captured position yet (still
        // preparing): recording would only pollute history.
        assert!(!close_player_should_record_history(false, true, 0.0));
        // External-only plays and fallback-offer pages: no served
        // handle and no WebView. External plays are recorded by the
        // backend `run()` path instead, never here.
        assert!(!close_player_should_record_history(false, false, 120.0));
        assert!(!close_player_should_record_history(false, false, 0.0));
    }

    #[test]
    fn player_ctl_apply_seek_drag_disabled_clears_drag_and_enabled_seeks() {
        use super::{SeekDragEvent, apply_seek_drag};
        // Disabled (unknown duration): any drag is dropped.
        let mut ui = PlayerUiState {
            seek_drag: Some(crate::vistora::state::player_ui_state::SeekDragState {
                down_fraction: 0.25,
                preview_fraction: Some(0.5),
            }),
            ..PlayerUiState::default()
        };
        assert_eq!(ui.duration_secs, 0.0);
        assert_eq!(
            apply_seek_drag(&mut ui, SeekDragEvent::Move(Some(0.75))),
            None
        );
        assert_eq!(ui.seek_drag, None);
        // Enabled: Down seeks immediately and records the position.
        ui.duration_secs = 120.0;
        ui.position_secs = 0.0;
        assert_eq!(
            apply_seek_drag(&mut ui, SeekDragEvent::Down(Some(0.5))),
            Some(60.0)
        );
        assert_eq!(ui.position_secs, 60.0);
        assert!(ui.seek_drag.is_some());
        // Enabled: Move only previews, returns None, position unchanged.
        assert_eq!(
            apply_seek_drag(&mut ui, SeekDragEvent::Move(Some(0.75))),
            None
        );
        assert_eq!(ui.position_secs, 60.0);
        assert_eq!(
            ui.seek_drag.map(|drag| drag.preview_fraction),
            Some(Some(0.75))
        );
    }

    #[test]
    fn outgoing_facts_record_only_after_a_session_actually_began() {
        // Issue #73: supersede recording additionally requires the
        // session-start stamp the embedded-open tail sets. Without
        // it (first play ever, or right after close_player) even a
        // recordable-looking state must not record — that is what
        // makes the supersede call sites safe to invoke blindly.
        assert!(should_record_outgoing_facts(true, false, true, 120.0));
        assert!(should_record_outgoing_facts(true, true, false, 0.0));
        assert!(!should_record_outgoing_facts(false, true, true, 120.0));
        assert!(!should_record_outgoing_facts(false, false, true, 120.0));
        // And the close predicate still applies on top of the gate.
        assert!(!should_record_outgoing_facts(true, false, true, 0.0));
        assert!(!should_record_outgoing_facts(true, false, false, 120.0));
    }

    #[test]
    fn mini_player_shows_only_for_a_live_session_off_the_player_page() {
        use super::mini_player_should_show;
        use crate::vistora::navigation::Page;
        // Live session (WebView built) on every browsing page: mini on.
        for page in [
            Page::Home,
            Page::Explore,
            Page::Search,
            Page::Watchlist,
            Page::ContinueWatching,
            Page::History,
            Page::Statistics,
            Page::Library,
            Page::Settings,
            Page::Details,
            Page::Collection,
        ] {
            assert!(mini_player_should_show(true, page), "{page:?}");
        }
        // The full Player page owns the surface: never mini there.
        assert!(!mini_player_should_show(true, Page::Player));
        // No live session (preparing, failed-offer, or closed): no mini,
        // whatever the page.
        for page in [Page::Home, Page::Player, Page::Details] {
            assert!(!mini_player_should_show(false, page), "{page:?}");
        }
    }

    #[test]
    fn navigation_away_closes_player_only_without_a_live_session() {
        use super::navigation_away_should_close_player;
        use crate::vistora::navigation::Page;
        // Browsing away with a live WebView keeps the single session
        // alive in the mini-player: never close.
        for target in [Page::Home, Page::Explore, Page::Search, Page::Details] {
            assert!(
                !navigation_away_should_close_player(true, target),
                "{target:?}"
            );
        }
        // No live session: navigating away closes any preparing/served
        // player state exactly as before the mini-player existed.
        for target in [Page::Home, Page::Explore, Page::Search, Page::Details] {
            assert!(
                navigation_away_should_close_player(false, target),
                "{target:?}"
            );
        }
        // Navigating *to* the Player page never closes it.
        assert!(!navigation_away_should_close_player(false, Page::Player));
        assert!(!navigation_away_should_close_player(true, Page::Player));
    }

    fn autoplay_series_ref(episode_label: Option<&str>) -> MediaRef {
        MediaRef {
            id: "tmdb-tv-1".to_string(),
            title: "Dark".to_string(),
            kind: MediaKind::Series,
            episode_label: episode_label.map(str::to_string),
            play_target: Some("Dark".to_string()),
            ..MediaRef::default()
        }
    }

    #[test]
    fn up_next_arm_decision_preserves_autoplay_gates() {
        use super::{UpNextDecision, up_next_arm_action};
        // Issue #67: countdown arms only when legacy autoplay would
        // have fired (setting + transition + verified next + source).
        assert_eq!(up_next_arm_action(true, 10), UpNextDecision::Countdown);
        // 0s is the legacy immediate behaviour.
        assert_eq!(up_next_arm_action(true, 0), UpNextDecision::PlayNow);
        assert_eq!(up_next_arm_action(false, 10), UpNextDecision::None);
        assert_eq!(up_next_arm_action(false, 0), UpNextDecision::None);
        // Gate interaction: composing with the legacy four-gate
        // predicate keeps autoplay-off / no-transition / unverified /
        // source-less rows at None for both countdown settings.
        for (setting, transition, verified, source) in [
            (false, true, true, true),
            (true, false, true, true),
            (true, true, false, true),
            (true, true, true, false),
        ] {
            let would = should_autoplay_next_episode(setting, transition, verified, source);
            assert!(
                !would,
                "legacy gate row must not fire: {setting} {transition} {verified} {source}"
            );
            assert_eq!(up_next_arm_action(would, 10), UpNextDecision::None);
            assert_eq!(up_next_arm_action(would, 0), UpNextDecision::None);
        }
    }

    #[test]
    fn up_next_pending_ticks_expires_cancels_and_guards_generation() {
        use super::{UpNextPending, UpNextTick, up_next_should_play_now, up_next_tick};
        let media = autoplay_series_ref(Some("S01E03"));
        let now = Instant::now();
        let pending = UpNextPending::new(media, 7, now, 10);
        assert_eq!(pending.remaining_secs(now), 10);
        assert_eq!(pending.remaining_secs(now + Duration::from_millis(900)), 10);
        assert_eq!(pending.remaining_secs(now + Duration::from_secs(1)), 9);
        assert_eq!(pending.remaining_secs(now + Duration::from_secs(10)), 0);
        // Pending: remaining counts down (ceil to whole seconds).
        assert_eq!(
            up_next_tick(Some(&pending), 7, true, now),
            UpNextTick::Remaining(10)
        );
        assert_eq!(
            up_next_tick(Some(&pending), 7, true, now + Duration::from_secs(1)),
            UpNextTick::Remaining(9)
        );
        // Expiry at/past the deadline fires exactly the armed play.
        assert_eq!(
            up_next_tick(Some(&pending), 7, true, now + Duration::from_secs(10)),
            UpNextTick::Fire
        );
        assert_eq!(
            up_next_tick(Some(&pending), 7, true, now + Duration::from_secs(11)),
            UpNextTick::Fire
        );
        // Stale generation (a newer play/close superseded it) cancels,
        // even past the deadline; a replay (latch cleared) cancels too.
        assert_eq!(
            up_next_tick(Some(&pending), 8, true, now + Duration::from_secs(11)),
            UpNextTick::Cancel
        );
        assert_eq!(
            up_next_tick(Some(&pending), 7, false, now),
            UpNextTick::Cancel
        );
        assert_eq!(up_next_tick(None, 7, true, now), UpNextTick::None);
        // Play-now is generation-guarded the same way.
        assert!(up_next_should_play_now(&pending, 7));
        assert!(!up_next_should_play_now(&pending, 8));
    }

    #[test]
    fn same_play_request_distinguishes_autoplay_next_from_reclick() {
        let current = autoplay_series_ref(Some("S01E02"));
        // True re-click: identical id, label and target.
        assert!(is_same_play_request(&current, &current));
        // Autoplay-next shares the series id but carries the next
        // episode's label/target: a new play, not a re-click.
        let next = autoplay_episode_media_ref(&current, 1, 3);
        assert!(!is_same_play_request(&current, &next));
    }

    #[test]
    fn stall_flags_only_at_threshold() {
        assert!(!stall_should_flag(0));
        assert!(!stall_should_flag(STALL_POLL_THRESHOLD - 1));
        assert!(stall_should_flag(STALL_POLL_THRESHOLD));
        assert!(stall_should_flag(STALL_POLL_THRESHOLD + 5));
    }

    #[test]
    fn probed_direct_disposition_maps_probe_to_external_reason_or_play() {
        fn probe(video: Option<&str>, audio: &[&str]) -> CodecProbe {
            CodecProbe {
                video: video.map(str::to_string),
                audio: audio.iter().map(|codec| (*codec).to_string()).collect(),
            }
        }
        let target = "/films/movie.mp4";
        // Eligible codecs: keep integrated playback (no verdict to show).
        assert_eq!(
            probed_direct_external_reason(target, Some(&probe(Some("h264"), &["aac"]))),
            None
        );
        // One supported audio stream is enough (mirrors the sync path).
        assert_eq!(
            probed_direct_external_reason(target, Some(&probe(Some("h264"), &["dts", "aac"]))),
            None
        );
        // Audio-only probes have no picture to lose.
        assert_eq!(
            probed_direct_external_reason(target, Some(&probe(None, &["mp3"]))),
            None
        );
        // Ineligible video/audio: the precise assess reason, unchanged.
        assert_eq!(
            probed_direct_external_reason(target, Some(&probe(Some("hevc"), &["aac"]))),
            Some(FallbackReason::UnsupportedVideoCodec("hevc".to_string()))
        );
        assert_eq!(
            probed_direct_external_reason(target, Some(&probe(Some("h264"), &["dts"]))),
            Some(FallbackReason::UnsupportedAudioCodec("dts".to_string()))
        );
        // Video problems take precedence over audio problems.
        assert_eq!(
            probed_direct_external_reason(target, Some(&probe(Some("hevc"), &["dts"]))),
            Some(FallbackReason::UnsupportedVideoCodec("hevc".to_string()))
        );
    }

    #[test]
    fn probed_direct_disposition_treats_probe_failure_as_play() {
        // No ffprobe available (the probe `Err`ed): the former sync
        // path fell through to integrated playback, and the async
        // reconciliation must do the same (runtime detection backstops).
        assert_eq!(
            probed_direct_external_reason("/films/movie.mp4", None),
            None
        );
    }

    #[test]
    fn seeded_player_prefs_come_from_settings_sanitized() {
        use crate::vistora::services::settings_service::UserSettings;
        let settings = UserSettings {
            playback_speed: 1.5,
            player_volume: 0.4,
            player_muted: true,
            audio_track: Some(2),
            subtitle_size: 150,
            subtitle_delay_secs: -1.5,
            ..UserSettings::default()
        };
        assert_eq!(
            seeded_player_prefs(&settings),
            (0.4, true, 1.5, Some(2), 150, -1.5)
        );
        let garbage = UserSettings {
            playback_speed: 99.0,
            player_volume: f32::NAN,
            player_muted: false,
            audio_track: Some(9999),
            subtitle_size: 0,
            subtitle_delay_secs: f64::NAN,
            ..UserSettings::default()
        };
        // Huge audio index is retained as a preference (seeded_audio_track
        // decides applicability); size/delay sanitize.
        assert_eq!(
            seeded_player_prefs(&garbage),
            (1.0, false, 4.0, Some(9999), 50, 0.0)
        );
        let fresh = UserSettings::default();
        assert_eq!(
            seeded_player_prefs(&fresh),
            (1.0, false, 1.0, None, 100, 0.0)
        );
    }

    #[test]
    fn autoplay_toggle_flips_the_field_the_gate_reads() {
        use crate::vistora::services::settings_service::UserSettings;
        let mut settings = UserSettings::default();
        assert!(!settings.autoplay_next_episode);
        assert!(!should_autoplay_next_episode(
            settings.autoplay_next_episode,
            true,
            true,
            true
        ));
        toggle_autoplay_next_episode(&mut settings);
        assert!(settings.autoplay_next_episode);
        assert!(should_autoplay_next_episode(
            settings.autoplay_next_episode,
            true,
            true,
            true
        ));
        toggle_autoplay_next_episode(&mut settings);
        assert!(!settings.autoplay_next_episode);
        assert!(!should_autoplay_next_episode(
            settings.autoplay_next_episode,
            true,
            true,
            true
        ));
    }

    #[test]
    fn mark_unavailable_by_id_only_marks_the_matching_ref() {
        // Issue #60: a failed play-time recheck flips only the ref
        // whose file vanished; neighbours stay available.
        let mut items = vec![
            MediaRef {
                id: "/lib/Gone (2021).mkv".to_string(),
                ..MediaRef::default()
            },
            MediaRef {
                id: "/lib/Present (2020).mkv".to_string(),
                ..MediaRef::default()
            },
        ];
        mark_unavailable_by_id(&mut items, "/lib/Gone (2021).mkv");
        assert!(!items[0].available);
        assert!(items[1].available);
        mark_unavailable_by_id(&mut items, "/no/such/id.mkv");
        assert!(items[1].available, "unknown id marks nothing");
    }
}
