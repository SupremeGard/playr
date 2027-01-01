use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::InputState;
use gpui_kit::{
    App, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div,
};

use crate::components::collections::CollectionActionHandler;
use crate::components::poster_card::PlayHandler;
use crate::services::MediaRef;
use crate::services::collections_service::Collection;
use crate::services::episode_service::SeriesEpisodes;
use crate::services::metadata_resolution;
use crate::services::{MediaKind, kind_label_for};
use crate::state::details_state::EpisodeRenderData;
use crate::state::ui_copy::quality_text;

use super::super::details_episodes::{EpisodesInputs, render_episodes};
use super::super::details_layout::DetailsLayout;
use super::collections::collections_section;
use super::hero::MetaEntry;

pub(super) fn build_meta(media: &MediaRef) -> Vec<MetaEntry> {
    let mut meta = vec![MetaEntry::Text(media.source_label.clone())];
    if let Some(year) = media.year {
        meta.push(MetaEntry::Text(year.to_string()));
    }
    meta.push(MetaEntry::Text(kind_label_for(media.kind).to_string()));
    if let Some(episode) = &media.episode_label {
        meta.push(MetaEntry::Text(episode.clone()));
    }
    if let Some(quality) = media.quality {
        meta.push(MetaEntry::Text(quality_text(quality)));
    }
    if media.seeds > 0 {
        meta.push(MetaEntry::Text(format!("{} seeds", media.seeds)));
    }
    if let Some(rating) = media.rating {
        meta.push(MetaEntry::Rating(rating));
    }
    if !media.genres.is_empty() {
        meta.push(MetaEntry::Text(media.genres.join(", ")));
    }
    meta
}

pub(super) struct DetailsBodyInputs<'a> {
    pub(super) media: &'a MediaRef,
    pub(super) local_copy: Option<&'a str>,
    pub(super) episodes: Option<&'a SeriesEpisodes>,
    pub(super) episodes_loading: bool,
    pub(super) episodes_error: Option<&'a str>,
    pub(super) episode_data: &'a EpisodeRenderData<'a>,
    pub(super) local_library: &'a [MediaRef],
    pub(super) collections: &'a [Collection],
    pub(super) collection_new_name_input: &'a Entity<InputState>,
    pub(super) on_collection: &'a CollectionActionHandler,
    pub(super) on_play: &'a PlayHandler,
    pub(super) layout: DetailsLayout,
}

pub(super) fn details_body(inputs: &DetailsBodyInputs<'_>, cx: &mut App) -> impl IntoElement {
    let DetailsBodyInputs {
        media,
        local_copy,
        episodes,
        episodes_loading,
        episodes_error,
        episode_data,
        local_library,
        collections,
        collection_new_name_input,
        on_collection,
        on_play,
        layout,
    } = inputs;
    let media = *media;
    let layout = *layout;
    let mut body = v_flex()
        .w_full()
        .min_w_0()
        .gap_4()
        .px(gpui_kit::rems(layout.padding_rems))
        .pt(gpui_kit::rems(1.5))
        .pb(gpui_kit::rems(2.5));
    if media.play_target.is_none() {
        let note = if metadata_resolution::metadata_title_resolvable(media) {
            "No confirmed source yet — Play will search for a matching source."
        } else {
            "No playable source confirmed for this entry yet. Metadata hits become playable only after the backend resolves them."
        };
        body = body.child(
            div()
                .id("details-source-note")
                .role(Role::Status)
                .aria_label(note)
                .test_support()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(note),
        );
    }
    if let Some(path) = local_copy {
        body = body.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(format!("Local copy: {path}")),
        );
    }
    body = body.child(collections_section(
        media,
        collections,
        collection_new_name_input,
        on_collection,
        cx,
    ));
    let series_kind = matches!(
        media.kind,
        MediaKind::Series | MediaKind::Season | MediaKind::Episode
    );
    if series_kind {
        body = body.child(render_episodes(
            &EpisodesInputs {
                media,
                episodes: *episodes,
                loading: *episodes_loading,
                error: *episodes_error,
                episode_data,
                local_library,
                on_play,
                narrow: layout.narrow,
            },
            cx,
        ));
    }
    if series_kind && episodes.is_some() {
        body = body.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Episode lists, watched status and next episode come from your play history and TVMaze."),
        );
    }
    body
}
