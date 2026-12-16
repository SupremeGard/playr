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
        /// Focus the search field. No default key since issue #54: Ctrl/Cmd+K
        /// opens the command palette instead, whose "Search…" command
        /// dispatches this same behaviour (the shell keeps the handler).
        FocusSearch,
        /// Open or close the command palette overlay (Ctrl/Cmd+K).
        FocusPalette,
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
        /// Volume up 0.1 in the embedded player (↑, issue #67).
        PlayerVolumeUp,
        /// Volume down 0.1 in the embedded player (↓, issue #67).
        PlayerVolumeDown,
        /// Cycle playback speed in the embedded player (comma/period keys, issue #67).
        PlayerCycleSpeed,
        /// Play the verified next episode (key `n`, issue #67; the
        /// shell gates on its verified-neighbour flag).
        PlayerNextEpisode,
        /// Play the verified previous episode (key `p`, issue #67;
        /// same verified-flag gate).
        PlayerPrevEpisode,
        /// Leave the embedded player (Escape).
        PlayerBack
    ]
);

/// Key context carried by the shell root; every global binding scopes to it.
pub(crate) const CONTEXT: &str = "Vistora";

/// Key context while the command palette is open (issue #54): the shell
/// root carries this instead of [`CONTEXT`]/the player context, so player
/// transport keys and page actions cannot fire underneath the palette —
/// in particular Esc closes the palette and NEVER leaves the player.
pub(crate) const PALETTE_CONTEXT: &str = "VistoraPalette";

/// Register global keybindings. Must run after `gpui_kit::init` and before
/// any `cx.set_menus` call.
pub fn bind_keys(cx: &mut gpui_kit::App) {
    // `secondary-*` is an alias `KeyBinding::new` cannot parse (it needs
    // `KeyBinding::load`), so spell the platform modifier out.
    let (quit, toggle, palette) = if cx.platform_info().is_mac() {
        ("cmd-q", "cmd-b", "cmd-k")
    } else {
        ("ctrl-q", "ctrl-b", "ctrl-k")
    };
    cx.bind_keys([
        KeyBinding::new(quit, Quit, Some(CONTEXT)),
        KeyBinding::new(toggle, ToggleSidebar, Some(CONTEXT)),
        // Ctrl/Cmd+K toggles the command palette (issue #54) on every
        // page — including the Player page, under the player context.
        // FocusSearch keeps its handler but no key: the palette's
        // "Search…" command preserves that muscle memory.
        KeyBinding::new(palette, FocusPalette, Some(CONTEXT)),
        KeyBinding::new(
            palette,
            FocusPalette,
            Some(crate::vistora::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(palette, FocusPalette, Some(PALETTE_CONTEXT)),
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
        // Issue #67 extra shortcuts (GPUI layer; the bridge mirrors
        // them in JS — see `stream_format_service`). Volume/speed/
        // episode keys are unit actions here; digits 1-9 are
        // parameterized, so the shell routes them from its
        // `on_key_down` handler instead (palette-key precedent).
        // Speed binds both the unshifted punctuation keys and their
        // shifted forms (`</>`): `","`/`"."` plus `shift-,`/`shift-.`.
        KeyBinding::new(
            "up",
            PlayerVolumeUp,
            Some(crate::vistora::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "down",
            PlayerVolumeDown,
            Some(crate::vistora::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            ",",
            PlayerCycleSpeed,
            Some(crate::vistora::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            ".",
            PlayerCycleSpeed,
            Some(crate::vistora::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "shift-,",
            PlayerCycleSpeed,
            Some(crate::vistora::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "shift-.",
            PlayerCycleSpeed,
            Some(crate::vistora::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "n",
            PlayerNextEpisode,
            Some(crate::vistora::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "p",
            PlayerPrevEpisode,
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
    /// Watch statistics derived from playback facts (issue #66).
    Statistics,
    /// Local files.
    Library,
    /// Preferences and diagnostics.
    Settings,
    /// Title details for the currently selected item.
    Details,
    /// One manual collection's detail view (issue #59; reached by
    /// opening a collection card, never a sidebar destination —
    /// collections are listed on Home and the Library page).
    Collection,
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
        Self::Statistics,
        Self::Library,
        Self::Settings,
    ];

    /// Sidebar section heading this page sits under.
    #[must_use]
    pub const fn section(&self) -> &'static str {
        match self {
            Self::Home | Self::Explore | Self::Search => "Discover",
            Self::Watchlist | Self::ContinueWatching | Self::History | Self::Statistics => {
                "Your Space"
            }
            Self::Library | Self::Details | Self::Player | Self::Collection => "Library",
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
            Self::Statistics => "statistics",
            Self::Library => "library",
            Self::Settings => "settings",
            Self::Details => "details",
            Self::Collection => "collection",
            Self::Player => "player",
        }
    }

    /// Sidebar label in the frame's caps/short form (issue #80 B7a,
    /// B6 A16): `HOME`, `STATS`, `LOCAL`, `CONTINUE`, ….
    /// Accessible/canonical names use [`Self::canonical_label`].
    /// Details/Collection/Player are not sidebar destinations and no
    /// caller reads their labels today; they are caps here only for
    /// consistency.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Home => "HOME",
            Self::Explore => "EXPLORE",
            Self::Search => "SEARCH",
            Self::Watchlist => "WATCHLIST",
            Self::ContinueWatching => "CONTINUE",
            Self::History => "HISTORY",
            Self::Statistics => "STATS",
            Self::Library => "LOCAL",
            Self::Settings => "SETTINGS",
            Self::Details => "DETAILS",
            Self::Collection => "COLLECTION",
            Self::Player => "PLAYER",
        }
    }

    /// Canonical (sentence-case) destination name: the pre-B7a
    /// [`Self::label`] values. Rail tooltips and command-palette
    /// titles/keywords use this so accessible names and search keep
    /// the full terms (`Statistics`, `Local Library`, …).
    #[must_use]
    pub const fn canonical_label(&self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Explore => "Explore",
            Self::Search => "Search",
            Self::Watchlist => "Watchlist",
            Self::ContinueWatching => "Continue Watching",
            Self::History => "History",
            Self::Statistics => "Statistics",
            Self::Library => "Local Library",
            Self::Settings => "Settings",
            Self::Details => "Details",
            Self::Collection => "Collection",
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
            Self::Statistics => IconName::ChartColumn,
            Self::Library => IconName::FolderOpen,
            Self::Settings => IconName::Settings,
            Self::Details => IconName::Clapperboard,
            Self::Collection => IconName::Folder,
            Self::Player => IconName::Play,
        }
    }
}
