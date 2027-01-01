use gpui_kit::assets::IconName;
use gpui_kit::{AnyElement, App};

use crate::pages::player::PlayerHandler;
use crate::state::player_ui_state::{INFO_PANEL_TITLE, PlayerMenuKind};

use super::{HeaderSpec, MenuPlacement, panel_header, panel_root};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PlayerMenuChrome {
    pub(crate) kind: PlayerMenuKind,
    pub(crate) title: &'static str,
    pub(crate) icon: IconName,
    pub(crate) toggle_id: &'static str,
    pub(crate) close_id: &'static str,
    pub(crate) close_label: &'static str,
    pub(crate) panel_id: &'static str,
}

pub(crate) const PLAYER_MENU_CHROME: &[PlayerMenuChrome] = &[
    PlayerMenuChrome {
        kind: PlayerMenuKind::Tracks,
        title: "Audio & subtitles",
        icon: IconName::Captions,
        toggle_id: "player-toggle-tracks",
        close_id: "player-tracks-close",
        close_label: "Close audio & subtitles",
        panel_id: "player-tracks-panel",
    },
    PlayerMenuChrome {
        kind: PlayerMenuKind::Options,
        title: "Playback options",
        icon: IconName::SlidersHorizontal,
        toggle_id: "player-toggle-options",
        close_id: "player-options-close",
        close_label: "Close playback options",
        panel_id: "player-options-panel",
    },
    PlayerMenuChrome {
        kind: PlayerMenuKind::Chapters,
        title: "Chapters",
        icon: IconName::List,
        toggle_id: "player-toggle-chapters",
        close_id: "player-chapters-close",
        close_label: "Close chapters",
        panel_id: "player-chapter-list",
    },
    PlayerMenuChrome {
        kind: PlayerMenuKind::Video,
        title: "Video adjustments",
        icon: IconName::Clapperboard,
        toggle_id: "player-toggle-video",
        close_id: "player-video-close",
        close_label: "Close video adjustments",
        panel_id: "player-video-panel",
    },
    PlayerMenuChrome {
        kind: PlayerMenuKind::AudioEffects,
        title: "Audio effects",
        icon: IconName::AudioLines,
        toggle_id: "player-toggle-audio-effects",
        close_id: "player-audio-effects-close",
        close_label: "Close audio effects",
        panel_id: "player-audio-effects-panel",
    },
    PlayerMenuChrome {
        kind: PlayerMenuKind::Info,
        title: INFO_PANEL_TITLE,
        icon: IconName::Info,
        toggle_id: "player-toggle-info",
        close_id: "player-info-close",
        close_label: "Close media information",
        panel_id: "player-info-panel",
    },
    PlayerMenuChrome {
        kind: PlayerMenuKind::Bookmarks,
        title: "Bookmarks",
        icon: IconName::Bookmark,
        toggle_id: "player-toggle-bookmarks",
        close_id: "player-bookmarks-close",
        close_label: "Close bookmarks",
        panel_id: "player-bookmarks-panel",
    },
];

pub(super) fn menu_header(
    kind: PlayerMenuKind,
    meta: Option<(&'static str, String)>,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let chrome = super::menu_chrome(kind);
    panel_header(
        HeaderSpec {
            title: chrome.title,
            icon: chrome.icon,
            meta,
            close_id: chrome.close_id,
            close_label: chrome.close_label,
            on_command,
        },
        cx,
    )
}

pub(super) fn menu_panel_root(
    kind: PlayerMenuKind,
    placement: MenuPlacement,
    children: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    let chrome = super::menu_chrome(kind);
    panel_root(chrome.panel_id, chrome.title, placement, children, cx)
}
