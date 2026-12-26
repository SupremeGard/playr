#[cfg(feature = "vistora-tests")]
use gpui_kit::component::input::InputState;
#[cfg(feature = "vistora-tests")]
use gpui_kit::{Context, Entity};

use super::app::VistoraView;
#[cfg(feature = "vistora-tests")]
use super::navigation::Page;
use super::services::error::Result;
#[cfg(feature = "vistora-tests")]
use super::services::ratings_service::RatingValue;
use super::services::report_service;
#[cfg(feature = "vistora-tests")]
use super::services::{MediaKind, MediaRef};
#[cfg(feature = "vistora-tests")]
use super::state::player_ui_state::PlayerUiState;
#[cfg(feature = "vistora-tests")]
use super::state::search_state::SearchState;

/// Saved capture preferences exposed to headless UI tests.
#[cfg(feature = "vistora-tests")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestCaptureSettings {
    /// Screenshot format label (`PNG` or `JPEG`).
    pub format: &'static str,
    /// Whether screenshots/copied frames include subtitles.
    pub include_subtitles: bool,
    /// Whether player capture buttons are shown.
    pub show_buttons: bool,
    /// Configured screenshots folder, if any.
    pub screenshots_folder: Option<String>,
    /// Configured recordings folder, if any.
    pub recordings_folder: Option<String>,
}

impl VistoraView {
    pub(crate) fn report_title(&self, title: &str, source: &str) -> Result<()> {
        report_service::report_title(self.profiles_ctl.state_root.as_deref(), title, source)
    }
}

#[cfg(feature = "vistora-tests")]
impl VistoraView {
    /// Whether the command palette is open (test/UI-state access).
    #[must_use]
    pub const fn palette_is_open(&self) -> bool {
        self.palette_ctl.palette.is_open()
    }

    /// Whether the notifications popover is open (test/UI-state access).
    #[must_use]
    pub const fn notifications_is_open(&self) -> bool {
        self.palette_ctl.notifications_open
    }

    /// Whether the boot PIN gate is up (test/UI-state access).
    #[must_use]
    pub const fn pin_gate_is_active(&self) -> bool {
        self.profiles_ctl.pin_locked()
    }

    /// The PIN gate's surface message, if any (never carries
    /// PIN material — wrong guesses and corrupt blocks are generic).
    #[must_use]
    pub fn pin_gate_message(&self) -> Option<&str> {
        self.profiles_ctl
            .pin_gate
            .as_ref()
            .and_then(|gate| gate.message.as_deref())
    }

    /// The retained palette filter input (test access; rendering uses it).
    #[must_use]
    pub fn palette_input(&self) -> Entity<InputState> {
        self.palette_ctl.palette_input.clone()
    }

    /// Current page (test/UI-state access; rendering uses the field).
    #[must_use]
    pub const fn page(&self) -> Page {
        self.page
    }

    /// Whether the avatar/profile menu panel is open.
    #[must_use]
    pub const fn profile_menu_is_open(&self) -> bool {
        self.palette_ctl.profile_menu_open
    }

    /// Current vertical page-scroll offset in pixels (negative when scrolled
    /// down; test/UI-state access, also used by Back scroll restoration).
    #[must_use]
    pub fn page_scroll_offset_y(&self) -> f32 {
        self.settings_ctl.page_scroll.offset().y.as_f32()
    }

