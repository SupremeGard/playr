use gpui_kit::assets::IconName;
use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Styled as _, div, rems};

use crate::pages::player::PlayerHandler;
use crate::state::player_ui_state::{
    FIND_SUBTITLES_LABEL, FIND_SUBTITLES_ROW_LABEL, PlayerCommand, PlayerMenuModel,
};

use super::style;
use super::tracks_audio::{audio_track_row, tracks_audio_detail_rows, tracks_audio_row};
use super::tracks_subtitles::{subtitle_search_note_row, tracks_subtitle_rows};
use super::{
    ActionRowSpec, HeaderSpec, MenuPlacement, action_row, menu_icon, panel_header, panel_root,
    section_label, separator,
};

pub(super) fn tracks_panel(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    placement: MenuPlacement,
    cx: &App,
) -> AnyElement {
    let mut children = vec![
        panel_header(
            HeaderSpec {
                title: "Audio & subtitles",
                icon: IconName::Captions,
                meta: None,
                close_id: "player-tracks-close",
                close_label: "Close audio & subtitles",
                on_command,
            },
            cx,
        ),
        section_label("Audio", cx),
        tracks_audio_row(model, on_command, cx),
    ];
    for track in &model.audio_tracks {
        children.push(audio_track_row(track, model, on_command, cx));
    }
    children.extend(tracks_audio_detail_rows(model, on_command, cx));
    children.extend([separator(cx), section_label("Subtitles", cx)]);
    children.extend(tracks_subtitle_rows(model, on_command, cx));
    children.push(separator(cx));
    if model.subtitle_search_available {
        children.push(tracks_find_subtitles_row(model, on_command, cx));
    }
    children.push(tracks_load_row(model, on_command, cx));
    if let Some(note) = model.subtitle_search_note.as_deref() {
        children.push(subtitle_search_note_row(note, cx));
    }
    panel_root(
        "player-tracks-panel",
        "Audio & subtitles",
        placement,
        children,
        cx,
    )
}

fn tracks_find_subtitles_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let children = vec![
        menu_icon(IconName::Search, cx.theme().muted_foreground),
        v_flex()
            .flex_1()
            .min_w_0()
            .gap(rems(style::MENU_FOOTNOTE_GAP_REMS))
            .child(
                div()
                    .line_clamp(1)
                    .text_color(cx.theme().foreground)
                    .child(FIND_SUBTITLES_ROW_LABEL),
            )
            .child(
                div()
                    .line_clamp(1)
                    .text_size(rems(style::MENU_SMALL_TEXT_REMS))
                    .text_color(cx.theme().muted_foreground)
                    .child("Search OpenSubtitles"),
            )
            .into_any_element(),
    ];
    action_row(
        ActionRowSpec {
            id: "player-find-subtitles".into(),
            aria_label: FIND_SUBTITLES_LABEL.to_string(),
            command: PlayerCommand::OpenSubtitleSearch,
            selected: false,
            toggle: false,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn tracks_load_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let children = vec![
        menu_icon(IconName::FolderOpen, cx.theme().muted_foreground),
        v_flex()
            .flex_1()
            .min_w_0()
            .gap(rems(style::MENU_FOOTNOTE_GAP_REMS))
            .child(
                div()
                    .line_clamp(1)
                    .text_color(cx.theme().foreground)
                    .child("Load subtitle file…"),
            )
            .child(
                div()
                    .line_clamp(1)
                    .text_size(rems(style::MENU_SMALL_TEXT_REMS))
                    .text_color(cx.theme().muted_foreground)
                    .child("SRT, VTT, ASS, SSA, or SUB"),
            )
            .into_any_element(),
    ];
    action_row(
        ActionRowSpec {
            id: "player-load-subtitle".into(),
            aria_label: "Load subtitle file".to_string(),
            command: PlayerCommand::PickSubtitleFile,
            selected: false,
            toggle: false,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}
