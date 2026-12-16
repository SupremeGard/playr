//! Shell test-accessors (issue #104): the `VistoraView` getters the
//! UI integration test drives through `vistora::test_api`, extracted
//! from `app.rs` so the shell file stays under its #84 size budget.
//! Inherent impls must live in this crate; placement in a sibling
//! module changes no behaviour.

use gpui_kit::Entity;
use gpui_kit::component::input::InputState;

use super::app::VistoraView;
use super::navigation::Page;
use super::pages::search::SearchState;
use super::player_ui_state::PlayerUiState;
use super::services::error::Result;
use super::services::report_service;

impl VistoraView {
    /// Append an adult-content report line (admin review) at the
    /// boot-captured root (issue #85).
    pub(crate) fn report_title(&self, title: &str, source: &str) -> Result<()> {
        report_service::report_title(self.profiles_ctl.state_root.as_deref(), title, source)
    }
}

#[cfg_attr(
    not(feature = "vistora-tests"),
    allow(
        dead_code,
        reason = "used by tests/vistora_ui.rs through vistora::test_api"
    )
)]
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

    /// Whether the boot PIN gate is up (issue #58; test/UI-state access).
    #[must_use]
    pub const fn pin_gate_is_active(&self) -> bool {
        self.profiles_ctl.pin_gate.is_some()
    }

    /// The PIN gate's surface message, if any (issue #58; never carries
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

    /// Whether the sidebar is collapsed to icons.
    #[must_use]
    pub const fn collapsed(&self) -> bool {
        self.collapsed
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

    /// Current player transport/UI state (issue #92 shell-flow tests;
    /// rendering reads the same field).
    #[must_use]
    pub const fn player_state(&self) -> &PlayerUiState {
        &self.player_ctl.ui
    }

    /// Title of the media bound to the live player session, if any
    /// (issue #92; session identity observable without a WebView).
    #[must_use]
    pub fn player_media_title(&self) -> Option<&str> {
        self.player_ctl
            .player_media
            .as_ref()
            .map(|media| media.title.as_str())
    }

    /// Whether the player window is in OS fullscreen (issue #92).
    #[must_use]
    pub const fn player_is_fullscreen(&self) -> bool {
        self.player_ctl.player_fullscreen
    }

    /// The status strip's current text, if any (issue #92; e.g. the
    /// episode-navigation refusal for unverified neighbours).
    #[must_use]
    pub fn status_text(&self) -> Option<&str> {
        self.status.as_ref().map(|status| status.text.as_str())
    }
}
