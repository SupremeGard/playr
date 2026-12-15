//! Title details for the selected item. Artwork/episode metadata slots are
//! honest placeholders until the metadata services land (Phase 5); local
//! copies and playback/watchlist actions are wired to real services now.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::{
    div, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    StyledImage as _,
};

use super::collection::{CollectionAction, CollectionActionHandler};
use super::PlayHandler;
use crate::vistora::components::poster_card::WatchlistHandler;
use crate::vistora::components::states::{empty_state, loading_state};
use crate::vistora::services::artwork_service;
use crate::vistora::services::collections_service::Collection;
use crate::vistora::services::episode_service::{
    next_unwatched, season_label, season_progress, EpisodeView, SeasonProgress, SeriesEpisodes,
};
use crate::vistora::services::history_service::format_position;
use crate::vistora::services::ratings_service::RatingValue;
use crate::vistora::services::MediaRef;

/// "Report adult content" callback (shell records title+source for
/// admin review and surfaces the outcome via its status line).
pub type ReportHandler = Rc<dyn Fn(MediaRef, &mut gpui_kit::Window, &mut gpui_kit::App)>;

/// Like/dislike callback (issue #65): the shell records the rating
/// for this profile; rating the already-active value again clears it.
pub type RatingHandler =
    Rc<dyn Fn(MediaRef, RatingValue, &mut gpui_kit::Window, &mut gpui_kit::App)>;

/// Resume position for `episode_label` (`None` → the movie/non-episode
/// `""` key) from a precomputed resume map, when it is over 3 seconds.
/// Pure; the map is built by the caller (see
/// `history_service::resume_positions_for_title`), so the page does no I/O.
fn resume_position(map: &HashMap<String, u64>, episode_label: Option<&str>) -> Option<u64> {
    map.get(episode_label.unwrap_or(""))
        .copied()
        .filter(|secs| *secs > 3)
}

/// `"Resume at {mm:ss}"` for a resume position over 3 seconds, else empty.
/// Mirrors home.rs's hero chip text (and its `format_position` shape);
/// the near-end case is settled at apply time in the player, so any
/// position the history layer accepted is labelled here.
fn episode_resume_label(position: Option<u64>) -> String {
    position
        .filter(|secs| *secs > 3)
        .map_or_else(String::new, |secs| {
            format!("Resume at {}", format_position(Some(secs)))
        })
}

/// Primary play-button label: resume text when the selected item/episode
/// has a usable resume position, else plain `"Play"`.
fn play_button_label(position: Option<u64>) -> String {
    let label = episode_resume_label(position);
    if label.is_empty() {
        "Play".to_string()
    } else {
        label
    }
}

/// Like-button label: names the active state when this title is
/// liked (clicking again clears the rating, issue #65).
const fn like_button_label(rating: Option<RatingValue>) -> &'static str {
    match rating {
        Some(RatingValue::Like) => "Liked",
        _ => "Like",
    }
}

/// Dislike-button label: names the active state when this title is
/// disliked (clicking again clears the rating, issue #65).
const fn dislike_button_label(rating: Option<RatingValue>) -> &'static str {
    match rating {
        Some(RatingValue::Dislike) => "Not recommended",
        _ => "Don't recommend",
    }
}

/// Like / Don't-recommend actions (issue #65), following the
/// watchlist button's pattern: the shell owns the ratings store and
/// the toggle-off semantics, this row only dispatches.
fn rating_row(
    media: &MediaRef,
    rating: Option<RatingValue>,
    on_rate: &RatingHandler,
) -> impl IntoElement {
    let like_media = media.clone();
    let like = on_rate.clone();
    let dislike_media = media.clone();
    let dislike = on_rate.clone();
    h_flex()
        .gap_2()
        .child(
            Button::new("details-like")
                .small()
                .label(like_button_label(rating))
                .on_click(move |_, window, cx| {
                    like(like_media.clone(), RatingValue::Like, window, cx);
                }),
        )
        .child(
            Button::new("details-dislike")
                .small()
                .label(dislike_button_label(rating))
                .on_click(move |_, window, cx| {
                    dislike(dislike_media.clone(), RatingValue::Dislike, window, cx);
                }),
        )
}

