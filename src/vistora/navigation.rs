//! Navigation model: pages, their stable ids/labels/icons, and the global
//! keyboard commands (declared once, bound in `mod.rs`, handled by the shell).

use gpui_kit::assets::IconName;
use gpui_kit::{actions, KeyBinding};

actions!(
    vistora,
    [
        /// Quit VISTORA.
        Quit,
        /// Collapse or expand the sidebar.
        ToggleSidebar,
        /// Focus the search field.
        FocusSearch,
        /// Toggle embedded playback.
        PlayerToggle,
        /// Seek back 10 seconds in the embedded player.
        PlayerSeekBack,
        /// Seek forward 10 seconds in the embedded player.
        PlayerSeekForward,
        /// Toggle fullscreen in the embedded player.
        PlayerFullscreen,
        /// Toggle mute in the embedded player.
        PlayerMute,
        /// Leave the embedded player (Escape).
        PlayerBack
    ]
);

/// Key context carried by the shell root; every global binding scopes to it.
pub const CONTEXT: &str = "Vistora";

/// Register global keybindings. Must run after `gpui_kit::init` and before
/// any `cx.set_menus` call.
pub fn bind_keys(cx: &mut gpui_kit::App) {
    // `secondary-*` is an alias `KeyBinding::new` cannot parse (it needs
    // `KeyBinding::load`), so spell the platform modifier out.
    let (quit, toggle, search) = if cx.platform_info().is_mac() {
        ("cmd-q", "cmd-b", "cmd-k")
    } else {
        ("ctrl-q", "ctrl-b", "ctrl-k")
    };
    cx.bind_keys([
        KeyBinding::new(quit, Quit, Some(CONTEXT)),
        KeyBinding::new(toggle, ToggleSidebar, Some(CONTEXT)),
        KeyBinding::new(search, FocusSearch, Some(CONTEXT)),
    ]);
    // Embedded-player transport (scoped to the player page context;
    // note the native WebView surface may keep key focus while playing).
    cx.bind_keys([
        KeyBinding::new(
            "space",
            PlayerToggle,
            Some(crate::vistora::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "k",
            PlayerToggle,
            Some(crate::vistora::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "left",
            PlayerSeekBack,
            Some(crate::vistora::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "right",
            PlayerSeekForward,
            Some(crate::vistora::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "f",
            PlayerFullscreen,
            Some(crate::vistora::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "m",
            PlayerMute,
            Some(crate::vistora::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "escape",
            PlayerBack,
            Some(crate::vistora::pages::player::PLAYER_CONTEXT),
        ),
    ]);
}

/// Top-level destinations, in sidebar order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    /// Cinematic dashboard.
    Home,
    /// Catalog browsing with filters.
    Explore,
    /// Universal search.
    Search,
    /// Saved titles.
    Watchlist,
    /// Resume points.
    ContinueWatching,
    /// Full watch history.
    History,
    /// Local files.
    Library,
    /// Preferences and diagnostics.
    Settings,
    /// Title details for the currently selected item.
    Details,
    /// Embedded in-app playback for the currently playing item.
    Player,
}

impl Page {
    /// All sidebar destinations (Details is reached by opening a title).
    pub const SIDEBAR: &[Self] = &[
        Self::Home,
        Self::Explore,
        Self::Search,
        Self::Watchlist,
        Self::ContinueWatching,
        Self::History,
        Self::Library,
        Self::Settings,
    ];

    /// Sidebar section heading this page sits under.
    #[must_use]
    pub const fn section(&self) -> &'static str {
        match self {
            Self::Home | Self::Explore | Self::Search => "Discover",
            Self::Watchlist | Self::ContinueWatching | Self::History => "Your Space",
            Self::Library | Self::Details | Self::Player => "Library",
            Self::Settings => "Settings",
        }
    }

    /// Stable domain id (ElementId/sidebar identity — never a list index).
    #[must_use]
    pub const fn id(&self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Explore => "explore",
            Self::Search => "search",
            Self::Watchlist => "watchlist",
            Self::ContinueWatching => "continue-watching",
            Self::History => "history",
            Self::Library => "library",
            Self::Settings => "settings",
            Self::Details => "details",
            Self::Player => "player",
        }
    }

    /// Sidebar/topbar label (single canonical term per destination).
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Explore => "Explore",
            Self::Search => "Search",
            Self::Watchlist => "Watchlist",
            Self::ContinueWatching => "Continue Watching",
            Self::History => "History",
            Self::Library => "Local Library",
            Self::Settings => "Settings",
            Self::Details => "Details",
            Self::Player => "Player",
        }
    }

    /// Lucide icon for the destination.
    #[must_use]
    pub const fn icon(&self) -> IconName {
        match self {
            Self::Home => IconName::House,
            Self::Explore => IconName::Compass,
            Self::Search => IconName::Search,
            Self::Watchlist => IconName::Bookmark,
            Self::ContinueWatching => IconName::MonitorPlay,
            Self::History => IconName::Clock,
            Self::Library => IconName::FolderOpen,
            Self::Settings => IconName::Settings,
            Self::Details => IconName::Clapperboard,
            Self::Player => IconName::Play,
        }
    }
}
