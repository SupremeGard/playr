use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, rems,
};

use super::inputs::TvCardHandlers;
use super::local::tv_rows;
use crate::components::controls::skeleton;
use crate::components::episode_card::EpisodeCard;
use crate::components::poster_card::{OpenHandler, WatchlistHandler};
use crate::components::poster_row::{
    RAIL_SECTION_GAP_REMS, RailInputs, RailVariant, rail, rail_heading, rail_track,
};
use crate::components::states::{episode_card_width_rems, skeleton_dims, skeleton_row};
use crate::services::MediaRef;
use crate::services::episode_label::episode_coords;
use crate::services::library_service::recently_added_top;
use crate::theme::FONT_DISPLAY;

const RECENT_EPISODE_LIMIT: usize = 16;

pub(super) fn section_heading(id: &str, title: &str, cx: &App) -> AnyElement {
    div()
        .id(id.to_string())
        .role(Role::Heading)
        .aria_label(title.to_string())
        .test_support()
        .font_family(FONT_DISPLAY)
        .text_size(rems(1.375))
        .font_bold()
        .line_height(gpui_kit::relative(1.1))
        .text_color(cx.theme().foreground)
        .child(title.to_string())
        .into_any_element()
}

fn skeleton_section(id: &str, title: &str, narrow: bool, cx: &mut App) -> AnyElement {
    let (count, width_rems) = skeleton_dims(narrow);
    v_flex()
        .id(id.to_string())
        .role(Role::Status)
        .aria_label(format!("Loading {title}"))
        .test_support()
        .w_full()
        .min_w_0()
        .gap(rems(RAIL_SECTION_GAP_REMS))
        .child(rail_heading(title, None, cx))
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Loading…"),
        )
        .child(h_flex().gap_3().children((0..count).map(|_| {
            skeleton(cx)
                .w(rems(width_rems))
                .h(rems(width_rems * 1.5))
                .flex_shrink_0()
                .into_any_element()
        })))
        .into_any_element()
}

fn note_section(id: &str, title: &str, message: &str, cx: &mut App) -> AnyElement {
    v_flex()
        .w_full()
        .min_w_0()
        .gap(rems(RAIL_SECTION_GAP_REMS))
        .child(rail_heading(title, None, cx))
        .child(
            div()
                .id(id.to_string())
                .role(Role::Note)
                .aria_label(message.to_string())
                .test_support()
                .max_w(rems(46.0))
                .text_size(rems(0.875))
                .line_height(gpui_kit::relative(1.5))
                .text_color(cx.theme().muted_foreground)
                .child(message.to_string()),
        )
        .into_any_element()
}

pub(super) struct RemoteSectionInputs<'a> {
    pub(super) slug: &'a str,
    pub(super) rail_id: &'a str,
    pub(super) title: &'a str,
    pub(super) items: &'a [MediaRef],
    pub(super) loading: bool,
    pub(super) has_tmdb_key: bool,
    pub(super) empty_note: &'a str,
    pub(super) key_note: &'a str,
    pub(super) narrow: bool,
    pub(super) watchlisted: &'a dyn Fn(&str) -> bool,
    pub(super) on_open: &'a OpenHandler,
    pub(super) on_toggle_watchlist: &'a WatchlistHandler,
}

pub(super) fn remote_section(inputs: &RemoteSectionInputs<'_>, cx: &mut App) -> AnyElement {
    let items = tv_rows(inputs.items);
    if !items.is_empty() {
        return rail(
            &RailInputs {
                id: inputs.rail_id,
                title: inputs.title,
                items: &items,
                watchlisted: inputs.watchlisted,
                on_open: inputs.on_open,
                on_toggle_watchlist: inputs.on_toggle_watchlist,
                on_play: None,
                variant: RailVariant::Standard,
                new_badges: false,
                narrow: inputs.narrow,
                see_all: None,
            },
            cx,
        );
    }
    if inputs.loading {
        return skeleton_section(
            &format!("tv-shows-skeleton-{}", inputs.slug),
            inputs.title,
            inputs.narrow,
            cx,
        );
    }
    let message = if inputs.has_tmdb_key {
        inputs.empty_note
    } else {
        inputs.key_note
    };
    note_section(
        &format!("tv-shows-note-{}", inputs.slug),
        inputs.title,
        message,
        cx,
    )
}

pub(super) fn recent_episodes_rail(
    library: &[MediaRef],
    loading: bool,
    narrow: bool,
    handlers: &TvCardHandlers<'_>,
    cx: &mut App,
) -> Option<AnyElement> {
    let with_metadata: Vec<MediaRef> = library
        .iter()
        .filter(|media| {
            media
                .episode_label
                .as_deref()
                .is_some_and(|label| episode_coords(label).is_some())
        })
        .cloned()
        .collect();
    let recent: Vec<MediaRef> = recently_added_top(&with_metadata, RECENT_EPISODE_LIMIT)
        .into_iter()
        .cloned()
        .collect();
    if recent.is_empty() {
        if loading {
            let (count, width_rems) = skeleton_dims(narrow);
            return Some(
                div()
                    .id("tv-shows-skeleton-recent-episodes")
                    .role(Role::Status)
                    .aria_label("Loading Recently added episodes")
                    .test_support()
                    .child(skeleton_row(
                        "Recently added episodes",
                        count,
                        width_rems,
                        cx,
                    ))
                    .into_any_element(),
            );
        }
        return None;
    }
    let width_rems = episode_card_width_rems(narrow);
    let cards: Vec<AnyElement> = recent
        .iter()
        .enumerate()
        .map(|(index, media)| {
            EpisodeCard::new(
                media.clone(),
                (handlers.watchlisted)(&media.id),
                handlers.on_open.clone(),
                handlers.on_toggle_watchlist.clone(),
            )
            .with_focus_key(format!("tv-shows-recent-episodes-{index}-{}", media.id))
            .with_play(handlers.on_play.clone())
            .with_width_rems(width_rems)
            .into_any_element()
        })
        .collect();
    Some(
        v_flex()
            .w_full()
            .min_w_0()
            .gap(rems(RAIL_SECTION_GAP_REMS))
            .child(rail_heading("Recently added episodes", None, cx))
            .child(rail_track("tv-shows-rail-recent-episodes", cards))
            .into_any_element(),
    )
}