/// Membership toggle label for one collection row (issue #59).
const fn collection_toggle_label(is_member: bool) -> &'static str {
    if is_member {
        "Remove from collection"
    } else {
        "Add to collection"
    }
}

/// The collections section (issue #59): one toggle per collection for
/// the selected title, plus create-and-add. The shell owns the store;
/// every button dispatches a [`CollectionAction`] with this title.
fn collections_section(
    media: &MediaRef,
    collections: &[Collection],
    new_name_input: &Entity<InputState>,
    on_collection: &CollectionActionHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut section = v_flex().gap_2().child(
        div()
            .text_base()
            .font_semibold()
            .text_color(cx.theme().foreground)
            .child("Collections"),
    );
    if collections.is_empty() {
        section = section.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("No collections yet. Name one below to create it with this title."),
        );
    }
    for collection in collections {
        let toggle = on_collection.clone();
        let toggle_media = media.clone();
        let toggle_id = collection.id.clone();
        let is_member = collection.contains_member(&media.id);
        section = section.child(
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .text_color(cx.theme().foreground)
                        .child(collection.name.clone()),
                )
                .child(
                    Button::new(format!("details-collection-{}", collection.id))
                        .small()
                        .label(collection_toggle_label(is_member))
                        .on_click(move |_, window, cx| {
                            toggle(
                                CollectionAction::ToggleMember(
                                    toggle_media.clone(),
                                    toggle_id.clone(),
                                ),
                                window,
                                cx,
                            );
                        }),
                ),
        );
    }
    let create = on_collection.clone();
    let create_media = media.clone();
    section = section.child(
        h_flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(new_name_input).id("details-collection-new-name")),
            )
            .child(
                Button::new("details-collection-create")
                    .small()
                    .label("New collection")
                    .on_click(move |_, window, cx| {
                        create(
                            CollectionAction::CreateAndAdd(create_media.clone()),
                            window,
                            cx,
                        );
                    }),
            ),
    );
    section
}

/// Season header text, e.g. `"Season 2 — 1/3 watched"` (`0` → `"Specials …"`).
fn season_header_text(progress: &SeasonProgress) -> String {
    format!(
        "{} — {}/{} watched",
        season_label(progress.season),
        progress.watched,
        progress.total
    )
}

/// Meta entries as small muted-looking chips (year · rating · kind · genres …).
fn meta_row(meta: &[String], cx: &mut App) -> impl IntoElement {
    let mut row = h_flex().gap_2().flex_wrap();
    for item in meta {
        row = row.child(
            div()
                .rounded_full()
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().secondary.opacity(0.85))
                .px_2()
                .py_0p5()
                .text_xs()
                .text_color(cx.theme().foreground)
                .child(item.clone()),
        );
    }
    row
}

/// Play / watchlist actions shared by the backdrop overlay and the
/// no-backdrop panel.
fn action_row(
    media: &MediaRef,
    in_watchlist: bool,
    play_label: &str,
    on_play: &PlayHandler,
    on_toggle_watchlist: &WatchlistHandler,
    on_report: &ReportHandler,
) -> impl IntoElement {
    let can_play = media.play_target.is_some();
    let play_media = media.clone();
    let play = on_play.clone();
    let watch_media = media.clone();
    let watch = on_toggle_watchlist.clone();
    let report_media = media.clone();
    let report = on_report.clone();
    h_flex()
        .gap_2()
        .child(
            Button::new("details-play")
                .primary()
                .icon(IconName::Play)
                .label(play_label.to_string())
                .disabled(!can_play)
                .on_click(move |_, window, cx| play(play_media.clone(), window, cx)),
        )
        .child(
            Button::new("details-watchlist")
                .label(if in_watchlist {
                    "Remove from watchlist"
                } else {
                    "Add to watchlist"
                })
                .on_click(move |_, window, cx| watch(watch_media.clone(), window, cx)),
        )
        .child(
            Button::new("details-report")
                .icon(IconName::Flag)
                .label("Report adult content")
                .on_click(move |_, window, cx| report(report_media.clone(), window, cx)),
        )
}

