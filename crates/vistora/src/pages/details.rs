mod actions;
mod body;
mod collections;
mod hero;
mod ratings;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::v_flex;
use gpui_kit::component::input::InputState;
use gpui_kit::{App, Entity, IntoElement, ParentElement as _, Styled as _};

use super::details_layout::DetailsLayout;
use crate::components::collections::CollectionActionHandler;
use crate::components::poster_card::{PlayHandler, WatchlistHandler, play_button_label};
use crate::components::states::empty_state_with_icon;
use crate::services::MediaRef;
use crate::services::collections_service::Collection;
use crate::services::episode_service::SeriesEpisodes;
use crate::services::history_service::is_resumable_position;
use crate::services::ratings_service::RatingValue;
use crate::state::details_state::EpisodeRenderData;

use body::{DetailsBodyInputs, build_meta, details_body};
use hero::{BackControlInputs, HeroInputs, render_hero};

pub(crate) type BackHandler = Rc<dyn Fn(&mut gpui_kit::Window, &mut gpui_kit::App)>;

pub(crate) type ReportHandler = Rc<dyn Fn(MediaRef, &mut gpui_kit::Window, &mut gpui_kit::App)>;

pub(crate) type DownloadHandler = Rc<dyn Fn(MediaRef, &mut gpui_kit::Window, &mut gpui_kit::App)>;

pub(crate) type RatingHandler =
    Rc<dyn Fn(MediaRef, RatingValue, &mut gpui_kit::Window, &mut gpui_kit::App)>;

pub(crate) fn resume_position(
    map: &HashMap<String, u64>,
    episode_label: Option<&str>,
) -> Option<u64> {
    map.get(episode_label.unwrap_or(""))
        .copied()
        .filter(|secs| is_resumable_position(*secs))
}

pub(crate) struct DetailsRenderInputs<'a> {
    pub(crate) media: Option<&'a MediaRef>,
    pub(crate) in_watchlist: bool,
    pub(crate) rating: Option<RatingValue>,
    pub(crate) local_copy: Option<&'a str>,
    pub(crate) episodes: Option<&'a SeriesEpisodes>,
    pub(crate) episodes_loading: bool,
    pub(crate) episodes_error: Option<&'a str>,
    pub(crate) episode_data: &'a EpisodeRenderData<'a>,
    pub(crate) local_library: &'a [MediaRef],
    pub(crate) collections: &'a [Collection],
    pub(crate) collection_new_name_input: &'a Entity<InputState>,
    pub(crate) on_collection: &'a CollectionActionHandler,
    pub(crate) on_play: PlayHandler,
    pub(crate) on_toggle_watchlist: WatchlistHandler,
    pub(crate) on_rate: RatingHandler,
    pub(crate) on_report: ReportHandler,
    pub(crate) on_download: DownloadHandler,
    pub(crate) on_back: BackHandler,
    pub(crate) back_label: &'a str,
    pub(crate) back_focus: &'a gpui_kit::FocusHandle,
    pub(crate) viewport_width: f32,
}

pub(crate) fn render(inputs: &DetailsRenderInputs<'_>, cx: &mut App) -> impl IntoElement {
    let media = inputs.media;
    let layout = DetailsLayout::new(
        inputs.viewport_width,
        media.map_or("", |selected| selected.title.as_str()),
    );
    let back = BackControlInputs {
        label: inputs.back_label,
        focus_handle: inputs.back_focus,
        on_back: &inputs.on_back,
    };
    let Some(media) = media else {
        return v_flex()
            .w_full()
            .min_w_0()
            .gap_4()
            .px(gpui_kit::rems(layout.padding_rems))
            .py(gpui_kit::rems(2.0))
            .child(empty_state_with_icon(
                "No title selected",
                "Open a movie or series from Home, Explore or Search to see its details here.",
                IconName::Clapperboard,
                None,
                cx,
            ));
    };

    let meta = build_meta(media);
    let play_label = play_button_label(resume_position(
        inputs.episode_data.resume_positions,
        media.episode_label.as_deref(),
    ));

    let page = v_flex().w_full().min_w_0();
    let page = page.child(render_hero(
        &HeroInputs {
            media,
            meta: &meta,
            in_watchlist: inputs.in_watchlist,
            rating: inputs.rating,
            play_label: &play_label,
            layout,
            on_play: &inputs.on_play,
            on_toggle_watchlist: &inputs.on_toggle_watchlist,
            on_rate: &inputs.on_rate,
            on_report: &inputs.on_report,
            on_download: &inputs.on_download,
        },
        &back,
        cx,
    ));
    page.child(details_body(
        &DetailsBodyInputs {
            media,
            local_copy: inputs.local_copy,
            episodes: inputs.episodes,
            episodes_loading: inputs.episodes_loading,
            episodes_error: inputs.episodes_error,
            episode_data: inputs.episode_data,
            local_library: inputs.local_library,
            collections: inputs.collections,
            collection_new_name_input: inputs.collection_new_name_input,
            on_collection: inputs.on_collection,
            on_play: &inputs.on_play,
            layout,
        },
        cx,
    ))
}