    /// Selected watchlist tab label (test/UI-state access).
    #[must_use]
    pub const fn watchlist_tab_name(&self) -> &'static str {
        match self.watchlist_ctl.watchlist_tab {
            super::state::watchlist_state::WatchlistTab::All => "All titles",
            super::state::watchlist_state::WatchlistTab::Movies => "Movies",
            super::state::watchlist_state::WatchlistTab::Recent => "Recently added",
        }
    }

    /// The retained search input state (top bar owns rendering).
    #[must_use]
    pub fn search_input(&self) -> Entity<InputState> {
        self.search_ctl.input.clone()
    }

    /// Current search lifecycle state.
    #[must_use]
    pub const fn search_state(&self) -> &SearchState {
        &self.search_ctl.state
    }

    /// Current player transport/UI state (shell-flow tests;
    /// rendering reads the same field).
    #[must_use]
    pub const fn player_state(&self) -> &PlayerUiState {
        &self.player_ctl.ui
    }

    /// Saved capture preferences snapshot (test/UI-state access).
    #[must_use]
    pub fn capture_settings(&self) -> TestCaptureSettings {
        let capture = self
            .settings_ctl
            .settings
            .player_preferences
            .capture
            .sanitized();
        TestCaptureSettings {
            format: capture.format.label(),
            include_subtitles: capture.include_subtitles,
            show_buttons: capture.show_buttons,
            screenshots_folder: capture.screenshots_folder,
            recordings_folder: capture.recordings_folder,
        }
    }

    /// Title of the media bound to the live player session, if any
    /// (session identity observable without a `WebView`).
    #[must_use]
    pub fn player_media_title(&self) -> Option<&str> {
        self.player_ctl
            .player_media
            .as_ref()
            .map(|media| media.title.as_str())
    }

    /// Season/episode label of the media bound to the live player session,
    /// if any (test/UI-state access).
    #[must_use]
    pub fn player_media_episode_label(&self) -> Option<&str> {
        self.player_ctl
            .player_media
            .as_ref()
            .and_then(|media| media.episode_label.as_deref())
    }

    /// Whether the player window is in OS fullscreen.
    #[must_use]
    pub const fn player_is_fullscreen(&self) -> bool {
        self.player_ctl.player_fullscreen
    }

    /// The status strip's current text, if any (e.g. the
    /// episode-navigation refusal for unverified neighbours).
    #[must_use]
    pub fn status_text(&self) -> Option<&str> {
        self.status.as_ref().map(|status| status.text.as_str())
    }

    /// Whether `id` is in the active watchlist controller
    /// (optimistic-update test/UI-state access).
    #[must_use]
    pub fn watchlist_contains(&self, id: &str) -> bool {
        self.watchlist_ctl.contains(id)
    }

    /// Number of queued (not yet in-flight) persistence payloads
    /// (test access).
    #[must_use]
    pub fn queued_persist_count(&self) -> usize {
        self.persistence.pending_count()
    }

    /// Drive one direct watchlist toggle through the real handler
    /// (blocked-profile test seam).
    pub fn toggle_watchlist_direct(&mut self, id: &str, cx: &mut Context<Self>) {
        let media = MediaRef {
            id: id.to_string(),
            title: id.to_string(),
            kind: MediaKind::ExternalRef,
            source_label: "Stream".to_string(),
            play_target: Some(id.to_string()),
            ..MediaRef::default()
        };
        self.toggle_watchlist(&media, cx);
    }

    /// Drive one direct rating press through the real handler
    /// (blocked-profile test seam).
    pub fn rate_media_direct(&mut self, id: &str, like: bool, cx: &mut Context<Self>) {
        let media = MediaRef {
            id: id.to_string(),
            title: id.to_string(),
            kind: MediaKind::ExternalRef,
            source_label: "Stream".to_string(),
            play_target: Some(id.to_string()),
            ..MediaRef::default()
        };
        let value = if like {
            RatingValue::Like
        } else {
            RatingValue::Dislike
        };
        self.rate_media(&media, value, cx);
    }

    /// Drive the real settings-save handler (blocked-profile
    /// test seam).
    pub fn save_settings_direct(&mut self, cx: &mut Context<Self>) {
        self.save_settings(cx);
    }
}

#[cfg(feature = "vistora-tests")]
mod test_api;
#[cfg(feature = "vistora-tests")]
pub use test_api::{
    TestCatalogKind, TestCatalogRow, TestCatalogSeed, TestExploreRemoteSeed, TestExploreSource,
    TestHomeCounts,
};