/// Title + meta + overview + cast/director + actions block, used both overlaid on the
/// backdrop and inside the no-backdrop panel.
#[allow(clippy::too_many_arguments)]
fn info_block(
    media: &MediaRef,
    meta: &[String],
    in_watchlist: bool,
    rating: Option<RatingValue>,
    play_label: &str,
    on_play: &PlayHandler,
    on_toggle_watchlist: &WatchlistHandler,
    on_rate: &RatingHandler,
    on_report: &ReportHandler,
    big_title: bool,
    cx: &mut App,
) -> impl IntoElement {
    // No text_4xl in this GPUI build (sizes stop at text_3xl), so the hero
    // title uses an explicit rem size instead.
    let title = div()
        .font_bold()
        .text_color(cx.theme().foreground)
        .child(media.title.clone());
    let title = if big_title {
        title.text_size(gpui_kit::rems(2.5))
    } else {
        title.text_3xl()
    };
    let mut block = v_flex().gap_3().child(title).child(meta_row(meta, cx));
    if !media.overview.is_empty() {
        block = block.child(
            div()
                .text_sm()
                .line_clamp(3)
                .text_color(cx.theme().muted_foreground)
                .child(media.overview.clone()),
        );
    }
    // Cast, then director (issue #63: NFO directors on local refs;
    // empty elsewhere, so catalog pages show no director line).
    for (label, people) in [("Cast:", &media.cast), ("Director:", &media.director)] {
        if !people.is_empty() {
            block = block.child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child(label),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(people.join(", ")),
                    ),
            );
        }
    }
    block
        .child(action_row(
            media,
            in_watchlist,
            play_label,
            on_play,
            on_toggle_watchlist,
            on_report,
        ))
        .child(rating_row(media, rating, on_rate))
}

/// Backdrop hero (Netflix-style: artwork fills the frame, text/actions sit in
/// a bottom scrim) with a poster-panel fallback when there is no backdrop.
#[allow(clippy::too_many_arguments)]
fn render_hero(
    media: &MediaRef,
    meta: &[String],
    in_watchlist: bool,
    rating: Option<RatingValue>,
    play_label: &str,
    on_play: &PlayHandler,
    on_toggle_watchlist: &WatchlistHandler,
    on_rate: &RatingHandler,
    on_report: &ReportHandler,
    cx: &mut App,
) -> impl IntoElement {
    if let Some(path) = &media.backdrop_path {
        let scrim = cx.theme().background;
        return div()
            .relative()
            .h_96()
            .rounded_lg()
            .border_1()
            .border_color(cx.theme().border)
            .overflow_hidden()
            .child(
                gpui_kit::img(path.clone())
                    .absolute()
                    .inset_0()
                    .w_full()
                    .h_full()
                    .object_fit(gpui_kit::ObjectFit::Cover),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .bg(gpui_kit::linear_gradient(
                        180.,
                        gpui_kit::linear_color_stop(scrim.opacity(0.), 0.),
                        gpui_kit::linear_color_stop(scrim.opacity(0.92), 1.),
                    ))
                    .child(div().p_6().max_w(gpui_kit::rems(44.)).child(info_block(
                        media,
                        meta,
                        in_watchlist,
                        rating,
                        play_label,
                        on_play,
                        on_toggle_watchlist,
                        on_rate,
                        on_report,
                        true,
                        cx,
                    ))),
            )
            .into_any_element();
    }

    // No backdrop: poster thumbnail (when we have one) left of the title
    // block inside the secondary panel.
    let mut panel = h_flex().gap_4().items_start();
    if let Some(poster) = &media.poster_path {
        panel = panel.child(
            div()
                .w_40()
                .h_64()
                .flex_shrink_0()
                .rounded_lg()
                .border_1()
                .border_color(cx.theme().border)
                .overflow_hidden()
                .child(
                    gpui_kit::img(poster.clone())
                        .w_full()
                        .h_full()
                        .object_fit(gpui_kit::ObjectFit::Cover),
                ),
        );
    }
    panel = panel.child(div().flex_1().min_w_0().child(info_block(
        media,
        meta,
        in_watchlist,
        rating,
        play_label,
        on_play,
        on_toggle_watchlist,
        on_rate,
        on_report,
        false,
        cx,
    )));
    div()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .p_6()
        .child(panel)
        .into_any_element()
}

/// Render details for `media` (`None` → empty state).
// DTO + handler params are passed directly (see home.rs rationale).
// The resume map is the app-built std `HashMap` (history_service), not a
// caller-chosen hasher, hence the implicit-hasher allowance.
#[allow(clippy::too_many_arguments, clippy::implicit_hasher)]
pub fn render(
    media: Option<&MediaRef>,
    in_watchlist: bool,
    rating: Option<RatingValue>,
    local_copy: Option<&str>,
    episodes: Option<&SeriesEpisodes>,
    episodes_loading: bool,
    episodes_error: Option<&str>,
    resume_positions: &HashMap<String, u64>,
    collections: &[Collection],
    collection_new_name_input: &Entity<InputState>,
    on_collection: &CollectionActionHandler,
    on_play: PlayHandler,
    on_toggle_watchlist: WatchlistHandler,
    on_rate: RatingHandler,
    on_report: ReportHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut page = v_flex().gap_4().p_6();
    let Some(media) = media else {
        return page.child(empty_state(
            "No title selected",
            "Open a movie or series from Home, Explore or Search to see its details here.",
            cx,
        ));
    };

    let mut meta = vec![media.source_label.clone()];
    if let Some(year) = media.year {
        meta.push(year.to_string());
    }
    meta.push(media.kind_label.clone());
    if let Some(episode) = &media.episode_label {
        meta.push(episode.clone());
    }
    if let Some(quality) = media.quality {
        meta.push(format!("{quality}p"));
    }
    if media.seeds > 0 {
        meta.push(format!("{} seeds", media.seeds));
    }
    if let Some(rating) = media.rating {
        meta.push(format!("{rating:.1}/10"));
    }
    if !media.genres.is_empty() {
        meta.push(media.genres.join(", "));
    }

    let play_label = play_button_label(resume_position(
        resume_positions,
        media.episode_label.as_deref(),
    ));

    page = page.child(render_hero(
        media,
        &meta,
        in_watchlist,
        rating,
        &play_label,
        &on_play,
        &on_toggle_watchlist,
        &on_rate,
        &on_report,
        cx,
    ));

    if media.play_target.is_none() {
        page = page.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("No playable source confirmed for this entry yet. Metadata hits become playable only after the backend resolves them."),
        );
    }
    if let Some(path) = local_copy {
        page = page.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(format!("Local copy: {path}")),
        );
    }
    // Issue #59: add/remove this title in the user's collections (the
    // section always offers create-and-add, never a dead control).
    page = page.child(collections_section(
        media,
        collections,
        collection_new_name_input,
        on_collection,
        cx,
    ));
    if media.kind_label == "series" {
        page = page.child(render_episodes(
            media,
            episodes,
            episodes_loading,
            episodes_error,
            resume_positions,
            &on_play,
            cx,
        ));
    }
    page = page.child(
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child("Episode lists, watched status and next episode come from your play history and TVMaze."),
    );
    page
}

/// The playable ref for one episode of `media`'s series.
///
/// The title stays the clean series title and `episode_label` becomes
/// the episode's own `SxxExx`: that pair is what history recording,
/// watched marking and per-episode resume all key on (the CLI records
/// episodes under the clean series title with numeric season/episode),
/// so a GUI episode watch must produce exactly it. Suffixing the title
/// with `SxxExx` or inheriting a stale series label would miss every
/// such lookup. Only `play_target` carries the `sxxexx` token, which is how
/// the backend picks the right file for the episode.
fn episode_media_ref(media: &MediaRef, season: u32, episode: u32) -> MediaRef {
    let mut ep_media = media.clone();
    ep_media.episode_label = Some(format!("S{season:02}E{episode:02}"));
    ep_media.play_target = Some(format!("{} s{season:02}e{episode:02}", media.title));
    ep_media
}

/// Local thumbnail path for an episode row, resolved through the
/// artwork disk cache (issue #24): `artwork_service::cached` returns
/// the file only when the still was previously downloaded by
/// `artwork_service::fetch` — the moderated pipeline (SSRF guard, then
/// the NSFW verdict when a moderator is configured, before any bytes
/// are cached) — so a blocked or never-fetched still yields `None`
/// here. The remote URL is never handed to an image element, and
/// `cached` is a filesystem stat, safe to call during render (unlike
/// the blocking `fetch`). `None` (no URL, or no cache hit) renders the
/// row exactly as before, with no placeholder art.
fn episode_thumbnail_path(episode: &EpisodeView) -> Option<PathBuf> {
    episode.image.as_deref().and_then(artwork_service::cached)
}

/// One episode row: thumbnail (when cached artwork exists), number,
/// title, watched marker, and per-episode Play (same SxxExx target
/// token as "Play next episode") when the series has a confirmed
/// playable source.
fn render_episode_row(
    media: &MediaRef,
    episode: &EpisodeView,
    resume_positions: &HashMap<String, u64>,
    on_play: &PlayHandler,
    cx: &mut App,
) -> impl IntoElement {
    let title = episode
        .title
        .clone()
        .unwrap_or_else(|| format!("S{:02}E{:02}", episode.season, episode.episode));
    let watched = episode.watched;
    let mut row = h_flex()
        .gap_3()
        .items_center()
        .rounded_lg()
        .px_3()
        .py_2()
        .hover(|this| this.bg(cx.theme().secondary));
    // Episode still (issue #24): a small fixed-size thumbnail left of
    // the episode number, only when the moderated artwork cache holds
    // the file (see episode_thumbnail_path). No image -> no element at
    // all, so the row keeps its honest no-thumbnail layout.
    if let Some(thumb_path) = episode_thumbnail_path(episode) {
        row = row.child(
            div()
                .w_20()
                .h_12()
                .flex_shrink_0()
                .rounded_lg()
                .border_1()
                .border_color(cx.theme().border)
                .overflow_hidden()
                .child(
                    gpui_kit::img(thumb_path)
                        .w_full()
                        .h_full()
                        .object_fit(gpui_kit::ObjectFit::Cover),
                ),
        );
    }
    row = row
        .child(
            div()
                .w_8()
                .flex_shrink_0()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(episode.episode.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .text_color(if watched {
                    cx.theme().muted_foreground
                } else {
                    cx.theme().foreground
                })
                .child(title.clone()),
        );
    let resume_label = episode_resume_label(resume_position(
        resume_positions,
        Some(&format!("S{:02}E{:02}", episode.season, episode.episode)),
    ));
    if !resume_label.is_empty() {
        row = row.child(
            div()
                .flex_shrink_0()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(resume_label),
        );
    }
    if watched {
        row = row.child(
            div()
                .flex_shrink_0()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Watched"),
        );
    }
    if media.play_target.is_some() {
        let ep_media = episode_media_ref(media, episode.season, episode.episode);
        let play = on_play.clone();
        row = row.child(
            Button::new(format!(
                "episode-play-{}-{}",
                episode.season, episode.episode
            ))
            .ghost()
            .small()
            .icon(IconName::Play)
            .label("Play")
            .on_click(move |_, window, cx| play(ep_media.clone(), window, cx)),
        );
    }
    row
}

/// Seasons/episodes section for series details.
fn render_episodes(
    media: &MediaRef,
    episodes: Option<&SeriesEpisodes>,
    loading: bool,
    error: Option<&str>,
    resume_positions: &HashMap<String, u64>,
    on_play: &PlayHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut section = v_flex().gap_3();
    section = section.child(
        div()
            .text_lg()
            .font_semibold()
            .text_color(cx.theme().foreground)
            .child("Episodes"),
    );
    if loading {
        return section.child(loading_state("episodes", cx));
    }
    if let Some(message) = error {
        let text = if message.starts_with("No TVMaze match") {
            "No episode metadata found for this series on TVMaze.".to_string()
        } else {
            format!("Episode metadata unavailable: {message}")
        };
        return section.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(text),
        );
    }
    let Some(series) = episodes else {
        return section;
    };
    if series.seasons.is_empty() {
        return section.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("No episodes listed for this series yet."),
        );
    }
    if let Some(next) = next_unwatched(series) {
        let next_title = next
            .title
            .clone()
            .unwrap_or_else(|| format!("S{:02}E{:02}", next.season, next.episode));
        let mut next_row = h_flex().gap_3().child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().primary)
                .child(format!(
                    "Next up: S{:02}E{:02} — {next_title}",
                    next.season, next.episode
                )),
        );
        // Playable only when the series itself has a confirmed source;
        // the SxxExx token in the target lets the backend pick the episode.
        if media.play_target.is_some() {
            let next_media = episode_media_ref(media, next.season, next.episode);
            let play = on_play.clone();
            next_row = next_row.child(
                Button::new("details-next-episode")
                    .primary()
                    .small()
                    .icon(IconName::Play)
                    .label("Play next episode")
                    .on_click(move |_, window, cx| play(next_media.clone(), window, cx)),
            );
        }
        section = section.child(next_row);
    }
    for season in &series.seasons {
        section = section.child(
            div()
                .pt_2()
                .text_base()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(season_header_text(&season_progress(season))),
        );
        for episode in &season.episodes {
            section = section.child(render_episode_row(
                media,
                episode,
                resume_positions,
                on_play,
                cx,
            ));
        }
    }
    section
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vistora::services::{ExternalIds, MediaKind};

    fn series_ref() -> MediaRef {
        MediaRef {
            id: "tmdb-tv-1".to_string(),
            title: "Dark".to_string(),
            year: Some(2017),
            kind_label: "series".to_string(),
            source_label: "Catalog".to_string(),
            quality: None,
            seeds: 0,
            // Deliberately stale: a per-episode ref must not inherit it.
            episode_label: Some("S03E09".to_string()),
            play_target: Some("Dark".to_string()),
            poster_path: None,
            backdrop_path: None,
            overview: String::new(),
            rating: None,
            genres: Vec::new(),
            cast: Vec::new(),
            director: Vec::new(),
            runtime_secs: None,
            subtitle_sidecars: Vec::new(),
            added_at: None,
            progress: None,
            resume_position_secs: None,
            available: true,
            kind: MediaKind::Series,
            external_ids: ExternalIds {
                tmdb: Some("1".to_string()),
                ..Default::default()
            },
        }
    }

    fn episode_view(image: Option<&str>) -> EpisodeView {
        EpisodeView {
            season: 1,
            episode: 2,
            title: Some("The Fire".to_string()),
            watched: false,
            image: image.map(str::to_string),
            runtime: None,
        }
    }

    #[test]
    fn episode_thumbnail_path_is_none_without_image_or_cache_hit() {
        // No artwork URL: the row renders honestly without a thumbnail.
        assert_eq!(episode_thumbnail_path(&episode_view(None)), None);
        // A URL never fetched through artwork_service has no cached file:
        // the seam must not invent a path (and render must never point an
        // img element at the raw remote URL, bypassing moderation).
        assert_eq!(
            episode_thumbnail_path(&episode_view(Some(
                "https://img.example.com/issue24-details-test/never-fetched.jpg"
            ))),
            None
        );
    }

    #[test]
    fn episode_thumbnail_path_resolves_cached_artwork_file() {
        // Seed the artwork cache exactly where `artwork_service::fetch`
        // would write (local_path_for), then remove it: the seam returns
        // that local path, never the remote URL.
        let url = "https://img.example.com/issue24-details-test/cached-thumb.jpg";
        let path = crate::vistora::services::artwork_service::local_path_for(url);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("artwork cache dir");
        }
        std::fs::write(&path, b"fake-jpeg-bytes").expect("seed artwork cache");
        let resolved = episode_thumbnail_path(&episode_view(Some(url)));
        let _ = std::fs::remove_file(&path);
        assert_eq!(resolved, Some(path));
    }

    #[test]
    fn episode_row_media_keeps_clean_title_and_own_label() {
        let media = series_ref();
        let ep = episode_media_ref(&media, 1, 2);

        // Clean series title (no "Dark S01E02" suffix), so history
        // recording and resume lookup match the CLI's clean-title
        // episode entries.
        assert_eq!(ep.title, "Dark");
        // The episode's OWN label, replacing any stale series label.
        assert_eq!(ep.episode_label.as_deref(), Some("S01E02"));
        // The backend target token is unchanged.
        assert_eq!(ep.play_target.as_deref(), Some("Dark s01e02"));
    }

    #[test]
    fn play_button_label_resumes_only_above_three_seconds() {
        assert_eq!(play_button_label(None), "Play");
        assert_eq!(play_button_label(Some(0)), "Play");
        assert_eq!(play_button_label(Some(3)), "Play");
        assert_eq!(play_button_label(Some(4)), "Resume at 00:04");
        assert_eq!(play_button_label(Some(65)), "Resume at 01:05");
        assert_eq!(play_button_label(Some(3661)), "Resume at 1:01:01");
    }

    #[test]
    fn episode_resume_label_is_empty_at_or_below_three_seconds() {
        assert_eq!(episode_resume_label(None), "");
        assert_eq!(episode_resume_label(Some(3)), "");
        assert_eq!(episode_resume_label(Some(83)), "Resume at 01:23");
    }

    #[test]
    fn resume_lookup_keys_movie_on_empty_label_and_episodes_on_sxxexx() {
        use std::collections::HashMap;
        let map: HashMap<String, u64> = [
            (String::new(), 42),
            ("S01E02".to_string(), 1200),
            ("S01E03".to_string(), 2),
        ]
        .into_iter()
        .collect();
        // No episode label: the movie/non-episode entry ("" key).
        assert_eq!(resume_position(&map, None), Some(42));
        // Full SxxExx label: that episode's entry only.
        assert_eq!(resume_position(&map, Some("S01E02")), Some(1200));
        // A position at/below 3s never surfaces, even if present in the map.
        assert_eq!(resume_position(&map, Some("S01E03")), None);
        assert_eq!(resume_position(&map, Some("S02E01")), None);
    }

    #[test]
    fn rating_button_labels_name_the_active_state() {
        assert_eq!(like_button_label(None), "Like");
        assert_eq!(like_button_label(Some(RatingValue::Like)), "Liked");
        assert_eq!(like_button_label(Some(RatingValue::Dislike)), "Like");
        assert_eq!(dislike_button_label(None), "Don't recommend");
        assert_eq!(
            dislike_button_label(Some(RatingValue::Dislike)),
            "Not recommended"
        );
        assert_eq!(
            dislike_button_label(Some(RatingValue::Like)),
            "Don't recommend"
        );
    }

    #[test]
    fn collection_toggle_label_names_the_action_it_will_take() {
        assert_eq!(collection_toggle_label(true), "Remove from collection");
        assert_eq!(collection_toggle_label(false), "Add to collection");
    }

    #[test]
    fn season_header_text_shows_label_and_watched_fraction() {
        assert_eq!(
            season_header_text(&SeasonProgress {
                season: 0,
                watched: 1,
                total: 2,
            }),
            "Specials — 1/2 watched"
        );
        assert_eq!(
            season_header_text(&SeasonProgress {
                season: 2,
                watched: 3,
                total: 3,
            }),
            "Season 2 — 3/3 watched"
        );
        assert_eq!(
            season_header_text(&SeasonProgress {
                season: 1,
                watched: 0,
                total: 0,
            }),
            "Season 1 — 0/0 watched"
        );
    }
}
